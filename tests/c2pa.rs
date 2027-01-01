//! The C2PA-compatible manifest lane: deterministic JUMBF/CBOR manifest
//! embedding and validation for PNG and JPEG hard bindings and the PDF soft
//! binding, receipt binding, tamper detection, malformed box limits and
//! idempotent re-embedding.

use claricle::{
    conform, convert, embed_c2pa, validate_c2pa, C2paAction, C2paBinding, C2paManifest,
    C2paSignature, Error, Format,
};
use sha2::{Digest, Sha256};

const SIMPLE_SVG: &str = concat!(
    "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\">",
    "<rect x=\"1\" y=\"1\" width=\"4\" height=\"4\" fill=\"#ff0000\"/>",
    "</svg>"
);

fn png_fixture() -> Vec<u8> {
    let (bytes, _) = convert(SIMPLE_SVG.as_bytes(), Format::Svg, Format::Png)
        .expect("SVG rasterizes to a PNG fixture");
    bytes
}

fn jpeg_fixture() -> Vec<u8> {
    let (bytes, _) = convert(SIMPLE_SVG.as_bytes(), Format::Svg, Format::Jpeg)
        .expect("SVG rasterizes to a JPEG fixture");
    bytes
}

fn pdf_fixture() -> Vec<u8> {
    let (bytes, _) = convert(SIMPLE_SVG.as_bytes(), Format::Svg, Format::Pdf)
        .expect("SVG converts to a PDF fixture");
    bytes
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

struct PngChunkRef {
    name: [u8; 4],
    offset: usize,
    data_start: usize,
    data_len: usize,
}

fn png_chunks(bytes: &[u8]) -> Vec<PngChunkRef> {
    let mut chunks = Vec::new();
    let mut pos = 8;
    loop {
        let len = u32::from_be_bytes(bytes[pos..pos + 4].try_into().unwrap()) as usize;
        let name = bytes[pos + 4..pos + 8].try_into().unwrap();
        chunks.push(PngChunkRef {
            name,
            offset: pos,
            data_start: pos + 8,
            data_len: len,
        });
        pos += 12 + len;
        if &name == b"IEND" {
            break;
        }
    }
    chunks
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn png_chunk(name: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(name);
    out.extend_from_slice(data);
    let mut crc_input = name.to_vec();
    crc_input.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_input).to_be_bytes());
    out
}

/// Replaces the `caBX` chunk payload of `png` with `store` (rebuilding a
/// valid PNG chunk and CRC).
fn png_with_store(png: &[u8], store: &[u8]) -> Vec<u8> {
    let mut out = png[..8].to_vec();
    for chunk in png_chunks(png) {
        if &chunk.name == b"caBX" {
            out.extend_from_slice(&png_chunk(b"caBX", store));
        } else {
            out.extend_from_slice(&png[chunk.offset..chunk.offset + 12 + chunk.data_len]);
        }
    }
    out
}

#[test]
fn png_embed_and_validate_roundtrip() {
    let png = png_fixture();
    assert!(!png.windows(4).any(|w| w == b"caBX"));
    let embedded = embed_c2pa(&png, Format::Png, &C2paManifest::default())
        .expect("PNG embeds a C2PA manifest");
    assert_ne!(embedded, png);

    // The caBX chunk sits immediately after IHDR.
    let chunks = png_chunks(&embedded);
    let names: Vec<&[u8]> = chunks.iter().map(|c| c.name.as_slice()).collect();
    assert_eq!(names[0], b"IHDR");
    assert_eq!(names[1], b"caBX");

    let report = validate_c2pa(&embedded, Format::Png).expect("embedded PNG validates");
    assert_eq!(report.format, Format::Png);
    assert_eq!(report.binding, C2paBinding::Hard);
    assert_eq!(report.claim_generator, "claricle");
    assert_eq!(
        report.claim_generator_version.as_deref(),
        Some(env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(report.title, None);
    assert_eq!(report.actions, ["c2pa.converted"]);
    assert_eq!(report.assertions, ["c2pa.actions.v2", "c2pa.hash.data"]);
    assert_eq!(report.asset_hash_alg, "sha256");
    // The bound hash is the SHA-256 of the asset with the manifest excluded,
    // i.e. the original PNG bytes.
    assert_eq!(report.asset_hash, sha256_hex(&png));
    assert!(report.asset_hash_verified);
    assert_eq!(report.signature, C2paSignature::Unsigned);
    assert_eq!(report.receipt_hash, None);
    assert!(!report.receipt_embedded);
    assert!(report.manifest_label.starts_with("urn:c2pa:"));

    // The embedded PNG is still a valid PNG datastream: it decodes, and the
    // PNG conformance lens passes (the caBX chunk CRC is valid).
    let (svg, _) = convert(&embedded, Format::Png, Format::Svg).expect("embedded PNG decodes");
    assert!(std::str::from_utf8(&svg).unwrap().contains("<svg"));
    let png_report = conform(&embedded, Format::Png, None).expect("PNG conform runs");
    assert!(png_report.is_valid(), "{png_report:?}");
}

#[test]
fn jpeg_embed_and_validate_roundtrip() {
    let jpeg = jpeg_fixture();
    let embedded = embed_c2pa(&jpeg, Format::Jpeg, &C2paManifest::default())
        .expect("JPEG embeds a C2PA manifest");
    assert_ne!(embedded, jpeg);
    // An APP11 segment carries the JPEG XT "JP" prefix and C2PA type UUID.
    let mut pos = 2usize;
    let mut saw_app11 = false;
    while pos + 4 <= embedded.len() {
        assert_eq!(embedded[pos], 0xFF);
        let marker = embedded[pos + 1];
        if marker == 0xDA || marker == 0xD9 {
            break;
        }
        let len = u16::from_be_bytes([embedded[pos + 2], embedded[pos + 3]]) as usize;
        if marker == 0xEB {
            assert_eq!(&embedded[pos + 4..pos + 6], b"JP");
            saw_app11 = true;
            break;
        }
        pos += 2 + len;
    }
    assert!(saw_app11, "JPEG has a C2PA APP11 segment");

    let report = validate_c2pa(&embedded, Format::Jpeg).expect("embedded JPEG validates");
    assert_eq!(report.format, Format::Jpeg);
    assert_eq!(report.binding, C2paBinding::Hard);
    assert_eq!(report.claim_generator, "claricle");
    assert_eq!(report.actions, ["c2pa.converted"]);
    assert_eq!(report.assertions, ["c2pa.actions.v2", "c2pa.hash.data"]);
    assert_eq!(report.asset_hash, sha256_hex(&jpeg));
    assert!(report.asset_hash_verified);
    assert_eq!(report.signature, C2paSignature::Unsigned);

    // The embedded JPEG still decodes.
    let (png, _) = convert(&embedded, Format::Jpeg, Format::Png).expect("embedded JPEG decodes");
    assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);
}

#[test]
fn pdf_soft_binding_roundtrip() {
    let pdf = pdf_fixture();
    let embedded =
        embed_c2pa(&pdf, Format::Pdf, &C2paManifest::default()).expect("PDF embeds a manifest");
    assert_ne!(embedded, pdf);
    let marker = b"%claricle-c2pa-soft:";
    let marker_position = embedded
        .windows(marker.len())
        .position(|window| window == marker)
        .expect("PDF soft manifest comment is present");
    let startxref_position = embedded
        .windows(b"startxref".len())
        .rposition(|window| window == b"startxref")
        .expect("PDF startxref is present");
    assert!(marker_position < startxref_position);
    let line_end = embedded[marker_position..]
        .iter()
        .position(|byte| *byte == b'\n')
        .expect("PDF soft comment line ends")
        + marker_position
        + 1;
    let mut stripped = embedded[..marker_position].to_vec();
    stripped.extend_from_slice(&embedded[line_end..]);
    assert_eq!(stripped, pdf, "stripping the comment restores the PDF");

    let report = validate_c2pa(&embedded, Format::Pdf).expect("embedded PDF validates");
    assert_eq!(report.format, Format::Pdf);
    assert_eq!(report.binding, C2paBinding::Soft);
    assert_eq!(report.actions, ["c2pa.converted"]);
    assert_eq!(report.asset_hash, sha256_hex(&pdf));
    assert!(report.asset_hash_verified);
    assert_eq!(report.signature, C2paSignature::Unsigned);

    // The PDF still parses after the appended comment.
    let (png, _) = convert(&embedded, Format::Pdf, Format::Png).expect("embedded PDF still parses");
    assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);
}

#[test]
fn receipt_is_bound_by_hash_and_embedded_on_request() {
    let receipt = br#"{"receipt":"claricle.conversion-receipt.v1","source":"svg","target":"png"}"#;
    let png = png_fixture();
    let mut manifest = C2paManifest {
        receipt: Some(receipt.to_vec()),
        ..C2paManifest::default()
    };

    let hashed = embed_c2pa(&png, Format::Png, &manifest).expect("receipt hash embeds");
    let report = validate_c2pa(&hashed, Format::Png).expect("receipt hash validates");
    assert_eq!(
        report.receipt_hash.as_deref(),
        Some(sha256_hex(receipt).as_str())
    );
    assert!(!report.receipt_embedded);
    assert!(report.assertions.contains(&"claricle.receipt".to_string()));

    manifest.embed_receipt = true;
    let embedded = embed_c2pa(&png, Format::Png, &manifest).expect("receipt bytes embed");
    let embedded_report = validate_c2pa(&embedded, Format::Png).expect("receipt embed validates");
    assert_eq!(
        embedded_report.receipt_hash.as_deref(),
        Some(sha256_hex(receipt).as_str())
    );
    assert!(embedded_report.receipt_embedded);
    assert_ne!(hashed, embedded);

    // A different receipt binds a different manifest (and hash).
    let mut other_manifest = manifest.clone();
    other_manifest.receipt = Some(b"{\"receipt\":\"other\"}".to_vec());
    let other = embed_c2pa(&png, Format::Png, &other_manifest).expect("other receipt embeds");
    assert_ne!(other, embedded);
    let other_report = validate_c2pa(&other, Format::Png).expect("other receipt validates");
    assert_eq!(
        other_report.receipt_hash.as_deref(),
        Some(sha256_hex(b"{\"receipt\":\"other\"}").as_str())
    );
}

#[test]
fn large_receipt_splits_jpeg_manifest_across_app11_segments() {
    // Deterministic pseudo-random receipt large enough for three APP11
    // segments (64000-byte chunks).
    let mut receipt = Vec::with_capacity(150_000);
    let mut state = 0x1234_5678u32;
    while receipt.len() < 150_000 {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        receipt.push((state >> 24) as u8);
    }
    let manifest = C2paManifest {
        receipt: Some(receipt.clone()),
        embed_receipt: true,
        ..C2paManifest::default()
    };
    let embedded =
        embed_c2pa(&jpeg_fixture(), Format::Jpeg, &manifest).expect("large JPEG manifest embeds");
    let mut segments = 0usize;
    let mut pos = 2usize;
    while pos + 4 <= embedded.len() {
        assert_eq!(embedded[pos], 0xFF, "marker expected at {pos}");
        let marker = embedded[pos + 1];
        if marker == 0xDA || marker == 0xD9 {
            break;
        }
        let len = u16::from_be_bytes([embedded[pos + 2], embedded[pos + 3]]) as usize;
        if marker == 0xEB && len > 2 {
            let payload = &embedded[pos + 4..pos + 2 + len];
            if payload.starts_with(b"JP") {
                segments += 1;
            }
        }
        pos += 2 + len;
    }
    assert!(
        segments >= 3,
        "expected multiple APP11 segments, got {segments}"
    );
    let report = validate_c2pa(&embedded, Format::Jpeg).expect("multi-segment JPEG validates");
    assert_eq!(
        report.receipt_hash.as_deref(),
        Some(sha256_hex(&receipt).as_str())
    );
    assert!(report.receipt_embedded);
    let (png, _) =
        convert(&embedded, Format::Jpeg, Format::Png).expect("multi-segment JPEG still decodes");
    assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);
}

#[test]
fn tampered_png_payload_fails_hash_validation() {
    let png = png_fixture();
    let embedded = embed_c2pa(&png, Format::Png, &C2paManifest::default()).expect("embed");
    let mut tampered = embedded.clone();
    let idat = png_chunks(&tampered)
        .into_iter()
        .find(|chunk| &chunk.name == b"IDAT")
        .expect("embedded PNG has IDAT");
    let byte = idat.data_start + idat.data_len / 2;
    tampered[byte] ^= 0x55;
    match validate_c2pa(&tampered, Format::Png) {
        Err(Error::C2paHashMismatch {
            format,
            expected,
            actual,
        }) => {
            assert_eq!(format, Format::Png);
            assert_eq!(expected, sha256_hex(&png));
            assert_ne!(expected, actual);
            assert_eq!(actual.len(), 64);
        }
        other => panic!("expected a hash mismatch, got {other:?}"),
    }
}

#[test]
fn tampered_jpeg_scan_fails_hash_validation() {
    let jpeg = jpeg_fixture();
    let embedded = embed_c2pa(&jpeg, Format::Jpeg, &C2paManifest::default()).expect("embed");
    let mut tampered = embedded.clone();
    let byte = tampered.len() - 10;
    tampered[byte] ^= 0x55;
    match validate_c2pa(&tampered, Format::Jpeg) {
        Err(Error::C2paHashMismatch {
            format,
            expected,
            actual,
        }) => {
            assert_eq!(format, Format::Jpeg);
            assert_eq!(expected, sha256_hex(&jpeg));
            assert_ne!(expected, actual);
        }
        other => panic!("expected a hash mismatch, got {other:?}"),
    }
}

#[test]
fn tampered_pdf_body_fails_hash_validation() {
    let pdf = pdf_fixture();
    let embedded = embed_c2pa(&pdf, Format::Pdf, &C2paManifest::default()).expect("embed");
    let mut tampered = embedded.clone();
    let byte = pdf.len() / 2;
    tampered[byte] ^= 0x55;
    match validate_c2pa(&tampered, Format::Pdf) {
        Err(Error::C2paHashMismatch { format, .. }) => assert_eq!(format, Format::Pdf),
        other => panic!("expected a hash mismatch, got {other:?}"),
    }
}

#[test]
fn tampered_manifest_fails_assertion_hash_or_structure_validation() {
    let png = png_fixture();
    let embedded = embed_c2pa(&png, Format::Png, &C2paManifest::default()).expect("embed");
    // Flip a byte inside the `c2pa.converted` action text of the actions
    // assertion: the claim's assertion hash no longer matches.
    let position = embedded
        .windows(b"c2pa.converted".len())
        .position(|w| w == b"c2pa.converted")
        .expect("actions assertion is embedded");
    let mut tampered = embedded.clone();
    tampered[position] = b'C';
    match validate_c2pa(&tampered, Format::Png) {
        Err(Error::C2paMalformed { format, .. }) => assert_eq!(format, Format::Png),
        other => panic!("expected a malformed manifest, got {other:?}"),
    }

    // Flip a byte in the hash assertion's bound hash value: its claim hash
    // no longer matches either.
    let mut changed = embedded.clone();
    let hash_assertion_position = changed
        .windows(b"c2pa.hash.data".len())
        .position(|w| w == b"c2pa.hash.data")
        .expect("hash data assertion is embedded");
    changed[hash_assertion_position + 4] = b'H';
    match validate_c2pa(&changed, Format::Png) {
        Err(Error::C2paMalformed { .. }) => {}
        other => panic!("expected a malformed manifest, got {other:?}"),
    }
}

#[test]
fn deterministic_manifest_bytes_and_idempotent_reembed() {
    let manifest = C2paManifest {
        title: Some("converted".to_string()),
        source_format: Some("svg".to_string()),
        target_format: Some("png".to_string()),
        description: Some("converted by the claricle hub".to_string()),
        ..C2paManifest::default()
    };
    for (format, fixture) in [
        (Format::Png, png_fixture()),
        (Format::Jpeg, jpeg_fixture()),
        (Format::Pdf, pdf_fixture()),
    ] {
        let first = embed_c2pa(&fixture, format, &manifest).expect("first embed");
        let second = embed_c2pa(&fixture, format, &manifest).expect("second embed");
        assert_eq!(first, second, "{format} embed is deterministic");
        let again = embed_c2pa(&first, format, &manifest).expect("re-embed");
        assert_eq!(again, first, "{format} re-embed replaces its manifest");
        let report = validate_c2pa(&again, format).expect("re-embedded asset validates");
        assert_eq!(report.title.as_deref(), Some("converted"));
        assert_eq!(report.claim_generator, "claricle");
        assert_eq!(report.actions, ["c2pa.converted"]);
    }

    // A timestamp changes the manifest bytes (tagged CBOR `when`) but the
    // output still validates with the same action.
    let png = png_fixture();
    let untimed = embed_c2pa(&png, Format::Png, &manifest).expect("untimed embed");
    let mut timed_manifest = manifest.clone();
    timed_manifest.timestamp = Some("2027-01-01T00:00:00Z".to_string());
    let timed = embed_c2pa(&png, Format::Png, &timed_manifest).expect("timed embed");
    assert_ne!(untimed, timed);
    let report = validate_c2pa(&timed, Format::Png).expect("timed manifest validates");
    assert_eq!(report.actions, ["c2pa.converted"]);
}

#[test]
fn every_action_is_recorded_in_the_actions_assertion() {
    let png = png_fixture();
    for action in [
        C2paAction::Created,
        C2paAction::Converted,
        C2paAction::Transcoded,
        C2paAction::Repackaged,
    ] {
        let manifest = C2paManifest {
            action,
            generator: "claricle-test".to_string(),
            generator_version: "9.9.9".to_string(),
            ..C2paManifest::default()
        };
        let embedded = embed_c2pa(&png, Format::Png, &manifest).expect("embed action");
        let report = validate_c2pa(&embedded, Format::Png).expect("validate action");
        assert_eq!(report.actions, [action.name()]);
        assert_eq!(report.claim_generator, "claricle-test");
        assert_eq!(report.claim_generator_version.as_deref(), Some("9.9.9"));
    }
}

#[test]
fn missing_manifest_unsupported_format_and_bad_input_errors() {
    for (format, fixture) in [
        (Format::Png, png_fixture()),
        (Format::Jpeg, jpeg_fixture()),
        (Format::Pdf, pdf_fixture()),
    ] {
        match validate_c2pa(&fixture, format) {
            Err(Error::NoC2paManifest { format: reported }) => assert_eq!(reported, format),
            other => panic!("expected no manifest for {format}, got {other:?}"),
        }
    }

    let svg = SIMPLE_SVG.as_bytes();
    assert_eq!(
        validate_c2pa(svg, Format::Svg),
        Err(Error::C2paUnsupportedFormat {
            format: Format::Svg
        })
    );
    assert_eq!(
        embed_c2pa(svg, Format::Svg, &C2paManifest::default()),
        Err(Error::C2paUnsupportedFormat {
            format: Format::Svg
        })
    );
    assert!(matches!(
        validate_c2pa(b"not a png", Format::Png),
        Err(Error::C2paMalformed {
            format: Format::Png,
            ..
        })
    ));
    assert!(matches!(
        validate_c2pa(b"not a jpeg", Format::Jpeg),
        Err(Error::C2paMalformed {
            format: Format::Jpeg,
            ..
        })
    ));
    assert!(matches!(
        validate_c2pa(b"not a pdf", Format::Pdf),
        Err(Error::C2paMalformed {
            format: Format::Pdf,
            ..
        })
    ));
    // Embedding into malformed input is refused too.
    assert!(matches!(
        embed_c2pa(b"not a jpeg", Format::Jpeg, &C2paManifest::default()),
        Err(Error::C2paMalformed {
            format: Format::Jpeg,
            ..
        })
    ));
    assert!(matches!(
        embed_c2pa(b"not a pdf", Format::Pdf, &C2paManifest::default()),
        Err(Error::C2paMalformed {
            format: Format::Pdf,
            ..
        })
    ));
    // An empty generator is rejected.
    let empty_generator = C2paManifest {
        generator: String::new(),
        ..C2paManifest::default()
    };
    assert!(matches!(
        embed_c2pa(&png_fixture(), Format::Png, &empty_generator),
        Err(Error::C2paMalformed {
            format: Format::Png,
            ..
        })
    ));
}

#[test]
fn malformed_box_limits_are_rejected() {
    let png = png_fixture();
    let embedded = embed_c2pa(&png, Format::Png, &C2paManifest::default()).expect("embed");
    let ca_bx = png_chunks(&embedded)
        .into_iter()
        .find(|chunk| &chunk.name == b"caBX")
        .expect("caBX chunk");
    let store = &embedded[ca_bx.data_start..ca_bx.data_start + ca_bx.data_len];
    assert_eq!(&store[4..8], b"jumb");

    // A declared box length beyond the chunk is rejected (never allocated).
    let mut huge = store.to_vec();
    huge[..4].copy_from_slice(&0xFFFF_FFF0u32.to_be_bytes());
    let report = validate_c2pa(&png_with_store(&embedded, &huge), Format::Png);
    assert!(
        matches!(
            report,
            Err(Error::C2paMalformed {
                format: Format::Png,
                ..
            })
        ),
        "{report:?}"
    );

    // A box length below the 8-byte header is rejected.
    let mut tiny = store.to_vec();
    tiny[..4].copy_from_slice(&4u32.to_be_bytes());
    assert!(matches!(
        validate_c2pa(&png_with_store(&embedded, &tiny), Format::Png),
        Err(Error::C2paMalformed { .. })
    ));

    // A truncated manifest store is rejected.
    assert!(matches!(
        validate_c2pa(
            &png_with_store(&embedded, &store[..store.len() - 16]),
            Format::Png
        ),
        Err(Error::C2paMalformed { .. })
    ));

    // A store with more boxes than the limit is rejected.
    let mut jumd_payload = Vec::new();
    jumd_payload.extend_from_slice(&[
        0x63, 0x32, 0x70, 0x61, 0x00, 0x11, 0x00, 0x10, 0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B,
        0x71,
    ]);
    jumd_payload.push(0x03);
    jumd_payload.extend_from_slice(b"c2pa\0");
    let mut overflow_payload = 8u32.to_be_bytes().to_vec();
    overflow_payload.extend_from_slice(b"jumd");
    overflow_payload.extend_from_slice(&jumd_payload);
    for _ in 0..600 {
        overflow_payload.extend_from_slice(&8u32.to_be_bytes());
        overflow_payload.extend_from_slice(b"free");
    }
    let mut overflow_store = ((overflow_payload.len() + 8) as u32).to_be_bytes().to_vec();
    overflow_store.extend_from_slice(b"jumb");
    overflow_store.extend_from_slice(&overflow_payload);
    let report = validate_c2pa(&png_with_store(&embedded, &overflow_store), Format::Png);
    assert!(
        matches!(
            report,
            Err(Error::C2paMalformed {
                format: Format::Png,
                ..
            })
        ),
        "{report:?}"
    );

    // A nested-depth overflow is rejected: 10 nested valid-shaped JUMBF
    // superboxes around a valid c2pa description.
    let desc = {
        let mut payload = 8u32.to_be_bytes().to_vec();
        payload.extend_from_slice(b"jumd");
        payload.extend_from_slice(&jumd_payload);
        payload
    };
    let mut inner = desc;
    for _ in 0..10 {
        let mut payload = 8u32.to_be_bytes().to_vec();
        payload.extend_from_slice(b"jumd");
        payload.extend_from_slice(&jumd_payload);
        payload.extend_from_slice(&inner);
        let mut boxed = ((payload.len() + 8) as u32).to_be_bytes().to_vec();
        boxed.extend_from_slice(b"jumb");
        boxed.extend_from_slice(&payload);
        inner = boxed;
    }
    let report = validate_c2pa(&png_with_store(&embedded, &inner), Format::Png);
    assert!(
        matches!(
            report,
            Err(Error::C2paMalformed {
                format: Format::Png,
                ..
            })
        ),
        "{report:?}"
    );
}
