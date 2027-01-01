mod common;
use common::*;

use std::sync::{Arc, Mutex};

use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{px, AnyWindowHandle, AppContext, Entity, Modifiers, MouseButton, TestAppContext};
use malakt_core::pomodoro::{Media, Op, Phase, Run, Settings};
use malakt_core::{Store, TaskDraft};
use malakt_mahoz::now_playing::{self, NowPlayingReader, TrackReading};
use malakt_mahoz::pomodoro::{self, MediaSender};
use malakt_mahoz::{db, MainView};
use malakt_media::{Command, Failure, NowPlaying};

fn start(cx: &mut TestAppContext) -> Arc<Mutex<Vec<Command>>> {
    let store = Store::open_in_memory().unwrap();
    let sent = Arc::new(Mutex::new(Vec::new()));
    let log = sent.clone();
    cx.update(|cx| {
        cx.set_global(MediaSender(Arc::new(move |command| {
            log.lock().unwrap().push(command);
            Ok(())
        })));
        cx.set_global(NowPlayingReader(Arc::new(|| Ok(None))));
        cx.set_global(TrackReading(false));
        malakt_mahoz::init(store, cx)
    });
    sent
}

fn open(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<MainView>) {
    common::open(cx, win(1280., 800.))
}

fn add_task(cx: &mut TestAppContext, title: &str) -> String {
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let draft = TaskDraft {
                title: title.into(),
                ..TaskDraft::default()
            };
            let task = db.store.create_task(None, &draft).unwrap();
            cx.notify();
            task.id
        })
    })
}

fn timer(cx: &mut TestAppContext) -> malakt_core::pomodoro::Timer {
    cx.update(|cx| pomodoro::shared(cx).read(cx).timer.clone())
}

fn rewind(cx: &mut TestAppContext, ms: i64) {
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let mut t = db.store.pomodoro_timer().unwrap();
            t.since = t.since.map(|since| since - ms);
            t.from = t.from.map(|from| from - ms);
            let text = serde_json::to_string(&t).unwrap();
            db.store
                .set_setting(malakt_core::pomodoro::TIMER_KEY, Some(&text))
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
    assert!(!found(cx, window, "pomodoro-toggle"));
    let mut at = None;
    ui(cx, window, |window, _| {
        let menu = window.find("toggle-sidebar").bounds();
        at = Some(menu.center() + gpui_kit::point(px(300.), px(0.)));
    });
    let at = at.unwrap();
    let right_click_header = |cx: &mut TestAppContext| {
        let mut v = gpui_kit::VisualTestContext::from_window(window, cx);
        v.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
        v.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
        v.run_until_parked();
    };
    right_click_header(cx);
    pick(cx, window, "新しいウィンドウ");
    ui(cx, window, |window, _| {
        assert!(window.try_find_by_label("タスク").is_some());
    });
    pick(cx, window, "ポモドーロ");
    let opened = cx
        .update(|cx| pomodoro::window(cx))
        .expect("ポモドーロのウィンドウが開く");
    let count = cx.update(|cx| cx.windows().len());
    ui(cx, opened, |window, _| {
        assert_eq!(window.find("pomodoro-time").label(), Some("25:00"));
    });
    cx.update(|cx| pomodoro::open(cx).unwrap());
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows().len()), count);
    cx.update(|cx| {
        assert!(db::shared(cx)
            .read(cx)
            .store
            .setting("pomodoro.open")
            .unwrap()
            .is_some())
    });
}

#[gpui_kit::test]
fn measures_work_on_the_chosen_task(cx: &mut TestAppContext) {
    let sent = start(cx);
    let (main, view) = open(cx);
    let task = add_task(cx, "ここで始め");
    let window = cx.update(|cx| pomodoro::open(cx).unwrap());
    cx.run_until_parked();

    click(cx, window, "pomodoro-task");
    ui(cx, window, |window, _| {
        assert!(window.try_find("pomodoro-search").is_some());
        assert!(window.try_find_by_label("ここで始め").is_some());
    });
    click(cx, window, ("pomodoro-pick", 0usize));
    assert_eq!(timer(cx).task_id.as_deref(), Some(task.as_str()));
    ui(cx, window, |window, _| {
        assert!(window.try_find_by_label("ここで始め").is_some());
    });

    click(cx, window, "pomodoro-toggle");
    assert_eq!(timer(cx).run(), Run::Running);
    click(cx, window, "pomodoro-toggle");
    assert_eq!(timer(cx).run(), Run::Paused);
    click(cx, window, "pomodoro-toggle");
    assert_eq!(timer(cx).run(), Run::Running);

    rewind(cx, 25 * 60_000);
    let t = timer(cx);
    assert_eq!(t.phase, Phase::ShortBreak);
    assert_eq!(t.run(), Run::Ready);
    assert_eq!(t.done, 1);
    let total = cx.update(|cx| db::shared(cx).read(cx).store.work_total(&task).unwrap());
    assert_eq!(total.0, 1);
    assert!(total.1 >= 25 * 60 - 1);
    ui(cx, window, |window, _| {
        assert_eq!(window.find("pomodoro-phase").label(), Some("休憩"));
        assert_eq!(window.find("pomodoro-time").label(), Some("05:00"));
    });
    assert!(sent.lock().unwrap().is_empty());
    let shown = cx.shown_system_notifications();
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].title.as_ref(), "作業が終わりました");
    cx.update(|cx| assert_eq!(view.read(cx).unread_notices, 1));
    rewind(cx, 0);
    assert_eq!(cx.shown_system_notifications().len(), 1);

    cx.update_window(main, |_, window, cx| {
        view.update(cx, |v, cx| v.open_panel(&task, window, cx))
    })
    .unwrap();
    ui(cx, main, |window, _| {
        assert_eq!(window.find("work-total").label(), Some("25 分（1 回）"));
    });

    click(cx, window, "pomodoro-stop");
    let t = timer(cx);
    assert_eq!((t.phase, t.run(), t.done), (Phase::Work, Run::Ready, 0));
}

#[gpui_kit::test]
fn controls_the_music_only_when_chosen(cx: &mut TestAppContext) {
    let sent = start(cx);
    open(cx);
    let window = cx.update(|cx| pomodoro::open(cx).unwrap());
    cx.run_until_parked();
    click(cx, window, "pomodoro-settings");
    click(cx, window, ("pomodoro-work-media", Media::Play as usize));
    click(cx, window, ("pomodoro-break-media", Media::Pause as usize));
    click(cx, window, "pomodoro-work-down");
    let settings = cx.update(|cx| pomodoro::shared(cx).read(cx).settings);
    assert_eq!(
        (settings.work, settings.work_media, settings.break_media),
        (20, Media::Play, Media::Pause)
    );
    press(cx, window, "escape");
    ui(cx, window, |window, _| {
        assert_eq!(window.find("pomodoro-time").label(), Some("20:00"));
    });

    click(cx, window, "pomodoro-toggle");
    assert_eq!(*sent.lock().unwrap(), [Command::Play]);
    rewind(cx, 20 * 60_000);
    assert_eq!(timer(cx).phase, Phase::ShortBreak);
    assert_eq!(*sent.lock().unwrap(), [Command::Play, Command::Pause]);
    click(cx, window, "media-next");
    assert_eq!(sent.lock().unwrap().last(), Some(&Command::Next));
}

#[gpui_kit::test]
fn shows_when_the_music_fails(cx: &mut TestAppContext) {
    start(cx);
    cx.update(|cx| {
        cx.set_global(MediaSender(Arc::new(|_| {
            Err(malakt_media::Failure::NoPlayer)
        })))
    });
    open(cx);
    let window = cx.update(|cx| pomodoro::open(cx).unwrap());
    cx.run_until_parked();
    click(cx, window, "media-toggle");
    ui(cx, window, |window, _| {
        let text = window
            .find("pomodoro-error")
            .label()
            .unwrap_or_default()
            .to_owned();
        assert!(
            text.contains("操作できる再生中のメディアがありません"),
            "{text}"
        );
    });
    press(cx, window, "escape");
    assert!(!found(cx, window, "pomodoro-error"));
}

#[gpui_kit::test]
fn follows_the_ai_tools(cx: &mut TestAppContext) {
    start(cx);
    open(cx);
    let task = add_task(cx, "レビュー");
    let window = cx.update(|cx| pomodoro::open(cx).unwrap());
    cx.run_until_parked();
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            malakt_ai::tools::execute(
                &mut db.store,
                None,
                "pomodoro",
                &serde_json::json!({"action": "set_settings", "work_minutes": 50}),
            )
            .unwrap();
            malakt_ai::tools::execute(
                &mut db.store,
                None,
                "pomodoro",
                &serde_json::json!({"action": "start", "task_id": task}),
            )
            .unwrap();
            cx.notify();
        })
    });
    cx.run_until_parked();
    let t = timer(cx);
    assert_eq!((t.run(), t.length), (Run::Running, 50 * 60));
    assert_eq!(t.task_id.as_deref(), Some(task.as_str()));
    ui(cx, window, |window, _| {
        assert!(window.try_find_by_label("レビュー").is_some());
        assert_eq!(window.find("pomodoro-toggle").label(), Some("一時停止"));
    });
    press(cx, window, "space");
    assert_eq!(timer(cx).run(), Run::Paused);
    let got = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            malakt_ai::tools::execute(&mut db.store, None, "get_pomodoro", &serde_json::json!({}))
                .unwrap()
        })
    });
    let got: serde_json::Value = serde_json::from_str(&got).unwrap();
    assert_eq!(got["run"], "paused");
    assert_eq!(got["task"]["title"], "レビュー");
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store.pomodoro(Op::Stop, malakt_core::now_ms()).unwrap();
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert_eq!(timer(cx).run(), Run::Ready);
    let _ = Settings::default();
}

#[gpui_kit::test]
fn the_window_stays_on_top_after_reopening(cx: &mut TestAppContext) {
    use malakt_mahoz::on_top::{self, Kind};
    start(cx);
    let _main = open(cx);
    let first = cx.update(|cx| pomodoro::open(cx).unwrap());
    cx.run_until_parked();
    cx.update_window(first, |_, window, cx| on_top::toggle(window, cx))
        .unwrap();
    ui(cx, first, |window, _| {
        assert!(window.try_find("window-on-top").is_some());
    });
    cx.update_window(first, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    let again = cx.update(|cx| pomodoro::open(cx).unwrap());
    cx.run_until_parked();
    let on = |cx: &mut TestAppContext| {
        cx.update_window(again, |_, window, cx| on_top::is_on(window, cx))
            .unwrap()
    };
    assert!(on(cx), "当がつかぬ何でも薄暗いじ");

    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            on_top::ask(&mut db.store, Kind::Pomodoro, false)
        })
    })
    .unwrap();
    cx.update(on_top::answer_asks);
    cx.run_until_parked();
    assert!(!on(cx));
    let ask = store(cx, |s| {
        s.setting(&format!("{}pomodoro", on_top::ASK_PREFIX))
            .unwrap()
    });
    assert_eq!(ask, None, "いじめじめした所");
    assert!(!cx.update(|cx| on_top::saved(Kind::Pomodoro, cx)));
}

const PNG: [u8; 69] = [
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 2, 0,
    0, 0, 144, 119, 83, 222, 0, 0, 0, 12, 73, 68, 65, 84, 120, 156, 99, 56, 224, 160, 0, 0, 2, 228,
    1, 33, 129, 37, 200, 200, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

#[gpui_kit::test]
fn shows_the_song_playing_now(cx: &mut TestAppContext) {
    let sent = start(cx);
    let now: Arc<Mutex<Result<Option<NowPlaying>, Failure>>> =
        Arc::new(Mutex::new(Ok(Some(NowPlaying {
            title: "Wq3kz8ma".into(),
            artist: "Rp7xn2vd".into(),
            album: "Lj5ce9tu".into(),
            playing: true,
            artwork: Some(PNG.to_vec()),
        }))));
    let read = now.clone();
    cx.update(|cx| {
        cx.set_global(NowPlayingReader(Arc::new(move || {
            read.lock().unwrap().clone()
        })));
        cx.set_global(TrackReading(true));
    });
    open(cx);
    let window = cx.update(|cx| pomodoro::open(cx).unwrap());
    cx.run_until_parked();
    let label = |cx: &mut TestAppContext, id: &'static str| {
        let mut text = None;
        ui(cx, window, |window, _| {
            text = window
                .try_find(id)
                .map(|e| e.label().unwrap_or_default().to_owned())
        });
        text
    };
    assert_eq!(label(cx, "now-playing-title").as_deref(), Some("Wq3kz8ma"));
    assert_eq!(
        label(cx, "now-playing-artist").as_deref(),
        Some("Rp7xn2vd　Lj5ce9tu")
    );
    assert_eq!(
        label(cx, "media-toggle").as_deref(),
        Some("再生中の音楽を一時停止")
    );
    assert!(cx.update(|cx| now_playing::shared(cx)
        .read(cx)
        .track
        .as_ref()
        .unwrap()
        .artwork
        .is_some()));

    now.lock()
        .unwrap()
        .as_mut()
        .unwrap()
        .as_mut()
        .unwrap()
        .playing = false;
    click(cx, window, "media-toggle");
    assert_eq!(*sent.lock().unwrap(), [Command::Toggle]);
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(500));
    cx.run_until_parked();
    assert_eq!(
        label(cx, "media-toggle").as_deref(),
        Some("再生中の音楽を再生")
    );

    *now.lock().unwrap() = Ok(Some(NowPlaying {
        title: "Hb4ys6fo".into(),
        ..Default::default()
    }));
    cx.executor().advance_clock(now_playing::EVERY);
    cx.run_until_parked();
    assert_eq!(label(cx, "now-playing-title").as_deref(), Some("Hb4ys6fo"));
    assert_eq!(label(cx, "now-playing-artist"), None);

    *now.lock().unwrap() = Err(Failure::Os("D-Bus ばかりである".into()));
    cx.executor().advance_clock(now_playing::EVERY);
    cx.run_until_parked();
    assert_eq!(label(cx, "now-playing"), None);
    let error = label(cx, "now-playing-error").unwrap();
    assert!(
        error.contains(
            "再生中の曲を読めませんでした: OS がメディアの操作を断りました: D-Bus ばかりである"
        ),
        "{error}"
    );
    assert!(found(cx, window, "media-toggle"));

    *now.lock().unwrap() = Ok(None);
    cx.executor().advance_clock(now_playing::EVERY);
    cx.run_until_parked();
    assert_eq!(label(cx, "now-playing"), None);
    assert_eq!(label(cx, "now-playing-error"), None);
    for id in ["media-previous", "media-toggle", "media-next"] {
        assert!(!found(cx, window, id), "{id}");
    }

    cx.update(|cx| cx.set_global(TrackReading(false)));
    cx.update_window(window, |_, window, _| window.refresh())
        .unwrap();
    cx.run_until_parked();
    for id in ["media-previous", "media-toggle", "media-next"] {
        assert!(found(cx, window, id), "{id}");
    }
}

#[gpui_kit::test]
fn the_face_is_picked_from_the_bar_menu(cx: &mut TestAppContext) {
    use malakt_core::face::{Face, Owner};
    start(cx);
    cx.update(|cx| {
        cx.set_global(NowPlayingReader(Arc::new(|| {
            Ok(Some(NowPlaying {
                title: "Wq3kz8ma".into(),
                playing: true,
                artwork: Some(PNG.to_vec()),
                ..Default::default()
            }))
        })))
    });
    open(cx);
    let window = cx.update(|cx| pomodoro::open(cx).unwrap());
    cx.run_until_parked();
    let face = |cx: &mut TestAppContext| cx.update(|cx| pomodoro::shared(cx).read(cx).face);
    assert_eq!(face(cx), Face::Ring);

    click(cx, window, "pomodoro-face-menu");
    ui(cx, window, |window, _| {
        for f in Owner::Pomodoro.faces() {
            assert!(window.try_find_by_label(f.label()).is_some(), "{f:?}");
        }
        assert!(window.try_find_by_label(Face::Hourglass.label()).is_none());
    });
    pick(cx, window, "トマト");
    assert_eq!(face(cx), Face::Tomato);
    cx.update(|cx| {
        assert_eq!(
            db::shared(cx)
                .read(cx)
                .store
                .setting("pomodoro.face")
                .unwrap()
                .as_deref(),
            Some("tomato")
        )
    });

    for &f in Owner::Pomodoro.faces() {
        cx.update(|cx| pomodoro::shared(cx).update(cx, |p, cx| p.set_face(f, cx)));
        cx.run_until_parked();
        ui(cx, window, |window, _| {
            assert_eq!(window.find("pomodoro-time").label(), Some("25:00"), "{f:?}");
            assert_eq!(window.find("pomodoro-phase").label(), Some("作業"), "{f:?}");
            assert!(window.try_find("pomodoro-rounds").is_some(), "{f:?}");
            assert_eq!(
                window
                    .try_find("face-backdrop")
                    .map(|e| e.label().map(str::to_owned)),
                (f == Face::Jacket).then(|| Some("ジャケット".to_owned())),
                "{f:?}"
            );
        });
        click(cx, window, "pomodoro-toggle");
        rewind(cx, 61_000);
        ui(cx, window, |window, _| {
            assert_eq!(window.find("pomodoro-time").label(), Some("23:59"), "{f:?}");
        });
        click(cx, window, "pomodoro-stop");
    }

    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let out = malakt_ai::tools::execute(
                &mut db.store,
                None,
                "pomodoro",
                &serde_json::json!({"action": "set_settings", "face": "kanji"}),
            )
            .unwrap();
            assert!(out.contains("\"face\":\"kanji\""), "{out}");
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert_eq!(face(cx), Face::Kanji);
}

fn settings(cx: &mut TestAppContext) -> Settings {
    cx.update(|cx| pomodoro::shared(cx).read(cx).settings)
}

#[gpui_kit::test]
fn the_settings_page_changes_each_length_and_goes_back(cx: &mut TestAppContext) {
    start(cx);
    open(cx);
    let window = cx.update(|cx| pomodoro::open(cx).unwrap());
    cx.run_until_parked();
    click(cx, window, "pomodoro-settings");
    for id in [
        "pomodoro-short-up",
        "pomodoro-long-up",
        "pomodoro-rounds-count-up",
    ] {
        click(cx, window, id);
    }
    click(cx, window, "pomodoro-auto-break");
    let s = settings(cx);
    assert_eq!(
        (s.work, s.short_break, s.long_break, s.rounds, s.auto_break),
        (25, 10, 20, 5, true)
    );
    click(cx, window, "pomodoro-back");
    ui(cx, window, |window, _| {
        assert!(window.try_find("pomodoro-short").is_none());
        assert!(window.try_find("pomodoro-toggle").is_some());
    });
}

#[gpui_kit::test]
fn the_task_page_searches_and_can_drop_the_task(cx: &mut TestAppContext) {
    start(cx);
    open(cx);
    let task = add_task(cx, "u3gw9kpr");
    add_task(cx, "b7mx2ndc");
    let window = cx.update(|cx| pomodoro::open(cx).unwrap());
    cx.run_until_parked();
    click(cx, window, "pomodoro-task");
    input(cx, window, "u3gw");
    ui(cx, window, |window, _| {
        assert!(window.try_find_by_label("u3gw9kpr").is_some());
        assert!(window.try_find_by_label("b7mx2ndc").is_none());
    });
    click(cx, window, ("pomodoro-pick", 0usize));
    assert_eq!(timer(cx).task_id.as_deref(), Some(task.as_str()));
    click(cx, window, "pomodoro-task");
    click(cx, window, "pomodoro-no-task");
    assert_eq!(timer(cx).task_id, None);
    assert!(found(cx, window, "pomodoro-toggle"));
}

#[gpui_kit::test]
fn skip_moves_to_the_next_phase(cx: &mut TestAppContext) {
    start(cx);
    open(cx);
    let window = cx.update(|cx| pomodoro::open(cx).unwrap());
    cx.run_until_parked();
    assert_eq!(timer(cx).phase, Phase::Work);
    click(cx, window, "pomodoro-skip");
    assert_eq!(timer(cx).phase, Phase::ShortBreak);
    ui(cx, window, |window, _| {
        assert_eq!(window.find("pomodoro-phase").label(), Some("休憩"))
    });
}

#[gpui_kit::test]
fn a_running_pomodoro_moves_on_every_second(cx: &mut TestAppContext) {
    start(cx);
    open(cx);
    cx.update(pomodoro::run);
    cx.update(|cx| pomodoro::shared(cx).update(cx, |p, cx| p.toggle(cx)));
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let mut t = db.store.pomodoro_timer().unwrap();
            t.since = t.since.map(|since| since - 25 * 60_000);
            t.from = t.from.map(|from| from - 25 * 60_000);
            let text = serde_json::to_string(&t).unwrap();
            db.store
                .set_setting(malakt_core::pomodoro::TIMER_KEY, Some(&text))
                .unwrap();
        })
    });
    assert_eq!(timer(cx).phase, Phase::Work);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(timer(cx).phase, Phase::ShortBreak);
}

#[gpui_kit::test]
fn the_window_comes_back_where_it_was_only_if_it_was_open_at_quit(cx: &mut TestAppContext) {
    start(cx);
    open(cx);
    let window = cx.update(|cx| pomodoro::open(cx).unwrap());
    cx.run_until_parked();
    cx.simulate_window_move(window, gpui_kit::point(px(120.), px(70.)));
    cx.run_until_parked();
    let _ = cx.update_window(window, |_, window, _| window.remove_window());
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| pomodoro::window(cx)), None);
    cx.update(pomodoro::reopen);
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| pomodoro::window(cx)), None);

    let window = cx.update(|cx| pomodoro::open(cx).unwrap());
    cx.run_until_parked();
    let origin = cx
        .update_window(window, |_, window, _| window.bounds().origin)
        .unwrap();
    assert_eq!(origin, gpui_kit::point(px(120.), px(70.)));
    cx.update(malakt_mahoz::session::quitting);
    let _ = cx.update_window(window, |_, window, _| window.remove_window());
    cx.run_until_parked();
    cx.update(pomodoro::reopen);
    cx.run_until_parked();
    assert!(cx.update(|cx| pomodoro::window(cx)).is_some());
}

#[gpui_kit::test]
fn the_bar_menu_and_the_keys_work_in_the_pomodoro_window(cx: &mut TestAppContext) {
    start(cx);
    open(cx);
    let window = cx.update(|cx| pomodoro::open(cx).unwrap());
    cx.run_until_parked();
    let mut at = None;
    ui(cx, window, |window, _| {
        let right = window.find("pomodoro-face-menu").bounds();
        at = Some(gpui_kit::point(right.left() - px(40.), right.center().y));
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

    let help = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            malakt_mahoz::keys_help::opened(window, cx).is_some()
        })
        .unwrap()
    };
    assert!(!help(cx));
    cx.dispatch_action(window, malakt_mahoz::shortcuts::ShowKeys);
    cx.run_until_parked();
    assert!(help(cx));
}

#[gpui_kit::test]
fn an_error_closes_with_its_button(cx: &mut TestAppContext) {
    start(cx);
    open(cx);
    let window = cx.update(|cx| pomodoro::open(cx).unwrap());
    cx.run_until_parked();
    cx.update(|cx| pomodoro::shared(cx).update(cx, |p, cx| p.fail("f2kw8rbq".into(), cx)));
    ui(cx, window, |window, _| {
        assert_eq!(window.find("pomodoro-error").label(), Some("f2kw8rbq"))
    });
    click(cx, window, "pomodoro-error-close");
    assert!(!found(cx, window, "pomodoro-error"));
    cx.update(|cx| assert!(pomodoro::shared(cx).read(cx).error.is_none()));
}

#[gpui_kit::test]
fn style_layers_follow_the_tool_while_the_window_is_open(cx: &mut TestAppContext) {
    use malakt_core::face::{Face, Owner};
    use malakt_mahoz::theme::{self, Choice};
    start(cx);
    cx.update(|cx| theme::set_floating(true, cx).unwrap());
    open(cx);
    let window = cx.update(|cx| pomodoro::open(cx).unwrap());
    cx.run_until_parked();
    click(cx, window, "pomodoro-face-menu");
    ui(cx, window, |window, _| {
        for label in ["背景", "配色", "フォント", "休憩終了音"] {
            assert!(window.try_find_by_label(label).is_some());
        }
    });
    press(cx, window, "escape");
    cx.update(|cx| {
        let style = db::shared(cx)
            .read(cx)
            .store
            .clock_style(Owner::Pomodoro)
            .unwrap();
        assert_eq!(style, Default::default());
    });
    click(cx, window, "pomodoro-face-menu");
    ui(cx, window, |window, cx| {
        let at = window.find_by_label("背景").bounds().center();
        window.pointer_move(at, None, cx);
    });
    pick(cx, window, "朝もや");
    cx.update(|cx| {
        assert_eq!(
            pomodoro::shared(cx).read(cx).style.background,
            "plugin:studio/mist"
        );
        db::shared(cx).update(cx, |db, cx| {
            let args = serde_json::json!({
                "action": "set_settings",
                "background": "plugin:studio/iris",
                "accent": "#c154ac",
                "font": "serif",
                "sound": "plugin:studio/wood"
            });
            malakt_ai::tools::execute(&mut db.store, None, "pomodoro", &args).unwrap();
            cx.notify();
        });
    });
    cx.run_until_parked();
    for face in [Face::Ring, Face::Minimal, Face::Analog] {
        cx.update(|cx| pomodoro::shared(cx).update(cx, |s, cx| s.set_face(face, cx)));
        cx.run_until_parked();
        ui(cx, window, |window, _| {
            assert_eq!(window.find("pomodoro-time").label(), Some("25:00"));
            assert!(window.try_find("clock-style-background").is_some());
        });
        for choice in [Choice::Light, Choice::Dark] {
            ui(cx, window, |window, cx| {
                theme::set(choice, window, cx).unwrap()
            });
            round_corners_show_what_is_around(cx, window, &format!("{face:?} {choice:?}"));
        }
        cx.update(|cx| {
            let expected = pomodoro::shared(cx).read(cx).style.clone();
            assert_eq!(expected.background, "plugin:studio/iris");
            assert_eq!(expected.font, "serif");
            assert_eq!(expected.accent, "#c154ac");
            assert_eq!(expected.sound, "plugin:studio/wood");
            assert_eq!(
                expected,
                db::shared(cx)
                    .read(cx)
                    .store
                    .clock_style(Owner::Pomodoro)
                    .unwrap()
            );
        });
    }
}

#[gpui_kit::test]
fn a_session_split_between_two_tasks_adds_up_on_each_task(cx: &mut TestAppContext) {
    start(cx);
    let (main, view) = open(cx);
    let first = add_task(cx, "k4vn8czt");
    let second = add_task(cx, "p2qw7rjb");
    let window = cx.update(|cx| pomodoro::open(cx).unwrap());
    cx.run_until_parked();

    click(cx, window, "pomodoro-task");
    input(cx, window, "k4vn");
    click(cx, window, ("pomodoro-pick", 0usize));
    assert_eq!(timer(cx).task_id.as_deref(), Some(first.as_str()));
    click(cx, window, "pomodoro-toggle");
    rewind(cx, 10 * 60_000);

    click(cx, window, "pomodoro-task");
    click(cx, window, "pomodoro-search");
    input(cx, window, "p2qw");
    click(cx, window, ("pomodoro-pick", 0usize));
    assert_eq!(timer(cx).task_id.as_deref(), Some(second.as_str()));
    rewind(cx, 5 * 60_000);

    click(cx, window, "pomodoro-skip");
    assert_eq!(timer(cx).phase, Phase::ShortBreak);
    ui(cx, window, |window, _| {
        assert_eq!(window.find("pomodoro-phase").label(), Some("休憩"));
    });
    let (first_count, first_secs) =
        cx.update(|cx| db::shared(cx).read(cx).store.work_total(&first).unwrap());
    let (second_count, second_secs) =
        cx.update(|cx| db::shared(cx).read(cx).store.work_total(&second).unwrap());
    assert_eq!((first_count, second_count), (1, 1));
    assert!(
        (10 * 60..10 * 60 + 30).contains(&first_secs),
        "{first_secs}"
    );
    assert!(
        (5 * 60..5 * 60 + 30).contains(&second_secs),
        "{second_secs}"
    );

    cx.update_window(main, |_, window, cx| {
        view.update(cx, |v, cx| v.open_panel(&first, window, cx))
    })
    .unwrap();
    ui(cx, main, |window, _| {
        assert_eq!(window.find("work-total").label(), Some("10 分（1 回）"));
    });
    cx.update_window(main, |_, window, cx| {
        view.update(cx, |v, cx| v.open_panel(&second, window, cx))
    })
    .unwrap();
    ui(cx, main, |window, _| {
        assert_eq!(window.find("work-total").label(), Some("5 分（1 回）"));
    });

    click(cx, window, "pomodoro-toggle");
    rewind(cx, 2 * 60_000);
    click(cx, window, "pomodoro-stop");
    let t = timer(cx);
    assert_eq!((t.phase, t.run()), (Phase::Work, Run::Ready));
    let (all_count, all_secs) =
        cx.update(|cx| db::shared(cx).read(cx).store.work_total_since(0).unwrap());
    assert_eq!(all_count, 2);
    assert!((15 * 60..15 * 60 + 30).contains(&all_secs), "{all_secs}");
}

#[gpui_kit::test]
fn deleting_the_running_task_keeps_the_timer_and_moves_on_to_another(cx: &mut TestAppContext) {
    start(cx);
    open(cx);
    let doomed = add_task(cx, "n5yx2gje");
    let next = add_task(cx, "z6pt3hrc");
    let window = cx.update(|cx| pomodoro::open(cx).unwrap());
    cx.run_until_parked();

    click(cx, window, "pomodoro-task");
    input(cx, window, "n5yx");
    click(cx, window, ("pomodoro-pick", 0usize));
    assert_eq!(timer(cx).task_id.as_deref(), Some(doomed.as_str()));
    click(cx, window, "pomodoro-toggle");
    rewind(cx, 4 * 60_000);

    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store.delete_task(&doomed).unwrap();
            cx.notify();
        })
    });
    cx.run_until_parked();
    click(cx, window, "pomodoro-toggle");
    assert_eq!(timer(cx).task_id, None);
    assert_eq!(timer(cx).run(), Run::Paused);

    click(cx, window, "pomodoro-task");
    input(cx, window, "z6pt");
    click(cx, window, ("pomodoro-pick", 0usize));
    assert_eq!(timer(cx).task_id.as_deref(), Some(next.as_str()));
    click(cx, window, "pomodoro-toggle");
    assert_eq!(timer(cx).run(), Run::Running);
    rewind(cx, 3 * 60_000);
    click(cx, window, "pomodoro-stop");
    assert_eq!(timer(cx).run(), Run::Ready);

    let (next_count, next_secs) =
        cx.update(|cx| db::shared(cx).read(cx).store.work_total(&next).unwrap());
    assert_eq!(next_count, 1);
    assert!((3 * 60..3 * 60 + 30).contains(&next_secs), "{next_secs}");
    let (all_count, all_secs) =
        cx.update(|cx| db::shared(cx).read(cx).store.work_total_since(0).unwrap());
    assert_eq!(all_count, 2);
    assert!((7 * 60..7 * 60 + 30).contains(&all_secs), "{all_secs}");
    ui(cx, window, |window, _| {
        assert!(window.try_find_by_label("n5yx2gje").is_none());
    });
}

#[gpui_kit::test]
fn completing_and_moving_the_running_task_keeps_its_time_and_the_next_task_starts_clean(
    cx: &mut TestAppContext,
) {
    start(cx);
    let (main, view) = open(cx);
    let first = add_task(cx, "f6hz3sxo");
    let second = add_task(cx, "m1jc9dtw");
    let workspace = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store.create_workspace(None, "v5ng8bqr").unwrap().id
        })
    });
    let window = cx.update(|cx| pomodoro::open(cx).unwrap());
    cx.run_until_parked();

    click(cx, window, "pomodoro-task");
    input(cx, window, "f6hz");
    click(cx, window, ("pomodoro-pick", 0usize));
    click(cx, window, "pomodoro-toggle");
    rewind(cx, 2 * 60_000);

    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store
                .set_status_as(&first, malakt_core::Status::Completed, None)
                .unwrap();
            db.store.move_task(&first, Some(&workspace)).unwrap();
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert_eq!(timer(cx).task_id.as_deref(), Some(first.as_str()));
    assert_eq!(timer(cx).run(), Run::Running);

    click(cx, window, "pomodoro-task");
    input(cx, window, "m1jc");
    click(cx, window, ("pomodoro-pick", 0usize));
    assert_eq!(timer(cx).task_id.as_deref(), Some(second.as_str()));
    assert_eq!(timer(cx).run(), Run::Running);
    rewind(cx, 60_000);
    click(cx, window, "pomodoro-stop");

    let (first_count, first_secs) =
        cx.update(|cx| db::shared(cx).read(cx).store.work_total(&first).unwrap());
    let (second_count, second_secs) =
        cx.update(|cx| db::shared(cx).read(cx).store.work_total(&second).unwrap());
    assert_eq!((first_count, second_count), (1, 1));
    assert!((2 * 60..2 * 60 + 30).contains(&first_secs), "{first_secs}");
    assert!((60..60 + 30).contains(&second_secs), "{second_secs}");
    cx.update_window(main, |_, window, cx| {
        view.update(cx, |v, cx| v.open_panel(&first, window, cx))
    })
    .unwrap();
    ui(cx, main, |window, _| {
        assert_eq!(window.find("work-total").label(), Some("2 分（1 回）"));
    });
    let t = timer(cx);
    assert_eq!((t.phase, t.run()), (Phase::Work, Run::Ready));
}

#[gpui_kit::test]
fn a_changed_length_runs_through_the_controls_and_goes_on_after_reopening(cx: &mut TestAppContext) {
    start(cx);
    open(cx);
    let window = cx.update(|cx| pomodoro::open(cx).unwrap());
    cx.run_until_parked();
    click(cx, window, "pomodoro-settings");
    click(cx, window, "pomodoro-work-down");
    click(cx, window, "pomodoro-work-down");
    assert_eq!(settings(cx).work, 15);
    click(cx, window, "pomodoro-back");
    ui(cx, window, |window, _| {
        assert_eq!(window.find("pomodoro-time").label(), Some("15:00"));
    });

    click(cx, window, "pomodoro-toggle");
    assert_eq!((timer(cx).run(), timer(cx).length), (Run::Running, 15 * 60));
    click(cx, window, "pomodoro-toggle");
    assert_eq!(timer(cx).run(), Run::Paused);
    click(cx, window, "pomodoro-toggle");
    assert_eq!(timer(cx).run(), Run::Running);
    rewind(cx, 5 * 60_000);
    ui(cx, window, |window, _| {
        assert_eq!(window.find("pomodoro-time").label(), Some("10:00"));
    });

    cx.update_window(window, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| pomodoro::window(cx)), None);
    assert_eq!((timer(cx).run(), timer(cx).length), (Run::Running, 15 * 60));
    let window = cx.update(|cx| pomodoro::open(cx).unwrap());
    cx.run_until_parked();
    ui(cx, window, |window, _| {
        assert_eq!(window.find("pomodoro-time").label(), Some("10:00"));
        assert_eq!(window.find("pomodoro-toggle").label(), Some("一時停止"));
    });

    click(cx, window, "pomodoro-skip");
    ui(cx, window, |window, _| {
        assert_eq!(window.find("pomodoro-phase").label(), Some("休憩"));
        assert_eq!(window.find("pomodoro-time").label(), Some("05:00"));
    });
    click(cx, window, "pomodoro-stop");
    let t = timer(cx);
    assert_eq!((t.phase, t.run(), t.done), (Phase::Work, Run::Ready, 0));
    ui(cx, window, |window, _| {
        assert_eq!(window.find("pomodoro-time").label(), Some("15:00"));
    });
}

#[gpui_kit::test]
fn four_rounds_reach_the_long_break_and_a_task_changed_midway_splits_the_time(
    cx: &mut TestAppContext,
) {
    start(cx);
    let _main = open(cx);
    let first = add_task(cx, "k4vn8czt");
    let second = add_task(cx, "p2qw7rjb");
    let window = cx.update(|cx| pomodoro::open(cx).unwrap());
    cx.run_until_parked();

    click(cx, window, "pomodoro-task");
    input(cx, window, "k4vn");
    click(cx, window, ("pomodoro-pick", 0usize));
    assert_eq!(timer(cx).task_id.as_deref(), Some(first.as_str()));
    click(cx, window, "pomodoro-toggle");
    rewind(cx, 25 * 60_000);
    assert_eq!(timer(cx).phase, Phase::ShortBreak);
    click(cx, window, "pomodoro-toggle");
    rewind(cx, 5 * 60_000);
    assert_eq!(timer(cx).phase, Phase::Work);
    assert_eq!(timer(cx).done, 1);

    click(cx, window, "pomodoro-toggle");
    rewind(cx, 10 * 60_000);
    click(cx, window, "pomodoro-task");
    click(cx, window, "pomodoro-search");
    input(cx, window, "p2qw");
    click(cx, window, ("pomodoro-pick", 0usize));
    assert_eq!(timer(cx).task_id.as_deref(), Some(second.as_str()));
    rewind(cx, 15 * 60_000);
    assert_eq!(timer(cx).phase, Phase::ShortBreak);
    assert_eq!(timer(cx).done, 2);

    for _ in 0..2 {
        click(cx, window, "pomodoro-toggle");
        rewind(cx, 5 * 60_000);
        assert_eq!(timer(cx).phase, Phase::Work);
        click(cx, window, "pomodoro-toggle");
        rewind(cx, 25 * 60_000);
    }
    let t = timer(cx);
    assert_eq!(
        (t.phase, t.run(), t.done),
        (Phase::LongBreak, Run::Ready, 4)
    );
    ui(cx, window, |window, _| {
        assert_eq!(window.find("pomodoro-phase").label(), Some("長い休憩"));
        assert_eq!(window.find("pomodoro-time").label(), Some("15:00"));
    });

    let (first_count, first_secs) =
        cx.update(|cx| db::shared(cx).read(cx).store.work_total(&first).unwrap());
    let (second_count, second_secs) =
        cx.update(|cx| db::shared(cx).read(cx).store.work_total(&second).unwrap());
    assert!(
        (35 * 60 - 5..35 * 60 + 30).contains(&first_secs),
        "{first_secs}"
    );
    assert!(
        (65 * 60 - 5..65 * 60 + 30).contains(&second_secs),
        "{second_secs}"
    );
    let (all_count, all_secs) =
        cx.update(|cx| db::shared(cx).read(cx).store.work_total_since(0).unwrap());
    assert_eq!(all_count, first_count + second_count);
    assert_eq!(all_secs, first_secs + second_secs);
}

#[gpui_kit::test]
fn renaming_the_running_task_elsewhere_keeps_the_time_on_it_and_the_break_shows_the_new_title(
    cx: &mut TestAppContext,
) {
    start(cx);
    open(cx);
    let task = add_task(cx, "k3vw8ld2");
    let window = cx.update(|cx| pomodoro::open(cx).unwrap());
    cx.run_until_parked();

    click(cx, window, "pomodoro-task");
    input(cx, window, "k3vw");
    click(cx, window, ("pomodoro-pick", 0usize));
    click(cx, window, "pomodoro-toggle");
    rewind(cx, 3 * 60_000);

    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let draft = TaskDraft {
                title: "q9mz4rtx".into(),
                ..TaskDraft::default()
            };
            db.store.update_task(&task, &draft).unwrap();
            cx.notify();
        })
    });
    cx.run_until_parked();
    ui(cx, window, |window, _| {
        assert_eq!(window.find("pomodoro-task").label(), Some("q9mz4rtx"))
    });

    click(cx, window, "pomodoro-skip");
    assert_eq!(timer(cx).phase, Phase::ShortBreak);
    ui(cx, window, |window, _| {
        assert_eq!(window.find("pomodoro-phase").label(), Some("休憩"));
        assert_eq!(window.find("pomodoro-task").label(), Some("q9mz4rtx"))
    });

    let (count, secs) = cx.update(|cx| db::shared(cx).read(cx).store.work_total(&task).unwrap());
    assert_eq!(count, 1);
    assert!((3 * 60..3 * 60 + 30).contains(&secs), "{secs}");
}

#[gpui_kit::test]
fn a_task_deleted_elsewhere_leaves_the_open_task_page(cx: &mut TestAppContext) {
    start(cx);
    open(cx);
    let doomed = add_task(cx, "n5yx2gje");
    add_task(cx, "z6pt3hrc");
    let window = cx.update(|cx| pomodoro::open(cx).unwrap());
    cx.run_until_parked();
    click(cx, window, "pomodoro-task");
    ui(cx, window, |window, _| {
        assert!(window.try_find_by_label("n5yx2gje").is_some());
    });
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store.delete_task(&doomed).unwrap();
            cx.notify();
        })
    });
    cx.run_until_parked();
    ui(cx, window, |window, _| {
        assert!(window.try_find_by_label("n5yx2gje").is_none());
        assert!(window.try_find_by_label("z6pt3hrc").is_some());
    });
}

#[gpui_kit::test]
fn moving_and_completing_the_running_task_then_undoing_both_keeps_its_time_on_it(
    cx: &mut TestAppContext,
) {
    start(cx);
    open(cx);
    let task = add_task(cx, "b8ld2nsk");
    let workspace = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store.create_workspace(None, "e3yq6fgm").unwrap().id
        })
    });
    let window = cx.update(|cx| pomodoro::open(cx).unwrap());
    cx.run_until_parked();

    click(cx, window, "pomodoro-task");
    input(cx, window, "b8ld");
    click(cx, window, ("pomodoro-pick", 0usize));
    click(cx, window, "pomodoro-toggle");
    rewind(cx, 2 * 60_000);

    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store.move_task(&task, Some(&workspace)).unwrap();
            db.store
                .set_status_as(&task, malakt_core::Status::Completed, None)
                .unwrap();
            cx.notify();
        })
    });
    cx.run_until_parked();
    ui(cx, window, |window, _| {
        let time = window.find("pomodoro-time");
        let shown = time.label().unwrap_or_default();
        assert!(
            shown.starts_with("22:") || shown.starts_with("23:"),
            "{shown}"
        );
    });
    assert_eq!(timer(cx).task_id.as_deref(), Some(task.as_str()));
    assert_eq!(timer(cx).run(), Run::Running);

    let undone = cx.update(|cx| db::shared(cx).update(cx, |db, _| db.store.undo().unwrap()));
    assert!(undone);
    cx.run_until_parked();
    cx.update(|cx| {
        let store = &db::shared(cx).read(cx).store;
        let back = store.task(&task).unwrap();
        assert_eq!(back.status, malakt_core::Status::NeedsAction);
        assert_eq!(back.workspace_id, None);
    });
    assert_eq!(timer(cx).task_id.as_deref(), Some(task.as_str()));
    assert_eq!(timer(cx).run(), Run::Running);

    click(cx, window, "pomodoro-stop");
    let (count, secs) = cx.update(|cx| db::shared(cx).read(cx).store.work_total(&task).unwrap());
    assert_eq!(count, 1);
    assert!((2 * 60..2 * 60 + 30).contains(&secs), "{secs}");
    assert_eq!(timer(cx).run(), Run::Ready);
}

#[gpui_kit::test]
fn deleting_the_running_task_and_undoing_it_brings_the_task_back_and_its_timer_can_count_again(
    cx: &mut TestAppContext,
) {
    start(cx);
    open(cx);
    let task = add_task(cx, "s3hk7dwq");
    let window = cx.update(|cx| pomodoro::open(cx).unwrap());
    cx.run_until_parked();

    click(cx, window, "pomodoro-task");
    input(cx, window, "s3hk");
    click(cx, window, ("pomodoro-pick", 0usize));
    click(cx, window, "pomodoro-toggle");
    rewind(cx, 4 * 60_000);

    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store.delete_task(&task).unwrap();
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert_eq!(timer(cx).task_id, None);
    assert_eq!(timer(cx).run(), Run::Running);

    assert!(cx.update(|cx| db::shared(cx).update(cx, |db, _| db.store.undo().unwrap())));
    cx.run_until_parked();
    cx.update(|cx| {
        let title = db::shared(cx).read(cx).store.task(&task).unwrap().title;
        assert_eq!(title, "s3hk7dwq");
    });
    assert_eq!(timer(cx).run(), Run::Running);

    click(cx, window, "pomodoro-task");
    input(cx, window, "s3hk");
    click(cx, window, ("pomodoro-pick", 0usize));
    assert_eq!(timer(cx).task_id.as_deref(), Some(task.as_str()));
    rewind(cx, 60_000);
    click(cx, window, "pomodoro-stop");

    let (count, secs) = cx.update(|cx| db::shared(cx).read(cx).store.work_total(&task).unwrap());
    assert_eq!(count, 1);
    assert!(secs >= 60, "{secs}");
    ui(cx, window, |window, _| {
        assert_eq!(window.find("pomodoro-time").label(), Some("25:00"));
    });
}

fn start_with_lock(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    malakt_core::lock::enable(&mut store).unwrap();
    cx.update(|cx| {
        cx.set_global(MediaSender(Arc::new(|_| Ok(()))));
        cx.set_global(NowPlayingReader(Arc::new(|| Ok(None))));
        cx.set_global(TrackReading(false));
        malakt_mahoz::init(store, cx)
    });
    cx.update(db::unlock);
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_running_pomodoro_keeps_its_task_and_time_through_a_lock_an_unlock_and_a_window_reopen(
    cx: &mut TestAppContext,
) {
    start_with_lock(cx);
    open(cx);
    let task = add_task(cx, "w7ug4hxb");
    let window = cx.update(|cx| pomodoro::open(cx).unwrap());
    cx.run_until_parked();

    click(cx, window, "pomodoro-task");
    input(cx, window, "w7ug");
    click(cx, window, ("pomodoro-pick", 0usize));
    click(cx, window, "pomodoro-toggle");
    rewind(cx, 10 * 60_000);

    cx.update(db::lock_now);
    cx.run_until_parked();
    cx.update(db::unlock);
    cx.run_until_parked();
    assert_eq!(timer(cx).task_id.as_deref(), Some(task.as_str()));
    assert_eq!(timer(cx).run(), Run::Running);
    assert_eq!(timer(cx).phase, Phase::Work);
    ui(cx, window, |window, _| {
        let time = window.find("pomodoro-time");
        let shown = time.label().unwrap_or_default();
        assert!(shown.starts_with("14:5") || shown == "15:00", "{shown}");
    });

    cx.update(malakt_mahoz::session::quitting);
    let _ = cx.update_window(window, |_, window, _| window.remove_window());
    cx.run_until_parked();
    cx.update(pomodoro::reopen);
    cx.run_until_parked();
    let window = cx.update(|cx| pomodoro::window(cx)).unwrap();
    assert_eq!(timer(cx).task_id.as_deref(), Some(task.as_str()));
    assert_eq!(timer(cx).run(), Run::Running);
    ui(cx, window, |window, _| {
        let time = window.find("pomodoro-time");
        let shown = time.label().unwrap_or_default();
        assert!(shown.starts_with("14:5") || shown == "15:00", "{shown}");
        assert_eq!(window.find("pomodoro-phase").label(), Some("作業"));
    });

    click(cx, window, "pomodoro-stop");
    let (count, secs) = cx.update(|cx| db::shared(cx).read(cx).store.work_total(&task).unwrap());
    assert_eq!(count, 1);
    assert!((10 * 60..10 * 60 + 30).contains(&secs), "{secs}");
}
