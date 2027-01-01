//! The deterministic SVG repair entry point: the well-formedness pre-pass
//! (`svg.illegal_character_removed`, `svg.xml_declaration_position`,
//! `svg.namespace_declaration_added`), the safe Ruby remediation allowlist
//! (`lucid_namespace_fix`, `remove_external_css`, `style_promotion`,
//! `enable_background_removal`, `inkscape_namespace_removal`,
//! `viewbox_generation`), no-op byte identity, malformed input, non-SVG
//! refusal, determinism and the input size bound.

use claricle::{
    repair, Error, Format, RepairFix, RepairOutcome, SvgDocument, REPAIR_MAX_BYTES, SVG_NAMESPACE,
};

const CONFORMANT_SVG: &str = concat!(
    "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\" ",
    "viewBox=\"0 0 10 10\"><rect width=\"10\" height=\"10\"/></svg>"
);

fn codes(outcome: &RepairOutcome) -> Vec<&str> {
    outcome.fixes.iter().map(|fix| fix.code.as_str()).collect()
}

fn text(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).expect("repaired SVG bytes are UTF-8")
}

fn reparsed(bytes: &[u8]) -> SvgDocument {
    SvgDocument::parse(text(bytes)).expect("repaired SVG re-parses")
}

fn elements_named<'a>(document: &'a SvgDocument, name: &str) -> Vec<&'a eikogram_svg::Element> {
    document
        .elements()
        .filter(|element| element.local_name() == name)
        .collect()
}

fn changes_of(fix: &RepairFix) -> &[serde_json::Value] {
    fix.details["changes"]
        .as_array()
        .map(std::vec::Vec::as_slice)
        .unwrap_or(&[])
}

#[test]
fn a_conformant_svg_is_a_no_op_and_returns_the_input_bytes_verbatim() {
    let input = CONFORMANT_SVG.as_bytes();
    let outcome = repair(input, Format::Svg).expect("conformant SVG repairs as a no-op");
    assert!(!outcome.changed);
    assert!(outcome.fixes.is_empty());
    assert_eq!(outcome.bytes, input);
}

#[test]
fn illegal_xml_characters_are_removed_and_reported() {
    let input = format!(
        "<svg xmlns=\"{SVG_NAMESPACE}\" width=\"10\" height=\"20\" viewBox=\"0 0 10 20\">\
<text>a\u{0001}b\u{0002}c\u{0001}d</text></svg>"
    );
    let outcome = repair(input.as_bytes(), Format::Svg).expect("illegal characters are removed");
    assert!(outcome.changed);
    assert_eq!(codes(&outcome), ["svg.illegal_character_removed"]);
    assert_eq!(
        text(&outcome.bytes),
        format!(
            "<svg xmlns=\"{SVG_NAMESPACE}\" width=\"10\" height=\"20\" viewBox=\"0 0 10 20\">\
<text>abcd</text></svg>"
        )
    );
    let fix = &outcome.fixes[0];
    assert_eq!(
        fix.message,
        "Removed 3 character(s) not permitted by XML 1.0"
    );
    assert_eq!(fix.details["count"], 3);
    assert_eq!(
        fix.details["codepoints"],
        serde_json::json!(["U+0001", "U+0002"])
    );
}

#[test]
fn every_illegal_xml_character_range_is_removed_while_tab_lf_cr_survive() {
    let mut input = format!("<svg xmlns=\"{SVG_NAMESPACE}\" viewBox=\"0 0 1 1\"><text>\t\n\r");
    input.push('\u{0000}');
    input.push('\u{0008}');
    input.push('\u{000B}');
    input.push('\u{000C}');
    input.push('\u{000E}');
    input.push('\u{001F}');
    input.push('\u{FFFE}');
    input.push('\u{FFFF}');
    input.push_str("ok</text></svg>");
    let outcome = repair(input.as_bytes(), Format::Svg).expect("illegal ranges are removed");
    assert_eq!(codes(&outcome), ["svg.illegal_character_removed"]);
    let fix: &RepairFix = &outcome.fixes[0];
    assert_eq!(fix.details["count"], 8);
    assert_eq!(
        fix.details["codepoints"],
        serde_json::json!([
            "U+0000", "U+0008", "U+000B", "U+000C", "U+000E", "U+001F", "U+FFFE", "U+FFFF"
        ])
    );
    assert!(text(&outcome.bytes).contains("<text>\t\n\rok</text>"));
}

#[test]
fn leading_whitespace_before_an_xml_declaration_is_removed() {
    let input = concat!(
        "  \n\t<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"20\" ",
        "viewBox=\"0 0 10 20\"><rect width=\"10\" height=\"20\"/></svg>"
    );
    let outcome = repair(input.as_bytes(), Format::Svg).expect("declaration moves to the start");
    assert!(outcome.changed);
    assert_eq!(codes(&outcome), ["svg.xml_declaration_position"]);
    assert!(text(&outcome.bytes).starts_with("<?xml"));
    assert_eq!(
        text(&outcome.bytes),
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"20\" ",
            "viewBox=\"0 0 10 20\"><rect width=\"10\" height=\"20\"/></svg>"
        )
    );
    let fix = &outcome.fixes[0];
    assert_eq!(
        fix.message,
        "Removed 4 leading whitespace character(s) before the XML declaration"
    );
    assert_eq!(fix.details["removed_characters"], 4);
}

#[test]
fn leading_whitespace_without_an_xml_declaration_is_left_alone() {
    let input = format!(" \n{CONFORMANT_SVG}");
    let outcome = repair(input.as_bytes(), Format::Svg).expect("plain leading whitespace parses");
    assert!(!outcome.changed);
    assert!(outcome.fixes.is_empty());
    assert_eq!(outcome.bytes, input.as_bytes());
}

#[test]
fn a_missing_default_namespace_is_added_to_the_root_svg() {
    let input = concat!(
        "<svg width=\"10\" height=\"10\" viewBox=\"0 0 10 10\">",
        "<rect width=\"10\" height=\"10\"/></svg>"
    );
    let outcome = repair(input.as_bytes(), Format::Svg).expect("namespace is added");
    assert!(outcome.changed);
    assert_eq!(codes(&outcome), ["svg.namespace_declaration_added"]);
    assert_eq!(
        text(&outcome.bytes),
        format!(
            "<svg width=\"10\" height=\"10\" viewBox=\"0 0 10 10\" xmlns=\"{SVG_NAMESPACE}\">\
<rect width=\"10\" height=\"10\"/></svg>"
        )
    );
    let fix = &outcome.fixes[0];
    assert_eq!(
        fix.message,
        format!("Added SVG namespace declaration xmlns=\"{SVG_NAMESPACE}\" to the root element")
    );
    assert_eq!(fix.details["attribute"], "xmlns");
    assert_eq!(fix.details["value"], SVG_NAMESPACE);
}

#[test]
fn an_empty_default_namespace_is_filled_with_the_svg_namespace() {
    let input = concat!(
        "<svg xmlns=\"\" width=\"10\" height=\"10\" viewBox=\"0 0 10 10\">",
        "<rect width=\"10\" height=\"10\"/></svg>"
    );
    let outcome = repair(input.as_bytes(), Format::Svg).expect("empty namespace is filled");
    assert_eq!(codes(&outcome), ["svg.namespace_declaration_added"]);
    assert_eq!(
        text(&outcome.bytes),
        format!(
            "<svg xmlns=\"{SVG_NAMESPACE}\" width=\"10\" height=\"10\" viewBox=\"0 0 10 10\">\
<rect width=\"10\" height=\"10\"/></svg>"
        )
    );
    assert_eq!(outcome.fixes[0].details["attribute"], "xmlns");
    assert_eq!(outcome.fixes[0].details["value"], SVG_NAMESPACE);
}

#[test]
fn a_prefixed_svg_root_gets_its_prefixed_namespace_declaration() {
    let input = concat!(
        "<svg:svg width=\"10\" height=\"10\" viewBox=\"0 0 10 10\">",
        "<svg:rect width=\"10\" height=\"10\"/></svg:svg>"
    );
    let outcome = repair(input.as_bytes(), Format::Svg).expect("prefixed namespace is added");
    assert_eq!(codes(&outcome), ["svg.namespace_declaration_added"]);
    assert_eq!(
        text(&outcome.bytes),
        format!(
            "<svg:svg width=\"10\" height=\"10\" viewBox=\"0 0 10 10\" \
xmlns:svg=\"{SVG_NAMESPACE}\"><svg:rect width=\"10\" height=\"10\"/></svg:svg>"
        )
    );
    assert_eq!(outcome.fixes[0].details["attribute"], "xmlns:svg");
    assert_eq!(outcome.fixes[0].details["value"], SVG_NAMESPACE);
}

#[test]
fn an_explicit_non_svg_namespace_is_not_rewritten() {
    let input = concat!(
        "<svg xmlns=\"urn:example:not-svg\" width=\"10\" height=\"10\" ",
        "viewBox=\"0 0 10 10\"><rect width=\"10\" height=\"10\"/></svg>"
    );
    let error =
        repair(input.as_bytes(), Format::Svg).expect_err("wrong namespace is malformed SVG");
    match error {
        Error::Decode { format, detail } => {
            assert_eq!(format, Format::Svg);
            assert!(detail.contains("SVG namespace"), "{detail}");
        }
        other => panic!("expected Decode, got {other:?}"),
    }
}

#[test]
fn a_missing_viewbox_is_generated_from_width_and_height() {
    let input = concat!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"64\" height=\"64\">",
        "<rect width=\"64\" height=\"64\"/></svg>"
    );
    let outcome = repair(input.as_bytes(), Format::Svg).expect("viewBox is generated");
    assert!(outcome.changed);
    assert_eq!(codes(&outcome), ["viewbox_generation"]);
    let output = text(&outcome.bytes);
    assert!(output.contains("viewBox=\"0 0 64 64\""), "{output}");
    let fix = &outcome.fixes[0];
    assert_eq!(
        fix.message,
        "Auto-generate viewBox from width/height per RFC 7996 Section 2.1"
    );
    assert_eq!(fix.details["remediation"], "ViewboxRemediation");
    assert_eq!(
        fix.details["targets"],
        serde_json::json!(["viewbox_required"])
    );
    let changes = fix.details["changes"]
        .as_array()
        .expect("changes is an array");
    assert_eq!(changes.len(), 2);
    assert_eq!(changes[0]["type"], "attribute_added");
    assert_eq!(changes[0]["node"], "svg");
    assert_eq!(
        changes[0]["message"],
        "The attribute viewBox is required on the root svg element"
    );
    assert_eq!(changes[1]["type"], "attribute_added");
    assert_eq!(changes[1]["node"], "svg");
    assert_eq!(
        changes[1]["message"],
        "Trying to put in the attribute with value '0 0 64 64'"
    );
    assert!(!fix.details.to_string().contains("timestamp"));
}

#[test]
fn viewbox_generation_formats_fractional_dimensions_and_skips_units() {
    let fractional = concat!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10.5\" height=\"20\">",
        "<rect width=\"10\" height=\"20\"/></svg>"
    );
    let outcome = repair(fractional.as_bytes(), Format::Svg).expect("viewBox generated");
    assert!(text(&outcome.bytes).contains("viewBox=\"0 0 10.5 20\""));

    let units = concat!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"64px\" height=\"64px\">",
        "<rect width=\"64\" height=\"64\"/></svg>"
    );
    let outcome = repair(units.as_bytes(), Format::Svg).expect("unit dimensions are not numbers");
    assert!(!outcome.changed);
    assert!(outcome.fixes.is_empty());
    assert_eq!(outcome.bytes, units.as_bytes());
}

#[test]
fn an_empty_viewbox_is_filled_from_width_and_height() {
    let input = concat!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"20\" viewBox=\"\">",
        "<rect width=\"10\" height=\"20\"/></svg>"
    );
    let outcome = repair(input.as_bytes(), Format::Svg).expect("empty viewBox is filled");
    assert_eq!(codes(&outcome), ["viewbox_generation"]);
    let output = text(&outcome.bytes);
    assert!(output.contains("viewBox=\"0 0 10 20\""), "{output}");
    assert!(!output.contains("viewBox=\"\""), "{output}");
}

#[test]
fn prepass_fixes_and_viewbox_generation_compose_in_order() {
    let input = concat!(
        " <?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"20\">",
        "<text>a\u{0001}b</text></svg>"
    );
    let outcome = repair(input.as_bytes(), Format::Svg).expect("combined repair");
    assert_eq!(
        codes(&outcome),
        [
            "svg.illegal_character_removed",
            "svg.xml_declaration_position",
            "viewbox_generation"
        ]
    );
    let output = text(&outcome.bytes);
    assert!(output.starts_with("<?xml"), "{output}");
    assert!(output.contains("<text>ab</text>"), "{output}");
    assert!(output.contains("viewBox=\"0 0 10 20\""), "{output}");
    assert!(!output.contains('\u{0001}'));
}

#[test]
fn missing_namespace_and_missing_viewbox_are_both_repaired() {
    let input = "<svg width=\"64\" height=\"64\"><rect width=\"64\" height=\"64\"/></svg>";
    let outcome = repair(input.as_bytes(), Format::Svg).expect("namespace and viewBox repaired");
    assert_eq!(
        codes(&outcome),
        ["svg.namespace_declaration_added", "viewbox_generation"]
    );
    let output = text(&outcome.bytes);
    assert!(
        output.contains(&format!("xmlns=\"{SVG_NAMESPACE}\"")),
        "{output}"
    );
    assert!(output.contains("viewBox=\"0 0 64 64\""), "{output}");
}

#[test]
fn a_utf8_bom_is_preserved_by_a_prepass_only_repair() {
    let mut input = vec![0xEF, 0xBB, 0xBF];
    input.extend_from_slice(
        format!("<svg xmlns=\"{SVG_NAMESPACE}\" viewBox=\"0 0 1 1\"><text>a\u{0001}b</text></svg>")
            .as_bytes(),
    );
    let outcome = repair(&input, Format::Svg).expect("BOM input repairs");
    assert_eq!(codes(&outcome), ["svg.illegal_character_removed"]);
    assert!(outcome.bytes.starts_with(&[0xEF, 0xBB, 0xBF]));
    assert!(text(&outcome.bytes).contains("<text>ab</text>"));
}

#[test]
fn malformed_svg_answers_a_deterministic_decode_error() {
    let malformed = b"<svg xmlns=\"http://www.w3.org/2000/svg\"><rect></svg>";
    let first = repair(malformed, Format::Svg).expect_err("mismatched tags are malformed");
    let second = repair(malformed, Format::Svg).expect_err("same error on the second run");
    assert_eq!(first, second);
    match first {
        Error::Decode { format, detail } => {
            assert_eq!(format, Format::Svg);
            assert!(!detail.is_empty());
        }
        other => panic!("expected Decode, got {other:?}"),
    }
}

#[test]
fn malformed_svg_after_a_prepass_fix_still_answers_decode() {
    let malformed = b"<svg width=\"10\" height=\"10\"><rect></svg>";
    let error = repair(malformed, Format::Svg).expect_err("malformed input is refused");
    assert!(matches!(
        error,
        Error::Decode {
            format: Format::Svg,
            ..
        }
    ));
}

#[test]
fn invalid_utf8_and_non_svg_roots_answer_decode() {
    let invalid_utf8 = b"<svg xmlns=\"http://www.w3.org/2000/svg\">\xFF\xFE</svg>";
    assert!(matches!(
        repair(invalid_utf8, Format::Svg),
        Err(Error::Decode {
            format: Format::Svg,
            ..
        })
    ));

    let html = b"<html xmlns=\"http://www.w3.org/2000/svg\"><body/></html>";
    assert!(matches!(
        repair(html, Format::Svg),
        Err(Error::Decode {
            format: Format::Svg,
            ..
        })
    ));
}

#[test]
fn non_svg_formats_answer_no_repair() {
    for format in [
        Format::Pdf,
        Format::Png,
        Format::Emf,
        Format::Psd,
        Format::Qr,
    ] {
        let error = repair(b"whatever bytes", format).expect_err("repair is SVG-only");
        assert_eq!(error, Error::NoRepair { format });
        assert!(error.to_string().contains("not supported for repair"));
    }
}

#[test]
fn two_runs_produce_identical_bytes_and_fix_records() {
    let input = concat!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"64\" height=\"64\">",
        "<rect width=\"64\" height=\"64\"/></svg>"
    );
    let first = repair(input.as_bytes(), Format::Svg).expect("first repair");
    let second = repair(input.as_bytes(), Format::Svg).expect("second repair");
    assert_eq!(first, second);
    assert_eq!(first.bytes, second.bytes);
    let first_json = serde_json::to_string(&first.fixes).expect("fixes serialize");
    let second_json = serde_json::to_string(&second.fixes).expect("fixes serialize");
    assert_eq!(first_json, second_json);
    assert!(!first_json.to_lowercase().contains("timestamp"));
}

#[test]
fn oversized_input_answers_decode_without_scanning() {
    let oversized = vec![b' '; REPAIR_MAX_BYTES + 1];
    let error = repair(&oversized, Format::Svg).expect_err("oversized input is refused");
    match error {
        Error::Decode { format, detail } => {
            assert_eq!(format, Format::Svg);
            assert!(detail.contains("repair limit"), "{detail}");
        }
        other => panic!("expected Decode, got {other:?}"),
    }
}

#[test]
fn lucid_namespace_attributes_and_unused_declaration_are_removed() {
    let input = concat!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:lucid=\"lucid\" ",
        "width=\"10\" height=\"20\" viewBox=\"0 0 10 20\" lucid:foo=\"1\">",
        "<rect width=\"10\" height=\"20\" lucid:bar=\"2\"/></svg>"
    );
    let outcome = repair(input.as_bytes(), Format::Svg).expect("lucid namespace is removed");
    assert!(outcome.changed);
    assert_eq!(codes(&outcome), ["lucid_namespace_fix"]);
    let fix = &outcome.fixes[0];
    assert_eq!(
        fix.message,
        "Remove lucid namespace attributes and declarations"
    );
    assert_eq!(fix.details["remediation"], "NamespaceAttributeRemediation");
    assert_eq!(
        fix.details["targets"],
        serde_json::json!(["namespace_attributes_requirement"])
    );
    let changes = changes_of(fix);
    assert_eq!(changes.len(), 3);
    assert_eq!(changes[0]["type"], "attribute_removed");
    assert_eq!(
        changes[0]["description"],
        "Removed disallowed namespace attribute 'lucid:foo'"
    );
    assert_eq!(changes[0]["node_name"], "svg");
    assert_eq!(changes[0]["attribute"], "lucid:foo");
    assert_eq!(changes[1]["type"], "attribute_removed");
    assert_eq!(
        changes[1]["description"],
        "Removed disallowed namespace attribute 'lucid:bar'"
    );
    assert_eq!(changes[1]["node_name"], "rect");
    assert_eq!(changes[1]["attribute"], "lucid:bar");
    assert_eq!(changes[2]["type"], "namespace_removed");
    assert_eq!(
        changes[2]["description"],
        "Removed unused namespace declaration 'xmlns:lucid'"
    );
    assert_eq!(changes[2]["node_name"], "svg");
    assert_eq!(changes[2]["attribute"], "xmlns:lucid");

    let output = text(&outcome.bytes);
    assert!(!output.contains("lucid"), "{output}");
    let document = reparsed(&outcome.bytes);
    let root = document.root.as_ref().expect("repaired SVG has a root");
    assert_eq!(root.namespace_uri.as_deref(), Some(SVG_NAMESPACE));
    assert_eq!(root.attribute("width"), Some("10"));
    assert_eq!(root.attribute("lucid:foo"), None);
    let rect = elements_named(&document, "rect");
    assert_eq!(rect.len(), 1);
    assert_eq!(rect[0].attribute("lucid:bar"), None);
    assert_eq!(rect[0].attribute("width"), Some("10"));
}

#[test]
fn a_namespace_declaration_used_by_an_element_prefix_stays() {
    let input = concat!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:lucid=\"lucid\" ",
        "width=\"10\" height=\"20\" viewBox=\"0 0 10 20\" lucid:foo=\"1\">",
        "<lucid:layer lucid:bar=\"2\"/></svg>"
    );
    let outcome = repair(input.as_bytes(), Format::Svg).expect("lucid attributes are removed");
    assert_eq!(codes(&outcome), ["lucid_namespace_fix"]);
    let changes = changes_of(&outcome.fixes[0]);
    assert_eq!(changes.len(), 2);
    assert!(changes
        .iter()
        .all(|change| change["type"] == "attribute_removed"));
    assert_eq!(changes[0]["node_name"], "svg");
    assert_eq!(changes[1]["node_name"], "layer");
    assert_eq!(changes[1]["attribute"], "lucid:bar");

    let output = text(&outcome.bytes);
    assert!(
        output.contains("xmlns:lucid=\"lucid\""),
        "declaration must stay while the prefix is used: {output}"
    );
    assert!(output.contains("<lucid:layer"), "{output}");
    assert!(!output.contains("lucid:foo"), "{output}");
    assert!(!output.contains("lucid:bar"), "{output}");
    let document = reparsed(&outcome.bytes);
    let layer = elements_named(&document, "layer");
    assert_eq!(layer.len(), 1, "the foreign element is never deleted");
    assert_eq!(layer[0].attribute("lucid:bar"), None);
}

#[test]
fn inkscape_namespace_attributes_and_unused_declaration_are_removed() {
    let input = concat!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" ",
        "xmlns:inkscape=\"http://www.inkscape.org/namespaces/inkscape\" ",
        "width=\"10\" height=\"20\" viewBox=\"0 0 10 20\" inkscape:version=\"1.0\">",
        "<g inkscape:groupmode=\"layer\" inkscape:label=\"Layer 1\">",
        "<rect width=\"10\" height=\"20\"/></g></svg>"
    );
    let outcome = repair(input.as_bytes(), Format::Svg).expect("inkscape namespace is removed");
    assert_eq!(codes(&outcome), ["inkscape_namespace_removal"]);
    let fix = &outcome.fixes[0];
    assert_eq!(
        fix.message,
        "Strip Inkscape-namespace attributes and declarations"
    );
    assert_eq!(fix.details["remediation"], "NamespaceAttributeRemediation");
    assert_eq!(
        fix.details["targets"],
        serde_json::json!(["namespace_validation", "namespace_attributes"])
    );
    let changes = changes_of(fix);
    assert_eq!(changes.len(), 4);
    assert_eq!(
        changes[0]["description"],
        "Removed disallowed namespace attribute 'inkscape:version'"
    );
    assert_eq!(changes[0]["node_name"], "svg");
    assert_eq!(
        changes[1]["description"],
        "Removed disallowed namespace attribute 'inkscape:groupmode'"
    );
    assert_eq!(changes[1]["node_name"], "g");
    assert_eq!(
        changes[2]["description"],
        "Removed disallowed namespace attribute 'inkscape:label'"
    );
    assert_eq!(changes[2]["node_name"], "g");
    assert_eq!(changes[3]["type"], "namespace_removed");
    assert_eq!(
        changes[3]["description"],
        "Removed unused namespace declaration 'xmlns:inkscape'"
    );
    assert_eq!(changes[3]["node_name"], "svg");
    assert_eq!(changes[3]["attribute"], "xmlns:inkscape");

    let output = text(&outcome.bytes);
    assert!(!output.contains("inkscape"), "{output}");
    let document = reparsed(&outcome.bytes);
    let group = elements_named(&document, "g");
    assert_eq!(group.len(), 1);
    assert_eq!(group[0].attribute("inkscape:groupmode"), None);
    assert_eq!(group[0].attribute("inkscape:label"), None);
    assert_eq!(elements_named(&document, "rect").len(), 1);
}

#[test]
fn inkscape_element_prefix_keeps_the_declaration_and_the_element() {
    let input = concat!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" ",
        "xmlns:inkscape=\"http://www.inkscape.org/namespaces/inkscape\" ",
        "width=\"10\" height=\"20\" viewBox=\"0 0 10 20\">",
        "<inkscape:namedview id=\"nv\" inkscape:version=\"2\"/></svg>"
    );
    let outcome = repair(input.as_bytes(), Format::Svg).expect("inkscape attributes are removed");
    assert_eq!(codes(&outcome), ["inkscape_namespace_removal"]);
    let changes = changes_of(&outcome.fixes[0]);
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0]["type"], "attribute_removed");
    assert_eq!(changes[0]["node_name"], "namedview");
    assert_eq!(changes[0]["attribute"], "inkscape:version");

    let output = text(&outcome.bytes);
    assert!(
        output.contains("xmlns:inkscape=\"http://www.inkscape.org/namespaces/inkscape\""),
        "{output}"
    );
    assert!(output.contains("<inkscape:namedview"), "{output}");
    assert!(!output.contains("inkscape:version"), "{output}");
    let document = reparsed(&outcome.bytes);
    let namedview = elements_named(&document, "namedview");
    assert_eq!(namedview.len(), 1);
    assert_eq!(namedview[0].attribute("id"), Some("nv"));
}

#[test]
fn disallowed_enable_background_is_removed_everywhere() {
    let input = concat!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\" ",
        "viewBox=\"0 0 10 10\" enable-background=\"new 0 0 10 10\">",
        "<g enable-background=\"new\"><rect enable-background=\"new\" ",
        "width=\"5\" height=\"5\"/></g></svg>"
    );
    let outcome = repair(input.as_bytes(), Format::Svg).expect("enable-background is removed");
    assert_eq!(codes(&outcome), ["enable_background_removal"]);
    let fix = &outcome.fixes[0];
    assert_eq!(
        fix.message,
        "Remove enable-background (removed in SVG 1.2 RFC, never rendered)"
    );
    assert_eq!(fix.details["remediation"], "DisallowedAttributeRemediation");
    assert_eq!(
        fix.details["targets"],
        serde_json::json!(["allowed_elements"])
    );
    let changes = changes_of(fix);
    assert_eq!(changes.len(), 3);
    let nodes: Vec<&str> = changes
        .iter()
        .map(|change| change["node_name"].as_str().expect("node_name"))
        .collect();
    assert_eq!(nodes, ["svg", "g", "rect"]);
    for change in changes {
        assert_eq!(change["type"], "attribute_removed");
        assert_eq!(
            change["description"],
            "Removed disallowed attribute 'enable-background'"
        );
        assert_eq!(change["attribute"], "enable-background");
    }

    let output = text(&outcome.bytes);
    assert!(!output.contains("enable-background"), "{output}");
    let document = reparsed(&outcome.bytes);
    let root = document.root.as_ref().expect("repaired SVG has a root");
    assert_eq!(root.attribute("enable-background"), None);
    assert_eq!(root.attribute("viewBox"), Some("0 0 10 10"));
    let rect = elements_named(&document, "rect");
    assert_eq!(rect.len(), 1);
    assert_eq!(rect[0].attribute("width"), Some("5"));
}

#[test]
fn promotable_style_properties_are_promoted_to_attributes() {
    let input = concat!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"120\" height=\"80\" ",
        "viewBox=\"0 0 120 80\">\n",
        "  <title>Style Promotion</title>\n",
        "  <rect x=\"10\" y=\"10\" width=\"30\" height=\"20\" ",
        "style=\"fill: black; stroke: none\"/>\n",
        "  <circle cx=\"60\" cy=\"20\" r=\"10\" ",
        "style=\"fill: white; stroke: black; stroke-width: 1\"/>\n",
        "  <text x=\"10\" y=\"50\" ",
        "style=\"font-family: serif; font-size: 12; fill: black\">Text</text>\n",
        "  <path d=\"M 10 60 L 40 70 L 10 70 Z\" ",
        "style=\"fill: none; stroke: black; stroke-width: 2\"/>\n",
        "  <rect x=\"80\" y=\"10\" width=\"20\" height=\"20\" fill=\"white\" ",
        "style=\"fill: black\"/>\n",
        "</svg>"
    );
    let outcome = repair(input.as_bytes(), Format::Svg).expect("style properties are promoted");
    assert_eq!(codes(&outcome), ["style_promotion"]);
    let fix = &outcome.fixes[0];
    assert_eq!(
        fix.message,
        "Promote valid style properties to attributes per RFC 7996 Section 2.1"
    );
    assert_eq!(fix.details["remediation"], "StylePromotionRemediation");
    assert_eq!(
        fix.details["targets"],
        serde_json::json!(["style_promotion"])
    );
    let changes = changes_of(fix);
    let messages: Vec<&str> = changes
        .iter()
        .map(|change| change["message"].as_str().expect("message"))
        .collect();
    assert_eq!(
        messages,
        [
            "Style property 'fill' promoted to attribute",
            "Style property 'stroke' promoted to attribute",
            "Style property 'fill' promoted to attribute",
            "Style property 'stroke' promoted to attribute",
            "Style property 'stroke-width' promoted to attribute",
            "Style property 'font-family' promoted to attribute",
            "Style property 'font-size' promoted to attribute",
            "Style property 'fill' promoted to attribute",
            "Style property 'fill' promoted to attribute",
            "Style property 'stroke' promoted to attribute",
            "Style property 'stroke-width' promoted to attribute",
            "Style property 'fill' promoted to attribute",
        ]
    );
    let nodes: Vec<&str> = changes
        .iter()
        .map(|change| change["node"].as_str().expect("node"))
        .collect();
    assert_eq!(
        nodes,
        [
            "rect", "rect", "circle", "circle", "circle", "text", "text", "text", "path", "path",
            "path", "rect"
        ]
    );
    for change in changes {
        assert_eq!(change["type"], "style_promotion");
    }

    let output = text(&outcome.bytes);
    assert!(!output.contains("style="), "{output}");
    assert!(output.contains(">Text<"), "{output}");
    let document = reparsed(&outcome.bytes);
    let rects = elements_named(&document, "rect");
    assert_eq!(rects.len(), 2);
    assert_eq!(rects[0].attribute("fill"), Some("black"));
    assert_eq!(rects[0].attribute("stroke"), Some("none"));
    assert_eq!(rects[0].attribute("style"), None);
    assert_eq!(rects[1].attribute("fill"), Some("black"));
    assert_eq!(
        rects[1]
            .attributes
            .iter()
            .filter(|attribute| attribute.name == "fill")
            .count(),
        1
    );
    let circle = elements_named(&document, "circle");
    assert_eq!(circle[0].attribute("fill"), Some("white"));
    assert_eq!(circle[0].attribute("stroke"), Some("black"));
    assert_eq!(circle[0].attribute("stroke-width"), Some("1"));
    let text_element = elements_named(&document, "text");
    assert_eq!(text_element[0].attribute("font-family"), Some("serif"));
    assert_eq!(text_element[0].attribute("font-size"), Some("12"));
    assert_eq!(text_element[0].attribute("fill"), Some("black"));
    let path = elements_named(&document, "path");
    assert_eq!(path[0].attribute("fill"), Some("none"));
    assert_eq!(path[0].attribute("stroke"), Some("black"));
    assert_eq!(path[0].attribute("stroke-width"), Some("2"));
}

#[test]
fn style_promotion_keeps_non_promotable_declarations() {
    let input = concat!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\" ",
        "viewBox=\"0 0 10 10\"><rect width=\"10\" height=\"10\" ",
        "style=\"fill: black; color: red; stroke: none\"/></svg>"
    );
    let outcome = repair(input.as_bytes(), Format::Svg).expect("style properties are promoted");
    assert_eq!(codes(&outcome), ["style_promotion"]);
    let changes = changes_of(&outcome.fixes[0]);
    let messages: Vec<&str> = changes
        .iter()
        .map(|change| change["message"].as_str().expect("message"))
        .collect();
    assert_eq!(
        messages,
        [
            "Style property 'fill' promoted to attribute",
            "Style property 'stroke' promoted to attribute",
        ]
    );
    let output = text(&outcome.bytes);
    assert!(output.contains("color:red"), "{output}");
    let document = reparsed(&outcome.bytes);
    let rect = &elements_named(&document, "rect")[0];
    assert_eq!(rect.attribute("fill"), Some("black"));
    assert_eq!(rect.attribute("stroke"), Some("none"));
    assert_eq!(rect.attribute("style"), Some("color:red"));
}

#[test]
fn a_whitespace_only_style_attribute_is_a_no_op() {
    let input = concat!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\" ",
        "viewBox=\"0 0 10 10\"><rect width=\"10\" height=\"10\" style=\"   \"/></svg>"
    );
    let outcome = repair(input.as_bytes(), Format::Svg).expect("whitespace style is left alone");
    assert!(!outcome.changed);
    assert!(outcome.fixes.is_empty());
    assert_eq!(outcome.bytes, input.as_bytes());
}

#[test]
fn external_css_references_are_removed_and_reported() {
    let input = concat!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"100\" height=\"100\" ",
        "viewBox=\"0 0 100 100\">\n",
        "  <defs>\n",
        "    <style type=\"text/css\">\n",
        "      @import url(\"https://example.com/external.css\");\n",
        "      @import \"https://example.com/other.css\";\n",
        "      @import url(\"data:text/css;base64,AAAA\");\n",
        "      @import url(\"#local\");\n",
        "      .internal { fill: black; }\n",
        "    </style>\n",
        "  </defs>\n",
        "  <link rel=\"stylesheet\" href=\"https://example.com/styles.css\"/>\n",
        "  <link rel=\"Stylesheet\" href=\"https://example.com/upper.css\"/>\n",
        "  <link rel=\"stylesheet\" href=\"data:text/css,body{}\"/>\n",
        "  <link rel=\"stylesheet\" href=\"#local\"/>\n",
        "  <link rel=\"icon\" href=\"favicon.ico\"/>\n",
        "  <rect x=\"10\" y=\"10\" width=\"30\" height=\"30\" class=\"internal\"/>\n",
        "  <circle cx=\"70\" cy=\"25\" r=\"15\" ",
        "style=\"background-image: url(https://example.com/bg.png); mask: url(#m);\"/>\n",
        "</svg>"
    );
    let outcome = repair(input.as_bytes(), Format::Svg).expect("external CSS is removed");
    assert_eq!(codes(&outcome), ["remove_external_css"]);
    let fix = &outcome.fixes[0];
    assert_eq!(fix.message, "Remove external CSS references");
    assert_eq!(fix.details["remediation"], "NoExternalCssRemediation");
    assert_eq!(
        fix.details["targets"],
        serde_json::json!(["no_external_css"])
    );
    let changes = changes_of(fix);
    assert_eq!(changes.len(), 5);

    assert_eq!(changes[0]["type"], "element_removed");
    assert_eq!(
        changes[0]["description"],
        "Removed external CSS link: https://example.com/styles.css"
    );
    assert_eq!(changes[0]["node_name"], "link");
    assert_eq!(changes[0]["href"], "https://example.com/styles.css");
    assert_eq!(changes[1]["type"], "element_removed");
    assert_eq!(
        changes[1]["description"],
        "Removed external CSS link: https://example.com/upper.css"
    );
    assert_eq!(changes[1]["href"], "https://example.com/upper.css");

    assert_eq!(changes[2]["type"], "content_modified");
    assert_eq!(
        changes[2]["description"],
        "Removed external CSS import: https://example.com/external.css"
    );
    assert_eq!(changes[2]["node_name"], "style");
    assert_eq!(changes[2]["url"], "https://example.com/external.css");
    assert_eq!(changes[3]["type"], "content_modified");
    assert_eq!(
        changes[3]["description"],
        "Removed external CSS import: https://example.com/other.css"
    );
    assert_eq!(changes[3]["url"], "https://example.com/other.css");

    assert_eq!(changes[4]["type"], "attribute_modified");
    assert_eq!(
        changes[4]["description"],
        "Removed external URL from style attribute: https://example.com/bg.png"
    );
    assert_eq!(changes[4]["node_name"], "circle");
    assert_eq!(changes[4]["attribute_name"], "style");
    assert_eq!(changes[4]["url"], "https://example.com/bg.png");

    let output = text(&outcome.bytes);
    for removed in [
        "https://example.com/styles.css",
        "https://example.com/upper.css",
        "https://example.com/external.css",
        "https://example.com/other.css",
        "https://example.com/bg.png",
    ] {
        assert!(!output.contains(removed), "{removed} survived: {output}");
    }
    assert!(output.contains("data:text/css;base64,AAAA"), "{output}");
    assert!(output.contains("@import url(\"#local\");"), "{output}");
    assert!(output.contains(".internal { fill: black; }"), "{output}");

    let document = reparsed(&outcome.bytes);
    let links = elements_named(&document, "link");
    assert_eq!(links.len(), 3);
    let hrefs: Vec<Option<&str>> = links.iter().map(|link| link.attribute("href")).collect();
    assert_eq!(
        hrefs,
        [
            Some("data:text/css,body{}"),
            Some("#local"),
            Some("favicon.ico")
        ]
    );
    let circles = elements_named(&document, "circle");
    assert_eq!(
        circles[0].attribute("style"),
        Some("background-image: ; mask: url(#m);")
    );
    let style = elements_named(&document, "style");
    assert_eq!(style.len(), 1);
    let style_text: String = style[0]
        .children
        .iter()
        .filter_map(|child| match child {
            eikogram_svg::Node::Text(text) => Some(text.0.as_str()),
            _ => None,
        })
        .collect();
    assert!(style_text.contains("@import url(\"data:text/css;base64,AAAA\");"));
    assert!(style_text.contains("@import url(\"#local\");"));
    assert!(style_text.contains(".internal { fill: black; }"));
    assert!(!style_text.contains("external.css"));
    assert!(!style_text.contains("other.css"));
}

#[test]
fn data_and_fragment_css_urls_are_a_no_op() {
    let input = concat!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\" ",
        "viewBox=\"0 0 10 10\">",
        "<style>@import url(\"data:text/css;base64,AAAA\"); @import \"#local\";</style>",
        "<rect width=\"10\" height=\"10\" style=\"mask: url(#m);\"/></svg>"
    );
    let outcome = repair(input.as_bytes(), Format::Svg).expect("allowed URLs are left alone");
    assert!(!outcome.changed);
    assert!(outcome.fixes.is_empty());
    assert_eq!(outcome.bytes, input.as_bytes());
}

#[test]
fn external_css_is_stripped_before_style_promotion() {
    let input = concat!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\" ",
        "viewBox=\"0 0 10 10\"><rect width=\"10\" height=\"10\" ",
        "style=\"fill: url(https://example.com/paint.svg); stroke: black\"/></svg>"
    );
    let outcome = repair(input.as_bytes(), Format::Svg).expect("external URL is removed first");
    assert_eq!(codes(&outcome), ["remove_external_css", "style_promotion"]);
    let css_changes = changes_of(&outcome.fixes[0]);
    assert_eq!(css_changes.len(), 1);
    assert_eq!(
        css_changes[0]["description"],
        "Removed external URL from style attribute: https://example.com/paint.svg"
    );
    let promotion_changes = changes_of(&outcome.fixes[1]);
    let messages: Vec<&str> = promotion_changes
        .iter()
        .map(|change| change["message"].as_str().expect("message"))
        .collect();
    assert_eq!(
        messages,
        [
            "Style property 'fill' promoted to attribute",
            "Style property 'stroke' promoted to attribute",
        ]
    );
    let output = text(&outcome.bytes);
    assert!(
        !output.contains("https://example.com/paint.svg"),
        "{output}"
    );
    assert!(!output.contains("style="), "{output}");
    let document = reparsed(&outcome.bytes);
    let rect = &elements_named(&document, "rect")[0];
    assert_eq!(rect.attribute("fill"), Some(""));
    assert_eq!(rect.attribute("stroke"), Some("black"));
    assert_eq!(rect.attribute("style"), None);
}

#[test]
fn all_safe_remediations_compose_in_a_deterministic_order() {
    let input = concat!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" ",
        "xmlns:lucid=\"lucid\" ",
        "xmlns:inkscape=\"http://www.inkscape.org/namespaces/inkscape\" ",
        "width=\"64\" height=\"64\" lucid:foo=\"1\" inkscape:version=\"1.0\" ",
        "enable-background=\"new 0 0 64 64\">",
        "<link rel=\"stylesheet\" href=\"https://example.com/a.css\"/>",
        "<style>@import url(\"https://example.com/b.css\");\n.keep { fill: red; }</style>",
        "<rect width=\"64\" height=\"64\" style=\"fill: black; color: red\" ",
        "inkscape:label=\"r\"/>",
        "<g enable-background=\"new\"><path d=\"M 0 0\"/></g>",
        "</svg>"
    );
    let first = repair(input.as_bytes(), Format::Svg).expect("combined repair");
    let second = repair(input.as_bytes(), Format::Svg).expect("second combined repair");
    assert_eq!(first, second);
    assert_eq!(
        codes(&first),
        [
            "lucid_namespace_fix",
            "remove_external_css",
            "style_promotion",
            "enable_background_removal",
            "inkscape_namespace_removal",
            "viewbox_generation",
        ]
    );
    let output = text(&first.bytes);
    assert!(!output.contains("lucid"), "{output}");
    assert!(!output.contains("inkscape"), "{output}");
    assert!(!output.contains("enable-background"), "{output}");
    assert!(!output.contains("https://example.com/a.css"), "{output}");
    assert!(!output.contains("https://example.com/b.css"), "{output}");
    let document = reparsed(&first.bytes);
    let root = document.root.as_ref().expect("repaired SVG has a root");
    assert_eq!(root.namespace_uri.as_deref(), Some(SVG_NAMESPACE));
    assert_eq!(root.attribute("viewBox"), Some("0 0 64 64"));
    assert_eq!(elements_named(&document, "link").len(), 0);
    let styles = elements_named(&document, "style");
    assert_eq!(styles.len(), 1);
    let style_text: String = styles[0]
        .children
        .iter()
        .filter_map(|child| match child {
            eikogram_svg::Node::Text(text) => Some(text.0.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(style_text, ".keep { fill: red; }");
    let rect = &elements_named(&document, "rect")[0];
    assert_eq!(rect.attribute("fill"), Some("black"));
    assert_eq!(rect.attribute("style"), Some("color:red"));
    assert_eq!(rect.attribute("inkscape:label"), None);
    let group = &elements_named(&document, "g")[0];
    assert_eq!(group.attribute("enable-background"), None);
    assert_eq!(elements_named(&document, "path").len(), 1);
}

#[test]
fn unsafe_remediations_are_never_applied() {
    let input = concat!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:lucid=\"lucid\" ",
        "width=\"10\" height=\"20\" viewBox=\"0 0 10 20\" lucid:foo=\"1\">",
        "<use href=\"#missing\"/>",
        "<foreign:thing xmlns:foreign=\"urn:foreign\" attr=\"1\"/>",
        "<path d=\"M 0 0\" style=\"fill: red\"/>",
        "</svg>"
    );
    let outcome = repair(input.as_bytes(), Format::Svg).expect("safe subset only");
    assert_eq!(codes(&outcome), ["lucid_namespace_fix", "style_promotion"]);
    let output = text(&outcome.bytes);
    assert!(output.contains("<use"), "{output}");
    assert!(output.contains("href=\"#missing\""), "{output}");
    assert!(output.contains("<foreign:thing"), "{output}");
    assert!(output.contains("attr=\"1\""), "{output}");
    assert!(output.contains("fill=\"red\""), "{output}");
    let document = reparsed(&outcome.bytes);
    assert_eq!(elements_named(&document, "use").len(), 1);
    assert_eq!(elements_named(&document, "thing").len(), 1);
    assert_eq!(
        elements_named(&document, "path")[0].attribute("fill"),
        Some("red")
    );
}

#[test]
fn a_malformed_viewbox_is_repaired_to_its_numeric_values() {
    let cases = [
        (
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"20\" \
viewBox=\"0,0,10,20\"><rect width=\"10\" height=\"20\"/></svg>",
            "0,0,10,20",
            "0.0 0.0 10.0 20.0",
        ),
        (
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"20\" \
viewBox=\"(0 0 10 20)\"><rect width=\"10\" height=\"20\"/></svg>",
            "(0 0 10 20)",
            "0.0 0.0 10.0 20.0",
        ),
        (
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"20\" \
viewBox=\"10,20\"><rect width=\"10\" height=\"20\"/></svg>",
            "10,20",
            "0 0 10.0 20.0",
        ),
        (
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"20\" \
viewBox=\"0 0 10px 20px\"><rect width=\"10\" height=\"20\"/></svg>",
            "0 0 10px 20px",
            "0.0 0.0 10.0 20.0",
        ),
        (
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"20\" \
viewBox=\".5,.25\"><rect width=\"10\" height=\"20\"/></svg>",
            ".5,.25",
            "0 0 0.5 0.25",
        ),
        (
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"20\" \
viewBox=\"10.,20.\"><rect width=\"10\" height=\"20\"/></svg>",
            "10.,20.",
            "0 0 10.0 20.0",
        ),
    ];
    for (input, malformed, proper) in cases {
        let outcome = repair(input.as_bytes(), Format::Svg).expect("malformed viewBox is fixed");
        assert_eq!(codes(&outcome), ["viewbox_generation"], "{input}");
        let fix = &outcome.fixes[0];
        assert_eq!(fix.details["remediation"], "ViewboxRemediation");
        let changes = changes_of(fix);
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0]["type"], "attribute_modified");
        assert_eq!(
            changes[0]["message"],
            format!("Fixed malformed viewBox attribute from '{malformed}' to '{proper}'")
        );
        assert_eq!(changes[0]["node"], "svg");
        let output = text(&outcome.bytes);
        assert!(
            output.contains(&format!("viewBox=\"{proper}\"")),
            "{output}"
        );
        let document = reparsed(&outcome.bytes);
        assert_eq!(
            document
                .root
                .as_ref()
                .expect("repaired SVG has a root")
                .attribute("viewBox"),
            Some(proper)
        );
    }
}

#[test]
fn an_unfixable_malformed_viewbox_is_left_alone() {
    let input = concat!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"20\" ",
        "viewBox=\"auto\"><rect width=\"10\" height=\"20\"/></svg>"
    );
    let outcome = repair(input.as_bytes(), Format::Svg).expect("unfixable viewBox is left alone");
    assert!(!outcome.changed);
    assert!(outcome.fixes.is_empty());
    assert_eq!(outcome.bytes, input.as_bytes());
}
