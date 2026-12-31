use malakt_words::{mark, say, tell};
use std::cell::RefCell;
use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use malakt_core::{chats, now_ms, reactions};
use serde_json::{json, Value};

use super::{brief, SharedLine, SharedTools};
use super::{
    open, All, Asked, Decision, Inner, Lead, Message, Read, Room, Setup, Start, INTERRUPTED,
};
use crate::api::ToolDef;
use crate::local::Lack;
use crate::provider::{Effort, Endpoint, Wire};
use crate::route::{Route, PROMPT};
use crate::talk::{
    ended_report, interrupted, Ask, ChatStream, Halt, Line, Step, Talk, ToolState, Tools,
    HEARD_GRACE, REACT, STILL_RUNNING,
};
use crate::wire::{Media, ToolCall, Turn};
use crate::{clip_tail, permit, tools, MAX_TOOL_OUTPUT_CHARS};

pub(super) const BROKEN: &str = mark!("処理が途中で止まりました");
const STOPPED: &str = mark!("中止しました");
const NO_REPLY: &str = mark!("返事が空でした");
const NOTHING_TO_REACT: &str = mark!("リアクションを付けるユーザーの発言がありません");

const LOOK: Duration = Duration::from_millis(150);

type Bells = HashMap<u64, Box<dyn Fn() + Send>>;

#[derive(Default)]
pub(super) struct Stop {
    rung: AtomicBool,
    unheard: Arc<AtomicUsize>,
    bells: Mutex<(u64, Bells)>,
}

#[derive(Clone, Default)]
pub struct Stopped(Arc<Stop>);

impl Stopped {
    pub fn rung(&self) -> bool {
        self.0.rung()
    }
}

pub(super) struct Question<'a> {
    pub shown_in: &'a str,
    pub by: Option<&'a str>,
    pub tool: &'a str,
    pub text: &'a str,
    pub pc: Option<&'a str>,
    pub once: bool,
}

enum Event<T> {
    Text(String),
    Done(Result<T, String>),
    Stopped,
}

impl Stop {
    pub(super) fn ring(&self) {
        let bells = open(&self.bells);
        self.rung.store(true, Ordering::SeqCst);
        bells.1.values().for_each(|bell| bell());
    }

    pub(super) fn listens(&self) -> bool {
        self.unheard.load(Ordering::SeqCst) > 0
    }

    fn rung(&self) -> bool {
        self.rung.load(Ordering::SeqCst)
    }

    fn unless<T: Send + 'static>(
        &self,
        on_text: &dyn Fn(&str),
        work: impl FnOnce(&dyn Fn(&str)) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        let (tell, events) = channel();
        let bell: Sender<Event<T>> = tell.clone();
        let own = {
            let mut bells = open(&self.bells);
            if self.rung() {
                return Err(String::new());
            }
            bells.0 += 1;
            let own = bells.0;
            let ring = move || drop(bell.send(Event::Stopped));
            bells.1.insert(own, Box::new(ring));
            own
        };
        let texts = self.unheard.clone();
        std::thread::spawn(move || {
            let write = |text: &str| {
                texts.fetch_add(1, Ordering::SeqCst);
                drop(tell.send(Event::Text(text.to_owned())));
            };
            let done = catch_unwind(AssertUnwindSafe(|| work(&write)));
            drop(tell.send(Event::Done(
                done.unwrap_or_else(|_| Err(malakt_words::tell(BROKEN).into())),
            )));
        });
        let done = loop {
            match events.recv() {
                Ok(Event::Text(text)) => {
                    if !self.rung() {
                        on_text(&text);
                    }
                    self.unheard.fetch_sub(1, Ordering::SeqCst);
                }
                Ok(Event::Done(done)) => break done,
                Ok(Event::Stopped) | Err(_) => break Err(String::new()),
            }
        };
        open(&self.bells).1.remove(&own);
        done
    }
}

struct Behind {
    call: ToolCall,
    done: Receiver<Result<String, String>>,
    ran: Option<Result<String, String>>,
}

fn end_row(item: &mut Value, state: &ToolState) {
    let since = item["since"].take();
    if let Some(item) = item.as_object_mut() {
        item.remove("since");
        item.remove("behind");
    }
    item["span"] = json!([since, now_ms()]);
    item["s"] = match state {
        ToolState::Denied => "denied",
        ToolState::Failed(_) => "failed",
        ToolState::Done(_) | ToolState::Running => "done",
    }
    .into();
    if let ToolState::Failed(why) = state {
        item["d"] = why.as_str().into();
    }
}

struct Seat {
    behind: Mutex<Vec<Behind>>,
    inner: Arc<Inner>,
    chat: String,
    serial: u64,
    stop: Arc<Stop>,
    model: String,
    line: SharedLine,
    uses: SharedTools,
}

impl Room {
    fn add_made(&mut self, made: Vec<Value>) {
        for row in made {
            let run = &row["run"]["id"];
            let known = run.is_string() && self.items.iter().any(|one| one["run"]["id"] == *run);
            if !known {
                self.items.push(row);
            }
        }
    }
}

impl Inner {
    fn own<'a>(&self, rooms: &'a mut All, chat: &str, serial: u64) -> Option<&'a mut Room> {
        let room = rooms.get_mut(chat)?;
        let own = room.run.as_ref().is_some_and(|run| run.serial == serial);
        own.then_some(room)
    }

    fn change<T>(&self, chat: &str, serial: u64, act: impl FnOnce(&mut Room) -> T) -> Option<T> {
        let mut rooms = open(&self.rooms);
        let room = self.own(&mut rooms, chat, serial)?;
        let done = act(room);
        self.touched(room);
        self.told(rooms, chat);
        Some(done)
    }

    pub(super) fn asked(&self, question: &Question, runs: &dyn Fn(&All) -> bool) -> bool {
        let Question {
            shown_in, by, once, ..
        } = *question;
        let tool = question.tool.to_owned();
        let id = self.number();
        let tell = |mut rooms: MutexGuard<'_, All>| {
            for chat in [Some(shown_in), by].into_iter().flatten() {
                if let Some(room) = rooms.get_mut(chat) {
                    self.touched(room);
                }
            }
            self.told(rooms, shown_in);
        };
        let mut rooms = open(&self.rooms);
        loop {
            let runs = runs(&rooms);
            let Some(room) = rooms.get_mut(shown_in) else {
                return false;
            };
            let own = room.ask.as_ref().filter(|asked| asked.id == id);
            let answer = own.and_then(|asked| asked.answer);
            let asks = own.is_some();
            if !runs || answer.is_some() {
                if asks {
                    room.ask = None;
                }
                if answer == Some(Decision::Always) && !room.allowed.contains(&tool) {
                    room.allowed.push(tool);
                }
                tell(rooms);
                return runs && answer != Some(Decision::Deny);
            }
            if !asks && !once && room.allowed.contains(&tool) {
                return true;
            }
            if room.ask.is_none() {
                room.ask = Some(Asked {
                    id,
                    by: by.map(str::to_owned),
                    tool: tool.clone(),
                    text: question.text.to_owned(),
                    pc: question.pc.map(str::to_owned),
                    answer: None,
                });
                tell(rooms);
                rooms = open(&self.rooms);
                continue;
            }
            if let Some(run) = by
                .and_then(|by| rooms.get_mut(by))
                .and_then(|room| room.run.as_mut())
            {
                run.behind = (!asks).then(|| shown_in.to_owned());
            }
            let woken = self.wake.wait_timeout(rooms, LOOK);
            rooms = woken.unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    fn read(self: &Arc<Self>, stop: &Stop, chat: &str, message: &Message) -> Result<Read, String> {
        let (inner, chat, message) = (self.clone(), chat.to_owned(), message.clone());
        stop.unless(&|_| {}, move |_| inner.host.read(&chat, &message))
    }
}

fn turns_of(message: &Message, text: String) -> Vec<Turn> {
    let files = (!message.files.is_empty()).then(|| Turn::Files(message.files.clone()));
    files.into_iter().chain([Turn::User(text)]).collect()
}

fn show_unread_links(room: &mut Room, failed: Vec<String>) {
    let failed = failed
        .iter()
        .map(|why| json!({"k": "error", "t": brief(why)}));
    room.items.extend(failed);
}

fn show_interrupted(room: &mut Room, since: i64) {
    for item in &mut room.items {
        super::end_jobs(item, tell(INTERRUPTED), Some(now_ms()));
        let ended = item["span"][1].as_i64();
        if ended.is_some_and(|ended| ended >= since) && item["d"] == tell(STOPPED) {
            item["d"] = tell(INTERRUPTED).into();
        }
    }
    interrupted(&mut room.turns);
}

fn add_to_last(turns: &mut [Turn], more: &str) {
    if let Some(Turn::User(text)) = turns.last_mut() {
        text.push_str(more);
    }
}

pub(super) fn coordinate(
    inner: &Arc<Inner>,
    chat: &str,
    bot: &str,
    question: String,
) -> Result<Route, String> {
    let (answer, _) = consult(inner, chat, bot, PROMPT, question)?;
    Ok(Route::read(&answer))
}

pub(super) fn consult(
    inner: &Arc<Inner>,
    chat: &str,
    bot: &str,
    system: &'static str,
    question: String,
) -> Result<(String, String), String> {
    let host = inner.host.clone();
    let (chat, bot) = (chat.to_owned(), bot.to_owned());
    Stop::default().unless(&|_| {}, move |_| {
        let coordinator = host.coordinator(&chat, &bot)?;
        let ask = Ask {
            model: &coordinator.model,
            effort: Effort::Default,
            system,
            tools: &[],
            plugins: &[],
            window: None,
            media: Media::All,
            chat_stream: ChatStream::Off,
            show_writing: false,
        };
        let heard = RefCell::new((String::new(), None));
        let mut talk = Talk::new(vec![Turn::User(question)]);
        let done = talk.round(&ask, &*coordinator.line, &|step| match step {
            Step::Said { text, .. } => heard.borrow_mut().0.push_str(&text),
            Step::Notice(why) => heard.borrow_mut().1 = Some(why),
            _ => {}
        });
        match (done, heard.into_inner()) {
            (Err(Halt::Failed(why)), _) | (Ok(_), (_, Some(why))) => Err(why),
            (Err(Halt::Stopped), _) => Err(malakt_words::tell(BROKEN).into()),
            (Ok(_), (answer, None)) => Ok((answer, coordinator.model.clone())),
        }
    })
}

pub(super) fn run(inner: &Arc<Inner>, chat: &str, serial: u64, stop: Arc<Stop>, lead: Lead) {
    let mut talk = None;
    let done = answer(inner, chat, serial, &stop, lead, &mut talk);
    let done = match stop.rung() {
        true => Err(Halt::Stopped),
        false => done,
    };
    finish(inner, chat, serial, talk, done);
}

fn answer(
    inner: &Arc<Inner>,
    chat: &str,
    serial: u64,
    stop: &Arc<Stop>,
    lead: Lead,
    talk: &mut Option<Talk>,
) -> Result<(), Halt> {
    let Lead { message, after } = lead;
    let mut turns = inner
        .change(chat, serial, |room| {
            let text = format!("{}{after}", message.text);
            room.turns.extend(turns_of(&message, text));
            room.turns.clone()
        })
        .ok_or(Halt::Stopped)?;
    let Read { words, failed } = inner.read(stop, chat, &message).map_err(Halt::Failed)?;
    if let Some(Turn::User(text)) = turns.last_mut() {
        *text = words + &after;
    }
    let (bot, origin, context) = inner
        .change(chat, serial, |room| {
            show_unread_links(room, failed);
            room.turns.clone_from(&turns);
            let origin = room.branch.as_ref().map(|(origin, _)| origin.clone());
            (room.bot.clone(), origin, room.context.clone())
        })
        .ok_or(Halt::Stopped)?;
    let setup = {
        let (host, chat) = (inner.host.clone(), chat.to_owned());
        let (message, turns) = (message.clone(), turns.clone());
        let rings = Stopped(stop.clone());
        stop.unless(&|_| {}, move |_| {
            host.begin(&Start {
                chat: &chat,
                bot: &bot,
                message: &message,
                turns: &turns,
                origin: origin.as_deref(),
                stop: rings,
                context,
            })
        })
        .map_err(Halt::Failed)?
    };
    let squeezed = inner
        .change(chat, serial, |room| {
            let asked = message.errand.as_ref().and_then(|one| one.asked.as_ref());
            let note = asked.map(|asked| asked.note.clone());
            let mut notes: Vec<String> = note.filter(|n| !n.is_empty()).into_iter().collect();
            notes.extend(room.hears_later());
            notes.extend(Some(setup.note.clone()).filter(|note| !note.trim().is_empty()));
            let now = malakt_core::view::now_for_ai();
            let note = tools::turn_note(&now, &message.place, &notes.join("\n"));
            add_to_last(&mut turns, &note);
            room.turns.clone_from(&turns);
            room.squeezed
        })
        .ok_or(Halt::Stopped)?;
    let seat = Seat {
        behind: Mutex::default(),
        inner: inner.clone(),
        chat: chat.to_owned(),
        serial,
        stop: stop.clone(),
        model: setup.model.clone(),
        line: setup.line.clone(),
        uses: setup.uses.clone(),
    };
    let talk = talk.insert(Talk::new(turns));
    talk.squeezed = squeezed;
    talk.alone = message.unwatched;
    talk.answer(&ask(&setup), &seat, &seat, &|step| seat.tell(step))
}

fn ask(setup: &Setup) -> Ask<'_> {
    Ask {
        model: &setup.model,
        effort: setup.effort,
        system: &setup.system,
        tools: &setup.tools,
        plugins: &setup.plugins,
        window: setup.window,
        media: setup.media,
        chat_stream: setup.chat_stream,
        show_writing: setup.show_writing,
    }
}

fn finish(inner: &Arc<Inner>, chat: &str, serial: u64, talk: Option<Talk>, done: Result<(), Halt>) {
    let mut rooms = open(&inner.rooms);
    let Some(room) = inner.own(&mut rooms, chat, serial) else {
        return;
    };
    if let Some(talk) = talk {
        room.turns = talk.turns;
        room.squeezed = talk.squeezed;
    }
    let run = room.run.take();
    let since = run.as_ref().map_or(0, |run| run.since);
    let redirected = done == Err(Halt::Stopped)
        && !room.next.is_empty()
        && run.is_some_and(|run| run.redirected);
    room.carried = redirected.then_some(since);
    room.writing.clear();
    room.title = None;
    room.close_own_ask();
    room.slots.clear();
    room.placed.clear();
    for item in room
        .items
        .iter_mut()
        .filter(|item| item["behind"].is_string())
    {
        end_row(item, &ToolState::Failed(tell(INTERRUPTED).into()));
    }
    let end = room.end();
    let made = room.items[..end].iter_mut().rev();
    let mut made = made.take_while(|item| item["k"] != "user");
    if let Some(said) = made.find(|item| !redirected && item["k"] == "assistant") {
        said["elapsed"] = (now_ms() - since).max(0).into();
    }
    match &done {
        Ok(()) => {}
        Err(Halt::Stopped) if redirected => show_interrupted(room, since),
        Err(Halt::Failed(why)) => room.fail(why),
        Err(Halt::Stopped) => {
            for item in &mut room.items {
                super::end_jobs(item, tell(STOPPED), Some(now_ms()));
            }
            let text = match malakt_core::view::chat_elapsed_label(now_ms() - since) {
                Some(elapsed) => say!("中止しました　{elapsed}", elapsed),
                None => say!("中止しました。").into(),
            };
            room.items.push(json!({"k": "notice", "t": text}));
        }
    }
    room.keep(chat, &*inner.store);
    let goes_on = inner.start_next(room, chat);
    if room.rests() {
        let errand = room.errand.take();
        if errand.is_some_and(|errand| errand.unlisted) {
            let ended = match &done {
                Ok(()) => Ok(()),
                Err(Halt::Failed(why)) => Err(why.clone()),
                Err(Halt::Stopped) => Err(tell(STOPPED).to_owned()),
            };
            inner.host.ended(chat, ended);
        }
    }
    inner.touched(room);
    let branch = match goes_on || room.queue.waits() > 0 {
        true => None,
        false => room.branch.take(),
    };
    let Some((origin, id)) = branch else {
        inner.told(rooms, chat);
        return;
    };
    let result = match room.thread.is_none() && done != Err(Halt::Stopped) {
        true => Some(result(room, chat, now_ms() - since)),
        false => None,
    };
    if let Some(room) = rooms.get_mut(&origin) {
        room.queue.parallel_done(id);
        if let Some(mut result) = result {
            let title = room.queue.parallel(id).map(crate::queue::Said::title);
            result["t"] = title.unwrap_or_default().into();
            room.items.push(result);
            room.keep(&origin, &*inner.store);
        }
        inner.touched(room);
    }
    inner.told_both(rooms, [chat, &origin]);
}

fn result(room: &Room, chat: &str, ms: i64) -> Value {
    let user = room.items.iter().rposition(|item| item["k"] == "user");
    let made = &room.items[user.map_or(0, |at| at + 1)..];
    let reply = made.iter().rev().find(|item| item["k"] == "assistant");
    let reply = reply.and_then(|item| item["t"].as_str());
    let error = room.failure().or(reply.is_none().then_some(tell(NO_REPLY)));
    json!({
        "k": "thread", "chat": chat, "reply": reply.unwrap_or_default(), "e": error,
        "ms": ms, "told": false,
    })
}

impl Seat {
    fn screen(&self, rooms: &All) -> Option<String> {
        let askers = open(&self.inner.askers);
        let origin = |chat: &str| match rooms.get(chat).and_then(|room| room.branch.as_ref()) {
            Some((origin, _)) => rooms.contains_key(origin).then(|| origin.clone()),
            None => {
                let asker = askers.get(chat)?;
                rooms.get(asker)?.run.as_ref().map(|_| asker.clone())
            }
        };
        let mut passed = vec![self.chat.clone()];
        while let Some(next) = passed.last().and_then(|chat| origin(chat)) {
            if passed.contains(&next) {
                break;
            }
            passed.push(next);
        }
        passed.split_off(1).pop()
    }

    fn change<T>(&self, act: impl FnOnce(&mut Room) -> T) -> Option<T> {
        self.inner.change(&self.chat, self.serial, act)
    }

    fn write(&self, act: impl FnOnce(&mut Room)) {
        let mut rooms = open(&self.inner.rooms);
        let Some(room) = self.inner.own(&mut rooms, &self.chat, self.serial) else {
            return;
        };
        act(room);
        self.inner.wrote(room);
        self.inner.told(rooms, &self.chat);
    }

    fn tell(&self, step: Step) {
        let host = &self.inner.host;
        match step {
            Step::Sending => {
                self.write(|room| room.writing.clear());
            }
            Step::Writing(text) => {
                self.write(|room| room.writing.push_str(&text));
            }
            Step::Said { text, joined } => {
                self.change(|room| {
                    room.writing.clear();
                    let end = room.end();
                    let last = room.items[..end].last_mut();
                    let same = |item: &&mut Value| {
                        joined && item["k"] == "assistant" && item["aside"].is_null()
                    };
                    match last.filter(same) {
                        Some(item) => {
                            let before = item["t"].as_str().unwrap_or_default();
                            item["t"] = format!("{before}{text}").into();
                        }
                        None => room.items.push(json!({
                            "k": "assistant", "t": text, "at": now_ms(), "model": self.model,
                        })),
                    }
                });
            }
            Step::Notice(text) => {
                self.change(|room| room.items.push(json!({"k": "notice", "t": text})));
            }
            Step::Failed(why) => {
                self.change(|room| room.fail(&why));
            }
            Step::Used(tokens) => host.used(&self.chat, tokens),
            Step::Context { used, parts } => {
                self.change(|room| room.context = Some((used, parts)));
            }
            Step::Choices(options) => {
                self.change(|room| room.items.push(json!({"k": "choices", "c": options})));
            }
            Step::Tool { at, call, state } => self.tell_tool(at, &call, state),
            Step::Title(title) => self.write(|room| room.title = title),
        }
    }

    fn tell_tool(&self, at: usize, call: &ToolCall, state: ToolState) {
        let host = &self.inner.host;
        if state == ToolState::Running {
            let mut item = json!({"k": "tool", "t": host.summary(call), "s": "running",
                "since": now_ms()});
            if let Some(tab) = host.row_tab(call, None) {
                item["tab"] = tab.into();
            }
            if call.name == crate::tools::RUN_SHELL {
                item["shell"] = true.into();
            }
            self.change(|room| {
                room.slots.insert(at, room.items.len());
                room.items.push(item);
            });
            return;
        }
        if matches!(&state, ToolState::Done(output) if output == STILL_RUNNING) {
            self.change(|room| {
                let slot = room.slots.get(&at).copied();
                if let Some(item) = slot.and_then(|at| room.items.get_mut(at)) {
                    item["behind"] = call.id.as_str().into();
                }
            });
            return;
        }
        let (opened, tab, made) = match &state {
            ToolState::Done(output) => (
                host.opened(call, output),
                host.row_tab(call, Some(output)),
                host.made(&self.chat, call, output),
            ),
            _ => (None, None, Vec::new()),
        };
        self.change(|room| {
            let slot = room.slots.get(&at).copied();
            if let Some(item) = slot.and_then(|at| room.items.get_mut(at)) {
                end_row(item, &state);
                if let Some(opened) = opened {
                    item["t"] = opened.into();
                }
                if let Some(tab) = tab {
                    item["tab"] = tab.into();
                }
            }
            room.add_made(made);
        });
    }

    fn read_waiting(&self) -> Vec<Turn> {
        let mut turns = Vec::new();
        loop {
            let first = {
                let mut rooms = open(&self.inner.rooms);
                let room = self.inner.own(&mut rooms, &self.chat, self.serial);
                room.and_then(|room| {
                    let said = room.queue.next_steer()?.clone();
                    let rows = room.shown.get(&said.id);
                    let row = rows.map(|(first, last)| room.end() + last - first);
                    Some((said, row))
                })
            };
            let Some((said, row)) = first else {
                break;
            };
            let mut message = said.body;
            message.text = said.text;
            message.row = row;
            let Ok(Read { words, failed }) = self.inner.read(&self.stop, &self.chat, &message)
            else {
                break;
            };
            let read = self.change(|room| {
                let same = room.queue.next_steer();
                let same = same.is_some_and(|now| now.id == said.id && now.text == message.text);
                if same {
                    room.queue.cancel(said.id);
                    show_unread_links(room, failed);
                }
                same
            });
            match read {
                Some(true) => turns.extend(turns_of(&message, words)),
                Some(false) => {}
                None => break,
            }
        }
        let edits = self.change(|room| std::mem::take(&mut room.edits));
        for edit in edits.into_iter().flatten() {
            let message = Message {
                text: edit.new,
                row: Some(edit.at),
                ..Message::default()
            };
            let words = self.inner.read(&self.stop, &self.chat, &message);
            let Read { words, failed } = words.unwrap_or(Read {
                words: message.text,
                failed: Vec::new(),
            });
            self.change(|room| show_unread_links(room, failed));
            turns.push(Turn::User(words + &tools::rewritten_note(&edit.old)));
        }
        turns
    }

    fn run_shell(&self, call: &ToolCall) -> Result<String, String> {
        let (tell, done) = channel();
        let (inner, uses, asked) = (self.inner.clone(), self.uses.clone(), call.clone());
        std::thread::spawn(move || {
            let ran = catch_unwind(AssertUnwindSafe(|| {
                malakt_words::built_in(|| uses.run(&asked))
            }));
            let ran = ran.unwrap_or_else(|_| Err(malakt_words::tell(BROKEN).into()));
            drop(tell.send(ran));
            let _rooms = open(&inner.rooms);
            inner.wake.notify_all();
        });
        let mut heard = None;
        let mut rooms = open(&self.inner.rooms);
        loop {
            if self.stop.rung() {
                return Err(String::new());
            }
            match done.try_recv() {
                Ok(ran) => return ran,
                Err(TryRecvError::Disconnected) => return Err(malakt_words::tell(BROKEN).into()),
                Err(TryRecvError::Empty) => {}
            }
            let room = self.inner.own(&mut rooms, &self.chat, self.serial);
            if room.is_some_and(|room| room.queue.next_steer().is_some() || !room.edits.is_empty())
            {
                if heard.get_or_insert_with(Instant::now).elapsed() >= HEARD_GRACE {
                    break;
                }
            } else {
                heard = None;
            }
            let woken = self.inner.wake.wait_timeout(rooms, LOOK);
            rooms = woken.unwrap_or_else(PoisonError::into_inner).0;
        }
        drop(rooms);
        let call = call.clone();
        let ran = None;
        open(&self.behind).push(Behind { call, done, ran });
        Ok(STILL_RUNNING.into())
    }

    fn landed(&self) -> bool {
        let mut behind = open(&self.behind);
        for one in behind.iter_mut().filter(|one| one.ran.is_none()) {
            one.ran = match one.done.try_recv() {
                Ok(ran) => Some(ran),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(Err(malakt_words::tell(BROKEN).into())),
            };
        }
        behind.iter().any(|one| one.ran.is_some())
    }

    fn take_ended(&self) -> Vec<Turn> {
        self.landed();
        let mut ended = Vec::new();
        open(&self.behind).retain_mut(|one| match one.ran.take() {
            Some(ran) => {
                ended.push((one.call.clone(), ran));
                false
            }
            None => true,
        });
        let mut turns = Vec::new();
        for (call, ran) in ended {
            if let Ok(output) = &ran {
                let made = self.inner.host.made(&self.chat, &call, output);
                self.change(|room| room.add_made(made));
            }
            let state = match &ran {
                Ok(output) => ToolState::Done(output.clone()),
                Err(why) => ToolState::Failed(tools::shown_failure(&call.name, why)),
            };
            self.change(|room| {
                let row = room.items.iter_mut().rev();
                let mut row = row.filter(|item| item["behind"] == call.id.as_str());
                if let Some(item) = row.next() {
                    end_row(item, &state);
                }
            });
            let command = call.args["command"].as_str().unwrap_or_default();
            let text = ran.unwrap_or_else(|why| why);
            let text = clip_tail(&text, MAX_TOOL_OUTPUT_CHARS);
            turns.push(Turn::User(ended_report(command, &text)));
        }
        turns
    }

    fn react(&self, emoji: &str) -> Result<String, String> {
        let emoji = emoji.trim();
        if !reactions::is_reaction(emoji) {
            return Err(reactions::unknown(emoji));
        }
        let reacted = self.change(|room| {
            let waits: Vec<usize> = room
                .shown
                .iter()
                .filter(|(id, _)| room.queue.wait_of(**id).is_some())
                .map(|(_, (_, last))| *last)
                .collect();
            let read =
                |(at, item): &(usize, &mut Value)| item["k"] == "user" && !waits.contains(at);
            let (_, item) = room.items.iter_mut().enumerate().rev().find(read)?;
            chats::with_reactions(item, |list| chats::react_as_bot(list, emoji));
            Some(())
        });
        reacted.flatten().ok_or(tell(NOTHING_TO_REACT))?;
        Ok(json!({"reacted": emoji}).to_string())
    }
}

impl Line for Seat {
    fn endpoint(&self) -> Result<Endpoint, String> {
        let line = self.line.clone();
        self.stop.unless(&|_| {}, move |_| line.endpoint())
    }

    fn send(
        &self,
        endpoint: &Endpoint,
        body: &Value,
        on_text: &dyn Fn(&str),
    ) -> Result<Value, String> {
        let (line, endpoint, body) = (self.line.clone(), endpoint.clone(), body.clone());
        self.stop
            .unless(on_text, move |write| line.send(&endpoint, &body, write))
    }

    fn fresh_artifacts(&self, turns: &[Turn]) -> Option<String> {
        self.line.fresh_artifacts(turns)
    }

    fn lacks(&self) -> Vec<Lack> {
        self.line.lacks()
    }

    fn seer(&self) -> Option<String> {
        self.line.seer()
    }

    fn see(&self, seer: &str, asked: &[Turn]) -> Result<(Wire, Value), String> {
        let (line, seer, asked) = (self.line.clone(), seer.to_owned(), asked.to_vec());
        self.stop.unless(&|_| {}, move |_| line.see(&seer, &asked))
    }

    fn service(&self) -> String {
        self.line.service()
    }

    fn named(&self, model: &str) -> String {
        self.line.named(model)
    }

    fn learn(&self, lack: Lack) -> bool {
        self.line.learn(lack)
    }

    fn lack_notice(&self, lack: Lack) -> Option<String> {
        self.line.lack_notice(lack)
    }

    fn stopped(&self) -> bool {
        self.stop.rung()
    }

    fn steered(&self) -> Vec<Turn> {
        let mut turns = self.read_waiting();
        if let Some(report) = self.inner.host.take_report(&self.chat, false) {
            turns.push(Turn::User(report));
        }
        turns.extend(self.take_ended());
        turns
    }

    fn checkpoint(&self, turns: &[Turn], squeezed: usize) {
        let store = &*self.inner.store;
        self.change(|room| {
            room.turns = turns.to_vec();
            room.squeezed = squeezed;
            room.keep(&self.chat, store);
        });
    }

    fn awaits(&self) -> bool {
        !open(&self.behind).is_empty() || self.inner.host.awaits_agents(&self.chat)
    }

    fn awaited(&self) -> Vec<Turn> {
        let awaiting = |on: bool| {
            self.change(|room| {
                if let Some(run) = &mut room.run {
                    run.awaiting = on;
                }
            })
        };
        awaiting(true);
        let mut report = Vec::new();
        let mut rooms = open(&self.inner.rooms);
        loop {
            let room = self.inner.own(&mut rooms, &self.chat, self.serial);
            let waits =
                room.map(|room| room.queue.next_steer().is_some() || !room.edits.is_empty());
            if self.stop.rung() || waits != Some(false) {
                break;
            }
            report.extend(
                self.inner
                    .host
                    .take_report(&self.chat, true)
                    .map(Turn::User),
            );
            if !report.is_empty() || self.landed() || !self.awaits() {
                break;
            }
            let woken = self.inner.wake.wait(rooms);
            rooms = woken.unwrap_or_else(PoisonError::into_inner);
        }
        drop(rooms);
        awaiting(false);
        report.extend(self.take_ended());
        report.extend(self.read_waiting());
        report
    }
}

impl Tools for Seat {
    fn bot(&self) -> String {
        self.uses.bot()
    }

    fn conversation(&self) -> String {
        self.chat.clone()
    }

    fn all(&self) -> Vec<ToolDef> {
        self.uses.all()
    }

    fn permit<'a>(&self, call: &'a ToolCall) -> (permit::Run, permit::Call<'a>) {
        let (mut run, mut asked) = self.uses.permit(call);
        let rooms = open(&self.inner.rooms);
        let room = rooms.get(&self.chat);
        asked.always |= room.is_some_and(|room| room.allowed.contains(&call.name));
        let screen = self.screen(&rooms).and_then(|chat| rooms.get(&chat));
        asked.always |= screen.is_some_and(|room| room.allowed.contains(&call.name));
        let hooked = |room: &Room| room.errand.as_ref().is_some_and(|errand| errand.hooked);
        run.hooked |= room.into_iter().chain(screen).any(hooked);
        (run, asked)
    }

    fn confirm(&self, call: &ToolCall) -> bool {
        let host = &self.inner.host;
        let (mut text, pc) = host.question(&self.chat, call);
        let screen = self.screen(&open(&self.inner.rooms));
        if screen.is_some() {
            let bot = open(&self.inner.rooms)
                .get(&self.chat)
                .map(|room| room.bot.clone());
            if let Some(name) = bot.and_then(|bot| host.asker(&bot)) {
                text = format!("{name}: {text}");
            }
        }
        let new = self.surprise(call);
        if !new.is_empty() {
            text = format!("{}\n{text}", crate::advice::told(&new));
        }
        let (_, asked) = self.permit(call);
        let question = Question {
            shown_in: screen.as_ref().unwrap_or(&self.chat),
            by: screen.is_some().then_some(&*self.chat),
            tool: &call.name,
            text: &text,
            pc: pc.as_deref(),
            once: permit::must_ask(&asked) || !new.is_empty(),
        };
        self.inner.asked(&question, &|rooms| {
            let run = rooms.get(&self.chat).and_then(|room| room.run.as_ref());
            run.is_some_and(|run| run.serial == self.serial) && !self.stop.rung()
        })
    }

    fn surprise(&self, call: &ToolCall) -> Vec<String> {
        let (run, asked) = self.permit(call);
        if !(run.hooked || run.automatic || run.instructed) {
            return Vec::new();
        }
        let screen = self.screen(&open(&self.inner.rooms));
        let chats = std::iter::once(self.chat.clone()).chain(screen);
        let expected = chats
            .map(|chat| self.inner.host.expected(&chat))
            .find(|expected| !expected.is_empty())
            .unwrap_or_default();
        crate::advice::surprise(&expected, &call.name, &call.args, asked.plugin_reads)
    }

    fn learn(&self, operations: &[String]) {
        let screen = self.screen(&open(&self.inner.rooms));
        for chat in std::iter::once(self.chat.clone()).chain(screen) {
            self.inner.host.learn(&chat, operations);
        }
    }

    fn run(&self, call: &ToolCall) -> Result<String, String> {
        if call.name == REACT {
            return self.react(call.args["emoji"].as_str().unwrap_or_default());
        }
        if call.name == tools::RUN_SHELL {
            return self.run_shell(call);
        }
        let (uses, call) = (self.uses.clone(), call.clone());
        self.stop
            .unless(&|_| {}, move |_| malakt_words::built_in(|| uses.run(&call)))
    }
}
