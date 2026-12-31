//! Deterministic SVG repair (claricle/claricle#216).
//!
//! The hub's repair entry point applies Claricle's own deterministic
//! well-formedness pre-pass — XML 1.0 illegal characters removed, leading
//! whitespace before an XML declaration removed, a missing or empty root
//! SVG namespace declaration added — and then, through the `eikogram-svg`
//! model, the profile `base` viewBox generation remediation (a root `svg`
//! with `width` and `height` and no `viewBox` gets `viewBox="0 0 W H"`).
//! The fix codes and their details match the Ruby implementation:
//!
//! * `svg.illegal_character_removed`
//! * `svg.xml_declaration_position`
//! * `svg.namespace_declaration_added`
//! * `viewbox_generation` (the `base` profile's `ViewboxRemediation` id)
//!
//! Repair is SVG-only, no-op repairs return the input bytes verbatim, and
//! the document is re-serialized through the `eikogram-svg` serializer only
//! when the model remediation changed the document.

use eikogram_svg::{Document as SvgDocument, Element as SvgElement, Profile as SvgProfile};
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
/// 2. The `base` profile viewBox generation: a root `svg` element with
///    `width` and `height` and a missing or empty `viewBox` gets
///    `viewBox="0 0 W H"`.
///
/// A no-op repair returns the input bytes verbatim (`changed == false`,
/// `fixes` empty). The document is re-serialized through the `eikogram-svg`
/// serializer only when the viewBox remediation changed the model; pre-pass
/// fixes alone return the pre-pass bytes. Malformed SVG (including a parse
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

    if let Some(fix) = generate_viewbox(root) {
        fixes.push(fix);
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
// The viewBox generation remediation (Ruby: ViewboxRemediation under the
// `base` profile, id `viewbox_generation`).
// ---------------------------------------------------------------------------

/// Generates `viewBox="0 0 W H"` from the root's `width` and `height` when
/// `viewBox` is missing or empty, matching the Ruby `ViewboxRemediation`
/// semantics. Returns the fix record when the attribute changed.
fn generate_viewbox(root: &mut SvgElement) -> Option<RepairFix> {
    if root
        .attribute("viewBox")
        .is_some_and(|existing| !existing.is_empty())
    {
        return None;
    }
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
/// integral values without a decimal part, other values in Rust's shortest
/// round-trip decimal form.
fn format_viewbox_number(value: f64) -> String {
    if value == 0.0 {
        "0".to_string()
    } else if value.fract() == 0.0 {
        format!("{value:.0}")
    } else {
        format!("{value}")
    }
}
