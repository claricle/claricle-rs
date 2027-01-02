//! The graphics helpers for PDF producers: SVG rasterization with embedded
//! raster normalisation, SVG -> PDF, WebP -> PNG and header-only image
//! metrics.

use std::sync::Arc;

use claricle::{
    convert, convert_webp_to_png, image_metrics, rasterize_svg, svg_to_pdf, Error, Format,
    ImageMetrics, SvgRasterOptions,
};

const SIMPLE_SVG: &str = concat!(
    "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\">",
    "<rect x=\"1\" y=\"1\" width=\"4\" height=\"4\" fill=\"#ff0000\"/>",
    "</svg>"
);

fn assert_png_header(bytes: &[u8]) {
    assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"), "PNG signature");
}

#[test]
fn rasterize_svg_returns_png_at_requested_scale() {
    let options = SvgRasterOptions::new().with_scale(2.0);
    let (png, loss) = rasterize_svg(SIMPLE_SVG.as_bytes(), &options).expect("rasterizes");
    assert_png_header(&png);
    assert!(loss.is_faithful());
    let metrics = image_metrics(&png).expect("PNG metrics");
    assert_eq!(metrics.format, Format::Png);
    assert_eq!((metrics.width, metrics.height), (20, 20));
}

fn embedded_gif_svg() -> Vec<u8> {
    let (png, _) = rasterize_svg(SIMPLE_SVG.as_bytes(), &SvgRasterOptions::default()).unwrap();
    let (gif, _) = convert(&png, Format::Png, Format::Gif).unwrap();
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\" viewBox=\"0 0 10 10\"><image href=\"data:image/gif;base64,{}\" x=\"0\" y=\"0\" width=\"10\" height=\"10\"/><a href=\"1\"><rect x=\"0\" y=\"0\" width=\"2\" height=\"2\" style=\"opacity: 0; fill: rgb(33,128,255);\"/></a></svg>",
        encode_base64(&gif)
    )
    .into_bytes()
}

fn encode_base64(input: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in input.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = chunk.get(1).copied().map(u32::from).unwrap_or(0);
        let b2 = chunk.get(2).copied().map(u32::from).unwrap_or(0);
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(ALPHABET[((triple >> 18) & 0x3f) as usize] as char);
        out.push(ALPHABET[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(ALPHABET[((triple >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(ALPHABET[(triple & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

#[test]
fn rasterize_svg_converts_embedded_gif_and_ignores_hotspot_overlay() {
    let svg = embedded_gif_svg();
    let options = SvgRasterOptions::new();
    let (png, _loss) =
        rasterize_svg(&svg, &options).expect("embedded GIF normalised to PNG and rasterized");
    assert_png_header(&png);
    let metrics = image_metrics(&png).expect("PNG metrics");
    assert_eq!((metrics.width, metrics.height), (10, 10));
}

#[test]
fn rasterize_svg_accepts_shared_font_set_and_rejects_bad_scale() {
    let fonts: Arc<[Vec<u8>]> = Arc::from(Vec::new());
    let options = SvgRasterOptions::new().with_fonts(fonts);
    let (png, _) = rasterize_svg(SIMPLE_SVG.as_bytes(), &options).expect("no text needs no font");
    assert_png_header(&png);

    let error = rasterize_svg(
        SIMPLE_SVG.as_bytes(),
        &SvgRasterOptions::new().with_scale(0.0),
    )
    .expect_err("zero scale refused");
    assert!(matches!(error, Error::InvalidOption { .. }));
}

#[test]
fn rasterize_svg_reports_malformed_svg_as_decode_error() {
    let error = rasterize_svg(b"<svg", &SvgRasterOptions::default()).expect_err("malformed");
    assert!(matches!(
        error,
        Error::Decode {
            format: Format::Svg,
            ..
        }
    ));
}

#[test]
fn svg_to_pdf_emits_vector_pdf_for_plain_and_embedded_gif_svg() {
    let empty_fonts: Arc<[Vec<u8>]> = Arc::from(Vec::new());
    let (pdf, _loss) =
        svg_to_pdf(SIMPLE_SVG.as_bytes(), Arc::clone(&empty_fonts)).expect("plain SVG -> PDF");
    assert!(pdf.starts_with(b"%PDF-"));

    let embedded_svg = embedded_gif_svg();
    let (embedded, _loss) = svg_to_pdf(&embedded_svg, empty_fonts)
        .expect("SVG with an embedded GIF normalised to PNG -> PDF");
    assert!(embedded.starts_with(b"%PDF-"));
    assert!(embedded.windows(6).any(|window| window == b"/Image"));
}

#[test]
fn svg_to_pdf_embeds_matching_font_and_keeps_text_extractable() {
    let font = [
        "/System/Library/Fonts/Supplemental/Times New Roman.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    ]
    .iter()
    .find_map(|path| std::fs::read(path).ok());
    let Some(font) = font else {
        return;
    };
    let fonts: Arc<[Vec<u8>]> = Arc::from(vec![font]);
    let svg = concat!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"200\" height=\"50\">",
        "<text x=\"10\" y=\"30\" font-family=\"Times New Roman\" font-size=\"20\" ",
        "fill=\"#000000\">Hello (i, j) 123</text></svg>"
    );
    let (pdf, loss) = svg_to_pdf(svg.as_bytes(), fonts).expect("vector SVG -> PDF");
    assert!(pdf.starts_with(b"%PDF-"));
    assert!(pdf.windows(10).any(|window| window == b"/ToUnicode"));
    assert!(pdf.windows(10).any(|window| window == b"/FontFile2"));
    assert!(pdf.windows(6).any(|window| window == b"/Type0"));
    assert!(!loss.to_string().contains("font-missing"));
}

#[test]
fn convert_webp_to_png_round_trips_webp_bytes() {
    let (png, _) =
        rasterize_svg(SIMPLE_SVG.as_bytes(), &SvgRasterOptions::default()).expect("PNG source");
    let (webp, _) = convert(&png, Format::Png, Format::Webp).expect("PNG -> WebP");
    let restored = convert_webp_to_png(&webp).expect("WebP -> PNG");
    assert_png_header(&restored);
    let metrics = image_metrics(&restored).expect("metrics");
    assert_eq!(metrics.format, Format::Png);
    assert_eq!((metrics.width, metrics.height), (10, 10));
}

#[test]
fn convert_webp_to_png_rejects_non_webp_bytes() {
    let error = convert_webp_to_png(SIMPLE_SVG.as_bytes()).expect_err("not WebP");
    assert!(matches!(
        error,
        Error::Decode {
            format: Format::Webp,
            ..
        }
    ));
}

#[test]
fn image_metrics_reads_svg_width_height_and_viewbox() {
    let metrics = image_metrics(SIMPLE_SVG.as_bytes()).expect("SVG metrics");
    assert_eq!(metrics.format, Format::Svg);
    assert_eq!((metrics.width, metrics.height), (10, 10));
    assert_eq!(metrics.orientation, 1);

    let view_box_only = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 120 80\"></svg>";
    let metrics = image_metrics(view_box_only).expect("viewBox metrics");
    assert_eq!((metrics.width, metrics.height), (120, 80));

    let units = b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"1in\" height=\"2in\"></svg>";
    let metrics = image_metrics(units).expect("unit metrics");
    assert_eq!((metrics.width, metrics.height), (96, 192));
}

#[test]
fn image_metrics_reads_raster_headers_and_reports_unsupported() {
    let (png, _) = rasterize_svg(SIMPLE_SVG.as_bytes(), &SvgRasterOptions::default()).unwrap();
    for format in [
        Format::Png,
        Format::Jpeg,
        Format::Webp,
        Format::Tiff,
        Format::Gif,
        Format::Bmp,
        Format::Pnm,
        Format::Qoi,
        Format::Dds,
    ] {
        let (bytes, _) = if format == Format::Png {
            (png.clone(), claricle::LossReport::faithful())
        } else {
            convert(&png, Format::Png, format)
                .unwrap_or_else(|error| panic!("PNG -> {format}: {error}"))
        };
        let metrics: ImageMetrics =
            image_metrics(&bytes).unwrap_or_else(|error| panic!("{format} metrics: {error}"));
        assert_eq!(metrics.format, format);
        assert_eq!((metrics.width, metrics.height), (10, 10), "{format}");
    }

    let error = image_metrics(b"not an image at all").expect_err("unknown");
    assert!(matches!(error, Error::Image { .. }));
}
