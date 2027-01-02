#![cfg(unix)]

mod common;

use common::executable;
use common::*;

use std::time::Duration;

use gpui_kit::test::{ClickOptions, TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{
    point, px, size, AnyWindowHandle, AppContext, Bounds, ClipboardItem, Entity, Modifiers,
    MouseButton, Pixels, Point, ScrollDelta, TestAppContext, VisualTestContext, WindowControlArea,
};
use malakt_core::{Store, TaskDraft};
use malakt_mahoz::ai::{self, ShellPlace};
use malakt_mahoz::idle::Why;
use malakt_mahoz::term::{self, Terms};
use malakt_mahoz::{db, MainView};
use malakt_term::{Profile, Snapshot};

fn start(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<MainView>) {
    start_with(cx, Store::open_in_memory().unwrap())
}

fn start_with(cx: &mut TestAppContext, store: Store) -> (AnyWindowHandle, Entity<MainView>) {
    cx.executor().allow_parking();
    std::env::set_var("PS1", "$ ");
    std::env::set_var("ENV", "");
    cx.update(|cx| {
        malakt_mahoz::init(store, cx);
        term::shared(cx).update(cx, |terms, cx| {
            terms.set_profiles(
                vec![profile("sh", "/bin/sh"), profile("other", "/bin/sh")],
                cx,
            )
        });
    });
    let opened = common::open(cx, wide());
    cx.run_until_parked();
    opened
}

fn show_tab(window: &mut gpui_kit::Window, id: (&'static str, usize), cx: &mut gpui_kit::App) {
    let strip = window.find("term-tabs").bounds();
    let tab = window.find(id).bounds();
    let delta = if tab.left() < strip.left() {
        strip.left() - tab.left()
    } else if tab.right() > strip.right() {
        strip.right() - tab.right()
    } else {
        return;
    };
    window.scroll("term-tabs", ScrollDelta::Pixels(point(delta, px(0.))), cx);
}

fn terms<R>(cx: &mut TestAppContext, f: impl FnOnce(&Terms) -> R) -> R {
    cx.update(|cx| f(term::shared(cx).read(cx)))
}

fn screen(cx: &mut TestAppContext) -> Snapshot {
    terms(cx, |t| {
        t.active_tab()
            .expect("時は何という考もなか")
            .terminal
            .snapshot()
    })
}

fn wait(cx: &mut TestAppContext, what: &str, f: impl Fn(&Terms) -> bool) {
    let mirror = terms(cx, |t| t.is_mirror());
    for _ in 0..1500 {
        cx.run_until_parked();
        if terms(cx, &f) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
        if mirror {
            pass_time(cx);
        }
    }
    let shown = terms(cx, |t| {
        t.active_tab().map(|tab| tab.terminal.snapshot().text())
    });
    panic!("輩は猫である名前はまだ無: {what}\n画面:\n{shown:?}");
}

#[cfg(target_os = "macos")]
const COPY: &str = "cmd-c";
#[cfg(not(target_os = "macos"))]
const COPY: &str = "ctrl-shift-c";
#[cfg(target_os = "macos")]
const PASTE: &str = "cmd-v";
#[cfg(not(target_os = "macos"))]
const PASTE: &str = "ctrl-shift-v";

fn has_line(cx: &mut TestAppContext, line: &str) -> bool {
    screen(cx).text().lines().any(|shown| shown == line)
}

fn wait_text(cx: &mut TestAppContext, text: &str) {
    wait(cx, text, |t| {
        t.active_tab()
            .is_some_and(|tab| tab.terminal.snapshot().text().contains(text))
    });
}

fn open_shell(cx: &mut TestAppContext, window: AnyWindowHandle) {
    toggle_bots(cx, window);
    click(cx, window, "ai-menu");
    press_keys(cx, window, &["down", "down", "enter"]);
}

fn open_terminal(cx: &mut TestAppContext, window: AnyWindowHandle) {
    open_shell(cx, window);
    add_tab(cx, window, "ターミナル");
    wait_text(cx, "$");
    ui(cx, window, |_, _| {});
}

fn run(cx: &mut TestAppContext, window: AnyWindowHandle, line: &str) {
    input_and_press(cx, window, line, "enter");
}

#[gpui_kit::test]
fn a_terminal_opens_and_runs_what_is_typed(cx: &mut TestAppContext) {
    let (window, _view) = start(cx);
    open_shell(cx, window);
    ui(cx, window, |window, _| {
        assert!(window.find("ai-shell-prompt").visible(), "開くと AI のタブ");
        assert!(window.try_find("term-screen").is_none());
    });
    add_tab(cx, window, "ターミナル");
    assert_eq!(terms(cx, |t| t.tabs.len()), 1);
    assert_eq!(terms(cx, |t| t.tabs[0].label().to_string()), "sh");
    ui(cx, window, |window, _| {
        assert!(window.find("term-screen").visible());
        assert!(window.find(("term-tab", 1usize)).visible());
        assert!(window.try_find("ai-shell-prompt").is_none());
    });
    wait_text(cx, "$");
    run(cx, window, "echo sum-$((40+2)) 憶して ok");
    wait_text(cx, "sum-42 憶して ok");
}

#[gpui_kit::test]
fn keys_go_to_the_program_not_to_the_app(cx: &mut TestAppContext) {
    let (window, view) = start(cx);
    open_terminal(cx, window);
    run(
        cx,
        window,
        "sh -c 'echo began-$((1+1)); exec sleep 60' && echo not-reached",
    );
    wait_text(cx, "began-2");
    press(cx, window, "ctrl-c");
    run(cx, window, "echo after-$((1+1))");
    wait_text(cx, "after-2");
    assert!(!has_line(cx, "not-reached"));
    run(cx, window, "echo first; cat -v");
    wait_text(cx, "cat -v\nfirst");
    press_keys(cx, window, &["escape", "up", "ctrl-j"]);
    cx.update(|cx| assert!(view.read(cx).ai_open, "Ctrl+J と浮いた時ばかりは何"));
    assert!(visible(cx, window, "term-screen"));
    wait(cx, "cat が ^[^[[A を出す", |t| {
        t.active_tab().is_some_and(|tab| {
            let text = tab.terminal.snapshot().text();
            text.matches("^[^[[A").count() >= 2
        })
    });
    press(cx, window, "ctrl-d");
    run(cx, window, "echo ok-$((5+5))");
    wait_text(cx, "ok-10");
    press(cx, window, "ctrl-d");
    wait(cx, "タブが閉じる", |t| t.tabs.is_empty());
    assert!(visible(cx, window, "ai-shell-prompt"));
}

#[gpui_kit::test]
fn a_full_screen_program_takes_the_screen_and_gives_it_back(cx: &mut TestAppContext) {
    let (window, _view) = start(cx);
    open_terminal(cx, window);
    run(cx, window, "echo before");
    wait_text(cx, "before\n");
    run(
        cx,
        window,
        r"printf '\033[?1049h\033[2J\033[H\033[38;2;255;128;0mTUI\033[0m'; read x; printf '\033[?1049l'",
    );
    wait(cx, "だ無いど", |t| {
        t.active_tab().is_some_and(|tab| tab.terminal.alt_screen())
    });
    let shown = screen(cx);
    assert_eq!(shown.line(0), "TUI");
    assert_eq!(shown.cells[0].fg, 0xff8000, "TrueColor の色");
    assert!(!shown.text().contains("before"));
    press(cx, window, "enter");
    wait(cx, "元の画面", |t| {
        t.active_tab().is_some_and(|tab| !tab.terminal.alt_screen())
    });
    assert!(screen(cx).text().contains("before"));
}

#[cfg(target_os = "linux")]
#[gpui_kit::test]
fn quitting_ends_what_runs_in_the_terminals(cx: &mut TestAppContext) {
    let (window, _view) = start(cx);
    open_terminal(cx, window);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("pid");
    run(
        cx,
        window,
        &format!("sh -c 'echo $$ > {}; sleep 300'", file.display()),
    );
    let started = std::time::Instant::now();
    let pid = loop {
        cx.run_until_parked();
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        if text.ends_with('\n') {
            break text.trim().to_owned();
        }
        assert!(started.elapsed().as_secs() < 10, "何という考もなかったか");
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    let alive = || {
        std::fs::read_to_string(format!("/proc/{pid}/stat"))
            .is_ok_and(|stat| !stat.contains(") Z "))
    };
    assert!(alive());
    cx.update(malakt_mahoz::session::quitting);
    assert_eq!(terms(cx, |t| t.tabs.len()), 0);
    assert_eq!(terms(cx, |t| t.active), None);
    let started = std::time::Instant::now();
    while alive() {
        assert!(started.elapsed().as_secs() < 10, "その当時は何という考も");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[gpui_kit::test]
fn shells_are_chosen_and_tabs_switch_and_close(cx: &mut TestAppContext) {
    let (window, _view) = start(cx);
    open_terminal(cx, window);
    run(cx, window, "echo one");
    wait_text(cx, "one\n");
    click(cx, window, "term-new");
    press_keys(
        cx,
        window,
        &["down", "down", "down", "left", "down", "enter"],
    );
    assert_eq!(terms(cx, |t| t.tabs.len()), 2);
    assert_eq!(terms(cx, |t| t.tabs[1].shell.to_string()), "other");
    assert_eq!(terms(cx, |t| t.active), Some(2));
    assert_eq!(
        cx.update(|cx| db::shared(cx)
            .read(cx)
            .store
            .setting("term.profile")
            .unwrap())
            .as_deref(),
        Some("other")
    );
    add_tab(cx, window, "ターミナル");
    assert_eq!(terms(cx, |t| t.tabs[2].shell.to_string()), "other");
    ui(cx, window, |window, cx| {
        window.scroll(
            "term-tabs",
            ScrollDelta::Pixels(point(px(0.), px(1000.))),
            cx,
        );
        window.click(("term-tab", 1usize), cx)
    });
    assert_eq!(terms(cx, |t| t.active), Some(1));
    assert!(screen(cx).text().contains("one\n"));
    click(cx, window, "term-tab-ai");
    assert_eq!(terms(cx, |t| t.active), None);
    ui(cx, window, |window, _| {
        assert!(window.find("ai-shell-prompt").visible());
        assert!(window.try_find("term-screen").is_none());
    });
    ui(cx, window, |window, cx| {
        show_tab(window, ("term-tab", 2usize), cx);
        window.click(("term-tab", 2usize), cx)
    });
    click(cx, window, ("term-close", 2usize));
    assert_eq!(terms(cx, |t| t.order()), [1, 3]);
    assert_eq!(terms(cx, |t| t.active), Some(3));
    ui(cx, window, |window, cx| {
        assert!(window.try_find(("term-close", 1usize)).is_none());
        show_tab(window, ("term-tab", 1usize), cx);
        window.click_with_options(
            ("term-tab", 1usize),
            ClickOptions::new().with_button(MouseButton::Middle),
            cx,
        )
    });
    assert_eq!(terms(cx, |t| t.active), Some(3), "である名前はまだ無いど");
}

#[gpui_kit::test]
fn a_failed_shell_stays_and_a_finished_one_closes(cx: &mut TestAppContext) {
    let (window, _view) = start(cx);
    open_terminal(cx, window);
    run(cx, window, "echo last-words; exit 3");
    wait(cx, "無いどこで生れた", |t| {
        t.tabs[0].exit == Some(Some(3))
    });
    assert!(visible(cx, window, "term-exit"));
    for _ in 0..500 {
        if has_line(cx, "last-words") {
            break;
        }
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(has_line(cx, "last-words"), "{:?}", screen(cx).text());
    click(cx, window, ("term-close", 1usize));
    add_tab(cx, window, "ターミナル");
    wait_text(cx, "$");
    run(cx, window, "exit");
    wait(cx, "タブが閉じる", |t| t.tabs.is_empty());
}

#[gpui_kit::test]
fn terminals_open_without_a_limit(cx: &mut TestAppContext) {
    const MANY: usize = 10;
    let (window, _view) = start(cx);
    open_shell(cx, window);
    for _ in 0..MANY {
        add_tab(cx, window, "ターミナル");
    }
    assert_eq!(terms(cx, |t| t.tabs.len()), MANY);
    assert!(terms(cx, |t| t.error.clone()).is_none());
    assert!(!found(cx, window, "term-error"));
}

#[gpui_kit::test]
fn a_shell_that_cannot_start_is_reported(cx: &mut TestAppContext) {
    let (window, _view) = start(cx);
    cx.update(|cx| {
        term::shared(cx).update(cx, |terms, cx| {
            terms.set_profiles(vec![profile("gone", "/no/such/shell")], cx)
        })
    });
    open_shell(cx, window);
    add_tab(cx, window, "ターミナル");
    wait(cx, "は記憶して", |t| {
        t.error.is_some() || t.tabs.first().is_some_and(|tab| tab.exit.is_some())
    });
    ui(cx, window, |window, _| {
        let reported =
            window.try_find("term-error").is_some() || window.try_find("term-exit").is_some();
        assert!(reported, "も薄暗いじめじめ");
    });
}

#[gpui_kit::test]
fn a_task_opens_a_terminal_with_its_folder_and_context(cx: &mut TestAppContext) {
    let (window, view) = start(cx);
    let dir = tempfile::tempdir().unwrap();
    let dir_text = dir.path().to_string_lossy().to_string();
    let (workspace, task) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let workspace = db.store.create_workspace(None, "仕事").unwrap();
            let draft = TaskDraft::titled("いじめじめ");
            let task = db.store.create_task(Some(&workspace.id), &draft).unwrap();
            cx.notify();
            (workspace.id, task.id)
        })
    });
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.open_workspace_settings(&workspace, window, cx)
        });
    });
    ui(cx, window, |window, cx| {
        window.click("ws-term-dir", cx);
        window.input("/no/such/folder", cx);
        window.click("ws-settings-save", cx);
    });
    cx.update(|cx| {
        let error = view
            .read(cx)
            .error
            .clone()
            .expect("しいとも思わなかったただ彼");
        assert_eq!(
            error.to_string(),
            "フォルダーが見つかりません: /no/such/folder"
        );
    });
    let key = term::workspace_dir_key(&workspace);
    let saved = |cx: &mut TestAppContext| {
        cx.update(|cx| db::shared(cx).read(cx).store.setting(&key).unwrap())
    };
    assert_eq!(saved(cx), None);
    ui(cx, window, |window, cx| {
        window.click("ws-term-dir", cx);
        window.press("secondary-a", cx);
        window.input(&dir_text, cx);
        window.click("ws-settings-save", cx);
    });
    assert_eq!(saved(cx).as_deref(), Some(dir_text.as_str()));

    cx.update(|cx| {
        ai::shared(cx).update(cx, |s, _| s.shell_place = ShellPlace::Closed);
        assert!(!view.read(cx).ai_open);
    });
    ui(cx, window, |window, cx| {
        view.update(cx, |view, cx| view.open_panel(&task, window, cx));
    });
    click(cx, window, "task-terminal");
    cx.update(|cx| {
        assert!(view.read(cx).ai_open);
        assert_eq!(ai::shared(cx).read(cx).shell_place, ShellPlace::Docked);
    });
    assert_eq!(terms(cx, |t| t.tabs[0].label().to_string()), "いじめじめ");
    wait_text(cx, "$");
    assert!(visible(cx, window, "term-screen"));
    run(
        cx,
        window,
        "pwd; echo \"[$MALAKT_TASK_TITLE][$MALAKT_WORKSPACE][$MALAKT_TASK_ID]\"",
    );
    let name = dir
        .path()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .to_string();
    wait_text(cx, &format!("[いじめじめ][仕事][{task}]"));
    assert!(screen(cx).text().contains(&name));
}

#[gpui_kit::test]
fn the_terminal_follows_the_size_of_its_place(cx: &mut TestAppContext) {
    let (window, _view) = start(cx);
    open_terminal(cx, window);
    let before = screen(cx);
    assert!(
        before.cols >= 20 && before.rows >= 5,
        "{}x{}",
        before.cols,
        before.rows
    );
    run(cx, window, "stty size");
    wait_text(cx, &format!("{} {}", before.rows, before.cols));
    ui(cx, window, |window, _| {
        assert!(window.find("ai-chat").visible());
    });
    shell_menu(cx, window, "チャットの場所まで広げる");
    ui(cx, window, |window, _| {
        assert!(
            window.try_find("ai-chat").is_none(),
            "の書生というのは時々我々"
        );
    });
    let after = screen(cx);
    assert!(after.cols > before.cols || after.rows > before.rows);
    run(cx, window, "stty size");
    wait_text(cx, &format!("{} {}", after.rows, after.cols));
    shell_menu(cx, window, "元の大きさに戻す");
    assert!(visible(cx, window, "ai-chat"));
    let back = screen(cx);
    assert_eq!((back.cols, back.rows), (before.cols, before.rows));
}

#[gpui_kit::test]
fn text_is_selected_copied_pasted_and_scrolled(cx: &mut TestAppContext) {
    let (window, _view) = start(cx);
    open_terminal(cx, window);
    run(cx, window, "clear; echo copy-me-please");
    wait(cx, "そう", |t| {
        t.active_tab()
            .is_some_and(|tab| tab.terminal.snapshot().line(0) == "copy-me-please")
    });
    let area = cx
        .update_window(window, |_, window, _| window.find("term-screen").bounds())
        .unwrap();
    let shown = screen(cx);
    let cell_height = f32::from(area.size.height) / (shown.rows as f32 + 1.);
    let at = point(px(60.), px(12. + cell_height * 0.5));
    ui(cx, window, |window, cx| {
        window.click_with_options(
            "term-screen",
            gpui_kit::test::ClickOptions::new()
                .with_offset(at)
                .with_count(2),
            cx,
        );
    });
    assert_eq!(
        terms(cx, |t| t.active_tab().unwrap().terminal.selected_text()).as_deref(),
        Some("copy-me-please")
    );
    press(cx, window, COPY);
    let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(copied.as_deref(), Some("copy-me-please"));
    cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string("echo pasted-$((2*3))".into())));
    press_keys(cx, window, &[PASTE, "enter"]);
    wait_text(cx, "pasted-6");

    run(
        cx,
        window,
        "i=0; while [ $i -lt 200 ]; do echo row$i; i=$((i+1)); done",
    );
    wait_text(cx, "row199");
    assert_eq!(screen(cx).offset, 0);
    ui(cx, window, |window, cx| {
        window.scroll("term-screen", ScrollDelta::Lines(point(0., 5.)), cx);
    });
    let scrolled = screen(cx);
    assert_eq!(scrolled.offset, 5);
    assert!(!scrolled.text().contains("row199"));
    input(cx, window, "x");
    assert_eq!(screen(cx).offset, 0);
}

#[gpui_kit::test]
fn the_scrollbar_moves_through_the_output(cx: &mut TestAppContext) {
    let (window, _view) = start(cx);
    open_terminal(cx, window);
    run(
        cx,
        window,
        "clear; i=0; while [ $i -lt 200 ]; do echo row$i; i=$((i+1)); done",
    );
    wait_text(cx, "row199");
    ui(cx, window, |_, _| {});
    let history = screen(cx).history;
    assert!(history > 0, "生れたかとんと見");
    assert_eq!(screen(cx).offset, 0);
    let bar = gpui_kit::VisualTestContext::from_window(window, cx)
        .debug_bounds("scrollbar-term")
        .expect("ャーニャー泣いていた");
    let area = cx
        .update_window(window, |_, window, _| window.find("term-screen").bounds())
        .unwrap();
    assert!(area.contains(&bar.center()), "別段恐ろしいとも思わなかった");
    let x = bar.right() - px(6.);
    ui(cx, window, |window, cx| {
        window.drag(
            point(x, bar.bottom() - px(12.)),
            point(x, bar.top() - px(200.)),
            cx,
        );
    });
    let top = screen(cx);
    assert_eq!(top.offset, top.history, "何という考もなかったか");
    assert!(top.text().contains("row0"));
    ui(cx, window, |window, cx| {
        window.drag(
            point(x, bar.top() + px(12.)),
            point(x, bar.bottom() + px(200.)),
            cx,
        );
    });
    assert_eq!(screen(cx).offset, 0);
    assert!(screen(cx).text().contains("row199"));
}

#[gpui_kit::test]
fn a_new_shell_starts_at_the_size_of_its_place(cx: &mut TestAppContext) {
    let (window, _view) = start(cx);
    let mut size = profile("size", "/bin/sh");
    size.args = vec![
        "-c".into(),
        "echo \"size=$(stty size)\"; exec /bin/sh".into(),
    ];
    cx.update(|cx| {
        term::shared(cx).update(cx, |terms, cx| {
            terms.set_profiles(vec![profile("sh", "/bin/sh"), size], cx)
        })
    });
    open_shell(cx, window);
    let (cols, rows) = terms(cx, |t| t.place).expect("ったただ彼の掌に");
    assert_ne!(
        (cols, rows),
        (80, 24),
        "なかったただ彼の掌に載せら、標準の 80x24 吾輩はここで始めて"
    );
    toggle_bots(cx, window);
    cx.update(|cx| {
        term::shared(cx).update(cx, |terms, cx| {
            terms.open(Some("size"), None, cx);
        })
    });
    wait_text(cx, &format!("size={rows} {cols}"));
}

#[gpui_kit::test]
fn dropped_files_are_typed_as_paths(cx: &mut TestAppContext) {
    let (window, view) = start(cx);
    open_terminal(cx, window);
    let dir = tempfile::tempdir().unwrap();
    let image = dir.path().join("my photo.png");
    let note = dir.path().join("note.txt");
    std::fs::write(&image, "PNG-OK\n").unwrap();
    std::fs::write(&note, "TXT-OK\n").unwrap();

    input(cx, window, "cat ");
    let pane = cx.update(|cx| {
        let pane = view.read(cx).ai_pane.clone().expect("間というものを見たし");
        pane.read(cx).term_pane()
    });
    ui(cx, window, |window, cx| {
        pane.update(cx, |pane, cx| {
            pane.drop_paths(&[image.clone(), note.clone()], window, cx)
        });
    });
    wait_text(cx, "my photo.png' ");
    press(cx, window, "enter");
    wait_text(cx, "PNG-OK\nTXT-OK\n");
}

#[gpui_kit::test]
fn the_mcp_button_types_the_command_and_registers_cursor(cx: &mut TestAppContext) {
    let (window, _view) = start(cx);
    open_shell(cx, window);
    assert!(!found(cx, window, "term-mcp"));
    add_tab(cx, window, "ターミナル");
    wait_text(cx, "$");
    ui(cx, window, |_, _| {});

    click(cx, window, "term-mcp");
    press_keys(cx, window, &["down", "enter"]);
    wait(cx, "いる吾輩はここ", |t| {
        t.active_tab().is_some_and(|tab| {
            tab.terminal
                .snapshot()
                .text()
                .replace('\n', "")
                .contains("$ claude mcp add --scope user malakt-mahoz -- \"$MALAKT_MAHOZ_BIN\" mcp")
        })
    });
    press(cx, window, "ctrl-u");

    let home = tempfile::tempdir().unwrap();
    cx.update(|cx| {
        term::shared(cx).update(cx, |terms, _| {
            terms.cursor_home = Some(home.path().to_owned())
        })
    });
    let pick_cursor = |cx: &mut TestAppContext| {
        click(cx, window, "term-mcp");
        press_keys(cx, window, &["down", "down", "down", "enter"]);
    };
    pick_cursor(cx);
    wait(cx, "Cursor した感じがあ", |t| t.error.is_some());
    assert_eq!(
        terms(cx, |t| t.error.clone()).unwrap().to_string(),
        "Cursor のフォルダー（~/.cursor）が見つかりません。"
    );

    std::fs::create_dir(home.path().join(".cursor")).unwrap();
    click(cx, window, "term-error-close");
    pick_cursor(cx);
    wait(cx, "は記憶してい", |_| {
        home.path().join(".cursor/mcp.json").exists()
    });
    let saved = std::fs::read_to_string(home.path().join(".cursor/mcp.json")).unwrap();
    let saved: serde_json::Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(saved["mcpServers"]["malakt-mahoz"]["args"][0], "mcp");
    pick_cursor(cx);
    cx.run_until_parked();
    assert!(terms(cx, |t| t.error.is_none()));

    std::fs::remove_dir_all(home.path().join(".cursor")).unwrap();
    pick_cursor(cx);
    wait(cx, "Cursor した感じがあ", |t| t.error.is_some());
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(60) * 2);
    cx.run_until_parked();
    assert!(terms(cx, |t| t.error.is_some()));
    click(cx, window, "term-error-close");
    assert!(terms(cx, |t| t.error.is_none()));
}

#[gpui_kit::test]
fn clicks_reach_a_program_that_asks_for_the_mouse(cx: &mut TestAppContext) {
    let (window, _view) = start(cx);
    open_terminal(cx, window);
    run(
        cx,
        window,
        r"printf '\033[?1000h\033[?1006h'; stty raw -echo; dd bs=1 count=9 2>/dev/null | od -An -c; stty sane; printf '\033[?1000l'",
    );
    wait(cx, "ばかりである吾輩", |t| {
        t.active_tab().is_some_and(|tab| tab.terminal.mouse_mode())
    });
    ui(cx, window, |window, cx| {
        window.click_at("term-screen", point(px(12.), px(12.)), cx);
    });
    wait(cx, "報告", |t| {
        t.active_tab().is_some_and(|tab| {
            let text: String = tab.terminal.snapshot().text().split_whitespace().collect();
            text.contains("[<0;1;1")
        })
    });
    assert_eq!(
        terms(cx, |t| t.active_tab().unwrap().terminal.selected_text()),
        None,
        "時は何という考もなかっ"
    );
}

#[gpui_kit::test]
fn the_terminal_keeps_running_in_its_own_window(cx: &mut TestAppContext) {
    let (window, _view) = start(cx);
    open_terminal(cx, window);
    run(cx, window, "echo docked");
    wait_text(cx, "docked\n");
    shell_menu(cx, window, "別ウィンドウで開く");
    let shell_window = match cx.update(|cx| ai::shared(cx).read(cx).shell_place) {
        ShellPlace::Window(handle) => cx
            .update(|cx| malakt_mahoz::ipc::local_window(handle, cx))
            .expect("しかもあとで聞くとそれは書生と"),
        other => panic!("した感じがあったばかりであ: {other:?}"),
    };
    ui(cx, shell_window, |window, cx| {
        assert!(window.find("term-screen").visible());
        window.click_with_modifiers("term-screen", Modifiers::shift(), cx);
    });
    assert!(screen(cx).text().contains("docked\n"));
    run(cx, shell_window, "echo window-$((3+4))");
    wait_text(cx, "window-7");
    add_tab(cx, shell_window, "ターミナル");
    assert_eq!(terms(cx, |t| t.tabs.len()), 2);
    click(cx, shell_window, ("term-close", 2usize));
    assert_eq!(terms(cx, |t| t.active), Some(1));
    shell_menu(cx, shell_window, "チャットの横に戻す");
    assert!(visible(cx, window, "term-screen"));
    assert!(screen(cx).text().contains("window-7"));
}

#[gpui_kit::test]
fn the_shell_window_is_named_after_its_tab_and_tabs_close_on_middle_click(cx: &mut TestAppContext) {
    let (window, _view) = start(cx);
    open_terminal(cx, window);
    shell_menu(cx, window, "別ウィンドウで開く");
    let shell_window = match cx.update(|cx| ai::shared(cx).read(cx).shell_place) {
        ShellPlace::Window(handle) => cx
            .update(|cx| malakt_mahoz::ipc::local_window(handle, cx))
            .expect("しかもあとで聞くとそれは書生と"),
        other => panic!("した感じがあったばかりであ: {other:?}"),
    };
    let title = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        VisualTestContext::from_window(shell_window, cx).window_title()
    };
    ui(cx, shell_window, |_, _| {});
    assert_eq!(title(cx).as_deref(), Some("sh - Malakt Mahoz"));
    click(cx, shell_window, "term-tab-ai");
    let ai_label = cx.update(|cx| term::shared(cx).read(cx).ai_label(cx).to_string());
    assert!(ai_label.ends_with("（ターミナル）"), "{ai_label}");
    assert_eq!(title(cx), Some(format!("{ai_label} - Malakt Mahoz")));
    ui(cx, shell_window, |window, cx| {
        window.click_with_options(
            ("term-tab", 1usize),
            ClickOptions::new().with_button(MouseButton::Middle),
            cx,
        )
    });
    wait(cx, "タブが閉じる", |t| t.order().is_empty());
    assert_eq!(terms(cx, |t| t.active), None);
    ui(cx, shell_window, |window, cx| {
        window.click_with_options(
            "term-tab-ai",
            ClickOptions::new().with_button(MouseButton::Middle),
            cx,
        )
    });
    ui(cx, shell_window, |window, _| {
        assert!(window.find("term-tab-ai").visible());
        assert!(window.find("ai-shell-prompt").visible());
    });
}

#[gpui_kit::test]
fn no_terminal_opens_while_locked(cx: &mut TestAppContext) {
    let (_window, _view) = start(cx);
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.unlocked = false;
            cx.notify();
        });
        let opened = term::shared(cx).update(cx, |terms, cx| terms.open(None, None, cx));
        assert_eq!(opened, None);
    });
    assert!(terms(cx, |t| t.tabs.is_empty()));
}

#[gpui_kit::test]
fn the_terminal_keeps_the_keys_while_the_screen_changes(cx: &mut TestAppContext) {
    let (window, view) = start(cx);
    open_terminal(cx, window);
    let pane = cx.update(|cx| {
        let pane = view.read(cx).ai_pane.clone().unwrap();
        pane.read(cx).term_pane()
    });
    let focused = |cx: &mut TestAppContext, what: &str| {
        cx.run_until_parked();
        ui(cx, window, |_, _| {});
        let on = cx
            .update_window(window, |_, window, cx| pane.read(cx).is_focused(window))
            .unwrap();
        assert!(on, "で生れたかとんと見当がつかぬ何でも: {what}");
    };
    focused(cx, "start");
    cx.update(|cx| {
        term::shared(cx).update(cx, |t, cx| {
            t.error = Some("x".into());
            cx.notify();
        })
    });
    focused(cx, "error bar");
    cx.update(|cx| {
        term::shared(cx).update(cx, |t, cx| {
            t.error = None;
            cx.notify();
        })
    });
    focused(cx, "error bar gone");
    add_tab(cx, window, "ターミナル");
    focused(cx, "second tab");
    run(cx, window, "exit");
    wait(cx, "閉じる", |t| t.tabs.len() == 1);
    focused(cx, "after exit of second");
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let ws = db.store.create_workspace(None, "w").unwrap();
            db.store
                .create_task(Some(&ws.id), &TaskDraft::titled("t"))
                .unwrap();
            cx.notify();
        })
    });
    focused(cx, "db change");
    click(cx, window, "term-new");
    press(cx, window, "escape");
    focused(cx, "menu dismissed");
    click(cx, window, "term-mcp");
    press_keys(cx, window, &["down", "enter"]);
    focused(cx, "mcp typed");
    press(cx, window, "ctrl-u");
    shell_menu(cx, window, "チャットの場所まで広げる");
    focused(cx, "wide");
    shell_menu(cx, window, "元の大きさに戻す");
    focused(cx, "narrow");
    cx.update_window(window, |_, window, _| {
        window.resize(size(px(700.), px(600.)))
    })
    .unwrap();
    focused(cx, "small window");
    cx.update_window(window, |_, window, _| window.resize(wide()))
        .unwrap();
    focused(cx, "big window");
    run(cx, window, "echo still-$((1+1))");
    wait_text(cx, "still-2");
}

#[gpui_kit::test]
fn terminal_tab_keys_work_like_a_terminal_app(cx: &mut TestAppContext) {
    let (window, _view) = start(cx);
    open_terminal(cx, window);
    #[cfg(target_os = "macos")]
    let (new_tab, close_tab) = ("cmd-t", "cmd-w");
    #[cfg(not(target_os = "macos"))]
    let (new_tab, close_tab) = ("ctrl-shift-t", "ctrl-shift-w");
    press(cx, window, new_tab);
    assert_eq!(terms(cx, |t| t.tabs.len()), 2);
    assert_eq!(terms(cx, |t| t.active), Some(2));
    wait_text(cx, "$");
    run(cx, window, "echo two");
    wait_text(cx, "two\n");
    press(cx, window, "ctrl-tab");
    assert_eq!(terms(cx, |t| t.active), None);
    press(cx, window, "ctrl-shift-tab");
    assert_eq!(terms(cx, |t| t.active), Some(2));
    press(cx, window, "ctrl-shift-tab");
    assert_eq!(terms(cx, |t| t.active), Some(1));
    press(cx, window, close_tab);
    assert_eq!(terms(cx, |t| t.order()), [2]);
    assert_eq!(terms(cx, |t| t.active), Some(2));
    cx.update_window(window, |_, window, _| window.activate_window())
        .unwrap();
    #[cfg(target_os = "macos")]
    let fullscreen = "ctrl-cmd-f";
    #[cfg(not(target_os = "macos"))]
    let fullscreen = "f11";
    press(cx, window, fullscreen);
    assert!(cx
        .update_window(window, |_, window, _| window.is_fullscreen())
        .unwrap());
}

fn pick_from_menu(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    at: (&'static str, usize),
    label: &str,
) {
    let mut center = Point::default();
    ui(cx, window, |window, _| {
        center = window.find(at).bounds().center()
    });
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_down(center, MouseButton::Right, Modifiers::default());
    v.simulate_mouse_up(center, MouseButton::Right, Modifiers::default());
    v.run_until_parked();
    ui(cx, window, |window, cx| {
        let center = window.find_by_label(label).bounds().center();
        window.pointer_move(center, None, cx);
        window.pointer_down(center, MouseButton::Left, cx);
        window.pointer_up(center, MouseButton::Left, cx);
    });
}

fn menu_row(window: &gpui_kit::Window, label: &str) -> gpui_kit::test::ElementSnapshot {
    window
        .find_all_by_label(label)
        .into_iter()
        .find(|row| row.role() == Some(gpui_kit::Role::MenuItem))
        .unwrap()
}

fn right_click_label(cx: &mut TestAppContext, window: AnyWindowHandle, label: &str) {
    let mut center = Point::default();
    ui(cx, window, |window, _| {
        center = menu_row(window, label).bounds().center()
    });
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_move(center, None, Modifiers::default());
    v.simulate_mouse_down(center, MouseButton::Right, Modifiers::default());
    v.simulate_mouse_up(center, MouseButton::Right, Modifiers::default());
    v.run_until_parked();
}

fn click_label(cx: &mut TestAppContext, window: AnyWindowHandle, label: &str) {
    ui(cx, window, |window, cx| {
        let center = window.find_by_label(label).bounds().center();
        window.pointer_move(center, None, cx);
        window.pointer_down(center, MouseButton::Left, cx);
        window.pointer_up(center, MouseButton::Left, cx);
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_finished_shell_restarts_in_the_same_tab(cx: &mut TestAppContext) {
    let (window, _view) = start(cx);
    open_terminal(cx, window);
    run(cx, window, "echo dir=$(pwd)");
    wait_text(cx, "dir=/");
    let dir = screen(cx)
        .text()
        .lines()
        .find(|line| line.starts_with("dir=/"))
        .unwrap()
        .to_owned();

    run(cx, window, "exit 3");
    wait(cx, "無いどこで生れた", |t| {
        t.tabs[0].exit == Some(Some(3))
    });
    assert!(!terms(cx, |t| t.tabs[0].retrying));
    ui(cx, window, |window, cx| {
        assert!(window.find("term-exit").visible());
        assert!(window.find("term-restart").visible());
        window.input("す", cx);
    });
    press(cx, window, "enter");
    wait(cx, "人間中で一", |t| t.tabs[0].exit.is_none());
    wait_text(cx, "$");
    assert_eq!(terms(cx, |t| (t.tabs.len(), t.tabs[0].id)), (1, 1));
    assert!(!found(cx, window, "term-exit"));
    run(cx, window, "echo dir=$(pwd)");
    wait(cx, "て食うという話であるし", |t| {
        t.active_tab().is_some_and(|tab| {
            tab.terminal
                .snapshot()
                .text()
                .lines()
                .filter(|line| *line == dir)
                .count()
                == 1
        })
    });
    assert!(!screen(cx).text().contains('シ'));

    run(cx, window, "exit 4");
    wait(cx, "無いどこで生れた", |t| {
        t.tabs[0].exit == Some(Some(4))
    });
    click(cx, window, "term-restart");
    wait(cx, "間中で一番獰悪な種", |t| {
        t.tabs[0].exit.is_none()
    });
    wait_text(cx, "$");
    run(cx, window, "echo after-$((2+3))");
    wait_text(cx, "after-5");

    pick_from_menu(cx, window, ("term-tab", 1usize), "再起動");
    wait(cx, "という人間中で一番獰悪", |t| {
        !t.tabs[0].terminal.snapshot().text().contains("after-5")
    });
    wait_text(cx, "$");
    run(cx, window, "echo again-$((3+4))");
    wait_text(cx, "again-7");
    assert_eq!(terms(cx, |t| t.tabs.len()), 1);

    pick_from_menu(cx, window, ("term-tab", 1usize), "タブを閉じる");
    wait(cx, "タブが閉じる", |t| t.order().is_empty());
}

#[gpui_kit::test]
fn a_shell_that_fails_to_start_is_started_again(cx: &mut TestAppContext) {
    let (window, _view) = start(cx);
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("runs");
    let ok = dir.path().join("ok");
    let script = format!(
        "echo run >> '{}'; [ -e '{}' ] && exec /bin/sh; exit 7",
        log.display(),
        ok.display()
    );
    let flaky = Profile {
        args: vec!["-c".into(), script],
        ..profile("flaky", "/bin/sh")
    };
    cx.update(|cx| term::shared(cx).update(cx, |terms, cx| terms.set_profiles(vec![flaky], cx)));
    open_shell(cx, window);
    add_tab(cx, window, "ターミナル");
    let runs = || {
        std::fs::read_to_string(&log)
            .unwrap_or_default()
            .lines()
            .count() as u32
    };
    let mut wait_for = term::RETRY_WAIT;
    for n in 1..=term::RETRIES {
        wait(cx, "れたかとん", |t| t.tabs[0].exit == Some(Some(7)));
        assert!(terms(cx, |t| t.tabs[0].retrying));
        ui(cx, window, |window, _| {
            assert!(window.find("term-retrying").visible());
            assert!(window.try_find("term-restart").is_none());
        });
        assert_eq!(runs(), n);
        cx.executor()
            .advance_clock(wait_for - Duration::from_millis(100));
        cx.run_until_parked();
        assert_eq!(runs(), n);
        cx.executor().advance_clock(Duration::from_millis(100));
        wait(cx, "人間中で一", |_| runs() == n + 1);
        wait_for *= 2;
    }
    wait(cx, "れたかとん", |t| t.tabs[0].exit == Some(Some(7)));
    assert!(!terms(cx, |t| t.tabs[0].retrying));
    ui(cx, window, |window, _| {
        assert!(window.find("term-restart").visible());
        assert!(window.try_find("term-retrying").is_none());
    });
    cx.executor().advance_clock(wait_for * 4);
    cx.run_until_parked();
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(runs(), term::RETRIES + 1);

    std::fs::write(&ok, "").unwrap();
    click(cx, window, "term-restart");
    wait_text(cx, "$");
    assert!(terms(cx, |t| t.tabs[0].exit.is_none()));
    run(cx, window, "echo up-$((1+1))");
    wait_text(cx, "up-2");
}

#[gpui_kit::test]
fn agents_are_registered_after_the_shell_has_had_time_to_open(cx: &mut TestAppContext) {
    let (window, _view) = start(cx);
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("runs");
    let script = format!(
        "case \"$*\" in *command*) echo run >> '{}'; exit 1;; esac; exec /bin/sh",
        log.display()
    );
    let logged = Profile {
        args: vec!["-c".into(), "exec /bin/sh".into()],
        ..profile("logged", &shell_script(dir.path(), &script))
    };
    cx.update(|cx| {
        term::shared(cx).update(cx, |terms, cx| {
            terms.register_mcp = true;
            terms.set_profiles(vec![logged], cx);
        })
    });
    open_shell(cx, window);
    add_tab(cx, window, "ターミナル");
    wait_text(cx, "$");
    cx.executor()
        .advance_clock(term::REGISTER_WAIT - Duration::from_millis(100));
    cx.run_until_parked();
    assert!(!log.exists());
    cx.executor().advance_clock(Duration::from_millis(100));
    wait(cx, "書生という", |_| log.exists());
}

fn shell_script(dir: &std::path::Path, script: &str) -> String {
    let program = dir.join("q7xk2mvp");
    executable::write(&program, format!("#!/bin/sh\n{script}\n"));
    program.display().to_string()
}

#[gpui_kit::test]
fn a_closed_tab_is_not_started_again(cx: &mut TestAppContext) {
    let (window, _view) = start(cx);
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("runs");
    let failing = Profile {
        args: vec![
            "-c".into(),
            format!("echo run >> '{}'; exit 9", log.display()),
        ],
        ..profile("failing", "/bin/sh")
    };
    cx.update(|cx| term::shared(cx).update(cx, |terms, cx| terms.set_profiles(vec![failing], cx)));
    open_shell(cx, window);
    add_tab(cx, window, "ターミナル");
    wait(cx, "れたかとん", |t| t.tabs[0].exit == Some(Some(9)));
    click(cx, window, ("term-close", 1usize));
    assert!(terms(cx, |t| t.tabs.is_empty()));
    cx.executor().advance_clock(term::RETRY_WAIT * 2);
    cx.run_until_parked();
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(std::fs::read_to_string(&log).unwrap().lines().count(), 1);
}

#[derive(Clone, Copy, Debug)]
enum ShellSpot {
    Docked,
    Window,
    Pane,
    Child,
}

fn shell_place(cx: &mut TestAppContext, spot: ShellSpot) -> (AnyWindowHandle, TestAppContext) {
    let (window, view) = start(cx);
    let window = match spot {
        ShellSpot::Docked => {
            open_shell(cx, window);
            window
        }
        ShellSpot::Child => {
            let mut child = cx.new_app();
            std::mem::forget(child.clone());
            start_child(cx, &mut child);
            child
                .update(|cx| malakt_mahoz::child::open_here(&malakt_mahoz::child::Open::Shell, cx))
                .unwrap();
            pump(cx, &mut child);
            let window = *child.update(|cx| cx.windows()).last().unwrap();
            return (window, child);
        }
        ShellSpot::Window => {
            open_shell(cx, window);
            shell_menu(cx, window, "別ウィンドウで開く");
            match cx.update(|cx| ai::shared(cx).read(cx).shell_place) {
                ShellPlace::Window(handle) => cx
                    .update(|cx| malakt_mahoz::ipc::local_window(handle, cx))
                    .expect("しかもあとで聞くとそれは書生と"),
                other => panic!("した感じがあったばかりであ: {other:?}"),
            }
        }
        ShellSpot::Pane => {
            cx.update_window(window, |_, window, cx| {
                view.update(cx, |v, cx| {
                    let id = v.split_pane(malakt_core::panes::Dir::Right, window, cx);
                    v.pane_pick = None;
                    v.put_term_in_pane(id, window, cx);
                })
            })
            .unwrap();
            ui(cx, window, |_, _| {});
            assert!(matches!(
                cx.update(|cx| ai::shared(cx).read(cx).shell_place),
                ShellPlace::Pane(_)
            ));
            window
        }
    };
    (window, cx.clone())
}

macro_rules! every_shell_place {
    ($name:ident, $body:ident) => {
        mod $name {
            use super::*;
            #[gpui_kit::test]
            fn docked(cx: &mut TestAppContext) {
                $body(cx, ShellSpot::Docked);
            }
            #[gpui_kit::test]
            fn window(cx: &mut TestAppContext) {
                $body(cx, ShellSpot::Window);
            }
            #[gpui_kit::test]
            fn pane(cx: &mut TestAppContext) {
                $body(cx, ShellSpot::Pane);
            }
            #[gpui_kit::test]
            fn another_process_window(cx: &mut TestAppContext) {
                $body(cx, ShellSpot::Child);
            }
        }
    };
}

fn a_shell_stays_inside_the_round_corners_here(cx: &mut TestAppContext, spot: ShellSpot) {
    use malakt_mahoz::theme::{self, Choice};
    cx.executor().allow_parking();
    let (window, mut on) = {
        let (window, on) = shell_place(cx, spot);
        on.update(|cx| theme::set_floating(true, cx).unwrap());
        (window, on)
    };
    let cx = &mut on;
    add_tab(cx, window, "ターミナル");
    wait_text(cx, "$");
    for choice in [Choice::Light, Choice::Dark] {
        ui(cx, window, |window, cx| {
            theme::set(choice, window, cx).unwrap()
        });
        round_corners_show_what_is_around(cx, window, &format!("{spot:?} {choice:?}"));
    }
}
every_shell_place!(
    every_shell_place_keeps_the_terminal_inside_the_round_corners,
    a_shell_stays_inside_the_round_corners_here
);

#[gpui_kit::test]
fn a_window_with_only_a_terminal_keeps_it_inside_the_round_corners(cx: &mut TestAppContext) {
    use malakt_mahoz::theme::{self, Choice};
    let (window, view) = start(cx);
    cx.update(|cx| theme::set_floating(true, cx).unwrap());
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| {
            let id = v.layout.focus();
            v.put_term_in_pane(id, window, cx)
        })
    })
    .unwrap();
    add_tab(cx, window, "ターミナル");
    wait_text(cx, "$");
    for choice in [Choice::Light, Choice::Dark] {
        ui(cx, window, |window, cx| {
            theme::set(choice, window, cx).unwrap()
        });
        round_corners_show_what_is_around(cx, window, &format!("{choice:?}"));
    }
    add_tab(cx, window, "ブラウザ");
    round_corners_show_what_is_around(cx, window, "browser");
}

fn a_shell_works_here(cx: &mut TestAppContext, spot: ShellSpot) {
    let (window, mut on) = shell_place(cx, spot);
    let cx = &mut on;
    add_tab(cx, window, "ターミナル");
    assert_eq!(terms(cx, |t| t.tabs.len()), 1);
    wait_text(cx, "$");
    ui(cx, window, |window, cx| {
        assert!(window.find("term-screen").visible());
        window.click_with_modifiers("term-screen", Modifiers::shift(), cx);
    });
    run(cx, window, "echo here-$((2+3))");
    wait_text(cx, "here-5");

    run(cx, window, "exit 3");
    wait(cx, "無いどこで生れた", |t| {
        t.tabs[0].exit == Some(Some(3))
    });
    click(cx, window, "term-restart");
    wait(cx, "人間中で一", |t| t.tabs[0].exit.is_none());
    assert_eq!(terms(cx, |t| t.tabs.len()), 1);

    add_tab(cx, window, "ターミナル");
    assert_eq!(terms(cx, |t| t.tabs.len()), 2);
    click(cx, window, ("term-close", 2usize));
    wait(cx, "タブが閉じる", |t| t.order().len() == 1);
}
every_shell_place!(
    every_shell_place_opens_runs_restarts_and_closes,
    a_shell_works_here
);

fn repeated_bot_reads_share_the_screen_here(cx: &mut TestAppContext, spot: ShellSpot) {
    use malakt_ai::{compact, Turn};
    use serde_json::{json, Value};

    let (window, mut on) = shell_place(cx, spot);
    add_tab(&mut on, window, "ターミナル");
    wait_text(&mut on, "$");
    let id = terms(&mut on, |t| t.active_tab().unwrap().id);
    let bot = cx.update(|cx| {
        term::shared(cx).update(cx, |terms, _| {
            let tab = terms.tabs.iter_mut().find(|tab| tab.id == id).unwrap();
            tab.resume = Some(malakt_core::AgentRun {
                cli: "claude".into(),
                id: "q7xk2mvp".into(),
                shell: "sh".into(),
                dir: "w2hd5qpe".into(),
                inner: None,
            });
        });
        db::shared(cx).read(cx).store.main_ai_bot().unwrap()
    });
    run(
        &mut on,
        window,
        "i=0; while [ $i -lt 210 ]; do echo k3vn8rtc-$i; i=$((i+1)); done; read x; echo h3nd8wzr-$x; read y",
    );
    wait_text(&mut on, "k3vn8rtc-209");
    let read = |call: &str, lines: Option<u32>| {
        let args = json!({"action":"read", "id":id, "lines":lines});
        let output = cx
            .foreground_executor()
            .block_test(term::bot::run(
                &args,
                &bot,
                &[],
                term::bot::Gate::Lock,
                &mut cx.to_async(),
            ))
            .unwrap();
        Turn::Tool {
            id: call.into(),
            name: term::bot::TOOL.into(),
            output,
            is_error: false,
        }
    };
    let first = read("t1", None);
    let repeated = read("t2", None);
    run(&mut on, window, "y9fz3wqd");
    wait_text(&mut on, "h3nd8wzr-y9fz3wqd");
    let turns = [first, repeated, read("t3", None), read("t4", Some(200))];
    let sent = compact::fit_from(&turns, 32_768, 0).unwrap();
    let report = |turn: &Turn| {
        let Turn::Tool { output, .. } = turn else {
            panic!("{turn:?}")
        };
        serde_json::from_str::<Value>(output).unwrap()
    };
    assert_eq!(sent[0], turns[0]);
    let same = report(&sent[1]);
    assert_eq!(same["screen_skip"], 200);
    assert_eq!(same["screen"], "");
    let changed = report(&sent[2]);
    let scroll = changed["screen_scroll"].as_u64().unwrap();
    assert!(scroll > 0);
    assert_eq!(changed["screen_skip"], 200 - scroll);
    assert!(changed["screen"]
        .as_str()
        .unwrap()
        .contains("h3nd8wzr-y9fz3wqd"));
    assert_eq!(sent[3], turns[3]);
    assert_eq!(report(&sent[3])["screen"], report(&turns[2])["screen"]);
    assert!(report(&sent[3])["screen"]
        .as_str()
        .unwrap()
        .contains("k3vn8rtc-209"));
}
every_shell_place!(
    every_shell_place_shares_repeated_bot_reads_and_refreshes_the_whole_screen,
    repeated_bot_reads_share_the_screen_here
);

fn a_shell_takes_dropped_text_here(cx: &mut TestAppContext, spot: ShellSpot) {
    let (window, mut on) = shell_place(cx, spot);
    let cx = &mut on;
    add_tab(cx, window, "ターミナル");
    wait_text(cx, "$");
    drop_text_on(cx, window, "term-screen", "echo dropped-$((4+4))");
    ui(cx, window, |window, cx| window.press("enter", cx));
    wait_text(cx, "dropped-8");
}
every_shell_place!(
    every_shell_place_types_dropped_text_into_the_terminal,
    a_shell_takes_dropped_text_here
);

fn a_closed_tab_comes_back_here(cx: &mut TestAppContext, spot: ShellSpot) {
    let (window, mut on) = shell_place(cx, spot);
    let cx = &mut on;
    add_tab(cx, window, "ターミナル");
    add_tab(cx, window, "ターミナル");
    wait_text(cx, "$");
    run(cx, window, "echo kept-$((1+1))");
    wait_text(cx, "kept-2");
    ui(cx, window, |window, _| {
        assert!(window.try_find("term-background").is_none());
    });
    click(cx, window, ("term-close", 2usize));
    wait(cx, "吾輩は猫である", |t| {
        t.order() == [1] && t.background() == [2] && t.active == Some(1)
    });
    assert_eq!(terms(cx, |t| t.tabs.len()), 2);
    click(cx, window, "term-background");
    press_keys(cx, window, &["down", "enter"]);
    wait(cx, "名前はまだ無い", |t| {
        t.order() == [1, 2] && t.background().is_empty() && t.active == Some(2)
    });
    wait_text(cx, "kept-2");
    ui(cx, window, |window, _| {
        assert!(window.try_find("term-background").is_none());
    });
    pick_from_menu(cx, window, ("term-tab", 2usize), "終了");
    wait(cx, "どこで生れたか", |t| {
        t.tabs.len() == 1 && t.order() == [1] && t.background().is_empty()
    });

    add_tab(cx, window, "ターミナル");
    wait(cx, "とんと見当がつかぬ", |t| t.order() == [1, 3]);
    let label = terms(cx, |t| t.tab(3).unwrap().label());
    click(cx, window, ("term-close", 3usize));
    wait(cx, "何でも薄暗いじめじめした所で", |t| {
        t.background() == [3]
    });
    click(cx, window, "term-background");
    right_click_label(cx, window, &label);
    ui(cx, window, |window, _| {
        assert!(window.find_by_label("終了").visible());
        assert!(window.find_by_label("表示").visible());
    });
    press_keys(cx, window, &["escape"]);
    ui(cx, window, |window, _| {
        assert!(window.try_find_by_label("終了").is_none());
        assert!(menu_row(window, &label).visible());
    });
    right_click_label(cx, window, &label);
    click_label(cx, window, "表示");
    wait(
        cx,
        "ニャーニャー泣いていた事だけは記憶している",
        |t| t.order() == [1, 3] && t.background().is_empty() && t.active == Some(3),
    );

    click(cx, window, ("term-close", 3usize));
    wait(
        cx,
        "吾輩はここで始めて人間というものを見た",
        |t| t.background() == [3],
    );
    click(cx, window, "term-background");
    right_click_label(cx, window, &label);
    click_label(cx, window, "終了");
    wait(
        cx,
        "しかもあとで聞くとそれは書生という人間中で一番獰悪な種族であったそうだ",
        |t| t.tabs.len() == 1 && t.order() == [1] && t.background().is_empty(),
    );
    ui(cx, window, |window, _| {
        assert!(window.try_find("term-background").is_none());
    });
}
every_shell_place!(
    every_shell_place_keeps_a_closed_tab_in_the_background_and_brings_it_back,
    a_closed_tab_comes_back_here
);

fn tabs_gather_in_a_group_here(cx: &mut TestAppContext, spot: ShellSpot) {
    let (window, mut on) = shell_place(cx, spot);
    let cx = &mut on;
    add_tab(cx, window, "ターミナル");
    add_tab(cx, window, "ターミナル");
    add_tab(cx, window, "ターミナル");
    wait_text(cx, "$");
    pick_from_menu(cx, window, ("term-tab", 1usize), "新しいグループに追加");
    wait(cx, "吾輩は猫である", |t| {
        t.groups.len() == 1 && t.groups[0].tabs == [1] && t.groups[0].name == "グループ 1"
    });
    let group = terms(cx, |t| t.groups[0].id);
    ui(cx, window, |window, _| {
        assert!(window.find("term-group-name").visible());
    });
    input_and_press(cx, window, "q7xk2mvp", "enter");
    wait(cx, "名前はまだ無い", |t| {
        t.groups[0].name == "q7xk2mvp"
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find("term-group-name").is_none());
    });

    cx.update(|cx| term::shared(cx).update(cx, |t, cx| t.activate(Some(2), cx)));
    wait(cx, "書生という人間中", |t| t.active == Some(2));
    cx.update(|cx| term::shared(cx).update(cx, |t, cx| t.activate(Some(3), cx)));
    wait(cx, "一番獰悪な種族", |t| t.active == Some(3));
    ui(cx, window, |_, _| {});
    let mut center = Point::default();
    ui(cx, window, |window, _| {
        center = window.find(("term-tab", 3usize)).bounds().center();
    });
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_down(center, MouseButton::Right, Modifiers::default());
    v.simulate_mouse_up(center, MouseButton::Right, Modifiers::default());
    v.run_until_parked();
    ui(cx, window, |window, cx| {
        let at = window.find_by_label("グループに追加").bounds().center();
        window.pointer_move(at, None, cx);
    });
    cx.run_until_parked();
    click(cx, window, ("term-group-pick", group as usize));
    wait(cx, "どこで生れたか", |t| {
        t.groups[0].tabs == [1, 3] && t.order() == [1, 3, 2]
    });
    ui(cx, window, |window, _| {
        let frame = window.find(("term-group-tabs", group as usize)).bounds();
        let chip = window.find(("term-group", group as usize)).bounds();
        let one = window.find(("term-tab", 1usize)).bounds();
        let three = window.find(("term-tab", 3usize)).bounds();
        let two = window.find(("term-tab", 2usize)).bounds();
        assert!(frame.contains(&chip.center()) && frame.contains(&one.center()));
        assert!(frame.contains(&three.center()) && !frame.contains(&two.center()));
        assert!(chip.left() < one.left() && one.left() < three.left());
        assert!(three.right() < two.left());
    });
    for choice in [
        malakt_mahoz::theme::Choice::Light,
        malakt_mahoz::theme::Choice::Dark,
    ] {
        ui(cx, window, |window, cx| {
            malakt_mahoz::theme::set(choice, window, cx).unwrap()
        });
        round_corners_show_what_is_around(cx, window, &format!("{spot:?} {choice:?}"));
    }

    cx.update(|cx| term::shared(cx).update(cx, |t, cx| t.activate(Some(1), cx)));
    wait(cx, "薄暗いじめじめ", |t| t.active == Some(1));
    ui(cx, window, |_, _| {});
    ui(cx, window, |window, cx| {
        show_tab(window, ("term-group", group as usize), cx);
    });
    click(cx, window, ("term-group", group as usize));
    wait(cx, "とんと見当がつかぬ", |t| {
        t.groups[0].collapsed && t.active == Some(2) && t.order() == [1, 3, 2]
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find(("term-tab", 1usize)).is_none());
        assert!(window.try_find(("term-tab", 3usize)).is_none());
        assert!(window.find(("term-group-count", group as usize)).visible());
    });
    click(cx, window, ("term-group", group as usize));
    wait(cx, "何でも薄暗い", |t| !t.groups[0].collapsed);
    ui(cx, window, |window, _| {
        assert!(window.find(("term-tab", 1usize)).visible());
    });

    pick_from_menu(
        cx,
        window,
        ("term-group", group as usize),
        "グループを閉じる",
    );
    wait(cx, "じめじめした所で", |t| {
        t.groups.is_empty() && t.order() == [2] && t.background() == [1, 3]
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find(("term-group", group as usize)).is_none());
    });
}
every_shell_place!(
    every_shell_place_gathers_tabs_in_a_group_and_closes_the_group,
    tabs_gather_in_a_group_here
);

fn a_group_is_named_colored_and_let_go_here(cx: &mut TestAppContext, spot: ShellSpot) {
    let (window, mut on) = shell_place(cx, spot);
    let cx = &mut on;
    add_tab(cx, window, "ターミナル");
    add_tab(cx, window, "ターミナル");
    wait_text(cx, "$");
    pick_from_menu(cx, window, ("term-tab", 1usize), "新しいグループに追加");
    wait(cx, "ニャーニャー泣いていた", |t| {
        t.groups.len() == 1
    });
    let group = terms(cx, |t| t.groups[0].id);
    press_keys(cx, window, &["escape"]);
    wait(cx, "吾輩はここで始めて", |t| {
        t.groups[0].name == "グループ 1"
    });
    let first = terms(cx, |t| t.groups[0].color.clone());
    assert_eq!(first, term::groups::COLORS[0]);
    pick_from_menu(cx, window, ("term-group", group as usize), "名前を変更");
    input_and_press(cx, window, "m3vd8wpa", "enter");
    wait(cx, "人間というものを見た", |t| {
        t.groups[0].name == "m3vd8wpa"
    });
    let mut center = Point::default();
    ui(cx, window, |window, _| {
        center = window
            .find(("term-group", group as usize))
            .bounds()
            .center()
    });
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_down(center, MouseButton::Right, Modifiers::default());
    v.simulate_mouse_up(center, MouseButton::Right, Modifiers::default());
    v.run_until_parked();
    ui(cx, window, |window, cx| {
        let at = window.find_by_label("色").bounds().center();
        window.pointer_move(at, None, cx);
    });
    cx.run_until_parked();
    press_keys(cx, window, &["right", "down", "down", "enter"]);
    wait(cx, "しかもあとで聞くと", |t| {
        t.groups[0].color == term::groups::COLORS[2]
    });
    pick_from_menu(cx, window, ("term-tab", 1usize), "グループから外す");
    wait(cx, "それは書生という", |t| {
        t.groups.is_empty() && t.order() == [1, 2]
    });
    pick_from_menu(cx, window, ("term-tab", 2usize), "新しいグループに追加");
    wait(cx, "人間中で一番獰悪", |t| t.groups.len() == 1);
    press_keys(cx, window, &["escape"]);
    let group = terms(cx, |t| t.groups[0].id);
    pick_from_menu(cx, window, ("term-group", group as usize), "グループを解除");
    wait(cx, "種族であったそうだ", |t| {
        t.groups.is_empty() && t.order() == [1, 2] && t.background().is_empty()
    });
}
every_shell_place!(
    every_shell_place_names_colors_and_lets_go_of_a_group,
    a_group_is_named_colored_and_let_go_here
);

fn a_group_name_changed_elsewhere_stays_here(cx: &mut TestAppContext, spot: ShellSpot) {
    let (window, mut on) = shell_place(cx, spot);
    let cx = &mut on;
    add_tab(cx, window, "ターミナル");
    add_tab(cx, window, "ターミナル");
    wait_text(cx, "$");
    pick_from_menu(cx, window, ("term-tab", 1usize), "新しいグループに追加");
    wait(cx, "ニャーニャー泣いていた", |t| {
        t.groups.len() == 1
    });
    press_keys(cx, window, &["escape"]);
    let group = terms(cx, |t| t.groups[0].id);
    let rename = |cx: &mut TestAppContext, name: &str| {
        cx.update(|cx| {
            term::shared(cx).update(cx, |t, cx| t.rename_group(group, name.to_owned(), cx))
        })
    };
    for (n, typed) in [None, Some("w2rj6cyn")].into_iter().enumerate() {
        pick_from_menu(cx, window, ("term-group", group as usize), "名前を変更");
        if let Some(typed) = typed {
            ui(cx, window, |window, cx| window.input(typed, cx));
        }
        let elsewhere = format!("h4vz9kbc{n}");
        rename(cx, &elsewhere);
        wait(cx, "どこで生れたか", |t| {
            t.groups[0].name == elsewhere
        });
        press_keys(cx, window, &["enter"]);
        let want = typed.unwrap_or(&elsewhere);
        wait(cx, "とんと見当がつかぬ", |t| {
            t.groups[0].name == want
        });
        for _ in 0..20 {
            cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(terms(cx, |t| t.groups[0].name.clone()), want, "{spot:?}");
    }
}
every_shell_place!(
    every_shell_place_keeps_a_group_name_changed_elsewhere,
    a_group_name_changed_elsewhere_stays_here
);

#[gpui_kit::test]
fn the_background_list_groups_the_tabs_by_the_bot_that_opened_them(cx: &mut TestAppContext) {
    let (window, _view) = start(cx);
    open_terminal(cx, window);
    add_tab(cx, window, "ターミナル");
    wait_text(cx, "$");
    let bot = cx.update(|cx| db::shared(cx).read(cx).store.ai_bots().unwrap().remove(0));
    let opened = cx.update(|cx| {
        term::shared(cx).update(cx, |terms, cx| {
            terms
                .open_for_bot(&bot, Some("q7xk2mvp"), None, None, cx)
                .unwrap()
        })
    });
    click(cx, window, ("term-close", 2usize));
    assert_eq!(terms(cx, |t| t.background()), [opened, 2]);
    click(cx, window, "term-background");
    ui(cx, window, |window, _| {
        let user = window.find_by_label("sh").bounds();
        let owner = window.find_by_label(&bot.name).bounds();
        let by_bot = window
            .find_by_label(&format!("q7xk2mvp（{}#1）", bot.name))
            .bounds();
        assert!(user.top() < owner.top() && owner.top() < by_bot.top());
    });
}

#[gpui_kit::test]
fn bot_terminals_reuse_free_numbers_and_follow_the_name_of_the_bot(cx: &mut TestAppContext) {
    let (window, _view) = start(cx);
    open_terminal(cx, window);
    let bot = cx.update(|cx| db::shared(cx).read(cx).store.ai_bots().unwrap().remove(0));
    let open = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            term::shared(cx).update(cx, |terms, cx| {
                terms.open_for_bot(&bot, None, None, None, cx).unwrap()
            })
        })
    };
    let label = |cx: &mut TestAppContext, id| terms(cx, |t| t.tab(id).unwrap().label().to_string());
    let (one, two) = (open(cx), open(cx));
    assert_eq!(label(cx, one), format!("{}#1", bot.name));
    assert_eq!(label(cx, two), format!("{}#2", bot.name));
    cx.update(|cx| term::shared(cx).update(cx, |terms, cx| terms.end(one, cx)));
    let again = open(cx);
    assert_eq!(label(cx, again), format!("{}#1", bot.name));
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let patch = malakt_core::bots::BotPatch {
                name: Some("q7xk2mvp".into()),
                ..Default::default()
            };
            db.store.update_ai_bot(&bot.id, &patch).unwrap();
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert_eq!(label(cx, two), "q7xk2mvp#2");
}

fn tab_look(
    window: &gpui_kit::Window,
    id: impl Into<gpui_kit::ElementId>,
    cx: &gpui_kit::App,
) -> (bool, bool) {
    use gpui_kit::component::ActiveTheme;
    let tab = window.find(id).bounds();
    let scale = window.scale_factor();
    let near = |a: Pixels, b: Pixels| (a - b).abs() < px(1.);
    let close = |painted: gpui_kit::Background, color: gpui_kit::Hsla| {
        painted.as_solid().is_some_and(|p| {
            let (p, c) = (gpui_kit::Rgba::from(p), gpui_kit::Rgba::from(color));
            [p.r - c.r, p.g - c.g, p.b - c.b, p.a - c.a]
                .iter()
                .all(|d| d.abs() < 0.002)
        })
    };
    let theme = cx.theme();
    let quads = window.painted_quads().into_iter().map(|quad| {
        let b = quad.bounds;
        let bounds = Bounds::new(
            point(px(b.origin.x.0 / scale), px(b.origin.y.0 / scale)),
            size(px(b.size.width.0 / scale), px(b.size.height.0 / scale)),
        );
        (bounds, quad.background)
    });
    let (mut fill, mut mark) = (false, false);
    for (b, background) in quads {
        if close(background, theme.accent)
            && near(b.left(), tab.left())
            && near(b.right(), tab.right())
            && near(b.top(), tab.top())
            && near(b.bottom(), tab.bottom())
        {
            fill = true;
        }
        if close(background, theme.primary)
            && near(b.bottom(), tab.bottom())
            && b.left() > tab.left()
            && b.right() < tab.right()
            && b.size.height < px(5.)
        {
            mark = true;
        }
    }
    (fill, mark)
}

fn the_open_tab_stands_out(cx: &mut TestAppContext, spot: ShellSpot) {
    use malakt_mahoz::theme::{self, Choice};
    let (window, mut on) = shell_place(cx, spot);
    let cx = &mut on;
    add_tab(cx, window, "ターミナル");
    add_tab(cx, window, "ターミナル");
    wait(cx, "吾輩は猫である", |t| {
        t.tabs.len() == 2 && t.active == Some(2)
    });
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    for choice in [Choice::Light, Choice::Dark] {
        ui(cx, window, |window, cx| {
            theme::set(choice, window, cx).unwrap()
        });
        ui(cx, window, |window, cx| {
            assert_eq!(
                tab_look(window, ("term-tab", 2usize), cx),
                (true, true),
                "{spot:?} {choice:?}"
            );
            assert_eq!(
                tab_look(window, ("term-tab", 1usize), cx),
                (false, false),
                "{spot:?} {choice:?}"
            );
            if window.try_find("term-tab-ai").is_some() {
                assert_eq!(
                    tab_look(window, "term-tab-ai", cx),
                    (false, false),
                    "{spot:?} {choice:?}"
                );
            }
        });
    }
    ui(cx, window, |window, cx| {
        window.click(("term-tab", 1usize), cx)
    });
    wait(cx, "名前はまだ無い", |t| t.active == Some(1));
    ui(cx, window, |_, _| {});
    ui(cx, window, |window, cx| {
        assert_eq!(
            tab_look(window, ("term-tab", 1usize), cx),
            (true, true),
            "{spot:?}"
        );
        assert_eq!(
            tab_look(window, ("term-tab", 2usize), cx),
            (false, false),
            "{spot:?}"
        );
    });
}
every_shell_place!(
    every_shell_place_marks_the_open_tab,
    the_open_tab_stands_out
);

fn the_tab_strip_grips_the_window(cx: &mut TestAppContext, spot: ShellSpot) {
    let (window, mut on) = shell_place(cx, spot);
    let cx = &mut on;
    add_tab(cx, window, "ターミナル");
    let mut empty = None;
    ui(cx, window, |window, _| {
        let area = window.find("term-tab-area").bounds();
        let tabs = window.find("term-tabs").bounds();
        let tab = window.find(("term-tab", 1usize)).bounds();
        let grip = window.find("term-strip-grip").bounds();
        assert!(tab.right() <= tabs.right());
        assert!(grip.left() >= tabs.right());
        assert_eq!(grip.right(), area.right());
        assert_eq!(grip.size.height, area.size.height);
        assert!(grip.size.width > px(0.));
        assert!(grip.size.height > tab.size.height);
        empty = Some(point(area.right() - px(8.), area.center().y));
    });
    let at = empty.unwrap();
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_move(at, None, Modifiers::default());
    v.update(|window, cx| window.render_frame(cx));
    assert_eq!(
        cx.window_control_under_mouse(window),
        Some(WindowControlArea::Drag)
    );
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    v.simulate_mouse_move(
        at - point(px(6.), px(3.)),
        MouseButton::Left,
        Modifiers::default(),
    );
    v.simulate_mouse_up(
        at - point(px(6.), px(3.)),
        MouseButton::Left,
        Modifiers::default(),
    );
    v.run_until_parked();
    assert_eq!(cx.window_moves_started(window), 1);

    let maximized = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, _| window.is_maximized())
            .unwrap()
    };
    let mut shown = vec![maximized(cx)];
    for _ in 0..2 {
        let mut v = VisualTestContext::from_window(window, cx);
        for click_count in [1, 2] {
            v.simulate_event(gpui_kit::MouseDownEvent {
                button: MouseButton::Left,
                position: at,
                modifiers: Modifiers::default(),
                click_count,
                first_mouse: false,
            });
            v.simulate_event(gpui_kit::MouseUpEvent {
                button: MouseButton::Left,
                position: at,
                modifiers: Modifiers::default(),
                click_count,
            });
        }
        v.run_until_parked();
        shown.push(maximized(cx));
    }
    assert_eq!(shown, [false, true, false]);
    assert_eq!(cx.window_moves_started(window), 1);
    assert_eq!(terms(cx, |t| t.tabs.len()), 1);
}
every_shell_place!(
    every_shell_place_grips_the_window_by_the_tab_strip,
    the_tab_strip_grips_the_window
);

#[gpui_kit::test]
fn the_pane_tab_bar_grips_the_window(cx: &mut TestAppContext) {
    let (window, view) = start(cx);
    let id = cx
        .update_window(window, |_, window, cx| {
            view.update(cx, |v, cx| {
                let id = v.split_pane(malakt_core::panes::Dir::Right, window, cx);
                v.pane_pick = None;
                id
            })
        })
        .unwrap();
    let mut empty = None;
    ui(cx, window, |window, _| {
        let bar = window.find(("pane-bar", id as usize)).bounds();
        let add = window.find(("pane-tab-add", id as usize)).bounds();
        let grip = window.find(("pane-bar-grip", id as usize)).bounds();
        assert!(grip.left() >= add.right());
        assert!(grip.right() <= bar.right());
        assert!(grip.size.width > px(0.));
        empty = Some(grip.center());
    });
    let at = empty.unwrap();
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_move(at, None, Modifiers::default());
    v.update(|window, cx| window.render_frame(cx));
    assert_eq!(
        cx.window_control_under_mouse(window),
        Some(WindowControlArea::Drag)
    );
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    v.simulate_mouse_move(
        at - point(px(6.), px(3.)),
        MouseButton::Left,
        Modifiers::default(),
    );
    v.simulate_mouse_up(
        at - point(px(6.), px(3.)),
        MouseButton::Left,
        Modifiers::default(),
    );
    v.run_until_parked();
    assert_eq!(cx.window_moves_started(window), 1);
    let mut v = VisualTestContext::from_window(window, cx);
    for click_count in [1, 2] {
        v.simulate_event(gpui_kit::MouseDownEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::default(),
            click_count,
            first_mouse: false,
        });
        v.simulate_event(gpui_kit::MouseUpEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::default(),
            click_count,
        });
    }
    v.run_until_parked();
    assert!(cx
        .update_window(window, |_, window, _| window.is_maximized())
        .unwrap());
}

fn start_child(a: &mut TestAppContext, b: &mut TestAppContext) -> AnyWindowHandle {
    let ((to_child, parent_in), (to_parent, child_in)) = malakt_mahoz::ipc::wire::pair();
    let me = a.update(|cx| malakt_mahoz::ipc::add_child(to_child, parent_in, cx));
    b.update(|cx| malakt_mahoz::ipc::attach_parent(to_parent, child_in, me, |_| {}, cx));
    let (window, _) = start(b);
    pump(a, b);
    window
}

fn ui_in(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
    window: AnyWindowHandle,
    f: impl FnOnce(&mut gpui_kit::Window, &mut gpui_kit::App),
) {
    ui(b, window, f);
    pump(a, b);
    ui(b, window, |_, _| {});
}

fn pass_time(cx: &mut TestAppContext) {
    cx.executor().advance_clock(Duration::from_millis(10));
}

fn wait_two(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
    what: &str,
    f: impl Fn(&Terms, &Terms) -> bool,
) {
    for _ in 0..1500 {
        pump(a, b);
        let owner = a.update(|cx| term::shared(cx));
        let mirror = b.update(|cx| term::shared(cx));
        let done = a.update(|ca| b.update(|cb| f(owner.read(ca), mirror.read(cb))));
        if done {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
        pass_time(a);
    }
    let shown = |cx: &mut TestAppContext| {
        terms(cx, |t| {
            t.active_tab().map(|tab| tab.terminal.snapshot().text())
        })
    };
    panic!(
        "輩は猫である名前はまだ無: {what}\nした感:\n{:?}\nと浮:\n{:?}",
        shown(a),
        shown(b)
    );
}

#[gpui_kit::test]
fn a_shell_window_opens_in_another_process(a: &mut TestAppContext, b: &mut TestAppContext) {
    let _main = start(a);
    let _child_main = start_child(a, b);
    let before = b.update(|cx| cx.windows().len());
    b.update(|cx| malakt_mahoz::child::open_here(&malakt_mahoz::child::Open::Shell, cx))
        .unwrap();
    pump(a, b);
    let windows = b.update(|cx| cx.windows());
    assert_eq!(windows.len(), before + 1, "食うという話であるし");
    let window = *windows.last().unwrap();
    let child = b.update(|cx| malakt_mahoz::ipc::here(cx));
    for cx in [&mut *a, &mut *b] {
        let place = cx.update(|cx| ai::shared(cx).read(cx).shell_place);
        assert!(
            matches!(place, ShellPlace::Window(w) if w.proc == child),
            "じめした所でニャーニャー: {place:?}"
        );
    }
    ui_in(a, b, window, |window, cx| window.click("term-new", cx));
    ui_in(a, b, window, |window, cx| {
        click_menu_item(window, "ターミナル", cx)
    });
    wait_two(a, b, "う話であるしかしその", |owner, mirror| {
        owner.tabs.len() == 1 && active_text(mirror).contains('$')
    });
}

fn open_bots_window(cx: &mut TestAppContext) -> AnyWindowHandle {
    let bots = cx.update(|cx| {
        let bots = malakt_mahoz::open_ai_window(malakt_mahoz::PaneMode::ChatWindow, cx).unwrap();
        let at = malakt_mahoz::ipc::win_ref(bots, cx);
        ai::shared(cx).update(cx, |s, cx| s.set_chat_window(Some(at), cx));
        bots
    });
    cx.run_until_parked();
    bots
}

fn shell_window(cx: &mut TestAppContext) -> AnyWindowHandle {
    match cx.update(|cx| ai::shared(cx).read(cx).shell_place) {
        ShellPlace::Window(handle) => cx
            .update(|cx| malakt_mahoz::ipc::local_window(handle, cx))
            .expect("q7xk2mvp"),
        other => panic!("m3vd8wpa: {other:?}"),
    }
}

#[gpui_kit::test]
fn a_task_opens_its_terminal_in_a_terminal_window_beside_a_bots_window(cx: &mut TestAppContext) {
    let (window, view) = start(cx);
    let task = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let task = db
                .store
                .create_task(None, &TaskDraft::titled("吾輩は猫である"))
                .unwrap();
            cx.notify();
            task.id
        })
    });
    let bots = open_bots_window(cx);
    ui(cx, window, |window, cx| {
        view.update(cx, |view, cx| view.open_panel(&task, window, cx));
    });

    click(cx, window, "task-terminal");
    let shell = shell_window(cx);
    assert_eq!(cx.update(|cx| cx.windows().len()), 3);
    assert!(cx.update(|cx| !view.read(cx).ai_open));
    assert!(!found(cx, bots, "ai-shell"));
    assert!(visible(cx, shell, "term-screen"));
    wait_text(cx, "$");

    click(cx, window, "task-terminal");
    assert_eq!(shell_window(cx), shell);
    assert_eq!(cx.update(|cx| cx.windows().len()), 3);
    assert_eq!(terms(cx, |t| t.tabs.len()), 2);
    assert!(!found(cx, bots, "ai-shell"));

    cx.update_window(shell, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    assert_eq!(
        cx.update(|cx| ai::shared(cx).read(cx).shell_place),
        ShellPlace::Closed
    );
    assert!(!found(cx, bots, "ai-shell"));
    assert!(!found(cx, window, "ai-shell"));
}

#[gpui_kit::test]
fn a_closed_terminal_window_does_not_come_back_beside_the_bot(cx: &mut TestAppContext) {
    let (window, _view) = start(cx);
    open_terminal(cx, window);
    let bots = open_bots_window(cx);
    assert!(visible(cx, bots, "ai-shell"));
    shell_menu(cx, bots, "別ウィンドウで開く");
    let shell = shell_window(cx);
    assert!(!found(cx, bots, "ai-shell"));

    cx.update_window(shell, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    assert_eq!(
        cx.update(|cx| ai::shared(cx).read(cx).shell_place),
        ShellPlace::Closed
    );
    assert!(!found(cx, bots, "ai-shell"));
    assert_eq!(terms(cx, |t| t.tabs.len()), 1);
}

fn open_another_shell_window(cx: &mut TestAppContext) -> AnyWindowHandle {
    let shell = cx.update(|cx| {
        let shell = malakt_mahoz::open_ai_window(malakt_mahoz::PaneMode::ShellWindow, cx).unwrap();
        let at = malakt_mahoz::ipc::win_ref(shell, cx);
        ai::shared(cx).update(cx, |s, cx| s.put_shell(ShellPlace::Window(at), None, cx));
        shell
    });
    cx.run_until_parked();
    shell
}

fn close_window(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.update_window(window, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
fn closing_one_of_two_terminal_windows_leaves_the_other_as_the_home(cx: &mut TestAppContext) {
    let (_window, _view) = start(cx);
    let first = open_another_shell_window(cx);
    let second = open_another_shell_window(cx);

    close_window(cx, second);
    assert_eq!(shell_window(cx), first);
    let third = open_another_shell_window(cx);
    close_window(cx, first);
    assert_eq!(shell_window(cx), third);

    close_window(cx, third);
    assert_eq!(
        cx.update(|cx| ai::shared(cx).read(cx).shell_place),
        ShellPlace::Closed
    );
}

#[gpui_kit::test]
fn closing_a_terminal_window_hands_the_terminal_back_to_a_terminal_pane(cx: &mut TestAppContext) {
    let (window, view) = start(cx);
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            let id = v.split_pane(malakt_core::panes::Dir::Right, window, cx);
            v.pane_pick = None;
            v.put_term_in_pane(id, window, cx);
        })
    });
    let pane = cx.update(|cx| ai::shared(cx).read(cx).shell_place);
    assert!(matches!(pane, ShellPlace::Pane(_)), "{pane:?}");

    let shell = open_another_shell_window(cx);
    close_window(cx, shell);
    assert_eq!(cx.update(|cx| ai::shared(cx).read(cx).shell_place), pane);
}

#[gpui_kit::test]
fn the_terminal_of_a_gone_process_closes_instead_of_moving_beside_the_bot(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    let (window, _view) = start(a);
    let _child_main = start_child(a, b);
    let bots = open_bots_window(a);
    b.update(|cx| malakt_mahoz::child::open_here(&malakt_mahoz::child::Open::Shell, cx))
        .unwrap();
    pump(a, b);
    let child = b.update(|cx| malakt_mahoz::ipc::here(cx));
    let place = a.update(|cx| ai::shared(cx).read(cx).shell_place);
    assert!(
        matches!(place, ShellPlace::Window(w) if w.proc == child),
        "{place:?}"
    );

    b.update(malakt_mahoz::ipc::close);
    pump(a, b);
    assert_eq!(
        a.update(|cx| ai::shared(cx).read(cx).shell_place),
        ShellPlace::Closed
    );
    assert!(!found(a, bots, "ai-shell"));
    assert!(!found(a, window, "ai-shell"));
}

#[gpui_kit::test]
fn a_gone_process_leaves_the_terminal_window_of_this_one_as_the_home(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    let (_window, _view) = start(a);
    let _child_main = start_child(a, b);
    let local = open_another_shell_window(a);
    pump(a, b);
    b.update(|cx| malakt_mahoz::child::open_here(&malakt_mahoz::child::Open::Shell, cx))
        .unwrap();
    pump(a, b);
    let child = b.update(|cx| malakt_mahoz::ipc::here(cx));
    let place = a.update(|cx| ai::shared(cx).read(cx).shell_place);
    assert!(
        matches!(place, ShellPlace::Window(w) if w.proc == child),
        "{place:?}"
    );

    b.update(malakt_mahoz::ipc::close);
    pump(a, b);
    assert_eq!(shell_window(a), local);
}

#[gpui_kit::test]
fn closing_a_terminal_window_hands_the_terminal_back_to_the_window_of_another_process(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    let (_window, _view) = start(a);
    let _child_main = start_child(a, b);
    b.update(|cx| malakt_mahoz::child::open_here(&malakt_mahoz::child::Open::Shell, cx))
        .unwrap();
    pump(a, b);
    let other = a.update(|cx| ai::shared(cx).read(cx).shell_place);
    let child = b.update(|cx| malakt_mahoz::ipc::here(cx));
    assert!(
        matches!(other, ShellPlace::Window(w) if w.proc == child),
        "{other:?}"
    );

    let local = open_another_shell_window(a);
    pump(a, b);
    close_window(a, local);
    pump(a, b);
    assert_eq!(a.update(|cx| ai::shared(cx).read(cx).shell_place), other);
}

fn active_text(t: &Terms) -> String {
    t.active_tab()
        .map(|tab| tab.terminal.snapshot().text())
        .unwrap_or_default()
}

#[gpui_kit::test]
fn a_mirror_that_missed_output_catches_up_after_it_settles(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    let _main = start(a);
    let window = start_child(a, b);
    ui_in(a, b, window, toggle_bots_in);
    ui_in(a, b, window, |window, cx| window.click("ai-menu", cx));
    ui_in(a, b, window, |window, cx| {
        window.press("down", cx);
        window.press("down", cx);
        window.press("enter", cx);
    });
    ui_in(a, b, window, |window, cx| window.click("term-new", cx));
    ui_in(a, b, window, |window, cx| {
        click_menu_item(window, "ターミナル", cx)
    });
    wait_two(a, b, "種族であった", |owner, mirror| {
        active_text(owner).contains('$') && active_text(mirror) == active_text(owner)
    });
    b.update(|cx| {
        let terms = term::shared(cx);
        let tab = terms.read(cx).active_tab().unwrap().terminal.clone();
        tab.feed(malakt_term::Feed::Bytes(b"\x1b[2J\x1b[H"));
    });
    assert_ne!(
        terms(b, active_text),
        terms(a, active_text),
        "写しの画面が消えていない"
    );
    ui_in(a, b, window, |window, cx| {
        window.click_with_modifiers("term-screen", Modifiers::shift(), cx);
    });
    run(b, window, "echo q7xk2mvp");
    wait_two(
        a,
        b,
        "猫である名前はまだ無いどこで生",
        |owner, mirror| {
            active_text(owner).contains("q7xk2mvp") && active_text(mirror) == active_text(owner)
        },
    );
}

#[gpui_kit::test]
fn a_shell_in_another_process_window_works_like_the_main_one(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    let _main = start(a);
    let window = start_child(a, b);
    assert!(terms(b, |t| t.is_mirror()));
    assert!(!terms(a, |t| t.is_mirror()));
    ui_in(a, b, window, toggle_bots_in);
    ui_in(a, b, window, |window, cx| window.click("ai-menu", cx));
    ui_in(a, b, window, |window, cx| {
        window.press("down", cx);
        window.press("down", cx);
        window.press("enter", cx);
    });
    ui_in(a, b, window, |window, cx| window.click("term-new", cx));
    ui_in(a, b, window, |window, cx| {
        click_menu_item(window, "ターミナル", cx)
    });
    wait_two(
        a,
        b,
        "番獰悪な種族であったそう",
        |owner, mirror| {
            owner.tabs.len() == 1 && mirror.tabs.len() == 1 && active_text(mirror).contains('$')
        },
    );
    assert!(terms(b, |t| t.tabs[0].terminal.is_replica()));
    assert!(!terms(a, |t| t.tabs[0].terminal.is_replica()));
    ui_in(a, b, window, |window, cx| {
        assert!(window.find("term-screen").visible());
        window.click_with_modifiers("term-screen", Modifiers::shift(), cx);
    });
    run(b, window, "echo here-$((2+3)) 憶して");
    wait_two(
        a,
        b,
        "この書生というのは時々我々を捕え、いた時ばか",
        |owner, mirror| {
            active_text(owner).contains("here-5 憶して")
                && active_text(mirror).contains("here-5 憶して")
        },
    );
    let place = terms(b, |t| t.place).expect("この書生というのは時々我");
    wait_two(a, b, "何でも薄暗いじ", |owner, mirror| {
        owner.tabs[0].terminal.size() == place && mirror.tabs[0].terminal.snapshot().cols == place.0
    });
    run(b, window, "stty size");
    let size = format!("{} {}", place.1, place.0);
    wait_two(
        a,
        b,
        "輩はここで始めて人間という",
        |_, mirror| active_text(mirror).contains(&size),
    );
    wait_two(a, b, "る吾輩は猫で", |owner, mirror| {
        owner.tabs[0].terminal.snapshot() == mirror.tabs[0].terminal.snapshot()
    });

    run(b, window, "exit 3");
    wait_two(a, b, "無いどこで生れた", |owner, mirror| {
        owner.tabs[0].exit == Some(Some(3)) && mirror.tabs[0].exit == Some(Some(3))
    });
    ui_in(a, b, window, |window, cx| window.click("term-restart", cx));
    wait_two(
        a,
        b,
        "かとんと見当がつかぬ何で",
        |owner, mirror| {
            owner.tabs[0].exit.is_none()
                && mirror.tabs[0].exit.is_none()
                && active_text(mirror).contains('$')
        },
    );
    ui_in(a, b, window, |window, cx| {
        window.click_with_modifiers("term-screen", Modifiers::shift(), cx);
    });
    run(b, window, "echo again-$((1+1))");
    wait_two(
        a,
        b,
        "している吾輩はここで始めて人",
        |_, mirror| active_text(mirror).contains("again-2"),
    );

    ui_in(a, b, window, |window, cx| window.click("term-new", cx));
    ui_in(a, b, window, |window, cx| {
        click_menu_item(window, "ターミナル", cx)
    });
    wait_two(a, b, "かりは何だか", |owner, mirror| {
        owner.tabs.len() == 2 && mirror.tabs.len() == 2
    });
    ui_in(a, b, window, |window, cx| {
        window.click(("term-close", 2usize), cx)
    });
    wait_two(a, b, "タブが閉じる", |owner, mirror| {
        owner.order() == [1] && mirror.order() == [1]
    });
}

fn term_pane_ref(
    cx: &mut TestAppContext,
    view: &Entity<MainView>,
    id: malakt_core::panes::PaneId,
) -> ShellPlace {
    cx.update(|cx| {
        let pane = view.read(cx).children[&id]
            .read(cx)
            .bot_pane
            .clone()
            .expect("ターミナルのペイン");
        ShellPlace::Pane(malakt_mahoz::ipc::view_ref(pane.entity_id(), cx))
    })
}

#[gpui_kit::test]
fn the_shell_shows_in_the_terminal_pane_opened_last(cx: &mut TestAppContext) {
    let (window, view) = start(cx);
    let (left, right) = cx
        .update_window(window, |_, window, cx| {
            view.update(cx, |v, cx| {
                let left = v.split_pane(malakt_core::panes::Dir::Right, window, cx);
                v.put_term_in_pane(left, window, cx);
                let right = v.split_pane(malakt_core::panes::Dir::Right, window, cx);
                v.put_term_in_pane(right, window, cx);
                v.pane_pick = None;
                (left, right)
            })
        })
        .unwrap();
    ui(cx, window, |_, _| {});
    let place = |cx: &mut TestAppContext| cx.update(|cx| ai::shared(cx).read(cx).shell_place);
    assert_eq!(place(cx), term_pane_ref(cx, &view, right));
    assert_ne!(place(cx), term_pane_ref(cx, &view, left));

    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| v.put_term_in_pane(left, window, cx))
    })
    .unwrap();
    ui(cx, window, |_, _| {});
    assert_eq!(place(cx), term_pane_ref(cx, &view, left));
}

fn tab_text(cx: &mut TestAppContext, at: usize) -> String {
    terms(cx, |t| t.tabs[at].terminal.snapshot().text())
}

#[gpui_kit::test]
fn each_terminal_tab_keeps_its_own_shell_and_output(cx: &mut TestAppContext) {
    let (window, _view) = start(cx);
    open_terminal(cx, window);
    run(cx, window, "echo q7xk2mvp-$((1+1))");
    wait_text(cx, "q7xk2mvp-2\n");
    add_tab(cx, window, "ターミナル");
    wait_text(cx, "$");
    run(cx, window, "echo z3r8wq-$((2+2))");
    wait_text(cx, "z3r8wq-4\n");
    let first = tab_text(cx, 0);
    let second = tab_text(cx, 1);
    assert!(
        first.contains("q7xk2mvp-2") && !first.contains("z3r8wq"),
        "{first}"
    );
    assert!(
        second.contains("z3r8wq-4") && !second.contains("q7xk2mvp"),
        "{second}"
    );

    run(cx, window, "exit 4");
    wait(cx, "というのは時々我々を捕えて煮", |t| {
        t.tabs[1].exit == Some(Some(4))
    });
    assert_eq!(terms(cx, |t| t.tabs[0].exit), None);
    ui(cx, window, |window, cx| {
        show_tab(window, ("term-tab", 1usize), cx);
        window.click(("term-tab", 1usize), cx)
    });
    run(cx, window, "echo k5mz9t");
    wait_text(cx, "k5mz9t\n");
    assert!(!tab_text(cx, 1).contains("k5mz9t"));
}

#[gpui_kit::test]
fn the_tab_label_follows_the_shell_and_the_open_tab(cx: &mut TestAppContext) {
    let (window, _view) = start(cx);
    open_terminal(cx, window);
    let label = |cx: &mut TestAppContext| {
        cx.update(|cx| term::shared(cx).read(cx).active_label(cx).to_string())
    };
    assert_eq!(terms(cx, |t| t.tabs[0].label().to_string()), "sh");
    assert_eq!(label(cx), "sh");
    click(cx, window, "term-tab-ai");
    let ai = cx.update(|cx| term::shared(cx).read(cx).ai_label(cx).to_string());
    assert_eq!(label(cx), ai);
}

#[gpui_kit::test]
fn an_agent_conversation_resumes_in_its_folder_and_again_after_a_restart(cx: &mut TestAppContext) {
    let (window, _view) = start(cx);
    open_shell(cx, window);
    let dir = tempfile::tempdir().unwrap();
    let agent = malakt_core::AgentRun {
        cli: "claude".into(),
        id: "q7xk2mvp".into(),
        shell: "sh".into(),
        dir: dir.path().display().to_string(),
        inner: None,
    };
    let opened = cx.update(|cx| {
        term::shared(cx).update(cx, |t, cx| {
            t.open_agent_run(&agent, Some("echo".into()), cx)
        })
    });
    let id = opened.expect("掌に載せられてぷうわりと浮いた時ばかりは何だか");
    let resumed = |l: &str| l.ends_with("--resume q7xk2mvp") && !l.contains("echo");
    assert_eq!(terms(cx, |t| t.active), Some(id));
    wait(
        cx,
        "掌に載せられてぷうわりと浮いた時ばか",
        |t| {
            t.active_tab()
                .is_some_and(|tab| tab.terminal.snapshot().text().lines().any(resumed))
        },
    );
    ui(cx, window, |_, _| {});
    ui(cx, window, |window, cx| {
        window.click_with_modifiers("term-screen", Modifiers::shift(), cx);
    });
    run(cx, window, "pwd");
    let here = dir.path().canonicalize().unwrap().display().to_string();
    wait(cx, &here, |t| {
        t.active_tab().is_some_and(|tab| {
            tab.terminal
                .snapshot()
                .text()
                .replace('\n', "")
                .contains(&here)
        })
    });
    run(cx, window, "exit 5");
    wait(cx, "かったから別段恐ろ", |t| {
        t.tab(id).is_some_and(|tab| tab.exit == Some(Some(5)))
    });
    click(cx, window, "term-restart");
    wait(cx, "いた事だけは記", |t| {
        t.tab(id).is_some_and(|tab| {
            tab.exit.is_none() && tab.terminal.snapshot().text().lines().any(resumed)
        })
    });
}

#[gpui_kit::test]
fn a_link_in_the_output_opens_with_the_link_key(cx: &mut TestAppContext) {
    let (window, _view) = start(cx);
    open_terminal(cx, window);
    run(cx, window, "clear; echo https://ij8nrifm.example/q7xk2mvp");
    wait(cx, "まだ無いどこで生れたかとん", |t| {
        t.active_tab().is_some_and(|tab| {
            tab.terminal.snapshot().text().lines().next()
                == Some("https://ij8nrifm.example/q7xk2mvp")
        })
    });
    ui(cx, window, |_, _| {});
    let top_left = point(px(12.), px(12.));
    ui(cx, window, |window, cx| {
        window.click_at("term-screen", top_left, cx)
    });
    assert_eq!(cx.opened_url(), None);
    let link_key = if cfg!(target_os = "macos") {
        Modifiers::command()
    } else {
        Modifiers::control()
    };
    ui(cx, window, |window, cx| {
        let at = window.find("term-screen").bounds().origin + top_left;
        window.pointer_move(at, None, cx);
        window.change_modifiers(link_key, cx);
    });
    ui(cx, window, |window, cx| {
        window.click_with_options(
            "term-screen",
            ClickOptions::new()
                .with_offset(top_left)
                .with_modifiers(link_key),
            cx,
        )
    });
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://ij8nrifm.example/q7xk2mvp")
    );
}

#[gpui_kit::test]
fn tab_keys_in_another_process_window_switch_the_tabs(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    let _main = start(a);
    let window = start_child(a, b);
    ui_in(a, b, window, toggle_bots_in);
    ui_in(a, b, window, |window, cx| window.click("ai-menu", cx));
    ui_in(a, b, window, |window, cx| {
        window.press("down", cx);
        window.press("down", cx);
        window.press("enter", cx);
    });
    ui_in(a, b, window, |window, cx| window.click("term-new", cx));
    ui_in(a, b, window, |window, cx| {
        click_menu_item(window, "ターミナル", cx)
    });
    wait_two(
        a,
        b,
        "輩はここで始めて人間というものを見た",
        |owner, mirror| owner.tabs.len() == 1 && active_text(mirror).contains('$'),
    );
    ui_in(a, b, window, |window, cx| window.click("term-new", cx));
    ui_in(a, b, window, |window, cx| {
        click_menu_item(window, "ターミナル", cx)
    });
    wait_two(
        a,
        b,
        "猫である名前はまだ無いどこで生",
        |owner, mirror| {
            owner.tabs.len() == 2 && mirror.active == Some(2) && active_text(mirror).contains('$')
        },
    );
    ui_in(a, b, window, |window, cx| {
        window.click_with_modifiers("term-screen", Modifiers::shift(), cx);
    });
    ui_in(a, b, window, |window, cx| {
        window.press("ctrl-shift-tab", cx)
    });
    wait_two(
        a,
        b,
        "前はまだ無いどこで生れたか",
        |owner, mirror| owner.active == Some(1) && mirror.active == Some(1),
    );
    ui_in(a, b, window, |window, cx| window.press("ctrl-tab", cx));
    wait_two(a, b, "食うという", |owner, mirror| {
        owner.active == Some(2) && mirror.active == Some(2)
    });
    #[cfg(not(target_os = "macos"))]
    ui_in(a, b, window, |window, cx| window.press("ctrl-alt-2", cx));
    #[cfg(not(target_os = "macos"))]
    wait_two(
        a,
        b,
        "何という考もなかったから別",
        |owner, mirror| owner.active == Some(1) && mirror.active == Some(1),
    );
    #[cfg(not(target_os = "macos"))]
    ui_in(a, b, window, |window, cx| window.press("ctrl-alt-1", cx));
    #[cfg(not(target_os = "macos"))]
    wait_two(
        a,
        b,
        "かったただ、それは書生という人間中",
        |owner, mirror| owner.active.is_none() && mirror.active.is_none(),
    );
}

fn term_pane(
    cx: &mut TestAppContext,
    view: &Entity<MainView>,
) -> Entity<malakt_mahoz::term::TermPane> {
    cx.update(|cx| {
        let pane = view.read(cx).ai_pane.clone().expect("吾輩は猫である");
        pane.read(cx).term_pane()
    })
}

#[gpui_kit::test]
fn the_ime_text_shows_at_the_input_until_it_is_committed(cx: &mut TestAppContext) {
    use gpui_kit::EntityInputHandler;
    let (window, view) = start(cx);
    open_terminal(cx, window);
    let pane = term_pane(cx, &view);
    cx.update_window(window, |_, window, cx| {
        pane.update(cx, |pane, cx| {
            pane.replace_and_mark_text_in_range(None, "吾輩は猫", None, window, cx);
            assert_eq!(pane.marked_text_range(window, cx), Some(0..4));
            let selected = pane.selected_text_range(false, window, cx).unwrap();
            assert_eq!((selected.range, selected.reversed), (0..0, false));
            assert_eq!(pane.text_for_range(0..4, &mut None, window, cx), None);
            assert_eq!(
                pane.character_index_for_point(point(px(1.), px(1.)), window, cx),
                None
            );
            let at = pane
                .bounds_for_range(0..4, Bounds::default(), window, cx)
                .expect("名前はまだ無い");
            assert!(at.size.width > px(0.) && at.size.height > px(0.), "{at:?}");
        });
    })
    .unwrap();
    ui(cx, window, |_, _| {});
    cx.update_window(window, |_, window, cx| {
        pane.update(cx, |pane, cx| {
            pane.unmark_text(window, cx);
            assert_eq!(pane.marked_text_range(window, cx), None);
            pane.replace_and_mark_text_in_range(None, "吾輩", None, window, cx);
            pane.replace_text_in_range(None, "echo 吾輩は猫", window, cx);
            assert_eq!(pane.marked_text_range(window, cx), None);
        });
    })
    .unwrap();
    press(cx, window, "enter");
    wait(
        cx,
        "どこで生れたかとんと見当がつかぬ",
        |t| {
            t.active_tab().is_some_and(|tab| {
                tab.terminal
                    .snapshot()
                    .text()
                    .lines()
                    .any(|line| line == "吾輩は猫")
            })
        },
    );
}

#[gpui_kit::test]
fn box_and_powerline_characters_are_drawn_in_their_cells(cx: &mut TestAppContext) {
    let (window, _view) = start(cx);
    open_terminal(cx, window);
    run(
        cx,
        window,
        r"printf '\342\224\214\342\224\200\342\224\220 \356\202\260\356\202\261\356\202\264 e\314\201\n'",
    );
    wait(cx, "薄暗いじめじめした所", |t| {
        t.active_tab().is_some_and(|tab| {
            tab.terminal
                .snapshot()
                .text()
                .lines()
                .any(|line| line == "┌─┐ \u{e0b0}\u{e0b1}\u{e0b4} e\u{301}")
        })
    });
    assert!(visible(cx, window, "term-screen"));
}

#[gpui_kit::test]
fn middle_and_right_clicks_reach_a_program_that_asks_for_the_mouse(cx: &mut TestAppContext) {
    let (window, _view) = start(cx);
    open_terminal(cx, window);
    run(
        cx,
        window,
        r"printf '\033[?1000h\033[?1006h'; stty raw -echo; dd bs=1 count=36 2>/dev/null | od -An -c; stty sane; printf '\033[?1000l'",
    );
    wait(cx, "ニャーニャー泣いていた", |t| {
        t.active_tab().is_some_and(|tab| tab.terminal.mouse_mode())
    });
    for button in [MouseButton::Middle, MouseButton::Right] {
        ui(cx, window, |window, cx| {
            window.click_with_options(
                "term-screen",
                ClickOptions::new()
                    .with_offset(point(px(12.), px(12.)))
                    .with_button(button),
                cx,
            );
        });
    }
    wait(cx, "記憶している", |t| {
        t.active_tab().is_some_and(|tab| {
            let text: String = tab.terminal.snapshot().text().split_whitespace().collect();
            ["[<1;1;1M", "[<1;1;1m", "[<2;1;1M", "[<2;1;1m"]
                .iter()
                .all(|sent| text.contains(sent))
        })
    });
}

#[gpui_kit::test]
fn the_terminal_keeps_running_after_the_other_process_window_closes(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    let _main = start(a);
    let _child_main = start_child(a, b);
    b.update(|cx| malakt_mahoz::child::open_here(&malakt_mahoz::child::Open::Shell, cx))
        .unwrap();
    pump(a, b);
    let window = *b.update(|cx| cx.windows()).last().unwrap();
    ui_in(a, b, window, |window, cx| window.click("term-new", cx));
    ui_in(a, b, window, |window, cx| {
        click_menu_item(window, "ターミナル", cx)
    });
    wait_two(
        a,
        b,
        "始めて人間というものを見た",
        |owner, mirror| {
            active_text(owner).contains('$') && active_text(mirror) == active_text(owner)
        },
    );
    b.update(malakt_mahoz::ipc::close);
    pump(a, b);
    a.update(|cx| {
        term::shared(cx).update(cx, |terms, _| {
            terms
                .active_tab()
                .expect("書生という人間中で一番獰悪な種族")
                .terminal
                .input("echo q7xk2mvp-$((2+2))\r")
        })
    });
    wait(a, "時々我々を捕えて煮て食う", |t| {
        active_text(t).lines().any(|line| line == "q7xk2mvp-4")
    });
    assert_eq!(terms(a, |t| t.tabs.len()), 1);
}

#[gpui_kit::test]
fn the_mcp_button_in_another_process_window_types_the_command(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    let _main = start(a);
    let _child_main = start_child(a, b);
    b.update(|cx| malakt_mahoz::child::open_here(&malakt_mahoz::child::Open::Shell, cx))
        .unwrap();
    pump(a, b);
    let window = *b.update(|cx| cx.windows()).last().unwrap();
    ui_in(a, b, window, |window, cx| window.click("term-new", cx));
    ui_in(a, b, window, |window, cx| {
        click_menu_item(window, "ターミナル", cx)
    });
    wait_two(a, b, "何という考もなかった", |owner, mirror| {
        active_text(owner).contains('$') && active_text(mirror) == active_text(owner)
    });
    ui_in(a, b, window, |window, cx| window.click("term-mcp", cx));
    ui_in(a, b, window, |window, cx| {
        window.press("down", cx);
        window.press("enter", cx);
    });
    wait_two(
        a,
        b,
        "別段恐ろしいとも思わなかった",
        |owner, mirror| {
            active_text(owner).replace('\n', "").contains("mcp add")
                && active_text(mirror) == active_text(owner)
        },
    );
}

#[gpui_kit::test]
fn a_press_on_the_window_edges_and_the_pane_bar_grip_goes_on_to_the_system(
    cx: &mut TestAppContext,
) {
    let (window, view) = start(cx);
    let id = cx
        .update_window(window, |_, window, cx| {
            view.update(cx, |v, cx| {
                let id = v.split_pane(malakt_core::panes::Dir::Right, window, cx);
                v.pane_pick = None;
                id
            })
        })
        .unwrap();
    let mut places = Vec::new();
    ui(cx, window, |window, _| {
        let grip = window.find(("pane-bar-grip", id as usize)).bounds();
        let view = window.viewport_size();
        places.push(grip.center());
        places.push(point(px(-3.), view.height / 2.));
        places.push(point(view.width + px(3.), view.height / 2.));
        places.push(point(view.width / 2., view.height + px(3.)));
        places.push(point(view.width / 2., px(2.)));
    });
    let mut went_on = Vec::new();
    for at in places {
        let result = cx
            .update_window(window, |_, window, cx| {
                let down = window.dispatch_event(
                    gpui_kit::PlatformInput::MouseDown(gpui_kit::MouseDownEvent {
                        button: MouseButton::Left,
                        position: at,
                        modifiers: Modifiers::default(),
                        click_count: 1,
                        first_mouse: false,
                    }),
                    cx,
                );
                window.dispatch_event(
                    gpui_kit::PlatformInput::MouseUp(gpui_kit::MouseUpEvent {
                        button: MouseButton::Left,
                        position: at,
                        modifiers: Modifiers::default(),
                        click_count: 1,
                    }),
                    cx,
                );
                down.propagate
            })
            .unwrap();
        went_on.push(result);
    }
    assert_eq!(went_on, vec![true; 5]);
}

fn input_place(t: &Terms) -> Option<(usize, usize)> {
    t.active_tab()
        .map(|tab| tab.terminal.snapshot())
        .filter(|shown| shown.cursor.is_none())
        .and_then(|shown| shown.input_at)
}

fn the_drawn_cursor_is_the_input_place_here(cx: &mut TestAppContext, spot: ShellSpot) {
    let (window, mut on) = shell_place(cx, spot);
    let cx = &mut on;
    add_tab(cx, window, "ターミナル");
    wait_text(cx, "$");
    run(
        cx,
        window,
        r"printf '\033[2J\033[3;3H\033[7mq\033[0m\033[?25l\033[5;20H'; sleep 60",
    );
    wait(
        cx,
        "吾輩はここで始めて人間というものを見た",
        |t| input_place(t) == Some((2, 2)),
    );
}
every_shell_place!(
    every_shell_place_puts_the_input_at_the_cursor_a_program_draws,
    the_drawn_cursor_is_the_input_place_here
);

#[gpui_kit::test]
fn the_ime_text_stays_inside_the_screen_at_the_right_edge(cx: &mut TestAppContext) {
    use gpui_kit::EntityInputHandler;
    let (window, view) = start(cx);
    open_terminal(cx, window);
    run(cx, window, r"printf '\033[?25l\033[1;999H'; exec sleep 60");
    wait(
        cx,
        "しかもあとで聞くとそれは書生という",
        |t| input_place(t).is_some_and(|(col, row)| row == 0 && col > 10),
    );
    ui(cx, window, |_, _| {});
    let pane = term_pane(cx, &view);
    cx.update_window(window, |_, window, cx| {
        let screen = window.find("term-screen").bounds();
        pane.update(cx, |pane, cx| {
            let cell = pane
                .bounds_for_range(0..0, Bounds::default(), window, cx)
                .expect("吾輩は猫である");
            assert!(cell.right() <= screen.right(), "{cell:?} {screen:?}");
            pane.replace_and_mark_text_in_range(None, "吾輩は猫である", None, window, cx);
            let text = pane
                .bounds_for_range(0..7, Bounds::default(), window, cx)
                .expect("名前はまだ無い");
            assert!(text.size.width > cell.size.width * 6., "{text:?} {cell:?}");
            assert!(text.left() < cell.left(), "{text:?} {cell:?}");
            assert!(text.left() > screen.left(), "{text:?} {screen:?}");
            assert!(text.right() <= cell.right() + px(0.5), "{text:?} {cell:?}");
            assert_eq!(text.top(), cell.top());
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_task_terminal_keeps_its_task_and_group_when_switching_tabs_back(cx: &mut TestAppContext) {
    let (window, view) = start(cx);
    let (first, second) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let workspace = db.store.create_workspace(None, "吾輩は猫である").unwrap();
            let a = db
                .store
                .create_task(Some(&workspace.id), &TaskDraft::titled("名前はまだ無い"))
                .unwrap();
            let b = db
                .store
                .create_task(Some(&workspace.id), &TaskDraft::titled("どこで生れたか"))
                .unwrap();
            cx.notify();
            (a.id, b.id)
        })
    });
    let open_task = |cx: &mut TestAppContext, task: &str| {
        ui(cx, window, |window, cx| {
            view.update(cx, |view, cx| view.open_panel(task, window, cx));
        });
        click(cx, window, "task-terminal");
    };
    open_task(cx, &first);
    wait_text(cx, "$");
    run(cx, window, "echo q7xk2mvp-$((1+1))");
    wait_text(cx, "q7xk2mvp-2\n");
    open_task(cx, &second);
    wait_text(cx, "$");
    run(cx, window, "echo z3r8wq-$((2+2))");
    wait_text(cx, "z3r8wq-4\n");
    let labels = |cx: &mut TestAppContext| {
        terms(cx, |t| {
            t.tabs
                .iter()
                .map(|tab| tab.label().to_string())
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(labels(cx), vec!["名前はまだ無い", "どこで生れたか"]);

    let first_tab = terms(cx, |t| t.tabs[0].id as usize);
    pick_from_menu(cx, window, ("term-tab", first_tab), "新しいグループに追加");
    wait(cx, "ニャーニャー泣いていた", |t| {
        t.groups.len() == 1
    });
    press_keys(cx, window, &["escape"]);
    let group = terms(cx, |t| t.groups[0].id);
    cx.update(|cx| {
        term::shared(cx).update(cx, |t, cx| t.rename_group(group, "吾輩".to_owned(), cx))
    });
    wait(cx, "吾輩", |t| t.groups[0].name == "吾輩");

    ui(cx, window, |window, cx| {
        show_tab(window, ("term-tab", first_tab), cx);
        window.click(("term-tab", first_tab), cx)
    });
    run(cx, window, "echo \"[$MALAKT_TASK_ID]\"");
    wait_text(cx, &format!("[{first}]"));
    let back = tab_text(cx, 0);
    assert!(
        back.contains("q7xk2mvp-2") && !back.contains("z3r8wq"),
        "{back}"
    );
    assert_eq!(labels(cx), vec!["名前はまだ無い", "どこで生れたか"]);
    assert_eq!(terms(cx, |t| t.groups[0].name.clone()), "吾輩");
    assert_eq!(terms(cx, |t| t.groups[0].tabs.len()), 1);
}

#[gpui_kit::test]
fn a_typed_half_line_waits_in_its_tab_while_another_tab_runs(cx: &mut TestAppContext) {
    let (window, _view) = start(cx);
    open_terminal(cx, window);
    ui(cx, window, |window, cx| {
        window.input("echo q7xk2mvp-$((1+1))", cx)
    });
    wait_text(cx, "q7xk2mvp-$((1+1))");
    add_tab(cx, window, "ターミナル");
    wait_text(cx, "$");
    run(cx, window, "echo z3r8wq");
    wait_text(cx, "z3r8wq\n");
    ui(cx, window, |window, cx| {
        show_tab(window, ("term-tab", 1usize), cx);
        window.click(("term-tab", 1usize), cx)
    });
    ui(cx, window, |window, cx| window.press("enter", cx));
    wait_text(cx, "q7xk2mvp-2\n");
    assert!(
        tab_text(cx, 0).contains("q7xk2mvp-2"),
        "{}",
        tab_text(cx, 0)
    );
    assert!(!tab_text(cx, 1).contains("q7xk2mvp"), "{}", tab_text(cx, 1));
}

#[gpui_kit::test]
fn closing_a_tab_with_a_running_command_keeps_the_other_tab_and_its_output(
    cx: &mut TestAppContext,
) {
    let (window, _view) = start(cx);
    open_terminal(cx, window);
    run(cx, window, "sh -c 'echo began-$((1+1)); exec sleep 60'");
    wait_text(cx, "began-2");
    add_tab(cx, window, "ターミナル");
    wait_text(cx, "$");
    run(cx, window, "echo other-$((3+3))");
    wait_text(cx, "other-6");
    assert_eq!(terms(cx, |t| t.order()), [1, 2]);
    assert_eq!(terms(cx, |t| t.active), Some(2));

    ui(cx, window, |window, cx| {
        show_tab(window, ("term-tab", 1usize), cx);
        window.click(("term-tab", 1usize), cx)
    });
    click(cx, window, ("term-close", 1usize));
    assert_eq!(terms(cx, |t| t.order()), [2]);
    assert_eq!(terms(cx, |t| t.active), Some(2));
    assert!(screen(cx).text().contains("other-6\n"));
    assert!(!screen(cx).text().contains("began-2"));

    run(cx, window, "echo still-$((4+4))");
    wait_text(cx, "still-8");
    assert_eq!(terms(cx, |t| t.order()), [2]);
}

fn typed_or_running_keeps_the_app_busy_here(cx: &mut TestAppContext, spot: ShellSpot) {
    let (window, mut on) = shell_place(cx, spot);
    let apart = matches!(spot, ShellSpot::Child);
    add_tab(&mut on, window, "ターミナル");
    wait_text(&mut on, "$");
    let until = |cx: &mut TestAppContext, on: &mut TestAppContext, expected: Option<Why>| {
        for _ in 0..100 {
            if why_busy_left_alone(cx, apart.then_some(&mut *on)) == expected {
                return;
            }
        }
        panic!("{spot:?} {expected:?}");
    };
    until(cx, &mut on, None);
    ui(&mut on, window, |window, cx| {
        type_text(window, "q7xk2mvp", cx)
    });
    until(cx, &mut on, Some(Why::Draft));
    press_keys(&mut on, window, &["ctrl-c"]);
    until(cx, &mut on, None);
    run(&mut on, window, "sleep 30");
    until(cx, &mut on, Some(Why::Terminal));
    press_keys(&mut on, window, &["ctrl-c"]);
}
every_shell_place!(
    every_shell_place_keeps_the_app_busy_while_a_terminal_is_in_use,
    typed_or_running_keeps_the_app_busy_here
);

#[gpui_kit::test]
fn terminals_come_back_after_a_smart_update(cx: &mut TestAppContext) {
    use malakt_mahoz::update::{self, Staged, Updater};
    let data = tempfile::tempdir().unwrap();
    let database = data.path().join("q7xk2mvp.db");
    let folder = tempfile::tempdir().unwrap();
    let task_folder = tempfile::tempdir().unwrap();
    let (window, _view) = start_with(cx, Store::open(&database).unwrap());
    open_terminal(cx, window);
    run(
        cx,
        window,
        &format!("cd {} && echo moved-$((1+1))", folder.path().display()),
    );
    wait_text(cx, "moved-2");
    let bot = cx.update(|cx| db::shared(cx).read(cx).store.ai_bots().unwrap().remove(0));
    cx.update(|cx| {
        term::shared(cx).update(cx, |terms, cx| {
            let task = term::TaskContext {
                id: "h3ndwzr".into(),
                title: "w8rn".into(),
                workspace: "p5ke".into(),
                dir: Some(task_folder.path().into()),
            };
            terms.open(Some("other"), Some(task), cx).unwrap();
            terms.open_for_bot(&bot, None, None, None, cx).unwrap();
        })
    });
    ui(cx, window, |_, _| {});
    click(cx, window, ("term-tab", 1usize));
    assert_eq!(terms(cx, |t| t.active), Some(1));

    let installed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let done = installed.clone();
    let staged = Staged {
        version: "0.2.0".into(),
        payload: data.path().join("payload"),
        dir: data.path().join("update"),
    };
    let mut restart = cx.expect_restart();
    cx.update(|cx| {
        cx.set_global(Updater {
            available: true,
            check: std::sync::Arc::new(move |_| Ok(Some(staged.clone()))),
            install: std::sync::Arc::new(move |_| {
                done.store(true, std::sync::atomic::Ordering::SeqCst);
                Ok(())
            }),
        });
        update::set_smart(true, cx).unwrap();
        update::check_now(cx);
    });
    for _ in 0..100 {
        cx.run_until_parked();
        if installed.load(std::sync::atomic::Ordering::SeqCst) {
            break;
        }
        cx.update(|cx| db::shared(cx).update(cx, |db, _| db.last_input = 0));
        cx.executor().advance_clock(update::QUIET_EVERY);
        cx.run_until_parked();
        cx.executor().advance_clock(update::SHOWN);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(restart.try_recv().unwrap().is_some());

    let mut again = cx.new_app();
    std::mem::forget(again.clone());
    start_with(&mut again, Store::open(&database).unwrap());
    wait(&mut again, "名前はまだ無い", |t| t.tabs.len() == 3);
    again.update(|cx| {
        let terms = term::shared(cx).read(cx);
        let [first, second, third] = &terms.tabs[..] else {
            panic!("吾輩は猫である");
        };
        let real = |path: &std::path::Path| path.canonicalize().unwrap();
        assert_eq!(first.terminal.own_dir(), Some(real(folder.path())));
        assert_eq!(second.terminal.own_dir(), Some(real(task_folder.path())));
        assert_eq!(second.task.as_deref(), Some("w8rn"));
        assert_eq!(third.bot_id.as_deref(), Some(bot.id.as_str()));
        assert_eq!(terms.order(), [first.id, second.id]);
        assert_eq!(terms.background(), [third.id]);
        assert_eq!(terms.active, Some(first.id));
    });
}

#[gpui_kit::test]
fn a_shell_waiting_in_a_builtin_read_keeps_the_app_busy(cx: &mut TestAppContext) {
    let (window, _view) = start(cx);
    cx.update(|cx| {
        term::shared(cx).update(cx, |terms, cx| {
            let mut bash = profile("bash", "/bin/bash");
            bash.args = vec!["--norc".into()];
            terms.set_profiles(vec![bash], cx)
        });
    });
    open_terminal(cx, window);
    let until = |cx: &mut TestAppContext, expected: Option<Why>| {
        for _ in 0..100 {
            if why_busy_left_alone(cx, None) == expected {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("{expected:?}");
    };
    until(cx, None);
    run(cx, window, "read q7xk2mvp");
    until(cx, Some(Why::Terminal));
    press(cx, window, "enter");
    until(cx, None);
}

#[gpui_kit::test]
fn the_keys_move_into_a_terminal_pane_and_typing_runs_there(cx: &mut TestAppContext) {
    let (window, view) = start(cx);
    let step = |cx: &mut TestAppContext, key: &str| {
        press(cx, window, "ctrl-b");
        press(cx, window, key);
        ui(cx, window, |_, _| {});
    };
    let away = |cx: &mut TestAppContext| {
        ui(cx, window, |window, cx| {
            let focus = view.read(cx).focus.clone();
            window.focus(&focus, cx);
        });
    };
    away(cx);
    step(cx, "v");
    cx.simulate_input(window, "term");
    press(cx, window, "enter");
    ui(cx, window, |_, _| {});
    add_tab(cx, window, "ターミナル");
    wait_text(cx, "$");
    ui(cx, window, |_, _| {});
    run(cx, window, "echo a-$((1+1))");
    wait_text(cx, "a-2");

    for n in 3..5 {
        away(cx);
        step(cx, "h");
        step(cx, "l");
        run(cx, window, &format!("echo b-$(({n}+{n}))"));
        wait_text(cx, &format!("b-{}", n + n));
    }
}

#[gpui_kit::test]
fn a_half_line_typed_in_one_tab_survives_closing_the_tab_beside_it(cx: &mut TestAppContext) {
    let (window, _view) = start(cx);
    open_terminal(cx, window);
    ui(cx, window, |window, cx| {
        window.input("echo q7xk2mvp-$((3+3))", cx)
    });
    wait_text(cx, "q7xk2mvp-$((3+3))");
    add_tab(cx, window, "ターミナル");
    wait_text(cx, "$");
    run(cx, window, "echo z3r8wq");
    wait_text(cx, "z3r8wq\n");
    let second = terms(cx, |t| t.tabs[1].id);
    cx.update(|cx| term::shared(cx).update(cx, |t, cx| t.close(second, cx)));
    cx.run_until_parked();
    assert_eq!(terms(cx, |t| t.order().len()), 1);
    ui(cx, window, |window, cx| {
        show_tab(window, ("term-tab", 1usize), cx);
        window.click(("term-tab", 1usize), cx)
    });
    ui(cx, window, |window, cx| window.press("enter", cx));
    wait_text(cx, "q7xk2mvp-6\n");
    assert!(
        tab_text(cx, 0).contains("q7xk2mvp-6"),
        "{}",
        tab_text(cx, 0)
    );
    assert!(!tab_text(cx, 0).contains("z3r8wq"), "{}", tab_text(cx, 0));
}

#[gpui_kit::test]
fn a_half_line_waits_while_the_shell_beside_it_exits_and_closes_itself(cx: &mut TestAppContext) {
    let (window, _view) = start(cx);
    open_terminal(cx, window);
    ui(cx, window, |window, cx| {
        window.input("echo q7xk2mvp-$((7+7))", cx)
    });
    wait_text(cx, "q7xk2mvp-$((7+7))");
    add_tab(cx, window, "ターミナル");
    wait_text(cx, "$");
    let first = terms(cx, |t| t.tabs[0].id as usize);
    run(cx, window, "exit");
    wait(cx, "the shell that exited closes", |t| t.order().len() == 1);
    ui(cx, window, |window, cx| {
        show_tab(window, ("term-tab", first), cx);
        window.click(("term-tab", first), cx)
    });
    wait_text(cx, "q7xk2mvp-$((7+7))");
    ui(cx, window, |window, cx| window.press("enter", cx));
    wait_text(cx, "q7xk2mvp-14\n");
    assert!(
        tab_text(cx, 0).contains("q7xk2mvp-14"),
        "{}",
        tab_text(cx, 0)
    );
}

#[gpui_kit::test]
fn a_word_selected_in_one_tab_stays_there_while_the_other_tab_runs_and_copies_back(
    cx: &mut TestAppContext,
) {
    let (window, _view) = start(cx);
    open_terminal(cx, window);
    run(cx, window, "clear; echo copy-me-please");
    wait(cx, "copy-me-please", |t| {
        t.active_tab()
            .is_some_and(|tab| tab.terminal.snapshot().line(0) == "copy-me-please")
    });
    let area = cx
        .update_window(window, |_, window, _| window.find("term-screen").bounds())
        .unwrap();
    let shown = screen(cx);
    let cell_height = f32::from(area.size.height) / (shown.rows as f32 + 1.);
    let at = point(px(60.), px(12. + cell_height * 0.5));
    ui(cx, window, |window, cx| {
        window.click_with_options(
            "term-screen",
            gpui_kit::test::ClickOptions::new()
                .with_offset(at)
                .with_count(2),
            cx,
        );
    });
    assert_eq!(
        terms(cx, |t| t.active_tab().unwrap().terminal.selected_text()).as_deref(),
        Some("copy-me-please")
    );
    add_tab(cx, window, "ターミナル");
    wait_text(cx, "$");
    run(cx, window, "echo z3r8wq");
    wait_text(cx, "z3r8wq\n");
    assert_eq!(
        terms(cx, |t| t.active_tab().unwrap().terminal.selected_text()),
        None
    );
    ui(cx, window, |window, cx| {
        show_tab(window, ("term-tab", 1usize), cx);
        window.click(("term-tab", 1usize), cx)
    });
    assert_eq!(
        terms(cx, |t| t.active_tab().unwrap().terminal.selected_text()).as_deref(),
        Some("copy-me-please")
    );
    press(cx, window, COPY);
    let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(copied.as_deref(), Some("copy-me-please"));
}

fn keeps_the_background_menu_inside_the_round_corners_here(
    cx: &mut TestAppContext,
    spot: ShellSpot,
) {
    let (window, mut on) = shell_place(cx, spot);
    let cx = &mut on;
    add_tab(cx, window, "ターミナル");
    add_tab(cx, window, "ターミナル");
    wait_text(cx, "$");
    let label = terms(cx, |t| t.tab(2).unwrap().label());
    click(cx, window, ("term-close", 2usize));
    wait(cx, "吾輩は猫である", |t| t.background() == [2]);
    for choice in [
        malakt_mahoz::theme::Choice::Light,
        malakt_mahoz::theme::Choice::Dark,
    ] {
        ui(cx, window, |window, cx| {
            malakt_mahoz::theme::set(choice, window, cx).unwrap()
        });
        click(cx, window, "term-background");
        right_click_label(cx, window, &label);
        ui(cx, window, |window, _| {
            assert!(window.find_by_label("終了").visible());
        });
        round_corners_show_what_is_around(cx, window, &format!("{spot:?} {choice:?}"));
        press_keys(cx, window, &["escape"]);
        press_keys(cx, window, &["escape"]);
    }
}

every_shell_place!(
    every_shell_place_keeps_the_background_menu_inside_the_round_corners,
    keeps_the_background_menu_inside_the_round_corners_here
);
