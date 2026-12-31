use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use malakt_ai::chatgpt::{
    access_token, Account, SignIn, SignInStop, AUTHORIZE_URL, CANCELED, ISSUER, RESOURCE,
};
use malakt_ai::keys::{KeyStore, MemoryKeys};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

fn query_of(sign_in: &SignIn) -> HashMap<String, String> {
    let query = sign_in.url.split_once('?').unwrap().1;
    let plain = |text: &str| {
        text.replace("%3A", ":")
            .replace("%2F", "/")
            .replace("%20", " ")
            .replace("%40", "@")
    };
    query
        .split('&')
        .map(|pair| pair.split_once('=').unwrap())
        .map(|(key, value)| (key.to_owned(), plain(value)))
        .collect()
}

fn redirect_of(sign_in: &SignIn) -> String {
    query_of(sign_in)["redirect_uri"].clone()
}

fn id_token(claims: Value) -> String {
    format!(
        "e30.{}.sig",
        URL_SAFE_NO_PAD.encode(claims.to_string().as_bytes())
    )
}

fn browse(url: &str) -> String {
    let rest = url.strip_prefix("http://").unwrap();
    let (host, path) = rest.split_once('/').unwrap();
    let mut stream = TcpStream::connect(host).unwrap();
    write!(stream, "GET /{path} HTTP/1.1\r\nhost: {host}\r\n\r\n").unwrap();
    let mut page = String::new();
    stream.read_to_string(&mut page).unwrap();
    page
}

#[test]
fn signing_in_registers_once_and_then_reuses_the_issued_client() {
    let keys = MemoryKeys::default();
    let sign_in = SignIn::begin(&keys).unwrap();
    let query = query_of(&sign_in);
    assert!(sign_in.url.starts_with(AUTHORIZE_URL));
    assert_eq!(query["client_id"], "dynamic_agent_client");
    assert_eq!(query["agent_name_hint"], "Malakt Mahoz");
    assert_eq!(query["code_challenge_method"], "S256");
    assert_eq!(query["resource"], RESOURCE);
    assert!(query["scope"].contains("chatgpt.tokens.use.direct"));
    assert!(query["redirect_uri"].starts_with("http://127.0.0.1:"));
    let host = query["ext_agent_host_id"].clone();

    let redirect = redirect_of(&sign_in);
    let state = query["state"].clone();
    let nonce = query["nonce"].clone();
    let browser = std::thread::spawn(move || {
        let base = redirect.trim_end_matches("/auth/callback").to_owned();
        assert!(browse(&format!("{base}/favicon.ico")).contains("404"));
        browse(&format!(
            "{redirect}?code=c1&state={state}&client_id=oaiapp_9&scope=openid"
        ))
    });
    let callback = sign_in
        .wait(&AtomicBool::new(false), Duration::from_secs(10))
        .unwrap();
    assert!(browser.join().unwrap().contains("サインインしました"));
    let sent = Arc::new(Mutex::new(Vec::new()));
    let log = sent.clone();
    let answer = json!({
        "access_token": "at_1", "refresh_token": "rt_1", "expires_in": 3600,
        "scope": "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct",
        "id_token": id_token(json!({"iss": ISSUER, "aud": "oaiapp_9", "nonce": nonce, "email": "a@ij8nrifm.example"})),
    });
    let form = move |_: &str, pairs: &[(&str, String)]| {
        let pairs = pairs.iter().map(|(k, v)| (k.to_string(), v.clone()));
        log.lock().unwrap().push(pairs.collect::<HashMap<_, _>>());
        Ok((200, answer.clone()))
    };
    let account = sign_in.finish(callback, &keys, &form).unwrap();
    assert_eq!(account.email.as_deref(), Some("a@ij8nrifm.example"));
    let sent = sent.lock().unwrap().remove(0);
    assert_eq!(sent["client_id"], "oaiapp_9");
    assert_eq!(sent["code"], "c1");
    let hashed = Sha256::digest(sent["code_verifier"].as_bytes());
    assert_eq!(URL_SAFE_NO_PAD.encode(hashed), query["code_challenge"]);
    let saved = Account::load(&keys).unwrap().unwrap();
    assert!(saved.signed_in());
    assert_eq!(saved.host_id, host);
    assert!(!keys
        .read("chatgpt-account", "")
        .unwrap()
        .unwrap()
        .contains("at_1"));
    assert_eq!(access_token(&keys, &|_, _| unreachable!()).unwrap(), "at_1");

    let again = SignIn::begin(&keys).unwrap();
    let query = query_of(&again);
    assert_eq!(query["client_id"], "oaiapp_9");
    assert_eq!(query["ext_agent_host_id"], host);
    assert!(!query.contains_key("agent_name_hint"));
    assert_eq!(query["login_hint"], "a@ij8nrifm.example");
}

#[test]
fn a_wrong_state_or_a_refusal_stops_the_sign_in() {
    let keys = MemoryKeys::default();
    let sign_in = SignIn::begin(&keys).unwrap();
    let redirect = redirect_of(&sign_in);
    let browser = std::thread::spawn(move || browse(&format!("{redirect}?code=c&state=other")));
    let error = sign_in
        .wait(&AtomicBool::new(false), Duration::from_secs(10))
        .unwrap_err();
    assert!(error.contains(SignInStop::OtherSignIn.headline()));
    browser.join().unwrap();

    let sign_in = SignIn::begin(&keys).unwrap();
    let redirect = redirect_of(&sign_in);
    let state = query_of(&sign_in)["state"].clone();
    let browser = std::thread::spawn(move || {
        browse(&format!("{redirect}?error=access_denied&state={state}"))
    });
    let error = sign_in
        .wait(&AtomicBool::new(false), Duration::from_secs(10))
        .unwrap_err();
    assert!(error.contains(SignInStop::Denied.headline()));
    assert!(browser
        .join()
        .unwrap()
        .contains(SignInStop::Denied.headline()));

    let sign_in = SignIn::begin(&keys).unwrap();
    assert!(sign_in
        .wait(&AtomicBool::new(true), Duration::from_secs(10))
        .unwrap_err()
        .contains(malakt_words::tell(CANCELED)));
}

#[test]
fn a_request_sent_in_pieces_gets_its_whole_answer() {
    let keys = MemoryKeys::default();
    let sign_in = SignIn::begin(&keys).unwrap();
    let redirect = redirect_of(&sign_in);
    let browser = std::thread::spawn(move || {
        let rest = redirect.strip_prefix("http://").unwrap();
        let (host, _) = rest.split_once('/').unwrap();
        let mut stream = TcpStream::connect(host).unwrap();
        stream.write_all(b"GET /favicon.ico HTTP/1.1\r\n").unwrap();
        std::thread::sleep(Duration::from_millis(300));
        stream
            .write_all(format!("host: {host}\r\n").as_bytes())
            .unwrap();
        std::thread::sleep(Duration::from_millis(300));
        stream.write_all(b"accept: */*\r\n\r\n").unwrap();
        let mut page = String::new();
        stream.read_to_string(&mut page).unwrap();
        assert!(page.contains("404"), "{page}");
        browse(&format!("{redirect}?code=c&state=other"))
    });
    let error = sign_in
        .wait(&AtomicBool::new(false), Duration::from_secs(10))
        .unwrap_err();
    assert!(error.contains(SignInStop::OtherSignIn.headline()));
    assert!(browser
        .join()
        .unwrap()
        .contains(SignInStop::OtherSignIn.headline()));
}
