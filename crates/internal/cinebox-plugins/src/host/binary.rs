//! Bytes written as text: hexadecimal and base64.

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};

const HEX_DIGITS: &[u8; 16] = b"0123456789abcdef";

pub(crate) fn to_hex(bytes: &[u8]) -> String {
    let digits = bytes.iter().flat_map(|byte| [byte >> 4, byte & 0xf]);
    digits.map(|digit| char::from(HEX_DIGITS[usize::from(digit)])).collect()
}

pub(super) fn from_hex(text: &str) -> Option<Vec<u8>> {
    let digits = text.chars().map(|digit| u8::try_from(digit.to_digit(16)?).ok()).collect::<Option<Vec<u8>>>()?;

    let (pairs, []) = digits.as_chunks::<2>() else { return None };

    Some(pairs.iter().map(|[high, low]| (high << 4) | low).collect())
}

pub(super) fn to_base64(bytes: &[u8]) -> String {
    STANDARD.encode(bytes)
}

/// In the alphabet of urls and without padding.
pub(super) fn to_url_base64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

fn to_url_letter(letter: char) -> char {
    match letter {
        '+' => '-',
        '/' => '_',
        _ => letter,
    }
}

/// Either alphabet, with padding or without, on one line or many: sites write it in every way.
pub(super) fn from_base64(text: &str) -> Option<Vec<u8>> {
    let letters = text.chars().filter(|letter| !letter.is_ascii_whitespace());
    let common: String = letters.map(to_url_letter).collect();

    URL_SAFE_NO_PAD.decode(common.trim_end_matches('=')).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_is_read_in_either_case() {
        assert_eq!(from_hex("00fF"), Some(vec![0, 255]));
        assert_eq!(to_hex(&[0, 255]), "00ff");
    }

    #[test]
    fn hex_with_a_missing_or_wrong_digit_is_refused() {
        assert_eq!((from_hex("0"), from_hex("0g")), (None, None));
    }

    #[test]
    fn base64_is_read_as_sites_write_it() {
        for text in ["+/8=", "-_8", "+/\n8"] {
            assert_eq!(from_base64(text), Some(vec![0xfb, 0xff]), "{text}");
        }

        assert_eq!(from_base64("a?b"), None);
    }
}
