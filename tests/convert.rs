//! The hub's conversion entry point: the vector matrix through the Eikogram
//! Drawing Model (SVG, EMF, CGM, PDF, PS, and source-only WMF playback), the
//! raster lane through the `eikopixel` pixel surface (PNG, DIB, JPEG, WebP,
//! TIFF, GIF, BMP, AVIF, JPEG XL, HEIC), the raster -> vector tracing lane
//! through `eikogram::tracing`, the QR lane through the `eikomatrix`
//! matrix-symbol super-model, and the clear unsupported-pair errors.

use claricle::{convert, supports, Error, Format, LossReport};
use eikomatrix_qr::{encode, from_surface, PngOptions, QrMatrix};
use eikopixel_01::ToSurface;

/// Every raster format the hub wires through the surface lane.
const RASTERS: [Format; 10] = [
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
];

const SIMPLE_SVG: &str = concat!(
    "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\">",
    "<rect x=\"1\" y=\"1\" width=\"4\" height=\"4\" fill=\"#ff0000\"/>",
    "</svg>"
);

/// A CGM clear-text metafile (ISO/IEC 8632-4) exercising the drawing
/// vocabulary: polyline, polygon, rectangle, circle, and the paint state.
const CLEAR_TEXT_CGM: &str = r#"
% a hand-written clear-text metafile %
begmf 'sample';
mfversion 1;
colourprecision 8;
vdctype INTEGER;
integerprecision 16;
indexprecision 16;
realprec FIXED 16 16;
begpic "P";
colrmode DIRECT;
vdcext (0,0) (200,100);
linewidthmode ABSOLUTE;
edgewidthmode ABSOLUTE;
begpicbody;
linecolour 255,0,0;
linewidth 3;
linetype 1;
line (10,10) (50,10) (50,40);
polygon (20,10),(60,10),(60,50),(20,50);
interiorstyle SOLID;
fillcolour 0 255 0;
edgevis ON;
edgecolour 0,0,255;
edgewidth 2;
edgetype 1;
rect 100 20 160 70;
circle (100,50) 10;
endpic;
endmf;
"#;

/// A faithful PostScript page: a red-filled rectangle on a 100 x 100 page.
/// The page projection carries the fill paint and path without loss.
const SIMPLE_PS: &str = concat!(
    "%!PS-Adobe-3.0\n",
    "%%BoundingBox: 0 0 100 100\n",
    "0.8 0 0 setrgbcolor\n",
    "newpath 10 20 moveto 40 20 lineto 40 50 lineto 10 50 lineto closepath fill\n",
    "showpage\n",
);

/// A lossy PostScript page with only an unsupported shading operator.
const LOSSY_PS: &str = concat!(
    "%!PS-Adobe-3.0\n",
    "%%BoundingBox: 0 0 100 100\n",
    "0 0 100 100 shfill\n",
    "showpage\n",
);

// ---------------------------------------------------------------------------
// A byte-exact binary CGM fixture builder (ISO/IEC 8632-3 short-form
// elements), used to mint a clean drawing source for the vector matrix.
// ---------------------------------------------------------------------------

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

/// A minimal CGM metafile drawing one green-filled polygon: no stroke, so
/// the drawing lowers cleanly to every vector target.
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

// ---------------------------------------------------------------------------
// A standard WMF fixture builder (MS-WMF metaheader + records): a red-filled
// 60x40 rectangle drawn with the NULL_PEN stock pen.
// ---------------------------------------------------------------------------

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

/// A standard WMF metaheader followed by `records`; the declared metafile
/// size and largest-record words match the assembled bytes.
fn wmf_document(version: u16, object_count: u16, max_record: u32, records: &[Vec<u8>]) -> Vec<u8> {
    let body_len: usize = records.iter().map(Vec::len).sum();
    let total_bytes = 18 + body_len;
    assert!(
        total_bytes.is_multiple_of(2),
        "WMF records are 16-bit aligned"
    );
    let mut wmf = Vec::with_capacity(total_bytes);
    wmf.extend_from_slice(&1u16.to_le_bytes()); // file type: memory metafile
    wmf.extend_from_slice(&9u16.to_le_bytes()); // header size in words
    wmf.extend_from_slice(&version.to_le_bytes());
    wmf.extend_from_slice(
        &u32::try_from(total_bytes / 2)
            .expect("size fits")
            .to_le_bytes(),
    );
    wmf.extend_from_slice(&object_count.to_le_bytes());
    wmf.extend_from_slice(&max_record.to_le_bytes());
    wmf.extend_from_slice(&0u16.to_le_bytes()); // parameters
    for record in records {
        wmf.extend_from_slice(record);
    }
    wmf
}

/// The records drawing one red-filled rectangle from (0, 0) to (60, 40)
/// without a stroke, then EOF.
fn wmf_rect_records() -> Vec<Vec<u8>> {
    vec![
        // CreateBrushIndirect: BS_SOLID red (COLORREF 0x000000FF), hatch 0.
        wmf_record(0x02FC, &[0, 0, 0xFF, 0, 0, 0, 0, 0]),
        wmf_record(0x012D, &[0, 0]), // SelectObject: object 0 (red brush)
        wmf_record(0x012D, &[0x08, 0x80]), // SelectObject: NULL_PEN stock object
        // Rectangle: bottom 40, right 60, top 0, left 0.
        wmf_record(0x041B, &[40, 0, 60, 0, 0, 0, 0, 0]),
        wmf_record(0x0000, &[]), // EOF
    ]
}

/// The canonical WMF fixture: a standard WMF drawing one red-filled 60x40
/// rectangle.
fn wmf_rect_fixture() -> Vec<u8> {
    wmf_document(0x0300, 1, 7, &wmf_rect_records())
}

/// The same drawing under a different metafile version word.
fn wmf_rect_fixture_with_version(version: u16) -> Vec<u8> {
    wmf_document(version, 1, 7, &wmf_rect_records())
}

/// A valid standard WMF that draws nothing: playback cannot establish a
/// canvas.
fn empty_wmf_fixture() -> Vec<u8> {
    wmf_document(0x0300, 0, 3, &[wmf_record(0x0000, &[])])
}

/// The rectangle WMF without its EOF record: parsing recovers the framed
/// prefix with a missing-EOF diagnostic and playback fails as a decode
/// error.
fn wmf_missing_eof_fixture() -> Vec<u8> {
    let mut records = wmf_rect_records();
    records.pop();
    wmf_document(0x0300, 1, 7, &records)
}

fn tiny_png() -> Vec<u8> {
    let rgba = [
        255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
    ];
    eikopixel_png::encode_rgba8(2, 2, &rgba).expect("2x2 PNG fixture encodes")
}

fn loud_loss(error: Error, expected_code: &str) -> LossReport {
    let loss = match error {
        Error::Projection { loss } => loss,
        other => panic!("expected an Error::Projection loss, got {other:?}"),
    };
    assert!(!loss.is_faithful(), "the report must be loud");
    assert!(
        loss.entries()
            .iter()
            .any(|entry| entry.code == expected_code),
        "expected loss code {expected_code}, got {loss}"
    );
    loss
}

fn convert_ok(bytes: &[u8], from: Format, to: Format) -> Vec<u8> {
    let (output, report) =
        convert(bytes, from, to).unwrap_or_else(|error| panic!("{from} -> {to}: {error}"));
    assert!(!output.is_empty(), "{from} -> {to} produced no bytes");
    assert!(report.is_faithful(), "{from} -> {to} report: {report}");
    output
}

// ---------------------------------------------------------------------------
// The original SVG <-> EMF pairs.
// ---------------------------------------------------------------------------

#[test]
fn svg_to_emf_returns_emf_bytes_and_a_faithful_report() {
    let (emf, report) = convert(SIMPLE_SVG.as_bytes(), Format::Svg, Format::Emf)
        .expect("SVG -> EMF conversion succeeds");
    assert!(!emf.is_empty());
    // EMF envelope: record type 1 (EMR_HEADER) and the " EMF" signature at
    // byte offset 40.
    assert_eq!(&emf[..4], &[1, 0, 0, 0]);
    assert_eq!(&emf[40..44], b" EMF");
    assert_eq!(report, LossReport::faithful());
    assert!(report.is_faithful());
}

#[test]
fn emf_to_svg_round_trips_through_the_hub() {
    let (emf, report) = convert(SIMPLE_SVG.as_bytes(), Format::Svg, Format::Emf)
        .expect("SVG -> EMF conversion succeeds");
    assert!(report.is_faithful());
    let (svg, report) =
        convert(&emf, Format::Emf, Format::Svg).expect("EMF -> SVG conversion succeeds");
    assert!(report.is_faithful());
    let svg = String::from_utf8(svg).expect("SVG output is UTF-8");
    assert!(svg.starts_with("<?xml"), "{svg}");
    assert!(svg.contains("<svg"), "{svg}");
}

// ---------------------------------------------------------------------------
// The vector matrix (SVG, EMF, CGM, PDF, PS) through the Eikogram Drawing Model.
// ---------------------------------------------------------------------------

#[test]
fn cgm_fixture_converts_to_every_vector_target() {
    let cgm = cgm_fill_fixture();
    let svg =
        String::from_utf8(convert_ok(&cgm, Format::Cgm, Format::Svg)).expect("SVG output is UTF-8");
    assert!(svg.starts_with("<?xml"), "{svg}");
    assert!(svg.contains("<svg"), "{svg}");

    let emf = convert_ok(&cgm, Format::Cgm, Format::Emf);
    assert_eq!(&emf[..4], &[1, 0, 0, 0]);
    assert_eq!(&emf[40..44], b" EMF");

    let pdf = convert_ok(&cgm, Format::Cgm, Format::Pdf);
    assert!(pdf.starts_with(b"%PDF-"), "{:?}", &pdf[..pdf.len().min(8)]);
    assert!(pdf.ends_with(b"%%EOF\n"));
}

#[test]
fn cgm_clear_text_input_projects_through_the_hub() {
    for target in [Format::Svg, Format::Emf] {
        let output = convert_ok(CLEAR_TEXT_CGM.as_bytes(), Format::Cgm, target);
        if target == Format::Svg {
            let svg = String::from_utf8(output).expect("SVG output is UTF-8");
            assert!(svg.starts_with("<?xml"), "{svg}");
            assert!(svg.contains("<svg"), "{svg}");
        }
    }
    let (pdf, report) = convert(CLEAR_TEXT_CGM.as_bytes(), Format::Cgm, Format::Pdf).unwrap();
    assert_eq!(eikogram_pdf::parse(&pdf).unwrap().pages().len(), 1);
    assert!(report
        .entries()
        .iter()
        .any(|entry| entry.code == "shape-approximated"));
}

#[test]
fn every_ordered_vector_pair_is_faithful_or_loud() {
    let cgm = cgm_fill_fixture();
    let emf = convert_ok(&cgm, Format::Cgm, Format::Emf);
    let pdf = convert_ok(&cgm, Format::Cgm, Format::Pdf);
    let svg = convert_ok(&cgm, Format::Cgm, Format::Svg);
    let ps = convert_ok(&cgm, Format::Cgm, Format::Ps);
    let samples = [
        (Format::Cgm, cgm),
        (Format::Emf, emf),
        (Format::Pdf, pdf),
        (Format::Svg, svg),
        (Format::Ps, ps),
    ];
    let sample = |format: Format| -> &[u8] {
        &samples
            .iter()
            .find(|(candidate, _)| *candidate == format)
            .expect("sample present")
            .1
    };

    // Faithful pairs: every target projection carries the drawing cleanly.
    for (from, to) in [
        (Format::Cgm, Format::Svg),
        (Format::Cgm, Format::Emf),
        (Format::Cgm, Format::Pdf),
        (Format::Cgm, Format::Ps),
        (Format::Pdf, Format::Svg),
        (Format::Pdf, Format::Emf),
        (Format::Pdf, Format::Cgm),
        (Format::Pdf, Format::Ps),
        (Format::Emf, Format::Svg),
        (Format::Emf, Format::Pdf),
        (Format::Svg, Format::Emf),
        (Format::Ps, Format::Svg),
        (Format::Ps, Format::Emf),
        (Format::Ps, Format::Cgm),
        (Format::Ps, Format::Pdf),
    ] {
        let output = convert_ok(sample(from), from, to);
        if to == Format::Cgm {
            assert!(eikogram_cgm::Document::parse(&output).is_ok());
        }
        if to == Format::Ps {
            assert!(output.starts_with(b"%!PS-Adobe-3.0"));
        }
    }

    let (pdf, report) = convert(sample(Format::Svg), Format::Svg, Format::Pdf).unwrap();
    assert_eq!(eikogram_pdf::parse(&pdf).unwrap().pages().len(), 1);
    assert!(report
        .entries()
        .iter()
        .any(|entry| entry.code == "run-device-paint"));

    // Loud pairs: the published projection refuses what it cannot carry and
    // names the loss.
    for (from, to, code) in [
        // The SVG ingest carries device-space fields CGM/PS cannot express.
        (Format::Svg, Format::Cgm, "cgm-lower-draw-field"),
        (Format::Svg, Format::Ps, "run-device-paint"),
        // The EMF projection always carries stroke line style; CGM cannot,
        // and PostScript splits a combined fill/stroke run.
        (Format::Emf, Format::Cgm, "cgm-lower-line-style"),
        (Format::Emf, Format::Ps, "paint-split"),
    ] {
        let error = match convert(sample(from), from, to) {
            Ok((output, report)) => panic!(
                "{from} -> {to} must be loud, got {} bytes and report {report}",
                output.len()
            ),
            Err(error) => error,
        };
        loud_loss(error, code);
    }
}

// ---------------------------------------------------------------------------
// The PostScript lane (Format::Ps) through the eikogram drawing projection.
// ---------------------------------------------------------------------------

#[test]
fn postscript_fixture_converts_to_svg_and_rasterizes_to_png() {
    let svg = String::from_utf8(convert_ok(SIMPLE_PS.as_bytes(), Format::Ps, Format::Svg))
        .expect("SVG output is UTF-8");
    assert!(svg.starts_with("<?xml"), "{svg}");
    assert!(svg.contains("<svg"), "{svg}");

    let (png, report) = convert(SIMPLE_PS.as_bytes(), Format::Ps, Format::Png)
        .expect("PS -> PNG conversion succeeds");
    assert!(report.is_faithful(), "PS -> PNG report: {report}");
    assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);
    let surface = surface_of_png(&png);
    assert_eq!((surface.width, surface.height), (100, 100));
    // The red fill covers x 10..40 and (PostScript y up) screen y 50..80.
    assert_eq!(rgba_pixel(&surface, 20, 65), [204, 0, 0, 255]);
    assert_eq!(rgba_pixel(&surface, 20, 30), [0, 0, 0, 0]);
    assert_eq!(rgba_pixel(&surface, 50, 65), [0, 0, 0, 0]);

    let dib = convert_ok(SIMPLE_PS.as_bytes(), Format::Ps, Format::Dib);
    assert_eq!(&dib[..4], &[40, 0, 0, 0]);
}

#[test]
fn a_clean_drawing_converts_to_postscript_through_drawing_to_postscript() {
    let cgm = cgm_fill_fixture();
    let (ps, report) =
        convert(&cgm, Format::Cgm, Format::Ps).expect("CGM -> PS conversion succeeds");
    assert!(report.is_faithful(), "CGM -> PS report: {report}");
    let text = std::str::from_utf8(&ps).expect("PS output is UTF-8");
    assert!(text.starts_with("%!PS-Adobe-3.0"), "{text}");
    assert!(text.contains("%%BoundingBox: 0 0 200 100"), "{text}");
    assert!(text.contains("fill"), "{text}");
    assert!(text.trim_end().ends_with("showpage"), "{text}");

    // The lowered page projects back into the same drawing.
    let (svg, report) = convert(&ps, Format::Ps, Format::Svg).expect("PS -> SVG succeeds");
    assert!(report.is_faithful(), "PS -> SVG report: {report}");
    let svg = String::from_utf8(svg).expect("SVG output is UTF-8");
    assert!(svg.contains("<svg"), "{svg}");
}

#[test]
fn svg_to_postscript_is_loud_about_svg_device_paint() {
    // The SVG ingest carries resolved device paint (and shape provenance)
    // the PostScript lowerer refuses, so the hub answers the projection loss.
    let error = convert(SIMPLE_SVG.as_bytes(), Format::Svg, Format::Ps)
        .expect_err("SVG -> PS must be loud");
    loud_loss(error, "run-device-paint");
}

#[test]
fn corpus_pdf_reports_projection_losses_and_repeats_exactly() {
    let examples = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/examples");
    for file in [
        "emfsvg/img.emf",
        "emf2eps/img.emf",
        "emf2ps/img.emf",
        "eps2emf/ref.emf",
        "ps2emf/ref.emf",
        "svg2emf/ref.emf",
        "eps2svg/img.eps",
        "eps2emf/img.eps",
        "eps2ps/img.eps",
        "emf2eps/ref.eps",
        "ps2eps/ref.eps",
        "svg2eps/ref.eps",
        "ps2svg/img.ps",
        "ps2emf/img.ps",
        "ps2eps/img.ps",
        "emf2ps/ref.ps",
        "eps2ps/ref.ps",
        "svg2ps/ref.ps",
    ] {
        let from = if file.ends_with(".emf") {
            Format::Emf
        } else {
            Format::Ps
        };
        let source = std::fs::read(examples.join(file)).unwrap();
        let (pdf, report) =
            convert(&source, from, Format::Pdf).unwrap_or_else(|error| panic!("{file}: {error}"));
        let expected = match file {
            "svg2emf/ref.emf" => Some(("shape-approximated", "ellipse")),
            "eps2svg/img.eps" => Some(("operator-unsupported", "def")),
            "ps2svg/img.ps" => Some(("operator-unsupported", "where")),
            _ => None,
        };
        if let Some((code, detail)) = expected {
            assert!(
                report
                    .entries()
                    .iter()
                    .any(|entry| { entry.code == code && entry.detail.contains(detail) }),
                "{file}: {report}"
            );
        }
        let document = eikogram_pdf::parse(&pdf).unwrap();
        assert_eq!(document.pages().len(), 1);
        // The reader repairs short xref tables. Check the declared count too.
        let header = format!("xref\n0 {}\n", document.objects.len() + 1);
        assert!(
            pdf.windows(header.len())
                .any(|part| part == header.as_bytes()),
            "{file}"
        );
        assert_eq!(convert(&source, from, Format::Pdf).unwrap(), (pdf, report));
    }
}

#[test]
fn postscript_pdf_accepts_an_implicit_page_and_legacy_title_bytes() {
    let (blank, loss) = convert(b"%!PS\n%%EOF\n", Format::Ps, Format::Pdf).unwrap();
    assert_eq!(eikogram_pdf::parse(&blank).unwrap().pages().len(), 1);
    assert!(loss
        .entries()
        .iter()
        .any(|entry| entry.code == "page-bbox-defaulted"));

    let source = b"%!PS-Adobe-3.0 EPSF-3.0\n%%Title: caf\xe9\n%%BoundingBox: 0 0 100 100\n\
        0.8 0 0 setrgbcolor\n\
        newpath 10 20 moveto 40 20 lineto 40 50 lineto 10 50 lineto closepath fill\n";
    assert_eq!(
        convert(source, Format::Ps, Format::Pdf).unwrap(),
        convert(SIMPLE_PS.as_bytes(), Format::Ps, Format::Pdf).unwrap()
    );
}

#[test]
fn carriage_return_terminated_eps_comments_preserve_the_drawing() {
    for title in [b"caf\xe9".as_slice(), b"cafe"] {
        let mut eps = b"%!PS-Adobe-3.0 EPSF-3.0\n%%Title: ".to_vec();
        eps.extend_from_slice(title);
        eps.extend_from_slice(b"\n%%BoundingBox: 0 0 100 100\n10 20 moveto 40 50 lineto stroke\n");
        let render = |input: &[u8]| {
            let (pdf, report) = convert(input, Format::Ps, Format::Pdf).unwrap();
            let document = eikogram_pdf::parse(&pdf).unwrap();
            (document.pages()[0].content_bytes().unwrap(), report)
        };
        let (drawing, loss) = render(&eps);
        assert!(drawing.split(u8::is_ascii_whitespace).any(|op| op == b"S"));
        for byte in &mut eps {
            if *byte == b'\n' {
                *byte = b'\r';
            }
        }
        assert_eq!(render(&eps), (drawing, loss));
    }
}

#[test]
fn postscript_pdf_rejects_invalid_program_bytes_and_parse_errors() {
    for source in [
        b"\xff".as_slice(),
        b"%!PS\n(\xFF) show",
        b"%!PS\n(%\xff) show",
    ] {
        assert!(matches!(
            convert(source, Format::Ps, Format::Pdf),
            Err(Error::Decode { .. })
        ));
    }
    assert!(matches!(
        convert(b")", Format::Ps, Format::Pdf),
        Err(Error::Decode {
            format: Format::Ps,
            ..
        })
    ));
    loud_loss(
        convert(b"", Format::Ps, Format::Pdf).unwrap_err(),
        "no-pages",
    );
}

#[test]
fn lossy_postscript_keeps_the_projectable_content() {
    let program = SIMPLE_PS.replace("showpage", "0 0 100 100 shfill\nshowpage");
    for target in [Format::Svg, Format::Png] {
        let (blank, report) = convert(LOSSY_PS.as_bytes(), Format::Ps, target).unwrap();
        assert!(!blank.is_empty());
        assert!(report
            .entries()
            .iter()
            .any(|entry| entry.code == "operator-unsupported"));
        let (output, report) = convert(program.as_bytes(), Format::Ps, target).unwrap();
        assert_eq!(output, convert_ok(SIMPLE_PS.as_bytes(), Format::Ps, target));
        assert!(report
            .entries()
            .iter()
            .any(|entry| entry.code == "operator-unsupported" && entry.detail.contains("shfill")));
    }
    assert!(matches!(
        convert(b")", Format::Ps, Format::Svg),
        Err(Error::Decode { .. })
    ));
}

#[test]
fn binary_eps_decodes_only_the_declared_program() {
    let mut eps = vec![0; 30];
    eps[..4].copy_from_slice(b"\xC5\xD0\xD3\xC6");
    eps[4..8].copy_from_slice(&30u32.to_le_bytes());
    eps[8..12].copy_from_slice(&(SIMPLE_PS.len() as u32).to_le_bytes());
    eps.extend_from_slice(SIMPLE_PS.as_bytes());
    eps.extend_from_slice(b"\xff\xfe");
    assert_eq!(
        convert(&eps, Format::Ps, Format::Pdf).unwrap(),
        convert(SIMPLE_PS.as_bytes(), Format::Ps, Format::Pdf).unwrap()
    );
    for truncated in [&eps[..8], &eps[..eps.len() - 3]] {
        assert!(matches!(
            convert(truncated, Format::Ps, Format::Pdf),
            Err(Error::Decode { .. })
        ));
    }
}

#[test]
fn qr_and_postscript_pairs_are_wired_through_the_drawing_model() {
    let (_matrix, qr_bytes) = qr_fixture();
    // QR -> PS lowers the symbols' rectangles as paths; the pair is wired
    // and faithful-or-loud rather than unsupported.
    let error = convert(&qr_bytes, Format::Qr, Format::Ps).expect_err("QR -> PS is loud");
    loud_loss(error, "shape-approximated");

    // PS -> QR reaches the matrix projection through the drawing model and
    // refuses a non-symbol drawing loudly.
    let ps = convert_ok(&cgm_fill_fixture(), Format::Cgm, Format::Ps);
    let error = convert(&ps, Format::Ps, Format::Qr).expect_err("a plain PS is not a QR matrix");
    loud_loss(error, "empty-matrix");
}

// ---------------------------------------------------------------------------
// The WMF lane (Format::Wmf): source-only WMF playback through eikogram-emf.
// ---------------------------------------------------------------------------

#[test]
fn wmf_fixture_converts_to_svg_and_rasterizes_to_png() {
    let wmf = wmf_rect_fixture();
    let svg =
        String::from_utf8(convert_ok(&wmf, Format::Wmf, Format::Svg)).expect("SVG output is UTF-8");
    assert!(svg.starts_with("<?xml"), "{svg}");
    assert!(svg.contains("<svg"), "{svg}");

    let (png, report) =
        convert(&wmf, Format::Wmf, Format::Png).expect("WMF -> PNG conversion succeeds");
    assert!(report.is_faithful(), "WMF -> PNG report: {report}");
    assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);
    let surface = surface_of_png(&png);
    assert_eq!((surface.width, surface.height), (60, 40));
    // The red fill covers the whole 60x40 canvas (WMF y axis points down).
    assert_eq!(rgba_pixel(&surface, 0, 0), [255, 0, 0, 255]);
    assert_eq!(rgba_pixel(&surface, 30, 20), [255, 0, 0, 255]);
    assert_eq!(rgba_pixel(&surface, 59, 39), [255, 0, 0, 255]);

    let dib = convert_ok(&wmf, Format::Wmf, Format::Dib);
    assert_eq!(&dib[..4], &[40, 0, 0, 0]);
}

#[test]
fn wmf_fixture_converts_to_every_drawing_target() {
    let wmf = wmf_rect_fixture();
    for target in [Format::Svg, Format::Emf, Format::Cgm, Format::Pdf] {
        let (output, report) = convert(&wmf, Format::Wmf, target)
            .unwrap_or_else(|error| panic!("WMF -> {target}: {error}"));
        assert!(!output.is_empty(), "WMF -> {target} produced no bytes");
        assert!(report.is_faithful(), "WMF -> {target} report: {report}");
    }
    // PostScript lowers a rectangle shape as its path and refuses the
    // approximation loudly.
    let error =
        convert(&wmf, Format::Wmf, Format::Ps).expect_err("WMF -> PS is loud about the rectangle");
    loud_loss(error, "shape-approximated");
}

#[test]
fn wmf_playback_losses_compose_into_the_report() {
    // Version 0x0200 is not a supported WMF version: playback records the
    // stable loss code and still produces the drawing.
    let wmf = wmf_rect_fixture_with_version(0x0200);
    let (svg, report) = convert(&wmf, Format::Wmf, Format::Svg).expect("WMF still converts");
    assert!(!svg.is_empty());
    assert!(!report.is_faithful(), "lossy WMF playback must be loud");
    assert!(
        report
            .entries()
            .iter()
            .any(|entry| entry.code == "wmf-version-unsupported"),
        "{report}"
    );
}

#[test]
fn wmf_playback_failures_map_to_projection_and_decode_errors() {
    // A standard WMF with no drawn content has no canvas: playback fails
    // with the whole-projection loss code and the failure detail.
    let empty = empty_wmf_fixture();
    let error = convert(&empty, Format::Wmf, Format::Svg)
        .expect_err("an empty standard WMF cannot establish a canvas");
    let loss = loud_loss(error, "wmf-playback");
    assert!(
        loss.entries()[0].detail.contains("placeable bounds"),
        "{loss}"
    );

    // A framed prefix without EOF decodes as a WMF document but playback
    // refuses the incomplete record stream as a decode failure.
    let missing_eof = wmf_missing_eof_fixture();
    let error = convert(&missing_eof, Format::Wmf, Format::Svg)
        .expect_err("a WMF without EOF cannot be played");
    assert!(
        matches!(
            error,
            Error::Decode {
                format: Format::Wmf,
                ..
            }
        ),
        "{error:?}"
    );

    let error = convert(b"not a wmf", Format::Wmf, Format::Svg).expect_err("not a WMF");
    assert!(
        matches!(
            error,
            Error::Decode {
                format: Format::Wmf,
                ..
            }
        ),
        "{error:?}"
    );
}

#[test]
fn wmf_is_a_source_only_vector_format() {
    let wmf = wmf_rect_fixture();
    assert!(Format::Wmf.is_vector());
    assert!(Format::Wmf.has_drawing_projection());
    assert!(!Format::Wmf.has_writer());
    assert!(!Format::Wmf.has_conform_lens());
    for from in [
        Format::Svg,
        Format::Emf,
        Format::Cgm,
        Format::Pdf,
        Format::Ps,
        Format::Png,
        Format::Dib,
        Format::Qr,
    ] {
        assert!(!supports(from, Format::Wmf), "{from} -> wmf");
        let error = convert(&[], from, Format::Wmf).expect_err("the hub has no WMF writer");
        assert_eq!(
            error,
            Error::Unsupported {
                from,
                to: Format::Wmf
            }
        );
    }
    for to in [
        Format::Svg,
        Format::Emf,
        Format::Cgm,
        Format::Pdf,
        Format::Ps,
        Format::Png,
        Format::Dib,
        Format::Qr,
    ] {
        assert!(supports(Format::Wmf, to), "wmf -> {to}");
    }
    let error = convert(&wmf, Format::Wmf, Format::Wmf).expect_err("same-format WMF pair");
    assert_eq!(
        error,
        Error::Unsupported {
            from: Format::Wmf,
            to: Format::Wmf
        }
    );

    // WMF -> QR reaches the matrix projection through the drawing model and
    // refuses a non-symbol drawing loudly.
    let error = convert(&wmf, Format::Wmf, Format::Qr).expect_err("a plain WMF is not QR");
    loud_loss(error, "empty-matrix");
}

// ---------------------------------------------------------------------------
// The raster lane (PNG <-> DIB) through the eikopixel pixel surface.
// ---------------------------------------------------------------------------

#[test]
fn png_and_dib_round_trip_through_the_pixel_surface() {
    let rgba = [
        255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
    ];
    let png = tiny_png();
    let (dib, report) = convert(&png, Format::Png, Format::Dib).expect("PNG -> DIB succeeds");
    assert!(!dib.is_empty(), "PNG -> DIB produced no bytes");
    assert!(report.is_faithful(), "PNG -> DIB report: {report}");
    // BITMAPINFOHEADER: the leading biSize word is 40.
    assert_eq!(&dib[..4], &[40, 0, 0, 0]);

    let (png_again, report) = convert(&dib, Format::Dib, Format::Png).expect("DIB -> PNG succeeds");
    assert!(report.is_faithful(), "DIB -> PNG report: {report}");
    assert_eq!(
        &png_again[..8],
        &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]
    );
    let decoded = eikopixel_png::Png::decode(&png_again).expect("output PNG decodes");
    let surface = decoded.to_surface().expect("output PNG yields a surface");
    assert_eq!(surface.width, 2);
    assert_eq!(surface.height, 2);
    assert_eq!(
        surface.rgba8_pixels().expect("RGBA-8 surface"),
        rgba.as_slice()
    );
}

// ---------------------------------------------------------------------------
// The rasterization lane (vector -> PNG/DIB) through eikogram::raster.
// ---------------------------------------------------------------------------

fn surface_of_png(bytes: &[u8]) -> eikopixel_01::Surface {
    let png = eikopixel_png::Png::decode(bytes).expect("PNG decodes");
    png.to_surface().expect("PNG yields a surface")
}

fn rgba_pixel(surface: &eikopixel_01::Surface, x: u32, y: u32) -> [u8; 4] {
    let pixels = surface.rgba8_pixels().expect("RGBA-8 surface");
    let index = y as usize * surface.stride + x as usize * 4;
    [
        pixels[index],
        pixels[index + 1],
        pixels[index + 2],
        pixels[index + 3],
    ]
}

#[test]
fn svg_rasterizes_to_png_with_the_expected_pixels() {
    let (png, report) = convert(SIMPLE_SVG.as_bytes(), Format::Svg, Format::Png)
        .expect("SVG -> PNG conversion succeeds");
    assert!(report.is_faithful(), "SVG -> PNG report: {report}");
    assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);
    let surface = surface_of_png(&png);
    assert_eq!((surface.width, surface.height), (10, 10));
    // The red rect occupies x 1..5, y 1..5; outside is transparent.
    assert_eq!(rgba_pixel(&surface, 1, 1), [255, 0, 0, 255]);
    assert_eq!(rgba_pixel(&surface, 4, 4), [255, 0, 0, 255]);
    assert_eq!(rgba_pixel(&surface, 0, 0), [0, 0, 0, 0]);
    assert_eq!(rgba_pixel(&surface, 5, 5), [0, 0, 0, 0]);
}

#[test]
fn svg_rasterizes_to_dib() {
    let (dib, report) = convert(SIMPLE_SVG.as_bytes(), Format::Svg, Format::Dib)
        .expect("SVG -> DIB conversion succeeds");
    assert!(report.is_faithful(), "SVG -> DIB report: {report}");
    assert_eq!(&dib[..4], &[40, 0, 0, 0]);
    let image = eikopixel_dib::DibImage::parse(&dib).expect("output DIB parses");
    let surface = image.to_surface().expect("DIB yields a surface");
    assert_eq!((surface.width, surface.height), (10, 10));
    assert_eq!(rgba_pixel(&surface, 1, 1), [255, 0, 0, 255]);
}

#[test]
fn every_vector_source_rasterizes_to_png() {
    let cgm = cgm_fill_fixture();
    let emf = convert_ok(&cgm, Format::Cgm, Format::Emf);
    let pdf = convert_ok(&cgm, Format::Cgm, Format::Pdf);
    let svg = convert_ok(&cgm, Format::Cgm, Format::Svg);
    let ps = convert_ok(&cgm, Format::Cgm, Format::Ps);
    for (from, bytes) in [
        (Format::Cgm, cgm),
        (Format::Emf, emf),
        (Format::Pdf, pdf),
        (Format::Svg, svg),
        (Format::Ps, ps),
    ] {
        let (png, report) = convert(&bytes, from, Format::Png)
            .unwrap_or_else(|error| panic!("{from} -> PNG: {error}"));
        assert!(report.is_faithful(), "{from} -> PNG report: {report}");
        assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);
        let surface = surface_of_png(&png);
        assert!(
            surface.width > 0 && surface.height > 0,
            "{from} -> PNG surface"
        );
        let pixels = surface.rgba8_pixels().expect("RGBA-8 surface");
        let chunks = pixels.as_chunks::<4>().0;
        let opaque = chunks.iter().filter(|px| px[3] > 0).count();
        assert!(opaque > 0, "{from} -> PNG must have opaque pixels");
        if from != Format::Emf {
            // The EMF projection of the fixture carries a black fill/stroke;
            // the other vector sources preserve the green fill.
            let green = chunks
                .iter()
                .filter(|px| px[1] > 0 && px[0] == 0 && px[3] > 0)
                .count();
            assert!(green > 0, "{from} -> PNG must contain the green polygon");
        }
    }
}

// ---------------------------------------------------------------------------
// The tracing lane (PNG/DIB -> vector) through eikogram::tracing.
// ---------------------------------------------------------------------------

/// An 8x6 RGBA raster: a red rectangle at x 1..5, y 1..4 on a transparent
/// background (one foreground colour, opaque pixels only).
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

/// The rectangle raster encoded as PNG through eikopixel-png.
fn rect_png() -> Vec<u8> {
    let (width, height, rgba) = raster_rect_rgba();
    eikopixel_png::encode_rgba8(width, height, &rgba).expect("rectangle PNG encodes")
}

/// The rectangle raster encoded as DIB through eikopixel-dib.
fn rect_dib() -> Vec<u8> {
    let (width, height, rgba) = raster_rect_rgba();
    eikopixel_dib::encode_rgba_as_bgra_rgb32(width as i32, height as i32, &rgba)
}

/// The red-rectangle raster as an `eikopixel` 0.2 surface, the input the
/// codec fixture encoders share.
fn rect_surface() -> eikopixel::Surface {
    let (width, height, rgba) = raster_rect_rgba();
    eikopixel::Surface::from_rgba8(width, height, rgba).expect("rectangle surface")
}

/// The red-rectangle raster encoded through one of the eight codec crates
/// with its default encode options.
fn rect_codec(format: Format) -> Vec<u8> {
    let surface = rect_surface();
    let bytes: Result<(Vec<u8>, eikopixel::LossReport), String> = match format {
        Format::Jpeg => eikopixel_jpeg::encode(&surface, &eikopixel_jpeg::EncodeOptions::default())
            .map_err(|error| error.to_string()),
        Format::Webp => eikopixel_webp::encode(&surface, &eikopixel_webp::EncodeOptions::default())
            .map_err(|error| error.to_string()),
        Format::Tiff => eikopixel_tiff::encode(&surface, &eikopixel_tiff::EncodeOptions::default())
            .map_err(|error| error.to_string()),
        Format::Gif => eikopixel_gif::encode(&surface, &eikopixel_gif::EncodeOptions::default())
            .map_err(|error| error.to_string()),
        Format::Bmp => eikopixel_bmp::encode(&surface, &eikopixel_bmp::EncodeOptions::default())
            .map_err(|error| error.to_string()),
        Format::Avif => eikopixel_avif::encode(&surface, &eikopixel_avif::EncodeOptions::default())
            .map_err(|error| error.to_string()),
        Format::Jxl => eikopixel_jxl::encode(&surface, &eikopixel_jxl::EncodeOptions::default())
            .map_err(|error| error.to_string()),
        Format::Heic => eikopixel_heic::encode(&surface, &eikopixel_heic::EncodeOptions::default())
            .map_err(|error| error.to_string()),
        other => panic!("{other} is not a raster codec format"),
    };
    let (bytes, _report) =
        bytes.unwrap_or_else(|error| panic!("{format} fixture encodes: {error}"));
    bytes
}

/// Decodes one of the eight codec streams into its `eikopixel` 0.2 surface.
fn decode_codec_surface(bytes: &[u8], format: Format) -> eikopixel::Surface {
    let decoded: Result<(eikopixel::Surface, eikopixel::LossReport), String> = match format {
        Format::Jpeg => eikopixel_jpeg::decode(bytes).map_err(|error| error.to_string()),
        Format::Webp => eikopixel_webp::decode(bytes).map_err(|error| error.to_string()),
        Format::Tiff => eikopixel_tiff::decode(bytes).map_err(|error| error.to_string()),
        Format::Gif => eikopixel_gif::decode(bytes).map_err(|error| error.to_string()),
        Format::Bmp => eikopixel_bmp::decode(bytes).map_err(|error| error.to_string()),
        Format::Avif => eikopixel_avif::decode(bytes).map_err(|error| error.to_string()),
        Format::Jxl => eikopixel_jxl::decode(bytes).map_err(|error| error.to_string()),
        Format::Heic => eikopixel_heic::decode(bytes).map_err(|error| error.to_string()),
        other => panic!("{other} is not a raster codec format"),
    };
    decoded
        .unwrap_or_else(|error| panic!("{format} stream decodes: {error}"))
        .0
}

/// The RGBA-8 pixel at `(x, y)` of a codec-decoded surface (RGB-8 surfaces
/// get an opaque alpha channel).
fn codec_pixel(surface: &eikopixel::Surface, x: u32, y: u32) -> [u8; 4] {
    match surface.color_type {
        eikopixel::ColorType::Rgba8 => surface.rgba8_at(x, y).expect("RGBA-8 pixel"),
        eikopixel::ColorType::Rgb8 => {
            let pixels = surface.rgb8_pixels().expect("RGB-8 pixels");
            let index = y as usize * surface.stride + x as usize * 3;
            [pixels[index], pixels[index + 1], pixels[index + 2], 255]
        }
        other => panic!("unexpected codec surface layout {other:?}"),
    }
}

/// Whether a codec crate's default encode is lossless (WebP, TIFF, GIF, BMP
/// and JPEG XL's default distance-0 Modular coder).
fn default_codec_is_lossless(format: Format) -> bool {
    matches!(
        format,
        Format::Webp | Format::Tiff | Format::Gif | Format::Bmp | Format::Jxl
    )
}

#[test]
fn codec_rasters_decode_and_encode_through_the_pixel_surface() {
    let png = rect_png();
    for format in [
        Format::Jpeg,
        Format::Webp,
        Format::Tiff,
        Format::Gif,
        Format::Bmp,
        Format::Avif,
        Format::Jxl,
        Format::Heic,
    ] {
        // PNG -> codec: JPEG, AVIF and HEIC are loud (lossy compression;
        // JPEG also drops alpha and subsamples chroma, HEIC subsamples
        // chroma); the lossless codecs are faithful.
        let (bytes, report) = convert(&png, Format::Png, format)
            .unwrap_or_else(|error| panic!("PNG -> {format}: {error}"));
        assert!(!bytes.is_empty(), "PNG -> {format} produced no bytes");
        if default_codec_is_lossless(format) {
            assert!(report.is_faithful(), "PNG -> {format} report: {report}");
        } else {
            assert!(
                report
                    .entries()
                    .iter()
                    .any(|entry| entry.code == "lossy_compression"),
                "PNG -> {format} must record lossy_compression, got {report}"
            );
        }
        if format == Format::Jpeg {
            for code in ["alpha_dropped", "chroma_subsampling", "lossy_compression"] {
                assert!(
                    report.entries().iter().any(|entry| entry.code == code),
                    "PNG -> JPEG must record {code}, got {report}"
                );
            }
        }
        if format == Format::Heic {
            assert!(
                report
                    .entries()
                    .iter()
                    .any(|entry| entry.code == "chroma_subsampling"),
                "PNG -> HEIC must record chroma_subsampling, got {report}"
            );
        }
        let surface = decode_codec_surface(&bytes, format);
        assert_eq!((surface.width, surface.height), (8, 6), "{format} extent");
        if default_codec_is_lossless(format) {
            assert_eq!(
                codec_pixel(&surface, 1, 1),
                [255, 0, 0, 255],
                "{format} interior pixel"
            );
            assert_eq!(
                codec_pixel(&surface, 0, 0),
                [0, 0, 0, 0],
                "{format} background pixel"
            );
        } else {
            // Lossy at the defaults on this small rectangle: the interior
            // pixel keeps red dominance.
            let red = codec_pixel(&surface, 2, 2);
            assert!(
                red[0] > 100 && red[0] > red[1] + 40 && red[0] > red[2] + 40,
                "{format} interior pixel is red-ish, got {red:?}"
            );
        }

        // codec -> PNG: the decode loss report composes into the conversion
        // report (the lossy codecs are loud, the lossless codecs faithful).
        let (png_again, report) = convert(&bytes, format, Format::Png)
            .unwrap_or_else(|error| panic!("{format} -> PNG: {error}"));
        assert!(
            png_again.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]),
            "{format} -> PNG output signature"
        );
        if default_codec_is_lossless(format) {
            assert!(report.is_faithful(), "{format} -> PNG report: {report}");
        } else {
            assert!(
                report
                    .entries()
                    .iter()
                    .any(|entry| entry.code == "lossy_compression"),
                "{format} -> PNG must compose decode loss lossy_compression, got {report}"
            );
        }
        if format == Format::Jpeg {
            for code in ["chroma_subsampling", "lossy_compression"] {
                assert!(
                    report.entries().iter().any(|entry| entry.code == code),
                    "{format} -> PNG must compose decode loss {code}, got {report}"
                );
            }
        }
        let png_surface = surface_of_png(&png_again);
        assert_eq!((png_surface.width, png_surface.height), (8, 6));
        if default_codec_is_lossless(format) {
            assert_eq!(rgba_pixel(&png_surface, 1, 1), [255, 0, 0, 255]);
            assert_eq!(rgba_pixel(&png_surface, 0, 0), [0, 0, 0, 0]);
        }
    }
}

#[test]
fn vector_sources_rasterize_to_every_codec_target() {
    for target in [
        Format::Jpeg,
        Format::Webp,
        Format::Tiff,
        Format::Gif,
        Format::Bmp,
        Format::Avif,
        Format::Jxl,
        Format::Heic,
    ] {
        let (bytes, report) = convert(SIMPLE_SVG.as_bytes(), Format::Svg, target)
            .unwrap_or_else(|error| panic!("SVG -> {target}: {error}"));
        assert!(!bytes.is_empty(), "SVG -> {target} produced no bytes");
        if default_codec_is_lossless(target) {
            assert!(report.is_faithful(), "SVG -> {target} report: {report}");
        } else {
            assert!(
                report
                    .entries()
                    .iter()
                    .any(|entry| entry.code == "lossy_compression"),
                "SVG -> {target} must be loud, got {report}"
            );
        }
        let surface = decode_codec_surface(&bytes, target);
        assert_eq!((surface.width, surface.height), (10, 10), "{target} extent");
        if default_codec_is_lossless(target) {
            assert_eq!(
                codec_pixel(&surface, 1, 1),
                [255, 0, 0, 255],
                "SVG -> {target} interior pixel"
            );
            assert_eq!(
                codec_pixel(&surface, 0, 0),
                [0, 0, 0, 0],
                "SVG -> {target} background pixel"
            );
        } else {
            let red = codec_pixel(&surface, 2, 2);
            assert!(
                red[0] > 100 && red[0] > red[1] + 40 && red[0] > red[2] + 40,
                "SVG -> {target} interior pixel is red-ish, got {red:?}"
            );
        }
    }
}

#[test]
fn new_raster_sources_trace_to_vector_targets() {
    for format in [
        Format::Jpeg,
        Format::Webp,
        Format::Tiff,
        Format::Gif,
        Format::Bmp,
        Format::Avif,
        Format::Jxl,
        Format::Heic,
    ] {
        let source = rect_codec(format);
        for target in [
            Format::Svg,
            Format::Emf,
            Format::Cgm,
            Format::Pdf,
            Format::Ps,
        ] {
            let (output, report) = convert(&source, format, target)
                .unwrap_or_else(|error| panic!("{format} -> {target}: {error}"));
            assert!(!output.is_empty(), "{format} -> {target} produced no bytes");
            if default_codec_is_lossless(format) {
                assert!(
                    report.is_faithful(),
                    "{format} -> {target} report: {report}"
                );
            } else {
                assert!(
                    report
                        .entries()
                        .iter()
                        .any(|entry| entry.code == "lossy_compression"),
                    "{format} -> {target} must compose decode loss lossy_compression, got {report}"
                );
            }
            if format == Format::Jpeg {
                for code in ["chroma_subsampling", "lossy_compression"] {
                    assert!(
                        report.entries().iter().any(|entry| entry.code == code),
                        "{format} -> {target} must compose decode loss {code}, got {report}"
                    );
                }
            }
        }
        let (svg, report) = convert(&source, format, Format::Svg)
            .unwrap_or_else(|error| panic!("{format} -> SVG: {error}"));
        let svg = String::from_utf8(svg).expect("SVG output is UTF-8");
        assert!(svg.contains("<svg"), "{format} -> SVG: {svg}");
        assert!(
            svg.contains("width=\"8.0000\"") && svg.contains("height=\"6.0000\""),
            "{format} -> SVG extent: {svg}"
        );
        if default_codec_is_lossless(format) {
            assert!(report.is_faithful(), "{format} -> SVG report: {report}");
            assert!(svg.contains("#FF0000"), "{format} -> SVG: {svg}");
        } else {
            assert!(!report.is_faithful(), "{format} -> SVG report: {report}");
        }
    }
}

#[test]
fn png_traces_to_every_vector_target() {
    let png = rect_png();
    for target in [
        Format::Svg,
        Format::Emf,
        Format::Cgm,
        Format::Pdf,
        Format::Ps,
    ] {
        let (output, report) = convert(&png, Format::Png, target)
            .unwrap_or_else(|error| panic!("PNG -> {target}: {error}"));
        assert!(!output.is_empty(), "PNG -> {target} produced no bytes");
        assert!(report.is_faithful(), "PNG -> {target} report: {report}");
        match target {
            Format::Svg => {
                let svg = std::str::from_utf8(&output).expect("SVG output is UTF-8");
                assert!(svg.starts_with("<?xml"), "{svg}");
                assert!(svg.contains("<svg"), "{svg}");
                assert_eq!(svg.matches("fill=\"#FF0000\"").count(), 1, "{svg}");
            }
            Format::Emf => {
                assert_eq!(&output[..4], &[1, 0, 0, 0]);
                assert_eq!(&output[40..44], b" EMF");
            }
            Format::Cgm => {
                assert!(eikogram_cgm::Document::parse(&output).is_ok());
            }
            Format::Pdf => {
                assert!(output.starts_with(b"%PDF-"));
                assert!(output.ends_with(b"%%EOF\n"));
                assert_eq!(eikogram_pdf::parse(&output).unwrap().pages().len(), 1);
            }
            Format::Ps => {
                assert!(output.starts_with(b"%!PS-Adobe-3.0"));
                assert!(output.ends_with(b"showpage\n") || output.ends_with(b"showpage"));
            }
            _ => unreachable!(),
        }
    }
}

#[test]
fn dib_traces_to_vector_targets() {
    let dib = rect_dib();
    assert_eq!(&dib[..4], &[40, 0, 0, 0]);
    let svg =
        String::from_utf8(convert_ok(&dib, Format::Dib, Format::Svg)).expect("SVG output is UTF-8");
    assert!(svg.starts_with("<?xml"), "{svg}");
    assert!(svg.contains("<svg"), "{svg}");
    assert!(svg.contains("#FF0000"), "{svg}");

    let emf = convert_ok(&dib, Format::Dib, Format::Emf);
    assert_eq!(&emf[..4], &[1, 0, 0, 0]);
    assert_eq!(&emf[40..44], b" EMF");

    let pdf = convert_ok(&dib, Format::Dib, Format::Pdf);
    assert!(pdf.starts_with(b"%PDF-"));
    assert!(pdf.ends_with(b"%%EOF\n"));
}

#[test]
fn tracing_preserves_the_geometry_through_svg() {
    // The traced drawing covers the 8x6 canvas and the rectangle path spans
    // pixel unit squares [1, 5] x [1, 4].
    let png = rect_png();
    let (svg, report) = convert(&png, Format::Png, Format::Svg).expect("PNG -> SVG succeeds");
    assert!(report.is_faithful(), "PNG -> SVG report: {report}");
    let svg = String::from_utf8(svg).expect("SVG output is UTF-8");
    assert!(svg.contains("width=\"8.0000\""), "{svg}");
    assert!(svg.contains("height=\"6.0000\""), "{svg}");
    assert!(svg.contains("viewBox=\"0 0 8.0000 6.0000\""), "{svg}");
    assert!(svg.contains("M 1.0000,1.0000"), "{svg}");
    assert!(svg.contains("L 5.0000,4.0000"), "{svg}");
}

#[test]
fn tracing_composes_partial_alpha_and_colour_band_losses() {
    // A semitransparent pixel makes the tracer loud: the partial alpha is
    // recorded in the hub's loss report alongside the converted bytes.
    let (width, height) = (4u32, 4u32);
    let mut rgba = [255u8, 0, 0, 255].repeat((width * height) as usize);
    rgba[4 * 5 + 3] = 128;
    let png = eikopixel_png::encode_rgba8(width, height, &rgba).expect("partial-alpha PNG encodes");
    let (output, report) =
        convert(&png, Format::Png, Format::Svg).expect("partial-alpha PNG -> SVG succeeds");
    assert!(!output.is_empty());
    assert!(!report.is_faithful());
    assert!(
        report
            .entries()
            .iter()
            .any(|entry| entry.code == "partial-alpha"),
        "expected a partial-alpha loss, got {report}"
    );

    // More distinct colours than the colour-band threshold: the flat-region
    // trace records `color-bands` (and still converts).
    let (width, height) = (20u32, 20u32);
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for index in 0..(width * height) {
        rgba.extend_from_slice(&[(index / 256) as u8, (index % 256) as u8, 0, 255]);
    }
    let png = eikopixel_png::encode_rgba8(width, height, &rgba).expect("gradient PNG encodes");
    let (output, report) =
        convert(&png, Format::Png, Format::Svg).expect("gradient PNG -> SVG succeeds");
    assert!(!output.is_empty());
    assert!(
        report
            .entries()
            .iter()
            .any(|entry| entry.code == "color-bands"),
        "expected a color-bands loss, got {report}"
    );
}

#[test]
fn untraceable_and_undecodable_surfaces_answer_projection_errors() {
    // A DIB header declaring a zero-width frame decodes to a 0x1 surface;
    // the tracer refuses a zero-extent surface (`empty-surface`), which the
    // hub reports as Error::Projection carrying the tracing error.
    let mut zero_width = rect_dib();
    zero_width[4..8].copy_from_slice(&0i32.to_le_bytes());
    let error = convert(&zero_width, Format::Dib, Format::Svg)
        .expect_err("a zero-width surface cannot be traced");
    loud_loss(error, "empty-surface");

    // A DIB declaring an embedded PNG payload the pixel surface cannot
    // decode is refused loudly by the raster lane's ToSurface projection.
    let mut embedded_png = rect_dib();
    embedded_png[16..20].copy_from_slice(&5u32.to_le_bytes()); // BI_PNG
    let error = convert(&embedded_png, Format::Dib, Format::Pdf)
        .expect_err("an embedded PNG payload cannot be traced");
    loud_loss(error, "surface-projection");
}

#[test]
fn raster_decode_failures_do_not_panic_on_tracing_pairs() {
    for from in RASTERS {
        let error = convert(b"", from, Format::Svg).expect_err("empty input does not decode");
        assert!(matches!(error, Error::Decode { format, .. } if format == from));
        let error = convert(b"\x00\x01\x02", from, Format::Pdf).expect_err("garbage input");
        assert!(matches!(error, Error::Decode { format, .. } if format == from));
    }
}

const TEXT_SVG: &str = concat!(
    "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"40\" height=\"20\">",
    "<rect x=\"0\" y=\"0\" width=\"5\" height=\"5\" fill=\"#000000\"/>",
    "<text x=\"2\" y=\"12\" font-size=\"10\">Hi</text>",
    "</svg>"
);

#[test]
fn rasterizing_a_drawing_with_text_is_loud() {
    for target in RASTERS {
        let error = convert(TEXT_SVG.as_bytes(), Format::Svg, target)
            .expect_err("text cannot be rasterized faithfully");
        loud_loss(error, "text");
    }
}

// ---------------------------------------------------------------------------
// Unsupported pairs and decode failures.
// ---------------------------------------------------------------------------

#[test]
fn same_format_pairs_answer_a_clear_error() {
    for (from, to) in [
        // Same-format pairs are not conversions.
        (Format::Svg, Format::Svg),
        (Format::Ps, Format::Ps),
        (Format::Wmf, Format::Wmf),
        (Format::Png, Format::Png),
        (Format::Dib, Format::Dib),
        (Format::Jpeg, Format::Jpeg),
        (Format::Webp, Format::Webp),
        (Format::Tiff, Format::Tiff),
        (Format::Gif, Format::Gif),
        (Format::Bmp, Format::Bmp),
        (Format::Avif, Format::Avif),
        (Format::Jxl, Format::Jxl),
        (Format::Heic, Format::Heic),
        (Format::Qr, Format::Qr),
    ] {
        let error = convert(b"", from, to).expect_err("unsupported pair");
        assert_eq!(error, Error::Unsupported { from, to });
        let message = error.to_string();
        assert!(message.contains(from.name()), "{message}");
        assert!(message.contains(to.name()), "{message}");
        assert!(message.contains("same format"), "{message}");
    }
    // Raster -> vector tracing is wired: garbage bytes are a decode failure,
    // not an unsupported pair.
    for from in RASTERS {
        for to in [
            Format::Svg,
            Format::Emf,
            Format::Cgm,
            Format::Pdf,
            Format::Ps,
        ] {
            let error = convert(b"not a raster", from, to).expect_err("garbage raster input");
            assert!(
                matches!(error, Error::Decode { format, .. } if format == from),
                "{from} -> {to}: {error:?}"
            );
        }
    }
}

#[test]
fn format_names_are_stable() {
    assert_eq!(Format::Svg.name(), "svg");
    assert_eq!(Format::Emf.name(), "emf");
    assert_eq!(Format::Cgm.name(), "cgm");
    assert_eq!(Format::Pdf.name(), "pdf");
    assert_eq!(Format::Ps.name(), "ps");
    assert_eq!(Format::Wmf.name(), "wmf");
    assert_eq!(Format::Png.name(), "png");
    assert_eq!(Format::Dib.name(), "dib");
    assert_eq!(Format::Jpeg.name(), "jpeg");
    assert_eq!(Format::Webp.name(), "webp");
    assert_eq!(Format::Tiff.name(), "tiff");
    assert_eq!(Format::Gif.name(), "gif");
    assert_eq!(Format::Bmp.name(), "bmp");
    assert_eq!(Format::Avif.name(), "avif");
    assert_eq!(Format::Jxl.name(), "jxl");
    assert_eq!(Format::Heic.name(), "heic");
    assert_eq!(Format::Qr.name(), "qr");
    assert!(Format::Cgm.is_vector());
    assert!(Format::Ps.is_vector());
    assert!(Format::Wmf.is_vector());
    assert!(Format::Wmf.has_drawing_projection());
    assert!(!Format::Wmf.has_writer());
    assert!(Format::Ps.has_conform_lens());
    assert!(!Format::Wmf.has_conform_lens());
    assert!(Format::Png.is_raster());
    assert!(Format::Dib.is_raster());
    for format in [
        Format::Jpeg,
        Format::Webp,
        Format::Tiff,
        Format::Gif,
        Format::Bmp,
        Format::Avif,
        Format::Jxl,
        Format::Heic,
    ] {
        assert!(format.is_raster(), "{format} is raster");
        assert!(
            format.has_surface_projection(),
            "{format} has a surface projection"
        );
        assert!(format.has_writer(), "{format} has a writer");
        assert!(!format.is_vector(), "{format} is not vector");
        assert!(!format.is_matrix(), "{format} is not matrix");
        assert!(!format.has_conform_lens(), "{format} has no conform lens");
    }
    assert!(Format::Qr.is_matrix());
    assert!(!Format::Qr.is_vector());
    assert!(!Format::Qr.is_raster());
    assert!(Format::Cgm.has_drawing_projection());
    assert!(Format::Ps.has_drawing_projection());
    assert!(Format::Png.has_surface_projection());
    assert!(Format::Qr.has_matrix_projection());
    assert!(!Format::Svg.has_matrix_projection());
}

#[test]
fn invalid_source_bytes_answer_a_decode_error() {
    let error = convert(b"\xff\xfe", Format::Svg, Format::Emf).expect_err("not UTF-8");
    assert!(matches!(
        error,
        Error::Decode {
            format: Format::Svg,
            ..
        }
    ));
    let error = convert(b"not an emf", Format::Emf, Format::Svg).expect_err("not EMF");
    assert!(matches!(
        error,
        Error::Decode {
            format: Format::Emf,
            ..
        }
    ));
    let error = convert(b"\x01\x02\x03", Format::Cgm, Format::Svg).expect_err("not CGM");
    assert!(matches!(
        error,
        Error::Decode {
            format: Format::Cgm,
            ..
        }
    ));
    let error = convert(b"not a pdf", Format::Pdf, Format::Svg).expect_err("not PDF");
    assert!(matches!(
        error,
        Error::Decode {
            format: Format::Pdf,
            ..
        }
    ));
    let error = convert(b"\xff\xfe", Format::Ps, Format::Svg).expect_err("not UTF-8 PS");
    assert!(matches!(
        error,
        Error::Decode {
            format: Format::Ps,
            ..
        }
    ));
    let error = convert(b"not a wmf", Format::Wmf, Format::Svg).expect_err("not WMF");
    assert!(matches!(
        error,
        Error::Decode {
            format: Format::Wmf,
            ..
        }
    ));
    let error = convert(b"not a png", Format::Png, Format::Dib).expect_err("not PNG");
    assert!(matches!(
        error,
        Error::Decode {
            format: Format::Png,
            ..
        }
    ));
    let error = convert(b"not a dib", Format::Dib, Format::Png).expect_err("not DIB");
    assert!(matches!(
        error,
        Error::Decode {
            format: Format::Dib,
            ..
        }
    ));
    let error = convert(b"not a png", Format::Png, Format::Emf).expect_err("not a PNG");
    assert!(matches!(
        error,
        Error::Decode {
            format: Format::Png,
            ..
        }
    ));
    let error = convert(b"not a dib", Format::Dib, Format::Svg).expect_err("not a DIB");
    assert!(matches!(
        error,
        Error::Decode {
            format: Format::Dib,
            ..
        }
    ));
    let error = convert(b"not a qr png", Format::Qr, Format::Svg).expect_err("not a QR PNG");
    assert!(matches!(
        error,
        Error::Decode {
            format: Format::Qr,
            ..
        }
    ));
    for (from, to) in [
        (Format::Jpeg, Format::Png),
        (Format::Webp, Format::Png),
        (Format::Tiff, Format::Png),
        (Format::Gif, Format::Png),
        (Format::Bmp, Format::Png),
        (Format::Avif, Format::Png),
        (Format::Jxl, Format::Png),
        (Format::Heic, Format::Png),
    ] {
        let error =
            convert(b"not a raster codec stream", from, to).expect_err("garbage codec input");
        assert!(
            matches!(error, Error::Decode { format, .. } if format == from),
            "{from} -> {to}: {error:?}"
        );
        let error =
            convert(b"not a raster codec stream", from, Format::Svg).expect_err("garbage trace");
        assert!(
            matches!(error, Error::Decode { format, .. } if format == from),
            "{from} -> svg: {error:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// The QR lane (Format::Qr) through the eikomatrix matrix-symbol super-model.
// ---------------------------------------------------------------------------

fn qr_fixture() -> (QrMatrix, Vec<u8>) {
    let matrix = encode("HELLO WORLD").expect("QR fixture encodes");
    let bytes = eikomatrix_qr::to_png(&matrix, &PngOptions::default());
    (matrix, bytes)
}

fn qr_from_png(bytes: &[u8]) -> QrMatrix {
    let surface = eikopixel_png::Png::decode(bytes)
        .expect("QR PNG decodes")
        .to_surface()
        .expect("QR PNG yields a surface");
    from_surface(&surface).expect("QR PNG carries a matrix symbol")
}

#[test]
fn qr_bytes_round_trip_through_svg() {
    let (matrix, qr_bytes) = qr_fixture();
    let (svg, report) = convert(&qr_bytes, Format::Qr, Format::Svg).expect("QR -> SVG succeeds");
    assert!(report.is_faithful(), "QR -> SVG report: {report}");
    let svg = String::from_utf8(svg).expect("SVG output is UTF-8");
    assert!(svg.contains("<svg"), "{svg}");

    let (recovered, report) = convert(svg.as_bytes(), Format::Svg, Format::Qr).expect("SVG -> QR");
    assert!(report.is_faithful(), "SVG -> QR report: {report}");
    assert_eq!(
        recovered, qr_bytes,
        "SVG -> QR re-emits the canonical QR bytes"
    );
    assert_eq!(qr_from_png(&recovered), matrix);
}

#[test]
fn qr_bytes_round_trip_through_png_and_dib() {
    let (matrix, qr_bytes) = qr_fixture();

    let (png, report) = convert(&qr_bytes, Format::Qr, Format::Png).expect("QR -> PNG succeeds");
    assert!(report.is_faithful(), "QR -> PNG report: {report}");
    assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);
    assert_eq!(qr_from_png(&png), matrix);

    let (qr_again, report) = convert(&png, Format::Png, Format::Qr).expect("PNG -> QR succeeds");
    assert!(report.is_faithful(), "PNG -> QR report: {report}");
    assert_eq!(
        qr_again, qr_bytes,
        "PNG -> QR re-emits the canonical QR bytes"
    );

    let (dib, report) = convert(&qr_bytes, Format::Qr, Format::Dib).expect("QR -> DIB succeeds");
    assert!(report.is_faithful(), "QR -> DIB report: {report}");
    assert_eq!(&dib[..4], &[40, 0, 0, 0]);
    let (qr_from_dib, report) = convert(&dib, Format::Dib, Format::Qr).expect("DIB -> QR succeeds");
    assert!(report.is_faithful(), "DIB -> QR report: {report}");
    assert_eq!(qr_from_dib, qr_bytes);
}

#[test]
fn qr_bytes_round_trip_through_the_new_raster_codecs() {
    let (matrix, qr_bytes) = qr_fixture();

    // The lossless codecs round-trip the symbol: QR -> codec -> QR re-emits
    // the canonical QR bytes faithfully.
    for format in [
        Format::Webp,
        Format::Tiff,
        Format::Gif,
        Format::Bmp,
        Format::Jxl,
    ] {
        let (encoded, report) = convert(&qr_bytes, Format::Qr, format)
            .unwrap_or_else(|error| panic!("QR -> {format}: {error}"));
        assert!(report.is_faithful(), "QR -> {format} report: {report}");
        let (back, report) = convert(&encoded, format, Format::Qr)
            .unwrap_or_else(|error| panic!("{format} -> QR: {error}"));
        assert!(report.is_faithful(), "{format} -> QR report: {report}");
        assert_eq!(
            back, qr_bytes,
            "{format} -> QR re-emits the canonical QR bytes"
        );
    }

    // JPEG and AVIF are lossy: the encode is loud, and the lossy stream does
    // not recover the module grid — the QR projection refuses it loudly.
    for (format, loss_codes) in [
        (
            Format::Jpeg,
            &["alpha_dropped", "chroma_subsampling", "lossy_compression"][..],
        ),
        (Format::Avif, &["lossy_compression"][..]),
    ] {
        let (encoded, report) = convert(&qr_bytes, Format::Qr, format)
            .unwrap_or_else(|error| panic!("QR -> {format}: {error}"));
        for code in loss_codes {
            assert!(
                report.entries().iter().any(|entry| entry.code == *code),
                "QR -> {format} must record {code}, got {report}"
            );
        }
        let error = convert(&encoded, format, Format::Qr)
            .expect_err("a lossy stream does not recover the QR module grid");
        assert!(matches!(error, Error::Projection { .. }), "{error:?}");
    }

    // HEIC's default lossy encode is loud, and the lossy stream passes the
    // symbol sampling but does not preserve the module grid exactly: the
    // conversion succeeds loudly with a different matrix, not a faithful
    // round-trip.
    let (heic, report) =
        convert(&qr_bytes, Format::Qr, Format::Heic).expect("QR -> HEIC succeeds loudly");
    for code in ["chroma_subsampling", "lossy_compression"] {
        assert!(
            report.entries().iter().any(|entry| entry.code == code),
            "QR -> HEIC must record {code}, got {report}"
        );
    }
    let (back, report) =
        convert(&heic, Format::Heic, Format::Qr).expect("HEIC -> QR converts loudly");
    assert!(
        report
            .entries()
            .iter()
            .any(|entry| entry.code == "lossy_compression"),
        "HEIC -> QR must compose the decode loss, got {report}"
    );
    assert!(
        back.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]),
        "HEIC -> QR output is a PNG"
    );
    assert_ne!(
        back, qr_bytes,
        "the lossy HEIC stream must not preserve the canonical QR bytes"
    );
    assert_ne!(
        qr_from_png(&back),
        matrix,
        "the lossy HEIC stream recovers a different matrix"
    );
}

#[test]
fn new_raster_sources_refuse_the_qr_lane_loudly_for_non_symbols() {
    for format in [
        Format::Jpeg,
        Format::Webp,
        Format::Tiff,
        Format::Gif,
        Format::Bmp,
        Format::Avif,
        Format::Jxl,
        Format::Heic,
    ] {
        let source = rect_codec(format);
        let error = convert(&source, format, Format::Qr)
            .expect_err("a rectangle raster is not a QR matrix symbol");
        loud_loss(error, "module-size");
    }
}

#[test]
fn qr_projects_to_every_vector_target_and_back() {
    let (_matrix, qr_bytes) = qr_fixture();

    for target in [Format::Svg, Format::Emf, Format::Cgm, Format::Pdf] {
        let (output, report) = convert(&qr_bytes, Format::Qr, target)
            .unwrap_or_else(|error| panic!("QR -> {target}: {error}"));
        assert!(!output.is_empty(), "QR -> {target} produced no bytes");
        assert!(report.is_faithful(), "QR -> {target} report: {report}");

        match target {
            Format::Svg => {
                let svg = std::str::from_utf8(&output).expect("SVG output is UTF-8");
                assert!(svg.contains("<svg"), "{svg}");
            }
            Format::Emf => {
                assert_eq!(&output[..4], &[1, 0, 0, 0]);
                assert_eq!(&output[40..44], b" EMF");
            }
            Format::Cgm => {
                assert!(eikogram_cgm::Document::parse(&output).is_ok());
            }
            Format::Pdf => {
                assert!(output.starts_with(b"%PDF-"));
                assert!(output.ends_with(b"%%EOF\n"));
            }
            _ => unreachable!(),
        }

        if target == Format::Emf {
            // The EMF drawing projection lowers the symbol to path bodies
            // the matrix projection does not recover as module shapes.
            let error = match convert(&output, target, Format::Qr) {
                Ok((bytes, report)) => panic!(
                    "EMF -> QR must be loud, got {} bytes and report {report}",
                    bytes.len()
                ),
                Err(error) => error,
            };
            loud_loss(error, "empty-matrix");
        } else {
            let (back, report) = convert(&output, target, Format::Qr)
                .unwrap_or_else(|error| panic!("{target} -> QR: {error}"));
            assert!(report.is_faithful(), "{target} -> QR report: {report}");
            assert_eq!(back, qr_bytes, "{target} -> QR recovers the symbol");
        }
    }
}

#[test]
fn qr_lane_refuses_non_symbol_sources_loudly() {
    // A plain SVG that is not a matrix symbol is refused loudly.
    let error = convert(SIMPLE_SVG.as_bytes(), Format::Svg, Format::Qr)
        .expect_err("a non-symbol SVG is not a QR matrix");
    assert!(matches!(error, Error::Projection { .. }), "{error:?}");

    // A plain PNG that is not a matrix symbol is refused loudly.
    let png = tiny_png();
    let error =
        convert(&png, Format::Png, Format::Qr).expect_err("a non-symbol PNG is not a QR matrix");
    assert!(matches!(error, Error::Projection { .. }), "{error:?}");
}
