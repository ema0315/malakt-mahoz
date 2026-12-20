use anyhow::{ensure, Context};
use std::path::PathBuf;
use std::sync::{mpsc, Arc};

pub trait KeyStore: Send + Sync {
    fn read(&self, name: &str, what: &str) -> Result<Option<String>, String>;
    fn write(&self, name: &str, what: &str, value: &str) -> Result<(), String>;
}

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
    let mut response = ureq::post(url)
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
    ureq::get(url)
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
            let mut guard = LOGIN.lock().map_err(|_| anyhow::anyhow!("認証中です"))?;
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
            let mut guard = LOGIN.lock().map_err(|_| anyhow::anyhow!("認証中です"))?;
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
        "token" => {
            let token = access_token(&session, &submit).map_err(fail)?;
            Ok(json!({"token":token,"secret":session.read(ENTRY,WHAT).map_err(fail)?}))
        }
        "logout" => {
            let revoked = sign_out(&session, &submit, &discovery).is_ok();
            Ok(json!({"revoked":revoked}))
        }
        _ => anyhow::bail!("不明な操作です"),
    }
}

pub(super) fn request(payload: &Value) -> Value {
    let mut value = json!({"model":payload["model"],"input":payload["messages"],"store":false});
    if let Some(level) = payload["reasoning_effort"].as_str() {
        value["reasoning"] = json!({"effort":level});
    }
    value
}

pub(super) fn answer(reply: &Value) -> anyhow::Result<String> {
    let parts = reply["output"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| p["type"] == "message")
        .flat_map(|p| p["content"].as_array().into_iter().flatten())
        .filter(|part| part["type"] == "output_text")
        .filter_map(|part| part["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n");
    ensure!(!parts.trim().is_empty(), "ChatGPT の応答を取得できません");
    Ok(parts)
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
        assert_eq!(request(&data)["store"], false);
        assert_eq!(request(&data)["input"], data["messages"]);
        let reply = json!({"output":[{"type":"message","content":[{"type":"output_text","text":"s12u45"}]}]});
        assert_eq!(answer(&reply).unwrap(), "s12u45");
        assert!(answer(&Value::Null).is_err());
    }
}
