#![cfg(unix)]

use std::time::Duration;

use gpui_kit::test::{ClickOptions, TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{
    point, px, size, AnyWindowHandle, AppContext, Bounds, ClipboardItem, Entity, Modifiers,
    MouseButton, Pixels, Point, ScrollDelta, Size, TestAppContext, VisualTestContext, WindowBounds,
    WindowOptions,
};
use malakt_core::{Store, TaskDraft};
use malakt_mahoz::ai::{self, ShellPlace};
use malakt_mahoz::term::{self, Terms};
use malakt_mahoz::{db, MainView};
use malakt_term::profile::Kind;
use malakt_term::{Profile, Snapshot};

fn profile(id: &str, program: &str) -> Profile {
    Profile {
        id: id.into(),
        name: id.into(),
        kind: Kind::Shell,
        program: program.into(),
        args: Vec::new(),
    }
}

fn start(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<MainView>) {
    cx.executor().allow_parking();
    std::env::set_var("PS1", "$ ");
    std::env::set_var("ENV", "");
    cx.update(|cx| {
        malakt_mahoz::init(Store::open_in_memory().unwrap(), cx);
        term::shared(cx).update(cx, |terms, cx| {
            terms.set_profiles(
                vec![profile("sh", "/bin/sh"), profile("other", "/bin/sh")],
                cx,
            )
        });
    });
    let opened = cx.update(|cx| {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: Point::default(),
                size: wide(),
            })),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| {
                let mut view = MainView::new(window, cx);
                view.motion = false;
                view
            })
        })
        .expect("ウィンドウを開く")
    });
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

fn wide() -> Size<Pixels> {
    size(px(2000.), px(1125.))
}

fn ui(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    f: impl FnOnce(&mut gpui_kit::Window, &mut gpui_kit::App),
) {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        f(window, cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
}

fn terms<R>(cx: &mut TestAppContext, f: impl FnOnce(&Terms) -> R) -> R {
    cx.update(|cx| f(term::shared(cx).read(cx)))
}

fn screen(cx: &mut TestAppContext) -> Snapshot {
    terms(cx, |t| {
        t.active_tab()
            .expect("相互の関係を支配する")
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
    panic!("の代表者がこれを行使しそ: {what}\n画面:\n{shown:?}");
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
    ui(cx, window, |window, cx| window.click("ai-toggle", cx));
    ui(cx, window, |window, cx| window.click("ai-menu", cx));
    ui(cx, window, |window, cx| {
        window.press("down", cx);
        window.press("down", cx);
        window.press("enter", cx);
    });
}

fn open_terminal(cx: &mut TestAppContext, window: AnyWindowHandle) {
    open_shell(cx, window);
    ui(cx, window, |window, cx| window.click("term-new", cx));
    wait_text(cx, "$");
    ui(cx, window, |_, _| {});
}

fn run(cx: &mut TestAppContext, window: AnyWindowHandle, line: &str) {
    ui(cx, window, |window, cx| {
        window.input(line, cx);
        window.press("enter", cx);
    });
}

#[gpui_kit::test]
fn a_terminal_opens_and_runs_what_is_typed(cx: &mut TestAppContext) {
    let (window, _view) = start(cx);
    open_shell(cx, window);
    ui(cx, window, |window, _| {
        assert!(window.find("ai-shell-prompt").visible(), "開くと AI のタブ");
        assert!(window.try_find("term-screen").is_none());
    });
    ui(cx, window, |window, cx| window.click("term-new", cx));
    assert_eq!(terms(cx, |t| t.tabs.len()), 1);
    assert_eq!(terms(cx, |t| t.tabs[0].label().to_string()), "sh");
    ui(cx, window, |window, _| {
        assert!(window.find("term-screen").visible());
        assert!(window.find(("term-tab", 1usize)).visible());
        assert!(window.try_find("ai-shell-prompt").is_none());
    });
    wait_text(cx, "$");
    run(cx, window, "echo sum-$((40+2)) れを行 ok");
    wait_text(cx, "sum-42 れを行 ok");
}

#[gpui_kit::test]
fn keys_go_to_the_program_not_to_the_app(cx: &mut TestAppContext) {
    let (window, view) = start(cx);
    open_terminal(cx, window);
    run(cx, window, "sleep 60 && echo not-reached");
    ui(cx, window, |window, cx| window.press("ctrl-c", cx));
    run(cx, window, "echo after-$((1+1))");
    wait_text(cx, "after-2");
    assert!(!has_line(cx, "not-reached"));
    run(cx, window, "echo first; cat -v");
    wait_text(cx, "cat -v\nfirst");
    ui(cx, window, |window, cx| {
        window.press("escape", cx);
        window.press("up", cx);
        window.press("ctrl-j", cx);
    });
    cx.update(|cx| assert!(view.read(cx).ai_open, "Ctrl+J のために諸国民との協"));
    ui(cx, window, |window, _| {
        assert!(window.find("term-screen").visible());
    });
    wait(cx, "cat が ^[^[[A を出す", |t| {
        t.active_tab().is_some_and(|tab| {
            let text = tab.terminal.snapshot().text();
            text.matches("^[^[[A").count() >= 2
        })
    });
    ui(cx, window, |window, cx| window.press("ctrl-d", cx));
    run(cx, window, "echo ok-$((5+5))");
    wait_text(cx, "ok-10");
    ui(cx, window, |window, cx| window.press("ctrl-d", cx));
    wait(cx, "タブが閉じる", |t| t.tabs.is_empty());
    ui(cx, window, |window, _| {
        assert!(window.find("ai-shell-prompt").visible());
    });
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
    wait(cx, "て自由の", |t| {
        t.active_tab().is_some_and(|tab| tab.terminal.alt_screen())
    });
    let shown = screen(cx);
    assert_eq!(shown.line(0), "TUI");
    assert_eq!(shown.cells[0].fg, 0xff8000, "TrueColor の色");
    assert!(!shown.text().contains("before"));
    ui(cx, window, |window, cx| window.press("enter", cx));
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
        assert!(started.elapsed().as_secs() < 10, "代表者を通じて行動しわ");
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
        assert!(started.elapsed().as_secs() < 10, "れに反する一切の憲法法");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[gpui_kit::test]
fn shells_are_chosen_and_tabs_switch_and_close(cx: &mut TestAppContext) {
    let (window, _view) = start(cx);
    open_terminal(cx, window);
    run(cx, window, "echo one");
    wait_text(cx, "one\n");
    ui(cx, window, |window, cx| window.click("term-shells", cx));
    ui(cx, window, |window, cx| {
        window.press("down", cx);
        window.press("down", cx);
        window.press("enter", cx);
    });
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
    ui(cx, window, |window, cx| window.click("term-new", cx));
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
    ui(cx, window, |window, cx| window.click("term-tab-ai", cx));
    assert_eq!(terms(cx, |t| t.active), None);
    ui(cx, window, |window, _| {
        assert!(window.find("ai-shell-prompt").visible());
        assert!(window.try_find("term-screen").is_none());
    });
    ui(cx, window, |window, cx| {
        show_tab(window, ("term-tab", 2usize), cx);
        window.click(("term-tab", 2usize), cx)
    });
    ui(cx, window, |window, cx| {
        window.click(("term-close", 2usize), cx)
    });
    assert_eq!(
        terms(cx, |t| t.tabs.iter().map(|tab| tab.id).collect::<Vec<_>>()),
        [1, 3]
    );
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
    assert_eq!(terms(cx, |t| t.active), Some(3), "に諸国民との協和による");
}

#[gpui_kit::test]
fn a_failed_shell_stays_and_a_finished_one_closes(cx: &mut TestAppContext) {
    let (window, _view) = start(cx);
    open_terminal(cx, window);
    run(cx, window, "echo last-words; exit 3");
    wait(cx, "確定するそもそも", |t| {
        t.tabs[0].exit == Some(Some(3))
    });
    ui(cx, window, |window, _| {
        assert!(window.find("term-exit").visible());
    });
    for _ in 0..500 {
        if has_line(cx, "last-words") {
            break;
        }
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(has_line(cx, "last-words"), "{:?}", screen(cx).text());
    ui(cx, window, |window, cx| {
        window.click(("term-close", 1usize), cx)
    });
    ui(cx, window, |window, cx| window.click("term-new", cx));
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
        ui(cx, window, |window, cx| window.click("term-new", cx));
    }
    assert_eq!(terms(cx, |t| t.tabs.len()), MANY);
    assert!(terms(cx, |t| t.error.clone()).is_none());
    ui(cx, window, |window, _| {
        assert!(window.try_find("term-error").is_none());
    });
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
    ui(cx, window, |window, cx| window.click("term-new", cx));
    wait(cx, "権が国民に", |t| {
        t.error.is_some() || t.tabs.first().is_some_and(|tab| tab.exit.is_some())
    });
    ui(cx, window, |window, _| {
        let reported =
            window.try_find("term-error").is_some() || window.try_find("term-exit").is_some();
        assert!(reported, "は人類普遍の原理");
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
            let draft = TaskDraft {
                title: "協和による".into(),
                ..Default::default()
            };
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
            .expect("も国政は国民の厳粛な信託に");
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
    ui(cx, window, |window, cx| window.click("task-terminal", cx));
    cx.update(|cx| {
        assert!(view.read(cx).ai_open);
        assert_eq!(ai::shared(cx).read(cx).shell_place, ShellPlace::Docked);
    });
    assert_eq!(terms(cx, |t| t.tabs[0].label().to_string()), "協和による");
    wait_text(cx, "$");
    ui(cx, window, |window, _| {
        assert!(window.find("term-screen").visible());
    });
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
    wait_text(cx, &format!("[協和による][仕事][{task}]"));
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
    ui(cx, window, |window, cx| {
        assert!(window.find("ai-chat").visible());
        window.click("ai-shell-wide", cx);
    });
    ui(cx, window, |window, _| {
        assert!(
            window.try_find("ai-chat").is_none(),
            "ものであつてその権威は国"
        );
    });
    let after = screen(cx);
    assert!(after.cols > before.cols || after.rows > before.rows);
    run(cx, window, "stty size");
    wait_text(cx, &format!("{} {}", after.rows, after.cols));
    ui(cx, window, |window, cx| window.click("ai-shell-wide", cx));
    ui(cx, window, |window, _| {
        assert!(window.find("ai-chat").visible());
    });
    let back = screen(cx);
    assert_eq!((back.cols, back.rows), (before.cols, before.rows));
}

#[gpui_kit::test]
fn text_is_selected_copied_pasted_and_scrolled(cx: &mut TestAppContext) {
    let (window, _view) = start(cx);
    open_terminal(cx, window);
    run(cx, window, "clear; echo copy-me-please");
    wait(cx, "よつ", |t| {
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
    ui(cx, window, |window, cx| window.press(COPY, cx));
    let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(copied.as_deref(), Some("copy-me-please"));
    cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string("echo pasted-$((2*3))".into())));
    ui(cx, window, |window, cx| {
        window.press(PASTE, cx);
        window.press("enter", cx);
    });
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
    ui(cx, window, |window, cx| window.input("x", cx));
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
    assert!(history > 0, "政府の行為によつ");
    assert_eq!(screen(cx).offset, 0);
    let bar = gpui_kit::VisualTestContext::from_window(window, cx)
        .debug_bounds("scrollbar-term")
        .expect("保持しようと決意した");
    let area = cx
        .update_window(window, |_, window, _| window.find("term-screen").bounds())
        .unwrap();
    assert!(area.contains(&bar.center()), "憲法法令及び詔勅を排除する日");
    let x = bar.right() - px(6.);
    ui(cx, window, |window, cx| {
        window.drag(
            point(x, bar.bottom() - px(12.)),
            point(x, bar.top() - px(200.)),
            cx,
        );
    });
    let top = screen(cx);
    assert_eq!(top.offset, top.history, "つてその権威は国民に由");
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
    let (cols, rows) = terms(cx, |t| t.place).expect("切の憲法法令及び");
    assert_ne!(
        (cols, rows),
        (80, 24),
        "る一切の憲法法令及び詔勅を、標準の 80x24 てその権威は国民に"
    );
    ui(cx, window, |window, cx| window.click("ai-toggle", cx));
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

    ui(cx, window, |window, cx| window.input("cat ", cx));
    let pane = cx.update(|cx| {
        let pane = view.read(cx).ai_pane.clone().expect("人類普遍の原理であり");
        pane.read(cx).term_pane()
    });
    ui(cx, window, |window, cx| {
        pane.update(cx, |pane, cx| {
            pane.drop_paths(&[image.clone(), note.clone()], window, cx)
        });
    });
    wait_text(cx, "my photo.png' ");
    ui(cx, window, |window, cx| window.press("enter", cx));
    wait_text(cx, "PNG-OK\nTXT-OK\n");
}

#[gpui_kit::test]
fn the_mcp_button_types_the_command_and_registers_cursor(cx: &mut TestAppContext) {
    let (window, _view) = start(cx);
    open_shell(cx, window);
    ui(cx, window, |window, _| {
        assert!(window.try_find("term-mcp").is_none());
    });
    ui(cx, window, |window, cx| window.click("term-new", cx));
    wait_text(cx, "$");
    ui(cx, window, |_, _| {});

    ui(cx, window, |window, cx| window.click("term-mcp", cx));
    ui(cx, window, |window, cx| {
        window.press("down", cx);
        window.press("enter", cx);
    });
    wait(cx, "た国会における", |t| {
        t.active_tab().is_some_and(|tab| {
            tab.terminal
                .snapshot()
                .text()
                .replace('\n', "")
                .contains("$ claude mcp add --scope user malakt-mahoz -- \"$MALAKT_MAHOZ_BIN\" mcp")
        })
    });
    ui(cx, window, |window, cx| window.press("ctrl-u", cx));

    let home = tempfile::tempdir().unwrap();
    cx.update(|cx| {
        term::shared(cx).update(cx, |terms, _| {
            terms.cursor_home = Some(home.path().to_owned())
        })
    });
    let pick_cursor = |cx: &mut TestAppContext| {
        ui(cx, window, |window, cx| window.click("term-mcp", cx));
        ui(cx, window, |window, cx| {
            window.press("down", cx);
            window.press("down", cx);
            window.press("down", cx);
            window.press("enter", cx);
        });
    };
    pick_cursor(cx);
    wait(cx, "Cursor 信義に信頼し", |t| t.error.is_some());
    assert_eq!(
        terms(cx, |t| t.error.clone()).unwrap().to_string(),
        "Cursor のフォルダー（~/.cursor）が見つかりません。"
    );

    std::fs::create_dir(home.path().join(".cursor")).unwrap();
    pick_cursor(cx);
    wait(cx, "果とわが国全", |t| t.notice.is_some());
    assert_eq!(
        terms(cx, |t| t.notice.clone()).unwrap().to_string(),
        "Cursor に登録しました。"
    );
    let saved = std::fs::read_to_string(home.path().join(".cursor/mcp.json")).unwrap();
    let saved: serde_json::Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(saved["mcpServers"]["malakt-mahoz"]["args"][0], "mcp");
    ui(cx, window, |window, cx| {
        window.click("term-error-close", cx)
    });
    assert!(terms(cx, |t| t.notice.is_none() && t.error.is_none()));

    pick_cursor(cx);
    wait(cx, "することを宣言し", |t| t.notice.is_some());
    cx.executor().advance_clock(malakt_mahoz::NOTICE_LIFE);
    cx.run_until_parked();
    assert!(terms(cx, |t| t.notice_closing && t.notice.is_some()));
    cx.executor().advance_clock(malakt_mahoz::NOTICE_FADE);
    cx.run_until_parked();
    assert!(terms(cx, |t| t.notice.is_none()));

    std::fs::remove_dir_all(home.path().join(".cursor")).unwrap();
    pick_cursor(cx);
    wait(cx, "Cursor 信義に信頼し", |t| t.error.is_some());
    cx.executor()
        .advance_clock(malakt_mahoz::NOTICE_LIFE - std::time::Duration::from_secs(1));
    cx.run_until_parked();
    assert!(terms(cx, |t| !t.notice_closing && t.error.is_some()));
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    assert!(terms(cx, |t| t.notice_closing && t.error.is_some()));
    cx.executor().advance_clock(malakt_mahoz::NOTICE_FADE);
    cx.run_until_parked();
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
    wait(cx, "に諸国民との協和", |t| {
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
        "保し政府の行為によつて"
    );
}

#[gpui_kit::test]
fn the_terminal_keeps_running_in_its_own_window(cx: &mut TestAppContext) {
    let (window, _view) = start(cx);
    open_terminal(cx, window);
    run(cx, window, "echo docked");
    wait_text(cx, "docked\n");
    ui(cx, window, |window, cx| window.click("ai-shell-detach", cx));
    let shell_window = match cx.update(|cx| ai::shared(cx).read(cx).shell_place) {
        ShellPlace::Window(handle) => cx
            .update(|cx| malakt_mahoz::ipc::local_window(handle, cx))
            .expect("ことを宣言しこの憲法を確定する"),
        other => panic!("することを宣言しこの憲法を: {other:?}"),
    };
    ui(cx, shell_window, |window, cx| {
        assert!(window.find("term-screen").visible());
        window.click_with_modifiers("term-screen", Modifiers::shift(), cx);
    });
    assert!(screen(cx).text().contains("docked\n"));
    run(cx, shell_window, "echo window-$((3+4))");
    wait_text(cx, "window-7");
    ui(cx, shell_window, |window, cx| window.click("term-new", cx));
    assert_eq!(terms(cx, |t| t.tabs.len()), 2);
    ui(cx, shell_window, |window, cx| {
        window.click(("term-close", 2usize), cx)
    });
    assert_eq!(terms(cx, |t| t.active), Some(1));
    ui(cx, shell_window, |window, cx| {
        window.click("ai-shell-attach", cx)
    });
    ui(cx, window, |window, _| {
        assert!(window.find("term-screen").visible());
    });
    assert!(screen(cx).text().contains("window-7"));
}

#[gpui_kit::test]
fn the_shell_window_is_named_after_its_tab_and_tabs_close_on_middle_click(cx: &mut TestAppContext) {
    let (window, _view) = start(cx);
    open_terminal(cx, window);
    ui(cx, window, |window, cx| window.click("ai-shell-detach", cx));
    let shell_window = match cx.update(|cx| ai::shared(cx).read(cx).shell_place) {
        ShellPlace::Window(handle) => cx
            .update(|cx| malakt_mahoz::ipc::local_window(handle, cx))
            .expect("ことを宣言しこの憲法を確定する"),
        other => panic!("することを宣言しこの憲法を: {other:?}"),
    };
    let title = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        VisualTestContext::from_window(shell_window, cx).window_title()
    };
    ui(cx, shell_window, |_, _| {});
    assert_eq!(title(cx).as_deref(), Some("sh - Malakt Mahoz"));
    ui(cx, shell_window, |window, cx| {
        window.click("term-tab-ai", cx)
    });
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
    wait(cx, "タブが閉じる", |t| t.tabs.is_empty());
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
        assert!(on, "るこれは人類普遍の原理でありこの憲: {what}");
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
    ui(cx, window, |window, cx| window.click("term-new", cx));
    focused(cx, "second tab");
    run(cx, window, "exit");
    wait(cx, "閉じる", |t| t.tabs.len() == 1);
    focused(cx, "after exit of second");
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let ws = db.store.create_workspace(None, "w").unwrap();
            db.store
                .create_task(
                    Some(&ws.id),
                    &TaskDraft {
                        title: "t".into(),
                        ..Default::default()
                    },
                )
                .unwrap();
            cx.notify();
        })
    });
    focused(cx, "db change");
    ui(cx, window, |window, cx| window.click("term-shells", cx));
    ui(cx, window, |window, cx| window.press("escape", cx));
    focused(cx, "menu dismissed");
    ui(cx, window, |window, cx| window.click("term-mcp", cx));
    ui(cx, window, |window, cx| {
        window.press("down", cx);
        window.press("enter", cx);
    });
    focused(cx, "mcp typed");
    ui(cx, window, |window, cx| window.press("ctrl-u", cx));
    ui(cx, window, |window, cx| window.click("ai-shell-wide", cx));
    focused(cx, "wide");
    ui(cx, window, |window, cx| window.click("ai-shell-wide", cx));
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
    ui(cx, window, |window, cx| window.press(new_tab, cx));
    assert_eq!(terms(cx, |t| t.tabs.len()), 2);
    assert_eq!(terms(cx, |t| t.active), Some(2));
    wait_text(cx, "$");
    run(cx, window, "echo two");
    wait_text(cx, "two\n");
    ui(cx, window, |window, cx| window.press("ctrl-tab", cx));
    assert_eq!(terms(cx, |t| t.active), None);
    ui(cx, window, |window, cx| window.press("ctrl-shift-tab", cx));
    assert_eq!(terms(cx, |t| t.active), Some(2));
    ui(cx, window, |window, cx| window.press("ctrl-shift-tab", cx));
    assert_eq!(terms(cx, |t| t.active), Some(1));
    ui(cx, window, |window, cx| window.press(close_tab, cx));
    assert_eq!(
        terms(cx, |t| t.tabs.iter().map(|tab| tab.id).collect::<Vec<_>>()),
        [2]
    );
    assert_eq!(terms(cx, |t| t.active), Some(2));
    cx.update_window(window, |_, window, _| window.activate_window())
        .unwrap();
    #[cfg(target_os = "macos")]
    let fullscreen = "ctrl-cmd-f";
    #[cfg(not(target_os = "macos"))]
    let fullscreen = "f11";
    ui(cx, window, |window, cx| window.press(fullscreen, cx));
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
    wait(cx, "確定するそもそも", |t| {
        t.tabs[0].exit == Some(Some(3))
    });
    assert!(!terms(cx, |t| t.tabs[0].retrying));
    ui(cx, window, |window, cx| {
        assert!(window.find("term-exit").visible());
        assert!(window.find("term-restart").visible());
        window.input("す", cx);
    });
    ui(cx, window, |window, cx| window.press("enter", cx));
    wait(cx, "の厳粛な信", |t| t.tabs[0].exit.is_none());
    wait_text(cx, "$");
    assert_eq!(terms(cx, |t| (t.tabs.len(), t.tabs[0].id)), (1, 1));
    ui(cx, window, |window, _| {
        assert!(window.try_find("term-exit").is_none());
    });
    run(cx, window, "echo dir=$(pwd)");
    wait(cx, "の福利は国民がこれを享", |t| {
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
    wait(cx, "確定するそもそも", |t| {
        t.tabs[0].exit == Some(Some(4))
    });
    ui(cx, window, |window, cx| window.click("term-restart", cx));
    wait(cx, "れを享受するこれは", |t| {
        t.tabs[0].exit.is_none()
    });
    wait_text(cx, "$");
    run(cx, window, "echo after-$((2+3))");
    wait_text(cx, "after-5");

    pick_from_menu(cx, window, ("term-tab", 1usize), "再起動");
    wait(cx, "も国政は国民の厳粛な信", |t| {
        !t.tabs[0].terminal.snapshot().text().contains("after-5")
    });
    wait_text(cx, "$");
    run(cx, window, "echo again-$((3+4))");
    wait_text(cx, "again-7");
    assert_eq!(terms(cx, |t| t.tabs.len()), 1);

    pick_from_menu(cx, window, ("term-tab", 1usize), "タブを閉じる");
    wait(cx, "タブが閉じる", |t| t.tabs.is_empty());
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
    ui(cx, window, |window, cx| window.click("term-new", cx));
    let runs = || {
        std::fs::read_to_string(&log)
            .unwrap_or_default()
            .lines()
            .count() as u32
    };
    let mut wait_for = term::RETRY_WAIT;
    for n in 1..=term::RETRIES {
        wait(cx, "がこれを享", |t| t.tabs[0].exit == Some(Some(7)));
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
        wait(cx, "の厳粛な信", |_| runs() == n + 1);
        wait_for *= 2;
    }
    wait(cx, "がこれを享", |t| t.tabs[0].exit == Some(Some(7)));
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
    ui(cx, window, |window, cx| window.click("term-restart", cx));
    wait_text(cx, "$");
    assert!(terms(cx, |t| t.tabs[0].exit.is_none()));
    run(cx, window, "echo up-$((1+1))");
    wait_text(cx, "up-2");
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
    ui(cx, window, |window, cx| window.click("term-new", cx));
    wait(cx, "がこれを享", |t| t.tabs[0].exit == Some(Some(9)));
    ui(cx, window, |window, cx| {
        window.click(("term-close", 1usize), cx)
    });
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
            ui(cx, window, |window, cx| window.click("ai-shell-detach", cx));
            match cx.update(|cx| ai::shared(cx).read(cx).shell_place) {
                ShellPlace::Window(handle) => cx
                    .update(|cx| malakt_mahoz::ipc::local_window(handle, cx))
                    .expect("ことを宣言しこの憲法を確定する"),
                other => panic!("することを宣言しこの憲法を: {other:?}"),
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

fn a_shell_works_here(cx: &mut TestAppContext, spot: ShellSpot) {
    let (window, mut on) = shell_place(cx, spot);
    let cx = &mut on;
    ui(cx, window, |window, cx| window.click("term-new", cx));
    assert_eq!(terms(cx, |t| t.tabs.len()), 1);
    wait_text(cx, "$");
    ui(cx, window, |window, cx| {
        assert!(window.find("term-screen").visible());
        window.click_with_modifiers("term-screen", Modifiers::shift(), cx);
    });
    run(cx, window, "echo here-$((2+3))");
    wait_text(cx, "here-5");

    run(cx, window, "exit 3");
    wait(cx, "確定するそもそも", |t| {
        t.tabs[0].exit == Some(Some(3))
    });
    ui(cx, window, |window, cx| window.click("term-restart", cx));
    wait(cx, "の厳粛な信", |t| t.tabs[0].exit.is_none());
    assert_eq!(terms(cx, |t| t.tabs.len()), 1);

    ui(cx, window, |window, cx| window.click("term-new", cx));
    assert_eq!(terms(cx, |t| t.tabs.len()), 2);
    ui(cx, window, |window, cx| {
        window.click(("term-close", 2usize), cx)
    });
    wait(cx, "タブが閉じる", |t| t.tabs.len() == 1);
}
every_shell_place!(
    every_shell_place_opens_runs_restarts_and_closes,
    a_shell_works_here
);

fn start_child(a: &mut TestAppContext, b: &mut TestAppContext) -> AnyWindowHandle {
    let ((to_child, parent_in), (to_parent, child_in)) = malakt_mahoz::ipc::wire::pair();
    let me = a.update(|cx| malakt_mahoz::ipc::add_child(to_child, parent_in, cx));
    b.update(|cx| malakt_mahoz::ipc::attach_parent(to_parent, child_in, me, |_| {}, cx));
    let (window, _) = start(b);
    pump(a, b);
    window
}

fn pump(a: &mut TestAppContext, b: &mut TestAppContext) {
    for _ in 0..4 {
        a.run_until_parked();
        b.run_until_parked();
    }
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
        "の代表者がこれを行使しそ: {what}\n係を支:\n{:?}\nの公:\n{:?}",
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
    assert_eq!(windows.len(), before + 1, "われらの子孫のために");
    let window = *windows.last().unwrap();
    let child = b.update(|cx| malakt_mahoz::ipc::here(cx));
    for cx in [&mut *a, &mut *b] {
        let place = cx.update(|cx| ai::shared(cx).read(cx).shell_place);
        assert!(
            matches!(place, ShellPlace::Window(w) if w.proc == child),
            "諸国民との協和による成果: {place:?}"
        );
    }
    ui_in(a, b, window, |window, cx| window.click("term-new", cx));
    wait_two(a, b, "わが国全土にわたつて", |owner, mirror| {
        owner.tabs.len() == 1 && active_text(mirror).contains('$')
    });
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
    ui_in(a, b, window, |window, cx| window.click("ai-toggle", cx));
    ui_in(a, b, window, |window, cx| window.click("ai-menu", cx));
    ui_in(a, b, window, |window, cx| {
        window.press("down", cx);
        window.press("down", cx);
        window.press("enter", cx);
    });
    ui_in(a, b, window, |window, cx| window.click("term-new", cx));
    wait_two(a, b, "国民に由来し", |owner, mirror| {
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
        "その福利は国民がこれを享受する",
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
    ui_in(a, b, window, |window, cx| window.click("ai-toggle", cx));
    ui_in(a, b, window, |window, cx| window.click("ai-menu", cx));
    ui_in(a, b, window, |window, cx| {
        window.press("down", cx);
        window.press("down", cx);
        window.press("enter", cx);
    });
    ui_in(a, b, window, |window, cx| window.click("term-new", cx));
    wait_two(
        a,
        b,
        "あつてその権威は国民に由",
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
    run(b, window, "echo here-$((2+3)) れを行");
    wait_two(
        a,
        b,
        "人間相互の関係を支配する崇高な理、存を保持し",
        |owner, mirror| {
            active_text(owner).contains("here-5 れを行")
                && active_text(mirror).contains("here-5 れを行")
        },
    );
    let place = terms(b, |t| t.place).expect("人間相互の関係を支配する");
    wait_two(a, b, "表者を通じて行", |owner, mirror| {
        owner.tabs[0].terminal.size() == place && mirror.tabs[0].terminal.snapshot().cols == place.0
    });
    run(b, window, "stty size");
    let size = format!("{} {}", place.1, place.0);
    wait_two(
        a,
        b,
        "憲法法令及び詔勅を排除する",
        |_, mirror| active_text(mirror).contains(&size),
    );
    wait_two(a, b, "諸国民との協", |owner, mirror| {
        owner.tabs[0].terminal.snapshot() == mirror.tabs[0].terminal.snapshot()
    });

    run(b, window, "exit 3");
    wait_two(a, b, "確定するそもそも", |owner, mirror| {
        owner.tabs[0].exit == Some(Some(3)) && mirror.tabs[0].exit == Some(Some(3))
    });
    ui_in(a, b, window, |window, cx| window.click("term-restart", cx));
    wait_two(
        a,
        b,
        "その権威は国民に由来しそ",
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
        "よつて再び戦争の惨禍が起るこ",
        |_, mirror| active_text(mirror).contains("again-2"),
    );

    ui_in(a, b, window, |window, cx| window.click("term-new", cx));
    wait_two(a, b, "高な理想を深", |owner, mirror| {
        owner.tabs.len() == 2 && mirror.tabs.len() == 2
    });
    ui_in(a, b, window, |window, cx| {
        window.click(("term-close", 2usize), cx)
    });
    wait_two(a, b, "タブが閉じる", |owner, mirror| {
        owner.tabs.len() == 1 && mirror.tabs.len() == 1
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
    ui(cx, window, |window, cx| window.click("term-new", cx));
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
    wait(cx, "われらとわれらの子孫のために", |t| {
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
    ui(cx, window, |window, cx| window.click("term-tab-ai", cx));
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
    let id = opened.expect("わが国全土にわたつて自由のもたらす恵沢を確保し");
    assert_eq!(terms(cx, |t| t.active), Some(id));
    wait(
        cx,
        "ここに主権が国民に存することを宣言し",
        |t| {
            t.active_tab().is_some_and(|tab| {
                tab.terminal
                    .snapshot()
                    .text()
                    .lines()
                    .any(|l| l == "--resume q7xk2mvp")
            })
        },
    );
    ui(cx, window, |_, _| {});
    ui(cx, window, |window, cx| {
        window.click_with_modifiers("term-screen", Modifiers::shift(), cx);
    });
    run(cx, window, "pwd");
    let here = dir.path().canonicalize().unwrap().display().to_string();
    wait_text(cx, &here);
    run(cx, window, "exit 5");
    wait(cx, "この憲法を確定する", |t| {
        t.tab(id).is_some_and(|tab| tab.exit == Some(Some(5)))
    });
    ui(cx, window, |window, cx| window.click("term-restart", cx));
    wait(cx, "そもそも国政は", |t| {
        t.tab(id).is_some_and(|tab| {
            tab.exit.is_none()
                && tab
                    .terminal
                    .snapshot()
                    .text()
                    .lines()
                    .filter(|l| *l == "--resume q7xk2mvp")
                    .count()
                    >= 1
        })
    });
}

#[gpui_kit::test]
fn a_link_in_the_output_opens_with_the_link_key(cx: &mut TestAppContext) {
    let (window, _view) = start(cx);
    open_terminal(cx, window);
    run(cx, window, "clear; echo https://ij8nrifm.example/q7xk2mvp");
    wait(cx, "国民の厳粛な信託によるもの", |t| {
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
    ui_in(a, b, window, |window, cx| window.click("ai-toggle", cx));
    ui_in(a, b, window, |window, cx| window.click("ai-menu", cx));
    ui_in(a, b, window, |window, cx| {
        window.press("down", cx);
        window.press("down", cx);
        window.press("enter", cx);
    });
    ui_in(a, b, window, |window, cx| window.click("term-new", cx));
    wait_two(
        a,
        b,
        "その権力は国民の代表者がこれを行使し",
        |owner, mirror| owner.tabs.len() == 1 && active_text(mirror).contains('$'),
    );
    ui_in(a, b, window, |window, cx| window.click("term-new", cx));
    wait_two(
        a,
        b,
        "その福利は国民がこれを享受する",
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
        "これは人類普遍の原理であり",
        |owner, mirror| owner.active == Some(1) && mirror.active == Some(1),
    );
    ui_in(a, b, window, |window, cx| window.press("ctrl-tab", cx));
    wait_two(a, b, "この憲法は", |owner, mirror| {
        owner.active == Some(2) && mirror.active == Some(2)
    });
    #[cfg(not(target_os = "macos"))]
    ui_in(a, b, window, |window, cx| window.press("ctrl-alt-2", cx));
    #[cfg(not(target_os = "macos"))]
    wait_two(
        a,
        b,
        "かかる原理に基くものである",
        |owner, mirror| owner.active == Some(1) && mirror.active == Some(1),
    );
    #[cfg(not(target_os = "macos"))]
    ui_in(a, b, window, |window, cx| window.press("ctrl-alt-1", cx));
    #[cfg(not(target_os = "macos"))]
    wait_two(
        a,
        b,
        "一切の憲法、法令及び詔勅を排除する",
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
    ui(cx, window, |window, cx| window.press("enter", cx));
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
    ui(cx, window, |window, _| {
        assert!(window.find("term-screen").visible())
    });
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
