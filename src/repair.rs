//! Deterministic SVG repair (claricle/claricle#216).
//!
//! The hub's repair entry point applies Claricle's own deterministic
//! well-formedness pre-pass — XML 1.0 illegal characters removed, leading
//! whitespace before an XML declaration removed, a missing or empty root
//! SVG namespace declaration added — and then, through the `eikogram-svg`
//! model, the safe subset of the Ruby remediation allowlist
//! (`Claricle::SvgRepair::SAFE_REMEDIATIONS`):
//!
//! * `viewbox_generation` (`ViewboxRemediation`, the `base` profile id): a
//!   root `svg` with `width` and `height` and a missing or empty `viewBox`
//!   gets `viewBox="0 0 W H"`; a malformed `viewBox` is repaired to the
//!   first four (or at least two) numeric values it carries.
//! * `lucid_namespace_fix` (`NamespaceAttributeRemediation`, `lucid_fix`
//!   profile): removes attributes in the `lucid` namespace and the unused
//!   `xmlns:lucid` declaration.
//! * `inkscape_namespace_removal` (`NamespaceAttributeRemediation`,
//!   `svg_1_2_rfc` profile): removes attributes in the Inkscape namespace
//!   and the unused `xmlns:inkscape` declaration.
//! * `style_promotion` (`StylePromotionRemediation`, `svg_1_2_rfc`
//!   profile): promotes promotable CSS declarations from `style`
//!   attributes to individual SVG attributes.
//! * `enable_background_removal` (`DisallowedAttributeRemediation`,
//!   `svg_1_2_rfc` profile): removes the `enable-background` attribute
//!   wherever it appears.
//! * `remove_external_css` (`NoExternalCssRemediation`, `no_external_css`
//!   profile): removes external `<link rel="stylesheet">` elements,
//!   external `@import` rules in `<style>` elements and external `url()`
//!   references in `style` attributes (data: and fragment URLs stay).
//!
//! The fix codes, messages and details match the Ruby implementation for
//! the same remediations. The hub has no profile argument, so it runs the
//! union of the safe allowlist deterministically in this order: the three
//! pre-pass fixes, then `lucid_namespace_fix`, `remove_external_css`,
//! `style_promotion`, `enable_background_removal`,
//! `inkscape_namespace_removal`, and `viewbox_generation` last. Ruby's
//! profile-scoped orders are preserved where a profile carries several of
//! these (for example `svg_1_2_rfc`: style promotion, enable-background
//! removal, Inkscape removal, then viewBox generation); external CSS is
//! stripped before style promotion so an external URL in a `style`
//! attribute is removed instead of being promoted to an attribute.
//! Removed elements are limited to `<link rel="stylesheet">` external CSS
//! references (the Ruby remediation's own scope); unsafe remediations
//! (invalid id references, foreign-namespace element removal, colour/font
//! conversion, font/image embedding) are never run.
//!
//! Divergences from the Ruby engine are bounded and deliberate:
//!
//! * The hub has no profile selector, so it runs the union of the
//!   profile-scoped allowlist under the `base`/`svg_1_2_rfc` id
//!   `viewbox_generation` (not `lucid_fix`'s `add_viewbox` alias).
//! * A `style` attribute with no promotable declaration is left unchanged
//!   (Ruby's remediation normalizes it in memory without reporting a
//!   change).
//! * Namespace declarations are removed on the parsed DOM, so either
//!   quote style is handled, and the document is serialized with the
//!   `eikogram-svg` `EmfsvgSvgBuilder` profile (prolog and source attribute
//!   order preserved).
//!
//! Repair is SVG-only, no-op repairs return the input bytes verbatim, and
//! the document is re-serialized through the `eikogram-svg` serializer only
//! when a model remediation changed the document.

use std::collections::BTreeSet;

use eikogram_svg::{
    Attribute as SvgAttribute, Document as SvgDocument, Element as SvgElement, Node as SvgNode,
    Profile as SvgProfile, Text as SvgText,
};
use serde::Serialize;
use serde_json::{json, Value};

use crate::{Error, Format};

/// The SVG namespace URI repair adds to the root element.
pub const SVG_NAMESPACE: &str = "http://www.w3.org/2000/svg";

/// The largest input (in bytes) [`repair`] accepts. Inputs above the bound
/// answer a deterministic [`Error::Decode`] without scanning or parsing.
pub const REPAIR_MAX_BYTES: usize = 16 * 1024 * 1024;

/// One deterministic change a repair applied.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RepairFix {
    /// The stable machine-readable fix code (`svg.illegal_character_removed`,
    /// `svg.xml_declaration_position`, `svg.namespace_declaration_added`,
    /// `lucid_namespace_fix`, `remove_external_css`, `style_promotion`,
    /// `enable_background_removal`, `inkscape_namespace_removal`,
    /// `viewbox_generation`).
    pub code: String,
    /// A concise human-readable description of the change.
    pub message: String,
    /// The machine-readable change record, with the shape the Ruby
    /// implementation emits for the same code.
    pub details: Value,
}

/// The deterministic repair result: the bytes to keep, the fixes applied in
/// application order, and whether the input changed.
#[derive(Clone, Debug, PartialEq)]
pub struct RepairOutcome {
    /// The repaired bytes when `changed` is true, otherwise the input bytes
    /// verbatim.
    pub bytes: Vec<u8>,
    /// The fixes applied, in application order (pre-pass fixes first, then
    /// model remediations).
    pub fixes: Vec<RepairFix>,
    /// Whether any fix was applied.
    pub changed: bool,
}

/// Deterministically repairs `bytes` as `format`.
///
/// Only [`Format::Svg`] has a deterministic repair; every other format
/// answers [`Error::NoRepair`]. The SVG repair is:
///
/// 1. The byte-level well-formedness pre-pass: XML 1.0 illegal characters
///    are removed, leading whitespace before an XML declaration is removed,
///    and a missing or empty root SVG namespace declaration is added (for a
///    default or prefixed root element named `svg`).
/// 2. The safe Ruby remediation allowlist through the `eikogram-svg`
///    model: `lucid_namespace_fix`, `remove_external_css`,
///    `style_promotion`, `enable_background_removal`,
///    `inkscape_namespace_removal`, and `viewbox_generation` (missing,
///    empty or malformed root `viewBox`).
///
/// A no-op repair returns the input bytes verbatim (`changed == false`,
/// `fixes` empty). The document is re-serialized through the `eikogram-svg`
/// serializer only when a model remediation changed it; pre-pass fixes
/// alone return the pre-pass bytes. Malformed SVG (including a parse
/// failure after the pre-pass, a non-`svg` root, or a root outside the SVG
/// namespace) answers [`Error::Decode`], never a partial output.
///
/// # Errors
///
/// Returns [`Error::NoRepair`] for a non-SVG format, [`Error::Decode`] for
/// input that is not valid UTF-8, exceeds [`REPAIR_MAX_BYTES`], or is not a
/// well-formed SVG document.
pub fn repair(bytes: &[u8], format: Format) -> Result<RepairOutcome, Error> {
    if format != Format::Svg {
        return Err(Error::NoRepair { format });
    }
    if bytes.len() > REPAIR_MAX_BYTES {
        return Err(Error::Decode {
            format,
            detail: format!(
                "input is {} bytes, exceeding the {REPAIR_MAX_BYTES}-byte repair limit",
                bytes.len()
            ),
        });
    }
    repair_svg(bytes)
}

fn repair_svg(bytes: &[u8]) -> Result<RepairOutcome, Error> {
    let mut fixes: Vec<RepairFix> = Vec::new();
    let repaired = match prepass(bytes) {
        Some((pre_fixes, pre_bytes)) => {
            fixes.extend(pre_fixes);
            pre_bytes
        }
        None => bytes.to_vec(),
    };

    let text = std::str::from_utf8(&repaired).map_err(|error| Error::Decode {
        format: Format::Svg,
        detail: format!("input is not valid UTF-8: {error}"),
    })?;
    // A UTF-8 BOM is not part of the XML document; the eikogram-svg parser
    // reads the character content after it.
    let parse_text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut document = SvgDocument::parse(parse_text).map_err(|error| Error::Decode {
        format: Format::Svg,
        detail: error.to_string(),
    })?;

    let root = document.root.as_mut().ok_or_else(|| Error::Decode {
        format: Format::Svg,
        detail: "invalid XML: no root element".to_string(),
    })?;
    if root.local_name() != "svg" {
        return Err(Error::Decode {
            format: Format::Svg,
            detail: format!("root element is <{}>, not <svg>", root.name),
        });
    }
    if root.namespace_uri.as_deref() != Some(SVG_NAMESPACE) {
        return Err(Error::Decode {
            format: Format::Svg,
            detail: format!("root element is not in the SVG namespace ({SVG_NAMESPACE})"),
        });
    }

    let prepass_fix_count = fixes.len();
    if let Some(fix) = remediation_lucid_namespace(root) {
        fixes.push(fix);
    }
    if let Some(fix) = remediation_no_external_css(root) {
        fixes.push(fix);
    }
    if let Some(fix) = remediation_style_promotion(root) {
        fixes.push(fix);
    }
    if let Some(fix) = remediation_enable_background(root) {
        fixes.push(fix);
    }
    if let Some(fix) = remediation_inkscape_namespace(root) {
        fixes.push(fix);
    }
    if let Some(fix) = remediation_viewbox(root) {
        fixes.push(fix);
    }

    if fixes.len() > prepass_fix_count {
        let serialized = eikogram_svg::serialize(&document, SvgProfile::EmfsvgSvgBuilder);
        return Ok(RepairOutcome {
            bytes: serialized.into_bytes(),
            fixes,
            changed: true,
        });
    }

    if fixes.is_empty() {
        return Ok(RepairOutcome {
            bytes: bytes.to_vec(),
            fixes,
            changed: false,
        });
    }
    Ok(RepairOutcome {
        bytes: repaired,
        fixes,
        changed: true,
    })
}

// ---------------------------------------------------------------------------
// The well-formedness pre-pass (Ruby: Claricle::SvgRepair::Prepass).
// ---------------------------------------------------------------------------

/// Runs the byte-level pre-pass. Returns `None` when no fix applies, leaving
/// the input untouched (the caller returns the original bytes verbatim).
fn prepass(bytes: &[u8]) -> Option<(Vec<RepairFix>, Vec<u8>)> {
    if !utf8_text(bytes) {
        return None;
    }
    let (bom, text) = split_utf8_bom(bytes)?;
    let mut fixes = Vec::new();
    let mut cleaned = remove_illegal_characters(text, &mut fixes);
    cleaned = fix_declaration_position(&cleaned, &mut fixes);
    cleaned = add_missing_namespace(&cleaned, &mut fixes);
    if fixes.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(bom.len() + cleaned.len());
    out.extend_from_slice(bom);
    out.extend_from_slice(cleaned.as_bytes());
    Some((fixes, out))
}

/// Whether the bytes are UTF-8 text repair's pre-pass can scan: non-UTF-8
/// BOMs and invalid UTF-8 are not repaired.
fn utf8_text(bytes: &[u8]) -> bool {
    const NON_UTF8_BOMS: [&[u8]; 4] = [
        &[0xFE, 0xFF],
        &[0xFF, 0xFE],
        &[0x00, 0x00, 0xFE, 0xFF],
        &[0xFF, 0xFE, 0x00, 0x00],
    ];
    if NON_UTF8_BOMS.iter().any(|bom| bytes.starts_with(bom)) {
        return false;
    }
    std::str::from_utf8(bytes).is_ok()
}

/// Splits a leading UTF-8 BOM from the text, returning the BOM bytes and the
/// remaining `&str`.
fn split_utf8_bom(bytes: &[u8]) -> Option<(&[u8], &str)> {
    let (bom, rest) = match bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        Some(rest) => (&bytes[..3], rest),
        None => (&bytes[..0], bytes),
    };
    let text = std::str::from_utf8(rest).ok()?;
    Some((bom, text))
}

/// XML 1.0 Char excludes C0 controls other than tab/LF/CR, and the two
/// noncharacters U+FFFE/U+FFFF.
fn is_illegal_xml_char(character: char) -> bool {
    matches!(
        character as u32,
        0x00..=0x08 | 0x0B | 0x0C | 0x0E..=0x1F | 0xFFFE | 0xFFFF
    )
}

fn remove_illegal_characters(text: &str, fixes: &mut Vec<RepairFix>) -> String {
    if !text.chars().any(is_illegal_xml_char) {
        return text.to_string();
    }
    let mut cleaned = String::with_capacity(text.len());
    let mut removed: Vec<u32> = Vec::new();
    for character in text.chars() {
        if is_illegal_xml_char(character) {
            removed.push(character as u32);
        } else {
            cleaned.push(character);
        }
    }
    let count = removed.len();
    removed.sort_unstable();
    removed.dedup();
    let codepoints: Vec<String> = removed
        .iter()
        .map(|codepoint| format!("U+{codepoint:04X}"))
        .collect();
    fixes.push(RepairFix {
        code: "svg.illegal_character_removed".to_string(),
        message: format!("Removed {count} character(s) not permitted by XML 1.0"),
        details: json!({
            "count": count,
            "codepoints": codepoints,
        }),
    });
    cleaned
}

/// Leading whitespace before `<?xml` is forbidden XML; the whitespace is
/// insignificant once the declaration is at the start.
fn fix_declaration_position(text: &str, fixes: &mut Vec<RepairFix>) -> String {
    let bytes = text.as_bytes();
    let mut removed = 0;
    while removed < bytes.len() && matches!(bytes[removed], b' ' | b'\t' | b'\r' | b'\n') {
        removed += 1;
    }
    if removed == 0 {
        return text.to_string();
    }
    let rest = &text[removed..];
    let is_declaration = match rest.strip_prefix("<?xml") {
        Some(after) => match after.as_bytes().first() {
            Some(byte) if is_ruby_space(*byte) => true,
            Some(b'?') => after.starts_with("?>"),
            _ => false,
        },
        None => false,
    };
    if !is_declaration {
        return text.to_string();
    }
    fixes.push(RepairFix {
        code: "svg.xml_declaration_position".to_string(),
        message: format!(
            "Removed {removed} leading whitespace character(s) before the XML declaration"
        ),
        details: json!({ "removed_characters": removed }),
    });
    rest.to_string()
}

fn is_ruby_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\r' | b'\n' | 0x0B | 0x0C)
}

// ---------------------------------------------------------------------------
// Namespace declaration pre-pass (Ruby: RootScanner + NamespaceDeclaration).
// ---------------------------------------------------------------------------

/// The root start tag found by [`root_tag`]: byte offsets of the `<` and `>`,
/// the verbatim tag, and its qualified name.
struct RootTag<'a> {
    start: usize,
    finish: usize,
    tag: &'a str,
    qname: &'a str,
}

/// Finds the root start tag by skipping the prolog (XML declaration,
/// comments, processing instructions, DOCTYPE with an optional internal
/// subset, and other declarations).
fn root_tag(text: &str) -> Option<RootTag<'_>> {
    let bytes = text.as_bytes();
    let mut index = 0;
    loop {
        index = skip_prolog_space(bytes, index);
        match prolog_token_end(bytes, index) {
            Some(end) => index = end,
            None => break,
        }
    }
    index = skip_prolog_space(bytes, index);
    if index < bytes.len() && bytes[index] == b'<' {
        tag_at(text, index)
    } else {
        None
    }
}

fn skip_prolog_space(bytes: &[u8], mut index: usize) -> usize {
    while index < bytes.len() && matches!(bytes[index], b' ' | b'\t' | b'\r' | b'\n') {
        index += 1;
    }
    index
}

/// The end offset of one prolog token starting at `index`, or `None` when
/// no prolog token starts there.
fn prolog_token_end(bytes: &[u8], index: usize) -> Option<usize> {
    if index >= bytes.len() {
        return None;
    }
    let rest = &bytes[index..];
    if rest.starts_with(b"<?") {
        return find_bytes(bytes, index + 2, b"?>").map(|position| position + 2);
    }
    if rest.starts_with(b"<!--") {
        return find_bytes(bytes, index + 4, b"-->").map(|position| position + 3);
    }
    if rest.starts_with(b"<!DOCTYPE") {
        return doctype_token_end(bytes, index + 9);
    }
    if rest.starts_with(b"<!") {
        return find_bytes(bytes, index + 2, b">").map(|position| position + 1);
    }
    None
}

fn find_bytes(haystack: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    if from > haystack.len() || needle.is_empty() {
        return None;
    }
    haystack[from..]
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|position| from + position)
}

/// `<!DOCTYPE` through its closing `>`, allowing quoted strings and an
/// internal subset (`[...]`) with quoted strings inside.
fn doctype_token_end(bytes: &[u8], mut index: usize) -> Option<usize> {
    while index < bytes.len() {
        match bytes[index] {
            b'>' => return Some(index + 1),
            b'"' | b'\'' => index = skip_quoted(bytes, index + 1, bytes[index])?,
            b'[' => index = skip_internal_subset(bytes, index + 1)?,
            _ => index += 1,
        }
    }
    None
}

fn skip_quoted(bytes: &[u8], from: usize, quote: u8) -> Option<usize> {
    let position = bytes.get(from..)?.iter().position(|&byte| byte == quote)?;
    Some(from + position + 1)
}

fn skip_internal_subset(bytes: &[u8], mut index: usize) -> Option<usize> {
    while index < bytes.len() {
        match bytes[index] {
            b']' => return Some(index + 1),
            b'"' | b'\'' => index = skip_quoted(bytes, index + 1, bytes[index])?,
            _ => index += 1,
        }
    }
    None
}

/// The start tag at `start` (a `<` byte offset), scanning quoted attribute
/// values so a `>` inside quotes does not end the tag.
fn tag_at(text: &str, start: usize) -> Option<RootTag<'_>> {
    let bytes = text.as_bytes();
    let mut index = start + 1;
    while index < bytes.len() {
        match bytes[index] {
            b'"' | b'\'' => index = skip_quoted(bytes, index + 1, bytes[index])?,
            b'>' => {
                let finish = index;
                let tag = &text[start..=finish];
                let qname = qname_of(tag)?;
                return Some(RootTag {
                    start,
                    finish,
                    tag,
                    qname,
                });
            }
            _ => index += 1,
        }
    }
    None
}

/// The qualified name of a start tag: after `<` and optional whitespace, up
/// to whitespace, `/`, or `>`.
fn qname_of(tag: &str) -> Option<&str> {
    let bytes = tag.as_bytes();
    if bytes.first() != Some(&b'<') {
        return None;
    }
    let mut index = 1;
    while index < bytes.len() && is_ruby_space(bytes[index]) {
        index += 1;
    }
    let start = index;
    while index < bytes.len() {
        let byte = bytes[index];
        if is_ruby_space(byte) || byte == b'/' || byte == b'>' {
            break;
        }
        index += 1;
    }
    if index == start {
        None
    } else {
        Some(&tag[start..index])
    }
}

/// Whether the root tag declares the attribute `name` (`name\s*=` preceded
/// by the start of the tag, whitespace, or `<`).
fn attribute_declared(tag: &str, name: &str) -> bool {
    let bytes = tag.as_bytes();
    let mut search = 0;
    while let Some(relative) = tag[search..].find(name) {
        let position = search + relative;
        search = position + 1;
        let boundary_ok =
            position == 0 || is_ruby_space(bytes[position - 1]) || bytes[position - 1] == b'<';
        if !boundary_ok {
            continue;
        }
        let mut index = position + name.len();
        while index < bytes.len() && is_ruby_space(bytes[index]) {
            index += 1;
        }
        if index < bytes.len() && bytes[index] == b'=' {
            return true;
        }
    }
    false
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DefaultXmlns {
    /// No `xmlns` assignment was found.
    Absent,
    /// An empty `xmlns=""` / `xmlns=''` declaration was found.
    Empty,
    /// A non-empty `xmlns="..."` declaration was found.
    NonEmpty,
}

/// Classifies any default `xmlns` declaration on the root tag the way the
/// Ruby pre-pass does: a quote followed by a character that is not a quote
/// is a non-empty declaration (left untouched); adjacent quotes are an empty
/// declaration (replaced with the SVG namespace).
fn default_xmlns_state(tag: &str) -> DefaultXmlns {
    let bytes = tag.as_bytes();
    let mut search = 0;
    let mut empty_found = false;
    while let Some(relative) = tag[search..].find("xmlns") {
        let position = search + relative;
        search = position + 1;
        let boundary_ok =
            position == 0 || is_ruby_space(bytes[position - 1]) || bytes[position - 1] == b'<';
        if !boundary_ok {
            continue;
        }
        let mut index = position + "xmlns".len();
        while index < bytes.len() && is_ruby_space(bytes[index]) {
            index += 1;
        }
        if index >= bytes.len() || bytes[index] != b'=' {
            continue;
        }
        index += 1;
        while index < bytes.len() && is_ruby_space(bytes[index]) {
            index += 1;
        }
        if index >= bytes.len() {
            continue;
        }
        let open = bytes[index];
        if open != b'"' && open != b'\'' {
            continue;
        }
        let Some(&next) = bytes.get(index + 1) else {
            continue;
        };
        if next != b'"' && next != b'\'' {
            return DefaultXmlns::NonEmpty;
        }
        empty_found = true;
    }
    if empty_found {
        DefaultXmlns::Empty
    } else {
        DefaultXmlns::Absent
    }
}

/// Finds the first match of `(?:\A|[\s<])xmlns\s*=\s*["']\s*["']` in `tag`,
/// returning `(boundary_start, match_end, boundary_is_less_than)`.
fn find_empty_xmlns_match(tag: &str) -> Option<(usize, usize, bool)> {
    let bytes = tag.as_bytes();
    let mut search = 0;
    while let Some(relative) = tag[search..].find("xmlns") {
        let position = search + relative;
        search = position + 1;
        let (boundary_start, boundary_is_lt) = if position == 0 {
            (0, false)
        } else if is_ruby_space(bytes[position - 1]) {
            (position - 1, false)
        } else if bytes[position - 1] == b'<' {
            (position - 1, true)
        } else {
            continue;
        };
        let mut index = position + "xmlns".len();
        while index < bytes.len() && is_ruby_space(bytes[index]) {
            index += 1;
        }
        if index >= bytes.len() || bytes[index] != b'=' {
            continue;
        }
        index += 1;
        while index < bytes.len() && is_ruby_space(bytes[index]) {
            index += 1;
        }
        if index >= bytes.len() {
            continue;
        }
        let open = bytes[index];
        if open != b'"' && open != b'\'' {
            continue;
        }
        index += 1;
        while index < bytes.len() && is_ruby_space(bytes[index]) {
            index += 1;
        }
        if index >= bytes.len() {
            continue;
        }
        let close = bytes[index];
        if close != b'"' && close != b'\'' {
            continue;
        }
        return Some((boundary_start, index + 1, boundary_is_lt));
    }
    None
}

/// Adds the missing root SVG namespace declaration (or fills an empty one)
/// without touching an explicit non-SVG namespace. Only a root element named
/// `svg`, prefixed or not, is considered.
fn add_missing_namespace(text: &str, fixes: &mut Vec<RepairFix>) -> String {
    let Some(found) = root_tag(text) else {
        return text.to_string();
    };
    let (prefix, local) = match found.qname.split_once(':') {
        Some((prefix, local)) => (Some(prefix), local),
        None => (None, found.qname),
    };
    if local != "svg" {
        return text.to_string();
    }
    let (attribute, replace) = match prefix {
        Some(prefix) => {
            let attribute = format!("xmlns:{prefix}");
            if attribute_declared(found.tag, &attribute) {
                return text.to_string();
            }
            (attribute, false)
        }
        None => match default_xmlns_state(found.tag) {
            DefaultXmlns::NonEmpty => return text.to_string(),
            DefaultXmlns::Empty => ("xmlns".to_string(), true),
            DefaultXmlns::Absent => ("xmlns".to_string(), false),
        },
    };
    let new_tag = rewrite_root_tag(found.tag, &attribute, SVG_NAMESPACE, replace);
    if new_tag == found.tag {
        return text.to_string();
    }
    fixes.push(RepairFix {
        code: "svg.namespace_declaration_added".to_string(),
        message: format!(
            "Added SVG namespace declaration {attribute}=\"{SVG_NAMESPACE}\" to the root element"
        ),
        details: json!({
            "attribute": attribute,
            "value": SVG_NAMESPACE,
        }),
    });
    let mut out = String::with_capacity(text.len() + new_tag.len() - found.tag.len());
    out.push_str(&text[..found.start]);
    out.push_str(&new_tag);
    out.push_str(&text[found.finish + 1..]);
    out
}

fn rewrite_root_tag(tag: &str, attribute: &str, value: &str, replace: bool) -> String {
    let declaration = format!("{attribute}=\"{value}\"");
    let empty_match = if replace {
        find_empty_xmlns_match(tag)
    } else {
        None
    };
    if let Some((match_start, match_end, boundary_is_lt)) = empty_match {
        let mut out = String::with_capacity(tag.len());
        out.push_str(&tag[..match_start]);
        out.push(if boundary_is_lt { '<' } else { ' ' });
        out.push_str(&declaration);
        out.push_str(&tag[match_end..]);
        return out;
    }
    let insertion = format!(" {declaration}");
    if let Some(slash) = trailing_self_close_slash(tag) {
        let mut out = String::with_capacity(tag.len() + insertion.len());
        out.push_str(&tag[..slash]);
        out.push_str(&insertion);
        out.push_str(&tag[slash..]);
        return out;
    }
    if tag.ends_with('>') {
        let gt = tag.len() - 1;
        let mut out = String::with_capacity(tag.len() + insertion.len());
        out.push_str(&tag[..gt]);
        out.push_str(&insertion);
        out.push_str(&tag[gt..]);
        return out;
    }
    tag.to_string()
}

/// The offset of the `/` in a tag ending `/\s*>`, if any.
fn trailing_self_close_slash(tag: &str) -> Option<usize> {
    if !tag.ends_with('>') {
        return None;
    }
    let bytes = tag.as_bytes();
    let mut cursor = bytes.len() - 1; // the final '>'
    while cursor > 0 && is_ruby_space(bytes[cursor - 1]) {
        cursor -= 1;
    }
    if cursor > 0 && bytes[cursor - 1] == b'/' {
        Some(cursor - 1)
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// Shared helpers for the safe Ruby remediation allowlist.
// ---------------------------------------------------------------------------

/// Builds a remediation fix record with the Ruby engine's details shape:
/// `{ remediation, targets, changes }`, every change field a string.
fn remediation_fix(
    code: &str,
    message: &str,
    remediation: &str,
    targets: &[&str],
    changes: Vec<Value>,
) -> RepairFix {
    RepairFix {
        code: code.to_string(),
        message: message.to_string(),
        details: json!({
            "remediation": remediation,
            "targets": targets,
            "changes": changes,
        }),
    }
}

/// The element name Ruby's Leptris-backed model reports
/// (`Leptris::XML::Element#name`): the local name for an element whose
/// prefix resolves to a namespace, the raw qualified name for an undeclared
/// prefix.
fn ruby_node_name(element: &SvgElement) -> &str {
    if element.prefix().is_some() && element.namespace_uri.is_none() {
        &element.name
    } else {
        element.local_name()
    }
}

/// Ruby `String#strip` whitespace (NUL, space, tab, LF, VT, FF, CR).
fn ruby_strip(value: &str) -> &str {
    value.trim_matches(|character: char| {
        matches!(
            character,
            ' ' | '\t' | '\n' | '\r' | '\u{000B}' | '\u{000C}' | '\0'
        )
    })
}

/// Ruby regex `\s` (ASCII whitespace).
fn is_css_space(character: char) -> bool {
    matches!(
        character,
        ' ' | '\t' | '\n' | '\r' | '\u{000B}' | '\u{000C}'
    )
}

// ---------------------------------------------------------------------------
// Namespace attribute remediation (Ruby: NamespaceAttributeRemediation under
// the `lucid_fix` and `svg_1_2_rfc` profiles).
// ---------------------------------------------------------------------------

struct NamespaceAttributeRemediation {
    code: &'static str,
    message: &'static str,
    targets: &'static [&'static str],
    disallowed_namespaces: &'static [&'static str],
}

const LUCID_NAMESPACE_REMEDIATION: NamespaceAttributeRemediation = NamespaceAttributeRemediation {
    code: "lucid_namespace_fix",
    message: "Remove lucid namespace attributes and declarations",
    targets: &["namespace_attributes_requirement"],
    disallowed_namespaces: &["lucid"],
};

const INKSCAPE_NAMESPACE_REMEDIATION: NamespaceAttributeRemediation =
    NamespaceAttributeRemediation {
        code: "inkscape_namespace_removal",
        message: "Strip Inkscape-namespace attributes and declarations",
        targets: &["namespace_validation", "namespace_attributes"],
        disallowed_namespaces: &["http://www.inkscape.org/namespaces/inkscape"],
    };

fn remediation_lucid_namespace(root: &mut SvgElement) -> Option<RepairFix> {
    remediation_namespace_attributes(root, &LUCID_NAMESPACE_REMEDIATION)
}

fn remediation_inkscape_namespace(root: &mut SvgElement) -> Option<RepairFix> {
    remediation_namespace_attributes(root, &INKSCAPE_NAMESPACE_REMEDIATION)
}

fn remediation_namespace_attributes(
    root: &mut SvgElement,
    config: &NamespaceAttributeRemediation,
) -> Option<RepairFix> {
    let mut changes: Vec<Value> = Vec::new();
    let mut removed_namespaces: Vec<String> = Vec::new();
    remove_disallowed_namespace_attributes(
        root,
        config.disallowed_namespaces,
        &mut removed_namespaces,
        &mut changes,
    );
    if !removed_namespaces.is_empty() || !config.disallowed_namespaces.is_empty() {
        remove_unused_namespace_declarations(
            root,
            &removed_namespaces,
            config.disallowed_namespaces,
            &mut changes,
        );
    }
    if changes.is_empty() {
        None
    } else {
        Some(remediation_fix(
            config.code,
            config.message,
            "NamespaceAttributeRemediation",
            config.targets,
            changes,
        ))
    }
}

fn remove_disallowed_namespace_attributes(
    element: &mut SvgElement,
    disallowed: &[&str],
    removed_namespaces: &mut Vec<String>,
    changes: &mut Vec<Value>,
) {
    let node_name = ruby_node_name(element).to_string();
    let mut remove = vec![false; element.attributes.len()];
    for (index, attribute) in element.attributes.iter().enumerate() {
        if attribute.is_namespace_declaration() {
            continue;
        }
        let Some(uri) = attribute.namespace_uri.as_deref() else {
            continue;
        };
        if !disallowed.contains(&uri) {
            continue;
        }
        remove[index] = true;
        if !removed_namespaces.iter().any(|existing| existing == uri) {
            removed_namespaces.push(uri.to_string());
        }
        changes.push(json!({
            "type": "attribute_removed",
            "description": format!(
                "Removed disallowed namespace attribute '{}'",
                attribute.name
            ),
            "node_name": node_name.clone(),
            "attribute": attribute.name.clone(),
        }));
    }
    let mut index = 0;
    element.attributes.retain(|_| {
        let keep = !remove[index];
        index += 1;
        keep
    });
    for child in &mut element.children {
        if let SvgNode::Element(child_element) = child {
            remove_disallowed_namespace_attributes(
                child_element,
                disallowed,
                removed_namespaces,
                changes,
            );
        }
    }
}

fn remove_unused_namespace_declarations(
    root: &mut SvgElement,
    removed_namespaces: &[String],
    disallowed: &[&str],
    changes: &mut Vec<Value>,
) {
    let mut used_prefixes: BTreeSet<String> = BTreeSet::new();
    collect_used_namespace_prefixes(root, &mut used_prefixes);
    let mut namespaces_to_remove: Vec<String> = Vec::new();
    for namespace in removed_namespaces {
        push_unique(&mut namespaces_to_remove, namespace);
    }
    for namespace in disallowed {
        push_unique(&mut namespaces_to_remove, namespace);
    }
    for namespace in &namespaces_to_remove {
        let Some(removed_name) = remove_namespace_declaration(root, namespace, &used_prefixes)
        else {
            continue;
        };
        changes.push(json!({
            "type": "namespace_removed",
            "description": format!(
                "Removed unused namespace declaration '{removed_name}'"
            ),
            "node_name": "svg",
            "attribute": removed_name,
        }));
    }
}

fn push_unique(values: &mut Vec<String>, value: &str) {
    if !values.iter().any(|existing| existing == value) {
        values.push(value.to_string());
    }
}

fn remove_namespace_declaration(
    root: &mut SvgElement,
    namespace: &str,
    used_prefixes: &BTreeSet<String>,
) -> Option<String> {
    let mut prefixed: Option<String> = None;
    find_prefixed_namespace_declaration(root, namespace, &mut prefixed);
    if let Some(prefix) = prefixed {
        if used_prefixes.contains(&prefix) {
            return None;
        }
        let name = format!("xmlns:{prefix}");
        let target = name.clone();
        let target_namespace = namespace.to_string();
        remove_matching_attributes(root, &|attribute| {
            attribute.name == target && attribute.value == target_namespace
        });
        return Some(name);
    }
    if has_default_namespace_declaration(root, namespace) {
        let target_namespace = namespace.to_string();
        remove_matching_attributes(root, &|attribute| {
            attribute.name == "xmlns" && attribute.value == target_namespace
        });
        return Some("xmlns".to_string());
    }
    let prefix_name = format!("xmlns:{namespace}");
    if has_attribute_named(root, &prefix_name) {
        if used_prefixes.contains(namespace) {
            return None;
        }
        let target = prefix_name.clone();
        remove_matching_attributes(root, &|attribute| attribute.name == target);
        return Some(prefix_name);
    }
    None
}

fn find_prefixed_namespace_declaration(
    element: &SvgElement,
    namespace: &str,
    found: &mut Option<String>,
) {
    if found.is_some() {
        return;
    }
    let prefixed = element.attributes.iter().find_map(|attribute| {
        let prefix = attribute.name.strip_prefix("xmlns:")?;
        (is_xml_namespace_prefix(prefix) && attribute.value == namespace)
            .then(|| prefix.to_string())
    });
    if let Some(prefix) = prefixed {
        *found = Some(prefix);
        return;
    }
    for child in &element.children {
        if let SvgNode::Element(child_element) = child {
            find_prefixed_namespace_declaration(child_element, namespace, found);
            if found.is_some() {
                return;
            }
        }
    }
}

fn is_xml_namespace_prefix(prefix: &str) -> bool {
    let mut characters = prefix.chars();
    let Some(first) = characters.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && characters.all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '_' | '.' | '-')
        })
}

fn has_default_namespace_declaration(element: &SvgElement, namespace: &str) -> bool {
    element
        .attributes
        .iter()
        .any(|attribute| attribute.name == "xmlns" && attribute.value == namespace)
        || element.children.iter().any(|child| match child {
            SvgNode::Element(child_element) => {
                has_default_namespace_declaration(child_element, namespace)
            }
            _ => false,
        })
}

fn has_attribute_named(element: &SvgElement, name: &str) -> bool {
    element
        .attributes
        .iter()
        .any(|attribute| attribute.name == name)
        || element.children.iter().any(|child| match child {
            SvgNode::Element(child_element) => has_attribute_named(child_element, name),
            _ => false,
        })
}

fn remove_matching_attributes<F>(element: &mut SvgElement, predicate: &F)
where
    F: Fn(&SvgAttribute) -> bool,
{
    element.attributes.retain(|attribute| !predicate(attribute));
    for child in &mut element.children {
        if let SvgNode::Element(child_element) = child {
            remove_matching_attributes(child_element, predicate);
        }
    }
}

fn collect_used_namespace_prefixes(element: &SvgElement, prefixes: &mut BTreeSet<String>) {
    if let Some(prefix) = element.prefix() {
        prefixes.insert(prefix.to_string());
    }
    for attribute in &element.attributes {
        if let Some(prefix) = attribute.prefix() {
            prefixes.insert(prefix.to_string());
        }
    }
    for child in &element.children {
        if let SvgNode::Element(child_element) = child {
            collect_used_namespace_prefixes(child_element, prefixes);
        }
    }
}

// ---------------------------------------------------------------------------
// Style promotion remediation (Ruby: StylePromotionRemediation, `svg_1_2_rfc`
// profile id `style_promotion`).
// ---------------------------------------------------------------------------

const PROMOTABLE_STYLE_PROPERTIES: [&str; 16] = [
    "fill",
    "stroke",
    "stroke-width",
    "stroke-opacity",
    "stroke-linecap",
    "stroke-linejoin",
    "fill-opacity",
    "fill-rule",
    "text-anchor",
    "font-family",
    "font-size",
    "font-weight",
    "font-style",
    "opacity",
    "visibility",
    "display",
];

fn remediation_style_promotion(root: &mut SvgElement) -> Option<RepairFix> {
    let mut changes = Vec::new();
    promote_style_attributes(root, &mut changes);
    if changes.is_empty() {
        None
    } else {
        Some(remediation_fix(
            "style_promotion",
            "Promote valid style properties to attributes per RFC 7996 Section 2.1",
            "StylePromotionRemediation",
            &["style_promotion"],
            changes,
        ))
    }
}

fn promote_style_attributes(element: &mut SvgElement, changes: &mut Vec<Value>) {
    let node_name = ruby_node_name(element).to_string();
    let style_value = element
        .attribute("style")
        .map(str::to_string)
        .filter(|value| !ruby_strip(value).is_empty());
    if let Some(style_value) = style_value {
        let declarations = parse_style_declarations(&style_value);
        let mut promoted: Vec<String> = Vec::new();
        let mut remaining_styles: Vec<String> = Vec::new();
        for (property, value) in declarations {
            if PROMOTABLE_STYLE_PROPERTIES.contains(&property.as_str()) {
                element.set_attribute(&property, &value);
                promoted.push(property);
            } else {
                remaining_styles.push(format!("{property}:{value}"));
            }
        }
        if !promoted.is_empty() {
            if remaining_styles.is_empty() {
                element
                    .attributes
                    .retain(|attribute| attribute.name != "style");
            } else {
                element.set_attribute("style", &remaining_styles.join(";"));
            }
            for property in &promoted {
                changes.push(json!({
                    "type": "style_promotion",
                    "message": format!(
                        "Style property '{property}' promoted to attribute"
                    ),
                    "node": node_name.clone(),
                }));
            }
        }
    }
    for child in &mut element.children {
        if let SvgNode::Element(child_element) = child {
            promote_style_attributes(child_element, changes);
        }
    }
}

fn parse_style_declarations(style_attr: &str) -> Vec<(String, String)> {
    let mut declarations: Vec<(String, String)> = Vec::new();
    for declaration in style_attr.split(';') {
        if ruby_strip(declaration).is_empty() {
            continue;
        }
        let Some((property, value)) = declaration.split_once(':') else {
            continue;
        };
        let property = ruby_strip(property).to_string();
        let mut value = ruby_strip(value).to_string();
        if let Some(stripped) = value.strip_suffix(';') {
            value = stripped.to_string();
        }
        if let Some(existing) = declarations
            .iter_mut()
            .find(|(existing_property, _)| existing_property == &property)
        {
            existing.1 = value;
        } else {
            declarations.push((property, value));
        }
    }
    declarations
}

// ---------------------------------------------------------------------------
// Disallowed attribute remediation (Ruby: DisallowedAttributeRemediation,
// `svg_1_2_rfc` profile id `enable_background_removal`).
// ---------------------------------------------------------------------------

const DISALLOWED_ATTRIBUTES: [&str; 1] = ["enable-background"];

fn remediation_enable_background(root: &mut SvgElement) -> Option<RepairFix> {
    let mut changes = Vec::new();
    remove_disallowed_attributes(root, &DISALLOWED_ATTRIBUTES, &mut changes);
    if changes.is_empty() {
        None
    } else {
        Some(remediation_fix(
            "enable_background_removal",
            "Remove enable-background (removed in SVG 1.2 RFC, never rendered)",
            "DisallowedAttributeRemediation",
            &["allowed_elements"],
            changes,
        ))
    }
}

fn remove_disallowed_attributes(
    element: &mut SvgElement,
    disallowed: &[&str],
    changes: &mut Vec<Value>,
) {
    let node_name = ruby_node_name(element).to_string();
    for attribute_name in disallowed {
        if element
            .attributes
            .iter()
            .any(|attribute| attribute.name == *attribute_name)
        {
            element
                .attributes
                .retain(|attribute| attribute.name != *attribute_name);
            changes.push(json!({
                "type": "attribute_removed",
                "description": format!(
                    "Removed disallowed attribute '{attribute_name}'"
                ),
                "node_name": node_name.clone(),
                "attribute": *attribute_name,
            }));
        }
    }
    for child in &mut element.children {
        if let SvgNode::Element(child_element) = child {
            remove_disallowed_attributes(child_element, disallowed, changes);
        }
    }
}

// ---------------------------------------------------------------------------
// External CSS remediation (Ruby: NoExternalCssRemediation, `no_external_css`
// profile id `remove_external_css`).
// ---------------------------------------------------------------------------

fn remediation_no_external_css(root: &mut SvgElement) -> Option<RepairFix> {
    let mut changes = Vec::new();
    remove_external_css_links(root, &mut changes);
    remove_external_css_imports(root, &mut changes);
    remove_external_css_style_attribute_urls(root, &mut changes);
    if changes.is_empty() {
        None
    } else {
        Some(remediation_fix(
            "remove_external_css",
            "Remove external CSS references",
            "NoExternalCssRemediation",
            &["no_external_css"],
            changes,
        ))
    }
}

fn remove_external_css_links(element: &mut SvgElement, changes: &mut Vec<Value>) {
    let children = std::mem::take(&mut element.children);
    for mut node in children {
        let removed = match &mut node {
            SvgNode::Element(child_element) => {
                if let Some(href) = external_css_link_href(child_element) {
                    let node_name = ruby_node_name(child_element).to_string();
                    changes.push(json!({
                        "type": "element_removed",
                        "description": format!("Removed external CSS link: {href}"),
                        "node_name": node_name,
                        "href": href,
                    }));
                    true
                } else {
                    remove_external_css_links(child_element, changes);
                    false
                }
            }
            _ => false,
        };
        if !removed {
            element.children.push(node);
        }
    }
}

fn external_css_link_href(element: &SvgElement) -> Option<String> {
    if ruby_node_name(element) != "link" {
        return None;
    }
    let rel = element.attribute("rel")?;
    if rel.to_lowercase() != "stylesheet" {
        return None;
    }
    let href = element.attribute("href")?;
    if css_url_allowed(href) {
        return None;
    }
    Some(href.to_string())
}

fn remove_external_css_imports(element: &mut SvgElement, changes: &mut Vec<Value>) {
    if ruby_node_name(element) == "style" {
        let node_name = ruby_node_name(element).to_string();
        let content = element_text_content(element);
        let (after_url, url_changed) =
            css_gsub(&content, css_import_url_match, &mut |url: &str| {
                changes.push(json!({
                    "type": "content_modified",
                    "description": format!("Removed external CSS import: {url}"),
                    "node_name": node_name.clone(),
                    "url": url,
                }));
            });
        let (after_quoted, quoted_changed) =
            css_gsub(&after_url, css_import_quoted_match, &mut |url: &str| {
                changes.push(json!({
                    "type": "content_modified",
                    "description": format!("Removed external CSS import: {url}"),
                    "node_name": node_name.clone(),
                    "url": url,
                }));
            });
        if url_changed || quoted_changed {
            set_element_text(element, after_quoted);
        }
    }
    for child in &mut element.children {
        if let SvgNode::Element(child_element) = child {
            remove_external_css_imports(child_element, changes);
        }
    }
}

fn remove_external_css_style_attribute_urls(element: &mut SvgElement, changes: &mut Vec<Value>) {
    let node_name = ruby_node_name(element).to_string();
    let style_value = element.attribute("style").map(str::to_string);
    if let Some(style_value) = style_value {
        let (new_style, changed) = css_gsub(&style_value, css_url_match, &mut |url: &str| {
            changes.push(json!({
                "type": "attribute_modified",
                "description": format!(
                    "Removed external URL from style attribute: {url}"
                ),
                "node_name": node_name.clone(),
                "attribute_name": "style",
                "url": url,
            }));
        });
        if changed {
            element.set_attribute("style", &new_style);
        }
    }
    for child in &mut element.children {
        if let SvgNode::Element(child_element) = child {
            remove_external_css_style_attribute_urls(child_element, changes);
        }
    }
}

fn element_text_content(element: &SvgElement) -> String {
    let mut content = String::new();
    collect_element_text(element, &mut content);
    content
}

fn collect_element_text(element: &SvgElement, content: &mut String) {
    for child in &element.children {
        match child {
            SvgNode::Text(text) => content.push_str(&text.0),
            SvgNode::CData(cdata) => content.push_str(cdata),
            SvgNode::Element(child_element) => collect_element_text(child_element, content),
            _ => {}
        }
    }
}

fn set_element_text(element: &mut SvgElement, content: String) {
    element.children.clear();
    if !content.is_empty() {
        element.children.push(SvgNode::Text(SvgText(content)));
    }
}

// The CSS patterns are small ASCII-insensitive matchers mirroring the Ruby
// remediations' regular expressions without a regex dependency:
//
// * `url\s*\(\s*['"]?([^'")\s]+)['"]?\s*\)`
// * `@import\s+url\s*\(\s*['"]?([^'")\s]+)['"]?\s*\)\s*;?\s*\n?`
// * `@import\s+['"]([^'"]+)['"]\s*;?\s*\n?`

struct CssMatch {
    end: usize,
    url: String,
}

fn css_url_allowed(url: &str) -> bool {
    url.is_empty() || url.starts_with("data:") || url.starts_with('#')
}

fn css_gsub(
    input: &str,
    matcher: fn(&str, usize) -> Option<CssMatch>,
    on_removed: &mut dyn FnMut(&str),
) -> (String, bool) {
    let mut output = String::with_capacity(input.len());
    let mut changed = false;
    let mut index = 0;
    while index < input.len() {
        if let Some(found) = matcher(input, index) {
            if css_url_allowed(&found.url) {
                output.push_str(&input[index..found.end]);
            } else {
                changed = true;
                on_removed(&found.url);
            }
            index = found.end;
        } else {
            let character = char_at(input, index).expect("index is on a char boundary");
            output.push(character);
            index += character.len_utf8();
        }
    }
    (output, changed)
}

fn css_url_match(value: &str, start: usize) -> Option<CssMatch> {
    css_url_function_match(value, start)
}

fn css_url_function_match(value: &str, start: usize) -> Option<CssMatch> {
    if !starts_with_ignore_ascii_case(value, start, "url") {
        return None;
    }
    let mut index = start + 3;
    index = skip_css_space(value, index);
    if char_at(value, index) != Some('(') {
        return None;
    }
    index += 1;
    index = skip_css_space(value, index);
    if matches!(char_at(value, index), Some('\'') | Some('"')) {
        index += 1;
    }
    let url_start = index;
    while let Some(character) = char_at(value, index) {
        if character == '\'' || character == '"' || character == ')' || is_css_space(character) {
            break;
        }
        index += character.len_utf8();
    }
    if index == url_start {
        return None;
    }
    let url = value[url_start..index].to_string();
    if matches!(char_at(value, index), Some('\'') | Some('"')) {
        index += 1;
    }
    index = skip_css_space(value, index);
    if char_at(value, index) != Some(')') {
        return None;
    }
    Some(CssMatch {
        end: index + 1,
        url,
    })
}

fn css_import_url_match(value: &str, start: usize) -> Option<CssMatch> {
    if !starts_with_ignore_ascii_case(value, start, "@import") {
        return None;
    }
    let index = skip_css_space_plus(value, start + "@import".len())?;
    let url_match = css_url_function_match(value, index)?;
    Some(CssMatch {
        end: consume_import_trailer(value, url_match.end),
        url: url_match.url,
    })
}

fn css_import_quoted_match(value: &str, start: usize) -> Option<CssMatch> {
    if !starts_with_ignore_ascii_case(value, start, "@import") {
        return None;
    }
    let mut index = skip_css_space_plus(value, start + "@import".len())?;
    let opening = char_at(value, index)?;
    if opening != '\'' && opening != '"' {
        return None;
    }
    index += 1;
    let url_start = index;
    while let Some(character) = char_at(value, index) {
        if character == '\'' || character == '"' {
            break;
        }
        index += character.len_utf8();
    }
    if index == url_start {
        return None;
    }
    let url = value[url_start..index].to_string();
    let closing = char_at(value, index)?;
    if closing != '\'' && closing != '"' {
        return None;
    }
    Some(CssMatch {
        end: consume_import_trailer(value, index + 1),
        url,
    })
}

/// The greedy `\s*;?\s*\n?` tail shared by both import patterns.
fn consume_import_trailer(value: &str, index: usize) -> usize {
    let mut index = skip_css_space(value, index);
    if char_at(value, index) == Some(';') {
        index += 1;
    }
    skip_css_space(value, index)
}

fn skip_css_space(value: &str, mut index: usize) -> usize {
    while let Some(character) = char_at(value, index) {
        if !is_css_space(character) {
            break;
        }
        index += character.len_utf8();
    }
    index
}

fn skip_css_space_plus(value: &str, index: usize) -> Option<usize> {
    let next = skip_css_space(value, index);
    if next == index {
        None
    } else {
        Some(next)
    }
}

fn char_at(value: &str, index: usize) -> Option<char> {
    value.get(index..)?.chars().next()
}

fn starts_with_ignore_ascii_case(value: &str, index: usize, needle: &str) -> bool {
    value.get(index..).is_some_and(|rest| {
        rest.len() >= needle.len()
            && rest.as_bytes()[..needle.len()].eq_ignore_ascii_case(needle.as_bytes())
    })
}

// ---------------------------------------------------------------------------
// The viewBox generation remediation (Ruby: ViewboxRemediation under the
// `base` profile, id `viewbox_generation`).
// ---------------------------------------------------------------------------

/// Generates `viewBox="0 0 W H"` from the root's `width` and `height` when
/// `viewBox` is missing or empty, and repairs a malformed `viewBox` to its
/// numeric values, matching the Ruby `ViewboxRemediation` semantics. Returns
/// the fix record when the attribute changed.
fn remediation_viewbox(root: &mut SvgElement) -> Option<RepairFix> {
    let existing = root.attribute("viewBox").map(str::to_string);
    match existing {
        None => generate_viewbox(root),
        Some(viewbox) if viewbox.is_empty() => generate_viewbox(root),
        Some(viewbox) if is_malformed_viewbox(&viewbox) => fix_malformed_viewbox(root, &viewbox),
        Some(_) => None,
    }
}

fn generate_viewbox(root: &mut SvgElement) -> Option<RepairFix> {
    let width = parse_ruby_float(root.attribute("width")?)?;
    let height = parse_ruby_float(root.attribute("height")?)?;
    let viewbox = format!(
        "0 0 {} {}",
        format_viewbox_number(width),
        format_viewbox_number(height)
    );
    root.set_attribute("viewBox", &viewbox);
    Some(RepairFix {
        code: "viewbox_generation".to_string(),
        message: "Auto-generate viewBox from width/height per RFC 7996 Section 2.1".to_string(),
        details: json!({
            "remediation": "ViewboxRemediation",
            "targets": ["viewbox_required"],
            "changes": [
                {
                    "type": "attribute_added",
                    "message": "The attribute viewBox is required on the root svg element",
                    "node": "svg",
                },
                {
                    "type": "attribute_added",
                    "message": format!(
                        "Trying to put in the attribute with value '{viewbox}'"
                    ),
                    "node": "svg",
                },
            ],
        }),
    })
}

/// `Float(value, exception: false)` semantics for the width/height values
/// repair reads: surrounding whitespace, a sign, underscores between digits
/// and hexadecimal integers are accepted; non-finite values are not.
fn parse_ruby_float(value: &str) -> Option<f64> {
    let trimmed = value.trim_matches(|character: char| character.is_ascii_whitespace());
    if trimmed.is_empty() {
        return None;
    }
    let (sign, unsigned) = match trimmed.as_bytes().first() {
        Some(b'+') => (1.0, &trimmed[1..]),
        Some(b'-') => (-1.0, &trimmed[1..]),
        _ => (1.0, trimmed),
    };
    if let Some(hex) = unsigned
        .strip_prefix("0x")
        .or_else(|| unsigned.strip_prefix("0X"))
    {
        let clean: String = hex.chars().filter(|&character| character != '_').collect();
        let parsed = u128::from_str_radix(&clean, 16).ok()?;
        let number = sign * parsed as f64;
        return number.is_finite().then_some(number);
    }
    let clean: String = trimmed
        .chars()
        .filter(|&character| character != '_')
        .collect();
    let number: f64 = clean.parse().ok()?;
    number.is_finite().then_some(number)
}

/// Formats a viewBox dimension the way Ruby's `ViewboxRemediation` does:
/// integral values without a decimal part, other values in Ruby
/// `Float#to_s` form.
fn format_viewbox_number(value: f64) -> String {
    if value == 0.0 {
        "0".to_string()
    } else if value.fract() == 0.0 {
        format!("{value:.0}")
    } else {
        format_ruby_float(value)
    }
}

/// Whether a non-empty `viewBox` is malformed under the Ruby
/// `ViewboxRemediation` test (`=~ /[()]/ || !~ /^[\d.\s-]+$/`).
fn is_malformed_viewbox(value: &str) -> bool {
    value.contains('(')
        || value.contains(')')
        || !value.chars().all(|character| {
            character.is_ascii_digit()
                || character == '.'
                || character == '-'
                || is_css_space(character)
        })
}

/// Repairs a malformed `viewBox` to its numeric values, matching the Ruby
/// `ViewboxRemediation#fix_malformed_viewbox` semantics (four valid numbers
/// joined as-is, or at least two numbers as `0 0 W H`).
fn fix_malformed_viewbox(root: &mut SvgElement, malformed_value: &str) -> Option<RepairFix> {
    let cleaned: String = malformed_value
        .chars()
        .filter(|&character| character != '(' && character != ')')
        .collect();
    let cleaned = ruby_strip(&cleaned);
    let mut valid_numbers: Vec<f64> = Vec::new();
    for part in split_css_tokens(cleaned) {
        let filtered: String = part
            .chars()
            .filter(|&character| character.is_ascii_digit() || character == '.' || character == '-')
            .collect();
        if filtered.is_empty() {
            continue;
        }
        if let Some(number) = parse_ruby_float(&filtered) {
            valid_numbers.push(number);
        }
    }
    let proper_viewbox = if valid_numbers.len() == 4 {
        valid_numbers
            .iter()
            .map(|&number| format_ruby_float(number))
            .collect::<Vec<_>>()
            .join(" ")
    } else if valid_numbers.len() >= 2 {
        let width = valid_numbers.get(2).copied().unwrap_or(valid_numbers[0]);
        let height = valid_numbers.get(3).copied().unwrap_or(valid_numbers[1]);
        format!(
            "0 0 {} {}",
            format_ruby_float(width),
            format_ruby_float(height)
        )
    } else {
        return None;
    };
    root.set_attribute("viewBox", &proper_viewbox);
    Some(RepairFix {
        code: "viewbox_generation".to_string(),
        message: "Auto-generate viewBox from width/height per RFC 7996 Section 2.1".to_string(),
        details: json!({
            "remediation": "ViewboxRemediation",
            "targets": ["viewbox_required"],
            "changes": [{
                "type": "attribute_modified",
                "message": format!(
                    "Fixed malformed viewBox attribute from '{malformed_value}' to '{proper_viewbox}'"
                ),
                "node": "svg",
            }],
        }),
    })
}

/// Ruby `String#split(/[\s,]+/)` tokens (empty runs are skipped by the
/// caller's numeric filter).
fn split_css_tokens(value: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    for (index, character) in value.char_indices() {
        if is_css_space(character) || character == ',' {
            parts.push(&value[start..index]);
            start = index + character.len_utf8();
        }
    }
    parts.push(&value[start..]);
    parts
}

/// Ruby `Float#to_s` for the finite values the malformed viewBox path reads:
/// `.0` for integral values in the fixed range, scientific notation outside
/// it (`1.0e+15`, `1.0e-05`).
fn format_ruby_float(value: f64) -> String {
    if value == 0.0 {
        return if value.is_sign_negative() {
            "-0.0".to_string()
        } else {
            "0.0".to_string()
        };
    }
    let absolute = value.abs();
    if !(1e-4..1e15).contains(&absolute) {
        let scientific = format!("{value:e}");
        let (mantissa, exponent) = scientific
            .split_once('e')
            .unwrap_or((scientific.as_str(), "0"));
        let mantissa = if mantissa.contains('.') {
            mantissa.to_string()
        } else {
            format!("{mantissa}.0")
        };
        let exponent_value: i32 = exponent.parse().unwrap_or(0);
        let sign = if exponent_value < 0 { '-' } else { '+' };
        let digits = exponent_value.unsigned_abs().to_string();
        let digits = if digits.len() < 2 {
            format!("0{digits}")
        } else {
            digits
        };
        return format!("{mantissa}e{sign}{digits}");
    }
    let fixed = format!("{value}");
    if fixed.contains('.') {
        fixed
    } else {
        format!("{fixed}.0")
    }
}
