use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui_kit::*;
use serde::{Deserialize, Serialize};

use crate::db::{self, Db};
use crate::download_rules::{self, Rules};

const SETTING: &str = "browser.downloads";
const POLL: Duration = Duration::from_millis(400);
const MAX_NAME_CHARS: usize = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    File,
    Pdf,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum State {
    Running,
    Done,
    Failed { reason: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: u64,
    pub url: String,
    pub path: PathBuf,
    pub kind: Kind,
    #[serde(flatten)]
    pub state: State,
    #[serde(default)]
    pub received: u64,
    #[serde(default)]
    pub total: Option<u64>,
    pub started_at: i64,
    #[serde(default)]
    pub seen: bool,
    #[serde(skip)]
    pub missing: bool,
    #[serde(skip)]
    pub waiting: bool,
}

impl Item {
    pub fn name(&self) -> String {
        self.path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.path.to_string_lossy().into_owned())
    }

    pub fn running(&self) -> bool {
        self.state == State::Running
    }

    pub fn ratio(&self) -> Option<f32> {
        let total = self.total.filter(|total| *total > 0)?;
        Some((self.received as f64 / total as f64).clamp(0., 1.) as f32)
    }

    pub fn detail(&self, now_ms: i64) -> String {
        use malakt_core::view::{format_bytes, format_relative};
        match &self.state {
            State::Running if self.waiting => "保存先の確認待ち".to_owned(),
            State::Running => match (self.kind, self.total) {
                (Kind::Pdf, _) => "PDF を作成中".to_owned(),
                (Kind::File, Some(total)) => {
                    format!("{} / {}", format_bytes(self.received), format_bytes(total))
                }
                (Kind::File, None) => format_bytes(self.received),
            },
            State::Done if self.missing => "ファイルが見つかりません".to_owned(),
            State::Done => format!(
                "{} · {}",
                format_bytes(self.received),
                format_relative(self.started_at, now_ms)
            ),
            State::Failed { reason } => reason.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Note {
    Started {
        url: String,
        path: PathBuf,
        ask: bool,
    },
    Progress {
        url: String,
        received: u64,
        total: Option<u64>,
    },
    Finished {
        url: String,
        path: Option<PathBuf>,
        ok: bool,
    },
}

pub struct Downloads {
    db: Entity<Db>,
    pub items: Vec<Item>,
    next: u64,
    pub error: Option<SharedString>,
    polling: Option<Task<()>>,
    pub rules: Rules,
    asking: HashMap<u64, Ask>,
    remote: bool,
}

pub const KEY: &str = "downloads";

const CHILD_IDS: u64 = 1 << 48;

#[derive(Serialize, Deserialize)]
struct ItemShown {
    #[serde(flatten)]
    item: Item,
    missing: bool,
    waiting: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Cmd {
    Opened,
    Remove {
        id: u64,
    },
    Clear,
    Reveal {
        id: u64,
    },
    OpenFile {
        id: u64,
    },
    Fail {
        text: String,
    },
    SetRules {
        rules: Rules,
    },
    PdfStarted {
        id: u64,
        url: String,
        path: PathBuf,
    },
    PdfDone {
        id: u64,
        result: Result<(), String>,
    },
    Saved {
        url: String,
        path: PathBuf,
        result: Result<u64, String>,
    },
}

impl crate::ipc::Shared for Downloads {
    type Cmd = Cmd;

    fn shown(
        &self,
        _only: Option<&std::collections::HashSet<String>>,
        _cx: &App,
    ) -> serde_json::Map<String, serde_json::Value> {
        let items: Vec<ItemShown> = self
            .items
            .iter()
            .map(|item| ItemShown {
                item: item.clone(),
                missing: item.missing,
                waiting: item.waiting,
            })
            .collect();
        let mut fields = serde_json::Map::new();
        let mut put = |name: &str, value: Result<serde_json::Value, serde_json::Error>| match value
        {
            Ok(value) => {
                fields.insert(name.into(), value);
            }
            Err(e) => eprintln!("ダウンロードの {name} を送れる形にできませんでした: {e}"),
        };
        put("items", serde_json::to_value(items));
        put(
            "error",
            serde_json::to_value(self.error.as_ref().map(|e| e.to_string())),
        );
        put("rules", serde_json::to_value(&self.rules));
        fields
    }

    fn take(&mut self, fields: serde_json::Map<String, serde_json::Value>, cx: &mut Context<Self>) {
        if let Some(items) = crate::ipc::field::<Vec<ItemShown>>(&fields, "items") {
            self.items = items
                .into_iter()
                .map(|shown| Item {
                    missing: shown.missing,
                    waiting: shown.waiting,
                    ..shown.item
                })
                .collect();
        }
        if let Some(error) = crate::ipc::field::<Option<String>>(&fields, "error") {
            self.error = error.map(Into::into);
        }
        if let Some(rules) = crate::ipc::field::<Rules>(&fields, "rules") {
            download_rules::set_current(&rules);
            self.rules = rules;
        }
        cx.notify();
    }

    fn run(&mut self, cmd: Cmd, cx: &mut Context<Self>) {
        match cmd {
            Cmd::Opened => self.opened(cx),
            Cmd::Remove { id } => self.remove(id, cx),
            Cmd::Clear => self.clear(cx),
            Cmd::Reveal { id } => self.reveal(id, cx),
            Cmd::OpenFile { id } => self.open_file(id, cx),
            Cmd::Fail { text } => self.fail(text, cx),
            Cmd::SetRules { rules } => {
                if let Err(e) = self.set_rules(rules, cx) {
                    self.error = Some(e.into());
                    cx.notify();
                }
            }
            Cmd::PdfStarted { id, url, path } => {
                self.add_as(id, url, path, Kind::Pdf, cx);
            }
            Cmd::PdfDone { id, result } => self.pdf_done(id, result, cx),
            Cmd::Saved { url, path, result } => self.saved(url, path, result, cx),
        }
    }
}

#[derive(Default)]
struct Ask {
    choice: Option<Option<PathBuf>>,
    finished: bool,
}

pub struct SharedDownloads(pub Entity<Downloads>);

impl Global for SharedDownloads {}

pub fn init(cx: &mut App) {
    let db = db::shared(cx);
    let downloads = cx.new(|cx| Downloads::new(db, cx));
    cx.set_global(SharedDownloads(downloads.clone()));
    if crate::ipc::is_child(cx) {
        crate::ipc::hold(KEY, &downloads, cx);
    } else {
        crate::ipc::share(KEY, &downloads, cx);
    }
}

pub fn shared(cx: &App) -> Entity<Downloads> {
    cx.global::<SharedDownloads>().0.clone()
}

impl Downloads {
    fn new(db: Entity<Db>, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            db,
            items: Vec::new(),
            next: 1,
            error: None,
            polling: None,
            rules: Rules::default(),
            asking: HashMap::new(),
            remote: crate::ipc::is_child(cx),
        };
        this.restore(cx);
        this.restore_rules(cx);
        this
    }

    fn restore_rules(&mut self, cx: &mut Context<Self>) {
        let saved = self
            .db
            .read(cx)
            .store
            .setting(download_rules::SETTING)
            .map_err(|e| e.to_string())
            .and_then(|saved| match saved {
                Some(saved) => serde_json::from_str::<Rules>(&saved).map_err(|e| e.to_string()),
                None => Ok(Rules::default()),
            })
            .and_then(|rules| rules.check().map(|()| rules));
        match saved {
            Ok(rules) => self.rules = rules,
            Err(e) => {
                self.error = Some(format!("ダウンロードの設定を読めませんでした: {e}").into())
            }
        }
        download_rules::set_current(&self.rules);
    }

    pub fn set_rules(&mut self, rules: Rules, cx: &mut Context<Self>) -> Result<(), String> {
        if self.rules == rules {
            return Ok(());
        }
        rules.check()?;
        if self.remote {
            return self.send(Cmd::SetRules { rules }, cx);
        }
        let value = serde_json::to_string(&rules)
            .map_err(|e| format!("ダウンロードの設定を保存できませんでした: {e}"))?;
        self.db
            .update(cx, |db, _| {
                db.store.set_setting(download_rules::SETTING, Some(&value))
            })
            .map_err(|e| format!("ダウンロードの設定を保存できませんでした: {e}"))?;
        download_rules::set_current(&rules);
        self.rules = rules;
        cx.notify();
        Ok(())
    }

    fn restore(&mut self, cx: &mut Context<Self>) {
        let saved = match self.db.read(cx).store.setting(SETTING) {
            Ok(saved) => saved,
            Err(e) => {
                self.error = Some(format!("ダウンロードの一覧を読めませんでした: {e}").into());
                return;
            }
        };
        let Some(saved) = saved else {
            return;
        };
        match serde_json::from_str::<Vec<Item>>(&saved) {
            Ok(items) => {
                self.items = restored(items);
                self.next = self
                    .items
                    .iter()
                    .map(|i| i.id)
                    .filter(|id| *id < CHILD_IDS)
                    .max()
                    .unwrap_or(0)
                    + 1;
            }
            Err(e) => {
                self.error = Some(format!("ダウンロードの一覧を読めませんでした: {e}").into())
            }
        }
    }

    fn send(&self, cmd: Cmd, cx: &mut App) -> Result<(), String> {
        if crate::ipc::call(KEY, &cmd, cx) {
            Ok(())
        } else {
            Err("ダウンロードの操作を、最初に起動したプロセスに送れませんでした".to_owned())
        }
    }

    fn ask_owner(&mut self, cmd: Cmd, cx: &mut Context<Self>) -> bool {
        if !self.remote {
            return false;
        }
        if let Err(e) = self.send(cmd, cx) {
            self.error = Some(e.into());
            cx.notify();
        }
        true
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let value = match serde_json::to_string(&self.items) {
            Ok(value) => value,
            Err(e) => {
                self.error = Some(format!("ダウンロードの一覧を保存できませんでした: {e}").into());
                return;
            }
        };
        let value = (!self.items.is_empty()).then_some(value);
        let saved = self
            .db
            .update(cx, |db, _| db.store.set_setting(SETTING, value.as_deref()));
        if let Err(e) = saved {
            self.error = Some(format!("ダウンロードの一覧を保存できませんでした: {e}").into());
        }
    }

    pub fn unseen(&self) -> u32 {
        self.items.iter().filter(|i| !i.seen).count() as u32
    }

    pub fn activity(&self) -> Option<Option<f32>> {
        let running: Vec<&Item> = self.items.iter().filter(|i| i.running()).collect();
        if running.is_empty() {
            return None;
        }
        let mut received = 0u64;
        let mut total = 0u64;
        for item in running {
            match item.total.filter(|t| *t > 0) {
                Some(t) if item.kind == Kind::File => {
                    received += item.received.min(t);
                    total += t;
                }
                _ => return Some(None),
            }
        }
        Some(Some((received as f64 / total as f64) as f32))
    }

    fn add(&mut self, url: String, path: PathBuf, kind: Kind, cx: &mut Context<Self>) -> u64 {
        let id = self.next;
        self.next += 1;
        self.add_as(id, url, path, kind, cx);
        id
    }

    fn add_as(&mut self, id: u64, url: String, path: PathBuf, kind: Kind, cx: &mut Context<Self>) {
        self.items.insert(
            0,
            Item {
                id,
                url,
                path,
                kind,
                state: State::Running,
                received: 0,
                total: None,
                started_at: malakt_core::now_ms(),
                seen: false,
                missing: false,
                waiting: false,
            },
        );
        self.save(cx);
        self.poll(cx);
        cx.notify();
    }

    pub fn on_note(&mut self, note: Note, cx: &mut Context<Self>) {
        match note {
            Note::Started { url, path, ask } => {
                let id = self.add(url, path, Kind::File, cx);
                if ask {
                    self.ask_where(id, cx);
                }
            }
            Note::Progress {
                url,
                received,
                total,
            } => {
                let Some(item) = self
                    .items
                    .iter_mut()
                    .find(|i| i.running() && i.kind == Kind::File && i.url == url)
                else {
                    return;
                };
                item.received = received;
                item.total = total.or(item.total);
                cx.notify();
            }
            Note::Finished { url, path, ok } => {
                let Some(at) = finished_at(&self.items, &url, path.as_deref()) else {
                    return;
                };
                let id = self.items[at].id;
                let asked = self.asking.get_mut(&id);
                let item = &mut self.items[at];
                if let Some(path) = path {
                    item.path = path;
                }
                item.seen = false;
                if let Some(ask) = asked {
                    if ok {
                        if let Ok(meta) = std::fs::metadata(&item.path) {
                            item.received = meta.len();
                            item.total = Some(meta.len());
                        }
                        ask.finished = true;
                        self.settle(id, cx);
                        return;
                    }
                    self.asking.remove(&id);
                    item.waiting = false;
                }
                if ok {
                    item.state = State::Done;
                    if let Ok(meta) = std::fs::metadata(&item.path) {
                        item.received = meta.len();
                        item.total = Some(meta.len());
                    }
                } else {
                    item.state = State::Failed {
                        reason: "ダウンロードできませんでした".to_owned(),
                    };
                }
                self.save(cx);
                cx.notify();
            }
        }
    }

    fn ask_where(&mut self, id: u64, cx: &mut Context<Self>) {
        let base = base_dir(cx);
        let folder = self
            .rules
            .dir(&base, download_rules::today())
            .unwrap_or(base);
        let Some(item) = self.items.iter_mut().find(|i| i.id == id) else {
            return;
        };
        item.waiting = true;
        let dir = match item.path.parent() {
            Some(_) if item.path.starts_with(holding_dir()) => folder,
            Some(parent) => parent.to_path_buf(),
            None => default_download_dir(),
        };
        let chosen = cx.prompt_for_new_path(&dir, Some(&item.name()));
        self.asking.insert(id, Ask::default());
        cx.spawn(async move |this, cx| {
            let choice = match chosen.await {
                Ok(Ok(choice)) => Ok(choice),
                Ok(Err(e)) => Err(format!("保存先を選べませんでした: {e}")),
                Err(_) => Err("保存先を選ぶ画面が閉じられました".to_owned()),
            };
            let _ = this.update(cx, |this, cx| this.chose(id, choice, cx));
        })
        .detach();
    }

    fn chose(&mut self, id: u64, choice: Result<Option<PathBuf>, String>, cx: &mut Context<Self>) {
        let Some(ask) = self.asking.get_mut(&id) else {
            return;
        };
        match choice {
            Ok(choice) => {
                ask.choice = Some(choice);
                self.settle(id, cx);
            }
            Err(e) => {
                self.asking.remove(&id);
                if let Some(item) = self.items.iter_mut().find(|i| i.id == id) {
                    item.waiting = false;
                    self.error =
                        Some(format!("{e}（{} に保存します）", item.path.display()).into());
                }
                cx.notify();
            }
        }
    }

    fn settle(&mut self, id: u64, cx: &mut Context<Self>) {
        let ready = self
            .asking
            .get(&id)
            .is_some_and(|ask| ask.finished && ask.choice.is_some());
        if !ready {
            cx.notify();
            return;
        }
        let Some(Ask {
            choice: Some(choice),
            ..
        }) = self.asking.remove(&id)
        else {
            return;
        };
        let Some(at) = self.items.iter().position(|i| i.id == id) else {
            return;
        };
        let from = self.items[at].path.clone();
        let Some(to) = choice else {
            let item = &mut self.items[at];
            item.waiting = false;
            item.state = State::Done;
            self.save(cx);
            cx.notify();
            return;
        };
        let moved = cx.background_spawn({
            let to = to.clone();
            async move {
                let moved = move_file(&from, &to);
                if moved.is_ok() {
                    leave_hold(&from);
                }
                moved
            }
        });
        cx.spawn(async move |this, cx| {
            let moved = moved.await;
            let _ = this.update(cx, |this, cx| {
                let Some(item) = this.items.iter_mut().find(|i| i.id == id) else {
                    return;
                };
                item.waiting = false;
                item.state = match moved {
                    Ok(()) => {
                        item.path = to;
                        State::Done
                    }
                    Err(reason) => State::Failed { reason },
                };
                this.save(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn pdf_started(&mut self, url: String, path: PathBuf, cx: &mut Context<Self>) -> u64 {
        if self.remote {
            let id = crate::ipc::here(cx) * CHILD_IDS + self.next;
            self.next += 1;
            self.ask_owner(Cmd::PdfStarted { id, url, path }, cx);
            return id;
        }
        self.add(url, path, Kind::Pdf, cx)
    }

    pub fn pdf_done(&mut self, id: u64, result: Result<(), String>, cx: &mut Context<Self>) {
        if self.ask_owner(
            Cmd::PdfDone {
                id,
                result: result.clone(),
            },
            cx,
        ) {
            return;
        }
        let Some(item) = self.items.iter_mut().find(|i| i.id == id && i.running()) else {
            return;
        };
        item.seen = false;
        match result {
            Ok(()) => {
                item.state = State::Done;
                if let Ok(meta) = std::fs::metadata(&item.path) {
                    item.received = meta.len();
                    item.total = Some(meta.len());
                }
            }
            Err(e) => {
                item.state = State::Failed {
                    reason: format!("PDF を保存できませんでした: {e}"),
                }
            }
        }
        self.save(cx);
        cx.notify();
    }

    pub fn saved(
        &mut self,
        url: String,
        path: PathBuf,
        result: Result<u64, String>,
        cx: &mut Context<Self>,
    ) {
        if self.ask_owner(
            Cmd::Saved {
                url: url.clone(),
                path: path.clone(),
                result: result.clone(),
            },
            cx,
        ) {
            return;
        }
        let id = self.next;
        self.next += 1;
        let (state, size) = match result {
            Ok(size) => (State::Done, Some(size)),
            Err(reason) => (State::Failed { reason }, None),
        };
        self.items.insert(
            0,
            Item {
                id,
                url,
                path,
                kind: Kind::File,
                state,
                received: size.unwrap_or(0),
                total: size,
                started_at: malakt_core::now_ms(),
                seen: false,
                missing: false,
                waiting: false,
            },
        );
        self.save(cx);
        cx.notify();
    }

    pub fn opened(&mut self, cx: &mut Context<Self>) {
        if self.ask_owner(Cmd::Opened, cx) {
            return;
        }
        for item in &mut self.items {
            item.missing = item.state == State::Done && !item.path.exists();
        }
        if self.items.iter().any(|i| !i.seen) {
            for item in &mut self.items {
                item.seen = true;
            }
            self.save(cx);
        }
        cx.notify();
    }

    pub fn remove(&mut self, id: u64, cx: &mut Context<Self>) {
        if self.ask_owner(Cmd::Remove { id }, cx) {
            return;
        }
        let before = self.items.len();
        self.items.retain(|i| i.id != id || i.running());
        if self.items.len() != before {
            self.save(cx);
            cx.notify();
        }
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        if self.ask_owner(Cmd::Clear, cx) {
            return;
        }
        let before = self.items.len();
        self.items.retain(|i| i.running());
        if self.items.len() != before {
            self.save(cx);
            cx.notify();
        }
    }

    pub fn item(&self, id: u64) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }

    pub fn reveal(&mut self, id: u64, cx: &mut Context<Self>) {
        if self.ask_owner(Cmd::Reveal { id }, cx) {
            return;
        }
        let Some(item) = self.item(id) else {
            return;
        };
        let path = item.path.clone();
        if !path.exists() {
            if let Some(item) = self.items.iter_mut().find(|i| i.id == id) {
                item.missing = true;
            }
            cx.notify();
            return;
        }
        self.error = None;
        let shown = cx.background_spawn(async move { reveal(&path) });
        cx.spawn(async move |this, cx| {
            if let Err(e) = shown.await {
                let _ = this.update(cx, |this, cx| {
                    this.error = Some(e.into());
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    pub fn open_file(&mut self, id: u64, cx: &mut Context<Self>) {
        if self.ask_owner(Cmd::OpenFile { id }, cx) {
            return;
        }
        let Some(item) = self.item(id) else {
            return;
        };
        if !item.path.exists() {
            if let Some(item) = self.items.iter_mut().find(|i| i.id == id) {
                item.missing = true;
            }
            cx.notify();
            return;
        }
        cx.open_with_system(&item.path.clone());
    }

    pub fn fail(&mut self, text: String, cx: &mut Context<Self>) {
        if self.ask_owner(Cmd::Fail { text: text.clone() }, cx) {
            return;
        }
        self.error = Some(text.into());
        cx.notify();
    }

    fn poll(&mut self, cx: &mut Context<Self>) {
        if self.polling.is_some() {
            return;
        }
        self.polling = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(POLL).await;
            let going = this.update(cx, |this, cx| {
                let mut changed = false;
                for item in this.items.iter_mut().filter(|i| i.running()) {
                    if item.kind != Kind::File || item.total.is_some() {
                        continue;
                    }
                    if let Some(size) = partial_size(&item.path) {
                        if size > item.received {
                            item.received = size;
                            changed = true;
                        }
                    }
                }
                if changed {
                    cx.notify();
                }
                let going = this.items.iter().any(|i| i.running());
                if !going {
                    this.polling = None;
                }
                going
            });
            if !matches!(going, Ok(true)) {
                break;
            }
        }));
    }
}

fn restored(items: Vec<Item>) -> Vec<Item> {
    items
        .into_iter()
        .map(|mut item| {
            if item.running() {
                item.state = State::Failed {
                    reason: "途中でアプリを終了しました".to_owned(),
                };
            }
            item
        })
        .collect()
}

fn finished_at(items: &[Item], url: &str, path: Option<&Path>) -> Option<usize> {
    let running = |i: &Item| i.running() && i.kind == Kind::File;
    if let Some(path) = path {
        if let Some(at) = items.iter().position(|i| running(i) && i.path == path) {
            return Some(at);
        }
        if items.iter().any(|i| i.path == path) {
            return None;
        }
    }
    items
        .iter()
        .enumerate()
        .rev()
        .find(|(_, i)| running(i) && i.url == url)
        .map(|(at, _)| at)
}

fn partial_size(path: &Path) -> Option<u64> {
    let mut candidates = vec![path.to_path_buf()];
    for ext in ["crdownload", "download", "wkdownload"] {
        let mut name = path.as_os_str().to_owned();
        name.push(format!(".{ext}"));
        candidates.push(PathBuf::from(name));
    }
    candidates
        .iter()
        .filter_map(|p| std::fs::metadata(p).ok())
        .filter(|m| m.is_file())
        .map(|m| m.len())
        .max()
}

pub struct DownloadDir(pub PathBuf);

impl Global for DownloadDir {}

pub fn root_dir(cx: &App) -> PathBuf {
    let rules = &shared(cx).read(cx).rules;
    rules.folder.clone().unwrap_or_else(|| base_dir(cx))
}

fn base_dir(cx: &App) -> PathBuf {
    match cx.try_global::<DownloadDir>() {
        Some(dir) => dir.0.clone(),
        None => default_download_dir(),
    }
}

pub fn download_dir(cx: &App) -> Result<PathBuf, String> {
    shared(cx)
        .read(cx)
        .rules
        .dir(&base_dir(cx), download_rules::today())
}

pub fn default_download_dir() -> PathBuf {
    dirs::download_dir()
        .or_else(|| dirs::home_dir().map(|home| home.join("Downloads")))
        .unwrap_or_else(|| PathBuf::from("."))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub path: PathBuf,
    pub taken: bool,
}

pub fn download_target(url: &str, suggested: &Path) -> Target {
    let base = default_download_dir();
    let dir = download_rules::current()
        .dir(&base, download_rules::today())
        .unwrap_or(base);
    target_in(&dir, url, suggested)
}

pub fn target_in(dir: &Path, url: &str, suggested: &Path) -> Target {
    let Some(name) = suggested.file_name() else {
        return Target {
            path: suggested.to_path_buf(),
            taken: false,
        };
    };
    let name = name.to_string_lossy();
    let name = match suggested.parent() {
        Some(from) if url_name(url) != name => unnumbered(from, &name),
        _ => name.into_owned(),
    };
    let path = dir.join(&name);
    if !path.exists() {
        return Target { path, taken: false };
    }
    Target {
        path: holding_dir().join(next_hold()).join(&name),
        taken: true,
    }
}

pub fn holding_dir() -> PathBuf {
    std::env::temp_dir().join("malakt-mahoz-downloads")
}

fn next_hold() -> String {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    format!(
        "{}-{}-{}",
        std::process::id(),
        malakt_core::now_ms(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    )
}

fn url_name(url: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or_default();
    let last = path.rsplit('/').next().unwrap_or_default().as_bytes();
    let mut bytes = Vec::with_capacity(last.len());
    let mut at = 0;
    while at < last.len() {
        let hex = last
            .get(at + 1..at + 3)
            .filter(|_| last[at] == b'%')
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match hex {
            Some(byte) => {
                bytes.push(byte);
                at += 3;
            }
            None => {
                bytes.push(last[at]);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn unnumbered(dir: &Path, name: &str) -> String {
    let numbers = name.match_indices(" (").filter_map(|(at, _)| {
        let rest = &name[at + 2..];
        let close = rest.find(')')?;
        let n: u32 = rest[..close].parse().ok()?;
        let after = &rest[close + 1..];
        let fits = n >= 1
            && at > 0
            && rest[..close].bytes().all(|b| b.is_ascii_digit())
            && (after.is_empty() || after.starts_with('.'));
        fits.then(|| (&name[..at], n, after))
    });
    numbers
        .filter(|(stem, n, ext)| {
            dir.join(format!("{stem}{ext}")).exists()
                && (1..*n).all(|k| dir.join(format!("{stem} ({k}){ext}")).exists())
        })
        .last()
        .map(|(stem, _, ext)| format!("{stem}{ext}"))
        .unwrap_or_else(|| name.to_owned())
}

pub fn pdf_taken(title: &str, cx: &App) -> bool {
    download_dir(cx).is_ok_and(|dir| dir.join(pdf_name(title)).exists())
}

pub fn pdf_name(title: &str) -> String {
    file_name(title, "pdf")
}

pub fn file_name(title: &str, extension: &str) -> String {
    let mut name: String = title
        .chars()
        .map(|c| match c {
            '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .take(MAX_NAME_CHARS)
        .collect();
    name = name.trim().trim_end_matches(['.', ' ']).trim().to_owned();
    if name.is_empty() {
        name = "ページ".to_owned();
    }
    let dotted = format!(".{extension}");
    if !name.to_lowercase().ends_with(&dotted) {
        name.push_str(&dotted);
    }
    name
}

fn leave_hold(file: &Path) {
    if let Some(hold) = file.parent().filter(|dir| dir.starts_with(holding_dir())) {
        let _ = std::fs::remove_dir(hold);
    }
}

fn move_file(from: &Path, to: &Path) -> Result<(), String> {
    let failed = |e: std::io::Error| {
        format!(
            "{} を {} に移せませんでした: {e}",
            from.display(),
            to.display()
        )
    };
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    std::fs::copy(from, to).map_err(failed)?;
    std::fs::remove_file(from).map_err(failed)
}

pub fn reveal(path: &Path) -> Result<(), String> {
    let failed =
        |e: std::io::Error| format!("{} をフォルダで表示できませんでした: {e}", path.display());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("explorer")
            .raw_arg(format!("/select,\"{}\"", path.display()))
            .spawn()
            .and_then(|mut child| child.wait())
            .map(|_| ())
            .map_err(failed)
    }
    #[cfg(target_os = "macos")]
    {
        let status = std::process::Command::new("open")
            .arg("-R")
            .arg(path)
            .status()
            .map_err(failed)?;
        if status.success() {
            Ok(())
        } else {
            Err(format!(
                "{} をフォルダで表示できませんでした",
                path.display()
            ))
        }
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let uri = file_uri(path);
        let selected = std::process::Command::new("dbus-send")
            .args([
                "--session",
                "--print-reply",
                "--dest=org.freedesktop.FileManager1",
                "--type=method_call",
                "/org/freedesktop/FileManager1",
                "org.freedesktop.FileManager1.ShowItems",
            ])
            .arg(format!("array:string:{uri}"))
            .arg("string:")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if selected {
            return Ok(());
        }
        let dir = path.parent().unwrap_or(path);
        let status = std::process::Command::new("xdg-open")
            .arg(dir)
            .status()
            .map_err(failed)?;
        if status.success() {
            Ok(())
        } else {
            Err(format!(
                "{} をフォルダで表示できませんでした",
                path.display()
            ))
        }
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
fn file_uri(path: &Path) -> String {
    let mut uri = String::from("file://");
    for byte in path.to_string_lossy().as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                uri.push(*byte as char)
            }
            _ => uri.push_str(&format!("%{byte:02X}")),
        }
    }
    uri
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: u64, url: &str, path: &str, state: State) -> Item {
        Item {
            id,
            url: url.into(),
            path: path.into(),
            kind: Kind::File,
            state,
            received: 0,
            total: None,
            started_at: 0,
            seen: false,
            missing: false,
            waiting: false,
        }
    }

    #[::core::prelude::v1::test]
    fn pdf_names_drop_characters_files_cannot_have() {
        assert_eq!(pdf_name("a/b: c?"), "a_b_ c_.pdf");
        assert_eq!(pdf_name("  "), "ページ.pdf");
        assert_eq!(pdf_name("族であ.PDF"), "族であ.PDF");
        assert_eq!(pdf_name("時ばか. "), "時ばか.pdf");
        let long = "あ".repeat(300);
        assert_eq!(pdf_name(&long).chars().count(), MAX_NAME_CHARS + 4);
    }

    #[::core::prelude::v1::test]
    fn a_name_the_browser_numbered_goes_back_to_the_original() {
        let from = tempfile::tempdir().unwrap();
        let to = tempfile::tempdir().unwrap();
        std::fs::write(from.path().join("q7xk2mvp.md"), b"x").unwrap();
        assert_eq!(
            target_in(to.path(), URL, &from.path().join("q7xk2mvp (1).md")),
            Target {
                path: to.path().join("q7xk2mvp.md"),
                taken: false,
            }
        );
        std::fs::write(from.path().join("q7xk2mvp (1).md"), b"x").unwrap();
        assert_eq!(
            target_in(to.path(), URL, &from.path().join("q7xk2mvp (2).md")).path,
            to.path().join("q7xk2mvp.md")
        );
        std::fs::write(from.path().join("q7xk2mvp.tar.gz"), b"x").unwrap();
        assert_eq!(
            target_in(to.path(), URL, &from.path().join("q7xk2mvp (1).tar.gz")).path,
            to.path().join("q7xk2mvp.tar.gz")
        );
    }

    const URL: &str = "https://ij8nrifm.example/q7xk2mvp?n=3";

    #[::core::prelude::v1::test]
    fn a_name_that_came_with_a_number_keeps_it() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            target_in(dir.path(), URL, &dir.path().join("q7xk2mvp (1).md")),
            Target {
                path: dir.path().join("q7xk2mvp (1).md"),
                taken: false,
            }
        );
        std::fs::write(dir.path().join("q7xk2mvp.md"), b"x").unwrap();
        assert_eq!(
            target_in(dir.path(), URL, &dir.path().join("q7xk2mvp (2).md")).path,
            dir.path().join("q7xk2mvp (2).md")
        );
        assert_eq!(
            target_in(
                dir.path(),
                "https://ij8nrifm.example/f/q7xk2mvp%20(1).md#top",
                &dir.path().join("q7xk2mvp (1).md")
            ),
            Target {
                path: dir.path().join("q7xk2mvp (1).md"),
                taken: false,
            }
        );
    }

    #[::core::prelude::v1::test]
    fn a_taken_name_waits_outside_the_folder_with_the_same_name() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("q7xk2mvp.md"), b"x").unwrap();
        let first = target_in(dir.path(), URL, &dir.path().join("q7xk2mvp (1).md"));
        let second = target_in(dir.path(), URL, &dir.path().join("q7xk2mvp.md"));
        for target in [&first, &second] {
            assert!(target.taken);
            assert!(target.path.starts_with(holding_dir()));
            assert_eq!(target.path.file_name().unwrap(), "q7xk2mvp.md");
        }
        assert_ne!(first.path, second.path);
        assert_eq!(std::fs::read(dir.path().join("q7xk2mvp.md")).unwrap(), b"x");
    }

    #[::core::prelude::v1::test]
    fn the_finish_finds_the_download_by_path_then_by_the_oldest_url() {
        let items = vec![
            item(3, "https://x/a", "/d/a (1).zip", State::Running),
            item(2, "https://x/b", "/d/b.zip", State::Running),
            item(1, "https://x/a", "/d/a.zip", State::Running),
        ];
        assert_eq!(
            finished_at(&items, "https://x/a", Some(Path::new("/d/a (1).zip"))),
            Some(0)
        );
        assert_eq!(finished_at(&items, "https://x/a", None), Some(2));
        assert_eq!(finished_at(&items, "https://x/b", None), Some(1));
        assert_eq!(finished_at(&items, "https://x/c", None), None);
        let done = vec![item(1, "https://x/a", "/d/a.zip", State::Done)];
        assert_eq!(
            finished_at(&done, "https://x/a", None),
            None,
            "2 は書生という"
        );
        let again = vec![
            item(2, "https://x/a", "/d/a (1).zip", State::Running),
            item(1, "https://x/a", "/d/a.zip", State::Done),
        ];
        assert_eq!(
            finished_at(&again, "https://x/a", Some(Path::new("/d/a.zip"))),
            None
        );
        assert_eq!(
            finished_at(&again, "https://x/a", Some(Path::new("/d/other.zip"))),
            Some(0)
        );
    }

    #[::core::prelude::v1::test]
    fn a_download_cut_off_by_quitting_is_shown_as_failed() {
        let items = restored(vec![
            item(2, "https://x/a", "/d/a.zip", State::Running),
            item(1, "https://x/b", "/d/b.zip", State::Done),
        ]);
        assert!(matches!(items[0].state, State::Failed { .. }));
        assert_eq!(items[1].state, State::Done);
    }

    #[::core::prelude::v1::test]
    fn every_restored_download_stays_in_the_list() {
        let saved: Vec<Item> = (0..80)
            .map(|n| item(n, "https://q7xk2mvp.example/a", "/d/a.zip", State::Done))
            .collect();
        let items = restored(saved);
        assert_eq!(items.len(), 80);
        assert_eq!(items[79].id, 79);
    }

    #[::core::prelude::v1::test]
    fn the_list_survives_a_round_trip() {
        let mut a = item(1, "https://x/a", "/d/a.zip", State::Done);
        a.received = 10;
        a.total = Some(10);
        a.seen = true;
        let b = item(
            2,
            "https://x/b",
            "/d/b.pdf",
            State::Failed { reason: "x".into() },
        );
        let json = serde_json::to_string(&vec![a.clone(), b.clone()]).unwrap();
        let back: Vec<Item> = serde_json::from_str(&json).unwrap();
        assert_eq!(back, vec![a, b]);
    }

    #[::core::prelude::v1::test]
    fn the_detail_line_shows_the_size() {
        let mut a = item(1, "https://x/a", "/d/a.zip", State::Running);
        a.received = 1024;
        assert_eq!(a.detail(0), "1.0 KB");
        a.total = Some(2048);
        assert_eq!(a.detail(0), "1.0 KB / 2.0 KB");
        assert_eq!(a.ratio(), Some(0.5));
        a.state = State::Done;
        a.missing = true;
        assert_eq!(a.detail(0), "ファイルが見つかりません");
    }

    #[::core::prelude::v1::test]
    fn the_name_is_the_file_name_of_the_path() {
        let a = item(1, "https://x/a", "/d/q7xk2mvp.zip", State::Running);
        assert_eq!(a.name(), "q7xk2mvp.zip");
    }

    #[::core::prelude::v1::test]
    fn only_a_running_download_is_running() {
        let mut a = item(1, "https://x/a", "/d/a.zip", State::Running);
        assert!(a.running());
        a.state = State::Done;
        assert!(!a.running());
        a.state = State::Failed { reason: "x".into() };
        assert!(!a.running());
    }

    #[::core::prelude::v1::test]
    fn the_ratio_needs_a_known_total() {
        let mut a = item(1, "https://x/a", "/d/a.zip", State::Running);
        a.received = 300;
        assert_eq!(a.ratio(), None);
        a.total = Some(1200);
        assert_eq!(a.ratio(), Some(0.25));
        a.received = 1200;
        assert_eq!(a.ratio(), Some(1.0));
    }

    #[::core::prelude::v1::test]
    fn the_detail_line_follows_the_state() {
        let mut pdf = item(1, "https://x/a", "/d/a.pdf", State::Running);
        pdf.kind = Kind::Pdf;
        assert_eq!(pdf.detail(0), "PDF を作成中");
        pdf.waiting = true;
        assert_eq!(pdf.detail(0), "保存先の確認待ち");
        let mut done = item(2, "https://x/b", "/d/b.zip", State::Done);
        done.received = 2048;
        done.started_at = 0;
        let shown = done.detail(0);
        assert!(shown.starts_with("2.0 KB · "), "{shown}");
        let failed = item(
            3,
            "https://x/c",
            "/d/c.zip",
            State::Failed {
                reason: "q7xk2mvp".into(),
            },
        );
        assert_eq!(failed.detail(0), "q7xk2mvp");
    }

    #[::core::prelude::v1::test]
    fn the_size_on_disk_counts_the_partial_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("q7xk2mvp.zip");
        assert_eq!(partial_size(&path), None);
        std::fs::write(dir.path().join("q7xk2mvp.zip.crdownload"), vec![0u8; 300]).unwrap();
        assert_eq!(partial_size(&path), Some(300));
        std::fs::write(&path, vec![0u8; 500]).unwrap();
        assert_eq!(partial_size(&path), Some(500));
    }

    #[::core::prelude::v1::test]
    fn a_file_is_moved_to_the_chosen_place() {
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("a.zip");
        let to = dir.path().join("b.zip");
        std::fs::write(&from, b"q7xk2mvp").unwrap();
        move_file(&from, &to).unwrap();
        assert!(!from.exists());
        assert_eq!(std::fs::read(&to).unwrap(), b"q7xk2mvp");
    }

    #[cfg(not(any(windows, target_os = "macos")))]
    #[::core::prelude::v1::test]
    fn the_file_uri_escapes_what_is_not_plain() {
        assert_eq!(
            file_uri(Path::new("/d/q7xk2mvp 1.zip")),
            "file:///d/q7xk2mvp%201.zip"
        );
        assert_eq!(file_uri(Path::new("/d/国")), "file:///d/%E5%9B%BD");
    }

    #[::core::prelude::v1::test]
    fn a_restored_download_that_was_running_has_failed() {
        let items = vec![
            item(0, "https://x/a", "/d/a.zip", State::Done),
            item(1, "https://x/b", "/d/b.zip", State::Running),
        ];
        let kept = restored(items);
        assert_eq!(kept.len(), 2);
        assert_eq!(kept[0].state, State::Done);
        assert_eq!(
            kept[1].state,
            State::Failed {
                reason: "途中でアプリを終了しました".to_owned()
            }
        );
    }

    #[::core::prelude::v1::test]
    fn a_download_goes_to_the_folder_of_the_rules() {
        let dir = tempfile::tempdir().unwrap();
        download_rules::set_current(&Rules {
            folder: Some(dir.path().to_owned()),
            ..Rules::default()
        });
        let suggested = Path::new("/q7xk2mvp/a.zip");
        assert_eq!(
            download_target(URL, suggested),
            Target {
                path: dir.path().join("a.zip"),
                taken: false,
            }
        );
        std::fs::write(dir.path().join("a.zip"), b"q7xk2mvp").unwrap();
        let taken = download_target(URL, suggested);
        assert!(taken.taken && taken.path.starts_with(holding_dir()));
        assert_eq!(taken.path.file_name().unwrap(), "a.zip");
        let inside = dir.path().join("b.zip");
        assert_eq!(download_target(URL, &inside).path, inside);
        download_rules::set_current(&Rules::default());
        assert_eq!(download_rules::current(), Rules::default());
    }
}
