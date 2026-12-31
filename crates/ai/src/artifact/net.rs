use base64::Engine as _;
use malakt_core::artifact_net::{origin_of, Cert, Host};
use malakt_core::view::format_bytes;
use malakt_words::{mark, say};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use ureq::tls::{Certificate, ClientCert, PrivateKey, RootCerts, TlsConfig};

use super::FETCH;

const SHOWN_BODY: usize = 4000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    pub url: String,
    pub method: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub status: u16,
    pub status_text: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ask {
    pub artifact: String,
    pub origin: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum State {
    Waiting,
    Sending,
    Done { status: u16, received: usize },
    Failed { error: String },
    Refused,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sent {
    pub n: u64,
    pub artifact: String,
    pub at: i64,
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
    pub sent: usize,
    pub cert: Option<String>,
    pub state: State,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Net {
    pub asks: Vec<Ask>,
    pub hosts: Vec<Host>,
    pub certs: Vec<Cert>,
    pub log: Vec<Sent>,
    pub next: u64,
    pub error: Option<String>,
}

impl Net {
    pub fn ask_of(&self, artifact: &str) -> Option<&Ask> {
        self.asks
            .iter()
            .find(|a| a.artifact.eq_ignore_ascii_case(artifact))
    }

    pub fn hosts_of<'a>(&'a self, artifact: &'a str) -> impl Iterator<Item = &'a Host> + 'a {
        self.hosts
            .iter()
            .filter(move |h| h.artifact_id.eq_ignore_ascii_case(artifact))
    }

    pub fn log_of<'a>(
        &'a self,
        artifact: &'a str,
    ) -> impl DoubleEndedIterator<Item = &'a Sent> + 'a {
        self.log
            .iter()
            .filter(move |s| s.artifact.eq_ignore_ascii_case(artifact))
    }

    pub fn cert_name(&self, id: &str) -> Option<&str> {
        self.certs
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.name.as_str())
    }

    pub fn sent_mut(&mut self, n: u64) -> Option<&mut Sent> {
        self.log.iter_mut().find(|s| s.n == n)
    }
}

pub fn state_label(state: &State) -> (String, bool) {
    match state {
        State::Waiting => (say!("許可待ち").into(), false),
        State::Sending => (say!("送信中").into(), false),
        State::Done { status, received } => (
            format!("{status}　{}", format_bytes(*received as u64)),
            !(200..400).contains(status),
        ),
        State::Failed { .. } => (say!("失敗").into(), true),
        State::Refused => (say!("拒否"; "state").into(), true),
    }
}

pub fn password_name(cert: &str) -> String {
    format!("client-cert-{cert}")
}

pub const PASSWORD_WHAT: &str = mark!("証明書のパスワード");

pub fn fetch_asked(text: &str) -> Option<(u64, Result<Asked, String>)> {
    let asked: Value = serde_json::from_str(text).ok()?;
    if asked.get("name")?.as_str()? != FETCH {
        return None;
    }
    let id = asked.get("id")?.as_u64()?;
    Some((id, read_asked(asked.get("args").unwrap_or(&Value::Null))))
}

fn read_asked(args: &Value) -> Result<Asked, String> {
    let url = args
        .get("url")
        .and_then(Value::as_str)
        .ok_or(say!("url が必要です"))?
        .to_owned();
    if origin_of(&url).is_none() {
        return Err(say!("{url} は http か https の URL ではありません", url));
    }
    let method = args
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or("GET")
        .to_ascii_uppercase();
    let headers = match args.get("headers") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(pairs)) => pairs
            .iter()
            .map(|pair| match pair.as_array().map(Vec::as_slice) {
                Some([Value::String(name), Value::String(value)]) => {
                    Ok((name.clone(), value.clone()))
                }
                _ => Err(say!("headers は [名前, 値] の並びにしてください").to_owned()),
            })
            .collect::<Result<_, _>>()?,
        Some(_) => return Err(say!("headers は [名前, 値] の並びにしてください").into()),
    };
    let body = match args.get("body") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(
            base64::engine::general_purpose::STANDARD
                .decode(text)
                .map_err(|e| say!("body を読めませんでした: {e}", e))?,
        ),
        Some(_) => return Err(say!("body は base64 の文字にしてください").into()),
    };
    Ok(Asked {
        url,
        method,
        headers,
        body,
    })
}

pub fn reply(call: u64, result: &Result<Answer, String>) -> String {
    let value = match result {
        Ok(answer) => json!({ "ok": {
            "status": answer.status,
            "statusText": answer.status_text,
            "headers": answer.headers,
            "body": base64::engine::general_purpose::STANDARD.encode(&answer.body),
        }}),
        Err(error) => json!({ "error": error }),
    };
    format!("window.__malaktData({call}, {value});")
}

pub fn shown_body(body: Option<&[u8]>) -> String {
    let Some(body) = body.filter(|b| !b.is_empty()) else {
        return String::new();
    };
    match std::str::from_utf8(body) {
        Ok(text) if text.chars().count() > SHOWN_BODY => {
            let mut cut: String = text.chars().take(SHOWN_BODY).collect();
            cut.push('…');
            cut
        }
        Ok(text) => text.to_owned(),
        Err(_) => say!("{n} バイトのデータ", n = body.len()),
    }
}

pub struct Identity {
    pub cert: ClientCert,
    pub subject: String,
}

pub fn identity(data: &[u8], password: &str) -> Result<Identity, String> {
    let store = p12_keystore::KeyStore::from_pkcs12(
        data,
        password,
        p12_keystore::Pkcs12ImportPolicy::Relaxed,
    )
    .map_err(p12_error)?;
    let (_, chain) = store
        .private_key_chain()
        .ok_or(say!("p12 に秘密鍵と証明書の組がありません"))?;
    let first = chain
        .certs()
        .first()
        .ok_or(say!("p12 に秘密鍵と組になる証明書がありません"))?;
    let certs: Vec<Certificate<'static>> = chain
        .certs()
        .iter()
        .map(|c| Certificate::from_der(c.as_der()).to_owned())
        .collect();
    let pem = format!(
        "-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n",
        base64::engine::general_purpose::STANDARD.encode(chain.key().as_der())
    );
    let key = PrivateKey::from_pem(pem.as_bytes())
        .map_err(|e| say!("p12 の秘密鍵を読めませんでした: {e}", e))?;
    Ok(Identity {
        cert: ClientCert::new_with_certs(&certs, key),
        subject: first.subject().to_owned(),
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CertTrouble {
    Password,
    Unreadable,
}

impl CertTrouble {
    pub fn headline(self) -> String {
        match self {
            Self::Password => say!("パスワードが違います").into(),
            Self::Unreadable => say!("p12 のファイルを読めませんでした").into(),
        }
    }
}

fn p12_error(error: p12_keystore::error::Error) -> String {
    use p12_keystore::error::Error;
    match error {
        Error::MacError(_) | Error::UnpadError => CertTrouble::Password.headline(),
        Error::UnsupportedEncryptionScheme | Error::UnsupportedMacAlgorithm => {
            say!("この p12 の暗号の形式は読めません").into()
        }
        _ => CertTrouble::Unreadable.headline(),
    }
}

pub fn read_identity(path: &str, password: &str) -> Result<Identity, String> {
    let data =
        std::fs::read(path).map_err(|e| say!("証明書 {path} を読めませんでした: {e}", path, e))?;
    identity(&data, password)
}

pub fn send(asked: &Asked, cert: Option<ClientCert>, roots: RootCerts) -> Result<Answer, String> {
    let tls = TlsConfig::builder()
        .root_certs(roots)
        .client_cert(cert)
        .build();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(tls)
        .http_status_as_error(false)
        .max_redirects(0)
        .build()
        .into();
    let method = ureq::http::Method::from_bytes(asked.method.as_bytes()).map_err(|e| {
        say!(
            "{method} は送れるメソッドではありません: {e}",
            method = asked.method,
            e
        )
    })?;
    let mut request = ureq::http::Request::builder()
        .method(method)
        .uri(&asked.url);
    for (name, value) in &asked.headers {
        request = request.header(name, value);
    }
    let failed =
        |e: &dyn std::fmt::Display| say!("{url} に送れませんでした: {e}", url = asked.url, e);
    let unsent = |e: ureq::Error| {
        say!(
            "{url} に送れませんでした: {e}",
            url = asked.url,
            e = crate::reach::why(&e)
        )
    };
    let response = match &asked.body {
        Some(body) => {
            let request = request.body(body.clone()).map_err(|e| failed(&e))?;
            agent.run(request)
        }
        None => {
            let request = request.body(()).map_err(|e| failed(&e))?;
            agent.run(request)
        }
    };
    let mut response = response.map_err(unsent)?;
    let status = response.status();
    let headers = response
        .headers()
        .iter()
        .map(|(name, value)| {
            (
                name.as_str().to_owned(),
                String::from_utf8_lossy(value.as_bytes()).into_owned(),
            )
        })
        .collect();
    let body = response
        .body_mut()
        .with_config()
        .limit(u64::MAX)
        .read_to_vec()
        .map_err(|e| say!("{name} の返事を読めませんでした: {e}", name = asked.url, e))?;
    Ok(Answer {
        status: status.as_u16(),
        status_text: status.canonical_reason().unwrap_or_default().to_owned(),
        headers,
        body,
    })
}

#[cfg(test)]
mod tests {
    use super::{fetch_asked, reply, shown_body, Answer, Asked, SHOWN_BODY};
    use base64::Engine as _;
    use serde_json::json;

    #[test]
    fn a_fetch_from_the_page_is_read_with_its_headers_and_body() {
        let body = base64::engine::general_purpose::STANDARD.encode("{\"a\":1}");
        let args = json!({"url": "https://q7xk2mvp.example/a", "method": "post", "body": body});
        let mut args = args.as_object().unwrap().clone();
        args.insert(
            "headers".into(),
            json!([["content-type", "application/json"]]),
        );
        let text = json!({"id": 7, "name": "fetch", "args": args}).to_string();
        let (call, asked) = fetch_asked(&text).unwrap();
        assert_eq!(call, 7);
        assert_eq!(
            asked.unwrap(),
            Asked {
                url: "https://q7xk2mvp.example/a".into(),
                method: "POST".into(),
                headers: vec![("content-type".into(), "application/json".into())],
                body: Some(b"{\"a\":1}".to_vec()),
            }
        );
        let get = json!({"id": 8, "name": "fetch", "args": {"url": "http://q7xk2mvp.example"}});
        let (_, asked) = fetch_asked(&get.to_string()).unwrap();
        let asked = asked.unwrap();
        assert_eq!((asked.method.as_str(), asked.body), ("GET", None));
        assert!(fetch_asked(&json!({"id": 9, "name": "list_tasks"}).to_string()).is_none());
    }

    #[test]
    fn only_a_web_url_is_sent() {
        let text = json!({"id": 1, "name": "fetch", "args": {"url": "file:///q7xk2mvp"}});
        let (_, asked) = fetch_asked(&text.to_string()).unwrap();
        assert!(asked.is_err());
    }

    #[test]
    fn the_answer_reaches_the_page_as_base64() {
        let answer = Answer {
            status: 201,
            status_text: "Created".into(),
            headers: vec![("x-q7xk2mvp".into(), "w8dz".into())],
            body: b"q7xk2mvp".to_vec(),
        };
        assert_eq!(
            reply(3, &Ok(answer)),
            "window.__malaktData(3, {\"ok\":{\"status\":201,\"statusText\":\"Created\",\"headers\":[[\"x-q7xk2mvp\",\"w8dz\"]],\"body\":\"cTd4azJtdnA=\"}});"
        );
        assert_eq!(
            reply(4, &Err("w8dz".into())),
            "window.__malaktData(4, {\"error\":\"w8dz\"});"
        );
    }

    #[test]
    fn the_shown_body_is_the_text_or_its_size() {
        assert_eq!(shown_body(None), "");
        assert_eq!(
            shown_body(Some("吾輩は猫である".as_bytes())),
            "吾輩は猫である"
        );
        assert_eq!(shown_body(Some(&[0xff, 0xfe, 0])), "3 バイトのデータ");
        let long = "a".repeat(SHOWN_BODY + 5);
        assert_eq!(
            shown_body(Some(long.as_bytes())).chars().count(),
            SHOWN_BODY + 1
        );
    }

    const PASSWORD: &str = "w8dz3nq7";

    fn fixture(name: &str) -> Vec<u8> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../app/tests/fixtures")
            .join(name);
        std::fs::read(path).unwrap()
    }

    #[test]
    fn a_p12_with_rc2_and_3des_reads_like_one_with_aes() {
        for name in ["legacy.p12", "aes.p12"] {
            let identity = super::identity(&fixture(name), PASSWORD).unwrap();
            assert!(
                identity.subject.contains("q7xk2mvp"),
                "{name}: {}",
                identity.subject
            );
            assert_eq!(identity.cert.certs().len(), 1, "{name}");
        }
        assert_eq!(
            super::identity(&fixture("legacy.p12"), "r4ty9vbn")
                .err()
                .as_deref(),
            Some(&*super::CertTrouble::Password.headline())
        );
        assert_eq!(
            super::identity(b"q7xk2mvp", PASSWORD).err().as_deref(),
            Some(&*super::CertTrouble::Unreadable.headline())
        );
    }

    #[test]
    fn a_certificate_is_named_by_its_id_and_an_unknown_id_has_no_name() {
        let net = super::Net {
            certs: vec![malakt_core::artifact_net::Cert {
                id: "q7xk2mvp".into(),
                name: "r4tn8wzc".into(),
                path: String::new(),
                created_at: 0,
            }],
            ..super::Net::default()
        };
        assert_eq!(net.cert_name("q7xk2mvp"), Some("r4tn8wzc"));
        assert_eq!(net.cert_name("y9fz3wqd"), None);
    }
}
