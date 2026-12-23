pub mod agent_chip;
mod agent_id_chip;
pub mod ai;
pub mod ai_pick;
pub mod ai_settings;
pub mod ai_tools;
pub mod ai_view;
pub mod app_look;
mod app_look_view;
pub mod artifact;
mod artifact_chip;
pub mod artifact_direct;
mod artifact_history_view;
pub mod artifact_list;
pub mod artifact_net;
mod artifact_net_view;
pub mod artifact_save;
pub mod attachment_page;
pub mod autoscroll;
pub mod autostart;
mod backdrop;
pub mod bot_focus;
mod bot_look;
pub mod browser;
pub mod browser_popup;
pub mod bubbles;
pub mod caldav;
mod caldav_settings;
mod caret;
pub mod catch;
mod cell_menu;
pub mod chat_spot;
pub mod chats_pane;
pub mod child;
pub mod cli;
pub(crate) mod clock;
pub mod close_guard;
pub mod crash;
pub mod date_pick;
pub mod db;
mod devices;
mod dictation;
pub mod download_rules;
pub mod download_settings;
pub mod downloads;
pub mod downloads_ui;
pub mod drag_ghost;
pub mod drops;
pub mod edits;
pub mod estimate_pick;
pub mod extensions;
pub mod faces;
pub mod far_drag;
pub mod favicon;
mod feel;
pub mod file_drag;
pub mod fonts;
#[cfg(feature = "hangs")]
pub mod hangs;
mod history_view;
pub mod icons;
pub mod image_view;
pub mod ipc;
pub mod keys_help;
pub mod mcp;
pub mod mcp_http;
mod mcp_keys;
pub mod mcp_register;
mod md_copy;
mod mention_chip;
pub mod motion;
pub mod now_playing;
pub mod on_top;
pub mod pane_pick;
pub mod panes;
pub mod part;
pub mod passkey;
pub mod path_chip;
pub mod phone_access;
pub mod plugin_views;
pub mod plugins;
pub mod pomodoro;
pub mod pr_times;
mod prefs_view;
mod press;
pub mod print_preview;
pub mod print_setup;
pub mod profile_icon;
pub mod profile_menu;
pub mod profiles;
pub mod reactions;
mod ref_chip;
pub mod reminders;
pub mod remote;
mod render;
mod repeat_view;
pub mod scroll;
pub mod session;
pub mod shadow;
pub mod shell_keys;
pub mod shimmer;
pub mod shortcuts;
pub mod state;
mod stats_chart;
mod task_chip;
pub mod term;
pub mod theme;
pub mod timer;
pub mod timing_view;
pub mod update;
pub mod url_drag;
pub mod usage;
pub mod warm;
mod webview;
pub mod ws_drag;

use std::path::PathBuf;

use gpui_kit::*;

pub use ai::AiConfig;
pub use ai_view::{AiPane, PaneMode};
pub use db::{Db, Shared};
pub use state::{
    Assets, CommentMode, Compose, Incoming, MainView, Modal, Nav, NOTICE_FADE, NOTICE_LIFE,
};

actions!(
    malakt,
    [
        NewWindow,
        Quit,
        LockNow,
        Dismiss,
        ToggleAi,
        StopAi,
        ClearShell,
        PanePrefix,
        ClosePane,
        CancelKeyEdit,
        CloseChats
    ]
);

pub const APP_NAME: &str = "Malakt Mahoz";
pub const FRAME_CONTEXT: &str = "WindowFrame";
pub const UI_SCALE: f32 = 1.25;
pub const TEXT_SCALE: f32 = 1.1;
pub const APP_ID: &str = "io.github.ema0315.malakt-mahoz";

pub fn database_path() -> PathBuf {
    if let Some(path) = std::env::var_os("MALAKT_MAHOZ_DB") {
        return PathBuf::from(path);
    }
    let base = profiles::base_dir();
    let id = profiles::current_id();
    let dir = profiles::dir_in(&base, &id);
    let _ = std::fs::create_dir_all(&dir);
    let moved_here = id.is_empty() && std::env::var_os(profiles::ENV_DATA).is_none();
    if let Some(old) = dirs::data_dir()
        .map(|old| old.join(DATA_DIR))
        .filter(|_| moved_here)
    {
        if let Err(error) = move_database(&old, &dir) {
            eprintln!(
                "データベースを {} から {} へ移せませんでした: {error}",
                old.display(),
                dir.display()
            );
            return old.join(DATA_FILE);
        }
    }
    dir.join(DATA_FILE)
}

pub fn app_name() -> &'static str {
    static NAME: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    NAME.get_or_init(|| match profile_label() {
        Some(label) => format!("{APP_NAME} - {label}"),
        None => APP_NAME.to_owned(),
    })
}

pub fn profile_label() -> Option<&'static str> {
    static LABEL: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    LABEL
        .get_or_init(|| {
            let id = profiles::current_id();
            if id.is_empty() {
                return None;
            }
            profiles::read(&profiles::base_dir())
                .ok()
                .and_then(|list| list.into_iter().find(|p| p.id == id))
                .map(|profile| profile.label().to_owned())
        })
        .as_deref()
}

pub fn app_id() -> &'static str {
    static ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ID.get_or_init(|| profiles::app_id_of(&profiles::current_id()))
}

const DATA_DIR: &str = "malakt-mahoz";
pub(crate) const DATA_FILE: &str = "data.sqlite3";

pub fn move_database(old: &std::path::Path, new: &std::path::Path) -> std::io::Result<()> {
    if old == new || !old.join(DATA_FILE).exists() || new.join(DATA_FILE).exists() {
        return Ok(());
    }
    let names = [
        format!("{DATA_FILE}-wal"),
        format!("{DATA_FILE}-shm"),
        DATA_FILE.to_owned(),
    ];
    let mut moved: Vec<&String> = Vec::new();
    for name in &names {
        let from = old.join(name);
        if !from.exists() {
            continue;
        }
        let result = std::fs::rename(&from, new.join(name)).or_else(|_| {
            std::fs::copy(&from, new.join(name)).and_then(|_| std::fs::remove_file(&from))
        });
        if let Err(error) = result {
            for name in moved {
                let _ = std::fs::rename(new.join(name), old.join(name));
            }
            let _ = std::fs::remove_file(new.join(name));
            return Err(error);
        }
        moved.push(name);
    }
    Ok(())
}

pub fn init(store: malakt_core::Store, cx: &mut App) {
    init_with(store, AiConfig::default(), cx);
}

pub fn init_with(store: malakt_core::Store, ai: AiConfig, cx: &mut App) {
    cx.set_app_identity(app_id(), app_name());
    gpui_kit::init(cx);
    gpui_kit::component::set_locale("ja");
    load_fonts(cx);
    profiles::init(cx);
    db::init(store, cx);
    app_look::init(cx);
    db::watch_keys(cx);
    cx.intercept_keystrokes(|event, window, cx| unlock_on_key(&event.keystroke, window, cx))
        .detach();
    autoscroll::init(cx);
    plugins::init(cx);
    passkey::init(cx);
    usage::init(ai.clone(), cx);
    if ipc::is_child(cx) {
        ai::mirror::init_mirror(ai, cx);
    } else {
        ai::init(ai, cx);
    }
    term::init(cx);
    usage::start(cx);
    downloads::init(cx);
    far_drag::init(cx);
    ai_tools::init(cx);
    serve_shell_panes(cx);
    serve_open_in_place(cx);
    ipc::watch_windows(cx);
    reminders::init(cx);
    caldav::init(cx);
    catch::init(cx);
    update::init(cx);
    mcp_http::init(cx);
    remote::init(cx);
    autostart::init(cx);
    cx.on_app_quit(|cx| {
        keep_typed_everywhere(cx);
        async {}
    })
    .detach();
    now_playing::init(cx);
    pomodoro::init(cx);
    timer::init(cx);
    theme::init(cx);
    md_copy::init(cx);
    cx.bind_keys([
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-j", ToggleAi, Some("MainView")),
        #[cfg(not(target_os = "macos"))]
        KeyBinding::new("ctrl-j", ToggleAi, Some("MainView")),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-j", ToggleAi, Some(FRAME_CONTEXT)),
        #[cfg(not(target_os = "macos"))]
        KeyBinding::new("ctrl-j", ToggleAi, Some(FRAME_CONTEXT)),
        KeyBinding::new("ctrl-c", StopAi, Some("AiChat")),
        KeyBinding::new("ctrl-c", StopAi, Some("AiShell")),
        KeyBinding::new(secondary!("shift-n"), NewWindow, None),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-q", Quit, None),
        #[cfg(not(target_os = "macos"))]
        KeyBinding::new("ctrl-q", Quit, None),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-shift-l", LockNow, None),
        #[cfg(not(target_os = "macos"))]
        KeyBinding::new("ctrl-shift-l", LockNow, None),
        KeyBinding::new("ctrl-l", ClearShell, Some("AiShell")),
        KeyBinding::new("ctrl-l", ClearShell, Some("AiShell > Input")),
        KeyBinding::new("escape", Dismiss, Some("MainView")),
        KeyBinding::new("escape", Dismiss, Some(FRAME_CONTEXT)),
        KeyBinding::new("escape", Dismiss, Some("AiChat")),
        KeyBinding::new("escape", CloseChats, Some("AiChats")),
        KeyBinding::new("escape", CancelKeyEdit, Some("AiKeyEditor")),
        KeyBinding::new("escape", CancelKeyEdit, Some("CalDavForm")),
        KeyBinding::new("ctrl-b", PanePrefix, Some("MainView")),
        KeyBinding::new("ctrl-b", PanePrefix, Some("AiWindow")),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-x", ClosePane, Some("MainView")),
        #[cfg(not(target_os = "macos"))]
        KeyBinding::new("ctrl-x", ClosePane, Some("MainView")),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-x", ClosePane, Some("AiWindow")),
        #[cfg(not(target_os = "macos"))]
        KeyBinding::new("ctrl-x", ClosePane, Some("AiWindow")),
    ]);
    shortcuts::bind(cx);
    keys_help::bind(cx);
    image_view::bind(cx);
    date_pick::bind(cx);
    shell_keys::bind(cx);
    caret::init(cx);
    cx.on_action(|_: &NewWindow, cx| {
        if let Err(error) = open_main_window_anywhere(None, cx) {
            ai::shared(cx).update(cx, |s, cx| {
                s.set_error(
                    Some(format!("ウィンドウを開けませんでした: {error}").into()),
                    cx,
                )
            });
        }
    });
    cx.on_action(|_: &Quit, cx| {
        cx.defer(|cx| {
            if !ask_parent_to_quit(cx) {
                quit_app(cx)
            }
        })
    });
    cx.on_action(|_: &LockNow, cx| lock_now_or_settings(cx));
    cx.on_action(|_: &shell_keys::ShowDownloads, cx| show_downloads(cx));
    cx.set_menus([Menu {
        name: APP_NAME.into(),
        items: vec![
            MenuItem::action("新しいタスク", shortcuts::NewTask),
            MenuItem::action("新しいウィンドウ", NewWindow),
            MenuItem::action("ポモドーロ", pomodoro::OpenPomodoro),
            MenuItem::action("タイマー", timer::OpenTimer),
            MenuItem::action("元に戻す", shortcuts::Undo),
            MenuItem::action("やり直す", shortcuts::Redo),
            MenuItem::action("検索", shortcuts::Find),
            MenuItem::action("bots", ToggleAi),
            MenuItem::action("文字を大きく", shortcuts::TextLarger),
            MenuItem::action("文字を小さく", shortcuts::TextSmaller),
            MenuItem::action("文字を標準の大きさに", shortcuts::TextReset),
            MenuItem::action("全画面", shortcuts::ToggleFullscreen),
            MenuItem::action("キー操作", shortcuts::ShowKeys),
            MenuItem::action("今すぐロック", LockNow),
            MenuItem::separator(),
            MenuItem::action("終了", Quit),
        ],
        disabled: false,
    }]);
}

pub fn open_saved_windows(cx: &mut App) -> Result<(AnyWindowHandle, Entity<MainView>)> {
    let mut saved = session::saved(cx).into_iter();
    let first = match saved.next() {
        Some(state) => open_window_with(Some(state), cx)?,
        None => return open_main_window(cx),
    };
    for state in saved {
        open_behind(state, cx)?;
    }
    Ok(first)
}

fn open_behind(state: session::WindowState, cx: &mut App) -> Result<()> {
    if let Some(proc) = child::spawn_elsewhere(&child::Open::Behind(Box::new(state.clone())), cx)? {
        session::wait_behind(proc, cx);
        return Ok(());
    }
    open_window_behind(state, cx).map(|_| ())
}

pub fn front_main(cx: &mut App) {
    session::when_main_front(|_| {}, cx);
}

pub fn key_asks_to_unlock(keystroke: &Keystroke, window_active: bool) -> bool {
    window_active
        && !matches!(
            keystroke.key.as_str(),
            "shift" | "control" | "alt" | "platform" | "function"
        )
}

pub fn unlock_on_key(keystroke: &Keystroke, window: &mut Window, cx: &mut App) {
    let db = db::shared(cx);
    if db.read(cx).unlocked || db.read(cx).verifying {
        return;
    }
    let locks = window
        .bindings_for_action(&LockNow)
        .iter()
        .any(|binding| binding.match_keystrokes(std::slice::from_ref(keystroke)) == Some(false));
    if locks || !key_asks_to_unlock(keystroke, window.is_window_active()) {
        return;
    }
    let Some(view) = window
        .root::<gpui_kit::base::Root>()
        .flatten()
        .and_then(|root| root.read(cx).view().clone().downcast::<MainView>().ok())
    else {
        return;
    };
    view.update(cx, |view, cx| view.request_unlock(window, cx));
}

pub fn open_main_window(cx: &mut App) -> Result<(AnyWindowHandle, Entity<MainView>)> {
    open_window_with(None, cx)
}

pub fn open_main_window_anywhere(state: Option<session::WindowState>, cx: &mut App) -> Result<()> {
    if child::open_elsewhere(&child::Open::Main(state.clone().map(Box::new)), cx)? {
        return Ok(());
    }
    open_window_with(state, cx).map(|_| ())
}

pub fn quit_app(cx: &mut App) {
    session::quitting(cx);
    update::install_on_quit(cx);
    cx.quit()
}

pub(crate) fn open_window_with(
    saved: Option<session::WindowState>,
    cx: &mut App,
) -> Result<(AnyWindowHandle, Entity<MainView>)> {
    open_window_at(saved, true, cx)
}

pub(crate) fn open_window_behind(
    saved: session::WindowState,
    cx: &mut App,
) -> Result<(AnyWindowHandle, Entity<MainView>)> {
    open_window_at(Some(saved), false, cx)
}

fn open_window_at(
    saved: Option<session::WindowState>,
    focus: bool,
    cx: &mut App,
) -> Result<(AnyWindowHandle, Entity<MainView>)> {
    let screen = cx.primary_display().map(|display| display.bounds().size);
    let mut bounds = Bounds::centered(None, initial_window_size(screen), cx);
    let offset = px(28.) * (cx.windows().len() % 8) as f32;
    bounds.origin += point(offset, offset);
    let place = saved
        .as_ref()
        .and_then(|state| state.window_bounds(cx))
        .unwrap_or(WindowBounds::Windowed(bounds));
    let options = WindowOptions {
        window_bounds: Some(place),
        window_min_size: Some(size(px(360.), px(420.))),
        titlebar: Some(TitlebarOptions {
            title: Some(app_look::main_title(cx).into()),
            ..gpui_kit::component::TitleBar::title_bar_options()
        }),
        #[cfg(target_os = "linux")]
        window_decorations: Some(WindowDecorations::Client),
        app_id: Some(crate::app_id().into()),
        icon: window_icon(cx),
        focus,
        ..crate::window_base()
    };
    let opened = gpui_kit::open_window(options, cx, |window, cx| {
        let view = cx.new(|cx| {
            let mut view = MainView::new(window, cx);
            if let Some(state) = &saved {
                view.restore_session(state, window, cx);
            }
            view.track_session(window, cx);
            view
        });
        if session::set_main(view.entity_id(), window.window_handle(), cx) {
            window
                .observe_window_visibility(|_, window, cx| follow_main(window, cx))
                .detach();
        }
        view
    })?;
    let pinned = saved.as_ref().is_some_and(|state| state.on_top);
    on_top::opened(opened.0, on_top::Kind::Task, Some(pinned), cx);
    profile_icon::opened(opened.0, cx);
    app_look::titled_window(opened.0, None, cx);
    Ok(opened)
}

pub(crate) fn is_minimized(window: &Window) -> bool {
    appkit_minimized(window).unwrap_or_else(|| !window.is_visible())
}

#[cfg(target_os = "macos")]
fn appkit_minimized(window: &Window) -> Option<bool> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = HasWindowHandle::window_handle(window).ok()?;
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return None;
    };
    let view = handle.ns_view.as_ptr().cast::<objc2::runtime::AnyObject>();
    unsafe {
        let native: *mut objc2::runtime::AnyObject = objc2::msg_send![view, window];
        Some(!native.is_null() && objc2::msg_send![native, isMiniaturized])
    }
}

#[cfg(not(target_os = "macos"))]
fn appkit_minimized(_: &Window) -> Option<bool> {
    None
}

fn follow_main(main: &mut Window, cx: &mut App) {
    let main_handle = main.window_handle();
    if is_minimized(main) {
        let mut shown = Vec::new();
        for window in cx.windows() {
            let open = window.update(cx, |_, window, _| !is_minimized(window));
            if window != main_handle && open.unwrap_or(false) {
                shown.push(window);
            }
        }
        for window in session::tuck(shown, cx) {
            let _ = window.update(cx, |_, window, _| window.minimize_window());
        }
        for window in ipc::remote_windows(cx) {
            ipc::window_op(window, ipc::WinOp::Tuck, cx);
        }
    } else {
        for window in ipc::remote_windows(cx) {
            ipc::window_op(window, ipc::WinOp::Untuck, cx);
        }
        let tucked = session::untuck(cx);
        if tucked.is_empty() {
            return;
        }
        for window in tucked {
            let _ = window.update(cx, |_, window, _| window.activate_window());
        }
        main.activate_window();
    }
}

pub fn quit_when_main_closes(cx: &mut App) {
    cx.set_quit_mode(QuitMode::Explicit);
    cx.on_window_closed(|cx, _| quit_if_no_windows(cx)).detach();
}

fn ask_parent_to_quit(cx: &mut App) -> bool {
    if !ipc::is_child(cx) {
        return false;
    }
    keep_typed_everywhere(cx);
    if !ipc::tell_parent(serde_json::json!({ "quit": true }), cx) {
        cx.quit();
    }
    true
}

pub(crate) fn close_window(window: &mut Window, cx: &mut App) {
    if close_all_when_locked(cx) {
        return;
    }
    keep_typed(window, cx);
    browser::window_closing(window, cx);
    window.remove_window();
}

pub fn keep_typed(window: &mut Window, cx: &mut App) {
    let main = window
        .root::<gpui_kit::base::Root>()
        .flatten()
        .and_then(|root| root.read(cx).view().clone().downcast::<MainView>().ok());
    if let Some(main) = main {
        main.update(cx, |main, cx| main.keep_typed(window, cx));
    }
}

pub(crate) fn keep_typed_everywhere(cx: &mut App) {
    for window in cx.windows() {
        let _ = window.update(cx, |_, window, cx| keep_typed(window, cx));
    }
}

pub(crate) fn close_all_when_locked(cx: &mut App) -> bool {
    if !db::locked(cx) {
        return false;
    }
    end_app_soon(cx);
    true
}

pub(crate) fn end_app_soon(cx: &mut App) {
    cx.spawn(async move |cx| {
        cx.update(|cx| {
            if !ask_parent_to_quit(cx) {
                close_every_window(cx);
            }
        })
    })
    .detach();
}

pub(crate) fn closing_ends_app(window: &Window, cx: &App) -> bool {
    db::locked(cx) || session::main_window(cx) == Some(window.window_handle())
}

pub(crate) fn guard_close(handle: AnyWindowHandle, cx: &mut App) {
    let guarded = handle.update(cx, |_, window, cx| {
        window.on_window_should_close(cx, |window, cx| {
            let closes = !close_all_when_locked(cx);
            if closes {
                keep_typed(window, cx);
            }
            closes
        })
    });
    if let Err(error) = guarded {
        eprintln!("ロック中に閉じたときの動きを、ウィンドウに付けられませんでした: {error}");
    }
}

pub(crate) fn quit_if_no_windows(cx: &mut App) {
    if session::is_quitting(cx) {
        return;
    }
    let main_closed = session::main_closed(cx);
    if !main_closed && (!cx.windows().is_empty() || !ipc::remote_windows(cx).is_empty()) {
        return;
    }
    close_every_window(cx);
}

fn close_every_window(cx: &mut App) {
    if session::is_quitting(cx) {
        return;
    }
    session::quitting(cx);
    for window in cx.windows() {
        let _ = window.update(cx, |_, window, _| window.remove_window());
    }
    update::install_on_quit(cx);
    cx.quit();
}

pub(crate) fn lock_now_or_settings(cx: &mut App) {
    if db::lock_enabled(cx) {
        db::lock_now(cx);
    } else {
        open_settings_in(None, Some(state::CustomizeSection::Lock), cx);
    }
}

fn main_view_in(handle: AnyWindowHandle, cx: &mut App) -> Option<Entity<MainView>> {
    handle
        .update(cx, |root, _, cx| {
            let root = root.downcast::<gpui_kit::base::Root>().ok()?;
            let view = root.read(cx).view().clone();
            view.downcast::<MainView>().ok()
        })
        .ok()
        .flatten()
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "op", content = "id", rename_all = "snake_case")]
pub(crate) enum MainOp {
    OpenTask(String),
    OpenComment(String),
    ViewAttachment(String),
    OpenAttachment(String),
    OpenWorkspace(String),
}

impl MainOp {
    fn run(&self, main: &mut MainView, window: &mut Window, cx: &mut Context<MainView>) {
        match self {
            MainOp::OpenTask(id) => main.open_panel(id, window, cx),
            MainOp::OpenComment(id) => main.open_comment(id, window, cx),
            MainOp::ViewAttachment(id) => main.view_attachment(id, window, cx),
            MainOp::OpenAttachment(id) => main.open_attachment(id, cx),
            MainOp::OpenWorkspace(id) => main.go(Nav::Workspace(id.clone()), cx),
        }
    }
}

fn in_main(op: MainOp, window: &mut Window, cx: &mut App) {
    let here = window
        .root::<gpui_kit::base::Root>()
        .flatten()
        .and_then(|root| root.read(cx).view().clone().downcast::<MainView>().ok());
    if let Some(main) = here.filter(|main| op.shows_in(main.read(cx))) {
        main.update(cx, |main, cx| op.run(main, window, cx));
        return;
    }
    in_recent_task_window(&op, cx);
}

const OPEN_IN_PLACE: &str = "main.open_in_place";

pub(crate) fn open_in_place(op: MainOp, window: &mut Window, cx: &mut App) {
    if matches!(op, MainOp::ViewAttachment(_) | MainOp::OpenAttachment(_)) {
        return in_main(op, window, cx);
    }
    if run_in_place(&op, Some(window), cx) {
        return;
    }
    if ipc::is_child(cx) {
        ipc::allow_foreground();
        match serde_json::to_value(&op) {
            Ok(body) => {
                if ipc::send_note(Some(0), OPEN_IN_PLACE, body, cx) {
                    return;
                }
                eprintln!("メインのウィンドウに、開く画面を渡せませんでした");
            }
            Err(error) => {
                eprintln!("開く画面を、メインのウィンドウへ送る形にできませんでした: {error}")
            }
        }
    }
    in_main(op, window, cx);
}

fn serve_open_in_place(cx: &mut App) {
    ipc::on_note(
        OPEN_IN_PLACE,
        |body, _, cx| match serde_json::from_value::<MainOp>(body) {
            Ok(op) => {
                if !run_in_place(&op, None, cx) {
                    in_recent_task_window(&op, cx);
                }
            }
            Err(error) => {
                eprintln!("別のウィンドウから届いた、開く画面を読めませんでした: {error}")
            }
        },
        cx,
    );
}

fn run_in_place(op: &MainOp, current: Option<&mut Window>, cx: &mut App) -> bool {
    let Some((handle, root, pane)) = place_for(op, current.as_deref(), cx) else {
        return false;
    };
    let show = |window: &mut Window, cx: &mut App| {
        root.update(cx, |root, cx| {
            root.focus_pane(pane, cx);
            match root.children.get(&pane).cloned() {
                Some(child) => child.update(cx, |child, cx| op.run(child, window, cx)),
                None => op.run(root, window, cx),
            }
        });
        window.activate_window();
    };
    match current {
        Some(window) if window.window_handle() == handle => {
            show(window, cx);
            true
        }
        _ => handle.update(cx, |_, window, cx| show(window, cx)).is_ok(),
    }
}

fn place_for(
    op: &MainOp,
    current: Option<&Window>,
    cx: &App,
) -> Option<(
    AnyWindowHandle,
    Entity<MainView>,
    malakt_core::panes::PaneId,
)> {
    let root_of = |handle: AnyWindowHandle| -> Option<Entity<MainView>> {
        let root = match current.filter(|window| window.window_handle() == handle) {
            Some(window) => window.root::<gpui_kit::base::Root>().flatten()?,
            None => handle.downcast::<gpui_kit::base::Root>()?.entity(cx).ok()?,
        };
        let main = root.read(cx).view().clone().downcast::<MainView>().ok()?;
        main.read(cx).hosted.is_none().then_some(main)
    };
    if let Some(task) = op.task(cx) {
        for handle in recent_windows(cx) {
            let Some(root) = root_of(handle) else {
                continue;
            };
            let view = root.read(cx);
            let showing = view.task_panes(cx).into_iter().find(|pane| {
                let panel = match view.children.get(pane) {
                    Some(child) => child.read(cx).panel.as_deref(),
                    None => view.panel.as_deref(),
                };
                panel == Some(task.as_str())
            });
            if let Some(pane) = showing {
                return Some((handle, root, pane));
            }
        }
    }
    let handle = session::main_window(cx)?;
    let root = root_of(handle)?;
    let pane = root.read(cx).task_panes(cx).into_iter().next()?;
    Some((handle, root, pane))
}

impl MainOp {
    fn task(&self, cx: &App) -> Option<String> {
        match self {
            MainOp::OpenTask(id) => Some(id.clone()),
            MainOp::OpenComment(id) => db::shared(cx)
                .read(cx)
                .store
                .comment(id)
                .ok()
                .map(|comment| comment.task_id),
            MainOp::ViewAttachment(_) | MainOp::OpenAttachment(_) | MainOp::OpenWorkspace(_) => {
                None
            }
        }
    }
}

impl MainOp {
    fn shows_in(&self, main: &MainView) -> bool {
        main.hosted.is_none() || !matches!(self, MainOp::OpenWorkspace(_))
    }
}

fn in_recent_task_window(op: &MainOp, cx: &mut App) {
    for handle in recent_windows(cx) {
        let Some(main) = main_view_in(handle, cx) else {
            continue;
        };
        if main.read(cx).bots_window || main.read(cx).hosted.is_some() {
            continue;
        }
        let _ = handle.update(cx, |_, window, cx| {
            main.update(cx, |main, cx| op.run(main, window, cx));
            window.activate_window();
        });
        return;
    }
    let state = match op {
        MainOp::OpenWorkspace(id) => session::WindowState {
            nav: format!("ws:{id}"),
            ..session::WindowState::default()
        },
        MainOp::OpenTask(id) => session::WindowState {
            panel: Some(id.clone()),
            ..session::WindowState::default()
        },
        MainOp::OpenComment(_) | MainOp::ViewAttachment(_) | MainOp::OpenAttachment(_) => return,
    };
    if let Err(err) = open_main_window_anywhere(Some(state), cx) {
        ai::shared(cx).update(cx, |s, cx| {
            s.set_error(
                Some(format!("タスクの画面のウィンドウを開けませんでした: {err}").into()),
                cx,
            )
        });
    }
}

pub(crate) fn recent_windows(cx: &App) -> Vec<AnyWindowHandle> {
    let mut windows = cx.windows();
    if let Some(stack) = cx.window_stack() {
        windows.sort_by_key(|w| stack.iter().position(|s| s == w).unwrap_or(usize::MAX));
    }
    windows
}

pub(crate) fn recent_task_window(cx: &App) -> Option<AnyWindowHandle> {
    recent_windows(cx).into_iter().find(|handle| {
        handle
            .downcast::<gpui_kit::base::Root>()
            .and_then(|root| root.read(cx).ok())
            .and_then(|root| root.view().clone().downcast::<MainView>().ok())
            .is_some_and(|main| main.read(cx).hosted.is_none())
    })
}

const SHOW_SHELL_PANE: &str = "ai.show_shell_pane";

type AskingPane = (EntityId, Option<Entity<MainView>>);

pub(crate) fn show_shell_home(
    of: Option<String>,
    asking: Option<(AskingPane, &mut Window)>,
    cx: &mut App,
) -> bool {
    let shared = ai::shared(cx);
    let place = shared.read(cx).shell_place;
    let shown = match place {
        ai::ShellPlace::Window(handle) => ipc::window_op(handle, ipc::WinOp::Activate, cx),
        ai::ShellPlace::Pane(pane) => match asking {
            Some((asking, window)) => show_shell_pane_from(pane, asking, window, cx),
            None => show_shell_pane(pane, cx),
        },
        ai::ShellPlace::Closed | ai::ShellPlace::Docked => false,
    };
    if shown && of.is_some() {
        shared.update(cx, |s, cx| s.put_shell(place, of, cx));
    }
    shown
}

pub(crate) fn show_shell_pane_from(
    pane: ipc::ViewRef,
    asking: (EntityId, Option<Entity<MainView>>),
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let held = (pane.proc == ipc::here(cx))
        .then(|| window.root::<gpui_kit::base::Root>().flatten())
        .flatten()
        .and_then(|root| {
            shell_pane_spot(root.read(cx).view().clone(), pane.entity, Some(&asking), cx)
        });
    if let Some(spot) = held {
        bring_shell_pane(spot, cx);
        window.activate_window();
        return true;
    }
    show_shell_pane(pane, cx)
}

pub(crate) fn show_shell_pane(pane: ipc::ViewRef, cx: &mut App) -> bool {
    if pane.proc == ipc::here(cx) {
        let Some((handle, spot)) = shell_pane_window(pane.entity, cx) else {
            return false;
        };
        bring_shell_pane(spot, cx);
        let _ = handle.update(cx, |_, window, _| window.activate_window());
        return true;
    }
    ipc::allow_foreground();
    let body = serde_json::json!({ "entity": pane.entity });
    let asked = ipc::send_note(Some(pane.proc), SHOW_SHELL_PANE, body, cx);
    if !asked {
        eprintln!("ブラウザとターミナルのペインがあるウィンドウに、手前に出るよう頼めませんでした");
    }
    asked
}

fn serve_shell_panes(cx: &mut App) {
    ipc::on_note(
        SHOW_SHELL_PANE,
        |body, _, cx| {
            let Some(entity) = body.get("entity").and_then(serde_json::Value::as_u64) else {
                eprintln!("別のウィンドウから届いた、手前に出すペインを読めませんでした");
                return;
            };
            let pane = ipc::ViewRef {
                proc: ipc::here(cx),
                entity,
            };
            let _ = show_shell_pane(pane, cx);
        },
        cx,
    );
}

type ShellPaneSpot = (Entity<MainView>, Option<malakt_core::panes::PaneId>);

fn bring_shell_pane((host, id): ShellPaneSpot, cx: &mut App) {
    host.update(cx, |host, cx| {
        let id = id.or_else(|| {
            let panes = host.layout.panes();
            panes.into_iter().find(|id| !host.children.contains_key(id))
        });
        if let Some(id) = id {
            host.focus_pane(id, cx);
        }
    });
}

fn shell_pane_window(entity: u64, cx: &mut App) -> Option<(AnyWindowHandle, ShellPaneSpot)> {
    cx.windows().into_iter().find_map(|handle| {
        handle
            .update(cx, |root, _, cx| {
                let root = root.downcast::<gpui_kit::base::Root>().ok()?;
                shell_pane_spot(root.read(cx).view().clone(), entity, None, cx)
            })
            .ok()
            .flatten()
            .map(|spot| (handle, spot))
    })
}

fn shell_pane_spot(
    view: AnyView,
    entity: u64,
    asking: Option<&(EntityId, Option<Entity<MainView>>)>,
    cx: &App,
) -> Option<ShellPaneSpot> {
    let main = view.downcast::<MainView>().ok()?;
    let host = match main.read(cx).hosted.clone() {
        Some(chat) => match asking {
            Some((id, panes)) if *id == chat.entity_id() => panes.clone(),
            _ => chat.read(cx).panes.clone(),
        }?,
        None => main,
    };
    let holds = |view: &MainView| {
        view.bot_pane
            .as_ref()
            .is_some_and(|pane| pane.entity_id().as_u64() == entity)
    };
    let view = host.read(cx);
    if holds(view) {
        return Some((host, None));
    }
    let id = view
        .children
        .iter()
        .find(|(_, child)| holds(child.read(cx)))
        .map(|(id, _)| *id)?;
    Some((host, Some(id)))
}

pub(crate) fn pane_host_in(handle: AnyWindowHandle, cx: &mut App) -> Option<Entity<MainView>> {
    handle
        .update(cx, |root, window, cx| {
            let root = root.downcast::<gpui_kit::base::Root>().ok()?;
            let main = root.read(cx).view().clone().downcast::<MainView>().ok()?;
            let Some(chat) = main.read(cx).hosted.clone() else {
                return Some(main);
            };
            if chat.read(cx).mode != PaneMode::ChatWindow {
                return None;
            }
            Some(chat.update(cx, |chat, cx| chat.window_panes(window, cx)))
        })
        .ok()
        .flatten()
}

pub(crate) fn pane_host_at(
    screen: Point<Pixels>,
    own: AnyWindowHandle,
    cx: &mut App,
) -> Option<(AnyWindowHandle, Entity<MainView>, Point<Pixels>)> {
    let mut windows = cx.windows();
    if let Some(stack) = cx.window_stack() {
        windows.sort_by_key(|w| stack.iter().position(|s| s == w).unwrap_or(usize::MAX));
    }
    let ghost = far_drag::ghost_window(cx);
    for handle in windows {
        if handle == own || Some(handle) == ghost {
            continue;
        }
        let Ok(bounds) = handle.update(cx, |_, window, _| window.bounds()) else {
            continue;
        };
        if !bounds.contains(&screen) {
            continue;
        }
        let host = pane_host_in(handle, cx)?;
        return Some((handle, host, screen - bounds.origin));
    }
    None
}

pub(crate) fn open_settings_in(
    main: Option<&WeakEntity<MainView>>,
    section: Option<state::CustomizeSection>,
    cx: &mut App,
) {
    let main = main.cloned();
    cx.defer(move |cx| open_settings_now(main.as_ref(), section, cx));
}

fn open_settings_now(
    main: Option<&WeakEntity<MainView>>,
    section: Option<state::CustomizeSection>,
    cx: &mut App,
) {
    let mut windows = recent_windows(cx);
    if let Some(active) = cx.active_window() {
        if let Some(ix) = windows.iter().position(|w| *w == active) {
            let window = windows.remove(ix);
            windows.insert(0, window);
        }
    }
    let wanted = main.and_then(WeakEntity::upgrade);
    let found = windows.into_iter().find_map(|handle| {
        let view = main_view_in(handle, cx)?;
        match &wanted {
            Some(wanted) if *wanted != view => None,
            _ => Some((handle, view)),
        }
    });
    let Some((handle, view)) = found else {
        return;
    };
    let _ = handle.update(cx, |_, window, cx| {
        window.activate_window();
        view.update(cx, |this, cx| {
            this.open_appearance(window, cx);
            if let Some(section) = section {
                this.show_appearance_section(section, window, cx);
            }
        });
    });
}

pub(crate) fn show_downloads(cx: &mut App) {
    term::shared(cx).update(cx, |terms, cx| {
        terms.show_downloads = true;
        cx.notify();
    });
}

const INACTIVE_FRAME_INTERVAL: std::time::Duration = std::time::Duration::from_millis(25);

pub(crate) fn window_base() -> WindowOptions {
    WindowOptions {
        inactive_frame_interval: Some(INACTIVE_FRAME_INTERVAL),
        ..gpui_kit::component::TitleBar::window_options()
    }
}

pub fn window_title(name: &str, cx: &App) -> String {
    app_look::window_title(name, cx)
}

pub fn open_ai_window_anywhere(mode: PaneMode, cx: &mut App) -> Result<Option<ipc::WinRef>> {
    let elsewhere = match mode {
        PaneMode::ChatWindow => Some(child::Open::Bots),
        PaneMode::ShellWindow => Some(child::Open::Shell),
        _ => None,
    };
    if let Some(what) = elsewhere {
        if child::open_elsewhere(&what, cx)? {
            return Ok(None);
        }
    }
    let handle = open_ai_window(mode, cx)?;
    Ok(Some(ipc::win_ref(handle, cx)))
}

pub(crate) fn open_shell_window(cx: &mut App) {
    let opened = open_ai_window_anywhere(PaneMode::ShellWindow, cx);
    ai::shared(cx).update(cx, |s, cx| match opened {
        Ok(None) => {}
        Ok(Some(handle)) => {
            let of = s.shell_of.clone();
            s.put_shell(ai::ShellPlace::Window(handle), of, cx)
        }
        Err(e) => s.set_error(
            Some(format!("ターミナルのウィンドウを開けませんでした: {e}").into()),
            cx,
        ),
    });
}

pub fn open_ai_window(mode: PaneMode, cx: &mut App) -> Result<AnyWindowHandle> {
    let px = |value: f32| px(value * UI_SCALE);
    let (title, window_size) = match mode {
        PaneMode::ShellWindow => (
            term::shared(cx).read(cx).active_label(cx),
            size(px(640.), px(480.)),
        ),
        _ => ("bots".into(), size(px(860.), px(720.))),
    };
    let offset = px(28.) * (cx.windows().len() % 8) as f32;
    let slot = usize::from(mode == PaneMode::ShellWindow);
    let bounds = match ai::shared(cx).read(cx).window_bounds[slot] {
        Some([x, y, w, h]) => Bounds {
            origin: point(gpui_kit::px(x), gpui_kit::px(y)),
            size: size(gpui_kit::px(w), gpui_kit::px(h)),
        },
        None => Bounds {
            origin: point(px(160.) + offset, px(100.) + offset),
            size: window_size,
        },
    };
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(320.), px(280.))),
        titlebar: Some(TitlebarOptions {
            title: Some(window_title(&title, cx).into()),
            ..gpui_kit::component::TitleBar::title_bar_options()
        }),
        #[cfg(target_os = "linux")]
        window_decorations: Some(WindowDecorations::Client),
        app_id: Some(crate::app_id().into()),
        icon: window_icon(cx),
        ..crate::window_base()
    };
    let (handle, _) = gpui_kit::open_window(options, cx, |window, cx| hosting(mode, window, cx))?;
    let kind = match mode {
        PaneMode::ShellWindow => on_top::Kind::Shell,
        _ => on_top::Kind::Chat,
    };
    on_top::opened(handle, kind, None, cx);
    profile_icon::opened(handle, cx);
    app_look::titled_window(handle, Some(&title), cx);
    Ok(handle)
}

fn hosting(mode: PaneMode, window: &mut Window, cx: &mut App) -> Entity<MainView> {
    let pane = cx.new(|cx| {
        let mut pane = AiPane::new(mode, None, window, cx);
        pane.hosted = true;
        pane
    });
    cx.new(|cx| MainView::hosting(pane, window, cx))
}

pub fn window_pane(window: &Window, cx: &App) -> Option<Entity<AiPane>> {
    window
        .root::<gpui_kit::base::Root>()
        .flatten()
        .and_then(|root| root.read(cx).view().clone().downcast::<MainView>().ok())
        .and_then(|main| main.read(cx).hosted.clone())
}

pub fn open_threads(chat: &str, cx: &mut App) -> Result<()> {
    open_threads_in(chat, true, cx)
}

pub(crate) fn open_threads_in(chat: &str, elsewhere: bool, cx: &mut App) -> Result<()> {
    let session = ai::shared(cx);
    if session
        .update(cx, |s, cx| s.thread_session(chat, cx))
        .is_none()
    {
        return Ok(());
    }
    let open = session.update(cx, |s, cx| {
        s.set_threads_show(Some(chat.to_owned()), cx);
        s.threads_window
    });
    if let Some(handle) = open {
        if ipc::window_op(handle, ipc::WinOp::Activate, cx) {
            return Ok(());
        }
    }
    if elsewhere && child::open_elsewhere(&child::Open::Threads(chat.to_owned()), cx)? {
        return Ok(());
    }
    let px = |value: f32| px(value * UI_SCALE);
    let offset = px(28.) * (cx.windows().len() % 8) as f32;
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: point(px(200.) + offset, px(120.) + offset),
            size: size(px(900.), px(680.)),
        })),
        window_min_size: Some(size(px(320.), px(280.))),
        titlebar: Some(TitlebarOptions {
            title: Some(window_title(ai_view::THREADS_TITLE, cx).into()),
            ..gpui_kit::component::TitleBar::title_bar_options()
        }),
        #[cfg(target_os = "linux")]
        window_decorations: Some(WindowDecorations::Client),
        app_id: Some(crate::app_id().into()),
        icon: window_icon(cx),
        ..crate::window_base()
    };
    let (handle, _) = gpui_kit::open_window(options, cx, |window, cx| {
        hosting(PaneMode::Threads, window, cx)
    })?;
    let at = ipc::win_ref(handle, cx);
    session.update(cx, |s, cx| s.set_threads_window(Some(at), cx));
    on_top::opened(handle, on_top::Kind::Chat, None, cx);
    profile_icon::opened(handle, cx);
    app_look::titled_window(handle, Some(ai_view::THREADS_TITLE), cx);
    Ok(())
}

fn load_fonts(cx: &mut App) {
    let fonts: Vec<std::borrow::Cow<'static, [u8]>> = vec![
        include_bytes!("../assets/fonts/LINESeedJP-Regular.ttf")
            .as_slice()
            .into(),
        include_bytes!("../assets/fonts/LINESeedJP-Bold.ttf")
            .as_slice()
            .into(),
        include_bytes!("../assets/fonts/JetBrainsMonoNerdFontMono-Regular.ttf")
            .as_slice()
            .into(),
    ];
    let _ = cx.text_system().add_fonts(fonts);
}

pub fn initial_window_size(screen: Option<Size<Pixels>>) -> Size<Pixels> {
    let Some(screen) = screen else {
        return size(px(1280.), px(720.));
    };
    let screen_w = f32::from(screen.width);
    let screen_h = f32::from(screen.height);
    let width = (screen_w / 2.).clamp(1280., 1920.).min(screen_w * 0.92);
    let height = (width * 9. / 16.).min(screen_h * 0.88);
    size(px(width.round()), px(height.round()))
}

fn window_icon(cx: &App) -> Option<std::sync::Arc<image::RgbaImage>> {
    profile_icon::window_icon(cx)
}

#[cfg(test)]
mod tests {
    use super::initial_window_size;
    use gpui_kit::{px, size, AnyWindowHandle, Entity, TestAppContext};

    use crate::state::{CustomizeSection, MainView, Modal};

    fn start(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<MainView>) {
        cx.update(|cx| crate::init(malakt_core::Store::open_in_memory().unwrap(), cx));
        let opened = cx.update(crate::open_main_window).unwrap();
        cx.run_until_parked();
        opened
    }

    #[gpui_kit::test]
    fn the_task_window_is_the_open_window_without_a_hosted_chat(cx: &mut TestAppContext) {
        let (window, view) = start(cx);
        cx.update(|cx| {
            assert!(view.read(cx).hosted.is_none());
            assert_eq!(crate::recent_task_window(cx), Some(window));
        });
    }

    #[gpui_kit::test]
    fn quit_from_the_menu_marks_the_app_as_quitting(cx: &mut TestAppContext) {
        let (window, _) = start(cx);
        cx.update(|cx| assert!(!crate::session::is_quitting(cx)));
        cx.dispatch_action(window, crate::Quit);
        cx.run_until_parked();
        cx.update(|cx| assert!(crate::session::is_quitting(cx)));
    }

    #[gpui_kit::test]
    fn the_downloads_key_shows_the_downloads(cx: &mut TestAppContext) {
        let (window, _) = start(cx);
        cx.update(|cx| assert!(!crate::term::shared(cx).read(cx).show_downloads));
        cx.dispatch_action(window, crate::shell_keys::ShowDownloads);
        cx.run_until_parked();
        cx.update(|cx| assert!(crate::term::shared(cx).read(cx).show_downloads));
    }

    #[gpui_kit::test]
    fn lock_now_without_a_lock_opens_the_lock_settings(cx: &mut TestAppContext) {
        let (window, view) = start(cx);
        cx.dispatch_action(window, crate::LockNow);
        cx.run_until_parked();
        cx.update(|cx| {
            let view = view.read(cx);
            assert_eq!(view.modal, Modal::Appearance);
            assert_eq!(view.appearance_section, CustomizeSection::Lock);
        });
    }

    #[test]
    fn database_moves_to_the_new_place_once() {
        let root = tempfile::tempdir().unwrap();
        let (old, new) = (root.path().join("old"), root.path().join("new"));
        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir_all(&new).unwrap();
        super::move_database(&old, &new).unwrap();
        assert!(!new.join("data.sqlite3").exists());

        std::fs::write(old.join("data.sqlite3"), b"db").unwrap();
        std::fs::write(old.join("data.sqlite3-wal"), b"wal").unwrap();
        super::move_database(&old, &new).unwrap();
        assert_eq!(std::fs::read(new.join("data.sqlite3")).unwrap(), b"db");
        assert_eq!(std::fs::read(new.join("data.sqlite3-wal")).unwrap(), b"wal");
        assert!(!old.join("data.sqlite3").exists());
        assert!(!old.join("data.sqlite3-wal").exists());

        std::fs::write(old.join("data.sqlite3"), b"stale").unwrap();
        super::move_database(&old, &new).unwrap();
        assert_eq!(std::fs::read(new.join("data.sqlite3")).unwrap(), b"db");
        assert!(old.join("data.sqlite3").exists());
        super::move_database(&new, &new).unwrap();
        assert_eq!(std::fs::read(new.join("data.sqlite3")).unwrap(), b"db");
    }

    #[test]
    fn window_size_follows_the_screen() {
        let of = |w: f32, h: f32| {
            let s = initial_window_size(Some(size(px(w), px(h))));
            (f32::from(s.width), f32::from(s.height))
        };
        assert_eq!(of(3840., 2160.), (1920., 1080.));
        assert_eq!(of(2560., 1440.), (1280., 720.));
        assert_eq!(of(1920., 1080.), (1280., 720.));
        assert_eq!(of(5120., 2880.), (1920., 1080.));
        let (w, h) = of(1366., 768.);
        assert!(w < 1366. && h < 768.);
        assert_eq!(initial_window_size(None), size(px(1280.), px(720.)));
    }
}
