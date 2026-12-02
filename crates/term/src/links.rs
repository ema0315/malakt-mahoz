use std::ops::Range;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub url: String,
    pub cells: Vec<(usize, usize)>,
}

pub fn openable(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    ["https://", "http://"]
        .iter()
        .any(|scheme| lower.starts_with(scheme) && lower.len() > scheme.len())
}

fn in_url(c: char) -> bool {
    c.is_ascii_graphic()
        && !matches!(
            c,
            '<' | '>' | '"' | '\'' | '`' | '{' | '}' | '|' | '\\' | '^'
        )
}

pub fn find_urls(text: &[char]) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut ix = 0;
    while ix < text.len() {
        let starts = ["https://", "http://"].iter().find_map(|scheme| {
            let end = ix + scheme.len();
            (end <= text.len()
                && text[ix..end]
                    .iter()
                    .zip(scheme.chars())
                    .all(|(c, s)| c.to_ascii_lowercase() == s))
            .then_some(end)
        });
        let word_before = ix > 0 && text[ix - 1].is_ascii_alphanumeric();
        let Some(body) = starts.filter(|_| !word_before) else {
            ix += 1;
            continue;
        };
        let mut end = body;
        while end < text.len() && in_url(text[end]) {
            end += 1;
        }
        while end > body {
            let last = text[end - 1];
            let unpaired = |open: char, close: char| {
                last == close && {
                    let part = &text[ix..end];
                    part.iter().filter(|&&c| c == close).count()
                        > part.iter().filter(|&&c| c == open).count()
                }
            };
            if matches!(last, '.' | ',' | ';' | ':' | '!' | '?')
                || unpaired('(', ')')
                || unpaired('[', ']')
            {
                end -= 1;
            } else {
                break;
            }
        }
        if end > body {
            found.push(ix..end);
        }
        ix = end.max(ix + 1);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn urls(text: &str) -> Vec<String> {
        let chars: Vec<char> = text.chars().collect();
        find_urls(&chars)
            .into_iter()
            .map(|range| chars[range].iter().collect())
            .collect()
    }

    #[test]
    fn urls_are_found_in_a_line() {
        assert_eq!(
            urls("see https://ij8nrifm.example/a?b=1#c and http://x.test"),
            ["https://ij8nrifm.example/a?b=1#c", "http://x.test"]
        );
        assert_eq!(
            urls("HTTPS://ij8nrifm.example/"),
            ["HTTPS://ij8nrifm.example/"]
        );
    }

    #[test]
    fn trailing_punctuation_and_unpaired_brackets_are_left_out() {
        assert_eq!(
            urls("https://ij8nrifm.example."),
            ["https://ij8nrifm.example"]
        );
        assert_eq!(
            urls("(https://ij8nrifm.example)"),
            ["https://ij8nrifm.example"]
        );
        assert_eq!(
            urls("[a](https://ij8nrifm.example/x)"),
            ["https://ij8nrifm.example/x"]
        );
        assert_eq!(
            urls("https://yh5hcygf.example/wiki/Rust_(language)"),
            ["https://yh5hcygf.example/wiki/Rust_(language)"]
        );
        assert_eq!(
            urls("<https://ij8nrifm.example>"),
            ["https://ij8nrifm.example"]
        );
        assert_eq!(
            urls("\"https://ij8nrifm.example\","),
            ["https://ij8nrifm.example"]
        );
    }

    #[test]
    fn japanese_text_ends_a_url() {
        assert_eq!(
            urls("https://ij8nrifm.example/です"),
            ["https://ij8nrifm.example/"]
        );
        assert_eq!(
            urls("「https://ij8nrifm.example」"),
            ["https://ij8nrifm.example"]
        );
    }

    #[test]
    fn a_scheme_alone_or_in_a_word_is_not_a_url() {
        assert!(urls("https://").is_empty());
        assert!(urls("https://.").is_empty());
        assert!(urls("xhttps://ij8nrifm.example").is_empty());
        assert!(urls("ftp://ij8nrifm.example").is_empty());
    }

    #[test]
    fn only_web_urls_are_opened() {
        assert!(openable("https://ij8nrifm.example"));
        assert!(openable("HTTP://ij8nrifm.example"));
        assert!(!openable("https://"));
        assert!(!openable("file:///etc/passwd"));
        assert!(!openable("javascript:alert(1)"));
    }
}
