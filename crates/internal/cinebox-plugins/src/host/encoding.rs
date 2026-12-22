//! Texts in the encodings sites use.

use std::borrow::Cow;

use encoding_rs::Encoding;
use rquickjs::FromJs;

/// By default damaged data is replaced and the byte order mark is dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, FromJs)]
#[qjs(rename_all = "camelCase")]
pub(super) struct DecodeOptions {
    /// Refuse damaged data.
    pub(super) is_strict: bool,

    /// Leave the byte order mark in the text.
    pub(super) is_mark_kept: bool,
}

/// The name browsers give to the encoding a page calls `label`.
pub(super) fn encoding_name(label: &str) -> Option<String> {
    Encoding::for_label(label.as_bytes()).map(|encoding| encoding.name().to_ascii_lowercase())
}

fn without_mark<'a>(bytes: &'a [u8], encoding: &Encoding) -> &'a [u8] {
    match Encoding::for_bom(bytes) {
        Some((marked, length)) if marked == encoding => &bytes[length..],
        _ => bytes,
    }
}

/// `None` for an unknown encoding, or for damaged data when `is_strict`.
pub(super) fn decode(label: &str, bytes: &[u8], options: DecodeOptions) -> Option<String> {
    let encoding = Encoding::for_label(label.as_bytes())?;
    let bytes = if options.is_mark_kept { bytes } else { without_mark(bytes, encoding) };

    if options.is_strict {
        return encoding.decode_without_bom_handling_and_without_replacement(bytes).map(Cow::into_owned);
    }

    let (text, _) = encoding.decode_without_bom_handling(bytes);
    Some(text.into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_russian_pages_are_read() {
        let bytes = [0xcf, 0xf0, 0xe8, 0xe2, 0xe5, 0xf2];

        assert_eq!(encoding_name("CP1251").as_deref(), Some("windows-1251"));
        assert_eq!(decode("windows-1251", &bytes, DecodeOptions::default()).as_deref(), Some("Привет"));
    }

    #[test]
    fn an_unknown_encoding_is_refused() {
        assert_eq!(decode("klingon", b"a", DecodeOptions::default()), None);
    }

    #[test]
    fn a_byte_order_mark_is_dropped_unless_asked_for() {
        let kept = DecodeOptions { is_mark_kept: true, ..DecodeOptions::default() };

        assert_eq!(decode("utf-8", b"\xef\xbb\xbfa", DecodeOptions::default()).as_deref(), Some("a"));
        assert_eq!(decode("utf-8", b"\xef\xbb\xbfa", kept).as_deref(), Some("\u{feff}a"));
    }

    #[test]
    fn damage_is_replaced_unless_refused() {
        let strict = DecodeOptions { is_strict: true, ..DecodeOptions::default() };

        assert_eq!(decode("utf-8", b"a\xff", DecodeOptions::default()).as_deref(), Some("a\u{fffd}"));
        assert_eq!(decode("utf-8", b"a\xff", strict), None);
    }
}
