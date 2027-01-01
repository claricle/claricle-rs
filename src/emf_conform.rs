//! # emf_conform — the EMF metafile conformance lens
//!
//! The conformance lens for the Enhanced Metafile Format (EMF,
//! [MS-EMF]) (claricle/claricle#172 / #214) parses an EMF metafile through
//! `eikogram-emf` 0.1.1 and renders the findings as a diagnostics-v1
//! [`Report`] from [`eikogram::diagnostics`]. The lens lives in the hub
//! crate itself: `eikogram-emf` publishes the checked parser and the typed
//! document model but no folded `conform` module, so [`crate::conform`] runs
//! this module for [`Format::Emf`](crate::Format::Emf). The report's
//! producer is therefore `claricle` at the hub crate's version; the lenses
//! folded into a vector format crate name that crate instead
//! (`eikogram-pdf`, `eikogram-cgm`, `eikogram-ps`, `eikogram-svg`).
//!
//! ## Profiles
//!
//! The lens defines three profiles against the MS-EMF specification:
//!
//! * `emf` (the default and the name listed by [`known_profiles`]) — the
//!   structural profile. Every rule runs at its declared severity; report
//!   profile id `emf`.
//! * `emf-strict` — the same rule set at its declared severity, named the
//!   way the Ruby `eikogram-emf-conform` lens names its strict profile;
//!   report profile id `emf-strict`.
//! * `emf-tolerant` — the Ruby lens's tolerant profile: every rule that
//!   carries a tolerance reason (the advisory header counters, reference
//!   device fields and header buffers, broken record framing, record
//!   alignment, missing `EMR_EOF`, `EMR_EOF` `SizeLast`, trailing bytes,
//!   unframed bytes and recovered parser diagnostics) is downgraded from
//!   an error to a warning, and the
//!   diagnostics carry the reason in their `waiver` context member. The
//!   hard structural rules (the header signature, header size, version,
//!   reserved field, inverted bounds and frame, the header-first rule and
//!   the lens policy limits) stay errors; report profile id
//!   `emf-tolerant`.
//!
//! `profile: None` runs the default `emf` profile. Any other profile name
//! answers [`Error::UnknownProfile`]; [`crate::Error::UnknownProfile`]
//! lists the known profiles.
//!
//! ## Requirements
//!
//! Requirement ids name the requirement in the `emf.<area>.<rule>` shape:
//!
//! * header: `emf.header.signature` (`RecordSignature` is
//!   `0x464D4520` / `" EMF"`), `emf.header.size` (`nSize >= 88`, a
//!   multiple of 4 and matching the header record span),
//!   `emf.header.version` (`Version` is `0x00010000`),
//!   `emf.header.bytes` (`Bytes` matches the metafile length),
//!   `emf.header.records-count` (`Records` matches the record count,
//!   header included), `emf.header.reserved` (`Reserved` is
//!   `0x0000`), `emf.header.bounds` and `emf.header.frame` (the
//!   rectangles are not inverted; an empty rectangle is a warning),
//!   `emf.header.device` (reference device `cx` and `cy` are positive),
//!   `emf.header.millimeters` (both zero or both positive),
//!   `emf.header.description` (the description lies inside the header
//!   record) and `emf.header.pixel-format` (the pixel format buffer lies
//!   inside the header record);
//! * records: `emf.record.header-first` (`EMR_HEADER` is the first
//!   record and appears exactly once), `emf.record.size` (a record
//!   `nSize` is at least 8 and inside the file; the parser's truncation
//!   and undersize diagnostics map here), `emf.record.alignment` (every
//!   record `nSize` is a multiple of 4), `emf.record.eof` (`EMR_EOF` is
//!   present as the last record), `emf.record.eof-size-last` (`EMR_EOF`
//!   `SizeLast` equals its `Size`), `emf.parse.recovery` (the parser
//!   decoded a record with a malformed supported payload and kept it raw);
//! * file: `emf.file.trailing-bytes` (bytes after `EMR_EOF`) and
//!   `emf.file.unframed-bytes` (bytes after the last framed record when
//!   framing stopped without an `EMR_EOF`);
//! * lens policy: `emf.record.count-limit` (the parser's record-count
//!   budget), `emf.lens.limit` (the parser's other budgets and allocation
//!   failures) and `emf.lens.diagnostic-limit` (the diagnostics cap).
//!
//! Requirement ids follow the `emf.` namespace of the Ruby
//! `eikogram-emf-conform` requirement catalog where the two lenses check
//! the same rule (`emf.header.signature`, `emf.header.bytes`,
//! `emf.header.description` / `emf.header.pixel-format` bounds, record
//! framing and `emf.parse`); the numeric/geometry rules the Ruby catalog
//! does not define yet (header size, version, reserved, bounds, frame,
//! device, millimeters, records count, record size, header-first, EOF,
//! trailing and unframed bytes) use the same `emf.<area>.<rule>` shape and
//! are included in [`known_requirement_ids`].
//!
//! Each diagnostic carries:
//!
//! * `kind` (the finding code): `signature`, `header_size`,
//!   `header_version`, `bytes_mismatch`, `records_mismatch`, `reserved`,
//!   `bounds`, `frame`, `device`, `millimeters`, `description_bounds`,
//!   `pixel_format_bounds`, `header_first`, `record_size`,
//!   `size_alignment`, `eof_missing`, `eof_size_last`, `trailing_bytes`,
//!   `unframed_bytes`, `recovery` or `policy`;
//! * `requirement_id`: the stable id above;
//! * `message`: the finding text, including the offending value;
//! * `citations`: one citation of the MS-EMF clause the requirement comes
//!   from (URI [`MS_EMF_URI`], label `MS-EMF <section>`);
//! * `location`: a binary location at the offending field or record
//!   (`byte_offset`, `byte_length`, `record_index`, `record_type`), with
//!   the header at record index 0 and record type `1`, the records after
//!   the header at record index 1.. and their numeric EMF record type;
//! * `context`: `spec_citation`, `field`, `offset`, `record_index`,
//!   `record_type` (numeric), plus the rule-specific values (`expected`,
//!   `actual`, `declared`, `limit`, `requested`, `trailing_bytes`,
//!   `unframed_bytes`, `diagnostic_kind`, and `waiver` when the tolerant
//!   profile downgraded a rule).
//!
//! `valid` is derived by [`Report::new`]: true when the report carries no
//! error diagnostic (warnings alone keep a report valid). The report is
//! deterministic by construction: header rules, then parser diagnostics,
//! then record rules in record order, then file-level findings, then the
//! diagnostic-limit notice last; no timestamp; `BTreeMap` context.
//!
//! ## Parse failures and coverage
//!
//! The lens parses with `eikogram_emf::parse(bytes, &ParseLimits::default())`.
//! A `ParseFailure` (too short, unrecognised signature, a WMF container, a
//! bad first record type, a header size below the fixed part, a truncated
//! header, an arithmetic overflow or an exceeded parser budget) is
//! reported as a diagnostics-v1 finding — `emf.header.signature`,
//! `emf.record.header-first`, `emf.header.size`, `emf.record.count-limit`
//! or `emf.lens.limit` — never [`crate::Error::Decode`], exactly as the
//! PNG lens reports a non-PNG signature as a finding: every byte input
//! yields a report, and the only error this lens returns is
//! [`Error::UnknownProfile`].
//!
//! The lens checks the header, record framing, EOF placement and the
//! parser's recovery diagnostics. It does not decode record payload
//! semantics (geometry, bitmap buffers, text runs, EMF+ comments, WMF
//! containers): the Ruby `eikogram-emf-conform` rule set spans thirty rule
//! files and models those payloads; this hub lens is the structural core
//! those rules rest on. Documented tolerance choices: `nBytes` and
//! `nRecords` are advisory (real producers write `nBytes` as zero);
//! `SizeLast` is advisory; a reference device of zero records no
//! reference device; a non-positive device size or one-sided millimeters
//! are findings; an empty bounds or frame rectangle is a warning (a zero
//! area rectangle is not inverted).
//!
//! Work is bounded by the parser's [`ParseLimits::default`] budgets (200
//! MiB input, 128 MiB record, 4 Mi records, 640 MiB allocated, 64 Mi work
//! units) and by [`MAX_DIAGNOSTICS`] diagnostics; one further
//! `emf.lens.diagnostic-limit` policy diagnostic announces the
//! truncation. The lens never allocates from a declared value and never
//! panics.
//!
//! ```ignore
//! let report = claricle::conform(emf_bytes, claricle::Format::Emf, Some("emf"))?;
//! assert_eq!(report.profile.id, "emf");
//! for diagnostic in report.diagnostics() {
//!     println!("{} {}: {}", diagnostic.severity, diagnostic.requirement_id, diagnostic.message);
//! }
//! ```

use std::fmt;

use eikogram::diagnostics::{
    BinaryLocation, Citation, Diagnostic, Location, Producer, Profile, Report, Severity,
};
use eikogram_emf::{
    DiagnosticKind, Document, Format as EmfFormat, LimitKind, ParseFailure, ParseLimits,
    RecordData, RecordSpan, Rect, EMR_HEADER, HEADER_FIXED_BYTES,
};

/// The producer name reported by this lens: the hub crate itself, because
/// the EMF lens is implemented here rather than folded into a format crate.
pub const PRODUCER_NAME: &str = "claricle";

/// The default profile argument name (`emf`, the structural profile).
pub const PROFILE_NAME: &str = "emf";

/// The strict profile argument name (`emf-strict`).
pub const PROFILE_STRICT: &str = "emf-strict";

/// The tolerant profile argument name (`emf-tolerant`).
pub const PROFILE_TOLERANT: &str = "emf-tolerant";

/// The profile identifier written in the report for the default profile.
pub const PROFILE_ID: &str = "emf";

/// The MS-EMF specification URI (matching the Ruby EMF conformance lens).
pub const MS_EMF_URI: &str =
    "https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-emf/";

/// The human label of [`MS_EMF_URI`].
pub const MS_EMF_LABEL: &str = "MS-EMF: Enhanced Metafile Format";

/// The EMF `RecordSignature` (`" EMF"`).
pub const EMF_SIGNATURE: u32 = 0x464D_4520;

/// The EMF `Version` value the specification defines (`0x00010000`).
pub const EMF_VERSION: u32 = 0x0001_0000;

/// The largest number of diagnostics the lens records; one further
/// `emf.lens.diagnostic-limit` policy diagnostic announces the truncation.
pub const MAX_DIAGNOSTICS: usize = 10_000;

const OFFSET_N_SIZE: usize = 4;
const OFFSET_BOUNDS: usize = 8;
const OFFSET_FRAME: usize = 24;
const OFFSET_SIGNATURE: usize = 40;
const OFFSET_VERSION: usize = 44;
const OFFSET_BYTES: usize = 48;
const OFFSET_RECORDS: usize = 52;
const OFFSET_RESERVED: usize = 58;
const OFFSET_DESCRIPTION: usize = 60;
const OFFSET_DEVICE: usize = 72;
const OFFSET_MILLIMETERS: usize = 80;
const OFFSET_PIXEL_FORMAT: usize = 88;

/// The tolerance reason for the advisory numeric header fields, matching
/// the Ruby `eikogram-emf-conform` lens.
const DRIFT: &str =
    "the numeric header fields are advisory for renderers; renderers advance by record sizes";
const DEVICE_ADVISORY: &str =
    "reference device dimensions are advisory; renderers fall back to the frame rectangle and bounds";
const MILLIMETERS_ADVISORY: &str =
    "reference device millimeters are advisory; renderers fall back to the frame rectangle and bounds";
const BUFFERS_ADVISORY: &str =
    "the descriptive header buffers are advisory; renderers do not read them";
const ALIGNMENT_TOLERANCE: &str =
    "readers advance by the declared nSize, so a misaligned record still delimits the stream";
const RECORD_SIZE_TOLERANCE: &str = "the framed records before the broken record still open";
const EOF_MISSING_TOLERANCE: &str = "truncated files still render the records that survive";
const EOF_SIZE_LAST_TOLERANCE: &str =
    "no reader uses SizeLast; some producers write the metafile length there";
const TRAILING_TOLERANCE: &str = "bytes after EMR_EOF are ignored by readers";
const UNFRAMED_TOLERANCE: &str = "the framed records before the unframed tail still open";
const RECOVERED_TOLERANCE: &str =
    "the parser recovered and kept the bytes (as a raw record or trailing data), so the file still opens";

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
                "unknown profile `{name}` for emf: known profiles: {}",
                known_profiles().join(", ")
            ),
        }
    }
}

impl std::error::Error for Error {}

/// The profile argument names [`validate`] accepts, in order: `emf` (the
/// default), `emf-strict` and `emf-tolerant`.
#[must_use]
pub fn known_profiles() -> Vec<&'static str> {
    vec![PROFILE_NAME, PROFILE_STRICT, PROFILE_TOLERANT]
}

/// The profile's specification citations: the MS-EMF specification.
#[must_use]
pub fn profile_citations() -> Vec<Citation> {
    vec![Citation::new(MS_EMF_URI).with_label(MS_EMF_LABEL)]
}

/// Every stable requirement id this lens can emit, in requirement-catalog
/// order.
#[must_use]
pub fn known_requirement_ids() -> Vec<&'static str> {
    Rule::ALL.iter().map(|rule| rule.spec().id).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ProfileKind {
    Structural,
    Strict,
    Tolerant,
}

impl ProfileKind {
    fn id(self) -> &'static str {
        match self {
            ProfileKind::Structural => PROFILE_ID,
            ProfileKind::Strict => PROFILE_STRICT,
            ProfileKind::Tolerant => PROFILE_TOLERANT,
        }
    }

    fn downgrades(self) -> bool {
        matches!(self, ProfileKind::Tolerant)
    }
}

fn resolve_profile(profile: Option<&str>) -> Result<ProfileKind, Error> {
    match profile {
        None | Some("emf") => Ok(ProfileKind::Structural),
        Some("emf-strict") => Ok(ProfileKind::Strict),
        Some("emf-tolerant") => Ok(ProfileKind::Tolerant),
        Some(name) => Err(Error::UnknownProfile {
            name: name.to_string(),
        }),
    }
}

/// Validates the EMF metafile `bytes` against `profile`.
///
/// `profile` is `None` (the default structural profile, report profile id
/// `emf`), `emf`, `emf-strict` or `emf-tolerant`. Every byte input yields
/// a diagnostics-v1 report: parse failures are findings in the returned
/// report, never a decode error.
///
/// # Errors
///
/// Returns [`Error::UnknownProfile`] for a profile this lens does not
/// define.
pub fn validate(bytes: &[u8], profile: Option<&str>) -> Result<Report, Error> {
    let profile = resolve_profile(profile)?;
    Ok(evaluate(bytes, profile))
}

// ---------------------------------------------------------------------------
// The requirement catalog: id, kind, severity, tolerance, specification
// section.
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct RuleSpec {
    id: &'static str,
    kind: &'static str,
    severity: Severity,
    tolerant_reason: Option<&'static str>,
    section: &'static str,
}

impl RuleSpec {
    fn citation(self) -> Citation {
        Citation::new(MS_EMF_URI).with_label(format!("MS-EMF {}", self.section))
    }
}

macro_rules! emf_rules {
    ($(
        $variant:ident: $id:literal, $kind:literal, $severity:ident, $tolerant:expr, $section:literal;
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
                        tolerant_reason: $tolerant,
                        section: $section,
                    }),*
                }
            }
        }
    };
}

emf_rules! {
    HeaderSignature: "emf.header.signature", "signature", Error, None, "2.2.9";
    HeaderSize: "emf.header.size", "header_size", Error, None, "2.3.4.2";
    HeaderVersion: "emf.header.version", "header_version", Error, None, "2.2.9";
    HeaderBytes: "emf.header.bytes", "bytes_mismatch", Error, Some(DRIFT), "2.2.9";
    HeaderRecordsCount: "emf.header.records-count", "records_mismatch", Error, Some(DRIFT), "2.2.9";
    HeaderReserved: "emf.header.reserved", "reserved", Error, None, "2.2.9";
    HeaderBounds: "emf.header.bounds", "bounds", Error, None, "2.2.9";
    HeaderFrame: "emf.header.frame", "frame", Error, None, "2.2.9";
    HeaderDevice: "emf.header.device", "device", Error, Some(DEVICE_ADVISORY), "2.2.9";
    HeaderMillimeters: "emf.header.millimeters", "millimeters", Error, Some(MILLIMETERS_ADVISORY), "2.2.9";
    HeaderDescription: "emf.header.description", "description_bounds", Error, Some(BUFFERS_ADVISORY), "2.2.9";
    HeaderPixelFormat: "emf.header.pixel-format", "pixel_format_bounds", Error, Some(BUFFERS_ADVISORY), "2.2.10";
    RecordHeaderFirst: "emf.record.header-first", "header_first", Error, None, "2.3.4.2";
    RecordSize: "emf.record.size", "record_size", Error, Some(RECORD_SIZE_TOLERANCE), "2.3";
    RecordAlignment: "emf.record.alignment", "size_alignment", Error, Some(ALIGNMENT_TOLERANCE), "2.3";
    RecordEof: "emf.record.eof", "eof_missing", Error, Some(EOF_MISSING_TOLERANCE), "2.3.4.1";
    RecordEofSizeLast: "emf.record.eof-size-last", "eof_size_last", Error, Some(EOF_SIZE_LAST_TOLERANCE), "2.3.4.1";
    FileTrailingBytes: "emf.file.trailing-bytes", "trailing_bytes", Error, Some(TRAILING_TOLERANCE), "2.3.4.1";
    FileUnframedBytes: "emf.file.unframed-bytes", "unframed_bytes", Error, Some(UNFRAMED_TOLERANCE), "2.3";
    ParseRecovery: "emf.parse.recovery", "recovery", Error, Some(RECOVERED_TOLERANCE), "2.3";
    RecordCountLimit: "emf.record.count-limit", "policy", Error, None, "2.3";
    LensLimit: "emf.lens.limit", "policy", Error, None, "2.3";
    LensDiagnosticLimit: "emf.lens.diagnostic-limit", "policy", Error, None, "2.3";
}

// ---------------------------------------------------------------------------
// Findings and diagnostic builders.
// ---------------------------------------------------------------------------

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

    /// Records a notice that is never dropped by the diagnostic limit.
    fn push_notice(&mut self, diagnostic: Diagnostic) {
        self.diagnostics.push(diagnostic);
    }

    fn into_diagnostics(self) -> Vec<Diagnostic> {
        self.diagnostics
    }
}

fn build_report(profile: ProfileKind, diagnostics: Vec<Diagnostic>) -> Report {
    Report::new(
        Producer::new(PRODUCER_NAME, env!("CARGO_PKG_VERSION")),
        Profile::new(profile.id(), profile_citations()),
        diagnostics,
    )
}

fn diagnostic(
    rule: Rule,
    profile: ProfileKind,
    severity: Option<Severity>,
    message: impl Into<String>,
) -> Diagnostic {
    let spec = rule.spec();
    let severity = match severity {
        Some(severity) => severity,
        None if profile.downgrades() && spec.tolerant_reason.is_some() => Severity::Warning,
        None => spec.severity,
    };
    let mut diagnostic = Diagnostic::new(severity, spec.kind, spec.id, message)
        .with_citations(&[spec.citation()])
        .with_context("spec_citation", format!("MS-EMF {}", spec.section));
    if let Some(reason) = spec.tolerant_reason.filter(|_| profile.downgrades()) {
        diagnostic = diagnostic.with_context("waiver", reason);
    }
    diagnostic
}

fn binary_location(
    offset: u64,
    byte_length: u64,
    record_index: Option<u64>,
    record_type: Option<&str>,
) -> Location {
    let mut location = BinaryLocation::new()
        .byte_offset(offset)
        .byte_length(byte_length);
    if let Some(index) = record_index {
        location = location.record_index(index);
    }
    if let Some(record_type) = record_type {
        location = location.record_type(record_type);
    }
    Location::Binary(location)
}

/// Attaches the position context (`field`, `offset`, `record_index`,
/// `record_type`) and the binary location of a finding.
fn with_span_context(
    diagnostic: Diagnostic,
    field: &str,
    offset: usize,
    byte_length: u64,
    record_index: u64,
    record_type: Option<u32>,
) -> Diagnostic {
    let mut diagnostic = diagnostic
        .with_context("field", field)
        .with_context("offset", offset as u64)
        .with_context("record_index", record_index);
    if let Some(record_type) = record_type {
        diagnostic = diagnostic.with_context("record_type", u64::from(record_type));
    }
    let record_type_text = record_type.map(|value| value.to_string());
    diagnostic.with_location(binary_location(
        offset as u64,
        byte_length,
        Some(record_index),
        record_type_text.as_deref(),
    ))
}

/// Attaches the header record's position context (record index 0,
/// record type `EMR_HEADER`).
fn with_header_context(
    diagnostic: Diagnostic,
    field: &str,
    offset: usize,
    byte_length: u64,
) -> Diagnostic {
    with_span_context(diagnostic, field, offset, byte_length, 0, Some(EMR_HEADER))
}

fn u32_at(bytes: &[u8], offset: usize) -> Option<u32> {
    let slice = bytes.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn limit_kind_name(kind: LimitKind) -> &'static str {
    match kind {
        LimitKind::InputBytes => "input-bytes",
        LimitKind::OutputBytes => "output-bytes",
        LimitKind::RecordBytes => "record-bytes",
        LimitKind::RecordCount => "record-count",
        LimitKind::AllocatedBytes => "allocated-bytes",
        LimitKind::WorkUnits => "work-units",
    }
}

// ---------------------------------------------------------------------------
// The evaluation.
// ---------------------------------------------------------------------------

fn evaluate(bytes: &[u8], profile: ProfileKind) -> Report {
    let mut findings = Findings::new(MAX_DIAGNOSTICS);
    match eikogram_emf::parse(bytes, &ParseLimits::default()) {
        Err(failure) => report_parse_failure(&mut findings, bytes, &failure, profile),
        Ok(document) => evaluate_document(&mut findings, bytes, &document, profile),
    }
    if findings.overflowed {
        let recorded = findings.diagnostics.len() as u64;
        let notice = diagnostic(
            Rule::LensDiagnosticLimit,
            profile,
            None,
            format!(
                "diagnostic limit of {MAX_DIAGNOSTICS} reached; further diagnostics were not recorded"
            ),
        )
        .with_context("limit", MAX_DIAGNOSTICS as u64)
        .with_context("recorded", recorded);
        findings.push_notice(notice);
    }
    build_report(profile, findings.into_diagnostics())
}

fn signature_diagnostic(bytes: &[u8], message: String, profile: ProfileKind) -> Diagnostic {
    let len = bytes.len();
    let (offset, actual, span) = if len >= OFFSET_SIGNATURE + 4 {
        let signature = u32_at(bytes, OFFSET_SIGNATURE).unwrap_or(0);
        (OFFSET_SIGNATURE, format!("0x{signature:08X}"), 4u64)
    } else {
        (
            0,
            format!(
                "input is {len} byte(s), shorter than the signature at offset {OFFSET_SIGNATURE}"
            ),
            len.min(OFFSET_SIGNATURE + 4) as u64,
        )
    };
    with_header_context(
        diagnostic(Rule::HeaderSignature, profile, None, message)
            .with_context("expected", format!("0x{EMF_SIGNATURE:08X}"))
            .with_context("actual", actual),
        "signature",
        offset,
        span,
    )
}

fn header_first_diagnostic(found: u32, offset: usize, profile: ProfileKind) -> Diagnostic {
    let message = format!("first record type {found} is not EMR_HEADER ({EMR_HEADER})");
    with_span_context(
        diagnostic(Rule::RecordHeaderFirst, profile, None, message)
            .with_context("expected", u64::from(EMR_HEADER))
            .with_context("actual", u64::from(found)),
        "record_type",
        offset,
        4,
        0,
        Some(found),
    )
}

fn report_parse_failure(
    findings: &mut Findings,
    bytes: &[u8],
    failure: &ParseFailure,
    profile: ProfileKind,
) {
    let diagnostic = match failure {
        ParseFailure::TooShort { len } => {
            let message = format!(
                "input is {len} byte(s), too short for an EMF metafile header (the RecordSignature sits at offset {OFFSET_SIGNATURE})"
            );
            signature_diagnostic(bytes, message, profile)
        }
        ParseFailure::UnrecognizedFormat { first_u32 } => {
            let first = u32_at(bytes, 0);
            let signature = if bytes.len() >= OFFSET_SIGNATURE + 4 {
                u32_at(bytes, OFFSET_SIGNATURE)
            } else {
                None
            };
            if signature == Some(EMF_SIGNATURE) && first != Some(EMR_HEADER) {
                let found = first.unwrap_or(*first_u32);
                header_first_diagnostic(found, 0, profile)
            } else if signature.is_some() && signature != Some(EMF_SIGNATURE) {
                let actual = signature.unwrap_or(0);
                let message = format!(
                    "RecordSignature is 0x{actual:08X}, MUST be ENHMETA_SIGNATURE 0x{EMF_SIGNATURE:08X}"
                );
                with_header_context(
                    diagnostic(Rule::HeaderSignature, profile, None, message)
                        .with_context("expected", format!("0x{EMF_SIGNATURE:08X}"))
                        .with_context("actual", format!("0x{actual:08X}")),
                    "signature",
                    OFFSET_SIGNATURE,
                    4,
                )
            } else {
                let message = format!(
                    "unrecognised EMF signature (first uint32=0x{first_u32:08X}); RecordSignature MUST be 0x{EMF_SIGNATURE:08X} at offset {OFFSET_SIGNATURE}"
                );
                signature_diagnostic(bytes, message, profile)
            }
        }
        ParseFailure::UnsupportedFormat(format) => {
            let name = match format {
                EmfFormat::WmfApm => "an Aldus placeable WMF",
                EmfFormat::WmfStandard => "a standard WMF",
                EmfFormat::Emf => "an EMF",
            };
            let message = format!("input is {name} metafile, not an EMF metafile");
            let len = bytes.len();
            with_header_context(
                diagnostic(Rule::HeaderSignature, profile, None, message)
                    .with_context("expected", format!("0x{EMF_SIGNATURE:08X}"))
                    .with_context("actual", name),
                "signature",
                0,
                len.min(OFFSET_SIGNATURE + 4) as u64,
            )
        }
        ParseFailure::BadHeaderType { found } => header_first_diagnostic(*found, 0, profile),
        ParseFailure::HeaderSizeTooSmall { declared, minimum } => {
            let message = format!("header nSize {declared} is below the {minimum}-byte minimum");
            with_header_context(
                diagnostic(Rule::HeaderSize, profile, None, message)
                    .with_context("expected", format!(">= {minimum}"))
                    .with_context("actual", u64::from(*declared)),
                "size",
                OFFSET_N_SIZE,
                4,
            )
        }
        ParseFailure::Truncated {
            offset,
            needed,
            available,
        } => {
            let message = format!(
                "header is truncated at offset {offset}: needs {needed} byte(s), {available} available"
            );
            with_header_context(
                diagnostic(Rule::HeaderSize, profile, None, message)
                    .with_context("needed", *needed as u64)
                    .with_context("available", *available as u64),
                "size",
                *offset,
                *available as u64,
            )
        }
        ParseFailure::ArithmeticOverflow { offset } => {
            let message = format!("header size arithmetic overflowed at offset {offset}");
            with_header_context(
                diagnostic(Rule::HeaderSize, profile, None, message),
                "size",
                *offset,
                0,
            )
        }
        ParseFailure::LimitExceeded {
            kind,
            limit,
            requested,
        } => {
            let rule = if matches!(kind, LimitKind::RecordCount) {
                Rule::RecordCountLimit
            } else {
                Rule::LensLimit
            };
            let message = format!(
                "{} limit of {limit} exceeded (requested {requested})",
                limit_kind_name(*kind)
            );
            diagnostic(rule, profile, None, message)
                .with_context("limit_kind", limit_kind_name(*kind))
                .with_context("limit", *limit)
                .with_context("requested", *requested)
        }
        ParseFailure::AllocationFailed { bytes } => {
            let message = format!("allocation of {bytes} bytes failed");
            diagnostic(Rule::LensLimit, profile, None, message)
                .with_context("limit_kind", "allocated-bytes")
                .with_context("requested", *bytes as u64)
        }
    };
    findings.push_notice(diagnostic);
}

fn evaluate_document(
    findings: &mut Findings,
    bytes: &[u8],
    document: &Document,
    profile: ProfileKind,
) {
    header_rules(findings, bytes, document, profile);
    parser_diagnostic_rules(findings, document, profile);
    record_rules(findings, bytes, document, profile);
    file_rules(findings, bytes, document, profile);
}

fn header_rules(findings: &mut Findings, bytes: &[u8], document: &Document, profile: ProfileKind) {
    let header = document.header();

    if header.signature != EMF_SIGNATURE {
        let message = format!(
            "RecordSignature is 0x{:08X}, MUST be ENHMETA_SIGNATURE 0x{EMF_SIGNATURE:08X}",
            header.signature
        );
        let diagnostic = with_header_context(
            diagnostic(Rule::HeaderSignature, profile, None, message)
                .with_context("expected", format!("0x{EMF_SIGNATURE:08X}"))
                .with_context("actual", format!("0x{:08X}", header.signature)),
            "signature",
            OFFSET_SIGNATURE,
            4,
        );
        findings.push(diagnostic);
    }

    if (header.n_size as usize) < HEADER_FIXED_BYTES {
        let message = format!(
            "header nSize {} is below the {HEADER_FIXED_BYTES}-byte fixed part",
            header.n_size
        );
        let diagnostic = with_header_context(
            diagnostic(Rule::HeaderSize, profile, None, message)
                .with_context("expected", format!(">= {HEADER_FIXED_BYTES}"))
                .with_context("actual", u64::from(header.n_size)),
            "size",
            OFFSET_N_SIZE,
            4,
        );
        findings.push(diagnostic);
    }
    if !header.n_size.is_multiple_of(4) {
        let message = format!("header nSize {} is not a multiple of 4", header.n_size);
        let diagnostic = with_header_context(
            diagnostic(Rule::HeaderSize, profile, None, message)
                .with_context("expected", "multiple of 4")
                .with_context("actual", u64::from(header.n_size)),
            "size",
            OFFSET_N_SIZE,
            4,
        );
        findings.push(diagnostic);
    }
    let header_span = document.header_bytes().len();
    if header.n_size as usize != header_span {
        let message = format!(
            "header nSize {} does not match the {header_span}-byte header record span",
            header.n_size
        );
        let diagnostic = with_header_context(
            diagnostic(Rule::HeaderSize, profile, None, message)
                .with_context("expected", header_span as u64)
                .with_context("actual", u64::from(header.n_size)),
            "size",
            OFFSET_N_SIZE,
            4,
        );
        findings.push(diagnostic);
    }

    if header.version != EMF_VERSION {
        let message = format!(
            "header Version is 0x{:08X}, MUST be 0x{EMF_VERSION:08X}",
            header.version
        );
        let diagnostic = with_header_context(
            diagnostic(Rule::HeaderVersion, profile, None, message)
                .with_context("expected", format!("0x{EMF_VERSION:08X}"))
                .with_context("actual", format!("0x{:08X}", header.version)),
            "version",
            OFFSET_VERSION,
            4,
        );
        findings.push(diagnostic);
    }

    let actual_bytes = bytes.len() as u64;
    if u64::from(header.n_bytes) != actual_bytes {
        let message = format!(
            "header Bytes is {} but the metafile is {actual_bytes} bytes",
            header.n_bytes
        );
        let diagnostic = with_header_context(
            diagnostic(Rule::HeaderBytes, profile, None, message)
                .with_context("declared", u64::from(header.n_bytes))
                .with_context("expected", actual_bytes)
                .with_context("actual", u64::from(header.n_bytes)),
            "bytes",
            OFFSET_BYTES,
            4,
        );
        findings.push(diagnostic);
    }

    let record_count = 1 + document.records().len() as u64;
    if u64::from(header.n_records) != record_count {
        let message = format!(
            "header Records is {} but the metafile holds {record_count} records",
            header.n_records
        );
        let diagnostic = with_header_context(
            diagnostic(Rule::HeaderRecordsCount, profile, None, message)
                .with_context("declared", u64::from(header.n_records))
                .with_context("expected", record_count)
                .with_context("actual", u64::from(header.n_records)),
            "records",
            OFFSET_RECORDS,
            4,
        );
        findings.push(diagnostic);
    }

    if header.reserved != 0 {
        let message = format!(
            "header Reserved is 0x{:04X}, MUST be 0x0000",
            header.reserved
        );
        let diagnostic = with_header_context(
            diagnostic(Rule::HeaderReserved, profile, None, message)
                .with_context("expected", 0u64)
                .with_context("actual", u64::from(header.reserved)),
            "reserved",
            OFFSET_RESERVED,
            2,
        );
        findings.push(diagnostic);
    }

    rect_rules(
        findings,
        Rule::HeaderBounds,
        profile,
        "bounds",
        header.bounds,
        OFFSET_BOUNDS,
    );
    rect_rules(
        findings,
        Rule::HeaderFrame,
        profile,
        "frame",
        header.frame,
        OFFSET_FRAME,
    );

    let device = header.device;
    if device.cx <= 0 || device.cy <= 0 {
        let actual = format!("cx={}, cy={}", device.cx, device.cy);
        let message =
            format!("header Device size ({actual}) is not positive: cx and cy MUST be > 0");
        let diagnostic = with_header_context(
            diagnostic(Rule::HeaderDevice, profile, None, message)
                .with_context("expected", "cx > 0 and cy > 0")
                .with_context("actual", actual),
            "device",
            OFFSET_DEVICE,
            8,
        );
        findings.push(diagnostic);
    }

    let millimeters = header.millimeters;
    let mixed = (millimeters.cx == 0) != (millimeters.cy == 0);
    if mixed || millimeters.cx < 0 || millimeters.cy < 0 {
        let actual = format!("cx={}, cy={}", millimeters.cx, millimeters.cy);
        let message =
            format!("header Millimeters size ({actual}) must be both zero or both positive");
        let diagnostic = with_header_context(
            diagnostic(Rule::HeaderMillimeters, profile, None, message)
                .with_context("expected", "both zero or both positive")
                .with_context("actual", actual),
            "millimeters",
            OFFSET_MILLIMETERS,
            8,
        );
        findings.push(diagnostic);
    }

    let (n_description, off_description) = (header.n_description, header.off_description);
    if n_description != 0 || off_description != 0 {
        let end = u64::from(off_description) + 2 * u64::from(n_description);
        if off_description < HEADER_FIXED_BYTES as u32 || end > u64::from(header.n_size) {
            let message = format!(
                "description ({n_description} UTF-16 chars at offset {off_description}) lies outside the {}-byte header record",
                header.n_size
            );
            let diagnostic = with_header_context(
                diagnostic(Rule::HeaderDescription, profile, None, message)
                    .with_context("n_description", u64::from(n_description))
                    .with_context("off_description", u64::from(off_description))
                    .with_context(
                        "expected",
                        format!(
                            "offset >= {HEADER_FIXED_BYTES} and offset + 2 * nDescription <= {}",
                            header.n_size
                        ),
                    )
                    .with_context(
                        "actual",
                        format!("(offset={off_description}, chars={n_description})"),
                    ),
                "description",
                OFFSET_DESCRIPTION,
                8,
            );
            findings.push(diagnostic);
        }
    }

    if let Some(pixel_format) = header.pixel_format {
        let (cb, off) = (pixel_format.cb_pixel_format, pixel_format.off_pixel_format);
        if cb != 0 || off != 0 {
            let end = u64::from(off) + u64::from(cb);
            if off < HEADER_FIXED_BYTES as u32 || end > u64::from(header.n_size) {
                let message = format!(
                    "pixel format ({cb} bytes at offset {off}) lies outside the {}-byte header record",
                    header.n_size
                );
                let diagnostic = with_header_context(
                    diagnostic(Rule::HeaderPixelFormat, profile, None, message)
                        .with_context("cb_pixel_format", u64::from(cb))
                        .with_context("off_pixel_format", u64::from(off))
                        .with_context(
                            "expected",
                            format!(
                                "offset >= {HEADER_FIXED_BYTES} and offset + cbPixelFormat <= {}",
                                header.n_size
                            ),
                        )
                        .with_context("actual", format!("(offset={off}, size={cb})")),
                    "pixel_format",
                    OFFSET_PIXEL_FORMAT,
                    8,
                );
                findings.push(diagnostic);
            }
        }
    }
}

fn rect_rules(
    findings: &mut Findings,
    rule: Rule,
    profile: ProfileKind,
    field: &str,
    rect: Rect,
    offset: usize,
) {
    let actual = format!(
        "left={}, top={}, right={}, bottom={}",
        rect.left, rect.top, rect.right, rect.bottom
    );
    let inverted = rect.right < rect.left || rect.bottom < rect.top;
    let empty = rect.right == rect.left || rect.bottom == rect.top;
    if inverted {
        let message = format!(
            "{field} rectangle ({actual}) is inverted: right MUST be >= left and bottom MUST be >= top"
        );
        let diagnostic = with_header_context(
            diagnostic(rule, profile, None, message)
                .with_context("expected", "right >= left and bottom >= top")
                .with_context("actual", actual),
            field,
            offset,
            16,
        );
        findings.push(diagnostic);
    } else if empty {
        let message = format!("{field} rectangle ({actual}) is empty");
        let diagnostic = with_header_context(
            diagnostic(rule, profile, Some(Severity::Warning), message)
                .with_context("expected", "non-empty rectangle")
                .with_context("actual", actual),
            field,
            offset,
            16,
        );
        findings.push(diagnostic);
    }
}

fn record_at_offset(records: &[RecordSpan], offset: usize) -> Option<&RecordSpan> {
    records.iter().find(|record| record.offset() == offset)
}

fn record_index_or_next(records: &[RecordSpan], offset: usize) -> u64 {
    match records.iter().position(|record| record.offset() == offset) {
        Some(index) => index as u64 + 1,
        None => records.len() as u64 + 1,
    }
}

fn parser_diagnostic_rules(findings: &mut Findings, document: &Document, profile: ProfileKind) {
    let records = document.records();
    for parser_diagnostic in document.diagnostics() {
        if findings.overflowed {
            return;
        }
        let offset = parser_diagnostic.offset;
        let record_type = parser_diagnostic.record_type;
        let index = record_index_or_next(records, offset);
        let diagnostic = match parser_diagnostic.kind {
            DiagnosticKind::RecordSizeTooSmall { size } => {
                let message = format!(
                    "record at offset {offset} declares nSize {size}, below the 8-byte record head"
                );
                with_span_context(
                    diagnostic(Rule::RecordSize, profile, None, message)
                        .with_context("expected", ">= 8")
                        .with_context("actual", u64::from(size)),
                    "size",
                    offset,
                    8,
                    index,
                    record_type,
                )
            }
            DiagnosticKind::TruncatedRecord { claimed, available } => {
                let message = format!(
                    "record at offset {offset} declares nSize {claimed} but only {available} byte(s) remain"
                );
                with_span_context(
                    diagnostic(Rule::RecordSize, profile, None, message)
                        .with_context("expected", format!("<= {available}"))
                        .with_context("actual", u64::from(claimed)),
                    "size",
                    offset,
                    available as u64,
                    index,
                    record_type,
                )
            }
            DiagnosticKind::TruncatedRecordHead { available } => {
                let message = format!(
                    "truncated record head at offset {offset}: {available} byte(s) remain, need 8"
                );
                with_span_context(
                    diagnostic(Rule::RecordSize, profile, None, message)
                        .with_context("expected", 8u64)
                        .with_context("actual", available as u64),
                    "size",
                    offset,
                    available as u64,
                    index,
                    record_type,
                )
            }
            DiagnosticKind::InvalidRecordPayload => {
                let message = match record_type {
                    Some(record_type) => format!(
                        "record at offset {offset} (type {record_type}) has a malformed supported payload; the parser kept it as raw bytes"
                    ),
                    None => format!(
                        "record at offset {offset} has a malformed supported payload; the parser kept it as raw bytes"
                    ),
                };
                let size =
                    record_at_offset(records, offset).map_or(8, |record| u64::from(record.size()));
                with_span_context(
                    diagnostic(Rule::ParseRecovery, profile, None, message)
                        .with_context("diagnostic_kind", "invalid_record_payload"),
                    "payload",
                    offset,
                    size,
                    index,
                    record_type,
                )
            }
        };
        findings.push(diagnostic);
    }
}

fn record_rules(findings: &mut Findings, bytes: &[u8], document: &Document, profile: ProfileKind) {
    for (position, record) in document.records().iter().enumerate() {
        if findings.overflowed {
            return;
        }
        let index = position as u64 + 1;
        let offset = record.offset();
        let size = record.size();
        let record_type = record.record_type();

        if size < 8 {
            let message = format!(
                "record {index} (type {record_type}) at offset {offset} declares nSize {size}, below the 8-byte record head"
            );
            let diagnostic = with_span_context(
                diagnostic(Rule::RecordSize, profile, None, message)
                    .with_context("expected", ">= 8")
                    .with_context("actual", u64::from(size)),
                "size",
                offset,
                8,
                index,
                Some(record_type),
            );
            findings.push(diagnostic);
        }
        let end = offset.checked_add(size as usize);
        if end.is_none_or(|end| end > bytes.len()) {
            let message = format!(
                "record {index} (type {record_type}) at offset {offset} declares nSize {size}, which runs past the {}-byte input",
                bytes.len()
            );
            let diagnostic = with_span_context(
                diagnostic(Rule::RecordSize, profile, None, message)
                    .with_context(
                        "expected",
                        format!("<= {}", bytes.len().saturating_sub(offset)),
                    )
                    .with_context("actual", u64::from(size)),
                "size",
                offset,
                bytes.len().saturating_sub(offset) as u64,
                index,
                Some(record_type),
            );
            findings.push(diagnostic);
        }
        if !size.is_multiple_of(4) {
            let message = format!(
                "record {index} (type {record_type}) at offset {offset} has nSize {size}, not a multiple of 4"
            );
            let diagnostic = with_span_context(
                diagnostic(Rule::RecordAlignment, profile, None, message)
                    .with_context("expected", "multiple of 4")
                    .with_context("actual", u64::from(size)),
                "size",
                offset,
                u64::from(size),
                index,
                Some(record_type),
            );
            findings.push(diagnostic);
        }
        if record_type == EMR_HEADER {
            let message = format!(
                "EMR_HEADER at record {index} (offset {offset}) is a duplicate; the header MUST be the first record and appear exactly once"
            );
            let diagnostic = with_span_context(
                diagnostic(Rule::RecordHeaderFirst, profile, None, message)
                    .with_context("expected", u64::from(EMR_HEADER))
                    .with_context("actual", u64::from(record_type)),
                "record_type",
                offset,
                u64::from(size),
                index,
                Some(record_type),
            );
            findings.push(diagnostic);
        }
        if let RecordData::Eof(eof) = record.data() {
            if eof.n_size_last != size {
                let message = format!(
                    "EMR_EOF SizeLast is {}, MUST equal Size ({size})",
                    eof.n_size_last
                );
                let diagnostic = with_span_context(
                    diagnostic(Rule::RecordEofSizeLast, profile, None, message)
                        .with_context("expected", u64::from(size))
                        .with_context("actual", u64::from(eof.n_size_last)),
                    "size_last",
                    offset,
                    u64::from(size),
                    index,
                    Some(record_type),
                );
                findings.push(diagnostic);
            }
        }
    }
}

fn file_rules(findings: &mut Findings, bytes: &[u8], document: &Document, profile: ProfileKind) {
    let records = document.records();
    if document.has_eof() {
        let trailing = document.trailing_bytes();
        if !trailing.is_empty() {
            let length = trailing.len();
            let offset = bytes.len() - length;
            let index = records.len() as u64;
            let message = format!("{length} byte(s) follow the last record (EMR_EOF)");
            let last_type = records.last().map(RecordSpan::record_type);
            let diagnostic = with_span_context(
                diagnostic(Rule::FileTrailingBytes, profile, None, message)
                    .with_context("expected", 0u64)
                    .with_context("actual", length as u64)
                    .with_context("trailing_bytes", length as u64),
                "trailing_bytes",
                offset,
                length as u64,
                index,
                last_type,
            );
            findings.push(diagnostic);
        }
        return;
    }

    let offset = match records.last() {
        Some(last) => last.offset() + last.size() as usize,
        None => document.header_bytes().len(),
    };
    let index = records.len() as u64 + 1;
    let eof_finding = with_span_context(
        diagnostic(
            Rule::RecordEof,
            profile,
            None,
            "metafile does not end with an EMR_EOF record".to_string(),
        ),
        "eof",
        offset,
        0,
        index,
        None,
    );
    findings.push(eof_finding);

    let unframed = document.unframed_bytes();
    if !unframed.is_empty() {
        let length = unframed.len();
        let offset = bytes.len() - length;
        let message = format!("{length} byte(s) at offset {offset} were not framed as records");
        let diagnostic = with_span_context(
            diagnostic(Rule::FileUnframedBytes, profile, None, message)
                .with_context("expected", 0u64)
                .with_context("actual", length as u64)
                .with_context("unframed_bytes", length as u64),
            "unframed_bytes",
            offset,
            length as u64,
            index,
            None,
        );
        findings.push(diagnostic);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(out: &mut Vec<u8>, value: u32) {
        out.extend_from_slice(&value.to_le_bytes());
    }

    /// A minimal valid EMF: an 88-byte EMR_HEADER and a 20-byte EMR_EOF.
    fn minimal_emf() -> Vec<u8> {
        let mut out = Vec::new();
        word(&mut out, 1);
        word(&mut out, 88);
        for value in [0i32, 0, 10, 10] {
            word(&mut out, value as u32);
        }
        for value in [0i32, 0, 100, 100] {
            word(&mut out, value as u32);
        }
        word(&mut out, EMF_SIGNATURE);
        word(&mut out, EMF_VERSION);
        word(&mut out, 108);
        word(&mut out, 2);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        word(&mut out, 0);
        word(&mut out, 0);
        word(&mut out, 0);
        for value in [10i32, 10] {
            word(&mut out, value as u32);
        }
        for value in [3i32, 3] {
            word(&mut out, value as u32);
        }
        assert_eq!(out.len(), 88);
        for value in [14u32, 20, 0, 0, 20] {
            word(&mut out, value);
        }
        out
    }

    #[test]
    fn requirement_ids_are_unique_and_namespaced() {
        let ids = known_requirement_ids();
        let mut seen = std::collections::BTreeSet::new();
        for id in &ids {
            assert!(seen.insert(*id), "duplicate requirement id {id}");
            assert!(id.starts_with("emf."), "{id}");
        }
        assert!(ids.contains(&"emf.header.signature"));
        assert!(ids.contains(&"emf.record.eof"));
        assert!(ids.contains(&"emf.file.trailing-bytes"));
        assert_eq!(ids.len(), Rule::ALL.len());
    }

    #[test]
    fn minimal_emf_conforms() {
        let report = validate(&minimal_emf(), None).expect("lens runs");
        assert!(report.is_valid(), "{report:?}");
        assert!(report.diagnostics().is_empty(), "{report:?}");
        assert_eq!(report.producer.name, PRODUCER_NAME);
        assert_eq!(report.producer.version, env!("CARGO_PKG_VERSION"));
        assert_eq!(report.profile.id, PROFILE_ID);
        assert_eq!(report.profile.citations[0].uri, MS_EMF_URI);
    }

    #[test]
    fn profiles_are_resolved() {
        assert_eq!(known_profiles(), ["emf", "emf-strict", "emf-tolerant"]);
        let bytes = minimal_emf();
        assert_eq!(
            validate(&bytes, Some("emf")).expect("emf").profile.id,
            "emf"
        );
        assert_eq!(
            validate(&bytes, Some("emf-strict"))
                .expect("emf-strict")
                .profile
                .id,
            "emf-strict"
        );
        assert_eq!(
            validate(&bytes, Some("emf-tolerant"))
                .expect("emf-tolerant")
                .profile
                .id,
            "emf-tolerant"
        );
        assert_eq!(
            validate(&bytes, Some("emf-loose")).expect_err("unknown profile"),
            Error::UnknownProfile {
                name: "emf-loose".to_string()
            }
        );
    }

    #[test]
    fn non_emf_input_is_a_report_finding() {
        let report = validate(b"not an emf", None).expect("lens runs");
        assert!(!report.is_valid());
        assert_eq!(
            report
                .diagnostics()
                .iter()
                .map(|diagnostic| diagnostic.requirement_id.as_str())
                .collect::<Vec<_>>(),
            ["emf.header.signature"]
        );
    }
}
