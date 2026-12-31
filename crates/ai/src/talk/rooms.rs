use malakt_words::{mark, say, tell};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

use malakt_core::botcall::not_for_me;
use malakt_core::chats::{self, ThreadInfo, ThreadOf};
use malakt_core::{new_id, now_ms, reactions, talks};
use serde_json::{json, Map, Value};

use super::ChatStream;
use crate::api::ToolDef;
use crate::files::{FilePart, Shelf};
use crate::provider::Effort;
use crate::queue::{self, Bot, Queue, Said, Shift, Wait};
use crate::route::{self, Route};
use crate::usage::Tokens;
use crate::wire::{Media, ToolCall, Turn};
use crate::{brief, tools};

mod drive;
mod keep;
mod look;
mod shown;

use drive::Stop;
pub use drive::Stopped;
pub use keep::{Keep, Listed, ScreenStore};
pub use look::{Asks, Branch, Look, Scene, Waits};
pub use shown::{
    ChatState, Pending, Row, RowStep, RowWait, Sent, SentAs, StepState, WaitState, WaitingAct,
};

const NO_CHAT: &str = mark!("会話が見つかりません");
const EMPTY: &str = mark!("発言が空です");
const ALREADY_SENT: &str = mark!("もう送った発言です");
const ASK_OVER: &str = mark!("もう終わった確認です");
const CHANGED: &str = mark!("会話が変わりました。開き直してください");
const INTERRUPTED: &str = mark!("中断しました");
const OWN_KEYS: [&str; 7] = ["id", "bot", "items", "turns", "sq", "ctx", "ctxp"];
const NOTES: &str = "notes";
const MAX_EDIT_OLD_CHARS: usize = 400;
const MAX_CANCELLED_CHARS: usize = 20;
const MAX_RESULT_NOTE_CHARS: usize = 2000;

pub type SharedLine = Arc<dyn super::Line + Send + Sync>;
pub type SharedTools = Arc<dyn super::Tools + Send + Sync>;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Message {
    pub text: String,
    pub files: Vec<FilePart>,
    pub refs: Vec<Value>,
    pub place: String,
    pub workspace: Option<String>,
    pub mark: Option<String>,
    pub row: Option<usize>,
    pub errand: Option<Errand>,
    pub unwatched: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct AskedBy {
    pub name: String,
    pub note: String,
    pub chat: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Errand {
    pub shown: Option<String>,
    pub asked: Option<AskedBy>,
    pub title: String,
    pub task: Option<String>,
    pub may_pass: bool,
    pub unlisted: bool,
    pub hooked: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Read {
    pub words: String,
    pub failed: Vec<String>,
}

pub struct Start<'a> {
    pub chat: &'a str,
    pub bot: &'a str,
    pub message: &'a Message,
    pub turns: &'a [Turn],
    pub origin: Option<&'a str>,
    pub stop: Stopped,
    pub context: Option<(u64, Vec<u64>)>,
}

pub struct Setup {
    pub model: String,
    pub effort: Effort,
    pub system: String,
    pub note: String,
    pub tools: Vec<ToolDef>,
    pub plugins: Vec<String>,
    pub window: Option<u64>,
    pub media: Media,
    pub chat_stream: ChatStream,
    pub show_writing: bool,
    pub line: SharedLine,
    pub uses: SharedTools,
}

pub struct Coordinator {
    pub model: String,
    pub line: SharedLine,
}

const ROUTE_HOLD: Duration = Duration::from_secs(5);

pub trait Host: Send + Sync + 'static {
    fn begin(&self, start: &Start) -> Result<Setup, String>;

    fn coordinator(&self, chat: &str, bot: &str) -> Result<Coordinator, String>;

    fn expected(&self, _chat: &str) -> Vec<String> {
        Vec::new()
    }

    fn learn(&self, _chat: &str, _operations: &[String]) {}

    fn splits(&self, _chat: &str, _bot: &str) -> bool {
        true
    }

    fn routes(&self, _chat: &str, _bot: &str) -> bool {
        true
    }

    fn route_hold(&self) -> Duration {
        ROUTE_HOLD
    }

    fn drop_routes(&self, _chat: &str) {}

    fn words(&self, _chat: &str, message: &Message) -> Result<String, String> {
        Ok(message.text.clone())
    }

    fn read(&self, chat: &str, message: &Message) -> Result<Read, String> {
        let words = self.words(chat, message)?;
        Ok(Read {
            words,
            failed: Vec::new(),
        })
    }

    fn asker(&self, _bot: &str) -> Option<String> {
        None
    }

    fn question(&self, chat: &str, call: &ToolCall) -> (String, Option<String>);

    fn summary(&self, call: &ToolCall) -> String {
        tools::summary(&call.name, &call.args)
    }

    fn opened(&self, _call: &ToolCall, _output: &str) -> Option<String> {
        None
    }

    fn row_tab(&self, _call: &ToolCall, _output: Option<&str>) -> Option<u64> {
        None
    }

    fn made(&self, _chat: &str, _call: &ToolCall, _output: &str) -> Vec<Value> {
        Vec::new()
    }

    fn awaits_agents(&self, _chat: &str) -> bool {
        false
    }

    fn take_report(&self, _chat: &str, _ended: bool) -> Option<String> {
        None
    }

    fn used(&self, _chat: &str, _tokens: Tokens) {}

    fn halted(&self, _chat: &str) {}

    fn warn(&self, _chat: &str, _why: &str) {}

    fn changed(&self, _chat: &str, _version: u64) {}

    fn ended(&self, _chat: &str, _done: Result<(), String>) {}
}

struct Lead {
    message: Message,
    after: String,
}

struct Run {
    serial: u64,
    stop: Arc<Stop>,
    since: i64,
    stopping: bool,
    redirected: bool,
    awaiting: bool,
    behind: Option<String>,
}

struct Asked {
    id: u64,
    by: Option<String>,
    tool: String,
    text: String,
    pc: Option<String>,
    answer: Option<Decision>,
}

struct Edit {
    at: usize,
    old: String,
    new: String,
    place: String,
}

struct Room {
    bot: String,
    workspace: Option<String>,
    place: String,
    rest: Map<String, Value>,
    items: Vec<Value>,
    turns: Vec<Turn>,
    squeezed: usize,
    context: Option<(u64, Vec<u64>)>,
    thread: Option<ThreadOf>,
    thread_note: Option<String>,
    branch: Option<(String, u64)>,
    errand: Option<Errand>,
    branches: HashMap<u64, String>,
    shown: HashMap<u64, (usize, usize)>,
    marks: HashMap<usize, String>,
    slots: HashMap<usize, usize>,
    placed: HashMap<String, usize>,
    queue: Queue<Message>,
    next: VecDeque<Said<Message>>,
    edits: Vec<Edit>,
    notes: Vec<String>,
    asides: usize,
    began: usize,
    run: Option<Run>,
    carried: Option<i64>,
    ask: Option<Asked>,
    allowed: Vec<String>,
    title: Option<String>,
    writing: String,
    saved: Option<String>,
    version: u64,
    drawn: u64,
}

type All = HashMap<String, Room>;

struct Inner {
    rooms: Mutex<All>,
    askers: Mutex<HashMap<String, String>>,
    wake: Condvar,
    store: Arc<dyn Keep>,
    shelf: Shelf,
    host: Arc<dyn Host>,
    next: AtomicU64,
    telling: AtomicUsize,
}

#[derive(Clone)]
pub struct Rooms(Arc<Inner>);

#[derive(Clone)]
pub struct WeakRooms(Weak<Inner>);

impl WeakRooms {
    pub fn get(&self) -> Option<Rooms> {
        self.0.upgrade().map(Rooms)
    }
}

fn take_changes(own: &mut Map<String, Value>, old: &Value, new: &Value, skip: &[&str]) {
    let (Some(old), Some(new)) = (old.as_object(), new.as_object()) else {
        return;
    };
    for key in old.keys().chain(new.keys()) {
        let (was, now) = (old.get(key), new.get(key));
        if was == now || own.get(key) != was || skip.contains(&key.as_str()) {
            continue;
        }
        match now {
            Some(now) => own.insert(key.clone(), now.clone()),
            None => own.remove(key),
        };
    }
}

fn seat_of(rows: &[Value], olds: &[Value], at: usize) -> Option<usize> {
    let old = &olds[at];
    let found = |row: &Value| {
        row["k"] == old["k"]
            && row["at"] == old["at"]
            && talks::same_item(row) == talks::same_item(old)
    };
    let worded = |row: &Value| found(row) && row["t"] == old["t"];
    let near = |is: &dyn Fn(&Value) -> bool| match rows.get(at).is_some_and(is) {
        true => Some(at),
        false => rows.iter().position(is),
    };
    if rows.get(at).is_some_and(worded) {
        return Some(at);
    }
    let count = |rows: &[Value]| rows.iter().filter(|row| worded(row)).count();
    if rows.get(at).is_some_and(found) && count(rows) < count(olds) {
        return Some(at);
    }
    near(&worded).or_else(|| near(&found))
}

fn open<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Room {
    fn new(bot: &str) -> Self {
        Self {
            bot: bot.to_owned(),
            workspace: None,
            place: String::new(),
            rest: Map::new(),
            items: Vec::new(),
            turns: Vec::new(),
            squeezed: 0,
            context: None,
            thread: None,
            thread_note: None,
            branch: None,
            errand: None,
            branches: HashMap::new(),
            shown: HashMap::new(),
            marks: HashMap::new(),
            slots: HashMap::new(),
            placed: HashMap::new(),
            queue: Queue::new(true),
            next: VecDeque::new(),
            edits: Vec::new(),
            notes: Vec::new(),
            asides: 0,
            began: 0,
            run: None,
            carried: None,
            ask: None,
            allowed: Vec::new(),
            writing: String::new(),
            title: None,
            saved: None,
            version: 0,
            drawn: 0,
        }
    }

    fn read(saved: String, shelf: &Shelf) -> Result<Self, String> {
        let chat: Value = serde_json::from_str(&saved)
            .map_err(|e| crate::fault(say!("保存した会話を読めませんでした。"), e))?;
        let mut room = Self::new(chat["bot"].as_str().unwrap_or_default());
        room.turns = chats::turns(&chat)
            .filter_map(|turn| {
                Turn::restored(turn, |files| {
                    Some(files.iter().map(|file| shelf.load(file)).collect())
                })
            })
            .collect();
        room.squeezed = chat["sq"].as_u64().unwrap_or(0) as usize;
        let parts = chat["ctxp"].as_array().into_iter().flatten();
        let parts = parts.filter_map(Value::as_u64).collect();
        room.context = chat["ctx"].as_u64().map(|used| (used, parts));
        room.items = chat["items"].as_array().cloned().unwrap_or_default();
        for (at, item) in room.items.iter().enumerate() {
            if item["un"] == true {
                let said = said_of(item);
                let id = room.queue.restore_unread(&said, Message::default());
                room.shown.insert(id, (at, at));
            }
        }
        if let Value::Object(mut rest) = chat {
            for key in OWN_KEYS {
                rest.remove(key);
            }
            room.rest = rest;
        }
        room.saved = Some(saved);
        Ok(room)
    }

    fn json(&self, id: &str) -> Value {
        let turns: Vec<_> = self.turns.iter().map(Turn::saved).collect();
        let mut items = self.items.clone();
        for item in &mut items {
            if let Some(item) = item.as_object_mut() {
                item.remove("un");
                item.remove("behind");
                if item.get("s").is_some_and(|state| state == "running") {
                    item.insert("s".into(), "failed".into());
                    item.insert("d".into(), tell(INTERRUPTED).into());
                }
            }
            end_jobs(item, tell(INTERRUPTED), None);
        }
        for (said, (_, last)) in &self.shown {
            let waits = self.queue.wait_of(*said);
            if matches!(waits, Some(Wait::Routing | Wait::Queued | Wait::Unread)) {
                items[*last]["un"] = true.into();
            }
        }
        let mut chat = Value::Object(self.rest.clone());
        chat["id"] = id.into();
        chat["bot"] = self.bot.clone().into();
        chat["items"] = items.into();
        chat["turns"] = json!(chats::from_first_ask(&turns));
        if let Some((used, parts)) = &self.context {
            chat["ctx"] = (*used).into();
            chat["ctxp"] = parts.clone().into();
        }
        if self.squeezed > 0 {
            chat["sq"] = self.squeezed.into();
        }
        chat
    }

    fn take_changes_elsewhere(&mut self, id: &str, store: &dyn Keep) {
        let (Some(old), Ok(Some(new))) = (&self.saved, store.chat(id)) else {
            return;
        };
        if *old == new {
            return;
        }
        let read = |chat: &str| serde_json::from_str::<Value>(chat);
        let (Ok(old), Ok(new)) = (read(old), read(&new)) else {
            return;
        };
        let items = |chat: &Value| chat["items"].as_array().cloned().unwrap_or_default();
        let newer = items(&new);
        let older = items(&old);
        for (at, old) in older.iter().enumerate() {
            let Some(new) = seat_of(&newer, &older, at).map(|at| &newer[at]) else {
                continue;
            };
            let seat = seat_of(&self.items, &older, at).or_else(|| {
                let own = self.items.get(at)?;
                (own["k"] == old["k"] && own["at"] == old["at"]).then_some(at)
            });
            if let Some(own) = seat.and_then(|at| self.items[at].as_object_mut()) {
                take_changes(own, old, new, &["un"]);
            }
        }
        let skip = [&OWN_KEYS[..], &[NOTES]].concat();
        take_changes(&mut self.rest, &old, &new, &skip);
        let notes = |chat: &Value| chat[NOTES].as_array().cloned().unwrap_or_default();
        let mut told = notes(&old);
        told.extend(
            self.rest
                .get(NOTES)
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default(),
        );
        let more = notes(&new).into_iter().filter(|note| !told.contains(note));
        let more: Vec<Value> = more.collect();
        if !more.is_empty() {
            let own = self.rest.entry(NOTES).or_insert_with(|| json!([]));
            own.as_array_mut()
                .into_iter()
                .for_each(|own| own.extend(more.clone()));
        }
    }

    fn take_saved(&mut self, saved: String, shelf: &Shelf) -> Result<(), String> {
        let old = self.saved.take().unwrap_or_default();
        let old: Value = serde_json::from_str(&old).unwrap_or_default();
        let had = old["items"].as_array().map_or(0, Vec::len);
        let new = Self::read(saved, shelf)?;
        let old_items = old["items"].as_array().map_or(&[][..], Vec::as_slice);
        let seats = talks::seats(old_items, &new.items);
        let unread = old_items.iter().zip(&seats);
        let unread = unread.filter(|(item, _)| item["un"] == true);
        let unread: Vec<usize> = unread.filter_map(|(_, seat)| *seat).collect();
        let was_unread = |at: usize| unread.contains(&at);
        let result = |item: &Value| (item["k"] == "thread").then(|| item["chat"].clone());
        let known: Vec<Value> = new.items.iter().filter_map(result).collect();
        let since = self.items.split_off(had.min(self.items.len()));
        self.items = new.items;
        self.items.extend(
            since
                .into_iter()
                .filter(|item| result(item).is_some_and(|chat| !known.contains(&chat))),
        );
        let rows = self.items.len();
        let seat = |at: usize| match seats.get(at) {
            Some(seat) => *seat,
            None => Some(at).filter(|at| *at < rows),
        };
        for (id, (first, last)) in std::mem::take(&mut self.shown) {
            let Some(to) = seat(last) else {
                self.queue.forget_unread(id);
                continue;
            };
            self.shown.insert(id, (to.saturating_sub(last - first), to));
            if self.queue.wait_of(id) == Some(Wait::Unread) {
                self.queue.edit(id, &said_of(&self.items[to]));
            }
        }
        self.marks = std::mem::take(&mut self.marks)
            .into_iter()
            .filter_map(|(at, mark)| Some((seat(at)?, mark)))
            .collect();
        for at in 0..rows {
            match (was_unread(at), self.items[at]["un"] == true) {
                (false, true) => self.leave_unread(at),
                (true, false) => self.forget_unread(at),
                _ => {}
            }
        }
        self.bot = new.bot;
        self.turns = new.turns;
        self.squeezed = new.squeezed;
        self.context = new.context;
        self.rest = new.rest;
        self.saved = new.saved;
        Ok(())
    }

    fn holds(&self, id: u64) -> bool {
        matches!(self.queue.wait_of(id), Some(Wait::Routing | Wait::Queued))
            || self.next.iter().any(|said| said.id == id)
    }

    fn held_rows(&self) -> Vec<bool> {
        let mut held = vec![false; self.items.len()];
        for (id, &(first, last)) in &self.shown {
            if self.holds(*id) {
                held.iter_mut()
                    .take(last + 1)
                    .skip(first)
                    .for_each(|row| *row = true);
            }
        }
        held
    }

    fn end(&self) -> usize {
        let held = self.held_rows();
        held.iter().filter(|held| !**held).count()
    }

    fn settle(&mut self) {
        let held = self.held_rows();
        let end = held.iter().filter(|held| !**held).count();
        if held.iter().skip(end).all(|held| *held) {
            return;
        }
        let rows = 0..self.items.len();
        let mut order: Vec<usize> = rows.collect();
        order.sort_by_key(|&at| held[at]);
        let mut seats = vec![0; order.len()];
        for (to, &from) in order.iter().enumerate() {
            seats[from] = to;
        }
        let items = &mut self.items;
        *items = order.iter().map(|&at| items[at].take()).collect();
        let seat = |at: usize| seats.get(at).copied().unwrap_or(at);
        for (first, last) in self.shown.values_mut() {
            (*first, *last) = (seat(*first), seat(*last));
        }
        self.marks = std::mem::take(&mut self.marks)
            .into_iter()
            .map(|(at, mark)| (seat(at), mark))
            .collect();
        for at in self.slots.values_mut().chain(self.placed.values_mut()) {
            *at = seat(*at);
        }
        for edit in &mut self.edits {
            edit.at = seat(edit.at);
        }
        let reacted = self.rest.get_mut(NOTES).and_then(Value::as_array_mut);
        for one in reacted.into_iter().flatten() {
            if let Some(at) = one["at"].as_u64() {
                one["at"] = seat(at as usize).into();
            }
        }
    }

    fn said_at(&self, at: usize) -> Option<u64> {
        let mut shown = self.shown.iter();
        shown.find(|(_, (_, last))| *last == at).map(|(id, _)| *id)
    }

    fn row_of(&self, id: u64) -> Option<usize> {
        self.shown.get(&id).map(|(_, last)| *last)
    }

    fn leave_unread(&mut self, at: usize) {
        let known = self.said_at(at);
        if known.is_some_and(|id| self.queue.wait_of(id).is_some()) {
            return;
        }
        let first = known.and_then(|id| self.shown.remove(&id));
        let first = first.map_or(at, |(first, _)| first);
        let said = said_of(&self.items[at]);
        let id = self.queue.restore_unread(&said, Message::default());
        self.shown.insert(id, (first, at));
    }

    fn forget_unread(&mut self, at: usize) {
        if let Some(id) = self.said_at(at) {
            self.queue.forget_unread(id);
        }
    }

    fn save(&mut self, id: &str, store: &dyn Keep) -> Result<(), String> {
        if self.items.is_empty() || (self.branch.is_some() && self.run.is_some()) {
            return Ok(());
        }
        if let Some(errand) = &self.errand {
            if errand.unlisted || (!errand.hooked && (!self.rests() || self.passed())) {
                return Ok(());
            }
        }
        self.settle();
        self.take_changes_elsewhere(id, store);
        let chat = self.json(id);
        let updated = now_ms();
        if let Some(of) = &self.thread {
            let said = |item: &&Value| matches!(item["k"].as_str(), Some("user" | "assistant"));
            let thread = ThreadInfo {
                id: id.to_owned(),
                of: of.clone(),
                bot: Some(self.bot.clone()),
                replies: self.items.iter().filter(said).count(),
                updated,
                failed: self.failure().is_some(),
            };
            let was = self.saved.as_deref();
            self.saved = Some(store.save(id, was, &chat, Listed::Thread(thread))?);
            return Ok(());
        }
        let mut last = self.items.iter().rev();
        let last = last.find(|item| item["k"] == "assistant" && item["aside"].is_null());
        let rest = ["model", "elapsed"].into_iter().filter_map(|key| {
            let value = last?.get(key)?;
            Some((key.to_owned(), value.clone()))
        });
        let row = chats::Row {
            rest: rest.collect(),
            id: id.to_owned(),
            title: match &self.errand {
                Some(errand) if !errand.hooked => errand.title.clone(),
                _ => chats::title(&self.items),
            },
            comment: self.errand.as_ref().and_then(|errand| errand.task.clone()),
            bot: Some(self.bot.clone()),
            updated,
            preview: chats::preview(self.items.iter()),
            ..chats::Row::default()
        };
        let was = self.saved.as_deref();
        self.saved = Some(store.save(id, was, &chat, Listed::Row(row))?);
        Ok(())
    }

    fn keep(&mut self, id: &str, store: &dyn Keep) {
        if let Err(why) = self.save(id, store) {
            let why = say!("会話を保存できませんでした: {why}", why);
            self.fail(&why);
        }
    }

    fn fail(&mut self, why: &str) {
        let why = brief(why);
        let last = self.items.get(self.began..).and_then(<[Value]>::last);
        if !last.is_some_and(|item| item["k"] == "error" && item["t"] == why) {
            self.items.push(json!({"k": "error", "t": why}));
        }
    }

    fn failure(&self) -> Option<&str> {
        let ends = |item: &&Value| {
            matches!(item["k"].as_str(), Some("error" | "assistant")) && item["aside"].is_null()
        };
        let last = self.items.iter().rev().find(ends)?;
        (last["k"] == "error").then(|| last["t"].as_str().unwrap_or_default())
    }

    fn passed(&self) -> bool {
        let mut last = self.items.iter().rev();
        let last = last.find(|item| item["k"] == "assistant");
        self.errand.as_ref().is_some_and(|errand| errand.may_pass)
            && self.failure().is_none()
            && last.is_some_and(|item| not_for_me(item["t"].as_str().unwrap_or_default()))
    }

    fn settled(&self) -> bool {
        self.run.is_none()
            && self.ask.is_none()
            && self.asides == 0
            && self.next.is_empty()
            && self.queue.waits() == 0
            && self.queue.running().next().is_none()
    }

    fn doing(&self) -> Bot {
        match &self.run {
            None => Bot::Idle,
            Some(run) if run.stopping => Bot::Idle,
            Some(run) if run.awaiting => Bot::AwaitingAgents,
            Some(_) => Bot::Thinking,
        }
    }

    fn show(&mut self, said: &Said<Message>) {
        if self.shown.contains_key(&said.id) {
            return;
        }
        let first = self.items.len();
        let message = &said.body;
        if !message.refs.is_empty() {
            self.items.push(json!({"k": "refs", "refs": message.refs}));
        }
        if !message.files.is_empty() {
            let files: Vec<Value> = message
                .files
                .iter()
                .map(|file| {
                    let mut shown = file.to_json();
                    shown["image"] = file.is_image().into();
                    shown
                })
                .collect();
            self.items.push(json!({"k": "files", "f": files}));
        }
        let errand = message.errand.as_ref();
        if let Some(shown) = errand.and_then(|errand| errand.shown.as_ref()) {
            self.items.push(json!({"k": "notice", "t": shown}));
        } else if !said.text.is_empty() {
            let mut item = json!({"k": "user", "t": said.text});
            if let Some(asked) = errand.and_then(|errand| errand.asked.as_ref()) {
                item["from"] = asked.name.as_str().into();
            }
            self.items.push(item);
        }
        let last = self.items.len() - 1;
        self.items[first]["at"] = now_ms().into();
        self.shown.insert(said.id, (first, last));
        if let Some(mark) = &message.mark {
            self.marks.insert(last, mark.clone());
        }
    }

    fn redirect(&mut self) {
        let Some(run) = self.run.as_mut().filter(|run| !run.stopping) else {
            return;
        };
        run.redirected = true;
        self.halt();
        self.notes.push(route::REDIRECT_NOTE.to_owned());
    }

    fn cease(&mut self) {
        if let Some(run) = &mut self.run {
            run.redirected = false;
        }
        self.halt();
    }

    fn halt(&mut self) {
        let Some(run) = self.run.as_mut().filter(|run| !run.stopping) else {
            return;
        };
        run.stopping = true;
        run.stop.ring();
        self.close_own_ask();
        for edit in std::mem::take(&mut self.edits) {
            self.notes.push(format!(
                "ユーザーが、前に送った発言「{}」を「{}」に書き直しました。",
                chats::clip(&edit.old, MAX_EDIT_OLD_CHARS),
                edit.new
            ));
        }
    }

    fn close_own_ask(&mut self) {
        self.ask.take_if(|ask| ask.by.is_none());
    }

    fn unsay(&mut self, id: u64, text: &str) {
        let Some((first, last)) = self.shown.remove(&id) else {
            return;
        };
        let what = match text.is_empty() {
            true => said_of(&self.items[last]),
            false => text.to_owned(),
        };
        for item in &mut self.items[first..last] {
            *item = match item["k"] == "files" {
                true => json!({"k": "files", "f": []}),
                false => json!({"k": "refs", "refs": []}),
            };
        }
        let what = chats::clip(&what, MAX_CANCELLED_CHARS);
        self.items[last] =
            json!({"k": "notice", "t": say!("「{what}」をキャンセルしました", what)});
        self.marks.remove(&last);
    }

    fn hears_later(&mut self) -> Vec<String> {
        let mut notes = std::mem::take(&mut self.notes);
        notes.extend(self.queue.take_notes());
        let reacted = self.rest.remove(NOTES).unwrap_or_default();
        for one in reacted.as_array().into_iter().flatten() {
            let at = one["at"].as_u64().unwrap_or(u64::MAX) as usize;
            if let Some((reply, emoji)) = self.items.get(at).zip(one["emoji"].as_str()) {
                let reply = reply["t"].as_str().unwrap_or_default();
                notes.push(reactions::note(reply, emoji));
            }
        }
        for item in &mut self.items {
            if item["k"] == "thread" && item["told"] != true {
                item["told"] = true.into();
                notes.push(result_note(item));
            }
        }
        notes.extend(self.thread_note.take());
        notes
    }
}

fn end_jobs(item: &mut Value, why: &str, ended: Option<i64>) {
    if item["k"] != "agents" {
        return;
    }
    for job in item["jobs"].as_array_mut().into_iter().flatten() {
        if !matches!(job["s"].as_str(), Some("waiting" | "running")) {
            continue;
        }
        job["s"] = "failed".into();
        job["d"] = why.into();
        if job["span"][0].is_i64() && ended.is_some() {
            job["span"][1] = ended.into();
        }
    }
}

fn said_of(item: &Value) -> String {
    let names = item["f"].as_array().into_iter().flatten();
    let names: Vec<&str> = names.filter_map(|file| file["name"].as_str()).collect();
    match item["t"].as_str() {
        Some(text) => text.to_owned(),
        None => names.join("、"),
    }
}

fn result_note(item: &Value) -> String {
    let text = |key: &str| item[key].as_str().unwrap_or_default();
    let title = text("t");
    match item["e"].as_str() {
        Some(error) => format!(
            "並列の別の会話「{title}」が失敗しました: {}",
            chats::clip(error, MAX_RESULT_NOTE_CHARS)
        ),
        None => format!(
            "並列の別の会話「{title}」が終わりました。ユーザーは結果をこの会話で見ています。結果:\n{}",
            chats::clip(text("reply"), MAX_RESULT_NOTE_CHARS)
        ),
    }
}

fn thread_note(items: &[Value], at: usize) -> String {
    let said = |item: &Value| {
        let user = item["k"] == "user";
        (user || item["k"] == "assistant")
            .then(|| (user, item["t"].as_str().unwrap_or_default().to_owned()))
    };
    let before: Vec<_> = items.iter().take(at).filter_map(said).collect();
    tools::thread_note(&before, items.get(at).and_then(said))
}

impl Inner {
    fn number(&self) -> u64 {
        self.next.fetch_add(1, Ordering::Relaxed) + 1
    }

    fn touched(&self, room: &mut Room) {
        self.wrote(room);
        room.drawn = room.version;
    }

    fn wrote(&self, room: &mut Room) {
        room.settle();
        room.version = self.number();
        self.wake.notify_all();
    }

    fn told(&self, rooms: MutexGuard<'_, All>, chat: &str) {
        self.told_both(rooms, [chat, chat]);
    }

    fn told_both(&self, rooms: MutexGuard<'_, All>, [chat, origin]: [&str; 2]) {
        let mut versions = vec![(chat, rooms.get(chat).map(|room| room.version))];
        if chat != origin {
            versions.push((origin, rooms.get(origin).map(|room| room.version)));
        }
        self.telling.fetch_add(1, Ordering::SeqCst);
        drop(rooms);
        for (id, version) in versions {
            if let Some(version) = version {
                self.host.changed(id, version);
            }
        }
        self.telling.fetch_sub(1, Ordering::SeqCst);
    }

    fn room<'a>(
        &self,
        rooms: &'a mut All,
        chat: &str,
        bot: Option<&str>,
    ) -> Result<&'a mut Room, String> {
        if rooms.get(chat).is_none_or(Room::settled) {
            let saved = self.store.chat(chat)?;
            let changed = |room: &Room| room.saved != saved;
            if rooms.get(chat).is_none_or(changed) {
                let mut room = match (saved, bot) {
                    (Some(saved), _) => match rooms.remove(chat) {
                        Some(mut room) => {
                            if let Err(why) = room.take_saved(saved, &self.shelf) {
                                rooms.insert(chat.to_owned(), room);
                                return Err(why);
                            }
                            room
                        }
                        None => Room::read(saved, &self.shelf)?,
                    },
                    (None, Some(bot)) => Room::new(bot),
                    (None, None) => {
                        rooms.remove(chat);
                        return Err(tell(NO_CHAT).into());
                    }
                };
                let threads = self.store.threads()?;
                let own = threads.into_iter().find(|thread| thread.id == chat);
                room.thread = own.map(|thread| thread.of);
                room.version = self.number();
                room.drawn = room.version;
                rooms.insert(chat.to_owned(), room);
            }
        }
        rooms.get_mut(chat).ok_or_else(|| tell(NO_CHAT).into())
    }

    fn start(self: &Arc<Self>, room: &mut Room, chat: &str, lead: Lead) {
        let stop = Arc::new(Stop::default());
        let serial = self.number();
        room.run = Some(Run {
            serial,
            stop: stop.clone(),
            since: room.carried.take().unwrap_or_else(now_ms),
            stopping: false,
            redirected: false,
            awaiting: false,
            behind: None,
        });
        room.workspace.clone_from(&lead.message.workspace);
        room.place.clone_from(&lead.message.place);
        room.began = room.items.len();
        room.keep(chat, &*self.store);
        self.touched(room);
        let (inner, chat) = (self.clone(), chat.to_owned());
        std::thread::spawn(move || drive::run(&inner, &chat, serial, stop, lead));
    }

    fn start_said(self: &Arc<Self>, room: &mut Room, chat: &str, said: Said<Message>) {
        room.show(&said);
        room.settle();
        let row = room.row_of(said.id);
        let mut message = said.body;
        message.row = row;
        message.text = said.text;
        let after = String::new();
        self.start(room, chat, Lead { message, after });
    }

    fn start_next(self: &Arc<Self>, room: &mut Room, chat: &str) -> bool {
        if room.run.is_some() {
            return false;
        }
        if room.next.is_empty() && !room.edits.is_empty() {
            let edit = room.edits.remove(0);
            let message = Message {
                text: edit.new,
                row: Some(edit.at),
                place: edit.place,
                workspace: room.workspace.clone(),
                ..Message::default()
            };
            let after = tools::rewritten_note(&edit.old);
            self.start(room, chat, Lead { message, after });
            return true;
        }
        let Some(said) = room.next.pop_front().or_else(|| room.queue.take_first()) else {
            return false;
        };
        self.start_said(room, chat, said);
        true
    }

    fn shift(self: &Arc<Self>, rooms: &mut All, chat: &str, shift: Shift) -> Option<String> {
        match shift {
            Shift::Kept => None,
            Shift::Start(id) => {
                let origin = rooms.get_mut(chat)?;
                let said = origin.queue.parallel(id)?.clone();
                let own = new_id();
                let mut branch = Room::new(&origin.bot);
                branch.rest = origin.rest.clone();
                branch.rest.remove(NOTES);
                branch.thread = origin
                    .shown
                    .get(&id)
                    .filter(|_| origin.thread.is_none())
                    .map(|(_, at)| ThreadOf::new(chat, *at).seated_in(&origin.items));
                branch.branch = Some((chat.to_owned(), id));
                origin.branches.insert(id, own.clone());
                let said = branch.queue.renumber(said);
                self.start_said(&mut branch, &own, said);
                rooms.insert(own, branch);
                None
            }
            Shift::Aside(id) => {
                let room = rooms.get_mut(chat)?;
                let said = room.queue.take_aside(id)?;
                self.aside(room, chat, said);
                None
            }
            Shift::Redirect(id) => {
                let room = rooms.get_mut(chat)?;
                room.run.as_ref().filter(|run| !run.stopping)?;
                let said = room.queue.cancel(id)?;
                room.next.push_front(said);
                room.redirect();
                Some(chat.to_owned())
            }
            Shift::Back(id) => {
                let own = rooms.get_mut(chat)?.branches.remove(&id)?;
                rooms.remove(&own)?.halt();
                Some(own)
            }
        }
    }

    fn aside(self: &Arc<Self>, room: &mut Room, chat: &str, said: Said<Message>) {
        room.asides += 1;
        let row = room.row_of(said.id);
        if let Some(item) = row.and_then(|at| room.items.get_mut(at)) {
            item["aside"] = true.into();
        }
        let question = route::aside_question(&room.items, now_ms(), &said.text);
        let (inner, chat, bot) = (self.clone(), chat.to_owned(), room.bot.clone());
        std::thread::spawn(move || {
            let answer = drive::consult(&inner, &chat, &bot, route::ASIDE_PROMPT, question);
            inner.answered_aside(&chat, &said.text, answer);
        });
    }

    fn answered_aside(&self, chat: &str, asked: &str, answer: Result<(String, String), String>) {
        let mut rooms = open(&self.rooms);
        let Some(room) = rooms.get_mut(chat) else {
            return;
        };
        room.asides = room.asides.saturating_sub(1);
        match answer {
            Ok((answer, model)) => {
                room.notes.push(route::aside_note(asked, &answer));
                room.items.push(json!({
                    "k": "assistant", "t": answer, "at": now_ms(), "model": model,
                    "aside": true,
                }));
            }
            Err(why) => room
                .items
                .push(json!({"k": "error", "t": brief(&why), "aside": true})),
        }
        if room.run.is_none() {
            room.keep(chat, &*self.store);
        }
        self.touched(room);
        self.told(rooms, chat);
    }

    fn route(self: &Arc<Self>, room: &Room, chat: &str, id: u64) {
        let waits: Vec<usize> = room
            .shown
            .iter()
            .filter(|(said, _)| room.queue.wait_of(**said).is_some())
            .map(|(_, (_, last))| *last)
            .collect();
        let recent: Vec<queue::Line> = room
            .items
            .iter()
            .enumerate()
            .filter(|(at, _)| !waits.contains(at))
            .filter_map(|(_, item)| {
                let text = item["t"].as_str().unwrap_or_default();
                match item["k"].as_str() {
                    Some("user") => Some(queue::Line::User(text)),
                    Some("assistant") => Some(queue::Line::Bot(text)),
                    _ => None,
                }
            })
            .collect();
        let Some(question) = room.queue.question(id, &recent) else {
            return;
        };
        let (inner, chat, bot) = (self.clone(), chat.to_owned(), room.bot.clone());
        std::thread::spawn(move || {
            let (told, hears) = channel();
            let (asker, asked) = (inner.clone(), chat.clone());
            std::thread::spawn(move || {
                let _gone = told.send(drive::coordinate(&asker, &asked, &bot, question));
            });
            let heard = match hears.recv_timeout(inner.host.route_hold()) {
                Err(RecvTimeoutError::Timeout) => {
                    inner.release(&chat, id);
                    hears.recv().ok()
                }
                heard => heard.ok(),
            };
            let route = heard.unwrap_or_else(|| Err(tell(drive::BROKEN).into()));
            inner.routed(&chat, id, route);
        });
    }

    fn release(self: &Arc<Self>, chat: &str, id: u64) {
        let mut rooms = open(&self.rooms);
        let Some(room) = rooms.get_mut(chat) else {
            return;
        };
        let shift = room.queue.release(id);
        self.settle(rooms, chat, shift, None);
    }

    fn routed(self: &Arc<Self>, chat: &str, id: u64, route: Result<Route, String>) {
        let mut rooms = open(&self.rooms);
        let Some(room) = rooms.get_mut(chat) else {
            return;
        };
        let (shift, why) = room.queue.routed(id, route);
        self.settle(rooms, chat, shift, why);
    }

    fn settle(
        self: &Arc<Self>,
        mut rooms: MutexGuard<'_, All>,
        chat: &str,
        shift: Shift,
        why: Option<String>,
    ) {
        let gone = self.shift(&mut rooms, chat, shift);
        if let Some(room) = rooms.get_mut(chat) {
            self.start_next(room, chat);
            self.touched(room);
        }
        if let Some(gone) = gone {
            self.host.halted(&gone);
        }
        self.told(rooms, chat);
        if let Some(why) = why {
            self.host.warn(chat, &why);
        }
    }
}

impl Rooms {
    pub fn new(store: Arc<dyn Keep>, shelf: Shelf, host: Arc<dyn Host>) -> Self {
        Self(Arc::new(Inner {
            rooms: Mutex::default(),
            askers: Mutex::default(),
            wake: Condvar::new(),
            store,
            shelf,
            host,
            next: AtomicU64::new(0),
            telling: AtomicUsize::new(0),
        }))
    }

    pub fn weak(&self) -> WeakRooms {
        WeakRooms(Arc::downgrade(&self.0))
    }

    pub fn say(
        &self,
        chat: &str,
        bot: &str,
        message: Message,
        thread: Option<ThreadOf>,
    ) -> Result<Sent, String> {
        let message = whole(message)?;
        let mut rooms = open(&self.0.rooms);
        if let Some(of) = thread {
            if self.0.room(&mut rooms, chat, Some(bot))?.items.is_empty() {
                let origin = self.0.room(&mut rooms, &of.chat, None)?;
                let of = of.seated_in(&origin.items);
                let note = thread_note(&origin.items, of.at);
                let room = self.0.room(&mut rooms, chat, Some(bot))?;
                room.thread = Some(of);
                room.thread_note = Some(note);
            }
        }
        self.0.room(&mut rooms, chat, Some(bot))?;
        self.send(rooms, chat, message)
    }

    pub fn steer(&self, chat: &str, message: Message, now: bool) -> Result<Sent, String> {
        let message = whole(message)?;
        let mut rooms = open(&self.0.rooms);
        let room = self.0.room(&mut rooms, chat, None)?;
        if room.run.is_none() {
            return Ok(SentAs::Idle.with(None));
        }
        let stops = message.files.is_empty() && crate::route::is_stop(&message.text);
        if !now || stops || room.doing() == Bot::Idle {
            return self.send(rooms, chat, message);
        }
        let text = message.text.clone();
        let said = room.queue.interrupt_with_new(&text, message);
        let id = said.id;
        room.next.push_back(said);
        room.redirect();
        self.0.host.halted(chat);
        self.0.touched(room);
        self.0.told(rooms, chat);
        Ok(SentAs::Started.with(Some(id)))
    }

    fn send(
        &self,
        mut rooms: MutexGuard<'_, All>,
        chat: &str,
        message: Message,
    ) -> Result<Sent, String> {
        let room = rooms.get_mut(chat).ok_or(tell(NO_CHAT))?;
        room.queue.set_splits(self.0.host.splits(chat, &room.bot));
        room.queue.set_routes(self.0.host.routes(chat, &room.bot));
        room.queue.set_asides(message.errand.is_none());
        if let Some(errand) = &message.errand {
            room.errand = Some(errand.clone());
            if let Some(asked) = &errand.asked {
                self.asks_on(chat, asked.chat.as_deref());
            }
        }
        let (text, has_files) = (message.text.clone(), !message.files.is_empty());
        let doing = room.doing();
        let mut gone = None;
        let sent = match room.queue.send(&text, message.clone(), has_files, doing) {
            queue::Sent::Start(said) => {
                let id = said.id;
                if room.run.is_some() || !room.next.is_empty() {
                    room.next.push_back(said);
                } else {
                    self.0.start_said(room, chat, said);
                }
                SentAs::Started.with(Some(id))
            }
            queue::Sent::Stopped => {
                let item = json!({"k": "user", "t": text, "at": now_ms()});
                room.items.push(item);
                if let Some(mark) = message.mark {
                    room.marks.insert(room.items.len() - 1, mark);
                }
                room.cease();
                if room.queue.is_routing() {
                    room.queue.release_all();
                    room.queue.leave_unread();
                    self.0.host.drop_routes(chat);
                }
                gone = Some(chat.to_owned());
                SentAs::Stopped.with(None)
            }
            queue::Sent::Moved(shift) => {
                gone = self.0.shift(&mut rooms, chat, shift);
                SentAs::Moved.with(None)
            }
            queue::Sent::Aside(said) => {
                let id = said.id;
                room.show(&said);
                self.0.aside(room, chat, said);
                room.keep(chat, &*self.0.store);
                SentAs::Routing.with(Some(id))
            }
            queue::Sent::Routing(id) => {
                let body = message;
                room.show(&Said { id, text, body });
                self.0.route(room, chat, id);
                room.keep(chat, &*self.0.store);
                SentAs::Routing.with(Some(id))
            }
            queue::Sent::Queued(id) => {
                let body = message;
                room.show(&Said { id, text, body });
                room.keep(chat, &*self.0.store);
                SentAs::Queued.with(Some(id))
            }
        };
        if let Some(room) = rooms.get_mut(chat) {
            self.0.touched(room);
        }
        if let Some(gone) = gone {
            self.0.host.halted(&gone);
        }
        self.0.told(rooms, chat);
        Ok(sent)
    }

    pub fn waiting(&self, chat: &str, id: u64, act: WaitingAct) -> Result<(), String> {
        let mut rooms = open(&self.0.rooms);
        let room = self.0.room(&mut rooms, chat, None)?;
        match act {
            WaitingAct::Now => {
                let said = room.queue.interrupt_with(id).ok_or(tell(ALREADY_SENT))?;
                room.next.push_front(said);
                room.redirect();
                self.0.host.halted(chat);
                self.0.start_next(room, chat);
            }
            WaitingAct::Cancel => {
                let said = room.queue.cancel(id).ok_or(tell(ALREADY_SENT))?;
                room.unsay(id, &said.text);
                room.keep(chat, &*self.0.store);
            }
            WaitingAct::Parallel => {
                let shift = room.queue.to_parallel(id).ok_or(tell(ALREADY_SENT))?;
                self.0.shift(&mut rooms, chat, shift);
            }
            WaitingAct::Back => {
                let shift = room.queue.to_queued(id).ok_or(tell(ALREADY_SENT))?;
                if let Some(gone) = self.0.shift(&mut rooms, chat, shift) {
                    self.0.host.halted(&gone);
                }
                if let Some(room) = rooms.get_mut(chat) {
                    self.0.start_next(room, chat);
                }
            }
        }
        if let Some(room) = rooms.get_mut(chat) {
            self.0.touched(room);
        }
        self.0.told(rooms, chat);
        Ok(())
    }

    pub fn stop(&self, chat: &str) {
        let mut rooms = open(&self.0.rooms);
        let Some(room) = rooms.get_mut(chat) else {
            return;
        };
        let doing = room.doing();
        let routing = room.queue.is_routing();
        room.queue.release_all();
        room.queue.stop(doing);
        for said in std::mem::take(&mut room.next) {
            room.show(&said);
            room.queue.put_unread(said);
        }
        room.cease();
        self.0.host.halted(chat);
        if routing {
            self.0.host.drop_routes(chat);
        }
        if room.run.is_none() {
            room.keep(chat, &*self.0.store);
        }
        self.0.touched(room);
        self.0.told(rooms, chat);
    }

    pub fn decide(&self, chat: &str, ask: u64, answer: Decision) -> Result<(), String> {
        let mut rooms = open(&self.0.rooms);
        self.0.room(&mut rooms, chat, None)?;
        let asks = |(id, room): &(&String, &Room)| {
            let asked = room.ask.as_ref();
            let asked = asked.filter(|asked| asked.id == ask && asked.answer.is_none());
            asked.is_some_and(|asked| *id == chat || asked.by.as_deref() == Some(chat))
        };
        let shown_in = rooms.iter().find(asks).map(|(id, _)| id.clone());
        let shown_in = shown_in.ok_or(tell(ASK_OVER))?;
        if let Some(room) = rooms.get_mut(&shown_in) {
            if let Some(asked) = &mut room.ask {
                asked.answer = Some(answer);
            }
            self.0.touched(room);
        }
        self.0.told(rooms, &shown_in);
        Ok(())
    }

    pub fn confirm(
        &self,
        chat: &str,
        by: &str,
        (tool, text, pc): (&str, &str, Option<&str>),
        once: bool,
        going: &dyn Fn() -> bool,
    ) -> bool {
        let question = drive::Question {
            shown_in: chat,
            by: Some(by),
            tool,
            text,
            pc,
            once,
        };
        self.0.asked(&question, &|_| going())
    }

    pub fn asks_on(&self, chat: &str, asker: Option<&str>) {
        let mut askers = open(&self.0.askers);
        let Some(asker) = asker else {
            askers.remove(chat);
            return;
        };
        if askers.get(asker).is_some_and(|before| before == chat) {
            askers.remove(asker);
        }
        askers.insert(chat.to_owned(), asker.to_owned());
    }

    pub fn asking(&self, chat: &str) -> Option<Pending> {
        let rooms = open(&self.0.rooms);
        let own = rooms.get(chat).and_then(shown::pending);
        own.or_else(|| {
            let asks = |room: &&Room| {
                let asked = room.ask.as_ref();
                asked.is_some_and(|asked| asked.by.as_deref() == Some(chat))
            };
            rooms.values().find(asks).and_then(shown::pending)
        })
    }

    pub fn show_row(&self, chat: &str, row: &str, item: Value) {
        let mut rooms = open(&self.0.rooms);
        let Some(room) = rooms.get_mut(chat).filter(|room| {
            let run = room.run.as_ref();
            run.is_some_and(|run| !run.stopping)
        }) else {
            return;
        };
        let at = room.placed.get(row).copied();
        match at.and_then(|at| room.items.get_mut(at)) {
            Some(shown) => *shown = item,
            None => {
                room.placed.insert(row.to_owned(), room.items.len());
                room.items.push(item);
            }
        }
        self.0.touched(room);
        self.0.told(rooms, chat);
    }

    pub fn rests(&self, chat: &str) -> bool {
        let rooms = open(&self.0.rooms);
        rooms
            .get(chat)
            .is_none_or(|room| room.rests() && room.asides == 0)
    }

    pub fn branch(&self, chat: &str, at: usize) -> Option<String> {
        let rooms = open(&self.0.rooms);
        let room = rooms.get(chat)?;
        let said = room.shown.iter().find(|(_, (_, last))| *last == at)?.0;
        room.branches.get(said).cloned()
    }

    pub fn tell(&self, chat: &str) {
        let mut rooms = open(&self.0.rooms);
        if let Some(room) = rooms.get_mut(chat) {
            self.0.touched(room);
            self.0.told(rooms, chat);
        }
    }

    pub fn react(&self, chat: &str, at: usize, emoji: &str) -> Result<(), String> {
        if !reactions::is_reaction(emoji) {
            return Err(reactions::unknown(emoji));
        }
        let mut rooms = open(&self.0.rooms);
        let room = self.0.room(&mut rooms, chat, None)?;
        let item = room.items.get_mut(at).ok_or(tell(CHANGED))?;
        let reply = item["k"] == "assistant";
        if !reply && item["k"] != "user" {
            return Err(tell(CHANGED).into());
        }
        let added = chats::with_reactions(item, |list| chats::toggle_reaction(list, emoji));
        if reply {
            let note = json!({"at": at, "emoji": emoji});
            let notes = room.rest.entry(NOTES).or_insert_with(|| json!([]));
            if let Some(notes) = notes.as_array_mut() {
                notes.retain(|one| *one != note);
                if added {
                    notes.push(note);
                }
            }
        }
        room.keep(chat, &*self.0.store);
        self.0.touched(room);
        self.0.told(rooms, chat);
        Ok(())
    }

    pub fn answer_reactions(&self, chat: &str, place: &str) -> Result<bool, String> {
        let mut rooms = open(&self.0.rooms);
        let room = self.0.room(&mut rooms, chat, None)?;
        let notes = room.rest.get(NOTES).and_then(Value::as_array);
        if room.run.is_some() || notes.is_none_or(Vec::is_empty) {
            return Ok(false);
        }
        let message = Message {
            text: reactions::TURN.into(),
            place: place.to_owned(),
            workspace: room.workspace.clone(),
            ..Message::default()
        };
        let after = String::new();
        self.0.start(room, chat, Lead { message, after });
        self.0.told(rooms, chat);
        Ok(true)
    }

    pub fn edit(&self, chat: &str, at: usize, text: &str) -> Result<(), String> {
        self.rewrite(chat, |_| Some(at), text)
    }

    pub fn edit_said(&self, chat: &str, id: u64, text: &str) -> Result<(), String> {
        self.rewrite(chat, |room| room.row_of(id), text)
    }

    fn rewrite(
        &self,
        chat: &str,
        row: impl FnOnce(&Room) -> Option<usize>,
        text: &str,
    ) -> Result<(), String> {
        let mut rooms = open(&self.0.rooms);
        let room = self.0.room(&mut rooms, chat, None)?;
        let at = row(room).ok_or(tell(CHANGED))?;
        let item = room.items.get_mut(at).ok_or(tell(CHANGED))?;
        if item["k"] != "user" || item["from"].is_string() {
            return Err(tell(CHANGED).into());
        }
        let old = item["t"].as_str().unwrap_or_default().to_owned();
        let Some(text) = chats::rewritten(&old, text) else {
            return Ok(());
        };
        let said = room.shown.iter().find(|(_, (_, last))| *last == at);
        let said = said.map(|(id, _)| *id);
        let waits = said.and_then(|id| room.queue.wait_of(id));
        if matches!(waits, Some(Wait::Parallel { .. })) {
            return Err(tell(ALREADY_SENT).into());
        }
        item["t"] = text.into();
        item["ed"] = true.into();
        let ahead = room.next.iter_mut().find(|one| Some(one.id) == said);
        if let Some(ahead) = ahead {
            text.clone_into(&mut ahead.text);
        } else if !said.is_some_and(|id| room.queue.edit(id, text)) {
            let before = room.edits.iter().position(|edit| edit.at == at);
            let old = before.map_or(old, |first| room.edits.remove(first).old);
            if old != text {
                room.edits.push(Edit {
                    at,
                    old,
                    new: text.to_owned(),
                    place: room.place.clone(),
                });
            }
        }
        room.keep(chat, &*self.0.store);
        self.0.start_next(room, chat);
        self.0.touched(room);
        self.0.told(rooms, chat);
        Ok(())
    }

    pub fn again(&self, chat: &str) -> Result<(), String> {
        let mut rooms = open(&self.0.rooms);
        let room = self.0.room(&mut rooms, chat, None)?;
        if room.run.is_some() || !room.next.is_empty() {
            return Ok(());
        }
        let ended = room.items.iter().rfind(|item| item["aside"].is_null());
        let ended = ended.map(|item| item["k"].as_str());
        let asked = room
            .items
            .iter()
            .rposition(|item| item["k"] == "user" && item["aside"].is_null());
        let (Some(Some("error" | "notice")), Some(at)) = (ended, asked) else {
            return Err(tell(CHANGED).into());
        };
        let message = Message {
            text: said_of(&room.items[at]),
            row: Some(at),
            place: room.place.clone(),
            workspace: room.workspace.clone(),
            ..Message::default()
        };
        let after = tools::AGAIN_NOTE.to_owned();
        self.0.start(room, chat, Lead { message, after });
        self.0.touched(room);
        self.0.told(rooms, chat);
        Ok(())
    }

    pub fn delete_chat_only(&self, chat: &str) -> Result<(), String> {
        let mut rooms = open(&self.0.rooms);
        let ids = self.delete_saved(chat)?;
        for room in rooms.values_mut() {
            let gone = |of: &mut ThreadOf| ids.contains(&of.chat);
            if room.thread.take_if(gone).is_some() {
                self.0.touched(room);
            }
        }
        self.end_rooms(&mut rooms, ids);
        Ok(())
    }

    pub fn delete_chat(&self, chat: &str) -> Result<(), String> {
        let mut rooms = open(&self.0.rooms);
        let mut ids = self.delete_saved(chat)?;
        let mut at = 0;
        while let Some(gone) = ids.get(at).cloned() {
            let branches = rooms.iter().filter(|(id, room)| {
                let branch = room.branch.as_ref();
                branch.is_some_and(|(origin, _)| *origin == gone) && !ids.contains(id)
            });
            let branches: Vec<String> = branches.map(|(id, _)| id.clone()).collect();
            ids.extend(branches);
            at += 1;
        }
        self.end_rooms(&mut rooms, ids);
        Ok(())
    }

    fn delete_saved(&self, chat: &str) -> Result<Vec<String>, String> {
        let gone = self.0.store.delete(chat)?;
        let mut ids: Vec<String> = gone.into_iter().map(|thread| thread.id).collect();
        ids.push(chat.to_owned());
        Ok(ids)
    }

    fn end_rooms(&self, rooms: &mut All, mut ids: Vec<String>) {
        ids.retain(|id| match rooms.remove(id) {
            Some(mut room) => {
                room.halt();
                true
            }
            None => false,
        });
        for id in ids {
            self.0.host.halted(&id);
        }
        self.0.wake.notify_all();
    }

    pub fn leave(&self, chat: &str) {
        let mut rooms = open(&self.0.rooms);
        let Some(mut room) = rooms.remove(chat) else {
            return;
        };
        if room.run.is_some() {
            room.halt();
            self.0.host.halted(chat);
        }
        self.0.wake.notify_all();
    }

    pub fn reread(&self, chat: &str) -> Result<(), String> {
        let mut rooms = open(&self.0.rooms);
        let Some(room) = rooms.get_mut(chat) else {
            return Ok(());
        };
        if room.settled() || !room.rests() {
            return Ok(());
        }
        let Some(saved) = self.0.store.chat(chat)? else {
            return Ok(());
        };
        if room.saved.as_ref() == Some(&saved) {
            return Ok(());
        }
        room.take_saved(saved, &self.0.shelf)?;
        room.keep(chat, &*self.0.store);
        self.0.touched(room);
        self.0.told(rooms, chat);
        Ok(())
    }

    pub fn poke(&self) {
        let _rooms = open(&self.0.rooms);
        self.0.wake.notify_all();
    }

    pub fn running(&self) -> Vec<String> {
        let rooms = open(&self.0.rooms);
        let running = rooms.iter().filter(|(_, room)| room.run.is_some());
        running.map(|(id, _)| id.clone()).collect()
    }

    pub fn items(&self, chat: &str) -> Result<Vec<Value>, String> {
        let mut rooms = open(&self.0.rooms);
        Ok(self.0.room(&mut rooms, chat, None)?.items.clone())
    }

    pub fn state(&self, chat: &str) -> Result<ChatState, String> {
        let mut rooms = open(&self.0.rooms);
        Ok(shown::state(self.0.room(&mut rooms, chat, None)?, chat))
    }

    pub fn watch(
        &self,
        chat: &str,
        after: Option<u64>,
        wait: Duration,
    ) -> Result<Option<ChatState>, String> {
        let until = Instant::now() + wait;
        let mut rooms = open(&self.0.rooms);
        loop {
            let room = self.0.room(&mut rooms, chat, None)?;
            if after.is_none_or(|after| room.version > after) {
                return Ok(Some(shown::state(room, chat)));
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(None);
            }
            let woken = self.0.wake.wait_timeout(rooms, left);
            rooms = woken.unwrap_or_else(PoisonError::into_inner).0;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Decision {
    Allow,
    Always,
    Deny,
}

fn whole(mut message: Message) -> Result<Message, String> {
    message.text = message.text.trim().to_owned();
    match message.text.is_empty() && message.files.is_empty() && message.refs.is_empty() {
        true => Err(tell(EMPTY).into()),
        false => Ok(message),
    }
}

#[cfg(test)]
mod tests;
