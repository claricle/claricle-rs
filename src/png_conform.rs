//! # png_conform — the PNG datastream conformance lens
//!
//! The conformance lens for PNG (claricle/claricle#172 / #214) walks a PNG
//! datastream directly and renders the findings as a diagnostics-v1
//! [`Report`] from [`eikogram::diagnostics`]. The lens lives in the hub
//! crate itself: `eikopixel-png` publishes the chunk-tree model and the
//! serializer but no folded `conform` module, so [`crate::conform`] runs
//! this module for [`Format::Png`](crate::Format::Png). The report's
//! producer is therefore `claricle` at the hub crate's version; the lenses
//! folded into a vector format crate name that crate instead
//! (`eikogram-pdf`, `eikogram-cgm`, `eikogram-ps`, `eikogram-svg`).
//!
//! ## Profile
//!
//! The lens defines one profile: the PNG 1.2 datastream rules
//! (ISO/IEC 15948:2004, technically identical to W3C REC-PNG-20031110).
//! The profile argument names are `png` (the default and the name listed by
//! [`known_profiles`]), `png-1.2` and `png1`; the report writes profile id
//! `png-1.2`.
//!
//! ## Requirements
//!
//! Requirement ids follow the stable requirement catalog of the
//! `eikopixel-png` diagnostics (`eikopixel-png-ruby/config/diagnostics.yml`,
//! shared with the Ruby `png_conform` lens), so a Rust report and a Ruby
//! report name the same requirement for the same violation:
//! `all.signature.unknown`, `all.chunk.*`, `png.IHDR.*`, `png.PLTE.*`,
//! `png.IDAT.*`, `png.IEND.*`, `png.tRNS.*`, `png.chunk.unknown-critical`,
//! `apng.acTL.*`, `apng.fcTL.*`, `apng.fdAT.*`. Requirement ids the catalog
//! does not define yet use the same shape and are included in
//! [`known_requirement_ids`]: `png.signature.unsupported` (an MNG or JNG
//! datastream is not a PNG datastream), `png.IHDR.single-instance`,
//! `png.IHDR.pixel-limit`, `png.PLTE.missing`, `png.PLTE.after-idat`,
//! `png.PLTE.single-instance`, `png.IDAT.contiguous`, `png.chunk.crc` (the
//! CRC of a chunk with no per-chunk catalog id), `png.chunk.type-characters`,
//! `png.chunk.reserved-bit`, `png.chunk.input-limit`,
//! `png.chunk.count-limit`, `png.lens.diagnostic-limit` and
//! `apng.acTL.single-instance`.
//!
//! Each diagnostic carries:
//!
//! * `kind` (the catalog's kind): `presence`, `ordering`, `value`,
//!   `length`, `integrity`, `consistency`, `multiplicity` or `policy`;
//! * `requirement_id`: the stable id above;
//! * `message`: the finding text, including the offending value;
//! * `citations`: one citation of the ISO/IEC 15948 section (or the APNG
//!   specification section for APNG chunks) the requirement comes from;
//! * `location`: a binary location at the offending chunk's length field
//!   (`byte_offset`, `byte_length`, `record_index`, `record_type`) where a
//!   chunk position is known, and none for findings without one (missing
//!   chunks, the signature, lens limits);
//! * `context`: `chunk_type`, `offset`, `chunk_index`, plus rule-specific
//!   values (`field`, `expected`, `actual`, `declared_length`, `width`,
//!   `height`, `limit`, `trailing_bytes`, `recorded`).
//!
//! `valid` is derived by [`Report::new`]: true when the report carries no
//! error diagnostic (warnings alone keep a report valid). The report is
//! deterministic by construction: chunk order, rule order within a chunk,
//! end-of-stream findings last, no timestamp, `BTreeMap` context.
//!
//! ## Scope and limits
//!
//! * The chunk walk covers the 8-byte signature, then each chunk's 4-byte
//!   length, 4-byte type, data and 4-byte CRC-32 (checked against the
//!   zlib polynomial). IHDR fields, chunk ordering, PLTE rules, tRNS
//!   rules, the IDAT/IEND structure, unknown critical chunks and the
//!   chunk-type character and reserved-bit rules are validated; APNG's
//!   `acTL`, `fcTL` and `fdAT` chunks are checked for their basic length,
//!   ordering, sequence-number and frame-geometry rules. Other ancillary
//!   chunk payloads are checked for framing, chunk-type legality and CRC
//!   only.
//! * IDAT data is never inflated: a datastream with a well-formed chunk
//!   tree and valid CRCs conforms even when its zlib stream is corrupt.
//!   That is the chunk-level scope of the Ruby `png_conform` lens.
//! * Work is bounded: at most [`MAX_INPUT_BYTES`] input bytes,
//!   [`MAX_CHUNKS`] chunks, [`MAX_PIXELS`] declared pixels and
//!   [`MAX_DIAGNOSTICS`] diagnostics are examined. Each bound records a
//!   `policy` error diagnostic (`png.chunk.input-limit`,
//!   `png.chunk.count-limit` or `png.lens.diagnostic-limit`; the pixel bound
//!   is `png.IHDR.pixel-limit` on the IHDR chunk) and stops that phase.
//!   The lens never allocates from a declared length and never panics.
//! * A non-PNG signature is a finding in the returned report, not a decode
//!   error: `all.signature.unknown` for an unrecognized or short input and
//!   `png.signature.unsupported` for an MNG/JNG datastream. Every byte
//!   input therefore yields a diagnostics-v1 report; the only error this
//!   lens returns is [`Error::UnknownProfile`].
//! * MNG and JNG datastreams are detected and reported as unsupported;
//!   this profile validates PNG datastreams only.
//!
//! ```ignore
//! let report = claricle::conform(png_bytes, claricle::Format::Png, Some("png"))?;
//! assert_eq!(report.profile.id, "png-1.2");
//! for diagnostic in report.diagnostics() {
//!     println!("{} {}: {}", diagnostic.severity, diagnostic.requirement_id, diagnostic.message);
//! }
//! ```

use std::fmt;

use eikogram::diagnostics::{
    BinaryLocation, Citation, Diagnostic, Location, Producer, Profile, Report, Severity,
};

/// The producer name reported by this lens: the hub crate itself, because
/// the PNG lens is implemented here rather than folded into a format crate.
pub const PRODUCER_NAME: &str = "claricle";

/// The profile argument name and default profile (`png`).
pub const PROFILE_NAME: &str = "png";

/// The alternate profile argument names [`validate`] accepts.
pub const PROFILE_ALIASES: [&str; 2] = ["png-1.2", "png1"];

/// The profile identifier written in the report: PNG 1.2 (ISO/IEC 15948).
pub const PROFILE_ID: &str = "png-1.2";

/// The W3C publication of PNG 1.2 (ISO/IEC 15948:2004).
pub const ISO_15948_URI: &str = "https://www.w3.org/TR/2003/REC-PNG-20031110/";

/// The human label of [`ISO_15948_URI`].
pub const ISO_15948_LABEL: &str = "ISO/IEC 15948:2004 Portable Network Graphics (PNG): Functional specification (technically identical to W3C REC-PNG-20031110)";

/// The APNG extension specification cited by the APNG chunk diagnostics.
pub const APNG_URI: &str = "https://wiki.mozilla.org/APNG_Specification";

/// The human label of [`APNG_URI`].
pub const APNG_LABEL: &str = "APNG Specification 1.0";

/// The PNG datastream signature.
pub const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];

/// The MNG datastream signature (detected and reported as unsupported).
const MNG_SIGNATURE: [u8; 8] = [0x8a, b'M', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];

/// The JNG datastream signature (detected and reported as unsupported).
const JNG_SIGNATURE: [u8; 8] = [0x8b, b'J', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];

/// The largest input the lens walks (256 MiB). A larger input records
/// `png.chunk.input-limit` and is not walked.
pub const MAX_INPUT_BYTES: usize = 256 * 1024 * 1024;

/// The largest number of chunks the lens walks. A datastream with more
/// records `png.chunk.count-limit` and stops.
pub const MAX_CHUNKS: usize = 1_000_000;

/// The largest chunk declared length the PNG specification defines (2^31-1).
pub const MAX_CHUNK_LENGTH: u32 = 0x7fff_ffff;

/// The largest image dimension the PNG specification defines (2^31-1).
pub const MAX_DIMENSION: u32 = 0x7fff_ffff;

/// The largest declared pixel count the lens accepts (64 Mi pixels). A
/// larger image records `png.IHDR.pixel-limit`.
pub const MAX_PIXELS: u64 = 64 * 1024 * 1024;

/// The largest number of diagnostics the lens records; one further
/// `png.lens.diagnostic-limit` policy diagnostic announces the truncation.
pub const MAX_DIAGNOSTICS: usize = 10_000;

/// Why the lens could not produce a report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The named profile is not defined by this lens.
    UnknownProfile { name: String },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::UnknownProfile { name } => write!(
                f,
                "unknown profile `{name}` for png: known profiles: {}",
                known_profiles().join(", ")
            ),
        }
    }
}

impl std::error::Error for Error {}

/// The profile argument names [`validate`] accepts, in table order: `png`
/// (the default), `png-1.2` and `png1`.
#[must_use]
pub fn known_profiles() -> Vec<&'static str> {
    let mut profiles = vec![PROFILE_NAME];
    profiles.extend_from_slice(&PROFILE_ALIASES);
    profiles
}

/// The profile's specification citations: PNG 1.2 (ISO/IEC 15948:2004) and
/// the APNG 1.0 extension.
#[must_use]
pub fn profile_citations() -> Vec<Citation> {
    vec![
        Citation::new(ISO_15948_URI).with_label(ISO_15948_LABEL),
        Citation::new(APNG_URI).with_label(APNG_LABEL),
    ]
}

fn resolve_profile(profile: Option<&str>) -> Result<(), Error> {
    match profile {
        None => Ok(()),
        Some(PROFILE_NAME) => Ok(()),
        Some(name) if PROFILE_ALIASES.contains(&name) => Ok(()),
        Some(name) => Err(Error::UnknownProfile {
            name: name.to_string(),
        }),
    }
}

/// Validates PNG datastream `bytes` against `profile`.
///
/// `profile` is `None` (the default profile), `png`, `png-1.2` or `png1`.
/// Every byte input yields a diagnostics-v1 report: a non-PNG signature is
/// the `all.signature.unknown` error diagnostic (an MNG or JNG datastream
/// signature is `png.signature.unsupported`), never a decode error.
///
/// # Errors
///
/// Returns [`Error::UnknownProfile`] for a profile this lens does not
/// define.
pub fn validate(bytes: &[u8], profile: Option<&str>) -> Result<Report, Error> {
    resolve_profile(profile)?;
    Ok(evaluate(bytes, &Limits::DEFAULT))
}

/// Every stable requirement id this lens can emit, in requirement-catalog
/// order.
#[must_use]
pub fn known_requirement_ids() -> Vec<&'static str> {
    Rule::ALL.iter().map(|rule| rule.spec().id).collect()
}

// ---------------------------------------------------------------------------
// The requirement catalog: id, kind, severity, specification, section, title.
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spec {
    Iso15948,
    Apng,
}

impl Spec {
    fn uri(self) -> &'static str {
        match self {
            Spec::Iso15948 => ISO_15948_URI,
            Spec::Apng => APNG_URI,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Spec::Iso15948 => ISO_15948_LABEL,
            Spec::Apng => APNG_LABEL,
        }
    }
}

#[derive(Clone, Copy)]
struct RuleSpec {
    id: &'static str,
    kind: &'static str,
    severity: Severity,
    spec: Spec,
    section: &'static str,
    title: &'static str,
}

impl RuleSpec {
    fn citation(self) -> Citation {
        Citation::new(self.spec.uri()).with_label(format!(
            "{}, section {}: {}",
            self.spec.name(),
            self.section,
            self.title
        ))
    }
}

macro_rules! png_rules {
    ($(
        $variant:ident: $id:literal, $kind:literal, $severity:ident, $spec:ident, $section:literal, $title:literal;
    )*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        enum Rule {
            $($variant),*
        }

        impl Rule {
            const ALL: &'static [Rule] = &[$(Rule::$variant),*];

            fn spec(self) -> RuleSpec {
                match self {
                    $(Rule::$variant => RuleSpec {
                        id: $id,
                        kind: $kind,
                        severity: Severity::$severity,
                        spec: Spec::$spec,
                        section: $section,
                        title: $title,
                    }),*
                }
            }
        }
    };
}

png_rules! {
    SignatureUnknown: "all.signature.unknown", "presence", Error, Iso15948, "5.2", "PNG signature";
    SignatureUnsupported: "png.signature.unsupported", "presence", Error, Iso15948, "5.2", "PNG signature";
    ChunkTruncated: "all.chunk.truncated", "length", Error, Iso15948, "5.3", "Chunk layout";
    ChunkLengthExceedsData: "all.chunk.length-exceeds-data", "length", Error, Iso15948, "5.3", "Chunk layout";
    ChunkLengthExceedsLimit: "all.chunk.length-exceeds-limit", "length", Error, Iso15948, "5.3", "Chunk layout";
    ChunkTypeCharacters: "png.chunk.type-characters", "value", Error, Iso15948, "5.3", "Chunk layout";
    ChunkReservedBit: "png.chunk.reserved-bit", "value", Error, Iso15948, "5.4", "Chunk naming conventions";
    ChunkCrc: "png.chunk.crc", "integrity", Error, Iso15948, "5.5", "Cyclic Redundancy Code algorithm";
    ChunkUnknownCritical: "png.chunk.unknown-critical", "presence", Error, Iso15948, "13.2", "Error handling";
    ChunkInputLimit: "png.chunk.input-limit", "policy", Error, Iso15948, "13.4", "Security considerations";
    ChunkCountLimit: "png.chunk.count-limit", "policy", Error, Iso15948, "13.4", "Security considerations";
    LensDiagnosticLimit: "png.lens.diagnostic-limit", "policy", Error, Iso15948, "13.4", "Security considerations";
    IhdrCrc: "png.IHDR.crc", "integrity", Error, Iso15948, "5.5", "Cyclic Redundancy Code algorithm";
    IhdrLength: "png.IHDR.length", "length", Error, Iso15948, "11.2.2", "IHDR Image header";
    IhdrFirstChunk: "png.IHDR.first-chunk", "ordering", Error, Iso15948, "5.6", "Chunk ordering";
    IhdrSingleInstance: "png.IHDR.single-instance", "multiplicity", Error, Iso15948, "5.6", "Chunk ordering";
    IhdrMissing: "png.IHDR.missing", "presence", Error, Iso15948, "11.2.1", "General";
    IhdrWidthZero: "png.IHDR.width-zero", "value", Error, Iso15948, "11.2.2", "IHDR Image header";
    IhdrHeightZero: "png.IHDR.height-zero", "value", Error, Iso15948, "11.2.2", "IHDR Image header";
    IhdrWidthRecommendedMax: "png.IHDR.width-recommended-max", "value", Warning, Iso15948, "11.2.2", "IHDR Image header";
    IhdrHeightRecommendedMax: "png.IHDR.height-recommended-max", "value", Warning, Iso15948, "11.2.2", "IHDR Image header";
    IhdrPixelLimit: "png.IHDR.pixel-limit", "policy", Error, Iso15948, "13.4", "Security considerations";
    IhdrColorType: "png.IHDR.color-type", "value", Error, Iso15948, "11.2.2", "IHDR Image header";
    IhdrBitDepth: "png.IHDR.bit-depth", "value", Error, Iso15948, "11.2.2", "IHDR Image header";
    IhdrCompressionMethod: "png.IHDR.compression-method", "value", Error, Iso15948, "11.2.2", "IHDR Image header";
    IhdrFilterMethod: "png.IHDR.filter-method", "value", Error, Iso15948, "11.2.2", "IHDR Image header";
    IhdrInterlaceMethod: "png.IHDR.interlace-method", "value", Error, Iso15948, "11.2.2", "IHDR Image header";
    PlteCrc: "png.PLTE.crc", "integrity", Error, Iso15948, "5.5", "Cyclic Redundancy Code algorithm";
    PlteLengthMultipleOf3: "png.PLTE.length-multiple-of-3", "length", Error, Iso15948, "11.2.3", "PLTE Palette";
    PlteEntriesNone: "png.PLTE.entries-none", "value", Error, Iso15948, "11.2.3", "PLTE Palette";
    PlteEntriesMax: "png.PLTE.entries-max", "value", Error, Iso15948, "11.2.3", "PLTE Palette";
    PlteEntriesVsBitDepth: "png.PLTE.entries-vs-bit-depth", "consistency", Error, Iso15948, "11.2.3", "PLTE Palette";
    PlteColorTypeGrayscale: "png.PLTE.color-type-grayscale", "consistency", Error, Iso15948, "11.2.3", "PLTE Palette";
    PlteColorTypeUnknown: "png.PLTE.color-type-unknown", "consistency", Warning, Iso15948, "11.2.3", "PLTE Palette";
    PlteMissing: "png.PLTE.missing", "presence", Error, Iso15948, "11.2.3", "PLTE Palette";
    PlteAfterIdat: "png.PLTE.after-idat", "ordering", Error, Iso15948, "5.6", "Chunk ordering";
    PlteSingleInstance: "png.PLTE.single-instance", "multiplicity", Error, Iso15948, "5.6", "Chunk ordering";
    IdatCrc: "png.IDAT.crc", "integrity", Error, Iso15948, "5.5", "Cyclic Redundancy Code algorithm";
    IdatEmpty: "png.IDAT.empty", "length", Error, Iso15948, "11.2.4", "IDAT Image data";
    IdatAfterIhdr: "png.IDAT.after-ihdr", "ordering", Error, Iso15948, "5.6", "Chunk ordering";
    IdatAfterPlte: "png.IDAT.after-plte", "ordering", Error, Iso15948, "5.6", "Chunk ordering";
    IdatContiguous: "png.IDAT.contiguous", "ordering", Error, Iso15948, "5.6", "Chunk ordering";
    IdatMissing: "png.IDAT.missing", "presence", Error, Iso15948, "11.2.1", "General";
    IendCrc: "png.IEND.crc", "integrity", Error, Iso15948, "5.5", "Cyclic Redundancy Code algorithm";
    IendLength: "png.IEND.length", "length", Error, Iso15948, "11.2.5", "IEND Image trailer";
    IendAfterIhdr: "png.IEND.after-ihdr", "ordering", Error, Iso15948, "5.6", "Chunk ordering";
    IendAfterIdat: "png.IEND.after-idat", "ordering", Error, Iso15948, "5.6", "Chunk ordering";
    IendLastChunk: "png.IEND.last-chunk", "ordering", Error, Iso15948, "5.6", "Chunk ordering";
    IendMissing: "png.IEND.missing", "presence", Error, Iso15948, "11.2.1", "General";
    TrnsCrc: "png.tRNS.crc", "integrity", Error, Iso15948, "5.5", "Cyclic Redundancy Code algorithm";
    TrnsBeforeIdat: "png.tRNS.before-idat", "ordering", Error, Iso15948, "5.6", "Chunk ordering";
    TrnsAfterPlte: "png.tRNS.after-plte", "ordering", Error, Iso15948, "5.6", "Chunk ordering";
    TrnsSingleInstance: "png.tRNS.single-instance", "multiplicity", Error, Iso15948, "5.6", "Chunk ordering";
    TrnsColorTypeAlpha: "png.tRNS.color-type-alpha", "consistency", Error, Iso15948, "11.3.2.1", "tRNS Transparency";
    TrnsColorTypeUnknown: "png.tRNS.color-type-unknown", "consistency", Warning, Iso15948, "11.3.2.1", "tRNS Transparency";
    TrnsLength: "png.tRNS.length", "length", Error, Iso15948, "11.3.2.1", "tRNS Transparency";
    TrnsIndexedNeedsPlte: "png.tRNS.indexed-needs-plte", "consistency", Error, Iso15948, "11.3.2.1", "tRNS Transparency";
    TrnsEntriesExceedPalette: "png.tRNS.entries-exceed-palette", "consistency", Error, Iso15948, "11.3.2.1", "tRNS Transparency";
    TrnsIndexedLength: "png.tRNS.indexed-length", "length", Error, Iso15948, "11.3.2.1", "tRNS Transparency";
    ActlCrc: "apng.acTL.crc", "integrity", Error, Iso15948, "5.5", "Cyclic Redundancy Code algorithm";
    ActlLength: "apng.acTL.length", "length", Error, Apng, "2.2", "acTL: The Animation Control Chunk";
    ActlBeforeIdat: "apng.acTL.before-idat", "ordering", Error, Apng, "2.2", "acTL: The Animation Control Chunk";
    ActlBeforeFctl: "apng.acTL.before-fctl", "ordering", Error, Apng, "2.2", "acTL: The Animation Control Chunk";
    ActlNumFramesZero: "apng.acTL.num-frames-zero", "value", Error, Apng, "2.2", "acTL: The Animation Control Chunk";
    ActlSingleInstance: "apng.acTL.single-instance", "multiplicity", Error, Apng, "2.2", "acTL: The Animation Control Chunk";
    FctlCrc: "apng.fcTL.crc", "integrity", Error, Iso15948, "5.5", "Cyclic Redundancy Code algorithm";
    FctlLength: "apng.fcTL.length", "length", Error, Apng, "2.3", "fcTL: The Frame Control Chunk";
    FctlRequiresActl: "apng.fcTL.requires-actl", "presence", Error, Apng, "2.3", "fcTL: The Frame Control Chunk";
    FctlDimensionsZero: "apng.fcTL.dimensions-zero", "value", Error, Apng, "2.3", "fcTL: The Frame Control Chunk";
    FctlDisposeOp: "apng.fcTL.dispose-op", "value", Error, Apng, "2.3", "fcTL: The Frame Control Chunk";
    FctlBlendOp: "apng.fcTL.blend-op", "value", Error, Apng, "2.3", "fcTL: The Frame Control Chunk";
    FctlSequenceNumber: "apng.fcTL.sequence-number", "ordering", Error, Apng, "2.3", "fcTL: The Frame Control Chunk";
    FctlExceedsIhdr: "apng.fcTL.exceeds-ihdr", "consistency", Error, Apng, "2.3", "fcTL: The Frame Control Chunk";
    FctlExtendsIhdrWidth: "apng.fcTL.extends-ihdr-width", "consistency", Error, Apng, "2.3", "fcTL: The Frame Control Chunk";
    FctlExtendsIhdrHeight: "apng.fcTL.extends-ihdr-height", "consistency", Error, Apng, "2.3", "fcTL: The Frame Control Chunk";
    FdatCrc: "apng.fdAT.crc", "integrity", Error, Iso15948, "5.5", "Cyclic Redundancy Code algorithm";
    FdatMinLength: "apng.fdAT.min-length", "length", Error, Apng, "2.4", "fdAT: The Frame Data Chunk";
    FdatRequiresActl: "apng.fdAT.requires-actl", "presence", Error, Apng, "2.4", "fdAT: The Frame Data Chunk";
    FdatAfterFctl: "apng.fdAT.after-fctl", "ordering", Error, Apng, "2.4", "fdAT: The Frame Data Chunk";
    FdatSequenceNumber: "apng.fdAT.sequence-number", "ordering", Error, Apng, "2.4", "fdAT: The Frame Data Chunk";
}

// ---------------------------------------------------------------------------
// Limits and findings.
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct Limits {
    max_input_bytes: usize,
    max_chunks: usize,
    max_pixels: u64,
    max_diagnostics: usize,
}

impl Limits {
    const DEFAULT: Self = Self {
        max_input_bytes: MAX_INPUT_BYTES,
        max_chunks: MAX_CHUNKS,
        max_pixels: MAX_PIXELS,
        max_diagnostics: MAX_DIAGNOSTICS,
    };
}

struct Findings {
    diagnostics: Vec<Diagnostic>,
    limit: usize,
    overflowed: bool,
}

impl Findings {
    fn new(limit: usize) -> Self {
        Self {
            diagnostics: Vec::new(),
            limit,
            overflowed: false,
        }
    }

    /// Records `diagnostic` while the diagnostic limit has room; once the
    /// limit is reached the diagnostic is dropped and `overflowed` is set.
    fn push(&mut self, diagnostic: Diagnostic) {
        if self.diagnostics.len() < self.limit {
            self.diagnostics.push(diagnostic);
        } else {
            self.overflowed = true;
        }
    }

    /// Records a policy diagnostic that is never dropped by the diagnostic
    /// limit (the limit notices and the input-size report).
    fn push_notice(&mut self, diagnostic: Diagnostic) {
        self.diagnostics.push(diagnostic);
    }

    fn into_diagnostics(self) -> Vec<Diagnostic> {
        self.diagnostics
    }
}

// ---------------------------------------------------------------------------
// Chunk views and diagnostic builders.
// ---------------------------------------------------------------------------

/// One framed PNG chunk.
struct ChunkView<'a> {
    index: u64,
    /// Byte offset of the chunk's length field.
    offset: usize,
    kind: [u8; 4],
    data: &'a [u8],
    /// Total frame length (12 + data length).
    total: usize,
}

fn build_report(diagnostics: Vec<Diagnostic>) -> Report {
    Report::new(
        Producer::new(PRODUCER_NAME, env!("CARGO_PKG_VERSION")),
        Profile::new(PROFILE_ID, profile_citations()),
        diagnostics,
    )
}

fn hex_bytes(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn chunk_type_name(kind: &[u8; 4]) -> String {
    if kind.iter().all(|byte| byte.is_ascii_graphic()) {
        String::from_utf8_lossy(kind).into_owned()
    } else {
        hex_bytes(kind)
    }
}

fn signature_diagnostic(rule: Rule, message: impl Into<String>, bytes: &[u8]) -> Diagnostic {
    let spec = rule.spec();
    let actual = hex_bytes(&bytes[..bytes.len().min(PNG_SIGNATURE.len())]);
    Diagnostic::new(spec.severity, spec.kind, spec.id, message)
        .with_citations(&[spec.citation()])
        .with_context("field", "signature")
        .with_context("offset", 0u64)
        .with_context("actual", actual)
        .with_location(Location::Binary(
            BinaryLocation::new()
                .byte_offset(0)
                .byte_length(bytes.len().min(PNG_SIGNATURE.len()) as u64),
        ))
}

fn chunk_field_diagnostic(
    rule: Rule,
    message: impl Into<String>,
    offset: usize,
    index: u64,
    kind: &[u8; 4],
    byte_length: u64,
) -> Diagnostic {
    let spec = rule.spec();
    let type_name = chunk_type_name(kind);
    Diagnostic::new(spec.severity, spec.kind, spec.id, message)
        .with_citations(&[spec.citation()])
        .with_context("chunk_type", type_name.clone())
        .with_context("offset", offset as u64)
        .with_context("chunk_index", index)
        .with_location(Location::Binary(
            BinaryLocation::new()
                .byte_offset(offset as u64)
                .byte_length(byte_length)
                .record_index(index)
                .record_type(type_name),
        ))
}

fn chunk_diagnostic(rule: Rule, message: impl Into<String>, chunk: &ChunkView<'_>) -> Diagnostic {
    chunk_field_diagnostic(
        rule,
        message,
        chunk.offset,
        chunk.index,
        &chunk.kind,
        chunk.total as u64,
    )
}

fn header_diagnostic(
    rule: Rule,
    message: impl Into<String>,
    offset: usize,
    index: u64,
    remaining: usize,
) -> Diagnostic {
    let spec = rule.spec();
    Diagnostic::new(spec.severity, spec.kind, spec.id, message)
        .with_citations(&[spec.citation()])
        .with_context("field", "header")
        .with_context("offset", offset as u64)
        .with_context("chunk_index", index)
        .with_context("expected", "8 bytes")
        .with_context("actual", format!("{remaining} bytes"))
        .with_location(Location::Binary(
            BinaryLocation::new()
                .byte_offset(offset as u64)
                .byte_length(remaining as u64)
                .record_index(index),
        ))
}

fn missing_diagnostic(rule: Rule, message: impl Into<String>, chunk_type: &str) -> Diagnostic {
    let spec = rule.spec();
    Diagnostic::new(spec.severity, spec.kind, spec.id, message)
        .with_citations(&[spec.citation()])
        .with_context("chunk_type", chunk_type)
}

fn policy_diagnostic(rule: Rule, message: impl Into<String>) -> Diagnostic {
    let spec = rule.spec();
    Diagnostic::new(spec.severity, spec.kind, spec.id, message).with_citations(&[spec.citation()])
}

fn crc_rule(kind: &[u8; 4]) -> Rule {
    match kind {
        b"IHDR" => Rule::IhdrCrc,
        b"PLTE" => Rule::PlteCrc,
        b"IDAT" => Rule::IdatCrc,
        b"IEND" => Rule::IendCrc,
        b"tRNS" => Rule::TrnsCrc,
        b"acTL" => Rule::ActlCrc,
        b"fcTL" => Rule::FctlCrc,
        b"fdAT" => Rule::FdatCrc,
        _ => Rule::ChunkCrc,
    }
}

// ---------------------------------------------------------------------------
// CRC-32 (the zlib polynomial 0xedb88320, as PNG chunks use).
// ---------------------------------------------------------------------------

const fn build_crc_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut n = 0usize;
    while n < 256 {
        let mut c = n as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 {
                0xedb8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
            k += 1;
        }
        table[n] = c;
        n += 1;
    }
    table
}

static CRC_TABLE: [u32; 256] = build_crc_table();

/// CRC-32 over a chunk type and its data.
fn crc32(kind: &[u8; 4], data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &byte in kind.iter().chain(data.iter()) {
        crc = CRC_TABLE[((crc ^ u32::from(byte)) & 0xff) as usize] ^ (crc >> 8);
    }
    crc ^ 0xffff_ffff
}

// ---------------------------------------------------------------------------
// The walk.
// ---------------------------------------------------------------------------

/// The parsed IHDR fields the cross-chunk rules read (the header's other
/// fields are validated on the spot when it is parsed).
#[derive(Clone, Copy)]
struct Ihdr {
    width: u32,
    height: u32,
    bit_depth: u8,
    color_type: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stop {
    /// The chunk walk reached the end of the input with no framing error.
    Eof,
    /// An IEND chunk ended the datastream (trailing bytes already reported).
    Ended,
    /// The chunk framing broke (truncation, overrun or an oversized length).
    Truncated,
    /// The chunk-count bound stopped the walk before the input was exhausted.
    ChunkLimit,
    /// The diagnostic limit stopped the walk before the input was exhausted.
    DiagnosticLimit,
}

fn be_u32(data: &[u8], offset: usize) -> u32 {
    u32::from_be_bytes([
        data[offset],
        data[offset + 1],
        data[offset + 2],
        data[offset + 3],
    ])
}

fn evaluate(bytes: &[u8], limits: &Limits) -> Report {
    let mut findings = Findings::new(limits.max_diagnostics);
    if !bytes.starts_with(&PNG_SIGNATURE) {
        if bytes.starts_with(&MNG_SIGNATURE) {
            findings.push_notice(signature_diagnostic(
                Rule::SignatureUnsupported,
                "MNG datastream signature; the PNG profile validates PNG datastreams only",
                bytes,
            ));
        } else if bytes.starts_with(&JNG_SIGNATURE) {
            findings.push_notice(signature_diagnostic(
                Rule::SignatureUnsupported,
                "JNG datastream signature; the PNG profile validates PNG datastreams only",
                bytes,
            ));
        } else {
            let message = if bytes.len() < PNG_SIGNATURE.len() {
                format!(
                    "file is {} bytes, shorter than the 8-byte PNG signature",
                    bytes.len()
                )
            } else {
                format!(
                    "Unrecognized file signature (not PNG, MNG or JNG): {}",
                    hex_bytes(&bytes[..PNG_SIGNATURE.len()])
                )
            };
            findings.push_notice(signature_diagnostic(Rule::SignatureUnknown, message, bytes));
        }
        return build_report(findings.into_diagnostics());
    }
    if bytes.len() > limits.max_input_bytes {
        let diagnostic = policy_diagnostic(
            Rule::ChunkInputLimit,
            format!(
                "input is {} bytes, above the lens limit of {} bytes",
                bytes.len(),
                limits.max_input_bytes
            ),
        )
        .with_context("actual", bytes.len() as u64)
        .with_context("limit", limits.max_input_bytes as u64);
        findings.push_notice(diagnostic);
        return build_report(findings.into_diagnostics());
    }
    let mut walker = Walker::new(bytes, *limits, findings);
    walker.run();
    walker.finish()
}

struct Walker<'a> {
    bytes: &'a [u8],
    limits: Limits,
    findings: Findings,
    offset: usize,
    index: u64,
    stop: Stop,
    saw_ihdr: bool,
    ihdr: Option<Ihdr>,
    saw_plte: bool,
    plte_entries: Option<usize>,
    saw_trns: bool,
    trns_before_plte: bool,
    idat_count: usize,
    idat_closed: bool,
    idat_continuity_reported: bool,
    idat_after_plte_reported: bool,
    saw_iend: bool,
    saw_actl: bool,
    expected_sequence: Option<u32>,
    fctl_count: usize,
}

impl<'a> Walker<'a> {
    fn new(bytes: &'a [u8], limits: Limits, findings: Findings) -> Self {
        Self {
            bytes,
            limits,
            findings,
            offset: PNG_SIGNATURE.len(),
            index: 0,
            stop: Stop::Eof,
            saw_ihdr: false,
            ihdr: None,
            saw_plte: false,
            plte_entries: None,
            saw_trns: false,
            trns_before_plte: false,
            idat_count: 0,
            idat_closed: false,
            idat_continuity_reported: false,
            idat_after_plte_reported: false,
            saw_iend: false,
            saw_actl: false,
            expected_sequence: None,
            fctl_count: 0,
        }
    }

    fn run(&mut self) {
        let bytes = self.bytes;
        loop {
            if self.offset >= bytes.len() {
                self.stop = Stop::Eof;
                return;
            }
            if self.index >= self.limits.max_chunks as u64 {
                let diagnostic = policy_diagnostic(
                    Rule::ChunkCountLimit,
                    format!(
                        "datastream carries more than {} chunks (lens limit); remaining bytes were not examined",
                        self.limits.max_chunks
                    ),
                )
                .with_context("limit", self.limits.max_chunks as u64)
                .with_context("offset", self.offset as u64)
                .with_location(Location::Binary(
                    BinaryLocation::new().byte_offset(self.offset as u64),
                ));
                self.findings.push_notice(diagnostic);
                self.stop = Stop::ChunkLimit;
                return;
            }
            let start = self.offset;
            let remaining = &bytes[start..];
            if remaining.len() < 8 {
                let message = format!(
                    "Truncated chunk header: {} byte(s) remain, need 8",
                    remaining.len()
                );
                self.findings.push(header_diagnostic(
                    Rule::ChunkTruncated,
                    message,
                    start,
                    self.index,
                    remaining.len(),
                ));
                self.stop = Stop::Truncated;
                return;
            }
            let declared = be_u32(remaining, 0);
            let kind = [remaining[4], remaining[5], remaining[6], remaining[7]];
            if declared > MAX_CHUNK_LENGTH {
                let message =
                    format!("Chunk length {declared} exceeds the maximum {MAX_CHUNK_LENGTH}");
                let diagnostic = chunk_field_diagnostic(
                    Rule::ChunkLengthExceedsLimit,
                    message,
                    start,
                    self.index,
                    &kind,
                    8,
                )
                .with_context("field", "length")
                .with_context("declared_length", u64::from(declared))
                .with_context("expected", format!("0-{MAX_CHUNK_LENGTH}"))
                .with_context("actual", u64::from(declared));
                self.findings.push(diagnostic);
                self.stop = Stop::Truncated;
                return;
            }
            let length = declared as usize;
            let total = 12 + length;
            if total > remaining.len() {
                let available = remaining.len().saturating_sub(12);
                let message =
                    format!("Chunk length {declared} exceeds the {available} data bytes remaining");
                let diagnostic = chunk_field_diagnostic(
                    Rule::ChunkLengthExceedsData,
                    message,
                    start,
                    self.index,
                    &kind,
                    remaining.len() as u64,
                )
                .with_context("field", "length")
                .with_context("declared_length", u64::from(declared))
                .with_context("expected", format!("0-{available}"))
                .with_context("actual", u64::from(declared));
                self.findings.push(diagnostic);
                self.stop = Stop::Truncated;
                return;
            }
            let data = &remaining[8..8 + length];
            let crc_offset = 8 + length;
            let stored_crc = u32::from_be_bytes([
                remaining[crc_offset],
                remaining[crc_offset + 1],
                remaining[crc_offset + 2],
                remaining[crc_offset + 3],
            ]);
            let chunk = ChunkView {
                index: self.index,
                offset: start,
                kind,
                data,
                total,
            };

            let type_valid = kind.iter().all(|byte| byte.is_ascii_alphabetic());
            if !type_valid {
                let message = format!(
                    "chunk type {} is not four ASCII letters",
                    chunk_type_name(&kind)
                );
                self.findings
                    .push(chunk_diagnostic(Rule::ChunkTypeCharacters, message, &chunk));
            } else if kind[2].is_ascii_lowercase() {
                let message = format!(
                    "chunk type {}: reserved bit must be 0 (third letter uppercase)",
                    chunk_type_name(&kind)
                );
                self.findings
                    .push(chunk_diagnostic(Rule::ChunkReservedBit, message, &chunk));
            }

            let computed = crc32(&kind, data);
            if computed != stored_crc {
                let message = format!(
                    "CRC error in {} chunk (stored {stored_crc:08x}, computed {computed:08x})",
                    chunk_type_name(&kind)
                );
                let diagnostic = chunk_diagnostic(crc_rule(&kind), message, &chunk)
                    .with_context("field", "crc")
                    .with_context("expected", format!("{computed:08x}"))
                    .with_context("actual", format!("{stored_crc:08x}"));
                self.findings.push(diagnostic);
            }

            if &kind != b"IDAT" && self.idat_count > 0 {
                self.idat_closed = true;
            }

            let mut ended = false;
            match &kind {
                b"IHDR" => self.on_ihdr(&chunk),
                b"PLTE" => self.on_plte(&chunk),
                b"IDAT" => self.on_idat(&chunk),
                b"IEND" => ended = self.on_iend(&chunk),
                b"tRNS" => self.on_trns(&chunk),
                b"acTL" => self.on_actl(&chunk),
                b"fcTL" => self.on_fctl(&chunk),
                b"fdAT" => self.on_fdat(&chunk),
                _ => {
                    if type_valid && kind[0].is_ascii_uppercase() {
                        let message =
                            format!("Unknown critical chunk type: {}", chunk_type_name(&kind));
                        self.findings.push(chunk_diagnostic(
                            Rule::ChunkUnknownCritical,
                            message,
                            &chunk,
                        ));
                    }
                }
            }

            if ended {
                self.stop = Stop::Ended;
                return;
            }
            self.offset = start + total;
            self.index += 1;
            if self.findings.overflowed {
                self.stop = Stop::DiagnosticLimit;
                return;
            }
        }
    }

    fn finish(mut self) -> Report {
        // Missing-chunk findings belong to a datastream that reached its end
        // (or its IEND); a framing break reports that break instead of
        // guessing which chunks the unreadable tail would have carried.
        if matches!(self.stop, Stop::Eof | Stop::Ended) {
            self.missing_checks();
        }
        if self.findings.overflowed {
            let recorded = self.findings.diagnostics.len() as u64;
            let diagnostic = policy_diagnostic(
                Rule::LensDiagnosticLimit,
                format!(
                    "diagnostic limit of {} reached; further diagnostics were not recorded",
                    self.limits.max_diagnostics
                ),
            )
            .with_context("limit", self.limits.max_diagnostics as u64)
            .with_context("recorded", recorded);
            self.findings.push_notice(diagnostic);
        }
        build_report(self.findings.into_diagnostics())
    }

    fn on_ihdr(&mut self, chunk: &ChunkView<'_>) {
        if self.saw_ihdr {
            self.findings.push(chunk_diagnostic(
                Rule::IhdrSingleInstance,
                "duplicate IHDR chunk; a PNG datastream carries exactly one",
                chunk,
            ));
            return;
        }
        if chunk.index != 0 {
            let message = format!(
                "IHDR must be the first chunk (found at chunk index {})",
                chunk.index
            );
            self.findings
                .push(chunk_diagnostic(Rule::IhdrFirstChunk, message, chunk));
        }
        self.saw_ihdr = true;
        let Ok(data) = <&[u8; 13]>::try_from(chunk.data) else {
            let message = format!(
                "invalid IHDR chunk length ({}, should be 13)",
                chunk.data.len()
            );
            let diagnostic = chunk_diagnostic(Rule::IhdrLength, message, chunk)
                .with_context("field", "length")
                .with_context("expected", 13u64)
                .with_context("actual", chunk.data.len() as u64);
            self.findings.push(diagnostic);
            return;
        };
        let width = be_u32(data, 0);
        let height = be_u32(data, 4);
        let bit_depth = data[8];
        let color_type = data[9];
        let compression_method = data[10];
        let filter_method = data[11];
        let interlace_method = data[12];

        if width == 0 {
            self.findings.push(
                chunk_diagnostic(Rule::IhdrWidthZero, "invalid image width (0)", chunk)
                    .with_context("field", "width")
                    .with_context("actual", 0u64),
            );
        }
        if height == 0 {
            self.findings.push(
                chunk_diagnostic(Rule::IhdrHeightZero, "invalid image height (0)", chunk)
                    .with_context("field", "height")
                    .with_context("actual", 0u64),
            );
        }
        if width > MAX_DIMENSION {
            self.findings.push(
                chunk_diagnostic(
                    Rule::IhdrWidthRecommendedMax,
                    format!(
                        "image width ({width}) exceeds maximum recommended value {MAX_DIMENSION}"
                    ),
                    chunk,
                )
                .with_context("field", "width")
                .with_context("actual", u64::from(width)),
            );
        }
        if height > MAX_DIMENSION {
            self.findings.push(
                chunk_diagnostic(
                    Rule::IhdrHeightRecommendedMax,
                    format!(
                        "image height ({height}) exceeds maximum recommended value {MAX_DIMENSION}"
                    ),
                    chunk,
                )
                .with_context("field", "height")
                .with_context("actual", u64::from(height)),
            );
        }
        if width > 0 && height > 0 {
            let pixels = u64::from(width) * u64::from(height);
            if pixels > self.limits.max_pixels {
                self.findings.push(
                    chunk_diagnostic(
                        Rule::IhdrPixelLimit,
                        format!(
                            "image declares {pixels} pixels ({width}x{height}), above the lens limit of {} pixels",
                            self.limits.max_pixels
                        ),
                        chunk,
                    )
                    .with_context("width", u64::from(width))
                    .with_context("height", u64::from(height))
                    .with_context("actual", pixels)
                    .with_context("limit", self.limits.max_pixels),
                );
            }
        }

        let color_name = match color_type {
            0 => Some("grayscale"),
            2 => Some("truecolor"),
            3 => Some("indexed-color"),
            4 => Some("grayscale with alpha"),
            6 => Some("truecolor with alpha"),
            _ => None,
        };
        match color_name {
            None => {
                self.findings.push(
                    chunk_diagnostic(
                        Rule::IhdrColorType,
                        format!("invalid color type ({color_type}, must be one of 0, 2, 3, 4, 6)"),
                        chunk,
                    )
                    .with_context("field", "color_type")
                    .with_context("actual", u64::from(color_type)),
                );
            }
            Some(name) => {
                let valid_depths: &[u8] = match color_type {
                    0 => &[1, 2, 4, 8, 16],
                    2 | 4 | 6 => &[8, 16],
                    3 => &[1, 2, 4, 8],
                    _ => &[],
                };
                if !valid_depths.contains(&bit_depth) {
                    let expected = valid_depths
                        .iter()
                        .map(u8::to_string)
                        .collect::<Vec<_>>()
                        .join(", ");
                    self.findings.push(
                        chunk_diagnostic(
                            Rule::IhdrBitDepth,
                            format!(
                                "invalid bit depth ({bit_depth}) for {name} (must be one of {expected})"
                            ),
                            chunk,
                        )
                        .with_context("field", "bit_depth")
                        .with_context("expected", expected)
                        .with_context("actual", u64::from(bit_depth)),
                    );
                }
            }
        }
        if compression_method != 0 {
            self.findings.push(
                chunk_diagnostic(
                    Rule::IhdrCompressionMethod,
                    format!("invalid compression method ({compression_method}, must be 0)"),
                    chunk,
                )
                .with_context("field", "compression_method")
                .with_context("actual", u64::from(compression_method)),
            );
        }
        if filter_method != 0 {
            self.findings.push(
                chunk_diagnostic(
                    Rule::IhdrFilterMethod,
                    format!("invalid filter method ({filter_method}, must be 0)"),
                    chunk,
                )
                .with_context("field", "filter_method")
                .with_context("actual", u64::from(filter_method)),
            );
        }
        if interlace_method > 1 {
            self.findings.push(
                chunk_diagnostic(
                    Rule::IhdrInterlaceMethod,
                    format!("invalid interlace method ({interlace_method}, must be 0 or 1)"),
                    chunk,
                )
                .with_context("field", "interlace_method")
                .with_context("actual", u64::from(interlace_method)),
            );
        }
        self.ihdr = Some(Ihdr {
            width,
            height,
            bit_depth,
            color_type,
        });
    }

    fn on_plte(&mut self, chunk: &ChunkView<'_>) {
        let first_plte = !self.saw_plte;
        if !first_plte {
            self.findings.push(chunk_diagnostic(
                Rule::PlteSingleInstance,
                "duplicate PLTE chunk",
                chunk,
            ));
        }
        self.saw_plte = true;
        let color_type = self.ihdr.map(|ihdr| ihdr.color_type);
        let bit_depth = self.ihdr.map(|ihdr| ihdr.bit_depth);

        if self.idat_count > 0 {
            if color_type == Some(3) {
                if !self.idat_after_plte_reported {
                    self.idat_after_plte_reported = true;
                    self.findings.push(chunk_diagnostic(
                        Rule::IdatAfterPlte,
                        "IDAT chunk before PLTE for indexed-color image",
                        chunk,
                    ));
                }
            } else {
                self.findings.push(chunk_diagnostic(
                    Rule::PlteAfterIdat,
                    "PLTE chunk after IDAT (must be before)",
                    chunk,
                ));
            }
        }
        if first_plte && self.trns_before_plte && color_type == Some(3) {
            self.trns_before_plte = false;
            self.findings.push(chunk_diagnostic(
                Rule::TrnsAfterPlte,
                "tRNS chunk before PLTE for indexed-color image",
                chunk,
            ));
        }
        match color_type {
            Some(0) | Some(4) => {
                self.findings.push(chunk_diagnostic(
                    Rule::PlteColorTypeGrayscale,
                    "PLTE chunk not allowed for grayscale images",
                    chunk,
                ));
            }
            Some(2) | Some(3) | Some(6) => {}
            Some(_) => {
                self.findings.push(chunk_diagnostic(
                    Rule::PlteColorTypeUnknown,
                    "PLTE chunk present but color type unknown",
                    chunk,
                ));
            }
            None => {}
        }

        let length = chunk.data.len();
        if !length.is_multiple_of(3) {
            self.findings.push(
                chunk_diagnostic(
                    Rule::PlteLengthMultipleOf3,
                    format!("invalid PLTE length ({length}, must be divisible by 3)"),
                    chunk,
                )
                .with_context("field", "length")
                .with_context("actual", length as u64),
            );
            return;
        }
        let entries = length / 3;
        if entries == 0 {
            self.findings.push(chunk_diagnostic(
                Rule::PlteEntriesNone,
                "invalid PLTE chunk (no entries)",
                chunk,
            ));
        } else if entries > 256 {
            self.findings.push(
                chunk_diagnostic(
                    Rule::PlteEntriesMax,
                    format!("invalid PLTE chunk ({entries} entries, maximum is 256)"),
                    chunk,
                )
                .with_context("actual", entries as u64),
            );
        }
        if color_type == Some(3) && entries > 0 {
            if let Some(depth) = bit_depth {
                let max_entries = 1usize << depth.min(8);
                if entries > max_entries && entries <= 256 {
                    self.findings.push(
                        chunk_diagnostic(
                            Rule::PlteEntriesVsBitDepth,
                            format!(
                                "PLTE chunk has {entries} entries but bit depth {depth} allows maximum of {max_entries}"
                            ),
                            chunk,
                        )
                        .with_context("expected", max_entries as u64)
                        .with_context("actual", entries as u64),
                    );
                }
            }
        }
        if entries > 0 {
            self.plte_entries = Some(entries);
        }
    }

    fn on_idat(&mut self, chunk: &ChunkView<'_>) {
        if !self.saw_ihdr {
            self.findings.push(chunk_diagnostic(
                Rule::IdatAfterIhdr,
                "IDAT chunk before IHDR",
                chunk,
            ));
        }
        if self.idat_count == 0 {
            let indexed_without_plte =
                self.ihdr.is_some_and(|ihdr| ihdr.color_type == 3) && !self.saw_plte;
            if indexed_without_plte && !self.idat_after_plte_reported {
                self.idat_after_plte_reported = true;
                self.findings.push(chunk_diagnostic(
                    Rule::IdatAfterPlte,
                    "IDAT chunk before PLTE for indexed-color image",
                    chunk,
                ));
            }
        }
        if self.idat_closed && !self.idat_continuity_reported {
            self.idat_continuity_reported = true;
            self.findings.push(chunk_diagnostic(
                Rule::IdatContiguous,
                "IDAT chunks must be consecutive; a non-IDAT chunk intervenes",
                chunk,
            ));
        }
        if chunk.data.is_empty() {
            self.findings.push(chunk_diagnostic(
                Rule::IdatEmpty,
                "IDAT chunk is empty",
                chunk,
            ));
        }
        self.idat_count += 1;
    }

    /// Handles IEND and returns true: IEND always ends the chunk walk.
    fn on_iend(&mut self, chunk: &ChunkView<'_>) -> bool {
        if !self.saw_ihdr {
            self.findings.push(chunk_diagnostic(
                Rule::IendAfterIhdr,
                "IEND chunk before IHDR",
                chunk,
            ));
        }
        if self.idat_count == 0 {
            self.findings.push(chunk_diagnostic(
                Rule::IendAfterIdat,
                "IEND chunk before IDAT",
                chunk,
            ));
        }
        if !chunk.data.is_empty() {
            self.findings.push(
                chunk_diagnostic(
                    Rule::IendLength,
                    format!(
                        "invalid IEND chunk length ({}, should be 0)",
                        chunk.data.len()
                    ),
                    chunk,
                )
                .with_context("field", "length")
                .with_context("expected", 0u64)
                .with_context("actual", chunk.data.len() as u64),
            );
        }
        self.saw_iend = true;
        let bytes = self.bytes;
        let end = chunk.offset + chunk.total;
        if end < bytes.len() {
            let rest = &bytes[end..];
            let is_iend = rest.len() >= 12 && be_u32(rest, 0) == 0 && &rest[4..8] == b"IEND";
            let message = if is_iend {
                "IEND must be the last chunk: a second IEND chunk follows the datastream"
                    .to_string()
            } else {
                format!(
                    "IEND must be the last chunk: {} trailing byte(s) follow the datastream",
                    rest.len()
                )
            };
            self.findings.push(
                chunk_diagnostic(Rule::IendLastChunk, message, chunk)
                    .with_context("trailing_bytes", rest.len() as u64),
            );
        }
        true
    }

    fn on_trns(&mut self, chunk: &ChunkView<'_>) {
        if self.idat_count > 0 {
            self.findings.push(chunk_diagnostic(
                Rule::TrnsBeforeIdat,
                "tRNS chunk after IDAT (must be before)",
                chunk,
            ));
        }
        if self.saw_trns {
            self.findings.push(chunk_diagnostic(
                Rule::TrnsSingleInstance,
                "duplicate tRNS chunk",
                chunk,
            ));
            return;
        }
        self.saw_trns = true;
        let Some(ihdr) = self.ihdr else {
            return;
        };
        let length = chunk.data.len();
        match ihdr.color_type {
            0 => {
                if length != 2 {
                    self.findings.push(
                        chunk_diagnostic(
                            Rule::TrnsLength,
                            format!("invalid tRNS chunk length ({length}, should be 2)"),
                            chunk,
                        )
                        .with_context("expected", 2u64)
                        .with_context("actual", length as u64),
                    );
                }
            }
            2 => {
                if length != 6 {
                    self.findings.push(
                        chunk_diagnostic(
                            Rule::TrnsLength,
                            format!("invalid tRNS chunk length ({length}, should be 6)"),
                            chunk,
                        )
                        .with_context("expected", 6u64)
                        .with_context("actual", length as u64),
                    );
                }
            }
            3 => {
                if !self.saw_plte {
                    self.trns_before_plte = true;
                } else {
                    let palette_entries = match self.plte_entries {
                        Some(entries) => entries,
                        None => length,
                    };
                    if length > palette_entries {
                        self.findings.push(
                            chunk_diagnostic(
                                Rule::TrnsEntriesExceedPalette,
                                format!(
                                    "tRNS has more entries than palette ({length} > {palette_entries})"
                                ),
                                chunk,
                            )
                            .with_context("actual", length as u64)
                            .with_context("expected", format!("0-{palette_entries}")),
                        );
                    }
                }
                if !(1..=256).contains(&length) {
                    self.findings.push(
                        chunk_diagnostic(
                            Rule::TrnsIndexedLength,
                            format!(
                                "invalid tRNS length for indexed-color ({length}, must be 1-256)"
                            ),
                            chunk,
                        )
                        .with_context("actual", length as u64)
                        .with_context("expected", "1-256"),
                    );
                }
            }
            4 | 6 => {
                self.findings.push(chunk_diagnostic(
                    Rule::TrnsColorTypeAlpha,
                    "tRNS chunk not allowed for color type with alpha channel",
                    chunk,
                ));
            }
            _ => {
                self.findings.push(chunk_diagnostic(
                    Rule::TrnsColorTypeUnknown,
                    "tRNS chunk present but color type unknown",
                    chunk,
                ));
            }
        }
    }

    fn on_actl(&mut self, chunk: &ChunkView<'_>) {
        if self.idat_count > 0 {
            self.findings.push(chunk_diagnostic(
                Rule::ActlBeforeIdat,
                "acTL must appear before IDAT",
                chunk,
            ));
        }
        if self.fctl_count > 0 {
            self.findings.push(chunk_diagnostic(
                Rule::ActlBeforeFctl,
                "acTL must appear before first fcTL",
                chunk,
            ));
        }
        if self.saw_actl {
            self.findings.push(chunk_diagnostic(
                Rule::ActlSingleInstance,
                "duplicate acTL chunk",
                chunk,
            ));
            return;
        }
        self.saw_actl = true;
        let Ok(data) = <&[u8; 8]>::try_from(chunk.data) else {
            let message = format!(
                "invalid acTL chunk length ({}, should be 8)",
                chunk.data.len()
            );
            self.findings
                .push(chunk_diagnostic(Rule::ActlLength, message, chunk));
            return;
        };
        let num_frames = be_u32(data, 0);
        if num_frames == 0 {
            self.findings.push(chunk_diagnostic(
                Rule::ActlNumFramesZero,
                "acTL num_frames must be > 0",
                chunk,
            ));
        }
        self.expected_sequence = Some(0);
    }

    fn on_fctl(&mut self, chunk: &ChunkView<'_>) {
        if !self.saw_actl {
            self.findings.push(chunk_diagnostic(
                Rule::FctlRequiresActl,
                "fcTL requires acTL chunk",
                chunk,
            ));
        }
        let Ok(data) = <&[u8; 26]>::try_from(chunk.data) else {
            let message = format!(
                "invalid fcTL chunk length ({}, should be 26)",
                chunk.data.len()
            );
            self.findings
                .push(chunk_diagnostic(Rule::FctlLength, message, chunk));
            self.fctl_count += 1;
            return;
        };
        let sequence = be_u32(data, 0);
        let width = be_u32(data, 4);
        let height = be_u32(data, 8);
        let x_offset = be_u32(data, 12);
        let y_offset = be_u32(data, 16);
        let dispose_op = data[24];
        let blend_op = data[25];
        if width == 0 || height == 0 {
            self.findings.push(chunk_diagnostic(
                Rule::FctlDimensionsZero,
                "fcTL width and height must be > 0",
                chunk,
            ));
        }
        if dispose_op > 2 {
            self.findings.push(chunk_diagnostic(
                Rule::FctlDisposeOp,
                format!("invalid dispose_op ({dispose_op}, must be one of 0, 1, 2)"),
                chunk,
            ));
        }
        if blend_op > 1 {
            self.findings.push(chunk_diagnostic(
                Rule::FctlBlendOp,
                format!("invalid blend_op ({blend_op}, must be one of 0, 1)"),
                chunk,
            ));
        }
        if let Some(ihdr) = self.ihdr {
            if width > ihdr.width || height > ihdr.height {
                self.findings.push(chunk_diagnostic(
                    Rule::FctlExceedsIhdr,
                    "fcTL frame dimensions exceed IHDR dimensions",
                    chunk,
                ));
            } else {
                if u64::from(x_offset) + u64::from(width) > u64::from(ihdr.width) {
                    self.findings.push(chunk_diagnostic(
                        Rule::FctlExtendsIhdrWidth,
                        "fcTL frame extends beyond IHDR width",
                        chunk,
                    ));
                }
                if u64::from(y_offset) + u64::from(height) > u64::from(ihdr.height) {
                    self.findings.push(chunk_diagnostic(
                        Rule::FctlExtendsIhdrHeight,
                        "fcTL frame extends beyond IHDR height",
                        chunk,
                    ));
                }
            }
        }
        if self.saw_actl {
            if let Some(expected) = self.expected_sequence {
                if sequence != expected {
                    self.findings.push(chunk_diagnostic(
                        Rule::FctlSequenceNumber,
                        format!(
                            "fcTL sequence number mismatch (expected {expected}, got {sequence})"
                        ),
                        chunk,
                    ));
                }
            }
            self.expected_sequence = Some(sequence.wrapping_add(1));
        }
        self.fctl_count += 1;
    }

    fn on_fdat(&mut self, chunk: &ChunkView<'_>) {
        if !self.saw_actl {
            self.findings.push(chunk_diagnostic(
                Rule::FdatRequiresActl,
                "fdAT requires acTL chunk",
                chunk,
            ));
        } else if self.fctl_count == 0 {
            self.findings.push(chunk_diagnostic(
                Rule::FdatAfterFctl,
                "fdAT must follow fcTL chunk",
                chunk,
            ));
        }
        if chunk.data.len() < 5 {
            self.findings.push(chunk_diagnostic(
                Rule::FdatMinLength,
                format!(
                    "fdAT chunk too short ({} bytes, minimum 5)",
                    chunk.data.len()
                ),
                chunk,
            ));
            return;
        }
        let sequence = be_u32(chunk.data, 0);
        if self.saw_actl {
            if let Some(expected) = self.expected_sequence {
                if sequence != expected {
                    self.findings.push(chunk_diagnostic(
                        Rule::FdatSequenceNumber,
                        format!(
                            "fdAT sequence number mismatch (expected {expected}, got {sequence})"
                        ),
                        chunk,
                    ));
                }
            }
            self.expected_sequence = Some(sequence.wrapping_add(1));
        }
    }

    /// End-of-stream findings for a datastream that reached its end, an
    /// IEND, or a framing break.
    fn missing_checks(&mut self) {
        if !self.saw_ihdr {
            self.findings.push(missing_diagnostic(
                Rule::IhdrMissing,
                "Missing IHDR chunk (must be first)",
                "IHDR",
            ));
        }
        let color_type = self.ihdr.map(|ihdr| ihdr.color_type);
        if color_type == Some(3) && !self.saw_plte {
            self.findings.push(missing_diagnostic(
                Rule::PlteMissing,
                "Missing PLTE chunk (required for indexed-color images)",
                "PLTE",
            ));
        }
        if color_type == Some(3) && self.saw_trns && !self.saw_plte {
            self.findings.push(missing_diagnostic(
                Rule::TrnsIndexedNeedsPlte,
                "tRNS chunk for indexed-color without PLTE chunk",
                "tRNS",
            ));
        }
        if self.idat_count == 0 {
            self.findings.push(missing_diagnostic(
                Rule::IdatMissing,
                "Missing IDAT chunk (at least one required)",
                "IDAT",
            ));
        }
        if !self.saw_iend {
            self.findings.push(missing_diagnostic(
                Rule::IendMissing,
                "Missing IEND chunk (must be last)",
                "IEND",
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut out = u32::try_from(data.len())
            .expect("test chunk fits a u32")
            .to_be_bytes()
            .to_vec();
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        out.extend_from_slice(&crc32(kind, data).to_be_bytes());
        out
    }

    fn ihdr_data(width: u32, height: u32, bit_depth: u8, color_type: u8) -> [u8; 13] {
        let mut out = [0u8; 13];
        out[0..4].copy_from_slice(&width.to_be_bytes());
        out[4..8].copy_from_slice(&height.to_be_bytes());
        out[8] = bit_depth;
        out[9] = color_type;
        out
    }

    fn minimal_png() -> Vec<u8> {
        let mut png = PNG_SIGNATURE.to_vec();
        png.extend_from_slice(&chunk(b"IHDR", &ihdr_data(1, 1, 8, 6)));
        png.extend_from_slice(&chunk(b"IDAT", &[0x78, 0x9c, 0x01]));
        png.extend_from_slice(&chunk(b"IEND", &[]));
        png
    }

    fn ids(report: &Report) -> Vec<&str> {
        report
            .diagnostics()
            .iter()
            .map(|diagnostic| diagnostic.requirement_id.as_str())
            .collect()
    }

    #[test]
    fn crc32_matches_the_png_test_vectors() {
        assert_eq!(crc32(b"IEND", &[]), 0xae42_6082);
        let ihdr = [0u8, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0];
        assert_eq!(crc32(b"IHDR", &ihdr), 0x1f15_c489);
    }

    #[test]
    fn requirement_ids_are_unique_and_namespaced() {
        let ids = known_requirement_ids();
        let mut seen = std::collections::BTreeSet::new();
        for id in &ids {
            assert!(seen.insert(*id), "duplicate requirement id {id}");
            assert!(
                id.starts_with("all.") || id.starts_with("png.") || id.starts_with("apng."),
                "{id}"
            );
        }
        assert!(ids.contains(&"png.IHDR.crc"));
        assert!(ids.contains(&"all.signature.unknown"));
        assert!(ids.contains(&"apng.fcTL.sequence-number"));
        assert_eq!(ids.len(), Rule::ALL.len());
    }

    #[test]
    fn a_minimal_png_conforms_to_the_default_profile() {
        let report = validate(&minimal_png(), None).expect("lens runs");
        assert!(report.is_valid(), "{report:?}");
        assert_eq!(report.profile.id, PROFILE_ID);
        assert_eq!(report.producer.name, PRODUCER_NAME);
        assert_eq!(report.producer.version, env!("CARGO_PKG_VERSION"));
        assert!(report.diagnostics().is_empty());
    }

    #[test]
    fn the_input_limit_reports_a_policy_error() {
        let limits = Limits {
            max_input_bytes: PNG_SIGNATURE.len() + 4,
            ..Limits::DEFAULT
        };
        let report = evaluate(&minimal_png(), &limits);
        assert!(!report.is_valid());
        assert_eq!(ids(&report), ["png.chunk.input-limit"]);
        let diagnostic = &report.diagnostics()[0];
        assert_eq!(diagnostic.code, "policy");
        assert_eq!(
            diagnostic.context.get("limit").and_then(|v| v.as_u64()),
            Some(12)
        );
    }

    #[test]
    fn the_chunk_count_limit_reports_a_policy_error() {
        let limits = Limits {
            max_chunks: 1,
            ..Limits::DEFAULT
        };
        let report = evaluate(&minimal_png(), &limits);
        assert!(!report.is_valid());
        let diagnostic = report.diagnostics().last().expect("a diagnostic");
        assert_eq!(diagnostic.requirement_id, "png.chunk.count-limit");
        assert_eq!(diagnostic.code, "policy");
        assert_eq!(
            diagnostic.context.get("limit").and_then(|v| v.as_u64()),
            Some(1)
        );
    }

    #[test]
    fn the_diagnostic_limit_truncates_and_says_so() {
        let mut png = PNG_SIGNATURE.to_vec();
        png.extend_from_slice(&chunk(b"IHDR", &ihdr_data(0, 1, 8, 5)));
        png.extend_from_slice(&chunk(b"IDAT", &[0]));
        let limits = Limits {
            max_diagnostics: 1,
            ..Limits::DEFAULT
        };
        let report = evaluate(&png, &limits);
        assert!(!report.is_valid());
        assert_eq!(
            ids(&report),
            ["png.IHDR.width-zero", "png.lens.diagnostic-limit"]
        );
        let notice = report.diagnostics().last().expect("limit notice");
        assert_eq!(notice.code, "policy");
        assert_eq!(
            notice.context.get("limit").and_then(|v| v.as_u64()),
            Some(1)
        );
    }

    #[test]
    fn empty_and_short_inputs_report_the_signature() {
        for bytes in [b"".as_slice(), b"\x89PNG".as_slice()] {
            let report = validate(bytes, None).expect("lens runs");
            assert!(!report.is_valid());
            assert_eq!(ids(&report), ["all.signature.unknown"]);
            assert_eq!(report.diagnostics()[0].code, "presence");
            assert_eq!(
                report.diagnostics()[0]
                    .context
                    .get("offset")
                    .and_then(|v| v.as_u64()),
                Some(0)
            );
        }
        let report = validate(&PNG_SIGNATURE, None).expect("signature-only input");
        assert!(!report.is_valid());
        assert_eq!(
            ids(&report),
            ["png.IHDR.missing", "png.IDAT.missing", "png.IEND.missing"]
        );
    }

    #[test]
    fn a_missing_ihdr_is_also_flagged_for_an_unrecognized_color_type_tail() {
        // An IHDR with an invalid color type leaves the header parsed but
        // unknown: PLTE on it reports the unknown-color-type warning.
        let mut png = PNG_SIGNATURE.to_vec();
        png.extend_from_slice(&chunk(b"IHDR", &ihdr_data(1, 1, 8, 5)));
        png.extend_from_slice(&chunk(b"PLTE", &[1, 2, 3]));
        png.extend_from_slice(&chunk(b"IDAT", &[0]));
        png.extend_from_slice(&chunk(b"IEND", &[]));
        let report = validate(&png, None).expect("lens runs");
        assert!(!report.is_valid());
        let found = ids(&report);
        assert!(found.contains(&"png.IHDR.color-type"), "{found:?}");
        assert!(found.contains(&"png.PLTE.color-type-unknown"), "{found:?}");
        let warning = report
            .diagnostics()
            .iter()
            .find(|diagnostic| diagnostic.requirement_id == "png.PLTE.color-type-unknown")
            .expect("PLTE color-type warning");
        assert_eq!(warning.severity, Severity::Warning);
    }
}
