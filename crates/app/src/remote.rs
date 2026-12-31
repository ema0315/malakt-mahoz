mod agent;
mod autos;
mod cookies;
pub mod feed;
mod hand;
mod live;
mod mind;
mod near;
mod own;
mod screen;
mod shelf;
mod switches;
mod talk;
mod ties;
mod tool;

use malakt_words::{mark, say, tell};
use std::collections::{HashMap, HashSet};
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use gpui_kit::*;
use malakt_core::phones::{Phone, OUTSIDE};
use malakt_link::host::{free_port, port_for, Config, Desk, Host, Joining, Line, OFFER};
use malakt_link::knock::knock;
use malakt_link::{key_text, tailnet, Key, Keys, PC_NEEDS_LOCK};
use malakt_screens::serve::{self, Serve};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::db::{self, Db};
use crate::term;
use screen::Screen;

pub use hand::{Giving, Handing, Rings};
pub use near::{Near, Peers};

pub const KEY: &str = "remote";
const PORT: &str = "phones.port";
const SLOT: &str = "phones.key";
const SECRET_WHAT: &str = mark!("スマホの接続の鍵");
const VIEW_ONLY: &str = mark!("このスマホは閲覧のみです");
const PHONE_LOCK: &str = mark!("スマホのアプリのロックをオンにする必要があります");
const NOT_RESUMED: &str = mark!("ターミナルを開けませんでした");
const NOT_OUTSIDE: &str = mark!("PC の「Tailscale で接続」がオフです");
pub(crate) const CLOSED: &str = mark!("このターミナルは閉じられました");
pub(crate) const TAB_CLOSED: &str = mark!("このタブは閉じられました");
pub(crate) const NOT_A_PAGE: &str = mark!("この URL は開けません");
pub(crate) const LOCKED: &str = mark!("PC がロックされています");
const TELL: Duration = Duration::from_millis(200);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    ViewOnly,
    Closed,
    NotAPage,
    Locked,
    Stopped,
    Ended,
    UsersTerminal,
    NoSuchTool,
    Lost,
}

impl Refusal {
    pub fn headline(self) -> &'static str {
        match self {
            Self::ViewOnly => tell(VIEW_ONLY),
            Self::Closed => tell(CLOSED),
            Self::NotAPage => tell(NOT_A_PAGE),
            Self::Locked => tell(LOCKED),
            Self::Stopped => tell(tool::STOPPED),
            Self::Ended => tell(tool::ENDED),
            Self::UsersTerminal => tool::NOT_YOURS,
            Self::NoSuchTool => tool::no_such_tool(),
            Self::Lost => tell(tool::LOST),
        }
    }

    pub fn shows(self, error: &str) -> bool {
        error.starts_with(self.headline())
    }
}

pub type Find = Arc<dyn Fn(bool) -> Vec<IpAddr> + Send + Sync>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Door {
    pub on: bool,
    pub outside: bool,
    pub needs_lock: bool,
    pub busy: bool,
    pub error: Option<String>,
    pub blocked: Option<String>,
    pub addresses: Vec<String>,
    pub port: Option<u16>,
    pub online: Vec<String>,
    pub code: Option<String>,
    pub until: Option<i64>,
    pub edit: bool,
    pub typed: Option<String>,
    pub joining: Option<(String, u64)>,
    pub near: Vec<Near>,
    pub asking: Option<String>,
    pub handing: Option<Handing>,
    pub giving: Option<Giving>,
    pub feed: Option<feed::Shown>,
}

impl Default for Door {
    fn default() -> Self {
        Self {
            on: false,
            outside: false,
            needs_lock: false,
            busy: false,
            error: None,
            blocked: None,
            addresses: Vec::new(),
            port: None,
            online: Vec::new(),
            code: None,
            typed: None,
            until: None,
            edit: true,
            joining: None,
            near: Vec::new(),
            asking: None,
            handing: None,
            giving: None,
            feed: None,
        }
    }
}

impl Door {
    pub fn on_lan(&self) -> bool {
        let near = |at: &String| at.parse().is_ok_and(|ip| !tailnet(ip));
        self.addresses.iter().any(near)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Cmd {
    Watch { on: bool },
    Outside { on: bool },
    Offer,
    Withdraw,
    Edit { on: bool },
    Allow { asked: u64 },
    Deny,
    Look,
    Nearby,
    Ask { id: String },
    CanEdit { id: String, on: bool },
    Remove { id: String },
    Take { asked: u64 },
    Refuse,
    Give { id: String },
    StopGiving,
    Feed,
}

enum Note {
    Joining(Joining),
    Opened(Line),
    Asked(Line, Value),
    Closed(Line),
    Changed,
    Wrote,
    Shelved,
    Near(Result<Vec<Near>, String>),
    Answered(Key, Result<Option<bool>, String>),
}

#[derive(Clone)]
pub struct Inbox(async_channel::Sender<Note>);

impl Inbox {
    pub fn opened(&self, line: &Line) {
        let _ = self.0.send_blocking(Note::Opened(line.clone()));
    }

    pub fn asked(&self, line: &Line, ask: Value) {
        let _ = self.0.send_blocking(Note::Asked(line.clone(), ask));
    }

    pub fn closed(&self, line: &Line) {
        let _ = self.0.send_blocking(Note::Closed(line.clone()));
    }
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
    join: Option<(u64, Joining)>,
    offered: u64,
    shown: Option<Key>,
    invited: Option<(Key, Arc<AtomicBool>)>,
    lines: HashMap<u64, Line>,
    met: HashSet<u64>,
    wide: Arc<AtomicBool>,
    offers: bool,
    watched: bool,
    screens: HashMap<(u64, u64), Screen>,
    jobs: tool::Jobs,
    hand: hand::Hand,
    feed: feed::Feed,
    desks: HashMap<String, Serve>,
    program: ties::Program,
    talks: Vec<talk::Talking>,
    pieces: HashMap<(u64, String), String>,
    version: (i64, u64),
    profile: Value,
    ties: Value,
    autos: Value,
    runs: Vec<String>,
    told: Option<(Vec<Value>, Value)>,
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

impl Remote {
    pub(crate) fn moving(&self) -> bool {
        self.door.handing.is_some() || self.door.giving.is_some()
    }
}

pub fn shared(cx: &App) -> Entity<Remote> {
    cx.global::<SharedRemote>().0.clone()
}

pub fn start_at_launch(cx: &mut App) {
    shared(cx).update(cx, |remote, cx| {
        match remote.db.read(cx).store.setting(OUTSIDE) {
            Ok(outside) => {
                remote.door.outside = outside.is_some();
                remote.wide.store(outside.is_some(), Ordering::SeqCst);
            }
            Err(e) => remote.fail(say!("デバイス間同期の設定を読めませんでした: {e}", e), cx),
        }
        remote.follow_phones(cx);
    });
}

pub fn stop(cx: &mut App) {
    if let Some(remote) = cx.try_global::<SharedRemote>() {
        remote.0.clone().update(cx, |remote, cx| {
            remote.jobs.stop_all();
            remote.shut(cx);
        });
    }
}

pub(crate) fn profile_changed(cx: &mut App) {
    if let Some(remote) = cx.try_global::<SharedRemote>() {
        let remote = remote.0.clone();
        cx.defer(move |cx| remote.update(cx, |remote, cx| remote.changed(cx)));
    }
}

fn tied(cx: &App) -> Value {
    json!(crate::caldav::shared(cx).read(cx).states())
}

impl Remote {
    fn new(child: bool, cx: &mut Context<Self>) -> Self {
        let db = db::shared(cx);
        let find: Find = match cx.try_global::<Reach>() {
            Some(reach) => reach.0.clone(),
            None => Arc::new(malakt_link::addresses),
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
            invited: None,
            lines: HashMap::new(),
            met: HashSet::new(),
            wide: Arc::default(),
            offers: false,
            watched: false,
            screens: HashMap::new(),
            jobs: Default::default(),
            hand: Default::default(),
            feed: Default::default(),
            desks: HashMap::new(),
            program: ties::Program::default(),
            talks: Vec::new(),
            pieces: HashMap::new(),
            version: (0, 0),
            profile: Value::Null,
            ties: Value::Null,
            autos: Value::Null,
            runs: Vec::new(),
            told: None,
            telling: false,
            locked: db::locked(cx),
            launch: crate::term::launch_stamp(cx),
            notes,
        };
        if child {
            return this;
        }
        this.reload(cx);
        this.lend(false, cx);
        this.follow_feed(cx);
        cx.observe(&db, |this, _, cx| {
            this.reload(cx);
            this.follow_feed(cx);
            this.lock_changed(cx);
            this.changed(cx);
            this.follow_autos(cx);
        })
        .detach();
        cx.observe(&term::shared(cx), |this, _, cx| this.tell_later(cx))
            .detach();
        cx.observe(&crate::caldav::shared(cx), |this, _, cx| {
            let ties = tied(cx);
            if this.ties != ties {
                this.tell_all(&json!({"event": "ties", "ties": ties}));
                this.ties = ties;
            }
        })
        .detach();
        cx.observe(&crate::ai::shared(cx), |this, _, cx| {
            this.follow_autos(cx);
            this.follow_running(cx);
        })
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
            eprintln!("{}", say!("スマホの接続の操作を、アプリに送れませんでした"));
        }
        self.child
    }

    fn fail(&mut self, text: String, cx: &mut Context<Self>) {
        self.door.error = Some(text);
        cx.notify();
    }

    pub fn inbox(&self) -> Inbox {
        Inbox(self.notes.clone())
    }

    pub fn has_outside(&self) -> bool {
        (self.find)(true).into_iter().any(tailnet)
    }

    pub fn phones(&self, cx: &App) -> Vec<Phone> {
        self.db.read(cx).store.phones().unwrap_or_default()
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let phones = match self.db.read(cx).store.phones() {
            Ok(phones) => phones,
            Err(e) => {
                self.fail(say!("登録したスマホを読めませんでした: {e}", e), cx);
                return;
            }
        };
        let gone: Vec<String> = held(&self.known)
            .iter()
            .filter(|old| !phones.iter().any(|new| new.id == old.id))
            .map(|old| old.id.clone())
            .collect();
        let access: Vec<(String, bool)> = held(&self.known)
            .iter()
            .filter_map(|old| {
                let new = phones.iter().find(|new| new.id == old.id)?;
                (new.can_edit != old.can_edit).then(|| (new.id.clone(), new.can_edit))
            })
            .collect();
        *held(&self.known) = phones;
        self.follow_outside(cx);
        for (id, edit) in access {
            self.access_changed(&id, edit);
            self.tell_later(cx);
        }
        for id in gone {
            self.jobs.forget_device(&id);
            self.desks.remove(&id);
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
                self.fail(format!("{what}: {e}"), cx);
                false
            }
        }
    }

    pub fn watch(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.asks_owner(cx, || Cmd::Watch { on }) {
            return;
        }
        self.watched = on;
        self.follow_phones(cx);
    }

    fn follow_phones(&mut self, cx: &mut Context<Self>) {
        let wanted = self.watched || !held(&self.known).is_empty();
        if wanted == self.door.on {
            return;
        }
        if wanted {
            self.open(cx);
        } else {
            self.shut(cx);
        }
    }

    pub fn set_outside(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.asks_owner(cx, || Cmd::Outside { on }) {
            return;
        }
        if db::locked(cx) {
            return;
        }
        let value = on.then_some("1");
        self.write(
            say!("設定を保存できませんでした"),
            |s| s.set_setting(OUTSIDE, value),
            cx,
        );
    }

    fn follow_outside(&mut self, cx: &mut Context<Self>) {
        let outside = match self.db.read(cx).store.setting(OUTSIDE) {
            Ok(outside) => outside.is_some(),
            Err(e) => return self.fail(say!("デバイス間同期の設定を読めませんでした: {e}", e), cx),
        };
        if self.child || outside == self.door.outside {
            return;
        }
        self.door.outside = outside;
        self.wide.store(outside, Ordering::SeqCst);
        for line in self.lines.values().filter(|line| !self.reaches(line)) {
            line.close();
        }
        if let Some(host) = &self.host {
            host.look();
        }
        self.call_off();
        self.nearby(cx);
    }

    pub fn nearby(&mut self, cx: &mut Context<Self>) {
        if self.asks_owner(cx, || Cmd::Nearby) {
            return;
        }
        if !self.door.outside || db::locked(cx) {
            self.door.near.clear();
            cx.notify();
            return;
        }
        let status = cx.try_global::<Peers>().map(|peers| peers.0.clone());
        let notes = self.notes.clone();
        std::thread::spawn(move || {
            let status = status.map_or_else(near::status, |status| status());
            let _ = notes.send_blocking(Note::Near(status.map(|s| near::own_phones(&s))));
        });
    }

    pub fn ask(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.asks_owner(cx, || Cmd::Ask { id: id.to_owned() }) {
            return;
        }
        if db::locked(cx) || !self.door.outside || self.door.needs_lock {
            return;
        }
        let near = self.door.near.iter().find(|near| near.id == id).cloned();
        let Some((near, host)) = near.zip(self.host.as_ref()) else {
            return;
        };
        let code = match host.invite() {
            Ok(code) => code,
            Err(e) => return self.fail(e.to_string(), cx),
        };
        self.offers = false;
        self.deny_join();
        self.drop_code();
        let gone = Arc::new(AtomicBool::new(false));
        self.invited = Some((code.once, gone.clone()));
        self.door.asking = Some(near.name);
        self.door.error = None;
        let notes = self.notes.clone();
        std::thread::spawn(move || {
            let answer = knock(&near.addresses, &code, &gone).map_err(|e| e.to_string());
            let _ = notes.send_blocking(Note::Answered(code.once, answer));
        });
        cx.notify();
    }

    fn call_off(&mut self) {
        self.door.asking = None;
        if let Some((_, gone)) = self.invited.take() {
            gone.store(true, Ordering::SeqCst);
        }
    }

    fn answered(
        &mut self,
        once: Key,
        answer: Result<Option<bool>, String>,
        cx: &mut Context<Self>,
    ) {
        if self.invited.as_ref().is_none_or(|(at, _)| *at != once) || answer == Ok(Some(true)) {
            return;
        }
        self.call_off();
        if let Some(host) = &self.host {
            host.withdraw();
        }
        self.fail(
            match answer {
                Err(why) => why,
                Ok(Some(_)) => say!("相手の端末で「いいえ」が選ばれました").into(),
                Ok(None) => say!("相手の端末から返事がありませんでした").into(),
            },
            cx,
        );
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
        self.door.needs_lock = !db::lock_enabled(cx);
        if self.door.needs_lock && held(&self.known).is_empty() {
            cx.notify();
            return;
        }
        if self.host.is_some() || self.door.busy {
            self.look_again(cx);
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
                self.fail(say!("スマホの接続の設定を読めませんでした: {e}", e), cx);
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
        let (find, wide) = (self.find.clone(), self.wide.clone());
        let find = move || find(wide.load(Ordering::SeqCst));
        term::shared(cx).update(cx, |terms, cx| terms.load_profiles(cx));
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let opened = open_host(&*keys, &slot, (port, fixed), find, desk);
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
                    self.write(
                        say!("ポートを保存できませんでした"),
                        |s| s.set_setting(PORT, Some(&port)),
                        cx,
                    );
                }
                self.host = Some(host);
                self.look_again(cx);
            }
            Err(e) => self.fail(e, cx),
        }
        cx.notify();
    }

    fn shut(&mut self, cx: &mut Context<Self>) {
        self.end_giving();
        self.turn += 1;
        self.leave_phones(cx);
        self.host = None;
        self.shown = None;
        self.door = Door {
            outside: self.door.outside,
            ..Door::default()
        };
        cx.notify();
    }

    fn leave_phones(&mut self, cx: &mut Context<Self>) {
        self.deny_join();
        self.call_off();
        let far: Vec<(u64, String)> = self
            .lines
            .values()
            .filter(|line| line.from.is_some())
            .map(|line| (line.id, line.device.clone()))
            .collect();
        for (id, _) in &far {
            if let Some(line) = self.lines.remove(id) {
                line.close();
            }
            self.drop_met(*id, cx);
        }
        let phones: Vec<String> = held(&self.known).iter().map(|p| p.id.clone()).collect();
        for device in far.into_iter().map(|(_, device)| device).chain(phones) {
            self.jobs.forget_device(&device);
            self.desks.remove(&device);
        }
    }

    fn look_again(&mut self, cx: &mut Context<Self>) {
        let Some(host) = &self.host else {
            return;
        };
        let mut online = host.online();
        online.sort_unstable();
        online.dedup();
        self.door.online = online;
        let addresses: Vec<String> = host.addresses().iter().map(ToString::to_string).collect();
        if self.door.addresses != addresses {
            self.door.addresses = addresses;
            for line in self
                .lines
                .values()
                .filter(|line| self.met.contains(&line.id))
            {
                line.say(&json!({"event": "addresses", "addresses": self.door.addresses}));
            }
        }
        self.door.port = Some(host.port());
        self.door.blocked = host.trouble();
        let worn = host.worn();
        if self
            .join
            .as_ref()
            .is_some_and(|(_, join)| join.gone.load(Ordering::SeqCst))
        {
            self.deny_join();
        }
        if !self.door.needs_lock && (worn || self.offers) {
            self.offer(cx);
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
        if db::locked(cx) {
            return;
        }
        self.deny_join();
        self.call_off();
        let Some(host) = self.host.as_ref().filter(|_| !self.door.needs_lock) else {
            self.offers = self.door.busy || self.door.needs_lock;
            return;
        };
        if !host.addresses().iter().any(|ip| !tailnet(*ip)) {
            self.offers = true;
            return;
        }
        self.offers = false;
        match host.offer() {
            Ok((code, typed)) => {
                self.door.typed = Some(typed);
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
        self.offers = false;
        if let Some(host) = &self.host {
            host.withdraw();
        }
        self.refuse_hand();
        self.drop_offer();
        self.deny_join();
        self.call_off();
        self.drop_code();
        cx.notify();
    }

    fn drop_code(&mut self) -> bool {
        self.shown = None;
        self.door.until = None;
        self.door.typed = None;
        self.door.code.take().is_some()
    }

    fn deny_join(&mut self) {
        self.door.joining = None;
        if let Some((_, join)) = self.join.take() {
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

    pub fn set_edit(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.asks_owner(cx, || Cmd::Edit { on }) {
            return;
        }
        if db::locked(cx) {
            return;
        }
        self.door.edit = on;
        cx.notify();
    }

    pub fn allow(&mut self, asked: u64, cx: &mut Context<Self>) {
        if self.asks_owner(cx, || Cmd::Allow { asked }) {
            return;
        }
        if db::locked(cx) {
            return;
        }
        let Some((_, join)) = self.join.take_if(|(at, _)| *at == asked) else {
            return;
        };
        self.door.joining = None;
        let (name, key) = (join.name.clone(), key_text(&join.key));
        let edit = self.door.edit;
        let mut id = None;
        self.write(
            say!("スマホを登録できませんでした"),
            |s| {
                id = Some(s.add_phone(&name, &key, edit)?.id);
                Ok(())
            },
            cx,
        );
        let _ = join.answer.try_send(id);
        cx.notify();
    }

    pub fn can_edit(&mut self, id: &str, on: bool, cx: &mut Context<Self>) {
        if self.asks_owner(cx, || Cmd::CanEdit {
            id: id.to_owned(),
            on,
        }) {
            return;
        }
        if db::locked(cx) {
            return;
        }
        self.write(
            say!("設定を保存できませんでした"),
            |s| s.set_phone_can_edit(id, on),
            cx,
        );
    }

    fn reaches(&self, line: &Line) -> bool {
        self.door.outside || line.from.is_none_or(|from| !tailnet(from))
    }

    fn access_changed(&mut self, device: &str, edit: bool) {
        if !edit {
            self.jobs.forget_device(device);
        }
        for line in self.lines.values().filter(|line| line.device == device) {
            line.say(&json!({"event": "access", "edit": edit}));
            if !edit {
                self.screens.retain(|(at, _), _| *at != line.id);
                line.say(&json!({"event": "terminals", "terminals": [], "strip": null}));
            }
        }
        self.told = None;
    }

    fn edits(&self, line: &Line) -> bool {
        line.from.is_none()
            || held(&self.known)
                .iter()
                .any(|phone| phone.id == line.device && phone.can_edit)
    }

    fn follow_running(&mut self, cx: &mut Context<Self>) {
        let runs = crate::ai::follow::running(cx);
        if self.runs != runs {
            self.tell_all(&json!({"event": "changed"}));
            self.runs = runs;
        }
    }

    pub(crate) fn changed(&mut self, cx: &mut Context<Self>) {
        let store = &self.db.read(cx).store;
        let version = (
            store.data_version().unwrap_or_default(),
            store.total_changes(),
        );
        let changed = self.version != version;
        self.version = version;
        if changed {
            self.tell_all(&json!({"event": "changed"}));
        }
        let profile = shown_profile(cx);
        if self.profile != profile {
            self.tell_all(&json!({"event": "profile", "profile": profile}));
            self.profile = profile;
        }
    }

    fn tell_all(&self, event: &Value) {
        for line in self
            .lines
            .values()
            .filter(|line| self.met.contains(&line.id))
        {
            line.say(event);
        }
    }

    fn at_desk(&mut self, line: Line, ask: Value, cx: &mut Context<Self>) {
        let edit = self.edits(&line);
        if !self.desks.contains_key(&line.device) {
            let path = self.db.read(cx).store.path().map(ToOwned::to_owned);
            let Some(path) = path else {
                line.answer(&ask, Err(say!("PC のデータベースを開けません").into()));
                return;
            };
            let notes = self.notes.clone();
            let ties = ties::ties(self.notes.clone(), self.program.clone(), cx);
            crate::skill_folders::refresh(cx);
            let desk = Serve::open(path, ties, move || notes.send_blocking(Note::Wrote).is_ok());
            self.desks.insert(line.device.clone(), desk);
        }
        let program = crate::ai::shared(cx).read(cx).agent_program.clone();
        *self.program.lock().unwrap_or_else(PoisonError::into_inner) = program;
        if let Some(desk) = self.desks.get(&line.device) {
            desk.ask(line, ask, edit);
        }
    }

    pub fn remove(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.asks_owner(cx, || Cmd::Remove { id: id.to_owned() }) {
            return;
        }
        if db::locked(cx) {
            return;
        }
        self.write(
            say!("スマホの登録を取り消せませんでした"),
            |s| s.remove_phone(id),
            cx,
        );
        self.follow_phones(cx);
    }

    fn lock_turned(&mut self, cx: &mut Context<Self>) {
        let needs_lock = !db::lock_enabled(cx);
        if !self.door.on || self.door.needs_lock == needs_lock {
            return;
        }
        if needs_lock {
            self.withdraw(cx);
            self.leave_phones(cx);
            self.door.needs_lock = true;
            self.door.near.clear();
            cx.notify();
        } else {
            self.open(cx);
        }
    }

    fn lock_changed(&mut self, cx: &mut Context<Self>) {
        self.lock_turned(cx);
        let was = std::mem::replace(&mut self.locked, db::locked(cx));
        if self.locked && !was {
            self.withdraw(cx);
        }
        if self.locked != was {
            self.lock_here(cx);
        }
    }

    fn lock_here(&mut self, cx: &mut Context<Self>) {
        let here: Vec<Line> = self
            .lines
            .values()
            .filter(|line| line.from.is_none())
            .cloned()
            .collect();
        for line in here {
            if self.locked {
                self.drop_met(line.id, cx);
                self.jobs.leave(line.id, tell(LOCKED));
            }
            let event = if self.locked { "locked" } else { "unlocked" };
            line.say(&json!({"event": event}));
        }
    }

    fn drop_met(&mut self, line: u64, cx: &mut Context<Self>) {
        self.hand_left(line);
        self.feed_left(line, cx);
        self.met.remove(&line);
        self.screens.retain(|(at, _), _| *at != line);
        self.pieces.retain(|(at, _), _| *at != line);
        self.leave_talks(line, cx);
    }

    fn hear(&mut self, note: Note, cx: &mut Context<Self>) {
        match note {
            Note::Joining(join)
                if self
                    .invited
                    .as_ref()
                    .is_some_and(|(once, _)| *once == join.once) =>
            {
                self.call_off();
                self.offered += 1;
                self.join = Some((self.offered, join));
                self.allow(self.offered, cx);
            }
            Note::Near(near) => {
                match near {
                    Ok(near) => self.door.near = near,
                    Err(e) => return self.fail(e, cx),
                }
                cx.notify();
            }
            Note::Answered(once, answer) => self.answered(once, answer, cx),
            Note::Joining(join) if self.shown != Some(join.once) => {
                let _ = join.answer.try_send(None);
            }
            Note::Joining(join) => {
                self.drop_code();
                self.offered += 1;
                self.door.joining = Some((join.name.clone(), self.offered));
                self.join = Some((self.offered, join));
                cx.notify();
            }
            Note::Opened(line) => {
                let device = line.device.clone();
                let here = line.from.is_none();
                self.lines.insert(line.id, line);
                if here {
                    return;
                }
                self.write(
                    say!("使った日時を保存できませんでした"),
                    |s| s.phone_used(&device, malakt_core::now_ms()),
                    cx,
                );
                self.look_again(cx);
            }
            Note::Closed(line) => {
                self.lines.remove(&line.id);
                self.drop_met(line.id, cx);
                self.look_again(cx);
            }
            Note::Changed => self.look_again(cx),
            Note::Wrote => self.db.update(cx, |db, cx| {
                if db.changed_outside() {
                    cx.notify();
                }
            }),
            Note::Shelved => crate::plugins::refresh(cx),
            Note::Asked(line, ask) => self.asked(line, ask, cx),
        }
    }

    fn asked(&mut self, line: Line, ask: Value, cx: &mut Context<Self>) {
        if !self.lines.contains_key(&line.id) {
            return;
        }
        let what = ask["do"].as_str().unwrap_or_default();
        let here = line.from.is_none();
        if here && db::locked(cx) {
            line.answer(&ask, Err(tell(LOCKED).into()));
            return;
        }
        match what {
            "hello" => {
                if !here && ask["lock"] != true {
                    line.answer(&ask, Err(tell(PHONE_LOCK).into()));
                    return;
                }
                if !here && self.door.needs_lock {
                    line.answer(&ask, Err(PC_NEEDS_LOCK.into()));
                    return;
                }
                if !self.reaches(&line) {
                    line.answer(&ask, Err(tell(NOT_OUTSIDE).into()));
                    return;
                }
                self.met.insert(line.id);
                self.jobs.met(&line.device, ask["app"].as_str());
                self.hand_met(&line, &ask);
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
            _ if !self.met.contains(&line.id) => line.answer(&ask, Err(tell(PHONE_LOCK).into())),
            "call" if ask["ask"]["action"] == "delete_chat" && self.edits(&line) => {
                let answer = self.delete_chat(&ask["ask"], cx);
                line.answer(&ask, answer);
            }
            "call" if ask["ask"]["action"] == "choose_bot" && self.edits(&line) => {
                let answer = self.choose_bot(&ask["ask"], cx);
                line.answer(&ask, answer);
            }
            "call" if ask["ask"]["action"] == "react" && self.edits(&line) => {
                let answer = self.react(&ask["ask"], cx);
                line.answer(&ask, answer);
            }
            "call" if autos::takes(&ask["ask"]) && self.edits(&line) => {
                let answer = autos::act(&ask["ask"], cx);
                line.answer(&ask, answer);
            }
            "call" if switches::takes(&ask["ask"]) && self.edits(&line) => {
                let answer = switches::turn(&ask["ask"], cx);
                line.answer(&ask, answer);
            }
            "call" if live::takes(&ask["ask"]) && self.edits(&line) => {
                self.turn(line, ask, cx);
            }
            "feed" => self.feed(line, ask, cx),
            "cookies" if self.edits(&line) && db::locked(cx) => {
                line.answer(&ask, Err(tell(LOCKED).into()));
            }
            "cookies" if self.edits(&line) => self.cookies(line, ask, cx),
            _ if serve::takes(what) => self.at_desk(line, ask, cx),
            "follow" => {
                let answer = self.talk(&line, what, &ask, cx);
                line.answer(&ask, answer);
            }
            "mind" if self.edits(&line) || !mind::chooses(&ask) => self.mind(line, ask, cx),
            _ if !self.edits(&line) => line.answer(&ask, Err(tell(VIEW_ONLY).into())),
            "hand" => self.hand(line, ask, cx),
            "live" => self.live(line, ask, cx),
            "ties" => ties::answer(line, ask, cx),
            "mcp" => self.http(line, ask, cx),
            "check" => {
                let answer = switches::check(cx);
                line.answer(&ask, answer);
            }
            "read_pr" => switches::read_pr(line, ask, cx),
            _ if talk::takes(what) => {
                let answer = self.talk(&line, what, &ask, cx);
                line.answer(&ask, answer);
            }
            "tool" => self.tool(&line, ask, cx),
            "agent" => self.agent(&line, ask, cx),
            "agent_file" => {
                let answer = self.agent_file(&line, &ask);
                line.answer(&ask, answer);
            }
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
        answer["name"] = json!(pc_name());
        let edit = self.edits(line);
        answer["edit"] = json!(edit);
        answer["hand"] = json!(true);
        answer["offer"] = self.offer_for(&line.device);
        answer["addresses"] = json!(self.door.addresses);
        self.profile = shown_profile(cx);
        answer["profile"] = self.profile.clone();
        self.ties = tied(cx);
        answer["ties"] = self.ties.clone();
        self.autos = autos::now(cx);
        answer["autos"] = self.autos.clone();
        if !edit {
            answer["terminals"] = json!([]);
        } else {
            answer["terminals"] = json!(self.rows(cx));
            answer["strip"] = term::shared(cx).read(cx).phone_strip(self.launch);
            answer["agents"] = json!(agent::added(cx));
        }
        self.told = None;
        answer
    }

    fn sign_in(
        &mut self,
        ask: &Value,
        size: (usize, usize),
        cx: &mut Context<Self>,
    ) -> Result<u64, String> {
        let seat = self.seat(ask, cx)?;
        let session = seat.session.read(cx);
        let found = ask["service"]
            .as_str()
            .and_then(|id| session.provider_named(id))
            .and_then(|provider| Some((provider.compat()?, session.shell_beside(provider))));
        let talk = session.chat_id().to_owned();
        seat.leave(cx);
        let (agent, chosen) = found.ok_or(tell(mind::UNKNOWN))?;
        let shell = malakt_ai::acp::sign_in_shell(agent.name, &talk)
            .unwrap_or_else(|| term::agent_shell(chosen.as_deref(), cx));
        let chosen = chosen.filter(|id| term::agent_shell(Some(id.as_str()), cx) == shell);
        let line = malakt_ai::acp::sign_in_line(agent.base, &shell);
        let launch = self.launch;
        term::shared(cx).update(cx, |terms, cx| {
            let id = terms.open_to_type(chosen.as_deref(), &shell, &line, size, cx)?;
            terms.turn_strip(&json!({"strip": "show", "tab": launch | id}), launch, cx)?;
            Ok(id)
        })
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
                return Err(say!(
                    "フォルダー {dir} が見つかりません",
                    dir = dir.display()
                ));
            }
            let shell = ask["shell"].as_str();
            let front = ask["front"] == true;
            let launch = self.launch;
            let id = terms.update(cx, |terms, cx| {
                let id = terms.open_for_phone(shell, dir, size().unwrap_or((80, 24)), cx)?;
                if front {
                    let show = json!({"strip": "show", "tab": launch | id});
                    terms.turn_strip(&show, launch, cx)?;
                }
                Ok::<u64, String>(id)
            })?;
            return Ok(json!({ "terminal": self.launch | id }));
        }
        if what == "strip" {
            let launch = self.launch;
            return terms.update(cx, |terms, cx| terms.turn_strip(ask, launch, cx));
        }
        if what == "sign_in" {
            let id = self.sign_in(ask, size().unwrap_or((80, 24)), cx)?;
            return Ok(json!({ "terminal": self.launch | id }));
        }
        if what == "resume" {
            let run = serde_json::from_value(ask["run"].clone()).map_err(|_| tell(NOT_RESUMED))?;
            let program = crate::ai::shared(cx).read(cx).agent_program.clone();
            let id = terms.update(cx, |terms, cx| terms.open_agent_run(&run, program, cx));
            return Ok(json!({ "terminal": self.launch | id.ok_or(tell(NOT_RESUMED))? }));
        }
        let asked = ask["terminal"]
            .as_u64()
            .ok_or(say!("terminal が必要です"))?;
        let id = asked ^ self.launch;
        let at = (line.id, id);
        if what == "leave" {
            self.screens.remove(&at);
            return Ok(Value::Null);
        }
        if id > u64::from(u32::MAX) {
            return Err(tell(CLOSED).into());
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
            "click" => {
                let cell = |key: &str| ask[key].as_u64().unwrap_or_default().min(500) as usize;
                terminal.click((cell("col"), cell("row")));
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
            _ => return Err(say!("この操作は PC にありません").into()),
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
        let strip = term::shared(cx).read(cx).phone_strip(self.launch);
        let now = (rows, strip);
        if self.told.as_ref() == Some(&now) {
            return;
        }
        for line in self
            .lines
            .values()
            .filter(|line| self.met.contains(&line.id) && self.edits(line))
        {
            line.say(&json!({"event": "terminals", "terminals": now.0, "strip": now.1}));
        }
        self.told = Some(now);
    }
}

fn shown_profile(cx: &App) -> Value {
    let Some(profiles) = cx.try_global::<crate::profiles::Profiles>() else {
        return Value::Null;
    };
    let profile = &profiles.profile;
    let icon = profile
        .icon
        .as_deref()
        .unwrap_or(crate::profiles::DEFAULT_ICON);
    json!({
        "name": profile.label(),
        "icon": icon,
        "tint": profile.color.as_deref().and_then(malakt_core::palette::tint),
    })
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
    find: impl Fn() -> Vec<IpAddr> + Send + Sync + 'static,
    desk: Arc<Front>,
) -> Result<Host, String> {
    let entry = format!("phone-link-{slot}");
    let keys = match store.read(&entry, tell(SECRET_WHAT))? {
        Some(text) => Keys::parse(&text).map_err(|e| e.to_string())?,
        None => {
            let keys = Keys::generate().map_err(|e| e.to_string())?;
            store.write(&entry, tell(SECRET_WHAT), &keys.text())?;
            keys
        }
    };
    let port = port
        .filter(|_| fixed)
        .or_else(|| free_port(port.unwrap_or_else(|| port_for(slot)), &find))
        .ok_or(say!("スマホの接続に使えるポートがありません"))?;
    Host::start(
        Config {
            keys,
            name: pc_name(),
            port,
        },
        find,
        desk,
    )
    .map_err(|e| say!("スマホの接続を始められませんでした: {e}", e))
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
            Cmd::Watch { on } => self.watch(on, cx),
            Cmd::Outside { on } => self.set_outside(on, cx),
            Cmd::Offer => self.offer(cx),
            Cmd::Withdraw => self.withdraw(cx),
            Cmd::Edit { on } => self.set_edit(on, cx),
            Cmd::Allow { asked } => self.allow(asked, cx),
            Cmd::Deny => self.deny(cx),
            Cmd::Look => self.look(cx),
            Cmd::Nearby => self.nearby(cx),
            Cmd::Ask { id } => self.ask(&id, cx),
            Cmd::CanEdit { id, on } => self.can_edit(&id, on, cx),
            Cmd::Remove { id } => self.remove(&id, cx),
            Cmd::Take { asked } => self.take_profile(asked, cx),
            Cmd::Refuse => self.refuse_profile(cx),
            Cmd::Give { id } => self.give_profile(&id, cx),
            Cmd::StopGiving => self.stop_giving(cx),
            Cmd::Feed => self.sync_feed(cx),
        }
    }
}
