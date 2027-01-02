use malakt_words::say;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use gpui_kit::*;
use malakt_term::{Dump, Feed, Out, Profile, Terminal};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use super::{TaskContext, Terms};
use crate::ipc::{self, Msg};

pub const KEY: &str = "terms";

const SETTLE: Duration = Duration::from_millis(300);

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Cmd {
    Activate {
        id: Option<u64>,
    },
    ShowAi,
    HideAi,
    StepTab {
        forward: bool,
    },
    SelectTab {
        n: usize,
    },
    CloseActive,
    Close {
        id: u64,
    },
    End {
        id: u64,
    },
    Open {
        profile: Option<String>,
        task: Option<TaskContext>,
    },
    OpenAgent {
        run: malakt_core::AgentRun,
        program: Option<String>,
    },
    Restart {
        id: u64,
    },
    TypeMcp {
        agent: crate::mcp_register::Agent,
    },
    AddToCursor,
    SetAiProfile {
        id: Option<String>,
    },
    SetUsageProfile {
        id: Option<String>,
    },
    SetAcpProfile {
        id: Option<String>,
    },
    SetPrintSetup {
        setup: crate::print_setup::PrintSetup,
    },
    Fail {
        text: String,
    },
    SetPlace {
        place: (usize, usize),
    },
    SetFocus {
        wanted: bool,
        ai: bool,
    },
    ClearLine,
    Watch {
        tab: u64,
        run: u64,
    },
    Input {
        tab: u64,
        run: u64,
        out: OutShown,
    },
    OpenPage {
        url: String,
        task: Option<String>,
    },
    OpenNewTab {
        url: String,
        task: Option<String>,
    },
    OpenPageBehind {
        url: String,
    },
    Navigate {
        id: u64,
        input: String,
    },
    EditPage {
        id: u64,
    },
    TranslatePage {
        id: u64,
    },
    PageStep {
        id: u64,
        step: crate::browser::Step,
    },
    ZoomPage {
        id: u64,
        step: crate::browser::Zoom,
    },
    ReopenPage,
    PageBot {
        id: u64,
        bot: (String, String),
    },
    FindInPage {
        id: u64,
        query: String,
        backwards: bool,
        again: bool,
    },
    SetTaskSide {
        on: bool,
    },
    SetTabsBeside {
        on: bool,
    },
    SetTaskSideWidth {
        width: f32,
        save: bool,
    },
    ClearBrowserData,
    BotRun {
        id: u64,
        run: u64,
        millis: u64,
    },
    OpenPopupPage {
        url: String,
    },
    Opened {
        from: u64,
        url: String,
        popup: bool,
        token: u64,
    },
    DockPopup {
        id: u64,
    },
    Hosted {
        page: u64,
        gen: u64,
    },
    HostShown {
        page: u64,
        shown: bool,
    },
    Released {
        page: u64,
    },
    PageError {
        page: u64,
        error: String,
    },
    PageNote {
        page: u64,
        note: crate::browser::remote::Note,
        url: Option<String>,
        history: (bool, bool),
    },
    EngineDone {
        req: u64,
        value: Value,
    },
    GroupTabs {
        tabs: Vec<u64>,
        name: Option<String>,
    },
    MoveToGroup {
        tabs: Vec<u64>,
        group: u64,
    },
    UngroupTabs {
        tabs: Vec<u64>,
    },
    Ungroup {
        group: u64,
    },
    CloseGroup {
        group: u64,
    },
    RenameGroup {
        group: u64,
        name: String,
    },
    SetGroupColor {
        group: u64,
        color: String,
    },
    SetGroupCollapsed {
        group: u64,
        collapsed: bool,
    },
    NetDecide {
        artifact: String,
        origin: String,
        allowed: bool,
        cert: Option<String>,
    },
    NetForget {
        artifact: String,
        origin: String,
    },
    NetAddCert {
        id: String,
        name: String,
        path: String,
        password: String,
    },
    NetRemoveCert {
        id: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum OutShown {
    Write {
        bytes: String,
        typed: bool,
    },
    Resize {
        cols: usize,
        rows: usize,
        cell: (u16, u16),
    },
}

impl OutShown {
    fn of(out: Out) -> Self {
        match out {
            Out::Write { bytes, typed } => Self::Write {
                bytes: encode(&bytes),
                typed,
            },
            Out::Resize { cols, rows, cell } => Self::Resize { cols, rows, cell },
        }
    }

    fn out(self) -> Option<Out> {
        Some(match self {
            Self::Write { bytes, typed } => Out::Write {
                bytes: decode(&bytes)?,
                typed,
            },
            Self::Resize { cols, rows, cell } => Out::Resize { cols, rows, cell },
        })
    }
}

fn encode(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn decode(text: &str) -> Option<Vec<u8>> {
    match base64::engine::general_purpose::STANDARD.decode(text) {
        Ok(bytes) => Some(bytes),
        Err(error) => {
            eprintln!("別のウィンドウのターミナルのバイト列を読めませんでした: {error}");
            None
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct TabShown {
    id: u64,
    run: u64,
    shell: SharedString,
    task: Option<SharedString>,
    title: Option<SharedString>,
    #[serde(default)]
    bot: Option<SharedString>,
    #[serde(default)]
    bot_id: Option<SharedString>,
    #[serde(default)]
    lent: bool,
    #[serde(default)]
    resume: Option<malakt_core::AgentRun>,
    paths: malakt_term::PathStyle,
    profile: Profile,
    exit: Option<Option<i32>>,
    retrying: bool,
}

macro_rules! plain_fields {
    ($m:ident) => {
        $m!(
            active,
            ai_shown,
            hidden,
            groups,
            profiles,
            profile,
            ai_profile,
            usage_profile,
            acp_profile,
            next,
            launch,
            place,
            error,
            cursor_home,
            focus_wanted,
            register_mcp,
            focus_bar,
            show_downloads,
            task_side,
            task_side_width,
            tabs_beside,
            usage,
            closed_pages,
            focus_ai,
            print_pdf,
            print_setup,
            net
        )
    };
}

fn put<V: Serialize>(map: &mut Map<String, Value>, name: &str, value: &V) {
    match serde_json::to_value(value) {
        Ok(v) => {
            map.insert(name.to_owned(), v);
        }
        Err(error) => eprintln!(
            "ターミナルの項目「{name}」を別のウィンドウに送れる形にできませんでした: {error}"
        ),
    }
}

impl ipc::Shared for Terms {
    type Cmd = Cmd;

    fn shown(&self, only: Option<&HashSet<String>>, _cx: &App) -> Map<String, Value> {
        let mut map = Map::new();
        let wanted = |name: &str| only.is_none_or(|only| only.contains(name));
        macro_rules! put_all {
            ($($f:ident),*) => {
                $(
                    if wanted(stringify!($f)) {
                        put(&mut map, stringify!($f), &self.$f);
                    }
                )*
            };
        }
        plain_fields!(put_all);
        if wanted("tabs") {
            let tabs: Vec<TabShown> = self
                .tabs
                .iter()
                .map(|tab| TabShown {
                    id: tab.id,
                    run: tab.run,
                    shell: tab.shell.clone(),
                    task: tab.task.clone(),
                    title: tab.title.clone(),
                    bot: tab.bot.clone(),
                    bot_id: tab.bot_id.clone(),
                    lent: tab.lent,
                    resume: tab.resume.clone(),
                    paths: tab.paths,
                    profile: tab.profile.clone(),
                    exit: tab.exit,
                    retrying: tab.retrying,
                })
                .collect();
            put(&mut map, "tabs", &tabs);
        }
        if wanted("pages") {
            let pages: Vec<crate::browser::PageShown> = self
                .pages
                .iter()
                .filter_map(crate::browser::Page::shown)
                .collect();
            put(&mut map, "pages", &pages);
        }
        map
    }

    fn take(&mut self, fields: Map<String, Value>, cx: &mut Context<Self>) {
        macro_rules! take_plain {
            ($($f:ident),*) => {
                $(
                    if let Some(v) = ipc::field(&fields, stringify!($f)) {
                        self.$f = v;
                    }
                )*
            };
        }
        plain_fields!(take_plain);
        if let Some(tabs) = ipc::field::<Vec<TabShown>>(&fields, "tabs") {
            self.take_tabs(tabs, cx);
        }
        if let Some(pages) = ipc::field::<Vec<crate::browser::PageShown>>(&fields, "pages") {
            let (wanted, gone, behind) = self.take_pages(pages);
            cx.defer(move |cx| {
                for window in gone {
                    crate::webview::settle();
                    let _ = window.update(cx, |_, window, _| window.remove_window());
                }
                for id in wanted {
                    crate::browser_popup::show(id, None, cx);
                }
                for id in behind {
                    crate::browser::warm_here(id, cx);
                }
            });
        }
        cx.notify();
    }

    fn run(&mut self, cmd: Cmd, cx: &mut Context<Self>) {
        match cmd {
            Cmd::Activate { id } => self.activate(id, cx),
            Cmd::ShowAi => self.show_ai(cx),
            Cmd::HideAi => self.hide_ai(cx),
            Cmd::StepTab { forward } => self.step_tab(forward, cx),
            Cmd::SelectTab { n } => self.select_tab(n, cx),
            Cmd::CloseActive => self.close_active(cx),
            Cmd::Close { id } => self.close(id, cx),
            Cmd::End { id } => self.end(id, cx),
            Cmd::Open { profile, task } => {
                self.open(profile.as_deref(), task, cx);
            }
            Cmd::OpenAgent { run, program } => {
                self.open_agent_run(&run, program, cx);
            }
            Cmd::Restart { id } => {
                self.restart(id, cx);
            }
            Cmd::TypeMcp { agent } => self.type_mcp_command(agent, cx),
            Cmd::AddToCursor => self.add_to_cursor(cx),
            Cmd::SetAiProfile { id } => self.set_ai_profile(id.as_deref(), cx),
            Cmd::SetUsageProfile { id } => self.set_usage_profile(id.as_deref(), cx),
            Cmd::SetAcpProfile { id } => self.set_acp_profile(id.as_deref(), cx),
            Cmd::SetPrintSetup { setup } => {
                if let Err(error) = self.set_print_setup(setup, cx) {
                    self.fail(error, cx);
                }
            }
            Cmd::Fail { text } => self.fail(text, cx),
            Cmd::SetPlace { place } => self.set_place(place, cx),
            Cmd::SetFocus { wanted, ai } => self.set_focus(wanted, ai, cx),
            Cmd::ClearLine => self.clear_line(cx),
            Cmd::Watch { tab, run } => {
                if let Some(child) = ipc::caller(cx) {
                    self.watch_for(child, tab, run, cx);
                }
            }
            Cmd::OpenPage { url, task } => {
                self.open_page_for(&url, task.as_deref(), cx);
            }
            Cmd::OpenNewTab { url, task } => {
                self.open_new_tab_for(&url, task.as_deref(), cx);
            }
            Cmd::OpenPageBehind { url } => {
                self.open_page_behind(&url, cx);
            }
            Cmd::Navigate { id, input } => self.navigate(id, &input, cx),
            Cmd::EditPage { id } => self.edit_page(id, cx),
            Cmd::TranslatePage { id } => self.translate_page(id, cx),
            Cmd::PageStep { id, step } => self.page_step(id, step, cx),
            Cmd::ZoomPage { id, step } => self.zoom_page(id, step, cx),
            Cmd::ReopenPage => {
                self.reopen_page(cx);
            }
            Cmd::PageBot { id, bot } => self.note_page_bot(id, bot, cx),
            Cmd::BotRun { id, run, millis } => {
                self.note_bot_run(id, run, std::time::Duration::from_millis(millis), cx)
            }
            Cmd::FindInPage {
                id,
                query,
                backwards,
                again,
            } => self.find_in_page(id, &query, backwards, again, cx),
            Cmd::SetTaskSide { on } => self.set_task_side(on, cx),
            Cmd::SetTabsBeside { on } => self.set_tabs_beside(on, cx),
            Cmd::SetTaskSideWidth { width, save } => self.set_task_side_width(width, save, cx),
            Cmd::ClearBrowserData => {
                if let Err(error) = self.clear_browser_data(cx) {
                    self.fail(error, cx);
                }
            }
            Cmd::OpenPopupPage { url } => {
                self.open_popup_page(&url, cx);
            }
            Cmd::Opened {
                from,
                url,
                popup,
                token,
            } => {
                let child = ipc::caller(cx);
                self.open_opened(from, url, popup, token, child, cx);
            }
            Cmd::DockPopup { id } => {
                self.dock_popup(id, cx);
            }
            Cmd::Hosted { page, gen } => {
                if let Some(child) = ipc::caller(cx) {
                    self.hosted(child, page, gen, cx);
                }
            }
            Cmd::HostShown { page, shown } => {
                let child = ipc::caller(cx);
                if let Some(p) = self
                    .page_mut(page)
                    .filter(|p| p.host.is_some() && p.host == child)
                {
                    p.host_shown = shown;
                }
            }
            Cmd::Released { page } => {
                let child = ipc::caller(cx);
                if let Some(p) = self
                    .page_mut(page)
                    .filter(|p| p.host.is_some() && p.host == child)
                {
                    p.engine = None;
                    p.host = None;
                    p.seen = None;
                }
            }
            Cmd::PageError { page, error } => {
                if let Some(p) = self.page_mut(page) {
                    p.error = Some(error.into());
                    p.creating = false;
                }
                cx.notify();
            }
            Cmd::PageNote {
                page,
                note,
                url,
                history,
            } => {
                if let crate::browser::remote::Note::Download { note } = note {
                    crate::downloads::shared(cx).update(cx, |d, cx| d.on_note(note, cx));
                    return;
                }
                let child = ipc::caller(cx);
                let Some(p) = self
                    .page(page)
                    .filter(|p| p.host.is_some() && p.host == child)
                else {
                    return;
                };
                if let Some(seen) = &p.seen {
                    let mut seen = seen.borrow_mut();
                    seen.url = url;
                    seen.history = history;
                }
                self.on_page_event(page, note.event(), cx);
            }
            Cmd::EngineDone { req, value } => self.calls.answer(req, value),
            Cmd::GroupTabs { tabs, name } => {
                self.group_tabs(tabs, name, cx);
            }
            Cmd::MoveToGroup { tabs, group } => self.move_to_group(tabs, group, cx),
            Cmd::UngroupTabs { tabs } => self.ungroup_tabs(tabs, cx),
            Cmd::Ungroup { group } => self.ungroup(group, cx),
            Cmd::CloseGroup { group } => self.close_group(group, cx),
            Cmd::RenameGroup { group, name } => self.rename_group(group, name, cx),
            Cmd::SetGroupColor { group, color } => self.set_group_color(group, color, cx),
            Cmd::SetGroupCollapsed { group, collapsed } => {
                self.set_group_collapsed(group, collapsed, cx)
            }
            Cmd::NetDecide {
                artifact,
                origin,
                allowed,
                cert,
            } => self.net_decide(&artifact, &origin, allowed, cert, cx),
            Cmd::NetForget { artifact, origin } => self.net_forget(&artifact, &origin, cx),
            Cmd::NetAddCert {
                id,
                name,
                path,
                password,
            } => self.net_add_cert(&id, &name, &path, &password, cx),
            Cmd::NetRemoveCert { id } => self.net_remove_cert(&id, cx),
            Cmd::Input { tab, run, out } => {
                let Some(out) = out.out() else {
                    return;
                };
                if let Some(tab) = self.tab(tab).filter(|t| t.run == run) {
                    tab.terminal.take_out(out);
                }
            }
        }
    }

    fn fell_behind(&mut self, cx: &mut Context<Self>) {
        for tab in &self.tabs {
            ipc::call(
                KEY,
                &Cmd::Watch {
                    tab: tab.id,
                    run: tab.run,
                },
                cx,
            );
        }
    }

    fn take_event(&mut self, event: Value, cx: &mut Context<Self>) {
        if let Some(token) = event.get("forget_opened").and_then(Value::as_u64) {
            crate::browser::forget_opened(token);
            return;
        }
        if let Some(page) = event.get("page").and_then(Value::as_u64) {
            self.take_page_event(page, &event, cx);
            return;
        }
        let tab = event.get("tab").and_then(Value::as_u64);
        let run = event.get("run").and_then(Value::as_u64);
        let (Some(id), Some(run)) = (tab, run) else {
            return;
        };
        let Some(tab) = self.tabs.iter().find(|t| t.id == id && t.run == run) else {
            return;
        };
        if let Some(bytes) = event.get("b").and_then(Value::as_str) {
            if let Some(bytes) = decode(bytes) {
                tab.terminal.feed(Feed::Bytes(&bytes));
            }
        } else if let Some([cols, rows]) = event
            .get("resize")
            .and_then(|v| serde_json::from_value::<[usize; 2]>(v.clone()).ok())
        {
            tab.terminal.feed(Feed::Resize { cols, rows });
        } else if let Some(dump) = event.get("dump") {
            let cols = dump.get("cols").and_then(Value::as_u64).unwrap_or(80) as usize;
            let rows = dump.get("rows").and_then(Value::as_u64).unwrap_or(24) as usize;
            let bytes = dump
                .get("bytes")
                .and_then(Value::as_str)
                .and_then(decode)
                .unwrap_or_default();
            tab.terminal.restart(&Dump { cols, rows, bytes });
        } else if let Some(check) = event.get("check").and_then(Value::as_u64) {
            if tab.terminal.check() != check {
                ipc::call(KEY, &Cmd::Watch { tab: id, run }, cx);
            }
            return;
        }
        cx.notify();
    }
}

impl Terms {
    pub(crate) fn ask_owner(&self, cx: &mut App, cmd: impl FnOnce() -> Cmd) -> bool {
        if !self.remote {
            return false;
        }
        if !ipc::call(KEY, &cmd(), cx) {
            eprintln!("ターミナルの操作を、シェルを動かしているウィンドウに送れませんでした");
        }
        true
    }

    pub fn is_mirror(&self) -> bool {
        self.remote
    }

    fn take_tabs(&mut self, tabs: Vec<TabShown>, cx: &mut Context<Self>) {
        let mut old = std::mem::take(&mut self.tabs);
        for shown in tabs {
            let found = old
                .iter()
                .position(|t| t.id == shown.id && t.run == shown.run);
            let mut tab = match found {
                Some(at) => old.remove(at),
                None => {
                    let terminal = self.replica(shown.id, shown.run, cx);
                    ipc::call(
                        KEY,
                        &Cmd::Watch {
                            tab: shown.id,
                            run: shown.run,
                        },
                        cx,
                    );
                    super::Tab::mirror(shown.id, shown.run, terminal, shown.profile.clone())
                }
            };
            if shown.exit.is_some() {
                tab.terminal.set_exited();
            }
            tab.shell = shown.shell;
            tab.task = shown.task;
            tab.title = shown.title;
            tab.bot = shown.bot;
            tab.bot_id = shown.bot_id;
            tab.lent = shown.lent;
            tab.resume = shown.resume;
            tab.paths = shown.paths;
            tab.profile = shown.profile;
            tab.exit = shown.exit;
            tab.retrying = shown.retrying;
            self.tabs.push(tab);
        }
    }

    fn replica(&self, id: u64, run: u64, cx: &mut Context<Self>) -> Arc<Terminal> {
        let parent = ipc::parent_peer(cx);
        let (cols, rows) = self.place.unwrap_or((80, 24));
        let terminal = Arc::new(Terminal::replica(
            &Dump {
                cols,
                rows,
                bytes: Vec::new(),
            },
            move |out| {
                let Some(parent) = &parent else {
                    return;
                };
                let cmd = Cmd::Input {
                    tab: id,
                    run,
                    out: OutShown::of(out),
                };
                match serde_json::to_value(&cmd) {
                    Ok(cmd) => {
                        parent.send(Msg::Call {
                            key: KEY.to_owned(),
                            cmd,
                        });
                    }
                    Err(error) => {
                        eprintln!("ターミナルへの入力を送れる形にできませんでした: {error}")
                    }
                }
            },
            |_| {},
        ));
        terminal
    }

    fn watch_for(&mut self, child: u64, tab: u64, run: u64, cx: &mut Context<Self>) {
        let Some(peer) = ipc::child_peer(child, cx) else {
            return;
        };
        let Some(at) = self.tabs.iter().position(|t| t.id == tab && t.run == run) else {
            return;
        };
        ipc::flush(cx);
        let entry = &mut self.tabs[at];
        if !entry.watchers.contains(&child) {
            entry.watchers.push(child);
        }
        let send = |peer: &ipc::Peer, event: Value| {
            peer.send(Msg::Event {
                key: KEY.to_owned(),
                event,
            });
        };
        let begin_peer = peer.clone();
        entry.terminal.watch(
            child,
            |dump| {
                send(
                    &begin_peer,
                    json!({
                        "tab": tab,
                        "run": run,
                        "dump": {"cols": dump.cols, "rows": dump.rows, "bytes": encode(&dump.bytes)},
                    }),
                )
            },
            move |feed| match feed {
                Feed::Bytes(bytes) => send(
                    &peer,
                    json!({"tab": tab, "run": run, "b": encode(bytes)}),
                ),
                Feed::Resize { cols, rows } => send(
                    &peer,
                    json!({"tab": tab, "run": run, "resize": [cols, rows]}),
                ),
            },
        );
    }

    pub(super) fn settle_replicas(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(tab) = self.tab(id) else {
            return;
        };
        if tab.watchers.is_empty() {
            return;
        }
        let run = tab.run;
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLE).await;
            let _ = this.update(cx, |this, cx| {
                let Some(tab) = this.tab(id).filter(|t| t.run == run) else {
                    return;
                };
                let check = tab.terminal.check();
                for child in tab.watchers.clone() {
                    ipc::send_event_to(
                        child,
                        KEY,
                        json!({"tab": id, "run": run, "check": check}),
                        cx,
                    );
                }
            });
        });
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
            tab.settle = Some(task);
        }
    }

    fn take_page_event(&mut self, page: u64, event: &Value, cx: &mut Context<Self>) {
        if let Some(gen) = event.get("release").and_then(Value::as_u64) {
            if let Some(p) = self.page_mut(page).filter(|p| p.host_gen == gen) {
                p.held = Some((0, true));
                p.engine = None;
                p.window = None;
                p.shown = false;
                p.focused = false;
                p.bounds = None;
            }
            cx.notify();
            return;
        }
        let Some(op) = event.get("engine") else {
            return;
        };
        let op = match serde_json::from_value::<crate::browser::remote::Op>(op.clone()) {
            Ok(op) => op,
            Err(error) => {
                eprintln!("ページへの頼みを読めませんでした: {error}");
                return;
            }
        };
        let Some(engine) = self.page(page).and_then(|p| p.engine.clone()) else {
            return;
        };
        if let Err(error) = crate::browser::remote::run(&engine, op, ipc::parent_peer(cx)) {
            self.fail(say!("ページを動かせませんでした: {error}", error), cx);
        }
    }

    fn hosted(&mut self, child: u64, page: u64, gen: u64, cx: &mut Context<Self>) {
        let Some(peer) = ipc::child_peer(child, cx) else {
            return;
        };
        let calls = self.calls.clone();
        let Some(p) = self.page_mut(page) else {
            return;
        };
        if let Some(engine) = p.engine.take() {
            if p.shown {
                let _ = engine.show(false);
            }
        }
        let engine = crate::browser::remote::RemoteEngine::new(child, page, gen, peer, calls);
        p.seen = Some(engine.seen.clone());
        p.engine = Some(std::rc::Rc::new(engine));
        p.cut = None;
        p.host = Some(child);
        p.host_shown = true;
        p.window = None;
        p.shown = false;
        p.creating = false;
        p.bounds = None;
        p.error = None;
        cx.notify();
    }

    fn forget_child(&mut self, child: u64) {
        self.calls.forget_child(child);
        for page in &mut self.pages {
            if page.host == Some(child) {
                page.engine = None;
                page.host = None;
                page.seen = None;
            }
        }
        for tab in &mut self.tabs {
            if let Some(at) = tab.watchers.iter().position(|w| *w == child) {
                tab.watchers.remove(at);
                tab.terminal.unwatch(child);
            }
        }
    }
}

pub(crate) fn forget_opened_in(child: u64, token: u64, cx: &mut App) {
    let sent = ipc::child_peer(child, cx).is_some_and(|peer| {
        peer.send(Msg::Event {
            key: KEY.to_owned(),
            event: json!({ "forget_opened": token }),
        })
    });
    if !sent {
        eprintln!("ページが開いたウィンドウを、ページのあるウィンドウで閉じられませんでした");
    }
}

pub(super) fn share(terms: &Entity<Terms>, cx: &mut App) {
    ipc::share(KEY, terms, cx);
    let weak = terms.downgrade();
    ipc::on_child_gone(
        move |child, cx| {
            let _ = weak.update(cx, |terms, _| terms.forget_child(child));
        },
        cx,
    );
}

pub(super) fn mirror(terms: &Entity<Terms>, cx: &mut App) {
    terms.update(cx, |terms, _| terms.remote = true);
    ipc::mirror(KEY, terms, cx);
}

#[cfg(test)]
mod tests {
    use super::{Cmd, OutShown};
    use malakt_term::Out;

    fn through_json(out: Out) -> Option<Out> {
        let text = serde_json::to_string(&OutShown::of(out)).unwrap();
        serde_json::from_str::<OutShown>(&text).unwrap().out()
    }

    #[test]
    fn typed_bytes_reach_the_owner_unchanged() {
        let out = Out::Write {
            bytes: "echo ニャーニ\r".as_bytes().to_vec(),
            typed: true,
        };
        assert_eq!(through_json(out.clone()), Some(out));
    }

    #[test]
    fn a_resize_reaches_the_owner_unchanged() {
        let out = Out::Resize {
            cols: 120,
            rows: 40,
            cell: (9, 18),
        };
        assert_eq!(through_json(out.clone()), Some(out));
    }

    #[test]
    fn commands_are_named_by_their_op() {
        let text = serde_json::to_string(&Cmd::StepTab { forward: true }).unwrap();
        assert_eq!(text, r#"{"op":"step_tab","forward":true}"#);
        let back: Cmd = serde_json::from_str(r#"{"op":"select_tab","n":3}"#).unwrap();
        assert!(matches!(back, Cmd::SelectTab { n: 3 }));
    }
}
