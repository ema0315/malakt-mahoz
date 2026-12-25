pub mod account;
mod act;
mod data_tools;
mod fetched;
mod gh;
pub mod studio;

pub mod mcp;
mod native;
pub mod pair;
pub mod pc;
pub mod plugins;
pub use malakt_plugins::manifest;
mod screen;
#[cfg(any(feature = "stage", not(any(target_os = "ios", target_os = "android"))))]
pub mod serve;
#[cfg(all(unix, not(target_os = "ios")))]
pub mod shell;
#[cfg(feature = "stage")]
mod stage;
mod strip;
mod suggest;
#[path = "../../term/src/keys.rs"]
pub mod terminal_keys;
#[path = "../../term/src/palette.rs"]
pub mod terminal_palette;
#[path = "../../core/src/mcp_transport.rs"]
pub mod transport;
mod tui;

use anyhow::{bail, ensure, Context, Result};
use malakt_core::{
    lock, now_ms,
    peer::{Packet, Review, Selection},
    Store,
};
use pair::{Event, Pair};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::Path;

pub fn missed_notice(s: &Store, caught: &malakt_core::catch::Caught) -> bool {
    native::incoming::miss(s, caught)
}

pub fn run_title(kind: &str, tasks: &[&str]) -> String {
    native::runs::title(kind, tasks)
}

pub fn files_shown(files: &Value) -> Vec<Value> {
    native::files_shown(files.as_array().map_or(&[][..], Vec::as_slice))
}

pub fn conversation(s: &Store, bot: &str, id: Option<&str>) -> Result<Value> {
    native::conversation(s, bot, id.map(str::to_owned), None, None)
}

pub fn ask(
    s: &mut Store,
    original: Value,
    values: std::collections::BTreeMap<String, String>,
    agent: &ureq::Agent,
) -> Result<Value> {
    native::chat::ask(s, original, values, agent)
}

pub fn busy() -> bool {
    native::chat::work::busy()
}

pub fn server_models(url: &str, within: std::time::Duration) -> Vec<String> {
    let models = native::chat::services::local_models(url, "", within);
    models.into_iter().map(|model| model.id).collect()
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Request {
    Screen {
        #[serde(flatten)]
        view: screen::View,
    },
    Act {
        #[serde(flatten)]
        act: act::Act,
    },
    Native {
        #[serde(flatten)]
        action: native::Action,
    },
    Addresses,
    Start {
        selection: Selection,
        address: String,
        listen: bool,
    },
    Poll,
    Approve {
        code: String,
    },
    Apply {
        choices: Vec<bool>,
    },
    Cancel,
}

const UNKNOWN: &str = "操作を完了できませんでした。アプリを開き直して、もう一度試してください";

fn japanese(text: &str) -> bool {
    text.chars()
        .any(|c| matches!(c, 'ぁ'..='ん' | 'ァ'..='ヶ' | '一'..='龠'))
}

fn told(error: &anyhow::Error) -> String {
    let whole = error.to_string();
    let mut line = malakt_ai::brief(&whole);
    if !japanese(line) {
        return UNKNOWN.to_owned();
    }
    while let Some((said, raw)) = line.rsplit_once(": ") {
        if japanese(raw) || !japanese(said) {
            break;
        }
        line = said;
    }
    let wrong = "入力が正しくありません: ";
    line.strip_prefix(wrong).unwrap_or(line).to_owned()
}

#[derive(Default)]
enum Stage {
    #[default]
    Idle,
    Pairing(Pair, Option<String>),
    Sending(Pair, Packet),
    Reviewing(Review),
}

pub struct Client {
    store: Store,
    stage: Stage,
    #[cfg(any(feature = "stage", not(any(target_os = "ios", target_os = "android"))))]
    folders_read: Option<std::time::Instant>,
}

fn task(t: &malakt_core::Task) -> Value {
    json!({"id":t.id,"title":t.title,"description":t.description,"status":t.status,"due":t.due,"workspace":t.workspace_id})
}

impl Client {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        static OPENING: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _one_at_a_time = OPENING.lock().unwrap_or_else(|e| e.into_inner());
        let mut store = Store::open(path)?;
        store.ensure_self()?;
        plugins::unpack_zips(&mut store);
        Ok(Self {
            store,
            stage: Stage::Idle,
            #[cfg(any(feature = "stage", not(any(target_os = "ios", target_os = "android"))))]
            folders_read: None,
        })
    }

    pub fn call(&mut self, input: &str) -> String {
        match self.handle(input) {
            Ok(value) => value.to_string(),
            Err(e) => {
                self.stage = Stage::Idle;
                json!({"error":told(&e)}).to_string()
            }
        }
    }

    fn handle(&mut self, input: &str) -> Result<Value> {
        let request: Request = serde_json::from_str(input)?;
        let s = &mut self.store;
        ensure!(lock::allows_outside(s, now_ms() / 1000)?, "ロック中です");
        match request {
            Request::Screen { view } => view.read(s),
            Request::Act { act } => act.run(s),
            Request::Native { action } => {
                s.undo_mark()?;
                let done = action.run(s);
                s.undo_mark()?;
                done
            }
            Request::Addresses => {
                let selections: Vec<_> = malakt_core::peer::Selection::ALL
                    .into_iter()
                    .map(|part| json!({"id":part,"name":part.label()}))
                    .collect();
                Ok(json!({"addresses":pair::addresses()?,"selections":selections}))
            }
            Request::Start {
                selection,
                address,
                listen,
            } => {
                self.stage = Stage::Idle;
                let pair = Pair::start(selection, &address, listen)?;
                let result = json!({"address":pair.address});
                self.stage = Stage::Pairing(pair, None);
                Ok(result)
            }
            Request::Poll => {
                let pair = match &self.stage {
                    Stage::Pairing(p, _) | Stage::Sending(p, _) => p,
                    _ => bail!("接続していません"),
                };
                match pair.poll()? {
                    Some(Event::Code(code)) => {
                        let Stage::Pairing(_, c) = &mut self.stage else {
                            bail!("接続し直してください")
                        };
                        *c = Some(code.clone());
                        Ok(json!({"code":code}))
                    }
                    Some(Event::Received(packet)) => {
                        let Stage::Sending(_, local) = std::mem::take(&mut self.stage) else {
                            bail!("相手の端末でコードを承認してください")
                        };
                        let review = local.review(packet)?;
                        let result = json!({"changes":review.changes()});
                        self.stage = Stage::Reviewing(review);
                        Ok(result)
                    }
                    None => Ok(json!({})),
                }
            }
            Request::Approve { code } => {
                let Stage::Pairing(pair, Some(expected)) = std::mem::take(&mut self.stage) else {
                    bail!("相手の端末とコードを見比べてください")
                };
                ensure!(code == expected, "照合コードが一致しません");
                let local = s.peer_packet(pair.selection)?;
                pair.approve(local.clone())?;
                self.stage = Stage::Sending(pair, local);
                Ok(json!({}))
            }
            Request::Apply { choices } => {
                let Stage::Reviewing(review) = std::mem::take(&mut self.stage) else {
                    bail!("相手の端末からデータが届いていません。つなぎ直してください")
                };
                review.apply(s, &choices)?;
                Ok(json!({}))
            }
            Request::Cancel => {
                self.stage = Stage::Idle;
                Ok(json!({}))
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lane {
    Edits,
    Views,
    Own,
}

const SLOW: [&str; 17] = [
    "answer",
    "account",
    "acp",
    "arrange",
    "ask",
    "bundle",
    "caldav",
    "console",
    "gh",
    "job",
    "local_servers",
    "mcp",
    "models",
    "page_net",
    "pc",
    "plugin",
    "shell",
];

fn lane(input: &str) -> Lane {
    let ask: Value = serde_json::from_str(input).unwrap_or_default();
    match ask["op"].as_str() {
        Some("screen") => Lane::Views,
        Some("native") if ask["action"].as_str().is_some_and(|a| SLOW.contains(&a)) => Lane::Own,
        _ => Lane::Edits,
    }
}

static EDITS: std::sync::Mutex<Option<Client>> = std::sync::Mutex::new(None);
static VIEWS: std::sync::Mutex<Option<Client>> = std::sync::Mutex::new(None);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Forget {
    forget: String,
}

fn forget(path: &str) -> Result<Value> {
    for kept in [&EDITS, &VIEWS] {
        let mut kept = kept
            .lock()
            .map_err(|_| anyhow::anyhow!("アプリを開き直してください"))?;
        if let Some(client) = kept.as_mut() {
            if client.store.path() == Some(Path::new(path)) {
                client.store.forget_in_memory()?;
            }
        }
    }
    Ok(json!({}))
}

pub fn request(path: &str, input: &str) -> String {
    if let Ok(ask) = serde_json::from_str::<Forget>(input) {
        return forget(&ask.forget)
            .unwrap_or_else(|e| json!({"error":told(&e)}))
            .to_string();
    }
    if let Ok(suggest) = serde_json::from_str::<suggest::Suggest>(input) {
        return suggest.run().to_string();
    }
    if let Ok(judge) = serde_json::from_str::<native::Judge>(input) {
        return judge.run().to_string();
    }
    if let Ok(strip) = serde_json::from_str::<strip::Strip>(input) {
        return strip.run().to_string();
    }
    if let Ok(fetched) = serde_json::from_str::<fetched::Fetched>(input) {
        return fetched.run().to_string();
    }
    if let Some(said) = pc::far::request(Path::new(path), input) {
        return said
            .unwrap_or_else(|e| match e.is::<pc::far::Away>() {
                true => json!({"error":told(&e),"away":true}),
                false => json!({"error":told(&e)}),
            })
            .to_string();
    }
    if let Ok(now) = serde_json::from_str::<pc::Now>(input) {
        return match now.run() {
            Ok(value) => value.to_string(),
            Err(e) => json!({"error":told(&e)}).to_string(),
        };
    }
    let run = || -> Result<String> {
        let kept = match lane(input) {
            Lane::Edits => &EDITS,
            Lane::Views => &VIEWS,
            Lane::Own => return Ok(Client::open(path)?.call(input)),
        };
        let mut current = kept
            .lock()
            .map_err(|_| anyhow::anyhow!("アプリを開き直してください"))?;
        if current
            .as_ref()
            .is_none_or(|c| c.store.path() != Some(Path::new(path)))
        {
            *current = Some(Client::open(path)?);
        }
        Ok(current.as_mut().context("データを開けません")?.call(input))
    };
    run().unwrap_or_else(|e| json!({"error":told(&e)}).to_string())
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_app_malakt_mobile_Main_call(
    mut env: jni::JNIEnv,
    _: jni::objects::JClass,
    path: jni::objects::JString,
    input: jni::objects::JString,
) -> jni::sys::jstring {
    let mut run = || -> jni::errors::Result<_> {
        let path: String = env.get_string(&path)?.into();
        let input: String = env.get_string(&input)?.into();
        Ok(env.new_string(request(&path, &input))?.into_raw())
    };
    run().unwrap_or(std::ptr::null_mut())
}

#[cfg(target_os = "ios")]
mod ios {
    use std::ffi::{c_char, CStr, CString};

    #[no_mangle]
    unsafe extern "C" fn malakt_call(path: *const c_char, input: *const c_char) -> *mut c_char {
        let path = CStr::from_ptr(path).to_string_lossy();
        let input = CStr::from_ptr(input).to_string_lossy();
        CString::new(super::request(&path, &input))
            .unwrap()
            .into_raw()
    }

    #[no_mangle]
    unsafe extern "C" fn malakt_free(value: *mut c_char) {
        drop(CString::from_raw(value));
    }
}

pub fn bot_tools(s: &Store) -> Result<Vec<Value>> {
    native::chat::every_tool(s)
}

pub fn ai_services() -> Value {
    native::chat::services::catalog(&[])
}

pub fn settings_catalog() -> Value {
    serde_json::from_str(include_str!("native/settings.json")).expect("設定の一覧")
}

pub(crate) fn web() -> ureq::Agent {
    ureq::Agent::config_builder()
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .root_certs(malakt_caldav::server_roots())
                .build(),
        )
        .build()
        .into()
}

#[cfg(test)]
mod tests {
    use super::{told, UNKNOWN};

    #[test]
    fn an_error_is_told_in_words_the_user_can_read() {
        for (error, shown) in [
            ("missing field `id` at line 1", UNKNOWN),
            ("PC を開けません: os error 2", "PC を開けません"),
            (
                "入力が正しくありません: 数字で入力してください",
                "数字で入力してください",
            ),
            ("止めました\nq7xk2mvp", "止めました"),
        ] {
            assert_eq!(told(&anyhow::anyhow!(error)), shown);
        }
    }
}
