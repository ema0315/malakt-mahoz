use anyhow::{ensure, Context};
use std::path::PathBuf;
use std::sync::{mpsc, Arc};

pub trait KeyStore: Send + Sync {
    fn read(&self, name: &str, what: &str) -> Result<Option<String>, String>;
    fn write(&self, name: &str, what: &str, value: &str) -> Result<(), String>;
}

use malakt_ai::reply::SIGNED_OUT;

fn fault(message: &str, _detail: impl std::fmt::Display) -> String {
    message.to_owned()
}

include!("../../ai/src/chatgpt_protocol.rs");

struct Session(Mutex<Option<String>>);
impl KeyStore for Session {
    fn read(&self, _: &str, _: &str) -> Result<Option<String>, String> {
        Ok(self.0.lock().map_err(|_| "認証情報を開けません")?.clone())
    }
    fn write(&self, _: &str, _: &str, value: &str) -> Result<(), String> {
        *self.0.lock().map_err(|_| "認証情報を保存できません")? = Some(value.into());
        Ok(())
    }
}

struct Pending {
    file: PathBuf,
    cancel: Arc<AtomicBool>,
    received: mpsc::Receiver<Result<(SignIn, Callback), String>>,
    began: Instant,
}
impl Drop for Pending {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}
static LOGIN: Mutex<Option<Pending>> = Mutex::new(None);

fn submit(url: &str, fields: &[(&str, String)]) -> Result<(u16, Value), String> {
    if !url.starts_with("https://auth.openai.com/") {
        return Err("認証先を確認できません".into());
    }
    let mut response = crate::web()
        .post(url)
        .config()
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .header("Content-Type", "application/x-www-form-urlencoded")
        .send(form_encode(fields))
        .map_err(|_| "認証サービスに接続できません")?;
    let status = response.status().as_u16();
    let data = response
        .body_mut()
        .with_config()
        .limit(128 * 1024)
        .read_to_string()
        .map_err(|_| "認証結果を取得できません")?;
    Ok((status, serde_json::from_str(&data).unwrap_or(Value::Null)))
}

fn discovery(url: &str, _: &[(&'static str, String)]) -> Result<String, String> {
    if url != DISCOVERY_URL {
        return Err("接続先を確認できません".into());
    }
    crate::web()
        .get(url)
        .config()
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .call()
        .and_then(|mut response| {
            response
                .body_mut()
                .with_config()
                .limit(512 * 1024)
                .read_to_string()
        })
        .map_err(|_| "認証サービスを確認できません".into())
}

fn renew(session: &Session, form: &FormFn) -> anyhow::Result<Value> {
    let fail = anyhow::Error::msg;
    let token = access_token(session, form);
    let secret = session.read(ENTRY, WHAT).map_err(fail)?;
    match token {
        Ok(token) => Ok(json!({"token":token,"secret":secret})),
        Err(why) if why == SIGNED_OUT && secret.is_some() => {
            Ok(json!({"signedOut":why,"secret":secret}))
        }
        Err(why) => Err(fail(why)),
    }
}

pub(super) fn refused(access: &str) {
    if let Some(tokens) = tokens().as_mut() {
        tokens.retain(|_, (token, _)| token != access);
    }
}

pub(super) fn handle(
    s: &malakt_core::Store,
    command: &str,
    secret: String,
) -> anyhow::Result<Value> {
    let path = s.path().context("プロファイルを開いてください")?;
    let session = Session(Mutex::new((!secret.is_empty()).then_some(secret)));
    let fail = anyhow::Error::msg;
    match command {
        "begin" => {
            let mut guard = LOGIN.lock().map_err(|_| {
                anyhow::anyhow!("サインインの途中です。終わってからもう一度試してください")
            })?;
            *guard = None;
            let signin = SignIn::begin(&session).map_err(fail)?;
            let url = signin.url.clone();
            let cancel = Arc::new(AtomicBool::new(false));
            let stop = cancel.clone();
            let (tx, received) = mpsc::channel();
            std::thread::Builder::new()
                .name("account".into())
                .spawn(move || {
                    let event = signin
                        .wait(&stop, SIGN_IN_TIMEOUT)
                        .map(|callback| (signin, callback));
                    let _ = tx.send(event);
                })?;
            *guard = Some(Pending {
                file: path.into(),
                cancel,
                received,
                began: Instant::now(),
            });
            Ok(json!({"url":url}))
        }
        "status" | "poll" | "cancel" => {
            let mut guard = LOGIN.lock().map_err(|_| {
                anyhow::anyhow!("サインインの途中です。終わってからもう一度試してください")
            })?;
            if guard
                .as_ref()
                .is_some_and(|p| p.began.elapsed() > SIGN_IN_TIMEOUT)
            {
                *guard = None;
            }
            let Some(p) = guard.as_ref().filter(|p| p.file == path) else {
                return Ok(json!({"pending":false}));
            };
            if command == "cancel" {
                *guard = None;
                return Ok(json!({"pending":false}));
            }
            if command == "status" {
                return Ok(json!({"pending":true}));
            }
            let event = match p.received.try_recv() {
                Ok(event) => event,
                Err(mpsc::TryRecvError::Empty) => return Ok(json!({"pending":true})),
                Err(_) => Err(CANCELED.into()),
            };
            *guard = None;
            drop(guard);
            let (signin, callback) = event.map_err(fail)?;
            signin.finish(callback, &session, &submit).map_err(fail)?;
            Ok(json!({"secret":session.read(ENTRY,WHAT).map_err(fail)?,"pending":false}))
        }
        "token" => renew(&session, &submit),
        "logout" => {
            let revoked = sign_out(&session, &submit, &discovery).is_ok();
            Ok(json!({"revoked":revoked}))
        }
        _ => anyhow::bail!("この操作はできません。アプリを更新してください"),
    }
}

pub(super) fn request(payload: &Value, plan: bool) -> Value {
    let (told, input): (Vec<&Value>, Vec<&Value>) = payload["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .partition(|message| message["role"] == "system");
    let mut value = json!({"model":payload["model"],"input":input,"store":false});
    if !told.is_empty() {
        let told = told.iter().filter_map(|m| m["content"].as_str());
        value["instructions"] = json!(told.collect::<Vec<_>>().join("\n\n"));
    }
    if plan {
        value["stream"] = json!(true);
    }
    if let Some(level) = payload["reasoning_effort"].as_str() {
        value["reasoning"] = json!({"effort":level});
    }
    value
}

pub(super) fn answer(reply: &Value) -> anyhow::Result<String> {
    let mut parts = reply["output"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| p["type"] == "message")
        .flat_map(|p| p["content"].as_array().into_iter().flatten())
        .filter_map(|part| match part["type"].as_str()? {
            "output_text" => part["text"].as_str().map(str::to_owned),
            "refusal" => Some(format!(
                "モデルがこの依頼への回答を断りました。{}",
                part["refusal"].as_str().unwrap_or_default()
            )),
            _ => None,
        })
        .collect::<Vec<_>>();
    if reply["status"] == "incomplete" {
        parts.push("返事が途中で終わりました。".into());
    }
    let text = parts.join("\n");
    ensure!(
        !text.trim().is_empty(),
        "返事が空でした。もう一度送ってください。"
    );
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn account_session_is_ephemeral_and_rejects_missing_credentials() {
        let dir = tempfile::tempdir().unwrap();
        let s = malakt_core::Store::open(dir.path().join("mod43t")).unwrap();
        assert!(handle(&s, "token", String::new()).is_err());
        let begin = handle(&s, "begin", String::new()).unwrap();
        assert!(begin["url"].as_str().unwrap().starts_with(AUTHORIZE_URL));
        assert_eq!(
            handle(&s, "status", String::new()).unwrap()["pending"],
            true
        );
        assert_eq!(
            handle(&s, "cancel", String::new()).unwrap()["pending"],
            false
        );
        assert!(s.setting(ENTRY).unwrap().is_none());
    }

    #[test]
    fn plan_uses_responses_without_persisting_requests() {
        let data = json!({"messages":[{"role":"user","content":"q8wp51"}],"model":"u2w7uh","reasoning_effort":"medium"});
        for plan in [true, false] {
            let body = request(&data, plan);
            assert_eq!(body["store"], false);
            assert_eq!(body["input"], data["messages"]);
            assert_eq!(body["reasoning"]["effort"], "medium");
            assert_eq!(body.get("stream").is_some(), plan);
            assert!(body.get("instructions").is_none());
        }
        let reply = json!({"output":[{"type":"message","content":[{"type":"output_text","text":"s12u45"}]}]});
        assert_eq!(answer(&reply).unwrap(), "s12u45");
        assert!(answer(&Value::Null).is_err());
    }

    #[test]
    fn instructions_leave_the_conversation_because_the_plan_refuses_system_messages() {
        let data = json!({"model":"u2w7uh","messages":[
            {"role":"system","content":"v4d8ks"},{"role":"system","content":"n3z6tb"},{"role":"user","content":"q8wp51"}]});
        let body = request(&data, true);
        assert_eq!(body["instructions"], "v4d8ks\n\nn3z6tb");
        assert_eq!(body["input"], json!([{"role":"user","content":"q8wp51"}]));
    }

    fn signed(client: &str) -> Session {
        let kept =
            json!({"host_id":"g6m2xw","client_id":client,"email":null,"refresh_token":"p7c4hn"});
        Session(Mutex::new(Some(kept.to_string())))
    }

    #[test]
    fn a_token_is_renewed_once_and_again_after_it_is_refused() {
        let session = signed("k5w9rd");
        let count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let asked = count.clone();
        let form = move |url: &str, _: &[(&str, String)]| {
            assert_eq!(url, TOKEN_URL);
            let n = asked.fetch_add(1, Ordering::SeqCst);
            Ok((
                200,
                json!({"access_token":format!("t{n}"),"refresh_token":format!("r{n}"),"expires_in":3600}),
            ))
        };
        for _ in 0..2 {
            let made = renew(&session, &form).unwrap();
            assert_eq!(made["token"], "t0");
            assert!(made["secret"].as_str().unwrap().contains("r0"));
        }
        refused("t0");
        let made = renew(&session, &form).unwrap();
        assert_eq!(made["token"], "t1");
        assert!(made["secret"].as_str().unwrap().contains("r1"));
        assert_eq!(count.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_dead_sign_in_is_handed_back_without_its_token() {
        let session = signed("b8x3mj");
        let dead = |_: &str, _: &[(&str, String)]| Ok((400, json!({"error":"invalid_grant"})));
        let made = renew(&session, &dead).unwrap();
        assert_eq!(made["signedOut"], SIGNED_OUT);
        let kept: Value = serde_json::from_str(made["secret"].as_str().unwrap()).unwrap();
        assert!(kept["refresh_token"].is_null());
        assert_eq!(kept["client_id"], "b8x3mj");
        let busy = |_: &str, _: &[(&str, String)]| Ok((503, json!({})));
        assert!(renew(&signed("z2f7qc"), &busy).is_err());
    }
}
