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

fn raster_pixel(png: &[u8], x: u32, y: u32) -> [u8; 4] {
    let (pnm, _) = convert(png, Format::Png, Format::Pnm).expect("PNG -> PNM");
    assert_eq!(&pnm[..2], b"P7", "PNG with alpha encodes as PAM");
    let mut position = 0usize;
    let (mut width, mut height, mut depth, mut maxval) = (0usize, 0usize, 0usize, 0u32);
    loop {
        let end = pnm[position..]
            .iter()
            .position(|&byte| byte == b'\n')
            .expect("PAM header newline")
            + position;
        let line = std::str::from_utf8(&pnm[position..end])
            .expect("ASCII PAM header")
            .trim();
        position = end + 1;
        if line == "ENDHDR" {
            break;
        }
        if let Some(value) = line.strip_prefix("WIDTH ") {
            width = value.parse().expect("PAM width");
        } else if let Some(value) = line.strip_prefix("HEIGHT ") {
            height = value.parse().expect("PAM height");
        } else if let Some(value) = line.strip_prefix("DEPTH ") {
            depth = value.parse().expect("PAM depth");
        } else if let Some(value) = line.strip_prefix("MAXVAL ") {
            maxval = value.parse().expect("PAM maxval");
        }
    }
    assert_eq!(maxval, 255);
    assert!(x < width as u32 && y < height as u32, "pixel in bounds");
    let index = position + (y as usize * width + x as usize) * depth;
    match depth {
        4 => [pnm[index], pnm[index + 1], pnm[index + 2], pnm[index + 3]],
        3 => [pnm[index], pnm[index + 1], pnm[index + 2], 255],
        other => panic!("unexpected PAM depth {other}"),
    }
}

#[test]
fn rasterize_svg_applies_viewbox_scaling_and_physical_root_units() {
    let source = concat!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"100mm\" height=\"100mm\" ",
        "viewBox=\"0 0 667 667\">",
        "<rect width=\"667\" height=\"667\" fill=\"#01a9aa\"/>",
        "<path d=\"M183.55,413.03h-51.13v-164.75h51.13v164.75Z\" fill=\"#ffffff\"/>",
        "</svg>"
    );
    let (png, loss) =
        rasterize_svg(source.as_bytes(), &SvgRasterOptions::new()).expect("rasterizes");
    assert!(loss.is_faithful());
    let metrics = image_metrics(&png).expect("PNG metrics");
    assert_eq!((metrics.width, metrics.height), (378, 378));
    assert_eq!(raster_pixel(&png, 90, 187), [255, 255, 255, 255]);
    assert_eq!(raster_pixel(&png, 5, 5), [1, 169, 170, 255]);
    assert_eq!(raster_pixel(&png, 370, 370), [1, 169, 170, 255]);
}

#[test]
fn rasterize_svg_expands_three_digit_hex_in_inline_style() {
    let source = concat!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\">",
        "<rect x=\"0\" y=\"0\" width=\"10\" height=\"10\" style=\"fill:#fff;\"/>",
        "</svg>"
    );
    let (png, _) = rasterize_svg(source.as_bytes(), &SvgRasterOptions::new()).expect("rasterizes");
    assert_eq!(raster_pixel(&png, 5, 5), [255, 255, 255, 255]);
}

#[test]
fn rasterize_svg_flattens_smooth_cubic_oval() {
    let source = concat!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"130\" height=\"110\">",
        "<path d=\"M50 50c0,27.42,13.09,44.95,33.84,44.95s33.59-17.54,33.59-44.46",
        "-13.09-45.2-33.84-45.2-33.59,17.54-33.59,44.71Z\" fill=\"#000000\"/>",
        "</svg>"
    );
    let (png, _) = rasterize_svg(source.as_bytes(), &SvgRasterOptions::new()).expect("rasterizes");
    assert_eq!(raster_pixel(&png, 84, 50), [0, 0, 0, 255]);
    assert_eq!(raster_pixel(&png, 84, 25), [0, 0, 0, 255]);
    assert_eq!(raster_pixel(&png, 84, 75), [0, 0, 0, 255]);
    assert_eq!(raster_pixel(&png, 65, 50), [0, 0, 0, 255]);
    assert_eq!(raster_pixel(&png, 103, 50), [0, 0, 0, 255]);
    assert_eq!(raster_pixel(&png, 10, 10), [0, 0, 0, 0]);
}

#[test]
fn svg_to_pdf_embeds_font_selected_by_inline_style() {
    let font = [
        "/System/Library/Fonts/Supplemental/Times New Roman.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    ]
    .iter()
    .find_map(|path| std::fs::read(path).ok());
    let Some(font) = font else {
        return;
    };
    let family = if std::path::Path::new("/System/Library/Fonts/Supplemental/Times New Roman.ttf")
        .exists()
    {
        "Times New Roman"
    } else {
        "DejaVu Sans"
    };
    let fonts: Arc<[Vec<u8>]> = Arc::from(vec![font]);
    let svg = format!(
        concat!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"200\" height=\"50\">",
            "<text x=\"100\" y=\"30\" style=\"font-family:{};font-size:20;font-weight:bold;",
            "text-anchor:middle;fill:#000000\">Styled 123</text></svg>"
        ),
        family
    );
    let (pdf, loss) = svg_to_pdf(svg.as_bytes(), fonts).expect("styled SVG text -> PDF");
    assert!(pdf.starts_with(b"%PDF-"));
    assert!(pdf.windows(10).any(|window| window == b"/ToUnicode"));
    assert!(pdf.windows(10).any(|window| window == b"/FontFile2"));
    assert!(!loss.to_string().contains("font-missing"), "{loss}");
}

#[test]
fn rasterize_and_pdf_render_tspan_text_with_styled_font_fallback() {
    let font_paths = [
        (
            "/System/Library/Fonts/Supplemental/Times New Roman.ttf",
            "Times New Roman",
        ),
        (
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "DejaVu Sans",
        ),
    ];
    let Some((font, family)) = font_paths
        .iter()
        .find_map(|(path, family)| std::fs::read(path).ok().map(|bytes| (bytes, *family)))
    else {
        return;
    };
    let fonts: Arc<[Vec<u8>]> = Arc::from(vec![font]);
    let svg = format!(
        concat!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"200\" height=\"50\">",
            "<rect width=\"200\" height=\"50\" fill=\"#ffffff\"/>",
            "<text transform=\"translate(10 30)\" style=\"font-size:20px;\">",
            "<tspan x=\"0\" y=\"0\" style=\"font-family:NoSuchFamily, '{}';\">Ab</tspan>",
            "<tspan x=\"22\" y=\"0\" style=\"font-family:'{}';font-style:italic;\">cd</tspan>",
            "</text></svg>"
        ),
        family, family
    );
    let options = SvgRasterOptions::new().with_fonts(Arc::clone(&fonts));
    let (png, loss) = rasterize_svg(svg.as_bytes(), &options).expect("tspan text rasterizes");
    assert!(loss.is_faithful(), "{loss}");
    let metrics = image_metrics(&png).expect("PNG metrics");
    assert_eq!((metrics.width, metrics.height), (200, 50));
    let mut inked = false;
    for x in 0..120 {
        for y in 0..50 {
            let pixel = raster_pixel(&png, x, y);
            if pixel[0] < 128 && pixel[3] > 0 {
                inked = true;
            }
        }
    }
    assert!(inked, "tspan glyphs must leave visible ink");

    let (pdf, loss) = svg_to_pdf(svg.as_bytes(), fonts).expect("tspan text -> PDF");
    assert!(pdf.starts_with(b"%PDF-"));
    assert!(pdf.windows(10).any(|window| window == b"/ToUnicode"));
    assert!(pdf.windows(10).any(|window| window == b"/FontFile2"));
    assert!(!loss.to_string().contains("font-missing"), "{loss}");
}

#[test]
fn rasterize_svg_skips_opacity_zero_hotspot_polygons() {
    // SRL EXPRESS-G SVGs carry invisible hotspot overlays with
    // style="opacity: 0; fill: ...; fill-opacity: 0.3; stroke: ...", which
    // used to fail faithful rasterization with a paint-opacity loss.
    let source = concat!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"360\" height=\"190\" ",
        "viewBox=\"0 0 360 190\">",
        "<rect width=\"360\" height=\"190\" fill=\"#ffffff\"/>",
        "<polygon points=\"10,10 50,10 50,50 10,50\" ",
        "style=\"opacity: 0; fill: rgb(33, 128, 255); fill-opacity: 0.3; ",
        "stroke: rgb(0, 128, 255); stroke-width: 1;\"/>",
        "<rect x=\"100\" y=\"10\" width=\"20\" height=\"20\" fill=\"#ff0000\"/>",
        "</svg>"
    );
    let (png, loss) =
        rasterize_svg(source.as_bytes(), &SvgRasterOptions::new()).expect("hotspot SVG rasterizes");
    assert!(loss.is_faithful(), "{loss}");
    assert_eq!(raster_pixel(&png, 20, 20), [255, 255, 255, 255]);
    assert_eq!(raster_pixel(&png, 110, 20), [255, 0, 0, 255]);
}

#[test]
fn rasterize_svg_honours_evenodd_fill_rule() {
    let source = concat!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"100\" height=\"100\">",
        "<rect width=\"100\" height=\"100\" fill=\"#ffffff\"/>",
        "<path d=\"M10 10 H90 V90 H10 Z M30 30 H70 V70 H30 Z\" ",
        "style=\"fill:#000000;fill-rule:evenodd\"/>",
        "</svg>"
    );
    let (png, loss) =
        rasterize_svg(source.as_bytes(), &SvgRasterOptions::new()).expect("even-odd SVG");
    assert!(loss.is_faithful(), "{loss}");
    assert_eq!(raster_pixel(&png, 20, 20), [0, 0, 0, 255]);
    assert_eq!(raster_pixel(&png, 50, 50), [255, 255, 255, 255]);
}
