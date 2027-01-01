# claricle — the claricle hub

The single conversion entry point over the format models and the super-models
(architecture: claricle/claricle#125):

```rust
let (bytes, report) = claricle::convert(input, Format::Svg, Format::Pdf)?;
let (page, report) = claricle::convert_page(pdf_bytes, Format::Pdf, Format::Svg, 1)?; // second page
let options = claricle::ConvertOptions {
    resize: Some(claricle::ResizeOptions { scale: Some(2.0), ..Default::default() }),
    ..Default::default()
};
let (scaled, report) = claricle::convert_with_options(input, Format::Svg, Format::Png, &options)?;
// additive options: resize, color, tracing, background
```

Every conversion composes through a super-model — the Eikogram Drawing Model
(`eikogram`) for vector formats, the Eikogram Pixel Model (`eikopixel`) for
raster formats, and the Eikomatrix Matrix Symbol Model (`eikomatrix`) for the
QR lane — and returns the converted bytes plus a `LossReport` (faithful or
loud).

## Conformance

`claricle::conform` composes the Rust conformance lenses folded into the
format crates (`eikogram_pdf::conform`, `eikogram_cgm::conform`,
`eikogram_ps::conform`, `eikogram_svg::conform`) and the hub's own PNG
chunk-walk and EMF metafile lenses (`claricle::png_conform`,
`claricle::emf_conform`), and returns the
diagnostics-v1 `lens_core::Report` (claricle/claricle#172):

```rust
let report = claricle::conform(input, Format::Pdf, Some("pdfa4"))?;
assert_eq!(report.profile.id, "pdf-a-4");
for diagnostic in report.diagnostics() {
    println!("{} {}: {}", diagnostic.severity, diagnostic.requirement_id, diagnostic.message);
}
```

| format | Rust lens | profiles (default) |
|---|---|---|
| `pdf` | `eikogram-pdf` (`conform` module) | `pdfa4`, `pdfua2`, `wtpdf` (`structural`) |
| `cgm` | `eikogram-cgm` (`conform` module) | `webcgm21` (`webcgm21`) |
| `ps` | `eikogram-ps` (`conform` module) | `postscript-level-1`, `postscript-level-2`, `postscript-level-3` (the source's `%%LanguageLevel`, Level 3 when absent or outside 1..3) |
| `svg` | `eikogram-svg` (`conform` module) | `svg_2_secure_static`, alias `svg-secure-static` (`svg_2_secure_static`) |
| `png` | `claricle` (`png_conform` module) | `png`, aliases `png-1.2` and `png1` (`png`; report profile id `png-1.2`) |
| `emf` | `claricle` (`emf_conform` module) | `emf` (default, structural), `emf-strict`, `emf-tolerant` (report profile id equal to the resolved profile name) |

`profile: None` runs the lens's default profile. A format with no Rust
conformance lens (WMF, DIB, JPEG, WEBP, TIFF, GIF, BMP, AVIF,
JXL, HEIC, PSD, PNM, TGA, QOI, DDS, QR) answers
`Error::NoConformLens` — never a fake pass; an undefined profile answers
`Error::UnknownProfile`, and unparseable bytes `Error::Decode`. For
PostScript, grammar failures are findings in the returned report
(`postscript.grammar.syntax`) rather than a decode error, and a DOS/Windows
binary-preview EPS container validates the program section its header
declares. For SVG, the lens is the SVG 2 secure-static profile: the
processing-features requirement flags `script` elements and script event
handlers (`svg2.secure_static.script`), animation elements/attributes and
CSS animation/transition (`svg2.secure_static.animation`), and `cursor` /
interaction event handlers (`svg2.secure_static.interaction`); the
external-reference requirement flags references to another document, a local
file, the network or a URN (`svg2.secure_static.external_reference`), while
same-document fragments and self-contained `image/png`, `image/jpeg` and
`image/svg+xml` data URLs pass. Malformed XML, invalid UTF-8, a NUL byte or
a non-`svg` root element answers `Error::Decode`.

For PNG, the hub's own lens walks the chunk tree directly (signature,
chunk length/type/data/CRC-32, IHDR, PLTE, IDAT, IEND, tRNS, chunk naming
and ordering, unknown critical chunks, and the basic `acTL`/`fcTL`/`fdAT`
APNG rules). The report producer is `claricle` at the hub crate's version
and the profile id is `png-1.2`; the lens never inflates IDAT data, and its
requirements are bounded (256 MiB input, 1,000,000 chunks, 64 Mi pixels,
10,000 diagnostics — each bound reports a `policy` diagnostic). A non-PNG
signature is a finding in the returned report (`all.signature.unknown`, or
`png.signature.unsupported` for an MNG/JNG datastream), never
`Error::Decode`: every byte input yields a diagnostics report. Requirement
ids follow the eikopixel-png diagnostics catalog (`all.signature.unknown`,
`all.chunk.*`, `png.IHDR.*`, `png.PLTE.*`, `png.IDAT.*`, `png.IEND.*`,
`png.tRNS.*`, `png.chunk.unknown-critical`, `apng.acTL.*`, `apng.fcTL.*`,
`apng.fdAT.*`) plus same-shape additions for rules the catalog does not
define yet (`png.PLTE.missing`, `png.IDAT.contiguous`,
`png.IHDR.single-instance`, `png.chunk.crc`, `png.chunk.type-characters`,
`png.chunk.reserved-bit`, `png.IHDR.pixel-limit`, and the lens limits); the
full list is `claricle::png_conform::known_requirement_ids()`.

For EMF, the hub's own lens parses the metafile through `eikogram-emf`
0.1.2 (`eikogram_emf::parse` with `ParseLimits::default()`) and checks
the MS-EMF structural rules: the `EMR_HEADER` first, its `" EMF"`
RecordSignature (`0x464D4520`), Size (`>= 88`, a multiple of 4 and
matching the header span), Version (`0x00010000`), Bytes and Records
counters, Reserved (`0x0000`), non-inverted bounds and frame rectangles
(empty rectangles are warnings), positive reference device sizes, sane
millimeters, description and pixel-format bounds, record sizes (`>= 8`,
aligned to 4, inside the file; the parser's truncation diagnostics map to
`emf.record.size`), `EMR_EOF` present as the last record with
`SizeLast` equal to its Size, bytes after `EMR_EOF`
(`emf.file.trailing-bytes`), unframed tail bytes
(`emf.file.unframed-bytes`), recovered malformed payloads
(`emf.parse.recovery`) and the parser and lens policy limits. The
profiles are `emf` (default structural), `emf-strict` and `emf-tolerant`;
the tolerant profile downgrades the advisory/recovery rules (header
counters, reference device and millimeter fields, buffer bounds, broken
record framing (`emf.record.size`), record alignment, missing EOF, EOF
`SizeLast`, trailing and unframed bytes, parse recovery) to warnings
carrying the Ruby-compatible `waiver` context reason. The report producer is `claricle` at the hub crate's version with
citations to the MS-EMF specification
(`https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-emf/`).
A parse failure (empty or non-EMF input, a WMF container, a bad first
record type, a header size below the fixed part, a truncated header or an
exceeded parser budget) is a finding in the returned report, never
`Error::Decode`: every byte input yields a diagnostics report. The
requirement ids are listed by
`claricle::emf_conform::known_requirement_ids()`; the Ruby
`eikogram-emf-conform` rule set models record payloads (and EMF+/WMF)
beyond this structural core.

The report
is the diagnostics-v1 model of `eikogram::diagnostics` (formerly the
standalone lens-core crate), re-exported here as `claricle::lens_core`; it
is the same wire model the Ruby lens gems return (`claricle/lens_core`).

## C2PA manifests

`claricle::embed_c2pa` and `claricle::validate_c2pa` implement a minimal,
deterministic C2PA-compatible manifest store for conversion outputs
(claricle/claricle#207), binding the output bytes and an optional
conversion receipt with SHA-256:

```rust
let manifest = C2paManifest {
    action: C2paAction::Converted,
    source_format: Some("svg".to_string()),
    target_format: Some("png".to_string()),
    receipt: Some(receipt_json.as_bytes().to_vec()),
    embed_receipt: true,
    ..C2paManifest::default()
};
let embedded = claricle::embed_c2pa(&png_bytes, Format::Png, &manifest)?;
let report = claricle::validate_c2pa(&embedded, Format::Png)?;
assert!(report.asset_hash_verified);
assert_eq!(report.actions, ["c2pa.converted"]);
assert_eq!(report.receipt_hash.as_deref(), Some(expected_hex.as_str()));
```

The manifest store is JUMBF (`jumb`/`jumd`, type `c2pa`) with one manifest
(`c2ma`), an assertion store (`c2as`), a v2 claim (`c2cl`,
`c2pa.claim.v2`) and a claim signature box (`c2cs`). Assertions are CBOR
assertions in `cbor` content boxes: `c2pa.actions.v2` (the action —
`c2pa.converted` by default; `C2paAction` also names `c2pa.created`,
`c2pa.transcoded`, `c2pa.repackaged` — the `softwareAgent` name/version,
an optional timestamp, description and `source_format`/`target_format`
parameters), `c2pa.hash.data` (the SHA-256 hard binding over the asset
outside the manifest exclusion) and `claricle.receipt` when a receipt is
given (the receipt's SHA-256, and optionally the receipt bytes, in
`C2paManifest::embed_receipt`). The claim lists every assertion with its
JUMBF URI and the SHA-256 of the assertion box payload.

| format | binding | embedding | exclusion |
|---|---|---|---|
| `png` | C2PA hard binding | `caBX` chunk immediately after `IHDR` | whole `caBX` chunk (length, type, data, CRC) |
| `jpeg` | C2PA hard binding | APP11 JPEG XT segments (`JP`, box instance, packet sequence, `LBox`/`TBox` repeated in continuation segments) after the last APP0 or `SOI` | contiguous APP11 manifest segments |
| `pdf` | claricle soft binding | Base64 comment `%claricle-c2pa-soft:<base64>` inserted immediately before the trailing `startxref` keyword | the comment line |

The manifest bytes are deterministic: the manifest label
(`urn:c2pa:<uuid>`) and `instanceID` are derived from the asset SHA-256 and
manifest metadata (no random UUIDs), and no timestamp is emitted unless
`C2paManifest::timestamp` is set. Re-embedding over an embedded asset strips
the old manifest first and reproduces the same bytes.

`validate_c2pa` parses the JUMBF boxes and CBOR under fixed box, depth,
item, assertion and size limits, verifies every claim assertion hash, checks
that the `c2pa.hash.data` exclusion equals the manifest's actual location,
recomputes the SHA-256 over the asset bytes outside the exclusion, and
extracts the actions, generator, title, receipt binding and signature state
(`C2paSignature::Unsigned` for the empty placeholder signature box this
writer emits; `C2paSignature::PresentUnverified` for a non-empty box).
Validation failures are loud: `Error::C2paUnsupportedFormat` (any format
other than PNG, JPEG, PDF), `Error::NoC2paManifest`,
`Error::C2paMalformed` (bad container, JUMBF/CBOR limits, claim assertion
hash mismatch, exclusion mismatch) and `Error::C2paHashMismatch` (the asset
bytes changed after embedding).

Conformance status and caveats:

* PNG and JPEG embedding follow the C2PA embedding rules (chunk, APP11
  layout and exclusion ranges as written by the reference `c2pa` crate).
* The manifest is **unsigned**: the claim signature box carries an empty
  `cbor` content box; no COSE signature or X.509 certificate chain is
  produced or validated, and a non-empty signature box is reported as
  present-but-unverified. The manifest is hash-bound and internally
  consistent, not cryptographically signed.
* The PDF binding is a claricle soft-binding extension, **not** the C2PA
  PDF embedded-file binding (`/EmbeddedFiles` + `AFRelationship
  /C2PA_Manifest`); C2PA consumers will not discover a manifest in a PDF.
* One manifest per store is written and validated; `c2pa.hash.boxes`, BMFF
  hashes, JSON assertions, ingredients, thumbnails, XMP embedding, remote
  and update manifests are not produced and not specially validated.
* The maintained `c2pa` crate (MIT OR Apache-2.0, MSRV 1.96) was evaluated
  and not adopted: it brings ~90 required dependencies (RASN, COSE,
  wasm-bindgen/web-sys, zip, chrono, image, ...) and cert-chain signing for
  a lane that needs deterministic, unsigned hash binding. The clean-room
  writer/validator adds only `sha2` (0.10, already in the workspace
  lockfile transitively).
* The C2PA API is a library API; the MCP server and wasm binding do not
  expose `embed_c2pa`/`validate_c2pa` yet (their error mappings carry the
  four new C2PA error kinds/classes).

## Format coverage

| from \ to | `svg` | `emf` | `cgm` | `pdf` | `ps` | `wmf` | `png` | `dib` | `jpeg` | `webp` | `tiff` | `gif` | `bmp` | `avif` | `jxl` | `heic` | `psd` | `pnm` | `tga` | `qoi` | `dds` | `qr` |
|-----------|-------|-------|-------|-------|-------|-------|-------|-------|-------|-------|-------|-------|-------|-------|-------|-------|-------|-------|-------|-------|-------|-------|
| `svg`   | —     | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   |
| `emf`   | YES   | —     | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   |
| `cgm`   | YES   | YES   | —     | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   |
| `pdf`   | YES   | YES   | YES   | —     | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   |
| `ps`    | YES   | YES   | YES   | YES   | —     | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   |
| `wmf`   | YES   | YES   | YES   | YES   | YES   | —     | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   |
| `png`   | YES   | YES   | YES   | YES   | YES   | YES   | —     | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   |
| `dib`   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | —     | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   |
| `jpeg`  | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | —     | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   |
| `webp`  | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | —     | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   |
| `tiff`  | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | —     | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   |
| `gif`   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | —     | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   |
| `bmp`   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | —     | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   |
| `avif`  | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | —     | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   |
| `jxl`   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | —     | YES   | YES   | YES   | YES   | YES   | YES   | YES   |
| `heic`  | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | —     | YES   | YES   | YES   | YES   | YES   | YES   |
| `psd`   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | —     | YES   | YES   | YES   | YES   | YES   |
| `pnm`   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | —     | YES   | YES   | YES   | YES   |
| `tga`   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | —     | YES   | YES   | YES   |
| `qoi`   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | —     | YES   | YES   |
| `dds`   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | —     | YES   |
| `qr`    | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | YES   | —     |

`YES` marks a pair wired in the hub. `—` answers `Error::Unsupported`:
only the same-format pairs are unsupported. WMF has both directions — WMF
playback into the drawing model (`eikogram-emf` 0.1.2) and the WMF writer
(`eikogram_emf::eikogram::wmf::drawing_to_wmf`, placeable WMF output) — so
every other format converts to and from it.

### Conversion coverage gate and ledger

The `YES`/`—` matrix above is locked to the deterministic conversion ledger
[`tests/fixtures/conversion-matrix.tsv`](tests/fixtures/conversion-matrix.tsv)
(claricle/claricle#193): one tab-separated row for every ordered format pair
(all 484 pairs, including the 22 same-format `unsupported` rows), recording
the lane and projection the pair
composes through, the canonical source fixture its evidence uses, and the
measured outcome with its loss codes.

| column | values |
|---|---|
| `from`, `to` | format names (`svg`, `emf`, `cgm`, `pdf`, `ps`, `wmf`, `png`, `dib`, `jpeg`, `webp`, `tiff`, `gif`, `bmp`, `avif`, `jxl`, `heic`, `psd`, `pnm`, `tga`, `qoi`, `dds`, `qr`) |
| `status` | `supported` (wired in the hub via `claricle::supports`) or `unsupported` |
| `lane` | `vector`, `raster`, or `matrix` (`-` when unsupported) |
| `projection` | `drawing->drawing`, `drawing->surface`, `surface->drawing`, `surface->surface`, `drawing->matrix`, `matrix->drawing`, `matrix->surface`, or `surface->matrix` (`-` when unsupported) |
| `reason` | `same-format` or `no-projection` for unsupported rows, `-` otherwise |
| `fixture` | the canonical source fixture the pair's evidence uses (`-` when unsupported) |
| `outcome` | `faithful`, `lossy`, or `refused`, measured on that fixture (`-` when unsupported) |
| `loss_codes` | sorted unique loss codes the conversion records, or `-` for none |

`outcome` is the real hub result on the canonical programmatic source fixture:
`faithful` succeeds with an empty `LossReport`, `lossy` succeeds with a loud
`LossReport` carrying the recorded loss codes, and `refused` answers
`Error::Projection` carrying the recorded loss codes (the loud projections
documented under [Loss semantics](#loss-semantics)). The canonical fixtures
are small builders in `tests/matrix.rs`: `simple-svg` (10x10 SVG, one red
rectangle), `polygon-emf` and `polygon-pdf` (the hub's EMF/PDF output for the
CGM polygon), `polygon-cgm` (binary CGM, one green-filled polygon),
`simple-ps` (100x100 PostScript fill path), `rect-wmf` (standard WMF drawing
one red-filled 60x40 rectangle), `rect-png` and `rect-dib` (8x6 raster, one
red rectangle), `rect-jpeg`, `rect-webp`, `rect-tiff`, `rect-gif`,
`rect-bmp`, `rect-avif`, `rect-jxl`, `rect-heic`, `rect-psd`, `rect-pnm`,
`rect-tga`, `rect-qoi` and `rect-dds` (each crate's default encode of that
same 8x6 red-rectangle surface; PSD through `eikopixel-psd`'s `FromSurface`,
which writes the transparent background as a `Composite` layer plus its
merged composite), and `hello-world-qr` (canonical QR bytes).

On those fixtures 299 of the 462 supported pairs are `faithful`, 136 are
`lossy`, and 27 are `refused`. The PSD source rows are `lossy` with
`layers_flattened` (the `rect-psd` fixture stores its transparent background
as a `Composite` layer plus the merged composite, and the hub projects the
stored merged composite, never a composited stack); `psd -> qr` is refused
(`module-size`), every source targeting `psd` is faithful apart from the
source's own decode losses (JPEG's `chroma_subsampling`/`lossy_compression`,
AVIF's `lossy_compression`, HEIC's `lossy_compression`), and `qr -> psd` is
faithful. The lossy pairs include `svg -> pdf`
(`run-device-paint`), `emf -> gif` (`alpha_binarized`), every supported pair
targeting `jpeg` (`alpha_dropped`, `chroma_subsampling`, `lossy_compression`
— JPEG defaults to quality 85 with 4:2:0 chroma subsampling), and every
supported `jpeg` source pair (`chroma_subsampling`, `lossy_compression`,
composed from the decode loss report). The phase-2 codecs add `lossy` reports
for every pair targeting `avif` (`lossy_compression`) and `heic`
(`chroma_subsampling`, `lossy_compression` — HEIC's default 4:2:0 encode),
composing source decode losses where applicable, every supported `avif` and
`heic` source pair except `qr` (decode `lossy_compression`, plus
`partial-alpha` on vector tracing, `alpha_binarized` on `gif`, JPEG's
`alpha_dropped`/`chroma_subsampling` on `jpeg`), and `jpeg -> jxl` (the JPEG
decode losses); JPEG XL's default distance-0 encode is lossless, so every
other source targeting `jxl` is faithful (including `qr -> jxl`), as is
every `jxl` source pair except `jxl -> jpeg`, `jxl -> avif` and
`jxl -> heic` (lossy) and `jxl -> qr` (refused). The phase-3 codecs add the
four raster formats `pnm`, `tga`, `qoi` and `dds`: every source targeting
them is faithful apart from the source's own decode losses (`jpeg`, `avif`,
`heic` decode reports and PSD's `layers_flattened`), and their own source
rows are faithful apart from `jpeg` (`alpha_dropped`, `chroma_subsampling`,
`lossy_compression`), `avif` (`lossy_compression`), `heic`
(`chroma_subsampling`, `lossy_compression`) and `qr` (`module-size`). The
WMF target rows are all wired through the WMF writer: `svg -> wmf`,
`emf -> wmf`, `cgm -> wmf`, `pdf -> wmf`, `ps -> wmf`, `png -> wmf`,
`dib -> wmf`, `webp -> wmf`, `tiff -> wmf`, `gif -> wmf`, `bmp -> wmf`,
`jxl -> wmf`, `pnm -> wmf`, `tga -> wmf`, `qoi -> wmf`, `dds -> wmf` and
`qr -> wmf` are faithful, while `jpeg -> wmf`, `avif -> wmf`, `heic -> wmf`
and `psd -> wmf` compose the source decode losses and are `lossy`.
The refused pairs are `svg -> cgm`
(`cgm-lower-draw-field`), `svg -> ps` (`empty-paint`, `run-device-paint`,
`shape-approximated`), `svg -> qr` (`quiet-zone`), `emf -> cgm`
(`cgm-lower-line-style`), `emf -> ps` (`paint-split`), `emf -> qr`,
`cgm -> qr`, `pdf -> qr`, `ps -> qr` and `wmf -> qr` (`empty-matrix`),
`wmf -> ps` and `qr -> ps` (`shape-approximated`), and `png -> qr`,
`dib -> qr`, `jpeg -> qr`, `webp -> qr`, `tiff -> qr`, `gif -> qr`,
`bmp -> qr`, `avif -> qr`, `jxl -> qr`, `heic -> qr`, `psd -> qr`,
`pnm -> qr`, `tga -> qr`, `qoi -> qr` and `dds -> qr` (`module-size`). The
QR refusals are ordinary non-symbol
drawings; a matrix-symbol source produced by `qr -> svg` / `cgm` / `pdf` /
`png` / `dib` / `webp` / `tiff` / `gif` / `bmp` / `jxl` / `pnm` / `tga` /
`qoi` / `dds` round-trips back to `qr` faithfully (`tests/convert.rs`),
while a `qr -> heic` stream passes the symbol sampling but yields a different
matrix (loudly), and `qr -> jpeg` / `qr -> avif` streams do not recover the
module grid (refused back to `qr`). The ledger's `outcome` and `loss_codes`
columns are the per-pair lossiness summary.

`tests/matrix.rs` enforces the gate in CI as part of `cargo test --locked`:

* `ledger_matches_supported_pairs` fails when the ledger's `supported` rows
  and `claricle::supports` diverge in either direction, when a pair row is
  missing or duplicated, or when a row's lane/projection no longer matches
  the format classification — adding a supported pair without ledger
  evidence fails CI.
* `ledger_evidence_matches_real_conversions` runs every supported pair twice
  on its canonical fixture and asserts byte-identical deterministic results,
  non-empty output on success, and that the measured outcome and loss codes
  equal the ledger's.
* `readme_matrix_matches_ledger` verifies the `YES`/`—` table above against
  the ledger.

After an intentional conversion change, regenerate the ledger from the live
conversions and review the diff:

```sh
cargo test --test matrix regenerate_conversion_ledger -- --ignored
```

### Performance smoke test

The conversion matrix also carries a load-tolerant performance smoke test,
ignored by default so normal CI (`cargo test --locked`) never runs timing
assertions on shared or heavily loaded runners. Run it explicitly:

```sh
cargo test --test matrix conversion_matrix_within_perf_budget -- --ignored
```

It times each supported pair on its canonical fixture against a generous
per-pair ceiling (default 10,000 ms) and a total ceiling (default 120,000 ms),
overridable with `CLARICLE_PERF_PAIR_BUDGET_MS` and
`CLARICLE_PERF_TOTAL_BUDGET_MS`.

### Vector lane (`svg`, `emf`, `cgm`, `pdf`, `ps`, `wmf`)

Every ordered vector pair composes `source -> Drawing -> target` through the
`ToDrawing` / `FromDrawing` projections; WMF has both a `ToDrawing` playback
and a `FromDrawing` writer:

| format | source decode `ToDrawing` | target encode `FromDrawing` |
|--------|---------------------------|-----------------------------|
| `svg`  | `eikogram-svg` (`SvgSource`, the emfsvg-parity ingest) | `eikogram-svg` (`Document::from_drawing`, `EmfsvgSvgBuilder` profile) |
| `emf`  | `eikogram-emf` 0.1.2 | `eikogram-emf` 0.1.2 (`drawing_to_emf`) |
| `cgm`  | `eikogram-cgm` 0.1.2 (binary and clear-text encodings) | `eikogram-cgm` 0.1.2 |
| `pdf`  | `eikogram-pdf` 0.1.3 (first page by default; `convert_page` selects any page) | `eikogram-pdf` 0.1.3 (`drawing_to_document`, `to_bytes`) |
| `ps`   | `eikogram-ps` 0.1.7 (PS/EPS source, first page) | `eikogram-ps` 0.1.7 (`drawing_to_postscript`) |
| `wmf`  | `eikogram-emf` 0.1.2 (`wmf::parse`, `eikogram::wmf::playback`; standard and placeable WMF) | `eikogram-emf` 0.1.2 (`eikogram::wmf::drawing_to_wmf`, placeable WMF) |

WMF playback records what the drawing model cannot express as stable `wmf-*`
loss codes in the same `LossReport`, and a whole-projection playback failure
(a degenerate placeable box or a standard WMF with nothing drawn) answers
`Error::Projection` with the `wmf-playback` entry. The WMF writer lowers a
drawing to a placeable WMF and records what WMF cannot express under the
stable `wmf-lower-*` codes while still returning the bytes; a drawing whose
canvas is not a finite positive area answers `Error::Projection` with
`wmf-write-bounds`.

`convert_page(bytes, from, to, page)` is the additive multi-page source
selection entry point: `page` is a zero-based page index. `page = 0`
delegates to `convert` for every source format (byte-identical result).
PDF sources select the page from the document's page tree (through
`eikogram_pdf::Page` and `eikogram_pdf::page_to_drawing`) and compose the
same drawing, raster and QR target lanes as `convert`; the selected page is
faithful-or-loud exactly like `convert`'s PDF source. Out-of-range PDF pages
answer `Error::Projection` with the `page-out-of-range` loss entry, a
non-PDF source with `page > 0` answers `Error::Projection` with the
`page-selection-unsupported` loss entry, and invalid PDF bytes (including
encrypted input without a password) stay `Error::Decode`. The default
`convert` behaviour is unchanged: PDF sources still convert the first page.

### Raster lane (`png`, `dib`, `jpeg`, `webp`, `tiff`, `gif`, `bmp`, `avif`, `jxl`, `heic`, `psd`, `pnm`, `tga`, `qoi`, `dds`)

`Format::surface_caps` exposes the `eikopixel-caps` codec capability
declaration (`FormatCaps`: colour types, alpha, ICC, lossy, palette and
dimension limits) for each raster format; it returns `None` for the vector
and matrix formats.

`psd` projects through `eikopixel-psd` 0.1.0: decode parses the PSD/PSB
stream (`PsdDocument::parse`) and takes the stored merged composite
(`PsdDocument::merged_surface`; a layered document records
`layers_flattened`, a placeholder merged composite `no_real_merged_data`, and
layer effects `layer_effects_dropped` — the hub never composites layers), and
encode writes a flattened PSD/PSB from the surface (`FromSurface for
PsdDocument`, embedding any surface ICC profile as resource 1039). The
`eikopixel-psd` loss codes compose into the hub's report through the same
`code: detail` lift as the codec crates.

`png <-> dib` composes through the `eikopixel` 0.1 `Surface` with the
published `eikopixel-png` 0.2.2 and `eikopixel-dib` 0.1.1 format models
(`ToSurface` / `FromSurface`). The twelve published raster codec crates —
`eikopixel-jpeg` 0.1.0, `eikopixel-webp` 0.1.0, `eikopixel-tiff` 0.1.0,
`eikopixel-gif` 0.1.0, `eikopixel-bmp` 0.1.0, `eikopixel-avif` 0.1.0,
`eikopixel-jxl` 0.1.0, `eikopixel-heic` 0.1.0, `eikopixel-pnm` 0.1.0,
`eikopixel-tga` 0.1.0, `eikopixel-qoi` 0.1.0 and `eikopixel-dds` 0.1.0 —
implement the codec contract (`decode` / `encode` with
`EncodeOptions::default()` and a loss report) over the `eikopixel` 0.2.1
`Surface`: JPEG encodes at quality 85 with 4:2:0 chroma subsampling, WebP
defaults to lossless, TIFF to uncompressed, GIF/BMP to their default
palette/depth choices, AVIF encodes lossily at quality 80 (speed 6, alpha
quality 80), JPEG XL defaults to lossless at distance 0 (effort 2), HEIC
encodes lossily at quality 80 in YCbCr 4:2:0 with the medium speed preset,
Netpbm writes binary P5/P6/PAM, TGA writes run-length encoded images, QOI is
lossless and DDS writes uncompressed textures. Because `eikopixel-png`,
`eikopixel-dib`, `eikogram` and `eikomatrix-qr` still depend on the
`eikopixel` 0.1 line, the hub bridges the two surface models at that
boundary: the 0.1 layout vocabulary is a subset of the 0.2 vocabulary (the
lift is total), and the reverse projection reduces 16-bit channels to 8-bit
high bytes (`bit_depth_reduced`) and converts CMYK to RGB
(`colorspace_converted`).

Every vector source (`svg`, `emf`, `cgm`, `pdf`, `ps`, `wmf`) -> any raster
target (`png`, `dib`, `jpeg`, `webp`, `tiff`, `gif`, `bmp`, `avif`, `jxl`,
`heic`, `psd`, `pnm`, `tga`, `qoi`, `dds`) composes
`source -> Drawing -> Surface -> target` through the `eikogram` 0.1.8
rasterization lane (`eikogram::raster::rasterize`, the `raster` feature) at
scale 1.0 with a transparent background (or the `ConvertOptions::background`
colour): the `eikogram-svg`/`eikogram-emf`/`eikogram-cgm`/`eikogram-pdf`/
`eikogram-ps`/`eikogram-emf` WMF drawing projection, then the rasterizer,
then the target's surface projection (`eikopixel-png` / `eikopixel-dib`) or
codec encoder (`eikopixel-jpeg` / `eikopixel-webp` / `eikopixel-tiff` /
`eikopixel-gif` / `eikopixel-bmp` / `eikopixel-avif` / `eikopixel-jxl` /
`eikopixel-heic` / `eikopixel-pnm` / `eikopixel-tga` / `eikopixel-qoi` /
`eikopixel-dds` with `EncodeOptions::default()`, or `eikopixel-psd`'s
`FromSurface`).

Every raster source (`png`, `dib`, `jpeg`, `webp`, `tiff`, `gif`, `bmp`,
`avif`, `jxl`, `heic`, `psd`, `pnm`, `tga`, `qoi`, `dds`) ->
vector target (`svg`, `emf`, `cgm`, `pdf`, `ps`, `wmf`) composes
`source -> Surface -> Drawing -> target` through the `eikogram` 0.1.8 tracing
lane (`eikogram::tracing::trace`, the `tracing` feature) with the default
`TracingOptions` (exact colours, exact pixel-boundary polygons, transparent
pixels as background) or the `ConvertOptions::tracing` mapping: the source's
surface projection or codec decoder, then the tracer, then the vector
target's `FromDrawing` projection. Decode losses (the codec crates'
`LossReport`), surface-bridge losses, and the tracing loss report compose
ahead of the target projection's losses.

Every raster -> raster pair decodes the source to the surface and encodes the
target, composing the decode and encode loss reports in order; codec
decode/encode failures answer `Error::Decode` / `Error::Serialize` with the
crate's message.

### Conversion options (`convert_with_options`, `convert_page_with_options`)

`ConvertOptions` is the additive option-carrying form of `convert` (the
`ConvertOptions::default()` result delegates to `convert`, so default bytes
and loss reports are unchanged):

| option | applies to | effect |
|--------|------------|--------|
| `resize: Option<ResizeOptions>` | the `eikopixel` surface of raster lanes (raster -> raster, raster -> vector, vector -> raster, matrix surface lane) | `width`/`height`/`scale` and the `eikopixel::ResampleMethod` (`nearest`, `bilinear`, `bicubic` default, `bicubic-smoother`, `bicubic-sharper`, `bicubic-automatic`, `lanczos3`, `preserve-details`); `width` or `height` alone preserves the aspect ratio; the resampler's report (`precision_reduced`, `layout_converted`, `range_clamped`) composes into the conversion report |
| `color: Option<ColorOptions>` | the `eikopixel` surface of raster lanes | `intent` (`perceptual`, `relative` default, `saturation`, `absolute`), `black_point_compensation` (default false), `target` (`srgb` default via `eikopixel_cms::SurfaceCmsExt::convert_to_rgb8`, or a built-in `eikopixel-cms` profile id such as `display-p3`, `adobe-rgb-compat`, `prophoto-compat`, `rec2020`, `coated-cmyk` via `convert_color_space`); the colour-management report (`profile_missing`, `profile_invalid`, `profile_unsupported`, `colorspace_converted`, `bit_depth_reduced`, `alpha_dropped`, `palette_expanded`) composes into the conversion report |
| `tracing: Option<TraceOptions>` | raster -> vector | a `preset` (`exact`, `auto-color`, `high-fidelity-photo`, `low-fidelity-photo`, `three-colors`, `six-colors`, `sixteen-colors`, `shades-of-gray`, `black-and-white-logo`, `sketched-art`, `silhouettes`, `line-art`, `technical-drawing`, `outline`, `flat-logo`, by id or display name), `mode` (`exact`, `black-and-white`, `grayscale`, `color`) and explicit `TracingOptions` overrides (`alpha_threshold`, `simplify_tolerance`, `max_colors`, `min_region_area`, `colors`, `color_detail`, `threshold`, `noise`, `paths`, `corners`, `snap_curves_to_lines`, `shapes`, `strokes`, `fills`, `stroke_width`, `ignore_white`) mapped onto `eikogram::TracingOptions` |
| `background: Option<[u8; 4]>` | vector -> raster | straight-alpha RGBA-8 background colour passed to the `eikogram` rasterizer (`RasterOptions::background`); default is a transparent background |

Options that name a stage a pair does not pass through are validated and
then ignored. Invalid option values (a non-positive or non-finite scale, a
`scale` combined with `width`/`height`, zero dimensions, an unknown colour
target, an unknown tracing preset or mode) answer `Error::InvalidOption`
before the source bytes are decoded. `convert_page_with_options` applies the
same options to the selected PDF page's target lane.

### Matrix lane (`qr`)

The QR lane composes through the `eikomatrix` 0.1.1 matrix-symbol super-model:
`eikomatrix-qr` 0.1.2 projects a `QrMatrix` to and from `eikomatrix::Matrix`
(`ToMatrix` / `FromMatrix`), to and from the Eikogram Drawing Model
(`ToDrawing` / `FromDrawing`, module-unit shapes), and to and from the
`eikopixel` pixel surface (`ToSurface` / `FromSurface`). A raster source —
`png`, `dib`, `psd`, or any of the codec formats (`jpeg`, `webp`, `tiff`,
`gif`, `bmp`, `avif`, `jxl`, `heic`, `pnm`, `tga`, `qoi`, `dds`) — decodes
to the pixel surface
and is expanded to RGBA-8 for `eikomatrix_qr::from_surface`; `qr` -> raster
encodes the symbol surface through the target's surface projection or codec
encoder.

**The `qr` byte representation.** A QR symbol is a module matrix, not a file
format, so its bytes are ambiguous; the hub fixes one canonical form:
`Format::Qr` bytes are the standalone PNG rendering of the symbol —
`eikomatrix_qr::to_png` with default options (4 pixels per module, the
symbol's quiet zone, opaque black on white). That form round-trips: the PNG
is decoded through the `eikopixel` surface and `eikomatrix_qr::from_surface`
samples the module grid back. SVG input reaches the symbol through the
drawing model: `svg -> qr` runs `SvgSource::to_drawing` and then
`QrMatrix::from_drawing` (the drawing must hold one filled shape per dark
module on a uniform quiet zone, as `qr -> svg` emits it). The standalone SVG
text of `eikomatrix_qr::to_svg` is an output rendering only and is not a hub
input; `qr -> svg` emits the hub's standard SVG through the drawing model
(`QrMatrix::to_drawing`, then the `eikogram-svg` projection).

### Not yet wired

* Same-format pairs are not conversions and answer `Error::Unsupported`.
  Every other ordered pair of the 22 formats is wired (WMF has both playback
  and a writer).

## Loss semantics

The hub returns target bytes with any losses from PostScript input, WMF
playback, WMF lowering, and PDF output, in projection order. A PS program without
`showpage` uses its implicit page. For binary EPS, the hub reads the program
section specified by the header. Legacy comment bytes are accepted while the
program itself must decode as UTF-8. Invalid program text and parse failures
return `Error::Decode`. For WMF, a malformed metafile or a damaged record
stream answers `Error::Decode`; recoverable playback losses ride the
`LossReport` next to the converted bytes.

When a projection cannot produce a result, or a strict projection would
lose information, the hub returns `Error::Projection` with the `LossReport`.
Some common sources of projection loss are:

* `svg -> cgm` and `svg -> pdf` — CGM refuses device-space fields
  (`cgm-lower-draw-field`). PDF records omitted device paint
  (`run-device-paint`) alongside the document;
* `emf -> cgm` — the EMF projection carries stroke line style
  (`cgm-lower-line-style`); a `pdf -> cgm` conversion with stroke state is
  loud for the same reason;
* `cgm -> pdf` — circles and ellipses lower as cubic Béziers
  (`shape-approximated`);
* `emf -> qr` — the EMF projection lowers the drawing to path bodies the
  matrix projection does not recover as module shapes (`empty-matrix`);
  `qr -> ps` lowers the symbol's rectangles as paths (`shape-approximated`);
  every other `qr` pair is faithful for a matrix-symbol source;
* `svg -> ps` — the SVG ingest carries device-space paint and shape
  provenance the PostScript lowering refuses (`run-device-paint`,
  `shape-approximated`, `empty-paint`); `emf -> ps` splits a combined
  fill/stroke run (`paint-split`); `ps` sources report losses for content
  the drawing does not model (`operator-unsupported`,
  `color-space-cmyk`, `fill-rule`, `page-multiple`);
* `wmf` sources — WMF playback records the stable `wmf-*` loss codes for
  what the drawing model cannot express (`wmf-record-unsupported`,
  `wmf-escape-unsupported`, `wmf-version-unsupported`,
  `wmf-map-mode-unsupported`, `wmf-text-options-unsupported`,
  `wmf-pen-style-unsupported`, and the rest of the WMF loss-code table)
  while still returning the drawing; `wmf -> ps` lowers the rectangle shape
  as its path (`shape-approximated`), and a whole-projection playback
  failure refuses with `wmf-playback`;
* `wmf` targets — the WMF writer records what WMF cannot express under
  `wmf-lower-*` codes (`wmf-lower-canvas`, `wmf-lower-coordinate`,
  `wmf-lower-transform`, `wmf-lower-clip`, `wmf-lower-state`,
  `wmf-lower-paint`, `wmf-lower-fill`, `wmf-lower-pattern`,
  `wmf-lower-opacity`, `wmf-lower-stroke`, `wmf-lower-dash`,
  `wmf-lower-text`, `wmf-lower-image`, `wmf-lower-path`,
  `wmf-lower-objects`) while still returning the bytes; a non-finite or
  non-positive canvas refuses with `wmf-write-bounds`;
* page selection (`convert_page`) — an out-of-range PDF page index answers
  `page-out-of-range` (the detail names the requested page and the document's
  page count) and `page > 0` on a non-PDF source answers
  `page-selection-unsupported`; both are `Error::Projection` with no output;
* every vector -> raster pair — content the rasterizer does not model (text
  runs, embedded images, pattern and hatch fills, `clip-from-path`) answers
  the rasterizer's loss code (`text`, `image`, `pattern-fill`, `hatch-fill`,
  `clip-from-path`);
* the raster codec formats (`jpeg`, `webp`, `tiff`, `gif`, `bmp`, `avif`,
  `jxl`, `heic`, `pnm`, `tga`, `qoi`, `dds`) — the
  codec crates' stable loss codes compose into the hub report:
  `lossy_compression` (every JPEG, AVIF and lossy HEIC encode/decode, and
  every JPEG XL decode of a VarDCT/XYB frame; JPEG XL's default distance-0
  encode is lossless), `alpha_dropped` (JPEG/24-bit BMP), `chroma_subsampling`
  (JPEG and HEIC 4:2:0/4:2:2), `metadata_dropped`, `bit_depth_reduced`,
  `animation_first_frame_only`,
  `multi_page_first_page_only`, `associated_alpha`, `palette_quantisation`,
  `alpha_binarized`, `colorspace_converted` (CMYK to RGB),
  `precision_reduced`, `range_clamped`, `non_finite_values` and
  `mip_levels_dropped`. An entry
  without the codecs' `code: detail` prefix is recorded as `codec-loss`; the
  surface bridge records `bit_depth_reduced` / `colorspace_converted` when a
  16-bit or CMYK surface crosses into the 0.1-line projections;
* `psd` sources — the stored merged-composite projection records the
  `eikopixel-psd` stable loss codes: `layers_flattened`,
  `layer_effects_dropped`, `no_real_merged_data`, `bit_depth_reduced`,
  `bit_depth_converted`, `colorspace_converted`, `alpha_dropped` and
  `decode_failed`; a colour mode or bit depth with no surface representation
  refuses with `unsupported_colorspace` / `unsupported_bit_depth`, and a
  surface `eikopixel-psd` cannot encode refuses with
  `unsupported_colorspace` / `unsupported_dimensions` (an entry without the
  `code: detail` prefix is recorded as `codec-loss`);
* every raster -> vector pair — the tracer reports what the pixel grid cannot
  represent: partial-alpha pixels (`partial-alpha`), more distinct colours
  than the colour-band threshold (`color-bands`), dropped small regions
  (`small-region`), exhausted contour or vertex budgets (`polygon-limit`,
  `vertex-limit`), and a non-sRGB colour space (`color-space`). A surface the
  tracer refuses (zero extent, oversized, malformed, invalid options)
  answers `Error::Projection` with the tracing error's code and detail;
* [`ConvertOptions`] — `resize` records the resampler's codes
  (`precision_reduced`, `layout_converted`, `range_clamped`), `color`
  records the `eikopixel-cms` codes (`profile_missing`, `profile_invalid`,
  `profile_unsupported`, `colorspace_converted`, `bit_depth_reduced`,
  `alpha_dropped`, `palette_expanded`), and an invalid option value answers
  `Error::InvalidOption` before decoding.

## WebAssembly bindings

`claricle-wasm/` is the wasm-bindgen binding crate over the hub: `convert`
(converted bytes + loss report), `convertWithOptions` (the additive
`ConvertOptions` object: `resize`, `color`, `tracing`, `background`),
`convertPage` (zero-based page selection
for multi-page PDF sources, same result shape), `convertPageWithOptions`
(page selection with options), `supports`, `formats`,
`conform` (diagnostics-v1 report) and `repair` (deterministic SVG repair:
repaired bytes, fixes and changed flag), with structured JS error mapping. Its
pure-Rust surface (`claricle-wasm/src/api.rs`) is unit-tested natively; see
`claricle-wasm/README.md` for the full JavaScript surface and build notes.

### npm (Node.js)

```sh
npm install claricle
```

```js
const {
  convert, convertWithOptions, convertPage, convertPageWithOptions,
  supports, formats, conform, repair,
} = require("claricle");

formats();                  // ["svg", "emf", "cgm", "pdf", "ps", "wmf", "png", "dib", "jpeg", "webp", "tiff", "gif", "bmp", "avif", "jxl", "heic", "psd", "pnm", "tga", "qoi", "dds", "qr"]
supports("svg", "png");    // true
supports("png", "svg");    // true (raster -> vector tracing)
const { bytes, loss } = convert(inputBytes, "svg", "png");
// bytes: Uint8Array; loss: { faithful, entries: [{ code, detail }] }
const resized = convertWithOptions(inputBytes, "svg", "png", { resize: { scale: 2 } });
const second = convertPage(multiPagePdfBytes, "pdf", "svg", 1); // zero-based page index
const secondScaled = convertPageWithOptions(multiPagePdfBytes, "pdf", "png", 1, { resize: { width: 50 } });
const report = conform(pdfBytes, "pdf", "pdfa4"); // diagnostics-v1 report
const fixed = repair(svgBytes, "svg");
// fixed: { bytes: Uint8Array, fixes: [{ code, message, details }], changed: boolean }
```

The npm package (`claricle` 0.1.0) ships the wasm-bindgen `nodejs`
build (`claricle_wasm.js`, `claricle_wasm.d.ts`, `claricle_wasm_bg.wasm`).
Byte inputs and outputs are `Uint8Array`s (a Node `Buffer` works too); the
wasm API does not use base64.

### Browser and bundlers

The npm default entry is the Node.js build. For browsers, build the `web`
(ES module + `init()`) or `bundler` target with the build script:

```sh
claricle-wasm/scripts/build-npm.sh --target web      # -> claricle-wasm/pkg-web/
claricle-wasm/scripts/build-npm.sh --target bundler  # -> claricle-wasm/pkg-bundler/
```

```js
import init, { convert, convertWithOptions, convertPage, convertPageWithOptions, supports, formats, conform, repair } from "./pkg-web/claricle_wasm.js";
await init();
const { bytes, loss } = convert(inputBytes, "svg", "png");
```

The `bundler` target is an ES module for bundlers with WebAssembly ESM
imports (e.g. webpack 5); it needs no explicit `init()`.

### Loss report and conformance

`convert` returns `{ bytes: Uint8Array, loss: { faithful, entries: [{ code,
detail }] } }`: `faithful: true` means nothing was lost (`entries: []`);
`faithful: false` lists the recorded losses in projection order while still
returning the converted bytes when the target can be produced (e.g.
`svg -> pdf` records `run-device-paint`). When a projection refuses what it
cannot carry, `convert` throws a `ProjectionError` (`err.kind =
"projection"`) whose `err.loss` is the same report; unknown format names
throw `ArgumentError`, same-format pairs `UnsupportedConversion`, bad input
`DecodeError`, and an invalid `ConvertOptions` value throws `ArgumentError`
with `kind: "invalid_option"` and `detail`. `conform(bytes, format, profile?)` runs the Rust lens (`pdf`:
`pdfa4`, `pdfua2`, `wtpdf`, default `structural`; `cgm`: `webcgm21`; `ps`:
`postscript-level-1`, `postscript-level-2`, `postscript-level-3`, default
from the source's `%%LanguageLevel`; `svg`: `svg_2_secure_static`, alias
`svg-secure-static`, default `svg_2_secure_static`; `png`: `png`, aliases
`png-1.2` and `png1`, default `png`, report profile id `png-1.2`; `emf`:
`emf` (default), `emf-strict`, `emf-tolerant`, report profile id equal to
the resolved profile name) and
returns the diagnostics-v1 report object; formats without a lens throw
`NoConformLens`, an unknown profile `UnknownProfile`. `repair(bytes, format)`
returns `{ bytes: Uint8Array, fixes: [{ code, message, details }], changed }`
for SVG (`svg.illegal_character_removed`, `svg.xml_declaration_position`,
`svg.namespace_declaration_added`, `lucid_namespace_fix`, `remove_external_css`,
`style_promotion`, `enable_background_removal`, `inkscape_namespace_removal`,
`viewbox_generation` — the pre-pass plus the safe Ruby remediation allowlist);
a no-op returns the input bytes verbatim, a non-SVG format throws `NoRepair`
(`kind: "no_repair"`) and malformed SVG throws `DecodeError`. See
`claricle-wasm/README.md` for the complete error table and loss codes.

### Size and build

The single `claricle_wasm_bg.wasm` contains the whole hub (all format
models, the raster/tracing lanes and the PDF/CGM/PostScript/SVG/PNG/EMF conformance
lenses) with no
per-format tree shaking (`claricle_wasm_bg.wasm` was 2.41 MiB after
wasm-bindgen and 2.05 MiB after optional `wasm-opt -Oz` in the 0.1.0 build;
the `npm pack` tarball is 847 kB). Serve the wasm with
`Content-Type: application/wasm` and gzip/brotli compression in browsers.

```sh
cargo test -p claricle-wasm --locked
claricle-wasm/scripts/build-npm.sh      # builds claricle-wasm/pkg (gitignored)
node claricle-wasm/js/smoke.mjs         # full-matrix Node smoke test
```

The build needs the `wasm32-unknown-unknown` target, a wasm-bindgen CLI
matching the crate version in `Cargo.lock` (`cargo install wasm-bindgen-cli
--version 0.2.132 --locked`), and a wasm32-capable C compiler for `libz-sys`
(Homebrew LLVM clang/llvm-ar on macOS, or clang/llvm-ar on Linux — the build
script auto-detects the macOS toolchain and CI installs the Ubuntu packages).

## MCP server

`claricle-mcp/` is the Model Context Protocol server over the hub: a
library plus the `claricle-mcp` binary serving newline-delimited JSON-RPC
2.0 over MCP's stdio transport. It exposes five tools — `claricle_formats`
(the format catalog and the `supports` matrix), `claricle_supports`
(`{from, to} -> {supported}`), `claricle_convert` (`{bytes_base64, from, to, page?, options?}`
-> converted `bytes_base64` plus the loss report; optional zero-based `page`
selects a PDF page and optional `options` is a `ConvertOptions` JSON object:
`resize`, `color`, `tracing`, `background`), `claricle_conform`
(`{bytes_base64, format, profile?}` -> diagnostics-v1 report) and
`claricle_repair` (`{bytes_base64, format}` -> repaired `bytes_base64`,
`fixes` and `changed`) — with
structured `isError` tool results mapping the hub's `Unsupported` /
`Decode` / `Projection` / `Serialize` / `NoConformLens` / `UnknownProfile` /
`NoRepair` / `InvalidOption`
errors to stable `kind`/`class`/`message` bodies. See
`claricle-mcp/README.md` for the tool schemas, client configuration and
examples.

```sh
cargo test -p claricle-mcp
cargo build -p claricle-mcp --release
```
