# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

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
