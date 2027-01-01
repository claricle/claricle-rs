# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Photocraft adoption E13 (claricle/claricle#29): the hub, MCP and wasm
  surfaces now wire the published dependency crates -- eikogram 0.1.8,
  eikogram-svg 0.2.4, eikogram-emf 0.1.2 (with the WMF writer), eikogram-ps
  0.1.7, eikogram-pdf 0.1.3 and eikopixel 0.2.1 -- plus the new raster codec
  crates eikopixel-pnm 0.1.0, eikopixel-tga 0.1.0, eikopixel-qoi 0.1.0,
  eikopixel-dds 0.1.0, eikopixel-cms 0.1.0 and eikopixel-caps 0.1.0
  (eikopixel-psd 0.1.0 remains wired as Format::Psd).

- New raster formats Format::Pnm, Format::Tga, Format::Qoi and Format::Dds
  (decoding to and encoding from the eikopixel 0.2 Surface through the
  codec crates' decode/encode with default EncodeOptions). They join every
  raster/vector/matrix lane (source and target, tracing, rasterization, QR),
  compose the codec loss reports, and are registered in the conversion
  ledger, README matrix, MCP FORMATS/formats payload and wasm formats().
  Hub matrix is now 22 formats / 484 ordered pairs (462 supported, 22
  unsupported same-format pairs).

- WMF target writer: eikogram-emf 0.1.2's eikogram_emf::eikogram::wmf::
  drawing_to_wmf backs Format::Wmf, so has_writer is true for Wmf and every
  pair targeting WMF is wired (drawing -> drawing, vector -> raster
  rasterization, raster -> WMF tracing and QR -> WMF). WMF lowering losses
  (wmf-lower-*) compose into the LossReport; a non-finite/non-positive
  canvas refuses with wmf-write-bounds. WMF playback and conform are
  unchanged; wmf -> wmf stays unsupported.

- Additive ConvertOptions: convert_with_options and
  convert_page_with_options (plus convertWithOptions / convertPageWithOptions
  in wasm and the optional options argument of the MCP claricle_convert
  tool). ConvertOptions::default() delegates to convert/convert_page, so
  default bytes and loss reports are unchanged. Options: pixel-surface
  resize (scale or width/height, ResampleMethod, eikopixel::resample),
  colour management (ColorIntent, black_point_compensation, srgb
  convert_to_rgb8 or a built-in eikopixel-cms profile via
  SurfaceCmsExt::convert_color_space), raster -> vector tracing preset /
  mode / TracingOptions overrides mapped onto eikogram::TracingOptions, and
  a vector -> raster background colour (RasterOptions::background). Loss
  reports compose into the conversion report; invalid option values answer
  the new Error::InvalidOption (kind invalid_option, class ArgumentError in
  the MCP and wasm error surfaces). README, MCP and wasm docs, tests and
  the conversion-matrix ledger updated.

- C2PA-compatible manifest lane (claricle/claricle#207): embed_c2pa(bytes,
  format, C2paManifest) and validate_c2pa(bytes, format) write and verify a
  deterministic JUMBF manifest store (c2pa/c2ma/c2as/c2cl/c2cs, CBOR
  assertions c2pa.actions.v2, c2pa.hash.data and claricle.receipt) for PNG
  (caBX chunk hard binding), JPEG (APP11 JPEG XT hard binding) and PDF
  (Base64 soft-binding comment before startxref). Binds an optional
  conversion receipt by SHA-256, records converted/transcoded/repackaged/
  created actions and tool info, verifies claim assertion hashes and the
  asset SHA-256, and reports tampering as Error::C2paHashMismatch. Unsigned
  claim signature (no COSE/cert chain); new Error variants
  C2paUnsupportedFormat, NoC2paManifest, C2paMalformed and C2paHashMismatch
  mapped in the MCP and wasm error surfaces; sha2 added as a direct
  dependency (already transitively locked).

- PSD/PSB raster format in the hub: Format::Psd through eikopixel-psd 0.1.0
  (default eikopixel feature). Decode parses the PSD/PSB document and
  projects its stored merged composite (PsdDocument::merged_surface; loud
  layers_flattened / layer_effects_dropped / no_real_merged_data and the
  crate's bit-depth/colour/alpha loss codes); encode writes a flattened
  PSD/PSB from the surface (eikopixel::FromSurface for PsdDocument). PSD
  joins every raster/vector/matrix lane: PSD -> raster, raster -> PSD,
  PSD -> vector tracing, vector -> PSD rasterization and QR <-> PSD; PSD -> PSD
  and PSD -> WMF stay unsupported. Hub matrix is now 18 formats / 324 ordered
  pairs (289 supported, 35 unsupported) with MCP and wasm surfaces updated.

- Multi-page PDF source selection: convert_page(bytes, from, to, page) selects
  a zero-based PDF page through eikogram-pdf page_to_drawing and composes the
  existing vector/raster/QR target lanes; out-of-range pages return
  Error::Projection with loss page-out-of-range (non-PDF page > 0:
  page-selection-unsupported). Exposed as the optional page argument of the
  claricle_convert MCP tool and the wasm convertPage export.

### Added

- EMF conformance in the hub: Format::Emf now runs the claricle EMF lens
  (profiles emf, emf-strict, emf-tolerant) with 23 requirement ids covering
  header fields, record framing, EOF, trailing/unframed bytes, parse
  recovery and bounds limits, returning diagnostics-v1 reports; MCP and
  wasm conform surfaces include the EMF profiles.

### Added

- PNG conformance in the hub: Format::Png now runs the claricle PNG lens
  (profiles png, png-1.2, png1; report id png-1.2) with 80 requirement ids
  covering signature, IHDR/PLTE/IDAT/IEND/tRNS/APNG chunk ordering, fields,
  CRC, multiplicity and bounds limits, returning diagnostics-v1 reports;
  MCP and wasm conform surfaces include the PNG profile.

### Added

- SVG conformance in the hub: Format::Svg now runs the eikogram-svg 0.2.3
  SVG 2 Candidate Recommendation secure-static lens (default profile
  svg_2_secure_static, alias svg-secure-static) returning diagnostics-v1
  reports for script/animation/interaction processing features and external
  references. MCP and wasm conform surfaces include the SVG profiles.

### Added

- The Rust hub SVG repair now mirrors the Ruby safe remediation allowlist:
  lucid_namespace_fix, inkscape_namespace_removal, remove_external_css,
  style_promotion, enable_background_removal and malformed viewBox repair
  in viewbox_generation, with Ruby-shaped remediation/targets/changes fix
  details and deterministic ordering.

### Added

- Deterministic SVG repair in the hub: claricle::repair / RepairOutcome /
  RepairFix implements svg.illegal_character_removed,
  svg.xml_declaration_position, svg.namespace_declaration_added and
  viewbox_generation with no-op identity, Error::NoRepair for non-SVG and
  Decode errors for malformed/oversize input. Exposed as the
  claricle_repair MCP tool and the claricle-wasm repair export.

### Added

- AVIF, JPEG XL and HEIC raster formats in the hub via eikopixel-avif,
  eikopixel-jxl and eikopixel-heic 0.1.0. Hub matrix is now 17 formats /
  289 ordered pairs (256 supported, 33 unsupported): vector -> raster,
  raster -> vector tracing, raster <-> raster and QR <-> raster across all
  raster codecs. Coverage ledger regenerated (148 faithful, 86 lossy,
  22 refused) with MCP and wasm surfaces updated.

### Added

- Raster codec formats in the hub: Format::Jpeg, Format::Webp, Format::Tiff,
  Format::Gif and Format::Bmp (eikopixel 0.2 Surface lane over the
  eikopixel-jpeg/webp/tiff/gif/bmp 0.1.0 codecs). Hub matrix is now 14
  formats / 196 ordered pairs (169 supported): vector -> all raster targets,
  raster -> vector tracing, raster <-> raster, QR <-> raster. Coverage
  ledger regenerated (124 faithful, 26 lossy, 19 refused, 27 unsupported)
  with MCP and wasm surfaces updated.

### Added

- WMF as a source format: Format::Wmf converts WMF -> SVG, EMF, CGM, PDF,
  PS, PNG, DIB and QR through the eikogram-emf 0.1.1 WMF playback with
  composed loss reports; target-WMF is unsupported.
- PostScript conformance in the hub: claricle::conform for Format::Ps runs
  the eikogram-ps 0.1.6 lens with profiles postscript-level-1/2/3 (EPS
  binary wrappers unwrapped; language level resolved from %%LanguageLevel).
- Conversion coverage ledger extended to 9 formats / 81 rows (64 supported,
  17 unsupported) with updated matrix gate tests, MCP and wasm surfaces.

### Added

- Raster -> vector conversions in the hub: Png/Dib -> Svg/Emf/Cgm/Pdf/Ps now
  trace through the eikogram 0.1.4 `tracing` feature (eikopixel Surface ->
  eikogram Drawing) and compose through the existing vector target lanes,
  with composed decode/trace/target LossReports.
- `claricle-wasm` wasm-bindgen binding crate and `claricle-mcp` stdio MCP
  server in the workspace; eikopixel-png lockfile updated to 0.2.2 (wasm
  zlib allocator fix).

### Changed

- Use the renamed `eikogram-ps` 0.1.4 crate (was `eikogram-postscript` 0.1.3).

### Other

- Release
- Add the hub convert C ABI (claricle_v1_*) ([#194](https://github.com/eikogram/eikogram-svg-ruby/pull/194))

### Other

- Add the hub convert C ABI (claricle_v1_*) ([#194](https://github.com/eikogram/eikogram-svg-ruby/pull/194))

### Other

- Updated the following local packages: eikogram-svg
