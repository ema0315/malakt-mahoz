use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{
    px, size, AnyWindowHandle, AppContext, Bounds, Entity, Modifiers, MouseButton, Pixels, Point,
    Size, TestAppContext, WindowBounds, WindowOptions,
};
use malakt_core::timer::{Mode, Op, Run};
use malakt_core::Store;
use malakt_mahoz::timer;
use malakt_mahoz::{db, MainView, Modal};

fn start(cx: &mut TestAppContext) {
    let store = Store::open_in_memory().unwrap();
    cx.update(|cx| malakt_mahoz::init(store, cx));
}

fn win(width: f32, height: f32) -> Size<Pixels> {
    let scale = malakt_mahoz::UI_SCALE;
    size(px(width * scale), px(height * scale))
}

fn open(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<MainView>) {
    cx.update(|cx| {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: Point::default(),
                size: win(1280., 800.),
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
    })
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

fn pick(cx: &mut TestAppContext, window: AnyWindowHandle, label: &str) {
    ui(cx, window, |window, cx| {
        let center = window.find_by_label(label).bounds().center();
        window.pointer_move(center, None, cx);
        window.pointer_down(center, MouseButton::Left, cx);
        window.pointer_up(center, MouseButton::Left, cx);
    });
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
    ui(cx, window, |window, _| {
        assert!(window.try_find("timer-toggle").is_none());
    });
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

    ui(cx, window, |window, cx| {
        window.click(("timer-preset", 0usize), cx)
    });
    assert_eq!(time(cx, window), "01:00");
    ui(cx, window, |window, cx| window.click("timer-toggle", cx));
    assert_eq!(state(cx).run(), Run::Running);
    ui(cx, window, |window, cx| window.press("space", cx));
    assert_eq!(state(cx).run(), Run::Paused);
    ui(cx, window, |window, cx| window.press("space", cx));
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

    ui(cx, main, |window, cx| window.click("open-notices", cx));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Notices));
    cx.update(|cx| {
        let notice = &view.read(cx).notices[0];
        assert_eq!(notice.headline(), "タイマーが終わりました");
        assert_eq!(notice.excerpt, "1 分");
    });
    ui(cx, main, |window, cx| window.click(("notice", 0usize), cx));
    cx.update(|cx| {
        assert_eq!(view.read(cx).unread_notices, 0);
        assert_eq!(view.read(cx).modal, Modal::None);
    });

    ui(cx, window, |window, cx| window.click("timer-toggle", cx));
    assert_eq!(state(cx).run(), Run::Running);
    ui(cx, window, |window, cx| window.click("timer-reset", cx));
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

    ui(cx, window, |window, cx| window.click("timer-time", cx));
    ui(cx, window, |window, cx| {
        assert!(window.try_find("timer-input").is_some());
        window.input("1:30", cx);
        window.press("enter", cx);
    });
    assert_eq!(state(cx).length, 90);
    assert_eq!(time(cx, window), "01:30");

    ui(cx, window, |window, cx| window.click("timer-time", cx));
    ui(cx, window, |window, cx| {
        window.input("10", cx);
        window.press("escape", cx);
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find("timer-input").is_none());
    });
    assert_eq!(state(cx).length, 90);

    ui(cx, window, |window, cx| window.click("timer-time", cx));
    ui(cx, window, |window, cx| {
        window.input("2分30秒", cx);
        window.press("enter", cx);
    });
    assert_eq!(state(cx).length, 150);

    ui(cx, window, |window, cx| window.click("timer-time", cx));
    ui(cx, window, |window, cx| {
        window.input("あとで", cx);
        window.press("enter", cx);
    });
    ui(cx, window, |window, _| {
        let text = window
            .find("timer-error")
            .label()
            .unwrap_or_default()
            .to_owned();
        assert!(text.contains("時間を読めませんでした"), "{text}");
    });
    assert_eq!(state(cx).length, 150);
    ui(cx, window, |window, cx| window.press("escape", cx));
    ui(cx, window, |window, _| {
        assert!(window.try_find("timer-error").is_none());
    });

    ui(cx, window, |window, cx| window.click("timer-add", cx));
    assert_eq!(state(cx).length, 210);
}

#[gpui_kit::test]
fn the_stopwatch_and_the_ai_tools(cx: &mut TestAppContext) {
    start(cx);
    open(cx);
    let window = cx.update(|cx| timer::open(cx).unwrap());
    cx.run_until_parked();

    ui(cx, window, |window, cx| window.click("timer-stopwatch", cx));
    assert_eq!(state(cx).mode, Mode::Stopwatch);
    assert_eq!(time(cx, window), "00:00");
    ui(cx, window, |window, _| {
        assert!(window.try_find("timer-add").is_none());
        assert!(window.try_find("timer-presets").is_none());
    });
    ui(cx, window, |window, cx| window.click("timer-toggle", cx));
    rewind(cx, 65_000);
    assert_eq!(time(cx, window), "01:05");
    ui(cx, window, |window, cx| window.click("timer-countdown", cx));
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
    ui(cx, window, |window, cx| window.click("timer-time", cx));
    ui(cx, window, |window, cx| window.press("escape", cx));
    let before = state(cx).run();
    ui(cx, window, |window, cx| {
        window.press("secondary-shift-/", cx)
    });
    assert_eq!(&titles(cx)[..2], ["タイマー", "どのウィンドウでも"]);
    ui(cx, window, |window, cx| {
        assert!(window.try_find("keys-search").is_some());
        window.press("space", cx);
    });
    assert_eq!(state(cx).run(), before);
    ui(cx, window, |window, cx| window.press("escape", cx));
    assert!(titles(cx).is_empty());
    ui(cx, window, |window, _| {
        assert!(window.try_find("keys-search").is_none())
    });
    ui(cx, window, |window, cx| window.press("space", cx));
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

    ui(cx, window, |window, cx| window.click("timer-face-menu", cx));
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
    ui(cx, window, |window, cx| window.click("timer-face-menu", cx));
    ui(cx, window, |window, cx| window.press("escape", cx));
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
        ui(cx, window, |window, cx| window.click("timer-time", cx));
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
            assert!(bad.unwrap_err().contains("face は"));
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
    ui(cx, window, |window, cx| window.click("timer-time", cx));
    ui(cx, window, |window, cx| window.input("3", cx));
    ui(cx, window, |window, cx| {
        let away = window.find("timer-status").bounds().center();
        window.pointer_move(away, None, cx);
        window.pointer_down(away, MouseButton::Left, cx);
        window.pointer_up(away, MouseButton::Left, cx);
    });
    assert_eq!(state(cx).length, 180);
    ui(cx, window, |window, _| {
        assert!(window.try_find("timer-input").is_none())
    });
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
    ui(cx, window, |window, cx| window.press("escape", cx));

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
    ui(cx, window, |window, cx| {
        window.click("timer-error-close", cx)
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find("timer-error").is_none())
    });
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
