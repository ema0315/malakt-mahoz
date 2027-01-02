use crate::doing::{Calls, Kind};
use malakt_words::say;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::acp_options::{
    current, effort_option, is_boolean, legacy_models, model_option, settings, values, AgentModel,
};
use crate::acp_tools::{Call, Desk, SERVER, STIRRED};
use crate::acp_trouble::Snag;
use crate::files;
use crate::handing::Handing;
use crate::provider::CatalogModel;
use crate::provider::Compat;
use crate::shell::{self, Event, Follow, Shell, Spec, Voice};

pub const PROTOCOL_VERSION: u64 = 1;
pub const ENV_MIND: &str = "MALAKT_MAHOZ_MIND";
const AGY: &str = "agy";
const MUSE: &str = "muse";
const MUSE_ACP: (&str, &str) = ("MUSE_EXPERIMENTAL_ACP", "on");
const AGY_WINDOW: u64 = 200_000;
const AGY_AGENT: &str = "malakt-mahoz";
const AGY_AGENT_FILE: &str = "---\nname: malakt-mahoz\ndescription: Malakt Mahoz\nexcludeDefaultComponents: true\ntools:\n  - read_file\n  - search_web\n---\nFollow the instructions in the user message.\n";
const OPENCODE: &str = "opencode";
const OPENCODE_SETTINGS: (&str, &str) = (
    "OPENCODE_CONFIG_CONTENT",
    r#"{"agent":{"title":{"disable":true}},"permission":{"execute":"deny","automation_*":"deny","opencode_*":"deny","generate_*":"deny","classify":"deny"}}"#,
);
const OPENCODE_HELD: &str = r#"{"agent":{"title":{"disable":true},"build":{"permission":{"bash":"deny","edit":"deny"}},"general":{"permission":{"bash":"deny","edit":"deny"}}},"permission":{"execute":"deny","automation_*":"deny","opencode_*":"deny","generate_*":"deny","classify":"deny","bash":"deny","edit":"deny"}}"#;
const GROK_PACKAGE: &str = "@xai-official/grok";
const GROK_PROGRAMS: [&str; 4] = ["grok", "agent-host", "cursor-agent", "agent"];
const GROK_NO_EDITOR_LISTS: [&str; 4] = [
    "GROK_CURSOR_SKILLS_ENABLED",
    "GROK_CURSOR_MCPS_ENABLED",
    "GROK_CLAUDE_SKILLS_ENABLED",
    "GROK_CLAUDE_MCPS_ENABLED",
];
pub const MODELS_WAIT: Duration = Duration::from_secs(180);
pub const MODELS_FRESH_FOR: Duration = Duration::from_secs(60 * 60);
const AUTH_REQUIRED: i64 = -32000;
const METHOD_NOT_FOUND: i64 = -32601;
const LOOKING_UP: [&str; 3] = ["read", "search", "fetch"];
const CHANGING: [&str; 4] = ["execute", "edit", "delete", "move"];
const TOOLS_APART: [&str; 3] = ["acp-cursor", "acp-agy", "acp-pi"];
const RESULT_WITH_THE_FIRST: &str = "結果は、同じときに呼んだ最初のツールの返事にまとめています。";
const NOT_RUN: &str = "このツールはまだ実行していません。必要ならもう一度呼んでください。";
const GO_ON: &str =
    "使えないツールがありました。そのツールを使わずに、直前の依頼への答えの続きを書いてください。";
const REFUSED_HEAD: &str = "次の操作は許可していないので実行していません。";
const NOT_AGAIN: &str =
    "同じ操作は繰り返さず、自分のツールではなくアプリのツールを使ってください。";
const BY_MCP: &str = "アプリのツールは MCP サーバー malakt_app にあります。";
const BY_BLOCK: &str = "アプリのツールは、返事に malakt-tool のブロックを書いて呼びます。";
const BY_SHELL: &str = "コマンドの実行やファイルの変更には run_shell を使います。";
const BY_BROWSER: &str = "Web ページや投稿は browser で開き、read_browser で読みます。";
const FINISH_IT: &str = "直前の依頼を最後まで進めて、答えの続きを書いてください。";
const STUCK_AFTER: u32 = 2;
const OPERATION_SHOWN: usize = 60;
const SIGN_INS_ALREADY_DONE: [&str; 2] = ["cached_token", "cursor_login"];

#[derive(Debug, Clone, PartialEq, Eq)]
enum Goal {
    Reply {
        prompt: String,
        model: String,
        effort: Option<String>,
        settings: Vec<(String, String)>,
    },
    Models {
        model: String,
    },
    Quota,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Init,
    SignIn,
    New,
    Set,
    Wiring,
    Prompt,
    Quota,
    Done,
}

#[derive(Debug, Clone)]
struct Refused {
    what: &'static str,
    operation: String,
}

#[derive(Debug, Clone)]
pub struct Turn {
    name: String,
    cwd: String,
    goal: Goal,
    step: Step,
    waiting: u64,
    next_id: u64,
    session: String,
    options: Vec<Value>,
    legacy: Option<Value>,
    sign_in: Option<String>,
    version: Option<String>,
    system: Option<Value>,
    ephemeral: bool,
    model_set: bool,
    effort_set: bool,
    settings_set: usize,
    text: String,
    piece: usize,
    view: String,
    calls: Calls,
    offered: Vec<String>,
    refused: Vec<Refused>,
    denied: Option<Refused>,
    tried: HashSet<String>,
    stalled: u32,
    used: u64,
    outcome: Option<Result<String, String>>,
    models: Vec<CatalogModel>,
    writes: Vec<String>,
    gave_up: bool,
    thinking: bool,
    retry: Option<String>,
    unfinished: HashSet<String>,
    voice: Option<Voice>,
    wsl: bool,
    desk: Option<Arc<Desk>>,
    cut: Vec<Arc<Mutex<Option<Call>>>>,
    bare: Option<String>,
    sees_images: bool,
    pictured: Option<String>,
    unseen: bool,
    quota: Option<Value>,
}

pub const ANSWERED_PATIENCE: Duration = Duration::from_secs(3 * 60);
pub const SILENT_PATIENCE: Duration = Duration::from_secs(15 * 60);

impl Turn {
    pub fn reply(
        name: &str,
        cwd: &Path,
        prompt: String,
        model: &str,
        effort: Option<&str>,
        settings: Vec<(String, String)>,
    ) -> Self {
        Self::new(
            name,
            cwd,
            Goal::Reply {
                prompt,
                model: model.to_owned(),
                effort: effort.map(str::to_owned),
                settings,
            },
        )
    }

    pub fn models(name: &str, cwd: &Path, model: &str) -> Self {
        Self::new(
            name,
            cwd,
            Goal::Models {
                model: model.to_owned(),
            },
        )
    }

    fn new(name: &str, cwd: &Path, goal: Goal) -> Self {
        Self {
            name: name.to_owned(),
            cwd: cwd.display().to_string(),
            goal,
            step: Step::Init,
            waiting: 0,
            next_id: 1,
            session: String::new(),
            options: Vec::new(),
            legacy: None,
            sign_in: None,
            version: None,
            system: None,
            ephemeral: false,
            model_set: false,
            effort_set: false,
            settings_set: 0,
            text: String::new(),
            piece: 0,
            view: String::new(),
            calls: Calls::default(),
            offered: Vec::new(),
            refused: Vec::new(),
            denied: None,
            tried: HashSet::new(),
            stalled: 0,
            used: 0,
            outcome: None,
            models: Vec::new(),
            writes: Vec::new(),
            gave_up: false,
            thinking: false,
            retry: None,
            unfinished: HashSet::new(),
            voice: None,
            wsl: false,
            desk: None,
            cut: Vec::new(),
            bare: None,
            sees_images: false,
            pictured: None,
            unseen: false,
            quota: None,
        }
    }

    pub fn quota(name: &str, cwd: &Path) -> Self {
        Self::new(name, cwd, Goal::Quota)
    }

    pub fn hears(&mut self, agent: &str, shell: &Shell, voice: Voice) {
        if !TOOLS_APART.contains(&agent) {
            self.voice = Some(voice);
            self.wsl = shell.is_wsl();
        }
    }

    fn open_desk(&mut self) {
        let (Some(voice), Goal::Reply { prompt, .. }) = (self.voice.take(), &self.goal) else {
            return;
        };
        let Some(offered) = crate::wire::offered(prompt) else {
            return;
        };
        match Desk::open(&offered.tools, voice, self.wsl) {
            Ok(desk) => {
                self.desk = Some(Arc::new(desk));
                self.bare = Some(offered.bare);
            }
            Err(e) => eprintln!("{SERVER}: {e}"),
        }
    }

    fn first_prompt(&mut self) {
        let Goal::Reply { prompt, .. } = &self.goal else {
            return;
        };
        let listed = self.desk.as_ref().is_some_and(|desk| desk.listed());
        let text = match self.bare.take().filter(|_| listed) {
            Some(bare) => bare,
            None => {
                self.desk = None;
                prompt.clone()
            }
        };
        self.prompt(&text);
    }

    fn stirred(&mut self) {
        let Some(desk) = self.desk.clone() else {
            return;
        };
        if self.step == Step::Wiring {
            if desk.listed() || desk.given_up() {
                self.first_prompt();
            }
            return;
        }
        if self.step != Step::Prompt || self.outcome.is_some() {
            return;
        }
        let calls = desk.take_calls();
        if calls.is_empty() {
            return;
        }
        let mut said = self.reply_text().trim_end().to_owned();
        for call in &calls {
            if !said.is_empty() {
                said.push('\n');
            }
            said.push_str(&crate::wire::call_block(&call.name, &call.args));
        }
        self.cut = calls
            .into_iter()
            .map(|call| Arc::new(Mutex::new(Some(call))))
            .collect();
        refused_sign_in().remove(self.name.as_str());
        self.outcome = Some(Ok(said));
    }

    fn answer_calls(&mut self, more: &str) -> bool {
        let cut = std::mem::take(&mut self.cut);
        let late = self
            .desk
            .as_ref()
            .map(|desk| desk.take_calls())
            .unwrap_or_default();
        let waiting = !cut.is_empty() && self.step == Step::Prompt;
        let end = format!("## {}\n", crate::script::ASSISTANT);
        let results = more.strip_suffix(&end).unwrap_or(more).trim_end();
        let mut images = match waiting {
            true => files::sent_images(results),
            false => Vec::new(),
        };
        let mut results = results.to_owned();
        if !self.sees_images && !images.is_empty() {
            images.clear();
            results = files::without_sent_images(&results);
            self.unseen = true;
        }
        let cut = cut
            .into_iter()
            .filter_map(|call| call.lock().unwrap_or_else(PoisonError::into_inner).take());
        let mut answers: Vec<(Call, &str, bool)> = cut
            .enumerate()
            .map(|(at, call)| {
                let text = if at == 0 {
                    results.as_str()
                } else {
                    RESULT_WITH_THE_FIRST
                };
                (call, text, false)
            })
            .collect();
        answers.extend(late.into_iter().map(|call| (call, NOT_RUN, true)));
        for (call, text, failed) in answers {
            let images = match text == results {
                true => images.as_slice(),
                false => &[],
            };
            if let Err(e) = call.answer(text, images, failed) {
                eprintln!("{SERVER}: {e}");
            }
        }
        waiting
    }

    pub fn opening(&self) -> String {
        json!({
            "jsonrpc": "2.0",
            "id": 0,
            "method": "initialize",
            "params": {
                "protocolVersion": PROTOCOL_VERSION,
                "clientCapabilities": {
                    "fs": {"readTextFile": false, "writeTextFile": false},
                    "terminal": false,
                    "session": {"configOptions": {"boolean": {}}},
                    "_meta": {"parameterizedModelPicker": true}
                },
                "clientInfo": {
                    "name": "malakt-mahoz",
                    "title": "Malakt Mahoz",
                    "version": env!("CARGO_PKG_VERSION")
                }
            }
        })
        .to_string()
    }

    pub fn again(&mut self, prompt: &str) {
        self.unseen = false;
        self.text.clear();
        self.piece = 0;
        self.view.clear();
        self.refused.clear();
        self.denied = None;
        self.tried.clear();
        self.stalled = 0;
        self.outcome = None;
        self.thinking = false;
        self.retry = None;
        self.unfinished.clear();
        if !self.answer_calls(prompt) {
            self.prompt(prompt);
        }
    }

    pub fn outcome(&self) -> Option<&Result<String, String>> {
        self.outcome.as_ref()
    }

    pub fn gave_up(&self) -> bool {
        self.gave_up
    }

    fn answered(&self) -> bool {
        self.step == Step::Prompt && self.calls.now().is_none() && !self.text.trim().is_empty()
    }

    pub fn filled(&self, command: &str) -> bool {
        window(command).is_some_and(|window| self.used > crate::compact::room(window, 0))
    }

    pub fn listed(&self) -> &[CatalogModel] {
        &self.models
    }

    fn ask(&mut self, method: &str, params: Value) {
        self.waiting = self.next_id;
        self.next_id += 1;
        self.writes.push(
            json!({"jsonrpc": "2.0", "id": self.waiting, "method": method, "params": params})
                .to_string(),
        );
    }

    fn answer(&mut self, id: &Value, result: Value) {
        self.writes
            .push(json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string());
    }

    fn refuse(&mut self, id: &Value, method: &str) {
        self.writes.push(
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": {"code": METHOD_NOT_FOUND, "message": format!("{method} is not supported")}
            })
            .to_string(),
        );
    }

    fn fail(&mut self, error: String) {
        self.step = Step::Done;
        self.outcome = Some(Err(error));
    }

    fn failed_call(&self, error: &Value, headline: &str) -> String {
        if error.get("code").and_then(Value::as_i64) == Some(AUTH_REQUIRED) {
            refused_sign_in().insert(self.name.to_owned());
            return Snag::SignedOut.headline(&self.name);
        }
        let message = error
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let detail = error
            .get("data")
            .map(|data| match data {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            })
            .unwrap_or_default();
        crate::fault(headline, format!("{message} {detail}").trim())
    }

    fn no_such_model(&mut self, model: &str) {
        self.fail(Snag::NoSuchModel(model).headline(&self.name));
    }

    fn set_model(&mut self, model: &str, must: bool) {
        if model.is_empty() {
            return;
        }
        let (listed, now, option) = if let Some(option) = model_option(&self.options).cloned() {
            (values(&option), current(&option), Some(option))
        } else if let Some(legacy) = &self.legacy {
            let now = legacy["currentModelId"].as_str().unwrap_or_default();
            (legacy_models(legacy), now.to_owned(), None)
        } else {
            if must {
                self.fail(say!(
                    "{name} はモデルを選べません。モデルを空にしてください",
                    name = self.name
                ));
            }
            return;
        };
        if now == model {
            return;
        }
        if !listed.iter().any(|(id, _)| id == model) {
            if must {
                self.no_such_model(model);
            }
            return;
        }
        if let Some(option) = option {
            return self.set_option(&option, model);
        }
        self.step = Step::Set;
        if let Some(legacy) = &mut self.legacy {
            legacy["currentModelId"] = Value::String(model.to_owned());
        }
        let session = self.session.clone();
        self.ask(
            "session/set_model",
            json!({"sessionId": session, "modelId": model}),
        );
    }

    fn advance(&mut self) {
        let (model, wanted) = match self.goal.clone() {
            Goal::Quota => {
                self.step = Step::Quota;
                return self.ask("quota/status", json!({}));
            }
            Goal::Models { model } => (model, None),
            Goal::Reply {
                prompt,
                model,
                effort,
                settings,
            } => (model, Some((prompt, effort, settings))),
        };
        let waiting = self.waiting;
        if !self.model_set {
            self.model_set = true;
            self.set_model(&model, wanted.is_some());
            if self.waiting != waiting || self.step == Step::Done {
                return;
            }
        }
        if !self.effort_set {
            self.learn_settings();
        }
        let Some((_, effort, chosen)) = wanted else {
            self.step = Step::Done;
            self.outcome = Some(Ok(String::new()));
            return;
        };
        if !self.effort_set {
            self.effort_set = true;
            if let (Some(effort), Some(option)) = (effort, effort_option(&self.options).cloned()) {
                self.set_when_offered(&option, &effort);
            }
        }
        while self.waiting == waiting && self.settings_set < chosen.len() {
            let (id, value) = &chosen[self.settings_set];
            self.settings_set += 1;
            let option = self.options.iter().find(|option| option["id"] == **id);
            if let Some(option) = option.cloned() {
                self.set_when_offered(&option, value);
            }
        }
        if self.waiting != waiting {
            return;
        }
        match self.desk.as_ref().filter(|desk| !desk.listed()) {
            Some(desk) => {
                desk.wait_for_the_agent();
                self.step = Step::Wiring;
            }
            None => self.first_prompt(),
        }
    }

    fn prompt(&mut self, text: &str) {
        self.step = Step::Prompt;
        let session = self.session.clone();
        let mut images = files::sent_images(text);
        let mut said = text.to_owned();
        if !self.sees_images && !images.is_empty() {
            images.clear();
            said = files::without_sent_images(text);
            self.unseen = true;
        }
        self.pictured = (!images.is_empty()).then(|| text.to_owned());
        let mut content = vec![json!({"type": "text", "text": said})];
        content.extend(images.iter().map(|image| {
            json!({"type": "image", "mimeType": image.mime, "data": files::base64(&image.bytes)})
        }));
        self.ask(
            "session/prompt",
            json!({"sessionId": session, "prompt": content}),
        );
    }

    fn set_when_offered(&mut self, option: &Value, value: &str) {
        if current(option) != value && values(option).iter().any(|(v, _)| v == value) {
            self.set_option(option, value);
        }
    }

    fn set_option(&mut self, option: &Value, value: &str) {
        self.step = Step::Set;
        let mut params =
            json!({"sessionId": self.session, "configId": option["id"], "value": value});
        if is_boolean(option) {
            params["type"] = Value::String("boolean".to_owned());
            params["value"] = Value::Bool(value == "true");
        }
        self.ask("session/set_config_option", params);
    }

    fn open_session(&mut self) {
        self.step = Step::New;
        let cwd = self.cwd.clone();
        let entry = self.desk.as_ref().map(|desk| desk.entry());
        let servers = match entry {
            Some(Ok(entry)) => vec![entry],
            Some(Err(e)) => {
                eprintln!("{SERVER}: {e}");
                self.desk = None;
                Vec::new()
            }
            None => Vec::new(),
        };
        let mut params = json!({"cwd": cwd, "mcpServers": servers});
        if let Some(system) = &self.system {
            params["_meta"] = system.clone();
        }
        if self.ephemeral {
            params["_meta"]["codex"]["ephemeral"] = Value::Bool(true);
        }
        self.ask("session/new", params);
    }

    fn reply_text(&self) -> String {
        let (before, last) = self.text.split_at(self.piece);
        if self.piece > 0 && is_json(last) {
            return format!("{}{last}", crate::cursor::fenced_calls(before));
        }
        self.text.clone()
    }

    fn next_piece(&mut self) {
        let closed = &self.text[..crate::cursor::closed(&self.text)];
        let whole = crate::fence::before_empty_start(closed).trim_end().len();
        self.text.truncate(whole);
        if whole > 0 {
            self.text.push_str("\n\n");
        }
        self.piece = self.text.len();
        self.look();
    }

    fn look(&mut self) {
        let (before, last) = self.text.split_at(self.piece);
        let hidden = self.piece > 0 && is_json(last);
        self.view = crate::cursor::writing(if hidden { before } else { &self.text });
    }

    fn cancelled(&mut self) {
        let mut fresh = false;
        for refused in &self.refused {
            fresh |= self
                .tried
                .insert(format!("{} {}", refused.what, refused.operation));
        }
        self.stalled = if fresh { 0 } else { self.stalled + 1 };
        if self.stalled < STUCK_AFTER {
            let ask = self.go_on();
            self.denied = self.refused.pop().or(self.denied.take());
            self.refused.clear();
            self.next_piece();
            return self.prompt(&ask);
        }
        let why = match self.refused.last().or(self.denied.as_ref()) {
            Some(Refused { what, operation }) => Snag::NotAllowed {
                what,
                operation: &shortened(operation),
            }
            .headline(&self.name),
            None => Snag::NoReason.headline(&self.name),
        };
        self.fail(why);
    }

    fn go_on(&self) -> String {
        if self.refused.is_empty() {
            return GO_ON.to_owned();
        }
        let mut ask = String::from(REFUSED_HEAD);
        for Refused { what, operation } in &self.refused {
            ask.push_str(&format!("\n- {what} {operation}"));
        }
        ask.push('\n');
        ask.push_str(NOT_AGAIN);
        let offers = |name: &str| self.offered.iter().any(|tool| tool == name);
        if !self.offered.is_empty() {
            ask.push_str(match self.desk.as_ref().is_some_and(|desk| desk.listed()) {
                true => BY_MCP,
                false => BY_BLOCK,
            });
        }
        if offers("run_shell") {
            ask.push_str(BY_SHELL);
        }
        if offers("read_browser") {
            ask.push_str(BY_BROWSER);
        }
        ask.push_str(FINISH_IT);
        ask
    }

    fn respond(&mut self, message: &Value) {
        let error = message.get("error");
        let result = message.get("result").cloned().unwrap_or(Value::Null);
        match self.step {
            Step::Init => {
                if let Some(error) = error {
                    let text = self.failed_call(
                        error,
                        &say!("{name} を始められませんでした。", name = self.name),
                    );
                    return self.fail(text);
                }
                let version = result["protocolVersion"].as_u64();
                if version != Some(PROTOCOL_VERSION) {
                    let version = version
                        .map_or_else(|| say!("不明"; "version").to_owned(), |v| v.to_string());
                    return self.fail(Snag::Version(&version).headline(&self.name));
                }
                self.sign_in = sign_in_already_done(&result);
                self.sees_images = result["agentCapabilities"]["promptCapabilities"]["image"]
                    .as_bool()
                    .unwrap_or(false);
                self.ephemeral = offers_ephemeral_sessions(&result);
                self.version = result["agentInfo"]["version"].as_str().map(str::to_owned);
                if let Goal::Reply { prompt, .. } = &mut self.goal {
                    self.offered = crate::wire::offered(prompt)
                        .map(|offered| offered.tools)
                        .unwrap_or_default()
                        .into_iter()
                        .map(|tool| tool.name.into_owned())
                        .collect();
                    let handing = Handing::to(&result, prompt);
                    self.system = handing.meta();
                    *prompt = handing.message;
                }
                if result["agentCapabilities"]["mcpCapabilities"].is_object() {
                    self.open_desk();
                }
                self.open_session();
            }
            Step::SignIn => {
                if let Some(error) = error {
                    let text = self.failed_call(
                        error,
                        &say!("{name} のサインインを使えませんでした。", name = self.name),
                    );
                    return self.fail(text);
                }
                self.open_session();
            }
            Step::New => {
                if let Some(error) = error {
                    if error["code"].as_i64() == Some(AUTH_REQUIRED) {
                        if let Some(method) = self.sign_in.take() {
                            self.step = Step::SignIn;
                            return self.ask("authenticate", json!({"methodId": method}));
                        }
                    }
                    let text = self.failed_call(
                        error,
                        &say!("{name} の会話を始められませんでした。", name = self.name),
                    );
                    return self.fail(text);
                }
                let Some(session) = result["sessionId"].as_str() else {
                    return self.fail(say!(
                        "{name} から会話の ID が届きませんでした",
                        name = self.name
                    ));
                };
                self.session = session.to_owned();
                self.options = result["configOptions"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
                self.legacy = result.get("models").filter(|m| m.is_object()).cloned();
                self.models = self.catalog();
                self.advance();
            }
            Step::Set => {
                if let (Some(_), Goal::Models { .. }) = (error, &self.goal) {
                    self.step = Step::Done;
                    self.outcome = Some(Ok(String::new()));
                    return;
                }
                if let Some(error) = error {
                    let text = self.failed_call(
                        error,
                        &say!("{name} の設定を変えられませんでした。", name = self.name),
                    );
                    return self.fail(text);
                }
                if let Some(options) = result["configOptions"].as_array() {
                    self.options = options.clone();
                }
                self.advance();
            }
            Step::Prompt if !self.cut.is_empty() => self.step = Step::Done,
            Step::Prompt => {
                if let Some(error) = error {
                    if files::refuses_images(&error.to_string()) {
                        if let Some(text) = self.pictured.take() {
                            self.sees_images = false;
                            return self.prompt(&text);
                        }
                    }
                    let headline = crate::acp_trouble::headline(&self.name, error);
                    let text = self.failed_call(error, &headline);
                    return self.fail(text);
                }
                match result["stopReason"].as_str() {
                    Some("refusal") => self.fail(Snag::Declined.headline(&self.name)),
                    Some("cancelled") => self.cancelled(),
                    Some("max_tokens" | "max_turn_requests") if self.text.trim().is_empty() => {
                        self.fail(Snag::OutputLimit.headline(&self.name))
                    }
                    _ => {
                        self.step = Step::Done;
                        refused_sign_in().remove(self.name.as_str());
                        let mut said = self.reply_text();
                        if self.unseen {
                            said.insert_str(0, crate::wire::IMAGES_UNSEEN);
                        }
                        self.outcome = Some(Ok(said));
                    }
                }
            }
            Step::Quota => {
                if let Some(error) = error {
                    let text = self.failed_call(
                        error,
                        &say!("{name} の会話を始められませんでした。", name = self.name),
                    );
                    return self.fail(text);
                }
                self.step = Step::Done;
                self.outcome = Some(Ok(result.to_string()));
            }
            Step::Wiring | Step::Done => {}
        }
    }

    fn update(&mut self, update: &Value) -> bool {
        if matches!(
            update["sessionUpdate"].as_str(),
            Some("agent_message_chunk" | "agent_thought_chunk" | "tool_call")
        ) {
            self.retry = None;
        }
        match update["sessionUpdate"].as_str() {
            Some("usage_update") => {
                self.used = update["used"].as_u64().unwrap_or(self.used);
                false
            }
            Some("agent_message_chunk") => {
                if let Some(text) = update["content"]["text"].as_str() {
                    self.text.push_str(text);
                    self.calls.wrote();
                    self.thinking = false;
                    self.look();
                }
                false
            }
            Some("agent_thought_chunk") => {
                self.calls.think();
                self.thinking = true;
                false
            }
            Some("tool_call") => {
                let id = update["toolCallId"].as_str().unwrap_or_default();
                let kind = kind_of(update).unwrap_or(Kind::Other);
                self.calls.start(id, kind, target_of(update));
                self.thinking = false;
                if ended(update) {
                    self.calls.end(id);
                } else {
                    self.unfinished.insert(id.to_owned());
                }
                self.next_piece();
                true
            }
            Some("tool_call_update") => {
                let id = update["toolCallId"].as_str().unwrap_or_default();
                self.thinking = false;
                if ended(update) {
                    self.calls.end(id);
                    self.unfinished.remove(id);
                } else {
                    self.calls.change(id, kind_of(update), target_of(update));
                }
                true
            }
            Some("session_info_update") => {
                if let Some(kind) = update["_meta"]["opencode/retry"]["error"]["type"].as_str() {
                    self.retry = Some(kind.to_owned());
                }
                true
            }
            Some("config_option_update") => {
                if let Some(options) = update["configOptions"].as_array() {
                    self.options = options.clone();
                }
                true
            }
            _ => true,
        }
    }

    fn permission(&mut self, id: &Value, params: &Value) {
        let asked = params["toolCall"]["kind"].as_str().unwrap_or_default();
        let ours = self.desk.is_some()
            && params.to_string().contains(SERVER)
            && (params["_meta"]["is_mcp_tool_approval"] == true || !CHANGING.contains(&asked));
        let kinds: &[&str] = if ours || LOOKING_UP.contains(&asked) {
            &["allow_once", "allow_always"]
        } else {
            let what = match asked {
                "execute" => say!("コマンドの実行"; "refused"),
                "edit" | "delete" | "move" => say!("ファイルの変更"; "refused"),
                _ => say!("ツールの使用"; "refused"),
            };
            let title = params["toolCall"]["title"].as_str().unwrap_or_default();
            self.refused.push(Refused {
                what,
                operation: title.split_whitespace().collect::<Vec<_>>().join(" "),
            });
            &["reject_once", "reject_always"]
        };
        let options = params["options"].as_array().cloned().unwrap_or_default();
        let picked = kinds.iter().find_map(|kind| {
            options
                .iter()
                .find(|option| option["kind"].as_str() == Some(kind))
                .and_then(|option| option["optionId"].as_str())
        });
        let outcome = match picked {
            Some(id) => json!({"outcome": "selected", "optionId": id}),
            None => json!({"outcome": "cancelled"}),
        };
        self.answer(id, json!({"outcome": outcome}));
    }

    fn current_model(&self) -> String {
        match (model_option(&self.options), &self.legacy) {
            (Some(option), _) => current(option),
            (None, Some(legacy)) => legacy["currentModelId"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            (None, None) => String::new(),
        }
    }

    fn catalog(&self) -> Vec<CatalogModel> {
        let mut listed = match (model_option(&self.options), &self.legacy) {
            (Some(option), _) => values(option),
            (None, Some(legacy)) => legacy_models(legacy),
            (None, None) => Vec::new(),
        };
        let now = self.current_model();
        if !listed.iter().any(|(id, _)| *id == now) {
            listed.push((now.clone(), String::new()));
        }
        listed
            .into_iter()
            .map(|(id, name)| CatalogModel {
                agent: Some(AgentModel {
                    current: id == now,
                    settings: None,
                    version: self.version.clone(),
                }),
                id,
                name: Some(name).filter(|n| !n.is_empty()),
                api: None,
                efforts: Vec::new(),
                tools: None,
                vision: None,
                context: None,
                cursor: None,
            })
            .collect()
    }

    fn learn_settings(&mut self) {
        let efforts: Vec<String> = effort_option(&self.options)
            .map(values)
            .unwrap_or_default()
            .into_iter()
            .map(|(value, _)| value)
            .filter(|value| value != "default")
            .collect();
        let found = settings(&self.options);
        let now = self.current_model();
        if let Some(entry) = self.models.iter_mut().find(|m| m.id == now) {
            entry.efforts = efforts;
            if let Some(agent) = &mut entry.agent {
                agent.settings = Some(found);
            }
        }
    }
}

fn is_json(text: &str) -> bool {
    let text = text.trim_start();
    text.starts_with('{') || text.starts_with("```json")
}

fn sign_in_already_done(initialized: &Value) -> Option<String> {
    if let Some(method) = initialized["_meta"]["defaultAuthMethodId"].as_str() {
        return Some(method.to_owned());
    }
    initialized["authMethods"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|method| method["id"].as_str())
        .find(|id| SIGN_INS_ALREADY_DONE.contains(id))
        .map(str::to_owned)
}

fn offers_ephemeral_sessions(initialized: &Value) -> bool {
    initialized["agentCapabilities"]["sessionCapabilities"]["_meta"]["ephemeral"].is_object()
}

pub fn with_known_settings(
    mut listed: Vec<CatalogModel>,
    known: &[CatalogModel],
) -> Vec<CatalogModel> {
    for model in &mut listed {
        let Some(agent) = model.agent.as_mut().filter(|a| a.settings.is_none()) else {
            continue;
        };
        let before = known.iter().find(|k| k.id == model.id);
        let Some((before, known)) = before.and_then(|b| Some((b, b.agent.as_ref()?))) else {
            continue;
        };
        if known.version == agent.version {
            agent.settings = known.settings.clone();
            model.efforts = before.efforts.clone();
        }
    }
    listed
}

impl Follow for Turn {
    fn take_quota(&mut self) -> Option<Value> {
        self.quota.take()
    }

    fn line(&mut self, line: &str) -> bool {
        let line = line.trim().trim_start_matches('\u{feff}');
        if line == STIRRED {
            self.stirred();
            return false;
        }
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            return true;
        };
        let id = message.get("id").cloned();
        match (message.get("method").and_then(Value::as_str), id) {
            (Some("session/update"), None) => self.update(&message["params"]["update"]),
            (Some("quota/status_update"), None) => {
                self.quota = Some(message["params"].clone());
                true
            }
            (Some("session/request_permission"), Some(id)) => {
                self.permission(&id, &message["params"]);
                true
            }
            (Some(method), Some(id)) => {
                self.refuse(&id, method);
                true
            }
            (Some(_), None) => true,
            (None, Some(id)) => {
                if id.as_u64() == Some(self.waiting) && self.step != Step::Done {
                    self.respond(&message);
                }
                true
            }
            (None, None) => true,
        }
    }

    fn shown(&self) -> &str {
        &self.view
    }

    fn done(&self) -> bool {
        self.outcome.is_some()
    }

    fn doing(&self) -> Option<&str> {
        match &self.retry {
            Some(kind) => Some(crate::acp_trouble::retrying(kind)),
            None => self.calls.now(),
        }
    }

    fn take_writes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.writes)
    }

    fn patience(&self) -> Option<Duration> {
        if self.outcome.is_some() || self.thinking || !self.unfinished.is_empty() {
            return None;
        }
        Some(match self.answered() {
            true => ANSWERED_PATIENCE,
            false => SILENT_PATIENCE,
        })
    }

    fn give_up(&mut self) {
        if self.outcome.is_some() {
            return;
        }
        self.gave_up = true;
        if self.answered() {
            let note = say!(
                "（{name} から終わりの知らせが届かないため、ここまでを返事にします）",
                name = self.name
            );
            let text = format!("{}\n\n{note}", self.reply_text().trim_end());
            self.step = Step::Done;
            refused_sign_in().remove(self.name.as_str());
            self.outcome = Some(Ok(text));
        } else if let Some(why) = self
            .retry
            .as_deref()
            .and_then(|kind| crate::acp_trouble::known(&self.name, kind))
        {
            self.fail(why);
        } else {
            self.fail(Snag::Silent.headline(&self.name));
        }
    }
}

fn shortened(operation: &str) -> String {
    match operation.char_indices().nth(OPERATION_SHOWN) {
        Some((end, _)) => format!("{}…", &operation[..end]),
        None => operation.to_owned(),
    }
}

pub fn command_words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut started = false;
    let mut quote: Option<char> = None;
    for c in line.trim().chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => word.push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                started = true;
            }
            None if c.is_whitespace() => {
                if started {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            None => {
                word.push(c);
                started = true;
            }
        }
    }
    if started {
        words.push(word);
    }
    words
}

fn program_name(command: &str) -> Option<String> {
    let program = command_words(command).into_iter().next()?;
    let file = program.rsplit(['/', '\\']).next()?;
    file.split('.').next().map(str::to_owned)
}

pub fn window(command: &str) -> Option<u64> {
    (program_name(command)? == AGY).then_some(AGY_WINDOW)
}

fn lighter(command: &str, dir: &Path) -> Result<String, String> {
    let words = command_words(command);
    let takes_an_agent = program_name(command).as_deref() == Some(AGY)
        && words.iter().any(|word| word == "acp")
        && !words.iter().any(|word| word.starts_with("--agent"));
    if !takes_an_agent {
        return Ok(command.to_owned());
    }
    let folder = dir.join(".agents").join("agents").join(AGY_AGENT);
    std::fs::create_dir_all(&folder)
        .and_then(|()| std::fs::write(folder.join("agent.md"), AGY_AGENT_FILE))
        .map_err(|e| {
            crate::fault(
                &say!("{name} を起動できませんでした。", name = "Antigravity"),
                e,
            )
        })?;
    Ok(format!("{command} --agent {AGY_AGENT}"))
}

fn is_grok(command: &str) -> bool {
    program_name(command).is_some_and(|name| GROK_PROGRAMS.contains(&name.as_str()))
        || command_words(command)
            .iter()
            .any(|word| word.starts_with(GROK_PACKAGE))
}

fn env_of(command: &str) -> Vec<(String, String)> {
    if is_grok(command) {
        return GROK_NO_EDITOR_LISTS
            .iter()
            .map(|name| ((*name).to_owned(), "false".to_owned()))
            .collect();
    }
    let (name, value) = match program_name(command).as_deref() {
        Some(MUSE) => MUSE_ACP,
        Some(OPENCODE) => OPENCODE_SETTINGS,
        _ => return Vec::new(),
    };
    vec![(name.to_owned(), value.to_owned())]
}

pub fn hold_to_the_app(spec: &mut Spec) {
    for (name, value) in &mut spec.env {
        if name == OPENCODE_SETTINGS.0 {
            OPENCODE_HELD.clone_into(value);
        }
    }
}

static REFUSED_SIGN_IN: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

fn refused_sign_in() -> std::sync::MutexGuard<'static, BTreeSet<String>> {
    REFUSED_SIGN_IN
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

pub fn is_signed_out(name: &str) -> bool {
    refused_sign_in().contains(name)
}

static SIGNED_OUT_IN: Mutex<BTreeMap<(String, String), Shell>> = Mutex::new(BTreeMap::new());

fn signed_out_shells() -> std::sync::MutexGuard<'static, BTreeMap<(String, String), Shell>> {
    SIGNED_OUT_IN.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn signed_out_in(name: &str, chat: &str, shell: &Shell) {
    signed_out_shells().insert((name.to_owned(), chat.to_owned()), shell.clone());
}

pub fn sign_in_shell(name: &str, chat: &str) -> Option<Shell> {
    signed_out_shells()
        .get(&(name.to_owned(), chat.to_owned()))
        .cloned()
}

fn sign_in_of(program: &str) -> &'static str {
    match program {
        "cursor-agent" | "agent" | "agent-host" | "codex" | "copilot" | "muse" => " login",
        "opencode" => " auth login",
        "goose" => " configure",
        _ => "",
    }
}

fn sign_in_command(command: &str, installed: &dyn Fn(&str) -> bool) -> String {
    if command.contains("claude-agent-acp") {
        return match installed("claude") {
            true => "claude auth login".to_owned(),
            false => "npx -y @anthropic-ai/claude-code auth login".to_owned(),
        };
    }
    if command.contains("codex-acp") {
        return match installed("codex") {
            true => "codex login".to_owned(),
            false => "npx -y @openai/codex login".to_owned(),
        };
    }
    if command.contains("pi-acp") {
        return match installed("pi") {
            true => "pi".to_owned(),
            false => "npx -y @mariozechner/pi-coding-agent".to_owned(),
        };
    }
    let ways = ways(command);
    let unfound = match ways.len() {
        1 => command,
        _ => ways.last().map_or(command, String::as_str),
    };
    let way = ways
        .iter()
        .find(|way| installed(&program(way)))
        .map_or(unfound, String::as_str);
    if way.starts_with(GROK_NPX) {
        return format!("{GROK_NPX} login");
    }
    let program = program(way);
    format!("{program}{}", sign_in_of(&program))
}

fn in_sh(script: &str) -> String {
    format!("sh -c '{script}'")
}

pub fn sign_in_line(command: &str, shell: &Shell) -> String {
    if !shell.is_wsl() {
        return sign_in_command(command, &shell::installed);
    }
    let fetched = ["claude-agent-acp", "codex-acp", "pi-acp"];
    if let Some(adapter) = fetched.into_iter().find(|a| command.contains(a)) {
        let program = match adapter {
            "claude-agent-acp" => "claude",
            "codex-acp" => "codex",
            _ => "pi",
        };
        return in_sh(&format!(
            "if command -v {program} >/dev/null 2>&1; then {}; else {}; fi",
            sign_in_command(command, &|_| true),
            sign_in_command(command, &|_| false)
        ));
    }
    let ways = ways(command);
    match ways.as_slice() {
        [first, .., last] => {
            let tries: String = ways[1..ways.len() - 1]
                .iter()
                .map(|way| {
                    format!(
                        "elif command -v {0} >/dev/null 2>&1; then {1}; ",
                        program(way),
                        sign_in_command(way, &|_| true)
                    )
                })
                .collect();
            in_sh(&format!(
                "if command -v {} >/dev/null 2>&1; then {}; {tries}else {}; fi",
                program(first),
                sign_in_command(first, &|_| true),
                sign_in_command(last, &|_| true)
            ))
        }
        _ => sign_in_command(command, &|_| true),
    }
}

#[derive(Debug, Clone)]
pub struct Launch {
    pub spec: Spec,
    pub dir: PathBuf,
    pub missing: String,
}

const GROK_NPX: &str = "npx -y @xai-official/grok@latest";
const SAME_AGENTS: [(&str, &[&str]); 1] =
    [("cursor-agent", &["cursor-agent", "agent", "agent-host"])];

fn ways(command: &str) -> Vec<String> {
    let command = command.trim();
    SAME_AGENTS
        .iter()
        .find_map(|(usual, programs)| {
            let rest = command.strip_prefix(usual)?;
            (rest.is_empty() || rest.starts_with(' ')).then(|| {
                programs
                    .iter()
                    .map(|program| format!("{program}{rest}"))
                    .collect()
            })
        })
        .unwrap_or_else(|| vec![command.to_owned()])
}

fn program(way: &str) -> String {
    command_words(way).into_iter().next().unwrap_or_default()
}

pub fn programs(command: &str) -> Vec<String> {
    ways(command).iter().map(|way| program(way)).collect()
}

fn agent_spec(command: &str, shell: &Shell, installed: impl Fn(&str) -> bool) -> Spec {
    let mut spec = started(command, shell, installed);
    spec.env.extend(env_of(command));
    spec
}

fn started(command: &str, shell: &Shell, installed: impl Fn(&str) -> bool) -> Spec {
    let ways = ways(command);
    if shell.is_wsl() {
        let tries: String = match ways.as_slice() {
            [_] => String::new(),
            ways => ways
                .iter()
                .map(|way| {
                    format!(
                        "command -v {} >/dev/null 2>&1 && exec {way}; ",
                        program(way)
                    )
                })
                .collect(),
        };
        return shell.program_spec(&format!("{tries}{}", command.trim()), &[]);
    }
    let way = ways
        .iter()
        .find(|way| installed(&program(way)))
        .map_or(command, String::as_str);
    let mut words = command_words(way).into_iter();
    Spec::direct(&words.next().unwrap_or_default(), words.collect())
}

pub fn spec(command: &str, shell: &Shell) -> Spec {
    agent_spec(command, shell, shell::installed)
}

pub fn unified_install(shell: &Shell) -> &'static str {
    match cfg!(windows) && !shell.is_wsl() {
        // https://docs.grok.com/build/overview
        true => "irm https://x.ai/cli/unified/install.ps1 | iex",
        // https://docs.grok.com/build/overview
        false => "curl -fsSL https://x.ai/cli/unified/install.sh | bash",
    }
}

pub fn launch(name: &str, command: &str, dir: &Path, shell: &Shell) -> Result<Launch, String> {
    let mut words = command_words(command).into_iter();
    let Some(program) = words.next() else {
        return Err(say!(
            "{name} のコマンドが入っていません。「設定」の「名前と接続先」に入れてください",
            name
        ));
    };
    let missing = match ways(command).len() {
        1 => say!(
            "{name} のコマンド {program} が {shell} に見つかりません。入れるか、シェルを変えてください",
            shell = shell.name(),
            name,
            program
        ),
        _ => say!(
            "{name} が {shell} に見つかりません。{install} で入れて、agent-host login でサインインしてください",
            shell = shell.name(),
            install = unified_install(shell),
            name
        ),
    };
    let command = lighter(command, dir)?;
    let mut spec = spec(&command, shell);
    let agent_dir = if shell.is_wsl() {
        PathBuf::from(malakt_term::drop::wsl_path(&dir.display().to_string()))
    } else {
        dir.to_path_buf()
    };
    spec.env.push((ENV_MIND.to_owned(), "1".to_owned()));
    spec.keep_stdin = true;
    spec.cwd = Some(dir.to_path_buf());
    Ok(Launch {
        spec,
        dir: agent_dir,
        missing,
    })
}

pub fn start_failure(name: &str, missing: &str, error: &std::io::Error) -> String {
    if error.kind() == std::io::ErrorKind::NotFound {
        return missing.to_owned();
    }
    crate::fault(&say!("{name} を起動できませんでした。", name), error)
}

pub fn ended_early(name: &str, missing: &str, code: Option<i32>, output: &str) -> String {
    if code == Some(shell::NOT_FOUND_CODE) {
        return missing.to_owned();
    }
    crate::fault(&say!("{name} が返事の途中で終わりました。", name), output)
}

pub fn work_dir() -> Result<PathBuf, String> {
    let dir = std::env::temp_dir().join("malakt-mahoz-acp");
    crate::cursor::fence(&dir)
        .map_err(|e| say!("{path} を作れませんでした: {e}", path = dir.display(), e))?;
    Ok(dir)
}

pub fn own_dir() -> Result<PathBuf, String> {
    let dir = std::env::temp_dir().join("malakt-mahoz-acp-own");
    std::fs::create_dir_all(&dir)
        .map_err(|e| say!("{path} を作れませんでした: {e}", path = dir.display(), e))?;
    Ok(dir)
}

pub fn ask_models(
    compat: &Compat,
    shell: &Shell,
    model: &str,
) -> Result<Vec<CatalogModel>, String> {
    let launch = launch(compat.name, compat.base, &work_dir()?, shell)?;
    list_models(compat.name, &launch, model, MODELS_WAIT)
}

pub fn list_models(
    name: &str,
    launch: &Launch,
    model: &str,
    wait: Duration,
) -> Result<Vec<CatalogModel>, String> {
    list_models_via(&shell::Via::default(), name, launch, model, wait)
}

fn run_turn(
    via: &shell::Via,
    name: &str,
    launch: &Launch,
    mut turn: Turn,
    wait: Duration,
    late: impl Fn() -> String,
) -> Result<Turn, String> {
    let mut spec = launch.spec.clone();
    spec.stdin = Some(turn.opening());
    let (tx, rx) = std::sync::mpsc::channel::<Event>();
    let sink = move |event| drop(tx.send(event));
    let handle = shell::spawn_via(via, &spec, sink, &shell::WSL_RETRY_WAITS)
        .map_err(|e| start_failure(name, &launch.missing, &e))?;
    let until = Instant::now() + wait;
    let mut said: Vec<String> = Vec::new();
    let ended = loop {
        let left = until.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(Event::Stdout(line)) => {
                turn.line(&line);
                let unsent = turn
                    .take_writes()
                    .iter()
                    .find_map(|write| handle.write_line(write).err());
                if let Some(e) = unsent {
                    break Some(start_failure(name, &launch.missing, &e));
                }
                if turn.done() {
                    break None;
                }
            }
            Ok(Event::Stderr(line)) => said.push(line),
            Ok(Event::Exit(code)) => {
                let tail = crate::clip_tail(&said.join("\n"), 2000);
                break Some(ended_early(name, &launch.missing, code, &tail));
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                let tail = crate::clip_tail(&said.join("\n"), 2000);
                break Some(ended_early(name, &launch.missing, None, &tail));
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                break Some(late());
            }
        }
    };
    if let Err(e) = handle.kill() {
        return Err(crate::fault(
            &say!("{name} を止められませんでした。", name),
            e,
        ));
    }
    match ended {
        Some(error) => Err(error),
        None => Ok(turn),
    }
}

fn list_models_via(
    via: &shell::Via,
    name: &str,
    launch: &Launch,
    model: &str,
    wait: Duration,
) -> Result<Vec<CatalogModel>, String> {
    let turn = Turn::models(name, &launch.dir, model);
    let turn = run_turn(via, name, launch, turn, wait, || {
        say!(
            "{name} がモデルの一覧を {seconds} 秒以内に返しませんでした",
            seconds = wait.as_secs(),
            name
        )
    })?;
    match turn.outcome() {
        Some(Err(error)) => Err(error.clone()),
        _ => Ok(turn.listed().to_vec()),
    }
}

const QUOTA_WAIT: Duration = Duration::from_secs(60);

pub fn ask_quota(shell: &Shell) -> Result<Value, String> {
    let compat = crate::gauge::Plan::ClaudeCode
        .provider()
        .compat()
        .ok_or_else(crate::usage::unavailable)?;
    let launch = launch(compat.name, compat.base, &work_dir()?, shell)?;
    quota_via(&shell::Via::default(), compat.name, &launch, QUOTA_WAIT)
}

fn quota_via(
    via: &shell::Via,
    name: &str,
    launch: &Launch,
    wait: Duration,
) -> Result<Value, String> {
    let turn = Turn::quota(name, &launch.dir);
    let turn = run_turn(via, name, launch, turn, wait, crate::usage::unavailable)?;
    match turn.outcome() {
        Some(Ok(said)) => serde_json::from_str(said).map_err(|_| crate::usage::unavailable()),
        Some(Err(error)) => Err(error.clone()),
        None => Err(crate::usage::unavailable()),
    }
}

fn kind_of(update: &Value) -> Option<Kind> {
    Some(match update["kind"].as_str()? {
        "read" => Kind::Read,
        "edit" => Kind::Edit,
        "delete" => Kind::Delete,
        "move" => Kind::Move,
        "search" => Kind::Search,
        "execute" => Kind::Execute,
        "think" => Kind::Think,
        "fetch" => Kind::Fetch,
        _ => Kind::Other,
    })
}

fn target_of(update: &Value) -> Option<&str> {
    let input = &update["rawInput"];
    let asked = ["pattern", "query", "url", "path", "file_path"];
    update["locations"][0]["path"]
        .as_str()
        .or_else(|| asked.iter().find_map(|key| input[*key].as_str()))
}

fn ended(update: &Value) -> bool {
    matches!(update["status"].as_str(), Some("completed" | "failed"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cwd() -> std::path::PathBuf {
        std::path::PathBuf::from("/q7xk2mvp")
    }

    fn sent(turn: &mut Turn) -> Vec<Value> {
        turn.take_writes()
            .iter()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn reply(id: u64, result: Value) -> String {
        json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string()
    }

    fn update(update: Value) -> String {
        json!({"jsonrpc": "2.0", "method": "session/update",
               "params": {"sessionId": "h3nd8wzr", "update": update}})
        .to_string()
    }

    fn chunk(text: &str) -> String {
        update(
            json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}),
        )
    }

    fn options() -> Value {
        json!([
            {"id": "model", "name": "Model", "category": "model", "type": "select", "currentValue": "default",
             "options": [{"value": "default", "name": "Default"}, {"value": "y9fz3wqd", "name": "Y9fz"}]},
            {"id": "effort", "name": "Effort", "category": "thought_level", "type": "select", "currentValue": "default",
             "options": [{"value": "default", "name": "Default"}, {"value": "low", "name": "Low"}, {"value": "high", "name": "High"}]}
        ])
    }

    fn started(turn: &mut Turn) {
        let opening: Value = serde_json::from_str(&turn.opening()).unwrap();
        assert_eq!(opening["method"], "initialize");
        assert_eq!(opening["params"]["protocolVersion"], 1);
        assert_eq!(
            opening["params"]["clientCapabilities"],
            json!({
                "fs": {"readTextFile": false, "writeTextFile": false},
                "terminal": false,
                "session": {"configOptions": {"boolean": {}}},
                "_meta": {"parameterizedModelPicker": true}
            })
        );
        assert!(turn.line(&reply(
            0,
            json!({"protocolVersion": 1, "agentCapabilities": {}})
        )));
        let new = sent(turn);
        assert_eq!(new[0]["method"], "session/new");
        assert_eq!(new[0]["id"], 1);
        assert_eq!(
            new[0]["params"],
            json!({"cwd": "/q7xk2mvp", "mcpServers": []})
        );
        turn.line(&reply(
            1,
            json!({"sessionId": "h3nd8wzr", "configOptions": options()}),
        ));
    }

    #[test]
    fn an_agent_that_takes_images_gets_the_attached_ones_as_they_are() {
        let dir = tempfile::tempdir().unwrap();
        let bytes = b"\x89PNG\r\n\x1a\nq7xk2mvp".to_vec();
        let hash = malakt_core::attachment::hash_of(&bytes);
        let path = dir.path().join(&hash[..16]).join("y9fz3wqd.png");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &bytes).unwrap();
        let text = format!(
            "- 「y9fz3wqd.png」（image/png、16 B）: 画像として添付しています。パス: {}",
            path.display()
        );
        let prompted = |takes: bool| {
            let mut turn = Turn::reply("k3vn8rtc", &cwd(), text.clone(), "", None, Vec::new());
            turn.opening();
            let can = json!({"promptCapabilities": {"image": takes}});
            turn.line(&reply(
                0,
                json!({"protocolVersion": 1, "agentCapabilities": can}),
            ));
            sent(&mut turn);
            turn.line(&reply(1, json!({"sessionId": "h3nd8wzr"})));
            sent(&mut turn).remove(0)["params"]["prompt"].clone()
        };
        let with = prompted(true);
        assert_eq!(with[0]["text"], text.as_str());
        assert_eq!(
            with[1],
            json!({"type": "image", "mimeType": "image/png", "data": crate::files::base64(&bytes)})
        );
        let without = prompted(false);
        assert_eq!(without.as_array().unwrap().len(), 1);
        assert_eq!(
            without[0]["text"],
            crate::files::without_sent_images(&text).as_str()
        );
    }

    #[test]
    fn an_image_of_the_results_goes_back_with_the_first_call_that_waited() {
        use std::io::BufRead;
        let dir = tempfile::tempdir().unwrap();
        let bytes = b"\x89PNG\r\n\x1a\nq7xk2mvp".to_vec();
        let hash = malakt_core::attachment::hash_of(&bytes);
        let path = dir.path().join(&hash[..16]).join("y9fz3wqd.png");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &bytes).unwrap();
        let results = format!(
            "- 「y9fz3wqd.png」（image/png、16 B）: 画像として添付しています。パス: {}",
            path.display()
        );
        let mut turn = prompted();
        turn.sees_images = true;
        let (first, first_heard) = crate::acp_tools::tests::dialed("view_image");
        let (second, second_heard) = crate::acp_tools::tests::dialed("list_tasks");
        turn.cut = [first, second]
            .map(|call| Arc::new(Mutex::new(Some(call))))
            .into();
        turn.again(&results);
        let content = |mut heard: std::io::BufReader<std::net::TcpStream>| {
            let mut line = String::new();
            heard.read_line(&mut line).unwrap();
            serde_json::from_str::<Value>(&line).unwrap()["result"]["content"].clone()
        };
        let image =
            json!({"type": "image", "mimeType": "image/png", "data": crate::files::base64(&bytes)});
        assert_eq!(
            content(first_heard),
            json!([{"type": "text", "text": results}, image])
        );
        assert_eq!(
            content(second_heard),
            json!([{"type": "text", "text": RESULT_WITH_THE_FIRST}])
        );
    }

    fn refused_command() -> Snag<'static> {
        Snag::NotAllowed {
            what: say!("コマンドの実行"; "refused"),
            operation: "q7xk2mvp",
        }
    }

    #[test]
    fn a_failed_prompt_names_why_the_reply_did_not_come() {
        for (error, snag) in [
            (
                json!({"code": -32603, "data": {"errorName": "provider.go-limit"}}),
                Snag::GoLimit,
            ),
            (json!({"code": -32003}), Snag::Quota),
            (
                json!({"code": -32603, "data": {"errorName": "empty-response"}}),
                Snag::EmptyReply,
            ),
            (
                json!({"code": -32603, "data": {"errorName": "APIError"}}),
                Snag::Unanswered(Some("APIError")),
            ),
            (
                json!({"code": -32603, "data": {"errorName": "provider.invalid-request", "status": 400}}),
                Snag::Invalid("400"),
            ),
        ] {
            let mut turn = Turn::reply("k3vn8rtc", &cwd(), "q7xk2mvp".into(), "", None, Vec::new());
            started(&mut turn);
            turn.line(&json!({"jsonrpc": "2.0", "id": 2, "error": error}).to_string());
            let failed = turn.outcome().unwrap().clone().unwrap_err();
            assert!(snag.shows("k3vn8rtc", &failed), "{failed}");
        }
    }

    #[test]
    fn a_retry_is_shown_until_text_arrives_and_explains_giving_up() {
        let mut turn = Turn::reply("k3vn8rtc", &cwd(), "q7xk2mvp".into(), "", None, Vec::new());
        started(&mut turn);
        let retry = json!({
            "sessionUpdate": "session_info_update",
            "_meta": {"opencode/retry": {"error": {"type": "provider.rate-limit"}}}
        });
        turn.line(&update(retry.clone()));
        turn.line(&update(
            json!({"sessionUpdate": "session_info_update", "_meta": {"opencode/retry": null}}),
        ));
        let limited = Some(crate::acp_trouble::retrying("provider.rate-limit"));
        assert_eq!(turn.doing(), limited);
        turn.line(&chunk("h3nd8wzr"));
        assert_ne!(turn.doing(), limited);
        let mut silent = Turn::reply("k3vn8rtc", &cwd(), "q7xk2mvp".into(), "", None, Vec::new());
        started(&mut silent);
        silent.line(&update(retry));
        silent.give_up();
        let failed = silent.outcome().unwrap().clone().unwrap_err();
        assert!(Snag::RateLimit.shows("k3vn8rtc", &failed), "{failed}");
    }

    #[test]
    fn a_reply_sets_the_model_and_effort_then_reads_the_streamed_text() {
        let mut turn = Turn::reply(
            "k3vn8rtc",
            &cwd(),
            "吾輩は猫である".into(),
            "y9fz3wqd",
            Some("high"),
            Vec::new(),
        );
        started(&mut turn);
        let set = sent(&mut turn);
        assert_eq!(set[0]["method"], "session/set_config_option");
        assert_eq!(
            set[0]["params"],
            json!({"sessionId": "h3nd8wzr", "configId": "model", "value": "y9fz3wqd"})
        );
        turn.line(&reply(2, json!({"configOptions": options()})));
        let set = sent(&mut turn);
        assert_eq!(set[0]["params"]["configId"], "effort");
        assert_eq!(set[0]["params"]["value"], "high");
        turn.line(&reply(3, json!({"configOptions": options()})));
        let prompt = sent(&mut turn);
        assert_eq!(prompt[0]["method"], "session/prompt");
        assert_eq!(
            prompt[0]["params"]["prompt"],
            json!([{"type": "text", "text": "吾輩は猫である"}])
        );
        assert!(!turn.line(&update(
            json!({"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": "どこで生れたか"}})
        )));
        assert!(!turn.line(&chunk("名前は")));
        assert!(!turn.line(&chunk(
            "まだ無い。\n```malakt-tool\n{\"name\": \"list_tasks\"}"
        )));
        assert_eq!(turn.shown(), "名前はまだ無い。");
        assert!(!turn.done());
        turn.line(&chunk("\n```"));
        turn.line(&reply(4, json!({"stopReason": "end_turn"})));
        assert!(turn.done());
        let text = turn.outcome().unwrap().clone().unwrap();
        let parsed =
            crate::wire::parse(crate::wire::Wire::Cursor, &json!({"result": text})).unwrap();
        assert_eq!(parsed.text, "名前はまだ無い。");
        assert_eq!(parsed.calls[0].name, "list_tasks");
    }

    fn opened(mut turn: Turn, capabilities: Value) -> Value {
        turn.line(&reply(
            0,
            json!({
                "protocolVersion": 1,
                "agentInfo": {"name": "Antigravity ACP Server"},
                "agentCapabilities": capabilities
            }),
        ));
        let new = sent(&mut turn);
        assert_eq!(new[0]["method"], "session/new");
        new[0]["params"].clone()
    }

    #[test]
    fn a_follow_up_is_asked_in_the_same_session_and_read_from_the_start() {
        let mut turn = Turn::reply("k3vn8rtc", &cwd(), "吾輩は".into(), "", None, Vec::new());
        started(&mut turn);
        assert_eq!(sent(&mut turn)[0]["method"], "session/prompt");
        turn.line(&chunk("名前は"));
        turn.line(&reply(2, json!({"stopReason": "end_turn"})));
        assert_eq!(turn.outcome(), Some(&Ok("名前は".to_owned())));
        turn.again("まだ無い");
        let asked = sent(&mut turn);
        assert_eq!(asked[0]["method"], "session/prompt");
        assert_eq!(asked[0]["id"], 3);
        assert_eq!(asked[0]["params"]["sessionId"], "h3nd8wzr");
        assert_eq!(
            asked[0]["params"]["prompt"],
            json!([{"type": "text", "text": "まだ無い"}])
        );
        assert!(!turn.done());
        assert_eq!(turn.shown(), "");
        turn.line(&chunk("書生"));
        turn.line(&reply(3, json!({"stopReason": "end_turn"})));
        assert_eq!(turn.outcome(), Some(&Ok("書生".to_owned())));
    }

    #[test]
    fn replies_and_model_lists_leave_no_history_where_the_agent_offers_that() {
        let offered = json!({"sessionCapabilities": {"_meta": {"ephemeral": {}}}});
        let turns = || {
            [
                Turn::reply(
                    "k3vn8rtc",
                    &cwd(),
                    "吾輩は猫である".into(),
                    "",
                    None,
                    Vec::new(),
                ),
                Turn::models("k3vn8rtc", &cwd(), ""),
            ]
        };
        for turn in turns() {
            let params = opened(turn, offered.clone());
            assert_eq!(params["_meta"], json!({"codex": {"ephemeral": true}}));
        }
        for turn in turns() {
            let params = opened(turn, json!({"sessionCapabilities": {}}));
            assert_eq!(params, json!({"cwd": "/q7xk2mvp", "mcpServers": []}));
        }
    }

    #[test]
    fn a_session_without_history_keeps_the_system_prompt() {
        let prompt = "## ユーザー\n吾輩は猫である\n\n".repeat(8_000);
        let turn = Turn::reply("k3vn8rtc", &cwd(), prompt, "", None, Vec::new());
        let params = opened(
            turn,
            json!({
                "_meta": {"antigravity": {"systemPrompt": {"append": true}}},
                "sessionCapabilities": {"_meta": {"ephemeral": {}}}
            }),
        );
        assert_eq!(params["_meta"]["codex"]["ephemeral"], true);
        assert!(params["_meta"]["antigravity"]["systemPrompt"]["append"].is_string());
    }

    #[test]
    fn a_claude_session_keeps_the_tools_the_agent_brings() {
        let mut turn = Turn::reply("k3vn8rtc", &cwd(), "q7xk2mvp".into(), "", None, Vec::new());
        turn.line(&reply(
            0,
            json!({
                "protocolVersion": 1,
                "agentInfo": {"name": "@agentclientprotocol/claude-agent-acp"}
            }),
        ));
        let opened = &sent(&mut turn)[0];
        assert_eq!(opened["method"], "session/new");
        assert!(opened["params"]["_meta"].is_null());
    }

    #[test]
    fn an_antigravity_session_close_to_its_limit_is_filled() {
        let mut turn = Turn::reply("k3vn8rtc", &cwd(), "q7xk2mvp".into(), "", None, Vec::new());
        for (used, filled) in [(160_000, false), (160_001, true)] {
            turn.line(&update(
                json!({"sessionUpdate": "usage_update", "used": used, "size": 1_048_576}),
            ));
            assert_eq!(turn.filled("agy acp"), filled);
            assert!(!turn.filled("y9fz3wqd --acp"));
        }
    }

    #[test]
    fn antigravity_starts_with_only_the_tools_that_look_things_up() {
        let dir = tempfile::tempdir().unwrap();
        let here = Shell::Unix {
            program: "bash".into(),
        };
        let launch = launch("k3vn8rtc", "agy acp", dir.path(), &here).unwrap();
        assert!(launch.spec.display.contains("--agent malakt-mahoz"));
        let agent = dir.path().join(".agents/agents/malakt-mahoz/agent.md");
        assert_eq!(std::fs::read_to_string(agent).unwrap(), AGY_AGENT_FILE);
        let own = "agy acp --agent q7xk2mvp";
        assert_eq!(lighter(own, dir.path()).unwrap(), own);
    }

    #[test]
    fn a_long_conversation_opens_an_antigravity_session_with_its_older_part() {
        let latest = "## ユーザー\n名前はまだ無い。\n\n## アシスタント\n";
        let older = format!("## ユーザー\n{}\n\n", "吾輩は".repeat(5_000)).repeat(8);
        let prompt = format!("k3vn8rtc\n{older}{latest}");
        let mut turn = Turn::reply("k3vn8rtc", &cwd(), prompt, "", None, Vec::new());
        turn.line(&reply(
            0,
            json!({
                "protocolVersion": 1,
                "agentInfo": {"name": "Antigravity ACP Server", "version": "1.6.4"},
                "agentCapabilities": {"_meta": {"antigravity": {"systemPrompt": {"append": true}}}}
            }),
        ));
        let new = sent(&mut turn);
        let system = &new[0]["params"]["_meta"]["antigravity"]["systemPrompt"]["append"];
        assert!(system.as_str().unwrap().starts_with("k3vn8rtc\n"));
        turn.line(&reply(1, json!({"sessionId": "h3nd8wzr"})));
        let told = sent(&mut turn)[0]["params"]["prompt"][0]["text"].clone();
        assert!(told.as_str().unwrap().ends_with(latest));
    }

    #[test]
    fn antigravity_reads_less_at_once_than_its_models_can() {
        for command in [
            "agy acp",
            "/q7xk2mvp/agy acp",
            "'C:\\q7xk2mvp\\agy.exe' acp",
        ] {
            assert_eq!(window(command), Some(200_000), "{command}");
        }
        assert_eq!(window("npx -y k3vn8rtc"), None);
    }

    #[test]
    fn the_current_model_and_no_effort_go_straight_to_the_prompt() {
        let mut turn = Turn::reply(
            "k3vn8rtc",
            &cwd(),
            "吾輩は".into(),
            "default",
            None,
            Vec::new(),
        );
        started(&mut turn);
        assert_eq!(sent(&mut turn)[0]["method"], "session/prompt");
        let mut plain = Turn::reply(
            "k3vn8rtc",
            &cwd(),
            "吾輩は".into(),
            "",
            Some("max"),
            Vec::new(),
        );
        started(&mut plain);
        assert_eq!(sent(&mut plain)[0]["method"], "session/prompt");
    }

    fn failed(id: u64, code: i64, message: &str) -> String {
        json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}).to_string()
    }

    type Found = (String, bool, Vec<String>, Option<Vec<String>>);

    fn found(turn: &Turn) -> Vec<Found> {
        turn.listed()
            .iter()
            .map(|m| {
                let agent = m.agent.clone().unwrap();
                let ids = agent
                    .settings
                    .map(|all| all.into_iter().map(|s| s.id).collect());
                (m.id.clone(), agent.current, m.efforts.clone(), ids)
            })
            .collect()
    }

    fn fast_only_options() -> Value {
        json!([
            {"id": "model", "name": "Model", "category": "model", "type": "select", "currentValue": "y9fz3wqd",
             "options": [{"value": "default", "name": "Default"}, {"value": "y9fz3wqd", "name": "Y9fz"}]},
            {"id": "effort", "name": "Effort", "category": "thought_level", "type": "select", "currentValue": "minimal",
             "options": [{"value": "minimal", "name": "Minimal"}, {"value": "ultra", "name": "Ultra"}]},
            {"id": "fast", "name": "Fast mode", "category": "speed", "type": "boolean", "currentValue": false},
            {"id": "z4ty6bqs", "name": "Z4ty", "category": "model_config", "type": "select", "currentValue": "off",
             "options": [{"value": "off", "name": "Off"}, {"value": "on", "name": "On"}]}
        ])
    }

    #[test]
    fn models_are_listed_with_the_settings_of_the_current_one() {
        let mut turn = Turn::models("k3vn8rtc", &cwd(), "");
        started(&mut turn);
        assert!(turn.done());
        assert!(sent(&mut turn).is_empty());
        assert_eq!(
            found(&turn),
            [
                (
                    "default".into(),
                    true,
                    vec!["low".into(), "high".into()],
                    Some(Vec::new())
                ),
                ("y9fz3wqd".into(), false, Vec::new(), None),
            ]
        );
        assert_eq!(turn.listed()[1].name.as_deref(), Some("Y9fz"));
    }

    #[test]
    fn the_chosen_model_is_set_to_read_its_own_settings() {
        let mut turn = Turn::models("k3vn8rtc", &cwd(), "y9fz3wqd");
        started(&mut turn);
        assert!(!turn.done());
        assert_eq!(
            sent(&mut turn)[0]["params"],
            json!({"sessionId": "h3nd8wzr", "configId": "model", "value": "y9fz3wqd"})
        );
        turn.line(&reply(2, json!({"configOptions": fast_only_options()})));
        assert!(turn.done());
        let ids = Some(vec!["fast".to_owned(), "z4ty6bqs".to_owned()]);
        assert_eq!(
            found(&turn),
            [
                ("default".into(), true, Vec::new(), None),
                (
                    "y9fz3wqd".into(),
                    false,
                    vec!["minimal".into(), "ultra".into()],
                    ids.clone()
                ),
            ]
        );

        let mut again = Turn::models("k3vn8rtc", &cwd(), "");
        started(&mut again);
        let both = with_known_settings(again.listed().to_vec(), turn.listed());
        assert_eq!(both[0].efforts, ["low", "high"]);
        assert_eq!(both[1].efforts, ["minimal", "ultra"]);
        assert_eq!(
            both[1].agent.as_ref().unwrap().settings,
            turn.listed()[1].agent.as_ref().unwrap().settings
        );
    }

    #[test]
    fn a_new_version_of_the_agent_forgets_the_settings_of_the_old_one() {
        let listed = |version: &str| {
            let mut turn = Turn::models("k3vn8rtc", &cwd(), "");
            turn.line(&reply(
                0,
                json!({"protocolVersion": 1, "agentInfo": {"name": "q7xk2mvp", "version": version}}),
            ));
            turn.line(&reply(
                1,
                json!({"sessionId": "h3nd8wzr", "configOptions": options()}),
            ));
            turn.listed().to_vec()
        };
        let mut known = listed("0.1.0");
        known[1].efforts = vec!["ultra".into()];
        known[1].agent.as_mut().unwrap().settings = Some(Vec::new());
        let same = with_known_settings(listed("0.1.0"), &known);
        assert_eq!(same[1], known[1]);
        let newer = with_known_settings(listed("0.2.0"), &known);
        let agent = newer[1].agent.as_ref().unwrap();
        assert_eq!(agent.version.as_deref(), Some("0.2.0"));
        assert_eq!(agent.settings, None);
        assert!(newer[1].efforts.is_empty());
        assert_eq!(newer[0].efforts, ["low", "high"]);
    }

    #[test]
    fn a_reply_sets_each_chosen_setting_the_model_offers() {
        let mut turn = Turn::reply(
            "k3vn8rtc",
            &cwd(),
            "吾輩は".into(),
            "y9fz3wqd",
            Some("ultra"),
            vec![
                ("fast".into(), "true".into()),
                ("q7xk2mvp".into(), "on".into()),
                ("z4ty6bqs".into(), "on".into()),
            ],
        );
        started(&mut turn);
        let mut set = Vec::new();
        for id in 2..6 {
            let next = sent(&mut turn).remove(0);
            assert_eq!(next["method"], "session/set_config_option");
            set.push(next["params"].clone());
            turn.line(&reply(id, json!({"configOptions": fast_only_options()})));
        }
        assert_eq!(
            set,
            [
                json!({"sessionId": "h3nd8wzr", "configId": "model", "value": "y9fz3wqd"}),
                json!({"sessionId": "h3nd8wzr", "configId": "effort", "value": "ultra"}),
                json!({"sessionId": "h3nd8wzr", "configId": "fast", "type": "boolean", "value": true}),
                json!({"sessionId": "h3nd8wzr", "configId": "z4ty6bqs", "value": "on"}),
            ]
        );
        assert_eq!(sent(&mut turn)[0]["method"], "session/prompt");
        assert_eq!(found(&turn)[1].2, ["minimal", "ultra"]);
    }

    #[test]
    fn the_quota_is_asked_in_a_new_session_without_a_prompt() {
        let asked = || {
            let mut turn = Turn::quota("k3vn8rtc", &cwd());
            turn.opening();
            turn.line(&reply(0, json!({"protocolVersion": 1})));
            assert_eq!(sent(&mut turn)[0]["method"], "session/new");
            turn.line(&reply(1, json!({"sessionId": "h3nd8wzr"})));
            let ask = sent(&mut turn);
            assert_eq!(ask.len(), 1);
            assert_eq!(ask[0]["method"], "quota/status");
            assert_eq!(ask[0]["params"], json!({}));
            turn
        };
        let mut turn = asked();
        turn.line(&reply(2, json!({"pools": []})));
        assert_eq!(turn.outcome(), Some(&Ok(json!({"pools": []}).to_string())));
        let mut older = asked();
        older.line(&failed(2, METHOD_NOT_FOUND, "Method not found"));
        assert!(matches!(older.outcome(), Some(Err(_))));
    }

    #[test]
    fn a_pushed_quota_is_kept_and_leaves_the_reply_alone() {
        let mut turn = Turn::reply("k3vn8rtc", &cwd(), "吾輩は".into(), "", None, Vec::new());
        started(&mut turn);
        sent(&mut turn);
        turn.line(
            &json!({"jsonrpc": "2.0", "method": "quota/status_update", "params": {"pools": []}})
                .to_string(),
        );
        assert!(sent(&mut turn).is_empty());
        assert!(turn.outcome().is_none());
        assert_eq!(turn.take_quota(), Some(json!({"pools": []})));
        assert_eq!(turn.take_quota(), None);
    }

    #[test]
    fn a_sign_in_done_in_the_cli_is_handed_over_before_the_session_opens() {
        for (initialized, method) in [
            (
                json!({"protocolVersion": 1, "_meta": {"defaultAuthMethodId": "q7xk2mvp"},
                       "authMethods": [{"id": "q7xk2mvp"}, {"id": "cached_token"}]}),
                "q7xk2mvp",
            ),
            (
                json!({"protocolVersion": 1, "authMethods": [{"id": "h3nd8wzr"}, {"id": "cursor_login"}]}),
                "cursor_login",
            ),
        ] {
            let mut turn = Turn::models("k3vn8rtc", &cwd(), "");
            turn.line(&reply(0, initialized));
            assert_eq!(sent(&mut turn)[0]["method"], "session/new");
            turn.line(&failed(1, AUTH_REQUIRED, "Authentication required"));
            let sign_in = sent(&mut turn);
            assert_eq!(sign_in[0]["method"], "authenticate");
            assert_eq!(sign_in[0]["params"], json!({"methodId": method}));
            turn.line(&reply(2, json!({})));
            assert_eq!(sent(&mut turn)[0]["method"], "session/new");
            turn.line(&reply(
                3,
                json!({"sessionId": "h3nd8wzr", "configOptions": options()}),
            ));
            assert_eq!(turn.outcome(), Some(&Ok(String::new())));
            assert_eq!(turn.listed().len(), 2);
        }
    }

    #[test]
    fn an_agent_without_a_finished_sign_in_is_told_to_sign_in() {
        let mut turn = Turn::models("k3vn8rtc", &cwd(), "");
        turn.line(&reply(
            0,
            json!({"protocolVersion": 1, "authMethods": [{"id": "q7xk2mvp"}]}),
        ));
        sent(&mut turn);
        turn.line(&failed(1, AUTH_REQUIRED, "Authentication required"));
        assert!(sent(&mut turn).is_empty());
        assert_eq!(
            turn.outcome(),
            Some(&Err(Snag::SignedOut.headline("k3vn8rtc")))
        );
    }

    #[test]
    fn the_older_model_list_is_read_and_set_with_set_model() {
        let mut turn = Turn::reply(
            "k3vn8rtc",
            &cwd(),
            "吾輩は".into(),
            "p2wd7ksn",
            None,
            Vec::new(),
        );
        turn.line(&reply(0, json!({"protocolVersion": 1})));
        sent(&mut turn);
        turn.line(&reply(1, json!({"sessionId": "h3nd8wzr", "models": {
            "currentModelId": "y9fz3wqd",
            "availableModels": [{"modelId": "y9fz3wqd", "name": "Y9fz"}, {"modelId": "p2wd7ksn", "name": "P2wd"}]
        }})));
        let set = sent(&mut turn);
        assert_eq!(set[0]["method"], "session/set_model");
        assert_eq!(
            set[0]["params"],
            json!({"sessionId": "h3nd8wzr", "modelId": "p2wd7ksn"})
        );
    }

    #[test]
    fn permissions_allow_looking_things_up_and_refuse_the_rest() {
        let mut turn = prompted();
        for (kind, picked) in [
            ("read", "a"),
            ("search", "a"),
            ("fetch", "a"),
            ("execute", "r"),
            ("edit", "r"),
            ("delete", "r"),
            ("other", "r"),
        ] {
            turn.line(&asks_to_use(7, kind));
            assert_eq!(
                sent(&mut turn)[0],
                json!({"jsonrpc": "2.0", "id": 7, "result": {"outcome": {"outcome": "selected", "optionId": picked}}}),
                "{kind}"
            );
        }
        turn.line(
            &json!({"jsonrpc": "2.0", "id": 9, "method": "fs/read_text_file", "params": {}})
                .to_string(),
        );
        let answers = sent(&mut turn);
        assert_eq!(answers[0]["id"], 9);
        assert_eq!(answers[0]["error"]["code"], METHOD_NOT_FOUND);
    }

    #[test]
    fn permissions_refuse_a_tool_of_that_name_when_the_app_tools_were_not_handed_over() {
        let mut turn = prompted();
        turn.line(&asks_to_use_titled(
            7,
            "other",
            "mcp__malakt_app__list_tasks",
        ));
        assert_eq!(sent(&mut turn)[0]["result"]["outcome"]["optionId"], "r");
    }

    fn asks_to_use_titled(id: u64, kind: &str, title: &str) -> String {
        let mut asked: Value = serde_json::from_str(&asks_to_use(id, kind)).unwrap();
        asked["params"]["toolCall"]["title"] = title.into();
        asked.to_string()
    }

    #[test]
    fn a_tool_the_agent_runs_itself_is_named_until_it_ends() {
        use crate::shell::Follow;
        let mut turn = prompted();
        turn.line(&update(
            json!({"sessionUpdate": "tool_call", "toolCallId": "q7xk2mvp",
            "kind": "read", "title": "h3nd8wzr"}),
        ));
        assert_eq!(turn.doing(), Some("ファイルを読み取り中"));
        turn.line(&update(
            json!({"sessionUpdate": "tool_call_update", "toolCallId": "q7xk2mvp",
            "locations": [{"path": "/q7xk2mvp/zr4n8wdc"}]}),
        ));
        assert_eq!(turn.doing(), Some("ファイルを読み取り中: zr4n8wdc"));
        turn.line(&update(
            json!({"sessionUpdate": "tool_call_update", "toolCallId": "q7xk2mvp",
            "status": "completed"}),
        ));
        assert_eq!(turn.doing(), Some("考え中"));
        turn.line(&chunk("吾輩は"));
        assert_eq!(turn.doing(), None);
    }

    #[test]
    fn a_search_the_agent_runs_itself_is_named_as_a_search() {
        use crate::shell::Follow;
        let mut turn = prompted();
        turn.line(&own_tool("search"));
        assert_eq!(turn.doing(), Some("検索中"));
    }

    fn prompted() -> Turn {
        let mut turn = Turn::reply("k3vn8rtc", &cwd(), "吾輩は".into(), "", None, Vec::new());
        started(&mut turn);
        sent(&mut turn);
        turn
    }

    #[test]
    fn an_answer_without_an_end_becomes_the_reply() {
        let mut turn = prompted();
        assert_eq!(turn.patience(), Some(SILENT_PATIENCE));
        turn.line(&update(
            json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "名前はまだ無い"}}),
        ));
        assert_eq!(turn.patience(), Some(ANSWERED_PATIENCE));
        turn.give_up();
        assert!(turn.gave_up() && turn.done());
        assert_eq!(
            turn.outcome(),
            Some(&Ok(
                "名前はまだ無い\n\n（k3vn8rtc から終わりの知らせが届かないため、ここまでを返事にします）"
                    .to_owned()
            ))
        );
        assert_eq!(turn.patience(), None);
    }

    #[test]
    fn a_silent_agent_is_reported_after_a_longer_wait() {
        let mut turn = prompted();
        turn.give_up();
        assert_eq!(
            turn.outcome(),
            Some(&Err(Snag::Silent.headline("k3vn8rtc")))
        );
    }

    #[test]
    fn a_running_tool_and_thinking_are_waited_for_without_a_limit() {
        let mut turn = prompted();
        let answer = update(
            json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "名前は"}}),
        );
        turn.line(&answer);
        turn.line(&own_tool("execute"));
        assert_eq!(turn.patience(), None);
        turn.line(&answer);
        assert_eq!(turn.patience(), None);
        turn.line(&update(
            json!({"sessionUpdate": "tool_call_update", "toolCallId": "q7xk2mvp", "status": "completed"}),
        ));
        assert_eq!(turn.patience(), Some(SILENT_PATIENCE));
        turn.line(&update(json!({"sessionUpdate": "agent_thought_chunk"})));
        assert_eq!(turn.patience(), None);
        turn.line(&answer);
        assert_eq!(turn.patience(), Some(ANSWERED_PATIENCE));
    }

    #[test]
    fn the_sign_in_is_opened_with_the_program_that_is_installed() {
        let cursor = |have: &'static str| sign_in_command("cursor-agent acp", &move |p| p == have);
        assert_eq!(cursor("cursor-agent"), "cursor-agent login");
        assert_eq!(cursor("agent-host"), "agent-host login");
        let grok = |have: &'static str| {
            sign_in_command("npx -y @xai-official/grok@latest agent stdio", &move |p| {
                p == have
            })
        };
        assert_eq!(grok("agent-host"), "npx -y @xai-official/grok@latest login");
        assert_eq!(cursor("k3vn8rtc"), "agent-host login");
        assert_eq!(grok("npx"), "npx -y @xai-official/grok@latest login");
        let claude = "npx -y @agentclientprotocol/claude-agent-acp";
        assert_eq!(sign_in_command(claude, &|_| true), "claude auth login");
    }

    #[test]
    fn a_sign_in_in_wsl_looks_for_the_program_inside_the_distribution() {
        let wsl = Shell::Wsl {
            distro: "q7xk2mvp".into(),
        };
        assert_eq!(
            sign_in_line("npx -y @agentclientprotocol/claude-agent-acp", &wsl),
            "sh -c 'if command -v claude >/dev/null 2>&1; then claude auth login; else npx -y @anthropic-ai/claude-code auth login; fi'"
        );
    }

    #[test]
    fn the_shell_of_a_refused_sign_in_belongs_to_its_conversation() {
        let wsl = |distro: &str| Shell::Wsl {
            distro: distro.into(),
        };
        signed_out_in("q7xk2mvp", "h3nd8wzr", &wsl("x4nf8kwq"));
        signed_out_in("q7xk2mvp", "y9fz3wqd", &wsl("m2kd7pqa"));
        assert_eq!(sign_in_shell("q7xk2mvp", "h3nd8wzr"), Some(wsl("x4nf8kwq")));
        assert_eq!(sign_in_shell("q7xk2mvp", "y9fz3wqd"), Some(wsl("m2kd7pqa")));
        assert_eq!(sign_in_shell("q7xk2mvp", "b8rt4nwc"), None);
    }

    fn own_tool(kind: &str) -> String {
        update(
            json!({"sessionUpdate": "tool_call", "toolCallId": "q7xk2mvp", "title": "h3nd8wzr", "kind": kind}),
        )
    }

    fn asks_to_use(id: u64, kind: &str) -> String {
        json!({"jsonrpc": "2.0", "id": id, "method": "session/request_permission", "params": {
            "sessionId": "h3nd8wzr", "toolCall": {"toolCallId": "q7xk2mvp", "kind": kind},
            "options": [{"optionId": "a", "name": "Allow", "kind": "allow_once"},
                        {"optionId": "r", "name": "Reject", "kind": "reject_once"}]}})
        .to_string()
    }

    #[test]
    fn text_before_the_agents_own_tool_stays_with_the_answer() {
        let mut turn = prompted();
        turn.line(&chunk("名前はまだ無い。"));
        turn.line(&own_tool("search"));
        assert_eq!(turn.shown(), "名前はまだ無い。");
        turn.line(&chunk("吾輩は猫である。"));
        let whole = "名前はまだ無い。\n\n吾輩は猫である。";
        assert_eq!(turn.shown(), whole);
        turn.line(&reply(2, json!({"stopReason": "end_turn"})));
        assert_eq!(turn.outcome(), Some(&Ok(whole.to_owned())));
    }

    #[test]
    fn no_empty_code_block_is_shown_however_the_text_is_split() {
        let call = "```malakt-tool\n{\"name\": \"list_tasks\"}\n```";
        for (text, shown) in [
            (call.to_owned(), ""),
            (format!("```\n{call}\n```"), ""),
            (format!("名前は\n{call}\n```\n```"), "名前は"),
            (
                "```sh\nls\n```\n名前は".to_owned(),
                "```sh\nls\n```\n名前は",
            ),
        ] {
            let mut turn = prompted();
            let mut told = String::new();
            for letter in text.chars() {
                turn.line(&chunk(&letter.to_string()));
                let now = turn.shown();
                assert!(now.starts_with(&told), "{told:?} {now:?}");
                assert_eq!(crate::fence::without_empty(now), now);
                told = now.to_owned();
            }
            assert_eq!(told, shown);
        }
    }

    #[test]
    fn a_code_block_is_shown_while_it_is_written() {
        let mut turn = prompted();
        turn.line(&chunk("```sh\n"));
        assert_eq!(turn.shown(), "");
        turn.line(&chunk("ls"));
        assert_eq!(turn.shown(), "```sh\nls");
    }

    #[test]
    fn a_fence_left_open_before_the_agents_own_tool_does_not_hold_the_next_text() {
        let mut turn = prompted();
        turn.line(&chunk("```\n"));
        turn.line(&own_tool("search"));
        assert_eq!(turn.shown(), "");
        turn.line(&chunk("名前は"));
        assert_eq!(turn.shown(), "名前は");
        turn.line(&reply(2, json!({"stopReason": "end_turn"})));
        assert_eq!(turn.outcome(), Some(&Ok("名前は".to_owned())));
    }

    #[test]
    fn a_json_answer_after_the_agents_own_tool_is_returned_alone() {
        let mut turn = prompted();
        turn.line(&chunk("名前はまだ無い。"));
        turn.line(&own_tool("fetch"));
        turn.line(&chunk("{\"tool\":\"list_tasks\"}"));
        assert_eq!(turn.shown(), "名前はまだ無い。");
        turn.line(&reply(2, json!({"stopReason": "end_turn"})));
        let answer = "{\"tool\":\"list_tasks\"}".to_owned();
        assert_eq!(turn.outcome(), Some(&Ok(answer)));
    }

    fn asks_to_run(command: &str) -> String {
        asks_to_use_titled(7, "execute", command)
    }

    fn asked_to_go_on(turn: &mut Turn, id: u64) -> String {
        turn.line(&reply(id, json!({"stopReason": "cancelled"})));
        let next = sent(turn);
        assert_eq!(next[0]["method"], "session/prompt");
        assert_eq!(next[0]["params"]["sessionId"], "h3nd8wzr");
        next[0]["params"]["prompt"][0]["text"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    #[test]
    fn a_turn_cancelled_by_a_refused_tool_goes_on_with_the_app_tools() {
        let mut turn = prompted();
        turn.offered = vec!["run_shell".to_owned(), "read_browser".to_owned()];
        turn.line(&chunk("名前は"));
        turn.line(&asks_to_run("`q7xk2mvp\n  h3nd8wzr`"));
        sent(&mut turn);
        assert_eq!(
            asked_to_go_on(&mut turn, 2),
            format!(
                "{REFUSED_HEAD}\n- コマンドの実行 `q7xk2mvp h3nd8wzr`\n{NOT_AGAIN}{BY_BLOCK}{BY_SHELL}{BY_BROWSER}{FINISH_IT}"
            )
        );
        turn.line(&chunk("まだ無い。"));
        turn.line(&reply(3, json!({"stopReason": "end_turn"})));
        assert_eq!(turn.outcome(), Some(&Ok("名前は\n\nまだ無い。".to_owned())));
    }

    #[test]
    fn a_turn_goes_on_while_each_cancel_refuses_something_new() {
        let mut turn = prompted();
        for (id, command) in [
            (2, "q7xk2mvp"),
            (3, "h3nd8wzr"),
            (4, "p2wd7ksn"),
            (5, "zr4n8wdc"),
        ] {
            turn.line(&asks_to_run(command));
            sent(&mut turn);
            assert!(asked_to_go_on(&mut turn, id).contains(command));
        }
        assert!(!turn.done());
    }

    #[test]
    fn a_turn_refused_the_same_thing_over_and_over_ends_with_what_it_tried() {
        let mut turn = prompted();
        turn.line(&chunk("名前は"));
        for id in [2, 3] {
            turn.line(&asks_to_run("q7xk2mvp"));
            sent(&mut turn);
            asked_to_go_on(&mut turn, id);
        }
        turn.line(&asks_to_run("q7xk2mvp"));
        turn.line(&reply(4, json!({"stopReason": "cancelled"})));
        assert_eq!(turn.shown(), "名前は");
        assert_eq!(
            turn.outcome(),
            Some(&Err(refused_command().headline("k3vn8rtc")))
        );
    }

    #[test]
    fn a_turn_that_stops_after_a_refusal_keeps_saying_what_was_refused() {
        let mut turn = prompted();
        turn.line(&asks_to_run("q7xk2mvp"));
        sent(&mut turn);
        asked_to_go_on(&mut turn, 2);
        assert_eq!(asked_to_go_on(&mut turn, 3), GO_ON);
        turn.line(&reply(4, json!({"stopReason": "cancelled"})));
        assert_eq!(
            turn.outcome(),
            Some(&Err(refused_command().headline("k3vn8rtc")))
        );
    }

    #[test]
    fn a_turn_cancelled_again_without_a_refusal_ends() {
        let mut turn = prompted();
        turn.line(&chunk("名前は"));
        assert_eq!(asked_to_go_on(&mut turn, 2), GO_ON);
        turn.line(&reply(3, json!({"stopReason": "cancelled"})));
        assert_eq!(
            turn.outcome(),
            Some(&Err(Snag::NoReason.headline("k3vn8rtc")))
        );
    }

    #[test]
    fn a_long_operation_is_cut_in_the_reason() {
        let fits = "a".repeat(OPERATION_SHOWN);
        assert_eq!(shortened(&fits), fits);
        assert_eq!(shortened(&format!("{fits}b")), format!("{fits}…"));
    }

    #[test]
    fn a_turn_over_its_limit_keeps_the_answer_or_tells_the_reason() {
        let mut turn = prompted();
        turn.line(&chunk("名前は"));
        turn.line(&reply(2, json!({"stopReason": "max_tokens"})));
        assert_eq!(turn.outcome(), Some(&Ok("名前は".to_owned())));
        let mut empty = prompted();
        empty.line(&reply(2, json!({"stopReason": "max_turn_requests"})));
        assert_eq!(
            empty.outcome(),
            Some(&Err(Snag::OutputLimit.headline("k3vn8rtc")))
        );
    }

    #[test]
    fn failures_are_told_in_japanese() {
        let mut auth = Turn::reply("k3vn8rtc", &cwd(), "吾輩は".into(), "", None, Vec::new());
        started(&mut auth);
        sent(&mut auth);
        auth.line(&json!({"jsonrpc": "2.0", "id": 2, "error": {"code": -32000, "message": "Authentication required"}}).to_string());
        assert_eq!(
            auth.outcome(),
            Some(&Err(Snag::SignedOut.headline("k3vn8rtc")))
        );

        let mut missing = Turn::reply(
            "k3vn8rtc",
            &cwd(),
            "吾輩は".into(),
            "p2wd7ksn",
            None,
            Vec::new(),
        );
        started(&mut missing);
        let failed = missing.outcome().unwrap().as_ref().unwrap_err();
        assert!(
            Snag::NoSuchModel("p2wd7ksn").shows("k3vn8rtc", failed),
            "{failed}"
        );

        let mut old = Turn::reply("k3vn8rtc", &cwd(), "吾輩は".into(), "", None, Vec::new());
        old.line(&reply(0, json!({"protocolVersion": 2})));
        assert_eq!(
            old.outcome(),
            Some(&Err(Snag::Version("2").headline("k3vn8rtc")))
        );

        let mut refused = Turn::reply("k3vn8rtc", &cwd(), "吾輩は".into(), "", None, Vec::new());
        started(&mut refused);
        refused.line(&reply(2, json!({"stopReason": "refusal"})));
        assert_eq!(
            refused.outcome(),
            Some(&Err(Snag::Declined.headline("k3vn8rtc")))
        );
    }

    #[test]
    fn commands_split_on_spaces_outside_quotes() {
        assert_eq!(
            command_words(r#"  npx -y "q7xk 2mvp" 'C:\h3nd 8wzr\a.cmd' acp "#),
            ["npx", "-y", "q7xk 2mvp", r"C:\h3nd 8wzr\a.cmd", "acp"]
        );
        assert_eq!(command_words(r#"a "" b"#), ["a", "", "b"]);
        let here = Shell::Unix {
            program: "bash".into(),
        };
        let launch = launch("k3vn8rtc", "y9fz3wqd --acp", &cwd(), &here).unwrap();
        assert_eq!(
            (launch.spec.program.as_str(), launch.spec.args.clone()),
            ("y9fz3wqd", vec!["--acp".to_owned()])
        );
        assert!(launch.spec.keep_stdin);
        assert_eq!(launch.spec.cwd, Some(cwd()));
        assert_eq!(launch.dir, cwd());
        assert!(super::launch("k3vn8rtc", "  ", &cwd(), &here).is_err());
    }

    #[test]
    fn opencode_outside_auto_run_loses_its_own_commands_and_file_writes() {
        let here = Shell::Unix {
            program: "sh".into(),
        };
        let mut spec = agent_spec("opencode acp", &here, |_| false);
        hold_to_the_app(&mut spec);
        let config: Value = serde_json::from_str(&spec.env[0].1).unwrap();
        for rules in [
            &config["permission"],
            &config["agent"]["build"]["permission"],
            &config["agent"]["general"]["permission"],
        ] {
            assert_eq!(rules["bash"], "deny");
            assert_eq!(rules["edit"], "deny");
        }
        assert_eq!(config["agent"]["title"]["disable"], true);
        assert_eq!(config["permission"]["execute"], "deny");
        let mut other = agent_spec("qwen --acp", &here, |_| false);
        hold_to_the_app(&mut other);
        assert!(other.env.is_empty());
    }

    #[test]
    fn opencode_starts_without_the_title_request_that_resends_the_whole_message() {
        let here = Shell::Unix {
            program: "sh".into(),
        };
        let env = agent_spec("opencode acp", &here, |_| false).env;
        assert_eq!(env.len(), 1);
        assert_eq!(env[0].0, "OPENCODE_CONFIG_CONTENT");
        let config: Value = serde_json::from_str(&env[0].1).unwrap();
        assert_eq!(config["agent"]["title"]["disable"], true);
        assert_eq!(config["permission"]["execute"], "deny");
        assert!(config["permission"].get("bash").is_none());
        assert!(agent_spec("qwen --acp", &here, |_| false).env.is_empty());
    }

    #[test]
    fn grok_build_and_cursor_start_without_editor_skills_and_mcp_lists_and_keep_the_rules() {
        let here = Shell::Unix {
            program: "sh".into(),
        };
        let off: Vec<(String, String)> = [
            "GROK_CURSOR_SKILLS_ENABLED",
            "GROK_CURSOR_MCPS_ENABLED",
            "GROK_CLAUDE_SKILLS_ENABLED",
            "GROK_CLAUDE_MCPS_ENABLED",
        ]
        .map(|name| (name.to_owned(), "false".to_owned()))
        .into();
        for command in [
            "npx -y @xai-official/grok@latest agent stdio",
            "agent-host agent stdio",
            "cursor-agent acp",
        ] {
            assert_eq!(agent_spec(command, &here, |_| false).env, off);
        }
    }

    #[test]
    fn muse_code_starts_with_its_acp_switch_in_every_shell() {
        let set = [("MUSE_EXPERIMENTAL_ACP".to_owned(), "on".to_owned())];
        let here = Shell::Unix {
            program: "sh".into(),
        };
        assert_eq!(agent_spec("muse acp", &here, |_| false).env, set);
        assert_eq!(
            agent_spec("\"C:\\q7xk2mvp\\muse.exe\" acp", &here, |_| false).env,
            set
        );
        assert!(agent_spec("k3vn8rtc acp", &here, |_| false).env.is_empty());
        let wsl = Shell::Wsl {
            distro: "q7xk2mvp".into(),
        };
        assert_eq!(agent_spec("muse acp", &wsl, |_| false).env[1..], set);
    }

    #[test]
    fn cursor_and_grok_build_start_with_the_program_that_is_installed() {
        let here = Shell::Unix {
            program: "sh".into(),
        };
        let started = |command: &str, installed: &[&str]| {
            let spec = agent_spec(command, &here, |program| installed.contains(&program));
            std::iter::once(spec.program)
                .chain(spec.args)
                .collect::<Vec<_>>()
                .join(" ")
        };
        let cursor = "cursor-agent acp";
        assert_eq!(started(cursor, &["cursor-agent", "agent"]), cursor);
        assert_eq!(started(cursor, &["agent", "agent-host"]), "agent acp");
        assert_eq!(started(cursor, &["agent-host"]), "agent-host acp");
        assert_eq!(started(cursor, &[]), cursor);
        let grok = "npx -y @xai-official/grok@latest agent stdio";
        assert_eq!(started(grok, &["agent-host", "npx"]), grok);
        assert_eq!(started("k3vn8rtc acp", &["agent"]), "k3vn8rtc acp");
        let wsl = Shell::Wsl {
            distro: "q7xk2mvp".into(),
        };
        assert_eq!(
            agent_spec(cursor, &wsl, |_| false).env[0].1,
            "command -v cursor-agent >/dev/null 2>&1 && exec cursor-agent acp; \
             command -v agent >/dev/null 2>&1 && exec agent acp; \
             command -v agent-host >/dev/null 2>&1 && exec agent-host acp; cursor-agent acp"
        );
    }

    #[test]
    fn an_agent_in_wsl_starts_through_the_distribution_in_the_same_folder() {
        let wsl = Shell::Wsl {
            distro: "q7xk2mvp".into(),
        };
        let dir = Path::new(r"C:\h3nd8wzr\malakt-mahoz-acp");
        let launch = launch("k3vn8rtc", " npx -y y9fz3wqd-acp ", dir, &wsl).unwrap();
        assert_eq!(launch.spec.program, "wsl.exe");
        assert_eq!(launch.spec.args[..2], ["-d", "q7xk2mvp"]);
        assert_eq!(
            launch.spec.env,
            [
                (
                    "MALAKT_MAHOZ_COMMAND".to_owned(),
                    "npx -y y9fz3wqd-acp".to_owned()
                ),
                (ENV_MIND.to_owned(), "1".to_owned())
            ]
        );
        assert!(launch.spec.keep_stdin && launch.spec.tells_start);
        assert_eq!(launch.spec.cwd.as_deref(), Some(dir));
        assert_eq!(launch.dir, Path::new("/mnt/c/h3nd8wzr/malakt-mahoz-acp"));
        let mut turn = Turn::models("k3vn8rtc", &launch.dir, "");
        turn.opening();
        turn.line(&reply(0, json!({"protocolVersion": 1})).to_string());
        let asked: Value = serde_json::from_str(&turn.take_writes()[0]).unwrap();
        assert_eq!(asked["params"]["cwd"], "/mnt/c/h3nd8wzr/malakt-mahoz-acp");
    }

    #[test]
    fn models_are_listed_from_the_answers_of_the_agent() {
        use crate::shell::fake::Fake;
        let init = reply(0, json!({"protocolVersion": 1}));
        let new = reply(
            1,
            json!({"sessionId": "h3nd8wzr", "configOptions": options()}),
        );
        let agent = Fake::new(move |mut io| {
            for (asked, answer) in [("initialize", &init), ("session/new", &new)] {
                let line: Value = serde_json::from_str(&io.read()).unwrap();
                assert_eq!(line["method"], asked);
                io.say(answer);
            }
            io.wait_for_a_stop();
            None
        });
        let here = Shell::Unix {
            program: "sh".into(),
        };
        let found = launch("k3vn8rtc", "q7xk2mvp-acp", &cwd(), &here).unwrap();
        let wait = Duration::from_secs(2);
        let listed = list_models_via(&agent.via(), "k3vn8rtc", &found, "", wait).unwrap();
        assert_eq!(
            listed.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
            ["default", "y9fz3wqd"]
        );
        assert_eq!(agent.ended(), [1]);
    }

    #[test]
    fn a_tool_that_edits_is_told_apart() {
        assert_eq!(kind_of(&json!({"kind": "edit"})), Some(Kind::Edit));
    }
}
