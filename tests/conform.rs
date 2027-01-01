//! The hub's conformance entry point: claricle::conform composes the
//! folded Rust conformance lenses (eikogram_pdf::conform,
//! eikogram_cgm::conform, eikogram_ps::conform, eikogram_svg::conform) and
//! the hub's own PNG chunk-walk and EMF metafile lenses
//! (claricle::png_conform, claricle::emf_conform) and returns
//! diagnostics-v1 lens_core reports.

use claricle::lens_core::{Location, Report, Severity};
use claricle::{conform, Error, Format};
use eikogram_pdf::model::{Document, Object, Value};
use eikogram_pdf::writer::{self, Conformance, PdfA4Level};
use eikopixel_png::{Chunk as PngChunk, Ihdr as PngIhdr, Png as PngModel};

fn minimal_pdf_document() -> Document {
    let mut document = Document {
        version: Some("1.7".to_string()),
        ..Document::default()
    };
    document.insert(Object::indirect(
        Value::Dictionary(vec![
            (Value::name(b"Type"), Value::name(b"Catalog")),
            (Value::name(b"Pages"), Value::Reference { oid: 2, gen: 0 }),
        ]),
        1,
        0,
    ));
    document.insert(Object::indirect(
        Value::Dictionary(vec![
            (Value::name(b"Type"), Value::name(b"Pages")),
            (
                Value::name(b"Kids"),
                Value::Array(vec![Value::Reference { oid: 3, gen: 0 }]),
            ),
            (Value::name(b"Count"), Value::Integer(1)),
        ]),
        2,
        0,
    ));
    document.insert(Object::indirect(
        Value::Dictionary(vec![
            (Value::name(b"Type"), Value::name(b"Page")),
            (Value::name(b"Parent"), Value::Reference { oid: 2, gen: 0 }),
            (
                Value::name(b"MediaBox"),
                Value::Array(vec![
                    Value::Integer(0),
                    Value::Integer(0),
                    Value::Integer(612),
                    Value::Integer(792),
                ]),
            ),
            (Value::name(b"Resources"), Value::Dictionary(vec![])),
        ]),
        3,
        0,
    ));
    document.trailer = Some(Value::Dictionary(vec![(
        Value::name(b"Root"),
        Value::Reference { oid: 1, gen: 0 },
    )]));
    document
}

fn plain_pdf() -> Vec<u8> {
    eikogram_pdf::to_bytes(&minimal_pdf_document())
}

fn conforming_pdfa4() -> Vec<u8> {
    writer::write_conforming(
        &minimal_pdf_document(),
        Conformance {
            pdfa4: Some(PdfA4Level::Basic),
            ..Conformance::default()
        },
    )
    .expect("write_conforming succeeds")
}

// ---- CGM fixtures ------------------------------------------------------

fn short(class: u8, id: u8, params: &[u8]) -> Vec<u8> {
    if params.len() > 30 {
        let header = ((u16::from(class)) << 12) | ((u16::from(id) & 0x7F) << 5) | 31u16;
        let mut out = header.to_be_bytes().to_vec();
        let chunks: Vec<&[u8]> = params.chunks(0x7FFF).collect();
        for (index, chunk) in chunks.iter().enumerate() {
            let mut word = chunk.len() as u16 & 0x7FFF;
            if index + 1 < chunks.len() {
                word |= 0x8000;
            }
            out.extend_from_slice(&word.to_be_bytes());
            out.extend_from_slice(chunk);
            if chunk.len() % 2 == 1 {
                out.push(0);
            }
        }
        return out;
    }
    let header = ((u16::from(class)) << 12) | ((u16::from(id) & 0x7F) << 5) | params.len() as u16;
    let mut out = header.to_be_bytes().to_vec();
    out.extend_from_slice(params);
    if params.len() % 2 == 1 {
        out.push(0);
    }
    out
}

fn cat(parts: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    for part in parts {
        out.extend_from_slice(part);
    }
    out
}

fn i16s(values: &[i64]) -> Vec<u8> {
    let mut out = Vec::new();
    for value in values {
        out.extend_from_slice(&(*value as i16).to_be_bytes());
    }
    out
}

fn string(value: &str) -> Vec<u8> {
    let mut out = vec![value.len() as u8];
    out.extend_from_slice(value.as_bytes());
    out
}

fn fixed16_16(value: f64) -> Vec<u8> {
    ((value * 65536.0).round() as i32).to_be_bytes().to_vec()
}

fn webcgm_prefix(description: &str) -> Vec<u8> {
    cat(&[
        short(0, 1, &string("webcgm")),
        short(1, 1, &i16s(&[1])),
        short(1, 2, &string(description)),
        short(1, 15, &string("DRAWINGPLUS")),
        short(1, 12, &i16s(&[1])),
        short(0, 3, &string("P")),
        short(2, 1, &cat(&[i16s(&[1]), fixed16_16(1.0)])),
        short(2, 6, &i16s(&[0, 0, 100, 100])),
        short(0, 4, &[]),
    ])
}

fn webcgm_suffix() -> Vec<u8> {
    cat(&[short(0, 5, &[]), short(0, 2, &[])])
}

fn valid_webcgm() -> Vec<u8> {
    cat(&[
        webcgm_prefix("ProfileId:WebCGM ProfileEd:2.1 ColourClass:colour"),
        short(2, 2, &i16s(&[1])),
        short(5, 4, &[255, 0, 0]),
        short(4, 1, &i16s(&[1, 1, 10, 10])),
        webcgm_suffix(),
    ])
}

fn webcgm_missing_profile_id() -> Vec<u8> {
    cat(&[
        webcgm_prefix("ProfileEd:2.1 ColourClass:colour"),
        short(2, 2, &i16s(&[1])),
        short(5, 4, &[255, 0, 0]),
        short(4, 1, &i16s(&[1, 1, 10, 10])),
        webcgm_suffix(),
    ])
}

// ---- PDF ---------------------------------------------------------------

#[test]
fn pdf_conform_returns_a_diagnostics_v1_report() {
    let report = conform(&plain_pdf(), Format::Pdf, Some("pdfa4")).expect("lens runs");
    assert!(!report.is_valid());
    assert_eq!(report.producer.name, "eikogram-pdf");
    assert_eq!(report.profile.id, "pdf-a-4");
    let kinds: Vec<&str> = report
        .diagnostics()
        .iter()
        .map(|diagnostic| diagnostic.code.as_str())
        .collect();
    assert!(kinds.contains(&"PDFA4-001"), "{kinds:?}");
    assert!(kinds.contains(&"PDFA4-004"), "{kinds:?}");
    assert_eq!(report.summary.errors, report.diagnostics().len());
    let metadata = report
        .diagnostics()
        .iter()
        .find(|diagnostic| diagnostic.code == "PDFA4-004")
        .expect("missing metadata diagnostic");
    assert_eq!(metadata.requirement_id, "pdf.PDFA4-004");
    assert_eq!(
        metadata.citations[0].uri,
        "https://www.iso.org/obp/ui/#iso:std:iso:19005"
    );

    let parsed = Report::from_json(&report.to_json()).expect("report round-trips");
    assert_eq!(parsed, report);
}

#[test]
fn pdf_conform_validates_a_conforming_pdfa4() {
    let bytes = conforming_pdfa4();
    let report = conform(&bytes, Format::Pdf, Some("pdfa4")).expect("lens runs");
    assert!(report.is_valid(), "{report:?}");
    assert!(report.diagnostics().is_empty());

    let ua2 = conform(&bytes, Format::Pdf, Some("pdfua2")).expect("lens runs");
    assert!(!ua2.is_valid());
    assert_eq!(ua2.profile.id, "pdf-ua-2");
    assert!(ua2
        .diagnostics()
        .iter()
        .any(|diagnostic| diagnostic.code == "PDFUA2-002"));
}

#[test]
fn pdf_conform_without_a_profile_runs_the_structural_lens() {
    let report = conform(&plain_pdf(), Format::Pdf, None).expect("structural lens runs");
    assert!(report.is_valid());
    assert_eq!(report.profile.id, "structural");
    assert!(report.diagnostics().is_empty());
}

#[test]
fn pdf_profiles_accept_the_report_id_alias() {
    let bytes = plain_pdf();
    let by_name = conform(&bytes, Format::Pdf, Some("pdfa4")).expect("name resolves");
    let by_id = conform(&bytes, Format::Pdf, Some("pdf-a-4")).expect("id resolves");
    assert_eq!(by_name, by_id);
}

// ---- CGM ---------------------------------------------------------------

#[test]
fn cgm_conform_returns_a_webcgm_21_diagnostics_v1_report() {
    let report = conform(&valid_webcgm(), Format::Cgm, None).expect("lens runs");
    assert!(report.is_valid(), "{report:?}");
    assert_eq!(report.producer.name, "eikogram-cgm");
    assert_eq!(report.profile.id, "webcgm-2.1");
    assert!(report.diagnostics().is_empty());

    let failing = conform(&webcgm_missing_profile_id(), Format::Cgm, None).expect("lens runs");
    assert!(!failing.is_valid());
    let diagnostic = failing
        .diagnostics()
        .iter()
        .find(|diagnostic| diagnostic.code == "missing_profile_id")
        .expect("missing_profile_id diagnostic");
    assert_eq!(diagnostic.requirement_id, "webcgm.missing_profile_id");
    let Some(Location::Binary(location)) = &diagnostic.location else {
        panic!("missing binary location: {diagnostic:?}");
    };
    assert!(location.byte_offset.is_some());
    assert_eq!(
        Report::from_json(&failing.to_json()).expect("report round-trips"),
        failing
    );
}

#[test]
fn cgm_profile_accepts_the_name_and_the_report_id() {
    let bytes = valid_webcgm();
    let default = conform(&bytes, Format::Cgm, None).expect("default runs");
    assert_eq!(
        default,
        conform(&bytes, Format::Cgm, Some("webcgm21")).expect("name runs")
    );
    assert_eq!(
        default,
        conform(&bytes, Format::Cgm, Some("webcgm-2.1")).expect("id runs")
    );
}

// ---- PostScript --------------------------------------------------------

/// A faithful 100x100 PostScript page: a red-filled rectangle path. No
/// `%%LanguageLevel` header, so the lens defaults to Level 3.
const SIMPLE_PS: &[u8] = b"%!PS-Adobe-3.0\n\
%%BoundingBox: 0 0 100 100\n\
0.8 0 0 setrgbcolor\n\
newpath 10 20 moveto 40 20 lineto 40 50 lineto 10 50 lineto closepath fill\n\
showpage\n";

/// A PostScript program using the Level 3 `shfill` operator.
const LEVEL3_PS: &[u8] = b"%!PS-Adobe-3.0\n0 0 moveto shfill\n";

/// A DOS/Windows binary-preview EPS container carrying `program` at the
/// declared offset and length, with trailing bytes outside the program.
fn binary_eps(program: &[u8]) -> Vec<u8> {
    let mut eps = vec![0; 30];
    eps[..4].copy_from_slice(b"\xC5\xD0\xD3\xC6");
    eps[4..8].copy_from_slice(&30u32.to_le_bytes());
    eps[8..12].copy_from_slice(&(program.len() as u32).to_le_bytes());
    eps.extend_from_slice(program);
    eps.extend_from_slice(b"\xff\xfe");
    eps
}

#[test]
fn postscript_conform_returns_a_diagnostics_v1_report() {
    let report = conform(SIMPLE_PS, Format::Ps, None).expect("lens runs");
    assert!(report.is_valid(), "{report:?}");
    assert_eq!(report.producer.name, "eikogram-ps");
    assert_eq!(report.profile.id, "postscript-level-3");
    assert!(report.diagnostics().is_empty());
    let parsed = Report::from_json(&report.to_json()).expect("report round-trips");
    assert_eq!(parsed, report);

    for (profile, id) in [
        ("postscript-level-1", "postscript-level-1"),
        ("postscript-level-2", "postscript-level-2"),
        ("postscript-level-3", "postscript-level-3"),
    ] {
        let report = conform(SIMPLE_PS, Format::Ps, Some(profile)).expect("lens runs");
        assert!(report.is_valid(), "{profile}: {report:?}");
        assert_eq!(report.profile.id, id);
    }
}

#[test]
fn postscript_conform_flags_operators_above_the_target_level() {
    let report = conform(LEVEL3_PS, Format::Ps, Some("postscript-level-1")).expect("lens runs");
    assert!(!report.is_valid());
    assert_eq!(report.profile.id, "postscript-level-1");
    let diagnostic = report.diagnostics().first().expect("one finding");
    assert_eq!(diagnostic.code, "level");
    assert_eq!(
        diagnostic.requirement_id,
        "postscript.level.operator-available"
    );
    assert_eq!(
        diagnostic.message,
        "shfill is Level 3; this program targets Level 1"
    );
    assert!(diagnostic.citations[0].uri.starts_with("https://"));

    // At Level 3 the same operator is allowed.
    let level3 = conform(LEVEL3_PS, Format::Ps, Some("postscript-level-3")).expect("lens runs");
    assert!(level3.is_valid(), "{level3:?}");
}

#[test]
fn postscript_conform_defaults_from_the_language_level_header() {
    let source = b"%!PS-Adobe-3.0\n%%LanguageLevel: 2\n0 0 moveto shfill\n";
    let report = conform(source, Format::Ps, None).expect("lens runs");
    assert!(!report.is_valid());
    assert_eq!(report.profile.id, "postscript-level-2");
    let diagnostic = report.diagnostics().first().expect("one finding");
    assert_eq!(
        diagnostic.requirement_id,
        "postscript.level.operator-available"
    );

    // An explicit profile overrides the document header.
    let level3 = conform(source, Format::Ps, Some("postscript-level-3")).expect("lens runs");
    assert!(level3.is_valid(), "{level3:?}");
    assert_eq!(level3.profile.id, "postscript-level-3");
}

#[test]
fn postscript_grammar_failures_are_report_diagnostics() {
    let report = conform(b")", Format::Ps, None).expect("the lens runs on malformed source");
    assert!(!report.is_valid());
    assert_eq!(report.profile.id, "postscript-level-3");
    let diagnostic = report.diagnostics().first().expect("one grammar finding");
    assert_eq!(diagnostic.code, "grammar");
    assert_eq!(diagnostic.requirement_id, "postscript.grammar.syntax");

    // A grammar failure keeps an explicit valid level and does not consult
    // the source header.
    let report = conform(b")", Format::Ps, Some("postscript-level-1")).expect("the lens runs");
    assert_eq!(report.profile.id, "postscript-level-1");
    assert_eq!(report.diagnostics().len(), 1);
}

#[test]
fn postscript_conform_accepts_eps_and_binary_eps_programs() {
    let eps = b"%!PS-Adobe-3.0 EPSF-3.0\n%%BoundingBox: 0 0 100 100\nnewpath 10 20 moveto 40 50 lineto stroke\nshowpage\n";
    let report = conform(eps, Format::Ps, None).expect("lens runs on EPS");
    assert!(report.is_valid(), "{report:?}");

    let wrapped = binary_eps(SIMPLE_PS);
    let report =
        conform(&wrapped, Format::Ps, Some("postscript-level-1")).expect("lens runs on binary EPS");
    assert!(report.is_valid(), "{report:?}");
    assert_eq!(report.profile.id, "postscript-level-1");

    // A binary EPS wrapper whose declared range runs outside the file is a
    // decode failure, like a conversion of the same bytes.
    let error =
        conform(&wrapped[..8], Format::Ps, None).expect_err("truncated wrapper cannot decode");
    assert!(matches!(
        error,
        Error::Decode {
            format: Format::Ps,
            ..
        }
    ));
}

// ---- SVG ---------------------------------------------------------------

/// A clean static SVG: one red-filled rectangle in the SVG namespace.
const CLEAN_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\" \
viewBox=\"0 0 10 10\"><rect width=\"10\" height=\"10\" fill=\"#ff0000\"/></svg>";

/// An SVG carrying a `script` element.
const SCRIPT_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\">\
<script>alert(1)</script></svg>";

/// An SVG carrying the `onload` script event-handler attribute.
const ONLOAD_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\" \
onload=\"alert(1)\"><rect width=\"10\" height=\"10\"/></svg>";

/// An SVG carrying the `onclick` interaction event-handler attribute.
const ONCLICK_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\" \
onclick=\"alert(1)\"><rect width=\"10\" height=\"10\"/></svg>";

/// An SVG referencing a network image through `href`.
const EXTERNAL_HREF_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" \
height=\"10\"><image href=\"https://example.com/pixel.png\" width=\"10\" height=\"10\"/></svg>";

#[test]
fn svg_conform_returns_a_diagnostics_v1_report() {
    let report = conform(CLEAN_SVG.as_bytes(), Format::Svg, None).expect("lens runs");
    assert!(report.is_valid(), "{report:?}");
    assert_eq!(report.producer.name, "eikogram-svg");
    assert_eq!(report.profile.id, "svg_2_secure_static");
    assert!(report.diagnostics().is_empty());
    let parsed = Report::from_json(&report.to_json()).expect("report round-trips");
    assert_eq!(parsed, report);
}

#[test]
fn svg_profiles_accept_the_alias_and_default_to_the_primary_profile() {
    let bytes = CLEAN_SVG.as_bytes();
    let default = conform(bytes, Format::Svg, None).expect("default profile runs");
    assert_eq!(
        default,
        conform(bytes, Format::Svg, Some("svg_2_secure_static")).expect("id resolves")
    );
    assert_eq!(
        default,
        conform(bytes, Format::Svg, Some("svg-secure-static")).expect("alias resolves")
    );
}

#[test]
fn svg_conform_flags_script_elements_and_event_handlers() {
    let report = conform(SCRIPT_SVG.as_bytes(), Format::Svg, None).expect("lens runs");
    assert!(!report.is_valid());
    let diagnostic = report.diagnostics().first().expect("one finding");
    assert_eq!(diagnostic.requirement_id, "svg2.secure_static.script");
    assert_eq!(diagnostic.code, "validation");
    assert!(
        diagnostic
            .message
            .contains("element 'script' is not allowed"),
        "{}",
        diagnostic.message
    );

    let report = conform(ONLOAD_SVG.as_bytes(), Format::Svg, None).expect("lens runs");
    assert!(!report.is_valid());
    let diagnostic = report.diagnostics().first().expect("one finding");
    assert_eq!(diagnostic.requirement_id, "svg2.secure_static.script");
    assert_eq!(
        diagnostic
            .context
            .get("attribute")
            .and_then(|value| value.as_str()),
        Some("onload")
    );

    let report = conform(ONCLICK_SVG.as_bytes(), Format::Svg, None).expect("lens runs");
    assert!(!report.is_valid());
    let diagnostic = report.diagnostics().first().expect("one finding");
    assert_eq!(diagnostic.requirement_id, "svg2.secure_static.interaction");
    assert_eq!(
        diagnostic
            .context
            .get("attribute")
            .and_then(|value| value.as_str()),
        Some("onclick")
    );
}

#[test]
fn svg_conform_flags_external_references() {
    let report = conform(EXTERNAL_HREF_SVG.as_bytes(), Format::Svg, None).expect("lens runs");
    assert!(!report.is_valid());
    let diagnostic = report.diagnostics().first().expect("one finding");
    assert_eq!(
        diagnostic.requirement_id,
        "svg2.secure_static.external_reference"
    );
    assert_eq!(diagnostic.code, "reference_violation");
    assert_eq!(
        diagnostic
            .context
            .get("reference_type")
            .and_then(|value| value.as_str()),
        Some("ExternalUrlReference")
    );
    assert!(
        diagnostic.message.contains("https://example.com/pixel.png"),
        "{}",
        diagnostic.message
    );
    let parsed = Report::from_json(&report.to_json()).expect("report round-trips");
    assert_eq!(parsed, report);
}

#[test]
fn svg_conform_rejects_unparseable_input() {
    let malformed = "<svg xmlns=\"http://www.w3.org/2000/svg\"><rect></svg>";
    let error = conform(malformed.as_bytes(), Format::Svg, None)
        .expect_err("malformed XML cannot be validated");
    assert!(matches!(
        error,
        Error::Decode {
            format: Format::Svg,
            ..
        }
    ));
    assert!(error.to_string().starts_with("cannot decode svg input:"));

    let error =
        conform(b"<html/>", Format::Svg, None).expect_err("a non-svg root cannot be validated");
    assert!(matches!(
        error,
        Error::Decode {
            format: Format::Svg,
            ..
        }
    ));
}

// ---- PNG ---------------------------------------------------------------

/// A real RGBA-8 PNG (2x2, four opaque colours) encoded by eikopixel-png.
fn tiny_png() -> Vec<u8> {
    let rgba = [
        255u8, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 0, 255,
    ];
    eikopixel_png::encode_rgba8(2, 2, &rgba).expect("2x2 PNG fixture encodes")
}

fn png_chunk(kind: &[u8; 4], data: &[u8]) -> PngChunk {
    PngChunk {
        kind: *kind,
        data: data.to_vec(),
    }
}

fn png_ihdr(
    width: u32,
    height: u32,
    bit_depth: u8,
    color_type: u8,
    compression_method: u8,
    filter_method: u8,
    interlace_method: u8,
) -> PngChunk {
    png_chunk(
        b"IHDR",
        &PngIhdr {
            width,
            height,
            bit_depth,
            color_type,
            compression_method,
            filter_method,
            interlace_method,
        }
        .serialize(),
    )
}

/// A PNG byte stream carrying `chunks` in order, with valid framing and
/// recomputed CRCs (the eikopixel-png serializer prepends the signature).
fn png_from_chunks(chunks: Vec<PngChunk>) -> Vec<u8> {
    let ihdr = PngIhdr {
        width: 2,
        height: 2,
        bit_depth: 8,
        color_type: 6,
        compression_method: 0,
        filter_method: 0,
        interlace_method: 0,
    };
    PngModel { chunks, ihdr }.serialize()
}

/// The IHDR, IDAT and IEND chunks of the valid 2x2 fixture PNG.
fn png_parts() -> (PngChunk, PngChunk, PngChunk) {
    let chunks = PngModel::decode(&tiny_png())
        .expect("the fixture PNG decodes")
        .chunks;
    let mut ihdr = None;
    let mut idat = None;
    let mut iend = None;
    for chunk in chunks {
        if &chunk.kind == b"IHDR" {
            ihdr = Some(chunk);
        } else if &chunk.kind == b"IDAT" {
            idat = Some(chunk);
        } else if &chunk.kind == b"IEND" {
            iend = Some(chunk);
        }
    }
    (
        ihdr.expect("IHDR chunk"),
        idat.expect("IDAT chunk"),
        iend.expect("IEND chunk"),
    )
}

fn actl_chunk(num_frames: u32) -> PngChunk {
    let mut data = num_frames.to_be_bytes().to_vec();
    data.extend_from_slice(&0u32.to_be_bytes());
    png_chunk(b"acTL", &data)
}

fn fctl_chunk(sequence: u32, width: u32, height: u32) -> PngChunk {
    let mut data = Vec::new();
    data.extend_from_slice(&sequence.to_be_bytes());
    data.extend_from_slice(&width.to_be_bytes());
    data.extend_from_slice(&height.to_be_bytes());
    data.extend_from_slice(&0u32.to_be_bytes()); // x_offset
    data.extend_from_slice(&0u32.to_be_bytes()); // y_offset
    data.extend_from_slice(&0u16.to_be_bytes()); // delay_num
    data.extend_from_slice(&10u16.to_be_bytes()); // delay_den
    data.push(0); // dispose_op
    data.push(0); // blend_op
    png_chunk(b"fcTL", &data)
}

fn fdat_chunk(sequence: u32, payload: &[u8]) -> PngChunk {
    let mut data = sequence.to_be_bytes().to_vec();
    data.extend_from_slice(payload);
    png_chunk(b"fdAT", &data)
}

fn requirement_ids(report: &Report) -> Vec<&str> {
    report
        .diagnostics()
        .iter()
        .map(|diagnostic| diagnostic.requirement_id.as_str())
        .collect()
}

fn has_requirement(report: &Report, id: &str) -> bool {
    report
        .diagnostics()
        .iter()
        .any(|diagnostic| diagnostic.requirement_id == id)
}

#[test]
fn png_conform_returns_a_diagnostics_v1_report() {
    let report = conform(&tiny_png(), Format::Png, None).expect("lens runs");
    assert!(report.is_valid(), "{report:?}");
    assert_eq!(report.producer.name, "claricle");
    assert_eq!(report.producer.version, env!("CARGO_PKG_VERSION"));
    assert_eq!(report.profile.id, "png-1.2");
    assert_eq!(
        report.profile.citations[0].uri,
        claricle::png_conform::ISO_15948_URI
    );
    assert!(report.diagnostics().is_empty());
    let parsed = Report::from_json(&report.to_json()).expect("report round-trips");
    assert_eq!(parsed, report);
}

#[test]
fn png_profiles_accept_the_name_and_the_aliases() {
    let bytes = tiny_png();
    let default = conform(&bytes, Format::Png, None).expect("default profile runs");
    for name in ["png", "png-1.2", "png1"] {
        let report = conform(&bytes, Format::Png, Some(name)).expect("profile runs");
        assert_eq!(report, default, "{name}");
    }
}

#[test]
fn png_conform_flags_a_corrupted_chunk_crc() {
    let mut bytes = tiny_png();
    // The IHDR chunk starts at offset 8: length [8..12], type [12..16],
    // data [16..29], CRC [29..33]. Corrupt the first CRC byte.
    bytes[29] ^= 0xff;
    let report = conform(&bytes, Format::Png, None).expect("lens runs on a bad CRC");
    assert!(!report.is_valid());
    let diagnostic = report
        .diagnostics()
        .iter()
        .find(|diagnostic| diagnostic.requirement_id == "png.IHDR.crc")
        .expect("png.IHDR.crc diagnostic");
    assert_eq!(diagnostic.code, "integrity");
    assert_eq!(diagnostic.severity, Severity::Error);
    assert_eq!(
        diagnostic
            .context
            .get("chunk_type")
            .and_then(|value| value.as_str()),
        Some("IHDR")
    );
    assert_eq!(
        diagnostic
            .context
            .get("offset")
            .and_then(|value| value.as_u64()),
        Some(8)
    );
    assert_eq!(
        diagnostic
            .context
            .get("chunk_index")
            .and_then(|value| value.as_u64()),
        Some(0)
    );
    let Some(Location::Binary(location)) = &diagnostic.location else {
        panic!("missing binary location: {diagnostic:?}");
    };
    assert_eq!(location.byte_offset, Some(8));
    assert_eq!(location.record_type.as_deref(), Some("IHDR"));
    assert_eq!(location.record_index, Some(0));
    assert!(
        diagnostic.citations[0].uri.contains("REC-PNG-20031110"),
        "{:?}",
        diagnostic.citations
    );
    // The rest of the datastream is intact: the CRC finding is the only one.
    assert_eq!(requirement_ids(&report), ["png.IHDR.crc"]);

    // A corrupted IDAT CRC names the per-chunk requirement id.
    let full = tiny_png();
    let idat_start = 8 + 25;
    let idat_len = u32::from_be_bytes([
        full[idat_start],
        full[idat_start + 1],
        full[idat_start + 2],
        full[idat_start + 3],
    ]) as usize;
    let mut bytes = tiny_png();
    let crc_index = idat_start + 8 + idat_len;
    bytes[crc_index] ^= 0xff;
    let report = conform(&bytes, Format::Png, None).expect("lens runs on a bad IDAT CRC");
    assert_eq!(requirement_ids(&report), ["png.IDAT.crc"]);
}

#[test]
fn png_conform_flags_missing_ihdr() {
    let (_ihdr, idat, iend) = png_parts();
    let bytes = png_from_chunks(vec![idat, iend]);
    let report = conform(&bytes, Format::Png, None).expect("lens runs");
    assert!(!report.is_valid());
    assert!(
        has_requirement(&report, "png.IHDR.missing"),
        "{:?}",
        requirement_ids(&report)
    );
    assert!(has_requirement(&report, "png.IDAT.after-ihdr"));
    let missing = report
        .diagnostics()
        .iter()
        .find(|diagnostic| diagnostic.requirement_id == "png.IHDR.missing")
        .expect("missing IHDR diagnostic");
    assert_eq!(missing.code, "presence");
    assert!(
        missing.message.contains("Missing IHDR chunk"),
        "{}",
        missing.message
    );
    assert_eq!(
        missing
            .context
            .get("chunk_type")
            .and_then(|value| value.as_str()),
        Some("IHDR")
    );
    assert!(missing.location.is_none());
}

#[test]
fn png_conform_flags_invalid_ihdr_fields() {
    let (_ihdr, idat, iend) = png_parts();
    let cases: [(PngChunk, &str); 9] = [
        (png_ihdr(2, 2, 4, 2, 0, 0, 0), "png.IHDR.bit-depth"),
        (png_ihdr(2, 2, 8, 5, 0, 0, 0), "png.IHDR.color-type"),
        (png_ihdr(2, 2, 8, 6, 1, 0, 0), "png.IHDR.compression-method"),
        (png_ihdr(2, 2, 8, 6, 0, 1, 0), "png.IHDR.filter-method"),
        (png_ihdr(2, 2, 8, 6, 0, 0, 2), "png.IHDR.interlace-method"),
        (png_ihdr(0, 2, 8, 6, 0, 0, 0), "png.IHDR.width-zero"),
        (png_ihdr(2, 0, 8, 6, 0, 0, 0), "png.IHDR.height-zero"),
        (
            png_ihdr(0x8000_0000, 2, 8, 6, 0, 0, 0),
            "png.IHDR.width-recommended-max",
        ),
        (
            png_ihdr(10_000, 10_000, 8, 6, 0, 0, 0),
            "png.IHDR.pixel-limit",
        ),
    ];
    for (ihdr, expected) in cases {
        let bytes = png_from_chunks(vec![ihdr, idat.clone(), iend.clone()]);
        let report = conform(&bytes, Format::Png, None).expect("lens runs");
        assert!(!report.is_valid(), "{expected}");
        assert!(
            has_requirement(&report, expected),
            "{expected}: {:?}",
            requirement_ids(&report)
        );
    }
    // A width above 2^31-1 is the catalog's warning plus the pixel-limit error.
    let bytes = png_from_chunks(vec![png_ihdr(0x8000_0000, 2, 8, 6, 0, 0, 0), idat, iend]);
    let report = conform(&bytes, Format::Png, None).expect("lens runs");
    let width = report
        .diagnostics()
        .iter()
        .find(|diagnostic| diagnostic.requirement_id == "png.IHDR.width-recommended-max")
        .expect("width warning");
    assert_eq!(width.severity, Severity::Warning);
    let pixels = report
        .diagnostics()
        .iter()
        .find(|diagnostic| diagnostic.requirement_id == "png.IHDR.pixel-limit")
        .expect("pixel limit error");
    assert_eq!(pixels.severity, Severity::Error);
    assert_eq!(pixels.code, "policy");
}

#[test]
fn png_conform_flags_ihdr_length_and_position() {
    let (ihdr, idat, iend) = png_parts();

    // Wrong IHDR length.
    let bytes = png_from_chunks(vec![
        png_chunk(b"IHDR", &[0u8; 12]),
        idat.clone(),
        iend.clone(),
    ]);
    let report = conform(&bytes, Format::Png, None).expect("lens runs");
    assert_eq!(requirement_ids(&report), ["png.IHDR.length"]);

    // IHDR not first: an ancillary chunk precedes it.
    let bytes = png_from_chunks(vec![
        png_chunk(b"gAMA", &[0, 0, 0xb1, 0x8f]),
        ihdr.clone(),
        idat.clone(),
        iend.clone(),
    ]);
    let report = conform(&bytes, Format::Png, None).expect("lens runs");
    assert!(!report.is_valid());
    assert!(
        has_requirement(&report, "png.IHDR.first-chunk"),
        "{:?}",
        requirement_ids(&report)
    );

    // Duplicate IHDR.
    let bytes = png_from_chunks(vec![ihdr.clone(), ihdr, idat, iend]);
    let report = conform(&bytes, Format::Png, None).expect("lens runs");
    assert!(!report.is_valid());
    let diagnostic = report
        .diagnostics()
        .iter()
        .find(|diagnostic| diagnostic.requirement_id == "png.IHDR.single-instance")
        .expect("duplicate IHDR diagnostic");
    assert_eq!(diagnostic.code, "multiplicity");
    assert_eq!(
        diagnostic
            .context
            .get("chunk_index")
            .and_then(|value| value.as_u64()),
        Some(1)
    );
}

#[test]
fn png_conform_flags_missing_chunks_and_trailing_data() {
    let (ihdr, idat, iend) = png_parts();

    // Missing IDAT.
    let bytes = png_from_chunks(vec![ihdr.clone(), iend.clone()]);
    let report = conform(&bytes, Format::Png, None).expect("lens runs");
    assert!(!report.is_valid());
    assert!(
        has_requirement(&report, "png.IDAT.missing"),
        "{:?}",
        requirement_ids(&report)
    );
    assert!(has_requirement(&report, "png.IEND.after-idat"));

    // Missing IEND.
    let bytes = png_from_chunks(vec![ihdr.clone(), idat.clone()]);
    let report = conform(&bytes, Format::Png, None).expect("lens runs");
    assert!(!report.is_valid());
    assert_eq!(requirement_ids(&report), ["png.IEND.missing"]);

    // Trailing bytes after IEND.
    let mut bytes = tiny_png();
    bytes.extend_from_slice(b"junk");
    let report = conform(&bytes, Format::Png, None).expect("lens runs");
    assert!(!report.is_valid());
    let diagnostic = report
        .diagnostics()
        .iter()
        .find(|diagnostic| diagnostic.requirement_id == "png.IEND.last-chunk")
        .expect("trailing data diagnostic");
    assert_eq!(diagnostic.code, "ordering");
    assert_eq!(
        diagnostic
            .context
            .get("trailing_bytes")
            .and_then(|value| value.as_u64()),
        Some(4)
    );

    // A second IEND chunk after the first.
    let mut bytes = tiny_png();
    let appended = png_from_chunks(vec![iend]);
    bytes.extend_from_slice(&appended[8..]);
    let report = conform(&bytes, Format::Png, None).expect("lens runs");
    let diagnostic = report
        .diagnostics()
        .iter()
        .find(|diagnostic| diagnostic.requirement_id == "png.IEND.last-chunk")
        .expect("duplicate IEND diagnostic");
    assert!(
        diagnostic.message.contains("second IEND"),
        "{}",
        diagnostic.message
    );
}

#[test]
fn png_conform_flags_truncated_and_oversized_chunks() {
    let (ihdr, idat, _iend) = png_parts();

    // A truncated chunk header: two complete chunks plus three stray bytes.
    let mut bytes = png_from_chunks(vec![ihdr, idat]);
    bytes.extend_from_slice(&[0x00, 0x01, 0x02]);
    let report = conform(&bytes, Format::Png, None).expect("lens runs");
    assert!(!report.is_valid());
    let diagnostic = report
        .diagnostics()
        .iter()
        .find(|diagnostic| diagnostic.requirement_id == "all.chunk.truncated")
        .expect("truncated header diagnostic");
    assert_eq!(diagnostic.code, "length");
    assert_eq!(
        diagnostic
            .context
            .get("offset")
            .and_then(|value| value.as_u64()),
        Some(bytes.len() as u64 - 3)
    );

    // A chunk whose declared length runs past the end of the file: cut the
    // 2x2 PNG in the middle of its IDAT data.
    let full = tiny_png();
    let idat_start = 8 + 25;
    let report = conform(&full[..idat_start + 9], Format::Png, None).expect("lens runs");
    assert!(!report.is_valid());
    let diagnostic = report
        .diagnostics()
        .iter()
        .find(|diagnostic| diagnostic.requirement_id == "all.chunk.length-exceeds-data")
        .expect("length overrun diagnostic");
    assert_eq!(diagnostic.code, "length");
    assert_eq!(
        diagnostic
            .context
            .get("chunk_type")
            .and_then(|value| value.as_str()),
        Some("IDAT")
    );

    // A declared length above the 2^31-1 maximum.
    let mut bytes = tiny_png();
    bytes[8..12].copy_from_slice(&u32::MAX.to_be_bytes());
    let report = conform(&bytes, Format::Png, None).expect("lens runs");
    assert!(!report.is_valid());
    let diagnostic = report
        .diagnostics()
        .iter()
        .find(|diagnostic| diagnostic.requirement_id == "all.chunk.length-exceeds-limit")
        .expect("length over limit diagnostic");
    assert_eq!(
        diagnostic
            .context
            .get("declared_length")
            .and_then(|value| value.as_u64()),
        Some(u64::from(u32::MAX))
    );
}

#[test]
fn png_conform_flags_chunk_type_and_critical_chunk_errors() {
    let (ihdr, idat, iend) = png_parts();

    // An unknown critical chunk.
    let bytes = png_from_chunks(vec![
        ihdr.clone(),
        png_chunk(b"ABCD", &[1, 2, 3]),
        idat.clone(),
        iend.clone(),
    ]);
    let report = conform(&bytes, Format::Png, None).expect("lens runs");
    assert!(!report.is_valid());
    let diagnostic = report
        .diagnostics()
        .iter()
        .find(|diagnostic| diagnostic.requirement_id == "png.chunk.unknown-critical")
        .expect("unknown critical diagnostic");
    assert_eq!(diagnostic.code, "presence");
    assert_eq!(
        diagnostic
            .context
            .get("chunk_type")
            .and_then(|value| value.as_str()),
        Some("ABCD")
    );
    assert_eq!(requirement_ids(&report), ["png.chunk.unknown-critical"]);

    // A chunk type of four NUL bytes: not four ASCII letters.
    let bytes = png_from_chunks(vec![
        ihdr.clone(),
        png_chunk(&[0, 0, 0, 0], &[]),
        idat.clone(),
        iend.clone(),
    ]);
    let report = conform(&bytes, Format::Png, None).expect("lens runs");
    assert!(!report.is_valid());
    assert!(
        has_requirement(&report, "png.chunk.type-characters"),
        "{:?}",
        requirement_ids(&report)
    );

    // A lowercase third letter sets the reserved bit.
    let bytes = png_from_chunks(vec![ihdr, png_chunk(b"iDot", &[]), idat, iend]);
    let report = conform(&bytes, Format::Png, None).expect("lens runs");
    assert!(!report.is_valid());
    assert!(
        has_requirement(&report, "png.chunk.reserved-bit"),
        "{:?}",
        requirement_ids(&report)
    );
}

#[test]
fn png_conform_flags_idat_structure() {
    let (ihdr, idat, iend) = png_parts();

    // A non-IDAT chunk between IDAT chunks.
    let bytes = png_from_chunks(vec![
        ihdr.clone(),
        idat.clone(),
        png_chunk(b"tEXt", b"k\0v"),
        idat.clone(),
        iend.clone(),
    ]);
    let report = conform(&bytes, Format::Png, None).expect("lens runs");
    assert!(!report.is_valid());
    assert_eq!(requirement_ids(&report), ["png.IDAT.contiguous"]);

    // An empty IDAT chunk.
    let bytes = png_from_chunks(vec![ihdr.clone(), png_chunk(b"IDAT", &[]), iend.clone()]);
    let report = conform(&bytes, Format::Png, None).expect("lens runs");
    assert!(!report.is_valid());
    assert!(
        has_requirement(&report, "png.IDAT.empty"),
        "{:?}",
        requirement_ids(&report)
    );

    // An IDAT before IHDR.
    let bytes = png_from_chunks(vec![idat, ihdr, iend]);
    let report = conform(&bytes, Format::Png, None).expect("lens runs");
    assert!(!report.is_valid());
    assert!(
        has_requirement(&report, "png.IDAT.after-ihdr"),
        "{:?}",
        requirement_ids(&report)
    );
}

#[test]
fn png_conform_flags_plte_rules_for_indexed_color() {
    let (_ihdr, idat, iend) = png_parts();

    // A valid indexed-color PNG: 1-bit palette with two entries before IDAT.
    let bytes = png_from_chunks(vec![
        png_ihdr(2, 2, 1, 3, 0, 0, 0),
        png_chunk(b"PLTE", &[255, 0, 0, 0, 255, 0]),
        idat.clone(),
        iend.clone(),
    ]);
    let report = conform(&bytes, Format::Png, None).expect("lens runs");
    assert!(report.is_valid(), "{report:?}");
    assert!(report.diagnostics().is_empty());

    // Indexed color without PLTE.
    let bytes = png_from_chunks(vec![
        png_ihdr(2, 2, 8, 3, 0, 0, 0),
        idat.clone(),
        iend.clone(),
    ]);
    let report = conform(&bytes, Format::Png, None).expect("lens runs");
    assert!(!report.is_valid());
    assert!(
        has_requirement(&report, "png.PLTE.missing"),
        "{:?}",
        requirement_ids(&report)
    );
    assert!(has_requirement(&report, "png.IDAT.after-plte"));

    // Indexed color with PLTE after IDAT.
    let bytes = png_from_chunks(vec![
        png_ihdr(2, 2, 8, 3, 0, 0, 0),
        idat.clone(),
        png_chunk(b"PLTE", &[1, 2, 3]),
        iend.clone(),
    ]);
    let report = conform(&bytes, Format::Png, None).expect("lens runs");
    assert!(!report.is_valid());
    assert!(
        has_requirement(&report, "png.IDAT.after-plte"),
        "{:?}",
        requirement_ids(&report)
    );

    // PLTE on grayscale is forbidden.
    let bytes = png_from_chunks(vec![
        png_ihdr(2, 2, 8, 0, 0, 0, 0),
        png_chunk(b"PLTE", &[1, 2, 3]),
        idat.clone(),
        iend.clone(),
    ]);
    let report = conform(&bytes, Format::Png, None).expect("lens runs");
    assert!(
        has_requirement(&report, "png.PLTE.color-type-grayscale"),
        "{:?}",
        requirement_ids(&report)
    );

    // PLTE length must be a multiple of 3 and carry 1..=256 entries.
    let bytes = png_from_chunks(vec![
        png_ihdr(2, 2, 8, 6, 0, 0, 0),
        png_chunk(b"PLTE", &[1, 2, 3, 4]),
        idat.clone(),
        iend.clone(),
    ]);
    let report = conform(&bytes, Format::Png, None).expect("lens runs");
    assert!(
        has_requirement(&report, "png.PLTE.length-multiple-of-3"),
        "{:?}",
        requirement_ids(&report)
    );

    let bytes = png_from_chunks(vec![
        png_ihdr(2, 2, 8, 6, 0, 0, 0),
        png_chunk(b"PLTE", &[]),
        idat.clone(),
        iend.clone(),
    ]);
    let report = conform(&bytes, Format::Png, None).expect("lens runs");
    assert!(
        has_requirement(&report, "png.PLTE.entries-none"),
        "{:?}",
        requirement_ids(&report)
    );

    let mut too_many = vec![0u8; 257 * 3];
    too_many[0] = 1;
    let bytes = png_from_chunks(vec![
        png_ihdr(2, 2, 8, 6, 0, 0, 0),
        png_chunk(b"PLTE", &too_many),
        idat.clone(),
        iend.clone(),
    ]);
    let report = conform(&bytes, Format::Png, None).expect("lens runs");
    assert!(
        has_requirement(&report, "png.PLTE.entries-max"),
        "{:?}",
        requirement_ids(&report)
    );

    // Four entries for a 1-bit indexed image exceeds 2^bit_depth.
    let bytes = png_from_chunks(vec![
        png_ihdr(2, 2, 1, 3, 0, 0, 0),
        png_chunk(b"PLTE", &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]),
        idat.clone(),
        iend.clone(),
    ]);
    let report = conform(&bytes, Format::Png, None).expect("lens runs");
    assert!(
        has_requirement(&report, "png.PLTE.entries-vs-bit-depth"),
        "{:?}",
        requirement_ids(&report)
    );

    // PLTE after IDAT on a truecolor image.
    let bytes = png_from_chunks(vec![
        png_ihdr(2, 2, 8, 6, 0, 0, 0),
        idat.clone(),
        png_chunk(b"PLTE", &[1, 2, 3]),
        iend.clone(),
    ]);
    let report = conform(&bytes, Format::Png, None).expect("lens runs");
    assert!(
        has_requirement(&report, "png.PLTE.after-idat"),
        "{:?}",
        requirement_ids(&report)
    );

    // Duplicate PLTE.
    let bytes = png_from_chunks(vec![
        png_ihdr(2, 2, 8, 3, 0, 0, 0),
        png_chunk(b"PLTE", &[1, 2, 3]),
        png_chunk(b"PLTE", &[4, 5, 6]),
        idat,
        iend,
    ]);
    let report = conform(&bytes, Format::Png, None).expect("lens runs");
    assert!(
        has_requirement(&report, "png.PLTE.single-instance"),
        "{:?}",
        requirement_ids(&report)
    );
}

#[test]
fn png_conform_checks_trns_and_apng_chunks() {
    let (ihdr, idat, iend) = png_parts();

    // tRNS length for truecolor is 6 bytes.
    let bytes = png_from_chunks(vec![
        png_ihdr(2, 2, 8, 2, 0, 0, 0),
        png_chunk(b"tRNS", &[0, 1]),
        idat.clone(),
        iend.clone(),
    ]);
    let report = conform(&bytes, Format::Png, None).expect("lens runs");
    assert!(
        has_requirement(&report, "png.tRNS.length"),
        "{:?}",
        requirement_ids(&report)
    );

    // tRNS is forbidden for color types carrying alpha.
    let bytes = png_from_chunks(vec![
        ihdr.clone(),
        png_chunk(b"tRNS", &[0, 1, 0, 2, 0, 3]),
        idat.clone(),
        iend.clone(),
    ]);
    let report = conform(&bytes, Format::Png, None).expect("lens runs");
    assert!(
        has_requirement(&report, "png.tRNS.color-type-alpha"),
        "{:?}",
        requirement_ids(&report)
    );

    // tRNS must precede IDAT.
    let bytes = png_from_chunks(vec![
        png_ihdr(2, 2, 8, 2, 0, 0, 0),
        idat.clone(),
        png_chunk(b"tRNS", &[0, 1, 0, 2, 0, 3]),
        iend.clone(),
    ]);
    let report = conform(&bytes, Format::Png, None).expect("lens runs");
    assert!(
        has_requirement(&report, "png.tRNS.before-idat"),
        "{:?}",
        requirement_ids(&report)
    );

    // Duplicate tRNS.
    let bytes = png_from_chunks(vec![
        png_ihdr(2, 2, 8, 2, 0, 0, 0),
        png_chunk(b"tRNS", &[0, 1, 0, 2, 0, 3]),
        png_chunk(b"tRNS", &[0, 1, 0, 2, 0, 3]),
        idat.clone(),
        iend.clone(),
    ]);
    let report = conform(&bytes, Format::Png, None).expect("lens runs");
    assert!(
        has_requirement(&report, "png.tRNS.single-instance"),
        "{:?}",
        requirement_ids(&report)
    );

    // Indexed tRNS longer than the palette.
    let bytes = png_from_chunks(vec![
        png_ihdr(2, 2, 8, 3, 0, 0, 0),
        png_chunk(b"PLTE", &[1, 2, 3]),
        png_chunk(b"tRNS", &[0, 1]),
        idat.clone(),
        iend.clone(),
    ]);
    let report = conform(&bytes, Format::Png, None).expect("lens runs");
    assert!(
        has_requirement(&report, "png.tRNS.entries-exceed-palette"),
        "{:?}",
        requirement_ids(&report)
    );

    // tRNS before PLTE on an indexed-color image.
    let bytes = png_from_chunks(vec![
        png_ihdr(2, 2, 8, 3, 0, 0, 0),
        png_chunk(b"tRNS", &[0]),
        png_chunk(b"PLTE", &[1, 2, 3]),
        idat.clone(),
        iend.clone(),
    ]);
    let report = conform(&bytes, Format::Png, None).expect("lens runs");
    assert!(
        has_requirement(&report, "png.tRNS.after-plte"),
        "{:?}",
        requirement_ids(&report)
    );

    // APNG: acTL with num_frames zero.
    let bytes = png_from_chunks(vec![
        ihdr.clone(),
        actl_chunk(0),
        idat.clone(),
        iend.clone(),
    ]);
    let report = conform(&bytes, Format::Png, None).expect("lens runs");
    assert!(
        has_requirement(&report, "apng.acTL.num-frames-zero"),
        "{:?}",
        requirement_ids(&report)
    );

    // APNG: acTL after IDAT.
    let bytes = png_from_chunks(vec![
        ihdr.clone(),
        idat.clone(),
        actl_chunk(1),
        iend.clone(),
    ]);
    let report = conform(&bytes, Format::Png, None).expect("lens runs");
    assert!(
        has_requirement(&report, "apng.acTL.before-idat"),
        "{:?}",
        requirement_ids(&report)
    );

    // APNG: fcTL and fdAT require acTL.
    let bytes = png_from_chunks(vec![
        ihdr.clone(),
        fctl_chunk(0, 2, 2),
        idat.clone(),
        iend.clone(),
    ]);
    let report = conform(&bytes, Format::Png, None).expect("lens runs");
    assert!(
        has_requirement(&report, "apng.fcTL.requires-actl"),
        "{:?}",
        requirement_ids(&report)
    );

    let bytes = png_from_chunks(vec![ihdr, fdat_chunk(0, &[1, 2]), idat, iend]);
    let report = conform(&bytes, Format::Png, None).expect("lens runs");
    assert!(
        has_requirement(&report, "apng.fdAT.requires-actl"),
        "{:?}",
        requirement_ids(&report)
    );
}

#[test]
fn png_conform_accepts_a_minimal_apng_datastream() {
    let (ihdr, idat, iend) = png_parts();
    let bytes = png_from_chunks(vec![
        ihdr,
        actl_chunk(2),
        fctl_chunk(0, 2, 2),
        idat,
        fctl_chunk(1, 2, 2),
        fdat_chunk(2, &[0x78, 0x9c]),
        iend,
    ]);
    let report = conform(&bytes, Format::Png, None).expect("lens runs");
    assert!(report.is_valid(), "{report:?}");
    assert!(report.diagnostics().is_empty());
}

#[test]
fn png_conform_flags_non_png_signatures_as_report_findings() {
    let report =
        conform(b"anything", Format::Png, None).expect("a non-PNG signature is a report finding");
    assert!(!report.is_valid());
    assert_eq!(report.producer.name, "claricle");
    assert_eq!(report.profile.id, "png-1.2");
    let diagnostic = report.diagnostics().first().expect("signature diagnostic");
    assert_eq!(diagnostic.requirement_id, "all.signature.unknown");
    assert_eq!(diagnostic.code, "presence");
    assert_eq!(
        diagnostic
            .context
            .get("offset")
            .and_then(|value| value.as_u64()),
        Some(0)
    );

    let empty = conform(b"", Format::Png, None).expect("an empty input is a report finding");
    assert!(!empty.is_valid());
    assert_eq!(requirement_ids(&empty), ["all.signature.unknown"]);
    assert!(empty.diagnostics()[0]
        .message
        .contains("shorter than the 8-byte PNG signature"));

    let mng = b"\x8aMNG\r\n\x1a\n\x00\x00\x00\x00";
    let report = conform(mng, Format::Png, None).expect("MNG is detected, not decoded");
    assert!(!report.is_valid());
    assert_eq!(requirement_ids(&report), ["png.signature.unsupported"]);
    assert!(report.diagnostics()[0].message.contains("MNG datastream"));

    let jng = b"\x8bJNG\r\n\x1a\n\x00\x00\x00\x00";
    let report = conform(jng, Format::Png, None).expect("JNG is detected, not decoded");
    assert_eq!(requirement_ids(&report), ["png.signature.unsupported"]);
    assert!(report.diagnostics()[0].message.contains("JNG datastream"));
}

#[test]
fn png_conform_rejects_unknown_profiles_listing_the_known_profiles() {
    let bytes = tiny_png();
    let error =
        conform(&bytes, Format::Png, Some("pngcheck")).expect_err("pngcheck is not defined");
    assert_eq!(
        error,
        Error::UnknownProfile {
            format: Format::Png,
            profile: "pngcheck".to_string()
        }
    );
    let message = error.to_string();
    assert!(
        message.contains("unknown profile `pngcheck` for png"),
        "{message}"
    );
    assert!(
        message.contains("known profiles: png, png-1.2, png1"),
        "{message}"
    );

    // The profile is resolved before the bytes are inspected.
    let error = conform(b"not a png", Format::Png, Some("pngcheck"))
        .expect_err("the profile is resolved before the bytes");
    assert!(matches!(error, Error::UnknownProfile { .. }));
}

#[test]
fn png_conform_is_deterministic() {
    let (ihdr, idat, _iend) = png_parts();
    let mut bytes = png_from_chunks(vec![ihdr.clone(), ihdr, idat]);
    bytes[29] ^= 0xff;
    bytes.extend_from_slice(b"trailing");
    let first = conform(&bytes, Format::Png, None).expect("lens runs");
    let second = conform(&bytes, Format::Png, None).expect("lens runs");
    assert!(!first.is_valid());
    assert_eq!(first, second);
    assert_eq!(first.to_json(), second.to_json());
    assert_eq!(
        Report::from_json(&first.to_json()).expect("report round-trips"),
        first
    );
}

// ---- EMF ---------------------------------------------------------------

const EMF_SIGNATURE: u32 = 0x464D_4520;

/// An 88-byte EMR_HEADER record with valid fields: non-empty bounds and
/// frame, the `" EMF"` signature, the supported version, non-positive-check
/// device and millimeter sizes, and the given header counters.
fn emf_header(n_size: u32, n_bytes: u32, n_records: u32) -> Vec<u8> {
    let mut out = Vec::new();
    let word = |out: &mut Vec<u8>, value: u32| out.extend_from_slice(&value.to_le_bytes());
    word(&mut out, 1); // EMR_HEADER
    word(&mut out, n_size);
    for value in [0i32, 0, 10, 10] {
        word(&mut out, value as u32);
    }
    for value in [0i32, 0, 100, 100] {
        word(&mut out, value as u32);
    }
    word(&mut out, EMF_SIGNATURE);
    word(&mut out, 0x0001_0000);
    word(&mut out, n_bytes);
    word(&mut out, n_records);
    out.extend_from_slice(&1u16.to_le_bytes()); // nHandles
    out.extend_from_slice(&0u16.to_le_bytes()); // Reserved
    word(&mut out, 0); // nDescription
    word(&mut out, 0); // offDescription
    word(&mut out, 0); // nPalEntries
    for value in [10i32, 10] {
        word(&mut out, value as u32);
    }
    for value in [3i32, 3] {
        word(&mut out, value as u32);
    }
    assert_eq!(out.len(), 88);
    out
}

/// The 20-byte EMR_EOF record (SizeLast equals Size).
fn emf_eof() -> Vec<u8> {
    let mut out = Vec::new();
    for value in [14u32, 20, 0, 0, 20] {
        out.extend_from_slice(&value.to_le_bytes());
    }
    out
}

/// A minimal valid EMF: an 88-byte EMR_HEADER and a 20-byte EMR_EOF.
fn minimal_emf() -> Vec<u8> {
    let mut bytes = emf_header(88, 108, 2);
    bytes.extend_from_slice(&emf_eof());
    bytes
}

/// A raw EMF record of `record_type` carrying `payload` bytes.
fn emf_record(record_type: u32, payload: &[u8]) -> Vec<u8> {
    let size = 8 + payload.len();
    let mut out = Vec::new();
    out.extend_from_slice(&record_type.to_le_bytes());
    out.extend_from_slice(&(size as u32).to_le_bytes());
    out.extend_from_slice(payload);
    out
}

/// An EMF document with `extension` bytes after the 88-byte fixed header
/// (header extensions or padding) and `records` after the header record.
/// Header `nSize`, `Bytes` and `Records` match the assembled bytes.
fn emf_document(extension: &[u8], records: &[Vec<u8>]) -> Vec<u8> {
    let n_size = 88 + extension.len();
    let total: usize = n_size + records.iter().map(Vec::len).sum::<usize>();
    let mut bytes = emf_header(n_size as u32, total as u32, 1 + records.len() as u32);
    bytes.extend_from_slice(extension);
    for record in records {
        bytes.extend_from_slice(record);
    }
    bytes
}

fn patch_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

#[test]
fn emf_conform_returns_a_diagnostics_v1_report() {
    let report = conform(&minimal_emf(), Format::Emf, None).expect("lens runs");
    assert!(report.is_valid(), "{report:?}");
    assert_eq!(report.producer.name, "claricle");
    assert_eq!(report.producer.version, env!("CARGO_PKG_VERSION"));
    assert_eq!(report.profile.id, "emf");
    assert_eq!(
        report.profile.citations[0].uri,
        claricle::emf_conform::MS_EMF_URI
    );
    assert!(report.diagnostics().is_empty());
    let parsed = Report::from_json(&report.to_json()).expect("report round-trips");
    assert_eq!(parsed, report);
}

#[test]
fn emf_profiles_accept_the_structural_strict_and_tolerant_names() {
    let bytes = minimal_emf();
    let default = conform(&bytes, Format::Emf, None).expect("default profile runs");
    assert_eq!(default.profile.id, "emf");
    assert_eq!(
        conform(&bytes, Format::Emf, Some("emf")).expect("the emf profile runs"),
        default
    );
    let strict = conform(&bytes, Format::Emf, Some("emf-strict")).expect("emf-strict runs");
    assert_eq!(strict.profile.id, "emf-strict");
    assert!(strict.is_valid());
    assert!(strict.diagnostics().is_empty());
    let tolerant = conform(&bytes, Format::Emf, Some("emf-tolerant")).expect("emf-tolerant runs");
    assert_eq!(tolerant.profile.id, "emf-tolerant");
    assert!(tolerant.is_valid());
    assert!(tolerant.diagnostics().is_empty());

    let error = conform(&bytes, Format::Emf, Some("emf-loose")).expect_err("unknown profile");
    assert_eq!(
        error,
        Error::UnknownProfile {
            format: Format::Emf,
            profile: "emf-loose".to_string()
        }
    );
    let message = error.to_string();
    assert!(
        message.contains("unknown profile `emf-loose` for emf"),
        "{message}"
    );
    assert!(
        message.contains("known profiles: emf, emf-strict, emf-tolerant"),
        "{message}"
    );

    // The profile is resolved before the bytes are inspected.
    let error = conform(b"not an emf", Format::Emf, Some("emf-loose"))
        .expect_err("the profile is resolved before the bytes");
    assert!(matches!(error, Error::UnknownProfile { .. }));
}

#[test]
fn emf_conform_reports_non_emf_inputs_as_findings() {
    let report = conform(b"", Format::Emf, None).expect("an empty input is a report finding");
    assert!(!report.is_valid());
    assert_eq!(requirement_ids(&report), ["emf.header.signature"]);
    assert!(report.diagnostics()[0].message.contains("0 byte(s)"));

    let report = conform(b"not an emf", Format::Emf, None).expect("garbage is a report finding");
    assert!(!report.is_valid());
    assert_eq!(requirement_ids(&report), ["emf.header.signature"]);
    assert_eq!(report.diagnostics()[0].code, "signature");

    // A WMF container is detected and reported as not EMF.
    let mut wmf = 0x9AC6_CDD7u32.to_le_bytes().to_vec();
    wmf.resize(32, 0);
    let report = conform(&wmf, Format::Emf, None).expect("a WMF input is a report finding");
    assert!(!report.is_valid());
    assert_eq!(requirement_ids(&report), ["emf.header.signature"]);
    assert!(
        report.diagnostics()[0].message.contains("WMF"),
        "{}",
        report.diagnostics()[0].message
    );
}

#[test]
fn emf_conform_flags_invalid_header_fields() {
    // A wrong RecordSignature is a finding (detection fails before the
    // header decodes).
    let mut bytes = minimal_emf();
    bytes[40] ^= 0xff;
    let report = conform(&bytes, Format::Emf, None).expect("the lens reports a bad signature");
    assert!(!report.is_valid());
    assert_eq!(requirement_ids(&report), ["emf.header.signature"]);
    let diagnostic = &report.diagnostics()[0];
    assert_eq!(diagnostic.code, "signature");
    assert_eq!(diagnostic.severity, Severity::Error);
    assert_eq!(
        diagnostic.context.get("offset").and_then(|v| v.as_u64()),
        Some(40)
    );
    assert_eq!(
        diagnostic.context.get("field").and_then(|v| v.as_str()),
        Some("signature")
    );
    assert_eq!(
        diagnostic.context.get("expected").and_then(|v| v.as_str()),
        Some("0x464D4520")
    );
    assert!(
        diagnostic.citations[0].uri.contains("ms-emf"),
        "{:?}",
        diagnostic.citations
    );
    assert!(
        diagnostic.citations[0]
            .label
            .as_deref()
            .is_some_and(|label| label.contains("MS-EMF 2.2.9")),
        "{:?}",
        diagnostic.citations
    );
    let Some(Location::Binary(location)) = &diagnostic.location else {
        panic!("missing binary location: {diagnostic:?}");
    };
    assert_eq!(location.byte_offset, Some(40));
    assert_eq!(location.record_index, Some(0));
    assert_eq!(location.record_type.as_deref(), Some("1"));

    // A wrong Version.
    let mut bytes = minimal_emf();
    patch_u32(&mut bytes, 44, 0x0002_0000);
    let report = conform(&bytes, Format::Emf, None).expect("lens runs");
    assert!(!report.is_valid());
    assert_eq!(requirement_ids(&report), ["emf.header.version"]);
    assert_eq!(report.diagnostics()[0].code, "header_version");
    assert_eq!(
        report.diagnostics()[0]
            .context
            .get("actual")
            .and_then(|v| v.as_str()),
        Some("0x00020000")
    );

    // A non-zero Reserved field.
    let mut bytes = minimal_emf();
    bytes[58..60].copy_from_slice(&1u16.to_le_bytes());
    let report = conform(&bytes, Format::Emf, None).expect("lens runs");
    assert!(!report.is_valid());
    assert_eq!(requirement_ids(&report), ["emf.header.reserved"]);
    assert_eq!(report.diagnostics()[0].code, "reserved");

    // Header Records count mismatch.
    let mut bytes = minimal_emf();
    patch_u32(&mut bytes, 52, 99);
    let report = conform(&bytes, Format::Emf, None).expect("lens runs");
    assert!(!report.is_valid());
    assert_eq!(requirement_ids(&report), ["emf.header.records-count"]);
    let diagnostic = &report.diagnostics()[0];
    assert_eq!(diagnostic.code, "records_mismatch");
    assert_eq!(
        diagnostic.context.get("field").and_then(|v| v.as_str()),
        Some("records")
    );
    assert_eq!(
        diagnostic.context.get("expected").and_then(|v| v.as_u64()),
        Some(2)
    );
    assert_eq!(
        diagnostic.context.get("actual").and_then(|v| v.as_u64()),
        Some(99)
    );
    assert_eq!(
        diagnostic.context.get("offset").and_then(|v| v.as_u64()),
        Some(52)
    );

    // Header Bytes mismatch.
    let mut bytes = minimal_emf();
    patch_u32(&mut bytes, 48, 99);
    let report = conform(&bytes, Format::Emf, None).expect("lens runs");
    assert!(!report.is_valid());
    assert_eq!(requirement_ids(&report), ["emf.header.bytes"]);
    let diagnostic = &report.diagnostics()[0];
    assert_eq!(diagnostic.code, "bytes_mismatch");
    assert_eq!(
        diagnostic.context.get("declared").and_then(|v| v.as_u64()),
        Some(99)
    );
    assert_eq!(
        diagnostic.context.get("expected").and_then(|v| v.as_u64()),
        Some(108)
    );
    assert_eq!(
        diagnostic.context.get("actual").and_then(|v| v.as_u64()),
        Some(99)
    );

    // Header nSize not a multiple of 4 (a 110-byte header with extension
    // fields).
    let bytes = emf_document(&[0u8; 22], &[emf_eof()]);
    let report = conform(&bytes, Format::Emf, None).expect("lens runs");
    assert_eq!(requirement_ids(&report), ["emf.header.size"]);
    let diagnostic = &report.diagnostics()[0];
    assert_eq!(diagnostic.code, "header_size");
    assert_eq!(
        diagnostic.context.get("field").and_then(|v| v.as_str()),
        Some("size")
    );
    assert_eq!(
        diagnostic.context.get("actual").and_then(|v| v.as_u64()),
        Some(110)
    );
    assert_eq!(
        diagnostic.context.get("offset").and_then(|v| v.as_u64()),
        Some(4)
    );

    // Header nSize below the 88-byte fixed part: a parse failure finding.
    let mut bytes = minimal_emf();
    patch_u32(&mut bytes, 4, 80);
    let report = conform(&bytes, Format::Emf, None).expect("a bad header size is a finding");
    assert!(!report.is_valid());
    assert_eq!(requirement_ids(&report), ["emf.header.size"]);
    assert!(
        report.diagnostics()[0].message.contains("80"),
        "{}",
        report.diagnostics()[0].message
    );
    assert!(
        report.diagnostics()[0].message.contains("88"),
        "{}",
        report.diagnostics()[0].message
    );

    // The first record is not EMR_HEADER, though the signature is present.
    let mut bytes = minimal_emf();
    patch_u32(&mut bytes, 0, 14);
    let report = conform(&bytes, Format::Emf, None).expect("a bad first record type is a finding");
    assert!(!report.is_valid());
    assert_eq!(requirement_ids(&report), ["emf.record.header-first"]);
    assert_eq!(report.diagnostics()[0].code, "header_first");
    assert!(report.diagnostics()[0]
        .message
        .contains("is not EMR_HEADER"));
}

#[test]
fn emf_conform_flags_geometry_and_device() {
    // Inverted Bounds (left > right).
    let mut bytes = minimal_emf();
    patch_u32(&mut bytes, 8, 20);
    patch_u32(&mut bytes, 16, 10);
    let report = conform(&bytes, Format::Emf, None).expect("lens runs");
    assert!(!report.is_valid());
    assert_eq!(requirement_ids(&report), ["emf.header.bounds"]);
    let diagnostic = &report.diagnostics()[0];
    assert_eq!(diagnostic.code, "bounds");
    assert_eq!(diagnostic.severity, Severity::Error);
    assert_eq!(
        diagnostic.context.get("field").and_then(|v| v.as_str()),
        Some("bounds")
    );
    assert_eq!(
        diagnostic.context.get("offset").and_then(|v| v.as_u64()),
        Some(8)
    );
    assert!(diagnostic.message.contains("inverted"));

    // Empty Bounds are a warning (the report stays valid).
    let mut bytes = minimal_emf();
    patch_u32(&mut bytes, 8, 16);
    patch_u32(&mut bytes, 16, 16);
    let report = conform(&bytes, Format::Emf, None).expect("lens runs");
    assert!(report.is_valid(), "{report:?}");
    assert_eq!(requirement_ids(&report), ["emf.header.bounds"]);
    assert_eq!(report.diagnostics()[0].severity, Severity::Warning);
    assert!(report.diagnostics()[0].message.contains("empty"));

    // Inverted Frame (bottom < top).
    let mut bytes = minimal_emf();
    patch_u32(&mut bytes, 28, 200);
    patch_u32(&mut bytes, 36, 100);
    let report = conform(&bytes, Format::Emf, None).expect("lens runs");
    assert!(!report.is_valid());
    assert_eq!(requirement_ids(&report), ["emf.header.frame"]);
    assert_eq!(report.diagnostics()[0].code, "frame");
    assert_eq!(
        report.diagnostics()[0]
            .context
            .get("offset")
            .and_then(|v| v.as_u64()),
        Some(24)
    );

    // Zero reference device size.
    let mut bytes = minimal_emf();
    patch_u32(&mut bytes, 72, 0);
    patch_u32(&mut bytes, 76, 0);
    let report = conform(&bytes, Format::Emf, None).expect("lens runs");
    assert!(!report.is_valid());
    assert_eq!(requirement_ids(&report), ["emf.header.device"]);
    assert_eq!(report.diagnostics()[0].code, "device");
    assert_eq!(
        report.diagnostics()[0]
            .context
            .get("offset")
            .and_then(|v| v.as_u64()),
        Some(72)
    );
    // Tolerant downgrades the advisory device finding to a warning.
    let tolerant = conform(&bytes, Format::Emf, Some("emf-tolerant")).expect("lens runs");
    assert!(tolerant.is_valid(), "{tolerant:?}");
    assert_eq!(tolerant.diagnostics()[0].severity, Severity::Warning);
    assert!(tolerant.diagnostics()[0].context.contains_key("waiver"));

    // One-sided Millimeters (cx = 0, cy > 0).
    let mut bytes = minimal_emf();
    patch_u32(&mut bytes, 80, 0);
    let report = conform(&bytes, Format::Emf, None).expect("lens runs");
    assert!(!report.is_valid());
    assert_eq!(requirement_ids(&report), ["emf.header.millimeters"]);
    assert_eq!(report.diagnostics()[0].code, "millimeters");

    // Both zero Millimeters are allowed (no reference device).
    let mut bytes = minimal_emf();
    patch_u32(&mut bytes, 80, 0);
    patch_u32(&mut bytes, 84, 0);
    let report = conform(&bytes, Format::Emf, None).expect("lens runs");
    assert!(report.is_valid(), "{report:?}");
    assert!(report.diagnostics().is_empty());
}

#[test]
fn emf_conform_flags_description_and_pixel_format_bounds() {
    // Description outside the header record.
    let mut bytes = minimal_emf();
    patch_u32(&mut bytes, 60, 50);
    patch_u32(&mut bytes, 64, 100);
    let report = conform(&bytes, Format::Emf, None).expect("lens runs");
    assert!(!report.is_valid());
    assert_eq!(requirement_ids(&report), ["emf.header.description"]);
    let diagnostic = &report.diagnostics()[0];
    assert_eq!(diagnostic.code, "description_bounds");
    assert_eq!(
        diagnostic.context.get("field").and_then(|v| v.as_str()),
        Some("description")
    );
    assert_eq!(
        diagnostic.context.get("offset").and_then(|v| v.as_u64()),
        Some(60)
    );

    // Pixel format buffer outside the header record.
    let mut extension = Vec::new();
    extension.extend_from_slice(&16u32.to_le_bytes());
    extension.extend_from_slice(&92u32.to_le_bytes());
    extension.extend_from_slice(&0u32.to_le_bytes());
    let bytes = emf_document(&extension, &[emf_eof()]);
    let report = conform(&bytes, Format::Emf, None).expect("lens runs");
    assert_eq!(requirement_ids(&report), ["emf.header.pixel-format"]);
    let diagnostic = &report.diagnostics()[0];
    assert_eq!(diagnostic.code, "pixel_format_bounds");
    assert_eq!(
        diagnostic
            .context
            .get("cb_pixel_format")
            .and_then(|v| v.as_u64()),
        Some(16)
    );
    assert_eq!(
        diagnostic
            .context
            .get("off_pixel_format")
            .and_then(|v| v.as_u64()),
        Some(92)
    );
}

#[test]
fn emf_conform_flags_record_framing_and_eof() {
    // A record size that is not a multiple of 4.
    let raw = emf_record(100, &[0, 0]);
    let bytes = emf_document(&[], &[raw, emf_eof()]);
    let report = conform(&bytes, Format::Emf, None).expect("lens runs");
    assert!(!report.is_valid());
    assert_eq!(requirement_ids(&report), ["emf.record.alignment"]);
    let diagnostic = &report.diagnostics()[0];
    assert_eq!(diagnostic.code, "size_alignment");
    assert_eq!(
        diagnostic.context.get("offset").and_then(|v| v.as_u64()),
        Some(88)
    );
    assert_eq!(
        diagnostic
            .context
            .get("record_index")
            .and_then(|v| v.as_u64()),
        Some(1)
    );
    assert_eq!(
        diagnostic
            .context
            .get("record_type")
            .and_then(|v| v.as_u64()),
        Some(100)
    );
    assert_eq!(
        diagnostic.context.get("actual").and_then(|v| v.as_u64()),
        Some(10)
    );
    let Some(Location::Binary(location)) = &diagnostic.location else {
        panic!("missing binary location: {diagnostic:?}");
    };
    assert_eq!(location.byte_offset, Some(88));
    assert_eq!(location.byte_length, Some(10));
    assert_eq!(location.record_index, Some(1));
    assert_eq!(location.record_type.as_deref(), Some("100"));
    // Tolerant downgrades the alignment finding to a warning.
    let tolerant = conform(&bytes, Format::Emf, Some("emf-tolerant")).expect("lens runs");
    assert!(tolerant.is_valid(), "{tolerant:?}");
    assert_eq!(tolerant.diagnostics()[0].severity, Severity::Warning);

    // Missing EMR_EOF (the header alone).
    let mut bytes = minimal_emf();
    bytes.truncate(88);
    patch_u32(&mut bytes, 48, 88);
    patch_u32(&mut bytes, 52, 1);
    let report = conform(&bytes, Format::Emf, None).expect("lens runs");
    assert!(!report.is_valid());
    assert_eq!(requirement_ids(&report), ["emf.record.eof"]);
    let diagnostic = &report.diagnostics()[0];
    assert_eq!(diagnostic.code, "eof_missing");
    assert_eq!(
        diagnostic.context.get("offset").and_then(|v| v.as_u64()),
        Some(88)
    );
    assert_eq!(
        diagnostic
            .context
            .get("record_index")
            .and_then(|v| v.as_u64()),
        Some(1)
    );
    let tolerant = conform(&bytes, Format::Emf, Some("emf-tolerant")).expect("lens runs");
    assert!(tolerant.is_valid(), "{tolerant:?}");
    assert_eq!(tolerant.diagnostics()[0].severity, Severity::Warning);
    assert!(tolerant.diagnostics()[0].context.contains_key("waiver"));

    // EMR_EOF SizeLast mismatch.
    let mut bytes = minimal_emf();
    let last = bytes.len();
    patch_u32(&mut bytes, last - 4, 16);
    let report = conform(&bytes, Format::Emf, None).expect("lens runs");
    assert_eq!(requirement_ids(&report), ["emf.record.eof-size-last"]);
    let diagnostic = &report.diagnostics()[0];
    assert_eq!(diagnostic.code, "eof_size_last");
    assert_eq!(
        diagnostic.context.get("field").and_then(|v| v.as_str()),
        Some("size_last")
    );
    assert_eq!(
        diagnostic.context.get("expected").and_then(|v| v.as_u64()),
        Some(20)
    );
    assert_eq!(
        diagnostic.context.get("actual").and_then(|v| v.as_u64()),
        Some(16)
    );

    // Trailing bytes after EMR_EOF.
    let mut bytes = minimal_emf();
    bytes.extend_from_slice(b"TRAILING");
    patch_u32(&mut bytes, 48, 116);
    let report = conform(&bytes, Format::Emf, None).expect("lens runs");
    assert!(!report.is_valid());
    assert_eq!(requirement_ids(&report), ["emf.file.trailing-bytes"]);
    let diagnostic = &report.diagnostics()[0];
    assert_eq!(diagnostic.code, "trailing_bytes");
    assert_eq!(
        diagnostic
            .context
            .get("trailing_bytes")
            .and_then(|v| v.as_u64()),
        Some(8)
    );
    assert_eq!(
        diagnostic.context.get("offset").and_then(|v| v.as_u64()),
        Some(108)
    );
    let tolerant = conform(&bytes, Format::Emf, Some("emf-tolerant")).expect("lens runs");
    assert!(tolerant.is_valid(), "{tolerant:?}");
    assert_eq!(tolerant.diagnostics()[0].severity, Severity::Warning);

    // A duplicate EMR_HEADER record after the header.
    let duplicate = emf_record(1, &[]);
    let bytes = emf_document(&[], &[duplicate, emf_eof()]);
    let report = conform(&bytes, Format::Emf, None).expect("lens runs");
    assert!(!report.is_valid());
    assert_eq!(requirement_ids(&report), ["emf.record.header-first"]);
    let diagnostic = &report.diagnostics()[0];
    assert_eq!(diagnostic.code, "header_first");
    assert_eq!(
        diagnostic
            .context
            .get("record_index")
            .and_then(|v| v.as_u64()),
        Some(1)
    );
    assert_eq!(
        diagnostic
            .context
            .get("record_type")
            .and_then(|v| v.as_u64()),
        Some(1)
    );
    assert!(diagnostic.message.contains("duplicate"));
}

#[test]
fn emf_conform_flags_parse_recovery_and_framing_diagnostics() {
    // A supported payload shorter than its fixed part: the parser keeps the
    // record raw and continues framing.
    let malformed_rectangle = emf_record(43, &[0, 0, 0, 0]);
    let bytes = emf_document(&[], &[malformed_rectangle, emf_eof()]);
    let report = conform(&bytes, Format::Emf, None).expect("lens runs");
    assert!(!report.is_valid());
    assert_eq!(requirement_ids(&report), ["emf.parse.recovery"]);
    let diagnostic = &report.diagnostics()[0];
    assert_eq!(diagnostic.code, "recovery");
    assert_eq!(
        diagnostic.context.get("offset").and_then(|v| v.as_u64()),
        Some(88)
    );
    assert_eq!(
        diagnostic
            .context
            .get("record_index")
            .and_then(|v| v.as_u64()),
        Some(1)
    );
    assert_eq!(
        diagnostic
            .context
            .get("record_type")
            .and_then(|v| v.as_u64()),
        Some(43)
    );
    assert_eq!(
        diagnostic
            .context
            .get("diagnostic_kind")
            .and_then(|v| v.as_str()),
        Some("invalid_record_payload")
    );
    let Some(Location::Binary(location)) = &diagnostic.location else {
        panic!("missing binary location: {diagnostic:?}");
    };
    assert_eq!(location.byte_offset, Some(88));
    assert_eq!(location.byte_length, Some(12));
    assert_eq!(location.record_index, Some(1));
    assert_eq!(location.record_type.as_deref(), Some("43"));
    let tolerant = conform(&bytes, Format::Emf, Some("emf-tolerant")).expect("lens runs");
    assert!(tolerant.is_valid(), "{tolerant:?}");
    assert_eq!(tolerant.diagnostics()[0].severity, Severity::Warning);

    // A record whose nSize runs past the end of the input.
    let mut bytes = emf_header(88, 96, 1);
    bytes.extend_from_slice(&43u32.to_le_bytes());
    bytes.extend_from_slice(&1000u32.to_le_bytes());
    let report = conform(&bytes, Format::Emf, None).expect("lens runs");
    assert!(!report.is_valid());
    assert_eq!(
        requirement_ids(&report),
        [
            "emf.record.size",
            "emf.record.eof",
            "emf.file.unframed-bytes"
        ]
    );
    let diagnostic = &report.diagnostics()[0];
    assert_eq!(diagnostic.code, "record_size");
    assert_eq!(
        diagnostic
            .context
            .get("record_type")
            .and_then(|v| v.as_u64()),
        Some(43)
    );
    assert_eq!(
        diagnostic.context.get("actual").and_then(|v| v.as_u64()),
        Some(1000)
    );
    assert_eq!(
        diagnostic.context.get("expected").and_then(|v| v.as_str()),
        Some("<= 8")
    );
    let unframed = report.diagnostics().last().expect("unframed finding");
    assert_eq!(unframed.code, "unframed_bytes");
    assert_eq!(
        unframed
            .context
            .get("unframed_bytes")
            .and_then(|v| v.as_u64()),
        Some(8)
    );
    assert_eq!(
        unframed.context.get("offset").and_then(|v| v.as_u64()),
        Some(88)
    );

    // A record nSize below the 8-byte record head.
    let mut bytes = emf_header(88, 96, 1);
    bytes.extend_from_slice(&43u32.to_le_bytes());
    bytes.extend_from_slice(&4u32.to_le_bytes());
    let report = conform(&bytes, Format::Emf, None).expect("lens runs");
    assert_eq!(
        requirement_ids(&report),
        [
            "emf.record.size",
            "emf.record.eof",
            "emf.file.unframed-bytes"
        ]
    );
    assert_eq!(
        report.diagnostics()[0]
            .context
            .get("actual")
            .and_then(|v| v.as_u64()),
        Some(4)
    );

    // A truncated record head (four bytes after the header).
    let mut bytes = emf_header(88, 92, 1);
    bytes.extend_from_slice(&14u32.to_le_bytes());
    let report = conform(&bytes, Format::Emf, None).expect("lens runs");
    assert_eq!(
        requirement_ids(&report),
        [
            "emf.record.size",
            "emf.record.eof",
            "emf.file.unframed-bytes"
        ]
    );
    let diagnostic = &report.diagnostics()[0];
    assert_eq!(
        diagnostic.context.get("expected").and_then(|v| v.as_u64()),
        Some(8)
    );
    assert_eq!(
        diagnostic.context.get("actual").and_then(|v| v.as_u64()),
        Some(4)
    );
    let tolerant = conform(&bytes, Format::Emf, Some("emf-tolerant")).expect("lens runs");
    assert!(tolerant.is_valid(), "{tolerant:?}");
    assert!(tolerant
        .diagnostics()
        .iter()
        .all(|diagnostic| diagnostic.severity == Severity::Warning));
}

#[test]
fn emf_conform_is_deterministic() {
    let mut bytes = emf_header(88, 999, 99);
    bytes.extend_from_slice(&emf_record(100, &[0, 0]));
    bytes.extend_from_slice(&emf_eof());
    bytes.extend_from_slice(b"tail");
    let first = conform(&bytes, Format::Emf, None).expect("lens runs");
    let second = conform(&bytes, Format::Emf, None).expect("lens runs");
    assert!(!first.is_valid());
    assert_eq!(first, second);
    assert_eq!(first.to_json(), second.to_json());
    assert_eq!(
        requirement_ids(&first),
        [
            "emf.header.bytes",
            "emf.header.records-count",
            "emf.record.alignment",
            "emf.file.trailing-bytes"
        ]
    );
    assert_eq!(
        Report::from_json(&first.to_json()).expect("report round-trips"),
        first
    );
}

#[test]
fn emf_conform_accepts_real_corpus_metafiles() {
    let examples = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/examples");
    for file in ["emfsvg/img.emf", "emf2eps/img.emf", "emf2ps/img.emf"] {
        let bytes = std::fs::read(examples.join(file)).expect("corpus fixture");
        let strict = conform(&bytes, Format::Emf, None).expect("lens runs");
        // These corpus metafiles write the metafile length in EMR_EOF
        // SizeLast (the producer drift the Ruby lens tolerates).
        assert!(!strict.is_valid(), "{file}: {strict:?}");
        assert_eq!(
            requirement_ids(&strict),
            ["emf.record.eof-size-last"],
            "{file}"
        );
        let tolerant = conform(&bytes, Format::Emf, Some("emf-tolerant")).expect("lens runs");
        assert!(tolerant.is_valid(), "{file}: {tolerant:?}");
        assert_eq!(
            requirement_ids(&tolerant),
            ["emf.record.eof-size-last"],
            "{file}"
        );
        assert_eq!(
            tolerant.diagnostics()[0].severity,
            Severity::Warning,
            "{file}"
        );
    }
    for file in ["eps2emf/ref.emf", "ps2emf/ref.emf"] {
        let bytes = std::fs::read(examples.join(file)).expect("corpus fixture");
        let strict = conform(&bytes, Format::Emf, Some("emf-strict")).expect("lens runs");
        assert!(!strict.is_valid(), "{file}: {strict:?}");
        assert_eq!(requirement_ids(&strict), ["emf.header.bytes"], "{file}");
        let tolerant = conform(&bytes, Format::Emf, Some("emf-tolerant")).expect("lens runs");
        assert!(tolerant.is_valid(), "{file}: {tolerant:?}");
        assert_eq!(requirement_ids(&tolerant), ["emf.header.bytes"], "{file}");
        assert_eq!(
            tolerant.diagnostics()[0].severity,
            Severity::Warning,
            "{file}"
        );
    }
    let bytes = std::fs::read(examples.join("svg2emf/ref.emf")).expect("corpus fixture");
    let strict = conform(&bytes, Format::Emf, Some("emf-strict")).expect("lens runs");
    assert!(!strict.is_valid());
    assert_eq!(
        requirement_ids(&strict),
        ["emf.header.bytes", "emf.header.device"]
    );
    let tolerant = conform(&bytes, Format::Emf, Some("emf-tolerant")).expect("lens runs");
    assert!(tolerant.is_valid(), "{tolerant:?}");
    assert_eq!(
        requirement_ids(&tolerant),
        ["emf.header.bytes", "emf.header.device"]
    );
}

#[test]
fn emf_conform_accepts_the_hub_writer_output_under_the_tolerant_profile() {
    for svg in [
        CLEAN_SVG,
        // The same SVG the claricle-wasm smoke test converts to EMF.
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\">\
<rect x=\"1\" y=\"1\" width=\"4\" height=\"4\" fill=\"#ff0000\"/></svg>",
    ] {
        let (bytes, _) = claricle::convert(svg.as_bytes(), Format::Svg, Format::Emf)
            .expect("svg -> emf converts");
        let strict = conform(&bytes, Format::Emf, Some("emf-strict")).expect("lens runs");
        assert!(!strict.is_valid(), "{strict:?}");
        assert_eq!(requirement_ids(&strict), ["emf.header.bytes"]);
        let tolerant = conform(&bytes, Format::Emf, Some("emf-tolerant")).expect("lens runs");
        assert!(tolerant.is_valid(), "{tolerant:?}");
        assert_eq!(tolerant.diagnostics()[0].severity, Severity::Warning);
        // Patching the producer's zero Bytes placeholder makes it strict-valid.
        let mut patched = bytes.clone();
        let length = patched.len() as u32;
        patch_u32(&mut patched, 48, length);
        let strict = conform(&patched, Format::Emf, Some("emf-strict")).expect("lens runs");
        assert!(strict.is_valid(), "{strict:?}");
        assert!(strict.diagnostics().is_empty(), "{strict:?}");
    }
}

// ---- composition errors ------------------------------------------------

#[test]
fn formats_without_a_rust_lens_answer_no_conform_lens() {
    for format in [
        Format::Wmf,
        Format::Dib,
        Format::Jpeg,
        Format::Webp,
        Format::Tiff,
        Format::Gif,
        Format::Bmp,
        Format::Avif,
        Format::Jxl,
        Format::Heic,
        Format::Psd,
        Format::Qr,
    ] {
        assert!(!format.has_conform_lens(), "{format}");
        let error = conform(b"anything", format, None).expect_err("no lens, no fake pass");
        assert_eq!(error, Error::NoConformLens { format });
        assert_eq!(
            error.to_string(),
            format!("no Rust conform lens for {format}")
        );
    }
    assert!(Format::Pdf.has_conform_lens());
    assert!(Format::Cgm.has_conform_lens());
    assert!(Format::Ps.has_conform_lens());
    assert!(Format::Svg.has_conform_lens());
    assert!(Format::Png.has_conform_lens());
    assert!(Format::Emf.has_conform_lens());
}

#[test]
fn unknown_profiles_name_the_known_profiles() {
    let error = conform(&plain_pdf(), Format::Pdf, Some("pdfx")).expect_err("pdfx is not defined");
    assert_eq!(
        error,
        Error::UnknownProfile {
            format: Format::Pdf,
            profile: "pdfx".to_string()
        }
    );
    let message = error.to_string();
    assert!(
        message.contains("unknown profile `pdfx` for pdf"),
        "{message}"
    );
    assert!(
        message.contains("known profiles: pdfa4, pdfua2, wtpdf"),
        "{message}"
    );

    let error = conform(&valid_webcgm(), Format::Cgm, Some("webcgm20"))
        .expect_err("webcgm20 is not defined");
    assert_eq!(
        error,
        Error::UnknownProfile {
            format: Format::Cgm,
            profile: "webcgm20".to_string()
        }
    );
    let message = error.to_string();
    assert!(
        message.contains("unknown profile `webcgm20` for cgm"),
        "{message}"
    );
    assert!(message.contains("known profiles: webcgm21"), "{message}");

    let error = conform(SIMPLE_PS, Format::Ps, Some("postscript-level-4"))
        .expect_err("postscript-level-4 is not defined");
    assert_eq!(
        error,
        Error::UnknownProfile {
            format: Format::Ps,
            profile: "postscript-level-4".to_string()
        }
    );
    let message = error.to_string();
    assert!(
        message.contains("unknown profile `postscript-level-4` for ps"),
        "{message}"
    );
    assert!(
        message
            .contains("known profiles: postscript-level-1, postscript-level-2, postscript-level-3"),
        "{message}"
    );

    let error = conform(CLEAN_SVG.as_bytes(), Format::Svg, Some("svg3-secure"))
        .expect_err("svg3-secure is not defined");
    assert_eq!(
        error,
        Error::UnknownProfile {
            format: Format::Svg,
            profile: "svg3-secure".to_string()
        }
    );
    let message = error.to_string();
    assert!(
        message.contains("unknown profile `svg3-secure` for svg"),
        "{message}"
    );
    assert!(
        message.contains("known profiles: svg_2_secure_static, svg-secure-static"),
        "{message}"
    );
}

#[test]
fn unparseable_input_is_a_decode_error() {
    let error = conform(b"%PDF-2.0\nnot an object at all", Format::Pdf, None)
        .expect_err("malformed PDF cannot be validated");
    assert!(matches!(
        error,
        Error::Decode {
            format: Format::Pdf,
            ..
        }
    ));
    assert!(error.to_string().starts_with("cannot decode pdf input:"));

    let error =
        conform(b"BEGMF", Format::Cgm, None).expect_err("truncated CGM cannot be validated");
    assert!(matches!(
        error,
        Error::Decode {
            format: Format::Cgm,
            ..
        }
    ));
    assert!(error.to_string().starts_with("cannot decode cgm input:"));
}
