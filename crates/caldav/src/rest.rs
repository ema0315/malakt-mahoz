use malakt_words::say;
use std::time::Duration;

use serde_json::Value;

const TIMEOUT: Duration = Duration::from_secs(30);
const RETRIES: usize = 4;

pub trait Transport {
    fn call(
        &mut self,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<(u16, Value), String>;
}

pub struct Api {
    agent: ureq::Agent,
    name: &'static str,
    base: String,
    headers: Vec<(&'static str, String)>,
    query: Option<(&'static str, String)>,
    form: bool,
}

pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

pub fn form(body: &Value) -> String {
    let mut parts = Vec::new();
    let text = |v: &Value| match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    for (k, v) in body.as_object().into_iter().flatten() {
        match v {
            Value::Array(items) if items.is_empty() => parts.push(format!("{}=", escape(k))),
            Value::Array(items) => {
                for item in items {
                    parts.push(format!("{}={}", escape(k), escape(&text(item))));
                }
            }
            _ => parts.push(format!("{}={}", escape(k), escape(&text(v)))),
        }
    }
    parts.join("&")
}

impl Api {
    pub fn new(name: &'static str, base: &str, headers: Vec<(&'static str, String)>) -> Self {
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .timeout_global(Some(TIMEOUT))
            .user_agent(concat!("malakt-mahoz/", env!("CARGO_PKG_VERSION")))
            .tls_config(
                ureq::tls::TlsConfig::builder()
                    .root_certs(crate::server_roots())
                    .build(),
            )
            .build()
            .into();
        let mut base = base.trim().to_owned();
        if !base.ends_with('/') {
            base.push('/');
        }
        Api {
            agent,
            name,
            base,
            headers,
            query: None,
            form: false,
        }
    }

    pub fn with_query(mut self, name: &'static str, value: &str) -> Self {
        self.query = Some((name, value.trim().to_owned()));
        self
    }

    pub fn with_form(mut self) -> Self {
        self.form = true;
        self
    }
}

impl Transport for Api {
    fn call(
        &mut self,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<(u16, Value), String> {
        let name = self.name;
        let mut url = format!("{}{path}", self.base);
        if let Some((k, v)) = &self.query {
            let sep = if path.contains('?') { '&' } else { '?' };
            url.push_str(&format!("{sep}{k}={}", escape(v)));
        }
        let content_type = if self.form {
            "application/x-www-form-urlencoded"
        } else {
            "application/json"
        };
        for attempt in 0..=RETRIES {
            let mut builder = ureq::http::Request::builder()
                .method(
                    ureq::http::Method::from_bytes(method.as_bytes()).map_err(|e| e.to_string())?,
                )
                .uri(&url)
                .header("Accept", "application/json")
                .header("Content-Type", content_type);
            for (k, v) in &self.headers {
                builder = builder.header(*k, v);
            }
            let result = match body {
                Some(b) => {
                    let text = if self.form { form(b) } else { b.to_string() };
                    self.agent
                        .run(builder.body(text).map_err(|e| e.to_string())?)
                }
                None => self.agent.run(builder.body(()).map_err(|e| e.to_string())?),
            };
            let mut response = result.map_err(|e| {
                let text = e.to_string();
                let text = match &self.query {
                    Some((_, v)) if !v.is_empty() => text.replace(v.as_str(), "…"),
                    _ => text,
                };
                say!("{name} に接続できませんでした（{text}）", name, text)
            })?;
            let status = response.status().as_u16();
            if status == 429 && attempt < RETRIES {
                let wait = response
                    .headers()
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.trim().parse::<u64>().ok())
                    .unwrap_or(1)
                    .clamp(1, 30);
                std::thread::sleep(Duration::from_secs(wait));
                continue;
            }
            let text = response
                .body_mut()
                .with_config()
                .limit(64 * 1024 * 1024)
                .read_to_string()
                .map_err(|e| say!("{name} の返事を読めませんでした（{e}）", name, e))?;
            let value = if text.trim().is_empty() {
                Value::Null
            } else {
                match serde_json::from_str(&text) {
                    Ok(v) => v,
                    Err(_) if !(200..300).contains(&status) => Value::Null,
                    Err(e) => return Err(say!("{name} の返事を読めませんでした（{e}）", name, e)),
                }
            };
            return Ok((status, value));
        }
        Err(say!("{name} が混んでいて、返事がありません", name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn forms_repeat_arrays_and_escape_text() {
        let body =
            json!({"summary": "会場 & わ", "categoryId[]": [1, 2], "dueDate": null, "n": 1.5});
        let text = form(&body);
        assert!(
            text.contains("summary=%E4%BC%9A%E5%A0%B4%20%26%20%E3%82%8F"),
            "{text}"
        );
        assert!(
            text.contains("categoryId%5B%5D=1&categoryId%5B%5D=2"),
            "{text}"
        );
        assert!(text.split('&').any(|p| p == "dueDate="), "{text}");
        assert!(text.contains("n=1.5"), "{text}");
    }
}
