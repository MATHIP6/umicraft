// SPDX-License-Identifier: MIT OR Apache-2.0

//! Fixed-length hexadecimal decoding for digests, keys and signatures.

use crate::error::{LauncherError, LauncherResult};

/// Decodes exactly `N` bytes from `text`, ignoring surrounding whitespace (a
/// signature file usually ends with a newline). Upper and lower case are accepted.
///
/// # Errors
///
/// [`LauncherError::InvalidHex`] when the trimmed text is not `2 * N` hex digits.
pub(crate) fn decode_fixed<const N: usize>(
    text: &str,
    what: &'static str,
) -> LauncherResult<[u8; N]> {
    let invalid = || LauncherError::InvalidHex {
        what,
        expected_len: 2 * N,
    };
    let digits = text.trim().as_bytes();
    if digits.len() != 2 * N {
        return Err(invalid());
    }
    let mut bytes = [0u8; N];
    for (byte, pair) in bytes.iter_mut().zip(digits.chunks_exact(2)) {
        let high = nibble(pair[0]).ok_or_else(invalid)?;
        let low = nibble(pair[1]).ok_or_else(invalid)?;
        *byte = (high << 4) | low;
    }
    Ok(bytes)
}

/// Encodes `bytes` as lowercase hex.
pub(crate) fn encode(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push(char::from(DIGITS[usize::from(byte >> 4)]));
        text.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    text
}

fn nibble(digit: u8) -> Option<u8> {
    match digit {
        b'0'..=b'9' => Some(digit - b'0'),
        b'a'..=b'f' => Some(digit - b'a' + 10),
        b'A'..=b'F' => Some(digit - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_accepts_both_cases_and_a_trailing_newline() {
        let bytes = [0x00, 0x7f, 0xab, 0xff];
        assert_eq!(encode(&bytes), "007fabff");
        assert_eq!(decode_fixed::<4>("007FabFF\n", "test").ok(), Some(bytes));
    }

    #[test]
    fn rejects_wrong_length_and_non_hex_digits() {
        assert!(decode_fixed::<2>("abc", "test").is_err());
        assert!(decode_fixed::<2>("abcdef", "test").is_err());
        assert!(decode_fixed::<2>("abcg", "test").is_err());
        // A multi-byte character must not be split into fake digits.
        assert!(decode_fixed::<2>("ab\u{e9}", "test").is_err());
    }
}
