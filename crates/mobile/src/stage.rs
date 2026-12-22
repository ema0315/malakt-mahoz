use crate::link::host::{free_port, port_for, Config, Desk, Host, Joining, Line};
use crate::link::{key_text, Key, Keys};
use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

const PAPER: u32 = 0x0f1115;
const INK: u32 = 0xd4d7dd;
const PROMPT: u32 = 0x7ee787;
const KEPT: usize = 100;
const PRINTED: usize = 5;

struct Tab {
    name: String,
    lines: Vec<String>,
    lost: usize,
    typed: String,
    exited: bool,
}

impl Tab {
    fn put(&mut self, lines: impl IntoIterator<Item = String>) {
        self.lines.extend(lines);
        let over = self.lines.len().saturating_sub(KEPT);
        self.lines.drain(..over);
        self.lost += over;
    }
}

struct View {
    line: Line,
    cols: usize,
    rows: usize,
    top: Option<usize>,
}

#[derive(Default)]
struct Room {
    known: Vec<Key>,
    joining: Option<Joining>,
    lines: Vec<Line>,
    tabs: BTreeMap<u64, Tab>,
    views: BTreeMap<u64, View>,
    next: u64,
    locked: bool,
}

#[derive(Default)]
struct Practice(Mutex<Room>);

static OPEN: Mutex<Option<(Host, Arc<Practice>)>> = Mutex::new(None);

fn held<T>(it: &Mutex<T>) -> MutexGuard<'_, T> {
    it.lock().unwrap_or_else(PoisonError::into_inner)
}

fn loopback() -> Vec<IpAddr> {
    vec![IpAddr::from([127, 0, 0, 1])]
}

pub fn run(what: &str) -> Result<Value> {
    let mut open = held(&OPEN);
    if open.is_none() {
        let desk = Arc::new(Practice::default());
        let config = Config {
            keys: Keys::generate()?,
            name: "t4hz9wqm".into(),
            port: free_port(port_for(""), loopback).context("ポートがありません")?,
        };
        *open = Some((Host::start(config, loopback, desk.clone())?, desk));
    }
    let (host, desk) = open.as_ref().context("PC がありません")?;
    let mut room = held(&desk.0);
    match what {
        "code" => return Ok(json!({"code": host.offer()?.text()})),
        "allow" | "deny" => {
            let joining = room.joining.take().context("登録の途中ではありません")?;
            let device = (what == "allow").then(|| key_text(&joining.key));
            if device.is_some() {
                room.known.push(joining.key);
            }
            let _ = joining.answer.send(device);
        }
        "lock" | "unlock" => {
            room.locked = what == "lock";
            host.tell(&json!({"event": "locked", "locked": room.locked}));
        }
        "print" => room.print(),
        "cut" => room.known.iter().for_each(|key| host.cut(&key_text(key))),
        _ => bail!("この操作はありません"),
    }
    Ok(json!({}))
}

fn pieces(text: &str) -> Vec<Value> {
    let (mut x, mut out) = (0, Vec::new());
    let (prompt, rest) = text.split_at(if text.starts_with("$ ") { 2 } else { 0 });
    let mut put = |text: &str, width: usize, ink: u32| {
        out.push(json!([x, width, text, ink, PAPER, 0]));
        x += width;
    };
    if !prompt.is_empty() {
        put(prompt, 2, PROMPT);
    }
    for c in rest.chars() {
        put(&c.to_string(), if c.is_ascii() { 1 } else { 2 }, INK);
    }
    out
}

fn wide(text: &str) -> usize {
    text.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum()
}

impl Room {
    fn rows(&self) -> Value {
        let rows = self.tabs.iter().map(|(id, tab)| json!({"id": id, "run": 0, "name": tab.name, "shell": "sh", "bot": false, "exited": tab.exited}));
        json!(rows.collect::<Vec<_>>())
    }

    fn announce(&self) {
        for line in &self.lines {
            line.say(&json!({"event": "terminals", "terminals": self.rows()}));
        }
    }

    fn draw(&self, id: u64) {
        let Some((tab, view)) = self.tabs.get(&id).zip(self.views.get(&id)) else {
            return;
        };
        let mut lines = tab.lines.clone();
        if !tab.exited {
            lines.push(format!("$ {}", tab.typed));
        }
        let history = lines.len().saturating_sub(view.rows);
        let back = view
            .top
            .map_or(0, |top| (tab.lost + history).saturating_sub(top));
        let back = back.min(history);
        let more = back.min(2);
        let shown = lines.iter().skip(history - back);
        let rows: Vec<Value> = (0..view.rows + more)
            .zip(
                shown
                    .map(|line| pieces(line))
                    .chain(std::iter::repeat_with(Vec::new)),
            )
            .map(|(y, line)| json!([y, line]))
            .collect();
        let last = lines.last().map_or(0, |line| wide(line));
        let cursor =
            (back == 0 && !tab.exited).then(|| json!([last, lines.len() - history - 1, "block"]));
        view.line.say(&json!({
            "event": "screen", "terminal": id, "run": 0, "cols": view.cols, "rows": view.rows,
            "more": more, "cursor": cursor, "back": back, "history": history, "lost": tab.lost, "lines": rows,
        }));
    }

    fn print(&mut self) {
        let lines = || (1..=PRINTED).map(|n| n.to_string());
        self.tabs.values_mut().for_each(|tab| tab.put(lines()));
        for id in self.views.keys().copied().collect::<Vec<_>>() {
            self.draw(id);
        }
    }

    fn enter(&mut self, id: u64) {
        let Some(tab) = self.tabs.get_mut(&id) else {
            return;
        };
        let line = std::mem::take(&mut tab.typed);
        tab.put([format!("$ {line}")]);
        match line.split_once(' ') {
            Some(("seq", most)) => {
                tab.put((1..=most.parse().unwrap_or(1)).map(|n: u32| n.to_string()))
            }
            _ if line == "exit" => tab.exited = true,
            _ if line.is_empty() => {}
            _ => tab.put([format!("> {line}")]),
        }
        self.announce();
    }

    fn press(&mut self, id: u64, key: &str) {
        if key == "enter" {
            return self.enter(id);
        }
        let Some(tab) = self.tabs.get_mut(&id) else {
            return;
        };
        match key {
            "backspace" => drop(tab.typed.pop()),
            "ctrl+c" => {
                tab.lines.push(format!("$ {}^C", tab.typed));
                tab.typed.clear();
            }
            key => tab.typed.push_str(&format!("[{key}]")),
        }
    }

    fn ask(&mut self, line: &Line, ask: &Value) -> Result<Value, String> {
        let what = ask["do"].as_str().unwrap_or_default();
        let count = |key: &str| ask[key].as_u64().unwrap_or_default() as usize;
        if what == "hello" {
            return Ok(
                json!({"locked": self.locked, "name": "t4hz9wqm", "terminals": self.rows(), "shells": [{"id": "sh", "name": "sh"}], "shell": "sh"}),
            );
        }
        if self.locked {
            return Err("PC はロック中です".into());
        }
        if what == "tool" {
            return Ok(json!({"code": 0, "output": ask["args"]["command"]}));
        }
        if what == "open" {
            self.next += 1;
            let tab = Tab {
                name: format!("w4n9zt{}", self.next),
                lines: Vec::new(),
                lost: 0,
                typed: String::new(),
                exited: false,
            };
            self.tabs.insert(self.next, tab);
            self.announce();
            return Ok(json!({"terminal": self.next}));
        }
        let id = ask["terminal"].as_u64().unwrap_or_default();
        let text = ask["text"].as_str().unwrap_or_default();
        if matches!(what, "type" | "paste" | "press") {
            if let Some(view) = self.views.get_mut(&id) {
                view.top = None;
            }
        }
        match what {
            "view" => {
                let view = View {
                    line: line.clone(),
                    cols: count("cols"),
                    rows: count("rows"),
                    top: None,
                };
                self.views.insert(id, view);
            }
            "leave" => drop(self.views.remove(&id)),
            "fit" | "scroll" => {
                if let Some(view) = self.views.get_mut(&id) {
                    match what {
                        "fit" => (view.cols, view.rows) = (count("cols"), count("rows")),
                        _ => view.top = ask["line"].as_u64().map(|line| line as usize),
                    }
                }
            }
            "type" | "paste" => {
                for c in text.chars() {
                    if c == '\n' {
                        self.enter(id);
                    } else if let Some(tab) = self.tabs.get_mut(&id) {
                        tab.typed.push(c);
                    }
                }
            }
            "press" => {
                for key in ask["keys"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                {
                    self.press(id, key);
                }
            }
            "restart" => {
                if let Some(tab) = self.tabs.get_mut(&id) {
                    tab.lines.clear();
                    tab.exited = false;
                }
                self.announce();
            }
            "end" => {
                self.tabs.remove(&id);
                self.announce();
            }
            _ => {}
        }
        self.draw(id);
        Ok(Value::Null)
    }
}

impl Desk for Practice {
    fn device(&self, key: &Key) -> Option<String> {
        held(&self.0).known.contains(key).then(|| key_text(key))
    }

    fn joining(&self, joining: Joining) {
        held(&self.0).joining = Some(joining);
    }

    fn opened(&self, line: &Line) {
        held(&self.0).lines.push(line.clone());
    }

    fn asked(&self, line: &Line, ask: Value) {
        let answer = held(&self.0).ask(line, &ask);
        line.answer(&ask, answer);
    }

    fn closed(&self, line: &Line) {
        held(&self.0).lines.retain(|one| one.id != line.id);
    }

    fn changed(&self) {}
}
