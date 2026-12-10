use std::sync::Arc;

use base64::Engine as _;
use gpui_kit::*;
use malakt_ai::keys::KeyStore;
use malakt_core::artifact_net::{origin_of, Cert, Host};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use ureq::tls::{Certificate, ClientCert, PrivateKey, RootCerts, TlsConfig};

use crate::term::Terms;

pub const FETCH: &str = "fetch";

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

    fn sent_mut(&mut self, n: u64) -> Option<&mut Sent> {
        self.log.iter_mut().find(|s| s.n == n)
    }
}

pub(crate) struct Waiting {
    n: u64,
    page: u64,
    call: u64,
    artifact: String,
    origin: String,
    asked: Asked,
}

pub fn password_name(cert: &str) -> String {
    format!("client-cert-{cert}")
}

const PASSWORD_WHAT: &str = "証明書のパスワード";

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
        .ok_or("url が必要です")?
        .to_owned();
    if origin_of(&url).is_none() {
        return Err(format!("{url} は http か https の URL ではありません"));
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
                _ => Err("headers は [名前, 値] の並びにしてください".to_owned()),
            })
            .collect::<Result<_, _>>()?,
        Some(_) => return Err("headers は [名前, 値] の並びにしてください".into()),
    };
    let body = match args.get("body") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(
            base64::engine::general_purpose::STANDARD
                .decode(text)
                .map_err(|e| format!("body を読めませんでした: {e}"))?,
        ),
        Some(_) => return Err("body は base64 の文字にしてください".into()),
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
        Err(_) => format!("{} バイトのデータ", body.len()),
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
        .ok_or("p12 に秘密鍵と証明書の組がありません")?;
    let first = chain
        .certs()
        .first()
        .ok_or("p12 に秘密鍵と組になる証明書がありません")?;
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
        .map_err(|e| format!("p12 の秘密鍵を読めませんでした: {e}"))?;
    Ok(Identity {
        cert: ClientCert::new_with_certs(&certs, key),
        subject: first.subject().to_owned(),
    })
}

fn p12_error(error: p12_keystore::error::Error) -> String {
    use p12_keystore::error::Error;
    match error {
        Error::MacError(_) | Error::UnpadError => "パスワードが違います".into(),
        Error::UnsupportedEncryptionScheme | Error::UnsupportedMacAlgorithm => {
            "この p12 の暗号の形式は読めません".into()
        }
        _ => "p12 のファイルを読めませんでした".into(),
    }
}

pub fn read_identity(path: &str, password: &str) -> Result<Identity, String> {
    let data = std::fs::read(path).map_err(|e| format!("証明書 {path} を読めませんでした: {e}"))?;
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
    let method = ureq::http::Method::from_bytes(asked.method.as_bytes())
        .map_err(|e| format!("{} は送れるメソッドではありません: {e}", asked.method))?;
    let mut request = ureq::http::Request::builder()
        .method(method)
        .uri(&asked.url);
    for (name, value) in &asked.headers {
        request = request.header(name, value);
    }
    let failed = |e: &dyn std::fmt::Display| format!("{} に送れませんでした: {e}", asked.url);
    let unsent = |e: ureq::Error| format!("{} に送れませんでした: {}", asked.url, send_error(&e));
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
        .map_err(|e| format!("{} の返事を読めませんでした: {e}", asked.url))?;
    Ok(Answer {
        status: status.as_u16(),
        status_text: status.canonical_reason().unwrap_or_default().to_owned(),
        headers,
        body,
    })
}

fn send_error(error: &ureq::Error) -> &'static str {
    let tls = match error {
        ureq::Error::Rustls(e) => Some(e),
        ureq::Error::Io(e) => e.get_ref().and_then(|e| e.downcast_ref::<rustls::Error>()),
        _ => None,
    };
    if let Some(tls) = tls {
        return tls_error(tls);
    }
    match error {
        ureq::Error::HostNotFound => "送り先のホストが見つかりません",
        ureq::Error::Timeout(_) => "時間内に返事がありませんでした",
        ureq::Error::Io(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => {
            "送り先が接続を受け付けませんでした"
        }
        ureq::Error::Io(e) if e.kind() == std::io::ErrorKind::TimedOut => {
            "時間内に返事がありませんでした"
        }
        ureq::Error::ConnectionFailed | ureq::Error::Io(_) => "接続が切れました",
        _ => "送り先と通信できませんでした",
    }
}

fn tls_error(error: &rustls::Error) -> &'static str {
    use rustls::{AlertDescription, CertificateError, Error};
    match error {
        Error::InvalidCertificate(CertificateError::UnknownIssuer) => {
            "サーバーの証明書の発行元を信頼できません"
        }
        Error::InvalidCertificate(CertificateError::Expired) => {
            "サーバーの証明書の期限が切れています"
        }
        Error::InvalidCertificate(
            CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. },
        ) => "サーバーの証明書が送り先の名前と合いません",
        Error::AlertReceived(
            AlertDescription::CertificateRequired
            | AlertDescription::BadCertificate
            | AlertDescription::UnknownCA
            | AlertDescription::CertificateUnknown
            | AlertDescription::CertificateExpired
            | AlertDescription::AccessDenied,
        ) => "サーバーがクライアント証明書を受け付けませんでした",
        _ => "TLS の接続に失敗しました",
    }
}

fn keys(cx: &App) -> Arc<dyn KeyStore> {
    crate::ai::shared(cx).read(cx).key_store()
}

impl Terms {
    pub(crate) fn reload_net(&mut self, cx: &mut Context<Self>) {
        let (hosts, certs) = {
            let store = &self.db.read(cx).store;
            (store.artifact_hosts(), store.client_certs())
        };
        match (hosts, certs) {
            (Ok(hosts), Ok(certs)) => {
                if self.net.hosts != hosts || self.net.certs != certs {
                    self.net.hosts = hosts;
                    self.net.certs = certs;
                    cx.notify();
                }
            }
            (Err(e), _) | (_, Err(e)) => self.fail(
                format!("アーティファクトの通信の許可を読めませんでした: {e}"),
                cx,
            ),
        }
    }

    pub(crate) fn net_fetch(
        &mut self,
        page: u64,
        artifact: String,
        call: u64,
        asked: Result<Asked, String>,
        cx: &mut Context<Self>,
    ) {
        let asked = match asked {
            Ok(asked) => asked,
            Err(error) => return self.net_reply(page, call, &Err(error), cx),
        };
        if !self.db.read(cx).unlocked {
            return self.net_reply(page, call, &Err("アプリがロックされています".into()), cx);
        }
        let Some(origin) = origin_of(&asked.url) else {
            return self.net_reply(page, call, &Err(format!("{} に送れません", asked.url)), cx);
        };
        self.net.next += 1;
        let n = self.net.next;
        self.net.log.push(Sent {
            n,
            artifact: artifact.clone(),
            at: malakt_core::now_ms(),
            method: asked.method.clone(),
            url: asked.url.clone(),
            headers: asked.headers.clone(),
            body: shown_body(asked.body.as_deref()),
            sent: asked.body.as_ref().map_or(0, Vec::len),
            cert: None,
            state: State::Waiting,
        });
        cx.notify();
        let host = self.db.read(cx).store.artifact_host(&artifact, &origin);
        match host {
            Ok(Some(host)) if host.allowed => self.net_run(n, page, call, asked, host.cert_id, cx),
            Ok(Some(_)) => self.net_refuse(n, page, call, &origin, cx),
            Ok(None) => {
                if !self
                    .net
                    .asks
                    .iter()
                    .any(|a| a.artifact.eq_ignore_ascii_case(&artifact) && a.origin == origin)
                {
                    self.net.asks.push(Ask {
                        artifact: artifact.clone(),
                        origin: origin.clone(),
                    });
                }
                self.net_waiting.push(Waiting {
                    n,
                    page,
                    call,
                    artifact,
                    origin,
                    asked,
                });
            }
            Err(e) => self.net_failed(
                n,
                page,
                call,
                format!("通信の許可を読めませんでした: {e}"),
                cx,
            ),
        }
    }

    pub fn net_decide(
        &mut self,
        artifact: &str,
        origin: &str,
        allowed: bool,
        cert: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.ask_owner(cx, || crate::term::mirror::Cmd::NetDecide {
            artifact: artifact.to_owned(),
            origin: origin.to_owned(),
            allowed,
            cert: cert.clone(),
        }) {
            return;
        }
        let saved = self.db.update(cx, |db, _| {
            db.store
                .set_artifact_host(artifact, origin, allowed, cert.as_deref())
        });
        let host = match saved {
            Ok(host) => host,
            Err(e) => {
                self.net.error = Some(format!("通信の許可を保存できませんでした: {e}"));
                cx.notify();
                return;
            }
        };
        self.net.error = None;
        self.net
            .asks
            .retain(|a| !(a.artifact.eq_ignore_ascii_case(artifact) && a.origin == host.origin));
        let (ready, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.net_waiting)
            .into_iter()
            .partition(|w| w.artifact.eq_ignore_ascii_case(artifact) && w.origin == host.origin);
        self.net_waiting = rest;
        self.reload_net(cx);
        for waiting in ready {
            if host.allowed {
                self.net_run(
                    waiting.n,
                    waiting.page,
                    waiting.call,
                    waiting.asked,
                    host.cert_id.clone(),
                    cx,
                );
            } else {
                self.net_refuse(waiting.n, waiting.page, waiting.call, &host.origin, cx);
            }
        }
        cx.notify();
    }

    pub fn net_forget(&mut self, artifact: &str, origin: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || crate::term::mirror::Cmd::NetForget {
            artifact: artifact.to_owned(),
            origin: origin.to_owned(),
        }) {
            return;
        }
        let done = self
            .db
            .update(cx, |db, _| db.store.forget_artifact_host(artifact, origin));
        self.net.error = done
            .err()
            .map(|e| format!("通信の許可を取り消せませんでした: {e}"));
        self.reload_net(cx);
        cx.notify();
    }

    pub fn net_add_cert(
        &mut self,
        id: &str,
        name: &str,
        path: &str,
        password: &str,
        cx: &mut Context<Self>,
    ) {
        if self.ask_owner(cx, || crate::term::mirror::Cmd::NetAddCert {
            id: id.to_owned(),
            name: name.to_owned(),
            path: path.to_owned(),
            password: password.to_owned(),
        }) {
            return;
        }
        let keys = keys(cx);
        let saved = keys
            .write(&password_name(id), PASSWORD_WHAT, password)
            .and_then(|()| {
                self.db
                    .update(cx, |db, _| db.store.add_client_cert(Some(id), name, path))
                    .map_err(|e| format!("証明書を保存できませんでした: {e}"))
            });
        self.net.error = saved.err();
        self.reload_net(cx);
        cx.notify();
    }

    pub fn net_remove_cert(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || crate::term::mirror::Cmd::NetRemoveCert {
            id: id.to_owned(),
        }) {
            return;
        }
        let removed = self
            .db
            .update(cx, |db, _| db.store.remove_client_cert(id))
            .map_err(|e| format!("証明書を外せませんでした: {e}"))
            .and_then(|()| keys(cx).remove(&password_name(id), PASSWORD_WHAT));
        self.net.error = removed.err();
        self.reload_net(cx);
        cx.notify();
    }

    fn net_run(
        &mut self,
        n: u64,
        page: u64,
        call: u64,
        asked: Asked,
        cert: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let cert = match cert.map(|id| self.db.read(cx).store.client_cert(&id)) {
            None => None,
            Some(Ok(cert)) => Some(cert),
            Some(Err(e)) => {
                return self.net_failed(n, page, call, format!("証明書を読めませんでした: {e}"), cx)
            }
        };
        if let Some(sent) = self.net.sent_mut(n) {
            sent.state = State::Sending;
            sent.cert = cert.as_ref().map(|c| c.name.clone());
        }
        cx.notify();
        let keys = keys(cx);
        let (done, result) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let identity = cert
                .map(|cert| {
                    let password = keys
                        .read(&password_name(&cert.id), PASSWORD_WHAT)?
                        .unwrap_or_default();
                    read_identity(&cert.path, &password).map(|i| i.cert)
                })
                .transpose();
            let answer = identity.and_then(|cert| send(&asked, cert, RootCerts::PlatformVerifier));
            if done.send_blocking(answer).is_err() {
                eprintln!("アーティファクトの通信の結果を渡す先がありませんでした");
            }
        });
        cx.spawn(async move |this, cx| {
            let Ok(answer) = result.recv().await else {
                return;
            };
            if let Err(gone) = this.update(cx, |this, cx| this.net_done(n, page, call, answer, cx))
            {
                eprintln!("アーティファクトの通信の結果を受け取る画面がありませんでした: {gone}");
            }
        })
        .detach();
    }

    fn net_done(
        &mut self,
        n: u64,
        page: u64,
        call: u64,
        answer: Result<Answer, String>,
        cx: &mut Context<Self>,
    ) {
        if let Some(sent) = self.net.sent_mut(n) {
            sent.state = match &answer {
                Ok(a) => State::Done {
                    status: a.status,
                    received: a.body.len(),
                },
                Err(error) => State::Failed {
                    error: error.clone(),
                },
            };
        }
        cx.notify();
        self.net_reply(page, call, &answer, cx);
    }

    fn net_refuse(&mut self, n: u64, page: u64, call: u64, origin: &str, cx: &mut Context<Self>) {
        if let Some(sent) = self.net.sent_mut(n) {
            sent.state = State::Refused;
        }
        cx.notify();
        let error = format!("{origin} との通信は許可されていません");
        self.net_reply(page, call, &Err(error), cx);
    }

    fn net_failed(&mut self, n: u64, page: u64, call: u64, error: String, cx: &mut Context<Self>) {
        if let Some(sent) = self.net.sent_mut(n) {
            sent.state = State::Failed {
                error: error.clone(),
            };
        }
        cx.notify();
        self.net_reply(page, call, &Err(error), cx);
    }

    fn net_reply(
        &mut self,
        page: u64,
        call: u64,
        answer: &Result<Answer, String>,
        cx: &mut Context<Self>,
    ) {
        let Some(engine) = self.page(page).and_then(|p| p.engine.clone()) else {
            return;
        };
        if let Err(error) = engine.eval(&reply(call, answer), Box::new(|_| {})) {
            self.fail(
                format!("アーティファクトのページに通信の結果を渡せませんでした: {error}"),
                cx,
            );
        }
    }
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
            .join("tests/fixtures")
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
            Some("パスワードが違います")
        );
        assert_eq!(
            super::identity(b"q7xk2mvp", PASSWORD).err().as_deref(),
            Some("p12 のファイルを読めませんでした")
        );
    }

    #[derive(Debug)]
    struct AnyClient {
        seen: std::sync::Arc<std::sync::Mutex<Option<Vec<u8>>>>,
        provider: std::sync::Arc<rustls::crypto::CryptoProvider>,
    }

    impl rustls::server::danger::ClientCertVerifier for AnyClient {
        fn root_hint_subjects(&self) -> &[rustls::DistinguishedName] {
            &[]
        }

        fn verify_client_cert(
            &self,
            end_entity: &rustls::pki_types::CertificateDer<'_>,
            _: &[rustls::pki_types::CertificateDer<'_>],
            _: rustls::pki_types::UnixTime,
        ) -> Result<rustls::server::danger::ClientCertVerified, rustls::Error> {
            *self.seen.lock().unwrap() = Some(end_entity.to_vec());
            Ok(rustls::server::danger::ClientCertVerified::assertion())
        }

        fn verify_tls12_signature(
            &self,
            message: &[u8],
            cert: &rustls::pki_types::CertificateDer<'_>,
            dss: &rustls::DigitallySignedStruct,
        ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
            rustls::crypto::verify_tls12_signature(
                message,
                cert,
                dss,
                &self.provider.signature_verification_algorithms,
            )
        }

        fn verify_tls13_signature(
            &self,
            message: &[u8],
            cert: &rustls::pki_types::CertificateDer<'_>,
            dss: &rustls::DigitallySignedStruct,
        ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
            rustls::crypto::verify_tls13_signature(
                message,
                cert,
                dss,
                &self.provider.signature_verification_algorithms,
            )
        }

        fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
            self.provider
                .signature_verification_algorithms
                .supported_schemes()
        }
    }

    fn answer_once<S: std::io::Read + std::io::Write>(stream: &mut S, reply: &[u8]) -> Vec<u8> {
        let mut got = Vec::new();
        let mut buf = [0u8; 1024];
        let whole = |got: &[u8]| {
            let end = got.windows(4).position(|w| w == b"\r\n\r\n")? + 4;
            let head = String::from_utf8_lossy(&got[..end]).to_ascii_lowercase();
            let length = head
                .lines()
                .find_map(|l| l.strip_prefix("content-length:"))
                .map_or(0, |n| n.trim().parse::<usize>().unwrap());
            (got.len() >= end + length).then_some(())
        };
        while whole(&got).is_none() {
            let n = stream.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            got.extend_from_slice(&buf[..n]);
        }
        stream.write_all(reply).unwrap();
        stream.flush().unwrap();
        got
    }

    struct TlsServer {
        port: u16,
        ca: Vec<u8>,
        seen: std::sync::Arc<std::sync::Mutex<Option<Vec<u8>>>>,
        served: std::thread::JoinHandle<Option<Vec<u8>>>,
    }

    fn tls_server(reply: &'static [u8]) -> TlsServer {
        use std::sync::{Arc, Mutex};
        let server = p12_keystore::KeyStore::from_pkcs12(
            &fixture("server.p12"),
            PASSWORD,
            p12_keystore::Pkcs12ImportPolicy::Relaxed,
        )
        .unwrap();
        let (_, chain) = server.private_key_chain().unwrap();
        let chain_der: Vec<rustls::pki_types::CertificateDer<'static>> = chain
            .certs()
            .iter()
            .map(|c| c.as_der().to_vec().into())
            .collect();
        let ca = chain.certs().last().unwrap().as_der().to_vec();
        let key = rustls::pki_types::PrivateKeyDer::Pkcs8(chain.key().as_der().to_vec().into());
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let seen = Arc::new(Mutex::new(None));
        let config = rustls::ServerConfig::builder_with_provider(provider.clone())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_client_cert_verifier(Arc::new(AnyClient {
                seen: seen.clone(),
                provider,
            }))
            .with_single_cert(chain_der, key)
            .unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let served = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let conn = rustls::ServerConnection::new(Arc::new(config)).unwrap();
            let mut tls = rustls::StreamOwned::new(conn, stream);
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                answer_once(&mut tls, reply)
            }))
            .ok()
        });
        TlsServer {
            port,
            ca,
            seen,
            served,
        }
    }

    #[test]
    fn the_certificate_in_the_p12_is_shown_to_the_server() {
        let server = tls_server(
            b"HTTP/1.1 200 OK\r\ncontent-length: 8\r\nconnection: close\r\n\r\nq7xk2mvp",
        );
        let client = super::identity(&fixture("legacy.p12"), PASSWORD).unwrap();
        let shown = client.cert.certs()[0].der().to_vec();
        let asked = Asked {
            url: format!("https://127.0.0.1:{}/w8dz", server.port),
            method: "GET".into(),
            headers: vec![("x-q7xk2mvp".into(), "r4ty".into())],
            body: None,
        };
        let roots =
            ureq::tls::RootCerts::new_with_certs(&[
                ureq::tls::Certificate::from_der(&server.ca).to_owned()
            ]);
        let answer = super::send(&asked, Some(client.cert), roots).unwrap();
        assert_eq!(answer.status, 200);
        assert_eq!(answer.body, b"q7xk2mvp");
        let request = String::from_utf8(server.served.join().unwrap().unwrap()).unwrap();
        assert!(request.starts_with("GET /w8dz HTTP/1.1"), "{request}");
        assert!(request.contains("x-q7xk2mvp: r4ty"), "{request}");
        assert_eq!(
            server.seen.lock().unwrap().as_deref(),
            Some(shown.as_slice())
        );
    }

    #[test]
    fn a_server_the_os_does_not_trust_is_named_in_the_error() {
        let server = tls_server(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\n\r\n");
        let client = super::identity(&fixture("legacy.p12"), PASSWORD).unwrap();
        let other = ureq::tls::Certificate::from_der(client.cert.certs()[0].der()).to_owned();
        let asked = Asked {
            url: format!("https://127.0.0.1:{}/w8dz", server.port),
            method: "GET".into(),
            headers: Vec::new(),
            body: None,
        };
        let roots = ureq::tls::RootCerts::new_with_certs(&[other]);
        let error = super::send(&asked, None, roots).unwrap_err();
        assert_eq!(
            error,
            format!(
                "https://127.0.0.1:{}/w8dz に送れませんでした: サーバーの証明書の発行元を信頼できません",
                server.port
            )
        );
        assert_eq!(server.served.join().unwrap(), None);
    }

    #[test]
    fn a_redirect_comes_back_to_the_page_without_being_followed() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let served = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            answer_once(
                &mut stream,
                b"HTTP/1.1 302 Found\r\nlocation: http://q7xk2mvp.example/\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
            )
        });
        let asked = Asked {
            url: format!("http://127.0.0.1:{port}/a"),
            method: "POST".into(),
            headers: vec![("content-type".into(), "text/plain".into())],
            body: Some("吾輩は猫である".as_bytes().to_vec()),
        };
        let answer = super::send(&asked, None, ureq::tls::RootCerts::PlatformVerifier).unwrap();
        assert_eq!(answer.status, 302);
        assert!(answer
            .headers
            .contains(&("location".into(), "http://q7xk2mvp.example/".into())));
        let request = String::from_utf8(served.join().unwrap()).unwrap();
        assert!(request.starts_with("POST /a HTTP/1.1"), "{request}");
    }
}
