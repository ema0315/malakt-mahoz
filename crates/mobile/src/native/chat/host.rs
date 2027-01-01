use super::{
    agent, attached, gh, hands, history, line, open, peers, reactions, saved_chat, system, talks,
    usage, with_carried, work, Turn, Values, PLACE,
};
use crate::native::chat::hands::{held, Hands, Reach, Shared};
use crate::native::seat;
use anyhow::{ensure, Context, Result};
use malakt_ai::files::{FilePart, Shelf};
use malakt_ai::permit;
use malakt_ai::provider::{Effort, Endpoint, Wire};
use malakt_ai::talk::{
    asked_to_see, ChatState, Coordinator, Decision, Host, Line, Message, Rooms, Row, SentAs, Setup,
    Start, WaitState, WaitingAct,
};
use malakt_ai::tools::THREAD_NOTE;
use malakt_ai::usage::Tokens;
use malakt_ai::wire::{ToolCall, Turn as Said};
use malakt_core::chats::{self, ThreadOf};
use malakt_core::{lock, now_ms, Store};
use malakt_words::{say, tell};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const POLL: Duration = Duration::from_secs(25);
const PACE: Duration = Duration::from_millis(100);
const FIRST: u64 = 1 << 40;

type Own = Hands<'static, 'static>;

#[derive(Clone)]
struct Seat {
    values: Values,
    place: Option<agent::Place>,
}

struct Desk {
    rooms: Rooms,
    phone: Arc<Phone>,
}

struct Live {
    desk: &'static Desk,
    base: usize,
    workspace: Option<String>,
    files: Vec<FilePart>,
    hands: Vec<Arc<Own>>,
    goes: Vec<Value>,
}

impl Live {
    fn new(desk: &'static Desk, base: usize, workspace: Option<String>) -> Self {
        Self {
            desk,
            base,
            workspace,
            files: Vec::new(),
            hands: Vec::new(),
            goes: Vec::new(),
        }
    }

    fn collect_moves(&mut self) -> bool {
        let before = self.goes.len();
        let made = self.hands.iter().flat_map(|hands| hands.moves());
        self.goes.extend(made.map(|mut go| {
            go["n"] = json!(MOVES.fetch_add(1, Ordering::Relaxed) + 1);
            go
        }));
        self.goes.len() > before
    }
}

fn show_moves(chat: &str) {
    let desk = {
        let mut lives = held(&LIVE);
        let live = lives.get_mut(chat);
        live.and_then(|live| live.collect_moves().then_some(live.desk))
    };
    if let Some(desk) = desk {
        desk.rooms.tell(chat);
    }
}

struct Phone {
    path: PathBuf,
    store: &'static Shared<'static>,
    web: ureq::Agent,
    seats: Mutex<BTreeMap<String, Seat>>,
}

static DESKS: Mutex<BTreeMap<PathBuf, &'static Desk>> = Mutex::new(BTreeMap::new());
static MOVES: AtomicU64 = AtomicU64::new(0);
static LIVE: Mutex<BTreeMap<String, Live>> = Mutex::new(BTreeMap::new());

fn told(why: anyhow::Error) -> String {
    why.to_string()
}

impl Desk {
    fn build(phone: Phone) -> Result<&'static Self> {
        crate::native::answer_as_a_phone();
        let kept = Arc::new(Mutex::new(Store::open(&phone.path)?));
        let shelf = Shelf::new(phone.path.with_file_name("ai-files"));
        let phone = Arc::new(phone);
        let rooms = Rooms::new(kept, shelf, phone.clone());
        Ok(Box::leak(Box::new(Self { rooms, phone })))
    }

    fn of(s: &Store, web: &ureq::Agent) -> Result<&'static Self> {
        let path = s.path().context(say!("プロファイルを開いてください"))?;
        let mut desks = held(&DESKS);
        if let Some(desk) = desks.get(path) {
            return Ok(desk);
        }
        let desk = Self::build(Phone::new(path.to_owned(), web.clone())?)?;
        desks.insert(path.to_owned(), desk);
        Ok(desk)
    }
}

impl Desk {
    fn leave(&self, chat: &str) {
        let branches = self.rooms.running().into_iter();
        let branches = branches.filter(|id| self.rooms.origin(id).as_deref() == Some(chat));
        let branches: Vec<String> = branches.collect();
        let mut seats = held(&self.phone.seats);
        let Some(seat) = seats.remove(chat) else {
            return;
        };
        for id in branches {
            seats.entry(id).or_insert_with(|| seat.clone());
        }
    }
}

fn live(chat: &str) -> Option<&'static Desk> {
    let desk = held(&LIVE).get(chat).map(|live| live.desk)?;
    (!desk.rooms.rests(chat)).then_some(desk)
}

fn listed(chat: &str) -> Option<&'static Desk> {
    held(&LIVE).get(chat).map(|live| live.desk)
}

pub(super) fn speaks(chat: &str) -> bool {
    live(chat).is_some()
}

pub(crate) fn items(chat: &str) -> Option<Vec<Value>> {
    live(chat)?.rooms.items(chat).ok()
}

pub(crate) fn before(chat: &str) -> Option<Vec<Value>> {
    let mut items = items(chat)?;
    items.truncate(held(&LIVE).get(chat)?.base);
    Some(items)
}

pub(crate) fn branch(chat: &str, at: usize) -> Option<String> {
    let desks: Vec<&'static Desk> = held(&DESKS).values().copied().collect();
    let (desk, found) = desks
        .into_iter()
        .find_map(|desk| Some((desk, desk.rooms.branch(chat, at)?)))?;
    if desk.rooms.rests(&found) {
        return None;
    }
    let items = desk.rooms.items(&found).ok()?;
    let own = items.iter().position(|item| item["k"] == "user");
    let base = own.map_or(items.len(), |at| at + 1);
    let mut lives = held(&LIVE);
    let workspace = lives.get(chat).and_then(|live| live.workspace.clone());
    lives
        .entry(found.clone())
        .or_insert_with(|| Live::new(desk, base, workspace));
    Some(found)
}

pub(super) fn asks_on(chat: &str, asker: &str) {
    if let Some(desk) = live(asker) {
        desk.rooms.asks_on(chat, Some(asker));
    }
}

pub(super) fn confirm(
    chat: &str,
    turn: &Turn,
    asked: (&str, &str, Option<&str>),
    once: bool,
) -> Option<bool> {
    let desk = live(chat)?;
    let going = || turn.going();
    Some(desk.rooms.confirm(chat, &turn.chat, asked, once, &going))
}

pub(super) fn decide(chat: &str, ask: u64, answer: work::Answer) -> Option<Result<()>> {
    let answer = match answer {
        work::Answer::Allow => Decision::Allow,
        work::Answer::Always => Decision::Always,
        work::Answer::Deny => Decision::Deny,
    };
    let done = listed(chat)?.rooms.decide(chat, ask, answer);
    Some(done.map_err(anyhow::Error::msg))
}

pub(super) fn stop(chat: &str) -> bool {
    let desk = listed(chat);
    if let Some(desk) = desk {
        desk.rooms.stop(chat);
    }
    desk.is_some()
}

pub(crate) fn delete(chat: &str) -> Result<()> {
    match listed(chat) {
        Some(desk) => desk.rooms.delete_chat(chat).map_err(anyhow::Error::msg),
        None => Ok(()),
    }
}

pub(crate) fn reread(chat: &str) -> Result<()> {
    match listed(chat) {
        Some(desk) => desk.rooms.reread(chat).map_err(anyhow::Error::msg),
        None => Ok(()),
    }
}

fn message(s: &Store, text: &str, files: &[Value]) -> Message {
    Message {
        text: text.to_owned(),
        files: attached::parts(&attached::asked(s, "", files)),
        place: PLACE.into(),
        ..Message::default()
    }
}

pub(super) fn steer(chat: &str, mark: &str, text: &str, files: &[Value]) -> Option<Result<Value>> {
    let desk = listed(chat)?;
    let mut message = message(&held(desk.phone.store), text, files);
    message.mark = Some(mark.to_owned());
    let lives = held(&LIVE);
    message.workspace.clone_from(&lives.get(chat)?.workspace);
    let sent = desk.rooms.state(chat).and_then(|state| {
        let sent = desk.rooms.say(chat, &state.bot, message, None)?;
        Ok(json!({"taken": true, "shown": sent.state != SentAs::Moved}))
    });
    Some(sent.map_err(anyhow::Error::msg))
}

pub(super) fn waiting(chat: &str, mark: &str, act: &str) -> Option<Result<Value>> {
    let desk = listed(chat)?;
    let done = || {
        let act: WaitingAct = serde_json::from_value(json!(act))?;
        let state = desk.rooms.state(chat).map_err(anyhow::Error::msg)?;
        let mut rows = state.rows.iter();
        let row = rows.find(|row| row.mark.as_deref() == Some(mark));
        let id = row
            .and_then(|row| row.id)
            .context(tell(work::SENT_ALREADY))?;
        let done = desk.rooms.waiting(chat, id, act);
        done.map_err(anyhow::Error::msg)?;
        Ok(json!({}))
    };
    Some(done())
}

pub(super) fn watch(chat: &str, after: u64) -> Option<Value> {
    let desk = listed(chat)?;
    let seen = after.checked_sub(FIRST);
    let state = desk.rooms.watch(chat, seen, POLL).and_then(|news| {
        if seen.is_some() && news.is_some_and(|state| !state.writing.is_empty()) {
            std::thread::sleep(PACE);
        }
        desk.rooms.state(chat)
    });
    let Ok(state) = state else {
        std::thread::sleep(PACE);
        return Some(json!({
            "revision": after, "running": false, "steps": [], "asks": null, "text": "",
        }));
    };
    let (base, goes) = held(&LIVE)
        .get(chat)
        .map_or((0, Vec::new()), |live| (live.base, live.goes.clone()));
    let mut seen = seen_as(desk, chat, &state, base);
    seen["goes"] = json!(goes);
    Some(seen)
}

fn steps(row: &Row) -> impl Iterator<Item = Value> + '_ {
    row.steps
        .iter()
        .map(|step| json!({"t": step.text, "s": step.state, "d": step.detail}))
}

fn wait(row: &Row) -> Option<Value> {
    let wait = row.wait.as_ref()?;
    let acts: Vec<Value> = wait
        .acts
        .iter()
        .map(|act| match act {
            WaitingAct::Now => json!({"id": "now", "icon": "zap", "name": say!("止めて送信")}),
            WaitingAct::Parallel => {
                json!({"id": "parallel", "icon": "split", "name": say!("並列にする")})
            }
            WaitingAct::Cancel => {
                json!({"id": "cancel", "icon": "x", "name": say!("キャンセル"; "queue")})
            }
            WaitingAct::Back => json!({"id": "back", "icon": "merge", "name": say!("続きにする")}),
        })
        .collect();
    let (icon, text) = match wait.state {
        WaitState::Routing => ("", say!("振り分け中").to_owned()),
        WaitState::Queued => ("clock", say!("送信待ち").to_owned()),
        WaitState::Unread => ("circle-alert", say!("未送信").to_owned()),
        WaitState::Parallel => {
            let title = wait.title.as_deref().unwrap_or_default();
            ("messages-square", say!("並列: {title}", title))
        }
    };
    let mut told = json!({"icon": icon, "text": text, "acts": acts});
    if wait.state == WaitState::Parallel {
        told["thread"] = json!(row.at);
    }
    Some(told)
}

fn row_of(row: &Row) -> Value {
    match row.kind {
        "user" => {
            let files: Vec<Value> = row
                .files
                .iter()
                .map(|file| {
                    let mut file = file.clone();
                    file["image"] = json!(file["kind"] == "image");
                    file
                })
                .collect();
            json!({"kind": "me", "text": row.text, "mark": row.mark.as_deref().unwrap_or_default(),
                "files": chats::files_shown(&files), "wait": wait(row)})
        }
        "steps" => json!({"kind": "steps", "steps": steps(row).collect::<Vec<_>>()}),
        "bot" => json!({"kind": "bot", "text": row.text}),
        _ => json!({"kind": "note", "text": row.text}),
    }
}

fn seen_as(desk: &Desk, chat: &str, state: &ChatState, base: usize) -> Value {
    let (told, own): (Vec<&Row>, Vec<&Row>) = state.rows.iter().partition(|row| row.at < base);
    let said = own.iter().filter(|row| row.kind == "bot");
    let writing = Some(state.writing.trim()).filter(|text| !text.is_empty());
    let text: Vec<&str> = said.map(|row| row.text.as_str()).chain(writing).collect();
    let mut rows = Vec::new();
    if own.iter().any(|row| row.kind == "user") {
        let waits = |row: &&Row| {
            let wait = row.wait.as_ref();
            wait.is_some_and(|wait| matches!(wait.state, WaitState::Routing | WaitState::Queued))
        };
        rows = own.iter().map(|row| row_of(row)).collect();
        if let Some(text) = writing {
            let at = own.iter().position(waits).unwrap_or(rows.len());
            rows.insert(at, json!({"kind": "bot", "text": text, "writing": true}));
        }
    }
    let apart = own.iter().filter(|row| {
        let wait = row.wait.as_ref();
        wait.is_some_and(|wait| wait.done == Some(false))
    });
    let asks = desk.rooms.asking(chat).map(|ask| {
        json!({"id": ask.id, "tool": ask.tool, "text": ask.text, "pc": ask.pc.unwrap_or_default()})
    });
    json!({
        "revision": state.version + FIRST,
        "running": !desk.rooms.rests(chat),
        "since": state.since,
        "steps": own.iter().flat_map(|row| steps(row)).collect::<Vec<_>>(),
        "asks": asks,
        "doing": state.doing,
        "text": text.join("\n\n"),
        "rows": rows,
        "apart": apart.map(|row| row.at).collect::<Vec<_>>(),
        "reacted": told.last().map(|row| &row.bot_reactions),
    })
}

fn put(desk: &'static Desk, original: &Value, v: &Values) -> Result<()> {
    let id = original["id"].as_str().context(say!("会話を開けません"))?;
    let bot = original["bot"]
        .as_str()
        .context(say!("bot を選択してください"))?;
    let text = v.get("message").map(String::as_str).unwrap_or_default();
    let files = attached::chosen(&original["files"]);
    let again = original["again"] == true;
    let anew = !again && original["hears"] != true && original["edit"].is_null();
    ensure!(
        v.get("model").is_some_and(|model| !model.trim().is_empty())
            && (!anew || !text.trim().is_empty() || !files.is_empty()),
        say!("モデルとメッセージを入力してください")
    );
    let (mut message, kept, place) = {
        let s = held(desk.phone.store);
        let kept = history(&s, id, bot)?.len();
        (message(&s, text, &files), kept, agent::Place::of(&s, v)?)
    };
    message.workspace = original["workspace"].as_str().map(str::to_owned);
    let own = usize::from(!message.files.is_empty()) + usize::from(!text.trim().is_empty());
    let seat = Seat {
        values: v.clone(),
        place,
    };
    held(&desk.phone.seats).insert(id.to_owned(), seat);
    let thread: Option<ThreadOf> = serde_json::from_value(original["thread"].clone()).ok();
    let mut lives = held(&LIVE);
    let base = kept + if anew { own } else { 0 };
    lives
        .entry(id.to_owned())
        .or_insert_with(|| Live::new(desk, base, message.workspace.clone()));
    let sent = if original["hears"] == true {
        desk.rooms.answer_reactions(id, PLACE).map(drop)
    } else if again {
        desk.rooms.again(id)
    } else if anew {
        desk.rooms.say(id, bot, message, thread).map(drop)
    } else {
        let at = original["edit"]["at"]
            .as_u64()
            .context(malakt_words::tell(super::CHANGED))?;
        let text = original["edit"]["text"].as_str().unwrap_or_default();
        desk.rooms.edit(id, at as usize, text)
    };
    if sent.is_err() && desk.rooms.rests(id) {
        lives.remove(id);
    }
    sent.map_err(anyhow::Error::msg)
}

fn ended(chat: &str) -> Option<Live> {
    let mut seen = None;
    loop {
        let desk = {
            let mut lives = held(&LIVE);
            let desk = lives.get(chat)?.desk;
            if desk.rooms.rests(chat) {
                desk.leave(chat);
                return lives.remove(chat);
            }
            desk
        };
        if let Ok(Some(state)) = desk.rooms.watch(chat, seen, POLL) {
            seen = Some(state.version);
        }
    }
}

pub(super) fn ask(
    s: &mut Store,
    original: &Value,
    v: &Values,
    web: &ureq::Agent,
) -> Result<Option<Value>> {
    let id = original["id"].as_str().context(say!("会話を開けません"))?;
    let follows = original["follow"] == true;
    let old = original["routine"].is_string() || s.path().is_none();
    if !follows && (old || !speaks(id) && work::speaks(id)) {
        return Ok(None);
    }
    if !follows {
        put(Desk::of(s, web)?, original, v)?;
        work::nudge();
    }
    let mut done = ended(id);
    seat::settle(s, id, seat::sent(v))?;
    let bot = original["bot"].as_str().unwrap_or_default();
    let workspace = original["workspace"].as_str();
    let mut chat = open(s, bot, Some(id.to_owned()), workspace, None)?;
    let last = chat["history"].as_array().into_iter().flatten().rev();
    let mut last = last.filter(|row| matches!(row["k"].as_str(), Some("error" | "assistant")));
    let failed = last.next().filter(|row| row["k"] == "error");
    if let Some(failed) = failed.map(|row| row["t"].clone()) {
        chat["failed"] = failed;
    }
    if let Some(live) = &mut done {
        live.collect_moves();
        chat["goes"] = json!(live.goes);
    }
    let mut jobs = Vec::new();
    for hands in done.into_iter().flat_map(|live| live.hands) {
        let made = hands.outcome();
        jobs.extend(made.jobs);
        if let Some(account) = made.account {
            chat["github"] = account;
        }
    }
    chat["jobs"] = json!(jobs);
    Ok(Some(chat))
}

fn untold(s: &Store, start: &Start) -> Result<Option<ThreadOf>> {
    let noted = |turn: &Said| matches!(turn, Said::User(text) if text.contains(THREAD_NOTE));
    let answered = |turn: &Said| matches!(turn, Said::Assistant { .. });
    if start.turns.iter().any(noted) || !start.turns.iter().any(answered) {
        return Ok(None);
    }
    let own = chats::threads(s)?.into_iter().find(|t| t.id == start.chat);
    Ok(own.map(|thread| thread.of))
}

struct Voice {
    phone: Phoned,
    chat: String,
    seat: Seat,
    model: String,
    effort: Effort,
    turn: Option<Turn>,
    turns: Vec<Said>,
}

struct Phoned {
    store: &'static Shared<'static>,
    web: ureq::Agent,
}

impl Line for Voice {
    fn service(&self) -> String {
        line::service(&self.seat.values)
    }

    fn seer(&self) -> Option<String> {
        line::seer(&self.seat.values, &self.model)
    }

    fn see(&self, seer: &str, asked: &[Said]) -> Result<(Wire, Value), String> {
        let web = line::Web {
            place: self.seat.place.clone(),
            agent: &self.phone.web,
        };
        let endpoint = web.endpoint(&self.seat.values, seer, Effort::Default);
        let endpoint = endpoint.map_err(told)?;
        let body = asked_to_see(seer, &endpoint, asked);
        let open = lock::allows_outside(&held(self.phone.store), now_ms() / 1000);
        if !open.map_err(|why| why.to_string())? {
            return Err(say!("ロック中です").into());
        }
        let letter = hands::Letter {
            values: &self.seat.values,
            endpoint: &endpoint,
            body: &body,
            model: seer,
            effort: Effort::Default,
            turns: asked,
            turn: None,
        };
        let said = web.send(&letter, &|_| {})?;
        let tokens = malakt_ai::usage::tokens(endpoint.wire, &said);
        web.spent(&self.seat.values, seer, tokens);
        Ok((endpoint.wire, said))
    }

    fn endpoint(&self) -> Result<Endpoint, String> {
        let web = line::Web {
            place: self.seat.place.clone(),
            agent: &self.phone.web,
        };
        let endpoint = web.endpoint(&self.seat.values, &self.model, self.effort);
        let mut endpoint = endpoint.map_err(told)?;
        if endpoint.plan {
            let speed = super::agent::speed(&held(self.phone.store), &self.model);
            endpoint.speed = speed.map_err(told)?;
        }
        Ok(endpoint)
    }

    fn send(
        &self,
        endpoint: &Endpoint,
        body: &Value,
        on_text: &dyn Fn(&str),
    ) -> Result<Value, String> {
        if self.turn.is_some() {
            show_moves(&self.chat);
        }
        let open = lock::allows_outside(&held(self.phone.store), now_ms() / 1000);
        if !open.map_err(|why| why.to_string())? {
            return Err(say!("ロック中です").into());
        }
        let mut turns = self.turns.clone();
        if let Some(live) = held(&LIVE).get(&self.chat) {
            turns.push(Said::Files(live.files.clone()));
        }
        let web = line::Web {
            place: self.seat.place.clone(),
            agent: &self.phone.web,
        };
        let letter = hands::Letter {
            values: &self.seat.values,
            endpoint,
            body,
            model: &self.model,
            effort: self.effort,
            turns: &turns,
            turn: self.turn.as_ref(),
        };
        let said = web.send(&letter, on_text)?;
        web.spent(&self.seat.values, &self.model, None);
        Ok(said)
    }

    fn fresh_artifacts(&self, turns: &[Said]) -> Option<String> {
        malakt_ai::fresh::note(&held(self.phone.store), turns)
    }
}

impl Phone {
    fn new(path: PathBuf, web: ureq::Agent) -> Result<Self> {
        let store = Box::leak(Box::new(Store::open(&path)?));
        Ok(Self {
            path,
            store: Box::leak(Box::new(Mutex::new(store))),
            web,
            seats: Mutex::default(),
        })
    }

    fn seat(&self, chat: &str) -> Option<Seat> {
        held(&self.seats).get(chat).cloned()
    }

    fn hands(chat: &str) -> Option<Arc<Own>> {
        held(&LIVE).get(chat)?.hands.last().cloned()
    }

    fn voice(&self, chat: &str, seat: Seat, model: String, effort: Effort) -> Voice {
        Voice {
            phone: Phoned {
                store: self.store,
                web: self.web.clone(),
            },
            chat: chat.to_owned(),
            seat,
            model,
            effort,
            turn: None,
            turns: Vec::new(),
        }
    }

    fn sit(&self, start: &Start) -> Result<Setup> {
        let chat = start.chat;
        let seat = self.seat(chat);
        let mut seat = seat
            .or_else(|| self.seat(start.origin?))
            .context(say!("サービスを選んでください"))?;
        let text = &start.message.text;
        let hears = text == reactions::TURN;
        seat.values.insert("message".into(), text.clone());
        if let Some(before) = Self::hands(chat) {
            before.carry(&mut seat.values);
        }
        held(&self.seats).insert(chat.to_owned(), seat.clone());
        if start.origin.is_some() {
            let desk = *held(&DESKS)
                .get(&self.path)
                .context(say!("会話を開けません"))?;
            let files = usize::from(!start.message.files.is_empty());
            let base = files + usize::from(!text.trim().is_empty());
            let workspace = start.message.workspace.clone();
            held(&LIVE)
                .entry(chat.to_owned())
                .or_insert_with(|| Live::new(desk, base, None))
                .workspace = workspace;
            work::nudge();
        }
        let turn = Turn::in_room(chat, start.stop.clone());
        work::sits(&turn);
        let v = &seat.values;
        let (hands, model, effort, system, note) = {
            let s = held(self.store);
            let bot = s.ai_bot(start.bot)?;
            let model = seat::model(&s, start.bot, v)?;
            let effort = seat::effort(&s, v, &model)?;
            let before = history(&s, chat, start.bot)?;
            let workspace = start.message.workspace.as_deref();
            let pc = work::Runner::new(&s, &turn, &bot, v, &before)?;
            let around = json!({"workspace": workspace, "thread": untold(&s, start)?});
            let system = system(&s, v, &bot, &around, pc.as_ref())?;
            let peers = peers::Peers {
                talks: talks(&self.web),
                bot: bot.clone(),
                workspace: workspace.map(str::to_owned),
                values: v.clone(),
                user: (!hears).then(|| text.clone()),
            };
            let memory = malakt_ai::tools::bot_memory_note(&bot);
            let runs = work::runs_note(v, &before);
            let notes: Vec<String> = [Some(memory), runs].into_iter().flatten().collect();
            let given = hands::Given::of(&s, v, false, pc.is_some(), true)?;
            let own = hands::Seat {
                bot,
                values: v.clone(),
                run: permit::Run {
                    strict: true,
                    ..Default::default()
                },
                pc,
                peers: Some(peers),
                routine: None,
            };
            drop(s);
            let hands = Arc::new(Hands::new(self.store, &turn, own, given));
            (hands, model, effort, system, notes.join("\n\n"))
        };
        if let Some(live) = held(&LIVE).get_mut(chat) {
            live.files.clear();
            live.hands.push(hands.clone());
        }
        let window = usage::seen_window(v, &model);
        let chat_stream = line::stream(v);
        let media = line::media(v, &model);
        let mut voice = self.voice(chat, seat, model.clone(), effort);
        voice.turn = Some(turn);
        voice.turns = start.turns.to_vec();
        let all = malakt_ai::talk::Tools::all(&*hands);
        Ok(Setup {
            model,
            effort,
            system,
            note,
            tools: malakt_ai::toolbox::offered(all),
            plugins: hands.plugins(),
            window,
            media,
            chat_stream,
            show_writing: true,
            line: Arc::new(voice),
            uses: hands,
        })
    }
}

impl Host for Phone {
    fn begin(&self, start: &Start) -> Result<Setup, String> {
        self.sit(start).map_err(told)
    }

    fn coordinator(&self, chat: &str, _: &str) -> Result<Coordinator, String> {
        let seat = self.seat(chat).ok_or(say!("サービスを選んでください"))?;
        let chosen = held(self.store).setting("mobile.ai.coordinator");
        let chosen = chosen.map_err(|why| why.to_string())?;
        let chosen = chosen.filter(|name| !name.trim().is_empty());
        let model = chosen.unwrap_or_else(|| seat.values["model"].clone());
        let model = model.trim().to_owned();
        let voice = self.voice(chat, seat, model.clone(), Effort::Default);
        Ok(Coordinator {
            model,
            line: Arc::new(voice),
        })
    }

    fn words(&self, chat: &str, message: &Message) -> Result<String, String> {
        if let Some(live) = held(&LIVE).get_mut(chat) {
            live.files.extend(message.files.iter().cloned());
        }
        with_carried(&mut held(self.store), &message.text).map_err(told)
    }

    fn asker(&self, bot: &str) -> Option<String> {
        Some(held(self.store).ai_bot(bot).ok()?.name)
    }

    fn question(&self, chat: &str, call: &ToolCall) -> (String, Option<String>) {
        match Self::hands(chat) {
            Some(hands) => hands.question(call),
            None => (call.name.clone(), None),
        }
    }

    fn summary(&self, call: &ToolCall) -> String {
        hands::label(self.store, call)
    }

    fn opened(&self, call: &ToolCall, output: &str) -> Option<String> {
        Some(work::named_row(&call.name, &call.args, output)?.0)
    }

    fn row_tab(&self, call: &ToolCall, output: Option<&str>) -> Option<u64> {
        Some(work::named_row(&call.name, &call.args, output?)?.1)
    }

    fn made(&self, chat: &str, call: &ToolCall, _: &str) -> Vec<Value> {
        let hands = Self::hands(chat);
        hands.map_or_else(Vec::new, |hands| hands.rows(&call.id))
    }

    fn used(&self, chat: &str, tokens: Tokens) {
        let Some(seat) = self.seat(chat) else {
            return;
        };
        let s = held(self.store);
        let bot = saved_chat(&s, chat).unwrap_or_default();
        let bot = bot["bot"].as_str().unwrap_or_default();
        if let Ok(model) = seat::model(&s, bot, &seat.values) {
            let mut values = seat.values.clone();
            values.insert(usage::PAYING.into(), chat.to_owned());
            usage::spent(seat.place.as_ref(), &values, &model, Some(tokens));
            usage::record(&s);
        }
    }

    fn halted(&self, chat: &str) {
        if let Err(why) = gh::stop(chat) {
            eprintln!("{why}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_talk_split_off_opens_before_it_is_ready_to_answer() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(dir.path().join("h2m9xw")).unwrap();
        let bot = s.create_ai_bot("q7xk2m", "").unwrap().id;
        let desk = Desk::of(&s, &ureq::Agent::new_with_defaults()).unwrap();
        let id = "k3vn8rtc";
        let not_ready = held(desk.phone.store);
        let say = |text| desk.rooms.say(id, &bot, message(&s, text, &[]), None);
        say("吾輩は猫である。").unwrap();
        let split = say("名前はまだ無い。").unwrap().id.unwrap();
        let mut state = desk.rooms.state(id).unwrap();
        while !state.rows.iter().any(|row| {
            let wait = row.wait.as_ref();
            row.id == Some(split) && wait.is_some_and(|wait| wait.state == WaitState::Queued)
        }) {
            let next = desk
                .rooms
                .watch(id, Some(state.version), Duration::from_secs(2));
            state = next.unwrap().expect("振り分けの終わり");
        }
        let seat = Seat {
            values: Values::from([("provider".into(), "local".into())]),
            place: None,
        };
        held(&desk.phone.seats).insert(id.into(), seat);
        say("どこで生れたか").unwrap();
        desk.rooms.waiting(id, split, WaitingAct::Parallel).unwrap();
        let own = branch(id, 1).unwrap();
        assert_eq!(items(&own).unwrap()[0]["t"], "名前はまだ無い。");
        assert_eq!(before(&own).unwrap().len(), 1);
        assert_eq!(watch(&own, 0).unwrap()["running"], true);
        assert!(stop(&own));
        desk.rooms.stop(id);
        drop(not_ready);
    }

    #[test]
    fn the_steps_of_a_row_are_shown_with_their_state_and_detail() {
        let row = Row {
            steps: vec![malakt_ai::talk::RowStep {
                text: "q7xk2mvp".into(),
                state: malakt_ai::talk::StepState::Done,
                detail: Some("k3vn8rtc".into()),
            }],
            ..Row::default()
        };
        assert_eq!(
            steps(&row).collect::<Vec<_>>(),
            [json!({"t": "q7xk2mvp", "s": "done", "d": "k3vn8rtc"})]
        );
    }

    #[test]
    fn a_call_of_a_talk_without_tools_in_hand_is_asked_by_its_name() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("h2m9xw");
        let phone = Phone::new(path, ureq::Agent::new_with_defaults()).unwrap();
        let call = ToolCall {
            id: "w4n9zt".into(),
            name: "k3vn8rtc".into(),
            args: json!({}),
        };
        assert_eq!(
            phone.question("m3kq9zt", &call),
            ("k3vn8rtc".to_owned(), None)
        );
    }

    #[test]
    fn a_command_is_summed_up_by_what_it_runs() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("h2m9xw");
        let phone = Phone::new(path, ureq::Agent::new_with_defaults()).unwrap();
        let call = ToolCall {
            id: "w4n9zt".into(),
            name: malakt_ai::tools::RUN_SHELL.into(),
            args: json!({"command": "q7xk2m"}),
        };
        assert_eq!(phone.summary(&call), "コマンドを実行: q7xk2m");
    }

    #[test]
    fn a_talk_with_no_service_has_no_model_to_see_in_its_place() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(dir.path().join("h2m9xw")).unwrap();
        let desk = Desk::of(&s, &ureq::Agent::new_with_defaults()).unwrap();
        assert_eq!(voice_of(&desk, Values::new(), "t4hz9w").seer(), None);
    }

    fn voice_of(desk: &Desk, values: Values, model: &str) -> Voice {
        let seat = Seat {
            values,
            place: None,
        };
        desk.phone
            .voice("k3vn8rtc", seat, model.into(), Effort::Default)
    }

    #[test]
    fn a_model_that_takes_no_images_has_one_of_the_same_service_see_for_it() {
        let dir = tempfile::tempdir().unwrap();
        let catalog = dir.path().join("w4n9zt.json");
        let listed = json!({"deepseek": {
            "q7xk2mvp": {"input": ["text"], "cost": 1.0, "retired": false},
            "t4hz9w": {"input": ["text", "image"], "cost": 1.0, "retired": false},
        }});
        std::fs::write(&catalog, listed.to_string()).unwrap();
        malakt_ai::inputs::start_with(catalog, Box::new(|_| Err(String::new())));
        let s = Store::open(dir.path().join("h2m9xw")).unwrap();
        let desk = Desk::of(&s, &ureq::Agent::new_with_defaults()).unwrap();
        let values = Values::from([("provider".into(), "deepseek".into())]);
        let voice = voice_of(&desk, values, "q7xk2mvp");
        let began = std::time::Instant::now();
        while voice.seer().is_none() && began.elapsed() < Duration::from_secs(2) {
            std::thread::yield_now();
        }
        assert_eq!(voice.seer().as_deref(), Some("t4hz9w"));
    }
}
