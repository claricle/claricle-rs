//! The conversion coverage gate (claricle/claricle#193).
//!
//! `tests/fixtures/conversion-matrix.tsv` is the deterministic conversion
//! ledger: one row for every ordered [`Format`] pair (all 484, including the
//! 22 same-format `unsupported` rows) recording the lane and projection the
//! pair composes through, the canonical source fixture its evidence uses, and
//! the measured outcome (`faithful`, `lossy`, or `refused`) with the loss
//! codes the hub records.
//!
//! The gate fails when the hub's `supports` matrix and the ledger diverge
//! in either direction, when a supported pair's real conversion disagrees
//! with the ledger's recorded loss report, or when the README matrix table
//! drifts from the ledger.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use claricle::{convert, supports, Error, Format, LossReport};
use eikomatrix_qr::{encode, PngOptions};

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

const LEDGER_HEADER: &str =
    "from\tto\tstatus\tlane\tprojection\treason\tfixture\toutcome\tloss_codes";

// ---------------------------------------------------------------------------
// Canonical programmatic source fixtures (one per source format). The
// builders mirror the fixtures in tests/convert.rs.
// ---------------------------------------------------------------------------

/// A 10x10 SVG with one red filled rectangle.
const SIMPLE_SVG: &str = concat!(
    "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\">",
    "<rect x=\"1\" y=\"1\" width=\"4\" height=\"4\" fill=\"#ff0000\"/>",
    "</svg>"
);

/// A faithful 100x100 PostScript page: a red-filled rectangle path.
const SIMPLE_PS: &str = concat!(
    "%!PS-Adobe-3.0\n",
    "%%BoundingBox: 0 0 100 100\n",
    "0.8 0 0 setrgbcolor\n",
    "newpath 10 20 moveto 40 20 lineto 40 50 lineto 10 50 lineto closepath fill\n",
    "showpage\n",
);

/// One standard WMF record: a 32-bit word count (including the 6-byte
/// header), the record function and the payload.
fn wmf_record(function: u16, body: &[u8]) -> Vec<u8> {
    assert!(
        body.len().is_multiple_of(2),
        "WMF record bodies are 16-bit aligned"
    );
    let size_words = u16::try_from((6 + body.len()) / 2).expect("record size fits a word count");
    let mut out = u32::from(size_words).to_le_bytes().to_vec();
    out.extend_from_slice(&function.to_le_bytes());
    out.extend_from_slice(body);
    out
}

/// A minimal standard WMF (MS-WMF metaheader + records) drawing one
/// red-filled rectangle on a 60x40 canvas: a solid red brush, the NULL_PEN
/// stock object and a `META_RECTANGLE` from (0, 0) to (60, 40).
fn wmf_rect_fixture() -> Vec<u8> {
    let mut records = Vec::new();
    records.extend(wmf_record(0x02FC, &[0, 0, 0xFF, 0, 0, 0, 0, 0])); // CreateBrushIndirect: solid red
    records.extend(wmf_record(0x012D, &[0, 0])); // SelectObject: object 0 (the red brush)
    records.extend(wmf_record(0x012D, &[0x08, 0x80])); // SelectObject: NULL_PEN stock object
    records.extend(wmf_record(0x041B, &[40, 0, 60, 0, 0, 0, 0, 0])); // Rectangle: bottom, right, top, left
    records.extend(wmf_record(0x0000, &[])); // EOF
    let total_bytes = 18 + records.len();
    assert!(
        total_bytes.is_multiple_of(2),
        "WMF records are 16-bit aligned"
    );
    let mut wmf = Vec::with_capacity(total_bytes);
    wmf.extend_from_slice(&1u16.to_le_bytes()); // file type: memory metafile
    wmf.extend_from_slice(&9u16.to_le_bytes()); // header size in words
    wmf.extend_from_slice(&0x0300u16.to_le_bytes()); // version
    wmf.extend_from_slice(
        &u32::try_from(total_bytes / 2)
            .expect("size fits")
            .to_le_bytes(),
    );
    wmf.extend_from_slice(&1u16.to_le_bytes()); // object table entries
    wmf.extend_from_slice(&7u32.to_le_bytes()); // largest record in words
    wmf.extend_from_slice(&0u16.to_le_bytes()); // parameters
    wmf.extend_from_slice(&records);
    wmf
}

fn short(class: u8, id: u8, params: &[u8]) -> Vec<u8> {
    let header = ((u16::from(class)) << 12) | ((u16::from(id) & 0x7F) << 5) | params.len() as u16;
    let mut out = header.to_be_bytes().to_vec();
    out.extend_from_slice(params);
    if params.len() % 2 == 1 {
        out.push(0);
    }
    out
}

fn cat(parts: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    for part in parts {
        out.extend_from_slice(part);
    }
    out
}

fn i16s(values: &[i64]) -> Vec<u8> {
    let mut out = Vec::new();
    for value in values {
        out.extend_from_slice(&(*value as i16).to_be_bytes());
    }
    out
}

fn cgm_string(value: &str) -> Vec<u8> {
    let mut out = vec![value.len() as u8];
    out.extend_from_slice(value.as_bytes());
    out
}

/// A minimal binary CGM (ISO/IEC 8632-3) metafile drawing one green-filled
/// polygon.
fn cgm_fill_fixture() -> Vec<u8> {
    cat(&[
        short(0, 1, &cgm_string("fixture")),   // BEGIN METAFILE
        short(1, 1, &i16s(&[1])),              // METAFILE VERSION 1
        short(0, 3, &cgm_string("P")),         // BEGIN PICTURE
        short(2, 2, &i16s(&[1])),              // COLOUR SELECTION MODE direct
        short(2, 6, &i16s(&[0, 0, 200, 100])), // VDC EXTENT
        short(2, 3, &i16s(&[0])),              // LINE WIDTH SPEC MODE absolute
        short(2, 5, &i16s(&[0])),              // EDGE WIDTH SPEC MODE absolute
        short(0, 4, &[]),                      // BEGIN PICTURE BODY
        short(5, 22, &i16s(&[1])),             // INTERIOR STYLE solid
        short(5, 23, &[0, 255, 0]),            // FILL COLOUR green
        short(4, 7, &i16s(&[20, 10, 60, 10, 60, 50, 20, 50])), // POLYGON
        short(0, 5, &[]),                      // END PICTURE
        short(0, 2, &[]),                      // END METAFILE
    ])
}

/// The hub's EMF output for the CGM polygon fixture.
fn polygon_emf_fixture() -> Vec<u8> {
    let (bytes, report) = convert(&cgm_fill_fixture(), Format::Cgm, Format::Emf)
        .expect("the CGM polygon fixture converts to EMF");
    assert!(report.is_faithful(), "CGM -> EMF fixture report: {report}");
    bytes
}

/// The hub's PDF output for the CGM polygon fixture.
fn polygon_pdf_fixture() -> Vec<u8> {
    let (bytes, report) = convert(&cgm_fill_fixture(), Format::Cgm, Format::Pdf)
        .expect("the CGM polygon fixture converts to PDF");
    assert!(report.is_faithful(), "CGM -> PDF fixture report: {report}");
    bytes
}

/// An 8x6 RGBA raster: one red rectangle at x 1..5, y 1..4 on a transparent
/// background.
fn raster_rect_rgba() -> (u32, u32, Vec<u8>) {
    let (width, height) = (8u32, 6u32);
    let mut rgba = vec![0u8; (width * height * 4) as usize];
    for y in 1..4 {
        for x in 1..5 {
            let index = ((y * width + x) * 4) as usize;
            rgba[index..index + 4].copy_from_slice(&[255, 0, 0, 255]);
        }
    }
    (width, height, rgba)
}

fn rect_png_fixture() -> Vec<u8> {
    let (width, height, rgba) = raster_rect_rgba();
    eikopixel_png::encode_rgba8(width, height, &rgba).expect("rectangle PNG encodes")
}

fn rect_dib_fixture() -> Vec<u8> {
    let (width, height, rgba) = raster_rect_rgba();
    eikopixel_dib::encode_rgba_as_bgra_rgb32(width as i32, height as i32, &rgba)
}

/// The red-rectangle raster as an `eikopixel` 0.2 surface, the input the
/// codec fixture encoders share.
fn rect_surface() -> eikopixel::Surface {
    let (width, height, rgba) = raster_rect_rgba();
    eikopixel::Surface::from_rgba8(width, height, rgba).expect("rectangle surface")
}

fn rect_jpeg_fixture() -> Vec<u8> {
    eikopixel_jpeg::encode(&rect_surface(), &eikopixel_jpeg::EncodeOptions::default())
        .expect("rectangle JPEG encodes")
        .0
}

fn rect_webp_fixture() -> Vec<u8> {
    eikopixel_webp::encode(&rect_surface(), &eikopixel_webp::EncodeOptions::default())
        .expect("rectangle WebP encodes")
        .0
}

fn rect_tiff_fixture() -> Vec<u8> {
    eikopixel_tiff::encode(&rect_surface(), &eikopixel_tiff::EncodeOptions::default())
        .expect("rectangle TIFF encodes")
        .0
}

fn rect_gif_fixture() -> Vec<u8> {
    eikopixel_gif::encode(&rect_surface(), &eikopixel_gif::EncodeOptions::default())
        .expect("rectangle GIF encodes")
        .0
}

fn rect_bmp_fixture() -> Vec<u8> {
    eikopixel_bmp::encode(&rect_surface(), &eikopixel_bmp::EncodeOptions::default())
        .expect("rectangle BMP encodes")
        .0
}

fn rect_avif_fixture() -> Vec<u8> {
    eikopixel_avif::encode(&rect_surface(), &eikopixel_avif::EncodeOptions::default())
        .expect("rectangle AVIF encodes")
        .0
}

fn rect_jxl_fixture() -> Vec<u8> {
    eikopixel_jxl::encode(&rect_surface(), &eikopixel_jxl::EncodeOptions::default())
        .expect("rectangle JPEG XL encodes")
        .0
}

fn rect_heic_fixture() -> Vec<u8> {
    eikopixel_heic::encode(&rect_surface(), &eikopixel_heic::EncodeOptions::default())
        .expect("rectangle HEIC encodes")
        .0
}

/// The red-rectangle raster encoded as a flattened PSD through the
/// `eikopixel-psd` `FromSurface` projection (the transparent background makes
/// it one `Composite` layer plus its merged composite).
fn rect_psd_fixture() -> Vec<u8> {
    eikopixel_psd::eikopixel::PsdDocument::from_surface(&rect_surface())
        .expect("rectangle PSD encodes")
        .to_bytes()
        .expect("rectangle PSD serializes")
}

/// The red-rectangle raster encoded as Netpbm through `eikopixel-pnm`
/// (default binary flavor: PAM P7 for the RGBA surface).
fn rect_pnm_fixture() -> Vec<u8> {
    eikopixel_pnm::encode(&rect_surface(), &eikopixel_pnm::EncodeOptions::default())
        .expect("rectangle PNM encodes")
        .0
}

/// The red-rectangle raster encoded as TGA through `eikopixel-tga` (default
/// run-length encoding).
fn rect_tga_fixture() -> Vec<u8> {
    eikopixel_tga::encode(&rect_surface(), &eikopixel_tga::EncodeOptions::default())
        .expect("rectangle TGA encodes")
        .0
}

/// The red-rectangle raster encoded as QOI through `eikopixel-qoi`.
fn rect_qoi_fixture() -> Vec<u8> {
    eikopixel_qoi::encode(&rect_surface(), &eikopixel_qoi::EncodeOptions::default())
        .expect("rectangle QOI encodes")
        .0
}

/// The red-rectangle raster encoded as an uncompressed DDS through
/// `eikopixel-dds`.
fn rect_dds_fixture() -> Vec<u8> {
    eikopixel_dds::encode(&rect_surface(), &eikopixel_dds::EncodeOptions::default())
        .expect("rectangle DDS encodes")
        .0
}

/// The canonical QR symbol bytes for "HELLO WORLD".
fn qr_fixture() -> Vec<u8> {
    let matrix = encode("HELLO WORLD").expect("QR fixture encodes");
    eikomatrix_qr::to_png(&matrix, &PngOptions::default())
}

/// The canonical fixture name and bytes for every source format. The
/// exhaustive `match` makes a new `Format` variant a compile error here
/// until the gate's fixture registry gains one too.
fn canonical_fixture_name(format: Format) -> &'static str {
    match format {
        Format::Svg => "simple-svg",
        Format::Emf => "polygon-emf",
        Format::Cgm => "polygon-cgm",
        Format::Pdf => "polygon-pdf",
        Format::Ps => "simple-ps",
        Format::Wmf => "rect-wmf",
        Format::Png => "rect-png",
        Format::Dib => "rect-dib",
        Format::Jpeg => "rect-jpeg",
        Format::Webp => "rect-webp",
        Format::Tiff => "rect-tiff",
        Format::Gif => "rect-gif",
        Format::Bmp => "rect-bmp",
        Format::Avif => "rect-avif",
        Format::Jxl => "rect-jxl",
        Format::Heic => "rect-heic",
        Format::Psd => "rect-psd",
        Format::Pnm => "rect-pnm",
        Format::Tga => "rect-tga",
        Format::Qoi => "rect-qoi",
        Format::Dds => "rect-dds",
        Format::Qr => "hello-world-qr",
    }
}

fn canonical_fixture(format: Format) -> Vec<u8> {
    match format {
        Format::Svg => SIMPLE_SVG.as_bytes().to_vec(),
        Format::Emf => polygon_emf_fixture(),
        Format::Cgm => cgm_fill_fixture(),
        Format::Pdf => polygon_pdf_fixture(),
        Format::Ps => SIMPLE_PS.as_bytes().to_vec(),
        Format::Wmf => wmf_rect_fixture(),
        Format::Png => rect_png_fixture(),
        Format::Dib => rect_dib_fixture(),
        Format::Jpeg => rect_jpeg_fixture(),
        Format::Webp => rect_webp_fixture(),
        Format::Tiff => rect_tiff_fixture(),
        Format::Gif => rect_gif_fixture(),
        Format::Bmp => rect_bmp_fixture(),
        Format::Avif => rect_avif_fixture(),
        Format::Jxl => rect_jxl_fixture(),
        Format::Heic => rect_heic_fixture(),
        Format::Psd => rect_psd_fixture(),
        Format::Pnm => rect_pnm_fixture(),
        Format::Tga => rect_tga_fixture(),
        Format::Qoi => rect_qoi_fixture(),
        Format::Dds => rect_dds_fixture(),
        Format::Qr => qr_fixture(),
    }
}

// ---------------------------------------------------------------------------
// The ledger.
// ---------------------------------------------------------------------------

#[derive(Debug, PartialEq, Eq)]
struct LedgerEntry {
    from: Format,
    to: Format,
    status: String,
    lane: String,
    projection: String,
    reason: String,
    fixture: String,
    outcome: String,
    loss_codes: Vec<String>,
}

impl LedgerEntry {
    fn serialize(&self) -> String {
        let loss_codes = if self.loss_codes.is_empty() {
            "-".to_string()
        } else {
            self.loss_codes.join(",")
        };
        format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            self.from.name(),
            self.to.name(),
            self.status,
            self.lane,
            self.projection,
            self.reason,
            self.fixture,
            self.outcome,
            loss_codes
        )
    }

    fn parse(line: &str) -> Result<Self, String> {
        let columns: Vec<&str> = line.split('\t').collect();
        if columns.len() != 9 {
            return Err(format!(
                "expected 9 tab-separated ledger columns, got {}: {line:?}",
                columns.len()
            ));
        }
        let from = format_from_name(columns[0])
            .ok_or_else(|| format!("unknown ledger source format `{}`", columns[0]))?;
        let to = format_from_name(columns[1])
            .ok_or_else(|| format!("unknown ledger target format `{}`", columns[1]))?;
        let loss_codes = if columns[8] == "-" {
            Vec::new()
        } else {
            columns[8]
                .split(',')
                .map(std::string::ToString::to_string)
                .collect()
        };
        Ok(Self {
            from,
            to,
            status: columns[2].to_string(),
            lane: columns[3].to_string(),
            projection: columns[4].to_string(),
            reason: columns[5].to_string(),
            fixture: columns[6].to_string(),
            outcome: columns[7].to_string(),
            loss_codes,
        })
    }
}

fn format_from_name(name: &str) -> Option<Format> {
    FORMATS.iter().copied().find(|format| format.name() == name)
}

fn parse_ledger(text: &str) -> Result<Vec<LedgerEntry>, String> {
    let mut lines = text
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'));
    match lines.next() {
        Some(header) if header == LEDGER_HEADER => {}
        Some(header) => return Err(format!("unexpected ledger header: {header:?}")),
        None => return Err("the conversion ledger is empty".to_string()),
    }
    lines.map(LedgerEntry::parse).collect()
}

fn ledger_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/conversion-matrix.tsv")
}

fn read_ledger() -> String {
    std::fs::read_to_string(ledger_path())
        .expect("tests/fixtures/conversion-matrix.tsv is readable")
}

// ---------------------------------------------------------------------------
// The code's support classification and conversion measurement.
// ---------------------------------------------------------------------------

fn assert_format_classification() {
    for format in FORMATS {
        let kinds = [format.is_vector(), format.is_raster(), format.is_matrix()];
        assert_eq!(
            kinds.iter().filter(|kind| **kind).count(),
            1,
            "{format} must be exactly one of vector, raster, or matrix"
        );
        assert_eq!(
            format.has_drawing_projection(),
            format.is_vector(),
            "{format}: drawing projection agrees with the vector kind"
        );
        assert_eq!(
            format.has_surface_projection(),
            format.is_raster(),
            "{format}: surface projection agrees with the raster kind"
        );
        assert_eq!(
            format.has_matrix_projection(),
            format.is_matrix(),
            "{format}: matrix projection agrees with the matrix kind"
        );
        assert!(
            format.has_writer(),
            "{format}: every hub format has a writer"
        );
    }
}

/// The lane and projection a supported `from -> to` pair composes through.
fn lane_projection(from: Format, to: Format) -> (&'static str, &'static str) {
    if from.is_matrix() || to.is_matrix() {
        let projection = if from.is_matrix() {
            if to.is_vector() {
                "matrix->drawing"
            } else {
                "matrix->surface"
            }
        } else if from.is_vector() {
            "drawing->matrix"
        } else {
            "surface->matrix"
        };
        ("matrix", projection)
    } else if from.is_vector() && to.is_vector() {
        ("vector", "drawing->drawing")
    } else if from.is_vector() && to.is_raster() {
        ("raster", "drawing->surface")
    } else if from.is_raster() && to.is_vector() {
        ("raster", "surface->drawing")
    } else {
        ("raster", "surface->surface")
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Measurement {
    outcome: &'static str,
    loss_codes: Vec<String>,
}

/// The sorted, unique loss codes of a report.
fn sorted_codes(loss: &LossReport) -> Vec<String> {
    let mut codes: Vec<String> = loss
        .entries()
        .iter()
        .map(|entry| entry.code.clone())
        .collect();
    codes.sort();
    codes.dedup();
    codes
}

/// Classifies one real conversion result: `faithful` (success, empty
/// report), `lossy` (success, loud report), or `refused`
/// (`Error::Projection`). Any other error or an empty successful output is a
/// gate failure.
fn measure_result(
    from: Format,
    to: Format,
    result: Result<(Vec<u8>, LossReport), Error>,
) -> Measurement {
    match result {
        Ok((output, report)) => {
            assert!(!output.is_empty(), "{from} -> {to} produced no bytes");
            let loss_codes = sorted_codes(&report);
            if report.is_faithful() {
                assert!(
                    loss_codes.is_empty(),
                    "{from} -> {to}: faithful report carries loss codes {loss_codes:?}"
                );
                Measurement {
                    outcome: "faithful",
                    loss_codes,
                }
            } else {
                assert!(
                    !loss_codes.is_empty(),
                    "{from} -> {to}: loud report without loss codes: {report}"
                );
                Measurement {
                    outcome: "lossy",
                    loss_codes,
                }
            }
        }
        Err(Error::Projection { loss }) => {
            let loss_codes = sorted_codes(&loss);
            assert!(
                !loss.is_faithful() && !loss_codes.is_empty(),
                "{from} -> {to}: refused without loss codes: {loss}"
            );
            Measurement {
                outcome: "refused",
                loss_codes,
            }
        }
        Err(error) => panic!("{from} -> {to}: unexpected conversion error: {error:?}"),
    }
}

/// Regenerates the full ledger from the live `supports` matrix and the real
/// conversions on the canonical fixtures.
fn generate_ledger() -> String {
    let mut out = String::new();
    out.push_str("# claricle conversion-matrix ledger (schema v1)\n");
    out.push_str("# One tab-separated row per ordered format pair (484 rows).\n");
    out.push_str("#   from, to       format names (svg, emf, cgm, pdf, ps, wmf, png, dib,\n");
    out.push_str("#                  jpeg, webp, tiff, gif, bmp, avif, jxl, heic, psd,\n");
    out.push_str("#                  pnm, tga, qoi, dds, qr)\n");
    out.push_str("#   status         supported | unsupported\n");
    out.push_str("#   lane           vector | raster | matrix (- when unsupported)\n");
    out.push_str("#   projection     drawing->drawing | drawing->surface | surface->drawing |\n");
    out.push_str("#                  surface->surface | drawing->matrix | matrix->drawing |\n");
    out.push_str("#                  matrix->surface | surface->matrix (- when unsupported)\n");
    out.push_str("#   reason         same-format | no-projection (- when supported)\n");
    out.push_str("#   fixture        canonical source fixture (- when unsupported)\n");
    out.push_str("#   outcome        faithful | lossy | refused, measured on the fixture (- when unsupported)\n");
    out.push_str("#   loss_codes     sorted unique comma-separated loss codes, or - for none\n");
    out.push_str("# Canonical source fixtures:\n");
    out.push_str("#   simple-svg      10x10 SVG with one red rectangle\n");
    out.push_str("#   polygon-emf     the hub's EMF output for polygon-cgm\n");
    out.push_str(
        "#   polygon-cgm     binary CGM (ISO/IEC 8632-3) drawing one green-filled polygon\n",
    );
    out.push_str("#   polygon-pdf     the hub's PDF output for polygon-cgm\n");
    out.push_str("#   simple-ps       100x100 PostScript page filling one red rectangle path\n");
    out.push_str("#   rect-wmf        standard WMF drawing one red-filled 60x40 rectangle\n");
    out.push_str("#   rect-png        8x6 RGBA PNG with one red rectangle\n");
    out.push_str("#   rect-dib        8x6 DIB with one red rectangle\n");
    out.push_str("#   rect-jpeg       8x6 JPEG encoded from the red-rectangle surface\n");
    out.push_str("#   rect-webp       8x6 lossless WebP encoded from the red-rectangle surface\n");
    out.push_str(
        "#   rect-tiff       8x6 uncompressed TIFF encoded from the red-rectangle surface\n",
    );
    out.push_str("#   rect-gif        8x6 GIF encoded from the red-rectangle surface\n");
    out.push_str("#   rect-bmp        8x6 BMP encoded from the red-rectangle surface\n");
    out.push_str("#   rect-avif       8x6 AVIF encoded from the red-rectangle surface\n");
    out.push_str("#   rect-jxl        8x6 JPEG XL encoded from the red-rectangle surface\n");
    out.push_str("#   rect-heic       8x6 HEIC encoded from the red-rectangle surface\n");
    out.push_str(
        "#   rect-psd        8x6 PSD encoded from the red-rectangle surface (Composite layer + merged composite)\n",
    );
    out.push_str(
        "#   rect-pnm        8x6 Netpbm (PAM P7) encoded from the red-rectangle surface\n",
    );
    out.push_str("#   rect-tga        8x6 RLE TGA encoded from the red-rectangle surface\n");
    out.push_str("#   rect-qoi        8x6 QOI encoded from the red-rectangle surface\n");
    out.push_str(
        "#   rect-dds        8x6 uncompressed DDS encoded from the red-rectangle surface\n",
    );
    out.push_str("#   hello-world-qr  canonical QR bytes for \"HELLO WORLD\"\n");
    out.push_str(LEDGER_HEADER);
    out.push('\n');
    for from in FORMATS {
        let source = canonical_fixture(from);
        for to in FORMATS {
            let entry = if supports(from, to) {
                let (lane, projection) = lane_projection(from, to);
                let measurement = measure_result(from, to, convert(&source, from, to));
                LedgerEntry {
                    from,
                    to,
                    status: "supported".to_string(),
                    lane: lane.to_string(),
                    projection: projection.to_string(),
                    reason: "-".to_string(),
                    fixture: canonical_fixture_name(from).to_string(),
                    outcome: measurement.outcome.to_string(),
                    loss_codes: measurement.loss_codes,
                }
            } else {
                LedgerEntry {
                    from,
                    to,
                    status: "unsupported".to_string(),
                    lane: "-".to_string(),
                    projection: "-".to_string(),
                    reason: if from == to {
                        "same-format".to_string()
                    } else {
                        "no-projection".to_string()
                    },
                    fixture: "-".to_string(),
                    outcome: "-".to_string(),
                    loss_codes: Vec::new(),
                }
            };
            out.push_str(&entry.serialize());
            out.push('\n');
        }
    }
    out
}

// ---------------------------------------------------------------------------
// The gate tests.
// ---------------------------------------------------------------------------

#[test]
fn ledger_matches_supported_pairs() {
    assert_format_classification();
    let entries = parse_ledger(&read_ledger()).expect("the conversion ledger parses");
    let mut seen = HashSet::new();
    for entry in &entries {
        assert!(
            seen.insert((entry.from, entry.to)),
            "duplicate ledger row for {} -> {}",
            entry.from,
            entry.to
        );
    }
    for from in FORMATS {
        for to in FORMATS {
            assert!(
                seen.contains(&(from, to)),
                "the ledger is missing the {from} -> {to} row; regenerate it with \
                 `cargo test --test matrix regenerate_conversion_ledger -- --ignored`"
            );
        }
    }
    assert_eq!(
        entries.len(),
        FORMATS.len() * FORMATS.len(),
        "the ledger has rows outside the format matrix"
    );

    let mut code_supported = HashSet::new();
    for from in FORMATS {
        for to in FORMATS {
            if supports(from, to) {
                code_supported.insert((from, to));
            }
        }
    }
    let mut ledger_supported = HashSet::new();
    for entry in &entries {
        assert!(
            entry.status == "supported" || entry.status == "unsupported",
            "{} -> {}: unknown ledger status `{}`",
            entry.from,
            entry.to,
            entry.status
        );
        if entry.status == "supported" {
            ledger_supported.insert((entry.from, entry.to));
        }
    }
    let mut only_code: Vec<&(Format, Format)> =
        code_supported.difference(&ledger_supported).collect();
    only_code.sort_by_key(|(from, to)| (from.name(), to.name()));
    let mut only_ledger: Vec<&(Format, Format)> =
        ledger_supported.difference(&code_supported).collect();
    only_ledger.sort_by_key(|(from, to)| (from.name(), to.name()));
    assert!(
        only_code.is_empty() && only_ledger.is_empty(),
        "the supported-pair matrix diverges from the ledger: supported by claricle::supports \
         but absent from the ledger: {only_code:?}; present in the ledger but unsupported by \
         claricle::supports: {only_ledger:?}"
    );

    for entry in &entries {
        let pair = format!("{} -> {}", entry.from, entry.to);
        if entry.status == "supported" {
            assert!(
                supports(entry.from, entry.to),
                "{pair}: the ledger marks it supported but claricle::supports is false"
            );
            assert_ne!(
                entry.from, entry.to,
                "{pair}: same-format row marked supported"
            );
            let (lane, projection) = lane_projection(entry.from, entry.to);
            assert_eq!(entry.lane, lane, "{pair}: lane drifted");
            assert_eq!(entry.projection, projection, "{pair}: projection drifted");
            assert_eq!(
                entry.reason, "-",
                "{pair}: a supported row carries a reason"
            );
            assert_eq!(
                entry.fixture,
                canonical_fixture_name(entry.from),
                "{pair}: fixture column drifted"
            );
            match entry.outcome.as_str() {
                "faithful" => assert!(
                    entry.loss_codes.is_empty(),
                    "{pair}: a faithful row carries loss codes"
                ),
                "lossy" | "refused" => assert!(
                    !entry.loss_codes.is_empty(),
                    "{pair}: a {} row carries no loss codes",
                    entry.outcome
                ),
                other => panic!("{pair}: unknown ledger outcome `{other}`"),
            }
            let mut sorted = entry.loss_codes.clone();
            sorted.sort();
            sorted.dedup();
            assert_eq!(
                entry.loss_codes, sorted,
                "{pair}: loss codes must be sorted and unique"
            );
        } else {
            assert!(
                !supports(entry.from, entry.to),
                "{pair}: the ledger marks it unsupported but claricle::supports is true"
            );
            let expected_reason = if entry.from == entry.to {
                "same-format"
            } else {
                "no-projection"
            };
            assert_eq!(
                entry.reason, expected_reason,
                "{pair}: wrong unsupported reason"
            );
            assert_eq!(
                (
                    entry.lane.as_str(),
                    entry.projection.as_str(),
                    entry.fixture.as_str(),
                    entry.outcome.as_str()
                ),
                ("-", "-", "-", "-"),
                "{pair}: an unsupported row carries conversion fields"
            );
            assert!(
                entry.loss_codes.is_empty(),
                "{pair}: an unsupported row carries loss codes"
            );
            let error = convert(&[], entry.from, entry.to)
                .expect_err("an unsupported pair must not convert");
            assert_eq!(
                error,
                Error::Unsupported {
                    from: entry.from,
                    to: entry.to
                },
                "{pair}: unexpected unsupported error"
            );
        }
    }
}

#[test]
fn ledger_evidence_matches_real_conversions() {
    let entries = parse_ledger(&read_ledger()).expect("the conversion ledger parses");
    let supported: Vec<&LedgerEntry> = entries
        .iter()
        .filter(|entry| entry.status == "supported")
        .collect();
    assert!(!supported.is_empty(), "the ledger has no supported pairs");
    let mut fixtures: HashMap<Format, Vec<u8>> = HashMap::new();
    for entry in supported {
        let pair = format!("{} -> {}", entry.from, entry.to);
        assert_eq!(
            entry.fixture,
            canonical_fixture_name(entry.from),
            "{pair}: fixture column drifted"
        );
        let source = fixtures
            .entry(entry.from)
            .or_insert_with(|| canonical_fixture(entry.from));
        // The same conversion runs twice: the bytes and the loss report (or
        // the projection refusal) must be identical.
        let first = convert(source.as_slice(), entry.from, entry.to);
        let second = convert(source.as_slice(), entry.from, entry.to);
        assert_eq!(
            first, second,
            "{pair}: conversion is not deterministic across runs"
        );
        let measurement = measure_result(entry.from, entry.to, first);
        assert_eq!(
            measurement.outcome,
            entry.outcome.as_str(),
            "{pair}: measured outcome drifted (measured {:?} with loss codes {:?}; ledger says \
             {:?} with loss codes {:?})",
            measurement.outcome,
            measurement.loss_codes,
            entry.outcome,
            entry.loss_codes
        );
        assert_eq!(
            measurement.loss_codes, entry.loss_codes,
            "{pair}: measured loss codes drifted from the ledger"
        );
    }
}

#[test]
fn readme_matrix_matches_ledger() {
    let entries = parse_ledger(&read_ledger()).expect("the conversion ledger parses");
    let rows = readme_matrix_rows();
    let row_formats: Vec<Format> = rows.iter().map(|(format, _)| *format).collect();
    assert_eq!(
        row_formats, FORMATS,
        "README.md Format coverage table rows drifted"
    );
    for (from, cells) in rows {
        for (index, to) in FORMATS.iter().copied().enumerate() {
            let status = entries
                .iter()
                .find(|entry| entry.from == from && entry.to == to)
                .unwrap_or_else(|| panic!("the ledger has no row for {from} -> {to}"))
                .status
                .as_str();
            let expected = if status == "supported" { "YES" } else { "—" };
            assert_eq!(
                cells[index], expected,
                "README.md matrix cell {from} -> {to} drifted from the ledger"
            );
        }
    }
}

/// Parses the `## Format coverage` `YES`/`—` matrix out of README.md.
fn readme_matrix_rows() -> Vec<(Format, Vec<String>)> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("README.md");
    let text = std::fs::read_to_string(path).expect("README.md is readable");
    let mut lines = text.lines();
    let heading = lines
        .by_ref()
        .find(|line| line.trim() == "## Format coverage");
    assert!(
        heading.is_some(),
        "README.md has no `## Format coverage` section"
    );
    let mut table: Vec<&str> = Vec::new();
    for line in lines {
        let trimmed = line.trim();
        if trimmed.starts_with('|') {
            table.push(trimmed);
        } else if !table.is_empty() {
            break;
        }
    }
    assert!(
        table.len() >= 2,
        "README.md Format coverage table is missing"
    );
    let cells = |line: &str| -> Vec<String> {
        line.trim_matches('|')
            .split('|')
            .map(|cell| cell.trim().trim_matches('`').to_string())
            .collect()
    };
    let header = cells(table[0]);
    let expected_header: Vec<String> = std::iter::once("from \\ to".to_string())
        .chain(FORMATS.iter().map(|format| format.name().to_string()))
        .collect();
    assert_eq!(
        header, expected_header,
        "README.md Format coverage table header drifted"
    );
    let mut rows = Vec::new();
    for line in &table[2..] {
        let cells = cells(line);
        assert_eq!(
            cells.len(),
            FORMATS.len() + 1,
            "README.md Format coverage row has the wrong column count: {line}"
        );
        let from = format_from_name(&cells[0])
            .unwrap_or_else(|| panic!("README.md matrix row names unknown format `{}`", cells[0]));
        rows.push((from, cells[1..].to_vec()));
    }
    rows
}

// ---------------------------------------------------------------------------
// Ledger maintenance and the load-tolerant performance smoke test.
// ---------------------------------------------------------------------------

#[test]
#[ignore = "regenerates tests/fixtures/conversion-matrix.tsv from live conversions"]
fn regenerate_conversion_ledger() {
    let path = ledger_path();
    let generated = generate_ledger();
    std::fs::create_dir_all(path.parent().expect("the ledger path has a parent"))
        .expect("tests/fixtures is creatable");
    std::fs::write(&path, generated).expect("the conversion ledger is writable");
    println!("wrote {}", path.display());
}

fn budget_from_env(name: &str, default_ms: u64) -> Duration {
    let millis = match std::env::var(name) {
        Ok(value) => value
            .parse::<u64>()
            .unwrap_or_else(|error| panic!("{name}={value:?} is not a millisecond count: {error}")),
        Err(_) => default_ms,
    };
    Duration::from_millis(millis)
}

#[test]
#[ignore = "perf smoke; run explicitly with `cargo test --test matrix conversion_matrix_within_perf_budget -- --ignored`"]
fn conversion_matrix_within_perf_budget() {
    let pair_budget = budget_from_env("CLARICLE_PERF_PAIR_BUDGET_MS", 10_000);
    let total_budget = budget_from_env("CLARICLE_PERF_TOTAL_BUDGET_MS", 120_000);
    let entries = parse_ledger(&read_ledger()).expect("the conversion ledger parses");
    let mut fixtures: HashMap<Format, Vec<u8>> = HashMap::new();
    let mut total = Duration::ZERO;
    let mut slowest = Duration::ZERO;
    let mut slowest_pair = String::new();
    let mut timed = 0usize;
    for entry in entries.iter().filter(|entry| entry.status == "supported") {
        let source = fixtures
            .entry(entry.from)
            .or_insert_with(|| canonical_fixture(entry.from));
        let start = Instant::now();
        let result = convert(source.as_slice(), entry.from, entry.to);
        let elapsed = start.elapsed();
        let measurement = measure_result(entry.from, entry.to, result);
        assert_eq!(
            measurement.outcome,
            entry.outcome.as_str(),
            "{} -> {}: measured outcome drifted while timing",
            entry.from,
            entry.to
        );
        assert!(
            elapsed <= pair_budget,
            "{} -> {} took {elapsed:?}, over the per-pair budget {pair_budget:?}; set \
             CLARICLE_PERF_PAIR_BUDGET_MS to override",
            entry.from,
            entry.to
        );
        total += elapsed;
        timed += 1;
        if elapsed > slowest {
            slowest = elapsed;
            slowest_pair = format!("{} -> {}", entry.from, entry.to);
        }
    }
    assert!(timed > 0, "no supported pairs were timed");
    assert!(
        total <= total_budget,
        "the {timed} supported pairs took {total:?}, over the total budget {total_budget:?}; \
         set CLARICLE_PERF_TOTAL_BUDGET_MS to override"
    );
    println!("timed {timed} supported pairs in {total:?} (slowest {slowest_pair}: {slowest:?})");
}
