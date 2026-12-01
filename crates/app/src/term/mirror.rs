//! ターミナルの一覧（[`Terms`]）を、別のプロセスのウィンドウと共有する。
//!
//! シェルは、持ち主（bot を動かしているプロセス）でだけ動かす。写しのプロセスはタブの一覧と様子を
//! 受け取り、タブごとに端末の写し（[`Terminal::replica`]）を持つ。写しはタブを受け取るとすぐに
//! 持ち主に [`Cmd::Watch`] を送り、持ち主は今の中身と、そのあとのシェルの出力をそのまま送る。
//! 出力を読むスレッドから直接送るので、持ち主の画面のスレッドは待たない。
//! 出力が落ち着いたら、持ち主は中身を比べる値を送り、写しは違っていれば中身を送り直してもらう。
//!
//! 写しで打ったものと画面の大きさは、写しから持ち主へ直接送る（[`Cmd::Input`]）。
//! タブを開く・閉じる・選ぶなどの操作は、ほかの共有と同じく [`Cmd`] で持ち主に頼む。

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

/// 共有する名前。
pub const KEY: &str = "terms";

/// 出力が止まってから、写しと中身を比べるまで待つ長さ。
const SETTLE: Duration = Duration::from_millis(300);

/// 写しから持ち主への操作。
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
    HoverNotice {
        hovered: bool,
    },
    AddToCursor,
    SetAiProfile {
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
    /// タブ `tab` の `run` 回目のシェルの中身と出力を、この写しにも送ってほしい。
    Watch {
        tab: u64,
        run: u64,
    },
    /// タブ `tab` の `run` 回目のシェルへの入力か、大きさ。
    Input {
        tab: u64,
        run: u64,
        out: OutShown,
    },
    OpenPage {
        url: String,
        task: Option<String>,
    },
    Navigate {
        id: u64,
        input: String,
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
    FindInPage {
        id: u64,
        query: String,
        backwards: bool,
        again: bool,
    },
    SetTaskSide {
        on: bool,
    },
    SetTaskSideWidth {
        width: f32,
        save: bool,
    },
    ClearBrowserData,
    OpenPopupPage {
        url: String,
    },
    /// 写しのウィンドウが、ページ `page` の部品を作って見せている。
    Hosted {
        page: u64,
        gen: u64,
    },
    /// 写しのウィンドウが、部品を置いたページ `page` を描いている（`shown`）か、描かなくなった。
    HostShown {
        page: u64,
        shown: bool,
    },
    /// 写しのウィンドウが、ページ `page` の部品を捨てた。
    Released {
        page: u64,
    },
    /// 写しのウィンドウで、ページ `page` の部品を作れなかった。
    PageError {
        page: u64,
        error: String,
    },
    /// 写しのウィンドウのページからの知らせ。`url` と `history` は、そのときの部品の場所と、
    /// 戻れるか・進めるか。
    PageNote {
        page: u64,
        note: crate::browser::remote::Note,
        url: Option<String>,
        history: (bool, bool),
    },
    /// 持ち主が頼んだページの操作（[`crate::browser::remote::Op`]）の答え。
    EngineDone {
        req: u64,
        value: Value,
    },
}

/// [`Out`] の、送れる形。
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

/// タブの、写しが読む項目。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct TabShown {
    id: u64,
    run: u64,
    shell: SharedString,
    task: Option<SharedString>,
    title: Option<SharedString>,
    paths: malakt_term::PathStyle,
    profile: Profile,
    exit: Option<Option<i32>>,
    retrying: bool,
}

/// 写しに送る、項目のままの値。
macro_rules! plain_fields {
    ($m:ident) => {
        $m!(
            active,
            ai_shown,
            profiles,
            profile,
            ai_profile,
            next,
            place,
            error,
            notice,
            notice_closing,
            cursor_home,
            focus_wanted,
            register_mcp,
            focus_bar,
            show_downloads,
            task_side,
            task_side_width,
            usage,
            closed_pages,
            focus_ai,
            print_pdf,
            print_setup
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
            self.take_pages(pages);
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
            Cmd::HoverNotice { hovered } => self.hover_notice(hovered, cx),
            Cmd::AddToCursor => self.add_to_cursor(cx),
            Cmd::SetAiProfile { id } => self.set_ai_profile(id.as_deref(), cx),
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
            Cmd::Navigate { id, input } => self.navigate(id, &input, cx),
            Cmd::PageStep { id, step } => self.page_step(id, step, cx),
            Cmd::ZoomPage { id, step } => self.zoom_page(id, step, cx),
            Cmd::ReopenPage => {
                self.reopen_page(cx);
            }
            Cmd::FindInPage {
                id,
                query,
                backwards,
                again,
            } => self.find_in_page(id, &query, backwards, again, cx),
            Cmd::SetTaskSide { on } => self.set_task_side(on, cx),
            Cmd::SetTaskSideWidth { width, save } => self.set_task_side_width(width, save, cx),
            Cmd::ClearBrowserData => {
                if let Err(error) = self.clear_browser_data(cx) {
                    self.fail(error, cx);
                }
            }
            Cmd::OpenPopupPage { url } => {
                self.open_popup_page(&url, cx);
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

    fn take_event(&mut self, event: Value, cx: &mut Context<Self>) {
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
                // ずれている（受け取り始めた切れ目、大きさを変えた切れ目など）。中身を送り直してもらう
                ipc::call(KEY, &Cmd::Watch { tab: id, run }, cx);
            }
            return;
        }
        cx.notify();
    }
}

impl Terms {
    /// 写しなら、`cmd` を持ち主に送って `true`。持ち主なら `false`（そのまま自分で動かす）。
    pub(crate) fn ask_owner(&self, cx: &mut App, cmd: impl FnOnce() -> Cmd) -> bool {
        if !self.remote {
            return false;
        }
        if !ipc::call(KEY, &cmd(), cx) {
            eprintln!("ターミナルの操作を、シェルを動かしているウィンドウに送れませんでした");
        }
        true
    }

    /// 別のプロセスのウィンドウに出している写しか。
    pub fn is_mirror(&self) -> bool {
        self.remote
    }

    /// 写しで、届いたタブの一覧に合わせる。新しいタブ（起こし直したシェルも）には端末の写しを作り、
    /// 持ち主に中身を送ってもらう。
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
            tab.paths = shown.paths;
            tab.profile = shown.profile;
            tab.exit = shown.exit;
            tab.retrying = shown.retrying;
            self.tabs.push(tab);
        }
    }

    /// 写しで、持ち主のタブ `id` の `run` 回目のシェルを写す端末。中身は持ち主から届く。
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
            // 届いた出力は画面のスレッドで入れて、そこで描き直すので、ここで知らせなくてよい
            |_| {},
        ));
        terminal
    }

    /// 持ち主で、子 `child` の写しに、タブ `tab` の `run` 回目のシェルの中身と、そのあとの出力を送る。
    fn watch_for(&mut self, child: u64, tab: u64, run: u64, cx: &mut Context<Self>) {
        let Some(peer) = ipc::child_peer(child, cx) else {
            return;
        };
        let Some(at) = self.tabs.iter().position(|t| t.id == tab && t.run == run) else {
            return;
        };
        // 先に、たまっている項目（タブの一覧など）を送る。中身がタブより先に着かないように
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

    /// 持ち主で、シェルの出力が届いた。写しているウィンドウがあれば、落ち着いてから中身を比べる値を送る。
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
            // アプリが終わっていれば、送る先もない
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

    /// 写しで、持ち主から届いたページ `page` への頼み。
    fn take_page_event(&mut self, page: u64, event: &Value, cx: &mut Context<Self>) {
        if let Some(gen) = event.get("release").and_then(Value::as_u64) {
            // 持ち主のウィンドウがこのページを見せる。こちらの部品は捨てる（そのあとに作り直したものは残す）
            if let Some(p) = self.page_mut(page).filter(|p| p.host_gen == gen) {
                // ほかのウィンドウが見せるために取った。一覧が届くまで、取り返さない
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
            // もう捨てた部品への頼み。持ち主は次に見せるときに作り直す
            return;
        };
        if let Err(error) = crate::browser::remote::run(&engine, op, ipc::parent_peer(cx)) {
            self.fail(format!("ページを動かせませんでした: {error}"), cx);
        }
    }

    /// 持ち主で、子 `child` のウィンドウがページ `page` の部品を作って見せている。
    /// このページの部品は、子の部品を動かす口にする。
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
                // 隠せなくても、捨てれば消える
                let _ = engine.show(false);
            }
        }
        let engine = crate::browser::remote::RemoteEngine::new(child, page, gen, peer, calls);
        p.seen = Some(engine.seen.clone());
        p.engine = Some(std::rc::Rc::new(engine));
        p.host = Some(child);
        // 描いたから作った
        p.host_shown = true;
        p.window = None;
        p.shown = false;
        p.creating = false;
        p.bounds = None;
        p.error = None;
        cx.notify();
    }

    /// 持ち主で、終わった子の写しに出力を送るのをやめる。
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

/// 持ち主で、ターミナルの一覧を共有し始める。
pub(super) fn share(terms: &Entity<Terms>, cx: &mut App) {
    ipc::share(KEY, terms, cx);
    let weak = terms.downgrade();
    ipc::on_child_gone(
        move |child, cx| {
            // アプリが終わっていれば、片付けるものもない
            let _ = weak.update(cx, |terms, _| terms.forget_child(child));
        },
        cx,
    );
}

/// 子のプロセスで、持ち主のターミナルの一覧の写しを作る。
pub(super) fn mirror(terms: &Entity<Terms>, cx: &mut App) {
    terms.update(cx, |terms, _| terms.remote = true);
    ipc::mirror(KEY, terms, cx);
}
