//! # claricle — the claricle hub
//!
//! The single conversion entry point over the format models and the
//! Eikogram Drawing Model (EKM): conversion is always composition through
//! the super-models (claricle/claricle#125):
//!
//! ```text
//! eikogram-svg -> eikogram -> eikogram-emf     (SVG -> EMF)
//! eikogram-emf -> eikogram -> eikogram-svg     (EMF -> SVG)
//! eikogram-emf::wmf <-> eikogram               (WMF projection: playback + writer)
//! eikogram-cgm -> eikogram                     (CGM projection)
//! eikogram-pdf -> eikogram                     (PDF projection)
//! eikogram-ps -> eikogram                      (PostScript projection)
//! eikogram -> eikogram::raster -> eikopixel    (vector -> rasterization)
//! eikopixel -> eikogram::tracing -> eikogram   (raster -> vector tracing)
//! eikopixel-png <-> eikopixel <-> eikopixel-dib (PNG <-> DIB raster lane)
//! eikopixel-jpeg/webp/tiff/gif/bmp/avif/jxl/heic/pnm/tga/qoi/dds -> eikopixel (codec raster lane)
//! eikopixel-psd <-> eikopixel                 (PSD raster lane)
//! eikomatrix-qr -> eikomatrix -> eikogram / eikopixel (QR lane)
//! ```
//!
//! [`convert`] takes the bytes, the source [`Format`], and the target
//! [`Format`], and answers the converted bytes plus a
//! [`LossReport`] (faithful or loud). [`convert_page`] is the additive
//! multi-page source selection entry point: it takes the same arguments plus
//! a zero-based page index, selecting a page from a PDF source (page 0
//! converts exactly as [`convert`] does); a non-PDF source answers page 0
//! through [`convert`] and a loud `page-selection-unsupported` projection
//! loss for any other page, and an out-of-range PDF page answers a loud
//! `page-out-of-range` projection loss.
//!
//! [`convert_with_options`] and [`convert_page_with_options`] are the
//! additive option-carrying forms: they take a [`ConvertOptions`] value
//! covering pixel-surface resizing (`eikopixel::resample`), colour
//! management (`eikopixel-cms` `SurfaceCmsExt`), raster -> vector tracing
//! presets/options (mapped onto [`eikogram::TracingOptions`]) and a
//! rasterization background colour. `ConvertOptions::default()` delegates to
//! [`convert`] / [`convert_page`], so default-conversion bytes and reports
//! are unchanged.
//!
//! [`conform`] takes the bytes, the source [`Format`], and an optional
//! profile, and runs the format's Rust conformance lens
//! (`eikogram_pdf::conform`, `eikogram_cgm::conform`,
//! `eikogram_ps::conform`, `eikogram_svg::conform`, and the hub's own
//! [`png_conform`] and [`emf_conform`] modules) returning a
//! diagnostics-v1 [`lens_core::Report`]. A format with no Rust lens answers
//! [`Error::NoConformLens`], never a fake pass.
//!
//! [`repair`] takes the bytes and the source [`Format`] and applies the
//! deterministic SVG repair (the well-formedness pre-pass plus the safe
//! Ruby remediation allowlist: namespace cleanup, external CSS removal,
//! style promotion, disallowed attribute removal and viewBox generation),
//! returning a [`RepairOutcome`] with the repaired bytes, the applied
//! fixes, and whether anything changed. Other formats answer
//! [`Error::NoRepair`].
//!
//! [`embed_c2pa`] and [`validate_c2pa`] implement the C2PA-compatible
//! manifest lane ([`c2pa`]): a deterministic JUMBF/CBOR manifest store with
//! a SHA-256 `c2pa.hash.data` binding, a `c2pa.actions.v2` action assertion,
//! and an optional `claricle.receipt` assertion binding a conversion
//! receipt. PNG (`caBX` chunk) and JPEG (APP11 JPEG XT segments) use C2PA
//! hard bindings; PDF uses a claricle soft-binding comment before
//! `startxref`. Validation verifies the claim assertion hashes and the
//! asset hash and reports tampering loudly ([`Error::C2paHashMismatch`]).
//! The manifest is unsigned: no COSE claim signature or certificate chain
//! is produced or validated (see [`C2paSignature`]).
//!
//! ## Format coverage
//!
//! The vector lane composes every implemented pair through the Eikogram
//! Drawing Model ([`ToDrawing`] / [`FromDrawing`]); the raster lane composes
//! through the `eikopixel` pixel surface (`ToSurface` / `FromSurface`) and
//! the `eikogram` tracing projection (`eikogram::tracing::trace`); the
//! matrix lane composes through the `eikomatrix` matrix-symbol super-model
//! (`ToMatrix` / `FromMatrix`) and the QR projections onto the drawing and
//! surface super-models.
//!
//! | from \ to | `svg` | `emf` | `cgm` | `pdf` | `ps` | `wmf` | `png` | `dib` | `jpeg` | `webp` | `tiff` | `gif` | `bmp` | `avif` | `jxl` | `heic` | `psd` | `pnm` | `tga` | `qoi` | `dds` | `qr` |
//! |-----------|-------|-------|-------|-------|------|-------|-------|-------|--------|--------|--------|-------|-------|--------|-------|--------|-------|-------|-------|-------|-------|------|
//! | `svg`     | —     | YES   | YES   | YES   | YES  | YES   | YES   | YES   | YES    | YES    | YES    | YES   | YES   | YES    | YES   | YES    | YES   | YES   | YES   | YES   | YES   | YES  |
//! | `emf`     | YES   | —     | YES   | YES   | YES  | YES   | YES   | YES   | YES    | YES    | YES    | YES   | YES   | YES    | YES   | YES    | YES   | YES   | YES   | YES   | YES   | YES  |
//! | `cgm`     | YES   | YES   | —     | YES   | YES  | YES   | YES   | YES   | YES    | YES    | YES    | YES   | YES   | YES    | YES   | YES    | YES   | YES   | YES   | YES   | YES   | YES  |
//! | `pdf`     | YES   | YES   | YES   | —     | YES  | YES   | YES   | YES   | YES    | YES    | YES    | YES   | YES   | YES    | YES   | YES    | YES   | YES   | YES   | YES   | YES   | YES  |
//! | `ps`      | YES   | YES   | YES   | YES   | —    | YES   | YES   | YES   | YES    | YES    | YES    | YES   | YES   | YES    | YES   | YES    | YES   | YES   | YES   | YES   | YES   | YES  |
//! | `wmf`     | YES   | YES   | YES   | YES   | YES  | —     | YES   | YES   | YES    | YES    | YES    | YES   | YES   | YES    | YES   | YES    | YES   | YES   | YES   | YES   | YES   | YES  |
//! | `png`     | YES   | YES   | YES   | YES   | YES  | YES   | —     | YES   | YES    | YES    | YES    | YES   | YES   | YES    | YES   | YES    | YES   | YES   | YES   | YES   | YES   | YES  |
//! | `dib`     | YES   | YES   | YES   | YES   | YES  | YES   | YES   | —     | YES    | YES    | YES    | YES   | YES   | YES    | YES   | YES    | YES   | YES   | YES   | YES   | YES   | YES  |
//! | `jpeg`    | YES   | YES   | YES   | YES   | YES  | YES   | YES   | YES   | —      | YES    | YES    | YES   | YES   | YES    | YES   | YES    | YES   | YES   | YES   | YES   | YES   | YES  |
//! | `webp`    | YES   | YES   | YES   | YES   | YES  | YES   | YES   | YES   | YES    | —      | YES    | YES   | YES   | YES    | YES   | YES    | YES   | YES   | YES   | YES   | YES   | YES  |
//! | `tiff`    | YES   | YES   | YES   | YES   | YES  | YES   | YES   | YES   | YES    | YES    | —      | YES   | YES   | YES    | YES   | YES    | YES   | YES   | YES   | YES   | YES   | YES  |
//! | `gif`     | YES   | YES   | YES   | YES   | YES  | YES   | YES   | YES   | YES    | YES    | YES    | —     | YES   | YES    | YES   | YES    | YES   | YES   | YES   | YES   | YES   | YES  |
//! | `bmp`     | YES   | YES   | YES   | YES   | YES  | YES   | YES   | YES   | YES    | YES    | YES    | YES   | —     | YES    | YES   | YES    | YES   | YES   | YES   | YES   | YES   | YES  |
//! | `avif`    | YES   | YES   | YES   | YES   | YES  | YES   | YES   | YES   | YES    | YES    | YES    | YES   | YES   | —      | YES   | YES    | YES   | YES   | YES   | YES   | YES   | YES  |
//! | `jxl`     | YES   | YES   | YES   | YES   | YES  | YES   | YES   | YES   | YES    | YES    | YES    | YES   | YES   | YES    | —      | YES    | YES   | YES   | YES   | YES   | YES   | YES  |
//! | `heic`    | YES   | YES   | YES   | YES   | YES  | YES   | YES   | YES   | YES    | YES    | YES    | YES   | YES   | YES    | YES   | —     | YES   | YES   | YES   | YES   | YES   | YES  |
//! | `psd`     | YES   | YES   | YES   | YES   | YES  | YES   | YES   | YES   | YES    | YES    | YES    | YES   | YES   | YES    | YES   | YES    | —     | YES   | YES   | YES   | YES   | YES  |
//! | `pnm`     | YES   | YES   | YES   | YES   | YES  | YES   | YES   | YES   | YES    | YES    | YES    | YES   | YES   | YES    | YES   | YES    | YES   | —     | YES   | YES   | YES   | YES  |
//! | `tga`     | YES   | YES   | YES   | YES   | YES  | YES   | YES   | YES   | YES    | YES    | YES    | YES   | YES   | YES    | YES   | YES    | YES   | YES   | —     | YES   | YES   | YES  |
//! | `qoi`     | YES   | YES   | YES   | YES   | YES  | YES   | YES   | YES   | YES    | YES    | YES    | YES   | YES   | YES    | YES   | YES    | YES   | YES   | YES   | —     | YES   | YES  |
//! | `dds`     | YES   | YES   | YES   | YES   | YES  | YES   | YES   | YES   | YES    | YES    | YES    | YES   | YES   | YES    | YES   | YES    | YES   | YES   | YES   | YES   | —     | YES  |
//! | `qr`      | YES   | YES   | YES   | YES   | YES  | YES   | YES   | YES   | YES    | YES    | YES    | YES   | YES   | YES    | YES   | YES    | YES   | YES   | YES   | YES   | YES   | —    |
//!
//! * **Vector (`Svg`, `Emf`, `Cgm`, `Pdf`, `Ps`, `Wmf`)** — every ordered pair
//!   composes `source -> Drawing -> target`: SVG through the `eikogram-svg`
//!   0.2.4 projection, EMF and WMF through `eikogram-emf` 0.1.2 (EMF and WMF
//!   playback into the drawing model, and the WMF writer
//!   `eikogram_emf::eikogram::wmf::drawing_to_wmf` for targets), CGM through
//!   `eikogram-cgm` 0.1.2, PDF through `eikogram-pdf` 0.1.3 (first page by
//!   default; [`convert_page`] selects any page), and PostScript (PS and EPS
//!   source) through `eikogram-ps` 0.1.7 (first page). WMF input accepts
//!   standard and placeable metafiles; WMF output is a placeable WMF whose
//!   lowering reports what WMF cannot express under the stable
//!   `wmf-lower-*` codes (and refuses a non-finite or non-positive canvas
//!   with `wmf-write-bounds`). CGM input accepts both the binary and the
//!   clear-text encodings.
//! * **Raster (`Png`, `Dib`, `Jpeg`, `Webp`, `Tiff`, `Gif`, `Bmp`, `Avif`,
//!   `Jxl`, `Heic`, `Psd`, `Pnm`, `Tga`, `Qoi`, `Dds`)** — the hub's raster
//!   surface is the `eikopixel` 0.2 [`Surface`](eikopixel::Surface). The
//!   published codec crates — `eikopixel-jpeg` 0.1.0, `eikopixel-webp`
//!   0.1.0, `eikopixel-tiff` 0.1.0, `eikopixel-gif` 0.1.0, `eikopixel-bmp`
//!   0.1.0, `eikopixel-avif` 0.1.0, `eikopixel-jxl` 0.1.0, `eikopixel-heic`
//!   0.1.0, `eikopixel-pnm` 0.1.0, `eikopixel-tga` 0.1.0, `eikopixel-qoi`
//!   0.1.0 and `eikopixel-dds` 0.1.0 — decode to and encode from it with
//!   `EncodeOptions::default()` (JPEG quality 85 with 4:2:0 chroma
//!   subsampling, WebP lossless, TIFF uncompressed, GIF/BMP defaults, AVIF
//!   lossy quality 80 at speed 6 with alpha quality 80, JPEG XL lossless at
//!   distance 0 with effort 2, HEIC lossy quality 80 in YCbCr 4:2:0 at
//!   medium speed, Netpbm binary P5/P6/PAM, TGA run-length encoded, QOI
//!   lossless and DDS uncompressed), and their decode/encode `LossReport`s
//!   compose into the hub's report. `Psd` projects through `eikopixel-psd`
//!   0.1.0: decode parses the PSD/PSB document and projects its stored merged
//!   composite (`PsdDocument::merged_surface`, never a layer composite; a
//!   layered document records `layers_flattened`, plus `layer_effects_dropped`
//!   when layers carry effects, and a placeholder merged composite records
//!   `no_real_merged_data`), and encode writes a flattened PSD/PSB from the
//!   surface (`eikopixel::FromSurface for PsdDocument`, with any surface ICC
//!   profile embedded as resource 1039; a non-opaque alpha surface is written
//!   as one `Composite` layer plus its merged composite). `Png` and `Dib`
//!   still project through the `eikopixel-png` 0.2.2 and `eikopixel-dib`
//!   0.1.1 models on the `eikopixel` 0.1 line (as do `eikogram` and
//!   `eikomatrix-qr`); the hub bridges the two surface models at that
//!   boundary, lifting 0.1 layouts totally and reducing 16-bit channels
//!   (`bit_depth_reduced`) or converting CMYK (`colorspace_converted`) on the
//!   way back. Vector -> raster composes
//!   `source -> Drawing -> Surface -> target` through the `eikogram`
//!   rasterization lane (`eikogram::raster::rasterize`, the `raster` feature)
//!   at scale 1.0 with a transparent background (or the
//!   [`ConvertOptions::background`] colour); it is faithful or loud like
//!   every other pair. Raster -> vector composes
//!   `source -> Surface -> Drawing -> target`: the `eikopixel` surface is
//!   traced through the `eikogram` tracing lane (`eikogram::tracing::trace`,
//!   the `tracing` feature) with the default [`eikogram::TracingOptions`] —
//!   exact colours, exact pixel-boundary polygons, transparent pixels as
//!   background — or the [`ConvertOptions::tracing`] mapping — and the
//!   resulting drawing is projected into the vector
//!   target through the vector lane's `FromDrawing` projection. Decode
//!   losses, surface-bridge losses and the tracing loss report compose ahead
//!   of the target projection's losses. Raster -> raster composes
//!   `source -> Surface -> target`, merging the decode and encode reports in
//!   order.
//! * **Matrix (`Qr`)** — the QR lane composes through the `eikomatrix`
//!   matrix-symbol super-model: `eikomatrix-qr` 0.1.2 projects a `QrMatrix`
//!   to and from `eikomatrix::Matrix` (`ToMatrix` / `FromMatrix`), to and
//!   from the Eikogram Drawing Model (`ToDrawing` / `FromDrawing`,
//!   module-unit shapes), and to and from the `eikopixel` pixel surface
//!   (`ToSurface` / `FromSurface`). `Qr` therefore converts to and from
//!   every vector and raster format the hub wires, `Qr <-> Svg` and
//!   `Qr <-> Png` rounding through the symbol itself. A raster source —
//!   `Png`, `Dib` or any codec format — decodes to the pixel surface and is
//!   expanded to RGBA-8 for `eikomatrix_qr::from_surface`; `Qr` -> raster
//!   encodes the symbol surface through the target's surface projection or
//!   codec encoder.
//!
//!   **The `Qr` byte representation.** A QR symbol is a module matrix, not
//!   a file format, so its bytes are ambiguous; the hub fixes one canonical
//!   form: [`Format::Qr`] bytes are the standalone PNG rendering of the
//!   symbol — `eikomatrix_qr::to_png` with default options (4 pixels per
//!   module, the symbol's quiet zone, opaque black on white). That form
//!   round-trips: the PNG is decoded through the `eikopixel` surface and
//!   `eikomatrix_qr::from_surface` samples the module grid back. SVG input
//!   reaches the symbol the other way, through the drawing model:
//!   `svg -> qr` runs `SvgSource::to_drawing` and then
//!   `QrMatrix::from_drawing` (the drawing must hold one filled shape per
//!   dark module on a uniform quiet zone, as `qr -> svg` emits it). The
//!   standalone SVG text of `eikomatrix_qr::to_svg` is an output rendering
//!   only and is not a hub input; `qr -> svg` emits the hub's standard SVG
//!   through the drawing model.
//!
//! PS/EPS input and PDF output carry recoverable losses in the [`LossReport`]
//! alongside the converted bytes; WMF playback and WMF output record their
//! `wmf-*` / `wmf-lower-*` losses (an unsupported record, escape, version,
//! palette or text option; a lowered feature WMF cannot express) the same
//! way, and a WMF whole-projection playback failure answers
//! [`Error::Projection`] with the `wmf-playback` entry (a malformed record
//! stream answers [`Error::Decode`]). Failed projections answer
//! [`Error::Projection`]. Same-format pairs answer [`Error::Unsupported`];
//! every other pair has a writer on the target side.
//!
//! The table marks the pairs wired in the hub; each pair is faithful when
//! the source drawing carries only what the target can express. With the
//! published projections some pairs report losses for ordinary content:
//!
//! * `svg -> cgm` refuses device-space fields (`cgm-lower-draw-field`).
//!   `svg -> pdf` reports omitted device paint (`run-device-paint`);
//! * `emf -> cgm` — the EMF projection carries stroke line style
//!   (`cgm-lower-line-style`), as does a PDF page with stroke state
//!   (`pdf -> cgm` for stroked content);
//! * `cgm -> pdf` — circles and ellipses lower as cubic Béziers
//!   (`shape-approximated`);
//! * `emf -> qr` — the EMF projection lowers the drawing to path bodies the
//!   matrix projection does not recover as module shapes (`empty-matrix`);
//!   `qr -> ps` lowers the symbol's rectangles as paths
//!   (`shape-approximated`); every other `qr` pair is faithful for a
//!   matrix-symbol source;
//! * `svg -> ps` — the SVG ingest carries device-space paint and shape
//!   provenance the PostScript lowering refuses (`run-device-paint`,
//!   `shape-approximated`, `empty-paint`); `emf -> ps` splits a combined
//!   fill/stroke run (`paint-split`); `ps` sources report losses for content
//!   the drawing does not model (`operator-unsupported`,
//!   `color-space-cmyk`, `fill-rule`, `page-multiple`);
//! * `wmf` sources — WMF playback records the `wmf-*` codes for what the
//!   drawing model cannot express (`wmf-record-unsupported`,
//!   `wmf-escape-unsupported`, `wmf-version-unsupported`,
//!   `wmf-map-mode-unsupported`, `wmf-text-options-unsupported`,
//!   `wmf-pen-style-unsupported`, and the rest of the stable WMF loss-code
//!   table) while still returning the drawing; a whole-projection playback
//!   failure refuses with `wmf-playback`. `wmf` targets — the WMF writer
//!   records what WMF cannot express under `wmf-lower-*` codes
//!   (`wmf-lower-canvas`, `wmf-lower-coordinate`, `wmf-lower-transform`,
//!   `wmf-lower-clip`, `wmf-lower-state`, `wmf-lower-paint`,
//!   `wmf-lower-fill`, `wmf-lower-pattern`, `wmf-lower-opacity`,
//!   `wmf-lower-stroke`, `wmf-lower-dash`, `wmf-lower-text`,
//!   `wmf-lower-image`, `wmf-lower-path`, `wmf-lower-objects`) while still
//!   returning the bytes; a drawing whose canvas is not a finite positive
//!   area refuses with `wmf-write-bounds`;
//! * [`convert_page`] page selection — a PDF page index past the document's
//!   last page answers `page-out-of-range`, and a non-PDF source with
//!   `page > 0` answers `page-selection-unsupported` (both
//!   [`Error::Projection`], with no output);
//! * every vector -> raster pair — content the rasterizer does not model
//!   (text runs, embedded images, pattern and hatch fills, `clip-from-path`)
//!   answers the rasterizer's loss code (`text`, `image`, `pattern-fill`,
//!   `hatch-fill`, `clip-from-path`);
//! * the raster codec formats (`jpeg`, `webp`, `tiff`, `gif`, `bmp`, `avif`,
//!   `jxl`, `heic`, `pnm`, `tga`, `qoi`, `dds`) — the codec crates' stable
//!   loss codes compose into the hub report: `lossy_compression`,
//!   `alpha_dropped`, `chroma_subsampling`, `metadata_dropped`,
//!   `bit_depth_reduced`, `animation_first_frame_only`,
//!   `multi_page_first_page_only`, `associated_alpha`, `palette_quantisation`,
//!   `alpha_binarized`, `colorspace_converted`, `precision_reduced`,
//!   `range_clamped`, `non_finite_values` and `mip_levels_dropped`; an entry
//!   without the codecs' `code: detail` prefix is recorded as `codec-loss`;
//! * `psd` sources — the PSD/PSB merged-composite projection records the
//!   `eikopixel-psd` 0.1.0 stable loss codes for what the stored composite
//!   could not keep: `layers_flattened`, `layer_effects_dropped`,
//!   `no_real_merged_data`, `bit_depth_reduced`, `bit_depth_converted`,
//!   `colorspace_converted`, `alpha_dropped`, and `decode_failed`; a
//!   document whose colour mode or bit depth has no surface representation
//!   refuses with `unsupported_colorspace` / `unsupported_bit_depth`, and a
//!   surface `eikopixel-psd` cannot encode (indexed-8, a colour space that
//!   contradicts the colour type, or zero/over-limit dimensions) refuses
//!   with `unsupported_colorspace` / `unsupported_dimensions`; an entry
//!   without the `code: detail` prefix is recorded as `codec-loss`;
//! * every raster -> vector pair — the tracer records what the pixel grid
//!   cannot represent: partial-alpha pixels (`partial-alpha`), more distinct
//!   colours than the colour-band threshold (`color-bands`), dropped small
//!   regions (`small-region`), exhausted contour or vertex budgets
//!   (`polygon-limit`, `vertex-limit`), and a non-sRGB colour space
//!   (`color-space`). A surface the tracer refuses to trace (zero extent,
//!   oversized, malformed, or invalid options) answers [`Error::Projection`]
//!   with the tracing error's code and detail;
//! * [`ConvertOptions`] — a `resize` records the resampler's stable codes
//!   (`precision_reduced`, `layout_converted`, `range_clamped`); a `color`
//!   conversion records the `eikopixel-cms` codes (`profile_missing`,
//!   `profile_invalid`, `profile_unsupported`, `colorspace_converted`,
//!   `bit_depth_reduced`, `alpha_dropped`, `palette_expanded`); invalid
//!   option values (a non-positive scale, a `width`/`height`/`scale`
//!   conflict, an unknown tracing preset/mode or colour target) answer
//!   [`Error::InvalidOption`].

use std::borrow::Cow;
use std::fmt;

use eikomatrix_qr::QrMatrix;
use eikopixel::{ResampleMethod, ResampleOptions};
use eikopixel_01::{FromSurface, ToSurface};
use eikopixel_cms::{
    BlackPointCompensation, Builtin as CmsBuiltin, Intent as CmsIntent, SurfaceCmsExt,
};
use serde::{Deserialize, Serialize};

/// The diagnostics-v1 report model [`conform`] returns
/// (`eikogram::diagnostics`; formerly the standalone lens-core crate).
pub use eikogram::diagnostics as lens_core;
pub use eikogram::{Drawing, FromDrawing, LossEntry, LossReport, ToDrawing};
pub use eikogram_svg::eikogram::SvgSource;
pub use eikogram_svg::{Document as SvgDocument, Error as SvgError, Profile as SvgProfile};
pub use eikopixel::FormatCaps;

mod repair;
pub use repair::{repair, RepairFix, RepairOutcome, REPAIR_MAX_BYTES, SVG_NAMESPACE};

pub mod c2pa;
pub use c2pa::{
    embed_c2pa, validate_c2pa, C2paAction, C2paBinding, C2paManifest, C2paSignature,
    C2paValidationReport, C2PA_MAX_MANIFEST_BYTES,
};
pub mod emf_conform;
pub mod graphics;
pub mod png_conform;

pub use graphics::{
    convert_webp_to_png, image_metrics, rasterize_svg, svg_to_pdf, ImageMetrics, SvgRasterOptions,
};

/// A supported vector/raster/matrix format on the hub's boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Format {
    Svg,
    Emf,
    Cgm,
    Pdf,
    Ps,
    /// Standard or placeable Windows Metafile (WMF): playback through
    /// `eikogram-emf` 0.1.2 (`eikogram_emf::eikogram::wmf::playback`) as a
    /// source and the `eikogram-emf` 0.1.2 WMF writer
    /// (`eikogram_emf::eikogram::wmf::drawing_to_wmf`) as a target.
    Wmf,
    Png,
    Dib,
    /// The published raster codec crates: JPEG, WebP, TIFF, GIF, BMP, AVIF,
    /// JPEG XL and HEIC (all projected through the `eikopixel` 0.2 pixel
    /// surface).
    Jpeg,
    Webp,
    Tiff,
    Gif,
    Bmp,
    Avif,
    Jxl,
    Heic,
    /// Adobe Photoshop PSD/PSB through `eikopixel-psd` 0.1.0: the stored
    /// merged composite as the source and a flattened PSD/PSB as the target
    /// (both projected through the `eikopixel` 0.2 pixel surface).
    Psd,
    /// Netpbm (PBM/PGM/PPM/PAM/PFM) through `eikopixel-pnm` 0.1.0 (the
    /// `eikopixel` 0.2 pixel surface).
    Pnm,
    /// Truevision Targa (TGA) through `eikopixel-tga` 0.1.0 (the `eikopixel`
    /// 0.2 pixel surface).
    Tga,
    /// Quite OK Image (QOI) through `eikopixel-qoi` 0.1.0 (the `eikopixel`
    /// 0.2 pixel surface).
    Qoi,
    /// DirectDraw Surface (DDS) through `eikopixel-dds` 0.1.0 (the
    /// `eikopixel` 0.2 pixel surface).
    Dds,
    /// A QR symbol; the bytes are the standalone PNG rendering of the
    /// symbol (`eikomatrix_qr::to_png` with default options).
    Qr,
}

impl Format {
    /// The format's lower-case name (`svg`, `emf`, `cgm`, `pdf`, `ps`, `wmf`,
    /// `png`, `dib`, `jpeg`, `webp`, `tiff`, `gif`, `bmp`, `avif`, `jxl`,
    /// `heic`, `psd`, `pnm`, `tga`, `qoi`, `dds`, `qr`).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Format::Svg => "svg",
            Format::Emf => "emf",
            Format::Cgm => "cgm",
            Format::Pdf => "pdf",
            Format::Ps => "ps",
            Format::Wmf => "wmf",
            Format::Png => "png",
            Format::Dib => "dib",
            Format::Jpeg => "jpeg",
            Format::Webp => "webp",
            Format::Tiff => "tiff",
            Format::Gif => "gif",
            Format::Bmp => "bmp",
            Format::Avif => "avif",
            Format::Jxl => "jxl",
            Format::Heic => "heic",
            Format::Psd => "psd",
            Format::Pnm => "pnm",
            Format::Tga => "tga",
            Format::Qoi => "qoi",
            Format::Dds => "dds",
            Format::Qr => "qr",
        }
    }

    /// Whether this format is a vector format (it projects to the Eikogram
    /// Drawing Model).
    #[must_use]
    pub fn is_vector(self) -> bool {
        matches!(
            self,
            Format::Svg | Format::Emf | Format::Cgm | Format::Pdf | Format::Ps | Format::Wmf
        )
    }

    /// Whether this format is a raster format (it projects to the `eikopixel`
    /// pixel surface).
    #[must_use]
    pub fn is_raster(self) -> bool {
        matches!(
            self,
            Format::Png
                | Format::Dib
                | Format::Jpeg
                | Format::Webp
                | Format::Tiff
                | Format::Gif
                | Format::Bmp
                | Format::Avif
                | Format::Jxl
                | Format::Heic
                | Format::Psd
                | Format::Pnm
                | Format::Tga
                | Format::Qoi
                | Format::Dds
        )
    }

    /// Whether this format is a matrix format (it projects to the
    /// `eikomatrix` matrix-symbol super-model).
    #[must_use]
    pub fn is_matrix(self) -> bool {
        matches!(self, Format::Qr)
    }

    /// Whether the hub wires an eikogram drawing projection for this format.
    /// Both directions are wired for [`Format::Wmf`]: playback into the
    /// drawing model and the WMF writer.
    #[must_use]
    pub fn has_drawing_projection(self) -> bool {
        matches!(
            self,
            Format::Svg | Format::Emf | Format::Cgm | Format::Pdf | Format::Ps | Format::Wmf
        )
    }

    /// Whether the hub wires a serializer into this format (it can be a
    /// conversion target). Every hub format has a writer; only the
    /// same-format pairs remain unconvertible.
    #[must_use]
    pub fn has_writer(self) -> bool {
        true
    }

    /// Whether the hub wires an `eikopixel` pixel-surface projection for this
    /// format.
    #[must_use]
    pub fn has_surface_projection(self) -> bool {
        self.is_raster()
    }

    /// The `eikopixel-caps` codec capability declaration for a raster format
    /// (alpha, ICC, lossy, palette and dimension limits), or `None` for a
    /// vector or matrix format.
    #[must_use]
    pub fn surface_caps(self) -> Option<FormatCaps> {
        let caps_format = match self {
            Format::Png => eikopixel_caps::Format::Png,
            Format::Dib => eikopixel_caps::Format::Dib,
            Format::Jpeg => eikopixel_caps::Format::Jpeg,
            Format::Webp => eikopixel_caps::Format::Webp,
            Format::Tiff => eikopixel_caps::Format::Tiff,
            Format::Gif => eikopixel_caps::Format::Gif,
            Format::Bmp => eikopixel_caps::Format::Bmp,
            Format::Pnm => eikopixel_caps::Format::Pnm,
            Format::Tga => eikopixel_caps::Format::Tga,
            Format::Qoi => eikopixel_caps::Format::Qoi,
            Format::Dds => eikopixel_caps::Format::Dds,
            Format::Avif => eikopixel_caps::Format::Avif,
            Format::Jxl => eikopixel_caps::Format::Jxl,
            Format::Heic => eikopixel_caps::Format::Heic,
            _ => return None,
        };
        Some(eikopixel_caps::caps(caps_format))
    }

    /// Whether the hub wires an `eikomatrix` matrix-symbol projection for
    /// this format.
    #[must_use]
    pub fn has_matrix_projection(self) -> bool {
        matches!(self, Format::Qr)
    }

    /// Whether the hub has a Rust conformance lens for this format
    /// (composed by [`conform`]).
    #[must_use]
    pub fn has_conform_lens(self) -> bool {
        matches!(
            self,
            Format::Pdf | Format::Cgm | Format::Ps | Format::Svg | Format::Png | Format::Emf
        )
    }
}

impl fmt::Display for Format {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// The hub's conversion and conformance failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// No conversion is implemented for this pair yet.
    Unsupported { from: Format, to: Format },
    /// The input bytes could not be decoded as the source format.
    Decode { format: Format, detail: String },
    /// A super-model projection failed (the report says why).
    Projection { loss: LossReport },
    /// The target format serializer refused the projected drawing.
    Serialize { format: Format, detail: String },
    /// A [`ConvertOptions`] value is invalid or names an unknown
    /// resize/colour/tracing option.
    InvalidOption { detail: String },
    /// The format has no Rust conformance lens in the hub.
    NoConformLens { format: Format },
    /// The named profile is not defined by the format's conformance lens.
    UnknownProfile { format: Format, profile: String },
    /// The format has no deterministic repair in the hub (repair is SVG-only).
    NoRepair { format: Format },
    /// A graphics helper could not decode or measure the supplied image.
    Image { detail: String },
    /// The format has no C2PA manifest binding in the hub (PNG, JPEG and PDF
    /// have one).
    C2paUnsupportedFormat { format: Format },
    /// No C2PA manifest store was found in the asset.
    NoC2paManifest { format: Format },
    /// The C2PA manifest store is malformed or exceeds a hub limit.
    C2paMalformed { format: Format, detail: String },
    /// The C2PA hash binding does not match the asset bytes (the asset was
    /// modified after the manifest was embedded).
    C2paHashMismatch {
        format: Format,
        expected: String,
        actual: String,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Unsupported { from, to } => {
                let reason = if from == to {
                    "source and target are the same format"
                } else {
                    "no projection connects this pair yet"
                };
                write!(
                    f,
                    "conversion {from} -> {to} is not implemented in the claricle hub ({reason})"
                )
            }
            Error::Decode { format, detail } => {
                write!(f, "cannot decode {format} input: {detail}")
            }
            Error::Projection { loss } => write!(f, "projection failed: {loss}"),
            Error::Serialize { format, detail } => {
                write!(f, "cannot serialize {format} output: {detail}")
            }
            Error::InvalidOption { detail } => {
                write!(f, "invalid conversion option: {detail}")
            }
            Error::NoConformLens { format } => {
                write!(f, "no Rust conform lens for {format}")
            }
            Error::UnknownProfile { format, profile } => {
                let known = conform_profiles(*format);
                if known.is_empty() {
                    write!(f, "unknown profile `{profile}` for {format}")
                } else {
                    write!(
                        f,
                        "unknown profile `{profile}` for {format}: known profiles: {}",
                        known.join(", ")
                    )
                }
            }
            Error::NoRepair { format } => {
                write!(f, "format {format} is not supported for repair")
            }
            Error::Image { detail } => write!(f, "image error: {detail}"),
            Error::C2paUnsupportedFormat { format } => {
                write!(f, "format {format} has no C2PA manifest binding")
            }
            Error::NoC2paManifest { format } => {
                write!(f, "no C2PA manifest found in {format} input")
            }
            Error::C2paMalformed { format, detail } => {
                write!(f, "malformed C2PA manifest in {format} input: {detail}")
            }
            Error::C2paHashMismatch {
                format,
                expected,
                actual,
            } => write!(
                f,
                "C2PA hash mismatch in {format} input: manifest binds {expected}, asset hashes to {actual}"
            ),
        }
    }
}

impl std::error::Error for Error {}

// ---------------------------------------------------------------------------
// Additive conversion options: ConvertOptions.
// ---------------------------------------------------------------------------

/// The resampling filter of [`ResizeOptions`] (the `eikopixel`
/// [`ResampleMethod`](eikopixel::ResampleMethod) set).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ResizeMethod {
    /// Nearest neighbour.
    Nearest,
    /// Bilinear interpolation.
    Bilinear,
    /// Keys bicubic (the default `eikopixel::ResampleMethod::Bicubic`).
    #[default]
    Bicubic,
    /// Photoshop's Bicubic Smoother.
    BicubicSmoother,
    /// Photoshop's Bicubic Sharper.
    BicubicSharper,
    /// Photoshop's Bicubic Automatic.
    BicubicAutomatic,
    /// Lanczos-3 (accepts `lanczos3` or `lanczos-3`).
    #[serde(alias = "lanczos-3")]
    Lanczos3,
    /// Photoshop's Preserve Details.
    PreserveDetails,
}

impl ResizeMethod {
    /// The `eikopixel` resampling filter.
    #[must_use]
    pub fn to_resample_method(self) -> ResampleMethod {
        match self {
            ResizeMethod::Nearest => ResampleMethod::Nearest,
            ResizeMethod::Bilinear => ResampleMethod::Bilinear,
            ResizeMethod::Bicubic => ResampleMethod::Bicubic,
            ResizeMethod::BicubicSmoother => ResampleMethod::BicubicSmoother,
            ResizeMethod::BicubicSharper => ResampleMethod::BicubicSharper,
            ResizeMethod::BicubicAutomatic => ResampleMethod::BicubicAutomatic,
            ResizeMethod::Lanczos3 => ResampleMethod::Lanczos3,
            ResizeMethod::PreserveDetails => ResampleMethod::PreserveDetails,
        }
    }
}

/// The ICC rendering intent of a [`ColorOptions`] conversion.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ColorIntent {
    /// Perceptual intent.
    Perceptual,
    /// Relative colorimetric intent (the default).
    #[default]
    #[serde(alias = "relative-colorimetric", alias = "relativecolorimetric")]
    Relative,
    /// Saturation intent.
    Saturation,
    /// Absolute colorimetric intent.
    #[serde(alias = "absolute-colorimetric", alias = "absolutecolorimetric")]
    Absolute,
}

impl ColorIntent {
    /// The `eikopixel-cms` rendering intent.
    #[must_use]
    pub fn to_cms_intent(self) -> CmsIntent {
        match self {
            ColorIntent::Perceptual => CmsIntent::Perceptual,
            ColorIntent::Relative => CmsIntent::RelativeColorimetric,
            ColorIntent::Saturation => CmsIntent::Saturation,
            ColorIntent::Absolute => CmsIntent::AbsoluteColorimetric,
        }
    }
}

/// Pixel-surface resize applied before the target projection
/// (`eikopixel::resample`).
///
/// Give either `scale` or `width`/`height` (a missing dimension preserves
/// the source aspect ratio); the resample loss report (for example
/// `precision_reduced`) composes into the conversion's [`LossReport`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ResizeOptions {
    /// Target width in pixels (aspect-preserving when `height` is omitted).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    /// Target height in pixels (aspect-preserving when `width` is omitted).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// Scale factor applied to both source dimensions; mutually exclusive
    /// with `width`/`height`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale: Option<f64>,
    /// Resampling filter (default [`ResizeMethod::Bicubic`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub method: Option<ResizeMethod>,
}

impl ResizeOptions {
    fn validate(&self) -> Result<(), Error> {
        if self.scale.is_some() && (self.width.is_some() || self.height.is_some()) {
            return Err(Error::InvalidOption {
                detail: "resize: `scale` cannot be combined with `width`/`height`".into(),
            });
        }
        if self.scale.is_none() && self.width.is_none() && self.height.is_none() {
            return Err(Error::InvalidOption {
                detail: "resize requires `scale`, `width` or `height`".into(),
            });
        }
        if let Some(scale) = self.scale {
            if !scale.is_finite() || scale <= 0.0 {
                return Err(Error::InvalidOption {
                    detail: format!("resize scale must be a finite positive number, got {scale}"),
                });
            }
        }
        if self.width == Some(0) || self.height == Some(0) {
            return Err(Error::InvalidOption {
                detail: "resize dimensions must be non-zero".into(),
            });
        }
        Ok(())
    }

    /// Resolves the target `(width, height)` for a source surface of
    /// `width` x `height` pixels.
    fn dimensions(&self, width: u32, height: u32) -> Result<(u32, u32), Error> {
        let scaled = |value: u32, factor: f64| -> Result<u32, Error> {
            let result = (f64::from(value) * factor).round();
            if !result.is_finite() || result > f64::from(u32::MAX) {
                return Err(Error::InvalidOption {
                    detail: format!(
                        "resize produces a dimension outside the u32 range ({value} * {factor})"
                    ),
                });
            }
            Ok((result as u32).max(1))
        };
        if let Some(scale) = self.scale {
            return Ok((scaled(width, scale)?, scaled(height, scale)?));
        }
        match (self.width, self.height) {
            (Some(w), Some(h)) => Ok((w, h)),
            (Some(w), None) => {
                let factor = f64::from(w) / f64::from(width);
                Ok((w, scaled(height, factor)?))
            }
            (None, Some(h)) => {
                let factor = f64::from(h) / f64::from(height);
                Ok((scaled(width, factor)?, h))
            }
            (None, None) => Err(Error::InvalidOption {
                detail: "resize requires `scale`, `width` or `height`".into(),
            }),
        }
    }
}

/// Colour management applied to the pixel surface through `eikopixel-cms`
/// (`SurfaceCmsExt`) before the target projection.
///
/// The destination is `srgb` by default — `Surface::convert_to_rgb8`, which
/// yields sRGB RGB-8 — or any built-in `eikopixel-cms` profile id accepted
/// by [`eikopixel_cms::Builtin::from_id`] (for example `display-p3`,
/// `adobe-rgb-compat`, `prophoto-compat`, `rec2020`, `coated-cmyk`), which
/// converts into that profile's colour space with
/// `Surface::convert_color_space`. The colour-management loss report
/// (`profile_missing`, `colorspace_converted`, `alpha_dropped`,
/// `bit_depth_reduced`, `palette_expanded`, ...) composes into the
/// conversion's [`LossReport`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ColorOptions {
    /// ICC rendering intent (default [`ColorIntent::Relative`]).
    pub intent: ColorIntent,
    /// Black point compensation (default `false`).
    pub black_point_compensation: bool,
    /// Destination profile: `srgb` (the default, converting to sRGB RGB-8)
    /// or a built-in `eikopixel-cms` profile id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
}

impl ColorOptions {
    fn validate(&self) -> Result<(), Error> {
        let unknown = self
            .target
            .as_deref()
            .filter(|target| CmsBuiltin::from_id(target).is_none());
        if let Some(target) = unknown {
            return Err(Error::InvalidOption {
                detail: format!(
                    "unknown colour target `{target}`; expected `srgb` or a built-in eikopixel-cms profile id"
                ),
            });
        }
        Ok(())
    }
}

/// Options for the raster -> vector tracing lane, mapped onto
/// [`eikogram::TracingOptions`].
///
/// A `preset` applies a built-in [`eikogram::TracingPreset`]'s full option
/// set first (by preset id like `auto-color` or display name like
/// `Auto Color`); explicit fields override the preset.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TraceOptions {
    /// Built-in tracing preset id or display name (`exact`, `auto-color`,
    /// `high-fidelity-photo`, `low-fidelity-photo`, `three-colors`,
    /// `six-colors`, `sixteen-colors`, `shades-of-gray`,
    /// `black-and-white-logo`, `sketched-art`, `silhouettes`, `line-art`,
    /// `technical-drawing`, `outline`, `flat-logo`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    /// Tracing mode: `exact` (default), `black-and-white`, `grayscale` or
    /// `color`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    /// Alpha threshold: pixels at or below it are background.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alpha_threshold: Option<u8>,
    /// Douglas–Peucker simplification tolerance in pixels.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub simplify_tolerance: Option<f64>,
    /// Maximum number of palette colours.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_colors: Option<usize>,
    /// Minimum region area in pixels.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_region_area: Option<u32>,
    /// Palette colour count (`colors`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub colors: Option<u32>,
    /// Colour detail 0–100 (`color_detail`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color_detail: Option<f64>,
    /// Black and White luminance threshold (`threshold`, 0–255).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub threshold: Option<u8>,
    /// Noise floor in pixels (`noise`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub noise: Option<u32>,
    /// Paths fidelity 0–100 (`paths`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paths: Option<f64>,
    /// Corners sensitivity 0–100 (`corners`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub corners: Option<f64>,
    /// Snap nearly-straight curves to lines (`snap_curves_to_lines`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snap_curves_to_lines: Option<bool>,
    /// Emit recognised shapes exactly (`shapes`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shapes: Option<bool>,
    /// Trace thin components as stroked centre lines (`strokes`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strokes: Option<bool>,
    /// Trace areas as filled shapes (`fills`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fills: Option<bool>,
    /// Widest feature traced as a centre-line stroke, in pixels
    /// (`stroke_width`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stroke_width: Option<f64>,
    /// Leave out white / near-white areas (`ignore_white`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ignore_white: Option<bool>,
}

impl TraceOptions {
    /// Maps these options onto the `eikogram` tracing options.
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidOption`] for an unknown preset or mode name.
    pub fn to_tracing_options(&self) -> Result<eikogram::TracingOptions, Error> {
        let mut options = match &self.preset {
            Some(name) => {
                let preset = parse_trace_preset(name).ok_or_else(|| Error::InvalidOption {
                    detail: format!(
                        "unknown tracing preset `{name}`; expected exact, auto-color, \
                         high-fidelity-photo, low-fidelity-photo, three-colors, six-colors, \
                         sixteen-colors, shades-of-gray, black-and-white-logo, sketched-art, \
                         silhouettes, line-art, technical-drawing, outline or flat-logo"
                    ),
                })?;
                eikogram::TracingOptions::preset(preset)
            }
            None => eikogram::TracingOptions::default(),
        };
        if let Some(mode) = &self.mode {
            options.mode = parse_trace_mode(mode).ok_or_else(|| Error::InvalidOption {
                detail: format!(
                    "unknown tracing mode `{mode}`; expected exact, black-and-white, grayscale or color"
                ),
            })?;
        }
        if let Some(value) = self.alpha_threshold {
            options.alpha_threshold = value;
        }
        if let Some(value) = self.simplify_tolerance {
            options.simplify_tolerance = value;
        }
        if let Some(value) = self.max_colors {
            options.max_colors = Some(value);
        }
        if let Some(value) = self.min_region_area {
            options.min_region_area = value;
        }
        if let Some(value) = self.colors {
            options.colors = value;
        }
        if let Some(value) = self.color_detail {
            options.color_detail = value;
        }
        if let Some(value) = self.threshold {
            options.threshold = value;
        }
        if let Some(value) = self.noise {
            options.noise = value;
        }
        if let Some(value) = self.paths {
            options.paths = value;
        }
        if let Some(value) = self.corners {
            options.corners = value;
        }
        if let Some(value) = self.snap_curves_to_lines {
            options.snap_curves_to_lines = value;
        }
        if let Some(value) = self.shapes {
            options.shapes = value;
        }
        if let Some(value) = self.strokes {
            options.strokes = value;
        }
        if let Some(value) = self.fills {
            options.fills = value;
        }
        if let Some(value) = self.stroke_width {
            options.stroke_width = value;
        }
        if let Some(value) = self.ignore_white {
            options.ignore_white = value;
        }
        Ok(options)
    }
}

/// Parses a tracing preset id (`auto-color`) or display name (`Auto Color`).
fn parse_trace_preset(name: &str) -> Option<eikogram::TracingPreset> {
    use eikogram::TracingPreset;
    let key: String = name
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|character| {
            if character == '_' || character == ' ' {
                '-'
            } else {
                character
            }
        })
        .filter(|character| character.is_ascii_alphanumeric() || *character == '-')
        .collect();
    let preset = match key.as_str() {
        "exact" => TracingPreset::Exact,
        "auto-color" | "autocolor" | "auto-colour" => TracingPreset::AutoColor,
        "high-fidelity-photo" | "highfidelityphoto" => TracingPreset::HighFidelityPhoto,
        "low-fidelity-photo" | "lowfidelityphoto" => TracingPreset::LowFidelityPhoto,
        "three-color" | "three-colors" | "threecolors" | "3-color" | "3-colors" | "3colors" => {
            TracingPreset::ThreeColors
        }
        "six-color" | "six-colors" | "sixcolors" | "6-color" | "6-colors" | "6colors" => {
            TracingPreset::SixColors
        }
        "sixteen-color" | "sixteen-colors" | "sixteencolors" | "16-color" | "16-colors"
        | "16colors" => TracingPreset::SixteenColors,
        "shades-of-gray" | "shadesofgray" | "shades-of-grey" | "shadesofgrey" => {
            TracingPreset::ShadesOfGray
        }
        "black-and-white-logo" | "blackandwhitelogo" => TracingPreset::BlackAndWhiteLogo,
        "sketched-art" | "sketchedart" => TracingPreset::SketchedArt,
        "silhouettes" => TracingPreset::Silhouettes,
        "line-art" | "lineart" => TracingPreset::LineArt,
        "technical-drawing" | "technicaldrawing" => TracingPreset::TechnicalDrawing,
        "outline" => TracingPreset::Outline,
        "flat-logo" | "flatlogo" => TracingPreset::FlatLogo,
        _ => return TracingPreset::from_name(name),
    };
    Some(preset)
}

/// Parses a tracing mode name (`exact`, `black-and-white`, `grayscale`,
/// `color`).
fn parse_trace_mode(name: &str) -> Option<eikogram::TracingMode> {
    use eikogram::TracingMode;
    let key: String = name
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|character| {
            if character == '_' || character == ' ' {
                '-'
            } else {
                character
            }
        })
        .collect();
    match key.as_str() {
        "exact" => Some(TracingMode::Exact),
        "black-and-white" | "blackandwhite" | "black-white" | "bw" => {
            Some(TracingMode::BlackAndWhite)
        }
        "grayscale" | "greyscale" | "gray" | "grey" => Some(TracingMode::Grayscale),
        "color" | "colour" => Some(TracingMode::Color),
        _ => None,
    }
}

/// Additive conversion options for [`convert_with_options`] and
/// [`convert_page_with_options`].
///
/// `ConvertOptions::default()` delegates to [`convert`] / [`convert_page`],
/// so default-conversion bytes and loss reports are unchanged. Each field is
/// optional and applies only where the conversion passes through the
/// corresponding super-model stage:
///
/// * `resize` and `color` apply to the `eikopixel` pixel surface of every
///   raster lane (raster -> raster, raster -> vector, vector -> raster, and
///   the matrix surface lane) before the target projection;
/// * `tracing` applies to the raster -> vector tracing lane;
/// * `background` applies to vector -> raster rasterization (the
///   `eikogram` rasterizer's background colour).
///
/// The options serialize to JSON for the MCP server and the wasm binding.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ConvertOptions {
    /// Resize the pixel surface with `eikopixel::resample`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resize: Option<ResizeOptions>,
    /// Colour-manage the pixel surface with `eikopixel-cms`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<ColorOptions>,
    /// Tracing options for the raster -> vector lane.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tracing: Option<TraceOptions>,
    /// Straight-alpha RGBA-8 background colour behind the rasterized
    /// drawing for vector -> raster conversions (default: transparent).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background: Option<[u8; 4]>,
}

impl ConvertOptions {
    /// Whether every option is unset (the default conversion).
    #[must_use]
    pub fn is_default(&self) -> bool {
        self.resize.is_none()
            && self.color.is_none()
            && self.tracing.is_none()
            && self.background.is_none()
    }

    /// Validates the option values before any decoding work.
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidOption`] for a non-positive or non-finite
    /// resize scale, a `width`/`height`/`scale` conflict, an unknown colour
    /// target, or an unknown tracing preset or mode.
    pub fn validate(&self) -> Result<(), Error> {
        if let Some(resize) = &self.resize {
            resize.validate()?;
        }
        if let Some(color) = &self.color {
            color.validate()?;
        }
        if let Some(tracing) = &self.tracing {
            tracing.to_tracing_options()?;
        }
        Ok(())
    }
}

/// Lifts an `eikopixel`/`eikopixel-cms` option report into the hub's
/// [`LossReport`]: entries with a stable `code: detail` prefix keep their
/// code, anything else is recorded as `fallback`.
fn lift_option_loss(loss: eikopixel::LossReport, fallback: &str) -> LossReport {
    let mut report = LossReport::faithful();
    for message in loss.into_losses() {
        match message.split_once(": ") {
            Some((code, detail)) if is_loss_code(code) => report.push(code, detail),
            _ => report.push(fallback, message),
        }
    }
    report
}

/// Applies the pixel-surface [`ConvertOptions`] (`resize` then `color`) and
/// merges their loss reports into `loss`.
fn apply_surface_options(
    surface: eikopixel::Surface,
    options: &ConvertOptions,
    loss: &mut LossReport,
) -> Result<eikopixel::Surface, Error> {
    let surface = if let Some(resize) = &options.resize {
        let (width, height) = resize.dimensions(surface.width, surface.height)?;
        let method = resize.method.unwrap_or_default().to_resample_method();
        let resample_options = ResampleOptions::new(method);
        let (resized, report) = eikopixel::resample(&surface, width, height, &resample_options)
            .map_err(|report| Error::Projection {
                loss: lift_option_loss(report, "resample"),
            })?;
        loss.merge(lift_option_loss(report, "resample"));
        resized
    } else {
        surface
    };
    let surface = if let Some(color) = &options.color {
        let intent = color.intent.to_cms_intent();
        let bpc = BlackPointCompensation::from(color.black_point_compensation);
        let converted = match color.target.as_deref() {
            None => surface.convert_to_rgb8(intent, bpc),
            Some(target) => match CmsBuiltin::from_id(target) {
                Some(CmsBuiltin::Srgb) => surface.convert_to_rgb8(intent, bpc),
                Some(builtin) => surface.convert_color_space(builtin.profile(), intent, bpc),
                None => Err(eikopixel::LossReport::single(format!(
                    "color-management: unknown colour target `{target}`"
                ))),
            },
        }
        .map_err(|report| Error::Projection {
            loss: lift_option_loss(report, "color-management"),
        })?;
        loss.merge(lift_option_loss(converted.1, "color-management"));
        converted.0
    } else {
        surface
    };
    Ok(surface)
}

/// Converts `bytes` from `from` to `to` through the super-models.
///
/// Returns the converted bytes and the projection's [`LossReport`]
/// (faithful when nothing was lost). [`Format::Qr`] bytes are the
/// standalone PNG rendering of the symbol (`eikomatrix_qr::to_png` with
/// default options).
///
/// # Errors
///
/// Returns [`Error::Unsupported`] for a pair the hub does not implement
/// yet, [`Error::Decode`] when the source bytes are not valid input for
/// the source format, [`Error::Projection`] when a projection fails, and
/// [`Error::Serialize`] when the target serializer refuses the drawing.
pub fn convert(bytes: &[u8], from: Format, to: Format) -> Result<(Vec<u8>, LossReport), Error> {
    if from == to || !to.has_writer() {
        return Err(Error::Unsupported { from, to });
    }
    if from.has_drawing_projection() && (to.has_drawing_projection() || to.has_surface_projection())
    {
        let mut loss = LossReport::faithful();
        let drawing = drawing_from(bytes, from, &mut loss)?;
        let (output, target_loss) = if to.has_surface_projection() {
            vector_to_raster(&drawing, to)?
        } else {
            drawing_to(&drawing, to)?
        };
        loss.merge(target_loss);
        return Ok((output, loss));
    }
    if from.has_surface_projection() && to.has_drawing_projection() {
        let mut loss = LossReport::faithful();
        let drawing = traced_drawing_from(bytes, from, &mut loss)?;
        let (output, target_loss) = drawing_to(&drawing, to)?;
        loss.merge(target_loss);
        return Ok((output, loss));
    }
    if from.has_surface_projection() && to.has_surface_projection() {
        let mut loss = LossReport::faithful();
        let surface = surface_from(bytes, from, &mut loss)?;
        let (output, target_loss) = surface_to(&surface, to)?;
        loss.merge(target_loss);
        return Ok((output, loss));
    }
    if from.has_matrix_projection() || to.has_matrix_projection() {
        return matrix_convert(bytes, from, to);
    }
    Err(Error::Unsupported { from, to })
}

/// Converts the selected page of a multi-page source from `from` to `to`
/// through the super-models.
///
/// `page` is a zero-based page index. Only PDF sources have selectable
/// pages:
///
/// * `page == 0` delegates to [`convert`] for every source format, so the
///   result is byte-identical to the default first-page conversion.
/// * A PDF source selects `page` from the document's page tree, projects
///   that page through `eikogram_pdf::page_to_drawing`, and composes the
///   same target lanes [`convert`] uses: the drawing -> drawing/surface
///   lanes (vector and raster targets) and the QR matrix lane. The selected
///   page projection is faithful-or-loud exactly like [`convert`]'s PDF
///   source: a lossy page answers [`Error::Projection`] with the page's
///   loss report.
/// * A non-PDF source with `page > 0` answers a loud
///   [`Error::Projection`] carrying the `page-selection-unsupported` loss
///   entry (and no output).
///
/// # Errors
///
/// Returns [`Error::Unsupported`] for a pair the hub does not implement,
/// [`Error::Decode`] when the source bytes are not valid input for the
/// source format (a PDF parse failure, including an encrypted document
/// without a password), [`Error::Projection`] with the `page-out-of-range`
/// loss entry when a PDF source has no page at `page`, with the
/// `page-selection-unsupported` loss entry when `page > 0` selects a page
/// of a non-PDF source, or with a projection failure's loss report, and
/// [`Error::Serialize`] when the target serializer refuses the drawing.
pub fn convert_page(
    bytes: &[u8],
    from: Format,
    to: Format,
    page: usize,
) -> Result<(Vec<u8>, LossReport), Error> {
    convert_page_with_options(bytes, from, to, page, &ConvertOptions::default())
}

/// Converts `bytes` from `from` to `to` with additive [`ConvertOptions`].
///
/// `ConvertOptions::default()` delegates to [`convert`], so default bytes and
/// loss reports are unchanged for every pair. With options set:
///
/// * `resize` and `color` apply to the `eikopixel` pixel surface of the
///   raster lanes (raster -> raster, raster -> vector, vector -> raster and
///   the matrix surface lane) before the target projection, composing the
///   resampler's / colour management's loss report ahead of the target
///   report;
/// * `tracing` maps onto [`eikogram::TracingOptions`] for the raster ->
///   vector tracing lane;
/// * `background` sets the `eikogram` rasterizer background colour for
///   vector -> raster conversions.
///
/// Options that name a stage the pair does not pass through (for example
/// `tracing` on a vector -> vector pair) are validated and then ignored;
/// option values are validated before the source bytes are decoded.
///
/// # Errors
///
/// The same errors as [`convert`], plus [`Error::InvalidOption`] when an
/// option value is invalid (a non-positive scale, a `width`/`height`/`scale`
/// conflict, an unknown colour target or an unknown tracing preset/mode).
pub fn convert_with_options(
    bytes: &[u8],
    from: Format,
    to: Format,
    options: &ConvertOptions,
) -> Result<(Vec<u8>, LossReport), Error> {
    if options.is_default() {
        return convert(bytes, from, to);
    }
    options.validate()?;
    if from == to || !to.has_writer() {
        return Err(Error::Unsupported { from, to });
    }
    if from.has_drawing_projection() && (to.has_drawing_projection() || to.has_surface_projection())
    {
        let mut loss = LossReport::faithful();
        let drawing = drawing_from(bytes, from, &mut loss)?;
        let (output, target_loss) = if to.has_surface_projection() {
            vector_to_raster_with_options(&drawing, to, options)?
        } else {
            drawing_to(&drawing, to)?
        };
        loss.merge(target_loss);
        return Ok((output, loss));
    }
    if from.has_surface_projection() && to.has_drawing_projection() {
        let mut loss = LossReport::faithful();
        let drawing = traced_drawing_from_with_options(bytes, from, &mut loss, options)?;
        let (output, target_loss) = drawing_to(&drawing, to)?;
        loss.merge(target_loss);
        return Ok((output, loss));
    }
    if from.has_surface_projection() && to.has_surface_projection() {
        let mut loss = LossReport::faithful();
        let surface = surface_from(bytes, from, &mut loss)?;
        let surface = apply_surface_options(surface, options, &mut loss)?;
        let (output, target_loss) = surface_to(&surface, to)?;
        loss.merge(target_loss);
        return Ok((output, loss));
    }
    if from.has_matrix_projection() || to.has_matrix_projection() {
        return matrix_convert_with_options(bytes, from, to, options);
    }
    Err(Error::Unsupported { from, to })
}

/// Converts the selected page of a multi-page source from `from` to `to`
/// with additive [`ConvertOptions`].
///
/// `ConvertOptions::default()` behaves exactly like [`convert_page`] (and
/// `page == 0` delegates to [`convert_with_options`] for every source).
/// PDF page selection composes the same target lanes with the options: the
/// vector/raster target lanes through [`vector_to_raster_with_options`] and
/// [`drawing_to`], and the QR matrix lane through
/// [`matrix_to_with_options`]. Options are validated before decoding; a
/// non-PDF source with `page > 0` answers `page-selection-unsupported` and an
/// out-of-range PDF page answers `page-out-of-range`, exactly as
/// [`convert_page`].
///
/// # Errors
///
/// The same errors as [`convert_page`], plus [`Error::InvalidOption`] for an
/// invalid option value.
pub fn convert_page_with_options(
    bytes: &[u8],
    from: Format,
    to: Format,
    page: usize,
    options: &ConvertOptions,
) -> Result<(Vec<u8>, LossReport), Error> {
    if page == 0 {
        return convert_with_options(bytes, from, to, options);
    }
    if !options.is_default() {
        options.validate()?;
    }
    if from == to || !to.has_writer() {
        return Err(Error::Unsupported { from, to });
    }
    if from != Format::Pdf {
        return Err(Error::Projection {
            loss: LossReport::loss(
                "page-selection-unsupported",
                format!("page selection is only supported for pdf sources, not {from}"),
            ),
        });
    }
    let document = parse_pdf(bytes)?;
    let pages = document.pages();
    let count = pages.len();
    let Some(selected) = pages.get(page) else {
        return Err(Error::Projection {
            loss: LossReport::loss(
                "page-out-of-range",
                format!("page {page} is out of range: the PDF document has {count} page(s)"),
            ),
        });
    };
    let projected =
        eikogram_pdf::page_to_drawing(selected).map_err(|loss| Error::Projection { loss })?;
    if !projected.loss.is_faithful() {
        return Err(Error::Projection {
            loss: projected.loss,
        });
    }
    let drawing = projected.drawing;
    let mut loss = LossReport::faithful();
    let (output, target_loss) = if to.has_surface_projection() {
        vector_to_raster_with_options(&drawing, to, options)?
    } else if to.has_matrix_projection() {
        let matrix = QrMatrix::from_drawing(&drawing).map_err(|loss| Error::Projection { loss })?;
        matrix_to_with_options(&matrix, to, options)?
    } else if to.has_drawing_projection() {
        drawing_to(&drawing, to)?
    } else {
        return Err(Error::Unsupported { from, to });
    };
    loss.merge(target_loss);
    Ok((output, loss))
}

/// Whether [`convert`] implements the `from -> to` pair.
///
/// Mirrors [`convert`]'s own dispatch: the same-format pair is never a
/// conversion, a format without a writer never answers as a target, every
/// drawing -> drawing, surface -> surface, drawing -> surface and surface ->
/// drawing pair composes, and every pair with one matrix side goes through
/// the matrix lane when both sides have a projection. The capability query
/// lets a caller (the FFI's matrix listing) advertise exactly the pairs
/// `convert` will run.
#[must_use]
pub fn supports(from: Format, to: Format) -> bool {
    if from == to || !to.has_writer() {
        return false;
    }
    if from.has_drawing_projection() && to.has_drawing_projection() {
        return true;
    }
    if from.has_surface_projection() && to.has_surface_projection() {
        return true;
    }
    if from.has_drawing_projection() && to.has_surface_projection() {
        return true;
    }
    if from.has_surface_projection() && to.has_drawing_projection() {
        return true;
    }
    if from.has_matrix_projection() || to.has_matrix_projection() {
        return has_any_projection(from) && has_any_projection(to);
    }
    false
}

/// Checks `bytes` as `from` against the format's Rust conformance lens and
/// returns a diagnostics-v1 [`lens_core::Report`].
///
/// `profile` names the profile to check; `None` runs the lens's default
/// profile. The lenses composed are `eikogram_pdf::conform` (profiles
/// `pdfa4`, `pdfua2`, `wtpdf`; default `structural`),
/// `eikogram_cgm::conform` (profile `webcgm21`; default),
/// `eikogram_ps::conform` (profiles `postscript-level-1`,
/// `postscript-level-2`, `postscript-level-3`; default resolves the source's
/// `%%LanguageLevel` header, Level 3 when absent or outside 1..3) and
/// `eikogram_svg::conform` (profiles `svg_2_secure_static` and its alias
/// `svg-secure-static`; default `svg_2_secure_static`), and the hub's own
/// [`png_conform`] lens (profile `png`, aliases `png-1.2` and `png1`;
/// default `png`; report profile id `png-1.2`; report producer
/// `claricle`) and [`emf_conform`] lens (profiles `emf` (default,
/// structural), `emf-strict` and `emf-tolerant`; report profile id equal
/// to the resolved profile name; report producer `claricle`).
///
/// # Errors
///
/// Returns [`Error::NoConformLens`] for a format with no Rust conformance
/// lens (never a fake pass), [`Error::UnknownProfile`] when `profile` is
/// not defined by the format's lens, and [`Error::Decode`] when the bytes
/// cannot be parsed as `from` (for PostScript, a malformed binary EPS
/// wrapper; grammar failures are findings in the returned report; for SVG,
/// malformed XML, invalid UTF-8, a NUL byte or a non-`svg` root element).
/// PNG and EMF never answer [`Error::Decode`]: a non-PNG signature is a
/// finding in the returned report (`all.signature.unknown`, or
/// `png.signature.unsupported` for an MNG/JNG datastream), and an EMF
/// parse failure is a finding (`emf.header.signature`,
/// `emf.record.header-first`, `emf.header.size`, `emf.record.count-limit`
/// or `emf.lens.limit`).
pub fn conform(
    bytes: &[u8],
    from: Format,
    profile: Option<&str>,
) -> Result<lens_core::Report, Error> {
    match from {
        Format::Pdf => {
            eikogram_pdf::conform::validate(bytes, profile).map_err(|error| match error {
                eikogram_pdf::conform::Error::Decode(detail) => Error::Decode {
                    format: from,
                    detail,
                },
                eikogram_pdf::conform::Error::UnknownProfile { name } => Error::UnknownProfile {
                    format: from,
                    profile: name,
                },
            })
        }
        Format::Cgm => {
            eikogram_cgm::conform::validate(bytes, profile).map_err(|error| match error {
                eikogram_cgm::conform::Error::Decode(detail) => Error::Decode {
                    format: from,
                    detail,
                },
                eikogram_cgm::conform::Error::UnknownProfile { name } => Error::UnknownProfile {
                    format: from,
                    profile: name,
                },
            })
        }
        Format::Ps => {
            let level = postscript_level(profile)?;
            let program = eps_program(bytes)?;
            Ok(eikogram_ps::conform::validate(program, level))
        }
        Format::Svg => {
            let profile = profile.unwrap_or(eikogram_svg::conform::PROFILE_ID);
            eikogram_svg::conform::validate(bytes, profile).map_err(|error| match error {
                eikogram_svg::conform::Error::Decode(detail) => Error::Decode {
                    format: from,
                    detail,
                },
                eikogram_svg::conform::Error::UnknownProfile { name } => Error::UnknownProfile {
                    format: from,
                    profile: name,
                },
            })
        }
        Format::Png => png_conform::validate(bytes, profile).map_err(|error| match error {
            png_conform::Error::UnknownProfile { name } => Error::UnknownProfile {
                format: from,
                profile: name,
            },
        }),
        Format::Emf => emf_conform::validate(bytes, profile).map_err(|error| match error {
            emf_conform::Error::UnknownProfile { name } => Error::UnknownProfile {
                format: from,
                profile: name,
            },
        }),
        Format::Wmf
        | Format::Dib
        | Format::Jpeg
        | Format::Webp
        | Format::Tiff
        | Format::Gif
        | Format::Bmp
        | Format::Avif
        | Format::Jxl
        | Format::Heic
        | Format::Psd
        | Format::Pnm
        | Format::Tga
        | Format::Qoi
        | Format::Dds
        | Format::Qr => Err(Error::NoConformLens { format: from }),
    }
}

/// The PostScript conformance lens's profile ids, in level order (the lens's
/// own profile naming: one profile per target language level).
const POSTSCRIPT_PROFILES: [&str; 3] = [
    "postscript-level-1",
    "postscript-level-2",
    "postscript-level-3",
];

/// Resolves a PostScript conform profile to the lens's explicit language
/// level. `None` leaves the level to the lens (the source's
/// `%%LanguageLevel` header, Level 3 when absent or outside 1..3).
fn postscript_level(profile: Option<&str>) -> Result<Option<u8>, Error> {
    match profile {
        None => Ok(None),
        Some("postscript-level-1") => Ok(Some(1)),
        Some("postscript-level-2") => Ok(Some(2)),
        Some("postscript-level-3") => Ok(Some(3)),
        Some(name) => Err(Error::UnknownProfile {
            format: Format::Ps,
            profile: name.to_string(),
        }),
    }
}

/// The profile argument names the Rust conform lens defines for `format`.
fn conform_profiles(format: Format) -> Vec<&'static str> {
    match format {
        Format::Pdf => eikogram_pdf::conform::known_profiles(),
        Format::Cgm => vec![eikogram_cgm::conform::PROFILE_NAME],
        Format::Ps => POSTSCRIPT_PROFILES.to_vec(),
        Format::Svg => eikogram_svg::conform::known_profiles(),
        Format::Png => png_conform::known_profiles(),
        Format::Emf => emf_conform::known_profiles(),
        Format::Wmf
        | Format::Dib
        | Format::Jpeg
        | Format::Webp
        | Format::Tiff
        | Format::Gif
        | Format::Bmp
        | Format::Avif
        | Format::Jxl
        | Format::Heic
        | Format::Psd
        | Format::Pnm
        | Format::Tga
        | Format::Qoi
        | Format::Dds
        | Format::Qr => Vec::new(),
    }
}

// ---------------------------------------------------------------------------
// The rasterization lane: bytes -> Drawing -> Surface -> bytes.
// ---------------------------------------------------------------------------

/// Rasterizes the projected drawing through the
/// `eikogram` rasterization lane (`eikogram::raster::rasterize`) into the
/// target surface-projected format. A rasterizer [`LossReport`] is answered
/// as [`Error::Projection`], never a silent drop.
fn vector_to_raster(drawing: &Drawing, to: Format) -> Result<(Vec<u8>, LossReport), Error> {
    vector_to_raster_with_options(drawing, to, &ConvertOptions::default())
}

/// Rasterizes `drawing` with the [`ConvertOptions`] `background` and
/// applies the surface `resize`/`color` options before the target encode.
fn vector_to_raster_with_options(
    drawing: &Drawing,
    to: Format,
    options: &ConvertOptions,
) -> Result<(Vec<u8>, LossReport), Error> {
    let raster_options = eikogram::raster::RasterOptions {
        background: options.background,
        ..eikogram::raster::RasterOptions::default()
    };
    let surface = eikogram::raster::rasterize(drawing, &raster_options)
        .map_err(|loss| Error::Projection { loss })?;
    let surface = surface_from_legacy(surface);
    let mut loss = LossReport::faithful();
    let surface = apply_surface_options(surface, options, &mut loss)?;
    let (output, target_loss) = surface_to(&surface, to)?;
    loss.merge(target_loss);
    Ok((output, loss))
}

// ---------------------------------------------------------------------------
// The tracing lane: bytes -> Surface -> Drawing -> bytes.
// ---------------------------------------------------------------------------

/// Decodes `bytes` as a raster `format` through the raster lane's
/// `ToSurface` projection and traces the pixel surface into an Eikogram
/// Drawing through `eikogram::tracing::trace` with the default
/// [`eikogram::TracingOptions`]. The tracing loss report is merged into
/// `loss`; decode failures answer [`Error::Decode`], surface-projection
/// refusals and tracing errors answer [`Error::Projection`] carrying their
/// loss entries.
fn traced_drawing_from(
    bytes: &[u8],
    format: Format,
    loss: &mut LossReport,
) -> Result<Drawing, Error> {
    traced_drawing_from_with_options(bytes, format, loss, &ConvertOptions::default())
}

/// Decodes `bytes` as a raster `format`, applies the surface
/// `resize`/`color` options, and traces the surface through
/// `eikogram::tracing::trace` with the [`ConvertOptions::tracing`] mapping
/// (the default [`eikogram::TracingOptions`] when unset).
fn traced_drawing_from_with_options(
    bytes: &[u8],
    format: Format,
    loss: &mut LossReport,
    options: &ConvertOptions,
) -> Result<Drawing, Error> {
    let surface = surface_from(bytes, format, loss)?;
    let surface = apply_surface_options(surface, options, loss)?;
    let legacy = surface_to_legacy(&surface, loss).map_err(|loss| Error::Projection { loss })?;
    let tracing_options = match &options.tracing {
        Some(trace) => trace.to_tracing_options()?,
        None => eikogram::TracingOptions::default(),
    };
    let traced = eikogram::trace(&legacy, &tracing_options);
    let (drawing, tracing_loss) = traced.map_err(|error| Error::Projection {
        loss: lift_tracing_error(error),
    })?;
    loss.merge(tracing_loss);
    Ok(drawing)
}

/// Lifts an `eikogram::TracingError` into the hub's [`LossReport`], one
/// entry carrying the tracing error's stable code and detail.
fn lift_tracing_error(error: eikogram::TracingError) -> LossReport {
    let mut report = LossReport::faithful();
    report.push(error.code, error.detail);
    report
}

// ---------------------------------------------------------------------------
// The vector lane: bytes -> Drawing -> bytes.
// ---------------------------------------------------------------------------

/// DOS EPS stores the program offset and length before its binary previews.
fn eps_program(bytes: &[u8]) -> Result<&[u8], Error> {
    if !bytes.starts_with(b"\xC5\xD0\xD3\xC6") {
        return Ok(bytes);
    }
    let invalid_header = || Error::Decode {
        format: Format::Ps,
        detail: "invalid binary EPS program offset or length".into(),
    };
    let header = bytes.get(..30).ok_or_else(invalid_header)?;
    let offset = u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize;
    let length = u32::from_le_bytes(header[8..12].try_into().unwrap()) as usize;
    if offset < header.len() || length == 0 {
        return Err(invalid_header());
    }
    bytes
        .get(offset..)
        .and_then(|data| data.get(..length))
        .ok_or_else(invalid_header)
}

/// Legacy EPS comments may contain arbitrary bytes. Keep program text
/// strict, including percent signs inside escaped or nested literal strings.
fn postscript_source(bytes: &[u8]) -> Result<Cow<'_, str>, Error> {
    let bytes = eps_program(bytes)?;
    if !bytes.contains(&b'\r') {
        if let Ok(source) = std::str::from_utf8(bytes) {
            return Ok(Cow::Borrowed(source));
        }
    }
    let mut source = bytes.to_vec();
    let mut depth = 0;
    let mut escaped = false;
    let mut comment = false;
    for (index, byte) in source.iter_mut().enumerate() {
        match *byte {
            b'\r' | b'\n' if comment => {
                // The PostScript lexer scans comments up to LF only.
                if *byte == b'\r' && bytes.get(index + 1) != Some(&b'\n') {
                    *byte = b'\n';
                }
                comment = false;
            }
            _ if comment => {
                if !byte.is_ascii() {
                    *byte = b'?';
                }
            }
            _ if escaped => escaped = false,
            b'\\' if depth > 0 => escaped = true,
            b'(' => depth += 1,
            b')' if depth > 0 => depth -= 1,
            b'%' if depth == 0 => comment = true,
            _ => {}
        }
    }
    String::from_utf8(source)
        .map(Cow::Owned)
        .map_err(|error| Error::Decode {
            format: Format::Ps,
            detail: format!("input is not UTF-8: {error}"),
        })
}

/// Decodes `bytes` as `format` and projects it into an Eikogram Drawing
/// through the format model's [`ToDrawing`] impl.
fn drawing_from(bytes: &[u8], format: Format, loss: &mut LossReport) -> Result<Drawing, Error> {
    match format {
        Format::Svg => {
            let source = std::str::from_utf8(bytes).map_err(|error| Error::Decode {
                format,
                detail: format!("input is not UTF-8: {error}"),
            })?;
            SvgSource::new(source)
                .to_drawing()
                .map_err(|loss| Error::Projection { loss })
        }
        Format::Emf => {
            let document = eikogram_emf::parse(bytes, &eikogram_emf::ParseLimits::default())
                .map_err(|failure| Error::Decode {
                    format,
                    detail: failure.to_string(),
                })?;
            document
                .to_drawing()
                .map_err(|loss| Error::Projection { loss })
        }
        Format::Cgm => {
            let document = parse_cgm(bytes)?;
            document
                .to_drawing()
                .map_err(|loss| Error::Projection { loss })
        }
        Format::Pdf => {
            let document = parse_pdf(bytes)?;
            document
                .to_drawing()
                .map_err(|loss| Error::Projection { loss })
        }
        Format::Ps => {
            let source = postscript_source(bytes)?;
            let mut document =
                eikogram_ps::Document::parse(&source).map_err(|error| Error::Decode {
                    format,
                    detail: error.to_string(),
                })?;
            // A nonempty program may finish without painting its implicit page.
            if document.pages.is_empty() && !source.trim().is_empty() {
                document.pages.push(eikogram_ps::Page::new(Vec::new()));
            }
            let projected = eikogram_ps::document_to_drawing(&document)
                .map_err(|loss| Error::Projection { loss })?;
            loss.merge(projected.loss);
            Ok(projected.drawing)
        }
        Format::Wmf => {
            let document = eikogram_emf::wmf::parse(bytes, &eikogram_emf::ParseLimits::default())
                .map_err(|failure| Error::Decode {
                format,
                detail: failure.to_string(),
            })?;
            let (drawing, playback_loss) = eikogram_emf::eikogram::wmf::playback(&document)
                .map_err(|failure| match failure {
                    eikogram_emf::eikogram::wmf::PlaybackFailure::Decode(detail) => {
                        Error::Decode { format, detail }
                    }
                    eikogram_emf::eikogram::wmf::PlaybackFailure::Dimension(detail) => {
                        Error::Projection {
                            loss: LossReport::loss("wmf-playback", detail),
                        }
                    }
                })?;
            loss.merge(playback_loss);
            Ok(drawing)
        }
        Format::Png
        | Format::Dib
        | Format::Jpeg
        | Format::Webp
        | Format::Tiff
        | Format::Gif
        | Format::Bmp
        | Format::Avif
        | Format::Jxl
        | Format::Heic
        | Format::Psd
        | Format::Pnm
        | Format::Tga
        | Format::Qoi
        | Format::Dds
        | Format::Qr => Err(Error::Unsupported {
            from: format,
            to: format,
        }),
    }
}

/// Parses a PDF document, mapping every `eikogram-pdf` parse failure
/// (lex, syntax, malformed, encryption, unsupported version, ...) to a
/// [`Error::Decode`] for [`Format::Pdf`].
fn parse_pdf(bytes: &[u8]) -> Result<eikogram_pdf::Document, Error> {
    eikogram_pdf::parse(bytes).map_err(|error| Error::Decode {
        format: Format::Pdf,
        detail: error.to_string(),
    })
}

/// Parses a CGM metafile in either the binary encoding (ISO/IEC 8632-3) or
/// the clear-text encoding (ISO/IEC 8632-4).
fn parse_cgm(bytes: &[u8]) -> Result<eikogram_cgm::Document, Error> {
    let first = bytes
        .iter()
        .copied()
        .find(|byte| !byte.is_ascii_whitespace());
    let looks_clear_text = first.is_some_and(|byte| byte.is_ascii_alphabetic() || byte == b'%');
    if looks_clear_text {
        eikogram_cgm::Document::parse_cleartext(bytes).map_err(|error| Error::Decode {
            format: Format::Cgm,
            detail: error.to_string(),
        })
    } else {
        eikogram_cgm::Document::parse(bytes).map_err(|error| Error::Decode {
            format: Format::Cgm,
            detail: error.to_string(),
        })
    }
}

/// Projects `drawing` into `format` through the target format model's
/// [`FromDrawing`] impl and serializer.
fn drawing_to(drawing: &Drawing, format: Format) -> Result<(Vec<u8>, LossReport), Error> {
    match format {
        Format::Svg => {
            let svg =
                SvgDocument::from_drawing(drawing).map_err(|loss| Error::Projection { loss })?;
            let bytes = eikogram_svg::serialize(&svg, SvgProfile::EmfsvgSvgBuilder).into_bytes();
            Ok((bytes, LossReport::faithful()))
        }
        Format::Emf => {
            let emf = eikogram_emf::eikogram::drawing_to_emf(drawing).map_err(|failure| {
                Error::Serialize {
                    format,
                    detail: failure.to_string(),
                }
            })?;
            Ok((emf, LossReport::faithful()))
        }
        Format::Cgm => {
            let document = eikogram_cgm::Document::from_drawing(drawing)
                .map_err(|loss| Error::Projection { loss })?;
            Ok((document.to_bytes().to_vec(), LossReport::faithful()))
        }
        Format::Pdf => {
            let lowered = eikogram_pdf::drawing_to_document(drawing)
                .map_err(|loss| Error::Projection { loss })?;
            let pdf = eikogram_pdf::writer::write(&lowered.document).map_err(|error| {
                Error::Serialize {
                    format,
                    detail: error.to_string(),
                }
            })?;
            Ok((pdf, lowered.loss))
        }
        Format::Ps => {
            let bytes = eikogram_ps::drawing_to_postscript(drawing)
                .map_err(|loss| Error::Projection { loss })?;
            Ok((bytes, LossReport::faithful()))
        }
        Format::Wmf => {
            // `drawing_to_wmf` returns the placeable WMF bytes together with
            // the lowering LossReport (faithful-or-loud); `write_wmf` would
            // refuse any loss instead, and a non-finite/non-positive canvas
            // is the only `Err` (the `wmf-write-bounds` projection refusal).
            let lowered = eikogram_emf::eikogram::wmf::drawing_to_wmf(drawing)
                .map_err(|loss| Error::Projection { loss })?;
            Ok((lowered.bytes, lowered.loss))
        }
        Format::Png
        | Format::Dib
        | Format::Jpeg
        | Format::Webp
        | Format::Tiff
        | Format::Gif
        | Format::Bmp
        | Format::Avif
        | Format::Jxl
        | Format::Heic
        | Format::Psd
        | Format::Pnm
        | Format::Tga
        | Format::Qoi
        | Format::Dds
        | Format::Qr => Err(Error::Unsupported {
            from: format,
            to: format,
        }),
    }
}

// ---------------------------------------------------------------------------
// The raster lane: bytes -> Surface -> bytes.
// ---------------------------------------------------------------------------

/// Decodes `bytes` as `format` and projects it into an `eikopixel` 0.2 pixel
/// surface. Decode losses (the codec crates' `LossReport`) are merged into
/// `loss`; PNG and DIB project through their `eikopixel-png` / `eikopixel-dib`
/// 0.1-line models and the surface is lifted to the 0.2 model.
fn surface_from(
    bytes: &[u8],
    format: Format,
    loss: &mut LossReport,
) -> Result<eikopixel::Surface, Error> {
    match format {
        Format::Png => {
            let png = eikopixel_png::Png::decode(bytes).map_err(|error| Error::Decode {
                format,
                detail: error.to_string(),
            })?;
            let surface = png.to_surface().map_err(|loss| Error::Projection {
                loss: lift_surface_loss(loss),
            })?;
            Ok(surface_from_legacy(surface))
        }
        Format::Dib => {
            let image = eikopixel_dib::DibImage::parse(bytes).map_err(|error| Error::Decode {
                format,
                detail: error.to_string(),
            })?;
            let surface = image.to_surface().map_err(|loss| Error::Projection {
                loss: lift_surface_loss(loss),
            })?;
            Ok(surface_from_legacy(surface))
        }
        Format::Jpeg => decode_codec(
            format,
            eikopixel_jpeg::decode(bytes).map_err(|error| error.to_string()),
            loss,
        ),
        Format::Webp => decode_codec(
            format,
            eikopixel_webp::decode(bytes).map_err(|error| error.to_string()),
            loss,
        ),
        Format::Tiff => decode_codec(
            format,
            eikopixel_tiff::decode(bytes).map_err(|error| error.to_string()),
            loss,
        ),
        Format::Gif => decode_codec(
            format,
            eikopixel_gif::decode(bytes).map_err(|error| error.to_string()),
            loss,
        ),
        Format::Bmp => decode_codec(
            format,
            eikopixel_bmp::decode(bytes).map_err(|error| error.to_string()),
            loss,
        ),
        Format::Avif => decode_codec(
            format,
            eikopixel_avif::decode(bytes).map_err(|error| error.to_string()),
            loss,
        ),
        Format::Jxl => decode_codec(
            format,
            eikopixel_jxl::decode(bytes).map_err(|error| error.to_string()),
            loss,
        ),
        Format::Heic => decode_codec(
            format,
            eikopixel_heic::decode(bytes).map_err(|error| error.to_string()),
            loss,
        ),
        Format::Pnm => decode_codec(
            format,
            eikopixel_pnm::decode(bytes).map_err(|error| error.to_string()),
            loss,
        ),
        Format::Tga => decode_codec(
            format,
            eikopixel_tga::decode(bytes).map_err(|error| error.to_string()),
            loss,
        ),
        Format::Qoi => decode_codec(
            format,
            eikopixel_qoi::decode(bytes).map_err(|error| error.to_string()),
            loss,
        ),
        Format::Dds => decode_codec(
            format,
            eikopixel_dds::decode(bytes).map_err(|error| error.to_string()),
            loss,
        ),
        Format::Psd => {
            let document =
                eikopixel_psd::eikopixel::PsdDocument::parse(bytes).map_err(|report| {
                    Error::Decode {
                        format,
                        detail: report.to_string(),
                    }
                })?;
            match document.merged_surface() {
                Ok((surface, report)) => {
                    loss.merge(lift_codec_loss(report));
                    Ok(surface)
                }
                Err(report) => Err(Error::Projection {
                    loss: lift_codec_loss(report),
                }),
            }
        }
        Format::Svg
        | Format::Emf
        | Format::Cgm
        | Format::Pdf
        | Format::Ps
        | Format::Wmf
        | Format::Qr => Err(Error::Unsupported {
            from: format,
            to: format,
        }),
    }
}

/// Merges a codec crate's decode result into the hub's surface and loss
/// report: decode failures answer [`Error::Decode`] with the crate's message,
/// decode losses compose into `loss`.
fn decode_codec(
    format: Format,
    result: Result<(eikopixel::Surface, eikopixel::LossReport), String>,
    loss: &mut LossReport,
) -> Result<eikopixel::Surface, Error> {
    let (surface, report) = result.map_err(|detail| Error::Decode { format, detail })?;
    loss.merge(lift_codec_loss(report));
    Ok(surface)
}

/// Lifts an `eikopixel` 0.1 surface (the super-model line used by
/// `eikopixel-png`, `eikopixel-dib`, `eikogram` and `eikomatrix-qr`) into the
/// 0.2 surface the codec crates operate on. The 0.1 layout vocabulary is a
/// subset of the 0.2 vocabulary, so the projection is total.
fn surface_from_legacy(surface: eikopixel_01::Surface) -> eikopixel::Surface {
    let color_type = match surface.color_type {
        eikopixel_01::ColorType::Rgba8 => eikopixel::ColorType::Rgba8,
        eikopixel_01::ColorType::Rgb8 => eikopixel::ColorType::Rgb8,
        eikopixel_01::ColorType::Indexed8 => eikopixel::ColorType::Indexed8,
        eikopixel_01::ColorType::Gray8 => eikopixel::ColorType::Gray8,
        eikopixel_01::ColorType::GrayAlpha8 => eikopixel::ColorType::GrayAlpha8,
    };
    let color_space = match surface.color_space {
        eikopixel_01::ColorSpace::Srgb => eikopixel::ColorSpace::Srgb,
        eikopixel_01::ColorSpace::Unspecified => eikopixel::ColorSpace::Unspecified,
    };
    let palette = surface
        .palette
        .into_iter()
        .map(|entry| eikopixel::PaletteEntry {
            red: entry.red,
            green: entry.green,
            blue: entry.blue,
            alpha: entry.alpha,
        })
        .collect();
    eikopixel::Surface {
        width: surface.width,
        height: surface.height,
        stride: surface.stride,
        pixels: surface.pixels,
        palette,
        color_type,
        color_space,
        icc_profile: None,
    }
}

/// Projects an `eikopixel` 0.2 surface into the 0.1 line used by the
/// PNG/DIB/matrix projections and the tracing lane. The 8-bit RGB, RGBA,
/// gray, gray+alpha and indexed layouts map directly; 16-bit layouts are
/// reduced to their 8-bit high bytes (`bit_depth_reduced`) and CMYK is
/// converted to RGB (`colorspace_converted`). Those conversion losses are
/// merged into `loss`.
fn surface_to_legacy(
    surface: &eikopixel::Surface,
    loss: &mut LossReport,
) -> Result<eikopixel_01::Surface, LossReport> {
    let legacy_color_space = match surface.color_space {
        eikopixel::ColorSpace::Srgb => eikopixel_01::ColorSpace::Srgb,
        eikopixel::ColorSpace::Gray
        | eikopixel::ColorSpace::Cmyk
        | eikopixel::ColorSpace::Unspecified => eikopixel_01::ColorSpace::Unspecified,
    };
    let palette: Vec<eikopixel_01::PaletteEntry> = surface
        .palette
        .iter()
        .map(|entry| eikopixel_01::PaletteEntry {
            red: entry.red,
            green: entry.green,
            blue: entry.blue,
            alpha: entry.alpha,
        })
        .collect();
    let mut color_space = legacy_color_space;
    let (color_type, pixels) = match surface.color_type {
        eikopixel::ColorType::Rgba8 => (
            eikopixel_01::ColorType::Rgba8,
            surface.rgba8_pixels().map_err(lift_codec_loss)?.to_vec(),
        ),
        eikopixel::ColorType::Rgb8 => (
            eikopixel_01::ColorType::Rgb8,
            surface.rgb8_pixels().map_err(lift_codec_loss)?.to_vec(),
        ),
        eikopixel::ColorType::Indexed8 => (
            eikopixel_01::ColorType::Indexed8,
            surface.indexed8_pixels().map_err(lift_codec_loss)?.to_vec(),
        ),
        eikopixel::ColorType::Gray8 => (
            eikopixel_01::ColorType::Gray8,
            surface.gray8_pixels().map_err(lift_codec_loss)?.to_vec(),
        ),
        eikopixel::ColorType::GrayAlpha8 => (
            eikopixel_01::ColorType::GrayAlpha8,
            surface
                .gray_alpha8_pixels()
                .map_err(lift_codec_loss)?
                .to_vec(),
        ),
        eikopixel::ColorType::Rgba16 => {
            let data = surface.rgba16_pixels().map_err(lift_codec_loss)?;
            loss.push(
                "bit_depth_reduced",
                "16-bit surface channels were reduced to 8-bit for the target projection",
            );
            (eikopixel_01::ColorType::Rgba8, high_bytes(data))
        }
        eikopixel::ColorType::Rgb16 => {
            let data = surface.rgb16_pixels().map_err(lift_codec_loss)?;
            loss.push(
                "bit_depth_reduced",
                "16-bit surface channels were reduced to 8-bit for the target projection",
            );
            (eikopixel_01::ColorType::Rgb8, high_bytes(data))
        }
        eikopixel::ColorType::Gray16 => {
            let data = surface.gray16_pixels().map_err(lift_codec_loss)?;
            loss.push(
                "bit_depth_reduced",
                "16-bit surface channels were reduced to 8-bit for the target projection",
            );
            (eikopixel_01::ColorType::Gray8, high_bytes(data))
        }
        eikopixel::ColorType::GrayAlpha16 => {
            let data = surface.gray_alpha16_pixels().map_err(lift_codec_loss)?;
            loss.push(
                "bit_depth_reduced",
                "16-bit surface channels were reduced to 8-bit for the target projection",
            );
            (eikopixel_01::ColorType::GrayAlpha8, high_bytes(data))
        }
        eikopixel::ColorType::Cmyk8 => {
            let data = surface.cmyk8_pixels().map_err(lift_codec_loss)?;
            loss.push(
                "colorspace_converted",
                "CMYK surface was converted to RGB for the target projection",
            );
            color_space = eikopixel_01::ColorSpace::Srgb;
            (eikopixel_01::ColorType::Rgb8, cmyk_to_rgb(data))
        }
    };
    let bytes_per_pixel = match color_type {
        eikopixel_01::ColorType::Rgba8 => 4,
        eikopixel_01::ColorType::Rgb8 => 3,
        eikopixel_01::ColorType::Indexed8 | eikopixel_01::ColorType::Gray8 => 1,
        eikopixel_01::ColorType::GrayAlpha8 => 2,
    };
    let stride = surface.width as usize * bytes_per_pixel;
    Ok(eikopixel_01::Surface {
        width: surface.width,
        height: surface.height,
        stride,
        pixels,
        palette,
        color_type,
        color_space,
    })
}

/// Keeps the high byte of each big-endian 16-bit channel sample.
fn high_bytes(data: &[u8]) -> Vec<u8> {
    data.as_chunks::<2>()
        .0
        .iter()
        .map(|sample| sample[0])
        .collect()
}

/// Converts tightly packed CMYK-8 pixels to RGB-8 with the same naive
/// colour conversion the codec crates use.
fn cmyk_to_rgb(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() / 4 * 3);
    for pixel in data.as_chunks::<4>().0 {
        let key = u16::from(pixel[3]);
        for channel in &pixel[..3] {
            let value = u16::from(255 - channel) * (255 - key) / 255;
            out.push(value as u8);
        }
    }
    out
}

/// Expands a 0.1-line surface to a tightly packed RGBA-8 surface for targets
/// whose surface projection expects RGBA-8 (`eikopixel-png`,
/// `eikopixel-dib`, `eikomatrix_qr::from_surface`). An RGBA-8 surface passes
/// through unchanged.
fn legacy_rgba8(surface: eikopixel_01::Surface) -> Result<eikopixel_01::Surface, LossReport> {
    if surface.color_type == eikopixel_01::ColorType::Rgba8 {
        return Ok(surface);
    }
    let width = surface.width as usize;
    let height = surface.height as usize;
    let overflow = || LossReport::loss("surface-projection", "surface buffer size overflows");
    let row_bytes = match surface.color_type {
        eikopixel_01::ColorType::Rgba8 => unreachable!(),
        eikopixel_01::ColorType::Rgb8 => width.checked_mul(3).ok_or_else(overflow)?,
        eikopixel_01::ColorType::Gray8 | eikopixel_01::ColorType::Indexed8 => width,
        eikopixel_01::ColorType::GrayAlpha8 => width.checked_mul(2).ok_or_else(overflow)?,
    };
    let required = surface.stride.checked_mul(height).ok_or_else(overflow)?;
    if surface.stride < row_bytes || surface.pixels.len() < required {
        return Err(LossReport::loss(
            "surface-projection",
            "surface buffer is smaller than its declared layout",
        ));
    }
    let mut pixels = Vec::with_capacity(
        width
            .checked_mul(height)
            .and_then(|pixels| pixels.checked_mul(4))
            .ok_or_else(overflow)?,
    );
    for y in 0..height {
        let row = &surface.pixels[y * surface.stride..y * surface.stride + row_bytes];
        match surface.color_type {
            eikopixel_01::ColorType::Rgba8 => unreachable!(),
            eikopixel_01::ColorType::Rgb8 => {
                for pixel in row.as_chunks::<3>().0 {
                    pixels.extend_from_slice(&[pixel[0], pixel[1], pixel[2], 255]);
                }
            }
            eikopixel_01::ColorType::Gray8 => {
                for &value in row {
                    pixels.extend_from_slice(&[value, value, value, 255]);
                }
            }
            eikopixel_01::ColorType::GrayAlpha8 => {
                for pixel in row.as_chunks::<2>().0 {
                    pixels.extend_from_slice(&[pixel[0], pixel[0], pixel[0], pixel[1]]);
                }
            }
            eikopixel_01::ColorType::Indexed8 => {
                for &index in row {
                    let entry = surface.palette.get(usize::from(index)).ok_or_else(|| {
                        LossReport::loss(
                            "surface-projection",
                            format!(
                                "indexed surface references palette entry {index} but the palette has {} entries",
                                surface.palette.len()
                            ),
                        )
                    })?;
                    pixels.extend_from_slice(&[entry.red, entry.green, entry.blue, entry.alpha]);
                }
            }
        }
    }
    eikopixel_01::Surface::from_rgba8(surface.width, surface.height, pixels)
        .map_err(lift_surface_loss)
}

/// Projects `surface` into `format` through the target format model's
/// `FromSurface` impl / codec encoder and serializer. Encode losses (codec
/// `LossReport`) and any surface-bridge losses compose into the returned
/// report.
fn surface_to(
    surface: &eikopixel::Surface,
    format: Format,
) -> Result<(Vec<u8>, LossReport), Error> {
    match format {
        Format::Png => {
            let mut loss = LossReport::faithful();
            let legacy =
                surface_to_legacy(surface, &mut loss).map_err(|loss| Error::Projection { loss })?;
            let rgba = legacy_rgba8(legacy).map_err(|loss| Error::Projection { loss })?;
            let png =
                eikopixel_png::Png::from_surface(&rgba).map_err(|loss| Error::Projection {
                    loss: lift_surface_loss(loss),
                })?;
            Ok((png.serialize(), loss))
        }
        Format::Dib => {
            let mut loss = LossReport::faithful();
            let legacy =
                surface_to_legacy(surface, &mut loss).map_err(|loss| Error::Projection { loss })?;
            let rgba = legacy_rgba8(legacy).map_err(|loss| Error::Projection { loss })?;
            let image =
                eikopixel_dib::DibImage::from_surface(&rgba).map_err(|loss| Error::Projection {
                    loss: lift_surface_loss(loss),
                })?;
            Ok((eikopixel_dib::serialize_image(&image), loss))
        }
        Format::Jpeg => encode_codec(
            format,
            eikopixel_jpeg::encode(surface, &eikopixel_jpeg::EncodeOptions::default())
                .map_err(|error| error.to_string()),
        ),
        Format::Webp => encode_codec(
            format,
            eikopixel_webp::encode(surface, &eikopixel_webp::EncodeOptions::default())
                .map_err(|error| error.to_string()),
        ),
        Format::Tiff => encode_codec(
            format,
            eikopixel_tiff::encode(surface, &eikopixel_tiff::EncodeOptions::default())
                .map_err(|error| error.to_string()),
        ),
        Format::Gif => encode_codec(
            format,
            eikopixel_gif::encode(surface, &eikopixel_gif::EncodeOptions::default())
                .map_err(|error| error.to_string()),
        ),
        Format::Bmp => encode_codec(
            format,
            eikopixel_bmp::encode(surface, &eikopixel_bmp::EncodeOptions::default())
                .map_err(|error| error.to_string()),
        ),
        Format::Avif => encode_codec(
            format,
            eikopixel_avif::encode(surface, &eikopixel_avif::EncodeOptions::default())
                .map_err(|error| error.to_string()),
        ),
        Format::Jxl => encode_codec(
            format,
            eikopixel_jxl::encode(surface, &eikopixel_jxl::EncodeOptions::default())
                .map_err(|error| error.to_string()),
        ),
        Format::Heic => encode_codec(
            format,
            eikopixel_heic::encode(surface, &eikopixel_heic::EncodeOptions::default())
                .map_err(|error| error.to_string()),
        ),
        Format::Pnm => encode_codec(
            format,
            eikopixel_pnm::encode(surface, &eikopixel_pnm::EncodeOptions::default())
                .map_err(|error| error.to_string()),
        ),
        Format::Tga => encode_codec(
            format,
            eikopixel_tga::encode(surface, &eikopixel_tga::EncodeOptions::default())
                .map_err(|error| error.to_string()),
        ),
        Format::Qoi => encode_codec(
            format,
            eikopixel_qoi::encode(surface, &eikopixel_qoi::EncodeOptions::default())
                .map_err(|error| error.to_string()),
        ),
        Format::Dds => encode_codec(
            format,
            eikopixel_dds::encode(surface, &eikopixel_dds::EncodeOptions::default())
                .map_err(|error| error.to_string()),
        ),
        Format::Psd => {
            let document =
                eikopixel_psd::eikopixel::PsdDocument::from_surface(surface).map_err(|report| {
                    Error::Projection {
                        loss: lift_codec_loss(report),
                    }
                })?;
            let bytes = document.to_bytes().map_err(|error| Error::Serialize {
                format,
                detail: error.to_string(),
            })?;
            Ok((bytes, LossReport::faithful()))
        }
        Format::Svg
        | Format::Emf
        | Format::Cgm
        | Format::Pdf
        | Format::Ps
        | Format::Wmf
        | Format::Qr => Err(Error::Unsupported {
            from: format,
            to: format,
        }),
    }
}

/// Lifts a codec crate's encode result into the hub's bytes and loss report:
/// encode failures answer [`Error::Serialize`] with the crate's message and
/// encode losses compose into the returned report.
fn encode_codec(
    format: Format,
    result: Result<(Vec<u8>, eikopixel::LossReport), String>,
) -> Result<(Vec<u8>, LossReport), Error> {
    let (bytes, report) = result.map_err(|detail| Error::Serialize { format, detail })?;
    Ok((bytes, lift_codec_loss(report)))
}

// ---------------------------------------------------------------------------
// The matrix lane: bytes -> eikomatrix matrix symbol -> bytes.
// ---------------------------------------------------------------------------

/// Whether the hub wires any projection (drawing, surface, or matrix) for
/// this format.
fn has_any_projection(format: Format) -> bool {
    format.has_drawing_projection()
        || format.has_surface_projection()
        || format.has_matrix_projection()
}

/// The canonical `Qr` byte form: the standalone PNG rendering of the symbol
/// (`eikomatrix_qr::to_png` with default options).
fn qr_bytes(matrix: &QrMatrix) -> Vec<u8> {
    eikomatrix_qr::to_png(matrix, &eikomatrix_qr::PngOptions::default())
}

/// Converts `bytes` from `from` to `to` through the `eikomatrix`
/// matrix-symbol super-model: one side is [`Format::Qr`], the other is a
/// vector format (through the drawing model) or a raster format (through
/// the pixel surface).
fn matrix_convert(bytes: &[u8], from: Format, to: Format) -> Result<(Vec<u8>, LossReport), Error> {
    matrix_convert_with_options(bytes, from, to, &ConvertOptions::default())
}

/// [`matrix_convert`] with the pixel-surface [`ConvertOptions`] applied to
/// the surface side of the matrix lane.
fn matrix_convert_with_options(
    bytes: &[u8],
    from: Format,
    to: Format,
    options: &ConvertOptions,
) -> Result<(Vec<u8>, LossReport), Error> {
    if !has_any_projection(from) || !has_any_projection(to) {
        return Err(Error::Unsupported { from, to });
    }
    let mut loss = LossReport::faithful();
    let matrix = matrix_from(bytes, from, &mut loss, options)?;
    let (output, target_loss) = matrix_to_with_options(&matrix, to, options)?;
    loss.merge(target_loss);
    Ok((output, loss))
}

/// Decodes `bytes` as `format` and projects it into a [`QrMatrix`]:
/// `Qr` through its canonical PNG bytes and the `eikopixel` surface; a
/// vector format through its drawing projection and
/// [`QrMatrix::from_drawing`]; a raster format through its surface
/// projection and `eikomatrix_qr::from_surface`.
fn matrix_from(
    bytes: &[u8],
    format: Format,
    loss: &mut LossReport,
    options: &ConvertOptions,
) -> Result<QrMatrix, Error> {
    match format {
        Format::Qr => {
            let png = eikopixel_png::Png::decode(bytes).map_err(|error| Error::Decode {
                format,
                detail: error.to_string(),
            })?;
            let surface = png.to_surface().map_err(|loss| Error::Projection {
                loss: lift_surface_loss(loss),
            })?;
            eikomatrix_qr::from_surface(&surface).map_err(|loss| Error::Projection {
                loss: lift_matrix_loss(loss),
            })
        }
        Format::Svg | Format::Emf | Format::Cgm | Format::Pdf | Format::Ps | Format::Wmf => {
            let drawing = drawing_from(bytes, format, loss)?;
            QrMatrix::from_drawing(&drawing).map_err(|loss| Error::Projection { loss })
        }
        Format::Png
        | Format::Dib
        | Format::Jpeg
        | Format::Webp
        | Format::Tiff
        | Format::Gif
        | Format::Bmp
        | Format::Avif
        | Format::Jxl
        | Format::Heic
        | Format::Psd
        | Format::Pnm
        | Format::Tga
        | Format::Qoi
        | Format::Dds => {
            let surface = surface_from(bytes, format, loss)?;
            let surface = apply_surface_options(surface, options, loss)?;
            let legacy =
                surface_to_legacy(&surface, loss).map_err(|loss| Error::Projection { loss })?;
            let rgba = legacy_rgba8(legacy).map_err(|loss| Error::Projection { loss })?;
            eikomatrix_qr::from_surface(&rgba).map_err(|loss| Error::Projection {
                loss: lift_matrix_loss(loss),
            })
        }
    }
}

/// Projects `matrix` into `format`: `Qr` as its canonical PNG bytes, a
/// vector format through the drawing model (`QrMatrix::to_drawing`), a
/// raster format through the pixel surface (`QrMatrix::to_surface`), with
/// the pixel-surface [`ConvertOptions`] applied to the raster targets.
fn matrix_to_with_options(
    matrix: &QrMatrix,
    to: Format,
    options: &ConvertOptions,
) -> Result<(Vec<u8>, LossReport), Error> {
    match to {
        Format::Qr => Ok((qr_bytes(matrix), LossReport::faithful())),
        Format::Svg | Format::Emf | Format::Cgm | Format::Pdf | Format::Ps | Format::Wmf => {
            let drawing = matrix
                .to_drawing()
                .map_err(|loss| Error::Projection { loss })?;
            drawing_to(&drawing, to)
        }
        Format::Png
        | Format::Dib
        | Format::Jpeg
        | Format::Webp
        | Format::Tiff
        | Format::Gif
        | Format::Bmp
        | Format::Avif
        | Format::Jxl
        | Format::Heic
        | Format::Psd
        | Format::Pnm
        | Format::Tga
        | Format::Qoi
        | Format::Dds => {
            let surface = matrix.to_surface().map_err(|loss| Error::Projection {
                loss: lift_surface_loss(loss),
            })?;
            let surface = surface_from_legacy(surface);
            let mut loss = LossReport::faithful();
            let surface = apply_surface_options(surface, options, &mut loss)?;
            let (output, target_loss) = surface_to(&surface, to)?;
            loss.merge(target_loss);
            Ok((output, loss))
        }
    }
}

/// Lifts an `eikomatrix::LossReport` into the hub's [`LossReport`], one
/// entry per recorded loss.
fn lift_matrix_loss(loss: eikomatrix::LossReport) -> LossReport {
    let mut report = LossReport::faithful();
    for entry in loss.entries() {
        report.push(entry.code.clone(), entry.detail.clone());
    }
    report
}

/// Lifts an `eikopixel` 0.1-line `LossReport` (the PNG/DIB format models and
/// the `eikomatrix-qr` surface projection) into the hub's [`LossReport`], one
/// `surface-projection` entry per recorded loss.
fn lift_surface_loss(loss: eikopixel_01::LossReport) -> LossReport {
    let mut report = LossReport::faithful();
    for message in loss.into_losses() {
        report.push("surface-projection", message);
    }
    report
}

/// Lifts an `eikopixel` 0.2 `LossReport` (the raster codec crates' decode and
/// encode reports) into the hub's [`LossReport`]. Each codec entry is a
/// `"code: detail"` string carrying one of the crate's stable loss codes; an
/// entry without a code prefix is recorded as `codec-loss`.
fn lift_codec_loss(loss: eikopixel::LossReport) -> LossReport {
    let mut report = LossReport::faithful();
    for message in loss.into_losses() {
        match message.split_once(": ") {
            Some((code, detail)) if is_loss_code(code) => report.push(code, detail),
            _ => report.push("codec-loss", message),
        }
    }
    report
}

/// Whether `code` is a codec loss-code token (lowercase ASCII and
/// underscores, as the codec crates' `loss` modules declare).
fn is_loss_code(code: &str) -> bool {
    !code.is_empty()
        && code
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte == b'_')
}

#[cfg(test)]
mod tests {
    use super::*;

    const FORMATS: [Format; 22] = [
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

    const RASTERS: [Format; 15] = [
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
    ];

    #[test]
    fn same_format_is_never_supported() {
        for format in FORMATS {
            assert!(!supports(format, format), "{format} -> {format}");
        }
    }

    #[test]
    fn raster_to_vector_tracing_is_supported() {
        for from in RASTERS {
            for to in [
                Format::Svg,
                Format::Emf,
                Format::Cgm,
                Format::Pdf,
                Format::Ps,
                Format::Wmf,
            ] {
                assert!(supports(from, to), "{from} -> {to}");
            }
        }
    }

    #[test]
    fn vector_matrix_is_supported() {
        for from in [
            Format::Svg,
            Format::Emf,
            Format::Cgm,
            Format::Pdf,
            Format::Ps,
            Format::Wmf,
        ] {
            for to in FORMATS {
                if from == to {
                    continue;
                }
                assert!(supports(from, to), "{from} -> {to}");
            }
        }
    }

    #[test]
    fn wmf_reaches_and_is_reached_by_every_other_format() {
        assert!(Format::Wmf.is_vector());
        assert!(Format::Wmf.has_drawing_projection());
        assert!(Format::Wmf.has_writer());
        for from in FORMATS {
            if from != Format::Wmf {
                assert!(supports(from, Format::Wmf), "{from} -> wmf");
            }
        }
        for to in FORMATS {
            if to == Format::Wmf {
                continue;
            }
            assert!(supports(Format::Wmf, to), "wmf -> {to}");
        }
        assert!(!supports(Format::Wmf, Format::Wmf));
    }

    #[test]
    fn raster_lane_covers_png_dib_and_qr() {
        for from in RASTERS {
            for to in RASTERS {
                assert_eq!(supports(from, to), from != to, "{from} -> {to}");
            }
            assert!(supports(from, Format::Qr), "{from} -> qr");
            assert!(supports(Format::Qr, from), "qr -> {from}");
        }
    }

    #[test]
    fn qr_reaches_every_other_format_with_a_writer() {
        for to in FORMATS {
            if to == Format::Qr {
                continue;
            }
            assert!(supports(Format::Qr, to), "qr -> {to}");
            assert!(supports(to, Format::Qr), "{to} -> qr");
        }
        assert!(!supports(Format::Qr, Format::Qr));
    }

    #[test]
    fn tracing_errors_lift_into_projection_loss_reports() {
        let error = eikogram::TracingError {
            code: "surface-too-large".to_string(),
            detail: "surface has 17 pixels, above max_pixels 16".to_string(),
        };
        let loss = lift_tracing_error(error);
        assert_eq!(loss.entries().len(), 1);
        assert_eq!(loss.entries()[0].code, "surface-too-large");
        assert_eq!(
            loss.entries()[0].detail,
            "surface has 17 pixels, above max_pixels 16"
        );
        let display = Error::Projection { loss }.to_string();
        assert!(display.contains("surface-too-large"), "{display}");
    }

    #[test]
    fn postscript_profiles_map_to_language_levels() {
        assert_eq!(postscript_level(None).unwrap(), None);
        assert_eq!(
            postscript_level(Some("postscript-level-1")).unwrap(),
            Some(1)
        );
        assert_eq!(
            postscript_level(Some("postscript-level-2")).unwrap(),
            Some(2)
        );
        assert_eq!(
            postscript_level(Some("postscript-level-3")).unwrap(),
            Some(3)
        );
        assert_eq!(
            postscript_level(Some("postscript-level-4")).unwrap_err(),
            Error::UnknownProfile {
                format: Format::Ps,
                profile: "postscript-level-4".to_string(),
            }
        );
        assert_eq!(
            conform_profiles(Format::Ps),
            [
                "postscript-level-1",
                "postscript-level-2",
                "postscript-level-3"
            ]
        );
        assert!(Format::Ps.has_conform_lens());
        assert!(conform_profiles(Format::Wmf).is_empty());
        assert!(!Format::Wmf.has_conform_lens());
    }

    #[test]
    fn png_lens_profiles_are_the_png_12_profile_and_its_aliases() {
        assert_eq!(conform_profiles(Format::Png), ["png", "png-1.2", "png1"]);
        assert!(Format::Png.has_conform_lens());
        assert_eq!(png_conform::PROFILE_ID, "png-1.2");
        let error = Error::UnknownProfile {
            format: Format::Png,
            profile: "pngcheck".to_string(),
        };
        let message = error.to_string();
        assert!(
            message.contains("unknown profile `pngcheck` for png"),
            "{message}"
        );
        assert!(
            message.contains("known profiles: png, png-1.2, png1"),
            "{message}"
        );
    }

    #[test]
    fn emf_lens_profiles_are_emf_strict_and_tolerant() {
        assert_eq!(
            conform_profiles(Format::Emf),
            ["emf", "emf-strict", "emf-tolerant"]
        );
        assert!(Format::Emf.has_conform_lens());
        assert_eq!(emf_conform::PROFILE_ID, "emf");
        let error = Error::UnknownProfile {
            format: Format::Emf,
            profile: "emf-loose".to_string(),
        };
        let message = error.to_string();
        assert!(
            message.contains("unknown profile `emf-loose` for emf"),
            "{message}"
        );
        assert!(
            message.contains("known profiles: emf, emf-strict, emf-tolerant"),
            "{message}"
        );
    }

    #[test]
    fn unsupported_pair_agrees_with_convert() {
        for from in FORMATS {
            for to in FORMATS {
                if supports(from, to) {
                    continue;
                }
                assert!(matches!(
                    convert(&[], from, to),
                    Err(Error::Unsupported { .. })
                ));
            }
        }
    }

    #[test]
    fn codec_loss_reports_lift_their_loss_codes() {
        let mut report = eikopixel::LossReport::new();
        report.push("lossy_compression: JPEG is a lossy format (quality 85)");
        report.push("alpha_dropped: the alpha channel was dropped");
        report.push("free-form loss message");
        let lifted = lift_codec_loss(report);
        assert_eq!(lifted.entries().len(), 3);
        assert_eq!(lifted.entries()[0].code, "lossy_compression");
        assert_eq!(
            lifted.entries()[0].detail,
            "JPEG is a lossy format (quality 85)"
        );
        assert_eq!(lifted.entries()[1].code, "alpha_dropped");
        assert_eq!(lifted.entries()[1].detail, "the alpha channel was dropped");
        assert_eq!(lifted.entries()[2].code, "codec-loss");
        assert_eq!(lifted.entries()[2].detail, "free-form loss message");
    }

    #[test]
    fn cmyk_surfaces_convert_to_rgb_and_record_the_loss() {
        let surface = eikopixel::Surface::from_cmyk8(1, 1, vec![0, 0, 0, 0]).expect("CMYK surface");
        let mut loss = LossReport::faithful();
        let legacy = surface_to_legacy(&surface, &mut loss).expect("surface projects");
        assert_eq!(legacy.color_type, eikopixel_01::ColorType::Rgb8);
        assert_eq!(legacy.color_space, eikopixel_01::ColorSpace::Srgb);
        assert_eq!(legacy.pixels, vec![255, 255, 255]);
        assert_eq!(loss.entries().len(), 1);
        assert_eq!(loss.entries()[0].code, "colorspace_converted");
    }

    #[test]
    fn sixteen_bit_surfaces_reduce_to_high_bytes() {
        let surface =
            eikopixel::Surface::from_rgb16(1, 1, vec![0x12, 0x34, 0x56, 0x78, 0x9a, 0xbc])
                .expect("RGB-16 surface");
        let mut loss = LossReport::faithful();
        let legacy = surface_to_legacy(&surface, &mut loss).expect("surface projects");
        assert_eq!(legacy.color_type, eikopixel_01::ColorType::Rgb8);
        assert_eq!(legacy.pixels, vec![0x12, 0x56, 0x9a]);
        assert_eq!(loss.entries().len(), 1);
        assert_eq!(loss.entries()[0].code, "bit_depth_reduced");
    }

    #[test]
    fn legacy_indexed_surfaces_expand_to_rgba8() {
        let legacy = eikopixel_01::Surface {
            width: 2,
            height: 1,
            stride: 2,
            pixels: vec![0, 1],
            palette: vec![
                eikopixel_01::PaletteEntry {
                    red: 10,
                    green: 20,
                    blue: 30,
                    alpha: 40,
                },
                eikopixel_01::PaletteEntry {
                    red: 50,
                    green: 60,
                    blue: 70,
                    alpha: 80,
                },
            ],
            color_type: eikopixel_01::ColorType::Indexed8,
            color_space: eikopixel_01::ColorSpace::Srgb,
        };
        let rgba = legacy_rgba8(legacy).expect("indexed surface expands");
        assert_eq!(rgba.color_type, eikopixel_01::ColorType::Rgba8);
        assert_eq!(
            rgba.rgba8_pixels().expect("RGBA-8 pixels"),
            &[10, 20, 30, 40, 50, 60, 70, 80]
        );
    }

    #[test]
    fn rgba8_surfaces_round_trip_across_the_bridge_faithfully() {
        let modern = eikopixel::Surface::from_rgba8(2, 1, vec![1, 2, 3, 4, 5, 6, 7, 8])
            .expect("RGBA-8 surface");
        let mut loss = LossReport::faithful();
        let legacy = surface_to_legacy(&modern, &mut loss).expect("surface projects");
        assert!(loss.is_faithful(), "RGBA-8 bridge loss: {loss}");
        assert_eq!(surface_from_legacy(legacy), modern);
    }

    #[test]
    fn convert_options_default_is_unset_and_valid() {
        let options = ConvertOptions::default();
        assert!(options.is_default());
        assert_eq!(options.validate(), Ok(()));
    }

    #[test]
    fn convert_options_serialize_round_trip_and_reject_unknown_fields() {
        let options = ConvertOptions {
            resize: Some(ResizeOptions {
                width: Some(20),
                height: None,
                scale: None,
                method: Some(ResizeMethod::Lanczos3),
            }),
            color: Some(ColorOptions {
                intent: ColorIntent::Perceptual,
                black_point_compensation: true,
                target: Some("display-p3".into()),
            }),
            tracing: Some(TraceOptions {
                preset: Some("auto-color".into()),
                mode: Some("color".into()),
                noise: Some(4),
                ..TraceOptions::default()
            }),
            background: Some([255, 255, 255, 255]),
        };
        let json = serde_json::to_string(&options).expect("options serialize");
        let parsed: ConvertOptions = serde_json::from_str(&json).expect("options parse");
        assert_eq!(parsed, options);
        assert_eq!(options.validate(), Ok(()));
        let empty: ConvertOptions = serde_json::from_str("{}").expect("empty options parse");
        assert!(empty.is_default());
        assert!(serde_json::from_str::<ConvertOptions>(r#"{"bogus": 1}"#).is_err());
        assert!(serde_json::from_str::<ResizeOptions>(r#"{"bogus": 1}"#).is_err());
    }

    #[test]
    fn resize_options_resolve_scale_and_aspect_preserving_dimensions() {
        let scaled = ResizeOptions {
            scale: Some(1.5),
            ..ResizeOptions::default()
        };
        assert_eq!(scaled.validate(), Ok(()));
        assert_eq!(scaled.dimensions(10, 6), Ok((15, 9)));

        let width = ResizeOptions {
            width: Some(20),
            ..ResizeOptions::default()
        };
        assert_eq!(width.validate(), Ok(()));
        assert_eq!(width.dimensions(10, 6), Ok((20, 12)));

        let height = ResizeOptions {
            height: Some(3),
            ..ResizeOptions::default()
        };
        assert_eq!(height.validate(), Ok(()));
        assert_eq!(height.dimensions(10, 6), Ok((5, 3)));

        let exact = ResizeOptions {
            width: Some(4),
            height: Some(5),
            ..ResizeOptions::default()
        };
        assert_eq!(exact.validate(), Ok(()));
        assert_eq!(exact.dimensions(10, 6), Ok((4, 5)));
    }

    #[test]
    fn invalid_convert_options_report_invalid_option() {
        for (options, expected) in [
            (
                ConvertOptions {
                    resize: Some(ResizeOptions::default()),
                    ..ConvertOptions::default()
                },
                "resize requires",
            ),
            (
                ConvertOptions {
                    resize: Some(ResizeOptions {
                        width: Some(10),
                        scale: Some(2.0),
                        ..ResizeOptions::default()
                    }),
                    ..ConvertOptions::default()
                },
                "cannot be combined",
            ),
            (
                ConvertOptions {
                    resize: Some(ResizeOptions {
                        scale: Some(0.0),
                        ..ResizeOptions::default()
                    }),
                    ..ConvertOptions::default()
                },
                "finite positive",
            ),
            (
                ConvertOptions {
                    resize: Some(ResizeOptions {
                        width: Some(0),
                        ..ResizeOptions::default()
                    }),
                    ..ConvertOptions::default()
                },
                "non-zero",
            ),
            (
                ConvertOptions {
                    color: Some(ColorOptions {
                        target: Some("not-a-profile".into()),
                        ..ColorOptions::default()
                    }),
                    ..ConvertOptions::default()
                },
                "unknown colour target",
            ),
            (
                ConvertOptions {
                    tracing: Some(TraceOptions {
                        preset: Some("not-a-preset".into()),
                        ..TraceOptions::default()
                    }),
                    ..ConvertOptions::default()
                },
                "unknown tracing preset",
            ),
            (
                ConvertOptions {
                    tracing: Some(TraceOptions {
                        mode: Some("not-a-mode".into()),
                        ..TraceOptions::default()
                    }),
                    ..ConvertOptions::default()
                },
                "unknown tracing mode",
            ),
        ] {
            let error = options
                .validate()
                .expect_err("invalid option must be refused");
            assert!(
                matches!(&error, Error::InvalidOption { detail } if detail.contains(expected)),
                "expected {expected:?} in {error:?}"
            );
            let convert_error = convert_with_options(&[], Format::Svg, Format::Png, &options)
                .expect_err("convert_with_options refuses invalid options before decoding");
            assert_eq!(convert_error, error);
        }
    }

    #[test]
    fn tracing_presets_and_modes_parse_ids_and_display_names() {
        use eikogram::{TracingMode, TracingPreset};
        assert_eq!(parse_trace_preset("exact"), Some(TracingPreset::Exact));
        assert_eq!(
            parse_trace_preset("auto-color"),
            Some(TracingPreset::AutoColor)
        );
        assert_eq!(
            parse_trace_preset("Auto Color"),
            Some(TracingPreset::AutoColor)
        );
        assert_eq!(
            parse_trace_preset("High Fidelity Photo"),
            Some(TracingPreset::HighFidelityPhoto)
        );
        assert_eq!(
            parse_trace_preset("six-color"),
            Some(TracingPreset::SixColors)
        );
        assert_eq!(
            parse_trace_preset("black-and-white-logo"),
            Some(TracingPreset::BlackAndWhiteLogo)
        );
        assert_eq!(
            parse_trace_preset("flat-logo"),
            Some(TracingPreset::FlatLogo)
        );
        assert_eq!(parse_trace_preset("nope"), None);

        assert_eq!(parse_trace_mode("exact"), Some(TracingMode::Exact));
        assert_eq!(
            parse_trace_mode("black-and-white"),
            Some(TracingMode::BlackAndWhite)
        );
        assert_eq!(parse_trace_mode("greyscale"), Some(TracingMode::Grayscale));
        assert_eq!(parse_trace_mode("Color"), Some(TracingMode::Color));
        assert_eq!(parse_trace_mode("nope"), None);
    }

    #[test]
    fn tracing_options_map_preset_and_overrides() {
        let mapping = TraceOptions {
            preset: Some("six-colors".into()),
            mode: Some("color".into()),
            colors: Some(4),
            noise: Some(2),
            ignore_white: Some(true),
            ..TraceOptions::default()
        };
        let options = mapping.to_tracing_options().expect("tracing options map");
        let preset = eikogram::TracingOptions::preset(eikogram::TracingPreset::SixColors);
        assert_eq!(options.mode, preset.mode);
        assert_eq!(options.palette, preset.palette);
        assert_eq!(options.colors, 4);
        assert_eq!(options.noise, 2);
        assert!(options.ignore_white);
        assert_eq!(preset.colors, 6);

        let exact = TraceOptions::default()
            .to_tracing_options()
            .expect("default tracing options map");
        assert_eq!(exact, eikogram::TracingOptions::default());
    }

    #[test]
    fn raster_codec_capabilities_cover_the_hub_codecs() {
        for format in RASTERS {
            if format == Format::Psd {
                assert!(format.surface_caps().is_none());
                continue;
            }
            let caps = format
                .surface_caps()
                .unwrap_or_else(|| panic!("{format} has codec caps"));
            assert!(caps.read && caps.write, "{format} caps");
            assert!(
                eikopixel_caps::from_name(format.name()).is_some(),
                "{format}"
            );
        }
        assert!(Format::Svg.surface_caps().is_none());
        assert!(Format::Wmf.surface_caps().is_none());
        assert!(Format::Qr.surface_caps().is_none());
    }
}
