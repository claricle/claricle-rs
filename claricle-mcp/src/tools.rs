//! The MCP tool surface over the claricle hub: tool definitions, argument
//! validation, hub calls and structured error mapping.
//!
//! Every tool is a thin, typed wrapper around the hub crate's public API
//! ([`claricle::supports`], [`claricle::convert`], [`claricle::convert_page`],
//! [`claricle::convert_page_with_options`] and its [`claricle::ConvertOptions`],
//! [`claricle::conform`] and [`claricle::Format`]). The tools never touch the
//! transport: [`call_tool`]
//! takes the JSON `arguments` object of a `tools/call` request and returns
//! the JSON result body (or a [`CallError`] the server maps to either a
//! JSON-RPC invalid-params error or an `isError` tool result).

use claricle::{Format, LossReport};
use serde::Serialize;
use serde_json::{json, Map, Value};

/// The hub's formats in canonical order (the order [`claricle_formats`]
/// answers in).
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

/// The hub's format names in canonical order: `["svg", "emf", "cgm", "pdf",
/// "ps", "wmf", "png", "dib", "jpeg", "webp", "tiff", "gif", "bmp", "avif",
/// "jxl", "heic", "psd", "pnm", "tga", "qoi", "dds", "qr"]`.
#[must_use]
pub fn format_names() -> Vec<&'static str> {
    FORMATS.iter().map(|format| format.name()).collect()
}

/// Resolves a format name (`svg`, `emf`, `cgm`, `pdf`, `ps`, `wmf`, `png`,
/// `dib`, `jpeg`, `webp`, `tiff`, `gif`, `bmp`, `avif`, `jxl`, `heic`, `psd`,
/// `pnm`, `tga`, `qoi`, `dds`, `qr`) to its hub [`Format`]. Matching ignores
/// surrounding whitespace and case.
///
/// # Errors
///
/// Returns [`ToolError::InvalidFormat`] for a name that is not a hub format.
pub fn parse_format(name: &str) -> Result<Format, ToolError> {
    let normalized = name.trim().to_ascii_lowercase();
    FORMATS
        .iter()
        .copied()
        .find(|format| format.name() == normalized)
        .ok_or_else(|| ToolError::InvalidFormat {
            input: name.to_string(),
        })
}

/// One recorded loss as the tool result carries it: `{ code, detail }`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LossEntryView {
    /// The stable machine-readable loss code.
    pub code: String,
    /// The human-readable loss detail.
    pub detail: String,
}

/// The loss report as the tool result carries it: `{ faithful, entries }`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LossView {
    /// Whether the conversion lost nothing (then `entries` is empty).
    pub faithful: bool,
    /// The recorded losses, in projection order.
    pub entries: Vec<LossEntryView>,
}

impl LossView {
    /// Views a hub [`LossReport`] as the tool-facing shape.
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

/// A tool definition as `tools/list` advertises it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Tool {
    /// The tool's stable name (`claricle_convert`, ...).
    pub name: &'static str,
    /// What the tool does, for the agent.
    pub description: &'static str,
    /// The JSON Schema of the tool's `arguments` object.
    #[serde(rename = "inputSchema")]
    pub input_schema: Value,
}

/// The tools this server exposes, in `tools/list` order.
#[must_use]
pub fn definitions() -> Vec<Tool> {
    vec![
        Tool {
            name: "claricle_formats",
            description:
                "List the claricle hub's formats (svg, emf, cgm, pdf, ps, wmf, png, dib, jpeg, \
                          webp, tiff, gif, bmp, avif, jxl, heic, psd, pnm, tga, qoi, dds, qr) \
                          and the supported conversion matrix: for each source format, which \
                          target formats the hub converts it to.",
            input_schema: json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
        },
        Tool {
            name: "claricle_supports",
            description: "Report whether the claricle hub supports converting from one format to \
                          another. Same-format pairs answer false.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "from": {
                        "type": "string",
                        "description": "Source format name: svg, emf, cgm, pdf, ps, wmf, png, dib, jpeg, webp, tiff, gif, bmp, avif, jxl, heic, psd, pnm, tga, qoi, dds or qr (case-insensitive)."
                    },
                    "to": {
                        "type": "string",
                        "description": "Target format name: svg, emf, cgm, pdf, ps, wmf, png, dib, jpeg, webp, tiff, gif, bmp, avif, jxl, heic, psd, pnm, tga, qoi, dds or qr (case-insensitive)."
                    }
                },
                "required": ["from", "to"],
                "additionalProperties": false
            }),
        },
        Tool {
            name: "claricle_convert",
            description: "Convert bytes from one claricle format to another through the hub's \
                          super-models (Eikogram Drawing, Eikopixel Surface, Eikomatrix Symbol). \
                          Returns the converted bytes as standard base64 and the loss report \
                          (faithful, or loud with loss entries). An optional zero-based `page` \
                          selects a page from a multi-page PDF source (default 0, the same \
                          conversion as omitting `page`); page selection on a non-PDF source or \
                          a page past the PDF's last page answers a projection error. An \
                          optional `options` object (ConvertOptions) requests additive \
                          processing: pixel-surface `resize` (eikopixel::resample), `color` \
                          management (eikopixel-cms), raster -> vector `tracing` options \
                          (eikogram::TracingOptions), and a rasterization `background` colour \
                          for vector -> raster conversions. Omitting `options` (or passing {}) \
                          is the default conversion.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "bytes_base64": {
                        "type": "string",
                        "description": "Input file bytes, standard base64 (RFC 4648, with or without padding)."
                    },
                    "from": {
                        "type": "string",
                        "description": "Source format name: svg, emf, cgm, pdf, ps, wmf, png, dib, jpeg, webp, tiff, gif, bmp, avif, jxl, heic, psd, pnm, tga, qoi, dds or qr (case-insensitive)."
                    },
                    "to": {
                        "type": "string",
                        "description": "Target format name: svg, emf, cgm, pdf, ps, wmf, png, dib, jpeg, webp, tiff, gif, bmp, avif, jxl, heic, psd, pnm, tga, qoi, dds or qr (case-insensitive)."
                    },
                    "page": {
                        "type": "integer",
                        "minimum": 0,
                        "description": "Optional zero-based page index for a multi-page PDF source (default 0). Page 0 converts exactly as omitting page; a non-zero page on a non-PDF source or an index past the PDF's last page answers a projection error (loss code page-selection-unsupported or page-out-of-range)."
                    },
                    "options": {
                        "type": "object",
                        "description": "Optional additive ConvertOptions. Omitting options (or {}) is the default conversion. resize/color apply to the pixel surface of raster lanes, tracing to the raster -> vector lane, background to vector -> raster rasterization; options for a stage a pair does not pass through are validated then ignored.",
                        "properties": {
                            "resize": {
                                "type": "object",
                                "description": "Resize the pixel surface with eikopixel::resample before the target projection. Give scale or width/height (not both); width or height alone preserves the aspect ratio.",
                                "properties": {
                                    "width": {"type": "integer", "minimum": 1},
                                    "height": {"type": "integer", "minimum": 1},
                                    "scale": {"type": "number", "exclusiveMinimum": 0},
                                    "method": {
                                        "type": "string",
                                        "enum": ["nearest", "bilinear", "bicubic", "bicubic-smoother", "bicubic-sharper", "bicubic-automatic", "lanczos3", "preserve-details"],
                                        "default": "bicubic"
                                    }
                                },
                                "additionalProperties": false
                            },
                            "color": {
                                "type": "object",
                                "description": "Colour-manage the pixel surface with eikopixel-cms (SurfaceCmsExt) before the target projection.",
                                "properties": {
                                    "intent": {
                                        "type": "string",
                                        "enum": ["perceptual", "relative", "saturation", "absolute"],
                                        "default": "relative"
                                    },
                                    "black_point_compensation": {"type": "boolean", "default": false},
                                    "target": {
                                        "type": "string",
                                        "description": "Destination profile: srgb (default, converting to sRGB RGB-8) or a built-in eikopixel-cms profile id such as display-p3, adobe-rgb-compat, prophoto-compat, rec2020 or coated-cmyk."
                                    }
                                },
                                "additionalProperties": false
                            },
                            "tracing": {
                                "type": "object",
                                "description": "Raster -> vector tracing options mapped onto eikogram::TracingOptions. A preset applies a built-in TracingPreset's option set first; explicit fields override it.",
                                "properties": {
                                    "preset": {
                                        "type": "string",
                                        "description": "Built-in preset id or display name: exact, auto-color, high-fidelity-photo, low-fidelity-photo, three-colors, six-colors, sixteen-colors, shades-of-gray, black-and-white-logo, sketched-art, silhouettes, line-art, technical-drawing, outline, flat-logo."
                                    },
                                    "mode": {
                                        "type": "string",
                                        "enum": ["exact", "black-and-white", "grayscale", "color"]
                                    },
                                    "alpha_threshold": {"type": "integer", "minimum": 0, "maximum": 255},
                                    "simplify_tolerance": {"type": "number", "minimum": 0},
                                    "max_colors": {"type": "integer", "minimum": 1},
                                    "min_region_area": {"type": "integer", "minimum": 0},
                                    "colors": {"type": "integer", "minimum": 2, "maximum": 256},
                                    "color_detail": {"type": "number", "minimum": 0, "maximum": 100},
                                    "threshold": {"type": "integer", "minimum": 0, "maximum": 255},
                                    "noise": {"type": "integer", "minimum": 0},
                                    "paths": {"type": "number", "minimum": 0, "maximum": 100},
                                    "corners": {"type": "number", "minimum": 0, "maximum": 100},
                                    "snap_curves_to_lines": {"type": "boolean"},
                                    "shapes": {"type": "boolean"},
                                    "strokes": {"type": "boolean"},
                                    "fills": {"type": "boolean"},
                                    "stroke_width": {"type": "number", "minimum": 0},
                                    "ignore_white": {"type": "boolean"}
                                },
                                "additionalProperties": false
                            },
                            "background": {
                                "type": "array",
                                "description": "Straight-alpha RGBA-8 background colour behind the rasterized drawing for vector -> raster conversions (default transparent).",
                                "items": {"type": "integer", "minimum": 0, "maximum": 255},
                                "minItems": 4,
                                "maxItems": 4
                            }
                        },
                        "additionalProperties": false
                    }
                },
                "required": ["bytes_base64", "from", "to"],
                "additionalProperties": false
            }),
        },
        Tool {
            name: "claricle_conform",
            description:
                "Run the Rust conformance lens for a format and return the diagnostics-v1 \
                          report. Formats with a lens: pdf (profiles pdfa4, pdfua2, wtpdf; default \
                          structural), cgm (profile webcgm21), ps (profiles postscript-level-1, \
                          postscript-level-2, postscript-level-3; default from the source's \
                          %%LanguageLevel), svg (profiles svg_2_secure_static, alias \
                          svg-secure-static; default svg_2_secure_static), png (profiles png, \
                          aliases png-1.2 and png1; default png; report profile id png-1.2) and \
                          emf (profiles emf (default, structural), emf-strict, emf-tolerant; \
                          report profile id equal to the resolved profile name). \
                          Other formats answer a no_conform_lens error, never a fake pass.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "bytes_base64": {
                        "type": "string",
                        "description": "Input file bytes, standard base64 (RFC 4648, with or without padding)."
                    },
                    "format": {
                        "type": "string",
                        "description": "Format name: pdf, cgm, ps, svg, emf, wmf, png, dib, jpeg, webp, tiff, gif, bmp, avif, jxl, heic, psd, pnm, tga, qoi, dds or qr (case-insensitive)."
                    },
                    "profile": {
                        "type": "string",
                        "description": "Optional conformance profile name; omit to run the lens's default profile."
                    }
                },
                "required": ["bytes_base64", "format"],
                "additionalProperties": false
            }),
        },
        Tool {
            name: "claricle_repair",
            description:
                "Deterministically repair an SVG and return the repaired bytes as standard \
                          base64, the applied fixes ({ code, message, details }) in application \
                          order, and whether the bytes changed. Fixes: remove XML 1.0 illegal \
                          characters (svg.illegal_character_removed), drop leading whitespace \
                          before an XML declaration (svg.xml_declaration_position), add a missing \
                          or empty root SVG namespace declaration (svg.namespace_declaration_added), \
                          remove lucid namespace attributes and declarations (lucid_namespace_fix), \
                          remove external CSS references (remove_external_css), promote style \
                          properties to attributes (style_promotion), remove enable-background \
                          (enable_background_removal), strip Inkscape namespace attributes and \
                          declarations (inkscape_namespace_removal), and generate or repair the \
                          root viewBox (viewbox_generation). A no-op repair returns the input \
                          bytes verbatim. Only svg is supported; other formats answer a no_repair \
                          error, and malformed SVG answers a decode error.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "bytes_base64": {
                        "type": "string",
                        "description": "Input file bytes, standard base64 (RFC 4648, with or without padding)."
                    },
                    "format": {
                        "type": "string",
                        "description": "Format name: svg is supported for repair; any other hub format answers no_repair."
                    }
                },
                "required": ["bytes_base64", "format"],
                "additionalProperties": false
            }),
        },
    ]
}

/// A tool-level failure, reported to the agent as an `isError` tool result
/// whose structured content carries stable `kind`, `class` and `message`
/// (plus the variant's own fields).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolError {
    /// A hub conversion or conformance failure.
    Hub(claricle::Error),
    /// A format name that does not name a hub format.
    InvalidFormat {
        /// The name as the caller supplied it.
        input: String,
    },
    /// `bytes_base64` is not valid standard base64.
    InvalidBase64 {
        /// Why the base64 decoding failed.
        detail: String,
    },
    /// A report could not be rendered as JSON (never expected in practice).
    Internal {
        /// What failed.
        detail: String,
    },
}

impl ToolError {
    /// Stable machine-readable kind: `unsupported`, `decode`, `projection`,
    /// `serialize`, `invalid_option`, `no_conform_lens`, `unknown_profile`,
    /// `no_repair`, `invalid_format`, `invalid_base64` or `internal`.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            ToolError::Hub(claricle::Error::Unsupported { .. }) => "unsupported",
            ToolError::Hub(claricle::Error::Decode { .. }) => "decode",
            ToolError::Hub(claricle::Error::Projection { .. }) => "projection",
            ToolError::Hub(claricle::Error::Serialize { .. }) => "serialize",
            ToolError::Hub(claricle::Error::InvalidOption { .. }) => "invalid_option",
            ToolError::Hub(claricle::Error::NoConformLens { .. }) => "no_conform_lens",
            ToolError::Hub(claricle::Error::UnknownProfile { .. }) => "unknown_profile",
            ToolError::Hub(claricle::Error::NoRepair { .. }) => "no_repair",
            ToolError::Hub(claricle::Error::Image { .. }) => "image",
            ToolError::Hub(claricle::Error::C2paUnsupportedFormat { .. }) => {
                "c2pa_unsupported_format"
            }
            ToolError::Hub(claricle::Error::NoC2paManifest { .. }) => "no_c2pa_manifest",
            ToolError::Hub(claricle::Error::C2paMalformed { .. }) => "c2pa_malformed",
            ToolError::Hub(claricle::Error::C2paHashMismatch { .. }) => "c2pa_hash_mismatch",
            ToolError::InvalidFormat { .. } => "invalid_format",
            ToolError::InvalidBase64 { .. } => "invalid_base64",
            ToolError::Internal { .. } => "internal",
        }
    }

    /// The JSON error `class`, matching the claricle-ffi/wasm error-body
    /// classes: `UnsupportedConversion`, `DecodeError`, `ProjectionError`,
    /// `SerializeError`, `NoConformLens`, `UnknownProfile`, `NoRepair` (and
    /// `ArgumentError` for `InvalidOption`),
    /// `C2paUnsupportedFormat`, `NoC2paManifest`, `C2paMalformed`,
    /// `C2paHashMismatch`, `ArgumentError` or `InternalError`.
    #[must_use]
    pub fn class_name(&self) -> &'static str {
        match self {
            ToolError::Hub(claricle::Error::Unsupported { .. }) => "UnsupportedConversion",
            ToolError::Hub(claricle::Error::Decode { .. }) => "DecodeError",
            ToolError::Hub(claricle::Error::Projection { .. }) => "ProjectionError",
            ToolError::Hub(claricle::Error::Serialize { .. }) => "SerializeError",
            ToolError::Hub(claricle::Error::InvalidOption { .. }) => "ArgumentError",
            ToolError::Hub(claricle::Error::NoConformLens { .. }) => "NoConformLens",
            ToolError::Hub(claricle::Error::UnknownProfile { .. }) => "UnknownProfile",
            ToolError::Hub(claricle::Error::NoRepair { .. }) => "NoRepair",
            ToolError::Hub(claricle::Error::Image { .. }) => "ImageError",
            ToolError::Hub(claricle::Error::C2paUnsupportedFormat { .. }) => {
                "C2paUnsupportedFormat"
            }
            ToolError::Hub(claricle::Error::NoC2paManifest { .. }) => "NoC2paManifest",
            ToolError::Hub(claricle::Error::C2paMalformed { .. }) => "C2paMalformed",
            ToolError::Hub(claricle::Error::C2paHashMismatch { .. }) => "C2paHashMismatch",
            ToolError::InvalidFormat { .. } => "ArgumentError",
            ToolError::InvalidBase64 { .. } => "ArgumentError",
            ToolError::Internal { .. } => "InternalError",
        }
    }

    /// The structured error body: `class`, `kind`, `message`, and the
    /// variant's own fields — `from`/`to` for unsupported pairs,
    /// `format`/`detail` for decode and serialize failures, `loss` (the
    /// [`LossView`] object) for a projection failure, `format` for a missing
    /// lens or missing repair, `format`/`profile` for an unknown profile,
    /// `input` for an unknown format name, `detail` for invalid base64 or an
    /// internal error.
    #[must_use]
    pub fn to_json(&self) -> Value {
        let mut body = Map::new();
        body.insert("class".into(), self.class_name().into());
        body.insert("kind".into(), self.kind().into());
        body.insert("message".into(), self.to_string().into());
        match self {
            ToolError::Hub(claricle::Error::Unsupported { from, to }) => {
                body.insert("from".into(), from.name().into());
                body.insert("to".into(), to.name().into());
            }
            ToolError::Hub(claricle::Error::Decode { format, detail })
            | ToolError::Hub(claricle::Error::Serialize { format, detail }) => {
                body.insert("format".into(), format.name().into());
                body.insert("detail".into(), detail.clone().into());
            }
            ToolError::Hub(claricle::Error::Projection { loss }) => {
                body.insert("loss".into(), loss_view_json(loss));
            }
            ToolError::Hub(claricle::Error::InvalidOption { detail }) => {
                body.insert("detail".into(), detail.clone().into());
            }
            ToolError::Hub(claricle::Error::NoConformLens { format }) => {
                body.insert("format".into(), format.name().into());
            }
            ToolError::Hub(claricle::Error::UnknownProfile { format, profile }) => {
                body.insert("format".into(), format.name().into());
                body.insert("profile".into(), profile.clone().into());
            }
            ToolError::Hub(claricle::Error::NoRepair { format }) => {
                body.insert("format".into(), format.name().into());
            }
            ToolError::Hub(claricle::Error::Image { detail }) => {
                body.insert("detail".into(), detail.clone().into());
            }
            ToolError::Hub(claricle::Error::C2paUnsupportedFormat { format }) => {
                body.insert("format".into(), format.name().into());
            }
            ToolError::Hub(claricle::Error::NoC2paManifest { format }) => {
                body.insert("format".into(), format.name().into());
            }
            ToolError::Hub(claricle::Error::C2paMalformed { format, detail }) => {
                body.insert("format".into(), format.name().into());
                body.insert("detail".into(), detail.clone().into());
            }
            ToolError::Hub(claricle::Error::C2paHashMismatch {
                format,
                expected,
                actual,
            }) => {
                body.insert("format".into(), format.name().into());
                body.insert("expected".into(), expected.clone().into());
                body.insert("actual".into(), actual.clone().into());
            }
            ToolError::InvalidFormat { input } => {
                body.insert("input".into(), input.clone().into());
            }
            ToolError::InvalidBase64 { detail } | ToolError::Internal { detail } => {
                body.insert("detail".into(), detail.clone().into());
            }
        }
        Value::Object(body)
    }
}

fn loss_view_json(loss: &LossReport) -> Value {
    serde_json::to_value(LossView::from_report(loss)).unwrap_or_else(|error| {
        json!({
            "faithful": loss.is_faithful(),
            "entries": [],
            "serialization_error": error.to_string(),
        })
    })
}

impl std::fmt::Display for ToolError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ToolError::Hub(error) => error.fmt(formatter),
            ToolError::InvalidFormat { input } => write!(
                formatter,
                "unknown format `{input}`; known formats: {}",
                format_names().join(", ")
            ),
            ToolError::InvalidBase64 { detail } => {
                write!(formatter, "invalid base64 in `bytes_base64`: {detail}")
            }
            ToolError::Internal { detail } => write!(formatter, "internal error: {detail}"),
        }
    }
}

impl std::error::Error for ToolError {}

impl From<claricle::Error> for ToolError {
    fn from(error: claricle::Error) -> Self {
        ToolError::Hub(error)
    }
}

/// A `tools/call` failure: either a protocol-level error (unknown tool or
/// invalid arguments, mapped to JSON-RPC `-32602`) or a tool-level
/// [`ToolError`] (mapped to an `isError` tool result with structured
/// content).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CallError {
    /// The tool name is not one this server exposes.
    UnknownTool(String),
    /// The `arguments` object is missing a required argument, carries an
    /// unknown argument, or has a value of the wrong JSON type.
    InvalidParams(String),
    /// The tool ran and failed (hub error or invalid domain value).
    Tool(ToolError),
}

impl From<ToolError> for CallError {
    fn from(error: ToolError) -> Self {
        CallError::Tool(error)
    }
}

impl From<claricle::Error> for CallError {
    fn from(error: claricle::Error) -> Self {
        CallError::Tool(ToolError::Hub(error))
    }
}

/// Calls the named tool with its JSON `arguments` value and returns the
/// result body (the value placed in the tool result's `structuredContent`).
///
/// # Errors
///
/// Returns [`CallError::UnknownTool`] for a tool this server does not
/// expose, [`CallError::InvalidParams`] for an `arguments` value that is
/// not an object, has an unknown key, is missing a required key or has a
/// value of the wrong JSON type, and [`CallError::Tool`] for a hub or
/// domain failure.
pub fn call_tool(name: &str, arguments: &Value) -> Result<Value, CallError> {
    let empty = Map::new();
    let arguments = match arguments {
        Value::Object(map) => map,
        Value::Null => &empty,
        _ => {
            return Err(CallError::InvalidParams(
                "arguments must be a JSON object".into(),
            ))
        }
    };
    match name {
        "claricle_formats" => {
            check_arguments(arguments, &[])?;
            Ok(formats_payload())
        }
        "claricle_supports" => {
            check_arguments(arguments, &["from", "to"])?;
            let from = parse_format(required_string(arguments, "from")?)?;
            let to = parse_format(required_string(arguments, "to")?)?;
            Ok(json!({ "supported": claricle::supports(from, to) }))
        }
        "claricle_convert" => {
            check_arguments(
                arguments,
                &["bytes_base64", "from", "to", "page", "options"],
            )?;
            let bytes = decode_bytes_argument(arguments)?;
            let from = parse_format(required_string(arguments, "from")?)?;
            let to = parse_format(required_string(arguments, "to")?)?;
            let page = optional_page(arguments, "page")?;
            let options = optional_options(arguments)?;
            let (converted, loss) =
                claricle::convert_page_with_options(&bytes, from, to, page, &options)?;
            Ok(json!({
                "bytes_base64": crate::base64::encode(&converted),
                "loss": LossView::from_report(&loss),
            }))
        }
        "claricle_conform" => {
            check_arguments(arguments, &["bytes_base64", "format", "profile"])?;
            let bytes = decode_bytes_argument(arguments)?;
            let format = parse_format(required_string(arguments, "format")?)?;
            let profile = optional_string(arguments, "profile")?;
            let report = claricle::conform(&bytes, format, profile)?;
            let value = serde_json::from_str(&report.to_json()).map_err(|error| {
                CallError::Tool(ToolError::Internal {
                    detail: format!("cannot render the diagnostics-v1 report as JSON: {error}"),
                })
            })?;
            Ok(value)
        }
        "claricle_repair" => {
            check_arguments(arguments, &["bytes_base64", "format"])?;
            let bytes = decode_bytes_argument(arguments)?;
            let format = parse_format(required_string(arguments, "format")?)?;
            let outcome = claricle::repair(&bytes, format)?;
            Ok(json!({
                "bytes_base64": crate::base64::encode(&outcome.bytes),
                "fixes": outcome.fixes,
                "changed": outcome.changed,
            }))
        }
        _ => Err(CallError::UnknownTool(name.to_string())),
    }
}

/// The `claricle_formats` result: the format catalog plus the full
/// `claricle::supports` matrix.
fn formats_payload() -> Value {
    let formats: Vec<Value> = FORMATS
        .iter()
        .map(|format| {
            let kind = if format.is_vector() {
                "vector"
            } else if format.is_raster() {
                "raster"
            } else {
                "matrix"
            };
            json!({
                "name": format.name(),
                "kind": kind,
                "conform_lens": format.has_conform_lens(),
            })
        })
        .collect();
    let mut matrix = Map::new();
    for from in FORMATS {
        let mut row = Map::new();
        for to in FORMATS {
            row.insert(
                to.name().to_string(),
                Value::Bool(claricle::supports(from, to)),
            );
        }
        matrix.insert(from.name().to_string(), Value::Object(row));
    }
    json!({
        "formats": formats,
        "conversion_matrix": matrix,
    })
}

fn check_arguments(arguments: &Map<String, Value>, allowed: &[&str]) -> Result<(), CallError> {
    for key in arguments.keys() {
        if !allowed.contains(&key.as_str()) {
            let allowed_list = if allowed.is_empty() {
                "none".to_string()
            } else {
                allowed.join(", ")
            };
            return Err(CallError::InvalidParams(format!(
                "unknown argument `{key}`; allowed arguments: {allowed_list}"
            )));
        }
    }
    Ok(())
}

fn required_string<'a>(arguments: &'a Map<String, Value>, key: &str) -> Result<&'a str, CallError> {
    match arguments.get(key) {
        None => Err(CallError::InvalidParams(format!(
            "missing required argument `{key}`"
        ))),
        Some(Value::String(value)) => Ok(value),
        Some(_) => Err(CallError::InvalidParams(format!(
            "argument `{key}` must be a string"
        ))),
    }
}

fn optional_string<'a>(
    arguments: &'a Map<String, Value>,
    key: &str,
) -> Result<Option<&'a str>, CallError> {
    match arguments.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => Ok(Some(value)),
        Some(_) => Err(CallError::InvalidParams(format!(
            "argument `{key}` must be a string"
        ))),
    }
}

fn decode_bytes_argument(arguments: &Map<String, Value>) -> Result<Vec<u8>, CallError> {
    let encoded = required_string(arguments, "bytes_base64")?;
    crate::base64::decode(encoded).map_err(|error| {
        CallError::Tool(ToolError::InvalidBase64 {
            detail: error.to_string(),
        })
    })
}

/// Reads the optional `options` argument: a [`claricle::ConvertOptions`] JSON
/// object, defaulting to the unset options when omitted or null.
fn optional_options(arguments: &Map<String, Value>) -> Result<claricle::ConvertOptions, CallError> {
    match arguments.get("options") {
        None | Some(Value::Null) => Ok(claricle::ConvertOptions::default()),
        Some(value @ Value::Object(_)) => serde_json::from_value(value.clone()).map_err(|error| {
            CallError::InvalidParams(format!("argument `options` is invalid: {error}"))
        }),
        Some(_) => Err(CallError::InvalidParams(
            "argument `options` must be an object".into(),
        )),
    }
}

/// Reads the optional `page` page-index argument: a zero-based non-negative
/// JSON integer, defaulting to 0 when omitted or null.
fn optional_page(arguments: &Map<String, Value>, key: &str) -> Result<usize, CallError> {
    match arguments.get(key) {
        None | Some(Value::Null) => Ok(0),
        Some(Value::Number(number)) => number
            .as_u64()
            .and_then(|value| usize::try_from(value).ok())
            .ok_or_else(|| {
                CallError::InvalidParams(format!("argument `{key}` must be a non-negative integer"))
            }),
        Some(_) => Err(CallError::InvalidParams(format!(
            "argument `{key}` must be a non-negative integer"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn definitions_cover_the_hub_tools() {
        let names: Vec<&str> = definitions().iter().map(|tool| tool.name).collect();
        assert_eq!(
            names,
            [
                "claricle_formats",
                "claricle_supports",
                "claricle_convert",
                "claricle_conform",
                "claricle_repair"
            ]
        );
        for tool in definitions() {
            assert_eq!(tool.input_schema["type"], "object", "{}", tool.name);
            assert!(!tool.description.is_empty(), "{}", tool.name);
        }
    }

    #[test]
    fn format_names_are_the_hub_formats() {
        assert_eq!(
            format_names(),
            [
                "svg", "emf", "cgm", "pdf", "ps", "wmf", "png", "dib", "jpeg", "webp", "tiff",
                "gif", "bmp", "avif", "jxl", "heic", "psd", "pnm", "tga", "qoi", "dds", "qr"
            ]
        );
        assert_eq!(
            parse_format(" SVG ").expect("case-insensitive"),
            Format::Svg
        );
        assert_eq!(parse_format("WMF").expect("case-insensitive"), Format::Wmf);
        assert_eq!(
            parse_format("JPEG").expect("case-insensitive"),
            Format::Jpeg
        );
        assert_eq!(parse_format("bmp").expect("case-insensitive"), Format::Bmp);
        assert_eq!(
            parse_format("AVIF").expect("case-insensitive"),
            Format::Avif
        );
        assert_eq!(parse_format("jxl").expect("case-insensitive"), Format::Jxl);
        assert_eq!(
            parse_format("Heic").expect("case-insensitive"),
            Format::Heic
        );
        assert_eq!(parse_format("PSD").expect("case-insensitive"), Format::Psd);
        assert_eq!(parse_format("PNM").expect("case-insensitive"), Format::Pnm);
        assert_eq!(parse_format("tga").expect("case-insensitive"), Format::Tga);
        assert_eq!(parse_format("Qoi").expect("case-insensitive"), Format::Qoi);
        assert_eq!(parse_format("DDS").expect("case-insensitive"), Format::Dds);
        let error = parse_format("webpx").expect_err("webpx is not a hub format");
        assert_eq!(error.kind(), "invalid_format");
        assert_eq!(error.class_name(), "ArgumentError");
        assert_eq!(error.to_json()["input"], "webpx");
    }

    #[test]
    fn formats_payload_lists_the_supports_matrix() {
        let payload =
            call_tool("claricle_formats", &json!({})).expect("formats takes no arguments");
        let matrix = &payload["conversion_matrix"];
        assert_eq!(matrix["svg"]["emf"], true);
        assert_eq!(matrix["svg"]["png"], true);
        assert_eq!(matrix["png"]["dib"], true);
        assert_eq!(matrix["qr"]["svg"], true);
        assert_eq!(matrix["svg"]["svg"], false);
        assert_eq!(matrix["png"]["svg"], true);
        assert_eq!(matrix["dib"]["pdf"], true);
        assert_eq!(matrix["wmf"]["svg"], true);
        assert_eq!(matrix["wmf"]["png"], true);
        assert_eq!(matrix["svg"]["wmf"], true);
        assert_eq!(matrix["qr"]["wmf"], true);
        assert_eq!(matrix["png"]["jpeg"], true);
        assert_eq!(matrix["jpeg"]["png"], true);
        assert_eq!(matrix["svg"]["bmp"], true);
        assert_eq!(matrix["webp"]["tiff"], true);
        assert_eq!(matrix["gif"]["qr"], true);
        assert_eq!(matrix["qr"]["jpeg"], true);
        assert_eq!(matrix["jpeg"]["jpeg"], false);
        assert_eq!(matrix["jpeg"]["wmf"], true);
        assert_eq!(matrix["bmp"]["wmf"], true);
        assert_eq!(matrix["png"]["avif"], true);
        assert_eq!(matrix["avif"]["png"], true);
        assert_eq!(matrix["svg"]["jxl"], true);
        assert_eq!(matrix["jxl"]["heic"], true);
        assert_eq!(matrix["heic"]["qr"], true);
        assert_eq!(matrix["qr"]["avif"], true);
        assert_eq!(matrix["avif"]["avif"], false);
        assert_eq!(matrix["jxl"]["wmf"], true);
        assert_eq!(matrix["heic"]["wmf"], true);
        assert_eq!(matrix["psd"]["png"], true);
        assert_eq!(matrix["png"]["psd"], true);
        assert_eq!(matrix["psd"]["svg"], true);
        assert_eq!(matrix["svg"]["psd"], true);
        assert_eq!(matrix["psd"]["qr"], true);
        assert_eq!(matrix["qr"]["psd"], true);
        assert_eq!(matrix["psd"]["psd"], false);
        assert_eq!(matrix["psd"]["wmf"], true);
        assert_eq!(matrix["wmf"]["psd"], true);
        assert_eq!(matrix["wmf"]["wmf"], false);
        assert_eq!(matrix["pnm"]["png"], true);
        assert_eq!(matrix["png"]["tga"], true);
        assert_eq!(matrix["qoi"]["dds"], true);
        assert_eq!(matrix["svg"]["pnm"], true);
        assert_eq!(matrix["tga"]["qr"], true);
        assert_eq!(matrix["qr"]["qoi"], true);
        assert_eq!(matrix["dds"]["dds"], false);
        let names: Vec<&str> = payload["formats"]
            .as_array()
            .expect("formats is an array")
            .iter()
            .map(|format| format["name"].as_str().expect("format names are strings"))
            .collect();
        assert_eq!(names, format_names());
        let formats = payload["formats"].as_array().expect("formats is an array");
        let pdf = formats
            .iter()
            .find(|format| format["name"] == "pdf")
            .expect("pdf is listed");
        assert_eq!(pdf["kind"], "vector");
        assert_eq!(pdf["conform_lens"], true);
        let ps = formats
            .iter()
            .find(|format| format["name"] == "ps")
            .expect("ps is listed");
        assert_eq!(ps["kind"], "vector");
        assert_eq!(ps["conform_lens"], true);
        let wmf = formats
            .iter()
            .find(|format| format["name"] == "wmf")
            .expect("wmf is listed");
        assert_eq!(wmf["kind"], "vector");
        assert_eq!(wmf["conform_lens"], false);
        let svg = formats
            .iter()
            .find(|format| format["name"] == "svg")
            .expect("svg is listed");
        assert_eq!(svg["kind"], "vector");
        assert_eq!(svg["conform_lens"], true);
        let png = formats
            .iter()
            .find(|format| format["name"] == "png")
            .expect("png is listed");
        assert_eq!(png["kind"], "raster");
        assert_eq!(png["conform_lens"], true);
        let emf = formats
            .iter()
            .find(|format| format["name"] == "emf")
            .expect("emf is listed");
        assert_eq!(emf["kind"], "vector");
        assert_eq!(emf["conform_lens"], true);
        let qr = formats
            .iter()
            .find(|format| format["name"] == "qr")
            .expect("qr is listed");
        assert_eq!(qr["kind"], "matrix");
        let jpeg = formats
            .iter()
            .find(|format| format["name"] == "jpeg")
            .expect("jpeg is listed");
        assert_eq!(jpeg["kind"], "raster");
        assert_eq!(jpeg["conform_lens"], false);
        let bmp = formats
            .iter()
            .find(|format| format["name"] == "bmp")
            .expect("bmp is listed");
        assert_eq!(bmp["kind"], "raster");
        assert_eq!(bmp["conform_lens"], false);
        for name in ["avif", "jxl", "heic", "psd", "pnm", "tga", "qoi", "dds"] {
            let format = formats
                .iter()
                .find(|format| format["name"] == name)
                .unwrap_or_else(|| panic!("{name} is listed"));
            assert_eq!(format["kind"], "raster", "{name} kind");
            assert_eq!(format["conform_lens"], false, "{name} conform_lens");
        }
    }

    #[test]
    fn argument_validation_rejects_missing_unknown_and_mistyped_arguments() {
        assert_eq!(
            call_tool("claricle_supports", &json!({"from": "svg"})),
            Err(CallError::InvalidParams(
                "missing required argument `to`".into()
            ))
        );
        assert_eq!(
            call_tool("claricle_supports", &json!({"from": 1, "to": "emf"})),
            Err(CallError::InvalidParams(
                "argument `from` must be a string".into()
            ))
        );
        assert_eq!(
            call_tool(
                "claricle_supports",
                &json!({"from": "svg", "to": "emf", "extra": true})
            ),
            Err(CallError::InvalidParams(
                "unknown argument `extra`; allowed arguments: from, to".into()
            ))
        );
        assert_eq!(
            call_tool("claricle_formats", &json!({"x": 1})),
            Err(CallError::InvalidParams(
                "unknown argument `x`; allowed arguments: none".into()
            ))
        );
        assert_eq!(
            call_tool("claricle_formats", &json!([])),
            Err(CallError::InvalidParams(
                "arguments must be a JSON object".into()
            ))
        );
        assert_eq!(
            call_tool(
                "claricle_conform",
                &json!({"bytes_base64": "AA==", "format": "pdf", "profile": 3})
            ),
            Err(CallError::InvalidParams(
                "argument `profile` must be a string".into()
            ))
        );
    }

    #[test]
    fn convert_schema_documents_the_optional_page_argument() {
        let convert = definitions()
            .into_iter()
            .find(|tool| tool.name == "claricle_convert")
            .expect("claricle_convert is defined");
        assert_eq!(
            convert.input_schema["properties"]["page"]["type"],
            "integer"
        );
        assert_eq!(convert.input_schema["properties"]["page"]["minimum"], 0);
        assert_eq!(
            convert.input_schema["required"],
            json!(["bytes_base64", "from", "to"])
        );
        assert!(convert.description.contains("`page`"));
        assert!(convert.input_schema["properties"]["page"]["description"]
            .as_str()
            .is_some_and(|description| description.contains("zero-based")));
    }

    #[test]
    fn page_argument_must_be_a_non_negative_integer() {
        for bad in [
            json!(-1),
            json!(-20),
            json!(1.5),
            json!("1"),
            json!(true),
            json!([1]),
            json!({"index": 1}),
        ] {
            let error = call_tool(
                "claricle_convert",
                &json!({
                    "bytes_base64": "AA==",
                    "from": "pdf",
                    "to": "svg",
                    "page": bad
                }),
            )
            .expect_err("a non-integer page is rejected");
            assert_eq!(
                error,
                CallError::InvalidParams("argument `page` must be a non-negative integer".into()),
                "page = {bad}"
            );
        }
    }

    #[test]
    fn unknown_tool_is_a_call_error() {
        assert_eq!(
            call_tool("claricle_nope", &json!({})),
            Err(CallError::UnknownTool("claricle_nope".into()))
        );
    }

    #[test]
    fn malformed_base64_is_a_structured_tool_error() {
        let error = call_tool(
            "claricle_convert",
            &json!({"bytes_base64": "not base64!!!", "from": "svg", "to": "emf"}),
        )
        .expect_err("malformed base64 fails");
        let CallError::Tool(error) = error else {
            panic!("expected a tool error, got {error:?}");
        };
        assert_eq!(error.kind(), "invalid_base64");
        assert_eq!(error.class_name(), "ArgumentError");
        let body = error.to_json();
        assert_eq!(body["class"], "ArgumentError");
        assert_eq!(body["kind"], "invalid_base64");
        assert!(body["message"]
            .as_str()
            .expect("message is a string")
            .contains("base64"));
        assert!(body["detail"].is_string());
    }

    #[test]
    fn conform_profile_null_is_the_default_profile() {
        // Without a profile the CGM lens rejects garbage as a decode error,
        // not a profile/type error: `profile: null` means "omit".
        let garbage = crate::base64::encode(b"not a cgm at all");
        let error = call_tool(
            "claricle_conform",
            &json!({"bytes_base64": garbage, "format": "cgm", "profile": null}),
        )
        .expect_err("garbage CGM input fails to decode");
        let CallError::Tool(error) = error else {
            panic!("expected a tool error, got {error:?}");
        };
        assert_eq!(error.kind(), "decode");
    }

    #[test]
    fn conform_on_svg_runs_the_secure_static_lens() {
        let clean = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\">\
<rect width=\"10\" height=\"10\"/></svg>";
        let report = call_tool(
            "claricle_conform",
            &json!({"bytes_base64": crate::base64::encode(clean.as_bytes()), "format": "svg"}),
        )
        .expect("the SVG lens runs");
        assert_eq!(report["profile"]["id"], "svg_2_secure_static");
        assert_eq!(report["valid"], true);

        let scripted = "<svg xmlns=\"http://www.w3.org/2000/svg\"><script>alert(1)</script></svg>";
        let report = call_tool(
            "claricle_conform",
            &json!({
                "bytes_base64": crate::base64::encode(scripted.as_bytes()),
                "format": "svg",
                "profile": "svg-secure-static"
            }),
        )
        .expect("the SVG lens runs with the alias");
        assert_eq!(report["profile"]["id"], "svg_2_secure_static");
        assert_eq!(report["valid"], false);
        assert_eq!(
            report["diagnostics"][0]["requirement_id"],
            "svg2.secure_static.script"
        );
    }

    #[test]
    fn conform_on_png_runs_the_png_lens() {
        // A real PNG with valid framing and CRCs: converted from a simple
        // SVG rectangle through the hub.
        let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"2\" height=\"2\">\
<rect width=\"2\" height=\"2\" fill=\"#ff0000\"/></svg>";
        let (png, _) = claricle::convert(svg.as_bytes(), Format::Svg, Format::Png)
            .expect("svg -> png converts");
        let report = call_tool(
            "claricle_conform",
            &json!({"bytes_base64": crate::base64::encode(&png), "format": "png"}),
        )
        .expect("the PNG lens runs");
        assert_eq!(report["producer"]["name"], "claricle");
        assert_eq!(report["profile"]["id"], "png-1.2");
        assert_eq!(report["valid"], true);
        assert_eq!(report["diagnostics"], json!([]));

        let alias = call_tool(
            "claricle_conform",
            &json!({
                "bytes_base64": crate::base64::encode(&png),
                "format": "png",
                "profile": "png1"
            }),
        )
        .expect("the PNG lens runs with an alias");
        assert_eq!(alias["profile"]["id"], "png-1.2");

        let unknown = call_tool(
            "claricle_conform",
            &json!({
                "bytes_base64": crate::base64::encode(&png),
                "format": "png",
                "profile": "not-a-profile"
            }),
        )
        .expect_err("an unknown profile is rejected");
        let CallError::Tool(error) = unknown else {
            panic!("expected a tool error, got {unknown:?}");
        };
        assert_eq!(error.kind(), "unknown_profile");
        assert_eq!(error.class_name(), "UnknownProfile");
    }

    #[test]
    fn convert_schema_and_call_document_the_optional_options_argument() {
        let convert = definitions()
            .into_iter()
            .find(|tool| tool.name == "claricle_convert")
            .expect("claricle_convert is defined");
        let options = &convert.input_schema["properties"]["options"];
        assert_eq!(options["type"], "object");
        assert_eq!(options["additionalProperties"], false);
        assert_eq!(
            options["properties"]["resize"]["properties"]["method"]["type"],
            "string"
        );
        assert_eq!(
            options["properties"]["color"]["properties"]["intent"]["enum"],
            json!(["perceptual", "relative", "saturation", "absolute"])
        );
        assert_eq!(
            options["properties"]["tracing"]["properties"]["mode"]["enum"],
            json!(["exact", "black-and-white", "grayscale", "color"])
        );
        assert_eq!(options["properties"]["background"]["minItems"], 4);
        assert!(convert.description.contains("`options`"));

        let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"16\" height=\"16\">\
<rect width=\"16\" height=\"16\" fill=\"#ff0000\"/></svg>";
        let result = call_tool(
            "claricle_convert",
            &json!({
                "bytes_base64": crate::base64::encode(svg.as_bytes()),
                "from": "svg",
                "to": "png",
                "options": {"resize": {"scale": 2.0}, "background": [255, 255, 255, 255]}
            }),
        )
        .expect("convert with options succeeds");
        let bytes = crate::base64::decode(
            result["bytes_base64"]
                .as_str()
                .expect("bytes_base64 is a string"),
        )
        .expect("PNG output is base64");
        assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        let width = u32::from_be_bytes(bytes[16..20].try_into().expect("IHDR width"));
        let height = u32::from_be_bytes(bytes[20..24].try_into().expect("IHDR height"));
        assert_eq!((width, height), (32, 32));
        assert_eq!(result["loss"]["faithful"], false);
        assert!(result["loss"]["entries"]
            .as_array()
            .expect("loss entries is an array")
            .iter()
            .any(|entry| entry["code"] == "precision_reduced"));

        // Invalid option value: structured invalid_option ArgumentError.
        let error = call_tool(
            "claricle_convert",
            &json!({
                "bytes_base64": crate::base64::encode(svg.as_bytes()),
                "from": "svg",
                "to": "png",
                "options": {"resize": {"scale": 0.0}}
            }),
        )
        .expect_err("invalid scale is refused");
        let CallError::Tool(error) = error else {
            panic!("expected a tool error, got {error:?}");
        };
        assert_eq!(error.kind(), "invalid_option");
        assert_eq!(error.class_name(), "ArgumentError");
        assert!(error.to_json()["detail"].is_string());

        // Unknown option key is an invalid-params error from serde.
        assert!(matches!(
            call_tool(
                "claricle_convert",
                &json!({
                    "bytes_base64": crate::base64::encode(svg.as_bytes()),
                    "from": "svg",
                    "to": "png",
                    "options": {"bogus": true}
                }),
            ),
            Err(CallError::InvalidParams(_))
        ));
        // Non-object options is an invalid-params error.
        assert!(matches!(
            call_tool(
                "claricle_convert",
                &json!({
                    "bytes_base64": crate::base64::encode(svg.as_bytes()),
                    "from": "svg",
                    "to": "png",
                    "options": 5
                }),
            ),
            Err(CallError::InvalidParams(_))
        ));
    }
}
