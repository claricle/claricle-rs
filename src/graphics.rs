//! Pure-Rust graphics helpers for PDF producers (Arrolio/MXG).
//!
//! These entry points cover the graphics inside the XSL-FO to PDF leg
//! without external commands, a JVM or temporary files:
//!
//! * [`rasterize_svg`] renders an SVG (including EXPRESS-G figures whose
//!   graphics are an embedded GIF/WebP raster plus hotspot anchors) to a
//!   deterministic PNG through the Eikogram rasterization lane. Font blobs
//!   and the pixels-per-unit scale are caller supplied; SVG `<image>` data
//!   URIs in formats the Eikogram SVG ingest does not carry natively (GIF,
//!   WebP, BMP, TIFF, ...) are converted to PNG through the hub first.
//! * [`svg_to_pdf`] converts an SVG to a vector PDF (through the Eikogram
//!   Drawing Model and `eikogram-pdf`) with the same embedded-image
//!   preprocessing, ready for `eikogram-pdf` placed-page (Form XObject)
//!   embedding.
//! * [`convert_webp_to_png`] is the pure-Rust implementation of Java
//!   mn2pdf's `ImageUtils.convertWebPtoPNG` decode step: WebP bytes in, PNG
//!   bytes out.
//! * [`image_metrics`] measures an image's pixel dimensions, physical
//!   resolution (DPI) and EXIF orientation from its headers (PNG, JPEG,
//!   GIF, BMP, WebP, TIFF, PNM, QOI, DDS, PSD and SVG).

use std::sync::Arc;

use eikogram::ToDrawing;
use eikogram_svg::doc_style;
use eikogram_svg::eikogram::SvgSource;
use eikogram_svg::simple_css::{self, StyleSheet};
use eikogram_svg::{Document as SvgDocument, Element, Node, Profile as SvgProfile};

use crate::{convert, surface_from_legacy, surface_to, Error, Format, LossReport};

/// Options for [`rasterize_svg`].
#[derive(Clone, Debug, PartialEq)]
pub struct SvgRasterOptions {
    /// Output pixels per SVG user unit (CSS px at 96 DPI is `1.0`).
    pub scale: f64,
    /// Optional straight-alpha RGBA background; `None` leaves the canvas
    /// transparent.
    pub background: Option<[u8; 4]>,
    /// Font blobs (TTF/OTF/TTC bytes) available to SVG `<text>` runs. Text
    /// without a usable face is a faithful-or-loud rasterizer loss. The
    /// shared slice lets a caller reuse one loaded font set across many SVG
    /// renders without re-reading the blobs.
    pub fonts: Arc<[Vec<u8>]>,
}

impl Default for SvgRasterOptions {
    fn default() -> Self {
        SvgRasterOptions {
            scale: 1.0,
            background: None,
            fonts: Arc::from(Vec::new()),
        }
    }
}

impl SvgRasterOptions {
    /// Default options: scale 1.0, transparent background, no fonts.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the output pixels per SVG user unit.
    #[must_use]
    pub fn with_scale(mut self, scale: f64) -> Self {
        self.scale = scale;
        self
    }

    /// Sets the straight-alpha RGBA background colour.
    #[must_use]
    pub fn with_background(mut self, background: [u8; 4]) -> Self {
        self.background = Some(background);
        self
    }

    /// Sets the font blobs available to SVG text runs.
    #[must_use]
    pub fn with_fonts<F: Into<Arc<[Vec<u8>]>>>(mut self, fonts: F) -> Self {
        self.fonts = fonts.into();
        self
    }
}

/// Measured image dimensions and physical metadata.
#[derive(Clone, Debug, PartialEq)]
pub struct ImageMetrics {
    /// The sniffed image format.
    pub format: Format,
    /// Pixel width (for SVG, the rounded intrinsic CSS-pixel width).
    pub width: u32,
    /// Pixel height (for SVG, the rounded intrinsic CSS-pixel height).
    pub height: u32,
    /// Horizontal resolution in DPI when the file declares one.
    pub dpi_x: Option<f64>,
    /// Vertical resolution in DPI when the file declares one.
    pub dpi_y: Option<f64>,
    /// EXIF/TIFF orientation (1 for upright; 1 when absent).
    pub orientation: u8,
}

/// Rasterizes SVG bytes to deterministic PNG bytes with caller-supplied
/// scale, background and fonts.
///
/// Embedded `<image>` data URIs in formats the Eikogram SVG ingest does not
/// carry (GIF, WebP, BMP, TIFF, AVIF, JPEG XL, HEIC, PNM, TGA, QOI, DDS and
/// PSD) are converted to PNG data URIs through the hub before projection;
/// this covers the staged EXPRESS-G figures whose graphics are one embedded
/// GIF plus hotspot anchors. All conversion happens in memory — no external
/// command, JVM or temporary file is used.
///
/// # Errors
///
/// Returns [`Error::InvalidOption`] for a non-positive or non-finite scale,
/// [`Error::Decode`] when the SVG or an embedded raster image is malformed,
/// and [`Error::Projection`] when the SVG or its rasterization is not
/// faithful (matching the faithful-or-loud rasterizer contract, e.g. text
/// without a supplied face or an unsupported paint feature).
pub fn rasterize_svg(
    svg: &[u8],
    options: &SvgRasterOptions,
) -> Result<(Vec<u8>, LossReport), Error> {
    if !options.scale.is_finite() || options.scale <= 0.0 {
        return Err(Error::InvalidOption {
            detail: format!(
                "rasterize_svg scale must be a finite positive number, got {}",
                options.scale
            ),
        });
    }
    let (source, mut loss) = preprocess_svg_embedded_images(svg)?;
    let drawing = SvgSource::new(&source)
        .to_drawing()
        .map_err(|loss| Error::Projection { loss })?;
    let fonts = if drawing_has_text(&drawing) {
        options.fonts.as_ref().to_vec()
    } else {
        Vec::new()
    };
    let raster_options = eikogram::raster::RasterOptions {
        scale: options.scale,
        background: options.background,
        fonts,
    };
    let surface = eikogram::raster::rasterize(&drawing, &raster_options)
        .map_err(|loss| Error::Projection { loss })?;
    let surface = surface_from_legacy(surface);
    let (png, target_loss) = surface_to(&surface, Format::Png)?;
    loss.merge(target_loss);
    Ok((png, loss))
}

/// Converts SVG bytes to a vector PDF with embedded raster images
/// normalised to PNG first.
///
/// Text is lowered through `eikogram-pdf` and, when a font blob matching an
/// SVG `font-family` is present in `fonts`, the text runs are re-encoded as
/// a subset Type0 font with a `/ToUnicode` CMap so the text remains visible
/// and extractable (the FOP oracle text gate). Fonts that are not matched
/// stay in the simple-font form and add a `font-missing` loss entry.
///
/// The resulting PDF can be placed into a target PDF with
/// `eikogram-pdf`'s `prepress::place_pdf_page` Form XObject embedding.
///
/// # Errors
///
/// The same errors as [`convert`] for `svg -> pdf`, plus any embedded-image
/// decode failure and a projection loss when a matched font lacks a glyph
/// for a character in the text.
pub fn svg_to_pdf(svg: &[u8], fonts: Arc<[Vec<u8>]>) -> Result<(Vec<u8>, LossReport), Error> {
    let (source, mut loss) = preprocess_svg_embedded_images(svg)?;
    let drawing = SvgSource::new(&source)
        .to_drawing()
        .map_err(|loss| Error::Projection { loss })?;
    let mut lowered =
        eikogram_pdf::drawing_to_document(&drawing).map_err(|loss| Error::Projection { loss })?;
    loss.merge(lowered.loss.clone());
    if let Some(font_loss) = embed_svg_text_fonts(&mut lowered.document, &drawing, &fonts)? {
        loss.merge(font_loss);
    }
    let pdf = eikogram_pdf::writer::write(&lowered.document).map_err(|error| Error::Serialize {
        format: Format::Pdf,
        detail: error.to_string(),
    })?;
    Ok((pdf, loss))
}

/// Converts WebP bytes to PNG bytes through the hub's raster lane.
///
/// This is the decode half of Java mn2pdf's
/// `ImageUtils.convertWebPtoPNG`; the caller handles path or `data:` URI
/// wrapping. The codec loss report is intentionally discarded because the
/// Java helper returns only PNG bytes; call [`convert`] directly when the
/// loss report is needed.
///
/// # Errors
///
/// Returns [`Error::Decode`] when the payload is not a decodable WebP image.
pub fn convert_webp_to_png(bytes: &[u8]) -> Result<Vec<u8>, Error> {
    convert(bytes, Format::Webp, Format::Png).map(|(png, _loss)| png)
}

/// Measures pixel dimensions, resolution and EXIF orientation from image
/// headers without decoding pixels.
///
/// Supports PNG, JPEG, GIF, BMP, WebP, TIFF, PNM, QOI, DDS, PSD and SVG.
///
/// # Errors
///
/// Returns [`Error::Image`] for an unrecognised or truncated header (or an
/// unsupported format).
pub fn image_metrics(bytes: &[u8]) -> Result<ImageMetrics, Error> {
    measure_image(bytes)
}

fn drawing_has_text(drawing: &eikogram::Drawing) -> bool {
    drawing.items.iter().any(|item| {
        matches!(
            item,
            eikogram::Item::Draw(draw) if matches!(draw.body, eikogram::DrawBody::Text(_))
        )
    })
}

// ---------------------------------------------------------------------------
// SVG embedded raster normalisation
// ---------------------------------------------------------------------------

fn preprocess_svg_embedded_images(svg: &[u8]) -> Result<(String, LossReport), Error> {
    let source = std::str::from_utf8(svg).map_err(|error| Error::Decode {
        format: Format::Svg,
        detail: format!("input is not UTF-8: {error}"),
    })?;
    let mut document = SvgDocument::parse(source).map_err(|error| Error::Decode {
        format: Format::Svg,
        detail: error.to_string(),
    })?;
    let sheet = svg_stylesheet(&document);
    let mut changed = false;
    let mut loss = LossReport::faithful();
    if let Some(root) = document.root.as_mut() {
        if normalize_svg_root_size(root) {
            changed = true;
        }
        visit_svg_element(root, &sheet, &mut changed, &mut loss)?;
    }
    if !changed {
        return Ok((source.to_string(), loss));
    }
    let serialized = document.serialize(SvgProfile::EmfsvgSvgBuilder);
    Ok((serialized, loss))
}

fn normalize_svg_root_size(root: &mut Element) -> bool {
    let Some((view_width, view_height)) = root.attribute("viewBox").and_then(parse_view_box) else {
        return false;
    };
    let mut changed = false;
    if root.attribute("width").and_then(svg_length_px).is_none() {
        root.set_attribute("width", &format_svg_number(view_width));
        changed = true;
    }
    if root.attribute("height").and_then(svg_length_px).is_none() {
        root.set_attribute("height", &format_svg_number(view_height));
        changed = true;
    }
    changed
}

fn format_svg_number(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{}", value as i64)
    } else {
        let mut text = format!("{value:.4}");
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
        text
    }
}

fn svg_stylesheet(document: &SvgDocument) -> StyleSheet {
    let mut sheet = StyleSheet::default();
    let Some(root) = document.root.as_ref() else {
        return sheet;
    };
    let mut css = String::new();
    collect_style_text(root, &mut css);
    if !css.trim().is_empty() && simple_css::parse(&css, &mut sheet).is_ok() {
        sheet.index();
    }
    sheet
}

fn collect_style_text(element: &Element, css: &mut String) {
    if element.local_name() == "style" {
        collect_node_text(element, css);
        return;
    }
    for child in &element.children {
        if let Node::Element(child) = child {
            collect_style_text(child, css);
        }
    }
}

fn collect_node_text(element: &Element, text: &mut String) {
    for child in &element.children {
        match child {
            Node::Text(value) => text.push_str(&value.0),
            Node::CData(value) => text.push_str(value),
            Node::Element(child) => collect_node_text(child, text),
            _ => {}
        }
    }
}

fn visit_svg_element(
    element: &mut Element,
    sheet: &StyleSheet,
    changed: &mut bool,
    loss: &mut LossReport,
) -> Result<(), Error> {
    let declared = doc_style::declared(element, sheet, |_| true);
    let mut keys: Vec<String> = declared.keys().cloned().collect();
    keys.sort();
    for key in keys {
        let Some(value) = declared.get(&key) else {
            continue;
        };
        if element.attribute(&key) != Some(value.as_str()) {
            element.set_attribute(&key, value);
            *changed = true;
        }
    }
    if element.local_name() == "image" {
        for attribute in ["href", "xlink:href"] {
            let Some(value) = element.attribute(attribute).map(str::to_string) else {
                continue;
            };
            let Some((media, payload)) = parse_data_uri(&value) else {
                continue;
            };
            let media = media.to_ascii_lowercase();
            if matches!(media.as_str(), "image/png" | "image/jpeg" | "image/jpg") {
                continue;
            }
            let Some(format) = raster_format_for_media(&media) else {
                continue;
            };
            let (png, convert_loss) = convert(&payload, format, Format::Png)?;
            loss.merge(convert_loss);
            let normalized = format!("data:image/png;base64,{}", encode_base64(&png));
            element.set_attribute(attribute, &normalized);
            *changed = true;
        }
    }
    for child in &mut element.children {
        if let Node::Element(child) = child {
            visit_svg_element(child, sheet, changed, loss)?;
        }
    }
    Ok(())
}

fn raster_format_for_media(media: &str) -> Option<Format> {
    match media {
        "image/gif" => Some(Format::Gif),
        "image/webp" => Some(Format::Webp),
        "image/bmp" | "image/x-ms-bmp" => Some(Format::Bmp),
        "image/tiff" | "image/tif" => Some(Format::Tiff),
        "image/avif" => Some(Format::Avif),
        "image/jxl" => Some(Format::Jxl),
        "image/heic" | "image/heif" => Some(Format::Heic),
        "image/x-portable-anymap"
        | "image/x-portable-bitmap"
        | "image/x-portable-graymap"
        | "image/x-portable-pixmap"
        | "image/x-portable-floatmap" => Some(Format::Pnm),
        "image/x-tga" | "image/x-targa" => Some(Format::Tga),
        "image/x-qoi" | "image/qoi" => Some(Format::Qoi),
        "image/vnd-ms.dds" | "image/x-dds" => Some(Format::Dds),
        "image/vnd.adobe.photoshop" => Some(Format::Psd),
        _ => None,
    }
}

fn parse_data_uri(uri: &str) -> Option<(String, Vec<u8>)> {
    let rest = uri.strip_prefix("data:")?;
    let comma = rest.find(',')?;
    let header = &rest[..comma];
    let media = header.split(';').next().unwrap_or("").to_string();
    let payload = &rest[comma + 1..];
    let bytes = if header
        .split(';')
        .any(|part| part.eq_ignore_ascii_case("base64"))
    {
        decode_base64(payload)?
    } else {
        payload.as_bytes().to_vec()
    };
    Some((media, bytes))
}

fn encode_base64(input: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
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

fn decode_base64(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity((input.len() * 3) / 4);
    let mut accumulator = 0u32;
    let mut bits = 0u32;
    for byte in input.bytes() {
        if byte.is_ascii_whitespace() {
            continue;
        }
        if byte == b'=' {
            break;
        }
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        accumulator = (accumulator << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((accumulator >> bits) as u8);
        }
    }
    Some(out)
}

struct SvgTextRun {
    face: String,
    text: String,
}

fn svg_text_runs(drawing: &eikogram::Drawing) -> Vec<SvgTextRun> {
    let mut runs = Vec::new();
    for item in &drawing.items {
        if let eikogram::Item::Draw(draw) = item {
            if let eikogram::DrawBody::Text(text) = &draw.body {
                let face = text
                    .face
                    .clone()
                    .filter(|face| !face.trim().is_empty())
                    .unwrap_or_else(|| "Helvetica".to_string());
                runs.push(SvgTextRun {
                    face,
                    text: text.content.clone(),
                });
            }
        }
    }
    runs
}

/// Re-encodes the SVG text runs of `document` as embedded Type0 subset
/// fonts with `/ToUnicode` maps when a supplied font blob matches a run's
/// family. Returns any loss entries recorded for unmatched faces.
fn embed_svg_text_fonts(
    document: &mut eikogram_pdf::Document,
    drawing: &eikogram::Drawing,
    fonts: &[Vec<u8>],
) -> Result<Option<LossReport>, Error> {
    let runs = svg_text_runs(drawing);
    if runs.is_empty() {
        return Ok(None);
    }
    let mut loss = LossReport::faithful();
    let font_faces = page_font_faces(document);
    let mut resource_faces: Vec<(String, String)> = font_faces
        .iter()
        .map(|(resource, face)| (resource.clone(), face.clone()))
        .collect();
    resource_faces.sort();
    let content = document
        .page(0)
        .ok_or_else(|| Error::Projection {
            loss: LossReport::loss("pdf-page-missing", "lowered SVG PDF has no page 0"),
        })?
        .content_bytes()
        .map_err(|error| Error::Serialize {
            format: Format::Pdf,
            detail: error.to_string(),
        })?;
    let items = eikogram_pdf::parse_content(&content).map_err(|error| Error::Serialize {
        format: Format::Pdf,
        detail: error.to_string(),
    })?;

    // Group run indexes by the resource name their face uses.
    let mut run_resource = Vec::with_capacity(runs.len());
    for run in &runs {
        let resource = resource_faces
            .iter()
            .find(|(_, face)| face == &run.face)
            .map(|(resource, _)| resource.clone());
        let Some(resource) = resource else {
            run_resource.push(None);
            continue;
        };
        run_resource.push(Some(resource));
    }

    let mut encoded_by_run: Vec<Option<Vec<u8>>> = vec![None; runs.len()];
    let mut resources: Vec<String> = resource_faces
        .iter()
        .map(|(resource, _)| resource.clone())
        .collect();
    resources.sort();
    for resource in &resources {
        let run_indexes: Vec<usize> = (0..runs.len())
            .filter(|index| run_resource[*index].as_deref() == Some(resource.as_str()))
            .collect();
        if run_indexes.is_empty() {
            continue;
        }
        let face = runs[run_indexes[0]].face.clone();
        // All runs sharing a face use the same Lowerer resource; match the
        // font blob by family or PostScript name.
        let Some((blob, face_index)) = find_font_face(fonts, &face) else {
            loss.push(
                "font-missing",
                format!("no supplied font matches SVG text face {face:?}"),
            );
            continue;
        };
        let all_text: String = run_indexes
            .iter()
            .map(|index| runs[*index].text.as_str())
            .collect();
        let embedded = document
            .embed_font_face(0, resource, blob, face_index, &all_text)
            .map_err(|error| Error::Projection {
                loss: LossReport::loss(
                    "font-glyph-missing",
                    format!("cannot embed font for SVG text face {face:?}: {error}"),
                ),
            })?;
        let mut offset = 0usize;
        for index in run_indexes {
            let length = runs[index].text.chars().count() * 2;
            let end = offset + length;
            let Some(slice) = embedded.encoded.get(offset..end) else {
                return Err(Error::Projection {
                    loss: LossReport::loss(
                        "font-glyph-missing",
                        format!("embedded font encoding length mismatch for {face:?}"),
                    ),
                });
            };
            encoded_by_run[index] = Some(slice.to_vec());
            offset = end;
        }
    }
    if !encoded_by_run.iter().any(Option::is_some) {
        return Ok(if loss.is_faithful() { None } else { Some(loss) });
    }

    // Rebuild the page content stream: every `Tj` consumes the next text
    // run in Lowerer emission order; replaced runs become Identity-H hex
    // strings; all other operators are re-serialized unchanged.
    let mut rebuilt = Vec::new();
    let mut run_index = 0usize;
    for item in &items {
        let eikogram_pdf::ContentItem::Operator(operation) = item else {
            return Err(Error::Serialize {
                format: Format::Pdf,
                detail: "unexpected inline image in lowered SVG PDF content".to_string(),
            });
        };
        let mut operands = operation.operands.clone();
        if operation.operator == b"Tj" && run_index < encoded_by_run.len() {
            if let Some(encoded) = &encoded_by_run[run_index] {
                if let Some(operand) = operands.first_mut() {
                    if operand.as_bytes().is_some() {
                        *operand = eikogram_pdf::Value::hex_string(encoded.clone());
                    }
                }
            }
            run_index += 1;
        }
        for operand in &operands {
            let bytes = eikogram_pdf::serialize(operand).map_err(|error| Error::Serialize {
                format: Format::Pdf,
                detail: error.to_string(),
            })?;
            rebuilt.extend_from_slice(&bytes);
            rebuilt.push(b' ');
        }
        rebuilt.extend_from_slice(&operation.operator);
        rebuilt.push(b'\n');
    }
    set_page_content(document, &rebuilt)?;
    Ok(if loss.is_faithful() { None } else { Some(loss) })
}

fn page_font_faces(
    document: &eikogram_pdf::Document,
) -> std::collections::BTreeMap<String, String> {
    let mut faces = std::collections::BTreeMap::new();
    let Some(page) = document.page(0) else {
        return faces;
    };
    let Some(resources) = page.resources() else {
        return faces;
    };
    let Some(fonts) = resources.get(b"Font") else {
        return faces;
    };
    let eikogram_pdf::Value::Dictionary(entries) = fonts else {
        return faces;
    };
    for (key, value) in entries {
        let eikogram_pdf::Value::Name(name) = key else {
            continue;
        };
        let face = match value {
            eikogram_pdf::Value::Reference { oid, gen } => {
                document.object(*oid, *gen).map(|object| &object.value)
            }
            other => Some(other),
        }
        .and_then(|font| font.get(b"BaseFont"))
        .and_then(|base| match base {
            eikogram_pdf::Value::Name(name) => Some(String::from_utf8_lossy(name).into_owned()),
            _ => None,
        });
        if let Some(face) = face {
            faces.insert(String::from_utf8_lossy(name).into_owned(), face);
        }
    }
    faces
}

fn set_page_content(document: &mut eikogram_pdf::Document, content: &[u8]) -> Result<(), Error> {
    let contents = document
        .page(0)
        .and_then(|page| page.dict().get(b"Contents").cloned())
        .ok_or_else(|| Error::Serialize {
            format: Format::Pdf,
            detail: "lowered SVG PDF page has no content stream".to_string(),
        })?;
    let oids: Vec<i64> = match contents {
        eikogram_pdf::Value::Reference { oid, gen } => match document.object(oid, gen) {
            Some(object) => match &object.value {
                eikogram_pdf::Value::Array(items) => items
                    .iter()
                    .filter_map(|item| match item {
                        eikogram_pdf::Value::Reference { oid, .. } => Some(*oid),
                        _ => None,
                    })
                    .collect(),
                _ => vec![oid],
            },
            None => vec![oid],
        },
        eikogram_pdf::Value::Array(items) => items
            .iter()
            .filter_map(|item| match item {
                eikogram_pdf::Value::Reference { oid, .. } => Some(*oid),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    };
    if oids.is_empty() {
        return Err(Error::Serialize {
            format: Format::Pdf,
            detail: "lowered SVG PDF page content is not an indirect stream".to_string(),
        });
    }
    for (position, oid) in oids.iter().enumerate() {
        if let Some(object) = document.objects.get_mut(oid) {
            object.value = eikogram_pdf::Value::Stream {
                dict: Vec::new(),
                bytes: if position == 0 {
                    content.to_vec()
                } else {
                    Vec::new()
                },
            };
        }
    }
    Ok(())
}

fn find_font_face<'a>(fonts: &'a [Vec<u8>], face: &str) -> Option<(&'a [u8], usize)> {
    let wanted: Vec<String> = face
        .split(',')
        .map(normalize_font_name)
        .filter(|name| !name.is_empty())
        .collect();
    for blob in fonts {
        for (face_index, families, postscript) in sfnt_face_names(blob) {
            let matches = families.iter().any(|family| {
                let normalized = normalize_font_name(family);
                wanted.contains(&normalized)
            }) || postscript.as_deref().is_some_and(|name| {
                let normalized = normalize_font_name(name);
                wanted
                    .iter()
                    .any(|want| *want == normalized || normalized.starts_with(want))
            });
            if matches {
                return Some((blob.as_slice(), face_index));
            }
        }
    }
    if fonts.len() == 1 {
        return Some((fonts[0].as_slice(), 0));
    }
    None
}

fn normalize_font_name(name: &str) -> String {
    name.trim()
        .trim_matches(['"', '\''])
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

fn sfnt_face_names(blob: &[u8]) -> Vec<(usize, Vec<String>, Option<String>)> {
    let mut offsets = Vec::new();
    if blob.starts_with(b"ttcf") && blob.len() >= 12 {
        let count = u32::from_be_bytes(blob[8..12].try_into().unwrap()) as usize;
        for index in 0..count.min(4096) {
            let at = 12 + index * 4;
            if at + 4 > blob.len() {
                break;
            }
            offsets.push(u32::from_be_bytes(blob[at..at + 4].try_into().unwrap()) as usize);
        }
    } else {
        offsets.push(0);
    }
    offsets
        .into_iter()
        .enumerate()
        .filter_map(|(face_index, offset)| {
            sfnt_names_at(blob, offset).map(|(f, p)| (face_index, f, p))
        })
        .collect()
}

fn sfnt_names_at(blob: &[u8], offset: usize) -> Option<(Vec<String>, Option<String>)> {
    if offset + 12 > blob.len() {
        return None;
    }
    let num_tables = u16::from_be_bytes(blob[offset + 4..offset + 6].try_into().ok()?) as usize;
    let mut name_offset = None;
    let mut name_length = 0usize;
    for index in 0..num_tables {
        let record = offset + 12 + index * 16;
        if record + 16 > blob.len() {
            break;
        }
        if &blob[record..record + 4] == b"name" {
            name_offset =
                Some(u32::from_be_bytes(blob[record + 8..record + 12].try_into().ok()?) as usize);
            name_length =
                u32::from_be_bytes(blob[record + 12..record + 16].try_into().ok()?) as usize;
            break;
        }
    }
    let name_offset = name_offset?;
    let name_end = name_offset.checked_add(name_length)?.min(blob.len());
    let table = blob.get(name_offset..name_end)?;
    if table.len() < 6 {
        return None;
    }
    let count = u16::from_be_bytes(table[2..4].try_into().ok()?) as usize;
    let string_offset = u16::from_be_bytes(table[4..6].try_into().ok()?) as usize;
    let mut families = Vec::new();
    let mut postscript = None;
    for index in 0..count {
        let record = 6 + index * 12;
        if record + 12 > table.len() {
            break;
        }
        let platform = u16::from_be_bytes(table[record..record + 2].try_into().ok()?);
        let name_id = u16::from_be_bytes(table[record + 6..record + 8].try_into().ok()?);
        let length = u16::from_be_bytes(table[record + 8..record + 10].try_into().ok()?) as usize;
        let string_at = string_offset.checked_add(u16::from_be_bytes(
            table[record + 10..record + 12].try_into().ok()?,
        ) as usize)?;
        let end = string_at.checked_add(length)?.min(table.len());
        let bytes = table.get(string_at..end)?;
        let decoded = if platform == 0 || platform == 3 {
            let units: Vec<u16> = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_be_bytes(*pair))
                .collect();
            char::decode_utf16(units)
                .map(|unit| unit.unwrap_or('\u{FFFD}'))
                .collect::<String>()
        } else if platform == 1 {
            bytes
                .iter()
                .map(|byte| char::from(*byte))
                .collect::<String>()
        } else {
            continue;
        };
        let trimmed = decoded.trim();
        if trimmed.is_empty() {
            continue;
        }
        match name_id {
            1 | 16 => families.push(trimmed.to_string()),
            6 => postscript = Some(trimmed.to_string()),
            _ => {}
        }
    }
    if families.is_empty() && postscript.is_none() {
        None
    } else {
        Some((families, postscript))
    }
}

// ---------------------------------------------------------------------------
// Header-only image metrics
// ---------------------------------------------------------------------------

fn measure_image(bytes: &[u8]) -> Result<ImageMetrics, Error> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return measure_png(bytes);
    }
    if bytes.starts_with(b"\xFF\xD8") {
        return measure_jpeg(bytes);
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return measure_gif(bytes);
    }
    if bytes.starts_with(b"BM") {
        return measure_bmp(bytes);
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return measure_webp(bytes);
    }
    if bytes.starts_with(b"II*\0") || bytes.starts_with(b"MM\0*") {
        return measure_tiff(bytes);
    }
    if bytes.starts_with(b"qoif") {
        return measure_qoi(bytes);
    }
    if bytes.starts_with(b"DDS ") {
        return measure_dds(bytes);
    }
    if bytes.starts_with(b"8BPS") {
        return measure_psd(bytes);
    }
    if let Some((width, height)) = measure_pnm(bytes) {
        return Ok(ImageMetrics {
            format: Format::Pnm,
            width,
            height,
            dpi_x: None,
            dpi_y: None,
            orientation: 1,
        });
    }
    if let Ok(metrics) = measure_svg(bytes) {
        return Ok(metrics);
    }
    Err(Error::Image {
        detail: "unrecognised image format or truncated header".to_string(),
    })
}

fn measure_png(bytes: &[u8]) -> Result<ImageMetrics, Error> {
    if bytes.len() < 24 {
        return Err(Error::Decode {
            format: Format::Png,
            detail: "PNG header is truncated".to_string(),
        });
    }
    let width = be_u32(bytes, 16).unwrap_or(0);
    let height = be_u32(bytes, 20).unwrap_or(0);
    if width == 0 || height == 0 {
        return Err(Error::Decode {
            format: Format::Png,
            detail: "PNG IHDR dimensions are zero".to_string(),
        });
    }
    let mut dpi = None;
    let mut position = 8usize;
    while position + 12 <= bytes.len() {
        let length = be_u32(bytes, position).unwrap_or(0) as usize;
        let kind = &bytes[position + 4..position + 8];
        let data = position + 8;
        if kind == b"pHYs" && length >= 9 && data + 9 <= bytes.len() && bytes[data + 8] == 1 {
            let ppm_x = be_u32(bytes, data).unwrap_or(0) as f64;
            let ppm_y = be_u32(bytes, data + 4).unwrap_or(0) as f64;
            if ppm_x > 0.0 && ppm_y > 0.0 {
                dpi = Some((ppm_x * 0.0254, ppm_y * 0.0254));
            }
            break;
        }
        if kind == b"IDAT" || kind == b"IEND" {
            break;
        }
        let Some(next) = position.checked_add(12).and_then(|v| v.checked_add(length)) else {
            break;
        };
        if next <= position || next > bytes.len() {
            break;
        }
        position = next;
    }
    Ok(ImageMetrics {
        format: Format::Png,
        width,
        height,
        dpi_x: dpi.map(|value| value.0),
        dpi_y: dpi.map(|value| value.1),
        orientation: 1,
    })
}

fn measure_gif(bytes: &[u8]) -> Result<ImageMetrics, Error> {
    if bytes.len() < 10 {
        return Err(Error::Decode {
            format: Format::Gif,
            detail: "GIF header is truncated".to_string(),
        });
    }
    let width = u32::from(le_u16(bytes, 6).unwrap_or(0));
    let height = u32::from(le_u16(bytes, 8).unwrap_or(0));
    if width == 0 || height == 0 {
        return Err(Error::Decode {
            format: Format::Gif,
            detail: "GIF dimensions are zero".to_string(),
        });
    }
    Ok(ImageMetrics {
        format: Format::Gif,
        width,
        height,
        dpi_x: None,
        dpi_y: None,
        orientation: 1,
    })
}

fn measure_bmp(bytes: &[u8]) -> Result<ImageMetrics, Error> {
    if bytes.len() < 26 {
        return Err(Error::Decode {
            format: Format::Bmp,
            detail: "BMP header is truncated".to_string(),
        });
    }
    let width = i32::from_le_bytes(bytes[18..22].try_into().unwrap()).unsigned_abs();
    let height = i32::from_le_bytes(bytes[22..26].try_into().unwrap()).unsigned_abs();
    let header_size = le_u32(bytes, 14).unwrap_or(0);
    let (mut dpi_x, mut dpi_y) = (None, None);
    if header_size >= 40 && bytes.len() >= 46 {
        let ppm_x = i32::from_le_bytes(bytes[38..42].try_into().unwrap());
        let ppm_y = i32::from_le_bytes(bytes[42..46].try_into().unwrap());
        if ppm_x > 0 && ppm_y > 0 {
            dpi_x = Some(f64::from(ppm_x) * 0.0254);
            dpi_y = Some(f64::from(ppm_y) * 0.0254);
        }
    }
    Ok(ImageMetrics {
        format: Format::Bmp,
        width,
        height,
        dpi_x,
        dpi_y,
        orientation: 1,
    })
}

fn measure_webp(bytes: &[u8]) -> Result<ImageMetrics, Error> {
    if bytes.len() < 30 {
        return Err(Error::Decode {
            format: Format::Webp,
            detail: "WebP header is truncated".to_string(),
        });
    }
    let chunk = &bytes[12..16];
    let (width, height) = if chunk == b"VP8X" {
        let w =
            1 + (u32::from(bytes[24]) | (u32::from(bytes[25]) << 8) | (u32::from(bytes[26]) << 16));
        let h =
            1 + (u32::from(bytes[27]) | (u32::from(bytes[28]) << 8) | (u32::from(bytes[29]) << 16));
        (w, h)
    } else if chunk == b"VP8 " {
        let w = u32::from(le_u16(bytes, 26).unwrap_or(0) & 0x3fff);
        let h = u32::from(le_u16(bytes, 28).unwrap_or(0) & 0x3fff);
        (w, h)
    } else if chunk == b"VP8L" {
        if bytes[20] != 0x2f || bytes.len() < 25 {
            return Err(Error::Decode {
                format: Format::Webp,
                detail: "invalid WebP VP8L header".to_string(),
            });
        }
        let bits = u32::from_le_bytes(bytes[21..25].try_into().unwrap());
        let w = 1 + (bits & 0x3fff);
        let h = 1 + ((bits >> 14) & 0x3fff);
        (w, h)
    } else {
        return Err(Error::Decode {
            format: Format::Webp,
            detail: format!("unsupported WebP chunk {}", String::from_utf8_lossy(chunk)),
        });
    };
    if width == 0 || height == 0 {
        return Err(Error::Decode {
            format: Format::Webp,
            detail: "WebP dimensions are zero".to_string(),
        });
    }
    Ok(ImageMetrics {
        format: Format::Webp,
        width,
        height,
        dpi_x: None,
        dpi_y: None,
        orientation: 1,
    })
}

struct ExifInfo {
    dpi_x: Option<f64>,
    dpi_y: Option<f64>,
    orientation: u8,
}

fn measure_jpeg(bytes: &[u8]) -> Result<ImageMetrics, Error> {
    let mut position = 2usize;
    let mut width = 0u32;
    let mut height = 0u32;
    let mut jfif: Option<(Option<f64>, Option<f64>)> = None;
    let mut exif: Option<ExifInfo> = None;
    while position + 2 <= bytes.len() {
        if bytes[position] != 0xFF {
            position += 1;
            continue;
        }
        let mut marker = bytes[position + 1];
        position += 2;
        while marker == 0xFF && position < bytes.len() {
            marker = bytes[position];
            position += 1;
        }
        if marker == 0xD8 || marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            continue;
        }
        if marker == 0xD9 || marker == 0xDA {
            break;
        }
        if position + 2 > bytes.len() {
            break;
        }
        let length = usize::from(u16::from_be_bytes([bytes[position], bytes[position + 1]]));
        if length < 2 || position + length > bytes.len() {
            break;
        }
        let data = &bytes[position + 2..position + length];
        if matches!(marker, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF) {
            if data.len() >= 5 {
                height = u32::from(u16::from_be_bytes([data[1], data[2]]));
                width = u32::from(u16::from_be_bytes([data[3], data[4]]));
            }
        } else if marker == 0xE0 && data.starts_with(b"JFIF\0") && data.len() >= 12 {
            let units = data[7];
            let density_x = f64::from(u16::from_be_bytes([data[8], data[9]]));
            let density_y = f64::from(u16::from_be_bytes([data[10], data[11]]));
            let (dx, dy) = match units {
                1 => (Some(density_x), Some(density_y)),
                2 => (Some(density_x * 2.54), Some(density_y * 2.54)),
                _ => (None, None),
            };
            jfif = Some((dx, dy));
        } else if marker == 0xE1 && data.starts_with(b"Exif\0\0") && data.len() > 14 {
            exif = parse_tiff_metadata(&data[6..]);
        }
        position += length;
    }
    if width == 0 || height == 0 {
        return Err(Error::Decode {
            format: Format::Jpeg,
            detail: "JPEG has no readable SOF frame header".to_string(),
        });
    }
    let exif_dpi_x = exif.as_ref().and_then(|info| info.dpi_x.or(info.dpi_y));
    let exif_dpi_y = exif.as_ref().and_then(|info| info.dpi_y.or(info.dpi_x));
    let (jfif_x, jfif_y) = jfif.unwrap_or((None, None));
    Ok(ImageMetrics {
        format: Format::Jpeg,
        width,
        height,
        dpi_x: jfif_x.or(exif_dpi_x),
        dpi_y: jfif_y.or(exif_dpi_y),
        orientation: exif.as_ref().map(|info| info.orientation).unwrap_or(1),
    })
}

fn measure_tiff(bytes: &[u8]) -> Result<ImageMetrics, Error> {
    if bytes.starts_with(b"II+\0") || bytes.starts_with(b"MM\0+") {
        return Err(Error::Image {
            detail: "BigTIFF headers are not supported by image_metrics".to_string(),
        });
    }
    let Some((width, height, exif)) = parse_tiff_dimensions(bytes) else {
        return Err(Error::Decode {
            format: Format::Tiff,
            detail: "TIFF IFD0 has no readable ImageWidth/ImageLength".to_string(),
        });
    };
    if width == 0 || height == 0 {
        return Err(Error::Decode {
            format: Format::Tiff,
            detail: "TIFF dimensions are zero".to_string(),
        });
    }
    Ok(ImageMetrics {
        format: Format::Tiff,
        width,
        height,
        dpi_x: exif.dpi_x,
        dpi_y: exif.dpi_y,
        orientation: exif.orientation,
    })
}

fn measure_qoi(bytes: &[u8]) -> Result<ImageMetrics, Error> {
    if bytes.len() < 14 {
        return Err(Error::Decode {
            format: Format::Qoi,
            detail: "QOI header is truncated".to_string(),
        });
    }
    let width = be_u32(bytes, 4).unwrap_or(0);
    let height = be_u32(bytes, 8).unwrap_or(0);
    if width == 0 || height == 0 {
        return Err(Error::Decode {
            format: Format::Qoi,
            detail: "QOI dimensions are zero".to_string(),
        });
    }
    Ok(ImageMetrics {
        format: Format::Qoi,
        width,
        height,
        dpi_x: None,
        dpi_y: None,
        orientation: 1,
    })
}

fn measure_dds(bytes: &[u8]) -> Result<ImageMetrics, Error> {
    if bytes.len() < 20 {
        return Err(Error::Decode {
            format: Format::Dds,
            detail: "DDS header is truncated".to_string(),
        });
    }
    let height = le_u32(bytes, 12).unwrap_or(0);
    let width = le_u32(bytes, 16).unwrap_or(0);
    if width == 0 || height == 0 {
        return Err(Error::Decode {
            format: Format::Dds,
            detail: "DDS dimensions are zero".to_string(),
        });
    }
    Ok(ImageMetrics {
        format: Format::Dds,
        width,
        height,
        dpi_x: None,
        dpi_y: None,
        orientation: 1,
    })
}

fn measure_psd(bytes: &[u8]) -> Result<ImageMetrics, Error> {
    if bytes.len() < 22 {
        return Err(Error::Decode {
            format: Format::Psd,
            detail: "PSD header is truncated".to_string(),
        });
    }
    let height = be_u32(bytes, 14).unwrap_or(0);
    let width = be_u32(bytes, 18).unwrap_or(0);
    if width == 0 || height == 0 {
        return Err(Error::Decode {
            format: Format::Psd,
            detail: "PSD dimensions are zero".to_string(),
        });
    }
    Ok(ImageMetrics {
        format: Format::Psd,
        width,
        height,
        dpi_x: None,
        dpi_y: None,
        orientation: 1,
    })
}

fn measure_pnm(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut position = 0usize;
    let magic = next_pnm_token(bytes, &mut position)?;
    if magic == b"P7" {
        let mut width = None;
        let mut height = None;
        while position < bytes.len() {
            let line_start = position;
            while position < bytes.len() && bytes[position] != b'\n' {
                position += 1;
            }
            let line = std::str::from_utf8(&bytes[line_start..position])
                .ok()?
                .trim();
            if position < bytes.len() {
                position += 1;
            }
            if let Some(value) = line.strip_prefix("WIDTH ") {
                width = value.trim().parse::<u32>().ok();
            } else if let Some(value) = line.strip_prefix("HEIGHT ") {
                height = value.trim().parse::<u32>().ok();
            } else if line == "ENDHDR" {
                break;
            }
        }
        let width = width?;
        let height = height?;
        if width == 0 || height == 0 {
            return None;
        }
        return Some((width, height));
    }
    if !matches!(
        magic.as_slice(),
        b"P1" | b"P2" | b"P3" | b"P4" | b"P5" | b"P6"
    ) {
        return None;
    }
    let width = std::str::from_utf8(&next_pnm_token(bytes, &mut position)?)
        .ok()?
        .parse::<u32>()
        .ok()?;
    let height = std::str::from_utf8(&next_pnm_token(bytes, &mut position)?)
        .ok()?
        .parse::<u32>()
        .ok()?;
    if width == 0 || height == 0 {
        return None;
    }
    Some((width, height))
}

fn next_pnm_token(bytes: &[u8], position: &mut usize) -> Option<Vec<u8>> {
    loop {
        while *position < bytes.len() && bytes[*position].is_ascii_whitespace() {
            *position += 1;
        }
        if *position >= bytes.len() {
            return None;
        }
        if bytes[*position] == b'#' {
            while *position < bytes.len() && bytes[*position] != b'\n' {
                *position += 1;
            }
            continue;
        }
        break;
    }
    let start = *position;
    while *position < bytes.len() && !bytes[*position].is_ascii_whitespace() {
        *position += 1;
    }
    Some(bytes[start..*position].to_vec())
}

fn measure_svg(bytes: &[u8]) -> Result<ImageMetrics, Error> {
    let text = std::str::from_utf8(bytes).map_err(|error| Error::Decode {
        format: Format::Svg,
        detail: format!("SVG input is not UTF-8: {error}"),
    })?;
    if !text.contains("<svg") {
        return Err(Error::Image {
            detail: "not an SVG document".to_string(),
        });
    }
    let document = SvgDocument::parse(text).map_err(|error| Error::Decode {
        format: Format::Svg,
        detail: error.to_string(),
    })?;
    let root = document.root.as_ref().ok_or_else(|| Error::Decode {
        format: Format::Svg,
        detail: "SVG document has no root element".to_string(),
    })?;
    if root.local_name() != "svg" {
        return Err(Error::Decode {
            format: Format::Svg,
            detail: "SVG root element is not <svg>".to_string(),
        });
    }
    let view_box = root.attribute("viewBox").and_then(parse_view_box);
    let width = root
        .attribute("width")
        .and_then(svg_length_px)
        .or_else(|| view_box.map(|box_| box_.0));
    let height = root
        .attribute("height")
        .and_then(svg_length_px)
        .or_else(|| view_box.map(|box_| box_.1));
    let (Some(width), Some(height)) = (width, height) else {
        return Err(Error::Decode {
            format: Format::Svg,
            detail: "SVG has no resolvable width/height or viewBox".to_string(),
        });
    };
    Ok(ImageMetrics {
        format: Format::Svg,
        width: width.round().max(1.0) as u32,
        height: height.round().max(1.0) as u32,
        dpi_x: None,
        dpi_y: None,
        orientation: 1,
    })
}

fn parse_view_box(value: &str) -> Option<(f64, f64)> {
    let numbers: Vec<f64> = value
        .split(|character: char| character.is_ascii_whitespace() || character == ',')
        .filter(|part| !part.is_empty())
        .filter_map(|part| part.parse::<f64>().ok())
        .collect();
    if numbers.len() != 4 {
        return None;
    }
    let width = numbers[2];
    let height = numbers[3];
    if width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0 {
        Some((width, height))
    } else {
        None
    }
}

fn svg_length_px(value: &str) -> Option<f64> {
    let trimmed = value.trim();
    let number_end = trimmed
        .char_indices()
        .find(|(_, character)| {
            !character.is_ascii_digit()
                && *character != '.'
                && *character != '+'
                && *character != '-'
                && *character != 'e'
                && *character != 'E'
        })
        .map(|(index, _)| index)
        .unwrap_or(trimmed.len());
    let number = trimmed[..number_end].parse::<f64>().ok()?;
    if !number.is_finite() || number <= 0.0 {
        return None;
    }
    let unit = trimmed[number_end..].trim().to_ascii_lowercase();
    let factor = match unit.as_str() {
        "" | "px" => 1.0,
        "in" => 96.0,
        "cm" => 96.0 / 2.54,
        "mm" => 96.0 / 25.4,
        "pt" => 96.0 / 72.0,
        "pc" => 16.0,
        _ => return None,
    };
    Some(number * factor)
}

fn parse_tiff_dimensions(tiff: &[u8]) -> Option<(u32, u32, ExifInfo)> {
    if tiff.len() < 8 {
        return None;
    }
    let little = match &tiff[..2] {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let read_u16 = |offset: usize| -> Option<u16> {
        let bytes = tiff.get(offset..offset + 2)?;
        Some(if little {
            u16::from_le_bytes(bytes.try_into().unwrap())
        } else {
            u16::from_be_bytes(bytes.try_into().unwrap())
        })
    };
    let read_u32 = |offset: usize| -> Option<u32> {
        let bytes = tiff.get(offset..offset + 4)?;
        Some(if little {
            u32::from_le_bytes(bytes.try_into().unwrap())
        } else {
            u32::from_be_bytes(bytes.try_into().unwrap())
        })
    };
    let magic = read_u16(2)?;
    if magic != 42 {
        return None;
    }
    let ifd = read_u32(4)? as usize;
    let count = read_u16(ifd)? as usize;
    let mut width = None;
    let mut height = None;
    let mut orientation = 1u8;
    let mut x_resolution = None;
    let mut y_resolution = None;
    let mut resolution_unit = 2u16;
    for index in 0..count {
        let entry = ifd + 2 + index * 12;
        if entry + 12 > tiff.len() {
            break;
        }
        let tag = read_u16(entry)?;
        let field_type = read_u16(entry + 2)?;
        let count = read_u32(entry + 4)?;
        let inline_u32 = || -> Option<u32> {
            if field_type == 3 {
                Some(u32::from(read_u16(entry + 8)?))
            } else {
                read_u32(entry + 8)
            }
        };
        let rational = |offset: usize| -> Option<f64> {
            let numerator = read_u32(offset)? as f64;
            let denominator = read_u32(offset + 4)? as f64;
            if denominator == 0.0 {
                None
            } else {
                Some(numerator / denominator)
            }
        };
        match tag {
            256 => {
                if count == 1 {
                    width = inline_u32();
                }
            }
            257 => {
                if count == 1 {
                    height = inline_u32();
                }
            }
            274 => {
                if field_type == 3 && count == 1 {
                    if let Some(value) = read_u16(entry + 8) {
                        if (1..=8).contains(&value) {
                            orientation = value as u8;
                        }
                    }
                }
            }
            282 => {
                if field_type == 5 && count == 1 {
                    if let Some(offset) = read_u32(entry + 8) {
                        x_resolution = rational(offset as usize);
                    }
                }
            }
            283 => {
                if field_type == 5 && count == 1 {
                    if let Some(offset) = read_u32(entry + 8) {
                        y_resolution = rational(offset as usize);
                    }
                }
            }
            296 if field_type == 3 && count == 1 => {
                if let Some(value) = read_u16(entry + 8) {
                    resolution_unit = value;
                }
            }
            _ => {}
        }
    }
    let factor = match resolution_unit {
        2 => Some(1.0),
        3 => Some(2.54),
        _ => None,
    };
    let scale = |value: Option<f64>| value.and_then(|dpi| factor.map(|factor| dpi * factor));
    let dpi_x = scale(x_resolution);
    let dpi_y = scale(y_resolution);
    let (width, height) = (width?, height?);
    Some((
        width,
        height,
        ExifInfo {
            dpi_x: dpi_x.or(dpi_y),
            dpi_y: dpi_y.or(dpi_x),
            orientation,
        },
    ))
}

fn parse_tiff_metadata(tiff: &[u8]) -> Option<ExifInfo> {
    parse_tiff_dimensions(tiff)
        .map(|(_, _, info)| info)
        .or_else(|| {
            // Some EXIF blocks have no dimension tags; parse IFD0 directly
            // for resolution and orientation.
            let little = match tiff.get(..2)? {
                b"II" => true,
                b"MM" => false,
                _ => return None,
            };
            let read_u16 = |offset: usize| -> Option<u16> {
                let bytes = tiff.get(offset..offset + 2)?;
                Some(if little {
                    u16::from_le_bytes(bytes.try_into().unwrap())
                } else {
                    u16::from_be_bytes(bytes.try_into().unwrap())
                })
            };
            let read_u32 = |offset: usize| -> Option<u32> {
                let bytes = tiff.get(offset..offset + 4)?;
                Some(if little {
                    u32::from_le_bytes(bytes.try_into().unwrap())
                } else {
                    u32::from_be_bytes(bytes.try_into().unwrap())
                })
            };
            if read_u16(2)? != 42 {
                return None;
            }
            let ifd = read_u32(4)? as usize;
            let count = read_u16(ifd)? as usize;
            let mut orientation = 1u8;
            let mut x_resolution = None;
            let mut y_resolution = None;
            let mut resolution_unit = 2u16;
            for index in 0..count {
                let entry = ifd + 2 + index * 12;
                if entry + 12 > tiff.len() {
                    break;
                }
                let tag = read_u16(entry)?;
                let field_type = read_u16(entry + 2)?;
                let count = read_u32(entry + 4)?;
                match tag {
                    274 => {
                        if field_type == 3 && count == 1 {
                            if let Some(value) = read_u16(entry + 8) {
                                if (1..=8).contains(&value) {
                                    orientation = value as u8;
                                }
                            }
                        }
                    }
                    282 | 283 => {
                        if field_type == 5 && count == 1 {
                            if let Some(offset) = read_u32(entry + 8) {
                                let numerator = read_u32(offset as usize)? as f64;
                                let denominator = read_u32(offset as usize + 4)? as f64;
                                if denominator != 0.0 {
                                    if tag == 282 {
                                        x_resolution = Some(numerator / denominator);
                                    } else {
                                        y_resolution = Some(numerator / denominator);
                                    }
                                }
                            }
                        }
                    }
                    296 if field_type == 3 && count == 1 => {
                        if let Some(value) = read_u16(entry + 8) {
                            resolution_unit = value;
                        }
                    }
                    _ => {}
                }
            }
            let factor = match resolution_unit {
                2 => Some(1.0),
                3 => Some(2.54),
                _ => None,
            };
            let scale =
                |value: Option<f64>| value.and_then(|dpi| factor.map(|factor| dpi * factor));
            let dpi_x = scale(x_resolution);
            let dpi_y = scale(y_resolution);
            Some(ExifInfo {
                dpi_x: dpi_x.or(dpi_y),
                dpi_y: dpi_y.or(dpi_x),
                orientation,
            })
        })
}

fn be_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    bytes
        .get(offset..offset + 4)
        .map(|value| u32::from_be_bytes(value.try_into().unwrap()))
}

fn le_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    bytes
        .get(offset..offset + 2)
        .map(|value| u16::from_le_bytes(value.try_into().unwrap()))
}

fn le_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    bytes
        .get(offset..offset + 4)
        .map(|value| u32::from_le_bytes(value.try_into().unwrap()))
}
