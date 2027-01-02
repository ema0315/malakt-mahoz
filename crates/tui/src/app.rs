use malakt_words::say;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Write;
use std::net::{Shutdown, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use malakt_ai::github;
use malakt_ai::keys::{self, KeyStore};
use malakt_ai::talk::{Decision, WaitingAct};
use malakt_core::act::{self, Act, Done};
use malakt_core::artifact::Info;
use malakt_core::bots::AiBot;
use malakt_core::chats;
use malakt_core::columns::{self, Column};
use malakt_core::defaults::with_item;
use malakt_core::folders::{self, Home};
use malakt_core::mention;
use malakt_core::notice::Notice;
use malakt_core::panes::{resize_step, Action, Dir, Keys, Layout, PaneId};
use malakt_core::pulse::Pulse;
use malakt_core::repeat::{self, Rule, Unit};
use malakt_core::{
    door, home, lock, settings, view, Comment, Person, Scope, Status, Store, Task, Workspace,
};
use malakt_term::keys::{Action as Press, Button};
use malakt_term::{Profile, Terminal};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::Rect;
use ratatui::{TerminalOptions, Viewport};
use serde_json::{json, Value};

use malakt_ai::chatgpt;

use crate::agents::{self, Found, Shells};
use crate::ai_rows;
use crate::ai_rows::SigningIn;
use crate::bot::{self, Chat, Minds, Picked, State};
use crate::calls::{self, Call};
use crate::desk::Desk;
use crate::dots::{Album, Grain};
use crate::editor::Editor;
use crate::errand::{Errands, Told};
use crate::filter::{self, Filtering};
use crate::head::{self, Head};
use crate::history::History;
use crate::landing::Landing;
use crate::lookup::{self, Answered, Listed, Lookups, Want};
use crate::manage::{self, Change, Manage, Page};
use crate::meter::{self, Meters};
use crate::model::{self, Around, Chooser, Known, Next};
use crate::notices::{self, NoticeList};
use crate::pages;
use crate::react::{self, React};
use crate::seat::{self, Seat};
use crate::shared::{
    self, Setting, AUTONOMY, AUTO_LOCK, COORDINATOR, DOTS, EFFORT, KEY, LOCK_ON, NEW_RULE,
    PANE_KEYS,
};
use crate::side::{self, Named, Naming};
use crate::wire::{self, Refusal, Sent};
use crate::{draw, link, shell};

pub enum Msg {
    Join(u64, TcpStream, (u16, u16), f32),
    Leave(u64),
    Input(u64, Event),
    Unlock(u64, Result<(), Refusal>),
    Shell,
    Bot(String),
    Fault(String),
    Errand(Told),
    Keyed(Vec<malakt_ai::Provider>),
    Found(Found),
    Github(Option<String>),
    ChatGpt(Result<(), String>),
    Listed(Want, Listed),
    Desk(Value),
    DeskGone,
    Busy(TcpStream),
    Stop,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Owner {
    LockOn,
    Change(Change),
}

#[derive(Clone, PartialEq, Debug)]
pub struct Verifying {
    of: Owner,
    asked: bool,
}

#[derive(Clone, PartialEq)]
pub enum Place {
    All,
    Unfiled,
    Workspace(String),
}

#[derive(Clone, PartialEq)]
pub enum Go {
    Tasks(Place),
    Bot(String),
    Shell(u32),
    NewShell,
    NewWorkspace,
    NewBot,
    Home,
    Notices,
    Pages,
    Chat(String),
    Task(String),
    Settings,
    Outside(&'static str),
}

#[derive(Clone)]
pub enum Spot {
    Go(Go),
    Row(PaneId, usize),
    Tab(PaneId),
    Head,
    Fold(String),
    Link(String),
    Say(PaneId, String),
    Waiting(PaneId, u64, WaitingAct),
    Call(PaneId, usize),
}

#[derive(PartialEq)]
pub enum Typing {
    None,
    Task,
    Search,
    Comment,
    Title(String),
    Due(String),
    Start(String),
    Description(String),
    Estimate(String),
    Subtask(String),
    Reply { task: String, root: String },
    Edit(String),
    Choose(Picking),
    Instruction(String),
    Filter(Filtering),
}

#[derive(Clone, Copy, PartialEq)]
pub enum Of {
    Assignee,
    Label,
    Place,
    Delete,
    Percent,
    Repeat,
    RepeatEvery,
    RepeatDays,
    RepeatTime,
    Url,
    Parent,
}

const WORKDAYS: &str = "workdays";
const EVERY: &str = "every";
const DAYS: &str = "weekdays";
const TIME: &str = "time";
const INSTRUCTION: &str = "instruction";

const KEEP: &str = "keep";
const UNLINK: &str = "unlink";
const DELETE: &str = "delete";

#[derive(PartialEq)]
pub struct Choice {
    pub value: String,
    pub name: String,
    pub on: bool,
    pub new: bool,
}

#[derive(PartialEq)]
pub struct Picking {
    pub task: String,
    pub of: Of,
    pub options: Vec<(String, String, bool)>,
    pub at: usize,
    pub about: Vec<&'static str>,
    pub asked: String,
}

impl Picking {
    fn read(store: &Store, task: &str, of: Of, here: Option<&str>) -> malakt_core::Result<Self> {
        let task = store.task(task)?;
        let mut about = Vec::new();
        let mut asked = String::new();
        let workspace = task.workspace_id.as_deref();
        let options = match of {
            Of::Assignee => store
                .people_for(workspace, &task.assignee_ids)?
                .into_iter()
                .map(|p| {
                    let on = task.assignee_ids.contains(&p.id);
                    (p.id, p.name, on)
                })
                .collect(),
            Of::Label => {
                let mut all =
                    store.categories(workspace.map_or(Scope::Unfiled, Scope::Workspace))?;
                let own = task.categories.iter().filter(|own| !all.contains(own));
                let own: Vec<String> = own.cloned().collect();
                all.extend(own);
                all.into_iter()
                    .map(|name| {
                        let on = task.categories.contains(&name);
                        (name.clone(), name, on)
                    })
                    .collect()
            }
            Of::Place => {
                let workspaces = store.workspaces()?;
                let paths = view::workspace_paths(&workspaces);
                let mut all: Vec<(String, String, bool)> = workspaces
                    .iter()
                    .map(|w| {
                        let on = task.workspace_id.as_deref() == Some(w.id.as_str());
                        let name = paths.get(w.id.as_str()).cloned().unwrap_or_default();
                        (w.id.clone(), name, on)
                    })
                    .collect();
                all.sort_by(|a, b| a.1.cmp(&b.1));
                let unfiled = say!("未所属").to_owned();
                all.insert(0, (String::new(), unfiled, task.workspace_id.is_none()));
                all
            }
            Of::Percent => [0u8, 25, 50, 75, 100]
                .into_iter()
                .map(|v| (v.to_string(), format!("{v}%"), task.percent == v))
                .collect(),
            Of::Url => task
                .urls
                .iter()
                .map(|url| (url.clone(), url.clone(), true))
                .collect(),
            Of::Repeat => {
                let now = store.repeat(&task.id)?.map(|r| r.rule);
                let on = |unit: Unit, workdays: bool| {
                    now.as_ref().is_some_and(|r| {
                        r.unit == unit
                            && r.every == 1
                            && (r.weekdays == repeat::WORKDAYS) == workdays
                    })
                };
                let mut all = vec![(String::new(), say!("なし").to_owned(), now.is_none())];
                for unit in Unit::ALL {
                    let name = repeat::every_label(unit, 1);
                    all.push((unit.as_str().to_owned(), name, on(unit, false)));
                    if unit == Unit::Day {
                        let name = say!("平日").to_owned();
                        all.push((WORKDAYS.into(), name, on(Unit::Week, true)));
                    }
                }
                if let Some(rule) = &now {
                    all.push((EVERY.into(), say!("間隔").into(), false));
                    if rule.unit == Unit::Week {
                        all.push((DAYS.into(), say!("曜日").into(), false));
                    }
                    all.push((TIME.into(), say!("時刻").into(), false));
                    all.push((INSTRUCTION.into(), say!("AI への指示").into(), false));
                }
                all
            }
            Of::RepeatEvery => store.repeat(&task.id)?.map_or_else(Vec::new, |r| {
                let rule = r.rule;
                let all = rule.unit.choices().iter().copied();
                all.map(|every| {
                    let name = repeat::every_label(rule.unit, every);
                    (every.to_string(), name, rule.every == every)
                })
                .collect()
            }),
            Of::RepeatDays => store.repeat(&task.id)?.map_or_else(Vec::new, |r| {
                let days = r.rule.weekdays;
                let mut all: Vec<(String, String, bool)> = (0u8..)
                    .zip(repeat::WEEKDAYS)
                    .map(|(day, name)| {
                        let name = say!("{name}曜", name = malakt_words::tell(name));
                        (day.to_string(), name, days.contains(&day))
                    })
                    .collect();
                let workdays = days == repeat::WORKDAYS;
                all.push((WORKDAYS.into(), say!("平日").into(), workdays));
                all
            }),
            Of::RepeatTime => store.repeat(&task.id)?.map_or_else(Vec::new, |r| {
                let now = r.rule.time.unwrap_or_else(|| "00:00".into());
                repeat::HOURS
                    .into_iter()
                    .map(|hour| {
                        let time = format!("{hour:02}:00");
                        let on = now == time;
                        (time, format!("{hour}:00"), on)
                    })
                    .collect()
            }),
            Of::Parent => {
                let tasks =
                    store.listed_tasks(workspace.map_or(Scope::Unfiled, Scope::Workspace))?;
                let mut inside = HashSet::from([task.id.clone()]);
                loop {
                    let before = inside.len();
                    for t in tasks.iter() {
                        if t.parent_id.as_ref().is_some_and(|p| inside.contains(p)) {
                            inside.insert(t.id.clone());
                        }
                    }
                    if inside.len() == before {
                        break;
                    }
                }
                let none = say!("なし").to_owned();
                let mut all = vec![(String::new(), none, task.parent_id.is_none())];
                all.extend(tasks.iter().filter(|t| !inside.contains(&t.id)).map(|t| {
                    let on = task.parent_id.as_deref() == Some(t.id.as_str());
                    (t.id.clone(), t.title.clone(), on)
                }));
                all
            }
            Of::Delete => {
                asked = say!("{n} 件のタスクを削除します。元に戻せません。", n = 1);
                let mut all = vec![(KEEP.into(), say!("キャンセル").into(), false)];
                if here.is_some() && !task.linked_workspace_ids.is_empty() {
                    about.push(say!(
                        "ほかのワークスペースと同期しているタスクがあります。削除すると、すべてのワークスペースから消えます。"
                    ));
                    let unlink = say!("このワークスペースから外す");
                    all.push((UNLINK.into(), unlink.into(), false));
                }
                all.push((DELETE.into(), say!("削除する").into(), false));
                all
            }
        };
        Ok(Self {
            about,
            asked,
            task: task.id,
            of,
            options,
            at: 0,
        })
    }

    pub fn shown(&self, query: &str) -> Vec<Choice> {
        let query = match self.of {
            Of::Delete => "",
            _ => query.trim(),
        };
        let low = query.to_lowercase();
        let mut shown: Vec<Choice> = self
            .options
            .iter()
            .filter(|(_, name, _)| name.to_lowercase().contains(&low))
            .map(|(value, name, on)| Choice {
                value: value.clone(),
                name: name.clone(),
                on: *on,
                new: false,
            })
            .collect();
        let known = self.options.iter().any(|(_, name, _)| name == query);
        if matches!(self.of, Of::Label | Of::Url) && !query.is_empty() && !known {
            shown.push(Choice {
                value: query.to_owned(),
                name: query.to_owned(),
                on: false,
                new: true,
            });
        }
        shown
    }

    fn act(&self, store: &Store, query: &str, here: Option<&str>) -> Option<Act> {
        let choice = self.shown(query).into_iter().nth(self.at)?;
        let id = self.task.clone();
        Some(match self.of {
            Of::Assignee => Act::Person {
                id,
                person: choice.value,
            },
            Of::Label if choice.on => Act::RemoveLabel {
                id,
                text: choice.value,
            },
            Of::Label => Act::AddLabel {
                id,
                text: choice.value,
            },
            Of::Place => Act::Move {
                ids: vec![id],
                workspace: Some(choice.value).filter(|w| !w.is_empty()),
            },
            Of::Percent => Act::Percent {
                id,
                value: choice.value.parse().ok()?,
            },
            Of::Url if choice.on => Act::RemoveUrl {
                id,
                text: choice.value,
            },
            Of::Url => Act::AddUrl {
                id,
                text: choice.value,
            },
            Of::Repeat if choice.on => return None,
            Of::Repeat => {
                let task = store.task(&id).ok()?;
                let from = repeat::anchor(&task, &view::now());
                let rule = match choice.value.as_str() {
                    WORKDAYS => Some(Rule::workdays(&from)),
                    unit => Unit::parse(unit).map(|unit| Rule::of(unit, &from)),
                };
                let time = store.repeat(&id).ok()?.and_then(|r| r.rule.time);
                let rule = rule.map(|rule| Rule { time, ..rule });
                Act::Repeat { id, rule }
            }
            Of::RepeatEvery | Of::RepeatDays | Of::RepeatTime => {
                let mut rule = store.repeat(&id).ok()??.rule;
                match self.of {
                    Of::RepeatEvery => rule.every = choice.value.parse().ok()?,
                    Of::RepeatTime => {
                        rule.time = Some(choice.value).filter(|t| t != "00:00");
                    }
                    _ if choice.value == WORKDAYS => rule.weekdays = repeat::WORKDAYS.to_vec(),
                    _ => {
                        let day = choice.value.parse().ok()?;
                        if rule.weekdays == [day] {
                            return None;
                        }
                        rule.weekdays = with_item(&rule.weekdays, &day, !choice.on);
                    }
                }
                Act::Repeat {
                    id,
                    rule: Some(rule),
                }
            }
            Of::Parent => Act::Parent {
                id,
                parent: Some(choice.value).filter(|p| !p.is_empty()),
            },
            Of::Delete => match choice.value.as_str() {
                DELETE => Act::DeleteTasks { ids: vec![id] },
                UNLINK => Act::UnlinkTasks {
                    ids: vec![id],
                    workspace: here?.to_owned(),
                },
                _ => return None,
            },
        })
    }
}

pub struct Cursor<T> {
    pub at: usize,
    held: Option<T>,
}

impl<T> Default for Cursor<T> {
    fn default() -> Self {
        Self { at: 0, held: None }
    }
}

impl<T: Clone + PartialEq> Cursor<T> {
    pub fn on(&self, all: &[T]) -> Option<usize> {
        let held = self.held.as_ref()?;
        all.iter().position(|one| one == held)
    }

    pub fn choose(&mut self, ix: usize, all: &[T]) {
        self.at = ix.min(all.len().saturating_sub(1));
        self.held = all.get(self.at).cloned();
    }

    pub fn step(&mut self, up: bool, all: &[T]) {
        let next = match (self.on(all), up) {
            (Some(ix), false) => ix + 1,
            (None, false) => self.at,
            (on, true) => on.unwrap_or(self.at).saturating_sub(1),
        };
        self.choose(next, all);
    }

    fn follow(&mut self, all: &[T]) {
        match self.on(all) {
            Some(ix) => self.at = ix,
            None if self.held.is_none() => self.choose(self.at, all),
            None => self.at = self.at.min(all.len()),
        }
    }
}

pub enum Entry {
    Folder {
        id: String,
        name: String,
        depth: usize,
        count: usize,
        open: bool,
    },
    Task {
        task: Arc<Task>,
        depth: usize,
    },
}

impl Entry {
    fn id(&self) -> &str {
        match self {
            Self::Folder { id, .. } => id,
            Self::Task { task, .. } => &task.id,
        }
    }
}

#[derive(Default)]
pub struct Related {
    pub parent: Option<String>,
    pub repeat: Option<String>,
    pub instruction: Option<String>,
    pub subtasks: Vec<(Status, String)>,
    pub attached: Vec<String>,
}

pub struct TaskList {
    pub place: Place,
    pub rows: Vec<Entry>,
    pub empty: &'static str,
    pub counts: view::Counts,
    folded_out: HashSet<String>,
    pub(crate) cursor: Cursor<String>,
    pub query: view::ListQuery,
    listing: view::Listing,
    pub typing: Typing,
    pub editor: Editor,
    pub open: Option<(Task, Vec<Comment>)>,
    pub related: Related,
    pub comment: Option<String>,
}

pub enum Pane {
    Pick {
        query: Editor,
        cursor: Cursor<Go>,
    },
    Tasks(Box<TaskList>),
    Bot {
        chat: String,
        editor: Editor,
        back: usize,
        link: Option<usize>,
        picked: Picked,
        chooser: Option<Box<Chooser>>,
        history: Option<Box<History>>,
        react: Option<Box<React>>,
    },
    Shell(u32),
    Notices(Box<NoticeList>),
    Home(Landing),
    Pages(Option<String>),
    Settings {
        at: usize,
        bot: Option<String>,
        editor: Option<Editor>,
        page: Option<Box<Manage>>,
    },
}

impl Pane {
    fn bot(chat: String) -> Self {
        Pane::Bot {
            chat,
            editor: Editor::default(),
            back: 0,
            link: None,
            picked: None,
            chooser: None,
            history: None,
            react: None,
        }
    }

    fn pick() -> Self {
        Self::Pick {
            query: Editor::default(),
            cursor: Cursor {
                at: 0,
                held: Some(Go::Tasks(Place::All)),
            },
        }
    }
}

#[derive(Default)]
struct Drafts {
    bots: Vec<(Option<PaneId>, String, Editor)>,
    lists: Vec<(PaneId, Box<TaskList>)>,
}

#[derive(Clone, PartialEq)]
pub enum Unlock {
    Closed(Option<Refusal>),
    Asking,
    Open,
}

pub struct Tab {
    pub terminal: Terminal,
    pub name: String,
}

pub const DOCK: PaneId = PaneId::MAX;
const QUIT_WAIT: Duration = Duration::from_secs(2);
const BUSY_TICK: Duration = Duration::from_millis(120);
const LOOK: Duration = Duration::from_millis(250);
const IDLE_TICK: Duration = Duration::from_secs(1);

type SignOut = dyn Fn(&dyn KeyStore) -> Result<(), String> + Send + Sync;

pub struct App {
    pub store: Store,
    db: PathBuf,
    minds: Minds,
    out: Sender<Msg>,
    pub locked: bool,
    pub unlock: Unlock,
    auto_lock: Option<u32>,
    gate: lock::Gate,
    lockable: bool,
    seen_by_someone: bool,
    used_at: i64,
    verifying: Option<Verifying>,
    pub(crate) copying: Option<String>,
    pub app_open: bool,
    desk: Option<Desk>,
    sent: HashMap<u64, (String, String)>,
    added: HashMap<u64, (String, String)>,
    edited: HashMap<u64, usize>,
    choosing: HashSet<u64>,
    reacting: HashSet<u64>,
    serving: std::collections::HashSet<u64>,
    keyed: Option<Vec<malakt_ai::Provider>>,
    keychain: Arc<dyn KeyStore>,
    profiles: Option<Vec<Profile>>,
    removing_service: Option<malakt_ai::Provider>,
    github: Option<Option<String>>,
    signing: Option<SigningIn>,
    sign_out: Arc<SignOut>,
    pub meters: Meters,
    found: Option<Found>,
    lookups: Lookups,
    talked: Option<String>,
    pub docked: bool,
    pub layout: Layout,
    pub panes: HashMap<PaneId, Pane>,
    drafts: Drafts,
    pub chats: BTreeMap<String, Chat>,
    pub shells: BTreeMap<u32, Tab>,
    next_shell: u32,
    pub notices: Vec<Notice>,
    pub unread: u32,
    pub pages: Vec<Info>,
    pub workspaces: Vec<Workspace>,
    pub counts: HashMap<String, u32>,
    pub bots: Vec<AiBot>,
    pub main_bot: Option<String>,
    pub album: Album,
    pub grain: Option<Grain>,
    pub listed: Vec<Setting>,
    unfolded: bool,
    pub tall: f32,
    pub people: Vec<Person>,
    pub columns: Vec<Column>,
    pub time_standard: malakt_core::timing::Basis,
    pub due_format: view::DueFormat,
    pub keys: Keys,
    pub skills: Vec<Call>,
    homes: Vec<Home>,
    pub head: Head,
    pub choosing_head: bool,
    pub prefix: bool,
    pub resizing: bool,
    pub help: bool,
    pub quit_asked: Option<Instant>,
    pub sidebar: bool,
    pub folded: HashSet<String>,
    pub naming: Option<Naming>,
    pub(crate) sorting: (view::Sort, bool),
    pub(crate) filters: view::KeptFilters,
    sorted: bool,
    pub notice: Option<String>,
    pub spots: Vec<(Rect, Spot)>,
    pub area: Rect,
    pub inner: HashMap<PaneId, Rect>,
    dragged: Option<Vec<bool>>,
    pressed: Option<PaneId>,
    pub tick: usize,
    seen: i64,
    pulse: Pulse,
    minute: String,
    errands: Errands,
}

impl App {
    pub fn new(db: &Path, homes: Vec<Home>, out: Sender<Msg>) -> malakt_core::Result<Self> {
        let mut store = Store::open(db)?;
        malakt_plugins::languages::speak_own(&store, malakt_words::os_locale().as_deref());
        store.ensure_self()?;
        let keys = Keys::from_code(&store.setting("panes.keys")?.unwrap_or_default());
        let mut app = Self {
            store,
            db: db.to_owned(),
            minds: Minds::new(db, homes.clone(), out.clone())?,
            skills: Vec::new(),
            homes,
            out,
            locked: true,
            unlock: Unlock::Closed(None),
            auto_lock: None,
            gate: lock::Gate::default(),
            lockable: false,
            seen_by_someone: false,
            used_at: 0,
            verifying: None,
            copying: None,
            app_open: false,
            desk: None,
            sent: HashMap::new(),
            added: HashMap::new(),
            edited: HashMap::new(),
            choosing: HashSet::new(),
            reacting: HashSet::new(),
            serving: Default::default(),
            keyed: None,
            keychain: Arc::new(keys::Keychain),
            profiles: None,
            removing_service: None,
            github: None,
            signing: None,
            sign_out: Arc::new(chatgpt::sign_out_online),
            meters: Meters::default(),
            found: None,
            lookups: Lookups::default(),
            talked: None,
            docked: false,
            layout: Layout::default(),
            panes: HashMap::new(),
            drafts: Drafts::default(),
            chats: BTreeMap::new(),
            shells: BTreeMap::new(),
            next_shell: 1,
            notices: Vec::new(),
            unread: 0,
            pages: Vec::new(),
            workspaces: Vec::new(),
            counts: HashMap::new(),
            bots: Vec::new(),
            main_bot: None,
            album: Album::default(),
            grain: None,
            tall: 2.,
            people: Vec::new(),
            columns: Vec::new(),
            time_standard: Default::default(),
            due_format: view::DueFormat::default(),
            keys,
            listed: Vec::new(),
            unfolded: false,
            head: Head::default(),
            choosing_head: false,
            prefix: false,
            resizing: false,
            help: false,
            quit_asked: None,
            sidebar: true,
            folded: HashSet::new(),
            naming: None,
            sorting: Default::default(),
            filters: Default::default(),
            sorted: false,
            notice: None,
            spots: Vec::new(),
            area: Rect::default(),
            inner: HashMap::new(),
            dragged: None,
            pressed: None,
            tick: 0,
            seen: -1,
            pulse: Pulse::default(),
            minute: String::new(),
            errands: Errands::default(),
        };
        app.panes
            .insert(0, Pane::Tasks(Box::new(TaskList::of(Place::All))));
        for chat in Chat::left_waiting(&app.store)? {
            app.chats.insert(malakt_core::new_id(), chat);
        }
        app.refresh()?;
        app.note(Ok(()));
        Ok(app)
    }

    pub fn me(&self) -> Option<String> {
        self.people.iter().find(|p| p.is_self).map(|p| p.id.clone())
    }

    fn refresh(&mut self) -> malakt_core::Result<()> {
        let was_open = std::mem::replace(&mut self.app_open, home::held(&self.db));
        if was_open != self.app_open {
            self.meters.app_changed();
        }
        if self.app_open {
            self.errands.app_opened();
        }
        for chat in self.chats.values_mut() {
            if chat.waiting && !chat.busy() && !self.app_open {
                if let Err(error) = chat.save(&mut self.store, &self.db) {
                    self.notice = Some(say!("会話を保存できませんでした。{error}", error));
                }
            }
        }
        self.lockable = lock::is_enabled(&self.store)?;
        let now = malakt_core::now_ms() / 1000;
        let open = self.unlock == Unlock::Open;
        match self.gate.turned(&self.store, open, now)? {
            _ if !self.lockable => self.unlock = Unlock::Open,
            Some(false) => self.unlock = Unlock::Closed(None),
            Some(true) if self.app_open && self.seen_by_someone => self.unlock = Unlock::Open,
            _ => {}
        }
        self.auto_lock = lock::auto_after(&self.store)?;
        self.locked = self.unlock != Unlock::Open;
        if self.locked {
            self.forget_secrets();
            return Ok(());
        }
        self.workspaces = self.store.workspaces()?;
        self.notices = self.store.notices(notices::SHOWN)?;
        self.unread = self.store.unread_notice_count()?;
        self.pages = self.store.artifacts()?;
        self.counts = self.store.open_task_counts()?;
        let seen = self.store.data_version()?;
        self.bots = self.store.ai_bots()?;
        self.main_bot = self.store.main_ai_bot().ok().map(|bot| bot.id);
        let sort = self.store.setting(filter::SORT)?;
        let descending = self.store.setting(filter::DESCENDING)?;
        self.sorting = filter::sorting(sort.as_deref(), descending.as_deref());
        self.filters = self.store.kept_filters()?;
        if !std::mem::replace(&mut self.sorted, true) {
            for pane in self.panes.values_mut() {
                if let Pane::Tasks(list) = pane {
                    (list.query.sort, list.query.descending) = self.sorting;
                    self.filters.put(&mut list.query);
                }
            }
        }
        self.folded = side::folded(&self.store.setting(side::FOLDED)?.unwrap_or_default());
        self.album.load(&self.store, &self.bots);
        self.grain = Grain::of(&self.store.setting("tui.dots")?.unwrap_or_default());
        self.people = self.store.people()?;
        self.columns = columns::shown(&self.store)?;
        self.time_standard = self.store.time_basis_standard()?;
        let due_format = self.store.setting(settings::DUE_FORMAT)?;
        self.due_format = view::DueFormat::from_key(due_format.as_deref());
        self.head = Head::from_setting(self.store.setting(head::SETTING)?);
        self.keys = Keys::from_code(&self.store.setting("panes.keys")?.unwrap_or_default());
        let me = self.me();
        for pane in self.panes.values_mut() {
            match pane {
                Pane::Tasks(list) => {
                    if let view::AssigneeFilter::Person(id) = &list.query.assignee {
                        if !self.people.iter().any(|p| p.id == *id) {
                            list.query.assignee = view::AssigneeFilter::All;
                        }
                    }
                    list.read(&self.store, me.as_deref())?
                }
                Pane::Home(home) => home.read(&self.store, me.as_deref())?,
                _ => {}
            }
        }
        for chat in self.chats.values_mut() {
            chat.reread(&self.store)?;
        }
        malakt_plugins::languages::speak_own(&self.store, malakt_words::os_locale().as_deref());
        self.list_settings()?;
        let mut server = false;
        for pane in self.panes.values_mut() {
            if let Pane::Settings {
                page: Some(page), ..
            } = pane
            {
                page.app = self.app_open;
                server |= page.of == Page::Http;
                page.read(&mut self.store)?;
            }
        }
        if server && self.app_open {
            self.ask_server();
        }
        self.seen = seen;
        Ok(())
    }

    fn list_settings(&mut self) -> malakt_core::Result<()> {
        let bot = self.ai_bot(None).map(|bot| bot.name.clone());
        let mut listed = shared::entries(&mut self.store, bot.as_deref(), self.unfolded)?;
        let shown = self
            .panes
            .values()
            .any(|pane| matches!(pane, Pane::Settings { .. }));
        let keychain = shown.then_some(&*self.keychain);
        if shown && self.profiles.is_none() {
            self.profiles = Some(malakt_term::profile::detect());
        }
        ai_rows::fill(
            &mut listed,
            &self.store,
            &self.seat(None),
            keychain,
            self.profiles.as_deref().unwrap_or_default(),
            self.removing_service == Some(self.seat(None).provider),
        )?;
        if shown && self.seat(None).provider == malakt_ai::Provider::ChatGpt {
            ai_rows::fill_chatgpt(&mut listed, &*self.keychain, self.signing.as_ref());
        }
        self.listed = listed;
        self.follow_edited_row();
        Ok(())
    }

    fn follow_edited_row(&mut self) {
        let provider = self.seat(None).provider.full_label();
        for pane in self.panes.values_mut() {
            let Pane::Settings { at, editor, .. } = pane else {
                continue;
            };
            let Some((key, of)) = editor.as_ref().and_then(|e| e.row.as_ref()) else {
                continue;
            };
            let found = self.listed.iter().position(|e| e.key == *key);
            match found.filter(|_| *of == provider) {
                Some(row) => *at = row,
                None => *editor = None,
            }
        }
    }

    fn lock(&mut self) {
        if self.lockable {
            self.forget_secrets();
            self.unlock = Unlock::Closed(None);
            let done = self.gate.lock(&mut self.store);
            self.note(done);
        }
    }

    fn joined(&mut self) {
        self.seen_by_someone = true;
        self.verifying = None;
        self.quit_asked = None;
        self.gate = lock::Gate::default();
        self.unlock = Unlock::Closed(None);
        self.used_at = malakt_core::now_ms() / 1000;
        self.note(Ok(()));
    }

    fn left(&mut self) {
        self.seen_by_someone = false;
        self.verifying = None;
        self.forget_secrets();
        let alone = self.lockable && self.unlock == Unlock::Open && !home::held(&self.db);
        self.unlock = Unlock::Closed(None);
        let done = match alone {
            true => self.gate.leave(&mut self.store),
            false => Ok(()),
        };
        self.note(done);
    }

    fn keep_open(&mut self, now: i64) {
        if !self.lockable || !self.seen_by_someone || self.unlock != Unlock::Open {
            return;
        }
        let kept = self.gate.share_use(&mut self.store, self.used_at);
        let used = kept.as_ref().map_or(self.used_at, |at| *at);
        let idle = |minutes| lock::idle_long_enough(used, now, minutes);
        if self.auto_lock.is_some_and(idle) {
            return self.lock();
        }
        if let Err(error) = kept.and_then(|_| self.gate.keep_open(&mut self.store, now)) {
            self.notice = Some(error.to_string());
        }
    }

    fn want_owner(&mut self, of: Owner) {
        if self.verifying.is_none() {
            self.verifying = Some(Verifying { of, asked: false });
        }
    }

    fn asks_owner(&mut self) -> Option<&'static str> {
        let waiting = self.verifying.as_mut().filter(|v| !v.asked)?;
        waiting.asked = true;
        Some(match &waiting.of {
            Owner::LockOn => say!("ロックを有効にする"),
            Owner::Change(change) => change.asked(),
        })
    }

    fn verified(&mut self, of: Owner, answer: Result<(), Refusal>) {
        match answer {
            Ok(()) => {
                let now = malakt_core::now_ms() / 1000;
                self.used_at = now;
                match of {
                    Owner::LockOn => {
                        let done = self.write(lock::enable);
                        self.note(done);
                        self.keep_open(now);
                    }
                    Owner::Change(change) => self.apply(&change),
                }
            }
            Err(Refusal::NoPasskey) => {
                self.notice = Some(say!("この端末にはパスキーがありません").into());
            }
            Err(Refusal::Other(why)) => self.notice = Some(why),
        }
    }

    fn apply(&mut self, change: &Change) {
        match change.run(&mut self.store) {
            Ok(done) => {
                for pane in self.panes.values_mut() {
                    if let Pane::Settings {
                        page: Some(page), ..
                    } = pane
                    {
                        if page.shows(&change.id) {
                            page.took(&done);
                        }
                    }
                }
                self.note(Ok(()));
            }
            Err(error) => self.note(Err(error)),
        }
    }

    fn forget_secrets(&mut self) {
        for pane in self.panes.values_mut() {
            if let Pane::Settings {
                page: Some(page), ..
            } = pane
            {
                page.forget_secret();
            }
        }
    }

    fn unlocked(&mut self, answer: Result<(), Refusal>) {
        if let Some(waiting) = self.verifying.take_if(|v| v.asked) {
            return self.verified(waiting.of, answer);
        }
        if self.unlock != Unlock::Asking {
            return;
        }
        self.used_at = malakt_core::now_ms() / 1000;
        self.unlock = match answer {
            Ok(()) => Unlock::Open,
            Err(why) => Unlock::Closed(Some(why)),
        };
        self.note(Ok(()));
    }

    pub(crate) fn note(&mut self, done: malakt_core::Result<()>) {
        if let Err(error) = done.and_then(|()| self.refresh()) {
            self.notice = Some(error.to_string());
        }
    }

    fn saved(&mut self, done: Result<(), String>) {
        self.note(Ok(()));
        if let Err(error) = done {
            self.notice = Some(say!("会話を保存できませんでした。{error}", error));
        }
    }

    pub fn choices(&self, query: &str) -> Vec<(String, String, Go)> {
        let mut out = vec![
            (String::new(), say!("ホーム").to_owned(), Go::Home),
            (String::new(), say!("通知").to_owned(), Go::Notices),
            (
                String::new(),
                say!("アーティファクト"; "page").to_owned(),
                Go::Pages,
            ),
            (
                say!("タスク").to_owned(),
                say!("すべてのタスク").to_owned(),
                Go::Tasks(Place::All),
            ),
            (
                say!("タスク").to_owned(),
                say!("未所属").to_owned(),
                Go::Tasks(Place::Unfiled),
            ),
        ];
        let paths = view::workspace_paths(&self.workspaces);
        for w in &self.workspaces {
            let path = paths.get(w.id.as_str()).cloned().unwrap_or(w.name.clone());
            out.push((
                say!("タスク").into(),
                path,
                Go::Tasks(Place::Workspace(w.id.clone())),
            ));
        }
        for bot in &self.bots {
            out.push(("bot".into(), bot.name.clone(), Go::Bot(bot.id.clone())));
        }
        for (name, url) in [
            (say!("ポモドーロ"), "malakt-mahoz://pomodoro"),
            (say!("タイマー"), "malakt-mahoz://timer"),
        ] {
            out.push((say!("アプリ").into(), name.into(), Go::Outside(url)));
        }
        for (id, tab) in &self.shells {
            out.push((
                say!("ターミナル").into(),
                format!("{} {id}", tab.name),
                Go::Shell(*id),
            ));
        }
        out.push((
            say!("タスク").into(),
            say!("ワークスペースを追加").into(),
            Go::NewWorkspace,
        ));
        out.push(("bot".into(), say!("bot を追加").into(), Go::NewBot));
        out.push((
            say!("ターミナル").into(),
            say!("新しいターミナル").into(),
            Go::NewShell,
        ));
        out.push((String::new(), say!("設定").into(), Go::Settings));
        let query = query.to_lowercase();
        out.retain(|(kind, name, _)| format!("{kind} {name}").to_lowercase().contains(&query));
        out
    }

    fn latest_chat(&self, bot: &str) -> Option<(String, Value)> {
        let index = chats::index(&self.store).ok()?;
        let mut rows = index.chats.into_iter();
        let id = rows
            .find(|c| c.bot.as_deref() == Some(bot) && c.task.is_none())?
            .id;
        let saved = chats::load(&self.store, &id).ok()??;
        Some((id, saved))
    }

    fn new_chat(&mut self, bot: &str) -> String {
        let id = malakt_core::new_id();
        self.chats.insert(id.clone(), Chat::new(&id, bot));
        id
    }

    fn keep_draft(&mut self, id: PaneId, pane: Option<Pane>) {
        match pane {
            Some(Pane::Bot { chat, editor, .. }) if !editor.is_empty() => {
                if let Some(chat) = self.chats.get(&chat) {
                    self.drafts.bots.push((Some(id), chat.bot.clone(), editor));
                }
            }
            Some(Pane::Tasks(list)) if list.typing != Typing::None && !list.editor.is_empty() => {
                self.drafts.lists.push((id, list));
            }
            _ => {}
        }
    }

    pub fn focus(&self) -> PaneId {
        match self.docked {
            true => DOCK,
            false => self.layout.focus(),
        }
    }

    fn set_focus(&mut self, id: PaneId) {
        self.docked = id == DOCK;
        if !self.docked {
            self.layout.set_focus(id);
        }
    }

    fn bot_in(&self, id: PaneId) -> Option<&str> {
        match self.panes.get(&id) {
            Some(Pane::Bot { chat, .. }) => self.chats.get(chat).map(|c| c.bot.as_str()),
            _ => None,
        }
    }

    fn clear_dock(&mut self) {
        let dock = self.panes.remove(&DOCK);
        self.keep_draft(DOCK, dock);
        self.docked = false;
    }

    fn settle_dock(&mut self) {
        if self.locked {
            return;
        }
        let known = |id: &str| self.bots.iter().any(|b| b.id == id);
        if !self.talked.as_deref().is_some_and(known) {
            let index = chats::index(&self.store).unwrap_or_default();
            let mut recent = index.chats.into_iter().filter(|c| c.task.is_none());
            let recent = recent.find_map(|c| c.bot.filter(|bot| known(bot)));
            let main = || self.store.ai_bot_or_main(None).ok().map(|b| b.id);
            self.talked = recent.or_else(main);
        }
        let Some(bot) = self.talked.clone() else {
            return;
        };
        let shows = |id| self.bot_in(id) == Some(bot.as_str());
        if self.layout.visible().iter().any(|(id, _)| shows(*id)) {
            self.clear_dock();
        } else if !shows(DOCK) {
            let pane = self.bot_pane(&bot);
            self.put(DOCK, pane);
        }
    }

    fn put(&mut self, id: PaneId, mut pane: Pane) {
        let old = self.panes.remove(&id);
        self.keep_draft(id, old);
        if let (Pane::Bot { chat, .. }, Some(docked)) = (&pane, self.bot_in(DOCK)) {
            if self.chats.get(chat).is_some_and(|c| c.bot == docked) {
                self.clear_dock();
            }
        }
        let open = &self.panes;
        let mine = |of: PaneId| [id, of].contains(&DOCK) || of == id || !open.contains_key(&of);
        match &mut pane {
            Pane::Bot { chat, editor, .. } => {
                let bot = self.chats.get(chat).map(|c| &c.bot);
                let mut kept = self.drafts.bots.iter();
                let kept = kept.rposition(|(of, b, _)| Some(b) == bot && of.is_none_or(mine));
                if let Some(ix) = kept {
                    *editor = self.drafts.bots.remove(ix).2;
                }
            }
            Pane::Tasks(list) => {
                let lists = &mut self.drafts.lists;
                let target = list.open.as_ref().map(|(task, _)| task.id.clone());
                let kept = |(of, kept): &(PaneId, Box<TaskList>)| {
                    let shows = |id| kept.open.as_ref().is_some_and(|(task, _)| task.id == id);
                    kept.place == list.place && mine(*of) && target.clone().is_none_or(shows)
                };
                if let Some(ix) = lists.iter().rposition(kept) {
                    *list = lists.remove(ix).1;
                }
            }
            _ => {}
        }
        self.panes.insert(id, pane);
    }

    fn bot_pane(&mut self, bot: &str) -> Pane {
        let docked = match self.panes.get(&DOCK) {
            Some(Pane::Bot { chat, .. }) if self.bot_in(DOCK) == Some(bot) => Some(chat.clone()),
            _ => None,
        };
        let live = || {
            let of_bot = self.chats.iter().filter(|(_, c)| c.bot == bot);
            let last = of_bot.max_by_key(|(_, c)| (c.busy(), c.since, !c.items().is_empty()));
            last.map(|(id, _)| id.clone())
        };
        let chat = docked.or_else(live);
        let chat = chat.unwrap_or_else(|| match self.latest_chat(bot) {
            Some((id, saved)) => {
                self.chats.insert(id.clone(), Chat::load(bot, saved));
                id
            }
            None => self.new_chat(bot),
        });
        Pane::bot(chat)
    }

    fn own_bot_pane(&mut self, bot: &str) -> Pane {
        let pane = self.bot_pane(bot);
        let here = [self.focus(), DOCK];
        let taken = matches!(&pane, Pane::Bot { chat, .. } if self.panes.iter().any(|(id, held)| {
            !here.contains(id) && matches!(held, Pane::Bot { chat: other, .. } if other == chat)
        }));
        match taken {
            true => Pane::bot(self.new_chat(bot)),
            false => pane,
        }
    }

    fn open_history(&mut self, chat: &str) -> Option<History> {
        match chats::index(&self.store) {
            Ok(index) => {
                let current = self.chats.get(chat).map_or("", Chat::id);
                Some(History::new(index.chats, current))
            }
            Err(error) => {
                self.notice = Some(say!("会話を読み込めませんでした。{error}", error));
                None
            }
        }
    }

    pub fn bot_name(&self, id: Option<&str>) -> String {
        let id = id.or(self.main_bot.as_deref());
        let found = self.bots.iter().find(|b| Some(&*b.id) == id);
        found.map_or_else(String::new, |b| b.name.clone())
    }

    fn open_listed(&mut self, row: &chats::Row) -> Option<String> {
        let held = self.chats.iter().find(|(_, c)| c.id() == row.id);
        if let Some((key, _)) = held {
            return Some(key.clone());
        }
        let bot = row.bot.clone().or_else(|| self.main_bot.clone())?;
        match chats::load(&self.store, &row.id) {
            Ok(Some(saved)) => {
                self.chats.insert(row.id.clone(), Chat::load(&bot, saved));
                Some(row.id.clone())
            }
            Ok(None) => {
                self.notice = Some(say!("保存した中身がありません").into());
                None
            }
            Err(error) => {
                self.notice = Some(say!("会話を読み込めませんでした。{error}", error));
                None
            }
        }
    }

    fn move_draft(&mut self, from: &str, to: &str, editor: &mut Editor) {
        let bot = |id| self.chats.get(id).map(|c| c.bot.clone());
        let (Some(old), Some(new)) = (bot(from), bot(to)) else {
            return;
        };
        if editor.editing.as_ref().is_some_and(|(of, _)| of != to) {
            *editor = Editor::default();
        }
        if old == new {
            return;
        }
        let pane = self.focus();
        let left = std::mem::take(editor);
        if !left.is_empty() {
            self.drafts.bots.push((Some(pane), old, left));
        }
        let open = &self.panes;
        let mine = |of: PaneId| [pane, of].contains(&DOCK) || of == pane || !open.contains_key(&of);
        let mut kept = self.drafts.bots.iter();
        if let Some(ix) = kept.rposition(|(of, b, _)| *b == new && of.is_none_or(mine)) {
            *editor = self.drafts.bots.remove(ix).2;
        }
    }

    fn key_history(
        &mut self,
        id: &mut String,
        open: &mut Option<Box<History>>,
        editor: &mut Editor,
        key: KeyEvent,
    ) {
        let Some(history) = open else {
            return;
        };
        let found = history.found(|bot| self.bot_name(bot));
        match key.code {
            KeyCode::Up | KeyCode::Down => {
                let all = found.len();
                history.step(key.code == KeyCode::Up, all);
            }
            KeyCode::Esc => *open = None,
            KeyCode::Enter => {
                let chosen = found.get(history.at).map(|row| (*row).clone());
                if let Some(chat) = chosen.and_then(|row| self.open_listed(&row)) {
                    self.move_draft(id, &chat, editor);
                    *id = chat;
                    *open = None;
                }
            }
            _ => {
                let before = history.query.text();
                edit(&mut history.query, key);
                if history.query.text() != before {
                    history.at = 0;
                }
            }
        }
    }

    fn open_react(&self, chat: &str) -> Option<React> {
        let chat = self.chats.get(chat)?;
        let still = !chat.busy() && !chat.waiting;
        still.then(|| React::new(chat.items())).flatten()
    }

    fn react(&mut self, id: &str, at: usize, emoji: &str) {
        let Some(chat) = self.chats.get(id) else {
            return;
        };
        if chat.busy() || chat.waiting {
            self.notice = Some(say!("返事の途中はリアクションを付けられません").into());
            return;
        }
        let (saved, bot) = (chat.id().to_owned(), chat.bot.clone());
        let closed = match home::while_app_closed(&self.db) {
            Ok(closed) => closed,
            Err(error) => {
                self.notice = Some(say!("送信できませんでした。{error}", error));
                return;
            }
        };
        self.app_open = closed.is_none();
        if self.app_open {
            let asked = self.ask_app(react::ask(&saved, &bot, at, emoji));
            self.reacting.insert(asked);
            return;
        }
        let done = self.write(|s| chats::react(s, &saved, at, emoji));
        drop(closed);
        self.note(done);
    }

    fn key_react(&mut self, id: &str, open: &mut Option<Box<React>>, key: KeyEvent) {
        let Some(react) = open else {
            return;
        };
        match key.code {
            KeyCode::Up | KeyCode::Down => react.step(key.code == KeyCode::Up),
            KeyCode::Esc => {
                if !react.back() {
                    *open = None;
                }
            }
            KeyCode::Enter => {
                if let Some((at, emoji)) = react.enter() {
                    *open = None;
                    self.react(id, at, emoji);
                }
            }
            _ => {
                let before = react.query.text();
                edit(&mut react.query, key);
                if react.query.text() != before {
                    react.typed();
                }
            }
        }
    }

    pub(crate) fn go(&mut self, go: Go) {
        let pane = match go {
            Go::Tasks(place) => Pane::Tasks(Box::new(self.task_list(place))),
            Go::Settings => Pane::Settings {
                at: 0,
                bot: None,
                editor: None,
                page: None,
            },
            Go::Bot(bot) => self.own_bot_pane(&bot),
            Go::Outside(url) => return self.open_link(url),
            Go::Notices => self.open_notices(),
            Go::Pages => Pane::Pages(None),
            Go::Home => Pane::Home(Landing::default()),
            Go::Chat(chat) => Pane::bot(chat),
            Go::Task(id) => match self.store.task(&id) {
                Ok(task) => {
                    let tab = view::tab_of(&task, self.me().as_deref());
                    let mut list = self.task_list(Place::All);
                    list.show(task, tab);
                    Pane::Tasks(Box::new(list))
                }
                Err(error) => return self.note(Err(error)),
            },
            Go::NewWorkspace => match self.add_workspace(None) {
                Some(go) => return self.go(go),
                None => return,
            },
            Go::NewBot => match self.write(|s| s.create_ai_bot("", "")) {
                Ok(bot) => {
                    self.naming = Some(Naming {
                        subject: Named::Bot(bot.id.clone()),
                        editor: Editor::default(),
                    });
                    self.note(Ok(()));
                    self.bot_pane(&bot.id)
                }
                Err(error) => return self.note(Err(error)),
            },
            Go::Shell(id) => {
                let held = self
                    .panes
                    .iter()
                    .find(|(_, p)| matches!(p, Pane::Shell(held) if *held == id))
                    .map(|(pane, _)| *pane);
                if let Some(pane) = held {
                    self.set_focus(pane);
                    return;
                }
                Pane::Shell(id)
            }
            Go::NewShell => match self.new_shell() {
                Ok(id) => Pane::Shell(id),
                Err(error) => {
                    self.notice = Some(say!("ターミナルを開けませんでした。{error}", error));
                    return;
                }
            },
        };
        self.docked = false;
        let settings = matches!(pane, Pane::Settings { .. });
        self.put(self.layout.focus(), pane);
        let listed = match settings {
            true => self.list_settings(),
            false => Ok(()),
        };
        self.note(listed);
    }

    fn new_shell(&mut self) -> std::io::Result<u32> {
        let profiles = malakt_term::profile::detect();
        let profile = malakt_term::profile::pick(&profiles, None)
            .ok_or_else(|| std::io::Error::other(say!("シェルが見つかりません")))?;
        let options = malakt_term::Options::of(profile, dirs::home_dir());
        let out = self.out.clone();
        let terminal = Terminal::spawn(&options, move |_| {
            let _ = out.send(Msg::Shell);
        })?;
        let id = self.next_shell;
        self.next_shell += 1;
        let name = profile.name.clone();
        self.shells.insert(id, Tab { terminal, name });
        Ok(id)
    }

    fn step_focus(&mut self, step: i32) {
        let panes = self.layout.panes();
        let (first, last) = match step > 0 {
            true => (panes.first(), panes.last()),
            false => (panes.last(), panes.first()),
        };
        if self.docked {
            if let Some(first) = first {
                self.set_focus(*first);
            }
        } else if last == Some(&self.layout.focus()) && self.inner.contains_key(&DOCK) {
            self.docked = true;
        } else {
            self.layout.focus_step(step);
        }
    }

    fn focus_chat(&mut self) {
        if self.inner.contains_key(&DOCK) {
            self.docked = true;
            return;
        }
        let visible = self.layout.visible();
        let talked = self.talked.as_deref();
        let shows = |id| self.bot_in(id).is_some_and(|bot| Some(bot) == talked);
        let held = visible.iter().map(|(id, _)| *id).find(|id| shows(*id));
        if let Some(id) = held {
            self.set_focus(id);
        }
    }

    fn focus_toward(&mut self, dir: Dir) {
        let back = matches!(dir, Dir::Left | Dir::Up);
        if self.docked {
            self.docked = !back;
        } else if back || self.layout.neighbor(dir).is_some() {
            self.layout.focus_dir(dir);
        } else {
            self.docked = self.inner.contains_key(&DOCK);
        }
    }

    fn act(&mut self, action: Action) {
        let source = self.focus();
        match action {
            Action::Focus(dir) => return self.focus_toward(dir),
            Action::FocusNext => return self.step_focus(1),
            Action::FocusPrev => return self.step_focus(-1),
            Action::Help | Action::Presets | Action::PopOut => {}
            Action::Close if self.docked => {
                self.docked = false;
                return;
            }
            _ => self.docked = false,
        }
        let focus = self.layout.focus();
        match action {
            Action::Split(dir) => {
                let id = self.layout.split(dir);
                self.panes.insert(id, Pane::pick());
            }
            Action::Tab => {
                let id = self.layout.add_tab();
                self.panes.insert(id, Pane::pick());
            }
            Action::Duplicate => {
                let go = match self.panes.get(&source) {
                    Some(Pane::Tasks(list)) => Some(Go::Tasks(list.place.clone())),
                    Some(Pane::Settings { .. }) => Some(Go::Settings),
                    Some(Pane::Notices(_)) => Some(Go::Notices),
                    Some(Pane::Pages(_)) => Some(Go::Pages),
                    Some(Pane::Home(_)) => Some(Go::Home),
                    Some(Pane::Shell(_)) => Some(Go::NewShell),
                    Some(Pane::Bot { chat, .. }) => {
                        self.chats.get(chat).map(|c| Go::Bot(c.bot.clone()))
                    }
                    _ => None,
                };
                let id = self.layout.split(Dir::Right);
                self.panes.insert(id, Pane::pick());
                if let Some(go) = go {
                    self.go(go);
                }
            }
            Action::Close => {
                if self.layout.close(focus) {
                    let closed = self.panes.remove(&focus);
                    self.keep_draft(focus, closed);
                } else {
                    self.put(focus, Pane::pick());
                }
            }
            Action::Focus(_) | Action::FocusNext | Action::FocusPrev => {}
            Action::Swap(dir) => self.layout.swap_dir(dir),
            Action::Zoom => self.layout.toggle_zoom(),
            Action::TabNext => self.layout.tab_step(1),
            Action::TabPrev => self.layout.tab_step(-1),
            Action::ResizeMode => self.resizing = true,
            Action::Even => self.layout.even_all(),
            Action::Help => self.help = true,
            Action::Presets | Action::PopOut => {
                self.notice = Some(say!("ターミナル版では使えません").into());
            }
        }
    }

    fn send(&mut self, id: &str, text: String) -> Option<String> {
        let Some(chat) = self.chats.get_mut(id) else {
            return Some(text);
        };
        if !self.bots.iter().any(|b| b.id == chat.bot) {
            return Some(text);
        }
        let closed = match home::while_app_closed(&self.db) {
            Ok(closed) => closed,
            Err(error) => {
                self.notice = Some(say!("送信できませんでした。{error}", error));
                return Some(text);
            }
        };
        self.app_open = closed.is_none();
        if self.app_open && chat.in_app() {
            let ask = json!({"do": "say", "bot": chat.bot, "chat": id, "text": text});
            let asked = self.ask_app(ask);
            self.added.insert(asked, (id.to_owned(), text));
            return None;
        }
        if self.app_open && !chat.waiting && !chat.busy() {
            let ask = json!({"do": "say", "bot": chat.bot, "chat": id, "text": text});
            chat.say_in_app(&text);
            let (db, out) = (&self.db, &self.out);
            let desk = self.desk.get_or_insert_with(|| Desk::open(db, out.clone()));
            self.sent.insert(desk.ask(ask), (id.to_owned(), text));
            return None;
        }
        if !chat.busy() {
            chat.writing.clear();
            if let Err(error) = chat.reread(&self.store) {
                self.notice = Some(say!("会話を読み込めませんでした。{error}", error));
                return Some(text);
            }
        }
        chat.own_ai(&self.store);
        if let Err(error) = self.minds.say(id, chat, &text) {
            self.notice = Some(say!("送信できませんでした。{error}", error));
            return Some(text);
        }
        None
    }

    fn beat(&mut self, now: &str) {
        if self.minute == now {
            return;
        }
        self.minute = now.to_owned();
        let closed = home::while_app_closed(&self.db);
        let Ok(Some(_closed)) = closed else {
            return;
        };
        let seconds = malakt_core::now_ms() / 1000;
        let beat = self.pulse.beat(&mut self.store, now, seconds);
        let begun = self.begin_jobs(now);
        let done = beat.map(|_| ()).and(begun);
        self.note(done);
        self.after_errand(Ok(()));
    }

    fn run_errands(&mut self) -> malakt_core::Result<()> {
        self.errands
            .begin(&mut self.store, &self.minds, &self.db, &self.out)
    }

    fn errand(&mut self, told: Told) {
        let done = self
            .errands
            .told(told, &mut self.store, &self.minds, &self.db);
        self.after_errand(done);
    }

    fn after_errand(&mut self, done: Result<(), String>) {
        let begun = self.run_errands();
        self.note(begun);
        if let Some(why) = done.err().or(self.errands.trouble.take()) {
            self.notice = Some(why);
        }
    }

    fn begin_jobs(&mut self, now: &str) -> malakt_core::Result<()> {
        while let Some(job) = self.store.begin_job(now, bot::runs_here)? {
            let place = job.place(&self.store)?;
            let id = malakt_core::new_id();
            let (mut chat, sent) = self.minds.begin(&id, job, place);
            if let Err(error) = sent {
                chat.state = State::Failed(error);
                chat.end_job(&mut self.store)?;
            }
            self.chats.insert(id, chat);
        }
        Ok(())
    }

    fn give_back(&mut self, id: &str, text: &str) {
        let Some(chat) = self.chats.get_mut(id) else {
            return;
        };
        chat.refused_by_app();
        self.put_back(id, text);
    }

    fn put_back(&mut self, id: &str, text: &str) {
        let Some(chat) = self.chats.get(id) else {
            return;
        };
        let bot = chat.bot.clone();
        for pane in self.panes.values_mut() {
            if let Pane::Bot { chat, editor, .. } = pane {
                if chat == id {
                    editor.put_before(text);
                    return;
                }
            }
        }
        match self.drafts.bots.iter_mut().rfind(|(_, b, _)| *b == bot) {
            Some((.., editor)) => editor.put_before(text),
            None => self.drafts.bots.push((None, bot, Editor::with(text))),
        }
    }

    fn told(&mut self, told: &Value) {
        match told["event"].as_str() {
            Some("chat") => {
                let id = told["chat"].as_str().unwrap_or_default();
                if let Some(chat) = self.chats.get_mut(id) {
                    chat.told_by_app(told);
                    if !chat.busy() {
                        self.note(Ok(()));
                    }
                }
            }
            Some("locked") => {
                for chat in self.chats.values_mut() {
                    chat.locked_by_app();
                }
                self.note(Ok(()));
            }
            Some("unlocked") => {
                if let Some(desk) = &mut self.desk {
                    desk.greet();
                }
            }
            _ => {
                if self.meters.told(told, Instant::now()) {
                    return;
                }
                let id = told["id"].as_u64();
                if id.is_some_and(|id| self.serving.remove(&id)) {
                    return self.served(told);
                }
                match id.and_then(|id| self.lookups.answered(id, told)) {
                    Some(Answered::Again(want, asks)) => {
                        let id = self.ask_app(want.ask());
                        self.lookups.sent(id, want, asks);
                        return;
                    }
                    Some(Answered::Done) => return self.settle_choosers(),
                    None => {}
                }
                if id.is_some_and(|id| self.reacting.remove(&id)) {
                    self.notice = told["error"].as_str().map(str::to_owned);
                    self.note(Ok(()));
                }
                if id.is_some_and(|id| self.choosing.remove(&id)) {
                    self.notice = told["error"].as_str().map(str::to_owned);
                }
                let edited = id.and_then(|id| self.edited.remove(&id));
                if let Some((id, text)) = id.and_then(|id| self.added.remove(&id)) {
                    match told["error"].as_str() {
                        Some(why) => {
                            self.put_back(&id, &text);
                            if let Some(at) = edited {
                                self.reopen(&id, at);
                            }
                            self.notice = Some(why.to_owned());
                        }
                        None => self.follow_again(&id, &text, edited),
                    }
                }
                let sent = id.and_then(|id| self.sent.remove(&id));
                if let (Some((id, text)), Some(why)) = (sent, told["error"].as_str()) {
                    self.give_back(&id, &text);
                    if let Some(at) = edited {
                        self.reopen(&id, at);
                    }
                    self.notice = Some(why.to_owned());
                }
            }
        }
    }

    fn follow_again(&mut self, id: &str, text: &str, edited: Option<usize>) {
        let Some(chat) = self.chats.get_mut(id).filter(|c| !c.in_app()) else {
            return;
        };
        match edited {
            Some(at) => chat.edit_in_app(at, text),
            None => chat.say_in_app(text),
        }
    }

    fn desk_gone(&mut self) {
        self.desk = None;
        self.lookups.app_gone();
        self.meters.app_gone();
        let sent = std::mem::take(&mut self.sent);
        self.serving.clear();
        for pane in self.panes.values_mut() {
            if let Pane::Settings {
                page: Some(page), ..
            } = pane
            {
                page.server = None;
            }
        }
        if !std::mem::take(&mut self.reacting).is_empty() {
            self.notice =
                Some(say!("アプリに接続できませんでした。もう一度送信してください").into());
        }
        if !std::mem::take(&mut self.choosing).is_empty() {
            self.notice = Some(say!("アプリに接続できず、モデルを変更できませんでした").into());
        }
        if !sent.is_empty() {
            self.notice =
                Some(say!("アプリに接続できませんでした。もう一度送信してください").into());
        }
        let added = std::mem::take(&mut self.added);
        for (asked, (id, text)) in sent {
            self.give_back(&id, &text);
            if let Some(at) = self.edited.remove(&asked) {
                self.reopen(&id, at);
            }
        }
        for (asked, (id, text)) in added {
            self.put_back(&id, &text);
            if let Some(at) = self.edited.remove(&asked) {
                self.reopen(&id, at);
            }
        }
        for chat in self.chats.values_mut() {
            chat.left_by_app();
        }
    }

    fn heard(&mut self, id: &str) {
        if let Some(done) = self.errands.hear(id, &mut self.store, &self.minds) {
            self.after_errand(done);
            return;
        }
        let Some(chat) = self.chats.get_mut(id) else {
            return;
        };
        let (store, db) = (&mut self.store, &self.db);
        let done = self.minds.hear(id, chat, |chat| chat.save(store, db));
        if done != Ok(false) {
            self.saved(done.map(|_| ()));
        }
        let ended = self.chats.get_mut(id).filter(|c| c.job.is_some());
        if let Some(chat) = ended.filter(|c| !c.busy()) {
            let told = chat.end_job(&mut self.store);
            self.note(told);
        }
    }

    fn watch_usage(&mut self, now: Instant) {
        if self.locked {
            return;
        }
        self.meters.follow(self.app_open);
        let shown = self.layout.visible().into_iter().map(|(id, _)| id);
        let shown = shown
            .chain([DOCK])
            .filter_map(|id| match self.panes.get(&id) {
                Some(Pane::Bot { chat, .. }) => Some(chat.clone()),
                _ => None,
            });
        for key in shown.collect::<Vec<_>>() {
            let Some(chat) = self.chats.get(&key) else {
                continue;
            };
            let seat = Seat::of_chat(&self.store, &chat.bot, &chat.saved);
            let saved = chat.id().to_owned();
            if !self.meters.wants(&saved, &seat, chat.busy(), now) {
                continue;
            }
            if self.app_open {
                let ask = meter::ask(&saved, &chat.bot);
                let id = self.ask_app(ask);
                self.meters.asked(id, &saved);
            } else {
                let label = meter::recorded(&self.store, &self.db, &seat);
                self.meters.keep(&saved, label);
            }
        }
    }

    fn lapse(&mut self, now: Instant) -> bool {
        let over = |at: &mut Instant| now.duration_since(*at) >= QUIT_WAIT;
        self.quit_asked.take_if(over).is_some()
    }

    pub(crate) fn key(&mut self, key: KeyEvent) -> bool {
        self.notice = None;
        let asked = self.quit_asked.take();
        if self.choosing_head {
            self.choose_head(key);
            return true;
        }
        if head::closes(key) {
            return false;
        }
        if self.help {
            self.help = false;
            return true;
        }
        let in_shell = matches!(self.panes.get(&self.focus()), Some(Pane::Shell(_)));
        if head::interrupts(key) && !self.prefix && !in_shell {
            if asked.is_some_and(|at| at.elapsed() < QUIT_WAIT) {
                return false;
            }
            self.quit_asked = Some(Instant::now());
            return true;
        }
        if self.naming.is_some() {
            self.key_naming(key);
            return true;
        }
        if self.resizing {
            match (&key.code, arrow(key.code)) {
                (KeyCode::Esc | KeyCode::Enter, _) => self.resizing = false,
                (_, Some(name)) => {
                    let shift = key.modifiers.contains(KeyModifiers::SHIFT);
                    if let Some((across, step)) = resize_step(&name, shift) {
                        self.layout.grow(across, step / 800.);
                    }
                }
                _ => {}
            }
            return true;
        }
        if self.prefix {
            self.prefix = false;
            if self.head.is(key) {
                self.inside(key);
                return true;
            }
            match key.code {
                KeyCode::Char('q') => return false,
                KeyCode::Char('l') if key.modifiers.contains(KeyModifiers::CONTROL) => self.lock(),
                KeyCode::Char('s') => self.sidebar = !self.sidebar,
                KeyCode::Char(',') => self.rename_shown(),
                KeyCode::Char('i') if self.docked => self.docked = false,
                KeyCode::Char('i') => self.focus_chat(),
                KeyCode::Char(' ') => {
                    self.docked = false;
                    self.put(self.layout.focus(), Pane::pick());
                }
                code => {
                    let shift = code == KeyCode::BackTab;
                    if let Some(action) = arrow(code).and_then(|k| self.keys.action(&k, shift)) {
                        self.act(action);
                    }
                }
            }
            return true;
        }
        if self.head.is(key) {
            self.prefix = true;
            return true;
        }
        self.inside(key);
        true
    }

    fn asks_model(&self, chat: &str, editor: &Editor) -> bool {
        let answering = |c: &Chat| matches!(c.state, State::Asking(_));
        !self.chats.get(chat).is_some_and(answering) && model::asked(&editor.text()).is_some()
    }

    fn load_calls(&mut self, editor: &Editor) {
        if mention::calling(&editor.head()).is_none() {
            return;
        }
        match calls::skills(&mut self.store, &self.homes) {
            Ok(skills) => self.skills = skills,
            Err(error) => self.notice = Some(error.to_string()),
        }
    }

    fn key_calls(&mut self, chat: &str, editor: &mut Editor, key: KeyEvent) -> bool {
        let answering = |c: &Chat| matches!(c.state, State::Asking(_));
        if self.chats.get(chat).is_some_and(answering) {
            return false;
        }
        let calls = calls::offered(&self.skills, editor);
        let Some(last) = calls.len().checked_sub(1) else {
            return false;
        };
        let at = calls::chosen(&calls, editor);
        let model = calls::is_model(&calls[at], editor);
        match key.code {
            KeyCode::Up => editor.call_at = at.checked_sub(1).unwrap_or(last),
            KeyCode::Down => editor.call_at = (at + 1) % calls.len(),
            KeyCode::Esc => editor.calls_closed = Some(editor.text()),
            KeyCode::Tab if model => *editor = Editor::with(&format!("{} ", model::COMMAND)),
            KeyCode::Enter if !newline(key) && !model => editor.call(&calls[at].name),
            KeyCode::Tab => editor.call(&calls[at].name),
            _ => return false,
        }
        true
    }

    fn click_call(&mut self, id: PaneId, ix: usize) {
        self.set_focus(id);
        if let Some(Pane::Bot { editor, .. }) = self.panes.get_mut(&id) {
            editor.call_at = ix;
            self.inside(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        }
    }

    pub fn around(&self) -> Around<'_> {
        Around::of(self.app_open, &self.keyed, &self.found, &self.lookups)
    }

    fn open_chooser(&mut self, chat: &str, query: &str) -> Option<Chooser> {
        let chat = self.chats.get(chat)?;
        let known = Known::read(&self.store);
        let now = Seat::of_chat(&self.store, &chat.bot, &chat.saved);
        let (services, out) = (known.services(), self.out.clone());
        let has_key = self.errands.eyes.key.clone();
        std::thread::spawn(move || {
            let keyed = services.into_iter().filter(|provider| {
                has_key(&Seat {
                    provider: *provider,
                    model: String::new(),
                    effort: malakt_ai::Effort::Default,
                    shell: None,
                })
            });
            let _ = out.send(Msg::Keyed(keyed.collect()));
        });
        let shells = Shells::of_services(&self.store, &known, &now);
        let out = self.out.clone();
        std::thread::spawn(move || {
            let _ = out.send(Msg::Found(agents::find(shells)));
        });
        Some(Chooser::open(now, query, &known, self.around()))
    }

    fn key_chooser(&mut self, chat: &str, open: &mut Option<Box<Chooser>>, key: KeyEvent) {
        let Some(chooser) = open else {
            return;
        };
        let known = Known::read(&self.store);
        let next = match key.code {
            KeyCode::Char('r') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                chooser.reload(&known).map_or(Next::Stay, Next::Look)
            }
            KeyCode::Up => {
                chooser.step(true, &known, self.around());
                Next::Stay
            }
            KeyCode::Down => {
                chooser.step(false, &known, self.around());
                Next::Stay
            }
            KeyCode::Esc => chooser.back(),
            KeyCode::Enter => chooser.enter(&known, self.around()),
            _ => {
                let before = chooser.query().text();
                edit(chooser.query_mut(), key);
                if chooser.query().text() != before {
                    chooser.typed(&known, self.around());
                }
                Next::Stay
            }
        };
        match next {
            Next::Stay => {}
            Next::Close => *open = None,
            Next::Look(want) => self.look(want),
            Next::Choose(choice) => {
                *open = None;
                self.choose_ai(chat, &choice);
            }
        }
    }

    fn look(&mut self, want: Want) {
        let now = Instant::now();
        if self.app_open {
            let id = self.ask_app(want.ask());
            if want.provider.is_agent() {
                self.lookups.start(&want, now);
                self.lookups.sent(id, want, 1);
            }
            return;
        }
        let Some(compat) = want.provider.compat().filter(|c| c.is_agent()) else {
            return;
        };
        if compat.base.is_empty() || !self.lookups.due(&want, now) {
            return;
        }
        self.lookups.start(&want, now);
        let shells = Shells::read(&self.store);
        let (ask, out) = (self.lookups.ask.clone(), self.out.clone());
        std::thread::spawn(move || {
            let shell = shells.shell(want.shell.as_deref());
            let listed = ask(compat, &shell, &want.model);
            let _ = out.send(Msg::Listed(want, listed));
        });
    }

    fn listed(&mut self, want: &Want, listed: Listed) {
        let kept = listed
            .map_err(|e| say!("モデルの一覧を取得できませんでした: {e}", e))
            .and_then(|listed| {
                let closed = home::while_app_closed(&self.db).map_err(|e| e.to_string())?;
                self.app_open = closed.is_none();
                match closed {
                    Some(_closed) => lookup::keep(&mut self.store, &want.key(), listed),
                    None => Ok(()),
                }
            });
        let fault = kept.err().map(|e| malakt_ai::brief(&e).to_owned());
        self.lookups.finish(want, fault);
        self.settle_choosers();
    }

    fn settle_choosers(&mut self) {
        let known = Known::read(&self.store);
        let around = Around::of(self.app_open, &self.keyed, &self.found, &self.lookups);
        for pane in self.panes.values_mut() {
            if let Pane::Bot {
                chooser: Some(chooser),
                ..
            } = pane
            {
                chooser.settle(&known, around);
            }
        }
    }

    fn ask_app(&mut self, ask: Value) -> u64 {
        let (db, out) = (&self.db, &self.out);
        let desk = self.desk.get_or_insert_with(|| Desk::open(db, out.clone()));
        desk.ask(ask)
    }

    fn choose_ai(&mut self, id: &str, choice: &malakt_ai::seat::Choice) {
        let Some(chat) = self.chats.get_mut(id) else {
            return;
        };
        let bot = chat.bot.clone();
        let closed = match home::while_app_closed(&self.db) {
            Ok(closed) => closed,
            Err(error) => {
                self.notice = Some(say!("モデルを変更できませんでした。{error}", error));
                return;
            }
        };
        self.app_open = closed.is_none();
        let ours = chat.waiting || (chat.busy() && !chat.in_app());
        if self.app_open {
            if chat.in_app() {
                chat.saved["ai"] = choice.json();
            }
            let of = if ours { "" } else { id };
            let ask = json!({
                "do": "mind", "chat": of, "bot": bot, "service": choice.provider,
                "model": choice.model, "effort": choice.effort.as_str(),
            });
            let asked = self.ask_app(ask);
            self.choosing.insert(asked);
            if !ours {
                return;
            }
        } else {
            let done = self.write(|s| seat::choose_all(s, &bot, choice));
            let failed = done.is_err();
            self.note(done);
            if failed {
                return;
            }
        }
        let Some(chat) = self.chats.get_mut(id) else {
            return;
        };
        if chat.items().is_empty() && !chat.busy() {
            return;
        }
        self.minds.choose(id, chat, choice.json());
        drop(closed);
        if !chat.busy() {
            let done = chat.save(&mut self.store, &self.db);
            self.saved(done);
        }
    }

    pub(crate) fn open_link(&mut self, url: &str) {
        self.notice = link::open(&self.db, url).err();
    }

    fn choose_head(&mut self, key: KeyEvent) {
        if key.code == KeyCode::Esc {
            self.choosing_head = false;
            return;
        }
        match Head::of(key) {
            Ok(head) => {
                self.choosing_head = false;
                let done = self.write(|s| s.set_setting(head::SETTING, Some(&head.code())));
                self.note(done);
            }
            Err(error) => self.notice = Some(error),
        }
    }

    fn inside(&mut self, key: KeyEvent) {
        let focus = self.focus();
        let Some(mut pane) = self.panes.remove(&focus) else {
            return;
        };
        let mut next = None;
        let quiet = matches!(pane, Pane::Shell(_) | Pane::Bot { .. } | Pane::Pick { .. });
        match &mut pane {
            Pane::Pick { query, cursor } => next = self.key_pick(query, cursor, key),
            Pane::Tasks(list)
                if list.typing == Typing::None
                    && !key.modifiers.contains(KeyModifiers::CONTROL)
                    && matches!(key.code, KeyCode::Char('W' | '<' | '>' | 'z')) =>
            {
                next = self.key_workspace(&list.place, key)
            }
            Pane::Tasks(list) => self.key_tasks(list, key),
            Pane::Bot {
                chat,
                editor,
                back,
                link,
                picked,
                chooser,
                history,
                react,
            } => match (key.code, *link) {
                _ if react.is_some() => self.key_react(chat, react, key),
                (KeyCode::Char('r'), None)
                    if key.modifiers.contains(KeyModifiers::CONTROL)
                        && history.is_none()
                        && chooser.is_none() =>
                {
                    *react = self.open_react(chat).map(Box::new);
                }
                _ if history.is_some() => {
                    self.key_history(chat, history, editor, key);
                    if history.is_none() && key.code == KeyCode::Enter {
                        *chooser = None;
                    }
                    *back = 0;
                    *link = None;
                }
                (KeyCode::Char('o'), None) if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    *history = self.open_history(chat).map(Box::new);
                }
                _ if chooser.is_some() => self.key_chooser(chat, chooser, key),
                (_, None) if self.key_calls(chat, editor, key) => {}
                (KeyCode::Enter, None) if !newline(key) && self.asks_model(chat, editor) => {
                    let typed = editor.take();
                    let query = model::asked(&typed).unwrap_or_default();
                    *chooser = self.open_chooser(chat, query).map(Box::new);
                }
                (KeyCode::Tab, held) => {
                    let all = self.chats.get(chat.as_str()).map_or(0, Chat::links);
                    *link = held.unwrap_or(all).checked_sub(1);
                    *back = 0;
                }
                (KeyCode::Enter, Some(ix)) => {
                    let url = self.chats.get(chat.as_str()).and_then(|c| c.link(ix));
                    if let Some(url) = url {
                        self.open_link(&url);
                    }
                }
                (KeyCode::Esc, Some(_)) => *link = None,
                _ => {
                    *link = None;
                    let calling = mention::calling(&editor.head()).is_some();
                    self.key_bot(chat, editor, (back, picked), key);
                    if !calling {
                        self.load_calls(editor);
                    }
                }
            },
            Pane::Shell(id) => {
                if let Some(tab) = self.shells.get(id) {
                    tab.terminal.to_bottom();
                    shell::press(&tab.terminal, key);
                }
            }
            Pane::Settings {
                at,
                bot,
                editor,
                page,
            } => match page {
                Some(open) => {
                    if self.key_manage(open, key) {
                        *page = None;
                    }
                }
                None => match self.opened_page(*at, key) {
                    Some(found) => *page = Some(found),
                    None => self.key_settings(at, bot, editor, key),
                },
            },
            Pane::Notices(listed) => next = self.key_notices(listed, key),
            Pane::Pages(held) => self.key_pages(held, key),
            Pane::Home(home) => next = self.key_home(home, key),
        }
        self.panes.insert(focus, pane);
        match next {
            Some(go) => self.go(go),
            None if quiet => {}
            None => self.note(Ok(())),
        }
    }

    pub fn picks(&self, query: &str) -> Vec<Go> {
        let choices = self.choices(query);
        choices.into_iter().map(|(_, _, go)| go).collect()
    }

    fn key_pick(
        &mut self,
        query: &mut Editor,
        cursor: &mut Cursor<Go>,
        key: KeyEvent,
    ) -> Option<Go> {
        let picks = self.picks(&query.text());
        match key.code {
            KeyCode::Up => cursor.step(true, &picks),
            KeyCode::Down => cursor.step(false, &picks),
            KeyCode::Enter => return cursor.on(&picks).map(|ix| picks[ix].clone()),
            _ => {
                edit(query, key);
                cursor.choose(0, &self.picks(&query.text()));
            }
        }
        None
    }

    fn key_tasks(&mut self, list: &mut TaskList, key: KeyEvent) {
        if matches!(list.typing, Typing::Filter(_)) {
            self.key_filter(list, key);
            return;
        }
        if matches!(list.typing, Typing::Choose(_)) {
            self.key_picking(list, key);
            return;
        }
        if list.typing != Typing::None {
            match key.code {
                KeyCode::Esc => {
                    if list.typing == Typing::Search {
                        list.query.q.clear();
                    }
                    list.editor.take();
                    list.typing = Typing::None;
                }
                KeyCode::Enter if !newline(key) => self.enter(list),
                _ => {
                    edit(&mut list.editor, key);
                    list.search_typed();
                }
            }
            return;
        }
        let mut left_by_us = false;
        match key.code {
            KeyCode::Esc if list.chosen_comment().is_some() => list.comment = None,
            KeyCode::Esc => list.open = None,
            KeyCode::Char('J') => list.step_comment(false),
            KeyCode::Char('K') => list.step_comment(true),
            KeyCode::Char('E') => {
                if let Some(comment) = list.chosen_comment() {
                    let (id, body) = (comment.id.clone(), comment.body.clone());
                    list.editor = Editor::with(&body);
                    list.typing = Typing::Edit(id);
                }
            }
            KeyCode::Char('R') if list.chosen_comment().is_some_and(|comment| comment.review) => {
                if let Some(comment) = list.chosen_comment() {
                    let root = comment.reply_to.as_ref().unwrap_or(&comment.id).clone();
                    let task = comment.task_id.clone();
                    list.editor.take();
                    list.typing = Typing::Reply { task, root };
                }
            }
            KeyCode::Char('V') => {
                let chosen = list.chosen_comment().filter(|c| c.is_thread_root());
                if let Some(comment) = chosen {
                    let act = Act::ResolveComment {
                        id: comment.id.clone(),
                        on: comment.resolved_at.is_none(),
                    };
                    let done = self.change_task(act).map(|_| ());
                    self.note(done);
                }
            }
            KeyCode::Char('P') => {
                let chosen = list.chosen_comment().filter(|c| !c.is_completion_report());
                if let Some(comment) = chosen {
                    let act = Act::PinComment {
                        id: comment.id.clone(),
                        on: !comment.pinned,
                    };
                    let done = self.change_task(act).map(|_| ());
                    self.note(done);
                }
            }
            KeyCode::Delete | KeyCode::Backspace if list.chosen_comment().is_some() => {
                if let Some(comment) = list.chosen_comment() {
                    let act = Act::DeleteComment {
                        id: comment.id.clone(),
                    };
                    let done = self.change_task(act).map(|_| ());
                    self.note(done);
                }
            }
            KeyCode::Char('c') if list.open.is_some() => list.typing = Typing::Comment,
            KeyCode::Up | KeyCode::Char('k') => list.step(true),
            KeyCode::Down | KeyCode::Char('j') => list.step(false),
            KeyCode::Char('a') => list.typing = Typing::Task,
            KeyCode::Char('/') => list.typing = Typing::Search,
            KeyCode::Char('o') => {
                if let Some(task) = list.target() {
                    let url = malakt_core::tasklink::url(&task.id);
                    self.open_link(&url);
                }
                return;
            }
            KeyCode::Char('r') => {
                let all = view::Sort::ALL;
                let at = all.iter().position(|sort| *sort == list.query.sort);
                list.query.sort = all[at.map_or(0, |at| (at + 1) % all.len())];
                list.cursor = Cursor::default();
                self.save_sort(&list.query);
            }
            KeyCode::Char('R') => {
                list.query.descending = !list.query.descending;
                list.cursor = Cursor::default();
                self.save_sort(&list.query);
            }
            KeyCode::Char('f') => {
                self.open_filter(list);
            }
            KeyCode::Char('e') => {
                if let Some(task) = list.target() {
                    list.editor = Editor::with(&task.title);
                    list.typing = Typing::Title(task.id.clone());
                }
            }
            KeyCode::Char('d') => {
                if let Some(task) = list.target() {
                    list.editor = Editor::with(task.due.as_deref().unwrap_or_default());
                    list.typing = Typing::Due(task.id.clone());
                }
            }
            KeyCode::Char('b') => {
                if let Some(task) = list.target() {
                    list.editor = Editor::with(task.start.as_deref().unwrap_or_default());
                    list.typing = Typing::Start(task.id.clone());
                }
            }
            KeyCode::Char('n') => {
                if let Some(task) = list.target() {
                    list.editor = Editor::with(&task.description);
                    list.typing = Typing::Description(task.id.clone());
                }
            }
            KeyCode::Char('z') if key.modifiers.contains(KeyModifiers::CONTROL) => self.undo(),
            KeyCode::Char('u') => self.undo(),
            KeyCode::Char('t') => {
                if let Some(task) = list.target() {
                    list.editor.take();
                    list.typing = Typing::Subtask(task.id.clone());
                }
            }
            KeyCode::Char('h') => {
                if let Some(task) = list.target() {
                    let now = task.estimate.map(|e| e.label()).unwrap_or_default();
                    list.editor = Editor::with(&now);
                    list.typing = Typing::Estimate(task.id.clone());
                }
            }
            code @ (KeyCode::Char('w' | 'l' | 'm' | 'g' | 'y' | 'U' | 'M')
            | KeyCode::Delete
            | KeyCode::Backspace) => {
                let Some(task) = list.target() else {
                    return;
                };
                let of = match code {
                    KeyCode::Char('w') => Of::Assignee,
                    KeyCode::Char('l') => Of::Label,
                    KeyCode::Char('m') => Of::Place,
                    KeyCode::Char('g') => Of::Percent,
                    KeyCode::Char('y') => Of::Repeat,
                    KeyCode::Char('U') => Of::Url,
                    KeyCode::Char('M') => Of::Parent,
                    _ => Of::Delete,
                };
                let here = match &list.place {
                    Place::Workspace(id) => Some(id.as_str()),
                    _ => None,
                };
                match Picking::read(&self.store, &task.id, of, here) {
                    Ok(picking) => {
                        list.editor.take();
                        list.typing = Typing::Choose(picking);
                    }
                    Err(error) => self.note(Err(error)),
                }
            }
            KeyCode::Tab => {
                list.query.tab = match list.query.tab {
                    view::Tab::Open => view::Tab::Closed,
                    view::Tab::Closed => view::Tab::Others,
                    view::Tab::Others => view::Tab::Open,
                };
                list.cursor = Cursor::default();
            }
            KeyCode::Enter => {
                list.enter_row();
            }
            KeyCode::Char('p') => {
                let Some(task) = list.target() else {
                    return;
                };
                let all = view::Priority::ALL;
                let now = view::Priority::of(task.priority);
                let at = all.iter().position(|p| *p == now).unwrap_or(0);
                let act = Act::Priority {
                    id: task.id.clone(),
                    value: all[(at + 1) % all.len()].value(),
                };
                let done = self.change_task(act).map(|_| ());
                self.note(done);
            }
            KeyCode::Char(c @ (' ' | 's' | 'x')) => {
                let Some(task) = list.target() else {
                    return;
                };
                let status = match (c, task.status) {
                    (' ', s) if s.is_open() => Status::Completed,
                    ('s', Status::NeedsAction) => Status::InProcess,
                    ('x', s) if s != Status::Cancelled => Status::Cancelled,
                    _ => Status::NeedsAction,
                };
                let act = Act::Status {
                    id: task.id.clone(),
                    status,
                    body: String::new(),
                };
                let done = self.change_task(act).map(|_| ());
                left_by_us = done.is_ok() && list.open.is_none();
                self.note(done);
            }
            _ => {}
        }
        list.open_chosen();
        let me = self.me();
        if let Err(error) = list.read(&self.store, me.as_deref()) {
            self.notice = Some(error.to_string());
        }
        if left_by_us && list.chosen_row().is_none() {
            list.choose(list.cursor.at);
        }
    }

    fn key_picking(&mut self, list: &mut TaskList, key: KeyEvent) {
        let Typing::Choose(picking) = &mut list.typing else {
            return;
        };
        let query = list.editor.text();
        let last = picking.shown(&query).len().saturating_sub(1);
        match key.code {
            KeyCode::Esc => {
                list.editor.take();
                list.typing = Typing::None;
            }
            KeyCode::Up => picking.at = picking.at.min(last).saturating_sub(1),
            KeyCode::Down => picking.at = (picking.at + 1).min(last),
            KeyCode::Enter => {
                picking.at = picking.at.min(last);
                let here = match &list.place {
                    Place::Workspace(id) => Some(id.clone()),
                    _ => None,
                };
                let (task, of, at) = (picking.task.clone(), picking.of, picking.at);
                if of == Of::Repeat {
                    if let Some(choice) = picking.shown(&query).get(at) {
                        let value = choice.value.clone();
                        if self.open_repeat_part(list, &task, &value) {
                            return;
                        }
                    }
                }
                let Typing::Choose(picking) = &list.typing else {
                    return;
                };
                let act = picking.act(&self.store, &query, here.as_deref());
                let once = !matches!(of, Of::Assignee | Of::Label | Of::Url | Of::RepeatDays);
                let Some(act) = act else {
                    if once {
                        list.typing = Typing::None;
                    }
                    return;
                };
                let done = self.change_task(act);
                if done.is_ok() {
                    list.editor.take();
                    if once {
                        list.typing = Typing::None;
                    }
                }
                let me = self.me();
                let read = done.and_then(|_| list.read(&self.store, me.as_deref()));
                if once {
                    if read.is_ok() && list.chosen_row().is_none() {
                        list.choose(list.cursor.at);
                    }
                    self.note(read);
                    return;
                }
                let again = read.and_then(|()| Picking::read(&self.store, &task, of, None));
                match again {
                    Ok(mut picking) => {
                        picking.at = if query.trim().is_empty() { at } else { 0 };
                        list.typing = Typing::Choose(picking);
                        self.note(Ok(()));
                    }
                    Err(error) => self.note(Err(error)),
                }
            }
            _ => {
                edit(&mut list.editor, key);
                picking.at = 0;
            }
        }
    }

    fn open_repeat_part(&mut self, list: &mut TaskList, task: &str, value: &str) -> bool {
        let of = match value {
            EVERY => Of::RepeatEvery,
            DAYS => Of::RepeatDays,
            TIME => Of::RepeatTime,
            INSTRUCTION => {
                match self.store.repeat(task) {
                    Ok(now) => {
                        list.editor = Editor::with(&now.map(|r| r.ai).unwrap_or_default());
                        list.typing = Typing::Instruction(task.to_owned());
                    }
                    Err(error) => self.note(Err(error)),
                }
                return true;
            }
            _ => return false,
        };
        match Picking::read(&self.store, task, of, None) {
            Ok(picking) => {
                list.editor.take();
                list.typing = Typing::Choose(picking);
            }
            Err(error) => self.note(Err(error)),
        }
        true
    }

    fn undo(&mut self) {
        let undone = lock::write_while_unlocked(&mut self.store, |s| s.undo());
        self.note(undone.map(|_| ()));
    }

    pub(crate) fn write<T>(
        &mut self,
        write: impl FnOnce(&mut Store) -> malakt_core::Result<T>,
    ) -> malakt_core::Result<T> {
        act::from_outside(&mut self.store, write)
    }

    pub(crate) fn change_task(&mut self, act: Act) -> malakt_core::Result<Done> {
        self.write(|s| act.run(s))
    }

    fn enter(&mut self, list: &mut TaskList) {
        let held = list.editor.clone();
        let text = list.editor.take();
        let typing = std::mem::replace(&mut list.typing, Typing::None);
        let clears = matches!(
            typing,
            Typing::Due(_)
                | Typing::Start(_)
                | Typing::Description(_)
                | Typing::Estimate(_)
                | Typing::Instruction(_)
        );
        let edits = matches!(
            typing,
            Typing::Title(_)
                | Typing::Due(_)
                | Typing::Start(_)
                | Typing::Description(_)
                | Typing::Estimate(_)
                | Typing::Edit(_)
                | Typing::Instruction(_)
        );
        if typing == Typing::Search
            || (text.trim().is_empty() && !clears)
            || (edits && held.unchanged())
        {
            return;
        }
        let me = self.me();
        let done = match &typing {
            Typing::Title(id) => {
                let act = Act::Title {
                    id: id.clone(),
                    text: text.clone(),
                };
                self.change_task(act).map(|_| ())
            }
            Typing::Due(id) => {
                let act = Act::Date {
                    id: id.clone(),
                    field: act::When::Due,
                    value: Some(text.trim().to_owned()),
                };
                self.change_task(act).map(|_| ())
            }
            Typing::Start(id) => {
                let act = Act::Date {
                    id: id.clone(),
                    field: act::When::Start,
                    value: Some(text.trim().to_owned()),
                };
                self.change_task(act).map(|_| ())
            }
            Typing::Estimate(id) => {
                let act = Act::Estimate {
                    id: id.clone(),
                    text: text.clone(),
                };
                self.change_task(act).map(|_| ())
            }
            Typing::Description(id) => {
                let act = Act::Description {
                    id: id.clone(),
                    text: text.clone(),
                };
                self.change_task(act).map(|_| ())
            }
            Typing::Instruction(id) => {
                let act = Act::RepeatAi {
                    id: id.clone(),
                    text: text.clone(),
                };
                self.change_task(act).map(|_| ())
            }
            Typing::Reply { task, root } => {
                let act = Act::Comment {
                    id: task.clone(),
                    body: text.clone(),
                    review: false,
                    reply: Some(root.clone()),
                    status: None,
                    quote: None,
                    anchor: None,
                };
                self.change_task(act).map(|_| ())
            }
            Typing::Edit(id) => {
                let act = Act::EditComment {
                    id: id.clone(),
                    text: text.clone(),
                };
                self.change_task(act).map(|_| ())
            }
            Typing::Subtask(id) => {
                let act = Act::Subtask {
                    id: id.clone(),
                    text: text.clone(),
                };
                self.change_task(act).map(|_| ())
            }
            Typing::Comment => {
                let Some(id) = list.open.as_ref().map(|(t, _)| t.id.clone()) else {
                    return;
                };
                let act = Act::Comment {
                    id,
                    body: text.clone(),
                    review: false,
                    reply: None,
                    status: None,
                    quote: None,
                    anchor: None,
                };
                self.change_task(act).map(|_| ())
            }
            _ => {
                let scope = match &list.place {
                    Place::Workspace(id) => id.clone(),
                    Place::Unfiled => act::UNFILED.into(),
                    Place::All => act::ALL.into(),
                };
                let act = Act::AddTask {
                    scope,
                    title: text.clone(),
                    quick: None,
                };
                self.change_task(act).map(|done| {
                    let tab = done.tab.unwrap_or_default();
                    if list.query.tab != tab {
                        list.query.tab = tab;
                        list.cursor = Cursor::default();
                    }
                })
            }
        };
        if done.is_err() {
            list.editor = held;
            list.typing = typing;
        }
        self.note(done.and_then(|()| list.read(&self.store, me.as_deref())));
    }

    fn key_bot(
        &mut self,
        id: &mut String,
        editor: &mut Editor,
        (back, picked): (&mut usize, &mut Picked),
        key: KeyEvent,
    ) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let Some(chat) = self.chats.get_mut(id) else {
            return;
        };
        if let State::Asking(_) = chat.state {
            let answer = match key.code {
                KeyCode::Char('y') => Decision::Allow,
                KeyCode::Char('a') => Decision::Always,
                KeyCode::Char('n') | KeyCode::Esc => Decision::Deny,
                _ => return,
            };
            chat.state = State::Thinking;
            if let (Some(answer), Some(desk)) = (chat.app_answer(answer), &mut self.desk) {
                desk.ask(answer);
            }
            if let Err(error) = self.minds.decide(id, chat, answer) {
                self.notice = Some(error);
            }
            return;
        }
        if editor.editing.as_ref().is_some_and(|(of, _)| of != id) {
            *editor = Editor::default();
        }
        match key.code {
            KeyCode::Char('n') if ctrl => {
                let bot = chat.bot.clone();
                *id = self.new_chat(&bot);
                *back = 0;
            }
            KeyCode::PageUp | KeyCode::PageDown => {
                *picked = None;
                *back = if key.code == KeyCode::PageUp {
                    *back + 10
                } else {
                    back.saturating_sub(10)
                };
            }
            KeyCode::Esc if editor.editing.is_some() => *editor = Editor::default(),
            KeyCode::Esc if chat.state == State::Thinking => {
                if let (Some(stop), Some(desk)) = (chat.app_stop(), &mut self.desk) {
                    desk.ask(stop);
                }
                self.minds.stop(id);
            }
            KeyCode::Up | KeyCode::Down
                if editor.is_empty() && chat.pick(picked, key.code == KeyCode::Up) =>
            {
                *back = 0;
            }
            KeyCode::Up if editor.is_empty() && editor.editing.is_none() => {
                if let Some((at, text)) = chat.editable() {
                    *editor = Editor::with(&text);
                    editor.editing = Some((id.clone(), at));
                    editor.said = chat
                        .items()
                        .get(chat.row_of(at))
                        .and_then(|one| one["at"].as_i64());
                    editor.sent = chat.said_id(at);
                    *back = 0;
                }
            }
            KeyCode::Char('s') if ctrl => self.send_now(id, editor, back),
            KeyCode::Enter if ctrl && editor.editing.is_none() => self.send_now(id, editor, back),
            KeyCode::Char('x') if ctrl => {
                if let Some(&(_, said)) = chat.queued.last() {
                    self.waiting(id, said, WaitingAct::Cancel);
                }
            }
            KeyCode::Enter if !newline(key) => {
                let chosen = editor.is_empty().then(|| chat.picked_text(picked));
                if let Some(text) = chosen.flatten() {
                    *editor = Editor::with(&text);
                }
                if editor.text().trim().is_empty() {
                    return;
                }
                *picked = None;
                *back = 0;
                let editing = editor.editing.take();
                let text = editor.take();
                if let Some((_, at)) = editing.filter(|(chat, _)| chat == id) {
                    let (said, sent) = (editor.said, editor.sent);
                    let at = self.chats.get(id).map_or(at, |chat| chat.seated(at, said));
                    if let Some(text) = self.rewrite(id, at, sent, text) {
                        *editor = Editor::with(&text);
                        (editor.editing, editor.said) = (Some((id.clone(), at)), said);
                        editor.sent = sent;
                    }
                } else if let Some(text) = self.send(id, text) {
                    *editor = Editor::with(&text);
                }
            }
            _ => edit(editor, key),
        }
    }

    fn rewrite(
        &mut self,
        id: &str,
        at: usize,
        sent: Option<(bool, u64)>,
        text: String,
    ) -> Option<String> {
        let chat = self.chats.get_mut(id)?;
        let closed = match home::while_app_closed(&self.db) {
            Ok(closed) => closed,
            Err(error) => {
                self.notice = Some(say!("送信できませんでした。{error}", error));
                return Some(text);
            }
        };
        self.app_open = closed.is_none();
        if self.app_open && !chat.waiting {
            let mut ask =
                json!({"do": "say", "bot": chat.bot, "chat": id, "text": text, "edit": at});
            if let Some((true, said)) = sent {
                ask["said"] = json!(said);
            }
            if chat.in_app() {
                let asked = self.ask_app(ask);
                self.added.insert(asked, (id.to_owned(), text));
                self.edited.insert(asked, at);
                return None;
            }
            if !chat.busy() {
                chat.edit_in_app(at, &text);
                let asked = self.ask_app(ask);
                self.sent.insert(asked, (id.to_owned(), text));
                self.edited.insert(asked, at);
                return None;
            }
        }
        if !chat.busy() {
            chat.writing.clear();
            if let Err(error) = chat.reread(&self.store) {
                self.notice = Some(say!("会話を読み込めませんでした。{error}", error));
                return Some(text);
            }
        }
        chat.own_ai(&self.store);
        let said = sent.filter(|&(app, _)| !app).map(|(_, said)| said);
        if let Err(error) = self.minds.edit(id, chat, at, said, &text) {
            self.notice = Some(say!("送信できませんでした。{error}", error));
            return Some(text);
        }
        None
    }

    fn reopen(&mut self, id: &str, at: usize) {
        for pane in self.panes.values_mut() {
            if let Pane::Bot { chat, editor, .. } = pane {
                if chat == id {
                    editor.editing = Some((id.to_owned(), at));
                    return;
                }
            }
        }
    }

    fn send_now(&mut self, id: &str, editor: &mut Editor, back: &mut usize) {
        if editor.editing.is_some() {
            return;
        }
        let Some(chat) = self.chats.get_mut(id) else {
            return;
        };
        let typed = !editor.text().trim().is_empty();
        let first = chat.queued.first().map(|&(_, said)| said);
        if !typed {
            if let Some(said) = first.filter(|_| chat.busy()) {
                self.waiting(id, said, WaitingAct::Now);
            }
            return;
        }
        *back = 0;
        let (busy, far) = (chat.busy(), chat.in_app());
        let text = editor.take();
        if !busy || far {
            if let Some(text) = self.send(id, text) {
                *editor = Editor::with(&text);
            }
        } else {
            match self.minds.say_now(id, &text) {
                Ok(true) => {}
                Ok(false) => {
                    if let Some(text) = self.send(id, text) {
                        *editor = Editor::with(&text);
                    }
                }
                Err(error) => {
                    self.notice = Some(say!("送信できませんでした。{error}", error));
                    *editor = Editor::with(&text);
                }
            }
        }
    }

    fn waiting(&mut self, id: &str, said: u64, act: WaitingAct) {
        let far = self.chats.get(id).and_then(|c| c.app_waiting(said, act));
        if let Some(ask) = far {
            let asked = self.ask_app(ask);
            self.reacting.insert(asked);
            return;
        }
        if let Err(error) = self.minds.waiting(id, said, act) {
            self.notice = Some(error);
        }
    }

    fn click_waiting(&mut self, pane: PaneId, said: u64, act: WaitingAct) {
        self.set_focus(pane);
        if let Some(Pane::Bot { chat, .. }) = self.panes.get(&pane) {
            let chat = chat.clone();
            self.waiting(&chat, said, act);
        }
    }

    fn say_choice(&mut self, id: PaneId, text: String) {
        self.set_focus(id);
        let Some(Pane::Bot { chat, .. }) = self.panes.get(&id) else {
            return;
        };
        let chat = chat.clone();
        self.send(&chat, text);
    }

    fn remember_bot(&mut self) {
        if let Some(Pane::Bot { chat, .. }) = self.panes.get(&self.focus()) {
            self.talked = self.chats.get(chat).map(|c| c.bot.clone());
        }
    }

    pub fn ai_bot(&self, editing: Option<&str>) -> Option<&AiBot> {
        let talked = editing.or(self.talked.as_deref());
        let found = self.bots.iter().find(|b| Some(&*b.id) == talked);
        found.or(self.bots.first())
    }

    fn seat(&self, editing: Option<&str>) -> Seat {
        let bot = self.ai_bot(editing).map_or("", |b| &b.id);
        Seat::of_bot(&self.store, bot)
    }

    pub fn setting(&self, key: &str, editing: Option<&str>) -> String {
        match key {
            head::SETTING if self.choosing_head => say!("新しいキーを入力").into(),
            head::SETTING => self.head.label(),
            PANE_KEYS => self.keys.label().to_owned(),
            DOTS => self.grain.map_or(say!("なし"), Grain::label).to_owned(),
            LOCK_ON if self.lockable => say!("オン").into(),
            LOCK_ON => say!("オフ").into(),
            AUTO_LOCK => match self.auto_lock {
                _ if !self.lockable => say!("ロックなし").into(),
                Some(minutes) => say!("{minutes} 分後", minutes),
                None => say!("しない").into(),
            },
            "ai.provider" => self.seat(editing).provider.full_label(),
            "ai.model" => self.seat(editing).model,
            ai_rows::ACCOUNT => ai_rows::account_text(self.github.as_ref()),
            _ => match self.listed.iter().find(|e| {
                e.key == key
                    && (e.field.is_some() || ai_rows::owns(key) || key == shared::AUTO_UPDATE)
            }) {
                Some(entry) => entry.shown(),
                None => self.store.setting(key).ok().flatten().unwrap_or_default(),
            },
        }
    }

    fn key_settings(
        &mut self,
        at: &mut usize,
        held: &mut Option<String>,
        editor: &mut Option<Editor>,
        key: KeyEvent,
    ) {
        let editing = held.as_deref().filter(|_| editor.is_some());
        *at = (*at).min(self.listed.len().saturating_sub(1));
        let Some(entry) = self.listed.get(*at).cloned() else {
            return;
        };
        let name = entry.key.as_str();
        let provider = self.seat(editing).provider;
        let bot = self.ai_bot(editing).map_or(String::new(), |b| b.id.clone());
        let row = (name.to_owned(), self.seat(None).provider.full_label());
        if let Some(open) = editor {
            match key.code {
                KeyCode::Esc => *editor = None,
                KeyCode::Enter if open.unchanged() => *editor = None,
                KeyCode::Enter => {
                    let text = open.take();
                    let value = Some(text.trim()).filter(|t| !t.is_empty());
                    if name == KEY {
                        let done = value.map_or(Ok(()), |key| self.keychain.set(provider, key));
                        self.note(done.map_err(malakt_core::Error::Invalid));
                        *editor = None;
                        let listed = self.list_settings();
                        self.note(listed);
                        return;
                    }
                    let coordinator = ai_rows::coordinator_setting(provider);
                    let done = self.write(|s| match name {
                        NEW_RULE => value.map_or(Ok(()), |command| shared::add_rule(s, command)),
                        "ai.model" => seat::choose_model(s, &bot, value),
                        COORDINATOR => s.set_setting(&coordinator, value),
                        ai_rows::NAME | ai_rows::URL => match provider.compat() {
                            Some(custom) => {
                                let typed = value.unwrap_or_default();
                                let (title, url) = match name {
                                    ai_rows::NAME => (typed, custom.base),
                                    _ => (custom.name, typed),
                                };
                                ai_rows::edit_service(s, provider, title, url, custom.shape)
                            }
                            None => Ok(()),
                        },
                        _ => match &entry.field {
                            Some(field) => shared::change(s, field, value.unwrap_or_default()),
                            None => s.set_setting(name, value),
                        },
                    });
                    self.note(done);
                    *editor = None;
                    let listed = self.list_settings();
                    self.note(listed);
                }
                _ => edit(open, key),
            }
            return;
        }
        let confirmed = self.removing_service.take() == Some(provider);
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => *at = at.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => *at = (*at + 1).min(self.listed.len() - 1),
            KeyCode::Delete if name == KEY => {
                let done = ai_rows::key_state(&*self.keychain, provider).and_then(|state| {
                    match state.removable {
                        true => self.keychain.delete(provider),
                        false => Ok(()),
                    }
                });
                self.note(done.map_err(malakt_core::Error::Invalid));
                let listed = self.list_settings();
                self.note(listed);
            }
            KeyCode::Enter | KeyCode::Char(' ') => {
                use malakt_ai::Provider::{Claude, Local, OpenAi};
                if name == AUTONOMY {
                    self.unfolded = !self.unfolded;
                    let done = self.list_settings();
                    self.note(done);
                    return;
                }
                if name == KEY {
                    *editor = Some(Editor::with(""));
                    *held = Some(bot);
                    if let Some(open) = editor {
                        open.row = Some(row);
                    }
                    return;
                }
                if name == EFFORT {
                    if let Some(next) = entry.next() {
                        let next = malakt_ai::Effort::read(next);
                        let done = self.write(|s| seat::choose_effort(s, &bot, next));
                        self.note(done);
                    }
                    return;
                }
                if name == ai_rows::ACCOUNT {
                    let out = self.out.clone();
                    std::thread::spawn(move || {
                        let login = github::read_login(&github::whoami(true));
                        let _ = out.send(Msg::Github(login));
                    });
                    return;
                }
                if name == ai_rows::CHATGPT {
                    self.press_chatgpt();
                    return;
                }
                if name == shared::LOCK_NOW {
                    self.lock();
                    return;
                }
                if name == shared::AUTO_UPDATE {
                    if let Some(next) = entry.next() {
                        let next = Some(next).filter(|value| !value.is_empty());
                        let done = self.write(|s| s.set_setting(name, next));
                        self.note(done);
                        let listed = self.list_settings();
                        self.note(listed);
                    }
                    return;
                }
                if name == ai_rows::ADD {
                    let done = self.write(|s| ai_rows::add_service(s, &bot));
                    self.note(done);
                    let listed = self.list_settings();
                    self.note(listed);
                    return;
                }
                if name == ai_rows::REMOVE {
                    if confirmed {
                        let keychain = self.keychain.clone();
                        let done =
                            self.write(|s| ai_rows::remove_service(s, &*keychain, &bot, provider));
                        self.note(done);
                    } else {
                        self.removing_service = Some(provider);
                    }
                    let listed = self.list_settings();
                    self.note(listed);
                    return;
                }
                if name == ai_rows::SHAPE {
                    let next = entry.next().and_then(malakt_ai::provider::Shape::parse);
                    if let (Some(next), Some(custom)) = (next, provider.compat()) {
                        let done = self.write(|s| {
                            let (title, url) = (custom.name, custom.base);
                            ai_rows::edit_service(s, provider, title, url, next)
                        });
                        self.note(done);
                        let listed = self.list_settings();
                        self.note(listed);
                    }
                    return;
                }
                if name == ai_rows::SHELL || name == ai_rows::ACP_SHELL {
                    if let Some(next) = entry.next() {
                        let next = Some(next).filter(|id| !id.is_empty());
                        let done = self.write(|s| s.set_setting(name, next));
                        self.note(done);
                        let listed = self.list_settings();
                        self.note(listed);
                    }
                    return;
                }
                if name == ai_rows::NAME || name == ai_rows::URL {
                    *editor = Some(Editor::with(&entry.value));
                    *held = Some(bot);
                    if let Some(open) = editor {
                        open.row = Some(row);
                    }
                    return;
                }
                if name == COORDINATOR {
                    *editor = Some(Editor::with(&entry.value));
                    *held = Some(bot);
                    if let Some(open) = editor {
                        open.row = Some(row);
                    }
                    return;
                }
                if name == head::SETTING {
                    self.choosing_head = true;
                    return;
                }
                if name == LOCK_ON {
                    if !self.lockable {
                        self.want_owner(Owner::LockOn);
                    }
                    return;
                }
                if name == AUTO_LOCK {
                    let next = match self.auto_lock {
                        None => lock::AUTO_CHOICES.first().copied(),
                        Some(now) => lock::AUTO_CHOICES.into_iter().find(|m| *m > now),
                    };
                    if self.lockable {
                        let done = self.write(|s| lock::set_auto_after(s, next));
                        self.note(done);
                    }
                    return;
                }
                if let (Some(field), Some(next)) = (&entry.field, entry.next()) {
                    let done = self.write(|s| shared::change(s, field, next));
                    self.note(done);
                    return;
                }
                let next = match (name, provider) {
                    (DOTS, _) => match self.grain {
                        None => Grain::Sixth.code(),
                        Some(Grain::Sixth) => Grain::Quarter.code(),
                        Some(Grain::Quarter) => Grain::Half.code(),
                        Some(Grain::Half) => "none",
                    },
                    (PANE_KEYS, _) if self.keys == Keys::Herdr => Keys::Tmux.code(),
                    (PANE_KEYS, _) => Keys::Herdr.code(),
                    ("ai.provider", now) => {
                        let next = match now {
                            Claude => OpenAi,
                            OpenAi => Local,
                            _ => Claude,
                        };
                        let done = self.write(|s| seat::choose_provider(s, &bot, next));
                        self.note(done);
                        return;
                    }
                    _ => {
                        *editor = Some(Editor::with(&self.setting(name, None)));
                        *held = Some(bot);
                        if let Some(open) = editor {
                            open.row = Some(row);
                        }
                        return;
                    }
                };
                let done = self.write(|s| s.set_setting(name, Some(next)));
                self.note(done);
            }
            _ => {}
        }
    }

    fn press_chatgpt(&mut self) {
        use std::sync::atomic::Ordering;
        match &self.signing {
            Some(SigningIn::Waiting(cancel)) => cancel.store(true, Ordering::Relaxed),
            Some(SigningIn::Out) => {}
            None => {
                let done = self.start_chatgpt();
                self.note(done.map_err(malakt_core::Error::Invalid));
            }
        }
        let listed = self.list_settings();
        self.note(listed);
    }

    fn start_chatgpt(&mut self) -> Result<(), String> {
        let (keys, out) = (self.keychain.clone(), self.out.clone());
        let account = chatgpt::Account::load(&*keys)?;
        if account.is_some_and(|account| account.signed_in()) {
            let sign_out = self.sign_out.clone();
            self.signing = Some(SigningIn::Out);
            std::thread::spawn(move || {
                let done = sign_out(&*keys);
                let _ = out.send(Msg::ChatGpt(done));
            });
            return Ok(());
        }
        let sign_in = chatgpt::SignIn::begin(&*keys)?;
        link::open(&self.db, &sign_in.url)?;
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.signing = Some(SigningIn::Waiting(cancel.clone()));
        std::thread::spawn(move || {
            let done = sign_in
                .wait(&cancel, chatgpt::SIGN_IN_TIMEOUT)
                .and_then(|callback| chatgpt::finish_online(sign_in, callback, &*keys))
                .map(drop);
            let _ = out.send(Msg::ChatGpt(done));
        });
        Ok(())
    }

    fn signed(&mut self, done: Result<(), String>) {
        self.signing = None;
        self.keyed = None;
        match done {
            Err(error) if error != malakt_words::tell(chatgpt::CANCELED) => {
                self.notice = Some(error);
            }
            _ => {}
        }
        let listed = self.list_settings();
        self.note(listed);
    }

    fn opened_page(&mut self, at: usize, key: KeyEvent) -> Option<Box<Manage>> {
        if !matches!(key.code, KeyCode::Enter | KeyCode::Char(' ')) {
            return None;
        }
        let mut page = Box::new(Manage::new(Page::from_setting(&self.listed.get(at)?.key)?));
        page.locked = self.lockable;
        page.app = self.app_open;
        if page.of == Page::Http && self.app_open {
            self.ask_server();
        }
        if page.of == Page::Skills {
            self.store.put_folder_skills(folders::read(&self.homes));
        }
        let done = page.read(&mut self.store);
        self.note(done);
        Some(page)
    }

    fn ask_server(&mut self) {
        let asked = self.ask_app(json!({"do": "mcp", "command": "status"}));
        self.serving.insert(asked);
    }

    fn served(&mut self, told: &Value) {
        if let Some(why) = told["error"].as_str() {
            self.notice = Some(why.to_owned());
        }
        for pane in self.panes.values_mut() {
            let Pane::Settings {
                page: Some(page), ..
            } = pane
            else {
                continue;
            };
            if page.of != Page::Http {
                continue;
            }
            if told["ok"].is_object() {
                page.server = Some(told["ok"].clone());
            }
            if let Err(error) = page.read(&mut self.store) {
                self.notice = Some(error.to_string());
            }
        }
    }

    fn key_manage(&mut self, page: &mut Manage, key: KeyEvent) -> bool {
        match page.key(&mut self.store, key, edit) {
            Ok(manage::Step::Leave) => return true,
            Ok(manage::Step::Stay) => self.note(Ok(())),
            Ok(manage::Step::Said(said)) => {
                self.note(Ok(()));
                self.notice = Some(said);
            }
            Ok(manage::Step::Verify(change)) => {
                self.note(Ok(()));
                self.want_owner(Owner::Change(change));
            }
            Ok(manage::Step::Copy(text)) => {
                self.copying = Some(text);
                self.notice = Some(say!("アクセスキーをコピーしました。").into());
            }
            Ok(manage::Step::CopyCommand(text)) => {
                self.copying = Some(text);
                let done = say!("Claude Code に HTTP で登録するコマンドをコピーしました。");
                self.notice = Some(done.into());
            }
            Ok(manage::Step::Serve(ask)) => {
                self.note(Ok(()));
                let asked = self.ask_app(ask);
                self.serving.insert(asked);
            }
            Ok(manage::Step::CopyUrl(url)) => {
                self.copying = Some(url);
                self.notice = Some(say!("MCP の URL をコピーしました。").into());
            }
            Ok(manage::Step::Pair) => {
                self.note(Ok(()));
                if let Err(error) = link::open(&self.db, home::SYNC_LINK) {
                    self.notice = Some(error);
                }
            }
            Ok(manage::Step::Ran) => {
                self.note(Ok(()));
                if !self.app_open {
                    self.notice = Some(say!("アプリを開くと始まります").into());
                }
            }
            Err(error) => self.note(Err(error)),
        }
        false
    }

    fn mouse(&mut self, mouse: MouseEvent) {
        if matches!(mouse.kind, MouseEventKind::Down(_)) {
            self.quit_asked = None;
        }
        let at = (mouse.column, mouse.row).into();
        let under = self
            .inner
            .iter()
            .find(|(_, r)| r.contains(at))
            .map(|(id, _)| *id);
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                let spot = self
                    .spots
                    .iter()
                    .find(|(r, _)| r.contains(at))
                    .map(|s| s.1.clone());
                self.notice = None;
                self.choosing_head = false;
                self.help = false;
                self.naming = None;
                match spot {
                    Some(Spot::Go(go)) => return self.go(go),
                    Some(Spot::Row(id, ix)) => return self.click_row(id, ix),
                    Some(Spot::Tab(id)) => return self.set_focus(id),
                    Some(Spot::Head) => {
                        self.prefix = !self.prefix;
                        return;
                    }
                    Some(Spot::Fold(id)) => return self.toggle_fold(&id),
                    Some(Spot::Link(url)) => return self.open_link(&url),
                    Some(Spot::Say(id, text)) => return self.say_choice(id, text),
                    Some(Spot::Waiting(id, said, act)) => return self.click_waiting(id, said, act),
                    Some(Spot::Call(id, ix)) => return self.click_call(id, ix),
                    None => {}
                }
                match under {
                    Some(id) => {
                        self.set_focus(id);
                        self.pressed = Some(id);
                        self.mouse_in_shell(id, Button::Left, Press::Press, mouse);
                    }
                    None => self.dragged = self.border_at(mouse.column, mouse.row),
                }
            }
            MouseEventKind::Drag(MouseButton::Left) => {
                let Some(path) = &self.dragged else {
                    if let Some(id) = self.pressed.or(under) {
                        self.mouse_in_shell(id, Button::Left, Press::Move, mouse);
                    }
                    return;
                };
                let found = self.layout.borders().into_iter().find(|(p, ..)| p == path);
                if let Some((path, across, r, _)) = found {
                    let (x, y) = self.share(mouse.column, mouse.row);
                    let ratio = if across {
                        (x - r.x) / r.w
                    } else {
                        (y - r.y) / r.h
                    };
                    self.layout.set_ratio(&path, ratio);
                }
            }
            MouseEventKind::Up(_) => {
                let pressed = self.pressed.take().or(under);
                if let (None, Some(id)) = (self.dragged.take(), pressed) {
                    self.mouse_in_shell(id, Button::Left, Press::Release, mouse);
                }
            }
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                let up = mouse.kind == MouseEventKind::ScrollUp;
                match under.and_then(|id| self.panes.get_mut(&id)) {
                    Some(
                        Pane::Bot {
                            history: Some(_), ..
                        }
                        | Pane::Bot { react: Some(_), .. },
                    ) => {
                        let code = if up { KeyCode::Up } else { KeyCode::Down };
                        if let Some(id) = under {
                            let focused = self.focus();
                            self.set_focus(id);
                            self.inside(KeyEvent::new(code, KeyModifiers::NONE));
                            self.set_focus(focused);
                        }
                    }
                    Some(Pane::Bot {
                        chooser: Some(_), ..
                    }) => {
                        let known = Known::read(&self.store);
                        let around =
                            Around::of(self.app_open, &self.keyed, &self.found, &self.lookups);
                        if let Some(Pane::Bot {
                            chooser: Some(chooser),
                            ..
                        }) = under.and_then(|id| self.panes.get_mut(&id))
                        {
                            chooser.step(up, &known, around);
                        }
                    }
                    Some(Pane::Bot {
                        back, link, picked, ..
                    }) => {
                        *link = None;
                        *picked = None;
                        *back = if up {
                            *back + 3
                        } else {
                            back.saturating_sub(3)
                        };
                    }
                    Some(Pane::Tasks(list)) => {
                        list.step(up);
                        list.open_chosen();
                        self.note(Ok(()));
                    }
                    Some(Pane::Settings {
                        page: Some(page), ..
                    }) => page.scroll(up),
                    Some(Pane::Settings {
                        at, editor: None, ..
                    }) if up => {
                        *at = at.saturating_sub(1);
                    }
                    Some(Pane::Pick { query, .. }) => {
                        let query = query.text();
                        let picks = self.picks(&query);
                        if let Some(Pane::Pick { cursor, .. }) =
                            under.and_then(|id| self.panes.get_mut(&id))
                        {
                            cursor.step(up, &picks);
                        }
                    }
                    Some(Pane::Settings {
                        at, editor: None, ..
                    }) => {
                        *at = (*at + 1).min(self.listed.len().saturating_sub(1));
                    }
                    Some(Pane::Notices(listed)) => {
                        if let Some(at) = notices::chosen(&self.notices, listed.held.as_deref()) {
                            let at = match up {
                                true => at.saturating_sub(1),
                                false => (at + 1).min(self.notices.len() - 1),
                            };
                            listed.held = Some(self.notices[at].id.clone());
                        }
                    }
                    Some(Pane::Home(_)) => {
                        if let Some(id) = under {
                            if let Some(Pane::Home(mut home)) = self.panes.remove(&id) {
                                self.step_home(&mut home, up);
                                self.panes.insert(id, Pane::Home(home));
                            }
                        }
                    }
                    Some(Pane::Pages(held)) => {
                        *held = pages::stepped(&self.pages, held.as_deref(), up);
                    }
                    Some(Pane::Shell(id)) => {
                        if let (Some(tab), Some(pane)) = (self.shells.get(id), under) {
                            let at = self.place_in(pane, mouse);
                            let key = malakt_term::Key::default();
                            tab.terminal.wheel(if up { 3 } else { -3 }, at, &key);
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn place_in(&self, id: PaneId, mouse: MouseEvent) -> (usize, usize) {
        let area = self.inner.get(&id).copied().unwrap_or_default();
        (
            mouse.column.saturating_sub(area.x) as usize,
            mouse.row.saturating_sub(area.y) as usize,
        )
    }

    fn mouse_in_shell(&self, id: PaneId, button: Button, press: Press, mouse: MouseEvent) {
        if let Some(Pane::Shell(shell)) = self.panes.get(&id) {
            if let Some(tab) = self.shells.get(shell) {
                let at = self.place_in(id, mouse);
                let key = malakt_term::Key::default();
                tab.terminal.mouse(button, press, at, &key);
            }
        }
    }

    fn click_row(&mut self, id: PaneId, ix: usize) {
        self.set_focus(id);
        let picks = match self.panes.get(&id) {
            Some(Pane::Pick { query, .. }) => self.picks(&query.text()),
            _ => Vec::new(),
        };
        let landed = match self.panes.get(&id) {
            Some(Pane::Home(home)) => self.home_rows(home).into_iter().nth(ix),
            _ => None,
        };
        let enter = match self.panes.get_mut(&id) {
            Some(Pane::Pick { cursor, .. }) => {
                cursor.choose(ix, &picks);
                true
            }
            Some(Pane::Bot {
                react: Some(react), ..
            }) => {
                react.at = ix;
                true
            }
            Some(Pane::Bot {
                history: Some(history),
                ..
            }) => {
                history.at = ix;
                true
            }
            Some(Pane::Bot {
                chooser: Some(chooser),
                ..
            }) => {
                let around = Around::of(self.app_open, &self.keyed, &self.found, &self.lookups);
                chooser.point(ix, &Known::read(&self.store), around);
                true
            }
            Some(Pane::Settings {
                page: Some(page), ..
            }) => {
                page.hover(ix);
                true
            }
            Some(Pane::Settings { at, editor, .. }) if *at == ix && editor.is_some() => false,
            Some(Pane::Settings { at, editor, .. }) => {
                *at = ix;
                *editor = None;
                true
            }
            Some(Pane::Pages(held)) => {
                *held = self.pages.get(ix).map(|one| one.id.clone());
                true
            }
            Some(Pane::Home(home)) => {
                home.held = landed.map(|(id, _)| id);
                true
            }
            Some(Pane::Notices(listed)) => {
                listed.held = self.notices.get(ix).map(|n| n.id.clone());
                true
            }
            Some(Pane::Tasks(list)) => {
                let again = list.chosen_row() == Some(ix);
                list.choose(ix);
                list.typing == Typing::None && (again || list.open.is_some())
            }
            _ => false,
        };
        if enter {
            self.inside(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        }
    }

    fn share(&self, x: u16, y: u16) -> (f32, f32) {
        (
            f32::from(x.saturating_sub(self.area.x)) / f32::from(self.area.width.max(1)),
            f32::from(y.saturating_sub(self.area.y)) / f32::from(self.area.height.max(1)),
        )
    }

    fn border_at(&self, x: u16, y: u16) -> Option<Vec<bool>> {
        let (x, y) = self.share(x, y);
        let (dx, dy) = (
            1.5 / f32::from(self.area.width.max(1)),
            1.5 / f32::from(self.area.height.max(1)),
        );
        self.layout
            .borders()
            .into_iter()
            .find(|(_, across, r, ratio)| {
                if *across {
                    (x - r.x - r.w * ratio).abs() < dx && (r.y..r.y + r.h).contains(&y)
                } else {
                    (y - r.y - r.h * ratio).abs() < dy && (r.x..r.x + r.w).contains(&x)
                }
            })
            .map(|(path, ..)| path)
    }

    fn paste(&mut self, text: &str) {
        self.quit_asked = None;
        let text = &text.replace("\r\n", "\n").replace('\r', "\n");
        if let Some(naming) = &mut self.naming {
            naming.editor.insert(text);
            return;
        }
        let focus = self.focus();
        match self.panes.get_mut(&focus) {
            Some(Pane::Bot {
                react: Some(react), ..
            }) => {
                react.query.insert(text);
                react.typed();
            }
            Some(Pane::Bot {
                history: Some(history),
                ..
            }) => {
                history.query.insert(text);
                history.at = 0;
            }
            Some(Pane::Shell(id)) => {
                if let Some(tab) = self.shells.get(id) {
                    tab.terminal.paste(text);
                }
            }
            Some(Pane::Bot {
                chooser: Some(chooser),
                ..
            }) => {
                chooser.query_mut().insert(text);
                let around = Around::of(self.app_open, &self.keyed, &self.found, &self.lookups);
                chooser.typed(&Known::read(&self.store), around);
            }
            Some(Pane::Bot { editor, link, .. }) => {
                *link = None;
                editor.insert(text);
                let editor = editor.clone();
                self.load_calls(&editor);
            }
            Some(Pane::Pick { query, .. }) => {
                query.insert(text);
                let query = query.text();
                let picks = self.picks(&query);
                if let Some(Pane::Pick { cursor, .. }) = self.panes.get_mut(&focus) {
                    cursor.choose(0, &picks);
                }
            }
            Some(Pane::Tasks(list)) if list.typing != Typing::None => {
                list.editor.insert(text);
                list.search_typed();
                self.note(Ok(()));
            }
            Some(Pane::Settings {
                editor: Some(editor),
                ..
            }) => editor.insert(text),
            Some(Pane::Settings {
                page: Some(page), ..
            }) => page.paste(text),
            _ => {}
        }
    }

    fn end_exited_shells(&mut self) {
        let ended: Vec<u32> = self
            .shells
            .iter()
            .filter(|(_, tab)| tab.terminal.exited())
            .map(|(id, _)| *id)
            .collect();
        for id in ended {
            self.shells.remove(&id);
            for pane in self.panes.values_mut() {
                if matches!(pane, Pane::Shell(held) if *held == id) {
                    *pane = Pane::pick();
                }
            }
        }
    }

    pub fn busy(&self) -> bool {
        self.chats.values().any(Chat::busy)
    }

    fn working(&self) -> bool {
        self.busy() || self.errands.busy() || !self.shells.is_empty()
    }
}

impl TaskList {
    fn search_typed(&mut self) {
        if self.typing == Typing::Search {
            self.query.q = self.editor.text();
            self.cursor = Cursor::default();
        }
    }

    pub fn of(place: Place) -> Self {
        Self {
            place,
            rows: Vec::new(),
            empty: "",
            counts: view::Counts::default(),
            folded_out: HashSet::new(),
            cursor: Cursor::default(),
            query: view::ListQuery::default(),
            listing: view::Listing::default(),
            typing: Typing::None,
            editor: Editor::default(),
            open: None,
            related: Related::default(),
            comment: None,
        }
    }

    pub fn chosen_comment(&self) -> Option<&Comment> {
        let (_, comments) = self.open.as_ref()?;
        let chosen = self.comment.as_deref()?;
        comments.iter().find(|comment| comment.id == chosen)
    }

    fn step_comment(&mut self, up: bool) {
        let Some((_, comments)) = &self.open else {
            return;
        };
        let at = comments
            .iter()
            .position(|comment| Some(&comment.id) == self.comment.as_ref());
        let next = match (at, up) {
            (Some(at), true) => at.saturating_sub(1),
            (Some(at), false) => (at + 1).min(comments.len().saturating_sub(1)),
            (None, true) => comments.len().saturating_sub(1),
            (None, false) => 0,
        };
        self.comment = comments.get(next).map(|comment| comment.id.clone());
    }

    pub fn at(&self) -> usize {
        self.cursor.at
    }

    pub fn chosen_row(&self) -> Option<usize> {
        let row = self.rows.get(self.cursor.at)?;
        (self.cursor.held.as_deref() == Some(row.id())).then_some(self.cursor.at)
    }

    fn chosen_entry(&self) -> Option<&Entry> {
        self.rows.get(self.chosen_row()?)
    }

    fn ids(&self) -> Vec<String> {
        self.rows.iter().map(|row| row.id().to_owned()).collect()
    }

    pub(crate) fn show(&mut self, task: Task, tab: view::Tab) {
        self.query.tab = tab;
        self.cursor.held = Some(task.id.clone());
        self.open = Some((task, Vec::new()));
    }

    pub fn choose(&mut self, ix: usize) {
        if self.typing == Typing::Comment {
            return;
        }
        self.cursor.choose(ix, &self.ids());
    }

    fn step(&mut self, up: bool) {
        if self.typing == Typing::Comment {
            return;
        }
        self.cursor.step(up, &self.ids());
    }

    pub fn on_folder(&self) -> bool {
        matches!(self.chosen_entry(), Some(Entry::Folder { .. }))
    }

    fn chosen(&self) -> Option<Arc<Task>> {
        match self.chosen_entry()? {
            Entry::Task { task, .. } => Some(task.clone()),
            Entry::Folder { .. } => None,
        }
    }

    fn target(&self) -> Option<Arc<Task>> {
        match (self.chosen_entry(), &self.open) {
            (None, Some((task, _))) => Some(Arc::new(task.clone())),
            _ => self.chosen(),
        }
    }

    fn enter_row(&mut self) {
        let Some(row) = self.chosen_row() else {
            return;
        };
        match &self.rows[row] {
            Entry::Folder { id, open: true, .. } => {
                self.folded_out.remove(id);
            }
            Entry::Folder { id, .. } => {
                self.folded_out.insert(id.clone());
            }
            Entry::Task { task, .. } => self.open = Some(((**task).clone(), Vec::new())),
        }
    }

    fn open_chosen(&mut self) {
        if self.typing == Typing::Comment {
            return;
        }
        let chosen = self.chosen();
        if let (Some((open, _)), Some(task)) = (&mut self.open, chosen) {
            if open.id != task.id {
                *open = (*task).clone();
            }
        }
    }

    pub(crate) fn read(&mut self, store: &Store, me: Option<&str>) -> malakt_core::Result<()> {
        let scope = match &self.place {
            Place::All => Scope::All,
            Place::Unfiled => Scope::Unfiled,
            Place::Workspace(id) => Scope::Workspace(id),
        };
        let tasks = store.listed_tasks(scope)?;
        let people = store.people()?;
        let workspaces = store.workspaces()?;
        self.query.forget_missing(&workspaces);
        let query = self.query.in_place(self.place == Place::All);
        let (counts, outline) = self.listing.read(&view::Source {
            tasks: &tasks,
            inner_texts: store.searched_texts(&self.query)?.as_ref(),
            people: &people,
            self_id: me,
            timing: view::Timing {
                workspaces: &workspaces,
                standard: store.time_basis_standard()?,
                now: malakt_core::now_ms(),
            },
            query: &query,
            root: match &self.place {
                Place::Workspace(id) => Some(id),
                _ => None,
            },
            open: &self.folded_out,
        });
        self.empty = view::empty_text(&tasks, &query);
        self.counts = counts;
        self.rows = outline
            .rows
            .iter()
            .map(|row| match *row {
                view::ListRow::Folder {
                    workspace,
                    depth,
                    count,
                    open,
                } => Entry::Folder {
                    id: workspaces[workspace].id.clone(),
                    name: workspaces[workspace].name.clone(),
                    depth,
                    count,
                    open,
                },
                view::ListRow::Task { index, depth } => Entry::Task {
                    task: tasks[outline.visible[index]].clone(),
                    depth,
                },
            })
            .collect();
        self.cursor.follow(&self.ids());
        if let Some((task, comments)) = &mut self.open {
            match store.task(&task.id) {
                Err(malakt_core::Error::NotFound(_)) if self.typing == Typing::Comment => {}
                Err(malakt_core::Error::NotFound(_)) => self.open = None,
                found => {
                    *task = found?;
                    *comments = store.comments(&task.id)?;
                    let parent = task.parent_id.as_deref();
                    let subtasks = store.subtasks(&task.id)?.into_iter();
                    let attached = store.attachments(&task.id)?.into_iter();
                    let repeat = store.repeat(&task.id)?;
                    let instruction = repeat.as_ref().map(|r| r.ai.clone());
                    let instruction = instruction.filter(|text| !text.is_empty());
                    let repeat = repeat.map(|r| r.rule.label());
                    self.related = Related {
                        repeat,
                        instruction,
                        parent: parent.and_then(|id| store.task(id).ok()).map(|t| t.title),
                        subtasks: subtasks.map(|t| (t.status, t.title)).collect(),
                        attached: attached.map(|file| file.name).collect(),
                    };
                }
            }
        }
        Ok(())
    }
}

fn arrow(code: KeyCode) -> Option<String> {
    Some(match code {
        KeyCode::Left => "←".into(),
        KeyCode::Down => "↓".into(),
        KeyCode::Up => "↑".into(),
        KeyCode::Right => "→".into(),
        KeyCode::Tab | KeyCode::BackTab => "Tab".into(),
        KeyCode::Char(c) => c.to_string(),
        _ => return None,
    })
}

fn newline(key: KeyEvent) -> bool {
    key.modifiers
        .intersects(KeyModifiers::SHIFT | KeyModifiers::ALT)
}

pub(crate) fn edit(editor: &mut Editor, key: KeyEvent) {
    match key.code {
        KeyCode::Enter => editor.insert("\n"),
        KeyCode::Char('j') if key.modifiers.contains(KeyModifiers::CONTROL) => editor.insert("\n"),
        KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
            editor.insert(&c.to_string());
        }
        code => {
            if let Some(name) = shell::name_of(code) {
                editor.press(&name);
            }
        }
    }
}

struct Guest {
    id: u64,
    stream: TcpStream,
    screen: ratatui::Terminal<CrosstermBackend<std::io::BufWriter<wire::Frames>>>,
}

impl Guest {
    fn new(id: u64, stream: TcpStream, cols: u16, rows: u16) -> std::io::Result<Self> {
        let mut writer =
            std::io::BufWriter::with_capacity(1 << 16, wire::Frames(stream.try_clone()?));
        writer.write_all(b"\x1b[2J")?;
        let viewport = Viewport::Fixed(Rect::new(0, 0, cols, rows));
        let screen = ratatui::Terminal::with_options(
            CrosstermBackend::new(writer),
            TerminalOptions { viewport },
        )?;
        Ok(Self { id, stream, screen })
    }
}

fn welcome(stream: TcpStream, id: u64, token: &str, out: &Sender<Msg>) {
    let Ok(reader) = stream.try_clone() else {
        return;
    };
    let mut inputs = door::hear(reader);
    match inputs.next() {
        Some(Sent::Hello {
            token: given,
            cols,
            rows,
            tall,
        }) if given == token => {
            let _ = out.send(Msg::Join(id, stream, (cols, rows), tall));
        }
        Some(Sent::Stop { token: given }) if given == token => {
            let _ = out.send(Msg::Stop);
            return;
        }
        Some(Sent::Busy { token: given }) if given == token => {
            let _ = out.send(Msg::Busy(stream));
            return;
        }
        _ => return,
    }
    for sent in inputs {
        let _ = out.send(match sent {
            Sent::Input(event) => Msg::Input(id, event),
            Sent::Unlocked => Msg::Unlock(id, Ok(())),
            Sent::Refused(why) => Msg::Unlock(id, Err(why)),
            Sent::Hello { .. } | Sent::Stop { .. } | Sent::Busy { .. } => continue,
        });
    }
    let _ = out.send(Msg::Leave(id));
}

pub fn serve(db: &Path) -> Result<(), String> {
    let Some(_sole) = wire::sole(db)? else {
        return Ok(());
    };
    let (out, inbox) = channel();
    let homes = malakt_ai::tools::skill_home().into_iter().collect();
    let mut app = App::new(db, homes, out.clone()).map_err(|e| e.to_string())?;
    let (listener, token) = wire::listen(db)?;
    std::thread::spawn(move || {
        for (id, stream) in (1..).zip(listener.incoming()) {
            if let Ok(stream) = stream {
                let _ = stream.set_nodelay(true);
                let (token, out) = (token.clone(), out.clone());
                std::thread::spawn(move || welcome(stream, id, &token, &out));
            }
        }
    });
    run(&mut app, &inbox);
    Ok(())
}

fn run(app: &mut App, inbox: &Receiver<Msg>) {
    let mut guest: Option<Guest> = None;
    let mut ticked = Instant::now();
    loop {
        let wait = match (&guest, app.busy() || app.quit_asked.is_some()) {
            (Some(_), true) => BUSY_TICK,
            (Some(_), false) => LOOK,
            (None, _) => IDLE_TICK,
        };
        let first = inbox.recv_timeout(wait).ok();
        app.beat(&view::now());
        let lapsed = app.lapse(Instant::now());
        let due = ticked.elapsed()
            >= match app.busy() {
                true => BUSY_TICK,
                false => IDLE_TICK,
            };
        if first.is_none() || due {
            if due {
                app.tick += 1;
                ticked = Instant::now();
            }
            let changed = app.store.data_version().is_ok_and(|v| v != app.seen);
            let changed = changed || home::held(&app.db) != app.app_open;
            if changed || due && (app.locked || app.tick.is_multiple_of(30)) {
                app.note(Ok(()));
            } else if first.is_none() && !app.busy() && !lapsed {
                continue;
            }
        }
        for msg in first.into_iter().chain(inbox.try_iter()) {
            match msg {
                Msg::Join(id, stream, (cols, rows), tall) => {
                    app.tall = tall;
                    if let Some(old) = guest.take() {
                        let _ = old.stream.shutdown(Shutdown::Both);
                    }
                    guest = Guest::new(id, stream, cols, rows).ok();
                    app.joined();
                }
                Msg::Leave(id) => {
                    if guest.as_ref().is_some_and(|g| g.id == id) {
                        guest = None;
                        app.left();
                    }
                }
                Msg::Unlock(id, answer) => {
                    if guest.as_ref().is_some_and(|g| g.id == id) {
                        app.unlocked(answer);
                    }
                }
                Msg::Input(id, event) => {
                    let Some(on) = guest.as_mut().filter(|g| g.id == id) else {
                        continue;
                    };
                    if !matches!(event, Event::Resize(..)) {
                        app.used_at = malakt_core::now_ms() / 1000;
                    }
                    let stay = match event {
                        Event::Resize(cols, rows) => {
                            on.screen.resize(Rect::new(0, 0, cols, rows)).is_ok()
                        }
                        Event::Key(key) if key.kind == KeyEventKind::Release => true,
                        Event::Key(key) if app.locked && head::leaves_the_lock(key) => false,
                        Event::Key(_) if app.locked => {
                            if app.unlock != Unlock::Asking {
                                app.unlock = Unlock::Asking;
                                let action = say!("ロックを解除");
                                let _ = wire::ask_verify(&mut on.stream, action);
                            }
                            true
                        }
                        Event::Key(key) => app.key(key),
                        Event::Mouse(mouse) if !app.locked => {
                            app.mouse(mouse);
                            true
                        }
                        Event::Paste(text) if !app.locked => {
                            app.paste(&text);
                            true
                        }
                        _ => true,
                    };
                    app.remember_bot();
                    if let Some(action) = app.asks_owner() {
                        let _ = wire::ask_verify(&mut on.stream, action);
                    }
                    if let Some(text) = app.copying.take() {
                        let _ = wire::copy(&mut on.stream, &text);
                    }
                    if !stay {
                        let _ = on.stream.shutdown(Shutdown::Both);
                        guest = None;
                        app.left();
                    }
                }
                Msg::Shell => {}
                Msg::Bot(id) => app.heard(&id),
                Msg::Fault(why) => app.notice = Some(why),
                Msg::Errand(told) => app.errand(told),
                Msg::Keyed(keyed) => app.keyed = Some(keyed),
                Msg::Found(found) => app.found.get_or_insert_default().extend(found),
                Msg::Github(login) => app.github = Some(login),
                Msg::ChatGpt(done) => app.signed(done),
                Msg::Listed(want, listed) => app.listed(&want, listed),
                Msg::Desk(told) => app.told(&told),
                Msg::DeskGone => app.desk_gone(),
                Msg::Busy(mut stream) => {
                    app.end_exited_shells();
                    let busy = app.working();
                    let _ = door::say(&mut stream, &busy);
                }
                Msg::Stop => {
                    for tab in app.shells.values() {
                        tab.terminal.kill();
                    }
                    if let Some(guest) = guest {
                        let _ = guest.stream.shutdown(Shutdown::Both);
                    }
                    return;
                }
            }
        }
        app.end_exited_shells();
        app.keep_open(malakt_core::now_ms() / 1000);
        app.settle_dock();
        app.watch_usage(Instant::now());
        if let Some(on) = &mut guest {
            if on.screen.draw(|frame| draw::all(app, frame)).is_err() {
                guest = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use malakt_core::{bots::BotPatch, repeat::Rule, routine::RoutinePatch, TaskDraft};

    fn ctrl(app: &mut App, c: char) {
        app.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL));
    }

    fn bot_chat(app: &App) -> String {
        match app.panes.get(&app.focus()) {
            Some(Pane::Bot { chat, .. }) => app.chats[chat].id().to_owned(),
            _ => panic!(),
        }
    }

    fn settings_at(app: &mut App, key: &str) {
        app.go(Go::Settings);
        let at = app.listed.iter().position(|e| e.key == key).unwrap();
        for _ in 0..at {
            press(app, KeyCode::Down);
        }
    }

    #[test]
    fn the_saved_sort_is_applied_to_the_first_list_after_unlocking() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("q7.sqlite3");
        let mut store = Store::open(&db).unwrap();
        lock::enable(&mut store).unwrap();
        store.set_setting(filter::DESCENDING, Some("1")).unwrap();
        let (out, _inbox) = channel();
        let mut app = App::new(&db, Vec::new(), out).unwrap();
        app.unlock = Unlock::Asking;
        app.unlocked(Ok(()));
        let descending = app.panes.values().any(|pane| match pane {
            Pane::Tasks(list) => list.query.descending,
            _ => false,
        });
        assert!(descending);
    }

    #[test]
    fn a_skill_in_a_folder_is_listed_in_the_settings() {
        let (dir, mut app) = open_app();
        let skill = dir.path().join(".claude/skills/q7xk2m");
        std::fs::create_dir_all(&skill).unwrap();
        let text = "---\nname: q7xk2m\ndescription: 名前はまだ無い。\n---\n吾輩は猫である。";
        std::fs::write(skill.join("SKILL.md"), text).unwrap();
        app.homes = vec![Home::at(dir.path())];
        app.go(Go::Settings);
        let at = app.listed.iter().position(|e| e.key == manage::SKILLS);
        let enter = KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE);
        let page = app.opened_page(at.unwrap(), enter).unwrap();
        assert!(page.lines.iter().any(|line| line.name == "q7xk2m"));
    }

    #[test]
    fn the_filter_panel_narrows_the_list_and_closes() {
        let (_dir, mut app) = open_app();
        press(&mut app, KeyCode::Char('f'));
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Esc);
        match app.panes.get(&app.focus()) {
            Some(Pane::Tasks(list)) => {
                assert_eq!(list.query.status, Some(malakt_core::Status::ALL[0]));
                assert!(list.typing == Typing::None);
            }
            _ => panic!(),
        }
    }

    #[test]
    fn a_model_list_that_arrives_is_saved_and_the_lookup_ends() {
        let (_dir, mut app) = open_app();
        let want = Want {
            provider: malakt_ai::Provider::parse("acp-codex").unwrap(),
            shell: None,
            model: String::new(),
            picked: false,
            again: false,
        };
        app.lookups.start(&want, Instant::now());
        let told = serde_json::json!([{"id": "k3v8", "name": null, "api": null, "efforts": [],
            "tools": null, "vision": null, "context": null}]);
        app.listed(&want, Ok(serde_json::from_value(told).unwrap()));
        let saved = app.store.setting(malakt_ai::acp_options::MODELS_SETTING);
        assert!(saved.unwrap().unwrap().contains("k3v8"));
        assert!(!app.lookups.busy(&want.key()));
    }

    #[test]
    fn the_lock_turns_on_only_after_the_passkey_passes() {
        let (_dir, mut app) = open_app();
        settings_at(&mut app, LOCK_ON);
        for (answer, on) in [(Err(Refusal::NoPasskey), false), (Ok(()), true)] {
            press(&mut app, KeyCode::Enter);
            assert!(app.asks_owner().is_some());
            assert!(app.asks_owner().is_none());
            app.unlocked(answer);
            assert_eq!(lock::is_enabled(&app.store).unwrap(), on);
            assert!(!app.locked);
        }
        press(&mut app, KeyCode::Enter);
        assert!(app.asks_owner().is_none());
    }

    #[test]
    fn an_api_key_is_registered_and_deleted_without_being_shown() {
        let (_dir, mut app) = open_app();
        settings_at(&mut app, KEY);
        press(&mut app, KeyCode::Enter);
        typed(&mut app, "r5vbn8qkw2ze");
        press(&mut app, KeyCode::Enter);
        let provider = app.seat(None).provider;
        let kept = app.keychain.get(provider).unwrap();
        assert_eq!(kept.as_deref(), Some("r5vbn8qkw2ze"));
        assert_eq!(app.setting(KEY, None), "••••w2ze");
        press(&mut app, KeyCode::Delete);
        assert_eq!(app.keychain.get(provider).unwrap(), None);
    }

    fn saved_chat(app: &mut App, id: &str, bot: &str, title: &str) {
        let item = json!({"k": "user", "t": title});
        let chat = json!({"id": id, "bot": bot, "items": [item]});
        chats::save(&mut app.store, id, &chat).unwrap();
        let row = chats::Row {
            id: id.into(),
            title: title.into(),
            bot: Some(bot.into()),
            ..Default::default()
        };
        chats::touch(&mut app.store, row).unwrap();
        app.note(Ok(()));
    }

    fn open_from_history(app: &mut App, title: &str) {
        ctrl(app, 'o');
        typed(app, title);
        press(app, KeyCode::Enter);
    }

    #[test]
    fn a_draft_stays_with_its_bot_when_a_chat_of_another_bot_is_opened() {
        let (_dir, mut app) = open_app();
        let first = app.bots[0].id.clone();
        let second = app.store.create_ai_bot("w5t2n6", "").unwrap().id;
        saved_chat(&mut app, "q7xk", &first, "h3vz");
        saved_chat(&mut app, "m8k3", &second, "v9p4");
        app.go(Go::Chat("c4".into()));
        app.chats.insert("c4".into(), Chat::new("c4", &first));
        typed(&mut app, "k3v8x1");
        for (title, chat, draft) in [("v9p4", "m8k3", ""), ("h3vz", "q7xk", "k3v8x1")] {
            open_from_history(&mut app, title);
            assert_eq!(bot_chat(&app), chat);
            assert_eq!(bot_text(&app), draft);
        }
    }

    #[test]
    fn a_follow_up_taken_after_the_answer_ended_is_followed_again() {
        let (_dir, mut app) = open_app();
        let mut chat = Chat::new("c4", &app.bots[0].id);
        chat.say_in_app("q7xk");
        chat.told_by_app(&json!({"running": false, "steps": [], "text": "w5t2"}));
        app.chats.insert("c4".into(), chat);
        app.added.insert(7, ("c4".into(), "m8k3".into()));
        app.told(&json!({"id": 7, "ok": null}));
        assert!(app.chats["c4"].in_app() && app.chats["c4"].busy());
        let last = app.chats["c4"].items().last().unwrap();
        assert_eq!(last["t"], "m8k3");
    }

    #[test]
    fn a_chat_is_found_in_the_list_and_opened() {
        let (_dir, mut app) = open_app();
        let bot = app.bots[0].id.clone();
        for (id, title) in [("q7xk", "w5t2"), ("m8k3", "v9p4")] {
            let item = json!({"k": "user", "t": title});
            let chat = json!({"id": id, "bot": bot, "items": [item]});
            chats::save(&mut app.store, id, &chat).unwrap();
            let row = chats::Row {
                id: id.into(),
                title: title.into(),
                bot: Some(bot.clone()),
                ..Default::default()
            };
            chats::touch(&mut app.store, row).unwrap();
        }
        app.go(Go::Bot(bot));
        assert_eq!(bot_chat(&app), "m8k3");
        ctrl(&mut app, 'o');
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Enter);
        assert_eq!(bot_chat(&app), "q7xk");
        ctrl(&mut app, 'o');
        typed(&mut app, "v9");
        press(&mut app, KeyCode::Enter);
        assert_eq!(bot_chat(&app), "m8k3");
    }

    #[test]
    fn a_reaction_is_put_on_the_chosen_message_and_taken_off_again() {
        let (_dir, mut app) = open_app();
        let bot = app.bots[0].id.clone();
        let items = json!([{"k": "user", "t": "w5t2"}, {"k": "assistant", "t": "v9p4"}]);
        let chat = json!({"id": "q7xk", "bot": bot, "items": items});
        chats::save(&mut app.store, "q7xk", &chat).unwrap();
        let row = chats::Row {
            id: "q7xk".into(),
            bot: Some(bot.clone()),
            ..Default::default()
        };
        chats::touch(&mut app.store, row).unwrap();
        app.go(Go::Bot(bot));
        let marks = |app: &App| {
            let saved = chats::load(&app.store, "q7xk").unwrap().unwrap();
            chats::Marks::of(&saved["items"][0]).reactions.len()
        };
        for after in [1, 0] {
            ctrl(&mut app, 'r');
            press(&mut app, KeyCode::Down);
            press(&mut app, KeyCode::Enter);
            press(&mut app, KeyCode::Enter);
            assert_eq!(marks(&app), after);
        }
    }

    #[test]
    fn enter_opens_and_closes_a_folder_and_opens_a_task() {
        let mut store = Store::open_in_memory().unwrap();
        let top = store.create_workspace(None, "k7").unwrap().id;
        let sub = store.create_workspace(Some(&top), "m3").unwrap().id;
        for (home, title) in [(&top, "a1"), (&sub, "b2")] {
            let draft = TaskDraft::titled(title);
            store.create_task(Some(home), &draft).unwrap();
        }
        let mut list = TaskList::of(Place::Workspace(top));
        let read = |list: &mut TaskList| {
            list.read(&store, None).unwrap();
            let rows = list.rows.iter().map(|row| match row {
                Entry::Folder { name, count, .. } => format!("{name} {count}"),
                Entry::Task { task, depth } => format!("{depth}:{}", task.title),
            });
            rows.collect::<Vec<_>>()
        };
        assert_eq!(read(&mut list), ["m3 1", "0:a1"]);
        assert!(list.chosen().is_none());
        list.enter_row();
        assert_eq!(read(&mut list), ["m3 1", "1:b2", "0:a1"]);
        list.enter_row();
        assert_eq!(read(&mut list), ["m3 1", "0:a1"]);
        list.choose(1);
        list.enter_row();
        assert_eq!(list.open.as_ref().unwrap().0.title, "a1");
    }

    fn ctrl_c(app: &mut App) -> bool {
        app.key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL))
    }

    #[test]
    fn a_second_ctrl_c_closes_the_screen_and_another_input_starts_over() {
        let (_dir, mut app) = open_app();
        assert!(ctrl_c(&mut app));
        assert!(!ctrl_c(&mut app));
        assert!(ctrl_c(&mut app));
        press(&mut app, KeyCode::Down);
        assert_eq!(app.quit_asked, None);
        assert!(ctrl_c(&mut app));
        app.paste("q7");
        assert_eq!(app.quit_asked, None);
    }

    #[test]
    fn the_wait_for_a_second_ctrl_c_ends_after_two_seconds() {
        let (_dir, mut app) = open_app();
        assert!(ctrl_c(&mut app));
        let at = app.quit_asked.unwrap();
        assert!(!app.lapse(at + QUIT_WAIT - Duration::from_millis(1)));
        assert!(app.lapse(at + QUIT_WAIT));
        assert_eq!(app.quit_asked, None);
        app.quit_asked = Instant::now().checked_sub(QUIT_WAIT);
        assert!(ctrl_c(&mut app));
    }

    #[test]
    fn ctrl_c_in_a_shell_pane_never_closes_the_screen() {
        let (_dir, mut app) = open_app();
        let focus = app.focus();
        app.panes.insert(focus, Pane::Shell(7));
        assert!(ctrl_c(&mut app));
        assert!(ctrl_c(&mut app));
        assert_eq!(app.quit_asked, None);
    }

    #[test]
    fn the_keys_of_a_task_change_its_title_priority_due_date_and_state() {
        let (_dir, mut app) = open_with_tasks(1);
        let id = row_id(&app, 0);
        press(&mut app, KeyCode::Char('e'));
        typed(&mut app, "k3");
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Char('p'));
        press(&mut app, KeyCode::Char('d'));
        typed(&mut app, "2026-07-11");
        press(&mut app, KeyCode::Enter);
        let task = app.store.task(&id).unwrap();
        assert!(task.title.ends_with("k3"));
        assert_eq!(task.priority, 1);
        assert_eq!(task.due.as_deref(), Some("2026-07-11"));
        press(&mut app, KeyCode::Char('r'));
        assert_eq!(list(&app).query.sort, view::Sort::Priority);
        press(&mut app, KeyCode::Char('x'));
        assert_eq!(app.store.task(&id).unwrap().status, Status::Cancelled);
    }

    #[test]
    fn the_keys_of_a_task_change_its_start_date_and_description() {
        let (_dir, mut app) = open_with_tasks(1);
        let id = row_id(&app, 0);
        press(&mut app, KeyCode::Char('b'));
        typed(&mut app, "2026-07-11");
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Char('n'));
        typed(&mut app, "q7xk2m");
        press(&mut app, KeyCode::Enter);
        let task = app.store.task(&id).unwrap();
        assert_eq!(task.start.as_deref(), Some("2026-07-11"));
        assert_eq!(task.description, "q7xk2m");
    }

    #[test]
    fn a_person_is_assigned_and_taken_off_from_the_choices() {
        let (_dir, mut app) = open_with_tasks(1);
        let id = row_id(&app, 0);
        let person = app.store.create_person("h3vz8n", false).unwrap().id;
        press(&mut app, KeyCode::Char('w'));
        typed(&mut app, "h3vz");
        press(&mut app, KeyCode::Enter);
        assert!(app.store.task(&id).unwrap().assignee_ids.contains(&person));
        typed(&mut app, "h3vz");
        press(&mut app, KeyCode::Enter);
        assert!(!app.store.task(&id).unwrap().assignee_ids.contains(&person));
        press(&mut app, KeyCode::Esc);
        assert!(list(&app).typing == Typing::None);
    }

    #[test]
    fn a_typed_label_is_added_and_chosen_again_to_take_it_off() {
        let (_dir, mut app) = open_with_tasks(1);
        let id = row_id(&app, 0);
        press(&mut app, KeyCode::Char('l'));
        typed(&mut app, "t4hz9w");
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.store.task(&id).unwrap().categories, ["t4hz9w"]);
        press(&mut app, KeyCode::Enter);
        assert!(app.store.task(&id).unwrap().categories.is_empty());
    }

    #[test]
    fn a_subtask_is_added_and_the_task_is_moved_from_the_keys() {
        let (_dir, mut app) = open_with_tasks(1);
        let id = row_id(&app, 0);
        let place = app.store.create_workspace(None, "q7xk2m").unwrap().id;
        app.note(Ok(()));
        press(&mut app, KeyCode::Char('t'));
        typed(&mut app, "h3vz8n");
        press(&mut app, KeyCode::Enter);
        let subtasks = app.store.subtasks(&id).unwrap();
        assert_eq!(subtasks[0].title, "h3vz8n");
        press(&mut app, KeyCode::Char('m'));
        typed(&mut app, "q7xk");
        press(&mut app, KeyCode::Enter);
        let moved = app.store.task(&id).unwrap();
        assert_eq!(moved.workspace_id, Some(place));
        assert!(list(&app).typing == Typing::None);
    }

    #[test]
    fn a_task_is_deleted_only_after_the_answer_and_undo_brings_it_back() {
        let (_dir, mut app) = open_with_tasks(1);
        let id = row_id(&app, 0);
        press(&mut app, KeyCode::Delete);
        press(&mut app, KeyCode::Enter);
        assert!(app.store.task(&id).is_ok());
        press(&mut app, KeyCode::Delete);
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Enter);
        assert!(app.store.task(&id).is_err());
        press(&mut app, KeyCode::Char('u'));
        assert!(app.store.task(&id).is_ok());
    }

    #[test]
    fn a_chosen_comment_is_edited_pinned_answered_and_resolved() {
        let (_dir, mut app) = open_with_tasks(1);
        let id = row_id(&app, 0);
        let new = malakt_core::NewComment {
            body: "q7xk2m".into(),
            review: true,
            ..Default::default()
        };
        let root = app.store.add_comment_with(&id, None, &new).unwrap().id;
        app.note(Ok(()));
        press(&mut app, KeyCode::Enter);
        for code in ['J', 'E'] {
            press(&mut app, KeyCode::Char(code));
        }
        typed(&mut app, "h3");
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Char('P'));
        press(&mut app, KeyCode::Char('R'));
        typed(&mut app, "t4hz9w");
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Char('V'));
        let comments = app.store.comments(&id).unwrap();
        let first = comments.iter().find(|c| c.id == root).unwrap();
        assert_eq!(first.body, "q7xk2mh3");
        assert!(first.pinned && first.resolved_at.is_some());
        let reply = comments.iter().find(|c| c.id != root).unwrap();
        assert_eq!(reply.reply_to.as_ref(), Some(&root));
    }

    #[test]
    fn delete_on_a_chosen_comment_removes_only_the_comment_and_undo_brings_it_back() {
        let (_dir, mut app) = open_with_tasks(1);
        let id = row_id(&app, 0);
        app.store.add_comment(&id, None, "q7xk2m").unwrap();
        app.note(Ok(()));
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Char('J'));
        press(&mut app, KeyCode::Delete);
        assert!(app.store.comments(&id).unwrap().is_empty());
        assert!(app.store.task(&id).is_ok());
        press(&mut app, KeyCode::Char('u'));
        assert_eq!(app.store.comments(&id).unwrap().len(), 1);
    }

    #[test]
    fn the_estimate_progress_repeat_url_and_parent_are_changed_from_the_keys() {
        let (_dir, mut app) = open_with_tasks(2);
        let id = row_id(&app, 0);
        let other = row_id(&app, 1);
        press(&mut app, KeyCode::Char('h'));
        typed(&mut app, "2h");
        press(&mut app, KeyCode::Enter);
        let estimate = app.store.task(&id).unwrap().estimate;
        assert!(estimate.is_some());
        press(&mut app, KeyCode::Char('h'));
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.store.task(&id).unwrap().estimate, estimate);
        for key in ['g', 'y'] {
            press(&mut app, KeyCode::Char(key));
            press(&mut app, KeyCode::Down);
            press(&mut app, KeyCode::Enter);
        }
        assert_eq!(app.store.task(&id).unwrap().percent, 25);
        assert!(app.store.repeat(&id).unwrap().is_some());
        press(&mut app, KeyCode::Char('U'));
        typed(&mut app, "https://q7xk2mvp.example");
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Esc);
        assert_eq!(
            app.store.task(&id).unwrap().urls,
            ["https://q7xk2mvp.example"]
        );
        press(&mut app, KeyCode::Char('M'));
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.store.task(&id).unwrap().parent_id, Some(other));
    }

    #[test]
    fn the_interval_days_time_and_instruction_of_a_repeat_are_changed() {
        let (_dir, mut app) = open_with_tasks(1);
        let id = row_id(&app, 0);
        let pick = |app: &mut App, name: &str| {
            press(app, KeyCode::Char('y'));
            typed(app, name);
            press(app, KeyCode::Enter);
        };
        let rule = |app: &App| app.store.repeat(&id).unwrap().unwrap().rule;
        pick(&mut app, say!("毎週"));
        pick(&mut app, say!("間隔"));
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Enter);
        assert_eq!(rule(&app).every, 2);
        pick(&mut app, say!("時刻"));
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Enter);
        assert_eq!(rule(&app).time.as_deref(), Some("06:00"));
        pick(&mut app, say!("曜日"));
        typed(&mut app, say!("平日"));
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Esc);
        assert_eq!(rule(&app).weekdays, repeat::WORKDAYS);
        pick(&mut app, say!("AI への指示"));
        typed(&mut app, "名前はまだ無い。");
        press(&mut app, KeyCode::Enter);
        assert_eq!(
            app.store.repeat(&id).unwrap().unwrap().ai,
            "名前はまだ無い。"
        );
        pick(&mut app, say!("毎日"));
        assert_eq!(rule(&app).time.as_deref(), Some("06:00"));
    }

    #[test]
    fn looking_for_changes_before_a_bot_starts_is_not_work() {
        let dir = tempfile::tempdir().unwrap();
        let (out, _inbox) = channel();
        let mut app = App::new(&dir.path().join("q7.sqlite3"), Vec::new(), out).unwrap();
        assert!(!app.working());
        app.errands.checking = true;
        assert!(!app.working());
    }

    #[test]
    fn work_that_may_need_commands_is_left_for_the_app() {
        let dir = tempfile::tempdir().unwrap();
        let (out, _inbox) = channel();
        let mut app = App::new(&dir.path().join("q7.sqlite3"), Vec::new(), out).unwrap();
        let start = "2026-07-10 08:00";
        let now = "2026-07-11 09:00";
        let rule = Rule {
            time: Some("09:00".into()),
            ..Rule::daily("2026-07-11")
        };
        let s = &mut app.store;
        let made = s
            .create_routine(None, None, "m2kx9pqa", Some(&rule), start)
            .unwrap();
        let patch = RoutinePatch {
            prompt: Some("吾輩は猫である。".into()),
            ..Default::default()
        };
        let routine = s.update_routine(&made.id, &patch, start).unwrap();
        let task = s.create_task(None, &TaskDraft::titled("w4n9zt")).unwrap();
        s.set_repeat(&task.id, Some(&rule), start).unwrap();
        s.set_repeat_ai(&task.id, "名前はまだ無い。", start)
            .unwrap();
        app.beat(now);
        assert!(app.chats.is_empty());
        assert_eq!(app.store.routine(&routine.id).unwrap(), routine);
        assert!(app.store.routine_due(now).unwrap());
        let waiting = app.store.repeat_ai_jobs().unwrap();
        assert!(waiting.len() == 1 && !waiting[0].failed);
    }

    fn open_app() -> (tempfile::TempDir, App) {
        let dir = tempfile::tempdir().unwrap();
        let (out, _inbox) = channel();
        let mut app = App::new(&dir.path().join("q7.sqlite3"), Vec::new(), out).unwrap();
        app.keychain = Arc::new(keys::MemoryKeys::default());
        (dir, app)
    }

    #[test]
    fn a_message_is_sent_after_what_was_written_to_the_chat_elsewhere() {
        let mut room = crate::bot::tests::Desk::new();
        let bot = crate::bot::tests::seat(&mut room, "http://q7xk2mvp.example/v1");
        let db = room.db();
        let mut chat = Chat::new("c4", &bot.id);
        chat.push("items", json!({"k": "user", "t": "k3v8"}));
        chat.push("turns", json!({"k": "user", "t": "k3v8"}));
        chat.save(&mut room.store, &db).unwrap();
        let (out, _inbox) = channel();
        let mut app = App::new(&db, Vec::new(), out).unwrap();
        app.keychain = Arc::new(keys::MemoryKeys::default());
        app.chats
            .insert("c4".into(), Chat::load(&bot.id, chat.saved.clone()));
        chat.push("items", json!({"k": "user", "t": "m8q2"}));
        chat.push("turns", json!({"k": "user", "t": "m8q2"}));
        chat.save(&mut room.store, &db).unwrap();
        assert_eq!(app.send("c4", "p2syj7".into()), None);
        let items = app.chats["c4"].items();
        assert!(items.iter().any(|item| item["t"] == "m8q2"));
    }

    #[test]
    fn only_a_point_on_the_line_between_panes_is_a_border() {
        let (_dir, mut app) = open_app();
        app.act(Action::Split(Dir::Right));
        app.area = Rect::new(0, 0, 100, 40);
        assert_eq!(app.border_at(50, 10), Some(Vec::new()));
        assert_eq!(app.border_at(10, 10), None);
        let (_dir, mut app) = open_app();
        app.act(Action::Split(Dir::Down));
        app.area = Rect::new(0, 0, 100, 40);
        assert_eq!(app.border_at(10, 20), Some(Vec::new()));
        assert_eq!(app.border_at(10, 10), None);
    }

    fn press(app: &mut App, code: KeyCode) {
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }

    fn typed(app: &mut App, text: &str) {
        for c in text.chars() {
            press(app, KeyCode::Char(c));
        }
    }

    fn list(app: &App) -> &TaskList {
        match app.panes.get(&app.layout.focus()) {
            Some(Pane::Tasks(list)) => list,
            _ => panic!("一覧のペインではない"),
        }
    }

    fn bot_text(app: &App) -> String {
        match app.panes.get(&app.layout.focus()) {
            Some(Pane::Bot { editor, .. }) => editor.text(),
            _ => panic!("bot のペインではない"),
        }
    }

    fn row_id(app: &App, ix: usize) -> String {
        list(app).rows[ix].id().to_owned()
    }

    fn open_with_tasks(count: usize) -> (tempfile::TempDir, App) {
        let (dir, mut app) = open_app();
        for title in ["k3v8x1", "w5t2n6", "g6p1s4"].iter().take(count) {
            let draft = TaskDraft::titled(*title);
            app.store.create_task(None, &draft).unwrap();
        }
        app.note(Ok(()));
        (dir, app)
    }

    fn open_ones(app: &App) -> Vec<String> {
        let tasks = app.store.listed_tasks(Scope::All).unwrap();
        let open = tasks.iter().filter(|task| task.status.is_open());
        open.map(|task| task.id.clone()).collect()
    }

    #[test]
    fn space_completes_the_chosen_task_after_the_one_above_is_deleted_elsewhere() {
        let (_dir, mut app) = open_with_tasks(3);
        let [above, chosen, below] = [0, 1, 2].map(|ix| row_id(&app, ix));
        press(&mut app, KeyCode::Down);
        app.store.delete_task(&above).unwrap();
        app.note(Ok(()));
        press(&mut app, KeyCode::Char(' '));
        assert_eq!(app.store.task(&chosen).unwrap().status, Status::Completed);
        assert_eq!(open_ones(&app), [below]);
    }

    #[test]
    fn nothing_is_changed_after_the_chosen_task_is_deleted_elsewhere_until_another_is_chosen() {
        let (_dir, mut app) = open_with_tasks(3);
        let [above, chosen, below] = [0, 1, 2].map(|ix| row_id(&app, ix));
        press(&mut app, KeyCode::Down);
        app.store.delete_task(&chosen).unwrap();
        app.note(Ok(()));
        for code in [KeyCode::Char(' '), KeyCode::Char('s'), KeyCode::Enter] {
            press(&mut app, code);
        }
        assert!(list(&app).open.is_none());
        for id in [&above, &below] {
            assert_eq!(app.store.task(id).unwrap().status, Status::NeedsAction);
        }
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Char(' '));
        assert_eq!(open_ones(&app), [above]);
    }

    #[test]
    fn space_pressed_again_completes_the_next_task() {
        let (_dir, mut app) = open_with_tasks(3);
        let last = row_id(&app, 2);
        press(&mut app, KeyCode::Char(' '));
        press(&mut app, KeyCode::Char(' '));
        assert_eq!(open_ones(&app), [last]);
    }

    #[test]
    fn space_in_the_detail_completes_the_shown_task_and_opens_it_again() {
        let (_dir, mut app) = open_with_tasks(2);
        let shown = row_id(&app, 0);
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Char(' '));
        assert_eq!(app.store.task(&shown).unwrap().status, Status::Completed);
        assert_eq!(list(&app).open.as_ref().unwrap().0.id, shown);
        press(&mut app, KeyCode::Char(' '));
        assert_eq!(open_ones(&app).len(), 2);
    }

    #[test]
    fn a_comment_goes_to_the_task_shown_in_the_detail_after_the_list_changes_elsewhere() {
        let (_dir, mut app) = open_with_tasks(3);
        let [above, shown, below] = [0, 1, 2].map(|ix| row_id(&app, ix));
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Enter);
        app.store.delete_task(&above).unwrap();
        app.note(Ok(()));
        typed(&mut app, "ch3vz8n");
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.store.comments(&shown).unwrap()[0].body, "h3vz8n");
        assert!(app.store.comments(&below).unwrap().is_empty());
    }

    #[test]
    fn scrolling_while_writing_a_comment_keeps_the_shown_task_chosen() {
        let (_dir, mut app) = open_with_tasks(2);
        let [shown, other] = [0, 1].map(|ix| row_id(&app, ix));
        press(&mut app, KeyCode::Enter);
        typed(&mut app, "ch3vz8n");
        app.inner.insert(0, Rect::new(0, 0, 80, 20));
        app.mouse(MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: 5,
            row: 5,
            modifiers: KeyModifiers::NONE,
        });
        press(&mut app, KeyCode::Esc);
        press(&mut app, KeyCode::Char(' '));
        assert_eq!(app.store.task(&shown).unwrap().status, Status::Completed);
        assert_eq!(app.store.task(&other).unwrap().status, Status::NeedsAction);
    }

    #[test]
    fn the_detail_closes_when_its_task_is_deleted_elsewhere() {
        let (_dir, mut app) = open_with_tasks(2);
        press(&mut app, KeyCode::Enter);
        let shown = row_id(&app, 0);
        app.store.delete_task(&shown).unwrap();
        app.note(Ok(()));
        assert!(list(&app).open.is_none());
        assert_eq!(app.notice, None);
    }

    #[test]
    fn the_chosen_bot_opens_after_a_workspace_is_added_elsewhere() {
        let (_dir, mut app) = open_app();
        let bot = app.store.create_ai_bot("w5t2n6", "").unwrap();
        app.note(Ok(()));
        app.put(0, Pane::pick());
        let picks = app.picks("");
        let at = |wanted: Go| picks.iter().position(|go| *go == wanted).unwrap();
        for _ in at(Go::Tasks(Place::All))..at(Go::Bot(bot.id.clone())) {
            press(&mut app, KeyCode::Down);
        }
        app.store.create_workspace(None, "k7n3p").unwrap();
        app.note(Ok(()));
        press(&mut app, KeyCode::Enter);
        match &app.panes[&0] {
            Pane::Bot { chat, .. } => assert_eq!(app.chats[chat].bot, bot.id),
            _ => panic!("bot が開いていない"),
        }
    }

    #[test]
    fn enter_opens_nothing_after_the_chosen_workspace_is_deleted_elsewhere() {
        let (_dir, mut app) = open_app();
        let gone = app.store.create_workspace(None, "k7n3p").unwrap().id;
        app.store.create_workspace(None, "w5r8k").unwrap();
        app.note(Ok(()));
        app.put(0, Pane::pick());
        typed(&mut app, "k7n3p");
        app.store.delete_workspace(&gone).unwrap();
        app.note(Ok(()));
        press(&mut app, KeyCode::Enter);
        assert!(matches!(app.panes[&0], Pane::Pick { .. }));
    }

    #[test]
    fn each_bot_keeps_its_unsent_text_while_another_is_open() {
        let (_dir, mut app) = open_app();
        let first = app.bots[0].id.clone();
        let second = app.store.create_ai_bot("w5t2n6", "").unwrap().id;
        app.note(Ok(()));
        app.go(Go::Bot(first.clone()));
        typed(&mut app, "k3v8x1");
        app.go(Go::Bot(second.clone()));
        assert_eq!(bot_text(&app), "");
        typed(&mut app, "g6p1s4");
        app.go(Go::Bot(first));
        assert_eq!(bot_text(&app), "k3v8x1");
        app.act(Action::Close);
        app.go(Go::Bot(second));
        assert_eq!(bot_text(&app), "g6p1s4");
    }

    #[test]
    fn a_text_the_app_did_not_take_comes_back_to_its_bot_when_another_is_open() {
        let (_dir, mut app) = open_app();
        let first = app.bots[0].id.clone();
        app.go(Go::Bot(first.clone()));
        let Pane::Bot { chat, .. } = &app.panes[&0] else {
            panic!("bot が開いていない");
        };
        let chat = chat.clone();
        typed(&mut app, "g6p1s4");
        app.go(Go::Tasks(Place::All));
        app.give_back(&chat, "k3v8x1");
        app.go(Go::Bot(first));
        assert_eq!(bot_text(&app), "k3v8x1\ng6p1s4");
    }

    #[test]
    fn a_pasted_search_narrows_the_list_like_a_typed_one() {
        let (_dir, mut app) = open_with_tasks(3);
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Char('/'));
        app.paste("w5t2n6");
        assert_eq!(list(&app).query.q, "w5t2n6");
        assert_eq!(list(&app).rows.len(), 1);
        let found = row_id(&app, 0);
        assert_eq!(app.store.task(&found).unwrap().title, "w5t2n6");
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Char(' '));
        assert_eq!(app.store.task(&found).unwrap().status, Status::Completed);
    }

    #[test]
    fn a_pasted_task_and_comment_are_added_on_enter_without_searching() {
        let (_dir, mut app) = open_app();
        press(&mut app, KeyCode::Char('a'));
        app.paste("k3v8x1");
        assert_eq!(list(&app).query.q, "");
        press(&mut app, KeyCode::Enter);
        let added = row_id(&app, 0);
        assert_eq!(app.store.task(&added).unwrap().title, "k3v8x1");
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Char('c'));
        app.paste("h3vz8n");
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.store.comments(&added).unwrap()[0].body, "h3vz8n");
    }

    #[test]
    fn a_paste_to_a_bot_leaves_the_chosen_link_like_typing_does() {
        let (_dir, mut app) = open_app();
        app.go(Go::Bot(app.bots[0].id.clone()));
        let Some(Pane::Bot { link, .. }) = app.panes.get_mut(&0) else {
            panic!("bot が開いていない");
        };
        *link = Some(0);
        app.paste("k3v8x1");
        assert_eq!(bot_text(&app), "k3v8x1");
        assert!(matches!(app.panes[&0], Pane::Bot { link: None, .. }));
    }

    #[test]
    fn what_is_being_typed_stays_in_its_own_pane() {
        let (_dir, mut app) = open_app();
        let bot = Go::Bot(app.bots[0].id.clone());
        app.act(Action::Split(Dir::Right));
        app.go(Go::Tasks(Place::All));
        typed(&mut app, "/g6p1s4");
        app.go(bot.clone());
        typed(&mut app, "k3v8x1");
        app.go(Go::Settings);
        app.act(Action::FocusNext);
        app.go(Go::Tasks(Place::All));
        assert!(list(&app).typing == Typing::None);
        assert_eq!(list(&app).query.q, "");
        app.go(bot.clone());
        assert_eq!(bot_text(&app), "");
        app.act(Action::FocusNext);
        app.go(bot);
        assert_eq!(bot_text(&app), "k3v8x1");
        app.go(Go::Tasks(Place::All));
        assert_eq!(list(&app).query.q, "g6p1s4");
    }

    #[test]
    fn each_workspace_keeps_the_task_and_the_search_being_typed() {
        let (_dir, mut app) = open_app();
        let [first, second] = ["k7n3p", "w5r8k"].map(|name| {
            let made = app.store.create_workspace(None, name).unwrap();
            Go::Tasks(Place::Workspace(made.id))
        });
        app.note(Ok(()));
        app.go(first.clone());
        typed(&mut app, "ak3v8x1");
        app.go(second.clone());
        assert!(list(&app).typing == Typing::None);
        typed(&mut app, "/g6p1s4");
        app.go(first);
        assert!(list(&app).typing == Typing::Task);
        assert_eq!(list(&app).editor.text(), "k3v8x1");
        app.go(second);
        assert!(list(&app).typing == Typing::Search);
        assert_eq!(list(&app).query.q, "g6p1s4");
    }

    fn docked_app() -> (tempfile::TempDir, App, String) {
        let (dir, mut app) = open_with_tasks(1);
        let bot = app.bots[0].id.clone();
        app.settle_dock();
        app.inner.insert(DOCK, Rect::new(0, 20, 80, 10));
        (dir, app, bot)
    }

    fn after_prefix(app: &mut App, code: KeyCode) {
        app.key(KeyEvent::new(KeyCode::Char('b'), KeyModifiers::CONTROL));
        press(app, code);
    }

    fn dock_text(app: &App) -> String {
        match app.panes.get(&DOCK) {
            Some(Pane::Bot { editor, .. }) => editor.text(),
            _ => panic!("チャットが出ていない"),
        }
    }

    #[test]
    fn the_chat_is_typed_into_beside_the_tasks_and_left_again() {
        let (_dir, mut app, _) = docked_app();
        for (enter, leave) in [('i', 'i'), ('l', 'h'), ('j', 'k'), ('i', 'x')] {
            after_prefix(&mut app, KeyCode::Char(enter));
            typed(&mut app, "k");
            after_prefix(&mut app, KeyCode::Char(leave));
            press(&mut app, KeyCode::Down);
            assert_eq!(app.focus(), 0);
        }
        assert_eq!(dock_text(&app), "kkkk");
        assert_eq!(list(&app).rows.len(), 1);
    }

    #[test]
    fn tab_goes_around_the_panes_and_the_chat() {
        let (_dir, mut app, _) = docked_app();
        app.act(Action::Split(Dir::Right));
        let mut around = |action: Action| {
            app.act(action);
            app.focus()
        };
        assert_eq!([(); 3].map(|()| around(Action::FocusNext)), [DOCK, 0, 1]);
        assert_eq!([(); 3].map(|()| around(Action::FocusPrev)), [0, DOCK, 1]);
    }

    #[test]
    fn a_click_moves_to_the_chat() {
        let (_dir, mut app, _) = docked_app();
        app.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 5,
            row: 25,
            modifiers: KeyModifiers::NONE,
        });
        app.paste("k3v8x1");
        assert_eq!(dock_text(&app), "k3v8x1");
    }

    #[test]
    fn the_chat_moves_into_the_pane_that_opens_its_bot_and_comes_back() {
        let (_dir, mut app, bot) = docked_app();
        let chat_in = |app: &App, id: PaneId| match app.panes.get(&id) {
            Some(Pane::Bot { chat, .. }) => Some(chat.clone()),
            _ => None,
        };
        let chat = chat_in(&app, DOCK);
        app.docked = true;
        typed(&mut app, "k3v8x1");
        app.go(Go::Bot(bot));
        app.settle_dock();
        assert!(!app.panes.contains_key(&DOCK));
        assert_eq!(chat_in(&app, 0), chat);
        assert_eq!(bot_text(&app), "k3v8x1");
        app.act(Action::Close);
        app.settle_dock();
        assert_eq!(chat_in(&app, DOCK), chat);
        assert_eq!(dock_text(&app), "k3v8x1");
    }

    #[test]
    fn the_chat_beside_the_tasks_is_taken_over_another_chat_still_answering() {
        let (_dir, mut app, bot) = docked_app();
        let Some(Pane::Bot { chat: docked, .. }) = app.panes.get(&DOCK) else {
            panic!("チャットが出ていない");
        };
        let docked = docked.clone();
        let mut other = Chat::new("k9", &bot);
        other.state = State::Thinking;
        app.chats.insert("k9".into(), other);
        let Pane::Bot { chat, .. } = app.bot_pane(&bot) else {
            panic!("bot のペインがない");
        };
        assert_eq!(chat, docked);
    }

    #[test]
    fn an_edit_the_app_could_not_take_is_still_an_edit_when_sent_again() {
        let (_dir, mut app) = open_app();
        let chat = Chat::new("c4", &app.bots[0].id);
        app.chats.insert("c4".into(), chat);
        app.panes.insert(app.layout.focus(), Pane::bot("c4".into()));
        app.added.insert(7, ("c4".into(), "k3v8x1".into()));
        app.edited.insert(7, 2);
        app.desk_gone();
        let Some(Pane::Bot { editor, .. }) = app.panes.get(&app.layout.focus()) else {
            panic!("bot のペインがない");
        };
        assert_eq!(editor.text(), "k3v8x1");
        assert_eq!(editor.editing, Some(("c4".to_owned(), 2)));
    }

    #[test]
    fn a_bot_opened_in_a_second_pane_has_its_own_chat() {
        let (_dir, mut app) = open_app();
        let bot = app.bots[0].id.clone();
        app.go(Go::Bot(bot.clone()));
        let first = app.focus();
        app.act(Action::Duplicate);
        let second = app.focus();
        assert_ne!(first, second);
        let chat_in = |id| match app.panes.get(&id) {
            Some(Pane::Bot { chat, .. }) => chat.clone(),
            _ => panic!("bot のペインがない"),
        };
        assert_eq!(app.bot_in(second), Some(bot.as_str()));
        assert_ne!(chat_in(first), chat_in(second));
    }

    #[test]
    fn duplicating_the_chat_opens_it_in_a_pane_beside_the_tasks() {
        let (_dir, mut app, bot) = docked_app();
        after_prefix(&mut app, KeyCode::Char('i'));
        typed(&mut app, "k3v8x1");
        after_prefix(&mut app, KeyCode::Char('d'));
        assert_eq!(app.focus(), 1);
        assert_eq!(app.bot_in(1), Some(bot.as_str()));
        assert_eq!(bot_text(&app), "k3v8x1");
        assert!(matches!(app.panes.get(&0), Some(Pane::Tasks(_))));
    }

    #[test]
    fn a_skill_picked_after_a_slash_goes_into_the_input() {
        let (_dir, mut app) = open_app();
        let chat = Chat::new("c4", &app.bots[0].id);
        app.chats.insert("c4".into(), chat);
        app.panes.insert(
            app.layout.focus(),
            Pane::Bot {
                chat: "c4".into(),
                editor: Editor::default(),
                back: 0,
                link: None,
                picked: None,
                chooser: None,
                history: None,
                react: None,
            },
        );
        press(&mut app, KeyCode::Char('/'));
        app.skills = vec![Call {
            name: "q7xk2mvp".into(),
            about: String::new(),
        }];
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Enter);
        let Some(Pane::Bot { editor, .. }) = app.panes.get(&app.layout.focus()) else {
            panic!("bot のペインがない");
        };
        assert_eq!(editor.text(), "/q7xk2mvp ");
    }

    #[test]
    fn the_chat_is_with_the_bot_talked_to_last() {
        let (_dir, mut app, first) = docked_app();
        let second = app.store.create_ai_bot("w5t2n6", "").unwrap().id;
        app.note(Ok(()));
        assert_eq!(app.bot_in(DOCK), Some(first.as_str()));
        app.go(Go::Bot(second.clone()));
        app.remember_bot();
        app.go(Go::Tasks(Place::All));
        app.settle_dock();
        assert_eq!(app.bot_in(DOCK), Some(second.as_str()));
    }

    #[test]
    fn an_untouched_description_keeps_what_was_written_elsewhere() {
        let (_dir, mut app) = open_with_tasks(1);
        let id = row_id(&app, 0);
        press(&mut app, KeyCode::Char('n'));
        let act = Act::Description {
            id: id.clone(),
            text: "q7xk2mvp".into(),
        };
        app.change_task(act).unwrap();
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.store.task(&id).unwrap().description, "q7xk2mvp");
    }

    #[test]
    fn control_z_on_a_workspace_undoes_and_does_not_fold_it() {
        let (_dir, mut app) = open_app();
        let id = app.store.create_workspace(None, "q7k").unwrap().id;
        app.note(Ok(()));
        app.go(Go::Tasks(Place::Workspace(id)));
        ctrl(&mut app, 'z');
        assert!(app.folded.is_empty());
        press(&mut app, KeyCode::Char('z'));
        assert_eq!(app.folded.len(), 1);
    }

    #[test]
    fn paging_back_lets_go_of_the_chosen_reply() {
        let (_dir, mut app, _bot) = docked_app();
        let mut chat = Chat::new("c4", "b2");
        chat.push("items", serde_json::json!({"k": "assistant", "t": "q7xk"}));
        chat.push("items", serde_json::json!({"k": "choices", "c": ["m8x2"]}));
        app.chats.insert("c4".into(), chat);
        let (mut id, mut editor) = ("c4".to_owned(), Editor::default());
        let (mut back, mut picked) = (0, None);
        for (code, held) in [(KeyCode::Down, true), (KeyCode::PageUp, false)] {
            let key = KeyEvent::new(code, KeyModifiers::NONE);
            app.key_bot(&mut id, &mut editor, (&mut back, &mut picked), key);
            assert_eq!(picked.is_some(), held);
        }
        assert_eq!(back, 10);
    }

    #[test]
    fn a_due_job_of_a_bot_without_commands_is_begun_in_a_chat() {
        let mut room = crate::bot::tests::Desk::new();
        let bot = crate::bot::tests::seat(&mut room, "http://127.0.0.1:9/v1");
        let patch = BotPatch {
            check_in: Some(Some("09:00".into())),
            ..Default::default()
        };
        room.store.update_ai_bot(&bot.id, &patch).unwrap();
        let (out, _inbox) = channel();
        let mut app = App::new(&room.db(), Vec::new(), out).unwrap();
        app.keychain = Arc::new(keys::MemoryKeys::default());
        app.beat("2030-07-11 09:00");
        assert_eq!(app.chats.len(), 1);
    }

    #[test]
    fn a_slash_loads_the_skills_that_can_be_called() {
        let (dir, mut app) = open_app();
        let skill = dir.path().join(".claude/skills/q7xk2m");
        std::fs::create_dir_all(&skill).unwrap();
        let text = "---\nname: q7xk2m\ndescription: 名前はまだ無い。\n---\n吾輩は猫である。";
        std::fs::write(skill.join("SKILL.md"), text).unwrap();
        app.homes = vec![Home::at(dir.path())];
        app.load_calls(&Editor::with("/"));
        assert!(app.skills.iter().any(|call| call.name == "q7xk2m"));
    }

    #[test]
    fn an_idle_wait_counts_a_tick() {
        let (_dir, mut app) = open_app();
        let (out, inbox) = channel();
        let stopper = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(1500));
            out.send(Msg::Stop).unwrap();
        });
        run(&mut app, &inbox);
        stopper.join().unwrap();
        assert!(app.tick >= 1);
    }

    #[test]
    fn a_connected_idle_screen_sees_an_outside_change_soon_without_hurrying_the_tick() {
        let (_dir, mut app) = open_app();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let _screen = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (stream, _) = listener.accept().unwrap();
        let (out, inbox) = channel();
        out.send(Msg::Join(1, stream, (80, 24), 2.0)).unwrap();
        let db = app.db.clone();
        let outside = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            let mut store = Store::open(&db).unwrap();
            store.set_setting(filter::DESCENDING, Some("1")).unwrap();
            std::thread::sleep(Duration::from_millis(600));
            out.send(Msg::Stop).unwrap();
        });
        let started = Instant::now();
        run(&mut app, &inbox);
        outside.join().unwrap();
        assert!(app.sorting.1);
        assert!(app.tick as u64 <= started.elapsed().as_secs());
    }

    #[test]
    fn a_weekly_repeat_marks_midnight_and_workdays_only_when_chosen() {
        let (_dir, mut app) = open_with_tasks(1);
        let id = row_id(&app, 0);
        press(&mut app, KeyCode::Char('y'));
        typed(&mut app, say!("毎週"));
        press(&mut app, KeyCode::Enter);
        let marked = |app: &App| {
            let picking = Picking::read(&app.store, &id, Of::RepeatDays, None).unwrap();
            picking.options.last().unwrap().2
        };
        assert!(!marked(&app));
        let hours = Picking::read(&app.store, &id, Of::RepeatTime, None).unwrap();
        let on = hours.options.iter().filter(|o| o.2).map(|o| o.0.as_str());
        assert_eq!(on.collect::<Vec<_>>(), ["00:00"]);
        press(&mut app, KeyCode::Char('y'));
        typed(&mut app, say!("曜日"));
        press(&mut app, KeyCode::Enter);
        typed(&mut app, say!("平日"));
        press(&mut app, KeyCode::Enter);
        assert!(marked(&app));
    }

    #[test]
    fn the_focus_moves_to_the_pane_on_the_right_and_back() {
        let (_dir, mut app) = open_with_tasks(1);
        app.act(Action::Split(Dir::Right));
        let moved = [Dir::Left, Dir::Right].map(|dir| {
            app.act(Action::Focus(dir));
            app.focus()
        });
        assert_eq!(moved, [0, 1]);
    }

    #[test]
    fn the_status_of_the_server_is_put_on_the_server_page() {
        let (_dir, mut app) = open_app();
        let pane = Pane::Settings {
            at: 0,
            bot: None,
            editor: None,
            page: Some(Box::new(Manage::new(Page::Http))),
        };
        app.panes.insert(9, pane);
        app.served(&serde_json::json!({"ok": {"running": false}}));
        match app.panes.get(&9) {
            Some(Pane::Settings {
                page: Some(page), ..
            }) => assert_eq!(page.server, Some(serde_json::json!({"running": false}))),
            _ => panic!(),
        }
    }

    #[test]
    fn scrolling_over_a_model_chooser_leaves_the_chat_behind_it_in_place() {
        let (_dir, mut app, bot) = docked_app();
        let now = Seat::of_chat(&app.store, &bot, &serde_json::json!({}));
        let open = Chooser::open(now, "", &Known::read(&app.store), app.around());
        match app.panes.get_mut(&DOCK) {
            Some(Pane::Bot { chooser, .. }) => *chooser = Some(Box::new(open)),
            _ => panic!(),
        }
        app.mouse(MouseEvent {
            kind: MouseEventKind::ScrollUp,
            column: 5,
            row: 25,
            modifiers: KeyModifiers::NONE,
        });
        match app.panes.get(&DOCK) {
            Some(Pane::Bot { back, .. }) => assert_eq!(*back, 0),
            _ => panic!(),
        }
    }

    fn chatgpt_row(app: &App) -> &str {
        &app.listed
            .iter()
            .find(|row| row.key == ai_rows::CHATGPT)
            .unwrap()
            .value
    }

    fn sign_out_from_settings(status: u16) -> (Result<(), String>, Option<String>) {
        let dir = tempfile::tempdir().unwrap();
        let (out, inbox) = channel();
        let mut app = App::new(&dir.path().join("q7.sqlite3"), Vec::new(), out).unwrap();
        let keys = Arc::new(keys::MemoryKeys::default());
        let account = chatgpt::Account {
            host_id: "q7xk".into(),
            client_id: Some("w5hk".into()),
            email: Some("r8cz@j5qr.example".into()),
            refresh_token: Some("k92c".into()),
        };
        account.save(&*keys).unwrap();
        app.keychain = keys.clone();
        let (sent, requests) = channel();
        app.sign_out = Arc::new(move |store| {
            let sent = sent.clone();
            chatgpt::sign_out(
                store,
                &move |_, _| {
                    sent.send(()).unwrap();
                    Ok((status, Value::Null))
                },
                &|_, _| Ok(json!({"revocation_endpoint": "https://n4rj.example"}).to_string()),
            )
        });
        let bot = app.bots[0].id.clone();
        seat::choose_provider(&mut app.store, &bot, malakt_ai::Provider::ChatGpt).unwrap();
        settings_at(&mut app, ai_rows::CHATGPT);
        assert_eq!(chatgpt_row(&app), "r8cz@j5qr.example  Enter でサインアウト");
        assert_eq!(
            chatgpt::Account::load(&*keys).unwrap().as_ref(),
            Some(&account)
        );
        press(&mut app, KeyCode::Enter);
        assert!(matches!(app.signing, Some(SigningIn::Out)));
        assert_eq!(chatgpt_row(&app), "サインアウト中");
        let deadline = Instant::now() + Duration::from_secs(2);
        let done = loop {
            let remaining = deadline
                .checked_duration_since(Instant::now())
                .expect("sign-out timed out");
            if let Msg::ChatGpt(done) = inbox.recv_timeout(remaining).unwrap() {
                break done;
            }
        };
        assert_eq!(requests.try_recv(), Ok(()));
        assert!(requests.try_recv().is_err());
        assert_eq!(
            chatgpt::Account::load(&*keys).unwrap(),
            Some(chatgpt::Account {
                refresh_token: None,
                ..account
            })
        );
        app.signed(done.clone());
        assert!(app.signing.is_none());
        assert_eq!(chatgpt_row(&app), "ChatGPT で続ける");
        (done, app.notice.take())
    }

    #[test]
    fn enter_on_a_signed_in_chatgpt_account_signs_it_out() {
        assert_eq!(sign_out_from_settings(200), (Ok(()), None));
    }

    #[test]
    fn chatgpt_sign_out_warns_when_revocation_fails() {
        let (done, notice) = sign_out_from_settings(503);
        assert!(done.is_err());
        assert!(notice.is_some_and(|warning| warning.contains("503")));
    }
}
