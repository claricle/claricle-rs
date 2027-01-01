# claricle-mcp — Model Context Protocol server for the claricle hub

An MCP server over the `claricle` hub crate in this workspace
(`claricle` 0.4.3, `../`): format listing, capability queries, conversion,
conformance and deterministic SVG repair, spoken over MCP's stdio transport
(newline-delimited JSON-RPC 2.0 on stdin/stdout).

The crate is both a library (`claricle_mcp`, with the dispatch functions and
the tool surface) and a binary (`claricle-mcp`, the stdio server).

## Tools

| tool | arguments | result |
|------|-----------|--------|
| `claricle_formats` | none | `{ formats: [{ name, kind, conform_lens }], conversion_matrix: { <from>: { <to>: bool } } }` |
| `claricle_supports` | `{ from, to }` | `{ supported: bool }` |
| `claricle_convert` | `{ bytes_base64, from, to, page?, options? }` | `{ bytes_base64, loss: { faithful, entries: [{ code, detail }] } }` |
| `claricle_conform` | `{ bytes_base64, format, profile? }` | diagnostics-v1 report JSON |
| `claricle_repair` | `{ bytes_base64, format }` | `{ bytes_base64, fixes: [{ code, message, details }], changed: bool }` |

* Format names are `svg`, `emf`, `cgm`, `pdf`, `ps`, `wmf`, `png`, `dib`,
  `jpeg`, `webp`, `tiff`, `gif`, `bmp`, `avif`, `jxl`, `heic`, `psd`, `pnm`,
  `tga`, `qoi`, `dds`, `qr`, matched case-insensitively.
  `wmf` has both playback and a writer: every other format converts to and
  from it (only the same-format pair `wmf -> wmf` is unsupported).
* `bytes_base64` is standard base64 (RFC 4648, with or without padding).
  Converted bytes and loss entries have the same shape as `claricle-wasm`'s
  `convert` result.
* `claricle_convert`'s optional `page` argument is a zero-based page index
  (default 0; a non-negative integer; any other JSON type or a negative
  number is an invalid-params error). `page = 0` returns exactly the default
  conversion; `page > 0` selects that page from a PDF source and composes
  the same vector, raster and QR target lanes. A non-PDF source with
  `page > 0` answers a `projection` error whose loss carries the
  `page-selection-unsupported` entry; a PDF page index past the last page
  answers a `projection` error with the `page-out-of-range` entry (no output
  bytes). Invalid PDF bytes still answer a `decode` error.
* `claricle_convert`'s optional `options` argument is a
  `claricle::ConvertOptions` JSON object (omitted, `null` or `{}` is the
  default conversion):
  * `resize`: `{ width?, height?, scale?, method? }` — resize the pixel
    surface with `eikopixel::resample` (`method`: `nearest`, `bilinear`,
    `bicubic` (default), `bicubic-smoother`, `bicubic-sharper`,
    `bicubic-automatic`, `lanczos3`, `preserve-details`); give `scale` or
    `width`/`height` (`width` or `height` alone preserves the aspect ratio);
  * `color`: `{ intent?, black_point_compensation?, target? }` — colour
    manage the pixel surface with `eikopixel-cms` (`intent`: `perceptual`,
    `relative` (default), `saturation`, `absolute`; `target`: `srgb`
    (default, converts to sRGB RGB-8 via `convert_to_rgb8`) or a built-in
    profile id such as `display-p3`, `adobe-rgb-compat`, `prophoto-compat`,
    `rec2020`, `coated-cmyk`);
  * `tracing`: `{ preset?, mode?, alpha_threshold?, simplify_tolerance?,
    max_colors?, min_region_area?, colors?, color_detail?, threshold?,
    noise?, paths?, corners?, snap_curves_to_lines?, shapes?, strokes?,
    fills?, stroke_width?, ignore_white? }` — raster -> vector tracing
    options mapped onto `eikogram::TracingOptions` (`preset`: `exact`,
    `auto-color`, `high-fidelity-photo`, `low-fidelity-photo`,
    `three-colors`, `six-colors`, `sixteen-colors`, `shades-of-gray`,
    `black-and-white-logo`, `sketched-art`, `silhouettes`, `line-art`,
    `technical-drawing`, `outline`, `flat-logo`; `mode`: `exact`,
    `black-and-white`, `grayscale`, `color`);
  * `background`: `[r, g, b, a]` straight-alpha RGBA-8 background colour
    behind the rasterized drawing for vector -> raster conversions.

  The option reports compose into the `loss` report (for example
  `precision_reduced` from resampling, `profile_missing`/`alpha_dropped`/
  `colorspace_converted` from colour management). An invalid option value
  (zero scale, `scale` with `width`, unknown colour target or tracing
  preset/mode) answers an `invalid_option` `ArgumentError`; an unknown
  option key or non-object `options` is an `-32602` invalid-params error.
* `claricle_conform` runs the format's Rust conformance lens (`pdf`:
  profiles `pdfa4`, `pdfua2`, `wtpdf`, default `structural`; `cgm`:
  `webcgm21`, default; `ps`: profiles `postscript-level-1`,
  `postscript-level-2`, `postscript-level-3`, default from the source's
  `%%LanguageLevel`; `svg`: the SVG 2 secure-static profile
  `svg_2_secure_static` or its alias `svg-secure-static`, default
  `svg_2_secure_static`; `png`: the PNG 1.2 datastream profile `png`,
  aliases `png-1.2` and `png1`, default `png`, report profile id
  `png-1.2`; `emf`: profiles `emf` (default, structural), `emf-strict`
  and `emf-tolerant`, report profile id equal to the resolved profile
  name). A format without a lens answers a `no_conform_lens`
  error — never a fake pass.
* `claricle_repair` deterministically repairs SVG bytes (the only format
  with a repair) and returns the repaired bytes, the fixes applied in
  application order, and whether the bytes changed. Fix codes match the
  Ruby implementation: `svg.illegal_character_removed` (XML 1.0 illegal
  characters removed), `svg.xml_declaration_position` (leading whitespace
  before an XML declaration removed), `svg.namespace_declaration_added`
  (missing or empty root SVG namespace declaration added for a default or
  prefixed `svg` root), `lucid_namespace_fix` (lucid namespace attributes
  and unused declaration removed), `remove_external_css` (external
  stylesheet links, `@import` rules and `style`-attribute `url()`
  references removed), `style_promotion` (promotable style properties
  promoted to attributes), `enable_background_removal` (`enable-background`
  removed), `inkscape_namespace_removal` (Inkscape namespace attributes
  and unused declaration removed), and `viewbox_generation` (a root `svg`
  with `width` and `height` and a missing/empty `viewBox` gets
  `viewBox="0 0 W H"`; a malformed `viewBox` is repaired to its numeric
  values). A no-op repair returns the input bytes verbatim (`changed: false`,
  `fixes: []`). A non-SVG format answers a `no_repair` error and malformed
  SVG answers a `decode` error.

### Error mapping

Protocol errors are JSON-RPC error objects: unknown methods answer `-32601`,
unknown tools and invalid arguments (missing/unknown/mistyped `arguments`
keys) answer `-32602`, and unparseable lines answer `-32700`. The server
loop never stops on bad input.

Tool failures (malformed base64, unknown format names, and the hub's
`Unsupported` / `Decode` / `Projection` / `Serialize` / `InvalidOption` /
`NoConformLens` / `UnknownProfile` / `NoRepair` errors) are `isError: true`
tool results: the error body is in `structuredContent` (and as JSON in the
text content), with the same stable `kind` / `class` names as
`claricle-wasm`. Page-selection failures (out-of-range PDF page,
non-PDF non-zero page) are `projection` errors whose `loss` carries the
`page-out-of-range` or `page-selection-unsupported` entry:

| `kind` | `class` | extra fields |
| ------ | ------- | ------------ |
| `unsupported` | `UnsupportedConversion` | `from`, `to` |
| `decode` | `DecodeError` | `format`, `detail` |
| `projection` | `ProjectionError` | `loss` (`{ faithful, entries }`) |
| `serialize` | `SerializeError` | `format`, `detail` |
| `invalid_option` | `ArgumentError` | `detail` |
| `no_conform_lens` | `NoConformLens` | `format` |
| `unknown_profile` | `UnknownProfile` | `format`, `profile` |
| `no_repair` | `NoRepair` | `format` |
| `invalid_format` | `ArgumentError` | `input` |
| `invalid_base64` | `ArgumentError` | `detail` |

Every error body also carries `message`.

## Build and test

```sh
cargo build -p claricle-mcp --release

# Unit tests (base64, tool surface, protocol dispatch) plus the integration
# suite (real SVG -> EMF, WMF -> SVG and SVG -> WMF, PNG <-> PNM/TGA/QOI/DDS,
# ConvertOptions, PDF, PostScript, SVG, PNG and EMF conform, and a
# spawned-binary stdio session).
cargo test -p claricle-mcp
```

The binary is `target/release/claricle-mcp` (or `target/debug/claricle-mcp`);
`claricle-mcp --version` prints the server name and version,
`claricle-mcp --help` prints usage. With no arguments it serves MCP over
stdio.

## Configure an MCP client

The server speaks MCP's stdio transport and needs no arguments or
environment variables. Point the client's MCP configuration at the absolute
path of the built binary.

### Claude Code

```sh
claude mcp add claricle -- /absolute/path/to/claricle-mcp
```

Or in `.mcp.json`:

```json
{
  "mcpServers": {
    "claricle": {
      "command": "/absolute/path/to/claricle-mcp",
      "args": []
    }
  }
}
```

### Claude Desktop

In `claude_desktop_config.json`:

```json
{
  "mcpServers": {
    "claricle": {
      "command": "/absolute/path/to/claricle-mcp",
      "args": []
    }
  }
}
```

### Cursor

In `.cursor/mcp.json`:

```json
{
  "mcpServers": {
    "claricle": {
      "command": "/absolute/path/to/claricle-mcp",
      "args": []
    }
  }
}
```

### Codex

In `~/.codex/config.toml`:

```toml
[mcp_servers.claricle]
command = "/absolute/path/to/claricle-mcp"
args = []
```

## Protocol

* Methods: `initialize`, `notifications/initialized` (notification, no
  response), `ping`, `tools/list`, `tools/call`.
* Protocol versions: the client's `2024-11-05`, `2025-03-26` or
  `2025-06-18` is echoed back; any other requested version answers the
  server default `2025-03-26`.
* Capabilities: `tools` only (`listChanged: false`); no resources, prompts,
  logging or sampling.
* Framing: one JSON-RPC object per line, no embedded newlines; blank lines
  and notifications produce no output; responses are flushed per line.

## Example request / response

`claricle_convert` of a 16x16 SVG rectangle to EMF:

```json
{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"claricle_convert","arguments":{"bytes_base64":"PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHdpZHRoPSIxNiIgaGVpZ2h0PSIxNiI+PHJlY3Qgd2lkdGg9IjE2IiBoZWlnaHQ9IjE2IiBmaWxsPSIjMDAwMDAwIi8+PC9zdmc+","from":"svg","to":"emf"}}}
```

```json
{"jsonrpc":"2.0","id":1,"result":{"content":[{"type":"text","text":"{\"bytes_base64\":\"AQAAAAAAA...\",\"loss\":{\"faithful\":true,\"entries\":[]}}"}],"structuredContent":{"bytes_base64":"AQAAAAAAA...","loss":{"faithful":true,"entries":[]}},"isError":false}}
```

`claricle_conform` on a PDF with the `pdfa4` profile returns the
diagnostics-v1 report directly as `structuredContent`:

```json
{"jsonrpc":"2.0","id":2,"result":{"content":[{"type":"text","text":"{\"schema_version\":1,...}"}],"structuredContent":{"schema_version":1,"producer":{...},"profile":{"id":"pdf-a-4",...},"valid":false,"summary":{...},"diagnostics":[{"kind":"PDFA4-001",...}]},"isError":false}}
```

A tool failure is `"isError": true` with the structured error body as
`structuredContent` (and JSON in the text content), for example an
unsupported same-format pair:

```json
{"jsonrpc":"2.0","id":3,"result":{"content":[{"type":"text","text":"{\"class\":\"UnsupportedConversion\",\"kind\":\"unsupported\",\"message\":\"conversion svg -> svg is not implemented in the claricle hub (source and target are the same format)\",\"from\":\"svg\",\"to\":\"svg\"}"}],"structuredContent":{"class":"UnsupportedConversion","kind":"unsupported","message":"conversion svg -> svg is not implemented in the claricle hub (source and target are the same format)","from":"svg","to":"svg"},"isError":true}}
```

`tools/list` advertises the five tools with their JSON input schemas; an
MCP client discovers them after `initialize`.

## Crate layout

* `src/tools.rs` — tool definitions, argument validation, hub calls
  (`claricle::supports`, `claricle::convert`, `claricle::convert_page`,
  `claricle::convert_page_with_options` with `claricle::ConvertOptions`,
  `claricle::conform`) and the `ToolError` / `CallError` model.
* `src/server.rs` — JSON-RPC 2.0 / MCP message dispatch (`handle_message`,
  `handle_line`) and the stdio loop (`serve`).
* `src/base64.rs` — RFC 4648 standard base64 for `bytes_base64`.
* `src/main.rs` — the `claricle-mcp` binary.

`publish = false`: the crate ships as a local MCP server binary, not a
crates.io release.
