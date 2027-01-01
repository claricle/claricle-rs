//! wasm-bindgen exports for JavaScript.
//!
//! Every export is a thin conversion around [`crate::api`]: the pure-Rust
//! logic is unit-tested natively in that module, and these wrappers map its
//! results to plain JS values and its failures to JS `Error`s with
//! structured properties.

use wasm_bindgen::prelude::*;

use crate::api::{self, ConvertOutput, WasmError};

/// Sets a property on a JS object. The objects created here are never
/// frozen, so setting a property cannot fail in practice.
fn set(object: &js_sys::Object, key: &str, value: &JsValue) -> Result<(), JsValue> {
    js_sys::Reflect::set(object, &JsValue::from_str(key), value).map(|_| ())
}

/// Converts a loss view to the JS object `{ faithful, entries }` through its
/// JSON serialization.
fn loss_to_js(loss: &api::LossView) -> Result<JsValue, JsValue> {
    let json = serde_json::to_string(loss)
        .map_err(|error| JsValue::from(js_sys::Error::new(&error.to_string())))?;
    js_sys::JSON::parse(&json)
}

/// Maps a [`WasmError`] to a JS `Error` whose `name` is the error class and
/// whose `kind` plus the variant's fields (`from`, `to`, `format`, `detail`,
/// `loss`, `profile`, `input`, `class`) are own properties.
fn error_to_js(error: WasmError) -> JsValue {
    let js_error = js_sys::Error::new(&error.to_string());
    let target: &JsValue = js_error.as_ref();
    let _ = js_sys::Reflect::set(
        target,
        &JsValue::from_str("name"),
        &JsValue::from_str(error.class_name()),
    );
    if let serde_json::Value::Object(body) = error.to_json() {
        for (key, value) in body {
            if key == "message" {
                continue;
            }
            if let Ok(json) = serde_json::to_string(&value) {
                if let Ok(js_value) = js_sys::JSON::parse(&json) {
                    let _ = js_sys::Reflect::set(target, &JsValue::from_str(&key), &js_value);
                }
            }
        }
    }
    js_error.into()
}

/// The JS object for a successful conversion: `{ bytes: Uint8Array, loss:
/// { faithful, entries: [{ code, detail }] } }`.
fn convert_output_to_js(output: ConvertOutput) -> Result<JsValue, JsValue> {
    let object = js_sys::Object::new();
    let bytes = js_sys::Uint8Array::from(output.bytes.as_slice());
    set(&object, "bytes", &bytes.into())?;
    set(&object, "loss", &loss_to_js(&output.loss)?)?;
    Ok(object.into())
}

/// Converts `bytes` from format `from` to format `to`.
///
/// Returns `{ bytes: Uint8Array, loss: { faithful: boolean, entries: [{ code,
/// detail }] } }`. Throws a JS `Error` on failure (`err.kind`: `unsupported`,
/// `decode`, `projection`, `serialize`, `invalid_format`; `err.name` is the
/// matching class, e.g. `UnsupportedConversion`, `DecodeError`,
/// `ProjectionError`). `convertWithOptions(bytes, from, to, options)` and
/// `convertPageWithOptions(bytes, from, to, page, options)` add the
/// optional `ConvertOptions` object (resize, colour management, tracing
/// preset/mode, rasterization background).
#[wasm_bindgen]
pub fn convert(bytes: &[u8], from: &str, to: &str) -> Result<JsValue, JsValue> {
    api::convert(bytes, from, to)
        .map_err(error_to_js)
        .and_then(convert_output_to_js)
}

/// Converts the selected page of a multi-page source (`page` is a zero-based
/// page index) from format `from` to format `to`.
///
/// Returns `{ bytes: Uint8Array, loss: { faithful: boolean, entries: [{ code,
/// detail }] } }`, the same shape as `convert`. `page = 0` converts exactly
/// as `convert`; a PDF source selects the page at `page` and composes the
/// same target lanes. A non-PDF source with `page > 0` throws a JS `Error`
/// (`err.kind = "projection"`, `err.name = "ProjectionError"`) whose
/// `err.loss` carries the `page-selection-unsupported` entry; a PDF page
/// index past the last page throws the same `ProjectionError` with the
/// `page-out-of-range` entry and no output bytes.
///
/// # Errors
///
/// Throws a JS `Error` for an unknown format name, an unsupported pair, a
/// decode failure, a projection failure (including page selection errors) or
/// a serializer failure.
#[wasm_bindgen(js_name = convertPage)]
pub fn convert_page(bytes: &[u8], from: &str, to: &str, page: usize) -> Result<JsValue, JsValue> {
    api::convert_page(bytes, from, to, page)
        .map_err(error_to_js)
        .and_then(convert_output_to_js)
}

/// Parses the optional JS `options` argument (a plain object or
/// `undefined`/`null`) into the hub's `ConvertOptions`.
fn parse_options(options: JsValue) -> Result<claricle::ConvertOptions, WasmError> {
    if options.is_undefined() || options.is_null() {
        return Ok(claricle::ConvertOptions::default());
    }
    let json = js_sys::JSON::stringify(&options).map_err(|error| {
        WasmError::Hub(claricle::Error::InvalidOption {
            detail: format!("options could not be serialized: {error:?}"),
        })
    })?;
    let text = json.as_string().unwrap_or_default();
    serde_json::from_str::<claricle::ConvertOptions>(&text).map_err(|error| {
        WasmError::Hub(claricle::Error::InvalidOption {
            detail: format!("invalid options object: {error}"),
        })
    })
}

/// Converts `bytes` from format `from` to format `to` with an optional
/// options object (the hub's `ConvertOptions`).
///
/// `options` is a plain JS object (or `undefined`/`null` for the default
/// conversion, which equals `convert`):
/// `{ resize?: { width?, height?, scale?, method? }, color?: { intent?,
/// black_point_compensation?, target? }, tracing?: { preset?, mode?, ... },
/// background?: [r, g, b, a] }`. Returns the same `{ bytes, loss }` shape
/// as `convert`. An invalid option value throws a JS `Error` with
/// `err.kind = "invalid_option"`, `err.name = "ArgumentError"` and the
/// `err.detail` message.
///
/// # Errors
///
/// Throws a JS `Error` for an unknown format name or option, an unsupported
/// pair, a decode failure, a projection failure or a serializer failure.
#[wasm_bindgen(js_name = convertWithOptions)]
pub fn convert_with_options(
    bytes: &[u8],
    from: &str,
    to: &str,
    options: JsValue,
) -> Result<JsValue, JsValue> {
    let options = parse_options(options).map_err(error_to_js)?;
    api::convert_with_options(bytes, from, to, &options)
        .map_err(error_to_js)
        .and_then(convert_output_to_js)
}

/// Converts the selected page (`page` is a zero-based page index) of a
/// multi-page source with an optional options object (the hub's
/// `ConvertOptions`), the option-carrying form of `convertPage`.
///
/// Returns the same `{ bytes, loss }` shape; `page = 0` equals
/// `convertWithOptions`. Page selection errors keep their mapping
/// (`page-out-of-range`, `page-selection-unsupported`); an invalid option
/// value throws `err.kind = "invalid_option"` with `err.name =
/// "ArgumentError"`.
///
/// # Errors
///
/// Throws a JS `Error` for an unknown format name or option, an unsupported
/// pair, a decode failure, a projection failure (including page selection
/// errors) or a serializer failure.
#[wasm_bindgen(js_name = convertPageWithOptions)]
pub fn convert_page_with_options(
    bytes: &[u8],
    from: &str,
    to: &str,
    page: usize,
    options: JsValue,
) -> Result<JsValue, JsValue> {
    let options = parse_options(options).map_err(error_to_js)?;
    api::convert_page_with_options(bytes, from, to, page, &options)
        .map_err(error_to_js)
        .and_then(convert_output_to_js)
}

/// Whether the hub converts format `from` to format `to`.
///
/// Throws a JS `Error` when either format name is unknown (`err.kind` =
/// `invalid_format`).
///
/// # Errors
///
/// Throws a JS `Error` for an unknown format name.
#[wasm_bindgen]
pub fn supports(from: &str, to: &str) -> Result<bool, JsValue> {
    api::supports(from, to).map_err(error_to_js)
}

/// The hub's format names in canonical order:
/// `["svg", "emf", "cgm", "pdf", "ps", "wmf", "png", "dib", "jpeg", "webp",
/// "tiff", "gif", "bmp", "avif", "jxl", "heic", "psd", "pnm", "tga", "qoi",
/// "dds", "qr"]`.
#[wasm_bindgen]
pub fn formats() -> Vec<String> {
    api::formats().into_iter().map(str::to_string).collect()
}

/// Runs the conformance lens for format `format` (`profile` optional; the
/// lens's default profile when omitted/undefined) and returns the
/// diagnostics-v1 report as a JS object.
///
/// Lenses: `pdf` (profiles `pdfa4`, `pdfua2`, `wtpdf`; default `structural`),
/// `cgm` (`webcgm21`), `ps` (`postscript-level-1`, `postscript-level-2`,
/// `postscript-level-3`; default from the source's `%%LanguageLevel`), `svg`
/// (`svg_2_secure_static`, alias `svg-secure-static`; default
/// `svg_2_secure_static`), `png` (`png`, aliases `png-1.2` and `png1`;
/// default `png`; report profile id `png-1.2`) and `emf` (`emf` (default,
/// structural), `emf-strict`, `emf-tolerant`; report profile id equal to
/// the resolved profile name).
///
/// Throws a JS `Error` on failure (`err.kind`: `no_conform_lens`,
/// `unknown_profile`, `decode`, `invalid_format`; `err.name` is the matching
/// class, e.g. `NoConformLens`, `UnknownProfile`, `DecodeError`).
///
/// # Errors
///
/// Throws a JS `Error` for an unknown format/profile or unparseable input.
#[wasm_bindgen]
pub fn conform(bytes: &[u8], format: &str, profile: Option<String>) -> Result<JsValue, JsValue> {
    let report = api::conform(bytes, format, profile.as_deref()).map_err(error_to_js)?;
    js_sys::JSON::parse(&report.to_json())
}

/// The JS object for a deterministic repair: `{ bytes: Uint8Array, fixes:
/// [{ code, message, details }], changed: boolean }`.
fn repair_output_to_js(output: api::RepairOutput) -> Result<JsValue, JsValue> {
    let object = js_sys::Object::new();
    let bytes = js_sys::Uint8Array::from(output.bytes.as_slice());
    set(&object, "bytes", &bytes.into())?;
    let fixes_json = serde_json::to_string(&output.fixes)
        .map_err(|error| JsValue::from(js_sys::Error::new(&error.to_string())))?;
    let fixes = js_sys::JSON::parse(&fixes_json)?;
    set(&object, "fixes", &fixes)?;
    set(&object, "changed", &JsValue::from_bool(output.changed))?;
    Ok(object.into())
}

/// Deterministically repairs `bytes` as `format` (`svg` only).
///
/// Returns `{ bytes: Uint8Array, fixes: [{ code, message, details }],
/// changed: boolean }`. A no-op repair returns the input bytes verbatim
/// (`changed: false`, `fixes: []`). Throws a JS `Error` on failure
/// (`err.kind`: `no_repair`, `decode`, `invalid_format`; `err.name` is the
/// matching class, e.g. `NoRepair`, `DecodeError`, `ArgumentError`).
///
/// # Errors
///
/// Throws a JS `Error` for an unknown format name, a non-SVG format, or
/// malformed SVG input.
#[wasm_bindgen]
pub fn repair(bytes: &[u8], format: &str) -> Result<JsValue, JsValue> {
    api::repair(bytes, format)
        .map_err(error_to_js)
        .and_then(repair_output_to_js)
}
