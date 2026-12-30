pub mod account;
mod fetched;
mod gh;
mod icons;

pub mod mcp;
mod native;
pub mod pc;
use malakt_plugins::manifest;
use malakt_words::say;
mod select;
#[cfg(all(unix, not(target_os = "ios")))]
pub mod shell;
mod snapshot;
#[cfg(feature = "stage")]
mod stage;
mod strip;
mod suggest;
#[path = "../../term/src/keys.rs"]
pub mod terminal_keys;
#[path = "../../core/src/mcp_transport.rs"]
pub mod transport;

use anyhow::{bail, ensure, Context, Result};
use malakt_core::{
    lock, now_ms,
    peer::{Packet, Review, Selection},
    Store,
};
use malakt_link::pair::{self, Event, Pair};
use malakt_screens::{act, commands, data_tools, marked, plugins, screen, told};
pub use malakt_screens::{settings_catalog, terminal_palette};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::Path;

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
}

impl Client {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        native::answer_as_a_phone();
        Ok(Self {
            store: malakt_screens::open(path)?,
            stage: Stage::Idle,
        })
    }

    pub fn call(&mut self, input: &str) -> String {
        self.called(input, false)
    }

    fn called(&mut self, input: &str, home: bool) -> String {
        if !home {
            let passed = pc::hand::passed(&self.store, input);
            if let Err(e) = passed {
                return json!({"error":told(&e)}).to_string();
            }
        }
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
        ensure!(
            lock::allows_outside(s, now_ms() / 1000)?,
            say!("ロック中です")
        );
        match request {
            Request::Screen { view } => view.read(s),
            Request::Act { act } => act.run(s),
            Request::Native { action } => marked(s, |s| action.run(s)),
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
                    _ => bail!(say!("接続していません")),
                };
                match pair.poll()? {
                    Some(Event::Code(code)) => {
                        let Stage::Pairing(_, c) = &mut self.stage else {
                            bail!(say!("接続し直してください"))
                        };
                        *c = Some(code.clone());
                        Ok(json!({"code":code}))
                    }
                    Some(Event::Received(packet)) => {
                        let Stage::Sending(_, local) = std::mem::take(&mut self.stage) else {
                            bail!(say!("相手の端末でコードを承認してください"))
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
                    bail!(say!("相手の端末とコードを見比べてください"))
                };
                ensure!(code == expected, say!("照合コードが一致しません"));
                let local = s.peer_packet(pair.selection)?;
                pair.approve(local.clone())?;
                self.stage = Stage::Sending(pair, local);
                Ok(json!({}))
            }
            Request::Apply { choices } => {
                let Stage::Reviewing(review) = std::mem::take(&mut self.stage) else {
                    bail!(say!(
                        "相手の端末からデータが届いていません。つなぎ直してください"
                    ))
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

const SLOW: [&str; 18] = [
    "answer",
    "account",
    "acp",
    "agents_here",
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
struct Speak {
    speak: String,
    chosen: Option<String>,
    profile: Option<String>,
}

impl Speak {
    fn run(&self) -> Value {
        let profile = self.profile.as_deref().map(Path::new);
        let profile = profile.filter(|path| path.is_file());
        if let Some(store) = profile.and_then(|path| Store::open(path).ok()) {
            let _ = malakt_screens::plugins::speak(&store, Some(&self.speak));
        }
        let added = malakt_words::offered();
        let shown = malakt_words::choose(self.chosen.as_deref(), Some(&self.speak), &added);
        malakt_words::show(shown);
        let mut said = words_of(shown);
        said["languages"] = json!(languages());
        said["grown"] = json!(malakt_words::grown());
        said["greetings"] = json!(malakt_core::lock::GREETINGS.as_slice());
        said
    }
}

fn words_of(shown: malakt_words::Shown) -> Value {
    use malakt_words::{Lang, Shown};
    let words = match shown {
        Shown::BuiltIn(Lang::Ja) => json!({}),
        Shown::BuiltIn(Lang::En) => json!(malakt_words::english()),
        Shown::Added(tongue) => json!(tongue.whole()),
    };
    json!({"lang":shown.code(),"words":words})
}

fn languages() -> Vec<Value> {
    let all = malakt_words::languages().into_iter();
    all.map(|one| json!({"id":one.code,"name":one.name}))
        .collect()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Forget {
    forget: String,
}

fn forget(path: &str) -> Result<Value> {
    for kept in [&EDITS, &VIEWS] {
        let mut kept = kept
            .lock()
            .map_err(|_| anyhow::anyhow!(say!("アプリを開き直してください")))?;
        if let Some(client) = kept.as_mut() {
            if client.store.path() == Some(Path::new(path)) {
                client.store.forget_in_memory()?;
            }
        }
    }
    Ok(json!({}))
}

#[derive(Deserialize)]
struct Unsaved {
    prose: String,
}

#[derive(Deserialize)]
struct Greeter {
    greeter: String,
}

fn greeter(path: &str) -> Result<Value> {
    let settings = Client::open(pc::far::settings_of(Path::new(path)))?;
    if !lock::shows_bot(&settings.store)? {
        return Ok(json!({"shows":false}));
    }
    screen::look::greeter(&Client::open(path)?.store)
}

#[derive(Deserialize)]
struct Reopen {
    reopen: String,
    used: i64,
}

fn reopen(ask: &Reopen) -> Result<Value> {
    let store = Store::open(pc::far::settings_of(Path::new(&ask.reopen)))?;
    let after = lock::phone_auto_after(&store)?;
    Ok(json!({"open":lock::still_open(ask.used, now_ms() / 1000, after)}))
}

pub fn request(path: &str, input: &str) -> String {
    answer(path, input, false)
}

pub(crate) fn answer(path: &str, input: &str, home: bool) -> String {
    native::answer_as_a_phone();
    if let Ok(speak) = serde_json::from_str::<Speak>(input) {
        return speak.run().to_string();
    }
    if let Ok(ask) = serde_json::from_str::<Forget>(input) {
        return forget(&ask.forget)
            .unwrap_or_else(|e| json!({"error":told(&e)}))
            .to_string();
    }
    if let Ok(ask) = serde_json::from_str::<Greeter>(input) {
        return greeter(&ask.greeter)
            .unwrap_or_else(|e| json!({"error":told(&e)}))
            .to_string();
    }
    if let Ok(ask) = serde_json::from_str::<Reopen>(input) {
        return reopen(&ask)
            .unwrap_or_else(|e| json!({"error":told(&e)}))
            .to_string();
    }
    if let Ok(ask) = serde_json::from_str::<Unsaved>(input) {
        return json!({"blocks":malakt_core::prose::blocks(&ask.prose)}).to_string();
    }
    if let Ok(suggest) = serde_json::from_str::<suggest::Suggest>(input) {
        return suggest.run().to_string();
    }
    if let Ok(icons) = serde_json::from_str::<icons::Icons>(input) {
        return icons.run().to_string();
    }
    if let Ok(judge) = serde_json::from_str::<native::Judge>(input) {
        return judge.run().to_string();
    }
    if let Ok(strip) = serde_json::from_str::<strip::Strip>(input) {
        return strip.run().to_string();
    }
    if let Ok(follow) = serde_json::from_str::<strip::Follow>(input) {
        return follow.run().to_string();
    }
    if let Ok(select) = serde_json::from_str::<select::Select>(input) {
        return select.run().to_string();
    }
    if let Ok(fetched) = serde_json::from_str::<fetched::Fetched>(input) {
        return fetched.run().to_string();
    }
    if let Ok(shot) = serde_json::from_str::<snapshot::Snapshot>(input) {
        return shot.run().to_string();
    }
    if let Ok(take) = serde_json::from_str::<pc::take::Command>(input) {
        return take
            .run(Path::new(path))
            .unwrap_or_else(|e| json!({"error":told(&e)}))
            .to_string();
    }
    if let Some(said) = pc::far::request(Path::new(path), input) {
        return said
            .unwrap_or_else(|e| match e.is::<pc::far::Away>() {
                true => json!({"error":told(&e),"away":true}),
                false => json!({"error":told(&e)}),
            })
            .to_string();
    }
    if let Ok(hand) = serde_json::from_str::<pc::hand::Command>(input) {
        return hand
            .run(Path::new(path))
            .unwrap_or_else(|e| json!({"error":told(&e)}))
            .to_string();
    }
    if let Ok(feed) = serde_json::from_str::<pc::feed::Command>(input) {
        return feed
            .run(Path::new(path))
            .unwrap_or_else(|e| json!({"error":told(&e)}))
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
            Lane::Own => return Ok(Client::open(path)?.called(input, home)),
        };
        let mut current = kept
            .lock()
            .map_err(|_| anyhow::anyhow!(say!("アプリを開き直してください")))?;
        if current
            .as_ref()
            .is_none_or(|c| c.store.path() != Some(Path::new(path)))
        {
            *current = Some(Client::open(path)?);
        }
        Ok(current
            .as_mut()
            .context(say!("データを開けません"))?
            .called(input, home))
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
        native::chat::know_models(std::path::Path::new(&path));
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
        super::native::chat::know_models(std::path::Path::new(path.as_ref()));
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
    malakt_screens::native::services::catalog(&[])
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
    use malakt_words::{Lang, Shown};

    use super::*;

    #[test]
    fn a_phone_gets_every_word_in_english_and_none_in_japanese() {
        let english = words_of(Shown::BuiltIn(Lang::En));
        assert_eq!(english["words"]["保存"], "Save");
        let japanese = words_of(Shown::BuiltIn(Lang::Ja));
        assert_eq!(japanese["lang"], "ja");
        assert_eq!(japanese["words"], json!({}));
    }

    #[test]
    fn a_phone_gets_the_greetings_of_the_computer() {
        let asked = Speak {
            speak: "ja".into(),
            chosen: None,
            profile: None,
        };
        assert_eq!(
            asked.run()["greetings"],
            json!(malakt_core::lock::GREETINGS.as_slice())
        );
    }

    #[test]
    fn a_phone_reopens_within_the_time_to_lock_of_the_profile() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("q7xk2mvp.sqlite3");
        let path = path.to_str().unwrap();
        lock::set_phone_auto_after(&mut Store::open(path).unwrap(), Some(5)).unwrap();
        let open = |ago: i64| {
            let ask = json!({"reopen":path,"used":now_ms() / 1000 - ago});
            serde_json::from_str::<Value>(&request("", &ask.to_string())).unwrap()["open"].clone()
        };
        assert_eq!(open(60), json!(true));
        assert_eq!(open(360), json!(false));
    }

    #[test]
    fn a_phone_picks_from_every_language() {
        let known = malakt_words::languages();
        let shown = languages();
        assert_eq!(shown.len(), known.len());
        assert_eq!(shown[0], json!({"id":"ja","name":"日本語"}));
        assert_eq!(shown[1], json!({"id":"en","name":"English"}));
    }

    #[test]
    fn a_message_not_yet_kept_is_drawn_as_markdown_with_its_line_breaks() {
        let asked = json!({"prose":"**吾輩は**猫\n`である`\n- 名前\n"}).to_string();
        let drawn: Value = serde_json::from_str(&request("", &asked)).unwrap();
        assert_eq!(
            drawn["blocks"],
            json!([
                {"k":"text","spans":[{"t":"吾輩は","b":true},{"t":"猫\n"},{"t":"である","c":true}]},
                {"k":"list","start":null,"items":[
                    {"blocks":[{"k":"text","spans":[{"t":"名前"}]}]}
                ]}
            ])
        );
    }
}
