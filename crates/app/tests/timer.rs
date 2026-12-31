mod common;
use common::*;

use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{px, AnyWindowHandle, AppContext, Entity, Modifiers, MouseButton, TestAppContext};
use malakt_core::timer::{Mode, Op, Run};
use malakt_core::Store;
use malakt_mahoz::timer;
use malakt_mahoz::{db, MainView, Modal};

fn start(cx: &mut TestAppContext) {
    let store = Store::open_in_memory().unwrap();
    cx.update(|cx| malakt_mahoz::init(store, cx));
}

fn open(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<MainView>) {
    common::open(cx, win(1280., 800.))
}

fn state(cx: &mut TestAppContext) -> malakt_core::timer::Timer {
    cx.update(|cx| timer::shared(cx).read(cx).timer.clone())
}

fn time(cx: &mut TestAppContext, window: AnyWindowHandle) -> String {
    let mut text = String::new();
    ui(cx, window, |window, _| {
        text = window
            .find("timer-time")
            .label()
            .unwrap_or_default()
            .to_owned()
    });
    text
}

fn rewind(cx: &mut TestAppContext, ms: i64) {
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let mut t = db.store.timer_state().unwrap();
            t.since = t.since.map(|since| since - ms);
            let text = serde_json::to_string(&t).unwrap();
            db.store
                .set_setting(malakt_core::timer::STATE_KEY, Some(&text))
                .unwrap();
            cx.notify();
        })
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
fn opens_from_the_new_window_menu(cx: &mut TestAppContext) {
    start(cx);
    let (window, _) = open(cx);
    assert!(!found(cx, window, "timer-toggle"));
    let mut at = None;
    ui(cx, window, |window, _| {
        let menu = window.find("toggle-sidebar").bounds();
        at = Some(menu.center() + gpui_kit::point(px(300.), px(0.)));
    });
    let at = at.unwrap();
    let mut v = gpui_kit::VisualTestContext::from_window(window, cx);
    v.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
    v.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
    v.run_until_parked();
    pick(cx, window, "新しいウィンドウ");
    pick(cx, window, "タイマー");
    let opened = cx
        .update(|cx| timer::window(cx))
        .expect("タイマーのウィンドウが開く");
    assert_eq!(time(cx, opened), "05:00");
    let count = cx.update(|cx| cx.windows().len());
    cx.update(|cx| timer::open(cx).unwrap());
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows().len()), count);
    cx.update(|cx| {
        assert!(db::shared(cx)
            .read(cx)
            .store
            .setting("timer.open")
            .unwrap()
            .is_some())
    });
}

#[gpui_kit::test]
fn the_countdown_ends_with_a_notice(cx: &mut TestAppContext) {
    start(cx);
    let (main, view) = open(cx);
    let window = cx.update(|cx| timer::open(cx).unwrap());
    cx.run_until_parked();

    click(cx, window, ("timer-preset", 0usize));
    assert_eq!(time(cx, window), "01:00");
    click(cx, window, "timer-toggle");
    assert_eq!(state(cx).run(), Run::Running);
    press(cx, window, "space");
    assert_eq!(state(cx).run(), Run::Paused);
    press(cx, window, "space");
    assert_eq!(state(cx).run(), Run::Running);
    assert!(cx.shown_system_notifications().is_empty());

    rewind(cx, 60_000);
    assert_eq!(state(cx).run(), Run::Done);
    assert_eq!(time(cx, window), "00:00");
    ui(cx, window, |window, _| {
        assert_eq!(window.find("timer-status").label(), Some("終わりました"));
    });
    let shown = cx.shown_system_notifications();
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].title.as_ref(), "タイマーが終わりました");
    cx.update(|cx| assert_eq!(view.read(cx).unread_notices, 1));
    rewind(cx, 0);
    assert_eq!(cx.shown_system_notifications().len(), 1);

    click(cx, main, "open-notices");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Notices));
    cx.update(|cx| {
        let notice = &view.read(cx).notices[0];
        assert_eq!(notice.headline(), "タイマーが終わりました");
        assert_eq!(notice.excerpt, "1 分");
    });
    click(cx, main, ("notice", 0usize));
    cx.update(|cx| {
        assert_eq!(view.read(cx).unread_notices, 0);
        assert_eq!(view.read(cx).modal, Modal::None);
    });

    click(cx, window, "timer-toggle");
    assert_eq!(state(cx).run(), Run::Running);
    click(cx, window, "timer-reset");
    assert_eq!(
        (state(cx).run(), time(cx, window)),
        (Run::Ready, "01:00".into())
    );
}

#[gpui_kit::test]
fn the_length_is_typed_in_place(cx: &mut TestAppContext) {
    start(cx);
    open(cx);
    let window = cx.update(|cx| timer::open(cx).unwrap());
    cx.run_until_parked();

    click(cx, window, "timer-time");
    ui(cx, window, |window, cx| {
        assert!(window.try_find("timer-input").is_some());
        window.input("1:30", cx);
        window.press("enter", cx);
    });
    assert_eq!(state(cx).length, 90);
    assert_eq!(time(cx, window), "01:30");

    click(cx, window, "timer-time");
    input_and_press(cx, window, "10", "escape");
    assert!(!found(cx, window, "timer-input"));
    assert_eq!(state(cx).length, 90);

    click(cx, window, "timer-time");
    input_and_press(cx, window, "2分30秒", "enter");
    assert_eq!(state(cx).length, 150);

    click(cx, window, "timer-time");
    input_and_press(cx, window, "あとで", "enter");
    ui(cx, window, |window, _| {
        let text = window
            .find("timer-error")
            .label()
            .unwrap_or_default()
            .to_owned();
        assert!(text.contains("時間を読めませんでした"), "{text}");
    });
    assert_eq!(state(cx).length, 150);
    press(cx, window, "escape");
    assert!(!found(cx, window, "timer-error"));

    click(cx, window, "timer-add");
    assert_eq!(state(cx).length, 210);
}

#[gpui_kit::test]
fn the_stopwatch_and_the_ai_tools(cx: &mut TestAppContext) {
    start(cx);
    open(cx);
    let window = cx.update(|cx| timer::open(cx).unwrap());
    cx.run_until_parked();

    click(cx, window, "timer-stopwatch");
    assert_eq!(state(cx).mode, Mode::Stopwatch);
    assert_eq!(time(cx, window), "00:00");
    ui(cx, window, |window, _| {
        assert!(window.try_find("timer-add").is_none());
        assert!(window.try_find("timer-presets").is_none());
    });
    click(cx, window, "timer-toggle");
    rewind(cx, 65_000);
    assert_eq!(time(cx, window), "01:05");
    click(cx, window, "timer-countdown");
    assert_eq!(
        (state(cx).mode, state(cx).run()),
        (Mode::Countdown, Run::Ready)
    );

    let run = |cx: &mut TestAppContext, name: &str, args: serde_json::Value| -> serde_json::Value {
        let text = cx.update(|cx| {
            db::shared(cx).update(cx, |db, cx| {
                let out = malakt_ai::tools::execute(&mut db.store, None, name, &args).unwrap();
                cx.notify();
                out
            })
        });
        cx.run_until_parked();
        serde_json::from_str(&text).unwrap()
    };
    let got = run(
        cx,
        "timer",
        serde_json::json!({"action": "start", "text": "2分"}),
    );
    assert_eq!(got["run"], "running");
    assert_eq!(got["length_seconds"], 120);
    assert_eq!(state(cx).run(), Run::Running);
    ui(cx, window, |window, _| {
        assert_eq!(window.find("timer-toggle").label(), Some("一時停止"));
    });
    run(
        cx,
        "timer",
        serde_json::json!({"action": "add", "seconds": 60}),
    );
    assert_eq!(state(cx).length, 180);
    run(cx, "timer", serde_json::json!({"action": "pause"}));
    assert_eq!(state(cx).run(), Run::Paused);
    let got = run(cx, "get_timer", serde_json::json!({}));
    assert_eq!(got["run"], "paused");
    assert_eq!(got["mode"], "countdown");
    let got = run(
        cx,
        "timer",
        serde_json::json!({"action": "set", "mode": "stopwatch"}),
    );
    assert_eq!(got["mode"], "stopwatch");
    assert_eq!(got["shown_text"], "00:00");
    let got = run(
        cx,
        "timer",
        serde_json::json!({"action": "start", "seconds": 90}),
    );
    assert_eq!(
        (
            got["mode"].as_str(),
            got["run"].as_str(),
            got["length_seconds"].as_i64()
        ),
        (Some("countdown"), Some("running"), Some(90))
    );
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store.timer(Op::Reset, malakt_core::now_ms()).unwrap();
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert_eq!(state(cx).run(), Run::Ready);
}

#[gpui_kit::test]
fn keys_help_opens_in_the_timer_window(cx: &mut TestAppContext) {
    start(cx);
    let _ = open(cx);
    let window = cx.update(|cx| timer::open(cx).unwrap());
    cx.run_until_parked();
    let titles = |cx: &mut TestAppContext| -> Vec<&'static str> {
        cx.update_window(window, |_, window, cx| {
            malakt_mahoz::keys_help::opened(window, cx)
                .map(|help| help.read(cx).shown(cx).iter().map(|g| g.title).collect())
                .unwrap_or_default()
        })
        .unwrap()
    };
    click(cx, window, "timer-time");
    press(cx, window, "escape");
    let before = state(cx).run();
    press(cx, window, "secondary-shift-/");
    assert_eq!(&titles(cx)[..2], ["タイマー", "どのウィンドウでも"]);
    ui(cx, window, |window, cx| {
        assert!(window.try_find("keys-search").is_some());
        window.press("space", cx);
    });
    assert_eq!(state(cx).run(), before);
    press(cx, window, "escape");
    assert!(titles(cx).is_empty());
    assert!(!found(cx, window, "keys-search"));
    press(cx, window, "space");
    assert_ne!(state(cx).run(), before);
}

#[gpui_kit::test]
fn the_face_is_picked_from_the_bar_menu(cx: &mut TestAppContext) {
    use malakt_core::face::{Face, Owner};
    start(cx);
    open(cx);
    let window = cx.update(|cx| timer::open(cx).unwrap());
    cx.run_until_parked();
    let face = |cx: &mut TestAppContext| cx.update(|cx| timer::shared(cx).read(cx).face);
    assert_eq!(face(cx), Face::Ring);

    click(cx, window, "timer-face-menu");
    ui(cx, window, |window, _| {
        for f in Owner::Timer.faces() {
            assert!(window.try_find_by_label(f.label()).is_some(), "{f:?}");
        }
        assert!(window.try_find_by_label(Face::Tomato.label()).is_none());
    });
    pick(cx, window, "ドット");
    assert_eq!(face(cx), Face::Dots);
    cx.update(|cx| {
        assert_eq!(
            db::shared(cx)
                .read(cx)
                .store
                .setting("timer.face")
                .unwrap()
                .as_deref(),
            Some("dots")
        )
    });
    click(cx, window, "timer-face-menu");
    press(cx, window, "escape");
    ui(cx, window, |window, _| {
        assert!(window.try_find_by_label("ローマ数字").is_none());
        assert!(window.try_find("timer-time").is_some());
    });

    for &f in Owner::Timer.faces() {
        cx.update(|cx| timer::shared(cx).update(cx, |s, cx| s.set_face(f, cx)));
        cx.run_until_parked();
        assert_eq!(time(cx, window), "05:00", "{f:?}");
        ui(cx, window, |window, _| {
            assert!(window.try_find("timer-status").is_some(), "{f:?}");
            assert!(window.try_find("timer-toggle").is_some(), "{f:?}");
            assert_eq!(
                window.try_find("face-backdrop").is_some(),
                f == Face::Jacket,
                "{f:?}"
            );
        });
        click(cx, window, "timer-time");
        ui(cx, window, |window, cx| {
            assert!(window.try_find("timer-input").is_some(), "{f:?}");
            window.input("7", cx);
            window.press("enter", cx);
        });
        assert_eq!(state(cx).length, 420, "{f:?}");
        cx.update(|cx| timer::shared(cx).update(cx, |s, cx| s.act(Op::SetLength(300), cx)));
        cx.run_until_parked();
        cx.update(|cx| {
            timer::shared(cx).update(cx, |s, cx| {
                s.act(Op::SetLength(3725), cx);
                s.act(Op::Start, cx)
            })
        });
        cx.run_until_parked();
        rewind(cx, 5_000);
        assert_eq!(time(cx, window), "1:02:00", "{f:?}");
        cx.update(|cx| {
            timer::shared(cx).update(cx, |s, cx| {
                s.act(Op::Reset, cx);
                s.act(Op::SetLength(300), cx)
            })
        });
        cx.run_until_parked();
    }

    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let out = malakt_ai::tools::execute(
                &mut db.store,
                None,
                "timer",
                &serde_json::json!({"action": "set", "face": "roman"}),
            )
            .unwrap();
            assert!(out.contains("\"face\":\"roman\""), "{out}");
            let bad = malakt_ai::tools::execute(
                &mut db.store,
                None,
                "timer",
                &serde_json::json!({"action": "set", "face": "tomato"}),
            );
            let refused = malakt_ai::tools::bad_face(
                malakt_core::face::Owner::Timer,
                &serde_json::json!("tomato"),
            );
            assert!(bad.unwrap_err().contains(&refused));
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert_eq!(face(cx), Face::Roman);
    assert_eq!(state(cx).length, 300);
}

fn rewind_quietly(cx: &mut TestAppContext, ms: i64) {
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let mut t = db.store.timer_state().unwrap();
            t.since = t.since.map(|since| since - ms);
            let text = serde_json::to_string(&t).unwrap();
            db.store
                .set_setting(malakt_core::timer::STATE_KEY, Some(&text))
                .unwrap();
        })
    });
}

#[gpui_kit::test]
fn a_running_timer_moves_on_every_second(cx: &mut TestAppContext) {
    start(cx);
    open(cx);
    cx.update(timer::run);
    cx.update(|cx| {
        timer::shared(cx).update(cx, |s, cx| {
            s.act(Op::SetLength(60), cx);
            s.act(Op::Start, cx)
        })
    });
    rewind_quietly(cx, 61_000);
    assert_eq!(state(cx).run(), Run::Running);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(state(cx).run(), Run::Done);
}

#[gpui_kit::test]
fn the_window_comes_back_where_it_was_only_if_it_was_open_at_quit(cx: &mut TestAppContext) {
    start(cx);
    open(cx);
    let window = cx.update(|cx| timer::open(cx).unwrap());
    cx.run_until_parked();
    cx.simulate_window_move(window, gpui_kit::point(px(140.), px(90.)));
    cx.run_until_parked();
    let _ = cx.update_window(window, |_, window, _| window.remove_window());
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| timer::window(cx)), None);
    cx.update(timer::reopen);
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| timer::window(cx)), None);

    let window = cx.update(|cx| timer::open(cx).unwrap());
    cx.run_until_parked();
    let origin = cx
        .update_window(window, |_, window, _| window.bounds().origin)
        .unwrap();
    assert_eq!(origin, gpui_kit::point(px(140.), px(90.)));
    cx.update(malakt_mahoz::session::quitting);
    let _ = cx.update_window(window, |_, window, _| window.remove_window());
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| timer::window(cx)), None);
    cx.update(timer::reopen);
    cx.run_until_parked();
    assert!(cx.update(|cx| timer::window(cx)).is_some());
}

#[gpui_kit::test]
fn clicking_outside_the_length_saves_it(cx: &mut TestAppContext) {
    start(cx);
    open(cx);
    let window = cx.update(|cx| timer::open(cx).unwrap());
    cx.run_until_parked();
    click(cx, window, "timer-time");
    input(cx, window, "3");
    ui(cx, window, |window, cx| {
        let away = window.find("timer-status").bounds().center();
        window.pointer_move(away, None, cx);
        window.pointer_down(away, MouseButton::Left, cx);
        window.pointer_up(away, MouseButton::Left, cx);
    });
    assert_eq!(state(cx).length, 180);
    assert!(!found(cx, window, "timer-input"));
}

#[gpui_kit::test]
fn the_bar_menu_and_the_full_screen_key_work_in_the_timer_window(cx: &mut TestAppContext) {
    start(cx);
    open(cx);
    let window = cx.update(|cx| timer::open(cx).unwrap());
    cx.run_until_parked();
    let mut at = None;
    ui(cx, window, |window, _| {
        let left = window.find("timer-countdown").bounds();
        at = Some(gpui_kit::point(left.left() - px(40.), left.center().y));
    });
    let at = at.unwrap();
    let mut v = gpui_kit::VisualTestContext::from_window(window, cx);
    v.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
    v.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
    v.run_until_parked();
    ui(cx, window, |window, _| {
        assert!(window.try_find_by_label("新しいウィンドウ").is_some())
    });
    press(cx, window, "escape");

    let full = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, _| window.is_fullscreen())
            .unwrap()
    };
    assert!(!full(cx));
    cx.dispatch_action(window, malakt_mahoz::shortcuts::ToggleFullscreen);
    cx.run_until_parked();
    assert!(full(cx));
}

#[gpui_kit::test]
fn an_error_closes_with_its_button(cx: &mut TestAppContext) {
    start(cx);
    open(cx);
    let window = cx.update(|cx| timer::open(cx).unwrap());
    cx.run_until_parked();
    cx.update(|cx| timer::shared(cx).update(cx, |s, cx| s.fail("s6ph2xwa".into(), cx)));
    ui(cx, window, |window, _| {
        assert_eq!(window.find("timer-error").label(), Some("s6ph2xwa"))
    });
    click(cx, window, "timer-error-close");
    assert!(!found(cx, window, "timer-error"));
    cx.update(|cx| assert!(timer::shared(cx).read(cx).error.is_none()));
}

#[gpui_kit::test]
fn the_jacket_face_reads_what_is_playing(cx: &mut TestAppContext) {
    use malakt_core::face::Face;
    use malakt_mahoz::now_playing::NowPlayingReader;
    start(cx);
    let asked = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = asked.clone();
    cx.update(|cx| {
        cx.set_global(NowPlayingReader(std::sync::Arc::new(move || {
            count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(None)
        })));
        timer::shared(cx).update(cx, |s, cx| s.set_face(Face::Jacket, cx));
    });
    open(cx);
    cx.update(|cx| timer::open(cx).unwrap());
    cx.run_until_parked();
    let first = asked.load(std::sync::atomic::Ordering::SeqCst);
    assert!(first > 0);
    cx.executor()
        .advance_clock(malakt_mahoz::now_playing::EVERY);
    cx.run_until_parked();
    assert!(asked.load(std::sync::atomic::Ordering::SeqCst) > first);
}

#[gpui_kit::test]
fn clicking_in_and_out_of_the_length_keeps_a_paused_timer(cx: &mut TestAppContext) {
    start(cx);
    open(cx);
    let window = cx.update(|cx| timer::open(cx).unwrap());
    cx.run_until_parked();
    click(cx, window, "timer-toggle");
    rewind(cx, 60_000);
    click(cx, window, "timer-toggle");
    let paused = state(cx);
    assert_eq!(paused.run(), Run::Paused);
    let shown = time(cx, window);

    click(cx, window, "timer-time");
    click(cx, window, "timer-status");
    assert!(!found(cx, window, "timer-input"));
    assert_eq!(state(cx), paused);
    assert_eq!(time(cx, window), shown);

    click(cx, window, "timer-time");
    input(cx, window, "3");
    click(cx, window, "timer-status");
    assert_eq!(state(cx).length, 180);
    assert_eq!(state(cx).run(), Run::Ready);
}

#[gpui_kit::test]
fn style_layers_follow_the_tool_while_the_window_is_open(cx: &mut TestAppContext) {
    use malakt_core::face::{Face, Owner};
    use malakt_mahoz::theme::{self, Choice};
    start(cx);
    cx.update(|cx| theme::set_floating(true, cx).unwrap());
    open(cx);
    let window = cx.update(|cx| timer::open(cx).unwrap());
    cx.run_until_parked();
    click(cx, window, "timer-face-menu");
    ui(cx, window, |window, _| {
        for label in ["背景", "配色", "フォント", "終了音"] {
            assert!(window.try_find_by_label(label).is_some());
        }
    });
    press(cx, window, "escape");
    cx.update(|cx| {
        let style = db::shared(cx)
            .read(cx)
            .store
            .clock_style(Owner::Timer)
            .unwrap();
        assert_eq!(style, Default::default());
    });
    click(cx, window, "timer-face-menu");
    ui(cx, window, |window, cx| {
        let at = window.find_by_label("背景").bounds().center();
        window.pointer_move(at, None, cx);
    });
    pick(cx, window, "朝もや");
    cx.update(|cx| {
        assert_eq!(
            timer::shared(cx).read(cx).style.background,
            "plugin:studio/mist"
        );
        db::shared(cx).update(cx, |db, cx| {
            let args = serde_json::json!({
                "action": "set",
                "background": "plugin:studio/iris",
                "accent": "#c154ac",
                "font": "serif",
                "sound": "plugin:studio/wood"
            });
            malakt_ai::tools::execute(&mut db.store, None, "timer", &args).unwrap();
            cx.notify();
        });
    });
    cx.run_until_parked();
    for face in [Face::Ring, Face::Minimal, Face::Analog] {
        cx.update(|cx| timer::shared(cx).update(cx, |s, cx| s.set_face(face, cx)));
        cx.run_until_parked();
        ui(cx, window, |window, _| {
            assert_eq!(window.find("timer-time").label(), Some("05:00"));
            assert!(window.try_find("clock-style-background").is_some());
        });
        for choice in [Choice::Light, Choice::Dark] {
            ui(cx, window, |window, cx| {
                theme::set(choice, window, cx).unwrap()
            });
            round_corners_show_what_is_around(cx, window, &format!("{face:?} {choice:?}"));
        }
        cx.update(|cx| {
            let expected = timer::shared(cx).read(cx).style.clone();
            assert_eq!(expected.background, "plugin:studio/iris");
            assert_eq!(expected.font, "serif");
            assert_eq!(expected.accent, "#c154ac");
            assert_eq!(expected.sound, "plugin:studio/wood");
            assert_eq!(
                expected,
                db::shared(cx)
                    .read(cx)
                    .store
                    .clock_style(Owner::Timer)
                    .unwrap()
            );
        });
    }
}

#[gpui_kit::test]
fn a_countdown_and_a_pomodoro_run_side_by_side_and_notify_apart(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(malakt_mahoz::pomodoro::MediaSender(std::sync::Arc::new(
            |_| Ok(()),
        )));
        cx.set_global(malakt_mahoz::now_playing::NowPlayingReader(
            std::sync::Arc::new(|| Ok(None)),
        ));
        malakt_mahoz::init(Store::open_in_memory().unwrap(), cx)
    });
    let (main, view) = open(cx);
    let window = cx.update(|cx| timer::open(cx).unwrap());
    let pomodoro_window = cx.update(|cx| malakt_mahoz::pomodoro::open(cx).unwrap());
    cx.run_until_parked();

    click(cx, window, ("timer-preset", 0usize));
    click(cx, window, "timer-toggle");
    assert_eq!(state(cx).run(), Run::Running);
    click(cx, pomodoro_window, "pomodoro-toggle");
    let pomodoro_timer = |cx: &mut TestAppContext| {
        cx.update(|cx| malakt_mahoz::pomodoro::shared(cx).read(cx).timer.clone())
    };
    assert_eq!(
        pomodoro_timer(cx).run(),
        malakt_core::pomodoro::Run::Running
    );
    ui(cx, pomodoro_window, |window, _| {
        assert_eq!(window.find("pomodoro-time").label(), Some("25:00"));
    });

    rewind(cx, 60_000);
    assert_eq!(state(cx).run(), Run::Done);
    ui(cx, window, |window, _| {
        assert_eq!(window.find("timer-status").label(), Some("終わりました"));
    });
    let shown = cx.shown_system_notifications();
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].title.as_ref(), "タイマーが終わりました");
    cx.update(|cx| assert_eq!(view.read(cx).unread_notices, 1));
    assert_eq!(
        pomodoro_timer(cx).run(),
        malakt_core::pomodoro::Run::Running
    );
    assert_eq!(pomodoro_timer(cx).phase, malakt_core::pomodoro::Phase::Work);

    click(cx, window, "timer-reset");
    assert_eq!(
        (state(cx).run(), time(cx, window)),
        (Run::Ready, "01:00".into())
    );
    assert_eq!(
        pomodoro_timer(cx).run(),
        malakt_core::pomodoro::Run::Running
    );
    click(cx, pomodoro_window, "pomodoro-stop");
    assert_eq!(pomodoro_timer(cx).run(), malakt_core::pomodoro::Run::Ready);
    assert_eq!(time(cx, window), "01:00");
    assert_eq!(cx.shown_system_notifications().len(), 1);
    click(cx, main, "open-notices");
    cx.update(|cx| {
        let notices = &view.read(cx).notices;
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].headline(), "タイマーが終わりました");
    });
}

#[gpui_kit::test]
fn a_paused_timer_keeps_its_time_while_the_running_one_moves_on_and_ends_with_one_notice(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| {
        cx.set_global(malakt_mahoz::pomodoro::MediaSender(std::sync::Arc::new(
            |_| Ok(()),
        )));
        cx.set_global(malakt_mahoz::now_playing::NowPlayingReader(
            std::sync::Arc::new(|| Ok(None)),
        ));
        malakt_mahoz::init(Store::open_in_memory().unwrap(), cx)
    });
    let (_main, view) = open(cx);
    let window = cx.update(|cx| timer::open(cx).unwrap());
    let pomodoro_window = cx.update(|cx| malakt_mahoz::pomodoro::open(cx).unwrap());
    cx.run_until_parked();

    cx.update(|cx| timer::shared(cx).update(cx, |s, cx| s.act(Op::SetLength(600), cx)));
    click(cx, window, "timer-toggle");
    assert_eq!(state(cx).run(), Run::Running);
    click(cx, pomodoro_window, "pomodoro-toggle");
    click(cx, pomodoro_window, "pomodoro-toggle");
    let pomodoro_timer = |cx: &mut TestAppContext| {
        cx.update(|cx| malakt_mahoz::pomodoro::shared(cx).read(cx).timer.clone())
    };
    assert_eq!(pomodoro_timer(cx).run(), malakt_core::pomodoro::Run::Paused);
    let paused_label = |cx: &mut TestAppContext| {
        let mut text = String::new();
        ui(cx, pomodoro_window, |window, _| {
            text = window
                .find("pomodoro-time")
                .label()
                .unwrap_or_default()
                .to_owned()
        });
        text
    };
    let paused_at = paused_label(cx);

    click(cx, window, "timer-add");
    let remaining = |cx: &mut TestAppContext| state(cx).remaining_ms(malakt_core::now_ms());
    assert!((659_000..=660_000).contains(&remaining(cx)));
    assert_eq!(state(cx).run(), Run::Running);

    rewind(cx, 120_000);
    assert!((539_000..=541_000).contains(&remaining(cx)));
    assert_eq!(paused_label(cx), paused_at);
    assert_eq!(pomodoro_timer(cx).run(), malakt_core::pomodoro::Run::Paused);
    assert!(cx.shown_system_notifications().is_empty());

    rewind(cx, 600_000);
    assert_eq!(state(cx).run(), Run::Done);
    assert_eq!(pomodoro_timer(cx).run(), malakt_core::pomodoro::Run::Paused);
    assert_eq!(paused_label(cx), paused_at);
    let shown = cx.shown_system_notifications();
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].title.as_ref(), "タイマーが終わりました");
    rewind(cx, 0);
    assert_eq!(cx.shown_system_notifications().len(), 1);
    cx.update(|cx| assert_eq!(view.read(cx).unread_notices, 1));
}
