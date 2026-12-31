use crate::native::Values;
use anyhow::{bail, Context, Result};
use base64::prelude::{Engine, BASE64_STANDARD};
use malakt_caldav::http::{Discovery, Found};
use malakt_core::{handover, Store};
use malakt_link::host::{free_port, port_for, Config, Desk, Host, Joining, Line};
use malakt_link::knock::knock;
use malakt_link::{key_text, Key, Keys, PC_NEEDS_LOCK};
use malakt_plugins::{
    Approval, Fetched, Folder, Found as Plugin, Plugins, Reply, ShelfChange, Source,
};
use malakt_screens::serve::{self, Serve};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

const PC: &str = "t4hz9wqm";
const PROFILE: &str = "g6r1nxkd";
const PAPER: u32 = 0x0f1115;
const INK: u32 = 0xd4d7dd;
const PROMPT: u32 = 0x7ee787;
const KEPT: usize = 100;
const PRINTED: usize = 5;
const STILL: &str = "https://r5mt28.example/";
const SPOKEN: &str = "吾輩は猫である。名前はまだ無い。どこで生れたか頓と見当がつかぬ。";
const LETTER: Duration = Duration::from_millis(60);
const VIEW_ONLY: &str = "このスマホは閲覧のみです";

static HOLDS: AtomicBool = AtomicBool::new(false);
static LISTED_MORE: AtomicBool = AtomicBool::new(false);
static LEFT: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

struct Tab {
    name: String,
    lines: Vec<String>,
    lost: usize,
    typed: String,
    exited: bool,
    mouse: bool,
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

const MODELS: [&str; 3] = [
    "n3v8qd",
    "w5t2kr",
    "h4kq9zr2mw7xv3nd8tj5bp6fy1sg0cl9ae2uo4ik7rz3qm8wx5vh1nt6",
];

const NAMED: (&str, &str) = (
    "d3fv8qk2mz7xw4nt9bj5hp1ry6sg0cl8ae2uo4ik7rz3qm9wx5vh1nt6d3fv8qk2mz7xw4nt9bj5hp1ry6sg0cl8ae2uo4ik7rz3qm9wx5vh1nt6d3fv8qk2mz7xw4nt9",
    "r8fk3t",
);

#[derive(Default)]
struct Room {
    known: Vec<Key>,
    invited: Option<Key>,
    joining: Option<Joining>,
    lines: Vec<Line>,
    tabs: BTreeMap<u64, Tab>,
    pages: BTreeMap<u64, String>,
    shown: Vec<u64>,
    active: Option<u64>,
    views: BTreeMap<u64, View>,
    next: u64,
    deep: bool,
    local: bool,
    kept: BTreeMap<String, String>,
    listening: bool,
    model: usize,
}

#[derive(Default)]
struct Practice {
    room: Mutex<Room>,
    path: PathBuf,
    serve: Mutex<Option<Serve>>,
    views: AtomicBool,
    bare: AtomicBool,
    offer: Mutex<Value>,
    refused: AtomicBool,
    cuts: AtomicUsize,
}

struct Open {
    host: Option<Host>,
    desk: Arc<Practice>,
    keys: String,
    port: u16,
}

static OPEN: Mutex<Option<Open>> = Mutex::new(None);
static OFFERS: AtomicUsize = AtomicUsize::new(1);

fn held<T>(it: &Mutex<T>) -> MutexGuard<'_, T> {
    it.lock().unwrap_or_else(PoisonError::into_inner)
}

fn loopback() -> Vec<IpAddr> {
    vec![IpAddr::from([127, 0, 0, 1])]
}

impl Open {
    fn new() -> Result<Self> {
        let dir = std::env::temp_dir().join(format!("malakt-stage-{}", malakt_core::new_id()));
        std::fs::create_dir(&dir)?;
        let desk = Practice {
            path: dir.join("data.sqlite3"),
            ..Practice::default()
        };
        fill(&mut Store::open(&desk.path)?)?;
        let mut open = Self {
            host: None,
            desk: Arc::new(desk),
            keys: Keys::generate()?.text(),
            port: free_port(port_for(""), loopback).context("ポートがありません")?,
        };
        open.start()?;
        Ok(open)
    }

    fn start(&mut self) -> Result<()> {
        let config = Config {
            keys: Keys::parse(&self.keys)?,
            name: PC.into(),
            port: self.port,
        };
        self.host = Some(Host::start(config, loopback, self.desk.clone())?);
        Ok(())
    }
}

fn fill(s: &mut Store) -> Result<()> {
    s.set_setting("scene", Some("sky"))?;
    for title in ["吾輩は猫である。", "名前はまだ無い。"] {
        s.add_task_in(None, title)?;
    }
    Ok(())
}

fn painting() -> Vec<u8> {
    const SIDE: u32 = 96;
    let size = 54 + SIDE * SIDE * 3;
    let mut data = b"BM".to_vec();
    for part in [size, 0, 54, 40, SIDE, SIDE, 1 | 24 << 16, 0, 0, 0, 0, 0, 0] {
        data.extend(part.to_le_bytes());
    }
    for y in 0..SIDE {
        for x in 0..SIDE {
            data.extend([200 - y as u8, 90 + x as u8, 60 + (x + y) as u8 / 2]);
        }
    }
    data
}

fn turns(path: &Path) -> Result<String> {
    let mut s = Store::open(path)?;
    let bot = s.main_ai_bot()?.id;
    let task = s.add_task_in(None, "どこで生れたか")?.id;
    let picture = path.with_file_name("h7wq3z.bmp");
    std::fs::write(&picture, painting())?;
    let run = json!({"cli": "claude", "id": "fj48a6", "shell": "", "dir": ""});
    let id = malakt_core::new_id();
    let items = json!([
        {"k": "refs", "refs": [
            {"kind": "task", "id": task, "name": "q7xk2m"},
            {"kind": "task", "id": "m5zg7q", "name": "k92cvb"},
        ]},
        {"k": "files", "f": [
            {"name": "h7wq3z.bmp", "path": picture, "image": true},
            {"name": "b8nq3v.txt", "path": "", "image": false},
        ]},
        {"k": "user", "t": "吾輩は猫である。", "from": "p3v8rk", "ed": true},
        {"k": "tool", "t": "q3w8rn", "s": "done", "d": null, "span": [1000, 3000]},
        {"k": "tool", "t": "c5drx9", "s": "failed", "d": "h8mk45", "span": [3000, 66000]},
        {"k": "talk", "run": run, "p": "どこで生れたか", "r": "とんと**見当**がつかぬ"},
        {"k": "agents", "id": "u3tq94", "jobs": [
            {"t": "xf84kn", "cli": "claude", "task": task, "s": "done", "d": null, "span": [0, 5000]},
            {"t": "b2m6tc", "cli": "claude", "task": "", "s": "failed", "d": "y9fz3w", "span": [null, null]},
        ]},
        {"k": "thread", "chat": "", "t": "9afhv7", "reply": "薄暗いじめじめした所で", "e": null, "ms": 4000},
        {"k": "error", "t": "mv83bz"},
        {"k": "assistant", "t": "名前はまだ無い。"},
        {"k": "choices", "c": ["y64ncr", "rsv9ct"]},
    ]);
    keep_chat(&mut s, &bot, &id, items)?;
    Ok(id)
}

fn signed_out(path: &Path) -> Result<String> {
    let mut s = Store::open(path)?;
    let bot = s.main_ai_bot()?.id;
    let id = malakt_core::new_id();
    let items = json!([
        {"k": "user", "t": "吾輩は猫である。"},
        {"k": "error", "t": "Claude Code にサインインしていません。ターミナルで Claude Code を開いてサインインしてください"},
    ]);
    keep_chat(&mut s, &bot, &id, items)?;
    Ok(id)
}

fn keep_chat(s: &mut Store, bot: &str, id: &str, items: Value) -> Result<()> {
    let chat = json!({"id": id, "bot": bot, "turns": [], "items": items});
    s.set_setting(&format!("ai.chat.{id}"), Some(&chat.to_string()))?;
    let entry = json!({
        "id": id, "bot": bot, "title": "t6xw4h", "preview": "名前はまだ無い。",
        "updated": malakt_core::now_ms(), "task": null
    });
    let all = json!({"current": id, "chats": [entry]});
    s.set_setting("ai.chats", Some(&all.to_string()))?;
    Ok(())
}

pub fn run(what: &str) -> Result<Value> {
    if matches!(what, "hold" | "go") {
        HOLDS.store(what == "hold", Ordering::SeqCst);
        return Ok(json!({}));
    }
    let mut open = held(&OPEN);
    if what == "fresh" {
        *open = None;
    }
    if open.is_none() {
        *open = Some(Open::new()?);
    }
    let open = open.as_mut().context("PC がありません")?;
    match what {
        "fresh" => return Ok(json!({})),
        "off" => {
            open.host = None;
            return Ok(json!({}));
        }
        "on" | "bare" => {
            open.host = None;
            open.desk.bare.store(what == "bare", Ordering::SeqCst);
            open.start()?;
            return Ok(json!({}));
        }
        _ => {}
    }
    if what == "turns" {
        let id = turns(&open.desk.path)?;
        tell_changed();
        return Ok(json!({"chat": id}));
    }
    if what == "signed_out" {
        let id = signed_out(&open.desk.path)?;
        tell_changed();
        return Ok(json!({"chat": id}));
    }
    let desk = open.desk.clone();
    let host = open.host.as_ref().context("PC がありません")?;
    if matches!(what, "view" | "edit") {
        desk.views.store(what == "view", Ordering::SeqCst);
        host.tell(&json!({"event": "access", "edit": what == "edit"}));
        return Ok(json!({}));
    }
    match what {
        "offer" => {
            *held(&desk.offer) =
                json!({"turn": OFFERS.fetch_add(1, Ordering::SeqCst), "name": PROFILE});
            desk.refused.store(false, Ordering::SeqCst);
            host.tell(&json!({"event": "offer", "offer": *held(&desk.offer)}));
            return Ok(json!({}));
        }
        "refused" => return Ok(json!({"refused": desk.refused.load(Ordering::SeqCst)})),
        "drop" => {
            desk.cuts.store(2, Ordering::SeqCst);
            return Ok(json!({}));
        }
        "reset" => {
            *held(&desk.offer) = Value::Null;
            desk.cuts.store(0, Ordering::SeqCst);
        }
        _ => {}
    }
    let mut room = held(&desk.room);
    match what {
        "code" => {
            let (code, typed) = host.offer()?;
            return Ok(json!({"code": code.text(), "typed": typed}));
        }
        "invite" => {
            let code = host.invite()?;
            room.invited = Some(code.once);
            return Ok(json!({"code": code.text()}));
        }
        "knock" => {
            let code = host.invite()?;
            room.invited = Some(code.once);
            std::thread::spawn(move || {
                let _ = knock(&loopback(), &code, &AtomicBool::new(false));
            });
        }
        "joining" => return Ok(json!({"joining": room.joining.is_some()})),
        "allow" | "deny" => {
            let joining = room.joining.take().context("登録の途中ではありません")?;
            let device = (what == "allow").then(|| key_text(&joining.key));
            if device.is_some() {
                room.known.push(joining.key);
            }
            let _ = joining.answer.send(device);
        }
        "reset" => {
            room.kept.clear();
            room.pages.clear();
            room.shown.clear();
            room.active = None;
            (room.deep, room.local, room.model) = (false, false, 0);
        }
        "print" => room.print(),
        "cut" => room.known.iter().for_each(|key| host.cut(&key_text(key))),
        _ => bail!("この操作はありません"),
    }
    Ok(json!({}))
}

pub fn leave_sign_in(id: &str) {
    held(&LEFT).insert(id.to_owned());
}

pub fn sign_in(ask: &Value) -> Option<Value> {
    if ask["args"] != json!(["auth", "login", "--web"]) {
        return None;
    }
    let id = ask["id"].as_str()?;
    while !held(&LEFT).contains(id) {
        std::thread::sleep(LETTER);
    }
    Some(
        json!({"code": 2, "output": "", "links": [], "user": "", "secrets": ask["secrets"], "changed": false}),
    )
}

fn part(v: &Values) -> Option<&str> {
    v.get("endpoint")?.strip_prefix(STILL)
}

pub fn plays(v: &Values) -> bool {
    part(v).is_some()
}

pub fn reply(v: &Values, payload: &Value, write: &dyn Fn(&str)) -> Option<Result<String>> {
    let said = payload["messages"].as_array()?.last()?;
    if payload["messages"][0]["content"] == malakt_ai::route::PROMPT {
        let apart = said["content"].as_str()?.ends_with("ニャーニャー泣いて");
        return part(v).map(|_| Ok(if apart { "NEW" } else { "CONTINUE" }.to_owned()));
    }
    Some(Ok(match part(v)? {
        "hold" => {
            if HOLDS.load(Ordering::SeqCst) {
                write("名前は");
            }
            while HOLDS.load(Ordering::SeqCst) {
                std::thread::sleep(LETTER);
            }
            "名前はまだ無い。".to_owned()
        }
        "echo" => said["content"]
            .as_str()?
            .split(malakt_ai::tools::NOTE_HEAD)
            .next()?
            .to_owned(),
        "refuse" => return Some(Err(anyhow::anyhow!("接続できません"))),
        "track" if said["role"] != "tool" => {
            let (_, rest) = said["content"].as_str()?.split_once("（id: ")?;
            let (id, _) = rest.split_once('）')?;
            let args = json!({"id": id, "percent": 60, "status": "in_process"});
            json!({"tool": "update_task", "args": args}).to_string()
        }
        "react" => json!({"tool": "react_to_message", "args": {"emoji": "👍"}}).to_string(),
        "shell" => {
            let args = json!({"command": "吾輩は猫である。", "explain": "q7xk2mvp"});
            json!({"tool": "run_shell", "args": args}).to_string()
        }
        "offer" => {
            let moves = said["content"].as_str()?.contains("ニャーニャー泣いて");
            while HOLDS.load(Ordering::SeqCst) && !moves {
                std::thread::sleep(LETTER);
            }
            offer(said["content"].as_str()?, said["role"] == "tool")
        }
        _ => "吾輩は猫である。".to_owned(),
    }))
}

fn offer(said: &str, answers: bool) -> String {
    let call = |name: &str, args: Value| json!({"tool": name, "args": args}).to_string();
    if answers {
        let options = json!({"options": ["どこで生れたか", "見当がつかぬ"]});
        format!("名前はまだ無い。\n{}", call("ask_choice", options))
    } else if said.contains("ニャーニャー泣いて") {
        let change = |name: &str, args: Value| json!({"tool": name, "args": args});
        let changes = [
            change("set_list_view", json!({"priority": "high"})),
            change("set_ai_settings", json!({"model": "xn3v7k"})),
            change("open_dialog", json!({"name": "notices"})),
        ];
        json!({ "changes": changes }).to_string()
    } else if said.contains("書生という") {
        let changes = json!([
            {"tool": "open_dialog", "args": {"name": "notices"}},
            {"tool": "lock", "args": {"action": "lock_now"}},
        ]);
        json!({ "changes": changes }).to_string()
    } else if said.contains("薄暗い") {
        let args = json!({"plugin_id": "task-markdown", "enabled": true});
        call("set_plugin_enabled", args)
    } else if said.contains("見当がつかぬ") {
        call("navigate", json!({"to": "all"}))
    } else if said.contains("吾輩は猫である。") {
        call("find_icons", json!({"query": "cat"}))
    } else {
        "とんと見当がつかぬ。".to_owned()
    }
}

pub fn models(v: &Values) -> Option<Result<Value>> {
    let is = |key: &str, value: &str| v.get(key).is_some_and(|found| found == value);
    if is("provider", "opencode") && is("token", "r5mt28") {
        return Some(Ok(json!({ "models": [] })));
    }
    let row = |id: &str| json!({"id": id, "name": id, "group": "おすすめ", "listed": true});
    let mut rows = vec![row("xn3v7k")];
    if part(v)? == "changing" && !LISTED_MORE.fetch_xor(true, Ordering::SeqCst) {
        rows.push(row("k92cvb"));
    }
    Some(Ok(json!({ "models": rows })))
}

const SERVER: &str = "http://w8r3kd.example:1234";

fn near(used: &str) -> Value {
    let row = |id: &str, name: &str| json!({"id": id, "name": name, "on": id == used});
    json!([
        row(SERVER, "LM Studio"),
        row("http://w8r3kd.example:11434", "Ollama")
    ])
}

pub fn servers(v: &Values) -> Option<Value> {
    part(v)?;
    let used = v.get("endpoint").filter(|url| !url.is_empty());
    let used = used.map_or(SERVER, String::as_str);
    Some(json!({"servers": near(used), "url": used, "away": true, "fault": null}))
}

fn gauge() -> Value {
    use malakt_ai::context::ContextSize;
    use malakt_ai::gauge::{Gauge, Plan};
    let parts = [4_000, 2_000, 18_000, 3_000, 0, 1_000, 9_000, 3_000];
    Gauge {
        meter: plan(),
        context: Some(ContextSize::new(40_000, Some(200_000), &parts)),
        shell: Some("w8dk3r".into()),
        ..Gauge::of(Plan::ClaudeCode.provider())
    }
    .drawn()
}

pub fn meter(v: &Values) -> Option<malakt_ai::usage::Meter> {
    part(v).and_then(|_| plan())
}

fn plan() -> Option<malakt_ai::usage::Meter> {
    serde_json::from_value(json!({
        "service": "Q7xk2mvp", "plan": "R4tn", "page": "https://q7xk2mvp.example/usage",
        "windows": [
            {"label": "5 時間", "percent": 12.0, "resets_at": null},
            {"label": "1 週間", "percent": 84.0, "resets_at": null},
        ],
        "spend": null,
    }))
    .ok()
}

fn knobs(fast: bool, window: &str) -> Value {
    json!([
        {"id": "context", "name": "コンテキスト", "switch": false, "value": window, "usual": "200k",
            "choices": [{"id": "200k", "name": "200K", "on": false}, {"id": "1m", "name": "1M", "on": false}]},
        {"id": "fast", "name": "Fast", "switch": true, "value": if fast { "on" } else { "off" }, "usual": "off",
            "choices": [{"id": "off", "name": "Standard", "on": false}, {"id": "on", "name": "Fast", "on": true}]},
    ])
}

fn agent(line: Line, ask: Value) {
    if ask["here"] == true {
        return line.answer(&ask, Ok(json!({"agents": ["acp-codex", "acp-claude"]})));
    }
    let levels = json!(["high", "ultra"]);
    if ask["prompt"].is_null() {
        let answer = json!({"current": "default", "efforts": [], "models": [
            {"id": "default", "name": "Default", "efforts": []},
            {"id": "y9fz3wqd", "name": "Y9fz", "efforts": levels, "controls": knobs(false, "200k")},
        ]});
        return line.answer(&ask, Ok(answer));
    }
    std::thread::spawn(move || {
        for (at, letter) in SPOKEN.char_indices() {
            std::thread::sleep(LETTER);
            let text = &SPOKEN[..at + letter.len_utf8()];
            line.say(&json!({"event": "agent", "call": ask["call"], "text": text}));
        }
        line.answer(&ask, Ok(json!({ "text": SPOKEN })));
    });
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
            line.say(
                &json!({"event": "terminals", "terminals": self.rows(), "strip": self.strip()}),
            );
        }
    }

    fn strip(&self) -> Value {
        let row = |id: &u64| match (self.tabs.get(id), self.pages.get(id)) {
            (Some(tab), _) => Some(json!({"tab": id, "kind": "terminal", "name": tab.name})),
            (_, Some(url)) => {
                Some(json!({"tab": id, "kind": "browser", "name": format!("p{id}"), "url": url}))
            }
            _ => None,
        };
        let hidden = self.tabs.keys().filter(|id| !self.shown.contains(id));
        json!({
            "tabs": self.shown.iter().filter_map(row).collect::<Vec<_>>(),
            "behind": hidden.filter_map(row).collect::<Vec<_>>(),
            "groups": [],
            "active": self.active,
        })
    }

    fn front(&mut self, id: u64) {
        if !self.shown.contains(&id) {
            self.shown.push(id);
        }
        self.active = Some(id);
    }

    fn hide(&mut self, id: u64) {
        self.shown.retain(|shown| *shown != id);
        self.pages.remove(&id);
        if self.active == Some(id) {
            self.active = self.shown.last().copied();
        }
    }

    fn turn(&mut self, ask: &Value) -> Result<Value, String> {
        let tab = ask["tab"].as_u64();
        match (ask["strip"].as_str().unwrap_or_default(), tab) {
            ("page", _) => {
                let url = ask["url"].as_str().unwrap_or_default().to_owned();
                let id = tab.unwrap_or(self.next + 1);
                self.next = self.next.max(id);
                self.pages.insert(id, url);
                self.front(id);
            }
            ("show", Some(id)) => self.front(id),
            ("shut", Some(id)) => self.hide(id),
            _ => return Err("この操作はありません".into()),
        }
        self.announce();
        Ok(Value::Null)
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
        let more = back.min(view.rows);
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
        let row = lines.len() + back - history;
        let cursor =
            (!tab.exited && row <= view.rows + more).then(|| json!([last, row - 1, "block"]));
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
            _ if line == "mouse" => tab.mouse = true,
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

    fn mind(&self) -> Value {
        let mut models = MODELS
            .map(|id| json!({"id": id, "name": id, "group": ""}))
            .to_vec();
        models.push(json!({"id": NAMED.0, "name": NAMED.1, "group": ""}));
        let efforts = ["low", "high"].map(|id| json!({"id": id, "name": id}));
        let services = [
            ("claude", "Claude Code", "ACP", "square-terminal", "#e90c0c"),
            ("local", "ローカル AI", "ローカル", "monitor", "#666666"),
        ];
        let services = services.map(|(id, name, group, mark, tint)| {
            json!({"id": id, "name": name, "group": group, "badge": group, "mark": mark, "tint": tint, "kind": "pc"})
        });
        let mut rows = self.live();
        if self.local {
            let used = self.kept.get("AiServer").map_or(SERVER, String::as_str);
            rows["AiServer"] = json!({"look": "server", "value": used, "servers": near(used)});
            rows["AiKey"] = json!({"text": "••••", "own": true});
        } else {
            rows["AiServer"] = Value::Null;
        }
        json!({
            "service": services[usize::from(self.local)], "services": services, "rows": rows,
            "model": MODELS[self.model], "modelName": MODELS[self.model],
            "models": models,
            "effort": if self.deep { "high" } else { "low" },
            "usage": gauge(),
            "efforts": if self.local { json!([]) } else { json!(efforts) },
            "controls": if self.local { json!([]) } else {
                knobs(self.kept.get("fast").is_some_and(|on| on == "on"), self.kept.get("context").map_or("200k", String::as_str))
            },
        })
    }

    fn live(&self) -> Value {
        let kept = |id: &str| self.kept.get(id).map_or("", String::as_str);
        let menu = |id: &str| {
            let choices = [("", "標準"), ("sh", "sh")];
            let choices = choices.map(|(id, name)| json!({"id": id, "name": name}));
            json!({"look": "chips", "value": kept(id), "choices": choices,
                "standard": "", "changed": !kept(id).is_empty()})
        };
        let custom: Value = serde_json::from_str(kept("AiCustom")).unwrap_or_else(
            |_| json!({"name": "n5c8vr", "url": "https://n5c8vr.example/v1", "shape": "openai"}),
        );
        let switch =
            |id: &str| json!({"look": "switch", "value": (kept(id) == "true").to_string()});
        json!({
            "PcAutostart": switch("PcAutostart"), "PcDownload1": switch("PcDownload1"),
            "PcDownload0": {"look": "text", "value": "/n4rj9w/w5hk8d", "hint": "~/"},
            "PcBrowserData": {"look": "wipe", "text": "8 MB"},
            "PaneKeys": menu("PaneKeys"),
            "AiShell": menu("AiShell"), "AiAcpShell": menu("AiAcpShell"), "AiUsageShell": menu("AiUsageShell"),
            "AiAgentShell": menu("AiAgentShell"), "AiCoordinator": menu("AiCoordinator"),
            "AiServer": {"look": "server", "value": kept("AiServer"), "servers": near(kept("AiServer"))},
            "AiAccount": {"look": "account", "text": "@w8r3kd"},
            "AiKey": {"text": if kept("AiKey").is_empty() { "" } else { "••••" }, "own": true},
            "AiChatGpt": {"text": kept("AiChatGpt")},
            "AiCustom": {"name": custom["name"], "url": custom["url"], "shape": custom["shape"],
                "shapes": [{"id": "openai", "name": "OpenAI 互換"}, {"id": "acp", "name": "ACP"}]},
        })
    }

    fn ask(&mut self, line: &Line, ask: &Value) -> Result<Value, String> {
        let what = ask["do"].as_str().unwrap_or_default();
        match what {
            "live" => return Ok(self.live()),
            "ties" => return Ok(json!({"states": {}})),
            "cookies" => return Ok(json!({"cookies": [], "run": 0})),
            "mcp" => {
                match ask["command"].as_str() {
                    Some("start") => self.listening = true,
                    Some("stop") => self.listening = false,
                    _ => {}
                }
                let url = self.listening.then_some("http://127.0.0.1:47811/mcp");
                return Ok(
                    json!({"epoch": 0, "fixed": false, "port": 47811, "host": "localhost", "url": url}),
                );
            }
            "call" => {
                let text = |key: &str| ask["ask"][key].as_str().unwrap_or_default().to_owned();
                let value = match &ask["ask"]["value"] {
                    Value::Bool(on) => on.to_string(),
                    _ => text("value"),
                };
                self.kept.insert(text("key"), value);
                self.announce();
                return Ok(json!({}));
            }
            _ => {}
        }
        let count = |key: &str| ask[key].as_u64().unwrap_or_default() as usize;
        if what == "tool" && ask["name"] == "gh" {
            let asks_who = ask["args"]["args"][1] == "user";
            let output = if asks_who {
                "q7xk2mvp"
            } else {
                "吾輩は猫である。"
            };
            return Ok(json!({"code": 0, "output": output, "links": []}));
        }
        if what == "tool" {
            return Ok(json!({"code": 0, "output": ask["args"]["command"]}));
        }
        if what == "mind" {
            if let Some(service) = ask["service"].as_str() {
                self.local = service == "local";
            }
            if let Some(model) = ask["model"].as_str() {
                self.model = MODELS.iter().position(|id| *id == model).unwrap_or(0);
            }
            if let Some(effort) = ask["effort"].as_str() {
                self.deep = effort == "high";
            }
            if let (Some(id), Some(value)) =
                (ask["param"]["id"].as_str(), ask["param"]["value"].as_str())
            {
                self.kept.insert(id.to_owned(), value.to_owned());
            }
            return Ok(self.mind());
        }
        if what == "strip" {
            return self.turn(ask);
        }
        if matches!(what, "open" | "resume" | "sign_in") {
            self.next += 1;
            let tab = Tab {
                name: format!("w4n9zt{}", self.next),
                lines: Vec::new(),
                lost: 0,
                typed: String::new(),
                exited: false,
                mouse: false,
            };
            self.tabs.insert(self.next, tab);
            if ask["front"] == true || what == "sign_in" {
                self.front(self.next);
            }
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
            "click" => {
                if let Some(tab) = self.tabs.get_mut(&id).filter(|tab| tab.mouse) {
                    let (col, row) = (count("col"), count("row"));
                    tab.put([format!("click {col} {row}")]);
                    self.announce();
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
                self.hide(id);
                self.announce();
            }
            _ => {}
        }
        self.draw(id);
        Ok(Value::Null)
    }
}

#[derive(Default)]
struct Safe {
    on: AtomicBool,
    published: AtomicUsize,
    kept: Mutex<Option<Fetched>>,
}

impl Safe {
    fn kept(&self) -> MutexGuard<'_, Option<Fetched>> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl serve::Ties for Safe {
    fn discover(&self, url: &str, user: &str, _: &str) -> Result<Discovery, String> {
        Ok(Discovery {
            base: url.into(),
            addresses: Vec::new(),
            calendars: vec![Found {
                href: "/k92cvb/".into(),
                name: "k92cvb".into(),
                read_only: false,
            }],
            user: Some(user.into()),
        })
    }

    fn secret(&self, _: &str, _: &str) -> Result<String, String> {
        Ok("t8mz4q".into())
    }

    fn keep(&self, _: &str, _: Option<&str>) -> Result<(), String> {
        Ok(())
    }

    fn password(&self, _: &str) -> Result<Option<String>, String> {
        Ok(Some("q7xk2mvp".into()))
    }

    fn keep_password(&self, _: &str, _: Option<&str>) -> Result<(), String> {
        Ok(())
    }

    fn shelf(&self, _: &Store) -> Result<Plugins, String> {
        let toml = include_str!("../../../examples/plugins/task-markdown/plugin.toml");
        let mut plugin = Plugin::bundled(toml, b"")?;
        plugin.hash = "k92cvb".into();
        let mut plugins = Plugins::default();
        if self.on.load(Ordering::SeqCst) {
            let id = plugin.manifest.id.clone();
            plugins.approved.insert(id, Approval::of(&plugin));
        }
        plugins.found.plugins.push(plugin);
        if let Some(kept) = self.kept().clone() {
            plugins.found.plugins.push(Plugin {
                manifest: kept.manifest,
                assets: kept.assets,
                files: Vec::new(),
                hash: kept.origin.hash.clone(),
                origin: Some(kept.origin),
                dir: "/n4rj9w/plugins/q7xk2mvp".into(),
                shadowed: Vec::new(),
                bundled: None,
                granted: Vec::new(),
            });
        }
        for (path, from) in [
            ("/n4rj9w/plugins", Source::Default),
            ("/n4rj9w/t8mz4q", Source::Setting),
        ] {
            let path = path.into();
            plugins.folders.push(Folder { path, from });
        }
        Ok(plugins)
    }

    fn change_shelf(&self, _: &mut Store, change: ShelfChange) -> Result<(), String> {
        match change {
            ShelfChange::Enable { .. } => self.on.store(true, Ordering::SeqCst),
            ShelfChange::Disable { .. } => self.on.store(false, Ordering::SeqCst),
            ShelfChange::Keep { fetched, .. } => *self.kept() = Some(*fetched),
            _ => {}
        }
        Ok(())
    }

    fn web(&self, _: &str, _: &str, _: u64) -> Result<Reply, String> {
        let version = self.published.fetch_add(1, Ordering::SeqCst) + 1;
        let permissions = match version {
            1 => r#""read""#,
            _ => r#""read", "write""#,
        };
        let body = format!(
            "id = \"q7xk2mvp\"\nname = \"t4hz9w\"\nversion = \"{version}\"\napi = 1\npermissions = [{permissions}]\nwasm_base64 = \"AGFzbQ==\"\n"
        );
        Ok(Reply {
            status: 200,
            location: None,
            body: body.into_bytes(),
        })
    }

    fn run_plugin(
        &self,
        _: &mut Store,
        _: &str,
        export: &str,
        _: &Value,
    ) -> Result<String, String> {
        Ok(match export {
            "field" => json!({"markdown": "c6wj3n"}),
            "command" => json!({"copy": "c6wj3n"}),
            _ => json!({}),
        }
        .to_string())
    }
}

impl Practice {
    fn hello(&self) -> Value {
        json!({
            "name": PC, "terminals": held(&self.room).rows(),
            "strip": held(&self.room).strip(),
            "shells": [{"id": "sh", "name": "sh"}], "shell": "sh",
            "agents": [{"id": "custom-1", "name": "c8j3yp"}],
            "edit": !self.views.load(Ordering::SeqCst),
            "addresses": loopback(),
            "profile": {"name": PROFILE, "icon": "briefcase", "tint": null},
            "offer": *held(&self.offer),
        })
    }

    fn hand(&self, line: &Line, ask: Value) {
        let out = self.path.with_file_name("given");
        let step = ask["step"].as_str().unwrap_or_default();
        match step {
            "take" => {
                let packed = handover::pack(&self.path, &out, PROFILE, &[]);
                let said = packed.map(|packed| json!({"slip": packed.slip}));
                return line.answer(&ask, said.map_err(|e| e.to_string()));
            }
            "give" => {
                let line = line.clone();
                std::thread::spawn(move || {
                    while HOLDS.load(Ordering::SeqCst) {
                        std::thread::sleep(LETTER);
                    }
                    let at = ask["at"].as_u64().unwrap_or_default() as usize;
                    let said = std::fs::read(out)
                        .map(|data| json!({"data": BASE64_STANDARD.encode(&data[at..])}));
                    line.answer(&ask, said.map_err(|e| e.to_string()));
                });
                return;
            }
            "pause" => return line.answer(&ask, Ok(json!({}))),
            _ => {}
        }
        *held(&self.offer) = Value::Null;
        let left = |cuts: usize| cuts.checked_sub(1);
        let cuts = &self.cuts;
        if step == "seal"
            && cuts
                .try_update(Ordering::SeqCst, Ordering::SeqCst, left)
                .is_ok()
        {
            let device = line.device.clone();
            std::thread::spawn(move || {
                if let Some(host) = held(&OPEN).as_ref().and_then(|open| open.host.as_ref()) {
                    host.cut(&device);
                }
            });
            return;
        }
        self.refused.store(step == "refuse", Ordering::SeqCst);
        let logins = json!([{"service": "claude", "key": "r5vbn8qk"}]);
        line.answer(&ask, Ok(json!({"keys": {"logins": logins}})));
        line.say(&json!({"event": "offer", "offer": null}));
    }

    fn serve(&self, line: &Line, ask: Value) {
        let mut serve = held(&self.serve);
        let serve = serve.get_or_insert_with(|| {
            Serve::open(self.path.clone(), Arc::new(Safe::default()), tell_changed)
        });
        serve.ask(line.clone(), ask, !self.views.load(Ordering::SeqCst));
    }
}

fn tell_changed() -> bool {
    std::thread::spawn(|| {
        if let Some(host) = held(&OPEN).as_ref().and_then(|open| open.host.as_ref()) {
            host.tell(&json!({"event": "changed"}));
        }
    });
    true
}

impl Desk for Practice {
    fn device(&self, key: &Key) -> Option<String> {
        held(&self.room).known.contains(key).then(|| key_text(key))
    }

    fn joining(&self, joining: Joining) {
        let mut room = held(&self.room);
        if room.invited.take_if(|once| *once == joining.once).is_some() {
            room.known.push(joining.key);
            let _ = joining.answer.send(Some(key_text(&joining.key)));
            return;
        }
        room.joining = Some(joining);
    }

    fn opened(&self, line: &Line) {
        held(&self.room).lines.push(line.clone());
    }

    fn asked(&self, line: &Line, ask: Value) {
        match ask["do"].as_str().unwrap_or_default() {
            "hello" if self.bare.load(Ordering::SeqCst) => {
                line.answer(&ask, Err(PC_NEEDS_LOCK.into()));
            }
            "hello" => line.answer(&ask, Ok(self.hello())),
            "hand" => self.hand(line, ask),
            "call"
                if held(&self.room).live()[ask["ask"]["key"].as_str().unwrap_or("")]
                    .is_object() =>
            {
                let answer = held(&self.room).ask(line, &ask);
                line.answer(&ask, answer);
            }
            what if serve::takes(what) => self.serve(line, ask),
            "agent" | "tool" if self.views.load(Ordering::SeqCst) => {
                line.answer(&ask, Err(VIEW_ONLY.into()));
            }
            "agent" => agent(line.clone(), ask),
            _ => {
                let answer = held(&self.room).ask(line, &ask);
                line.answer(&ask, answer);
            }
        }
    }

    fn closed(&self, line: &Line) {
        held(&self.room).lines.retain(|one| one.id != line.id);
    }

    fn changed(&self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sign_in_ends_without_an_account_when_it_is_left() {
        let ask = json!({"id": "h3nd8wzr", "args": ["auth", "login", "--web"], "secrets": {}});
        leave_sign_in("h3nd8wzr");
        let told = sign_in(&ask).unwrap();
        assert_eq!(
            (&told["code"], &told["changed"]),
            (&json!(2), &json!(false))
        );
        assert_eq!(
            sign_in(&json!({"id": "h3nd8wzr", "args": ["status"]})),
            None
        );
    }

    #[test]
    fn echo_answers_with_only_what_the_user_said() {
        let said = "吾輩は猫である。";
        let note = malakt_ai::tools::turn_note("t8mz4q", "k92cvb", "");
        let payload = json!({"messages": [{"role": "user", "content": format!("{said}{note}")}]});
        let v = Values::from([("endpoint".to_owned(), format!("{STILL}echo"))]);
        assert_eq!(reply(&v, &payload, &|_| ()).unwrap().unwrap(), said);
    }

    #[test]
    fn the_test_account_of_a_catalog_service_is_listed_without_a_request() {
        let v = Values::from([
            ("provider".to_owned(), "opencode".to_owned()),
            ("token".to_owned(), "r5mt28".to_owned()),
        ]);
        assert_eq!(models(&v).unwrap().unwrap()["models"], json!([]));
    }

    #[test]
    fn a_changing_server_lists_other_models_each_time_it_is_asked() {
        let v = Values::from([("endpoint".to_owned(), format!("{STILL}changing"))]);
        let listed = || models(&v).unwrap().unwrap()["models"].clone();
        let (first, second) = (listed(), listed());
        assert_ne!(first, second);
        for rows in [first, second] {
            assert_eq!(rows[0]["id"], "xn3v7k");
        }
    }
}
