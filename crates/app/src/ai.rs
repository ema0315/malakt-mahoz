use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;

use gpui_kit::*;
use malakt_ai::ansi;
use malakt_ai::chatgpt;
use malakt_ai::check;
use malakt_ai::cursor_api::{self, Failed};
use malakt_ai::cursor_sdk;
use malakt_ai::files::{FilePart, Kind, Shelf};
use malakt_ai::forge;
use malakt_ai::github::{self, Link};
use malakt_ai::keys::{self, KeyStore, Source};
use malakt_ai::local::{self, Lack, Server};
use malakt_ai::provider::{self, CatalogModel, Compat, Endpoint, Shape};
use malakt_ai::seat::{self, listed_key, Seats};
use malakt_ai::shelf::{self, Needs, Signs};
use malakt_ai::shell::{self, Follow as _, Shell, Spec};
use malakt_ai::side;
use malakt_ai::slack;
use malakt_ai::speed::{self, Speed};
use malakt_ai::talk::WaitingAct;
use malakt_ai::upkeep::{self, find_links, links_of, Linked};
use malakt_ai::watch;
use malakt_ai::wire::{self, Media, Reply, Talked, ToolCall, Turn, Wire};
use malakt_ai::{clip_tail, tools, Effort, Provider, MAX_TOOL_OUTPUT_CHARS};
use malakt_core::advice::Trigger;
use malakt_core::botcall::{not_for_me, NOT_FOR_ME};
use malakt_core::bots::AiBot;
use malakt_core::carried;
use malakt_core::chats::{self, clip as clip_chars, key as chat_key, TITLE_CHARS};
pub use malakt_core::chats::{Reaction, ThreadInfo, ThreadOf};
use malakt_core::roots::Said;
use serde_json::Value;

use crate::db::{self, Db};

pub mod agents;
pub mod follow;
mod held;
pub(crate) mod kept;
pub mod mirror;
mod reports;
mod turn_said;
pub mod wired;
pub use malakt_ai::seat::Choice;
pub use mirror::Cmd;
use reports::{AgentDone, AgentEvent, AgentWait, JobResult, ShellNews};
use turn_said::TurnSaid;

const MAX_SHELL_LINES: usize = 4000;
pub use malakt_core::prefs::WATCH_MINUTES;
const WATCH_TICK: std::time::Duration = std::time::Duration::from_secs(60);
pub use malakt_ai::watched::Watch;
use malakt_ai::watched::{self, Round, Watched};

pub use malakt_core::prefs::WATCH_INSTRUCTION as DEFAULT_WATCH_INSTRUCTION;
use malakt_core::settings;

const UI_SETTING: &str = "ai.ui";
const UI_VERSION: u64 = 2;
const CHAT_SETTING: &str = "ai.chat";

#[derive(Default)]
struct SavedUi {
    open: bool,
    chat_window: bool,
    shell: String,
    chat_width: Option<f32>,
    shell_width: Option<f32>,
    chats_hidden: bool,
    bounds: [Option<[f32; 4]>; 2],
    panes: Option<String>,
}

const MODEL_NAMES_SETTING: &str = "ai.model_names";
const MAX_MODEL_NAMES: usize = 300;
const BOT_SETTING: &str = "ai.bot";
const RUNS_SETTING: &str = "ai.runs";
const RUN_LOG_LINES: usize = 40;

use malakt_core::pulse;
pub use malakt_core::pulse::{CHECK_IN_PROMPT, CHECK_IN_TITLE};
use malakt_core::task_events::TaskEventKind;
use malakt_plugins::events::{self as plugin_events, Delivery};
use malakt_plugins::permit;
use malakt_plugins::run::Asked as Plugged;
use malakt_plugins::Permission;
use malakt_words::{mark, say, showing, tell};

pub use malakt_ai::route::{is_stop, reroute, Moved};

fn coordinator_key(provider: Provider) -> String {
    format!("ai.coordinator.{}", provider.as_str())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Queued {
    seq: u64,
    pub text: String,
    place: String,
    attached: Vec<(String, SharedString)>,
    attached_workspaces: Vec<(String, SharedString)>,
    attached_comments: Vec<(String, SharedString)>,
    files: Vec<AttachedFile>,
    shown: Option<(usize, usize)>,
    phone: bool,
}

impl Queued {
    pub fn seq(&self) -> u64 {
        self.seq
    }

    pub fn in_chat(&self) -> bool {
        self.shown.is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Waiting {
    Routing,
    Queued(usize),
    Unread,
    Parallel {
        at: usize,
        chat: String,
        title: SharedString,
        done: bool,
        movable: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Edit {
    ix: usize,
    old: String,
    new: String,
    phone: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachedFile {
    pub id: u64,
    pub name: SharedString,
    pub part: Option<FilePart>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Carried {
    tasks: Vec<(String, SharedString)>,
    workspaces: Vec<(String, SharedString)>,
    comments: Vec<(String, SharedString)>,
    files: Vec<AttachedFile>,
    about: Option<(String, SharedString)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShownRef {
    pub kind: RefKind,
    pub id: String,
    pub name: SharedString,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RefKind {
    Task,
    Workspace,
    Comment,
}

impl RefKind {
    fn key(self) -> &'static str {
        match self {
            Self::Task => "task",
            Self::Workspace => "workspace",
            Self::Comment => "comment",
        }
    }

    fn from_key(key: Option<&str>) -> Self {
        match key {
            Some("workspace") => Self::Workspace,
            Some("comment") => Self::Comment,
            _ => Self::Task,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShownFile {
    pub name: SharedString,
    pub path: PathBuf,
    pub image: bool,
}

fn shown_file(part: &FilePart) -> ShownFile {
    ShownFile {
        name: part.name.clone().into(),
        path: part.path.clone(),
        image: part.is_image(),
    }
}

pub fn choices_follow_reply(items: &[Item], ix: usize) -> bool {
    ix.checked_sub(1)
        .and_then(|before| items.get(before))
        .is_some_and(|item| matches!(item, Item::Assistant(text) if !text.trim().is_empty()))
}

pub use malakt_ai::tools::MAX_CHOICES;

const REACTION_DELAY: std::time::Duration = std::time::Duration::from_secs(2);
use crate::reactions::TURN as REACTION_TURN;
pub use malakt_ai::talk::HEARD_GRACE;
const MAX_EDIT_OLD_CHARS: usize = 400;
const AGENT_ID_LINES: usize = 200;

fn says(text: &str, phrase: &str) -> bool {
    malakt_words::every().any(|shown| showing(shown, || text.contains(tell(phrase))))
}

pub fn stopped_parts(text: &str) -> Option<(&'static str, Option<&str>)> {
    malakt_words::every().find_map(|shown| {
        let (stopped, after) = showing(shown, || {
            (
                say!("中止しました。"),
                say!("中止しました　{elapsed}", elapsed = ""),
            )
        });
        if text == stopped {
            return Some((say!("中止しました。"), None));
        }
        let elapsed = text.strip_prefix(after.as_str())?;
        Some((say!("中止しました"), Some(elapsed)))
    })
}

pub struct Parallel {
    pub session: Entity<Session>,
    pub title: SharedString,
    pub done: bool,
    pub error: Option<SharedString>,
    origin: String,
    pub delivered: bool,
    pub started: i64,
    pub ended: Option<i64>,
    after: Option<After>,
    queued: Option<Queued>,
    branched: bool,
    asking: Vec<async_channel::Sender<Asked>>,
    asking_watch: Vec<Task<()>>,
    asked_by: Option<String>,
    _watch: Subscription,
}

pub struct Guest {
    pub session: Entity<Session>,
    views: usize,
    saved: ChatMark,
    aliases: Vec<EntityId>,
    _watch: Subscription,
}

type Asked = Result<ThreadResult, String>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadResult {
    pub chat: String,
    pub title: SharedString,
    pub reply: SharedString,
    pub error: Option<SharedString>,
    pub ms: i64,
    pub told: bool,
}

impl ThreadResult {
    fn of(
        chat: String,
        title: SharedString,
        error: Option<&SharedString>,
        reply: Option<SharedString>,
        ms: i64,
    ) -> Self {
        let empty = reply.is_none().then(|| say!("返事が空でした").into());
        Self {
            chat,
            title,
            error: error.cloned().or(empty),
            reply: reply.unwrap_or_default(),
            ms,
            told: false,
        }
    }
}

const MAX_KEPT_PARALLEL: usize = 12;
const ASKED_STOPPED: &str = mark!("ユーザーが、相手の bot の会話を止めました");

impl Parallel {
    pub fn elapsed(&self, now: i64) -> i64 {
        (self.ended.unwrap_or(now) - self.started).max(0)
    }

    fn restart(&mut self) {
        (self.done, self.delivered, self.error, self.queued) = (false, false, None, None);
        (self.started, self.ended) = (malakt_core::now_ms(), None);
    }

    pub fn movable(&self) -> bool {
        !self.done && self.queued.is_some()
    }

    pub fn origin(&self) -> &str {
        &self.origin
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum After {
    CheckIn(String),
    Routine {
        bot: String,
        name: String,
        workspace: Option<String>,
    },
    Comment(CommentCall),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct CommentCall {
    pub bot: String,
    pub bot_id: String,
    pub task: String,
    pub title: String,
    pub comment: String,
    pub named: bool,
    pub workspace: Option<String>,
}

impl After {
    fn errand(&self, title: &str) -> malakt_ai::talk::Errand {
        let call = match self {
            After::Comment(call) => Some(call),
            _ => None,
        };
        malakt_ai::talk::Errand {
            shown: Some(self.title()),
            asked: None,
            title: title.to_owned(),
            task: call.map(|call| call.task.clone()),
            may_pass: call.is_some_and(|call| !call.named),
            unlisted: false,
            hooked: false,
        }
    }

    fn title(&self) -> String {
        match self {
            After::CheckIn(_) => malakt_words::tell(CHECK_IN_TITLE).to_owned(),
            After::Routine { name, .. } => say!("ルーティン「{name}」", name),
            After::Comment(call) => say!("「{title}」のコメント", title = call.title),
        }
    }

    fn notice(&self, failed: bool) -> String {
        match (self, failed) {
            (After::CheckIn(bot), failed) => pulse::check_in_notice(bot, failed),
            (After::Routine { bot, name, .. }, failed) => pulse::routine_notice(bot, name, failed),
            (After::Comment(call), false) => {
                say!(
                    "{bot} が「{title}」のコメントに答えました",
                    bot = call.bot,
                    title = call.title
                )
            }
            (After::Comment(call), true) => {
                say!(
                    "{bot} が「{title}」のコメントに答えられませんでした",
                    bot = call.bot,
                    title = call.title
                )
            }
        }
    }
}

fn comment_prompt(task: &str, thread: Option<&str>, named: bool) -> String {
    let reply = thread
        .map(|root| format!("、reply_to: {root}"))
        .unwrap_or_default();
    let mut text = format!(
        "タスクのコメントで、ユーザーがあなたに話しかけました（アプリが、そのコメントを添えて渡しています）。\
         添えたコメントが、ユーザーからあなたへの指示です。添えたタスクの説明とコメントの流れも読んでください。\
         聞き返さずに実行してください。終わったら、答えと結果を add_comment でこのタスク（task_id: {task}{reply}）に\
         コメントしてください。チャットには、したことを 1 文で書いてください。"
    );
    if !named {
        text.push_str(&format!(
            "\nこのコメントは、あなたがこのタスクに書いたコメントのすぐあとに書かれましたが、あなたへの返事や指示とは限りません。\
             あなたに向けたものでなければ、何もせず、コメントも書かずに {NOT_FOR_ME} とだけ答えてください。"
        ));
    }
    text
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatInfo {
    pub id: String,
    pub title: SharedString,
    pub task: Option<String>,
    pub bot: Option<String>,
    #[serde(default)]
    pub comment: Option<String>,
    pub updated: i64,
    pub preview: SharedString,
}

impl From<chats::Row> for ChatInfo {
    fn from(row: chats::Row) -> Self {
        Self {
            id: row.id,
            title: row.title.into(),
            task: row.task,
            bot: row.bot,
            comment: row.comment,
            updated: row.updated,
            preview: row.preview.into(),
        }
    }
}

impl From<&ChatInfo> for chats::Row {
    fn from(info: &ChatInfo) -> Self {
        Self {
            id: info.id.clone(),
            title: info.title.to_string(),
            task: info.task.clone(),
            bot: info.bot.clone(),
            comment: info.comment.clone(),
            updated: info.updated,
            preview: info.preview.to_string(),
            rest: Default::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThreadMark {
    pub replies: usize,
    pub updated: i64,
    pub busy: bool,
    pub failed: bool,
}

fn thread_failed(items: &[Item]) -> bool {
    items
        .iter()
        .rev()
        .find(|item| matches!(item, Item::Error(_) | Item::Assistant(_)))
        .is_some_and(|item| matches!(item, Item::Error(_)))
}

fn customs_changed(had: &[Provider], now: &[Provider]) -> bool {
    let fields = |p: &Provider| p.compat().map(|c| (c.id, c.name, c.base, c.shape.as_str()));
    !had.iter().map(fields).eq(now.iter().map(fields))
}

fn thread_replies(items: &[Item]) -> usize {
    items
        .iter()
        .filter(|item| matches!(item, Item::User(_) | Item::Assistant(_)))
        .count()
}

fn chat_preview(items: &[Item]) -> SharedString {
    chats::preview(items.iter().map(item_json)).into()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RunKind {
    Arrange,
    Track,
    Watch,
    Repeat,
    Catch,
}

impl RunKind {
    pub fn titled(self, tasks: &[(String, SharedString)]) -> String {
        let titles: Vec<&str> = tasks.iter().map(|(_, title)| title.as_ref()).collect();
        malakt_ai::runs::title(self.as_str(), &titles)
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Arrange => "arrange",
            Self::Track => "track",
            Self::Watch => "watch",
            Self::Repeat => "repeat",
            Self::Catch => "catch",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    pub id: String,
    pub kind: RunKind,
    pub tasks: Vec<(String, SharedString)>,
    pub at: i64,
    pub error: Option<SharedString>,
    pub detail: SharedString,
    pub seen: bool,
    pub items: Vec<Item>,
}

fn said<'a>(items: &'a [Item], times: &HashMap<usize, i64>) -> Vec<Said<'a>> {
    let one = |(ix, item): (usize, &'a Item)| {
        let (kind, text) = match item {
            Item::User(text) => ("user", text.as_ref()),
            Item::Assistant(text) => ("assistant", text.as_ref()),
            Item::Refs(_) => ("refs", ""),
            Item::Files(_) => ("files", ""),
            Item::Made(_) => ("made", ""),
            _ => ("", ""),
        };
        let at = times.get(&ix).copied();
        Said { kind, at, text }
    };
    items.iter().enumerate().map(one).collect()
}

fn files_json(files: &[ShownFile]) -> Vec<Value> {
    files
        .iter()
        .map(|f| {
            serde_json::json!({
                "name": f.name, "path": f.path.to_string_lossy(), "image": f.image,
            })
        })
        .collect()
}

fn files_from(listed: &Value) -> Vec<ShownFile> {
    listed
        .as_array()
        .into_iter()
        .flatten()
        .map(|f| ShownFile {
            name: f["name"].as_str().unwrap_or_default().to_owned().into(),
            path: PathBuf::from(f["path"].as_str().unwrap_or_default()),
            image: f["image"].as_bool().unwrap_or(false),
        })
        .collect()
}

pub fn made_file(output: &str) -> Option<Item> {
    let made: Value = serde_json::from_str(output).ok()?;
    let path = PathBuf::from(made["path"].as_str()?);
    let name = path.file_name()?.to_string_lossy().into_owned();
    let image = path.extension().is_some_and(|ext| ext == "png");
    Some(Item::Made(vec![ShownFile {
        name: name.into(),
        path,
        image,
    }]))
}

pub fn item_json(item: &Item) -> Value {
    match item {
        Item::User(t) => serde_json::json!({"k": "user", "t": t}),
        Item::Refs(refs) => serde_json::json!({
            "k": "refs",
            "refs": refs.iter().map(|r| serde_json::json!({
                "kind": r.kind.key(), "id": r.id, "name": r.name,
            })).collect::<Vec<_>>(),
        }),
        Item::Files(files) => serde_json::json!({"k": "files", "f": files_json(files)}),
        Item::Made(files) => serde_json::json!({"k": "made", "f": files_json(files)}),
        Item::Assistant(t) => serde_json::json!({"k": "assistant", "t": t}),
        Item::Choices(options) => serde_json::json!({"k": "choices", "c": options}),
        Item::Agent(run) => serde_json::json!({"k": "agent", "run": run}),
        Item::AgentTalk { run, prompt, reply } => {
            serde_json::json!({"k": "talk", "run": run, "p": prompt, "r": reply})
        }
        Item::Agents(batch) => serde_json::json!({
            "k": "agents",
            "id": batch.id,
            "jobs": batch.jobs.iter().map(|job| {
                let (state, detail) = match &job.state {
                    JobState::Done => ("done", None),
                    JobState::Failed(e) => ("failed", Some(e.to_string())),
                    JobState::Waiting | JobState::Running => ("failed", Some(say!("中断しました").to_owned())),
                };
                serde_json::json!({
                    "t": job.title, "cli": job.cli, "task": job.task, "s": state, "d": detail,
                    "span": [job.started, job.ended], "run": job.run,
                })
            }).collect::<Vec<_>>(),
        }),
        Item::Thread(result) => serde_json::json!({
            "k": "thread", "chat": result.chat, "t": result.title, "reply": result.reply,
            "e": result.error, "ms": result.ms, "told": result.told,
        }),
        Item::Notice(t) => serde_json::json!({"k": "notice", "t": t}),
        Item::Error(t) => serde_json::json!({"k": "error", "t": t}),
        Item::Tool {
            summary,
            state,
            tab,
        } => {
            let (state, detail) = match state {
                ToolState::Done => ("done", None),
                ToolState::Denied => ("denied", None),
                ToolState::Failed(e) => ("failed", Some(e.to_string())),
                ToolState::Running => ("failed", Some(say!("中断しました").to_owned())),
            };
            let mut row = serde_json::json!({"k": "tool", "t": summary, "s": state, "d": detail});
            if let Some(tab) = tab {
                row["tab"] = (*tab).into();
            }
            row
        }
    }
}

fn answer_talk(items: &mut [Item], of: &AgentRun, asked: &str, text: &str) -> Option<Value> {
    let own = |item: &&mut Item| match item {
        Item::AgentTalk { run, prompt, reply } => {
            run == of && prompt.as_ref() == asked && reply.is_empty()
        }
        _ => false,
    };
    let item = items.iter_mut().rev().find(own)?;
    if let Item::AgentTalk { reply, .. } = item {
        *reply = clip_tail(text, MAX_TOOL_OUTPUT_CHARS).into();
    }
    Some(live_json(item))
}

fn live_json(item: &Item) -> Value {
    let mut shown = item_json(item);
    if let Item::Agents(batch) = item {
        for (at, job) in batch.jobs.iter().enumerate() {
            let state = match job.state {
                JobState::Waiting => "waiting",
                JobState::Running => "running",
                JobState::Done | JobState::Failed(_) => continue,
            };
            shown["jobs"][at]["s"] = state.into();
            shown["jobs"][at]["d"] = Value::Null;
        }
    }
    shown
}

pub fn item_from(v: &Value) -> Item {
    let t: SharedString = v["t"].as_str().unwrap_or_default().to_owned().into();
    match v["k"].as_str() {
        Some("user") => Item::User(t),
        Some("refs") => Item::Refs(
            v["refs"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|r| ShownRef {
                    kind: RefKind::from_key(r["kind"].as_str()),
                    id: r["id"].as_str().unwrap_or_default().to_owned(),
                    name: r["name"].as_str().unwrap_or_default().to_owned().into(),
                })
                .collect(),
        ),
        Some("files") => Item::Files(files_from(&v["f"])),
        Some("made") => Item::Made(files_from(&v["f"])),
        Some("assistant") => Item::Assistant(t),
        Some("thread") => Item::Thread(ThreadResult {
            chat: v["chat"].as_str().unwrap_or_default().to_owned(),
            title: t,
            reply: v["reply"].as_str().unwrap_or_default().to_owned().into(),
            error: v["e"].as_str().map(|e| e.to_owned().into()),
            ms: v["ms"].as_i64().unwrap_or(0),
            told: v["told"].as_bool().unwrap_or(false),
        }),
        Some("choices") => Item::Choices(
            v["c"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|o| o.as_str().map(|o| o.to_owned().into()))
                .collect(),
        ),
        Some("agent") => match serde_json::from_value(v["run"].clone()) {
            Ok(run) => Item::Agent(run),
            Err(e) => Item::failure(&malakt_ai::fault(
                say!("保存した会話を読めませんでした。"),
                e,
            )),
        },
        Some("talk") => match serde_json::from_value(v["run"].clone()) {
            Ok(run) => Item::AgentTalk {
                run,
                prompt: v["p"].as_str().unwrap_or_default().to_owned().into(),
                reply: v["r"].as_str().unwrap_or_default().to_owned().into(),
            },
            Err(e) => Item::failure(&malakt_ai::fault(
                say!("保存した会話を読めませんでした。"),
                e,
            )),
        },
        Some("agents") => Item::Agents(AgentBatch {
            id: v["id"].as_str().unwrap_or_default().to_owned(),
            jobs: v["jobs"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|job| {
                    let text = |key: &str| job[key].as_str().unwrap_or_default().to_owned();
                    AgentJob {
                        title: text("t").into(),
                        cli: text("cli"),
                        task: text("task"),
                        state: match job["s"].as_str() {
                            Some("done") => JobState::Done,
                            Some("waiting") => JobState::Waiting,
                            Some("running") => JobState::Running,
                            _ => JobState::Failed(text("d").into()),
                        },
                        started: job["span"][0].as_i64(),
                        ended: job["span"][1].as_i64(),
                        run: serde_json::from_value(job["run"].clone()).ok(),
                    }
                })
                .collect(),
        }),
        Some("notice") => Item::Notice(t),
        Some("tool") => Item::Tool {
            summary: t,
            state: match v["s"].as_str() {
                Some("done") => ToolState::Done,
                Some("denied") => ToolState::Denied,
                Some("running") => ToolState::Running,
                _ => ToolState::Failed(v["d"].as_str().unwrap_or_default().to_owned().into()),
            },
            tab: v["tab"].as_u64(),
        },
        _ => Item::Error(t),
    }
}

pub const UNSENT_EMPTY: &str = mark!("未入力");
pub const UNSENT_LOCKED: &str = mark!("ロック中");
pub const UNSENT_AT_PHONE: &str = mark!("スマホでアプリを開くと送れます");
pub const UNSENT_LOADING: &str = mark!("ファイルの読み込み中");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoKey {
    Send,
    Notice,
    Instruction,
}

impl NoKey {
    pub fn text(self, provider: Provider) -> String {
        let service = provider.label();
        match self {
            Self::Send => say!(
                "{service} の API キーが設定されていません。「設定」で API キーを保存してください。",
                service
            ),
            Self::Notice => say!(
                "{service} の API キーが設定されていないので、通知を渡せませんでした",
                service
            ),
            Self::Instruction => say!(
                "{service} の API キーが設定されていないので、AI への指示を実行できませんでした",
                service
            ),
        }
    }
}

pub fn no_tools(label: &str) -> String {
    say!("{label} はツールを使えないモデルなので、タスクを読み書きできません。ツールを使えるモデルを「設定」で選んでください", label)
}

pub fn open_in_a_pane(title: &str) -> String {
    say!("「{title}」はペインで開いています", title)
}

pub fn stopped_reason() -> &'static str {
    say!("中止しました")
}

pub fn file_missing(name: &str) -> String {
    say!("「{name}」のファイルが見つかりません", name)
}

pub fn no_folder(dir: &str) -> String {
    say!("フォルダーが見つかりません: {dir}", dir)
}

pub const UNSENT_NO_KEY: &str = mark!("API キーなし");
pub const UNSENT_SIGNED_OUT: &str = mark!("ChatGPT にサインインしていません");
pub const UNSENT_GROK_SIGNED_OUT: &str = mark!("Grok Build にサインインしていません");
pub const UNSENT_BOT_GONE: &str = mark!("bot が削除されました");
pub const UNSENT_KEY_FAILED: &str = mark!("API キーの読み込みエラー");

pub const CHAT_WIDTH: f32 = 440.;
pub const SHELL_WIDTH: f32 = 360.;
pub const CHAT_MIN_WIDTH: f32 = 320.;
pub const SHELL_MIN_WIDTH: f32 = 240.;
pub const PANE_MAX_WIDTH: f32 = 900.;

fn saved_bounds(v: &Value) -> Option<[f32; 4]> {
    let list = v.as_array()?;
    let mut out = [0.; 4];
    for (slot, value) in out.iter_mut().zip(list) {
        *slot = value.as_f64()? as f32;
    }
    (list.len() == 4 && out[2] >= 200. && out[3] >= 200.).then_some(out)
}

pub fn arrange_note_label(note: &str) -> &'static str {
    if says(note, mark!("API キー")) {
        say!("API キーがありません")
    } else if says(note, mark!("を読み込めませんでした")) {
        say!("リンクを読み込めませんでした")
    } else {
        say!("AI に接続できませんでした")
    }
}

#[derive(Clone)]
struct NewTask {
    task: std::sync::Arc<malakt_core::Task>,
    links: Vec<Linked>,
    copied: bool,
    synced: bool,
}

impl std::ops::Deref for NewTask {
    type Target = malakt_core::Task;

    fn deref(&self) -> &Self::Target {
        &self.task
    }
}

fn task_links(store: &malakt_core::Store) -> Result<Vec<(NewTask, bool)>, String> {
    let tasks = store
        .all_tasks()
        .map_err(|e| say!("タスクを読めませんでした: {e}", e))?;
    let all = FOUND_LINKS.with_borrow_mut(|found| {
        found.round += 1;
        let round = found.round;
        let all = tasks
            .iter()
            .map(|task| {
                let seen = found
                    .links
                    .entry(std::sync::Arc::as_ptr(task) as usize)
                    .or_insert_with(|| (task.clone(), links_of(task), round));
                seen.2 = round;
                new_task(task.clone(), seen.1.clone())
            })
            .collect();
        if found.links.len() > tasks.len() {
            found.links.retain(|_, seen| seen.2 == round);
        }
        all
    });
    Ok(all)
}

fn new_task(task: std::sync::Arc<malakt_core::Task>, links: Vec<Linked>) -> (NewTask, bool) {
    let open = task.status.is_open();
    let copied = matches!(
        task.created_by,
        malakt_core::Actor::Repeat | malakt_core::Actor::Schedule
    );
    let synced = matches!(task.created_by, malakt_core::Actor::Sync(_));
    (
        NewTask {
            task,
            links,
            copied,
            synced,
        },
        open,
    )
}

fn unseen(known: &HashMap<String, Vec<String>>, task: &NewTask) -> bool {
    known
        .get(&task.id)
        .is_none_or(|seen| task.links.iter().any(|link| !seen.contains(&link.url())))
}

#[derive(Default)]
struct FoundLinks {
    round: u64,
    links: HashMap<usize, (std::sync::Arc<malakt_core::Task>, Vec<Linked>, u64)>,
}

thread_local! {
    static FOUND_LINKS: std::cell::RefCell<FoundLinks> = Default::default();
}

pub const TRACK_DELAY: std::time::Duration = std::time::Duration::from_secs(3);
const MAX_TRACK_UNDO: usize = 50;

fn comment_mark(store: &malakt_core::Store) -> Option<(i64, Vec<String>)> {
    let latest = store.latest_comment_time().ok()?;
    let seen = store.comments_changed_since(latest).ok()?;
    Some((latest, seen.into_iter().map(|(id, _, _)| id).collect()))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tracked {
    pub made: malakt_core::track::Tracked,
    pub label: SharedString,
}

const TRACK_FIELDS: [&str; 6] = ["id", "percent", "status", "due", "start", "priority"];

fn track_allows(name: &str, args: &Value, tracking: &[String]) -> bool {
    match name {
        "update_task" => args
            .get("id")
            .and_then(Value::as_str)
            .is_some_and(|id| tracking.iter().any(|t| t == id)),
        "get_task" | "list_tasks" | "list_workspaces" | "list_people" => true,
        _ => false,
    }
}

type Headers = [(&'static str, String)];
pub type EnvFn = dyn Fn(&str) -> Option<String> + Send + Sync;
pub type PostFn =
    dyn Fn(&str, &Headers, &Value, &dyn Fn(&str)) -> Result<Value, String> + Send + Sync;
pub type GetFn = dyn Fn(&str, &Headers) -> Result<String, String> + Send + Sync;
pub type ProbeFn = dyn Fn(&str, &[(&str, String)]) -> Result<(u16, String), String> + Send + Sync;

const LOCAL_URL_SETTING: &str = malakt_ai::moved::LOCAL_URL;

pub type ProgressFn = dyn Fn(&Link) -> Vec<Spec> + Send + Sync;

pub type HeadFn = dyn Fn(&str, &str) -> Spec + Send + Sync;

const PLUGIN_POLL: std::time::Duration = std::time::Duration::from_millis(5);

type Asking = (String, Vec<Permission>, Receiver<Plugged>);

async fn answer_plugin(
    session: &WeakEntity<Session>,
    cx: &mut AsyncApp,
    (name, permissions, rx): Asking,
) -> Result<String, String> {
    let stopped = || malakt_words::tell(malakt_plugins::run::STOPPED).to_owned();
    loop {
        match rx.try_recv() {
            Ok(Plugged::Call(tool, args, reply)) => {
                let result = session
                    .update(cx, |s, cx| {
                        s.db.update(cx, |db, _| {
                            permit::call(&mut db.store, &name, &permissions, &tool, &args)
                        })
                    })
                    .unwrap_or_else(|_| Err(stopped()));
                let _ = reply.send(result);
            }
            Ok(Plugged::Done(result)) => return result,
            Err(TryRecvError::Empty) => {
                cx.background_executor().timer(PLUGIN_POLL).await;
            }
            Err(TryRecvError::Disconnected) => return Err(stopped()),
        }
    }
}

pub type ForgeFn = dyn Fn(&forge::Link, Option<&str>) -> Vec<Spec> + Send + Sync;

pub type ForgeLoginFn = dyn Fn(&forge::Link) -> Option<Spec> + Send + Sync;

pub type SlackFn = dyn Fn(&slack::Link) -> Vec<Spec> + Send + Sync;

pub type AgentsFn = dyn Fn(&Shell) -> Option<Vec<String>> + Send + Sync;

#[derive(Clone)]
pub struct AiConfig {
    pub keys: Arc<dyn KeyStore>,
    pub env: Arc<EnvFn>,
    pub post: Arc<PostFn>,
    pub get: Arc<GetFn>,
    pub cursor: Option<Arc<dyn malakt_ai::cursor_api::Web>>,
    pub sdk: Arc<dyn cursor_sdk::Node>,
    pub probe: Arc<ProbeFn>,
    pub form: Arc<chatgpt::FormFn>,
    pub gh: Arc<dyn Fn(&Link) -> Spec + Send + Sync>,
    pub forge: Arc<ForgeFn>,
    pub forge_login: Arc<ForgeLoginFn>,
    pub slack: Arc<SlackFn>,
    pub slack_wait: std::time::Duration,
    pub turn_grace: std::time::Duration,
    pub agents: Arc<AgentsFn>,
    pub whoami: Arc<dyn Fn(bool) -> Vec<Spec> + Send + Sync>,
    pub gh_progress: Arc<ProgressFn>,
    pub forge_progress: Arc<ForgeFn>,
    pub files: PathBuf,
    pub staged: PathBuf,
    pub warming: Arc<crate::warm::Warming>,
    pub refreshed: Arc<Refreshed>,
}

#[derive(Default)]
pub struct Refreshed(std::sync::Mutex<std::collections::HashSet<String>>);

impl Refreshed {
    fn begin(&self, list: &str) -> bool {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(list.to_owned())
    }

    fn forget(&self, list: &str) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(list);
    }
}

pub fn staged_dir() -> PathBuf {
    malakt_ai::stage::root(
        &std::env::temp_dir(),
        &crate::profiles::suffix_of(&crate::profiles::current_id()),
    )
}

pub fn clear_staged(cx: &mut App) {
    if crate::ipc::is_child(cx) {
        return;
    }
    let Some(shared) = cx.try_global::<SharedSession>() else {
        return;
    };
    let root = shared.0.read(cx).config.staged.clone();
    if let Err(error) = malakt_ai::stage::clear_all(&root) {
        eprintln!("{error}");
    }
}

pub fn files_dir() -> PathBuf {
    let db = crate::database_path();
    db.parent()
        .map(|dir| dir.join("ai-files"))
        .unwrap_or_else(|| PathBuf::from("ai-files"))
}

pub fn grok_dir() -> PathBuf {
    files_dir().with_file_name("grok-build")
}

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            keys: Arc::new(keys::Keychain),
            env: Arc::new(|name| std::env::var(name).ok()),
            post: Arc::new(malakt_ai::http::post_json_with),
            get: Arc::new(malakt_ai::http::get_text),
            cursor: Some(cursor_api::over_http()),
            sdk: cursor_sdk::installed_in(grok_dir()),
            probe: Arc::new(malakt_ai::http::probe),
            form: Arc::new(malakt_ai::http::post_form),
            gh: Arc::new(Link::gh),
            forge: Arc::new(|link, login| link.commands(login)),
            forge_login: Arc::new(forge::Link::login_command),
            slack: Arc::new(slack::Link::commands),
            slack_wait: SLACK_CLI_WAIT,
            turn_grace: malakt_ai::agent::TURN_GRACE,
            agents: Arc::new(malakt_ai::agents_here::find),
            whoami: Arc::new(github::whoami),
            gh_progress: Arc::new(malakt_ai::watch::commands),
            forge_progress: Arc::new(|link, login| link.watch_commands(login)),
            files: files_dir(),
            staged: staged_dir(),
            warming: Arc::default(),
            refreshed: Arc::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum GithubAccount {
    Unknown,
    Login(SharedString),
    Missing,
}

const SLACK_CLI_WAIT: std::time::Duration = std::time::Duration::from_secs(20);

const SLACK_TIMED_OUT: &str = mark!("Slack の読み取りが時間切れになりました");
const SLACK_CLI_MISSING: &str = mark!("Slack CLI が見つかりません");
const SHELL_COMMAND_NOT_FOUND: i32 = 127;

fn not_a_slack_link(url: &str) -> String {
    say!("Slack のメッセージへのリンクとして読めません: {url}", url)
}

fn slack_cli_failure(link: &slack::Link, output: &Output) -> String {
    let refused = link
        .format_response(&output.stdout, |_| String::new())
        .err()
        .filter(|why| says(why, mark!("Slack が断りました")));
    let headline = match (&refused, output.code) {
        (Some(why), _) => malakt_ai::brief(why),
        (None, Some(SHELL_COMMAND_NOT_FOUND)) => tell(SLACK_CLI_MISSING),
        _ => say!("Slack CLI が失敗しました"),
    };
    malakt_ai::fault(
        headline,
        say!(
            "終了コード {code}\n{output}",
            code = output
                .code
                .map_or(say!("なし").to_owned(), |c| c.to_string()),
            output = clip_tail(output.all.trim(), 1000)
        ),
    )
}

#[derive(Debug, Clone, PartialEq)]
pub struct Outside {
    busy: bool,
    working: Vec<Option<String>>,
    arranging: Vec<String>,
    tracking: Vec<String>,
    notes: Vec<(String, SharedString)>,
    tracked: Vec<(String, SharedString)>,
    runs: Vec<(String, Option<SharedString>, bool, usize)>,
    chat_window: bool,
    shell_place: ShellPlace,
    open: bool,
    key: KeyState,
    widths: (f32, f32),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeyState {
    Unknown,
    Missing,
    Present {
        masked: SharedString,
        source: Source,
    },
    Failed(SharedString),
}

#[derive(Debug, Clone, Default)]
pub enum ChatGptSignIn {
    #[default]
    Idle,
    Waiting(Arc<std::sync::atomic::AtomicBool>),
    SigningOut,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToolState {
    Running,
    Done,
    Failed(SharedString),
    Denied,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Item {
    User(SharedString),
    Refs(Vec<ShownRef>),
    Files(Vec<ShownFile>),
    Made(Vec<ShownFile>),
    Assistant(SharedString),
    Choices(Vec<SharedString>),
    Tool {
        summary: SharedString,
        state: ToolState,
        tab: Option<u64>,
    },
    Agent(AgentRun),
    AgentTalk {
        run: AgentRun,
        prompt: SharedString,
        reply: SharedString,
    },
    Agents(AgentBatch),
    Thread(ThreadResult),
    Notice(SharedString),
    Error(SharedString),
}

impl Item {
    pub fn failure(error: &str) -> Self {
        Item::Error(brief_note(error))
    }
}

pub fn brief_note(error: &str) -> SharedString {
    malakt_ai::brief(error).to_owned().into()
}

pub use malakt_core::AgentRun;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentBatch {
    pub id: String,
    pub jobs: Vec<AgentJob>,
}

impl AgentBatch {
    pub fn settled(&self) -> usize {
        self.jobs
            .iter()
            .filter(|j| matches!(j.state, JobState::Done | JobState::Failed(_)))
            .count()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentJob {
    pub title: SharedString,
    pub cli: String,
    pub task: String,
    pub state: JobState,
    pub started: Option<i64>,
    pub ended: Option<i64>,
    pub run: Option<AgentRun>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum JobState {
    Waiting,
    Running,
    Done,
    Failed(SharedString),
}

struct AgentPlan {
    asked: String,
    cli: malakt_ai::agent::Cli,
    run: malakt_ai::agent::Run,
    spec: Spec,
    shell: Shell,
    dir: std::path::PathBuf,
    inner: Option<String>,
    _prompt: Option<malakt_ai::agent::PromptFile>,
}

impl AgentPlan {
    fn agent_run(&self, session: &str) -> AgentRun {
        AgentRun {
            cli: self.cli.key().to_owned(),
            id: session.to_owned(),
            shell: self.shell.profile_id(),
            dir: self.dir.to_string_lossy().into_owned(),
            inner: self.inner.clone(),
        }
    }
}

const MAX_RESULT_COMMENT_CHARS: usize = 8000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LineKind {
    Command,
    Out,
    Err,
    Info,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellLine {
    pub kind: LineKind,
    pub text: SharedString,
    pub spans: Vec<ansi::Span>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Decision {
    Allow,
    AllowAlways,
    Deny,
}

pub struct Pending {
    pub text: SharedString,
    pub shell: bool,
    pub tool: String,
    answer: async_channel::Sender<Decision>,
    pub from_parallel: bool,
    ask: Option<u64>,
    _keep: Option<async_channel::Receiver<Decision>>,
}

impl Pending {
    pub fn waited(&self) -> bool {
        !self.answer.is_closed()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShellPlace {
    Closed,
    Docked,
    Window(crate::ipc::WinRef),
    Pane(crate::ipc::ViewRef),
}

#[derive(Default)]
pub(crate) struct Output {
    stdout: String,
    pub(crate) all: String,
    pub(crate) code: Option<i32>,
    cut: (Cut, Cut),
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
struct Cut {
    at: Option<usize>,
    chars: usize,
}

const MAX_OUTPUT_BYTES: usize = 16 * 1024 * 1024;
const OUTPUT_HEAD_BYTES: usize = 64 * 1024;

impl Output {
    pub(crate) fn push(&mut self, line: &str, stdout: bool) {
        if stdout {
            push_capped(&mut self.stdout, &mut self.cut.0, line);
        }
        push_capped(&mut self.all, &mut self.cut.1, line);
    }

    pub(crate) fn finish(mut self) -> Self {
        for (text, cut) in [(&mut self.stdout, self.cut.0), (&mut self.all, self.cut.1)] {
            if let (Some(at), true) = (cut.at, cut.chars > 0) {
                text.insert_str(
                    at,
                    &format!("（長いので途中の {} 文字を省略）\n", cut.chars),
                );
            }
        }
        self
    }
}

fn push_capped(text: &mut String, cut: &mut Cut, line: &str) {
    text.push_str(line);
    text.push('\n');
    if text.len() <= MAX_OUTPUT_BYTES {
        return;
    }
    let at = *cut.at.get_or_insert_with(|| {
        let head = &text[..text.floor_char_boundary(OUTPUT_HEAD_BYTES)];
        head.rfind('\n').map_or(head.len(), |end| end + 1)
    });
    let mut to = (text.len() - MAX_OUTPUT_BYTES / 2).max(at);
    while !text.is_char_boundary(to) {
        to += 1;
    }
    cut.chars += text[at..to].chars().count();
    text.drain(at..to);
}

pub struct TextChanged;

impl EventEmitter<TextChanged> for Session {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Whose {
    Talk,
    Bot(String),
    Routine(String),
}

struct Fitting {
    whose: Whose,
    opened: Choice,
}

pub struct Session {
    db: Entity<Db>,
    config: AiConfig,
    pub provider: Provider,
    seats: Seats,
    pub effort: Effort,
    pub agent_profile: Option<String>,
    sides: side::Sides,
    pub key: KeyState,
    pub chatgpt: ChatGptSignIn,
    pub chatgpt_error: Option<SharedString>,
    pub grok: ChatGptSignIn,
    pub grok_error: Option<SharedString>,
    github: GithubAccount,
    github_read: u64,
    github_known: u64,
    pub listed: Vec<SharedString>,
    pub listed_fresh: bool,
    models_wanted: bool,
    catalog_fresh: bool,
    models_fetching: Option<Provider>,
    pub agents_news: agents::News,
    lists: seat::Lists,
    listed_saves: u64,
    model_names: HashMap<String, String>,
    catalog: Option<(Provider, Arc<Vec<CatalogModel>>)>,
    pub local_url: String,
    pub local_found: Vec<Server>,
    pub local_server: Option<Server>,
    pub local_searching: bool,
    pub signed_out: Vec<Provider>,
    pub local_error: Option<SharedString>,
    local_search: u64,
    local_lacks: HashMap<String, HashSet<Lack>>,
    lack_noticed: HashSet<Lack>,
    turns: Vec<Turn>,
    pub(crate) pool_rules: String,
    pub(crate) context_used: Option<u64>,
    pub(crate) context_parts: Vec<u64>,
    pub(crate) squeezed: usize,
    pub items: Vec<Item>,
    pub busy: bool,
    pub pending: Option<Pending>,
    pub shell: Vec<ShellLine>,
    pub shell_rev: u64,
    pub shell_dropped: usize,
    pub(crate) shell_json: std::cell::RefCell<(usize, Vec<Value>)>,
    pub(crate) shell_sent: std::cell::Cell<usize>,
    ansi: ansi::State,
    pub cwd: std::path::PathBuf,
    pub history: Vec<SharedString>,
    running: Option<shell::Handle>,
    cli_thinking: bool,
    cli_doing: Option<String>,
    pub job_title: Option<String>,
    agent_handles: Vec<shell::Handle>,
    agent_wait: AgentWait,
    desk: Option<wired::Desk>,
    pub own_command: bool,
    pub allowed: Vec<String>,
    pub turn_shell: Shell,
    pub agent_program: Option<String>,
    pub auto_run: bool,
    pub chat_window: Option<crate::ipc::WinRef>,
    pub to_type: Option<String>,
    pub shell_place: ShellPlace,
    pub shell_of: Option<String>,
    shell_views: Vec<ShellPlace>,
    pub(crate) conversation: String,
    task: Option<Task<()>>,
    pub error: Option<SharedString>,
    pub watch: Watch,
    pub watch_status: Option<SharedString>,
    watch_timer: Option<Task<()>>,
    watch_epoch: (i64, std::time::Instant),
    auto: bool,
    pub arrange: bool,
    pub arranging: Vec<String>,
    pub arrange_notes: HashMap<String, SharedString>,
    pub track: bool,
    pub browser_links: bool,
    pub tracking: Vec<String>,
    pub track_notes: HashMap<String, SharedString>,
    pub tracked: HashMap<String, Tracked>,
    track_waiting: Vec<String>,
    comment_mark: Option<(i64, Vec<String>)>,
    call_mark: Option<(i64, Vec<String>)>,
    import_seen: Vec<String>,
    track_timer: Option<Task<()>>,
    track_retry: bool,
    auto_key: Option<(Provider, KeyState)>,
    auto_key_reading: Option<Provider>,
    known: Option<HashMap<String, Vec<String>>>,
    fresh: Option<(u64, Vec<(NewTask, bool)>)>,
    holding: Vec<String>,
    arrange_retry: bool,
    pub open: bool,
    pub restore: Option<(bool, bool)>,
    saved_ui: String,
    saved_chat: ChatMark,
    pub chat_width: f32,
    pub shell_width: f32,
    pub chats_shown: bool,
    pub resizing: bool,
    pub window_bounds: [Option<[f32; 4]>; 2],
    pub window_panes: Option<String>,
    pub place: String,
    pub attached: Vec<(String, SharedString)>,
    pub attached_workspaces: Vec<(String, SharedString)>,
    pub attached_comments: Vec<(String, SharedString)>,
    pub files: Vec<AttachedFile>,
    left_carried: HashMap<String, Carried>,
    sending_files: Vec<String>,
    pub workspace: Option<String>,
    pub bot: Option<String>,
    pub(crate) worker: bool,
    pub(crate) guest: bool,
    unsaved: bool,
    picked: bool,
    effort_picked: bool,
    chat_ai: Option<Choice>,
    room: Option<u64>,
    apart: Option<follow::Apart>,
    alone: bool,
    errand: Option<malakt_ai::talk::Errand>,
    unwatched: bool,
    dismissed: Vec<String>,
    cursor_picked: std::collections::BTreeMap<String, String>,
    model_picked: Option<(Provider, String)>,
    custom_added: bool,
    fitting: Option<Fitting>,
    read_only: bool,
    routine: bool,
    from_phone: bool,
    phone_workspace: Option<Option<String>>,
    pub asked: HashMap<usize, SharedString>,
    asked_user: Option<String>,
    turn_user: TurnSaid,
    pub thread: Option<ThreadOf>,
    pub threads: Vec<ThreadInfo>,
    ask_unattended: bool,
    pub item_times: HashMap<usize, i64>,
    pub tool_spans: HashMap<usize, (i64, Option<i64>)>,
    pub busy_since: Option<i64>,
    pub streaming: Option<String>,
    pub reactions: HashMap<usize, Vec<Reaction>>,
    heard_later: Vec<HeardLater>,
    pub edited: HashSet<usize>,
    unread: HashSet<usize>,
    edits: Vec<Edit>,
    reaction_wait: Option<Task<()>>,
    check_in_timer: Option<Task<()>>,
    looked: malakt_core::routine::Looked,
    handing: std::collections::BTreeSet<(String, TaskEventKind)>,
    pub head_command: Arc<HeadFn>,
    pub(crate) coordinators: HashMap<Provider, String>,
    pub routing: Vec<SharedString>,
    rerouted: Vec<(SharedString, Moved)>,
    routing_seq: Vec<u64>,
    routing_items: Vec<Option<usize>>,
    sent_seq: u64,
    pub queued: Vec<Queued>,
    pub parallel: Vec<Parallel>,
    pub guests: Vec<Guest>,
    outside_seen: u64,
    asked_guests: Vec<EntityId>,
    moving: Vec<EntityId>,
    background: Vec<Conv>,
    front: Option<String>,
    results: Vec<(String, ThreadResult)>,
    pub threads_window: Option<crate::ipc::WinRef>,
    pub threads_show: Option<String>,
    pub threads_open: Option<String>,
    pub chats: Vec<ChatInfo>,
    pub chat_task: Option<(String, SharedString)>,
    legacy_chat: bool,
    pub(crate) locked_chat: Option<LockedChat>,
    auto_mark: Option<usize>,
    held_turns: Vec<Turn>,
    auto_kind: RunKind,
    auto_tasks: Vec<(String, SharedString)>,
    auto_shown: upkeep::Shown,
    auto_error: Option<SharedString>,
    auto_log: VecDeque<SharedString>,
    pub runs: Vec<Run>,
    runs_dirty: bool,
    remote: Option<String>,
    share_keys: Vec<String>,
    copied: mirror::Copied,
    _subscriptions: Vec<Subscription>,
}

macro_rules! glance {
    ($from:expr) => {
        Glance {
            items: &$from.items,
            busy: $from.busy,
            since: $from.busy_since,
            streaming: $from.streaming.as_ref(),
            cli_doing: $from
                .cli_doing
                .as_deref()
                .filter(|_| $from.running.is_some()),
            shelling: $from.running.is_some() && !$from.cli_thinking,
            agents: $from.agent_handles.iter().any(|h| !h.is_done()),
            job_title: $from.job_title.as_deref(),
            reactions: &$from.reactions,
            pending: $from.pending.as_ref(),
            conversation: &$from.conversation,
            unread: &$from.unread,
            queued: &$from.queued,
            routing: &$from.routing_items,
            routing_seq: &$from.routing_seq,
            item_times: &$from.item_times,
        }
    };
}

fn running_tool(items: &[Item]) -> Option<SharedString> {
    items.iter().rev().find_map(|item| match item {
        Item::Tool {
            summary,
            state: ToolState::Running,
            ..
        } => Some(summary.clone()),
        _ => None,
    })
}

pub(crate) struct Glance<'a> {
    pub items: &'a [Item],
    pub busy: bool,
    pub since: Option<i64>,
    pub streaming: Option<&'a String>,
    cli_doing: Option<&'a str>,
    shelling: bool,
    agents: bool,
    job_title: Option<&'a str>,
    reactions: &'a HashMap<usize, Vec<Reaction>>,
    pub pending: Option<&'a Pending>,
    conversation: &'a str,
    unread: &'a HashSet<usize>,
    queued: &'a [Queued],
    routing: &'a [Option<usize>],
    routing_seq: &'a [u64],
    item_times: &'a HashMap<usize, i64>,
}

impl<'a> Glance<'a> {
    pub fn doing(&self) -> String {
        let tool = running_tool(self.items).is_some();
        let writing = self.streaming.is_some();
        let doing =
            malakt_ai::doing::line(self.cli_doing, self.shelling, tool, self.agents, writing);
        malakt_ai::doing::titled(self.job_title, doing)
    }

    pub fn bot_reactions(&self, ix: usize) -> Vec<SharedString> {
        let list = self.reactions.get(&ix).into_iter().flatten();
        list.filter(|r| r.by_bot)
            .map(|r| r.emoji.clone().into())
            .collect()
    }

    fn of(session: &'a Session) -> Self {
        glance!(session)
    }

    fn behind(conv: &'a Conv) -> Self {
        glance!(conv)
    }

    pub fn running(&self) -> bool {
        self.busy || !self.queued.is_empty() || !self.routing.is_empty()
    }

    pub fn waits(&self) -> usize {
        self.queued.len() + self.routing.len()
    }

    pub fn files_alone(&self, ix: usize) -> bool {
        !matches!(self.items.get(ix + 1), Some(Item::User(_)))
            || self.item_times.contains_key(&(ix + 1))
    }

    pub fn waiting_at(&self, ix: usize, parallel: &[Parallel], cx: &App) -> Option<Waiting> {
        if self.unread.contains(&ix) {
            return Some(Waiting::Unread);
        }
        if self.routing.contains(&Some(ix)) {
            return Some(Waiting::Routing);
        }
        if let Some(at) = self
            .queued
            .iter()
            .position(|q| q.shown.is_some_and(|(_, last)| last == ix))
        {
            return Some(Waiting::Queued(at));
        }
        parallel
            .iter()
            .enumerate()
            .find(|(_, p)| {
                p.origin == self.conversation
                    && !(p.done && p.session.read(cx).thread.is_some())
                    && p.queued
                        .as_ref()
                        .and_then(|q| q.shown)
                        .is_some_and(|(_, last)| last == ix)
            })
            .map(|(at, p)| Waiting::Parallel {
                at,
                chat: p.session.read(cx).chat_id().to_owned(),
                title: p.title.clone(),
                done: p.done,
                movable: p.movable(),
            })
    }

    pub fn waiting_id(&self, ix: usize, parallel: &[Parallel], cx: &App) -> Option<u64> {
        match self.waiting_at(ix, parallel, cx)? {
            Waiting::Queued(at) => Some(self.queued[at].seq),
            Waiting::Parallel { at, .. } => parallel[at].queued.as_ref().map(|q| q.seq),
            Waiting::Routing => {
                let at = self.routing.iter().position(|row| *row == Some(ix))?;
                self.routing_seq.get(at).copied()
            }
            Waiting::Unread => None,
        }
    }

    pub fn waiting_row(&self, id: u64, parallel: &[Parallel], cx: &App) -> Option<usize> {
        let waiting = self.routing.iter().flatten().copied().chain(
            self.queued
                .iter()
                .chain(parallel.iter().filter_map(|p| p.queued.as_ref()))
                .filter_map(|q| q.shown.map(|(_, last)| last)),
        );
        let mut waiting = waiting;
        waiting.find(|&ix| self.waiting_id(ix, parallel, cx) == Some(id))
    }
}

struct Conv {
    turns: Vec<Turn>,
    pool_rules: String,
    context_used: Option<u64>,
    context_parts: Vec<u64>,
    squeezed: usize,
    items: Vec<Item>,
    item_times: HashMap<usize, i64>,
    tool_spans: HashMap<usize, (i64, Option<i64>)>,
    reactions: HashMap<usize, Vec<Reaction>>,
    heard_later: Vec<HeardLater>,
    edited: HashSet<usize>,
    unread: HashSet<usize>,
    edits: Vec<Edit>,
    asked: HashMap<usize, SharedString>,
    turn_user: TurnSaid,
    allowed: Vec<String>,
    lack_noticed: HashSet<Lack>,
    conversation: String,
    chat_task: Option<(String, SharedString)>,
    bot: Option<String>,
    busy: bool,
    busy_since: Option<i64>,
    streaming: Option<String>,
    pending: Option<Pending>,
    task: Option<Task<()>>,
    running: Option<shell::Handle>,
    cli_thinking: bool,
    cli_doing: Option<String>,
    job_title: Option<String>,
    agent_handles: Vec<shell::Handle>,
    agent_wait: AgentWait,
    own_command: bool,
    auto: bool,
    auto_mark: Option<usize>,
    held_turns: Vec<Turn>,
    auto_kind: RunKind,
    auto_tasks: Vec<(String, SharedString)>,
    auto_shown: upkeep::Shown,
    auto_error: Option<SharedString>,
    auto_log: VecDeque<SharedString>,
    arranging: Vec<String>,
    tracking: Vec<String>,
    queued: Vec<Queued>,
    routing: Vec<SharedString>,
    rerouted: Vec<(SharedString, Moved)>,
    routing_seq: Vec<u64>,
    routing_items: Vec<Option<usize>>,
    sending_files: Vec<String>,
    saved_chat: ChatMark,
    turn_shell: Shell,
    chat_ai: Option<Choice>,
    room: Option<u64>,
    apart: Option<follow::Apart>,
}

impl Conv {
    fn new(bot: Option<String>, turn_shell: Shell) -> Self {
        Self {
            turns: Vec::new(),
            pool_rules: String::new(),
            context_used: None,
            context_parts: Vec::new(),
            squeezed: 0,
            items: Vec::new(),
            item_times: HashMap::new(),
            tool_spans: HashMap::new(),
            reactions: HashMap::new(),
            heard_later: Vec::new(),
            edited: HashSet::new(),
            unread: HashSet::new(),
            edits: Vec::new(),
            asked: HashMap::new(),
            turn_user: TurnSaid::default(),
            allowed: Vec::new(),
            lack_noticed: HashSet::new(),
            conversation: malakt_core::new_id(),
            chat_task: None,
            bot,
            busy: false,
            busy_since: None,
            streaming: None,
            pending: None,
            task: None,
            running: None,
            cli_thinking: false,
            cli_doing: None,
            job_title: None,
            agent_handles: Vec::new(),
            agent_wait: AgentWait::new(),
            own_command: false,
            auto: false,
            auto_mark: None,
            held_turns: Vec::new(),
            auto_kind: RunKind::Arrange,
            auto_tasks: Vec::new(),
            auto_shown: upkeep::Shown::default(),
            auto_error: None,
            auto_log: VecDeque::new(),
            arranging: Vec::new(),
            tracking: Vec::new(),
            queued: Vec::new(),
            routing: Vec::new(),
            rerouted: Vec::new(),
            routing_seq: Vec::new(),
            routing_items: Vec::new(),
            sending_files: Vec::new(),
            saved_chat: (0, 0, String::new(), None),
            turn_shell,
            chat_ai: None,
            room: None,
            apart: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum HeardLater {
    Reaction { at: usize, emoji: String },
    Note(String),
}

#[derive(Debug)]
struct Gone;

struct EndsWhenDropped(shell::Handle);

impl Drop for EndsWhenDropped {
    fn drop(&mut self) {
        if !self.0.is_done() {
            let _ = self.0.kill();
        }
    }
}

#[derive(Clone)]
struct Live {
    session: WeakEntity<Session>,
    conv: Option<String>,
    anywhere: bool,
    beside: bool,
}

impl Live {
    fn at(session: WeakEntity<Session>, conv: String) -> Self {
        Self {
            session,
            conv: Some(conv),
            anywhere: false,
            beside: false,
        }
    }

    fn anywhere(root: WeakEntity<Session>, conv: String) -> Self {
        Self {
            anywhere: true,
            ..Self::at(root, conv)
        }
    }

    fn front(session: WeakEntity<Session>) -> Self {
        Self {
            session,
            conv: None,
            anywhere: false,
            beside: false,
        }
    }

    fn beside(self) -> Self {
        Self {
            beside: true,
            ..self
        }
    }

    fn reach<R>(
        &self,
        cx: &mut AsyncApp,
        settle: bool,
        f: impl FnOnce(&mut Session, &mut Context<Session>) -> R,
    ) -> Result<R, Gone> {
        let held = match &self.conv {
            Some(id) if self.anywhere => self.session.update(cx, |s, cx| s.holder(id, cx)),
            _ => Ok(None),
        };
        let held = held.ok().flatten().map(|held| held.downgrade());
        let session = held.as_ref().unwrap_or(&self.session);
        let found = session.update(cx, |s, cx| match &self.conv {
            Some(id) => s.in_conv(id, settle, cx, f),
            None => Some(f(s, cx)),
        });
        match found {
            Ok(Some(result)) => Ok(result),
            _ => Err(Gone),
        }
    }

    fn update<R>(
        &self,
        cx: &mut AsyncApp,
        f: impl FnOnce(&mut Session, &mut Context<Session>) -> R,
    ) -> Result<R, Gone> {
        self.reach(cx, true, f)
    }

    fn read_with<R>(
        &self,
        cx: &mut AsyncApp,
        f: impl FnOnce(&Session, &App) -> R,
    ) -> Result<R, Gone> {
        self.reach(cx, false, |s, cx| f(s, cx))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct LockedChat {
    id: String,
    task: Option<(String, SharedString)>,
    fresh: String,
}

pub struct SharedSession(pub Entity<Session>);

impl Global for SharedSession {}

#[derive(Default)]
struct LoadedFiles(HashMap<u64, Result<FilePart, String>>);

impl Global for LoadedFiles {}

fn next_file() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

fn deliver_file(
    asker: &WeakEntity<Session>,
    id: u64,
    result: Result<FilePart, String>,
    cx: &mut App,
) {
    let light = result.clone().map(|part| FilePart {
        data: None,
        text: None,
        ..part
    });
    cx.default_global::<LoadedFiles>().0.insert(id, light);
    let root = shared(cx);
    let mut holders: Vec<Entity<Session>> = Vec::new();
    holders.extend(asker.upgrade());
    holders.extend(root.read(cx).guests.iter().map(|g| g.session.clone()));
    holders.push(root);
    let mut told = HashSet::new();
    for holder in holders {
        if told.insert(holder.entity_id()) {
            holder.update(cx, |s, cx| s.file_loaded(id, &result, cx));
        }
    }
}

const CHATGPT_SPLIT_SETTING: &str = "ai.chatgpt_split";

pub fn split_chatgpt(store: &mut malakt_core::Store, keys: &dyn KeyStore) -> Result<(), String> {
    let text = |e: malakt_core::Error| e.to_string();
    if store
        .setting(CHATGPT_SPLIT_SETTING)
        .map_err(text)?
        .is_some()
    {
        return Ok(());
    }
    let signed_in = match chatgpt::Account::load(keys) {
        Ok(account) => account.is_some_and(|account| account.signed_in()),
        Err(_) => return Ok(()),
    };
    if signed_in {
        let (api, plan) = (Provider::OpenAi.as_str(), Provider::ChatGpt.as_str());
        if store.setting(seat::PROVIDER).map_err(text)?.as_deref() == Some(api) {
            store
                .set_setting(seat::PROVIDER, Some(plan))
                .map_err(text)?;
        }
        for (from, to) in [
            (
                seat::model_key(Provider::OpenAi),
                seat::model_key(Provider::ChatGpt),
            ),
            (
                coordinator_key(Provider::OpenAi),
                coordinator_key(Provider::ChatGpt),
            ),
        ] {
            if let Some(value) = store.setting(&from).map_err(text)? {
                store.set_setting(&to, Some(&value)).map_err(text)?;
            }
        }
        let chats = store.setting_keys(&chat_key("*")).map_err(text)?;
        let mut change = |key: &str, edit: &dyn Fn(&mut Value) -> bool| -> Result<(), String> {
            let Some(saved) = store.setting(key).map_err(text)? else {
                return Ok(());
            };
            let Ok(mut value) = serde_json::from_str::<Value>(&saved) else {
                return Ok(());
            };
            if edit(&mut value) {
                store
                    .set_setting(key, Some(&value.to_string()))
                    .map_err(text)?;
            }
            Ok(())
        };
        let plan_choice = |choice: &mut Value| {
            let api_choice = choice["provider"] == api;
            if api_choice {
                choice["provider"] = plan.into();
            }
            api_choice
        };
        change(seat::EFFORTS, &|value| {
            let Some(map) = value.as_object_mut() else {
                return false;
            };
            let copies: Vec<(String, Value)> = map
                .iter()
                .filter_map(|(k, v)| {
                    let model = k.strip_prefix(&format!("{api}:"))?;
                    Some((format!("{plan}:{model}"), v.clone()))
                })
                .collect();
            let changed = !copies.is_empty();
            map.extend(copies);
            changed
        })?;
        change(seat::LISTED, &|value| {
            let Some(map) = value.as_object_mut() else {
                return false;
            };
            match map.remove(api) {
                Some(listed) => {
                    map.insert(plan.to_owned(), listed);
                    true
                }
                None => false,
            }
        })?;
        for key in [seat::BOTS, seat::ROUTINES] {
            change(key, &|value| {
                let mut changed = false;
                for choice in value
                    .as_object_mut()
                    .into_iter()
                    .flat_map(|m| m.values_mut())
                {
                    changed |= plan_choice(choice);
                }
                changed
            })?;
        }
        for key in chats.iter().map(String::as_str).chain([CHAT_SETTING]) {
            change(key, &|chat| plan_choice(&mut chat["ai"]))?;
        }
    }
    store
        .set_setting(CHATGPT_SPLIT_SETTING, Some("1"))
        .map_err(text)
}

pub fn init(config: AiConfig, cx: &mut App) {
    cx.set_global(agents::Agents::default());
    let db = db::shared(cx);
    let split = if crate::ipc::is_child(cx) {
        Ok(())
    } else {
        db.update(cx, |db, _| split_chatgpt(&mut db.store, &*config.keys))
    };
    let session = cx.new(|cx| Session::new(db.clone(), config, cx));
    if let Err(e) = split {
        session.update(cx, |s, _| {
            s.error = Some(say!("ChatGPT の設定を分けられませんでした: {e}", e).into())
        });
    }
    mirror::share(&session, mirror::ROOT.to_owned(), cx);
    mirror::forget_child_windows(&session, cx);
    cx.set_global(SharedSession(session.clone()));
    if !crate::ipc::is_child(cx) {
        follow::serve(&session, cx);
    }
    let was = std::cell::Cell::new(db.read(cx).unlocked);
    cx.observe(&db, move |db, cx| {
        let unlocked = db.read(cx).unlocked;
        if was.replace(unlocked) != unlocked {
            follow_lock(unlocked, cx);
        }
    })
    .detach();
}

pub fn follow_lock(unlocked: bool, cx: &mut App) {
    let root = shared(cx);
    root.update(cx, |s, cx| {
        if unlocked {
            s.read_again_after_unlock(cx);
        } else {
            s.forget_while_locked(cx);
        }
    });
}

fn same_source(a: Provider, b: Provider) -> bool {
    let target = |p: Provider| p.compat().map(|c| (c.base, c.shape));
    a == b && target(a) == target(b)
}

pub(crate) fn want_expects(cx: &mut App) {
    crate::db::shared(cx).update(cx, |db, cx| {
        if matches!(db.store.want_expects(), Ok(true)) {
            cx.notify();
        }
    });
}

pub fn shared(cx: &App) -> Entity<Session> {
    cx.global::<SharedSession>().0.clone()
}

pub fn shell_owner(cx: &App) -> Entity<Session> {
    let shared = shared(cx);
    let s = shared.read(cx);
    let Some(key) = s.shell_of.as_deref() else {
        return shared;
    };
    s.guests
        .iter()
        .map(|guest| &guest.session)
        .chain(s.parallel.iter().map(|p| &p.session))
        .find(|worker| worker.read(cx).shell_key().as_deref() == Some(key))
        .cloned()
        .unwrap_or(shared)
}

pub fn kill_all(cx: &mut App) {
    if let Some(shared) = cx.try_global::<SharedSession>() {
        shared.0.clone().update(cx, |session, cx| {
            session.kill_command();
            session.kill_agents();
            let mut failed: Vec<String> = Vec::new();
            for conv in &mut session.background {
                let handles = conv.running.take().into_iter();
                for handle in handles.chain(std::mem::take(&mut conv.agent_handles)) {
                    if let Err(e) = handle.kill() {
                        failed.push(e.to_string());
                    }
                }
                conv.agent_wait.clear();
            }
            if !failed.is_empty() {
                session.error = Some(
                    say!(
                        "裏で動いている会話のコマンドを強制終了できませんでした: {failed}",
                        failed = failed.join(say!("、"))
                    )
                    .into(),
                );
            }
            for parallel in &session.parallel {
                parallel.session.update(cx, |worker, _| {
                    worker.kill_command();
                    worker.kill_agents();
                });
            }
            for guest in &session.guests {
                guest.session.update(cx, |guest, _| {
                    guest.kill_command();
                    guest.kill_agents();
                });
            }
        });
    }
}

pub fn flush(cx: &mut App) {
    if let Some(shared) = cx.try_global::<SharedSession>() {
        shared
            .0
            .clone()
            .update(cx, |session, cx| session.persist(cx));
    }
}

type ChatMark = (usize, usize, String, Option<Choice>);

impl Session {
    pub(crate) fn key_config(&self) -> (Arc<dyn KeyStore>, Arc<EnvFn>) {
        (self.config.keys.clone(), self.config.env.clone())
    }

    pub(crate) fn sdk(&self) -> Arc<dyn cursor_sdk::Node> {
        self.config.sdk.clone()
    }

    pub(crate) fn agent_search(&self) -> Arc<AgentsFn> {
        self.config.agents.clone()
    }

    pub(crate) fn key_store(&self) -> Arc<dyn KeyStore> {
        self.config.keys.clone()
    }

    fn new(db: Entity<Db>, config: AiConfig, cx: &mut Context<Self>) -> Self {
        Self::create(db, config, false, cx)
    }

    fn create(db: Entity<Db>, config: AiConfig, worker: bool, cx: &mut Context<Self>) -> Self {
        let mut error: Option<SharedString> = None;
        let watch;
        let auto_run;
        let ui: SavedUi;
        let chat: Option<Value>;
        let chats: Vec<ChatInfo>;
        let mut threads: Vec<ThreadInfo> = Vec::new();
        let mut model_names = HashMap::new();
        let current: Option<String>;
        let bot;
        let mut legacy_chat = false;
        let mut runs = Vec::new();
        let arrange;
        let track;
        let browser_links;
        let mut threads_error: Option<SharedString> = None;
        let loaded = Seats::load(&db.read(cx).store);
        let seats = loaded.seats;
        let coordinators = {
            let store = &db.read(cx).store;
            let mut read = |key: &str| match store.setting(key) {
                Ok(value) => value,
                Err(e) => {
                    error = Some(say!("AI の設定を読めませんでした: {e}", e).into());
                    None
                }
            };
            let coordinators = seats
                .providers()
                .into_iter()
                .filter_map(|p| {
                    read(&coordinator_key(p))
                        .or_else(|| {
                            let former =
                                (p.as_str() == malakt_ai::provider::UNIFIED).then_some(format!(
                                    "ai.coordinator.{}",
                                    malakt_ai::provider::FORMER_GROK_BUILD
                                ))?;
                            read(&former)
                        })
                        .filter(|m| !m.is_empty())
                        .map(|m| (p, m))
                })
                .collect();
            ui = read(UI_SETTING)
                .and_then(|v| serde_json::from_str::<Value>(&v).ok())
                .map(|v| SavedUi {
                    open: v["open"].as_bool().unwrap_or(false),
                    chat_window: v["chat"] == "window",
                    shell: match (v["v"].as_u64(), v["shell"].as_str()) {
                        (None, Some("window")) => "window".to_owned(),
                        (None, _) => "closed".to_owned(),
                        (Some(_), shell) => shell.unwrap_or("closed").to_owned(),
                    },
                    chat_width: v["cw"].as_f64().map(|w| w as f32),
                    shell_width: v["sw"].as_f64().map(|w| w as f32),
                    chats_hidden: v["chats_hidden"].as_bool().unwrap_or(false),
                    bounds: [
                        saved_bounds(&v["chat_bounds"]),
                        saved_bounds(&v["shell_bounds"]),
                    ],
                    panes: v["panes"].as_str().map(str::to_owned),
                })
                .unwrap_or_default();
            bot = read(BOT_SETTING).filter(|b| !b.is_empty());
            if let Some(names) =
                read(MODEL_NAMES_SETTING).and_then(|v| serde_json::from_str(&v).ok())
            {
                model_names = names;
            }
            match chats::threads(store) {
                Ok(list) => threads = list,
                Err(e) => {
                    threads_error = Some(say!("スレッドの一覧を読めませんでした: {e}", e).into())
                }
            }
            let index = chats::index(store).unwrap_or_default();
            current = index.current;
            chats = index.chats.into_iter().map(ChatInfo::from).collect();
            let saved = match &current {
                Some(id) => read(&chat_key(id)),
                None => {
                    let old = read(CHAT_SETTING);
                    legacy_chat = old.is_some();
                    old
                }
            };
            chat = saved.and_then(|v| serde_json::from_str::<Value>(&v).ok());
            for v in read(RUNS_SETTING)
                .and_then(|v| serde_json::from_str::<Value>(&v).ok())
                .as_ref()
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                runs.push(Run {
                    id: v["id"].as_str().unwrap_or_default().to_owned(),
                    kind: match v["kind"].as_str() {
                        Some("track") => RunKind::Track,
                        Some("watch") => RunKind::Watch,
                        Some("repeat") => RunKind::Repeat,
                        Some("catch") => RunKind::Catch,
                        _ => RunKind::Arrange,
                    },
                    tasks: v["tasks"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|t| {
                            (
                                t["id"].as_str().unwrap_or_default().to_owned(),
                                t["title"].as_str().unwrap_or_default().to_owned().into(),
                            )
                        })
                        .collect(),
                    at: v["at"].as_i64().unwrap_or(0),
                    error: v["error"].as_str().map(|e| e.to_owned().into()),
                    detail: v["detail"].as_str().unwrap_or_default().to_owned().into(),
                    seen: v["seen"].as_bool().unwrap_or(true),
                    items: v["items"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(item_from)
                        .collect(),
                });
            }
            let switched = |row: settings::Switch| row.read(store).unwrap_or(row.standard);
            auto_run = switched(settings::AUTO_RUN);
            arrange = switched(settings::ARRANGE);
            track = switched(settings::TRACK);
            browser_links = switched(settings::BROWSER_LINKS);
            watch = Watch::read(store, true).unwrap_or_default();
            coordinators
        };
        if threads_error.is_some() {
            error = threads_error;
        }
        if let Some(e) = loaded.error {
            error = Some(e.into());
        }
        let local_url = db
            .read(cx)
            .store
            .setting(LOCAL_URL_SETTING)
            .unwrap_or_else(|e| {
                error = Some(say!("AI の設定を読めませんでした: {e}", e).into());
                None
            })
            .unwrap_or_default();
        let provider = seats
            .provider_named(&seats.last.provider)
            .unwrap_or(Provider::Claude);
        let effort = seats.last.effort;
        let mut this = Self {
            db,
            config,
            seats,
            provider,
            effort,
            agent_profile: None,
            sides: side::Sides::new(),
            key: KeyState::Unknown,
            chatgpt: ChatGptSignIn::Idle,
            chatgpt_error: None,
            grok: ChatGptSignIn::Idle,
            grok_error: None,
            github: GithubAccount::Unknown,
            github_read: 0,
            github_known: 0,
            listed: Vec::new(),
            listed_fresh: false,
            models_wanted: false,
            catalog_fresh: false,
            models_fetching: None,
            agents_news: agents::News::default(),
            lists: loaded.lists,
            listed_saves: 0,
            model_names,
            catalog: None,
            local_url,
            local_found: Vec::new(),
            local_server: None,
            local_searching: false,
            signed_out: Vec::new(),
            local_error: None,
            local_search: 0,
            local_lacks: HashMap::new(),
            lack_noticed: HashSet::new(),
            turns: Vec::new(),
            pool_rules: String::new(),
            context_used: None,
            context_parts: Vec::new(),
            squeezed: 0,
            items: Vec::new(),
            busy: false,
            pending: None,
            shell: Vec::new(),
            shell_rev: 0,
            shell_dropped: 0,
            shell_json: Default::default(),
            shell_sent: Default::default(),
            ansi: ansi::State::default(),
            cwd: dirs::home_dir()
                .or_else(|| std::env::current_dir().ok())
                .unwrap_or_else(|| ".".into()),
            history: Vec::new(),
            running: None,
            cli_thinking: false,
            cli_doing: None,
            job_title: None,
            agent_handles: Vec::new(),
            agent_wait: AgentWait::new(),
            desk: None,
            own_command: false,
            allowed: Vec::new(),
            turn_shell: Shell::standard(),
            agent_program: None,
            auto_run,
            to_type: None,
            chat_window: None,
            shell_place: if ui.shell == "docked" {
                ShellPlace::Docked
            } else {
                ShellPlace::Closed
            },
            shell_of: None,
            shell_views: Vec::new(),
            conversation: malakt_core::new_id(),
            task: None,
            error,
            watch,
            watch_status: None,
            watch_timer: None,
            watch_epoch: (unix_now(), cx.background_executor().now()),
            auto: false,
            arrange,
            arranging: Vec::new(),
            arrange_notes: HashMap::new(),
            track,
            browser_links,
            tracking: Vec::new(),
            track_notes: HashMap::new(),
            tracked: HashMap::new(),
            track_waiting: Vec::new(),
            comment_mark: None,
            call_mark: None,
            import_seen: Vec::new(),
            track_timer: None,
            track_retry: false,
            auto_key: None,
            auto_key_reading: None,
            known: None,
            fresh: None,
            holding: Vec::new(),
            arrange_retry: false,
            open: ui.open,
            restore: (ui.open || ui.shell == "window")
                .then_some((ui.open && ui.chat_window, ui.shell == "window")),
            saved_ui: String::new(),
            saved_chat: (0, 0, String::new(), None),
            chat_width: ui
                .chat_width
                .unwrap_or(CHAT_WIDTH)
                .clamp(CHAT_MIN_WIDTH, PANE_MAX_WIDTH),
            shell_width: ui
                .shell_width
                .unwrap_or(SHELL_WIDTH)
                .clamp(SHELL_MIN_WIDTH, PANE_MAX_WIDTH),
            chats_shown: !ui.chats_hidden,
            resizing: false,
            window_bounds: ui.bounds,
            window_panes: ui.panes,
            place: String::new(),
            attached: Vec::new(),
            attached_workspaces: Vec::new(),
            attached_comments: Vec::new(),
            files: Vec::new(),
            left_carried: HashMap::new(),
            sending_files: Vec::new(),
            workspace: None,
            bot,
            worker,
            guest: false,
            unsaved: false,
            picked: false,
            effort_picked: false,
            chat_ai: None,
            room: None,
            apart: None,
            alone: false,
            errand: None,
            unwatched: false,
            dismissed: Vec::new(),
            cursor_picked: Default::default(),
            model_picked: None,
            custom_added: false,
            fitting: None,
            read_only: false,
            routine: false,
            from_phone: false,
            phone_workspace: None,
            asked: HashMap::new(),
            asked_user: None,
            turn_user: TurnSaid::default(),
            thread: None,
            threads,
            ask_unattended: false,
            item_times: HashMap::new(),
            tool_spans: HashMap::new(),
            busy_since: None,
            streaming: None,
            reactions: HashMap::new(),
            heard_later: Vec::new(),
            edited: HashSet::new(),
            unread: HashSet::new(),
            edits: Vec::new(),
            reaction_wait: None,
            check_in_timer: None,
            looked: Default::default(),
            handing: Default::default(),
            head_command: Arc::new(watch::head_command),
            coordinators,
            routing: Vec::new(),
            rerouted: Vec::new(),
            routing_seq: Vec::new(),
            routing_items: Vec::new(),
            sent_seq: 0,
            queued: Vec::new(),
            parallel: Vec::new(),
            guests: Vec::new(),
            outside_seen: 0,
            asked_guests: Vec::new(),
            moving: Vec::new(),
            background: Vec::new(),
            front: None,
            results: Vec::new(),
            threads_window: None,
            threads_show: None,
            threads_open: None,
            chats,
            chat_task: None,
            legacy_chat,
            locked_chat: None,
            auto_mark: None,
            held_turns: Vec::new(),
            auto_kind: RunKind::Arrange,
            auto_tasks: Vec::new(),
            auto_shown: upkeep::Shown::default(),
            auto_error: None,
            auto_log: VecDeque::new(),
            runs,
            runs_dirty: false,
            remote: None,
            share_keys: Vec::new(),
            copied: mirror::Copied::default(),
            _subscriptions: Vec::new(),
        };
        this.restore_listed(cx);
        if worker {
            return this;
        }
        if loaded.legacy_effort {
            let moved = this.with_seats(cx, |seats, store| seats.move_legacy_effort(store));
            if let Err(e) = moved {
                this.error = Some(e.into());
            }
        }
        this._subscriptions = vec![
            cx.observe(&this.db.clone(), |this, _, cx| {
                this.follow_phone_talks(cx);
                if this.bot.is_none() && !this.busy {
                    this.follow_bot(cx);
                }
                this.tasks_changed(cx);
                this.comments_changed(cx);
                this.comment_calls(cx);
                this.repeat_jobs(cx);
                this.catch_jobs(cx);
                this.advise_routines(cx);
            }),
            cx.observe_self(|this, cx| this.persist(cx)),
            cx.observe_self(|this, cx| {
                if this.arrange_retry {
                    this.arrange_retry = false;
                    this.tasks_changed(cx);
                }
            }),
            cx.observe_self(|this, cx| {
                this.answer_edits(cx);
                this.send_next_queued(cx);
            }),
            cx.observe_self(|this, cx| this.deliver_results(cx)),
            cx.observe_self(|this, cx| this.sync_guests(cx)),
            cx.observe_self(|this, cx| {
                if this.track_retry {
                    this.track_retry = false;
                    this.track_flush(cx);
                }
            }),
            cx.observe_self(|this, cx| this.repeat_jobs(cx)),
            cx.observe_self(|this, cx| this.catch_jobs(cx)),
        ];
        if let Some(chat) = chat {
            this.load_chat(&chat);
        }
        if let Some(id) = current {
            this.conversation = id;
        }
        this.bot_choice_for_old_chat(cx);
        this.follow_bot(cx);
        this.chat_task = this.linked_task();
        this.know_talks(cx);
        this.saved_ui = this.ui_json();
        if !this.legacy_chat {
            this.saved_chat = this.chat_mark();
        }
        this.restart_watch(cx);
        this.start_check_ins(cx);
        this.tasks_changed(cx);
        this.comments_changed(cx);
        this.comment_calls(cx);
        this
    }

    pub fn set_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SetOpen { open }) {
            return;
        }
        if self.open != open {
            self.open = open;
            cx.notify();
        }
    }

    pub fn set_widths(&mut self, chat: f32, shell: f32, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SetWidths { chat, shell }) {
            return;
        }
        let chat = chat.clamp(CHAT_MIN_WIDTH, PANE_MAX_WIDTH).round();
        let shell = shell.clamp(SHELL_MIN_WIDTH, PANE_MAX_WIDTH).round();
        if (chat, shell) != (self.chat_width, self.shell_width) {
            self.chat_width = chat;
            self.shell_width = shell;
            cx.notify();
        }
    }

    pub fn set_chats_shown(&mut self, shown: bool, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SetChatsShown { shown }) {
            return;
        }
        if self.chats_shown != shown {
            self.chats_shown = shown;
            cx.notify();
        }
    }

    fn ui_json(&self) -> String {
        serde_json::json!({
            "v": UI_VERSION,
            "open": self.open || self.chat_window.is_some(),
            "chat": if self.chat_window.is_some() { "window" } else { "docked" },
            "shell": match self.shell_place {
                ShellPlace::Closed | ShellPlace::Pane(_) => "closed",
                ShellPlace::Docked => "docked",
                ShellPlace::Window(_) => "window",
            },
            "cw": self.chat_width,
            "sw": self.shell_width,
            "chats_hidden": !self.chats_shown,
            "chat_bounds": self.window_bounds[0],
            "shell_bounds": self.window_bounds[1],
            "panes": self.window_panes,
        })
        .to_string()
    }

    fn chat_mark(&self) -> ChatMark {
        (
            self.items.len(),
            self.turns.len(),
            self.conversation.clone(),
            self.own_choice(),
        )
    }

    pub fn own_choice(&self) -> Option<Choice> {
        if self.items.is_empty() || self.front.is_some() {
            self.chat_ai.clone()
        } else {
            Some(self.choice())
        }
    }

    fn follow_chat_ai(&mut self, cx: &mut Context<Self>) {
        if let Some(choice) = self.chat_ai.clone() {
            self.apply(&choice, cx);
        }
    }

    fn persist(&mut self, cx: &mut Context<Self>) {
        let unlocked = self.db.read(cx).unlocked;
        if unlocked && self.restore.is_none() && !self.resizing {
            let ui = self.ui_json();
            let error = self.error.clone();
            if ui != self.saved_ui && self.save_setting(UI_SETTING, &ui, cx) {
                self.saved_ui = ui;
                self.error = error;
            }
        }
        let mark = self.chat_mark();
        if !self.busy && self.room.is_none() && mark != self.saved_chat && self.save_chat(cx) {
            self.saved_chat = mark;
        }
        if self.runs_dirty {
            let runs: Vec<Value> = self
                .runs
                .iter()
                .map(|run| {
                    serde_json::json!({
                        "id": run.id,
                        "kind": run.kind.as_str(),
                        "tasks": run.tasks.iter().map(|(id, title)| {
                            serde_json::json!({"id": id, "title": title})
                        }).collect::<Vec<_>>(),
                        "at": run.at,
                        "error": run.error,
                        "detail": run.detail,
                        "seen": run.seen,
                        "items": run.items.iter().map(item_json).collect::<Vec<_>>(),
                    })
                })
                .collect();
            if self.save_setting(RUNS_SETTING, &Value::Array(runs).to_string(), cx) {
                self.runs_dirty = false;
            }
        }
    }

    fn linked_task(&self) -> Option<(String, SharedString)> {
        let info = self.chats.iter().find(|c| c.id == self.conversation)?;
        Some((info.task.clone()?, info.title.clone()))
    }

    fn remove_setting(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let result = self.db.update(cx, |db, _| db.store.set_setting(key, None));
        match result {
            Ok(()) => true,
            Err(e) => {
                self.error = Some(say!("AI の会話を消せませんでした: {e}", e).into());
                cx.notify();
                false
            }
        }
    }

    fn save_index(&mut self, cx: &mut Context<Self>) -> bool {
        if self.worker {
            return true;
        }
        let current = self
            .front
            .as_deref()
            .or(self.locked_chat.as_ref().map(|locked| locked.id.as_str()))
            .unwrap_or(&self.conversation);
        let index = chats::Index {
            current: Some(current.to_owned()),
            chats: self.chats.iter().map(chats::Row::from).collect(),
        };
        if !self.db.read(cx).at_phone() {
            return self.keep(cx, |store| chats::save_index(store, &index));
        }
        self.save_index_at_phone(&index, cx)
    }

    fn chat_title(&self) -> SharedString {
        match &self.chat_task {
            Some((_, title)) => title.clone(),
            None => chats::title(self.items.iter().map(item_json)).into(),
        }
    }

    fn save_chat(&mut self, cx: &mut Context<Self>) -> bool {
        if self.worker {
            self.unsaved = true;
            return true;
        }
        if self.items.is_empty() {
            return self.save_index(cx);
        }
        let id = self.conversation.clone();
        let chat = self.chat_json();
        if !self.save_talk(&id, &chat, cx) {
            return false;
        }
        self.reread_room(&id, cx);
        let title = self.chat_title();
        let comment = self.comment_of(&id);
        self.chats.retain(|c| c.id != id);
        self.chats.insert(
            0,
            ChatInfo {
                id,
                title,
                task: self.chat_task.as_ref().map(|(id, _)| id.clone()),
                bot: self.bot.clone(),
                comment,
                updated: malakt_core::now_ms(),
                preview: chat_preview(&self.items),
            },
        );
        if self.legacy_chat && self.remove_setting(CHAT_SETTING, cx) {
            self.legacy_chat = false;
        }
        self.save_index(cx)
    }

    pub fn coordinator_set(&self) -> bool {
        self.coordinators.contains_key(&self.provider)
    }

    pub fn coordinator_model(&self) -> String {
        self.coordinators
            .get(&self.provider)
            .cloned()
            .unwrap_or_else(|| self.model().to_owned())
    }

    pub fn set_coordinator(&mut self, model: Option<&str>, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SetCoordinator {
            model: model.map(str::to_owned),
        }) {
            return;
        }
        self.keep_coordinator(self.provider, model, cx);
    }

    pub(crate) fn keep_coordinator(
        &mut self,
        provider: Provider,
        model: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let key = coordinator_key(provider);
        if !self.save_setting(&key, model.unwrap_or_default(), cx) {
            return;
        }
        match model {
            Some(model) => self.coordinators.insert(provider, model.to_owned()),
            None => self.coordinators.remove(&provider),
        };
        cx.notify();
    }

    async fn coordinator_key(
        config: &AiConfig,
        provider: Provider,
        cx: &mut AsyncApp,
    ) -> Result<String, String> {
        let config = config.clone();
        let found = cx
            .background_executor()
            .spawn(async move { keys::lookup(&*config.keys, provider, |n| (config.env)(n)) })
            .await?;
        let (key, _) = found.ok_or(say!("API キーが設定されていません"))?;
        Ok(key)
    }

    fn send_next_queued(&mut self, cx: &mut Context<Self>) -> bool {
        if self.busy || self.room.is_some() || self.queued.is_empty() {
            return false;
        }
        self.uses_room(cx) && self.carry_into_room(cx)
    }

    pub fn working_bots(&self, cx: &App) -> Vec<Option<String>> {
        let front = self.busy.then(|| self.bot.clone().filter(|_| !self.auto));
        let behind = self
            .background
            .iter()
            .filter(|conv| conv.busy)
            .map(|conv| conv.bot.clone().filter(|_| conv.auto_mark.is_none()));
        let parallel = self
            .parallel
            .iter()
            .filter(|p| !p.done)
            .map(|p| p.session.read(cx))
            .filter(|p| p.busy)
            .map(|p| p.bot.clone());
        let panes = self
            .guests
            .iter()
            .map(|g| g.session.read(cx))
            .filter(|g| g.busy)
            .map(|g| g.bot.clone());
        front
            .into_iter()
            .chain(behind)
            .chain(parallel)
            .chain(panes)
            .collect()
    }

    fn holds_work(&self) -> bool {
        self.busy
            || self.pending.is_some()
            || !self.queued.is_empty()
            || !self.routing.is_empty()
            || !self.arranging.is_empty()
            || !self.tracking.is_empty()
            || self.running.is_some()
            || self.agent_handles.iter().any(|h| !h.is_done())
    }

    pub fn busy_anywhere(&self, cx: &App) -> bool {
        self.holds_work()
            || self.background.iter().any(|conv| {
                conv.busy
                    || conv.pending.is_some()
                    || !conv.queued.is_empty()
                    || !conv.routing.is_empty()
                    || conv.running.is_some()
                    || conv.agent_handles.iter().any(|h| !h.is_done())
            })
            || self.parallel.iter().any(|p| !p.done)
            || self.guests.iter().any(|g| g.session.read(cx).holds_work())
            || follow::works(cx)()
    }

    pub fn lit_bots(&self, bots: &[AiBot], main: Option<&str>, cx: &App) -> HashSet<String> {
        self.working_bots(cx)
            .into_iter()
            .filter_map(|bot| {
                bot.filter(|id| bots.iter().any(|b| b.id == *id))
                    .or_else(|| main.map(str::to_owned))
            })
            .collect()
    }

    pub fn talking(&self) -> bool {
        self.busy && !self.auto
    }

    pub fn running_parallel(&self) -> usize {
        self.parallel.iter().filter(|p| !p.done).count()
    }

    pub fn can_parallel(&self) -> bool {
        !self.worker || self.guest
    }

    pub fn queued_to_parallel(&mut self, id: u64, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::QueuedToParallel { id }) {
            return;
        }
        if !self.can_parallel() {
            return;
        }
        self.wait_in_room(id, WaitingAct::Parallel, cx);
    }

    pub fn parallel_to_queued(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::ParallelToQueued { ix }) {
            return;
        }
        let origin = self.parallel.get(ix).map(|p| p.origin.clone());
        self.branch_back(ix, cx);
        if let Some(origin) = origin {
            self.follow_room(&origin, cx);
        }
    }

    fn parallel_back(&mut self, ix: usize, cx: &mut Context<Self>) {
        if !self.guest {
            self.parallel_to_queued(ix, cx);
            return;
        }
        shared(cx).update(cx, |root, cx| root.branch_back(ix, cx));
    }

    fn start_errand(
        &mut self,
        queued: &Queued,
        (bot, name): (&str, &str),
        after: After,
        choice: Option<Choice>,
        cx: &mut Context<Self>,
    ) -> bool {
        let worker = self.new_worker(Some(bot.to_owned()), cx);
        if let Some(choice) = choice {
            worker.update(cx, |w, cx| w.apply(&choice, cx));
        }
        let title = format!("{name}: {}", after.title());
        let sent = worker.update(cx, |w, cx| {
            match &after {
                After::CheckIn(_) => w.read_only = true,
                After::Routine { workspace, .. } => {
                    w.routine = true;
                    w.workspace.clone_from(workspace);
                }
                After::Comment(call) => w.workspace.clone_from(&call.workspace),
            }
            w.alone = true;
            w.send_errand(queued, &after, &title, cx)
        });
        if !sent {
            let why = worker.read(cx).error.clone();
            self.error = Some(
                say!(
                    "「{text}」を並列で送れませんでした{why}",
                    text = clip_chars(&queued.text, 20),
                    why = why.map(|e| format!(": {e}")).unwrap_or_default()
                )
                .into(),
            );
            return false;
        }
        let watch = cx.observe(&worker, |this, worker, cx| {
            this.parallel_changed(&worker, cx)
        });
        self.parallel.push(Parallel {
            session: worker,
            title: title.into(),
            done: false,
            error: None,
            origin: self.conversation.clone(),
            delivered: false,
            started: malakt_core::now_ms(),
            ended: None,
            queued: None,
            after: Some(after),
            branched: false,
            asking: Vec::new(),
            asking_watch: Vec::new(),
            asked_by: None,
            _watch: watch,
        });
        true
    }

    fn send_errand(
        &mut self,
        queued: &Queued,
        after: &After,
        title: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        self.attached.clone_from(&queued.attached);
        self.attached_workspaces
            .clone_from(&queued.attached_workspaces);
        self.attached_comments.clone_from(&queued.attached_comments);
        self.files.clone_from(&queued.files);
        self.errand = Some(after.errand(title));
        self.unwatched = matches!(after, After::CheckIn(_) | After::Routine { .. });
        let sent = self.send_queued(queued, cx);
        self.errand = None;
        self.unwatched = false;
        sent
    }

    fn new_worker(&mut self, bot: Option<String>, cx: &mut Context<Self>) -> Entity<Session> {
        let (db, config) = (self.db.clone(), self.config.clone());
        let copy = (
            self.provider,
            self.effort,
            self.seats.clone(),
            self.key.clone(),
            self.github.clone(),
            self.workspace.clone(),
            self.catalog.clone(),
            self.model_names.clone(),
        );
        let local = (self.local_server.clone(), self.local_lacks.clone());
        let choice = bot.as_ref().map(|id| self.bot_choice(id));
        let shell = self.agent_profile.clone();
        let worker = cx.new(|cx| {
            let mut w = Session::create(db, config, true, cx);
            w.agent_profile = shell;
            (
                w.provider,
                w.effort,
                w.seats,
                w.key,
                w.github,
                w.workspace,
                w.catalog,
                w.model_names,
            ) = copy;
            w.local_server = local.0;
            w.local_lacks = local.1;
            w.listed.clear();
            w.restore_listed(cx);
            w.bot = bot;
            w
        });
        if let Some(choice) = choice {
            worker.update(cx, |w, cx| w.apply(&choice, cx));
        }
        mirror::share_sub(&worker, cx);
        worker
    }

    fn guest_at(&self, chat: &str, cx: &App) -> Option<usize> {
        self.guests
            .iter()
            .position(|g| g.session.read(cx).conversation == chat)
    }

    pub fn chat_in_pane(&self, chat: &str, cx: &App) -> bool {
        self.guest_at(chat, cx).is_some()
    }

    pub fn pane_chat_busy(&self, chat: &str, cx: &App) -> bool {
        self.guest_at(chat, cx)
            .is_some_and(|at| self.guests[at].session.read(cx).busy)
    }

    pub fn holds_guest(&self, session: &Entity<Session>) -> bool {
        self.asked_guests.contains(&session.entity_id())
            || self
                .guests
                .iter()
                .any(|g| g.session == *session || g.aliases.contains(&session.entity_id()))
    }

    fn add_guest(&mut self, session: Entity<Session>, cx: &mut Context<Self>) -> Entity<Session> {
        let saved = session.update(cx, |g, _| {
            g.guest = true;
            g.chat_mark()
        });
        let watch = cx.observe(&session, |this, guest, cx| this.guest_changed(&guest, cx));
        self.guests.push(Guest {
            session: session.clone(),
            views: 1,
            saved,
            aliases: Vec::new(),
            _watch: watch,
        });
        cx.notify();
        session
    }

    pub fn new_guest(&mut self, bot: &str, cx: &mut Context<Self>) -> Entity<Session> {
        if self.is_mirror() {
            let bot = bot.to_owned();
            return self.mirror_guest(
                None,
                Some(bot.clone()),
                |key| Cmd::NewGuest { bot, key },
                cx,
            );
        }
        let guest = self.new_worker(Some(bot.to_owned()), cx);
        self.add_guest(guest, cx)
    }

    pub fn new_fitting(
        &mut self,
        provider: Provider,
        shell: Option<String>,
        whose: Whose,
        cx: &mut Context<Self>,
    ) -> Entity<Session> {
        if self.is_mirror() {
            let asked = shell.clone();
            let ask = |key| Cmd::FittingGuest {
                provider,
                shell: asked,
                whose,
                key,
            };
            let mirror = self.mirror_guest(None, None, ask, cx);
            mirror.update(cx, |m, _| (m.provider, m.agent_profile) = (provider, shell));
            return mirror;
        }
        let own = self
            .choice_for(&whose)
            .filter(|own| own.provider == provider.as_str());
        let start = own.unwrap_or_else(|| self.choice_of(provider, None));
        let guest = self.new_worker(None, cx);
        guest.update(cx, |g, cx| {
            g.fitting = Some(Fitting {
                whose,
                opened: start.clone(),
            });
            g.seats.choose_model(provider, &start.model);
            let first = (provider.as_str().to_owned(), shell.clone());
            g.seats.start_shells.extend([first]);
            if g.provider == provider {
                g.set_agent_profile(shell.as_deref(), cx);
            } else {
                g.agent_profile = shell;
                g.set_provider(provider, cx);
            }
            g.effort = start.effort;
            g.look_up_agent(false, cx);
            g.picked = false;
            g.reopen_fitting();
        });
        self.add_guest(guest, cx)
    }

    pub fn name_chat(&mut self, chat: &str) {
        if self.items.is_empty() {
            self.conversation = chat.to_owned();
        }
    }

    pub fn chat_known(&self, chat: &str, cx: &App) -> bool {
        self.guest_at(chat, cx).is_some()
            || self.chats.iter().any(|c| c.id == chat)
            || self.threads.iter().any(|t| t.id == chat)
    }

    pub fn guest_chat(
        &mut self,
        chat: &str,
        cx: &mut Context<Self>,
    ) -> Result<Entity<Session>, String> {
        if let Some(at) = self.guest_at(chat, cx) {
            if self.is_mirror() {
                let existing = self.guests[at].session.clone();
                let chat = chat.to_owned();
                return Ok(self.mirror_guest(
                    Some(existing),
                    None,
                    |key| Cmd::GuestChat { chat, key },
                    cx,
                ));
            }
            let session = self.guests[at].session.clone();
            match self.moving.iter().position(|id| *id == session.entity_id()) {
                Some(moved) => {
                    self.moving.swap_remove(moved);
                }
                None => self.guests[at].views += 1,
            }
            return Ok(session);
        }
        let Some(info) = self.chats.iter().find(|c| c.id == chat).cloned() else {
            if let Some(t) = self.threads.iter().find(|t| t.id == chat).cloned() {
                return self.thread_guest(t.of, t.bot, cx);
            }
            return Err(say!("会話の一覧から消えています").to_owned());
        };
        let title = &info.title;
        if chat == self.conversation || self.front.as_deref() == Some(chat) {
            return Err(say!("「{title}」はチャットで開いています", title));
        }
        if self.chat_running(chat) {
            return Err(say!(
                "「{title}」は裏で動いています。終わってから開けます",
                title
            ));
        }
        if self
            .parallel
            .iter()
            .any(|p| !p.done && p.session.read(cx).conversation == chat)
        {
            return Err(say!(
                "「{title}」は並列で動いています。終わってから開けます",
                title
            ));
        }
        let saved = match self.read_talk(chat, cx) {
            Ok(Some(text)) => serde_json::from_str::<Value>(&text).map_err(|e| e.to_string()),
            Ok(None) => Err(say!("保存した中身がありません").to_owned()),
            Err(e) => Err(e.to_string()),
        }
        .map_err(|why| say!("会話「{title}」を開けませんでした: {why}", title, why))?;
        if self.is_mirror() {
            drop(saved);
            let chat = chat.to_owned();
            return Ok(self.mirror_guest(
                None,
                info.bot.clone(),
                |key| Cmd::GuestChat { chat, key },
                cx,
            ));
        }
        self.parallel
            .retain(|p| p.session.read(cx).conversation != chat);
        let guest = self.new_worker(info.bot.clone(), cx);
        guest.update(cx, |g, cx| {
            g.load_chat(&saved);
            g.follow_chat_ai(cx);
            g.settle();
            g.conversation = info.id.clone();
            g.chat_task = info.task.clone().map(|task| (task, info.title.clone()));
        });
        Ok(self.add_guest(guest, cx))
    }

    fn save_threads(&mut self, threads: Vec<ThreadInfo>, cx: &mut Context<Self>) -> bool {
        if self.db.read(cx).at_phone() {
            return self.save_threads_at_phone(&threads, cx);
        }
        if !self.keep(cx, |store| chats::save_threads(store, &threads)) {
            return false;
        }
        self.threads = threads;
        true
    }

    fn save_thread(&mut self, info: ThreadInfo, json: &str, cx: &mut Context<Self>) -> bool {
        if !self.save_talk(&info.id, json, cx) {
            return false;
        }
        let mut threads = self.threads.clone();
        threads.retain(|t| t.id != info.id);
        threads.push(info);
        self.save_threads(threads, cx)
    }

    fn thread_guest_at(&self, of: &ThreadOf, cx: &App) -> Option<usize> {
        let of_this = |g: &Guest| self.is_thread_of(&g.session, of, cx);
        let talked = |g: &Guest| {
            let guest = g.session.read(cx);
            guest.busy || thread_replies(&guest.items) > 0
        };
        self.guests
            .iter()
            .position(|g| of_this(g) && talked(g))
            .or_else(|| self.guests.iter().position(of_this))
    }

    pub fn is_thread_of(&self, session: &Entity<Session>, of: &ThreadOf, cx: &App) -> bool {
        let thread = session.read(cx).thread.as_ref();
        let thread = thread.filter(|thread| thread.chat == of.chat);
        thread.is_some_and(|thread| self.seated(thread, cx) == self.seated(of, cx))
    }

    pub fn seated(&self, of: &ThreadOf, cx: &App) -> ThreadOf {
        if !self.db.read(cx).at_phone() {
            return of.clone();
        }
        let guests = || {
            let mut guests = self.guests.iter().map(|g| g.session.read(cx));
            guests.find_map(|guest| guest.glance(&of.chat))
        };
        match self.glance(&of.chat).or_else(guests) {
            Some(seen) => of.clone().seated(&said(seen.items, seen.item_times)),
            None => of.clone(),
        }
    }

    pub fn thread_marks(&self, chat: &str, cx: &App) -> HashMap<usize, ThreadMark> {
        let mut marks = HashMap::new();
        for t in self.threads.iter().filter(|t| t.of.chat == chat) {
            marks.insert(
                self.seated(&t.of, cx).at,
                ThreadMark {
                    replies: t.replies,
                    updated: t.updated,
                    busy: false,
                    failed: t.failed,
                },
            );
        }
        let live = self
            .guests
            .iter()
            .map(|g| &g.session)
            .chain(self.parallel.iter().map(|p| &p.session));
        for g in live {
            let g = g.read(cx);
            let Some(of) = g.thread.as_ref().filter(|of| of.chat == chat) else {
                continue;
            };
            let of = self.seated(of, cx);
            let replies = thread_replies(&g.items);
            if replies == 0 {
                continue;
            }
            let updated = g
                .item_times
                .values()
                .copied()
                .max()
                .or(marks.get(&of.at).map(|m| m.updated))
                .unwrap_or(0);
            marks.insert(
                of.at,
                ThreadMark {
                    replies,
                    updated,
                    busy: g.busy,
                    failed: !g.busy && thread_failed(&g.items),
                },
            );
        }
        marks
    }

    pub(crate) fn thread_from_phone(
        &mut self,
        of: ThreadOf,
        bot: &str,
        chat: &str,
        cx: &mut Context<Self>,
    ) -> Result<Entity<Session>, String> {
        let gone = || say!("会話が変わりました。開き直してください").to_owned();
        if self
            .parent_bot(&of.chat)
            .is_some_and(|id| self.is_deleted(&id, cx))
        {
            return Err(tell(UNSENT_BOT_GONE).to_owned());
        }
        let items = match self.glance(&of.chat) {
            Some(seen) => seen.items.to_vec(),
            None => {
                let parent = self.guest_chat(&of.chat, cx)?;
                let items = parent.read(cx).items.clone();
                self.release_guest(&parent, cx);
                items
            }
        };
        let root = items.get(of.at);
        if !matches!(root, Some(Item::User(_) | Item::Assistant(_))) {
            return Err(gone());
        }
        let guest = self.thread_guest(of, Some(bot.to_owned()), cx)?;
        guest.update(cx, |guest, _| guest.name_chat(chat));
        Ok(guest)
    }

    fn parent_bot(&self, chat: &str) -> Option<String> {
        self.chats.iter().find(|c| c.id == chat)?.bot.clone()
    }

    fn follow_parent_bot(&self, thread: &Entity<Session>, bot: &Option<String>, cx: &mut App) {
        if thread.read(cx).bot_gone(cx) {
            thread.update(cx, |thread, cx| {
                thread.bot = bot.clone();
                cx.notify();
            });
        }
    }

    pub fn thread_guest(
        &mut self,
        of: ThreadOf,
        bot: Option<String>,
        cx: &mut Context<Self>,
    ) -> Result<Entity<Session>, String> {
        let of = self.seated(&of, cx);
        let bot = bot
            .filter(|id| !self.is_deleted(id, cx))
            .or_else(|| self.parent_bot(&of.chat));
        if self.is_mirror() {
            let existing = self
                .thread_guest_at(&of, cx)
                .map(|at| self.guests[at].session.clone());
            let (bot_for, at) = (bot.clone(), of.clone());
            let guest = self.mirror_guest(
                existing,
                bot_for,
                |key| Cmd::ThreadGuest { of, bot, key },
                cx,
            );
            guest.update(cx, |g, _| g.thread = Some(at));
            return Ok(guest);
        }
        let running = self
            .parallel
            .iter()
            .position(|p| self.is_thread_of(&p.session, &of, cx));
        let open = self.thread_guest_at(&of, cx).filter(|at| {
            let guest = self.guests[*at].session.read(cx);
            running.is_none() || guest.busy || thread_replies(&guest.items) > 0
        });
        if let Some(at) = open {
            self.guests[at].views += 1;
            let guest = self.guests[at].session.clone();
            self.follow_parent_bot(&guest, &bot, cx);
            return Ok(guest);
        }
        if let Some(ix) = running {
            let p = self.parallel.remove(ix);
            return Ok(self.add_guest(p.session, cx));
        }
        let mut threads = self.threads.iter().filter(|t| t.of.chat == of.chat);
        let known = threads.find(|t| self.seated(&t.of, cx) == of).cloned();
        let Some(info) = known else {
            let guest = self.new_worker(bot, cx);
            guest.update(cx, |g, _| {
                g.thread = Some(of);
            });
            return Ok(self.add_guest(guest, cx));
        };
        let saved = match self.read_talk(&info.id, cx) {
            Ok(Some(text)) => serde_json::from_str::<Value>(&text).map_err(|e| e.to_string()),
            Ok(None) => Err(say!("保存した中身がありません").to_owned()),
            Err(e) => Err(e.to_string()),
        }
        .map_err(|why| say!("スレッドを開けませんでした: {why}", why))?;
        let guest = self.new_worker(info.bot.clone(), cx);
        guest.update(cx, |g, cx| {
            g.load_chat(&saved);
            g.follow_chat_ai(cx);
            g.settle();
            g.conversation = info.id.clone();
            g.thread = Some(info.of.clone());
        });
        self.follow_parent_bot(&guest, &bot, cx);
        Ok(self.add_guest(guest, cx))
    }

    pub fn bot_guest(&mut self, bot: &str, cx: &mut Context<Self>) -> Entity<Session> {
        if self.is_mirror() {
            let bot = bot.to_owned();
            return self.mirror_guest(
                None,
                Some(bot.clone()),
                |key| Cmd::BotGuest { bot, key },
                cx,
            );
        }
        let first = self
            .db
            .read(cx)
            .store
            .ai_bot_or_main(None)
            .map(|b| b.id)
            .ok();
        let left = self.guests.iter_mut().find(|g| {
            g.views == 0 && g.session.read(cx).bot.as_deref().or(first.as_deref()) == Some(bot)
        });
        if let Some(guest) = left {
            guest.views = 1;
            return guest.session.clone();
        }
        let latest: Vec<String> = self
            .chats
            .iter()
            .filter(|c| c.bot.as_deref().or(first.as_deref()) == Some(bot))
            .filter(|c| !self.chat_in_pane(&c.id, cx))
            .map(|c| c.id.clone())
            .collect();
        for chat in latest {
            if let Ok(guest) = self.guest_chat(&chat, cx) {
                return guest;
            }
        }
        self.new_guest(bot, cx)
    }

    pub fn keep_for_move(&mut self, session: &Entity<Session>, cx: &mut Context<Self>) {
        if self.is_mirror() {
            if !self.holds_guest(session) {
                return;
            }
            let key = session.read(cx).mirror_key().map(str::to_owned);
            if let Some(key) = key {
                self.ask_owner(cx, || Cmd::KeepForMove { key });
            }
            return;
        }
        let Some(at) = self.guests.iter().position(|g| g.session == *session) else {
            return;
        };
        if session.read(cx).busy && !self.moving.contains(&session.entity_id()) {
            self.guests[at].views += 1;
            self.moving.push(session.entity_id());
        }
    }

    pub fn release_guest(&mut self, session: &Entity<Session>, cx: &mut Context<Self>) {
        if self.is_mirror() {
            if !self.holds_guest(session) {
                return;
            }
            self.asked_guests.retain(|id| *id != session.entity_id());
            let key = session.read(cx).mirror_key().map(str::to_owned);
            if let Some(key) = key {
                self.ask_owner(cx, || Cmd::ReleaseGuest { key });
            }
            return;
        }
        let Some(at) = self.guests.iter().position(|g| g.session == *session) else {
            return;
        };
        self.guests[at].views = self.guests[at].views.saturating_sub(1);
        self.guest_changed(session, cx);
    }

    pub fn refresh_guest(&mut self, session: &Entity<Session>, cx: &mut Context<Self>) {
        if self.is_mirror() {
            if !self.holds_guest(session) {
                return;
            }
            let key = session.read(cx).mirror_key().map(str::to_owned);
            if let Some(key) = key {
                self.ask_owner(cx, || Cmd::RefreshGuest { key });
            }
            return;
        }
        if !self.holds_guest(session) || session.read(cx).busy {
            return;
        }
        let want = self.guest_choice(session, cx);
        let copy = (
            self.provider,
            self.effort,
            self.seats.clone(),
            self.key.clone(),
            self.github.clone(),
            self.workspace.clone(),
            self.catalog.clone(),
            self.model_names.clone(),
            self.local_server.clone(),
            self.local_lacks.clone(),
            self.auto_run,
        );
        let listed = (self.listed.clone(), self.listed_fresh, self.catalog_fresh);
        let apart = |g: &Session| {
            g.provider != self.provider
                && want
                    .as_ref()
                    .is_some_and(|w| w.provider == g.provider.as_str())
        };
        let apart = apart(session.read(cx));
        session.update(cx, |g, _| {
            let before = g.provider;
            let own = apart.then(|| {
                (
                    g.provider,
                    g.effort,
                    g.model().to_owned(),
                    g.key.clone(),
                    g.catalog.clone(),
                    g.local_server.clone(),
                )
            });
            (
                g.provider,
                g.effort,
                g.seats,
                g.key,
                g.github,
                g.workspace,
                g.catalog,
                g.model_names,
                g.local_server,
                g.local_lacks,
                g.auto_run,
            ) = copy;
            if let Some((provider, effort, model, key, catalog, server)) = own {
                g.seats.keep_model(provider, &model);
                (g.provider, g.effort, g.key) = (provider, effort, key);
                (g.catalog, g.local_server) = (catalog, server);
            } else if before != g.provider || !listed.0.is_empty() {
                (g.listed, g.listed_fresh, g.catalog_fresh) = listed;
            }
        });
        let coordinators = self.coordinators.clone();
        let browser_links = self.browser_links;
        let local_url = self.local_url.clone();
        session.update(cx, |g, _| {
            g.provider = g.custom(g.provider).unwrap_or(g.provider);
            g.local_url = local_url;
            g.coordinators = coordinators;
            g.browser_links = browser_links;
        });
        if let Some(choice) = want {
            session.update(cx, |g, cx| {
                g.apply(&choice, cx);
                if !g.picked {
                    g.reopen_fitting();
                }
            });
        }
    }

    fn reopen_fitting(&mut self) -> Option<Choice> {
        let now = self.choice();
        let fitting = self.fitting.as_mut()?;
        Some(std::mem::replace(&mut fitting.opened, now))
    }

    fn fitting_choice(&self, whose: &Whose, g: &Session) -> Choice {
        let now = g.choice();
        if g.picked || self.provider_named(&now.provider).is_none() {
            return now;
        }
        let own = self.choice_for(whose);
        if let Some(own) = own.as_ref().filter(|own| own.provider == now.provider) {
            return own.clone();
        }
        let mut latest = self.choice_beside(g.provider, own.as_ref());
        if *whose == Whose::Talk {
            latest.shell = now.shell;
        }
        latest
    }

    fn guest_choice(&self, session: &Entity<Session>, cx: &App) -> Option<Choice> {
        let g = session.read(cx);
        if let Some(fitting) = &g.fitting {
            return Some(self.fitting_choice(&fitting.whose, g));
        }
        if let Some(own) = g.own_choice() {
            return Some(own);
        }
        let bot = g.current_bot(cx).ok()?;
        Some(self.bot_choice(&bot.id))
    }

    fn sync_guests(&mut self, cx: &mut Context<Self>) {
        let stale: Vec<Entity<Session>> = self
            .guests
            .iter()
            .map(|g| g.session.clone())
            .filter(|g| {
                let want = self.guest_choice(g, cx);
                let g = g.read(cx);
                !g.busy
                    && (want.is_some_and(|want| g.choice() != want)
                        || (g.provider == self.provider && g.key != self.key)
                        || customs_changed(&g.seats.customs, &self.seats.customs)
                        || g.seats.params != self.seats.params
                        || (g.fitting.is_some() && g.seats.efforts != self.seats.efforts)
                        || g.local_url != self.local_url
                        || g.coordinators != self.coordinators
                        || g.browser_links != self.browser_links
                        || (g.provider == self.provider
                            && self.local_server.is_some()
                            && g.local_server != self.local_server)
                        || g.auto_run != self.auto_run)
            })
            .collect();
        for guest in stale {
            self.refresh_guest(&guest, cx);
            guest.update(cx, |_, cx| cx.notify());
        }
    }

    fn take_picks(&mut self, session: &Entity<Session>, cx: &mut Context<Self>) {
        if session.update(cx, |g, _| std::mem::take(&mut g.custom_added)) {
            self.reread_customs(cx);
            cx.notify();
        }
        if session.read(cx).picked {
            let choice = session.update(cx, |g, _| {
                g.picked = false;
                g.choice()
            });
            let whose = session.read(cx).fitting.as_ref().map(|f| f.whose.clone());
            let opened = session.update(cx, |g, _| g.reopen_fitting());
            let model = session.update(cx, |g, _| g.model_picked.take());
            if let Some((whose, opened)) = whose.zip(opened) {
                self.keep_fitted(&opened, &choice, &whose, cx);
            } else {
                if session.update(cx, |g, _| std::mem::take(&mut g.effort_picked)) {
                    self.keep_effort(&choice, cx);
                }
                if let Some((provider, model)) = model {
                    self.keep_picked_model(provider, &model, cx);
                }
                if let Ok(bot) = session.read(cx).current_bot(cx) {
                    self.set_bot_choice(&bot.id, choice, cx);
                }
            }
        }
        let picked = session.update(cx, |g, _| std::mem::take(&mut g.cursor_picked));
        if !picked.is_empty() {
            self.keep_cursor_params(picked, cx);
        }
    }

    fn choice_for(&self, whose: &Whose) -> Option<Choice> {
        match whose {
            Whose::Talk => None,
            Whose::Bot(id) => Some(self.bot_choice(id)),
            Whose::Routine(id) => self.routine_choice(id),
        }
    }

    fn set_choice_for(&mut self, whose: &Whose, choice: Choice, cx: &mut Context<Self>) {
        match whose {
            Whose::Talk => {}
            Whose::Bot(id) => self.set_bot_choice(id, choice, cx),
            Whose::Routine(id) => self.set_routine_choice(id, Some(choice), cx),
        }
    }

    fn keep_fitted(
        &mut self,
        opened: &Choice,
        choice: &Choice,
        whose: &Whose,
        cx: &mut Context<Self>,
    ) {
        cx.notify();
        let own = self.choice_for(whose);
        if let Some(own) = own.as_ref().filter(|o| o.provider == choice.provider) {
            return self.set_choice_for(whose, choice.changed_over(opened, own), cx);
        }
        let Some(provider) = self.provider_named(&choice.provider) else {
            return;
        };
        let wanted = choice.changed_over(opened, &self.choice_of(provider, None));
        let kept = self.with_seats(cx, |seats, store| seats.save_start(store, &wanted));
        if self.kept(kept, cx).is_none() {
            return;
        }
        if provider.is_agent() && choice.shell != opened.shell {
            let shell = choice.shell.clone();
            if let Some(mut own) = own.filter(|own| self.on_agent(own)) {
                own.shell = shell;
                self.set_choice_for(whose, own, cx);
            } else {
                let kept = self.with_seats(cx, |seats, store| {
                    seats.save_start_shell(store, provider, shell)
                });
                if self.kept(kept, cx).is_none() {
                    return;
                }
            }
        }
        let seats = &self.seats;
        for guest in self.guests.iter().map(|g| g.session.clone()) {
            guest.update(cx, |g, cx| {
                g.seats.starts = seats.starts.clone();
                g.seats.start_shells = seats.start_shells.clone();
                g.seats.efforts = seats.efforts.clone();
                cx.notify();
            });
        }
    }

    fn keep_effort(&mut self, choice: &Choice, cx: &mut Context<Self>) {
        let Some(provider) = self.provider_named(&choice.provider) else {
            return;
        };
        let kept = self.with_seats(cx, |seats, store| {
            seats.save_effort(store, provider, &choice.model, choice.effort)
        });
        self.changed(kept, cx);
    }

    fn keep_picked_model(&mut self, provider: Provider, model: &str, cx: &mut Context<Self>) {
        let kept = self.with_seats(cx, |seats, store| {
            seats.keep_picked_model(store, provider, model)
        });
        if self.kept(kept, cx).is_none() {
            return;
        }
        let starts = &self.seats.starts;
        for guest in self.guests.iter().map(|g| g.session.clone()) {
            guest.update(cx, |g, _| g.seats.starts = starts.clone());
        }
    }

    fn guest_changed(&mut self, session: &Entity<Session>, cx: &mut Context<Self>) {
        let Some(at) = self.guests.iter().position(|g| g.session == *session) else {
            return;
        };
        self.take_picks(session, cx);
        let g = session.read(cx);
        if g.fitting.is_some()
            && g.provider == self.provider
            && matches!(g.key, KeyState::Present { .. })
            && self.key == KeyState::Missing
        {
            self.refresh_key(cx);
        }
        if session.read(cx).busy {
            if self.guests[at].views == 0 && session.read(cx).pending.is_some() {
                session.update(cx, |g, cx| g.answer(Decision::Deny, cx));
            }
            cx.notify();
            return;
        }
        if session.update(cx, |g, cx| g.answer_edits(cx) || g.send_next_queued(cx))
            || session.read(cx).room.is_some()
        {
            return;
        }
        let g = session.read(cx);
        let mark = g.chat_mark();
        let mut saved = (mark == self.guests[at].saved && !g.unsaved) || g.items.is_empty();
        if !saved {
            let (id, json, bot) = (g.conversation.clone(), g.chat_json(), g.bot.clone());
            let (title, task) = (
                g.chat_title(),
                g.chat_task.as_ref().map(|(id, _)| id.clone()),
            );
            let preview = chat_preview(&g.items);
            let (of, replies) = (g.thread.clone(), thread_replies(&g.items));
            let failed = thread_failed(&g.items);
            if let Some(of) = of {
                saved = self.save_thread(
                    ThreadInfo {
                        id,
                        of,
                        bot,
                        replies,
                        updated: malakt_core::now_ms(),
                        failed,
                    },
                    &json,
                    cx,
                );
            } else if self.save_talk(&id, &json, cx) {
                let comment = self.comment_of(&id);
                self.chats.retain(|c| c.id != id);
                self.chats.insert(
                    0,
                    ChatInfo {
                        id,
                        title,
                        task,
                        bot,
                        comment,
                        updated: malakt_core::now_ms(),
                        preview,
                    },
                );
                saved = self.save_index(cx);
            }
            if saved {
                self.guests[at].saved = mark;
                session.update(cx, |g, _| g.unsaved = false);
            }
        }
        if saved && self.guests[at].views == 0 {
            self.guests.remove(at);
        }
        cx.notify();
    }

    pub fn thread_session(
        &mut self,
        chat: &str,
        cx: &mut Context<Self>,
    ) -> Option<Entity<Session>> {
        if let Some(p) = self
            .parallel
            .iter()
            .find(|p| p.session.read(cx).conversation == chat)
        {
            return Some(p.session.clone());
        }
        let fail = |this: &mut Self, why: String, cx: &mut Context<Self>| {
            this.set_error(
                Some(say!("並列の会話を開けませんでした: {why}", why).into()),
                cx,
            );
            None
        };
        if chat == self.conversation || self.chat_running(chat) {
            return fail(self, say!("今この会話を開いています").to_owned(), cx);
        }
        let Some(info) = self.chats.iter().find(|c| c.id == chat).cloned() else {
            return fail(self, say!("会話の一覧から消えています").to_owned(), cx);
        };
        let saved = match self.read_talk(chat, cx) {
            Ok(Some(text)) => serde_json::from_str::<Value>(&text).map_err(|e| e.to_string()),
            Ok(None) => Err(say!("保存した中身がありません").to_owned()),
            Err(e) => Err(e.to_string()),
        };
        let saved = match saved {
            Ok(saved) => saved,
            Err(why) => return fail(self, why, cx),
        };
        if self.is_mirror() {
            let chat = chat.to_owned();
            return Some(self.mirror_guest(
                None,
                info.bot.clone(),
                |key| Cmd::ThreadSession { chat, key },
                cx,
            ));
        }
        let worker = self.new_worker(info.bot.clone(), cx);
        worker.update(cx, |w, cx| {
            w.load_chat(&saved);
            w.follow_chat_ai(cx);
            w.conversation = info.id.clone();
            w.saved_chat = w.chat_mark();
            w.alone = true;
        });
        let watch = cx.observe(&worker, |this, worker, cx| {
            this.parallel_changed(&worker, cx)
        });
        self.parallel.push(Parallel {
            session: worker.clone(),
            title: info.title,
            done: true,
            error: None,
            origin: self.conversation.clone(),
            delivered: true,
            started: info.updated,
            ended: Some(info.updated),
            after: None,
            queued: None,
            branched: false,
            asking: Vec::new(),
            asking_watch: Vec::new(),
            asked_by: None,
            _watch: watch,
        });
        self.trim_parallel(cx);
        cx.notify();
        Some(worker)
    }

    fn trim_parallel(&mut self, cx: &mut Context<Self>) {
        let shown = [self.threads_show.clone(), self.threads_open.clone()];
        let kept = |p: &Parallel| p.done && p.delivered;
        let mut over = self
            .parallel
            .iter()
            .filter(|p| kept(p))
            .count()
            .saturating_sub(MAX_KEPT_PARALLEL);
        self.parallel.retain(|p| {
            let id = &p.session.read(cx).conversation;
            if over == 0 || !kept(p) || shown.iter().any(|s| s.as_ref() == Some(id)) {
                return true;
            }
            over -= 1;
            false
        });
    }

    fn parallel_changed(&mut self, worker: &Entity<Session>, cx: &mut Context<Self>) {
        let Some(ix) = self.parallel.iter().position(|p| p.session == *worker) else {
            return;
        };
        self.take_picks(worker, cx);
        if worker.read(cx).busy || worker.read(cx).room.is_some() {
            return;
        }
        if worker.update(cx, |w, cx| w.answer_edits(cx) || w.send_next_queued(cx)) {
            return;
        }
        if self.parallel[ix].done && worker.read(cx).unsaved {
            let (id, json) = {
                let w = worker.read(cx);
                (w.conversation.clone(), w.chat_json())
            };
            if self.save_talk(&id, &json, cx) {
                worker.update(cx, |w, _| w.unsaved = false);
            }
        }
    }

    fn bot_talk(&self) -> bool {
        self.worker && !self.guest && !self.asked.is_empty()
    }

    fn unattended(&self) -> bool {
        self.routine
            || (self.bot_talk() && self.ask_unattended)
            || (self.auto && self.auto_kind == RunKind::Repeat)
    }

    fn step_summary(&self, call: &ToolCall, cx: &App) -> String {
        let (name, args) = (call.name.as_str(), &call.args);
        self.ask_summary(name, args, cx)
            .or_else(|| {
                (name == crate::term::bot::TOOL).then(|| crate::term::bot::summary_in(args, cx))
            })
            .or_else(|| crate::ai_tools::summary(name, args))
            .or_else(|| crate::plugins::tool_summary(name, cx))
            .unwrap_or_else(|| tools::summary(name, args))
    }

    fn ask_summary(&self, name: &str, args: &Value, cx: &App) -> Option<String> {
        if name != tools::ASK_BOT {
            return None;
        }
        let text = |key: &str| args.get(key).and_then(Value::as_str).unwrap_or_default();
        if text("bot_id").is_empty() {
            return Some(say!(
                "分けて実行: {message}",
                message = tools::head_line(text("message"))
            ));
        }
        let bot = self.db.read(cx).store.ai_bot(text("bot_id")).ok()?;
        Some(say!(
            "「{bot}」に送る: {message}",
            bot = bot.name,
            message = tools::head_line(text("message"))
        ))
    }

    #[allow(clippy::too_many_arguments)]
    fn ask_start(
        &mut self,
        unattended: bool,
        origin: &str,
        from: &AiBot,
        bot_id: &str,
        message: &str,
        user: Option<&str>,
        chat: Option<&str>,
        place: &str,
        cx: &mut Context<Self>,
    ) -> Result<Option<async_channel::Receiver<Asked>>, String> {
        let bot = self
            .db
            .read(cx)
            .store
            .ai_bot(bot_id)
            .map_err(|_| malakt_ai::agent::no_bot(bot_id))?;
        let worker = match chat {
            Some(chat) => {
                if chat == origin {
                    return Err(malakt_ai::agent::OWN_CHAT.into());
                }
                let before = self.error.take();
                let found = self.thread_session(chat, cx);
                let why = std::mem::replace(&mut self.error, before);
                let Some(worker) = found else {
                    return Err(why.map_or_else(
                        || say!("chat_id「{chat}」の会話を開けませんでした", chat),
                        |why| why.to_string(),
                    ));
                };
                let theirs = worker.read(cx).current_bot(cx)?;
                if theirs.id != bot.id {
                    return Err(malakt_ai::agent::not_their_chat(
                        chat,
                        &theirs.name,
                        &bot.name,
                    ));
                }
                if worker.read(cx).busy {
                    return Ok(None);
                }
                worker
            }
            None => {
                let worker = self.new_worker(Some(bot.id.clone()), cx);
                if let Some(theirs) = self.phone_workspace.clone() {
                    worker.update(cx, |w, _| w.workspace = theirs);
                }
                worker
            }
        };
        let (from_id, from) = (from.id.clone(), from.name.as_str());
        let head = clip_chars(message.lines().next().unwrap_or_default(), TITLE_CHARS);
        let title = format!("{}: {head}", bot.name);
        let errand = malakt_ai::talk::Errand {
            asked: Some(malakt_ai::talk::AskedBy {
                name: from.to_owned(),
                note: malakt_ai::agent::asked_note(from, user),
                chat: self.asks_on(origin, cx),
            }),
            title: title.clone(),
            ..Default::default()
        };
        let at = worker.read(cx).items.len();
        let sent = worker.update(cx, |w, cx| {
            w.asked_user = user.map(str::to_owned);
            w.ask_unattended = unattended;
            w.alone = true;
            w.errand = Some(errand);
            let sent = w.send(message, place.to_owned(), cx);
            w.errand = None;
            if sent {
                let ix = w
                    .items
                    .iter()
                    .rposition(|item| matches!(item, Item::User(_)))
                    .filter(|ix| *ix >= at);
                if let Some(ix) = ix {
                    w.asked.insert(ix, from.to_owned().into());
                }
            }
            sent
        });
        if !sent {
            let why = worker.read(cx).error.clone();
            return Err(say!(
                "「{bot}」に送れませんでした{why}",
                bot = bot.name,
                why = why.map(|e| format!(": {e}")).unwrap_or_default()
            ));
        }
        let (tx, rx) = async_channel::bounded(1);
        let watch = {
            let (tx, worker) = (tx.clone(), worker.downgrade());
            cx.spawn(async move |this, cx| {
                tx.closed().await;
                drop(tx);
                let _ = this.update(cx, |s, cx| s.asker_gone(&worker, cx));
            })
        };
        match self.parallel.iter_mut().find(|p| p.session == worker) {
            Some(p) => {
                p.branched = false;
                if p.done {
                    p.restart();
                }
                p.origin = origin.to_owned();
                p.asked_by = Some(from_id);
                p.asking.push(tx);
                p.asking_watch.push(watch);
            }
            None => {
                let observe = cx.observe(&worker, |this, worker, cx| {
                    this.parallel_changed(&worker, cx)
                });
                self.parallel.push(Parallel {
                    session: worker,
                    title: title.into(),
                    done: false,
                    error: None,
                    origin: origin.to_owned(),
                    delivered: false,
                    started: malakt_core::now_ms(),
                    ended: None,
                    after: None,
                    queued: None,
                    branched: false,
                    asking: vec![tx],
                    asking_watch: vec![watch],
                    asked_by: Some(from_id),
                    _watch: observe,
                });
            }
        }
        cx.notify();
        Ok(Some(rx))
    }

    fn asker_gone(&mut self, worker: &WeakEntity<Session>, cx: &mut Context<Self>) {
        let Some(worker) = worker.upgrade() else {
            return;
        };
        let Some(p) = self.parallel.iter_mut().find(|p| p.session == worker) else {
            return;
        };
        let before = p.asking.len();
        p.asking.retain(|tx| !tx.is_closed());
        if p.asking.len() < before && p.asking.is_empty() && !p.done {
            worker.update(cx, |w, cx| w.stop(cx));
        }
    }

    pub fn staged_folder(&self) -> PathBuf {
        malakt_ai::stage::folder(&self.config.staged, &self.conversation)
    }

    fn said(&self) -> Vec<malakt_ai::stage::Input> {
        use malakt_ai::stage::Input;
        let mut said = Vec::new();
        let mut files = Vec::new();
        let alone = |files: &mut Vec<PathBuf>, said: &mut Vec<Input>| {
            if !files.is_empty() {
                said.push(Input {
                    text: String::new(),
                    files: std::mem::take(files),
                });
            }
        };
        for item in &self.items {
            match item {
                Item::Refs(_) => {}
                Item::Files(shown) => {
                    alone(&mut files, &mut said);
                    files = shown.iter().map(|file| file.path.clone()).collect();
                }
                Item::User(text) => said.push(Input {
                    text: text.to_string(),
                    files: std::mem::take(&mut files),
                }),
                _ => alone(&mut files, &mut said),
            }
        }
        alone(&mut files, &mut said);
        said
    }

    async fn stage_files(this: &Live, args: &Value, cx: &mut AsyncApp) -> Result<String, String> {
        use malakt_ai::stage;
        let gone = |_| say!("チャットが閉じられました").to_owned();
        let action = stage::action(args)?;
        let dir = this.read_with(cx, |s, _| s.staged_folder()).map_err(gone)?;
        let work = cx.background_executor().clone();
        let told = malakt_words::held();
        let out = match action {
            stage::Action::List => {
                work.spawn(told.during(async move { stage::list(&dir) }))
                    .await
            }
            stage::Action::Remove => {
                work.spawn(told.during(async move { stage::remove(&dir) }))
                    .await?
            }
            stage::Action::Write => {
                let plan = this
                    .update(cx, |s, cx| {
                        let said = s.said();
                        s.db.update(cx, |db, _| stage::plan(&mut db.store, &dir, &said, args))
                    })
                    .map_err(gone)??;
                let written = work.spawn(told.during(async move { plan.write() })).await?;
                let missing = written.missing();
                let stored = this
                    .read_with(cx, |s, cx| {
                        let store = &s.db.read(cx).store;
                        missing
                            .iter()
                            .map(|id| store.attachment_data(id).map_err(|e| e.to_string()))
                            .collect::<Result<Vec<_>, _>>()
                    })
                    .map_err(gone)??;
                work.spawn(told.during(async move { written.finish(stored) }))
                    .await?
            }
        };
        Ok(out.to_string())
    }

    async fn ask_bot(
        this: &Live,
        args: &Value,
        unattended: bool,
        cx: &mut AsyncApp,
    ) -> Result<String, String> {
        let gone = |_| say!("チャットが閉じられました").to_owned();
        let text = |key: &str| {
            args.get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_owned()
        };
        let (bot_id, message, chat) = (text("bot_id"), text("message"), text("chat_id"));
        if message.is_empty() {
            return Err(say!("message が必要です").into());
        }
        let chat = (!chat.is_empty()).then_some(chat);
        let (from, origin, place, user) = this
            .read_with(cx, |s, cx| {
                Ok::<_, String>((
                    s.current_bot(cx)?,
                    s.conversation.clone(),
                    s.place.clone(),
                    (!s.turn_user.is_empty()).then(|| s.turn_user.text()),
                ))
            })
            .map_err(gone)??;
        let bot_id = if bot_id.is_empty() {
            from.id.clone()
        } else {
            bot_id
        };
        let root = cx.update(|cx| shared(cx));
        let answer = loop {
            let started = root.update(cx, |root, cx| {
                root.ask_start(
                    unattended,
                    &origin,
                    &from,
                    &bot_id,
                    &message,
                    user.as_deref(),
                    chat.as_deref(),
                    &place,
                    cx,
                )
            })?;
            match started {
                Some(answer) => break answer,
                None => {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(300))
                        .await
                }
            }
        };
        let result = answer
            .recv()
            .await
            .map_err(|_| say!("ユーザーが、相手の bot の会話を閉じました").to_owned())??;
        this.update(cx, |s, cx| {
            let (item, now) = (Item::Thread(result.clone()), malakt_core::now_ms());
            let mut told = live_json(&item);
            told["at"] = now.into();
            s.tell_row(&result.chat, told);
            s.item_times.insert(s.items.len(), now);
            s.items.push(item);
            cx.notify();
        })
        .map_err(gone)?;
        malakt_ai::agent::answer_of(&result.reply, result.error.as_deref(), &result.chat)
    }

    fn deliver_results(&mut self, cx: &mut Context<Self>) {
        if self.results.is_empty() {
            return;
        }
        let mut waiting = Vec::new();
        let mut changed = false;
        for (origin, result) in std::mem::take(&mut self.results) {
            let held = if origin == self.conversation {
                self.auto_mark.is_some()
            } else {
                self.background
                    .iter()
                    .any(|conv| conv.conversation == origin && conv.auto_mark.is_some())
            };
            if held {
                waiting.push((origin, result));
                continue;
            }
            changed = true;
            let chat = result.chat.clone();
            let item = Item::Thread(result.clone());
            let push = |s: &mut Self, _: &mut Context<Self>| {
                if s.auto_mark.is_some() || s.room.is_some() {
                    return false;
                }
                s.item_times.insert(s.items.len(), malakt_core::now_ms());
                s.items.push(item.clone());
                true
            };
            let pushed = match self.guest_at(&origin, cx) {
                Some(at) => {
                    let guest = self.guests[at].session.clone();
                    Some(guest.update(cx, |g, cx| {
                        let pushed = push(g, cx);
                        cx.notify();
                        pushed
                    }))
                }
                None => self.in_conv(&origin, false, cx, push),
            };
            let delivered = match pushed {
                Some(true) => true,
                Some(false) => {
                    waiting.push((origin, result));
                    continue;
                }
                None => match self.append_saved(&origin, &item, cx) {
                    Ok(delivered) => delivered,
                    Err(error) => {
                        self.error = Some(
                            say!(
                                "並列の会話の結果を、元の会話に書けませんでした: {error}",
                                error
                            )
                            .into(),
                        );
                        false
                    }
                },
            };
            if let Some(p) = self
                .parallel
                .iter_mut()
                .find(|p| p.session.read(cx).conversation == chat)
            {
                p.delivered = delivered;
            }
        }
        self.results = waiting;
        if changed {
            self.trim_parallel(cx);
            cx.notify();
        }
    }

    fn append_saved(
        &mut self,
        chat: &str,
        item: &Item,
        cx: &mut Context<Self>,
    ) -> Result<bool, String> {
        if !self.chats.iter().any(|c| c.id == chat) {
            return Ok(false);
        }
        let key = chat_key(chat);
        let Some(text) = self
            .db
            .read(cx)
            .store
            .setting(&key)
            .map_err(|e| e.to_string())?
        else {
            return Ok(false);
        };
        let mut saved: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        let mut value = item_json(item);
        value["at"] = malakt_core::now_ms().into();
        match saved["items"].as_array_mut() {
            Some(items) => items.push(value),
            None => saved["items"] = Value::Array(vec![value]),
        }
        self.db
            .update(cx, |db, _| {
                db.store.set_setting(&key, Some(&saved.to_string()))
            })
            .map_err(|e| e.to_string())?;
        Ok(true)
    }

    fn after_notice(
        &mut self,
        after: &After,
        worker: &Entity<Session>,
        error: Option<&SharedString>,
        cx: &mut Context<Self>,
    ) {
        let w = worker.read(cx);
        let chat = w.conversation.clone();
        let said = w.items.iter().rev().find_map(|item| match item {
            Item::Assistant(text) => Some(text.to_string()),
            _ => None,
        });
        let (text, excerpt) = match (said, error) {
            (_, Some(e)) => (after.notice(true), e.to_string()),
            (Some(said), None) => (after.notice(false), said),
            (None, None) => (after.notice(true), say!("返事が空でした").to_owned()),
        };
        let excerpt = excerpt.split_whitespace().collect::<Vec<_>>().join(" ");
        let dedupe = match after {
            After::CheckIn(_) => format!("check_in:{chat}"),
            After::Routine { .. } => format!("routine:{chat}"),
            After::Comment(call) => format!("comment:{chat}:{}", call.comment),
        };
        let result = self.db.update(cx, |db, cx| {
            let made = match after {
                After::Comment(call) => db
                    .store
                    .add_bot_comment_notice(&text, &excerpt, &chat, &dedupe, &call.task),
                _ => db
                    .store
                    .add_bot_check_in_notice(&text, &excerpt, &chat, &dedupe),
            };
            cx.notify();
            made
        });
        if let Err(e) = result {
            self.error = Some(say!("「{text}」を通知に出せませんでした: {e}", text, e).into());
        }
    }

    pub fn open_parallel(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::OpenParallel { ix }) {
            return;
        }
        let Some(p) = self.parallel.get(ix).filter(|p| p.done) else {
            return;
        };
        let id = p.session.read(cx).conversation.clone();
        self.parallel.remove(ix);
        self.open_chat(&id, cx);
    }

    pub fn parallel_listed(p: &Parallel) -> bool {
        !(p.done && p.delivered)
    }

    fn bot_owner(&self, cx: &App) -> impl Fn(Option<&str>) -> Option<String> {
        let store = &self.db.read(cx).store;
        let ids: Vec<String> = match store.ai_bots() {
            Ok(bots) => bots.into_iter().map(|b| b.id).collect(),
            Err(_) => Vec::new(),
        };
        let main = store.main_ai_bot().map(|b| b.id).ok();
        move |bot| {
            bot.filter(|id| ids.iter().any(|known| known == id))
                .map(str::to_owned)
                .or_else(|| main.clone())
        }
    }

    pub fn parallel_shown(&self, cx: &App) -> Vec<(usize, &Parallel)> {
        self.parallel_shown_for(self.bot.as_deref(), cx)
    }

    pub fn parallel_shown_for(&self, bot: Option<&str>, cx: &App) -> Vec<(usize, &Parallel)> {
        let owner = self.bot_owner(cx);
        let now = owner(bot);
        self.parallel
            .iter()
            .enumerate()
            .filter(|(_, p)| Self::parallel_listed(p))
            .filter(|(_, p)| {
                let bot = p.asked_by.as_deref();
                owner(bot.or(p.session.read(cx).bot.as_deref())) == now
            })
            .collect()
    }

    pub fn tray_mark(&self, cx: &App) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for (kind, tasks) in self.autos_running() {
            (kind.as_str(), tasks).hash(&mut h);
        }
        for run in &self.runs {
            (&run.id, run.error.is_some(), run.seen).hash(&mut h);
        }
        for p in &self.parallel {
            let worker = p.session.read(cx);
            (
                p.session.entity_id(),
                &p.title,
                p.done,
                p.delivered,
                p.error.is_some(),
                &p.asked_by,
                &worker.bot,
                worker.doing(),
            )
                .hash(&mut h);
        }
        h.finish()
    }

    pub fn shows_autos(&self, bot: Option<&str>, cx: &App) -> bool {
        let owner = self.bot_owner(cx);
        owner(bot) == owner(None)
    }

    fn follow_chat_bot(&mut self, bot: Option<String>, cx: &mut Context<Self>) {
        if bot.as_deref().is_some_and(|id| self.is_deleted(id, cx)) {
            self.bot = bot;
            return;
        }
        let owner = self.bot_owner(cx);
        let (was, bot) = (owner(self.bot.as_deref()), owner(bot.as_deref()));
        if was == bot {
            return;
        }
        if let Some(id) = bot {
            self.save_setting(BOT_SETTING, &id, cx);
            self.bot = Some(id);
        }
    }

    pub fn doing(&self) -> Option<SharedString> {
        running_tool(&self.items).map(|_| {
            let step = malakt_ai::doing::label(malakt_ai::doing::Kind::Other, None);
            malakt_ai::doing::titled(self.job_title.as_deref(), step).into()
        })
    }

    pub fn status_line(&self) -> String {
        let doing = malakt_ai::doing::line(
            self.cli_doing(),
            self.command_running() && !self.thinking_in_cli(),
            running_tool(&self.items).is_some(),
            self.agents_running(),
            self.streaming.is_some(),
        );
        malakt_ai::doing::titled(self.job_title.as_deref(), doing)
    }

    pub(crate) fn live_line(&self) -> (Option<String>, Option<String>) {
        let cli = self.cli_doing().map(str::to_owned);
        (self.job_title.clone(), cli)
    }

    pub(crate) fn cli_doing(&self) -> Option<&str> {
        self.cli_doing.as_deref().filter(|_| self.command_running())
    }

    pub fn open_check_in(&mut self, chat: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::OpenCheckIn {
            chat: chat.to_owned(),
        }) {
            return;
        }
        if !self.chats.iter().any(|c| c.id == chat) {
            self.error =
                Some(say!("声かけの会話が見つかりません（会話の一覧から消えています）").into());
            cx.notify();
            return;
        }
        self.parallel
            .retain(|p| !(p.done && p.session.read(cx).conversation == chat));
        self.open_chat(chat, cx);
        cx.notify();
    }

    pub(crate) fn parallel_running(&self, cx: &App) -> Vec<Value> {
        let owner = self.bot_owner(cx);
        let listed = self.parallel.iter().filter(|p| Self::parallel_listed(p));
        listed
            .map(|p| {
                let worker = p.session.read(cx);
                let bot = owner(p.asked_by.as_deref().or(worker.bot.as_deref()));
                let doing = worker.doing().filter(|_| !p.done);
                let title = match doing {
                    Some(doing) => say!("並列: {title}　{doing}", title = p.title, doing),
                    None => say!("並列: {title}", title = p.title),
                };
                serde_json::json!({
                    "chat": worker.chat_id(), "bot": bot, "worker": owner(worker.bot.as_deref()),
                    "title": title, "done": p.done,
                    "failed": p.error.is_some(), "reason": p.error.as_deref().map(brief_note),
                })
            })
            .collect()
    }

    pub(crate) fn let_go(&mut self, chat: &str, cx: &mut Context<Self>) -> bool {
        let held = self.parallel.iter();
        let at = held
            .enumerate()
            .find(|(_, p)| p.session.read(cx).chat_id() == chat)
            .map(|(at, _)| at);
        if let Some(at) = at {
            self.dismiss_parallel(at, cx);
        }
        at.is_some()
    }

    pub fn dismiss_parallel(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::DismissParallel { ix }) {
            return;
        }
        if ix < self.parallel.len() {
            let p = self.parallel.remove(ix);
            let errand = !p.branched;
            if errand && !p.done {
                self.leave_errand(&p.session, cx);
            } else {
                let chat = p.session.read(cx).conversation.clone();
                self.dismissed.push(chat);
            }
            if !p.done && !errand {
                p.session.update(cx, |s, cx| s.stop(cx));
            }
            cx.notify();
        }
    }

    pub fn unqueue(&mut self, id: u64, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::Unqueue { id }) {
            return;
        }
        if self.room.is_some() {
            self.wait_in_room(id, WaitingAct::Cancel, cx);
            return;
        }
        let Some(ix) = self.queued.iter().position(|q| q.seq == id) else {
            return;
        };
        let queued = self.queued.remove(ix);
        if let Some((first, last)) = queued.shown {
            for at in first..=last {
                let Some(item) = self.items.get_mut(at) else {
                    continue;
                };
                *item = if at < last {
                    match item {
                        Item::Files(_) => Item::Files(Vec::new()),
                        _ => Item::Refs(Vec::new()),
                    }
                } else {
                    let what = if queued.text.is_empty() {
                        queued
                            .files
                            .iter()
                            .map(|f| f.name.as_ref())
                            .collect::<Vec<_>>()
                            .join(say!("、"))
                    } else {
                        queued.text.clone()
                    };
                    Item::Notice(
                        say!(
                            "「{text}」をキャンセルしました",
                            text = clip_chars(&what, 20)
                        )
                        .into(),
                    )
                };
                self.reactions.remove(&at);
            }
            if !self.auto {
                self.save_chat(cx);
            }
        }
        cx.notify();
    }

    fn waiting_lasts(&self) -> HashSet<usize> {
        self.routing_items
            .iter()
            .flatten()
            .copied()
            .chain(
                self.queued
                    .iter()
                    .filter_map(|q| q.shown.map(|(_, last)| last)),
            )
            .collect()
    }

    pub fn last_read_user(&self, cx: &App) -> Option<usize> {
        self.items
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, item)| matches!(item, Item::User(_)))
            .map(|(ix, _)| ix)
            .find(|ix| self.waiting_at(*ix, cx).is_none())
    }

    pub fn routing_off_chat(&self) -> Vec<SharedString> {
        self.routing
            .iter()
            .zip(&self.routing_items)
            .filter(|(_, item)| item.is_none())
            .map(|(text, _)| text.clone())
            .collect()
    }

    pub fn waiting_at(&self, ix: usize, cx: &App) -> Option<Waiting> {
        Glance::of(self).waiting_at(ix, self.branches(cx), cx)
    }

    fn branches<'a>(&'a self, cx: &'a App) -> &'a [Parallel] {
        if self.guest {
            &shared(cx).read(cx).parallel
        } else {
            &self.parallel
        }
    }

    pub fn waiting_id(&self, ix: usize, cx: &App) -> Option<u64> {
        Glance::of(self).waiting_id(ix, self.branches(cx), cx)
    }

    pub fn waiting_row(&self, id: u64, cx: &App) -> Option<usize> {
        Glance::of(self).waiting_row(id, self.branches(cx), cx)
    }

    pub(crate) fn glance(&self, chat: &str) -> Option<Glance<'_>> {
        if self.conversation == chat {
            return Some(Glance::of(self));
        }
        let mut behind = self.background.iter();
        behind
            .find(|conv| conv.conversation == chat)
            .map(Glance::behind)
    }

    pub(crate) fn reached_afar<R>(
        &mut self,
        chat: &str,
        cx: &mut Context<Self>,
        act: impl FnOnce(&mut Self, &mut Context<Self>) -> R,
    ) -> Option<R> {
        self.in_conv(chat, true, cx, act)
    }

    pub(crate) fn running_session(&self, chat: &str, cx: &App) -> Option<Entity<Session>> {
        let mut running = self.parallel.iter().filter(|p| !p.done);
        running
            .find(|p| p.session.read(cx).conversation == chat)
            .map(|p| p.session.clone())
    }

    pub fn waiting_to_parallel(&mut self, id: u64, cx: &mut Context<Self>) {
        self.queued_to_parallel(id, cx);
    }

    pub fn can_interrupt(&self) -> bool {
        self.busy && !self.own_command
    }

    pub fn waiting_now(&mut self, id: u64, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::WaitingNow { id }) {
            return;
        }
        if !self.can_interrupt() {
            return;
        }
        if self.room.is_some() {
            self.wait_in_room(id, WaitingAct::Now, cx);
            return;
        }
        if let Some(at) = self.queued.iter().position(|q| q.seq == id) {
            let chosen = self.queued.remove(at);
            self.queued.insert(0, chosen);
            let kept = std::mem::take(&mut self.queued);
            self.stop(cx);
            self.queued = kept;
            if !self.send_next_queued(cx) {
                self.leave_unread();
            }
        }
    }

    pub fn send_now(&mut self, text: &str, place: String, cx: &mut Context<Self>) -> bool {
        let text = text.trim();
        let nothing_new = text.is_empty()
            && self.files.is_empty()
            && self.attached.is_empty()
            && self.attached_workspaces.is_empty()
            && self.attached_comments.is_empty();
        if self.is_mirror() {
            if !nothing_new && self.refuses(text, cx).is_some() {
                return false;
            }
            return self.ask_owner(cx, || Cmd::SendNow {
                text: text.to_owned(),
                place,
            });
        }
        if !self.can_interrupt() || (is_stop(text) && self.files.is_empty()) {
            return self.send_shown(text, place, None, cx);
        }
        if nothing_new {
            let first = self.queued.iter().find(|q| q.in_chat()).map(Queued::seq);
            if let Some(id) = first {
                self.waiting_now(id, cx);
            }
            return false;
        }
        if self.refuses(text, cx).is_some() {
            return false;
        }
        if self.room.is_some() {
            return self.say_in_room(text, place, true, cx);
        }
        let kept = std::mem::take(&mut self.queued);
        self.stop(cx);
        let sent = self.send_shown(text, place, None, cx);
        self.queued.extend(kept);
        if !sent {
            self.leave_unread();
        }
        sent
    }

    fn leave_unread(&mut self) {
        for queued in std::mem::take(&mut self.queued) {
            if let Some((_, last)) = queued.shown {
                self.unread.insert(last);
            }
        }
    }

    pub fn waiting_back(&mut self, id: u64, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::WaitingBack { id }) {
            return;
        }
        let at = self.branches(cx).iter().position(|p| {
            p.origin == self.conversation
                && p.movable()
                && p.queued.as_ref().is_some_and(|q| q.seq == id)
        });
        if let Some(at) = at {
            self.parallel_back(at, cx);
        }
    }

    pub fn chat_id(&self) -> &str {
        match &self.locked_chat {
            Some(locked) => &locked.id,
            None => &self.conversation,
        }
    }

    pub fn said_at(&self, ix: usize) -> Option<i64> {
        let items = self.shown_items();
        let mut at = ix;
        while !self.item_times.contains_key(&at)
            && at > 0
            && matches!(items.get(at - 1), Some(Item::Files(_) | Item::Refs(_)))
        {
            at -= 1;
        }
        self.item_times.get(&at).copied()
    }

    pub fn shown_items(&self) -> &[Item] {
        let end = self
            .auto_mark
            .map_or(self.items.len(), |items| items.min(self.items.len()));
        &self.items[..end]
    }

    pub fn auto_running(&self) -> Option<(RunKind, &[(String, SharedString)])> {
        self.auto_mark
            .map(|_| (self.auto_kind, self.auto_tasks.as_slice()))
    }

    pub fn autos_asking(&self) -> Vec<(String, SharedString)> {
        self.background
            .iter()
            .filter(|conv| conv.auto_mark.is_some())
            .filter_map(|conv| {
                let pending = conv.pending.as_ref()?;
                Some((conv.conversation.clone(), pending.text.clone()))
            })
            .collect()
    }

    pub fn answer_behind(&mut self, conv: &str, decision: Decision, cx: &mut Context<Self>) {
        self.in_conv(conv, false, cx, |s, cx| s.answer(decision, cx));
    }

    pub fn autos_running(&self) -> Vec<(RunKind, &[(String, SharedString)])> {
        let behind = self
            .background
            .iter()
            .filter(|conv| conv.auto_mark.is_some())
            .map(|conv| (conv.auto_kind, conv.auto_tasks.as_slice()));
        self.auto_running().into_iter().chain(behind).collect()
    }

    pub fn outside(&self, cx: &App) -> Outside {
        let ids = |pick: fn(&Self) -> &Vec<String>, convs: fn(&Conv) -> &Vec<String>| {
            let mut ids: Vec<String> = pick(self).clone();
            for conv in &self.background {
                ids.extend(convs(conv).iter().cloned());
            }
            ids.sort();
            ids
        };
        let mut notes: Vec<_> = self
            .track_notes
            .iter()
            .map(|(id, note)| (id.clone(), note.clone()))
            .collect();
        notes.sort();
        let mut tracked: Vec<_> = self
            .tracked
            .iter()
            .map(|(id, t)| (id.clone(), t.label.clone()))
            .collect();
        tracked.sort();
        Outside {
            busy: self.busy,
            working: self.working_bots(cx),
            arranging: ids(|s| &s.arranging, |c| &c.arranging),
            tracking: ids(|s| &s.tracking, |c| &c.tracking),
            notes,
            tracked,
            runs: self
                .runs
                .iter()
                .map(|r| (r.id.clone(), r.error.clone(), r.seen, r.items.len()))
                .collect(),
            chat_window: self.chat_window.is_some(),
            shell_place: self.shell_place,
            open: self.open,
            key: self.key.clone(),
            widths: (self.chat_width, self.shell_width),
        }
    }

    pub fn is_arranging(&self, task: &str) -> bool {
        let has = |ids: &[String]| ids.iter().any(|id| id == task);
        has(&self.arranging) || self.background.iter().any(|conv| has(&conv.arranging))
    }

    pub fn is_tracking(&self, task: &str) -> bool {
        let has = |ids: &[String]| ids.iter().any(|id| id == task);
        has(&self.tracking) || self.background.iter().any(|conv| has(&conv.tracking))
    }

    fn behind(
        &mut self,
        cx: &mut Context<Self>,
        start: impl FnOnce(&mut Self, &mut Context<Self>),
    ) {
        if !self.conv_live() {
            start(self, cx);
            return;
        }
        let mut conv = Conv::new(None, self.turn_shell.clone());
        self.swap_conv(&mut conv);
        self.front = Some(conv.conversation.clone());
        let composer = (
            std::mem::take(&mut self.attached),
            std::mem::take(&mut self.attached_workspaces),
            std::mem::take(&mut self.attached_comments),
            std::mem::take(&mut self.files),
        );
        start(self, cx);
        (
            self.attached,
            self.attached_workspaces,
            self.attached_comments,
            self.files,
        ) = composer;
        self.swap_conv(&mut conv);
        self.front = None;
        if conv.busy {
            self.background.push(conv);
        }
        cx.notify();
    }

    fn auto_kind_running(&self, kind: RunKind) -> bool {
        self.autos_running().iter().any(|(k, _)| *k == kind)
    }

    pub fn handed(&self, cx: &App) -> Value {
        let mut told = serde_json::Map::new();
        let store = &self.db.read(cx).store;
        let mut put = |id: &str, key: &str, value: Value| {
            told.entry(id).or_insert_with(|| serde_json::json!({}))[key] = value;
        };
        for (id, why) in &self.arrange_notes {
            put(id, "kind", serde_json::json!("arrange"));
            put(id, "why", serde_json::json!(arrange_note_label(why)));
        }
        for (id, why) in &self.track_notes {
            put(id, "kind", serde_json::json!("track"));
            put(id, "why", serde_json::json!(arrange_note_label(why)));
        }
        for id in self.tracked.keys() {
            let label = store.task(id).ok().and_then(|task| self.tracked_for(&task));
            put(id, "tracked", serde_json::json!(label));
        }
        let ids = |own: &[String], convs: fn(&Conv) -> &Vec<String>| -> Vec<String> {
            let behind = self.background.iter().flat_map(convs);
            own.iter().chain(behind).cloned().collect()
        };
        for (kind, ids) in [
            ("arrange", ids(&self.arranging, |conv| &conv.arranging)),
            ("track", ids(&self.tracking, |conv| &conv.tracking)),
        ] {
            for id in ids {
                put(&id, "kind", serde_json::json!(kind));
                put(&id, "why", Value::Null);
                put(&id, "busy", serde_json::json!(true));
            }
        }
        Value::Object(told)
    }

    pub fn runs_for(&self, task: &str) -> Vec<&Run> {
        self.runs
            .iter()
            .rev()
            .filter(|run| run.tasks.iter().any(|(id, _)| id == task))
            .collect()
    }

    pub fn dismiss_run(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::DismissRun { id: id.to_owned() }) {
            return;
        }
        for run in &mut self.runs {
            if run.id == id && !run.seen {
                run.seen = true;
                self.runs_dirty = true;
            }
        }
        cx.notify();
    }

    pub fn retry_run(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::RetryRun { id: id.to_owned() }) {
            return;
        }
        let Some(run) = self.runs.iter().find(|run| run.id == id).cloned() else {
            return;
        };
        self.dismiss_run(id, cx);
        match run.kind {
            RunKind::Arrange => {
                for (task, _) in &run.tasks {
                    self.retry_arrange(task, cx);
                }
            }
            RunKind::Track => {
                for (task, _) in &run.tasks {
                    self.retry_track(task, cx);
                }
            }
            RunKind::Watch => {
                self.check_github(cx);
            }
            RunKind::Catch => {
                if let Err(e) = self.db.update(cx, |db, _| db.store.retry_catches()) {
                    self.error = Some(say!("外部通知の実行を読めませんでした: {e}", e).into());
                }
                self.catch_jobs(cx);
            }
            RunKind::Repeat => {
                for (task, title) in &run.tasks {
                    let running = self.autos_running().iter().any(|(kind, tasks)| {
                        *kind == RunKind::Repeat && tasks.iter().any(|(id, _)| id == task)
                    });
                    if running {
                        continue;
                    }
                    match self.db.update(cx, |db, _| db.store.retry_repeat_ai(task)) {
                        Ok(true) => {}
                        Ok(false) => {
                            self.error = Some(
                                say!("「{title}」の AI への指示は、もう残っていません", title)
                                    .into(),
                            )
                        }
                        Err(e) => {
                            self.error = Some(
                                say!("「{title}」の AI への指示を読めませんでした: {e}", title, e)
                                    .into(),
                            )
                        }
                    }
                }
                self.repeat_jobs(cx);
            }
        }
    }

    fn begin_auto(&mut self, kind: RunKind, tasks: Vec<(String, SharedString)>) {
        self.busy = true;
        self.busy_since = Some(malakt_core::now_ms());
        self.auto = true;
        self.auto_mark = Some(self.items.len());
        self.held_turns = std::mem::take(&mut self.turns);
        self.auto_kind = kind;
        self.auto_tasks = tasks;
        self.auto_error = None;
        self.auto_log.clear();
    }

    fn end_auto(&mut self) {
        let Some(items) = self.auto_mark.take() else {
            return;
        };
        let made = self.items.split_off(items.min(self.items.len()));
        let kept = self.items.len();
        self.tool_spans.retain(|ix, _| *ix < kept);
        self.turns = std::mem::take(&mut self.held_turns);
        let tasks = std::mem::take(&mut self.auto_tasks);
        let error = self.auto_error.take();
        let log = std::mem::take(&mut self.auto_log)
            .iter()
            .map(|line| line.as_ref())
            .collect::<Vec<_>>()
            .join("\n");
        let items: Vec<Item> = made
            .into_iter()
            .filter(|item| !matches!(item, Item::Notice(_)))
            .map(|item| match item {
                Item::Tool {
                    summary,
                    state: ToolState::Running,
                    tab,
                } => Item::Tool {
                    summary,
                    state: ToolState::Failed(say!("中断しました").into()),
                    tab,
                },
                other => other,
            })
            .collect();
        if items.is_empty() && error.is_none() && tasks.is_empty() {
            return;
        }
        let detail = match &error {
            Some(error) => [error.to_string(), log]
                .into_iter()
                .filter(|part| !part.trim().is_empty())
                .collect::<Vec<_>>()
                .join("\n\n")
                .into(),
            None => SharedString::default(),
        };
        self.runs.push(Run {
            id: malakt_core::new_id(),
            kind: self.auto_kind,
            tasks,
            at: malakt_core::now_ms(),
            seen: error.is_none(),
            error: error.as_deref().map(brief_note),
            detail,
            items,
        });
        self.runs_dirty = true;
    }

    fn chat_json(&self) -> String {
        let turns: Vec<_> = self.turns.iter().map(Turn::saved).collect();
        let turns = chats::from_first_ask(&turns);
        let waiting = self.waiting_lasts();
        let items: Vec<Value> = self
            .items
            .iter()
            .enumerate()
            .map(|(ix, item)| {
                let mut value = item_json(item);
                chats::Marks {
                    at: self.item_times.get(&ix).copied(),
                    span: self
                        .tool_spans
                        .get(&ix)
                        .and_then(|(start, end)| Some((*start, (*end)?))),
                    edited: self.edited.contains(&ix),
                    unread: self.unread.contains(&ix) || waiting.contains(&ix),
                    from: self.asked.get(&ix).map(ToString::to_string),
                    reactions: self.reactions.get(&ix).cloned().unwrap_or_default(),
                }
                .put(&mut value);
                value
            })
            .collect();
        let mut chat = serde_json::json!({
            "id": self.conversation, "bot": self.bot, "items": items, "turns": turns,
        });
        if let Some(used) = self.context_used {
            chat["ctx"] = used.into();
            chat["ctxp"] = self.context_parts.clone().into();
        }
        if self.squeezed > 0 {
            chat["sq"] = self.squeezed.into();
        }
        if let Some(choice) = self.own_choice() {
            chat["ai"] = choice.json();
        }
        let reacted = self.heard_later.iter().filter_map(|one| match one {
            HeardLater::Reaction { at, emoji } => {
                Some(serde_json::json!({"at": at, "emoji": emoji}))
            }
            HeardLater::Note(_) => None,
        });
        let reacted: Vec<Value> = reacted.collect();
        if !reacted.is_empty() {
            chat["notes"] = reacted.into();
        }
        chat.to_string()
    }

    fn take_items(&mut self, items: &[Value]) {
        for v in items {
            let (ix, marks) = (self.items.len(), chats::Marks::of(v));
            let item = item_from(v);
            if let Some(at) = marks.at {
                self.item_times.insert(ix, at);
            }
            if let Some((start, end)) = marks.span {
                self.tool_spans.insert(ix, (start, Some(end)));
            }
            if !marks.reactions.is_empty() {
                self.reactions.insert(ix, marks.reactions);
            }
            if marks.edited {
                self.edited.insert(ix);
            }
            if marks.unread {
                self.unread.insert(ix);
            }
            if let Some(from) = marks.from {
                self.asked.insert(ix, from.into());
            }
            self.items.push(item);
        }
    }

    fn take_reactions(&mut self, notes: &[Value]) {
        self.heard_later.extend(notes.iter().filter_map(|one| {
            Some(HeardLater::Reaction {
                at: one["at"].as_u64()? as usize,
                emoji: one["emoji"].as_str()?.to_owned(),
            })
        }));
    }

    fn load_chat(&mut self, chat: &Value) {
        let shelf = Shelf::new(self.config.files.clone());
        self.take_items(chat["items"].as_array().map_or(&[], Vec::as_slice));
        let turns = chats::turns(chat).filter_map(|turn| {
            Turn::restored(turn, |f| Some(f.iter().map(|f| shelf.load(f)).collect()))
        });
        self.turns.extend(turns);
        self.context_used = chat["ctx"].as_u64();
        self.squeezed = chat["sq"].as_u64().unwrap_or(0) as usize;
        self.context_parts = chat["ctxp"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_u64)
            .collect();
        if let Some(id) = chat["id"].as_str().filter(|id| !id.is_empty()) {
            self.conversation = id.to_owned();
        }
        if let Some(bot) = chat["bot"].as_str().filter(|b| !b.is_empty()) {
            self.bot = Some(bot.to_owned());
        }
        if let Some(choice) = Choice::read(&chat["ai"]) {
            self.chat_ai = Some(choice);
        }
        self.take_reactions(chat["notes"].as_array().map_or(&[], Vec::as_slice));
    }

    pub fn toggle_reaction(&mut self, ix: usize, emoji: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::ToggleReaction {
            ix,
            emoji: emoji.to_owned(),
        }) {
            return;
        }
        if !crate::reactions::is_reaction(emoji) {
            self.error = Some(say!("{emoji} はリアクションの一覧にありません", emoji).into());
            cx.notify();
            return;
        }
        if self.only_views(cx) {
            return;
        }
        let Some(item) = self.items.get(ix) else {
            return;
        };
        let reply = match item {
            Item::Assistant(_) => true,
            Item::User(_) => false,
            _ => return,
        };
        if self.uses_room(cx) {
            self.react_in_room(ix, emoji, cx);
            self.wait_to_tell_reactions(cx);
            return;
        }
        let list = self.reactions.entry(ix).or_default();
        let added = chats::toggle_reaction(list, emoji);
        if list.is_empty() {
            self.reactions.remove(&ix);
        }
        if reply {
            let note = HeardLater::Reaction {
                at: ix,
                emoji: emoji.to_owned(),
            };
            self.heard_later.retain(|one| *one != note);
            if added {
                self.heard_later.push(note);
            }
        }
        self.wait_to_tell_reactions(cx);
        self.save_chat(cx);
        cx.notify();
    }

    fn wait_to_tell_reactions(&mut self, cx: &mut Context<Self>) {
        if !self.heard_later.is_empty() {
            self.reaction_wait = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(REACTION_DELAY).await;
                let _ = this.update(cx, |this, cx| this.answer_reactions(cx));
            }));
        }
    }

    pub(crate) fn edit_from_phone(
        &mut self,
        said: Option<u64>,
        ix: usize,
        text: &str,
        place: String,
        workspace: Option<String>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.take_back(cx);
        let idle = !self.busy;
        if idle {
            self.phone_workspace = Some(workspace);
        }
        self.place = place;
        self.from_phone = true;
        let said = said.or_else(|| self.waiting_id(ix, cx));
        let edited = !self.asked.contains_key(&ix) && self.edit_said(said, ix, text, cx);
        self.from_phone = false;
        if edited {
            return Ok(());
        }
        if idle {
            self.leave_phone();
        }
        Err(say!("発言を書き直せませんでした").into())
    }

    pub(crate) fn react_from_phone(
        &mut self,
        ix: usize,
        emoji: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.take_back(cx);
        if !matches!(self.items.get(ix), Some(Item::User(_) | Item::Assistant(_))) {
            return Err(say!("会話が変わりました。開き直してください").into());
        }
        if !crate::reactions::is_reaction(emoji) {
            return Err(crate::reactions::unknown(emoji));
        }
        self.toggle_reaction(ix, emoji, cx);
        Ok(())
    }

    pub(crate) fn hears_reactions(&self) -> bool {
        self.busy || self.reaction_wait.is_some()
    }

    fn answer_reactions(&mut self, cx: &mut Context<Self>) {
        self.reaction_wait = None;
        if self.heard_later.is_empty()
            || self.busy
            || (self.worker && !self.guest)
            || !self.db.read(cx).unlocked
        {
            return;
        }
        let place = if self.place.is_empty() {
            "ユーザーは、チャットを見ています。".to_owned()
        } else {
            self.place.clone()
        };
        if self.uses_room(cx) {
            self.tell_reactions(&place, cx);
        }
    }

    pub fn edit_message(&mut self, ix: usize, text: &str, cx: &mut Context<Self>) -> bool {
        let said = self.waiting_id(ix, cx);
        self.edit_said(said, ix, text, cx)
    }

    pub fn edit_said(
        &mut self,
        said: Option<u64>,
        ix: usize,
        text: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        let ix = said.and_then(|id| self.waiting_row(id, cx)).unwrap_or(ix);
        let Some(Item::User(old)) = self.items.get(ix) else {
            return false;
        };
        let Some(text) = chats::rewritten(old, text) else {
            return false;
        };
        if !self.db.read(cx).unlocked && !self.from_phone {
            return false;
        }
        if self.is_mirror() {
            if matches!(self.waiting_at(ix, cx), Some(Waiting::Parallel { .. })) {
                return false;
            }
            return self.ask_owner(cx, || Cmd::EditMessage {
                said,
                ix,
                text: text.to_owned(),
            });
        }
        let old = old.to_string();
        let waiting = self.waiting_at(ix, cx);
        if matches!(waiting, Some(Waiting::Parallel { .. })) || self.only_views(cx) {
            return false;
        }
        if self.uses_room(cx) {
            return match said {
                Some(id) => self.edit_said_in_room(id, text, cx),
                None => self.edit_in_room(ix, text, cx),
            };
        }
        self.items[ix] = Item::User(text.to_owned().into());
        self.edited.insert(ix);
        if let Some(waiting) = waiting {
            if let Waiting::Queued(at) = waiting {
                self.queued[at].text = text.to_owned();
            }
            if !self.auto {
                self.save_chat(cx);
            }
            cx.notify();
            return true;
        }
        let read = match self.edits.iter().position(|e| e.ix == ix) {
            Some(at) => self.edits.remove(at).old,
            None => old,
        };
        if read != text {
            self.edits.push(Edit {
                ix,
                old: read,
                new: text.to_owned(),
                phone: self.from_phone,
            });
            self.agent_wait.poke();
        }
        self.error = None;
        self.answer_edits(cx);
        cx.notify();
        true
    }

    fn answer_edits(&mut self, cx: &mut Context<Self>) -> bool {
        let unlocked = self.db.read(cx).unlocked;
        if self.busy || !self.edits.first().is_some_and(|e| unlocked || e.phone) {
            return false;
        }
        self.uses_room(cx) && self.carry_into_room(cx)
    }

    pub(crate) fn bot_react(
        &mut self,
        emoji: &str,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        let emoji = emoji.trim();
        if !crate::reactions::is_reaction(emoji) {
            return Err(crate::reactions::unknown(emoji));
        }
        let ix = self
            .last_read_user(cx)
            .ok_or(say!("リアクションを付けるユーザーの発言がありません"))?;
        chats::react_as_bot(self.reactions.entry(ix).or_default(), emoji);
        cx.notify();
        Ok(serde_json::json!({"reacted": emoji}).to_string())
    }

    pub fn open_choices(&self) -> Option<usize> {
        let waiting = if self.is_mirror() {
            self.copied.agent_waiting
        } else {
            self.agent_wait.waiting
        };
        if self.busy && !waiting {
            return None;
        }
        let items = self.shown_items();
        let ix = items.iter().rposition(|i| matches!(i, Item::Choices(_)))?;
        if !choices_follow_reply(items, ix) {
            return None;
        }
        let answered = items[ix..]
            .iter()
            .any(|i| matches!(i, Item::User(_) | Item::Refs(_) | Item::Files(_)));
        (!answered).then_some(ix)
    }

    fn is_deleted(&self, bot: &str, cx: &App) -> bool {
        let found = self.db.read(cx).store.ai_bot(bot);
        matches!(found, Err(malakt_core::Error::NotFound(_)))
    }

    pub fn bot_gone(&self, cx: &App) -> bool {
        (!self.shown_items().is_empty() || self.thread.is_some())
            && self
                .bot
                .as_deref()
                .is_some_and(|id| self.is_deleted(id, cx))
    }

    pub fn draft_owner(&self, cx: &App) -> Option<String> {
        match &self.bot {
            Some(id) => Some(id.clone()),
            None => self.main_bot(cx).map(|bot| bot.id).ok(),
        }
    }

    pub fn left_behind(&self, owner: &str, cx: &App) -> bool {
        self.draft_owner(cx).as_deref() != Some(owner) && !self.is_deleted(owner, cx)
    }

    pub(crate) fn holds_picks(&self) -> bool {
        let picked = |tasks: &[_], workspaces: &[_], comments: &[_]| {
            !(tasks.is_empty() && workspaces.is_empty() && comments.is_empty())
        };
        !self.files.is_empty()
            || picked(
                &self.attached,
                &self.attached_workspaces,
                &self.attached_comments,
            )
            || self.left_carried.values().any(|left| {
                !left.files.is_empty() || picked(&left.tasks, &left.workspaces, &left.comments)
            })
    }

    pub fn carried(&self) -> Option<Carried> {
        let about = self.chat_task.clone();
        let carried = Carried {
            tasks: self.attached.clone(),
            workspaces: self.attached_workspaces.clone(),
            comments: self.attached_comments.clone(),
            files: self.files.clone(),
            about: about.filter(|_| self.shown_items().is_empty()),
        };
        (carried != Carried::default()).then_some(carried)
    }

    pub fn carry(&mut self, carried: Carried, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::Carry {
            carried: carried.clone(),
        }) {
            return;
        }
        self.attached = carried.tasks;
        self.attached_workspaces = carried.workspaces;
        self.attached_comments = carried.comments;
        self.files = self.take_loaded(carried.files, cx);
        if self.items.is_empty() && carried.about.is_some() {
            self.chat_task = carried.about;
        }
        cx.notify();
    }

    fn leave_carried(
        &mut self,
        owner: Option<String>,
        carried: Option<Carried>,
        cx: &mut Context<Self>,
    ) {
        let Some(owner) = owner.filter(|owner| self.left_behind(owner, cx)) else {
            return;
        };
        if let Some(carried) = carried {
            self.left_carried.insert(owner, carried);
        }
        let now = self.draft_owner(cx);
        let own = now.and_then(|now| self.left_carried.remove(&now));
        if let Some(own) = own {
            self.carry(own, cx);
        }
    }

    pub fn choose_bot_again(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::ChooseBotAgain { id: id.to_owned() }) {
            return;
        }
        if !self.bot_gone(cx) || self.conv_live() || self.is_deleted(id, cx) {
            return;
        }
        self.bot = Some(id.to_owned());
        self.unsaved = true;
        self.error = None;
        if !self.worker && self.save_setting(BOT_SETTING, id, cx) && self.save_chat(cx) {
            self.unsaved = false;
            self.saved_chat = self.chat_mark();
        }
        cx.notify();
    }

    pub(crate) fn choose_bot_from_phone(
        &mut self,
        chat: &str,
        id: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let mut open: Vec<Entity<Session>> =
            self.guests.iter().map(|g| &g.session).cloned().collect();
        open.retain(|guest| guest.read(cx).conversation == chat);
        let here = self.conversation == chat;
        let live = here && self.conv_live() || open.iter().any(|g| g.read(cx).conv_live());
        if live || self.chat_running(chat) || self.running_session(chat, cx).is_some() {
            return Err(say!("会話が変わりました。開き直してください").to_owned());
        }
        let chosen = self.db.update(cx, |db, cx| {
            cx.notify();
            malakt_screens::native::talk::choose_bot(&mut db.store, chat, id)
        });
        chosen.map_err(|e| e.to_string())?;
        if let Some(info) = self.chats.iter_mut().find(|c| c.id == chat) {
            info.bot = Some(id.to_owned());
        }
        if here {
            self.bot = Some(id.to_owned());
            self.error = None;
        }
        for guest in open {
            guest.update(cx, |guest, cx| {
                guest.bot = Some(id.to_owned());
                guest.error = None;
                cx.notify();
            });
        }
        self.reread_room(chat, cx);
        cx.notify();
        Ok(())
    }

    pub fn current_bot(&self, cx: &App) -> Result<AiBot, String> {
        if self.bot_gone(cx) {
            return Err(tell(UNSENT_BOT_GONE).to_owned());
        }
        self.db
            .read(cx)
            .store
            .ai_bot_or_main(self.bot.as_deref())
            .map_err(|e| say!("AI bot を読めませんでした: {e}", e))
    }

    fn speaking_bot(&self, cx: &App) -> Result<AiBot, String> {
        if self.auto {
            self.main_bot(cx)
        } else {
            self.current_bot(cx)
        }
    }

    fn bot_actor(&self, via: malakt_core::Actor, cx: &App) -> malakt_core::Actor {
        match self.speaking_bot(cx) {
            Ok(bot) => via.by_bot(&bot.id, &bot.name),
            Err(_) => via,
        }
    }

    fn bot_env(&self, cx: &App) -> Option<(String, String)> {
        let bot = self.speaking_bot(cx).ok()?;
        Some((crate::mcp::ENV_BOT.to_owned(), bot.id))
    }

    fn agent_brief(
        &self,
        cli: malakt_ai::agent::Cli,
        shell: &malakt_ai::shell::Shell,
        cx: &App,
    ) -> Result<(String, Vec<String>), String> {
        let bot = self.speaking_bot(cx)?;
        let places = self.skill_places(cx);
        let ids: Vec<&str> = places.iter().map(String::as_str).collect();
        let store = &self.db.read(cx).store;
        let skills = tools::agent_skills(store, cli, shell, &ids, &self.config.staged)
            .map_err(|e| say!("スキルを読めませんでした: {e}", e))?;
        malakt_ai::stage::write_skills(&self.config.staged, skills.files)?;
        let brief = malakt_ai::agent::brief(&bot.name, &bot.instructions, &skills.text);
        Ok((brief, skills.dirs))
    }

    pub fn main_bot(&self, cx: &App) -> Result<AiBot, String> {
        self.db
            .read(cx)
            .store
            .main_ai_bot()
            .map_err(|e| say!("メインの bot を読めませんでした: {e}", e))
    }

    pub fn set_bot(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SetBot { id: id.to_owned() }) {
            return;
        }
        let (main, exists) = {
            let store = &self.db.read(cx).store;
            let main = store.main_ai_bot().map(|b| b.id).ok();
            (main, store.ai_bot(id).is_ok())
        };
        if !exists {
            self.error = Some(say!("AI bot {id} がありません", id).into());
            cx.notify();
            return;
        }
        let now = self.current_bot(cx).map(|b| b.id).ok();
        if now.as_deref() == Some(id) {
            return;
        }
        if !self.save_setting(BOT_SETTING, id, cx) {
            return;
        }
        let (owner, carried) = (self.draft_owner(cx), self.carried());
        if self.items.is_empty() && !self.busy && carried.is_some() {
            let gone = owner.as_deref().is_some_and(|id| self.is_deleted(id, cx));
            if !gone {
                self.carry(Carried::default(), cx);
                self.chat_task = None;
            }
        }
        if !self.items.is_empty() || self.busy {
            let of_bot = |c: &ChatInfo| c.bot.as_deref().or(main.as_deref()) == Some(id);
            let free = self
                .chats
                .iter()
                .find(|c| of_bot(c) && !self.chat_in_pane(&c.id, cx))
                .map(|c| c.id.clone());
            match free {
                Some(chat) => self.open_chat(&chat, cx),
                None => self.clear(cx),
            }
        }
        self.bot = Some(id.to_owned());
        if self.items.is_empty() {
            self.chat_ai = None;
        }
        self.leave_carried(owner, carried, cx);
        self.follow_bot(cx);
        self.save_index(cx);
        cx.notify();
    }

    pub fn choice(&self) -> Choice {
        Choice {
            provider: self.provider.as_str().to_owned(),
            model: self.model().to_owned(),
            effort: self.effort,
            shell: self
                .agent_profile
                .clone()
                .filter(|_| self.provider.is_agent()),
        }
    }

    pub fn provider_named(&self, name: &str) -> Option<Provider> {
        self.seats.provider_named(name)
    }

    pub fn bot_choice(&self, id: &str) -> Choice {
        self.seats.bot(id)
    }

    pub fn routine_choice(&self, id: &str) -> Option<Choice> {
        self.seats.routine(id)
    }

    pub fn choice_of(&self, provider: Provider, model: Option<&str>) -> Choice {
        let mut choice = self.seats.choice_of(provider, model);
        if provider.is_agent() && provider == self.provider {
            choice.shell = self.agent_profile.clone();
        }
        choice
    }

    pub fn choice_beside(&self, provider: Provider, now: Option<&Choice>) -> Choice {
        let mut choice = self.choice_of(provider, None);
        if provider.is_agent() {
            choice.shell = self.seats.shell_beside(provider, now, &self.agent_profile);
        }
        choice
    }

    pub fn shell_beside(&self, provider: Provider) -> Option<String> {
        match provider.is_agent() {
            true => self.choice_beside(provider, Some(&self.choice())).shell,
            false => self.agent_profile.clone(),
        }
    }

    pub fn on_agent(&self, choice: &Choice) -> bool {
        self.provider_named(&choice.provider)
            .is_some_and(|p| p.is_agent())
    }

    pub fn set_bot_choice(&mut self, id: &str, choice: Choice, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SetBotChoice {
            id: id.to_owned(),
            choice: choice.clone(),
        }) {
            return;
        }
        let set = self.with_seats(cx, |seats, store| seats.set_bot(store, id, choice));
        if set == Ok(None) {
            return;
        }
        let Some(Some(choice)) = self.kept(set, cx) else {
            return;
        };
        if self.own_choice().is_none() && self.current_bot(cx).is_ok_and(|b| b.id == id) {
            self.apply(&choice, cx);
        }
        cx.notify();
    }

    pub fn set_routine_choice(&mut self, id: &str, choice: Option<Choice>, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SetRoutineChoice {
            id: id.to_owned(),
            choice: choice.clone(),
        }) {
            return;
        }
        let set = self.with_seats(cx, |seats, store| seats.set_routine(store, id, choice));
        if self.changed(set, cx) {
            cx.notify();
        }
    }

    fn follow_bot(&mut self, cx: &mut Context<Self>) {
        if self.worker {
            return;
        }
        let choice = match self.chat_ai.clone() {
            Some(choice) => choice,
            None if !self.items.is_empty() => return,
            None => match self.current_bot(cx) {
                Ok(bot) => self.bot_choice(&bot.id),
                Err(_) => return,
            },
        };
        self.apply(&choice, cx);
    }

    fn bot_choice_for_old_chat(&mut self, cx: &App) {
        if self.chat_ai.is_some() || self.items.is_empty() {
            return;
        }
        if let Ok(bot) = self.current_bot(cx) {
            self.chat_ai = Some(self.bot_choice(&bot.id));
        }
    }

    fn apply(&mut self, choice: &Choice, cx: &mut Context<Self>) {
        let Some(provider) = self.provider_named(&choice.provider) else {
            return;
        };
        if self.choice() == *choice {
            return;
        }
        let moved = self.provider != provider || self.agent_profile != choice.shell;
        self.provider = provider;
        self.seats.keep_model(provider, &choice.model);
        self.effort = if provider.supports_effort() {
            choice.effort
        } else {
            Effort::Default
        };
        self.agent_profile = choice.shell.clone().filter(|_| provider.is_agent());
        if moved {
            self.listed.clear();
            self.restore_listed(cx);
            self.refresh_key(cx);
        } else {
            self.look_up_agent(false, cx);
        }
        cx.notify();
    }

    fn remember(&mut self, cx: &mut Context<Self>) {
        self.chat_ai = Some(self.choice());
        if self.worker {
            self.picked = true;
            return;
        }
        let Ok(bot) = self.current_bot(cx) else {
            return;
        };
        let choice = self.choice();
        let picked = self.with_seats(cx, |seats, store| {
            seats.pick_for_bot(store, &bot.id, choice)
        });
        self.changed(picked, cx);
    }

    pub(crate) fn skill_places(&self, cx: &App) -> Vec<String> {
        if !self.auto {
            let own = self.phone_workspace.as_ref().unwrap_or(&self.workspace);
            return own.clone().into_iter().collect();
        }
        let store = &self.db.read(cx).store;
        let tasks = self.auto_tasks.iter();
        tasks
            .filter_map(|(id, _)| store.task(id).ok()?.workspace_id)
            .collect()
    }

    fn skills(&self, window: Option<u64>, cx: &App) -> Result<(String, String), String> {
        let places = self.skill_places(cx);
        let ids: Vec<&str> = places.iter().map(String::as_str).collect();
        let (store, room) = (&self.db.read(cx).store, tools::skills_room(window));
        let fail = |e: malakt_core::Error| say!("スキルを読めませんでした: {e}", e);
        Ok((
            tools::global_skills(store, room).map_err(fail)?,
            tools::workspace_skills(store, &ids, room).map_err(fail)?,
        ))
    }

    pub(crate) fn follow_saved(&mut self, cx: &mut Context<Self>) {
        let store = &self.db.read(cx).store;
        let on = |row: settings::Switch| row.read(store).unwrap_or(row.standard);
        let arrange = on(settings::ARRANGE);
        let track = on(settings::TRACK);
        let browser_links = on(settings::BROWSER_LINKS);
        let auto_run = on(settings::AUTO_RUN);
        let watch = Watch::read(store, true);
        self.set_arrange(arrange, cx);
        self.set_track(track, cx);
        self.set_browser_links(browser_links, cx);
        self.set_auto_run(auto_run, cx);
        if let Ok(watch) = watch {
            self.set_watch(watch, cx);
        }
    }

    pub fn set_arrange(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SetArrange { on }) {
            return;
        }
        if self.arrange == on || !self.save_switch(settings::ARRANGE, on, cx) {
            return;
        }
        self.arrange = on;
        self.known = None;
        self.fresh = None;
        self.arrange_notes.clear();
        self.tasks_changed(cx);
        cx.notify();
    }

    pub fn retry_arrange(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::RetryArrange { id: id.to_owned() }) {
            return;
        }
        self.arrange_notes.remove(id);
        if let Some(known) = &mut self.known {
            known.remove(id);
        }
        self.fresh = None;
        self.tasks_changed(cx);
        cx.notify();
    }

    pub fn hold(&mut self, id: String, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::Hold { id: id.clone() }) {
            return;
        }
        if !self.holding.contains(&id) {
            self.holding.push(id);
        }
    }

    pub fn release(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::Release { id: id.to_owned() }) {
            return;
        }
        let before = self.holding.len();
        self.holding.retain(|held| held != id);
        if before != self.holding.len() {
            self.tasks_changed(cx);
        }
    }

    fn new_tasks(&self, all: Vec<(NewTask, bool)>) -> Vec<NewTask> {
        let Some(known) = &self.known else {
            return Vec::new();
        };
        all.into_iter()
            .filter(|(task, open)| *open && !self.holding.contains(&task.id) && unseen(known, task))
            .map(|(task, _)| task)
            .collect()
    }

    fn absorb(&mut self, waiting: &[String], cx: &App) {
        let Some(known) = &mut self.known else {
            return;
        };
        let Ok(all) = task_links(&self.db.read(cx).store) else {
            return;
        };
        self.fresh = None;
        for (task, _) in all {
            if !waiting.contains(&task.id) && !self.holding.contains(&task.id) {
                known.insert(
                    task.id.clone(),
                    task.links.iter().map(Linked::url).collect(),
                );
            }
        }
    }

    fn unseen_tasks(&mut self, cx: &App) -> Option<Vec<(NewTask, bool)>> {
        let db = self.db.clone();
        let store = &db.read(cx).store;
        let changed = self
            .fresh
            .as_ref()
            .and_then(|(seen, _)| match store.task_changes(*seen) {
                Ok((version, malakt_core::Changes::Tasks(ids))) => Some((version, ids)),
                _ => None,
            });
        if let (Some((version, ids)), Some(known)) = (changed, self.known.as_mut()) {
            let (_, mut fresh) = self.fresh.take()?;
            if ids.is_empty() {
                self.fresh = Some((version, fresh.clone()));
                return Some(fresh);
            }
            fresh.retain(|(task, _)| !ids.contains(&task.id));
            for id in &ids {
                let task = match store.task(id) {
                    Ok(task) => std::sync::Arc::new(task),
                    Err(malakt_core::Error::NotFound(_)) => {
                        known.remove(id);
                        continue;
                    }
                    Err(_) => return None,
                };
                let links = links_of(&task);
                let entry = new_task(task, links);
                let urls = || entry.0.links.iter().map(Linked::url).collect();
                if entry.0.synced {
                    known.insert(id.clone(), urls());
                } else if entry.0.copied {
                    known.entry(id.clone()).or_insert_with(urls);
                }
                if unseen(known, &entry.0) {
                    fresh.push(entry);
                }
            }
            fresh.sort_by(|(a, _), (b, _)| {
                (a.workspace_id.as_deref(), a.position, a.id.as_str()).cmp(&(
                    b.workspace_id.as_deref(),
                    b.position,
                    b.id.as_str(),
                ))
            });
            self.fresh = Some((version, fresh.clone()));
            return Some(fresh);
        }
        self.fresh = None;
        let all = match task_links(store) {
            Ok(all) => all,
            Err(_) => return None,
        };
        let version = store.tasks_version();
        let Some(known) = &mut self.known else {
            self.known = Some(
                all.into_iter()
                    .map(|(task, _)| {
                        (
                            task.id.clone(),
                            task.links.iter().map(Linked::url).collect(),
                        )
                    })
                    .collect(),
            );
            self.fresh = Some((version, Vec::new()));
            return None;
        };
        {
            let alive: HashSet<&str> = all.iter().map(|(task, _)| task.id.as_str()).collect();
            known.retain(|id, _| alive.contains(id.as_str()));
        }
        for (task, _) in all.iter().filter(|(task, _)| task.copied) {
            known
                .entry(task.id.clone())
                .or_insert_with(|| task.links.iter().map(Linked::url).collect());
        }
        for (task, _) in all.iter().filter(|(task, _)| task.synced) {
            known.insert(
                task.id.clone(),
                task.links.iter().map(Linked::url).collect(),
            );
        }
        let fresh: Vec<(NewTask, bool)> = all
            .into_iter()
            .filter(|(task, _)| unseen(known, task))
            .collect();
        self.fresh = Some((version, fresh.clone()));
        Some(fresh)
    }

    fn tasks_changed(&mut self, cx: &mut Context<Self>) {
        if !self.arrange {
            self.known = None;
            self.fresh = None;
            return;
        }
        if !self.db.read(cx).unlocked {
            return;
        }
        let all = match self.unseen_tasks(cx) {
            Some(all) => all,
            None => return,
        };
        let mut tasks = self.new_tasks(all);
        tasks.truncate(upkeep::MAX_TASKS);
        let before = self.arrange_notes.len();
        self.arrange_notes
            .retain(|id, _| !tasks.iter().any(|task| task.id == *id) || self.busy);
        if tasks.is_empty() {
            if before != self.arrange_notes.len() {
                cx.notify();
            }
            return;
        }
        let (provider, key) = self.auto_key(cx);
        match &key {
            KeyState::Unknown => {
                self.refresh_auto_key(cx);
            }
            KeyState::Missing | KeyState::Failed(_) => {
                let note: SharedString = match &key {
                    KeyState::Failed(e) => say!("API キーを読めませんでした: {e}", e).into(),
                    _ if provider == Provider::ChatGpt => {
                        say!("ChatGPT にサインインしていないので、AI はリンクを読み込めません")
                            .into()
                    }
                    _ => say!(
                        "{service} の API キーがないので、AI はリンクを読み込めません",
                        service = provider.label()
                    )
                    .into(),
                };
                let mut changed = before != self.arrange_notes.len();
                for task in tasks.iter().filter(|task| !task.links.is_empty()) {
                    changed |= self.arrange_notes.insert(task.id.clone(), note.clone())
                        != Some(note.clone());
                }
                if changed {
                    cx.notify();
                }
            }
            KeyState::Present { .. } => self.behind(cx, |this, cx| this.arrange_tasks(tasks, cx)),
        }
    }

    fn arrange_tasks(&mut self, tasks: Vec<NewTask>, cx: &mut Context<Self>) {
        self.begin_auto(
            RunKind::Arrange,
            tasks
                .iter()
                .map(|task| (task.id.clone(), task.title.clone().into()))
                .collect(),
        );
        self.arranging = tasks.iter().map(|task| task.id.clone()).collect();
        self.auto_shown = upkeep::Shown::of(tasks.iter().map(|task| &**task));
        if let Some(known) = &mut self.known {
            for task in &tasks {
                known.insert(
                    task.id.clone(),
                    task.links.iter().map(Linked::url).collect(),
                );
            }
            if let Some((_, fresh)) = &mut self.fresh {
                fresh.retain(|(task, _)| unseen(known, task));
            }
        }
        let ids = self.arranging.clone();
        let conv = self.conversation.clone();
        self.task = Some(cx.spawn(async move |this, cx| {
            let this = Live::at(this, conv);
            let result = Self::arrange_run(&this, tasks, cx).await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(misses) => {
                        if !misses.is_empty() {
                            let all: Vec<&str> =
                                misses.iter().map(|(_, _, why)| why.as_str()).collect();
                            this.auto_error = Some(all.join("\n\n").into());
                        }
                        this.arrange_notes
                            .extend(misses.into_iter().map(|(task, note, _)| (task, note)))
                    }
                    Err(error) => {
                        let full = say!("AI がタスクを整えられませんでした: {error}", error);
                        let note = brief_note(&full);
                        this.auto_error = Some(full.into());
                        this.items.push(Item::Error(note.clone()));
                        for id in ids {
                            this.arrange_notes.insert(id, note.clone());
                        }
                    }
                }
                this.finish();
                this.arrange_retry = true;
                cx.notify();
            });
        }));
        cx.notify();
    }

    async fn arrange_run(
        this: &Live,
        tasks: Vec<NewTask>,
        cx: &mut AsyncApp,
    ) -> Result<Vec<(String, SharedString, String)>, String> {
        let (config, place) = this
            .read_with(cx, |s, _| (s.config.clone(), s.place.clone()))
            .map_err(gone)?;
        let titles: Vec<String> = tasks
            .iter()
            .map(|t| say!("「{name}」", name = t.title))
            .collect();
        this.update(cx, |s, cx| {
            s.items.push(Item::Notice(
                say!(
                    "新しいタスク {titles} を AI が整えます。",
                    titles = titles.join(say!("、"))
                )
                .into(),
            ));
            cx.notify();
        })
        .map_err(gone)?;
        let targets: Vec<(&malakt_core::Task, &[Linked])> = tasks
            .iter()
            .map(|task| (&**task, task.links.as_slice()))
            .collect();
        let made = upkeep::arranging(&targets, async |link| {
            Self::fetch(this, &config, link, cx).await
        })
        .await;
        let notes: Vec<(String, SharedString, String)> = made
            .missed
            .into_iter()
            .map(|missed| (missed.task.clone(), missed.note().into(), missed.fault()))
            .collect();
        this.update(cx, |s, cx| {
            let shown = notes.iter().map(|(_, note, _)| Item::Error(note.clone()));
            s.items.extend(shown);
            cx.notify();
        })
        .map_err(gone)?;
        let Some(message) = made.message else {
            return Ok(notes);
        };
        let place = format!("{}。{place}", upkeep::ARRANGE_PLACE);
        Self::talk_apart(this, message, place, cx).await?;
        Ok(notes)
    }

    pub fn set_track(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SetTrack { on }) {
            return;
        }
        if self.track == on || !self.save_switch(settings::TRACK, on, cx) {
            return;
        }
        self.track = on;
        self.comment_mark = None;
        self.track_waiting.clear();
        self.track_timer = None;
        self.track_notes.clear();
        self.comments_changed(cx);
        cx.notify();
    }

    pub fn set_browser_links(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SetBrowserLinks { on }) {
            return;
        }
        if self.browser_links == on || !self.save_switch(settings::BROWSER_LINKS, on, cx) {
            return;
        }
        self.browser_links = on;
        cx.notify();
    }

    pub fn tracked_for(&self, task: &malakt_core::Task) -> Option<String> {
        let tracked = self.tracked.get(&task.id)?;
        tracked.made.label(task)
    }

    fn record_tracked(&mut self, before: malakt_core::Task, cx: &App) {
        let Ok(after) = self.db.read(cx).store.task(&before.id) else {
            return;
        };
        let before = match self.tracked.remove(&before.id) {
            Some(old) if old.made.after.updated_at == before.updated_at => old.made.before,
            _ => before,
        };
        let id = after.id.clone();
        let made = malakt_core::track::Tracked { before, after };
        if let Some(label) = made.label(&made.after) {
            let label = label.into();
            self.tracked.insert(id, Tracked { made, label });
        }
        while self.tracked.len() > MAX_TRACK_UNDO {
            let oldest = self
                .tracked
                .iter()
                .min_by_key(|(_, t)| t.made.after.updated_at)
                .map(|(id, _)| id.clone());
            match oldest {
                Some(id) => self.tracked.remove(&id),
                None => break,
            };
        }
    }

    pub fn retry_track(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::RetryTrack { id: id.to_owned() }) {
            return;
        }
        self.track_notes.remove(id);
        if !self.track_waiting.iter().any(|t| t == id) {
            self.track_waiting.push(id.to_owned());
        }
        self.track_timer = None;
        self.track_flush(cx);
        cx.notify();
    }

    pub fn undo_track(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::UndoTrack { id: id.to_owned() }) {
            return;
        }
        let Some(tracked) = self.tracked.remove(id) else {
            return;
        };
        let result = self.db.update(cx, |db, cx| {
            let draft = tracked.made.undone(&db.store.task(id)?);
            let task = db.store.update_task(id, &draft);
            cx.notify();
            task
        });
        if let Err(e) = result {
            self.error = Some(say!("元に戻せませんでした: {e}", e).into());
            self.tracked.insert(id.to_owned(), tracked);
        }
        cx.notify();
    }

    fn comments_changed(&mut self, cx: &mut Context<Self>) {
        if !self.track {
            self.comment_mark = None;
            return;
        }
        let db = self.db.read(cx);
        if !db.unlocked {
            return;
        }
        let Some((mark, seen)) = &self.comment_mark else {
            self.comment_mark = comment_mark(&db.store);
            return;
        };
        let Ok(mut changed) = db.store.comments_changed_since(*mark) else {
            return;
        };
        changed.retain(|(id, _, at)| at > mark || !seen.contains(id));
        let Some(latest) = changed.iter().map(|(_, _, at)| *at).max() else {
            return;
        };
        let mut seen = if latest == *mark {
            seen.clone()
        } else {
            Vec::new()
        };
        for (id, task, at) in changed {
            if at == latest {
                seen.push(id);
            }
            if !self.track_waiting.contains(&task) {
                self.track_waiting.push(task);
            }
        }
        self.comment_mark = Some((latest, seen));
        self.track_timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TRACK_DELAY).await;
            let _ = this.update(cx, |this, cx| this.track_flush(cx));
        }));
    }

    fn comment_calls(&mut self, cx: &mut Context<Self>) {
        if self.worker {
            return;
        }
        let db = self.db.read(cx);
        let now = malakt_core::now_ms();
        let Some((mark, seen)) = &self.call_mark else {
            match db.store.latest_comment_written(now).and_then(|latest| {
                let seen = db.store.comments_written_since(latest)?;
                let import = db.store.comments_imported(&[], &[])?;
                Ok(((latest, seen.into_iter().map(|c| c.id).collect()), import))
            }) {
                Ok((mark, import)) => {
                    self.call_mark = Some(mark);
                    self.import_seen = import.0;
                }
                Err(e) => {
                    self.error =
                        Some(say!("bot に向けたコメントを探せませんでした: {e}", e).into());
                }
            }
            return;
        };
        let (mark, seen) = (*mark, seen.clone());
        let written = match db.store.comments_written_since(mark) {
            Ok(written) => written,
            Err(e) => {
                self.error = Some(say!("bot に向けたコメントを探せませんでした: {e}", e).into());
                return;
            }
        };
        if written.iter().all(|c| seen.contains(&c.id)) {
            return;
        }
        let latest = written
            .iter()
            .map(|c| c.created_at)
            .filter(|&at| at <= now)
            .max()
            .unwrap_or(mark)
            .max(mark);
        let (new, old): (Vec<_>, Vec<_>) = written.into_iter().partition(|c| !seen.contains(&c.id));
        let seen = old
            .iter()
            .chain(&new)
            .filter(|c| c.created_at >= latest)
            .map(|c| c.id.clone())
            .collect();
        self.call_mark = Some((latest, seen));
        let mine: Vec<&malakt_core::Comment> = new
            .iter()
            .filter(|c| c.actor == malakt_core::Actor::Me)
            .collect();
        if mine.is_empty() || db.at_phone() {
            return;
        }
        let ids: Vec<String> = mine.iter().map(|c| c.id.clone()).collect();
        let imported = match db.store.comments_imported(&ids, &self.import_seen) {
            Ok((tokens, imported)) => {
                self.import_seen = tokens;
                imported
            }
            Err(e) => {
                self.error = Some(say!("bot に向けたコメントを探せませんでした: {e}", e).into());
                return;
            }
        };
        for comment in mine.into_iter().filter(|c| !imported.contains(&c.id)) {
            self.call_bots(comment, cx);
        }
    }

    fn call_bots(&mut self, comment: &malakt_core::Comment, cx: &mut Context<Self>) {
        let read = {
            let store = &self.db.read(cx).store;
            store.ai_bots().and_then(|bots| {
                let task = store.task(&comment.task_id)?;
                let calls = malakt_core::botcall::called_by(store, comment)?;
                Ok((bots, task, calls))
            })
        };
        let (bots, task, calls) = match read {
            Ok(read) => read,
            Err(e) => {
                self.call_failed(comment, &e.to_string(), cx);
                return;
            }
        };
        let phone = !self.db.read(cx).unlocked;
        for call in calls {
            let Some(bot) = bots.iter().find(|b| b.id == call.bot) else {
                continue;
            };
            let named = call.reach == malakt_core::botcall::Reach::Named;
            let queued = Queued {
                seq: 0,
                text: comment_prompt(&task.id, call.thread.as_deref(), named),
                place: format!(
                    "タスク「{}」のコメント（アプリが渡しました。ユーザーはチャットを見ていないことがあります）",
                    task.title
                ),
                attached: vec![(task.id.clone(), task.title.clone().into())],
                attached_workspaces: Vec::new(),
                attached_comments: vec![(
                    comment.id.clone(),
                    malakt_core::commentlink::label(&comment.body).into(),
                )],
                files: Vec::new(),
                shown: None,
                phone,
            };
            let after = After::Comment(CommentCall {
                bot: bot.name.clone(),
                bot_id: bot.id.clone(),
                task: task.id.clone(),
                title: task.title.clone(),
                comment: comment.id.clone(),
                named,
                workspace: task.workspace_id.clone(),
            });
            if let Some(ix) = self.comment_chat(&bot.id, &task.id, cx) {
                if !self.continue_comment_chat(ix, queued, &bot.name, after, cx) {
                    let why = self.error.take().map(|e| e.to_string()).unwrap_or_default();
                    self.call_failed(comment, &format!("{}: {why}", bot.name), cx);
                }
                continue;
            }
            if !self.start_errand(&queued, (&bot.id, &bot.name), after, None, cx) {
                let why = self.error.take().map(|e| e.to_string()).unwrap_or_default();
                self.call_failed(comment, &format!("{}: {why}", bot.name), cx);
            }
        }
        cx.notify();
    }

    fn comment_of(&self, chat: &str) -> Option<String> {
        self.chats
            .iter()
            .find(|c| c.id == chat)
            .and_then(|c| c.comment.clone())
    }

    fn comment_chat(&mut self, bot: &str, task: &str, cx: &mut Context<Self>) -> Option<usize> {
        let answers = |after: &Option<After>| matches!(after, Some(After::Comment(call)) if call.bot_id == bot && call.task == task);
        let kept = self.parallel.iter().rposition(|p| answers(&p.after));
        let chat = match kept {
            Some(ix) => self.parallel[ix].session.read(cx).conversation.clone(),
            None => self
                .chats
                .iter()
                .find(|c| c.comment.as_deref() == Some(task) && c.bot.as_deref() == Some(bot))?
                .id
                .clone(),
        };
        if chat == self.conversation
            || self.chat_running(&chat)
            || self.guest_at(&chat, cx).is_some()
        {
            return None;
        }
        if kept.is_some() {
            return kept;
        }
        self.thread_session(&chat, cx)?;
        self.parallel
            .iter()
            .position(|p| p.session.read(cx).conversation == chat)
    }

    fn continue_comment_chat(
        &mut self,
        ix: usize,
        queued: Queued,
        name: &str,
        after: After,
        cx: &mut Context<Self>,
    ) -> bool {
        let worker = self.parallel[ix].session.clone();
        let workspace = match &after {
            After::Comment(call) => call.workspace.clone(),
            _ => None,
        };
        let after = match (&self.parallel[ix].after, after) {
            (Some(After::Comment(old)), After::Comment(new)) if !self.parallel[ix].done => {
                After::Comment(CommentCall {
                    named: old.named || new.named,
                    ..new
                })
            }
            (_, after) => after,
        };
        let title = format!("{name}: {}", after.title());
        worker.update(cx, |w, _| {
            w.workspace = workspace;
            w.alone = true;
        });
        let p = &mut self.parallel[ix];
        let before = (p.after.replace(after.clone()), p.title.clone());
        p.title = title.clone().into();
        let sent = worker.update(cx, |w, cx| w.send_errand(&queued, &after, &title, cx));
        if !sent {
            let why = worker.read(cx).error.clone();
            let p = &mut self.parallel[ix];
            (p.after, p.title) = before;
            self.error = Some(
                say!(
                    "「{text}」を前の会話で送れませんでした{why}",
                    text = clip_chars(&queued.text, 20),
                    why = why.map(|e| format!(": {e}")).unwrap_or_default()
                )
                .into(),
            );
            return false;
        }
        let p = &mut self.parallel[ix];
        (p.branched, p.asked_by) = (false, None);
        if p.done {
            p.restart();
        }
        cx.notify();
        true
    }

    fn call_failed(&mut self, comment: &malakt_core::Comment, why: &str, cx: &mut Context<Self>) {
        let text = say!(
            "コメント「{comment}」を bot に渡せませんでした",
            comment = malakt_core::commentlink::label(&comment.body)
        );
        let dedupe = format!("comment:{}", malakt_core::new_id());
        let result = self.db.update(cx, |db, cx| {
            let made = db.store.add_bot_check_in_notice(&text, why, "", &dedupe);
            cx.notify();
            made
        });
        self.error = Some(match result {
            Ok(_) => format!("{text}: {why}").into(),
            Err(e) => say!(
                "{text}: {why}（通知にも出せませんでした: {e}）",
                text,
                why,
                e
            )
            .into(),
        });
        cx.notify();
    }

    pub(crate) fn comments_answered(&self) -> Vec<Value> {
        self.parallel
            .iter()
            .filter(|p| !p.done)
            .filter_map(|p| match &p.after {
                Some(After::Comment(call)) => {
                    Some(serde_json::json!({"task": call.task, "bot": call.bot_id}))
                }
                _ => None,
            })
            .collect()
    }

    pub fn answering(&self, task: &str) -> Vec<(&str, &str)> {
        self.parallel
            .iter()
            .filter(|p| !p.done)
            .filter_map(|p| match &p.after {
                Some(After::Comment(call)) if call.task == task => {
                    Some((call.bot_id.as_str(), call.bot.as_str()))
                }
                _ => None,
            })
            .collect()
    }

    fn track_flush(&mut self, cx: &mut Context<Self>) {
        if self.track_waiting.is_empty() {
            return;
        }
        let (_, key) = self.auto_key(cx);
        match &key {
            KeyState::Unknown => self.refresh_auto_key(cx),
            KeyState::Missing | KeyState::Failed(_) => self.track_waiting.clear(),
            KeyState::Present { .. } => {
                let (held, ready): (Vec<String>, Vec<String>) =
                    std::mem::take(&mut self.track_waiting)
                        .into_iter()
                        .partition(|id| self.is_tracking(id));
                self.track_waiting = ready;
                let take = self.track_waiting.len().min(upkeep::MAX_TASKS);
                let ids: Vec<String> = self.track_waiting.drain(..take).collect();
                self.track_waiting.extend(held);
                self.track_retry = !self.track_waiting.is_empty();
                if ids.is_empty() {
                    return;
                }
                self.behind(cx, |this, cx| this.track_tasks(ids, cx));
            }
        }
    }

    fn track_tasks(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        let tasks: Vec<(malakt_core::Task, Vec<malakt_core::Comment>)> = {
            let store = &self.db.read(cx).store;
            ids.iter()
                .filter_map(|id| {
                    let task = store.task(id).ok().filter(|t| t.status.is_open())?;
                    let comments = store.comments(id).ok().filter(|c| !c.is_empty())?;
                    Some((task, comments))
                })
                .collect()
        };
        if tasks.is_empty() {
            return;
        }
        self.begin_auto(
            RunKind::Track,
            tasks
                .iter()
                .map(|(task, _)| (task.id.clone(), task.title.clone().into()))
                .collect(),
        );
        self.tracking = tasks.iter().map(|(task, _)| task.id.clone()).collect();
        self.auto_shown = upkeep::Shown::of(tasks.iter().map(|(task, _)| task));
        for id in &self.tracking {
            self.track_notes.remove(id);
        }
        let ids = self.tracking.clone();
        let conv = self.conversation.clone();
        self.task = Some(cx.spawn(async move |this, cx| {
            let this = Live::at(this, conv);
            let result = Self::track_run(&this, tasks, cx).await;
            let _ = this.update(cx, |this, cx| {
                if let Err(error) = result {
                    let full = say!(
                        "AI がコメントからタスクを更新できませんでした: {error}",
                        error
                    );
                    let note = brief_note(&full);
                    this.auto_error = Some(full.into());
                    this.items.push(Item::Error(note.clone()));
                    for id in ids {
                        this.track_notes.insert(id, note.clone());
                    }
                }
                this.finish();
                cx.notify();
            });
        }));
        cx.notify();
    }

    async fn track_run(
        this: &Live,
        tasks: Vec<(malakt_core::Task, Vec<malakt_core::Comment>)>,
        cx: &mut AsyncApp,
    ) -> Result<(), String> {
        let place = this.read_with(cx, |s, _| s.place.clone()).map_err(gone)?;
        let titles: Vec<String> = tasks
            .iter()
            .map(|(t, _)| say!("「{name}」", name = t.title))
            .collect();
        let told = tasks.iter().map(|(task, said)| (task, said.as_slice()));
        let message = upkeep::tracking(told);
        this.update(cx, |s, cx| {
            s.items.push(Item::Notice(
                say!(
                    "{titles} のコメントから、AI がタスクを更新します。",
                    titles = titles.join(say!("、"))
                )
                .into(),
            ));
            cx.notify();
        })
        .map_err(gone)?;
        let place = format!("{}。{place}", upkeep::TRACK_PLACE);
        Self::talk_apart(this, message, place, cx).await
    }

    pub fn suggest_icon(&mut self, workspace: String, name: String, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SuggestIcon {
            workspace: workspace.clone(),
            name: name.clone(),
        }) {
            return;
        }
        if !self.db.read(cx).unlocked || self.provider.runs_cli() {
            return;
        }
        let config = self.config.clone();
        cx.spawn(async move |this, cx| {
            let this = Live::front(this);
            let result = Self::icon_run(&this, &config, &workspace, &name, cx).await;
            let _ = this.update(cx, |this, cx| {
                if let Err(error) = result {
                    let why = say!(
                        "「{name}」のアイコンを AI が選べませんでした: {error}",
                        name,
                        error
                    );
                    this.add_row(Item::failure(&why), cx);
                }
            });
        })
        .detach();
    }

    async fn icon_run(
        this: &Live,
        config: &AiConfig,
        workspace: &str,
        name: &str,
        cx: &mut AsyncApp,
    ) -> Result<(), String> {
        let (provider, model) = this
            .read_with(cx, |s, _| (s.provider, s.model().to_owned()))
            .map_err(gone)?;
        let found = {
            let config = config.clone();
            cx.background_executor()
                .spawn(async move { keys::lookup(&*config.keys, provider, |n| (config.env)(n)) })
                .await?
        };
        let Some((key, _)) = found else {
            return Ok(());
        };
        let turns = [Turn::User(upkeep::icon_asked(name))];
        let request = wire::Request {
            model: &model,
            effort: Effort::Default,
            system: upkeep::ICON_PROMPT,
            turns: &turns,
            tools: &[],
            fallbacks: false,
            prefix_ttl: None,
            media: Media::All,
            plan: false,
        };
        let conversation = malakt_core::new_id();
        let (_, reply) =
            Self::request(this, config, provider, &key, &conversation, request, cx).await?;
        if let Some(notice) = reply.notice {
            return Err(notice);
        }
        let icon = upkeep::icon_from(&reply.text)?;
        this.update(cx, |s, cx| {
            s.db.update(cx, |db, cx| {
                let Ok(current) = db.store.workspace(workspace) else {
                    return Ok(());
                };
                if current.name != name || current.icon.is_some() {
                    return Ok(());
                }
                db.store
                    .set_workspace_icon(workspace, Some(icon), current.color.as_deref())
                    .map_err(|e| e.to_string())?;
                cx.notify();
                Ok(())
            })
        })
        .map_err(gone)?
    }

    fn advise_routines(&mut self, cx: &mut Context<Self>) {
        if self.worker || self.is_mirror() || !self.db.read(cx).unlocked {
            return;
        }
        let claimed = self.db.update(cx, |db, _| db.store.claim_advice());
        let Ok(Some(routine)) = claimed else {
            self.expect_work(cx);
            return;
        };
        let config = self.config.clone();
        cx.spawn(async move |this, cx| {
            let this = Live::front(this).beside();
            let question = (routine.name.clone(), routine.prompt.clone());
            let system = malakt_ai::advice::PROMPT;
            let judged = Self::advice_run(&this, &config, system, question, cx).await;
            let _ = this.update(cx, |s, cx| {
                s.db.update(cx, |db, cx| {
                    match db.store.advised(&routine, judged.ok().flatten()) {
                        Ok(true) => cx.notify(),
                        Ok(false) => {}
                        Err(e) => eprintln!("{e}"),
                    }
                })
            });
        })
        .detach();
    }

    fn expect_work(&mut self, cx: &mut Context<Self>) {
        let claimed = self.db.update(cx, |db, _| db.store.claim_expects());
        let Ok(Some(wanted)) = claimed else {
            return;
        };
        let config = self.config.clone();
        cx.spawn(async move |this, cx| {
            let this = Live::front(this).beside();
            let question = (wanted.name.clone(), wanted.instruction.clone());
            let system = malakt_ai::advice::EXPECT_PROMPT;
            let judged = Self::advice_run(&this, &config, system, question, cx).await;
            let _ = this.update(cx, |s, cx| {
                s.db.update(cx, |db, _| {
                    let expects = judged.ok().flatten().map(|judged| judged.expects);
                    if let Err(e) = db.store.expects_judged(&wanted, expects) {
                        eprintln!("{e}");
                    }
                })
            });
        })
        .detach();
    }

    async fn advice_run(
        this: &Live,
        config: &AiConfig,
        system: &'static str,
        (name, instruction): (String, String),
        cx: &mut AsyncApp,
    ) -> Result<Option<malakt_core::advice::Judged>, String> {
        let (provider, model) = this
            .read_with(cx, |s, _| (s.provider, s.model().to_owned()))
            .map_err(gone)?;
        let found = {
            let config = config.clone();
            cx.background_executor()
                .spawn(async move { keys::lookup(&*config.keys, provider, |n| (config.env)(n)) })
                .await?
        };
        let Some((key, _)) = found else {
            return Ok(None);
        };
        let language = malakt_words::shown().code();
        let turns = [Turn::User(malakt_ai::advice::question(
            &name,
            &instruction,
            language,
        ))];
        let request = wire::Request {
            model: &model,
            effort: Effort::Default,
            system,
            turns: &turns,
            tools: &[],
            fallbacks: false,
            prefix_ttl: None,
            media: Media::All,
            plan: false,
        };
        let conversation = malakt_core::new_id();
        let (_, reply) =
            Self::request(this, config, provider, &key, &conversation, request, cx).await?;
        Ok(malakt_ai::advice::read(&reply.text))
    }

    pub fn set_auto_run(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SetAutoRun { on }) {
            return;
        }
        if self.auto_run == on || !self.save_switch(settings::AUTO_RUN, on, cx) {
            return;
        }
        self.auto_run = on;
        if on && self.pending.is_some() {
            self.answer(Decision::Allow, cx);
        }
        cx.notify();
    }

    fn catch_jobs(&mut self, cx: &mut Context<Self>) {
        let waiting = match self.db.read(cx).store.catch_jobs() {
            Ok(jobs) => jobs.iter().any(|job| !job.failed),
            Err(e) => {
                let text: SharedString = say!("外部通知の実行を読めませんでした: {e}", e).into();
                if self.error.as_ref() != Some(&text) {
                    self.error = Some(text);
                    cx.notify();
                }
                return;
            }
        };
        if !waiting {
            return;
        }
        if self.auto_key(cx).1 == KeyState::Unknown {
            self.refresh_auto_key(cx);
            return;
        }
        let job = match self.db.update(cx, |db, _| db.store.take_catch()) {
            Ok(Some(job)) => job,
            Ok(None) => return,
            Err(e) => {
                self.error = Some(say!("外部通知の実行を読めませんでした: {e}", e).into());
                cx.notify();
                return;
            }
        };
        self.behind(cx, |this, cx| this.catch_job(job, cx));
    }

    fn catch_job(&mut self, job: malakt_core::catch::CatchJob, cx: &mut Context<Self>) {
        self.begin_auto(RunKind::Catch, Vec::new());
        let (provider, key) = self.auto_key(cx);
        let missing = match &key {
            KeyState::Present { .. } => None,
            KeyState::Failed(e) => Some(say!("API キーを読めませんでした: {e}", e)),
            _ => Some(NoKey::Notice.text(provider)),
        };
        if let Some(error) = missing {
            self.catch_failed(&job, error);
            self.finish();
            cx.notify();
            return;
        }
        let conv = self.conversation.clone();
        self.task = Some(cx.spawn(async move |this, cx| {
            let this = Live::at(this, conv);
            let result = Self::catch_run(&this, &job, cx).await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Err(error) => this.catch_failed(&job, error),
                    Ok(()) => {
                        if let Err(e) = this.db.update(cx, |db, _| db.store.finish_catch(&job.id)) {
                            this.error = Some(
                                say!(
                                    "「{rule}」の通知の実行済みの印を付けられませんでした: {e}",
                                    rule = job.rule,
                                    e
                                )
                                .into(),
                            );
                        }
                    }
                }
                this.finish();
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn catch_failed(&mut self, job: &malakt_core::catch::CatchJob, error: String) {
        let full = job.failure(&error);
        let note = brief_note(&full);
        self.auto_error = Some(full.into());
        self.items.push(Item::Error(note));
    }

    async fn catch_run(
        this: &Live,
        job: &malakt_core::catch::CatchJob,
        cx: &mut AsyncApp,
    ) -> Result<(), String> {
        let message = malakt_core::catch::prompt(job);
        this.update(cx, |s, cx| {
            s.items.push(Item::Notice(
                say!("「{app}」の通知を受け取りました。外部通知のルール「{rule}」の指示を実行します。", app = job.caught.app, rule = job.rule)
                .into(),
            ));
            cx.notify();
        })
        .map_err(gone)?;
        let expecting = Some((Trigger::Catch, job.prompt.clone()));
        let place = malakt_core::catch::PLACE.to_owned();
        Self::talk_expecting(this, message, place, expecting, cx).await
    }

    fn repeat_jobs(&mut self, cx: &mut Context<Self>) {
        let waiting = match self.db.read(cx).store.repeat_ai_jobs() {
            Ok(jobs) => jobs.iter().any(|job| !job.failed),
            Err(e) => {
                let text: SharedString = say!("AI に頼むことを読めませんでした: {e}", e).into();
                if self.error.as_ref() != Some(&text) {
                    self.error = Some(text);
                    cx.notify();
                }
                return;
            }
        };
        if !waiting {
            return;
        }
        if self.auto_key(cx).1 == KeyState::Unknown {
            self.refresh_auto_key(cx);
            return;
        }
        let job = match self.db.update(cx, |db, _| db.store.take_repeat_ai()) {
            Ok(Some(job)) => job,
            Ok(None) => return,
            Err(e) => {
                self.error = Some(say!("AI に頼むことを読めませんでした: {e}", e).into());
                cx.notify();
                return;
            }
        };
        self.behind(cx, |this, cx| this.repeat_job(job, cx));
    }

    fn repeat_job(&mut self, job: malakt_core::repeat::AiJob, cx: &mut Context<Self>) {
        self.begin_auto(
            RunKind::Repeat,
            vec![(job.task_id.clone(), job.title.clone().into())],
        );
        let (provider, key) = self.auto_key(cx);
        let missing = match &key {
            KeyState::Present { .. } => None,
            KeyState::Failed(e) => Some(say!("API キーを読めませんでした: {e}", e)),
            _ => Some(NoKey::Instruction.text(provider)),
        };
        if let Some(error) = missing {
            self.repeat_failed(&job, error, cx);
            self.finish();
            cx.notify();
            return;
        }
        let conv = self.conversation.clone();
        self.task = Some(cx.spawn(async move |this, cx| {
            let this = Live::at(this, conv);
            let result = Self::repeat_run(&this, &job, cx).await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Err(error) => this.repeat_failed(&job, error, cx),
                    Ok(()) => {
                        if let Err(e) = this
                            .db
                            .update(cx, |db, _| db.store.finish_repeat_ai(&job.task_id))
                        {
                            this.error = Some(
                                say!(
                                    "「{title}」の実行済みの AI への指示を消せませんでした: {e}",
                                    title = job.title,
                                    e
                                )
                                .into(),
                            );
                        }
                    }
                }
                this.finish();
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn repeat_failed(
        &mut self,
        job: &malakt_core::repeat::AiJob,
        error: String,
        cx: &mut Context<Self>,
    ) {
        let full = say!("「{title}」の定期実行: {error}", title = job.title, error);
        let note = brief_note(&full);
        self.auto_error = Some(full.into());
        self.items.push(Item::Error(note));
        if let Err(e) = self.db.update(cx, |db, _| {
            db.store.fail_repeat_ai(&job.task_id, &job.prompt)
        }) {
            self.error = Some(
                say!(
                    "「{title}」の AI への指示を残せませんでした: {e}",
                    title = job.title,
                    e
                )
                .into(),
            );
        }
    }

    async fn repeat_run(
        this: &Live,
        job: &malakt_core::repeat::AiJob,
        cx: &mut AsyncApp,
    ) -> Result<(), String> {
        let message = job.message(true);
        this.update(cx, |s, cx| {
            s.unwatched = true;
            s.items.push(Item::Notice(
                say!(
                    "繰り返しのタスク「{title}」の回を作りました。AI が指示を実行します。",
                    title = job.title
                )
                .into(),
            ));
            cx.notify();
        })
        .map_err(gone)?;
        Self::talk_apart(this, message, pulse::REPEAT_PLACE.to_owned(), cx).await
    }

    pub fn set_watch(&mut self, watch: Watch, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SetWatch {
            watch: watch.clone(),
        }) {
            return;
        }
        if !WATCH_MINUTES.contains(&watch.minutes) || watch.instruction.trim().is_empty() {
            self.error = Some(say!("定期チェックの間隔と指示を入れてください").into());
            cx.notify();
            return;
        }
        if watch == self.watch {
            return;
        }
        let saved = self.save_switch(settings::WATCH, watch.enabled, cx)
            && self.save_setting(settings::WATCH_EVERY, &watch.minutes.to_string(), cx)
            && self.save_setting(settings::WATCH_ASK, watch.instruction.trim(), cx);
        if !saved {
            return;
        }
        want_expects(cx);
        self.watch = Watch {
            instruction: watch.instruction.trim().to_owned(),
            ..watch
        };
        self.restart_watch(cx);
        cx.notify();
    }

    fn start_check_ins(&mut self, cx: &mut Context<Self>) {
        self.check_in_timer = Some(cx.spawn(async move |this, cx| loop {
            let alive = this.update(cx, |s, cx| {
                let now = chrono::DateTime::from_timestamp(s.watch_now(cx), 0)
                    .map(|t| t.with_timezone(&chrono::Local));
                if let Some(now) = now.filter(|_| !s.db.read(cx).at_phone()) {
                    let (day, time) = (now.format("%Y-%m-%d"), now.format("%H:%M"));
                    s.check_in_at(&day.to_string(), &time.to_string(), cx);
                    s.run_routines(&format!("{day} {time}"), cx);
                    s.watch_branches(cx);
                    s.hand_task_events(cx);
                }
            });
            if alive.is_err() {
                break;
            }
            cx.background_executor().timer(WATCH_TICK).await;
        }));
    }

    pub fn check_in_at(&mut self, day: &str, time: &str, cx: &mut Context<Self>) -> usize {
        if self.worker {
            return 0;
        }
        let mut started = 0;
        loop {
            let begun = self
                .db
                .update(cx, |db, _| db.store.take_check_in(day, time, |_, _| true));
            let bot = match begun {
                Ok(Some(bot)) => bot,
                Ok(None) => break,
                Err(e) => {
                    self.error = Some(say!("bot の声かけを始められませんでした: {e}", e).into());
                    cx.notify();
                    break;
                }
            };
            let queued = Queued {
                seq: 0,
                text: pulse::check_in_message(),
                place: self.place.clone(),
                attached: Vec::new(),
                attached_workspaces: Vec::new(),
                attached_comments: Vec::new(),
                files: Vec::new(),
                shown: None,
                phone: false,
            };
            let after = After::CheckIn(bot.name.clone());
            if self.start_errand(&queued, (&bot.id, &bot.name), after, None, cx) {
                started += 1;
            }
        }
        if started > 0 {
            cx.notify();
        }
        started
    }

    pub fn watch_branches(&mut self, cx: &mut Context<Self>) {
        if self.worker {
            return;
        }
        let routines = match self.db.read(cx).store.watched_routines() {
            Ok(routines) => routines,
            Err(e) => {
                self.error = Some(say!("ルーティンを読めませんでした: {error}", error = e).into());
                cx.notify();
                return;
            }
        };
        let now = self.watch_now(cx);
        for routine in routines {
            if !self.looked.due(&routine.look_key(), now) {
                continue;
            }
            if !routine.watch.is_empty() {
                self.watch_plugin(routine, cx);
                continue;
            }
            let spec = (self.head_command)(&routine.repo, &routine.branch);
            let reading = cx.background_executor().spawn(async move {
                match shell::run(&spec) {
                    Ok((Some(0), stdout, _)) => {
                        malakt_core::routine::parse_head(&stdout).map_err(|e| e.to_string())
                    }
                    Ok((_, _, all)) => Err(clip_tail(all.trim(), 500).to_string()),
                    Err(e) => Err(e.to_string()),
                }
            });
            cx.spawn(async move |this, cx| {
                let read = reading.await;
                let _ = this.update(cx, |s, cx| s.branch_read(&routine, read, cx));
            })
            .detach();
        }
    }

    fn watch_plugin(&mut self, routine: malakt_core::routine::Routine, cx: &mut Context<Self>) {
        let asked = self.ask_plugin_watch(&routine.watch, cx);
        cx.spawn(async move |this, cx| {
            let read = async {
                let told = answer_plugin(&this, cx, asked?).await?;
                malakt_plugins::watch_state(&told)
            }
            .await;
            let read = match read {
                Ok(None) => return,
                Ok(Some(state)) => Ok(state),
                Err(why) => Err(why),
            };
            let _ = this.update(cx, |s, cx| s.branch_read(&routine, read, cx));
        })
        .detach();
    }

    pub fn hand_task_events(&mut self, cx: &mut Context<Self>) {
        if self.worker {
            return;
        }
        let plugins = crate::plugins::get(cx).clone();
        let due = self
            .db
            .update(cx, |db, _| plugin_events::due(&mut db.store, &plugins));
        let due = match due {
            Ok(due) => due,
            Err(e) => {
                self.error = Some(say!("タスクの変化を読めませんでした: {e}", e).into());
                cx.notify();
                return;
            }
        };
        for delivery in due {
            let key = (delivery.plugin.clone(), delivery.kind);
            if self.handing.insert(key) {
                self.hand_delivery(delivery, cx);
            }
        }
    }

    fn hand_delivery(&mut self, delivery: Delivery, cx: &mut Context<Self>) {
        let asked = self.ask_plugin_event(&delivery, cx);
        cx.spawn(async move |this, cx| {
            let ran = async { answer_plugin(&this, cx, asked?).await.map(|_| ()) }.await;
            let _ = this.update(cx, |s, cx| {
                s.handing.remove(&(delivery.plugin.clone(), delivery.kind));
                let kept = s.db.update(cx, |db, cx| {
                    let kept = plugin_events::done(&mut db.store, &delivery, &ran);
                    cx.notify();
                    kept
                });
                if let Err(e) = kept {
                    s.error = Some(say!("タスクの変化を読めませんでした: {e}", e).into());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn ask_plugin_event(&self, delivery: &Delivery, cx: &App) -> Result<Asking, String> {
        let plugin = crate::plugins::get(cx).by_hash(&delivery.hash)?;
        let export = malakt_plugins::EXPORT_EVENT;
        let rx = malakt_plugins::run::start(plugin, &delivery.hash, export, &delivery.input)?;
        let permissions = permit::granted(plugin, export);
        Ok((delivery.name.clone(), permissions, rx))
    }

    fn ask_plugin_watch(&self, key: &str, cx: &App) -> Result<Asking, String> {
        let plugins = crate::plugins::get(cx);
        let (plugin, watch) = plugins.watch(key)?;
        let approved = plugins.approved_hash(plugin)?;
        let settings = crate::plugin_views::values(&self.db.read(cx).store, plugin)?;
        let input = serde_json::json!({"watch": watch, "settings": settings});
        let export = malakt_plugins::EXPORT_WATCH;
        let rx = malakt_plugins::run::start(plugin, &approved, export, &input)?;
        let permissions = permit::granted(plugin, export);
        Ok((plugin.manifest.name.clone(), permissions, rx))
    }

    fn branch_read(
        &mut self,
        routine: &malakt_core::routine::Routine,
        read: Result<String, String>,
        cx: &mut Context<Self>,
    ) {
        let seen = read.and_then(|head| {
            self.db.update(cx, |db, cx| {
                let moved = db.store.see_head(routine, &head);
                if matches!(moved, Ok(true)) {
                    cx.notify();
                }
                moved.map_err(|e| e.to_string())
            })
        });
        match seen {
            Ok(true) => {
                self.run_routines(&malakt_core::view::now(), cx);
            }
            Ok(false) => {}
            Err(why) => {
                let text = match routine.watch.is_empty() {
                    true => say!(
                        "{repo} の {branch} を確認できませんでした",
                        repo = routine.repo,
                        branch = routine.branch
                    ),
                    false => say!("{watch} を確認できませんでした", watch = routine.watch),
                };
                let dedupe = format!("branch:{}:{why}", routine.id);
                let told = self.db.update(cx, |db, cx| {
                    let made = db.store.add_bot_check_in_notice(&text, &why, "", &dedupe);
                    cx.notify();
                    made
                });
                if let Err(e) = told {
                    self.error = Some(
                        say!(
                            "{text}: {why}（通知にも出せませんでした: {e}）",
                            text,
                            why,
                            e
                        )
                        .into(),
                    );
                    cx.notify();
                }
            }
        }
    }

    pub fn run_routines(&mut self, now: &str, cx: &mut Context<Self>) -> usize {
        if self.worker {
            return 0;
        }
        let mut started = 0;
        loop {
            let waiting = self.hooks_that_wait(cx);
            match self.db.read(cx).store.routine_due(now) {
                Ok(true) => {}
                Ok(false) => break,
                Err(e) => {
                    self.error = Some(say!("ルーティンの時刻を読めませんでした: {e}", e).into());
                    cx.notify();
                    break;
                }
            }
            let claimed = self.db.update(cx, |db, cx| {
                let claimed = db
                    .store
                    .claim_routine_unless(now, |_, r| waiting.contains(&r.id));
                cx.notify();
                claimed
            });
            match claimed {
                Ok(Some(routine)) => {
                    if self.start_routine(&routine, cx) {
                        started += 1;
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    self.error = Some(say!("ルーティンを始められませんでした: {e}", e).into());
                    cx.notify();
                    break;
                }
            }
        }
        if started > 0 {
            cx.notify();
        }
        started
    }

    fn hooks_that_wait(&mut self, cx: &mut Context<Self>) -> HashSet<String> {
        let all = self.db.read(cx).store.all_routines();
        let hooked: Vec<_> = all
            .unwrap_or_default()
            .into_iter()
            .filter(|r| r.hook)
            .collect();
        hooked
            .into_iter()
            .filter(|r| self.usual_busy(&r.bot_id, cx))
            .map(|r| r.id)
            .collect()
    }

    fn usual_chat(&self, bot: &str, cx: &App) -> Option<String> {
        let store = &self.db.read(cx).store;
        let main = store.main_ai_bot().map(|b| b.id).ok();
        let is = |own: Option<&str>| own.or(main.as_deref()) == Some(bot);
        if is(self.bot.as_deref()) {
            let locked = self.locked_chat.as_ref().map(|locked| locked.id.clone());
            return Some(locked.unwrap_or_else(|| self.conversation.clone()));
        }
        let mut open = self.guests.iter().filter(|g| g.views > 0);
        let pane = open.find_map(|g| {
            let g = g.session.read(cx);
            (g.thread.is_none() && is(g.bot.as_deref())).then(|| g.conversation.clone())
        });
        pane.or_else(|| chats::usual(store, bot).ok().flatten())
    }

    fn usual_busy(&mut self, bot: &str, cx: &mut Context<Self>) -> bool {
        let Some(chat) = self.usual_chat(bot, cx) else {
            return false;
        };
        let locked = self.locked_chat.as_ref();
        if locked.is_some_and(|locked| locked.id == chat) || self.chat_running(&chat) {
            return true;
        }
        if follow::talks(cx).is_some_and(|talks| !talks.rooms.rests(&chat)) {
            return true;
        }
        if chat == self.conversation {
            return self.conv_live() || self.auto || self.own_command;
        }
        let guests = self.guests.iter().map(|g| &g.session);
        let parallel = self.parallel.iter().filter(|p| !p.done).map(|p| &p.session);
        guests
            .chain(parallel)
            .map(|s| s.read(cx))
            .any(|s| s.conversation == chat && s.conv_live())
    }

    fn post_hooked(
        &mut self,
        routine: &malakt_core::routine::Routine,
        bot: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let store = &self.db.read(cx).store;
        let text = routine.hooked_message(store).map_err(|e| e.to_string())?;
        let place = routine.hooked_place(store).map_err(|e| e.to_string())?;
        let refs = match &routine.workspace_id {
            Some(id) => {
                let name = store.workspace(id).map_err(|e| e.to_string())?.name;
                vec![(id.clone(), SharedString::from(name))]
            }
            None => Vec::new(),
        };
        let (_, refs) = self.read_attached(&[], &refs, &[], cx)?;
        let refs = item_json(&Item::Refs(refs))["refs"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let chat = self.usual_chat(bot, cx).unwrap_or_else(malakt_core::new_id);
        self.guests
            .retain(|g| g.views > 0 || g.session.read(cx).conversation != chat);
        self.parallel
            .retain(|p| !p.done || p.session.read(cx).conversation != chat);
        let held = self.holder(&chat, cx);
        if held.is_none() {
            self.hold_behind(&chat, bot, cx)?;
        }
        let holder = held.unwrap_or_else(|| cx.entity());
        let choice = self.routine_choice(&routine.id);
        let message = malakt_ai::talk::Message {
            text,
            place,
            refs,
            workspace: routine.workspace_id.clone(),
            errand: Some(malakt_ai::talk::Errand {
                asked: Some(malakt_ai::talk::AskedBy {
                    name: routine.title(),
                    ..Default::default()
                }),
                title: routine.title(),
                hooked: true,
                ..Default::default()
            }),
            ..Default::default()
        };
        self.db
            .update(cx, |db, _| db.store.start_hooked(&chat, &routine.id))
            .map_err(|e| e.to_string())?;
        let say =
            |s: &mut Session, cx: &mut Context<Session>| s.say_hooked(bot, message, choice, cx);
        let sent = if holder == cx.entity() {
            let sent = self.in_conv(&chat, false, cx, say);
            sent.unwrap_or_else(|| Err(say!("会話を始められませんでした").to_owned()))
        } else {
            holder.update(cx, say)
        };
        if let Err(why) = sent {
            self.background
                .retain(|conv| conv.conversation != chat || conv.room.is_some() || conv.busy);
            return Err(why);
        }
        self.follow_room(&chat, cx);
        let words = routine.prompt.split_whitespace();
        let excerpt = words.collect::<Vec<_>>().join(" ");
        let title = pulse::routine_notice(
            &self
                .db
                .read(cx)
                .store
                .ai_bot(bot)
                .map_err(|e| e.to_string())?
                .name,
            &routine.name,
            false,
        );
        let dedupe = format!("routine:{}", malakt_core::new_id());
        self.db
            .update(cx, |db, cx| {
                let made = db
                    .store
                    .add_bot_check_in_notice(&title, &excerpt, &chat, &dedupe);
                cx.notify();
                made
            })
            .map(drop)
            .map_err(|e| say!("「{text}」を通知に出せませんでした: {e}", text = title, e))
    }

    fn hold_behind(&mut self, chat: &str, bot: &str, cx: &mut Context<Self>) -> Result<(), String> {
        let saved = self.read_talk(chat, cx).map_err(|e| e.to_string())?;
        let saved: Option<Value> = saved
            .map(|text| serde_json::from_str(&text))
            .transpose()
            .map_err(|e| e.to_string())?;
        let task = self
            .chats
            .iter()
            .find(|c| c.id == chat)
            .and_then(|c| c.task.clone().map(|task| (task, c.title.clone())));
        let mut conv = Conv::new(Some(bot.to_owned()), self.turn_shell.clone());
        conv.conversation = chat.to_owned();
        conv.chat_task = task;
        self.swap_conv(&mut conv);
        if let Some(saved) = &saved {
            self.load_chat(saved);
            self.settle();
            self.saved_chat = self.chat_mark();
        }
        self.swap_conv(&mut conv);
        self.background.push(conv);
        Ok(())
    }

    fn start_routine(
        &mut self,
        routine: &malakt_core::routine::Routine,
        cx: &mut Context<Self>,
    ) -> bool {
        match self.db.read(cx).store.webhook_run(routine) {
            Ok(true) => {
                return match self.post_hooked(routine, &routine.bot_id, cx) {
                    Ok(()) => true,
                    Err(why) => {
                        self.routine_failed(&routine.name, &why, cx);
                        false
                    }
                };
            }
            Ok(false) => {}
            Err(e) => {
                self.routine_failed(&routine.name, &e.to_string(), cx);
                return false;
            }
        }
        let read = {
            let store = &self.db.read(cx).store;
            store.ai_bot(&routine.bot_id).and_then(|bot| {
                let workspace = match &routine.workspace_id {
                    Some(id) => Some(store.workspace(id)?),
                    None => None,
                };
                Ok((bot, workspace, routine.place(store)?))
            })
        };
        let (bot, workspace, place) = match read {
            Ok(read) => read,
            Err(e) => {
                self.routine_failed(&routine.name, &e.to_string(), cx);
                return false;
            }
        };
        let queued = Queued {
            seq: 0,
            text: routine.message(true),
            place,
            attached: Vec::new(),
            attached_workspaces: workspace
                .iter()
                .map(|w| (w.id.clone(), w.name.clone().into()))
                .collect(),
            attached_comments: Vec::new(),
            files: Vec::new(),
            shown: None,
            phone: false,
        };
        let after = After::Routine {
            bot: bot.name.clone(),
            name: routine.name.clone(),
            workspace: routine.workspace_id.clone(),
        };
        let choice = self.routine_choice(&routine.id);
        if self.start_errand(&queued, (&bot.id, &bot.name), after, choice, cx) {
            return true;
        }
        let why = self.error.take().map(|e| e.to_string()).unwrap_or_default();
        self.routine_failed(&routine.name, &why, cx);
        false
    }

    fn routine_failed(&mut self, name: &str, why: &str, cx: &mut Context<Self>) {
        let text = say!("ルーティン「{name}」を始められませんでした", name);
        let dedupe = format!("routine:{}", malakt_core::new_id());
        let result = self.db.update(cx, |db, cx| {
            let made = db.store.add_bot_check_in_notice(&text, why, "", &dedupe);
            cx.notify();
            made
        });
        self.error = Some(match result {
            Ok(_) => format!("{text}: {why}").into(),
            Err(e) => say!(
                "{text}: {why}（通知にも出せませんでした: {e}）",
                text,
                why,
                e
            )
            .into(),
        });
        cx.notify();
    }

    pub fn run_routine_now(&mut self, id: &str, cx: &mut Context<Self>) -> Result<(), String> {
        if self.ask_owner(cx, || Cmd::RunRoutineNow { id: id.to_owned() }) {
            return Ok(());
        }
        let asked = self.db.update(cx, |db, cx| {
            let asked = db.store.run_routine_now(id);
            cx.notify();
            asked
        });
        asked.map_err(|e| e.to_string())?;
        self.run_routines(&malakt_core::view::now(), cx);
        Ok(())
    }

    pub fn running_routines(&self) -> Vec<&str> {
        self.parallel
            .iter()
            .filter(|p| !p.done)
            .filter_map(|p| match &p.after {
                Some(After::Routine { name, .. }) => Some(name.as_str()),
                _ => None,
            })
            .collect()
    }

    fn restart_watch(&mut self, cx: &mut Context<Self>) {
        self.watch_timer = None;
        if !self.watch.enabled {
            return;
        }
        self.watch_timer = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(WATCH_TICK).await;
            let alive = this.update(cx, |s, cx| {
                if s.watch_due(cx) {
                    s.check_github(cx);
                }
            });
            if alive.is_err() {
                break;
            }
        }));
    }

    fn watch_now(&self, cx: &App) -> i64 {
        let (wall, at) = self.watch_epoch;
        let passed = cx.background_executor().now().saturating_duration_since(at);
        unix_now().max(wall + passed.as_secs() as i64)
    }

    fn watch_last(&self, cx: &App) -> Option<i64> {
        watched::last(&self.db.read(cx).store)
    }

    fn watch_due(&self, cx: &App) -> bool {
        !self.db.read(cx).at_phone() && self.watch.due(self.watch_last(cx), self.watch_now(cx))
    }

    pub fn check_github(&mut self, cx: &mut Context<Self>) -> bool {
        if self.auto_kind_running(RunKind::Watch) {
            return false;
        }
        if self.ask_owner(cx, || Cmd::CheckGithub) {
            return true;
        }
        let mut started = false;
        self.behind(cx, |this, cx| started = this.check_github_now(cx));
        started
    }

    fn check_github_now(&mut self, cx: &mut Context<Self>) -> bool {
        let now = self.watch_now(cx);
        let last = self.watch_last(cx);
        if !self.keep(cx, |store| watched::start(store, now).map(drop)) {
            return false;
        }
        self.begin_auto(RunKind::Watch, Vec::new());
        let conv = self.conversation.clone();
        self.task = Some(cx.spawn(async move |this, cx| {
            let this = Live::at(this, conv);
            let result = Self::watch_run(&this, last, cx).await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(status) => this.watch_status = Some(status.into()),
                    Err(error) => {
                        this.watch_status = Some(
                            say!(
                                "{time} のチェックに失敗しました: {error}",
                                time = now_label(),
                                error = brief_note(&error)
                            )
                            .into(),
                        );
                        let full = say!("定期チェック: {error}", error);
                        let note = brief_note(&full);
                        this.auto_error = Some(full.into());
                        this.items.push(Item::Error(note));
                    }
                }
                this.finish();
                cx.notify();
            });
        }));
        cx.notify();
        true
    }

    fn finish(&mut self) {
        self.sending_files.clear();
        self.end_apart(false);
        self.end_auto();
        self.settle();
        self.busy = false;
        self.busy_since = None;
        self.streaming = None;
        self.own_command = false;
        self.arranging.clear();
        self.tracking.clear();
        self.auto_shown = upkeep::Shown::default();
        self.auto = false;
        let kept = |p: &Pending| p.from_parallel && p.waited();
        if !self.pending.as_ref().is_some_and(kept) {
            self.pending = None;
        }
    }

    async fn watch_run(
        this: &Live,
        last: Option<i64>,
        cx: &mut AsyncApp,
    ) -> Result<String, String> {
        let (config, provider, me) = this
            .read_with(cx, |s, cx| {
                let me = match &s.github {
                    GithubAccount::Login(login) => Some(login.to_string()),
                    _ => None,
                };
                (s.config.clone(), s.auto_provider(cx), me)
            })
            .map_err(gone)?;
        let has_key = {
            let config = config.clone();
            cx.background_executor()
                .spawn(async move { keys::lookup(&*config.keys, provider, |n| (config.env)(n)) })
                .await?
                .is_some()
        };
        if !has_key {
            return Ok(say!("{service} の API キーが設定されていないので、{time} のチェックをスキップしました。", service = provider.label(), time = now_label()));
        }
        let mut desk = Checking {
            this,
            config: &config,
            me,
            cx,
        };
        check::check(&mut desk, last).await
    }

    pub fn recommended_models(&self) -> Vec<SharedString> {
        self.recommended_models_of(self.provider)
    }

    pub fn recommended_models_of(&self, provider: Provider) -> Vec<SharedString> {
        provider
            .recommended(&self.listed_models_of(provider))
            .into_iter()
            .map(SharedString::from)
            .collect()
    }

    pub fn listed_models_of(&self, provider: Provider) -> Vec<SharedString> {
        if provider == self.provider {
            return self.listed.clone();
        }
        let listed = self.lists.of(provider);
        let ids = listed.map(seat::Listed::ids).unwrap_or_default();
        ids.into_iter().map(SharedString::from).collect()
    }

    pub fn model_label(&self, id: &str) -> SharedString {
        if self.provider.is_agent() {
            let named = self.agent_models().iter().find(|m| m.id == id);
            if let Some(name) = named.and_then(|m| m.name.clone()) {
                return name.into();
            }
        }
        match self.model_names.get(id) {
            Some(name) => name.clone().into(),
            None => provider::display_name(id).into(),
        }
    }

    pub fn model_abilities(&self, id: &str) -> Vec<(&'static str, &'static str)> {
        let Some((Provider::Local, catalog)) = &self.catalog else {
            return Vec::new();
        };
        let Some(entry) = catalog.iter().find(|m| m.id == id) else {
            return Vec::new();
        };
        let lacks = self.local_lacks.get(id);
        let lacks = |lack| lacks.is_some_and(|l| l.contains(&lack));
        let mut out = Vec::new();
        if entry.tools == Some(true) && !lacks(Lack::Tools) {
            out.push(("wrench", say!("ツール")));
        }
        if entry.vision == Some(true) && !lacks(Lack::Images) {
            out.push(("image", say!("画像")));
        }
        out
    }

    pub fn model(&self) -> &str {
        self.seats.model_of(self.provider)
    }

    pub fn command_running(&self) -> bool {
        if self.is_mirror() {
            return self.copied.command_running;
        }
        self.running.is_some() || self.own_behind().is_some()
    }

    pub fn agents_running(&self) -> bool {
        if self.is_mirror() {
            return self.copied.agents_running;
        }
        self.agent_handles.iter().any(|h| !h.is_done())
    }

    pub fn thinking_in_cli(&self) -> bool {
        if self.is_mirror() {
            return self.copied.cli_thinking;
        }
        self.cli_thinking && self.running.is_some()
    }

    fn own_behind(&self) -> Option<usize> {
        self.background
            .iter()
            .position(|conv| conv.own_command && conv.running.is_some())
    }

    fn save_switch(&mut self, row: settings::Switch, on: bool, cx: &mut Context<Self>) -> bool {
        self.keep(cx, |store| row.write(store, on))
    }

    pub(crate) fn set_claude_quota(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.save_switch(settings::CLAUDE_QUOTA, on, cx) {
            crate::usage::quota_switched(cx);
            cx.notify();
        }
    }

    fn save_setting(&mut self, key: &str, value: &str, cx: &mut Context<Self>) -> bool {
        self.keep(cx, |store| store.set_setting(key, Some(value)))
    }

    fn keep(
        &mut self,
        cx: &mut Context<Self>,
        write: impl FnOnce(&mut malakt_core::Store) -> malakt_core::Result<()>,
    ) -> bool {
        let result = self.db.update(cx, |db, _| write(&mut db.store));
        match result {
            Ok(()) => {
                self.error = None;
                true
            }
            Err(e) => {
                self.error = Some(say!("AI の設定を保存できませんでした: {e}", e).into());
                cx.notify();
                false
            }
        }
    }

    fn with_seats<T>(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Seats, &mut malakt_core::Store) -> T,
    ) -> T {
        let db = self.db.clone();
        db.update(cx, |db, _| change(&mut self.seats, &mut db.store))
    }

    fn kept<T>(&mut self, result: Result<T, String>, cx: &mut Context<Self>) -> Option<T> {
        match result {
            Ok(value) => {
                self.error = None;
                Some(value)
            }
            Err(e) => {
                self.error = Some(e.into());
                cx.notify();
                None
            }
        }
    }

    fn changed(&mut self, result: Result<bool, String>, cx: &mut Context<Self>) -> bool {
        result != Ok(false) && self.kept(result, cx).is_some()
    }

    pub fn providers(&self) -> Vec<Provider> {
        let mut all = self.seats.providers();
        all.sort_by_key(|p| self.agents_news.place(*p));
        all
    }

    pub fn is_set(&self, provider: Provider) -> bool {
        self.is_set_in(provider, self.shell_beside(provider).as_deref())
    }

    pub fn is_set_in(&self, provider: Provider, shell: Option<&str>) -> bool {
        let addressed = match provider {
            Provider::Local => {
                !self.local_url.is_empty()
                    || self.local_server.is_some()
                    || self.lists.of(provider).is_some()
            }
            _ => provider.compat().is_some_and(|c| !c.base.is_empty()),
        };
        let signs = Signs {
            keyed: self.agents_news.has_key(provider),
            addressed,
            linked: self.agents_news.is_linked(provider, shell),
            agents: self.agents_news.agents(shell),
        };
        shelf::is_set(provider.as_str(), Needs::of(provider), signs)
    }

    pub fn asks_setup(&self, provider: Provider, shell: Option<&str>) -> bool {
        shelf::asks_setup(Needs::of(provider), self.is_set_in(provider, shell))
    }

    pub(crate) fn read_keyed(&self, cx: &mut Context<Self>) {
        let (config, providers) = (self.config.clone(), self.providers());
        cx.spawn(async move |_, cx| {
            let keyed = cx
                .background_executor()
                .spawn(async move {
                    let keyed = |p: &Provider| {
                        p.needs_key() && keys::has_key(&*config.keys, *p, |n| (config.env)(n))
                    };
                    let found = providers.into_iter().filter(keyed);
                    found.map(|p| p.as_str().to_owned()).collect()
                })
                .await;
            cx.update(|cx| agents::keyed_here(keyed, cx));
        })
        .detach();
    }

    fn read_ready(&mut self, cx: &mut Context<Self>) {
        self.read_keyed(cx);
        agents::load(self, cx);
        self.sides = self.read_sides(cx);
        self.look_in(self.agent_profile.clone(), cx);
    }

    fn read_sides(&self, cx: &App) -> side::Sides {
        side::read_all(&self.db.read(cx).store)
    }

    pub(crate) fn held_side(&self, chat: &str, cx: &App) -> Option<side::Held> {
        side::read_held(&self.db.read(cx).store, chat)
    }

    pub(crate) fn keep_side(&mut self, chat: &str, held: side::Held, cx: &mut Context<Self>) {
        if self.held_side(chat, cx).as_ref() == Some(&held) {
            self.sides = self.read_sides(cx);
            return;
        }
        let mut sides = None;
        let saved = self.keep(cx, |store| {
            sides = Some(side::keep(store, chat, held)?);
            Ok(())
        });
        if let Some(sides) = sides.filter(|_| saved) {
            self.sides = sides;
            self.take_agent_models(cx);
            cx.notify();
        }
    }

    fn set_side_aside(&mut self, cx: &mut Context<Self>) {
        let chat = self.conversation.clone();
        if self.held_side(&chat, cx).is_none() {
            return;
        }
        let mut sides = None;
        let saved = self.keep(cx, |store| {
            sides = Some(side::set_aside(store, &chat)?);
            Ok(())
        });
        if let Some(sides) = sides.filter(|_| saved) {
            self.sides = sides;
        }
    }

    pub fn agent_place(&self) -> Option<String> {
        let held = self.sides.get(&self.conversation);
        side::launched(held, self.agent_profile.as_deref()).or_else(|| self.agent_profile.clone())
    }

    fn look_in(&self, place: Option<String>, cx: &mut Context<Self>) {
        let shell = crate::term::agent_shell(place.as_deref(), cx);
        if shell.is_wsl() && !agents::search_due(place.as_deref(), cx) {
            return;
        }
        let search = self.agent_search();
        cx.spawn(async move |_, cx| {
            let found = cx
                .background_executor()
                .spawn(async move { search(&shell) })
                .await;
            if let Some(found) = found {
                cx.update(|cx| agents::found_in(place.as_deref(), found, cx));
            }
        })
        .detach();
    }

    fn untouched(&mut self, cx: &mut Context<Self>) -> bool {
        let store = &self.db.read(cx).store;
        let untouched = self.seats.untouched(store).and_then(|untouched| {
            let chats = chats::index(store).map_err(|e| say!("会話を読めませんでした: {e}", e))?;
            Ok(untouched && chats.chats.is_empty() && self.items.is_empty())
        });
        untouched.unwrap_or_else(|e| {
            self.error = Some(e.into());
            cx.notify();
            false
        })
    }

    pub fn find_agents(&mut self, cx: &mut Context<Self>) -> Task<bool> {
        self.read_keyed(cx);
        agents::load(self, cx);
        let shell = crate::term::agent_shell(None, cx);
        let first = self.untouched(cx);
        if shell.is_wsl() && !first {
            return Task::ready(false);
        }
        let config = self.config.clone();
        cx.spawn(async move |this, cx| {
            let (found, keyed) = cx
                .background_executor()
                .spawn(async move {
                    let found = (config.agents)(&shell);
                    let keyed = first
                        && found.as_ref().is_some_and(|found| !found.is_empty())
                        && matches!(
                            keys::lookup(&*config.keys, Provider::Claude, |n| (config.env)(n)),
                            Ok(Some(_))
                        );
                    (found, keyed)
                })
                .await;
            this.update(cx, |this, cx| {
                let Some(found) = found else {
                    return false;
                };
                let best = found.first().cloned();
                agents::found_here(found, cx);
                this.agents_news = agents::news(cx);
                cx.notify();
                match best {
                    Some(best) if first && !keyed && this.untouched(cx) => {
                        this.start_with_service(&best, cx)
                    }
                    _ => false,
                }
            })
            .unwrap_or(false)
        })
    }

    pub fn agents_here(&self) -> Vec<Provider> {
        let found = |p: &Provider| self.agents_news.is_here(*p);
        self.providers().into_iter().filter(found).collect()
    }

    pub fn pick_first_service(&mut self, provider: Provider, cx: &mut Context<Self>) {
        if self.provider == provider {
            return;
        }
        if self.seats.bots.is_empty() && self.items.is_empty() {
            self.start_with_service(provider.as_str(), cx);
        } else {
            self.set_provider(provider, cx);
        }
    }

    fn start_with_service(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let Some(provider) = self.provider_named(id) else {
            return false;
        };
        let saved = self.with_seats(cx, |seats, store| seats.start_with(store, provider));
        if self.kept(saved, cx).is_none() {
            return false;
        }
        let shown = self.open || self.key != KeyState::Unknown;
        self.provider = provider;
        self.effort = self.saved_effort();
        self.key = KeyState::Unknown;
        self.listed.clear();
        self.restore_listed(cx);
        if shown {
            self.refresh_key(cx);
        }
        cx.notify();
        true
    }

    pub fn custom(&self, provider: Provider) -> Option<Provider> {
        self.seats.customs.iter().copied().find(|p| *p == provider)
    }

    fn reread_customs(&mut self, cx: &App) {
        self.seats.reread_customs(&self.db.read(cx).store);
    }

    pub fn add_custom(&mut self, cx: &mut Context<Self>) -> Option<Provider> {
        if self.ask_owner(cx, || Cmd::AddCustom) {
            return None;
        }
        self.reread_customs(cx);
        let added = self.with_seats(cx, |seats, store| seats.add_custom(store));
        let added = self.kept(added, cx)?;
        self.custom_added = self.worker;
        self.set_provider(added, cx);
        cx.notify();
        Some(added)
    }

    pub fn edit_custom(
        &mut self,
        provider: Provider,
        name: &str,
        url: &str,
        shape: Shape,
        cx: &mut Context<Self>,
    ) {
        if self.ask_owner(cx, || Cmd::EditCustom {
            provider,
            name: name.to_owned(),
            url: url.to_owned(),
            shape,
        }) {
            return;
        }
        let Some(old) = provider.compat().filter(|c| c.is_custom()) else {
            return;
        };
        let Some(ix) = self.seats.customs.iter().position(|p| *p == provider) else {
            return;
        };
        let old = self.seats.customs[ix].compat().unwrap_or(old);
        let name = Some(name.trim())
            .filter(|n| !n.is_empty())
            .unwrap_or(old.name);
        let url = provider::normalize_target(url, shape);
        if name == old.name && url == old.base && shape == old.shape {
            return;
        }
        let Some(number) = old.number() else {
            return;
        };
        let edited = Provider::Compat(Compat::custom(number, name, &url, shape));
        let mut customs = self.seats.customs.clone();
        customs[ix] = edited;
        let saved = self.with_seats(cx, |seats, store| seats.save_customs(store, customs));
        if self.kept(saved, cx).is_none() {
            return;
        }
        if self.provider == edited {
            self.provider = edited;
            if url != old.base || shape != old.shape {
                self.listed.clear();
                self.restore_listed(cx);
                self.effort = self.saved_effort();
                self.load_catalog(cx);
            }
        }
        cx.notify();
    }

    pub fn remove_custom(&mut self, provider: Provider, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::RemoveCustom { provider }) {
            return;
        }
        if !provider.is_custom() || !self.seats.customs.contains(&provider) {
            return;
        }
        if let Err(e) = self.config.keys.delete(provider) {
            self.error = Some(e.into());
            cx.notify();
            return;
        }
        let removed = self.with_seats(cx, |seats, store| seats.remove_custom(store, provider));
        if self.kept(removed, cx).is_none() {
            return;
        }
        if self.provider == provider {
            self.set_provider(Provider::Claude, cx);
        }
        let forgotten = self.with_seats(cx, |seats, store| {
            seats.forget_service(store, provider)?;
            store
                .set_setting(&coordinator_key(provider), None)
                .map_err(|e| say!("AI の設定を保存できませんでした: {e}", e))
        });
        self.kept(forgotten, cx);
        self.coordinators.remove(&provider);
        cx.notify();
    }

    pub fn set_provider_model(&mut self, provider: Provider, model: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SetProviderModel {
            provider,
            model: model.to_owned(),
        }) {
            return;
        }
        self.set_provider(provider, cx);
        if self.provider == provider {
            self.set_model(model, cx);
        }
    }

    fn agent_target(&self) -> Option<agents::Target> {
        self.provider.is_agent().then(|| agents::Target {
            provider: self.provider,
            shell: self.agent_place(),
            model: self.model().to_owned(),
        })
    }

    fn take_agent_models(&mut self, cx: &App) {
        let Some(target) = self.agent_target() else {
            return;
        };
        let models = agents::models(self, &target, cx);
        self.listed = models
            .iter()
            .flat_map(|models| models.iter())
            .filter(|m| !m.id.is_empty())
            .map(|m| SharedString::from(m.id.clone()))
            .collect();
        self.catalog = models.map(|models| (self.provider, models));
        self.listed_fresh = agents::is_fresh(&target, cx);
        self.catalog_fresh = self.listed_fresh;
    }

    pub fn models_loading(&self) -> bool {
        if self.provider == Provider::Local {
            return self.local_searching;
        }
        self.models_busy()
            || self
                .models_fetching
                .is_some_and(|p| same_source(p, self.provider))
    }

    pub fn models_busy(&self) -> bool {
        self.agent_target()
            .is_some_and(|target| self.agents_news.busy(&target))
    }

    pub fn agent_version(&self) -> Option<&str> {
        let (provider, models) = self.catalog.as_ref()?;
        (*provider == self.provider)
            .then(|| agents::version(models))
            .flatten()
    }

    pub fn models_fault(&self) -> Option<SharedString> {
        if self.provider == Provider::Local {
            return self.local_error.clone().filter(|_| !self.local_searching);
        }
        self.agents_news.fault(&self.agent_target()?)
    }

    pub fn standard_shell_moved(&mut self, cx: &mut Context<Self>) {
        self.sides.retain(|_, held| held.profile.is_some());
        if self.agent_profile.is_none() {
            self.look_up_agent(false, cx);
        }
    }

    fn look_up_agent(&mut self, again: bool, cx: &mut Context<Self>) {
        if let Some(target) = self.agent_target() {
            let asker = cx.weak_entity();
            agents::look_up(self, target, again, Some(asker), cx);
        }
    }

    pub fn want_choice_models(&mut self, choice: &Choice, again: bool, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::WantChoiceModels {
            choice: choice.clone(),
            again,
        }) {
            return;
        }
        let Some(provider) = self
            .provider_named(&choice.provider)
            .filter(|p| p.is_agent())
        else {
            return;
        };
        if choice.shell.is_some() {
            self.look_in(choice.shell.clone(), cx);
        }
        let target = agents::Target {
            provider,
            shell: choice.shell.clone(),
            model: choice.model.clone(),
        };
        agents::look_up(self, target, again, None, cx);
    }

    pub fn efforts_of(&self, choice: &Choice, cx: &App) -> Vec<Effort> {
        let provider = self.provider_named(&choice.provider);
        let Some(provider) = provider.filter(|p| p.is_agent()) else {
            return provider
                .map(|p| self.offered(p, &choice.model))
                .unwrap_or_default();
        };
        let target = agents::Target {
            provider,
            shell: choice.shell.clone(),
            model: choice.model.clone(),
        };
        let known = agents::models(self, &target, cx).unwrap_or_default();
        agents::efforts(&known, &choice.model)
    }

    fn restore_listed(&mut self, cx: &App) {
        self.listed_fresh = false;
        self.catalog_fresh = false;
        if !self.is_mirror() {
            self.agents_news = agents::news(cx);
        }
        if self.provider.is_agent() {
            return self.take_agent_models(cx);
        }
        if !self.listed.is_empty() {
            return;
        }
        let Some(saved) = self.lists.of(self.provider) else {
            return;
        };
        self.listed = saved.models.iter().map(|m| m.clone().into()).collect();
        if !saved.catalog.is_empty()
            && (self.provider == Provider::Local
                || !self
                    .catalog
                    .as_ref()
                    .is_some_and(|(p, _)| *p == self.provider))
        {
            self.catalog = Some((self.provider, Arc::new(saved.catalog.clone())));
        }
    }

    fn keep_listed(
        &mut self,
        provider: Provider,
        catalog: Option<&[CatalogModel]>,
        cx: &mut Context<Self>,
    ) {
        let models = (self.provider == provider && self.listed_fresh)
            .then(|| self.listed.iter().map(|m| m.to_string()).collect());
        self.save_listed(provider, models, catalog, cx);
    }

    fn reread_listed(&mut self, cx: &App) {
        if let Some(lists) = seat::Lists::read(&self.db.read(cx).store) {
            self.lists = lists;
        }
    }

    fn save_listed(
        &mut self,
        provider: Provider,
        models: Option<Vec<String>>,
        catalog: Option<&[CatalogModel]>,
        cx: &mut Context<Self>,
    ) {
        self.reread_listed(cx);
        let mut saved = self.lists.of(provider).cloned().unwrap_or_default();
        if let Some(models) = models {
            saved.models = models;
        }
        if let Some(catalog) = catalog {
            saved.catalog = catalog.to_vec();
        }
        let db = self.db.clone();
        let put = db.update(cx, |db, _| self.lists.put(&mut db.store, provider, saved));
        if self.changed(put, cx) {
            self.listed_saves += 1;
        }
    }

    pub fn set_provider(&mut self, provider: Provider, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SetProvider { provider }) {
            return;
        }
        if self.provider == provider {
            return;
        }
        if !self.worker {
            let saved = self.with_seats(cx, |_, store| Seats::save_provider(store, provider));
            if self.kept(saved, cx).is_none() {
                return;
            }
        }
        self.agent_profile = self.shell_beside(provider);
        self.provider = provider;
        self.seats.start(provider);
        if let Some(target) = self.agent_target() {
            agents::ask_again(&target, cx);
        }
        self.listed.clear();
        self.restore_listed(cx);
        self.effort = self.saved_effort();
        self.refresh_key(cx);
        self.remember(cx);
        cx.notify();
    }

    pub(crate) fn take_fitted(&mut self, choice: &Choice, cx: &mut Context<Self>) {
        let Some(provider) = self.provider_named(&choice.provider) else {
            return;
        };
        self.set_provider(provider, cx);
        if !choice.model.is_empty() {
            self.set_model(&choice.model, cx);
        }
        self.set_effort(choice.effort, cx);
        if provider.is_agent() {
            self.set_agent_profile(choice.shell.as_deref(), cx);
        }
    }

    pub(crate) fn can_use(&self, fitting: &Session) -> bool {
        let choice = fitting.choice();
        let Some(provider) = self.provider_named(&choice.provider) else {
            return false;
        };
        let shell = fitting.agent_profile.as_deref();
        match Needs::of(provider) {
            Needs::Key => matches!(fitting.key, KeyState::Present { .. }),
            Needs::Agent => {
                let found = self.agents_news.agents(shell).is_some()
                    || self.agents_news.is_linked(provider, shell);
                (provider.is_custom() || found) && self.is_set_in(provider, shell)
            }
            Needs::Address => self.is_set_in(provider, shell),
        }
    }

    pub fn set_model(&mut self, model: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SetModel {
            model: model.to_owned(),
        }) {
            return;
        }
        let model = model.trim();
        let provider = self.provider;
        if model == self.model() {
            return;
        }
        if self.worker {
            self.seats.choose_model(provider, model);
            self.model_picked = Some((provider, model.to_owned()));
        } else {
            let saved =
                self.with_seats(cx, |seats, store| seats.save_model(store, provider, model));
            if self.kept(saved, cx).is_none() {
                return;
            }
        }
        self.effort = self.saved_effort();
        self.look_up_agent(false, cx);
        self.remember(cx);
        cx.notify();
    }

    fn saved_effort(&self) -> Effort {
        self.seats.effort_of(self.provider, self.model())
    }

    fn load_catalog(&mut self, cx: &mut Context<Self>) {
        let provider = self.provider;
        if provider == Provider::Local {
            let loaded = self.local_server.is_some()
                && self.catalog.as_ref().is_some_and(|(p, _)| *p == provider);
            if !loaded && !self.local_searching {
                self.search_local(cx);
            }
            return;
        }
        if provider.is_agent() {
            return self.look_up_agent(false, cx);
        }
        if let Some(compat) = provider.compat() {
            if !self.listed_fresh
                && !compat.base.is_empty()
                && matches!(self.key, KeyState::Present { .. })
            {
                self.fetch_models(cx);
            }
            return;
        }
        if matches!(provider, Provider::Cursor | Provider::GrokBuild) {
            if matches!(self.key, KeyState::Present { .. }) && !self.catalog_fresh {
                self.fetch_models(cx);
            }
            return;
        }
        let Some(url) = provider.catalog_url() else {
            return;
        };
        if !matches!(self.key, KeyState::Present { .. }) || self.catalog_fresh {
            return;
        }
        let config = self.config.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { fetch_catalog(&config, url) })
                .await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(catalog) => {
                        this.keep_listed(provider, Some(&catalog), cx);
                        if this.provider == provider {
                            this.catalog_fresh = true;
                            this.catalog = Some((provider, Arc::new(catalog)));
                        }
                    }
                    Err(e) => {
                        this.error = Some(say!("モデルの一覧を取得できませんでした: {e}", e).into())
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn agent_models(&self) -> &[CatalogModel] {
        match &self.catalog {
            Some((provider, models)) if *provider == self.provider => models,
            _ => &[],
        }
    }

    pub fn effort_choices(&self) -> Vec<Effort> {
        if self.provider.is_agent() {
            return agents::efforts(self.agent_models(), self.model());
        }
        self.offered(self.provider, self.model())
    }

    fn told_efforts(&self, provider: Provider, model: &str) -> Option<Vec<String>> {
        match &self.catalog {
            Some((of, models)) if *of == provider => seat::told(models, model),
            _ => self.lists.told(provider, model),
        }
    }

    fn offered(&self, provider: Provider, model: &str) -> Vec<Effort> {
        seat::offered(provider, self.told_efforts(provider, model).as_deref())
    }

    fn sent_effort(&self, provider: Provider, model: &str, effort: Effort) -> Effort {
        let told = self.told_efforts(provider, model);
        seat::sent(provider, told.as_deref(), effort)
    }

    pub fn effort_label(&self) -> &'static str {
        let offered = self.effort_choices().contains(&self.effort);
        if offered {
            self.effort.label()
        } else {
            Effort::Default.label()
        }
    }

    pub fn usual_values(&self) -> Option<Vec<malakt_ai::cursor::Param>> {
        if self.provider == Provider::ChatGpt {
            return Some(speed::values(&Default::default(), self.model()));
        }
        let usual = || agents::values(self.agent_models(), self.model(), &Default::default());
        self.provider.is_agent().then(usual)
    }

    pub fn settings_label(&self) -> SharedString {
        let parts = self.settings_parts();
        if parts.is_empty() {
            return Effort::Default.label().into();
        }
        parts.join("　").into()
    }

    pub fn settings_suffix(&self) -> SharedString {
        let mut parts = self.settings_parts();
        parts.retain(|part| part != Effort::Default.label());
        parts.join("　").into()
    }

    fn settings_parts(&self) -> Vec<String> {
        let mut parts = Vec::new();
        if !self.effort_choices().is_empty() {
            parts.push(self.effort_label().to_owned());
        }
        let values = self.model_values(self.model());
        let usual = self.usual_values();
        for control in self.model_controls() {
            let value = malakt_ai::cursor::param_value(&values, &control.id).unwrap_or_default();
            let shown = if control.switch {
                malakt_ai::cursor::is_on(value)
            } else {
                usual.as_ref().is_none_or(|usual| {
                    malakt_ai::cursor::param_value(usual, &control.id) != Some(value)
                })
            };
            if shown {
                parts.push(malakt_ai::cursor::value_label(&control, value));
            }
        }
        parts.retain(|part| !part.is_empty());
        parts
    }

    pub fn default_model_label(&self) -> SharedString {
        agents::default_label(self.agent_models())
    }

    pub fn effort_allowed(&self, effort: Effort) -> bool {
        let Some(wire) = effort.wire() else {
            return true;
        };
        if !self.provider.supports_effort() {
            return false;
        }
        if self.provider.is_agent() {
            return agents::efforts(self.agent_models(), self.model()).contains(&effort);
        }
        let Some((provider, catalog)) = &self.catalog else {
            return true;
        };
        if *provider != self.provider {
            return true;
        }
        match catalog.iter().find(|m| m.id == self.model()) {
            Some(entry) => entry.efforts.iter().any(|e| e == wire),
            None => true,
        }
    }

    pub fn set_agent_profile(&mut self, id: Option<&str>, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SetAgentProfile {
            id: id.map(str::to_owned),
        }) {
            return;
        }
        if self.agent_profile.as_deref() == id {
            return;
        }
        self.agent_profile = id.map(str::to_owned);
        self.set_side_aside(cx);
        if let Some(target) = self.agent_target() {
            agents::ask_again(&target, cx);
        }
        self.restore_listed(cx);
        self.look_up_agent(false, cx);
        if self.fitting.is_some() {
            self.look_in(self.agent_profile.clone(), cx);
        }
        self.remember(cx);
        cx.notify();
    }

    pub fn agent_shell(&self, cx: &App) -> malakt_ai::shell::Shell {
        crate::term::agent_shell(self.agent_profile.as_deref(), cx)
    }

    pub fn set_effort(&mut self, effort: Effort, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SetEffort { effort }) {
            return;
        }
        if self.effort == effort {
            return;
        }
        let (provider, model) = (self.provider, self.model().to_owned());
        if self.worker {
            self.seats.keep_effort(provider, &model, effort);
            self.effort_picked = true;
        } else {
            let saved = self.with_seats(cx, |seats, store| {
                seats.save_effort(store, provider, &model, effort)
            });
            if self.kept(saved, cx).is_none() {
                return;
            }
        }
        self.effort = effort;
        self.remember(cx);
        cx.notify();
    }

    pub fn cursor_entry(&self, model: &str) -> Option<&malakt_ai::cursor::Entry> {
        let Some((Provider::Cursor | Provider::GrokBuild, catalog)) = &self.catalog else {
            return None;
        };
        catalog
            .iter()
            .find(|m| m.id == model)
            .and_then(|m| m.cursor.as_ref())
    }

    fn agent_chosen(&self, model: &str) -> std::collections::BTreeMap<String, String> {
        self.seats
            .params
            .get(&seat::effort_key(self.provider, model))
            .and_then(|saved| serde_json::from_str(saved).ok())
            .unwrap_or_default()
    }

    pub fn model_controls(&self) -> Vec<malakt_ai::cursor::Control> {
        if self.provider.is_agent() {
            return agents::controls(self.agent_models(), self.model());
        }
        if self.provider == Provider::ChatGpt {
            return speed::controls(self.model());
        }
        if !matches!(self.provider, Provider::Cursor | Provider::GrokBuild) {
            return Vec::new();
        }
        self.cursor_entry(self.model())
            .map(malakt_ai::cursor::controls)
            .unwrap_or_default()
    }

    pub fn model_values(&self, model: &str) -> Vec<malakt_ai::cursor::Param> {
        if self.provider.is_agent() {
            return agents::values(self.agent_models(), model, &self.agent_chosen(model));
        }
        if self.provider == Provider::ChatGpt {
            return speed::values(&self.seats.params, model);
        }
        let stored = self.seats.params.get(model).map(String::as_str);
        match self.cursor_entry(model) {
            Some(entry) => malakt_ai::cursor::chosen(entry, stored),
            None => stored
                .map(malakt_ai::cursor::parse_preset)
                .unwrap_or_default(),
        }
    }

    pub fn cursor_cli_model(&self, model: &str) -> String {
        match self.cursor_entry(model) {
            Some(entry) => {
                let selection =
                    malakt_ai::cursor::api_selection(entry, &self.model_values(model), &[]);
                malakt_ai::cursor::cli_model(&selection)
            }
            None => model.to_owned(),
        }
    }

    pub fn set_model_param(&mut self, id: &str, value: &str, cx: &mut Context<Self>) {
        let (id, value) = (id.to_owned(), value.to_owned());
        if self.ask_owner(cx, || Cmd::SetModelParam {
            id: id.clone(),
            value: value.clone(),
        }) {
            return;
        }
        let model = self.model().to_owned();
        let kept_by_service = self.provider.is_agent() || self.provider == Provider::ChatGpt;
        let (at, chosen) = if kept_by_service {
            let mut chosen = self.agent_chosen(&model);
            chosen.insert(id, value);
            let chosen = serde_json::to_string(&chosen);
            (
                seat::effort_key(self.provider, &model),
                chosen.expect("文字列だけの表は JSON にできる"),
            )
        } else {
            let Some(entry) = self.cursor_entry(&model) else {
                return;
            };
            let key = malakt_ai::cursor::choose(entry, &self.model_values(&model), &id, &value);
            (model, key)
        };
        if self.seats.params.get(&at) == Some(&chosen) {
            return;
        }
        if self.worker {
            self.seats.params.insert(at.clone(), chosen.clone());
            self.cursor_picked.insert(at, chosen);
            cx.notify();
            return;
        }
        self.keep_cursor_params([(at, chosen)].into(), cx);
    }

    fn keep_cursor_params(
        &mut self,
        picked: std::collections::BTreeMap<String, String>,
        cx: &mut Context<Self>,
    ) {
        let saved = self.with_seats(cx, |seats, store| seats.save_params(store, picked));
        if self.changed(saved, cx) {
            cx.notify();
        }
    }

    pub fn search_local(&mut self, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SearchLocal) {
            return;
        }
        self.local_search += 1;
        let search = self.local_search;
        self.local_searching = true;
        let (config, url) = (self.config.clone(), self.local_url.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (found, result) = cx
                .background_executor()
                .spawn(async move { find_local(&config, &url) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.local_search != search {
                    return;
                }
                this.local_searching = false;
                this.local_found = found;
                match result {
                    Ok((server, catalog)) => {
                        this.local_error = None;
                        this.use_local(server, catalog, cx);
                    }
                    Err(e) => {
                        this.local_error = Some(malakt_ai::brief(&e).to_owned().into());
                        this.local_server = None;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn use_local(&mut self, server: Server, catalog: Vec<CatalogModel>, cx: &mut Context<Self>) {
        for m in &catalog {
            if let Some(name) = m.name.as_ref().filter(|n| !n.is_empty()) {
                self.model_names.insert(m.id.clone(), name.clone());
            }
        }
        if self.provider == Provider::Local {
            self.listed = catalog.iter().map(|m| m.id.clone().into()).collect();
        }
        let ids = catalog.iter().map(|m| m.id.clone()).collect();
        self.save_listed(Provider::Local, Some(ids), Some(&catalog), cx);
        let first = catalog.first().map(|m| m.id.clone());
        self.local_server = Some(server);
        self.catalog = Some((Provider::Local, Arc::new(catalog)));
        let unset = self.seats.model_of(Provider::Local).is_empty();
        if let Some(first) = first.filter(|_| unset && self.provider == Provider::Local) {
            self.set_model(&first, cx);
        }
    }

    pub fn set_local_url(&mut self, url: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SetLocalUrl {
            url: url.to_owned(),
        }) {
            return;
        }
        let url = local::normalize(url);
        if url == self.local_url {
            return;
        }
        let saved = self.db.update(cx, |db, _| {
            db.store
                .set_setting(LOCAL_URL_SETTING, (!url.is_empty()).then_some(url.as_str()))
        });
        if let Err(e) = saved {
            self.local_error = Some(say!("AI の設定を保存できませんでした: {e}", e).into());
            cx.notify();
            return;
        }
        self.local_url = url;
        self.local_server = None;
        self.save_listed(Provider::Local, Some(Vec::new()), Some(&[]), cx);
        if self.provider == Provider::Local {
            self.listed.clear();
            self.catalog = None;
        }
        self.search_local(cx);
    }

    fn auto_provider(&self, cx: &App) -> Provider {
        self.main_bot(cx)
            .ok()
            .map(|bot| self.bot_choice(&bot.id))
            .and_then(|choice| self.provider_named(&choice.provider))
            .unwrap_or(self.provider)
    }

    fn auto_key(&self, cx: &App) -> (Provider, KeyState) {
        let provider = self.auto_provider(cx);
        if provider == self.provider {
            return (provider, self.key.clone());
        }
        match &self.auto_key {
            Some((known, state)) if *known == provider => (provider, state.clone()),
            _ => (provider, KeyState::Unknown),
        }
    }

    fn refresh_auto_key(&mut self, cx: &mut Context<Self>) {
        let provider = self.auto_provider(cx);
        if provider == self.provider {
            self.refresh_key(cx);
            return;
        }
        if self.auto_key_reading == Some(provider) {
            return;
        }
        self.auto_key_reading = Some(provider);
        let config = self.config.clone();
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async move { keys::lookup(&*config.keys, provider, |n| (config.env)(n)) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.auto_key_reading != Some(provider) {
                    return;
                }
                this.auto_key_reading = None;
                let state = match found {
                    Ok(Some((key, source))) => KeyState::Present {
                        masked: keys::shown(&key, source).into(),
                        source,
                    },
                    Ok(None) => KeyState::Missing,
                    Err(e) => KeyState::Failed(e.into()),
                };
                this.auto_key = Some((provider, state));
                this.arrange_retry = true;
                this.track_retry = true;
                cx.notify();
            });
        })
        .detach();
    }

    pub fn refresh_key(&mut self, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::RefreshKey) {
            return;
        }
        let (config, provider) = (self.config.clone(), self.provider);
        self.key = KeyState::Unknown;
        self.auto_key = None;
        self.auto_key_reading = None;
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async move { keys::lookup(&*config.keys, provider, |n| (config.env)(n)) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if provider.needs_key() {
                    agents::key_changed(provider, !matches!(found, Ok(None)), cx);
                }
                if this.provider != provider {
                    return;
                }
                this.key = match found {
                    Ok(Some((key, source))) => KeyState::Present {
                        masked: keys::shown(&key, source).into(),
                        source,
                    },
                    Ok(None) => KeyState::Missing,
                    Err(e) => KeyState::Failed(e.into()),
                };
                this.arrange_retry = true;
                this.track_retry = true;
                if matches!(this.key, KeyState::Present { .. })
                    && this.github == GithubAccount::Missing
                {
                    this.read_github(cx);
                }
                this.load_catalog(cx);
                if this.models_wanted {
                    this.want_models(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn github(&self) -> &GithubAccount {
        &self.github
    }

    pub(crate) fn settling(&self) -> bool {
        [&self.chatgpt, &self.grok]
            .iter()
            .any(|sign_in| matches!(sign_in, ChatGptSignIn::SigningOut))
            || self.github_reading()
            || self.local_searching
    }

    pub(crate) fn github_reading(&self) -> bool {
        self.github_known != self.github_read
    }

    pub fn read_github(&mut self, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::ReadGithub) {
            return;
        }
        let specs = (self.config.whoami)(matches!(self.key, KeyState::Present { .. }));
        self.github_read += 1;
        let read = self.github_read;
        cx.spawn(async move |this, cx| {
            let login = cx
                .background_executor()
                .spawn(async move { github::read_login(&specs) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.github_read != read {
                    return;
                }
                this.github_known = read;
                this.github = match login {
                    Some(login) => GithubAccount::Login(login.into()),
                    None => GithubAccount::Missing,
                };
                cx.notify();
            });
        })
        .detach();
    }

    pub fn save_key(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SaveKey {
            key: key.to_owned(),
        }) {
            return;
        }
        let key = key.trim();
        if key.is_empty() {
            return;
        }
        match self.config.keys.set(self.provider, key) {
            Ok(()) => {
                self.error = None;
                agents::key_changed(self.provider, true, cx);
                self.refresh_key(cx);
            }
            Err(e) => self.error = Some(e.into()),
        }
        cx.notify();
    }

    pub fn delete_key(&mut self, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::DeleteKey) {
            return;
        }
        match self.config.keys.delete(self.provider) {
            Ok(()) => {
                self.error = None;
                self.refresh_key(cx);
            }
            Err(e) => self.error = Some(e.into()),
        }
        cx.notify();
    }

    pub fn sign_in_chatgpt(&mut self, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SignInChatgpt) {
            return;
        }
        if !matches!(self.chatgpt, ChatGptSignIn::Idle) {
            return;
        }
        let keys = self.config.keys.clone();
        let sign_in = match chatgpt::SignIn::begin(&*keys) {
            Ok(sign_in) => sign_in,
            Err(e) => {
                self.chatgpt_error = Some(e.into());
                cx.notify();
                return;
            }
        };
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.chatgpt = ChatGptSignIn::Waiting(cancel.clone());
        self.chatgpt_error = None;
        cx.open_url(&sign_in.url);
        let form = self.config.form.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let callback = sign_in.wait(&cancel, chatgpt::SIGN_IN_TIMEOUT)?;
                    sign_in.finish(callback, &*keys, &*form)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.chatgpt = ChatGptSignIn::Idle;
                match result {
                    Ok(_) => {
                        this.chatgpt_error = None;
                        this.read_keyed(cx);
                        if this.provider == Provider::ChatGpt {
                            this.refresh_key(cx);
                        }
                    }
                    Err(e) if e == malakt_words::tell(chatgpt::CANCELED) => {}
                    Err(e) => this.chatgpt_error = Some(e.into()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn cancel_chatgpt(&mut self, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::CancelChatgpt) {
            return;
        }
        if let ChatGptSignIn::Waiting(cancel) = &self.chatgpt {
            cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }

    pub fn sign_out_chatgpt(&mut self, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SignOutChatgpt) {
            return;
        }
        if !matches!(self.chatgpt, ChatGptSignIn::Idle) {
            return;
        }
        self.chatgpt = ChatGptSignIn::SigningOut;
        self.chatgpt_error = None;
        let config = self.config.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { chatgpt::sign_out(&*config.keys, &*config.form, &*config.get) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.chatgpt = ChatGptSignIn::Idle;
                this.chatgpt_error = result.err().map(Into::into);
                this.read_keyed(cx);
                if this.provider == Provider::ChatGpt {
                    this.refresh_key(cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn sign_in_grok(&mut self, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SignInGrok) {
            return;
        }
        if !matches!(self.grok, ChatGptSignIn::Idle) {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.grok = ChatGptSignIn::Waiting(cancel.clone());
        self.grok_error = None;
        let (keys, node) = (self.config.keys.clone(), self.config.sdk.clone());
        let (opened, opens) = async_channel::bounded::<String>(1);
        let signing = cx.background_executor().spawn(async move {
            cursor_sdk::sign_in(&*node, &*keys, &cancel, &mut |url| {
                let _only_the_first_page_is_opened = opened.try_send(url.to_owned());
            })
        });
        cx.spawn(async move |this, cx| {
            if let Ok(url) = opens.recv().await {
                cx.update(|cx| cx.open_url(&url));
            }
            let result = signing.await;
            let _ = this.update(cx, |this, cx| {
                this.grok = ChatGptSignIn::Idle;
                match result {
                    Ok(_) => {
                        this.grok_error = None;
                        this.read_keyed(cx);
                        if this.provider == Provider::GrokBuild {
                            this.refresh_key(cx);
                        }
                    }
                    Err(Failed::Stopped) => {}
                    Err(why) => this.grok_error = Some(why.why().into()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn cancel_grok(&mut self, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::CancelGrok) {
            return;
        }
        if let ChatGptSignIn::Waiting(cancel) = &self.grok {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    pub fn sign_out_grok(&mut self, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SignOutGrok) {
            return;
        }
        if !matches!(self.grok, ChatGptSignIn::Idle) {
            return;
        }
        self.grok = ChatGptSignIn::SigningOut;
        self.grok_error = None;
        let keys = self.config.keys.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { cursor_sdk::sign_out(&*keys) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.grok = ChatGptSignIn::Idle;
                this.grok_error = result.err().map(Into::into);
                this.read_keyed(cx);
                if this.provider == Provider::GrokBuild {
                    this.refresh_key(cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn key_unread(&self) -> bool {
        matches!(self.key, KeyState::Unknown)
    }

    pub fn on_chatgpt_plan(&self) -> bool {
        matches!(
            self.key,
            KeyState::Present {
                source: Source::ChatGpt,
                ..
            }
        )
    }

    pub fn want_models(&mut self, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::WantModels) {
            return;
        }
        if self.provider == Provider::Local {
            if !self.local_searching {
                self.search_local(cx);
            }
            return;
        }
        if self.provider.is_agent() {
            return self.look_up_agent(false, cx);
        }
        self.models_wanted = matches!(self.key, KeyState::Unknown);
        if !self.listed_fresh && matches!(self.key, KeyState::Present { .. }) {
            self.fetch_models(cx);
        }
    }

    pub fn want_saved_models(&mut self, cx: &mut Context<Self>) {
        self.reread_listed(cx);
        if self.ask_owner(cx, || Cmd::WantSavedModels) {
            return;
        }
        self.signed_out = self.providers();
        self.signed_out.retain(|p| {
            p.compat()
                .is_some_and(|agent| malakt_ai::acp::is_signed_out(agent.name))
        });
        cx.notify();
        self.read_ready(cx);
        let used: Vec<Provider> = self
            .providers()
            .into_iter()
            .filter(|p| *p != Provider::Local && !p.is_agent())
            .filter(|p| {
                if *p == self.provider {
                    !self.listed_fresh
                        && self.models_fetching.is_none()
                        && matches!(self.key, KeyState::Present { .. })
                } else {
                    self.lists.of(*p).is_some()
                }
            })
            .filter(|p| self.config.refreshed.begin(&listed_key(*p)))
            .collect();
        for provider in used {
            let config = self.config.clone();
            cx.spawn(async move |this, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move { read_models(&config, provider) })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    let Ok((models, catalog)) = result else {
                        this.config.refreshed.forget(&listed_key(provider));
                        return;
                    };
                    if same_source(this.provider, provider) {
                        this.take_models(provider, models, catalog, cx);
                    } else {
                        let ids = models.iter().map(|(id, _)| id.clone()).collect();
                        this.save_listed(provider, Some(ids), catalog.as_deref(), cx);
                        this.keep_names(&models, cx);
                    }
                    cx.notify();
                });
            })
            .detach();
        }
    }

    fn take_models(
        &mut self,
        provider: Provider,
        models: NamedModels,
        catalog: Option<Vec<CatalogModel>>,
        cx: &mut Context<Self>,
    ) {
        if let Some(catalog) = &catalog {
            self.catalog = Some((provider, Arc::new(catalog.clone())));
            self.catalog_fresh = true;
        }
        self.listed = models
            .iter()
            .map(|(id, _)| SharedString::from(id.clone()))
            .collect();
        self.listed_fresh = true;
        self.keep_listed(provider, catalog.as_deref(), cx);
        self.keep_names(&models, cx);
    }

    fn keep_names(&mut self, models: &[(String, Option<String>)], cx: &mut Context<Self>) {
        let mut changed = false;
        for (id, name) in models {
            if let Some(name) = name.as_ref().filter(|name| !name.is_empty()) {
                changed |= self.model_names.get(id) != Some(name);
                self.model_names.insert(id.clone(), name.clone());
            }
        }
        if !changed {
            return;
        }
        let saved = self.db.read(cx).store.setting(MODEL_NAMES_SETTING);
        let saved = saved.ok().flatten();
        let saved: Option<HashMap<String, String>> =
            saved.and_then(|json| serde_json::from_str(&json).ok());
        for (id, name) in saved.unwrap_or_default() {
            self.model_names.entry(id).or_insert(name);
        }
        if self.model_names.len() > MAX_MODEL_NAMES {
            let keep: std::collections::HashSet<&str> = self
                .listed
                .iter()
                .map(|id| id.as_ref())
                .chain(models.iter().map(|(id, _)| id.as_str()))
                .collect();
            self.model_names.retain(|id, _| keep.contains(id.as_str()));
        }
        match serde_json::to_string(&self.model_names) {
            Ok(json) => {
                self.save_setting(MODEL_NAMES_SETTING, &json, cx);
            }
            Err(e) => self.error = Some(say!("モデルの名前を保存できませんでした: {e}", e).into()),
        }
    }

    pub fn fetch_models(&mut self, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::FetchModels) {
            return;
        }
        if self.provider == Provider::Local {
            self.search_local(cx);
            return;
        }
        if self.provider.is_agent() {
            return self.look_up_agent(true, cx);
        }
        let (config, provider) = (self.config.clone(), self.provider);
        let fetching = move |s: &Self| s.models_fetching.is_some_and(|p| same_source(p, provider));
        if fetching(self) {
            return;
        }
        self.models_fetching = Some(provider);
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { read_models(&config, provider) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if fetching(this) {
                    this.models_fetching = None;
                }
                if !same_source(this.provider, provider) {
                    return;
                }
                match result {
                    Ok((models, catalog)) => {
                        this.error = None;
                        this.take_models(provider, models, catalog, cx);
                    }
                    Err(e) => {
                        this.error = Some(say!("モデルの一覧を取得できませんでした: {e}", e).into())
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn reset_chat(&mut self) {
        self.turns.clear();
        self.context_used = None;
        self.context_parts.clear();
        self.squeezed = 0;
        self.items.clear();
        self.item_times.clear();
        self.tool_spans.clear();
        self.reactions.clear();
        self.heard_later.clear();
        self.edited.clear();
        self.unread.clear();
        self.edits.clear();
        self.reaction_wait = None;
        self.asked.clear();
        self.asked_user = None;
        self.turn_user.clear();
        self.allowed.clear();
        self.attached.clear();
        self.attached_workspaces.clear();
        self.attached_comments.clear();
        self.files.clear();
        self.conversation = malakt_core::new_id();
        self.chat_task = None;
        self.chat_ai = None;
        self.room = None;
        self.error = None;
        self.lack_noticed.clear();
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::Clear) {
            return;
        }
        self.leave(cx);
        self.follow_bot(cx);
        cx.notify();
    }

    pub fn forget_while_locked(&mut self, cx: &mut Context<Self>) {
        if !self.is_mirror() && !self.worker && self.can_put_away() {
            let mark = self.chat_mark();
            if mark == self.saved_chat || self.save_chat(cx) {
                self.saved_chat = mark;
                self.put_away(cx);
            }
        }
        let guests: Vec<Entity<Session>> = self.guests.iter().map(|g| g.session.clone()).collect();
        for guest in guests {
            let Some(at) = self.guests.iter().position(|g| g.session == guest) else {
                continue;
            };
            let g = guest.read(cx);
            if !g.can_put_away() || g.unsaved || g.chat_mark() != self.guests[at].saved {
                continue;
            }
            let mark = guest.update(cx, |g, cx| {
                g.put_away(cx);
                g.chat_mark()
            });
            self.guests[at].saved = mark;
        }
    }

    pub fn read_again_after_unlock(&mut self, cx: &mut Context<Self>) {
        if self.take_back(cx) {
            self.save_index(cx);
        }
        let guests: Vec<Entity<Session>> = self.guests.iter().map(|g| g.session.clone()).collect();
        for guest in guests {
            let Some(mark) = guest.update(cx, |g, cx| g.take_back(cx).then(|| g.chat_mark()))
            else {
                continue;
            };
            if let Some(at) = self.guests.iter().position(|g| g.session == guest) {
                self.guests[at].saved = mark;
            }
        }
    }

    fn can_put_away(&self) -> bool {
        self.locked_chat.is_none()
            && !self.items.is_empty()
            && !self.conv_live()
            && self.pending.is_none()
            && self.thread.is_none()
    }

    fn put_away(&mut self, cx: &mut Context<Self>) {
        let id = self.conversation.clone();
        let task = self.chat_task.clone();
        let composer = (
            std::mem::take(&mut self.attached),
            std::mem::take(&mut self.attached_workspaces),
            std::mem::take(&mut self.attached_comments),
            std::mem::take(&mut self.files),
        );
        let error = self.error.take();
        self.reset_chat();
        self.turns = Vec::new();
        self.items = Vec::new();
        (
            self.attached,
            self.attached_workspaces,
            self.attached_comments,
            self.files,
        ) = composer;
        self.error = error;
        self.saved_chat = self.chat_mark();
        self.locked_chat = Some(LockedChat {
            id,
            task,
            fresh: self.conversation.clone(),
        });
        cx.notify();
    }

    fn take_back(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(locked) = self.locked_chat.take() else {
            return false;
        };
        if self.conversation != locked.fresh || !self.items.is_empty() || self.conv_live() {
            return false;
        }
        let chat = match self.read_talk(&locked.id, cx) {
            Ok(Some(text)) => serde_json::from_str::<Value>(&text).map_err(|e| e.to_string()),
            Ok(None) => Err(say!("保存した中身がありません").to_owned()),
            Err(e) => Err(e.to_string()),
        };
        let chat = match chat {
            Ok(chat) => chat,
            Err(error) => {
                let title = match &locked.task {
                    Some((_, title)) => title.clone(),
                    None => self
                        .chats
                        .iter()
                        .find(|c| c.id == locked.id)
                        .map_or_else(|| SharedString::from(say!("会話")), |c| c.title.clone()),
                };
                self.error = Some(
                    say!(
                        "ロックを解除したあと、「{title}」を開けませんでした: {error}",
                        title,
                        error
                    )
                    .into(),
                );
                cx.notify();
                return false;
            }
        };
        self.load_chat(&chat);
        self.settle();
        self.conversation = locked.id;
        self.chat_task = locked.task;
        self.saved_chat = self.chat_mark();
        cx.notify();
        true
    }

    fn conv_live(&self) -> bool {
        self.busy
            || self.room.is_some()
            || !self.queued.is_empty()
            || !self.routing.is_empty()
            || !self.edits.is_empty()
    }

    fn tracks(&self) -> bool {
        self.auto && !self.tracking.is_empty()
    }

    pub fn chat_running(&self, id: &str) -> bool {
        self.background.iter().any(|conv| conv.conversation == id)
    }

    pub fn chat_working(&self, id: &str) -> bool {
        self.background
            .iter()
            .any(|conv| conv.conversation == id && conv.busy)
    }

    pub fn running_behind(&self) -> usize {
        self.background.len()
    }

    fn swap_conv(&mut self, other: &mut Conv) {
        macro_rules! swap {
            ($($field:ident),* $(,)?) => {
                $(std::mem::swap(&mut self.$field, &mut other.$field);)*
            };
        }
        swap!(
            turns,
            pool_rules,
            context_used,
            context_parts,
            squeezed,
            items,
            item_times,
            tool_spans,
            reactions,
            heard_later,
            edited,
            unread,
            edits,
            asked,
            turn_user,
            allowed,
            lack_noticed,
            conversation,
            chat_task,
            bot,
            busy,
            busy_since,
            streaming,
            pending,
            task,
            running,
            cli_thinking,
            cli_doing,
            job_title,
            agent_handles,
            agent_wait,
            own_command,
            auto,
            auto_mark,
            held_turns,
            auto_kind,
            auto_tasks,
            auto_shown,
            auto_error,
            auto_log,
            arranging,
            tracking,
            queued,
            routing,
            rerouted,
            routing_seq,
            routing_items,
            sending_files,
            saved_chat,
            turn_shell,
            chat_ai,
            room,
            apart,
        );
    }

    fn leave(&mut self, cx: &mut Context<Self>) {
        self.persist(cx);
        if !self.conv_live() {
            self.reset_chat();
            return;
        }
        if !self.auto && !self.worker && self.room.is_none() {
            let mark = self.chat_mark();
            if mark != self.saved_chat && self.save_chat(cx) {
                self.saved_chat = mark;
            }
        }
        let id = self.conversation.clone();
        self.chat_ai = self.own_choice();
        let mut conv = Conv::new(self.bot.clone(), self.turn_shell.clone());
        self.swap_conv(&mut conv);
        self.background.push(conv);
        self.reaction_wait = None;
        self.attached.clear();
        self.attached_workspaces.clear();
        self.attached_comments.clear();
        self.files.clear();
        self.error = None;
        let _ = self.in_conv(&id, true, cx, |_, _| ());
    }

    fn in_conv<R>(
        &mut self,
        id: &str,
        settle: bool,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Self, &mut Context<Self>) -> R,
    ) -> Option<R> {
        if self.conversation == id {
            return Some(f(self, cx));
        }
        let at = self
            .background
            .iter()
            .position(|conv| conv.conversation == id)?;
        let mut conv = self.background.remove(at);
        self.swap_conv(&mut conv);
        self.front = Some(conv.conversation.clone());
        let composer = (
            std::mem::take(&mut self.attached),
            std::mem::take(&mut self.attached_workspaces),
            std::mem::take(&mut self.attached_comments),
            std::mem::take(&mut self.files),
        );
        let result = f(self, cx);
        let mut done = false;
        if settle {
            self.answer_edits(cx);
            self.send_next_queued(cx);
            if !self.conv_live() {
                let mark = self.chat_mark();
                done = mark == self.saved_chat || self.save_chat(cx);
            }
        }
        (
            self.attached,
            self.attached_workspaces,
            self.attached_comments,
            self.files,
        ) = composer;
        self.swap_conv(&mut conv);
        self.front = None;
        if !done {
            self.background.insert(at.min(self.background.len()), conv);
        }
        cx.notify();
        Some(result)
    }

    pub fn open_chat(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::OpenChat { id: id.to_owned() }) {
            return;
        }
        if id == self.conversation {
            return;
        }
        let (owner, carried) = (self.draft_owner(cx), self.carried());
        if self.chat_running(id) {
            self.leave(cx);
            if let Some(at) = self.background.iter().position(|c| c.conversation == id) {
                let mut conv = self.background.remove(at);
                let before = self.bot.clone();
                self.swap_conv(&mut conv);
                let bot = std::mem::replace(&mut self.bot, before);
                self.follow_chat_bot(bot, cx);
            }
            self.leave_carried(owner, carried, cx);
            self.follow_bot(cx);
            self.save_index(cx);
            cx.notify();
            return;
        }
        let Some(info) = self.chats.iter().find(|c| c.id == id).cloned() else {
            return;
        };
        if self
            .parallel
            .iter()
            .any(|p| !p.done && p.session.read(cx).conversation == id)
        {
            self.error = Some(
                say!(
                    "「{title}」は並列で動いています。終わってから開けます",
                    title = info.title
                )
                .into(),
            );
            cx.notify();
            return;
        }
        if self.chat_in_pane(id, cx) {
            self.error = Some(open_in_a_pane(&info.title).into());
            cx.notify();
            return;
        }
        self.parallel
            .retain(|p| p.session.read(cx).conversation != id);
        let chat = match self.read_talk(id, cx) {
            Ok(Some(text)) => serde_json::from_str::<Value>(&text).map_err(|e| e.to_string()),
            Ok(None) => Err(say!("保存した中身がありません").to_owned()),
            Err(e) => Err(e.to_string()),
        };
        let chat = match chat {
            Ok(chat) => chat,
            Err(error) => {
                self.error = Some(
                    say!(
                        "会話「{title}」を開けませんでした: {error}",
                        title = info.title,
                        error
                    )
                    .into(),
                );
                cx.notify();
                return;
            }
        };
        self.leave(cx);
        self.load_chat(&chat);
        self.settle();
        self.conversation = info.id.clone();
        self.follow_chat_bot(info.bot.clone(), cx);
        self.leave_carried(owner, carried, cx);
        self.chat_task = info.task.map(|task| (task, info.title));
        self.bot_choice_for_old_chat(cx);
        self.follow_bot(cx);
        self.saved_chat = self.chat_mark();
        self.save_index(cx);
        cx.notify();
    }

    pub fn delete_chat(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::DeleteChat { id: id.to_owned() }) || self.only_views(cx) {
            return;
        }
        if let Some(at) = self.background.iter().position(|c| c.conversation == id) {
            let mut conv = self.background.remove(at);
            self.swap_conv(&mut conv);
            self.stop(cx);
            self.swap_conv(&mut conv);
        }
        let shown = self
            .guest_at(id, cx)
            .map(|at| self.guests[at].session.clone());
        if let Some(guest) = &shown {
            guest.update(cx, |g, cx| g.stop(cx));
        }
        while let Some(at) = self.guests.iter().position(|g| {
            g.session
                .read(cx)
                .thread
                .as_ref()
                .is_some_and(|of| of.chat == id)
        }) {
            let guest = self.guests.remove(at);
            guest.session.update(cx, |g, cx| g.stop(cx));
        }
        for p in &self.parallel {
            p.session.update(cx, |w, _| {
                if w.thread.as_ref().is_some_and(|of| of.chat == id) {
                    w.thread = None;
                }
            });
        }
        let gone = match self.delete_room(id, cx) {
            Ok(gone) => gone,
            Err(e) => {
                self.error = Some(say!("AI の会話を消せませんでした: {e}", e).into());
                cx.notify();
                return;
            }
        };
        self.threads.retain(|t| t.of.chat != id);
        self.chats.retain(|c| c.id != id);
        for chat in std::iter::once(id).chain(gone.iter().map(String::as_str)) {
            let staged = malakt_ai::stage::folder(&self.config.staged, chat);
            if let Err(error) = malakt_ai::stage::clear(&staged) {
                self.error = Some(error.into());
            }
        }
        if id == self.conversation {
            self.drop_deleted_chat(cx);
        }
        if let Some(guest) = shown {
            let mark = guest.update(cx, |g, cx| {
                g.drop_deleted_chat(cx);
                g.chat_mark()
            });
            if let Some(at) = self.guests.iter().position(|g| g.session == guest) {
                self.guests[at].saved = mark;
            }
        }
        self.save_index(cx);
        cx.notify();
    }

    fn drop_deleted_chat(&mut self, cx: &mut Context<Self>) {
        self.kill_command();
        self.kill_agents();
        if self.busy && self.room.is_none() {
            self.stop(cx);
        }
        let mut gone = Conv::new(self.bot.clone(), self.turn_shell.clone());
        self.swap_conv(&mut gone);
        self.reset_chat();
        self.unsaved = false;
        self.saved_chat = self.chat_mark();
        cx.notify();
    }

    pub fn chat_about_task(&mut self, id: &str, title: SharedString, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::ChatAboutTask {
            id: id.to_owned(),
            title: title.clone(),
        }) {
            return;
        }
        if self.chat_task.as_ref().is_some_and(|(task, _)| task == id) {
            return;
        }
        let have = self
            .chats
            .iter()
            .find(|c| c.task.as_deref() == Some(id))
            .map(|c| c.id.clone());
        match have {
            Some(chat) => self.open_chat(&chat, cx),
            None => {
                self.clear(cx);
                self.chat_task = Some((id.to_owned(), title.clone()));
                self.attach_task(id, title, cx);
            }
        }
    }

    pub fn ask_to_type(&mut self, text: Option<String>, cx: &mut Context<Self>) {
        if text.is_none() {
            self.to_type = None;
        }
        if self.ask_owner(cx, || Cmd::AskToType { text: text.clone() }) {
            return;
        }
        self.to_type = text;
        cx.notify();
    }

    pub fn attach_task(&mut self, id: &str, title: SharedString, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::AttachTask {
            id: id.to_owned(),
            title: title.clone(),
        }) {
            return;
        }
        if self.attached.iter().any(|(have, _)| have == id) {
            return;
        }
        self.attached.push((id.to_owned(), title));
        cx.notify();
    }

    pub fn detach_task(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::DetachTask { id: id.to_owned() }) {
            return;
        }
        self.attached.retain(|(have, _)| have != id);
        cx.notify();
    }

    pub fn attach_workspace(&mut self, id: &str, name: SharedString, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::AttachWorkspace {
            id: id.to_owned(),
            name: name.clone(),
        }) {
            return;
        }
        if self.attached_workspaces.iter().any(|(have, _)| have == id) {
            return;
        }
        self.attached_workspaces.push((id.to_owned(), name));
        cx.notify();
    }

    pub fn detach_workspace(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::DetachWorkspace { id: id.to_owned() }) {
            return;
        }
        self.attached_workspaces.retain(|(have, _)| have != id);
        cx.notify();
    }

    pub fn attach_comment(&mut self, id: &str, name: SharedString, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::AttachComment {
            id: id.to_owned(),
            name: name.clone(),
        }) {
            return;
        }
        if self.attached_comments.iter().any(|(have, _)| have == id) {
            return;
        }
        self.attached_comments.push((id.to_owned(), name));
        cx.notify();
    }

    pub fn detach_comment(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::DetachComment { id: id.to_owned() }) {
            return;
        }
        self.attached_comments.retain(|(have, _)| have != id);
        cx.notify();
    }

    fn shelf(&self) -> Shelf {
        Shelf::new(self.config.files.clone())
    }

    pub fn files_loading(&self) -> bool {
        self.files.iter().any(|f| f.part.is_none())
    }

    fn loading_file(&mut self, name: &str) -> u64 {
        let id = next_file();
        self.files.push(AttachedFile {
            id,
            name: name.to_owned().into(),
            part: None,
        });
        id
    }

    fn file_loaded(&mut self, id: u64, result: &Result<FilePart, String>, cx: &mut Context<Self>) {
        let left = self.left_carried.values_mut().flat_map(|c| &mut c.files);
        let mut held = self.files.iter_mut().chain(left).filter(|f| f.id == id);
        let Some(first) = held.next() else {
            return;
        };
        match result {
            Ok(part) => {
                for file in std::iter::once(first).chain(held) {
                    file.name = part.name.clone().into();
                    file.part = Some(part.clone());
                }
            }
            Err(error) => {
                self.files.retain(|f| f.id != id);
                for left in self.left_carried.values_mut() {
                    left.files.retain(|f| f.id != id);
                }
                self.add_error(error.clone());
            }
        }
        cx.notify();
    }

    fn take_loaded(&mut self, files: Vec<AttachedFile>, cx: &App) -> Vec<AttachedFile> {
        let mut taken = Vec::new();
        for mut file in files {
            let loaded = cx.try_global::<LoadedFiles>();
            let loaded = loaded.and_then(|loaded| loaded.0.get(&file.id).cloned());
            if file.part.is_none() {
                match loaded {
                    Some(Ok(part)) => {
                        file.name = part.name.clone().into();
                        file.part = Some(part);
                    }
                    Some(Err(error)) => {
                        self.add_error(error);
                        continue;
                    }
                    None => {}
                }
            }
            if let Some(part) = &mut file.part {
                let whole = part.kind == Kind::Other || part.hash.is_empty();
                if !whole && part.data.is_none() && part.text.is_none() {
                    *part = self.shelf().load(&part.to_json());
                }
            }
            taken.push(file);
        }
        taken
    }

    fn add_error(&mut self, error: String) {
        self.error = Some(match self.error.take() {
            Some(before) => format!("{before}\n{error}").into(),
            None => error.into(),
        });
    }

    pub fn attach_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::AttachPaths {
            paths: paths.clone(),
        }) {
            return;
        }
        for path in paths {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let id = self.loading_file(&name);
            let shelf = self.shelf();
            let read = cx
                .background_executor()
                .spawn(async move { shelf.put_path(&path) });
            cx.spawn(async move |this, cx| {
                let result = read.await;
                cx.update(|cx| deliver_file(&this, id, result, cx));
            })
            .detach();
        }
        cx.notify();
    }

    pub fn attach_bytes(&mut self, name: &str, bytes: Vec<u8>, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::AttachBytes {
            name: name.to_owned(),
            bytes: bytes.clone(),
        }) {
            return;
        }
        let id = self.loading_file(name);
        let (shelf, name) = (self.shelf(), name.to_owned());
        let read = cx.background_executor().spawn(async move {
            shelf
                .put(&name, bytes)
                .map_err(|e| say!("「{name}」を添えられませんでした: {e}", name, e))
        });
        cx.spawn(async move |this, cx| {
            let result = read.await;
            cx.update(|cx| deliver_file(&this, id, result, cx));
        })
        .detach();
        cx.notify();
    }

    pub fn ref_gone(&mut self, kind: RefKind, name: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::RefGone {
            kind,
            name: name.to_owned(),
        }) {
            return;
        }
        self.error = Some(
            match kind {
                RefKind::Task => say!("タスク「{name}」は削除されています", name),
                RefKind::Workspace => say!("ワークスペース「{name}」は削除されています", name),
                RefKind::Comment => say!("コメント「{name}」は削除されています", name),
            }
            .into(),
        );
        cx.notify();
    }

    pub fn file_gone(&mut self, name: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::FileGone {
            name: name.to_owned(),
        }) {
            return;
        }
        self.error = Some(file_missing(name).into());
        cx.notify();
    }

    pub fn detach_file(&mut self, id: u64, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::DetachFile { id }) {
            return;
        }
        self.files.retain(|f| f.id != id);
        cx.notify();
    }

    fn task_title(&self, id: &str, cx: &App) -> Option<SharedString> {
        let task = self.db.read(cx).store.task(id).ok()?;
        Some(task.title.clone().into())
    }

    fn reread_chat_task(&mut self, cx: &App) {
        let Some((id, _)) = &self.chat_task else {
            return;
        };
        if let Some(title) = self.task_title(id, cx) {
            self.chat_task = Some((id.clone(), title));
        }
    }

    fn read_attached(
        &self,
        attached: &[(String, SharedString)],
        workspaces: &[(String, SharedString)],
        comments: &[(String, SharedString)],
        cx: &mut Context<Self>,
    ) -> Result<(String, Vec<ShownRef>), String> {
        let mut extra = String::new();
        let mut refs = Vec::new();
        let kinds = [
            (carried::Kind::Task, RefKind::Task, attached),
            (carried::Kind::Workspace, RefKind::Workspace, workspaces),
            (carried::Kind::Comment, RefKind::Comment, comments),
        ];
        for (kind, shown, list) in kinds {
            for (id, name) in list {
                let title = match shown {
                    RefKind::Task => self.task_title(id, cx),
                    RefKind::Workspace | RefKind::Comment => None,
                };
                let name = title.unwrap_or_else(|| name.clone());
                let one = carried::Carried {
                    kind,
                    id: id.clone(),
                    name: name.to_string(),
                };
                let read = self
                    .db
                    .update(cx, |db, _| tools::carried_context(&mut db.store, &one));
                extra.push_str(&read?);
                refs.push(ShownRef {
                    kind: shown,
                    id: id.clone(),
                    name,
                });
            }
        }
        Ok((extra, refs))
    }

    pub(crate) fn with_files_from_phone<T>(
        &mut self,
        files: &[Value],
        cx: &mut Context<Self>,
        send: impl FnOnce(&mut Self, &mut Context<Self>) -> T,
    ) -> Result<T, String> {
        let shelf = self.shelf();
        let root = shelf.dir.canonicalize().unwrap_or_default();
        let mut chosen = Vec::new();
        for file in files {
            let part = shelf.load(file);
            let kept = part.path.canonicalize();
            if part.hash.is_empty() || !kept.is_ok_and(|path| path.starts_with(&root)) {
                return Err(say!("「{name}」を添えられませんでした", name = part.name));
            }
            chosen.push(AttachedFile {
                id: next_file(),
                name: part.name.clone().into(),
                part: Some(part),
            });
        }
        let own = std::mem::replace(&mut self.files, chosen);
        let sent = send(self, cx);
        self.files = own;
        Ok(sent)
    }

    fn send_queued(&mut self, queued: &Queued, cx: &mut Context<Self>) -> bool {
        self.from_phone = queued.phone;
        let sent = self.send(&queued.text, queued.place.clone(), cx);
        self.from_phone = false;
        sent
    }

    pub(crate) fn send_from_phone(
        &mut self,
        text: &str,
        place: String,
        workspace: Option<String>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.take_back(cx);
        self.from_phone = true;
        let steers = self.busy;
        let refused = match steers {
            true => self.refuses(text, cx),
            false => self.send_blocked(text, cx),
        };
        if refused.is_none() && !steers {
            self.phone_workspace = Some(workspace);
        }
        let sent = refused.is_none() && self.send(text, place, cx);
        self.from_phone = false;
        if sent {
            return Ok(());
        }
        if refused.is_none() && !steers {
            self.leave_phone();
        }
        let why = self.error.as_ref().map(ToString::to_string);
        Err(refused
            .map(str::to_owned)
            .or(why)
            .unwrap_or_else(|| say!("送れませんでした").into()))
    }

    pub(crate) fn leave_phone(&mut self) {
        self.phone_workspace = None;
    }

    fn refuses(&self, text: &str, cx: &App) -> Option<&'static str> {
        let locked = !self.db.read(cx).unlocked
            && !self.routine
            && !self.from_phone
            && self.errand.as_ref().is_none_or(|one| one.asked.is_none());
        if text.trim().is_empty() && self.files.is_empty() {
            Some(tell(UNSENT_EMPTY))
        } else if locked {
            Some(tell(UNSENT_LOCKED))
        } else if self.db.read(cx).only_views() {
            Some(tell(UNSENT_AT_PHONE))
        } else if self.files_loading() {
            Some(tell(UNSENT_LOADING))
        } else if !self.auto && self.bot_gone(cx) {
            Some(tell(UNSENT_BOT_GONE))
        } else {
            None
        }
    }

    pub fn send_blocked(&self, text: &str, cx: &App) -> Option<&'static str> {
        self.refuses(text, cx).or(match self.key {
            KeyState::Missing if self.provider == Provider::ChatGpt => {
                Some(tell(UNSENT_SIGNED_OUT))
            }
            KeyState::Missing if self.provider == Provider::GrokBuild => {
                Some(tell(UNSENT_GROK_SIGNED_OUT))
            }
            KeyState::Missing if self.provider.needs_key() => Some(tell(UNSENT_NO_KEY)),
            KeyState::Failed(_) => Some(tell(UNSENT_KEY_FAILED)),
            _ => None,
        })
    }

    pub fn can_ask_again(&self, cx: &App) -> bool {
        let items = self.shown_items();
        let ended_badly = match items.last() {
            Some(Item::Error(_)) => true,
            Some(Item::Notice(text)) => stopped_parts(text).is_some(),
            _ => false,
        };
        ended_badly
            && !self.busy
            && !self.db.read(cx).only_views()
            && (self.is_mirror() || self.uses_room(cx))
            && items.iter().any(|item| matches!(item, Item::User(_)))
    }

    pub fn ask_again(&mut self, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::AskAgain) || !self.can_ask_again(cx) {
            return;
        }
        self.leave_phone();
        self.in_room(cx, |_, talks, chat| talks.rooms.again(chat));
        cx.notify();
    }

    pub fn sign_in(&mut self, service: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SignIn {
            service: service.to_owned(),
        }) {
            return;
        }
        let found = self
            .provider_named(service)
            .and_then(|provider| Some((provider.compat()?, self.shell_beside(provider))));
        let Some((agent, chosen)) = found else {
            return;
        };
        let shell = malakt_ai::acp::sign_in_shell(agent.name, self.chat_id())
            .unwrap_or_else(|| crate::term::agent_shell(chosen.as_deref(), cx));
        let chosen = chosen.filter(|id| crate::term::agent_shell(Some(id.as_str()), cx) == shell);
        let line = malakt_ai::acp::sign_in_line(agent.base, &shell);
        crate::term::shared(cx).update(cx, |terms, cx| {
            terms.open_to_sign_in(chosen.as_deref(), &shell, &line, cx)
        });
    }

    pub fn send(&mut self, text: &str, place: String, cx: &mut Context<Self>) -> bool {
        if self.is_mirror() {
            let text = text.trim();
            if self.refuses(text, cx).is_some() {
                return false;
            }
            return self.ask_owner(cx, || Cmd::Send {
                text: text.to_owned(),
                place,
            });
        }
        if !self.from_phone && !self.busy {
            self.leave_phone();
        }
        self.send_shown(text, place, None, cx)
    }

    pub fn send_alone(&mut self, text: &str, place: String, cx: &mut Context<Self>) -> bool {
        if self.is_mirror() {
            let text = text.trim();
            if self.refuses(text, cx).is_some() {
                return false;
            }
            return self.ask_owner(cx, || Cmd::SendAlone {
                text: text.to_owned(),
                place,
            });
        }
        let attached = std::mem::take(&mut self.attached);
        let workspaces = std::mem::take(&mut self.attached_workspaces);
        let comments = std::mem::take(&mut self.attached_comments);
        let files = std::mem::take(&mut self.files);
        let sent = self.send(text, place, cx);
        self.attached = attached;
        self.attached_workspaces = workspaces;
        self.attached_comments = comments;
        self.files = files;
        sent
    }

    fn show_sent(
        &mut self,
        text: &str,
        refs: Vec<ShownRef>,
        files: Vec<ShownFile>,
    ) -> Option<(usize, usize)> {
        let first = self.items.len();
        if !refs.is_empty() {
            self.items.push(Item::Refs(refs));
        }
        if !files.is_empty() {
            self.items.push(Item::Files(files));
        }
        if !text.is_empty() {
            self.items.push(Item::User(text.to_owned().into()));
        }
        if self.items.len() == first {
            return None;
        }
        self.item_times.insert(first, malakt_core::now_ms());
        Some((first, self.items.len() - 1))
    }

    fn show_waiting(
        &mut self,
        text: &str,
        cx: &mut Context<Self>,
    ) -> Result<Option<(usize, usize)>, String> {
        if self.auto {
            return Ok(None);
        }
        let (_, refs) = self.read_attached(
            &self.attached.clone(),
            &self.attached_workspaces.clone(),
            &self.attached_comments.clone(),
            cx,
        )?;
        let files = self
            .files
            .iter()
            .filter_map(|f| f.part.as_ref())
            .map(shown_file)
            .collect();
        Ok(self.show_sent(text, refs, files))
    }

    fn send_shown(
        &mut self,
        text: &str,
        place: String,
        shown: Option<(usize, usize)>,
        cx: &mut Context<Self>,
    ) -> bool {
        let text = text.trim().to_owned();
        if self.refuses(&text, cx).is_some() {
            return false;
        }
        if !self.busy || self.uses_room(cx) {
            return self.say_in_room(&text, place, false, cx);
        }
        if self.busy && self.files.is_empty() && is_stop(&text) {
            let at = self.items.len();
            self.items.push(Item::User(text.into()));
            self.item_times.insert(at, malakt_core::now_ms());
            self.stop(cx);
            if !matches!(self.items.last(), Some(Item::Notice(_))) {
                self.items.push(Item::Notice(say!("中止しました。").into()));
            }
            cx.notify();
            return true;
        }
        let shown = match shown {
            Some(shown) => Some(shown),
            None => match self.show_waiting(&text, cx) {
                Ok(shown) => shown,
                Err(error) => {
                    self.error = Some(error.into());
                    cx.notify();
                    return false;
                }
            },
        };
        self.sent_seq += 1;
        self.queued.push(Queued {
            seq: self.sent_seq,
            text,
            place,
            attached: std::mem::take(&mut self.attached),
            attached_workspaces: std::mem::take(&mut self.attached_workspaces),
            attached_comments: std::mem::take(&mut self.attached_comments),
            files: std::mem::take(&mut self.files),
            shown,
            phone: self.from_phone,
        });
        self.agent_wait.poke();
        cx.notify();
        true
    }

    pub fn stop(&mut self, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::Stop) {
            return;
        }
        if self.room.is_some() {
            self.stop_room(cx);
            return;
        }
        if !self.busy {
            if let Some(at) = self.own_behind() {
                if let Some(handle) = self.background[at].running.take() {
                    match handle.kill() {
                        Ok(()) => self.push_shell(LineKind::Info, say!("強制終了しました")),
                        Err(e) => {
                            self.push_shell(
                                LineKind::Err,
                                &say!("強制終了できませんでした: {e}", e),
                            );
                            self.error =
                                Some(say!("コマンドを強制終了できませんでした: {e}", e).into());
                        }
                    }
                }
                cx.notify();
                return;
            }
        }
        self.leave_unread();
        let killed = self.kill_command() | self.kill_agents();
        if !self.busy || self.own_command {
            if killed {
                cx.notify();
            }
            return;
        }
        let edits = std::mem::take(&mut self.edits);
        for edit in edits {
            self.heard_later.push(HeardLater::Note(format!(
                "ユーザーが、前に送った発言「{}」を「{}」に書き直しました。",
                clip_chars(&edit.old, MAX_EDIT_OLD_CHARS),
                edit.new
            )));
        }
        self.task = None;
        self.auto_error = Some(stopped_reason().into());
        self.finish();
        cx.notify();
    }

    async fn read_source(
        this: &Live,
        config: &AiConfig,
        link: &Linked,
        cx: &mut AsyncApp,
    ) -> (String, Option<String>) {
        match Self::fetch(this, config, link, cx).await {
            Ok(content) => (format!("\n\n[{} の中身]\n{content}", link.url()), None),
            Err(error) => {
                let note = say!(
                    "{url} を取得できませんでした: {error}",
                    url = link.url(),
                    error
                );
                (format!("\n\n[{note}]"), Some(note))
            }
        }
    }

    fn kill_command(&mut self) -> bool {
        let Some(handle) = self.running.take() else {
            return false;
        };
        match handle.kill() {
            Ok(()) => self.push_shell(LineKind::Info, say!("強制終了しました")),
            Err(e) => {
                self.push_shell(LineKind::Err, &say!("強制終了できませんでした: {e}", e));
                self.error = Some(say!("コマンドを強制終了できませんでした: {e}", e).into());
            }
        }
        true
    }

    fn kill_agents(&mut self) -> bool {
        let waited = self.agent_wait.left() > 0;
        self.agent_wait.clear();
        let handles = std::mem::take(&mut self.agent_handles);
        let mut failed: Vec<String> = Vec::new();
        for handle in &handles {
            if let Err(e) = handle.kill() {
                failed.push(e.to_string());
            }
        }
        if !failed.is_empty() {
            let text = say!(
                "エージェントのコマンドを強制終了できませんでした: {failed}",
                failed = failed.join(say!("、"))
            );
            self.push_shell(LineKind::Err, &text);
            self.error = Some(text.into());
        }
        waited || !handles.is_empty()
    }

    fn settle(&mut self) {
        let mut answered: Vec<&str> = Vec::new();
        let mut open: Vec<(String, String)> = Vec::new();
        for turn in &self.turns {
            match turn {
                Turn::Tool { id, .. } => answered.push(id),
                Turn::Assistant { calls, .. } => {
                    open.extend(calls.iter().map(|c| (c.id.clone(), c.name.clone())))
                }
                Turn::User(_) | Turn::Files(_) => {}
            }
        }
        open.retain(|(id, _)| !answered.contains(&id.as_str()));
        for (id, name) in open {
            self.turns.push(Turn::Tool {
                id,
                name,
                output: "ユーザーが中止しました".into(),
                is_error: true,
            });
        }
    }

    pub fn answer(&mut self, decision: Decision, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::Answer { decision }) {
            return;
        }
        let Some(pending) = self.pending.take() else {
            return;
        };
        if decision == Decision::AllowAlways && !self.allowed.contains(&pending.tool) {
            self.allowed.push(pending.tool.clone());
        }
        match pending.ask {
            Some(ask) => self.decide_in_room(ask, decision, cx),
            None => drop(pending.answer.try_send(decision)),
        }
        cx.notify();
    }

    fn shell_seen(&self, cx: &App) -> bool {
        self.shell_place != ShellPlace::Closed
            && cx
                .try_global::<crate::term::SharedTerms>()
                .is_none_or(|terms| terms.0.read(cx).active.is_none())
    }

    fn push_shell(&mut self, kind: LineKind, text: &str) {
        if !matches!(kind, LineKind::Out | LineKind::Err) {
            self.ansi = ansi::State::default();
        }
        let (text, spans) = ansi::parse(text, &mut self.ansi);
        let text: SharedString = text.into();
        if self.auto_mark.is_some() {
            if self.auto_log.len() == RUN_LOG_LINES {
                self.auto_log.pop_front();
            }
            self.auto_log.push_back(text.clone());
        }
        self.shell_rev += 1;
        self.shell.push(ShellLine { kind, text, spans });
        if self.shell.len() > MAX_SHELL_LINES + MAX_SHELL_LINES / 4 {
            let extra = self.shell.len() - MAX_SHELL_LINES;
            self.shell.drain(..extra);
            self.shell_dropped += extra;
        }
    }

    pub fn clear_shell(&mut self, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::ClearShell) {
            return;
        }
        self.shell_dropped += self.shell.len();
        self.shell.clear();
        self.shell_rev += 1;
        cx.notify();
    }

    pub fn cwd_label(&self) -> String {
        match dirs::home_dir() {
            Some(home) => match self.cwd.strip_prefix(&home) {
                Ok(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
                Ok(rest) => format!("~/{}", rest.display()).replace('\\', "/"),
                Err(_) => self.cwd.display().to_string(),
            },
            None => self.cwd.display().to_string(),
        }
    }

    pub fn run_user_command(&mut self, command: &str, cx: &mut Context<Self>) -> bool {
        let command = command.trim().to_owned();
        if self.busy
            || self.own_behind().is_some()
            || command.is_empty()
            || !self.db.read(cx).unlocked
        {
            return false;
        }
        if self.ask_owner(cx, || Cmd::RunUserCommand {
            command: command.clone(),
        }) {
            return true;
        }
        if self.history.last().map(|h| h.as_ref()) != Some(command.as_str()) {
            self.history.push(command.clone().into());
        }
        self.busy = true;
        self.busy_since = Some(malakt_core::now_ms());
        self.own_command = true;
        let shell = crate::term::ai_shell(cx);
        let conv = self.conversation.clone();
        self.task = Some(cx.spawn(async move |this, cx| {
            let this = Live::at(this, conv);
            let _ = Self::shell_line(&this, &command, &shell, false, cx).await;
            let _ = this.update(cx, |this, cx| {
                this.finish();
                cx.notify();
            });
        }));
        cx.notify();
        true
    }

    async fn shell_line(
        this: &Live,
        command: &str,
        shell: &Shell,
        by_bot: bool,
        cx: &mut AsyncApp,
    ) -> std::io::Result<Output> {
        let dropped = || std::io::Error::other(say!("チャットが閉じられました"));
        let (cwd, ai_shell, bot) = this
            .read_with(cx, |s, cx| {
                let bot = by_bot.then(|| s.bot_env(cx)).flatten();
                (s.cwd.clone(), crate::term::ai_shell(cx), bot)
            })
            .map_err(|_| dropped())?;
        if let Some(target) = cd_target(command).filter(|_| !shell.is_wsl()) {
            let next = resolve_dir(&cwd, target);
            let moved = next.as_ref().is_ok_and(|dir| dir.is_dir());
            let mut output = Output {
                code: Some(if moved { 0 } else { 1 }),
                ..Output::default()
            };
            this.update(cx, |s, cx| {
                s.push_shell(LineKind::Command, &format!("{} {command}", shell.mark()));
                match next {
                    Ok(dir) if moved => {
                        output.all = format!("今の場所: {}", dir.display());
                        s.cwd = dir;
                    }
                    _ => {
                        output.all = say!("cd: {target}: フォルダが見つかりません", target);
                        s.push_shell(LineKind::Err, &output.all.clone());
                    }
                }
                cx.notify();
            })
            .map_err(|_| dropped())?;
            return Ok(output);
        }
        let kept = match by_bot {
            true => {
                let (line, dir, shell) = (command.to_owned(), cwd.clone(), shell.clone());
                let told = malakt_words::held();
                cx.background_executor()
                    .spawn(async move { told.run(|| crate::term::keep_first(&line, &dir, &shell)) })
                    .await
                    .map_err(std::io::Error::other)?
            }
            false => None,
        };
        let mut spec = shell.spec(command);
        spec.cwd = Some(cwd);
        if *shell != ai_shell {
            spec.mark = format!("[{}] {}", shell.label(), shell.mark());
        }
        spec.env.extend(crate::mcp::shell_env());
        spec.env.extend(bot);
        let mut output = Self::run_command(this, spec, cx).await?;
        if let Some(folder) = kept {
            output.all.push('\n');
            output.all.push_str(&malakt_ai::safekeep::note(&folder));
        }
        Ok(output)
    }

    pub fn agent_runs(&self) -> Vec<AgentRun> {
        self.items
            .iter()
            .flat_map(|item| match item {
                Item::Agent(run) | Item::AgentTalk { run, .. } => vec![run.clone()],
                Item::Agents(batch) => batch
                    .jobs
                    .iter()
                    .filter_map(|job| job.run.clone())
                    .collect(),
                _ => Vec::new(),
            })
            .collect()
    }

    fn comment_with_run(&self, name: &str, args: &Value) -> Result<Option<Value>, String> {
        let id = args
            .get("session_id")
            .and_then(Value::as_str)
            .map(str::trim);
        let Some(id) = id.filter(|id| name == "add_comment" && !id.is_empty()) else {
            return Ok(None);
        };
        let run = self.items.iter().find_map(|item| match item {
            Item::Agent(run) | Item::AgentTalk { run, .. } if run.id == id => Some(run),
            Item::Agents(batch) => batch
                .jobs
                .iter()
                .find_map(|job| job.run.as_ref().filter(|run| run.id == id)),
            _ => None,
        });
        let Some(run) = run else {
            return Err(say!("session_id {id} の会話が、このチャットにありません。run_agent の結果の session_id を渡してください", id));
        };
        let mut args = args.clone();
        args[tools::AGENT_RUN_ARG] = serde_json::json!(run);
        Ok(Some(args))
    }

    fn around(&self, agent: bool, work: Option<&side::Work>, cx: &App) -> side::Around {
        let chosen = agent && (self.agent_profile.is_some() || crate::term::acp_chosen(cx));
        let setting = match chosen {
            true => self.agent_shell(cx),
            false => crate::term::ai_shell(cx),
        };
        let fixed = agent && self.agent_profile.is_some();
        around_of(setting, work, fixed, cx)
    }

    fn talk_before(&self, args: &Value) -> Option<AgentRun> {
        let text = |key: &str| args[key].as_str().map(str::trim).filter(|t| !t.is_empty());
        if text("dir").is_some() {
            return None;
        }
        let id = text("session_id")?;
        self.agent_runs().into_iter().rev().find(|run| run.id == id)
    }

    async fn prime_sides(this: &Live, jobs: &[&Value], cx: &mut AsyncApp) {
        use malakt_ai::agent::Cli;
        for args in jobs {
            let Some(cli) = args["agent"].as_str().and_then(Cli::from_key) else {
                continue;
            };
            let Ok(before) = this.read_with(cx, |s, cx| {
                let run = s.talk_before(args)?;
                Some(crate::term::profile_shell(Some(&run.shell), cx))
            }) else {
                return;
            };
            if let Some(ran) = before.filter(Shell::is_wsl) {
                let need = side::Need::cli(cli);
                cx.background_executor()
                    .spawn(async move { side::ready(&ran, &need) })
                    .await;
            }
            let Some(work) = args["dir"].as_str().and_then(side::of_path) else {
                continue;
            };
            let Ok(around) = this.read_with(cx, |s, cx| {
                around_of(s.turn_shell.clone(), Some(&work), false, cx)
            }) else {
                return;
            };
            let need = side::Need::cli(cli);
            cx.background_executor()
                .spawn(async move {
                    side::shell_for(Some(&work), &around, |shell| side::ready(shell, &need))
                })
                .await;
        }
    }

    fn plan_agent(&self, args: &Value, for_task: bool, cx: &App) -> Result<AgentPlan, String> {
        use malakt_ai::agent::{self, Cli};
        let text = |key: &str| {
            args.get(key)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|t| !t.is_empty())
        };
        let Some(cli) = text("agent").and_then(Cli::from_key) else {
            let known: Vec<&str> = Cli::ALL.iter().map(|c| c.key()).collect();
            return Err(say!(
                "agent は {names} のどれかにしてください",
                names = known.join(say!("・"))
            ));
        };
        let Some(prompt) = text("prompt") else {
            return Err(say!("prompt が必要です").into());
        };
        let (session, resume) = match text("session_id") {
            Some(id) if agent::is_session(id) => {
                if let Some(busy) = crate::term::bot::busy(id, cx) {
                    return Err(busy);
                }
                (Some(id.to_owned()), true)
            }
            Some(id) => return Err(say!("session_id が会話の ID の形ではありません: {id}", id)),
            None => (cli.names_session().then(agent::new_session), false),
        };
        let (mut cwd, mut shell) = (self.cwd.clone(), self.turn_shell.clone());
        let mut before_inner = None;
        if let Some(run) = self.talk_before(args) {
            let ran = crate::term::profile_shell(Some(&run.shell), cx);
            let need = side::Need::cli(cli);
            if let Some(ran) = side::resumed(&shell, ran, |shell| side::ready(shell, &need)) {
                shell = ran;
                before_inner = run.inner;
                let dir = std::path::PathBuf::from(run.dir);
                if dir.is_dir() {
                    cwd = dir;
                }
            }
        }
        if let Some(work) = text("dir").and_then(side::of_path) {
            let around = around_of(shell, Some(&work), false, cx);
            let need = side::Need::cli(cli);
            shell = side::shell_for(Some(&work), &around, |shell| side::ready(shell, &need));
        }
        let (dir, inner) = match text("dir") {
            Some(dir) if shell.is_wsl() => (cwd, Some(malakt_term::drop::wsl_path(dir))),
            Some(dir) => match resolve_dir(&cwd, dir) {
                Ok(path) if path.is_dir() => (path, None),
                _ => return Err(no_folder(dir)),
            },
            None => (cwd, before_inner),
        };
        let (brief, reads) = self.agent_brief(cli, &shell, cx)?;
        let brief = if resume { String::new() } else { brief };
        let prompt_sent = match shell.is_wsl() {
            true => {
                let roots = [files_dir(), self.config.staged.clone()];
                side::localize(prompt, &roots.map(|dir| dir.display().to_string()))
            }
            false => prompt.to_owned(),
        };
        let run = agent::Run {
            cli,
            program: self
                .agent_program
                .clone()
                .unwrap_or_else(|| cli.program().to_owned()),
            session,
            resume,
            prompt: format!(
                "{prompt_sent}{brief}{}",
                if for_task { agent::MADE_URLS_ASK } else { "" }
            ),
            options: text("options").unwrap_or_default().to_owned(),
            inner_dir: inner.clone(),
            reads,
        };
        let prompts = std::env::temp_dir().join("malakt-mahoz-agent");
        let (mut spec, prompt_file) = agent::spec(&shell, &run, &prompts).map_err(|e| {
            say!(
                "頼む文を {path} に書けませんでした: {e}",
                path = prompts.display(),
                e
            )
        })?;
        spec.cwd = Some(dir.clone());
        if shell != crate::term::ai_shell(cx) {
            spec.mark = format!("[{}] {}", shell.label(), shell.mark());
        }
        spec.env.extend(crate::mcp::shell_env());
        spec.env.extend(self.bot_env(cx));
        Ok(AgentPlan {
            asked: prompt.to_owned(),
            cli,
            run,
            spec,
            shell,
            dir,
            inner,
            _prompt: prompt_file,
        })
    }

    async fn ask_shell(this: &Live, command: String, cx: &mut AsyncApp) -> Result<String, String> {
        let gone = |_| say!("チャットが閉じられました").to_owned();
        let shell = this
            .read_with(cx, |s, _| s.turn_shell.clone())
            .map_err(gone)?;
        let (tx, rx) = async_channel::unbounded();
        let running = {
            let (this, tx, told) = (this.clone(), tx.clone(), malakt_words::held());
            let command = command.clone();
            cx.spawn(async move |cx| {
                let result =
                    told.during(Self::shell_line(&this, &command, &shell, true, cx))
                        .await
                        .map(|output| {
                            format!(
                                "終了コード: {}\n{}",
                                output.code.map_or("なし（強制終了）".to_owned(), |c| c
                                    .to_string()),
                                output.all
                            )
                        })
                        .map_err(|e| told.run(|| say!("コマンドを起動できませんでした: {e}", e)));
                let _ = tx.send(ShellNews::Ended(result)).await;
            })
        };
        this.update(cx, |s, _| {
            s.agent_wait.listen(tx.clone());
            s.poke_if_waiting();
        })
        .map_err(gone)?;
        let mut waits = false;
        loop {
            match rx.recv().await {
                Ok(ShellNews::Ended(result)) => return result,
                Ok(ShellNews::Heard) if !waits => {
                    waits = true;
                    let (timer, tx) = (cx.background_executor().timer(HEARD_GRACE), tx.clone());
                    cx.background_executor()
                        .spawn(async move {
                            timer.await;
                            let _ = tx.send(ShellNews::Due).await;
                        })
                        .detach();
                }
                Ok(ShellNews::Heard) => {}
                Ok(ShellNews::Due) => {
                    waits = false;
                    let waiting = this
                        .read_with(cx, |s, _| s.has_more_to_read())
                        .map_err(gone)?;
                    if waiting && rx.is_empty() {
                        break;
                    }
                }
                Err(_) => return Err(say!("チャットが閉じられました").to_owned()),
            }
        }
        let report = this
            .read_with(cx, |s, _| s.agent_wait.reports.clone())
            .map_err(gone)?;
        let behind = cx.spawn(async move |_| {
            let _running = running;
            loop {
                match rx.recv().await {
                    Ok(ShellNews::Ended(result)) => {
                        let text = result.unwrap_or_else(|why| why);
                        report.tell(AgentEvent::Talk(malakt_ai::talk::ended_report(
                            &command, &text,
                        )));
                        return;
                    }
                    Ok(_) => {}
                    Err(_) => return,
                }
            }
        });
        this.update(cx, |s, cx| {
            s.agent_handles.extend(s.running.take());
            s.agent_wait.begin(vec![behind]);
            cx.notify();
        })
        .map_err(gone)?;
        Ok(malakt_ai::talk::STILL_RUNNING.to_owned())
    }

    async fn ask_agent(this: &Live, args: &Value, cx: &mut AsyncApp) -> Result<String, String> {
        let gone = |_| say!("チャットが閉じられました").to_owned();
        Self::prime_sides(this, &[args], cx).await;
        let plan = this
            .read_with(cx, |s, cx| s.plan_agent(args, false, cx))
            .map_err(gone)??;
        let label = plan.cli.label();
        let report = this
            .read_with(cx, |s, _| s.agent_wait.reports.clone())
            .map_err(gone)?;
        let running = {
            let (this, told) = (this.clone(), malakt_words::held());
            cx.spawn(async move |cx| {
                let text = match told.during(Self::talk_agent(&this, plan, cx)).await {
                    Ok(text) => format!("{label} に頼んだ作業が終わりました。\n{text}"),
                    Err(why) => format!("{label} に頼んだ作業が失敗しました: {why}"),
                };
                report.tell(AgentEvent::Talk(text));
            })
        };
        this.update(cx, |s, _| {
            s.agent_wait.begin(vec![running]);
            s.poke_if_waiting();
        })
        .map_err(gone)?;
        match Self::take_agents(this, true, cx).await? {
            Some(text) => Ok(text),
            None => Ok(format!(
                "{label} に頼みました。まだ動いています。結果は終わったら届きます。\
                 ユーザーから続きの発言が届いたので、先にそれを読んでください。"
            )),
        }
    }

    fn show_row(&mut self, row: &str, item: Item) {
        self.tell_row(row, live_json(&item));
        self.items.push(item);
    }

    fn tell_row(&self, row: &str, item: Value) {
        if let Some(desk) = &self.desk {
            desk.show(self.room_chat(), row, item);
        }
    }

    async fn talk_agent(this: &Live, plan: AgentPlan, cx: &mut AsyncApp) -> Result<String, String> {
        use malakt_ai::agent;
        let gone = |_| say!("チャットが閉じられました").to_owned();
        let cli = plan.cli;
        let row = malakt_core::new_id();
        let early = match &plan.run.session {
            Some(session) => {
                let run = plan.agent_run(session);
                this.update(cx, |s, cx| {
                    let item = Item::AgentTalk {
                        run: run.clone(),
                        prompt: plan.asked.clone().into(),
                        reply: "".into(),
                    };
                    s.show_row(&row, item);
                    cx.notify();
                })
                .map_err(gone)?;
                Some(run)
            }
            None => None,
        };
        let answer = |text: String, cx: &mut AsyncApp| {
            let Some(early) = &early else {
                return Ok(false);
            };
            this.update(cx, |s, cx| {
                if let Some(talk) = answer_talk(&mut s.items, early, &plan.asked, &text) {
                    s.tell_row(&row, talk);
                }
                cx.notify();
                true
            })
        };
        let output = match Self::run_job(this, plan.spec.clone(), cli, true, |_, _| true, cx).await
        {
            Ok(output) => output,
            Err(e) => {
                let why = say!(
                    "{program} を起動できませんでした: {e}",
                    program = plan.run.program,
                    e
                );
                answer(why.clone(), cx).map_err(gone)?;
                return Err(why);
            }
        };
        let code = output
            .code
            .map_or("なし（強制終了）".to_owned(), |c| c.to_string());
        if output.code != Some(0) {
            let mut text = format!("{}\n{}", agent::exit_text(output.code), output.all);
            answer(text.clone(), cx).map_err(gone)?;
            let session = plan
                .run
                .session
                .clone()
                .or_else(|| agent::outcome(cli, &output.stdout, &output.all).session);
            if let Some(session) = session {
                text = format!("{}\nsession_id: {session}", text.trim_end());
            }
            return Ok(text);
        }
        let read = agent::outcome(cli, &output.stdout, &output.all);
        let Some(session) = plan.run.session.clone().or(read.session) else {
            this.update(cx, |s, cx| {
                let why = Item::Error(
                    say!("{agent} の出力から会話の ID を読めませんでした。この会話は、ボタンからは続けられません。", agent = cli.label())
                    .into(),
                );
                s.show_row(&row, why);
                cx.notify();
            })
            .map_err(gone)?;
            return Ok(format!("終了コード: {code}\n{}", read.text));
        };
        let reply = read.text.trim().to_owned();
        if answer(reply.clone(), cx).map_err(gone)? {
            return Ok(format!(
                "終了コード: {code}\n{}\nsession_id: {session}",
                read.text.trim_end()
            ));
        }
        this.update(cx, |s, cx| {
            let item = Item::AgentTalk {
                run: plan.agent_run(&session),
                prompt: plan.asked.clone().into(),
                reply: clip_tail(&reply, MAX_TOOL_OUTPUT_CHARS).into(),
            };
            s.show_row(&row, item);
            cx.notify();
        })
        .map_err(gone)?;
        Ok(format!(
            "終了コード: {code}\n{}\nsession_id: {session}",
            read.text.trim_end()
        ))
    }

    fn write_tools(
        &mut self,
        calls: &[(&str, Value)],
        cx: &mut Context<Self>,
    ) -> Result<Vec<String>, String> {
        let waiting: Vec<String> = task_links(&self.db.read(cx).store)
            .map(|all| {
                self.new_tasks(all)
                    .into_iter()
                    .map(|t| t.id.clone())
                    .collect()
            })
            .unwrap_or_default();
        let base = malakt_core::Actor::ai(self.provider.label(), None);
        let actor = self.bot_actor(base, cx);
        let result = self.db.update(cx, |db, cx| {
            let store = &mut db.store;
            let author = store
                .people()
                .ok()
                .and_then(|p| p.into_iter().find(|p| p.is_self))
                .map(|p| p.id);
            let result = (|| {
                store.undo_mark().map_err(|e| e.to_string())?;
                let mut done = Vec::new();
                let mut failed = None;
                for (name, args) in calls {
                    let made = store.acting(actor.clone(), |store| {
                        tools::execute(store, author.as_deref(), name, args)
                    });
                    match made {
                        Ok(text) => done.push(text),
                        Err(e) => {
                            failed = Some(e);
                            break;
                        }
                    }
                }
                store.undo_mark().map_err(|e| e.to_string())?;
                match failed {
                    Some(e) if done.is_empty() => Err(e),
                    Some(e) => match store.undo() {
                        Ok(_) => Err(e),
                        Err(back) => Err(say!(
                            "{e}（途中までの {n} 件を元に戻せませんでした: {back}）",
                            n = done.len(),
                            e,
                            back
                        )),
                    },
                    None => Ok(done),
                }
            })();
            cx.notify();
            result
        });
        self.absorb(&waiting, cx);
        if self.comment_mark.is_some() {
            self.comment_mark = comment_mark(&self.db.read(cx).store);
        }
        result
    }

    fn begin_agents(
        &mut self,
        args: &Value,
        cx: &mut Context<Self>,
    ) -> Result<(String, AgentStarts), String> {
        let jobs = malakt_ai::agent::jobs(args)?;
        let text = |key: &str| {
            args.get(key)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|t| !t.is_empty())
        };
        let (parent, workspace) = (text("parent_id"), text("workspace_id"));
        let mut plans = Vec::new();
        let mut bad: Vec<String> = Vec::new();
        let mut new_in = workspace.map(str::to_owned);
        {
            let store = &self.db.read(cx).store;
            for job in &jobs {
                match self.plan_agent(&job.args(), true, cx) {
                    Ok(plan) => plans.push(plan),
                    Err(e) => bad.push(say!("「{title}」: {e}", title = job.title, e)),
                }
                if let Some(id) = job.task_id.as_deref().filter(|id| store.task(id).is_err()) {
                    bad.push(say!(
                        "「{title}」: task_id {id} のタスクがありません",
                        title = job.title,
                        id
                    ));
                }
            }
            if jobs.iter().any(|job| job.task_id.is_none()) {
                match parent.map(|id| (id, store.task(id))) {
                    Some((id, Err(_))) => bad.push(say!("parent_id {id} のタスクがありません", id)),
                    Some((_, Ok(task))) if new_in.is_none() => new_in = task.workspace_id,
                    _ => {}
                }
                if let Some(id) = workspace.filter(|id| store.workspace(id).is_err()) {
                    bad.push(say!("workspace_id {id} のワークスペースがありません", id));
                }
            }
        }
        if !bad.is_empty() {
            return Err(bad.join("\n"));
        }
        let calls: Vec<(&str, Value)> = jobs
            .iter()
            .filter(|job| job.task_id.is_none())
            .map(|job| {
                let mut task = serde_json::json!({"title": job.title});
                if let Some(parent) = parent {
                    task["parent_id"] = parent.into();
                }
                if let Some(workspace) = &new_in {
                    task["workspace_id"] = workspace.as_str().into();
                }
                ("create_task", task)
            })
            .collect();
        let made = if calls.is_empty() {
            Vec::new()
        } else {
            self.write_tools(&calls, cx)
                .map_err(|e| say!("タスクを作れませんでした: {e}", e))?
        };
        let mut made = made.into_iter();
        let mut tasks = Vec::new();
        for job in &jobs {
            let id = match &job.task_id {
                Some(id) => Some(id.clone()),
                None => made
                    .next()
                    .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                    .and_then(|v| v["id"].as_str().map(str::to_owned)),
            };
            match id {
                Some(id) => tasks.push(id),
                None => {
                    return Err(say!(
                        "「{title}」のタスクの ID を読めませんでした",
                        title = job.title
                    ))
                }
            }
        }
        let id = malakt_core::new_id();
        let batch = Item::Agents(AgentBatch {
            id: id.clone(),
            jobs: jobs
                .iter()
                .zip(tasks.clone())
                .map(|(job, task)| AgentJob {
                    title: job.title.clone().into(),
                    cli: job.cli.key().to_owned(),
                    task,
                    state: JobState::Waiting,
                    started: None,
                    ended: None,
                    run: None,
                })
                .collect(),
        });
        self.show_row(&id, batch);
        cx.notify();
        let jobs = jobs.into_iter().zip(tasks);
        let begun = plans.into_iter().zip(jobs);
        let begun = begun.map(|(plan, (job, task))| (plan, job.title, task));
        Ok((id, begun.collect()))
    }

    fn note_agent_start(
        &mut self,
        batch: &str,
        ix: usize,
        run: AgentRun,
        label: &str,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let job = self.items.iter().rev().find_map(|item| match item {
            Item::Agents(b) if b.id == batch => b.jobs.get(ix),
            _ => None,
        })?;
        let (task, title) = (job.task.clone(), job.title.clone());
        let mut comment = serde_json::json!({
            "task_id": task,
            "body": say!("{label} に頼みました。動いている途中です。", label),
        });
        comment[tools::AGENT_RUN_ARG] = serde_json::json!(run);
        self.update_job(batch, ix, |job| job.run = Some(run));
        let wrote = self
            .write_tools(&[("add_comment", comment)], cx)
            .and_then(|done| {
                let made = done.first().map(String::as_str).unwrap_or_default();
                serde_json::from_str::<Value>(made)
                    .ok()
                    .and_then(|v| v["id"].as_str().map(str::to_owned))
                    .ok_or_else(|| say!("コメントの ID を読めません").to_owned())
            });
        cx.notify();
        match wrote {
            Ok(id) => Some(id),
            Err(e) => {
                let why = Item::Error(
                    say!("「{title}」の続きを開くための情報を、タスクのコメントに書けませんでした: {e}", title, e)
                        .into(),
                );
                self.show_row(&malakt_core::new_id(), why);
                None
            }
        }
    }

    fn update_job(&mut self, batch: &str, ix: usize, change: impl FnOnce(&mut AgentJob)) {
        let own = |item: &Item| matches!(item, Item::Agents(b) if b.id == batch);
        let Some(at) = self.items.iter().rposition(own) else {
            return;
        };
        if let Item::Agents(b) = &mut self.items[at] {
            if let Some(job) = b.jobs.get_mut(ix) {
                change(job);
            }
        }
        self.tell_row(batch, live_json(&self.items[at]));
    }

    async fn run_job(
        this: &Live,
        spec: Spec,
        cli: malakt_ai::agent::Cli,
        live: bool,
        mut seen: impl FnMut(&Output, &mut AsyncApp) -> bool,
        cx: &mut AsyncApp,
    ) -> std::io::Result<Output> {
        let dropped = || std::io::Error::other(say!("チャットが閉じられました"));
        let (tx, rx) = async_channel::bounded::<Vec<shell::Event>>(1);
        let handle = shell::spawn_paced(&spec, move |batch| tx.send_blocking(batch).is_ok())?;
        let command = format!(
            "{} {}",
            if spec.mark.is_empty() {
                "$"
            } else {
                &spec.mark
            },
            spec.display
        );
        let grace = this
            .update(cx, |s, cx| {
                s.agent_handles.push(handle.clone());
                if live {
                    s.push_shell(LineKind::Command, &command);
                }
                cx.notify();
                s.config.turn_grace
            })
            .map_err(|_| dropped())?;
        let mut output = Output::default();
        let mut lines: Vec<(LineKind, String)> = Vec::new();
        let mut count = 0usize;
        let mut watching = true;
        let cut = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let mut finished = false;
        while !finished {
            let Ok(events) = rx.recv().await else { break };
            let mut shown: Vec<(LineKind, String)> = Vec::new();
            for event in events {
                let line = match event {
                    shell::Event::Stdout(line) => {
                        output.push(&line, true);
                        if malakt_ai::agent::turn_ended(cli, &line) {
                            let (handle, cut) = (handle.clone(), cut.clone());
                            std::thread::spawn(move || {
                                let until = std::time::Instant::now() + grace;
                                while std::time::Instant::now() < until {
                                    if handle.is_done() {
                                        return;
                                    }
                                    std::thread::sleep(std::time::Duration::from_millis(100));
                                }
                                cut.store(true, std::sync::atomic::Ordering::SeqCst);
                                if handle.kill().is_err() {
                                    cut.store(false, std::sync::atomic::Ordering::SeqCst);
                                }
                            });
                        }
                        (LineKind::Out, line)
                    }
                    shell::Event::Stderr(line) => {
                        output.push(&line, false);
                        (LineKind::Err, line)
                    }
                    shell::Event::Exit(code) => {
                        output.code = match code {
                            _ if cut.load(std::sync::atomic::Ordering::SeqCst) => Some(0),
                            code => code,
                        };
                        finished = true;
                        break;
                    }
                };
                count += 1;
                if live {
                    shown.push(line);
                } else {
                    lines.push(line);
                }
            }
            if !shown.is_empty() {
                this.update(cx, |s, cx| {
                    for (kind, line) in &shown {
                        s.push_shell(*kind, line);
                    }
                    if s.shell_seen(cx) {
                        cx.emit(TextChanged);
                    }
                })
                .map_err(|_| dropped())?;
            }
            if watching {
                watching = !seen(&output, cx) && count < AGENT_ID_LINES;
            }
        }
        this.update(cx, |s, cx| {
            s.agent_handles.retain(|h| !h.is_done());
            if !live {
                s.push_shell(LineKind::Command, &command);
            }
            for (kind, line) in &lines {
                s.push_shell(*kind, line);
            }
            if output.code != Some(0) {
                let text = match output.code {
                    Some(code) => say!("終了コード {code}", code),
                    None => say!("シグナルで終了").to_owned(),
                };
                s.push_shell(LineKind::Info, &text);
            }
            cx.notify();
        })
        .map_err(|_| dropped())?;
        Ok(output.finish())
    }

    async fn agent_job(
        this: &Live,
        batch: &str,
        ix: usize,
        plan: AgentPlan,
        cx: &mut AsyncApp,
    ) -> Result<JobResult, String> {
        use malakt_ai::agent;
        this.update(cx, |s, cx| {
            s.update_job(batch, ix, |job| {
                job.state = JobState::Running;
                job.started = Some(malakt_core::now_ms());
            });
            cx.notify();
        })
        .map_err(gone)?;
        let noted: std::cell::RefCell<Option<Option<String>>> = std::cell::RefCell::new(None);
        let note = |session: &str, cx: &mut AsyncApp| {
            let run = plan.agent_run(session);
            let label = plan.cli.label();
            let comment = this
                .update(cx, |s, cx| s.note_agent_start(batch, ix, run, label, cx))
                .ok()
                .flatten();
            *noted.borrow_mut() = Some(comment);
        };
        if let Some(session) = &plan.run.session {
            note(session, cx);
        }
        let output = Self::run_job(
            this,
            plan.spec.clone(),
            plan.cli,
            false,
            |output, cx| {
                if noted.borrow().is_some() {
                    return true;
                }
                match agent::outcome(plan.cli, &output.stdout, &output.all).session {
                    Some(session) => {
                        note(&session, cx);
                        true
                    }
                    None => false,
                }
            },
            cx,
        )
        .await;
        let noted_comment = noted.borrow_mut().take().flatten();
        let mut result = match output {
            Err(e) => JobResult {
                text: String::new(),
                session: None,
                failed: Some(say!(
                    "{program} を起動できませんでした: {e}",
                    program = plan.run.program,
                    e
                )),
                pasted: Vec::new(),
            },
            Ok(output) if output.code != Some(0) => JobResult {
                failed: Some(agent::exit_text(output.code)),
                session: plan
                    .run
                    .session
                    .clone()
                    .or_else(|| agent::outcome(plan.cli, &output.stdout, &output.all).session),
                text: output.all,
                pasted: Vec::new(),
            },
            Ok(output) => {
                let read = agent::outcome(plan.cli, &output.stdout, &output.all);
                let text = read.text.trim().to_owned();
                JobResult {
                    failed: text.is_empty().then(|| say!("返事が空でした").to_owned()),
                    text,
                    session: plan.run.session.clone().or(read.session),
                    pasted: Vec::new(),
                }
            }
        };
        let run = result.session.as_deref().map(|id| plan.agent_run(id));
        this.update(cx, |s, cx| {
            let job = s.items.iter().rev().find_map(|item| match item {
                Item::Agents(b) if b.id == batch => b.jobs.get(ix),
                _ => None,
            });
            let Some(task) = job
                .filter(|job| job.state == JobState::Running)
                .map(|job| job.task.clone())
            else {
                return;
            };
            let body = match &result.failed {
                None => Some(clip_chars(&result.text, MAX_RESULT_COMMENT_CHARS)),
                Some(why) => noted_comment.as_ref().map(|_| {
                    say!(
                        "{agent} に頼んだ作業が失敗しました: {why}",
                        agent = plan.cli.label(),
                        why
                    )
                }),
            };
            if let Some(body) = body {
                let call = match &noted_comment {
                    Some(id) => (
                        "update_comment",
                        serde_json::json!({"id": id, "body": body}),
                    ),
                    None => {
                        let mut comment = serde_json::json!({"task_id": task, "body": body});
                        if let Some(run) = &run {
                            comment[tools::AGENT_RUN_ARG] = serde_json::json!(run);
                        }
                        ("add_comment", comment)
                    }
                };
                if let Err(e) = s.write_tools(&[call], cx) {
                    let wrote = say!("結果をコメントに書けませんでした: {e}", e);
                    result.failed = Some(match result.failed.take() {
                        Some(why) => say!("{why}（{wrote}）", why, wrote),
                        None => wrote,
                    });
                }
            }
            let made = malakt_ai::agent::made_urls(&result.text);
            if result.failed.is_none() && !made.is_empty() {
                let call = serde_json::json!({"id": task, "add_urls": made});
                match s.write_tools(&[("update_task", call)], cx) {
                    Ok(_) => result.pasted = made,
                    Err(e) => {
                        result.failed = Some(say!(
                            "作った URL をタスクの URL 欄に貼れませんでした（{urls}）: {e}",
                            urls = made.join(" "),
                            e
                        ))
                    }
                }
            }
            let state = match &result.failed {
                Some(why) => JobState::Failed(why.clone().into()),
                None => JobState::Done,
            };
            s.update_job(batch, ix, |job| {
                job.state = state;
                job.ended = Some(malakt_core::now_ms());
                if run.is_some() {
                    job.run = run;
                }
            });
            cx.notify();
        })
        .map_err(gone)?;
        Ok(result)
    }

    async fn ask_agents(this: &Live, args: &Value, cx: &mut AsyncApp) -> Result<String, String> {
        let gone = |_| say!("チャットが閉じられました").to_owned();
        if let Ok(jobs) = malakt_ai::agent::jobs(args) {
            let jobs: Vec<Value> = jobs.iter().map(malakt_ai::agent::Job::args).collect();
            Self::prime_sides(this, &jobs.iter().collect::<Vec<_>>(), cx).await;
        }
        let (batch, jobs) = this
            .update(cx, |s, cx| s.begin_agents(args, cx))
            .map_err(gone)??;
        let count = jobs.len();
        let report = this
            .read_with(cx, |s, _| s.agent_wait.reports.clone())
            .map_err(gone)?;
        let mut running = Vec::new();
        let told = malakt_words::held();
        for (ix, (plan, title, task)) in jobs.into_iter().enumerate() {
            let (this, batch, report) = (this.clone(), batch.clone(), report.clone());
            running.push(cx.spawn(async move |cx| {
                let result = told
                    .during(Self::agent_job(&this, &batch, ix, plan, cx))
                    .await
                    .map_err(|_| told.run(|| say!("チャットが閉じられました")).to_owned());
                report.tell(AgentEvent::Done(AgentDone {
                    title,
                    task,
                    result,
                }));
            }));
        }
        this.update(cx, |s, _| {
            s.agent_wait.begin(running);
            s.poke_if_waiting();
        })
        .map_err(gone)?;
        match Self::take_agents(this, true, cx).await? {
            Some(text) => Ok(text),
            None => Ok(format!(
                "{count} 件の作業を始めました。どの作業もまだ動いています。結果は終わったものから順に届きます。\
                 ユーザーから続きの発言が届いたので、先にそれを読んでください。"
            )),
        }
    }

    async fn take_agents(
        this: &Live,
        poked: bool,
        cx: &mut AsyncApp,
    ) -> Result<Option<String>, String> {
        let gone = |_| say!("チャットが閉じられました").to_owned();
        let (left, reports) = this
            .read_with(cx, |s, _| {
                (s.agent_wait.left(), s.agent_wait.reports.clone())
            })
            .map_err(gone)?;
        if left == 0 {
            return Ok(None);
        }
        let first = loop {
            match reports.next().await {
                Some(AgentEvent::Poke) if poked => {
                    let waiting = this
                        .read_with(cx, |s, _| s.has_more_to_read())
                        .map_err(gone)?;
                    if waiting {
                        break None;
                    }
                }
                Some(AgentEvent::Poke) => {}
                Some(event) => break Some(event),
                None => return Err(say!("チャットが閉じられました").to_owned()),
            }
        };
        Ok(reports.ready(first))
    }

    fn poke_if_waiting(&self) {
        if self.has_more_to_read() {
            self.agent_wait.poke();
        }
    }

    fn has_more_to_read(&self) -> bool {
        !self.queued.is_empty() || !self.edits.is_empty() || self.agent_wait.called
    }

    async fn service_key(
        config: &AiConfig,
        provider: Provider,
        cx: &mut AsyncApp,
    ) -> Result<String, String> {
        let config = config.clone();
        let found = cx
            .background_executor()
            .spawn(async move { keys::lookup(&*config.keys, provider, |n| (config.env)(n)) })
            .await?;
        let (key, _) = found.ok_or_else(|| NoKey::Send.text(provider))?;
        Ok(key)
    }

    fn screen_notes(
        &mut self,
        turns: &[Turn],
        window: Option<u64>,
        size: Option<malakt_ai::compact::ContextSize>,
        cx: &mut Context<Self>,
    ) -> Result<ScreenNotes, String> {
        let (skills, near) = self.skills(window, cx)?;
        let near = tools::workspace_skills_note(turns, &near).unwrap_or_default();
        let bot = self.speaking_bot(cx)?;
        let mut after = format!("{}\n{near}", tools::bot_memory_note(&bot));
        if let GithubAccount::Login(login) = &self.github {
            after = format!("{}\n{after}", github::account_note(login));
        }
        if let Some((id, _)) = self.chat_task.as_ref().filter(|_| !self.auto) {
            let about = tools::chat_task_note(&self.db.read(cx).store, id);
            after.push_str(&about.unwrap_or_default());
        }
        let mut before = String::new();
        if let Some(size) = size {
            before = format!("{}\n", tools::context_note(&size.text()));
        }
        let (shell, in_tab) = crate::term::command_shell(cx);
        before.push_str(&format!("{}\n", tools::shell_note(&shell, in_tab)));
        if let Some(folder) = tools::save_dir() {
            let folder = folder.display().to_string();
            before.push_str(&format!("{}\n", tools::save_note(&shell, &folder)));
        }
        self.turn_shell = shell;
        if let Some(terminals) = crate::term::bot::ai_note(&self.agent_runs(), cx) {
            before.push_str(&format!("{terminals}\n"));
        }
        Ok(ScreenNotes {
            system: tools::system_prompt_as(Some(&bot), &skills),
            before,
            after,
        })
    }

    fn seat_for(&self, picked: Option<&Choice>, cx: &App) -> (Provider, String, Effort) {
        let picked = picked.and_then(|c| Some((self.provider_named(&c.provider)?, c)));
        let Some((provider, choice)) = picked else {
            return self.seat(cx);
        };
        let effort = match provider.supports_effort() {
            true => choice.effort,
            false => Effort::Default,
        };
        let effort = self.sent_effort(provider, &choice.model, effort);
        (provider, choice.model.clone(), effort)
    }

    fn seat(&self, cx: &App) -> (Provider, String, Effort) {
        let main = self
            .auto
            .then(|| self.main_bot(cx).ok())
            .flatten()
            .map(|bot| self.bot_choice(&bot.id))
            .and_then(|c| Some((self.provider_named(&c.provider)?, c.model, c.effort)));
        let (provider, model, effort) = match main {
            Some((provider, model, effort)) if provider.supports_effort() => {
                (provider, model, effort)
            }
            Some((provider, model, _)) => (provider, model, Effort::Default),
            None => (self.provider, self.model().to_owned(), self.effort),
        };
        let effort = self.sent_effort(provider, &model, effort);
        (provider, model, effort)
    }

    fn all_tools(cx: &mut App) -> (Vec<wire::ToolDef>, Vec<String>) {
        let mut all = tools::definitions();
        all.extend(crate::ai_tools::definitions());
        let plugins = crate::plugins::tool_defs(cx);
        let names = plugins.iter().map(|t| t.name.to_string()).collect();
        all.extend(plugins);
        (all, names)
    }

    pub fn pool_turns(&self) -> &[Turn] {
        &self.turns
    }

    pub(crate) fn context_window(
        &self,
        provider: Provider,
        model: &str,
        plan: bool,
    ) -> Option<u64> {
        let agent = provider.compat().filter(|compat| compat.is_agent());
        if let Some(window) = agent.and_then(|agent| malakt_ai::acp::window(agent.base)) {
            return Some(window);
        }
        malakt_ai::compact::learned_window(model)
            .or_else(|| {
                self.catalog
                    .as_ref()
                    .filter(|(p, _)| *p == provider)
                    .and_then(|(_, list)| list.iter().find(|m| m.id == model))
                    .and_then(|m| m.context)
                    .map(u64::from)
            })
            .or_else(|| malakt_ai::compact::known_window(model, plan))
    }

    pub fn context_meter(&self) -> Option<malakt_ai::compact::ContextSize> {
        let used = self.context_used?;
        let plan = matches!(
            &self.key,
            KeyState::Present {
                source: keys::Source::ChatGpt,
                ..
            }
        );
        let window = self.context_window(self.provider, self.model(), plan);
        Some(malakt_ai::compact::ContextSize::new(
            used,
            window,
            &self.context_parts,
        ))
    }

    async fn post(
        config: &AiConfig,
        url: String,
        headers: Vec<(&'static str, String)>,
        body: Value,
        cx: &mut AsyncApp,
    ) -> Result<Value, String> {
        let post = config.post.clone();
        let ticket = match crate::warm::key(&url, &body) {
            Some(key) => Self::wait_warm(&config.warming, key, cx).await,
            None => None,
        };
        cx.background_executor()
            .spawn(async move {
                post(&url, &headers, &body, &|_| {
                    if let Some(ticket) = &ticket {
                        ticket.started();
                    }
                })
            })
            .await
    }

    async fn wait_warm(
        warming: &Arc<crate::warm::Warming>,
        key: u64,
        cx: &mut AsyncApp,
    ) -> Option<crate::warm::Ticket> {
        use crate::warm::{Entry, Wake, WAIT};
        loop {
            match warming.enter(key) {
                Entry::Go => return None,
                Entry::Write(ticket) => return Some(ticket),
                Entry::Wait(woken, late) => {
                    let timer = cx.background_executor().timer(WAIT);
                    cx.background_executor()
                        .spawn(async move {
                            timer.await;
                            let _ = late.send(Wake::Late).await;
                        })
                        .detach();
                    if woken.recv().await != Ok(Wake::Ready) {
                        return None;
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn request(
        this: &Live,
        config: &AiConfig,
        provider: Provider,
        key: &str,
        conversation: &str,
        mut request: wire::Request<'_>,
        cx: &mut AsyncApp,
    ) -> Result<(Wire, Reply), String> {
        let (model, effort) = (request.model, request.effort);

        if provider == Provider::Local {
            return Self::request_local(this, config, key, request, cx).await;
        }

        if let Some(cli) = Cli::of(provider) {
            let Value::String(prompt) = wire::body(Wire::Cursor, &request) else {
                return Err(cli.no_prompt());
            };
            let ask = CliAsk {
                key,
                model,
                effort,
                prompt,
                writing: None,
                keep: None,
                work: side::of_work(request.turns),
                remembers: true,
            };
            let value = Self::ask_cli(this, config, cli, ask, cx).await?;
            return Ok((Wire::Cursor, wire::parse(Wire::Cursor, &value)?));
        }

        let endpoint = Self::service_endpoint(
            this,
            config,
            provider,
            key,
            (model, effort),
            conversation,
            cx,
        )
        .await?;
        request.fallbacks = endpoint.fallbacks;
        request.prefix_ttl = endpoint.prefix_ttl;
        request.plan = endpoint.plan;
        let wire = endpoint.wire;
        let body_of = |request: &wire::Request<'_>, speed: Speed| {
            speed::request_body(provider, wire, request, speed)
        };
        let mut speed = endpoint.speed;
        let body = body_of(&request, speed);
        let mut sent = Self::post(
            config,
            endpoint.url.clone(),
            endpoint.headers.clone(),
            body,
            cx,
        )
        .await;
        while let Err(error) = &sent {
            let Some((slower, _)) = speed.without_refused(error) else {
                break;
            };
            speed = slower;
            let body = body_of(&request, speed);
            sent = Self::post(
                config,
                endpoint.url.clone(),
                endpoint.headers.clone(),
                body,
                cx,
            )
            .await;
        }
        let response = match sent {
            Err(error) if wire == Wire::Messages && wire::learn_output_cap(model, &error) => {
                let body = body_of(&request, speed);
                Self::post(config, endpoint.url, endpoint.headers, body, cx).await?
            }
            Err(error)
                if request.effort != Effort::Default
                    && malakt_ai::reply::refuses_effort(&error) =>
            {
                request.effort = Effort::Default;
                let body = body_of(&request, speed);
                Self::post(config, endpoint.url, endpoint.headers, body, cx).await?
            }
            sent => sent?,
        };
        let mut reply = wire::parse(wire, &response)?;
        reply.used = malakt_ai::usage::tokens(wire, &response)
            .map(|t| t.input + t.output + t.cache_read + t.cache_write);
        cx.update(|cx| count_use(None, provider, model, wire, &response, cx));
        Ok((wire, reply))
    }

    async fn ask_cli(
        this: &Live,
        config: &AiConfig,
        cli: Cli,
        ask: CliAsk<'_>,
        cx: &mut AsyncApp,
    ) -> Result<Value, String> {
        let CliAsk {
            key,
            model,
            effort,
            prompt,
            mut writing,
            keep,
            work,
            remembers,
        } = ask;
        if let Cli::Grok = cli {
            let asked = CursorAsk {
                key,
                model,
                prompt: &prompt,
                keep: keep.as_ref(),
            };
            let value = Self::ask_grok(this, config, asked, writing, cx)
                .await
                .map_err(Failed::why)?;
            if let crate::usage::Billing::Plan(plan) =
                crate::usage::billing(Provider::GrokBuild, model)
            {
                cx.update(|cx| crate::usage::used(plan, cx));
            }
            return Ok(value);
        }
        if let (Cli::Cursor, Some(web)) = (cli, config.cursor.clone()) {
            if key.is_empty() {
                return Err(say!("Grok Build の API キーを「設定」に入れてください。").into());
            }
            let asked = CursorAsk {
                key,
                model,
                prompt: &prompt,
                keep: keep.as_ref(),
            };
            let value = Self::ask_cursor_api(this, config, web, asked, writing, cx)
                .await
                .map_err(Failed::why)?;
            if let crate::usage::Billing::Plan(plan) =
                crate::usage::billing(Provider::Cursor, model)
            {
                cx.update(|cx| crate::usage::used(plan, cx));
            }
            return Ok(value);
        }
        let (agent, need) = match cli {
            Cli::Acp(_, compat) => (true, side::Need::agent(compat.id, compat.base)),
            Cli::Cursor | Cli::Grok => (false, side::Need::cursor(!key.is_empty())),
        };
        let (around, held, spare) = this
            .update(cx, |s, cx| {
                let around = s.around(agent, work.as_ref(), cx);
                let spare = crate::term::first_wsl(cx);
                (around, s.held_side(&s.conversation, cx), spare)
            })
            .map_err(|_| say!("チャットが閉じられました").to_owned())?;
        let (asked, looked) = (work.clone(), around.clone());
        let ready: fn(&Shell, &side::Need) -> bool = match cli {
            Cli::Cursor | Cli::Grok => side::cursor_ready,
            Cli::Acp(..) => side::ready,
        };
        let (mut seat, again) = cx
            .background_executor()
            .spawn(async move {
                let ready = |shell: &Shell| ready(shell, &need);
                let (seat, again) = side::seated(held.as_ref(), asked.as_ref(), &looked, ready);
                let work = asked.as_ref();
                let seat = side::where_installed(seat, work, looked.fixed, spare.as_ref(), ready);
                (seat, again)
            })
            .await;
        let roots = [files_dir(), config.staged.clone()].map(|dir| dir.display().to_string());
        let mut retried = false;
        let (provider, value) = loop {
            let mut sent = match seat.shell.is_wsl() {
                true => side::localize(&prompt, &roots),
                false => prompt.clone(),
            };
            if let Some(other) = seat.other.as_ref().filter(|_| !retried) {
                malakt_ai::talk::put_note(&mut sent, &side::note(&seat.shell, other));
            }
            let ask = CliAsk {
                key,
                model,
                effort,
                prompt: sent,
                writing: writing.as_deref_mut(),
                keep: keep.clone(),
                work: work.clone(),
                remembers,
            };
            let (provider, value) = match cli {
                Cli::Acp(provider, compat) => (
                    provider,
                    Self::ask_acp(this, provider, compat, &seat, ask, cx)
                        .await
                        .inspect_err(|_| {
                            if malakt_ai::acp::is_signed_out(compat.name) {
                                let _ = this.update(cx, |s, _| {
                                    malakt_ai::acp::signed_out_in(
                                        compat.name,
                                        s.chat_id(),
                                        &seat.shell,
                                    );
                                });
                            }
                        })?,
                ),
                Cli::Cursor | Cli::Grok => (
                    Provider::Cursor,
                    Self::ask_cursor(this, config, &seat, ask, cx).await?,
                ),
            };
            let asks = value["result"].as_str().is_some_and(side::asks_other);
            match seat.other.take().filter(|_| asks && !retried) {
                Some(other) => {
                    seat = side::Seat {
                        own_tools: true,
                        shell: other,
                        other: None,
                    };
                    retried = true;
                }
                None => break (provider, value),
            }
        };
        wire::parse(Wire::Cursor, &value)?;
        if remembers {
            this.update(cx, |s, cx| {
                let usual = s.agent_shell(cx);
                let chosen = (s.agent_profile.as_deref(), &usual);
                let switched = retried || again;
                let held = side::held(&seat.shell, &around, work.as_ref(), switched, chosen);
                if let Some(held) = held {
                    let chat = s.conversation.clone();
                    s.keep_side(&chat, held, cx);
                }
            })
            .map_err(gone)?;
        }
        if let crate::usage::Billing::Plan(plan) = crate::usage::billing(provider, model) {
            cx.update(|cx| crate::usage::used_in(plan, &seat.shell, cx));
        }
        Ok(value)
    }

    async fn ask_acp(
        this: &Live,
        provider: Provider,
        compat: &'static Compat,
        place: &side::Seat,
        ask: CliAsk<'_>,
        cx: &mut AsyncApp,
    ) -> Result<Value, String> {
        let CliAsk {
            model,
            effort,
            prompt,
            mut writing,
            keep,
            ..
        } = ask;
        let shell = place.shell.clone();
        let (usual, shown, target, chosen, bot, auto_run) = this
            .update(cx, |s, cx| {
                (
                    s.agent_shell(cx),
                    crate::term::agent_shell_label(s.agent_profile.as_deref(), cx),
                    agents::Target {
                        provider,
                        shell: match s.agent_shell(cx) == place.shell {
                            true => s.agent_profile.clone(),
                            false => Some(place.shell.profile_id()),
                        },
                        model: model.to_owned(),
                    },
                    s.agent_chosen(model).into_iter().collect::<Vec<_>>(),
                    s.bot_env(cx),
                    s.auto_run,
                )
            })
            .map_err(gone)?;
        let shown = match usual == shell {
            true => shown,
            false => shell.name(),
        };
        let dir = match place.own_tools {
            true => malakt_ai::acp::own_dir()?,
            false => acp_dir()?,
        };
        let mut launch = malakt_ai::acp::launch(compat.name, compat.base, &dir, &shell)?;
        launch.spec.env.extend(bot);
        if !auto_run {
            malakt_ai::acp::hold_to_the_app(&mut launch.spec);
        }
        let seat = kept::Seat {
            spec: launch.spec.clone(),
            model: model.to_owned(),
            effort,
            settings: chosen.clone(),
        };
        let worker = malakt_ai::talk::is_worker_prompt(&prompt);
        let held = keep.as_ref().and_then(|keep| {
            let now = cx.background_executor().now();
            keep.lock().agent(&keep.chat, now, &seat, &prompt)
        });
        if let Some(mut agent) = held {
            if let Some(more) = agent.talked.follow(&prompt).map(str::to_owned) {
                let display = say!(
                    "{name} （{shown}、会話 {chars} 文字）",
                    name = compat.base,
                    shown,
                    chars = more.chars().count()
                );
                let missing = &launch.missing;
                let told = Self::ask_acp_again(
                    this,
                    compat,
                    missing,
                    (&display, &more, &shell),
                    &mut agent,
                    writing.as_deref_mut(),
                    cx,
                )
                .await;
                match told {
                    Ok(text) => {
                        agent.talked = Talked::new(prompt, text.clone());
                        let room = agent.has_room(&text, compat.base);
                        if let Some(keep) = keep.as_ref().filter(|_| room) {
                            keep.hold(agent, cx.background_executor());
                        }
                        return Ok(serde_json::json!({ "result": text }));
                    }
                    Err(why)
                        if agent.handle.was_stopped()
                            || agent.turn.gave_up()
                            || !agent.turn.shown().is_empty() =>
                    {
                        return Err(why)
                    }
                    Err(_) => {}
                }
            }
        }
        let mut turn = malakt_ai::acp::Turn::reply(
            compat.name,
            &launch.dir,
            prompt.clone(),
            model,
            effort.wire(),
            chosen,
        );
        let mut spec = launch.spec;
        spec.stdin = Some(turn.opening());
        spec.display = say!(
            "{name} （{shown}、会話 {chars} 文字）",
            name = compat.base,
            shown,
            chars = prompt.chars().count()
        );
        let missing = launch.missing;
        let failed = |e| malakt_ai::acp::start_failure(compat.name, &missing, &e);
        let hearing = Some((&mut turn, compat.id, &shell));
        let (handle, events, _) = Self::start_following(this, &spec, None, true, hearing, cx)
            .await
            .map_err(failed)?;
        let following: Following = Some((&mut turn, writing));
        let output =
            Self::read_following(this, &handle, &events, following, true, Some(&shell), cx)
                .await
                .map_err(failed);
        let listed = turn.listed().to_vec();
        let mut agent = kept::Agent {
            seat,
            handle,
            events,
            turn,
            talked: Talked::new(String::new(), String::new()),
            worker,
        };
        let output = output?;
        if !listed.is_empty() {
            cx.update(|cx| agents::learn(&target, listed, cx));
        }
        let text = acp_text(compat, &missing, &agent.turn, output)?;
        cx.update(|cx| agents::connected(&target, cx));
        agent.talked = Talked::new(prompt, text.clone());
        let room = agent.has_room(&text, compat.base);
        if let Some(keep) = keep.as_ref().filter(|_| room) {
            keep.hold(agent, cx.background_executor());
        }
        Ok(serde_json::json!({ "result": text }))
    }

    async fn ask_acp_again(
        this: &Live,
        compat: &'static Compat,
        missing: &str,
        (display, more, shell): (&str, &str, &Shell),
        agent: &mut kept::Agent,
        writing: Option<&mut Writing>,
        cx: &mut AsyncApp,
    ) -> Result<String, String> {
        let failed = |e| malakt_ai::acp::start_failure(compat.name, missing, &e);
        agent.again(more).map_err(|lost| match lost {
            kept::Lost::Ended(code) => malakt_ai::acp::ended_early(compat.name, missing, code, ""),
            kept::Lost::Unsent(e) => failed(e),
        })?;
        let handle = agent.handle.clone();
        this.update(cx, |s, cx| {
            s.push_shell(LineKind::Command, &format!("$ {display}"));
            s.running = Some(handle);
            s.cli_thinking = true;
            s.cli_doing = None;
            cx.notify();
        })
        .map_err(gone)?;
        let following: Following = Some((&mut agent.turn, writing));
        let events = &agent.events;
        let handle = &agent.handle;
        let output = Self::read_following(this, handle, events, following, true, Some(shell), cx)
            .await
            .map_err(failed)?;
        acp_text(compat, missing, &agent.turn, output)
    }

    async fn ask_cursor_api(
        this: &Live,
        config: &AiConfig,
        web: Arc<dyn malakt_ai::cursor_api::Web>,
        ask: CursorAsk<'_>,
        mut writing: Option<&mut Writing>,
        cx: &mut AsyncApp,
    ) -> Result<Value, Failed> {
        let CursorAsk {
            key,
            model,
            prompt,
            keep,
        } = ask;
        Self::load_cursor_models(this, config, key, cx)
            .await
            .map_err(Failed::Refused)?;
        let selection = this
            .update(cx, |s, _| s.cursor_selection(model))
            .map_err(|e| Failed::Broke(gone(e)))?;
        let chosen = malakt_ai::cursor::cli_model(&selection);
        let worker = malakt_ai::talk::is_worker_prompt(prompt);
        let held = keep.and_then(|keep| {
            let now = cx.background_executor().now();
            let mut kept = keep.lock();
            if !worker {
                kept.close_workers(&keep.chat);
            }
            kept.cursors.take(&keep.chat, now, |held| {
                held.program == CURSOR_API
                    && held.model == chosen
                    && held.key == key
                    && held.talked.follow(prompt).is_some()
            })
        });
        let follow = held.as_ref().and_then(|held| {
            let more = held.talked.follow(prompt)?;
            Some((held.id.as_str(), more.to_owned()))
        });
        let mut done = None;
        if let Some((agent, more)) = follow {
            let ask = (more, Some(agent.to_owned()));
            let writing = writing.as_deref_mut();
            match Self::run_cursor_api(web.clone(), key, &selection, ask, writing, cx).await {
                Ok(answered) => done = Some(answered),
                Err(Failed::Refused(_)) => {}
                Err(failed) => return Err(failed),
            }
        }
        let done = match done {
            Some(done) => done,
            None => {
                let ask = (prompt.to_owned(), None);
                Self::run_cursor_api(web, key, &selection, ask, writing, cx).await?
            }
        };
        if let Some(keep) = keep {
            let executor = cx.background_executor();
            let cursor = kept::Cursor {
                program: CURSOR_API.to_owned(),
                model: chosen,
                key: key.to_owned(),
                id: done.agent.clone(),
                talked: Talked::new(prompt.to_owned(), done.result.clone()),
                worker,
            };
            keep.lock().cursors.put(&keep.chat, executor.now(), cursor);
            keep.sweep_later(executor);
        }
        cursor_api::response(&done).map_err(Failed::Broke)
    }

    async fn run_cursor_api(
        web: Arc<dyn malakt_ai::cursor_api::Web>,
        key: &str,
        selection: &malakt_ai::cursor::Selection,
        (prompt, agent): (String, Option<String>),
        mut writing: Option<&mut Writing>,
        cx: &mut AsyncApp,
    ) -> Result<cursor_api::Done, Failed> {
        let (key, selection) = (key.to_owned(), selection.clone());
        let stopped = StopOnDrop(Arc::new(AtomicBool::new(false)));
        let flag = stopped.0.clone();
        let (said, says) = async_channel::unbounded::<String>();
        let answering = cx.background_executor().spawn(async move {
            let ask = cursor_api::Ask {
                key: &key,
                model: Some(&selection),
                prompt: &prompt,
                agent: agent.as_deref(),
            };
            cursor_api::answer(&*web, &ask, &flag, &|text| {
                let _ = said.try_send(text.to_owned());
            })
        });
        while let Ok(text) = says.recv().await {
            if let Some(writing) = writing.as_deref_mut() {
                writing.show(&text);
            }
        }
        answering.await
    }

    async fn ask_grok(
        this: &Live,
        config: &AiConfig,
        ask: CursorAsk<'_>,
        mut writing: Option<&mut Writing>,
        cx: &mut AsyncApp,
    ) -> Result<Value, Failed> {
        let CursorAsk {
            key,
            model,
            prompt,
            keep,
        } = ask;
        let account = cursor_sdk::Account::from_secret(key)
            .ok_or_else(|| Failed::Refused(say!("Grok Build にサインインしてください").into()))?;
        Self::load_grok_models(this, config, &account, cx)
            .await
            .map_err(Failed::Refused)?;
        let selection = this
            .update(cx, |s, _| s.cursor_selection(model))
            .map_err(|e| Failed::Broke(gone(e)))?;
        let chosen = malakt_ai::cursor::cli_model(&selection);
        let worker = malakt_ai::talk::is_worker_prompt(prompt);
        let held = keep.and_then(|keep| {
            let now = cx.background_executor().now();
            let mut kept = keep.lock();
            if !worker {
                kept.close_workers(&keep.chat);
            }
            kept.cursors.take(&keep.chat, now, |held| {
                held.program == GROK_SDK
                    && held.model == chosen
                    && held.key == key
                    && held.talked.follow(prompt).is_some()
            })
        });
        let follow = held.as_ref().and_then(|held| {
            let more = held.talked.follow(prompt)?;
            Some((held.id.as_str(), more.to_owned()))
        });
        let mut done = None;
        if let Some((agent, more)) = follow {
            let ask = (more, Some(agent.to_owned()));
            let writing = writing.as_deref_mut();
            match Self::run_grok(config, &account, &selection, ask, writing, cx).await {
                Ok(answered) => done = Some(answered),
                Err(Failed::Refused(_)) => {}
                Err(failed) => return Err(failed),
            }
        }
        let done = match done {
            Some(done) => done,
            None => {
                let ask = (prompt.to_owned(), None);
                Self::run_grok(config, &account, &selection, ask, writing, cx).await?
            }
        };
        if let Some(keep) = keep {
            let executor = cx.background_executor();
            let cursor = kept::Cursor {
                program: GROK_SDK.to_owned(),
                model: chosen,
                key: key.to_owned(),
                id: done.agent.clone(),
                talked: Talked::new(prompt.to_owned(), done.result.clone()),
                worker,
            };
            keep.lock().cursors.put(&keep.chat, executor.now(), cursor);
            keep.sweep_later(executor);
        }
        cursor_api::response(&done).map_err(Failed::Broke)
    }

    async fn run_grok(
        config: &AiConfig,
        account: &cursor_sdk::Account,
        selection: &malakt_ai::cursor::Selection,
        (prompt, agent): (String, Option<String>),
        mut writing: Option<&mut Writing>,
        cx: &mut AsyncApp,
    ) -> Result<cursor_api::Done, Failed> {
        let (node, account, selection) = (config.sdk.clone(), account.clone(), selection.clone());
        let stopped = StopOnDrop(Arc::new(AtomicBool::new(false)));
        let flag = stopped.0.clone();
        let (said, says) = async_channel::unbounded::<String>();
        let answering = cx.background_executor().spawn(async move {
            let ask = cursor_sdk::Ask {
                account: &account,
                model: &selection,
                prompt: &prompt,
                agent: agent.as_deref(),
            };
            cursor_sdk::answer(&*node, &grok_dir(), &ask, &flag, &|text| {
                let _only_the_newest_text_matters = said.try_send(text.to_owned());
            })
        });
        while let Ok(text) = says.recv().await {
            if let Some(writing) = writing.as_deref_mut() {
                writing.show(&text);
            }
        }
        answering.await
    }

    async fn load_grok_models(
        this: &Live,
        config: &AiConfig,
        account: &cursor_sdk::Account,
        cx: &mut AsyncApp,
    ) -> Result<(), String> {
        let loaded = this
            .update(cx, |s, _| {
                matches!(&s.catalog, Some((Provider::GrokBuild, _)))
            })
            .map_err(gone)?;
        if loaded {
            return Ok(());
        }
        let (node, account) = (config.sdk.clone(), account.clone());
        let catalog = cx
            .background_executor()
            .spawn(async move { cursor_sdk::catalog(&*node, &account) })
            .await
            .map_err(|e| say!("Grok Build のモデルの一覧を取得できませんでした。{e}", e))?;
        let catalog = Arc::new(
            catalog
                .into_iter()
                .map(malakt_ai::cursor::catalog_model)
                .collect::<Vec<_>>(),
        );
        this.update(cx, |s, _| s.catalog = Some((Provider::GrokBuild, catalog)))
            .map_err(gone)
    }

    async fn load_cursor_models(
        this: &Live,
        config: &AiConfig,
        key: &str,
        cx: &mut AsyncApp,
    ) -> Result<(), String> {
        let loaded = this
            .update(cx, |s, _| matches!(&s.catalog, Some((Provider::Cursor, _))))
            .map_err(gone)?;
        if loaded {
            return Ok(());
        }
        let (config, key) = (config.clone(), key.to_owned());
        let catalog = cx
            .background_executor()
            .spawn(async move { malakt_ai::cursor::catalog(&key, &*config.get) })
            .await
            .map_err(|e| say!("Grok Build のモデルの一覧を取得できませんでした。{e}", e))?;
        let catalog = Arc::new(
            catalog
                .into_iter()
                .map(malakt_ai::cursor::catalog_model)
                .collect::<Vec<_>>(),
        );
        this.update(cx, |s, _| s.catalog = Some((Provider::Cursor, catalog)))
            .map_err(gone)
    }

    pub fn cursor_selection(&self, model: &str) -> malakt_ai::cursor::Selection {
        match self.cursor_entry(model) {
            Some(entry) => malakt_ai::cursor::api_selection(entry, &self.model_values(model), &[]),
            None => malakt_ai::cursor::Selection {
                id: model.to_owned(),
                params: Vec::new(),
            },
        }
    }

    async fn ask_cursor(
        this: &Live,
        config: &AiConfig,
        place: &side::Seat,
        ask: CliAsk<'_>,
        cx: &mut AsyncApp,
    ) -> Result<Value, String> {
        let CliAsk {
            key,
            model,
            prompt,
            mut writing,
            keep,
            ..
        } = ask;
        Self::load_cursor_models(this, config, key, cx).await?;
        let model = this
            .update(cx, |s, _| s.cursor_cli_model(model))
            .map_err(gone)?;
        let program = cx
            .background_executor()
            .spawn(async {
                let windows = cfg!(windows);
                let versions =
                    malakt_ai::cursor::cli_versions_dir(windows, |name| std::env::var(name).ok());
                malakt_ai::cursor::cli_program(
                    shell::installed,
                    versions.as_deref(),
                    malakt_ai::cursor::cli_launcher(windows),
                )
            })
            .await;
        let seated = match place.shell.is_wsl() {
            true => place.shell.profile_id(),
            false => program.clone(),
        };
        let worker = malakt_ai::talk::is_worker_prompt(&prompt);
        let held = keep.as_ref().and_then(|keep| {
            let now = cx.background_executor().now();
            let mut kept = keep.lock();
            if !worker {
                kept.close_workers(&keep.chat);
            }
            kept.cursors.take(&keep.chat, now, |held| {
                held.program == seated
                    && held.model == model
                    && held.key == key
                    && held.talked.follow(&prompt).is_some()
            })
        });
        let follow = held.as_ref().and_then(|held| {
            let more = held.talked.follow(&prompt)?;
            Some((held.id.as_str(), more.to_owned()))
        });
        let mut done = None;
        if let Some((id, more)) = follow {
            let seat = (program.as_str(), model.as_str(), key);
            let ask = (more, Some(id));
            match Self::run_cursor(this, place, seat, ask, writing.as_deref_mut(), cx).await {
                Ok(value) => done = Some(value),
                Err((why, true, _)) => return Err(why),
                Err(_) => {}
            }
        }
        let value = match done {
            Some(value) => value,
            None => {
                let seat = (program.as_str(), model.as_str(), key);
                let ask = (prompt.clone(), None);
                Self::run_cursor(this, place, seat, ask, writing, cx)
                    .await
                    .map_err(|(why, ..)| why)?
            }
        };
        let id = value["session_id"].as_str().map(str::to_owned);
        let answered = value["result"].as_str().map(str::to_owned);
        if let (Some(keep), Some(id), Some(answered)) = (&keep, id, answered) {
            let executor = cx.background_executor();
            let cursor = kept::Cursor {
                program: seated,
                model: model.to_owned(),
                key: key.to_owned(),
                id,
                talked: Talked::new(prompt, answered),
                worker,
            };
            keep.lock().cursors.put(&keep.chat, executor.now(), cursor);
            keep.sweep_later(executor);
        }
        Ok(value)
    }

    async fn run_cursor(
        this: &Live,
        place: &side::Seat,
        seat: (&str, &str, &str),
        (prompt, resume): (String, Option<&str>),
        mut writing: Option<&mut Writing>,
        cx: &mut AsyncApp,
    ) -> Result<Value, (String, bool, Option<String>)> {
        let ask = (prompt.clone(), resume);
        let mut stream = malakt_ai::cursor::CliStream::default();
        let how = (!place.own_tools, &mut stream);
        let first =
            Self::start_cursor(this, place, seat, ask, how, writing.as_deref_mut(), cx).await;
        match first {
            Err((why, false, _)) => {
                let unseen = malakt_ai::files::refuses_images(&why);
                let prompt = match unseen {
                    true => malakt_ai::files::without_sent_images(&prompt),
                    false => prompt,
                };
                let mut stream = malakt_ai::cursor::CliStream::default();
                let ask = (prompt, resume);
                let how = (false, &mut stream);
                let mut done = Self::start_cursor(this, place, seat, ask, how, writing, cx).await?;
                if let Some(said) = done["result"].as_str().filter(|_| unseen) {
                    done["result"] = format!("{}{said}", wire::IMAGES_UNSEEN).into();
                }
                Ok(done)
            }
            Err((_, true, Some(id))) => {
                let ask = (malakt_ai::wire::ANSWER_NOW.to_owned(), Some(id.as_str()));
                let mut stream = stream.carry_on();
                let how = (true, &mut stream);
                Self::start_cursor(this, place, seat, ask, how, writing, cx).await
            }
            done => done,
        }
    }

    async fn start_cursor(
        this: &Live,
        place: &side::Seat,
        (program, model, key): (&str, &str, &str),
        (prompt, resume): (String, Option<&str>),
        (limited, stream): (bool, &mut malakt_ai::cursor::CliStream),
        writing: Option<&mut Writing>,
        cx: &mut AsyncApp,
    ) -> Result<Value, (String, bool, Option<String>)> {
        let how = (limited, resume);
        let mut spec = seated_cursor_spec(place, how, program, model, key, prompt)
            .map_err(|why| (why, true, None))?;
        spec.env
            .extend(this.read_with(cx, |s, cx| s.bot_env(cx)).ok().flatten());
        let failed = |e: std::io::Error| {
            let why = if e.kind() == std::io::ErrorKind::NotFound {
                say!("Grok Build の CLI（cursor-agent コマンド）が見つかりません。https://cursor.com/docs/cli の手順で入れてください").to_owned()
            } else {
                malakt_ai::fault(say!("Grok Build の CLI を起動できませんでした。"), e)
            };
            (why, true, None)
        };
        let (handle, events, _) = Self::start_following(this, &spec, None, true, None, cx)
            .await
            .map_err(failed)?;
        let following: Following = Some((&mut *stream, writing));
        let output = Self::read_following(this, &handle, &events, following, false, None, cx)
            .await
            .map_err(failed)?;
        let last = handle.was_stopped() && stream.result().is_none()
            || !stream.shown().is_empty()
            || stream.used_own_tools();
        if output.code != Some(0) {
            let why =
                malakt_ai::cursor::cli_failure(output.code, &clip_tail(output.all.trim(), 2000));
            return Err((why, last, None));
        }
        let found = stream
            .result()
            .cloned()
            .or_else(|| malakt_ai::cursor::cli_result(&output.stdout));
        found.ok_or_else(|| {
            let why = malakt_ai::fault(&stream.cut_off(), clip_tail(output.all.trim(), 2000));
            let resume = stream
                .session()
                .filter(|_| !handle.was_stopped())
                .map(str::to_owned);
            (why, last, resume)
        })
    }

    async fn service_endpoint(
        this: &Live,
        config: &AiConfig,
        provider: Provider,
        key: &str,
        (model, effort): (&str, Effort),
        conversation: &str,
        cx: &mut AsyncApp,
    ) -> Result<Endpoint, String> {
        Ok(match provider.catalog_url() {
            Some(url) => {
                let cached = this
                    .read_with(cx, |s, _| {
                        s.catalog
                            .as_ref()
                            .filter(|(p, _)| *p == provider)
                            .map(|(_, c)| c.clone())
                    })
                    .map_err(gone)?;
                let catalog = match cached {
                    Some(catalog) => catalog,
                    None => {
                        let config = config.clone();
                        let catalog = Arc::new(
                            cx.background_executor()
                                .spawn(async move { fetch_catalog(&config, url) })
                                .await?,
                        );
                        this.update(cx, |s, _| s.catalog = Some((provider, catalog.clone())))
                            .map_err(gone)?;
                        catalog
                    }
                };
                provider::opencode_endpoint(&catalog, model, effort, key, conversation)?
            }
            None if chatgpt::Account::from_secret(key).is_some() => {
                let config = config.clone();
                let token = cx
                    .background_executor()
                    .spawn(async move { chatgpt::access_token(&*config.keys, &*config.form) })
                    .await?;
                let speed = this
                    .read_with(cx, |s, _| Speed::of(&s.seats.params, model))
                    .map_err(gone)?;
                Endpoint {
                    speed,
                    ..chatgpt::endpoint(&token)
                }
            }
            None => provider::endpoint(provider, model, key)?,
        })
    }

    async fn local_service(
        this: &Live,
        config: &AiConfig,
        model: &str,
        cx: &mut AsyncApp,
    ) -> Result<(Server, Arc<Vec<CatalogModel>>), String> {
        if model.is_empty() {
            return Err(say!(
                "ローカル AI のモデルを選んでください。「設定」の「モデル」で選べます"
            )
            .into());
        }
        let (server, catalog, url) = this
            .read_with(cx, |s, _| {
                (
                    s.local_server.clone(),
                    s.catalog
                        .as_ref()
                        .filter(|(p, _)| *p == Provider::Local)
                        .map(|(_, c)| c.clone()),
                    s.local_url.clone(),
                )
            })
            .map_err(gone)?;
        Ok(match (server, catalog) {
            (Some(server), Some(catalog)) => (server, catalog),
            _ => {
                let config = config.clone();
                let (found, result) = cx
                    .background_executor()
                    .spawn(async move { find_local(&config, &url) })
                    .await;
                let (server, catalog) = result?;
                let catalog = Arc::new(catalog);
                this.update(cx, |s, cx| {
                    s.local_found = found;
                    s.local_error = None;
                    s.local_server = Some(server.clone());
                    s.catalog = Some((Provider::Local, catalog.clone()));
                    cx.notify();
                })
                .map_err(gone)?;
                (server, catalog)
            }
        })
    }

    async fn request_local(
        this: &Live,
        config: &AiConfig,
        key: &str,
        mut request: wire::Request<'_>,
        cx: &mut AsyncApp,
    ) -> Result<(Wire, Reply), String> {
        let model = request.model.to_owned();
        let (server, catalog) = Self::local_service(this, config, &model, cx).await?;
        let entry = catalog.iter().find(|m| m.id == model);
        let context = entry.and_then(|m| m.context);
        let endpoint = local::endpoint(&server, key);
        let wire = endpoint.wire;
        let mut lacks = this
            .read_with(cx, |s, _| {
                s.local_lacks.get(&model).cloned().unwrap_or_default()
            })
            .map_err(gone)?;
        if entry.and_then(|m| m.tools) == Some(false) {
            lacks.insert(Lack::Tools);
        }
        if entry.and_then(|m| m.vision) == Some(false) {
            lacks.insert(Lack::Images);
        }
        loop {
            request.media = if lacks.contains(&Lack::Images) {
                Media::None
            } else {
                Media::Images
            };
            let mut body = wire::body(wire, &request);
            if wire == Wire::Ollama {
                local::fit_context(&mut body, context);
            }
            let response = Self::post(
                config,
                endpoint.url.clone(),
                endpoint.headers.clone(),
                body,
                cx,
            )
            .await;
            match response {
                Ok(response) => return wire::parse(wire, &response).map(|reply| (wire, reply)),
                Err(error) => match local::lacking(&error) {
                    Some(lack) if !lacks.contains(&lack) => {
                        lacks.insert(lack);
                        let model = model.clone();
                        this.update(cx, |s, _| {
                            s.local_lacks.entry(model).or_default().insert(lack);
                        })
                        .map_err(gone)?;
                    }
                    _ => return Err(error),
                },
            }
        }
    }

    fn confirmation_text(&self, call: &ToolCall, cx: &App) -> String {
        let name = call.name.as_str();
        if name == crate::term::bot::TOOL {
            return crate::term::bot::confirmation_text(&call.args, cx);
        }
        if name == crate::browser::CALL_TOOL {
            let asked = crate::ai_tools::confirmation_text(name, &call.args);
            let clip = crate::browser::show_call(&self.conversation, call, cx);
            let url = crate::browser::page_url(&call.args, cx);
            return [Some(asked), clip, url]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join("\n");
        }
        if crate::ai_tools::is_app_tool(name) {
            return crate::ai_tools::confirmation_text(name, &call.args);
        }
        let store = &self.db.read(cx).store;
        tools::confirmation_text(store, name, &call.args, &self.turn_shell)
    }

    async fn view_image(args: &Value, cx: &mut AsyncApp) -> Result<String, String> {
        let shelf = malakt_ai::files::Shelf::new(files_dir());
        let path = args.get("path").and_then(Value::as_str).unwrap_or_default();
        let shot = match path.is_empty() {
            true => Some(crate::browser::shoot_page(args, cx).await?),
            false => None,
        };
        let path = PathBuf::from(path);
        let pages = args.get("pages").and_then(Value::as_str);
        let pages = pages.filter(|p| !p.is_empty()).map(str::to_owned);
        cx.background_executor()
            .spawn(async move {
                malakt_words::built_in(|| match shot {
                    Some(png) => shelf.view_bytes("page.png", png),
                    None => shelf.view(&path, pages.as_deref()),
                })
            })
            .await
    }

    fn note_page(
        this: &Live,
        call: &ToolCall,
        output: &str,
        cx: &mut AsyncApp,
    ) -> Result<(), String> {
        let bot = this
            .read_with(cx, |s, cx| s.speaking_bot(cx))
            .map_err(gone)?;
        if let Ok(bot) = bot {
            cx.update(|cx| crate::browser::note_bot(&call.args, output, (bot.id, bot.name), cx));
        }
        Ok(())
    }

    async fn run_tool(
        this: &Live,
        config: &AiConfig,
        call: &ToolCall,
        instructed: bool,
        cx: &mut AsyncApp,
    ) -> Result<Result<String, ToolError>, String> {
        let name = call.name.as_str();
        let failed = |e: String| Ok(Err(ToolError::Failed(e)));
        let tracking = this
            .read_with(cx, |s, _| {
                if s.tracks() {
                    s.tracking.clone()
                } else {
                    Vec::new()
                }
            })
            .map_err(gone)?;
        if !tracking.is_empty() && !track_allows(name, &call.args, &tracking) {
            return failed(
                say!("コメントからの更新では、コメントが書かれたタスクの更新だけができます").into(),
            );
        }
        if name == crate::term::bot::TOOL {
            let bot = this
                .read_with(cx, |s, cx| s.speaking_bot(cx))
                .map_err(gone)?;
            let bot = match bot {
                Ok(bot) => bot,
                Err(e) => return failed(e),
            };
            let runs = this.read_with(cx, |s, _| s.agent_runs()).map_err(gone)?;
            let result =
                crate::term::bot::run(&call.args, &bot, &runs, crate::term::bot::Gate::Lock, cx)
                    .await;
            return Ok(result.map_err(ToolError::Failed));
        }
        if name == crate::browser::TOOL
            && call.args.get("action").and_then(Value::as_str) == Some("finish")
        {
            let bot = this
                .read_with(cx, |s, cx| s.speaking_bot(cx))
                .map_err(gone)?;
            let done = match bot {
                Ok(bot) => crate::browser::finish_pages(&call.args, &bot.id, cx).await,
                Err(e) => Err(e),
            };
            return Ok(done.map_err(ToolError::Failed));
        }
        if name == crate::browser::TOOL && crate::browser::acts(&call.args) {
            return match crate::browser::act_page(&call.args, cx).await {
                Ok(done) => {
                    Self::note_page(this, call, &done, cx)?;
                    Ok(Ok(done))
                }
                Err(e) => failed(e),
            };
        }
        if name == crate::browser::READ_TOOL {
            return match crate::browser::read_page(&call.args, cx).await {
                Ok(text) => {
                    Self::note_page(this, call, &text, cx)?;
                    Ok(Ok(text))
                }
                Err(e) => failed(e),
            };
        }
        if name == crate::browser::CALL_TOOL {
            let conversation = this
                .read_with(cx, |s, _| s.conversation.clone())
                .map_err(gone)?;
            let shown = crate::browser::shown_call(&conversation, call);
            let called = crate::browser::call_page_tool(&call.args, shown, cx).await;
            if let Ok(output) = &called {
                Self::note_page(this, call, output, cx)?;
            }
            return Ok(called.map_err(ToolError::Failed));
        }
        if name == crate::plugins::RUN_TOOL {
            let started = cx.update(|cx| crate::plugins::run_from_ai(&call.args, cx));
            return match started {
                Ok(answer) => match answer.recv().await {
                    Ok(Ok(outcome)) => Ok(Ok(crate::plugins::outcome_json(&outcome))),
                    Ok(Err(error)) => failed(error),
                    Err(_) => {
                        failed(say!("コマンドが終わる前に、ウィンドウが閉じられました").into())
                    }
                },
                Err(e) => failed(e),
            };
        }
        if cx.update(|cx| crate::plugins::plugin_tool(name, cx).is_some()) {
            let started = cx.update(|cx| crate::plugins::run_tool_from_ai(name, &call.args, cx));
            return match started {
                Ok(answer) => match answer.recv().await {
                    Ok(Ok(text)) => {
                        Ok(malakt_plugins::tool_result(&text).map_err(ToolError::Failed))
                    }
                    Ok(Err(error)) => failed(error),
                    Err(_) => failed(say!("ツールが終わる前に、ウィンドウが閉じられました").into()),
                },
                Err(e) => failed(e),
            };
        }
        if crate::ai_tools::is_view_tool(name) {
            let of = this.read_with(cx, |s, _| s.shell_key()).map_err(gone)?;
            let of = of.filter(|key| cx.update(|cx| mirror::shows_shell_of(key, cx)));
            let elsewhere = cx.update(|cx| {
                crate::ai_tools::run_view_tool_elsewhere(name, &call.args, of.as_deref(), cx)
            });
            if let Some(answer) = elsewhere {
                return match answer.recv().await {
                    Ok(result) => Ok(result.map_err(ToolError::Failed)),
                    Err(_) => {
                        failed(say!("画面のツールが終わる前に、ウィンドウが閉じられました").into())
                    }
                };
            }
            let result = cx.update(|cx| crate::ai_tools::run_view_tool(name, &call.args, of, cx));
            if let Ok(output) = result.as_ref() {
                if name == crate::browser::TOOL {
                    Self::note_page(this, call, output, cx)?;
                }
            }
            return Ok(result.map_err(ToolError::Failed));
        }
        if crate::ai_tools::is_session_tool(name) {
            let result = this
                .update(cx, |s, cx| s.run_setting_tool(name, &call.args, cx))
                .map_err(gone)?;
            return Ok(result.map_err(ToolError::Failed));
        }
        match name {
            tools::RUN_SHELL => {
                let Some(command) = call.args.get("command").and_then(Value::as_str) else {
                    return failed(say!("command が必要です").into());
                };
                match Self::ask_shell(this, command.to_owned(), cx).await {
                    Ok(output) => Ok(Ok(output)),
                    Err(e) => failed(e),
                }
            }
            tools::RUN_AGENT => match Self::ask_agent(this, &call.args, cx).await {
                Ok(output) => Ok(Ok(output)),
                Err(e) => failed(e),
            },
            tools::RUN_AGENTS => match Self::ask_agents(this, &call.args, cx).await {
                Ok(output) => Ok(Ok(output)),
                Err(e) => failed(e),
            },
            tools::ASK_BOT => match Self::ask_bot(this, &call.args, instructed, cx).await {
                Ok(output) => Ok(Ok(output)),
                Err(e) => failed(e),
            },
            tools::TRASH_FILES => {
                let args = call.args.clone();
                let done = cx
                    .background_executor()
                    .spawn(async move {
                        malakt_words::built_in(|| {
                            malakt_ai::trash::run(&args, &malakt_ai::trash::recycle)
                        })
                    })
                    .await;
                match done {
                    Ok(output) => Ok(Ok(output)),
                    Err(e) => failed(e),
                }
            }
            tools::VIEW_IMAGE => match Self::view_image(&call.args, cx).await {
                Ok(output) => Ok(Ok(output)),
                Err(e) => failed(e),
            },
            tools::GENERATE_IMAGE | tools::GENERATE_SPEECH => {
                match Self::generate_media(this, config, name, &call.args, cx).await {
                    Ok(output) => Ok(Ok(output)),
                    Err(e) => failed(e),
                }
            }
            tools::STAGE_FILES => match Self::stage_files(this, &call.args, cx).await {
                Ok(output) => Ok(Ok(output)),
                Err(e) => failed(e),
            },
            tools::GITHUB_FETCH => {
                let url = call
                    .args
                    .get("url")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let Some(link) = github::parse_link(url) else {
                    return failed(say!("GitHub のリンクとして読めません: {url}", url));
                };
                match Self::fetch_github(this, config, &link, cx).await {
                    Ok(content) => Ok(Ok(content)),
                    Err(e) => failed(e),
                }
            }
            tools::REPO_FETCH => {
                let url = call
                    .args
                    .get("url")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let Some(link) = forge::parse_link(url) else {
                    return failed(say!("GitLab・Bitbucket・Gitea / Forgejo・Azure DevOps・Subversion のリンクとして読めません: {url}", url));
                };
                match Self::fetch_forge(this, config, &link, cx).await {
                    Ok(content) => Ok(Ok(content)),
                    Err(e) => failed(e),
                }
            }
            tools::SLACK_FETCH => {
                let url = call
                    .args
                    .get("url")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let Some(link) = slack::parse_link(url) else {
                    return failed(not_a_slack_link(url));
                };
                match Self::fetch_slack(this, config, &link, cx).await {
                    Ok(content) => Ok(Ok(content)),
                    Err(e) => failed(e),
                }
            }
            _ => {
                let told = malakt_words::held();
                let import = if name == "import_tasks" {
                    let args = call.args.clone();
                    Some(
                        cx.background_executor()
                            .spawn(told.during(async move { tools::read_import(&args) }))
                            .await,
                    )
                } else {
                    None
                };
                let staged = if name == tools::IMPORT_STAGED {
                    let dir = this.read_with(cx, |s, _| s.staged_folder()).map_err(gone)?;
                    let (from, args) = (dir.clone(), call.args.clone());
                    let edits = cx
                        .background_executor()
                        .spawn(told.during(async move { malakt_ai::stage::edits(&from, &args) }))
                        .await;
                    Some((dir, edits))
                } else {
                    None
                };
                let edits = staged.as_ref().map(|(_, edits)| edits.as_ref());
                let result = this
                    .update(cx, |s, cx| {
                        let waiting: Vec<String> = task_links(&s.db.read(cx).store)
                            .map(|all| s.new_tasks(all).into_iter().map(|t| t.id.clone()).collect())
                            .unwrap_or_default();
                        let cleaned = (!s.arranging.is_empty())
                            .then(|| upkeep::without_fetch_notes(&s.db.read(cx).store, &call.args));
                        let cleaned = if !s.tracks() || name != "update_task" {
                            cleaned
                        } else {
                            let mut args = call.args.clone();
                            if let Some(map) = args.as_object_mut() {
                                map.retain(|key, _| TRACK_FIELDS.contains(&key.as_str()));
                            }
                            Some(args)
                        };
                        let args = cleaned.as_ref().unwrap_or(&call.args);
                        let with_run = match s.comment_with_run(name, args) {
                            Ok(with_run) => with_run,
                            Err(e) => return Err(e),
                        };
                        let args = with_run.as_ref().unwrap_or(args);
                        let before = (s.tracks() && name == "update_task")
                            .then(|| args.get("id").and_then(Value::as_str))
                            .flatten()
                            .and_then(|id| s.db.read(cx).store.task(id).ok());
                        let provider = if s.auto {
                            s.auto_provider(cx)
                        } else {
                            s.provider
                        };
                        let run = s.auto.then(|| s.auto_kind.titled(&[]));
                        let actor = s.bot_actor(
                            malakt_core::Actor::ai(provider.label(), run.as_deref()),
                            cx,
                        );
                        let result = s.db.update(cx, |db, cx| {
                            let changes = db.store.total_changes();
                            let author = db
                                .store
                                .people()
                                .ok()
                                .and_then(|p| p.into_iter().find(|p| p.is_self))
                                .map(|p| p.id);
                            let write = tools::writes(name) || edits.is_some();
                            let marked = if write {
                                db.store.undo_mark().map_err(|e| e.to_string())
                            } else {
                                Ok(())
                            };
                            let result = marked.and_then(|()| {
                                db.store.acting(actor, |store| match (import, edits) {
                                    (Some(batch), _) => tools::import_json(store, args, batch)
                                        .map(|v| v.to_string()),
                                    (None, Some(edits)) => edits
                                        .map_err(String::clone)
                                        .and_then(|edits| {
                                            malakt_ai::stage::apply(store, edits, args)
                                        })
                                        .map(|v| v.to_string()),
                                    (None, None) => s
                                        .auto_shown
                                        .write(store, name, args, |store| {
                                            let author = author.as_deref();
                                            Ok(tools::execute(store, author, name, args))
                                        })
                                        .map_err(|e: malakt_core::Error| e.to_string())
                                        .flatten(),
                                })
                            });
                            if write {
                                if let Err(e) = db.store.undo_mark() {
                                    cx.notify();
                                    return result.and(Err(e.to_string()));
                                }
                            }
                            if db.store.total_changes() != changes {
                                cx.notify();
                            }
                            result
                        });
                        s.absorb(&waiting, cx);
                        if let Some(before) = before {
                            s.record_tracked(before, cx);
                        }
                        if s.comment_mark.is_some() {
                            s.comment_mark = comment_mark(&s.db.read(cx).store);
                        }
                        result
                    })
                    .map_err(gone)?;
                let result = match (staged, result) {
                    (Some((dir, Ok(edits))), Ok(out)) => {
                        cx.background_executor()
                            .spawn(told.during(async move {
                                let applied = serde_json::from_str(&out).unwrap_or_default();
                                malakt_ai::stage::settle(&dir, &edits, &applied).map(|()| out)
                            }))
                            .await
                    }
                    (_, result) => result,
                };
                Ok(result.map_err(ToolError::Failed))
            }
        }
    }

    async fn generate_media(
        this: &Live,
        config: &AiConfig,
        name: &str,
        args: &Value,
        cx: &mut AsyncApp,
    ) -> Result<String, String> {
        let (config, args, told) = (config.clone(), args.clone(), malakt_words::held());
        let make = if name == tools::GENERATE_SPEECH {
            malakt_ai::imagine::speak
        } else {
            malakt_ai::imagine::run
        };
        let made = cx
            .background_executor()
            .spawn(told.during(async move {
                let found = keys::lookup(&*config.keys, Provider::OpenAi, |n| (config.env)(n))?;
                let Some((key, _)) = found else {
                    return Err(say!(
                        "画像と音声の生成には OpenAI の API キーが必要です。AI の設定の「ChatGPT (API)」にキーを入れてください"
                    )
                    .into());
                };
                let Some(folder) = tools::save_dir() else {
                    return Err(say!("ドキュメントのフォルダーがありません").into());
                };
                make(&args, &key, &folder, &malakt_ai::imagine::over_http())
            }))
            .await?;
        if let Some(tokens) = made.tokens {
            let chat = this
                .read_with(cx, |s, _| s.chat_id().to_owned())
                .map_err(|_| say!("会話が閉じられました"))?;
            cx.update(|cx| {
                crate::usage::record(Some(&chat), "openai", &made.model, tokens, cx);
            });
        }
        Ok(serde_json::json!({
            "path": made.path,
            "model": made.model,
            "shown": true,
        })
        .to_string())
    }

    async fn fetch(
        this: &Live,
        config: &AiConfig,
        source: &Linked,
        cx: &mut AsyncApp,
    ) -> Result<String, String> {
        match source {
            Linked::GitHub(link) => Self::fetch_github(this, config, link, cx).await,
            Linked::Forge(link) => Self::fetch_forge(this, config, link, cx).await,
            Linked::Slack(link) => Self::fetch_slack(this, config, link, cx).await,
        }
    }

    async fn fetch_slack(
        this: &Live,
        config: &AiConfig,
        link: &slack::Link,
        cx: &mut AsyncApp,
    ) -> Result<String, String> {
        Self::fetch_slack_cli(this, config, link, cx).await
    }

    pub(crate) fn read_slack(
        &mut self,
        url: &str,
        cx: &mut Context<Self>,
    ) -> Task<Result<String, String>> {
        let Some(link) = slack::parse_link(url) else {
            return Task::ready(Err(not_a_slack_link(url)));
        };
        let reader = self.new_worker(None, cx);
        let config = self.config.clone();
        cx.spawn(async move |_, cx| {
            let live = Live::front(reader.downgrade());
            Self::fetch_slack(&live, &config, &link, cx).await
        })
    }

    async fn fetch_github(
        this: &Live,
        config: &AiConfig,
        link: &Link,
        cx: &mut AsyncApp,
    ) -> Result<String, String> {
        let failed = match Self::fetch_github_cli(this, config, link, cx).await {
            Ok(content) => return Ok(content),
            Err(e) => e,
        };
        if !Self::reads_in_browser(this, "gh", cx)? {
            return Err(failed);
        }
        let read = crate::browser::read_hidden(malakt_ai::page::read(link.url()), cx).await;
        read.and_then(|page| malakt_ai::page::text(&page))
            .map_err(|e| {
                say!(
                    "{failed}\nアプリ内ブラウザでも読めませんでした: {e}",
                    failed,
                    e
                )
            })
    }

    async fn fetch_forge(
        this: &Live,
        config: &AiConfig,
        link: &forge::Link,
        cx: &mut AsyncApp,
    ) -> Result<String, String> {
        let failed = match Self::fetch_forge_cli(this, config, link, cx).await {
            Ok(content) => return Ok(content),
            Err(e) => e,
        };
        if !link.origin.starts_with("http")
            || !Self::reads_in_browser(this, link.service.cli(), cx)?
        {
            return Err(failed);
        }
        let read = crate::browser::read_hidden(malakt_ai::page::read(link.url()), cx).await;
        read.and_then(|page| malakt_ai::page::text(&page))
            .map_err(|e| {
                say!(
                    "{failed}\nアプリ内ブラウザでも読めませんでした: {e}",
                    failed,
                    e
                )
            })
    }

    async fn fetch_forge_cli(
        this: &Live,
        config: &AiConfig,
        link: &forge::Link,
        cx: &mut AsyncApp,
    ) -> Result<String, String> {
        let cli = link.service.cli();
        let login = match (config.forge_login)(link) {
            Some(spec) => {
                cx.background_executor()
                    .spawn(async move { shell::quiet_stdout(&spec) })
                    .await
            }
            None => None,
        };
        let info = |text: String, cx: &mut AsyncApp| {
            this.update(cx, |s, cx| {
                s.push_shell(LineKind::Info, &text);
                cx.notify();
            })
            .map_err(gone)
        };
        match link.service {
            forge::Service::Bitbucket | forge::Service::BitbucketServer => {
                info(
                    say!(
                        "{service} の公開の API を読みます",
                        service = link.service.name()
                    ),
                    cx,
                )?;
                Self::fetch_forge_api(config, link, link.api_requests(), cx).await
            }
            forge::Service::Gitea => {
                match login
                    .as_deref()
                    .and_then(|out| forge::parse_tea_login(out, link))
                {
                    Some(name) => {
                        Self::run_forge_commands(this, (config.forge)(link, Some(&name)), cli, cx)
                            .await
                            .map_err(|e| {
                                e.unwrap_or_else(|| {
                                    say!("{cli} コマンドが見つかりませんでした", cli)
                                })
                            })
                    }
                    None => {
                        info(
                            say!(
                                "{server} に tea でログインしていないので、公開の API を読みます",
                                server = link.origin
                            ),
                            cx,
                        )?;
                        Self::fetch_forge_api(config, link, link.public_requests(), cx).await
                    }
                }
            }
            _ => match Self::run_forge_commands(this, (config.forge)(link, None), cli, cx).await {
                Ok(content) => Ok(content),
                Err(Some(e)) => Err(e),
                Err(None) if !link.public_requests().is_empty() => {
                    info(
                        say!("{cli} コマンドがないので、公開の API を読みます", cli),
                        cx,
                    )?;
                    Self::fetch_forge_api(config, link, link.public_requests(), cx).await
                }
                Err(None) => Err(say!("{cli} コマンドが見つかりませんでした", cli)),
            },
        }
    }

    async fn run_forge_commands(
        this: &Live,
        specs: Vec<Spec>,
        cli: &str,
        cx: &mut AsyncApp,
    ) -> Result<String, Option<String>> {
        let many = specs.len() > 1;
        let mut out = String::new();
        for (i, spec) in specs.into_iter().enumerate() {
            let display = spec.display.clone();
            let output = match Self::run_command(this, spec, cx).await {
                Ok(output) => output,
                Err(e) if i == 0 && e.kind() == std::io::ErrorKind::NotFound => return Err(None),
                Err(e) => {
                    return Err(Some(malakt_ai::fault(
                        &say!("{cli} を起動できませんでした。", cli),
                        e,
                    )))
                }
            };
            if output.code != Some(0) {
                return Err(Some(malakt_ai::fault(
                    &say!("{cli} が失敗しました。", cli),
                    say!(
                        "終了コード {code}\n{output}",
                        code = output
                            .code
                            .map_or(say!("なし").to_owned(), |c| c.to_string()),
                        output = clip_tail(output.all.trim(), 1000)
                    ),
                )));
            }
            if many {
                out.push_str(&format!("$ {display}\n"));
            }
            out.push_str(output.stdout.trim_end());
            out.push_str("\n\n");
        }
        let out = out.trim_end().to_owned();
        if out
            .lines()
            .all(|l| l.trim().is_empty() || l.starts_with("$ "))
        {
            return Err(Some(say!("{cli} の出力が空でした", cli)));
        }
        Ok(out)
    }

    async fn fetch_forge_api(
        config: &AiConfig,
        link: &forge::Link,
        urls: Vec<String>,
        cx: &mut AsyncApp,
    ) -> Result<String, String> {
        let bodies = Self::forge_api_bodies(config, link, urls, cx).await?;
        Ok(link.format_responses(&bodies))
    }

    async fn forge_api_bodies(
        config: &AiConfig,
        link: &forge::Link,
        urls: Vec<String>,
        cx: &mut AsyncApp,
    ) -> Result<Vec<String>, String> {
        let (link, get) = (link.clone(), config.get.clone());
        cx.background_executor()
            .spawn(async move { link.bodies(&urls, &*get) })
            .await
    }

    fn reads_in_browser(this: &Live, cli: &str, cx: &mut AsyncApp) -> Result<bool, String> {
        this.update(cx, |s, cx| {
            if s.browser_links {
                s.push_shell(
                    LineKind::Info,
                    &say!("{cli} で読めなかったので、アプリ内ブラウザで読みます", cli),
                );
                cx.notify();
            }
            s.browser_links
        })
        .map_err(gone)
    }

    async fn fetch_slack_cli(
        this: &Live,
        config: &AiConfig,
        link: &slack::Link,
        cx: &mut AsyncApp,
    ) -> Result<String, String> {
        for spec in (config.slack)(link) {
            let output =
                match Self::run_command_within(this, spec, Some(config.slack_wait), cx).await {
                    Ok(output) => output,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(e) if e.kind() == std::io::ErrorKind::TimedOut => {
                        return Err(malakt_ai::fault(
                            tell(SLACK_TIMED_OUT),
                            say!(
                                "Slack CLI が {n} 秒たっても終わらなかったので止めました",
                                n = config.slack_wait.as_secs()
                            ),
                        ))
                    }
                    Err(e) => {
                        return Err(malakt_ai::fault(
                            say!("Slack CLI を起動できませんでした"),
                            e,
                        ))
                    }
                };
            if output.code != Some(0) {
                return Err(slack_cli_failure(link, &output));
            }
            return link.format_response(&output.stdout, |secs| {
                malakt_core::view::format_datetime(secs.saturating_mul(1000))
            });
        }
        Err(tell(SLACK_CLI_MISSING).into())
    }

    async fn fetch_github_cli(
        this: &Live,
        config: &AiConfig,
        link: &Link,
        cx: &mut AsyncApp,
    ) -> Result<String, String> {
        match Self::run_command(this, (config.gh)(link), cx).await {
            Ok(output) if output.code == Some(0) && !output.stdout.trim().is_empty() => {
                Ok(output.stdout)
            }
            Ok(output) if output.code == Some(0) => Err(say!("gh の出力が空でした").into()),
            Ok(output) => Err(malakt_ai::fault(
                say!("gh が失敗しました。"),
                say!(
                    "終了コード {code}\n{output}",
                    code = output
                        .code
                        .map_or(say!("なし").to_owned(), |c| c.to_string()),
                    output = clip_tail(output.all.trim(), 1000)
                ),
            )),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let (url, accept) = link.api_request();
                this.update(cx, |s, cx| {
                    s.push_shell(
                        LineKind::Info,
                        &say!("gh コマンドがないので、{url} を直接読みます", url),
                    );
                    cx.notify();
                })
                .map_err(gone)?;
                let get = config.get.clone();
                let headers = [("accept", accept.to_owned())];
                let body = cx
                    .background_executor()
                    .spawn(async move { get(&url, &headers) })
                    .await?;
                Ok(link.format_api_response(&body))
            }
            Err(e) => Err(malakt_ai::fault(say!("gh を起動できませんでした。"), e)),
        }
    }

    async fn run_command(this: &Live, spec: Spec, cx: &mut AsyncApp) -> std::io::Result<Output> {
        Self::run_command_within(this, spec, None, cx).await
    }

    async fn run_command_within(
        this: &Live,
        spec: Spec,
        limit: Option<std::time::Duration>,
        cx: &mut AsyncApp,
    ) -> std::io::Result<Output> {
        Self::run_command_following(this, spec, limit, None, cx).await
    }

    async fn run_command_following(
        this: &Live,
        spec: Spec,
        limit: Option<std::time::Duration>,
        follow: Following<'_>,
        cx: &mut AsyncApp,
    ) -> std::io::Result<Output> {
        let thinking = follow.is_some();
        let (handle, events, late) =
            Self::start_following(this, &spec, limit, thinking, None, cx).await?;
        let _ends = limit.map(|_| EndsWhenDropped(handle.clone()));
        let output = Self::read_following(this, &handle, &events, follow, false, None, cx).await?;
        if late.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                say!("時間内に終わりませんでした"),
            ));
        }
        Ok(output)
    }

    async fn start_following(
        this: &Live,
        spec: &Spec,
        limit: Option<std::time::Duration>,
        thinking: bool,
        hearing: Option<(&mut malakt_ai::acp::Turn, &str, &Shell)>,
        cx: &mut AsyncApp,
    ) -> std::io::Result<(
        shell::Handle,
        kept::Events,
        Arc<std::sync::atomic::AtomicBool>,
    )> {
        let dropped = || std::io::Error::other(say!("チャットが閉じられました"));
        let (tx, rx) = async_channel::bounded::<Vec<shell::Event>>(1);
        this.update(cx, |s, cx| {
            let mark = if spec.mark.is_empty() {
                "$"
            } else {
                &spec.mark
            };
            s.push_shell(LineKind::Command, &format!("{mark} {}", spec.display));
            cx.notify();
        })
        .map_err(|_| dropped())?;
        let sink = move |batch| tx.send_blocking(batch).is_ok();
        let handle = match shell::spawn_paced_heard(spec, sink) {
            Ok((handle, voice)) => {
                if let Some((turn, agent, shell)) = hearing {
                    turn.hears(agent, shell, voice);
                }
                handle
            }
            Err(e) => {
                this.update(cx, |s, cx| {
                    s.push_shell(LineKind::Err, &say!("起動できませんでした: {e}", e));
                    cx.notify();
                })
                .map_err(|_| dropped())?;
                return Err(e);
            }
        };
        let late = Arc::new(std::sync::atomic::AtomicBool::new(false));
        if let Some(limit) = limit {
            let (handle, late) = (handle.clone(), late.clone());
            std::thread::spawn(move || {
                let until = std::time::Instant::now() + limit;
                while std::time::Instant::now() < until {
                    if handle.is_done() {
                        return;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                if handle.is_done() {
                    return;
                }
                late.store(true, std::sync::atomic::Ordering::SeqCst);
                let _ = handle.kill();
            });
        }
        let beside = this.beside;
        this.update(cx, |s, cx| {
            if beside {
                s.agent_handles.push(handle.clone());
            } else {
                s.running = Some(handle.clone());
                s.cli_thinking = thinking;
                s.cli_doing = None;
            }
            cx.notify();
        })
        .map_err(|_| dropped())?;
        Ok((handle, rx, late))
    }

    async fn read_following(
        this: &Live,
        handle: &shell::Handle,
        rx: &kept::Events,
        mut follow: Following<'_>,
        stays: bool,
        quota_in: Option<&Shell>,
        cx: &mut AsyncApp,
    ) -> std::io::Result<Output> {
        let dropped = || std::io::Error::other(say!("チャットが閉じられました"));
        let mut output = Output::default();
        let mut finished = false;
        while !finished {
            let patience = follow.as_ref().and_then(|(stream, _)| stream.patience());
            let events = match Self::next_events(rx, patience, cx).await {
                Some(Ok(events)) => events,
                Some(Err(_)) => break,
                None => {
                    if let Some((stream, _)) = follow.as_mut() {
                        stream.give_up();
                    }
                    output.code = Some(0);
                    let beside = this.beside;
                    this.update(cx, |s, cx| {
                        if beside {
                            s.agent_handles.retain(|one| !one.same(handle));
                        } else {
                            s.running = None;
                            s.cli_doing = None;
                        }
                        if !stays {
                            if let Err(e) = handle.kill() {
                                s.push_shell(LineKind::Err, &say!("止められませんでした: {e}", e));
                            }
                        }
                        cx.notify();
                    })
                    .map_err(|_| dropped())?;
                    break;
                }
            };
            let beside = this.beside;
            this.update(cx, |s, cx| {
                for event in events {
                    if finished {
                        break;
                    }
                    match event {
                        shell::Event::Stdout(line) => {
                            let logged = match follow.as_mut() {
                                Some((stream, writing)) => {
                                    let before = stream.shown().len();
                                    let logged = stream.line(&line);
                                    let status = stream.take_quota();
                                    if let Some((status, shell)) = status.zip(quota_in) {
                                        crate::usage::heard(&status, shell, cx);
                                    }
                                    let changed = s.cli_doing.as_deref() != stream.doing();
                                    if changed && !beside {
                                        s.cli_doing = stream.doing().map(str::to_owned);
                                        cx.emit(TextChanged);
                                    }
                                    if stream.shown().len() != before {
                                        if let Some(writing) = writing {
                                            writing.show(stream.shown());
                                        }
                                    }
                                    for write in stream.take_writes() {
                                        if let Err(e) = handle.write_line(&write) {
                                            s.push_shell(
                                                LineKind::Err,
                                                &say!("送れませんでした: {e}", e),
                                            );
                                        }
                                    }
                                    if stream.done() {
                                        output.code = Some(0);
                                        finished = true;
                                        if beside {
                                            s.agent_handles.retain(|one| !one.same(handle));
                                        } else {
                                            s.running = None;
                                            s.cli_doing = None;
                                        }
                                        if !stays {
                                            if let Err(e) = handle.kill() {
                                                s.push_shell(
                                                    LineKind::Err,
                                                    &say!("止められませんでした: {e}", e),
                                                );
                                            }
                                        }
                                    }
                                    logged
                                }
                                None => true,
                            };
                            if logged {
                                s.push_shell(LineKind::Out, &line);
                            }
                            output.push(&line, true);
                        }
                        shell::Event::Stderr(line) => {
                            s.push_shell(LineKind::Err, &line);
                            output.push(&line, false);
                        }
                        shell::Event::Exit(code) => {
                            output.code = code;
                            finished = true;
                            if s.running.as_ref().is_some_and(|one| one.same(handle)) {
                                s.running = None;
                            }
                            s.agent_handles.retain(|one| !one.same(handle));
                            if code != Some(0) {
                                let text = match code {
                                    Some(code) => say!("終了コード {code}", code),
                                    None => say!("シグナルで終了").to_owned(),
                                };
                                s.push_shell(LineKind::Info, &text);
                            }
                        }
                    }
                }
                if finished {
                    cx.notify();
                } else if s.shell_seen(cx) {
                    cx.emit(TextChanged);
                }
            })
            .map_err(|_| dropped())?;
        }
        Ok(output.finish())
    }

    async fn next_events(
        rx: &kept::Events,
        patience: Option<std::time::Duration>,
        cx: &mut AsyncApp,
    ) -> Option<Result<Vec<shell::Event>, async_channel::RecvError>> {
        use std::future::Future as _;
        use std::task::Poll;

        let mut received = std::pin::pin!(rx.recv());
        let mut timer = patience.map(|wait| cx.background_executor().timer(wait));
        std::future::poll_fn(|task| {
            if let Poll::Ready(events) = received.as_mut().poll(task) {
                return Poll::Ready(Some(events));
            }
            if let Some(timer) = timer.as_mut() {
                if std::pin::Pin::new(timer).poll(task).is_ready() {
                    return Poll::Ready(None);
                }
            }
            Poll::Pending
        })
        .await
    }
}

#[derive(Clone, Copy)]
enum Cli {
    Acp(Provider, &'static Compat),
    Cursor,
    Grok,
}

impl Cli {
    fn of(provider: Provider) -> Option<Self> {
        match provider.compat().filter(|c| c.is_agent()) {
            Some(compat) => Some(Self::Acp(provider, compat)),
            None => match provider {
                Provider::Cursor => Some(Self::Cursor),
                Provider::GrokBuild => Some(Self::Grok),
                _ => None,
            },
        }
    }

    fn no_prompt(self) -> String {
        let name = match self {
            Self::Acp(_, compat) => compat.name,
            Self::Cursor | Self::Grok => "Grok Build",
        };
        say!("{name} に渡す文章を作れませんでした", name)
    }
}

const CURSOR_API: &str = "api";
const GROK_SDK: &str = "sdk";

struct CursorAsk<'a> {
    key: &'a str,
    model: &'a str,
    prompt: &'a str,
    keep: Option<&'a kept::Keep>,
}

pub(crate) struct StopOnDrop(pub(crate) Arc<AtomicBool>);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

struct CliAsk<'a> {
    key: &'a str,
    model: &'a str,
    effort: Effort,
    prompt: String,
    writing: Option<&'a mut Writing>,
    keep: Option<kept::Keep>,
    work: Option<side::Work>,
    remembers: bool,
}

type Following<'a> = Option<(
    &'a mut dyn malakt_ai::shell::Follow,
    Option<&'a mut Writing>,
)>;

fn acp_text(
    compat: &Compat,
    missing: &str,
    turn: &malakt_ai::acp::Turn,
    output: Output,
) -> Result<String, String> {
    match turn.outcome() {
        Some(done) => done.clone(),
        None => Err(malakt_ai::acp::ended_early(
            compat.name,
            missing,
            output.code,
            &clip_tail(output.all.trim(), 2000),
        )),
    }
}

struct Writing {
    told: String,
    tell: Box<dyn Fn(&str)>,
}

impl Writing {
    fn show(&mut self, text: &str) {
        if side::may_ask_other(text) {
            return;
        }
        tell_added(&mut self.told, &self.tell, text);
    }
}

fn tell_added(told: &mut String, tell: &dyn Fn(&str), text: &str) {
    if let Some(more) = text.strip_prefix(told.as_str()) {
        tell(more);
        told.push_str(more);
    }
}

struct ScreenNotes {
    system: String,
    before: String,
    after: String,
}

fn lack_notice(label: &str, lack: Lack) -> String {
    match lack {
        Lack::Tools => say!(
            "{label} はツールを使えないので、アプリを操作せずに答えます",
            label
        ),
        Lack::Images => say!(
            "{label} は画像を読めないので、画像は置いた場所だけを伝えます",
            label
        ),
    }
}

fn count_use(
    chat: Option<&str>,
    provider: Provider,
    model: &str,
    wire: Wire,
    response: &Value,
    cx: &mut App,
) {
    use crate::usage::{self, Billing};
    match usage::billing(provider, model) {
        Billing::Api(service) => {
            if let Some(tokens) = malakt_ai::usage::tokens(wire, response) {
                usage::record(chat, service, model, tokens, cx);
            }
        }
        Billing::Plan(plan) => usage::used(plan, cx),
        Billing::Free => {}
    }
}

enum ToolError {
    Failed(String),
}

fn cd_target(command: &str) -> Option<&str> {
    let rest = command.trim().strip_prefix("cd")?;
    if rest.is_empty() {
        return Some("~");
    }
    if !rest.starts_with(char::is_whitespace) || rest.contains(['&', ';', '|', '>', '<', '`', '$'])
    {
        return None;
    }
    let target = rest.trim();
    Some(
        target
            .strip_prefix('"')
            .and_then(|t| t.strip_suffix('"'))
            .or_else(|| target.strip_prefix('\'').and_then(|t| t.strip_suffix('\'')))
            .unwrap_or(target),
    )
}

fn resolve_dir(cwd: &std::path::Path, target: &str) -> std::io::Result<std::path::PathBuf> {
    let path = if target == "~" || target.starts_with("~/") || target.starts_with("~\\") {
        let home = dirs::home_dir()
            .ok_or_else(|| std::io::Error::other(say!("ホームのフォルダが分かりません")))?;
        home.join(target.get(2..).unwrap_or_default())
    } else {
        cwd.join(target)
    };
    path.canonicalize()
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

struct Checking<'a> {
    this: &'a Live,
    config: &'a AiConfig,
    me: Option<String>,
    cx: &'a mut AsyncApp,
}

impl check::Desk for Checking<'_> {
    async fn store<T>(
        &mut self,
        work: impl FnOnce(&mut malakt_core::Store) -> Result<T, String>,
    ) -> Result<T, String> {
        self.this
            .update(self.cx, |s, cx| {
                s.db.update(cx, |db, _| work(&mut db.store))
            })
            .map_err(gone)?
    }

    async fn read(&mut self, link: &Watched) -> Result<watch::Snapshot, check::Missed> {
        check::read_by(self, link).await
    }

    async fn me(&mut self) -> Option<String> {
        self.me.clone()
    }

    async fn ask(&mut self, round: &Round, status: &str, message: String) -> Result<(), String> {
        self.this
            .update(self.cx, |s, cx| {
                s.watch_status = Some(status.to_owned().into());
                s.auto_tasks = round
                    .tasks()
                    .into_iter()
                    .map(|(id, title)| (id, title.into()))
                    .collect();
                s.items.push(Item::Notice(
                    say!(
                        "定期チェック: {urls} に進展がありました。AI がタスクにコメントします。",
                        urls = round.urls().join(say!("、"))
                    )
                    .into(),
                ));
                cx.notify();
            })
            .map_err(gone)?;
        let instruction = self
            .this
            .read_with(self.cx, |s, _| s.watch.instruction.clone())
            .map_err(gone)?;
        let expecting = Some((Trigger::Watch, instruction));
        let place = check::PLACE.to_owned();
        Session::talk_expecting(self.this, message, place, expecting, self.cx).await
    }
}

impl check::Commands for Checking<'_> {
    fn gh(&self, link: &Link) -> Vec<Spec> {
        (self.config.gh_progress)(link)
    }

    fn login(&self, link: &forge::Link) -> Option<Spec> {
        (self.config.forge_login)(link)
    }

    fn forge(&self, link: &forge::Link, login: Option<&str>) -> Vec<Spec> {
        (self.config.forge_progress)(link, login)
    }

    async fn quiet(&mut self, spec: Spec) -> Option<String> {
        let work = async move { shell::quiet_stdout(&spec) };
        self.cx.background_executor().spawn(work).await
    }

    async fn run(&mut self, spec: Spec) -> std::io::Result<check::Ran> {
        let ran = Session::run_command(self.this, spec, self.cx).await?;
        Ok(check::Ran {
            code: ran.code,
            stdout: ran.stdout,
            all: ran.all,
        })
    }

    async fn bodies(
        &mut self,
        link: &forge::Link,
        urls: Vec<String>,
    ) -> Result<Vec<String>, String> {
        Session::forge_api_bodies(self.config, link, urls, self.cx).await
    }
}

fn now_label() -> String {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64);
    malakt_core::view::format_datetime(ms)
        .chars()
        .skip(5)
        .collect()
}

fn opened_summary(call: &ToolCall, output: &str) -> Option<String> {
    match call.name.as_str() {
        crate::term::bot::TOOL => crate::term::bot::opened_summary(&call.args, output),
        crate::browser::TOOL => crate::browser::opened_summary(&call.args, output),
        _ => None,
    }
}

fn gone<E>(_: E) -> String {
    String::new()
}

fn find_local(config: &AiConfig, url: &str) -> local::Found {
    let key = match keys::lookup(&*config.keys, Provider::Local, |n| (config.env)(n)) {
        Ok(found) => found.map(|(key, _)| key).unwrap_or_default(),
        Err(e) => return (Vec::new(), Err(e)),
    };
    let post = config.post.clone();
    let post = move |url: &str, headers: &[(&'static str, String)], body: &Value| {
        post(url, headers, body, &|_| {})
    };
    local::find(
        &*config.probe,
        &post,
        &[vec![local::HERE.into()]],
        url,
        &key,
    )
}

type AgentStarts = Vec<(AgentPlan, String, String)>;
type NamedModels = Vec<(String, Option<String>)>;

fn read_models(
    config: &AiConfig,
    provider: Provider,
) -> Result<(NamedModels, Option<Vec<CatalogModel>>), String> {
    if provider == Provider::GrokBuild {
        let account = cursor_sdk::Account::load(&*config.keys)?
            .filter(cursor_sdk::Account::signed_in)
            .ok_or(say!("Grok Build にサインインしてください"))?;
        let entries = cursor_sdk::catalog(&*config.sdk, &account)?;
        let models = entries
            .iter()
            .map(|e| (e.id.clone(), Some(e.label.clone())))
            .collect::<Vec<_>>();
        let catalog = entries
            .into_iter()
            .map(malakt_ai::cursor::catalog_model)
            .collect::<Vec<_>>();
        return Ok::<_, String>((models, Some(catalog)));
    }
    if provider == Provider::Cursor {
        let (key, _) = keys::lookup(&*config.keys, provider, |n| (config.env)(n))?
            .ok_or(say!("API キーが設定されていません"))?;
        let entries = malakt_ai::cursor::catalog(&key, &*config.get)?;
        let models = entries
            .iter()
            .map(|e| (e.id.clone(), Some(e.label.clone())))
            .collect::<Vec<_>>();
        let catalog = entries
            .into_iter()
            .map(malakt_ai::cursor::catalog_model)
            .collect::<Vec<_>>();
        return Ok::<_, String>((models, Some(catalog)));
    }
    let listed = || -> Result<Vec<(String, Option<String>)>, String> {
        if let Some(url) = provider.catalog_url() {
            let catalog = fetch_catalog(config, url)?;
            return Ok(catalog
                .iter()
                .filter(|m| m.api.is_some())
                .map(|m| (m.id.clone(), m.name.clone()))
                .collect::<Vec<_>>());
        }
        if provider == Provider::ChatGpt {
            let token = chatgpt::access_token(&*config.keys, &*config.form)?;
            return chatgpt::models(&token, &*config.get);
        }
        if let Some(compat) = provider.compat() {
            if compat.base.is_empty() {
                return Err(say!(
                    "{service} の URL が入っていません。「設定」の「名前と接続先」に入れてください",
                    service = compat.name
                ));
            }
            let (key, _) = keys::lookup(&*config.keys, provider, |n| (config.env)(n))?
                .ok_or(say!("API キーが設定されていません"))?;
            let (url, headers) = compat.models_request(&key);
            let text = (config.get)(&url, &headers)?;
            let value: Value = serde_json::from_str(&text)
                .map_err(|e| malakt_ai::fault(say!("モデルの一覧を読めませんでした。"), e))?;
            return compat.parse_models(&value);
        }
        let (key, _) = keys::lookup(&*config.keys, provider, |n| (config.env)(n))?
            .ok_or(say!("API キーが設定されていません"))?;
        if provider == Provider::OpenAi {
            let headers = [("authorization", format!("Bearer {key}"))];
            let text = (config.get)(chatgpt::MODELS_URL, &headers)?;
            let value: Value = serde_json::from_str(&text)
                .map_err(|e| malakt_ai::fault(say!("モデルの一覧を読めませんでした。"), e))?;
            return provider::parse_models(&value);
        }
        let headers = [
            ("x-api-key", key),
            ("anthropic-version", "2026-10-21".to_owned()),
        ];
        // https://platform.claude.com/docs/en/api/models/list
        let text = (config.get)("https://api.anthropic.com/v1/models?limit=100", &headers)?;
        let value: Value = serde_json::from_str(&text)
            .map_err(|e| malakt_ai::fault(say!("モデルの一覧を読めませんでした。"), e))?;
        Ok(value["data"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|m| {
                Some((
                    m["id"].as_str()?.to_owned(),
                    m["display_name"].as_str().map(str::to_owned),
                ))
            })
            .collect())
    };
    Ok((listed()?, None))
}

fn fetch_catalog(config: &AiConfig, url: &str) -> Result<Vec<CatalogModel>, String> {
    let text = (config.get)(url, &[])?;
    let value: Value = serde_json::from_str(&text)
        .map_err(|e| malakt_ai::fault(say!("OpenCode のモデルの一覧を読めませんでした。"), e))?;
    provider::parse_catalog(&value)
}

pub(crate) fn around_of(
    setting: Shell,
    work: Option<&side::Work>,
    fixed: bool,
    cx: &App,
) -> side::Around {
    let windows = match setting.is_wsl() {
        true => Shell::standard(),
        false => setting.clone(),
    };
    let ai = Some(crate::term::ai_shell(cx)).filter(Shell::is_wsl);
    let needed = work.is_some_and(|work| work.side == side::Side::Wsl);
    let wsl = ai.or_else(|| needed.then(|| crate::term::first_wsl(cx)).flatten());
    side::Around {
        setting,
        windows,
        wsl,
        fixed,
    }
}

pub(crate) fn acp_dir() -> Result<std::path::PathBuf, String> {
    malakt_ai::acp::work_dir()
}

pub fn cursor_spec(program: &str, model: &str, key: &str, prompt: String) -> Result<Spec, String> {
    let place = side::Seat {
        shell: Shell::Cmd,
        own_tools: false,
        other: None,
    };
    seated_cursor_spec(&place, (true, None), program, model, key, prompt)
}

fn seated_cursor_spec(
    place: &side::Seat,
    (limited, resume): (bool, Option<&str>),
    program: &str,
    model: &str,
    key: &str,
    prompt: String,
) -> Result<Spec, String> {
    let wsl = place.shell.is_wsl();
    let folder = match place.own_tools {
        true => "malakt-mahoz-cursor-own",
        false => "malakt-mahoz-cursor",
    };
    let side = if wsl { "-wsl" } else { "" };
    let dir = std::env::temp_dir().join(format!("{folder}{side}"));
    match place.own_tools {
        true => std::fs::create_dir_all(&dir),
        false => malakt_ai::cursor::fence(&dir),
    }
    .and_then(|()| std::env::current_exe())
    .and_then(|program| malakt_ai::cursor_hook::guard(&dir, &program, wsl))
    .map_err(|e| say!("{path} を作れませんでした: {e}", path = dir.display(), e))?;
    let mut args: Vec<String> = malakt_ai::cursor::CLI_ARGS.map(String::from).into();
    if !limited {
        malakt_ai::cursor::without_tool_limit(&mut args);
    }
    if !model.is_empty() {
        args.extend(["--model".to_owned(), model.to_owned()]);
    }
    if let Some(id) = resume {
        args.extend(["--resume".to_owned(), id.to_owned()]);
    }
    let display = say!(
        "{program} {args} （会話 {chars} 文字）",
        args = args.join(" "),
        chars = prompt.chars().count(),
        program
    );
    args.extend(malakt_ai::cursor::image_args(&prompt, place.shell.is_wsl()));
    let programs: &[&str] = match place.shell.is_wsl() {
        true => &["cursor-agent", "agent"],
        false => &[program],
    };
    let mut spec = side::program_spec(&place.shell, programs, &args);
    spec.display = display;
    spec.stdin = Some(prompt);
    spec.env.extend([
        ("CURSOR_API_KEY".into(), key.to_owned()),
        (malakt_ai::acp::ENV_MIND.into(), "1".into()),
    ]);
    spec.cwd = Some(dir);
    Ok(spec)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_made_image_is_kept_in_the_chat_as_the_reply_side_picture() {
        let item = super::made_file(r#"{"path": "/q7xk2mvp/h3nd8wzr.png"}"#).unwrap();
        let kept = super::item_json(&item);
        assert_eq!(kept["k"], "made");
        assert_eq!(kept["f"][0]["name"], "h3nd8wzr.png");
        assert_eq!(super::item_json(&super::item_from(&kept)), kept);
    }

    use super::{
        arrange_note_label, choices_follow_reply, cursor_spec, stopped_parts, Item, Output,
        ToolState, MAX_OUTPUT_BYTES, OUTPUT_HEAD_BYTES,
    };
    use malakt_words::{say, within, Lang};

    #[test]
    fn a_stop_saved_in_either_language_is_shown_in_the_language_of_the_screen() {
        for saved in [Lang::Ja, Lang::En] {
            let (stopped, after) = within(saved, || {
                (
                    say!("中止しました。"),
                    say!("中止しました　{elapsed}", elapsed = "12s"),
                )
            });
            assert_eq!(stopped_parts(stopped), Some(("中止しました。", None)));
            assert_eq!(stopped_parts(&after), Some(("中止しました", Some("12s"))));
            within(Lang::En, || {
                assert_eq!(stopped_parts(stopped), Some(("Canceled.", None)));
                assert_eq!(stopped_parts(&after), Some(("Canceled", Some("12s"))));
            });
        }
        assert_eq!(stopped_parts("q7xk2mvp"), None);
    }

    #[test]
    fn a_note_on_a_task_is_shortened_the_same_way_in_both_languages() {
        for lang in [Lang::Ja, Lang::En] {
            within(lang, || {
                let service = "q7xk2mvp";
                let key = say!(
                    "{service} の API キーがないので、AI はリンクを読み込めません",
                    service
                );
                assert_eq!(arrange_note_label(&key), say!("API キーがありません"));
                let link = match lang {
                    Lang::Ja => "q7xk2mvp を読み込めませんでした: y9fz3wqd",
                    Lang::En => "Couldn't load q7xk2mvp: y9fz3wqd",
                };
                assert_eq!(
                    arrange_note_label(link),
                    say!("リンクを読み込めませんでした")
                );
                assert_eq!(
                    arrange_note_label("y9fz3wqd"),
                    say!("AI に接続できませんでした")
                );
            });
        }
    }

    #[test]
    fn endless_output_keeps_the_head_and_the_tail() {
        let mut output = Output::default();
        output.push("session id: q7xk2mvp", true);
        let line = "y9fz3wqdある名".repeat(64);
        let lines = MAX_OUTPUT_BYTES / line.len() * 3;
        for n in 0..lines {
            output.push(&line, n % 2 == 0);
            assert!(output.all.len() <= MAX_OUTPUT_BYTES);
            assert!(output.stdout.len() <= MAX_OUTPUT_BYTES);
        }
        output.push("k3vn8rtc", true);
        let (cut_out, cut_all) = (output.cut.0.chars, output.cut.1.chars);
        assert!(cut_out > 0 && cut_all > 0);
        let all_chars = "session id: q7xk2mvp\n".chars().count()
            + (line.chars().count() + 1) * lines
            + "k3vn8rtc\n".chars().count();
        assert_eq!(cut_all + output.all.chars().count(), all_chars);
        let output = output.finish();
        for (text, cut) in [(&output.all, cut_all), (&output.stdout, cut_out)] {
            assert!(text.starts_with("session id: q7xk2mvp\n"));
            let note = format!("\n（長いので途中の {cut} 文字を省略）\n");
            let at = text.find(&note).expect("捨てた所に書く");
            assert!(at < OUTPUT_HEAD_BYTES && at > OUTPUT_HEAD_BYTES / 2, "{at}");
            assert!(text.ends_with("k3vn8rtc\n"));
        }

        let mut short = Output::default();
        short.push("q7xk2mvp", true);
        short.push("y9fz3wqd", false);
        let short = short.finish();
        assert_eq!(short.stdout, "q7xk2mvp\n");
        assert_eq!(short.all, "q7xk2mvp\ny9fz3wqd\n");
    }

    #[test]
    fn choices_only_follow_a_reply() {
        let tool = || Item::Tool {
            summary: "タスクを検索: もな".into(),
            state: ToolState::Done,
            tab: None,
        };
        let reply = |t: &str| Item::Assistant(t.into());
        let choices = || Item::Choices(vec!["はい".into(), "いいえ".into()]);
        let after = |items: Vec<Item>| choices_follow_reply(&items, items.len());
        assert!(after(vec![
            Item::User("かりであ？".into()),
            reply("どちらにしますか。")
        ]));
        assert!(after(vec![tool(), reply("結果です。どちらにしますか。")]));
        assert!(!after(vec![
            Item::User("浮いた時ばかりは？".into()),
            tool()
        ]));
        assert!(!after(vec![Item::User("浮いた時ばかりは？".into())]));
        assert!(!after(vec![reply("いた事だけ。"), tool()]));
        assert!(!after(vec![reply("  \n")]));
        assert!(!after(vec![reply("どちらにしますか。"), choices()]));
        assert!(!after(vec![
            reply("で聞くとそれは書"),
            Item::Notice("ニャー泣い".into())
        ]));
        assert!(!after(Vec::new()));
        let items = vec![reply("どちらにしますか。"), choices(), tool(), choices()];
        assert!(choices_follow_reply(&items, 1));
        assert!(!choices_follow_reply(&items, 3));
    }

    #[test]
    fn cursor_runs_in_agent_mode_and_hides_the_prompt_and_key() {
        let spec = cursor_spec("cursor-agent", "gpt-x", "secret-key", "の当時は".into()).unwrap();
        assert_eq!(spec.program, "cursor-agent");
        assert!(spec.display.starts_with("cursor-agent -p "));
        let mut args = malakt_ai::cursor::CLI_ARGS.map(String::from).to_vec();
        args.extend(["--model".to_owned(), "gpt-x".to_owned()]);
        assert_eq!(spec.args, args);
        assert!(!spec.args.contains(&"--mode".to_owned()));
        assert_eq!(spec.stdin.as_deref(), Some("の当時は"));
        assert!(spec.display.contains("会話 4 文字"));
        assert!(!spec.display.contains("の当時は"));
        assert!(!spec.display.contains("secret-key"));
        assert!(spec
            .env
            .contains(&("CURSOR_API_KEY".into(), "secret-key".into())));
        assert!(spec
            .env
            .contains(&(malakt_ai::acp::ENV_MIND.into(), "1".into())));
        let dir = spec.cwd.unwrap();
        assert!(dir.ends_with("malakt-mahoz-cursor"));
        let permissions = std::fs::read_to_string(dir.join(".cursor/cli.json")).unwrap();
        let permissions: serde_json::Value = serde_json::from_str(&permissions).unwrap();
        for kind in ["Shell(*)", "Read(**)", "Write(**)", "Mcp(*:*)"] {
            let deny = permissions["permissions"]["deny"].as_array().unwrap();
            assert!(deny.iter().any(|rule| rule == kind), "{kind}");
        }
        let spec = cursor_spec("agent", "", "k", "p".into()).unwrap();
        assert!(!spec.args.contains(&"--model".to_owned()));
    }

    #[test]
    fn a_long_conversation_goes_to_cursor_through_stdin() {
        let prompt = "q7xk2mvp吾輩は猫である。".repeat(20_000);
        let spec = cursor_spec("cursor-agent", "y9fz3wqd", "k3vn8rtc", prompt.clone()).unwrap();
        let args: usize = spec.args.iter().map(String::len).sum();
        assert!(args < 300, "{args}");
        assert_eq!(spec.stdin.as_deref(), Some(prompt.as_str()));
        assert!(
            spec.display.contains("会話 320000 文字"),
            "{}",
            spec.display
        );
    }
}
