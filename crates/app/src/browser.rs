use malakt_words::{mark, say, tell};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::press::button;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme, Disableable, Placement, Selectable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_ai::page_files::{self, Clip};
use malakt_ai::wire::ToolCall;
use malakt_ai::MAX_TOOL_OUTPUT_CHARS;
use serde_json::{json, Value};

use crate::feel;
use crate::render::{app_icon, col, row};
use crate::shadow::{Elevate, Elevation};
use crate::term::{self, Terms};

pub(crate) mod remote;
pub use malakt_core::translate;

const POPUP_ECHO: Duration = Duration::from_secs(1);
const PRESS_WINDOW: Duration = Duration::from_secs(1);
const MENU_WINDOW: Duration = Duration::from_secs(120);
pub const BLANK: &str = "about:blank";
const TABS_SETTING: &str = "browser.tabs";
const TAB_TASKS_SETTING: &str = "browser.tab_tasks";
const TAB_ICONS_SETTING: &str = "browser.tab_icons";
const TAB_GROUPS_SETTING: &str = "browser.tab_groups";
const TAB_IDS_SETTING: &str = "browser.tab_ids";
const TAB_NEXT_SETTING: &str = "browser.tab_next";
const TASK_SIDE_SETTING: &str = "browser.task_side";
const TABS_BESIDE_SETTING: &str = "browser.tab_beside";
const TASK_SIDE_WIDTH_SETTING: &str = "browser.task_side.width";
pub const TASK_SIDE_WIDTH: f32 = 420.;
pub const TASK_SIDE_MIN: f32 = 300.;
pub const TASK_SIDE_PAGE_MIN: f32 = 320.;
pub const READ_TOOL: &str = "read_browser";
pub const CALL_TOOL: &str = "call_page_tool";
pub const WEBMCP_SCRIPT: &str = include_str!("webmcp.js");
pub const BUSY_SCRIPT: &str = include_str!("busy.js");
pub const BUSY_CHECK: &str = "(() => window.__malaktBusy ? window.__malaktBusy() : null)()";

pub const TOOL: &str = "browser";
const MAX_READ_CHARS: usize = 20_000;
// https://support.google.com/websearch/answer/3284611
const SEARCH: &str = "https://www.google.com/search?q=";
const SHOT_WAIT: Duration = Duration::from_millis(300);
const PREVIEW_SIDE_BY_SIDE: f32 = 760.;
pub const PREVIEW_WAIT: Duration = Duration::from_millis(250);
pub const PDF_WAIT: Duration = Duration::from_secs(300);

pub type Shot = Box<dyn FnOnce(Result<Arc<RenderImage>, String>) + Send + 'static>;

pub const ZOOM_LEVELS: &[f64] = &[
    0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0, 5.0,
];
pub const ZOOM_SHOWN: Duration = Duration::from_millis(1500);
pub const TITLE_WAIT: Duration = Duration::from_millis(300);
const ZOOM_FADE: Duration = Duration::from_millis(200);

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Zoom {
    In,
    Out,
    Reset,
}

impl Zoom {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "zoom:in" => Some(Zoom::In),
            "zoom:out" => Some(Zoom::Out),
            "zoom:reset" => Some(Zoom::Reset),
            _ => None,
        }
    }
}

pub fn zoom_step(now: f64, step: Zoom) -> f64 {
    let first = ZOOM_LEVELS[0];
    let last = ZOOM_LEVELS[ZOOM_LEVELS.len() - 1];
    match step {
        Zoom::Reset => 1.0,
        Zoom::In => ZOOM_LEVELS
            .iter()
            .copied()
            .find(|level| *level > now + 0.001)
            .unwrap_or(last),
        Zoom::Out => ZOOM_LEVELS
            .iter()
            .rev()
            .copied()
            .find(|level| *level < now - 0.001)
            .unwrap_or(first),
    }
}

pub fn zoom_label(zoom: f64) -> String {
    format!("{}%", (zoom * 100.).round() as i64)
}

fn is_actual_size(zoom: f64) -> bool {
    (zoom - 1.0).abs() < 0.001
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Load {
        done: bool,
        url: String,
    },
    Title(String),
    Icon(String),
    Moved,
    NewTab(String),
    FollowLink(String),
    LinkTab(Option<String>),
    Opened {
        url: String,
        popup: bool,
        page: Result<u64, String>,
    },
    Closed,
    Popup(String),
    WindowHint(WindowHint),
    External(String),
    Focused,
    Pointer(bool),
    Snapshot {
        gen: u64,
        image: Result<Arc<RenderImage>, String>,
    },
    Zoom(Zoom),
    Lock,
    Translate,
    BotTranslate,
    EditPage,
    Key(String),
    Data {
        from: String,
        asked: String,
    },
    Found {
        turn: u64,
        found: bool,
    },
    Download(crate::downloads::Note),
    PdfSaved {
        target: PdfFor,
        result: Result<(), String>,
        path: std::path::PathBuf,
        setup: Box<crate::print_setup::PrintSetup>,
        counting: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum WindowHint {
    Pressed,
    Menu(Option<String>),
    User,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opens {
    Tab,
    Window,
    Nothing,
}

#[derive(Debug, Default)]
pub struct NewWindows {
    popup_sent: Option<(String, Instant)>,
    pressed: Option<(u64, Instant)>,
    menu: Option<(u64, String, Instant)>,
}

impl NewWindows {
    pub fn opened_popup(&mut self, url: &str, now: Instant) {
        self.popup_sent = Some((url.to_owned(), now));
        self.pressed = None;
    }

    pub fn hint(&mut self, page: u64, hint: WindowHint, now: Instant) {
        match hint {
            WindowHint::Pressed => self.pressed = Some((page, now)),
            WindowHint::Menu(url) => self.menu = url.map(|url| (page, url, now)),
            WindowHint::User => {}
        }
    }

    pub fn menu_link(&mut self, page: u64) -> Option<String> {
        self.menu
            .take_if(|(from, _, _)| *from == page)
            .map(|(_, url, _)| url)
    }

    pub fn page_pressed(&mut self, page: u64) {
        if self.pressed.is_some_and(|(from, _)| from == page) {
            self.pressed = None;
        }
    }

    pub fn asked(&mut self, page: u64, url: &str, now: Instant) -> Opens {
        let within = |at: Instant, limit: Duration| now.saturating_duration_since(at) < limit;
        if self
            .popup_sent
            .take()
            .is_some_and(|(sent, at)| sent == url && within(at, POPUP_ECHO))
        {
            return Opens::Nothing;
        }
        if !is_web(url) {
            return Opens::Tab;
        }
        if self
            .pressed
            .take()
            .is_some_and(|(from, at)| from == page && within(at, PRESS_WINDOW))
        {
            return Opens::Window;
        }
        if self.menu.as_ref().is_some_and(|(from, link, at)| {
            *from == page && link == url && within(*at, MENU_WINDOW)
        }) {
            self.menu = None;
            return Opens::Window;
        }
        Opens::Tab
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PdfFor {
    Download(u64),
    Preview(u64),
}

pub(crate) struct PdfJob {
    id: u64,
    target: PdfFor,
    path: PathBuf,
    setup: crate::print_setup::PrintSetup,
    counting: bool,
    pages: Option<Vec<u32>>,
}

#[derive(Default)]
pub struct Preview {
    gen: u64,
    pub making: bool,
    pub pages: Vec<Arc<RenderImage>>,
    pub error: Option<String>,
    setup: Option<crate::print_setup::PrintSetup>,
    made: Option<PathBuf>,
}

fn previewed_setup(setup: &crate::print_setup::PrintSetup) -> crate::print_setup::PrintSetup {
    let mut setup = setup.clone();
    setup.more = false;
    setup
}

fn copy_pdf(from: &std::path::Path, to: &std::path::Path) -> Result<(), String> {
    std::fs::copy(from, to).map(|_| ()).map_err(|e| {
        say!(
            "{path} に PDF を書き込めませんでした: {e}",
            path = to.display(),
            e
        )
    })
}

pub type PdfDone = Box<dyn FnOnce(Result<(), String>) + Send + 'static>;

pub trait Engine {
    fn load(&self, url: &str) -> Result<(), String>;
    fn turn_to(&self, url: &str) -> Result<(), String> {
        self.load(url)
    }
    fn back(&self) -> Result<(), String>;
    fn forward(&self) -> Result<(), String>;
    fn reload(&self) -> Result<(), String>;
    fn stop(&self) -> Result<(), String>;
    fn place(&self, bounds: Bounds<Pixels>) -> Result<(), String>;
    fn round(&self, corners: Corners<Pixels>) -> Result<(), String>;
    fn show(&self, visible: bool) -> Result<(), String>;
    fn park(&self) -> Result<(), String> {
        self.show(false)
    }
    fn focus(&self) -> Result<(), String>;
    fn focus_parent(&self) -> Result<(), String>;
    fn url(&self) -> Option<String>;
    fn history(&self) -> (bool, bool);
    fn read(&self, done: Box<dyn Fn(String) + Send + 'static>) -> Result<(), String>;
    fn eval(&self, script: &str, done: Box<dyn Fn(String) + Send + 'static>) -> Result<(), String>;
    fn clear_data(&self) -> Result<(), String>;
    fn snapshot(&self, done: Shot) -> Result<(), String>;
    fn zoom(&self, factor: f64) -> Result<(), String>;
    fn mark_translated(&self, _on: bool) -> Result<(), String> {
        Ok(())
    }
    fn print_title(&self, done: Box<dyn Fn(String) + Send + 'static>) -> Result<(), String>;
    fn print(&self) -> Result<(), String>;
    fn save_pdf(
        &self,
        path: &std::path::Path,
        setup: &crate::print_setup::PrintSetup,
        pages: Option<&[u32]>,
        done: PdfDone,
    ) -> Result<(), String>;
    fn find(
        &self,
        query: &str,
        backwards: bool,
        again: bool,
        done: Box<dyn Fn(bool) + Send + 'static>,
    ) -> Result<(), String>;
    fn move_into(&self, window: &mut Window) -> Result<(), String>;
}

pub struct Setup {
    pub id: u64,
    pub url: String,
    pub bounds: Bounds<Pixels>,
    pub events: async_channel::Sender<(u64, Event)>,
}

#[derive(Clone)]
pub struct Route {
    events: async_channel::Sender<(u64, Event)>,
    to: Rc<RefCell<Result<u64, Vec<Event>>>>,
}

impl Route {
    pub fn new(id: u64, events: async_channel::Sender<(u64, Event)>) -> Self {
        Self {
            events,
            to: Rc::new(RefCell::new(Ok(id))),
        }
    }

    pub fn waiting(&self) -> Self {
        Self {
            events: self.events.clone(),
            to: Rc::new(RefCell::new(Err(Vec::new()))),
        }
    }

    pub fn send(&self, event: Event) {
        match &mut *self.to.borrow_mut() {
            Ok(id) => {
                let _ = self.events.try_send((*id, event));
            }
            Err(held) => held.push(event),
        }
    }

    fn bind(&self, id: u64) {
        let held = std::mem::replace(&mut *self.to.borrow_mut(), Ok(id));
        for event in held.err().unwrap_or_default() {
            let _ = self.events.try_send((id, event));
        }
    }
}

struct Opened {
    engine: Rc<dyn Engine>,
    route: Route,
}

thread_local! {
    static OPENED: RefCell<(u64, Vec<(u64, Opened)>)> = const { RefCell::new((0, Vec::new())) };
}

pub fn hand_over(engine: Rc<dyn Engine>, route: Route) -> u64 {
    OPENED.with(|opened| {
        let (next, waiting) = &mut *opened.borrow_mut();
        *next += 1;
        let token = (u64::from(std::process::id()) << 32) | *next;
        waiting.push((token, Opened { engine, route }));
        token
    })
}

pub fn waiting_opened() -> usize {
    OPENED.with(|opened| opened.borrow().1.len())
}

fn holds_opened(token: u64) -> bool {
    OPENED.with(|opened| opened.borrow().1.iter().any(|(have, _)| *have == token))
}

fn adopt_opened(token: u64, id: u64) -> Option<Rc<dyn Engine>> {
    let opened = take_opened(token)?;
    opened.route.bind(id);
    Some(opened.engine)
}

pub(crate) fn forget_opened(token: u64) {
    drop(take_opened(token));
}

fn take_opened(token: u64) -> Option<Opened> {
    OPENED.with(|opened| {
        let waiting = &mut opened.borrow_mut().1;
        let at = waiting.iter().position(|(have, _)| *have == token)?;
        Some(waiting.remove(at).1)
    })
}

pub type Build = Box<dyn FnOnce() -> Result<Rc<dyn Engine>, String>>;

type MakeEngine = dyn Fn(&mut Window, Setup) -> Result<Build, String>;

pub struct Factory(pub Rc<MakeEngine>);

impl Global for Factory {}

pub fn use_system_browser(cx: &mut App) {
    cx.set_global(Factory(Rc::new(crate::webview::create)));
}

pub struct Page {
    pub id: u64,
    pub url: String,
    pub title: Option<SharedString>,
    pub(crate) icon: Option<(String, String)>,
    pub loading: bool,
    pub can_back: bool,
    pub can_forward: bool,
    pub error: Option<SharedString>,
    pub popup: bool,
    pub task: Option<String>,
    pub(crate) bot: Option<(String, String)>,
    pub(crate) popup_window: Option<AnyWindowHandle>,
    pub(crate) reader: Option<Instant>,
    pub(crate) preview: bool,
    pub(crate) artifact_at: Option<(String, Option<i64>)>,
    rereading: bool,
    untitled: bool,
    draft: Option<(String, malakt_core::direct::Draft)>,
    unsent: HashMap<String, Vec<malakt_core::direct::Area>>,
    pub(crate) engine: Option<Rc<dyn Engine>>,
    pub(crate) opened: Option<u64>,
    pub(crate) window: Option<WindowId>,
    pub(crate) shown: bool,
    pub(crate) bounds: Option<Bounds<Pixels>>,
    pub(crate) rounded: Option<Corners<Pixels>>,
    pub(crate) painted: Option<(WindowId, u64)>,
    pub(crate) creating: bool,
    pub(crate) go_after: Option<String>,
    pub(crate) focused: bool,
    pub shot: Option<Arc<RenderImage>>,
    pub(crate) shot_gen: u64,
    pub(crate) shooting: Option<Instant>,
    pub(crate) shot_failed: bool,
    pub(crate) shot_stale: bool,
    pub zoom: f64,
    pub(crate) zoom_turn: u64,
    pub(crate) zoom_entered: u64,
    pub zoom_recent: bool,
    pub(crate) zoom_leaving: bool,
    pub(crate) find_turn: u64,
    pub find_missing: bool,
    pub translated: bool,
    pub(crate) translate_turn: u64,
    pub(crate) covered: Option<(WindowId, u64)>,
    pub(crate) parked: bool,
    pub(crate) host: Option<u64>,
    pub(crate) seen: Option<Rc<RefCell<remote::Seen>>>,
    pub(crate) host_gen: u64,
    pub(crate) host_shown: bool,
    pub(crate) held: Option<(u64, bool)>,
    pub(crate) wanted: bool,
    pub(crate) drawn_by: Option<EntityId>,
    pub(crate) cut: Option<Pixels>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct SavedGroup {
    #[serde(skip)]
    id: u64,
    name: String,
    color: String,
    collapsed: bool,
}

#[derive(serde::Deserialize)]
struct SavedGroups {
    groups: Vec<SavedGroup>,
    of: Vec<Option<usize>>,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct SavedIds {
    tabs: Vec<u64>,
    groups: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PageShown {
    id: u64,
    url: String,
    title: Option<SharedString>,
    #[serde(default)]
    icon: Option<(String, String)>,
    loading: bool,
    can_back: bool,
    can_forward: bool,
    error: Option<SharedString>,
    popup: bool,
    task: Option<String>,
    zoom: f64,
    zoom_recent: bool,
    find_missing: bool,
    #[serde(default)]
    translated: bool,
    held: Option<(u64, bool)>,
    #[serde(default)]
    opened: Option<u64>,
    #[serde(default)]
    rereading: bool,
    #[serde(default)]
    bot: Option<(String, String)>,
}

impl Page {
    pub(crate) fn shown(&self) -> Option<PageShown> {
        self.reader.is_none().then(|| PageShown {
            id: self.id,
            url: self.url.clone(),
            title: self.title.clone(),
            icon: self.icon.clone(),
            loading: self.loading,
            can_back: self.can_back,
            can_forward: self.can_forward,
            error: self.error.clone(),
            popup: self.popup,
            task: self.task.clone(),
            zoom: self.zoom,
            zoom_recent: self.zoom_recent,
            find_missing: self.find_missing,
            translated: self.translated,
            held: match self.host {
                Some(child) => Some((child, self.host_shown)),
                None => self
                    .window
                    .map(|_| (0, self.wanted || self.engine.is_none())),
            },
            opened: self.opened,
            rereading: self.rereading,
            bot: self.bot.clone(),
        })
    }

    pub fn busy(&self) -> bool {
        self.loading && !self.rereading
    }

    pub(crate) fn elsewhere(&self, here: WindowId, me: u64) -> bool {
        if self.window == Some(here) {
            return false;
        }
        if self.window.is_some() && self.shown {
            return true;
        }
        if self.host.is_some() {
            return self.host_shown;
        }
        self.engine.is_none() && self.held.is_some_and(|(at, shown)| at != me && shown)
    }

    fn take(&mut self, shown: PageShown) {
        self.rereading = shown.rereading;
        self.url = shown.url;
        self.title = shown.title;
        self.icon = shown.icon;
        self.loading = shown.loading;
        self.can_back = shown.can_back;
        self.can_forward = shown.can_forward;
        self.error = shown.error;
        self.popup = shown.popup;
        self.task = shown.task;
        self.zoom = shown.zoom;
        self.zoom_recent = shown.zoom_recent;
        self.find_missing = shown.find_missing;
        self.translated = shown.translated;
        self.held = shown.held;
        self.opened = shown.opened;
        self.bot = shown.bot;
    }

    fn new(id: u64, url: String) -> Self {
        Self {
            id,
            url,
            title: None,
            icon: None,
            loading: false,
            can_back: false,
            can_forward: false,
            error: None,
            popup: false,
            task: None,
            bot: None,
            popup_window: None,
            reader: None,
            preview: false,
            artifact_at: None,
            rereading: false,
            untitled: false,
            draft: None,
            unsent: HashMap::new(),
            engine: None,
            opened: None,
            window: None,
            shown: false,
            bounds: None,
            rounded: None,
            painted: None,
            creating: false,
            go_after: None,
            focused: false,
            shot: None,
            shot_gen: 0,
            shooting: None,
            shot_failed: false,
            shot_stale: false,
            zoom: 1.0,
            zoom_turn: 0,
            zoom_entered: 0,
            zoom_recent: false,
            zoom_leaving: false,
            find_turn: 0,
            find_missing: false,
            translated: false,
            translate_turn: 0,
            covered: None,
            parked: false,
            host: None,
            seen: None,
            host_gen: 0,
            host_shown: false,
            held: None,
            wanted: false,
            drawn_by: None,
            cut: None,
        }
    }

    fn on_screen(&self) -> Option<Bounds<Pixels>> {
        self.bounds.map(|bounds| left_of(bounds, self.cut))
    }

    pub(crate) fn still(&self) -> Option<Still> {
        let width = self.cut.and(self.on_screen()).map(|b| b.size.width);
        self.shot.clone().map(|shot| (shot, width))
    }

    fn forget_shot(&mut self) {
        if self.shown {
            self.shot = None;
        } else {
            self.shot_stale = true;
        }
        self.shot_gen += 1;
        self.shooting = None;
    }

    fn shoot(&mut self, events: &async_channel::Sender<(u64, Event)>) -> Result<(), String> {
        let Some(engine) = self.engine.clone() else {
            return Ok(());
        };
        if !self.shown || self.shot.is_some() || self.shooting.is_some() || self.shot_failed {
            return Ok(());
        }
        let (id, gen) = (self.id, self.shot_gen);
        let events = events.clone();
        self.shooting = Some(Instant::now());
        let started = engine.snapshot(Box::new(move |image| {
            let _ = events.try_send((id, Event::Snapshot { gen, image }));
        }));
        if started.is_err() {
            self.shooting = None;
            self.shot_failed = true;
        }
        started
    }

    pub fn zoom_badge(&self) -> bool {
        !is_actual_size(self.zoom) || self.zoom_recent || self.zoom_leaving
    }

    pub fn icon_url(&self) -> Option<&str> {
        let (of, url) = self.icon.as_ref()?;
        (crate::favicon::origin(&self.url).as_deref() == Some(of.as_str())).then_some(url.as_str())
    }

    fn set_icon(&mut self, url: Option<String>) {
        self.icon = url.and_then(|url| crate::favicon::origin(&self.url).map(|of| (of, url)));
    }

    pub fn label(&self) -> SharedString {
        if let Some(name) = crate::attachment_page::name_in(&self.url) {
            return name.into();
        }
        if let Some(title) = &self.title {
            return title.clone();
        }
        if self.url == BLANK || self.url.is_empty() {
            return say!("新しいタブ").into();
        }
        if crate::artifact::is_page(&self.url) {
            return say!("アーティファクト").into();
        }
        host(&self.url).unwrap_or(&self.url).to_owned().into()
    }

    fn json(&self, active: bool) -> Value {
        json!({
            "tab": self.id,
            "url": self.url,
            "title": self.title.as_ref().map(|t| t.to_string()),
            "loading": self.loading,
            "shown": active,
            "window": self.popup,
            "zoom": zoom_label(self.zoom),
        })
    }
}

pub fn host(url: &str) -> Option<&str> {
    let rest = url.split_once("://")?.1;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host = &rest[..end];
    let host = host.rsplit('@').next().unwrap_or(host);
    (!host.is_empty()).then_some(host)
}

pub use malakt_core::weblink::is_web;

pub fn is_file(url: &str) -> bool {
    url.trim().to_ascii_lowercase().starts_with("file:")
}

pub fn opens_inside(url: &str) -> bool {
    is_web(url)
        || is_file(url)
        || crate::extensions::is_page(url)
        || crate::artifact::is_page(url)
        || crate::attachment_page::is_page(url)
}

fn encode_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for byte in path.bytes() {
        match byte {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'-'
            | b'_'
            | b'.'
            | b'~'
            | b'/'
            | b':'
            | b'!'
            | b'$'
            | b'&'
            | b'\''
            | b'('
            | b')'
            | b'*'
            | b'+'
            | b','
            | b';'
            | b'='
            | b'@' => out.push(byte as char),
            b'\\' => out.push('/'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn has_drive(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/')
}

fn file_url(text: &str, home: Option<&std::path::Path>) -> Option<String> {
    let text = text
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or(text)
        .trim();
    if text.len() >= 5 && text.as_bytes()[..5].eq_ignore_ascii_case(b"file:") {
        let rest = text[5..].replace('\\', "/");
        let slashes = rest.len() - rest.trim_start_matches('/').len();
        let path = &rest[slashes..];
        if path.is_empty() {
            return None;
        }
        if slashes == 2 {
            if let Some(local) = path.strip_prefix("localhost/") {
                return Some(format!("file:///{local}"));
            }
            if !has_drive(path) {
                return Some(format!("file://{path}"));
            }
        }
        return Some(format!("file:///{path}"));
    }
    if has_drive(text) {
        return Some(format!("file:///{}", encode_path(text)));
    }
    if let Some(share) = text.strip_prefix("\\\\") {
        return (!share.is_empty()).then(|| format!("file://{}", encode_path(share)));
    }
    if text.starts_with('/') && !text.starts_with("//") {
        return Some(format!("file://{}", encode_path(text)));
    }
    if let Some(rest) = text.strip_prefix("~/").or_else(|| text.strip_prefix("~\\")) {
        let home = home?.to_str()?.trim_end_matches(['/', '\\']);
        let root = if home.starts_with('/') { "" } else { "/" };
        return Some(format!(
            "file://{root}{}/{}",
            encode_path(home),
            encode_path(rest)
        ));
    }
    None
}

pub fn normalize(input: &str) -> String {
    let text = input.trim();
    if text.is_empty() {
        return BLANK.to_owned();
    }
    if let Some(url) = crate::artifact::target(text) {
        return url;
    }
    if crate::attachment_page::is_page(text) {
        return crate::artifact::canonical(text).into_owned();
    }
    if crate::extensions::is_page(text) {
        return text.to_owned();
    }
    if let Some(url) = file_url(text, dirs::home_dir().as_deref()) {
        return url;
    }
    let lower = text.to_ascii_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("about:")
        || lower.starts_with("data:")
    {
        return text.to_owned();
    }
    let looks_like_host = !text.contains(char::is_whitespace)
        && (text.contains('.') || text.starts_with("localhost"))
        && !text.starts_with('.')
        && !text.ends_with('.');
    if looks_like_host {
        let local = lower.starts_with("localhost") || lower.starts_with("127.");
        return format!("{}://{text}", if local { "http" } else { "https" });
    }
    let mut query = String::new();
    for byte in text.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                query.push(*byte as char)
            }
            b' ' => query.push('+'),
            _ => query.push_str(&format!("%{byte:02X}")),
        }
    }
    format!("{SEARCH}{query}")
}

impl Terms {
    pub(crate) fn take_pages(
        &mut self,
        pages: Vec<PageShown>,
    ) -> (Vec<u64>, Vec<AnyWindowHandle>, Vec<u64>) {
        let mut old = std::mem::take(&mut self.pages);
        let mut windows_wanted = Vec::new();
        let mut windows_gone = Vec::new();
        let mut behind = Vec::new();
        for shown in pages {
            let mut page = match old.iter().position(|p| p.id == shown.id) {
                Some(at) => old.remove(at),
                None => {
                    let asked = shown.popup
                        && match self.popups_asked.iter().position(|u| *u == shown.url) {
                            Some(at) => {
                                self.popups_asked.remove(at);
                                true
                            }
                            None => false,
                        };
                    if shown.popup && (asked || shown.opened.is_some_and(holds_opened)) {
                        windows_wanted.push(shown.id);
                    }
                    Page::new(shown.id, shown.url.clone())
                }
            };
            page.take(shown);
            if !page.popup
                && page.engine.is_none()
                && page.held.is_some_and(|(_, shown)| !shown)
                && page.opened.is_some_and(holds_opened)
            {
                behind.push(page.id);
            }
            self.pages.push(page);
        }
        let (previews, old): (Vec<_>, Vec<_>) = old.into_iter().partition(|p| p.preview);
        self.pages.extend(previews);
        for gone in old {
            if let Some(token) = gone.opened {
                forget_opened(token);
            }
            if let Some(window) = gone.popup_window {
                windows_gone.push(window);
            }
        }
        (windows_wanted, windows_gone, behind)
    }

    pub fn page(&self, id: u64) -> Option<&Page> {
        self.pages.iter().find(|page| page.id == id)
    }

    pub(crate) fn page_mut(&mut self, id: u64) -> Option<&mut Page> {
        self.pages.iter_mut().find(|page| page.id == id)
    }

    pub fn active_page(&self) -> Option<&Page> {
        self.active.and_then(|id| self.page(id))
    }

    pub fn place_of(&self, input: &str, cx: &App) -> String {
        let store = &self.db.read(cx).store;
        crate::attachment_page::target(input, |id| store.attachment(id).ok())
            .unwrap_or_else(|| normalize(input))
    }

    pub fn open_page(&mut self, url: &str, cx: &mut Context<Self>) -> Option<u64> {
        self.open_page_for(url, None, cx)
    }

    pub fn open_page_for(
        &mut self,
        url: &str,
        task: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        if self.ask_owner(cx, || term::mirror::Cmd::OpenPage {
            url: url.to_owned(),
            task: task.map(str::to_owned),
        }) {
            return None;
        }
        self.add_page(url, task, true, true, cx)
    }

    pub fn open_page_behind(&mut self, url: &str, cx: &mut Context<Self>) -> Option<u64> {
        if self.ask_owner(cx, || term::mirror::Cmd::OpenPageBehind {
            url: url.to_owned(),
        }) {
            return None;
        }
        let id = self.add_page(url, None, true, false, cx)?;
        cx.defer(move |cx| warm_page(id, cx));
        Some(id)
    }

    pub(crate) fn note_bot_run(
        &mut self,
        id: u64,
        run: u64,
        lasts: Duration,
        cx: &mut Context<Self>,
    ) {
        if self.ask_owner(cx, || term::mirror::Cmd::BotRun {
            id,
            run,
            millis: lasts.as_millis() as u64,
        }) {
            return;
        }
        let until = cx.background_executor().now() + lasts;
        self.bot_runs.entry(id).or_default().insert(run, until);
    }

    fn bot_runs_on(&self, id: u64, cx: &App) -> bool {
        let now = cx.background_executor().now();
        self.bot_runs
            .get(&id)
            .is_some_and(|runs| runs.values().any(|until| now < *until))
    }

    pub fn open_new_tab_for(
        &mut self,
        url: &str,
        task: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        if self.ask_owner(cx, || term::mirror::Cmd::OpenNewTab {
            url: url.to_owned(),
            task: task.map(str::to_owned),
        }) {
            return None;
        }
        self.add_page(url, task, false, true, cx)
    }

    fn add_page(
        &mut self,
        url: &str,
        task: Option<&str>,
        reuse: bool,
        front: bool,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        self.error = None;
        if !self.db.read(cx).unlocked {
            return None;
        }
        let url = self.place_of(url, cx);
        if reuse && url != BLANK {
            let same = self.pages.iter_mut().find(|p| !p.popup && p.url == url);
            if let Some(page) = same {
                let id = page.id;
                if let Some(task) = task {
                    page.task = Some(task.to_owned());
                }
                if front {
                    self.activate(Some(id), cx);
                }
                self.save_pages(cx);
                return Some(id);
            }
        }
        let id = self.take_id(cx);
        let mut page = Page::new(id, url.clone());
        page.task = task.map(str::to_owned);
        self.pages.push(page);
        if front {
            self.active = Some(id);
            self.focus_wanted = false;
            self.focus_bar = url == BLANK;
        }
        self.save_pages(cx);
        cx.notify();
        Some(id)
    }

    pub(crate) fn take_id(&mut self, cx: &mut Context<Self>) -> u64 {
        let id = self.next;
        self.next += 1;
        let next = self.next.to_string();
        let saved = self.db.update(cx, |db, _| {
            db.store.set_setting(TAB_NEXT_SETTING, Some(&next))
        });
        if let Err(e) = saved {
            self.fail(say!("ブラウザのタブを保存できませんでした: {e}", e), cx);
        }
        id
    }

    pub(crate) fn restore_next_id(&mut self, cx: &mut Context<Self>) {
        match self.db.read(cx).store.setting(TAB_NEXT_SETTING) {
            Ok(saved) => {
                let saved = saved.and_then(|next| next.parse::<u64>().ok());
                self.next = self.next.max(saved.unwrap_or(1));
            }
            Err(e) => self.fail(say!("ブラウザのタブを読めませんでした: {e}", e), cx),
        }
    }

    pub fn set_task_side(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || term::mirror::Cmd::SetTaskSide { on }) {
            return;
        }
        if self.task_side == on {
            return;
        }
        let saved = self.db.update(cx, |db, _| {
            db.store.set_setting(TASK_SIDE_SETTING, on.then_some("1"))
        });
        match saved {
            Ok(()) => self.task_side = on,
            Err(e) => self.fail(say!("タスクの詳細の表示を保存できませんでした: {e}", e), cx),
        }
        cx.notify();
    }

    pub fn set_tabs_beside(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || term::mirror::Cmd::SetTabsBeside { on }) {
            return;
        }
        if self.tabs_beside == on {
            return;
        }
        let saved = self.db.update(cx, |db, _| {
            db.store.set_setting(TABS_BESIDE_SETTING, on.then_some("1"))
        });
        match saved {
            Ok(()) => self.tabs_beside = on,
            Err(e) => self.fail(say!("タブの並べ方を保存できませんでした: {e}", e), cx),
        }
        cx.notify();
    }

    pub(crate) fn restore_tabs_beside(&mut self, cx: &mut Context<Self>) {
        match self.db.read(cx).store.setting(TABS_BESIDE_SETTING) {
            Ok(on) => self.tabs_beside = on.as_deref() == Some("1"),
            Err(e) => self.fail(say!("タブの並べ方を読めませんでした: {e}", e), cx),
        }
    }

    pub fn set_task_side_width(&mut self, width: f32, save: bool, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || term::mirror::Cmd::SetTaskSideWidth { width, save }) {
            return;
        }
        let width = width.max(TASK_SIDE_MIN).round();
        if width != self.task_side_width {
            self.task_side_width = width;
            cx.notify();
        }
        if !save {
            return;
        }
        let text = width.to_string();
        let value = (width != TASK_SIDE_WIDTH).then_some(text.as_str());
        let saved = self.db.update(cx, |db, _| {
            db.store.set_setting(TASK_SIDE_WIDTH_SETTING, value)
        });
        if let Err(e) = saved {
            self.fail(say!("タスクの詳細の幅を保存できませんでした: {e}", e), cx);
        }
    }

    pub(crate) fn restore_task_side(&mut self, cx: &mut Context<Self>) {
        let read = {
            let store = &self.db.read(cx).store;
            store
                .setting(TASK_SIDE_SETTING)
                .and_then(|on| Ok((on, store.setting(TASK_SIDE_WIDTH_SETTING)?)))
        };
        match read {
            Ok((on, width)) => {
                self.task_side = on.as_deref() == Some("1");
                self.task_side_width = width
                    .and_then(|w| w.parse::<f32>().ok())
                    .filter(|w| w.is_finite())
                    .map_or(TASK_SIDE_WIDTH, |w| w.max(TASK_SIDE_MIN));
            }
            Err(e) => self.fail(say!("タスクの詳細の表示を読めませんでした: {e}", e), cx),
        }
    }

    pub(crate) fn open_popup_page(&mut self, url: &str, cx: &mut Context<Self>) -> Option<u64> {
        if self.ask_owner(cx, || term::mirror::Cmd::OpenPopupPage {
            url: url.to_owned(),
        }) {
            let place = self.place_of(url, cx);
            self.popups_asked.push(place);
            return None;
        }
        self.error = None;
        if !self.db.read(cx).unlocked {
            return None;
        }
        let id = self.take_id(cx);
        let mut page = Page::new(id, self.place_of(url, cx));
        page.popup = true;
        self.pages.push(page);
        cx.notify();
        Some(id)
    }

    pub(crate) fn dock_popup(
        &mut self,
        id: u64,
        cx: &mut Context<Self>,
    ) -> Option<AnyWindowHandle> {
        if self.remote {
            if let Some(page) = self.page_mut(id) {
                page.popup = false;
                page.engine = None;
            }
            self.ask_owner(cx, || term::mirror::Cmd::DockPopup { id });
            return None;
        }
        let page = self.page_mut(id).filter(|p| p.popup)?;
        page.popup = false;
        let window = page.popup_window.take();
        page.engine = None;
        page.window = None;
        page.shown = false;
        page.focused = false;
        page.bounds = None;
        page.forget_shot();
        self.activate(Some(id), cx);
        self.save_pages(cx);
        cx.notify();
        window
    }

    pub(crate) fn drop_engines_in(&mut self, window: WindowId, cx: &mut Context<Self>) {
        let remote = self.remote;
        for page in &mut self.pages {
            if page.window != Some(window) {
                continue;
            }
            if remote && page.engine.is_some() {
                let cmd = term::mirror::Cmd::Released { page: page.id };
                if !crate::ipc::call(term::mirror::KEY, &cmd, cx) {
                    eprintln!(
                        "ページを閉じたことを、シェルを動かしているウィンドウに送れませんでした"
                    );
                }
            }
            page.engine = None;
            page.window = None;
            page.shown = false;
            page.focused = false;
            page.bounds = None;
            page.forget_shot();
        }
    }

    fn target_page(&self, id: Option<u64>) -> Option<u64> {
        id.or(self.active)
            .filter(|id| self.page(*id).is_some_and(|p| p.reader.is_none()))
    }

    fn page_rows(&self) -> Vec<Value> {
        self.pages
            .iter()
            .filter(|p| p.reader.is_none())
            .map(|p| {
                let mut row = p.json(self.active == Some(p.id));
                if let Some((_, name)) = &p.bot {
                    row["bot"] = json!(name);
                }
                if let Some(group) = self.group_of(p.id) {
                    row["group"] = json!(group.id);
                    row["group_name"] = json!(group.name);
                }
                row
            })
            .collect()
    }

    fn no_page(&self, asked: Option<u64>) -> String {
        let what = match asked {
            Some(tab) => format!("タブ {tab} はありません"),
            None => "ブラウザのタブを見ていません".to_owned(),
        };
        format!(
            "{what}\n今開いているブラウザのタブから選び、tab を渡して呼び直してください: {}",
            Value::Array(self.page_rows())
        )
    }

    fn open_reader(&mut self, url: &str) -> Result<u64, String> {
        let old: Vec<u64> = self
            .pages
            .iter()
            .filter(|p| !p.preview && p.reader.is_some_and(|born| born.elapsed() > READER_LIFE))
            .map(|p| p.id)
            .collect();
        for id in old {
            self.close_reader(id);
        }
        let id = self.next;
        self.next += 1;
        let mut page = Page::new(id, url.to_owned());
        page.popup = true;
        page.reader = Some(Instant::now());
        page.bounds = Some(Bounds {
            origin: Point::default(),
            size: gpui_kit::size(gpui_kit::px(1280.), gpui_kit::px(900.)),
        });
        self.pages.push(page);
        Ok(id)
    }

    pub(crate) fn close_reader(&mut self, id: u64) {
        self.pages.retain(|p| p.id != id || p.reader.is_none());
    }

    pub(crate) fn show_preview(&mut self, current: Option<u64>, url: &str) -> u64 {
        let url = normalize(url);
        if let Some(page) = current
            .and_then(|id| self.page_mut(id))
            .filter(|page| page.preview)
        {
            if page.url != url {
                page.url = url;
                page.artifact_at = None;
                page.error = None;
                page.forget_shot();
                match page.engine.clone() {
                    Some(engine) => {
                        page.error = engine.turn_to(&page.url).err().map(Into::into);
                    }
                    None => page.go_after = Some(page.url.clone()),
                }
            }
            return page.id;
        }
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1 << 62);
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut page = Page::new(id, url);
        page.popup = true;
        page.preview = true;
        page.reader = Some(Instant::now());
        self.pages.push(page);
        id
    }

    fn is_preview(&self, id: u64) -> bool {
        self.page(id).is_some_and(|page| page.preview)
    }

    pub fn navigate(&mut self, id: u64, input: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || term::mirror::Cmd::Navigate {
            id,
            input: input.to_owned(),
        }) {
            return;
        }
        let url = self.place_of(input, cx);
        let Some(page) = self.page_mut(id) else {
            return;
        };
        page.url = url.clone();
        page.title = None;
        page.artifact_at = None;
        let failed = match page.engine.clone() {
            Some(engine) => {
                page.loading = true;
                engine.load(&url).err()
            }
            None => {
                if page.creating {
                    page.go_after = Some(url.clone());
                }
                None
            }
        };
        if let Some(error) = failed {
            self.fail(say!("{url} を開けませんでした: {error}", url, error), cx);
        }
        self.save_pages(cx);
        cx.notify();
    }

    pub fn edit_page(&mut self, id: u64, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || term::mirror::Cmd::EditPage { id }) {
            return;
        }
        let Some(engine) = self.page(id).and_then(|page| page.engine.clone()) else {
            return;
        };
        if let Err(error) = engine.eval(crate::artifact_direct::TOGGLE, Box::new(|_| {})) {
            self.fail(say!("編集を開けませんでした: {error}", error), cx);
        }
    }

    pub fn translate_page(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(url) = self.page(id).map(|p| p.url.clone()) else {
            return;
        };
        if let Some(translator) = crate::device_translate::translator() {
            self.translate_on_device(id, url, translator, cx);
        }
    }

    pub fn bot_translate(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(url) = self
            .page(id)
            .map(|p| p.url.clone())
            .filter(|url| is_web(url))
        else {
            return;
        };
        let text = malakt_core::bot_translate::request(&url);
        cx.defer(move |cx| crate::bot_focus::say_to_chat(text, cx));
    }

    pub fn translate_choice(&self, id: u64) -> Option<(&'static str, bool)> {
        crate::device_translate::translator()?;
        let page = self.page(id);
        let label = translate::state_label(page.is_some_and(|p| p.translated));
        let can = page.is_some_and(|p| translate::can_toggle(&p.url));
        Some((label, can))
    }

    fn translate_on_device(
        &mut self,
        id: u64,
        url: String,
        translator: crate::device_translate::Translator,
        cx: &mut Context<Self>,
    ) {
        if self.ask_owner(cx, || term::mirror::Cmd::TranslatePage { id }) {
            return;
        }
        if !translate::can_toggle(&url) {
            self.fail(say!("{url} は翻訳できないページです", url), cx);
            return;
        }
        let Some((engine, turn)) = self.page_mut(id).and_then(|page| {
            let engine = page.engine.clone()?;
            page.translate_turn += 1;
            Some((engine, page.translate_turn))
        }) else {
            return;
        };
        let (send, found) = async_channel::bounded(1);
        let asked = engine.eval(
            &translate::page_call("toggle()"),
            Box::new(move |texts| {
                let _ = send.try_send(texts);
            }),
        );
        if let Err(error) = asked {
            self.fail(
                say!("{url} を翻訳できませんでした: {error}", url, error),
                cx,
            );
            return;
        }
        cx.spawn(async move |this, cx| {
            let Ok(found) = found.recv().await else {
                return;
            };
            let texts = match serde_json::from_str::<Option<Vec<String>>>(&found) {
                Ok(Some(texts)) if !texts.is_empty() => texts,
                Ok(Some(_)) => return,
                Ok(None) => {
                    this.update(cx, |this, cx| this.set_translated(id, false, cx))
                        .ok();
                    return;
                }
                Err(error) => {
                    this.update(cx, |this, cx| {
                        this.fail(
                            say!("{url} を翻訳できませんでした: {error}", url, error),
                            cx,
                        )
                    })
                    .ok();
                    return;
                }
            };
            let (send, translated) = async_channel::bounded(1);
            let asked = this.update(cx, |_, _| {
                translator(
                    texts,
                    malakt_words::shown().code(),
                    Box::new(move |done| {
                        let _ = send.try_send(done);
                    }),
                )
            });
            if asked.is_err() {
                return;
            }
            let Ok(done) = translated.recv().await else {
                return;
            };
            this.update(cx, |this, cx| {
                this.put_translation(id, &url, turn, done, cx)
            })
            .ok();
        })
        .detach();
    }

    fn put_translation(
        &mut self,
        id: u64,
        url: &str,
        turn: u64,
        done: Result<Vec<String>, String>,
        cx: &mut Context<Self>,
    ) {
        let Some(engine) = self
            .page(id)
            .filter(|page| page.url == url && page.translate_turn == turn)
            .and_then(|page| page.engine.clone())
        else {
            return;
        };
        let put = done.and_then(|texts| {
            let texts = serde_json::json!(texts);
            engine.eval(
                &translate::page_call(&format!("put({texts})")),
                Box::new(|_| {}),
            )
        });
        match put {
            Ok(()) => self.set_translated(id, true, cx),
            Err(error) => self.fail(
                say!("{url} を翻訳できませんでした: {error}", url, error),
                cx,
            ),
        }
    }

    fn set_translated(&mut self, id: u64, on: bool, cx: &mut Context<Self>) {
        let Some(page) = self.page_mut(id) else {
            return;
        };
        page.translated = on;
        if let Some(Err(error)) = page.engine.as_ref().map(|e| e.mark_translated(on)) {
            self.fail(error, cx);
        }
        cx.notify();
    }

    pub fn page_step(&mut self, id: u64, step: Step, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || term::mirror::Cmd::PageStep { id, step }) {
            return;
        }
        let Some(page) = self.page_mut(id) else {
            return;
        };
        if step == Step::Reload && page.engine.is_none() {
            page.error = None;
            cx.notify();
            return;
        }
        let Some(engine) = page.engine.clone() else {
            return;
        };
        let result = match step {
            Step::Back => engine.back(),
            Step::Forward => engine.forward(),
            Step::Reload => engine.reload(),
            Step::Stop => engine.stop(),
        };
        match result {
            Ok(()) => {
                if step == Step::Stop {
                    page.loading = false;
                }
            }
            Err(e) => self.fail(step.failed(&e), cx),
        }
        cx.notify();
    }

    pub fn zoom_page(&mut self, id: u64, step: Zoom, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || term::mirror::Cmd::ZoomPage { id, step }) {
            return;
        }
        let Some(page) = self.page_mut(id) else {
            return;
        };
        let to = zoom_step(page.zoom, step);
        if let Some(engine) = page.engine.clone() {
            if let Err(e) = engine.zoom(to) {
                self.fail(say!("ページの拡大率を変更できませんでした: {e}", e), cx);
                return;
            }
        }
        let entering = !page.zoom_badge();
        page.zoom = to;
        page.forget_shot();
        page.zoom_turn += 1;
        if entering {
            page.zoom_entered = page.zoom_turn;
        }
        page.zoom_recent = true;
        page.zoom_leaving = false;
        let turn = page.zoom_turn;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(ZOOM_SHOWN).await;
            let leaving = this
                .update(cx, |this, cx| {
                    let page = this.page_mut(id).filter(|p| p.zoom_turn == turn)?;
                    page.zoom_recent = false;
                    page.zoom_leaving = is_actual_size(page.zoom);
                    cx.notify();
                    Some(page.zoom_leaving)
                })
                .ok()
                .flatten()
                .unwrap_or(false);
            if !leaving {
                return;
            }
            cx.background_executor().timer(ZOOM_FADE).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(page) = this.page_mut(id).filter(|p| p.zoom_turn == turn) {
                    page.zoom_leaving = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn answer_data(&mut self, id: u64, from: &str, asked: &str, cx: &mut Context<Self>) {
        let Some(page) = self.page(id) else {
            return;
        };
        let same = crate::artifact::host(from).is_some()
            && crate::artifact::host(&page.url) == crate::artifact::host(from);
        let Some(engine) = page.engine.clone().filter(|_| same) else {
            return;
        };
        if let Some((call, fetch)) = crate::artifact_net::fetch_asked(asked) {
            let Some(artifact) = crate::artifact::id_in(from) else {
                return;
            };
            self.net_fetch(id, artifact, call, fetch, cx);
            return;
        }
        let script = if let Some((call, text)) = crate::artifact::copy_asked(asked) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            Some(crate::artifact::copied(call))
        } else if let Some((call, draft)) = crate::artifact::draft_asked(asked, from) {
            let Some(page) = self.page_mut(id) else {
                return;
            };
            let Some(shown) = crate::artifact::id_in(from) else {
                return;
            };
            match draft {
                crate::artifact::Draft::Keep(draft) => {
                    page.draft = draft.map(|draft| (shown, draft));
                    Some(crate::artifact::draft_answer(call, None))
                }
                crate::artifact::Draft::Read(areas) => {
                    if let Some(areas) = page.unsent.remove(&shown) {
                        let draft = malakt_core::direct::Draft {
                            areas,
                            fresh: false,
                        };
                        page.draft = Some((shown.clone(), draft));
                    }
                    let kept = page.draft.as_ref().filter(|(of, _)| *of == shown);
                    let back = kept.map(|(_, draft)| draft.back(&areas));
                    if let Some(back) = &back {
                        page.draft = back.left().map(|draft| (shown, draft));
                    }
                    Some(crate::artifact::draft_answer(call, back.as_ref()))
                }
            }
        } else {
            let Some(shared) = cx.try_global::<crate::db::Shared>().map(|s| s.0.clone()) else {
                return;
            };
            let answer = shared.update(cx, |db, cx| {
                let unlocked = db.unlocked;
                let answer = crate::artifact::answer(asked, from, &mut db.store, unlocked);
                let wrote = answer.as_ref().map(|answer| answer.wrote);
                if wrote.is_some_and(|wrote| wrote != crate::artifact::Wrote::Nothing) {
                    cx.notify();
                }
                answer
            });
            let left = answer.as_ref().filter(|answer| !answer.rest.is_empty());
            if let (Some(answer), Some(shown)) = (left, crate::artifact::id_in(from)) {
                if let Some(page) = self.page_mut(id) {
                    page.unsent.insert(shown, answer.rest.clone());
                }
            }
            if answer.as_ref().map(|answer| answer.wrote) == Some(crate::artifact::Wrote::Quietly) {
                self.stamp_artifact(id, cx);
            }
            answer.map(|answer| answer.script)
        };
        let Some(script) = script else {
            return;
        };
        if let Err(error) = engine.eval(&script, Box::new(|_| {})) {
            self.error = Some(
                say!(
                    "アーティファクトのページにデータを渡せませんでした: {error}",
                    error
                )
                .into(),
            );
            cx.notify();
        }
    }

    fn page_key(&mut self, id: u64, key: &str, cx: &mut Context<Self>) {
        if !crate::shell_keys::is_page_key(key) {
            return;
        }
        let Some(keystroke) = crate::shell_keys::keystroke(key) else {
            return;
        };
        let Some(here) = self.page(id).and_then(|p| p.window) else {
            return;
        };
        self.browser_focus
            .retain(|(_, focus)| focus.upgrade().is_some());
        let focus = self
            .browser_focus
            .iter()
            .find(|(window, _)| *window == here)
            .and_then(|(_, focus)| focus.upgrade());
        let Some(window) = cx.windows().into_iter().find(|w| w.window_id() == here) else {
            return;
        };
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                if let Some(focus) = &focus {
                    if !focus.contains_focused(window, cx) {
                        window.focus(focus, cx);
                    }
                }
                window.dispatch_keystroke(keystroke, cx);
            });
        });
    }

    pub(crate) fn note_browser_focus(&mut self, window: WindowId, focus: &FocusHandle) {
        self.browser_focus
            .retain(|(w, f)| *w != window && f.upgrade().is_some());
        self.browser_focus.push((window, focus.downgrade()));
    }

    pub(crate) fn release_page(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(page) = self.page_mut(id) else {
            return;
        };
        if !std::mem::take(&mut page.focused) {
            return;
        }
        if let Some(engine) = page.engine.clone() {
            if let Err(e) = engine.focus_parent() {
                self.fail(say!("キーの入力先を戻せませんでした: {e}", e), cx);
            }
        }
    }

    pub(crate) fn take_keys_back(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(page) = self.page(id) else {
            return;
        };
        if page.focused {
            return;
        }
        if let Some(engine) = page.engine.clone() {
            if let Err(e) = engine.focus_parent() {
                self.fail(say!("キーの入力先を戻せませんでした: {e}", e), cx);
            }
        }
    }

    pub(crate) fn focus_page(&mut self, id: u64, cx: &mut Context<Self>) {
        self.focus_page = Some(id);
        cx.notify();
    }

    pub fn reopen_page(&mut self, cx: &mut Context<Self>) -> Option<u64> {
        if self.ask_owner(cx, || term::mirror::Cmd::ReopenPage) {
            return None;
        }
        let (url, task) = self.closed_pages.pop()?;
        let opened = self.open_page_for(&url, task.as_deref(), cx);
        match opened {
            Some(id) => self.focus_page = Some(id),
            None => self.closed_pages.push((url, task)),
        }
        opened
    }

    pub fn find_in_page(
        &mut self,
        id: u64,
        query: &str,
        backwards: bool,
        again: bool,
        cx: &mut Context<Self>,
    ) {
        if self.ask_owner(cx, || term::mirror::Cmd::FindInPage {
            id,
            query: query.to_owned(),
            backwards,
            again,
        }) {
            return;
        }
        let events = self.page_events.clone();
        let Some(page) = self.page_mut(id) else {
            return;
        };
        page.find_turn += 1;
        page.find_missing = false;
        let Some(engine) = page.engine.clone().filter(|_| !query.is_empty()) else {
            cx.notify();
            return;
        };
        let turn = page.find_turn;
        let done = Box::new(move |found| {
            let _ = events.try_send((id, Event::Found { turn, found }));
        });
        if let Err(e) = engine.find(query, backwards, again, done) {
            self.fail(say!("ページの中を検索できませんでした: {e}", e), cx);
        }
        cx.notify();
    }

    pub fn print_page(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(engine) = self.page(id).and_then(|p| p.engine.clone()) else {
            return;
        };
        if let Err(e) = engine.print() {
            self.fail(say!("ページを印刷できませんでした: {e}", e), cx);
        }
    }

    pub fn save_page_pdf(
        &mut self,
        id: u64,
        name: &str,
        setup: &crate::print_setup::PrintSetup,
        cx: &mut Context<Self>,
    ) {
        let dir = match crate::downloads::download_dir(cx) {
            Ok(dir) => dir,
            Err(e) => {
                self.fail(say!("PDF を保存できませんでした: {e}", e), cx);
                return;
            }
        };
        let path = dir.join(crate::downloads::pdf_name(name));
        self.save_page_pdf_at(id, path, setup, cx);
    }

    pub fn save_page_pdf_at(
        &mut self,
        id: u64,
        path: PathBuf,
        setup: &crate::print_setup::PrintSetup,
        cx: &mut Context<Self>,
    ) {
        let Some(url) = self
            .page(id)
            .filter(|p| p.engine.is_some())
            .map(|p| p.url.clone())
        else {
            return;
        };
        if let Some(dir) = path.parent() {
            if let Err(e) = std::fs::create_dir_all(dir) {
                self.fail(
                    say!(
                        "{path} に PDF を保存できませんでした: {e}",
                        path = dir.display(),
                        e
                    ),
                    cx,
                );
                return;
            }
        }
        let downloads = crate::downloads::shared(cx);
        let item = downloads.update(cx, |d, cx| d.pdf_started(url, path.clone(), cx));
        let wanted = previewed_setup(setup);
        if let Some(preview) = self
            .previews
            .get_mut(&id)
            .filter(|p| p.setup.as_ref() == Some(&wanted))
        {
            if let Some(made) = preview.made.take() {
                let copied = cx.background_spawn(async move {
                    let copied = copy_pdf(&made, &path);
                    crate::print_setup::discard(&made);
                    copied
                });
                cx.spawn(async move |_, cx| {
                    let result = copied.await;
                    downloads.update(cx, |d, cx| d.pdf_done(item, result, cx));
                })
                .detach();
                return;
            }
            if preview.making {
                let gen = preview.gen;
                self.saves_after_preview
                    .entry((id, gen))
                    .or_default()
                    .push((item, path));
                return;
            }
        }
        let counting = !setup.every_page() && setup.per_sheet() > 1;
        self.queue_pdf(
            PdfJob {
                id,
                target: PdfFor::Download(item),
                path,
                setup: setup.clone(),
                counting,
                pages: None,
            },
            cx,
        );
    }

    pub fn preview_pdf(
        &mut self,
        id: u64,
        setup: &crate::print_setup::PrintSetup,
        cx: &mut Context<Self>,
    ) {
        if self.page(id).and_then(|p| p.engine.as_ref()).is_none() {
            return;
        }
        self.preview_gen += 1;
        let gen = self.preview_gen;
        let preview = self.previews.entry(id).or_default();
        preview.gen = gen;
        preview.making = true;
        preview.setup = Some(previewed_setup(setup));
        if let Some(made) = preview.made.take() {
            crate::print_setup::discard(&made);
        }
        self.drop_queued_previews(id);
        self.queue_pdf(
            PdfJob {
                id,
                target: PdfFor::Preview(gen),
                path: crate::print_preview::temp_path(),
                setup: setup.clone(),
                counting: !setup.every_page() && setup.per_sheet() > 1,
                pages: None,
            },
            cx,
        );
        cx.notify();
    }

    pub fn preview(&self, id: u64) -> Option<&Preview> {
        self.previews.get(&id)
    }

    pub fn end_preview(&mut self, id: u64) {
        if let Some(made) = self.previews.remove(&id).and_then(|p| p.made) {
            crate::print_setup::discard(&made);
        }
        self.drop_queued_previews(id);
    }

    fn drop_queued_previews(&mut self, id: u64) {
        let saves = &self.saves_after_preview;
        self.pdf_jobs.retain(|job| {
            job.id != id
                || !matches!(job.target, PdfFor::Preview(gen) if !saves.contains_key(&(id, gen)))
        });
    }

    fn preview_current(&self, id: u64, gen: u64) -> bool {
        self.previews.get(&id).is_some_and(|p| p.gen == gen)
    }

    fn queue_pdf(&mut self, job: PdfJob, cx: &mut Context<Self>) {
        self.pdf_jobs.push_back(job);
        self.next_pdf(cx);
    }

    fn next_pdf(&mut self, cx: &mut Context<Self>) {
        while let Some(at) = self
            .pdf_jobs
            .iter()
            .position(|job| !self.pdf_running.contains(&job.id))
        {
            let Some(job) = self.pdf_jobs.remove(at) else {
                return;
            };
            let started = match self.page(job.id).and_then(|p| p.engine.clone()) {
                Some(engine) => self.pdf_pass(&engine, &job, cx),
                None => Err(say!("PDF にするページが閉じられました").to_owned()),
            };
            match started {
                Ok(()) => {
                    self.pdf_running.insert(job.id);
                    self.park_awake(job.id);
                }
                Err(e) => self.pdf_failed(job.id, job.target, &job.path, job.counting, e, cx),
            }
        }
    }

    fn printing_pages(&self) -> std::collections::HashSet<u64> {
        self.pdf_running
            .iter()
            .copied()
            .chain(self.pdf_jobs.iter().map(|job| job.id))
            .collect()
    }

    fn awake_pages(&self) -> std::collections::HashSet<u64> {
        let mut awake = self.printing_pages();
        awake.extend(self.tooling.keys());
        awake
    }

    fn keep_awake(&mut self, id: u64) {
        *self.tooling.entry(id).or_default() += 1;
        self.park_awake(id);
    }

    fn let_sleep(&mut self, id: u64) {
        if let Some(held) = self.tooling.get_mut(&id) {
            *held -= 1;
            if *held == 0 {
                self.tooling.remove(&id);
            }
        }
        self.park_awake(id);
    }

    fn park_awake(&mut self, id: u64) {
        let awake = self.awake_pages().contains(&id);
        let Some(page) = self.page_mut(id).filter(|p| !p.shown && p.parked != awake) else {
            return;
        };
        let Some(engine) = page.engine.clone() else {
            return;
        };
        let hidden = if awake {
            engine.park()
        } else {
            engine.show(false)
        };
        match hidden {
            Ok(()) => page.parked = awake,
            Err(e) => self.error = Some(say!("ページを切り替えられませんでした: {e}", e).into()),
        }
    }

    fn pdf_failed(
        &mut self,
        id: u64,
        target: PdfFor,
        path: &std::path::Path,
        counting: bool,
        e: String,
        cx: &mut Context<Self>,
    ) {
        match target {
            PdfFor::Download(item) => {
                if counting {
                    crate::print_setup::discard(path);
                }
                crate::downloads::shared(cx).update(cx, |d, cx| d.pdf_done(item, Err(e), cx));
            }
            PdfFor::Preview(gen) => {
                crate::print_setup::discard(path);
                let downloads = crate::downloads::shared(cx);
                for (item, _) in self
                    .saves_after_preview
                    .remove(&(id, gen))
                    .unwrap_or_default()
                {
                    let e = e.clone();
                    downloads.update(cx, |d, cx| d.pdf_done(item, Err(e), cx));
                }
                if let Some(preview) = self.previews.get_mut(&id).filter(|p| p.gen == gen) {
                    preview.making = false;
                    preview.pages.clear();
                    preview.error = Some(e);
                    cx.notify();
                }
            }
        }
    }

    fn pdf_pass(
        &self,
        engine: &Rc<dyn Engine>,
        job: &PdfJob,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let events = self.page_events.clone();
        let (id, target, counting) = (job.id, job.target, job.counting);
        let (saved, kept) = (job.path.clone(), Box::new(job.setup.clone()));
        let (tell, told) = async_channel::bounded(1);
        let late = tell.clone();
        let done: PdfDone = Box::new(move |result| {
            let _ = tell.try_send(result);
        });
        let mut pass = job.setup.clone();
        if counting {
            pass.per_sheet = 1;
        }
        engine.save_pdf(&job.path, &pass, job.pages.as_deref(), done)?;
        let limit = cx.background_executor().timer(PDF_WAIT);
        let unfinished = say!("PDF の作成が終わりませんでした").to_owned();
        cx.background_executor()
            .spawn(async move {
                limit.await;
                let _ = late.try_send(Err(unfinished));
            })
            .detach();
        cx.background_executor()
            .spawn(async move {
                let Ok(result) = told.recv().await else {
                    return;
                };
                let _ = events.try_send((
                    id,
                    Event::PdfSaved {
                        target,
                        result,
                        path: saved,
                        setup: kept,
                        counting,
                    },
                ));
            })
            .detach();
        Ok(())
    }

    fn pdf_saved(&mut self, job: PdfJob, result: Result<(), String>, cx: &mut Context<Self>) {
        let PdfJob {
            id,
            target,
            path,
            setup,
            counting,
            ..
        } = job;
        if let PdfFor::Preview(gen) = target {
            if !self.preview_current(id, gen) && !self.saves_after_preview.contains_key(&(id, gen))
            {
                crate::print_setup::discard(&path);
                return;
            }
        }
        if let Err(e) = result {
            self.pdf_failed(id, target, &path, counting, e, cx);
            return;
        }
        if counting {
            let counted = {
                let (path, setup) = (path.clone(), setup.clone());
                cx.background_spawn(async move {
                    let count = crate::print_setup::page_count(&path);
                    crate::print_setup::discard(&path);
                    setup.selected(count?)
                })
            };
            cx.spawn(async move |this, cx| {
                let pages = counted.await;
                let _ = this.update(cx, |this, cx| match pages {
                    Ok(pages) => this.queue_pdf(
                        PdfJob {
                            id,
                            target,
                            path,
                            setup,
                            counting: false,
                            pages: Some(pages),
                        },
                        cx,
                    ),
                    Err(e) => this.pdf_failed(id, target, &path, false, e, cx),
                });
            })
            .detach();
            return;
        }
        let select = !setup.every_page() && setup.per_sheet() == 1;
        match target {
            PdfFor::Download(item) => {
                let downloads = crate::downloads::shared(cx);
                let finished = cx.background_spawn(async move {
                    crate::print_setup::finish(&path, &setup, select)
                });
                cx.spawn(async move |_, cx| {
                    let result = finished.await;
                    downloads.update(cx, |d, cx| d.pdf_done(item, result, cx));
                })
                .detach();
            }
            PdfFor::Preview(gen) => {
                let show = self.preview_current(id, gen);
                let made = cx.background_spawn(async move {
                    let finished = crate::print_setup::finish(&path, &setup, select);
                    let pages = show.then(|| {
                        finished
                            .clone()
                            .and_then(|()| crate::print_preview::render(&path))
                    });
                    (finished, pages, path)
                });
                cx.spawn(async move |this, cx| {
                    let (finished, pages, path) = made.await;
                    let _ = this.update(cx, |this, cx| {
                        this.preview_made(id, gen, path, finished, pages, cx)
                    });
                })
                .detach();
            }
        }
    }

    fn preview_made(
        &mut self,
        id: u64,
        gen: u64,
        path: PathBuf,
        finished: Result<(), String>,
        pages: Option<Result<Vec<Arc<RenderImage>>, String>>,
        cx: &mut Context<Self>,
    ) {
        let saves = self
            .saves_after_preview
            .remove(&(id, gen))
            .unwrap_or_default();
        let preview = self
            .previews
            .get_mut(&id)
            .filter(|p| p.gen == gen && p.made.is_none());
        let keep = match (preview, pages) {
            (Some(preview), Some(pages)) => {
                preview.making = false;
                match pages {
                    Ok(pages) => {
                        preview.pages = pages;
                        preview.error = None;
                        preview.made = Some(path.clone());
                        true
                    }
                    Err(e) => {
                        preview.pages.clear();
                        preview.error = Some(e);
                        false
                    }
                }
            }
            _ => false,
        };
        cx.notify();
        if saves.is_empty() {
            if !keep {
                crate::print_setup::discard(&path);
            }
            return;
        }
        let downloads = crate::downloads::shared(cx);
        let copied = cx.background_spawn(async move {
            let copied: Vec<(u64, Result<(), String>)> = saves
                .into_iter()
                .map(|(item, to)| (item, finished.clone().and_then(|()| copy_pdf(&path, &to))))
                .collect();
            if !keep {
                crate::print_setup::discard(&path);
            }
            copied
        });
        cx.spawn(async move |_, cx| {
            for (item, result) in copied.await {
                downloads.update(cx, |d, cx| d.pdf_done(item, result, cx));
            }
        })
        .detach();
    }

    fn cover_area(&mut self, bounds: Bounds<Pixels>, window: &Window) {
        let here = window.window_handle().window_id();
        let frame = *self.frames.entry(here).or_default();
        self.covering.retain(|(w, f, _)| *w != here || *f == frame);
        self.covering.push((here, frame, bounds));
    }

    fn lay_over_area(&mut self, left: Pixels, by: EntityId, window: &Window) {
        let here = window.window_handle().window_id();
        let frame = *self.frames.entry(here).or_default();
        self.laid_over
            .retain(|(w, f, _, _)| *w != here || *f == frame);
        self.laid_over.push((here, frame, left, by));
    }

    fn cover_page(&mut self, id: u64, window: &Window) {
        let here = window.window_handle().window_id();
        let frame = *self.frames.entry(here).or_default();
        if let Some(page) = self.page_mut(id) {
            page.covered = Some((here, frame));
        }
    }

    pub(crate) fn remove_page(&mut self, id: u64, cx: &mut Context<Self>) -> bool {
        let Some(at) = self.pages.iter().position(|page| page.id == id) else {
            return false;
        };
        let page = self.pages.remove(at);
        if let Some(token) = page.opened {
            forget_opened(token);
        }
        self.pdf_running.remove(&id);
        if let Some(made) = self.previews.remove(&id).and_then(|p| p.made) {
            crate::print_setup::discard(&made);
        }
        let (waiting, rest) = std::mem::take(&mut self.pdf_jobs)
            .into_iter()
            .partition::<Vec<_>, _>(|job| job.id == id);
        self.pdf_jobs = rest.into();
        for job in waiting {
            self.pdf_failed(
                job.id,
                job.target,
                &job.path,
                job.counting,
                say!("PDF にするページが閉じられました").to_owned(),
                cx,
            );
        }
        if opens_inside(&page.url) {
            self.closed_pages.push((page.url, page.task));
        }
        self.save_pages(cx);
        true
    }

    pub(crate) fn save_pages(&mut self, cx: &mut Context<Self>) {
        if self.remote {
            return;
        }
        let urls: Vec<std::borrow::Cow<str>> = self
            .pages
            .iter()
            .filter(|p| !p.popup && p.url != BLANK && opens_inside(&p.url))
            .map(|p| crate::artifact::shown_url(&p.url))
            .collect();
        let value = (!urls.is_empty()).then(|| json!(urls).to_string());
        let any_saved = value.is_some();
        let tasks: Vec<Option<&str>> = self
            .pages
            .iter()
            .filter(|p| !p.popup && p.url != BLANK && opens_inside(&p.url))
            .map(|p| p.task.as_deref())
            .collect();
        let tasks = tasks
            .iter()
            .any(Option::is_some)
            .then(|| json!(tasks).to_string());
        let icons: Vec<Option<&str>> = self
            .pages
            .iter()
            .filter(|p| !p.popup && p.url != BLANK && opens_inside(&p.url))
            .map(Page::icon_url)
            .collect();
        let icons = icons
            .iter()
            .any(Option::is_some)
            .then(|| json!(icons).to_string());
        if value != self.saved_pages {
            let saved = self.db.update(cx, |db, _| {
                db.store.set_setting(TABS_SETTING, value.as_deref())
            });
            match saved {
                Ok(()) => self.saved_pages = value,
                Err(e) => self.fail(say!("ブラウザのタブを保存できませんでした: {e}", e), cx),
            }
        }
        if tasks != self.saved_page_tasks {
            let saved = self.db.update(cx, |db, _| {
                db.store.set_setting(TAB_TASKS_SETTING, tasks.as_deref())
            });
            match saved {
                Ok(()) => self.saved_page_tasks = tasks,
                Err(e) => self.fail(say!("ブラウザのタブを保存できませんでした: {e}", e), cx),
            }
        }
        if icons != self.saved_page_icons {
            let saved = self.db.update(cx, |db, _| {
                db.store.set_setting(TAB_ICONS_SETTING, icons.as_deref())
            });
            match saved {
                Ok(()) => self.saved_page_icons = icons,
                Err(e) => self.fail(
                    say!("ブラウザのタブのアイコンを保存できませんでした: {e}", e),
                    cx,
                ),
            }
        }
        let (groups, group_ids) = self.saved_groups_text();
        let ids = any_saved.then(|| {
            json!(SavedIds {
                tabs: self
                    .pages
                    .iter()
                    .filter(|p| !p.popup && p.url != BLANK && opens_inside(&p.url))
                    .map(|p| p.id)
                    .collect(),
                groups: group_ids,
            })
            .to_string()
        });
        if ids != self.saved_page_ids {
            let saved = self.db.update(cx, |db, _| {
                db.store.set_setting(TAB_IDS_SETTING, ids.as_deref())
            });
            match saved {
                Ok(()) => self.saved_page_ids = ids,
                Err(e) => self.fail(say!("ブラウザのタブを保存できませんでした: {e}", e), cx),
            }
        }
        if groups != self.saved_page_groups {
            let saved = self.db.update(cx, |db, _| {
                db.store.set_setting(TAB_GROUPS_SETTING, groups.as_deref())
            });
            match saved {
                Ok(()) => self.saved_page_groups = groups,
                Err(e) => self.fail(
                    say!("ブラウザのタブグループを保存できませんでした: {e}", e),
                    cx,
                ),
            }
        }
    }

    fn saved_groups_text(&self) -> (Option<String>, Vec<u64>) {
        let mut groups: Vec<SavedGroup> = Vec::new();
        let mut of: Vec<Option<usize>> = Vec::new();
        for page in self
            .pages
            .iter()
            .filter(|p| !p.popup && p.url != BLANK && opens_inside(&p.url))
        {
            let at = self.group_of(page.id).map(|group| {
                match groups.iter().position(|saved| saved.id == group.id) {
                    Some(at) => at,
                    None => {
                        groups.push(SavedGroup {
                            id: group.id,
                            name: group.name.clone(),
                            color: group.color.clone(),
                            collapsed: group.collapsed,
                        });
                        groups.len() - 1
                    }
                }
            });
            of.push(at);
        }
        let ids = groups.iter().map(|group| group.id).collect();
        let text = (!groups.is_empty()).then(|| json!({"groups": groups, "of": of}).to_string());
        (text, ids)
    }

    fn restore_groups(&mut self, ids: &[u64], kept: &[u64], cx: &mut Context<Self>) {
        let saved = match self.db.read(cx).store.setting(TAB_GROUPS_SETTING) {
            Ok(saved) => saved,
            Err(e) => {
                self.fail(say!("ブラウザのタブグループを読めませんでした: {e}", e), cx);
                return;
            }
        };
        let Some(text) = saved else {
            return;
        };
        let saved: SavedGroups = match serde_json::from_str(&text) {
            Ok(saved) => saved,
            Err(e) => {
                self.fail(say!("ブラウザのタブグループを読めませんでした: {e}", e), cx);
                return;
            }
        };
        if saved.of.len() != ids.len() {
            self.fail(
                say!("ブラウザのタブグループが、タブの数と合わないので読めませんでした").to_owned(),
                cx,
            );
            return;
        }
        for (at, group) in saved.groups.into_iter().enumerate() {
            let tabs: Vec<u64> = ids
                .iter()
                .zip(&saved.of)
                .filter(|(_, of)| **of == Some(at))
                .map(|(id, _)| *id)
                .collect();
            if tabs.is_empty() {
                continue;
            }
            let id = match kept.get(at) {
                Some(id) => *id,
                None => self.take_id(cx),
            };
            self.next = self.next.max(id + 1);
            self.groups.push(crate::term::groups::TabGroup {
                id,
                name: group.name,
                color: group.color,
                collapsed: group.collapsed,
                tabs,
            });
        }
        self.saved_page_groups = Some(text);
    }

    pub(crate) fn refresh_artifacts(&mut self, cx: &mut Context<Self>) {
        let remote = self.remote;
        if !self
            .pages
            .iter()
            .any(|p| (!remote || p.preview) && crate::artifact::is_page(&p.url))
        {
            return;
        }
        if !remote {
            self.reload_net(cx);
        }
        let mut failed = None;
        {
            let store = &self.db.read(cx).store;
            for page in self.pages.iter_mut().filter(|p| !remote || p.preview) {
                let Some(id) = crate::artifact::id_in(&page.url) else {
                    page.artifact_at = None;
                    continue;
                };
                let now = match store.artifact_stamp(&id) {
                    Ok(stamp) => (id, stamp),
                    Err(e) => {
                        failed = Some(say!("アーティファクトを読めませんでした: {e}", e));
                        continue;
                    }
                };
                let before = page.artifact_at.replace(now.clone());
                if before.is_some_and(|before| before != now)
                    && !crate::artifact::editing(&page.url)
                {
                    if let Some(engine) = page.engine.clone() {
                        page.forget_shot();
                        if let Err(e) = engine.reload() {
                            failed = Some(say!("アーティファクトを読み直せませんでした: {e}", e));
                        }
                    }
                }
            }
        }
        if let Some(text) = failed {
            self.fail(text, cx);
        }
    }

    pub(crate) fn restore_pages(&mut self, cx: &mut Context<Self>) {
        let saved: Option<String> = match self.db.read(cx).store.setting(TABS_SETTING) {
            Ok(saved) => saved,
            Err(e) => {
                self.fail(say!("ブラウザのタブを読めませんでした: {e}", e), cx);
                return;
            }
        };
        let Some(saved) = saved else {
            return;
        };
        let urls: Vec<String> = match serde_json::from_str(&saved) {
            Ok(urls) => urls,
            Err(e) => {
                self.fail(say!("ブラウザのタブを読めませんでした: {e}", e), cx);
                return;
            }
        };
        let saved_tasks = match self.db.read(cx).store.setting(TAB_TASKS_SETTING) {
            Ok(saved) => saved,
            Err(e) => {
                self.fail(say!("ブラウザのタブのタスクを読めませんでした: {e}", e), cx);
                None
            }
        };
        let tasks: Vec<Option<String>> = match saved_tasks.as_deref() {
            Some(text) => match serde_json::from_str(text) {
                Ok(tasks) => tasks,
                Err(e) => {
                    self.fail(say!("ブラウザのタブのタスクを読めませんでした: {e}", e), cx);
                    Vec::new()
                }
            },
            None => Vec::new(),
        };
        let tasks = if tasks.len() == urls.len() {
            tasks
        } else {
            if !tasks.is_empty() {
                self.fail(
                    say!("ブラウザのタブのタスクが、タブの数と合わないので読めませんでした")
                        .to_owned(),
                    cx,
                );
            }
            vec![None; urls.len()]
        };
        let saved_icons = match self.db.read(cx).store.setting(TAB_ICONS_SETTING) {
            Ok(saved) => saved,
            Err(e) => {
                self.fail(
                    say!("ブラウザのタブのアイコンを読めませんでした: {e}", e),
                    cx,
                );
                None
            }
        };
        let icons: Vec<Option<String>> = match saved_icons.as_deref() {
            Some(text) => match serde_json::from_str(text) {
                Ok(icons) => icons,
                Err(e) => {
                    self.fail(
                        say!("ブラウザのタブのアイコンを読めませんでした: {e}", e),
                        cx,
                    );
                    Vec::new()
                }
            },
            None => Vec::new(),
        };
        let icons = if icons.len() == urls.len() {
            icons
        } else {
            vec![None; urls.len()]
        };
        let saved_ids = match self.db.read(cx).store.setting(TAB_IDS_SETTING) {
            Ok(saved) => saved,
            Err(e) => {
                self.fail(say!("ブラウザのタブを読めませんでした: {e}", e), cx);
                None
            }
        };
        let kept: SavedIds = match saved_ids.as_deref().map(serde_json::from_str) {
            Some(Ok(kept)) => kept,
            Some(Err(e)) => {
                self.fail(say!("ブラウザのタブを読めませんでした: {e}", e), cx);
                SavedIds::default()
            }
            None => SavedIds::default(),
        };
        let kept_tabs: Vec<Option<u64>> = if kept.tabs.len() == urls.len() {
            kept.tabs.iter().copied().map(Some).collect()
        } else {
            vec![None; urls.len()]
        };
        let used = kept.tabs.iter().chain(&kept.groups).max();
        self.next = self.next.max(used.map_or(1, |id| id + 1));
        let mut ids = Vec::with_capacity(urls.len());
        for (((url, task), icon), id) in urls.into_iter().zip(tasks).zip(icons).zip(kept_tabs) {
            if !opens_inside(&url) {
                continue;
            }
            let id = match id {
                Some(id) => id,
                None => self.take_id(cx),
            };
            let mut page = Page::new(id, url);
            page.task = task;
            page.set_icon(icon);
            self.pages.push(page);
            ids.push(id);
        }
        self.saved_pages = Some(saved);
        self.saved_page_tasks = saved_tasks;
        self.saved_page_icons = saved_icons;
        self.saved_page_ids = saved_ids;
        self.restore_groups(&ids, &kept.groups, cx);
    }

    pub(crate) fn on_page_event(&mut self, id: u64, event: Event, cx: &mut Context<Self>) {
        if let Event::Opened { url, popup, page } = event {
            self.page_opened(id, url, popup, page, cx);
            return;
        }
        if self.remote && !self.is_preview(id) {
            if let Some(note) = remote::Note::of(&event) {
                let engine = self.page(id).and_then(|p| p.engine.clone());
                let url = engine.as_ref().and_then(|e| e.url());
                let history = engine.map_or((false, false), |e| e.history());
                self.ask_owner(cx, || term::mirror::Cmd::PageNote {
                    page: id,
                    note,
                    url,
                    history,
                });
            }
            if !matches!(
                event,
                Event::Focused
                    | Event::Pointer(_)
                    | Event::Snapshot { .. }
                    | Event::Zoom(_)
                    | Event::Lock
                    | Event::Translate
                    | Event::BotTranslate
                    | Event::EditPage
                    | Event::Key(_)
                    | Event::PdfSaved { .. }
            ) {
                return;
            }
        }
        if self
            .page(id)
            .is_some_and(|p| p.reader.is_some() && !p.preview)
            && !matches!(event, Event::Load { .. } | Event::Download(_))
        {
            return;
        }
        if event == Event::WindowHint(WindowHint::User) {
            self.bot_runs.remove(&id);
        }
        if event == Event::Focused {
            self.new_windows.page_pressed(id);
        }
        match event {
            Event::NewTab(url) => {
                let opens = self.new_windows.asked(id, &url, Instant::now());
                if opens == Opens::Window && !self.bot_runs_on(id, cx) {
                    self.open_popup(id, url, cx);
                    return;
                }
                let echo = opens == Opens::Nothing;
                let behind = self.bot_runs_on(id, cx);
                let from_file = self.page(id).is_some_and(|p| is_file(&p.url));
                let from_artifact = self
                    .page(id)
                    .is_some_and(|p| crate::artifact::is_page(&p.url));
                if from_artifact && !is_web(&url) {
                    return;
                }
                if !echo && (!is_file(&url) || from_file) {
                    if behind {
                        self.open_page_behind(&url, cx);
                    } else {
                        self.open_page(&url, cx);
                    }
                }
                return;
            }
            Event::FollowLink(url) => {
                if is_web(&url) {
                    self.navigate(id, &url, cx);
                }
                return;
            }
            Event::LinkTab(url) => {
                let url = url.or_else(|| self.new_windows.menu_link(id));
                if let Some(url) = url.filter(|url| is_web(url)) {
                    let task = self.page(id).and_then(|p| p.task.clone());
                    self.open_new_tab_for(&url, task.as_deref(), cx);
                }
                return;
            }
            Event::Closed => {
                if self.page(id).is_some() {
                    self.end(id, cx);
                }
                return;
            }
            Event::Popup(url) => {
                if is_web(&url) {
                    self.new_windows.opened_popup(&url, Instant::now());
                    if self.bot_runs_on(id, cx) {
                        self.open_page_behind(&url, cx);
                    } else {
                        self.open_popup(id, url, cx);
                    }
                }
                return;
            }
            Event::WindowHint(hint) => {
                self.new_windows.hint(id, hint, Instant::now());
                return;
            }
            Event::External(url) => {
                cx.open_url(&url);
                return;
            }
            Event::Zoom(step) => {
                self.zoom_page(id, step, cx);
                return;
            }
            Event::Lock => {
                cx.defer(crate::lock_now_or_settings);
                return;
            }
            Event::Translate => {
                self.translate_page(id, cx);
                return;
            }
            Event::BotTranslate => {
                self.bot_translate(id, cx);
                return;
            }
            Event::EditPage => {
                self.edit_page(id, cx);
                return;
            }
            Event::Key(key) => {
                self.page_key(id, &key, cx);
                return;
            }
            Event::Data { from, asked } => {
                self.answer_data(id, &from, &asked, cx);
                return;
            }
            Event::Found { turn, found } => {
                if let Some(page) = self.page_mut(id).filter(|p| p.find_turn == turn) {
                    page.find_missing = !found;
                    cx.notify();
                }
                return;
            }
            Event::Download(note) => {
                crate::downloads::shared(cx).update(cx, |d, cx| d.on_note(note, cx));
                return;
            }
            Event::PdfSaved {
                target,
                result,
                path,
                setup,
                counting,
            } => {
                self.pdf_running.remove(&id);
                let job = PdfJob {
                    id,
                    target,
                    path,
                    setup: *setup,
                    counting,
                    pages: None,
                };
                self.pdf_saved(job, result, cx);
                self.next_pdf(cx);
                self.park_awake(id);
                return;
            }
            _ => {}
        }
        let events = self.page_events.clone();
        let Some(page) = self.page_mut(id) else {
            return;
        };
        let failed = match event {
            Event::Pointer(true) => {
                page.forget_shot();
                return;
            }
            Event::Pointer(false) => page.shoot(&events).err(),
            Event::Snapshot { gen, image } => {
                if gen != page.shot_gen {
                    return;
                }
                page.shooting = None;
                match image {
                    Ok(image) => {
                        page.shot = Some(image);
                        None
                    }
                    Err(e) => {
                        page.shot_failed = true;
                        Some(e)
                    }
                }
            }
            event => {
                self.on_page_change(id, event, cx);
                return;
            }
        };
        if let Some(e) = failed {
            self.fail(
                say!("メニューの後ろに出すページの画像を作れませんでした: {e}", e),
                cx,
            );
        }
        cx.notify();
    }

    fn on_page_change(&mut self, id: u64, event: Event, cx: &mut Context<Self>) {
        let started = matches!(event, Event::Load { done: false, .. });
        let mut untitled = false;
        let mut icon = None;
        let Some(page) = self.page_mut(id) else {
            return;
        };
        match event {
            Event::Load { done, url } => {
                if !done {
                    page.translate_turn += 1;
                    page.translated = false;
                    let _ = page.engine.as_ref().map(|e| e.mark_translated(false));
                }
                page.forget_shot();
                page.loading = !done;
                let again = page.title.is_some()
                    && crate::artifact::id_in(&page.url).is_some()
                    && (url.is_empty()
                        || crate::artifact::id_in(&url) == crate::artifact::id_in(&page.url));
                page.rereading = !done && again;
                untitled = done && page.untitled;
                if !url.is_empty() {
                    page.url = url;
                    let shown = crate::artifact::id_in(&page.url)
                        .filter(|_| crate::artifact::editing(&page.url));
                    page.draft.take_if(|(of, _)| Some(&*of) != shown.as_ref());
                }
            }
            Event::Title(title) => {
                let title = title.trim();
                page.untitled = title.is_empty()
                    && page.title.is_some()
                    && crate::artifact::id_in(&page.url).is_some();
                if !page.untitled {
                    page.title = (!title.is_empty()).then(|| title.to_owned().into());
                }
            }
            Event::Icon(url) => icon = Some(url),
            Event::Focused => {
                page.focused = true;
                page.forget_shot();
            }
            Event::Moved => {}
            Event::NewTab(_)
            | Event::FollowLink(_)
            | Event::LinkTab(_)
            | Event::Opened { .. }
            | Event::Closed
            | Event::Popup(_)
            | Event::WindowHint(_)
            | Event::External(_)
            | Event::Zoom(_)
            | Event::Lock
            | Event::Translate
            | Event::BotTranslate
            | Event::EditPage
            | Event::Key(_)
            | Event::Data { .. }
            | Event::Found { .. }
            | Event::Download(_)
            | Event::PdfSaved { .. }
            | Event::Pointer(_)
            | Event::Snapshot { .. } => {}
        }
        if let Some(engine) = page.engine.clone() {
            if let Some(url) = engine.url().filter(|url| !url.is_empty()) {
                page.url = url;
            }
            (page.can_back, page.can_forward) = engine.history();
        }
        if let Some(url) = icon {
            page.set_icon(Some(url));
            if let Some(url) = page.icon_url().map(str::to_owned) {
                self.favicon_again(&url);
            }
        }
        let Some(page) = self.page_mut(id) else {
            return;
        };
        let shown = crate::artifact::id_in(&page.url);
        let known = page.artifact_at.as_ref().map(|(id, _)| id);
        if shown.is_none() {
            page.artifact_at = None;
        } else if started || shown.as_ref() != known {
            self.stamp_artifact(id, cx);
        }
        if untitled {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(TITLE_WAIT).await;
                let _ = this.update(cx, |this, cx| {
                    let waited = this.page_mut(id).filter(|p| p.untitled && !p.loading);
                    if let Some(page) = waited {
                        page.untitled = false;
                        page.title = None;
                        this.save_pages(cx);
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        self.save_pages(cx);
        cx.notify();
    }

    fn stamp_artifact(&mut self, id: u64, cx: &mut Context<Self>) {
        if self.remote {
            return;
        }
        let Some(shown) = self
            .page_mut(id)
            .and_then(|page| crate::artifact::id_in(&page.url))
        else {
            return;
        };
        match self.db.read(cx).store.artifact_stamp(&shown) {
            Ok(stamp) => {
                if let Some(page) = self.page_mut(id) {
                    page.artifact_at = Some((shown, stamp));
                }
            }
            Err(e) => self.fail(say!("アーティファクトを読めませんでした: {e}", e), cx),
        }
    }

    fn place_page(
        &mut self,
        id: u64,
        by: EntityId,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let here = window.window_handle().window_id();
        let frame = *self.frames.entry(here).or_default();
        let Some(page) = self.page_mut(id) else {
            return;
        };
        page.painted = Some((here, frame));
        page.drawn_by = Some(by);
        if page.engine.is_some() && page.window != Some(here) {
            if let Some(engine) = page.engine.take() {
                if page.shown {
                    let _ = engine.show(false);
                }
            }
            page.shown = false;
            page.parked = false;
            page.window = None;
            page.forget_shot();
        }
        match page.engine.clone() {
            Some(engine) => {
                if page.bounds != Some(bounds) {
                    page.bounds = Some(bounds);
                    page.forget_shot();
                    let placed = match page.parked {
                        true => Ok(()),
                        false => engine.place(left_of(bounds, page.cut)),
                    };
                    if let Err(e) = placed {
                        page.error = Some(say!("ページを置けませんでした: {e}", e).into());
                    }
                }
            }
            None if !page.creating && page.error.is_none() => {
                page.creating = true;
                page.bounds = Some(bounds);
                let terms = term::shared(cx);
                window.defer(cx, move |window, cx| {
                    terms.update(cx, |terms, cx| terms.create_engine(id, window, cx));
                });
            }
            None => {}
        }
    }

    fn round_page(&mut self, id: u64, corners: Corners<Pixels>, window: &Window) {
        let here = window.window_handle().window_id();
        let Some(page) = self.page_mut(id) else {
            return;
        };
        if page.window != Some(here) || page.rounded.as_ref() == Some(&corners) {
            return;
        }
        let Some(engine) = page.engine.clone() else {
            return;
        };
        page.rounded = Some(corners);
        if let Err(e) = engine.round(corners) {
            page.error = Some(say!("ページの角を丸められませんでした: {e}", e).into());
        }
    }

    fn open_popup(&mut self, id: u64, url: String, cx: &mut Context<Self>) {
        let from = self.page(id).and_then(|p| p.window);
        cx.defer(move |cx| crate::browser_popup::open(&url, from, None, cx));
    }

    fn page_opened(
        &mut self,
        id: u64,
        url: String,
        popup: bool,
        page: Result<u64, String>,
        cx: &mut Context<Self>,
    ) {
        let token = match page {
            Ok(token) => token,
            Err(e) => {
                self.fail(
                    say!(
                        "{url} を開いたページとつないで開けませんでした: {e}",
                        url,
                        e
                    ),
                    cx,
                );
                let fallback = match popup && is_web(&url) {
                    true => Event::Popup(url),
                    false => Event::NewTab(url),
                };
                self.on_page_event(id, fallback, cx);
                return;
            }
        };
        if self.page(id).is_none_or(|p| p.reader.is_some()) {
            forget_opened(token);
            return;
        }
        if self.ask_owner(cx, || term::mirror::Cmd::Opened {
            from: id,
            url: url.clone(),
            popup,
            token,
        }) {
            return;
        }
        self.open_opened(id, url, popup, token, None, cx);
    }

    pub(crate) fn open_opened(
        &mut self,
        id: u64,
        url: String,
        popup: bool,
        token: u64,
        child: Option<u64>,
        cx: &mut Context<Self>,
    ) {
        let forget = |cx: &mut Context<Self>| match child {
            Some(child) => term::mirror::forget_opened_in(child, token, cx),
            None => forget_opened(token),
        };
        let Some(from) = self.page(id).filter(|p| p.reader.is_none()) else {
            forget(cx);
            return;
        };
        let from_window = from.window;
        let from_file = is_file(&from.url);
        let from_artifact = crate::artifact::is_page(&from.url);
        let opens = match self.new_windows.asked(id, &url, Instant::now()) {
            Opens::Tab if popup => Opens::Window,
            opens => opens,
        };
        let allowed = !(from_artifact && !is_web(&url)) && (!is_file(&url) || from_file);
        let behind = self.bot_runs_on(id, cx);
        let opens = match opens {
            Opens::Window if behind => Opens::Tab,
            opens => opens,
        };
        match opens {
            Opens::Nothing => forget(cx),
            _ if !allowed || !self.db.read(cx).unlocked => forget(cx),
            Opens::Window if child.is_some() => {
                if let Some(popup) = self.open_popup_page(&url, cx) {
                    if let Some(page) = self.page_mut(popup) {
                        page.opened = Some(token);
                    }
                }
            }
            Opens::Window => {
                cx.defer(move |cx| crate::browser_popup::open(&url, from_window, Some(token), cx));
            }
            Opens::Tab => self.open_opened_tab(&url, token, child, !behind, cx),
        }
    }

    fn open_opened_tab(
        &mut self,
        url: &str,
        token: u64,
        child: Option<u64>,
        front: bool,
        cx: &mut Context<Self>,
    ) {
        let id = self.take_id(cx);
        let mut page = Page::new(id, normalize(url));
        page.opened = Some(token);
        page.host = child;
        page.host_shown = front && child.is_some();
        self.pages.push(page);
        if front {
            self.active = Some(id);
            self.focus_wanted = false;
            self.focus_bar = false;
        } else if child.is_none() {
            cx.defer(move |cx| warm_page(id, cx));
        }
        self.save_pages(cx);
        cx.notify();
    }

    fn warm(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let size = self
            .pages
            .iter()
            .filter(|p| p.reader.is_none() && !p.popup)
            .find_map(|p| p.bounds.map(|b| b.size))
            .unwrap_or(gpui_kit::size(gpui_kit::px(1280.), gpui_kit::px(900.)));
        let Some(page) = self.page_mut(id) else {
            return;
        };
        if page.engine.is_some() || page.creating || page.error.is_some() {
            return;
        }
        if self.building {
            self.cold.push(id);
            return;
        }
        let Some(page) = self.page_mut(id) else {
            return;
        };
        page.creating = true;
        page.bounds.get_or_insert(Bounds {
            origin: Point::default(),
            size,
        });
        self.create_engine(id, window, cx);
    }

    fn create_engine(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let events = self.page_events.clone();
        let building = self.building;
        let owner = !self.remote;
        let Some(page) = self.page_mut(id) else {
            return;
        };
        if page.engine.is_some() || building {
            page.creating = false;
            return;
        }
        if owner && !page.host_shown {
            page.host = None;
            page.seen = None;
        }
        if let Some(engine) = page.opened.and_then(|token| adopt_opened(token, id)) {
            let behind = page.held.is_some_and(|(_, shown)| !shown);
            let bounds = page.bounds.unwrap_or_default();
            let made = engine
                .move_into(window)
                .and_then(|()| engine.place(bounds))
                .map(|()| engine);
            self.engine_made(id, window.window_handle().window_id(), Some(made), cx);
            if behind {
                self.ask_owner(cx, || term::mirror::Cmd::HostShown {
                    page: id,
                    shown: false,
                });
            }
            window.refresh();
            return;
        }
        let setup = Setup {
            id,
            url: page.url.clone(),
            bounds: page.bounds.unwrap_or_default(),
            events,
        };
        let ready = match cx.try_global::<Factory>() {
            Some(factory) => {
                let make = factory.0.clone();
                make(window, setup)
            }
            None => Err(say!("このアプリではブラウザを使えません").to_owned()),
        };
        let build = match ready {
            Ok(build) => build,
            Err(e) => {
                self.engine_made(id, window.window_handle().window_id(), Some(Err(e)), cx);
                window.refresh();
                return;
            }
        };
        self.building = true;
        let here = window.window_handle();
        cx.spawn(async move |this, cx| {
            let open = here.update(cx, |_, _, _| ()).is_ok();
            let made = open.then(build);
            let _ = this.update(cx, |this, cx| {
                this.engine_made(id, here.window_id(), made, cx);
            });
            let _ = here.update(cx, |_, window, _| window.refresh());
        })
        .detach();
    }

    fn engine_made(
        &mut self,
        id: u64,
        window: WindowId,
        made: Option<Result<Rc<dyn Engine>, String>>,
        cx: &mut Context<Self>,
    ) {
        self.building = false;
        for cold in std::mem::take(&mut self.cold) {
            cx.defer(move |cx| warm_here(cold, cx));
        }
        cx.notify();
        let Some(page) = self.page_mut(id) else {
            return;
        };
        page.creating = false;
        let go = page.go_after.take();
        match made {
            None => {}
            Some(Ok(engine)) => {
                if !is_actual_size(page.zoom) {
                    if let Err(e) = engine.zoom(page.zoom) {
                        page.error =
                            Some(say!("ページの拡大率を変更できませんでした: {e}", e).into());
                    }
                }
                page.window = Some(window);
                page.cut = None;
                page.shown = false;
                page.parked = false;
                page.loading = page.url != BLANK;
                page.error = None;
                let failed = go.and_then(|url| {
                    page.url.clone_from(&url);
                    page.loading = true;
                    engine.load(&url).err().map(|e| (url, e))
                });
                page.engine = Some(engine);
                cx.defer(crate::extensions::check);
                page.rounded = None;
                page.wanted = true;
                page.host_gen += 1;
                let gen = page.host_gen;
                self.park_awake(id);
                self.pump(cx);
                self.ask_owner(cx, || term::mirror::Cmd::Hosted { page: id, gen });
                if let Some((url, error)) = failed {
                    self.fail(say!("{url} を開けませんでした: {error}", url, error), cx);
                }
            }
            Some(Err(e)) => {
                page.error = Some(e.clone().into());
                self.ask_owner(cx, || term::mirror::Cmd::PageError { page: id, error: e });
            }
        }
    }

    fn pump(&mut self, cx: &mut Context<Self>) {
        if self.pumping || !cfg!(target_os = "linux") {
            return;
        }
        self.pumping = true;
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(12))
                .await;
            crate::webview::pump();
            let more = this
                .update(cx, |this, _| {
                    let more = this.pages.iter().any(|p| p.engine.is_some());
                    this.pumping = more;
                    more
                })
                .unwrap_or(false);
            if !more {
                break;
            }
        })
        .detach();
    }

    fn end_frame(&mut self, covered: bool, reused: bool, window: &mut Window, cx: &mut App) {
        let here = window.window_handle().window_id();
        let frame = self.frames.entry(here).or_default();
        let now = *frame;
        *frame += 1;
        let since = if reused {
            *self.full_frames.entry(here).or_insert(now)
        } else {
            self.full_frames.insert(here, now);
            now
        };
        let drawn = |at: Option<(WindowId, u64)>| at.is_some_and(|(w, f)| w == here && f >= since);
        let covered = covered || menus_open(cx);
        let events = self.page_events.clone();
        let mut waiting = false;
        let mut failed: Vec<String> = Vec::new();
        let focus_page = self.focus_page;
        let active = self.active;
        let awake = self.awake_pages();
        let mut focused_page = false;
        let mut turned: Vec<(u64, bool)> = Vec::new();
        let areas: Vec<Bounds<Pixels>> = self
            .covering
            .iter()
            .filter(|(w, f, _)| drawn(Some((*w, *f))))
            .map(|(_, _, area)| *area)
            .collect();
        let laid_over: Vec<(Pixels, EntityId)> = self
            .laid_over
            .iter()
            .filter(|(w, f, _, _)| drawn(Some((*w, *f))))
            .map(|(_, _, left, by)| (*left, *by))
            .collect();
        let mut recut = false;
        for page in &mut self.pages {
            if page.window != Some(here) {
                continue;
            }
            let Some(engine) = page.engine.clone() else {
                continue;
            };
            let wanted = drawn(page.painted) && (page.popup || active == Some(page.id));
            if page.wanted != wanted {
                page.wanted = wanted;
                turned.push((page.id, wanted));
            }
            let limit = laid_over
                .iter()
                .filter(|(_, by)| page.drawn_by != Some(*by))
                .map(|(left, _)| *left)
                .reduce(Pixels::min)
                .filter(|left| page.bounds.is_some_and(|b| b.right() > *left));
            let under = limit.is_some_and(|left| page.bounds.is_some_and(|b| b.left() >= left));
            if !under && page.cut != limit {
                page.cut = limit;
                page.forget_shot();
                recut = true;
                if let (true, Some(bounds)) = (page.shown, page.on_screen()) {
                    if let Err(e) = engine.place(bounds) {
                        failed.push(say!("ページを置けませんでした: {e}", e));
                    }
                }
            }
            let covered = covered
                || under
                || drawn(page.covered)
                || page
                    .on_screen()
                    .is_some_and(|bounds| areas.iter().any(|area| area.intersects(&bounds)));
            let mut visible = wanted && !covered;
            if wanted && covered && !under && page.shown && page.shot.is_none() && !page.shot_failed
            {
                if let Err(e) = page.shoot(&events) {
                    failed.push(say!(
                        "メニューの後ろに出すページの画像を作れませんでした: {e}",
                        e
                    ));
                }
                visible = page
                    .shooting
                    .is_some_and(|started| started.elapsed() < SHOT_WAIT);
            }
            waiting |= wanted && covered;
            if visible && page.shown && focus_page == Some(page.id) {
                focused_page = true;
                match engine.focus() {
                    Ok(()) => page.focused = true,
                    Err(e) => failed.push(say!("ページにキーの入力先を移せませんでした: {e}", e)),
                }
            }
            let park = !visible && awake.contains(&page.id);
            if !visible && !page.shown && park != page.parked {
                let hidden = if park {
                    engine.park()
                } else {
                    engine.show(false)
                };
                match hidden {
                    Ok(()) => page.parked = park,
                    Err(e) => failed.push(say!("ページを切り替えられませんでした: {e}", e)),
                }
            }
            if visible == page.shown {
                continue;
            }
            if !visible && page.focused {
                page.focused = false;
                if let Err(e) = engine.focus_parent() {
                    failed.push(say!("キーの入力先を戻せませんでした: {e}", e));
                }
            }
            let turned_to = if park {
                engine.park()
            } else {
                engine.show(visible)
            };
            match turned_to {
                Ok(()) => {
                    page.shown = visible;
                    page.parked = park;
                    if visible && std::mem::take(&mut page.shot_stale) {
                        page.shot = None;
                    }
                }
                Err(e) => failed.push(say!("ページを切り替えられませんでした: {e}", e)),
            }
            if page.shown && focus_page == Some(page.id) {
                focused_page = true;
                match engine.focus() {
                    Ok(()) => page.focused = true,
                    Err(e) => failed.push(say!("ページにキーの入力先を移せませんでした: {e}", e)),
                }
            }
            if let (true, Some(bounds)) = (page.shown, page.on_screen()) {
                if let Err(e) = engine.place(bounds) {
                    failed.push(say!("ページを置けませんでした: {e}", e));
                }
            }
        }
        if focused_page {
            self.focus_page = None;
        }
        if recut || !turned.is_empty() {
            let terms = term::shared(cx);
            cx.defer(move |cx| terms.update(cx, |_, cx| cx.notify()));
        }
        if self.remote {
            for (page, shown) in turned {
                let cmd = term::mirror::Cmd::HostShown { page, shown };
                if !crate::ipc::call(term::mirror::KEY, &cmd, cx) {
                    failed.push(
                        say!("ページを見せているかを、シェルを動かしているウィンドウに送れませんでした")
                            .to_owned(),
                    );
                }
            }
        }
        if let Some(error) = failed.into_iter().next() {
            self.error = Some(error.into());
        }
        if waiting && !self.rechecking.contains(&here) {
            self.rechecking.push(here);
            let terms = term::shared(cx);
            window
                .spawn(cx, async move |cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(120))
                        .await;
                    let _ = cx.update(|window, cx| {
                        terms.update(cx, |terms, _| terms.rechecking.retain(|w| *w != here));
                        window.refresh();
                    });
                })
                .detach();
        }
    }

    fn blur_pages(&mut self, window: WindowId) {
        for page in &mut self.pages {
            if page.window == Some(window) && std::mem::take(&mut page.focused) {
                if let Some(engine) = &page.engine {
                    if let Err(e) = engine.focus_parent() {
                        self.error = Some(say!("キーの入力先を戻せませんでした: {e}", e).into());
                    }
                }
            }
        }
    }

    pub fn clear_browser_data(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        if self.ask_owner(cx, || term::mirror::Cmd::ClearBrowserData) {
            return Ok(());
        }
        let engine = self.pages.iter().find_map(|p| p.engine.clone());
        let result = match engine {
            Some(engine) => engine.clear_data(),
            None => remove_profile(),
        };
        self.usage = None;
        cx.notify();
        result.map_err(|e| say!("ブラウザのデータを消せませんでした: {e}", e))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Step {
    Back,
    Forward,
    Reload,
    Stop,
}

impl Step {
    fn failed(self, e: &dyn std::fmt::Display) -> String {
        match self {
            Step::Back => say!("戻る操作ができませんでした: {e}", e),
            Step::Forward => say!("進む操作ができませんでした: {e}", e),
            Step::Reload => say!("読み込み直しができませんでした: {e}", e),
            Step::Stop => say!("読み込みの中止ができませんでした: {e}", e),
        }
    }
}

#[derive(Default)]
struct OpenMenus(Vec<NotedMenu>);

impl Global for OpenMenus {}

struct NotedMenu {
    menu: WeakEntity<PopupMenu>,
    closed: Rc<Cell<bool>>,
    _dismiss: Subscription,
}

impl NotedMenu {
    fn open(&self) -> bool {
        !self.closed.get() && self.menu.upgrade().is_some()
    }
}

pub fn note_menu(cx: &mut Context<PopupMenu>) {
    let closed = Rc::new(Cell::new(false));
    let dismiss = {
        let closed = closed.clone();
        cx.subscribe_self(move |_, _: &DismissEvent, cx| {
            closed.set(true);
            cx.refresh_windows();
        })
    };
    let menu = cx.weak_entity();
    let menus = cx.default_global::<OpenMenus>();
    menus.0.retain(NotedMenu::open);
    menus.0.push(NotedMenu {
        menu,
        closed,
        _dismiss: dismiss,
    });
}

pub fn menus_open(cx: &App) -> bool {
    cx.try_global::<OpenMenus>()
        .is_some_and(|menus| menus.0.iter().any(NotedMenu::open))
        || gpui_kit::component::GlobalState::is_in_deferred_context(cx)
}

pub fn frame_end(covered: bool, window: &Window, cx: &App) -> AnyElement {
    frame_end_kept(covered, false, window, cx)
}

pub fn frame_end_kept(covered: bool, reused: bool, window: &Window, cx: &App) -> AnyElement {
    let here = window.window_handle().window_id();
    let menu = cx
        .try_global::<LinkMenu>()
        .filter(|menu| menu.window == here)
        .map(|menu| (menu.menu.clone(), menu.at));
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_0()
        .child(
            canvas(
                |_, _, _| {},
                move |_, _, window, cx| {
                    if cx.try_global::<term::SharedTerms>().is_none() {
                        return;
                    }
                    let terms = term::shared(cx);
                    terms.update(cx, |terms, cx| terms.end_frame(covered, reused, window, cx));
                    window.on_mouse_event(move |_: &MouseDownEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture {
                            term::shared(cx).update(cx, |terms, _| terms.blur_pages(here));
                        }
                    });
                },
            )
            .size_0(),
        )
        .children(menu.map(|(menu, at)| {
            deferred(
                anchored()
                    .position(at)
                    .snap_to_window_with_margin(gpui_kit::px(8.))
                    .child(menu),
            )
            .with_priority(gpui_kit::base::POPUP_PRIORITY)
        }))
        .into_any_element()
}

struct LinkMenu {
    window: WindowId,
    menu: Entity<PopupMenu>,
    at: Point<Pixels>,
    _dismiss: Subscription,
}

impl Global for LinkMenu {}

pub fn on_link(url: &SharedString, event: &ClickEvent, window: &mut Window, cx: &mut App) {
    link_pressed(url, None, event, window, cx)
}

pub fn task_link(
    task: Option<&str>,
) -> impl Fn(&SharedString, &ClickEvent, &mut Window, &mut App) + Send + Sync + 'static {
    let task = task.map(str::to_owned);
    move |url, event, window, cx| link_pressed(url, task.as_deref(), event, window, cx)
}

fn link_pressed(
    url: &SharedString,
    task: Option<&str>,
    event: &ClickEvent,
    window: &mut Window,
    cx: &mut App,
) {
    let (button, position) = match event {
        ClickEvent::Mouse(click) => (click.up.button, click.up.position),
        _ => (MouseButton::Left, window.mouse_position()),
    };
    cx.stop_propagation();
    match button {
        MouseButton::Right => show_link_menu(
            url.to_string(),
            task.map(str::to_owned),
            position,
            window,
            cx,
        ),
        MouseButton::Left | MouseButton::Middle => open_link(url, task, window, cx),
        _ => {}
    }
}

fn attachment_shown_inside(url: &str, cx: &App) -> Option<String> {
    let store = &crate::db::shared(cx).read(cx).store;
    crate::attachment_page::target(url, |id| store.attachment(id).ok())?;
    malakt_core::attachmentlink::id_of(url).map(str::to_owned)
}

fn opens_in_a_tab(url: &str, cx: &App) -> bool {
    let web = is_web(url)
        && malakt_core::artifact::id_of(url).is_none()
        && malakt_core::commentlink::id_of(url).is_none();
    web || attachment_shown_inside(url, cx).is_some()
}

fn open_link(url: &str, task: Option<&str>, window: &mut Window, cx: &mut App) {
    if let Some(id) = malakt_core::attachmentlink::id_of(url) {
        let op = crate::MainOp::ViewAttachment(id.to_owned());
        crate::open_in_place(op, window, cx);
    } else if let Some(id) = malakt_core::commentlink::id_of(url) {
        let op = crate::MainOp::OpenComment(id.to_owned());
        crate::open_in_place(op, window, cx);
    } else if malakt_core::artifact::id_of(url).is_some() || is_web(url) {
        open_for(url, task, window, cx);
    } else {
        cx.open_url(url);
    }
}

pub fn link_items(menu: PopupMenu, url: &str, task: Option<&str>, cx: &App) -> PopupMenu {
    let url = url.to_owned();
    let task = task.map(str::to_owned);
    let tabs = opens_in_a_tab(&url, cx);
    let in_app = attachment_shown_inside(&url, cx);
    let (inside, outside, copy) = (url.clone(), url.clone(), url.clone());
    let (tab, small) = (url.clone(), url.clone());
    let (task, tab_task) = (task.clone(), task.clone());
    let web = is_web(&url);
    menu.item(
        PopupMenuItem::new(say!("リンクを開く"))
            .icon(app_icon("link"))
            .on_click(move |_, window, cx| {
                crate::ai_tools::leave_settings(window, cx);
                open_link(&inside, task.as_deref(), window, cx)
            }),
    )
    .when(tabs, |menu| {
        menu.item(
            PopupMenuItem::new(say!("リンクを新しいタブで開く"))
                .icon(app_icon("plus"))
                .on_click(move |_, window, cx| {
                    crate::ai_tools::leave_settings(window, cx);
                    open_new_tab_for(&tab, tab_task.as_deref(), window, cx)
                }),
        )
        .item(
            PopupMenuItem::new(say!("リンクを新しいウィンドウで開く"))
                .icon(app_icon("app-window"))
                .on_click(move |_, window, cx| {
                    let from = window.window_handle().window_id();
                    crate::browser_popup::open(&small, Some(from), None, cx)
                }),
        )
    })
    .when(web, |menu| {
        menu.item(
            PopupMenuItem::new(say!("ブラウザで開く"))
                .icon(app_icon("external-link"))
                .on_click(move |_, _, cx| cx.open_url(&outside)),
        )
    })
    .when_some(in_app, |menu, id| {
        menu.item(
            PopupMenuItem::new(tell(crate::attachment_page::OPEN_IN_APP))
                .icon(app_icon(crate::attachment_page::OPEN_IN_APP_ICON))
                .on_click(move |_, window, cx| {
                    let op = crate::MainOp::OpenAttachment(id.clone());
                    crate::open_in_place(op, window, cx)
                }),
        )
    })
    .item(
        PopupMenuItem::new(say!("リンクをコピー"))
            .icon(app_icon("copy"))
            .on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()))
            }),
    )
}

pub(crate) fn show_link_menu(
    url: String,
    task: Option<String>,
    at: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let picked = crate::md_copy::selected(window, cx);
    let menu = PopupMenu::build(window, cx, move |menu, _, cx| {
        note_menu(cx);
        link_items(menu.scrollable(true), &url, task.as_deref(), cx).when(
            !picked.is_empty(),
            |menu| {
                menu.separator().item(
                    PopupMenuItem::new(say!("選択をコピー"))
                        .icon(app_icon("clipboard"))
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(picked.clone()))
                        }),
                )
            },
        )
    });
    let dismiss = cx.subscribe(&menu, |_, _: &DismissEvent, cx| {
        cx.remove_global::<LinkMenu>();
        cx.refresh_windows();
    });
    menu.read(cx).focus_handle(cx).focus(window, cx);
    cx.set_global(LinkMenu {
        window: window.window_handle().window_id(),
        menu,
        at,
        _dismiss: dismiss,
    });
    window.refresh();
}

pub fn open(url: &str, window: &mut Window, cx: &mut App) {
    open_for(url, None, window, cx)
}

pub fn open_for(url: &str, task: Option<&str>, window: &mut Window, cx: &mut App) {
    open_tab_with(window, cx, |terms, cx| terms.open_page_for(url, task, cx))
}

pub fn open_new_tab_for(url: &str, task: Option<&str>, window: &mut Window, cx: &mut App) {
    open_tab_with(window, cx, |terms, cx| {
        terms.open_new_tab_for(url, task, cx)
    })
}

fn open_tab_with(
    window: &mut Window,
    cx: &mut App,
    opens: impl FnOnce(&mut Terms, &mut Context<Terms>) -> Option<u64>,
) {
    let terms = term::shared(cx);
    let sent = terms.read(cx).is_mirror() && crate::db::shared(cx).read(cx).unlocked;
    let opened = terms.update(cx, opens);
    if opened.is_some() || sent {
        crate::ai_tools::reveal_shell(window, cx);
    }
}

pub struct BrowserPane {
    terms: Entity<Terms>,
    focus: FocusHandle,
    bar: Entity<InputState>,
    find: Entity<FindBar>,
    print: Entity<PrintDialog>,
    downloads: Entity<crate::downloads_ui::DownloadsBubble>,
    net: Entity<crate::artifact_net_view::NetView>,
    history: Entity<crate::artifact_history_view::HistoryView>,
    shown: Option<(u64, String)>,
    select_bar_on_up: bool,
    side: Option<Entity<crate::state::MainView>>,
    side_task: Option<String>,
    side_resize: Option<(f32, f32)>,
    width: Rc<Cell<Pixels>>,
    _subscriptions: Vec<Subscription>,
}

impl BrowserPane {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let terms = term::shared(cx);
        let bar =
            cx.new(|cx| InputState::new(window, cx).placeholder(mark!("URL を入力、または検索")));
        let find = cx.new(|cx| {
            FindBar::new(
                |cx| term::shared(cx).read(cx).active_page().map(|p| p.id),
                window,
                cx,
            )
        });
        let print = cx.new(|cx| {
            PrintDialog::new(
                |cx| term::shared(cx).read(cx).active_page().map(|p| p.id),
                window,
                cx,
            )
        });
        let downloads = cx.new(|cx| {
            crate::downloads_ui::DownloadsBubble::new(
                |cx| term::shared(cx).read(cx).active_page().map(|p| p.id),
                cx,
            )
        });
        let net = cx.new(|cx| {
            crate::artifact_net_view::NetView::new(
                |cx| term::shared(cx).read(cx).active_page().map(|p| p.id),
                window,
                cx,
            )
        });
        let history = cx.new(|cx| {
            crate::artifact_history_view::HistoryView::new(
                |cx| term::shared(cx).read(cx).active_page().map(|p| p.id),
                cx,
            )
        });
        let focus = cx.focus_handle();
        let here = window.window_handle().window_id();
        terms.update(cx, |terms, _| terms.note_browser_focus(here, &focus));
        let subscriptions = vec![
            cx.observe(&terms, |_, _, cx| cx.notify()),
            cx.subscribe_in(&bar, window, |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.go(window, cx);
                }
            }),
        ];
        Self {
            terms,
            focus,
            bar,
            find,
            print,
            downloads,
            net,
            history,
            shown: None,
            select_bar_on_up: false,
            side: None,
            side_task: None,
            side_resize: None,
            width: Rc::new(Cell::new(Pixels::ZERO)),
            _subscriptions: subscriptions,
        }
    }

    fn sync_side(&mut self, task: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = task else {
            self.side = None;
            self.side_task = None;
            self.side_resize = None;
            return;
        };
        let showing = self.side.as_ref().is_some_and(|side| {
            let view = side.read(cx);
            view.task_pane && view.panel.is_some()
        });
        if showing && self.side_task.as_deref() == Some(id.as_str()) {
            return;
        }
        let nav = match self.terms.read(cx).db.read(cx).store.task(&id) {
            Ok(task) => match task.workspace_id {
                Some(workspace) => crate::state::Nav::Workspace(workspace),
                None => crate::state::Nav::Unfiled,
            },
            Err(_) => crate::state::Nav::All,
        };
        let side = match &self.side {
            Some(side) => side.clone(),
            None => {
                let side = cx.new(|cx| {
                    let mut view = crate::state::MainView::new(window, cx);
                    view.embedded = true;
                    view.beside_browser = true;
                    view
                });
                self.side = Some(side.clone());
                side
            }
        };
        side.update(cx, |view, cx| {
            view.set_task_pane(&id, nav, window, cx);
            view.task_pane = true;
        });
        self.side_task = Some(id);
    }

    fn side_width(&self, cx: &App) -> f32 {
        let wanted = self.terms.read(cx).task_side_width;
        let whole = f32::from(self.width.get()) / crate::UI_SCALE;
        if whole <= 0. {
            return wanted;
        }
        wanted.min(Self::side_most(whole))
    }

    fn side_most(whole: f32) -> f32 {
        if whole < TASK_SIDE_MIN + TASK_SIDE_PAGE_MIN {
            (whole / 2.).round()
        } else {
            whole - TASK_SIDE_PAGE_MIN
        }
    }

    fn drag_side(&mut self, x: f32, cx: &mut Context<Self>) {
        let Some((start_x, start_width)) = self.side_resize else {
            return;
        };
        let whole = f32::from(self.width.get()) / crate::UI_SCALE;
        if whole < TASK_SIDE_MIN + TASK_SIDE_PAGE_MIN {
            return;
        }
        let width = (start_width - (x - start_x) / crate::UI_SCALE).min(Self::side_most(whole));
        self.terms
            .update(cx, |terms, cx| terms.set_task_side_width(width, false, cx));
    }

    fn finish_side_resize(&mut self, cx: &mut Context<Self>) {
        if self.side_resize.take().is_none() {
            return;
        }
        self.terms.update(cx, |terms, cx| {
            terms.set_task_side_width(terms.task_side_width, true, cx)
        });
        cx.notify();
    }

    fn render_side(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let side = self.side.clone()?;
        let theme = cx.theme().clone();
        let width = crate::render::px(self.side_width(cx));
        side.update(cx, |view, _| {
            let size = gpui_kit::size(width, self.width.get());
            let bounds = Bounds::new(Point::default(), size);
            if view.pane_bounds.map(|b| b.size.width) != Some(width) {
                view.pane_bounds = Some(bounds);
            }
        });
        Some(
            div()
                .id("browser-task-side")
                .relative()
                .flex_none()
                .w(width)
                .min_h_0()
                .border_l_1()
                .border_color(theme.border)
                .child(side)
                .child(
                    div()
                        .id("browser-task-resize")
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left_0()
                        .w(crate::render::px(6.))
                        .cursor_col_resize()
                        .when(self.side_resize.is_some(), |d| d.bg(theme.ring))
                        .hover(|d| d.bg(theme.ring))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, event: &MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                if event.click_count >= 2 {
                                    this.side_resize = None;
                                    this.terms.update(cx, |terms, cx| {
                                        terms.set_task_side_width(TASK_SIDE_WIDTH, true, cx)
                                    });
                                } else {
                                    let width = this.side_width(cx);
                                    this.side_resize = Some((event.position.x.into(), width));
                                }
                                cx.notify();
                            }),
                        )
                        .test_support(),
                )
                .test_support()
                .into_any_element(),
        )
    }

    fn side_drag_layer(&self, page: u64, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.side_resize?;
        Some(
            div()
                .id("browser-task-drag")
                .absolute()
                .inset_0()
                .occlude()
                .cursor_col_resize()
                .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                    if event.pressed_button == Some(MouseButton::Left) {
                        this.drag_side(f32::from(event.position.x), cx);
                    } else {
                        this.finish_side_resize(cx);
                    }
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| this.finish_side_resize(cx)),
                )
                .child(cover(page))
                .into_any_element(),
        )
    }

    fn page_id(&self, cx: &App) -> Option<u64> {
        self.terms.read(cx).active_page().map(|p| p.id)
    }

    fn focus_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.page_id(cx) {
            self.terms
                .update(cx, |terms, cx| terms.release_page(id, cx));
        }
        self.bar.update(cx, |bar, cx| {
            bar.focus(window, cx);
            bar.select_all(window, cx);
        });
        cx.notify();
    }

    fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.find.update(cx, |find, cx| find.show(window, cx));
    }

    fn close_find(&mut self, cx: &mut Context<Self>) {
        if !self.find.update(cx, |find, cx| find.hide(cx)) {
            cx.propagate();
        }
    }

    fn find_step(&mut self, backwards: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.find
            .update(cx, |find, cx| find.step(backwards, window, cx));
    }

    fn with_keys(&self, d: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        use crate::shell_keys::*;
        let page_step =
            |this: &mut Self, step: Step, window: &mut Window, cx: &mut Context<Self>| {
                if let Some(id) = this.page_id(cx) {
                    this.step(id, step, window, cx);
                }
            };
        let zoom = |this: &mut Self, zoom: Zoom, cx: &mut Context<Self>| {
            if let Some(id) = this.page_id(cx) {
                this.terms
                    .update(cx, |terms, cx| terms.zoom_page(id, zoom, cx));
            }
        };
        d.on_action(cx.listener(move |this, _: &BrowserReload, window, cx| {
            page_step(this, Step::Reload, window, cx)
        }))
        .on_action(cx.listener(move |this, _: &BrowserBack, window, cx| {
            page_step(this, Step::Back, window, cx)
        }))
        .on_action(cx.listener(move |this, _: &BrowserForward, window, cx| {
            page_step(this, Step::Forward, window, cx)
        }))
        .on_action(cx.listener(|this, _: &FocusAddress, window, cx| this.focus_address(window, cx)))
        .on_action(cx.listener(|this, _: &NewBrowserTab, _, cx| {
            this.terms.update(cx, |terms, cx| {
                terms.open_page(BLANK, cx);
            })
        }))
        .on_action(cx.listener(|this, _: &ReopenTab, _, cx| {
            this.terms.update(cx, |terms, cx| {
                terms.reopen_page(cx);
            })
        }))
        .on_action(cx.listener(|this, _: &FindInPage, window, cx| this.open_find(window, cx)))
        .on_action(cx.listener(|this, _: &FindNext, window, cx| this.find_step(false, window, cx)))
        .on_action(
            cx.listener(|this, _: &FindPrevious, window, cx| this.find_step(true, window, cx)),
        )
        .on_action(cx.listener(|this, _: &CloseFind, _, cx| this.close_find(cx)))
        .on_action(cx.listener(|this, _: &PrintPage, window, cx| {
            this.print.update(cx, |print, cx| print.show(window, cx))
        }))
        .on_action(cx.listener(|this, _: &EditArtifact, window, cx| {
            let Some(page) = this.terms.read(cx).active_page().filter(|page| {
                this.focus.is_focused(window) && crate::artifact::page_menu_edit(&page.url)
            }) else {
                cx.propagate();
                return;
            };
            let id = page.id;
            this.terms.update(cx, |terms, cx| {
                terms.edit_page(id, cx);
                terms.focus_page(id, cx);
            });
        }))
        .on_action(
            cx.listener(|this, _: &crate::shell_keys::ShowDownloads, window, cx| {
                this.downloads
                    .update(cx, |downloads, cx| downloads.toggle(window, cx))
            }),
        )
        .on_action(cx.listener(move |this, _: &BrowserZoomIn, _, cx| zoom(this, Zoom::In, cx)))
        .on_action(
            cx.listener(move |this, _: &crate::shortcuts::TextLarger, _, cx| {
                zoom(this, Zoom::In, cx)
            }),
        )
        .on_action(
            cx.listener(move |this, _: &crate::shortcuts::TextSmaller, _, cx| {
                zoom(this, Zoom::Out, cx)
            }),
        )
        .on_action(
            cx.listener(move |this, _: &crate::shortcuts::TextReset, _, cx| {
                zoom(this, Zoom::Reset, cx)
            }),
        )
        .on_action(cx.listener(move |this, _: &BrowserZoomOut, _, cx| zoom(this, Zoom::Out, cx)))
        .on_action(
            cx.listener(move |this, _: &BrowserZoomReset, _, cx| zoom(this, Zoom::Reset, cx)),
        )
    }

    fn editing(&self, id: u64, window: &Window, cx: &App) -> bool {
        let bar = self.bar.read(cx);
        bar.focus_handle(cx).is_focused(window)
            && self
                .shown
                .as_ref()
                .is_some_and(|(shown, url)| *shown == id && bar.value() != bar_text(url))
    }

    fn leave_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.bar.read(cx).focus_handle(cx).is_focused(window) {
            window.focus(&self.focus, cx);
            self.shown = None;
        }
    }

    fn go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.bar.read(cx).value().to_string();
        self.go_to(&text, window, cx);
    }

    pub fn go_to(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.terms.read(cx).active_page().map(|p| p.id) else {
            return;
        };
        let text = text.trim().to_owned();
        if text.is_empty() {
            return;
        }
        self.terms
            .update(cx, |terms, cx| terms.navigate(id, &text, cx));
        self.shown = None;
        window.focus(&self.focus, cx);
        self.terms.update(cx, |terms, cx| terms.focus_page(id, cx));
        cx.notify();
    }

    fn step(&mut self, id: u64, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_bar(window, cx);
        self.terms
            .update(cx, |terms, cx| terms.page_step(id, step, cx));
    }

    fn save_shown_page(
        &mut self,
        id: u64,
        artifact: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let artifact = match crate::artifact_save::read(artifact, cx) {
            Ok(artifact) => artifact,
            Err(error) => return self.terms.update(cx, |terms, cx| terms.fail(error, cx)),
        };
        let Some(engine) = self.terms.read(cx).page(id).and_then(|p| p.engine.clone()) else {
            return;
        };
        let title = artifact.title.clone();
        if let Err(e) = engine.eval(crate::artifact_snapshot::START, Box::new(|_| {})) {
            let error = crate::artifact_snapshot::failed(&title, &e);
            return self.terms.update(cx, |terms, cx| terms.fail(error, cx));
        }
        cx.spawn_in(window, async move |pane, cx| {
            let made = match shown_page(&engine, cx).await {
                Ok(shot) => {
                    cx.background_executor()
                        .spawn(async move { shot.filled(&mut crate::artifact_snapshot::fetch) })
                        .await
                }
                Err(e) => Err(e),
            };
            let shown = pane.update_in(cx, |this, window, cx| match made {
                Ok(html) => this.deliver_page(artifact, html, window, cx),
                Err(e) => {
                    let error = crate::artifact_snapshot::failed(&title, &e);
                    this.terms.update(cx, |terms, cx| terms.fail(error, cx))
                }
            });
            if let Err(e) = shown {
                eprintln!("アーティファクトを保存したブラウザのペインが閉じられました: {e}");
            }
        })
        .detach();
    }

    fn deliver_page(
        &mut self,
        artifact: malakt_core::artifact::Artifact,
        html: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pane = cx.entity().downgrade();
        let name = crate::downloads::file_name(&artifact.title, "html");
        let title = artifact.title.clone();
        let write = move |path: &std::path::Path| {
            crate::artifact_save::write_bytes(&title, html.as_bytes(), path)
        };
        crate::artifact_save::deliver(
            artifact.title,
            malakt_core::artifact::url(&artifact.id),
            name,
            write,
            window,
            cx,
            move |result, window, cx| {
                let shown = pane.update(cx, |this, cx| match result {
                    Ok(_) => this
                        .downloads
                        .update(cx, |downloads, cx| downloads.show(window, cx)),
                    Err(error) => this.terms.update(cx, |terms, cx| terms.fail(error, cx)),
                });
                if let Err(e) = shown {
                    eprintln!("アーティファクトを保存したブラウザのペインが閉じられました: {e}");
                }
            },
        );
    }

    pub fn download_artifact(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let artifact = match crate::artifact_save::read(id, cx) {
            Ok(artifact) => artifact,
            Err(error) => return self.terms.update(cx, |terms, cx| terms.fail(error, cx)),
        };
        let pane = cx.entity().downgrade();
        crate::artifact_save::download(artifact, window, cx, move |result, window, cx| {
            let shown = pane.update(cx, |this, cx| match result {
                Ok(_) => this
                    .downloads
                    .update(cx, |downloads, cx| downloads.show(window, cx)),
                Err(error) => this.terms.update(cx, |terms, cx| terms.fail(error, cx)),
            });
            if let Err(e) = shown {
                eprintln!("アーティファクトを保存したブラウザのペインが閉じられました: {e}");
            }
        });
    }
}

fn bar_text(url: &str) -> String {
    if url == BLANK {
        String::new()
    } else {
        crate::artifact::shown_url(url).into_owned()
    }
}

pub(crate) type PageOf = Box<dyn Fn(&App) -> Option<u64>>;

pub(crate) struct FindBar {
    terms: Entity<Terms>,
    page: PageOf,
    input: Entity<InputState>,
    open: bool,
    _subscriptions: Vec<Subscription>,
}

impl FindBar {
    pub(crate) fn new(
        page: impl Fn(&App) -> Option<u64> + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let terms = term::shared(cx);
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(mark!("ページ内を検索")));
        let subscriptions = vec![
            cx.observe(&terms, |_, _, cx| cx.notify()),
            cx.subscribe(&input, |this, _, event: &InputEvent, cx| match event {
                InputEvent::Change => this.search(false, false, cx),
                InputEvent::PressEnter { shift, .. } => this.search(*shift, true, cx),
                _ => {}
            }),
        ];
        Self {
            terms,
            page: Box::new(page),
            input,
            open: false,
            _subscriptions: subscriptions,
        }
    }

    pub(crate) fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = (self.page)(cx) else {
            return;
        };
        self.terms
            .update(cx, |terms, cx| terms.release_page(id, cx));
        self.open = true;
        self.input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        cx.notify();
    }

    pub(crate) fn hide(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.open {
            return false;
        }
        self.open = false;
        if let Some(id) = (self.page)(cx) {
            self.terms.update(cx, |terms, cx| terms.focus_page(id, cx));
        }
        cx.notify();
        true
    }

    pub(crate) fn step(&mut self, backwards: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.open || self.input.read(cx).value().is_empty() {
            self.show(window, cx);
            return;
        }
        self.search(backwards, true, cx);
    }

    fn search(&mut self, backwards: bool, again: bool, cx: &mut Context<Self>) {
        let Some(id) = (self.page)(cx) else {
            return;
        };
        let query = self.input.read(cx).value().to_string();
        self.terms.update(cx, |terms, cx| {
            terms.find_in_page(id, &query, backwards, again, cx)
        });
    }
}

impl Render for FindBar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.open {
            return div().into_any_element();
        }
        let theme = cx.theme().clone();
        let find_missing = (self.page)(cx)
            .and_then(|id| self.terms.read(cx).page(id).map(|p| p.find_missing))
            .unwrap_or(false);
        let query_empty = self.input.read(cx).value().is_empty();
        let tool = |id: &'static str, icon: &str, tip: &'static str| {
            button(id)
                .icon(app_icon(icon))
                .tooltip(tip)
                .tooltip_placement(Placement::Top)
                .ghost()
                .small()
        };
        div()
            .id("browser-find")
            .key_context(crate::shell_keys::FIND)
            .flex()
            .flex_row()
            .items_center()
            .flex_none()
            .h_9()
            .px_2()
            .gap_0p5()
            .border_t_1()
            .border_color(theme.border)
            .child(
                div()
                    .id("browser-find-input")
                    .flex_1()
                    .min_w_0()
                    .mx_1()
                    .child(
                        Input::new(&self.input)
                            .small()
                            .prefix(app_icon("search").size_3p5())
                            .aria_label(say!("ページ内を検索")),
                    )
                    .test_support(),
            )
            .when(find_missing && !query_empty, |d| {
                d.child(
                    div()
                        .id("browser-find-missing")
                        .flex_none()
                        .px_1()
                        .text_xs()
                        .text_color(theme.danger)
                        .child(say!("見つかりません"))
                        .test_support(),
                )
            })
            .child(feel::gloss(
                tool(
                    "browser-find-previous",
                    "chevron-up",
                    if cfg!(target_os = "macos") {
                        say!("前を検索（⇧Enter）")
                    } else {
                        say!("前を検索（Shift+Enter）")
                    },
                )
                .on_click(cx.listener(|this, _, window, cx| this.step(true, window, cx))),
            ))
            .child(feel::gloss(
                tool(
                    "browser-find-next",
                    "chevron-down",
                    say!("次を検索（Enter）"),
                )
                .on_click(cx.listener(|this, _, window, cx| this.step(false, window, cx))),
            ))
            .child(feel::gloss(
                tool("browser-find-close", "x", say!("閉じる（Esc）")).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.hide(cx);
                    },
                )),
            ))
            .test_support()
            .into_any_element()
    }
}

type SetupChoice = (
    String,
    bool,
    Box<dyn Fn(&mut crate::print_setup::PrintSetup)>,
);

pub(crate) struct PrintDialog {
    terms: Entity<Terms>,
    page: PageOf,
    name: Entity<InputState>,
    open: Option<u64>,
    setup: crate::print_setup::PrintSetup,
    ranges: Entity<InputState>,
    scale: Entity<InputState>,
    margins: [Entity<InputState>; 4],
    problem: Option<String>,
    error: Option<String>,
    title_turn: Turn,
    previewed: Option<crate::print_setup::PrintSetup>,
    preview_wait: Option<Task<()>>,
    preview_scroll: ScrollHandle,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl PrintDialog {
    pub(crate) fn new(
        page: impl Fn(&App) -> Option<u64> + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let terms = term::shared(cx);
        let name = cx.new(|cx| InputState::new(window, cx).placeholder(mark!("ファイル名")));
        let ranges =
            cx.new(|cx| InputState::new(window, cx).placeholder(mark!("例: 1-5, 8, 11-13")));
        let scale = cx.new(|cx| InputState::new(window, cx));
        let margins = [(); 4].map(|_| cx.new(|cx| InputState::new(window, cx)));
        let mut subscriptions = vec![
            cx.observe(&terms, |this, terms, cx| {
                if this
                    .open
                    .is_some_and(|id| terms.read(cx).page(id).is_none())
                {
                    this.open = None;
                }
                cx.notify();
            }),
            cx.subscribe_in(&name, window, |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.submit(window, cx);
                }
            }),
        ];
        for input in [&ranges, &scale].into_iter().chain(margins.iter()) {
            subscriptions.push(cx.subscribe_in(
                input,
                window,
                |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => this.read_inputs(cx),
                    InputEvent::PressEnter { .. } => this.submit(window, cx),
                    _ => {}
                },
            ));
        }
        Self {
            terms,
            page: Box::new(page),
            name,
            open: None,
            setup: Default::default(),
            ranges,
            scale,
            margins,
            problem: None,
            error: None,
            title_turn: Turn::default(),
            previewed: None,
            preview_wait: None,
            preview_scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    fn write_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let setup = self.setup.clone();
        self.ranges.update(cx, |input, cx| {
            input.set_value(setup.ranges.clone(), window, cx)
        });
        self.scale.update(cx, |input, cx| {
            input.set_value(setup.scale.unwrap_or(100).to_string(), window, cx)
        });
        for (input, side) in self.margins.iter().zip(crate::print_setup::Side::ALL) {
            let mm = setup.custom_margins.get(side);
            input.update(cx, |input, cx| input.set_value(mm_text(mm), window, cx));
        }
        self.read_inputs(cx);
    }

    fn read_inputs(&mut self, cx: &mut Context<Self>) {
        use crate::print_setup::{Margins, Side};
        self.setup.ranges = self.ranges.read(cx).value().trim().to_string();
        let mut problem = None;
        if self.setup.scale.is_some() {
            let text = to_ascii_digits(self.scale.read(cx).value().trim());
            match text.trim_end_matches('%').trim().parse::<u16>() {
                Ok(n) => self.setup.scale = Some(n),
                Err(_) => problem = Some(say!("倍率「{text}」を読めません", text)),
            }
        }
        if self.setup.margins == Margins::Custom {
            for (input, side) in self.margins.iter().zip(Side::ALL) {
                let text = to_ascii_digits(input.read(cx).value().trim());
                match text.parse::<f32>() {
                    Ok(mm) => self.setup.custom_margins.set(side, mm),
                    Err(_) => {
                        problem.get_or_insert_with(|| {
                            say!(
                                "{side}の余白「{text}」を読めません",
                                side = side.label(),
                                text
                            )
                        });
                    }
                }
            }
        }
        self.problem = problem.or_else(|| self.setup.check().err());
        self.refresh_preview(cx);
        cx.notify();
    }

    fn refresh_preview(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.open else {
            return;
        };
        if !self.terms.read(cx).print_pdf || self.problem.is_some() {
            self.preview_wait = None;
            return;
        }
        let mut setup = self.setup.clone();
        setup.more = false;
        if self.previewed.as_ref() == Some(&setup) {
            self.preview_wait = None;
            return;
        }
        self.preview_wait = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PREVIEW_WAIT).await;
            let _ = this.update(cx, |this, cx| {
                if this.open != Some(id) {
                    return;
                }
                this.previewed = Some(setup.clone());
                this.terms
                    .update(cx, |terms, cx| terms.preview_pdf(id, &setup, cx));
            });
        }));
    }

    fn change(
        &mut self,
        apply: impl FnOnce(&mut crate::print_setup::PrintSetup),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::print_setup::{Margins, Pages};
        let before = self.setup.clone();
        apply(&mut self.setup);
        let after = &self.setup;
        let input = if after.pages == Pages::Custom && before.pages != Pages::Custom {
            Some(self.ranges.clone())
        } else if after.margins == Margins::Custom && before.margins != Margins::Custom {
            Some(self.margins[0].clone())
        } else if after.scale.is_some() && before.scale.is_none() {
            Some(self.scale.clone())
        } else {
            None
        };
        if let Some(input) = input {
            input.update(cx, |input, cx| {
                input.focus(window, cx);
                input.select_all(window, cx);
            });
        }
        self.read_inputs(cx);
    }

    pub(crate) fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = (self.page)(cx) else {
            return;
        };
        let Some(page) = self.terms.read(cx).page(id) else {
            return;
        };
        if page.engine.is_none() || page.error.is_some() {
            return;
        }
        let file = crate::downloads::pdf_name(&page.label());
        let stem = file
            .get(..file.len() - ".pdf".len())
            .unwrap_or(&file)
            .to_owned();
        self.terms
            .update(cx, |terms, cx| terms.release_page(id, cx));
        self.open = Some(id);
        self.error = None;
        self.previewed = None;
        self.name
            .update(cx, |name, cx| name.set_value(stem.clone(), window, cx));
        self.read_print_title(id, stem, window, cx);
        self.setup = self.terms.read(cx).print_setup.clone();
        self.write_inputs(window, cx);
        self.focus_now(window, cx);
        cx.notify();
    }

    fn focus_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.terms.read(cx).print_pdf {
            self.name.update(cx, |name, cx| {
                name.focus(window, cx);
                name.select_all(window, cx);
            });
        } else {
            window.focus(&self.focus, cx);
        }
    }

    fn read_print_title(
        &mut self,
        id: u64,
        first: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(engine) = self.terms.read(cx).page(id).and_then(|p| p.engine.clone()) else {
            return;
        };
        let (tx, rx) = async_channel::bounded(1);
        if let Err(e) = engine.print_title(Box::new(move |title: String| {
            let _ = tx.try_send(title);
        })) {
            self.error = Some(say!("ページの題名を読めませんでした: {e}", e));
            return;
        }
        let turn = self.title_turn.next();
        cx.spawn_in(window, async move |this, cx| {
            let Ok(title) = rx.recv().await else {
                return;
            };
            let Some(title) = print_title(&title) else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                if this.open != Some(id) || this.title_turn.stale(turn) {
                    return;
                }
                let file = crate::downloads::pdf_name(&title);
                let stem = file.get(..file.len() - ".pdf".len()).unwrap_or(&file);
                if stem == first || this.name.read(cx).value() != first.as_str() {
                    return;
                }
                let stem = stem.to_owned();
                this.name.update(cx, |name, cx| {
                    name.set_value(stem, window, cx);
                    name.select_all(window, cx);
                });
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn hide(&mut self, cx: &mut Context<Self>) -> bool {
        self.close(true, cx)
    }

    fn close(&mut self, end_preview: bool, cx: &mut Context<Self>) -> bool {
        let Some(id) = self.open.take() else {
            return false;
        };
        self.preview_wait = None;
        self.previewed = None;
        self.terms.update(cx, |terms, cx| {
            if end_preview {
                terms.end_preview(id);
            }
            terms.focus_page(id, cx);
        });
        cx.notify();
        true
    }

    fn choose(&mut self, pdf: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.terms.update(cx, |terms, cx| {
            terms.print_pdf = pdf;
            cx.notify();
        });
        self.refresh_preview(cx);
        self.focus_now(window, cx);
    }

    pub(crate) fn submit(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.open else {
            return;
        };
        let pdf = self.terms.read(cx).print_pdf;
        if pdf {
            self.read_inputs(cx);
            if self.problem.is_some() {
                return;
            }
            let setup = self.setup.clone();
            if let Err(e) = self
                .terms
                .update(cx, |terms, cx| terms.set_print_setup(setup, cx))
            {
                self.error = Some(e);
                cx.notify();
                return;
            }
        }
        let name = self.name.read(cx).value().trim().to_string();
        let setup = self.setup.clone();
        if pdf
            && (crate::downloads::shared(cx).read(cx).rules.ask
                || crate::downloads::pdf_taken(&name, cx))
        {
            let dir = match crate::downloads::download_dir(cx) {
                Ok(dir) if dir.is_dir() => dir,
                Ok(_) => crate::downloads::root_dir(cx),
                Err(e) => {
                    self.error = Some(e);
                    cx.notify();
                    return;
                }
            };
            let chosen = cx.prompt_for_new_path(&dir, Some(&crate::downloads::pdf_name(&name)));
            self.close(false, cx);
            let terms = self.terms.clone();
            cx.spawn(async move |this, cx| {
                let chosen = chosen.await;
                let reopened = this
                    .read_with(cx, |this, _| this.open == Some(id))
                    .unwrap_or(false);
                terms.update(cx, |terms, cx| {
                    match chosen {
                        Ok(Ok(Some(path))) => terms.save_page_pdf_at(id, path, &setup, cx),
                        Ok(Ok(None)) => {}
                        Ok(Err(e)) => {
                            terms.fail(say!("PDF の保存先を選べませんでした: {e}", e), cx)
                        }
                        Err(_) => terms.fail(
                            say!("PDF の保存先を選ぶ画面が閉じられました").to_owned(),
                            cx,
                        ),
                    }
                    if !reopened {
                        terms.end_preview(id);
                    }
                })
            })
            .detach();
            return;
        }
        if pdf {
            self.terms
                .update(cx, |terms, cx| terms.save_page_pdf(id, &name, &setup, cx));
            self.hide(cx);
        } else {
            self.hide(cx);
            self.terms.update(cx, |terms, cx| terms.print_page(id, cx));
        }
    }

    fn preview_view(&self, id: u64, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let preview = self.terms.read(cx).preview(id);
        let making = preview.is_none_or(|p| p.making);
        let error = preview.and_then(|p| p.error.clone());
        let pages = preview.map(|p| p.pages.clone()).unwrap_or_default();
        let empty = pages.is_empty();
        div()
            .id("browser-print-preview")
            .relative()
            .size_full()
            .bg(theme.muted)
            .child(
                div()
                    .id("browser-print-preview-pages")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.preview_scroll)
                    .child(
                        col()
                            .items_center()
                            .gap_4()
                            .p_6()
                            .when(making, |d| d.opacity(0.5))
                            .children(pages.into_iter().enumerate().map(|(ix, page)| {
                                let size = page.size(0);
                                let ratio = size.width.0 as f32 / size.height.0.max(1) as f32;
                                div()
                                    .id(SharedString::from(format!("browser-print-page-{ix}")))
                                    .relative()
                                    .w_full()
                                    .max_w(gpui_kit::px(if ratio > 1. { 620. } else { 440. }))
                                    .aspect_ratio(ratio)
                                    .flex_none()
                                    .bg(gpui_kit::white())
                                    .shadow_md()
                                    .child(
                                        img(page)
                                            .absolute()
                                            .inset_0()
                                            .size_full()
                                            .object_fit(ObjectFit::Fill),
                                    )
                                    .test_support()
                            })),
                    ),
            )
            .child(crate::scroll::bar("print-preview", &self.preview_scroll))
            .when(making && empty && error.is_none(), |d| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(Spinner::new()),
                )
            })
            .when(making && !empty, |d| {
                d.child(
                    div()
                        .absolute()
                        .top_3()
                        .right_4()
                        .child(Spinner::new().small()),
                )
            })
            .children(error.filter(|_| !making).map(|e| {
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .p_6()
                    .child(
                        div()
                            .id("browser-print-preview-error")
                            .text_sm()
                            .text_color(theme.danger)
                            .child(e)
                            .test_support(),
                    )
            }))
            .test_support()
            .into_any_element()
    }

    fn settings(&self, cx: &mut Context<Self>) -> Div {
        use crate::print_setup::{Margins, Pages, Paper, Side, HEADER_FOOTER, N_UP, PER_SHEET};
        let theme = cx.theme().clone();
        let setup = &self.setup;
        let this = cx.entity().downgrade();
        let pick =
            move |id: &'static str, shown: String, options: Vec<SetupChoice>, muted: Hsla| {
                let this = this.clone();
                let options = Rc::new(options);
                button(id)
                    .outline()
                    .small()
                    .w_full()
                    .child(
                        row()
                            .w_full()
                            .min_w_0()
                            .gap_2()
                            .child(div().flex_1().min_w_0().truncate().child(shown))
                            .child(app_icon("chevron-down").small().text_color(muted)),
                    )
                    .pop_menu(move |mut menu, _, _| {
                        for ix in 0..options.len() {
                            let (this, options) = (this.clone(), options.clone());
                            let (label, checked) = (options[ix].0.clone(), options[ix].1);
                            menu = menu.item(PopupMenuItem::new(label).checked(checked).on_click(
                                move |_, window, cx| {
                                    let _ = this.update(cx, |d, cx| {
                                        d.change(|s| (options[ix].2)(s), window, cx)
                                    });
                                },
                            ));
                        }
                        menu
                    })
            };
        let line = |label: &'static str, control: AnyElement| {
            row()
                .gap_3()
                .child(
                    div()
                        .flex_none()
                        .w(gpui_kit::px(150.))
                        .whitespace_nowrap()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(label),
                )
                .child(div().flex_1().min_w_0().child(control))
        };
        let muted = theme.muted_foreground;
        let pages = pick(
            "browser-print-pages",
            setup.pages.label().to_owned(),
            Pages::ALL
                .into_iter()
                .map(|p| {
                    let f: Box<dyn Fn(&mut crate::print_setup::PrintSetup)> =
                        Box::new(move |s| s.pages = p);
                    (p.label().to_owned(), setup.pages == p, f)
                })
                .collect(),
            muted,
        );
        let layout = pick(
            "browser-print-layout",
            if setup.landscape {
                say!("横"; "page")
            } else {
                say!("縦"; "page")
            }
            .to_owned(),
            [(false, say!("縦"; "page")), (true, say!("横"; "page"))]
                .into_iter()
                .map(|(landscape, label)| {
                    let f: Box<dyn Fn(&mut crate::print_setup::PrintSetup)> =
                        Box::new(move |s| s.landscape = landscape);
                    (label.to_owned(), setup.landscape == landscape, f)
                })
                .collect(),
            muted,
        );
        let mut body = col()
            .gap_2()
            .child(line(say!("ページ"; "print"), pages.into_any_element()))
            .when(setup.pages == Pages::Custom, |d| {
                d.child(line(
                    "",
                    div()
                        .id("browser-print-ranges")
                        .child(
                            Input::new(&self.ranges)
                                .small()
                                .aria_label(say!("ページの範囲")),
                        )
                        .test_support()
                        .into_any_element(),
                ))
            })
            .child(line(say!("レイアウト"), layout.into_any_element()))
            .child(
                row()
                    .id("browser-print-more")
                    .gap_1()
                    .py_1()
                    .cursor_pointer()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .hover(|s| s.text_color(theme.foreground))
                    .child(if setup.more {
                        say!("詳細設定を閉じる")
                    } else {
                        say!("詳細設定")
                    })
                    .child(
                        app_icon(if setup.more {
                            "chevron-up"
                        } else {
                            "chevron-down"
                        })
                        .small(),
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.change(|s| s.more = !s.more, window, cx)
                    }))
                    .test_support(),
            );
        if setup.more {
            let paper = pick(
                "browser-print-paper",
                setup.paper.label().to_owned(),
                Paper::ALL
                    .into_iter()
                    .map(|p| {
                        let f: Box<dyn Fn(&mut crate::print_setup::PrintSetup)> =
                            Box::new(move |s| s.paper = p);
                        (p.label().to_owned(), setup.paper == p, f)
                    })
                    .collect(),
                muted,
            );
            let per_sheet = pick(
                "browser-print-per-sheet",
                setup.per_sheet().to_string(),
                PER_SHEET
                    .into_iter()
                    .map(|n| {
                        let f: Box<dyn Fn(&mut crate::print_setup::PrintSetup)> =
                            Box::new(move |s| s.per_sheet = n);
                        (n.to_string(), setup.per_sheet() == n, f)
                    })
                    .collect(),
                muted,
            );
            let margins = pick(
                "browser-print-margins",
                setup.margins.label().to_owned(),
                Margins::ALL
                    .into_iter()
                    .map(|m| {
                        let f: Box<dyn Fn(&mut crate::print_setup::PrintSetup)> =
                            Box::new(move |s| s.margins = m);
                        (m.label().to_owned(), setup.margins == m, f)
                    })
                    .collect(),
                muted,
            );
            let scale = pick(
                "browser-print-scale",
                if setup.scale.is_some() {
                    say!("カスタム")
                } else {
                    say!("標準")
                }
                .to_owned(),
                [(false, say!("標準")), (true, say!("カスタム"))]
                    .into_iter()
                    .map(|(custom, label)| {
                        let f: Box<dyn Fn(&mut crate::print_setup::PrintSetup)> =
                            Box::new(move |s| {
                                s.scale = custom.then(|| s.scale.unwrap_or(100));
                            });
                        (label.to_owned(), setup.scale.is_some() == custom, f)
                    })
                    .collect(),
                muted,
            );
            let edges = row()
                .gap_1()
                .children(self.margins.iter().zip(Side::ALL).map(|(input, side)| {
                    col()
                        .id(SharedString::from(format!(
                            "browser-print-margin-{}",
                            side.key()
                        )))
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(side.label()),
                        )
                        .child(
                            Input::new(input)
                                .small()
                                .suffix(div().text_xs().text_color(muted).child("mm"))
                                .aria_label(side.label()),
                        )
                        .test_support()
                }));
            let backgrounds = Checkbox::new("browser-print-backgrounds")
                .label(say!("背景のグラフィック"))
                .checked(setup.backgrounds)
                .on_click(cx.listener(|this, on: &bool, window, cx| {
                    let on = *on;
                    this.change(|s| s.backgrounds = on, window, cx)
                }));
            let header = Checkbox::new("browser-print-header-footer")
                .label(say!("ヘッダーとフッター"))
                .checked(setup.header_footer)
                .on_click(cx.listener(|this, on: &bool, window, cx| {
                    let on = *on;
                    this.change(|s| s.header_footer = on, window, cx)
                }));
            body = body
                .child(line(say!("用紙サイズ"), paper.into_any_element()))
                .when(N_UP, |d| {
                    d.child(line(
                        say!("1 枚あたりのページ数"),
                        per_sheet.into_any_element(),
                    ))
                })
                .child(line(say!("余白"), margins.into_any_element()))
                .when(setup.margins == Margins::Custom, |d| {
                    d.child(line("", edges.into_any_element()))
                })
                .child(line(say!("倍率"), scale.into_any_element()))
                .when(setup.scale.is_some(), |d| {
                    d.child(line(
                        "",
                        div()
                            .id("browser-print-scale-value")
                            .child(
                                Input::new(&self.scale)
                                    .small()
                                    .suffix(div().text_xs().text_color(muted).child("%"))
                                    .aria_label(say!("倍率")),
                            )
                            .test_support()
                            .into_any_element(),
                    ))
                })
                .child(line(
                    say!("オプション"),
                    col()
                        .gap_1p5()
                        .when(HEADER_FOOTER, |d| d.child(header))
                        .child(backgrounds)
                        .into_any_element(),
                ));
        }
        body
    }
}

impl Render for PrintDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(id) = self.open else {
            return div().into_any_element();
        };
        if (self.page)(cx) != Some(id) {
            self.open = None;
            return div().into_any_element();
        }
        let theme = cx.theme().clone();
        let pdf = self.terms.read(cx).print_pdf;
        let target = |id: &'static str, icon: &str, label: &'static str, on: bool| {
            let b = button(id).icon(app_icon(icon)).label(label).small();
            if on {
                b.primary()
            } else {
                b.ghost()
            }
        };
        let preview = pdf
            .then(|| self.open.map(|id| self.preview_view(id, cx)))
            .flatten();
        let sheets = self
            .open
            .and_then(|id| self.terms.read(cx).preview(id))
            .filter(|p| pdf && !p.making && p.error.is_none())
            .map(|p| p.pages.len());
        let narrow = self
            .open
            .and_then(|id| self.terms.read(cx).page(id)?.bounds)
            .is_some_and(|b| b.size.width < gpui_kit::px(PREVIEW_SIDE_BY_SIDE));
        let stacked = pdf && narrow;
        let panel = col()
            .when(!stacked, |d| {
                d.w(gpui_kit::px(if pdf { 400. } else { 440. }))
            })
            .when(stacked, |d| d.w_full().flex_1())
            .max_w_full()
            .when(!stacked, |d| d.flex_none())
            .min_h_0()
            .when(pdf && !stacked, |d| d.h_full())
            .p_4()
            .gap_3()
            .child(
                row()
                    .gap_2()
                    .child(div().text_lg().child(say!("印刷")))
                    .child(
                        div()
                            .id("browser-print-sheets")
                            .flex_1()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .children(sheets.map(|n| say!("{n} 枚", n)))
                            .test_support(),
                    )
                    .child(feel::gloss(
                        button("browser-print-close")
                            .icon(app_icon("x"))
                            .tooltip(say!("閉じる（Esc）"))
                            .ghost()
                            .small()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.hide(cx);
                            })),
                    )),
            )
            .child(
                row()
                    .gap_1()
                    .child(feel::gloss(
                        target("browser-print-pdf", "file-down", say!("PDF に保存"), pdf).on_click(
                            cx.listener(|this, _, window, cx| this.choose(true, window, cx)),
                        ),
                    ))
                    .child(feel::gloss(
                        target("browser-print-printer", "printer", say!("プリンター"), !pdf)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.choose(false, window, cx)),
                            ),
                    )),
            )
            .when(pdf, |d| {
                d.child(
                    div().id("browser-print-name").child(
                        Input::new(&self.name)
                            .suffix(
                                div()
                                    .text_sm()
                                    .text_color(theme.muted_foreground)
                                    .child(".pdf"),
                            )
                            .aria_label(say!("ファイル名")),
                    ),
                )
            })
            .when(pdf, |d| {
                d.child(
                    div()
                        .id("browser-print-settings")
                        .flex_1()
                        .flex_shrink(1.)
                        .min_h_0()
                        .overflow_y_scrollbar()
                        .child(self.settings(cx)),
                )
            })
            .children(
                pdf.then(|| self.problem.clone().or_else(|| self.error.clone()))
                    .flatten()
                    .map(|text| {
                        div()
                            .id("browser-print-problem")
                            .text_sm()
                            .text_color(theme.danger)
                            .child(text)
                            .test_support()
                    }),
            )
            .child(
                row()
                    .gap_2()
                    .justify_end()
                    .child(feel::gloss(
                        button("browser-print-cancel")
                            .label(say!("キャンセル"))
                            .ghost()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.hide(cx);
                            })),
                    ))
                    .child(feel::gloss(
                        button("browser-print-submit")
                            .label(if pdf { say!("保存") } else { say!("印刷") })
                            .primary()
                            .disabled(pdf && self.problem.is_some())
                            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                    )),
            );
        let card = div()
            .id("browser-print")
            .key_context(crate::shell_keys::PRINT)
            .track_focus(&self.focus)
            .on_action(
                cx.listener(|this, _: &crate::shell_keys::ClosePrint, _, cx| {
                    this.hide(cx);
                }),
            )
            .on_action(
                cx.listener(|this, _: &crate::shell_keys::SubmitPrint, window, cx| {
                    this.submit(window, cx)
                }),
            )
            .occlude()
            .flex()
            .when(stacked, |d| d.flex_col())
            .max_w(relative(0.96))
            .max_h(relative(0.92))
            .when(pdf, |d| d.w(gpui_kit::px(1080.)).h(relative(0.92)))
            .overflow_hidden()
            .rounded(feel::lg())
            .border_1()
            .border_color(feel::rim(cx))
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .elevate(Elevation::High, cx)
            .children(preview.map(|p| {
                div()
                    .when(stacked, |d| d.w_full().h(relative(0.42)).flex_none())
                    .when(!stacked, |d| d.flex_1().min_w_0().h_full())
                    .child(p)
            }))
            .child(panel)
            .test_support()
            .with_animation(
                "browser-print-in",
                Animation::new(Duration::from_millis(180)).with_easing(ease_out_quint()),
                |d, t| d.opacity(0.3 + 0.7 * t).mt(gpui_kit::px(12. * (1. - t))),
            );
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme.overlay)
            .occlude()
            .child(
                div()
                    .id("browser-print-backdrop")
                    .absolute()
                    .inset_0()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.hide(cx);
                    })),
            )
            .child(card)
            .child(cover(id))
            .into_any_element()
    }
}

fn mm_text(mm: f32) -> String {
    let text = format!("{mm:.1}");
    text.strip_suffix(".0").unwrap_or(&text).to_owned()
}

fn to_ascii_digits(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '０'..='９' => char::from_u32(c as u32 - '０' as u32 + '0' as u32).unwrap_or(c),
            '．' => '.',
            '％' => '%',
            c => c,
        })
        .collect()
}

type Still = (Arc<RenderImage>, Option<Pixels>);

fn left_of(mut bounds: Bounds<Pixels>, limit: Option<Pixels>) -> Bounds<Pixels> {
    if let Some(limit) = limit {
        let room = (limit - bounds.left()).max(gpui_kit::px(0.));
        bounds.size.width = bounds.size.width.min(room);
    }
    bounds
}

pub(crate) struct ZoomBadge {
    zoom: f64,
    turn: u64,
    entering: bool,
    recent: bool,
    leaving: bool,
}

impl ZoomBadge {
    pub(crate) fn of(page: &Page) -> Option<Self> {
        page.zoom_badge().then_some(ZoomBadge {
            zoom: page.zoom,
            turn: page.zoom_turn,
            entering: page.zoom_turn == page.zoom_entered,
            recent: page.zoom_recent,
            leaving: page.zoom_leaving,
        })
    }

    pub(crate) fn render(
        self,
        still: bool,
        accent: Hsla,
        reset: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let icon = if self.zoom < 1.0 {
            "zoom-out"
        } else {
            "zoom-in"
        };
        let button = button("browser-zoom")
            .icon(app_icon(icon))
            .label(zoom_label(self.zoom))
            .tooltip(say!("100% に戻す"))
            .tooltip_placement(Placement::Top)
            .ghost()
            .small()
            .on_click(reset);
        let badge = div()
            .flex_none()
            .rounded(feel::md())
            .child(feel::gloss(button));
        if still {
            return badge
                .when(self.recent, |d| d.bg(accent.opacity(0.18)))
                .into_any_element();
        }
        let ZoomBadge {
            turn,
            entering,
            leaving,
            ..
        } = self;
        if leaving {
            return badge
                .with_animation(
                    ("browser-zoom-leave", turn as usize),
                    Animation::new(ZOOM_FADE).with_easing(ease_in_out),
                    |d, t| d.opacity(1. - t),
                )
                .into_any_element();
        }
        badge
            .with_animation(
                ("browser-zoom", turn as usize),
                Animation::new(ZOOM_SHOWN).with_easing(ease_out_quint()),
                move |d, t| {
                    let d = d.bg(accent.opacity(0.32 * (1. - t)));
                    if entering {
                        d.opacity((t * 8.).min(1.))
                    } else {
                        d
                    }
                },
            )
            .into_any_element()
    }
}

pub(crate) fn page_view(
    id: u64,
    by: EntityId,
    still: Option<Still>,
    background: Hsla,
) -> AnyElement {
    div()
        .id("browser-page")
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .bg(background)
        .children(still.map(|(shot, width)| {
            img(shot)
                .id("browser-shot")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .when_some(width, |d, width| d.w(width))
                .object_fit(ObjectFit::Fill)
                .test_support()
        }))
        .child(
            canvas(
                move |bounds, window, cx| {
                    let terms = term::shared(cx);
                    terms.update(cx, |terms, cx| terms.place_page(id, by, bounds, window, cx));
                },
                move |bounds, _, window, cx| {
                    let corners = window.rounded_corners_of(bounds);
                    let terms = term::shared(cx);
                    terms.update(cx, |terms, _| terms.round_page(id, corners, window));
                },
            )
            .size_full(),
        )
        .test_support()
        .into_any_element()
}

pub(crate) fn cover_under() -> AnyElement {
    canvas(
        |bounds, window, cx| {
            if cx.try_global::<term::SharedTerms>().is_some() {
                term::shared(cx).update(cx, |terms, _| terms.cover_area(bounds, window));
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
    .into_any_element()
}

pub(crate) fn lay_over(by: EntityId) -> AnyElement {
    canvas(
        move |bounds, window, cx| {
            if cx.try_global::<term::SharedTerms>().is_some() {
                term::shared(cx).update(cx, |terms, _| {
                    terms.lay_over_area(bounds.left(), by, window)
                });
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
    .into_any_element()
}

pub(crate) fn cover(id: u64) -> AnyElement {
    canvas(
        move |_, window, cx| {
            term::shared(cx).update(cx, |terms, _| terms.cover_page(id, window));
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_0()
    .into_any_element()
}

pub fn window_closing(window: &Window, cx: &mut App) {
    if cx.try_global::<term::SharedTerms>().is_none() {
        return;
    }
    let here = window.window_handle().window_id();
    term::shared(cx).update(cx, |terms, cx| terms.drop_engines_in(here, cx));
    crate::webview::settle();
}

pub(crate) fn loading_line(color: Hsla) -> AnyElement {
    div()
        .relative()
        .h(gpui_kit::px(2.))
        .w_full()
        .overflow_hidden()
        .child(
            div()
                .absolute()
                .top_0()
                .h_full()
                .w(relative(0.3))
                .bg(color)
                .with_animation(
                    "browser-loading",
                    Animation::new(Duration::from_millis(1100))
                        .repeat()
                        .with_easing(ease_in_out),
                    |d, t| d.left(relative(-0.3 + 1.3 * t)),
                ),
        )
        .into_any_element()
}

impl Render for BrowserPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let here = window.window_handle().window_id();
        let me = crate::ipc::here(cx);
        let (page, focus_bar) = {
            let terms = self.terms.read(cx);
            let page = terms.active_page().map(|p| {
                let elsewhere = p.elsewhere(here, me);
                (
                    p.id,
                    p.url.clone(),
                    p.title.clone(),
                    p.busy(),
                    (p.can_back, p.can_forward),
                    p.error.clone(),
                    elsewhere,
                    p.still(),
                    ZoomBadge::of(p),
                    p.focused,
                    p.task.clone(),
                )
            });
            (page, terms.focus_bar)
        };
        let Some((
            id,
            url,
            title,
            loading,
            (can_back, can_forward),
            error,
            elsewhere,
            shot,
            zoom,
            page_focused,
            task,
        )) = page
        else {
            self.sync_side(None, window, cx);
            return div().into_any_element();
        };
        let side_on = self.terms.read(cx).task_side;
        let has_task = task.is_some();
        self.sync_side(task.filter(|_| side_on), window, cx);
        let editing = crate::artifact::editing(&url);
        if page_focused && !elsewhere && !self.focus.is_focused(window) {
            self.leave_bar(window, cx);
            window.focus(&self.focus, cx);
        }
        if self.shown.as_ref() != Some(&(id, url.clone())) && !self.editing(id, window, cx) {
            let text = bar_text(&url);
            self.bar.update(cx, |bar, cx| {
                let selected = bar.focus_handle(cx).is_focused(window);
                bar.set_value(text, window, cx);
                if selected {
                    bar.select_all(window, cx);
                }
            });
            self.shown = Some((id, url.clone()));
        }
        if focus_bar {
            self.terms.update(cx, |terms, _| terms.focus_bar = false);
            self.bar.update(cx, |bar, cx| bar.focus(window, cx));
        }
        if self.terms.read(cx).show_downloads && !elsewhere {
            self.terms
                .update(cx, |terms, _| terms.show_downloads = false);
            window.activate_window();
            self.downloads
                .update(cx, |downloads, cx| downloads.show(window, cx));
        }
        let tool = |id: &'static str, icon: &str, tip: &'static str| {
            button(id)
                .icon(app_icon(icon))
                .tooltip(tip)
                .tooltip_placement(Placement::Top)
                .ghost()
                .small()
        };
        let toolbar = div()
            .id("browser-toolbar")
            .flex()
            .flex_row()
            .items_center()
            .flex_none()
            .drag_over::<ExternalText>(|style, _, _, cx| style.bg(cx.theme().primary.opacity(0.15)))
            .on_drop(cx.listener(|this, text: &ExternalText, window, cx| {
                this.go_to(text.text(), window, cx);
            }))
            .drag_over::<ExternalPaths>(crate::render::drop_tint)
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                if let Some(path) = paths.paths().first() {
                    this.go_to(&path.to_string_lossy(), window, cx);
                }
            }))
            .h_9()
            .px_2()
            .gap_0p5()
            .child(feel::gloss_when(
                can_back,
                tool("browser-back", "arrow-left", say!("戻る"))
                    .disabled(!can_back)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.step(id, Step::Back, window, cx)
                    })),
            ))
            .child(feel::gloss_when(
                can_forward,
                tool("browser-forward", "arrow-right", say!("進む"))
                    .disabled(!can_forward)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.step(id, Step::Forward, window, cx)
                    })),
            ))
            .child(feel::gloss(if loading {
                tool("browser-stop", "x", say!("読み込みを止める")).on_click(
                    cx.listener(move |this, _, window, cx| this.step(id, Step::Stop, window, cx)),
                )
            } else {
                tool("browser-reload", "rotate-cw", say!("読み込み直す")).on_click(
                    cx.listener(move |this, _, window, cx| this.step(id, Step::Reload, window, cx)),
                )
            }))
            .child(
                div()
                    .id("browser-url")
                    .flex_1()
                    .min_w_0()
                    .mx_1()
                    .capture_any_mouse_down(cx.listener(
                        move |this, event: &MouseDownEvent, window, cx| {
                            this.terms
                                .update(cx, |terms, cx| terms.take_keys_back(id, cx));
                            this.select_bar_on_up = event.button == MouseButton::Left
                                && event.click_count == 1
                                && !this.bar.read(cx).focus_handle(cx).is_focused(window);
                        },
                    ))
                    .capture_any_mouse_up(cx.listener(|this, _: &MouseUpEvent, window, cx| {
                        if std::mem::take(&mut this.select_bar_on_up)
                            && this.bar.read(cx).selected_range().is_empty()
                        {
                            this.bar.update(cx, |bar, cx| bar.select_all(window, cx));
                        }
                    }))
                    .child(
                        Input::new(&self.bar)
                            .small()
                            .aria_label("URL")
                            .on_drop_text({
                                let pane = cx.entity().downgrade();
                                move |text, window, cx| {
                                    let _ =
                                        pane.update(cx, |this, cx| this.go_to(text, window, cx));
                                }
                            }),
                    )
                    .test_support(),
            )
            .children(zoom.map(|zoom| {
                let terms = self.terms.clone();
                zoom.render(cx.reduce_motion(), theme.primary, move |_, _, cx| {
                    terms.update(cx, |terms, cx| terms.zoom_page(id, Zoom::Reset, cx))
                })
            }))
            .child(feel::gloss_when(
                is_web(&url),
                tool("browser-external", "external-link", say!("ブラウザで開く"))
                    .disabled(!is_web(&url))
                    .on_click({
                        let url = url.clone();
                        move |_, _, cx| cx.open_url(&url)
                    }),
            ))
            .children(crate::attachment_page::id_in(&url).map(|attachment| {
                feel::gloss(
                    tool(
                        "browser-attachment-app",
                        crate::attachment_page::OPEN_IN_APP_ICON,
                        tell(crate::attachment_page::OPEN_IN_APP),
                    )
                    .on_click(move |_, window, cx| {
                        let op = crate::MainOp::OpenAttachment(attachment.clone());
                        crate::open_in_place(op, window, cx)
                    }),
                )
            }))
            .children(crate::artifact::id_in(&url).map(|_| {
                feel::gloss(
                    tool(
                        "browser-artifact-edit",
                        "pencil",
                        malakt_words::tell(crate::artifact::EDIT_LABEL),
                    )
                    .selected(editing)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.terms.update(cx, |terms, cx| {
                            terms.edit_page(id, cx);
                            terms.focus_page(id, cx);
                        })
                    })),
                )
            }))
            .children(crate::artifact_history_view::toolbar_button(
                &self.history,
                cx,
            ))
            .children(crate::artifact::id_in(&url).map(|artifact| {
                feel::gloss(
                    tool(
                        "browser-artifact-download",
                        crate::artifact_save::ICON,
                        crate::artifact_save::label(),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.download_artifact(&artifact, window, cx)
                    })),
                )
            }))
            .children(
                crate::artifact::id_in(&url)
                    .filter(|_| !editing)
                    .map(|artifact| {
                        feel::gloss(
                            tool(
                                "browser-artifact-html",
                                crate::artifact_snapshot::ICON,
                                say!("HTML で保存"),
                            )
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.save_shown_page(id, &artifact, window, cx)
                                },
                            )),
                        )
                    }),
            )
            .children(crate::artifact_net_view::toolbar_button(&self.net, cx))
            .children(crate::downloads_ui::toolbar_button(&self.downloads, cx))
            .children(crate::extensions::supported(cx).then(|| {
                div().flex_none().child(
                    tool("browser-extensions", "puzzle", say!("拡張機能"))
                        .pop_menu_at(Anchor::TopRight, |menu, _, cx| {
                            crate::extensions::menu(menu, cx)
                        }),
                )
            }))
            .children(has_task.then(|| {
                feel::gloss(
                    tool("browser-task", "panel-right", say!("タスクの詳細"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.terms
                                .update(cx, |terms, cx| terms.set_task_side(!terms.task_side, cx))
                        }))
                        .selected(side_on),
                )
            }));
        let body = if let Some(error) = error {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .items_center()
                .justify_center()
                .gap_2()
                .p_4()
                .text_sm()
                .text_color(theme.danger)
                .child(div().id("browser-error").child(error).test_support())
                .child(feel::gloss(
                    button("browser-retry")
                        .icon(app_icon("rotate-cw"))
                        .label(say!("もう一度開く"))
                        .ghost()
                        .small()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.step(id, Step::Reload, window, cx)
                        })),
                ))
                .into_any_element()
        } else if elsewhere {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .items_center()
                .justify_center()
                .gap_2()
                .p_4()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(app_icon("globe").size_8())
                .child(
                    div()
                        .max_w_full()
                        .truncate()
                        .child(title.unwrap_or_else(|| url.clone().into())),
                )
                .child(feel::gloss(
                    button("browser-here")
                        .icon(app_icon("monitor"))
                        .label(say!("このウィンドウに表示"))
                        .ghost()
                        .small()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let here = window.window_handle().window_id();
                            this.terms.update(cx, |terms, cx| {
                                if let Some(page) = terms.page_mut(id) {
                                    page.host = None;
                                    page.host_shown = false;
                                    page.seen = None;
                                    page.engine = None;
                                    page.shown = false;
                                    page.window = Some(here);
                                }
                                cx.notify();
                            });
                        })),
                ))
                .into_any_element()
        } else {
            div()
                .relative()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .child(page_view(id, cx.entity_id(), shot, theme.background))
                .child(self.print.clone())
                .into_any_element()
        };
        let root = div()
            .id("browser")
            .key_context(crate::shell_keys::BROWSER)
            .track_focus(&self.focus);
        let browser = self
            .with_keys(root, cx)
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .bg(theme.background)
            .child(toolbar)
            .child(self.net.clone())
            .child(self.find.clone())
            .child(
                div()
                    .flex_none()
                    .h(gpui_kit::px(2.))
                    .w_full()
                    .when(loading, |d| d.child(loading_line(theme.primary))),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_h_0()
                            .min_w_0()
                            .child(body),
                    )
                    .child(self.history.clone()),
            )
            .child(self.downloads.clone())
            .test_support();
        let (whole, me) = (self.width.clone(), cx.entity_id());
        div()
            .relative()
            .flex()
            .flex_row()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(browser)
            .children(self.render_side(cx))
            .children(self.side_drag_layer(id, cx))
            .child(
                canvas(
                    move |bounds, _, cx| {
                        if whole.replace(bounds.size.width) != bounds.size.width {
                            cx.notify(me);
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .into_any_element()
    }
}

pub fn locked_page() -> &'static str {
    say!("ロック中はページを開けません")
}

pub fn run_tool(args: &Value, reveal: &mut bool, cx: &mut App) -> Result<Value, String> {
    let action = args
        .get("action")
        .and_then(Value::as_str)
        .ok_or("action が必要です")?;
    let tab = match args.get("tab") {
        None | Some(Value::Null) => None,
        Some(v) => Some(
            v.as_u64()
                .ok_or_else(|| format!("tab が正しくありません: {v}"))?,
        ),
    };
    let url_arg = || {
        args.get("url")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|u| !u.is_empty())
            .ok_or("url が必要です".to_owned())
    };
    let terms = term::shared(cx);
    let target = |cx: &App| -> Result<u64, String> {
        let terms = terms.read(cx);
        terms.target_page(tab).ok_or_else(|| terms.no_page(tab))
    };
    match action {
        "list" => Ok(json!({"tabs": terms.read(cx).page_rows()})),
        "open" => {
            let url = url_arg()?;
            let id = terms
                .update(cx, |terms, cx| terms.open_page_behind(url, cx))
                .ok_or(locked_page())?;
            let name = args
                .get("group")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(str::to_owned);
            let kept = terms.read(cx).group_of(id).map(|group| group.id);
            let group = match (kept, name) {
                (Some(group), _) => Some(group),
                (None, Some(name)) => {
                    terms.update(cx, |terms, cx| terms.group_tabs(vec![id], Some(name), cx))
                }
                (None, None) => None,
            };
            let terms = terms.read(cx);
            let groups: Vec<&str> = terms.groups.iter().map(|g| g.name.as_str()).collect();
            Ok(json!({"tab": id, "url": terms.place_of(url, cx), "group": group, "groups": groups}))
        }
        "show" => {
            let id = target(cx)?;
            if let Some(popup) = terms.read(cx).page(id).filter(|p| p.popup) {
                let shown = popup
                    .popup_window
                    .and_then(|w| w.update(cx, |_, window, _| window.activate_window()).ok());
                return match shown {
                    Some(()) => Ok(json!({"tab": id, "window": true})),
                    None => Err(say!("タブ {id} の小さなウィンドウを開いていません", id)),
                };
            }
            terms.update(cx, |terms, cx| terms.activate(Some(id), cx));
            *reveal = true;
            Ok(json!({"tab": id}))
        }
        "navigate" => {
            let id = target(cx)?;
            let url = url_arg()?;
            terms.update(cx, |terms, cx| terms.navigate(id, url, cx));
            cx.defer(move |cx| warm_page(id, cx));
            Ok(json!({"tab": id, "url": terms.read(cx).place_of(url, cx)}))
        }
        "back" | "forward" | "reload" => {
            let id = target(cx)?;
            let step = match action {
                "back" => Step::Back,
                "forward" => Step::Forward,
                _ => Step::Reload,
            };
            let unbuilt = terms
                .read(cx)
                .page(id)
                .filter(|p| p.engine.is_none())
                .map(|p| p.host.is_some());
            match (unbuilt, step) {
                (None, _) => {}
                (Some(true), _) => {
                    return Err(format!(
                        "タブ {id} は別のウィンドウにあるため操作できません"
                    ));
                }
                (Some(false), Step::Back) => {
                    return Err(format!("タブ {id} には戻る先がありません"));
                }
                (Some(false), Step::Forward) => {
                    return Err(format!("タブ {id} には進む先がありません"));
                }
                (Some(false), _) => cx.defer(move |cx| warm_page(id, cx)),
            }
            terms.update(cx, |terms, cx| {
                terms.error = None;
                terms.page_step(id, step, cx);
            });
            match terms.read(cx).error.clone() {
                Some(error) => Err(error.to_string()),
                None => Ok(json!({"tab": id})),
            }
        }
        "zoom_in" | "zoom_out" | "zoom_reset" => {
            let id = target(cx)?;
            let step = match action {
                "zoom_in" => Zoom::In,
                "zoom_out" => Zoom::Out,
                _ => Zoom::Reset,
            };
            terms.update(cx, |terms, cx| {
                terms.error = None;
                terms.zoom_page(id, step, cx);
            });
            let terms = terms.read(cx);
            match &terms.error {
                Some(error) => Err(error.to_string()),
                None => Ok(json!({
                    "tab": id,
                    "zoom": terms.page(id).map(|p| zoom_label(p.zoom)),
                })),
            }
        }
        "close" => {
            let id = target(cx)?;
            terms.update(cx, |terms, cx| terms.end(id, cx));
            Ok(json!({"closed": id}))
        }
        "open_external" => {
            let url = match url_arg() {
                Ok(url) => url.to_owned(),
                Err(_) => {
                    let id = target(cx)?;
                    terms
                        .read(cx)
                        .page(id)
                        .map(|p| p.url.clone())
                        .unwrap_or_default()
                }
            };
            if !is_web(&url) {
                return Err(say!("Web のページではありません: {url}", url));
            }
            cx.open_url(&url);
            Ok(json!({"opened": url}))
        }
        other => Err(format!("action が正しくありません: {other}")),
    }
}

impl Terms {
    pub(crate) fn note_page_bot(&mut self, id: u64, bot: (String, String), cx: &mut Context<Self>) {
        if self.ask_owner(cx, || term::mirror::Cmd::PageBot {
            id,
            bot: bot.clone(),
        }) {
            return;
        }
        if let Some(page) = self.page_mut(id) {
            page.bot = Some(bot);
            cx.notify();
        }
    }

    fn closable(&self, id: u64, bot: &str) -> Result<Option<Rc<dyn Engine>>, &'static str> {
        let Some(page) = self.page(id).filter(|page| page.reader.is_none()) else {
            return Err(match self.tab(id) {
                Some(_) => "ターミナルは閉じません",
                None => "このタブはありません",
            });
        };
        if page.popup {
            return Err("小さなウィンドウのページです");
        }
        if self.active == Some(id) || page.shown || page.host_shown {
            return Err("ユーザーが見ています");
        }
        if page.bot.as_ref().is_some_and(|(of, _)| of != bot) {
            return Err("ほかの bot が使っています");
        }
        if page.engine.is_none() && page.host.is_some() {
            return Err("別のウィンドウにあるため、中身を確かめられません");
        }
        Ok(page.engine.clone())
    }
}

pub fn note_bot(args: &Value, output: &str, bot: (String, String), cx: &mut App) {
    let told = serde_json::from_str::<Value>(output).ok();
    let id = told
        .as_ref()
        .and_then(|told| told.get("tab"))
        .or_else(|| args.get("tab"))
        .and_then(Value::as_u64);
    let terms = term::shared(cx);
    if let Some(id) = id {
        terms.update(cx, |terms, cx| terms.note_page_bot(id, bot, cx));
    }
}

async fn busy_reason(engine: Rc<dyn Engine>, cx: &mut gpui_kit::AsyncApp) -> Option<&'static str> {
    const UNSURE: &str = "中身を確かめられません";
    let (tx, rx) = async_channel::bounded(1);
    let asked = engine.eval(
        BUSY_CHECK,
        Box::new(move |raw: String| {
            let _ = tx.try_send(raw);
        }),
    );
    if asked.is_err() {
        return Some(UNSURE);
    }
    let mut waited = Duration::ZERO;
    let raw = loop {
        if let Ok(raw) = rx.try_recv() {
            break raw;
        }
        if waited >= READER_WAIT {
            return Some(UNSURE);
        }
        cx.background_executor().timer(READER_STEP).await;
        waited += READER_STEP;
    };
    match serde_json::from_str::<String>(&raw).as_deref() {
        Ok("") => None,
        Ok("typing") => Some(TYPING),
        Ok("playing") => Some("音や動画を再生中です"),
        _ => Some(UNSURE),
    }
}

pub(crate) async fn busy_pages(cx: &mut gpui_kit::AsyncApp) -> Option<crate::idle::Why> {
    use crate::idle::Why;
    let engines: Vec<Rc<dyn Engine>> = cx.update(|cx| {
        let terms = term::shared(cx);
        let pages = &terms.read(cx).pages;
        pages
            .iter()
            .filter_map(|page| page.engine.clone())
            .collect()
    });
    for engine in engines {
        match busy_reason(engine, cx).await {
            None => {}
            Some(why) if why == TYPING => return Some(Why::Draft),
            Some(_) => return Some(Why::Page),
        }
    }
    None
}

const TYPING: &str = "入力の途中です";

pub async fn finish_pages(
    args: &Value,
    bot: &str,
    cx: &mut gpui_kit::AsyncApp,
) -> Result<String, String> {
    let ids: Vec<u64> = args
        .get("tabs")
        .and_then(Value::as_array)
        .and_then(|tabs| tabs.iter().map(Value::as_u64).collect())
        .unwrap_or_default();
    if ids.is_empty() {
        return Err("tabs に用事の済んだタブの番号を渡してください".into());
    }
    let terms = cx.update(|cx| term::shared(cx));
    let mut closed = Vec::new();
    let mut kept = Vec::new();
    for id in ids {
        let why = match terms.read_with(cx, |terms, _| terms.closable(id, bot)) {
            Err(why) => Some(why),
            Ok(None) => None,
            Ok(Some(engine)) => busy_reason(engine, cx).await,
        };
        let why = why.or_else(|| terms.read_with(cx, |terms, _| terms.closable(id, bot).err()));
        match why {
            Some(why) => kept.push(json!({"tab": id, "why": why})),
            None => {
                terms.update(cx, |terms, cx| terms.end(id, cx));
                closed.push(id);
            }
        }
    }
    Ok(json!({"closed": closed, "kept": kept}).to_string())
}

pub async fn read_page(args: &Value, cx: &mut gpui_kit::AsyncApp) -> Result<String, String> {
    let max = args
        .get("max_chars")
        .and_then(Value::as_u64)
        .map_or(MAX_READ_CHARS, |n| (n as usize).clamp(500, MAX_READ_CHARS));
    let from = args
        .get("controls_from")
        .and_then(Value::as_u64)
        .map(|n| n as usize);
    let (id, engine, loading) = page_engine(args, cx).await?;
    wait_for_page_tools(&engine, cx).await;
    let (tx, rx) = async_channel::bounded(1);
    let late = tx.downgrade();
    let told = malakt_words::held();
    engine.read(Box::new(move |raw: String| {
        let _ = tx.try_send(Ok(told.run(|| page_part(id, &raw, loading, max, from))));
    }))?;
    drop(engine);
    let limit = cx.background_executor().timer(READER_WAIT);
    let unfinished = say!("ページを読み終わりませんでした").to_owned();
    cx.background_executor()
        .spawn(async move {
            limit.await;
            if let Some(late) = late.upgrade() {
                let _ = late.try_send(Err(unfinished));
            }
        })
        .detach();
    match rx.recv().await {
        Ok(read) => read,
        Err(_) => Err(say!("ページを読む前に、タブが閉じられました").into()),
    }
}

const SCROLL_SCRIPT: &str = r#"(() => {
  const moves = (el) => el.scrollHeight > el.clientHeight + 1 && /auto|scroll|overlay/.test(getComputedStyle(el).overflowY);
  const page = document.scrollingElement || document.documentElement;
  let box = document.elementFromPoint(innerWidth / 2, innerHeight / 2);
  while (box && box !== document.body && box !== page && !moves(box)) box = box.parentElement;
  if (!box || box === document.body || box === page) {
    const size = (el) => el.clientWidth * el.clientHeight;
    box = page.scrollHeight > page.clientHeight + 1 ? page : [...document.querySelectorAll("*")].filter(moves).sort((a, b) => size(b) - size(a))[0] || page;
  }
  const before = box.scrollTop;
  box.scrollBy({ top: __WAY__ * box.clientHeight * 0.9, behavior: "instant" });
  return JSON.stringify(box.scrollTop !== before);
})()"#;

fn click_script(control: u64) -> String {
    format!(
        r#"(() => {{
  const el = (window.__malaktControls || [])[{control} - 1];
  if (!el || !el.isConnected || el.matches(":disabled")) return "false";
  if (el.checkVisibility && !el.checkVisibility({{ opacityProperty: true, visibilityProperty: true, checkOpacity: true, checkVisibilityCSS: true }})) return "false";
  el.scrollIntoView({{ block: "center", inline: "center", behavior: "instant" }});
  const pressable = [...el.getClientRects()].some((rect) => {{
    const left = Math.max(rect.left, 0), right = Math.min(rect.right, innerWidth);
    const top = Math.max(rect.top, 0), bottom = Math.min(rect.bottom, innerHeight);
    if (right <= left || bottom <= top) return false;
    const hit = document.elementFromPoint((left + right) / 2, (top + bottom) / 2);
    return hit && el.contains(hit);
  }});
  if (!pressable) return "false";
  el.click();
  return "true";
}})()"#
    )
}

pub fn acts(args: &Value) -> bool {
    matches!(
        args.get("action").and_then(Value::as_str),
        Some("click" | "scroll")
    )
}

pub async fn act_page(args: &Value, cx: &mut gpui_kit::AsyncApp) -> Result<String, String> {
    let click = args.get("action").and_then(Value::as_str) == Some("click");
    let script = if click {
        let control = args
            .get("control")
            .and_then(Value::as_u64)
            .filter(|control| *control > 0)
            .ok_or_else(|| {
                "control に read_browser の controls の番号を渡してください".to_owned()
            })?;
        click_script(control)
    } else {
        let way = match args.get("direction").and_then(Value::as_str) {
            Some("up") => "-1",
            Some("down") => "1",
            _ => return Err("direction に up か down を渡してください".into()),
        };
        SCROLL_SCRIPT.replace("__WAY__", way)
    };
    let (id, engine, _) = page_engine(args, cx).await?;
    let done = page_answer(&engine, &script, cx).await? == Value::Bool(true);
    match (click, done) {
        (true, false) => Err(
            "その番号のリンクやボタンは画面で押せません。read_browser で読み直してください".into(),
        ),
        (true, true) => Ok(json!({"tab": id}).to_string()),
        (false, moved) => Ok(json!({"tab": id, "moved": moved}).to_string()),
    }
}

pub async fn shoot_page(args: &Value, cx: &mut gpui_kit::AsyncApp) -> Result<Vec<u8>, String> {
    let (_, engine, _) = page_engine(args, cx).await?;
    let (tx, rx) = async_channel::bounded(1);
    engine.snapshot(Box::new(move |image| {
        let _ = tx.try_send(image);
    }))?;
    let mut waited = Duration::ZERO;
    let image = loop {
        if let Ok(image) = rx.try_recv() {
            break image?;
        }
        if waited >= READER_WAIT {
            return Err(say!("ページの画像を撮れませんでした").into());
        }
        cx.background_executor().timer(READER_STEP).await;
        waited += READER_STEP;
    };
    cx.background_executor()
        .spawn(async move { png_of(&image) })
        .await
}

fn png_of(image: &RenderImage) -> Result<Vec<u8>, String> {
    let fail = || say!("ページの画像を撮れませんでした").to_owned();
    let size = image.size(0);
    let mut pixels = image.as_bytes(0).ok_or_else(fail)?.to_vec();
    pixels
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .for_each(|p| p.swap(0, 2));
    let picture = image::RgbaImage::from_raw(size.width.0 as u32, size.height.0 as u32, pixels)
        .ok_or_else(fail)?;
    let mut png = std::io::Cursor::new(Vec::new());
    picture
        .write_to(&mut png, image::ImageFormat::Png)
        .map_err(|_| fail())?;
    Ok(png.into_inner())
}

async fn page_engine(
    args: &Value,
    cx: &mut gpui_kit::AsyncApp,
) -> Result<(u64, Rc<dyn Engine>, bool), String> {
    let tab = match args.get("tab") {
        None | Some(Value::Null) => None,
        Some(v) => Some(
            v.as_u64()
                .ok_or_else(|| format!("tab が正しくありません: {v}"))?,
        ),
    };
    let terms = cx.update(|cx| term::shared(cx));
    let id = terms.read_with(cx, |terms, _| {
        terms.target_page(tab).ok_or_else(|| terms.no_page(tab))
    })?;
    let mut waited = Duration::ZERO;
    let (engine, loading) = loop {
        let (engine, loading, error, creating) = terms
            .read_with(cx, |terms, _| {
                terms.page(id).map(|p| {
                    (
                        p.engine.clone(),
                        p.loading,
                        p.error.clone(),
                        p.creating || terms.building,
                    )
                })
            })
            .ok_or(say!("ページを読む前に、タブが閉じられました"))?;
        if let Some(engine) = engine {
            break (engine, loading);
        }
        if let Some(error) = error {
            return Err(error.to_string());
        }
        if waited >= READER_WAIT {
            return Err(say!("タブ {id} のページを開けませんでした", id));
        }
        if !creating {
            cx.update(|cx| warm_page(id, cx));
        }
        cx.background_executor().timer(READER_STEP).await;
        waited += READER_STEP;
    };
    Ok((id, engine, loading))
}

pub fn page_url(args: &Value, cx: &App) -> Option<String> {
    let terms = term::shared(cx);
    let terms = terms.read(cx);
    let id = terms.target_page(args.get("tab").and_then(Value::as_u64))?;
    terms.page(id).map(|page| page.url.clone())
}

static SHOWN_CALLS: std::sync::Mutex<Vec<(String, Shown)>> = std::sync::Mutex::new(Vec::new());

#[derive(Debug, Clone)]
pub struct Shown {
    clip: Option<u64>,
    page: Option<(u64, String)>,
}

fn clip_key(conversation: &str, call: &ToolCall) -> String {
    format!("{conversation} {} {}", call.id, call.args)
}

fn fingerprint(clip: Option<&Clip>) -> u64 {
    let mut hasher = std::hash::DefaultHasher::new();
    std::hash::Hash::hash(&clip, &mut hasher);
    std::hash::Hasher::finish(&hasher)
}

fn clipboard(cx: &App) -> Option<Clip> {
    let item = cx.read_from_clipboard()?;
    match crate::ai_view::pasted_files(&item) {
        Some((mut paths, _)) if paths.len() == 1 => paths.pop().map(Clip::File),
        Some((paths, _)) if !paths.is_empty() => None,
        Some((_, images)) => images
            .into_iter()
            .next()
            .map(|(name, bytes)| Clip::Image { name, bytes }),
        None => item.text().filter(|text| !text.is_empty()).map(Clip::Text),
    }
}

pub fn show_call(conversation: &str, call: &ToolCall, cx: &App) -> Option<String> {
    let clips = page_files::clips(&call.args);
    let clip = clips.then(|| clipboard(cx));
    let tab = call.args.get("tab").and_then(Value::as_u64);
    let terms = term::shared(cx);
    let terms = terms.read(cx);
    let shown = Shown {
        clip: clip.as_ref().map(|clip| fingerprint(clip.as_ref())),
        page: terms
            .target_page(tab)
            .and_then(|id| terms.page(id).map(|page| (id, page.url.clone()))),
    };
    let key = clip_key(conversation, call);
    if let Ok(mut calls) = SHOWN_CALLS.lock() {
        calls.retain(|(asked, _)| *asked != key);
        calls.push((key, shown));
    }
    clip.map(|clip| {
        clip.map_or_else(
            || say!("クリップボードに、送れる画像・文字・ファイル 1 つがありません").into(),
            |clip| clip.described(),
        )
    })
}

pub fn shown_call(conversation: &str, call: &ToolCall) -> Option<Shown> {
    let key = clip_key(conversation, call);
    let mut calls = SHOWN_CALLS.lock().ok()?;
    let at = calls.iter().position(|(asked, _)| *asked == key)?;
    Some(calls.remove(at).1)
}

struct PageRun {
    run: u64,
    tab: u64,
    mark: u64,
    filled: page_files::Filled,
    awake: std::sync::Mutex<Option<Awake>>,
}

struct Awake {
    _held: async_channel::Sender<()>,
}

fn keep_awake(id: u64, cx: &mut gpui_kit::AsyncApp) -> Awake {
    let (held, released) = async_channel::bounded::<()>(1);
    let terms = cx.update(|cx| term::shared(cx));
    terms.update(cx, |terms, _| terms.keep_awake(id));
    cx.spawn(async move |cx| {
        let _ = released.recv().await;
        terms.update(cx, |terms, _| terms.let_sleep(id));
    })
    .detach();
    Awake { _held: held }
}

fn watch_run(held: std::sync::Arc<PageRun>, cx: &mut gpui_kit::AsyncApp) {
    let terms = cx.update(|cx| term::shared(cx));
    let poll = poll_script(held.run);
    let (id, held) = (held.tab, std::sync::Arc::downgrade(&held));
    cx.spawn(async move |cx| loop {
        cx.background_executor().timer(RUN_WATCH).await;
        let Some(held) = held.upgrade() else {
            break;
        };
        let engine = terms.read_with(cx, |terms, _| terms.page(id).and_then(|p| p.engine.clone()));
        let ended = match engine {
            Some(engine) => page_answer(&engine, &poll, cx).await.is_ok_and(|state| {
                ["gone", "error", "result"]
                    .iter()
                    .any(|key| state.get(key).is_some())
            }),
            None => true,
        };
        if ended {
            if let Ok(mut awake) = held.awake.lock() {
                awake.take();
            }
            break;
        }
    })
    .detach();
}

fn poll_script(run: u64) -> String {
    format!(
        "(() => JSON.stringify(window.__malaktWebMcp ? window.__malaktWebMcp.poll({run}) : {{ gone: true }}))()"
    )
}

static PAGE_RUNS: std::sync::Mutex<Vec<std::sync::Arc<PageRun>>> =
    std::sync::Mutex::new(Vec::new());

fn next_run() -> u64 {
    static NEXT: std::sync::LazyLock<std::sync::atomic::AtomicU64> =
        std::sync::LazyLock::new(|| {
            let since = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |since| since.as_millis() as u64);
            std::sync::atomic::AtomicU64::new(since)
        });
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

fn waited_run(run: u64) -> Option<std::sync::Arc<PageRun>> {
    let runs = PAGE_RUNS.lock().ok()?;
    runs.iter().find(|held| held.run == run).cloned()
}

fn end_run(run: u64) {
    if let Ok(mut runs) = PAGE_RUNS.lock() {
        runs.retain(|held| held.run != run);
    }
}

pub async fn call_page_tool(
    args: &Value,
    shown: Option<Shown>,
    cx: &mut gpui_kit::AsyncApp,
) -> Result<String, String> {
    let name = args
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| "name が必要です".to_owned())?;
    if let Some(run) = args.get("run").filter(|run| !run.is_null()) {
        let held = run.as_u64().and_then(waited_run).ok_or_else(|| {
            say!(
                "結果を待っているページのツールに、この run はありません: {run}",
                run
            )
        })?;
        let mut aimed = args.clone();
        aimed["tab"] = json!(held.tab);
        let (_, engine, _) = page_engine(&aimed, cx).await?;
        return page_run(name, held, engine, Duration::ZERO, cx).await;
    }
    let input = match args.get("input") {
        None | Some(Value::Null) => json!({}),
        Some(input @ Value::Object(_)) => input.clone(),
        Some(other) => return Err(format!("input が正しくありません: {other}")),
    };
    let clip = if page_files::clips(args) {
        cx.update(|cx| clipboard(cx))
    } else {
        None
    };
    let asked = shown.as_ref().and_then(|shown| shown.clip);
    if asked.is_some_and(|asked| asked != fingerprint(clip.as_ref())) {
        return Err(say!(
            "確認のあとでクリップボードが変わったので、送っていません。もう一度呼んで、確認を取り直してください"
        )
        .into());
    }
    let mut made = page_files::Made::new();
    for (tool, path) in page_files::conversions(&input) {
        let args = json!({ "path": path });
        let ran = cx.update(|cx| crate::plugins::run_tool_from_ai(&tool, &args, cx))?;
        let told = ran
            .recv()
            .await
            .map_err(|_| malakt_words::tell(malakt_plugins::run::STOPPED).to_owned())??;
        made.insert((tool, path), told);
    }
    let told = malakt_words::held();
    let filled = cx
        .background_executor()
        .spawn(async move { told.run(|| page_files::fill(&input, clip.as_ref(), &made)) })
        .await?;
    let input = &filled.input;
    let approved = shown.and_then(|shown| shown.page);
    let mut aimed = args.clone();
    if let Some((tab, _)) = &approved {
        aimed["tab"] = json!(tab);
    }
    let (id, engine, _) = page_engine(&aimed, cx).await?;
    let awake = keep_awake(id, cx);
    wait_for_page_tools(&engine, cx).await;
    if approved.is_some_and(|(_, url)| cx.update(|cx| page_url(&aimed, cx)) != Some(url)) {
        return Err(say!(
            "確認のあとでページが変わったので、送っていません。もう一度呼んで、確認を取り直してください"
        )
        .into());
    }
    let run = next_run();
    let mark = run;
    note_bot_run(id, mark, PAGE_WAIT + BOT_RUN_TAIL, cx);
    let start = format!(
        "(() => JSON.stringify(window.__malaktWebMcp ? window.__malaktWebMcp.start({}, {input}, {run}) : null))()",
        json!(name)
    );
    let mut waited = Duration::ZERO;
    let started = page_reply(&engine, &start, &mut waited, PAGE_WAIT, cx).await?;
    let run = match started {
        Some(started) => started
            .as_u64()
            .ok_or_else(|| say!("このページでは、ページのツールを呼べません").to_owned())?,
        None => run,
    };
    let mut filled = filled;
    filled.input = Value::Null;
    let held = std::sync::Arc::new(PageRun {
        run,
        tab: id,
        mark,
        filled,
        awake: std::sync::Mutex::new(Some(awake)),
    });
    PAGE_RUNS
        .lock()
        .map_err(|e| e.to_string())?
        .push(held.clone());
    watch_run(held.clone(), cx);
    page_run(name, held, engine, waited, cx).await
}

async fn page_run(
    name: &str,
    held: std::sync::Arc<PageRun>,
    engine: Rc<dyn Engine>,
    mut waited: Duration,
    cx: &mut gpui_kit::AsyncApp,
) -> Result<String, String> {
    let (run, id, mark) = (held.run, held.tab, held.mark);
    note_bot_run(id, mark, PAGE_WAIT + BOT_RUN_TAIL, cx);
    let poll = poll_script(run);
    let forget =
        format!("(() => {{ window.__malaktWebMcp && window.__malaktWebMcp.forget({run}); }})()");
    while waited < PAGE_WAIT {
        let Some(state) = page_reply(&engine, &poll, &mut waited, PAGE_WAIT, cx).await? else {
            break;
        };
        if state.get("gone").is_some() {
            end_run(run);
            note_bot_run(id, mark, BOT_RUN_TAIL, cx);
            return Ok(json!({"tab": id, "tool": name, "navigated": true}).to_string());
        }
        if let Some(error) = state.get("error").and_then(Value::as_str) {
            end_run(run);
            note_bot_run(id, mark, BOT_RUN_TAIL, cx);
            engine.eval(&forget, Box::new(|_| {}))?;
            let error = held.filled.veil(error.to_owned());
            return Err(say!("ページのツールが失敗しました: {e}", e = error));
        }
        if let Some(result) = state.get("result").and_then(Value::as_str) {
            end_run(run);
            note_bot_run(id, mark, BOT_RUN_TAIL, cx);
            engine.eval(&forget, Box::new(|_| {}))?;
            let told = page_tool_result(id, name, &held.filled.veil(result.to_owned()));
            return Ok(match &held.filled.clipboard {
                Some(sent) => with_clipboard(told, sent),
                None => told,
            });
        }
        cx.background_executor().timer(READER_STEP).await;
        waited += READER_STEP;
    }
    note_bot_run(id, mark, PAGE_WAIT + BOT_RUN_TAIL, cx);
    Ok(json!({"tab": id, "tool": name, "running": run}).to_string())
}

fn note_bot_run(id: u64, run: u64, lasts: Duration, cx: &mut gpui_kit::AsyncApp) {
    cx.update(|cx| {
        term::shared(cx).update(cx, |terms, cx| terms.note_bot_run(id, run, lasts, cx));
    });
}

async fn wait_for_page_tools(engine: &Rc<dyn Engine>, cx: &mut gpui_kit::AsyncApp) {
    let ready =
        "(() => JSON.stringify(window.__malaktWebMcp ? window.__malaktWebMcp.ready() : true))()";
    let mut waited = Duration::ZERO;
    while waited < CALL_WAIT && page_answer(engine, ready, cx).await == Ok(Value::Bool(false)) {
        cx.background_executor().timer(READER_STEP).await;
        waited += READER_STEP;
    }
}

async fn page_answer(
    engine: &Rc<dyn Engine>,
    script: &str,
    cx: &mut gpui_kit::AsyncApp,
) -> Result<Value, String> {
    let mut waited = Duration::ZERO;
    page_reply(engine, script, &mut waited, CALL_WAIT, cx)
        .await?
        .ok_or_else(|| say!("ページのツールが終わりませんでした").into())
}

async fn page_reply(
    engine: &Rc<dyn Engine>,
    script: &str,
    waited: &mut Duration,
    limit: Duration,
    cx: &mut gpui_kit::AsyncApp,
) -> Result<Option<Value>, String> {
    let (tx, rx) = async_channel::bounded::<String>(1);
    engine.eval(
        script,
        Box::new(move |raw| {
            let _ = tx.try_send(raw);
        }),
    )?;
    loop {
        match rx.try_recv() {
            Ok(raw) => return Ok(Some(decoded(&raw))),
            Err(async_channel::TryRecvError::Closed) => {
                return Err(say!("ページのツールが終わりませんでした").into())
            }
            Err(async_channel::TryRecvError::Empty) if *waited >= limit => return Ok(None),
            Err(async_channel::TryRecvError::Empty) => {
                cx.background_executor().timer(READER_STEP).await;
                *waited += READER_STEP;
            }
        }
    }
}

async fn shown_page(
    engine: &Rc<dyn Engine>,
    cx: &mut gpui_kit::AsyncWindowContext,
) -> Result<crate::artifact_snapshot::Shot, String> {
    let mut waited = Duration::ZERO;
    while waited < CALL_WAIT {
        let (tx, rx) = async_channel::bounded::<String>(1);
        engine.eval(
            crate::artifact_snapshot::POLL,
            Box::new(move |raw| {
                let _ = tx.try_send(raw);
            }),
        )?;
        cx.background_executor().timer(READER_STEP).await;
        waited += READER_STEP;
        if let Ok(raw) = rx.try_recv() {
            if let Some(shot) = crate::artifact_snapshot::shot(decoded(&raw)) {
                return shot;
            }
        }
    }
    Err(say!("ページの読み取りが終わりませんでした").into())
}

fn decoded(raw: &str) -> Value {
    match serde_json::from_str::<Value>(raw) {
        Ok(Value::String(text)) => serde_json::from_str(&text).unwrap_or(Value::Null),
        Ok(value) => value,
        Err(_) => Value::Null,
    }
}

fn with_clipboard(told: String, sent: &Value) -> String {
    let mut answer: Value = serde_json::from_str(&told).unwrap_or_default();
    answer["clipboard"] = sent.clone();
    answer.to_string()
}

pub fn page_tool_result(id: u64, name: &str, result: &str) -> String {
    let total = result.chars().count();
    if total > MAX_READ_CHARS {
        let clipped: String = result.chars().take(MAX_READ_CHARS).collect();
        return json!({"tab": id, "tool": name, "result": clipped, "truncated": total}).to_string();
    }
    let result: Value = serde_json::from_str(result).unwrap_or(Value::Null);
    json!({"tab": id, "tool": name, "result": result}).to_string()
}

pub fn opened_summary(args: &Value, output: &str) -> Option<String> {
    if args.get("action").and_then(Value::as_str) != Some("open") {
        return None;
    }
    let opened = serde_json::from_str::<Value>(output).ok()?;
    let id = opened.get("tab")?.as_u64()?;
    let url = opened
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or_default();
    Some(say!("PC のブラウザのタブ {id} で開く: {url}", id, url))
}

pub fn summary_page(summary: &str) -> Option<u64> {
    [
        "PC のブラウザのタブ ",
        "ブラウザのタブ ",
        "Open in PC browser tab ",
        "Open in browser tab ",
    ]
    .iter()
    .find_map(|before| summary.strip_prefix(before))?
    .split([' ', ':'])
    .next()?
    .parse()
    .ok()
}

pub fn pick(id: u64, cx: &mut App) {
    let terms = term::shared(cx);
    let shown = terms
        .read(cx)
        .page(id)
        .is_some_and(|page| !page.popup && page.reader.is_none());
    if shown {
        terms.update(cx, |terms, cx| terms.activate(Some(id), cx));
    }
}

pub fn warm_page(id: u64, cx: &mut App) {
    let terms = term::shared(cx);
    if terms.read(cx).is_mirror() {
        return;
    }
    warm_here(id, cx);
}

pub(crate) fn warm_here(id: u64, cx: &mut App) {
    let terms = term::shared(cx);
    let hosting = terms
        .read(cx)
        .pages
        .iter()
        .filter(|p| p.reader.is_none() && !p.popup)
        .find_map(|p| p.window);
    let window = hosting
        .and_then(|at| cx.windows().into_iter().find(|w| w.window_id() == at))
        .or_else(|| cx.active_window())
        .or_else(|| crate::recent_windows(cx).into_iter().next());
    if let Some(window) = window {
        let _ = window.update(cx, |_, window, cx| {
            terms.update(cx, |terms, cx| terms.warm(id, window, cx))
        });
    }
}

const READER_LIFE: Duration = Duration::from_secs(90);

const READER_WAIT: Duration = Duration::from_secs(40);

const READER_STEP: Duration = Duration::from_millis(50);

const READER_SETTLE: Duration = Duration::from_millis(800);

const CALL_WAIT: Duration = Duration::from_secs(60);

const BOT_RUN_TAIL: Duration = Duration::from_secs(3);

const PAGE_WAIT: Duration = Duration::from_secs(45);

const RUN_WATCH: Duration = Duration::from_secs(1);

pub async fn read_hidden(
    read: malakt_ai::page::Read,
    cx: &mut gpui_kit::AsyncApp,
) -> Result<Value, String> {
    let terms = cx.update(|cx| term::shared(cx));
    let window = cx
        .update(|cx| {
            cx.active_window()
                .or_else(|| crate::recent_windows(cx).into_iter().next())
        })
        .ok_or(say!("ウィンドウを開いていません"))?;
    let id = terms.update(cx, |terms, _| terms.open_reader(&read.url))?;
    cx.spawn({
        let terms = terms.downgrade();
        async move |cx| {
            cx.background_executor()
                .timer(READER_WAIT + READER_STEP)
                .await;
            let _ = terms.update(cx, |terms, cx| {
                terms.close_reader(id);
                cx.notify();
            });
        }
    })
    .detach();
    let result = watch_reader(&terms, window, id, &read, cx).await;
    terms.update(cx, |terms, cx| {
        terms.close_reader(id);
        cx.notify();
    });
    result
}

async fn watch_reader(
    terms: &Entity<Terms>,
    window: AnyWindowHandle,
    id: u64,
    read: &malakt_ai::page::Read,
    cx: &mut gpui_kit::AsyncApp,
) -> Result<Value, String> {
    let (tx, rx) = async_channel::unbounded::<String>();
    let mut loaded: Option<Duration> = None;
    let mut running = false;
    let mut waited = Duration::ZERO;
    while waited < READER_WAIT {
        cx.background_executor().timer(READER_STEP).await;
        waited += READER_STEP;
        let (engine, loading, error, creating) = terms
            .read_with(cx, |terms, _| {
                terms.page(id).map(|p| {
                    (
                        p.engine.clone(),
                        p.loading,
                        p.error.clone(),
                        p.creating || terms.building,
                    )
                })
            })
            .ok_or(say!("読んでいる途中で、ページが閉じられました"))?;
        if let Some(error) = error {
            return Err(error.to_string());
        }
        let Some(engine) = engine else {
            if !creating {
                window
                    .update(cx, |_, window, cx| {
                        terms.update(cx, |terms, cx| {
                            if let Some(page) = terms.page_mut(id) {
                                page.creating = true;
                            }
                            terms.create_engine(id, window, cx);
                        })
                    })
                    .map_err(|_| say!("読んでいる途中で、ウィンドウが閉じられました").to_owned())?;
            }
            continue;
        };
        if loading {
            (loaded, running) = (None, false);
            continue;
        }
        let settled = loaded.get_or_insert(Duration::ZERO);
        if *settled < READER_SETTLE {
            *settled += READER_STEP;
            continue;
        }
        if !running {
            running = true;
            engine.eval(&read.script, Box::new(|_| {}))?;
            continue;
        }
        while let Ok(raw) = rx.try_recv() {
            if let Some(page) = malakt_ai::page::parse_poll(&raw) {
                return Ok(page);
            }
        }
        let tx = tx.clone();
        engine.eval(
            malakt_ai::page::POLL,
            Box::new(move |raw| {
                let _ = tx.try_send(raw);
            }),
        )?;
    }
    Err(if loaded.is_some() {
        tell(READ_UNFINISHED).into()
    } else {
        tell(LOAD_UNFINISHED).into()
    })
}

const READ_UNFINISHED: &str = malakt_words::mark!("ページを読み終わりませんでした");
const LOAD_UNFINISHED: &str = malakt_words::mark!("ページの読み込みが終わりませんでした");

pub fn reader_timed_out(error: &str) -> bool {
    error == tell(READ_UNFINISHED) || error == tell(LOAD_UNFINISHED)
}

pub fn print_title(raw: &str) -> Option<String> {
    let title = match serde_json::from_str::<Value>(raw) {
        Ok(Value::String(title)) => title,
        _ => return None,
    };
    let title = title.trim();
    (!title.is_empty()).then(|| title.to_owned())
}

#[derive(Default)]
struct Turn(u64);

impl Turn {
    fn next(&mut self) -> u64 {
        self.0 += 1;
        self.0
    }

    fn stale(&self, turn: u64) -> bool {
        self.0 != turn
    }
}

pub fn page_text(id: u64, raw: &str, loading: bool, max: usize) -> String {
    page_part(id, raw, loading, max, None)
}

fn page_part(id: u64, raw: &str, loading: bool, max: usize, from: Option<usize>) -> String {
    let Value::Object(mut page) = decoded(raw) else {
        return json!({"tab": id, "error": say!("ページの文字を読めませんでした")}).to_string();
    };
    let text = page
        .get("text")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let total = text.chars().count();
    let clipped: String = text.chars().take(max).collect();
    page.insert("text".into(), json!(clipped));
    for list in ["controls", "tools"] {
        if page
            .get(list)
            .and_then(Value::as_array)
            .is_some_and(Vec::is_empty)
        {
            page.remove(list);
        }
    }
    page.insert("tab".into(), json!(id));
    page.insert("loading".into(), json!(loading));
    if total > max {
        page.insert("truncated".into(), json!(total));
    }
    if from.is_some() {
        for key in ["text", "selection", "tools", "truncated"] {
            page.remove(key);
        }
    }
    fit_controls(page, from.unwrap_or(1).max(1))
}

fn fit_controls(mut page: serde_json::Map<String, Value>, from: usize) -> String {
    let Some(Value::Array(mut controls)) = page.remove("controls") else {
        return Value::Object(page).to_string();
    };
    controls.drain(..(from - 1).min(controls.len()));
    let size = |page: &serde_json::Map<String, Value>| {
        Value::Object(page.clone()).to_string().chars().count()
    };
    page.insert("controls".into(), json!([]));
    page.insert("next_controls".into(), json!(from + controls.len()));
    let over = size(&page).saturating_sub(MAX_TOOL_OUTPUT_CHARS);
    if let Some(Value::String(text)) = page.get_mut("text").filter(|_| over > 0) {
        let total = text.chars().count();
        *text = text.chars().take(total.saturating_sub(over + 32)).collect();
        page.entry("truncated").or_insert(json!(total));
    }
    let mut room = MAX_TOOL_OUTPUT_CHARS.saturating_sub(size(&page));
    let fits = controls
        .iter()
        .take_while(
            |control| match room.checked_sub(control.to_string().chars().count() + 1) {
                Some(left) => {
                    room = left;
                    true
                }
                None => false,
            },
        )
        .count();
    if fits == controls.len() {
        page.remove("next_controls");
    } else {
        page.insert("next_controls".into(), json!(from + fits));
    }
    controls.truncate(fits);
    page.insert("controls".into(), Value::Array(controls));
    Value::Object(page).to_string()
}

pub fn ai_place(cx: &App) -> Option<String> {
    let terms = cx.try_global::<term::SharedTerms>()?.0.read(cx);
    let page = terms.active_page()?;
    Some(format!(
        "ユーザーはアプリ内ブラウザでタブ {}「{}」（{}）を見ています。ページの中身が要るときは {READ_TOOL} で読めます。",
        page.id,
        page.title.as_deref().unwrap_or(""),
        page.url
    ))
}

pub fn profile_dir() -> PathBuf {
    crate::database_path()
        .parent()
        .map(|dir| dir.join("browser"))
        .unwrap_or_else(|| PathBuf::from("browser"))
}

#[cfg(target_os = "macos")]
fn mac_dirs() -> Vec<PathBuf> {
    let Some(home) = dirs::home_dir() else {
        return Vec::new();
    };
    let lib = home.join("Library");
    let mut names = vec![crate::APP_ID.to_owned()];
    if let Some(name) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.file_name().map(|n| n.to_string_lossy().into_owned()))
    {
        names.push(name);
    }
    let profile = crate::profiles::current_id();
    if !profile.is_empty() {
        let store = uuid_text(crate::profiles::data_store_of(&profile));
        return names
            .iter()
            .map(|name| {
                lib.join("WebKit")
                    .join(name)
                    .join("WebsiteDataStore")
                    .join(&store)
            })
            .collect();
    }
    names
        .iter()
        .flat_map(|name| {
            [
                lib.join("WebKit").join(name),
                lib.join("HTTPStorages").join(name),
                lib.join("Caches").join(name).join("WebKit"),
            ]
        })
        .collect()
}

#[cfg(target_os = "macos")]
fn uuid_text(bytes: [u8; 16]) -> String {
    let hex: String = bytes.iter().map(|b| format!("{b:02X}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

pub fn dir_size(dir: &std::path::Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .map(|entry| match entry.file_type() {
            Ok(kind) if kind.is_dir() => dir_size(&entry.path()),
            Ok(kind) if kind.is_file() => entry.metadata().map_or(0, |m| m.len()),
            _ => 0,
        })
        .sum()
}

pub fn usage() -> u64 {
    #[cfg(target_os = "macos")]
    {
        mac_dirs().iter().map(|d| dir_size(d)).sum()
    }
    #[cfg(not(target_os = "macos"))]
    {
        dir_size(&profile_dir())
    }
}

fn remove_profile() -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let dirs = mac_dirs();
    #[cfg(not(target_os = "macos"))]
    let dirs = [profile_dir()];
    let mut failed = Vec::new();
    for dir in dirs.iter().filter(|d| d.exists()) {
        if let Err(e) = remove_own(dir) {
            failed.push(format!("{}: {e}", dir.display()));
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(failed.join(say!("、")))
    }
}

fn remove_own(dir: &std::path::Path) -> std::io::Result<()> {
    let keep_stores = cfg!(target_os = "macos")
        && crate::profiles::current_id().is_empty()
        && dir.join("WebsiteDataStore").exists();
    if !keep_stores {
        return std::fs::remove_dir_all(dir);
    }
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_name() == "WebsiteDataStore" {
            continue;
        }
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            std::fs::remove_dir_all(&path)?;
        } else {
            std::fs::remove_file(&path)?;
        }
    }
    Ok(())
}

pub fn count_usage(cx: &mut App) {
    let terms = term::shared(cx);
    cx.spawn(async move |cx| {
        let size = cx.background_executor().spawn(async { usage() }).await;
        terms.update(cx, |terms, cx| {
            terms.usage = Some(size);
            cx.notify();
        });
    })
    .detach();
}

pub type Frames = HashMap<WindowId, u64>;

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{
        file_url, host, is_web, normalize, opens_inside, page_part, page_text, page_tool_result,
        NewWindows, Opens, WindowHint, MAX_READ_CHARS, MAX_TOOL_OUTPUT_CHARS, SEARCH,
    };

    const LINK: &str = "https://ij8nrifm.example/a";
    const PAGE: u64 = 1;

    #[gpui_kit::test]
    fn a_link_that_is_not_a_web_page_opens_in_its_own_app(cx: &mut gpui_kit::TestAppContext) {
        let url = gpui_kit::SharedString::from("mailto:q7xk2mvp@ij8nrifm.example");
        let window = cx.add_empty_window();
        window.update(|window, cx| {
            super::on_link(&url, &gpui_kit::ClickEvent::default(), window, cx)
        });
        assert_eq!(cx.opened_url().as_deref(), Some(url.as_ref()));
    }

    #[gpui_kit::test]
    fn each_conversation_keeps_the_clipboard_it_was_asked_about(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| crate::init(malakt_core::Store::open_in_memory().unwrap(), cx));
        let call = super::ToolCall {
            id: "h5nq2bfa".into(),
            name: "call_page_tool".into(),
            args: serde_json::json!({
                "name": "q7xk2mvp",
                "input": {"k3vb8wza": {"$clipboard": true, "as": "text"}},
            }),
        };
        for (conversation, text) in [("m3vd8wpa", "w3nd8kfa"), ("p2hw7ncv", "z8gm4pnd")] {
            cx.update(|cx| {
                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text.into()));
                super::show_call(conversation, &call, cx);
            });
        }
        for (conversation, text) in [("m3vd8wpa", "w3nd8kfa"), ("p2hw7ncv", "z8gm4pnd")] {
            let copied = super::Clip::Text(text.into());
            let shown = super::shown_call(conversation, &call).unwrap();
            assert_eq!(shown.clip, Some(super::fingerprint(Some(&copied))));
            assert!(super::shown_call(conversation, &call).is_none());
        }
    }

    #[test]
    fn a_read_page_lists_its_tools_only_when_it_has_some() {
        let read = |tools: serde_json::Value| {
            let raw = serde_json::json!({"text": "", "tools": tools}).to_string();
            let page = page_text(PAGE, &raw, false, MAX_READ_CHARS);
            serde_json::from_str::<serde_json::Value>(&page).unwrap()
        };
        assert!(read(serde_json::json!([])).get("tools").is_none());
        let tools = serde_json::json!([{"name": "q7xk2mvp"}]);
        assert_eq!(read(tools.clone())["tools"], tools);
    }

    #[test]
    fn a_page_tool_result_is_given_as_json_and_cut_when_too_long() {
        let answer = |result: &str| {
            let told = page_tool_result(PAGE, "q7xk2mvp", result);
            serde_json::from_str::<serde_json::Value>(&told).unwrap()
        };
        assert_eq!(answer(r#"{"a":1}"#)["result"]["a"], 1);
        let fits = "1".repeat(MAX_READ_CHARS);
        assert!(answer(&fits).get("truncated").is_none());
        let long = "1".repeat(MAX_READ_CHARS + 1);
        assert_eq!(answer(&long)["truncated"], MAX_READ_CHARS + 1);
    }

    #[test]
    fn a_tab_opened_by_the_bot_is_found_from_its_line_in_both_languages() {
        let args = serde_json::json!({"action": "open"});
        let output = serde_json::json!({"tab": 12, "url": LINK}).to_string();
        for lang in [malakt_words::Lang::Ja, malakt_words::Lang::En] {
            let line = malakt_words::within(lang, || super::opened_summary(&args, &output));
            assert_eq!(super::summary_page(&line.unwrap()), Some(12));
        }
    }

    #[test]
    fn a_new_window_asked_by_the_page_opens_in_a_tab() {
        let mut asks = NewWindows::default();
        assert_eq!(asks.asked(PAGE, LINK, Instant::now()), Opens::Tab);
    }

    #[test]
    fn the_echo_of_a_middle_click_is_dropped() {
        let now = Instant::now();
        let mut asks = NewWindows::default();
        asks.opened_popup(LINK, now);
        assert_eq!(asks.asked(PAGE, LINK, now), Opens::Nothing);
        assert_eq!(asks.asked(PAGE, LINK, now), Opens::Tab);
        asks.opened_popup(LINK, now);
        assert_eq!(
            asks.asked(PAGE, LINK, now + Duration::from_secs(2)),
            Opens::Tab
        );
    }

    #[test]
    fn a_shift_click_opens_a_window() {
        let now = Instant::now();
        let mut asks = NewWindows::default();
        asks.hint(PAGE, WindowHint::Pressed, now);
        assert_eq!(
            asks.asked(
                PAGE,
                "https://ij8nrifm.example/redirect?to=a",
                now + Duration::from_millis(300)
            ),
            Opens::Window
        );
        assert_eq!(asks.asked(PAGE, LINK, now), Opens::Tab, "1 回だけ");
        asks.hint(PAGE, WindowHint::Pressed, now);
        assert_eq!(
            asks.asked(PAGE, LINK, now + Duration::from_secs(2)),
            Opens::Tab
        );
        asks.hint(PAGE, WindowHint::Pressed, now);
        assert_eq!(asks.asked(PAGE, "file:///C:/a.html", now), Opens::Tab);
    }

    #[test]
    fn a_new_press_on_the_page_forgets_the_shift_click() {
        let now = Instant::now();
        let mut asks = NewWindows::default();
        asks.hint(PAGE, WindowHint::Pressed, now);
        asks.page_pressed(PAGE + 1);
        asks.page_pressed(PAGE);
        assert_eq!(asks.asked(PAGE, LINK, now), Opens::Tab);
    }

    #[test]
    fn a_hint_from_one_page_does_not_open_a_window_for_another() {
        let now = Instant::now();
        let mut asks = NewWindows::default();
        asks.hint(PAGE, WindowHint::Menu(Some(LINK.into())), now);
        asks.hint(PAGE, WindowHint::Pressed, now);
        assert_eq!(asks.asked(PAGE + 1, LINK, now), Opens::Tab);
        assert_eq!(asks.asked(PAGE, LINK, now), Opens::Window);
    }

    #[test]
    fn the_same_link_pressed_again_opens_again() {
        let now = Instant::now();
        let mut asks = NewWindows::default();
        for _ in 0..2 {
            asks.hint(PAGE, WindowHint::Pressed, now);
            assert_eq!(asks.asked(PAGE, LINK, now), Opens::Window);
        }
    }

    #[test]
    fn open_in_new_window_from_the_menu_opens_a_window() {
        let now = Instant::now();
        let mut asks = NewWindows::default();
        asks.hint(PAGE, WindowHint::Menu(Some(LINK.into())), now);
        assert_eq!(
            asks.asked(PAGE, "https://ij8nrifm.example/other", now),
            Opens::Tab
        );
        assert_eq!(
            asks.asked(PAGE, LINK, now + Duration::from_secs(10)),
            Opens::Window
        );
        assert_eq!(asks.asked(PAGE, LINK, now), Opens::Tab, "1 回だけ");
        asks.hint(PAGE, WindowHint::Menu(Some(LINK.into())), now);
        asks.hint(PAGE, WindowHint::Menu(None), now);
        assert_eq!(asks.asked(PAGE, LINK, now), Opens::Tab);
    }

    #[test]
    fn what_is_typed_becomes_a_place() {
        assert_eq!(normalize("github.com"), "https://github.com");
        assert_eq!(normalize(" https://a.example/x "), "https://a.example/x");
        assert_eq!(normalize("localhost:3000"), "http://localhost:3000");
        assert_eq!(normalize(""), "about:blank");
        assert_eq!(normalize("rust gpui"), format!("{SEARCH}rust+gpui"));
        assert_eq!(normalize("うの"), format!("{SEARCH}%E3%81%86%E3%81%AE"));
        let page = crate::attachment_page::page_url("q7xk2mvp", "q7xk2mvp.pdf");
        assert_eq!(normalize(&page), page);
        assert_eq!(normalize("http://attachment.aq7xk2mvp/q7xk2mvp.pdf"), page);
    }

    #[test]
    fn a_local_file_becomes_a_file_url() {
        let home = std::path::Path::new("/home/me");
        let url = |text: &str| file_url(text, Some(home));
        let same = "file:///C:/Users/me/Downloads/shift.html";
        assert_eq!(normalize(same), same);
        assert_eq!(
            url("FILE:///C:/a.html").as_deref(),
            Some("file:///C:/a.html")
        );
        assert_eq!(
            url("file://C:/a.html").as_deref(),
            Some("file:///C:/a.html")
        );
        assert_eq!(url("file:/C:/a.html").as_deref(), Some("file:///C:/a.html"));
        assert_eq!(url("file:C:\\a.html").as_deref(), Some("file:///C:/a.html"));
        assert_eq!(
            url("file://localhost/etc/hosts").as_deref(),
            Some("file:///etc/hosts")
        );
        assert_eq!(
            url("file://nas/share/a.html").as_deref(),
            Some("file://nas/share/a.html")
        );
        assert_eq!(
            url("file:///a%20b.html").as_deref(),
            Some("file:///a%20b.html")
        );
        assert_eq!(
            url("file:///localhost/a.html").as_deref(),
            Some("file:///localhost/a.html")
        );
        assert_eq!(url("file://"), None);
        assert_eq!(
            url("C:\\Users\\me\\Downloads\\shift.html").as_deref(),
            Some(same)
        );
        assert_eq!(url("c:/a.html").as_deref(), Some("file:///c:/a.html"));
        assert_eq!(
            url("\"C:\\My Docs\\予定 #1.html\"").as_deref(),
            Some("file:///C:/My%20Docs/%E4%BA%88%E5%AE%9A%20%231.html")
        );
        assert_eq!(
            url("\\\\nas\\share\\a b.html").as_deref(),
            Some("file://nas/share/a%20b.html")
        );
        assert_eq!(url("/etc/hosts").as_deref(), Some("file:///etc/hosts"));
        assert_eq!(url("~/a.html").as_deref(), Some("file:///home/me/a.html"));
        assert_eq!(
            file_url("~\\a.html", Some(std::path::Path::new("C:\\Users\\me"))).as_deref(),
            Some("file:///C:/Users/me/a.html")
        );
        assert_eq!(file_url("~/a.html", None), None);
        for other in [
            "github.com",
            "localhost:3000",
            "//a.example/x",
            "a/b",
            "C:",
            "rust gpui",
        ] {
            assert_eq!(url(other), None, "{other}");
        }
        assert!(opens_inside(same));
        assert!(opens_inside("https://a.example"));
        assert!(!opens_inside("mailto:a@ij8nrifm.example"));
        assert!(!is_web(same));
    }

    #[test]
    fn the_host_is_shown_without_the_rest() {
        assert_eq!(host("https://github.com/a/b?c"), Some("github.com"));
        assert_eq!(
            host("https://user@ij8nrifm.example:8080/"),
            Some("ij8nrifm.example:8080")
        );
        assert_eq!(host("about:blank"), None);
        assert!(is_web("HTTPS://x.example"));
        assert!(!is_web("malakt-mahoz://task/1"));
    }

    #[test]
    fn the_zoom_moves_one_level_at_a_time() {
        use super::{zoom_label, zoom_step, Zoom};
        assert_eq!(zoom_step(1.0, Zoom::In), 1.1);
        assert_eq!(zoom_step(1.0, Zoom::Out), 0.9);
        assert_eq!(zoom_step(1.25, Zoom::Reset), 1.0);
        assert_eq!(zoom_step(5.0, Zoom::In), 5.0);
        assert_eq!(zoom_step(0.25, Zoom::Out), 0.25);
        assert_eq!(zoom_step(1.2, Zoom::In), 1.25);
        assert_eq!(zoom_step(1.2, Zoom::Out), 1.1);
        assert_eq!(zoom_label(0.67), "67%");
        assert_eq!(zoom_label(1.1), "110%");
        assert_eq!(Zoom::parse("zoom:in"), Some(Zoom::In));
        assert_eq!(Zoom::parse("zoom:reset"), Some(Zoom::Reset));
        assert_eq!(Zoom::parse("focus"), None);
    }

    #[test]
    fn every_control_of_a_long_page_can_be_read_within_one_tool_result() {
        let controls: Vec<_> = (1..=600)
            .map(|n| serde_json::json!({"control": n, "kind": "link", "text": "w".repeat(80)}))
            .collect();
        for text in ["q7xk2mvp".to_owned(), "q\n".repeat(MAX_READ_CHARS)] {
            let raw = serde_json::json!({"url": "https://a", "title": "A", "selection": "", "text": text, "controls": controls})
                .to_string();
            let mut seen = Vec::new();
            let mut from = None;
            loop {
                let out = page_part(3, &raw, false, MAX_READ_CHARS, from);
                assert!(out.chars().count() <= MAX_TOOL_OUTPUT_CHARS);
                let out: serde_json::Value = serde_json::from_str(&out).unwrap();
                let numbers = out["controls"].as_array().unwrap();
                seen.extend(numbers.iter().map(|c| c["control"].as_u64().unwrap()));
                let Some(next) = out["next_controls"].as_u64() else {
                    break;
                };
                assert!(from.is_none_or(|from| next as usize > from));
                from = Some(next as usize);
            }
            assert_eq!(seen, (1..=600).collect::<Vec<_>>());
        }
    }

    #[test]
    fn the_page_text_is_clipped_for_the_ai() {
        let raw = serde_json::to_string(
            &serde_json::json!({"url": "https://a", "title": "A", "selection": "", "text": "ある名前は"})
                .to_string(),
        )
        .unwrap();
        let out: serde_json::Value = serde_json::from_str(&page_text(3, &raw, false, 3)).unwrap();
        assert_eq!(out["text"], "ある名");
        assert_eq!(out["truncated"], 5);
        assert_eq!(out["tab"], 3);
        let out: serde_json::Value = serde_json::from_str(&page_text(3, "null", false, 3)).unwrap();
        assert!(out["error"].is_string());
    }

    #[test]
    fn web_and_file_places_open_inside() {
        use super::is_file;
        assert!(is_web("https://ij8nrifm.example/"));
        assert!(is_web("HTTP://ij8nrifm.example/"));
        assert!(!is_web("file:///q7xk2mvp.html"));
        assert!(is_file("file:///q7xk2mvp.html"));
        assert!(!is_file("https://ij8nrifm.example/"));
        assert!(opens_inside("file:///q7xk2mvp.html"));
        assert!(opens_inside(&crate::artifact::page_url("q7xk2mvp")));
        assert!(opens_inside(&crate::attachment_page::page_url(
            "q7xk2mvp",
            "q7xk2mvp.png"
        )));
        assert!(!opens_inside("mailto:q7xk2mvp@ij8nrifm.example"));
    }

    #[test]
    fn a_blank_page_shows_an_empty_url_bar() {
        use super::{bar_text, BLANK};
        assert_eq!(bar_text(BLANK), "");
        assert_eq!(bar_text(LINK), LINK);
    }

    #[test]
    fn only_one_hundred_percent_is_the_actual_size() {
        use super::is_actual_size;
        assert!(is_actual_size(1.0));
        assert!(!is_actual_size(1.1));
        assert!(!is_actual_size(0.9));
    }

    #[test]
    fn millimetres_drop_a_zero_fraction() {
        use super::mm_text;
        assert_eq!(mm_text(10.0), "10");
        assert_eq!(mm_text(12.5), "12.5");
    }

    #[test]
    fn full_width_digits_are_read_as_digits() {
        use super::to_ascii_digits;
        assert_eq!(to_ascii_digits("１２．５％"), "12.5%");
        assert_eq!(to_ascii_digits("1-3"), "1-3");
    }

    #[test]
    fn the_print_title_is_the_trimmed_title_the_page_gives() {
        use super::print_title;
        assert_eq!(print_title(r#"" ニャーニ ""#).as_deref(), Some("ニャーニ"));
        assert_eq!(print_title(r#""""#), None);
        assert_eq!(print_title("null"), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_uuid_is_written_in_groups() {
        use super::uuid_text;
        let bytes = [
            0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef, 0x01, 0x23, 0x45, 0x67, 0x89, 0xab,
            0xcd, 0xef,
        ];
        assert_eq!(uuid_text(bytes), "01234567-89AB-CDEF-0123-456789ABCDEF");
    }

    #[test]
    fn the_size_of_a_folder_adds_up_every_file_inside() {
        use super::dir_size;
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a"), vec![0u8; 100]).unwrap();
        std::fs::create_dir(dir.path().join("q7xk2mvp")).unwrap();
        std::fs::write(dir.path().join("q7xk2mvp").join("b"), vec![0u8; 50]).unwrap();
        assert_eq!(dir_size(dir.path()), 150);
    }

    #[test]
    fn an_older_turn_is_stale() {
        use super::Turn;
        let mut turn = Turn::default();
        let first = turn.next();
        assert!(!turn.stale(first));
        let second = turn.next();
        assert!(turn.stale(first));
        assert!(!turn.stale(second));
    }
}
