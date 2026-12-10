pub const MAX_URLS: usize = 50;
pub const MAX_URL_CHARS: usize = 2048;

pub fn clean(input: &str) -> Option<String> {
    let text = input.trim();
    if text.is_empty()
        || text.chars().count() > MAX_URL_CHARS
        || text.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return None;
    }
    if let Some((scheme, rest)) = text.split_once("://") {
        let mut chars = scheme.chars();
        let scheme_ok = chars.next().is_some_and(|c| c.is_ascii_alphabetic())
            && chars.all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c));
        return (scheme_ok && !rest.is_empty()).then(|| text.to_owned());
    }
    let host = text.split(['/', '?', '#']).next().unwrap_or_default();
    let looks_like_host = (host.contains('.') || host.starts_with("localhost"))
        && !host.starts_with('.')
        && !host.ends_with('.')
        && !host.contains("..");
    if !looks_like_host {
        return None;
    }
    let lower = host.to_ascii_lowercase();
    let local = lower.starts_with("localhost") || lower.starts_with("127.");
    Some(format!("{}://{text}", if local { "http" } else { "https" }))
}

pub fn split(text: &str) -> Vec<&str> {
    text.split_whitespace().collect()
}

pub fn found(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for url in split(text).into_iter().filter_map(clean) {
        if !out.contains(&url) {
            out.push(url);
        }
    }
    out
}

pub fn clean_all(urls: &[String]) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    let mut bad: Vec<&str> = Vec::new();
    for url in urls {
        if url.trim().is_empty() {
            continue;
        }
        match clean(url) {
            Some(url) if !out.contains(&url) => out.push(url),
            Some(_) => {}
            None => bad.push(url.trim()),
        }
    }
    if !bad.is_empty() {
        let names: Vec<String> = bad.iter().map(|b| format!("「{}」", clip(b))).collect();
        return Err(format!("URL ではありません: {}", names.join("")));
    }
    if out.len() > MAX_URLS {
        return Err(format!("URL は 1 つのタスクに {MAX_URLS} 個までです"));
    }
    Ok(out)
}

pub fn readable(url: &str) -> String {
    let bytes = url.as_bytes();
    let mut out = String::with_capacity(url.len());
    let mut i = 0;
    while i < bytes.len() {
        let start = i;
        let mut run = Vec::new();
        while let Some(byte) = escaped_high_byte(bytes, i) {
            run.push(byte);
            i += 3;
        }
        if run.is_empty() {
            let ch = url[i..].chars().next().unwrap_or_default();
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }
        match String::from_utf8(run) {
            Ok(text) => out.push_str(&text),
            Err(_) => out.push_str(&url[start..i]),
        }
    }
    out
}

fn escaped_high_byte(bytes: &[u8], at: usize) -> Option<u8> {
    let hex = bytes.get(at + 1..at + 3)?;
    if bytes[at] != b'%' {
        return None;
    }
    let byte = u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()?;
    (byte >= 0x80).then_some(byte)
}

fn clip(text: &str) -> String {
    const MAX: usize = 60;
    if text.chars().count() <= MAX {
        text.to_owned()
    } else {
        let head: String = text.chars().take(MAX).collect();
        format!("{head}…")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_keep_their_scheme_and_get_https_when_left_out() {
        assert_eq!(
            clean("  https://github.com/a/b/pull/1 ").as_deref(),
            Some("https://github.com/a/b/pull/1")
        );
        assert_eq!(
            clean("github.com/a/b").as_deref(),
            Some("https://github.com/a/b")
        );
        assert_eq!(
            clean("localhost:3000/x").as_deref(),
            Some("http://localhost:3000/x")
        );
        assert_eq!(
            clean("malakt-mahoz://task/01ABC").as_deref(),
            Some("malakt-mahoz://task/01ABC")
        );
        assert_eq!(
            clean("https://てい.jp/ページ").as_deref(),
            Some("https://てい.jp/ページ")
        );
    }

    #[test]
    fn found_picks_the_urls_out_of_dropped_text() {
        assert_eq!(
            found("吾輩は猫である。 https://q7xk2mvp.example/a\nw3nd8r.example/b https://q7xk2mvp.example/a"),
            ["https://q7xk2mvp.example/a", "https://w3nd8r.example/b"]
        );
        assert!(found("吾輩は猫である。名前はまだ無い。").is_empty());
    }

    #[test]
    fn words_and_broken_urls_are_not_urls() {
        for text in [
            "",
            "   ",
            "メモ",
            "hello",
            "a b.com",
            "://x",
            "1http://x",
            "https://",
            ".com",
            "example.",
            "a..b",
        ] {
            assert_eq!(clean(text), None, "{text:?}");
        }
        let long = format!("https://yhddt7os.example/{}", "x".repeat(MAX_URL_CHARS));
        assert_eq!(clean(&long), None);
    }

    #[test]
    fn pasted_text_is_split_on_spaces_and_lines() {
        assert_eq!(
            split(" https://yhddt7os.example\nhttps://l560ss7h.example\t i14ookg7.example "),
            [
                "https://yhddt7os.example",
                "https://l560ss7h.example",
                "i14ookg7.example"
            ]
        );
        assert!(split("  \n").is_empty());
    }

    #[test]
    fn lists_keep_order_drop_duplicates_and_name_every_bad_entry() {
        let urls = |items: &[&str]| items.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            clean_all(&urls(&[
                "l560ss7h.example",
                "https://yhddt7os.example",
                " ",
                "https://l560ss7h.example"
            ]))
            .unwrap(),
            ["https://l560ss7h.example", "https://yhddt7os.example"]
        );
        let err = clean_all(&urls(&["https://yhddt7os.example", "メモ", "x y"])).unwrap_err();
        assert_eq!(err, "URL ではありません: 「メモ」「x y」");
        let many: Vec<String> = (0..=MAX_URLS)
            .map(|i| format!("https://yhddt7os.example/{i}"))
            .collect();
        assert!(clean_all(&many).unwrap_err().contains("50 個まで"));
        assert_eq!(clean_all(&many[..MAX_URLS]).unwrap().len(), MAX_URLS);
    }

    #[test]
    fn readable_urls_show_escaped_japanese_as_letters_and_keep_ascii_escapes() {
        assert_eq!(
            readable("https://q7xk2mvp.example/%E5%90%BE%E8%BC%A9?q=a%20b&r=%E7%8C%AB#%E5%90%8D"),
            "https://q7xk2mvp.example/吾輩?q=a%20b&r=猫#名"
        );
        assert_eq!(
            readable("https://q7xk2mvp.example/zr4w"),
            "https://q7xk2mvp.example/zr4w"
        );
    }

    #[test]
    fn リンクの長さは上限ちょうどまで使える() {
        let base = "https://a.example/";
        let pad = |n: usize| format!("{base}{}", "x".repeat(n - base.len()));
        assert!(clean(&pad(MAX_URL_CHARS)).is_some());
        assert!(clean(&pad(MAX_URL_CHARS + 1)).is_none());
    }
}
