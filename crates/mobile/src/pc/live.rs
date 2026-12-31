use super::{held, host_key, stops, Agent, Pc, STOPS};
use crate::screen::look::{CHECK, SETTLE};
use anyhow::{ensure, Context, Result};
use malakt_link::{neighbours, Guest, Keys, Said, PC_NEEDS_LOCK, UNKNOWN};
use malakt_words::tell;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::net::IpAddr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

const ANSWER: Duration = Duration::from_secs(20);
const POLL: Duration = Duration::from_secs(25);
const FIRST: Duration = Duration::from_millis(500);
const LAST: Duration = Duration::from_secs(8);
const LOOK_EVERY: Duration = Duration::from_secs(30);
const SETTLED: Duration = Duration::from_secs(5);
const LASTS: Duration = Duration::from_millis(600);
const CALM: Duration = Duration::from_millis(1200);
const DONE: Duration = Duration::from_millis(SETTLE + CHECK);

fn app() -> &'static str {
    static APP: OnceLock<String> = OnceLock::new();
    APP.get_or_init(malakt_core::new_id)
}

pub(super) struct Link {
    pub revision: u64,
    pub changes: u64,
    pub state: &'static str,
    pub bare: bool,
    pub why: String,
    pub edit: bool,
    pub profile: Value,
    pub ties: Value,
    pub autos: Value,
    pub offer: Value,
    pub updating: bool,
    pub done: bool,
    pub owed: u64,
    pub copied: u64,
    pub tries: u64,
    pub opened: u64,
    pub asked: u64,
    pub edited: u64,
}

impl Link {
    pub fn open(&self) -> bool {
        self.state == "open"
    }
}

#[derive(Default)]
struct Grid {
    run: Value,
    head: Value,
    rows: Vec<(u64, Value)>,
    at: u64,
    view: Value,
}

struct Chat {
    revision: u64,
    shown: Value,
}

struct Seen {
    revision: u64,
    state: &'static str,
    error: String,
    refused: Option<Instant>,
    bare: bool,
    hello: Value,
    terminals: Value,
    strip: Value,
    grids: BTreeMap<u64, Grid>,
    changes: u64,
    chats: BTreeMap<String, Chat>,
    place: Option<(u16, Vec<IpAddr>)>,
    looked: Option<Instant>,
    wanted: bool,
    hurry: bool,
    tries: u64,
    opened: u64,
    asked: u64,
    edited: u64,
    owed: u64,
    copied: u64,
    writing: usize,
    moving: usize,
    turn: u64,
    updating: bool,
    done: bool,
    done_at: Option<Instant>,
    goal: u64,
    late: bool,
}

impl Seen {
    fn owe(&mut self) {
        self.owed += 1;
    }

    fn reached(&self) -> bool {
        self.state == "open" && self.writing == 0 && self.copied >= self.goal
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Move {
    Copy,
    Write,
    Press,
}

pub(super) struct Moving(Arc<Live>, Move);

impl Drop for Moving {
    fn drop(&mut self) {
        self.0.moved(self.1);
    }
}

type Job = Box<dyn FnOnce() + Send>;

trait Clock: Send + Sync {
    fn now(&self) -> Instant;
    fn after(&self, wait: Duration, job: Job);
}

struct Real;

pub(super) static PACE: AtomicU32 = AtomicU32::new(1);

impl Clock for Real {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn after(&self, wait: Duration, job: Job) {
        std::thread::spawn(move || {
            std::thread::sleep(wait / PACE.load(Ordering::Relaxed));
            job();
        });
    }
}

pub(super) struct Live {
    pc: Pc,
    keys: Keys,
    clock: Arc<dyn Clock>,
    guest: Mutex<Option<Arc<Guest>>>,
    seen: Mutex<Seen>,
    news: Condvar,
    saying: Mutex<BTreeMap<String, Option<String>>>,
}

impl Live {
    pub fn start(pc: Pc, keys: Keys) -> Arc<Self> {
        let live = Self::new(pc, keys, Arc::new(Real));
        let kept = live.clone();
        std::thread::spawn(move || kept.keep());
        live
    }

    fn new(pc: Pc, keys: Keys, clock: Arc<dyn Clock>) -> Arc<Self> {
        Arc::new(Self {
            pc,
            keys,
            clock,
            guest: Mutex::new(None),
            seen: Mutex::new(Seen {
                revision: 1,
                state: "opening",
                error: String::new(),
                refused: None,
                bare: false,
                hello: Value::Null,
                terminals: json!([]),
                strip: Value::Null,
                grids: BTreeMap::new(),
                changes: 0,
                chats: BTreeMap::new(),
                place: None,
                looked: None,
                wanted: true,
                hurry: false,
                tries: 0,
                opened: 0,
                asked: 0,
                edited: 0,
                owed: 0,
                copied: 0,
                writing: 0,
                moving: 0,
                turn: 0,
                updating: false,
                done: false,
                done_at: None,
                goal: 0,
                late: false,
            }),
            news: Condvar::new(),
            saying: Mutex::default(),
        })
    }

    pub fn uses(&self, keys: &Keys) -> bool {
        let refused = held(&self.seen).refused;
        self.keys == *keys && refused.is_none_or(|at| at.elapsed() < SETTLED)
    }

    pub fn place(&self) -> Option<(u16, Vec<IpAddr>)> {
        held(&self.seen).place.clone()
    }

    pub fn agents(&self) -> Option<Vec<Agent>> {
        serde_json::from_value(held(&self.seen).hello["agents"].clone()).ok()
    }

    pub fn takes_profiles(&self) -> bool {
        held(&self.seen).hello["hand"] == true
    }

    pub fn listen(&self, call: &str) {
        held(&self.saying).entry(call.to_owned()).or_default();
    }

    pub fn said(&self, call: &str) -> Option<String> {
        held(&self.saying).get_mut(call)?.take()
    }

    pub fn heard(&self, call: &str) {
        held(&self.saying).remove(call);
    }

    pub fn state(&self) -> &'static str {
        held(&self.seen).state
    }

    pub fn error(&self) -> String {
        held(&self.seen).error.clone()
    }

    fn change(&self, change: impl FnOnce(&mut Seen)) {
        let mut seen = held(&self.seen);
        seen.revision += 1;
        change(&mut seen);
        self.news.notify_all();
    }

    pub fn moves(self: &Arc<Self>, what: Move) -> Moving {
        let turn = {
            let mut seen = held(&self.seen);
            seen.moving += 1;
            if seen.moving == 1 && !seen.updating && !seen.late {
                seen.goal = seen.owed;
            }
            if what == Move::Write {
                seen.writing += 1;
                seen.owe();
                seen.revision += 1;
            }
            if what == Move::Press {
                seen.goal = seen.owed;
                seen.updating = true;
                seen.done = false;
                seen.late = false;
                seen.revision += 1;
            }
            (seen.moving == 1).then(|| {
                seen.turn += 1;
                seen.turn
            })
        };
        self.news.notify_all();
        if let Some(turn) = turn {
            self.after(LASTS, turn, |seen| {
                seen.updating = true;
                seen.done = false;
                seen.late = false;
            });
        }
        Moving(self.clone(), what)
    }

    fn moved(self: &Arc<Self>, what: Move) {
        let turn = {
            let mut seen = held(&self.seen);
            seen.moving -= 1;
            if what == Move::Write {
                seen.writing -= 1;
                seen.owe();
                seen.goal = seen.owed;
                seen.revision += 1;
            }
            (seen.moving == 0).then(|| {
                seen.turn += 1;
                seen.turn
            })
        };
        self.news.notify_all();
        let Some(turn) = turn else {
            return;
        };
        if !self.link().updating {
            return;
        }
        let live = self.clone();
        self.after(CALM, turn, move |seen| {
            seen.updating = false;
            live.finish(seen);
        });
    }

    fn finish(self: &Arc<Self>, seen: &mut Seen) {
        seen.done = seen.reached() && stops(&self.pc.id).is_empty();
        seen.late = !seen.done;
        if seen.done {
            let at = self.clock.now();
            seen.done_at = Some(at);
            self.later(
                DONE,
                move |seen| seen.done_at == Some(at),
                |seen| seen.done = false,
            );
        }
    }

    fn after(
        self: &Arc<Self>,
        wait: Duration,
        turn: u64,
        then: impl FnOnce(&mut Seen) + Send + 'static,
    ) {
        self.later(wait, move |seen| seen.turn == turn, then);
    }

    fn later(
        self: &Arc<Self>,
        wait: Duration,
        still: impl FnOnce(&Seen) -> bool + Send + 'static,
        then: impl FnOnce(&mut Seen) + Send + 'static,
    ) {
        let live = self.clone();
        self.clock.after(
            wait,
            Box::new(move || {
                let mut seen = held(&live.seen);
                if !still(&seen) {
                    return;
                }
                let before = (seen.updating, seen.done);
                then(&mut seen);
                if before != (seen.updating, seen.done) {
                    seen.revision += 1;
                    live.news.notify_all();
                }
            }),
        );
    }

    pub fn copied(self: &Arc<Self>, owed: u64) {
        self.change(|seen| {
            seen.copied = owed;
            if seen.late && !seen.updating {
                self.finish(seen);
            }
        });
    }

    pub fn hurry(&self) {
        self.change(|seen| seen.hurry = true);
    }

    pub fn stop(&self) {
        self.change(|seen| {
            seen.wanted = false;
            seen.state = "closed";
        });
        if let Some(guest) = held(&self.guest).take() {
            guest.close();
        }
    }

    fn keep(self: Arc<Self>) {
        let mut pause = FIRST;
        loop {
            let (cut, closed) = mpsc::channel();
            match self.connect(cut) {
                Ok(()) => {
                    pause = FIRST;
                    let _ = closed.recv();
                    held(&self.guest).take();
                    self.change(|seen| {
                        seen.done = false;
                        seen.late = false;
                        if seen.wanted {
                            seen.state = "opening";
                        }
                    });
                }
                Err(e) => {
                    let error = e.to_string();
                    let refused = error == UNKNOWN;
                    self.change(|seen| {
                        seen.bare |= error == PC_NEEDS_LOCK;
                        seen.error = error;
                        match seen.hurry {
                            true => seen.looked = None,
                            false => seen.tries += 1,
                        }
                        if refused && seen.wanted {
                            seen.state = "refused";
                            seen.refused = Some(Instant::now());
                        }
                    });
                    if refused {
                        return;
                    }
                }
            }
            if !self.pause(pause) {
                return;
            }
            pause = (pause * 2).min(LAST);
        }
    }

    fn pause(&self, pause: Duration) -> bool {
        let until = Instant::now() + pause;
        let mut seen = held(&self.seen);
        loop {
            if !seen.wanted {
                return false;
            }
            let left = until.saturating_duration_since(Instant::now());
            if seen.hurry || left.is_zero() {
                seen.hurry = false;
                return true;
            }
            let waited = self.news.wait_timeout(seen, left);
            seen = waited.unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    fn connect(self: &Arc<Self>, cut: mpsc::Sender<()>) -> Result<()> {
        let me: Weak<Self> = Arc::downgrade(self);
        let (port, addresses) = self
            .place()
            .unwrap_or_else(|| (self.pc.port, self.pc.addresses.clone()));
        let looks = {
            let mut seen = held(&self.seen);
            let failed = !seen.error.is_empty();
            let due = seen.looked.is_none_or(|at| at.elapsed() >= LOOK_EVERY);
            if failed && due {
                seen.looked = Some(Instant::now());
            }
            failed && due
        };
        let near = if looks { neighbours() } else { Vec::new() };
        let guest = Guest::open(
            &self.keys,
            &host_key(&self.pc)?,
            port,
            &addresses,
            &near,
            || {
                let seen = held(&self.seen);
                seen.hurry || !seen.wanted
            },
            move |said| match said {
                Said::Event(event) => {
                    if let Some(me) = me.upgrade() {
                        me.hear(event);
                    }
                }
                Said::Closed => {
                    let _ = cut.send(());
                }
            },
        )?;
        let hello = guest.ask(
            json!({"do": "hello", "app": app(), "lock": true, "hand": true}),
            ANSWER,
        )?;
        let guest = Arc::new(guest);
        *held(&self.guest) = Some(guest.clone());
        let mut views = Vec::new();
        self.change(|seen| {
            if !seen.wanted {
                return;
            }
            seen.state = "open";
            seen.opened += 1;
            seen.bare = false;
            seen.error.clear();
            if hello["terminals"].is_array() {
                seen.terminals = hello["terminals"].clone();
            }
            seen.strip = hello["strip"].clone();
            let place = serde_json::from_value::<Vec<IpAddr>>(hello["addresses"].clone()).ok();
            if let Some(addresses) = place.filter(|all| !all.is_empty()) {
                seen.place = Some((port, addresses));
            }
            seen.hello = hello;
            seen.changes += 1;
            seen.owe();
            views = seen.grids.values().map(|grid| grid.view.clone()).collect();
        });
        if !held(&self.seen).wanted {
            guest.close();
        }
        for view in views {
            let _ = guest.send(view);
        }
        self.tell_stops();
        Ok(())
    }

    fn hear(&self, mut event: Value) {
        match event["event"].as_str() {
            Some("terminals") => {
                self.change(|seen| {
                    seen.terminals = event["terminals"].clone();
                    seen.strip = event["strip"].clone();
                });
            }
            Some("screen") => self.draw(event),
            Some("agent") => {
                let mut saying = held(&self.saying);
                let call = event["call"].as_str().and_then(|call| saying.get_mut(call));
                if let Some(said) = call {
                    *said = event["text"].as_str().map(str::to_owned);
                }
            }
            Some("changed") => self.change(|seen| {
                seen.changes += 1;
                seen.owe();
            }),
            Some("addresses") => self.change(|seen| {
                let place = serde_json::from_value::<Vec<IpAddr>>(event["addresses"].clone());
                if let Some(addresses) = place.ok().filter(|all| !all.is_empty()) {
                    seen.place = Some((
                        seen.place.as_ref().map_or(self.pc.port, |at| at.0),
                        addresses,
                    ));
                }
            }),
            Some("feed") => self.change(|seen| seen.asked += 1),
            Some("edited") => self.change(|seen| seen.edited += 1),
            Some("access") => self.change(|seen| seen.hello["edit"] = event["edit"].clone()),
            Some("ties") => self.change(|seen| seen.hello["ties"] = event["ties"].clone()),
            Some("autos") => self.change(|seen| seen.hello["autos"] = event["autos"].clone()),
            Some("offer") => self.change(|seen| seen.hello["offer"] = event["offer"].clone()),
            Some("profile") => {
                self.change(|seen| seen.hello["profile"] = event["profile"].clone());
            }
            Some("chat") => self.change(|seen| {
                if let Some(since) = malakt_ai::doing::since_here(&event, malakt_core::now_ms()) {
                    event["since"] = json!(since);
                }
                let revision = seen.revision;
                if let Some(chat) = event["chat"].as_str().and_then(|id| seen.chats.get_mut(id)) {
                    chat.revision = revision;
                    chat.shown = event;
                }
            }),
            _ => {}
        }
    }

    fn draw(&self, mut event: Value) {
        let Some(id) = event["terminal"].as_u64() else {
            return;
        };
        let lines = event["lines"].take();
        self.change(|seen| {
            let at = seen.revision;
            let Some(grid) = seen.grids.get_mut(&id) else {
                return;
            };
            grid.at = at;
            grid.run = event["run"].take();
            let count = |key: &str| event[key].as_u64().unwrap_or_default().min(1000) as usize;
            let rows = count("rows") + count("more");
            grid.rows.resize(rows, (at, json!([])));
            for line in lines.as_array().into_iter().flatten() {
                let y = line[0].as_u64().unwrap_or(u64::MAX) as usize;
                if let Some(row) = grid.rows.get_mut(y) {
                    *row = (at, line[1].clone());
                }
            }
            grid.head = json!({
                "cols": event["cols"],
                "rows": event["rows"],
                "more": event["more"],
                "cursor": event["cursor"],
                "inputAt": event["inputAt"],
                "cursorWidth": event["cursorWidth"],
                "back": event["back"],
                "history": event["history"],
                "lost": event["lost"],
            });
        });
    }

    pub fn wait(&self, after: u64, terminal: Option<u64>, shown: u64) -> Value {
        let until = Instant::now() + POLL;
        let mut seen = held(&self.seen);
        while seen.revision <= after && seen.wanted {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            let waited = self.news.wait_timeout(seen, left);
            seen = waited.unwrap_or_else(|e| e.into_inner()).0;
        }
        let grid = terminal
            .and_then(|id| seen.grids.get(&id))
            .filter(|grid| grid.at > shown);
        let screen = grid.map(|grid| {
            let lines: Vec<Value> = grid
                .rows
                .iter()
                .enumerate()
                .filter(|(_, (at, _))| *at > shown)
                .map(|(y, (_, runs))| json!([y, runs]))
                .collect();
            let mut screen = grid.head.clone();
            screen["lines"] = json!(lines);
            screen
        });
        json!({
            "revision": seen.revision,
            "state": seen.state,
            "why": tell(&seen.error),
            "shells": seen.hello["shells"],
            "shell": seen.hello["shell"],
            "terminals": seen.terminals,
            "strip": seen.strip,
            "screen": screen,
        })
    }

    pub fn link(&self) -> Link {
        let seen = held(&self.seen);
        Link {
            revision: seen.revision,
            changes: seen.changes,
            state: seen.state,
            bare: seen.bare,
            why: tell(&seen.error).to_owned(),
            edit: seen.hello["edit"] != false,
            profile: seen.hello["profile"].clone(),
            ties: seen.hello["ties"].clone(),
            autos: seen.hello["autos"].clone(),
            offer: seen.hello["offer"].clone(),
            updating: seen.updating,
            done: seen.done,
            owed: seen.owed,
            copied: seen.copied,
            tries: seen.tries,
            opened: seen.opened,
            asked: seen.asked,
            edited: seen.edited,
        }
    }

    pub fn news(&self, after: u64, most: Duration) -> bool {
        let until = Instant::now() + most;
        let mut seen = held(&self.seen);
        while seen.revision <= after && seen.wanted {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            let waited = self.news.wait_timeout(seen, left);
            seen = waited.unwrap_or_else(|e| e.into_inner()).0;
        }
        seen.wanted
    }

    pub fn begin(&self, chat: &str) {
        self.change(|seen| {
            let revision = seen.revision;
            let shown = json!({"running": true, "steps": [], "asks": null, "text": "", "rows": []});
            seen.chats.insert(chat.to_owned(), Chat { revision, shown });
        });
    }

    pub fn end(&self, chat: &str) {
        self.change(|seen| {
            seen.chats.remove(chat);
        });
    }

    pub fn chat(&self, chat: &str) -> (u64, Value) {
        match held(&self.seen).chats.get(chat) {
            Some(chat) => (chat.revision, chat.shown.clone()),
            None => (0, json!({"running": false, "steps": [], "asks": null})),
        }
    }

    pub fn tell_stops(&self) {
        for call in stops(&self.pc.id) {
            let told = self
                .send(json!({"do": "stop", "call": call}))
                .is_ok_and(|told| matches!(told.recv_timeout(SETTLED), Ok(Ok(_))));
            if told {
                if let Some(left) = held(&STOPS).get_mut(&self.pc.id) {
                    left.remove(&call);
                }
            }
        }
    }

    pub fn send(&self, ask: Value) -> Result<mpsc::Receiver<Result<Value, String>>> {
        let guest = held(&self.guest).clone();
        guest.context(tell(super::OFFLINE))?.send(ask)
    }

    pub fn long(&self, ask: Value, wait: Duration) -> Result<Value> {
        let guest = held(&self.guest).clone();
        guest.context(tell(super::OFFLINE))?.ask(ask, wait)
    }

    pub fn ask(&self, ask: Value) -> Result<Value> {
        let id = ask["terminal"].as_u64();
        match (ask["do"].as_str(), id) {
            (Some("view"), Some(id)) => {
                let view = ask.clone();
                self.change(|seen| {
                    seen.grids.entry(id).or_default().view = view;
                });
            }
            (Some("fit"), Some(id)) => {
                self.change(|seen| {
                    if let Some(grid) = seen.grids.get_mut(&id) {
                        grid.view["cols"] = ask["cols"].clone();
                        grid.view["rows"] = ask["rows"].clone();
                    }
                });
            }
            (Some("leave"), Some(id)) => {
                self.change(|seen| {
                    seen.grids.remove(&id);
                });
            }
            _ => {}
        }
        let guest = held(&self.guest).clone();
        let guest = guest.context(tell(super::OFFLINE))?;
        ensure!(guest.live(), tell(super::OFFLINE));
        guest.ask(ask, ANSWER)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TICK: Duration = Duration::from_millis(1);

    struct Hand {
        now: Mutex<Instant>,
        jobs: Mutex<Vec<(Instant, Job)>>,
    }

    impl Clock for Hand {
        fn now(&self) -> Instant {
            *held(&self.now)
        }

        fn after(&self, wait: Duration, job: Job) {
            let at = self.now() + wait;
            held(&self.jobs).push((at, job));
        }
    }

    impl Hand {
        fn pass(&self, time: Duration) {
            let end = self.now() + time;
            loop {
                let next = {
                    let mut jobs = held(&self.jobs);
                    let next = (0..jobs.len())
                        .filter(|i| jobs[*i].0 <= end)
                        .min_by_key(|i| jobs[*i].0);
                    next.map(|i| jobs.remove(i))
                };
                let Some((at, job)) = next else {
                    break;
                };
                *held(&self.now) = at;
                job();
            }
            *held(&self.now) = end;
        }
    }

    fn linked(id: &str) -> (Arc<Hand>, Arc<Live>) {
        let hand = Arc::new(Hand {
            now: Mutex::new(Instant::now()),
            jobs: Mutex::default(),
        });
        let pc: Pc = serde_json::from_value(json!({
            "id": id, "name": id, "port": 1, "addresses": [], "added": 1,
        }))
        .unwrap();
        let live = Live::new(pc, Keys::generate().unwrap(), hand.clone());
        live.change(|seen| {
            seen.state = "open";
            seen.owe();
        });
        (hand, live)
    }

    #[test]
    fn only_a_long_transfer_is_told_and_short_ones_do_not_blink() {
        let (hand, live) = linked("w5tn8xj");
        live.copied(live.link().owed);
        let told = live.link().revision;
        for _ in 0..4 {
            let short = live.moves(Move::Copy);
            hand.pass(LASTS - TICK);
            drop(short);
            hand.pass(TICK);
        }
        hand.pass(CALM);
        assert_eq!(live.link().revision, told);
        let long = live.moves(Move::Copy);
        hand.pass(LASTS);
        assert!(live.link().updating);
        drop(long);
        for _ in 0..4 {
            hand.pass(CALM - TICK);
            assert!(live.link().updating);
            drop(live.moves(Move::Copy));
        }
        hand.pass(CALM);
        assert!(!live.link().updating);
    }

    #[test]
    fn done_is_told_for_a_moment_after_what_was_owed_is_copied() {
        let (hand, live) = linked("h2vd6rc");
        drop(live.moves(Move::Press));
        assert!(live.link().updating);
        hand.pass(CALM);
        assert!(!live.link().updating);
        assert!(!live.link().done);
        let press = || {
            let moving = live.moves(Move::Press);
            live.copied(live.link().owed);
            drop(moving);
            hand.pass(CALM);
            assert!(live.link().done);
        };
        press();
        drop(live.moves(Move::Copy));
        hand.pass(DONE - TICK);
        assert!(live.link().done);
        hand.pass(TICK);
        assert!(!live.link().done);
        press();
        live.hear(json!({"event": "changed"}));
        let write = live.moves(Move::Write);
        assert!(live.link().done);
        live.copied(live.link().owed);
        drop(write);
        let link = live.link();
        assert!(link.owed > link.copied);
    }

    #[test]
    fn done_is_told_after_every_transfer_that_was_shown() {
        let (hand, live) = linked("m3kq9zt");
        for _ in 0..2 {
            live.hear(json!({"event": "changed"}));
            let owed = live.link().owed;
            let moving = live.moves(Move::Copy);
            hand.pass(LASTS);
            assert!(live.link().updating);
            live.hear(json!({"event": "changed"}));
            live.copied(owed);
            drop(moving);
            hand.pass(CALM);
            assert!(!live.link().updating);
            assert!(live.link().done);
            hand.pass(DONE);
            assert!(!live.link().done);
        }
    }

    #[test]
    fn done_after_a_write_is_told_once_its_copy_arrives() {
        let (hand, live) = linked("x4pw7gd");
        live.copied(live.link().owed);
        let write = live.moves(Move::Write);
        hand.pass(LASTS);
        assert!(live.link().updating);
        drop(write);
        hand.pass(CALM);
        assert!(!live.link().updating);
        assert!(!live.link().done);
        let moving = live.moves(Move::Copy);
        live.copied(live.link().owed);
        drop(moving);
        assert!(live.link().done);
        hand.pass(DONE);
        assert!(!live.link().done);
    }

    #[test]
    fn a_linked_pc_tells_its_agents_and_whether_it_may_be_changed() {
        let (_, live) = linked("q7xk2mvp");
        live.change(|seen| {
            seen.hello = json!({"agents": [{"id": "custom-1", "name": "k3vn8rtc"}]});
        });
        assert_eq!(json!(live.agents())[0]["name"], "k3vn8rtc");
        assert!(live.link().open());
        assert!(live.link().edit);
        live.change(|seen| seen.hello = json!({"edit": false}));
        assert!(!live.link().edit);
    }

    #[test]
    fn a_change_of_the_pc_a_write_and_a_press_are_each_told_as_news() {
        let (_, live) = linked("w4n9zt");
        let changes = live.link().changes;
        live.hear(json!({"event": "changed"}));
        assert_eq!(live.link().changes, changes + 1);
        for what in [Move::Write, Move::Press] {
            let before = live.link().revision;
            let moving = live.moves(what);
            assert!(live.link().revision > before);
            drop(moving);
        }
    }

    #[test]
    fn a_screen_of_a_terminal_keeps_the_rows_above_the_ones_it_shows() {
        let (_, live) = linked("t4hz9w");
        live.change(|seen| {
            seen.grids.insert(7, Grid::default());
        });
        live.hear(json!({
            "event": "screen", "terminal": 7, "rows": 2, "more": 1, "lines": [[2, ["h3nd8wzr"]]],
        }));
        let screen = live.wait(0, Some(7), 0)["screen"].clone();
        assert_eq!(
            screen["lines"],
            json!([[0, []], [1, []], [2, ["h3nd8wzr"]]])
        );
    }

    #[test]
    fn a_faster_pace_shortens_the_wait_of_the_real_clock() {
        let (tell, told) = mpsc::channel();
        PACE.store(60_000, Ordering::Relaxed);
        Real.after(
            Duration::from_secs(60),
            Box::new(move || {
                let _ = tell.send(());
            }),
        );
        let done = told.recv_timeout(Duration::from_secs(2));
        PACE.store(1, Ordering::Relaxed);
        assert!(done.is_ok());
    }

    #[test]
    fn an_edit_of_the_pc_is_counted() {
        let (_, live) = linked("k3vn8rtc");
        let before = live.link().edited;
        live.hear(json!({"event": "edited"}));
        assert_eq!(live.link().edited, before + 1);
    }

    #[test]
    fn a_copy_that_joins_a_shown_transfer_leaves_what_it_waits_for() {
        let (hand, live) = linked("q7xk2mv");
        let press = live.moves(Move::Press);
        let owed = live.link().owed;
        drop(press);
        live.hear(json!({"event": "changed"}));
        let copy = live.moves(Move::Copy);
        live.copied(owed);
        drop(copy);
        hand.pass(CALM);
        assert!(live.link().done);
    }
}
