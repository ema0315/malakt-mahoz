mod screen;
mod tool;

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, Hasher, RandomState};
use std::net::IpAddr;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use gpui_kit::*;
use malakt_core::phones::Phone;
use malakt_mobile::link::host::{free_port, port_for, Config, Desk, Host, Joining, Line, OFFER};
use malakt_mobile::link::{key_text, Key, Keys};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::db::{self, Db};
use crate::term;
use screen::Screen;

pub const KEY: &str = "remote";
const ON: &str = "phones.on";
const PORT: &str = "phones.port";
const SLOT: &str = "phones.key";
const SECRET_WHAT: &str = "スマホの接続の鍵";
const LOCKED: &str = "PC がロック中です";
pub(crate) const CLOSED: &str = "このターミナルは閉じられました";
const TELL: Duration = Duration::from_millis(200);

pub type Find = Arc<dyn Fn() -> Vec<IpAddr> + Send + Sync>;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Door {
    pub on: bool,
    pub busy: bool,
    pub error: Option<String>,
    pub blocked: Option<String>,
    pub addresses: Vec<String>,
    pub port: Option<u16>,
    pub online: Vec<String>,
    pub code: Option<String>,
    pub until: Option<i64>,
    pub joining: Option<(String, String)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Cmd {
    Turn { on: bool },
    Offer,
    Withdraw,
    Allow { digits: String },
    Deny,
    Look,
    Rename { id: String, name: String },
    WhileLocked { id: String, on: bool },
    Remove { id: String },
}

enum Note {
    Joining(Joining),
    Opened(Line),
    Asked(Line, Value),
    Closed(Line),
    Changed,
}

type Known = Arc<Mutex<Vec<Phone>>>;

struct Front {
    known: Known,
    notes: async_channel::Sender<Note>,
}

impl Front {
    fn note(&self, note: Note) {
        let _ = self.notes.send_blocking(note);
    }
}

fn held<T>(it: &Mutex<T>) -> MutexGuard<'_, T> {
    it.lock().unwrap_or_else(|e| e.into_inner())
}

impl Desk for Front {
    fn device(&self, key: &Key) -> Option<String> {
        let key = key_text(key);
        held(&self.known)
            .iter()
            .find(|phone| phone.public_key == key)
            .map(|phone| phone.id.clone())
    }

    fn joining(&self, joining: Joining) {
        self.note(Note::Joining(joining));
    }

    fn opened(&self, line: &Line) {
        self.note(Note::Opened(line.clone()));
    }

    fn asked(&self, line: &Line, ask: Value) {
        self.note(Note::Asked(line.clone(), ask));
    }

    fn closed(&self, line: &Line) {
        self.note(Note::Closed(line.clone()));
    }

    fn changed(&self) {
        self.note(Note::Changed);
    }
}

pub struct Remote {
    db: Entity<Db>,
    pub door: Door,
    child: bool,
    find: Find,
    known: Known,
    host: Option<Host>,
    turn: u64,
    join: Option<Joining>,
    offered: u64,
    shown: Option<Key>,
    lines: HashMap<u64, Line>,
    refused: HashSet<u64>,
    screens: HashMap<(u64, u64), Screen>,
    jobs: tool::Jobs,
    told: Option<Vec<Value>>,
    telling: bool,
    locked: bool,
    launch: u64,
    notes: async_channel::Sender<Note>,
}

struct SharedRemote(Entity<Remote>);

impl Global for SharedRemote {}

pub struct Reach(pub Find);

impl Global for Reach {}

pub fn init(cx: &mut App) {
    let child = crate::ipc::is_child(cx);
    let remote = cx.new(|cx| Remote::new(child, cx));
    if child {
        crate::ipc::hold(KEY, &remote, cx);
    } else {
        crate::ipc::share(KEY, &remote, cx);
    }
    cx.set_global(SharedRemote(remote));
}

pub fn shared(cx: &App) -> Entity<Remote> {
    cx.global::<SharedRemote>().0.clone()
}

pub fn start_at_launch(cx: &mut App) {
    shared(cx).update(cx, |remote, cx| {
        let on = remote.db.read(cx).store.setting(ON);
        match on {
            Ok(on) if on.as_deref() == Some("1") => remote.open(cx),
            Ok(_) => {}
            Err(e) => remote.fail(format!("スマホの接続の設定を読めませんでした: {e}"), cx),
        }
    });
}

pub fn stop(cx: &mut App) {
    if let Some(remote) = cx.try_global::<SharedRemote>() {
        remote.0.clone().update(cx, |remote, cx| remote.shut(cx));
    }
}

impl Remote {
    fn new(child: bool, cx: &mut Context<Self>) -> Self {
        let db = db::shared(cx);
        let find: Find = match cx.try_global::<Reach>() {
            Some(reach) => reach.0.clone(),
            None => Arc::new(malakt_mobile::link::addresses),
        };
        let (notes, heard) = async_channel::unbounded();
        let mut this = Self {
            db: db.clone(),
            door: Door::default(),
            child,
            find,
            known: Known::default(),
            host: None,
            turn: 0,
            join: None,
            offered: 0,
            shown: None,
            lines: HashMap::new(),
            refused: HashSet::new(),
            screens: HashMap::new(),
            jobs: Default::default(),
            told: None,
            telling: false,
            locked: db::locked(cx),
            launch: launch(),
            notes,
        };
        if child {
            return this;
        }
        this.reload(cx);
        cx.observe(&db, |this, _, cx| {
            this.reload(cx);
            this.lock_changed(cx);
        })
        .detach();
        cx.observe(&term::shared(cx), |this, _, cx| this.tell_later(cx))
            .detach();
        cx.spawn(async move |this, cx| {
            while let Ok(note) = heard.recv().await {
                if this.update(cx, |this, cx| this.hear(note, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        this
    }

    fn asks_owner(&self, cx: &mut Context<Self>, cmd: impl FnOnce() -> Cmd) -> bool {
        if self.child && !crate::ipc::call(KEY, &cmd(), cx) {
            eprintln!("スマホの接続の操作を、アプリに送れませんでした");
        }
        self.child
    }

    fn fail(&mut self, text: String, cx: &mut Context<Self>) {
        self.door.error = Some(text);
        cx.notify();
    }

    pub fn phones(&self, cx: &App) -> Vec<Phone> {
        self.db.read(cx).store.phones().unwrap_or_default()
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let phones = match self.db.read(cx).store.phones() {
            Ok(phones) => phones,
            Err(e) => {
                self.fail(format!("登録したスマホを読めませんでした: {e}"), cx);
                return;
            }
        };
        let gone: Vec<String> = held(&self.known)
            .iter()
            .filter(|old| !phones.iter().any(|new| new.id == old.id))
            .map(|old| old.id.clone())
            .collect();
        *held(&self.known) = phones;
        for id in gone {
            self.jobs.forget_device(&id);
            if let Some(host) = &self.host {
                host.cut(&id);
            }
        }
    }

    fn write(
        &mut self,
        what: &str,
        change: impl FnOnce(&mut malakt_core::Store) -> malakt_core::Result<()>,
        cx: &mut Context<Self>,
    ) -> bool {
        let written = self.db.update(cx, |db, cx| {
            let written = change(&mut db.store);
            cx.notify();
            written
        });
        self.reload(cx);
        match written {
            Ok(()) => {
                self.door.error = None;
                cx.notify();
                true
            }
            Err(e) => {
                self.fail(format!("{what}ませんでした: {e}"), cx);
                false
            }
        }
    }

    pub fn turn(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.asks_owner(cx, || Cmd::Turn { on }) {
            return;
        }
        let value = on.then_some("1");
        if !self.write("設定を保存でき", |s| s.set_setting(ON, value), cx) {
            return;
        }
        if on {
            self.open(cx);
        } else {
            self.shut(cx);
        }
    }

    fn slot(&mut self, cx: &mut Context<Self>) -> malakt_core::Result<String> {
        self.db.update(cx, |db, _| {
            if let Some(slot) = db.store.setting(SLOT)? {
                return Ok(slot);
            }
            let slot = malakt_core::new_id();
            db.store.set_setting(SLOT, Some(&slot))?;
            Ok(slot)
        })
    }

    fn open(&mut self, cx: &mut Context<Self>) {
        self.door.on = true;
        if self.host.is_some() || self.door.busy {
            cx.notify();
            return;
        }
        let kept = self.slot(cx).and_then(|slot| {
            let store = &self.db.read(cx).store;
            let port = store.setting(PORT)?;
            let port = port.and_then(|port| port.parse::<u16>().ok());
            Ok((slot, port, !store.phones()?.is_empty()))
        });
        let (slot, port, fixed) = match kept {
            Ok(kept) => kept,
            Err(e) => {
                self.fail(format!("スマホの接続の設定を読めませんでした: {e}"), cx);
                return;
            }
        };
        self.door.busy = true;
        self.door.error = None;
        self.turn += 1;
        let turn = self.turn;
        let keys = crate::ai::shared(cx).read(cx).key_store();
        let desk = Arc::new(Front {
            known: self.known.clone(),
            notes: self.notes.clone(),
        });
        let find = self.find.clone();
        term::shared(cx).update(cx, |terms, cx| terms.load_profiles(cx));
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let opened = open_host(&*keys, &slot, (port, fixed), &find, desk);
            let _ = tx.send_blocking(opened);
        });
        cx.spawn(async move |this, cx| {
            let Ok(opened) = rx.recv().await else {
                return;
            };
            let _ = this.update(cx, |this, cx| this.opened(turn, opened, cx));
        })
        .detach();
        cx.notify();
    }

    fn opened(&mut self, turn: u64, opened: Result<Host, String>, cx: &mut Context<Self>) {
        if turn != self.turn {
            return;
        }
        self.door.busy = false;
        match opened {
            Ok(host) => {
                let port = host.port().to_string();
                let kept = self.db.read(cx).store.setting(PORT);
                if kept.ok().flatten().as_deref() != Some(port.as_str()) {
                    self.write("ポートを保存でき", |s| s.set_setting(PORT, Some(&port)), cx);
                }
                self.host = Some(host);
                self.look_again(cx);
            }
            Err(e) => self.fail(e, cx),
        }
        cx.notify();
    }

    fn shut(&mut self, cx: &mut Context<Self>) {
        self.turn += 1;
        self.deny_join();
        self.screens.clear();
        self.jobs.stop_all();
        self.lines.clear();
        self.refused.clear();
        self.host = None;
        self.shown = None;
        self.door = Door::default();
        cx.notify();
    }

    fn look_again(&mut self, cx: &mut Context<Self>) {
        let Some(host) = &self.host else {
            return;
        };
        let mut online = host.online();
        online.sort_unstable();
        online.dedup();
        self.door.online = online;
        self.door.addresses = host.addresses().iter().map(ToString::to_string).collect();
        self.door.port = Some(host.port());
        self.door.blocked = host.trouble();
        if self
            .join
            .as_ref()
            .is_some_and(|join| join.gone.load(Ordering::SeqCst))
        {
            self.deny_join();
        }
        cx.notify();
    }

    pub fn look(&mut self, cx: &mut Context<Self>) {
        if self.asks_owner(cx, || Cmd::Look) {
            return;
        }
        if let Some(host) = &self.host {
            host.look();
        }
    }

    pub fn offer(&mut self, cx: &mut Context<Self>) {
        if self.asks_owner(cx, || Cmd::Offer) {
            return;
        }
        self.deny_join();
        let Some(host) = &self.host else {
            return;
        };
        match host.offer() {
            Ok(code) => {
                self.shown = Some(code.once);
                self.door.code = Some(code.text());
                self.door.until = Some(malakt_core::now_ms() + OFFER.as_millis() as i64);
                self.door.error = None;
                self.offered += 1;
                let offered = self.offered;
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(OFFER).await;
                    let _ = this.update(cx, |this, cx| {
                        if this.offered == offered && this.drop_code() {
                            cx.notify();
                        }
                    });
                })
                .detach();
                cx.notify();
            }
            Err(e) => self.fail(e.to_string(), cx),
        }
    }

    pub fn withdraw(&mut self, cx: &mut Context<Self>) {
        if self.asks_owner(cx, || Cmd::Withdraw) {
            return;
        }
        if let Some(host) = &self.host {
            host.withdraw();
        }
        self.deny_join();
        self.drop_code();
        cx.notify();
    }

    fn drop_code(&mut self) -> bool {
        self.shown = None;
        self.door.until = None;
        self.door.code.take().is_some()
    }

    fn deny_join(&mut self) {
        self.door.joining = None;
        if let Some(join) = self.join.take() {
            let _ = join.answer.try_send(None);
        }
    }

    pub fn deny(&mut self, cx: &mut Context<Self>) {
        if self.asks_owner(cx, || Cmd::Deny) {
            return;
        }
        self.deny_join();
        cx.notify();
    }

    pub fn allow(&mut self, digits: &str, cx: &mut Context<Self>) {
        if self.asks_owner(cx, || Cmd::Allow {
            digits: digits.to_owned(),
        }) {
            return;
        }
        if db::locked(cx) {
            return;
        }
        let Some(join) = self.join.take_if(|join| join.digits == digits) else {
            return;
        };
        self.door.joining = None;
        let (name, key) = (join.name.clone(), key_text(&join.key));
        let mut id = None;
        self.write(
            "スマホを登録でき",
            |s| {
                id = Some(s.add_phone(&name, &key)?.id);
                Ok(())
            },
            cx,
        );
        let _ = join.answer.try_send(id);
        cx.notify();
    }

    pub fn rename(&mut self, id: &str, name: &str, cx: &mut Context<Self>) {
        if self.asks_owner(cx, || Cmd::Rename {
            id: id.to_owned(),
            name: name.to_owned(),
        }) {
            return;
        }
        self.write("名前を保存でき", |s| s.rename_phone(id, name), cx);
    }

    pub fn while_locked(&mut self, id: &str, on: bool, cx: &mut Context<Self>) {
        if self.asks_owner(cx, || Cmd::WhileLocked {
            id: id.to_owned(),
            on,
        }) {
            return;
        }
        self.write("設定を保存でき", |s| s.set_phone_while_locked(id, on), cx);
    }

    pub fn remove(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.asks_owner(cx, || Cmd::Remove { id: id.to_owned() }) {
            return;
        }
        self.write("スマホの登録を取り消せ", |s| s.remove_phone(id), cx);
    }

    fn may(&self, line: &Line) -> bool {
        held(&self.known)
            .iter()
            .find(|phone| phone.id == line.device)
            .is_some_and(|phone| !self.locked || phone.while_locked)
    }

    fn refuse_jobs(&mut self) {
        let open: HashSet<String> = held(&self.known)
            .iter()
            .filter(|phone| !self.locked || phone.while_locked)
            .map(|phone| phone.id.clone())
            .collect();
        self.jobs.refuse(|device| !open.contains(device), LOCKED);
    }

    fn lock_changed(&mut self, cx: &mut Context<Self>) {
        let was = std::mem::replace(&mut self.locked, db::locked(cx));
        if self.locked && !was {
            self.withdraw(cx);
        }
        self.refuse_jobs();
        let refused: HashSet<u64> = self
            .lines
            .values()
            .filter(|line| !self.may(line))
            .map(|line| line.id)
            .collect();
        if refused == self.refused {
            return;
        }
        self.screens.retain(|(line, _), _| !refused.contains(line));
        let rows = self.rows(cx);
        for (id, line) in &self.lines {
            match (self.refused.contains(id), refused.contains(id)) {
                (false, true) => line.say(&json!({"event": "locked", "locked": true})),
                (true, false) => {
                    line.say(&json!({"event": "terminals", "terminals": rows}));
                    line.say(&json!({"event": "locked", "locked": false}));
                }
                _ => {}
            }
        }
        self.refused = refused;
        self.told = None;
    }

    fn hear(&mut self, note: Note, cx: &mut Context<Self>) {
        match note {
            Note::Joining(join) if self.shown != Some(join.once) => {
                let _ = join.answer.try_send(None);
            }
            Note::Joining(join) => {
                self.drop_code();
                self.door.joining = Some((join.name.clone(), join.digits.clone()));
                self.join = Some(join);
                cx.notify();
            }
            Note::Opened(line) => {
                let device = line.device.clone();
                if !self.may(&line) {
                    self.refused.insert(line.id);
                }
                self.lines.insert(line.id, line);
                self.write(
                    "使った日時を保存でき",
                    |s| s.phone_used(&device, malakt_core::now_ms()),
                    cx,
                );
                self.look_again(cx);
            }
            Note::Closed(line) => {
                self.lines.remove(&line.id);
                self.refused.remove(&line.id);
                self.screens.retain(|(at, _), _| *at != line.id);
                self.look_again(cx);
            }
            Note::Changed => self.look_again(cx),
            Note::Asked(line, ask) => self.asked(line, ask, cx),
        }
    }

    fn asked(&mut self, line: Line, ask: Value, cx: &mut Context<Self>) {
        if !self.lines.contains_key(&line.id) {
            return;
        }
        let what = ask["do"].as_str().unwrap_or_default();
        match what {
            "hello" => {
                self.jobs.met(&line.device, ask["app"].as_str());
                let answer = self.hello(&line, cx);
                line.answer(&ask, Ok(answer));
            }
            "stop" => {
                self.stop_tool(&line, &ask);
                line.answer(&ask, Ok(Value::Null));
            }
            "took" => {
                self.took(&line, &ask);
                line.answer(&ask, Ok(Value::Null));
            }
            "tool" if ask["again"] == true => self.tool(&line, ask, cx),
            _ if !self.may(&line) => line.answer(&ask, Err(LOCKED.into())),
            "tool" => self.tool(&line, ask, cx),
            _ => {
                let answer = self.terminal(&line, what, &ask, cx);
                line.answer(&ask, answer);
            }
        }
    }

    fn rows(&self, cx: &App) -> Vec<Value> {
        let mut rows = term::shared(cx).read(cx).phone_rows();
        for row in &mut rows {
            row["id"] = json!(self.launch | row["id"].as_u64().unwrap_or_default());
        }
        rows
    }

    fn hello(&mut self, line: &Line, cx: &mut Context<Self>) -> Value {
        let terms = term::shared(cx);
        let mut answer = terms.read(cx).phone_shells();
        let locked = !self.may(line);
        answer["locked"] = json!(locked);
        answer["name"] = json!(pc_name());
        if !locked {
            answer["terminals"] = json!(self.rows(cx));
        }
        self.told = None;
        answer
    }

    fn terminal(
        &mut self,
        line: &Line,
        what: &str,
        ask: &Value,
        cx: &mut Context<Self>,
    ) -> Result<Value, String> {
        let terms = term::shared(cx);
        let size = || {
            let side = |key: &str, most: u64| ask[key].as_u64().map(|n| n.min(most) as usize);
            side("cols", 500).zip(side("rows", 300))
        };
        if what == "open" {
            let dir = ask["dir"].as_str().map(str::trim).unwrap_or_default();
            let dir = (!dir.is_empty()).then(|| malakt_ai::tools::expand_dir(dir));
            if let Some(dir) = dir.as_ref().filter(|dir| !dir.is_dir()) {
                return Err(format!("フォルダー {} が見つかりません", dir.display()));
            }
            let shell = ask["shell"].as_str();
            let id = terms.update(cx, |terms, cx| {
                terms.open_for_phone(shell, dir, size().unwrap_or((80, 24)), cx)
            })?;
            return Ok(json!({ "terminal": self.launch | id }));
        }
        let asked = ask["terminal"].as_u64().ok_or("terminal が必要です")?;
        let id = asked ^ self.launch;
        let at = (line.id, id);
        if what == "leave" {
            self.screens.remove(&at);
            return Ok(Value::Null);
        }
        if id > u64::from(u32::MAX) {
            return Err(CLOSED.into());
        }
        let (run, terminal) = terms.read(cx).phone_terminal(id)?;
        let text = ask["text"].as_str().unwrap_or_default();
        match what {
            "view" => {
                if let Some(size) = size() {
                    terms.read(cx).fit_phone(id, size, cx);
                }
                let watch = crate::ipc::reserve_child_id(cx);
                let mut screen = Screen::start(line.clone(), asked, run, &terminal, watch);
                screen.size = size();
                self.screens.insert(at, screen);
            }
            "fit" => {
                if let Some(size) = size() {
                    terms.read(cx).fit_phone(id, size, cx);
                    if let Some(screen) = self.screens.get_mut(&at) {
                        screen.size = Some(size);
                    }
                }
            }
            "type" => {
                self.bottom(at);
                term::phone::type_text(&terminal, text);
            }
            "paste" => {
                self.bottom(at);
                terminal.paste(text);
            }
            "press" => {
                self.bottom(at);
                let keys: Vec<String> = ask["keys"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|key| key.as_str().map(str::to_owned))
                    .collect();
                term::phone::press_all(&terminal, &keys)?;
            }
            "scroll" => {
                if let Some(screen) = self.screens.get(&at) {
                    screen.scroll_to(ask["line"].as_u64().map(|line| line as usize));
                }
            }
            "restart" => {
                terms.update(cx, |terms, cx| terms.restart(id, cx));
                self.follow_runs(cx);
            }
            "end" => {
                self.screens.retain(|(_, terminal), _| *terminal != id);
                drop(terminal);
                terms.update(cx, |terms, cx| terms.end(id, cx));
            }
            _ => return Err("この操作は PC にありません".into()),
        }
        Ok(Value::Null)
    }

    fn bottom(&self, at: (u64, u64)) {
        if let Some(screen) = self.screens.get(&at) {
            screen.scroll_to(None);
        }
    }

    fn follow_runs(&mut self, cx: &mut Context<Self>) {
        let terms = term::shared(cx);
        let stale: Vec<(u64, u64)> = self
            .screens
            .iter()
            .filter(|((_, id), screen)| {
                terms.read(cx).phone_terminal(*id).map(|(run, _)| run) != Ok(screen.run)
            })
            .map(|(at, _)| *at)
            .collect();
        for at in stale {
            let size = self.screens.remove(&at).and_then(|screen| screen.size);
            let Some(line) = self.lines.get(&at.0).cloned() else {
                continue;
            };
            if let Ok((run, terminal)) = terms.read(cx).phone_terminal(at.1) {
                if let Some(size) = size {
                    terms.read(cx).fit_phone(at.1, size, cx);
                }
                let watch = crate::ipc::reserve_child_id(cx);
                let mut screen = Screen::start(line, self.launch | at.1, run, &terminal, watch);
                screen.size = size;
                self.screens.insert(at, screen);
            }
        }
    }

    fn tell_later(&mut self, cx: &mut Context<Self>) {
        if self.lines.is_empty() || self.telling {
            return;
        }
        self.telling = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TELL).await;
            let _ = this.update(cx, |this, cx| {
                this.telling = false;
                this.tell(cx);
            });
        })
        .detach();
    }

    fn tell(&mut self, cx: &mut Context<Self>) {
        self.follow_runs(cx);
        let rows = self.rows(cx);
        if self.told.as_ref() == Some(&rows) {
            return;
        }
        for line in self.lines.values().filter(|line| self.may(line)) {
            line.say(&json!({"event": "terminals", "terminals": rows}));
        }
        self.told = Some(rows);
    }
}

fn launch() -> u64 {
    ((RandomState::new().build_hasher().finish() & 0xf_ffff) | 1) << 32
}

fn pc_name() -> String {
    let name = gethostname::gethostname().to_string_lossy().into_owned();
    match name.strip_suffix(".local") {
        Some(short) if !short.is_empty() => short.to_owned(),
        _ if name.is_empty() => "PC".to_owned(),
        _ => name,
    }
}

fn open_host(
    store: &dyn malakt_ai::keys::KeyStore,
    slot: &str,
    (port, fixed): (Option<u16>, bool),
    find: &Find,
    desk: Arc<Front>,
) -> Result<Host, String> {
    let entry = format!("phone-link-{slot}");
    let keys = match store.read(&entry, SECRET_WHAT)? {
        Some(text) => Keys::parse(&text).map_err(|e| e.to_string())?,
        None => {
            let keys = Keys::generate().map_err(|e| e.to_string())?;
            store.write(&entry, SECRET_WHAT, &keys.text())?;
            keys
        }
    };
    let port = port
        .filter(|_| fixed)
        .or_else(|| free_port(port.unwrap_or_else(|| port_for(slot)), || find()))
        .ok_or("スマホの接続に使えるポートがありません")?;
    let find = find.clone();
    Host::start(
        Config {
            keys,
            name: pc_name(),
            port,
        },
        move || find(),
        desk,
    )
    .map_err(|e| format!("スマホの接続を始められませんでした: {e}"))
}

impl crate::ipc::Shared for Remote {
    type Cmd = Cmd;

    fn shown(&self, _only: Option<&HashSet<String>>, _cx: &App) -> Map<String, Value> {
        let mut fields = Map::new();
        if let Ok(door) = serde_json::to_value(&self.door) {
            fields.insert("door".into(), door);
        }
        fields
    }

    fn take(&mut self, fields: Map<String, Value>, cx: &mut Context<Self>) {
        if let Some(door) = crate::ipc::field::<Door>(&fields, "door") {
            if self.door != door {
                self.door = door;
                cx.notify();
            }
        }
    }

    fn run(&mut self, cmd: Cmd, cx: &mut Context<Self>) {
        match cmd {
            Cmd::Turn { on } => self.turn(on, cx),
            Cmd::Offer => self.offer(cx),
            Cmd::Withdraw => self.withdraw(cx),
            Cmd::Allow { digits } => self.allow(&digits, cx),
            Cmd::Deny => self.deny(cx),
            Cmd::Look => self.look(cx),
            Cmd::Rename { id, name } => self.rename(&id, &name, cx),
            Cmd::WhileLocked { id, on } => self.while_locked(&id, on, cx),
            Cmd::Remove { id } => self.remove(&id, cx),
        }
    }
}
