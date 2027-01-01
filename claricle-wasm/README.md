# claricle — WebAssembly bindings for the claricle hub

wasm-bindgen bindings over the `claricle` hub crate in this workspace
(`claricle` 0.4.4, `../`): conversion, capability queries, conformance and
deterministic SVG repair, callable from JavaScript in Node.js and in the
browser.

## Install

### npm (Node.js)

```sh
npm install claricle
```

The npm package `claricle` (version 0.1.0, matching the crate) ships the
wasm-bindgen `nodejs` build:

* `claricle_wasm.js` — the CommonJS entry (`main`/`module`), with the
  wasm-bindgen glue;
* `claricle_wasm.d.ts` and `claricle_wasm_bg.wasm.d.ts` — TypeScript
  declarations (`types`);
* `claricle_wasm_bg.wasm` — the compiled hub for `wasm32-unknown-unknown`.

The entry loads the `.wasm` from disk synchronously through Node's `fs`, so it
works with `require` and with ES module `import` (no `init()` step):

```js
// CommonJS
const {
  convert, convertWithOptions, convertPage, convertPageWithOptions,
  supports, formats, conform, repair,
} = require("claricle");

// ES modules (Node resolves the CommonJS entry and exposes its named exports)
import {
  convert, convertWithOptions, convertPage, convertPageWithOptions,
  supports, formats, conform, repair,
} from "claricle";
```

```js
formats();                     // ["svg", "emf", "cgm", "pdf", "ps", "wmf", "png", "dib", "jpeg", "webp", "tiff", "gif", "bmp", "avif", "jxl", "heic", "psd", "pnm", "tga", "qoi", "dds", "qr"]
supports("svg", "png");        // true
supports("png", "svg");        // true (raster -> vector tracing through the drawing model)
supports("svg", "wmf");        // true (the hub's WMF writer)
supports("svg", "svg");        // false (same format)

const { bytes, loss } = convert(inputBytes, "svg", "png");
// bytes: Uint8Array
// loss:  { faithful: boolean, entries: [{ code, detail }] }

const scaled = convertWithOptions(inputBytes, "svg", "png", {
  resize: { scale: 2 },
  background: [255, 255, 255, 255],
});
// scaled: { bytes: Uint8Array, loss: { faithful, entries } }
// options (optional, default = convert): resize, color, tracing, background

const second = convertPage(multiPagePdfBytes, "pdf", "svg", 1);
// second.bytes: Uint8Array (the second page of the PDF)
// second.loss:  { faithful: boolean, entries: [{ code, detail }] }

const pagePng = convertPageWithOptions(multiPagePdfBytes, "pdf", "png", 1, {
  resize: { width: 50 },
});
// pagePng: { bytes: Uint8Array, loss: { faithful, entries } }

const report = conform(pdfBytes, "pdf", "pdfa4"); // diagnostics-v1 report object
const structural = conform(pdfBytes, "pdf");      // lens's default profile

const fixed = repair(svgBytes, "svg");
// fixed.bytes:   Uint8Array (repaired bytes; the input bytes verbatim on a no-op)
// fixed.fixes:   [{ code, message, details }] (in application order)
// fixed.changed: boolean
```

`convert`, `convertWithOptions`, `convertPage`, `convertPageWithOptions`,
`supports`, `conform`, `repair` and `formats` take
and return
JavaScript values directly: byte inputs are `Uint8Array`s (a Node `Buffer`
works too) and converted/repaired bytes are returned as a `Uint8Array` — the
wasm API does **not** use base64 (base64 is the `claricle-mcp` server's JSON
transport convention; the wasm bindings pass bytes through `&[u8]` /
`Uint8Array`).

### Browser and bundlers

The npm package's default entry is the Node.js build. For browsers, build the
`web` (ES modules with an explicit `init()`) or `bundler` (webpack/Vite/Rollup
ESM) target from this repository with the build script:

```sh
# Web target: ES module + init(); output in claricle-wasm/pkg-web/
claricle-wasm/scripts/build-npm.sh --target web

# Bundler target: ESM for bundlers; output in claricle-wasm/pkg-bundler/
claricle-wasm/scripts/build-npm.sh --target bundler
```

`web` target (no bundler; `init()` fetches `claricle_wasm_bg.wasm` next to the
JS module — serve it with `application/wasm`):

```js
import init, { convert, convertWithOptions, convertPage, convertPageWithOptions, supports, formats, conform, repair } from "./pkg-web/claricle_wasm.js";

await init();

formats();                          // ["svg", "emf", "cgm", "pdf", "ps", "wmf", "png", "dib", "jpeg", "webp", "tiff", "gif", "bmp", "avif", "jxl", "heic", "psd", "pnm", "tga", "qoi", "dds", "qr"]
const { bytes, loss } = convert(inputBytes, "svg", "png");
```

`bundler` target (imported as an ES module; the bundler loads the
`claricle_wasm_bg.wasm` asset, so the bundler must support WebAssembly ESM
imports, e.g. webpack 5; no explicit `init()` call):

```js
import { convert, convertWithOptions, convertPage, convertPageWithOptions, supports, formats, conform, repair } from "./pkg-bundler/claricle_wasm.js";
```

Both browser targets produce the same JavaScript API as the Node.js build.
The `web` output is plain ES modules (`claricle_wasm.js` + `claricle_wasm_bg.wasm`
+ `.d.ts`), so it can be served without npm or a bundler.

## JavaScript API

* `formats()` — the hub's format names in canonical order:
  `["svg", "emf", "cgm", "pdf", "ps", "wmf", "png", "dib", "jpeg", "webp", "tiff", "gif", "bmp", "avif", "jxl", "heic", "psd", "pnm", "tga", "qoi", "dds", "qr"]`.
* `supports(from, to)` — whether the hub converts that pair. Format names are
  matched case-insensitively and ignore surrounding whitespace. 462 of the 484
  distinct ordered pairs of the 22 formats are wired; only the same-format
  pairs are `false` (`wmf` has both playback and a writer).
  An unknown format name throws `ArgumentError` (`kind: "invalid_format"`).
* `convert(bytes, from, to)` — converts `bytes` through the hub and returns
  `{ bytes: Uint8Array, loss: { faithful, entries: [{ code, detail }] } }`.
  Format names are `svg`, `emf`, `cgm`, `pdf`, `ps`, `wmf`, `png`, `dib`, `jpeg`,
  `webp`, `tiff`, `gif`, `bmp`, `avif`, `jxl`, `heic`, `psd`, `pnm`, `tga`,
  `qoi`, `dds`, `qr` (`ps` also reads EPS source; `wmf` plays into the
  drawing model and is a conversion target through the hub's WMF writer).
  Every supported pair either returns bytes with
  a loss report or throws a loud `ProjectionError` carrying the loss report;
  same-format pairs throw `UnsupportedConversion`. PDF sources convert their
  first page by default (use `convertPage` to select another page).
* `convertWithOptions(bytes, from, to, options?)` — the additive
  option-carrying form of `convert`. `options` is a plain object (or
  `undefined`/`null`, which equals `convert`):
  * `resize`: `{ width?, height?, scale?, method? }` — resize the pixel
    surface with `eikopixel::resample` (`method`: `nearest`, `bilinear`,
    `bicubic` (default), `bicubic-smoother`, `bicubic-sharper`,
    `bicubic-automatic`, `lanczos3`, `preserve-details`); give `scale` or
    `width`/`height` (`width` or `height` alone preserves the aspect ratio);
  * `color`: `{ intent?, black_point_compensation?, target? }` — colour
    manage the pixel surface with `eikopixel-cms` (`intent`: `perceptual`,
    `relative` (default), `saturation`, `absolute`; `target`: `srgb`
    (default, converting to sRGB RGB-8) or a built-in profile id such as
    `display-p3`, `adobe-rgb-compat`, `prophoto-compat`, `rec2020`,
    `coated-cmyk`);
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

  Resize and colour management apply to the pixel surface of raster lanes
  (raster -> raster, raster -> vector, vector -> raster and the matrix
  surface lane); tracing applies to raster -> vector; background to
  vector -> raster. Option losses compose into the result's `loss` report;
  an invalid option value throws `ArgumentError` with
  `kind: "invalid_option"` and `detail`.
* `convertPage(bytes, from, to, page)` — converts the selected page of a
  multi-page source, where `page` is a zero-based page index. `page = 0`
  returns the same result as `convert`; PDF sources select that page from the
  document's page tree and compose the same target lanes (vector, raster and
  QR). A non-PDF source with `page > 0` throws `ProjectionError` with the
  `page-selection-unsupported` loss entry; a PDF page index past the last
  page throws `ProjectionError` with the `page-out-of-range` loss entry and
  produces no output bytes (invalid PDF bytes still throw `DecodeError`).
* `convertPageWithOptions(bytes, from, to, page, options?)` — the
  option-carrying form of `convertPage`; the same `options` object as
  `convertWithOptions`, applied to the selected page's target lane.
* `conform(bytes, format, profile?)` — runs the format's Rust conformance
  lens and returns the diagnostics-v1 report as a plain JS object (the
  canonical diagnostics-v1 JSON, parsed):
  * `pdf`: profiles `pdfa4`, `pdfua2`, `wtpdf`; default `structural`;
  * `cgm`: profile `webcgm21` (default);
  * `ps`: profiles `postscript-level-1`, `postscript-level-2`,
    `postscript-level-3`; default resolves the source's `%%LanguageLevel`
    header (Level 3 when absent or outside 1..3);
  * `svg`: the SVG 2 secure-static profile `svg_2_secure_static` (alias
    `svg-secure-static`; default `svg_2_secure_static`);
  * `png`: the PNG 1.2 datastream profile `png` (aliases `png-1.2` and
    `png1`; default `png`; report profile id `png-1.2`);
  * `emf`: profiles `emf` (default, structural), `emf-strict` and
    `emf-tolerant` (report profile id equal to the resolved profile name).
  The report object carries `schema_version` (`1`), `producer`, `profile`
  (`{ id, citations }`), `valid` (boolean), `summary` (`{ errors, warnings,
  infos }`), `diagnostics` (each with `severity`, `kind` (the finding code,
    e.g. `PDFA4-001`), `requirement_id`, `message`, and optional `location`,
    `disposition`, `citations`, `remediation`, `context`), and optional
    `conversion`/`coverage`. Omitting `profile` runs the lens's default
    profile. A format with no Rust lens (WMF, DIB, JPEG, WEBP, TIFF,
    GIF, BMP, AVIF, JXL, HEIC, PSD, PNM, TGA, QOI, DDS, QR) throws
    `NoConformLens`; an undefined profile throws `UnknownProfile`; unparseable
    bytes throw `DecodeError`. For PostScript, grammar failures are findings in
    the returned report (`kind: "grammar"`, requirement
    `postscript.grammar.syntax`) rather than a thrown error. For SVG,
    malformed XML, invalid UTF-8, a NUL byte or a non-`svg` root element throws
    `DecodeError`; the lens's findings carry requirement ids
    `svg2.secure_static.script`, `svg2.secure_static.animation`,
    `svg2.secure_static.interaction` and `svg2.secure_static.external_reference`.
    For PNG, the lens walks the chunk tree directly (producer `claricle`) and a
    non-PNG signature is a finding in the returned report
    (`all.signature.unknown`; `png.signature.unsupported` for an MNG/JNG
    datastream) rather than a thrown `DecodeError`; a non-`png` profile throws
    `UnknownProfile`. For EMF, the hub's metafile lens parses through
    `eikogram-emf` and checks the MS-EMF structural rules; a parse failure
    (non-EMF input, a bad first record type, a header size below 88 bytes
    or a truncated header) is a finding (`emf.header.signature`,
    `emf.record.header-first`, `emf.header.size`) rather than a thrown
    `DecodeError`, and a non-`emf` profile throws `UnknownProfile`.
* `repair(bytes, format)` — deterministically repairs SVG bytes through the
  hub (`format` must be `svg`) and returns `{ bytes: Uint8Array, fixes:
  [{ code, message, details }], changed: boolean }`. Fix codes match the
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
  values). A no-op repair returns the input bytes verbatim (`changed:
  false`, `fixes: []`). A non-SVG format throws `NoRepair` (`kind:
  "no_repair"`, `format`); malformed SVG throws `DecodeError`; an unknown
  format name throws `ArgumentError` (`kind: "invalid_format"`).

### Loss report semantics

Every successful `convert` returns a loss report next to the bytes:

* `faithful: true` — the conversion lost nothing; `entries` is `[]`.
* `faithful: false` — the projection recorded losses; `entries` lists them in
  projection order, each with a stable machine-readable `code` and a
  human-readable `detail`. When the target can still be produced, `convert`
  returns the bytes and the loud report together (for example `svg -> pdf`
  records omitted device paint as `run-device-paint`).
* When a projection cannot produce a result, or a strict projection refuses
  what it cannot carry, `convert` throws a `ProjectionError`
  (`err.kind === "projection"`) whose `err.loss` carries the same
  `{ faithful, entries }` report (for example `svg -> ps` with resolved device
  paint, or rasterizing an SVG that contains text: the `text` loss).

Common loss codes, by lane:

| lane | loss codes |
| ---- | ---------- |
| vector (`svg`, `emf`, `cgm`, `pdf`, `ps`) | `run-device-paint`, `cgm-lower-draw-field`, `cgm-lower-line-style`, `shape-approximated`, `paint-split`, `empty-paint`, `operator-unsupported`, `color-space-cmyk`, `fill-rule`, `page-multiple` |
| page selection (`convertPage`) | `page-out-of-range`, `page-selection-unsupported` |
| wmf source | `wmf-record-malformed`, `wmf-record-unsupported`, `wmf-escape-unsupported`, `wmf-version-unsupported`, `wmf-dib-version-unsupported`, `wmf-placeable-checksum-mismatch`, `wmf-map-mode-unsupported`, `wmf-scale-extent-invalid`, `wmf-object-invalid`, `wmf-object-table-full`, `wmf-stock-object-unknown`, `wmf-restore-dc-invalid`, `wmf-clip-exclude-unsupported`, `wmf-region-invert-unsupported`, `wmf-region-frame-unsupported`, `wmf-flood-fill-unsupported`, `wmf-raster-op-unsupported`, `wmf-bitmap-source-absent`, `wmf-bitmap-crop-unsupported`, `wmf-dib-unsupported`, `wmf-palette-missing`, `wmf-palette-not-selected`, `wmf-poly-invalid`, `wmf-text-glyph-index`, `wmf-text-charset-unsupported`, `wmf-text-spacing-ignored`, `wmf-text-options-unsupported`, `wmf-pen-style-unsupported`, `wmf-brush-style-unsupported`, `wmf-rop2-unsupported`, `wmf-poly-fill-mode-unsupported`, `wmf-layout-unsupported`, `wmf-playback` (`Error::Projection` on a whole-projection playback failure) |
| wmf target | `wmf-lower-canvas`, `wmf-lower-coordinate`, `wmf-lower-transform`, `wmf-lower-clip`, `wmf-lower-state`, `wmf-lower-paint`, `wmf-lower-fill`, `wmf-lower-pattern`, `wmf-lower-opacity`, `wmf-lower-stroke`, `wmf-lower-dash`, `wmf-lower-text`, `wmf-lower-image`, `wmf-lower-path`, `wmf-lower-objects`, `wmf-write-bounds` (`Error::Projection` on a non-finite/non-positive canvas) |
| matrix (`qr`) | `empty-matrix` |
| vector -> raster (`svg`/`emf`/`cgm`/`pdf`/`ps`/`wmf` -> `png`/`dib`/`jpeg`/`webp`/`tiff`/`gif`/`bmp`/`avif`/`jxl`/`heic`/`psd`/`pnm`/`tga`/`qoi`/`dds`) | `text`, `image`, `pattern-fill`, `hatch-fill`, `clip-from-path` |
| codec raster (`jpeg`, `webp`, `tiff`, `gif`, `bmp`, `avif`, `jxl`, `heic`, `pnm`, `tga`, `qoi`, `dds` decode and encode) | `lossy_compression`, `alpha_dropped`, `chroma_subsampling`, `metadata_dropped`, `bit_depth_reduced`, `animation_first_frame_only`, `multi_page_first_page_only`, `associated_alpha`, `palette_quantisation`, `alpha_binarized`, `colorspace_converted`, `precision_reduced`, `range_clamped`, `non_finite_values`, `mip_levels_dropped`, `codec-loss` |
| PSD (`psd` decode/encode via `eikopixel-psd`) | `layers_flattened`, `layer_effects_dropped`, `no_real_merged_data`, `bit_depth_reduced`, `bit_depth_converted`, `colorspace_converted`, `alpha_dropped`, `decode_failed`, `unsupported_colorspace`, `unsupported_bit_depth`, `unsupported_dimensions`, `codec-loss` |
| raster -> vector (tracing `png`/`dib`/`jpeg`/`webp`/`tiff`/`gif`/`bmp`/`avif`/`jxl`/`heic`/`psd`/`pnm`/`tga`/`qoi`/`dds` -> vector, including `wmf`) | `partial-alpha`, `color-bands`, `small-region`, `polygon-limit`, `vertex-limit`, `color-space`, `empty-surface` |
| options (`convertWithOptions`/`convertPageWithOptions`) | resize: `precision_reduced`, `layout_converted`, `range_clamped`; color: `profile_missing`, `profile_invalid`, `profile_unsupported`, `colorspace_converted`, `bit_depth_reduced`, `alpha_dropped`, `palette_expanded`; invalid option values throw `kind: "invalid_option"` (`detail`) |

See the root `README.md` for the full per-format matrix and loss rules.

### Error mapping

Failures throw a JS `Error` with a stable `kind`, a `name` (and `class`)
matching the claricle-ffi error-body classes, and the variant's fields as
own properties:

| `kind` | `name` / `class` | extra fields |
| ------ | ---------------- | ------------ |
| `unsupported` | `UnsupportedConversion` | `from`, `to` |
| `decode` | `DecodeError` | `format`, `detail` |
| `projection` | `ProjectionError` | `loss` (`{ faithful, entries }`) |
| `serialize` | `SerializeError` | `format`, `detail` |
| `invalid_option` | `ArgumentError` | `detail` |
| `no_conform_lens` | `NoConformLens` | `format` |
| `unknown_profile` | `UnknownProfile` | `format`, `profile` |
| `no_repair` | `NoRepair` | `format` |
| `invalid_format` | `ArgumentError` | `input` |

```js
try {
  convert(bytes, "svg", "svg");
} catch (error) {
  error.kind;    // "unsupported"
  error.name;    // "UnsupportedConversion"
  error.from;    // "svg"
  error.to;      // "svg"
}

try {
  convert(textSvg, "svg", "png");
} catch (error) {
  error.kind;        // "projection"
  error.name;        // "ProjectionError"
  error.loss;        // { faithful: false, entries: [{ code: "text", detail: "..." }] }
}
```

## Size

The package ships one wasm module containing the whole hub — every format
model and projection (`eikogram-svg`, `eikogram-emf` EMF and WMF,
`eikogram-cgm`, `eikogram-pdf`, `eikogram-ps`, `eikopixel-png`,
`eikopixel-dib`, `eikopixel-jpeg`, `eikopixel-webp`, `eikopixel-tiff`,
`eikopixel-gif`, `eikopixel-bmp`, `eikopixel-avif`, `eikopixel-jxl`,
`eikopixel-heic`, `eikopixel-psd`, `eikopixel-pnm`, `eikopixel-tga`,
`eikopixel-qoi`, `eikopixel-dds`, `eikopixel-cms`, `eikopixel-caps`,
`eikomatrix-qr`), the rasterization and
tracing lanes, and the PDF/CGM/PostScript/SVG/PNG/EMF conformance lenses. There is no per-format tree
shaking: `claricle_wasm_bg.wasm` is the full hub.

Measured on the 0.1.0 release `wasm32-unknown-unknown` build (before the WMF
and PostScript-lens additions; the current module is larger):

* the cargo artifact `target/wasm32-unknown-unknown/release/claricle_wasm.wasm`:
  3,167,339 bytes (3.02 MiB, with the debug/custom sections that
  wasm-bindgen strips);
* `claricle_wasm_bg.wasm` after `wasm-bindgen`: 2,526,324 bytes (2.41 MiB);
* `claricle_wasm_bg.wasm` after `wasm-opt -Oz` (binaryen 130): 2,154,570 bytes
  (2.05 MiB), a 14.7% reduction (2.41 vs 2.05 MiB);
* `npm pack` tarball: about 847 kB, about 2.18 MB unpacked, 7 files
  (`claricle-0.1.0.tgz`).

`wasm-opt` is optional: when it is on `PATH` (or `WASM_OPT` is set) the build
script runs `wasm-opt -Oz` on `claricle_wasm_bg.wasm`; without it the
unoptimized wasm-bindgen output is packaged (use `--no-opt` to skip it
explicitly). For web delivery, serve `claricle_wasm_bg.wasm` with
`Content-Type: application/wasm` and gzip/brotli compression. The Node.js
entry loads the wasm synchronously at `require` time; the browser `web` target
fetches it asynchronously in `init()`.

## Crate layout

* `src/api.rs` — the pure-Rust hub surface (`formats`, `supports`,
  `convert`, `convert_with_options`, `convert_page`,
  `convert_page_with_options`, `conform`, `repair`, `LossView`, `WasmError`),
  unit-tested natively.
* `src/wasm.rs` — the wasm-bindgen exports (`convert`, `convertWithOptions`,
  `convertPage`, `convertPageWithOptions`, `supports`, `formats`, `conform`,
  `repair`), mapping `api` results onto JS values and errors.
* `package.json` — the npm package manifest (version 0.1.0, matching the
  crate; BSD-2-Clause).
* `scripts/build-npm.sh` — the reproducible package builder (cargo build ->
  wasm-bindgen -> optional wasm-opt -> copy `package.json`/`README.md`/`LICENSE`).
* `js/smoke.mjs` — the Node smoke test of the built package: formats,
  supports, the raster and tracing lanes, PNG <-> DIB, the PNM/TGA/QOI/DDS
  codecs, SVG -> EMF and SVG -> WMF, PDF/PS/EPS, WMF and CGM sources,
  multi-page PDF `convertPage`/`convertPageWithOptions` selection,
  `convertWithOptions` (resize, background, tracing preset), the QR lane,
  conformance (PDF/CGM/PostScript/SVG/PNG/EMF), loss reports, the error
  mapping and every pair of the 22x22 conversion matrix.

The crate is `crate-type = ["cdylib", "rlib"]` so the same source builds for
`wasm32-unknown-unknown` and runs natively under `cargo test`.

## Build and test

```sh
# Native unit tests (the hub surface, loss shape, errors, PDF/PostScript/SVG/PNG/EMF conform).
cargo test -p claricle-wasm --locked

# Build the npm package (Node.js target) into claricle-wasm/pkg/ (gitignored).
claricle-wasm/scripts/build-npm.sh

# Run the Node smoke test against the built package.
node claricle-wasm/js/smoke.mjs

# Browser targets (into claricle-wasm/pkg-web/ and claricle-wasm/pkg-bundler/).
claricle-wasm/scripts/build-npm.sh --target web
claricle-wasm/scripts/build-npm.sh --target bundler
```

Build requirements and notes:

* the `wasm32-unknown-unknown` target for the cargo/rustc on `PATH`:
  `rustup target add wasm32-unknown-unknown`;
* a wasm-bindgen CLI whose version matches the `wasm-bindgen` crate in
  `Cargo.lock` (0.2.132 at the time of writing): the build script verifies the
  match and stops with the install command if it differs:
  `cargo install wasm-bindgen-cli --version 0.2.132 --locked` (or point
  `WASM_BINDGEN` at a matching binary);
* `eikogram-emf` 0.1.2 pulls `libz-sys`, whose build script compiles zlib C for the
  wasm target. It needs a wasm32-capable C compiler; Apple clang has no
  WebAssembly backend. The build script probes `/opt/homebrew/opt/llvm/bin/clang`
  and `clang` on `PATH` and exports `CC_wasm32_unknown_unknown` /
  `AR_wasm32_unknown_unknown` when they are unset, or set them yourself
  (macOS with Homebrew LLVM:
  `CC_wasm32_unknown_unknown=/opt/homebrew/opt/llvm/bin/clang
  AR_wasm32_unknown_unknown=/opt/homebrew/opt/llvm/bin/llvm-ar`; the CI wasm job
  installs clang/llvm and sets `CC_wasm32_unknown_unknown=clang
  AR_wasm32_unknown_unknown=llvm-ar`);
* `eikogram-pdf` pulls `getrandom` 0.3, which has no default backend on
  `wasm32-unknown-unknown`; the repo's `.cargo/config.toml` sets
  `--cfg getrandom_backend="wasm_js"` and this crate enables the `wasm_js`
  feature in its `[target.'cfg(target_arch = "wasm32")'.dependencies]`;
* PNG encode/decode works on `wasm32-unknown-unknown`: `eikopixel-png` 0.2.2
  (resolved in `Cargo.lock`) fixed the earlier `Z_SOLO` allocator failure, so
  the raster lane (`svg -> png`, `png -> dib`, `dib -> png`, `png -> svg`
  tracing) runs on wasm and is covered by `js/smoke.mjs`;
* `wasm-opt` is optional (see Size).

### Publishing

The npm package is built from this directory; only generated files plus
`package.json`, `README.md` and `LICENSE` are published (`files` in
`package.json`). To publish a release:

```sh
claricle-wasm/scripts/build-npm.sh
node claricle-wasm/js/smoke.mjs
cd claricle-wasm/pkg && npm publish --access public
```

`publish = false` in `Cargo.toml`: this crate is shipped as the npm package,
not as a crates.io crate.
