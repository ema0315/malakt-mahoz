use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

pub const ISSUER: &str = "https://auth.openai.com";
pub const AUTHORIZE_URL: &str = "https://auth.openai.com/api/accounts/authorize";
pub const TOKEN_URL: &str = "https://auth.openai.com/api/accounts/oauth/token";
pub const DISCOVERY_URL: &str = "https://auth.openai.com/.well-known/openid-configuration";
pub const RESOURCE: &str = "https://api.openai.com/v1";
pub const RESPONSES_URL: &str = "https://api.openai.com/v1/responses";
pub const MODELS_URL: &str = "https://api.openai.com/v1/models";
pub const USAGE_URL: &str = "https://chatgpt.com/settings/usage";

const REGISTER_CLIENT: &str = "dynamic_agent_client";
const SCOPE: &str = "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";
const PLAN_SCOPE: &str = "chatgpt.tokens.use.direct";
pub const AGENT_NAME: &str = "Malakt Mahoz";
const PORT: u16 = 1455;
const CALLBACK_PATH: &str = "/auth/callback";
pub const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(10 * 60);
const REFRESH_MARGIN: u64 = 120;
pub const NAMESPACE: &str = "malakt";

const ENTRY: &str = "chatgpt-account";
const WHAT: &str = "ChatGPT のサインイン";
const SECRET_MARK: &str = "malakt-chatgpt";

pub type FormFn = dyn Fn(&str, &[(&str, String)]) -> Result<(u16, Value), String> + Send + Sync;
pub type GetFn = dyn Fn(&str, &[(&'static str, String)]) -> Result<String, String> + Send + Sync;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub host_id: String,
    pub client_id: Option<String>,
    pub email: Option<String>,
    pub refresh_token: Option<String>,
}

impl Account {
    pub fn for_this_pc() -> Self {
        Self {
            host_id: new_host_id(),
            client_id: None,
            email: None,
            refresh_token: None,
        }
    }

    pub fn signed_in(&self) -> bool {
        self.client_id.is_some() && self.refresh_token.is_some()
    }

    fn to_json(&self) -> Value {
        json!({
            "host_id": self.host_id,
            "client_id": self.client_id,
            "email": self.email,
            "refresh_token": self.refresh_token,
        })
    }

    fn from_json(value: &Value) -> Option<Self> {
        let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
        Some(Self {
            host_id: text("host_id")?,
            client_id: text("client_id"),
            email: text("email"),
            refresh_token: text("refresh_token"),
        })
    }

    pub fn secret(&self) -> String {
        json!({
            SECRET_MARK: true,
            "client_id": self.client_id,
            "email": self.email,
        })
        .to_string()
    }

    pub fn from_secret(secret: &str) -> Option<Self> {
        if !secret.starts_with('{') {
            return None;
        }
        let value: Value = serde_json::from_str(secret).ok()?;
        if value.get(SECRET_MARK) != Some(&Value::Bool(true)) {
            return None;
        }
        let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
        Some(Self {
            host_id: String::new(),
            client_id: text("client_id"),
            email: text("email"),
            refresh_token: None,
        })
    }

    pub fn load(store: &dyn KeyStore) -> Result<Option<Self>, String> {
        let Some(text) = store.read(ENTRY, WHAT)? else {
            return Ok(None);
        };
        let value: Value = serde_json::from_str(&text).map_err(|e| {
            fault("保存されている ChatGPT のサインインを読めませんでした。", e)
        })?;
        Self::from_json(&value)
            .map(Some)
            .ok_or_else(|| "保存されている ChatGPT のサインインの形が正しくありません".into())
    }

    pub fn save(&self, store: &dyn KeyStore) -> Result<(), String> {
        store.write(ENTRY, WHAT, &self.to_json().to_string())
    }
}

pub const CANCELED: &str = "サインインをキャンセルしました";

pub const SIGNED_OUT: &str =
    "ChatGPT のサインインが切れました。設定の「ChatGPT アカウント」でもう一度サインインしてください。";

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn random_bytes<const N: usize>() -> [u8; N] {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).expect("OS の乱数を読めません");
    bytes
}

fn random_text() -> String {
    URL_SAFE_NO_PAD.encode(random_bytes::<32>())
}

fn new_host_id() -> String {
    let mut b = random_bytes::<16>();
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!(
        "urn:uuid:{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

fn challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

fn encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

pub fn form_encode(pairs: &[(&str, String)]) -> String {
    pairs
        .iter()
        .map(|(k, v)| format!("{}={}", encode(k), encode(v)))
        .collect::<Vec<_>>()
        .join("&")
}

fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => {
                let hex = |b: u8| (b as char).to_digit(16);
                match (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                    (Some(high), Some(low)) => {
                        out.push((high * 16 + low) as u8);
                        i += 2;
                    }
                    _ => out.push(b'%'),
                }
            }
            other => out.push(other),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_query(query: &str) -> HashMap<String, String> {
    query
        .split('&')
        .filter(|part| !part.is_empty())
        .map(|part| match part.split_once('=') {
            Some((k, v)) => (decode(k), decode(v)),
            None => (decode(part), String::new()),
        })
        .collect()
}

fn jwt_claims(token: &str) -> Option<Value> {
    let payload = token.split('.').nth(1)?;
    let bytes = URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn check_id_token(token: &str, client_id: &str, nonce: &str) -> Result<Option<String>, String> {
    let claims = jwt_claims(token).ok_or("ChatGPT の ID トークンを読めませんでした")?;
    if claims.get("iss").and_then(Value::as_str) != Some(ISSUER) {
        return Err("ChatGPT の ID トークンの発行元が正しくありません".into());
    }
    let audience_ok = match claims.get("aud") {
        Some(Value::String(aud)) => aud == client_id,
        Some(Value::Array(list)) => list.iter().any(|a| a.as_str() == Some(client_id)),
        _ => false,
    };
    if !audience_ok {
        return Err("ChatGPT の ID トークンの宛先が、このアプリではありません".into());
    }
    if claims.get("nonce").and_then(Value::as_str) != Some(nonce) {
        return Err("ChatGPT の ID トークンが、このサインインのものではありません".into());
    }
    if claims
        .get("exp")
        .and_then(Value::as_u64)
        .is_some_and(|exp| exp < now())
    {
        return Err("ChatGPT の ID トークンの期限が切れています".into());
    }
    Ok(claims
        .get("email")
        .and_then(Value::as_str)
        .map(str::to_owned))
}

fn oauth_error(body: &Value) -> (String, String) {
    let code = body
        .get("error")
        .and_then(|e| e.as_str().or_else(|| e.get("code").and_then(Value::as_str)))
        .unwrap_or_default()
        .to_owned();
    let detail = body
        .get("error_description")
        .and_then(Value::as_str)
        .or_else(|| body.pointer("/error/message").and_then(Value::as_str))
        .or_else(|| body.get("detail").and_then(Value::as_str))
        .unwrap_or_default()
        .to_owned();
    (code, detail)
}

const DEAD_REFRESH: [&str; 6] = [
    "invalid_grant",
    "invalid_refresh_token",
    "token_expired",
    "refresh_token_expired",
    "refresh_token_invalidated",
    "refresh_token_reused",
];

static TOKENS: Mutex<Option<HashMap<String, (String, u64)>>> = Mutex::new(None);
static REFRESH: Mutex<()> = Mutex::new(());

fn tokens() -> MutexGuard<'static, Option<HashMap<String, (String, u64)>>> {
    TOKENS.lock().unwrap_or_else(|e| e.into_inner())
}

fn remember(client_id: &str, access: &str, expires_in: u64) {
    tokens().get_or_insert_with(HashMap::new).insert(
        client_id.to_owned(),
        (access.to_owned(), now() + expires_in),
    );
}

fn forget(client_id: &str) {
    if let Some(map) = tokens().as_mut() {
        map.remove(client_id);
    }
}

fn cached(client_id: &str) -> Option<String> {
    tokens()
        .as_ref()?
        .get(client_id)
        .filter(|(_, expires)| *expires > now() + REFRESH_MARGIN)
        .map(|(token, _)| token.clone())
}

pub fn access_token(store: &dyn KeyStore, form: &FormFn) -> Result<String, String> {
    let _one = REFRESH.lock().unwrap_or_else(|e| e.into_inner());
    let mut account = Account::load(store)?.filter(Account::signed_in).ok_or(
        "ChatGPT にサインインしていません。設定の「ChatGPT アカウント」でサインインしてください。",
    )?;
    let (Some(client_id), Some(refresh)) =
        (account.client_id.clone(), account.refresh_token.clone())
    else {
        return Err(SIGNED_OUT.into());
    };
    if let Some(token) = cached(&client_id) {
        return Ok(token);
    }
    let (status, body) = form(
        TOKEN_URL,
        &[
            ("grant_type", "refresh_token".into()),
            ("client_id", client_id.clone()),
            ("refresh_token", refresh),
            ("resource", RESOURCE.into()),
        ],
    )
    .map_err(|e| format!("ChatGPT のトークンを更新できませんでした。{e}"))?;
    if !(200..300).contains(&status) {
        let (code, detail) = oauth_error(&body);
        if DEAD_REFRESH.contains(&code.as_str()) || code == "invalid_client" {
            account.refresh_token = None;
            if code == "invalid_client" {
                account.client_id = None;
            }
            forget(&client_id);
            account.save(store)?;
            return Err(SIGNED_OUT.into());
        }
        return Err(fault(
            "ChatGPT のトークンを更新できませんでした。もう一度送ってください。",
            format!("{status} {code} {detail}"),
        ));
    }
    let access = body
        .get("access_token")
        .and_then(Value::as_str)
        .ok_or("ChatGPT のトークンの更新の返事に access_token がありません")?
        .to_owned();
    let expires_in = body
        .get("expires_in")
        .and_then(Value::as_u64)
        .unwrap_or(3600);
    if let Some(next) = body.get("refresh_token").and_then(Value::as_str) {
        account.refresh_token = Some(next.to_owned());
        account.save(store)?;
    }
    remember(&client_id, &access, expires_in);
    Ok(access)
}

pub fn models(access_token: &str, get: &GetFn) -> Result<Vec<(String, Option<String>)>, String> {
    let text = get(
        MODELS_URL,
        &[("authorization", format!("Bearer {access_token}"))],
    )?;
    let value: Value = serde_json::from_str(&text)
        .map_err(|e| fault("モデルの一覧を読めませんでした。", e))?;
    parse_models(&value)
}

fn parse_models(value: &Value) -> Result<Vec<(String, Option<String>)>, String> {
    let list = value
        .get("models")
        .and_then(Value::as_array)
        .ok_or("モデルの一覧に models がありません")?;
    Ok(list
        .iter()
        .filter(|m| m.get("visibility").and_then(Value::as_str) == Some("list"))
        .filter_map(|m| {
            Some((
                m.get("slug")?.as_str()?.to_owned(),
                m.get("display_name")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
            ))
        })
        .collect())
}

pub fn error_text(code: &str, param: Option<&str>) -> Option<String> {
    Some(match code {
        "subscription_sharing_usage_limit_exceeded" => {
            format!("ChatGPT のプランの利用上限に達しました。使用量は {USAGE_URL} で確認できます。")
        }
        "subscription_sharing_user_not_eligible" => {
            "この ChatGPT アカウントのプランでは、ほかのアプリから ChatGPT を使えません。".into()
        }
        "subscription_sharing_usage_unavailable" | "subscription_sharing_user_unavailable" => {
            "ChatGPT のプランが一時的に使えません。少し待ってから送り直してください。".into()
        }
        "subscription_sharing_unsupported_capability" => fault(
            "ChatGPT のプランでは使えない指定があります。「設定」のモデルと考える深さを確かめてください。",
            param.unwrap_or_default(),
        ),
        "subscription_sharing_invalid_user" => SIGNED_OUT.into(),
        "subscription_sharing_route_not_supported"
        | "chatpass_v2_scope_not_authorized"
        | "chatpass_v2_invalid_authorization_context" => {
            fault("ChatGPT のプランでの呼び出しが受け付けられませんでした。", code)
        }
        _ => return None,
    })
}

pub struct SignIn {
    listener: TcpListener,
    account: Account,
    redirect_uri: String,
    state: String,
    nonce: String,
    verifier: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Callback {
    code: String,
    client_id: Option<String>,
}

impl SignIn {
    pub fn begin(store: &dyn KeyStore) -> Result<Self, String> {
        let account = match Account::load(store)? {
            Some(account) => account,
            None => {
                let account = Account::for_this_pc();
                account.save(store)?;
                account
            }
        };
        let listener = TcpListener::bind(("127.0.0.1", PORT))
            .or_else(|_| TcpListener::bind(("127.0.0.1", 0)))
            .map_err(|e| format!("サインインの戻り先を開けませんでした: {e}"))?;
        let port = listener
            .local_addr()
            .map_err(|e| format!("サインインの戻り先を開けませんでした: {e}"))?
            .port();
        let redirect_uri = format!("http://127.0.0.1:{port}{CALLBACK_PATH}");
        let (state, nonce, verifier) = (random_text(), random_text(), random_text());
        let mut params = vec![
            (
                "client_id",
                account
                    .client_id
                    .clone()
                    .unwrap_or_else(|| REGISTER_CLIENT.into()),
            ),
            ("ext_agent_host_id", account.host_id.clone()),
            ("response_type", "code".into()),
            ("redirect_uri", redirect_uri.clone()),
            ("scope", SCOPE.into()),
            ("resource", RESOURCE.into()),
            ("state", state.clone()),
            ("nonce", nonce.clone()),
            ("code_challenge", challenge(&verifier)),
            ("code_challenge_method", "S256".into()),
        ];
        match &account.client_id {
            None => params.push(("agent_name_hint", AGENT_NAME.into())),
            Some(_) => {
                if let Some(email) = &account.email {
                    params.push(("login_hint", email.clone()));
                }
            }
        }
        let url = format!("{AUTHORIZE_URL}?{}", form_encode(&params));
        Ok(Self {
            listener,
            account,
            redirect_uri,
            state,
            nonce,
            verifier,
            url,
        })
    }

    pub fn wait(&self, cancel: &AtomicBool, timeout: Duration) -> Result<Callback, String> {
        self.listener
            .set_nonblocking(true)
            .map_err(|e| format!("サインインの戻り先を開けませんでした: {e}"))?;
        let until = Instant::now() + timeout;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(CANCELED.into());
            }
            if Instant::now() > until {
                return Err("ChatGPT のサインインが時間内に終わりませんでした。もう一度サインインしてください。".into());
            }
            match self.listener.accept() {
                Ok((stream, _)) => {
                    if let Some(result) = self.answer(stream) {
                        return result;
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(100));
                }
                Err(e) => return Err(format!("サインインの戻り先で受け取れませんでした: {e}")),
            }
        }
    }

    fn answer(&self, mut stream: TcpStream) -> Option<Result<Callback, String>> {
        stream.set_nonblocking(false).ok()?;
        stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
        let mut line = String::new();
        let mut reader = BufReader::new(&stream);
        reader.read_line(&mut line).ok()?;
        let mut header = String::new();
        while reader.read_line(&mut header).ok()? > 0 && !header.trim().is_empty() {
            header.clear();
        }
        drop(reader);
        let target = line.split_whitespace().nth(1).unwrap_or_default();
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        if path != CALLBACK_PATH {
            let _ = stream.write_all(
                b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
            );
            return None;
        }
        let query = parse_query(query);
        let result = self.read_callback(&query);
        let page = match &result {
            Ok(_) => {
                "サインインしました。このタブを閉じて、Malakt Mahoz に戻ってください。".to_owned()
            }
            Err(e) => e.clone(),
        };
        let html = format!(
            "<!doctype html><meta charset=\"utf-8\"><title>Malakt Mahoz</title>\
             <body style=\"font-family:sans-serif;padding:48px\"><p>{}</p></body>",
            page.replace('&', "&amp;").replace('<', "&lt;")
        );
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{html}",
            html.len()
        );
        Some(result)
    }

    fn read_callback(&self, query: &HashMap<String, String>) -> Result<Callback, String> {
        if query.get("state") != Some(&self.state) {
            return Err("サインインの戻りが、このサインインのものではありません。もう一度サインインしてください。".into());
        }
        if let Some(error) = query.get("error") {
            return Err(if error == "access_denied" {
                "ChatGPT でのサインインが許可されませんでした。".into()
            } else {
                format!(
                    "ChatGPT でサインインできませんでした（{error}）。{}",
                    query.get("error_description").cloned().unwrap_or_default()
                )
                .trim_end()
                .to_owned()
            });
        }
        let code = query
            .get("code")
            .filter(|c| !c.is_empty())
            .ok_or("サインインの戻りに code がありません")?;
        Ok(Callback {
            code: code.clone(),
            client_id: query.get("client_id").filter(|c| !c.is_empty()).cloned(),
        })
    }

    pub fn finish(
        self,
        callback: Callback,
        store: &dyn KeyStore,
        form: &FormFn,
    ) -> Result<Account, String> {
        let client_id = match (&self.account.client_id, callback.client_id) {
            (None, Some(issued)) => issued,
            (None, None) => {
                return Err(
                    "ChatGPT からアプリの登録（client_id）が返ってきませんでした。もう一度サインインしてください。"
                        .into(),
                )
            }
            (Some(saved), Some(issued)) if *saved != issued => {
                return Err("ChatGPT から、保存している登録と違う client_id が返ってきました。もう一度サインインしてください。".into())
            }
            (Some(saved), _) => saved.clone(),
        };
        let (status, body) = form(
            TOKEN_URL,
            &[
                ("grant_type", "authorization_code".into()),
                ("client_id", client_id.clone()),
                ("code", callback.code),
                ("code_verifier", self.verifier.clone()),
                ("redirect_uri", self.redirect_uri.clone()),
                ("resource", RESOURCE.into()),
            ],
        )
        .map_err(|e| format!("ChatGPT のトークンを受け取れませんでした: {e}"))?;
        if !(200..300).contains(&status) {
            let (code, detail) = oauth_error(&body);
            return Err(format!(
                "ChatGPT のトークンを受け取れませんでした（{status}）。もう一度サインインしてください。{code} {detail}"
            )
            .trim_end()
            .to_owned());
        }
        let text = |key: &str| body.get(key).and_then(Value::as_str).map(str::to_owned);
        let scope = text("scope").unwrap_or_default();
        if !scope.split_whitespace().any(|s| s == PLAN_SCOPE) {
            return Err(
                "ChatGPT のプランを使う許可がありませんでした。もう一度サインインして、許可してください。"
                    .into(),
            );
        }
        let access = text("access_token").ok_or("ChatGPT の返事に access_token がありません")?;
        let refresh = text("refresh_token").ok_or("ChatGPT の返事に refresh_token がありません")?;
        let email = match text("id_token") {
            Some(id_token) => check_id_token(&id_token, &client_id, &self.nonce)?,
            None => None,
        };
        let account = Account {
            host_id: self.account.host_id.clone(),
            client_id: Some(client_id.clone()),
            email: email.or(self.account.email.clone()),
            refresh_token: Some(refresh),
        };
        account.save(store)?;
        let expires_in = body
            .get("expires_in")
            .and_then(Value::as_u64)
            .unwrap_or(3600);
        remember(&client_id, &access, expires_in);
        Ok(account)
    }
}

pub fn sign_out(store: &dyn KeyStore, form: &FormFn, get: &GetFn) -> Result<(), String> {
    let _one = REFRESH.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut account) = Account::load(store)? else {
        return Ok(());
    };
    let (Some(client_id), Some(refresh)) =
        (account.client_id.clone(), account.refresh_token.take())
    else {
        return Ok(());
    };
    let revoked = revoke(&client_id, &refresh, form, get);
    forget(&client_id);
    account.save(store)?;
    revoked.map_err(|e| {
        format!("サインアウトしました。ChatGPT の側で接続を外せなかったので、ChatGPT の設定から Malakt Mahoz の接続を外してください。{e}")
    })
}

fn revoke(client_id: &str, refresh: &str, form: &FormFn, get: &GetFn) -> Result<(), String> {
    let discovery: Value = serde_json::from_str(&get(DISCOVERY_URL, &[])?)
        .map_err(|e| format!("OpenAI の設定が JSON として読めません: {e}"))?;
    let url = discovery
        .get("revocation_endpoint")
        .and_then(Value::as_str)
        .ok_or("OpenAI の設定に revocation_endpoint がありません")?;
    let (status, body) = form(
        url,
        &[
            ("token", refresh.to_owned()),
            ("token_type_hint", "refresh_token".into()),
            ("client_id", client_id.to_owned()),
        ],
    )?;
    if (200..300).contains(&status) {
        return Ok(());
    }
    let (code, detail) = oauth_error(&body);
    Err(format!("（{status} {code} {detail}）").replace(" ）", "）"))
}
