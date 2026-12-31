//! Minimal RFC 4648 standard base64 for the MCP tool boundary.
//!
//! MCP carries file bytes as JSON strings, so the tool arguments and results
//! encode them with the standard base64 alphabet (`A-Z`, `a-z`, `0-9`, `+`,
//! `/`) and `=` padding. The hub crate has no base64 dependency, and this
//! module keeps the MCP server's dependency set minimal: encode and a
//! tolerant decoder that ignores ASCII whitespace.

use std::fmt;

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// A base64 decoding failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Base64Error {
    message: String,
}

impl Base64Error {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for Base64Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for Base64Error {}

/// Encodes `bytes` as standard base64 with `=` padding.
///
/// # Examples
///
/// ```
/// assert_eq!(claricle_mcp::base64::encode(b"foobar"), "Zm9vYmFy");
/// ```
#[must_use]
pub fn encode(bytes: &[u8]) -> String {
    let mut encoded = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let first = u32::from(chunk[0]);
        let second = chunk.get(1).copied().map(u32::from);
        let third = chunk.get(2).copied().map(u32::from);
        let quantum = (first << 16) | (second.unwrap_or(0) << 8) | third.unwrap_or(0);
        encoded.push(ALPHABET[((quantum >> 18) & 0x3f) as usize] as char);
        encoded.push(ALPHABET[((quantum >> 12) & 0x3f) as usize] as char);
        if second.is_some() {
            encoded.push(ALPHABET[((quantum >> 6) & 0x3f) as usize] as char);
        } else {
            encoded.push('=');
        }
        if third.is_some() {
            encoded.push(ALPHABET[(quantum & 0x3f) as usize] as char);
        } else {
            encoded.push('=');
        }
    }
    encoded
}

/// Decodes standard base64 (with or without `=` padding; ASCII whitespace
/// is ignored).
///
/// # Errors
///
/// Returns [`Base64Error`] for a character outside the standard alphabet, a
/// misplaced or excessive `=`, or a truncated quantum.
pub fn decode(input: &str) -> Result<Vec<u8>, Base64Error> {
    let mut cleaned: Vec<u8> = input
        .bytes()
        .filter(|byte| !byte.is_ascii_whitespace())
        .collect();
    if cleaned.is_empty() {
        return Ok(Vec::new());
    }
    let padding = cleaned.iter().rev().take_while(|&&b| b == b'=').count();
    if padding > 2 {
        return Err(Base64Error::new("invalid base64: too much padding"));
    }
    if padding > 0 && !cleaned.len().is_multiple_of(4) {
        return Err(Base64Error::new(
            "invalid base64: padding does not align to a 4-character quantum",
        ));
    }
    cleaned.truncate(cleaned.len() - padding);
    let remainder = cleaned.len() % 4;
    if remainder == 1 {
        return Err(Base64Error::new("invalid base64: truncated quantum"));
    }
    if (padding == 1 && remainder != 3) || (padding == 2 && remainder != 2) {
        return Err(Base64Error::new(
            "invalid base64: wrong padding for the final quantum",
        ));
    }
    let mut decoded = Vec::with_capacity(cleaned.len() / 4 * 3 + 2);
    let mut index = 0;
    while index < cleaned.len() {
        let take = (cleaned.len() - index).min(4);
        let mut values = [0u32; 4];
        for (offset, slot) in values.iter_mut().enumerate().take(take) {
            let byte = cleaned[index + offset];
            *slot = sextet(byte).ok_or_else(|| {
                Base64Error::new(format!(
                    "invalid base64 character at offset {}",
                    index + offset
                ))
            })?;
        }
        decoded.push(((values[0] << 2) | (values[1] >> 4)) as u8);
        if take >= 3 {
            decoded.push(((values[1] << 4) | (values[2] >> 2)) as u8);
        }
        if take == 4 {
            decoded.push(((values[2] << 6) | values[3]) as u8);
        }
        index += take;
    }
    Ok(decoded)
}

fn sextet(byte: u8) -> Option<u32> {
    match byte {
        b'A'..=b'Z' => Some(u32::from(byte - b'A')),
        b'a'..=b'z' => Some(u32::from(byte - b'a') + 26),
        b'0'..=b'9' => Some(u32::from(byte - b'0') + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{decode, encode};

    /// The RFC 4648 section 10 test vectors.
    const VECTORS: [(&str, &str); 7] = [
        ("", ""),
        ("f", "Zg=="),
        ("fo", "Zm8="),
        ("foo", "Zm9v"),
        ("foob", "Zm9vYg=="),
        ("fooba", "Zm9vYmE="),
        ("foobar", "Zm9vYmFy"),
    ];

    #[test]
    fn rfc4648_vectors_round_trip() {
        for (plain, encoded) in VECTORS {
            assert_eq!(encode(plain.as_bytes()), encoded, "encode {plain:?}");
            assert_eq!(
                decode(encoded).expect("a valid vector decodes"),
                plain.as_bytes(),
                "decode {encoded:?}"
            );
        }
    }

    #[test]
    fn all_byte_values_round_trip() {
        let bytes: Vec<u8> = (0..=255).collect();
        let encoded = encode(&bytes);
        assert!(encoded.len().is_multiple_of(4));
        assert_eq!(decode(&encoded).expect("encoded bytes decode"), bytes);
    }

    #[test]
    fn whitespace_and_unpadded_input_are_accepted() {
        assert_eq!(
            decode(" Zm9v\nYmFy\r\n").expect("whitespace is ignored"),
            b"foobar"
        );
        assert_eq!(
            decode("Zm9vYg").expect("missing padding is accepted"),
            b"foob"
        );
        assert_eq!(decode("Zg").expect("missing padding is accepted"), b"f");
    }

    #[test]
    fn malformed_input_is_rejected() {
        for input in [
            "A",         // one sextet cannot form a byte
            "AAAAA",     // 5 characters: truncated final quantum
            "AA=A",      // '=' in the middle
            "A===",      // too much padding
            "Zm9v====",  // too much padding
            "Zm9vY===",  // padding not aligned
            "Zg=",       // padding does not align to four characters
            "Zm9vYmFy!", // character outside the alphabet
            "Zm9vYmFy\u{00e9}",
        ] {
            assert!(decode(input).is_err(), "{input:?} should be rejected");
        }
    }
}
