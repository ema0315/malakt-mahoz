use malakt_words::say;
use std::time::Duration;

use gpui_kit::{
    px, AnyWindowHandle, App, Bounds, Context, EntityId, Global, Pixels, SharedString, Window,
    WindowBounds,
};
use malakt_core::view::{KeptFilters, Sort, Tab};
use malakt_core::Status;
use serde::{Deserialize, Serialize};

use crate::db;
use crate::ipc::{self, ViewRef};
use crate::state::{MainView, Nav};

pub(crate) const SETTING: &str = malakt_core::view::WINDOWS_SETTING;

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowState {
    pub nav: String,
    pub closed_tab: bool,
    pub others_tab: bool,
    pub q: String,
    pub status: Option<Status>,
    pub assignee: String,
    pub my_role: Option<String>,
    pub priority: Option<String>,
    pub category: Option<String>,
    pub time: Option<String>,
    pub workspace: String,
    pub sort: String,
    pub descending: bool,
    pub list_open: Vec<String>,
    pub due_mine: bool,
    pub panel: Option<String>,
    pub collapsed: Vec<String>,
    pub sidebar_hidden: bool,
    pub bots_folded: bool,
    pub bounds: Option<[f32; 4]>,
    pub maximized: bool,
    pub on_top: bool,
    pub layout: Option<String>,
    pub primary: u32,
    pub panes: Vec<(u32, WindowState)>,
    pub bot: Option<String>,
    pub bot_chat: Option<String>,
    pub term: bool,
    pub chats: bool,
    pub task: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub picking: bool,
}

impl WindowState {
    fn filters(&self) -> KeptFilters {
        KeptFilters {
            status: self.status,
            assignee: self.assignee.clone(),
            my_role: self.my_role.clone(),
            priority: self.priority.clone(),
            category: self.category.clone(),
            time: self.time.clone(),
            workspace: self.workspace.clone(),
        }
    }

    fn set_filters(&mut self, filters: KeptFilters) {
        self.status = filters.status;
        self.assignee = filters.assignee;
        self.my_role = filters.my_role;
        self.priority = filters.priority;
        self.category = filters.category;
        self.time = filters.time;
        self.workspace = filters.workspace;
    }

    pub fn window_bounds(&self, cx: &App) -> Option<WindowBounds> {
        let [x, y, w, h] = self.bounds?;
        let bounds = Bounds::new(gpui_kit::point(px(x), px(y)), gpui_kit::size(px(w), px(h)));
        let on_screen = |screen: Bounds<Pixels>| {
            let seen = screen.intersect(&bounds);
            seen.size.width >= px(120.) && seen.size.height >= px(80.)
        };
        let displays = cx.displays();
        if w < 200.
            || h < 200.
            || !(displays.is_empty() || displays.iter().any(|d| on_screen(d.bounds())))
        {
            return None;
        }
        Some(if self.maximized {
            WindowBounds::Maximized(bounds)
        } else {
            WindowBounds::Windowed(bounds)
        })
    }
}

type WhenFront = Box<dyn FnOnce(&mut App)>;

#[derive(Default)]
struct Sessions {
    windows: Vec<(ViewRef, WindowState)>,
    quitting: bool,
    main: Option<(EntityId, AnyWindowHandle)>,
    tucked: Vec<AnyWindowHandle>,
    unsaved: bool,
    waiting: bool,
    behind: Vec<u64>,
    filters: Option<KeptFilters>,
    when_front: Vec<WhenFront>,
}

pub(crate) const SAVE_EVERY: Duration = Duration::from_secs(5 * 60);

impl Global for Sessions {}

pub fn saved(cx: &App) -> Vec<WindowState> {
    if let Some(sessions) = cx.try_global::<Sessions>() {
        if !sessions.windows.is_empty() {
            return sessions.windows.iter().map(|(_, s)| s.clone()).collect();
        }
    }
    stored(cx)
}

pub fn stored(cx: &App) -> Vec<WindowState> {
    let saved = db::shared(cx).read(cx).store.setting(SETTING);
    match saved {
        Ok(Some(json)) => serde_json::from_str(&json).unwrap_or_default(),
        _ => Vec::new(),
    }
}

pub fn quitting(cx: &mut App) {
    crate::keep_typed_everywhere(cx);
    crate::remote::stop(cx);
    crate::db::close_open_mark(cx);
    if let Some(terms) = cx.try_global::<crate::term::SharedTerms>() {
        terms.0.clone().update(cx, |terms, cx| terms.close_all(cx));
    }
    crate::ai::kill_all(cx);
    if !malakt_ai::shell::wait_for_wsl_ends(malakt_ai::shell::WSL_ENDING_WAIT) {
        eprintln!(
            "{}",
            say!("WSL の中で動いていたプロセスが止まり切る前にアプリを閉じます")
        );
    }
    crate::ai::clear_staged(cx);
    let _held = crate::mcp::quitting();
    cx.default_global::<Sessions>().quitting = true;
    if cx.default_global::<Sessions>().unsaved {
        save(cx);
    }
    crate::ai::flush(cx);
}

pub(crate) fn set_main(view: EntityId, window: AnyWindowHandle, cx: &mut App) -> bool {
    if ipc::is_child(cx) {
        return false;
    }
    let sessions = cx.default_global::<Sessions>();
    if sessions.main.is_some() {
        return false;
    }
    sessions.main = Some((view, window));
    true
}

pub fn main_window(cx: &App) -> Option<AnyWindowHandle> {
    cx.try_global::<Sessions>()
        .and_then(|sessions| sessions.main)
        .map(|(_, window)| window)
}

pub fn tuck(windows: Vec<AnyWindowHandle>, cx: &mut App) -> Vec<AnyWindowHandle> {
    let sessions = cx.default_global::<Sessions>();
    if !sessions.tucked.is_empty() {
        return Vec::new();
    }
    sessions.tucked = windows;
    sessions.tucked.clone()
}

pub fn untuck(cx: &mut App) -> Vec<AnyWindowHandle> {
    let open = cx.windows();
    let tucked = std::mem::take(&mut cx.default_global::<Sessions>().tucked);
    tucked.into_iter().filter(|w| open.contains(w)).collect()
}

pub fn wait_behind(proc: u64, cx: &mut App) {
    cx.default_global::<Sessions>().behind.push(proc);
    cx.spawn(async move |cx| loop {
        cx.background_executor()
            .timer(Duration::from_millis(500))
            .await;
        let waiting = cx.update(|cx| {
            if !cx.default_global::<Sessions>().behind.contains(&proc) {
                return false;
            }
            if ipc::host::exited(proc, cx) {
                behind_done(proc, cx);
                return false;
            }
            true
        });
        if !waiting {
            break;
        }
    })
    .detach();
}

pub fn when_main_front(then: impl FnOnce(&mut App) + 'static, cx: &mut App) {
    cx.default_global::<Sessions>()
        .when_front
        .push(Box::new(then));
    front_if_ready(cx);
}

fn behind_done(proc: u64, cx: &mut App) {
    let sessions = cx.default_global::<Sessions>();
    let before = sessions.behind.len();
    sessions.behind.retain(|p| *p != proc);
    if sessions.behind.len() != before {
        front_if_ready(cx);
    }
}

fn front_if_ready(cx: &mut App) {
    let sessions = cx.default_global::<Sessions>();
    if !sessions.behind.is_empty() {
        return;
    }
    let then = std::mem::take(&mut sessions.when_front);
    if let Some(main) = main_window(cx) {
        if main
            .update(cx, |_, window, _| window.activate_window())
            .is_err()
        {
            return;
        }
    }
    cx.activate(true);
    for then in then {
        then(cx);
    }
}

pub fn keeps_sidebar(window: AnyWindowHandle, cx: &App) -> bool {
    match main_window(cx) {
        Some(main) => main == window,
        None => !ipc::is_child(cx),
    }
}

pub fn main_closed(cx: &mut App) -> bool {
    let main = cx.default_global::<Sessions>().main;
    main.is_some_and(|(_, window)| !cx.windows().contains(&window))
}

pub fn is_quitting(cx: &mut App) -> bool {
    cx.default_global::<Sessions>().quitting
}

pub(crate) fn save_soon(cx: &mut App) {
    if ipc::is_child(cx) {
        return;
    }
    let sessions = cx.default_global::<Sessions>();
    sessions.unsaved = true;
    if std::mem::replace(&mut sessions.waiting, true) {
        return;
    }
    cx.spawn(async move |cx| {
        cx.background_executor().timer(SAVE_EVERY).await;
        cx.update(|cx| {
            let sessions = cx.default_global::<Sessions>();
            sessions.waiting = false;
            if sessions.unsaved {
                save(cx);
            }
            crate::ai::flush(cx);
        });
    })
    .detach();
}

fn save(cx: &mut App) {
    if ipc::is_child(cx) {
        return;
    }
    cx.default_global::<Sessions>().unsaved = false;
    let outside = db::shared(cx).read(cx).store.kept_filters().ok();
    let sessions = cx.default_global::<Sessions>();
    let mut states: Vec<WindowState> = sessions
        .windows
        .iter()
        .map(|(_, state)| state.clone())
        .collect();
    if let Some(first) = states.first_mut() {
        let own = first.filters();
        if let Some(outside) = outside.filter(|_| sessions.filters.as_ref() == Some(&own)) {
            first.set_filters(outside);
        }
        sessions.filters = Some(own);
    }
    let json = serde_json::to_string(&states).unwrap_or_default();
    let result = db::shared(cx).update(cx, |db, _| db.store.set_setting(SETTING, Some(&json)));
    if let Err(error) = result {
        eprintln!(
            "{}",
            say!("画面の状態を保存できませんでした: {error}", error)
        );
    }
}

pub(crate) fn take_from_child(note: &serde_json::Value, from: u64, cx: &mut App) -> bool {
    if note.get("behind").is_some() {
        behind_done(from, cx);
        return true;
    }
    if let Some(sent) = note.get("session") {
        let view = sent
            .get("view")
            .and_then(|v| serde_json::from_value::<ViewRef>(v.clone()).ok());
        let state = sent
            .get("state")
            .and_then(|v| serde_json::from_value::<WindowState>(v.clone()).ok());
        match (view, state) {
            (Some(view), Some(state)) if view.proc == from => remember(view, state, cx),
            _ => eprintln!("{}", say!("別のウィンドウの画面の状態を読めませんでした")),
        }
        return true;
    }
    if let Some(view) = note.get("session_closed") {
        match serde_json::from_value::<ViewRef>(view.clone()) {
            Ok(view) if view.proc == from => forget(|v| *v == view, cx),
            _ => eprintln!("{}", say!("閉じた別のウィンドウを読めませんでした")),
        }
        return true;
    }
    false
}

pub(crate) fn serve_children(cx: &mut App) {
    ipc::on_child_gone(
        |proc, cx| {
            forget(|v| v.proc == proc, cx);
            behind_done(proc, cx);
        },
        cx,
    );
}

fn remember(view: ViewRef, state: WindowState, cx: &mut App) {
    let sessions = cx.default_global::<Sessions>();
    match sessions.windows.iter_mut().find(|(v, _)| *v == view) {
        Some((_, saved)) if *saved == state => return,
        Some((_, saved)) => *saved = state,
        None => {
            if sessions.windows.is_empty() {
                sessions.filters = Some(state.filters());
            }
            sessions.windows.push((view, state));
        }
    }
    save_soon(cx);
}

fn forget(closed: impl Fn(&ViewRef) -> bool, cx: &mut App) {
    let main = cx
        .default_global::<Sessions>()
        .main
        .map(|(view, _)| ipc::view_ref(view, cx));
    let sessions = cx.default_global::<Sessions>();
    if sessions.quitting {
        return;
    }
    let gone = |v: &ViewRef| closed(v) && main != Some(*v);
    let left = sessions.windows.iter().filter(|(v, _)| !gone(v)).count();
    if left == 0 || left == sessions.windows.len() {
        return;
    }
    sessions.windows.retain(|(v, _)| !gone(v));
    save(cx);
}

fn name<T: std::fmt::Debug>(value: T) -> String {
    format!("{value:?}")
}

fn named<T: std::fmt::Debug + Copy>(all: &[T], saved: &str) -> Option<T> {
    all.iter().copied().find(|v| name(v) == saved)
}

impl MainView {
    pub fn session_state(&self, cx: &App) -> WindowState {
        let mut state = self.own_state(cx);
        if self.layout.panes().len() > 1 {
            state.layout = Some(self.layout.encode());
            state.primary = self.primary;
            let mut panes: Vec<_> = self
                .children
                .iter()
                .map(|(id, child)| (*id, child.read(cx).own_state(cx)))
                .collect();
            panes.sort_by_key(|(id, _)| *id);
            state.panes = panes;
        }
        state
    }

    pub fn restore_session(
        &mut self,
        state: &WindowState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.restore_own(state, window, cx);
        if state.picking {
            cx.defer_in(window, |this, window, cx| {
                let own = this.primary;
                this.pick_pane_content(own, window, cx)
            });
        }
        let layout = state
            .layout
            .as_deref()
            .and_then(malakt_core::panes::Layout::decode);
        let Some(layout) = layout else {
            return;
        };
        let mut wanted = layout.panes();
        wanted.sort_unstable();
        let mut saved: Vec<u32> = state.panes.iter().map(|(id, _)| *id).collect();
        saved.push(state.primary);
        saved.sort_unstable();
        if wanted != saved {
            return;
        }
        self.children.clear();
        self.layout = layout;
        self.primary = state.primary;
        for (id, pane) in &state.panes {
            let child = self.new_child_for_session(*id, window, cx);
            child.update(cx, |c, cx| c.restore_own(pane, window, cx));
        }
    }

    pub fn shown_outside(&self, cx: &App) -> (WindowState, SharedString) {
        let title = match self.focused_child() {
            Some(child) => child.read(cx).header_title(cx).0,
            None => self.header_title(cx).0,
        };
        (self.session_state(cx), title)
    }

    pub fn own_state(&self, cx: &App) -> WindowState {
        let q = &self.query;
        let kept = KeptFilters::of(q);
        WindowState {
            nav: match &self.nav {
                Nav::Home => "home".into(),
                Nav::All => "all".into(),
                Nav::Unfiled => "unfiled".into(),
                Nav::Workspace(id) => format!("ws:{id}"),
            },
            closed_tab: q.tab == Tab::Closed,
            others_tab: q.tab == Tab::Others,
            q: q.q.clone(),
            status: kept.status,
            assignee: kept.assignee,
            my_role: kept.my_role,
            priority: kept.priority,
            category: kept.category,
            time: kept.time,
            workspace: kept.workspace,
            sort: name(q.sort),
            descending: q.descending,
            list_open: {
                let mut ids: Vec<String> = self.list_open.iter().cloned().collect();
                ids.sort();
                ids
            },
            due_mine: self.due_mine,
            panel: self.panel.clone(),
            collapsed: {
                let mut ids: Vec<String> = self.collapsed.iter().cloned().collect();
                ids.sort();
                ids
            },
            sidebar_hidden: self.sidebar_hidden,
            bots_folded: self.bots_folded,
            bounds: self.window_place.map(|(bounds, _)| bounds),
            maximized: self.window_place.is_some_and(|(_, maximized)| maximized),
            on_top: self.on_top,
            bot: self
                .bot_pane
                .as_ref()
                .and_then(|pane| pane.read(cx).pane_bot(cx)),
            bot_chat: self
                .bot_pane
                .as_ref()
                .filter(|pane| !pane.read(cx).is_term())
                .map(|pane| pane.read(cx).pane_chat(cx)),
            term: self
                .bot_pane
                .as_ref()
                .is_some_and(|pane| pane.read(cx).is_term()),
            chats: self.chats_pane.is_some(),
            task: self.task_pane && self.panel.is_some(),
            ..WindowState::default()
        }
    }

    pub fn restore_own(
        &mut self,
        state: &WindowState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let q = &mut self.query;
        q.tab = if state.others_tab {
            Tab::Others
        } else if state.closed_tab {
            Tab::Closed
        } else {
            Tab::Open
        };
        q.q = state.q.clone();
        state.filters().put(q);
        q.sort = named(&Sort::ALL, &state.sort).unwrap_or_default();
        q.descending = state.descending;
        self.list_open = state.list_open.iter().cloned().collect();
        self.due_mine = state.due_mine;
        self.sidebar_hidden = state.sidebar_hidden;
        self.bots_folded = state.bots_folded;
        self.collapsed = state.collapsed.iter().cloned().collect();
        self.inputs
            .search
            .update(cx, |s, cx| s.set_value(state.q.clone(), window, cx));
        let nav = match state.nav.as_str() {
            "all" => Nav::All,
            "unfiled" => Nav::Unfiled,
            other => match other.strip_prefix("ws:") {
                Some(id) if self.workspaces.iter().any(|w| w.id == id) => {
                    Nav::Workspace(id.to_owned())
                }
                _ => Nav::Home,
            },
        };
        self.go_here(nav, cx);
        self.drop_bot_pane(cx);
        self.chats_pane = None;
        if state.chats {
            self.set_chats_pane(window, cx);
        }
        if state.term {
            self.set_term_pane(window, cx);
        }
        if let Some(bot) = &state.bot {
            if self.db.read(cx).store.ai_bot(bot).is_ok() {
                let chat = state
                    .bot_chat
                    .as_deref()
                    .filter(|chat| crate::ai::shared(cx).read(cx).chat_known(chat, cx));
                self.set_bot_pane(bot, chat, window, cx);
            }
        }
        self.task_pane = false;
        if let Some(id) = &state.panel {
            let exists = self.db.read(cx).store.task(id).is_ok();
            if exists {
                self.open_panel(id, window, cx);
                self.task_pane = state.task && self.bot_pane.is_none() && self.chats_pane.is_none();
            }
        }
    }

    pub fn track_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let place = |window: &Window| {
            let b = window.bounds();
            (
                [
                    f32::from(b.origin.x),
                    f32::from(b.origin.y),
                    f32::from(b.size.width),
                    f32::from(b.size.height),
                ],
                window.is_maximized(),
            )
        };
        self.window_place = Some(place(window));
        crate::ai_tools::register(window.window_handle(), cx.weak_entity(), cx);
        cx.observe_window_activation(window, |_, window, cx| {
            if window.is_window_active() {
                crate::ai_tools::register(window.window_handle(), cx.weak_entity(), cx);
            }
        })
        .detach();
        self.focus.focus(window, cx);
        cx.observe_window_bounds(window, move |this, window, cx| {
            let now = Some(place(window));
            if this.window_place != now {
                this.window_place = now;
                this.place_moved(cx);
            }
        })
        .detach();
        cx.observe_self(|this, cx| this.remember_session(cx))
            .detach();
        cx.observe_global_in::<crate::on_top::Pinned>(window, |this, window, cx| {
            let on = crate::on_top::is_on(window, cx);
            if this.on_top != on {
                this.on_top = on;
                this.remember_session(cx);
                cx.notify();
            }
        })
        .detach();
        let me = ipc::view_ref(cx.entity_id(), cx);
        cx.on_release(move |_, cx| {
            if ipc::is_child(cx) {
                ipc::tell_parent(serde_json::json!({ "session_closed": me }), cx);
                return;
            }
            forget(|view| *view == me, cx);
        })
        .detach();
        self.remember_session(cx);
    }

    fn place_moved(&mut self, cx: &mut Context<Self>) {
        let place = self.window_place;
        let me = ipc::view_ref(cx.entity_id(), cx);
        let sessions = cx.default_global::<Sessions>();
        let Some((_, saved)) = sessions.windows.iter_mut().find(|(view, _)| *view == me) else {
            return;
        };
        saved.bounds = place.map(|(bounds, _)| bounds);
        saved.maximized = place.is_some_and(|(_, maximized)| maximized);
        let state = saved.clone();
        self.tell_session(me, state, cx);
    }

    fn remember_session(&mut self, cx: &mut Context<Self>) {
        let state = self.session_state(cx);
        let me = ipc::view_ref(cx.entity_id(), cx);
        let sessions = cx.default_global::<Sessions>();
        match sessions.windows.iter_mut().find(|(view, _)| *view == me) {
            Some((_, saved)) if *saved == state => return,
            Some((_, saved)) => *saved = state.clone(),
            None => sessions.windows.push((me, state.clone())),
        }
        self.tell_session(me, state, cx);
    }

    fn tell_session(&self, me: ViewRef, state: WindowState, cx: &mut App) {
        if !ipc::is_child(cx) {
            save_soon(cx);
            return;
        }
        let sent = ipc::tell_parent(
            serde_json::json!({ "session": { "view": me, "state": state } }),
            cx,
        );
        if !sent {
            eprintln!("{}", say!("画面の状態をアプリに送れませんでした"));
        }
    }
}
