use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, TryLockError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use malakt_words::say;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::cursor::{writing, Entry, Selection};
use crate::cursor_api::{images_of, Denial, Done, Failed};
use crate::files;
use crate::keys::KeyStore;
use crate::shell;

const VERSION: &str = "1.7.0";
const RUNNER: &str = include_str!("cursor_sdk.mjs");
const NODE_FLOOR: (u32, u32) = (22, 13);
const ENTRY: &str = "grok-build-account";
const INSTALLED: &str = "installed-sdk";
const STEP: Duration = Duration::from_millis(200);
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(10 * 60);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub grok_key: String,
    pub email: Option<String>,
    pub expires_at: Option<u64>,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as u64)
}

impl Account {
    pub fn load(keys: &dyn KeyStore) -> Result<Option<Self>, String> {
        let saved = keys.read(ENTRY, say!("Grok Build のサインイン"))?;
        Ok(saved.as_deref().and_then(Self::from_secret))
    }

    pub fn from_secret(secret: &str) -> Option<Self> {
        serde_json::from_str::<Self>(secret)
            .ok()
            .filter(|account| !account.grok_key.is_empty())
    }

    pub fn signed_in(&self) -> bool {
        self.expires_at.is_none_or(|at| at > now_ms())
    }

    pub fn secret(&self) -> String {
        json!(self).to_string()
    }

    fn save(&self, keys: &dyn KeyStore) -> Result<(), String> {
        keys.write(ENTRY, say!("Grok Build のサインイン"), &self.secret())
    }
}

pub fn sign_out(keys: &dyn KeyStore) -> Result<(), String> {
    keys.remove(ENTRY, say!("Grok Build のサインイン"))
}

pub trait Node: Send + Sync {
    fn talk(
        &self,
        ask: &Value,
        stop: &AtomicBool,
        said: &mut dyn FnMut(&Value),
    ) -> Result<Value, Failed>;
}

pub fn sign_in(
    node: &dyn Node,
    keys: &dyn KeyStore,
    stop: &AtomicBool,
    open: &mut dyn FnMut(&str),
) -> Result<Account, Failed> {
    let done = node.talk(&json!({"do": "login"}), stop, &mut |line| {
        if let Some(url) = line["url"].as_str() {
            open(url);
        }
    })?;
    let Some(key) = done["apiKey"].as_str().filter(|key| !key.is_empty()) else {
        return Err(Failed::Broke(
            say!("Grok Build にサインインできませんでした。").into(),
        ));
    };
    let account = Account {
        grok_key: key.to_owned(),
        email: done["email"].as_str().map(str::to_owned),
        expires_at: done["expiresAt"].as_u64(),
    };
    account.save(keys).map_err(Failed::Broke)?;
    Ok(account)
}

pub fn catalog(node: &dyn Node, account: &Account) -> Result<Vec<Entry>, String> {
    let ask = json!({"do": "models", "apiKey": account.grok_key});
    let done = node
        .talk(&ask, &AtomicBool::new(false), &mut |_| {})
        .map_err(Failed::why)?;
    crate::cursor::parse_catalog(&done)
}

pub struct Ask<'a> {
    pub account: &'a Account,
    pub model: &'a Selection,
    pub prompt: &'a str,
    pub agent: Option<&'a str>,
}

fn body_of(ask: &Ask<'_>, dir: &Path) -> Value {
    let images = images_of(ask.prompt);
    let prompt = match images.is_empty() {
        true => files::without_sent_images(ask.prompt),
        false => ask.prompt.to_owned(),
    };
    let images: Vec<Value> = images
        .iter()
        .map(|image| json!({"data": STANDARD.encode(&image.bytes), "mimeType": image.mime}))
        .collect();
    let mut model = json!({"id": ask.model.id});
    if !ask.model.params.is_empty() {
        model["params"] = json!(ask.model.params);
    }
    let mut body = json!({
        "do": "send",
        "apiKey": ask.account.grok_key,
        "model": model,
        "prompt": prompt,
        "images": images,
        "dir": dir,
    });
    if let Some(agent) = ask.agent {
        body["agentId"] = json!(agent);
    }
    body
}

pub fn answer(
    node: &dyn Node,
    dir: &Path,
    ask: &Ask<'_>,
    stop: &AtomicBool,
    on_text: &dyn Fn(&str),
) -> Result<Done, Failed> {
    let body = body_of(ask, dir);
    let mut heard = String::new();
    let mut shown = String::new();
    let done = node.talk(&body, stop, &mut |line| {
        if let Some(more) = line["text"].as_str() {
            heard.push_str(more);
            let now = writing(&heard);
            if now != shown {
                on_text(&now);
                shown = now;
            }
        }
    })?;
    let (Some(result), Some(agent)) = (done["result"].as_str(), done["agentId"].as_str()) else {
        return Err(Failed::Broke(crate::reply::unreadable(&done)));
    };
    Ok(Done {
        result: result.to_owned(),
        agent: agent.to_owned(),
    })
}

pub fn refusal(name: &str, message: &str) -> Failed {
    let headline = match name {
        "AuthenticationError" => say!("Grok Build にサインインし直してください。").into(),
        "RateLimitError" => Denial::RateLimit.headline(),
        "NetworkError" => {
            say!("Grok Build につながりません。少し待ってから送ってください。").into()
        }
        _ => say!("Grok Build が返事をできませんでした。別のモデルかサービスで送ってください。")
            .into(),
    };
    Failed::Refused(crate::fault(&headline, format!("{name} {message}")))
}

pub struct Installed {
    pub dir: PathBuf,
}

pub fn installed_in(dir: PathBuf) -> Arc<dyn Node> {
    Arc::new(Installed { dir })
}

fn version_of(text: &str) -> Option<(u32, u32)> {
    let mut parts = text.trim().trim_start_matches('v').split('.');
    Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
}

fn need_node() -> Failed {
    Failed::Refused(say!("Node.js 22.13 以降が必要です。nodejs.org から入れてください。").into())
}

fn unready(error: std::io::Error) -> Failed {
    Failed::Refused(crate::fault(
        say!("Grok Build の SDK を入れられませんでした。"),
        error,
    ))
}

fn turn_of<'a>(
    one: &'a Mutex<()>,
    stop: &AtomicBool,
) -> Result<std::sync::MutexGuard<'a, ()>, Failed> {
    loop {
        match one.try_lock() {
            Ok(held) => return Ok(held),
            Err(TryLockError::Poisoned(held)) => return Ok(held.into_inner()),
            Err(TryLockError::WouldBlock) if stop.load(Ordering::Relaxed) => {
                return Err(Failed::Stopped)
            }
            Err(TryLockError::WouldBlock) => std::thread::sleep(STEP),
        }
    }
}

fn install(via: &shell::Via, spec: &shell::Spec, stop: &AtomicBool) -> Result<(), Failed> {
    let (tx, events) = mpsc::channel();
    let running = shell::spawn_via(
        via,
        spec,
        move |event| drop(tx.send(event)),
        &shell::WSL_RETRY_WAITS,
    )
    .map_err(unready)?;
    let mut said = String::new();
    loop {
        if stop.load(Ordering::Relaxed) {
            running.kill().map_err(unready)?;
            return Err(Failed::Stopped);
        }
        match events.recv_timeout(STEP) {
            Ok(shell::Event::Stderr(line)) => {
                said.push_str(&line);
                said.push('\n');
            }
            Ok(shell::Event::Stdout(_)) | Err(mpsc::RecvTimeoutError::Timeout) => {}
            Ok(shell::Event::Exit(Some(0))) => return Ok(()),
            Ok(shell::Event::Exit(_)) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(unready(std::io::Error::other(said)))
            }
        }
    }
}

fn holds_sdk(dir: &Path) -> bool {
    let finished = std::fs::read_to_string(dir.join(INSTALLED)).is_ok_and(|kept| kept == VERSION);
    let manifest = dir.join("node_modules/@cursor/sdk/package.json");
    finished
        && std::fs::read_to_string(manifest)
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .is_some_and(|kept| kept["version"] == VERSION)
}

impl Installed {
    fn ready(&self, stop: &AtomicBool) -> Result<(), Failed> {
        static ONE: Mutex<()> = Mutex::new(());
        let _one = turn_of(&ONE, stop)?;
        let version = shell::command_of("node", &["--version"])
            .output()
            .map_err(|_| need_node())?;
        let version = String::from_utf8_lossy(&version.stdout);
        if version_of(&version).is_none_or(|version| version < NODE_FLOOR) {
            return Err(need_node());
        }
        std::fs::create_dir_all(&self.dir).map_err(unready)?;
        if !holds_sdk(&self.dir) {
            let package = format!("@cursor/sdk@{VERSION}");
            let args = ["install", "--no-audit", "--no-fund", package.as_str()];
            let mut npm = shell::Spec::direct("npm", args.map(str::to_owned).to_vec());
            npm.cwd = Some(self.dir.clone());
            install(&shell::Via::default(), &npm, stop)?;
            std::fs::write(self.dir.join(INSTALLED), VERSION).map_err(unready)?;
        }
        std::fs::write(self.dir.join("runner.mjs"), RUNNER).map_err(unready)
    }
}

impl Node for Installed {
    fn talk(
        &self,
        ask: &Value,
        stop: &AtomicBool,
        said: &mut dyn FnMut(&Value),
    ) -> Result<Value, Failed> {
        self.ready(stop)?;
        if stop.load(Ordering::Relaxed) {
            return Err(Failed::Stopped);
        }
        let gone = |e: std::io::Error| {
            Failed::Refused(crate::fault(
                say!("Grok Build の SDK を起動できませんでした。"),
                e,
            ))
        };
        let mut child = shell::command_of("node", &["runner.mjs"])
            .current_dir(&self.dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(gone)?;
        let (Some(mut input), Some(out), Some(mut err)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            return Err(gone(std::io::Error::other("stdio")));
        };
        let line = format!("{ask}\n");
        std::thread::spawn(move || {
            let _broken_pipe_shows_as_no_answer = input.write_all(line.as_bytes());
        });
        let errors = std::thread::spawn(move || {
            let mut text = String::new();
            let _partial_text_is_enough = err.read_to_string(&mut text);
            text
        });
        let (tx, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let limit = (ask["do"] == "login").then(|| std::time::Instant::now() + SIGN_IN_TIMEOUT);
        let ended = loop {
            if stop.load(Ordering::Relaxed)
                || limit.is_some_and(|at| std::time::Instant::now() > at)
            {
                break Err(Failed::Stopped);
            }
            match lines.recv_timeout(STEP) {
                Ok(line) => {
                    let Ok(value) = serde_json::from_str::<Value>(&line) else {
                        continue;
                    };
                    if let Some(done) = value.get("done") {
                        break Ok(done.clone());
                    }
                    if let Some(error) = value.get("error") {
                        let name = error["name"].as_str().unwrap_or_default();
                        let message = error["message"].as_str().unwrap_or_default();
                        break Err(refusal(name, message));
                    }
                    said(&value);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    let said = errors.join().unwrap_or_default();
                    let tail: String = said.chars().take(300).collect();
                    break Err(refusal("Exit", &tail));
                }
            }
        };
        let _already_exited = child.kill();
        let _reaped = child.wait();
        ended
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::MemoryKeys;

    struct Fake {
        lines: Vec<Value>,
        done: Value,
        asked: Mutex<Vec<Value>>,
    }

    impl Fake {
        fn new(lines: Vec<Value>, done: Value) -> Self {
            Self {
                lines,
                done,
                asked: Mutex::default(),
            }
        }
    }

    impl Node for Fake {
        fn talk(
            &self,
            ask: &Value,
            _: &AtomicBool,
            said: &mut dyn FnMut(&Value),
        ) -> Result<Value, Failed> {
            self.asked.lock().unwrap().push(ask.clone());
            self.lines.iter().for_each(said);
            Ok(self.done.clone())
        }
    }

    fn account() -> Account {
        Account {
            grok_key: "k3v8q7xk".into(),
            email: None,
            expires_at: None,
        }
    }

    #[test]
    fn signing_in_keeps_the_key_the_browser_made_and_signing_out_drops_it() {
        let node = Fake::new(
            vec![json!({"url": "https://q7xk2mvp.example"})],
            json!({"apiKey": "k3v8q7xk", "email": "q7@k3v8.example"}),
        );
        let keys = MemoryKeys::default();
        let mut opened = Vec::new();
        sign_in(&node, &keys, &AtomicBool::new(false), &mut |url| {
            opened.push(url.to_owned());
        })
        .unwrap();
        assert_eq!(opened, ["https://q7xk2mvp.example"]);
        let kept = Account::load(&keys).unwrap().unwrap();
        assert_eq!(kept.grok_key, "k3v8q7xk");
        assert_eq!(kept.email.as_deref(), Some("q7@k3v8.example"));
        sign_out(&keys).unwrap();
        assert_eq!(Account::load(&keys).unwrap(), None);
    }

    #[test]
    fn an_account_is_signed_in_until_its_key_expires() {
        let mut one = account();
        assert!(one.signed_in());
        one.expires_at = Some(now_ms() + 60_000);
        assert!(one.signed_in());
        one.expires_at = Some(now_ms() - 1);
        assert!(!one.signed_in());
    }

    #[test]
    fn a_reply_is_shown_as_it_arrives_and_keeps_the_agent() {
        let node = Fake::new(
            vec![json!({"text": "名前は"}), json!({"text": "まだ無い。"})],
            json!({"result": "名前はまだ無い。", "agentId": "agent-q7"}),
        );
        let model = Selection {
            id: "q7xk2mvp".into(),
            params: Vec::new(),
        };
        let account = account();
        let ask = Ask {
            account: &account,
            model: &model,
            prompt: "吾輩は猫である。",
            agent: Some("agent-k3"),
        };
        let shown = Mutex::new(Vec::new());
        let done = answer(
            &node,
            Path::new("q7xk2mvp"),
            &ask,
            &AtomicBool::new(false),
            &|text| shown.lock().unwrap().push(text.to_owned()),
        )
        .unwrap();
        assert_eq!(done.result, "名前はまだ無い。");
        assert_eq!(done.agent, "agent-q7");
        assert_eq!(*shown.lock().unwrap(), ["名前は", "名前はまだ無い。"]);
        let sent = node.asked.lock().unwrap().remove(0);
        assert_eq!(sent["agentId"], "agent-k3");
        assert_eq!(sent["model"], json!({"id": "q7xk2mvp"}));
        assert_eq!(sent["prompt"], "吾輩は猫である。");
    }

    #[test]
    fn node_versions_are_read_from_what_node_prints() {
        assert_eq!(version_of("v22.13.0\n"), Some((22, 13)));
        assert!(version_of("v22.12.9").unwrap() < NODE_FLOOR);
        assert!(version_of("v23.0.0").unwrap() >= NODE_FLOOR);
        assert_eq!(version_of("q7xk2mvp"), None);
    }

    fn npm() -> shell::Spec {
        shell::Spec::direct("q7xk2mvp", Vec::new())
    }

    #[test]
    fn cancelling_while_the_sdk_is_installed_ends_the_installer() {
        let fake = shell::fake::Fake::new(|io| {
            io.wait_for_a_stop();
            None
        });
        let done = install(&fake.via(), &npm(), &AtomicBool::new(true));
        assert!(matches!(done, Err(Failed::Stopped)));
        assert_eq!(fake.ended(), [1]);
    }

    #[test]
    fn an_installer_that_fails_is_reported_and_one_that_ends_well_is_not() {
        let fake = shell::fake::Fake::new(|mut io| {
            io.warn("k3v8q7xk");
            Some(i32::from(io.round == 1))
        });
        let failed = install(&fake.via(), &npm(), &AtomicBool::new(false));
        assert!(matches!(failed, Err(Failed::Refused(_))));
        install(&fake.via(), &npm(), &AtomicBool::new(false)).unwrap();
        assert!(fake.ended().is_empty());
    }

    #[test]
    fn a_cancelled_wait_for_another_install_gives_up() {
        let one = Mutex::new(());
        let held = one.lock().unwrap();
        let waited = turn_of(&one, &AtomicBool::new(true));
        assert!(matches!(waited, Err(Failed::Stopped)));
        drop(held);
        assert!(turn_of(&one, &AtomicBool::new(true)).is_ok());
    }

    #[test]
    fn a_half_installed_sdk_is_installed_again() {
        let dir = tempfile::tempdir().unwrap();
        let sdk = dir.path().join("node_modules/@cursor/sdk");
        std::fs::create_dir_all(&sdk).unwrap();
        let manifest = json!({"version": VERSION}).to_string();
        std::fs::write(sdk.join("package.json"), manifest).unwrap();
        assert!(!holds_sdk(dir.path()));
        std::fs::write(dir.path().join(INSTALLED), VERSION).unwrap();
        assert!(holds_sdk(dir.path()));
    }
}
