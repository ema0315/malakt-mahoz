use malakt_words::say;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use malakt_ai::api::{definitions, Group, ToolDef};
use malakt_ai::compact::POOL_TOOL;
use malakt_ai::files::Shelf;
use malakt_ai::shell::Shell;
use malakt_ai::talk::{
    ChatStream, Coordinator, Decision, Host, Message, Rooms, SentAs, Service, Setup, Start, Tools,
    WaitState, WaitingAct, COMPACT,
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

pub type Picked = Option<(String, usize, usize)>;

pub struct Chat {
    pub bot: String,
    pub saved: Value,
    pub state: State,
    pub writing: String,
    pub title: Option<String>,
    pub queued: Vec<(usize, u64)>,
    ids: HashMap<u64, u64>,
    pub since: i64,
    pub waiting: bool,
    pub job: Option<Begun>,
    ask: Option<u64>,
    known: Value,
    chosen: Option<Value>,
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
            title: None,
            queued: Vec::new(),
            ids: HashMap::new(),
            since: 0,
            waiting: false,
            job: None,
            ask: None,
            chosen: None,
            heard: None,
            far: None,
        }
    }

    pub fn end_job(&mut self, store: &mut Store) -> malakt_core::Result<()> {
        let Some(job) = &self.job else {
            return Ok(());
        };
        let (failed, text) = match (&self.state, self.answer()) {
            (State::Failed(why), _) => (true, why.as_str()),
            (_, Some(said)) => (false, said),
            (_, None) => (true, say!("返事が空でした")),
        };
        let excerpt = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let kind = job.routine.as_ref().map_or("check_in", |_| "routine");
        let dedupe = format!("{kind}:{}", self.id());
        store.add_bot_check_in_notice(&job.notice(failed), &excerpt, self.id(), &dedupe)?;
        self.job = None;
        Ok(())
    }

    pub fn answer(&self) -> Option<&str> {
        let said = self.items().iter().rev();
        said.filter(|item| item["k"] == "assistant")
            .find_map(|item| item["t"].as_str().filter(|text| !text.is_empty()))
    }

    pub fn own_ai(&mut self, store: &Store) {
        if !self.has_own_ai() {
            let seats = malakt_ai::seat::Seats::load(store).seats;
            self.choose(seats.bot(&self.bot).json());
        }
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

    pub fn choices(&self) -> Option<(usize, Vec<&str>)> {
        let items = self.items();
        let at = items.iter().rposition(|item| item["k"] == "choices")?;
        let reply = items.get(at.checked_sub(1)?)?;
        let asked =
            reply["k"] == "assistant" && reply["t"].as_str().is_some_and(|t| !t.trim().is_empty());
        let answered = items[at..]
            .iter()
            .any(|item| matches!(item["k"].as_str(), Some("user" | "files" | "refs")));
        let options = items[at]["c"].as_array()?;
        (!self.busy() && asked && !answered)
            .then(|| (at, options.iter().filter_map(Value::as_str).collect()))
    }

    pub fn pick(&self, picked: &mut Picked, up: bool) -> bool {
        let Some((at, options)) = self.choices() else {
            return false;
        };
        let last = options.len().saturating_sub(1);
        let next = match self.picked_at(picked) {
            Some(ix) if up => ix.saturating_sub(1),
            Some(ix) => (ix + 1).min(last),
            None if up => last,
            None => 0,
        };
        *picked = Some((self.id().to_owned(), at, next));
        true
    }

    pub fn picked_at(&self, picked: &Picked) -> Option<usize> {
        let (chat, of, ix) = picked.as_ref()?;
        let (at, _) = self.choices()?;
        (chat == self.id() && *of == at).then_some(*ix)
    }

    pub fn picked_text(&self, picked: &Picked) -> Option<String> {
        let ix = self.picked_at(picked)?;
        let (_, options) = self.choices()?;
        options.get(ix).map(|one| (*one).to_owned())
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

    pub fn editable(&self) -> Option<(usize, String)> {
        let text = |item: &Value| item["t"].as_str().map(str::to_owned);
        if self.in_app() {
            let &(row, at) = self.queued.last()?;
            return Some((usize::try_from(at).ok()?, text(self.items().get(row)?)?));
        }
        let own = |item: &Value| item["k"] == "user" && !item["from"].is_string();
        let at = self.items().iter().rposition(own)?;
        Some((at, text(&self.items()[at])?))
    }

    pub fn seated(&self, at: usize, said: Option<i64>) -> usize {
        let is_it = |item: &Value| item["k"] == "user" && item["at"].as_i64() == said;
        let found = said.and_then(|_| self.items().iter().position(is_it));
        found.unwrap_or(at)
    }

    pub fn said_id(&self, at: usize) -> Option<(bool, u64)> {
        let at = at as u64;
        if self.in_app() {
            return self.ids.get(&at).map(|&id| (true, id));
        }
        let row = |&&(row, _): &&(usize, u64)| row as u64 == at;
        self.queued.iter().find(row).map(|&(_, id)| (false, id))
    }

    pub fn row_of(&self, at: usize) -> usize {
        let queued = self.queued.iter().find(|(_, one)| *one == at as u64);
        queued.filter(|_| self.in_app()).map_or(at, |&(row, _)| row)
    }

    pub fn edit_in_app(&mut self, at: usize, text: &str) {
        let before = self.saved.clone();
        if let Some(item) = self.saved["items"].get_mut(at) {
            item["t"] = json!(text);
        }
        self.far = Some(Far {
            before,
            said: self.items().len(),
            ask: Value::Null,
        });
        self.writing.clear();
        self.state = State::Thinking;
        self.since = malakt_core::now_ms();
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
        far.ask = told["asks"]["id"].clone();
        let since = malakt_ai::doing::since_here(told, malakt_core::now_ms());
        self.since = since.unwrap_or(self.since);
        let said = far.said;
        self.queued.clear();
        self.ids.clear();
        self.writing.clear();
        let rows = told["rows"].as_array().filter(|rows| !rows.is_empty());
        if rows.is_none() {
            self.writing = told["text"].as_str().unwrap_or_default().to_owned();
        }
        if let Some(items) = self.saved["items"].as_array_mut() {
            items.truncate(said);
            match rows {
                None => items.extend(told["steps"].as_array().cloned().unwrap_or_default()),
                Some(rows) => {
                    for row in rows {
                        let text = &row["text"];
                        match row["kind"].as_str() {
                            Some("me") => {
                                let at = row["at"].as_u64();
                                if let Some((at, id)) = at.zip(row["wait"]["said"].as_u64()) {
                                    self.ids.insert(at, id);
                                }
                                let acts = row["wait"]["acts"].as_array();
                                if acts.is_some_and(|acts| acts.iter().any(|a| a["id"] == "now")) {
                                    let at = row["at"].as_u64().unwrap_or_default();
                                    self.queued.push((items.len(), at));
                                }
                                items.push(json!({"k": "user", "t": text}));
                            }
                            Some("bot") if row["writing"] == true => {
                                self.writing = text.as_str().unwrap_or_default().to_owned();
                            }
                            Some("bot") => items.push(json!({"k": "assistant", "t": text})),
                            Some("steps") => {
                                items.extend(row["steps"].as_array().cloned().unwrap_or_default());
                            }
                            _ => items.push(json!({"k": "notice", "t": text})),
                        }
                    }
                }
            }
        }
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
            self.state = State::Failed(say!("アプリが終了したため、返事が中断されました").into());
        }
    }

    pub fn locked_by_app(&mut self) {
        if self.far.take().is_some() {
            self.writing.clear();
            self.queued.clear();
            self.ids.clear();
            self.state = State::Idle;
        }
    }

    pub fn app_answer(&mut self, answer: Decision) -> Option<Value> {
        let ask = std::mem::take(&mut self.far.as_mut()?.ask);
        let answer = match answer {
            Decision::Allow => "allow",
            Decision::Always => "always",
            Decision::Deny => "deny",
        };
        Some(json!({"do": "decide", "chat": self.id(), "ask": ask, "answer": answer}))
    }

    pub fn app_waiting(&self, said: u64, act: WaitingAct) -> Option<Value> {
        self.far.as_ref()?;
        let &(row, _) = self.queued.iter().find(|(_, one)| *one == said)?;
        let act = match act {
            WaitingAct::Now => "now",
            WaitingAct::Cancel => "cancel",
            WaitingAct::Parallel => "parallel",
            WaitingAct::Back => "back",
        };
        let text = &self.items().get(row)?["t"];
        let mut ask =
            json!({"do": "waiting", "chat": self.id(), "at": said, "text": text, "act": act});
        if let Some(id) = self.ids.get(&said) {
            ask["said"] = json!(id);
        }
        Some(ask)
    }

    pub fn app_stop(&self) -> Option<Value> {
        let stop = || json!({"do": "stop_chat", "chat": self.id()});
        self.far.as_ref().map(|_| stop())
    }

    pub fn choose(&mut self, ai: Value) {
        self.saved["ai"] = ai.clone();
        self.chosen = Some(ai);
    }

    pub fn has_own_ai(&self) -> bool {
        self.saved["ai"].is_object()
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

    pub fn id(&self) -> &str {
        self.saved["id"].as_str().unwrap_or_default()
    }

    pub fn left_waiting(store: &Store) -> malakt_core::Result<Vec<Self>> {
        let mut out = Vec::new();
        for key in store.setting_keys(&waiting_key("*"))? {
            let saved = store.setting(&key)?;
            if let Some(mut saved) = saved.and_then(|v| serde_json::from_str::<Value>(&v).ok()) {
                let bot = saved["bot"].as_str().unwrap_or_default().to_owned();
                let known = saved[KNOWN].take();
                let chosen = saved.get(CHOSEN).cloned();
                if let Some(saved) = saved.as_object_mut() {
                    saved.remove(KNOWN);
                    saved.remove(CHOSEN);
                }
                out.push(Self {
                    waiting: true,
                    known,
                    chosen,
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
            if let Some(chosen) = &self.chosen {
                left[CHOSEN] = chosen.clone();
            }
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
                if let Some(chosen) = &self.chosen {
                    self.saved["ai"] = chosen.clone();
                }
            } else {
                self.saved["id"] = json!(malakt_core::new_id());
            }
        }
        let id = self.id().to_owned();
        chats::save(store, &id, &self.saved)?;
        self.known = turns_in(&self.saved);
        self.chosen = None;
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
const CHOSEN: &str = "chosen";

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

pub fn only_in_app(provider: Provider) -> bool {
    use Provider::{ChatGpt, Cursor, GrokBuild, OpenCode, OpenCodeGo};
    provider.is_agent()
        || matches!(
            provider,
            ChatGpt | Cursor | GrokBuild | OpenCode | OpenCodeGo
        )
}

fn auto_run(store: &Store) -> bool {
    malakt_core::settings::AUTO_RUN.read(store).unwrap_or(false)
}

fn open<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

fn app_note(bot: &AiBot, shell: &Shell) -> String {
    let save = tools::save_dir().map_or_else(String::new, |folder| {
        tools::save_note(shell, &folder.display().to_string())
    });
    [
        tools::bot_memory_note(bot),
        tools::shell_note(shell, false),
        save,
    ]
    .into_iter()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join("\n")
}

struct Mind {
    db: PathBuf,
    homes: Vec<Home>,
    rooms: Arc<Mutex<Store>>,
    jobs: Mutex<HashMap<String, (String, permit::Run)>>,
    chosen: Mutex<HashMap<String, Value>>,
    seats: Mutex<HashMap<String, (Provider, String)>>,
    told: Mutex<HashSet<String>>,
    out: Sender<Msg>,
    #[cfg(test)]
    after_read: Mutex<Option<Box<dyn FnMut() + Send>>>,
}

impl Mind {
    fn read_done(&self) {
        #[cfg(test)]
        if let Some(then) = open(&self.after_read).as_mut() {
            then();
        }
    }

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
        let bot = bot.ok_or(say!("bot が見つかりません"))?;
        let mut chat = chat.unwrap_or_default();
        if let Some(chosen) = open(&self.chosen).get(start.chat) {
            chat = json!({"ai": chosen});
        }
        let seat = Seat::of_chat(&store, &bot.id, &chat);
        if only_in_app(seat.provider) {
            return Err(say!(
                "{service} は、アプリを開いている間に使えます",
                service = seat.provider.label()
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
            note: app_note(&bot, &Shell::standard()),
            tools: toolbox::offered(all.clone()),
            plugins: Vec::new(),
            window: None,
            media: match seat.provider {
                Provider::Local => Media::None,
                provider => Media::for_model(provider, &seat.model),
            },
            chat_stream: ChatStream::Text,
            show_writing: true,
            line: Arc::new(
                Service::open(store.clone(), seat.provider, &seat.model)?.paid_by(start.chat),
            ),
            uses: Arc::new(Hands {
                store,
                chat: start.chat.to_owned(),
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
        Err(say!("ターミナル版では並列の会話を使えません").into())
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
        let kept =
            store.and_then(|store| usage::charge(&store, Some(chat), provider, &model, &tokens));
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
    chat: String,
    bot: AiBot,
    provider: Provider,
    all: Vec<ToolDef>,
    run: permit::Run,
}

impl Tools for Hands {
    fn bot(&self) -> String {
        self.bot.id.clone()
    }

    fn conversation(&self) -> String {
        self.chat.clone()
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
            ruled: malakt_core::autonomy::Autonomy::load(&open(&self.store))
                .unwrap_or_default()
                .ruled(&call.name, &call.args),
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
            chosen: Mutex::default(),
            seats: Mutex::default(),
            told: Mutex::default(),
            out,
            #[cfg(test)]
            after_read: Mutex::default(),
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

    pub fn edit(
        &self,
        id: &str,
        chat: &mut Chat,
        at: usize,
        said: Option<u64>,
        text: &str,
    ) -> Result<(), String> {
        self.seed(id, chat)?;
        match said {
            Some(said) => self.rooms.edit_said(id, said, text)?,
            None => self.rooms.edit(id, at, text)?,
        }
        if let Some(item) = chat.saved["items"].get_mut(at) {
            item["t"] = json!(text);
        }
        if self.running(id) && !chat.busy() {
            chat.state = State::Thinking;
            chat.since = malakt_core::now_ms();
        }
        Ok(())
    }

    fn seed(&self, id: &str, chat: &mut Chat) -> Result<(), String> {
        if !self.running(id) {
            open(&self.mind.chosen).remove(id);
            let mut store = open(&self.mind.rooms);
            let kept = store.setting(&chats::key(id)).map_err(|e| e.to_string())?;
            if kept.is_none() || chat.heard.is_none() || kept == chat.heard {
                let mut saved = chat.saved.clone();
                saved["bot"] = json!(chat.bot);
                chats::save(&mut store, id, &saved).map_err(|e| e.to_string())?;
                chat.heard = Some(saved.to_string());
            }
        }
        Ok(())
    }

    fn send(&self, id: &str, chat: &mut Chat, text: &str, place: String) -> Result<(), String> {
        self.seed(id, chat)?;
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

    pub fn say_now(&self, id: &str, text: &str) -> Result<bool, String> {
        let message = Message {
            text: text.to_owned(),
            ..Message::default()
        };
        let sent = self.rooms.steer(id, message, true)?;
        Ok(sent.state != SentAs::Idle)
    }

    pub fn waiting(&self, id: &str, said: u64, act: WaitingAct) -> Result<(), String> {
        self.rooms.waiting(id, said, act)
    }

    pub fn choose(&self, id: &str, chat: &mut Chat, ai: Value) {
        if self.running(id) {
            open(&self.mind.chosen).insert(id.to_owned(), ai.clone());
        }
        chat.choose(ai);
    }

    pub fn decide(&self, id: &str, chat: &mut Chat, answer: Decision) -> Result<(), String> {
        let Some(ask) = chat.ask.take() else {
            return Ok(());
        };
        self.rooms.decide(id, ask, answer)
    }

    pub fn stop(&self, id: &str) {
        self.rooms.stop(id);
    }

    pub fn running(&self, id: &str) -> bool {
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
        let kept = open(&self.mind.rooms).setting(&chats::key(id));
        let kept = kept.map_err(|e| e.to_string())?;
        self.mind.read_done();
        let items = running.then(|| self.rooms.items(id)).transpose()?;
        self.mind.read_done();
        let state = self.rooms.state(id)?;
        self.mind.read_done();
        let new = kept.filter(|kept| chat.heard.as_ref() != Some(kept));
        let mut done = Ok(false);
        if let Some(kept) = new {
            let mut saved: Value = serde_json::from_str(&kept).map_err(|e| e.to_string())?;
            saved["id"] = json!(chat.id());
            chat.saved = saved;
            if let Some(chosen) = &chat.chosen {
                chat.saved["ai"] = chosen.clone();
            }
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
        chat.queued = rows.filter_map(|row| Some((row.at, row.id?))).collect();
        chat.since = state.since.unwrap_or(chat.since);
        chat.writing = state.writing;
        chat.title = state.title;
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
    use std::sync::mpsc::channel;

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
    fn a_bot_is_told_what_it_remembers_and_which_shell_runs_its_commands() {
        let bot = AiBot {
            memory: "q7xk2mvp".into(),
            ..Desk::new().store.ai_bots().unwrap().remove(0)
        };
        let shell = Shell::standard();
        let note = app_note(&bot, &shell);
        assert!(note.contains("- q7xk2mvp"), "{note}");
        assert!(note.contains(&tools::shell_note(&shell, false)), "{note}");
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

    #[test]
    fn a_locked_app_leaves_the_chat_free_for_the_next_message() {
        let mut chat = Chat::new("c4", "b2");
        chat.say_in_app("k3");
        chat.locked_by_app();
        assert!(!chat.busy());
        assert!(!chat.in_app());
    }

    #[test]
    fn a_model_chosen_while_the_app_is_open_stays_with_the_chat_after_it_closes() {
        let mut desk = Desk::new();
        let ai = |model: &str| json!({"provider": "claude", "model": model, "effort": "high"});
        let mut chat = Chat::new("c4", "b2");
        chat.choose(ai("k3v8"));
        desk.say(&mut chat, "k3");
        let app = desk.open_app();
        chat.choose(ai("m8x2"));
        desk.say(&mut chat, "k5");
        drop(app);
        let mut left = Chat::left_waiting(&desk.store).unwrap();
        let db = desk.db();
        left[0].save(&mut desk.store, &db).unwrap();
        let saved = chats::load(&desk.store, "c4").unwrap().unwrap();
        assert_eq!(saved["ai"], ai("m8x2"));
        assert!(saved.get(CHOSEN).is_none());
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

    fn held_service() -> (String, std::sync::mpsc::Sender<()>) {
        use std::io::{BufRead, BufReader, Read, Write};
        let door = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1", door.local_addr().unwrap());
        let (release, held) = channel();
        std::thread::spawn(move || {
            for (at, answer) in ["m9z4q", "k5"].into_iter().enumerate() {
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
                reader.read_exact(&mut vec![0; size]).unwrap();
                if at == 0 {
                    held.recv().unwrap();
                }
                let body = json!({"choices": [{"message": {"content": answer}}]}).to_string();
                let head = format!(
                    "HTTP/1.1 200 q7\r\ncontent-type: application/json\r\n\
                     content-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                let mut stream = reader.into_inner();
                stream.write_all((head + &body).as_bytes()).unwrap();
            }
        });
        (url, release)
    }

    fn replies(items: &[Value]) -> Vec<&str> {
        let said = items.iter().filter(|item| item["k"] == "assistant");
        said.filter_map(|item| item["t"].as_str()).collect()
    }

    #[test]
    fn a_reply_that_ends_between_any_two_reads_of_the_screen_stays_on_it_and_saved() {
        for read in 0..3 {
            let mut desk = Desk::new();
            let db = desk.db();
            let (url, release) = held_service();
            let bot = seat(&mut desk, &url);
            let (out, inbox) = channel();
            let minds = Minds::new(&db, Vec::new(), out).unwrap();
            let mut chat = Chat::new("c4", &bot.id);
            minds.say("c4", &mut chat, "k3").unwrap();
            let (rooms, mut reads) = (minds.rooms.clone(), 0);
            *open(&minds.mind.after_read) = Some(Box::new(move || {
                if reads == read {
                    release.send(()).unwrap();
                    while rooms.running().iter().any(|id| id == "c4") {
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                }
                reads += 1;
            }));
            let mut hear = |chat: &mut Chat| {
                let save = |chat: &mut Chat| chat.save(&mut desk.store, &db);
                minds.hear("c4", chat, save).unwrap();
            };
            hear(&mut chat);
            for next in ["w5t2", ""] {
                while chat.busy() {
                    inbox
                        .recv_timeout(std::time::Duration::from_secs(10))
                        .unwrap();
                    hear(&mut chat);
                }
                if !next.is_empty() {
                    minds.say("c4", &mut chat, next).unwrap();
                }
            }
            assert_eq!(replies(chat.items()), ["m9z4q", "k5"]);
            let saved = chats::load(&desk.store, "c4").unwrap().unwrap();
            assert_eq!(replies(saved["items"].as_array().unwrap()), ["m9z4q", "k5"]);
        }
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
    fn a_half_written_answer_gives_way_when_the_chat_has_grown_elsewhere() {
        let mut desk = Desk::new();
        let mut chat = Chat::new("c4", "b2");
        desk.say(&mut chat, "k3");
        let mut other = Chat::load("b2", chat.saved.clone());
        desk.say(&mut other, "m8");
        chat.writing = "w5".into();
        chat.reread(&desk.store).unwrap();
        assert_eq!(chat.saved, other.saved);
        assert!(chat.writing.is_empty());
    }

    #[test]
    fn a_half_written_answer_stays_while_the_chat_has_not_grown_elsewhere() {
        let mut desk = Desk::new();
        let mut chat = Chat::new("c4", "b2");
        desk.say(&mut chat, "k3");
        let mut other = Chat::load("b2", chat.saved.clone());
        other.choose(json!({"provider": "claude", "model": "k3v8", "effort": "high"}));
        let db = desk.db();
        other.save(&mut desk.store, &db).unwrap();
        chat.writing = "w5".into();
        chat.reread(&desk.store).unwrap();
        assert_eq!(chat.writing, "w5");
        assert!(!chat.has_own_ai());
    }

    #[test]
    fn stopping_is_asked_of_the_app_only_while_the_app_answers() {
        let mut chat = Chat::new("c4", "b2");
        assert_eq!(chat.app_stop(), None);
        chat.say_in_app("k3");
        assert_eq!(
            chat.app_stop(),
            Some(json!({"do": "stop_chat", "chat": "c4"}))
        );
    }

    #[test]
    fn what_is_said_while_the_app_answers_waits_and_can_be_taken_back() {
        let mut chat = Chat::new("c4", "b2");
        chat.say_in_app("k3");
        chat.told_by_app(&json!({"running": true, "text": "w5", "rows": [
            {"kind": "me", "at": 6, "text": "m8", "wait": {"acts": [{"id": "now"}]}},
            {"kind": "bot", "text": "w5", "writing": true},
        ]}));
        assert_eq!(chat.items().len(), 2);
        assert_eq!(chat.queued, [(1, 6)]);
        assert_eq!(chat.writing, "w5");
        assert_eq!(
            chat.app_waiting(6, WaitingAct::Cancel),
            Some(json!({"do": "waiting", "chat": "c4", "at": 6, "text": "m8", "act": "cancel"}))
        );
        chat.told_by_app(&json!({"running": true, "text": "w5", "rows": []}));
        assert_eq!(chat.items().len(), 1);
        assert!(chat.queued.is_empty());
    }

    #[test]
    fn the_last_thing_the_user_said_can_be_rewritten_and_restored_when_refused() {
        let mut chat = Chat::new("c4", "b2");
        chat.push("items", json!({"k": "user", "t": "k3"}));
        chat.push("items", json!({"k": "assistant", "t": "w5"}));
        chat.push("items", json!({"k": "user", "t": "h7", "from": "v8"}));
        assert_eq!(chat.editable(), Some((0, "k3".to_owned())));
        chat.edit_in_app(0, "m8");
        assert_eq!(chat.items()[0]["t"], "m8");
        chat.refused_by_app();
        assert_eq!(chat.items()[0]["t"], "k3");
    }

    #[test]
    fn an_answer_to_the_app_names_allow_always_or_deny() {
        let mut chat = Chat::new("c4", "b2");
        chat.say_in_app("k3");
        for (answer, said) in [
            (Decision::Allow, "allow"),
            (Decision::Always, "always"),
            (Decision::Deny, "deny"),
        ] {
            let ask = chat.app_answer(answer).unwrap();
            assert_eq!(ask["answer"], said);
        }
    }

    #[test]
    fn choices_can_be_picked_until_the_user_answers() {
        let mut chat = Chat::new("c4", "b2");
        chat.push("items", json!({"k": "assistant", "t": "k3"}));
        chat.push("items", json!({"k": "choices", "c": ["m8x2", "w5t2"]}));
        assert_eq!(chat.choices(), Some((1, vec!["m8x2", "w5t2"])));
        let (mut one, other) = (None, None);
        for _ in 0..3 {
            assert!(chat.pick(&mut one, false));
        }
        assert_eq!(chat.picked_text(&one).as_deref(), Some("w5t2"));
        assert_eq!(chat.picked_text(&other), None);
        chat.push("items", json!({"k": "user", "t": "w5t2"}));
        assert_eq!(chat.choices(), None);
        assert!(!chat.pick(&mut one, false));
    }

    #[test]
    fn tools_that_only_work_in_the_app_are_not_offered_here() {
        let offered = tools_here();
        assert!(offered.iter().all(|t| !tools::in_app_only(&t.name)));
        assert!(offered.len() > 2);
    }

    #[test]
    fn a_message_is_found_again_by_the_time_it_was_said() {
        let mut chat = Chat::new("c4", "b2");
        chat.push("items", json!({"k": "user", "t": "k3", "at": 41}));
        chat.push("items", json!({"k": "user", "t": "m8", "at": 57}));
        assert_eq!(chat.seated(0, Some(57)), 1);
        assert_eq!(chat.seated(0, None), 0);
    }

    #[test]
    fn a_chat_has_its_own_ai_after_one_is_chosen() {
        let mut chat = Chat::new("c4", "b2");
        assert!(!chat.has_own_ai());
        chat.choose(json!({"provider": "custom-3", "model": "k3v8"}));
        assert!(chat.has_own_ai());
    }
}
