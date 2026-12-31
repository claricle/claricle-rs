//! The deterministic SVG repair entry point: the well-formedness pre-pass
//! (`svg.illegal_character_removed`, `svg.xml_declaration_position`,
//! `svg.namespace_declaration_added`), viewBox generation
//! (`viewbox_generation`), no-op byte identity, malformed input, non-SVG
//! refusal, determinism and the input size bound.

use claricle::{repair, Error, Format, RepairFix, RepairOutcome, REPAIR_MAX_BYTES, SVG_NAMESPACE};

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
    for format in [Format::Pdf, Format::Png, Format::Emf, Format::Qr] {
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
