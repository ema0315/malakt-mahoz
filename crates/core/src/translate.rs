use crate::weblink::is_web;
use malakt_words::{mark, tell};

pub const TRANSLATE_LABEL: &str = mark!("ページを翻訳");
pub const ORIGINAL_LABEL: &str = mark!("原文に戻す");
pub const PAGE_SCRIPT: &str = include_str!("translate_page.js");

pub fn page_call(call: &str) -> String {
    format!("{PAGE_SCRIPT};window.__malaktTranslation.{call}")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Service {
    pub entry: &'static str,
    pub proxy_suffix: &'static str,
}

pub const GOOGLE: Service = Service {
    entry: "https://translate.google.com/translate",
    proxy_suffix: ".translate.goog",
};

thread_local! {
    static SERVICE: std::cell::Cell<Service> = const { std::cell::Cell::new(GOOGLE) };
}

pub fn use_service(service: Service) {
    SERVICE.set(service);
}

fn service() -> Service {
    SERVICE.get()
}

pub fn label(url: &str) -> &'static str {
    if original(url).is_some() {
        tell(ORIGINAL_LABEL)
    } else {
        tell(TRANSLATE_LABEL)
    }
}

pub fn state_label(translated: bool) -> &'static str {
    if translated {
        tell(ORIGINAL_LABEL)
    } else {
        tell(TRANSLATE_LABEL)
    }
}

pub fn page_menu_label(url: &str) -> Option<&'static str> {
    can_toggle(url).then(|| label(url))
}

pub fn can_toggle(url: &str) -> bool {
    toggled(url).is_some()
}

pub fn toggled(url: &str) -> Option<String> {
    original(url).or_else(|| translated(url))
}

pub fn translated(url: &str) -> Option<String> {
    let url = url.trim();
    if !is_web(url) || original(url).is_some() {
        return None;
    }
    let shown = malakt_words::shown().code();
    Some(format!(
        "{}?sl=auto&tl={shown}&hl={shown}&u={}",
        service().entry,
        encode(url)
    ))
}

pub fn original(url: &str) -> Option<String> {
    let url = url.trim();
    let service = service();
    if let Some(query) =
        strip_prefix_ignore_case(url, service.entry).and_then(|r| r.strip_prefix('?'))
    {
        let query = query.split('#').next().unwrap_or(query);
        return query
            .split('&')
            .find_map(|pair| pair.strip_prefix("u="))
            .map(decode)
            .filter(|u| is_web(u));
    }
    let rest = strip_prefix_ignore_case(url, "https://")?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (host, tail) = rest.split_at(end);
    let host = host.to_ascii_lowercase();
    let prefix = host.strip_suffix(service.proxy_suffix)?;
    let (before_fragment, fragment) = match tail.find('#') {
        Some(at) => tail.split_at(at),
        None => (tail, ""),
    };
    let (path, query) = match before_fragment.split_once('?') {
        Some((path, query)) => (path, query),
        None => (before_fragment, ""),
    };
    let mut kept = Vec::new();
    let (mut encodings, mut host_prefix, mut scheme) = ("", "", "https");
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        match key {
            "_x_tr_enc" => encodings = value,
            "_x_tr_hp" => host_prefix = value,
            "_x_tr_sch" if value == "http" => scheme = "http",
            _ if key.starts_with("_x_tr_") => {}
            _ => kept.push(pair),
        }
    }
    let host = decode_host(prefix, &decode(host_prefix), encodings);
    let query = if kept.is_empty() {
        String::new()
    } else {
        format!("?{}", kept.join("&"))
    };
    Some(format!("{scheme}://{host}{path}{query}{fragment}"))
}

fn decode_host(prefix: &str, host_prefix: &str, encodings: &str) -> String {
    let flags: Vec<&str> = encodings.split(',').collect();
    let mut name = format!("{host_prefix}{prefix}");
    if flags.contains(&"1") {
        if let Some(rest) = name.strip_prefix("1-") {
            name = rest.to_owned();
        }
    }
    let mut idn = false;
    if flags.contains(&"0") {
        if let Some(rest) = name.strip_prefix("0-") {
            name = rest.to_owned();
            idn = true;
        }
    }
    let chars: Vec<char> = name.chars().collect();
    let word = |c: Option<&char>| c.is_some_and(|c| c.is_alphanumeric() || *c == '_');
    let dotted: String = chars
        .iter()
        .enumerate()
        .map(|(i, &c)| {
            let single = c == '-' && i > 0 && word(chars.get(i - 1)) && word(chars.get(i + 1));
            if single {
                '.'
            } else {
                c
            }
        })
        .collect();
    let host = dotted.replace("--", "-");
    if idn {
        format!("xn--{host}")
    } else {
        host
    }
}

fn strip_prefix_ignore_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &text[prefix.len()..])
}

fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 3);
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes
            .get(i + 1..i + 3)
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match (bytes[i], hex) {
            (b'%', Some(byte)) => {
                out.push(byte);
                i += 3;
            }
            (b'+', _) => {
                out.push(b' ');
                i += 1;
            }
            (byte, _) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::{
        label, original, page_menu_label, toggled, translated, use_service, Service,
        ORIGINAL_LABEL, TRANSLATE_LABEL,
    };

    const PAGE: &str = "https://q7xk2mvp-ij8n.example/a/b?k=v#top";

    fn fake_service() {
        use_service(Service {
            entry: "https://w4tz9k.example/translate",
            proxy_suffix: ".w4tz9k.example",
        });
    }

    #[test]
    fn translating_a_page_opens_it_through_the_translation_site() {
        fake_service();
        assert_eq!(
            translated(PAGE).as_deref(),
            Some(
                "https://w4tz9k.example/translate?sl=auto&tl=ja&hl=ja&u=https%3A%2F%2Fq7xk2mvp-ij8n.example%2Fa%2Fb%3Fk%3Dv%23top"
            )
        );
        assert_eq!(label(PAGE), TRANSLATE_LABEL);
    }

    #[test]
    fn a_page_on_the_way_to_the_translation_returns_to_the_page() {
        fake_service();
        let on_the_way = translated(PAGE).unwrap();
        assert_eq!(original(&on_the_way).as_deref(), Some(PAGE));
        assert_eq!(toggled(&on_the_way).as_deref(), Some(PAGE));
        assert_eq!(label(&on_the_way), ORIGINAL_LABEL);
    }

    #[test]
    fn a_translated_page_returns_to_the_page_it_shows() {
        fake_service();
        let shown = "https://q7xk2mvp--ij8n-example.w4tz9k.example/a/b?k=v&_x_tr_sl=auto&_x_tr_tl=ja&_x_tr_hl=ja#top";
        assert_eq!(original(shown).as_deref(), Some(PAGE));
        assert_eq!(toggled(shown).as_deref(), Some(PAGE));
        assert_eq!(translated(shown), None);
        assert_eq!(label(shown), ORIGINAL_LABEL);
    }

    #[test]
    fn a_translated_page_keeps_the_host_prefix_and_the_plain_scheme() {
        fake_service();
        let shown =
            "https://ij8n-example.w4tz9k.example/?_x_tr_hp=q7xk2mvp-&_x_tr_sch=http&_x_tr_sl=auto";
        assert_eq!(
            original(shown).as_deref(),
            Some("http://q7xk2mvp.ij8n.example/")
        );
    }

    #[test]
    fn a_page_that_is_not_on_the_web_has_nothing_to_translate() {
        fake_service();
        assert_eq!(toggled("about:blank"), None);
        assert_eq!(toggled("file:///q7xk2mvp.html"), None);
    }

    #[test]
    fn the_page_menu_offers_translating_and_returning() {
        fake_service();
        assert_eq!(page_menu_label(PAGE), Some(TRANSLATE_LABEL));
        let shown = "https://q7xk2mvp--ij8n-example.w4tz9k.example/a/b?k=v&_x_tr_sl=auto#top";
        assert_eq!(page_menu_label(shown), Some(ORIGINAL_LABEL));
        assert_eq!(page_menu_label("about:blank"), None);
    }
}
