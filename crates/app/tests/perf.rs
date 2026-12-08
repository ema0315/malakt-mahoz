mod common;

use std::time::{Duration, Instant};

use gpui_kit::test::TestWindowExt;
use gpui_kit::{px, size, AnyWindowHandle, AppContext, Entity, TestAppContext};
use malakt_core::{Status, Store, TaskDraft};
use malakt_mahoz::{db, MainView, Nav};

const TASKS: usize = 10_000;

fn task_count() -> usize {
    std::env::var("MALAKT_PERF_TASKS")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(TASKS)
}
const WORKSPACES: usize = 20;

fn seed() -> (Store, Vec<String>) {
    let mut store = match std::env::var_os("MALAKT_PERF_DB") {
        Some(path) => Store::open(std::path::Path::new(&path)).unwrap(),
        None => Store::open_in_memory().unwrap(),
    };
    let workspaces = fill(&mut store);
    (store, workspaces)
}

fn fill(store: &mut Store) -> Vec<String> {
    let me = store.create_person("Me", true).unwrap();
    let other = store.create_person("Lorem", false).unwrap();
    let mut workspaces: Vec<String> = Vec::new();
    for i in 0..WORKSPACES {
        let parent = (i % 2 == 1).then(|| workspaces[i - 1].clone());
        let ws = store
            .create_workspace(parent.as_deref(), &format!("Workspace {i}"))
            .unwrap();
        workspaces.push(ws.id);
    }
    for i in 0..task_count() {
        let draft = TaskDraft {
            title: format!("Lorem ipsum dolor sit amet {i}"),
            description: "consectetur adipiscing elit ".repeat(8),
            status: match i % 5 {
                0 => Status::Completed,
                1 => Status::InProcess,
                _ => Status::NeedsAction,
            },
            priority: (i % 4) as u8,
            due: (i % 3 == 0).then(|| format!("2026-12-{:02}", i % 28 + 1)),
            assignee_ids: match i % 3 {
                0 => vec![me.id.clone()],
                1 => vec![other.id.clone()],
                _ => vec![],
            },
            categories: vec![format!("cat{}", i % 7)],
            ..Default::default()
        };
        store
            .create_task(Some(&workspaces[i % WORKSPACES]), &draft)
            .unwrap();
    }
    workspaces
}

fn open(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<MainView>) {
    let scale = malakt_mahoz::UI_SCALE;
    common::open(cx, size(px(1280. * scale), px(800. * scale)))
}

fn only() -> Option<String> {
    std::env::var("MALAKT_PERF_ONLY").ok()
}

fn measure(name: &str, runs: usize, mut f: impl FnMut()) {
    let runs = match only() {
        Some(only) if !name.contains(&only) => return,
        Some(_) => runs * 10,
        None => runs,
    };
    let mut times: Vec<Duration> = (0..runs)
        .map(|_| {
            let started = Instant::now();
            f();
            started.elapsed()
        })
        .collect();
    times.sort();
    report(name, times[times.len() / 2]);
}

fn measure_inside(name: &str, runs: usize, mut f: impl FnMut() -> Duration) {
    let runs = match only() {
        Some(only) if !name.contains(&only) => return,
        Some(_) => runs * 10,
        None => runs,
    };
    let mut times: Vec<Duration> = (0..runs).map(|_| f()).collect();
    times.sort();
    report(name, times[times.len() / 2]);
}

fn report(name: &str, time: Duration) {
    println!("perf\t{name}\t{:.3} ms", time.as_secs_f64() * 1000.);
}

fn frame(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.update_window(window, |_, window, cx| window.render_frame(cx))
        .unwrap();
}

#[gpui_kit::test]
#[ignore = "があった mise run perf という"]
fn perf(cx: &mut TestAppContext) {
    let (store, workspaces) = seed();
    cx.update(|cx| malakt_mahoz::init(store, cx));

    let started = Instant::now();
    let (window, view) = open(cx);
    frame(cx, window);
    cx.run_until_parked();
    report("いう考もなかったから別段恐ろ", started.elapsed());

    let go = |cx: &mut TestAppContext, nav: Nav| {
        cx.update_window(window, |_, window, cx| {
            view.update(cx, |v, cx| v.go(nav, cx));
            window.render_frame(cx);
        })
        .unwrap();
        cx.run_until_parked();
    };

    measure("々を捕えて煮て食", 50, || {
        cx.update_window(window, |_, window, cx| {
            view.update(cx, |_, cx| cx.notify());
            window.render_frame(cx);
        })
        .unwrap();
    });

    let mut flip = false;
    measure("すべてのタスク（1 とそ）を開く", 9, || {
        flip = !flip;
        go(cx, if flip { Nav::All } else { Nav::Home });
    });
    go(cx, Nav::All);
    cx.update(|cx| assert_eq!(view.read(cx).tasks.len(), task_count()));

    measure(
        "獰悪な種族であったそうだこの書生",
        50,
        || {
            cx.update_window(window, |_, window, cx| {
                view.update(cx, |_, cx| cx.notify());
                window.render_frame(cx);
            })
            .unwrap();
        },
    );

    measure(
        "読み直す（であったそう・ほかのウィンドウの変更）",
        9,
        || {
            cx.update_window(window, |_, window, cx| {
                view.update(cx, |v, cx| v.reload(cx));
                window.render_frame(cx);
            })
            .unwrap();
        },
    );

    let ids: Vec<String> = cx.update(|cx| {
        view.read(cx)
            .tasks
            .iter()
            .take(40)
            .map(|t| t.id.clone())
            .collect()
    });
    let mut n = 0;
    measure("タスクの状態を変える", 19, || {
        let id = ids[n % ids.len()].clone();
        let status = if (n / ids.len()).is_multiple_of(2) {
            Status::InProcess
        } else {
            Status::NeedsAction
        };
        n += 1;
        cx.update_window(window, |_, window, cx| {
            view.update(cx, |v, cx| v.set_status(&id, status, cx));
            window.render_frame(cx);
        })
        .unwrap();
        cx.run_until_parked();
        frame(cx, window);
    });

    measure_inside(
        "始めて人間というものを（憶してい）",
        19,
        || {
            let id = ids[n % ids.len()].clone();
            let status = if (n / ids.len()).is_multiple_of(2) {
                Status::InProcess
            } else {
                Status::NeedsAction
            };
            n += 1;
            let time = cx.update(|cx| {
                view.update(cx, |v, cx| {
                    let started = Instant::now();
                    v.set_status(&id, status, cx);
                    started.elapsed()
                })
            });
            cx.run_until_parked();
            time
        },
    );
    measure_inside("読み直す（憶してい）", 19, || {
        let id = ids[n % ids.len()].clone();
        let status = if (n / ids.len()).is_multiple_of(2) {
            Status::InProcess
        } else {
            Status::NeedsAction
        };
        n += 1;
        cx.update(|cx| {
            db::shared(cx).update(cx, |db, _| {
                db.store.set_task_status(&id, status).unwrap();
            });
            view.update(cx, |v, cx| {
                let started = Instant::now();
                v.reload(cx);
                started.elapsed()
            })
        })
    });

    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click("task-search", cx);
        window.render_frame(cx);
    })
    .unwrap();
    let mut typed = 0;
    measure("検索に 1 彼の掌に", 9, || {
        typed += 1;
        let text = if typed % 2 == 1 { "9" } else { "1" };
        cx.update_window(window, |_, window, cx| {
            window.input(text, cx);
            window.render_frame(cx);
        })
        .unwrap();
        cx.run_until_parked();
        frame(cx, window);
    });
    cx.update_window(window, |_, window, cx| {
        window.click("task-search-clear", cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();

    let mut k = 0;
    measure("タスクの詳細を開く", 19, || {
        let id = ids[k % ids.len()].clone();
        k += 1;
        cx.update_window(window, |_, window, cx| {
            view.update(cx, |v, cx| v.open_panel(&id, window, cx));
            window.render_frame(cx);
        })
        .unwrap();
        cx.run_until_parked();
        frame(cx, window);
    });

    let mut w = 0;
    measure(
        "ワークスペース（500 件）たただ彼の掌",
        19,
        || {
            w += 1;
            go(cx, Nav::Workspace(workspaces[w % WORKSPACES].clone()));
        },
    );

    measure("ホームを開く", 9, || go(cx, Nav::Home));

    measure("2 ていた事だけは", 50, || {
        cx.update(|cx| {
            db::shared(cx).update(cx, |db, _| {
                let _ = db.changed_outside();
                let _ = db.sweep_repeats(&malakt_core::view::now());
            });
        });
    });
}

#[gpui_kit::test]
#[ignore = "があった mise run perf という"]
fn another_process_write(a: &mut TestAppContext, b: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    let task = {
        let mut store = Store::open(&path).unwrap();
        fill(&mut store);
        store.all_tasks().unwrap()[0].id.clone()
    };
    let ((to_child, parent_in), (to_parent, child_in)) = malakt_mahoz::ipc::wire::pair();
    a.update(|cx| malakt_mahoz::init(Store::open(&path).unwrap(), cx));
    let me = a.update(|cx| malakt_mahoz::ipc::add_child(to_child, parent_in, cx));
    b.update(|cx| malakt_mahoz::ipc::attach_parent(to_parent, child_in, me, |_| {}, cx));
    b.update(|cx| malakt_mahoz::init(Store::open(&path).unwrap(), cx));
    let (window, view) = open(b);
    b.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| v.go(Nav::All, cx));
        window.render_frame(cx);
    })
    .unwrap();
    for _ in 0..4 {
        a.run_until_parked();
        b.run_until_parked();
    }
    let mut done = false;
    measure_inside(
        "ほかのプロセスがタスクの状態を変える",
        19,
        || {
            done = !done;
            let status = if done {
                Status::Completed
            } else {
                Status::NeedsAction
            };
            let started = Instant::now();
            a.update(|cx| {
                db::shared(cx).update(cx, |db, cx| {
                    db.store.set_task_status(&task, status).unwrap();
                    cx.notify();
                })
            });
            a.run_until_parked();
            b.run_until_parked();
            frame(b, window);
            b.run_until_parked();
            started.elapsed()
        },
    );
}

#[test]
#[ignore = "があった mise run perf という"]
fn sync_input() {
    let mut store = Store::open_in_memory().unwrap();
    let workspaces = fill(&mut store);
    let found: Vec<malakt_caldav::http::Found> = (0..WORKSPACES)
        .map(|i| malakt_caldav::http::Found {
            href: format!("/dav/q7xk2mvp{i}/"),
            name: format!("q7xk2mvp{i}"),
            read_only: false,
        })
        .collect();
    let account = store
        .add_caldav_account(
            "https://dav.q7xk2mvp.example/",
            "me",
            "q7xk2mvp",
            &[],
            &found,
        )
        .unwrap();
    for (calendar, workspace) in store
        .caldav_calendars(&account.id)
        .unwrap()
        .iter()
        .zip(&workspaces)
    {
        store
            .link_caldav_calendar(&calendar.id, Some(workspace))
            .unwrap();
    }
    let mut server = malakt_caldav::memory::Shared::new(malakt_caldav::memory::Memory::new());
    let started = Instant::now();
    let input = store.caldav_input(&account.id).unwrap();
    report("同期に渡すタスクを読む（最初）", started.elapsed());
    let started = Instant::now();
    let outcome = malakt_caldav::sync(&mut server, &input);
    report("同期（最初、別スレッド）", started.elapsed());
    let started = Instant::now();
    store.apply_caldav(&account.id, &outcome).unwrap();
    report("同期の結果を保存する（最初）", started.elapsed());
    measure("同期に渡すタスクを読む", 9, || {
        let input = store.caldav_input(&account.id).unwrap();
        let mut size = 0;
        for local in &input.locals {
            size += serde_json::to_string(&local.fields).unwrap().len();
        }
        assert!(size > 0);
    });
    let input = store.caldav_input(&account.id).unwrap();
    let outcome = malakt_caldav::sync(&mut server, &input);
    measure("同期の結果を保存する", 9, || {
        store.apply_caldav(&account.id, &outcome).unwrap();
    });
}

#[gpui_kit::test]
#[ignore = "があった mise run perf という"]
fn settings(cx: &mut TestAppContext) {
    use malakt_mahoz::state::{CustomizeSection, Modal, SettingsPage};
    let (store, _) = seed();
    cx.update(|cx| malakt_mahoz::init(store, cx));
    let (window, view) = open(cx);
    frame(cx, window);
    cx.run_until_parked();
    let next = |cx: &mut TestAppContext| {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(16));
        cx.simulate_window_frame(window);
    };
    let timed = |cx: &mut TestAppContext,
                 act: &mut dyn FnMut(&mut gpui_kit::Window, &mut gpui_kit::App)| {
        let started = Instant::now();
        cx.update_window(window, |_, window, cx| act(window, cx))
            .unwrap();
        cx.simulate_window_frame(window);
        started.elapsed()
    };
    let close = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            view.update(cx, |v, cx| {
                v.modal = Modal::None;
                cx.notify();
            })
        });
        for _ in 0..20 {
            next(cx);
        }
    };
    let opening = |window: &mut gpui_kit::Window, cx: &mut gpui_kit::App| {
        view.update(cx, |v, cx| v.open_appearance(window, cx));
    };
    measure_inside("no settings redraw everything", 20, || {
        timed(cx, &mut |_, cx| view.update(cx, |_, cx| cx.notify()))
    });
    measure_inside("settings open (first frame)", 9, || {
        close(cx);
        timed(cx, &mut |window, cx| opening(window, cx))
    });
    cx.update(|cx| view.update(cx, |v, _| v.motion = true));
    measure_inside("settings open with motion (all frames)", 5, || {
        close(cx);
        let mut time = timed(cx, &mut |window, cx| opening(window, cx));
        for _ in 0..14 {
            let started = Instant::now();
            next(cx);
            time += started.elapsed();
        }
        time
    });
    measure_inside("settings close with motion (all frames)", 5, || {
        close(cx);
        cx.update_window(window, |_, window, cx| opening(window, cx))
            .unwrap();
        for _ in 0..20 {
            next(cx);
        }
        let mut time = timed(cx, &mut |_, cx| {
            view.update(cx, |v, cx| {
                v.modal = Modal::None;
                cx.notify();
            })
        });
        for _ in 0..10 {
            let started = Instant::now();
            next(cx);
            time += started.elapsed();
        }
        time
    });
    cx.update(|cx| view.update(cx, |v, _| v.motion = false));
    close(cx);
    cx.update_window(window, |_, window, cx| opening(window, cx))
        .unwrap();
    for _ in 0..5 {
        next(cx);
    }
    let at = cx
        .update_window(window, |_, window, _| {
            window.find("appearance-scroll").bounds().center()
        })
        .unwrap();
    let full = malakt_mahoz::part::redraw_counts().1;
    let mut down = true;
    let mut moved = 0;
    measure_inside("settings scroll frame", 60, || {
        moved += 1;
        if moved % 40 == 0 {
            down = !down;
        }
        let delta = if down { -60. } else { 60. };
        timed(cx, &mut |window, cx| {
            window.dispatch_event(
                gpui_kit::PlatformInput::Scroll(gpui_kit::ScrollEvent {
                    position: at,
                    delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(delta))),
                    ..Default::default()
                }),
                cx,
            );
        })
    });
    println!(
        "perf\tsettings scroll full redraws\t{}",
        malakt_mahoz::part::redraw_counts().1 - full
    );
    let full = malakt_mahoz::part::redraw_counts().1;
    let mut hover = 0;
    measure_inside("settings hover frame", 60, || {
        hover += 1;
        let y = at.y + px(((hover * 37) % 400) as f32 - 200.);
        timed(cx, &mut |window, cx| {
            window.dispatch_event(
                gpui_kit::PlatformInput::MouseMove(gpui_kit::MouseMoveEvent {
                    position: gpui_kit::point(at.x, y),
                    ..Default::default()
                }),
                cx,
            );
        })
    });
    println!(
        "perf\tsettings hover full redraws\t{}",
        malakt_mahoz::part::redraw_counts().1 - full
    );
    let pages = SettingsPage::ALL;
    let mut p = 0;
    measure_inside("settings page jump", 22, || {
        p += 1;
        let page = pages[p % pages.len()];
        let mut time = timed(cx, &mut |window, cx| {
            view.update(cx, |v, cx| v.show_settings_page(page, window, cx))
        });
        let started = Instant::now();
        next(cx);
        time += started.elapsed();
        time
    });
    measure_inside("settings redraw everything", 20, || {
        timed(cx, &mut |_, cx| view.update(cx, |_, cx| cx.notify()))
    });
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.show_settings_page(SettingsPage::ALL[0], window, cx)
        })
    })
    .unwrap();
    next(cx);
    let words = ["f", "fo", "fon", "fo", "f", ""];
    let mut typed = 0;
    measure_inside("settings search 1 char", 24, || {
        let word = words[typed % words.len()];
        typed += 1;
        timed(cx, &mut |window, cx| {
            view.update(cx, |v, cx| {
                v.inputs
                    .customize_search
                    .update(cx, |s, cx| s.set_value(word, window, cx))
            })
        })
    });
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.show_appearance_section(CustomizeSection::Display, window, cx)
        })
    })
    .unwrap();
    next(cx);
    next(cx);
    let switch = cx
        .update_window(window, |_, window, _| {
            window.find("cards-switch").bounds().center()
        })
        .unwrap();
    measure_inside("settings switch", 20, || {
        let mut time = timed(cx, &mut |window, cx| {
            window.dispatch_event(
                gpui_kit::PlatformInput::MouseDown(gpui_kit::MouseDownEvent {
                    position: switch,
                    button: gpui_kit::MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
            window.dispatch_event(
                gpui_kit::PlatformInput::MouseUp(gpui_kit::MouseUpEvent {
                    position: switch,
                    button: gpui_kit::MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
        });
        let started = Instant::now();
        next(cx);
        time += started.elapsed();
        time
    });
}

fn notice_count() -> usize {
    std::env::var("MALAKT_PERF_NOTICES")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(50_000)
}

#[gpui_kit::test]
#[ignore = "があった mise run perf という"]
fn notices(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let tasks: Vec<String> = (0..200)
        .map(|i| {
            let draft = TaskDraft {
                title: format!("q7xk2mvp {i}"),
                ..Default::default()
            };
            store.create_task(None, &draft).unwrap().id
        })
        .collect();
    let seeded = Instant::now();
    for i in 0..notice_count() {
        let dedupe = format!("p{i}");
        let chat = format!("c{}", i % 50);
        if i % 2 == 0 {
            store
                .add_bot_comment_notice("q7xk2mvp", "m2kx9pqa", &chat, &dedupe, &tasks[i % 200])
                .unwrap();
        } else {
            store
                .add_bot_check_in_notice("q7xk2mvp", "m2kx9pqa", &chat, &dedupe)
                .unwrap();
        }
    }
    let ids: Vec<String> = store
        .notices(usize::MAX >> 1)
        .unwrap()
        .into_iter()
        .map(|n| n.id)
        .collect();
    store.mark_notices_delivered(&ids).unwrap();
    report("通知を入れる", seeded.elapsed());

    let started = Instant::now();
    cx.update(|cx| malakt_mahoz::init(store, cx));
    let (window, view) = open(cx);
    frame(cx, window);
    cx.run_until_parked();
    report("起動して最初の絵", started.elapsed());

    measure("読み直す", 19, || {
        cx.update(|cx| view.update(cx, |v, cx| v.reload(cx)));
    });

    measure("データの変更を知らせる", 19, || {
        cx.update(|cx| db::shared(cx).update(cx, |_, cx| cx.notify()));
        cx.run_until_parked();
    });

    let mut open = false;
    measure("通知の一覧を開く・閉じる", 19, || {
        open = !open;
        cx.update_window(window, |_, window, cx| {
            view.update(cx, |v, cx| {
                v.modal = if open {
                    malakt_mahoz::Modal::Notices
                } else {
                    malakt_mahoz::Modal::None
                };
                cx.notify();
            });
            window.render_frame(cx);
        })
        .unwrap();
    });

    let mut c = 0;
    measure("会話の通知を既読にする", 19, || {
        c += 1;
        cx.update(|cx| {
            db::shared(cx).update(cx, |db, _| {
                db.store.mark_chat_notices_read(&format!("x{c}")).unwrap();
            })
        });
    });
    measure("タスクの通知を既読にする", 19, || {
        c += 1;
        cx.update(|cx| {
            db::shared(cx).update(cx, |db, _| {
                db.store.mark_task_notices_read(&format!("x{c}")).unwrap();
            })
        });
    });

    measure("2 秒ごとの見回り", 50, || {
        cx.update(|cx| {
            db::shared(cx).update(cx, |db, _| {
                let _ = db.changed_outside();
                let _ = db.expire_notices(db::unix_now());
            });
        });
    });
}
