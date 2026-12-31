use malakt_words::mark;
use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::mpsc;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use malakt_ai::permit;
use malakt_ai::talk::{
    self, ChatStream, Coordinator, Host, Line, Message, Read, Rooms, Setup, Start, WeakRooms,
};
use malakt_ai::toolbox;

use super::kept;
use super::reports::Reports;
use super::turn_said::TurnSaid;
use super::*;

const CLOSED: &str = mark!("チャットが閉じられました");
const NO_CHAT: &str = "";

type Work = Pin<Box<dyn Future<Output = ()>>>;
type Job = Box<dyn FnOnce(AsyncApp) -> Work + Send>;

type Clean = Box<dyn FnOnce(&mut AsyncApp) + Send>;

enum Order {
    Do(Ticket, Job),
    Halt(String, Clean),
}

#[derive(Clone)]
struct Ticket {
    chat: String,
    turn: u64,
    by: String,
}

type Held = Rc<RefCell<HashMap<String, HashMap<u64, Task<()>>>>>;
type Turns = Arc<Mutex<HashMap<String, u64>>>;

#[derive(Default)]
struct Moves {
    asking: HashMap<String, usize>,
    sent: u64,
    heard: u64,
    texts: usize,
}

type Asking = Arc<Mutex<Moves>>;

struct Asked(Asking, String);

impl Drop for Asked {
    fn drop(&mut self) {
        if let Some(count) = open(&self.0).asking.get_mut(&self.1) {
            *count -= 1;
        }
    }
}

fn open<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

fn turn_of(turns: &HashMap<String, u64>, chat: &str) -> u64 {
    turns.get(chat).copied().unwrap_or_default()
}

fn route_of(chat: &str) -> String {
    format!("route:{chat}")
}

enum Heard<T> {
    Text(String),
    Done(Result<T, String>),
}

#[derive(Clone)]
pub struct Bridge {
    orders: async_channel::Sender<Order>,
    turns: Turns,
    asking: Asking,
}

impl Bridge {
    pub fn open(cx: &mut App) -> Self {
        let (orders, inbox) = async_channel::unbounded();
        let turns = Turns::default();
        let now = turns.clone();
        let asking = Asking::default();
        let moves = asking.clone();
        cx.spawn(async move |cx| {
            let held: Held = Rc::default();
            let mut last = 0;
            while let Ok(order) = inbox.recv().await {
                open(&moves).heard += 1;
                match order {
                    Order::Halt(chat, clean) => {
                        let gone = held.borrow_mut().remove(&chat);
                        drop(gone);
                        clean(cx);
                    }
                    Order::Do(Ticket { chat, turn, .. }, job) => {
                        if turn != turn_of(&open(&now), &chat) {
                            continue;
                        }
                        last += 1;
                        let (id, own, chats) = (last, chat.clone(), held.clone());
                        let work = job(cx.clone());
                        let task = cx.spawn(async move |_| {
                            work.await;
                            let mut chats = chats.borrow_mut();
                            let Some(tasks) = chats.get_mut(&own) else {
                                return;
                            };
                            if let Some(done) = tasks.remove(&id) {
                                done.detach();
                            }
                            if tasks.is_empty() {
                                chats.remove(&own);
                            }
                        });
                        held.borrow_mut().entry(chat).or_default().insert(id, task);
                    }
                }
            }
        })
        .detach();
        Self {
            orders,
            turns,
            asking,
        }
    }

    pub fn halt(&self, chat: &str, clean: impl FnOnce(&mut AsyncApp) + Send + 'static) {
        let mut turns = open(&self.turns);
        *turns.entry(chat.to_owned()).or_default() += 1;
        let halt = Order::Halt(chat.to_owned(), Box::new(clean));
        let mut moves = open(&self.asking);
        moves.sent += 1;
        drop(self.orders.send_blocking(halt));
    }

    fn ticket(&self, chat: &str) -> Ticket {
        Ticket {
            chat: chat.to_owned(),
            turn: turn_of(&open(&self.turns), chat),
            by: chat.to_owned(),
        }
    }

    fn ask<T, F>(&self, ticket: &Ticket, work: F) -> Result<T, String>
    where
        T: Send + 'static,
        F: AsyncFnOnce(&mut AsyncApp) -> Result<T, String> + Send + 'static,
    {
        self.follow(ticket, &|_| {}, async move |_, cx| work(cx).await)
    }

    fn follow<T, F>(&self, ticket: &Ticket, on_text: &dyn Fn(&str), work: F) -> Result<T, String>
    where
        T: Send + 'static,
        F: AsyncFnOnce(Box<dyn Fn(&str)>, &mut AsyncApp) -> Result<T, String> + Send + 'static,
    {
        let (tell, heard) = mpsc::channel();
        let asked = Asked(self.asking.clone(), ticket.by.clone());
        let texts = self.asking.clone();
        let job: Job = Box::new(move |mut cx| {
            Box::pin(async move {
                let asked = asked;
                let writes = tell.clone();
                let write = move |text: &str| {
                    open(&texts).texts += 1;
                    drop(writes.send(Heard::Text(text.to_owned())));
                };
                let done = work(Box::new(write), &mut cx).await;
                drop(asked);
                drop(tell.send(Heard::Done(done)));
            })
        });
        self.order(ticket, job);
        loop {
            match heard.recv() {
                Ok(Heard::Text(text)) => {
                    on_text(&text);
                    open(&self.asking).texts -= 1;
                }
                Ok(Heard::Done(done)) => break done,
                Err(_) => break Err(malakt_words::tell(CLOSED).to_owned()),
            }
        }
    }

    fn order(&self, ticket: &Ticket, job: Job) {
        let order = Order::Do(ticket.clone(), job);
        let left = {
            let mut moves = open(&self.asking);
            *moves.asking.entry(ticket.by.clone()).or_default() += 1;
            moves.sent += 1;
            self.orders.send_blocking(order)
        };
        drop(left);
    }

    fn asks(&self, by: &str) -> usize {
        open(&self.asking)
            .asking
            .get(by)
            .copied()
            .unwrap_or_default()
    }

    fn moves(&self) -> bool {
        let moves = open(&self.asking);
        moves.sent != moves.heard || moves.texts > 0
    }
}

struct Lent {
    conv: String,
    ended: async_channel::Sender<Result<(), String>>,
}

#[derive(Clone)]
pub struct Desk {
    bridge: Bridge,
    session: WeakEntity<Session>,
    config: AiConfig,
    agents: Arc<Mutex<HashMap<String, Arc<Reports>>>>,
    whole: Arc<Mutex<HashSet<String>>>,
    picked: Arc<Mutex<HashMap<String, Choice>>>,
    apart: Arc<Mutex<HashMap<String, Lent>>>,
    rooms: Arc<OnceLock<WeakRooms>>,
    kept: kept::Shared,
    changes: async_channel::Sender<(String, u64)>,
    heard: async_channel::Receiver<(String, u64)>,
}

impl Desk {
    pub fn new(bridge: Bridge, session: &Entity<Session>, cx: &mut App) -> Self {
        let (changes, heard) = async_channel::unbounded();
        let kept = kept::shared(cx);
        Self {
            kept,
            bridge,
            session: session.downgrade(),
            config: session.read(cx).config.clone(),
            agents: Arc::default(),
            whole: Arc::default(),
            picked: Arc::default(),
            apart: Arc::default(),
            rooms: Arc::default(),
            changes,
            heard,
        }
    }

    pub fn serve(&self, rooms: &Rooms) {
        drop(self.rooms.set(rooms.weak()));
    }

    pub fn works(&self, rooms: &Rooms) -> bool {
        rooms.working(&|chat| self.bridge.asks(chat) > 0, &|chat| {
            self.bridge.asks(&route_of(chat))
        }) || self.bridge.moves()
            || !self.changes.is_empty()
    }

    pub(super) fn ask_with(&self, chat: &str, choice: Option<Choice>) {
        let mut picked = open(&self.picked);
        match choice {
            Some(choice) => picked.insert(chat.to_owned(), choice),
            None => picked.remove(chat),
        };
    }

    pub fn keep_whole(&self, chat: &str, alone: bool) {
        let mut whole = open(&self.whole);
        match alone {
            true => whole.insert(chat.to_owned()),
            false => whole.remove(chat),
        };
    }

    pub fn changes(&self) -> async_channel::Receiver<(String, u64)> {
        self.heard.clone()
    }

    fn of_session<T: Send + 'static>(
        &self,
        read: impl FnOnce(&mut Session, &mut Context<Session>) -> T + Send + 'static,
    ) -> Result<T, String> {
        let session = self.session.clone();
        self.bridge
            .ask(&self.bridge.ticket(NO_CHAT), async move |cx| {
                session.update(cx, read).map_err(gone)
            })
    }

    pub(super) fn show(&self, chat: &str, row: &str, item: Value) {
        if let Some(rooms) = self.rooms.get().and_then(WeakRooms::get) {
            rooms.show_row(chat, row, item);
        }
    }

    fn keep_agents(&self, chat: &str, reports: Arc<Reports>) {
        if reports.left() == 0 {
            return;
        }
        let rooms = self.rooms.clone();
        reports.ring(move || {
            if let Some(rooms) = rooms.get().and_then(WeakRooms::get) {
                rooms.poke();
            }
        });
        open(&self.agents).insert(chat.to_owned(), reports);
    }

    pub(super) fn lend(
        &self,
        chat: &str,
        conv: &str,
        ended: async_channel::Sender<Result<(), String>>,
    ) {
        let conv = conv.to_owned();
        open(&self.apart).insert(chat.to_owned(), Lent { conv, ended });
    }

    pub(super) fn give_back(&self, chat: &str) {
        kept::lock(&self.kept).close(chat);
        open(&self.apart).remove(chat);
        open(&self.agents).remove(chat);
    }

    fn apart(&self, chat: &str) -> bool {
        open(&self.apart).contains_key(chat)
    }

    fn conversation_of(&self, chat: &str) -> String {
        let apart = open(&self.apart);
        apart
            .get(chat)
            .map_or(chat, |lent| lent.conv.as_str())
            .to_owned()
    }

    fn live(&self, chat: &str) -> Live {
        Live::anywhere(self.session.clone(), self.conversation_of(chat))
    }
}

impl Host for Desk {
    fn begin(&self, start: &Start) -> Result<Setup, String> {
        let ticket = self.bridge.ticket(start.chat);
        let (said, row) = (start.message.text.clone(), start.message.row);
        let errand = start.message.errand.as_ref();
        let by_bot = errand.is_some_and(|errand| errand.asked.is_some());
        let picked = open(&self.picked).remove(start.chat);
        let apart = self.apart(start.chat);
        let (root, chat) = (self.session.clone(), start.chat.to_owned());
        let desk = self.clone();
        let (live, config) = (self.live(start.chat), self.config.clone());
        let (turns, context) = (start.turns.to_vec(), start.context.clone());
        let mut talked = turns.clone();
        talked.push(malakt_ai::wire::Turn::User(said.clone()));
        let work = malakt_ai::side::of_work(&talked);
        let (seat, bot, notes, all, (window, alone)) =
            self.bridge.ask(&ticket, async move |cx| {
                if let Some(reading) = cx.update(crate::skill_folders::reread) {
                    reading.await;
                }
                root.update(cx, |root, cx| root.follow_room(&chat, cx))
                    .map_err(gone)?;
                let (provider, model, effort) = live
                    .read_with(cx, |s, cx| s.seat_for(picked.as_ref(), cx))
                    .map_err(gone)?;
                let key = Session::service_key(&config, provider, cx).await?;
                let all = cx.update(Session::all_tools);
                let (room, bot, notes) = live
                    .update(cx, |s, cx| {
                        if said != REACTION_TURN && !apart {
                            s.turn_user = match by_bot {
                                true => TurnSaid::from_user(s.asked_user.clone()),
                                false => TurnSaid::at(row, said),
                            };
                        }
                        s.desk = Some(desk);
                        let plan = chatgpt::Account::from_secret(&key).is_some();
                        let window = s.context_window(provider, &model, plan);
                        let size = context.map(|(used, parts)| {
                            malakt_ai::compact::ContextSize::new(used, window, &parts)
                        });
                        let notes = s.screen_notes(&turns, window, size, cx)?;
                        s.pool_rules.clone_from(&notes.system);
                        Ok::<_, String>(((window, s.alone), s.speaking_bot(cx)?.id, notes))
                    })
                    .map_err(gone)??;
                Ok(((provider, model, effort, key), bot, notes, all, room))
            })?;
        let (provider, model, effort, key) = seat;
        let (all, plugins) = all;
        self.keep_whole(start.chat, alone);
        let wired = Arc::new(Wired {
            desk: self.clone(),
            live: self.live(start.chat),
            ticket,
            chat: start.chat.to_owned(),
            pays: self.conversation_of(start.chat),
            bot,
            provider,
            model: model.clone(),
            effort,
            key,
            context: Mutex::default(),
            kept: Some(kept::Keep {
                kept: self.kept.clone(),
                chat: start.chat.to_owned(),
            }),
            work,
            remembers: true,
        });
        let local = provider == Provider::Local;
        let media = if local {
            Media::Images
        } else {
            Media::for_model(provider, &model)
        };
        Ok(Setup {
            model,
            effort,
            system: notes.system,
            note: format!("{}{}", notes.before, notes.after),
            tools: toolbox::offered(all),
            plugins,
            window,
            media,
            chat_stream: match (local, malakt_ai::usage::asks_usage(provider)) {
                (true, _) => ChatStream::Off,
                (false, true) => ChatStream::TextAndUsage,
                (false, false) => ChatStream::Text,
            },
            show_writing: !apart,
            line: wired.clone(),
            uses: wired,
        })
    }

    fn coordinator(&self, chat: &str, bot: &str) -> Result<Coordinator, String> {
        let own = malakt_core::new_id();
        let ticket = self.bridge.ticket(&route_of(chat));
        let (live, config) = (self.live(chat), self.config.clone());
        let (provider, model, key) = self.bridge.ask(&ticket, async move |cx| {
            let (provider, model) = live
                .read_with(cx, |s, _| (s.provider, s.coordinator_model()))
                .map_err(gone)?;
            let key = Session::coordinator_key(&config, provider, cx).await?;
            Ok((provider, model, key))
        })?;
        let line = Arc::new(Wired {
            desk: self.clone(),
            live: self.live(chat).beside(),
            ticket,
            chat: own,
            pays: self.conversation_of(chat),
            bot: bot.to_owned(),
            provider,
            model: model.clone(),
            effort: Effort::Default,
            key,
            context: Mutex::default(),
            kept: None,
            work: None,
            remembers: false,
        });
        Ok(Coordinator { model, line })
    }

    fn expected(&self, chat: &str) -> Vec<String> {
        let chat = chat.to_owned();
        let told = self.of_session(move |s, cx| s.db.read(cx).store.expected_in(&chat).ok());
        told.ok().flatten().unwrap_or_default()
    }

    fn learn(&self, chat: &str, operations: &[String]) {
        let (chat, operations) = (chat.to_owned(), operations.to_vec());
        let learnt = self.of_session(move |s, cx| {
            let learnt =
                s.db.update(cx, |db, _| db.store.learn_in(&chat, &operations));
            if let Err(e) = learnt {
                s.error = Some(e.to_string().into());
                cx.notify();
            }
        });
        drop(learnt);
    }

    fn splits(&self, chat: &str, _: &str) -> bool {
        !open(&self.whole).contains(chat)
    }

    fn read(&self, chat: &str, message: &Message) -> Result<Read, String> {
        if self.apart(chat) {
            return Ok(Read {
                words: message.text.clone(),
                failed: Vec::new(),
            });
        }
        let (live, config, text) = (self.live(chat), self.config.clone(), message.text.clone());
        let row = message.row;
        let carried = super::follow::carried_in(&message.refs);
        let (root, own) = (self.session.clone(), chat.to_owned());
        let ticket = self.bridge.ticket(chat);
        self.bridge.ask(&ticket, async move |cx| {
            root.update(cx, |root, cx| root.follow_room(&own, cx))
                .map_err(gone)?;
            let [tasks, workspaces, comments] = carried;
            let (extra, _) = live
                .update(cx, |s, cx| {
                    if text != REACTION_TURN {
                        s.turn_user.hear(row, &text);
                    }
                    s.read_attached(&tasks, &workspaces, &comments, cx)
                })
                .map_err(gone)??;
            let mut read = Read {
                words: format!("{text}{extra}"),
                failed: Vec::new(),
            };
            for link in find_links(&text) {
                let (added, failed) = Session::read_source(&live, &config, &link, cx).await;
                read.words.push_str(&added);
                read.failed.extend(failed);
            }
            Ok(read)
        })
    }

    fn asker(&self, bot: &str) -> Option<String> {
        let bot = bot.to_owned();
        let name = self.of_session(move |s, cx| {
            let bot = s.db.read(cx).store.ai_bot_or_main(Some(&bot));
            bot.map(|bot| bot.name).ok()
        });
        name.ok().flatten()
    }

    fn question(&self, chat: &str, call: &ToolCall) -> (String, Option<String>) {
        let (live, call) = (self.live(chat), call.clone());
        let text = self.bridge.ask(&self.bridge.ticket(chat), async move |cx| {
            live.read_with(cx, |s, cx| s.confirmation_text(&call, cx))
                .map_err(gone)
        });
        (text.unwrap_or_else(|why| why), None)
    }

    fn summary(&self, call: &ToolCall) -> String {
        let asked = call.clone();
        let told = self.of_session(move |s, cx| s.step_summary(&asked, cx));
        told.unwrap_or_else(|_| tools::summary(&call.name, &call.args))
    }

    fn opened(&self, call: &ToolCall, output: &str) -> Option<String> {
        opened_summary(call, output)
    }

    fn row_tab(&self, call: &ToolCall, output: Option<&str>) -> Option<u64> {
        if call.name != crate::term::bot::TOOL {
            return None;
        }
        let (args, output) = (call.args.clone(), output.map(str::to_owned));
        let told =
            self.of_session(move |_, cx| crate::term::bot::row_tab(&args, output.as_deref(), cx));
        told.ok().flatten()
    }

    fn made(&self, _: &str, call: &ToolCall, output: &str) -> Vec<Value> {
        if matches!(
            call.name.as_str(),
            malakt_ai::tools::GENERATE_IMAGE | malakt_ai::tools::GENERATE_SPEECH
        ) {
            return made_file(output)
                .map(|item| item_json(&item))
                .into_iter()
                .collect();
        }
        if call.name != crate::term::bot::TOOL {
            return Vec::new();
        }
        let run = malakt_ai::agent::resume_of(output);
        run.map(|run| item_json(&Item::Agent(run)))
            .into_iter()
            .collect()
    }

    fn awaits_agents(&self, chat: &str) -> bool {
        let agents = open(&self.agents);
        agents.get(chat).is_some_and(|reports| reports.left() > 0)
    }

    fn take_report(&self, chat: &str, _: bool) -> Option<String> {
        let reports = open(&self.agents).get(chat).cloned()?;
        reports.ready(None)
    }

    fn drop_routes(&self, chat: &str) {
        self.bridge.halt(&route_of(chat), |_| {});
    }

    fn halted(&self, chat: &str) {
        kept::lock(&self.kept).close(chat);
        let (live, agents, own) = (self.live(chat), self.agents.clone(), chat.to_owned());
        self.bridge.halt(chat, move |cx| {
            open(&agents).remove(&own);
            drop(live.reach(cx, false, |s, cx| {
                if s.kill_command() | s.kill_agents() {
                    cx.notify();
                }
            }));
        });
    }

    fn warn(&self, _: &str, why: &str) {
        let why: SharedString = why.to_owned().into();
        drop(self.of_session(move |s, cx| {
            s.error = Some(why);
            cx.notify();
        }));
    }

    fn changed(&self, chat: &str, version: u64) {
        drop(self.changes.try_send((chat.to_owned(), version)));
    }

    fn ended(&self, chat: &str, done: Result<(), String>) {
        if let Some(lent) = open(&self.apart).get(chat) {
            drop(lent.ended.try_send(done));
        }
    }
}

struct Wired {
    desk: Desk,
    live: Live,
    ticket: Ticket,
    chat: String,
    pays: String,
    bot: String,
    provider: Provider,
    model: String,
    effort: Effort,
    key: String,
    context: Mutex<Option<u32>>,
    kept: Option<kept::Keep>,
    work: Option<malakt_ai::side::Work>,
    remembers: bool,
}

impl Wired {
    fn ask<T, F>(&self, work: F) -> Result<T, String>
    where
        T: Send + 'static,
        F: AsyncFnOnce(Live, AiConfig, &mut AsyncApp) -> Result<T, String> + Send + 'static,
    {
        let (live, config) = (self.live.clone(), self.desk.config.clone());
        let work = async move |cx: &mut AsyncApp| work(live, config, cx).await;
        self.desk.bridge.ask(&self.ticket, work)
    }

    fn ask_cli(&self, cli: Cli, body: &Value, on_text: &dyn Fn(&str)) -> Result<Value, String> {
        let prompt = body.as_str().ok_or_else(|| cli.no_prompt())?.to_owned();
        let (live, config) = (self.live.clone(), self.desk.config.clone());
        let (key, model, effort) = (self.key.clone(), self.model.clone(), self.effort);
        let keep = self.kept.clone();
        let (work, remembers) = (self.work.clone(), self.remembers);
        self.desk
            .bridge
            .follow(&self.ticket, on_text, async move |tell, cx| {
                let mut writing = Writing {
                    told: String::new(),
                    tell,
                };
                let ask = CliAsk {
                    key: &key,
                    model: &model,
                    effort,
                    prompt,
                    writing: Some(&mut writing),
                    keep,
                    work,
                    remembers,
                };
                Session::ask_cli(&live, &config, cli, ask, cx).await
            })
    }
}

impl Line for Wired {
    fn seer(&self) -> Option<String> {
        malakt_ai::inputs::seer(self.provider, &self.model)
    }

    fn see(&self, seer: &str, asked: &[Turn]) -> Result<(Wire, Value), String> {
        let (provider, key, chat) = (self.provider, self.key.clone(), self.chat.clone());
        let model = seer.to_owned();
        let endpoint = self.ask(async move |live, config, cx| {
            let seat = (model.as_str(), Effort::Default);
            Session::service_endpoint(&live, &config, provider, &key, seat, &chat, cx).await
        })?;
        let body = malakt_ai::talk::asked_to_see(seer, &endpoint, asked);
        let response = (self.desk.config.post)(&endpoint.url, &endpoint.headers, &body, &|_| {})?;
        let (model, pays, wire) = (seer.to_owned(), self.pays.clone(), endpoint.wire);
        self.ask(async move |_, _, cx| {
            cx.update(|cx| count_use(Some(&pays), provider, &model, wire, &response, cx));
            Ok((wire, response))
        })
    }

    fn endpoint(&self) -> Result<Endpoint, String> {
        if Cli::of(self.provider).is_some() {
            return Ok(Endpoint {
                wire: Wire::Cursor,
                url: String::new(),
                headers: Vec::new(),
                fallbacks: false,
                prefix_ttl: None,
                plan: false,
                speed: Default::default(),
            });
        }
        let model = self.model.clone();
        if self.provider == Provider::Local {
            let (server, lacks, context) = self.ask(async move |live, config, cx| {
                let (server, catalog) = Session::local_service(&live, &config, &model, cx).await?;
                let entry = catalog.iter().find(|m| m.id == model);
                let mut lacks = Vec::new();
                if entry.and_then(|m| m.tools) == Some(false) {
                    lacks.push(Lack::Tools);
                }
                if entry.and_then(|m| m.vision) == Some(false) {
                    lacks.push(Lack::Images);
                }
                Ok((server, lacks, entry.and_then(|m| m.context)))
            })?;
            for lack in lacks {
                self.learn(lack);
            }
            *open(&self.context) = context;
            return Ok(local::endpoint(&server, &self.key));
        }
        let (provider, key, effort) = (self.provider, self.key.clone(), self.effort);
        let chat = self.chat.clone();
        self.ask(async move |live, config, cx| {
            let seat = (model.as_str(), effort);
            Session::service_endpoint(&live, &config, provider, &key, seat, &chat, cx).await
        })
    }

    fn send(
        &self,
        endpoint: &Endpoint,
        body: &Value,
        on_text: &dyn Fn(&str),
    ) -> Result<Value, String> {
        if let Some(cli) = Cli::of(self.provider) {
            return self.ask_cli(cli, body, on_text);
        }
        if self.lacks().contains(&Lack::Tools) && self.desk.apart(&self.chat) {
            let model = self.model.clone();
            let label = self.ask(async move |live, _, cx| {
                live.read_with(cx, |s, _| s.model_label(&model))
                    .map_err(gone)
            })?;
            return Err(super::no_tools(&label));
        }
        let ticket = match crate::warm::key(&endpoint.url, body) {
            Some(key) => self.ask(async move |_, config, cx| {
                Ok(Session::wait_warm(&config.warming, key, cx).await)
            })?,
            None => None,
        };
        let fitted = (endpoint.wire == Wire::Ollama).then(|| {
            let mut body = body.clone();
            let context = *open(&self.context);
            local::fit_context(&mut body, context);
            body
        });
        let body = fitted.as_ref().unwrap_or(body);
        let response = (self.desk.config.post)(&endpoint.url, &endpoint.headers, body, &|text| {
            if let Some(ticket) = &ticket {
                ticket.started();
            }
            on_text(text);
        })?;
        if self.provider == Provider::Local || !endpoint.wire.reads(&response) {
            return Ok(response);
        }
        let (provider, model, wire) = (self.provider, self.model.clone(), endpoint.wire);
        let pays = self.pays.clone();
        self.ask(async move |_, _, cx| {
            cx.update(|cx| count_use(Some(&pays), provider, &model, wire, &response, cx));
            Ok(response)
        })
    }

    fn fresh_artifacts(&self, turns: &[Turn]) -> Option<String> {
        let turns = turns.to_vec();
        let note = self.ask(async move |live, _, cx| {
            live.read_with(cx, |s, cx| {
                malakt_ai::fresh::note(&s.db.read(cx).store, &turns)
            })
            .map_err(gone)
        });
        note.ok().flatten()
    }

    fn lacks(&self) -> Vec<Lack> {
        if self.provider != Provider::Local {
            return Vec::new();
        }
        let model = self.model.clone();
        let known = self.ask(async move |live, _, cx| {
            live.read_with(cx, |s, _| s.local_lacks.get(&model).cloned())
                .map_err(gone)
        });
        known.ok().flatten().into_iter().flatten().collect()
    }

    fn service(&self) -> String {
        self.provider.label().to_owned()
    }

    fn named(&self, model: &str) -> String {
        let asked = model.to_owned();
        let label = self.ask(async move |live, _, cx| {
            live.read_with(cx, |s, _| s.model_label(&asked).to_string())
                .map_err(gone)
        });
        label.unwrap_or_else(|_| model.to_owned())
    }

    fn learn(&self, lack: Lack) -> bool {
        if self.provider != Provider::Local {
            return false;
        }
        let model = self.model.clone();
        let learned = self.ask(async move |live, _, cx| {
            live.update(cx, |s, _| {
                s.local_lacks.entry(model).or_default().insert(lack)
            })
            .map_err(gone)
        });
        learned.is_ok()
    }

    fn lack_notice(&self, lack: Lack) -> Option<String> {
        if self.desk.apart(&self.chat) {
            return None;
        }
        let model = self.model.clone();
        let notice = self.ask(async move |live, _, cx| {
            live.update(cx, |s, _| {
                let new = s.lack_noticed.insert(lack);
                new.then(|| lack_notice(&s.model_label(&model), lack))
            })
            .map_err(gone)
        });
        notice.ok().flatten()
    }
}

impl talk::Tools for Wired {
    fn bot(&self) -> String {
        self.bot.clone()
    }

    fn conversation(&self) -> String {
        self.chat.clone()
    }

    fn all(&self) -> Vec<wire::ToolDef> {
        let all = self.ask(async move |_, _, cx| Ok(cx.update(Session::all_tools).0));
        all.unwrap_or_default()
    }

    fn permit<'a>(&self, call: &'a ToolCall) -> (permit::Run, permit::Call<'a>) {
        let asked = call.clone();
        let known = self.ask(async move |live, _, cx| {
            let name = asked.name.as_str();
            let reads = cx
                .update(|cx| crate::plugins::plugin_tool(name, cx))
                .map(|(_, _, reads)| reads);
            let borrows = name == crate::term::bot::TOOL
                && cx.update(|cx| crate::term::bot::foreign(&asked.args, cx).is_some());
            let held = live.read_with(cx, |s, cx| {
                let apart = s.worker && !s.guest;
                let run = permit::Run {
                    automatic: s.auto,
                    instructed: s.unattended(),
                    parallel: apart && !s.auto && !s.read_only && !s.routine && !s.bot_talk(),
                    read_only: s.read_only,
                    auto_run: s.auto_run,
                    ..permit::Run::default()
                };
                let ruled = malakt_core::autonomy::Autonomy::load(&s.db.read(cx).store)
                    .unwrap_or_default()
                    .ruled(name, &asked.args);
                (run, apart, ruled)
            });
            Ok((reads, borrows, held.map_err(gone)?))
        });
        let (plugin_reads, borrows, (run, relayed, ruled)) = known.unwrap_or_default();
        let call = permit::Call {
            name: &call.name,
            args: &call.args,
            plugin_reads,
            borrows,
            relayed,
            always: false,
            ruled,
        };
        (run, call)
    }

    fn confirm(&self, _: &ToolCall) -> bool {
        false
    }

    fn run(&self, call: &ToolCall) -> Result<String, String> {
        let call = call.clone();
        let (desk, chat) = (self.desk.clone(), self.chat.clone());
        self.ask(async move |live, config, cx| {
            if call.name == crate::term::bot::TOOL {
                cx.update(|cx| {
                    if let Some((id, _)) = crate::term::bot::foreign(&call.args, cx) {
                        crate::term::shared(cx).update(cx, |terms, cx| terms.lend(id, cx));
                    }
                });
            }
            let instructed = live
                .read_with(cx, |s, _| s.unattended() || s.auto)
                .map_err(gone)?;
            let done = malakt_words::built_in(malakt_words::held)
                .during(Session::run_tool(&live, &config, &call, instructed, cx))
                .await?;
            let reports = live.read_with(cx, |s, _| s.agent_wait.reports.clone());
            desk.keep_agents(&chat, reports.map_err(gone)?);
            done.map_err(|ToolError::Failed(why)| why)
        })
    }
}

#[cfg(test)]
mod tests;
