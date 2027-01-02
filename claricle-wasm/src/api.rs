//! The native-testable hub surface the wasm bindings export.
//!
//! Everything JavaScript calls through [`crate::wasm`] is a thin wrapper
//! over these plain Rust functions: format names are resolved to
//! [`claricle::Format`], conversions and conformance calls go through the
//! hub, and failures are mapped to a stable [`WasmError`] whose
//! `kind`/`class`/fields the wasm layer exposes as a JS `Error`.

use std::fmt;

use claricle::{Format, LossReport};
use serde::Serialize;

/// The hub's formats in canonical order (the order [`formats`] answers in).
pub const FORMATS: [Format; 22] = [
    Format::Svg,
    Format::Emf,
    Format::Cgm,
    Format::Pdf,
    Format::Ps,
    Format::Wmf,
    Format::Png,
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
    Format::Pnm,
    Format::Tga,
    Format::Qoi,
    Format::Dds,
    Format::Qr,
];

/// The format names in canonical order: `["svg", "emf", "cgm", "pdf", "ps",
/// "wmf", "png", "dib", "jpeg", "webp", "tiff", "gif", "bmp", "avif", "jxl",
/// "heic", "psd", "pnm", "tga", "qoi", "dds", "qr"]`.
#[must_use]
pub fn formats() -> Vec<&'static str> {
    FORMATS.iter().map(|format| format.name()).collect()
}

/// Resolves a format name (`svg`, `emf`, `cgm`, `pdf`, `ps`, `wmf`, `png`,
/// `dib`, `jpeg`, `webp`, `tiff`, `gif`, `bmp`, `avif`, `jxl`, `heic`, `psd`,
/// `pnm`, `tga`, `qoi`, `dds`, `qr`) to its hub [`Format`]. Matching ignores
/// surrounding whitespace and case.
///
/// # Errors
///
/// Returns [`WasmError::InvalidFormat`] for a name that is not a hub format.
pub fn parse_format(name: &str) -> Result<Format, WasmError> {
    let normalized = name.trim().to_ascii_lowercase();
    FORMATS
        .iter()
        .copied()
        .find(|format| format.name() == normalized)
        .ok_or_else(|| WasmError::InvalidFormat {
            input: name.to_string(),
        })
}

/// One recorded loss as JavaScript receives it: `{ code, detail }`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LossEntryView {
    /// The stable machine-readable loss code.
    pub code: String,
    /// The human-readable loss detail.
    pub detail: String,
}

/// The loss report as JavaScript receives it: `{ faithful, entries }`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LossView {
    /// Whether the conversion lost nothing (then `entries` is empty).
    pub faithful: bool,
    /// The recorded losses, in projection order.
    pub entries: Vec<LossEntryView>,
}

impl LossView {
    /// Views a hub [`LossReport`] as the JS-facing shape.
    #[must_use]
    pub fn from_report(report: &LossReport) -> Self {
        Self {
            faithful: report.is_faithful(),
            entries: report
                .entries()
                .iter()
                .map(|entry| LossEntryView {
                    code: entry.code.clone(),
                    detail: entry.detail.clone(),
                })
                .collect(),
        }
    }
}

/// A conversion's result: the converted bytes and the loss report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConvertOutput {
    /// The converted bytes.
    pub bytes: Vec<u8>,
    /// The projection's loss report.
    pub loss: LossView,
}

/// Whether the hub converts `from` to `to`.
///
/// # Errors
///
/// Returns [`WasmError::InvalidFormat`] when either name is not a hub format.
pub fn supports(from: &str, to: &str) -> Result<bool, WasmError> {
    Ok(claricle::supports(parse_format(from)?, parse_format(to)?))
}

/// Converts `bytes` from format `from` to format `to` through the hub.
///
/// # Errors
///
/// Returns [`WasmError::InvalidFormat`] for an unknown format name, and the
/// hub's [`claricle::Error`] variants mapped onto [`WasmError`] otherwise:
/// unsupported pair, decode failure, projection loss/failure, or serializer
/// failure.
pub fn convert(bytes: &[u8], from: &str, to: &str) -> Result<ConvertOutput, WasmError> {
    let from = parse_format(from)?;
    let to = parse_format(to)?;
    let (bytes, loss) = claricle::convert(bytes, from, to).map_err(WasmError::from)?;
    Ok(ConvertOutput {
        bytes,
        loss: LossView::from_report(&loss),
    })
}

/// Converts the selected page of a multi-page source (`page` is a zero-based
/// page index) from format `from` to format `to` through the hub.
///
/// Page selection is supported for PDF sources: page 0 converts exactly as
/// [`convert`], and a non-zero page projects that PDF page through the same
/// target lanes. A non-PDF source answers page 0 through the default
/// conversion (`convert`) and a `page-selection-unsupported` projection
/// error for any other page; a PDF page index past the document's last page
/// answers `page-out-of-range`.
///
/// # Errors
///
/// Returns [`WasmError::InvalidFormat`] for an unknown format name, and the
/// hub's [`claricle::Error`] variants mapped onto [`WasmError`] otherwise:
/// unsupported pair, decode failure, projection loss/failure (including the
/// `page-out-of-range` and `page-selection-unsupported` loss entries), or
/// serializer failure.
pub fn convert_page(
    bytes: &[u8],
    from: &str,
    to: &str,
    page: usize,
) -> Result<ConvertOutput, WasmError> {
    let from = parse_format(from)?;
    let to = parse_format(to)?;
    let (bytes, loss) = claricle::convert_page(bytes, from, to, page).map_err(WasmError::from)?;
    Ok(ConvertOutput {
        bytes,
        loss: LossView::from_report(&loss),
    })
}

/// Converts `bytes` from format `from` to format `to` with additive
/// [`claricle::ConvertOptions`] (pixel-surface `resize` and `color`,
/// raster -> vector `tracing` preset/mode options, vector -> raster
/// `background`). The default options behave exactly like [`convert`].
///
/// # Errors
///
/// Returns [`WasmError::InvalidFormat`] for an unknown format name, and the
/// hub's [`claricle::Error`] variants mapped onto [`WasmError`] otherwise:
/// `InvalidOption` (`kind: "invalid_option"`, class `ArgumentError`) for an
/// invalid option value, plus the [`convert`] errors.
pub fn convert_with_options(
    bytes: &[u8],
    from: &str,
    to: &str,
    options: &claricle::ConvertOptions,
) -> Result<ConvertOutput, WasmError> {
    let from = parse_format(from)?;
    let to = parse_format(to)?;
    let (bytes, loss) =
        claricle::convert_with_options(bytes, from, to, options).map_err(WasmError::from)?;
    Ok(ConvertOutput {
        bytes,
        loss: LossView::from_report(&loss),
    })
}

/// Converts the selected page (`page` is a zero-based page index) of a
/// multi-page source from format `from` to format `to` with additive
/// [`claricle::ConvertOptions`]. The default options behave exactly like
/// [`convert_page`].
///
/// # Errors
///
/// The same errors as [`convert_page`], plus `InvalidOption` for an invalid
/// option value.
pub fn convert_page_with_options(
    bytes: &[u8],
    from: &str,
    to: &str,
    page: usize,
    options: &claricle::ConvertOptions,
) -> Result<ConvertOutput, WasmError> {
    let from = parse_format(from)?;
    let to = parse_format(to)?;
    let (bytes, loss) = claricle::convert_page_with_options(bytes, from, to, page, options)
        .map_err(WasmError::from)?;
    Ok(ConvertOutput {
        bytes,
        loss: LossView::from_report(&loss),
    })
}

/// Runs the hub conformance lens for `format` (the lens's default profile
/// when `profile` is `None`) and returns the diagnostics-v1 report.
///
/// # Errors
///
/// Returns [`WasmError::InvalidFormat`] for an unknown format name, and the
/// hub's [`claricle::Error`] variants mapped onto [`WasmError`] otherwise:
/// `NoConformLens` for a format with no Rust lens, `UnknownProfile` for an
/// undefined profile, `Decode` for unparseable bytes.
///
/// The lenses composed are `pdf` (`pdfa4`, `pdfua2`, `wtpdf`; default
/// `structural`), `cgm` (`webcgm21`), `ps` (`postscript-level-1`,
/// `postscript-level-2`, `postscript-level-3`; default from the source's
/// `%%LanguageLevel`), `svg` (`svg_2_secure_static`, alias
/// `svg-secure-static`; default `svg_2_secure_static`), `png` (`png`,
/// aliases `png-1.2` and `png1`; default `png`; report profile id
/// `png-1.2`) and `emf` (`emf` (default, structural), `emf-strict`,
/// `emf-tolerant`; report profile id equal to the resolved profile name).
pub fn conform(
    bytes: &[u8],
    format: &str,
    profile: Option<&str>,
) -> Result<claricle::lens_core::Report, WasmError> {
    let format = parse_format(format)?;
    claricle::conform(bytes, format, profile).map_err(WasmError::from)
}

/// The result of a deterministic repair: the repaired bytes, the applied
/// fix records, and whether the input changed.
pub type RepairOutput = claricle::RepairOutcome;

/// Deterministically repairs `bytes` as `format` through the hub
/// ([`claricle::repair`]).
///
/// # Errors
///
/// Returns [`WasmError::InvalidFormat`] for an unknown format name, and the
/// hub's [`claricle::Error`] variants mapped onto [`WasmError`] otherwise:
/// `NoRepair` for a non-SVG format and `Decode` for unparseable or malformed
/// SVG.
pub fn repair(bytes: &[u8], format: &str) -> Result<RepairOutput, WasmError> {
    let format = parse_format(format)?;
    claricle::repair(bytes, format).map_err(WasmError::from)
}

/// A failure mapped across the wasm boundary: a hub error or an unknown
/// format name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WasmError {
    /// A hub conversion or conformance failure.
    Hub(claricle::Error),
    /// A format name that does not name a hub format.
    InvalidFormat {
        /// The name as the caller supplied it.
        input: String,
    },
}

impl WasmError {
    /// Stable machine-readable kind, exposed as the JS `err.kind` property:
    /// `unsupported`, `decode`, `projection`, `serialize`, `invalid_option`,
    /// `no_conform_lens`, `unknown_profile`, `no_repair` or `invalid_format`.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            WasmError::Hub(claricle::Error::Unsupported { .. }) => "unsupported",
            WasmError::Hub(claricle::Error::Decode { .. }) => "decode",
            WasmError::Hub(claricle::Error::Projection { .. }) => "projection",
            WasmError::Hub(claricle::Error::Serialize { .. }) => "serialize",
            WasmError::Hub(claricle::Error::InvalidOption { .. }) => "invalid_option",
            WasmError::Hub(claricle::Error::NoConformLens { .. }) => "no_conform_lens",
            WasmError::Hub(claricle::Error::UnknownProfile { .. }) => "unknown_profile",
            WasmError::Hub(claricle::Error::NoRepair { .. }) => "no_repair",
            WasmError::Hub(claricle::Error::Image { .. }) => "image",
            WasmError::Hub(claricle::Error::C2paUnsupportedFormat { .. }) => {
                "c2pa_unsupported_format"
            }
            WasmError::Hub(claricle::Error::NoC2paManifest { .. }) => "no_c2pa_manifest",
            WasmError::Hub(claricle::Error::C2paMalformed { .. }) => "c2pa_malformed",
            WasmError::Hub(claricle::Error::C2paHashMismatch { .. }) => "c2pa_hash_mismatch",
            WasmError::InvalidFormat { .. } => "invalid_format",
        }
    }

    /// The JS error `name` and JSON `class`, matching the claricle-ffi
    /// error-body classes: `UnsupportedConversion`, `DecodeError`,
    /// `ProjectionError`, `SerializeError`, `NoConformLens`, `UnknownProfile`,
    /// `NoRepair`, `C2paUnsupportedFormat`, `NoC2paManifest`, `C2paMalformed`,
    /// `C2paHashMismatch` or `ArgumentError`.
    #[must_use]
    pub fn class_name(&self) -> &'static str {
        match self {
            WasmError::Hub(claricle::Error::Unsupported { .. }) => "UnsupportedConversion",
            WasmError::Hub(claricle::Error::Decode { .. }) => "DecodeError",
            WasmError::Hub(claricle::Error::Projection { .. }) => "ProjectionError",
            WasmError::Hub(claricle::Error::Serialize { .. }) => "SerializeError",
            WasmError::Hub(claricle::Error::InvalidOption { .. }) => "ArgumentError",
            WasmError::Hub(claricle::Error::NoConformLens { .. }) => "NoConformLens",
            WasmError::Hub(claricle::Error::UnknownProfile { .. }) => "UnknownProfile",
            WasmError::Hub(claricle::Error::NoRepair { .. }) => "NoRepair",
            WasmError::Hub(claricle::Error::Image { .. }) => "ImageError",
            WasmError::Hub(claricle::Error::C2paUnsupportedFormat { .. }) => {
                "C2paUnsupportedFormat"
            }
            WasmError::Hub(claricle::Error::NoC2paManifest { .. }) => "NoC2paManifest",
            WasmError::Hub(claricle::Error::C2paMalformed { .. }) => "C2paMalformed",
            WasmError::Hub(claricle::Error::C2paHashMismatch { .. }) => "C2paHashMismatch",
            WasmError::InvalidFormat { .. } => "ArgumentError",
        }
    }

    /// The structured error body (also the properties set on the JS `Error`):
    /// `class`, `kind`, `message`, and the variant's own fields — `from`/`to`
    /// for unsupported pairs, `format`/`detail` for decode and serialize
    /// failures, `loss` (the [`LossView`] object) for a projection failure,
    /// `format` for a missing lens or missing repair, `format`/`profile` for
    /// an unknown profile, and `input` for an unknown format name.
    #[must_use]
    pub fn to_json(&self) -> serde_json::Value {
        let mut body = serde_json::Map::new();
        body.insert("class".into(), self.class_name().into());
        body.insert("kind".into(), self.kind().into());
        body.insert("message".into(), self.to_string().into());
        match self {
            WasmError::Hub(claricle::Error::Unsupported { from, to }) => {
                body.insert("from".into(), from.name().into());
                body.insert("to".into(), to.name().into());
            }
            WasmError::Hub(claricle::Error::Decode { format, detail })
            | WasmError::Hub(claricle::Error::Serialize { format, detail }) => {
                body.insert("format".into(), format.name().into());
                body.insert("detail".into(), detail.clone().into());
            }
            WasmError::Hub(claricle::Error::Projection { loss }) => {
                body.insert(
                    "loss".into(),
                    serde_json::to_value(LossView::from_report(loss))
                        .expect("a loss view always serializes"),
                );
            }
            WasmError::Hub(claricle::Error::InvalidOption { detail }) => {
                body.insert("detail".into(), detail.clone().into());
            }
            WasmError::Hub(claricle::Error::NoConformLens { format }) => {
                body.insert("format".into(), format.name().into());
            }
            WasmError::Hub(claricle::Error::UnknownProfile { format, profile }) => {
                body.insert("format".into(), format.name().into());
                body.insert("profile".into(), profile.clone().into());
            }
            WasmError::Hub(claricle::Error::NoRepair { format }) => {
                body.insert("format".into(), format.name().into());
            }
            WasmError::Hub(claricle::Error::Image { detail }) => {
                body.insert("detail".into(), detail.clone().into());
            }
            WasmError::Hub(claricle::Error::C2paUnsupportedFormat { format }) => {
                body.insert("format".into(), format.name().into());
            }
            WasmError::Hub(claricle::Error::NoC2paManifest { format }) => {
                body.insert("format".into(), format.name().into());
            }
            WasmError::Hub(claricle::Error::C2paMalformed { format, detail }) => {
                body.insert("format".into(), format.name().into());
                body.insert("detail".into(), detail.clone().into());
            }
            WasmError::Hub(claricle::Error::C2paHashMismatch {
                format,
                expected,
                actual,
            }) => {
                body.insert("format".into(), format.name().into());
                body.insert("expected".into(), expected.clone().into());
                body.insert("actual".into(), actual.clone().into());
            }
            WasmError::InvalidFormat { input } => {
                body.insert("input".into(), input.clone().into());
            }
        }
        serde_json::Value::Object(body)
    }
}

impl fmt::Display for WasmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WasmError::Hub(error) => error.fmt(f),
            WasmError::InvalidFormat { input } => write!(
                f,
                "unknown format `{input}`; known formats: {}",
                formats().join(", ")
            ),
        }
    }
}

impl std::error::Error for WasmError {}

impl From<claricle::Error> for WasmError {
    fn from(error: claricle::Error) -> Self {
        WasmError::Hub(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use claricle::lens_core::Severity;

    /// A faithful 16x16 SVG: one filled rectangle, no device-space fields
    /// and no content the rasterizer does not model.
    const SIMPLE_SVG: &str =
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"16\" height=\"16\">\
<rect width=\"16\" height=\"16\" fill=\"#000000\"/></svg>";

    /// A faithful PostScript page (no `%%LanguageLevel` header).
    const SIMPLE_PS: &[u8] = b"%!PS-Adobe-3.0\n%%BoundingBox: 0 0 100 100\n0 0 moveto 10 10 lineto 10 0 lineto closepath fill\nshowpage\n";

    /// One standard WMF record: a 32-bit word count (including the 6-byte
    /// header), the record function and the payload.
    fn wmf_record(function: u16, body: &[u8]) -> Vec<u8> {
        let size_words =
            u16::try_from((6 + body.len()) / 2).expect("record size fits a word count");
        let mut out = u32::from(size_words).to_le_bytes().to_vec();
        out.extend_from_slice(&function.to_le_bytes());
        out.extend_from_slice(body);
        out
    }

    /// A standard WMF drawing one red-filled 60x40 rectangle without a
    /// stroke (`wmf::Document::to_drawing` playback source).
    fn wmf_rect_fixture() -> Vec<u8> {
        let records = [
            // CreateBrushIndirect: BS_SOLID red (COLORREF 0x000000FF).
            wmf_record(0x02FC, &[0, 0, 0xFF, 0, 0, 0, 0, 0]),
            wmf_record(0x012D, &[0, 0]),       // SelectObject: object 0
            wmf_record(0x012D, &[0x08, 0x80]), // SelectObject: NULL_PEN
            // Rectangle: bottom 40, right 60, top 0, left 0.
            wmf_record(0x041B, &[40, 0, 60, 0, 0, 0, 0, 0]),
            wmf_record(0x0000, &[]), // EOF
        ];
        let body_len: usize = records.iter().map(Vec::len).sum();
        let total_bytes = 18 + body_len;
        let mut wmf = Vec::with_capacity(total_bytes);
        wmf.extend_from_slice(&1u16.to_le_bytes()); // memory metafile
        wmf.extend_from_slice(&9u16.to_le_bytes()); // header size in words
        wmf.extend_from_slice(&0x0300u16.to_le_bytes()); // version
        wmf.extend_from_slice(&u32::try_from(total_bytes / 2).unwrap().to_le_bytes());
        wmf.extend_from_slice(&1u16.to_le_bytes()); // object table entries
        wmf.extend_from_slice(&7u32.to_le_bytes()); // largest record in words
        wmf.extend_from_slice(&0u16.to_le_bytes()); // parameters
        for record in &records {
            wmf.extend_from_slice(record);
        }
        wmf
    }

    #[test]
    fn formats_are_the_hub_formats_in_order() {
        assert_eq!(
            formats(),
            [
                "svg", "emf", "cgm", "pdf", "ps", "wmf", "png", "dib", "jpeg", "webp", "tiff",
                "gif", "bmp", "avif", "jxl", "heic", "psd", "pnm", "tga", "qoi", "dds", "qr"
            ]
        );
    }

    #[test]
    fn supports_reports_the_conversion_matrix() {
        assert_eq!(supports("svg", "png"), Ok(true));
        assert_eq!(supports("svg", "emf"), Ok(true));
        assert_eq!(supports("qr", "svg"), Ok(true));
        assert_eq!(supports("png", "dib"), Ok(true));
        // WMF has both playback and a writer: every other format converts
        // to and from it; only wmf -> wmf is unsupported.
        assert_eq!(supports("wmf", "svg"), Ok(true));
        assert_eq!(supports("wmf", "png"), Ok(true));
        assert_eq!(supports("wmf", "qr"), Ok(true));
        assert_eq!(supports("svg", "wmf"), Ok(true));
        assert_eq!(supports("qr", "wmf"), Ok(true));
        assert_eq!(supports("wmf", "wmf"), Ok(false));
        // Same-format pairs are never conversions.
        assert_eq!(supports("svg", "svg"), Ok(false));
        // Raster -> vector tracing composes through the drawing model.
        assert_eq!(supports("png", "svg"), Ok(true));
        assert_eq!(supports("dib", "pdf"), Ok(true));
        // The raster codecs join every raster/vector/matrix pair.
        assert_eq!(supports("png", "jpeg"), Ok(true));
        assert_eq!(supports("jpeg", "png"), Ok(true));
        assert_eq!(supports("jpeg", "svg"), Ok(true));
        assert_eq!(supports("svg", "bmp"), Ok(true));
        assert_eq!(supports("webp", "tiff"), Ok(true));
        assert_eq!(supports("gif", "qr"), Ok(true));
        assert_eq!(supports("qr", "jpeg"), Ok(true));
        assert_eq!(supports("jpeg", "jpeg"), Ok(false));
        assert_eq!(supports("jpeg", "wmf"), Ok(true));
        assert_eq!(supports("bmp", "wmf"), Ok(true));
        // The phase-2 raster codecs join every raster/vector/matrix pair.
        assert_eq!(supports("png", "avif"), Ok(true));
        assert_eq!(supports("avif", "png"), Ok(true));
        assert_eq!(supports("svg", "jxl"), Ok(true));
        assert_eq!(supports("jxl", "heic"), Ok(true));
        assert_eq!(supports("heic", "qr"), Ok(true));
        assert_eq!(supports("qr", "avif"), Ok(true));
        assert_eq!(supports("avif", "avif"), Ok(false));
        assert_eq!(supports("jxl", "wmf"), Ok(true));
        assert_eq!(supports("heic", "wmf"), Ok(true));
        // PSD joins every raster/vector/matrix pair with a writer.
        assert_eq!(supports("psd", "png"), Ok(true));
        assert_eq!(supports("png", "psd"), Ok(true));
        assert_eq!(supports("psd", "svg"), Ok(true));
        assert_eq!(supports("svg", "psd"), Ok(true));
        assert_eq!(supports("psd", "qr"), Ok(true));
        assert_eq!(supports("qr", "psd"), Ok(true));
        assert_eq!(supports("psd", "psd"), Ok(false));
        assert_eq!(supports("psd", "wmf"), Ok(true));
        assert_eq!(supports("wmf", "psd"), Ok(true));
        // The phase-3 raster codecs (PNM, TGA, QOI, DDS) join every pair.
        for (from, to) in [
            ("pnm", "png"),
            ("png", "pnm"),
            ("tga", "jpeg"),
            ("svg", "tga"),
            ("qoi", "dds"),
            ("qr", "qoi"),
            ("dds", "svg"),
        ] {
            assert!(supports(from, to).unwrap_or(false), "{from} -> {to}");
        }
        for name in ["pnm", "tga", "qoi", "dds"] {
            assert_eq!(supports(name, name), Ok(false), "{name} -> {name}");
            assert_eq!(supports(name, "wmf"), Ok(true), "{name} -> wmf");
            assert_eq!(supports("wmf", name), Ok(true), "wmf -> {name}");
        }
        // Format names are matched case-insensitively.
        assert_eq!(supports("SVG", " PNG "), Ok(true));
        assert_eq!(supports("WMF", "svg"), Ok(true));
        assert_eq!(supports(" JPEG ", "bmp"), Ok(true));
        assert_eq!(supports("AVIF", "heic"), Ok(true));
    }

    #[test]
    fn unknown_format_names_map_to_invalid_format() {
        let error = supports("svg", "webpx").expect_err("webpx is not a hub format");
        assert_eq!(error.kind(), "invalid_format");
        assert_eq!(error.class_name(), "ArgumentError");
        let body = error.to_json();
        assert_eq!(body["class"], "ArgumentError");
        assert_eq!(body["kind"], "invalid_format");
        assert_eq!(body["input"], "webpx");
        assert!(body["message"].as_str().unwrap_or("").contains("webpx"));
    }

    #[test]
    fn convert_svg_to_png_returns_bytes_and_a_faithful_loss() {
        let output = convert(SIMPLE_SVG.as_bytes(), "svg", "png").expect("svg -> png converts");
        assert!(
            output.bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
            "not PNG bytes"
        );
        assert!(output.loss.faithful);
        assert!(output.loss.entries.is_empty());
        assert_eq!(
            serde_json::to_value(&output.loss).expect("loss serializes"),
            serde_json::json!({ "faithful": true, "entries": [] })
        );
    }

    #[test]
    fn convert_svg_to_emf_returns_an_emf_container() {
        let output = convert(SIMPLE_SVG.as_bytes(), "svg", "emf").expect("svg -> emf converts");
        assert!(output.bytes.len() > 44);
        assert_eq!(&output.bytes[..4], &[0x01, 0x00, 0x00, 0x00]);
        assert_eq!(&output.bytes[40..44], b" EMF");
        assert!(output.loss.faithful);
    }

    #[test]
    fn convert_svg_to_new_raster_codecs_and_back() {
        for (target, faithful) in [
            ("jpeg", false),
            ("webp", true),
            ("tiff", true),
            ("gif", true),
            ("bmp", true),
            ("avif", false),
            ("jxl", true),
            ("heic", false),
        ] {
            let output = convert(SIMPLE_SVG.as_bytes(), "svg", target)
                .unwrap_or_else(|error| panic!("svg -> {target}: {error}"));
            assert!(
                !output.bytes.is_empty(),
                "svg -> {target} produced no bytes"
            );
            assert_eq!(
                output.loss.faithful, faithful,
                "svg -> {target} loss: {:?}",
                output.loss
            );
            if !faithful {
                assert!(output
                    .loss
                    .entries
                    .iter()
                    .any(|entry| entry.code == "lossy_compression"));
            }
            let png = convert(&output.bytes, target, "png")
                .unwrap_or_else(|error| panic!("{target} -> png: {error}"));
            assert!(png.bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
            let svg = convert(&output.bytes, target, "svg")
                .unwrap_or_else(|error| panic!("{target} -> svg: {error}"));
            assert!(std::str::from_utf8(&svg.bytes)
                .expect("SVG output is UTF-8")
                .contains("<svg"));
        }
    }

    #[test]
    fn convert_svg_to_psd_and_back_through_the_raster_lane() {
        let psd = convert(SIMPLE_SVG.as_bytes(), "svg", "psd")
            .expect("svg -> psd converts through the raster lane");
        assert!(
            psd.bytes.starts_with(b"8BPS"),
            "PSD output signature: {:?}",
            &psd.bytes[..psd.bytes.len().min(4)]
        );
        assert!(psd.loss.faithful, "svg -> psd loss: {:?}", psd.loss);
        let png = convert(&psd.bytes, "psd", "png").expect("psd -> png converts");
        assert!(png.bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        // The full-canvas rectangle rasterizes to an opaque surface, so the
        // PSD is a flat merged composite and reads back faithfully.
        assert!(png.loss.faithful, "psd -> png loss: {:?}", png.loss);
        let svg = convert(&psd.bytes, "psd", "svg").expect("psd -> svg traces");
        assert!(std::str::from_utf8(&svg.bytes)
            .expect("SVG output is UTF-8")
            .contains("<svg"));
        let decode = convert(b"not a psd", "psd", "png").expect_err("garbage PSD input");
        assert_eq!(decode.kind(), "decode");
        assert_eq!(decode.to_json()["format"], "psd");
    }

    #[test]
    fn convert_wmf_to_svg_returns_bytes_and_a_faithful_loss() {
        let wmf = wmf_rect_fixture();
        let output = convert(&wmf, "wmf", "svg").expect("wmf -> svg converts");
        assert!(std::str::from_utf8(&output.bytes)
            .expect("SVG output is UTF-8")
            .contains("<svg"));
        assert!(output.loss.faithful);
        assert!(output.loss.entries.is_empty());

        let raster = convert(&wmf, "wmf", "png").expect("wmf -> png converts");
        assert!(raster.bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(raster.loss.faithful);

        // WMF target: the hub's WMF writer encodes a placeable WMF.
        let target = convert(SIMPLE_SVG.as_bytes(), "svg", "wmf").expect("svg -> wmf converts");
        assert_eq!(&target.bytes[..4], &[0xD7, 0xCD, 0xC6, 0x9A]);
        // wmf -> wmf stays unsupported.
        let unsupported = convert(&wmf, "wmf", "wmf").expect_err("wmf -> wmf is unsupported");
        assert_eq!(unsupported.kind(), "unsupported");
        assert_eq!(unsupported.to_json()["to"], "wmf");
        assert_eq!(unsupported.to_json()["from"], "wmf");
    }

    #[test]
    fn convert_svg_to_pnm_tga_qoi_dds_and_back() {
        for target in ["pnm", "tga", "qoi", "dds"] {
            let output = convert(SIMPLE_SVG.as_bytes(), "svg", target)
                .unwrap_or_else(|error| panic!("svg -> {target}: {error}"));
            assert!(
                !output.bytes.is_empty(),
                "svg -> {target} produced no bytes"
            );
            assert!(
                output.loss.faithful,
                "svg -> {target} is lossless: {:?}",
                output.loss
            );
            let png = convert(&output.bytes, target, "png")
                .unwrap_or_else(|error| panic!("{target} -> png: {error}"));
            assert!(png.bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
            let svg = convert(&output.bytes, target, "svg")
                .unwrap_or_else(|error| panic!("{target} -> svg: {error}"));
            assert!(std::str::from_utf8(&svg.bytes)
                .expect("SVG output is UTF-8")
                .contains("<svg"));
        }
    }

    #[test]
    fn convert_with_options_applies_resize_and_background() {
        let options = claricle::ConvertOptions {
            resize: Some(claricle::ResizeOptions {
                scale: Some(2.0),
                ..claricle::ResizeOptions::default()
            }),
            background: Some([255, 255, 255, 255]),
            ..claricle::ConvertOptions::default()
        };
        let output = convert_with_options(SIMPLE_SVG.as_bytes(), "svg", "png", &options)
            .expect("svg -> png with options");
        assert!(output.bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        let width = u32::from_be_bytes(output.bytes[16..20].try_into().expect("IHDR width"));
        let height = u32::from_be_bytes(output.bytes[20..24].try_into().expect("IHDR height"));
        assert_eq!((width, height), (32, 32));
        assert!(!output.loss.faithful);
        assert!(output
            .loss
            .entries
            .iter()
            .any(|entry| entry.code == "precision_reduced"));

        // Default options equal convert().
        let default_output = convert_with_options(
            SIMPLE_SVG.as_bytes(),
            "svg",
            "png",
            &claricle::ConvertOptions::default(),
        )
        .expect("default options convert");
        assert_eq!(
            default_output,
            convert(SIMPLE_SVG.as_bytes(), "svg", "png").unwrap()
        );

        // convert_page_with_options applies options to page 1 of a PDF.
        let pdf = two_page_pdf();
        let half = claricle::ConvertOptions {
            resize: Some(claricle::ResizeOptions {
                scale: Some(0.5),
                ..claricle::ResizeOptions::default()
            }),
            ..claricle::ConvertOptions::default()
        };
        let page1 = convert_page_with_options(&pdf, "pdf", "png", 1, &half)
            .expect("pdf page 1 -> png with resize");
        let width = u32::from_be_bytes(page1.bytes[16..20].try_into().expect("IHDR width"));
        let height = u32::from_be_bytes(page1.bytes[20..24].try_into().expect("IHDR height"));
        assert_eq!((width, height), (50, 50));
    }

    #[test]
    fn invalid_option_maps_to_invalid_option_kind_and_argument_error() {
        let options = claricle::ConvertOptions {
            resize: Some(claricle::ResizeOptions {
                scale: Some(0.0),
                ..claricle::ResizeOptions::default()
            }),
            ..claricle::ConvertOptions::default()
        };
        let error = convert_with_options(SIMPLE_SVG.as_bytes(), "svg", "png", &options)
            .expect_err("zero scale is invalid");
        assert_eq!(error.kind(), "invalid_option");
        assert_eq!(error.class_name(), "ArgumentError");
        let body = error.to_json();
        assert_eq!(body["kind"], "invalid_option");
        assert_eq!(body["class"], "ArgumentError");
        assert!(body["detail"].is_string());
    }

    #[test]
    fn loss_view_serializes_loud_and_faithful_shapes() {
        // SVG -> PDF records omitted device paint: a loud, populated report.
        let output = convert(SIMPLE_SVG.as_bytes(), "svg", "pdf").expect("svg -> pdf converts");
        assert!(output.bytes.starts_with(b"%PDF-"));
        assert!(!output.loss.faithful);
        assert!(!output.loss.entries.is_empty());
        assert!(output
            .loss
            .entries
            .iter()
            .any(|entry| entry.code == "run-device-paint" && !entry.detail.is_empty()));

        let body = serde_json::to_value(&output.loss).expect("loss serializes");
        assert_eq!(body["faithful"], false);
        let entries = body["entries"].as_array().expect("entries is an array");
        assert!(!entries.is_empty());
        for entry in entries {
            let object = entry.as_object().expect("each entry is an object");
            assert_eq!(object.len(), 2, "entries carry only code and detail");
            assert!(object["code"].is_string());
            assert!(object["detail"].is_string());
        }

        // A faithful report is the same shape with an empty entries array.
        let faithful = LossView {
            faithful: true,
            entries: Vec::new(),
        };
        assert_eq!(
            serde_json::to_value(faithful).expect("loss serializes"),
            serde_json::json!({ "faithful": true, "entries": [] })
        );
    }

    #[test]
    fn conversion_errors_map_to_stable_kinds_and_classes() {
        // Unsupported: same-format pair.
        let unsupported =
            convert(SIMPLE_SVG.as_bytes(), "svg", "svg").expect_err("svg -> svg is unsupported");
        assert_eq!(unsupported.kind(), "unsupported");
        assert_eq!(unsupported.class_name(), "UnsupportedConversion");
        let body = unsupported.to_json();
        assert_eq!(body["class"], "UnsupportedConversion");
        assert_eq!(body["kind"], "unsupported");
        assert_eq!(body["from"], "svg");
        assert_eq!(body["to"], "svg");

        // Decode: bytes that are not a PNG.
        let decode = convert(b"not a png at all", "png", "dib")
            .expect_err("garbage PNG input fails to decode");
        assert_eq!(decode.kind(), "decode");
        assert_eq!(decode.class_name(), "DecodeError");
        let body = decode.to_json();
        assert_eq!(body["class"], "DecodeError");
        assert_eq!(body["format"], "png");
        assert!(body["detail"].is_string());

        // Projection: text the rasterizer does not model.
        let svg_with_text = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"16\" height=\"16\">\
<text x=\"1\" y=\"10\">hi</text></svg>";
        let projection = convert(svg_with_text.as_bytes(), "svg", "png")
            .expect_err("text rasterization is a projection failure");
        assert_eq!(projection.kind(), "projection");
        assert_eq!(projection.class_name(), "ProjectionError");
        let body = projection.to_json();
        assert_eq!(body["class"], "ProjectionError");
        assert_eq!(body["loss"]["faithful"], false);
        assert!(!body["loss"]["entries"]
            .as_array()
            .expect("loss entries is an array")
            .is_empty());
    }

    /// The smallest PDF document the eikogram-pdf writer serializes: a
    /// catalog, a pages node and an empty page (the claricle conform test
    /// fixture).
    fn plain_pdf() -> Vec<u8> {
        use eikogram_pdf::model::{Document, Object, Value};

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
        eikogram_pdf::to_bytes(&document)
    }

    /// A two-page PDF built through the eikogram-pdf document model and
    /// writer: page 0 draws a red rectangle at the lower left of a 100x100
    /// page, page 1 a blue rectangle at the upper right.
    fn two_page_pdf() -> Vec<u8> {
        use eikogram_pdf::model::{Document, Object, Value};

        fn page(oid: i64, contents: i64) -> Object {
            Object::indirect(
                Value::Dictionary(vec![
                    (Value::name(b"Type"), Value::name(b"Page")),
                    (Value::name(b"Parent"), Value::Reference { oid: 2, gen: 0 }),
                    (
                        Value::name(b"MediaBox"),
                        Value::Array(vec![
                            Value::Integer(0),
                            Value::Integer(0),
                            Value::Integer(100),
                            Value::Integer(100),
                        ]),
                    ),
                    (Value::name(b"Resources"), Value::Dictionary(vec![])),
                    (
                        Value::name(b"Contents"),
                        Value::Reference {
                            oid: contents,
                            gen: 0,
                        },
                    ),
                ]),
                oid,
                0,
            )
        }

        fn content(oid: i64, bytes: &[u8]) -> Object {
            Object::indirect(
                Value::Stream {
                    dict: vec![],
                    bytes: bytes.to_vec(),
                },
                oid,
                0,
            )
        }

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
                    Value::Array(vec![
                        Value::Reference { oid: 3, gen: 0 },
                        Value::Reference { oid: 4, gen: 0 },
                    ]),
                ),
                (Value::name(b"Count"), Value::Integer(2)),
            ]),
            2,
            0,
        ));
        document.insert(page(3, 5));
        document.insert(page(4, 6));
        document.insert(content(
            5,
            b"1 0 0 rg\n10 10 m 40 10 l 40 40 l 10 40 l h f\n",
        ));
        document.insert(content(
            6,
            b"0 0 1 rg\n60 60 m 90 60 l 90 90 l 60 90 l h f\n",
        ));
        document.trailer = Some(Value::Dictionary(vec![(
            Value::name(b"Root"),
            Value::Reference { oid: 1, gen: 0 },
        )]));
        eikogram_pdf::writer::write(&document).expect("the two-page PDF fixture writes")
    }

    #[test]
    fn convert_page_selects_a_pdf_page_and_refuses_other_sources() {
        let pdf = two_page_pdf();

        // Page 0 equals the default conversion for every source.
        let default_svg = convert(&pdf, "pdf", "svg").expect("pdf -> svg converts");
        let page0 = convert_page(&pdf, "pdf", "svg", 0).expect("page 0 converts");
        assert_eq!(page0, default_svg);
        assert!(page0.bytes.starts_with(b"<?xml"));

        // Page 1 selects the second page's drawing: different content.
        let page1 = convert_page(&pdf, "pdf", "svg", 1).expect("page 1 converts");
        assert!(page1.loss.faithful);
        assert_ne!(page1.bytes, default_svg.bytes);
        let page0_text = std::str::from_utf8(&default_svg.bytes).expect("SVG is UTF-8");
        let page1_text = std::str::from_utf8(&page1.bytes).expect("SVG is UTF-8");
        assert!(page0_text.contains("#FF0000"), "{page0_text}");
        assert!(!page0_text.contains("#0000FF"), "{page0_text}");
        assert!(page1_text.contains("#0000FF"), "{page1_text}");
        assert!(!page1_text.contains("#FF0000"), "{page1_text}");

        // Determinism.
        assert_eq!(
            convert_page(&pdf, "pdf", "svg", 1).expect("page 1 converts again"),
            page1
        );

        // PDF -> PNG page selection composes the raster lane.
        let png0 = convert_page(&pdf, "pdf", "png", 0).expect("page 0 -> png");
        let png1 = convert_page(&pdf, "pdf", "png", 1).expect("page 1 -> png");
        for output in [&png0, &png1] {
            assert!(output.bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        }
        assert_ne!(png0.bytes, png1.bytes);

        // Out-of-range page: loud projection error, no output.
        let error = convert_page(&pdf, "pdf", "svg", 2).expect_err("page 2 is out of range");
        assert_eq!(error.kind(), "projection");
        assert_eq!(error.class_name(), "ProjectionError");
        let body = error.to_json();
        let entries = body["loss"]["entries"]
            .as_array()
            .expect("loss entries is an array");
        assert_eq!(entries.len(), 1, "{body}");
        assert_eq!(entries[0]["code"], "page-out-of-range");
        let detail = entries[0]["detail"].as_str().expect("detail is a string");
        assert!(detail.contains("page 2"), "{detail}");
        assert!(detail.contains("2 page(s)"), "{detail}");

        // Non-PDF page 0 is the default conversion; page > 0 is loud.
        let svg = SIMPLE_SVG.as_bytes();
        let default_emf = convert(svg, "svg", "emf").expect("svg -> emf converts");
        assert_eq!(
            convert_page(svg, "svg", "emf", 0).expect("svg page 0 converts"),
            default_emf
        );
        let error = convert_page(svg, "svg", "emf", 1).expect_err("svg has no page 1");
        assert_eq!(error.kind(), "projection");
        assert_eq!(error.class_name(), "ProjectionError");
        let body = error.to_json();
        let entries = body["loss"]["entries"]
            .as_array()
            .expect("loss entries is an array");
        assert_eq!(entries.len(), 1, "{body}");
        assert_eq!(entries[0]["code"], "page-selection-unsupported");
        assert!(entries[0]["detail"]
            .as_str()
            .is_some_and(|detail| detail.contains("svg")));

        // Unknown format names still map to invalid_format.
        let error = convert_page(svg, "webpx", "emf", 0).expect_err("webpx is not a format");
        assert_eq!(error.kind(), "invalid_format");
        assert_eq!(error.class_name(), "ArgumentError");
    }

    #[test]
    fn conform_on_a_small_pdf_returns_a_diagnostics_v1_report() {
        let pdf = plain_pdf();
        let report = conform(&pdf, "pdf", None).expect("the structural PDF lens runs");
        assert_eq!(report.schema_version, 1);
        assert_eq!(report.profile.id, "structural");
        assert!(report.is_valid());
        assert!(report.diagnostics().is_empty());

        let report = conform(&pdf, "pdf", Some("pdfa4")).expect("the pdfa4 lens runs");
        assert_eq!(report.profile.id, "pdf-a-4");
        assert!(!report.is_valid());
        let codes: Vec<&str> = report
            .diagnostics()
            .iter()
            .map(|diagnostic| diagnostic.code.as_str())
            .collect();
        assert!(codes.contains(&"PDFA4-001"), "{codes:?}");

        let wire: serde_json::Value =
            serde_json::from_str(&report.to_json()).expect("the report is diagnostics-v1 JSON");
        assert_eq!(wire["schema_version"], 1);
        assert!(wire["diagnostics"].is_array());
        assert!(wire["summary"]["errors"].is_number());
    }

    #[test]
    fn conform_on_postscript_returns_a_diagnostics_v1_report() {
        let report = conform(SIMPLE_PS, "ps", None).expect("the PostScript lens runs");
        assert_eq!(report.schema_version, 1);
        assert_eq!(report.producer.name, "eikogram-ps");
        assert_eq!(report.profile.id, "postscript-level-3");
        assert!(report.is_valid());
        assert!(report.diagnostics().is_empty());

        let report = conform(SIMPLE_PS, "ps", Some("postscript-level-1"))
            .expect("the named PostScript profile runs");
        assert_eq!(report.profile.id, "postscript-level-1");
        assert!(report.is_valid());

        let level3 = b"%!PS-Adobe-3.0\n0 0 moveto shfill\n";
        let report = conform(level3, "ps", Some("postscript-level-1"))
            .expect("the named PostScript profile runs");
        assert!(!report.is_valid());
        let diagnostic = report.diagnostics().first().expect("one finding");
        assert_eq!(diagnostic.code, "level");
        assert_eq!(
            diagnostic.requirement_id,
            "postscript.level.operator-available"
        );

        let grammar = conform(b")", "ps", None).expect("grammar failures are report findings");
        assert!(!grammar.is_valid());
        assert_eq!(grammar.diagnostics()[0].code, "grammar");
        assert_eq!(
            grammar.diagnostics()[0].requirement_id,
            "postscript.grammar.syntax"
        );

        let unknown = conform(SIMPLE_PS, "ps", Some("postscript-level-4"))
            .expect_err("postscript-level-4 is not a PostScript profile");
        assert_eq!(unknown.kind(), "unknown_profile");
        assert_eq!(unknown.class_name(), "UnknownProfile");
        assert_eq!(unknown.to_json()["format"], "ps");
        assert_eq!(unknown.to_json()["profile"], "postscript-level-4");

        let wire: serde_json::Value =
            serde_json::from_str(&report.to_json()).expect("the report is diagnostics-v1 JSON");
        assert_eq!(wire["schema_version"], 1);
        assert!(wire["diagnostics"].is_array());
    }

    #[test]
    fn conform_on_svg_returns_a_diagnostics_v1_report() {
        let report = conform(SIMPLE_SVG.as_bytes(), "svg", None).expect("the SVG lens runs");
        assert_eq!(report.schema_version, 1);
        assert_eq!(report.producer.name, "eikogram-svg");
        assert_eq!(report.profile.id, "svg_2_secure_static");
        assert!(report.is_valid());
        assert!(report.diagnostics().is_empty());

        let alias = conform(SIMPLE_SVG.as_bytes(), "svg", Some("svg-secure-static"))
            .expect("the SVG profile alias runs");
        assert_eq!(alias, report);

        let scripted = "<svg xmlns=\"http://www.w3.org/2000/svg\"><script>alert(1)</script></svg>";
        let report = conform(scripted.as_bytes(), "svg", None).expect("the SVG lens runs");
        assert!(!report.is_valid());
        let diagnostic = report.diagnostics().first().expect("one finding");
        assert_eq!(diagnostic.requirement_id, "svg2.secure_static.script");

        let unknown = conform(SIMPLE_SVG.as_bytes(), "svg", Some("svg3-secure"))
            .expect_err("svg3-secure is not an SVG profile");
        assert_eq!(unknown.kind(), "unknown_profile");
        assert_eq!(unknown.class_name(), "UnknownProfile");
        assert_eq!(unknown.to_json()["format"], "svg");
        assert_eq!(unknown.to_json()["profile"], "svg3-secure");
    }

    #[test]
    fn conform_on_png_returns_a_diagnostics_v1_report() {
        let (png, _) = claricle::convert(
            SIMPLE_SVG.as_bytes(),
            claricle::Format::Svg,
            claricle::Format::Png,
        )
        .expect("svg -> png converts");
        let report = conform(&png, "png", None).expect("the PNG lens runs");
        assert_eq!(report.schema_version, 1);
        assert_eq!(report.producer.name, "claricle");
        assert_eq!(report.profile.id, "png-1.2");
        assert!(report.is_valid());
        assert!(report.diagnostics().is_empty());

        for alias in ["png", "png-1.2", "png1"] {
            let named = conform(&png, "png", Some(alias)).expect("the PNG profile alias runs");
            assert_eq!(named, report, "{alias}");
        }

        // A corrupted IHDR CRC is a report finding: byte 29 is the first
        // CRC byte of the IHDR chunk that starts at offset 8.
        let mut corrupt = png.clone();
        corrupt[29] ^= 0xff;
        let report = conform(&corrupt, "png", None).expect("the PNG lens runs on a bad CRC");
        assert!(!report.is_valid());
        let diagnostic = report.diagnostics().first().expect("one finding");
        assert_eq!(diagnostic.requirement_id, "png.IHDR.crc");
        assert_eq!(diagnostic.code, "integrity");

        let unknown = conform(&png, "png", Some("not-a-profile"))
            .expect_err("not-a-profile is not a PNG profile");
        assert_eq!(unknown.kind(), "unknown_profile");
        assert_eq!(unknown.class_name(), "UnknownProfile");
        assert_eq!(unknown.to_json()["format"], "png");
        assert_eq!(unknown.to_json()["profile"], "not-a-profile");
    }

    #[test]
    fn conform_on_emf_returns_a_diagnostics_v1_report() {
        let (emf, _) = claricle::convert(
            SIMPLE_SVG.as_bytes(),
            claricle::Format::Svg,
            claricle::Format::Emf,
        )
        .expect("svg -> emf converts");
        let report = conform(&emf, "emf", None).expect("the EMF lens runs");
        assert_eq!(report.schema_version, 1);
        assert_eq!(report.producer.name, "claricle");
        assert_eq!(report.profile.id, "emf");
        // The hub writer writes the producer's zero Bytes placeholder; the
        // structural profile flags it and the tolerant profile warns.
        assert!(!report.is_valid());
        assert_eq!(report.diagnostics()[0].requirement_id, "emf.header.bytes");
        let tolerant =
            conform(&emf, "emf", Some("emf-tolerant")).expect("the tolerant profile runs");
        assert_eq!(tolerant.profile.id, "emf-tolerant");
        assert!(tolerant.is_valid());
        assert_eq!(tolerant.diagnostics()[0].severity, Severity::Warning);
        let strict = conform(&emf, "emf", Some("emf-strict")).expect("the strict profile runs");
        assert_eq!(strict.profile.id, "emf-strict");
        assert!(!strict.is_valid());

        // A bad RecordSignature is a report finding, never a decode error.
        let mut corrupt = emf.clone();
        corrupt[40] ^= 0xff;
        let report = conform(&corrupt, "emf", None).expect("the EMF lens runs on a bad signature");
        assert!(!report.is_valid());
        assert_eq!(
            report.diagnostics()[0].requirement_id,
            "emf.header.signature"
        );

        let unknown = conform(&emf, "emf", Some("not-a-profile"))
            .expect_err("not-a-profile is not an EMF profile");
        assert_eq!(unknown.kind(), "unknown_profile");
        assert_eq!(unknown.class_name(), "UnknownProfile");
        assert_eq!(unknown.to_json()["format"], "emf");
        assert_eq!(unknown.to_json()["profile"], "not-a-profile");
    }

    #[test]
    fn conform_errors_map_to_lens_kinds_and_classes() {
        // A format with no Rust conform lens.
        let lens = conform(b"anything", "wmf", None).expect_err("wmf has no Rust lens");
        assert_eq!(lens.kind(), "no_conform_lens");
        assert_eq!(lens.class_name(), "NoConformLens");
        let body = lens.to_json();
        assert_eq!(body["class"], "NoConformLens");
        assert_eq!(body["format"], "wmf");

        // An undefined profile for a lens-backed format.
        let profile = conform(&plain_pdf(), "pdf", Some("not-a-profile"))
            .expect_err("an unknown profile is rejected");
        assert_eq!(profile.kind(), "unknown_profile");
        assert_eq!(profile.class_name(), "UnknownProfile");
        let body = profile.to_json();
        assert_eq!(body["class"], "UnknownProfile");
        assert_eq!(body["format"], "pdf");
        assert_eq!(body["profile"], "not-a-profile");

        // Unparseable bytes fail as a decode error.
        let decode = conform(b"not a pdf", "pdf", None).expect_err("garbage PDF input fails");
        assert_eq!(decode.kind(), "decode");
        assert_eq!(decode.class_name(), "DecodeError");
        assert_eq!(decode.to_json()["format"], "pdf");
    }

    #[test]
    fn repair_svg_generates_a_viewbox_and_reports_the_fix() {
        let output = repair(SIMPLE_SVG.as_bytes(), "svg").expect("svg repairs");
        assert!(output.changed);
        assert_eq!(
            output
                .fixes
                .iter()
                .map(|fix| fix.code.as_str())
                .collect::<Vec<_>>(),
            ["viewbox_generation"]
        );
        let text = std::str::from_utf8(&output.bytes).expect("repaired SVG is UTF-8");
        assert!(text.contains("viewBox=\"0 0 16 16\""), "{text}");
        let wire = serde_json::to_value(&output.fixes).expect("fixes serialize");
        assert_eq!(wire[0]["code"], "viewbox_generation");
        assert_eq!(wire[0]["details"]["remediation"], "ViewboxRemediation");
        assert_eq!(
            wire[0]["details"]["targets"],
            serde_json::json!(["viewbox_required"])
        );
        assert!(wire[0]["message"].is_string());
    }

    #[test]
    fn repair_svg_noop_returns_the_input_bytes() {
        let input = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"16\" height=\"16\" \
viewBox=\"0 0 16 16\"><rect width=\"16\" height=\"16\"/></svg>";
        let output = repair(input.as_bytes(), "svg").expect("no-op repairs");
        assert!(!output.changed);
        assert!(output.fixes.is_empty());
        assert_eq!(output.bytes, input.as_bytes());
    }

    #[test]
    fn repair_svg_applies_the_prepass_fixes() {
        let input = "<svg width=\"10\" height=\"10\" viewBox=\"0 0 10 10\">\
<text>a\u{0001}b</text></svg>";
        let output = repair(input.as_bytes(), "svg").expect("pre-pass repairs");
        assert!(output.changed);
        assert_eq!(
            output
                .fixes
                .iter()
                .map(|fix| fix.code.as_str())
                .collect::<Vec<_>>(),
            [
                "svg.illegal_character_removed",
                "svg.namespace_declaration_added"
            ]
        );
        let text = std::str::from_utf8(&output.bytes).expect("repaired SVG is UTF-8");
        assert!(
            text.contains("xmlns=\"http://www.w3.org/2000/svg\""),
            "{text}"
        );
        assert!(text.contains("<text>ab</text>"), "{text}");
        assert!(!text.contains('\u{0001}'));
    }

    #[test]
    fn repair_errors_map_to_no_repair_decode_and_invalid_format() {
        let no_repair = repair(&plain_pdf(), "pdf").expect_err("pdf has no repair");
        assert_eq!(no_repair.kind(), "no_repair");
        assert_eq!(no_repair.class_name(), "NoRepair");
        let body = no_repair.to_json();
        assert_eq!(body["class"], "NoRepair");
        assert_eq!(body["kind"], "no_repair");
        assert_eq!(body["format"], "pdf");

        let decode = repair(
            b"<svg xmlns=\"http://www.w3.org/2000/svg\"><rect></svg>",
            "svg",
        )
        .expect_err("malformed SVG fails to decode");
        assert_eq!(decode.kind(), "decode");
        assert_eq!(decode.class_name(), "DecodeError");
        let body = decode.to_json();
        assert_eq!(body["class"], "DecodeError");
        assert_eq!(body["format"], "svg");
        assert!(body["detail"].is_string());

        let invalid = repair(b"<svg/>", "webpx").expect_err("webpx is not a hub format");
        assert_eq!(invalid.kind(), "invalid_format");
        assert_eq!(invalid.class_name(), "ArgumentError");
        assert_eq!(invalid.to_json()["input"], "webpx");
    }
}
