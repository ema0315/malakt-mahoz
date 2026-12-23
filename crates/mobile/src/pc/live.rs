use super::{held, host_key, stops, Pc, STOPS};
use crate::link::{Guest, Keys, Said, UNKNOWN};
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

const ANSWER: Duration = Duration::from_secs(20);
const POLL: Duration = Duration::from_secs(25);
const FIRST: Duration = Duration::from_millis(500);
const LAST: Duration = Duration::from_secs(8);
const SETTLED: Duration = Duration::from_secs(5);

fn app() -> &'static str {
    static APP: OnceLock<String> = OnceLock::new();
    APP.get_or_init(malakt_core::new_id)
}

#[derive(Default)]
struct Grid {
    run: Value,
    head: Value,
    rows: Vec<(u64, Value)>,
    at: u64,
    view: Value,
}

struct Seen {
    revision: u64,
    state: &'static str,
    error: String,
    refused: Option<Instant>,
    hello: Value,
    terminals: Value,
    locked: bool,
    grids: BTreeMap<u64, Grid>,
    wanted: bool,
    hurry: bool,
}

pub(super) struct Live {
    pc: Pc,
    keys: Keys,
    guest: Mutex<Option<Arc<Guest>>>,
    seen: Mutex<Seen>,
    news: Condvar,
}

impl Grid {
    fn blank(&mut self) {
        self.rows.clear();
        self.at = 0;
    }
}

impl Live {
    pub fn start(pc: Pc, keys: Keys) -> Arc<Self> {
        let live = Arc::new(Self {
            pc,
            keys,
            guest: Mutex::new(None),
            seen: Mutex::new(Seen {
                revision: 1,
                state: "opening",
                error: String::new(),
                refused: None,
                hello: Value::Null,
                terminals: json!([]),
                locked: false,
                grids: BTreeMap::new(),
                wanted: true,
                hurry: false,
            }),
            news: Condvar::new(),
        });
        let kept = live.clone();
        std::thread::spawn(move || kept.keep());
        live
    }

    pub fn uses(&self, pc: &Pc, keys: &Keys) -> bool {
        let same = self.pc.port == pc.port && self.pc.addresses == pc.addresses;
        let refused = held(&self.seen).refused;
        same && self.keys == *keys && refused.is_none_or(|at| at.elapsed() < SETTLED)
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
                        if seen.wanted {
                            seen.state = "opening";
                        }
                    });
                }
                Err(e) => {
                    let error = e.to_string();
                    let refused = error == UNKNOWN;
                    self.change(|seen| {
                        seen.error = error;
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
        let guest = Guest::open(
            &self.keys,
            &host_key(&self.pc)?,
            self.pc.port,
            &self.pc.addresses,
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
        let hello = guest.ask(json!({"do": "hello", "app": app()}), ANSWER)?;
        let guest = Arc::new(guest);
        *held(&self.guest) = Some(guest.clone());
        let mut views = Vec::new();
        self.change(|seen| {
            if !seen.wanted {
                return;
            }
            seen.state = "open";
            seen.error.clear();
            seen.locked = hello["locked"] == true;
            if seen.locked {
                seen.grids.values_mut().for_each(Grid::blank);
            }
            if hello["terminals"].is_array() {
                seen.terminals = hello["terminals"].clone();
            }
            seen.hello = hello;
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

    fn hear(&self, event: Value) {
        match event["event"].as_str() {
            Some("terminals") => {
                self.change(|seen| seen.terminals = event["terminals"].clone());
            }
            Some("locked") => {
                let locked = event["locked"] == true;
                let mut views = Vec::new();
                self.change(|seen| {
                    if seen.locked && !locked {
                        views = seen.grids.values().map(|grid| grid.view.clone()).collect();
                    }
                    seen.locked = locked;
                    if locked {
                        seen.grids.values_mut().for_each(Grid::blank);
                    }
                });
                for view in views {
                    let _ = self.send(view);
                }
            }
            Some("screen") => self.draw(event),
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
            "why": seen.error,
            "locked": seen.locked,
            "shells": seen.hello["shells"],
            "shell": seen.hello["shell"],
            "terminals": seen.terminals,
            "screen": screen,
        })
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
        guest.context("PC につながっていません")?.send(ask)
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
        let guest = guest.context("PC につながっていません")?;
        ensure!(guest.live(), "PC につながっていません");
        guest.ask(ask, ANSWER)
    }
}

#[cfg(test)]
mod tests {
    use super::super::desk::{alone, until, Far};
    use super::super::{connect, live};
    use super::*;
    use std::sync::atomic::Ordering;

    fn opens(far: &Far, keys: &Keys) -> Arc<Live> {
        let pc: Pc = serde_json::from_value(far.row()).unwrap();
        connect(pc, &keys.text()).unwrap();
        live(&far.id).unwrap()
    }

    #[test]
    fn a_locked_pc_does_not_take_the_terminals_off_the_list() {
        let _one = alone();
        let far = Far::start("p7a2b4");
        let live = opens(&far, &Keys::generate().unwrap());
        until("つながる", || live.state() == "open");
        let seen = live.wait(0, None, 0);
        assert_eq!(seen["terminals"], json!([{"id": 7}]));
        far.front.locked.store(true, Ordering::SeqCst);
        far.cuts();
        until("つなぎ直す", || {
            live.wait(0, None, 0)["locked"] == true
        });
        assert_eq!(live.wait(0, None, 0)["terminals"], json!([{"id": 7}]));
    }

    #[test]
    fn a_terminal_that_could_not_be_ended_is_shown_again_after_the_pc_returns() {
        let _one = alone();
        let mut far = Far::start("p7a2b4");
        let live = opens(&far, &Keys::generate().unwrap());
        until("つながる", || live.state() == "open");
        live.ask(json!({"do": "view", "terminal": 7})).unwrap();
        let views = far.front.views.clone();
        assert_eq!(views.lock().unwrap().len(), 1);
        far.closes();
        until("切れる", || live.state() != "open");
        assert!(live.ask(json!({"do": "end", "terminal": 7})).is_err());
        far.opens();
        until("もう一度見る", || views.lock().unwrap().len() == 2);
        assert_eq!(views.lock().unwrap()[1]["terminal"], 7);
    }

    #[test]
    fn a_pc_that_refused_is_not_asked_again_at_once() {
        let _one = alone();
        let far = Far::start("p7a2b4");
        far.front.removed.store(true, Ordering::SeqCst);
        let keys = Keys::generate().unwrap();
        let first = opens(&far, &keys);
        until("断られる", || first.state() == "refused");
        assert!(Arc::ptr_eq(&first, &opens(&far, &keys)));
        assert!(!Arc::ptr_eq(
            &first,
            &opens(&far, &Keys::generate().unwrap())
        ));
    }
}
