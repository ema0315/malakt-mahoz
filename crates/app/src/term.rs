use malakt_words::say;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_ai::shell::Shell;
use malakt_term::{style, Action, Button as MouseKey, Caret, Key, Options, Profile, Snapshot};
use malakt_term::{Select, Terminal};

use crate::db::{self, Db};
use crate::feel::Lit;

pub mod bot;
pub mod groups;
pub(crate) mod keep;
pub mod mirror;
pub(crate) mod phone;

const PROFILE_SETTING: &str = "term.profile";
const AI_SHELL_SETTING: &str = "ai.shell";
const USAGE_SHELL_SETTING: &str = "ai.usage_shell";
const ACP_SHELL_SETTING: &str = "ai.acp_shell";

pub const RETRIES: u32 = 3;
pub const RETRY_WAIT: std::time::Duration = std::time::Duration::from_secs(2);
pub const REGISTER_WAIT: std::time::Duration = std::time::Duration::from_secs(5);
pub use malakt_ai::tools::{expand_dir, workspace_dir_key};

type Events = (
    Box<dyn Fn(malakt_term::Event) + Send + Sync>,
    async_channel::Receiver<malakt_term::Event>,
    Arc<AtomicBool>,
);

fn events() -> Events {
    let (tx, rx) = async_channel::unbounded();
    let pending = Arc::new(AtomicBool::new(false));
    let waiting = pending.clone();
    let send = move |event| {
        if event == malakt_term::Event::Wakeup && waiting.swap(true, Ordering::AcqRel) {
            return;
        }
        let _ = tx.send_blocking(event);
    };
    (Box::new(send), rx, pending)
}

fn wsl_env(before: &str, names: &[String]) -> String {
    before
        .split(':')
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .chain(names.iter().cloned())
        .collect::<Vec<_>>()
        .join(":")
}

fn default_locale(env: impl Fn(&str) -> Option<String>) -> Option<&'static str> {
    if cfg!(windows) {
        return None;
    }
    let set = ["LC_ALL", "LC_CTYPE", "LANG"]
        .iter()
        .any(|name| env(name).is_some_and(|value| !value.is_empty()));
    (!set).then_some(if cfg!(target_os = "macos") {
        "en_US.UTF-8"
    } else {
        "C.UTF-8"
    })
}

const fn px(value: f32) -> Pixels {
    gpui_kit::px(value * crate::UI_SCALE)
}

const PAD: Pixels = px(8.);

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TaskContext {
    pub id: String,
    pub title: String,
    pub workspace: String,
    pub dir: Option<PathBuf>,
}

pub fn shell_of_id(id: &str) -> Shell {
    Shell::of_id(id)
}

pub struct Tab {
    pub id: u64,
    pub shell: SharedString,
    pub task: Option<SharedString>,
    pub title: Option<SharedString>,
    pub bot: Option<SharedString>,
    pub bot_id: Option<SharedString>,
    bot_given: Option<SharedString>,
    bot_number: u32,
    pub lent: bool,
    pub agent: Option<malakt_ai::agent::Cli>,
    pub resume: Option<malakt_core::AgentRun>,
    pub agent_dir: Option<String>,
    pub agent_cd: Option<String>,
    pub terminal: Arc<Terminal>,
    job: Option<String>,
    load: Option<malakt_ai::shell::WslSession>,
    quiet: Option<u64>,
    pub paths: malakt_term::PathStyle,
    pub profile: Profile,
    env: Vec<(String, String)>,
    options: Options,
    start_input: Option<String>,
    run: u64,
    pub exit: Option<Option<i32>>,
    pub retrying: bool,
    retries: u32,
    retry_task: Option<Task<()>>,
    watchers: Vec<u64>,
    settle: Option<Task<()>>,
}

impl Tab {
    fn mirror(id: u64, run: u64, terminal: Arc<Terminal>, profile: Profile) -> Self {
        Self {
            id,
            shell: profile.name.clone().into(),
            task: None,
            title: None,
            bot: None,
            bot_id: None,
            bot_given: None,
            bot_number: 0,
            lent: false,
            agent: None,
            resume: None,
            agent_dir: None,
            agent_cd: None,
            terminal,
            job: None,
            load: None,
            quiet: None,
            paths: malakt_term::PathStyle::Posix,
            profile,
            env: Vec::new(),
            options: Options::default(),
            start_input: None,
            run,
            exit: None,
            retrying: false,
            retries: 0,
            retry_task: None,
            watchers: Vec::new(),
            settle: None,
        }
    }

    fn holds(&self, session: &str) -> bool {
        self.exit.is_none()
            && self.resume.as_ref().is_some_and(|run| run.id == session)
            && !self.terminal.launch_ended()
    }

    pub fn label(&self) -> SharedString {
        self.task
            .clone()
            .or_else(|| self.bot.clone())
            .or_else(|| self.title.clone())
            .unwrap_or_else(|| self.shell.clone())
    }
}

struct LaunchStamp(u64);

impl Global for LaunchStamp {}

pub(crate) fn launch_stamp<C: BorrowAppContext>(cx: &mut C) -> u64 {
    cx.update_default_global(|stamp: &mut LaunchStamp, _| stamp.0)
}

impl Default for LaunchStamp {
    fn default() -> Self {
        let random = std::hash::BuildHasher::build_hasher(&std::hash::RandomState::new());
        let random = std::hash::Hasher::finish(&random);
        Self(((random & 0xf_ffff) | 1) << 32)
    }
}

fn path_with(before: &std::ffi::OsStr, dir: &std::path::Path) -> Option<String> {
    let mut all: Vec<PathBuf> = std::env::split_paths(before).collect();
    if all.iter().any(|have| have == dir) {
        return None;
    }
    all.push(dir.to_owned());
    std::env::join_paths(all).ok()?.into_string().ok()
}

pub struct Terms {
    pub(crate) db: Entity<Db>,
    pub tabs: Vec<Tab>,
    pub pages: Vec<crate::browser::Page>,
    pub active: Option<u64>,
    pub ai_shown: bool,
    pub hidden: Vec<u64>,
    pub groups: Vec<groups::TabGroup>,
    profiles: Option<Vec<Profile>>,
    pub profile: Option<String>,
    pub ai_profile: Option<String>,
    pub usage_profile: Option<String>,
    pub acp_profile: Option<String>,
    pub(crate) next: u64,
    pub(crate) launch: u64,
    pub place: Option<(usize, usize)>,
    pub error: Option<SharedString>,
    idle_watch: Option<Task<()>>,
    pub cursor_home: Option<PathBuf>,
    pub focus_wanted: bool,
    pub register_mcp: bool,
    registered: std::collections::HashSet<String>,
    for_bot: Option<String>,
    wsl_folder: Option<String>,
    to_reopen: Vec<keep::Kept>,
    pub focus_bar: bool,
    pub show_downloads: bool,
    pub(crate) page_events: async_channel::Sender<(u64, crate::browser::Event)>,
    pub(crate) frames: crate::browser::Frames,
    pub(crate) full_frames: crate::browser::Frames,
    pub(crate) covering: Vec<(WindowId, u64, gpui_kit::Bounds<gpui_kit::Pixels>)>,
    pub(crate) laid_over: Vec<(WindowId, u64, gpui_kit::Pixels, gpui_kit::EntityId)>,
    pub(crate) rechecking: Vec<WindowId>,
    pub(crate) pumping: bool,
    pub(crate) building: bool,
    pub(crate) cold: Vec<u64>,
    pub(crate) saved_pages: Option<String>,
    pub(crate) saved_page_tasks: Option<String>,
    pub(crate) saved_page_icons: Option<String>,
    pub(crate) saved_page_ids: Option<String>,
    pub(crate) favicons: std::collections::HashMap<String, crate::favicon::Slot>,
    pub(crate) saved_page_groups: Option<String>,
    pub task_side: bool,
    pub task_side_width: f32,
    pub tabs_beside: bool,
    pub(crate) new_windows: crate::browser::NewWindows,
    pub(crate) bot_runs:
        std::collections::HashMap<u64, std::collections::HashMap<u64, std::time::Instant>>,
    pub(crate) tooling: std::collections::HashMap<u64, usize>,
    pub(crate) popups_asked: Vec<String>,
    pub usage: Option<u64>,
    pub closed_pages: Vec<(String, Option<String>)>,
    pub(crate) browser_focus: Vec<(WindowId, WeakFocusHandle)>,
    pub focus_page: Option<u64>,
    pub focus_ai: bool,
    pub print_pdf: bool,
    pub(crate) remote: bool,
    pub(crate) calls: Arc<crate::browser::remote::Calls>,
    pub print_setup: crate::print_setup::PrintSetup,
    pub(crate) pdf_jobs: std::collections::VecDeque<crate::browser::PdfJob>,
    pub(crate) pdf_running: std::collections::HashSet<u64>,
    pub(crate) previews: std::collections::HashMap<u64, crate::browser::Preview>,
    pub(crate) preview_gen: u64,
    pub(crate) saves_after_preview: std::collections::HashMap<(u64, u64), Vec<(u64, PathBuf)>>,
    pub net: crate::artifact_net::Net,
    pub(crate) net_waiting: Vec<crate::artifact_net::Waiting>,
}

pub struct SharedTerms(pub Entity<Terms>);

impl Global for SharedTerms {}

pub(crate) fn keep_first(
    line: &str,
    dir: &std::path::Path,
    shell: &Shell,
) -> Result<Option<std::path::PathBuf>, String> {
    let wsl = match shell {
        Shell::Wsl { distro } => Some(distro.as_str()),
        _ => None,
    };
    let root = malakt_ai::safekeep::root();
    malakt_ai::safekeep::before(line, dir, wsl, root.as_deref())
}

pub fn command_shell(cx: &App) -> (Shell, bool) {
    match cx.try_global::<SharedTerms>() {
        Some(terms) => terms.0.read(cx).command_shell(),
        None => (Shell::standard(), false),
    }
}

pub fn ai_shell(cx: &App) -> Shell {
    match cx.try_global::<SharedTerms>() {
        Some(terms) => terms.0.read(cx).ai_shell(),
        None => Shell::standard(),
    }
}

pub fn acp_chosen(cx: &App) -> bool {
    cx.try_global::<SharedTerms>()
        .is_some_and(|terms| terms.0.read(cx).acp_profile.is_some())
}

pub fn first_wsl(cx: &App) -> Option<Shell> {
    let terms = cx.try_global::<SharedTerms>()?.0.read(cx);
    let mut shells = terms.profiles().iter().map(Shell::of_profile);
    shells.find(Shell::is_wsl)
}

pub fn usage_shell(cx: &App) -> Shell {
    match cx.try_global::<SharedTerms>() {
        Some(terms) => terms.0.read(cx).usage_shell(),
        None => Shell::standard(),
    }
}

pub fn profile_shell(id: Option<&str>, cx: &App) -> Shell {
    match (cx.try_global::<SharedTerms>(), id) {
        (Some(terms), Some(id)) => terms.0.read(cx).shell_of_profile_id(id),
        (Some(terms), None) => terms.0.read(cx).ai_shell(),
        (None, _) => Shell::standard(),
    }
}

pub fn agent_shell(id: Option<&str>, cx: &App) -> Shell {
    match (cx.try_global::<SharedTerms>(), id) {
        (Some(terms), None) => terms.0.read(cx).acp_shell(),
        _ => profile_shell(id, cx),
    }
}

pub fn agent_shell_label(id: Option<&str>, cx: &App) -> String {
    let named = id.and_then(|id| {
        let terms = cx.try_global::<SharedTerms>()?.0.read(cx);
        let profile = terms.profiles().iter().find(|p| p.id == id)?;
        Some(profile.name.clone())
    });
    named.unwrap_or_else(|| agent_shell(id, cx).name())
}

pub fn agent_shell_shown(chosen: Option<&str>, runs: Option<&str>, cx: &App) -> String {
    let actual = agent_shell_label(runs, cx);
    let Some(chosen) = chosen else {
        return say!("標準（{name}）", name = actual);
    };
    let picked = agent_shell_label(Some(chosen), cx);
    match picked == actual {
        true => picked,
        false => format!("{picked} → {actual}"),
    }
}

pub fn agent_shell_choices(cx: &App) -> Vec<(String, Option<String>)> {
    let mut out = vec![(
        say!("標準（{name}）", name = agent_shell(None, cx).name()),
        None,
    )];
    if let Some(terms) = cx.try_global::<SharedTerms>() {
        out.extend(
            terms
                .0
                .read(cx)
                .profiles()
                .iter()
                .map(|p| (p.name.clone(), Some(p.id.clone()))),
        );
    }
    out
}

pub fn init(cx: &mut App) {
    let db = db::shared(cx);
    let child = crate::ipc::is_child(cx);
    let terms = cx.new(|cx| Terms::new(db, child, cx));
    if child {
        mirror::mirror(&terms, cx);
    } else {
        mirror::share(&terms, cx);
    }
    cx.set_global(SharedTerms(terms));
}

pub fn shared(cx: &App) -> Entity<Terms> {
    cx.global::<SharedTerms>().0.clone()
}

impl Terms {
    fn new(db: Entity<Db>, remote: bool, cx: &mut Context<Self>) -> Self {
        let profile = db
            .read(cx)
            .store
            .setting(PROFILE_SETTING)
            .unwrap_or_default();
        let ai_profile = db
            .read(cx)
            .store
            .setting(AI_SHELL_SETTING)
            .unwrap_or_default();
        let usage_profile = db
            .read(cx)
            .store
            .setting(USAGE_SHELL_SETTING)
            .unwrap_or_default();
        let acp_profile = db
            .read(cx)
            .store
            .setting(ACP_SHELL_SETTING)
            .unwrap_or_default();
        let (page_events, events) = async_channel::unbounded();
        cx.spawn(async move |this, cx| {
            while let Ok((id, event)) = events.recv().await {
                let alive = this.update(cx, |this, cx| this.on_page_event(id, event, cx));
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.observe(&db, |this, _, cx| {
            this.reopen_kept(cx);
            this.refresh_artifacts(cx);
            this.rename_bot_tabs(cx);
        })
        .detach();
        let mut terms = Self {
            db,
            tabs: Vec::new(),
            pages: Vec::new(),
            active: None,
            ai_shown: false,
            hidden: Vec::new(),
            groups: Vec::new(),
            profiles: None,
            profile,
            ai_profile,
            usage_profile,
            acp_profile,
            next: 1,
            launch: launch_stamp(cx),
            place: None,
            error: None,
            idle_watch: None,
            cursor_home: None,
            focus_wanted: false,
            register_mcp: false,
            registered: std::collections::HashSet::new(),
            for_bot: None,
            wsl_folder: None,
            to_reopen: Vec::new(),
            focus_bar: false,
            show_downloads: false,
            page_events,
            frames: Default::default(),
            full_frames: Default::default(),
            covering: Vec::new(),
            laid_over: Vec::new(),
            rechecking: Vec::new(),
            pumping: false,
            building: false,
            cold: Vec::new(),
            saved_pages: None,
            saved_page_tasks: None,
            saved_page_icons: None,
            saved_page_ids: None,
            favicons: Default::default(),
            saved_page_groups: None,
            task_side: false,
            task_side_width: crate::browser::TASK_SIDE_WIDTH,
            tabs_beside: false,
            new_windows: Default::default(),
            bot_runs: Default::default(),
            tooling: Default::default(),
            popups_asked: Vec::new(),
            usage: None,
            closed_pages: Vec::new(),
            browser_focus: Vec::new(),
            focus_page: None,
            focus_ai: false,
            print_pdf: true,
            remote,
            calls: Default::default(),
            print_setup: Default::default(),
            pdf_jobs: Default::default(),
            pdf_running: Default::default(),
            previews: Default::default(),
            preview_gen: 0,
            saves_after_preview: Default::default(),
            net: Default::default(),
            net_waiting: Vec::new(),
        };
        if !remote {
            terms.reload_net(cx);
            terms.restore_next_id(cx);
            terms.restore_pages(cx);
            terms.restore_task_side(cx);
            terms.restore_tabs_beside(cx);
            terms.settle_active();
            terms.restore_print_setup(cx);
            terms.load_kept(cx);
        }
        terms
    }

    fn restore_print_setup(&mut self, cx: &mut Context<Self>) {
        let saved = self
            .db
            .read(cx)
            .store
            .setting(crate::print_setup::SETTING)
            .map_err(|e| e.to_string())
            .and_then(|saved| match saved {
                Some(saved) => serde_json::from_str(&saved).map_err(|e| e.to_string()),
                None => Ok(Default::default()),
            });
        match saved {
            Ok(setup) => self.print_setup = setup,
            Err(e) => self.fail(say!("前に使った印刷の設定を読めませんでした: {e}", e), cx),
        }
    }

    pub fn set_print_setup(
        &mut self,
        setup: crate::print_setup::PrintSetup,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if self.print_setup == setup {
            return Ok(());
        }
        if self.ask_owner(cx, || mirror::Cmd::SetPrintSetup {
            setup: setup.clone(),
        }) {
            return Ok(());
        }
        let value = serde_json::to_string(&setup)
            .map_err(|e| say!("印刷の設定を保存できませんでした: {e}", e))?;
        self.db
            .update(cx, |db, _| {
                db.store
                    .set_setting(crate::print_setup::SETTING, Some(&value))
            })
            .map_err(|e| say!("印刷の設定を保存できませんでした: {e}", e))?;
        self.print_setup = setup;
        cx.notify();
        Ok(())
    }

    pub fn ai_shell(&self) -> Shell {
        match self.ai_profile.as_deref() {
            Some(id) => self.shell_of_profile_id(id),
            None => Shell::standard(),
        }
    }

    pub fn usage_shell(&self) -> Shell {
        match self.usage_profile.as_deref() {
            Some(id) => self.shell_of_profile_id(id),
            None => self.ai_shell(),
        }
    }

    pub fn acp_shell(&self) -> Shell {
        match self.acp_profile.as_deref() {
            Some(id) => self.shell_of_profile_id(id),
            None => self.standard_acp_shell(),
        }
    }

    pub fn standard_acp_shell(&self) -> Shell {
        Some(self.ai_shell())
            .filter(|shell| !shell.is_wsl())
            .unwrap_or_else(Shell::standard)
    }

    fn shell_of_profile_id(&self, id: &str) -> Shell {
        match self.profiles().iter().find(|p| p.id == id) {
            Some(profile) => Shell::of_profile(profile),
            None => shell_of_id(id),
        }
    }

    pub(crate) fn follow_saved(&mut self, cx: &mut Context<Self>) {
        let beside = self.tabs_beside;
        self.restore_tabs_beside(cx);
        let store = &self.db.read(cx).store;
        let saved = |key| store.setting(key).unwrap_or_default();
        let ai = saved(AI_SHELL_SETTING);
        let acp = saved(ACP_SHELL_SETTING);
        let usage = saved(USAGE_SHELL_SETTING);
        let moved = ai != self.ai_profile || acp != self.acp_profile;
        if beside == self.tabs_beside && !moved && usage == self.usage_profile {
            return;
        }
        self.ai_profile = ai;
        self.acp_profile = acp;
        self.usage_profile = usage;
        if moved {
            crate::ai::agents::standard_shell_moved(cx);
        }
        cx.notify();
    }

    pub fn set_usage_profile(&mut self, id: Option<&str>, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || mirror::Cmd::SetUsageProfile {
            id: id.map(str::to_owned),
        }) {
            return;
        }
        if self.usage_profile.as_deref() == id {
            return;
        }
        let saved = self
            .db
            .update(cx, |db, _| db.store.set_setting(USAGE_SHELL_SETTING, id));
        match saved {
            Ok(()) => {
                self.usage_profile = id.map(str::to_owned);
                cx.notify();
            }
            Err(e) => self.fail(say!("使用量のシェルを保存できませんでした: {e}", e), cx),
        }
    }

    pub fn set_acp_profile(&mut self, id: Option<&str>, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || mirror::Cmd::SetAcpProfile {
            id: id.map(str::to_owned),
        }) {
            return;
        }
        if self.acp_profile.as_deref() == id {
            return;
        }
        let saved = self
            .db
            .update(cx, |db, _| db.store.set_setting(ACP_SHELL_SETTING, id));
        match saved {
            Ok(()) => {
                self.acp_profile = id.map(str::to_owned);
                crate::ai::agents::standard_shell_moved(cx);
                cx.notify();
            }
            Err(e) => self.fail(say!("ACP のシェルを保存できませんでした: {e}", e), cx),
        }
    }

    pub fn command_shell(&self) -> (Shell, bool) {
        match self.active_tab() {
            Some(tab) => (Shell::of_profile(&tab.profile), true),
            None => (self.ai_shell(), false),
        }
    }

    pub fn set_ai_profile(&mut self, id: Option<&str>, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || mirror::Cmd::SetAiProfile {
            id: id.map(str::to_owned),
        }) {
            return;
        }
        if self.ai_profile.as_deref() == id {
            return;
        }
        let saved = self
            .db
            .update(cx, |db, _| db.store.set_setting(AI_SHELL_SETTING, id));
        match saved {
            Ok(()) => {
                self.ai_profile = id.map(str::to_owned);
                crate::ai::agents::standard_shell_moved(cx);
                cx.notify();
            }
            Err(e) => self.fail(say!("AI のタブのシェルを保存できませんでした: {e}", e), cx),
        }
    }

    pub fn profiles(&self) -> &[Profile] {
        self.profiles.as_deref().unwrap_or_default()
    }

    pub fn set_profiles(&mut self, profiles: Vec<Profile>, cx: &mut Context<Self>) {
        self.profiles = Some(profiles);
        cx.notify();
    }

    pub fn load_profiles(&mut self, cx: &mut Context<Self>) {
        if self.profiles.is_some() || self.remote {
            return;
        }
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async { malakt_term::profile::detect() })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.profiles.is_none() {
                    this.profiles = Some(found);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn default_profile(&self) -> Option<&Profile> {
        malakt_term::profile::pick(self.profiles(), self.profile.as_deref())
    }

    pub fn tab(&self, id: u64) -> Option<&Tab> {
        self.tabs.iter().find(|tab| tab.id == id)
    }

    pub fn active_tab(&self) -> Option<&Tab> {
        self.active.and_then(|id| self.tab(id))
    }

    pub fn ai_label(&self, cx: &App) -> SharedString {
        let bot = crate::ai::shell_owner(cx)
            .read(cx)
            .current_bot(cx)
            .map_or_else(|_| "AI".to_owned(), |bot| bot.name);
        say!("{bot}（ターミナル）", bot).into()
    }

    pub fn active_label(&self, cx: &App) -> SharedString {
        match self.active {
            Some(id) => match (self.tab(id), self.page(id)) {
                (Some(tab), _) => tab.label(),
                (None, Some(page)) => page.label(),
                (None, None) => self.ai_label(cx),
            },
            None => self.ai_label(cx),
        }
    }

    pub fn activate(&mut self, id: Option<u64>, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || mirror::Cmd::Activate { id }) {
            return;
        }
        let shown_here =
            |id: u64| self.tab(id).is_some() || self.page(id).is_some_and(|page| !page.popup);
        if id.is_none_or(shown_here) {
            if let Some(id) = id {
                self.hidden.retain(|hidden| *hidden != id);
                self.open_group(id);
            }
            self.active = id;
            self.focus_wanted = id.is_some_and(|id| self.tab(id).is_some());
            let blank = id
                .and_then(|id| self.page(id))
                .map(|page| page.url == crate::browser::BLANK);
            self.focus_bar = blank == Some(true);
            self.focus_page = id.filter(|_| blank == Some(false));
            self.focus_ai = id.is_none();
            cx.notify();
        }
    }

    pub fn order(&self) -> Vec<u64> {
        let mut ids: Vec<u64> = self
            .tabs
            .iter()
            .map(|tab| tab.id)
            .chain(
                self.pages
                    .iter()
                    .filter(|page| !page.popup)
                    .map(|page| page.id),
            )
            .filter(|id| !self.hidden.contains(id))
            .collect();
        ids.sort_unstable();
        self.grouped(ids)
    }

    pub fn background(&self) -> Vec<u64> {
        self.hidden
            .iter()
            .copied()
            .filter(|id| self.tab(*id).is_some())
            .collect()
    }

    fn runs(&self, id: u64) -> bool {
        self.tab(id).is_some_and(|tab| tab.exit.is_none())
    }

    fn strip(&self) -> Vec<Option<u64>> {
        self.ai_visible()
            .then_some(None)
            .into_iter()
            .chain(
                self.order()
                    .into_iter()
                    .filter(|id| self.active == Some(*id) || !self.in_collapsed_group(*id))
                    .map(Some),
            )
            .collect()
    }

    pub fn ai_visible(&self) -> bool {
        self.ai_shown || self.order().is_empty()
    }

    pub fn show_ai(&mut self, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || mirror::Cmd::ShowAi) {
            return;
        }
        self.ai_shown = true;
        self.activate(None, cx);
    }

    pub fn hide_ai(&mut self, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || mirror::Cmd::HideAi) {
            return;
        }
        let Some(next) = self.order().first().copied() else {
            return;
        };
        self.ai_shown = false;
        if self.active.is_none() {
            self.activate(Some(next), cx);
        }
        cx.notify();
    }

    pub fn settle_active(&mut self) -> bool {
        if self.active.is_some() || self.ai_visible() {
            return false;
        }
        self.active = self.order().first().copied();
        true
    }

    pub fn step_tab(&mut self, forward: bool, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || mirror::Cmd::StepTab { forward }) {
            return;
        }
        let strip = self.strip();
        let at = strip.iter().position(|id| *id == self.active).unwrap_or(0);
        let len = strip.len();
        let next = if forward {
            (at + 1) % len
        } else {
            (at + len - 1) % len
        };
        self.activate(strip[next], cx);
    }

    pub fn select_tab(&mut self, n: usize, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || mirror::Cmd::SelectTab { n }) {
            return;
        }
        let strip = self.strip();
        let at = if n >= 9 {
            strip.len() - 1
        } else {
            n.max(1) - 1
        };
        if let Some(id) = strip.get(at) {
            self.activate(*id, cx);
        }
    }

    pub fn close_active(&mut self, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || mirror::Cmd::CloseActive) {
            return;
        }
        if let Some(id) = self.active {
            self.close(id, cx);
        }
    }

    pub fn open(
        &mut self,
        profile: Option<&str>,
        task: Option<TaskContext>,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        if self.ask_owner(cx, || mirror::Cmd::Open {
            profile: profile.map(str::to_owned),
            task: task.clone(),
        }) {
            return None;
        }
        self.open_tab(profile, true, task, None, cx)
    }

    pub fn open_agent(
        &mut self,
        shell: &str,
        dir: &std::path::Path,
        line: impl Fn(&Shell) -> String,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        self.error = None;
        if !self.db.read(cx).unlocked {
            return None;
        }
        if self.profiles.is_none() {
            self.profiles = Some(malakt_term::profile::detect());
        }
        let known = self.profiles().iter().any(|p| p.id == shell);
        if let Some(distro) = shell.strip_prefix("wsl:").filter(|_| !known) {
            self.fail(
                say!(
                    "会話を開けませんでした: WSL の {distro} が見つかりません。",
                    distro
                ),
                cx,
            );
            return None;
        }
        if !dir.is_dir() {
            self.fail(
                say!(
                    "会話を開けませんでした: フォルダー {dir} が見つかりません。",
                    dir = dir.display()
                ),
                cx,
            );
            return None;
        }
        let id = self.open_tab(
            known.then_some(shell),
            false,
            None,
            Some(dir.to_owned()),
            cx,
        )?;
        if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) {
            let line = format!("{}\r", line(&Shell::of_profile(&tab.profile)));
            tab.terminal.input(&line);
            tab.start_input = Some(line);
        }
        Some(id)
    }

    pub(crate) fn open_to_sign_in(
        &mut self,
        chosen: Option<&str>,
        shell: &Shell,
        line: &str,
        cx: &mut Context<Self>,
    ) {
        let profile = self.profile_to_type_in(chosen, shell);
        let Some(id) = self.open_tab(profile.as_deref(), false, None, None, cx) else {
            return;
        };
        if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) {
            let line = format!("{line}\r");
            tab.terminal.input(&line);
            tab.start_input = Some(line);
        }
    }

    fn open_tab(
        &mut self,
        profile: Option<&str>,
        remember: bool,
        task: Option<TaskContext>,
        dir: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        self.error = None;
        if !self.db.read(cx).unlocked {
            return None;
        }
        self.open_unguarded(profile, remember, task, dir, cx)
    }

    fn open_unguarded(
        &mut self,
        profile: Option<&str>,
        remember: bool,
        task: Option<TaskContext>,
        dir: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        self.error = None;
        if self.profiles.is_none() {
            self.profiles = Some(malakt_term::profile::detect());
        }
        let wanted = profile.or(self.profile.as_deref());
        let Some(found) = malakt_term::profile::pick(self.profiles(), wanted).cloned() else {
            self.fail(say!("開けるシェルが見つかりませんでした。").to_owned(), cx);
            return None;
        };
        let chosen = profile.filter(|id| remember && self.profile.as_deref() != Some(id));
        if let Some(chosen) = chosen {
            let saved = self.db.update(cx, |db, _| {
                db.store.set_setting(PROFILE_SETTING, Some(chosen))
            });
            match saved {
                Ok(()) => self.profile = Some(chosen.to_owned()),
                Err(e) => {
                    self.fail(say!("シェルの選択を保存できませんでした: {e}", e), cx);
                }
            }
        }
        let dir = task
            .as_ref()
            .and_then(|task| task.dir.clone())
            .or(dir)
            .or_else(dirs::home_dir);
        let mut options = Options::of(&found, dir);
        if let Some(folder) = self.wsl_folder.take() {
            if found.kind == malakt_term::profile::Kind::Wsl {
                options.args.extend(["--cd".to_owned(), folder]);
            }
        }
        if let Some((cols, rows)) = self.place {
            options.cols = cols;
            options.rows = rows;
        }
        let mut wslenv: Vec<String> = options
            .env
            .iter()
            .map(|(name, _)| format!("{name}/u"))
            .collect();
        for (name, value) in crate::mcp::shell_env() {
            if name == crate::profiles::ENV {
                wslenv.push(name.clone());
            } else {
                wslenv.push(format!("{name}/p"));
            }
            options.env.push((name, value));
        }
        if let Some(task) = &task {
            for (name, value) in [
                ("MALAKT_TASK_ID", task.id.clone()),
                ("MALAKT_TASK_TITLE", task.title.clone()),
                ("MALAKT_WORKSPACE", task.workspace.clone()),
            ] {
                wslenv.push(name.to_owned());
                options.env.push((name.to_owned(), value));
            }
        }
        if let Some(bot) = &self.for_bot {
            wslenv.push(crate::mcp::ENV_BOT.to_owned());
            options
                .env
                .push((crate::mcp::ENV_BOT.to_owned(), bot.clone()));
        }
        if found.kind != malakt_term::profile::Kind::Wsl {
            let exe = std::env::current_exe().ok();
            let dir = exe.as_deref().and_then(std::path::Path::parent);
            let before = std::env::var_os("PATH").unwrap_or_default();
            if let Some(path) = dir.and_then(|dir| path_with(&before, dir)) {
                options.env.push(("PATH".to_owned(), path));
            }
        }
        let job = (found.kind == malakt_term::profile::Kind::Wsl).then(malakt_core::new_id);
        if let Some(job) = &job {
            let (name, value) = malakt_ai::shell::wsl_terminal_env(job);
            wslenv.push(name.clone());
            options.env.push((name, value));
        }
        if found.kind == malakt_term::profile::Kind::Wsl {
            let before = std::env::var("WSLENV").unwrap_or_default();
            options
                .env
                .push(("WSLENV".to_owned(), wsl_env(&before, &wslenv)));
        }
        if let Some(locale) = default_locale(|name| std::env::var(name).ok()) {
            options.env.push(("LANG".to_owned(), locale.to_owned()));
        }
        self.register_agents(&found, &options.env, cx);
        let id = self.next;
        let terminal = match self.start(id, 0, &options, cx) {
            Ok(terminal) => terminal,
            Err(e) => {
                self.fail(
                    say!("{name} を起動できませんでした: {e}", name = found.name, e),
                    cx,
                );
                return None;
            }
        };
        self.take_id(cx);
        self.tabs.push(Tab {
            id,
            shell: found.name.clone().into(),
            task: task.map(|task| task.title.into()),
            title: None,
            bot: None,
            bot_id: None,
            bot_given: None,
            bot_number: 0,
            lent: false,
            agent: None,
            resume: None,
            agent_dir: None,
            agent_cd: None,
            terminal,
            load: job.as_ref().map(|_| malakt_ai::shell::WslSession::open()),
            job,
            quiet: None,
            paths: found.path_style(cfg!(windows)),
            profile: found.clone(),
            env: options.env.clone(),
            options,
            start_input: None,
            run: 0,
            exit: None,
            retrying: false,
            retries: 0,
            retry_task: None,
            watchers: Vec::new(),
            settle: None,
        });
        self.active = Some(id);
        self.focus_wanted = true;
        cx.notify();
        Some(id)
    }

    fn start(
        &mut self,
        id: u64,
        run: u64,
        options: &Options,
        cx: &mut Context<Self>,
    ) -> std::io::Result<Arc<Terminal>> {
        let (tx, rx, pending) = events();
        let terminal = Arc::new(Terminal::spawn(options, tx)?);
        cx.spawn(async move |this, cx| {
            while let Ok(first) = rx.recv().await {
                let mut events = vec![first];
                while let Ok(event) = rx.try_recv() {
                    events.push(event);
                }
                let alive = this.update(cx, |this, cx| {
                    for event in events {
                        if event == malakt_term::Event::Wakeup {
                            pending.store(false, Ordering::Release);
                        }
                        this.on_event(id, run, event, cx);
                    }
                    cx.notify();
                    this.tab(id).is_some_and(|tab| tab.run == run)
                });
                if !alive.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
        Ok(terminal)
    }

    pub fn restart(&mut self, id: u64, cx: &mut Context<Self>) -> bool {
        if self.ask_owner(cx, || mirror::Cmd::Restart { id }) {
            return true;
        }
        self.relaunch(id, true, cx)
    }

    fn relaunch(&mut self, id: u64, by_hand: bool, cx: &mut Context<Self>) -> bool {
        let Some(tab) = self.tab(id) else {
            return false;
        };
        let mut options = tab.options.clone();
        if let Some((cols, rows)) = self.place {
            options.cols = cols;
            options.rows = rows;
        }
        let (run, name, start_input) = (tab.run + 1, tab.shell.clone(), tab.start_input.clone());
        let terminal = match self.start(id, run, &options, cx) {
            Ok(terminal) => terminal,
            Err(e) => {
                if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) {
                    tab.retrying = false;
                    tab.retry_task = None;
                }
                self.fail(say!("{name} を起動し直せませんでした: {e}", name, e), cx);
                return false;
            }
        };
        if let Some(line) = &start_input {
            terminal.input(line);
        }
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) else {
            return false;
        };
        tab.terminal = terminal;
        tab.load = tab
            .job
            .as_ref()
            .map(|_| malakt_ai::shell::WslSession::open());
        tab.quiet = None;
        tab.run = run;
        tab.title = None;
        tab.exit = None;
        tab.retrying = false;
        tab.retry_task = None;
        if by_hand {
            tab.retries = 0;
        }
        if tab.bot.is_some() {
            self.watch_idle(cx);
        }
        if self.active == Some(id) {
            self.focus_wanted = true;
        }
        cx.notify();
        true
    }

    fn retry_later(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) else {
            return;
        };
        if tab.terminal.typed() || tab.retries >= RETRIES {
            return;
        }
        let wait = RETRY_WAIT * 2u32.pow(tab.retries);
        tab.retries += 1;
        tab.retrying = true;
        let run = tab.run;
        tab.retry_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |this, cx| {
                if this
                    .tab(id)
                    .is_some_and(|tab| tab.run == run && tab.retrying)
                {
                    this.relaunch(id, false, cx);
                }
            });
        }));
    }

    fn on_event(&mut self, id: u64, run: u64, event: malakt_term::Event, cx: &mut Context<Self>) {
        use malakt_term::Event;
        let Some(at) = self
            .tabs
            .iter()
            .position(|tab| tab.id == id && tab.run == run)
        else {
            return;
        };
        match event {
            Event::Wakeup => self.settle_replicas(id, cx),
            Event::Bell => {}
            Event::Title(title) => {
                self.tabs[at].title = title.filter(|t| !t.trim().is_empty()).map(Into::into);
            }
            Event::Copy(text) => cx.write_to_clipboard(ClipboardItem::new_string(text)),
            Event::Exit(_) if self.tabs[at].exit.is_some() => {}
            Event::Exit(Some(0)) => self.end(id, cx),
            Event::Exit(code) => {
                self.tabs[at].load = None;
                self.tabs[at].exit = Some(code);
                self.retry_later(id, cx);
            }
        }
    }

    pub(crate) fn shelled(&self) -> Vec<crate::idle::Shelled> {
        use crate::idle::Shelled;
        let live = self.tabs.iter().filter(|tab| tab.exit.is_none());
        live.map(|tab| match &tab.job {
            _ if tab.terminal.line_open() => Shelled::Typing,
            Some(job) => Shelled::Wsl {
                distro: tab.profile.name.clone(),
                job: job.clone(),
                sent: tab.terminal.sent_ago(),
            },
            None => Shelled::Native {
                pid: tab.terminal.pid(),
                sent: tab.terminal.sent_ago(),
                unprompted: tab.terminal.unprompted(),
            },
        })
        .collect()
    }

    pub fn close_all(&mut self, cx: &mut Context<Self>) {
        if self.remote {
            return;
        }
        self.tabs.clear();
        self.pages.clear();
        self.hidden.clear();
        self.groups.clear();
        self.active = None;
        cx.notify();
    }

    pub fn close(&mut self, id: u64, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || mirror::Cmd::Close { id }) {
            return;
        }
        if !self.runs(id) {
            self.end_here(id, cx);
            return;
        }
        let order = self.order();
        if !order.contains(&id) {
            return;
        }
        self.hidden.push(id);
        self.left_strip(id, &order, cx);
    }

    pub fn end(&mut self, id: u64, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || mirror::Cmd::End { id }) {
            return;
        }
        self.end_here(id, cx);
    }

    fn end_here(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(page) = self.page(id).filter(|page| page.popup) {
            let window = page.popup_window;
            self.remove_page(id, cx);
            if let Some(window) = window {
                cx.defer(move |cx| {
                    crate::webview::settle();
                    let _ = window.update(cx, |_, window, _| window.remove_window());
                });
            }
            cx.notify();
            return;
        }
        let order = self.order();
        self.forget_in_groups(id);
        let was_hidden = self.hidden.contains(&id);
        self.hidden.retain(|hidden| *hidden != id);
        if let Some(found) = self.tabs.iter().position(|tab| tab.id == id) {
            self.tabs.remove(found);
        } else if !self.remove_page(id, cx) {
            return;
        }
        if was_hidden {
            cx.notify();
            return;
        }
        self.left_strip(id, &order, cx);
    }

    fn left_strip(&mut self, id: u64, order: &[u64], cx: &mut Context<Self>) {
        let Some(at) = order.iter().position(|have| *have == id) else {
            return;
        };
        if self.active == Some(id) {
            let next = order
                .get(at + 1)
                .or_else(|| at.checked_sub(1).and_then(|at| order.get(at)))
                .copied();
            self.activate(next, cx);
        }
        if !self.ai_shown && order.len() == 1 {
            cx.defer(|cx| {
                if let Some(session) = cx.try_global::<crate::ai::SharedSession>() {
                    session.0.clone().update(cx, |s, cx| {
                        let docked = match s.shell_place {
                            crate::ai::ShellPlace::Docked => true,
                            crate::ai::ShellPlace::Closed => s.shell_of.is_some(),
                            _ => false,
                        };
                        if docked {
                            s.put_shell(crate::ai::ShellPlace::Closed, None, cx);
                        }
                    })
                }
            });
        }
        cx.notify();
    }

    pub fn type_mcp_command(&mut self, agent: crate::mcp_register::Agent, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || mirror::Cmd::TypeMcp { agent }) {
            return;
        }
        let Some(tab) = self.active_tab().filter(|tab| tab.exit.is_none()) else {
            return;
        };
        let command = crate::mcp_register::command(agent, &tab.profile.id, tab.paths);
        tab.terminal.clear_selection();
        tab.terminal.paste(&command);
        self.focus_wanted = true;
        cx.notify();
    }

    fn show_error(&mut self, text: SharedString, cx: &mut Context<Self>) {
        crate::db::record_faults(&self.db, std::slice::from_ref(&text), cx);
        self.error = Some(text);
        cx.notify();
    }

    pub fn add_to_cursor(&mut self, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || mirror::Cmd::AddToCursor) {
            return;
        }
        let Some(tab) = self.active_tab() else {
            return;
        };
        let (profile, env) = (tab.profile.clone(), tab.env.clone());
        let home = self.cursor_home.clone();
        self.error = None;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let exe = env.iter().find(|(name, _)| name == crate::mcp::ENV_BIN);
                    let exe = exe.map(|(_, exe)| exe.clone()).unwrap_or_default();
                    crate::mcp_register::register_cursor(&profile, &exe, &env, home.as_deref())
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(Some(_)) => {}
                    Ok(None) => this.show_error(
                        say!("Cursor のフォルダー（~/.cursor）が見つかりません。").into(),
                        cx,
                    ),
                    Err(reason) => this.show_error(
                        say!("Cursor に登録できませんでした: {reason}", reason).into(),
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn register_agents(
        &mut self,
        profile: &Profile,
        env: &[(String, String)],
        cx: &mut Context<Self>,
    ) {
        if !self.register_mcp || self.registered.contains(&profile.id) {
            return;
        }
        let Some((_, exe)) = env.iter().find(|(name, _)| name == crate::mcp::ENV_BIN) else {
            return;
        };
        self.registered.insert(profile.id.clone());
        let steps: Vec<_> = crate::mcp_register::Agent::ALL
            .into_iter()
            .map(|agent| {
                (
                    agent,
                    crate::mcp_register::steps(agent, profile, exe, cfg!(windows)),
                )
            })
            .collect();
        let (profile, exe, env) = (profile.clone(), exe.clone(), env.to_vec());
        let home = self.cursor_home.clone();
        let name = profile.name.clone();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REGISTER_WAIT).await;
            let failed = cx
                .background_executor()
                .spawn(async move {
                    if let Err(reason) = crate::mcp_register::install_command(&profile, &env) {
                        return vec![say!("malakt-mahoz コマンド: {reason}", reason)];
                    }
                    let mut failed = Vec::new();
                    for (agent, steps) in &steps {
                        if let Err(reason) = crate::mcp_register::register(steps, &env) {
                            failed.push(format!("{}: {reason}", agent.label()));
                        }
                    }
                    if let Err(reason) =
                        crate::mcp_register::register_cursor(&profile, &exe, &env, home.as_deref())
                    {
                        failed.push(format!("Cursor: {reason}"));
                    }
                    failed
                })
                .await;
            if !failed.is_empty() {
                let _ = this.update(cx, |this, cx| {
                    this.fail(
                        say!(
                            "{name} で MCP を登録できませんでした（{failed}）",
                            name,
                            failed = failed.join(say!("、"))
                        ),
                        cx,
                    );
                });
            }
        })
        .detach();
    }

    pub fn set_place(&mut self, place: (usize, usize), cx: &mut Context<Self>) {
        if self.place == Some(place) {
            return;
        }
        if self.ask_owner(cx, || mirror::Cmd::SetPlace { place }) {
            return;
        }
        self.place = Some(place);
    }

    pub fn set_focus(&mut self, wanted: bool, ai: bool, cx: &mut Context<Self>) {
        if self.focus_wanted == wanted && self.focus_ai == ai {
            return;
        }
        if self.ask_owner(cx, || mirror::Cmd::SetFocus { wanted, ai }) {
            return;
        }
        self.focus_wanted = wanted;
        self.focus_ai = ai;
        cx.notify();
    }

    pub fn clear_line(&mut self, cx: &mut Context<Self>) {
        if self.error.is_none() {
            return;
        }
        if self.ask_owner(cx, || mirror::Cmd::ClearLine) {
            return;
        }
        self.error = None;
        cx.notify();
    }

    pub fn open_agent_run(
        &mut self,
        run: &malakt_core::AgentRun,
        program: Option<String>,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        if self.ask_owner(cx, || mirror::Cmd::OpenAgent {
            run: run.clone(),
            program: program.clone(),
        }) {
            return None;
        }
        let cli = malakt_ai::agent::Cli::from_key(&run.cli)?;
        let open = self.tabs.iter().find(|tab| tab.holds(&run.id));
        if let Some(id) = open.map(|tab| tab.id) {
            self.activate(Some(id), cx);
            return Some(id);
        }
        let program = program.unwrap_or_else(|| cli.program().to_owned());
        let dir = PathBuf::from(&run.dir);
        let line = |shell: &Shell| {
            malakt_ai::agent::resume_line(shell, cli, &program, &run.id, run.inner.as_deref())
        };
        let id = self.open_agent(&run.shell, &dir, line, cx)?;
        if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) {
            tab.terminal.mark_launch();
            tab.agent = Some(cli);
            tab.resume = Some(run.clone());
        }
        Some(id)
    }

    pub(crate) fn fail(&mut self, text: String, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || mirror::Cmd::Fail { text: text.clone() }) {
            return;
        }
        self.show_error(text.into(), cx);
    }
}

fn hsla(rgb: u32) -> Hsla {
    gpui_kit::rgb(rgb).into()
}

#[derive(Debug, Clone, PartialEq)]
struct Segment {
    col: usize,
    text: String,
    fg: u32,
    style: u8,
}

const TEXT_STYLE: u8 = style::BOLD | style::ITALIC | style::UNDERLINE | style::STRIKE;

fn segments(snapshot: &Snapshot, row: usize) -> Vec<Segment> {
    let start = row * snapshot.cols;
    let mut out: Vec<Segment> = Vec::new();
    let mut open = false;
    for col in 0..snapshot.cols {
        let cell = snapshot.cells[start + col];
        let look = cell.style & TEXT_STYLE;
        let plain = look & (style::UNDERLINE | style::STRIKE) == 0;
        if cell.style & style::SPACER != 0 || (cell.c == ' ' && plain) {
            open = false;
            continue;
        }
        let ascii = cell.c.is_ascii() && cell.style & style::WIDE == 0;
        if let Some(last) = out.last_mut().filter(|_| open && ascii) {
            if last.fg == cell.fg && last.style == look {
                last.text.push(cell.c);
                continue;
            }
        }
        let mut text = String::from(cell.c);
        if let Ok(at) = snapshot
            .combining
            .binary_search_by_key(&(start + col), |(at, _)| *at)
        {
            text.push_str(&snapshot.combining[at].1);
        }
        out.push(Segment {
            col,
            text,
            fg: cell.fg,
            style: look,
        });
        open = ascii;
    }
    out
}

fn backgrounds(snapshot: &Snapshot, row: usize) -> Vec<(Range<usize>, u32)> {
    let start = row * snapshot.cols;
    let mut out: Vec<(Range<usize>, u32)> = Vec::new();
    for col in 0..snapshot.cols {
        let cell = snapshot.cells[start + col];
        let color = if cell.style & style::SELECTED != 0 {
            malakt_term::SELECTION
        } else {
            cell.bg
        };
        if color == malakt_term::BACKGROUND {
            continue;
        }
        match out.last_mut() {
            Some((range, last)) if range.end == col && *last == color => range.end = col + 1,
            _ => out.push((col..col + 1, color)),
        }
    }
    out
}

pub struct TermPane {
    terms: Entity<Terms>,
    pub focus: FocusHandle,
    ime: Option<String>,
    origin: Point<Pixels>,
    cell: Size<Pixels>,
    screen: Bounds<Pixels>,
    selecting: bool,
    reported: Option<(usize, usize)>,
    wheel: f32,
    scroll: crate::scroll::TermScroll,
    hover: Option<(usize, usize)>,
    link: Option<malakt_term::Link>,
    opened: bool,
    _subscriptions: Vec<Subscription>,
}

fn opens_links(mods: Modifiers) -> bool {
    if cfg!(target_os = "macos") {
        mods.platform && !mods.control && !mods.alt && !mods.shift
    } else {
        mods.control && !mods.platform && !mods.alt && !mods.shift
    }
}

fn passes_to_app(keystroke: &Keystroke) -> bool {
    let mods = keystroke.modifiers;
    let name = keystroke.key.as_str();
    if mods.control && !mods.alt && name == "tab" {
        return true;
    }
    if cfg!(target_os = "macos") {
        return false;
    }
    let plain = !mods.control && !mods.alt && !mods.shift;
    let keys_help = mods.control && mods.shift && !mods.alt && matches!(name, "/" | "?");
    let text_size = mods.control && !mods.alt && matches!(name, "=" | "+" | ";" | "-" | "0");
    keys_help
        || text_size
        || (plain && name == "f11")
        || (mods.control
            && mods.alt
            && !mods.shift
            && matches!(name, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9"))
}

impl TermPane {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let terms = shared(cx);
        let focus = cx.focus_handle();
        let weak = cx.weak_entity();
        let subscriptions = vec![
            cx.observe(&terms, |_, _, cx| cx.notify()),
            cx.intercept_keystrokes(move |event, window, cx| {
                let _ = weak.update(cx, |this, cx| {
                    if this.focus.is_focused(window) && this.key_down(&event.keystroke, cx) {
                        cx.stop_propagation();
                    }
                });
            }),
        ];
        Self {
            terms,
            focus,
            ime: None,
            origin: Point::default(),
            cell: size(px(8.), px(16.)),
            screen: Bounds::default(),
            selecting: false,
            reported: None,
            wheel: 0.,
            scroll: Default::default(),
            hover: None,
            link: None,
            opened: false,
            _subscriptions: subscriptions,
        }
    }

    pub fn is_focused(&self, window: &Window) -> bool {
        self.focus.is_focused(window)
    }

    fn terminal(&self, cx: &App) -> Option<Arc<Terminal>> {
        self.terms
            .read(cx)
            .active_tab()
            .map(|tab| tab.terminal.clone())
    }

    fn key_down(&mut self, keystroke: &Keystroke, cx: &mut Context<Self>) -> bool {
        let Some(terminal) = self.terminal(cx) else {
            return false;
        };
        let mods = keystroke.modifiers;
        let name = keystroke.key.as_str();
        if let Some(id) = self.exited_tab(cx) {
            let plain = !mods.control && !mods.alt && !mods.shift && !mods.platform;
            if plain && name == "enter" && self.ime.is_none() {
                self.terms.update(cx, |terms, cx| terms.restart(id, cx));
                return true;
            }
        }
        let combo = if cfg!(target_os = "macos") {
            mods.platform && !mods.control
        } else {
            mods.control && mods.shift && !mods.alt
        };
        if combo {
            return match name {
                "c" => {
                    self.copy(&terminal, cx);
                    true
                }
                "v" => {
                    self.paste(&terminal, cx);
                    true
                }
                "a" => {
                    terminal.select_all();
                    cx.notify();
                    true
                }
                _ => false,
            };
        }
        if mods.platform {
            return false;
        }
        if passes_to_app(keystroke) {
            return false;
        }
        if name == "insert" && mods.shift {
            self.paste(&terminal, cx);
            return true;
        }
        let stops = name == "c" && mods.control && !mods.alt && !cfg!(target_os = "macos");
        if stops && terminal.selected_text().is_some() {
            self.copy(&terminal, cx);
            terminal.clear_selection();
            cx.notify();
            return true;
        }
        if cfg!(windows) && name == "v" && mods.control && !mods.alt {
            self.paste(&terminal, cx);
            return true;
        }
        if mods.shift && !terminal.alt_screen() && matches!(name, "pageup" | "pagedown") {
            terminal.page(name == "pageup");
            cx.notify();
            return true;
        }
        if self.ime.is_some() {
            return false;
        }
        let single = name.chars().count() == 1;
        if cfg!(target_os = "macos") && mods.alt && !mods.control && single {
            return false;
        }
        if name == "space" && !mods.control && !mods.alt {
            terminal.clear_selection();
            terminal.input(" ");
            return true;
        }
        let key = Key {
            name,
            ctrl: mods.control,
            alt: mods.alt,
            shift: mods.shift,
        };
        if terminal.key(&key) {
            terminal.clear_selection();
            cx.notify();
            return true;
        }
        false
    }

    fn exited_tab(&self, cx: &App) -> Option<u64> {
        self.terms
            .read(cx)
            .active_tab()
            .filter(|tab| tab.exit.is_some())
            .map(|tab| tab.id)
    }

    fn copy(&mut self, terminal: &Terminal, cx: &mut Context<Self>) {
        if let Some(text) = terminal.selected_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    pub fn drop_paths(&mut self, paths: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        let Some((terminal, style)) = self
            .terms
            .read(cx)
            .active_tab()
            .filter(|tab| tab.exit.is_none())
            .map(|tab| (tab.terminal.clone(), tab.paths))
        else {
            return;
        };
        if paths.is_empty() {
            return;
        }
        terminal.clear_selection();
        terminal.paste(&malakt_term::drop_text(paths, style));
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub fn drop_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(terminal) = self
            .terms
            .read(cx)
            .active_tab()
            .filter(|tab| tab.exit.is_none())
            .map(|tab| tab.terminal.clone())
        else {
            return;
        };
        terminal.clear_selection();
        terminal.paste(text);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn paste(&mut self, terminal: &Terminal, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            terminal.clear_selection();
            terminal.paste(&text);
            cx.notify();
        }
    }

    fn cell_at(&self, at: Point<Pixels>, terminal: &Terminal) -> ((usize, usize), bool) {
        let (cols, rows) = terminal.size();
        let x = f32::from(at.x - self.origin.x) / f32::from(self.cell.width);
        let y = f32::from(at.y - self.origin.y) / f32::from(self.cell.height);
        let col = (x.max(0.) as usize).min(cols.saturating_sub(1));
        let row = (y.max(0.) as usize).min(rows.saturating_sub(1));
        ((col, row), x.fract() >= 0.5)
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let Some(terminal) = self.terminal(cx) else {
            return;
        };
        let (at, right) = self.cell_at(event.position, &terminal);
        if event.button == MouseButton::Left && opens_links(event.modifiers) {
            if let Some(link) = terminal.link_at(at) {
                cx.open_url(&link.url);
                self.opened = true;
                self.hover_at(None, &terminal, cx);
                return;
            }
        }
        let key = mods_key(event.modifiers);
        let button = match event.button {
            MouseButton::Left => MouseKey::Left,
            MouseButton::Middle => MouseKey::Middle,
            MouseButton::Right => MouseKey::Right,
            _ => return,
        };
        if !event.modifiers.shift && terminal.mouse(button, Action::Press, at, &key) {
            self.reported = Some(at);
            cx.stop_propagation();
            return;
        }
        if event.button != MouseButton::Left {
            return;
        }
        let unit = match event.click_count {
            1 => Select::Chars,
            2 => Select::Words,
            _ => Select::Lines,
        };
        terminal.select(unit, at, right);
        self.selecting = true;
        cx.notify();
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(terminal) = self.terminal(cx) else {
            return;
        };
        let (at, right) = self.cell_at(event.position, &terminal);
        let hover = (event.pressed_button.is_none() && opens_links(event.modifiers)).then_some(at);
        self.hover_at(hover, &terminal, cx);
        if self.selecting {
            if event.pressed_button == Some(MouseButton::Left) {
                terminal.select_to(at, right);
                cx.notify();
            } else {
                self.selecting = false;
            }
            return;
        }
        if self.reported == Some(at) || event.modifiers.shift {
            return;
        }
        let button = match event.pressed_button {
            Some(MouseButton::Left) => MouseKey::Left,
            Some(MouseButton::Middle) => MouseKey::Middle,
            Some(MouseButton::Right) => MouseKey::Right,
            _ => MouseKey::None,
        };
        if terminal.mouse(button, Action::Move, at, &mods_key(event.modifiers)) {
            self.reported = Some(at);
        }
    }

    fn mouse_up(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) {
        let Some(terminal) = self.terminal(cx) else {
            return;
        };
        if std::mem::take(&mut self.opened) && event.button == MouseButton::Left {
            return;
        }
        if self.selecting {
            self.selecting = false;
            cx.notify();
            return;
        }
        let button = match event.button {
            MouseButton::Left => MouseKey::Left,
            MouseButton::Middle => MouseKey::Middle,
            MouseButton::Right => MouseKey::Right,
            _ => return,
        };
        if !event.modifiers.shift {
            let (at, _) = self.cell_at(event.position, &terminal);
            terminal.mouse(button, Action::Release, at, &mods_key(event.modifiers));
        }
    }

    fn scroll(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let Some(terminal) = self.terminal(cx) else {
            return;
        };
        let delta = event.delta.pixel_delta(self.cell.height).y;
        self.wheel += f32::from(delta) / f32::from(self.cell.height);
        let lines = self.wheel.trunc();
        if lines == 0. {
            return;
        }
        self.wheel -= lines;
        let (at, _) = self.cell_at(event.position, &terminal);
        terminal.wheel(lines as i32, at, &mods_key(event.modifiers));
        cx.notify();
    }

    fn hover_at(
        &mut self,
        at: Option<(usize, usize)>,
        terminal: &Terminal,
        cx: &mut Context<Self>,
    ) {
        if self.hover == at {
            return;
        }
        self.hover = at;
        let link = at.and_then(|at| terminal.link_at(at));
        if link != self.link {
            self.link = link;
            cx.notify();
        }
    }

    fn modifiers_changed(&mut self, mods: Modifiers, window: &Window, cx: &mut Context<Self>) {
        let Some(terminal) = self.terminal(cx) else {
            return;
        };
        let position = window.mouse_position();
        let inside = self.screen.contains(&position);
        let at = (inside && opens_links(mods)).then(|| self.cell_at(position, &terminal).0);
        self.hover_at(at, &terminal, cx);
    }

    fn cursor_bounds(&self, window: &mut Window, cx: &App) -> Option<Bounds<Pixels>> {
        let terminal = self.terminal(cx)?;
        let shown = terminal.snapshot();
        let (col, row) = shown.input_at?;
        if let Some(ime) = &self.ime {
            let (font, font_size, _) = cell_of(&crate::fonts::mono(cx), window, cx);
            let width = ime_line(ime, font, font_size, window).width;
            let at = ime_place((col, row), shown.cols, width, self.origin, self.cell);
            return Some(Bounds::new(at, size(width, self.cell.height)));
        }
        Some(Bounds::new(
            point(
                self.origin.x + self.cell.width * col as f32,
                self.origin.y + self.cell.height * row as f32,
            ),
            self.cell,
        ))
    }
}

fn mods_key(mods: Modifiers) -> Key<'static> {
    Key {
        name: "",
        ctrl: mods.control,
        alt: mods.alt,
        shift: mods.shift,
    }
}

impl EntityInputHandler for TermPane {
    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        None
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: 0..0,
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.ime.as_ref().map(|text| 0..text.encode_utf16().count())
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.ime = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ime = None;
        if let Some(terminal) = self.terminal(cx) {
            terminal.clear_selection();
            terminal.input(text);
        }
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        new_text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let exited = self.exited_tab(cx).is_some();
        self.ime = Some(new_text.to_owned()).filter(|text| !text.is_empty() && !exited);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        self.cursor_bounds(window, cx)
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

struct Frame {
    snapshot: Snapshot,
    cell: Size<Pixels>,
    origin: Point<Pixels>,
    font: Font,
    chain: crate::fonts::Chain,
    font_size: Pixels,
    focused: bool,
    ime: Option<String>,
}

impl TermPane {
    fn prepare(
        &mut self,
        terminal: &Terminal,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Frame {
        let chain = crate::fonts::mono(cx);
        let (font, font_size, cell) = cell_of(&chain, window, cx);
        let origin = point(bounds.origin.x + PAD, bounds.origin.y + PAD);
        let (cols, rows) = fit(bounds.size, cell);
        terminal.resize(
            cols,
            rows,
            (f32::from(cell.width) as u16, f32::from(cell.height) as u16),
        );
        self.terms
            .update(cx, |terms, cx| terms.set_place((cols, rows), cx));
        self.origin = origin;
        self.cell = cell;
        self.screen = bounds;
        self.scroll.update(bounds, cell.height);
        let mut snapshot = terminal.snapshot();
        self.link = self.hover.and_then(|at| terminal.link_at(at));
        if let Some(link) = &self.link {
            for &(col, row) in &link.cells {
                if let Some(cell) = snapshot.cells.get_mut(row * snapshot.cols + col) {
                    cell.style |= style::UNDERLINE;
                }
            }
        }
        Frame {
            snapshot,
            cell,
            origin,
            font,
            chain,
            font_size,
            focused: self.focus.is_focused(window),
            ime: self.ime.clone(),
        }
    }
}

fn ime_line(ime: &str, font: Font, font_size: Pixels, window: &mut Window) -> ShapedLine {
    let run = TextRun {
        len: ime.len(),
        font,
        color: hsla(malakt_term::FOREGROUND),
        background_color: None,
        underline: Some(UnderlineStyle {
            thickness: gpui_kit::px(2.),
            color: Some(hsla(malakt_term::CURSOR)),
            wavy: false,
        }),
        strikethrough: None,
    };
    window
        .text_system()
        .shape_line(ime.to_owned().into(), font_size, &[run], None)
}

fn ime_place(
    (col, row): (usize, usize),
    cols: usize,
    width: Pixels,
    origin: Point<Pixels>,
    cell: Size<Pixels>,
) -> Point<Pixels> {
    let right = origin.x + cell.width * cols as f32;
    point(
        (origin.x + cell.width * col as f32)
            .min(right - width)
            .max(origin.x),
        origin.y + cell.height * row as f32,
    )
}

fn cell_of(
    chain: &crate::fonts::Chain,
    window: &mut Window,
    cx: &App,
) -> (Font, Pixels, Size<Pixels>) {
    let mut font = font(chain.primary.clone());
    font.fallbacks = chain.fallbacks.clone();
    let font_size = cx.theme().font_size * (13. / 16.);
    let text = window.text_system();
    let width = text
        .ch_advance(text.resolve_font(&font), font_size)
        .unwrap_or(font_size * 0.6);
    let height = (font_size * 1.35).round();
    (font, font_size, size(width, height))
}

fn fit(place: Size<Pixels>, cell: Size<Pixels>) -> (usize, usize) {
    let cols = (f32::from(place.width - PAD * 2.) / f32::from(cell.width)).floor();
    let rows = (f32::from(place.height - PAD * 2.) / f32::from(cell.height)).floor();
    (cols.max(2.) as usize, rows.max(1.) as usize)
}

pub(crate) fn measure_place(place: Size<Pixels>, window: &mut Window, cx: &mut App) {
    let chain = crate::fonts::mono(cx);
    let (_, _, cell) = cell_of(&chain, window, cx);
    let fitted = fit(place, cell);
    shared(cx).update(cx, |terms, cx| terms.set_place(fitted, cx));
}

fn paint_lines(c: char, cell: Bounds<Pixels>, color: Hsla, window: &mut Window) -> bool {
    let (x, y) = (cell.origin.x, cell.origin.y);
    let (w, h) = (cell.size.width, cell.size.height);
    if let Some((rects, alpha)) = malakt_term::block_rects(c) {
        for [rx, ry, rw, rh] in rects {
            window.paint_quad(fill(
                Bounds::new(point(x + w * rx, y + h * ry), size(w * rw, h * rh)),
                color.opacity(alpha),
            ));
        }
        return true;
    }
    let light = (f32::from(w) / 8.).round().max(1.);
    if let Some(right) = malakt_term::powerline_round(c) {
        let over = gpui_kit::px(1.);
        let edge = if right { x - over } else { x + w + over };
        let radii = point(w + over, h / 2.);
        let mut path = PathBuilder::fill();
        path.move_to(point(edge, y));
        path.arc_to(radii, gpui_kit::px(0.), false, right, point(edge, y + h));
        path.close();
        let Ok(path) = path.build() else {
            return false;
        };
        window.paint_path(path, color);
        return true;
    }
    if let Some((corners, filled)) = malakt_term::powerline_shape(c) {
        let mut path = if filled {
            PathBuilder::fill()
        } else {
            PathBuilder::stroke(gpui_kit::px(light))
        };
        let [first, rest @ ..] = corners.map(|[px, py]| point(x + w * px, y + h * py));
        path.move_to(first);
        for corner in rest {
            path.line_to(corner);
        }
        if filled {
            path.close();
        }
        let Ok(path) = path.build() else {
            return false;
        };
        window.paint_path(path, color);
        return true;
    }
    let Some([left, right, up, down]) = malakt_term::box_arms(c) else {
        return false;
    };
    let thick = |weight: u8| gpui_kit::px(light * f32::from(weight));
    let (cx, cy) = ((x + w / 2.).round(), (y + h / 2.).round());
    let across = thick(up.max(down)) / 2.;
    let along = thick(left.max(right)) / 2.;
    let mut line = |from: Point<Pixels>, to: Point<Pixels>| {
        window.paint_quad(fill(Bounds::from_corners(from, to), color));
    };
    if left > 0 {
        let t = thick(left) / 2.;
        line(point(x, cy - t), point(cx + across, cy + t));
    }
    if right > 0 {
        let t = thick(right) / 2.;
        line(point(cx - across, cy - t), point(x + w, cy + t));
    }
    if up > 0 {
        let t = thick(up) / 2.;
        line(point(cx - t, y), point(cx + t, cy + along));
    }
    if down > 0 {
        let t = thick(down) / 2.;
        line(point(cx - t, cy - along), point(cx + t, y + h));
    }
    true
}

fn pieces<F: PartialEq + Clone>(
    text: &str,
    mut pick: impl FnMut(char) -> F,
) -> Vec<(usize, String, F)> {
    let mut out: Vec<(usize, String, F)> = Vec::new();
    let mut chars = text.chars();
    let Some(first) = chars.next() else {
        return out;
    };
    out.push((0, first.to_string(), pick(first)));
    let ascii = first.is_ascii();
    for (ix, c) in chars.enumerate() {
        let last = out.last_mut().expect("最初の文字を入れた");
        if !ascii {
            last.1.push(c);
            continue;
        }
        let family = pick(c);
        if family == last.2 {
            last.1.push(c);
        } else {
            out.push((ix + 1, c.to_string(), family));
        }
    }
    out
}

fn paint(frame: &Frame, window: &mut Window, cx: &mut App) {
    let Frame {
        snapshot,
        cell,
        origin,
        ..
    } = frame;
    let at = |col: usize, row: usize| {
        point(
            origin.x + cell.width * col as f32,
            origin.y + cell.height * row as f32,
        )
    };
    let draw = |text: &str,
                family: &SharedString,
                fg: u32,
                look: u8,
                to: Point<Pixels>,
                window: &mut Window,
                cx: &mut App| {
        let mut font = if *family == frame.chain.primary {
            frame.font.clone()
        } else {
            font(family.clone())
        };
        let plain = family.as_ref() == crate::theme::SYMBOL_FONT;
        if look & style::BOLD != 0 && !plain {
            font = font.bold();
        }
        if look & style::ITALIC != 0 && !plain {
            font = font.italic();
        }
        let color = hsla(fg);
        let run = TextRun {
            len: text.len(),
            font,
            color,
            background_color: None,
            underline: (look & style::UNDERLINE != 0).then_some(UnderlineStyle {
                thickness: gpui_kit::px(1.),
                color: Some(color),
                wavy: false,
            }),
            strikethrough: (look & style::STRIKE != 0).then_some(StrikethroughStyle {
                thickness: gpui_kit::px(1.),
                color: Some(color),
            }),
        };
        let line =
            window
                .text_system()
                .shape_line(text.to_owned().into(), frame.font_size, &[run], None);
        let _ = line.paint(to, cell.height, TextAlign::Left, None, window, cx);
    };
    for row in 0..snapshot.rows {
        for (range, color) in backgrounds(snapshot, row) {
            window.paint_quad(fill(
                Bounds::new(
                    at(range.start, row),
                    size(cell.width * range.len() as f32, cell.height),
                ),
                hsla(color),
            ));
        }
    }
    for row in 0..snapshot.rows {
        for segment in segments(snapshot, row) {
            let mut chars = segment.text.chars();
            if let (Some(c), None) = (chars.next(), chars.next()) {
                let cell = Bounds::new(at(segment.col, row), *cell);
                if paint_lines(c, cell, hsla(segment.fg), window) {
                    continue;
                }
            }
            for (offset, text, family) in pieces(&segment.text, |c| {
                crate::fonts::pick(&frame.chain, c, window, cx)
            }) {
                draw(
                    &text,
                    &family,
                    segment.fg,
                    segment.style,
                    at(segment.col + offset, row),
                    window,
                    cx,
                );
            }
        }
    }
    if let (Some(ime), Some(at)) = (&frame.ime, snapshot.input_at) {
        let line = ime_line(ime, frame.font.clone(), frame.font_size, window);
        let origin = ime_place(at, snapshot.cols, line.width, *origin, *cell);
        window.paint_quad(fill(
            Bounds::new(origin, size(line.width, cell.height)),
            hsla(malakt_term::SELECTION),
        ));
        let _ = line.paint(origin, cell.height, TextAlign::Left, None, window, cx);
    }
    if let Some((col, row, caret)) = snapshot.cursor {
        let here = snapshot.cells[row * snapshot.cols + col];
        let wide = if here.style & style::WIDE != 0 {
            2.
        } else {
            1.
        };
        let block = Bounds::new(at(col, row), size(cell.width * wide, cell.height));
        let color = hsla(malakt_term::CURSOR);
        if frame.ime.is_some() {
        } else if !frame.focused {
            window.paint_quad(outline(block, color, BorderStyle::Solid));
        } else {
            match caret {
                Caret::Block => {
                    window.paint_quad(fill(block, color));
                    if here.c != ' ' {
                        let look = here.style & TEXT_STYLE;
                        let text = String::from(here.c);
                        let family = crate::fonts::pick(&frame.chain, here.c, window, cx);
                        draw(
                            &text,
                            &family,
                            malakt_term::BACKGROUND,
                            look,
                            block.origin,
                            window,
                            cx,
                        );
                    }
                }
                Caret::Beam => window.paint_quad(fill(
                    Bounds::new(block.origin, size(gpui_kit::px(2.), cell.height)),
                    color,
                )),
                Caret::Underline => window.paint_quad(fill(
                    Bounds::new(
                        point(
                            block.origin.x,
                            block.origin.y + cell.height - gpui_kit::px(2.),
                        ),
                        size(block.size.width, gpui_kit::px(2.)),
                    ),
                    color,
                )),
            }
        }
    }
}

impl Render for TermPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let terms = self.terms.read(cx);
        let exit = terms
            .active_tab()
            .and_then(|tab| tab.exit.map(|code| (code, tab.retrying, tab.id)));
        let terminal = self.terminal(cx);
        if terms.focus_wanted && terminal.is_some() {
            self.terms
                .update(cx, |terms, cx| terms.set_focus(false, terms.focus_ai, cx));
            window.focus(&self.focus, cx);
        }
        if self.ime.is_some() && !self.focus.is_focused(window) {
            self.ime = None;
        }
        let danger = cx.theme().danger;
        let pane = cx.entity();
        let focus = self.focus.clone();
        self.scroll.set_terminal(terminal.clone());
        let scroll = self.scroll.clone();
        div()
            .id("term-screen")
            .key_context("Terminal")
            .track_focus(&self.focus)
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .bg(gpui_kit::rgb(malakt_term::BACKGROUND))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(|this, event, _, cx| this.mouse_move(event, cx)))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, event, _, cx| this.mouse_up(event, cx)),
            )
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(|this, event, _, cx| this.mouse_up(event, cx)),
            )
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(|this, event, _, cx| this.mouse_up(event, cx)),
            )
            .on_scroll(cx.listener(|this, event, _, cx| this.scroll(event, cx)))
            .on_modifiers_changed(
                cx.listener(|this, event: &ModifiersChangedEvent, window, cx| {
                    this.modifiers_changed(event.modifiers, window, cx);
                }),
            )
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if !*hovered {
                    if let Some(terminal) = this.terminal(cx) {
                        this.hover_at(None, &terminal, cx);
                    }
                }
            }))
            .when(self.link.is_some(), |d| d.cursor_pointer())
            .drag_over::<ExternalPaths>(|style, _, _, cx| {
                style.border_2().border_color(cx.theme().primary)
            })
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                this.drop_paths(paths.paths(), window, cx);
            }))
            .drag_over::<ExternalText>(|style, _, _, cx| {
                style.border_2().border_color(cx.theme().primary)
            })
            .on_drop(cx.listener(|this, text: &ExternalText, window, cx| {
                this.drop_text(text.text(), window, cx);
            }))
            .when_some(exit, |d, (code, retrying, id)| {
                let text = match code {
                    Some(code) => say!("シェルが終了しました（終了コード {code}）", code),
                    None => say!("シェルがシグナルで終了しました").to_owned(),
                };
                let terms = self.terms.clone();
                d.child(
                    div()
                        .id("term-exit")
                        .flex_none()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .px_3()
                        .py_1()
                        .text_xs()
                        .text_color(danger)
                        .child(text)
                        .when(retrying, |d| {
                            d.child(
                                div()
                                    .id("term-retrying")
                                    .flex_none()
                                    .child(Spinner::new().xsmall())
                                    .test_support(),
                            )
                        })
                        .when(!retrying, |d| {
                            d.child(
                                div()
                                    .id("term-restart")
                                    .flex_none()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_1()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded_sm()
                                    .border_1()
                                    .border_color(hsla(malakt_term::FOREGROUND).opacity(0.3))
                                    .text_color(hsla(malakt_term::FOREGROUND))
                                    .cursor_pointer()
                                    .lit(hsla(malakt_term::FOREGROUND).opacity(0.12), cx)
                                    .active(|s| s.opacity(0.6))
                                    .child(crate::render::app_icon("rotate-ccw").size_3())
                                    .child(say!("再起動"))
                                    .tooltip(|window, cx| {
                                        gpui_kit::component::tooltip::Tooltip::new(say!(
                                            "再起動（Enter）"
                                        ))
                                        .build(window, cx)
                                    })
                                    .on_click(move |_, _, cx| {
                                        terms.update(cx, |terms, cx| terms.restart(id, cx));
                                    })
                                    .test_support(),
                            )
                        })
                        .test_support(),
                )
            })
            .when_some(terminal, |d, terminal| {
                d.child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .child(
                            canvas(
                                {
                                    let pane = pane.clone();
                                    move |bounds, window, cx| {
                                        pane.update(cx, |this, cx| {
                                            this.prepare(&terminal, bounds, window, cx)
                                        })
                                    }
                                },
                                move |bounds, frame, window, cx| {
                                    window.handle_input(
                                        &focus,
                                        ElementInputHandler::new(bounds, pane.clone()),
                                        cx,
                                    );
                                    paint(&frame, window, cx);
                                },
                            )
                            .size_full(),
                        )
                        .child(crate::scroll::bar_on_dark("term", &scroll)),
                )
            })
            .test_support()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn output_nobody_has_looked_at_yet_waits_as_one_wakeup() {
        use malakt_term::Event;
        use std::sync::atomic::Ordering;
        let (send, waiting, pending) = super::events();
        let title = Event::Title(Some("q7xk2mvp".into()));
        for _ in 0..1000 {
            send(Event::Wakeup);
        }
        send(title.clone());
        send(title.clone());
        let came: Vec<Event> = std::iter::from_fn(|| waiting.try_recv().ok()).collect();
        assert_eq!(came, vec![Event::Wakeup, title.clone(), title]);
        send(Event::Wakeup);
        assert!(waiting.is_empty());
        pending.store(false, Ordering::Release);
        send(Event::Wakeup);
        assert_eq!(waiting.try_recv(), Ok(Event::Wakeup));
    }

    use super::{
        backgrounds, expand_dir, fit, opens_links, passes_to_app, pieces, segments, shell_of_id,
        PAD,
    };
    use gpui_kit::{px, size, Keystroke, Modifiers};

    #[test]
    fn each_char_gets_the_first_font_that_has_it() {
        let pick = |c: char| if c.is_ascii() { "mono" } else { "nerd" };
        assert_eq!(pieces("ls -la", pick), [(0, "ls -la".to_owned(), "mono")]);
        let mixed: String = ['a', '\u{e0b0}', 'b'].iter().collect();
        assert_eq!(
            pieces(&mixed, |c: char| if c == 'a' { "x" } else { "y" }),
            [(0, "a".to_owned(), "x"), (1, "\u{e0b0}b".to_owned(), "y")]
        );
        assert_eq!(
            pieces("か\u{3099}", pick),
            [(0, "か\u{3099}".to_owned(), "nerd")]
        );
        assert!(pieces("", pick).is_empty());
    }
    use malakt_term::{style, Cell, Snapshot, BACKGROUND, FOREGROUND, SELECTION};

    fn snapshot(cells: &[(char, u32, u32, u8)]) -> Snapshot {
        Snapshot {
            cols: cells.len(),
            rows: 1,
            cells: cells
                .iter()
                .map(|&(c, fg, bg, style)| Cell { c, fg, bg, style })
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn a_row_is_split_where_the_look_changes() {
        let (f, b) = (FOREGROUND, BACKGROUND);
        let s = snapshot(&[
            ('l', f, b, 0),
            ('s', f, b, 0),
            (' ', f, b, 0),
            ('a', 0xff0000, b, 0),
            ('b', 0xff0000, b, style::BOLD),
            ('あ', f, b, style::WIDE),
            (' ', f, b, style::SPACER),
            ('─', f, b, 0),
            ('─', f, b, 0),
            ('x', f, b, 0),
            (' ', f, b, style::UNDERLINE),
        ]);
        let got: Vec<(usize, String, u32, u8)> = segments(&s, 0)
            .into_iter()
            .map(|s| (s.col, s.text, s.fg, s.style))
            .collect();
        assert_eq!(
            got,
            [
                (0, "ls".to_owned(), f, 0),
                (3, "a".to_owned(), 0xff0000, 0),
                (4, "b".to_owned(), 0xff0000, style::BOLD),
                (5, "あ".to_owned(), f, 0),
                (7, "─".to_owned(), f, 0),
                (8, "─".to_owned(), f, 0),
                (9, "x".to_owned(), f, 0),
                (10, " ".to_owned(), f, style::UNDERLINE),
            ]
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn a_utf8_locale_is_given_only_when_none_is_set() {
        use super::default_locale;
        assert!(default_locale(|_| None).is_some_and(|l| l.ends_with("UTF-8")));
        assert!(default_locale(|_| Some(String::new())).is_some());
        let lang = |name: &str| (name == "LANG").then(|| "ja_JP.UTF-8".to_owned());
        assert_eq!(default_locale(lang), None);
        let ctype = |name: &str| (name == "LC_CTYPE").then(|| "ja_JP.eucJP".to_owned());
        assert_eq!(default_locale(ctype), None);
    }

    #[cfg(unix)]
    #[test]
    fn the_app_folder_is_added_to_the_path_once() {
        use super::path_with;
        use std::ffi::OsStr;
        use std::path::Path;
        let dir = Path::new("/Applications/Malakt Mahoz.app/Contents/MacOS");
        assert_eq!(
            path_with(OsStr::new("/usr/bin:/bin"), dir).as_deref(),
            Some("/usr/bin:/bin:/Applications/Malakt Mahoz.app/Contents/MacOS")
        );
        let have = OsStr::new("/usr/bin:/Applications/Malakt Mahoz.app/Contents/MacOS");
        assert_eq!(path_with(have, dir), None);
        assert_eq!(path_with(OsStr::new("/bin"), Path::new("/a:b")), None);
    }

    #[test]
    fn names_are_added_to_wslenv() {
        use super::wsl_env;
        let names = ["MALAKT_MAHOZ_BIN/p".to_owned(), "MALAKT_TASK_ID".to_owned()];
        assert_eq!(wsl_env("", &names), "MALAKT_MAHOZ_BIN/p:MALAKT_TASK_ID");
        assert_eq!(
            wsl_env("FOO/u:", &names),
            "FOO/u:MALAKT_MAHOZ_BIN/p:MALAKT_TASK_ID"
        );
    }

    #[test]
    fn a_tilde_is_the_home_folder() {
        let home = dirs::home_dir().unwrap();
        assert_eq!(expand_dir("~"), home);
        assert_eq!(expand_dir(" ~/work/app "), home.join("work/app"));
        assert_eq!(expand_dir("/srv/app"), std::path::PathBuf::from("/srv/app"));
        assert_eq!(
            expand_dir("~name/app"),
            std::path::PathBuf::from("~name/app")
        );
    }

    #[test]
    fn backgrounds_are_joined_and_selection_wins() {
        let (f, b) = (FOREGROUND, BACKGROUND);
        let s = snapshot(&[
            ('a', f, b, 0),
            ('b', f, 0x112233, 0),
            ('c', f, 0x112233, 0),
            ('d', f, 0x112233, style::SELECTED),
            ('e', f, b, style::SELECTED),
            ('f', f, b, 0),
        ]);
        assert_eq!(backgrounds(&s, 0), [(1..3, 0x112233), (3..5, SELECTION)]);
    }

    #[test]
    fn a_shell_id_names_its_shell() {
        use malakt_ai::shell::Shell;
        assert_eq!(shell_of_id("cmd"), Shell::Cmd);
        assert_eq!(
            shell_of_id("pwsh"),
            Shell::PowerShell {
                program: "pwsh.exe".into(),
                legacy: false,
            }
        );
        assert_eq!(
            shell_of_id("powershell"),
            Shell::PowerShell {
                program: "powershell.exe".into(),
                legacy: true,
            }
        );
        assert_eq!(
            shell_of_id("wsl:q7xk2mvp"),
            Shell::Wsl {
                distro: "q7xk2mvp".into(),
            }
        );
        assert_eq!(
            shell_of_id("/bin/zsh"),
            Shell::Unix {
                program: "/bin/zsh".into(),
            }
        );
    }

    #[test]
    fn the_screen_fits_as_many_cells_as_the_place_holds() {
        let cell = size(px(10.), px(20.));
        let place = size(px(400.) + PAD * 2., px(300.) + PAD * 2.);
        assert_eq!(fit(place, cell), (40, 15));
        let wider = size(px(415.) + PAD * 2., px(319.) + PAD * 2.);
        assert_eq!(fit(wider, cell), (41, 15));
    }

    #[test]
    fn links_open_with_the_link_key() {
        let link = if cfg!(target_os = "macos") {
            Modifiers::command()
        } else {
            Modifiers::control()
        };
        assert!(opens_links(link));
        assert!(!opens_links(Modifiers::none()));
        assert!(!opens_links(Modifiers::shift()));
    }

    fn key(text: &'static str) -> Keystroke {
        Keystroke::parse(text).unwrap()
    }

    #[test]
    fn tab_switching_keys_go_to_the_app() {
        assert!(passes_to_app(&key("ctrl-tab")));
        assert!(passes_to_app(&key("ctrl-shift-tab")));
        assert!(!passes_to_app(&key("ctrl-c")));
        assert!(!passes_to_app(&key("a")));
        assert!(!passes_to_app(&key("tab")));
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn full_screen_help_and_tab_number_keys_go_to_the_app() {
        assert!(passes_to_app(&key("f11")));
        assert!(passes_to_app(&key("ctrl-shift-/")));
        assert!(passes_to_app(&key("ctrl-alt-3")));
        assert!(!passes_to_app(&key("ctrl-3")));
        assert!(!passes_to_app(&key("ctrl-shift-v")));
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn text_size_keys_go_to_the_app() {
        for text in ["ctrl-=", "ctrl-+", "ctrl-;", "ctrl--", "ctrl-0"] {
            assert!(passes_to_app(&key(text)), "{text}");
        }
        assert!(!passes_to_app(&key("ctrl-alt-0")));
    }
}
