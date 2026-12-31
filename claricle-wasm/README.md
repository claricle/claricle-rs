# claricle-wasm — WebAssembly bindings for the claricle hub

wasm-bindgen bindings over the `claricle` hub crate in this workspace
(`claricle` 0.4.3, `../`): conversion, capability queries and conformance,
callable from JavaScript (browser or Node).

## JavaScript surface

```js
import init, { convert, supports, formats, conform } from "./pkg/claricle_wasm.js";

await init();

formats();
// ["svg", "emf", "cgm", "pdf", "ps", "png", "dib", "qr"]

supports("svg", "png");        // true
supports("png", "svg");        // true (raster -> vector tracing through the drawing model)
supports("svg", "svg");        // false (same format)

const { bytes, loss } = convert(inputBytes, "svg", "png");
// bytes: Uint8Array
// loss:  { faithful: boolean, entries: [{ code, detail }] }

const report = conform(pdfBytes, "pdf", "pdfa4"); // diagnostics-v1 report object
const structural = conform(pdfBytes, "pdf");      // lens's default profile
```

* `convert(bytes, from, to)` — converts `bytes` through the hub and returns
  `{ bytes: Uint8Array, loss: { faithful, entries: [{ code, detail }] } }`.
  Format names are `svg`, `emf`, `cgm`, `pdf`, `ps`, `png`, `dib`, `qr`
  (matched case-insensitively).
* `supports(from, to)` — whether the hub implements that conversion pair.
* `formats()` — the hub's format names in canonical order.
* `conform(bytes, format, profile?)` — runs the format's Rust conformance
  lens (`pdf`: `pdfa4`, `pdfua2`, `wtpdf`, default `structural`; `cgm`:
  `webcgm21`, default) and returns the diagnostics-v1 report as a plain JS
  object (the canonical diagnostics-v1 JSON, parsed). Omitting `profile`
  runs the lens's default profile.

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
| `no_conform_lens` | `NoConformLens` | `format` |
| `unknown_profile` | `UnknownProfile` | `format`, `profile` |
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
```

## Crate layout

* `src/api.rs` — the pure-Rust hub surface (`formats`, `supports`,
  `convert`, `conform`, `LossView`, `WasmError`), unit-tested natively.
* `src/wasm.rs` — the wasm-bindgen exports (`convert`, `supports`,
  `formats`, `conform`), mapping `api` results onto JS values and errors.

The crate is `crate-type = ["cdylib", "rlib"]` so the same source builds for
`wasm32-unknown-unknown` and runs natively under `cargo test`.

## Build and test

```sh
# Native unit tests (the hub surface, loss shape, errors, PDF conform).
cargo test -p claricle-wasm

# The wasm artifact (needs the wasm32-unknown-unknown target installed for
# the cargo/rustc on PATH):
rustup target add wasm32-unknown-unknown
cargo build -p claricle-wasm --target wasm32-unknown-unknown

# Optional JS glue (wasm-bindgen CLI matching the wasm-bindgen crate):
wasm-bindgen --target web \
  --out-dir pkg \
  target/wasm32-unknown-unknown/release/claricle_wasm.wasm
```

wasm32 build notes:

* `eikogram-emf` pulls `libz-sys`, whose build script compiles zlib C for the
  wasm target. It needs a wasm32-capable C compiler; on macOS with Homebrew
  LLVM: `CC_wasm32_unknown_unknown=/opt/homebrew/opt/llvm/bin/clang` (and
  `AR_wasm32_unknown_unknown=/opt/homebrew/opt/llvm/bin/llvm-ar`).
* `eikogram-pdf` pulls `getrandom` 0.3, which has no default backend on
  `wasm32-unknown-unknown`; the repo's `.cargo/config.toml` sets
  `--cfg getrandom_backend="wasm_js"` and this crate enables the `wasm_js`
  feature in its `[target.'cfg(target_arch = "wasm32")'.dependencies]`.
* Known runtime limitation: PNG encode/decode fails on
  `wasm32-unknown-unknown` (`eikopixel-png` calls `libz-sys` `deflateInit2`
  with null allocators, but libz-sys builds wasm32-unknown-unknown with
  `Z_SOLO`, which has no default allocator). Vector-lane conversions
  (`svg/emf/cgm/pdf/ps`, `dib`, `qr`) and `conform` work.

`publish = false`: this crate is shipped as a wasm-bindgen package, not a
crates.io crate.
