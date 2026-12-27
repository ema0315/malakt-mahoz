use std::collections::BTreeMap;

use malakt_words::say;
use serde::Deserialize;
use serde_json::{json, Value};

pub const MAX_ANSWER_BYTES: usize = 8 * 1024 * 1024;

const METHODS: [&str; 5] = ["GET", "POST", "PUT", "PATCH", "DELETE"];

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ask {
    pub url: String,
    #[serde(default = "get")]
    pub method: String,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default)]
    pub body: Option<String>,
}

fn get() -> String {
    "GET".into()
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Answer {
    pub status: u16,
    pub headers: BTreeMap<String, String>,
    pub body: Vec<u8>,
}

pub type Web = Box<dyn FnMut(&str) -> String + Send>;

pub fn checked(hosts: &[String], input: &str) -> Result<Ask, String> {
    let ask: Ask = serde_json::from_str(input)
        .map_err(|e| say!("request の入力を読めません: {error}", error = e))?;
    if !METHODS.contains(&ask.method.as_str()) {
        return Err(say!(
            "method {method} は使えません",
            method = ask.method.as_str()
        ));
    }
    let url = url::Url::parse(&ask.url)
        .ok()
        .filter(|url| url.scheme() == "https")
        .ok_or_else(|| say!("https の URL にしてください: {url}", url = ask.url.as_str()))?;
    let host = url.host_str().unwrap_or_default();
    if !hosts.iter().any(|allowed| allowed == host) {
        return Err(say!(
            "{host} は plugin.toml の hosts にありません",
            host = host
        ));
    }
    if ask.headers.keys().any(|k| k.eq_ignore_ascii_case("host")) {
        return Err(say!("Host ヘッダーは指定できません").into());
    }
    Ok(Ask {
        url: url.into(),
        ..ask
    })
}

pub fn answer(
    hosts: &[String],
    input: &str,
    send: impl FnOnce(&Ask) -> Result<Answer, String>,
) -> String {
    let answered = checked(hosts, input).and_then(|ask| {
        let got = send(&ask)?;
        if got.body.len() > MAX_ANSWER_BYTES {
            return Err(say!(
                "返事が 8 MB を超えています: {url}",
                url = ask.url.as_str()
            ));
        }
        let body = String::from_utf8(got.body)
            .map_err(|_| say!("返事を文字として読めません: {url}", url = ask.url.as_str()))?;
        Ok(json!({"status": got.status, "headers": got.headers, "body": body}))
    });
    match answered {
        Ok(ok) => json!({ "ok": ok }),
        Err(error) => json!({ "error": error }),
    }
    .to_string()
}

pub fn read(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or(Value::Null)
}

pub fn to(hosts: Vec<String>) -> Web {
    Box::new(move |input| answer(&hosts, input, send))
}

#[cfg(feature = "net")]
fn send(ask: &Ask) -> Result<Answer, String> {
    crate::net::send(malakt_caldav::server_roots(), ask)
}

#[cfg(not(feature = "net"))]
fn send(_: &Ask) -> Result<Answer, String> {
    Err(say!("プラグインからネットワークへは接続できません").into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hosts() -> Vec<String> {
        vec!["q7xk2mvp.example".into()]
    }

    fn told(input: Value) -> Value {
        read(&answer(&hosts(), &input.to_string(), |ask| {
            Ok(Answer {
                status: 201,
                headers: [("x-method".to_owned(), ask.method.clone())].into(),
                body: ask.url.clone().into_bytes(),
            })
        }))
    }

    #[test]
    fn a_listed_host_is_asked_and_its_answer_is_handed_back() {
        let got = told(json!({"url": "https://Q7XK2MVP.example/a", "method": "POST"}));
        assert_eq!(
            got["ok"],
            json!({
                "status": 201,
                "headers": {"x-method": "POST"},
                "body": "https://q7xk2mvp.example/a",
            })
        );
    }

    #[test]
    fn hosts_that_are_not_listed_are_never_asked() {
        for url in [
            "https://h3nd8wzr.example/",
            "https://a.q7xk2mvp.example/",
            "https://q7xk2mvp.example.h3nd8wzr.example/",
            "https://q7xk2mvp.example@h3nd8wzr.example/",
            "https://127.0.0.1/",
            "http://q7xk2mvp.example/",
            "file:///q7xk2mvp",
        ] {
            let refused = answer(&hosts(), &json!({ "url": url }).to_string(), |_| {
                panic!("けは記憶し")
            });
            assert!(read(&refused)["error"].is_string(), "{url}: {refused}");
        }
        let spoofed =
            json!({"url": "https://q7xk2mvp.example/", "headers": {"Host": "k3vn8rtc.example"}});
        assert!(told(spoofed)["error"].is_string());
    }

    #[test]
    fn an_answer_up_to_the_limit_is_handed_back() {
        let ask = json!({"url": "https://q7xk2mvp.example/"}).to_string();
        for (size, fits) in [(MAX_ANSWER_BYTES, true), (MAX_ANSWER_BYTES + 1, false)] {
            let got = answer(&hosts(), &ask, |_| {
                Ok(Answer {
                    body: vec![b'a'; size],
                    ..Answer::default()
                })
            });
            assert_eq!(read(&got)["ok"].is_object(), fits, "{size}");
        }
    }
}
