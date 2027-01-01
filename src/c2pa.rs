//! # c2pa — minimal C2PA-compatible manifest binding for raster and PDF outputs
//!
//! The hub's conversion receipts (claricle/claricle#207) bind a converted
//! output to the conversion that produced it. This module adds the C2PA
//! lane: a deterministic, self-contained C2PA manifest store written in
//! JUMBF with CBOR assertions, embedded into the output and validated
//! against its bytes.
//!
//! ## What is written
//!
//! [`embed_c2pa`] builds a C2PA manifest store (`jumb` superbox, `jumd`
//! type `c2pa`) holding one manifest (`c2ma`), an assertion store (`c2as`),
//! a claim (`c2cl`, claim v2, `c2pa.claim.v2`) and a claim signature box
//! (`c2cs`). The assertions are CBOR assertions in `cbor` content boxes:
//!
//! * `c2pa.actions.v2`: the recorded action (`c2pa.converted` by default;
//!   [`C2paAction`] also names `c2pa.created`, `c2pa.transcoded` and
//!   `c2pa.repackaged`), the software agent (`claricle` and its version),
//!   an optional timestamp (`when`, CBOR tag 0), description and
//!   source/target format parameters.
//! * `c2pa.hash.data`: the SHA-256 hard binding over the asset with the
//!   manifest region excluded (`exclusions` carries the single range that
//!   covers the embedded manifest bytes).
//! * `claricle.receipt` (when [`C2paManifest::receipt`] is set): the
//!   SHA-256 of the conversion receipt JSON and, with
//!   [`C2paManifest::embed_receipt`], the receipt bytes themselves, so the
//!   manifest binds the receipt to the output.
//!
//! The claim lists every assertion in its `created_assertions` array with
//! the JUMBF URI and SHA-256 of the assertion box payload (the bytes after
//! the assertion's 8-byte `jumb` header, matching the C2PA claim hash
//! rules), and names its claim generator in `claim_generator_info`.
//!
//! ## Binding by format
//!
//! * **PNG** ([`Format::Png`]): hard binding. The manifest store is a
//!   `caBX` chunk inserted immediately after `IHDR`; the `c2pa.hash.data`
//!   exclusion covers the whole `caBX` chunk (length, type, data and CRC).
//!   An existing `caBX` chunk is replaced. This follows the C2PA PNG
//!   embedding rules.
//! * **JPEG** ([`Format::Jpeg`]): hard binding. The manifest store is
//!   carried in APP11 (`FF EB`) JPEG XT segments starting with `JP`, a
//!   box instance number (`02 11`) and a packet sequence number, split
//!   into chunks of at most 64000 bytes with the leading `LBox`/`TBox`
//!   duplicated in continuation segments, inserted after the last APP0
//!   segment (or right after `SOI`). The exclusion covers the contiguous
//!   APP11 segment range. This follows the C2PA JPEG embedding rules.
//! * **PDF** ([`Format::Pdf`]): soft binding, a claricle extension. The
//!   manifest store is Base64-encoded in a PDF comment
//!   (`%claricle-c2pa-soft:<base64>`) inserted immediately before the
//!   trailing `startxref` keyword (where PDF syntax allows comments and the
//!   `startxref` stays inside the PDF specification's last-1024-bytes scan
//!   window), and the `c2pa.hash.data` exclusion covers that comment
//!   line. PDF readers ignore comments, so the document remains readable,
//!   but this is **not** the C2PA PDF embedding (`/EmbeddedFiles` +
//!   `AFRelationship /C2PA_Manifest`), and C2PA consumers will not discover
//!   the manifest.
//!
//! Other formats answer [`Error::C2paUnsupportedFormat`].
//!
//! ## Validation
//!
//! [`validate_c2pa`] locates the manifest store in the asset, parses the
//! JUMBF boxes and CBOR claim/assertions under fixed box, depth, item and
//! size limits, verifies the claim assertion hashes, verifies the
//! `c2pa.hash.data` exclusion against the manifest's actual location and
//! recomputes the SHA-256 over the asset bytes outside the exclusion,
//! extracts the actions, generator, title and receipt binding, and
//! reports the signature state.
//!
//! ## Limits and conformance caveats
//!
//! * The claim signature is **not** a COSE signature: the `c2cs` box
//!   carries an empty `cbor` content box and validation reports
//!   [`C2paSignature::Unsigned`]. A non-empty signature box is reported as
//!   [`C2paSignature::PresentUnverified`]; COSE verification and X.509
//!   certificate-chain validation are not implemented. The manifest is
//!   therefore hash-bound and internally consistent, not
//!   cryptographically signed.
//! * Whole-stack compatibility with the `c2pa` crate is not claimed: the
//!   embedded crate brings ~90 required dependencies (RASN, COSE,
//!   wasm-bindgen/web-sys, zip, chrono, image, openssl/rustls) and MSRV
//!   1.96, and its manifests are signed with a certificate chain. The hub
//!   keeps the lane lean with a clean-room JUMBF/CBOR writer and validator
//!   and only `sha2` (already in the workspace lockfile).
//! * Only one manifest per store is written and validated; manifests with
//!   `c2pa.hash.boxes`, BMFF hashes, JSON assertions, ingredients,
//!   thumbnails, XMP embedding, remote manifests or update manifests are
//!   not produced and are not specially validated.
//! * Manifest bytes are deterministic: the instance ID and manifest label
//!   are derived from the asset SHA-256 and manifest metadata (no random
//!   UUIDs), and no timestamp is emitted unless the caller sets
//!   [`C2paManifest::timestamp`]. Re-embedding the same manifest over its
//!   own output reproduces the same bytes because the old manifest chunk
//!   or segments are stripped first and the hash is taken over the
//!   stripped bytes.

use sha2::{Digest, Sha256};

use crate::{Error, Format};

/// Maximum manifest store size in bytes accepted for embedding and
/// validation.
pub const C2PA_MAX_MANIFEST_BYTES: usize = 16 * 1024 * 1024;

const PNG_SIGNATURE: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];
const JPEG_SOI: [u8; 2] = [0xFF, 0xD8];
const JPEG_APP0: u8 = 0xE0;
const JPEG_APP11: u8 = 0xEB;
const JPEG_SOS: u8 = 0xDA;
const JPEG_EOI: u8 = 0xD9;
const PDF_MAGIC: &[u8] = b"%PDF-";
/// Marker that starts the PDF soft-binding comment line.
const PDF_SOFT_MARKER: &str = "%claricle-c2pa-soft:";

const MAX_JUMBF_BOXES: usize = 512;
const MAX_JUMBF_DEPTH: usize = 8;
const MAX_CBOR_DEPTH: usize = 16;
const MAX_CBOR_ITEMS: usize = 4096;
const MAX_ASSERTIONS: usize = 64;
const MAX_PNG_CHUNKS: usize = 65_536;
const MAX_JPEG_SEGMENTS: usize = 65_536;
const MAX_JPEG_APP11_CHUNK: usize = 64_000;
const MAX_MANIFEST_FIXED_POINT_STEPS: usize = 8;

const ASSERTION_HASH_DATA: &str = "c2pa.hash.data";
const ASSERTION_ACTIONS: &str = "c2pa.actions";
const ASSERTION_ACTIONS_V2: &str = "c2pa.actions.v2";
const ASSERTION_RECEIPT: &str = "claricle.receipt";
const CLAIM_LABEL_V2: &str = "c2pa.claim.v2";
const CLAIM_LABEL_V1: &str = "c2pa.claim";
const MANIFEST_STORE_LABEL: &str = "c2pa";
const CLAIM_GENERATOR_NAME: &str = "claricle";

/// The JUMBF type UUID suffix shared by the four-character code types
/// (`c2pa`, `c2ma`, `c2as`, `c2cl`, `c2cs`, `cbor`, ...): the 4CC followed
/// by `-0011-0010-8000-00aa00389b71`.
const JUMBF_UUID_SUFFIX: [u8; 12] = [
    0x00, 0x11, 0x00, 0x10, 0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71,
];

const CLAIM_SIGNATURE_LABEL: &str = "c2pa.signature";
const ASSERTION_STORE_LABEL: &str = "c2pa.assertions";

/// A C2PA action recorded in the `c2pa.actions.v2` assertion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum C2paAction {
    /// `c2pa.created`: the asset was first created.
    Created,
    /// `c2pa.converted`: the asset format was changed.
    Converted,
    /// `c2pa.transcoded`: the asset was transcoded to another encoding.
    Transcoded,
    /// `c2pa.repackaged`: the asset was repackaged into another container.
    Repackaged,
}

impl C2paAction {
    /// The C2PA action label (`c2pa.created`, `c2pa.converted`,
    /// `c2pa.transcoded`, `c2pa.repackaged`).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            C2paAction::Created => "c2pa.created",
            C2paAction::Converted => "c2pa.converted",
            C2paAction::Transcoded => "c2pa.transcoded",
            C2paAction::Repackaged => "c2pa.repackaged",
        }
    }
}

/// The manifest description passed to [`embed_c2pa`].
///
/// [`C2paManifest::default`] records a `claricle` conversion
/// (`c2pa.converted`) with the hub's crate version, no timestamp (keeping
/// the manifest bytes deterministic) and no receipt binding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct C2paManifest {
    /// Name of the software that produced the asset (`claim_generator_info`
    /// `name` and the action's `softwareAgent` name). Defaults to
    /// `claricle`.
    pub generator: String,
    /// Version of the generating software. Defaults to the hub crate
    /// version.
    pub generator_version: String,
    /// The action recorded in `c2pa.actions.v2`. Defaults to
    /// [`C2paAction::Converted`].
    pub action: C2paAction,
    /// Optional asset title (`dc:title` in the claim).
    pub title: Option<String>,
    /// Optional ISO-8601 timestamp for the action's `when` field. `None`
    /// (the default) omits `when`, so re-embedding is deterministic.
    pub timestamp: Option<String>,
    /// Optional human-readable action description.
    pub description: Option<String>,
    /// Optional source format name (e.g. `svg`), recorded as the action's
    /// `source_format` parameter.
    pub source_format: Option<String>,
    /// Optional target format name (e.g. `png`), recorded as the action's
    /// `target_format` parameter.
    pub target_format: Option<String>,
    /// Optional conversion receipt JSON bytes to bind to the manifest.
    /// The manifest records their SHA-256 in the `claricle.receipt`
    /// assertion (and includes the bytes when
    /// [`C2paManifest::embed_receipt`] is set).
    pub receipt: Option<Vec<u8>>,
    /// Whether [`C2paManifest::receipt`] bytes are embedded in the
    /// `claricle.receipt` assertion in addition to their hash. Ignored
    /// when there is no receipt.
    pub embed_receipt: bool,
}

impl Default for C2paManifest {
    fn default() -> Self {
        Self {
            generator: CLAIM_GENERATOR_NAME.to_string(),
            generator_version: env!("CARGO_PKG_VERSION").to_string(),
            action: C2paAction::Converted,
            title: None,
            timestamp: None,
            description: None,
            source_format: None,
            target_format: None,
            receipt: None,
            embed_receipt: false,
        }
    }
}

/// How the manifest is bound to the asset bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum C2paBinding {
    /// A C2PA hard binding: the manifest store is embedded in the asset
    /// (PNG `caBX` chunk or JPEG APP11 segments) and the `c2pa.hash.data`
    /// exclusion covers exactly that embedded region.
    Hard,
    /// A claricle soft binding: the manifest store is Base64-encoded in
    /// a PDF comment inserted before the trailing `startxref` keyword and
    /// the `c2pa.hash.data` exclusion covers that comment line. This is
    /// not the C2PA PDF embedded-file binding.
    Soft,
}

/// The claim signature state reported by [`validate_c2pa`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum C2paSignature {
    /// The claim signature box is absent or carries the empty unsigned
    /// placeholder this writer emits. The manifest is hash-bound but not
    /// cryptographically signed.
    Unsigned,
    /// A non-empty claim signature box is present, but this implementation
    /// does not perform COSE signature or certificate-chain validation.
    PresentUnverified,
}

/// The result of a successful [`validate_c2pa`] call.
///
/// `Ok(report)` means the manifest store parsed within limits, every claim
/// assertion hash matched, the `c2pa.hash.data` exclusion matched the
/// embedded manifest location and the SHA-256 over the asset bytes outside
/// that exclusion matched the bound hash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct C2paValidationReport {
    /// The format the asset was validated as.
    pub format: Format,
    /// Whether the binding is a C2PA hard binding (PNG/JPEG) or the
    /// claricle soft PDF comment binding.
    pub binding: C2paBinding,
    /// The JUMBF label of the validated manifest (e.g. `urn:c2pa:<uuid>`).
    pub manifest_label: String,
    /// The claim generator name (`claim_generator_info` `name`).
    pub claim_generator: String,
    /// The claim generator version, when present.
    pub claim_generator_version: Option<String>,
    /// The claim's `dc:title`, when present.
    pub title: Option<String>,
    /// The action labels recorded in the `c2pa.actions` assertion(s), in
    /// order (e.g. `c2pa.converted`).
    pub actions: Vec<String>,
    /// Every assertion label in the assertion store, in store order.
    pub assertions: Vec<String>,
    /// The hash algorithm of the `c2pa.hash.data` binding (always
    /// `sha256`).
    pub asset_hash_alg: String,
    /// The bound asset hash as lowercase hex. Validation succeeded, so it
    /// equals the hash recomputed over the asset.
    pub asset_hash: String,
    /// Whether the asset hash matched (always true on `Ok`).
    pub asset_hash_verified: bool,
    /// The claim signature state.
    pub signature: C2paSignature,
    /// The SHA-256 of the bound conversion receipt as lowercase hex,
    /// when a `claricle.receipt` assertion is present.
    pub receipt_hash: Option<String>,
    /// Whether the receipt bytes are embedded in the assertion alongside
    /// their hash.
    pub receipt_embedded: bool,
}

// ---------------------------------------------------------------------------
// Public entry points.
// ---------------------------------------------------------------------------

/// Embeds a C2PA-compatible manifest store into `bytes` and returns the
/// output bytes.
///
/// The manifest is described by `manifest` (see [`C2paManifest`]) and
/// binds the output bytes with a `c2pa.hash.data` SHA-256 assertion; any
/// existing manifest of this kind in the input is replaced.
///
/// * [`Format::Png`]: adds a `caBX` chunk right after `IHDR` (C2PA PNG
///   hard binding).
/// * [`Format::Jpeg`]: adds APP11 JPEG XT segments after the last APP0
///   segment or `SOI` (C2PA JPEG hard binding).
/// * [`Format::Pdf`]: inserts a `%claricle-c2pa-soft:<base64>` comment
///   line immediately before the trailing `startxref` keyword (claricle
///   soft binding, not the C2PA PDF embedded-file binding).
///
/// # Errors
///
/// Returns [`Error::C2paUnsupportedFormat`] for any other format,
/// [`Error::C2paMalformed`] when the input is not a valid asset of the
/// named format, when the manifest metadata is invalid (e.g. an empty
/// generator), or when the manifest would exceed
/// [`C2PA_MAX_MANIFEST_BYTES`].
pub fn embed_c2pa(bytes: &[u8], format: Format, manifest: &C2paManifest) -> Result<Vec<u8>, Error> {
    match format {
        Format::Png => embed_png(bytes, manifest),
        Format::Jpeg => embed_jpeg(bytes, manifest),
        Format::Pdf => embed_pdf(bytes, manifest),
        _ => Err(Error::C2paUnsupportedFormat { format }),
    }
}

/// Validates the C2PA-compatible manifest embedded in `bytes` as `format`
/// and returns a [`C2paValidationReport`].
///
/// Validation checks the JUMBF box structure and CBOR claim/assertions
/// under limits, every claim assertion hash, the `c2pa.hash.data`
/// exclusion against the located manifest region, and recomputes the
/// SHA-256 over the asset bytes outside the exclusion. It extracts the
/// actions, claim generator, title and receipt binding, and reports the
/// signature state.
///
/// # Errors
///
/// Returns [`Error::C2paUnsupportedFormat`] for formats without a C2PA
/// binding, [`Error::NoC2paManifest`] when the asset carries no manifest,
/// [`Error::C2paMalformed`] for an invalid asset container, malformed or
/// over-limit JUMBF/CBOR, a claim assertion hash mismatch, a missing
/// `c2pa.hash.data` assertion or an exclusion that does not match the
/// manifest's location, and [`Error::C2paHashMismatch`] when the asset
/// hash does not match the bound hash (the asset was modified).
pub fn validate_c2pa(bytes: &[u8], format: Format) -> Result<C2paValidationReport, Error> {
    let located = locate_manifest(bytes, format)?;
    validate_located(bytes, format, &located)
}

// ---------------------------------------------------------------------------
// Embedding.
// ---------------------------------------------------------------------------

fn embed_png(bytes: &[u8], manifest: &C2paManifest) -> Result<Vec<u8>, Error> {
    let chunks = parse_png(bytes).map_err(|detail| malformed(Format::Png, detail))?;
    let mut base = Vec::with_capacity(bytes.len());
    base.extend_from_slice(&PNG_SIGNATURE);
    let mut insertion_offset = None;
    for chunk in &chunks {
        if chunk.name == *b"caBX" {
            continue;
        }
        base.extend_from_slice(&bytes[chunk.offset..chunk.offset + chunk.full_len]);
        if chunk.name == *b"IHDR" {
            insertion_offset = Some(base.len());
        }
    }
    let Some(insertion_offset) = insertion_offset else {
        return Err(malformed(Format::Png, "PNG has no IHDR chunk"));
    };
    let asset_hash = sha256(&base);
    let ids = derive_ids(Format::Png, manifest, &asset_hash)?;
    let exclusion_start = insertion_offset as u64;
    assemble_with_fixed_point(
        Format::Png,
        manifest,
        &asset_hash,
        &ids,
        exclusion_start,
        |store_len| Ok(12u64 + store_len as u64),
        |store| {
            let chunk = png_chunk(b"caBX", store);
            let mut out = Vec::with_capacity(base.len() + chunk.len());
            out.extend_from_slice(&base[..insertion_offset]);
            out.extend_from_slice(&chunk);
            out.extend_from_slice(&base[insertion_offset..]);
            Ok(out)
        },
    )
}

fn embed_jpeg(bytes: &[u8], manifest: &C2paManifest) -> Result<Vec<u8>, Error> {
    let segments = parse_jpeg_header(bytes).map_err(|detail| malformed(Format::Jpeg, detail))?;
    let groups = jpeg_c2pa_groups(bytes, &segments);
    let base = remove_ranges(
        bytes,
        &groups
            .iter()
            .flat_map(|group| group.segment_ranges.iter().copied())
            .collect::<Vec<_>>(),
    );
    let base_segments =
        parse_jpeg_header(&base).map_err(|detail| malformed(Format::Jpeg, detail))?;
    let insertion_offset = base_segments
        .iter()
        .rposition(|segment| segment.marker == JPEG_APP0)
        .map_or(JPEG_SOI.len(), |index| base_segments[index].end);
    let asset_hash = sha256(&base);
    let ids = derive_ids(Format::Jpeg, manifest, &asset_hash)?;
    let exclusion_start = insertion_offset as u64;
    assemble_with_fixed_point(
        Format::Jpeg,
        manifest,
        &asset_hash,
        &ids,
        exclusion_start,
        |store_len| Ok(jpeg_app11_total_len(store_len) as u64),
        |store| {
            let segments = jpeg_app11_segments(store)?;
            let mut out =
                Vec::with_capacity(base.len() + segments.iter().map(Vec::len).sum::<usize>());
            out.extend_from_slice(&base[..insertion_offset]);
            for segment in &segments {
                out.extend_from_slice(segment);
            }
            out.extend_from_slice(&base[insertion_offset..]);
            Ok(out)
        },
    )
}

fn embed_pdf(bytes: &[u8], manifest: &C2paManifest) -> Result<Vec<u8>, Error> {
    if !bytes.starts_with(PDF_MAGIC) {
        return Err(malformed(Format::Pdf, "input is not a PDF document"));
    }
    let base = match pdf_soft_manifest(bytes) {
        Ok(Some(located)) => {
            let start = located.exclusion_start as usize;
            let end = start + located.exclusion_len as usize;
            let mut base = Vec::with_capacity(bytes.len() - (end - start));
            base.extend_from_slice(&bytes[..start]);
            base.extend_from_slice(&bytes[end..]);
            base
        }
        Ok(None) => bytes.to_vec(),
        Err(detail) => return Err(malformed(Format::Pdf, detail)),
    };
    let Some(insertion_offset) = pdf_startxref_offset(&base) else {
        return Err(malformed(
            Format::Pdf,
            "PDF has no startxref keyword near the end of the file",
        ));
    };
    let asset_hash = sha256(&base);
    let ids = derive_ids(Format::Pdf, manifest, &asset_hash)?;
    let exclusion_start = insertion_offset as u64;
    assemble_with_fixed_point(
        Format::Pdf,
        manifest,
        &asset_hash,
        &ids,
        exclusion_start,
        |store_len| Ok((PDF_SOFT_MARKER.len() + base64_encoded_len(store_len) + 1) as u64),
        |store| {
            let mut out = Vec::with_capacity(base.len() + PDF_SOFT_MARKER.len() + 4096);
            out.extend_from_slice(&base[..insertion_offset]);
            out.extend_from_slice(PDF_SOFT_MARKER.as_bytes());
            out.extend_from_slice(base64_encode(store).as_bytes());
            out.push(b'\n');
            out.extend_from_slice(&base[insertion_offset..]);
            Ok(out)
        },
    )
}

/// Offset of the last `startxref` keyword within the PDF specification's
/// trailing 1024-byte scan window.
fn pdf_startxref_offset(bytes: &[u8]) -> Option<usize> {
    let window_start = bytes.len().saturating_sub(1024);
    let window = &bytes[window_start..];
    window
        .windows(b"startxref".len())
        .rposition(|window| window == b"startxref")
        .map(|position| window_start + position)
}

struct ManifestIds {
    manifest_label: String,
    instance_id: String,
}

fn derive_ids(
    format: Format,
    manifest: &C2paManifest,
    asset_hash: &[u8; 32],
) -> Result<ManifestIds, Error> {
    if manifest.generator.is_empty() {
        return Err(malformed(
            format,
            "the C2PA claim generator name must not be empty",
        ));
    }
    let mut parts: Vec<&[u8]> = vec![
        b"claricle-c2pa-manifest-v1",
        asset_hash.as_slice(),
        manifest.generator.as_bytes(),
        manifest.generator_version.as_bytes(),
        manifest.action.name().as_bytes(),
    ];
    let title = manifest.title.as_deref().unwrap_or("").as_bytes();
    parts.push(title);
    let timestamp = manifest.timestamp.as_deref().unwrap_or("").as_bytes();
    parts.push(timestamp);
    let description = manifest.description.as_deref().unwrap_or("").as_bytes();
    parts.push(description);
    let source_format = manifest.source_format.as_deref().unwrap_or("").as_bytes();
    parts.push(source_format);
    let target_format = manifest.target_format.as_deref().unwrap_or("").as_bytes();
    parts.push(target_format);
    let receipt_hash = manifest.receipt.as_deref().map(sha256);
    if let Some(hash) = &receipt_hash {
        parts.push(hash.as_slice());
    }
    let manifest_uuid = derive_uuid(b"manifest", &parts);
    let instance_uuid = derive_uuid(b"instance", &parts);
    Ok(ManifestIds {
        manifest_label: format!("urn:c2pa:{}", uuid_hyphenated(&manifest_uuid)),
        instance_id: format!("xmp.iid:{}", uuid_hyphenated(&instance_uuid)),
    })
}

fn derive_uuid(domain: &[u8], parts: &[&[u8]]) -> [u8; 16] {
    let mut hasher = Sha256::new();
    hasher.update(b"claricle c2pa uuid v1\0");
    hasher.update((domain.len() as u64).to_be_bytes());
    hasher.update(domain);
    for part in parts {
        hasher.update((part.len() as u64).to_be_bytes());
        hasher.update(part);
    }
    let digest = hasher.finalize();
    let mut uuid = [0u8; 16];
    uuid.copy_from_slice(&digest[..16]);
    // Shape the deterministic digest as an RFC 4122 version-4 UUID.
    uuid[6] = (uuid[6] & 0x0f) | 0x40;
    uuid[8] = (uuid[8] & 0x3f) | 0x80;
    uuid
}

/// Runs the manifest-size fixed point: the `c2pa.hash.data` exclusion
/// length is part of the manifest bytes, and the exclusion length depends
/// on the manifest store size.
fn assemble_with_fixed_point<F, A>(
    format: Format,
    manifest: &C2paManifest,
    asset_hash: &[u8; 32],
    ids: &ManifestIds,
    exclusion_start: u64,
    exclusion_len_for_store_len: F,
    assemble: A,
) -> Result<Vec<u8>, Error>
where
    F: Fn(usize) -> Result<u64, Error>,
    A: FnOnce(&[u8]) -> Result<Vec<u8>, Error>,
{
    let mut exclusion_len = 0u64;
    for _ in 0..MAX_MANIFEST_FIXED_POINT_STEPS {
        let store = build_store(
            format,
            manifest,
            asset_hash,
            ids,
            exclusion_start,
            exclusion_len,
        )?;
        let actual = exclusion_len_for_store_len(store.len())?;
        if actual == exclusion_len {
            return assemble(&store);
        }
        exclusion_len = actual;
    }
    Err(malformed(
        format,
        "manifest exclusion length did not converge",
    ))
}

/// Builds the complete C2PA manifest store JUMBF box for the given
/// exclusion range.
fn build_store(
    format: Format,
    manifest: &C2paManifest,
    asset_hash: &[u8; 32],
    ids: &ManifestIds,
    exclusion_start: u64,
    exclusion_len: u64,
) -> Result<Vec<u8>, Error> {
    if manifest.generator.is_empty() {
        return Err(malformed(
            format,
            "the C2PA claim generator name must not be empty",
        ));
    }
    let mut assertions: Vec<(&'static str, Vec<u8>)> = Vec::new();
    assertions.push((ASSERTION_ACTIONS_V2, encode_actions_assertion(manifest)));

    let hash_assertion = encode_hash_data_assertion(asset_hash, exclusion_start, exclusion_len);
    assertions.push((ASSERTION_HASH_DATA, hash_assertion));

    if let Some(receipt) = &manifest.receipt {
        assertions.push((
            ASSERTION_RECEIPT,
            encode_receipt_assertion(receipt, manifest.embed_receipt),
        ));
    }

    let mut built_assertions = Vec::with_capacity(assertions.len());
    let mut hashed_uris = Vec::with_capacity(assertions.len());
    for (label, cbor) in &assertions {
        let box_bytes = cbor_assertion_box(label, cbor);
        if box_bytes.len() < 8 {
            return Err(malformed(format, "assertion box is too short"));
        }
        let assertion_hash = sha256(&box_bytes[8..]);
        let url = format!(
            "self#jumbf=/c2pa/{}/c2pa.assertions/{}",
            ids.manifest_label, label
        );
        hashed_uris.push(Cbor::Map(vec![
            (Cbor::Text("url".to_string()), Cbor::Text(url)),
            (
                Cbor::Text("alg".to_string()),
                Cbor::Text("sha256".to_string()),
            ),
            (
                Cbor::Text("hash".to_string()),
                Cbor::Bytes(assertion_hash.to_vec()),
            ),
        ]));
        built_assertions.push(box_bytes);
    }

    let mut generator_info = vec![("name", Cbor::Text(manifest.generator.clone()))];
    if !manifest.generator_version.is_empty() {
        generator_info.push(("version", Cbor::Text(manifest.generator_version.clone())));
    }

    let mut claim_entries: Vec<(String, Cbor)> = vec![
        (
            "instanceID".to_string(),
            Cbor::Text(ids.instance_id.clone()),
        ),
        (
            "claim_generator_info".to_string(),
            Cbor::map(generator_info),
        ),
        (
            "signature".to_string(),
            Cbor::Text(format!(
                "self#jumbf=/c2pa/{}/{}",
                ids.manifest_label, CLAIM_SIGNATURE_LABEL
            )),
        ),
        ("created_assertions".to_string(), Cbor::Array(hashed_uris)),
    ];
    if let Some(title) = &manifest.title {
        claim_entries.push(("dc:title".to_string(), Cbor::Text(title.clone())));
    }
    claim_entries.push(("alg".to_string(), Cbor::Text("sha256".to_string())));
    let claim_cbor = Cbor::Map(
        claim_entries
            .into_iter()
            .map(|(key, value)| (Cbor::Text(key), value))
            .collect(),
    )
    .encode();
    if claim_cbor.len() > C2PA_MAX_MANIFEST_BYTES {
        return Err(malformed(format, "claim exceeds the manifest size limit"));
    }

    let claim_box = jumbf_box(
        fourcc_uuid(b"c2cl"),
        CLAIM_LABEL_V2,
        &[content_box(b"cbor", &claim_cbor)],
    );
    let signature_box = jumbf_box(
        fourcc_uuid(b"c2cs"),
        CLAIM_SIGNATURE_LABEL,
        &[content_box(b"cbor", &[])],
    );
    let assertion_store = jumbf_box(
        fourcc_uuid(b"c2as"),
        ASSERTION_STORE_LABEL,
        &built_assertions,
    );
    let manifest_box = jumbf_box(
        fourcc_uuid(b"c2ma"),
        &ids.manifest_label,
        &[assertion_store, claim_box, signature_box],
    );
    let store = jumbf_box(fourcc_uuid(b"c2pa"), MANIFEST_STORE_LABEL, &[manifest_box]);
    if store.len() > C2PA_MAX_MANIFEST_BYTES {
        return Err(malformed(
            format,
            format!(
                "manifest store is {} bytes, exceeding the {C2PA_MAX_MANIFEST_BYTES}-byte limit",
                store.len()
            ),
        ));
    }
    Ok(store)
}

fn encode_actions_assertion(manifest: &C2paManifest) -> Vec<u8> {
    let mut action_entries: Vec<(&str, Cbor)> =
        vec![("action", Cbor::Text(manifest.action.name().to_string()))];
    if let Some(timestamp) = &manifest.timestamp {
        action_entries.push((
            "when",
            Cbor::Tag(0, Box::new(Cbor::Text(timestamp.clone()))),
        ));
    }
    let mut agent_entries = vec![("name", Cbor::Text(manifest.generator.clone()))];
    if !manifest.generator_version.is_empty() {
        agent_entries.push(("version", Cbor::Text(manifest.generator_version.clone())));
    }
    action_entries.push(("softwareAgent", Cbor::map(agent_entries)));
    let mut params: Vec<(&str, Cbor)> = Vec::new();
    if let Some(source) = &manifest.source_format {
        params.push(("source_format", Cbor::Text(source.clone())));
    }
    if let Some(target) = &manifest.target_format {
        params.push(("target_format", Cbor::Text(target.clone())));
    }
    if !params.is_empty() {
        action_entries.push(("parameters", Cbor::map(params)));
    }
    if let Some(description) = &manifest.description {
        action_entries.push(("description", Cbor::Text(description.clone())));
    }
    Cbor::map(vec![(
        "actions",
        Cbor::Array(vec![Cbor::map(action_entries)]),
    )])
    .encode()
}

fn encode_hash_data_assertion(
    asset_hash: &[u8; 32],
    exclusion_start: u64,
    exclusion_len: u64,
) -> Vec<u8> {
    let exclusion = Cbor::map(vec![
        ("start", Cbor::Uint(exclusion_start)),
        ("length", Cbor::Uint(exclusion_len)),
    ]);
    Cbor::map(vec![
        ("exclusions", Cbor::Array(vec![exclusion])),
        ("name", Cbor::Text("jumbf manifest".to_string())),
        ("alg", Cbor::Text("sha256".to_string())),
        ("hash", Cbor::Bytes(asset_hash.to_vec())),
        ("pad", Cbor::Bytes(Vec::new())),
    ])
    .encode()
}

fn encode_receipt_assertion(receipt: &[u8], embed_receipt: bool) -> Vec<u8> {
    let receipt_hash = sha256(receipt);
    let mut entries = vec![
        ("alg", Cbor::Text("sha256".to_string())),
        ("hash", Cbor::Bytes(receipt_hash.to_vec())),
        ("mediaType", Cbor::Text("application/json".to_string())),
        (
            "format",
            Cbor::Text("claricle.conversion-receipt.v1".to_string()),
        ),
    ];
    if embed_receipt {
        entries.push(("receipt", Cbor::Bytes(receipt.to_vec())));
    }
    Cbor::map(entries).encode()
}

fn cbor_assertion_box(label: &str, cbor: &[u8]) -> Vec<u8> {
    jumbf_box(fourcc_uuid(b"cbor"), label, &[content_box(b"cbor", cbor)])
}

fn jumbf_box(uuid: [u8; 16], label: &str, children: &[Vec<u8>]) -> Vec<u8> {
    let mut payload = jumd_box(uuid, label);
    for child in children {
        payload.extend_from_slice(child);
    }
    content_box(b"jumb", &payload)
}

fn jumd_box(uuid: [u8; 16], label: &str) -> Vec<u8> {
    let mut payload = Vec::with_capacity(17 + label.len() + 1);
    payload.extend_from_slice(&uuid);
    // Requestable | Label present.
    payload.push(0x03);
    payload.extend_from_slice(label.as_bytes());
    payload.push(0);
    content_box(b"jumd", &payload)
}

fn content_box(box_type: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let size = 8usize
        .checked_add(data.len())
        .filter(|size| *size <= u32::MAX as usize)
        .expect("box size fits in the 32-bit LBox field");
    let mut out = Vec::with_capacity(size);
    out.extend_from_slice(&(size as u32).to_be_bytes());
    out.extend_from_slice(box_type);
    out.extend_from_slice(data);
    out
}

fn fourcc_uuid(fourcc: &[u8; 4]) -> [u8; 16] {
    let mut uuid = [0u8; 16];
    uuid[..4].copy_from_slice(fourcc);
    uuid[4..].copy_from_slice(&JUMBF_UUID_SUFFIX);
    uuid
}

fn png_chunk(name: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut crc_input = Vec::with_capacity(4 + data.len());
    crc_input.extend_from_slice(name);
    crc_input.extend_from_slice(data);
    let crc = crc32(&crc_input);
    let mut out = Vec::with_capacity(12 + data.len());
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(name);
    out.extend_from_slice(data);
    out.extend_from_slice(&crc.to_be_bytes());
    out
}

fn jpeg_app11_total_len(store_len: usize) -> usize {
    let segments = store_len.div_ceil(MAX_JPEG_APP11_CHUNK).max(1);
    // Each segment: marker (2) + length (2) + CI/En/Z (8) + chunk; every
    // continuation also repeats the store's LBox/TBox (8).
    store_len + segments * 12 + (segments - 1) * 8
}

fn jpeg_app11_segments(store: &[u8]) -> Result<Vec<Vec<u8>>, Error> {
    if store.len() < 8 {
        return Err(malformed(Format::Jpeg, "manifest store is too short"));
    }
    let mut segments = Vec::new();
    for (index, chunk) in store.chunks(MAX_JPEG_APP11_CHUNK).enumerate() {
        let mut payload = Vec::with_capacity(16 + chunk.len());
        payload.extend_from_slice(b"JP");
        // Box instance number (any unique value; matches the C2PA writer).
        payload.extend_from_slice(&[0x02, 0x11]);
        let sequence = u32::try_from(index + 1)
            .map_err(|_| malformed(Format::Jpeg, "too many JPEG APP11 manifest segments"))?;
        payload.extend_from_slice(&sequence.to_be_bytes());
        if index > 0 {
            payload.extend_from_slice(&store[..8]);
        }
        payload.extend_from_slice(chunk);
        let length = u16::try_from(payload.len() + 2)
            .map_err(|_| malformed(Format::Jpeg, "JPEG APP11 segment exceeds 64 KiB"))?;
        let mut segment = Vec::with_capacity(4 + payload.len());
        segment.push(0xFF);
        segment.push(JPEG_APP11);
        segment.extend_from_slice(&length.to_be_bytes());
        segment.extend_from_slice(&payload);
        segments.push(segment);
    }
    Ok(segments)
}

fn remove_ranges(bytes: &[u8], ranges: &[(usize, usize)]) -> Vec<u8> {
    let mut sorted: Vec<(usize, usize)> = ranges.to_vec();
    sorted.sort_unstable();
    let mut out = Vec::with_capacity(bytes.len());
    let mut cursor = 0usize;
    for (start, end) in sorted {
        if start >= cursor && end <= bytes.len() {
            out.extend_from_slice(&bytes[cursor..start]);
            cursor = end;
        }
    }
    out.extend_from_slice(&bytes[cursor..]);
    out
}

// ---------------------------------------------------------------------------
// Container parsers and locators.
// ---------------------------------------------------------------------------

struct PngChunk<'a> {
    offset: usize,
    full_len: usize,
    name: [u8; 4],
    data: &'a [u8],
}

fn parse_png(bytes: &[u8]) -> Result<Vec<PngChunk<'_>>, String> {
    if bytes.len() < PNG_SIGNATURE.len() || bytes[..PNG_SIGNATURE.len()] != PNG_SIGNATURE {
        return Err("not a PNG datastream: bad signature".to_string());
    }
    let mut chunks = Vec::new();
    let mut pos = PNG_SIGNATURE.len();
    loop {
        if chunks.len() > MAX_PNG_CHUNKS {
            return Err("PNG chunk count exceeds the limit".to_string());
        }
        if pos + 12 > bytes.len() {
            return Err("truncated PNG chunk header".to_string());
        }
        let length =
            u32::from_be_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]])
                as usize;
        let name = [
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ];
        let data_start = pos + 8;
        let data_end = data_start
            .checked_add(length)
            .ok_or_else(|| "PNG chunk length overflow".to_string())?;
        let end = data_end
            .checked_add(4)
            .ok_or_else(|| "PNG chunk length overflow".to_string())?;
        if end > bytes.len() {
            return Err("PNG chunk exceeds the input".to_string());
        }
        chunks.push(PngChunk {
            offset: pos,
            full_len: end - pos,
            name,
            data: &bytes[data_start..data_end],
        });
        pos = end;
        if name == *b"IEND" {
            break;
        }
    }
    Ok(chunks)
}

#[derive(Clone, Copy)]
struct JpegSegmentInfo {
    marker: u8,
    start: usize,
    end: usize,
}

fn parse_jpeg_header(bytes: &[u8]) -> Result<Vec<JpegSegmentInfo>, String> {
    if bytes.len() < 2 || bytes[..2] != JPEG_SOI {
        return Err("not a JPEG stream: bad SOI".to_string());
    }
    let mut segments = Vec::new();
    let mut pos = 2usize;
    loop {
        if segments.len() > MAX_JPEG_SEGMENTS {
            return Err("JPEG segment count exceeds the limit".to_string());
        }
        if pos + 2 > bytes.len() {
            return Err("JPEG ended before SOS/EOI".to_string());
        }
        if bytes[pos] != 0xFF {
            return Err("JPEG marker expected".to_string());
        }
        let marker = bytes[pos + 1];
        if marker == 0x00 || marker == 0xFF {
            return Err("invalid JPEG marker".to_string());
        }
        let marker_start = pos;
        if marker == JPEG_EOI {
            segments.push(JpegSegmentInfo {
                marker,
                start: marker_start,
                end: pos + 2,
            });
            break;
        }
        if marker == 0xD8 || (0xD0..=0xD7).contains(&marker) || marker == 0x01 {
            segments.push(JpegSegmentInfo {
                marker,
                start: marker_start,
                end: pos + 2,
            });
            pos += 2;
            continue;
        }
        if pos + 4 > bytes.len() {
            return Err("truncated JPEG segment length".to_string());
        }
        let seg_len = u16::from_be_bytes([bytes[pos + 2], bytes[pos + 3]]) as usize;
        if seg_len < 2 {
            return Err("invalid JPEG segment length".to_string());
        }
        let end = pos
            .checked_add(2)
            .and_then(|n| n.checked_add(seg_len))
            .ok_or_else(|| "JPEG segment length overflow".to_string())?;
        if end > bytes.len() {
            return Err("JPEG segment exceeds the input".to_string());
        }
        segments.push(JpegSegmentInfo {
            marker,
            start: marker_start,
            end,
        });
        if marker == JPEG_SOS {
            break;
        }
        pos = end;
    }
    Ok(segments)
}

struct JpegC2paGroup {
    segment_ranges: Vec<(usize, usize)>,
    store: Vec<u8>,
}

fn jpeg_c2pa_groups(bytes: &[u8], segments: &[JpegSegmentInfo]) -> Vec<JpegC2paGroup> {
    let mut groups = Vec::new();
    let mut current: Option<JpegC2paGroup> = None;
    let mut current_en = [0u8; 2];
    let mut current_z = 0u32;
    for segment in segments {
        if segment.marker != JPEG_APP11 {
            if let Some(group) = current.take() {
                groups.push(group);
            }
            continue;
        }
        let payload = &bytes[segment.start + 4..segment.end];
        if payload.len() <= 16 || &payload[..2] != b"JP" {
            if let Some(group) = current.take() {
                groups.push(group);
            }
            continue;
        }
        let en = [payload[2], payload[3]];
        let z = u32::from_be_bytes([payload[4], payload[5], payload[6], payload[7]]);
        let continuation = current.as_ref().is_some_and(|group| {
            en == current_en
                && z > current_z
                && group
                    .segment_ranges
                    .last()
                    .is_some_and(|range| range.1 == segment.start)
                && group.store.len() >= 8
                && payload[8..16] == group.store[..8]
        });
        if continuation {
            let group = current.as_mut().expect("continuation requires a group");
            group.segment_ranges.push((segment.start, segment.end));
            group.store.extend_from_slice(&payload[16..]);
            current_z = z;
            continue;
        }
        if let Some(group) = current.take() {
            groups.push(group);
        }
        if payload.len() > 28 && &payload[24..28] == b"c2pa" {
            current = Some(JpegC2paGroup {
                segment_ranges: vec![(segment.start, segment.end)],
                store: payload[8..].to_vec(),
            });
            current_en = en;
            current_z = z;
        }
    }
    if let Some(group) = current.take() {
        groups.push(group);
    }
    groups
}

struct LocatedManifest {
    binding: C2paBinding,
    store: Vec<u8>,
    exclusion_start: u64,
    exclusion_len: u64,
}

fn locate_manifest(bytes: &[u8], format: Format) -> Result<LocatedManifest, Error> {
    match format {
        Format::Png => {
            let chunks = parse_png(bytes).map_err(|detail| malformed(format, detail))?;
            let manifest_chunks: Vec<&PngChunk<'_>> = chunks
                .iter()
                .filter(|chunk| chunk.name == *b"caBX")
                .collect();
            if manifest_chunks.is_empty() {
                return Err(Error::NoC2paManifest { format });
            }
            if manifest_chunks.len() > 1 {
                return Err(malformed(format, "multiple PNG caBX manifest chunks"));
            }
            let chunk = manifest_chunks[0];
            if chunk.data.len() > C2PA_MAX_MANIFEST_BYTES {
                return Err(malformed(format, "manifest store exceeds the size limit"));
            }
            Ok(LocatedManifest {
                binding: C2paBinding::Hard,
                store: chunk.data.to_vec(),
                exclusion_start: chunk.offset as u64,
                exclusion_len: chunk.full_len as u64,
            })
        }
        Format::Jpeg => {
            let segments = parse_jpeg_header(bytes).map_err(|detail| malformed(format, detail))?;
            let groups = jpeg_c2pa_groups(bytes, &segments);
            if groups.is_empty() {
                return Err(Error::NoC2paManifest { format });
            }
            if groups.len() > 1 {
                return Err(malformed(format, "multiple JPEG C2PA manifest groups"));
            }
            let group = &groups[0];
            let first = group.segment_ranges[0].0;
            let last = group.segment_ranges[group.segment_ranges.len() - 1].1;
            if group.store.len() > C2PA_MAX_MANIFEST_BYTES {
                return Err(malformed(format, "manifest store exceeds the size limit"));
            }
            Ok(LocatedManifest {
                binding: C2paBinding::Hard,
                store: group.store.clone(),
                exclusion_start: first as u64,
                exclusion_len: (last - first) as u64,
            })
        }
        Format::Pdf => {
            if !bytes.starts_with(PDF_MAGIC) {
                return Err(malformed(format, "input is not a PDF document"));
            }
            match pdf_soft_manifest(bytes).map_err(|detail| malformed(format, detail))? {
                None => Err(Error::NoC2paManifest { format }),
                Some(located) => {
                    if located.store.len() > C2PA_MAX_MANIFEST_BYTES {
                        return Err(malformed(format, "manifest store exceeds the size limit"));
                    }
                    Ok(located)
                }
            }
        }
        _ => Err(Error::C2paUnsupportedFormat { format }),
    }
}

fn pdf_soft_manifest(bytes: &[u8]) -> Result<Option<LocatedManifest>, String> {
    let marker = PDF_SOFT_MARKER.as_bytes();
    let Some(start) = bytes
        .windows(marker.len())
        .rposition(|window| window == marker)
    else {
        return Ok(None);
    };
    if start > 0 && !bytes[start - 1].is_ascii_whitespace() {
        return Err("PDF soft C2PA manifest comment is not at a token boundary".to_string());
    }
    let after = &bytes[start + marker.len()..];
    let newline = after
        .iter()
        .position(|byte| *byte == b'\n')
        .ok_or_else(|| "PDF soft C2PA manifest comment is not newline-terminated".to_string())?;
    let encoded = &after[..newline];
    if encoded.is_empty() {
        return Err("empty PDF soft C2PA manifest".to_string());
    }
    let store = base64_decode(encoded, "PDF soft C2PA manifest")?;
    if store.len() > C2PA_MAX_MANIFEST_BYTES {
        return Err("manifest store exceeds the size limit".to_string());
    }
    let comment_end = start + marker.len() + newline + 1;
    if !bytes[comment_end..].starts_with(b"startxref") {
        return Err("PDF soft C2PA manifest comment is not before startxref".to_string());
    }
    Ok(Some(LocatedManifest {
        binding: C2paBinding::Soft,
        store,
        exclusion_start: start as u64,
        exclusion_len: (comment_end - start) as u64,
    }))
}

// ---------------------------------------------------------------------------
// Validation.
// ---------------------------------------------------------------------------

struct RawBox<'a> {
    box_type: [u8; 4],
    payload_start: usize,
    end: usize,
    payload: &'a [u8],
}

fn parse_raw_box<'a>(buf: &'a [u8], offset: usize) -> Result<RawBox<'a>, String> {
    if offset.checked_add(8).is_none_or(|end| end > buf.len()) {
        return Err("truncated box header".to_string());
    }
    let size32 = u32::from_be_bytes([
        buf[offset],
        buf[offset + 1],
        buf[offset + 2],
        buf[offset + 3],
    ]);
    let box_type = [
        buf[offset + 4],
        buf[offset + 5],
        buf[offset + 6],
        buf[offset + 7],
    ];
    let (total, header) = match size32 {
        0 => (buf.len() - offset, 8usize),
        1 => {
            if offset + 16 > buf.len() {
                return Err("truncated 64-bit box header".to_string());
            }
            let mut size_bytes = [0u8; 8];
            size_bytes.copy_from_slice(&buf[offset + 8..offset + 16]);
            let size64 = u64::from_be_bytes(size_bytes);
            let total = usize::try_from(size64)
                .map_err(|_| "box size exceeds the address space".to_string())?;
            if total < 16 {
                return Err("invalid box size".to_string());
            }
            (total, 16usize)
        }
        size => {
            let total = size as usize;
            if total < 8 {
                return Err("invalid box size".to_string());
            }
            (total, 8usize)
        }
    };
    let end = offset
        .checked_add(total)
        .ok_or_else(|| "box size overflow".to_string())?;
    if end > buf.len() {
        return Err(format!(
            "box size {total} exceeds the {} available bytes",
            buf.len() - offset
        ));
    }
    let payload_start = offset + header;
    Ok(RawBox {
        box_type,
        payload_start,
        end,
        payload: &buf[payload_start..end],
    })
}

struct ContentChild<'a> {
    box_type: [u8; 4],
    payload: &'a [u8],
}

struct JumbfBox<'a> {
    payload: &'a [u8],
    uuid: [u8; 16],
    label: String,
    children: Vec<JumbfBox<'a>>,
    content: Vec<ContentChild<'a>>,
}

fn parse_jumbf_store<'a>(buf: &'a [u8]) -> Result<JumbfBox<'a>, String> {
    let mut count = 0usize;
    let (root, next) = parse_jumbf_box(buf, 0, 0, &mut count)?;
    if next != buf.len() {
        return Err("trailing bytes after the JUMBF manifest store".to_string());
    }
    Ok(root)
}

fn parse_jumbf_box<'a>(
    buf: &'a [u8],
    offset: usize,
    depth: usize,
    count: &mut usize,
) -> Result<(JumbfBox<'a>, usize), String> {
    if depth > MAX_JUMBF_DEPTH {
        return Err("JUMBF box nesting exceeds the depth limit".to_string());
    }
    *count += 1;
    if *count > MAX_JUMBF_BOXES {
        return Err("JUMBF box count exceeds the limit".to_string());
    }
    let raw = parse_raw_box(buf, offset)?;
    if raw.box_type != *b"jumb" {
        return Err(format!(
            "expected a JUMBF `jumb` box, found `{}`",
            fourcc_string(&raw.box_type)
        ));
    }
    if raw.payload.len() < 8 {
        return Err("JUMBF superbox carries no description box".to_string());
    }
    let desc = parse_raw_box(buf, raw.payload_start)?;
    if desc.box_type != *b"jumd" {
        return Err("JUMBF superbox does not start with a `jumd` description box".to_string());
    }
    if desc.end > raw.end {
        return Err("JUMBF description box exceeds its parent".to_string());
    }
    if desc.payload.len() < 17 {
        return Err("JUMBF description box is too short".to_string());
    }
    let mut uuid = [0u8; 16];
    uuid.copy_from_slice(&desc.payload[..16]);
    let toggles = desc.payload[16];
    let mut pos = 17usize;
    let mut label = String::new();
    if toggles & 0x02 != 0 {
        let rest = &desc.payload[pos..];
        let Some(nul) = rest.iter().position(|byte| *byte == 0) else {
            return Err("JUMBF description label is not NUL-terminated".to_string());
        };
        label = std::str::from_utf8(&rest[..nul])
            .map_err(|_| "JUMBF description label is not UTF-8".to_string())?
            .to_string();
        pos += nul + 1;
    }
    if toggles & 0x04 != 0 {
        if desc.payload.len() < pos + 4 {
            return Err("JUMBF description box is truncated at the id field".to_string());
        }
        pos += 4;
    }
    if toggles & 0x08 != 0 && desc.payload.len() < pos + 32 {
        return Err("JUMBF description box is truncated at the signature field".to_string());
    }
    let mut children = Vec::new();
    let mut content = Vec::new();
    let mut child_offset = desc.end;
    while child_offset < raw.end {
        if child_offset + 8 > raw.end {
            return Err("truncated JUMBF child box header".to_string());
        }
        let child_type = [
            buf[child_offset + 4],
            buf[child_offset + 5],
            buf[child_offset + 6],
            buf[child_offset + 7],
        ];
        if child_type == *b"jumb" {
            let (child, next) = parse_jumbf_box(buf, child_offset, depth + 1, count)?;
            if next > raw.end {
                return Err("JUMBF child box exceeds its parent".to_string());
            }
            children.push(child);
            child_offset = next;
        } else {
            *count += 1;
            if *count > MAX_JUMBF_BOXES {
                return Err("JUMBF box count exceeds the limit".to_string());
            }
            let child = parse_raw_box(buf, child_offset)?;
            if child.end > raw.end {
                return Err("JUMBF content box exceeds its parent".to_string());
            }
            content.push(ContentChild {
                box_type: child.box_type,
                payload: child.payload,
            });
            child_offset = child.end;
        }
    }
    if child_offset != raw.end {
        return Err("JUMBF child boxes do not fill their parent".to_string());
    }
    Ok((
        JumbfBox {
            payload: raw.payload,
            uuid,
            label,
            children,
            content,
        },
        raw.end,
    ))
}

struct AssertionEntry {
    label: String,
    payload_hash: [u8; 32],
    cbor: Option<Cbor>,
}

struct ParsedClaim {
    generator: String,
    generator_version: Option<String>,
    title: Option<String>,
}

fn validate_located(
    bytes: &[u8],
    format: Format,
    located: &LocatedManifest,
) -> Result<C2paValidationReport, Error> {
    let store = parse_jumbf_store(&located.store).map_err(|detail| malformed(format, detail))?;
    if store.uuid != fourcc_uuid(b"c2pa") {
        return Err(malformed(
            format,
            "JUMBF store is not a C2PA manifest store (`c2pa` type)",
        ));
    }
    if store.label != MANIFEST_STORE_LABEL && !store.label.starts_with("c2pa.") {
        return Err(malformed(
            format,
            format!("unexpected manifest store label `{}`", store.label),
        ));
    }
    let manifest = store
        .children
        .iter()
        .find(|child| child.uuid == fourcc_uuid(b"c2ma"))
        .ok_or_else(|| malformed(format, "C2PA manifest store has no `c2ma` manifest"))?;
    if manifest.label.is_empty() {
        return Err(malformed(format, "C2PA manifest has no label"));
    }

    let assertion_store = manifest
        .children
        .iter()
        .find(|child| child.uuid == fourcc_uuid(b"c2as"))
        .ok_or_else(|| malformed(format, "C2PA manifest has no assertion store"))?;
    let claim_box = manifest
        .children
        .iter()
        .find(|child| child.uuid == fourcc_uuid(b"c2cl"))
        .ok_or_else(|| malformed(format, "C2PA manifest has no claim box"))?;
    let signature_status = match manifest
        .children
        .iter()
        .find(|child| child.uuid == fourcc_uuid(b"c2cs"))
    {
        None => C2paSignature::Unsigned,
        Some(signature_box) => {
            let has_signature = signature_box
                .content
                .iter()
                .any(|content| !content.payload.is_empty() && content.payload != [0xf6]);
            if has_signature {
                C2paSignature::PresentUnverified
            } else {
                C2paSignature::Unsigned
            }
        }
    };

    let assertions = parse_assertion_store(assertion_store, format)?;
    let claim_value = claim_box
        .content
        .iter()
        .find(|content| content.box_type == *b"cbor")
        .ok_or_else(|| malformed(format, "claim box carries no CBOR content box"))?;
    if claim_box
        .content
        .iter()
        .filter(|content| content.box_type == *b"cbor")
        .count()
        != 1
    {
        return Err(malformed(
            format,
            "claim box must carry one CBOR content box",
        ));
    }
    let claim_cbor =
        decode_cbor(claim_value.payload).map_err(|detail| malformed(format, detail))?;
    let claim = verify_claim(
        &manifest.label,
        &claim_box.label,
        &claim_cbor,
        &assertions,
        format,
    )?;

    let hash_entry = assertions
        .iter()
        .find(|entry| label_base(&entry.label) == ASSERTION_HASH_DATA)
        .ok_or_else(|| malformed(format, "C2PA manifest has no c2pa.hash.data assertion"))?;
    let hash_value = hash_entry
        .cbor
        .as_ref()
        .ok_or_else(|| malformed(format, "c2pa.hash.data assertion is not CBOR"))?;
    let (alg, bound_hash) = verify_hash_data(hash_value, located, format)?;
    let computed = sha256_excluding(bytes, located.exclusion_start, located.exclusion_len)
        .map_err(|detail| malformed(format, detail))?;
    if computed != bound_hash {
        return Err(Error::C2paHashMismatch {
            format,
            expected: hex(&bound_hash),
            actual: hex(&computed),
        });
    }

    let mut actions = Vec::new();
    let mut receipt_hash = None;
    let mut receipt_embedded = false;
    for entry in &assertions {
        if label_base(&entry.label) == ASSERTION_ACTIONS {
            let value = entry
                .cbor
                .as_ref()
                .ok_or_else(|| malformed(format, "c2pa.actions assertion is not CBOR"))?;
            collect_actions(value, &mut actions).map_err(|detail| malformed(format, detail))?;
        } else if entry.label == ASSERTION_RECEIPT {
            let value = entry
                .cbor
                .as_ref()
                .ok_or_else(|| malformed(format, "claricle.receipt assertion is not CBOR"))?;
            let (hash, embedded) =
                verify_receipt(value).map_err(|detail| malformed(format, detail))?;
            receipt_hash = Some(hex(&hash));
            receipt_embedded = embedded;
        }
    }

    Ok(C2paValidationReport {
        format,
        binding: located.binding,
        manifest_label: manifest.label.clone(),
        claim_generator: claim.generator,
        claim_generator_version: claim.generator_version,
        title: claim.title,
        actions,
        assertions: assertions.iter().map(|entry| entry.label.clone()).collect(),
        asset_hash_alg: alg,
        asset_hash: hex(&bound_hash),
        asset_hash_verified: true,
        signature: signature_status,
        receipt_hash,
        receipt_embedded,
    })
}

fn parse_assertion_store(
    assertion_store: &JumbfBox<'_>,
    format: Format,
) -> Result<Vec<AssertionEntry>, Error> {
    if assertion_store.children.len() > MAX_ASSERTIONS {
        return Err(malformed(
            format,
            format!(
                "assertion store has {} assertions, exceeding the {MAX_ASSERTIONS} limit",
                assertion_store.children.len()
            ),
        ));
    }
    let mut entries = Vec::with_capacity(assertion_store.children.len());
    for child in &assertion_store.children {
        if child.uuid != fourcc_uuid(b"cbor") && child.uuid != fourcc_uuid(b"json") {
            return Err(malformed(
                format,
                format!("unsupported assertion type in store for `{}`", child.label),
            ));
        }
        if child.label.is_empty() {
            return Err(malformed(format, "assertion has an empty label"));
        }
        if entries
            .iter()
            .any(|entry: &AssertionEntry| entry.label == child.label)
        {
            return Err(malformed(
                format,
                format!("duplicate assertion label `{}`", child.label),
            ));
        }
        // The claim hash covers the bytes of the assertion superbox after
        // its outer `jumb` header: the description box plus content box.
        let payload_hash = sha256(child.payload);
        let cbor = match child
            .content
            .iter()
            .find(|content| content.box_type == *b"cbor")
        {
            Some(content) => Some(
                decode_cbor(content.payload)
                    .map_err(|detail| malformed(format, format!("{}: {detail}", child.label)))?,
            ),
            None => None,
        };
        entries.push(AssertionEntry {
            label: child.label.clone(),
            payload_hash,
            cbor,
        });
    }
    Ok(entries)
}

fn verify_claim(
    manifest_label: &str,
    claim_label: &str,
    claim: &Cbor,
    assertions: &[AssertionEntry],
    format: Format,
) -> Result<ParsedClaim, Error> {
    claim
        .as_map()
        .ok_or_else(|| malformed(format, "claim is not a CBOR map"))?;
    let signature_uri = map_get(claim, "signature")
        .and_then(Cbor::as_text)
        .ok_or_else(|| malformed(format, "claim has no signature URI"))?;
    let expected_signature_uri =
        format!("self#jumbf=/c2pa/{manifest_label}/{CLAIM_SIGNATURE_LABEL}");
    let relative_signature_uri = format!("self#jumbf={CLAIM_SIGNATURE_LABEL}");
    if signature_uri != expected_signature_uri && signature_uri != relative_signature_uri {
        return Err(malformed(
            format,
            format!(
                "claim signature URI `{signature_uri}` does not name this manifest's signature box"
            ),
        ));
    }
    let created = map_get(claim, "created_assertions");
    let v1_assertions = map_get(claim, "assertions");
    let (refs, is_v2) = match (created, v1_assertions) {
        (Some(refs), None) => (refs, true),
        (None, Some(refs)) => (refs, false),
        _ => {
            return Err(malformed(
                format,
                "claim must carry either created_assertions or assertions",
            ))
        }
    };
    let mut referenced: Vec<String> = Vec::new();
    let mut all_refs: Vec<&Cbor> = refs
        .as_array()
        .ok_or_else(|| malformed(format, "claim assertions list is not a CBOR array"))?
        .iter()
        .collect();
    if is_v2 {
        if let Some(gathered) = map_get(claim, "gathered_assertions") {
            all_refs.extend(
                gathered
                    .as_array()
                    .ok_or_else(|| {
                        malformed(format, "claim gathered_assertions list is not a CBOR array")
                    })?
                    .iter(),
            );
        }
    }
    if all_refs.is_empty() {
        return Err(malformed(format, "claim lists no assertions"));
    }
    for reference in all_refs {
        let url = map_get(reference, "url")
            .and_then(Cbor::as_text)
            .ok_or_else(|| malformed(format, "claim assertion reference has no url"))?;
        let alg = match map_get(reference, "alg") {
            Some(value) => value
                .as_text()
                .ok_or_else(|| malformed(format, "claim assertion reference alg is not text"))?,
            None => "sha256",
        };
        if alg != "sha256" {
            return Err(malformed(
                format,
                format!("unsupported claim assertion hash algorithm `{alg}`"),
            ));
        }
        let hash = map_get(reference, "hash")
            .and_then(Cbor::as_bytes)
            .ok_or_else(|| malformed(format, "claim assertion reference has no hash"))?;
        let label = assertion_label_from_uri(url).ok_or_else(|| {
            malformed(
                format,
                format!("claim assertion URI `{url}` does not name an assertion"),
            )
        })?;
        let entry = assertions
            .iter()
            .find(|entry| entry.label == label)
            .ok_or_else(|| {
                malformed(
                    format,
                    format!("claim references missing assertion `{label}`"),
                )
            })?;
        if hash != entry.payload_hash.as_slice() {
            return Err(malformed(
                format,
                format!("claim hash mismatch for assertion `{label}`"),
            ));
        }
        if !referenced.iter().any(|known| known == label) {
            referenced.push(label.to_string());
        }
    }
    for entry in assertions {
        if !referenced.iter().any(|label| label == &entry.label) {
            return Err(malformed(
                format,
                format!("assertion `{}` is not referenced by the claim", entry.label),
            ));
        }
    }
    if let Some(alg) = map_get(claim, "alg") {
        let alg = alg
            .as_text()
            .ok_or_else(|| malformed(format, "claim alg is not text"))?;
        if alg != "sha256" {
            return Err(malformed(
                format,
                format!("unsupported claim hash algorithm `{alg}`"),
            ));
        }
    }
    if claim_label != CLAIM_LABEL_V2 && claim_label != CLAIM_LABEL_V1 {
        return Err(malformed(
            format,
            format!("unsupported claim box label `{claim_label}`"),
        ));
    }
    if is_v2 && claim_label != CLAIM_LABEL_V2 {
        return Err(malformed(
            format,
            "claim uses created_assertions but is not labelled c2pa.claim.v2",
        ));
    }
    if !is_v2 && claim_label != CLAIM_LABEL_V1 {
        return Err(malformed(
            format,
            "claim uses assertions but is not labelled c2pa.claim",
        ));
    }

    let (generator, generator_version) = if is_v2 {
        let info = map_get(claim, "claim_generator_info")
            .ok_or_else(|| malformed(format, "claim has no claim_generator_info"))?;
        let name = map_get(info, "name")
            .and_then(Cbor::as_text)
            .ok_or_else(|| malformed(format, "claim_generator_info has no name"))?;
        let version = map_get(info, "version")
            .and_then(Cbor::as_text)
            .map(str::to_string);
        (name.to_string(), version)
    } else {
        match map_get(claim, "claim_generator_info") {
            Some(Cbor::Array(items)) => {
                let info = items
                    .first()
                    .ok_or_else(|| malformed(format, "claim_generator_info array is empty"))?;
                let name = map_get(info, "name")
                    .and_then(Cbor::as_text)
                    .ok_or_else(|| malformed(format, "claim_generator_info has no name"))?;
                let version = map_get(info, "version")
                    .and_then(Cbor::as_text)
                    .map(str::to_string);
                (name.to_string(), version)
            }
            _ => {
                let name = map_get(claim, "claim_generator")
                    .and_then(Cbor::as_text)
                    .ok_or_else(|| malformed(format, "claim has no claim generator"))?;
                (name.to_string(), None)
            }
        }
    };
    let title = map_get(claim, "dc:title")
        .and_then(Cbor::as_text)
        .map(str::to_string);
    Ok(ParsedClaim {
        generator,
        generator_version,
        title,
    })
}

fn verify_hash_data(
    value: &Cbor,
    located: &LocatedManifest,
    format: Format,
) -> Result<(String, [u8; 32]), Error> {
    let alg = map_get(value, "alg")
        .and_then(Cbor::as_text)
        .ok_or_else(|| malformed(format, "c2pa.hash.data has no alg"))?
        .to_string();
    if alg != "sha256" {
        return Err(malformed(
            format,
            format!("unsupported c2pa.hash.data algorithm `{alg}`"),
        ));
    }
    let hash = map_get(value, "hash")
        .and_then(Cbor::as_bytes)
        .ok_or_else(|| malformed(format, "c2pa.hash.data has no hash"))?;
    let bound_hash: [u8; 32] = hash
        .try_into()
        .map_err(|_| malformed(format, "c2pa.hash.data hash is not 32 bytes"))?;
    let exclusions = map_get(value, "exclusions")
        .and_then(Cbor::as_array)
        .ok_or_else(|| malformed(format, "c2pa.hash.data has no exclusions"))?;
    if exclusions.is_empty() {
        return Err(malformed(format, "c2pa.hash.data exclusions list is empty"));
    }
    let mut matched = false;
    for exclusion in exclusions {
        let start = map_get(exclusion, "start")
            .and_then(Cbor::as_uint)
            .ok_or_else(|| malformed(format, "hash exclusion start is not an unsigned integer"))?;
        let length = map_get(exclusion, "length")
            .and_then(Cbor::as_uint)
            .ok_or_else(|| malformed(format, "hash exclusion length is not an unsigned integer"))?;
        if start != located.exclusion_start || length != located.exclusion_len {
            return Err(malformed(
                format,
                format!(
                    "hash exclusion ({start}, {length}) does not match the manifest location ({}, {})",
                    located.exclusion_start, located.exclusion_len
                ),
            ));
        }
        matched = true;
    }
    if !matched {
        return Err(malformed(
            format,
            "c2pa.hash.data has no exclusion for the manifest",
        ));
    }
    Ok((alg, bound_hash))
}

fn collect_actions(value: &Cbor, actions: &mut Vec<String>) -> Result<(), String> {
    let list = map_get(value, "actions")
        .and_then(Cbor::as_array)
        .ok_or_else(|| "c2pa.actions has no actions array".to_string())?;
    for action in list {
        let name = map_get(action, "action")
            .and_then(Cbor::as_text)
            .ok_or_else(|| "c2pa.actions entry has no action label".to_string())?;
        actions.push(name.to_string());
    }
    Ok(())
}

fn verify_receipt(value: &Cbor) -> Result<([u8; 32], bool), String> {
    let alg = map_get(value, "alg")
        .and_then(Cbor::as_text)
        .ok_or_else(|| "claricle.receipt has no alg".to_string())?;
    if alg != "sha256" {
        return Err(format!("unsupported claricle.receipt algorithm `{alg}`"));
    }
    let hash = map_get(value, "hash")
        .and_then(Cbor::as_bytes)
        .ok_or_else(|| "claricle.receipt has no hash".to_string())?;
    let bound: [u8; 32] = hash
        .try_into()
        .map_err(|_| "claricle.receipt hash is not 32 bytes".to_string())?;
    let embedded = match map_get(value, "receipt").and_then(Cbor::as_bytes) {
        Some(receipt) => {
            let actual = sha256(receipt);
            if actual != bound {
                return Err("claricle.receipt embedded receipt does not match its hash".to_string());
            }
            true
        }
        None => false,
    };
    Ok((bound, embedded))
}

fn assertion_label_from_uri(uri: &str) -> Option<&str> {
    let path = uri.strip_prefix("self#jumbf=").unwrap_or(uri);
    let path = path.trim_start_matches('/');
    let parts: Vec<&str> = path.split('/').collect();
    for (index, part) in parts.iter().enumerate() {
        if *part == ASSERTION_STORE_LABEL {
            return parts.get(index + 1).copied();
        }
    }
    None
}

fn label_base(label: &str) -> &str {
    let without_instance = match label.rfind("__") {
        Some(index) if label[index + 2..].chars().all(|c| c.is_ascii_digit()) => &label[..index],
        _ => label,
    };
    if let Some(index) = without_instance.rfind(".v") {
        let suffix = &without_instance[index + 2..];
        if !suffix.is_empty() && suffix.chars().all(|c| c.is_ascii_digit()) {
            return &without_instance[..index];
        }
    }
    without_instance
}

fn sha256(data: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(data);
    let digest = hasher.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

fn sha256_excluding(bytes: &[u8], start: u64, length: u64) -> Result<[u8; 32], String> {
    let start = usize::try_from(start).map_err(|_| "exclusion start exceeds address space")?;
    let length = usize::try_from(length).map_err(|_| "exclusion length exceeds address space")?;
    let end = start
        .checked_add(length)
        .ok_or_else(|| "exclusion range overflow".to_string())?;
    if end > bytes.len() {
        return Err("exclusion range exceeds the asset".to_string());
    }
    let mut hasher = Sha256::new();
    hasher.update(&bytes[..start]);
    hasher.update(&bytes[end..]);
    let digest = hasher.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    Ok(out)
}

fn fourcc_string(fourcc: &[u8; 4]) -> String {
    fourcc
        .iter()
        .map(|byte| {
            if byte.is_ascii_graphic() {
                char::from(*byte)
            } else {
                '?'
            }
        })
        .collect()
}

fn malformed(format: Format, detail: impl Into<String>) -> Error {
    Error::C2paMalformed {
        format,
        detail: detail.into(),
    }
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(char::from(DIGITS[(byte >> 4) as usize]));
        out.push(char::from(DIGITS[(byte & 0x0f) as usize]));
    }
    out
}

fn uuid_hyphenated(uuid: &[u8; 16]) -> String {
    let raw = hex(uuid);
    format!(
        "{}-{}-{}-{}-{}",
        &raw[0..8],
        &raw[8..12],
        &raw[12..16],
        &raw[16..20],
        &raw[20..32]
    )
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

// ---------------------------------------------------------------------------
// Base64 (for the PDF soft binding comment).
// ---------------------------------------------------------------------------

const BASE64_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64_encode(input: &[u8]) -> String {
    let mut out = String::with_capacity(base64_encoded_len(input.len()));
    for chunk in input.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = u32::from(*chunk.get(1).unwrap_or(&0));
        let b2 = u32::from(*chunk.get(2).unwrap_or(&0));
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(char::from(
            BASE64_ALPHABET[((triple >> 18) & 0x3f) as usize],
        ));
        out.push(char::from(
            BASE64_ALPHABET[((triple >> 12) & 0x3f) as usize],
        ));
        if chunk.len() > 1 {
            out.push(char::from(BASE64_ALPHABET[((triple >> 6) & 0x3f) as usize]));
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(char::from(BASE64_ALPHABET[(triple & 0x3f) as usize]));
        } else {
            out.push('=');
        }
    }
    out
}

fn base64_encoded_len(input_len: usize) -> usize {
    input_len.div_ceil(3) * 4
}

fn base64_decode(input: &[u8], context: &str) -> Result<Vec<u8>, String> {
    if input.is_empty() {
        return Ok(Vec::new());
    }
    if !input.len().is_multiple_of(4) {
        return Err(format!("{context} is not valid Base64 (length)"));
    }
    let mut out = Vec::with_capacity(input.len() / 4 * 3);
    for (chunk_index, chunk) in input.chunks(4).enumerate() {
        let last_chunk = (chunk_index + 1) * 4 == input.len();
        let mut values = [0u8; 4];
        let mut padding = 0usize;
        for (index, byte) in chunk.iter().enumerate() {
            if *byte == b'=' {
                if !last_chunk || index < 2 {
                    return Err(format!("{context} is not valid Base64 (padding)"));
                }
                padding += 1;
                values[index] = 0;
            } else {
                if padding > 0 {
                    return Err(format!("{context} is not valid Base64 (padding)"));
                }
                values[index] = base64_value(*byte)
                    .ok_or_else(|| format!("{context} is not valid Base64 (character)"))?;
            }
        }
        let triple = (u32::from(values[0]) << 18)
            | (u32::from(values[1]) << 12)
            | (u32::from(values[2]) << 6)
            | u32::from(values[3]);
        out.push(((triple >> 16) & 0xff) as u8);
        if padding < 2 {
            out.push(((triple >> 8) & 0xff) as u8);
        }
        if padding < 1 {
            out.push((triple & 0xff) as u8);
        }
    }
    Ok(out)
}

fn base64_value(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Deterministic CBOR (RFC 8949 definite-length subset used by C2PA).
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
enum Cbor {
    Uint(u64),
    Nint(i64),
    Bytes(Vec<u8>),
    Text(String),
    Array(Vec<Cbor>),
    Map(Vec<(Cbor, Cbor)>),
    Tag(u64, Box<Cbor>),
    Bool(bool),
    Null,
}

impl Cbor {
    fn map(entries: Vec<(&str, Cbor)>) -> Cbor {
        Cbor::Map(
            entries
                .into_iter()
                .map(|(key, value)| (Cbor::Text(key.to_string()), value))
                .collect(),
        )
    }

    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.encode_into(&mut out);
        out
    }

    fn encode_into(&self, out: &mut Vec<u8>) {
        match self {
            Cbor::Uint(value) => encode_head(out, 0, *value),
            Cbor::Nint(value) => {
                let magnitude = (-1i128 - i128::from(*value)) as u64;
                encode_head(out, 1, magnitude);
            }
            Cbor::Bytes(bytes) => {
                encode_head(out, 2, bytes.len() as u64);
                out.extend_from_slice(bytes);
            }
            Cbor::Text(text) => {
                encode_head(out, 3, text.len() as u64);
                out.extend_from_slice(text.as_bytes());
            }
            Cbor::Array(items) => {
                encode_head(out, 4, items.len() as u64);
                for item in items {
                    item.encode_into(out);
                }
            }
            Cbor::Map(entries) => {
                encode_head(out, 5, entries.len() as u64);
                for (key, value) in entries {
                    key.encode_into(out);
                    value.encode_into(out);
                }
            }
            Cbor::Tag(tag, value) => {
                encode_head(out, 6, *tag);
                value.encode_into(out);
            }
            Cbor::Bool(value) => out.push(if *value { 0xf5 } else { 0xf4 }),
            Cbor::Null => out.push(0xf6),
        }
    }

    fn as_map(&self) -> Option<&[(Cbor, Cbor)]> {
        match self {
            Cbor::Map(entries) => Some(entries),
            _ => None,
        }
    }

    fn as_array(&self) -> Option<&[Cbor]> {
        match self {
            Cbor::Array(items) => Some(items),
            _ => None,
        }
    }

    fn as_text(&self) -> Option<&str> {
        match self {
            Cbor::Text(text) => Some(text),
            _ => None,
        }
    }

    fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            Cbor::Bytes(bytes) => Some(bytes),
            _ => None,
        }
    }

    fn as_uint(&self) -> Option<u64> {
        match self {
            Cbor::Uint(value) => Some(*value),
            _ => None,
        }
    }
}

fn encode_head(out: &mut Vec<u8>, major: u8, value: u64) {
    let prefix = major << 5;
    if value < 24 {
        out.push(prefix | value as u8);
    } else if value <= u64::from(u8::MAX) {
        out.push(prefix | 24);
        out.push(value as u8);
    } else if value <= u64::from(u16::MAX) {
        out.push(prefix | 25);
        out.extend_from_slice(&(value as u16).to_be_bytes());
    } else if value <= u64::from(u32::MAX) {
        out.push(prefix | 26);
        out.extend_from_slice(&(value as u32).to_be_bytes());
    } else {
        out.push(prefix | 27);
        out.extend_from_slice(&value.to_be_bytes());
    }
}

fn map_get<'a>(value: &'a Cbor, key: &str) -> Option<&'a Cbor> {
    let entries = value.as_map()?;
    entries.iter().find_map(|(candidate, value)| {
        if candidate.as_text() == Some(key) {
            Some(value)
        } else {
            None
        }
    })
}

fn decode_cbor(bytes: &[u8]) -> Result<Cbor, String> {
    let mut pos = 0usize;
    let mut items = 0usize;
    let value = decode_cbor_at(bytes, &mut pos, 0, &mut items)?;
    if pos != bytes.len() {
        return Err("trailing bytes after CBOR value".to_string());
    }
    Ok(value)
}

fn decode_cbor_at(
    bytes: &[u8],
    pos: &mut usize,
    depth: usize,
    items: &mut usize,
) -> Result<Cbor, String> {
    if depth > MAX_CBOR_DEPTH {
        return Err("CBOR nesting exceeds the depth limit".to_string());
    }
    *items += 1;
    if *items > MAX_CBOR_ITEMS {
        return Err("CBOR item count exceeds the limit".to_string());
    }
    let initial = *bytes
        .get(*pos)
        .ok_or_else(|| "truncated CBOR item".to_string())?;
    *pos += 1;
    let major = initial >> 5;
    let additional = initial & 0x1f;
    match major {
        0 => {
            let value = decode_cbor_argument(bytes, pos, additional)?;
            Ok(Cbor::Uint(value))
        }
        1 => {
            let value = decode_cbor_argument(bytes, pos, additional)?;
            if value > i64::MAX as u64 + 1 {
                return Err("CBOR negative integer out of range".to_string());
            }
            Ok(Cbor::Nint(-1i64 - value as i64))
        }
        2 => {
            let len = decode_cbor_argument(bytes, pos, additional)?;
            let len = usize::try_from(len).map_err(|_| "CBOR byte string too long")?;
            let end = (*pos)
                .checked_add(len)
                .ok_or_else(|| "CBOR byte string length overflow".to_string())?;
            let slice = bytes
                .get(*pos..end)
                .ok_or_else(|| "truncated CBOR byte string".to_string())?;
            *pos = end;
            Ok(Cbor::Bytes(slice.to_vec()))
        }
        3 => {
            let len = decode_cbor_argument(bytes, pos, additional)?;
            let len = usize::try_from(len).map_err(|_| "CBOR text string too long")?;
            let end = (*pos)
                .checked_add(len)
                .ok_or_else(|| "CBOR text string length overflow".to_string())?;
            let slice = bytes
                .get(*pos..end)
                .ok_or_else(|| "truncated CBOR text string".to_string())?;
            *pos = end;
            let text = std::str::from_utf8(slice)
                .map_err(|_| "CBOR text string is not UTF-8".to_string())?;
            Ok(Cbor::Text(text.to_string()))
        }
        4 => {
            let len = decode_cbor_argument(bytes, pos, additional)?;
            let len = usize::try_from(len).map_err(|_| "CBOR array too long")?;
            if len > MAX_CBOR_ITEMS {
                return Err("CBOR array length exceeds the limit".to_string());
            }
            let mut items_out = Vec::with_capacity(len.min(64));
            for _ in 0..len {
                items_out.push(decode_cbor_at(bytes, pos, depth + 1, items)?);
            }
            Ok(Cbor::Array(items_out))
        }
        5 => {
            let len = decode_cbor_argument(bytes, pos, additional)?;
            let len = usize::try_from(len).map_err(|_| "CBOR map too long")?;
            if len > MAX_CBOR_ITEMS {
                return Err("CBOR map length exceeds the limit".to_string());
            }
            let mut entries = Vec::with_capacity(len.min(64));
            for _ in 0..len {
                let key = decode_cbor_at(bytes, pos, depth + 1, items)?;
                let value = decode_cbor_at(bytes, pos, depth + 1, items)?;
                entries.push((key, value));
            }
            Ok(Cbor::Map(entries))
        }
        6 => {
            let tag = decode_cbor_argument(bytes, pos, additional)?;
            let inner = decode_cbor_at(bytes, pos, depth + 1, items)?;
            Ok(Cbor::Tag(tag, Box::new(inner)))
        }
        7 => match additional {
            20 => Ok(Cbor::Bool(false)),
            21 => Ok(Cbor::Bool(true)),
            22 => Ok(Cbor::Null),
            _ => Err(format!("unsupported CBOR simple value 0x{initial:02x}")),
        },
        _ => Err(format!("unsupported CBOR major type {major}")),
    }
}

fn decode_cbor_argument(bytes: &[u8], pos: &mut usize, additional: u8) -> Result<u64, String> {
    match additional {
        0..=23 => Ok(u64::from(additional)),
        24 => {
            let value = *bytes
                .get(*pos)
                .ok_or_else(|| "truncated CBOR argument".to_string())?;
            *pos += 1;
            Ok(u64::from(value))
        }
        25 => {
            let slice = take_cbor_bytes::<2>(bytes, pos)?;
            Ok(u64::from(u16::from_be_bytes(slice)))
        }
        26 => {
            let slice = take_cbor_bytes::<4>(bytes, pos)?;
            Ok(u64::from(u32::from_be_bytes(slice)))
        }
        27 => {
            let slice = take_cbor_bytes::<8>(bytes, pos)?;
            Ok(u64::from_be_bytes(slice))
        }
        _ => Err("indefinite-length or reserved CBOR argument".to_string()),
    }
}

fn take_cbor_bytes<const N: usize>(bytes: &[u8], pos: &mut usize) -> Result<[u8; N], String> {
    let end = (*pos)
        .checked_add(N)
        .ok_or_else(|| "CBOR argument offset overflow".to_string())?;
    let slice = bytes
        .get(*pos..end)
        .ok_or_else(|| "truncated CBOR argument".to_string())?;
    let mut out = [0u8; N];
    out.copy_from_slice(slice);
    *pos = end;
    Ok(out)
}
