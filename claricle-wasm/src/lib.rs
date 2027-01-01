//! # claricle-wasm — WebAssembly bindings for the claricle hub
//!
//! wasm-bindgen bindings over the [`claricle`] hub: conversion, capability
//! queries, conformance and deterministic SVG repair, callable from
//! JavaScript.
//!
//! ## JavaScript surface
//!
//! ```js
//! import init, { convert, convertWithOptions, convertPage, convertPageWithOptions, supports, formats, conform, repair } from "./pkg/claricle_wasm.js";
//! await init();
//!
//! formats();                 // ["svg","emf","cgm","pdf","ps","wmf","png","dib","jpeg","webp","tiff","gif","bmp","avif","jxl","heic","psd","pnm","tga","qoi","dds","qr"]
//! supports("svg", "png");    // true
//! const { bytes, loss } = convert(inputBytes, "svg", "png");
//! // bytes: Uint8Array; loss: { faithful, entries: [{ code, detail }] }
//! const resized = convertWithOptions(inputBytes, "svg", "png", { resize: { scale: 2 } });
//! const page = convertPage(multiPagePdfBytes, "pdf", "svg", 1); // zero-based page index
//! const pageScaled = convertPageWithOptions(multiPagePdfBytes, "pdf", "png", 1, { resize: { width: 50 } });
//! const report = conform(pdfBytes, "pdf", "pdfa4"); // diagnostics-v1 report
//! const fixed = repair(svgBytes, "svg");
//! // fixed: { bytes: Uint8Array, fixes: [{ code, message, details }], changed: boolean }
//! ```
//!
//! `convert` accepts a `Uint8Array` (or any `ArrayBufferView`-like byte
//! slice) and returns `{ bytes: Uint8Array, loss: { faithful, entries:
//! [{ code, detail }] } }`. `convertPage(bytes, from, to, page)` is the
//! multi-page source selection form of `convert`: `page` is a zero-based page
//! index (page 0 converts exactly as `convert`), PDF sources select that
//! page, a non-PDF source with `page > 0` throws a `ProjectionError` with
//! `page-selection-unsupported`, and a PDF page index past the last page
//! throws a `ProjectionError` with `page-out-of-range`.
//! `convertWithOptions(bytes, from, to, options)` and
//! `convertPageWithOptions(bytes, from, to, page, options)` accept the same
//! plain options object (`resize`, `color`, `tracing`, `background`; the
//! hub's `ConvertOptions`): omitted `options` converts exactly like
//! `convert` / `convertPage`. `formats` returns
//! the hub's format names in
//! canonical order. `supports(from, to)` answers whether the hub converts
//! that pair. `conform(bytes, format, profile?)` returns the diagnostics-v1
//! report as a plain JS object (the canonical JSON report parsed).
//! `repair(bytes, format)` deterministically repairs SVG bytes and returns
//! `{ bytes: Uint8Array, fixes: [{ code, message, details }], changed:
//! boolean }`; a no-op repair returns the input bytes verbatim.
//!
//! ## Error mapping
//!
//! Failures throw a JS `Error` with a stable `kind`, a `name`/`class`
//! matching the claricle-ffi error classes, and the variant's fields:
//!
//! | `kind` | `name` | extra fields |
//! | ------ | ------ | ------------ |
//! | `unsupported` | `UnsupportedConversion` | `from`, `to` |
//! | `decode` | `DecodeError` | `format`, `detail` |
//! | `projection` | `ProjectionError` | `loss` (`{ faithful, entries }`) |
//! | `serialize` | `SerializeError` | `format`, `detail` |
//! | `invalid_option` | `ArgumentError` | `detail` |
//! | `no_conform_lens` | `NoConformLens` | `format` |
//! | `unknown_profile` | `UnknownProfile` | `format`, `profile` |
//! | `no_repair` | `NoRepair` | `format` |
//! | `invalid_format` | `ArgumentError` | `input` |
//!
//! ## Crate layout
//!
//! [`api`] is the pure-Rust hub surface (native-testable: `cargo test -p
//! claricle-wasm`); [`wasm`] is the wasm-bindgen export layer that maps it
//! onto JS values.

pub mod api;
pub mod wasm;
