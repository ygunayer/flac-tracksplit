//! Decoding of CUE sheets, which often use encodings from before Unicode.

use chardetng::{EncodingDetector, Iso2022JpDetection, Utf8Detection};
use encoding_rs::Encoding;

/// Get the names of encodings to choose from when a CUE sheet doesn't use Unicode.
// This isn't a constant, since programs on Windows can't use one that refers to
// statics if this library is linked dynamically.
#[inline(never)]
pub fn encodings() -> [(&'static str, &'static Encoding); 10] {
    [
        ("Western European", encoding_rs::WINDOWS_1252),
        ("Central European", encoding_rs::WINDOWS_1250),
        ("Cyrillic", encoding_rs::WINDOWS_1251),
        ("Greek", encoding_rs::WINDOWS_1253),
        ("Turkish", encoding_rs::WINDOWS_1254),
        ("Baltic", encoding_rs::WINDOWS_1257),
        ("Japanese", encoding_rs::SHIFT_JIS),
        ("Chinese (simplified)", encoding_rs::GBK),
        ("Chinese (traditional)", encoding_rs::BIG5),
        ("Korean", encoding_rs::EUC_KR),
    ]
}

/// Decode the text of a CUE sheet file.
///
/// Unless it uses Unicode, this guesses the encoding if there is none given.
/// Returns the encoding that had to be guessed or given, if any.
pub fn decode_cue_text(
    bytes: &[u8],
    encoding: Option<&'static Encoding>,
) -> (String, Option<&'static Encoding>) {
    if let Some((unicode, _)) = Encoding::for_bom(bytes) {
        return (unicode.decode(bytes).0.into_owned(), None);
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return (text.to_string(), None);
    }
    let encoding = encoding.unwrap_or_else(|| {
        let mut detector = EncodingDetector::new(Iso2022JpDetection::Deny);
        detector.feed(bytes, true);
        detector.guess(None, Utf8Detection::Deny)
    });
    let (text, _) = encoding.decode_without_bom_handling(bytes);
    (text.into_owned(), Some(encoding))
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn unicode_is_recognized() {
        let text = "TITLE \"Käse 東\"";
        let utf16: Vec<u8> = "\u{feff}TITLE \"Käse 東\""
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        // Choosing an encoding has no effect on these:
        for encoding in [None, Some(encoding_rs::SHIFT_JIS)] {
            for bytes in [
                text.as_bytes(),
                &utf16,
                "\u{feff}TITLE \"Käse 東\"".as_bytes(),
            ] {
                assert_eq!(decode_cue_text(bytes, encoding), (text.to_string(), None));
            }
        }
    }

    #[test]
    fn other_encodings_are_guessed_unless_chosen() {
        for (text, encoding) in [
            (
                "PERFORMER \"Þórður Dæmi\"\nTITLE \"Lagið, þú og ég\"",
                encoding_rs::WINDOWS_1252,
            ),
            (
                "PERFORMER \"Пример\"\nTITLE \"Первая песня\"",
                encoding_rs::WINDOWS_1251,
            ),
            (
                "PERFORMER \"架空の歌手\"\nTITLE \"最初のアルバム\"",
                encoding_rs::SHIFT_JIS,
            ),
            (
                "PERFORMER \"Örnek Sanatçı\"\nTITLE \"Birinci Şarkı\"\nTITLE \"İkinci şarkının adı\"",
                encoding_rs::WINDOWS_1254,
            ),
        ] {
            let (bytes, _, unmappable) = encoding.encode(text);
            assert!(!unmappable);
            let expected = (text.to_string(), Some(encoding));
            assert_eq!(decode_cue_text(&bytes, None), expected);
            assert_eq!(decode_cue_text(&bytes, Some(encoding)), expected);
        }
    }
}
