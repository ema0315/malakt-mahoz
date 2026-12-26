use malakt_words::say;
use unicode_normalization::{is_nfc_quick, IsNormalized, UnicodeNormalization};

pub fn normalize(input: &str) -> String {
    let s = input.strip_prefix('\u{feff}').unwrap_or(input);
    let needs_nfc = is_nfc_quick(s.chars()) != IsNormalized::Yes;
    let needs_newline = s.contains('\r');
    if !needs_nfc && !needs_newline {
        return s.to_owned();
    }
    let s = if needs_newline {
        s.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        s.to_owned()
    };
    if needs_nfc {
        s.nfc().collect()
    } else {
        s
    }
}

pub fn normalize_line(input: &str) -> String {
    normalize(input).replace('\n', " ").trim().to_owned()
}

pub fn decode_utf8(bytes: &[u8]) -> crate::Result<&str> {
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    std::str::from_utf8(bytes)
        .map_err(|_| crate::Error::Invalid(say!("UTF-8 ではないデータです").into()))
}

pub fn split_list(text: &str) -> Vec<String> {
    text.split(['、', ',', '，'])
        .map(|item| item.trim().to_owned())
        .filter(|item| !item.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nfd_becomes_nfc() {
        assert_eq!(normalize("か\u{3099}"), "が");
    }

    #[test]
    fn crlf_and_cr_become_lf() {
        assert_eq!(normalize("a\r\nb\rc\n"), "a\nb\nc\n");
    }

    #[test]
    fn bom_is_removed() {
        assert_eq!(normalize("\u{feff}abc"), "abc");
        assert_eq!(decode_utf8(&[0xEF, 0xBB, 0xBF, b'a']).unwrap(), "a");
    }

    #[test]
    fn already_normal_is_unchanged() {
        assert_eq!(normalize("たし タスク"), "たし タスク");
    }

    #[test]
    fn line_is_trimmed_and_single_line() {
        assert_eq!(normalize_line("  会場\r\nでも  "), "会場 でも");
    }

    #[test]
    fn non_utf8_is_rejected() {
        assert!(decode_utf8(&[0x82, 0xA0]).is_err());
    }

    #[test]
    fn a_typed_list_splits_at_every_kind_of_comma() {
        assert_eq!(
            split_list("q7xk2m、 t4hz9w,b8n，c5dr "),
            ["q7xk2m", "t4hz9w", "b8n", "c5dr"]
        );
    }
}
