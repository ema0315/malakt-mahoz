//! malakt-mahoz の画面。gpui で描く。

pub mod agent_chip;
pub mod ai;
pub mod ai_pick;
pub mod ai_settings;
pub mod ai_tools;
pub mod ai_view;
pub mod artifact;
mod artifact_chip;
pub mod artifact_list;
pub mod autoscroll;
pub mod autostart;
pub mod bot_focus;
mod bot_look;
pub mod browser;
pub mod browser_popup;
pub mod caldav;
mod caldav_settings;
mod caret;
mod cell_menu;
pub mod chats_pane;
pub mod child;
pub mod cli;
pub(crate) mod clock;
pub mod close_guard;
pub mod crash;
pub mod date_pick;
pub mod db;
mod dictation;
pub mod download_rules;
pub mod download_settings;
pub mod downloads;
pub mod downloads_ui;
pub mod drops;
pub mod estimate_pick;
pub mod faces;
pub mod far_drag;
mod feel;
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
pub mod now_playing;
pub mod on_top;
pub mod pane_pick;
pub mod panes;
pub mod part;
pub mod passkey;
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
mod render;
mod repeat_view;
pub mod scroll;
pub mod session;
pub mod shadow;
pub mod shell_keys;
pub mod shortcuts;
pub mod state;
mod stats_chart;
mod task_chip;
mod task_urls;
pub mod term;
pub mod theme;
pub mod timer;
pub mod timing_view;
pub mod update;
mod webview;
pub mod ws_drag;

use std::path::PathBuf;

use gpui_kit::*;

pub use ai::AiConfig;
pub use ai_view::{AiPane, PaneMode};
pub use db::{Db, Shared};
pub use state::{
    anchor_at, Assets, CommentMode, Compose, MainView, Modal, Nav, NOTICE_FADE, NOTICE_LIFE,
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

/// 画面に出すアプリの名前。
pub const APP_NAME: &str = "Malakt Mahoz";
/// 寸法（px で決めた幅・高さ）の拡大率。
pub const UI_SCALE: f32 = 1.25;
/// 文字（rem）の拡大率。寸法より控えめにする。
pub const TEXT_SCALE: f32 = 1.1;
/// OS がウィンドウや通知をこのアプリのものと見分けるための名前。
pub const APP_ID: &str = "io.github.ema0315.malakt-mahoz";

/// データベースの場所。`MALAKT_MAHOZ_DB` で変えられる。
///
/// この PC だけのデータを置く場所に置く（Windows は `%LOCALAPPDATA%`、macOS は
/// `~/Library/Application Support`、Linux は `~/.local/share`）。タスクも添付も設定も、
/// この 1 つのファイルに入る。デフォルトでないプロファイルは、その下の `profiles/<ID>/` に置く
/// （[`profiles`]）。
pub fn database_path() -> PathBuf {
    if let Some(path) = std::env::var_os("MALAKT_MAHOZ_DB") {
        return PathBuf::from(path);
    }
    let base = profiles::base_dir();
    let id = profiles::current_id();
    let dir = profiles::dir_in(&base, &id);
    // 失敗したら、このあとデータベースを開くところでエラーになる
    let _ = std::fs::create_dir_all(&dir);
    // 前の版は、Windows ではほかの PC と同期される場所（%APPDATA%）に置いていた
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

/// OS に見せるアプリの名前。デフォルトでないプロファイルは、プロファイルの名前を添える。
/// 起動したときの名前を使う（あとで名前を変えても、次に起動するまでは同じ）。
pub fn app_name() -> &'static str {
    static NAME: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    NAME.get_or_init(|| {
        let id = profiles::current_id();
        if id.is_empty() {
            return APP_NAME.to_owned();
        }
        match profiles::read(&profiles::base_dir())
            .ok()
            .and_then(|list| list.into_iter().find(|p| p.id == id))
        {
            Some(profile) => format!("{APP_NAME} - {}", profile.label()),
            None => APP_NAME.to_owned(),
        }
    })
}

/// OS がウィンドウや通知をこのアプリ（このプロファイル）のものと見分けるための名前。
pub fn app_id() -> &'static str {
    static ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ID.get_or_init(|| profiles::app_id_of(&profiles::current_id()))
}

const DATA_DIR: &str = "malakt-mahoz";
pub(crate) const DATA_FILE: &str = "data.sqlite3";

/// 前の場所にあるデータベースを、新しい場所へ移す。新しい場所にもうあれば何もしない。
/// 途中で失敗したら、移した分を戻して、前の場所のまま使えるようにする。
pub fn move_database(old: &std::path::Path, new: &std::path::Path) -> std::io::Result<()> {
    if old == new || !old.join(DATA_FILE).exists() || new.join(DATA_FILE).exists() {
        return Ok(());
    }
    // 本体のほかに、書きかけの分（-wal）と、その目次（-shm）がある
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
        // 別のドライブへは名前の付け替えができないので、写してから消す
        let result = std::fs::rename(&from, new.join(name)).or_else(|_| {
            std::fs::copy(&from, new.join(name)).and_then(|_| std::fs::remove_file(&from))
        });
        if let Err(error) = result {
            for name in moved {
                // 戻せなかった分は新しい場所に残り、次に開くときにもう一度試す
                let _ = std::fs::rename(new.join(name), old.join(name));
            }
            let _ = std::fs::remove_file(new.join(name));
            return Err(error);
        }
        moved.push(name);
    }
    Ok(())
}

/// アプリ全体の準備。ウィンドウを開く前に 1 回呼ぶ。
pub fn init(store: malakt_core::Store, cx: &mut App) {
    init_with(store, AiConfig::default(), cx);
}

/// AI の外とのやり取り（API、キーチェーン、gh）を差し替えて準備する。テスト用。
pub fn init_with(store: malakt_core::Store, ai: AiConfig, cx: &mut App) {
    // OS の通知に出るアプリの名前。通知を出す前に決めておく
    cx.set_app_identity(app_id(), app_name());
    gpui_kit::init(cx);
    // 部品の中の文言（色を選ぶところの「パレット」など）も日本語にする
    gpui_kit::component::set_locale("ja");
    load_fonts(cx);
    profiles::init(cx);
    db::init(store, cx);
    db::watch_keys(cx);
    // ホイールクリックの自動スクロールを、Esc などのキーで終わらせる
    autoscroll::init(cx);
    plugins::init(cx);
    passkey::init(cx);
    // 別のプロセスのウィンドウでは、bot の会話は親のプロセスの会話の写し
    if ipc::is_child(cx) {
        ai::mirror::init_mirror(ai, cx);
    } else {
        ai::init(ai, cx);
    }
    term::init(cx);
    downloads::init(cx);
    far_drag::init(cx);
    ai_tools::init(cx);
    reminders::init(cx);
    caldav::init(cx);
    update::init(cx);
    autostart::init(cx);
    now_playing::init(cx);
    pomodoro::init(cx);
    timer::init(cx);
    theme::init(cx);
    // 選んだ Markdown を、元の書き方でコピーする
    md_copy::init(cx);
    cx.bind_keys([
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-j", ToggleAi, Some("MainView")),
        #[cfg(not(target_os = "macos"))]
        KeyBinding::new("ctrl-j", ToggleAi, Some("MainView")),
        // 入力欄の中では、Ctrl+C はコピーのまま
        KeyBinding::new("ctrl-c", StopAi, Some("AiChat")),
        KeyBinding::new("ctrl-c", StopAi, Some("AiShell")),
        // Ctrl+N は新しいタスク（shortcuts.rs）
        KeyBinding::new(secondary!("shift-n"), NewWindow, None),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-q", Quit, None),
        #[cfg(not(target_os = "macos"))]
        KeyBinding::new("ctrl-q", Quit, None),
        // ロックは Shift も一緒に押す。Ctrl+L はシェルとターミナルの「画面を消す」なので、
        // どの画面（ターミナル・ブラウザのページを含む）でも同じキーでロックできるようにする
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-shift-l", LockNow, None),
        #[cfg(not(target_os = "macos"))]
        KeyBinding::new("ctrl-shift-l", LockNow, None),
        // シェルの中では、Ctrl+L は画面を消す
        KeyBinding::new("ctrl-l", ClearShell, Some("AiShell")),
        KeyBinding::new("ctrl-l", ClearShell, Some("AiShell > Input")),
        KeyBinding::new("escape", Dismiss, Some("MainView")),
        // 左から出した会話の一覧の Esc は、一覧だけを閉じる
        KeyBinding::new("escape", CloseChats, Some("AiChats")),
        // API キーを変えている間の Esc は、書きかけのキーを捨てるだけ（設定は閉じない）
        KeyBinding::new("escape", CancelKeyEdit, Some("AiKeyEditor")),
        // CalDAV のアカウントを書いている間の Esc は、書きかけを捨てるだけ（設定は閉じない）
        KeyBinding::new("escape", CancelKeyEdit, Some("CalDavForm")),
        KeyBinding::new("ctrl-b", PanePrefix, Some("MainView")),
        // AI bot を別ウィンドウで開いているときも、そのウィンドウをペインに分けられる
        KeyBinding::new("ctrl-b", PanePrefix, Some("AiWindow")),
        // 今のペインを閉じる。入力欄の中では、切り取りのまま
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
    // カレンダーの中の矢印などは、一覧のキーより後に割り当てる
    date_pick::bind(cx);
    // 場所を決めていない割り当て（ロックなど）より後に割り当てる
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
        // 別のプロセスのウィンドウからは、親にアプリ全体を終わらせてもらう
        if ipc::is_child(cx) {
            if !ipc::tell_parent(serde_json::json!({ "quit": true }), cx) {
                cx.quit();
            }
            return;
        }
        quit_app(cx)
    });
    cx.on_action(|_: &LockNow, cx| lock_now_or_settings(cx));
    // ブラウザの画面の外（リンクから開いた小さなウィンドウ）では、ブラウザの画面に出す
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
            MenuItem::action("全画面", shortcuts::ToggleFullscreen),
            MenuItem::action("キー操作", shortcuts::ShowKeys),
            MenuItem::action("今すぐロック", LockNow),
            MenuItem::separator(),
            MenuItem::action("終了", Quit),
        ],
        disabled: false,
    }]);
}

/// 前に閉じたときのウィンドウを、見ていた画面ごと開き直す。なければ 1 枚だけ開く。
/// 最初の 1 枚（メインのウィンドウ）はこのプロセスで、ほかは開けるなら別のプロセスで開く。
pub fn open_saved_windows(cx: &mut App) -> Result<(AnyWindowHandle, Entity<MainView>)> {
    let mut saved = session::saved(cx).into_iter();
    let first = match saved.next() {
        Some(state) => open_window_with(Some(state), cx)?,
        None => return open_main_window(cx),
    };
    for state in saved {
        open_main_window_anywhere(Some(state), cx)?;
    }
    Ok(first)
}

/// メインのウィンドウを 1 枚開く。何枚でも開ける。
pub fn open_main_window(cx: &mut App) -> Result<(AnyWindowHandle, Entity<MainView>)> {
    open_window_with(None, cx)
}

/// タスクの画面のウィンドウを、もう 1 枚開く。`state` があれば、その画面とペインの配置で開く。
/// 開けるなら別のプロセスで開く（重いウィンドウがほかのウィンドウを待たせない）。
pub fn open_main_window_anywhere(state: Option<session::WindowState>, cx: &mut App) -> Result<()> {
    if child::open_elsewhere(&child::Open::Main(state.clone().map(Box::new)), cx)? {
        return Ok(());
    }
    open_window_with(state, cx).map(|_| ())
}

/// アプリを終わらせる（親）。シェルと bot が動かしているものを止め、画面の状態を保存してから閉じる。
pub fn quit_app(cx: &mut App) {
    session::quitting(cx);
    update::install_on_quit(cx);
    cx.quit()
}

pub(crate) fn open_window_with(
    saved: Option<session::WindowState>,
    cx: &mut App,
) -> Result<(AnyWindowHandle, Entity<MainView>)> {
    let screen = cx.primary_display().map(|display| display.bounds().size);
    let mut bounds = Bounds::centered(None, initial_window_size(screen), cx);
    // 2 枚目からは少しずらして重ならないようにする
    let offset = px(28.) * (cx.windows().len() % 8) as f32;
    bounds.origin += point(offset, offset);
    // 前に置いていた位置と大きさがあれば、そこに開く
    let place = saved
        .as_ref()
        .and_then(|state| state.window_bounds(cx))
        .unwrap_or(WindowBounds::Windowed(bounds));
    // OS のタイトルバーは出さず、アプリの中の細いバーで代える
    let options = WindowOptions {
        window_bounds: Some(place),
        window_min_size: Some(size(px(360.), px(420.))),
        titlebar: Some(TitlebarOptions {
            title: Some(app_name().into()),
            ..gpui_kit::component::TitleBar::title_bar_options()
        }),
        #[cfg(target_os = "linux")]
        window_decorations: Some(WindowDecorations::Client),
        app_id: Some(crate::app_id().into()),
        icon: window_icon(),
        ..crate::window_base()
    };
    let opened = gpui_kit::open_window(options, cx, |window, cx| {
        cx.new(|cx| {
            let mut view = MainView::new(window, cx);
            if let Some(state) = &saved {
                view.restore_session(state, window, cx);
            }
            view.track_session(window, cx);
            view
        })
    })?;
    // 前に最前面に出していたウィンドウは、また出す
    let pinned = saved.as_ref().is_some_and(|state| state.on_top);
    on_top::opened(opened.0, on_top::Kind::Task, Some(pinned), cx);
    profile_icon::opened(opened.0, cx);
    if session::set_main(opened.1.entity_id(), opened.0, cx) {
        // メインを最小化したら、ほかのウィンドウも最小化する。元に戻したら、一緒に戻す
        opened.0.update(cx, |_, window, _| {
            window
                .observe_window_visibility(|_, window, cx| follow_main(window, cx))
                .detach();
        })?;
    }
    Ok(opened)
}

/// ウィンドウを最小化しているか。
pub(crate) fn is_minimized(window: &Window) -> bool {
    // macOS では、ほかのウィンドウに隠れたときも「見えていない」になるので、ウィンドウに直接聞く
    #[cfg(target_os = "macos")]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let Ok(handle) = HasWindowHandle::window_handle(window) else {
            return false;
        };
        let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
            return false;
        };
        let view = handle.ns_view.as_ptr().cast::<objc2::runtime::AnyObject>();
        // SAFETY: `view` は、このウィンドウが開いている間ずっと生きている NSView。メインスレッドで呼ぶ
        unsafe {
            let native: *mut objc2::runtime::AnyObject = objc2::msg_send![view, window];
            !native.is_null() && objc2::msg_send![native, isMiniaturized]
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        !window.is_visible()
    }
}

/// メインのウィンドウの最小化と復帰に、ほかのウィンドウを合わせる。
fn follow_main(main: &mut Window, cx: &mut App) {
    let main_handle = main.window_handle();
    if is_minimized(main) {
        let mut shown = Vec::new();
        for window in cx.windows() {
            // 自分で最小化してあるウィンドウは、メインを戻すときに戻さない
            let open = window.update(cx, |_, window, _| !is_minimized(window));
            if window != main_handle && open.unwrap_or(false) {
                shown.push(window);
            }
        }
        for window in session::tuck(shown, cx) {
            // 調べたあとに閉じたウィンドウは、そのままでよい
            let _ = window.update(cx, |_, window, _| window.minimize_window());
        }
        // 別のプロセスのウィンドウも、一緒に最小化する
        for window in ipc::remote_windows(cx) {
            ipc::window_op(window, ipc::WinOp::Tuck, cx);
        }
    } else {
        // 一緒に最小化した別のプロセスのウィンドウを戻す（一緒に最小化していないものは、そのまま）
        for window in ipc::remote_windows(cx) {
            ipc::window_op(window, ipc::WinOp::Untuck, cx);
        }
        let tucked = session::untuck(cx);
        if tucked.is_empty() {
            return;
        }
        for window in tucked {
            // 覚えたあとに閉じたウィンドウは、そのままでよい
            let _ = window.update(cx, |_, window, _| window.activate_window());
        }
        // 最後にメインを手前に戻す
        main.activate_window();
    }
}

/// メインのウィンドウ（最初に開いた 1 枚）を閉じたら、ほかのウィンドウ（追加のウィンドウ、
/// 別ウィンドウに出したペイン、AI bot、シェル）もすべて閉じて終了する。
/// 閉じたウィンドウは次の起動で戻す。新しい版を取ってあれば、ここで入れ替える。
pub fn quit_when_main_closes(cx: &mut App) {
    cx.on_window_closed(|cx, _| {
        if session::is_quitting(cx) || !(session::main_closed(cx) || cx.windows().is_empty()) {
            return;
        }
        session::quitting(cx);
        for window in cx.windows() {
            // もう閉じたウィンドウは、そのままでよい
            let _ = window.update(cx, |_, window, _| window.remove_window());
        }
        update::install_on_quit(cx);
        cx.quit();
    })
    .detach();
}

/// 「ロックする」。ロックが無効なときは、ロックを有効にする設定を開く。
pub(crate) fn lock_now_or_settings(cx: &mut App) {
    if db::lock_enabled(cx) {
        db::lock_now(cx);
    } else {
        open_settings_in(None, Some(state::CustomizeSection::Lock), cx);
    }
}

/// ウィンドウの中のタスクの画面。タスクの画面のウィンドウでなければ `None`。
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

/// タスクの画面で `f` をする。`main` があればそこで、なければ（別ウィンドウのチャット、bots のウィンドウ）
/// メインのウィンドウのタスクの画面でして、そのウィンドウを手前に出す。タスクの画面がどこにもなければ何もしない。
pub(crate) fn in_main(
    main: Option<&WeakEntity<MainView>>,
    window: &mut Window,
    cx: &mut App,
    f: impl FnOnce(&mut MainView, &mut Window, &mut Context<MainView>),
) {
    if let Some(main) = main.and_then(|main| main.upgrade()) {
        main.update(cx, |main, cx| f(main, window, cx));
        return;
    }
    let mut handles: Vec<AnyWindowHandle> = session::main_window(cx).into_iter().collect();
    handles.extend(cx.windows());
    for handle in handles {
        let Some(main) = main_view_in(handle, cx) else {
            continue;
        };
        if main.read(cx).bots_window {
            continue;
        }
        // 調べたあとに閉じたウィンドウなら、開く先がない
        let _ = handle.update(cx, |_, window, cx| {
            main.update(cx, |main, cx| f(main, window, cx));
            window.activate_window();
        });
        return;
    }
}

/// ウィンドウのペインを持つ画面。タスクの画面のウィンドウと bots のウィンドウにある。
pub(crate) fn pane_host_in(handle: AnyWindowHandle, cx: &mut App) -> Option<Entity<MainView>> {
    handle
        .update(cx, |root, window, cx| {
            let root = root.downcast::<gpui_kit::base::Root>().ok()?;
            let view = root.read(cx).view().clone();
            match view.clone().downcast::<MainView>() {
                Ok(main) => Some(main),
                Err(_) => {
                    let chat = view.downcast::<AiPane>().ok()?;
                    if chat.read(cx).mode != PaneMode::ChatWindow {
                        return None;
                    }
                    Some(chat.update(cx, |chat, cx| chat.window_panes(window, cx)))
                }
            }
        })
        .ok()
        .flatten()
}

/// 画面の上の位置 `screen` にある、`own` のほかのウィンドウのペインを持つ画面と、
/// そのウィンドウの中での位置。重なっていれば、手前のウィンドウ。
pub(crate) fn pane_host_at(
    screen: Point<Pixels>,
    own: AnyWindowHandle,
    cx: &mut App,
) -> Option<(AnyWindowHandle, Entity<MainView>, Point<Pixels>)> {
    let mut windows = cx.windows();
    // OS が重なりの順を教えてくれるなら、手前のウィンドウから見る
    if let Some(stack) = cx.window_stack() {
        windows.sort_by_key(|w| stack.iter().position(|s| s == w).unwrap_or(usize::MAX));
    }
    for handle in windows {
        if handle == own {
            continue;
        }
        // 閉じている途中のウィンドウには落とせない
        let Ok(bounds) = handle.update(cx, |_, window, _| window.bounds()) else {
            continue;
        };
        if !bounds.contains(&screen) {
            continue;
        }
        // いちばん手前のウィンドウがペインを持たなければ、どこにも入れない
        let host = pane_host_in(handle, cx)?;
        return Some((handle, host, screen - bounds.origin));
    }
    None
}

/// 設定を開いて、そのウィンドウを手前に出す。`section` があれば、その見出しまでスクロールする。
/// `main` がない（閉じた）ときは、今のウィンドウのタスクの画面、なければメインのウィンドウに開く。
pub(crate) fn open_settings_in(
    main: Option<&WeakEntity<MainView>>,
    section: Option<state::CustomizeSection>,
    cx: &mut App,
) {
    // キーやメニューから呼ぶときは、そのウィンドウを更新している最中なので、終わってから開く
    let main = main.cloned();
    cx.defer(move |cx| open_settings_now(main.as_ref(), section, cx));
}

fn open_settings_now(
    main: Option<&WeakEntity<MainView>>,
    section: Option<state::CustomizeSection>,
    cx: &mut App,
) {
    let mut windows = cx.windows();
    // 今のウィンドウ、メインのウィンドウの順に探す
    for first in [session::main_window(cx), cx.active_window()]
        .into_iter()
        .flatten()
    {
        if let Some(ix) = windows.iter().position(|w| *w == first) {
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
    // 探したあとに閉じたウィンドウなら、開く先がない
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

/// ダウンロードの一覧を、ブラウザの画面のツールバーの下に出す。次に描くブラウザの画面が出す。
pub(crate) fn show_downloads(cx: &mut App) {
    term::shared(cx).update(cx, |terms, cx| {
        terms.show_downloads = true;
        cx.notify();
    });
}

/// 前面にないウィンドウが、動いている間に次のコマを描くまでの最短の間隔。
///
/// gpui の標準（1/30 秒）は、60Hz の画面の 2 コマ分とちょうど同じ長さになる。描き始めが少し
/// 前後するだけで 2 コマ目に間に合わず 3 コマ目に回り、動きが飛び飛びになる。2 コマ分より
/// 短くして、いつも 2 コマ目で描けるようにする（60Hz では 1 秒に 30 コマのまま）。
const INACTIVE_FRAME_INTERVAL: std::time::Duration = std::time::Duration::from_millis(25);

/// どのウィンドウにも共通の開き方。ウィンドウごとの項目は、これに重ねて決める。
pub(crate) fn window_base() -> WindowOptions {
    WindowOptions {
        inactive_frame_interval: Some(INACTIVE_FRAME_INTERVAL),
        ..gpui_kit::component::TitleBar::window_options()
    }
}

/// 別ウィンドウの名前。中身の名前のあとに、アプリの名前を付ける。
pub fn window_title(name: &str) -> String {
    format!("{name} - {APP_NAME}")
}

/// AI bot（bots のウィンドウ）か、シェルだけのウィンドウを開く。開けるなら別のプロセスで開き、
/// `None` を返す（開いたウィンドウが、自分で bot の会話に知らせる）。
/// このプロセスで開いたら、そのウィンドウを返す。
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

/// AI bot、またはシェルだけのウィンドウを、このプロセスで開く。
pub fn open_ai_window(mode: PaneMode, cx: &mut App) -> Result<AnyWindowHandle> {
    let px = |value: f32| px(value * UI_SCALE);
    let (title, window_size) = match mode {
        PaneMode::ShellWindow => (
            window_title(&term::shared(cx).read(cx).active_label(cx)),
            size(px(640.), px(480.)),
        ),
        _ => (window_title("bots"), size(px(860.), px(720.))),
    };
    let offset = px(28.) * (cx.windows().len() % 8) as f32;
    // 前に置いていた位置と大きさがあれば、そこに開く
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
        // メインのウィンドウと同じく、OS のタイトルバーは出さず、中の細いバーで代える
        titlebar: Some(TitlebarOptions {
            title: Some(title.into()),
            ..gpui_kit::component::TitleBar::title_bar_options()
        }),
        #[cfg(target_os = "linux")]
        window_decorations: Some(WindowDecorations::Client),
        app_id: Some(crate::app_id().into()),
        icon: window_icon(),
        ..crate::window_base()
    };
    let (handle, _) = gpui_kit::open_window(options, cx, |window, cx| {
        cx.new(|cx| AiPane::new(mode, None, window, cx))
    })?;
    let kind = match mode {
        PaneMode::ShellWindow => on_top::Kind::Shell,
        _ => on_top::Kind::Chat,
    };
    on_top::opened(handle, kind, None, cx);
    profile_icon::opened(handle, cx);
    Ok(handle)
}

/// 並列の会話 `chat` を、並列の会話を見るウィンドウで開く。ウィンドウが開いていれば、
/// 手前に出して、その会話に替える。
pub fn open_threads(chat: &str, cx: &mut App) -> Result<()> {
    open_threads_in(chat, true, cx)
}

/// [`open_threads`]。`elsewhere` なら、ウィンドウを別のプロセスで開く（開けるとき）。
pub(crate) fn open_threads_in(chat: &str, elsewhere: bool, cx: &mut App) -> Result<()> {
    let session = ai::shared(cx);
    // 開けない会話なら、理由はチャットに出ている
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
        // メインのウィンドウと同じく、OS のタイトルバーは出さず、中の細いバーで代える
        titlebar: Some(TitlebarOptions {
            title: Some(window_title(ai_view::THREADS_TITLE).into()),
            ..gpui_kit::component::TitleBar::title_bar_options()
        }),
        #[cfg(target_os = "linux")]
        window_decorations: Some(WindowDecorations::Client),
        app_id: Some(crate::app_id().into()),
        icon: window_icon(),
        ..crate::window_base()
    };
    let (handle, _) = gpui_kit::open_window(options, cx, |window, cx| {
        cx.new(|cx| AiPane::new(PaneMode::Threads, None, window, cx))
    })?;
    let at = ipc::win_ref(handle, cx);
    session.update(cx, |s, cx| s.set_threads_window(Some(at), cx));
    on_top::opened(handle, on_top::Kind::Chat, None, cx);
    profile_icon::opened(handle, cx);
    Ok(())
}

/// 同梱のフォントを読み込んで、画面全体の書体にする。
fn load_fonts(cx: &mut App) {
    let fonts: Vec<std::borrow::Cow<'static, [u8]>> = vec![
        include_bytes!("../assets/fonts/LINESeedJP-Regular.ttf")
            .as_slice()
            .into(),
        include_bytes!("../assets/fonts/LINESeedJP-Bold.ttf")
            .as_slice()
            .into(),
        // ターミナルのプロンプト（oh-my-posh など）が使う Nerd Font のアイコン
        include_bytes!("../assets/fonts/JetBrainsMonoNerdFontMono-Regular.ttf")
            .as_slice()
            .into(),
    ];
    // 書体の名前は配色の設定（theme.rs）に書いてある
    let _ = cx.text_system().add_fonts(fonts);
}

/// 最初のウィンドウの大きさ。画面の半分を目安に、1280×720 から 1920×1080 の間で決める。
/// 4K の画面なら 1920×1080 になる。画面からはみ出す大きさにはしない。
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

/// ウィンドウのアイコン（X11 で使う。Windows と macOS は [`profiles`] の印を付けるときだけ別に置く。
/// ほかは実行ファイルやバンドルのアイコンを使う）。プロファイルに印があれば、それを重ねたもの。
fn window_icon() -> Option<std::sync::Arc<image::RgbaImage>> {
    static ICON: std::sync::OnceLock<Option<std::sync::Arc<image::RgbaImage>>> =
        std::sync::OnceLock::new();
    ICON.get_or_init(|| {
        let id = profiles::current_id();
        let badged = profiles::read(&profiles::base_dir())
            .ok()
            .and_then(|list| list.into_iter().find(|p| p.id == id))
            .and_then(|profile| profiles::icon_image(&profile, 256));
        if let Some(icon) = badged {
            return Some(std::sync::Arc::new(icon));
        }
        image::load_from_memory_with_format(
            include_bytes!("../assets/icon/icon.png"),
            image::ImageFormat::Png,
        )
        .ok()
        .map(|icon| std::sync::Arc::new(icon.into_rgba8()))
    })
    .clone()
}

#[cfg(test)]
mod tests {
    // `super::*` は gpui の `test` マクロまで持ち込むので、使うものだけを書く
    use super::initial_window_size;
    use gpui_kit::{px, size};

    #[test]
    fn database_moves_to_the_new_place_once() {
        let root = tempfile::tempdir().unwrap();
        let (old, new) = (root.path().join("old"), root.path().join("new"));
        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir_all(&new).unwrap();
        // 前の場所に何もなければ、何もしない
        super::move_database(&old, &new).unwrap();
        assert!(!new.join("data.sqlite3").exists());

        std::fs::write(old.join("data.sqlite3"), b"db").unwrap();
        std::fs::write(old.join("data.sqlite3-wal"), b"wal").unwrap();
        super::move_database(&old, &new).unwrap();
        assert_eq!(std::fs::read(new.join("data.sqlite3")).unwrap(), b"db");
        assert_eq!(std::fs::read(new.join("data.sqlite3-wal")).unwrap(), b"wal");
        assert!(!old.join("data.sqlite3").exists());
        assert!(!old.join("data.sqlite3-wal").exists());

        // 新しい場所にもうあるときは、前の場所のものを上書きしない
        std::fs::write(old.join("data.sqlite3"), b"stale").unwrap();
        super::move_database(&old, &new).unwrap();
        assert_eq!(std::fs::read(new.join("data.sqlite3")).unwrap(), b"db");
        assert!(old.join("data.sqlite3").exists());
        // 同じ場所なら何もしない（macOS と Linux）
        super::move_database(&new, &new).unwrap();
        assert_eq!(std::fs::read(new.join("data.sqlite3")).unwrap(), b"db");
    }

    #[test]
    fn window_size_follows_the_screen() {
        let of = |w: f32, h: f32| {
            let s = initial_window_size(Some(size(px(w), px(h))));
            (f32::from(s.width), f32::from(s.height))
        };
        // 4K
        assert_eq!(of(3840., 2160.), (1920., 1080.));
        // WQHD
        assert_eq!(of(2560., 1440.), (1280., 720.));
        // フル HD
        assert_eq!(of(1920., 1080.), (1280., 720.));
        // 5K 以上でも 1920 まで
        assert_eq!(of(5120., 2880.), (1920., 1080.));
        // 小さい画面でははみ出さない
        let (w, h) = of(1366., 768.);
        assert!(w < 1366. && h < 768.);
        assert_eq!(initial_window_size(None), size(px(1280.), px(720.)));
    }
}
