use malakt_words::say;
use serde_json::Value;

pub const MAX_CHARS: usize = 20_000;

pub const POLL: &str = "JSON.stringify(window.__malaktRead || null)";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Read {
    pub url: String,
    pub script: String,
}

pub fn read(url: String) -> Read {
    Read {
        url,
        script: SCRIPT.to_owned(),
    }
}

const SCRIPT: &str = r#"(() => {
  window.__malaktRead = {
    done: true,
    url: location.href,
    title: document.title,
    text: document.body ? document.body.innerText : ""
  };
})()"#;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Miss<'a> {
    Empty(&'a str),
}

impl Miss<'_> {
    pub fn headline(self) -> String {
        match self {
            Self::Empty(name) => say!("{name} のページに文字がありませんでした", name),
        }
    }

    pub fn shows(self, error: &str) -> bool {
        crate::brief(error) == self.headline()
    }
}

pub fn text(page: &Value) -> Result<String, String> {
    let field = |key: &str| page.get(key).and_then(Value::as_str).unwrap_or_default();
    let (url, title, body) = (field("url"), field("title"), field("text").trim());
    if body.is_empty() {
        return Err(Miss::Empty(url).headline());
    }
    let total = body.chars().count();
    let mut out = format!("{title}\n{url}\n\n");
    out.extend(body.chars().take(MAX_CHARS));
    if total > MAX_CHARS {
        out.push_str(&format!(
            "\n…（全 {total} 文字のうち、はじめの {MAX_CHARS} 文字）"
        ));
    }
    Ok(out)
}

pub fn parse_poll(raw: &str) -> Option<Value> {
    let value = match serde_json::from_str::<Value>(raw).ok()? {
        Value::String(text) => serde_json::from_str(&text).ok()?,
        value => value,
    };
    (value.get("done").and_then(Value::as_bool) == Some(true)).then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_page_becomes_the_text_it_shows() {
        let read = read("https://q7xk2mvp.example/a".into());
        assert_eq!(read.url, "https://q7xk2mvp.example/a");
        assert!(read.script.contains("innerText"));
        let page = |body: &str| json!({"done": true, "url": read.url, "title": "な種族であっ", "text": body});
        assert_eq!(
            text(&page(" 本文 ")).unwrap(),
            "な種族であっ\nhttps://q7xk2mvp.example/a\n\n本文"
        );
        let error = text(&page("")).unwrap_err();
        assert!(Miss::Empty(&read.url).shows(&error), "{error}");
        let long = "吾".repeat(MAX_CHARS + 1);
        let cut = text(&page(&long)).unwrap();
        assert!(cut.contains(&format!("全 {} 文字", MAX_CHARS + 1)));
        assert!(!text(&page(&long[..long.len() - "吾".len()]))
            .unwrap()
            .contains("文字のうち"));
    }

    #[test]
    fn the_poll_waits_until_the_result_is_there() {
        assert_eq!(parse_poll("null"), None);
        assert_eq!(parse_poll(r#""null""#), None);
        assert_eq!(parse_poll(r#""{\"done\":false}""#), None);
        let done = parse_poll(r#""{\"done\":true,\"body\":\"x\"}""#).unwrap();
        assert_eq!(done["body"], "x");
        assert!(parse_poll(r#"{"done":true}"#).is_some());
    }
}
