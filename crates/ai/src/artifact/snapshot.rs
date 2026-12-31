use std::sync::LazyLock;

use base64::Engine as _;
use malakt_words::say;
use regex::{Captures, Regex};
use serde_json::Value;
use url::Url;

pub const ICON: &str = "code-xml";
pub const START: &str = include_str!("snapshot.js");
pub const POLL: &str = "JSON.stringify(window.__malaktShot || null)";

const LIBRARIES: [&str; 3] = ["cdnjs.cloudflare.com", "cdn.jsdelivr.net", "unpkg.com"];
const DEPTH: usize = 4;

static REFS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"url\(\s*(?:"([^"]*)"|'([^']*)'|([^)"'\s]*))\s*\)|@import\s+(?:"([^"]*)"|'([^']*)')"#,
    )
    .expect("CSS url pattern")
});

pub struct Got {
    pub content_type: String,
    pub body: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shot {
    pub html: String,
    pub wants: Vec<String>,
    pub mark: String,
}

type Fetch<'a> = dyn FnMut(&Url) -> Result<Got, String> + 'a;

impl Shot {
    pub fn filled(&self, fetch: &mut Fetch) -> Result<String, String> {
        let mut html = self.html.clone();
        for (at, want) in self.wants.iter().enumerate() {
            let url = Url::parse(want).map_err(|e| unread(want, &e))?;
            let data = embedded(&url, fetch, 0)?;
            html = html.replace(&format!("{}{at};", self.mark), &data);
        }
        Ok(html)
    }
}

pub fn shot(answer: Value) -> Option<Result<Shot, String>> {
    if let Some(error) = answer.get("error").and_then(Value::as_str) {
        return Some(Err(error.to_owned()));
    }
    let html = answer.get("html")?.as_str()?.to_owned();
    let wants = answer
        .get("wants")?
        .as_array()?
        .iter()
        .filter_map(|want| want.as_str().map(str::to_owned))
        .collect();
    let mark = answer.get("mark")?.as_str()?.to_owned();
    Some(Ok(Shot { html, wants, mark }))
}

pub fn polled(raw: &str) -> Option<Result<Shot, String>> {
    let answer = match serde_json::from_str::<Value>(raw) {
        Ok(Value::String(text)) => serde_json::from_str(&text).ok()?,
        Ok(value) => value,
        Err(_) => return None,
    };
    shot(answer)
}

fn unread(url: &str, e: &dyn std::fmt::Display) -> String {
    say!("{url} を読めませんでした: {e}", url, e)
}

fn is_library(url: &Url) -> bool {
    url.scheme() == "https" && url.host_str().is_some_and(|host| LIBRARIES.contains(&host))
}

fn embedded(url: &Url, fetch: &mut Fetch, depth: usize) -> Result<String, String> {
    if !is_library(url) {
        return Ok(url.to_string());
    }
    let got = fetch(url)?;
    let body = match got.content_type.starts_with("text/css") && depth < DEPTH {
        true => inlined(&String::from_utf8_lossy(&got.body), url, fetch, depth + 1)?.into_bytes(),
        false => got.body,
    };
    let data = base64::engine::general_purpose::STANDARD.encode(body);
    let kind: String = got.content_type.split_whitespace().collect();
    let fragment = url.fragment().map(|f| format!("#{f}")).unwrap_or_default();
    Ok(format!("data:{kind};base64,{data}{fragment}"))
}

fn inlined(css: &str, base: &Url, fetch: &mut Fetch, depth: usize) -> Result<String, String> {
    let mut out = String::new();
    let mut from = 0;
    for found in REFS.captures_iter(css) {
        let whole = found.get(0).map_or(from..from, |m| m.range());
        out.push_str(&css[from..whole.start]);
        out.push_str(&replaced(&found, base, fetch, depth)?);
        from = whole.end;
    }
    out.push_str(&css[from..]);
    Ok(out)
}

fn replaced(
    found: &Captures,
    base: &Url,
    fetch: &mut Fetch,
    depth: usize,
) -> Result<String, String> {
    let written = found.get(0).map_or("", |m| m.as_str());
    let Some(target) = (1..=5).find_map(|at| found.get(at)).map(|m| m.as_str()) else {
        return Ok(written.to_owned());
    };
    if target.is_empty() || target.starts_with('#') || target.starts_with("data:") {
        return Ok(written.to_owned());
    }
    let url = base.join(target).map_err(|e| unread(target, &e))?;
    let data = embedded(&url, fetch, depth)?;
    Ok(match written.starts_with("@import") {
        true => format!("@import url(\"{data}\")"),
        false => format!("url(\"{data}\")"),
    })
}

pub fn fetch(url: &Url) -> Result<Got, String> {
    let tls = ureq::tls::TlsConfig::builder()
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_global(Some(std::time::Duration::from_secs(30)))
        .build()
        .into();
    let mut response = agent
        .get(url.as_str())
        .call()
        .map_err(|e| unread(url.as_str(), &e))?;
    let content_type = response
        .headers()
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("application/octet-stream")
        .to_owned();
    let body = response
        .body_mut()
        .with_config()
        .limit(u64::MAX)
        .read_to_vec()
        .map_err(|e| unread(url.as_str(), &e))?;
    Ok(Got { content_type, body })
}

pub fn failed(title: &str, e: &str) -> String {
    say!(
        "アーティファクト「{title}」の表示中のページを HTML にできませんでした: {e}",
        title,
        e
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn got(content_type: &str, body: &str) -> Got {
        Got {
            content_type: content_type.into(),
            body: body.into(),
        }
    }

    fn base64(text: &str) -> String {
        base64::engine::general_purpose::STANDARD.encode(text)
    }

    #[test]
    fn library_styles_go_inside_the_page_with_what_they_point_at() {
        let shot = Shot {
            html: "<style>@import url(\"malakt-embed-h3-0;\");</style>".into(),
            wants: vec!["https://cdn.jsdelivr.net/q7xk2mvp/a.css".into()],
            mark: "malakt-embed-h3-".into(),
        };
        let mut read = Vec::new();
        let filled = shot.filled(&mut |url| {
            read.push(url.to_string());
            Ok(match url.path().ends_with(".css") {
                true => got("text/css; charset=utf-8", "a{src:url(f.woff2)}"),
                false => got("font/woff2", "k3"),
            })
        });
        let css = format!("a{{src:url(\"data:font/woff2;base64,{}\")}}", base64("k3"));
        assert_eq!(
            filled.unwrap(),
            format!(
                "<style>@import url(\"data:text/css;charset=utf-8;base64,{}\");</style>",
                base64(&css)
            )
        );
        assert_eq!(
            read,
            [
                "https://cdn.jsdelivr.net/q7xk2mvp/a.css",
                "https://cdn.jsdelivr.net/q7xk2mvp/f.woff2"
            ]
        );
    }

    #[test]
    fn addresses_outside_the_libraries_stay_as_written() {
        let shot = Shot {
            html: "<img alt=\"malakt-embed-0;\" src=\"malakt-embed-h3-0;\">".into(),
            wants: vec!["https://q7xk2mvp.example/a.png".into()],
            mark: "malakt-embed-h3-".into(),
        };
        let filled = shot.filled(&mut |_| Err("q7".into()));
        assert_eq!(
            filled.unwrap(),
            "<img alt=\"malakt-embed-0;\" src=\"https://q7xk2mvp.example/a.png\">"
        );
    }

    #[test]
    fn an_answer_is_read_both_plain_and_quoted_by_the_web_view() {
        let plain = r#"{"html":"q7","wants":[],"mark":"h3"}"#;
        let quoted = serde_json::to_string(plain).unwrap();
        for raw in [plain, quoted.as_str()] {
            assert_eq!(polled(raw).unwrap().unwrap().html, "q7");
        }
        assert_eq!(polled("\"null\""), None);
    }

    #[test]
    fn the_page_answers_nothing_until_it_is_read() {
        assert_eq!(shot(Value::Null), None);
        assert_eq!(
            shot(serde_json::json!({"html": "<p></p>", "wants": [], "mark": "h3"})),
            Some(Ok(Shot {
                html: "<p></p>".into(),
                wants: Vec::new(),
                mark: "h3".into(),
            }))
        );
        assert_eq!(
            shot(serde_json::json!({"error": "q7"})),
            Some(Err("q7".into()))
        );
    }

    #[test]
    fn styles_that_import_styles_are_followed_only_so_deep() {
        let shot = Shot {
            html: "malakt-embed-h3-0;".into(),
            wants: vec!["https://cdn.jsdelivr.net/q7xk2mvp/a.css".into()],
            mark: "malakt-embed-h3-".into(),
        };
        let mut read = 0;
        shot.filled(&mut |_| {
            read += 1;
            Ok(got("text/css", &format!("@import \"{read}.css\";")))
        })
        .unwrap();
        assert_eq!(read, DEPTH + 1);
    }
}
