//! The hub's conformance entry point: claricle::conform composes the
//! folded Rust conformance lenses (eikogram_pdf::conform,
//! eikogram_cgm::conform, eikogram_ps::conform, eikogram_svg::conform) and
//! returns diagnostics-v1 lens_core reports.

use claricle::lens_core::{Location, Report};
use claricle::{conform, Error, Format};
use eikogram_pdf::model::{Document, Object, Value};
use eikogram_pdf::writer::{self, Conformance, PdfA4Level};

fn minimal_pdf_document() -> Document {
    let mut document = Document {
        version: Some("1.7".to_string()),
        ..Document::default()
    };
    document.insert(Object::indirect(
        Value::Dictionary(vec![
            (Value::name(b"Type"), Value::name(b"Catalog")),
            (Value::name(b"Pages"), Value::Reference { oid: 2, gen: 0 }),
        ]),
        1,
        0,
    ));
    document.insert(Object::indirect(
        Value::Dictionary(vec![
            (Value::name(b"Type"), Value::name(b"Pages")),
            (
                Value::name(b"Kids"),
                Value::Array(vec![Value::Reference { oid: 3, gen: 0 }]),
            ),
            (Value::name(b"Count"), Value::Integer(1)),
        ]),
        2,
        0,
    ));
    document.insert(Object::indirect(
        Value::Dictionary(vec![
            (Value::name(b"Type"), Value::name(b"Page")),
            (Value::name(b"Parent"), Value::Reference { oid: 2, gen: 0 }),
            (
                Value::name(b"MediaBox"),
                Value::Array(vec![
                    Value::Integer(0),
                    Value::Integer(0),
                    Value::Integer(612),
                    Value::Integer(792),
                ]),
            ),
            (Value::name(b"Resources"), Value::Dictionary(vec![])),
        ]),
        3,
        0,
    ));
    document.trailer = Some(Value::Dictionary(vec![(
        Value::name(b"Root"),
        Value::Reference { oid: 1, gen: 0 },
    )]));
    document
}

fn plain_pdf() -> Vec<u8> {
    eikogram_pdf::to_bytes(&minimal_pdf_document())
}

fn conforming_pdfa4() -> Vec<u8> {
    writer::write_conforming(
        &minimal_pdf_document(),
        Conformance {
            pdfa4: Some(PdfA4Level::Basic),
            ..Conformance::default()
        },
    )
    .expect("write_conforming succeeds")
}

// ---- CGM fixtures ------------------------------------------------------

fn short(class: u8, id: u8, params: &[u8]) -> Vec<u8> {
    if params.len() > 30 {
        let header = ((u16::from(class)) << 12) | ((u16::from(id) & 0x7F) << 5) | 31u16;
        let mut out = header.to_be_bytes().to_vec();
        let chunks: Vec<&[u8]> = params.chunks(0x7FFF).collect();
        for (index, chunk) in chunks.iter().enumerate() {
            let mut word = chunk.len() as u16 & 0x7FFF;
            if index + 1 < chunks.len() {
                word |= 0x8000;
            }
            out.extend_from_slice(&word.to_be_bytes());
            out.extend_from_slice(chunk);
            if chunk.len() % 2 == 1 {
                out.push(0);
            }
        }
        return out;
    }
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

fn string(value: &str) -> Vec<u8> {
    let mut out = vec![value.len() as u8];
    out.extend_from_slice(value.as_bytes());
    out
}

fn fixed16_16(value: f64) -> Vec<u8> {
    ((value * 65536.0).round() as i32).to_be_bytes().to_vec()
}

fn webcgm_prefix(description: &str) -> Vec<u8> {
    cat(&[
        short(0, 1, &string("webcgm")),
        short(1, 1, &i16s(&[1])),
        short(1, 2, &string(description)),
        short(1, 15, &string("DRAWINGPLUS")),
        short(1, 12, &i16s(&[1])),
        short(0, 3, &string("P")),
        short(2, 1, &cat(&[i16s(&[1]), fixed16_16(1.0)])),
        short(2, 6, &i16s(&[0, 0, 100, 100])),
        short(0, 4, &[]),
    ])
}

fn webcgm_suffix() -> Vec<u8> {
    cat(&[short(0, 5, &[]), short(0, 2, &[])])
}

fn valid_webcgm() -> Vec<u8> {
    cat(&[
        webcgm_prefix("ProfileId:WebCGM ProfileEd:2.1 ColourClass:colour"),
        short(2, 2, &i16s(&[1])),
        short(5, 4, &[255, 0, 0]),
        short(4, 1, &i16s(&[1, 1, 10, 10])),
        webcgm_suffix(),
    ])
}

fn webcgm_missing_profile_id() -> Vec<u8> {
    cat(&[
        webcgm_prefix("ProfileEd:2.1 ColourClass:colour"),
        short(2, 2, &i16s(&[1])),
        short(5, 4, &[255, 0, 0]),
        short(4, 1, &i16s(&[1, 1, 10, 10])),
        webcgm_suffix(),
    ])
}

// ---- PDF ---------------------------------------------------------------

#[test]
fn pdf_conform_returns_a_diagnostics_v1_report() {
    let report = conform(&plain_pdf(), Format::Pdf, Some("pdfa4")).expect("lens runs");
    assert!(!report.is_valid());
    assert_eq!(report.producer.name, "eikogram-pdf");
    assert_eq!(report.profile.id, "pdf-a-4");
    let kinds: Vec<&str> = report
        .diagnostics()
        .iter()
        .map(|diagnostic| diagnostic.code.as_str())
        .collect();
    assert!(kinds.contains(&"PDFA4-001"), "{kinds:?}");
    assert!(kinds.contains(&"PDFA4-004"), "{kinds:?}");
    assert_eq!(report.summary.errors, report.diagnostics().len());
    let metadata = report
        .diagnostics()
        .iter()
        .find(|diagnostic| diagnostic.code == "PDFA4-004")
        .expect("missing metadata diagnostic");
    assert_eq!(metadata.requirement_id, "pdf.PDFA4-004");
    assert_eq!(
        metadata.citations[0].uri,
        "https://www.iso.org/obp/ui/#iso:std:iso:19005"
    );

    let parsed = Report::from_json(&report.to_json()).expect("report round-trips");
    assert_eq!(parsed, report);
}

#[test]
fn pdf_conform_validates_a_conforming_pdfa4() {
    let bytes = conforming_pdfa4();
    let report = conform(&bytes, Format::Pdf, Some("pdfa4")).expect("lens runs");
    assert!(report.is_valid(), "{report:?}");
    assert!(report.diagnostics().is_empty());

    let ua2 = conform(&bytes, Format::Pdf, Some("pdfua2")).expect("lens runs");
    assert!(!ua2.is_valid());
    assert_eq!(ua2.profile.id, "pdf-ua-2");
    assert!(ua2
        .diagnostics()
        .iter()
        .any(|diagnostic| diagnostic.code == "PDFUA2-002"));
}

#[test]
fn pdf_conform_without_a_profile_runs_the_structural_lens() {
    let report = conform(&plain_pdf(), Format::Pdf, None).expect("structural lens runs");
    assert!(report.is_valid());
    assert_eq!(report.profile.id, "structural");
    assert!(report.diagnostics().is_empty());
}

#[test]
fn pdf_profiles_accept_the_report_id_alias() {
    let bytes = plain_pdf();
    let by_name = conform(&bytes, Format::Pdf, Some("pdfa4")).expect("name resolves");
    let by_id = conform(&bytes, Format::Pdf, Some("pdf-a-4")).expect("id resolves");
    assert_eq!(by_name, by_id);
}

// ---- CGM ---------------------------------------------------------------

#[test]
fn cgm_conform_returns_a_webcgm_21_diagnostics_v1_report() {
    let report = conform(&valid_webcgm(), Format::Cgm, None).expect("lens runs");
    assert!(report.is_valid(), "{report:?}");
    assert_eq!(report.producer.name, "eikogram-cgm");
    assert_eq!(report.profile.id, "webcgm-2.1");
    assert!(report.diagnostics().is_empty());

    let failing = conform(&webcgm_missing_profile_id(), Format::Cgm, None).expect("lens runs");
    assert!(!failing.is_valid());
    let diagnostic = failing
        .diagnostics()
        .iter()
        .find(|diagnostic| diagnostic.code == "missing_profile_id")
        .expect("missing_profile_id diagnostic");
    assert_eq!(diagnostic.requirement_id, "webcgm.missing_profile_id");
    let Some(Location::Binary(location)) = &diagnostic.location else {
        panic!("missing binary location: {diagnostic:?}");
    };
    assert!(location.byte_offset.is_some());
    assert_eq!(
        Report::from_json(&failing.to_json()).expect("report round-trips"),
        failing
    );
}

#[test]
fn cgm_profile_accepts_the_name_and_the_report_id() {
    let bytes = valid_webcgm();
    let default = conform(&bytes, Format::Cgm, None).expect("default runs");
    assert_eq!(
        default,
        conform(&bytes, Format::Cgm, Some("webcgm21")).expect("name runs")
    );
    assert_eq!(
        default,
        conform(&bytes, Format::Cgm, Some("webcgm-2.1")).expect("id runs")
    );
}

// ---- PostScript --------------------------------------------------------

/// A faithful 100x100 PostScript page: a red-filled rectangle path. No
/// `%%LanguageLevel` header, so the lens defaults to Level 3.
const SIMPLE_PS: &[u8] = b"%!PS-Adobe-3.0\n\
%%BoundingBox: 0 0 100 100\n\
0.8 0 0 setrgbcolor\n\
newpath 10 20 moveto 40 20 lineto 40 50 lineto 10 50 lineto closepath fill\n\
showpage\n";

/// A PostScript program using the Level 3 `shfill` operator.
const LEVEL3_PS: &[u8] = b"%!PS-Adobe-3.0\n0 0 moveto shfill\n";

/// A DOS/Windows binary-preview EPS container carrying `program` at the
/// declared offset and length, with trailing bytes outside the program.
fn binary_eps(program: &[u8]) -> Vec<u8> {
    let mut eps = vec![0; 30];
    eps[..4].copy_from_slice(b"\xC5\xD0\xD3\xC6");
    eps[4..8].copy_from_slice(&30u32.to_le_bytes());
    eps[8..12].copy_from_slice(&(program.len() as u32).to_le_bytes());
    eps.extend_from_slice(program);
    eps.extend_from_slice(b"\xff\xfe");
    eps
}

#[test]
fn postscript_conform_returns_a_diagnostics_v1_report() {
    let report = conform(SIMPLE_PS, Format::Ps, None).expect("lens runs");
    assert!(report.is_valid(), "{report:?}");
    assert_eq!(report.producer.name, "eikogram-ps");
    assert_eq!(report.profile.id, "postscript-level-3");
    assert!(report.diagnostics().is_empty());
    let parsed = Report::from_json(&report.to_json()).expect("report round-trips");
    assert_eq!(parsed, report);

    for (profile, id) in [
        ("postscript-level-1", "postscript-level-1"),
        ("postscript-level-2", "postscript-level-2"),
        ("postscript-level-3", "postscript-level-3"),
    ] {
        let report = conform(SIMPLE_PS, Format::Ps, Some(profile)).expect("lens runs");
        assert!(report.is_valid(), "{profile}: {report:?}");
        assert_eq!(report.profile.id, id);
    }
}

#[test]
fn postscript_conform_flags_operators_above_the_target_level() {
    let report = conform(LEVEL3_PS, Format::Ps, Some("postscript-level-1")).expect("lens runs");
    assert!(!report.is_valid());
    assert_eq!(report.profile.id, "postscript-level-1");
    let diagnostic = report.diagnostics().first().expect("one finding");
    assert_eq!(diagnostic.code, "level");
    assert_eq!(
        diagnostic.requirement_id,
        "postscript.level.operator-available"
    );
    assert_eq!(
        diagnostic.message,
        "shfill is Level 3; this program targets Level 1"
    );
    assert!(diagnostic.citations[0].uri.starts_with("https://"));

    // At Level 3 the same operator is allowed.
    let level3 = conform(LEVEL3_PS, Format::Ps, Some("postscript-level-3")).expect("lens runs");
    assert!(level3.is_valid(), "{level3:?}");
}

#[test]
fn postscript_conform_defaults_from_the_language_level_header() {
    let source = b"%!PS-Adobe-3.0\n%%LanguageLevel: 2\n0 0 moveto shfill\n";
    let report = conform(source, Format::Ps, None).expect("lens runs");
    assert!(!report.is_valid());
    assert_eq!(report.profile.id, "postscript-level-2");
    let diagnostic = report.diagnostics().first().expect("one finding");
    assert_eq!(
        diagnostic.requirement_id,
        "postscript.level.operator-available"
    );

    // An explicit profile overrides the document header.
    let level3 = conform(source, Format::Ps, Some("postscript-level-3")).expect("lens runs");
    assert!(level3.is_valid(), "{level3:?}");
    assert_eq!(level3.profile.id, "postscript-level-3");
}

#[test]
fn postscript_grammar_failures_are_report_diagnostics() {
    let report = conform(b")", Format::Ps, None).expect("the lens runs on malformed source");
    assert!(!report.is_valid());
    assert_eq!(report.profile.id, "postscript-level-3");
    let diagnostic = report.diagnostics().first().expect("one grammar finding");
    assert_eq!(diagnostic.code, "grammar");
    assert_eq!(diagnostic.requirement_id, "postscript.grammar.syntax");

    // A grammar failure keeps an explicit valid level and does not consult
    // the source header.
    let report = conform(b")", Format::Ps, Some("postscript-level-1")).expect("the lens runs");
    assert_eq!(report.profile.id, "postscript-level-1");
    assert_eq!(report.diagnostics().len(), 1);
}

#[test]
fn postscript_conform_accepts_eps_and_binary_eps_programs() {
    let eps = b"%!PS-Adobe-3.0 EPSF-3.0\n%%BoundingBox: 0 0 100 100\nnewpath 10 20 moveto 40 50 lineto stroke\nshowpage\n";
    let report = conform(eps, Format::Ps, None).expect("lens runs on EPS");
    assert!(report.is_valid(), "{report:?}");

    let wrapped = binary_eps(SIMPLE_PS);
    let report =
        conform(&wrapped, Format::Ps, Some("postscript-level-1")).expect("lens runs on binary EPS");
    assert!(report.is_valid(), "{report:?}");
    assert_eq!(report.profile.id, "postscript-level-1");

    // A binary EPS wrapper whose declared range runs outside the file is a
    // decode failure, like a conversion of the same bytes.
    let error =
        conform(&wrapped[..8], Format::Ps, None).expect_err("truncated wrapper cannot decode");
    assert!(matches!(
        error,
        Error::Decode {
            format: Format::Ps,
            ..
        }
    ));
}

// ---- SVG ---------------------------------------------------------------

/// A clean static SVG: one red-filled rectangle in the SVG namespace.
const CLEAN_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\" \
viewBox=\"0 0 10 10\"><rect width=\"10\" height=\"10\" fill=\"#ff0000\"/></svg>";

/// An SVG carrying a `script` element.
const SCRIPT_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\">\
<script>alert(1)</script></svg>";

/// An SVG carrying the `onload` script event-handler attribute.
const ONLOAD_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\" \
onload=\"alert(1)\"><rect width=\"10\" height=\"10\"/></svg>";

/// An SVG carrying the `onclick` interaction event-handler attribute.
const ONCLICK_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\" \
onclick=\"alert(1)\"><rect width=\"10\" height=\"10\"/></svg>";

/// An SVG referencing a network image through `href`.
const EXTERNAL_HREF_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" \
height=\"10\"><image href=\"https://example.com/pixel.png\" width=\"10\" height=\"10\"/></svg>";

#[test]
fn svg_conform_returns_a_diagnostics_v1_report() {
    let report = conform(CLEAN_SVG.as_bytes(), Format::Svg, None).expect("lens runs");
    assert!(report.is_valid(), "{report:?}");
    assert_eq!(report.producer.name, "eikogram-svg");
    assert_eq!(report.profile.id, "svg_2_secure_static");
    assert!(report.diagnostics().is_empty());
    let parsed = Report::from_json(&report.to_json()).expect("report round-trips");
    assert_eq!(parsed, report);
}

#[test]
fn svg_profiles_accept_the_alias_and_default_to_the_primary_profile() {
    let bytes = CLEAN_SVG.as_bytes();
    let default = conform(bytes, Format::Svg, None).expect("default profile runs");
    assert_eq!(
        default,
        conform(bytes, Format::Svg, Some("svg_2_secure_static")).expect("id resolves")
    );
    assert_eq!(
        default,
        conform(bytes, Format::Svg, Some("svg-secure-static")).expect("alias resolves")
    );
}

#[test]
fn svg_conform_flags_script_elements_and_event_handlers() {
    let report = conform(SCRIPT_SVG.as_bytes(), Format::Svg, None).expect("lens runs");
    assert!(!report.is_valid());
    let diagnostic = report.diagnostics().first().expect("one finding");
    assert_eq!(diagnostic.requirement_id, "svg2.secure_static.script");
    assert_eq!(diagnostic.code, "validation");
    assert!(
        diagnostic
            .message
            .contains("element 'script' is not allowed"),
        "{}",
        diagnostic.message
    );

    let report = conform(ONLOAD_SVG.as_bytes(), Format::Svg, None).expect("lens runs");
    assert!(!report.is_valid());
    let diagnostic = report.diagnostics().first().expect("one finding");
    assert_eq!(diagnostic.requirement_id, "svg2.secure_static.script");
    assert_eq!(
        diagnostic
            .context
            .get("attribute")
            .and_then(|value| value.as_str()),
        Some("onload")
    );

    let report = conform(ONCLICK_SVG.as_bytes(), Format::Svg, None).expect("lens runs");
    assert!(!report.is_valid());
    let diagnostic = report.diagnostics().first().expect("one finding");
    assert_eq!(diagnostic.requirement_id, "svg2.secure_static.interaction");
    assert_eq!(
        diagnostic
            .context
            .get("attribute")
            .and_then(|value| value.as_str()),
        Some("onclick")
    );
}

#[test]
fn svg_conform_flags_external_references() {
    let report = conform(EXTERNAL_HREF_SVG.as_bytes(), Format::Svg, None).expect("lens runs");
    assert!(!report.is_valid());
    let diagnostic = report.diagnostics().first().expect("one finding");
    assert_eq!(
        diagnostic.requirement_id,
        "svg2.secure_static.external_reference"
    );
    assert_eq!(diagnostic.code, "reference_violation");
    assert_eq!(
        diagnostic
            .context
            .get("reference_type")
            .and_then(|value| value.as_str()),
        Some("ExternalUrlReference")
    );
    assert!(
        diagnostic.message.contains("https://example.com/pixel.png"),
        "{}",
        diagnostic.message
    );
    let parsed = Report::from_json(&report.to_json()).expect("report round-trips");
    assert_eq!(parsed, report);
}

#[test]
fn svg_conform_rejects_unparseable_input() {
    let malformed = "<svg xmlns=\"http://www.w3.org/2000/svg\"><rect></svg>";
    let error = conform(malformed.as_bytes(), Format::Svg, None)
        .expect_err("malformed XML cannot be validated");
    assert!(matches!(
        error,
        Error::Decode {
            format: Format::Svg,
            ..
        }
    ));
    assert!(error.to_string().starts_with("cannot decode svg input:"));

    let error =
        conform(b"<html/>", Format::Svg, None).expect_err("a non-svg root cannot be validated");
    assert!(matches!(
        error,
        Error::Decode {
            format: Format::Svg,
            ..
        }
    ));
}

// ---- composition errors ------------------------------------------------

#[test]
fn formats_without_a_rust_lens_answer_no_conform_lens() {
    for format in [
        Format::Emf,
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
        Format::Qr,
    ] {
        assert!(!format.has_conform_lens(), "{format}");
        let error = conform(b"anything", format, None).expect_err("no lens, no fake pass");
        assert_eq!(error, Error::NoConformLens { format });
        assert_eq!(
            error.to_string(),
            format!("no Rust conform lens for {format}")
        );
    }
    assert!(Format::Pdf.has_conform_lens());
    assert!(Format::Cgm.has_conform_lens());
    assert!(Format::Ps.has_conform_lens());
    assert!(Format::Svg.has_conform_lens());
}

#[test]
fn unknown_profiles_name_the_known_profiles() {
    let error = conform(&plain_pdf(), Format::Pdf, Some("pdfx")).expect_err("pdfx is not defined");
    assert_eq!(
        error,
        Error::UnknownProfile {
            format: Format::Pdf,
            profile: "pdfx".to_string()
        }
    );
    let message = error.to_string();
    assert!(
        message.contains("unknown profile `pdfx` for pdf"),
        "{message}"
    );
    assert!(
        message.contains("known profiles: pdfa4, pdfua2, wtpdf"),
        "{message}"
    );

    let error = conform(&valid_webcgm(), Format::Cgm, Some("webcgm20"))
        .expect_err("webcgm20 is not defined");
    assert_eq!(
        error,
        Error::UnknownProfile {
            format: Format::Cgm,
            profile: "webcgm20".to_string()
        }
    );
    let message = error.to_string();
    assert!(
        message.contains("unknown profile `webcgm20` for cgm"),
        "{message}"
    );
    assert!(message.contains("known profiles: webcgm21"), "{message}");

    let error = conform(SIMPLE_PS, Format::Ps, Some("postscript-level-4"))
        .expect_err("postscript-level-4 is not defined");
    assert_eq!(
        error,
        Error::UnknownProfile {
            format: Format::Ps,
            profile: "postscript-level-4".to_string()
        }
    );
    let message = error.to_string();
    assert!(
        message.contains("unknown profile `postscript-level-4` for ps"),
        "{message}"
    );
    assert!(
        message
            .contains("known profiles: postscript-level-1, postscript-level-2, postscript-level-3"),
        "{message}"
    );

    let error = conform(CLEAN_SVG.as_bytes(), Format::Svg, Some("svg3-secure"))
        .expect_err("svg3-secure is not defined");
    assert_eq!(
        error,
        Error::UnknownProfile {
            format: Format::Svg,
            profile: "svg3-secure".to_string()
        }
    );
    let message = error.to_string();
    assert!(
        message.contains("unknown profile `svg3-secure` for svg"),
        "{message}"
    );
    assert!(
        message.contains("known profiles: svg_2_secure_static, svg-secure-static"),
        "{message}"
    );
}

#[test]
fn unparseable_input_is_a_decode_error() {
    let error = conform(b"%PDF-2.0\nnot an object at all", Format::Pdf, None)
        .expect_err("malformed PDF cannot be validated");
    assert!(matches!(
        error,
        Error::Decode {
            format: Format::Pdf,
            ..
        }
    ));
    assert!(error.to_string().starts_with("cannot decode pdf input:"));

    let error =
        conform(b"BEGMF", Format::Cgm, None).expect_err("truncated CGM cannot be validated");
    assert!(matches!(
        error,
        Error::Decode {
            format: Format::Cgm,
            ..
        }
    ));
    assert!(error.to_string().starts_with("cannot decode cgm input:"));
}
