//! # claricle-mcp — the claricle hub as a Model Context Protocol server
//!
//! `claricle-mcp` exposes the [`claricle`] hub over MCP's stdio transport:
//! newline-delimited JSON-RPC 2.0 messages on stdin/stdout
//! ([`server::serve`]). It is a thin, typed layer over the hub crate's
//! public API and adds no conversion logic of its own.
//!
//! ## Tools
//!
//! | tool | arguments | result |
//! |------|-----------|--------|
//! | `claricle_formats` | none | `{ formats, conversion_matrix }` |
//! | `claricle_supports` | `{ from, to }` | `{ supported }` |
//! | `claricle_convert` | `{ bytes_base64, from, to, page?, options? }` | `{ bytes_base64, loss: { faithful, entries: [{ code, detail }] } }` |
//! | `claricle_conform` | `{ bytes_base64, format, profile? }` | diagnostics-v1 report JSON |
//!
//! Format names (`svg`, `emf`, `cgm`, `pdf`, `ps`, `wmf`, `png`, `dib`,
//! `jpeg`, `webp`, `tiff`, `gif`, `bmp`, `avif`, `jxl`, `heic`, `psd`, `pnm`,
//! `tga`, `qoi`, `dds`, `qr`) are matched case-insensitively; `wmf` has both
//! playback and a writer. `claricle_convert` accepts an optional zero-based
//! `page` (multi-page PDF selection) and an optional `options` object
//! (`claricle::ConvertOptions`: `resize`, `color`, `tracing`, `background`).
//! File bytes travel as standard base64 ([`base64`]).
//!
//! ## Protocol surface
//!
//! * methods: `initialize`, `notifications/initialized` (notification),
//!   `ping`, `tools/list`, `tools/call`;
//! * protocol versions: `2024-11-05`, `2025-03-26` (default) and
//!   `2025-06-18` are echoed back; another requested version answers the
//!   server default `2025-03-26`;
//! * capabilities: `tools` (no resources, prompts, logging or sampling);
//! * errors: unknown method answers JSON-RPC `-32601`, invalid params and
//!   unknown tools answer `-32602`, unparseable lines answer `-32700`;
//!   malformed base64, unknown format names and hub conversion/conformance
//!   failures answer an `isError: true` tool result whose
//!   `structuredContent` carries stable `kind`, `class` and `message` (plus
//!   the variant's fields).
//!
//! ## Crate layout
//!
//! * [`tools`] — tool definitions, argument validation, hub calls and the
//!   structured error model (the `kind`/`class` names match
//!   `claricle-wasm` and claricle-ffi).
//! * [`server`] — JSON-RPC message dispatch and the stdio loop.
//! * [`base64`] — RFC 4648 standard base64 for `bytes_base64`.
//! * the `claricle-mcp` binary (`src/main.rs`) — runs [`server::serve`] on
//!   process stdin/stdout.

pub mod base64;
pub mod server;
pub mod tools;
