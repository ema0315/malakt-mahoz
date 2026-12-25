use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use malakt_ai::api::{definitions, Group, ToolDef};
use malakt_ai::compact::POOL_TOOL;
use malakt_ai::files::Shelf;
use malakt_ai::shell::Shell;
use malakt_ai::talk::{
    ChatStream, Coordinator, Decision, Host, Message, Rooms, Service, Setup, Start, Tools,
    WaitState, COMPACT,
};
use malakt_ai::usage::{self, Tokens};
use malakt_ai::wire::Media;
use malakt_ai::{permit, toolbox, tools, Provider, ToolCall};
use malakt_core::actor::Actor;
use malakt_core::bots::AiBot;
use malakt_core::chats;
use malakt_core::folders::{self, Home};
use malakt_core::pulse::Begun;
use malakt_core::{home, Store};
use serde_json::{json, Value};

use crate::app::Msg;
use crate::seat::Seat;

#[derive(Clone, PartialEq)]
pub enum State {
    Idle,
    Thinking,
    Asking(String),
    Failed(String),
}

pub struct Chat {
    pub bot: String,
    pub saved: Value,
    pub state: State,
    pub writing: String,
    pub queued: Vec<usize>,
    pub since: i64,
    pub waiting: bool,
    pub job: Option<Begun>,
    ask: Option<u64>,
    known: Value,
    heard: Option<String>,
    far: Option<Far>,
}

struct Far {
    before: Value,
    said: usize,
    ask: Value,
}

impl Chat {
    pub fn new(id: &str, bot: &str) -> Self {
        Self::load(bot, json!({"id": id, "bot": bot, "items": [], "turns": []}))
    }

    pub fn load(bot: &str, saved: Value) -> Self {
        Self {
            known: turns_in(&saved),
            bot: bot.to_owned(),
            saved,
            state: State::Idle,
            writing: String::new(),
            queued: Vec::new(),
            since: 0,
            waiting: false,
            job: None,
            ask: None,
            heard: None,
            far: None,
        }
    }

    pub fn end_job(&mut self, store: &mut Store) -> malakt_core::Result<()> {
        let Some(job) = &self.job else {
            return Ok(());
        };
        let said = self.items().iter().rev();
        let said = said
            .filter(|item| item["k"] == "assistant")
            .find_map(|item| item["t"].as_str().filter(|text| !text.is_empty()));
        let (failed, text) = match (&self.state, said) {
            (State::Failed(why), _) => (true, why.as_str()),
            (_, Some(said)) => (false, said),
            (_, None) => (true, "返事が空でした"),
        };
        let excerpt = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let kind = job.routine.as_ref().map_or("check_in", |_| "routine");
        let dedupe = format!("{kind}:{}", self.id());
        store.add_bot_check_in_notice(&job.notice(failed), &excerpt, self.id(), &dedupe)?;
        self.job = None;
        Ok(())
    }

    fn said_links(&self) -> impl DoubleEndedIterator<Item = String> + '_ {
        let said = self.items().iter().filter(|i| i["k"] == "assistant");
        said.flat_map(|i| crate::link::read(i["t"].as_str().unwrap_or_default()).1)
            .map(|link| link.url)
    }

    pub fn links(&self) -> usize {
        self.said_links().count()
    }

    pub fn link(&self, ix: usize) -> Option<String> {
        self.said_links().nth(ix)
    }

    pub fn items(&self) -> &[Value] {
        self.saved["items"].as_array().map_or(&[], Vec::as_slice)
    }

    pub fn say_in_app(&mut self, text: &str) {
        let before = self.saved.clone();
        let now = malakt_core::now_ms();
        self.push("items", json!({"k": "user", "t": text, "at": now}));
        self.far = Some(Far {
            before,
            said: self.items().len(),
            ask: Value::Null,
        });
        self.writing.clear();
        self.state = State::Thinking;
        self.since = now;
    }

    pub fn refused_by_app(&mut self) {
        if let Some(far) = self.far.take() {
            self.saved = far.before;
            self.state = State::Idle;
        }
    }

    pub fn told_by_app(&mut self, told: &Value) {
        let Some(far) = &mut self.far else {
            return;
        };
        if let Some(items) = self.saved["items"].as_array_mut() {
            items.truncate(far.said);
            items.extend(told["steps"].as_array().cloned().unwrap_or_default());
        }
        far.ask = told["asks"]["id"].clone();
        self.writing = told["text"].as_str().unwrap_or_default().to_owned();
        self.state = match told["asks"]["text"].as_str() {
            Some(question) => State::Asking(question.to_owned()),
            None => State::Thinking,
        };
        if told["running"] == false {
            self.far = None;
            self.state = State::Idle;
        }
    }

    pub fn left_by_app(&mut self) {
        if self.far.take().is_some() {
            self.writing.clear();
            self.state = State::Failed("アプリが閉じたので、返事が途中で終わりました".into());
        }
    }

    pub fn app_answer(&mut self, allow: bool) -> Option<Value> {
        let ask = std::mem::take(&mut self.far.as_mut()?.ask);
        let answer = if allow { "allow" } else { "deny" };
        Some(json!({"do": "decide", "chat": self.id(), "ask": ask, "answer": answer}))
    }

    pub fn in_app(&self) -> bool {
        self.far.is_some()
    }

    pub fn busy(&self) -> bool {
        matches!(self.state, State::Thinking | State::Asking(_))
    }

    pub fn push(&mut self, list: &str, value: Value) {
        match self.saved[list].as_array_mut() {
            Some(items) => items.push(value),
            None => self.saved[list] = json!([value]),
        }
    }

    pub fn title(&self) -> String {
        match &self.job {
            Some(job) => format!("{}: {}", job.bot.name, job.title()),
            None => chats::title(self.items()),
        }
    }

    fn name_job(&mut self) {
        let title = self.job.as_ref().map(Begun::title);
        let first = self.saved["items"].get_mut(0);
        if let Some((title, first)) = title.zip(first) {
            *first = json!({"k": "notice", "t": title, "at": first["at"]});
        }
    }

    pub fn failure(&self) -> Option<String> {
        let last = self.items().last().filter(|item| item["k"] == "error")?;
        last["t"].as_str().map(str::to_owned)
    }

    fn id(&self) -> &str {
        self.saved["id"].as_str().unwrap_or_default()
    }

    pub fn left_waiting(store: &Store) -> malakt_core::Result<Vec<Self>> {
        let mut out = Vec::new();
        for key in store.setting_keys(&waiting_key("*"))? {
            let saved = store.setting(&key)?;
            if let Some(mut saved) = saved.and_then(|v| serde_json::from_str::<Value>(&v).ok()) {
                let bot = saved["bot"].as_str().unwrap_or_default().to_owned();
                let known = saved[KNOWN].take();
                if let Some(saved) = saved.as_object_mut() {
                    saved.remove(KNOWN);
                }
                out.push(Self {
                    waiting: true,
                    known,
                    ..Self::load(&bot, saved)
                });
            }
        }
        Ok(out)
    }

    pub fn save(&mut self, store: &mut Store, db: &Path) -> Result<(), String> {
        let text = |e: malakt_core::Error| e.to_string();
        let Some(_closed) = home::while_app_closed(db).map_err(|e| e.to_string())? else {
            self.saved["bot"] = json!(self.bot);
            self.waiting = true;
            let key = waiting_key(self.id());
            let mut left = self.saved.clone();
            left[KNOWN] = self.known.clone();
            return store
                .set_setting(&key, Some(&left.to_string()))
                .map_err(text);
        };
        self.write(store).map_err(text)
    }

    fn write(&mut self, store: &mut Store) -> malakt_core::Result<()> {
        let waiting = waiting_key(self.id());
        if let Some(mut now) = chats::load(store, self.id())? {
            if turns_in(&now) == self.known {
                if let (Some(now), Some(new)) = (now.as_object_mut(), self.saved.as_object_mut()) {
                    for key in ["items", "turns", "notes", "sq", "ctx", "ctxp"] {
                        match new.remove(key) {
                            Some(value) => now.insert(key.to_owned(), value),
                            None => now.remove(key),
                        };
                    }
                }
                self.saved = now;
            } else {
                self.saved["id"] = json!(malakt_core::new_id());
            }
        }
        let id = self.id().to_owned();
        chats::save(store, &id, &self.saved)?;
        self.known = turns_in(&self.saved);
        chats::touch(
            store,
            chats::Row {
                id,
                title: self.title(),
                bot: Some(self.bot.clone()),
                updated: malakt_core::now_ms(),
                preview: chats::preview(self.items().iter()),
                ..Default::default()
            },
        )?;
        if self.waiting {
            store.set_setting(&waiting, None)?;
            self.waiting = false;
        }
        Ok(())
    }

    pub fn reread(&mut self, store: &Store) -> malakt_core::Result<()> {
        if self.busy() || self.waiting || self.items().is_empty() {
            return Ok(());
        }
        match chats::load(store, self.id())? {
            Some(saved) if saved != self.saved => {
                let grown = saved["items"].as_array().map_or(0, Vec::len) > self.items().len();
                if !self.writing.is_empty() && !grown {
                    return Ok(());
                }
                self.known = turns_in(&saved);
                self.saved = saved;
                self.writing.clear();
                if !matches!(self.state, State::Failed(_)) {
                    self.state = State::Idle;
                }
            }
            Some(_) => {}
            None => *self = Self::new(&malakt_core::new_id(), &self.bot),
        }
        Ok(())
    }
}

const KNOWN: &str = "known";

fn turns_in(saved: &Value) -> Value {
    saved["turns"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into()
}

fn waiting_key(id: &str) -> String {
    format!("tui.chat.{id}")
}

pub fn runs_here(store: &Store, bot: &str, routine: Option<&str>) -> bool {
    routine.is_none() && !only_in_app(Seat::of_bot(store, bot).provider)
}

pub fn checks_in() -> permit::Run {
    permit::Run {
        read_only: true,
        ..Default::default()
    }
}

fn only_in_app(provider: Provider) -> bool {
    use Provider::{ChatGpt, Cursor, OpenCode, OpenCodeGo};
    provider.is_agent() || matches!(provider, ChatGpt | Cursor | OpenCode | OpenCodeGo)
}

fn auto_run(store: &Store) -> bool {
    malakt_core::settings::AUTO_RUN.read(store).unwrap_or(false)
}

fn open<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Mind {
    db: PathBuf,
    homes: Vec<Home>,
    rooms: Arc<Mutex<Store>>,
    jobs: Mutex<HashMap<String, (String, permit::Run)>>,
    seats: Mutex<HashMap<String, (Provider, String)>>,
    told: Mutex<HashSet<String>>,
    out: Sender<Msg>,
}

impl Mind {
    fn store(&self) -> Result<Store, String> {
        Store::open(&self.db).map_err(|e| e.to_string())
    }
}

impl Host for Mind {
    fn begin(&self, start: &Start) -> Result<Setup, String> {
        let core = |e: malakt_core::Error| e.to_string();
        let job = open(&self.jobs).remove(start.chat);
        let chat = chats::load(&open(&self.rooms), start.chat).map_err(core)?;
        let mut store = self.store()?;
        store.put_folder_skills(folders::read(&self.homes));
        let bots = store.ai_bots().map_err(core)?;
        let bot = bots.into_iter().find(|bot| bot.id == start.bot);
        let bot = bot.ok_or("bot が見つかりません")?;
        let seat = Seat::of_chat(&store, &bot.id, &chat.unwrap_or_default());
        if only_in_app(seat.provider) {
            return Err(format!(
                "{} は、アプリを開いている間に使えます",
                seat.provider.label()
            ));
        }
        let paid = (seat.provider, seat.model.clone());
        open(&self.seats).insert(start.chat.to_owned(), paid);
        let rules = tools::global_skills(&store, tools::skills_room(None)).map_err(core)?;
        let system = tools::system_prompt_as(Some(&bot), &rules);
        let store = Arc::new(Mutex::new(store));
        let all = tools_here();
        Ok(Setup {
            system,
            note: String::new(),
            tools: toolbox::offered(all.clone()),
            plugins: Vec::new(),
            window: None,
            media: match seat.provider {
                Provider::Local => Media::None,
                _ => Media::All,
            },
            chat_stream: ChatStream::Text,
            show_writing: true,
            line: Arc::new(Service::open(store.clone(), seat.provider, &seat.model)?),
            uses: Arc::new(Hands {
                store,
                bot,
                provider: seat.provider,
                all,
                run: job.map(|(_, run)| run).unwrap_or_default(),
            }),
            model: seat.model,
            effort: seat.effort,
        })
    }

    fn coordinator(&self, _: &str, _: &str) -> Result<Coordinator, String> {
        Err("ターミナル版は並列の会話を始めません".into())
    }

    fn splits(&self, _: &str, _: &str) -> bool {
        false
    }

    fn words(&self, chat: &str, message: &Message) -> Result<String, String> {
        let job = open(&self.jobs).get(chat).cloned();
        Ok(job.map_or_else(|| message.text.clone(), |(asked, _)| asked))
    }

    fn question(&self, _: &str, call: &ToolCall) -> (String, Option<String>) {
        let text = match self.store() {
            Ok(store) => {
                tools::confirmation_text(&store, &call.name, &call.args, &Shell::standard())
            }
            Err(_) => permit::app_question(&call.name, &call.args),
        };
        (text, None)
    }

    fn used(&self, chat: &str, tokens: Tokens) {
        let Some((provider, model)) = open(&self.seats).get(chat).cloned() else {
            return;
        };
        let store = self.store();
        let kept = store.and_then(|store| usage::charge(&store, provider, &model, &tokens));
        if let Err(why) = kept {
            let _ = self.out.send(Msg::Fault(why));
        }
    }

    fn changed(&self, chat: &str, _: u64) {
        if open(&self.told).insert(chat.to_owned()) {
            let _ = self.out.send(Msg::Bot(chat.to_owned()));
        }
    }
}

fn tools_here() -> Vec<ToolDef> {
    let pool = definitions(Group::App).into_iter();
    let pool = pool.filter(|t| t.name == POOL_TOOL || t.name == COMPACT);
    let data = tools::definitions().into_iter();
    data.filter(|t| !tools::in_app_only(&t.name))
        .chain(pool)
        .collect()
}

struct Hands {
    store: Arc<Mutex<Store>>,
    bot: AiBot,
    provider: Provider,
    all: Vec<ToolDef>,
    run: permit::Run,
}

impl Tools for Hands {
    fn bot(&self) -> String {
        self.bot.id.clone()
    }

    fn all(&self) -> Vec<ToolDef> {
        self.all.clone()
    }

    fn permit<'a>(&self, call: &'a ToolCall) -> (permit::Run, permit::Call<'a>) {
        let run = permit::Run {
            auto_run: auto_run(&open(&self.store)),
            ..self.run
        };
        let call = permit::Call {
            name: &call.name,
            args: &call.args,
            plugin_reads: None,
            borrows: false,
            relayed: false,
            always: false,
        };
        (run, call)
    }

    fn confirm(&self, _: &ToolCall) -> bool {
        false
    }

    fn run(&self, call: &ToolCall) -> Result<String, String> {
        let actor = Actor::Bot {
            id: self.bot.id.clone(),
            name: self.bot.name.clone(),
            via: Box::new(Actor::Ai {
                name: self.provider.label().to_owned(),
                run: None,
            }),
        };
        open(&self.store).acting(actor, |store| {
            tools::execute(store, None, &call.name, &call.args)
        })
    }
}

pub struct Minds {
    rooms: Rooms,
    mind: Arc<Mind>,
}

impl Minds {
    pub fn new(db: &Path, homes: Vec<Home>, out: Sender<Msg>) -> malakt_core::Result<Self> {
        let store = Arc::new(Mutex::new(Store::open_in_memory()?));
        let mind = Arc::new(Mind {
            db: db.to_owned(),
            homes,
            rooms: store.clone(),
            jobs: Mutex::default(),
            seats: Mutex::default(),
            told: Mutex::default(),
            out,
        });
        let shelf = Shelf::new(db.with_file_name("ai-files"));
        Ok(Self {
            rooms: Rooms::new(store, shelf, mind.clone()),
            mind,
        })
    }

    pub fn say(&self, id: &str, chat: &mut Chat, text: &str) -> Result<(), String> {
        self.send(id, chat, text, String::new())
    }

    pub fn begin(&self, id: &str, job: Begun, place: String) -> (Chat, Result<(), String>) {
        let mut chat = Chat::new(id, &job.bot.id);
        let title = job.title();
        let asked = (job.message(false), checks_in());
        chat.job = Some(job);
        let sent = self.start(id, &mut chat, &title, place, asked);
        (chat, sent)
    }

    pub fn alone(
        &self,
        id: &str,
        bot: &str,
        message: &str,
        place: &str,
        run: permit::Run,
    ) -> (Chat, Result<(), String>) {
        let mut chat = Chat::new(id, bot);
        let asked = (message.to_owned(), run);
        let sent = self.start(id, &mut chat, message, place.to_owned(), asked);
        (chat, sent)
    }

    fn start(
        &self,
        id: &str,
        chat: &mut Chat,
        text: &str,
        place: String,
        asked: (String, permit::Run),
    ) -> Result<(), String> {
        open(&self.mind.jobs).insert(id.to_owned(), asked);
        let sent = self.send(id, chat, text, place);
        if sent.is_err() {
            open(&self.mind.jobs).remove(id);
        }
        sent
    }

    fn send(&self, id: &str, chat: &mut Chat, text: &str, place: String) -> Result<(), String> {
        if !self.running(id) {
            let mut store = open(&self.mind.rooms);
            let kept = store.setting(&chats::key(id)).map_err(|e| e.to_string())?;
            if kept.is_none() || chat.heard.is_none() || kept == chat.heard {
                let mut saved = chat.saved.clone();
                saved["bot"] = json!(chat.bot);
                chats::save(&mut store, id, &saved).map_err(|e| e.to_string())?;
                chat.heard = Some(saved.to_string());
            }
        }
        let message = Message {
            text: text.to_owned(),
            place,
            ..Message::default()
        };
        self.rooms.say(id, &chat.bot, message, None)?;
        if !chat.busy() {
            chat.state = State::Thinking;
            chat.since = malakt_core::now_ms();
        }
        Ok(())
    }

    pub fn decide(&self, id: &str, chat: &mut Chat, allow: bool) -> Result<(), String> {
        let Some(ask) = chat.ask.take() else {
            return Ok(());
        };
        let answer = match allow {
            true => Decision::Allow,
            false => Decision::Deny,
        };
        self.rooms.decide(id, ask, answer)
    }

    fn running(&self, id: &str) -> bool {
        self.rooms.running().iter().any(|one| one == id)
    }

    pub fn hear(
        &self,
        id: &str,
        chat: &mut Chat,
        save: impl FnOnce(&mut Chat) -> Result<(), String>,
    ) -> Result<bool, String> {
        open(&self.mind.told).remove(id);
        let running = self.running(id);
        let state = self.rooms.state(id)?;
        let items = running.then(|| self.rooms.items(id)).transpose()?;
        let kept = open(&self.mind.rooms).setting(&chats::key(id));
        let kept = kept.map_err(|e| e.to_string())?;
        let new = kept.filter(|kept| chat.heard.as_ref() != Some(kept));
        let mut done = Ok(false);
        if let Some(kept) = new {
            let mut saved: Value = serde_json::from_str(&kept).map_err(|e| e.to_string())?;
            saved["id"] = json!(chat.id());
            chat.saved = saved;
            chat.name_job();
            chat.heard = Some(kept);
            done = save(chat).map(|()| true);
        }
        if let Some(items) = items {
            chat.saved["items"] = items.into();
            chat.name_job();
        }
        let waits = |wait: &malakt_ai::talk::RowWait| wait.state == WaitState::Queued;
        let rows = state.rows.iter();
        let rows = rows.filter(|row| row.wait.as_ref().is_some_and(waits));
        chat.queued = rows.map(|row| row.at).collect();
        chat.writing = state.writing;
        chat.ask = state.ask.as_ref().map(|ask| ask.id);
        chat.state = match (state.ask, chat.failure()) {
            (Some(ask), _) => State::Asking(ask.text),
            (None, _) if running => State::Thinking,
            (None, Some(why)) => State::Failed(why),
            (None, None) => State::Idle,
        };
        done
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use malakt_ai::MAX_TOOL_OUTPUT_CHARS;
    use std::sync::mpsc::{channel, Receiver};
    use std::time::Duration;

    pub(crate) struct Desk {
        dir: tempfile::TempDir,
        pub(crate) store: Store,
    }

    impl Desk {
        pub(crate) fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let store = Store::open(dir.path().join("q7.sqlite3")).unwrap();
            Self { dir, store }
        }

        pub(crate) fn db(&self) -> PathBuf {
            self.dir.path().join("q7.sqlite3")
        }

        pub(crate) fn open_app(&self) -> std::fs::File {
            drop(home::while_app_closed(&self.db()).unwrap());
            let app = std::fs::File::open(home::running_file(&self.db())).unwrap();
            app.try_lock().unwrap();
            app
        }

        fn say(&mut self, chat: &mut Chat, text: &str) {
            chat.push("items", json!({"k": "user", "t": text}));
            chat.push("turns", json!({"k": "user", "t": text}));
            chat.save(&mut self.store, &self.dir.path().join("q7.sqlite3"))
                .unwrap();
        }

        fn chats(&self) -> Vec<(String, usize)> {
            let index = self.store.setting("ai.chats").unwrap().unwrap();
            let index: Value = serde_json::from_str(&index).unwrap();
            let rows = index["chats"].as_array().unwrap();
            rows.iter()
                .map(|row| {
                    let id = row["id"].as_str().unwrap();
                    let chat = chats::load(&self.store, id).unwrap().unwrap();
                    (id.to_owned(), chat["turns"].as_array().unwrap().len())
                })
                .collect()
        }
    }

    #[test]
    fn an_answer_that_comes_while_the_app_is_open_joins_the_chat_after_it_closes() {
        let mut desk = Desk::new();
        let mut chat = Chat::new("c4", "b2");
        desk.say(&mut chat, "k3");
        let app = desk.open_app();
        desk.say(&mut chat, "k5");
        assert_eq!(desk.chats(), [("c4".to_owned(), 1)]);
        assert!(chat.waiting);
        drop(app);
        let mut left = Chat::left_waiting(&desk.store).unwrap();
        assert_eq!(left.len(), 1);
        let db = desk.db();
        left[0].save(&mut desk.store, &db).unwrap();
        assert_eq!(desk.chats(), [("c4".to_owned(), 2)]);
        assert!(Chat::left_waiting(&desk.store).unwrap().is_empty());
    }

    #[test]
    fn a_chat_that_went_on_in_the_app_is_kept_and_the_answer_becomes_another_chat() {
        let mut desk = Desk::new();
        let mut chat = Chat::new("c4", "b2");
        desk.say(&mut chat, "k3");
        let app = desk.open_app();
        desk.say(&mut chat, "k5");
        let in_app = json!({"items": [], "turns": [
            {"k": "user", "t": "k3"}, {"k": "user", "t": "m8"}, {"k": "user", "t": "m9"},
        ]});
        desk.store
            .set_setting(&chats::key("c4"), Some(&in_app.to_string()))
            .unwrap();
        drop(app);
        let db = desk.db();
        chat.save(&mut desk.store, &db).unwrap();
        let chats = desk.chats();
        assert_eq!(chats.len(), 2);
        assert_ne!(chats[0].0, "c4");
        assert_eq!(chats[0].1, 2);
        assert_eq!(chats[1], ("c4".to_owned(), 3));
        assert_eq!(chats::load(&desk.store, "c4").unwrap(), Some(in_app));
    }

    #[test]
    fn a_chat_follows_what_the_app_wrote() {
        let mut desk = Desk::new();
        let mut chat = Chat::new("c4", "b2");
        desk.say(&mut chat, "k3");
        let mut other = Chat::load("b2", chat.saved.clone());
        desk.say(&mut other, "m8");
        chat.reread(&desk.store).unwrap();
        assert_eq!(chat.saved, other.saved);
        desk.store.set_setting(&chats::key("c4"), None).unwrap();
        chat.reread(&desk.store).unwrap();
        assert!(chat.items().is_empty());
        assert_ne!(chat.id(), "c4");
    }

    pub(crate) fn service(
        answers: Vec<(u16, Value)>,
    ) -> (String, std::thread::JoinHandle<Vec<Value>>) {
        use std::io::{BufRead, BufReader, Read, Write};
        let door = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1", door.local_addr().unwrap());
        let served = std::thread::spawn(move || {
            let mut asked = Vec::new();
            for (status, answer) in answers {
                let (stream, _) = door.accept().unwrap();
                let mut reader = BufReader::new(stream);
                let mut size = 0;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    let line = line.trim().to_lowercase();
                    if let Some(length) = line.strip_prefix("content-length:") {
                        size = length.trim().parse().unwrap();
                    }
                    if line.is_empty() {
                        break;
                    }
                }
                let mut body = vec![0; size];
                reader.read_exact(&mut body).unwrap();
                asked.push(serde_json::from_slice(&body).unwrap());
                let text = answer.to_string();
                let head = format!(
                    "HTTP/1.1 {status} q7\r\ncontent-type: application/json\r\n\
                     content-length: {}\r\nconnection: close\r\n\r\n",
                    text.len()
                );
                let mut stream = reader.into_inner();
                stream.write_all((head + &text).as_bytes()).unwrap();
            }
            asked
        });
        (url, served)
    }

    pub(crate) fn says(text: &str) -> (u16, Value) {
        (200, json!({"choices": [{"message": {"content": text}}]}))
    }

    pub(crate) fn calls(name: &str, args: Value) -> (u16, Value) {
        let call = json!({"id": "c1", "type": "function",
            "function": {"name": name, "arguments": args.to_string()}});
        let message = json!({"content": null, "tool_calls": [call]});
        (200, json!({"choices": [{"message": message}]}))
    }

    pub(crate) fn seat(desk: &mut Desk, url: &str) -> AiBot {
        let bot = desk.store.ai_bots().unwrap().remove(0);
        let custom = json!([{"n": 3, "name": "w5t2", "url": url, "api": "openai"}]);
        let own = json!({&bot.id: {"provider": "custom-3", "model": "k3v8", "effort": "high"}});
        for (key, value) in [("ai.custom", custom), ("ai.bot.ai", own)] {
            let done = desk.store.set_setting(key, Some(&value.to_string()));
            done.unwrap();
        }
        bot
    }

    fn until_answered(
        desk: &mut Desk,
        minds: &Minds,
        inbox: &Receiver<Msg>,
        chat: &mut Chat,
        allow: bool,
    ) -> usize {
        let (db, mut asked) = (desk.db(), 0);
        while chat.busy() {
            let Msg::Bot(id) = inbox.recv_timeout(Duration::from_secs(2)).unwrap() else {
                continue;
            };
            let save = |chat: &mut Chat| chat.save(&mut desk.store, &db);
            minds.hear(&id, chat, save).unwrap();
            if let State::Asking(_) = chat.state {
                asked += usize::from(chat.ask.is_some());
                minds.decide(&id, chat, allow).unwrap();
            }
        }
        asked
    }

    fn talk(desk: &mut Desk, url: &str, allow: bool) -> (Vec<Value>, usize) {
        let bot = seat(desk, url);
        let (out, inbox) = channel();
        let minds = Minds::new(&desk.db(), Vec::new(), out).unwrap();
        let mut chat = Chat::new("c4", &bot.id);
        minds.say("c4", &mut chat, "k3").unwrap();
        let asked = until_answered(desk, &minds, &inbox, &mut chat, allow);
        let saved = chats::load(&desk.store, "c4").unwrap().unwrap();
        assert_eq!(saved, chat.saved);
        (saved["turns"].as_array().unwrap()[1..].to_vec(), asked)
    }

    #[test]
    fn a_check_in_becomes_a_chat_of_its_bot_and_a_notice_when_it_ends() {
        let mut desk = Desk::new();
        let (url, served) = service(vec![says("名前は\nまだ無い。")]);
        let id = seat(&mut desk, &url).id;
        let patch = malakt_core::bots::BotPatch {
            name: Some("q7xk2mvp".into()),
            check_in: Some(Some("09:00".into())),
            ..Default::default()
        };
        desk.store.update_ai_bot(&id, &patch).unwrap();
        let job = desk.store.begin_job("2026-07-11 09:00", runs_here);
        let (out, inbox) = channel();
        let minds = Minds::new(&desk.db(), Vec::new(), out).unwrap();
        let (mut chat, sent) = minds.begin("c4", job.unwrap().unwrap(), String::new());
        sent.unwrap();
        until_answered(&mut desk, &minds, &inbox, &mut chat, true);
        let asked = served.join().unwrap()[0].to_string();
        assert!(asked.contains(malakt_core::pulse::CHECK_IN_PROMPT));
        let first = &chat.items()[0];
        assert_eq!(
            (&first["k"], &first["t"]),
            (&json!("notice"), &json!("毎日の声かけ"))
        );
        assert_eq!(chat.title(), "q7xk2mvp: 毎日の声かけ");
        chat.end_job(&mut desk.store).unwrap();
        chat.end_job(&mut desk.store).unwrap();
        let told = desk.store.notices(10).unwrap();
        assert_eq!(told.len(), 1);
        assert_eq!(told[0].text, "q7xk2mvp から");
        assert_eq!(told[0].excerpt, "名前は まだ無い。");
    }

    #[test]
    fn a_reply_paid_by_an_api_key_is_recorded_and_a_plan_is_not() {
        let desk = Desk::new();
        let (out, inbox) = channel();
        let minds = Minds::new(&desk.db(), Vec::new(), out).unwrap();
        let tokens = Tokens {
            input: 30,
            output: 10,
            ..Tokens::default()
        };
        for (chat, provider) in [("c4", Provider::Claude), ("c5", Provider::OpenCodeGo)] {
            open(&minds.mind.seats).insert(chat.into(), (provider, "k3v8".into()));
            minds.mind.used(chat, tokens);
            minds.mind.used(chat, tokens);
        }
        let rows = usage::recorded(&desk.store, "anthropic").unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!((rows[0].model.as_str(), rows[0].requests), ("k3v8", 2));
        assert_eq!((rows[0].input, rows[0].output), (60, 20));
        assert!(usage::recorded(&desk.store, "opencode").unwrap().is_empty());
        assert!(inbox.try_recv().is_err());
    }

    #[test]
    fn a_message_sent_while_the_bot_thinks_is_answered_next() {
        let mut desk = Desk::new();
        let (url, served) = service(vec![says("m9z4q"), says("k5")]);
        let bot = seat(&mut desk, &url);
        let (out, inbox) = channel();
        let minds = Minds::new(&desk.db(), Vec::new(), out).unwrap();
        let mut chat = Chat::new("c4", &bot.id);
        minds.say("c4", &mut chat, "k3").unwrap();
        minds.say("c4", &mut chat, "w5t2").unwrap();
        until_answered(&mut desk, &minds, &inbox, &mut chat, true);
        let said = chat.items().iter().filter(|item| item["k"] == "assistant");
        let said: Vec<_> = said.map(|item| item["t"].as_str().unwrap()).collect();
        assert_eq!(said, ["m9z4q", "k5"]);
        assert!(chat.queued.is_empty());
        assert!(served.join().unwrap()[1].to_string().contains("w5t2"));
    }

    #[test]
    fn a_message_sent_before_the_screen_hears_the_answer_keeps_the_answer() {
        let mut desk = Desk::new();
        let (url, served) = service(vec![says("m9z4q"), says("k5")]);
        let bot = seat(&mut desk, &url);
        let (out, inbox) = channel();
        let minds = Minds::new(&desk.db(), Vec::new(), out).unwrap();
        let mut chat = Chat::new("c4", &bot.id);
        minds.say("c4", &mut chat, "k3").unwrap();
        while minds.running("c4") {
            std::thread::sleep(Duration::from_millis(5));
        }
        minds.say("c4", &mut chat, "w5t2").unwrap();
        until_answered(&mut desk, &minds, &inbox, &mut chat, true);
        let said = chat.items().iter().filter(|item| item["k"] == "assistant");
        let said: Vec<_> = said.map(|item| item["t"].as_str().unwrap()).collect();
        assert_eq!(said, ["m9z4q", "k5"]);
        assert!(served.join().unwrap()[1].to_string().contains("m9z4q"));
    }

    fn add_task(desk: &mut Desk, description: String) -> String {
        let draft = malakt_core::TaskDraft {
            title: "m9z4q".into(),
            description,
            ..Default::default()
        };
        desk.store.create_task(None, &draft).unwrap().id
    }

    #[test]
    fn a_bot_is_asked_with_its_own_model_and_depth() {
        let mut desk = Desk::new();
        let (url, served) = service(vec![says("m9z4q")]);
        let (turns, _) = talk(&mut desk, &url, true);
        assert_eq!(turns[0]["t"], "m9z4q");
        let asked = served.join().unwrap();
        assert_eq!(asked[0]["model"], "k3v8");
        assert_eq!(asked[0]["reasoning_effort"], "high");
    }

    #[test]
    fn deleting_asks_first_unless_auto_run_is_on() {
        for (auto, asks) in [("0", 1), ("1", 0)] {
            let mut desk = Desk::new();
            let id = add_task(&mut desk, String::new());
            desk.store.set_setting("ai.auto_run", Some(auto)).unwrap();
            let (url, _) = service(vec![calls("delete_task", json!({"id": id})), says("k5")]);
            let (turns, asked) = talk(&mut desk, &url, false);
            assert_eq!(asked, asks);
            assert_eq!(turns[1]["e"], auto == "0");
            assert_eq!(desk.store.task(&id).is_ok(), auto == "0");
        }
    }

    #[test]
    fn a_long_tool_output_keeps_only_its_end() {
        let mut desk = Desk::new();
        let id = add_task(&mut desk, "k".repeat(MAX_TOOL_OUTPUT_CHARS + 50));
        let (url, _) = service(vec![calls("get_task", json!({"id": id})), says("k5")]);
        let (turns, _) = talk(&mut desk, &url, true);
        let output = turns[1]["t"].as_str().unwrap();
        assert!(output.starts_with("（長いので先頭の"), "{output}");
        assert!(output.chars().count() < MAX_TOOL_OUTPUT_CHARS + 50);
    }
}
