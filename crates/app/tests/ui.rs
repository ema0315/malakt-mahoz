use gpui_kit::component::input::InputState;
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{
    px, size, AnyWindowHandle, AppContext, Bounds, Entity, Modifiers, MouseButton, Pixels, Point,
    Size, TestAppContext, WindowBounds, WindowOptions,
};
use malakt_core::view::Tab;
use malakt_core::{lock, DueRule, Role, Roles, Scope, Status, Store, TaskFilter};
use malakt_mahoz::passkey::{Failure, Passkey};
use malakt_mahoz::{db, CommentMode, MainView, Modal, Nav};

fn start(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    store.set_due_alert_hour(0).unwrap();
    cx.update(|cx| malakt_mahoz::init(store, cx));
}

fn open(cx: &mut TestAppContext, window_size: Size<Pixels>) -> (AnyWindowHandle, Entity<MainView>) {
    cx.update(|cx| {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: Point::default(),
                size: window_size,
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

fn passkey(
    cx: &mut TestAppContext,
    answer: Result<(), Failure>,
) -> std::sync::Arc<std::sync::Mutex<Vec<String>>> {
    let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = asked.clone();
    cx.update(|cx| {
        cx.set_global(Passkey(std::sync::Arc::new(move |request| {
            log.lock().unwrap().push(request.action);
            answer.clone()
        })))
    });
    asked
}

fn enable_lock(cx: &mut TestAppContext) {
    cx.update(|cx| db::shared(cx).update(cx, |db, _| lock::enable(&mut db.store).unwrap()));
}

fn win(width: f32, height: f32) -> Size<Pixels> {
    let scale = malakt_mahoz::UI_SCALE;
    size(px(width * scale), px(height * scale))
}

fn wide() -> Size<Pixels> {
    win(1280., 800.)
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

fn unseen(window: &gpui_kit::Window, id: impl Into<gpui_kit::ElementId>) -> bool {
    window.try_find(id).is_none_or(|found| !found.visible())
}

fn store<R>(cx: &mut TestAppContext, f: impl FnOnce(&Store) -> R) -> R {
    cx.update(|cx| f(&db::shared(cx).read(cx).store))
}

fn all_tasks(cx: &mut TestAppContext) -> Vec<malakt_core::Task> {
    store(cx, |s| s.tasks(Scope::All, &TaskFilter::default()).unwrap())
}

#[gpui_kit::test]
fn works_right_after_first_launch(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());

    ui(cx, window, |window, cx| {
        window.click("nav-all", cx);
        window.click("quick-add", cx);
        window.input("たそうだこ", cx);
        window.press("enter", cx);
    });
    let tasks = all_tasks(cx);
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].title, "たそうだこ");
    assert_eq!(tasks[0].workspace_id, None);
    ui(cx, window, |window, cx| {
        assert_eq!(window.find("quick-add").value(), Some(""));
        window.input("から別段", cx);
        window.click("quick-add-submit", cx);
    });
    assert_eq!(all_tasks(cx).len(), 2);

    ui(cx, window, |window, cx| window.click("nav-unfiled", cx));
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.nav, Nav::Unfiled);
        assert_eq!(view.visible.len(), 2);
        assert_eq!((view.counts.open, view.counts.closed), (2, 0));
    });
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
    let opened = cx
        .update(|cx| view.read(cx).panel.clone())
        .expect("詳細が開く");

    ui(cx, window, |window, cx| window.click("to-completed", cx));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
    let task = store(cx, |s| s.task(&opened).unwrap());
    assert_eq!(task.status, Status::Completed);
    assert_eq!(task.percent, 100);
    assert!(store(cx, |s| s.comments(&opened).unwrap()).is_empty());
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.modal, Modal::None);
        assert_eq!((view.counts.open, view.counts.closed), (1, 1));
        assert_eq!(
            view.visible.len(),
            1,
            "一番獰悪な種族であったそうだこの書生"
        );
    });

    ui(cx, window, |window, cx| window.click("tab-closed", cx));
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.query.tab, Tab::Closed);
        assert_eq!(view.visible.len(), 1);
    });
}

#[gpui_kit::test]
fn tasks_only_others_hold_go_to_the_others_tab(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    let phj6yuzl = cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| {
                s.create_person("自分", true)?;
                let phj6yuzl = s.create_person("zcqb7stw", false)?.id;
                let draft = |title: &str, people: Vec<String>| malakt_core::TaskDraft {
                    title: title.into(),
                    assignee_ids: people,
                    ..Default::default()
                };
                s.create_task(None, &draft("て煮て食うとい", vec![phj6yuzl.clone()]))?;
                s.create_task(None, &draft("人間中で一", vec![]))?;
                Ok(phj6yuzl)
            })
            .unwrap()
        })
    });
    ui(cx, window, |window, cx| {
        window.click("nav-all", cx);
        window.click("quick-add", cx);
        window.input("の書生とい", cx);
        window.press("enter", cx);
    });
    let titles = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let v = view.read(cx);
            let mut t: Vec<String> = v
                .visible
                .iter()
                .map(|&i| v.tasks[i].title.clone())
                .collect();
            t.sort();
            t
        })
    };
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.query.tab, Tab::Open);
        assert_eq!((v.counts.open, v.counts.closed, v.counts.others), (2, 0, 1));
    });
    assert_eq!(titles(cx), ["の書生とい", "人間中で一"]);

    ui(cx, window, |window, cx| window.click("tab-others", cx));
    cx.update(|cx| assert_eq!(view.read(cx).query.tab, Tab::Others));
    assert_eq!(titles(cx), ["て煮て食うとい"]);

    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
    ui(cx, window, |window, cx| window.click("p-assignees", cx));
    ui(cx, window, |window, cx| window.click(("p-as", 0usize), cx));
    let task = all_tasks(cx)
        .into_iter()
        .find(|t| t.title == "て煮て食うとい")
        .unwrap();
    assert_eq!(task.assignee_ids.len(), 2);
    assert!(task.assignee_ids.contains(&phj6yuzl));
    assert!(titles(cx).is_empty());
    cx.update(|cx| assert_eq!(view.read(cx).counts.others, 0));
}

#[gpui_kit::test]
fn nested_workspaces_and_filing_later(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());

    ui(cx, window, |window, cx| {
        window.click("nav-all", cx);
        window.click("quick-add", cx);
        window.input("たしかもあ", cx);
        window.press("enter", cx);
    });
    let unfiled = all_tasks(cx).remove(0);

    ui(cx, window, |window, cx| window.click("add-workspace", cx));
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.modal, Modal::None);
        assert!(view.workspace_naming.as_ref().is_some_and(|n| n.created));
    });
    let parent = store(cx, |s| s.workspaces().unwrap()).remove(0);
    assert_eq!(parent.name, malakt_mahoz::state::NEW_WORKSPACE_NAME);
    ui(cx, window, |window, cx| {
        assert!(window.find("workspace-name-input").visible());
        window.input("族であったそ", cx);
        window.press("enter", cx);
    });
    let parent = store(cx, |s| s.workspaces().unwrap()).remove(0);
    assert_eq!(parent.name, "族であったそ");
    cx.update(|cx| assert_eq!(view.read(cx).workspace_naming, None));
    cx.update(|cx| assert_eq!(view.read(cx).nav, Nav::Workspace(parent.id.clone())));

    ui(cx, window, |window, cx| {
        window.click(("ws-more", 0usize), cx)
    });
    for key in ["down", "down", "down", "enter"] {
        ui(cx, window, |window, cx| window.press(key, cx));
    }
    ui(cx, window, |window, cx| window.input("会場", cx));
    ui(cx, window, |window, cx| window.click("quick-add", cx));
    cx.update(|cx| assert_eq!(view.read(cx).workspace_naming, None));
    let all = store(cx, |s| s.workspaces().unwrap());
    let child = all
        .iter()
        .find(|w| w.name == "会場")
        .expect("も思わなか")
        .clone();
    assert_eq!(child.parent_id.as_deref(), Some(parent.id.as_str()));

    ui(cx, window, |window, cx| {
        window.click("quick-add", cx);
        window.input("た所でニャ", cx);
        window.press("enter", cx);
    });
    let inside = store(cx, |s| s.tasks(&child.id, &TaskFilter::default()).unwrap());
    assert_eq!(inside.len(), 1);
    assert_eq!(inside[0].title, "た所でニャ");

    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(parent.id.clone()), cx)));
    cx.update(|cx| {
        assert_eq!(
            (view.read(cx).rows.len(), view.read(cx).visible.len()),
            (1, 0)
        )
    });
    ui(cx, window, |window, cx| {
        window.click(("folder-toggle", 0usize), cx)
    });
    cx.update(|cx| assert_eq!(view.read(cx).visible.len(), 1));

    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.go(Nav::Unfiled, cx);
            v.toggle_selected(&unfiled.id, cx);
            v.modal = Modal::MoveTasks(v.selected_ids());
            v.move_tasks_to(Some(child.id.clone()), cx);
        })
    });
    cx.run_until_parked();
    assert_eq!(
        store(cx, |s| s.task(&unfiled.id).unwrap())
            .workspace_id
            .as_deref(),
        Some(child.id.as_str())
    );
    cx.update(|cx| {
        let view = view.read(cx);
        assert!(view.visible.is_empty(), "と浮いた時ばかりは");
        assert!(view.selected.is_empty());
        assert_eq!(view.open_counts.get(&child.id), Some(&2));
    });

    ui(cx, window, |window, cx| window.click("add-workspace", cx));
    ui(cx, window, |window, cx| window.press("enter", cx));
    let all = store(cx, |s| s.workspaces().unwrap());
    assert_eq!(all.len(), 3);
    let added = all
        .iter()
        .find(|w| w.name == malakt_mahoz::state::NEW_WORKSPACE_NAME)
        .expect("新規ワークスペース")
        .id
        .clone();
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.workspace_naming, None);
        assert_eq!(view.nav, Nav::Workspace(added.clone()));
    });

    let rename = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            view.update(cx, |v, cx| v.rename_workspace(added.clone(), window, cx))
        })
        .unwrap();
        cx.run_until_parked();
    };
    rename(cx);
    cx.update(|cx| {
        let naming = view
            .read(cx)
            .workspace_naming
            .clone()
            .expect("とんと見当がつか");
        assert!(!naming.created);
    });
    ui(cx, window, |window, cx| {
        window.press("backspace", cx);
        window.press("enter", cx);
    });
    assert_eq!(
        store(cx, |s| s.workspace(&added).unwrap()).name,
        malakt_mahoz::state::NEW_WORKSPACE_NAME
    );
    rename(cx);
    ui(cx, window, |window, cx| window.input("かったただ", cx));
    ui(cx, window, |window, cx| window.press("escape", cx));
    cx.update(|cx| assert_eq!(view.read(cx).workspace_naming, None));
    assert_eq!(
        store(cx, |s| s.workspace(&added).unwrap()).name,
        malakt_mahoz::state::NEW_WORKSPACE_NAME
    );
    rename(cx);
    ui(cx, window, |window, cx| {
        window.input("は猫であ", cx);
        window.press("enter", cx);
    });
    assert_eq!(store(cx, |s| s.workspace(&added).unwrap()).name, "は猫であ");
}

#[gpui_kit::test]
fn windows_share_changes(cx: &mut TestAppContext) {
    start(cx);
    let (first, first_view) = open(cx, wide());
    let (second, second_view) = open(cx, win(900., 700.));
    cx.update(|cx| {
        first_view.update(cx, |v, cx| v.go(Nav::All, cx));
        second_view.update(cx, |v, cx| v.go(Nav::All, cx));
    });

    ui(cx, first, |window, cx| {
        window.click("quick-add", cx);
        window.input("あるしかしその当", cx);
        window.press("enter", cx);
    });
    ui(cx, second, |_, _| {});
    cx.update(|cx| {
        assert_eq!(first_view.read(cx).visible.len(), 1);
        assert_eq!(second_view.read(cx).visible.len(), 1);
        assert_eq!(second_view.read(cx).tasks[0].title, "あるしかしその当");
    });

    let id = all_tasks(cx).remove(0).id;
    ui(cx, second, |window, cx| window.click(("title", 0usize), cx));
    cx.update(|cx| assert_eq!(second_view.read(cx).panel.as_deref(), Some(id.as_str())));
    cx.update(|cx| {
        first_view.update(cx, |v, cx| {
            v.modal = Modal::DeleteTasks(vec![id.clone()]);
            v.confirm_delete_tasks(cx);
        })
    });
    cx.run_until_parked();
    ui(cx, second, |_, _| {});
    cx.update(|cx| {
        assert_eq!(second_view.read(cx).panel, None);
        assert!(second_view.read(cx).visible.is_empty());
    });
}

#[gpui_kit::test]
fn lock_hides_every_window(cx: &mut TestAppContext) {
    start(cx);
    let (first, first_view) = open(cx, wide());
    let (_second, second_view) = open(cx, wide());

    enable_lock(cx);
    cx.update(db::lock_now);
    cx.run_until_parked();
    cx.update(|cx| {
        assert!(!first_view.read(cx).unlocked(cx));
        assert!(!second_view.read(cx).unlocked(cx));
    });

    let asked = passkey(cx, Err(Failure::Denied));
    ui(cx, first, |window, cx| window.click("unlock", cx));
    cx.update(|cx| {
        assert!(!first_view.read(cx).unlocked(cx));
        assert!(!first_view.read(cx).verifying(cx));
        assert_eq!(
            first_view.read(cx).error.as_deref(),
            Some("パスキーで確認できませんでした")
        );
    });
    assert_eq!(*asked.lock().unwrap(), ["ロックを解除"]);

    passkey(cx, Ok(()));
    ui(cx, first, |window, cx| window.click("unlock", cx));
    cx.update(|cx| {
        assert!(first_view.read(cx).unlocked(cx));
        assert!(
            second_view.read(cx).unlocked(cx),
            "たばかりである吾輩は猫である"
        );
        assert!(first_view.read(cx).error.is_none());
    });
}

#[gpui_kit::test]
fn lock_changes_only_after_the_passkey(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    let enabled = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).lock_enabled(cx));

    passkey(cx, Err(Failure::Unavailable));
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.enable_lock(window, cx))
    });
    assert!(!enabled(cx));
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).error.as_deref(),
            Some("この端末にはパスキーがありません")
        )
    });

    let asked = passkey(cx, Ok(()));
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.enable_lock(window, cx))
    });
    assert!(enabled(cx));
    cx.update(|cx| assert!(view.read(cx).unlocked(cx), "ている吾輩はここで始めて人"));

    passkey(cx, Err(Failure::Denied));
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.disable_lock(window, cx))
    });
    assert!(enabled(cx));

    let asked_again = passkey(cx, Ok(()));
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.disable_lock(window, cx))
    });
    assert!(!enabled(cx));
    assert_eq!(*asked.lock().unwrap(), ["ロックを有効にする"]);
    assert_eq!(*asked_again.lock().unwrap(), ["ロックを無効にする"]);
}

#[gpui_kit::test]
fn one_passkey_prompt_at_a_time(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    enable_lock(cx);
    cx.update(db::lock_now);
    let asked = passkey(cx, Ok(()));
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.request_unlock(window, cx);
            v.request_unlock(window, cx);
            assert!(v.verifying(cx));
        })
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(asked.lock().unwrap().len(), 1);
    cx.update(|cx| assert!(view.read(cx).unlocked(cx)));
}

#[gpui_kit::test]
fn lock_now_while_disabled_does_nothing(cx: &mut TestAppContext) {
    start(cx);
    let (_window, view) = open(cx, wide());
    cx.update(db::lock_now);
    cx.run_until_parked();
    cx.update(|cx| assert!(view.read(cx).unlocked(cx)));
}

fn start_pair(a: &mut TestAppContext, b: &mut TestAppContext, path: &std::path::Path) {
    let ((to_child, parent_in), (to_parent, child_in)) = malakt_mahoz::ipc::wire::pair();
    a.update(|cx| malakt_mahoz::init(Store::open(path).unwrap(), cx));
    let me = a.update(|cx| malakt_mahoz::ipc::add_child(to_child, parent_in, cx));
    b.update(|cx| malakt_mahoz::ipc::attach_parent(to_parent, child_in, me, |_| {}, cx));
    b.update(|cx| malakt_mahoz::init(Store::open(path).unwrap(), cx));
    pump(a, b);
}

fn pump(a: &mut TestAppContext, b: &mut TestAppContext) {
    for _ in 0..4 {
        a.run_until_parked();
        b.run_until_parked();
    }
}

fn tasks_here(cx: &mut TestAppContext) -> malakt_core::Tasks {
    cx.update(|cx| db::shared(cx).read(cx).store.all_tasks().unwrap())
}

fn task_here(cx: &mut TestAppContext, id: &str) -> std::sync::Arc<malakt_core::Task> {
    tasks_here(cx)
        .iter()
        .find(|task| task.id == id)
        .cloned()
        .unwrap()
}

#[gpui_kit::test]
fn a_task_changed_in_one_process_is_patched_in_the_others_without_reading_the_rest(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
    c: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    let (kept, moved) = {
        let mut store = Store::open(&path).unwrap();
        let draft = |title: &str| malakt_core::TaskDraft {
            title: title.into(),
            ..Default::default()
        };
        (
            store
                .create_task(None, &draft("吾輩は猫である"))
                .unwrap()
                .id,
            store
                .create_task(None, &draft("名前はまだ無い"))
                .unwrap()
                .id,
        )
    };
    start_pair(a, b, &path);
    let ((to_child, parent_in), (to_parent, child_in)) = malakt_mahoz::ipc::wire::pair();
    let me = a.update(|cx| malakt_mahoz::ipc::add_child(to_child, parent_in, cx));
    c.update(|cx| malakt_mahoz::ipc::attach_parent(to_parent, child_in, me, |_| {}, cx));
    c.update(|cx| malakt_mahoz::init(Store::open(&path).unwrap(), cx));
    let settle = |a: &mut TestAppContext, b: &mut TestAppContext, c: &mut TestAppContext| {
        for _ in 0..4 {
            a.run_until_parked();
            b.run_until_parked();
            c.run_until_parked();
        }
    };
    settle(a, b, c);
    let before = [
        task_here(a, &kept),
        task_here(b, &kept),
        task_here(c, &kept),
    ];
    let change = |cx: &mut TestAppContext, status: malakt_core::Status| {
        cx.update(|cx| {
            db::shared(cx).update(cx, |db, cx| {
                db.store.set_task_status(&moved, status).unwrap();
                cx.notify();
            })
        })
    };
    change(b, malakt_core::Status::Completed);
    settle(a, b, c);
    for cx in [&mut *a, &mut *b, &mut *c] {
        assert_eq!(task_here(cx, &moved).status, malakt_core::Status::Completed);
    }
    change(a, malakt_core::Status::InProcess);
    settle(a, b, c);
    for cx in [&mut *a, &mut *b, &mut *c] {
        assert_eq!(task_here(cx, &moved).status, malakt_core::Status::InProcess);
    }
    for (cx, before) in [&mut *a, &mut *b, &mut *c].into_iter().zip(&before) {
        assert!(std::sync::Arc::ptr_eq(&task_here(cx, &kept), before));
        let version = cx.update(|cx| db::shared(cx).read(cx).store.tasks_version());
        let changes = cx.update(|cx| {
            db::shared(cx)
                .read(cx)
                .store
                .task_changes(version - 1)
                .unwrap()
                .1
        });
        assert_eq!(changes, malakt_core::Changes::Tasks(vec![moved.clone()]));
    }
    b.update(malakt_mahoz::ipc::close);
    c.update(malakt_mahoz::ipc::close);
    settle(a, b, c);
}

fn unlocked(cx: &mut TestAppContext) -> bool {
    cx.update(|cx| db::shared(cx).read(cx).unlocked)
}

#[gpui_kit::test]
fn lock_is_the_same_in_another_process_window(a: &mut TestAppContext, b: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    lock::enable(&mut Store::open(&path).unwrap()).unwrap();
    start_pair(a, b, &path);
    let (_main, _) = open(a, wide());
    let (window, view) = open(b, wide());
    pump(a, b);
    assert!(
        !unlocked(a) && !unlocked(b),
        "ロックを有効にしてあれば、ロックして始まる"
    );
    a.update(db::unlock);
    pump(a, b);
    assert!(unlocked(b), "親で解除しても、子が開かない");
    b.update(db::lock_now);
    pump(a, b);
    assert!(
        !unlocked(a) && !unlocked(b),
        "子でロックしても、親がロックしない"
    );
    passkey(b, Ok(()));
    ui(b, window, |window, cx| window.click("unlock", cx));
    pump(a, b);
    b.update(|cx| assert!(view.read(cx).unlocked(cx)));
    assert!(unlocked(a), "子で解除しても、親が開かない");
    a.update(|cx| db::shared(cx).update(cx, |db, _| db.last_input = 0));
    b.update(db::note_input);
    pump(a, b);
    let seen = a.update(|cx| db::shared(cx).read(cx).last_input);
    assert!(seen > 0, "子の操作が親に届かない");
    b.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            lock::set_auto_after(&mut db.store, Some(1)).unwrap();
            db.last_input = 0;
        });
        db::lock_if_idle(db::unix_now(), cx);
    });
    pump(a, b);
    assert!(
        unlocked(a) && unlocked(b),
        "子が自分の操作だけを見てロックした"
    );
}

#[gpui_kit::test]
fn one_passkey_unlocks_every_window_in_every_process(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    use malakt_mahoz::PaneMode;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    lock::enable(&mut Store::open(&path).unwrap()).unwrap();
    start_pair(a, b, &path);
    let (first, _) = open(a, wide());
    let (second, _) = open(a, wide());
    let (third, _) = open(b, wide());
    let bots = b.update(|cx| malakt_mahoz::open_ai_window(PaneMode::ChatWindow, cx).unwrap());
    pump(a, b);
    let shows_unlock = |a: &mut TestAppContext, b: &mut TestAppContext, locked: bool| {
        for window in [first, second] {
            ui(a, window, |window, _| {
                assert_eq!(window.try_find("unlock").is_some(), locked)
            });
        }
        for window in [third, bots] {
            ui(b, window, |window, _| {
                assert_eq!(window.try_find("unlock").is_some(), locked)
            });
        }
    };
    shows_unlock(a, b, true);

    let asked_here = passkey(a, Ok(()));
    let asked_there = passkey(b, Ok(()));
    ui(b, bots, |window, cx| window.click("unlock", cx));
    pump(a, b);
    assert_eq!(*asked_there.lock().unwrap(), ["ロックを解除"]);
    assert!(asked_here.lock().unwrap().is_empty());
    assert!(unlocked(a) && unlocked(b));
    shows_unlock(a, b, false);

    a.update(db::lock_now);
    pump(a, b);
    shows_unlock(a, b, true);
    ui(a, second, |window, cx| window.click("unlock", cx));
    pump(a, b);
    assert_eq!(*asked_here.lock().unwrap(), ["ロックを解除"]);
    assert_eq!(asked_there.lock().unwrap().len(), 1);
    shows_unlock(a, b, false);
}

#[gpui_kit::test]
fn a_passkey_open_in_another_process_is_the_only_one(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    lock::enable(&mut Store::open(&path).unwrap()).unwrap();
    start_pair(a, b, &path);
    let (window, view) = open(a, wide());
    let (_there, there_view) = open(b, wide());
    pump(a, b);
    let request = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            view.update(cx, |v, cx| v.request_unlock(window, cx))
        })
        .unwrap();
    };

    b.update(|cx| assert!(db::begin_verifying(cx)));
    pump(a, b);
    a.update(|cx| assert!(view.read(cx).verifying(cx)));
    a.update(|cx| assert!(!db::begin_verifying(cx)));
    let asked = passkey(a, Ok(()));
    request(a);
    pump(a, b);
    assert!(asked.lock().unwrap().is_empty());
    assert!(!unlocked(a));

    b.update(db::end_verifying);
    pump(a, b);
    a.update(|cx| assert!(!view.read(cx).verifying(cx)));
    b.update(|cx| assert!(!there_view.read(cx).verifying(cx)));
    request(a);
    pump(a, b);
    assert_eq!(*asked.lock().unwrap(), ["ロックを解除"]);
    assert!(unlocked(a) && unlocked(b));
    b.update(|cx| assert!(!there_view.read(cx).verifying(cx)));

    b.update(|cx| assert!(db::begin_verifying(cx)));
    pump(a, b);
    a.update(|cx| assert!(view.read(cx).verifying(cx)));
    b.update(malakt_mahoz::ipc::close);
    pump(a, b);
    a.update(|cx| assert!(!view.read(cx).verifying(cx)));
}

#[gpui_kit::test]
fn a_main_window_in_another_process_is_saved_by_the_parent(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    use malakt_mahoz::{child, session};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    start_pair(a, b, &path);
    a.update(child::serve);
    let (_main, _) = a.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    pump(a, b);
    let saved = |cx: &mut TestAppContext| -> Vec<(String, String)> {
        cx.update(|cx| session::saved(cx))
            .into_iter()
            .map(|s| (s.nav, s.q))
            .collect()
    };
    let stored = |cx: &mut TestAppContext| cx.update(|cx| session::stored(cx)).len();
    let asked = session::WindowState {
        nav: "all".into(),
        q: "k3vq9mzt".into(),
        ..Default::default()
    };
    let arg = child::Open::Main(Some(Box::new(asked))).arg();
    let open = child::Open::parse(&arg).expect("名前はまだ無いどこ");
    b.update(|cx| child::open_here(&open, cx)).unwrap();
    pump(a, b);
    assert_eq!(
        saved(a),
        [
            ("home".to_owned(), String::new()),
            ("all".to_owned(), "k3vq9mzt".to_owned())
        ],
        "あとで聞くとそれは"
    );
    let (second, view) = b.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    pump(a, b);
    view.update(b, |view, cx| view.go(Nav::All, cx));
    pump(a, b);
    assert_eq!(saved(a).len(), 3);
    assert_eq!(saved(a)[2].0, "all", "時は何という考もな");
    assert_eq!(stored(a), 0);
    a.executor()
        .advance_clock(std::time::Duration::from_secs(5 * 60));
    pump(a, b);
    assert_eq!(stored(a), 3, "かったから別段恐ろ");
    drop(view);
    b.update(|cx| {
        second
            .update(cx, |_, window, _| window.remove_window())
            .unwrap()
    });
    pump(a, b);
    assert_eq!(saved(a).len(), 2, "猫である名前はま");
    a.update(session::quitting);
    let first = b.update(|cx| cx.windows()[0]);
    b.update(|cx| {
        first
            .update(cx, |_, window, _| window.remove_window())
            .unwrap()
    });
    pump(a, b);
    assert_eq!(saved(a).len(), 2, "う考もなかったから別段");
    assert_eq!(stored(a), 2);
}

#[gpui_kit::test]
fn closing_the_main_window_ends_the_app_with_windows_in_another_process(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    use malakt_mahoz::{child, ipc, session};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    start_pair(a, b, &path);
    a.update(child::serve);
    a.update(malakt_mahoz::quit_when_main_closes);
    b.update(ipc::watch_windows);
    let (first, _) = a.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    let (second, _) = a.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    let (other, _) = b.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    pump(a, b);
    assert_eq!(a.update(|cx| session::main_window(cx)), Some(first));
    assert_eq!(b.update(|cx| session::main_window(cx)), None);
    assert_eq!(a.update(|cx| ipc::remote_windows(cx).len()), 1);
    ui(b, other, |window, _| {
        assert!(window.try_find("nav-home").is_none());
        assert!(window.find("toggle-sidebar").visible());
    });

    a.update(|cx| second.update(cx, |_, window, _| window.remove_window()))
        .unwrap();
    b.update(|cx| other.update(cx, |_, window, _| window.remove_window()))
        .unwrap();
    pump(a, b);
    assert!(!a.update(session::is_quitting));
    assert!(a.update(|cx| ipc::remote_windows(cx).is_empty()));

    let (_last, view) = b.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    pump(a, b);
    view.update(b, |view, cx| view.go(Nav::All, cx));
    pump(a, b);
    assert_eq!(a.update(|cx| ipc::remote_windows(cx).len()), 1);

    a.update(|cx| first.update(cx, |_, window, _| window.remove_window()))
        .unwrap();
    pump(a, b);
    assert!(a.update(session::is_quitting));
    assert!(a.update(|cx| cx.windows().is_empty()));
    let saved = a.update(|cx| session::saved(cx));
    assert_eq!(
        saved.iter().map(|s| s.nav.as_str()).collect::<Vec<_>>(),
        ["home", "all"]
    );
}

#[gpui_kit::test]
fn ai_view_tools_run_in_the_last_used_window_of_another_process(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    use malakt_mahoz::ai_tools;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    start_pair(a, b, &path);
    let (main, main_view) = a.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    pump(a, b);
    let (_child, child_view) = b.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    child_view.update(b, |view, cx| view.go(Nav::All, cx));
    pump(a, b);
    let args = serde_json::json!({});
    let answer = a
        .update(|cx| ai_tools::run_view_tool_elsewhere("get_screen", &args, None, cx))
        .expect("かしその当時は何と");
    pump(a, b);
    let screen = answer
        .try_recv()
        .expect("れたかとんと見当がつかぬ")
        .unwrap();
    let screen: serde_json::Value = serde_json::from_str(&screen).unwrap();
    assert_eq!(screen["shown"], "all", "ニャー泣いていた事だ");
    a.update(|cx| ai_tools::register(main, main_view.downgrade(), cx));
    assert!(a
        .update(|cx| ai_tools::run_view_tool_elsewhere("get_screen", &args, None, cx))
        .is_none());
}

struct Gate {
    open: bool,
    from_parent: malakt_mahoz::ipc::wire::Inbox,
    to_parent: malakt_mahoz::ipc::wire::Peer,
    from_child: malakt_mahoz::ipc::wire::Inbox,
    to_child: malakt_mahoz::ipc::wire::Peer,
}

impl Gate {
    fn relay(&self) {
        if !self.open {
            return;
        }
        while let Ok(msg) = self.from_parent.0.try_recv() {
            assert!(self.to_child.send(msg));
        }
        while let Ok(msg) = self.from_child.0.try_recv() {
            assert!(self.to_parent.send(msg));
        }
    }
}

fn start_gated_pair(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
    path: &std::path::Path,
) -> Gate {
    use malakt_mahoz::ipc::wire::pair;
    let ((parent_out, parent_in), (to_parent, from_parent)) = pair();
    let ((to_child, from_child), (child_out, child_in)) = pair();
    let gate = Gate {
        open: true,
        from_parent,
        to_parent,
        from_child,
        to_child,
    };
    a.update(|cx| malakt_mahoz::init(Store::open(path).unwrap(), cx));
    let me = a.update(|cx| malakt_mahoz::ipc::add_child(parent_out, parent_in, cx));
    b.update(|cx| malakt_mahoz::ipc::attach_parent(child_out, child_in, me, |_| {}, cx));
    b.update(|cx| malakt_mahoz::init(Store::open(path).unwrap(), cx));
    pump_gated(a, b, &gate);
    gate
}

fn pump_gated(a: &mut TestAppContext, b: &mut TestAppContext, gate: &Gate) {
    for _ in 0..6 {
        a.run_until_parked();
        gate.relay();
        b.run_until_parked();
        gate.relay();
    }
}

#[gpui_kit::test]
fn a_window_does_not_wait_for_a_stuck_process(a: &mut TestAppContext, b: &mut TestAppContext) {
    use malakt_mahoz::session;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    let mut gate = start_gated_pair(a, b, &path);
    a.update(malakt_mahoz::child::serve);
    let (main, main_view) = a.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    let (second, view) = b.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    pump_gated(a, b, &gate);
    let titles = |cx: &mut TestAppContext, view: &Entity<MainView>| -> Vec<String> {
        cx.update(|cx| {
            let v = view.read(cx);
            v.visible
                .iter()
                .map(|&i| v.tasks[i].title.clone())
                .collect()
        })
    };
    let add = |cx: &mut TestAppContext, title: &str| {
        cx.update(|cx| {
            db::shared(cx).update(cx, |db, cx| {
                db.store.add_task_in(None, title).unwrap();
                cx.notify();
            })
        })
    };
    gate.open = false;
    view.update(b, |view, cx| view.go(Nav::All, cx));
    add(b, "q7xk2mvp");
    ui(b, second, |_, _| {});
    ui(b, second, |_, _| {});
    assert_eq!(
        b.update(|cx| view.read(cx).nav.clone()),
        Nav::All,
        "ている吾輩はここで始"
    );
    assert_eq!(titles(b, &view), ["q7xk2mvp"], "ったから別段恐ろしい");
    main_view.update(a, |view, cx| view.go(Nav::All, cx));
    add(a, "z4nw8rtc");
    ui(a, main, |_, _| {});
    assert_eq!(titles(a, &main_view).len(), 2, "せられてぷうわりと浮");
    let saved = |cx: &mut TestAppContext| -> Vec<String> {
        cx.update(|cx| session::saved(cx))
            .into_iter()
            .map(|s| s.nav)
            .collect()
    };
    assert_eq!(saved(a), ["all", "home"]);
    gate.open = true;
    pump_gated(a, b, &gate);
    ui(b, second, |_, _| {});
    assert_eq!(saved(a), ["all", "all"], "我々を捕えて煮");
    assert_eq!(titles(b, &view).len(), 2, "名前はまだ無いどこ");
}

#[gpui_kit::test]
fn only_the_parent_delivers_os_notices(a: &mut TestAppContext, b: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    start_pair(a, b, &path);
    let pending = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            db::shared(cx)
                .read(cx)
                .store
                .undelivered_notices()
                .unwrap()
                .len()
        })
    };
    let (_child, _) = open(b, wide());
    pump(a, b);
    b.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store
                .add_bot_check_in_notice("q7xk2mvp", "m2vx8rjd", "w9tz4bnc", "h5pk7qse")
                .unwrap();
            cx.notify();
        })
    });
    pump(a, b);
    assert_eq!(pending(b), 1, "猫である名前はまだ無いどこで生");
    let (_main, _) = open(a, wide());
    pump(a, b);
    assert_eq!(pending(a), 0, "でも薄暗いじめ");
}

#[gpui_kit::test]
fn a_change_in_another_process_window_shows_at_once(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    start_pair(a, b, &path);
    let (_main, _) = open(a, wide());
    let (_child, _) = open(b, wide());
    pump(a, b);
    let read = |cx: &mut TestAppContext| {
        let count = std::rc::Rc::new(std::cell::Cell::new(0));
        let seen = count.clone();
        cx.update(|cx| {
            cx.observe(&db::shared(cx), move |_, _| seen.set(seen.get() + 1))
                .detach()
        });
        count
    };
    let (in_a, in_b) = (read(a), read(b));
    b.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store.add_task_in(None, "q7zt3wkp").unwrap();
            cx.notify();
        })
    });
    pump(a, b);
    assert!(in_a.get() > 0, "子の変更で、親が読み直さない");
    let before = in_b.get();
    a.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store.add_task_in(None, "m2vx8rjd").unwrap();
            cx.notify();
        })
    });
    pump(a, b);
    assert!(in_b.get() > before, "親の変更で、子が読み直さない");
    b.update(|cx| {
        malakt_mahoz::timer::shared(cx)
            .update(cx, |t, cx| t.act(malakt_core::timer::Op::Start, cx));
        malakt_mahoz::pomodoro::shared(cx).update(cx, |p, cx| {
            p.act(malakt_core::pomodoro::Op::Start { task: None }, cx)
        });
    });
    pump(a, b);
    a.update(|cx| {
        assert!(malakt_mahoz::timer::shared(cx).read(cx).timer.running());
        assert!(malakt_mahoz::pomodoro::shared(cx).read(cx).timer.running());
    });
    a.update(|cx| {
        malakt_mahoz::timer::shared(cx)
            .update(cx, |t, cx| t.act(malakt_core::timer::Op::Pause, cx));
    });
    pump(a, b);
    b.update(|cx| assert!(!malakt_mahoz::timer::shared(cx).read(cx).timer.running()));
    let (a_now, b_now) = (in_a.get(), in_b.get());
    pump(a, b);
    assert_eq!((in_a.get(), in_b.get()), (a_now, b_now));
}

#[gpui_kit::test]
fn header_menu_locks_the_app(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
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
    ui(cx, window, |window, _| {
        for label in ["ロックする", "新しいウィンドウ", "設定", "全画面", "閉じる"]
        {
            assert!(window.try_find_by_label(label).is_some(), "{label} がない");
        }
    });
    pick(cx, window, "ロックする");
    cx.update(|cx| {
        let view = view.read(cx);
        assert!(view.unlocked(cx));
        assert_eq!(view.modal, Modal::Appearance);
        assert_eq!(
            view.appearance_section,
            malakt_mahoz::state::CustomizeSection::Lock
        );
    });
    ui(cx, window, |window, cx| window.press("escape", cx));

    enable_lock(cx);
    right_click_header(cx);
    pick(cx, window, "ロックする");
    cx.update(|cx| assert!(!view.read(cx).unlocked(cx)));

    right_click_header(cx);
    ui(cx, window, |window, _| {
        assert!(window.try_find_by_label("閉じる").is_some());
        assert!(window.try_find_by_label("設定").is_none());
    });
    pick(cx, window, "ロックする");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
}

#[gpui_kit::test]
fn the_screen_state_is_saved_in_batches(cx: &mut TestAppContext) {
    use malakt_mahoz::session;
    use malakt_mahoz::state::Nav;
    start(cx);
    let (_, view) = cx.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    cx.run_until_parked();
    let stored = |cx: &mut TestAppContext| cx.update(|cx| session::stored(cx));
    let navs = |states: Vec<session::WindowState>| -> Vec<String> {
        states.into_iter().map(|s| s.nav).collect()
    };
    let before = navs(stored(cx));
    for nav in [Nav::All, Nav::Home, Nav::All] {
        view.update(cx, |view, cx| view.go(nav, cx));
        cx.run_until_parked();
    }
    assert_eq!(navs(stored(cx)), before);
    assert_eq!(navs(cx.update(|cx| session::saved(cx))), ["all"]);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(5 * 60));
    cx.run_until_parked();
    assert_eq!(navs(stored(cx)), ["all"]);
    view.update(cx, |view, cx| view.go(Nav::Home, cx));
    cx.run_until_parked();
    assert_eq!(navs(stored(cx)), ["all"]);
    cx.update(session::quitting);
    assert_eq!(navs(stored(cx)), ["home"]);
}

#[gpui_kit::test]
fn header_menu_keeps_the_window_on_top(cx: &mut TestAppContext) {
    use malakt_mahoz::{on_top, session};
    start(cx);
    let (window, view) = cx.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    let (second, _) = cx.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    cx.run_until_parked();
    let mut at = None;
    ui(cx, window, |window, _| {
        assert!(window.try_find("window-on-top").is_none());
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
    pick(cx, window, "常に最前面に表示");
    assert!(cx.update(|cx| view.read(cx).on_top));
    ui(cx, window, |window, _| {
        assert!(window.try_find("window-on-top").is_some(), "あとで聞く");
    });
    ui(cx, second, |window, _| {
        assert!(window.try_find("window-on-top").is_none());
    });
    let saved = cx.update(|cx| session::saved(cx));
    assert!(saved[0].on_top);
    assert!(!saved[1].on_top);

    right_click_header(cx);
    ui(cx, window, |window, _| {
        assert!(window.try_find_by_label("最前面の表示を解除").is_some());
        assert!(window.try_find_by_label("常に最前面に表示").is_none());
    });
    ui(cx, window, |window, cx| window.press("escape", cx));

    ui(cx, window, |window, cx| window.click("window-on-top", cx));
    assert!(!cx.update(|cx| view.read(cx).on_top));
    ui(cx, window, |window, _| {
        assert!(window.try_find("window-on-top").is_none());
    });
    assert!(!cx.update(|cx| session::saved(cx))[0].on_top);

    cx.update_window(second, |_, window, cx| on_top::set(window, true, cx))
        .unwrap()
        .unwrap();
    cx.run_until_parked();
    let saved = cx.update(|cx| session::saved(cx));
    assert!(!saved[0].on_top);
    assert!(saved[1].on_top);
    cx.update(session::quitting);
    for w in [second, window] {
        cx.update_window(w, |_, window, _| window.remove_window())
            .unwrap();
    }
    cx.run_until_parked();
    cx.update(|cx| malakt_mahoz::open_saved_windows(cx).unwrap());
    cx.run_until_parked();
    let windows = cx.update(|cx| cx.windows());
    assert_eq!(windows.len(), 2);
    let pinned = windows
        .iter()
        .filter(|w| {
            cx.update_window(**w, |_, window, cx| on_top::is_on(window, cx))
                .unwrap()
        })
        .count();
    assert_eq!(pinned, 1, "2 けは記憶している吾輩は");
}

#[gpui_kit::test]
fn lock_key_locks_or_opens_the_lock_setting(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    enable_lock(cx);
    ui(cx, window, |window, cx| window.press("ctrl-l", cx));
    cx.update(|cx| assert!(view.read(cx).unlocked(cx)));
    ui(cx, window, |window, cx| {
        window.press("secondary-shift-l", cx)
    });
    cx.update(|cx| assert!(!view.read(cx).unlocked(cx)));
}

#[gpui_kit::test]
fn lock_key_without_lock_opens_the_setting(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        window.press("secondary-shift-l", cx)
    });
    cx.update(|cx| {
        let view = view.read(cx);
        assert!(view.unlocked(cx));
        assert_eq!(view.modal, Modal::Appearance);
        assert_eq!(
            view.appearance_section,
            malakt_mahoz::state::CustomizeSection::Lock
        );
    });
}

#[gpui_kit::test]
fn export_then_import(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("書き出し.zip");
    start(cx);
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        window.click("nav-all", cx);
        window.click("quick-add", cx);
        window.input("この書生という", cx);
        window.press("enter", cx);
    });
    cx.update(|cx| view.update(cx, |v, cx| v.export_to(&path, cx)));
    assert!(path.exists());
    cx.update(|cx| assert!(view.read(cx).notice.is_some()));

    let id = all_tasks(cx).remove(0).id;
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.modal = Modal::DeleteTasks(vec![id.clone()]);
            v.confirm_delete_tasks(cx);
        })
    });
    assert!(all_tasks(cx).is_empty());
    cx.update(|cx| view.update(cx, |v, cx| v.import_from(&path, cx)));
    cx.run_until_parked();
    let tasks = all_tasks(cx);
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].id, id);

    let broken = dir.path().join("broken.zip");
    std::fs::write(&broken, b"not a zip").unwrap();
    cx.update(|cx| view.update(cx, |v, cx| v.import_from(&broken, cx)));
    cx.update(|cx| assert!(view.read(cx).error.is_some()));
    assert_eq!(all_tasks(cx).len(), 1);
}

#[gpui_kit::test]
fn all_tasks_show_their_workspace(cx: &mut TestAppContext) {
    start(cx);
    let child = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let s = &mut db.store;
            let parent = s.create_workspace(None, "族であったそ").unwrap();
            let child = s.create_workspace(Some(&parent.id), "会場").unwrap();
            let draft = |title: &str| malakt_core::TaskDraft {
                title: title.into(),
                ..Default::default()
            };
            s.create_task(Some(&child.id), &draft("た所でニャ"))
                .unwrap();
            s.create_task(None, &draft("たそうだこ")).unwrap();
            child.id
        })
    });
    for window_size in [wide(), win(380., 520.)] {
        let (window, view) = open(cx, window_size);
        cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::All, cx)));
        let (filed, unfiled) = cx.update(|cx| {
            let v = view.read(cx);
            let at = |title: &str| {
                v.visible
                    .iter()
                    .position(|&i| v.tasks[i].title == title)
                    .unwrap()
            };
            (at("た所でニャ"), at("たそうだこ"))
        });
        ui(cx, window, |window, cx| {
            assert!(window.try_find(("home", unfiled)).is_none());
            window.click(("home", filed), cx);
        });
        cx.update(|cx| assert_eq!(view.read(cx).nav, Nav::Workspace(child.clone())));
        ui(cx, window, |window, _| {
            assert!(window.try_find(("home", 0usize)).is_none())
        });
    }
}

#[gpui_kit::test]
fn labels_belong_to_their_workspace(cx: &mut TestAppContext) {
    start(cx);
    let (a, a1, b) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let s = &mut db.store;
            let a = s.create_workspace(None, "A").unwrap();
            let a1 = s.create_workspace(Some(&a.id), "A1").unwrap();
            let b = s.create_workspace(None, "B").unwrap();
            let mk = |s: &mut Store, ws: Option<&str>, labels: &[&str]| {
                let draft = malakt_core::TaskDraft {
                    title: "t".into(),
                    categories: labels.iter().map(|l| (*l).to_owned()).collect(),
                    ..Default::default()
                };
                s.create_task(ws, &draft).unwrap();
            };
            mk(s, Some(&a.id), &["PR"]);
            mk(s, Some(&a1.id), &["感じ"]);
            mk(s, Some(&b.id), &["issue", "感じ"]);
            mk(s, None, &["買い物"]);
            (a.id, a1.id, b.id)
        })
    });
    let (window, view) = open(cx, wide());
    let go = |cx: &mut TestAppContext, nav: Nav| {
        cx.update(|cx| view.update(cx, |v, cx| v.go(nav, cx)));
        cx.update(|cx| view.read(cx).categories.clone())
    };
    assert_eq!(go(cx, Nav::Workspace(a.clone())), ["PR", "感じ"]);
    assert_eq!(go(cx, Nav::Workspace(a1.clone())), ["PR", "感じ"]);
    assert_eq!(go(cx, Nav::Workspace(b.clone())), ["issue", "感じ"]);
    assert_eq!(go(cx, Nav::Unfiled), ["買い物"]);
    assert_eq!(go(cx, Nav::All), ["PR", "issue", "感じ", "買い物"]);

    ui(cx, window, |window, _| {
        assert!(window.find("f-category").visible())
    });

    go(cx, Nav::Workspace(a.clone()));
    cx.update(|cx| {
        view.update(cx, |v, _| {
            v.query.category = Some("感じ".into());
            v.refilter();
        })
    });
    go(cx, Nav::Workspace(b.clone()));
    cx.update(|cx| assert_eq!(view.read(cx).query.category.as_deref(), Some("感じ")));
    cx.update(|cx| {
        view.update(cx, |v, _| {
            v.query.category = Some("issue".into());
            v.refilter();
        })
    });
    go(cx, Nav::Workspace(a1.clone()));
    cx.update(|cx| assert_eq!(view.read(cx).query.category, None));

    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let s = &mut db.store;
            let task = s
                .tasks(b.as_str(), &TaskFilter::default())
                .unwrap()
                .remove(0);
            let mut draft = malakt_core::TaskDraft::from(&task);
            draft.categories.push("もあと".into());
            s.update_task(&task.id, &draft).unwrap();
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert_eq!(go(cx, Nav::Workspace(a.clone())), ["PR", "感じ"]);
    assert_eq!(go(cx, Nav::Workspace(b)), ["issue", "もあと", "感じ"]);
}

#[gpui_kit::test]
fn every_screen_renders_at_any_size(cx: &mut TestAppContext) {
    start(cx);
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let s = &mut db.store;
            let w = s.create_workspace(None, "W").unwrap();
            s.create_workspace(Some(&w.id), "子").unwrap();
            let me = s.create_person("自分", true).unwrap();
            let mut d = malakt_core::TaskDraft {
                title: "れてぷう".into(),
                due: Some(malakt_core::view::today()),
                assignee_ids: vec![me.id],
                categories: vec!["けは".into()],
                priority: 1,
                ..Default::default()
            };
            let t = s.create_task(Some(&w.id), &d).unwrap();
            d.title = "見当".into();
            d.parent_id = Some(t.id.clone());
            s.create_task(Some(&w.id), &d).unwrap();
            let c = s.add_comment(&t.id, None, "メモ").unwrap();
            s.set_comment_pinned(&c.id, true).unwrap();
            s.set_task_status(&t.id, Status::InProcess).unwrap();
        })
    });
    for window_size in [win(380., 520.), win(900., 600.), win(1600., 1000.)] {
        let (window, view) = open(cx, window_size);
        let (ws, task) = store(cx, |s| {
            (
                s.workspaces().unwrap().remove(0).id,
                s.tasks(Scope::All, &TaskFilter::default())
                    .unwrap()
                    .remove(0)
                    .id,
            )
        });
        ui(cx, window, |_, _| {});
        for nav in [
            Nav::Home,
            Nav::All,
            Nav::Unfiled,
            Nav::Workspace(ws.clone()),
        ] {
            cx.update(|cx| {
                view.update(cx, |v, cx| {
                    v.sidebar_open = false;
                    v.filters_open = true;
                    v.go(nav.clone(), cx)
                })
            });
            ui(cx, window, |_, _| {});
        }
        cx.update(|cx| view.update(cx, |v, cx| v.toggle_select_all(cx)));
        ui(cx, window, |_, _| {});
        cx.update_window(window, |_, window, cx| {
            view.update(cx, |v, cx| v.open_panel(&task, window, cx))
        })
        .unwrap();
        ui(cx, window, |_, _| {});
        let modals = [
            Modal::DeleteWorkspace(ws.clone()),
            Modal::DeleteTasks(vec![task.clone()]),
            Modal::MoveTasks(vec![task.clone()]),
            Modal::History,
            Modal::Status(task.clone(), Status::Completed),
            Modal::WorkspaceSettings(ws.clone()),
            Modal::LinkTask(task.clone()),
            Modal::BulkDue,
            Modal::BulkAssignees,
            Modal::BulkCategories,
            Modal::Notices,
            Modal::Ticket(task.clone()),
        ];
        for modal in modals {
            cx.update(|cx| {
                view.update(cx, |v, cx| {
                    v.modal = modal;
                    cx.notify();
                })
            });
            ui(cx, window, |_, _| {});
        }
        cx.update(|cx| {
            view.update(cx, |v, cx| {
                v.dismiss(cx);
                assert_eq!(v.modal, Modal::None);
                assert!(v.panel.is_some());
                v.dismiss(cx);
                assert!(v.panel.is_none());
            })
        });
        ui(cx, window, |_, _| {});
    }
}

#[gpui_kit::test]
fn narrow_window_menu_opens_and_closes(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, win(520., 800.));

    assert!(!cx.update(|cx| view.read(cx).sidebar_open));
    ui(cx, window, |window, cx| window.click("toggle-sidebar", cx));
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    ui(cx, window, |window, cx| {
        window.click("quick-add", cx);
        window.input("たそうだこ", cx);
        window.press("enter", cx);
    });
    assert_eq!(all_tasks(cx).len(), 1);

    ui(cx, window, |window, cx| window.click("toggle-sidebar", cx));
    assert!(cx.update(|cx| view.read(cx).sidebar_open));

    ui(cx, window, |window, cx| window.click("toggle-sidebar", cx));
    assert!(!cx.update(|cx| view.read(cx).sidebar_open));

    ui(cx, window, |window, cx| window.click("toggle-sidebar", cx));
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    cx.update(|cx| {
        let view = view.read(cx);
        assert!(!view.sidebar_open);
        assert_eq!(view.nav, Nav::All);
    });
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
    assert!(cx.update(|cx| view.read(cx).panel.is_some()));
}

#[gpui_kit::test]
fn assignee_roles_and_per_person_completion(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    let (me, phj6yuzl) = cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| {
                Ok((
                    s.create_person("自分", true)?.id,
                    s.create_person("zcqb7stw", false)?.id,
                ))
            })
            .unwrap()
        })
    });
    ui(cx, window, |window, cx| {
        window.click("nav-all", cx);
        window.click("quick-add", cx);
        window.input("なかったただ", cx);
        window.press("enter", cx);
    });
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
    let id = all_tasks(cx).remove(0).id;
    let load = |cx: &mut TestAppContext| store(cx, |s| s.task(&id).unwrap());

    assert_eq!(load(cx).assignee_ids, std::slice::from_ref(&me));
    ui(cx, window, |window, cx| window.click("p-assignees", cx));
    ui(cx, window, |window, cx| window.click(("p-as", 1usize), cx));
    let t = load(cx);
    assert_eq!(t.assignee_ids.len(), 2);
    assert!(t.assignee_roles.iter().all(|r| *r == Roles::R));
    let row_of = |t: &malakt_core::Task, person: &str| {
        t.assignee_ids.iter().position(|p| p == person).unwrap()
    };
    let (mine, theirs) = (row_of(&t, &me), row_of(&t, &phj6yuzl));
    let role_chip = |row: usize, role: Role| ("p-role", row * 4 + role as usize);

    ui(cx, window, |window, cx| {
        window.click(role_chip(mine, Role::A), cx)
    });
    ui(cx, window, |window, cx| {
        window.click(role_chip(theirs, Role::C), cx)
    });
    ui(cx, window, |window, cx| {
        window.click(role_chip(theirs, Role::R), cx)
    });
    let t = load(cx);
    assert_eq!(t.roles_of(&me).unwrap().to_string(), "R,A");
    assert_eq!(t.roles_of(&phj6yuzl).unwrap().to_string(), "C");

    ui(cx, window, |window, cx| {
        window.click(role_chip(theirs, Role::C), cx)
    });
    assert_eq!(load(cx).roles_of(&phj6yuzl).unwrap().to_string(), "C");
    cx.update(|cx| assert!(view.read(cx).error.is_some()));

    ui(cx, window, |window, cx| {
        window.click(role_chip(theirs, Role::A), cx)
    });
    let t = load(cx);
    assert_eq!(t.roles_of(&me).unwrap().to_string(), "R");
    assert_eq!(t.roles_of(&phj6yuzl).unwrap().to_string(), "A,C");
    cx.update(|cx| assert!(view.read(cx).error.is_none()));

    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.query.my_role = Some(Role::A);
            v.reload(cx);
            assert!(v.visible.is_empty());
            v.query.my_role = Some(Role::R);
            v.reload(cx);
            assert_eq!(v.visible.len(), 1);
        })
    });

    ui(cx, window, |window, cx| window.click(("p-done", mine), cx));
    let t = load(cx);
    assert_eq!((t.status, t.done_count()), (Status::NeedsAction, (1, 2)));
    ui(cx, window, |window, cx| {
        window.click(("p-done", theirs), cx)
    });
    let t = load(cx);
    assert_eq!((t.status, t.done_count()), (Status::Completed, (2, 2)));

    ui(cx, window, |window, cx| {
        window.click(("p-done", theirs), cx)
    });
    let t = load(cx);
    assert_eq!((t.status, t.done_count()), (Status::InProcess, (1, 2)));
    assert!(t.is_done_by(&me));
}

#[gpui_kit::test]
fn comments_edit_mention_review_and_report(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    let phj6yuzl = cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| {
                s.create_task(
                    None,
                    &malakt_core::TaskDraft {
                        title: "かぬ何でも".into(),
                        description: "ったそうだ。**本文**を書く。".into(),
                        ..Default::default()
                    },
                )?;
                Ok(s.create_person("zcqb7stw n3vypxli", false)?.id)
            })
            .unwrap()
        })
    });
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
    let id = all_tasks(cx).remove(0).id;
    let comments = |cx: &mut TestAppContext| store(cx, |s| s.comments(&id).unwrap());
    let write = |cx: &mut TestAppContext, text: &str| {
        cx.update_window(window, |_, window, cx| {
            view.update(cx, |v, cx| {
                v.inputs
                    .comment
                    .update(cx, |s, cx| s.set_value(text.to_owned(), window, cx))
            })
        })
        .unwrap();
        cx.run_until_parked();
    };

    write(cx, "我々を捕えて煮 @z");
    ui(cx, window, |window, cx| {
        window.click(("mention", 0usize), cx)
    });
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).inputs.comment.read(cx).value().as_ref(),
            "我々を捕えて煮 @zcqb7stwn3vypxli "
        );
    });
    ui(cx, window, |window, cx| window.click("comment-submit", cx));
    let list = comments(cx);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].mentions, std::slice::from_ref(&phj6yuzl));
    assert!(!list[0].review);
    cx.update(|cx| assert_eq!(view.read(cx).inputs.comment.read(cx).value().as_ref(), ""));

    let rewrite = |cx: &mut TestAppContext, text: &str| {
        cx.update_window(window, |_, window, cx| {
            view.update(cx, |v, cx| {
                v.inputs
                    .comment_edit
                    .update(cx, |s, cx| s.set_value(text.to_owned(), window, cx))
            })
        })
        .unwrap();
        cx.run_until_parked();
    };
    let body = |cx: &mut TestAppContext| comments(cx)[0].body.clone();
    ui(cx, window, |window, cx| {
        window.click(("edit-comment", 0usize), cx)
    });
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.editing_comment.as_deref(), Some(list[0].id.as_str()));
        assert_eq!(view.comment_mode, CommentMode::New);
        assert_eq!(
            view.inputs.comment_edit.read(cx).value().as_ref(),
            "我々を捕えて煮 @zcqb7stwn3vypxli"
        );
        assert_eq!(view.inputs.comment.read(cx).value().as_ref(), "");
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find(("comment-edit-input", 0usize)).is_some());
    });
    rewrite(cx, "たから別段恐ろしいとも");
    ui(cx, window, |window, cx| {
        window.click(("comment-edit-save", 0usize), cx)
    });
    let list = comments(cx);
    assert_eq!(list[0].body, "たから別段恐ろしいとも");
    assert!(list[0].mentions.is_empty());
    cx.update(|cx| assert_eq!(view.read(cx).editing_comment, None));
    ui(cx, window, |window, _| {
        assert!(window.try_find(("comment-edit-input", 0usize)).is_none());
    });

    ui(cx, window, |window, cx| {
        window.click(("edit-comment", 0usize), cx)
    });
    rewrite(cx, "たしかもあ");
    ui(cx, window, |window, cx| {
        window.click(("comment-edit-cancel", 0usize), cx)
    });
    assert_eq!(body(cx), "たから別段恐ろしいとも");
    cx.update(|cx| assert_eq!(view.read(cx).editing_comment, None));
    ui(cx, window, |window, cx| {
        window.click(("edit-comment", 0usize), cx)
    });
    rewrite(cx, "たしかもあ");
    ui(cx, window, |window, cx| window.press("escape", cx));
    assert_eq!(body(cx), "たから別段恐ろしいとも");
    cx.update(|cx| assert_eq!(view.read(cx).editing_comment, None));

    ui(cx, window, |window, cx| {
        window.click(("edit-comment", 0usize), cx)
    });
    rewrite(cx, "キーで保存");
    ui(cx, window, |window, cx| window.press("secondary-enter", cx));
    assert_eq!(body(cx), "キーで保存");
    cx.update(|cx| assert_eq!(view.read(cx).editing_comment, None));

    ui(cx, window, |window, cx| {
        window.click(("edit-comment", 0usize), cx)
    });
    rewrite(cx, "吾輩はここで始");
    ui(cx, window, |window, cx| window.click("detail-title", cx));
    assert_eq!(body(cx), "吾輩はここで始");
    cx.update(|cx| assert_eq!(view.read(cx).editing_comment, None));
    cx.update_window(window, |_, _, cx| {
        view.update(cx, |v, cx| {
            v.editing = None;
            cx.notify();
        })
    })
    .unwrap();

    let anchor = malakt_mahoz::anchor_at("ったそうだ。**本文**を書く。", 18..28);
    assert_eq!(anchor.exact, "**本文**");
    assert_eq!(anchor.prefix, "ったそうだ。");
    assert_eq!(anchor.suffix, "を書く。");
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| v.set_pending_anchor(anchor.clone(), window, cx))
    })
    .unwrap();
    write(cx, "めじめした所でニャ");
    ui(cx, window, |window, cx| window.click("comment-submit", cx));
    let list = comments(cx);
    let root = list
        .iter()
        .find(|c| c.review)
        .expect("レビューコメント")
        .clone();
    assert_eq!(root.anchor.as_ref(), Some(&anchor));
    let root_ix = list.iter().position(|c| c.id == root.id).unwrap();
    cx.update(|cx| assert!(view.read(cx).pending_anchor.is_none()));

    ui(cx, window, |window, cx| {
        window.click(("thread-reply", root_ix), cx)
    });
    write(cx, "は猫である");
    ui(cx, window, |window, cx| window.click("comment-submit", cx));
    let list = comments(cx);
    let reply = list.iter().find(|c| c.reply_to.is_some()).expect("返信");
    assert_eq!(reply.reply_to.as_deref(), Some(root.id.as_str()));
    ui(cx, window, |window, cx| {
        window.click(("thread-resolve", root_ix), cx)
    });
    assert!(comments(cx)[root_ix].resolved_at.is_some());
    ui(cx, window, |window, cx| {
        window.click(("thread-toggle", root_ix), cx)
    });
    cx.update(|cx| assert!(view.read(cx).expanded_threads.contains(&root.id)));
    ui(cx, window, |window, cx| {
        window.click(("thread-resolve", root_ix), cx)
    });
    assert!(comments(cx)[root_ix].resolved_at.is_none());

    write(cx, "る名前はまだ無いどこ");
    ui(cx, window, |window, cx| window.click("comment-review", cx));
    let list = comments(cx);
    assert_eq!(list.iter().filter(|c| c.is_thread_root()).count(), 2);
    assert!(list.iter().any(|c| c.review && c.anchor.is_none()));

    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.ask_status(&id, window, cx);
            v.inputs
                .status_comment
                .update(cx, |s, cx| s.set_value("てぷうわりと", window, cx));
            v.submit_status(window, cx);
        })
    })
    .unwrap();
    cx.run_until_parked();
    let list = comments(cx);
    let report = list
        .iter()
        .find(|c| c.is_completion_report())
        .expect("完了報告");
    assert_eq!(report.body, "てぷうわりと");
    assert_eq!(
        store(cx, |s| s.task(&id).unwrap()).status,
        Status::Completed
    );
    ui(cx, window, |_, _| {});
}

#[gpui_kit::test]
fn markdown_preview_and_click_to_edit(cx: &mut TestAppContext) {
    use malakt_mahoz::state::{Compose, Editing};
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| {
                s.create_task(
                    None,
                    &malakt_core::TaskDraft {
                        title: "かぬ何でも".into(),
                        description: "1 行目\n2 行目".into(),
                        ..Default::default()
                    },
                )
            })
            .unwrap()
        })
    });
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
    let id = all_tasks(cx).remove(0).id;

    ui(cx, window, |window, cx| {
        window.click("detail-description", cx)
    });
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.editing, Some(Editing::Description));
        assert_eq!(
            v.inputs.description.read(cx).value().as_ref(),
            "1 行目\n2 行目"
        );
    });

    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.inputs
                .description
                .update(cx, |s, cx| s.set_value("**であ**\n- たた", window, cx))
        })
    })
    .unwrap();
    ui(cx, window, |window, cx| window.click("desc-preview", cx));
    cx.update(|cx| assert!(view.read(cx).previewing.contains(&Compose::Description)));
    ui(cx, window, |window, _| {
        assert!(window.find("desc-preview-body").visible());
    });
    ui(cx, window, |window, cx| window.click("desc-write", cx));
    cx.update(|cx| assert!(!view.read(cx).previewing.contains(&Compose::Description)));
    ui(cx, window, |window, _| {
        assert!(window.try_find("desc-preview-body").is_none());
    });
    ui(cx, window, |window, cx| window.click("desc-preview", cx));
    ui(cx, window, |window, cx| window.click("desc-save", cx));
    assert_eq!(
        store(cx, |s| s.task(&id).unwrap()).description,
        "**であ**\n- たた"
    );
    cx.update(|cx| assert_eq!(view.read(cx).editing, None));
    ui(cx, window, |window, cx| window.click("desc-edit", cx));
    cx.update(|cx| assert!(!view.read(cx).previewing.contains(&Compose::Description)));
    ui(cx, window, |window, cx| window.click("desc-cancel", cx));

    ui(cx, window, |window, cx| window.click("comment-preview", cx));
    ui(cx, window, |window, _| {
        assert!(window.find("comment-preview-body").visible());
    });
    ui(cx, window, |window, cx| window.click("comment-write", cx));
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.inputs
                .comment
                .update(cx, |s, cx| s.set_value("ーニャー\nろしいと", window, cx))
        })
    })
    .unwrap();
    ui(cx, window, |window, cx| window.click("comment-preview", cx));
    ui(cx, window, |window, cx| window.click("comment-submit", cx));
    let comments = store(cx, |s| s.comments(&id).unwrap());
    assert_eq!(comments[0].body, "ーニャー\nろしいと");
    cx.update(|cx| assert!(!view.read(cx).previewing.contains(&Compose::Comment)));
}

#[gpui_kit::test]
fn attachments_add_save_and_delete(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| {
                s.create_task(
                    None,
                    &malakt_core::TaskDraft {
                        title: "まだ無いどこで".into(),
                        ..Default::default()
                    },
                )
            })
            .unwrap()
        })
    });
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
    let id = all_tasks(cx).remove(0).id;

    let dir = tempfile::tempdir().unwrap();
    let estimate = dir.path().join("だかフワ.txt");
    std::fs::write(&estimate, "合計 12,000 深\n".repeat(200)).unwrap();
    let copy = dir.path().join("かと.txt");
    std::fs::copy(&estimate, &copy).unwrap();
    let huge = dir.path().join("huge.bin");
    std::fs::File::create(&huge)
        .unwrap()
        .set_len(malakt_core::MAX_ATTACHMENT_BYTES + 1)
        .unwrap();
    drop_on(
        cx,
        window,
        "detail-panel",
        vec![estimate.clone(), copy.clone(), huge.clone()],
    );
    cx.run_until_parked();
    let attachments = store(cx, |s| s.attachments(&id).unwrap());
    assert_eq!(
        attachments
            .iter()
            .map(|a| a.name.as_str())
            .collect::<Vec<_>>(),
        ["だかフワ.txt", "かと.txt", "huge.bin.zip"]
    );
    cx.update(|cx| {
        let view = view.read(cx);
        assert!(view.error.is_none());
        assert_eq!(view.detail.as_ref().unwrap().attachments.len(), 3);
        let used = view.usage(cx).attachment_bytes;
        assert!(
            used > 0 && used < attachments[0].size / 2 + attachments[2].size,
            "{used}"
        );
    });
    let zipped = cx.update(|cx| view.read(cx).opened_copy(&attachments[2].id, cx).unwrap());
    let mut archive = zip::ZipArchive::new(std::fs::File::open(&zipped).unwrap()).unwrap();
    let entry = archive.by_name("huge.bin").unwrap();
    assert_eq!(entry.size(), malakt_core::MAX_ATTACHMENT_BYTES + 1);
    drop(entry);

    let saved = dir.path().join("saved.txt");
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.save_attachment_to(&attachments[0].id, &saved, cx)
        })
    });
    assert_eq!(
        std::fs::read(&saved).unwrap(),
        std::fs::read(&estimate).unwrap()
    );

    let opened = cx.update(|cx| view.read(cx).opened_copy(&attachments[0].id, cx).unwrap());
    assert_eq!(opened.file_name().unwrap(), "だかフワ.txt");
    assert_eq!(
        std::fs::read(&opened).unwrap(),
        std::fs::read(&estimate).unwrap()
    );
    cx.update(|cx| db::shared(cx).read(cx).clear_opened());
    assert!(!opened.exists());

    for _ in 0..3 {
        ui(cx, window, |window, cx| {
            window.click(("att-del", 0usize), cx)
        });
    }
    assert!(store(cx, |s| s.attachments(&id).unwrap()).is_empty());
    cx.update(|cx| assert_eq!(view.read(cx).usage(cx).attachment_bytes, 0));
}

#[gpui_kit::test]
fn synced_tasks_hide_roles(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    let (synced, local) = cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| {
                let synced = s.create_workspace(None, "れは")?.id;
                let local = s.create_workspace(None, "家")?.id;
                let account = s.add_caldav_account(
                    "https://dav.ij8nrifm.example/dav/",
                    "me",
                    "",
                    &[],
                    &[malakt_core::caldav::Found {
                        href: "/dav/cal/".into(),
                        name: "れは".into(),
                        read_only: false,
                    }],
                )?;
                let cal = s.caldav_calendars(&account.id)?.remove(0);
                s.link_caldav_calendar(&cal.id, Some(&synced))?;
                let me = s.create_person("自分", true)?.id;
                for ws in [&synced, &local] {
                    let draft = malakt_core::TaskDraft {
                        title: "は記憶して".into(),
                        assignee_ids: vec![me.clone()],
                        ..Default::default()
                    };
                    s.create_task(Some(ws), &draft)?;
                }
                Ok((synced, local))
            })
            .unwrap()
        })
    });
    let open_task = |cx: &mut TestAppContext, ws: &str| {
        cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(ws.to_owned()), cx)));
        cx.run_until_parked();
        ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
        ui(cx, window, |window, cx| window.click("p-assignees", cx));
    };
    open_task(cx, &local);
    assert!(has_id(cx, window, ("p-roles", 0usize)));
    assert!(has_id(cx, window, ("p-role", 0usize)));

    cx.update(|cx| view.update(cx, |v, cx| v.close_panel(cx)));
    cx.run_until_parked();
    open_task(cx, &synced);
    assert!(has_id(cx, window, ("p-as", 0usize)));
    assert!(!has_id(cx, window, ("p-roles", 0usize)));
    assert!(!has_id(cx, window, ("p-role", 0usize)));
}

#[gpui_kit::test]
fn workspace_defaults_fill_new_tasks(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    let (ws, phj6yuzl) = cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| {
                Ok((
                    s.create_workspace(None, "族であったそ")?.id,
                    s.create_person("zcqb7stw n3vypxli", false)?.id,
                ))
            })
            .unwrap()
        })
    });
    let set = |cx: &mut TestAppContext, pick: fn(&MainView) -> &Entity<InputState>, text: &str| {
        cx.update_window(window, |_, window, cx| {
            let input = pick(view.read(cx)).clone();
            input.update(cx, |s, cx| s.set_value(text.to_owned(), window, cx));
        })
        .unwrap();
        cx.run_until_parked();
    };
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(ws.clone()), cx)));
    cx.run_until_parked();

    ui(cx, window, |window, cx| window.click("ws-settings", cx));
    set(cx, |v| &v.inputs.ws_date, "2026-02-30");
    ui(cx, window, |window, cx| {
        window.click("ws-settings-save", cx)
    });
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.modal, Modal::WorkspaceSettings(ws.clone()));
        assert!(view.error.as_ref().is_some_and(|e| e.contains("基準日")));
    });

    set(cx, |v| &v.inputs.ws_date, "2027-01-03");
    ui(cx, window, |window, cx| {
        window.click("def-due-relative", cx)
    });
    set(cx, |v| &v.inputs.def_days, "－７");
    set(cx, |v| &v.inputs.def_time, "18:00");
    ui(cx, window, |window, cx| {
        window.click(("def-as", 1usize), cx)
    });
    ui(cx, window, |window, cx| {
        window.click(("def-prio", 1usize), cx)
    });
    set(cx, |v| &v.inputs.def_categories, "たし、会場, たし");
    ui(cx, window, |window, cx| {
        window.click("ws-settings-save", cx)
    });
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.modal, Modal::None);
        assert!(view.error.is_none(), "{:?}", view.error);
    });
    let saved = store(cx, |s| s.task_defaults(&ws).unwrap());
    assert_eq!(saved.due, DueRule::Relative { days: -7 });
    assert_eq!(saved.categories, ["たし", "会場"]);
    assert_eq!(
        store(cx, |s| s.workspace(&ws).unwrap()).date.as_deref(),
        Some("2027-01-03")
    );

    set(cx, |v| &v.inputs.quick_add, "ったそうだこの");
    ui(cx, window, |window, cx| {
        window.click("quick-add-submit", cx)
    });
    let task = all_tasks(cx).remove(0);
    assert_eq!(task.due.as_deref(), Some("2026-12-27 18:00"));
    assert_eq!(task.assignee_ids, std::slice::from_ref(&phj6yuzl));
    assert_eq!(task.priority, 1);
    assert_eq!(task.categories, ["たし", "会場"]);

    ui(cx, window, |window, cx| window.click("ws-settings", cx));
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.inputs.def_days.read(cx).value().as_ref(), "-7");
        assert_eq!(
            view.defaults_draft.assignee_ids,
            std::slice::from_ref(&phj6yuzl)
        );
    });

    ui(cx, window, |window, cx| window.click("modal-cancel", cx));
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    set(cx, |v| &v.inputs.quick_add, "メモ");
    ui(cx, window, |window, cx| {
        window.click("quick-add-submit", cx)
    });
    let memo = all_tasks(cx)
        .into_iter()
        .find(|t| t.title == "メモ")
        .unwrap();
    let me = store(cx, |s| s.people().unwrap())
        .into_iter()
        .find(|p| p.is_self)
        .unwrap()
        .id;
    assert!(memo.due.is_none());
    assert_eq!(memo.assignee_ids, [me]);
}

#[gpui_kit::test]
fn task_shown_in_two_workspaces(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    let (event, press) = cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| {
                let event = s.create_workspace(None, "族であったそ")?.id;
                let press = s.create_workspace(None, "かも")?.id;
                s.add_task_in(Some(&event), "ここで始め")?;
                Ok((event, press))
            })
            .unwrap()
        })
    });
    let go = |cx: &mut TestAppContext, ws: &str| {
        cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(ws.to_owned()), cx)));
        cx.run_until_parked();
    };
    let shown = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).tasks.len());
    let id = all_tasks(cx).remove(0).id;

    go(cx, &event);
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
    ui(cx, window, |window, cx| window.click("link-add", cx));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::LinkTask(id.clone())));
    ui(cx, window, |window, cx| {
        window.click(("link-to", 1usize), cx)
    });
    let task = store(cx, |s| s.task(&id).unwrap());
    assert_eq!(task.linked_workspace_ids, std::slice::from_ref(&press));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));

    go(cx, &press);
    assert_eq!(shown(cx), 1);
    assert_eq!(all_tasks(cx).len(), 1);

    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.modal = Modal::DeleteTasks(vec![id.clone()]);
            cx.notify();
        })
    });
    ui(cx, window, |window, cx| window.click("unlink-here", cx));
    assert_eq!(shown(cx), 0);
    let task = store(cx, |s| s.task(&id).unwrap());
    assert_eq!(task.workspace_id.as_deref(), Some(event.as_str()));
    assert!(task.linked_workspace_ids.is_empty());

    go(cx, &event);
    cx.update(|cx| view.update(cx, |v, cx| v.write(cx, |s| s.link_task(&id, &press))));
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
    ui(cx, window, |window, cx| window.click("unlink-home", cx));
    let task = store(cx, |s| s.task(&id).unwrap());
    assert_eq!(task.workspace_id.as_deref(), Some(press.as_str()));
    assert!(task.linked_workspace_ids.is_empty());
    assert_eq!(shown(cx), 0);
}

#[gpui_kit::test]
fn bulk_changes_and_full_new_task_form(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    let phj6yuzl = cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| {
                for title in ["a", "b", "c", "d"] {
                    s.add_task_in(None, title)?;
                }
                Ok(s.create_person("zcqb7stw n3vypxli", false)?.id)
            })
            .unwrap()
        })
    });
    let set = |cx: &mut TestAppContext, pick: fn(&MainView) -> &Entity<InputState>, text: &str| {
        cx.update_window(window, |_, window, cx| {
            let input = pick(view.read(cx)).clone();
            input.update(cx, |s, cx| s.set_value(text.to_owned(), window, cx));
        })
        .unwrap();
        cx.run_until_parked();
    };
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    let shown: Vec<String> = cx.update(|cx| {
        let v = view.read(cx);
        v.visible.iter().map(|&i| v.tasks[i].id.clone()).collect()
    });

    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.click_select(&shown[0], false, cx);
            v.click_select(&shown[2], true, cx);
        })
    });
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(view.read(cx).selected_ids(), shown[..3]));

    ui(cx, window, |window, cx| window.click("bulk-due", cx));
    ui(cx, window, |window, cx| window.click("bulk-due-submit", cx));
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.modal, Modal::BulkDue);
        assert!(view.error.is_some());
    });
    ui(cx, window, |window, cx| {
        window.click("pick-date-input", cx);
        window.input("2026/12/24 午後6時", cx);
        window.press("enter", cx);
    });
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
    let due = |cx: &mut TestAppContext, id: &str| store(cx, |s| s.task(id).unwrap().due);
    assert_eq!(due(cx, &shown[1]).as_deref(), Some("2026-12-24 18:00"));
    assert_eq!(due(cx, &shown[3]), None);

    ui(cx, window, |window, cx| window.click("bulk-assignees", cx));
    ui(cx, window, |window, cx| {
        window.click(("bulk-person", 0usize), cx);
        window.click(("bulk-person", 1usize), cx);
    });
    ui(cx, window, |window, cx| {
        window.click("bulk-assignees-submit", cx)
    });
    let assignees =
        |cx: &mut TestAppContext, id: &str| store(cx, |s| s.task(id).unwrap().assignee_ids);
    let me = store(cx, |s| {
        s.people()
            .unwrap()
            .into_iter()
            .find(|p| p.is_self)
            .unwrap()
            .id
    });
    let mut both = assignees(cx, &shown[2]);
    both.sort();
    let mut expect = vec![me, phj6yuzl.clone()];
    expect.sort();
    assert_eq!(both, expect);
    assert!(assignees(cx, &shown[3]).is_empty());
    ui(cx, window, |window, cx| window.click("bulk-assignees", cx));
    ui(cx, window, |window, cx| {
        window.click(("bulk-mode", 2usize), cx)
    });
    ui(cx, window, |window, cx| {
        window.click("bulk-assignees-submit", cx)
    });
    assert!(assignees(cx, &shown[0]).is_empty());

    ui(cx, window, |window, cx| window.click("bulk-categories", cx));
    set(cx, |v| &v.inputs.bulk_categories, "たし、会場");
    ui(cx, window, |window, cx| {
        window.click("bulk-categories-submit", cx)
    });
    ui(cx, window, |window, cx| window.click("bulk-categories", cx));
    ui(cx, window, |window, cx| {
        window.click(("bulk-cat-mode", 1usize), cx)
    });
    set(cx, |v| &v.inputs.bulk_categories, "たし");
    ui(cx, window, |window, cx| {
        window.click("bulk-categories-submit", cx)
    });
    assert_eq!(
        store(cx, |s| s.task(&shown[0]).unwrap().categories),
        ["会場"]
    );

    ui(cx, window, |window, cx| window.click("bulk-due", cx));
    ui(cx, window, |window, cx| window.click("bulk-due-clear", cx));
    assert_eq!(due(cx, &shown[0]), None);

    set(cx, |v| &v.inputs.quick_add, "まだ無いどこで");
    ui(cx, window, |window, cx| window.click("new-task-open", cx));
    let made = all_tasks(cx)
        .into_iter()
        .find(|t| t.title == "まだ無いどこで")
        .unwrap();
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.modal, Modal::None);
        assert_eq!(view.panel.as_deref(), Some(made.id.as_str()));
        assert_eq!(view.editing, None);
        assert_eq!(view.inputs.quick_add.read(cx).value().as_ref(), "");
    });

    cx.update(|cx| view.update(cx, |v, cx| v.dismiss(cx)));
    cx.run_until_parked();
    ui(cx, window, |window, cx| window.click("new-task-open", cx));
    let added = all_tasks(cx)
        .into_iter()
        .find(|t| t.title == malakt_mahoz::state::NEW_TASK_TITLE)
        .expect("新規タスク");
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.modal, Modal::None);
        assert_eq!(view.panel.as_deref(), Some(added.id.as_str()));
        assert_eq!(view.editing, Some(malakt_mahoz::state::Editing::Title));
        assert_eq!(view.naming_task.as_deref(), Some(added.id.as_str()));
    });
    ui(cx, window, |window, cx| {
        window.input("煮て食うという話", cx);
        window.press("enter", cx);
    });
    cx.run_until_parked();
    assert_eq!(
        store(cx, |s| s.task(&added.id).unwrap()).title,
        "煮て食うという話"
    );
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.editing, None);
        assert_eq!(view.naming_task, None);
    });
    ui(cx, window, |window, cx| window.press("escape", cx));
    cx.update(|cx| assert_eq!(view.read(cx).panel, None));

    ui(cx, window, |window, cx| window.click("new-task-open", cx));
    ui(cx, window, |window, cx| window.input("はここで始めて", cx));
    ui(cx, window, |window, cx| window.press("escape", cx));
    cx.run_until_parked();
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.editing, None);
        assert_eq!(view.naming_task, None);
    });
    let titles: Vec<String> = all_tasks(cx).into_iter().map(|t| t.title).collect();
    assert!(titles.contains(&malakt_mahoz::state::NEW_TASK_TITLE.to_owned()));
    assert!(!titles.contains(&"はここで始めて".to_owned()));
}

#[gpui_kit::test]
fn due_today_reaches_the_notice_list_and_the_os(cx: &mut TestAppContext) {
    start(cx);
    let today = malakt_core::view::today();
    let task = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let me = db.store.create_person("自分", true).unwrap();
            let draft = malakt_core::TaskDraft {
                title: "しかもあとで".into(),
                due: Some(today.clone()),
                assignee_ids: vec![me.id],
                ..Default::default()
            };
            db.store.create_task(None, &draft).unwrap()
        })
    });
    let (window, view) = open(cx, wide());
    cx.run_until_parked();
    let shown = cx.shown_system_notifications();
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].title.as_ref(), "「しかもあとで」の期限は今日です");
    cx.update(|cx| assert_eq!(view.read(cx).unread_notices, 1));

    let (_second, second_view) = open(cx, wide());
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| s.create_person("zcqb7stw", false))
        })
    });
    cx.run_until_parked();
    assert_eq!(cx.shown_system_notifications().len(), 1);
    cx.update(|cx| assert_eq!(second_view.read(cx).unread_notices, 1));

    ui(cx, window, |window, cx| window.click("open-notices", cx));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Notices));
    ui(cx, window, |window, cx| {
        window.click(("notice-done", 0usize), cx)
    });
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.modal, Modal::Notices);
        assert_eq!(view.panel, None);
        assert_eq!(view.unread_notices, 0);
        let status = view.db.read(cx).store.task(&task.id).unwrap().status;
        assert_eq!(status, malakt_core::Status::Completed);
    });
    ui(cx, window, |window, cx| {
        window.click(("notice-done", 0usize), cx)
    });
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.modal, Modal::Notices);
        let status = view.db.read(cx).store.task(&task.id).unwrap().status;
        assert_eq!(status, malakt_core::Status::NeedsAction);
    });

    ui(cx, window, |window, cx| {
        window.click(("notice", 0usize), cx)
    });
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.modal, Modal::None);
        assert_eq!(view.panel.as_deref(), Some(task.id.as_str()));
        assert_eq!(view.unread_notices, 0);
        assert_eq!(second_view.read(cx).unread_notices, 0);
    });
}

#[gpui_kit::test]
fn a_bot_comment_notice_has_no_done_box(cx: &mut TestAppContext) {
    start(cx);
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let task = db.store.add_task_in(None, "吾輩は").unwrap();
            db.store
                .add_bot_comment_notice("猫である", "名前は", "q7xk2mvp", "m2vx8rjd", &task.id)
                .unwrap();
        })
    });
    let (window, view) = open(cx, wide());
    cx.run_until_parked();
    ui(cx, window, |window, cx| window.click("open-notices", cx));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Notices));
    assert!(has_id(cx, window, ("notice", 0usize)));
    assert!(!has_id(cx, window, ("notice-done", 0usize)));
}

#[gpui_kit::test]
fn done_notices_can_be_chosen(cx: &mut TestAppContext) {
    use malakt_core::done_notice::When;
    use malakt_core::{Role, Roles};
    use malakt_mahoz::state::{CustomizeSection, SubModal};
    start(cx);
    let (phj6yuzl, event) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store.create_person("自分", true).unwrap();
            let phj6yuzl = db.store.create_person("zcqb7stw", false).unwrap();
            let event = db.store.create_workspace(None, "イベント").unwrap();
            db.store.create_workspace(Some(&event.id), "こで").unwrap();
            (phj6yuzl, event)
        })
    });
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.open_appearance(window, cx);
            v.show_appearance_section(CustomizeSection::Notices, window, cx);
        })
    });
    let notices = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).done_notices(cx));
    assert!(notices(cx).is_standard());

    for ix in [0usize, 2, 3] {
        ui(cx, window, |window, cx| window.click(("done-role", ix), cx));
    }
    assert_eq!(notices(cx).roles, Roles::of(&[Role::A]));
    ui(cx, window, |window, cx| {
        window.click(("done-role", 1usize), cx)
    });
    assert_eq!(notices(cx).roles, Roles::of(&[Role::A]));
    ui(cx, window, |window, cx| {
        window.click("done-roles-reset", cx)
    });
    assert_eq!(notices(cx).roles, malakt_core::done_notice::all_roles());

    ui(cx, window, |window, cx| {
        window.click("done-people-open", cx)
    });
    cx.update(|cx| assert_eq!(view.read(cx).sub_modal, Some(SubModal::DonePeople)));
    ui(cx, window, |window, cx| {
        window.click(("done-pick", 0usize), cx)
    });
    assert_eq!(notices(cx).muted_people, std::slice::from_ref(&phj6yuzl.id));
    ui(cx, window, |window, cx| window.press("escape", cx));
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.sub_modal, None);
        assert_eq!(v.modal, Modal::Appearance);
    });

    ui(cx, window, |window, cx| {
        window.click("done-workspaces-open", cx)
    });
    ui(cx, window, |window, cx| {
        window.click(("done-pick", 0usize), cx)
    });
    assert_eq!(
        notices(cx).muted_workspaces,
        std::slice::from_ref(&event.id)
    );
    ui(cx, window, |window, cx| window.press("escape", cx));
    ui(cx, window, |window, cx| {
        window.click("done-workspaces-reset", cx)
    });
    assert!(notices(cx).muted_workspaces.is_empty());

    ui(cx, window, |window, cx| window.click("done-when", cx));
    pick(cx, window, When::Finished.label());
    assert_eq!(notices(cx).when, When::Finished);

    ui(cx, window, |window, cx| window.click("done-switch", cx));
    assert!(!notices(cx).enabled);
    ui(cx, window, |window, _| {
        assert!(window.try_find("done-when").is_none());
    });
    ui(cx, window, |window, cx| window.click("done-switch", cx));
    let back = notices(cx);
    assert!(back.enabled);
    assert_eq!(back.when, When::Finished);
    assert_eq!(back.muted_people, std::slice::from_ref(&phj6yuzl.id));
}

#[gpui_kit::test]
fn due_alert_timing_can_be_chosen(cx: &mut TestAppContext) {
    use malakt_core::alert::TaskAlerts;
    use malakt_mahoz::state::CustomizeSection;
    start(cx);
    let due = (chrono::Local::now() + chrono::Duration::hours(2))
        .format("%Y-%m-%d %H:%M")
        .to_string();
    let task = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let me = db.store.create_person("自分", true).unwrap();
            let draft = malakt_core::TaskDraft {
                title: "感じ".into(),
                due: Some(due.clone()),
                assignee_ids: vec![me.id],
                ..Default::default()
            };
            db.store.create_task(None, &draft).unwrap()
        })
    });
    let (window, view) = open(cx, wide());
    cx.run_until_parked();
    assert!(cx.shown_system_notifications().is_empty());

    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.open_appearance(window, cx);
            v.show_appearance_section(CustomizeSection::Notices, window, cx);
        })
    });
    ui(cx, window, |window, cx| {
        window.click(("alert-timed", 6usize), cx)
    });
    cx.run_until_parked();
    cx.update(|cx| {
        assert_eq!(view.read(cx).due_alert_standard(cx).timed, [0, 120]);
    });
    let shown = cx.shown_system_notifications();
    assert_eq!(shown.len(), 1);
    assert!(
        shown[0].title.starts_with("「感じ」の期限は"),
        "{}",
        shown[0].title
    );
    ui(cx, window, |window, cx| {
        window.click(("alert-date", 1usize), cx)
    });
    ui(cx, window, |window, cx| {
        window.click(("alert-hour", 3usize), cx)
    });
    cx.update(|cx| {
        let standard = view.read(cx).due_alert_standard(cx);
        assert_eq!((standard.date, standard.hour), (vec![0, 1], 8));
    });
    ui(cx, window, |window, cx| {
        window.click("alert-timed-reset", cx)
    });
    cx.update(|cx| assert_eq!(view.read(cx).due_alert_standard(cx).timed, [0]));

    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.modal = Modal::None;
            v.open_panel(&task.id, window, cx);
        })
    });
    ui(cx, window, |window, cx| window.click("task-alerts", cx));
    pick(cx, window, "15 分前");
    let own = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).task_alerts(&task.id, cx));
    assert_eq!(
        own(cx),
        TaskAlerts {
            task_id: task.id.clone(),
            timed: Some(vec![0, 15]),
            date: None,
        }
    );
    ui(cx, window, |window, cx| window.click("task-alerts", cx));
    pick(cx, window, "期限ちょうど");
    assert_eq!(own(cx).timed, Some(vec![15]));
    ui(cx, window, |window, cx| window.click("task-alerts", cx));
    pick(cx, window, "標準に合わせる（期限ちょうど）");
    assert!(own(cx).is_standard());
}

fn pick(cx: &mut TestAppContext, window: AnyWindowHandle, label: &str) {
    ui(cx, window, |window, cx| {
        let center = window.find_by_label(label).bounds().center();
        window.pointer_move(center, None, cx);
        window.pointer_down(center, MouseButton::Left, cx);
        window.pointer_up(center, MouseButton::Left, cx);
    });
}

#[gpui_kit::test]
fn notices_arrive_while_locked(cx: &mut TestAppContext) {
    start(cx);
    let today = malakt_core::view::today();
    let task = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let draft = malakt_core::TaskDraft {
                title: "かしその当時".into(),
                due: Some(today.clone()),
                ..Default::default()
            };
            let task = db.store.create_task(None, &draft).unwrap();
            lock::enable(&mut db.store).unwrap();
            task
        })
    });
    cx.update(db::lock_now);
    let (window, view) = open(cx, wide());
    cx.run_until_parked();
    cx.update(|cx| assert!(!view.read(cx).unlocked(cx)));
    let shown = cx.shown_system_notifications();
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].title.as_ref(), "「かしその当時」の期限は今日です");

    let asked = passkey(cx, Ok(()));
    cx.simulate_system_notification_response(gpui_kit::SystemNotificationResponse {
        tag: shown[0].tag.clone(),
        action_id: None,
    });
    cx.run_until_parked();
    ui(cx, window, |_, _| {});
    assert_eq!(*asked.lock().unwrap(), ["ロックを解除"]);
    cx.update(|cx| {
        let view = view.read(cx);
        assert!(view.unlocked(cx));
        assert_eq!(view.panel.as_deref(), Some(task.id.as_str()));
        assert_eq!(view.open_after_unlock, None);
    });
    assert_eq!(cx.shown_system_notifications().len(), 1);
}

#[gpui_kit::test]
fn locked_notices_hide_what_was_chosen(cx: &mut TestAppContext) {
    start(cx);
    let (_window, view) = open(cx, wide());
    enable_lock(cx);
    let comment = |cx: &mut TestAppContext, title: &str| {
        let title = title.to_owned();
        cx.update(|cx| {
            db::shared(cx).update(cx, |db, cx| {
                let me = db
                    .store
                    .people()
                    .unwrap()
                    .into_iter()
                    .find(|p| p.is_self)
                    .unwrap();
                let phj6yuzl = db.store.create_person("zcqb7stw", false).unwrap();
                let draft = malakt_core::TaskDraft {
                    title,
                    assignee_ids: vec![me.id.clone(), phj6yuzl.id.clone()],
                    ..Default::default()
                };
                let task = db.store.create_task(None, &draft).unwrap();
                let ticket = db.store.issue_ticket(&task.id, Some(&phj6yuzl.id)).unwrap();
                db.store
                    .redeem_ticket(&ticket.secret, "時ばかりは何だかフワ")
                    .unwrap();
                cx.notify();
            })
        });
        cx.run_until_parked();
    };
    cx.update(db::lock_now);
    cx.run_until_parked();
    comment(cx, "うだこの書生");
    let shown = cx.shown_system_notifications();
    assert_eq!(shown.len(), 1);
    assert!(
        shown[0].title.contains("うだこの書生"),
        "{}",
        shown[0].title
    );
    assert_eq!(shown[0].body.as_ref(), "", "暗いじめじめした所でニャ");

    cx.update(|cx| {
        view.update(cx, |v, cx| {
            assert!(v.set_locked_notices(lock::LockedNotices::Hidden, cx))
        })
    });
    comment(cx, "それは書生とい");
    let shown = cx.shown_system_notifications();
    assert_eq!(shown.len(), 2);
    assert_eq!(shown[1].title.as_ref(), "新しい通知があります");
    assert_eq!(shown[1].body.as_ref(), "");
}

fn page_nav(page: malakt_mahoz::state::SettingsPage) -> (&'static str, usize) {
    (
        "settings-page",
        malakt_mahoz::state::SettingsPage::ALL
            .iter()
            .position(|p| *p == page)
            .unwrap(),
    )
}

fn section_nav(section: malakt_mahoz::state::CustomizeSection) -> (&'static str, usize) {
    (
        "customize-nav",
        malakt_mahoz::state::CustomizeSection::ALL
            .iter()
            .position(|s| *s == section)
            .unwrap(),
    )
}

#[gpui_kit::test]
fn auto_lock_after_the_chosen_minutes(cx: &mut TestAppContext) {
    use malakt_mahoz::state::CustomizeSection;
    start(cx);
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_lock_settings(window, cx))
    });
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.modal, Modal::Appearance);
        assert_eq!(v.appearance_section, CustomizeSection::Lock);
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find("auto-lock").is_none());
        assert!(window.try_find("locked-notices").is_none());
    });

    let asked = passkey(cx, Ok(()));
    ui(cx, window, |window, cx| window.click("lock-passkey", cx));
    assert_eq!(*asked.lock().unwrap(), ["ロックを有効にする"]);
    cx.update(|cx| {
        assert!(view.read(cx).lock_enabled(cx));
        assert_eq!(
            view.read(cx).auto_lock(cx),
            None,
            "最初は自動でロックしない"
        );
    });

    let again = passkey(cx, Ok(()));
    ui(cx, window, |window, cx| window.click("lock-passkey", cx));
    assert!(again.lock().unwrap().is_empty());

    ui(cx, window, |window, cx| window.click("auto-lock", cx));
    pick(cx, window, "15 分");
    cx.update(|cx| assert_eq!(view.read(cx).auto_lock(cx), Some(15)));
    ui(cx, window, |window, cx| window.click("locked-notices", cx));
    pick(cx, window, "タイトルを出さない");
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).locked_notices(cx),
            lock::LockedNotices::Hidden
        )
    });

    let last = cx.update(|cx| db::shared(cx).read(cx).last_input);
    cx.update(|cx| db::lock_if_idle(last + 15 * 60 - 1, cx));
    cx.update(|cx| assert!(view.read(cx).unlocked(cx)));
    cx.update(|cx| db::lock_if_idle(last + 15 * 60, cx));
    cx.run_until_parked();
    cx.update(|cx| assert!(!view.read(cx).unlocked(cx)));

    passkey(cx, Ok(()));
    ui(cx, window, |window, cx| window.click("unlock", cx));
    let unlocked_at = cx.update(|cx| db::shared(cx).read(cx).last_input);
    assert!(unlocked_at >= last);
    cx.update(|cx| db::lock_if_idle(unlocked_at + 15 * 60 - 1, cx));
    cx.update(|cx| assert!(view.read(cx).unlocked(cx)));

    cx.update(|cx| db::shared(cx).update(cx, |db, _| db.last_input = 0));
    ui(cx, window, |window, cx| {
        window.pointer_move(Point::new(px(200.), px(200.)), None, cx)
    });
    let moved = cx.update(|cx| db::shared(cx).read(cx).last_input);
    assert!(moved > 0, "たかとんと見当がつかぬ何で");
    cx.update(|cx| db::shared(cx).update(cx, |db, _| db.last_input = 0));
    cx.simulate_keystrokes(window, "a");
    let typed = cx.update(|cx| db::shared(cx).read(cx).last_input);
    assert!(typed > 0, "ャー泣いていた事だけは記");

    ui(cx, window, |window, cx| {
        window.click(page_nav(malakt_mahoz::state::SettingsPage::Security), cx)
    });
    ui(cx, window, |window, cx| window.click("auto-lock", cx));
    pick(cx, window, "しない");
    cx.update(|cx| {
        assert_eq!(view.read(cx).auto_lock(cx), None);
        db::lock_if_idle(i64::MAX / 2, cx);
        assert!(view.read(cx).unlocked(cx));
    });

    let asked = passkey(cx, Ok(()));
    ui(cx, window, |window, cx| window.click("lock-none", cx));
    assert_eq!(*asked.lock().unwrap(), ["ロックを無効にする"]);
    cx.update(|cx| assert!(!view.read(cx).lock_enabled(cx)));
    ui(cx, window, |window, _| {
        assert!(window.try_find("auto-lock").is_none());
        assert!(window.try_find("locked-notices").is_none());
    });
}

static SECURITY_TESTS: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[gpui_kit::test]
fn access_keys_are_issued_named_limited_and_revoked(cx: &mut TestAppContext) {
    let _one = SECURITY_TESTS.lock().unwrap_or_else(|e| e.into_inner());
    use malakt_core::access::{self, NEW_KEY_NAME};
    use malakt_mahoz::state::CustomizeSection;
    start(cx);
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.open_appearance(window, cx);
            v.show_appearance_section(CustomizeSection::AccessKeys, window, cx);
        })
    });
    let keys = |cx: &mut TestAppContext| store(cx, |s| s.access_keys().unwrap());
    ui(cx, window, |window, _| {
        assert!(window.find("access-key-none").visible())
    });

    ui(cx, window, |window, cx| window.click("access-key-add", cx));
    assert_eq!(keys(cx)[0].name, NEW_KEY_NAME);
    let secret = cx.update(|cx| view.read(cx).issued_access_key.clone().unwrap().secret);
    ui(cx, window, |window, cx| {
        assert!(window.find("access-key-detail").visible());
        assert!(window.find("access-key-input").visible());
        assert!(window.find("access-key-secret").visible());
        window.input("Claude Code", cx);
        window.press("enter", cx);
    });
    assert_eq!(keys(cx)[0].name, "Claude Code");
    let check = |cx: &mut TestAppContext, secret: &str| {
        cx.update(|cx| {
            db::shared(cx).update(cx, |db, _| {
                access::check(&mut db.store, Some(secret), 1_000).unwrap()
            })
        })
    };
    let grant = check(cx, &secret).unwrap();
    assert!(!grant.read_only);

    ui(cx, window, |window, cx| window.click("access-key-copy", cx));
    let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|i| i.text()));
    assert_eq!(copied.as_deref(), Some(secret.as_str()));
    ui(cx, window, |window, cx| {
        window.click("access-key-copy-claude", cx)
    });
    let copied = cx
        .update(|cx| cx.read_from_clipboard().and_then(|i| i.text()))
        .unwrap();
    assert!(
        copied.starts_with("claude mcp add --scope user malakt-mahoz -e MALAKT_MAHOZ_KEY="),
        "{copied}"
    );
    assert!(copied.contains(&secret));
    ui(cx, window, |window, cx| {
        window.click("access-key-copy-config", cx)
    });
    let copied = cx
        .update(|cx| cx.read_from_clipboard().and_then(|i| i.text()))
        .unwrap();
    let config: serde_json::Value = serde_json::from_str(&copied).unwrap();
    assert_eq!(
        config["mcpServers"]["malakt-mahoz"]["env"]["MALAKT_MAHOZ_KEY"],
        secret.as_str()
    );

    ui(cx, window, |window, cx| {
        window.click("access-entry-read", cx)
    });
    assert!(keys(cx)[0].read_only);
    ui(cx, window, |window, cx| {
        window.click("access-entry-write", cx)
    });
    assert!(!keys(cx)[0].read_only);
    ui(cx, window, |window, cx| {
        window.click("access-entry-read", cx)
    });
    assert!(!keys(cx)[0].while_locked);
    let asked = passkey(cx, Ok(()));
    ui(cx, window, |window, cx| {
        window.click(("access-entry-lock", 0usize), cx)
    });
    assert!(keys(cx)[0].while_locked);
    assert!(asked.lock().unwrap().is_empty());
    ui(cx, window, |window, cx| {
        window.click(("access-entry-lock", 1usize), cx)
    });
    assert!(!keys(cx)[0].while_locked);
    enable_lock(cx);
    passkey(cx, Err(Failure::Denied));
    ui(cx, window, |window, cx| {
        window.click(("access-entry-lock", 0usize), cx)
    });
    cx.run_until_parked();
    assert!(!keys(cx)[0].while_locked);
    let asked = passkey(cx, Ok(()));
    ui(cx, window, |window, cx| {
        window.click(("access-entry-lock", 0usize), cx)
    });
    cx.run_until_parked();
    assert_eq!(
        *asked.lock().unwrap(),
        ["ロック中もこのアクセスキーを許可する"]
    );
    assert!(keys(cx)[0].while_locked);

    ui(cx, window, |window, cx| window.click("access-key-hide", cx));
    ui(cx, window, |window, _| {
        assert!(window.try_find("access-key-secret").is_none())
    });

    ui(cx, window, |window, cx| window.press("escape", cx));
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.modal, Modal::Appearance);
        assert!(v.key_limits_open.is_none());
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find("access-key-detail").is_none());
        assert!(window.find(("access-key", 0usize)).visible());
    });

    ui(cx, window, |window, cx| {
        window.click(("access-key", 0usize), cx)
    });
    let before = keys(cx).remove(0);
    assert!(before.while_locked);
    passkey(cx, Err(Failure::Denied));
    ui(cx, window, |window, cx| {
        window.click("access-key-rotate", cx)
    });
    pick(
        cx,
        window,
        "新しいキーを発行する（今のキーは使えなくなります）",
    );
    cx.run_until_parked();
    assert_eq!(keys(cx).remove(0), before);
    assert_ne!(check(cx, &secret), Err(access::Denied::BadKey));
    cx.update(|cx| assert!(view.read(cx).issued_access_key.is_none()));
    let asked = passkey(cx, Ok(()));
    ui(cx, window, |window, cx| {
        window.click("access-key-rotate", cx)
    });
    pick(
        cx,
        window,
        "新しいキーを発行する（今のキーは使えなくなります）",
    );
    cx.run_until_parked();
    assert_eq!(
        *asked.lock().unwrap(),
        ["ロック中も使えるアクセスキーをローテートする"]
    );
    let rotated = cx.update(|cx| view.read(cx).issued_access_key.clone().unwrap());
    assert_ne!(rotated.secret, secret);
    assert_eq!(check(cx, &secret), Err(access::Denied::BadKey));
    let after = keys(cx).remove(0);
    assert_eq!(after, rotated.key);
    assert_eq!(
        (&after.id, &after.name, after.read_only, after.while_locked),
        (
            &before.id,
            &before.name,
            before.read_only,
            before.while_locked
        )
    );
    assert_eq!(
        (&after.starts, &after.expires, &after.windows),
        (&before.starts, &before.expires, &before.windows)
    );
    let secret = rotated.secret;
    ui(cx, window, |window, _| {
        assert!(window.find("access-key-secret").visible());
        assert!(window.find("access-key-copy").visible());
    });

    ui(cx, window, |window, cx| {
        window.click("access-key-revoke", cx)
    });
    pick(cx, window, "このキーを失効させる（元に戻せません）");
    assert!(keys(cx).is_empty());
    assert_eq!(check(cx, &secret), Err(access::Denied::BadKey));
    ui(cx, window, |window, _| {
        assert!(window.try_find("access-key-detail").is_none());
        assert!(window.find("access-key-none").visible());
    });

    ui(cx, window, |window, cx| window.click("access-key-add", cx));
    ui(cx, window, |window, cx| window.press("enter", cx));
    ui(cx, window, |window, cx| window.press("escape", cx));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Appearance));
    ui(cx, window, |window, cx| window.press("escape", cx));
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.modal, Modal::None);
        assert!(v.issued_access_key.is_none());
    });
}

#[gpui_kit::test]
fn keyless_rules_are_added_changed_and_removed(cx: &mut TestAppContext) {
    let _one = SECURITY_TESTS.lock().unwrap_or_else(|e| e.into_inner());
    use malakt_mahoz::state::CustomizeSection;
    start(cx);
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.open_appearance(window, cx);
            v.show_appearance_section(CustomizeSection::McpConnection, window, cx);
        })
    });
    let rules = |cx: &mut TestAppContext| store(cx, |s| s.keyless_rules().unwrap());
    assert_eq!(rules(cx).len(), 1);
    ui(cx, window, |window, _| {
        assert!(window.find(("keyless", 0usize)).visible());
        assert!(window.try_find("keyless-none").is_none());
    });
    ui(cx, window, |window, cx| {
        window.click(("keyless", 0usize), cx)
    });
    ui(cx, window, |window, cx| {
        assert!(window.find("keyless-detail").visible());
        window.click("access-entry-read", cx);
    });
    assert!(rules(cx)[0].read_only);
    ui(cx, window, |window, cx| {
        window.click(("access-entry-hours", 2usize), cx)
    });
    assert_eq!(rules(cx)[0].when_label(), "平日 9:00〜18:00");
    ui(cx, window, |window, cx| {
        window.click("access-entry-back", cx)
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find("keyless-detail").is_none());
        assert!(window.find(("keyless", 0usize)).visible());
    });
    ui(cx, window, |window, cx| window.click("keyless-add", cx));
    assert_eq!(rules(cx).len(), 2);
    assert!(!rules(cx)[1].read_only);
    ui(cx, window, |window, cx| {
        assert!(window.find("keyless-detail").visible());
        window.click(("access-entry-lock", 0usize), cx);
    });
    assert!(rules(cx)[1].while_locked);
    ui(cx, window, |window, cx| window.click("keyless-remove", cx));
    assert_eq!(rules(cx).len(), 1);
    ui(cx, window, |window, cx| {
        assert!(window.try_find("keyless-detail").is_none());
        window.click(("keyless", 0usize), cx);
    });
    ui(cx, window, |window, cx| {
        assert!(window.find("keyless-detail").visible());
        window.click("keyless-remove", cx);
    });
    assert!(rules(cx).is_empty());
    ui(cx, window, |window, _| {
        assert!(window.find("keyless-none").visible())
    });
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Appearance));
}

#[gpui_kit::test]
fn mcp_opens_over_http_from_the_settings(cx: &mut TestAppContext) {
    let _one = SECURITY_TESTS.lock().unwrap_or_else(|e| e.into_inner());
    use malakt_mahoz::mcp_http::{self, Config, PortMode};
    use malakt_mahoz::state::CustomizeSection;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    let free = || {
        std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    };
    let (first, second) = (free(), free());
    let mut opened = Store::open(&path).unwrap();
    mcp_http::save(
        &mut opened,
        &Config {
            autostart: false,
            mode: PortMode::Auto,
            port: first,
        },
    )
    .unwrap();
    cx.update(|cx| malakt_mahoz::init(opened, cx));
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.open_appearance(window, cx);
            v.show_appearance_section(CustomizeSection::McpConnection, window, cx);
        })
    });
    let saved = |cx: &mut TestAppContext| store(cx, |s| mcp_http::config(s).unwrap());
    ui(cx, window, |window, _| {
        assert!(window.try_find("mcp-http-url").is_none())
    });
    ui(cx, window, |window, cx| window.click("mcp-http-start", cx));
    assert_eq!(cx.update(|cx| mcp_http::port(cx)), Some(first));
    ui(cx, window, |window, _| {
        assert!(window.find("mcp-http-url").visible());
    });
    ui(cx, window, |window, cx| window.click("mcp-http-copy", cx));
    let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|i| i.text()));
    assert_eq!(copied, Some(mcp_http::url(first)));
    ui(cx, window, |window, cx| {
        window.click(("mcp-http-port-mode", 1usize), cx)
    });
    assert_eq!(saved(cx).mode, PortMode::Fixed);
    assert_eq!(cx.update(|cx| mcp_http::port(cx)), Some(first));
    ui(cx, window, |window, cx| window.click("mcp-http-port", cx));
    ui(cx, window, |window, cx| {
        window.input(&second.to_string(), cx);
        window.press("enter", cx);
    });
    assert_eq!(cx.update(|cx| mcp_http::port(cx)), Some(second));
    assert_eq!(saved(cx).port, second);
    ui(cx, window, |window, cx| window.click("mcp-http-port", cx));
    ui(cx, window, |window, cx| {
        window.input("http", cx);
        window.press("enter", cx);
    });
    cx.update(|cx| {
        let v = view.read(cx);
        let error = v.mcp_http_error.clone().unwrap_or_default();
        assert!(
            error.contains("ポート番号は 1〜65535 の数字です"),
            "{error}"
        );
        assert!(v.error.is_none());
    });
    ui(cx, window, |window, _| {
        assert!(window.find("mcp-http-error").visible())
    });
    ui(cx, window, |window, cx| window.press("escape", cx));
    assert_eq!(cx.update(|cx| mcp_http::port(cx)), Some(second));
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.show_appearance_section(CustomizeSection::AccessKeys, window, cx);
            v.issue_access_key(window, cx);
            v.save_access_key_name(window, cx);
        })
    });
    ui(cx, window, |window, cx| {
        window.click("access-key-copy-http", cx)
    });
    let copied = cx
        .update(|cx| cx.read_from_clipboard().and_then(|i| i.text()))
        .unwrap();
    assert!(copied.contains(&mcp_http::url(second)), "{copied}");
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.close_access_entry();
            v.show_appearance_section(CustomizeSection::McpConnection, window, cx);
        })
    });
    assert!(!saved(cx).autostart);
    ui(cx, window, |window, cx| window.click("mcp-http-stop", cx));
    assert_eq!(cx.update(|cx| mcp_http::port(cx)), None);
    ui(cx, window, |window, cx| {
        window.click("mcp-http-autostart", cx)
    });
    assert!(saved(cx).autostart);
    assert_eq!(cx.update(|cx| mcp_http::port(cx)), None);
    ui(cx, window, |_, cx| {
        view.update(cx, |v, cx| v.start_mcp_http_at_launch(cx))
    });
    assert_eq!(cx.update(|cx| mcp_http::port(cx)), Some(second));
    ui(cx, window, |window, cx| window.click("mcp-http-stop", cx));
    assert_eq!(cx.update(|cx| mcp_http::port(cx)), None);
    ui(cx, window, |window, _| {
        assert!(window.try_find("mcp-http-url").is_none());
        assert!(window.try_find("mcp-http-error").is_none());
    });
}

#[gpui_kit::test]
fn mcp_http_on_a_port_that_is_already_taken(cx: &mut TestAppContext) {
    let _one = SECURITY_TESTS.lock().unwrap_or_else(|e| e.into_inner());
    use malakt_mahoz::mcp_http::{self, Config, PortMode};
    use malakt_mahoz::state::CustomizeSection;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let busy = taken.local_addr().unwrap().port();
    let mut opened = Store::open(&path).unwrap();
    mcp_http::save(
        &mut opened,
        &Config {
            autostart: false,
            mode: PortMode::Fixed,
            port: busy,
        },
    )
    .unwrap();
    cx.update(|cx| malakt_mahoz::init(opened, cx));
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.open_appearance(window, cx);
            v.show_appearance_section(CustomizeSection::McpConnection, window, cx);
        })
    });
    let saved = |cx: &mut TestAppContext| store(cx, |s| mcp_http::config(s).unwrap());

    ui(cx, window, |window, cx| window.click("mcp-http-start", cx));
    assert_eq!(cx.update(|cx| mcp_http::port(cx)), None);
    cx.update(|cx| {
        let v = view.read(cx);
        let error = v.mcp_http_error.clone().unwrap();
        assert!(
            error.contains(&format!("ポート {busy} はほかのアプリが使っています")),
            "{error}"
        );
        assert!(!error.contains("os error"), "{error}");
        assert!(v.error.is_none());
    });
    ui(cx, window, |window, _| {
        assert!(window.find("mcp-http-error").visible());
        assert!(window.try_find("mcp-http-url").is_none());
        assert!(window.find("mcp-http-start").visible());
    });

    ui(cx, window, |window, cx| {
        window.click(("mcp-http-port-mode", 0usize), cx)
    });
    ui(cx, window, |window, cx| window.click("mcp-http-start", cx));
    let port = cx.update(|cx| mcp_http::port(cx)).unwrap();
    assert_ne!(port, busy);
    assert_eq!(
        saved(cx),
        Config {
            autostart: false,
            mode: PortMode::Auto,
            port
        }
    );
    cx.update(|cx| assert!(view.read(cx).mcp_http_error.is_none()));
    ui(cx, window, |window, _| {
        assert!(window.try_find("mcp-http-error").is_none());
        assert!(window.find("mcp-http-url").visible());
    });
    for _ in 0..3 {
        ui(cx, window, |window, cx| window.click("mcp-http-stop", cx));
        assert_eq!(cx.update(|cx| mcp_http::port(cx)), None);
        ui(cx, window, |window, cx| window.click("mcp-http-start", cx));
        assert_eq!(cx.update(|cx| mcp_http::port(cx)), Some(port));
    }
    ui(cx, window, |window, cx| window.click("mcp-http-stop", cx));
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            mcp_http::save(
                &mut db.store,
                &Config {
                    autostart: true,
                    mode: PortMode::Fixed,
                    port: busy,
                },
            )
            .unwrap()
        })
    });
    ui(cx, window, |_, cx| {
        view.update(cx, |v, cx| v.start_mcp_http_at_launch(cx))
    });
    assert_eq!(cx.update(|cx| mcp_http::port(cx)), None);
    cx.update(|cx| {
        let error = view.read(cx).error.clone().unwrap_or_default();
        assert!(error.contains("ほかのアプリが使っています"), "{error}");
    });
    ui(cx, window, |window, cx| {
        window.click(("mcp-http-port-mode", 0usize), cx)
    });
    ui(cx, window, |window, cx| window.click("mcp-http-start", cx));
    assert!(cx.update(|cx| mcp_http::port(cx)).is_some());
    ui(cx, window, |window, cx| window.click("mcp-http-stop", cx));
    assert_eq!(cx.update(|cx| mcp_http::port(cx)), None);
    drop(taken);
}

#[gpui_kit::test]
fn access_keys_get_a_period_and_hours(cx: &mut TestAppContext) {
    let _one = SECURITY_TESTS.lock().unwrap_or_else(|e| e.into_inner());
    use malakt_core::access::Window as Hours;
    use malakt_mahoz::state::CustomizeSection;
    start(cx);
    let (window, view) = open(cx, wide());
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store
                .issue_access_key("Claude Code", false, false)
                .unwrap();
        })
    });
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.open_appearance(window, cx);
            v.show_appearance_section(CustomizeSection::AccessKeys, window, cx);
        })
    });
    let key = |cx: &mut TestAppContext| store(cx, |s| s.access_keys().unwrap().remove(0));
    let type_in = |cx: &mut TestAppContext, id: &'static str, text: &'static str| {
        ui(cx, window, |window, cx| {
            window.click(id, cx);
            window.press("secondary-a", cx);
            window.press("backspace", cx);
            if !text.is_empty() {
                window.input(text, cx);
            }
            window.press("enter", cx);
        });
    };
    ui(cx, window, |window, cx| {
        assert!(window.try_find("access-entry-expires").is_none());
        window.click(("access-key", 0usize), cx);
    });

    ui(cx, window, |window, cx| {
        window.click("access-entry-expires", cx)
    });
    cx.update(|cx| assert!(view.read(cx).date_pick.is_some()));
    type_in(cx, "pick-date-input", "2000/1/1");
    assert_eq!(key(cx).expires.as_deref(), Some("2000-01-01"));
    let usable = |cx: &mut TestAppContext| key(cx).usable_at(malakt_core::access::now_local());
    assert!(matches!(
        usable(cx),
        Err(malakt_core::access::Denied::Expired { .. })
    ));
    ui(cx, window, |window, _| {
        assert!(window.find("access-entry-status").visible())
    });
    ui(cx, window, |window, cx| {
        window.click("access-entry-expiry-menu", cx)
    });
    pick(cx, window, "7 日");
    let expires = key(cx).expires.unwrap();
    assert!(
        expires.as_str() > malakt_core::view::now().as_str(),
        "{expires}"
    );
    assert_eq!(usable(cx), Ok(()));
    ui(cx, window, |window, cx| {
        window.click("access-entry-starts", cx)
    });
    type_in(cx, "pick-date-input", "2099/1/1");
    assert_eq!(key(cx).starts.as_deref(), Some("2099-01-01"));
    assert!(matches!(
        usable(cx),
        Err(malakt_core::access::Denied::NotYet { .. })
    ));
    ui(cx, window, |window, cx| {
        window.click("access-entry-starts-clear", cx)
    });
    assert_eq!(key(cx).starts, None);

    ui(cx, window, |window, cx| {
        window.click(("access-entry-hours", 1usize), cx)
    });
    assert_eq!(key(cx).windows, vec![Hours::standard()]);
    ui(cx, window, |window, cx| {
        window.click(("access-entry-to", 0usize), cx)
    });
    pick(cx, window, "19:00");
    let hours = key(cx).windows[0].clone();
    assert_eq!((hours.from, hours.to), (9 * 60, 19 * 60));
    ui(cx, window, |window, cx| {
        window.click(("access-entry-from", 0usize), cx)
    });
    pick(cx, window, "10:00");
    assert_eq!(key(cx).windows[0].from, 10 * 60);
    ui(cx, window, |window, cx| {
        window.click(("access-entry-hours", 2usize), cx)
    });
    let w = key(cx).windows[0].clone();
    assert_eq!(
        (w.days, w.from, w.to),
        (vec![0, 1, 2, 3, 4], 10 * 60, 19 * 60)
    );

    ui(cx, window, |window, cx| {
        window.click(("access-entry-hours", 3usize), cx)
    });
    ui(cx, window, |window, _| {
        assert!(window.find(("access-entry-day", 6usize)).visible())
    });
    ui(cx, window, |window, cx| {
        window.scroll(
            ("access-entry-day", 5usize),
            gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-300.))),
            cx,
        )
    });
    ui(cx, window, |window, cx| {
        window.click(("access-entry-day", 6usize), cx)
    });
    ui(cx, window, |window, cx| {
        window.click(("access-entry-day", 0usize), cx)
    });
    assert_eq!(key(cx).windows[0].days, vec![1, 2, 3, 4, 6]);
    ui(cx, window, |window, _| {
        assert!(window.find(("access-entry-day", 0usize)).visible())
    });
    ui(cx, window, |window, cx| {
        window.click(("access-entry-from", 1 + 6 * 8usize), cx)
    });
    pick(cx, window, "11:00");
    let windows = key(cx).windows;
    assert_eq!(windows.len(), 2);
    assert_eq!(windows[0].days, vec![1, 2, 3, 4]);
    assert_eq!(
        (windows[1].days.clone(), windows[1].from),
        (vec![6], 11 * 60)
    );

    ui(cx, window, |window, cx| {
        window.click(("access-entry-hours", 0usize), cx)
    });
    assert!(key(cx).windows.is_empty());
    ui(cx, window, |window, cx| {
        window.click("access-entry-expires", cx)
    });
    ui(cx, window, |window, cx| window.click("date-clear", cx));
    assert!(!key(cx).limited());
}

#[gpui_kit::test]
fn the_gear_opens_settings_with_everything_inside(cx: &mut TestAppContext) {
    use malakt_mahoz::state::CustomizeSection as Section;
    use malakt_mahoz::state::SettingsPage as Page;
    start(cx);
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| window.click("open-settings", cx));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Appearance));
    ui(cx, window, |window, _| {
        assert!(window.find(page_nav(Page::Appearance)).visible());
        assert!(window.find(("preset", 0usize)).visible());
        assert!(unseen(window, "person-add"));
        assert!(unseen(window, "new-window"));
    });

    ui(cx, window, |window, cx| {
        window.click(page_nav(Page::People), cx)
    });
    ui(cx, window, |window, _| {
        assert!(window.find("person-add").visible());
        assert!(unseen(window, ("preset", 0usize)));
    });
    cx.update(|cx| {
        let view = view.read(cx);
        assert!(view.appearance_pinned);
        assert_eq!(view.appearance_section, Section::People);
    });
    ui(cx, window, |window, cx| {
        window.click(page_nav(Page::Keys), cx)
    });
    ui(cx, window, |window, _| {
        assert!(window.find("keys-open").visible())
    });

    ui(cx, window, |window, cx| {
        window.click(page_nav(Page::Appearance), cx)
    });
    ui(cx, window, |window, cx| {
        assert!(window.find(("preset", 0usize)).visible());
        assert!(window.find("appearance-preview").visible());
        window.click(section_nav(Section::Display), cx)
    });
    cx.update(|cx| assert_eq!(view.read(cx).appearance_section, Section::Display));
    ui(cx, window, |window, _| {
        assert!(unseen(window, ("preset", 0usize)));
    });

    let before = cx.update(|cx| cx.windows().len());
    ui(cx, window, |window, cx| {
        window.click(page_nav(Page::General), cx)
    });
    ui(cx, window, |window, cx| {
        window.click(section_nav(Section::Window), cx)
    });
    ui(cx, window, |window, cx| window.click("new-window", cx));
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows().len()), before + 1);

    let asked = passkey(cx, Ok(()));
    ui(cx, window, |window, cx| {
        window.click(page_nav(Page::Security), cx)
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find("lock-now").is_none())
    });
    ui(cx, window, |window, cx| window.click("lock-passkey", cx));
    assert_eq!(*asked.lock().unwrap(), ["ロックを有効にする"]);
    ui(cx, window, |window, cx| window.click("lock-now", cx));
    cx.run_until_parked();
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.modal, Modal::None);
        assert!(!view.unlocked(cx));
    });
}

#[gpui_kit::test]
fn settings_search_spans_pages(cx: &mut TestAppContext) {
    use malakt_mahoz::state::SettingsPage as Page;
    start(cx);
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| window.click("open-settings", cx));
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.inputs
                .customize_search
                .update(cx, |s, cx| s.set_value("ロック", window, cx))
        })
    });
    ui(cx, window, |window, _| {
        assert!(window.find("lock-passkey").visible());
        assert!(window.try_find(("preset", 0usize)).is_none());
    });
    ui(cx, window, |window, cx| {
        window.click(page_nav(Page::Appearance), cx)
    });
    cx.update(|cx| {
        assert_eq!(view.read(cx).inputs.customize_search.read(cx).value(), "");
    });
    ui(cx, window, |window, _| {
        assert!(window.find(("preset", 0usize)).visible());
        assert!(unseen(window, "lock-passkey"));
    });
    ui(cx, window, |window, cx| {
        window.click(page_nav(Page::Security), cx)
    });
    ui(cx, window, |window, _| {
        assert!(window.find("lock-passkey").visible());
        assert!(unseen(window, ("preset", 0usize)));
    });
}

#[gpui_kit::test]
fn settings_fit_a_narrow_window(cx: &mut TestAppContext) {
    use malakt_mahoz::state::SettingsPage as Page;
    start(cx);
    let (window, view) = open(cx, win(700., 600.));
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_appearance(window, cx))
    });
    ui(cx, window, |window, cx| {
        window.click(page_nav(Page::Appearance), cx)
    });
    ui(cx, window, |window, _| {
        assert!(window.find("customize-search").visible());
        assert!(window.find(("preset", 0usize)).visible());
        assert!(window.try_find("appearance-preview").is_none());
        assert!(window
            .try_find(section_nav(malakt_mahoz::state::CustomizeSection::Layout))
            .is_none());
    });
}

fn let_dialogs_settle(cx: &mut TestAppContext, window: AnyWindowHandle) {
    for _ in 0..12 {
        cx.executor()
            .advance_clock(malakt_mahoz::motion::LONGEST_STEP);
        ui(cx, window, |_, _| {});
    }
}

fn next_frame_after(cx: &mut TestAppContext, window: AnyWindowHandle, ms: u64) {
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(ms));
    cx.run_until_parked();
    cx.simulate_window_frame(window);
    cx.run_until_parked();
}

fn settings_fade_in_and_out_here(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    view: &Entity<MainView>,
) {
    cx.update(|cx| view.update(cx, |v, _| v.motion = true));
    cx.update_window(window, |_, window, _| window.activate_window())
        .unwrap();
    ui(cx, window, |_, _| {});
    ui(cx, window, |window, cx| window.click("open-settings", cx));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Appearance));
    let opacity = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).dialog_t.get());
    let mut seen = vec![opacity(cx)];
    assert_eq!(seen[0], 0.);
    let (_, full) = malakt_mahoz::part::redraw_counts();
    for _ in 0..20 {
        next_frame_after(cx, window, 16);
        seen.push(opacity(cx));
    }
    assert_eq!(malakt_mahoz::part::redraw_counts().1, full, "{seen:?}");
    assert!(seen.windows(2).all(|w| w[0] <= w[1]), "{seen:?}");
    let mut moving: Vec<f32> = seen
        .iter()
        .copied()
        .filter(|t| *t > 0. && *t < 1.)
        .collect();
    moving.dedup();
    assert!(moving.len() >= 8, "{seen:?}");
    assert_eq!(seen.last().copied(), Some(1.), "{seen:?}");

    ui(cx, window, |window, cx| window.click("dialog-close", cx));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
    let closing = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, _| {
            window.try_find("dialog-closing").is_some()
        })
        .unwrap()
    };
    assert!(closing(cx));
    let (_, full) = malakt_mahoz::part::redraw_counts();
    let mut frames = 0;
    while closing(cx) {
        next_frame_after(cx, window, 16);
        frames += 1;
        assert!(frames < 30);
    }
    assert!(frames >= 8, "{frames}");
    assert_eq!(malakt_mahoz::part::redraw_counts().1, full);
}

fn slow_frames_keep_the_settings_motion_here(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    view: &Entity<MainView>,
) {
    cx.update(|cx| view.update(cx, |v, _| v.motion = true));
    cx.update_window(window, |_, window, _| window.activate_window())
        .unwrap();
    ui(cx, window, |_, _| {});
    ui(cx, window, |window, cx| window.click("open-settings", cx));
    let opacity = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).dialog_t.get());
    let mut seen = vec![opacity(cx)];
    for _ in 0..3 {
        next_frame_after(cx, window, 300);
        seen.push(opacity(cx));
    }
    assert!(seen.iter().all(|t| *t < 1.), "{seen:?}");
    assert!(seen.windows(2).all(|w| w[0] < w[1]), "{seen:?}");
    for _ in 0..10 {
        next_frame_after(cx, window, 300);
    }
    assert_eq!(opacity(cx), 1.);

    ui(cx, window, |window, cx| window.click("dialog-close", cx));
    for _ in 0..3 {
        next_frame_after(cx, window, 300);
        ui(cx, window, |window, _| {
            assert!(window.try_find("dialog-closing").is_some())
        });
    }
    for _ in 0..10 {
        next_frame_after(cx, window, 300);
    }
    ui(cx, window, |window, _| {
        assert!(window.try_find("dialog-closing").is_none())
    });
}

fn settings_window_here(
    cx: &mut TestAppContext,
    spot: &str,
) -> (AnyWindowHandle, Entity<MainView>, Option<TestAppContext>) {
    use malakt_mahoz::PaneMode;
    match spot {
        "tasks" => {
            let (window, view) = open(cx, wide());
            (window, view, None)
        }
        "bots" => {
            let window =
                cx.update(|cx| malakt_mahoz::open_ai_window(PaneMode::ChatWindow, cx).unwrap());
            cx.run_until_parked();
            (window, frame_of(cx, window), None)
        }
        "shell" => {
            let window =
                cx.update(|cx| malakt_mahoz::open_ai_window(PaneMode::ShellWindow, cx).unwrap());
            cx.run_until_parked();
            (window, frame_of(cx, window), None)
        }
        _ => {
            let mut child = start_task_child(cx);
            let window = child.update(|cx| {
                malakt_mahoz::child::open_here(&malakt_mahoz::child::Open::Bots, cx).unwrap();
                cx.windows()[0]
            });
            child.run_until_parked();
            let view = frame_of(&mut child, window);
            (window, view, Some(child))
        }
    }
}

macro_rules! every_settings_window {
    ($name:ident, $body:ident) => {
        mod $name {
            use super::*;
            #[gpui_kit::test]
            fn task_window(cx: &mut TestAppContext) {
                start(cx);
                let (window, view, _) = settings_window_here(cx, "tasks");
                $body(cx, window, &view);
            }
            #[gpui_kit::test]
            fn bots_window(cx: &mut TestAppContext) {
                start(cx);
                let (window, view, _) = settings_window_here(cx, "bots");
                $body(cx, window, &view);
            }
            #[gpui_kit::test]
            fn shell_window(cx: &mut TestAppContext) {
                start(cx);
                let (window, view, _) = settings_window_here(cx, "shell");
                $body(cx, window, &view);
            }
            #[gpui_kit::test]
            fn another_process_bots_window(cx: &mut TestAppContext) {
                start_file(cx);
                let (window, view, child) = settings_window_here(cx, "child");
                let mut child = child.unwrap();
                $body(&mut child, window, &view);
            }
        }
    };
}

every_settings_window!(
    every_window_fades_the_settings_in_and_out,
    settings_fade_in_and_out_here
);
every_settings_window!(
    every_window_keeps_the_settings_motion_through_slow_frames,
    slow_frames_keep_the_settings_motion_here
);

#[gpui_kit::test]
fn task_detail_slides_out_when_closed(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    let ids: Vec<String> = cx.update(|cx| {
        view.update(cx, |v, cx| {
            ["うだこの書生", "りである吾輩"]
                .into_iter()
                .map(|title| {
                    let draft = malakt_core::TaskDraft {
                        title: title.into(),
                        ..Default::default()
                    };
                    v.write(cx, |s| Ok(s.create_task(None, &draft)?.id))
                        .unwrap()
                })
                .collect()
        })
    });
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    cx.update(|cx| view.update(cx, |v, _| v.motion = true));
    type Step<'a> = &'a dyn Fn(&mut gpui_kit::Window, &mut gpui_kit::App);
    let act = |cx: &mut TestAppContext, f: Step| {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            f(window, cx);
            window.render_frame(cx);
        })
        .unwrap();
    };
    let settle = |cx: &mut TestAppContext| {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(300));
        cx.run_until_parked();
        ui(cx, window, |_, _| {});
    };
    let closing = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, _| {
            window.try_find("panel-closing").is_some()
        })
        .unwrap()
    };
    let open_task = |cx: &mut TestAppContext, id: &str| {
        let (id, view) = (id.to_owned(), view.clone());
        act(cx, &move |window, cx| {
            view.update(cx, |v, cx| v.open_panel(&id, window, cx))
        });
    };
    let close_ways: [Step; 3] = [
        &|window, cx| window.click("close-panel", cx),
        &|window, cx| window.press("escape", cx),
        &|_, cx| view.update(cx, |v, cx| v.go(Nav::Home, cx)),
    ];
    for close in close_ways {
        open_task(cx, &ids[0]);
        settle(cx);
        assert!(!closing(cx));
        act(cx, close);
        cx.update(|cx| assert!(view.read(cx).detail.is_none()));
        assert!(closing(cx));
        act(cx, &|window, cx| window.click("ticket-open", cx));
        cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
        settle(cx);
        assert!(!closing(cx));
        ui(cx, window, |window, cx| window.click("nav-all", cx));
    }

    open_task(cx, &ids[0]);
    settle(cx);
    act(cx, &|window, cx| window.click("close-panel", cx));
    assert!(closing(cx));
    open_task(cx, &ids[1]);
    assert!(!closing(cx));
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(
            v.detail.as_ref().map(|d| d.task.id.as_str()),
            Some(ids[1].as_str())
        );
    });
}

#[gpui_kit::test]
fn sub_dialogs_fade_out(cx: &mut TestAppContext) {
    use malakt_mahoz::state::SubModal;
    start(cx);
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_appearance(window, cx))
    });
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.show_appearance_section(malakt_mahoz::state::CustomizeSection::Look, window, cx)
        })
    });
    ui(cx, window, |window, cx| window.click("font-open", cx));
    cx.update(|cx| assert_eq!(view.read(cx).sub_modal, Some(SubModal::Font)));
    cx.update(|cx| view.update(cx, |v, _| v.motion = true));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(250));
    ui(cx, window, |_, _| {});

    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.press("escape", cx);
        std::thread::sleep(std::time::Duration::from_millis(300));
        window.render_frame(cx);
        assert!(window.try_find("sub-modal-closing").is_some());
    })
    .unwrap();
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.sub_modal, None);
        assert_eq!(v.modal, Modal::Appearance);
    });
    let_dialogs_settle(cx, window);
    ui(cx, window, |window, _| {
        assert!(window.try_find("sub-modal-closing").is_none());
        assert!(window.try_find("font-open").is_some());
    });
}

#[gpui_kit::test]
fn completion_ticket_issued_here_and_redeemed_by_command(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    cx.update(|cx| malakt_mahoz::init(Store::open(&path).unwrap(), cx));
    let (window, view) = open(cx, win(1280., 2400.));
    let id = cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| {
                let me = s.create_person("自分", true)?;
                let phj6yuzl = s.create_person("zcqb7stw", false)?;
                let draft = malakt_core::TaskDraft {
                    title: "うだこの書生".into(),
                    assignee_ids: vec![me.id, phj6yuzl.id],
                    ..Default::default()
                };
                Ok(s.create_task(None, &draft)?.id)
            })
            .unwrap()
        })
    });
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
    ui(cx, window, |window, cx| window.click("ticket-open", cx));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Ticket(id.clone())));
    ui(cx, window, |window, cx| {
        window.click(("ticket-who", 1usize), cx)
    });
    ui(cx, window, |window, cx| window.click("ticket-issue", cx));
    let secret = cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.active_tickets(&id, cx), 1);
        view.issued_ticket
            .as_ref()
            .expect("発行した")
            .secret
            .clone()
    });
    {
        let mut at = Point::default();
        ui(cx, window, |window, _| {
            at = window.find("dialog").bounds().origin - Point::new(px(4.), px(4.))
        });
        let mut v = gpui_kit::VisualTestContext::from_window(window, cx);
        v.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
        v.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
        v.run_until_parked();
    }
    cx.update(|cx| {
        assert!(view.read(cx).issued_ticket.is_some());
        assert_eq!(view.read(cx).modal, Modal::Ticket(id.clone()));
    });
    ui(cx, window, |window, cx| window.click("dialog-close", cx));
    cx.update(|cx| assert!(view.read(cx).issued_ticket.is_none()));

    let args: Vec<String> = ["redeem", &secret, "--message", "時ばかりは何だかフワ"]
        .iter()
        .map(|a| (*a).to_owned())
        .collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = malakt_mahoz::cli::run(
        &args,
        None,
        || Store::open(&path),
        &mut std::io::empty(),
        &mut out,
        &mut err,
    );
    assert_eq!(code, 0, "{}", String::from_utf8_lossy(&err));

    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            assert!(db.changed_outside());
            cx.notify();
        })
    });
    cx.run_until_parked();
    let task = store(cx, |s| s.task(&id).unwrap());
    assert_eq!(task.done_count(), (1, 2));
    assert_eq!(task.status, Status::NeedsAction);
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.unread_notices, 1);
        assert_eq!(view.active_tickets(&id, cx), 0);
        assert_eq!(view.detail.as_ref().unwrap().comments.len(), 1);
    });
    let shown = cx.shown_system_notifications();
    assert_eq!(shown.len(), 1);
    assert_eq!(
        shown[0].title.as_ref(),
        "zcqb7stw さんが「うだこの書生」の自分の分を完了にしました（1/2 人）"
    );
    assert_eq!(shown[0].body.as_ref(), "時ばかりは何だかフワ");
}

#[gpui_kit::test]
fn self_is_always_there_and_workspaces_take_icons(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    let me = store(cx, |s| s.people().unwrap());
    assert_eq!(me.len(), 1);
    assert!(me[0].is_self);

    let ws = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            cx.notify();
            db.store.create_workspace(None, "引っ越し").unwrap().id
        })
    });
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(ws.clone()), cx)));
    cx.run_until_parked();

    ui(cx, window, |window, cx| window.click("ws-settings", cx));
    ui(cx, window, |window, cx| {
        window.click(("def-as", 0usize), cx)
    });
    ui(cx, window, |window, cx| {
        window.click("ws-settings-save", cx)
    });
    let saved = store(cx, |s| s.task_defaults(&ws).unwrap());
    assert_eq!(saved.assignee_ids, [me[0].id.clone()]);

    ui(cx, window, |window, cx| {
        window.click(("ws-more", 0usize), cx)
    });
    ui(cx, window, |window, cx| window.press("down", cx));
    ui(cx, window, |window, cx| window.press("enter", cx));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::WorkspaceIcon(ws.clone())));
    ui(cx, window, |window, cx| {
        window.click(("ws-icon", 13usize), cx)
    });
    ui(cx, window, |window, cx| {
        window.click(("ws-color", 2usize), cx)
    });
    let saved = store(cx, |s| s.workspace(&ws).unwrap());
    assert_eq!(saved.icon.as_deref(), Some("rocket"));
    assert_eq!(saved.color.as_deref(), Some("orange"));
    ui(cx, window, |window, cx| {
        window.click(("ws-color", 0usize), cx)
    });
    let saved = store(cx, |s| s.workspace(&ws).unwrap());
    assert_eq!(saved.icon.as_deref(), Some("rocket"));
    assert_eq!(saved.color, None);
    ui(cx, window, |window, cx| window.press("escape", cx));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
}

#[gpui_kit::test]
fn quick_add_row_takes_status_and_priority(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, win(1280., 800.));
    ui(cx, window, |window, cx| window.click("nav-all", cx));

    ui(cx, window, |window, cx| window.click("quick-priority", cx));
    ui(cx, window, |window, cx| {
        window.press("down", cx);
        window.press("enter", cx);
    });
    ui(cx, window, |window, cx| window.click("quick-status", cx));
    ui(cx, window, |window, cx| {
        window.press("down", cx);
        window.press("down", cx);
        window.press("enter", cx);
    });
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.quick.priority, 1);
        assert_eq!(view.quick.status, Status::InProcess);
    });

    ui(cx, window, |window, cx| {
        window.click("quick-add", cx);
        window.input("まだ無いどこで", cx);
        window.press("enter", cx);
    });
    let task = all_tasks(cx).remove(0);
    assert_eq!(task.title, "まだ無いどこで");
    assert_eq!(task.priority, 1);
    assert_eq!(task.status, Status::InProcess);
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.quick.priority, 1);
        assert_eq!(view.quick.status, Status::InProcess);
    });
}

#[gpui_kit::test]
fn quick_add_row_starts_with_me_and_remembers(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, win(1280., 800.));
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    let me = cx.update(|cx| {
        let people = db::shared(cx).read(cx).store.people().unwrap();
        people.into_iter().find(|p| p.is_self).unwrap().id
    });
    cx.update(|cx| assert_eq!(view.read(cx).quick.assignee_ids, vec![me.clone()]));

    ui(cx, window, |window, cx| {
        window.click("quick-add", cx);
        window.input("食うという話で", cx);
        window.press("enter", cx);
    });
    assert_eq!(all_tasks(cx)[0].assignee_ids, vec![me.clone()]);

    ui(cx, window, |window, cx| window.click("quick-assignee", cx));
    ui(cx, window, |window, cx| {
        window.press("down", cx);
        window.press("enter", cx);
    });
    ui(cx, window, |window, cx| window.click("quick-status", cx));
    ui(cx, window, |window, cx| {
        window.press("down", cx);
        window.press("down", cx);
        window.press("enter", cx);
    });
    ui(cx, window, |window, cx| {
        window.click("quick-add", cx);
        window.input("まだ無いどこで", cx);
        window.press("enter", cx);
    });
    let task = all_tasks(cx)
        .into_iter()
        .find(|t| t.title == "まだ無いどこで")
        .unwrap();
    assert!(task.assignee_ids.is_empty());
    assert_eq!(task.status, Status::InProcess);

    let (again, view) = open(cx, win(1280., 800.));
    ui(cx, again, |window, cx| window.click("nav-all", cx));
    cx.update(|cx| {
        let view = view.read(cx);
        assert!(view.quick.assignee_ids.is_empty());
        assert_eq!(view.quick.status, Status::InProcess);
    });
}

#[gpui_kit::test]
fn title_is_edited_in_place(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        window.click("nav-all", cx);
        window.click("quick-add", cx);
        window.input("ら別段恐ろ", cx);
        window.press("enter", cx);
    });
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));

    ui(cx, window, |window, cx| window.click("detail-title", cx));
    ui(cx, window, |window, cx| {
        assert_eq!(window.find("title-input").value(), Some("ら別段恐ろ"));
        window.input("しい", cx);
        window.press("enter", cx);
    });
    assert_eq!(all_tasks(cx)[0].title, "ら別段恐ろしい");
    assert!(cx.update(|cx| view.read(cx).editing.is_none()));

    ui(cx, window, |window, cx| window.click("detail-title", cx));
    ui(cx, window, |window, cx| {
        window.input("も", cx);
        window.press("escape", cx);
    });
    assert_eq!(all_tasks(cx)[0].title, "ら別段恐ろしい");
    assert!(cx.update(|cx| view.read(cx).editing.is_none()));
}

#[gpui_kit::test]
fn categories_are_removed_only_by_their_x(cx: &mut TestAppContext) {
    start(cx);
    let (window, _view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        window.click("nav-all", cx);
        window.click("quick-add", cx);
        window.input("て煮て食うとい", cx);
        window.press("enter", cx);
    });
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
    let categories = |cx: &mut TestAppContext| all_tasks(cx)[0].categories.clone();
    for name in ["PR", "会場"] {
        ui(cx, window, |window, cx| window.click("category-input", cx));
        ui(cx, window, |window, cx| {
            window.input(name, cx);
            window.press("enter", cx);
        });
    }
    assert_eq!(categories(cx), ["PR", "会場"]);

    ui(cx, window, |window, cx| window.click(("p-cat", 0usize), cx));
    assert_eq!(categories(cx), ["PR", "会場"]);

    ui(cx, window, |window, cx| {
        window.click(("p-cat-remove", 0usize), cx)
    });
    assert_eq!(categories(cx), ["会場"]);
    ui(cx, window, |window, _| {
        assert!(window.find(("p-cat", 0usize)).visible());
    });
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| assert!(db.store.undo().unwrap()));
    });
    assert_eq!(categories(cx), ["PR", "会場"]);
}

#[gpui_kit::test]
fn urls_are_added_and_removed_under_the_title(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        window.click("nav-all", cx);
        window.click("quick-add", cx);
        window.input("て煮て食うとい", cx);
        window.press("enter", cx);
    });
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
    let urls = |cx: &mut TestAppContext| all_tasks(cx)[0].urls.clone();

    ui(cx, window, |window, cx| window.click("url-add", cx));
    ui(cx, window, |window, cx| {
        window.input(
            "github.com/v45vilpg/app/pull/7 https://ij8nrifm.example/map",
            cx,
        );
        window.press("enter", cx);
    });
    assert_eq!(
        urls(cx),
        [
            "https://github.com/v45vilpg/app/pull/7",
            "https://ij8nrifm.example/map"
        ]
    );
    assert!(cx.update(|cx| view.read(cx).editing.is_none()));
    ui(cx, window, |window, _| {
        assert!(window.find(("task-url", 1usize)).visible());
    });

    ui(cx, window, |window, cx| window.click("url-add", cx));
    ui(cx, window, |window, cx| {
        window.input("メモ", cx);
        window.press("enter", cx);
    });
    assert_eq!(urls(cx).len(), 2);
    cx.update(|cx| {
        let view = view.read(cx);
        assert!(view.error.as_ref().is_some_and(|e| e.contains("「メモ」")));
        assert_eq!(view.editing, Some(malakt_mahoz::state::Editing::Url));
    });
    ui(cx, window, |window, cx| window.press("escape", cx));
    assert!(cx.update(|cx| view.read(cx).editing.is_none()));
    assert_eq!(urls(cx).len(), 2);

    ui(cx, window, |window, cx| {
        window.click(("task-url-remove", 0usize), cx)
    });
    assert_eq!(urls(cx), ["https://ij8nrifm.example/map"]);
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| assert!(db.store.undo().unwrap()));
    });
    assert_eq!(urls(cx).len(), 2);
}

#[gpui_kit::test]
fn due_picker_takes_days_times_and_spellings(cx: &mut TestAppContext) {
    use chrono::{Datelike, NaiveDate};
    use malakt_core::view::{add_days, today};
    start(cx);
    cx.update(|cx| malakt_mahoz::theme::set_overlay(false, cx).unwrap());
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        window.click("nav-all", cx);
        window.click("quick-add", cx);
        window.input("の掌に載せ", cx);
        window.press("enter", cx);
    });
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
    let due = |cx: &mut TestAppContext| all_tasks(cx)[0].due.clone();
    let start = |cx: &mut TestAppContext| all_tasks(cx)[0].start.clone();
    let open_now = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).date_pick.is_some());
    let shown = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let inputs = &view.read(cx).inputs;
            (
                inputs.pick_date.read(cx).value().to_string(),
                inputs.pick_time.read(cx).value().to_string(),
            )
        })
    };
    let type_in = |cx: &mut TestAppContext, id: &'static str, text: &'static str| {
        ui(cx, window, |window, cx| {
            window.click(id, cx);
            window.press("secondary-a", cx);
            window.press("backspace", cx);
            if !text.is_empty() {
                window.input(text, cx);
            }
            window.press("enter", cx);
        });
    };
    let click = |cx: &mut TestAppContext, id: &'static str| {
        ui(cx, window, |window, cx| window.click(id, cx));
    };
    let chip = |cx: &mut TestAppContext, id: &'static str, ix: usize| {
        ui(cx, window, |window, cx| window.click((id, ix), cx));
    };
    let tomorrow = add_days(&today(), 1);
    let slash = |date: &str| {
        let d = NaiveDate::parse_from_str(date, "%Y-%m-%d").unwrap();
        format!("{}/{}/{}", d.year(), d.month(), d.day())
    };

    click(cx, "due-value");
    assert!(open_now(cx));
    type_in(cx, "pick-date-input", "明日");
    assert_eq!(due(cx), Some(tomorrow.clone()));
    assert!(!open_now(cx));

    click(cx, "due-value");
    assert_eq!(shown(cx), (slash(&tomorrow), String::new()));
    type_in(cx, "pick-time-input", "14時");
    assert_eq!(due(cx), Some(format!("{tomorrow} 14:00")));

    click(cx, "due-value");
    type_in(cx, "pick-date-input", "2027/1/5 午後3時半");
    assert_eq!(due(cx).as_deref(), Some("2027-01-05 15:30"));

    click(cx, "due-value");
    type_in(cx, "pick-time-input", "25時");
    assert!(open_now(cx));
    assert_eq!(due(cx).as_deref(), Some("2027-01-05 15:30"));
    ui(cx, window, |window, cx| window.press("escape", cx));
    assert!(!open_now(cx));
    assert_eq!(due(cx).as_deref(), Some("2027-01-05 15:30"));

    click(cx, "due-value");
    chip(cx, "time-chip", 4);
    assert_eq!(due(cx).as_deref(), Some("2027-01-05"));
    chip(cx, "time-chip", 0);
    assert_eq!(due(cx).as_deref(), Some("2027-01-05 09:00"));
    chip(cx, "date-chip", 1);
    assert_eq!(due(cx), Some(format!("{tomorrow} 09:00")));
    assert!(open_now(cx));
    assert_eq!(shown(cx), (slash(&tomorrow), "09:00".to_owned()));
    chip(cx, "date-chip", 1);
    assert!(!open_now(cx));

    click(cx, "due-value");
    click(cx, "date-next");
    let (year, month) = cx.update(|cx| view.read(cx).date_pick.as_ref().unwrap().month);
    let first = NaiveDate::from_ymd_opt(year, month, 1).unwrap();
    ui(cx, window, |window, cx| {
        window.click(("date-day", first.num_days_from_ce() as usize), cx)
    });
    assert_eq!(due(cx), Some(format!("{} 09:00", first.format("%Y-%m-%d"))));

    ui(cx, window, |window, cx| {
        window.press("right", cx);
        window.press("enter", cx);
    });
    let second = first.succ_opt().unwrap();
    assert_eq!(
        due(cx),
        Some(format!("{} 09:00", second.format("%Y-%m-%d")))
    );

    click(cx, "date-clear");
    assert_eq!(due(cx), None);
    assert!(!open_now(cx));

    click(cx, "start-value");
    type_in(cx, "pick-date-input", "20270104 10時");
    assert_eq!(start(cx).as_deref(), Some("2027-01-04 10:00"));

    click(cx, "start-value");
    chip(cx, "date-chip", 1);
    assert_eq!(start(cx), Some(format!("{tomorrow} 10:00")));
    ui(cx, window, |window, cx| {
        window.click("pick-time-input", cx);
        window.press("secondary-a", cx);
        window.press("backspace", cx);
        window.input("17時", cx);
    });
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
    assert_eq!(start(cx), Some(format!("{tomorrow} 17:00")));
    assert!(!open_now(cx));

    click(cx, "due-value");
    type_in(cx, "pick-date-input", "明日 18時");
    let day = malakt_core::view::format_date(&tomorrow, &today());
    cx.update(|cx| {
        let task = &view.read(cx).tasks[0];
        assert_eq!(
            malakt_core::view::format_span(
                task.start.as_deref(),
                task.due.as_deref().unwrap(),
                &today()
            ),
            format!("{day} 17:00–18:00")
        );
    });

    ui(cx, window, |window, cx| window.click(("due", 0usize), cx));
    assert!(open_now(cx));
    chip(cx, "date-chip", 0);
    assert_eq!(due(cx), Some(format!("{} 18:00", today())));
}

#[gpui_kit::test]
fn theme_buttons_switch_the_colors(cx: &mut TestAppContext) {
    use gpui_kit::component::{ActiveTheme, Theme};
    start(cx);
    let (window, _view) = open(cx, wide());
    let look = |cx: &mut TestAppContext| {
        cx.update(|cx| (Theme::global(cx).mode.is_dark(), cx.theme().background))
    };
    let saved = |cx: &mut TestAppContext| store(cx, |s| s.setting("theme").unwrap());

    ui(cx, window, |window, cx| window.click(("theme", 1usize), cx));
    let (dark, dark_bg) = look(cx);
    assert!(dark);
    assert_eq!(saved(cx).as_deref(), Some("dark"));

    ui(cx, window, |window, cx| window.click(("theme", 0usize), cx));
    let (dark, light_bg) = look(cx);
    assert!(!dark);
    assert_ne!(dark_bg, light_bg);
    assert_eq!(saved(cx).as_deref(), Some("light"));

    ui(cx, window, |window, cx| window.click(("theme", 1usize), cx));
    assert_eq!(look(cx), (true, dark_bg));
    ui(cx, window, |window, cx| window.click(("theme", 2usize), cx));
    assert_eq!(saved(cx).as_deref(), Some("system"));
}

#[gpui_kit::test]
fn font_and_colors_are_chosen_in_settings(cx: &mut TestAppContext) {
    use gpui_kit::component::{ActiveTheme, Theme};
    use malakt_mahoz::state::SubModal;
    use malakt_mahoz::theme::{self, Color, Slot};
    start(cx);
    let (window, view) = open(cx, wide());
    let saved = |cx: &mut TestAppContext, key: &str| store(cx, |s| s.setting(key).unwrap());
    let font = |cx: &mut TestAppContext| cx.update(|cx| cx.theme().font_family.to_string());
    let stock = cx.update(|cx| (cx.theme().primary, cx.theme().background));
    assert_eq!(font(cx), "LINE Seed JP");

    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_appearance(window, cx))
    });
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.show_appearance_section(malakt_mahoz::state::CustomizeSection::Look, window, cx)
        })
    });
    ui(cx, window, |window, cx| window.click("font-open", cx));
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            assert_eq!(v.sub_modal, Some(SubModal::Font));
            assert_eq!(v.fonts[0], "LINE Seed JP");
            v.fonts = ["LINE Seed JP", "Noto Sans", "Noto Serif"]
                .map(String::from)
                .to_vec();
            cx.notify();
        })
    });
    let chain = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).font_list(false, cx));
    let search = |cx: &mut TestAppContext, text: &str| {
        ui(cx, window, |window, cx| {
            let input = view.read(cx).inputs.font_search.clone();
            input.update(cx, |s, cx| s.set_value("", window, cx));
            window.input(text, cx);
        })
    };

    search(cx, "serif");
    ui(cx, window, |window, cx| {
        assert!(window.try_find(("font", 1usize)).is_none());
        window.click(("font", 0usize), cx)
    });
    assert_eq!(chain(cx), ["LINE Seed JP", "Noto Serif"]);
    assert_eq!(
        saved(cx, "font.families").as_deref(),
        Some(r#"["LINE Seed JP","Noto Serif"]"#)
    );
    assert_eq!(font(cx), "LINE Seed JP");
    search(cx, "sans");
    ui(cx, window, |window, cx| window.click(("font", 0usize), cx));
    assert_eq!(chain(cx), ["LINE Seed JP", "Noto Serif", "Noto Sans"]);

    let center = |cx: &mut TestAppContext, ix: usize| {
        let mut at = Point::default();
        ui(cx, window, |window, _| {
            at = window.find(("font-chain-row", ix)).bounds().center()
        });
        at
    };
    let drag = |cx: &mut TestAppContext, from: Point<Pixels>, to: Point<Pixels>| {
        let mut v = gpui_kit::VisualTestContext::from_window(window, cx);
        v.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        for step in 1..=4 {
            let t = step as f32 / 4.;
            let at = Point::new(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t);
            v.simulate_mouse_move(at, MouseButton::Left, Modifiers::default());
            v.update(|window, cx| window.render_frame(cx));
        }
        v.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
        v.run_until_parked();
    };
    let first = center(cx, 0);
    drag(cx, first, Point::new(first.x, first.y + px(3.)));
    assert_eq!(chain(cx), ["LINE Seed JP", "Noto Serif", "Noto Sans"]);
    let (first, third) = (center(cx, 0), center(cx, 2));
    drag(cx, third, first);
    assert_eq!(chain(cx), ["Noto Sans", "LINE Seed JP", "Noto Serif"]);
    assert_eq!(font(cx), "Noto Sans");
    cx.update(|cx| assert!(view.read(cx).font_drag.is_none()));

    ui(cx, window, |window, cx| {
        window.click(("font-remove", 0usize), cx)
    });
    assert_eq!(chain(cx), ["LINE Seed JP", "Noto Serif"]);
    search(cx, "serif");
    ui(cx, window, |window, cx| window.click(("font", 0usize), cx));
    assert_eq!(chain(cx), ["LINE Seed JP"]);
    assert_eq!(saved(cx, "font.families"), None);
    ui(cx, window, |window, _| {
        assert!(window.try_find(("font-remove", 0usize)).is_none())
    });
    search(cx, "serif");
    ui(cx, window, |window, cx| window.click(("font", 0usize), cx));
    ui(cx, window, |window, cx| {
        window.click(("font-remove", 0usize), cx)
    });
    assert_eq!(chain(cx), ["Noto Serif"]);
    assert_eq!(font(cx), "Noto Serif");
    assert_eq!(
        saved(cx, "font.families").as_deref(),
        Some(r#"["Noto Serif"]"#)
    );

    ui(cx, window, |window, cx| window.press("escape", cx));
    assert!(cx.update(|cx| {
        let v = view.read(cx);
        v.sub_modal.is_none() && v.modal == Modal::Appearance
    }));
    ui(cx, window, |window, cx| window.press("escape", cx));
    assert!(cx.update(|cx| view.read(cx).modal == Modal::None));

    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_appearance(window, cx))
    });
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.show_appearance_section(malakt_mahoz::state::CustomizeSection::Look, window, cx)
        })
    });
    let pick = |cx: &mut TestAppContext, slot: usize, hex: &str| {
        let color = Color::parse(hex).unwrap();
        ui(cx, window, |window, cx| {
            window.click(("color-open", slot), cx)
        });
        assert!(cx.update(|cx| view.read(cx).color_pickers[slot].read(cx).is_open()));
        ui(cx, window, |window, cx| {
            let picker = view.read(cx).color_pickers[slot].clone();
            picker.update(cx, |p, cx| p.select_color(color.into(), window, cx));
        });
    };
    pick(cx, 0, "#1d4ed8");
    pick(cx, 1, "#fdf6e3");
    pick(cx, 2, "#002b36");
    assert_eq!(saved(cx, "color.accent").as_deref(), Some("#1d4ed8"));
    assert_eq!(
        saved(cx, "color.background.light").as_deref(),
        Some("#fdf6e3")
    );
    assert_eq!(
        saved(cx, "color.background.dark").as_deref(),
        Some("#002b36")
    );
    let hex = |color: gpui_kit::Hsla| Color::from(color).hex();
    ui(cx, window, |window, cx| {
        theme::set(theme::Choice::Light, window, cx).unwrap()
    });
    let light = cx.update(|cx| (cx.theme().primary, cx.theme().background));
    assert_eq!(hex(light.0), "#1d4ed8");
    assert_eq!(hex(light.1), "#fdf6e3");
    ui(cx, window, |window, cx| {
        theme::set(theme::Choice::Dark, window, cx).unwrap()
    });
    let dark = cx.update(|cx| (cx.theme().primary, cx.theme().background));
    assert_eq!(hex(dark.1), "#002b36");
    assert_ne!(dark.0, light.0);

    cx.update(|cx| {
        Theme::global_mut(cx).font_family = "x".into();
        theme::init(cx);
    });
    assert_eq!(font(cx), "Noto Serif");
    assert_eq!(hex(cx.update(|cx| cx.theme().background)), "#002b36");

    for id in ["font-reset", "accent-reset", "light-reset", "dark-reset"] {
        ui(cx, window, |window, cx| window.click(id, cx));
    }
    for key in [
        "font.family",
        "font.families",
        "color.accent",
        "color.background.light",
        "color.background.dark",
    ] {
        assert_eq!(saved(cx, key), None, "{key}");
    }
    assert_eq!(font(cx), "LINE Seed JP");
    ui(cx, window, |window, cx| {
        theme::set(theme::Choice::Light, window, cx).unwrap()
    });
    assert_eq!(
        cx.update(|cx| (cx.theme().primary, cx.theme().background)),
        stock
    );
    assert_eq!(
        cx.update(|cx| theme::shown(Slot::Accent, cx).hex()),
        "#86600f"
    );
}

#[gpui_kit::test]
fn mono_fonts_are_chosen_in_settings(cx: &mut TestAppContext) {
    use gpui_kit::component::ActiveTheme;
    use malakt_mahoz::state::SubModal;
    use malakt_mahoz::theme::SYMBOL_FONT;
    start(cx);
    let (window, view) = open(cx, wide());
    let saved = |cx: &mut TestAppContext| store(cx, |s| s.setting("font.mono").unwrap());
    let stock = cx.update(|cx| cx.theme().mono_font_family.to_string());
    let chain = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).font_list(true, cx));
    let search = |cx: &mut TestAppContext, text: &str| {
        ui(cx, window, |window, cx| {
            let input = view.read(cx).inputs.font_search.clone();
            input.update(cx, |s, cx| s.set_value("", window, cx));
            window.input(text, cx);
        })
    };

    assert_eq!(chain(cx), [stock.as_str(), SYMBOL_FONT]);
    assert_eq!(
        cx.update(|cx| malakt_mahoz::fonts::mono(cx)
            .fallbacks
            .unwrap()
            .fallback_list()
            .to_vec()),
        [SYMBOL_FONT]
    );

    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_appearance(window, cx))
    });
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.show_appearance_section(malakt_mahoz::state::CustomizeSection::Look, window, cx)
        })
    });
    ui(cx, window, |window, cx| window.click("mono-font-open", cx));
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            assert_eq!(v.sub_modal, Some(SubModal::MonoFont));
            v.fonts = ["LINE Seed JP", "Noto Sans Mono", "Sarasa Mono SC"]
                .map(String::from)
                .to_vec();
            cx.notify();
        })
    });
    search(cx, "sarasa");
    ui(cx, window, |window, cx| window.click(("font", 0usize), cx));
    assert_eq!(chain(cx), [stock.as_str(), SYMBOL_FONT, "Sarasa Mono SC"]);
    assert!(saved(cx).is_some());
    assert_eq!(
        cx.update(|cx| view.read(cx).font_list(false, cx)),
        ["LINE Seed JP"]
    );
    ui(cx, window, |window, cx| {
        window.click(("font-remove", 2usize), cx)
    });
    assert_eq!(saved(cx), None);
    ui(cx, window, |window, cx| {
        window.click(("font-remove", 0usize), cx)
    });
    assert_eq!(chain(cx), [SYMBOL_FONT]);
    assert_eq!(
        cx.update(|cx| cx.theme().mono_font_family.to_string()),
        SYMBOL_FONT
    );
    ui(cx, window, |window, cx| window.press("escape", cx));
    ui(cx, window, |window, cx| window.click("mono-font-reset", cx));
    assert_eq!(saved(cx), None);
    assert_eq!(chain(cx), [stock.as_str(), SYMBOL_FONT]);
    assert_eq!(
        cx.update(|cx| cx.theme().mono_font_family.to_string()),
        stock
    );
}

#[gpui_kit::test]
fn the_old_single_font_setting_is_read_as_a_list(cx: &mut TestAppContext) {
    use gpui_kit::component::ActiveTheme;
    let mut old = Store::open_in_memory().unwrap();
    old.set_setting("font.family", Some("Noto Serif")).unwrap();
    cx.update(|cx| malakt_mahoz::init(old, cx));
    let (_window, view) = open(cx, wide());
    assert_eq!(
        cx.update(|cx| cx.theme().font_family.to_string()),
        "Noto Serif"
    );
    assert_eq!(
        cx.update(|cx| view.read(cx).font_list(false, cx)),
        ["Noto Serif"]
    );
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.set_font_list(false, vec!["Inter".into(), "Noto Serif".into()], cx)
        })
    });
    let saved = |cx: &mut TestAppContext, key: &str| store(cx, |s| s.setting(key).unwrap());
    assert_eq!(saved(cx, "font.family"), None);
    assert_eq!(
        saved(cx, "font.families").as_deref(),
        Some(r#"["Inter","Noto Serif"]"#)
    );
}

#[gpui_kit::test]
fn backdrop_and_cards_are_chosen_in_settings(cx: &mut TestAppContext) {
    use gpui_kit::component::ActiveTheme;
    use malakt_mahoz::state::SubModal;
    use malakt_mahoz::theme::{self, Color, Scene};
    start(cx);
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store.add_task_in(None, "何という考").unwrap();
            cx.notify();
        })
    });
    let (window, view) = open(cx, wide());
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::All, cx)));
    let saved = |cx: &mut TestAppContext, key: &str| store(cx, |s| s.setting(key).unwrap());
    let primary = |cx: &mut TestAppContext| cx.update(|cx| Color::from(cx.theme().primary).hex());
    ui(cx, window, |window, cx| {
        theme::set(theme::Choice::Light, window, cx).unwrap()
    });
    assert!(cx.update(|cx| theme::backdrop(cx).is_none()));

    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_appearance(window, cx))
    });
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.show_appearance_section(malakt_mahoz::state::CustomizeSection::Backdrop, window, cx)
        })
    });
    ui(cx, window, |window, cx| {
        assert!(window.try_find("clear-slider").is_none());
        window.click("scene-open", cx)
    });
    assert_eq!(
        cx.update(|cx| view.read(cx).sub_modal),
        Some(SubModal::Scene)
    );
    ui(cx, window, |window, cx| window.click(("scene", 1usize), cx));
    assert_eq!(saved(cx, "scene").as_deref(), Some("sky"));
    assert!(cx.update(|cx| theme::backdrop(cx).is_some()));
    assert_eq!(primary(cx), "#1f6fd0");
    ui(cx, window, |window, cx| window.press("escape", cx));
    assert!(cx.update(|cx| {
        let v = view.read(cx);
        v.sub_modal.is_none() && v.modal == Modal::Appearance
    }));

    let alpha = |cx: &mut TestAppContext| cx.update(|cx| theme::backdrop(cx).unwrap().alpha);
    let before = alpha(cx);
    ui(cx, window, |window, cx| {
        let slider = window.find("clear-slider").bounds();
        let right = gpui_kit::point(slider.size.width * 0.9, slider.size.height / 2.);
        window.click_at("clear-slider", right, cx)
    });
    assert!(alpha(cx) < before, "恐ろしいとも思わ、なかったから");
    assert_eq!(
        saved(cx, "scene.clear").and_then(|v| v.parse::<u8>().ok()),
        Some(cx.update(|cx| theme::clear(cx)))
    );
    assert!(cx.update(|cx| theme::clear(cx)) > theme::DEFAULT_CLEAR);
    ui(cx, window, |window, cx| window.click("blur-slider", cx));
    assert_eq!(saved(cx, "scene.blur").as_deref(), Some("50"));

    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.set_color(theme::Slot::Accent, Color::parse("#b3344f"), window, cx)
        })
    });
    assert_eq!(primary(cx), "#b3344f");
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.show_appearance_section(malakt_mahoz::state::CustomizeSection::Look, window, cx)
        })
    });
    ui(cx, window, |window, cx| window.click("accent-reset", cx));
    assert_eq!(primary(cx), "#1f6fd0");

    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.show_appearance_section(malakt_mahoz::state::CustomizeSection::Display, window, cx)
        })
    });
    ui(cx, window, |window, cx| {
        assert!(window.try_find(("col-head", 0usize)).is_some());
        window.click("cards-switch", cx)
    });
    assert_eq!(saved(cx, "list.cards").as_deref(), Some("1"));
    ui(cx, window, |window, _| {
        assert!(window.try_find(("col-head", 0usize)).is_none())
    });

    let place = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, _| {
            ["cards-switch", "float-switch", "nav-home"].map(|id| window.find(id).bounds())
        })
        .unwrap()
    };
    let bar_centers = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, _| {
            [
                window.find("toggle-sidebar").bounds(),
                window.find(("theme", 0usize)).bounds(),
                window.find("pane-split").bounds(),
                window.find("ai-toggle").bounds(),
                window.find("open-notices").bounds(),
                window.find("open-settings").bounds(),
            ]
            .map(|bounds| bounds.center().y)
        })
        .unwrap()
    };
    let flat = place(cx);
    let centers = bar_centers(cx);
    assert!(centers.iter().all(|y| *y == centers[0]), "{centers:?}");
    ui(cx, window, |window, cx| window.click("float-switch", cx));
    assert_eq!(saved(cx, "panels.float").as_deref(), Some("1"));
    assert!(cx.update(|cx| theme::floating(cx)));
    assert_eq!(place(cx), flat);
    let centers = bar_centers(cx);
    assert!(centers.iter().all(|y| *y == centers[0]), "{centers:?}");
    ui(cx, window, |window, cx| window.click("float-switch", cx));
    assert_eq!(saved(cx, "panels.float"), None);
    ui(cx, window, |window, cx| window.click("float-switch", cx));

    let day = cx.update(|cx| theme::backdrop(cx).unwrap().image.id);
    cx.update(theme::init);
    assert!(cx.update(|cx| theme::backdrop(cx).is_some()));
    ui(cx, window, |window, cx| {
        theme::set(theme::Choice::Dark, window, cx).unwrap()
    });
    assert_ne!(cx.update(|cx| theme::backdrop(cx).unwrap().image.id), day);

    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("に載.png");
    let broken = dir.path().join("とんと.png");
    std::fs::write(&broken, b"png?").unwrap();
    for bad in [missing, broken] {
        ui(cx, window, |window, cx| {
            view.update(cx, |v, cx| {
                v.set_scene(Scene::File(bad.clone()), window, cx)
            })
        });
        let error = cx.update(|cx| view.read(cx).error.clone()).unwrap();
        assert!(error.contains(&bad.display().to_string()), "{error}");
        assert_eq!(saved(cx, "scene").as_deref(), Some("sky"));
    }
    let own = dir.path().join("海.png");
    image::RgbaImage::from_pixel(8, 8, image::Rgba([20, 80, 160, 255]))
        .save(&own)
        .unwrap();
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.set_scene(Scene::File(own.clone()), window, cx)
        })
    });
    assert!(cx.update(|cx| view.read(cx).error.is_none()));
    assert_eq!(cx.update(|cx| theme::scene(cx)), Scene::File(own.clone()));
    assert_eq!(cx.update(|cx| theme::scene(cx).label()), "海.png");
    std::fs::remove_file(&own).unwrap();
    cx.update(theme::init);
    assert!(cx.update(|cx| theme::backdrop(cx).is_none()));
    assert!(cx.update(theme::take_failure).unwrap().contains("海.png"));

    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.show_appearance_section(malakt_mahoz::state::CustomizeSection::Backdrop, window, cx)
        })
    });
    ui(cx, window, |window, cx| window.click("scene-reset", cx));
    assert_eq!(saved(cx, "scene"), None);
    assert!(cx.update(|cx| theme::backdrop(cx).is_none()));
    ui(cx, window, |window, cx| {
        theme::set(theme::Choice::Light, window, cx).unwrap()
    });
    assert_eq!(primary(cx), "#86600f");
}

#[gpui_kit::test]
fn themes_are_chosen_and_saved_in_settings(cx: &mut TestAppContext) {
    use gpui_kit::component::ActiveTheme;
    use malakt_mahoz::theme::{self, Choice, Color, Preset, Scene};
    start(cx);
    let (window, view) = open(cx, wide());
    let saved = |cx: &mut TestAppContext, key: &str| store(cx, |s| s.setting(key).unwrap());
    let hex = |color: gpui_kit::Hsla| Color::from(color).hex();
    let stock: Vec<String> = Preset::recommended()
        .iter()
        .map(|p| p.name.clone())
        .collect();
    assert_eq!(stock[..3], ["標準", "ガラスと青い空", "ダークフォレスト"]);

    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_appearance(window, cx))
    });
    ui(cx, window, |window, cx| {
        assert!(window.find(("preset", 0usize)).visible());
        assert!(unseen(window, "font-open"));
        view.update(cx, |v, cx| {
            v.show_appearance_section(malakt_mahoz::state::CustomizeSection::Look, window, cx)
        })
    });
    ui(cx, window, |window, cx| {
        assert!(window.find("font-open").visible());
        assert!(unseen(window, ("preset", 0usize)));
        view.update(cx, |v, cx| {
            v.show_appearance_section(malakt_mahoz::state::CustomizeSection::Theme, window, cx)
        })
    });

    ui(cx, window, |window, cx| {
        window.click(("preset", 2usize), cx)
    });
    assert_eq!(saved(cx, "scene").as_deref(), Some("forest"));
    assert_eq!(saved(cx, "theme").as_deref(), Some("dark"));
    assert_eq!(saved(cx, "panels.float").as_deref(), Some("1"));
    assert_eq!(saved(cx, "scene.clear").as_deref(), Some("45"));
    assert!(cx.update(|cx| cx.theme().is_dark() && theme::backdrop(cx).is_some()));
    assert!(cx.update(|cx| (theme::backdrop(cx).unwrap().alpha - 0.55).abs() < 0.001));
    assert!(cx.update(|cx| Preset::recommended()[2].same_look(&theme::current("", cx))));

    let sakura = stock.iter().position(|n| n == "さくら").unwrap();
    ui(cx, window, |window, cx| {
        window.click(("preset", sakura), cx)
    });
    assert_eq!(saved(cx, "scene"), None);
    assert_eq!(saved(cx, "theme").as_deref(), Some("light"));
    assert_eq!(saved(cx, "panels.float"), None);
    assert!(cx.update(|cx| theme::backdrop(cx).is_none()));
    assert_eq!(hex(cx.update(|cx| cx.theme().background)), "#fdf1f5");
    assert_eq!(hex(cx.update(|cx| cx.theme().primary)), "#c2477a");

    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.set_cards(true, cx));
        window.click("preset-save", cx)
    });
    assert_eq!(
        cx.update(|cx| view.read(cx).preset_naming),
        Some(0),
        "だかフワフワした感じがあったばか"
    );
    ui(cx, window, |window, cx| window.input("えて煮て食", cx));
    ui(cx, window, |window, cx| window.press("enter", cx));
    let own = cx.update(|cx| theme::own_presets(cx).unwrap());
    assert_eq!(own.len(), 1);
    assert_eq!(own[0].name, "えて煮て食");
    assert!(own[0].cards && own[0].mode == Some(Choice::Light));
    assert_eq!(own[0].look.accent, Color::parse("#c2477a"));

    ui(cx, window, |window, cx| {
        window.click(("preset", 0usize), cx)
    });
    assert_eq!(saved(cx, "color.accent"), None);
    assert_eq!(saved(cx, "list.cards"), None);
    assert_eq!(hex(cx.update(|cx| cx.theme().primary)), "#86600f");
    ui(cx, window, |window, cx| {
        window.click(("own-preset", 0usize), cx)
    });
    assert_eq!(saved(cx, "list.cards").as_deref(), Some("1"));
    assert_eq!(hex(cx.update(|cx| cx.theme().background)), "#fdf1f5");

    ui(cx, window, |window, cx| {
        window.click(("own-preset-name", 0usize), cx)
    });
    ui(cx, window, |window, cx| window.input("x", cx));
    ui(cx, window, |window, cx| window.press("escape", cx));
    assert!(cx.update(|cx| {
        let v = view.read(cx);
        v.preset_naming.is_none() && v.modal == Modal::Appearance
    }));
    assert_eq!(
        cx.update(|cx| theme::own_presets(cx).unwrap()[0].name.clone()),
        "えて煮て食"
    );

    ui(cx, window, |window, cx| window.press("escape", cx));
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_appearance(window, cx))
    });
    assert_eq!(cx.update(|cx| view.read(cx).own_presets.len()), 1);

    let gone = Preset {
        name: "海".into(),
        scene: Scene::File("/に載/海.png".into()),
        ..own[0].clone()
    };
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.apply_preset(&gone, window, cx))
    });
    let error = cx.update(|cx| view.read(cx).error.clone()).unwrap();
    assert!(
        error.contains("海.png") && error.contains("テーマ「海」"),
        "{error}"
    );
    assert_eq!(saved(cx, "scene"), None);

    ui(cx, window, |window, cx| {
        window.click(("own-preset-delete", 0usize), cx)
    });
    assert_eq!(saved(cx, "presets"), None);
    assert!(cx.update(|cx| view.read(cx).own_presets.is_empty()));
    assert_eq!(hex(cx.update(|cx| cx.theme().background)), "#fdf1f5");
}

#[gpui_kit::test]
fn layouts_are_chosen_in_settings(cx: &mut TestAppContext) {
    use malakt_mahoz::theme::{self, Layout};
    start(cx);
    let task = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let task = db.store.add_task_in(None, "何という考").unwrap();
            cx.notify();
            task.id
        })
    });
    let (window, view) = open(cx, wide());
    let saved = |cx: &mut TestAppContext, key: &str| store(cx, |s| s.setting(key).unwrap());
    let list = |cx: &mut TestAppContext| {
        ui(cx, window, |_, _| ());
        cx.update(|cx| view.read(cx).list_width)
    };
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::All, cx)));
    let full = list(cx);
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_panel(&task, window, cx))
    });
    assert_eq!(list(cx), full);
    assert!(cx.update(|cx| Layout::PATTERNS[0].shown(false, cx)));
    assert_eq!(Layout::PATTERNS[0].name, "重ねる詳細");

    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_appearance(window, cx))
    });
    let section = |cx: &mut TestAppContext, ix: usize| {
        use malakt_mahoz::state::CustomizeSection as Section;
        let section = [Section::Theme, Section::Layout][ix];
        ui(cx, window, |window, cx| {
            view.update(cx, |v, cx| v.show_appearance_section(section, window, cx))
        });
    };
    let choose = |cx: &mut TestAppContext, name: &str| {
        let ix = Layout::PATTERNS
            .iter()
            .position(|l| l.name == name)
            .unwrap();
        section(cx, 1);
        ui(cx, window, |window, cx| window.click(("layout", ix), cx));
        let chat = cx.update(|cx| view.read(cx).ai_docked(cx));
        assert!(
            cx.update(|cx| Layout::PATTERNS[ix].shown(chat, cx)),
            "{name}"
        );
    };

    choose(cx, "一覧と詳細");
    assert_eq!(saved(cx, "panel.overlay").as_deref(), Some("0"));
    let beside = list(cx);
    assert!(beside < full);
    section(cx, 0);
    ui(cx, window, |window, cx| {
        window.click(("preset", 1usize), cx)
    });
    assert_eq!(saved(cx, "panel.overlay").as_deref(), Some("0"));
    ui(cx, window, |window, cx| {
        window.click(("preset", 0usize), cx)
    });

    choose(cx, "重ねる詳細");
    assert_eq!(saved(cx, "panel.overlay"), None);
    assert_eq!(list(cx), full);

    choose(cx, "カード");
    assert_eq!(saved(cx, "panel.overlay"), None);
    assert_eq!(saved(cx, "list.cards").as_deref(), Some("1"));
    assert_eq!(list(cx), full);

    choose(cx, "浮いたパネル");
    assert_eq!(saved(cx, "list.cards"), None);
    assert_eq!(saved(cx, "panels.float").as_deref(), Some("1"));
    assert_eq!(list(cx), full);

    choose(cx, "3 カラム");
    assert_eq!(saved(cx, "panels.float"), None);
    assert_eq!(saved(cx, "panel.overlay").as_deref(), Some("0"));
    assert!(cx.update(|cx| view.read(cx).ai_docked(cx)));
    assert!(cx.update(|cx| view.read(cx).modal == Modal::Appearance));
    choose(cx, "一覧と詳細");
    assert!(!cx.update(|cx| view.read(cx).ai_docked(cx)));
    ui(cx, window, |window, cx| window.press("escape", cx));
    assert!(cx.update(|cx| view.read(cx).modal == Modal::None));

    cx.update(|cx| theme::apply_layout(&Layout::PATTERNS[1], cx).unwrap());
    cx.update(theme::init);
    assert_eq!(saved(cx, "panel.overlay").as_deref(), Some("0"));
    assert!(!cx.update(|cx| theme::overlay(cx)));
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store.set_setting("panel.overlay", Some("1")).unwrap()
        })
    });
    assert!(cx.update(|cx| theme::overlay(cx)));
}

#[gpui_kit::test]
fn customize_settings_are_searched(cx: &mut TestAppContext) {
    use malakt_mahoz::state::CustomizeSection;
    use malakt_mahoz::state::SettingsPage as Page;
    start(cx);
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_appearance(window, cx))
    });
    let page = |window: &gpui_kit::Window, page: Page| window.try_find(page_nav(page)).is_some();
    ui(cx, window, |window, _| {
        assert!(Page::ALL.iter().all(|p| page(window, *p)));
    });

    ui(cx, window, |window, cx| window.input("行の間隔", cx));
    ui(cx, window, |window, _| {
        assert!(window.try_find(("density", 0usize)).is_some());
        assert!(window.try_find(("feel", 0usize)).is_none());
        assert!(window.try_find(("preset", 0usize)).is_none());
        assert!(Page::ALL.iter().all(|p| page(window, *p)));
    });

    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.inputs
                .customize_search
                .update(cx, |s, cx| s.set_value("カード", window, cx))
        })
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find("cards-switch").is_some());
        assert!(window.try_find("float-switch").is_some());
        assert!(window.try_find(("layout", 0usize)).is_some());
        assert!(window.try_find("font-open").is_none());
    });

    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.inputs
                .customize_search
                .update(cx, |s, cx| s.set_value("とで聞くとそれ", window, cx))
        })
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find("cards-switch").is_none());
        assert!(window.try_find("preset-save").is_none());
    });

    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.inputs
                .customize_search
                .update(cx, |s, cx| s.set_value("シェル", window, cx))
        })
    });
    ui(cx, window, |window, cx| {
        window.click(page_nav(Page::Ai), cx)
    });
    assert!(cx.update(|cx| {
        let v = view.read(cx);
        v.appearance_section.page() == Page::Ai
            && v.inputs.customize_search.read(cx).value().is_empty()
    }));
    ui(cx, window, |window, cx| {
        window.click(section_nav(CustomizeSection::AiBehavior), cx)
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find("shell-choice").is_some());
        assert!(Page::ALL.iter().all(|p| page(window, *p)));
    });

    ui(cx, window, |window, cx| window.input("色", cx));
    ui(cx, window, |window, cx| window.press("escape", cx));
    assert!(cx.update(|cx| view.read(cx).modal == Modal::None));
}

#[gpui_kit::test]
fn three_columns_fit_a_1920_wide_screen(cx: &mut TestAppContext) {
    use malakt_mahoz::state::PANEL_MIN;
    use malakt_mahoz::theme::Layout;
    start(cx);
    let task = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let task = db.store.add_task_in(None, "何という考").unwrap();
            cx.notify();
            task.id
        })
    });
    let scale = malakt_mahoz::UI_SCALE;
    let (window, view) = open(cx, size(px(1920.), px(1080.)));
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::All, cx)));
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.open_panel(&task, window, cx);
            let three = Layout::PATTERNS
                .iter()
                .find(|l| l.name == "3 カラム")
                .unwrap();
            v.apply_layout(three, window, cx);
        })
    });
    ui(cx, window, |_, _| ());
    assert!(cx.update(|cx| view.read(cx).ai_docked(cx)));
    ui(cx, window, |window, _| {
        let list = window.find(("title", 0usize)).bounds();
        let detail = window.find("detail-panel").bounds();
        let chat = window.find("ai-input").bounds();
        assert!(list.right() <= detail.left(), "{list:?} {detail:?}");
        assert!(detail.right() <= chat.left(), "{detail:?} {chat:?}");
        assert!(chat.right() <= px(1920.));
        assert!(detail.size.width + px(1.) >= px(PANEL_MIN * scale));
    });
    assert!(cx.update(|cx| view.read(cx).list_width) >= 400.);
}

#[gpui_kit::test]
fn density_and_editor_themes(cx: &mut TestAppContext) {
    use malakt_mahoz::theme::{self, Density, Preset};
    start(cx);
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store.add_task_in(None, "何という考").unwrap();
            cx.notify();
        })
    });
    let (window, view) = open(cx, wide());
    let saved = |cx: &mut TestAppContext, key: &str| store(cx, |s| s.setting(key).unwrap());
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::All, cx)));
    let row = |cx: &mut TestAppContext| {
        ui(cx, window, |_, _| ());
        cx.update(|cx| view.read(cx).row_sizes[0].1)
    };
    let standard = row(cx);

    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_appearance(window, cx))
    });
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.show_appearance_section(malakt_mahoz::state::CustomizeSection::Display, window, cx)
        })
    });
    ui(cx, window, |window, cx| {
        window.click(("density", 2usize), cx)
    });
    assert_eq!(saved(cx, "density").as_deref(), Some("compact"));
    let compact = row(cx);
    assert!(compact < standard, "{compact:?} {standard:?}");
    ui(cx, window, |window, cx| {
        window.click(("density", 0usize), cx)
    });
    assert_eq!(saved(cx, "density").as_deref(), Some("roomy"));
    assert!(row(cx) > standard);
    ui(cx, window, |window, cx| {
        window.click(("density", 1usize), cx)
    });
    assert_eq!(saved(cx, "density"), None);
    assert_eq!(row(cx), standard);
    cx.update(|cx| theme::set_density(Density::Compact, cx).unwrap());
    assert_eq!(cx.update(|cx| theme::density(cx)), Density::Compact);
    assert_eq!(row(cx), compact);
    cx.update(|cx| theme::set_density(Density::Standard, cx).unwrap());

    let editor = Preset::recommended()
        .iter()
        .position(|p| p.name == "エディタ風")
        .unwrap();
    let pick = |cx: &mut TestAppContext, fonts: &[&str]| {
        let fonts: Vec<String> = fonts.iter().map(|f| f.to_string()).collect();
        ui(cx, window, |window, cx| {
            view.update(cx, |v, cx| {
                v.open_appearance(window, cx);
                v.fonts = fonts;
                cx.notify();
            })
        });
        ui(cx, window, |window, cx| {
            window.click(("preset", editor), cx)
        });
    };
    pick(cx, &["LINE Seed JP", "Menlo", "Consolas"]);
    assert_eq!(saved(cx, "density").as_deref(), Some("compact"));
    assert_eq!(
        saved(cx, "font.families").as_deref(),
        Some(r#"["Consolas"]"#)
    );
    assert_eq!(saved(cx, "theme").as_deref(), Some("dark"));
    assert_eq!(row(cx), compact);

    pick(cx, &["LINE Seed JP", "Noto Serif"]);
    assert_eq!(saved(cx, "font.families"), None);
    assert_eq!(saved(cx, "density").as_deref(), Some("compact"));

    ui(cx, window, |window, cx| {
        window.click(("preset", 0usize), cx)
    });
    assert_eq!(saved(cx, "density"), None);
    assert_eq!(row(cx), standard);
}

#[gpui_kit::test]
fn hover_feel_follows_the_theme(cx: &mut TestAppContext) {
    use malakt_mahoz::theme::{self, Feel, Preset};
    start(cx);
    let (window, view) = open(cx, wide());
    let saved = |cx: &mut TestAppContext| store(cx, |s| s.setting("feel").unwrap());
    let feel = |cx: &mut TestAppContext| cx.update(|cx| theme::feel(cx));
    assert_eq!(feel(cx), Feel::Standard);

    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_appearance(window, cx))
    });
    let presets = Preset::recommended();
    let pick = |cx: &mut TestAppContext, name: &str| {
        let ix = presets.iter().position(|p| p.name == name).unwrap();
        ui(cx, window, |window, cx| window.click(("preset", ix), cx));
    };
    pick(cx, "ガラスと青い空");
    assert_eq!(feel(cx), Feel::Glass);
    assert_eq!(saved(cx).as_deref(), Some("glass"));
    pick(cx, "エディタ風");
    assert_eq!(feel(cx), Feel::Crisp);
    pick(cx, "さくら");
    assert_eq!(feel(cx), Feel::Tint);
    pick(cx, "標準");
    assert_eq!(feel(cx), Feel::Standard);
    assert_eq!(saved(cx), None);

    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.show_appearance_section(malakt_mahoz::state::CustomizeSection::Display, window, cx)
        })
    });
    for (ix, key) in [(1usize, "glass"), (2, "crisp"), (3, "tint")] {
        ui(cx, window, |window, cx| window.click(("feel", ix), cx));
        assert_eq!(saved(cx).as_deref(), Some(key));
        assert_eq!(feel(cx), Feel::ALL[ix]);
    }
    ui(cx, window, |window, cx| window.click(("feel", 0usize), cx));
    assert_eq!(saved(cx), None);
    assert_eq!(feel(cx), Feel::Standard);

    cx.update(|cx| theme::set_feel(Feel::Glass, cx).unwrap());
    assert_eq!(cx.update(|cx| theme::current("x", cx)).feel, Feel::Glass);
    cx.update(|cx| theme::set_feel(Feel::Standard, cx).unwrap());
}

#[gpui_kit::test]
fn workspace_icon_is_found_by_search(cx: &mut TestAppContext) {
    start(cx);
    let ws = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let ws = db.store.create_workspace(None, "旅行").unwrap();
            cx.notify();
            ws.id
        })
    });
    let (window, view) = open(cx, wide());
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(ws.clone()), cx)));
    ui(cx, window, |window, cx| {
        window.click(("ws-more", 0usize), cx)
    });
    ui(cx, window, |window, cx| window.press("down", cx));
    ui(cx, window, |window, cx| window.press("enter", cx));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::WorkspaceIcon(ws.clone())));

    ui(cx, window, |window, cx| {
        window.click("icon-search", cx);
        window.input("plane-takeoff", cx);
    });
    ui(cx, window, |window, cx| {
        window.click(("ws-icon", 0usize), cx)
    });
    let saved = store(cx, |s| s.workspace(&ws).unwrap());
    assert_eq!(saved.icon.as_deref(), Some("plane-takeoff"));

    ui(cx, window, |window, cx| {
        window.click("icon-search", cx);
        window.press("secondary-a", cx);
        window.input("猫", cx);
    });
    ui(cx, window, |window, cx| {
        window.click(("ws-icon", 0usize), cx)
    });
    let saved = store(cx, |s| s.workspace(&ws).unwrap());
    assert_eq!(saved.icon.as_deref(), Some("cat"));

    ui(cx, window, |window, cx| {
        window.click(("icon-category", 0usize), cx)
    });
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).icon_category,
            Some(malakt_mahoz::icons::Category::Nature)
        )
    });
    ui(cx, window, |window, cx| {
        window.click("icon-search", cx);
        window.press("secondary-a", cx);
        window.input("ぺんぎん", cx);
    });
    ui(cx, window, |window, cx| {
        window.click(("ws-icon", 0usize), cx)
    });
    let saved = store(cx, |s| s.workspace(&ws).unwrap());
    assert_eq!(saved.icon.as_deref(), Some("emoji-penguin"));
    ui(cx, window, |window, cx| {
        window.click(("icon-category", 1usize), cx)
    });
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).icon_category,
            Some(malakt_mahoz::icons::Category::Food)
        )
    });
    ui(cx, window, |window, cx| {
        window.click(("icon-category", 1usize), cx)
    });
    cx.update(|cx| assert_eq!(view.read(cx).icon_category, None));
    ui(cx, window, |window, cx| {
        window.click("icon-search", cx);
        window.press("secondary-a", cx);
        window.press("backspace", cx);
    });
    for (ix, category) in malakt_mahoz::icons::Category::ALL.into_iter().enumerate() {
        ui(cx, window, |window, cx| {
            window.click(("icon-category", ix), cx)
        });
        cx.update(|cx| assert_eq!(view.read(cx).icon_category, Some(category)));
        ui(cx, window, |window, cx| {
            window.click(("ws-icon", 0usize), cx)
        });
        let saved = store(cx, |s| s.workspace(&ws).unwrap());
        let first = malakt_mahoz::icons::search("", Some(category), &[], 1);
        assert_eq!(saved.icon.as_deref(), first.first().copied());
    }
}

#[gpui_kit::test]
fn unread_bubble_is_round(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    let set = |cx: &mut TestAppContext, n: u32| {
        cx.update(|cx| {
            view.update(cx, |v, cx| {
                v.unread_notices = n;
                cx.notify();
            })
        });
        cx.run_until_parked();
    };
    let ids = ["open-notices-count", "nav-notices-count"];
    set(cx, 0);
    ui(cx, window, |window, _| {
        for id in ids {
            assert!(window.try_find(id).is_none(), "{id}");
        }
    });
    let mut widths = std::collections::HashMap::new();
    for n in [1, 12, 150] {
        set(cx, n);
        ui(cx, window, |window, _| {
            for id in ids {
                let size = window.find(id).bounds().size;
                assert!(size.height > px(0.), "{id}");
                if n < 10 {
                    assert_eq!(size.width, size.height, "{id} {n}");
                } else {
                    assert!(size.width > size.height, "{id} {n}");
                    assert_eq!(size.height, widths[&(id, 1)], "{id} {n}");
                }
                widths.insert((id, n), size.width);
            }
        });
    }
    for id in ids {
        assert!(widths[&(id, 150)] > widths[&(id, 12)], "{id}");
    }
    set(cx, 3);
    ui(cx, window, |window, cx| window.click("toggle-sidebar", cx));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(400));
    ui(cx, window, |window, _| {
        let size = window.find("rail-notices-count").bounds().size;
        assert_eq!(size.width, size.height);
        assert_eq!(size, window.find("open-notices-count").bounds().size);
    });
}

#[gpui_kit::test]
fn sidebar_toggles_and_keeps_its_width(cx: &mut TestAppContext) {
    use malakt_mahoz::state::{RAIL_WIDTH, SIDEBAR_MAX, SIDEBAR_WIDTH};
    start(cx);
    let ws = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store.create_workspace(None, "のは時").unwrap().id
        })
    });
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        assert!(window.try_find("nav-all").is_some());
        assert!(window.try_find("rail").is_none());
        window.click("toggle-sidebar", cx);
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(400));
    let scale = malakt_mahoz::UI_SCALE;
    ui(cx, window, |window, _| {
        assert!(window.try_find("nav-all").is_none());
        assert!(window.try_find("sidebar-resize").is_none());
        let rail = window.find("rail").bounds();
        assert_eq!(rail.size.width, px(RAIL_WIDTH * scale));
        for id in ["rail-home", "rail-notices", "rail-all", "rail-unfiled"] {
            assert!(window.try_find(id).is_some(), "{id}");
        }
        assert_eq!(window.find("rail-all").label(), Some("すべてのタスク"));
        assert_eq!(window.find(("rail-ws", 0usize)).label(), Some("のは時"));
    });
    ui(cx, window, |window, cx| {
        window.click(("rail-ws", 0usize), cx)
    });
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.nav, Nav::Workspace(ws.clone()));
        assert!(v.sidebar_hidden);
    });
    ui(cx, window, |window, cx| window.click("rail-all", cx));
    cx.update(|cx| assert_eq!(view.read(cx).nav, Nav::All));

    ui(cx, window, |window, cx| window.click("toggle-sidebar", cx));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(400));
    ui(cx, window, |window, _| {
        assert!(window.try_find("rail").is_none());
        assert!(window.try_find("nav-all").is_some());
        assert!(window.try_find("sidebar-resize").is_some());
    });

    ui(cx, window, |window, cx| window.click("toggle-sidebar", cx));
    cx.update(|cx| assert!(view.read(cx).sidebar_hidden));
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| v.rename_workspace(ws.clone(), window, cx))
    })
    .unwrap();
    cx.run_until_parked();
    cx.update(|cx| assert!(!view.read(cx).sidebar_hidden));
    ui(cx, window, |window, _| {
        assert!(window.try_find("workspace-name-input").is_some())
    });

    cx.update(|cx| {
        view.update(cx, |v, cx| {
            assert_eq!(v.sidebar_width, SIDEBAR_WIDTH);
            v.sidebar_resizing = true;
            v.drag_sidebar(320., cx);
            v.drag_sidebar(9999., cx);
            v.finish_sidebar_drag(cx);
            assert_eq!(v.sidebar_width, SIDEBAR_MAX);
            assert!(!v.sidebar_resizing);
        })
    });
    let saved = store(cx, |s| s.setting("sidebar.width").unwrap());
    assert_eq!(saved.as_deref(), Some(SIDEBAR_MAX.to_string().as_str()));
    let (_second, second_view) = open(cx, wide());
    cx.update(|cx| assert_eq!(second_view.read(cx).sidebar_width, SIDEBAR_MAX));
}

#[gpui_kit::test]
fn assignee_cell_wraps_without_cutting(cx: &mut TestAppContext) {
    start(cx);
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let s = &mut db.store;
            let ids = [
                "mjqq5dfm p68m8tju",
                "Epjomkef Pbm1efuv",
                "zcqb7stw n3vypxli",
            ]
            .map(|name| s.create_person(name, false).unwrap().id)
            .to_vec();
            let draft = malakt_core::TaskDraft {
                title: "こで".into(),
                assignee_ids: ids,
                ..Default::default()
            };
            s.create_task(None, &draft).unwrap();
        })
    });
    let (window, view) = open(cx, wide());
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::All, cx)));
    ui(cx, window, |window, cx| window.click("tab-others", cx));
    let rem = cx.update(|cx| {
        use gpui_kit::component::ActiveTheme;
        cx.theme().font_size
    });
    let (line, gap) = (rem * 1.5, rem * 0.25);
    let heights = |cx: &mut TestAppContext| {
        let mut cell = px(0.);
        ui(cx, window, |window, _| {
            cell = window.find(("assignee", 0usize)).bounds().size.height;
        });
        let density = cx.update(|cx| view.read(cx).row_density);
        (cell, px(60. * malakt_mahoz::UI_SCALE * density.rows()))
    };
    let (cell, row) = heights(cx);
    assert!(cell >= line * 2. + gap, "{cell:?}");
    assert!(cell <= row, "{cell:?} > {row:?}");
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.set_density(malakt_mahoz::theme::Density::Compact, cx)
        })
    });
    let (cell, row) = heights(cx);
    assert!(cell >= line, "{cell:?}");
    assert!(cell < line * 2. + gap, "{cell:?}");
    assert!(cell <= row, "{cell:?} > {row:?}");
}

#[gpui_kit::test]
fn table_values_start_at_the_left_of_the_cell(cx: &mut TestAppContext) {
    use malakt_mahoz::state::{Column, COLUMN_MIN};
    start(cx);
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        window.click("nav-all", cx);
        window.click("quick-add", cx);
        window.input("なかったただ", cx);
        window.press("enter", cx);
    });
    let scale = malakt_mahoz::UI_SCALE;
    let check = |cx: &mut TestAppContext| {
        ui(cx, window, |window, _| {
            for id in ["status", "prio", "assignee", "due"] {
                let button = window.find((id, 0usize)).bounds();
                let value = window.within((id, 0usize)).find("value").bounds();
                assert!(value.left() >= button.left(), "{id}: {value:?} {button:?}");
                assert!(
                    value.left() - button.left() <= px(12. * scale),
                    "{id}: {value:?} {button:?}"
                );
                assert!(
                    value.right() <= button.right(),
                    "{id}: {value:?} {button:?}"
                );
            }
        });
    };
    check(cx);
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.start_column_resize(Column::Assignee, 0., cx);
            v.drag_column(9999., cx);
            v.finish_column_resize(cx);
            let width = v.columns.iter().find(|c| c.column == Column::Assignee);
            assert_eq!(width.unwrap().width, COLUMN_MIN);
        })
    });
    check(cx);
}

#[gpui_kit::test]
fn row_more_sits_inside_the_row(cx: &mut TestAppContext) {
    start(cx);
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store.create_workspace(None, "のは時").unwrap();
        })
    });
    let (window, _view) = open(cx, wide());
    ui(cx, window, |window, _| {
        for (row, more) in [("ws", "ws-more"), ("bot", "bot-more")] {
            let row = window.find((row, 0usize)).bounds();
            let more = window.find((more, 0usize)).bounds();
            assert!(row.left() < more.left(), "{row:?} {more:?}");
            assert!(more.right() < row.right(), "{row:?} {more:?}");
            assert!(row.top() <= more.top(), "{row:?} {more:?}");
            assert!(more.bottom() <= row.bottom(), "{row:?} {more:?}");
        }
    });
}

#[gpui_kit::test]
fn tree_caret_has_room_to_press(cx: &mut TestAppContext) {
    start(cx);
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let ws = db.store.create_workspace(None, "のは時").unwrap();
            db.store.create_workspace(Some(&ws.id), "けは").unwrap();
        })
    });
    let scale = malakt_mahoz::UI_SCALE;
    let (window, _view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        let caret = window.find(("caret", 0usize)).bounds();
        assert!(caret.size.width >= px(22. * scale), "{caret:?}");
        assert!(caret.size.height >= px(28. * scale), "{caret:?}");
        for id in [
            gpui_kit::ElementId::from("add-workspace"),
            ("ws-more", 0usize).into(),
        ] {
            let size = window.find(id.clone()).bounds().size;
            assert!(
                size.width.min(size.height) >= px(20. * scale),
                "{id:?}: {size:?}"
            );
        }
        let name = window.find(("ws", 0usize)).bounds();
        assert!(caret.right() <= name.left());
        assert!(window.try_find(("ws", 1usize)).is_some());
        window.click(("caret", 0usize), cx);
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find(("ws", 1usize)).is_none());
    });
}

#[gpui_kit::test]
fn detail_panel_resizes_and_keeps_its_width(cx: &mut TestAppContext) {
    use malakt_mahoz::state::{PANEL_MAX, PANEL_MIN, PANEL_WIDTH};
    start(cx);
    cx.update(|cx| malakt_mahoz::theme::set_overlay(false, cx).unwrap());
    let scale = malakt_mahoz::UI_SCALE;
    let (window, view) = open(cx, win(1600., 800.));
    ui(cx, window, |window, cx| {
        window.click("nav-all", cx);
        window.click("quick-add", cx);
        window.input("なかったただ", cx);
        window.press("enter", cx);
    });
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
    let width = |cx: &mut TestAppContext| {
        let mut width = px(0.);
        ui(cx, window, |window, _| {
            width = window.find("detail-panel").bounds().size.width + px(1.);
        });
        width
    };
    assert_eq!(width(cx), px(PANEL_WIDTH * scale));
    let beside = |cx: &mut TestAppContext| {
        ui(cx, window, |window, _| {
            let panel = window.find("detail-panel").bounds();
            let row = window.find(("title", 0usize)).bounds();
            assert!(row.right() <= panel.left(), "は書生という人間中で一");
            assert!(row.size.width >= px(120. * scale), "たしかもあとで聞く");
            let add = window.find("new-task-open").bounds();
            assert!(add.right() <= panel.left(), "じめした所でニャーニャー泣");
        });
    };
    beside(cx);

    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.start_panel_resize(1000., cx);
            v.drag_panel(1000. - 100. * scale, cx);
            assert_eq!(v.panel_width, PANEL_WIDTH + 100.);
            v.drag_panel(99999., cx);
            assert_eq!(v.panel_width, PANEL_MIN);
            v.drag_panel(1000. - 200. * scale, cx);
            v.finish_panel_resize(cx);
            assert_eq!(v.panel_width, PANEL_WIDTH + 200.);
            assert!(v.panel_resize.is_none());
        })
    });
    assert_eq!(width(cx), px((PANEL_WIDTH + 200.) * scale));
    let saved = store(cx, |s| s.setting("panel.width").unwrap());
    assert_eq!(
        saved.as_deref(),
        Some((PANEL_WIDTH + 200.).to_string().as_str())
    );

    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.start_panel_resize(1000., cx);
            v.drag_panel(-99999., cx);
            v.finish_panel_resize(cx);
            assert_eq!(v.panel_width, PANEL_MAX);
        })
    });
    beside(cx);

    let (narrow, narrow_view) = open(cx, win(900., 800.));
    ui(cx, narrow, |window, cx| {
        narrow_view.update(cx, |v, cx| v.go(Nav::All, cx));
        window.render_frame(cx);
        window.click(("title", 0usize), cx);
    });
    ui(cx, narrow, |window, _| {
        let panel = window.find("detail-panel").bounds();
        let sidebar = malakt_mahoz::state::SIDEBAR_WIDTH;
        assert_eq!(panel.size.width, px((900. - sidebar) * scale));
        assert!(window.try_find("panel-resize").is_none());
    });
    cx.update_window(narrow, |_, window, _| window.remove_window())
        .unwrap();

    let (_second, second_view) = open(cx, wide());
    cx.update(|cx| {
        assert_eq!(second_view.read(cx).panel_width, PANEL_MAX);
        view.update(cx, |v, cx| v.reset_panel_width(cx));
    });
    assert_eq!(width(cx), px(PANEL_WIDTH * scale));
    let saved = store(cx, |s| s.setting("panel.width").unwrap());
    assert_eq!(saved.as_deref(), Some(PANEL_WIDTH.to_string().as_str()));
}

#[gpui_kit::test]
fn table_columns_resize_reorder_hide_and_sort(cx: &mut TestAppContext) {
    use malakt_core::view::Sort;
    use malakt_mahoz::state::{Column, COLUMN_MAX, COLUMN_MIN};
    start(cx);
    let (window, view) = open(cx, win(1600., 800.));
    ui(cx, window, |window, cx| {
        window.click("nav-all", cx);
        window.click("quick-add", cx);
        window.input("なかったただ", cx);
        window.press("enter", cx);
    });
    let head = |column: Column| ("col-head", column as usize);
    ui(cx, window, |window, _| {
        for column in Column::ALL {
            let shown = !column.hidden_at_first();
            assert_eq!(window.try_find(head(column)).is_some(), shown);
            assert_eq!(
                window.try_find(("col-resize", column as usize)).is_some(),
                shown
            );
        }
        assert!(window.try_find("col-title").is_some());
    });

    cx.update(|cx| {
        view.update(cx, |v, cx| {
            let width =
                |v: &MainView, column| v.columns.iter().find(|c| c.column == column).unwrap().width;
            let scale = malakt_mahoz::UI_SCALE;
            v.start_column_resize(Column::Due, 500., cx);
            v.drag_column(500. - 40. * scale, cx);
            assert_eq!(width(v, Column::Due), Column::Due.default_width() + 40.);
            v.drag_column(-9999., cx);
            assert_eq!(width(v, Column::Due), COLUMN_MAX);
            v.drag_column(9999., cx);
            v.finish_column_resize(cx);
            assert_eq!(width(v, Column::Due), COLUMN_MIN);
            assert!(v.column_resize.is_none());
            v.reset_column_width(Column::Due, cx);
            assert_eq!(width(v, Column::Due), Column::Due.default_width());
            v.start_column_resize(Column::Status, 0., cx);
            v.drag_column(-20. * scale, cx);
            v.finish_column_resize(cx);

            v.column_drag = Some(malakt_mahoz::state::ColumnDrag {
                column: Column::Updated,
                start_x: 0.,
                moved: true,
                over: Some(Column::Status),
            });
            v.finish_column_drag(cx);
            assert_eq!(v.columns[0].column, Column::Updated);
            v.column_drag = Some(malakt_mahoz::state::ColumnDrag {
                column: Column::Due,
                start_x: 0.,
                moved: false,
                over: Some(Column::Status),
            });
            v.finish_column_drag(cx);
            assert_eq!(v.columns[4].column, Column::Due);

            v.toggle_column(Column::Assignee, cx);
        })
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find(head(Column::Assignee)).is_none());
        assert!(window.try_find(head(Column::Due)).is_some());
        assert!(window.try_find("quick-add-submit").is_some());
    });
    let saved = store(cx, |s| s.setting("table.columns").unwrap());
    assert_eq!(
        saved.as_deref(),
        Some(
            "updated:84,status:116,priority:84,-assignee:160,due:150,-last_comment:240,\
             comments:84,-estimate:96,-elapsed:96"
        )
    );

    let (second, second_view) = open(cx, win(1600., 800.));
    cx.update(|cx| {
        let v = second_view.read(cx);
        assert_eq!(v.columns[0].column, Column::Updated);
        assert!(v.columns[3].hidden);
    });
    ui(cx, second, |window, cx| window.click("nav-all", cx));
    ui(cx, second, |window, _| {
        assert!(window.try_find(head(Column::Assignee)).is_none())
    });

    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.sort_by(Sort::Title, true, cx);
            assert_eq!((v.query.sort, v.query.descending), (Sort::Title, true));
            v.sort_by(Sort::Title, true, cx);
            assert_eq!((v.query.sort, v.query.descending), (Sort::Due, false));
        })
    });
    let sorted = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let v = view.read(cx);
            (v.query.sort, v.query.descending)
        })
    };
    ui(cx, window, |window, cx| window.click("col-title", cx));
    assert_eq!(sorted(cx), (Sort::Title, false));
    cx.update(|cx| assert_eq!(view.read(cx).column_sorted(None), Some(false)));
    ui(cx, window, |window, cx| window.click("col-title", cx));
    assert_eq!(sorted(cx), (Sort::Title, true));
    cx.update(|cx| assert_eq!(view.read(cx).column_sorted(None), Some(true)));
    ui(cx, window, |window, cx| window.click("col-title", cx));
    assert_eq!(sorted(cx), (Sort::Title, false));
    let updated = ("col-menu", Column::Updated as usize);
    ui(cx, window, |window, cx| window.click(updated, cx));
    assert_eq!(sorted(cx), (Sort::Updated, true));
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).column_sorted(Some(Column::Updated)),
            Some(false)
        )
    });
    ui(cx, window, |window, cx| window.click(updated, cx));
    assert_eq!(sorted(cx), (Sort::Updated, false));
    cx.update(|cx| view.update(cx, |v, cx| v.sort_by_column(Some(Column::Assignee), cx)));
    assert_eq!(sorted(cx), (Sort::Assignee, false));

    let right_click = |cx: &mut TestAppContext, id: gpui_kit::ElementId| {
        let mut at = None;
        ui(cx, window, |window, _| {
            at = Some(window.try_find(id).unwrap().bounds().center());
        });
        let mut v = gpui_kit::VisualTestContext::from_window(window, cx);
        v.simulate_mouse_down(at.unwrap(), MouseButton::Right, Modifiers::default());
        v.simulate_mouse_up(at.unwrap(), MouseButton::Right, Modifiers::default());
        v.run_until_parked();
    };
    let menu_of = |cx: &mut TestAppContext| {
        cx.update(|cx| view.read(cx).column_menu.as_ref().map(|m| m.column))
    };
    right_click(cx, "col-title".into());
    assert_eq!(menu_of(cx), Some(None));
    assert_eq!(sorted(cx), (Sort::Assignee, false));
    right_click(cx, "col-title".into());
    assert_eq!(menu_of(cx), None);
    right_click(cx, ("col-menu", Column::Due as usize).into());
    assert_eq!(menu_of(cx), Some(Some(Column::Due)));
    ui(cx, window, |window, cx| {
        window.click(("col-menu", Column::Due as usize), cx)
    });
    assert_eq!(menu_of(cx), None);
    assert_eq!(sorted(cx), (Sort::Due, false));
}

#[gpui_kit::test]
fn task_link_is_copied_and_opens_from_a_comment_card(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, win(1600., 2400.));
    let (first, second) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let s = &mut db.store;
            let first = s.add_task_in(None, "なかったただ").unwrap();
            let second = s.add_task_in(None, "浮いた時ばか").unwrap();
            (first, second)
        })
    });

    cx.update(|cx| view.update(cx, |v, cx| v.reload(cx)));
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    cx.update(|cx| {
        window
            .update(cx, |_, window, cx| {
                view.update(cx, |v, cx| v.open_panel(&first.id, window, cx))
            })
            .unwrap()
    });
    ui(cx, window, |window, cx| window.click("copy-link", cx));
    let url = malakt_core::tasklink::url(&first.id);
    let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(copied.as_deref(), Some(url.as_str()));
    cx.update(|cx| assert!(view.read(cx).notice.is_some()));

    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let body = format!("て食うとい {url}");
            db.store.add_comment(&second.id, None, &body).unwrap();
            let gone = malakt_core::tasklink::url("01NOSUCHTASK");
            db.store.add_comment(&second.id, None, &gone).unwrap();
        });
        window
            .update(cx, |_, window, cx| {
                view.update(cx, |v, cx| v.open_panel(&second.id, window, cx))
            })
            .unwrap()
    });
    cx.update(|cx| {
        let v = view.read(cx);
        let linked = &v.detail.as_ref().unwrap().linked;
        assert_eq!(linked.len(), 1);
        assert_eq!(linked[0].id, first.id);
    });
    ui(cx, window, |window, cx| {
        assert!(window.try_find(("task-card", 16usize)).is_some());
        window.click(("task-card", 0usize), cx)
    });
    cx.update(|cx| assert_eq!(view.read(cx).panel.as_deref(), Some(first.id.as_str())));
}

#[gpui_kit::test]
fn table_shows_last_comment_and_comment_count(cx: &mut TestAppContext) {
    use malakt_core::view::Sort;
    use malakt_mahoz::state::Column;
    start(cx);
    let (window, view) = open(cx, win(1600., 800.));
    let (quiet, busy) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let s = &mut db.store;
            let quiet = s.add_task_in(None, "なかったただ").unwrap();
            let busy = s.add_task_in(None, "浮いた時ばか").unwrap();
            (quiet, busy)
        })
    });
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    let row_of = |cx: &mut TestAppContext, id: &str| -> usize {
        cx.update(|cx| {
            let v = view.read(cx);
            v.visible.iter().position(|&i| v.tasks[i].id == id).unwrap()
        })
    };
    ui(cx, window, |window, _| {
        assert!(window
            .try_find(("col-head", Column::Comments as usize))
            .is_some());
        assert!(window
            .try_find(("col-head", Column::LastComment as usize))
            .is_none());
        assert!(window.try_find(("comment-count", 0usize)).is_none());
    });

    let comment = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store
                .add_comment(&busy.id, None, "マイクは 2 本\n憶している")
                .unwrap();
            let c = db
                .store
                .add_comment(&busy.id, None, "れてぷうわりと浮")
                .unwrap();
            cx.notify();
            c
        })
    });
    cx.run_until_parked();
    let ix = row_of(cx, &busy.id);
    cx.update(|cx| {
        let v = view.read(cx);
        let task = v.tasks.iter().find(|t| t.id == busy.id).unwrap();
        assert_eq!(task.comments.count, 2);
        assert_eq!(
            task.comments.last.as_ref().unwrap().body,
            "れてぷうわりと浮"
        );
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find(("comment-count", ix)).is_some());
        assert!(window.try_find(("comment-count", 1 - ix)).is_none());
    });

    cx.update(|cx| view.update(cx, |v, cx| v.toggle_column(Column::LastComment, cx)));
    ui(cx, window, |window, _| {
        assert!(window
            .try_find(("col-head", Column::LastComment as usize))
            .is_some());
        assert!(window.try_find(("last-comment", ix)).is_some());
        assert!(window.try_find(("last-comment", 1 - ix)).is_none());
    });

    let order = |cx: &mut TestAppContext| -> Vec<String> {
        cx.update(|cx| {
            let v = view.read(cx);
            v.visible.iter().map(|&i| v.tasks[i].id.clone()).collect()
        })
    };
    let head = |column: Column| ("col-menu", column as usize);
    ui(cx, window, |window, cx| {
        window.click(head(Column::Comments), cx)
    });
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!((v.query.sort, v.query.descending), (Sort::Comments, true));
        assert_eq!(v.column_sorted(Some(Column::Comments)), Some(false));
    });
    assert_eq!(order(cx), [quiet.id.clone(), busy.id.clone()]);
    ui(cx, window, |window, cx| {
        window.click(head(Column::Comments), cx)
    });
    assert_eq!(order(cx), [busy.id.clone(), quiet.id.clone()]);
    ui(cx, window, |window, cx| {
        window.click(head(Column::LastComment), cx)
    });
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(
            (v.query.sort, v.query.descending),
            (Sort::LastComment, true)
        );
    });
    ui(cx, window, |window, cx| {
        window.click(head(Column::LastComment), cx)
    });
    assert_eq!(order(cx), [busy.id.clone(), quiet.id.clone()]);

    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store.delete_comment(&comment.id).unwrap();
            cx.notify();
        })
    });
    cx.run_until_parked();
    cx.update(|cx| {
        let v = view.read(cx);
        let task = v.tasks.iter().find(|t| t.id == busy.id).unwrap();
        assert_eq!(task.comments.count, 1);
        assert_eq!(
            task.comments.last.as_ref().unwrap().body,
            "マイクは 2 本\n憶している"
        );
    });

    let newest = cx.update(|cx| {
        let v = view.read(cx);
        let task = v.tasks.iter().find(|t| t.id == busy.id).unwrap();
        task.comments.last.as_ref().unwrap().id.clone()
    });
    for cell in ["last-comment", "comment-count"] {
        let ix = row_of(cx, &busy.id);
        ui(cx, window, |window, cx| window.click((cell, ix), cx));
        cx.update(|cx| {
            let v = view.read(cx);
            assert_eq!(v.panel.as_deref(), Some(busy.id.as_str()), "{cell}");
            assert_eq!(
                v.comment_focus.as_ref().map(|f| f.id.as_str()),
                Some(newest.as_str()),
                "{cell}"
            );
        });
        cx.update(|cx| view.update(cx, |v, cx| v.close_panel(cx)));
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn task_rows_are_dragged_to_reorder_and_to_another_workspace(cx: &mut TestAppContext) {
    use gpui_kit::VisualTestContext;
    start(cx);
    let (window, view) = open(cx, win(1600., 1000.));
    let (ws, _ids) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let s = &mut db.store;
            let ws = s.create_workspace(None, "のは時").unwrap();
            let ids: Vec<_> = ["なかったただ", "浮いた時ばか", "ろしいとも思"]
                .iter()
                .map(|title| s.add_task_in(None, title).unwrap().id)
                .collect();
            (ws, ids)
        })
    });
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.reload(cx);
            v.go(Nav::All, cx)
        })
    });
    let order = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let v = view.read(cx);
            v.visible
                .iter()
                .map(|&i| v.tasks[i].id.clone())
                .collect::<Vec<_>>()
        })
    };
    let center = |cx: &mut TestAppContext, id: gpui_kit::ElementId| {
        let mut at = Point::default();
        ui(cx, window, |window, _| {
            at = window.find(id).bounds().center()
        });
        at
    };
    let drag = |cx: &mut TestAppContext, from: Point<Pixels>, to: Point<Pixels>, drop: bool| {
        let mut v = VisualTestContext::from_window(window, cx);
        v.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        for step in 1..=4 {
            let t = step as f32 / 4.;
            let at = Point::new(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t);
            v.simulate_mouse_move(at, MouseButton::Left, Modifiers::default());
            v.update(|window, cx| window.render_frame(cx));
        }
        if drop {
            v.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
        }
        v.run_until_parked();
    };
    let before = order(cx);
    assert_eq!(before.len(), 3);

    let first = center(cx, ("title", 0usize).into());
    drag(cx, first, Point::new(first.x + px(3.), first.y), true);
    assert_eq!(order(cx), before);

    cx.update(|cx| view.update(cx, |v, cx| v.close_panel(cx)));
    let (first, third) = (
        center(cx, ("title", 0usize).into()),
        center(cx, ("title", 2usize).into()),
    );
    drag(cx, first, third, false);
    cx.update(|cx| {
        let d = view.read(cx).task_drag.clone().unwrap();
        assert!(d.moved);
        assert_eq!(
            d.over.map(|(t, _)| t),
            Some(malakt_mahoz::state::DropTarget::Row(2))
        );
    });
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_up(third, MouseButton::Left, Modifiers::default());
    v.run_until_parked();
    assert_eq!(
        order(cx),
        [before[1].clone(), before[2].clone(), before[0].clone()]
    );
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.query.sort, malakt_core::view::Sort::Manual);
        assert!(v.task_drag.is_none());
        assert!(v.panel.is_none());
    });

    let from = center(cx, ("title", 0usize).into());
    let to = center(cx, ("ws", 0usize).into());
    drag(cx, from, to, true);
    let moved = store(cx, |s| s.task(&before[1]).unwrap());
    assert_eq!(moved.workspace_id.as_deref(), Some(ws.id.as_str()));
    cx.update(|cx| assert!(view.read(cx).notice.is_some()));
    let ix = order(cx).iter().position(|id| *id == before[1]).unwrap();
    let from = center(cx, ("title", ix).into());
    let to = center(cx, "nav-unfiled".into());
    drag(cx, from, to, true);
    let back = store(cx, |s| s.task(&before[1]).unwrap());
    assert_eq!(back.workspace_id, None);
}

#[gpui_kit::test]
fn the_last_screen_comes_back_after_a_restart(cx: &mut TestAppContext) {
    use malakt_mahoz::session;
    start(cx);
    let (ws, sub, task) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let s = &mut db.store;
            let ws = s.create_workspace(None, "のは時").unwrap();
            let sub = s.create_workspace(Some(&ws.id), "会場").unwrap();
            let task = s.add_task_in(Some(&ws.id), "浮いた時ばか").unwrap();
            (ws, sub, task)
        })
    });
    let (window, view) = open(cx, win(1600., 1000.));
    cx.update(|cx| {
        window
            .update(cx, |_, window, cx| {
                view.update(cx, |v, cx| {
                    v.track_session(window, cx);
                    v.reload(cx);
                    v.go(Nav::Workspace(ws.id.clone()), cx);
                    v.query.tab = Tab::Open;
                    v.query.q = "はま".into();
                    v.query.status = Some(Status::NeedsAction);
                    v.query.sort = malakt_core::view::Sort::Title;
                    v.query.descending = true;
                    v.toggle_collapsed(&ws.id, cx);
                    v.sidebar_hidden = true;
                    v.reload(cx);
                    v.open_panel(&task.id, window, cx);
                    cx.notify();
                })
            })
            .unwrap()
    });
    cx.run_until_parked();
    let before = cx.update(|cx| view.read(cx).session_state(cx));
    assert_eq!(before.nav, format!("ws:{}", ws.id));
    assert_eq!(before.panel.as_deref(), Some(task.id.as_str()));
    assert!(before.bounds.is_some());

    let saved = cx.update(|cx| session::saved(cx));
    assert_eq!(saved, std::slice::from_ref(&before));

    let (window, again) = open(cx, win(1600., 1000.));
    cx.update(|cx| {
        window
            .update(cx, |_, window, cx| {
                again.update(cx, |v, cx| v.restore_session(&saved[0], window, cx))
            })
            .unwrap()
    });
    cx.update(|cx| {
        let v = again.read(cx);
        assert_eq!(v.nav, Nav::Workspace(ws.id.clone()));
        assert_eq!(v.query.q, "はま");
        assert_eq!(v.query.status, Some(Status::NeedsAction));
        assert!(v.query.descending && v.sidebar_hidden);
        assert!(v.collapsed.contains(&ws.id));
        assert_eq!(v.panel.as_deref(), Some(task.id.as_str()));
        assert_eq!(v.inputs.search.read(cx).value().as_ref(), "はま");
        let mut state = v.session_state(cx);
        state.bounds = before.bounds;
        state.maximized = before.maximized;
        assert_eq!(state, before);
    });

    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store.delete_task(&task.id).unwrap();
            db.store.delete_workspace(&sub.id).unwrap();
            db.store.delete_workspace(&ws.id).unwrap();
        });
        window
            .update(cx, |_, window, cx| {
                again.update(cx, |v, cx| {
                    v.reload(cx);
                    v.restore_session(&saved[0], window, cx)
                })
            })
            .unwrap()
    });
    cx.update(|cx| {
        let v = again.read(cx);
        assert_eq!(v.nav, Nav::Home);
        assert_eq!(v.panel, None);
    });

    let mut off = before.clone();
    off.bounds = Some([-90000., -90000., 800., 600.]);
    cx.update(|cx| {
        assert!(off.window_bounds(cx).is_none());
        db::shared(cx).update(cx, |db, _| {
            db.store
                .set_setting("session.windows", Some("{broken"))
                .unwrap()
        });
        assert!(session::stored(cx).is_empty());
    });
}

#[gpui_kit::test]
fn pane_presets_are_saved_applied_and_deleted(cx: &mut TestAppContext) {
    use malakt_core::panes::{Action, Dir};
    start(cx);
    let (window, view) = open(cx, win(1600., 1000.));
    let act = |cx: &mut TestAppContext, action: Action| {
        cx.update(|cx| {
            window
                .update(cx, |_, window, cx| {
                    view.update(cx, |v, cx| v.pane_action(action, window, cx))
                })
                .unwrap()
        });
        ui(cx, window, |_, _| {});
    };
    act(cx, Action::Split(Dir::Right));
    act(cx, Action::Split(Dir::Down));
    ui(cx, window, |window, cx| window.press("escape", cx));
    assert!(cx.update(|cx| view.read(cx).pane_pick.is_none()));
    let saved = cx.update(|cx| view.read(cx).layout.encode());
    act(cx, Action::Presets);
    ui(cx, window, |window, cx| {
        window.click("pane-preset-save", cx)
    });
    assert_eq!(
        cx.update(|cx| view.read(cx).pane_preset_naming.clone()),
        Some("配置 1".to_string()),
        "であるしかしその当時は何という"
    );
    ui(cx, window, |window, cx| window.input("作業と確認", cx));
    ui(cx, window, |window, cx| window.press("enter", cx));
    cx.update(|cx| {
        let v = view.read(cx);
        assert!(v.pane_preset_naming.is_none());
        assert_eq!(
            v.pane_presets,
            vec![("作業と確認".to_string(), saved.clone())]
        );
    });
    ui(cx, window, |window, cx| {
        window.click("pane-preset-save", cx)
    });
    ui(cx, window, |window, cx| window.press("escape", cx));
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(
            v.pane_presets,
            vec![("作業と確認".to_string(), saved.clone())]
        );
        assert_eq!(
            v.pane_overlay,
            Some(malakt_mahoz::panes::PaneOverlay::Presets),
            "Esc とそれは書生という人間"
        );
        assert!(v.pane_preset_naming.is_none());
    });
    ui(cx, window, |window, cx| window.press("escape", cx));
    assert_eq!(cx.update(|cx| view.read(cx).pane_overlay), None);
    act(cx, Action::Presets);

    ui(cx, window, |window, cx| {
        window.click(("pane-preset-rename", 0usize), cx)
    });
    ui(cx, window, |window, cx| window.input("1 画面", cx));
    ui(cx, window, |window, cx| window.press("enter", cx));
    let error = cx.update(|cx| view.read(cx).error.clone()).unwrap();
    assert!(
        error.contains("「1 画面」という配置はもうあります"),
        "{error}"
    );
    ui(cx, window, |window, cx| {
        window.click(("pane-preset-rename", 0usize), cx)
    });
    ui(cx, window, |window, cx| window.input("感じ", cx));
    ui(cx, window, |window, cx| window.press("enter", cx));
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).pane_presets,
            vec![("感じ".to_string(), saved.clone())]
        )
    });

    let other = "v1|0:1".to_string();
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let json = serde_json::to_string(&vec![
                ("感じ".to_string(), saved.clone()),
                ("AI ャーニャ".to_string(), other.clone()),
            ])
            .unwrap();
            db.store.set_setting("panes.presets", Some(&json)).unwrap();
        })
    });
    ui(cx, window, |window, cx| {
        window.click(("pane-preset-rename", 0usize), cx)
    });
    ui(cx, window, |window, cx| window.input("憶している", cx));
    ui(cx, window, |window, cx| window.press("enter", cx));
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).pane_presets,
            vec![
                ("憶している".to_string(), saved.clone()),
                ("AI ャーニャ".to_string(), other.clone()),
            ]
        )
    });
    ui(cx, window, |window, cx| {
        window.click(("pane-preset-delete", 1usize), cx)
    });

    ui(cx, window, |window, cx| {
        window.click(("pane-preset", 0usize), cx)
    });
    cx.update(|cx| assert_eq!(view.read(cx).layout.panes().len(), 1));
    act(cx, Action::Presets);
    ui(cx, window, |window, cx| {
        window.click(("pane-preset-own", 0usize), cx)
    });
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.layout.panes().len(), 3);
        assert_eq!(v.layout.encode().split('@').next(), saved.split('@').next());
    });

    let (window, view) = open(cx, win(1600., 1000.));
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).pane_presets,
            vec![("憶している".to_string(), saved.clone())]
        )
    });
    cx.update(|cx| {
        window
            .update(cx, |_, window, cx| {
                view.update(cx, |v, cx| v.pane_action(Action::Presets, window, cx))
            })
            .unwrap()
    });
    ui(cx, window, |window, cx| {
        window.click(("pane-preset-delete", 0usize), cx)
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find(("pane-preset-own", 0usize)).is_none());
    });
    cx.update(|cx| assert!(view.read(cx).pane_presets.is_empty()));
}

#[gpui_kit::test]
fn panes_split_move_resize_close_and_come_back(cx: &mut TestAppContext) {
    use gpui_kit::Keystroke;
    use malakt_core::panes::{Action, Dir};
    use malakt_mahoz::panes::PaneOverlay;
    start(cx);
    let ws = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let ws = db.store.create_workspace(None, "のは時").unwrap();
            db.store.add_task_in(Some(&ws.id), "浮いた時ばか").unwrap();
            ws
        })
    });
    let (window, view) = open(cx, win(1600., 1000.));
    let keys = |cx: &mut TestAppContext, strokes: &[&'static str]| {
        for stroke in strokes {
            let stroke = Keystroke::parse(stroke).unwrap();
            cx.update(|cx| {
                window
                    .update(cx, |_, window, cx| {
                        view.update(cx, |v, cx| {
                            if !v.pane_resize {
                                v.pane_prefix = true;
                            }
                            assert!(v.pane_key(&stroke, window, cx));
                        })
                    })
                    .unwrap()
            });
        }
        ui(cx, window, |_, _| {});
    };
    let panes = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).layout.panes());
    let focus = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).layout.focus());
    cx.update(|cx| view.update(cx, |v, cx| v.reload(cx)));

    ui(cx, window, |window, _| {
        assert!(window.try_find(("pane", 0usize)).is_none());
    });

    keys(cx, &["v", "-"]);
    assert_eq!((panes(cx), focus(cx)), (vec![0, 1, 2], 2));
    ui(cx, window, |window, _| {
        for id in 0..3usize {
            assert!(window.try_find(("pane", id)).is_some());
        }
        assert!(window.try_find(("pane-border", 1usize)).is_some());
    });

    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(ws.id.clone()), cx)));
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.nav, Nav::Home);
        assert_eq!(v.shown_nav(cx), Nav::Workspace(ws.id.clone()));
        assert_eq!(v.children[&2].read(cx).nav, Nav::Workspace(ws.id.clone()));
        assert_eq!(v.children[&2].read(cx).visible.len(), 1);
        assert_eq!(v.children[&1].read(cx).nav, Nav::Home);
    });

    keys(cx, &["k"]);
    assert_eq!(focus(cx), 1);
    keys(cx, &["left"]);
    assert_eq!(focus(cx), 0);
    keys(cx, &["tab"]);
    assert_eq!(focus(cx), 1);
    keys(cx, &["shift-tab"]);
    assert_eq!(focus(cx), 0);
    ui(cx, window, |window, cx| {
        window.click(("pane-bar", 2usize), cx)
    });
    assert_eq!(focus(cx), 2);

    keys(cx, &["shift-k"]);
    assert_eq!((panes(cx), focus(cx)), (vec![0, 2, 1], 2));

    keys(cx, &["z"]);
    cx.update(|cx| assert!(view.read(cx).layout.zoomed()));
    ui(cx, window, |window, _| {
        assert!(window.try_find(("pane", 0usize)).is_none())
    });
    cx.update(|cx| view.update(cx, |v, cx| v.dismiss(cx)));
    cx.update(|cx| assert!(!view.read(cx).layout.zoomed()));

    let width = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let v = view.read(cx);
            v.layout
                .rects()
                .iter()
                .find(|(id, _)| *id == 2)
                .unwrap()
                .1
                .w
        })
    };
    let before = width(cx);
    keys(cx, &["r", "l", "l"]);
    cx.update(|cx| assert!(view.read(cx).pane_resize));
    assert!(width(cx) > before);
    cx.update(|cx| view.update(cx, |v, cx| v.dismiss(cx)));
    cx.update(|cx| assert!(!view.read(cx).pane_resize));

    keys(cx, &["shift-/"]);
    cx.update(|cx| assert_eq!(view.read(cx).pane_overlay, Some(PaneOverlay::Help)));
    cx.update(|cx| view.update(cx, |v, cx| v.dismiss(cx)));
    keys(cx, &["b"]);
    cx.update(|cx| assert_eq!(view.read(cx).pane_overlay, Some(PaneOverlay::Presets)));
    cx.update(|cx| view.update(cx, |v, cx| v.dismiss(cx)));
    cx.update(|cx| assert_eq!(view.read(cx).pane_overlay, None));

    keys(cx, &["d"]);
    assert_eq!(panes(cx).len(), 4);
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.children[&3].read(cx).nav, Nav::Workspace(ws.id.clone()));
    });

    let saved = cx.update(|cx| view.read(cx).session_state(cx));
    assert!(saved.layout.is_some());
    assert_eq!(saved.panes.len(), 3);
    let (other_window, other) = open(cx, win(1600., 1000.));
    cx.update(|cx| {
        other_window
            .update(cx, |_, window, cx| {
                other.update(cx, |v, cx| v.restore_session(&saved, window, cx))
            })
            .unwrap()
    });
    cx.update(|cx| {
        let v = other.read(cx);
        assert_eq!(v.layout.encode(), view.read(cx).layout.encode());
        assert_eq!(v.children[&2].read(cx).nav, Nav::Workspace(ws.id.clone()));
        assert_eq!(v.session_state(cx).panes, saved.panes);
    });
    let mut broken = saved.clone();
    broken.panes.pop();
    cx.update(|cx| {
        other_window
            .update(cx, |_, window, cx| {
                other.update(cx, |v, cx| {
                    v.apply_pane_layout("0@0", window, cx);
                    v.restore_session(&broken, window, cx);
                    assert_eq!(v.layout.panes(), [0]);
                })
            })
            .unwrap()
    });

    keys(cx, &["x"]);
    assert_eq!(panes(cx).len(), 3);
    cx.update(|cx| {
        window
            .update(cx, |_, window, cx| {
                view.update(cx, |v, cx| {
                    v.focus_pane(0, cx);
                    v.pane_action(Action::Close, window, cx);
                })
            })
            .unwrap()
    });
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.layout.panes(), [2, 1]);
        assert_eq!(v.primary, 2);
        assert_eq!(v.nav, Nav::Workspace(ws.id.clone()));
        assert_eq!(v.children.len(), 1);
    });
    cx.update(|cx| {
        window
            .update(cx, |_, window, cx| {
                view.update(cx, |v, cx| {
                    v.apply_pane_layout(malakt_core::panes::PRESETS[4].1, window, cx);
                    assert_eq!(v.layout.panes().len(), 4);
                    assert_eq!(v.nav, Nav::Workspace(ws.id.clone()));
                    v.apply_pane_layout("0@0", window, cx);
                    assert_eq!(v.layout.panes(), [0]);
                    assert!(v.children.is_empty());
                    v.pane_action(Action::Close, window, cx);
                    assert_eq!(v.layout.panes(), [0]);
                    v.pane_action(Action::Split(Dir::Down), window, cx);
                    assert_eq!(v.layout.panes().len(), 2);
                })
            })
            .unwrap()
    });
    ui(cx, window, |_, _| {});
}

#[gpui_kit::test]
fn pane_content_stays_in_card_and_title_menu_switches(cx: &mut TestAppContext) {
    use malakt_core::panes::{Action, Dir};
    start(cx);
    cx.update(|cx| malakt_mahoz::theme::set_floating(true, cx).unwrap());
    let (window, view) = open(cx, win(1600., 1000.));
    cx.update(|cx| view.update(cx, |v, cx| v.reload(cx)));
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.pane_action(Action::Split(Dir::Down), window, cx)
        })
    });
    ui(cx, window, |_, _| {});
    ui(cx, window, |window, _| {
        let page = window.find("page").bounds();
        let top = window.find(("pane", 0usize)).bounds();
        let below = window.find(("pane", 1usize)).bounds();
        assert!(page.bottom() < top.bottom() - px(4.), "{page:?} {top:?}");
        assert!(page.bottom() < below.top(), "{page:?} {below:?}");
    });

    ui(cx, window, |window, cx| {
        window.click(("pane-title", 0usize), cx)
    });
    for key in ["down", "down", "enter"] {
        ui(cx, window, |window, cx| window.press(key, cx));
    }
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.nav, Nav::All);
        assert_eq!(v.layout.focus(), 0);
        assert_eq!(v.shown_nav(cx), Nav::All);
    });
}

#[gpui_kit::test]
fn the_pane_picker_stays_inside_the_floating_card_and_opens_from_the_window_menu(
    cx: &mut TestAppContext,
) {
    use gpui_kit::{Modifiers, MouseButton};
    use malakt_core::panes::{Action, Dir};
    start(cx);
    cx.update(|cx| malakt_mahoz::theme::set_floating(true, cx).unwrap());
    let (window, view) = open(cx, win(1600., 1000.));
    cx.update(|cx| view.update(cx, |v, cx| v.reload(cx)));
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.pane_action(Action::Split(Dir::Right), window, cx)
        })
    });
    ui(cx, window, |_, _| {});
    let added = cx.update(|cx| view.read(cx).layout.focus());
    let gap = px(8.);
    ui(cx, window, |window, _| {
        let pick = window.find("pane-pick").bounds();
        let pane = window.find(("pane", added as usize)).bounds();
        assert!(pick.left() >= pane.left(), "{pick:?} {pane:?}");
        assert!(pick.top() >= pane.top(), "{pick:?} {pane:?}");
        assert!(pick.right() <= pane.right() - gap, "{pick:?} {pane:?}");
        assert!(pick.bottom() <= pane.bottom() - gap, "{pick:?} {pane:?}");
    });
    ui(cx, window, |window, cx| window.press("escape", cx));
    ui(cx, window, |window, _| {
        assert!(window.try_find("pane-pick").is_none());
    });

    let open_menu = |cx: &mut TestAppContext| {
        let mut at = None;
        ui(cx, window, |window, _| {
            at = Some(
                window.find("open-settings").bounds().center() - gpui_kit::point(px(400.), px(0.)),
            );
        });
        let mut v = gpui_kit::VisualTestContext::from_window(window, cx);
        v.simulate_mouse_down(at.unwrap(), MouseButton::Right, Modifiers::default());
        v.simulate_mouse_up(at.unwrap(), MouseButton::Right, Modifiers::default());
        v.run_until_parked();
    };
    open_menu(cx);
    pick(cx, window, "中身を変える…");
    ui(cx, window, |_, _| {});
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.pane_pick.as_ref().map(|(at, _)| *at), Some(added));
    });
    ui(cx, window, |window, _| {
        assert!(window.find("pane-pick").visible())
    });
    for key in ["right", "enter"] {
        ui(cx, window, |window, cx| window.press(key, cx));
    }
    cx.update(|cx| {
        let v = view.read(cx);
        assert!(v.pane_pick.is_none());
        assert_eq!(v.children[&added].read(cx).nav, Nav::All);
    });

    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.close_pane(added, window, cx))
    });
    ui(cx, window, |_, _| {});
    assert_eq!(cx.update(|cx| view.read(cx).layout.panes().len()), 1);
    open_menu(cx);
    pick(cx, window, "中身を変える…");
    ui(cx, window, |_, _| {});
    let own = cx.update(|cx| view.read(cx).primary);
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.pane_pick.as_ref().map(|(at, _)| *at), Some(own));
    });
    ui(cx, window, |window, _| {
        let pick = window.find("pane-pick").bounds();
        let size = window.viewport_size();
        assert!(pick.right() <= size.width - gap, "{pick:?} {size:?}");
        assert!(pick.bottom() <= size.height - gap, "{pick:?} {size:?}");
    });
    for key in ["right", "enter"] {
        ui(cx, window, |window, cx| window.press(key, cx));
    }
    cx.update(|cx| {
        let v = view.read(cx);
        assert!(v.pane_pick.is_none());
        assert_eq!(v.nav, Nav::All);
    });
}

#[gpui_kit::test]
fn a_pane_popped_out_while_choosing_opens_still_choosing(cx: &mut TestAppContext) {
    use malakt_core::panes::{Action, Dir};
    start(cx);
    let (window, view) = open(cx, win(1600., 1000.));
    cx.update(|cx| view.update(cx, |v, cx| v.reload(cx)));
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.pane_action(Action::Split(Dir::Right), window, cx)
        })
    });
    ui(cx, window, |_, _| {});
    let before = cx.update(|cx| cx.windows().len());
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.pane_action(Action::PopOut, window, cx))
    });
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows().len()), before + 1);
    assert_eq!(cx.update(|cx| view.read(cx).layout.panes().len()), 1);
    let (moved, opened) = cx.update(|cx| {
        cx.windows()
            .into_iter()
            .filter_map(|w| {
                let root = w.downcast::<gpui_kit::base::Root>()?;
                let main: Entity<MainView> = root.read(cx).ok()?.view().clone().downcast().ok()?;
                Some((w, main))
            })
            .next_back()
            .unwrap()
    });
    ui(cx, moved, |_, _| {});
    cx.update(|cx| {
        let m = opened.read(cx);
        assert_eq!(m.pane_pick.as_ref().map(|(at, _)| *at), Some(m.primary));
        assert_eq!(m.nav, Nav::Home);
    });
    ui(cx, moved, |window, _| {
        assert!(window.find("pane-pick").visible())
    });
    for key in ["right", "enter"] {
        ui(cx, moved, |window, cx| window.press(key, cx));
    }
    cx.update(|cx| {
        let m = opened.read(cx);
        assert!(m.pane_pick.is_none());
        assert_eq!(m.nav, Nav::All);
        assert!(!m.session_state(cx).picking);
    });

    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.pane_action(Action::Split(Dir::Right), window, cx)
        })
    });
    ui(cx, window, |window, cx| window.press("escape", cx));
    let kept = cx.update(|cx| view.read(cx).layout.focus());
    let state = cx.update(|cx| view.read(cx).children[&kept].read(cx).own_state(cx));
    assert!(!state.picking);
    let tab = cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| {
            let at = window.viewport_size();
            let state = malakt_mahoz::session::WindowState {
                picking: true,
                ..state.clone()
            };
            v.adopt_tab(
                &state,
                gpui_kit::point(at.width / 2., at.height / 2.),
                window,
                cx,
            )
        })
    });
    let tab = tab.unwrap();
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).pane_pick.as_ref().map(|(at, _)| *at),
            Some(tab)
        );
    });
}

fn reminders(
    cx: &mut TestAppContext,
    refuse: Option<&'static str>,
) -> std::sync::Arc<std::sync::Mutex<malakt_core::remind::Memory>> {
    use malakt_mahoz::reminders::{Reminders, Target};
    let os = std::sync::Arc::new(std::sync::Mutex::new(malakt_core::remind::Memory::default()));
    let inside = os.clone();
    cx.update(|cx| {
        cx.set_global(Reminders {
            target: Some(Target::Reminders),
            run: std::sync::Arc::new(move |snapshot, links| match refuse {
                Some(reason) => Err(reason.into()),
                None => Ok(malakt_core::remind::sync(
                    &mut *inside.lock().unwrap(),
                    &snapshot,
                    &links,
                )),
            }),
        })
    });
    os
}

fn start_reminders_sync(cx: &mut TestAppContext, window: AnyWindowHandle, view: &Entity<MainView>) {
    pick_sync_provider(cx, window, view, "caldav-pick-reminders");
    ui(cx, window, |window, _| {
        assert!(window.try_find("caldav-pick-other").is_none());
        assert!(window.find("reminders-account").visible());
    });
    wait_sub_closed(cx, window);
    ui(cx, window, |window, cx| window.click("dialog-close", cx));
}

fn stop_reminders_sync(cx: &mut TestAppContext, window: AnyWindowHandle, view: &Entity<MainView>) {
    ui(cx, window, |window, cx| window.click("open-settings", cx));
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.show_appearance_section(malakt_mahoz::state::CustomizeSection::Sync, window, cx)
        })
    });
    ui(cx, window, |window, cx| {
        window.click("reminders-remove", cx)
    });
    ui(cx, window, |window, cx| {
        window.click("account-remove-yes", cx)
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find("reminders-account").is_none())
    });
    ui(cx, window, |window, cx| window.click("caldav-add", cx));
    ui(cx, window, |window, _| {
        assert!(window.find("caldav-pick-reminders").visible());
    });
    ui(cx, window, |window, cx| window.press("escape", cx));
    wait_sub_closed(cx, window);
    ui(cx, window, |window, cx| window.click("dialog-close", cx));
}

fn press_in_settings(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    view: &Entity<MainView>,
    section: malakt_mahoz::state::CustomizeSection,
    id: &'static str,
) {
    ui(cx, window, |window, cx| window.click("open-settings", cx));
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.show_appearance_section(section, window, cx))
    });
    ui(cx, window, |window, cx| window.click(id, cx));
    ui(cx, window, |window, cx| window.click("dialog-close", cx));
}

#[gpui_kit::test]
fn reminders_follow_tasks_once_chosen(cx: &mut TestAppContext) {
    start(cx);
    let os = reminders(cx, None);
    let (desk, milk) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let event = db.store.create_workspace(None, "族であったそ").unwrap();
            let venue = db.store.create_workspace(Some(&event.id), "会場").unwrap();
            let draft = |title: &str, due: &str| malakt_core::TaskDraft {
                title: title.into(),
                due: Some(due.into()),
                ..Default::default()
            };
            let desk = db
                .store
                .create_task(Some(&venue.id), &draft("いうものを", "2099-12-20 18:30"))
                .unwrap();
            let milk = db
                .store
                .create_task(None, &draft("たそうだこ", "2099-12-01"))
                .unwrap();
            (desk, milk)
        })
    });
    let (window, view) = open(cx, wide());
    cx.run_until_parked();
    assert!(os.lock().unwrap().items.is_empty());

    start_reminders_sync(cx, window, &view);
    cx.run_until_parked();
    {
        let os = os.lock().unwrap();
        assert_eq!(os.titles_in("族であったそ / 会場"), ["いうものを"]);
        assert_eq!(os.titles_in("Malakt Mahoz"), ["たそうだこ"]);
        assert_eq!(
            os.find("いうものを").unwrap().due_parts(),
            Some((2099, 12, 20, Some((18, 30))))
        );
    }

    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| s.set_task_status(&desk.id, Status::Completed))
        })
    });
    cx.run_until_parked();
    assert!(os.lock().unwrap().find("いうものを").unwrap().done);

    os.lock().unwrap().set_done("たそうだこ", true);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(61));
    cx.run_until_parked();
    assert_eq!(
        store(cx, |s| s.task(&milk.id).unwrap().status),
        Status::Completed
    );

    let writes = os.lock().unwrap().writes;
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(61));
    cx.run_until_parked();
    assert_eq!(os.lock().unwrap().writes, writes);

    stop_reminders_sync(cx, window, &view);
    cx.run_until_parked();
    {
        let os = os.lock().unwrap();
        assert!(os.items.is_empty() && os.lists.is_empty());
    }
    assert_eq!(all_tasks(cx).len(), 2);
    assert!(store(cx, |s| s.reminder_links().unwrap()).is_empty());
    cx.update(|cx| assert!(view.read(cx).error.is_none()));
}

#[gpui_kit::test]
fn reminders_refused_by_the_os_turn_back_off(cx: &mut TestAppContext) {
    start(cx);
    reminders(cx, Some("リマインダーへのアクセスが許可されていません"));
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store
                .create_task(
                    None,
                    &malakt_core::TaskDraft {
                        title: "たそうだこ".into(),
                        ..Default::default()
                    },
                )
                .unwrap();
        })
    });
    let (window, view) = open(cx, wide());
    cx.run_until_parked();
    pick_sync_provider(cx, window, &view, "caldav-pick-reminders");
    cx.run_until_parked();
    assert!(!store(cx, |s| s.reminders_enabled().unwrap()));
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).error.as_deref(),
            Some("リマインダーへのアクセスが許可されていません")
        )
    });
}

#[allow(clippy::type_complexity)]
fn updater(
    cx: &mut TestAppContext,
    check: Result<Option<malakt_mahoz::update::Staged>, malakt_mahoz::update::Error>,
    install: Result<(), &'static str>,
) -> (
    std::sync::Arc<std::sync::Mutex<Vec<Option<String>>>>,
    std::sync::Arc<std::sync::Mutex<Vec<String>>>,
) {
    use malakt_mahoz::update::Updater;
    let checked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let installed = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let (check_log, install_log) = (checked.clone(), installed.clone());
    cx.update(|cx| {
        cx.set_global(Updater {
            available: true,
            check: std::sync::Arc::new(move |skipped| {
                check_log.lock().unwrap().push(skipped);
                check.clone()
            }),
            install: std::sync::Arc::new(move |staged| {
                install_log.lock().unwrap().push(staged.version.clone());
                install.map_err(str::to_owned)
            }),
        });
        malakt_mahoz::update::check_now(cx);
    });
    cx.run_until_parked();
    (checked, installed)
}

fn staged_update(root: &std::path::Path) -> malakt_mahoz::update::Staged {
    let dir = root.join("update");
    std::fs::create_dir_all(dir.join("payload")).unwrap();
    std::fs::write(dir.join("payload/malakt-mahoz"), b"new").unwrap();
    malakt_mahoz::update::Staged {
        version: "0.2.0".into(),
        payload: dir.join("payload/malakt-mahoz"),
        dir,
    }
}

fn has(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str) -> bool {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
    .unwrap()
}

#[gpui_kit::test]
fn a_new_version_is_installed_when_the_app_closes(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    assert!(!has(cx, window, "update-now"));
    cx.update(|cx| assert_eq!(malakt_mahoz::update::menu_label(cx), None));

    let root = tempfile::tempdir().unwrap();
    let (checked, installed) = updater(cx, Ok(Some(staged_update(root.path()))), Ok(()));
    assert_eq!(*checked.lock().unwrap(), [None]);
    assert!(has(cx, window, "update-now"));
    assert!(installed.lock().unwrap().is_empty());
    cx.update(malakt_mahoz::update::check_now);
    cx.run_until_parked();
    assert_eq!(checked.lock().unwrap().len(), 1);

    cx.update(malakt_mahoz::update::install_on_quit);
    assert_eq!(*installed.lock().unwrap(), ["0.2.0"]);
    cx.update(malakt_mahoz::update::install_on_quit);
    assert_eq!(installed.lock().unwrap().len(), 1);
    assert!(!has(cx, window, "update-now"));
    cx.update(|cx| assert!(view.read(cx).error.is_none()));
}

#[gpui_kit::test]
fn auto_update_can_be_turned_off(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    let root = tempfile::tempdir().unwrap();
    let staged = staged_update(root.path());
    let (checked, installed) = updater(cx, Ok(Some(staged.clone())), Ok(()));
    assert!(has(cx, window, "update-now"));

    press_in_settings(
        cx,
        window,
        &view,
        malakt_mahoz::state::CustomizeSection::Update,
        "auto-update-switch",
    );
    assert!(!has(cx, window, "update-now"));
    assert!(!staged.dir.exists());
    cx.update(malakt_mahoz::update::install_on_quit);
    assert!(installed.lock().unwrap().is_empty());
    cx.update(malakt_mahoz::update::check_now);
    cx.run_until_parked();
    assert_eq!(checked.lock().unwrap().len(), 1);

    press_in_settings(
        cx,
        window,
        &view,
        malakt_mahoz::state::CustomizeSection::Update,
        "auto-update-switch",
    );
    cx.run_until_parked();
    assert_eq!(checked.lock().unwrap().len(), 2);
    assert!(has(cx, window, "update-now"));
}

fn launcher(
    cx: &mut TestAppContext,
    write: Result<(), &'static str>,
) -> std::sync::Arc<std::sync::Mutex<bool>> {
    let on = std::sync::Arc::new(std::sync::Mutex::new(false));
    let (read, written) = (on.clone(), on.clone());
    cx.update(|cx| {
        cx.set_global(malakt_mahoz::autostart::Launcher {
            available: true,
            read: std::sync::Arc::new(move || Ok(*read.lock().unwrap())),
            write: std::sync::Arc::new(move |value| {
                write.map_err(str::to_owned)?;
                *written.lock().unwrap() = value;
                Ok(())
            }),
        })
    });
    on
}

#[gpui_kit::test]
fn autostart_is_switched_in_settings(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    let on = launcher(cx, Ok(()));
    let section = malakt_mahoz::state::CustomizeSection::Startup;

    press_in_settings(cx, window, &view, section, "autostart-switch");
    assert!(*on.lock().unwrap());
    cx.update(|cx| {
        assert!(malakt_mahoz::autostart::enabled(cx));
        assert!(view.read(cx).error.is_none());
    });

    press_in_settings(cx, window, &view, section, "autostart-switch");
    assert!(!*on.lock().unwrap());
    cx.update(|cx| assert!(!malakt_mahoz::autostart::enabled(cx)));
}

#[gpui_kit::test]
fn a_failed_autostart_is_shown(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    let on = launcher(cx, Err("スタートアップに登録できませんでした: 拒否"));
    press_in_settings(
        cx,
        window,
        &view,
        malakt_mahoz::state::CustomizeSection::Startup,
        "autostart-switch",
    );
    assert!(!*on.lock().unwrap());
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).error.as_deref(),
            Some("スタートアップに登録できませんでした: 拒否")
        );
    });
}

#[gpui_kit::test]
fn autostart_is_hidden_where_it_cannot_be_registered(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| window.click("open-settings", cx));
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.show_appearance_section(malakt_mahoz::state::CustomizeSection::Startup, window, cx)
        })
    });
    assert!(!has(cx, window, "autostart-switch"));
}

#[gpui_kit::test]
fn a_failed_install_is_shown_on_the_next_launch(cx: &mut TestAppContext) {
    start(cx);
    let root = tempfile::tempdir().unwrap();
    let staged = staged_update(root.path());
    let (checked, installed) = updater(
        cx,
        Ok(Some(staged.clone())),
        Err("v0.2.0 に更新できませんでした。/Applications と浮いた時ばかり"),
    );
    cx.update(malakt_mahoz::update::install_on_quit);
    assert_eq!(*installed.lock().unwrap(), ["0.2.0"]);
    assert!(!staged.dir.exists());

    let (_, view) = open(cx, wide());
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).error.as_deref(),
            Some("v0.2.0 に更新できませんでした。/Applications と浮いた時ばかり")
        )
    });
    let (_, second) = open(cx, wide());
    cx.update(|cx| assert!(second.read(cx).error.is_none()));
    cx.update(malakt_mahoz::update::check_now);
    cx.run_until_parked();
    assert_eq!(*checked.lock().unwrap(), [None, Some("0.2.0".to_owned())]);
}

#[gpui_kit::test]
fn a_bad_download_is_reported_but_being_offline_is_not(cx: &mut TestAppContext) {
    use malakt_mahoz::update::Error;
    start(cx);
    let (window, view) = open(cx, wide());
    updater(cx, Err(Error::Offline("る名前はまだ無".into())), Ok(()));
    cx.update(|cx| assert!(view.read(cx).error.is_none()));
    assert!(!has(cx, window, "update-now"));

    updater(
        cx,
        Err(Error::Failed(
            "v0.2.0 の a.zip が SHA256SUMS と合いません。".into(),
        )),
        Ok(()),
    );
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).error.as_deref(),
            Some("v0.2.0 の a.zip が SHA256SUMS と合いません。")
        )
    });
    assert!(!has(cx, window, "update-now"));
}

#[gpui_kit::test]
fn narrow_widths_keep_the_title_and_never_overlap(cx: &mut TestAppContext) {
    use malakt_mahoz::state::{Column, COLUMN_MAX, TITLE_MIN};
    start(cx);
    let ws = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let s = &mut db.store;
            let ws = s.create_workspace(None, "のは時").unwrap();
            s.create_workspace(Some(&ws.id), "けは").unwrap();
            s.set_workspace_date(&ws.id, Some(&malakt_core::view::today()))
                .unwrap();
            let d = malakt_core::TaskDraft {
                title: "浮いた時ばか".into(),
                due: Some(malakt_core::view::today()),
                ..Default::default()
            };
            s.create_task(Some(&ws.id), &d).unwrap();
            ws
        })
    });
    let scale = malakt_mahoz::UI_SCALE;
    let header = [
        "ws-settings",
        "ws-export",
        "ws-import",
        "ws-delete",
        "new-task-open",
    ];
    let mut width = 380.;
    while width <= 1600. {
        for (ai, widened) in [(false, false), (true, false), (false, true), (true, true)] {
            let (window, view) = open(cx, win(width, 800.));
            cx.update_window(window, |_, window, cx| {
                view.update(cx, |v, cx| {
                    for c in &mut v.columns {
                        c.width = if widened {
                            COLUMN_MAX
                        } else {
                            c.column.default_width()
                        };
                    }
                    v.go(Nav::Workspace(ws.id.clone()), cx);
                    if ai {
                        v.toggle_ai(window, cx);
                    }
                })
            })
            .unwrap();
            let case = format!("憲 {width}、AI bot {ai}、考もなかっ {widened}");
            ui(cx, window, |window, _| {
                let mut right = px(0.);
                for id in header {
                    let button = window.find(id).bounds();
                    assert!(button.left() >= px(0.), "{case}: {id} もなかったから");
                    if button.left() >= right {
                        right = button.right();
                    } else {
                        assert!(
                            button.left() < px(200.) || button.left() >= right,
                            "{case}: {id} 彼の掌に"
                        );
                        right = button.right();
                    }
                }
                let chat = window.try_find("ai-resize").map(|e| e.bounds().left());
                if chat.is_some_and(|left| left < px(200.)) {
                    return;
                }
                let folder = window
                    .try_find(("folder", 0usize))
                    .unwrap_or_else(|| panic!("{case}: で聞くとそれは書生という人間中で一番獰"))
                    .bounds();
                let title = window
                    .try_find(("title", 0usize))
                    .unwrap_or_else(|| panic!("{case}: である名前はまだ無い"))
                    .bounds();
                assert!(folder.bottom() <= title.top(), "{case}");
                let shown = chat.map_or(title.right(), |left| left.min(title.right()));
                assert!(
                    shown - title.left() >= px(TITLE_MIN * scale * 0.6),
                    "{case}: どこで生れたか {:?}",
                    shown - title.left()
                );
                if let Some(head) = window.try_find(("col-head", Column::Priority as usize)) {
                    let cell = window.find(("prio", 0usize)).bounds();
                    assert_eq!(head.bounds().left(), cell.left(), "{case}");
                }
            });
            cx.update_window(window, |_, window, _| window.remove_window())
                .unwrap();
        }
        width += 20.;
    }

    let (window, view) = open(cx, win(1280., 800.));
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            for c in &mut v.columns {
                c.width = COLUMN_MAX;
            }
            v.go(Nav::Workspace(ws.id.clone()), cx);
        })
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find("col-title").is_some());
        assert!(window
            .try_find(("col-head", Column::Status as usize))
            .is_some());
        assert!(window
            .try_find(("col-head", Column::Updated as usize))
            .is_none());
        assert!(window.try_find("quick-add-submit").is_some());
        let title = window.find(("title", 0usize)).bounds();
        assert!(title.size.width >= px(TITLE_MIN * scale));
    });

    for width in [900., 1150., 1280.] {
        let (window, view) = open(cx, win(width, 800.));
        cx.update_window(window, |_, window, cx| {
            view.update(cx, |v, cx| {
                v.go(Nav::Home, cx);
                v.toggle_ai(window, cx);
            })
        })
        .unwrap();
        ui(cx, window, |window, _| {
            let row = window.find(("due", 0usize)).bounds();
            let chat = window.find("ai-resize").bounds().left();
            assert!(
                chat.min(row.right()) - row.left() >= px(300.),
                "憲 {width}: ホームの行が {:?}",
                chat.min(row.right()) - row.left()
            );
        });
    }
}

#[gpui_kit::test]
fn escape_after_cancelling_a_name_closes_what_is_open(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| v.open_people(window, cx))
    })
    .unwrap();
    ui(cx, window, |window, cx| window.click("person-add", cx));
    ui(cx, window, |window, cx| window.press("enter", cx));
    let row = cx.update(|cx| {
        let people = &view.read(cx).people;
        people
            .iter()
            .position(|p| p.name == malakt_mahoz::state::NEW_PERSON_NAME)
            .unwrap()
    });
    ui(cx, window, |window, cx| window.click(("person", row), cx));
    ui(cx, window, |window, cx| window.input("かったただ", cx));
    ui(cx, window, |window, cx| window.press("escape", cx));
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.person_naming, None);
        assert_eq!(view.modal, Modal::Appearance);
    });
    ui(cx, window, |window, cx| window.press("escape", cx));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));

    ui(cx, window, |window, cx| window.click("add-workspace", cx));
    cx.run_until_parked();
    cx.update(|cx| assert!(view.read(cx).workspace_naming.is_some()));
    ui(cx, window, |window, cx| window.press("escape", cx));
    cx.update(|cx| assert!(view.read(cx).workspace_naming.is_none()));
    cx.update_window(window, |_, window, cx| {
        assert!(view.read(cx).focus.is_focused(window));
    })
    .unwrap();
}

#[gpui_kit::test]
fn assignees_are_registered_from_a_menu(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    let (a, sub, b, g6lrz0o8, id) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            cx.notify();
            let s = &mut db.store;
            let a = s.create_workspace(None, "Lorem").unwrap().id;
            let sub = s.create_workspace(Some(&a), "Ipsum").unwrap().id;
            let b = s.create_workspace(None, "Dolor").unwrap().id;
            let g6lrz0o8 = s.create_local_person("mjqq5dfm", &b).unwrap().id;
            let draft = malakt_core::TaskDraft {
                title: "Lorem ipsum".into(),
                ..Default::default()
            };
            let id = s.create_task(Some(&sub), &draft).unwrap().id;
            (a, sub, b, g6lrz0o8, id)
        })
    });
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.reload(cx);
            v.open_panel(&id, window, cx)
        })
    })
    .unwrap();
    cx.run_until_parked();
    let assignees = |cx: &mut TestAppContext| store(cx, |s| s.task(&id).unwrap()).assignee_ids;
    let person = |cx: &mut TestAppContext, name: &str| {
        store(cx, |s| s.people().unwrap())
            .into_iter()
            .find(|p| p.name == name)
    };
    cx.update(|cx| {
        let view = view.read(cx);
        let here = view.people_in(Some(&sub));
        assert!(here.iter().all(|p| p.id != g6lrz0o8));
        assert!(view.people_in(Some(&b)).iter().any(|p| p.id == g6lrz0o8));
        assert!(view.people_in(None).iter().all(|p| p.id != g6lrz0o8));
    });

    ui(cx, window, |window, cx| window.click("p-assignees", cx));
    ui(cx, window, |window, cx| window.click("p-add-person", cx));
    ui(cx, window, |window, cx| {
        window.press("up", cx);
        window.press("enter", cx);
    });
    cx.run_until_parked();
    let new = person(cx, malakt_mahoz::state::NEW_PERSON_NAME).unwrap();
    assert_eq!(new.workspace_ids, std::slice::from_ref(&a));
    assert_eq!(assignees(cx), std::slice::from_ref(&new.id));
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.modal, Modal::None);
        assert_eq!(view.person_naming.as_ref(), Some(&new.id));
        assert_eq!(
            view.inputs.name.read(cx).value().as_ref(),
            malakt_mahoz::state::NEW_PERSON_NAME
        );
    });
    ui(cx, window, |window, cx| {
        assert!(window.find("person-input").visible());
        window.input("zcqb7stw", cx);
        window.press("enter", cx);
    });
    assert_eq!(person(cx, "zcqb7stw").unwrap().id, new.id);
    assert_eq!(assignees(cx), std::slice::from_ref(&new.id));
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.person_naming, None);
        assert!(view.people_in(Some(&a)).iter().any(|p| p.id == new.id));
        assert!(view.people_in(Some(&sub)).iter().any(|p| p.id == new.id));
        assert!(view.people_in(Some(&b)).iter().all(|p| p.id != new.id));
    });

    ui(cx, window, |window, cx| window.click("p-add-person", cx));
    ui(cx, window, |window, cx| {
        window.press("down", cx);
        window.press("enter", cx);
    });
    cx.run_until_parked();
    let mut both = vec![a.clone(), b.clone()];
    both.sort();
    assert_eq!(person(cx, "mjqq5dfm").unwrap().workspace_ids, both);
    let mut two = vec![new.id.clone(), g6lrz0o8.clone()];
    two.sort();
    assert_eq!(assignees(cx), two);
    cx.update(|cx| {
        assert!(view
            .read(cx)
            .people_in(Some(&sub))
            .iter()
            .any(|p| p.id == g6lrz0o8));
    });

    cx.update(|cx| view.update(cx, |v, cx| v.undo(false, cx)));
    assert_eq!(
        person(cx, "mjqq5dfm").unwrap().workspace_ids,
        std::slice::from_ref(&b)
    );
    assert_eq!(assignees(cx), std::slice::from_ref(&new.id));

    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| v.open_people(window, cx))
    })
    .unwrap();
    let row = cx.update(|cx| {
        let view = view.read(cx);
        view.people.iter().position(|p| p.id == new.id).unwrap()
    });
    ui(cx, window, |window, cx| {
        window.click(("person-scope", row), cx)
    });
    ui(cx, window, |window, cx| {
        window.press("down", cx);
        window.press("enter", cx);
    });
    assert!(person(cx, "zcqb7stw").unwrap().is_global());
    cx.update(|cx| {
        assert!(view
            .read(cx)
            .people_in(Some(&b))
            .iter()
            .any(|p| p.id == new.id));
    });
    let row = cx.update(|cx| {
        let view = view.read(cx);
        view.people.iter().position(|p| p.id == new.id).unwrap()
    });
    ui(cx, window, |window, cx| {
        window.click(("person-scope", row), cx)
    });
    ui(cx, window, |window, cx| {
        window.press("down", cx);
        window.press("down", cx);
        window.press("down", cx);
        window.press("enter", cx);
    });
    assert_eq!(person(cx, "zcqb7stw").unwrap().workspace_ids, [b]);

    ui(cx, window, |window, cx| {
        window.click(("person-scope", row), cx)
    });
    ui(cx, window, |window, cx| {
        window.press("down", cx);
        window.press("down", cx);
        window.press("down", cx);
        window.press("enter", cx);
    });
    assert!(person(cx, "zcqb7stw").unwrap().is_global());
}

#[gpui_kit::test]
fn people_are_added_and_named_in_the_list(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| v.open_people(window, cx))
    })
    .unwrap();
    let names = |cx: &mut TestAppContext| -> Vec<String> {
        store(cx, |s| s.people().unwrap())
            .into_iter()
            .filter(|p| !p.is_self)
            .map(|p| p.name)
            .collect()
    };

    ui(cx, window, |window, cx| window.click("person-add", cx));
    assert_eq!(names(cx), [malakt_mahoz::state::NEW_PERSON_NAME]);
    cx.update(|cx| {
        let view = view.read(cx);
        assert!(view.person_naming.is_some());
        assert_eq!(
            view.inputs.name.read(cx).value().as_ref(),
            malakt_mahoz::state::NEW_PERSON_NAME
        );
    });
    ui(cx, window, |window, cx| {
        assert!(window.find("person-input").visible());
        window.input("zcqb7stw", cx);
        window.press("enter", cx);
    });
    assert_eq!(names(cx), ["zcqb7stw"]);
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.person_naming, None);
        assert_eq!(view.modal, Modal::Appearance);
    });

    let row = cx.update(|cx| {
        let view = view.read(cx);
        view.people
            .iter()
            .position(|p| p.name == "zcqb7stw")
            .unwrap()
    });
    ui(cx, window, |window, cx| window.click(("person", row), cx));
    ui(cx, window, |window, cx| window.input("かったただ", cx));
    ui(cx, window, |window, cx| window.press("escape", cx));
    assert_eq!(names(cx), ["zcqb7stw"]);
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.person_naming, None);
        assert_eq!(view.modal, Modal::Appearance);
    });

    ui(cx, window, |window, cx| window.click(("person", row), cx));
    ui(cx, window, |window, cx| {
        window.input("zcqb7stw n3vypxli", cx)
    });
    ui(cx, window, |window, cx| window.click("person-add", cx));
    cx.run_until_parked();
    let mut all = names(cx);
    all.sort();
    let mut expected =
        ["zcqb7stw n3vypxli", malakt_mahoz::state::NEW_PERSON_NAME].map(String::from);
    expected.sort();
    assert_eq!(all, expected);

    ui(cx, window, |window, cx| {
        window.press("backspace", cx);
        window.press("enter", cx);
    });
    assert_eq!(names(cx).len(), 2);
    assert!(names(cx).contains(&malakt_mahoz::state::NEW_PERSON_NAME.to_owned()));
    ui(cx, window, |window, cx| window.press("escape", cx));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
}

#[gpui_kit::test]
fn standard_keys_work_on_the_list(cx: &mut TestAppContext) {
    start(cx);
    let ws = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let ws = db.store.create_workspace(None, "仕事").unwrap();
            for title in ["一", "二", "三"] {
                let draft = malakt_core::TaskDraft {
                    title: title.into(),
                    ..Default::default()
                };
                db.store.create_task(Some(&ws.id), &draft).unwrap();
            }
            ws.id
        })
    });
    let (window, view) = open(cx, wide());
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(ws.clone()), cx)));
    let key =
        |cx: &mut TestAppContext, key: &str| ui(cx, window, |window, cx| window.press(key, cx));
    let id_at = |cx: &mut TestAppContext, ix: usize| {
        cx.update(|cx| {
            let v = view.read(cx);
            v.tasks[v.visible[ix]].id.clone()
        })
    };
    let (first, second, third) = (id_at(cx, 0), id_at(cx, 1), id_at(cx, 2));
    ui(cx, window, |window, cx| {
        view.read(cx).focus.clone().focus(window, cx)
    });

    key(cx, "f2");
    cx.update(|cx| {
        let naming = view.read(cx).workspace_naming.clone();
        assert_eq!(naming.map(|n| n.id), Some(ws.clone()));
    });
    key(cx, "down");
    key(cx, "delete");
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.cursor, None);
        assert_eq!(v.modal, Modal::None);
    });
    ui(cx, window, |window, cx| {
        window.press("secondary-a", cx);
        window.input("しごと", cx);
        window.press("enter", cx);
    });
    assert_eq!(store(cx, |s| s.workspace(&ws).unwrap()).name, "しごと");

    key(cx, "down");
    cx.update(|cx| assert_eq!(view.read(cx).cursor, Some(first.clone())));
    ui(cx, window, |window, _| {
        assert!(window.try_find(("row-cursor", 0usize)).is_some())
    });
    key(cx, "down");
    cx.update(|cx| assert_eq!(view.read(cx).cursor, Some(second.clone())));
    key(cx, "end");
    cx.update(|cx| assert_eq!(view.read(cx).cursor, Some(third.clone())));
    key(cx, "home");
    cx.update(|cx| assert_eq!(view.read(cx).cursor, Some(first.clone())));

    key(cx, "shift-down");
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).selected_ids(),
            [first.clone(), second.clone()]
        )
    });
    key(cx, "space");
    cx.update(|cx| assert_eq!(view.read(cx).selected_ids(), std::slice::from_ref(&first)));
    key(cx, "secondary-a");
    cx.update(|cx| assert_eq!(view.read(cx).selected_ids().len(), 3));
    key(cx, "escape");
    cx.update(|cx| assert!(view.read(cx).selected.is_empty()));

    key(cx, "secondary-c");
    let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(copied, Some(malakt_core::tasklink::url(&second)));

    key(cx, "enter");
    cx.update(|cx| assert_eq!(view.read(cx).panel, Some(second.clone())));
    key(cx, "escape");
    cx.update(|cx| assert_eq!(view.read(cx).panel, None));

    key(cx, "f2");
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.panel, Some(second.clone()));
        assert_eq!(v.editing, Some(malakt_mahoz::state::Editing::Title));
    });
    ui(cx, window, |window, cx| {
        window.input("二の次", cx);
        window.press("enter", cx);
    });
    assert_eq!(store(cx, |s| s.task(&second).unwrap()).title, "二の次");
    key(cx, "escape");

    key(cx, "secondary-d");
    let tasks = all_tasks(cx);
    assert_eq!(tasks.len(), 4);
    let copy = tasks.iter().find(|t| t.title == "二の次 のコピー").unwrap();
    assert_eq!(copy.workspace_id.as_deref(), Some(ws.as_str()));
    cx.update(|cx| assert_eq!(view.read(cx).cursor, Some(copy.id.clone())));

    key(cx, "delete");
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).modal,
            Modal::DeleteTasks(vec![copy.id.clone()])
        )
    });
    key(cx, "escape");
    assert_eq!(all_tasks(cx).len(), 4);
    key(cx, "delete");
    ui(cx, window, |window, cx| {
        window.click("confirm-delete-tasks", cx)
    });
    assert_eq!(all_tasks(cx).len(), 3);

    key(cx, "home");
    key(cx, "secondary-f");
    ui(cx, window, |window, cx| window.input("三", cx));
    cx.update(|cx| assert_eq!(view.read(cx).visible.len(), 1));
    key(cx, "delete");
    key(cx, "down");
    key(cx, "f2");
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.modal, Modal::None);
        assert_eq!(v.editing, None);
        assert_eq!(v.cursor, Some(first.clone()));
    });

    key(cx, "escape");
    key(cx, "escape");
    cx.update(|cx| assert_eq!(view.read(cx).cursor, None));

    key(cx, "secondary-n");
    ui(cx, window, |window, cx| {
        window.input("四", cx);
        window.press("enter", cx);
    });
    let tasks = all_tasks(cx);
    assert_eq!(tasks.len(), 4);
    assert!(tasks.iter().any(|t| t.title == "四"));
    key(cx, "escape");

    key(cx, "f1");
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).pane_overlay,
            Some(malakt_mahoz::panes::PaneOverlay::Help)
        )
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find("keys-search").is_some())
    });
    key(cx, "f1");
    cx.update(|cx| assert_eq!(view.read(cx).pane_overlay, None));
    key(cx, "secondary-,");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Appearance));
}

fn keys_shown(cx: &mut TestAppContext, view: &Entity<MainView>) -> Vec<&'static str> {
    cx.update(|cx| {
        let help = view.read(cx).keys_help.clone().expect("キー操作の一覧");
        help.read(cx).shown(cx).iter().map(|g| g.title).collect()
    })
}

#[gpui_kit::test]
fn keys_help_opens_with_ctrl_question(cx: &mut TestAppContext) {
    use malakt_core::panes::Keys;
    use malakt_mahoz::panes::PaneOverlay;
    start(cx);
    let (window, view) = open(cx, wide());
    let key =
        |cx: &mut TestAppContext, key: &str| ui(cx, window, |window, cx| window.press(key, cx));
    ui(cx, window, |window, cx| {
        view.read(cx).focus.clone().focus(window, cx)
    });

    key(cx, "secondary-shift-/");
    cx.update(|cx| assert_eq!(view.read(cx).pane_overlay, Some(PaneOverlay::Help)));
    assert_eq!(
        &keys_shown(cx, &view)[..3],
        &[
            "タスクの画面",
            "どのウィンドウでも",
            "ペイン（Ctrl+B のあとに押すキー）"
        ]
    );
    ui(cx, window, |window, cx| window.input("新しいタブ", cx));
    assert_eq!(keys_shown(cx, &view), ["ブラウザのタブ"]);
    key(cx, "down");
    cx.update(|cx| assert_eq!(view.read(cx).cursor, None));
    ui(cx, window, |window, cx| {
        window.press("secondary-a", cx);
        window.input("たばかりで", cx);
    });
    assert!(keys_shown(cx, &view).is_empty());
    ui(cx, window, |window, _| {
        assert!(window.try_find(("keys-group", 0usize)).is_none())
    });

    key(cx, "escape");
    cx.update(|cx| assert_eq!(view.read(cx).pane_overlay, None));
    ui(cx, window, |window, cx| {
        assert!(view.read(cx).focus.is_focused(window))
    });

    key(cx, "secondary-/");
    cx.update(|cx| assert_eq!(view.read(cx).pane_overlay, Some(PaneOverlay::Help)));
    assert_eq!(keys_shown(cx, &view)[0], "タスクの画面");
    key(cx, "secondary-/");
    cx.update(|cx| assert_eq!(view.read(cx).pane_overlay, None));

    key(cx, "secondary-,");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Appearance));
    ui(cx, window, |window, cx| {
        window.click("customize-search", cx);
        window.input("キー操作", cx);
    });
    ui(cx, window, |window, cx| window.click("keys-open", cx));
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.pane_overlay, Some(PaneOverlay::Help));
        assert_eq!(v.modal, Modal::Appearance);
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find("keys-search").is_some())
    });
    key(cx, "escape");
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.pane_overlay, None);
        assert_eq!(v.modal, Modal::Appearance);
    });
    ui(cx, window, |window, cx| {
        window.click(("pane-keys", 1usize), cx)
    });
    cx.update(|cx| assert_eq!(view.read(cx).pane_keys, Keys::Tmux));
    assert_eq!(
        store(cx, |s| s.setting("panes.keys").unwrap()).as_deref(),
        Some("tmux")
    );
}

#[gpui_kit::test]
fn undo_redo_and_paste_work_with_keys(cx: &mut TestAppContext) {
    start(cx);
    let ws = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let ws = db.store.create_workspace(None, "仕事").unwrap();
            for title in ["一", "二"] {
                let draft = malakt_core::TaskDraft {
                    title: title.into(),
                    ..Default::default()
                };
                db.store.create_task(Some(&ws.id), &draft).unwrap();
            }
            ws.id
        })
    });
    let (window, view) = open(cx, wide());
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(ws.clone()), cx)));
    let key =
        |cx: &mut TestAppContext, key: &str| ui(cx, window, |window, cx| window.press(key, cx));
    let titles = |cx: &mut TestAppContext| {
        let mut titles: Vec<String> = all_tasks(cx).into_iter().map(|t| t.title).collect();
        titles.sort();
        titles
    };
    ui(cx, window, |window, cx| {
        view.read(cx).focus.clone().focus(window, cx)
    });
    let first = cx.update(|cx| {
        let v = view.read(cx);
        v.tasks[v.visible[0]].id.clone()
    });

    key(cx, "down");
    key(cx, "f2");
    ui(cx, window, |window, cx| {
        window.input("一二", cx);
        window.press("enter", cx);
    });
    key(cx, "escape");
    assert_eq!(store(cx, |s| s.task(&first).unwrap()).title, "一二");
    key(cx, "secondary-z");
    assert_eq!(store(cx, |s| s.task(&first).unwrap()).title, "一");
    key(cx, "secondary-shift-z");
    assert_eq!(store(cx, |s| s.task(&first).unwrap()).title, "一二");

    key(cx, "delete");
    ui(cx, window, |window, cx| {
        window.click("confirm-delete-tasks", cx)
    });
    assert_eq!(titles(cx), ["二"]);
    key(cx, "secondary-z");
    assert_eq!(titles(cx), ["一二", "二"]);

    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let mut draft = malakt_core::TaskDraft::from(&db.store.task(&first).unwrap());
            draft.priority = 1;
            db.store.update_task(&first, &draft).unwrap();
            cx.notify();
        })
    });
    cx.run_until_parked();
    key(cx, "secondary-z");
    let task = store(cx, |s| s.task(&first).unwrap());
    assert_eq!((task.title.as_str(), task.priority), ("一二", 0));

    cx.update(|cx| {
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
            "猫である\n\nhttps://ij8nrifm.example/a\n".into(),
        ))
    });
    key(cx, "secondary-v");
    assert_eq!(
        titles(cx),
        ["https://ij8nrifm.example/a", "一二", "二", "猫である"]
    );
    assert!(all_tasks(cx)
        .iter()
        .all(|t| t.workspace_id.as_deref() == Some(ws.as_str())));
    key(cx, "secondary-z");
    assert_eq!(titles(cx), ["一二", "二"]);

    key(cx, "home");
    key(cx, "secondary-c");
    key(cx, "secondary-v");
    assert_eq!(titles(cx), ["一二", "一二", "二"]);

    key(cx, "secondary-f");
    ui(cx, window, |window, cx| window.input("一", cx));
    key(cx, "secondary-z");
    assert_eq!(all_tasks(cx).len(), 3);
}

#[gpui_kit::test]
fn sub_workspaces_fold_inside_the_task_list(cx: &mut TestAppContext) {
    use gpui_kit::VisualTestContext;
    use malakt_core::view::ListRow;
    start(cx);
    let (ws, hall, setup, press) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let s = &mut db.store;
            let ws = s.create_workspace(None, "のは時").unwrap();
            let hall = s.create_workspace(Some(&ws.id), "会場").unwrap();
            let setup = s.create_workspace(Some(&hall.id), "けは").unwrap();
            let press = s.create_workspace(Some(&ws.id), "かも").unwrap();
            s.add_task_in(Some(&ws.id), "も思わなかっ").unwrap();
            s.add_task_in(Some(&hall.id), "た所でニャ").unwrap();
            s.add_task_in(Some(&setup.id), "だけは記憶").unwrap();
            (ws, hall, setup, press)
        })
    });
    let (window, view) = open(cx, win(1600., 1000.));
    cx.update(|cx| {
        window
            .update(cx, |_, window, cx| {
                view.update(cx, |v, cx| {
                    v.track_session(window, cx);
                    v.go(Nav::Workspace(ws.id.clone()), cx)
                })
            })
            .unwrap()
    });
    cx.run_until_parked();
    let rows = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let v = view.read(cx);
            v.rows
                .iter()
                .map(|row| match *row {
                    ListRow::Task { index, depth } => {
                        format!("{depth}:{}", v.tasks[v.visible[index]].title)
                    }
                    ListRow::Folder {
                        workspace,
                        depth,
                        count,
                        open,
                    } => format!(
                        "{depth}:{}{} {count}",
                        if open { 'v' } else { '>' },
                        v.workspaces[workspace].name
                    ),
                })
                .collect::<Vec<_>>()
        })
    };
    let click = |cx: &mut TestAppContext, id: gpui_kit::ElementId| {
        ui(cx, window, |window, cx| window.click(id, cx))
    };
    let left = |cx: &mut TestAppContext, id: gpui_kit::ElementId| {
        let mut at = px(0.);
        ui(cx, window, |window, _| at = window.find(id).bounds().left());
        at
    };

    assert_eq!(rows(cx), ["0:>会場 2", "0:>かも 0", "0:も思わなかっ"]);
    assert!(!has(cx, window, "include-descendants"));
    cx.update(|cx| assert_eq!(view.read(cx).counts.open, 3));

    click(cx, ("folder-toggle", 0usize).into());
    assert_eq!(
        rows(cx),
        [
            "0:v会場 2",
            "1:>けは 1",
            "1:た所でニャ",
            "0:>かも 0",
            "0:も思わなかっ"
        ]
    );
    click(cx, ("folder-toggle", 1usize).into());
    assert_eq!(
        rows(cx),
        [
            "0:v会場 2",
            "1:vけは 1",
            "2:だけは記憶",
            "1:た所でニャ",
            "0:>かも 0",
            "0:も思わなかっ"
        ]
    );
    let (deep, mid, top) = (
        left(cx, ("title", 0usize).into()),
        left(cx, ("title", 1usize).into()),
        left(cx, ("title", 2usize).into()),
    );
    assert!(deep > mid && mid > top, "{deep:?} {mid:?} {top:?}");
    assert!(
        left(cx, ("folder-toggle", 1usize).into()) > left(cx, ("folder-toggle", 0usize).into())
    );

    let saved = cx.update(|cx| view.read(cx).session_state(cx));
    let mut open_ids = vec![hall.id.clone(), setup.id.clone()];
    open_ids.sort();
    assert_eq!(saved.list_open, open_ids);

    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.query.q = "記憶".into();
            v.refilter();
            cx.notify();
        })
    });
    assert_eq!(rows(cx), ["0:v会場 1", "1:vけは 1", "2:だけは記憶"]);
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.query.clear_filters();
            v.refilter();
            cx.notify();
        })
    });

    click(cx, "tab-closed".into());
    assert_eq!(rows(cx), ["0:v会場 0", "1:vけは 0", "0:>かも 0"]);
    click(cx, "tab-open".into());

    cx.update_window(window, |_, window, cx| {
        view.read(cx).focus.clone().focus(window, cx)
    })
    .unwrap();
    let key =
        |cx: &mut TestAppContext, key: &str| ui(cx, window, |window, cx| window.press(key, cx));
    key(cx, "down");
    cx.update(|cx| assert_eq!(view.read(cx).cursor.as_deref(), Some(hall.id.as_str())));
    assert!(has_id(cx, window, ("folder-cursor", 0usize)));
    key(cx, "down");
    cx.update(|cx| assert_eq!(view.read(cx).cursor.as_deref(), Some(setup.id.as_str())));
    key(cx, "space");
    assert_eq!(
        rows(cx),
        [
            "0:v会場 2",
            "1:>けは 1",
            "1:た所でニャ",
            "0:>かも 0",
            "0:も思わなかっ"
        ]
    );
    key(cx, "shift-down");
    cx.update(|cx| {
        let v = view.read(cx);
        let picked: Vec<_> = v
            .tasks
            .iter()
            .filter(|t| v.selected.contains(&t.id))
            .map(|t| t.title.clone())
            .collect();
        assert_eq!(picked, ["た所でニャ"]);
    });
    key(cx, "up");
    cx.update(|cx| assert_eq!(view.read(cx).cursor.as_deref(), Some(setup.id.as_str())));
    key(cx, "shift-up");
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.cursor.as_deref(), Some(setup.id.as_str()));
        assert_eq!(v.selected.len(), 1);
    });
    key(cx, "escape");
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.selected.clear();
            cx.notify();
        })
    });
    key(cx, "delete");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
    click(cx, ("folder-toggle", 0usize).into());
    assert_eq!(rows(cx), ["0:>会場 2", "0:>かも 0", "0:も思わなかっ"]);
    cx.update(|cx| assert_eq!(view.read(cx).cursor, None));
    key(cx, "down");
    key(cx, "down");
    key(cx, "enter");
    cx.update(|cx| assert_eq!(view.read(cx).nav, Nav::Workspace(press.id.clone())));
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(ws.id.clone()), cx)));

    let center = |cx: &mut TestAppContext, id: gpui_kit::ElementId| {
        let mut at = Point::default();
        ui(cx, window, |window, _| {
            at = window.find(id).bounds().center()
        });
        at
    };
    let drag = |cx: &mut TestAppContext, from: Point<Pixels>, to: Point<Pixels>| {
        let mut v = VisualTestContext::from_window(window, cx);
        v.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        for step in 1..=4 {
            let t = step as f32 / 4.;
            let at = Point::new(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t);
            v.simulate_mouse_move(at, MouseButton::Left, Modifiers::default());
            v.update(|window, cx| window.render_frame(cx));
        }
        v.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
        v.run_until_parked();
    };
    let (from, to) = (
        center(cx, ("title", 0usize).into()),
        center(cx, ("folder", 1usize).into()),
    );
    drag(cx, from, to);
    assert_eq!(rows(cx), ["0:>会場 2", "0:>かも 1"]);
    cx.update(|cx| assert_eq!(view.read(cx).nav, Nav::Workspace(ws.id.clone())));

    click(cx, ("folder-toggle", 0usize).into());
    click(cx, ("folder-toggle", 3usize).into());
    assert_eq!(
        rows(cx),
        [
            "0:v会場 2",
            "1:>けは 1",
            "1:た所でニャ",
            "0:vかも 1",
            "1:も思わなかっ"
        ]
    );
    let (from, to) = (
        center(cx, ("title", 0usize).into()),
        center(cx, ("title", 1usize).into()),
    );
    drag(cx, from, to);
    assert_eq!(
        rows(cx),
        [
            "0:v会場 1",
            "1:>けは 1",
            "0:vかも 2",
            "1:も思わなかっ",
            "1:た所でニャ"
        ]
    );
    let moved = all_tasks(cx)
        .into_iter()
        .find(|t| t.title == "た所でニャ")
        .unwrap();
    assert_eq!(moved.workspace_id.as_deref(), Some(press.id.as_str()));

    click(cx, ("folder", 0usize).into());
    cx.update(|cx| assert_eq!(view.read(cx).nav, Nav::Workspace(hall.id.clone())));
    assert_eq!(rows(cx), ["0:>けは 1"]);

    let (narrow, small) = open(cx, win(420., 800.));
    cx.update(|cx| small.update(cx, |v, cx| v.go(Nav::Workspace(hall.id.clone()), cx)));
    ui(cx, narrow, |window, cx| {
        window.click(("folder-toggle", 0usize), cx)
    });
    ui(cx, narrow, |window, _| {
        let folder = window.find(("folder", 0usize)).bounds();
        let title = window.find(("title", 0usize)).bounds();
        assert!(folder.bottom() <= title.top());
        assert!(folder.right() <= window.viewport_size().width);
    });
    cx.update(|cx| {
        let v = small.read(cx);
        assert_eq!(v.visible.len(), 1);
        assert_eq!(v.tasks[v.visible[0]].title, "だけは記憶");
    });
}

#[gpui_kit::test]
fn breadcrumbs_lead_to_upper_workspaces(cx: &mut TestAppContext) {
    start(cx);
    let (top, hall, setup, desk, chair) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let s = &mut db.store;
            let top = s.create_workspace(None, "のは時").unwrap();
            let hall = s.create_workspace(Some(&top.id), "会場").unwrap();
            let setup = s.create_workspace(Some(&hall.id), "けは").unwrap();
            let desk = s.create_workspace(Some(&setup.id), "わ").unwrap();
            let chair = s.create_workspace(Some(&desk.id), "その").unwrap();
            (top.id, hall.id, setup.id, desk.id, chair.id)
        })
    });
    let (window, view) = open(cx, wide());
    let go = |cx: &mut TestAppContext, id: &str| {
        let id = id.to_owned();
        cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(id), cx)));
        cx.run_until_parked();
    };
    let crumb = |cx: &mut TestAppContext, id: &str| {
        cx.update(|cx| {
            let v = view.read(cx);
            (
                "crumb",
                v.workspaces.iter().position(|w| w.id == id).unwrap(),
            )
        })
    };

    go(cx, &top);
    assert!(!has(cx, window, "crumbs"));

    go(cx, &setup);
    assert!(has(cx, window, "crumbs"));
    for id in [&top, &hall, &setup] {
        let at = crumb(cx, id);
        assert!(has_id(cx, window, at), "{id}");
    }
    assert!(!has(cx, window, "crumb-more"));

    let at = crumb(cx, &hall);
    ui(cx, window, |window, cx| window.click(at, cx));
    cx.update(|cx| assert_eq!(view.read(cx).nav, Nav::Workspace(hall.clone())));

    go(cx, &setup);
    let at = crumb(cx, &setup);
    ui(cx, window, |window, cx| window.click(at, cx));
    cx.update(|cx| assert_eq!(view.read(cx).nav, Nav::Workspace(setup.clone())));

    go(cx, &chair);
    for id in [&top, &desk, &chair] {
        let at = crumb(cx, id);
        assert!(has_id(cx, window, at), "{id}");
    }
    for id in [&hall, &setup] {
        let at = crumb(cx, id);
        assert!(!has_id(cx, window, at), "{id}");
    }
    assert!(has(cx, window, "crumb-more"));

    let name = cx.update(|cx| {
        let v = view.read(cx);
        v.workspaces
            .iter()
            .find(|w| w.id == hall)
            .unwrap()
            .name
            .clone()
    });
    ui(cx, window, |window, cx| window.click("crumb-more", cx));
    pick(cx, window, &name);
    cx.update(|cx| assert_eq!(view.read(cx).nav, Nav::Workspace(hall.clone())));
}

fn has_id(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    id: impl Into<gpui_kit::ElementId>,
) -> bool {
    let mut found = false;
    let id = id.into();
    ui(cx, window, |window, _| {
        found = window.try_find(id).is_some()
    });
    found
}

fn drop_on(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    id: impl Into<gpui_kit::ElementId>,
    paths: Vec<std::path::PathBuf>,
) {
    use gpui_kit::{ExternalPaths, FileDropEvent, PlatformInput};
    let id = id.into();
    ui(cx, window, |window, cx| {
        let position = window.find(id).bounds().center();
        window.dispatch_event(
            PlatformInput::FileDrop(FileDropEvent::Entered {
                position,
                paths: ExternalPaths(paths.into()),
            }),
            cx,
        );
        window.dispatch_event(
            PlatformInput::FileDrop(FileDropEvent::Submit { position }),
            cx,
        );
    });
}

#[gpui_kit::test]
fn a_dropped_image_becomes_the_backdrop(cx: &mut TestAppContext) {
    use malakt_mahoz::theme::{self, Scene};
    start(cx);
    let (window, view) = open(cx, wide());
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.modal = Modal::Appearance;
            v.open_scene_picker(cx);
        })
    });
    cx.run_until_parked();
    let dir = tempfile::tempdir().unwrap();
    let own = dir.path().join("海.png");
    image::RgbaImage::from_pixel(8, 8, image::Rgba([20, 80, 160, 255]))
        .save(&own)
        .unwrap();
    drop_on(cx, window, "scene-file", vec![own.clone()]);
    cx.run_until_parked();
    assert!(cx.update(|cx| view.read(cx).error.is_none()));
    assert_eq!(cx.update(|cx| theme::scene(cx)), Scene::File(own.clone()));
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.set_scene(Scene::default(), window, cx))
    });
}

#[gpui_kit::test]
fn an_image_becomes_a_workspace_icon(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    let ws = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            cx.notify();
            let ws = db.store.create_workspace(None, "Lorem").unwrap();
            db.store
                .set_workspace_icon(&ws.id, Some("rocket"), Some("orange"))
                .unwrap();
            ws.id
        })
    });
    cx.run_until_parked();
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.modal = Modal::WorkspaceIcon(ws.clone());
            cx.notify();
        })
    });
    ui(cx, window, |window, _| {
        assert!(window.find("icon-add-image").visible());
        assert!(window.try_find(("ws-custom-icon", 0usize)).is_none());
    });

    let dir = tempfile::tempdir().unwrap();
    let text = dir.path().join("notes.png");
    std::fs::write(&text, "lorem ipsum").unwrap();
    cx.update(|cx| view.update(cx, |v, cx| v.add_icon_file(&ws, &text, cx)));
    cx.update(|cx| {
        let error = view.read(cx).error.clone().unwrap();
        assert!(error.contains("notes.png"), "{error}");
    });
    assert_eq!(
        store(cx, |s| s.workspace(&ws).unwrap()).icon.as_deref(),
        Some("rocket")
    );
    assert!(store(cx, |s| s.custom_icons().unwrap()).is_empty());

    let svg = dir.path().join("logo.svg");
    std::fs::write(
        &svg,
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 400 400"><circle cx="200" cy="200" r="180" fill="#e5484d"/></svg>"##,
    )
    .unwrap();
    drop_on(cx, window, "icon-add-image", vec![svg.clone()]);
    cx.run_until_parked();
    let saved = store(cx, |s| s.workspace(&ws).unwrap());
    let custom = saved.icon.clone().unwrap();
    assert!(malakt_core::icon::is_custom(&custom), "{custom}");
    assert_eq!(saved.color.as_deref(), Some("orange"));
    let png = store(cx, |s| s.custom_icon(&custom).unwrap()).unwrap();
    assert!(png.len() < 16 * 1024, "{} バイト", png.len());
    cx.update(|cx| assert_eq!(view.read(cx).error, None));
    cx.update(|cx| {
        assert!(malakt_mahoz::icons::custom_image(&custom, cx).is_some());
    });

    ui(cx, window, |window, cx| {
        assert!(window.find(("ws-custom-icon", 0usize)).visible());
        window.click(("ws-icon", 13usize), cx)
    });
    assert_eq!(
        store(cx, |s| s.workspace(&ws).unwrap()).icon.as_deref(),
        Some("rocket")
    );
    ui(cx, window, |window, cx| {
        window.click(("ws-custom-icon", 0usize), cx)
    });
    assert_eq!(
        store(cx, |s| s.workspace(&ws).unwrap()).icon,
        Some(custom.clone())
    );

    cx.update(|cx| view.update(cx, |v, cx| v.add_icon_file(&ws, &svg, cx)));
    assert_eq!(store(cx, |s| s.custom_icons().unwrap()), [custom]);

    ui(cx, window, |window, cx| {
        window.click(("icon-category", 0usize), cx)
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find(("ws-custom-icon", 0usize)).is_none());
    });
}

#[gpui_kit::test]
fn a_value_menu_opens_and_closes_from_its_button(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            cx.notify();
            let draft = malakt_core::TaskDraft {
                title: "Lorem ipsum".into(),
                ..Default::default()
            };
            db.store.create_task(None, &draft).unwrap();
        })
    });
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    cx.run_until_parked();
    let open = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).cell_menu_open());

    ui(cx, window, |window, cx| {
        window.click(("status", 0usize), cx)
    });
    assert!(open(cx));
    ui(cx, window, |window, cx| {
        window.click(("status", 0usize), cx)
    });
    assert!(!open(cx));
    ui(cx, window, |window, cx| {
        window.click(("status", 0usize), cx)
    });
    assert!(open(cx));
    ui(cx, window, |window, cx| window.click(("prio", 0usize), cx));
    assert!(open(cx));
    ui(cx, window, |window, cx| window.press("escape", cx));
    assert!(!open(cx));
    ui(cx, window, |window, cx| window.click(("prio", 0usize), cx));
    assert!(open(cx));
    ui(cx, window, |window, cx| window.click("task-search", cx));
    assert!(!open(cx));
}

#[gpui_kit::test]
fn status_changes_from_a_menu_without_a_dialog(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    let id = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            cx.notify();
            let draft = malakt_core::TaskDraft {
                title: "Lorem ipsum".into(),
                ..Default::default()
            };
            db.store.create_task(None, &draft).unwrap().id
        })
    });
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    cx.run_until_parked();
    let status = |cx: &mut TestAppContext| store(cx, |s| s.task(&id).unwrap()).status;

    ui(cx, window, |window, cx| {
        window.click(("status", 0usize), cx)
    });
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
    ui(cx, window, |window, cx| {
        window.press("down", cx);
        window.press("down", cx);
        window.press("enter", cx);
    });
    assert_eq!(status(cx), Status::InProcess);
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));

    ui(cx, window, |window, cx| {
        window.click(("status", 0usize), cx)
    });
    ui(cx, window, |window, cx| {
        window.press("up", cx);
        window.press("enter", cx);
    });
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).modal,
            Modal::Status(id.clone(), Status::Completed)
        );
    });
    ui(cx, window, |window, cx| {
        window.input("dolor sit amet", cx);
        window.click("status-submit", cx);
    });
    assert_eq!(status(cx), Status::Completed);
    let comments = store(cx, |s| s.comments(&id).unwrap());
    assert!(comments.iter().any(|c| c.is_completion_report()));

    ui(cx, window, |window, cx| window.click("tab-closed", cx));
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| v.open_panel(&id, window, cx))
    })
    .unwrap();
    cx.run_until_parked();
    ui(cx, window, |window, cx| window.click("to-reopen", cx));
    assert_eq!(status(cx), Status::NeedsAction);
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
    ui(cx, window, |window, cx| window.click("to-cancelled", cx));
    assert_eq!(status(cx), Status::Cancelled);

    ui(cx, window, |window, cx| window.click("notice-undo", cx));
    assert_eq!(status(cx), Status::NeedsAction);
    ui(cx, window, |window, _| {
        assert!(window.try_find("notice-undo").is_none());
    });
    cx.update(|cx| assert_eq!(view.read(cx).detail.as_ref().unwrap().task.id, id));
    ui(cx, window, |window, cx| window.click("to-cancelled", cx));

    ui(cx, window, |window, cx| window.click("p-status", cx));
    ui(cx, window, |window, cx| {
        window.press("down", cx);
        window.press("enter", cx);
    });
    assert_eq!(status(cx), Status::NeedsAction);

    ui(cx, window, |window, cx| {
        window.click("status-with-comment", cx)
    });
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).modal,
            Modal::Status(id.clone(), Status::Completed)
        );
    });
}

#[gpui_kit::test]
fn clicking_outside_closes_the_top_dialog(cx: &mut TestAppContext) {
    use malakt_mahoz::state::SubModal;
    start(cx);
    let (window, view) = open(cx, wide());
    let id = cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| {
                let draft = malakt_core::TaskDraft {
                    title: "うだこの書生".into(),
                    ..Default::default()
                };
                Ok(s.create_task(None, &draft)?.id)
            })
            .unwrap()
        })
    });
    let spot = |cx: &mut TestAppContext, name: &'static str, inside: bool| {
        let mut at = Point::default();
        ui(cx, window, |window, _| {
            let bounds = window.find(name).bounds();
            at = if inside {
                bounds.center()
            } else {
                bounds.origin - Point::new(px(4.), px(4.))
            };
        });
        at
    };
    let press = |cx: &mut TestAppContext, from: Point<Pixels>, to: Point<Pixels>| {
        let mut v = gpui_kit::VisualTestContext::from_window(window, cx);
        v.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        v.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
        v.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
        v.run_until_parked();
    };

    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_appearance(window, cx))
    });
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.show_appearance_section(malakt_mahoz::state::CustomizeSection::Look, window, cx)
        })
    });
    ui(cx, window, |window, cx| window.click("font-open", cx));
    cx.update(|cx| assert_eq!(view.read(cx).sub_modal, Some(SubModal::Font)));
    let outside = spot(cx, "dialog", false);
    press(cx, outside, outside);
    cx.update(|cx| {
        assert_eq!(view.read(cx).sub_modal, None);
        assert_eq!(view.read(cx).modal, Modal::Appearance);
    });

    let inside = spot(cx, "dialog", true);
    let outside = spot(cx, "dialog", false);
    press(cx, inside, outside);
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Appearance));
    press(cx, outside, inside);
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Appearance));
    press(cx, outside, outside);
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));

    let ask = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            view.update(cx, |v, cx| v.ask_status(&id, window, cx))
        })
        .unwrap();
        cx.run_until_parked();
    };
    let comment = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            view.read(cx)
                .inputs
                .status_comment
                .read(cx)
                .value()
                .to_string()
        })
    };
    ask(cx);
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.inputs
                .status_comment
                .update(cx, |s, cx| s.set_value("間というも", window, cx))
        })
    })
    .unwrap();
    let outside = spot(cx, "dialog", false);
    press(cx, outside, outside);
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
    ask(cx);
    assert_eq!(comment(cx), "間というも");
    ui(cx, window, |window, cx| window.click("modal-cancel", cx));
    ask(cx);
    assert_eq!(comment(cx), "");
}

#[gpui_kit::test]
fn closing_the_main_window_closes_the_others(cx: &mut TestAppContext) {
    use malakt_mahoz::session;
    start(cx);
    cx.update(malakt_mahoz::quit_when_main_closes);
    let (main, _) = cx.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    let (second, second_view) = cx.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    let (third, _) = cx.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    let bots = cx.update(|cx| {
        second_view.update(cx, |v, cx| v.go(Nav::All, cx));
        malakt_mahoz::open_ai_window(malakt_mahoz::PaneMode::ChatWindow, cx).unwrap()
    });
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows().len()), 4);
    assert_eq!(cx.update(|cx| session::main_window(cx)), Some(main));

    cx.update_window(third, |_, window, _| window.remove_window())
        .unwrap();
    cx.update_window(bots, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows().len()), 2);
    assert!(!cx.update(session::is_quitting));
    assert!(cx.update_window(second, |_, _, _| ()).is_ok());
    assert_eq!(cx.update(|cx| session::saved(cx)).len(), 2);

    cx.update_window(main, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows().len()), 0);
    assert!(cx.update(session::is_quitting));
    let saved = cx.update(|cx| session::saved(cx));
    assert_eq!(
        saved.iter().map(|s| s.nav.as_str()).collect::<Vec<_>>(),
        ["home", "all"]
    );
}

#[gpui_kit::test]
fn minimizing_the_main_window_minimizes_the_others_and_brings_them_back(cx: &mut TestAppContext) {
    use gpui_kit::WindowVisibility::{Hidden, Visible};
    start(cx);
    let (main, _) = cx.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    let (second, _) = cx.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    let (third, _) = cx.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    let bots = cx
        .update(|cx| malakt_mahoz::open_ai_window(malakt_mahoz::PaneMode::ChatWindow, cx).unwrap());
    cx.run_until_parked();

    cx.simulate_window_visibility_change(second, Hidden);
    cx.run_until_parked();
    for window in [main, third, bots] {
        assert_eq!(cx.window_visibility(window), Visible);
    }
    cx.simulate_window_visibility_change(second, Visible);
    cx.simulate_window_visibility_change(third, Hidden);
    cx.run_until_parked();

    cx.simulate_window_visibility_change(main, Hidden);
    cx.run_until_parked();
    for window in [second, third, bots] {
        assert_eq!(cx.window_visibility(window), Hidden);
    }

    cx.simulate_window_visibility_change(main, Visible);
    cx.run_until_parked();
    for window in [second, bots] {
        assert_eq!(cx.window_visibility(window), Visible);
    }
    assert_eq!(cx.window_visibility(third), Hidden);
    assert_eq!(cx.update(|cx| cx.active_window()), Some(main));
}

#[gpui_kit::test]
fn only_the_main_window_keeps_the_sidebar_open(cx: &mut TestAppContext) {
    start(cx);
    let (main, _) = cx.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    let (second, second_view) = cx.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    cx.run_until_parked();
    ui(cx, main, |window, _| {
        assert!(window.find("nav-home").visible());
        assert!(window.find("toggle-sidebar").visible());
    });
    ui(cx, second, |window, _| {
        assert!(window.try_find("nav-home").is_none());
        assert!(window.try_find("rail-home").is_none());
        assert!(window.find("toggle-sidebar").visible());
    });

    ui(cx, second, |window, cx| window.click("toggle-sidebar", cx));
    ui(cx, second, |window, cx| window.click("nav-all", cx));
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(second_view.read(cx).nav, Nav::All));
    ui(cx, second, |window, _| {
        assert!(window.try_find("nav-home").is_none());
        assert!(window.try_find("rail-home").is_none());
    });

    ui(cx, main, |window, cx| window.click("toggle-sidebar", cx));
    cx.run_until_parked();
    ui(cx, main, |window, _| {
        assert!(window.find("rail-home").visible());
    });
    ui(cx, second, |window, _| {
        assert!(window.try_find("rail-home").is_none());
        assert!(window.try_find("nav-home").is_none());
    });
}

#[gpui_kit::test]
fn only_the_main_window_shows_the_star(cx: &mut TestAppContext) {
    start(cx);
    let (main, _) = cx.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    let (second, _) = cx.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    let bots = cx
        .update(|cx| malakt_mahoz::open_ai_window(malakt_mahoz::PaneMode::ChatWindow, cx).unwrap());
    cx.run_until_parked();
    ui(cx, main, |window, _| {
        assert!(window.find("main-window-star").visible());
    });
    for handle in [second, bots] {
        ui(cx, handle, |window, _| {
            assert!(window.try_find("main-window-star").is_none());
        });
    }
}

fn frame_of(cx: &mut TestAppContext, handle: AnyWindowHandle) -> Entity<MainView> {
    cx.update(|cx| {
        handle
            .downcast::<gpui_kit::base::Root>()
            .and_then(|root| root.read(cx).ok())
            .and_then(|root| root.view().clone().downcast::<MainView>().ok())
            .expect("ウィンドウの根")
    })
}

fn right_click_title(cx: &mut TestAppContext, handle: AnyWindowHandle) {
    let mut at = None;
    ui(cx, handle, |window, _| {
        let bell = window.find("open-notices").bounds();
        at = Some(gpui_kit::point(px(40.), bell.center().y));
    });
    let at = at.unwrap();
    let mut v = gpui_kit::VisualTestContext::from_window(handle, cx);
    v.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
    v.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
    v.run_until_parked();
}

#[gpui_kit::test]
fn every_window_has_the_header_and_opens_settings_in_itself(cx: &mut TestAppContext) {
    use malakt_mahoz::PaneMode;
    start(cx);
    let (tasks, tasks_view) = cx.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    let bots = cx.update(|cx| malakt_mahoz::open_ai_window(PaneMode::ChatWindow, cx).unwrap());
    let shell = cx.update(|cx| malakt_mahoz::open_ai_window(PaneMode::ShellWindow, cx).unwrap());
    cx.run_until_parked();
    ui(cx, tasks, |_, _| {});

    let order = |cx: &mut TestAppContext, handle: AnyWindowHandle| {
        let mut ids = Vec::new();
        ui(cx, handle, |window, _| {
            let mut at: Vec<(Pixels, &str)> = [
                "toggle-sidebar",
                "pane-split",
                "ai-toggle",
                "open-notices",
                "open-settings",
                "profile-menu",
            ]
            .into_iter()
            .map(|id| (window.find(id).bounds().left(), id))
            .chain([(window.find(("theme", 0usize)).bounds().left(), "theme")])
            .collect();
            at.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
            ids = at.into_iter().map(|(_, id)| id).collect();
        });
        ids
    };
    let in_tasks = order(cx, tasks);
    for handle in [bots, shell] {
        assert_eq!(order(cx, handle), in_tasks);
    }

    let chats = |cx: &mut TestAppContext| {
        let mut shown = false;
        ui(cx, bots, |window, _| {
            shown = window
                .try_find("ai-chats-search")
                .is_some_and(|search| search.visible());
        });
        shown
    };
    let before = chats(cx);
    ui(cx, bots, |window, cx| window.click("toggle-sidebar", cx));
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(chats(cx), !before);

    for handle in [bots, shell] {
        let view = frame_of(cx, handle);
        assert!(cx.update(|cx| view.read(cx).hosted.is_some()));

        ui(cx, handle, |window, cx| window.click("open-settings", cx));
        cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Appearance));
        ui(cx, handle, |window, cx| window.press("escape", cx));
        cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
        let_dialogs_settle(cx, handle);

        right_click_title(cx, handle);
        pick(cx, handle, "設定");
        cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Appearance));
        ui(cx, handle, |window, cx| window.press("escape", cx));
        let_dialogs_settle(cx, handle);

        ui(cx, handle, |window, cx| window.click("pane-split", cx));
        let panes = cx
            .update_window(handle, |_, window, cx| {
                malakt_mahoz::window_pane(window, cx).and_then(|pane| pane.read(cx).panes())
            })
            .unwrap()
            .expect("横に並べたペイン");
        let ids = cx.update(|cx| panes.read(cx).layout.panes());
        assert_eq!(ids.len(), 2);
        ui(cx, handle, |window, _| {
            for id in &ids {
                assert!(window.try_find(("pane", *id as usize)).is_some(), "{id}");
            }
        });
    }
    cx.update(|cx| assert_eq!(tasks_view.read(cx).modal, Modal::None));

    let view = frame_of(cx, shell);
    ui(cx, shell, |window, cx| window.click("toggle-sidebar", cx));
    pick(cx, shell, "設定");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Appearance));

    let count = cx.update(|cx| cx.windows().len());
    ui(cx, bots, |window, cx| window.click("ai-toggle", cx));
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows().len()), count + 1);
}

#[gpui_kit::test]
fn a_locked_bots_window_unlocks_by_itself(cx: &mut TestAppContext) {
    use malakt_mahoz::PaneMode;
    start(cx);
    let bots = cx.update(|cx| malakt_mahoz::open_ai_window(PaneMode::ChatWindow, cx).unwrap());
    cx.run_until_parked();
    let view = frame_of(cx, bots);
    enable_lock(cx);
    ui(cx, bots, |window, cx| window.click("open-notices", cx));
    ui(cx, bots, |window, _| {
        assert!(window.find("dialog-close").visible());
    });
    cx.update(db::lock_now);
    cx.run_until_parked();
    ui(cx, bots, |window, _| {
        assert!(window.find("unlock").visible());
        assert!(window.try_find("ai-input").is_none());
        assert!(window.try_find("open-settings").is_none());
        assert!(window.try_find("dialog").is_none());
    });
    passkey(cx, Ok(()));
    ui(cx, bots, |window, cx| window.click("unlock", cx));
    cx.run_until_parked();
    cx.update(|cx| assert!(view.read(cx).unlocked(cx)));
    ui(cx, bots, |window, _| {
        assert!(window.find("ai-input").visible());
        assert!(window.find("open-settings").visible());
    });
}

#[gpui_kit::test]
fn notice_closes_after_a_minute(cx: &mut TestAppContext) {
    use malakt_mahoz::{NOTICE_FADE, NOTICE_LIFE};
    let second = std::time::Duration::from_secs(1);
    assert_eq!(NOTICE_LIFE, std::time::Duration::from_secs(60));
    start(cx);
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        window.click("nav-all", cx);
        window.click("quick-add", cx);
        window.input("うのは時々我々を捕", cx);
        window.press("enter", cx);
    });
    let id = all_tasks(cx).remove(0).id;
    let notice = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).notice.clone());
    let set_status = |cx: &mut TestAppContext, status| {
        cx.update(|cx| view.update(cx, |v, cx| v.set_status(&id, status, cx)));
        ui(cx, window, |_, _| {});
    };

    set_status(cx, Status::Completed);
    assert!(notice(cx).is_some());
    cx.executor().advance_clock(NOTICE_LIFE - second);
    cx.run_until_parked();
    assert!(notice(cx).is_some());
    cx.executor().advance_clock(second);
    ui(cx, window, |window, _| {
        assert!(window.try_find("notice").is_none());
        assert!(window.try_find("notice-undo").is_none());
    });
    assert!(notice(cx).is_none());

    set_status(cx, Status::NeedsAction);
    cx.executor().advance_clock(NOTICE_LIFE - second);
    cx.run_until_parked();
    set_status(cx, Status::Completed);
    cx.executor().advance_clock(NOTICE_LIFE - second);
    cx.run_until_parked();
    assert!(notice(cx).is_some());
    cx.executor().advance_clock(second);
    cx.run_until_parked();
    assert!(notice(cx).is_none());

    set_status(cx, Status::NeedsAction);
    ui(cx, window, |window, cx| window.hover("notice", cx));
    cx.executor().advance_clock(NOTICE_LIFE * 2);
    cx.run_until_parked();
    assert!(notice(cx).is_some());
    ui(cx, window, |window, cx| window.hover("nav-all", cx));
    assert!(notice(cx).is_none());

    cx.update(|cx| view.update(cx, |v, _| v.motion = true));
    set_status(cx, Status::Completed);
    cx.executor().advance_clock(NOTICE_LIFE);
    cx.run_until_parked();
    cx.update(|cx| assert!(view.read(cx).notice_clock.closing));
    ui(cx, window, |window, cx| window.hover("notice", cx));
    cx.executor().advance_clock(NOTICE_FADE * 2);
    cx.run_until_parked();
    cx.update(|cx| assert!(!view.read(cx).notice_clock.closing));
    assert!(notice(cx).is_some());
    ui(cx, window, |window, cx| window.hover("nav-all", cx));
    cx.update(|cx| assert!(view.read(cx).notice_clock.closing));
    cx.executor().advance_clock(NOTICE_FADE);
    cx.run_until_parked();
    assert!(notice(cx).is_none());

    let fail = |cx: &mut TestAppContext, text: &'static str| {
        cx.update(|cx| {
            view.update(cx, |v, cx| {
                v.error = Some(text.into());
                cx.notify();
            })
        });
        ui(cx, window, |_, _| {});
    };
    let error = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).error.clone());
    cx.update(|cx| view.update(cx, |v, _| v.motion = false));
    set_status(cx, Status::NeedsAction);
    fail(cx, "保存できませんでした。");
    cx.executor().advance_clock(NOTICE_LIFE - second);
    cx.run_until_parked();
    assert!(error(cx).is_some());
    cx.executor().advance_clock(second);
    cx.run_until_parked();
    ui(cx, window, |window, _| {
        assert!(window.try_find("notice").is_none())
    });
    assert!(error(cx).is_none());
    assert!(notice(cx).is_none());

    for again in ["保存できませんでした。", "読めませんでした。"] {
        fail(cx, "保存できませんでした。");
        cx.executor().advance_clock(NOTICE_LIFE - second);
        cx.run_until_parked();
        fail(cx, again);
        cx.executor().advance_clock(NOTICE_LIFE - second);
        cx.run_until_parked();
        assert!(error(cx).is_some(), "{again}");
        cx.executor().advance_clock(second);
        cx.run_until_parked();
        assert!(error(cx).is_none(), "{again}");
    }

    fail(cx, "保存できませんでした。");
    ui(cx, window, |window, cx| window.hover("notice", cx));
    cx.executor().advance_clock(NOTICE_LIFE * 2);
    cx.run_until_parked();
    assert!(error(cx).is_some());
    ui(cx, window, |window, cx| window.hover("nav-all", cx));
    assert!(error(cx).is_none());

    set_status(cx, Status::Completed);
    cx.executor().advance_clock(NOTICE_LIFE - second);
    cx.run_until_parked();
    assert!(notice(cx).is_some());
    cx.executor().advance_clock(second);
    cx.run_until_parked();
    assert!(notice(cx).is_none());
}

#[gpui_kit::test]
fn the_ai_shell_is_chosen_in_customize(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    cx.update(|cx| {
        malakt_mahoz::term::shared(cx).update(cx, |terms, cx| {
            terms.set_profiles(
                vec![malakt_term::Profile {
                    id: "dash".into(),
                    name: "dash".into(),
                    kind: malakt_term::profile::Kind::Shell,
                    program: "/bin/sh".into(),
                    args: Vec::new(),
                }],
                cx,
            )
        })
    });
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_appearance(window, cx))
    });
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.show_appearance_section(
                malakt_mahoz::state::CustomizeSection::AiBehavior,
                window,
                cx,
            )
        })
    });
    ui(cx, window, |window, cx| {
        assert!(window.find("shell-choice").visible());
        assert!(window.try_find("shell-choice-reset").is_some());
        window.click("shell-choice", cx)
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find("popup-menu").is_some());
    });
}

#[gpui_kit::test]
fn each_filter_is_cleared_by_its_own_x(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let s = &mut db.store;
            s.add_task_in(None, "なかったただ").unwrap();
            s.add_task_in(None, "浮いた時ばか").unwrap();
        })
    });
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    let ids = [
        "task-search-clear",
        "f-status-clear",
        "f-assignee-clear",
        "f-role-clear",
        "f-priority-clear",
        "f-category-clear",
    ];
    let disabled = |cx: &mut TestAppContext, id: &'static str| {
        let mut out = None;
        ui(cx, window, |window, _| out = window.find(id).disabled());
        out == Some(true)
    };
    let place = |cx: &mut TestAppContext, id: &'static str| {
        let mut out = None;
        ui(cx, window, |window, _| out = Some(window.find(id).bounds()));
        out.unwrap()
    };
    let before: Vec<_> = ids.iter().map(|id| place(cx, id)).collect();
    for id in ids {
        assert!(disabled(cx, id), "{id} めじめした");
    }

    ui(cx, window, |window, cx| {
        window.click("task-search", cx);
        window.input("なかったた", cx);
    });
    cx.update(|cx| assert_eq!(view.read(cx).visible.len(), 1));
    assert!(!disabled(cx, "task-search-clear"));
    assert!(disabled(cx, "f-status-clear"));
    assert_eq!(place(cx, "task-search-clear"), before[0]);
    ui(cx, window, |window, cx| {
        window.click("task-search-clear", cx)
    });
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.query.q, "");
        assert_eq!(v.inputs.search.read(cx).value().as_ref(), "");
        assert_eq!(v.visible.len(), 2);
    });
    assert!(disabled(cx, "task-search-clear"));

    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.query.status = Some(Status::InProcess);
            v.query.priority = Some(malakt_core::view::Priority::High);
            v.query.my_role = Some(Role::A);
            v.query.assignee = malakt_core::view::AssigneeFilter::Unassigned;
            v.query.category = Some("けは".into());
            v.refilter();
            cx.notify();
        })
    });
    for id in &ids[1..] {
        assert!(!disabled(cx, id), "{id} せられて");
    }
    ui(cx, window, |window, cx| window.click("f-status-clear", cx));
    cx.update(|cx| {
        let q = &view.read(cx).query;
        assert_eq!(q.status, None);
        assert_eq!(q.priority, Some(malakt_core::view::Priority::High));
    });
    assert!(disabled(cx, "f-status-clear"));
    assert!(!disabled(cx, "f-priority-clear"));
    for id in [
        "f-assignee-clear",
        "f-role-clear",
        "f-priority-clear",
        "f-category-clear",
    ] {
        ui(cx, window, |window, cx| window.click(id, cx));
    }
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.query.active_count(), 0);
        assert_eq!(v.visible.len(), 2);
    });
    let after: Vec<_> = ids.iter().map(|id| place(cx, id)).collect();
    assert_eq!(before, after);
    for id in ids {
        assert!(disabled(cx, id), "{id} めじめした");
    }
}

#[gpui_kit::test]
fn the_search_looks_inside_tasks(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    let (venue, gear) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let s = &mut db.store;
            let jl1czvlt = s.create_person("Jl1czvlt", false).unwrap();
            let me = s.people().unwrap().into_iter().find(|p| p.is_self).unwrap();
            let venue = s
                .create_task(
                    None,
                    &malakt_core::TaskDraft {
                        title: "なかったただ".into(),
                        description: "う話で 3 つ".into(),
                        categories: vec!["イベント".into()],
                        assignee_ids: vec![me.id.clone(), jl1czvlt.id.clone()],
                        ..Default::default()
                    },
                )
                .unwrap();
            let gear = s
                .create_task(
                    None,
                    &malakt_core::TaskDraft {
                        title: "浮いた時ばか".into(),
                        urls: vec!["https://ij8nrifm.example/gear".into()],
                        ..Default::default()
                    },
                )
                .unwrap();
            s.add_comment(&gear.id, None, "マイクは 2 本").unwrap();
            (venue, gear)
        })
    });
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    let shown = |cx: &mut TestAppContext| -> Vec<String> {
        cx.update(|cx| {
            let v = view.read(cx);
            v.visible.iter().map(|&i| v.tasks[i].id.clone()).collect()
        })
    };
    let search = |cx: &mut TestAppContext, text: &str| {
        ui(cx, window, |window, cx| {
            view.update(cx, |v, cx| {
                v.inputs
                    .search
                    .update(cx, |s, cx| s.set_value("", window, cx))
            });
            window.click("task-search", cx);
            window.input(text, cx);
        });
    };
    for (text, want) in [
        ("イベント", vec![venue.id.clone()]),
        ("う話", vec![venue.id.clone()]),
        ("jl1czvlt", vec![venue.id.clone()]),
        ("ＧＥＡＲ", vec![gear.id.clone()]),
        ("マイク", vec![gear.id.clone()]),
        ("いた マイク", vec![gear.id.clone()]),
        ("決 マイク", vec![]),
    ] {
        search(cx, text);
        assert_eq!(shown(cx), want, "{text}");
    }

    search(cx, "生と");
    assert!(shown(cx).is_empty());
    let note = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let note = db
                .store
                .add_comment(&venue.id, None, "書生と 10 たた")
                .unwrap();
            cx.notify();
            note
        })
    });
    cx.run_until_parked();
    assert_eq!(shown(cx), std::slice::from_ref(&venue.id));
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store.update_comment(&note.id, "始めて人間とい").unwrap();
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert!(shown(cx).is_empty());
    search(cx, "人間");
    assert_eq!(shown(cx), std::slice::from_ref(&venue.id));
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store.delete_comment(&note.id).unwrap();
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert!(shown(cx).is_empty());

    search(cx, "floor-plan");
    assert!(shown(cx).is_empty());
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store
                .add_attachment(&gear.id, None, "floor-plan.png", b"x")
                .unwrap();
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert_eq!(shown(cx), std::slice::from_ref(&gear.id));

    ui(cx, window, |window, cx| {
        window.click("task-search-clear", cx)
    });
    assert_eq!(shown(cx).len(), 2);
}

struct Fields {
    line: Entity<InputState>,
    area: Entity<gpui_kit::component::input::TextareaState>,
}

impl gpui_kit::Render for Fields {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::component::input::{Input, Textarea};
        use gpui_kit::{div, ParentElement, Styled};
        div().size_full().child(Input::new(&self.line)).child(
            div()
                .w(px(160.))
                .child(Textarea::new(&self.area).h(px(200.))),
        )
    }
}

fn open_fields(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<Fields>) {
    start(cx);
    cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| Fields {
                line: cx.new(|cx| InputState::new(window, cx)),
                area: cx.new(|cx| gpui_kit::component::input::TextareaState::new(window, cx)),
            })
        })
        .expect("ウィンドウを開く")
    })
}

#[gpui_kit::test]
fn up_and_down_go_to_the_ends_in_a_line(cx: &mut TestAppContext) {
    let (window, view) = open_fields(cx);
    let line = cx.update(|cx| view.read(cx).line.clone());
    let at = |cx: &mut TestAppContext, range: std::ops::Range<usize>| {
        cx.update_window(window, |_, window, cx| {
            line.update(cx, |s, cx| {
                s.focus(window, cx);
                s.set_selected_range(range, cx);
            })
        })
        .unwrap();
    };
    let selected = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let s = line.read(cx);
            (s.selected_range(), s.is_selection_reversed())
        })
    };
    ui(cx, window, |window, cx| {
        line.update(cx, |s, cx| s.focus(window, cx));
        window.input("たそうだこ", cx);
    });
    let len = "たそうだこ".len();

    at(cx, 6..6);
    ui(cx, window, |window, cx| window.press("up", cx));
    assert_eq!(selected(cx), (0..0, false), "↑ で先頭へ");
    ui(cx, window, |window, cx| window.press("down", cx));
    assert_eq!(selected(cx), (len..len, false), "↓ で末尾へ");
    ui(cx, window, |window, cx| window.press("down", cx));
    assert_eq!(selected(cx), (len..len, false));

    at(cx, 6..6);
    ui(cx, window, |window, cx| window.press("shift-up", cx));
    assert_eq!(selected(cx), (0..6, true), "Shift+↑ うのは時々我々");
    ui(cx, window, |window, cx| window.press("shift-down", cx));
    assert_eq!(
        selected(cx),
        (6..len, false),
        "Shift+↓ で、名前はまだ無いどこで生れたか"
    );

    at(cx, 3..9);
    ui(cx, window, |window, cx| window.press("up", cx));
    assert_eq!(selected(cx), (0..0, false));
}

#[gpui_kit::test]
fn up_and_down_go_to_the_ends_in_a_textarea(cx: &mut TestAppContext) {
    let (window, view) = open_fields(cx);
    let area = cx.update(|cx| view.read(cx).area.clone());
    let first = "一行目のメモ";
    let text = format!("{first}\n二行目\n三行目のメモ");
    ui(cx, window, |window, cx| {
        area.update(cx, |s, cx| {
            s.set_value(text.clone(), window, cx);
            s.focus(window, cx);
        });
    });
    let cursor = |cx: &mut TestAppContext| cx.update(|cx| area.read(cx).selected_range());
    let second = first.len() + 1;
    cx.update(|cx| area.update(cx, |s, cx| s.set_selected_range(second + 3..second + 3, cx)));

    ui(cx, window, |window, cx| window.press("up", cx));
    let range = cursor(cx);
    assert!(
        range.is_empty() && range.start > 0 && range.start < first.len(),
        "↑ 何だか 1 行目へ: {range:?}"
    );
    ui(cx, window, |window, cx| window.press("up", cx));
    assert_eq!(cursor(cx), 0..0, "1 行目の ↑ で先頭へ");

    ui(cx, window, |window, cx| {
        window.press("down", cx);
        window.press("down", cx);
    });
    let range = cursor(cx);
    assert!(
        range.start > second && range.start < text.len(),
        "↓ で 3 行目へ: {range:?}"
    );
    ui(cx, window, |window, cx| window.press("down", cx));
    assert_eq!(cursor(cx), text.len()..text.len(), "最後の行の ↓ で末尾へ");
}

#[gpui_kit::test]
fn up_moves_by_wrapped_rows_first(cx: &mut TestAppContext) {
    let (window, view) = open_fields(cx);
    let area = cx.update(|cx| view.read(cx).area.clone());
    let text = "なかったから別段恐ろ、何だかフワフワした感じが、の当時は何という考もなかったか。";
    ui(cx, window, |window, cx| {
        area.update(cx, |s, cx| {
            s.set_value(text, window, cx);
            s.focus(window, cx);
        });
    });
    cx.update(|cx| area.update(cx, |s, cx| s.set_selected_range(text.len()..text.len(), cx)));
    ui(cx, window, |window, cx| window.press("up", cx));
    let range = cx.update(|cx| area.read(cx).selected_range());
    assert!(
        range.start > 0 && range.start < text.len(),
        "は猫である名前は、いど 1 つ上の見た目の行へ: {range:?}"
    );
}

#[gpui_kit::test]
fn up_goes_to_the_start_in_quick_add(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        window.click("nav-all", cx);
        window.click("quick-add", cx);
        window.input("たそうだこ", cx);
    });
    let quick_add = cx.update(|cx| view.read(cx).inputs.quick_add.clone());
    let cursor = |cx: &mut TestAppContext| cx.update(|cx| quick_add.read(cx).selected_range());
    let len = "たそうだこ".len();
    assert_eq!(cursor(cx), len..len);
    ui(cx, window, |window, cx| window.press("up", cx));
    assert_eq!(cursor(cx), 0..0, "↑ で先頭へ");
    ui(cx, window, |window, cx| window.press("down", cx));
    assert_eq!(cursor(cx), len..len, "↓ で末尾へ");
}

#[gpui_kit::test]
fn due_format_is_picked_from_the_due_column_and_settings(cx: &mut TestAppContext) {
    use malakt_core::view::{self, DueFormat};
    use malakt_mahoz::state::Column;
    start(cx);
    let today = view::today();
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let draft = malakt_core::TaskDraft {
                title: "て煮て食うとい".into(),
                start: Some(view::add_days(&today, -2)),
                due: Some(view::add_days(&today, 3)),
                ..Default::default()
            };
            db.store.create_task(None, &draft).unwrap()
        })
    });
    let (window, view) = open(cx, win(1600., 900.));
    let (_second, _) = open(cx, wide());
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    let format = |cx: &mut TestAppContext| cx.update(|cx| malakt_mahoz::theme::due_format(cx));
    let saved = |cx: &mut TestAppContext| store(cx, |s| s.setting("due.format").unwrap());
    assert_eq!(format(cx), DueFormat::Date);
    let right_click = |cx: &mut TestAppContext, id: gpui_kit::ElementId| {
        let mut at = None;
        ui(cx, window, |window, _| {
            at = Some(window.try_find(id).unwrap().bounds().center());
        });
        let mut v = gpui_kit::VisualTestContext::from_window(window, cx);
        v.simulate_mouse_down(at.unwrap(), MouseButton::Right, Modifiers::default());
        v.simulate_mouse_up(at.unwrap(), MouseButton::Right, Modifiers::default());
        v.run_until_parked();
    };

    right_click(cx, ("due-cell", 0usize).into());
    ui(cx, window, |window, _| {
        assert!(window.try_find_by_label("日付で表示").is_some());
        assert!(window.try_find_by_label("削除").is_none());
    });
    pick(cx, window, "相対で表示");
    assert_eq!(format(cx), DueFormat::Relative);
    assert_eq!(saved(cx).as_deref(), Some("relative"));

    right_click(cx, ("col-menu", Column::Due as usize).into());
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).column_menu.as_ref().map(|m| m.column),
            Some(Some(Column::Due))
        )
    });
    pick(cx, window, "日付で表示");
    assert_eq!(format(cx), DueFormat::Date);
    assert_eq!(saved(cx), None);
    right_click(cx, ("col-menu", Column::Status as usize).into());
    ui(cx, window, |window, _| {
        assert!(window.try_find_by_label("昇順で並べ替え").is_some());
        assert!(window.try_find_by_label("相対で表示").is_none());
    });
    right_click(cx, ("col-menu", Column::Status as usize).into());

    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_appearance(window, cx))
    });
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.show_appearance_section(malakt_mahoz::state::CustomizeSection::TaskList, window, cx)
        })
    });
    ui(cx, window, |window, cx| {
        window.click(("due-format", 1usize), cx)
    });
    assert_eq!(format(cx), DueFormat::Relative);
    ui(cx, window, |window, cx| {
        window.click(("due-format", 0usize), cx)
    });
    assert_eq!(format(cx), DueFormat::Date);
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.inputs
                .customize_search
                .update(cx, |s, cx| s.set_value("相対", window, cx))
        })
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find(("due-format", 1usize)).is_some())
    });
}

#[gpui_kit::test]
fn bot_comments_show_the_bot(cx: &mut TestAppContext) {
    use malakt_core::bots::BotPatch;
    use malakt_core::{Actor, TaskDraft};
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    let (id, main, helper, gone) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let s = &mut db.store;
            let main = s.main_ai_bot().unwrap();
            let helper = s.create_ai_bot("v8ce3jqo", "").unwrap();
            let gone = s.create_ai_bot("i5no2wtb", "").unwrap();
            let draft = TaskDraft {
                title: "f1kz6syd".into(),
                ..Default::default()
            };
            let id = s.create_task(None, &draft).unwrap().id;
            let by = |bot: &malakt_core::bots::AiBot, via: Actor| via.by_bot(&bot.id, &bot.name);
            let ai = Actor::ai("x3lp7emr", None);
            s.acting(by(&main, ai.clone()), |s| {
                s.add_comment(&id, None, "q4wd9ahn")
            })
            .unwrap();
            s.acting(by(&helper, Actor::agent("n6hy0rcu")), |s| {
                s.add_comment(&id, None, "b2tf5kvg")
            })
            .unwrap();
            s.acting(by(&gone, Actor::Command), |s| {
                s.add_comment(&id, None, "z7mj1pxe")
            })
            .unwrap();
            let mut d = TaskDraft::from(&s.task(&id).unwrap());
            d.description = "c9rv4lnb".into();
            s.acting(by(&main, ai), |s| s.update_task(&id, &d)).unwrap();
            s.update_ai_bot(
                &main.id,
                &BotPatch {
                    name: Some("r0gs8dwi".into()),
                    ..Default::default()
                },
            )
            .unwrap();
            s.delete_ai_bot(&gone.id).unwrap();
            cx.notify();
            (id, main, helper, gone)
        })
    });
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| v.open_panel(&id, window, cx))
    })
    .unwrap();
    ui(cx, window, |_, _| {});

    let comments = store(cx, |s| s.comments(&id).unwrap());
    cx.update(|cx| {
        let v = view.read(cx);
        let shown: Vec<(String, String)> = comments
            .iter()
            .map(|c| {
                (
                    v.actor_name(&c.actor).unwrap_or_default(),
                    c.actor.badge().unwrap_or_default(),
                )
            })
            .collect();
        let mut shown = shown;
        shown.sort();
        assert_eq!(
            shown,
            [
                ("i5no2wtb".to_owned(), "コマンド".to_owned()),
                ("r0gs8dwi".to_owned(), String::new()),
                ("v8ce3jqo".to_owned(), "n6hy0rcu".to_owned()),
            ]
        );
        assert!(comments
            .iter()
            .any(|c| c.actor.bot_id() == Some(gone.id.as_str())));
        let detail = v.detail.as_ref().unwrap();
        let events: Vec<String> = v
            .timeline_events(detail, cx)
            .iter()
            .filter(|e| e.actor.bot_id().is_some())
            .map(|e| format!("{}|{}", v.actor_name(&e.actor).unwrap_or_default(), e.text))
            .collect();
        assert_eq!(events, ["r0gs8dwi|説明を追加しました"]);
        assert_ne!(helper.id, main.id);
    });
    let task = store(cx, |s| s.task(&id).unwrap());
    assert_eq!(task.updated_by.bot_id(), Some(main.id.as_str()));
    ui(cx, window, |window, _| {
        let stars: Vec<usize> = (0..comments.len())
            .filter(|ix| {
                window
                    .try_find(("comment-bot-main", *ix))
                    .is_some_and(|e| e.visible())
            })
            .collect();
        assert_eq!(stars.len(), 1, "{stars:?}");
        assert!(window.find(("updated-by-bot-main", 0usize)).visible());
        assert!(window.try_find(("created-by-bot-main", 0usize)).is_none());
    });
}

#[gpui_kit::test]
fn history_shows_who_changed_what(cx: &mut TestAppContext) {
    use malakt_core::history;
    use malakt_core::{Actor, TaskDraft};
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    let id = cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| {
                let draft = TaskDraft {
                    title: "した感じが".into(),
                    ..Default::default()
                };
                Ok(s.create_task(None, &draft)?.id)
            })
            .unwrap()
        })
    });
    let watch = Actor::ai("Claude", Some("GitHub の定期チェック"));
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let s = &mut db.store;
            let mut d = TaskDraft::from(&s.task(&id).unwrap());
            d.due = Some("2099-01-05".into());
            s.acting(watch.clone(), |s| s.update_task(&id, &d)).unwrap();
            d.description = "はまだ無いど".into();
            s.acting(Actor::agent("claude-code"), |s| s.update_task(&id, &d))
                .unwrap();
            s.acting(Actor::Reminders, |s| {
                s.set_task_status(&id, Status::Completed)
            })
            .unwrap();
            cx.notify();
        })
    });
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| v.open_panel(&id, window, cx))
    })
    .unwrap();
    ui(cx, window, |_, _| {});
    let task = store(cx, |s| s.task(&id).unwrap());
    assert_eq!(task.created_by, Actor::Me);
    assert_eq!(task.updated_by, Actor::Reminders);

    cx.update(|cx| {
        let v = view.read(cx);
        let detail = v.detail.as_ref().unwrap();
        let lines: Vec<String> = v
            .timeline_events(detail, cx)
            .iter()
            .map(|e| {
                format!(
                    "{}|{}|{}",
                    v.actor_name(&e.actor).unwrap_or_default(),
                    e.actor.badge().unwrap_or_default(),
                    e.text
                )
            })
            .collect();
        assert_eq!(
            lines,
            [
                "自分||このタスクを作成しました",
                "AI（Claude）|GitHub の定期チェック|期限を 2099/1/5 に設定しました",
                "claude-code|外部エージェント|説明を追加しました",
                "自分|リマインダー|完了にしました",
            ]
        );
        let entries = history::entries(&detail.changes);
        assert_eq!(entries.len(), 4);
        assert!(!history::misses_older(&entries));
    });

    ui(cx, window, |window, cx| window.click("history", cx));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::History));
    cx.update(|cx| view.update(cx, |v, cx| v.dismiss(cx)));
    ui(cx, window, |window, cx| {
        window.click(("event-history", 2usize), cx)
    });
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::History));

    let ids: Vec<String> = cx
        .update_window(window, |_, window, _| {
            ["history-1-0-after", "history-1-0-0-after"]
                .into_iter()
                .filter(|id| window.try_find(*id).is_some())
                .map(String::from)
                .collect()
        })
        .unwrap();
    let added = ids.first().expect("のは時々我々を捕えて煮て食").clone();
    let mut bounds = None;
    ui(cx, window, |window, _| {
        bounds = Some(
            window
                .find(gpui_kit::SharedString::from(added.clone()))
                .bounds(),
        )
    });
    let b = bounds.unwrap();
    cx.update_window(window, |_, window, cx| {
        let focus = view.read(cx).focus.clone();
        window.focus(&focus, cx)
    })
    .unwrap();
    {
        use gpui_kit::{point, Modifiers, MouseButton, VisualTestContext};
        let (from, to) = (
            point(b.left() + px(13.5), b.center().y),
            point(b.right() - px(2.), b.center().y),
        );
        let mut v = VisualTestContext::from_window(window, cx);
        v.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        v.update(|window, cx| window.render_frame(cx));
        v.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
        v.update(|window, cx| window.render_frame(cx));
        v.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
        v.run_until_parked();
    }
    ui(cx, window, |window, cx| window.press("secondary-c", cx));
    let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|i| i.text()));
    assert_eq!(copied.as_deref(), Some("はまだ無いど"));
}

#[gpui_kit::test]
fn repeat_is_chosen_in_place_and_makes_the_next_copy(cx: &mut TestAppContext) {
    start(cx);
    let task = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let draft = malakt_core::TaskDraft {
                title: "いた事だけは記".into(),
                due: Some("2099-11-30 10:00".into()),
                ..Default::default()
            };
            db.store.create_task(None, &draft).unwrap()
        })
    });
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
    let repeat = |cx: &mut TestAppContext| store(cx, |s| s.repeat(&task.id).unwrap());
    assert!(repeat(cx).is_none());

    ui(cx, window, |window, cx| window.click("task-repeat", cx));
    pick(cx, window, "毎週 月");
    let r = repeat(cx).unwrap();
    assert_eq!(r.rule.label(), "毎週 月");
    assert_eq!(r.next_at, "2099-12-07 00:00");
    ui(cx, window, |window, _| {
        assert!(window.find_by_label("繰り返し: 毎週 月").visible());
    });

    ui(cx, window, |window, cx| window.click("task-repeat", cx));
    pick(cx, window, "時刻");
    pick(cx, window, "9:00");
    assert_eq!(repeat(cx).unwrap().rule.label(), "毎週 月 9:00");
    assert_eq!(repeat(cx).unwrap().next_at, "2099-12-07 09:00");

    ui(cx, window, |window, cx| window.click("repeat-ai-add", cx));
    ui(cx, window, |window, cx| {
        window.input("捕えて煮て食うという話で", cx);
        window.press("shift-enter", cx);
        window.input("ある名前はまだ無いどこで", cx);
        window.press("enter", cx);
    });
    assert_eq!(
        repeat(cx).unwrap().ai,
        "捕えて煮て食うという話で\nある名前はまだ無いどこで"
    );
    ui(cx, window, |window, _| {
        assert!(window.find("repeat-ai-text").visible());
    });

    ui(cx, window, |window, cx| window.press("secondary-z", cx));
    assert_eq!(repeat(cx).unwrap().ai, "");

    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            assert!(db.sweep_repeats("2099-12-07 09:00"));
            cx.notify();
        })
    });
    cx.run_until_parked();
    let tasks = all_tasks(cx);
    assert_eq!(tasks.len(), 2);
    let copy = tasks.iter().find(|t| t.id != task.id).unwrap();
    assert_eq!(copy.due.as_deref(), Some("2099-12-07 10:00"));
    assert_eq!(copy.created_by, malakt_core::Actor::Repeat);
    assert!(repeat(cx).is_none());
    ui(cx, window, |window, _| {
        assert!(window.find_by_label("繰り返し: なし").visible());
    });
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_panel(&copy.id, window, cx))
    });
    ui(cx, window, |window, cx| window.click("task-repeat", cx));
    pick(cx, window, "なし");
    assert!(store(cx, |s| s.repeat(&copy.id).unwrap()).is_none());
}

#[gpui_kit::test]
fn estimate_is_typed_picked_and_counted_in_the_stats(cx: &mut TestAppContext) {
    use malakt_core::estimate::Estimate;
    start(cx);
    cx.update(|cx| malakt_mahoz::theme::set_overlay(false, cx).unwrap());
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        window.click("nav-all", cx);
        window.click("quick-add", cx);
        window.input("の掌に載せ", cx);
        window.press("enter", cx);
    });
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
    let estimate = |cx: &mut TestAppContext| all_tasks(cx)[0].estimate;
    let open_now = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).estimate_pick.is_some());
    let click = |cx: &mut TestAppContext, id: &'static str| {
        ui(cx, window, |window, cx| window.click(id, cx));
    };

    click(cx, "estimate-value");
    assert!(open_now(cx));
    ui(cx, window, |window, cx| {
        window.input("1日3時間", cx);
        window.press("enter", cx);
    });
    assert_eq!(estimate(cx), Some(Estimate::new(0, 1, 3, 0)));
    assert!(!open_now(cx));

    click(cx, "estimate-value");
    ui(cx, window, |window, cx| {
        window.press("secondary-a", cx);
        window.input("なかった", cx);
        window.press("enter", cx);
    });
    assert!(open_now(cx));
    assert_eq!(estimate(cx), Some(Estimate::new(0, 1, 3, 0)));
    ui(cx, window, |window, cx| window.press("escape", cx));
    assert!(!open_now(cx));

    click(cx, "estimate-value");
    ui(cx, window, |window, cx| {
        window.click(("estimate-chip", 1usize), cx)
    });
    assert_eq!(estimate(cx), Some(Estimate::new(0, 0, 0, 30)));
    assert!(open_now(cx));
    click(cx, "estimate-hours-plus");
    click(cx, "estimate-hours-plus");
    click(cx, "estimate-minutes-minus");
    assert_eq!(estimate(cx), Some(Estimate::new(0, 0, 2, 15)));
    click(cx, "estimate-clear");
    assert_eq!(estimate(cx), None);
    assert!(!open_now(cx));
    click(cx, "estimate-value");
    click(cx, "estimate-hours-plus");
    assert_eq!(estimate(cx), Some(Estimate::new(0, 0, 1, 0)));
    ui(cx, window, |window, cx| window.press("escape", cx));

    let id = all_tasks(cx)[0].id.clone();
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.set_status(&id, malakt_core::Status::InProcess, cx);
            v.set_status(&id, malakt_core::Status::Completed, cx);
        })
    });
    cx.run_until_parked();
    let task = all_tasks(cx).remove(0);
    assert!(task.started_at.is_some());
    ui(cx, window, |window, _| {
        assert!(window.try_find("elapsed-value").is_some());
        assert!(window.try_find("elapsed-meter").is_some());
    });
    click(cx, "open-stats");
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.modal, malakt_mahoz::state::Modal::Stats(None));
        let stats = v.stats_view.as_ref().unwrap();
        assert_eq!(stats.total.done, 1);
        assert_eq!(stats.total.estimated, 1);
        assert_eq!(stats.total.within, 1);
        let charts = &stats.charts;
        assert_eq!(charts.trend.len(), 30);
        assert_eq!(charts.trend.last().unwrap().within, 1);
        assert_eq!(charts.spread[0].within, 1);
        assert_eq!(charts.ratio[0].within, 1);
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find("stats-done").is_some());
        assert!(window.try_find("stats-charts").is_some());
        assert!(window.try_find(("stats-trend", 29usize)).is_some());
        assert!(window.try_find(("stats-ratio", 0usize)).is_some());
    });
}

fn caldav(
    cx: &mut TestAppContext,
    refuse: Option<&'static str>,
) -> (
    malakt_caldav::memory::Shared,
    std::sync::Arc<malakt_mahoz::caldav::MemorySecrets>,
) {
    let (caldav, server, secrets) = fake_caldav(refuse);
    cx.update(|cx| malakt_mahoz::caldav::connect(caldav, cx));
    (server, secrets)
}

fn fake_caldav(
    refuse: Option<&'static str>,
) -> (
    malakt_mahoz::caldav::CalDav,
    malakt_caldav::memory::Shared,
    std::sync::Arc<malakt_mahoz::caldav::MemorySecrets>,
) {
    use malakt_caldav::http::{Discovery, Found};
    use malakt_mahoz::caldav::{CalDav, MemorySecrets};
    let server = malakt_caldav::memory::Shared::new(malakt_caldav::memory::Memory::new());
    let secrets = std::sync::Arc::new(MemorySecrets::default());
    let connect_to = server.clone();
    let caldav = CalDav {
        secrets: secrets.clone(),
        discover: std::sync::Arc::new(move |url, user, password| match refuse {
            Some(reason) => Err(reason.into()),
            None => {
                assert_eq!(
                    (url, user, password),
                    ("https://dav.ij8nrifm.example/", "me", "pw")
                );
                Ok(Discovery {
                    base: "https://dav.ij8nrifm.example/dav/".into(),
                    addresses: vec!["https://id.ij8nrifm.example/users/me".into()],
                    calendars: vec![Found {
                        href: "/dav/cal/".into(),
                        name: "という話である".into(),
                        read_only: false,
                    }],
                    user: None,
                })
            }
        }),
        connect: std::sync::Arc::new(move |_, _, _| Box::new(connect_to.clone())),
    };
    (caldav, server, secrets)
}

fn pick_sync_provider(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    view: &Entity<MainView>,
    provider: &'static str,
) {
    ui(cx, window, |window, cx| window.click("open-settings", cx));
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.show_appearance_section(malakt_mahoz::state::CustomizeSection::Sync, window, cx)
        })
    });
    ui(cx, window, |window, cx| window.click("caldav-add", cx));
    ui(cx, window, |window, cx| window.click(provider, cx));
}

fn fill_caldav_form(cx: &mut TestAppContext, window: AnyWindowHandle, view: &Entity<MainView>) {
    pick_sync_provider(cx, window, view, "caldav-pick-other");
    ui(cx, window, |window, cx| {
        window.input("dav.ij8nrifm.example/", cx)
    });
    ui(cx, window, |window, cx| window.click("caldav-user", cx));
    ui(cx, window, |window, cx| window.input("me", cx));
    ui(cx, window, |window, cx| window.click("caldav-password", cx));
    ui(cx, window, |window, cx| window.input("pw", cx));
    ui(cx, window, |window, cx| window.click("caldav-name", cx));
    ui(cx, window, |window, cx| {
        window.input("チーム", cx);
        window.press("enter", cx);
    });
    cx.run_until_parked();
}

fn add_caldav_account(cx: &mut TestAppContext, window: AnyWindowHandle, view: &Entity<MainView>) {
    fill_caldav_form(cx, window, view);
    ui(cx, window, |window, _| {
        assert!(window.find(("caldav-new-on", 0usize)).visible());
    });
    ui(cx, window, |window, cx| window.click("caldav-finish", cx));
    cx.run_until_parked();
    wait_sub_closed(cx, window);
}

fn wait_sub_closed(cx: &mut TestAppContext, window: AnyWindowHandle) {
    std::thread::sleep(std::time::Duration::from_millis(200));
    ui(cx, window, |_, _| {});
}

#[gpui_kit::test]
fn a_sync_reads_and_saves_through_a_connection_of_its_own(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    cx.update(|cx| malakt_mahoz::init(Store::open(&path).unwrap(), cx));
    let (server, _secrets) = caldav(cx, None);
    server.lock().edit(
        "/dav/cal/r1.ics",
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Other//EN\r\nBEGIN:VTODO\r\nUID:r1\r\n\
         SUMMARY:である吾輩は猫\r\nSTATUS:NEEDS-ACTION\r\nEND:VTODO\r\nEND:VCALENDAR\r\n",
    );
    let (window, view) = open(cx, wide());
    cx.run_until_parked();
    add_caldav_account(cx, window, &view);
    let account = store(cx, |s| s.caldav_accounts().unwrap()).remove(0);
    cx.update(|cx| db::shared(cx).update(cx, |db, _| db.changed_outside()));
    assert!(!cx.update(|cx| db::shared(cx).update(cx, |db, _| db.changed_outside())));

    let task = tasks_here(cx)
        .iter()
        .find(|t| t.title == "である吾輩は猫")
        .cloned()
        .expect("サーバーのタスク");
    server.lock().edit(
        "/dav/cal/r1.ics",
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Other//EN\r\nBEGIN:VTODO\r\nUID:r1\r\n\
         SUMMARY:名前はまだ無い\r\nSTATUS:NEEDS-ACTION\r\nEND:VTODO\r\nEND:VCALENDAR\r\n",
    );
    cx.update(|cx| {
        malakt_mahoz::caldav::shared(cx).update(cx, |s, cx| s.request(&account.id, true, cx))
    });
    cx.run_until_parked();
    assert_eq!(task_here(cx, &task.id).title, "名前はまだ無い");
    assert!(cx.update(|cx| db::shared(cx).update(cx, |db, _| db.changed_outside())));
}

#[gpui_kit::test]
fn caldav_calendar_syncs_with_a_workspace(cx: &mut TestAppContext) {
    start(cx);
    let (server, secrets) = caldav(cx, None);
    server.lock().edit(
        "/dav/cal/r1.ics",
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Other//EN\r\nBEGIN:VTODO\r\nUID:r1\r\n\
         SUMMARY:である吾輩は猫\r\nDESCRIPTION:載せられてぷ\\n\\nhttps://tasks.ij8nrifm.example/t/r1\r\n\
         ESTIMATED-DURATION:PT1H30M\r\nSTATUS:NEEDS-ACTION\r\nEND:VTODO\r\nEND:VCALENDAR\r\n",
    );
    let (window, view) = open(cx, wide());
    cx.run_until_parked();
    assert!(server.lock().calls.is_empty());

    add_caldav_account(cx, window, &view);
    let accounts = store(cx, |s| s.caldav_accounts().unwrap());
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].label(), "チーム");
    ui(cx, window, |window, _| {
        assert!(window.try_find("caldav-name").is_none());
        assert!(window.find(("caldav-account", 0usize)).visible());
    });
    use malakt_mahoz::caldav::Secrets;
    assert_eq!(secrets.get(&accounts[0].id).unwrap().as_deref(), Some("pw"));

    let workspaces = store(cx, |s| s.workspaces().unwrap());
    let parent = workspaces
        .iter()
        .find(|w| w.name == "チーム")
        .expect("アカウントの名前のワークスペース");
    assert_eq!(parent.parent_id, None);
    let w = workspaces
        .iter()
        .find(|w| w.name == "という話である")
        .expect("カレンダーの名前のワークスペース")
        .clone();
    assert_eq!(w.parent_id.as_ref(), Some(&parent.id));
    let task = store(cx, |s| {
        s.tasks(w.id.as_str(), &TaskFilter::default()).unwrap()
    })
    .into_iter()
    .find(|t| t.title == "である吾輩は猫")
    .expect("サーバーのタスク");
    assert_eq!(task.description, "載せられてぷ");
    assert_eq!(
        task.urls,
        vec!["https://tasks.ij8nrifm.example/t/r1".to_owned()]
    );
    assert_eq!(
        task.estimate,
        Some(malakt_core::estimate::Estimate::new(0, 0, 1, 30))
    );

    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| {
                s.add_task_in(Some(&w.id), "て煮て食うとい").map(|_| ())
            })
        })
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    cx.run_until_parked();
    assert!(server
        .lock()
        .objects
        .values()
        .any(|(_, ics)| ics.contains("SUMMARY:て煮て食うとい")));
    cx.update(|cx| assert!(view.read(cx).error.is_none()));

    ui(cx, window, |window, cx| {
        window.click(("caldav-remove", 0usize), cx)
    });
    ui(cx, window, |window, _| {
        assert!(window.find("account-remove-yes").visible())
    });
    assert_eq!(store(cx, |s| s.caldav_accounts().unwrap()).len(), 1);
    ui(cx, window, |window, cx| {
        window.click("account-remove-no", cx)
    });
    wait_sub_closed(cx, window);
    assert_eq!(store(cx, |s| s.caldav_accounts().unwrap()).len(), 1);
    assert_eq!(server.lock().objects.len(), 2);
    ui(cx, window, |window, cx| {
        window.click(("caldav-remove", 0usize), cx)
    });
    ui(cx, window, |window, cx| {
        window.click("account-remove-yes", cx)
    });
    assert!(store(cx, |s| s.caldav_accounts().unwrap()).is_empty());
    assert_eq!(secrets.get(&accounts[0].id).unwrap(), None);
    assert_eq!(
        store(cx, |s| s
            .tasks(w.id.as_str(), &TaskFilter::default())
            .unwrap())
        .len(),
        2
    );
    assert_eq!(server.lock().objects.len(), 2);
}

#[gpui_kit::test]
fn caldav_account_that_fails_is_not_added(cx: &mut TestAppContext) {
    start(cx);
    caldav(cx, Some("ユーザー名かパスワードが違います"));
    let (window, view) = open(cx, wide());
    cx.run_until_parked();
    fill_caldav_form(cx, window, &view);
    assert!(store(cx, |s| s.caldav_accounts().unwrap()).is_empty());
    ui(cx, window, |window, _| {
        assert!(window.find("caldav-add-error").visible());
        assert!(window.find("caldav-url").visible());
    });
    ui(cx, window, |window, cx| window.click("caldav-cancel", cx));
    ui(cx, window, |window, _| {
        assert!(window.try_find("caldav-url").is_none())
    });
    wait_sub_closed(cx, window);
    ui(cx, window, |window, cx| window.click("caldav-add", cx));
    ui(cx, window, |window, _| {
        assert!(window.find("caldav-pick-other").visible());
        assert!(window.try_find("caldav-add-error").is_none());
    });
}

#[gpui_kit::test]
fn caldav_account_closed_while_connecting_is_not_added(cx: &mut TestAppContext) {
    start(cx);
    caldav(cx, None);
    let (window, view) = open(cx, wide());
    cx.run_until_parked();
    pick_sync_provider(cx, window, &view, "caldav-pick-other");
    ui(cx, window, |window, cx| {
        window.input("dav.ij8nrifm.example/", cx)
    });
    ui(cx, window, |window, cx| window.click("caldav-user", cx));
    ui(cx, window, |window, cx| window.input("me", cx));
    ui(cx, window, |window, cx| window.click("caldav-password", cx));
    ui(cx, window, |window, cx| {
        window.input("pw", cx);
        window.press("enter", cx);
        window.press("escape", cx);
    });
    cx.run_until_parked();
    assert!(store(cx, |s| s.caldav_accounts().unwrap()).is_empty());
    ui(cx, window, |window, _| {
        assert!(window.try_find("caldav-url").is_none());
        assert!(window.find("caldav-add").visible());
    });
}

#[gpui_kit::test]
fn caldav_calendars_are_checked_on_and_off(cx: &mut TestAppContext) {
    start(cx);
    let (server, _) = caldav(cx, None);
    let (window, view) = open(cx, wide());
    cx.run_until_parked();
    fill_caldav_form(cx, window, &view);
    ui(cx, window, |window, cx| {
        window.click(("caldav-new-on", 0usize), cx)
    });
    ui(cx, window, |window, cx| window.click("caldav-finish", cx));
    cx.run_until_parked();
    wait_sub_closed(cx, window);
    assert_eq!(store(cx, |s| s.caldav_accounts().unwrap()).len(), 1);
    assert!(store(cx, |s| s.workspaces().unwrap()).is_empty());
    assert!(server.lock().calls.is_empty());
    ui(cx, window, |window, _| {
        assert!(window.try_find(("caldav-link", 0usize)).is_none())
    });

    ui(cx, window, |window, cx| {
        window.click(("caldav-on", 0usize), cx)
    });
    cx.run_until_parked();
    let first = store(cx, |s| s.workspaces().unwrap());
    assert_eq!(first.len(), 2);
    let parent = first
        .iter()
        .find(|w| w.name == "チーム")
        .unwrap()
        .id
        .clone();
    assert!(!server.lock().calls.is_empty());
    ui(cx, window, |window, _| {
        assert!(window.find(("caldav-link", 0usize)).visible())
    });

    ui(cx, window, |window, cx| {
        window.click(("caldav-on", 0usize), cx)
    });
    cx.run_until_parked();
    let cals = store(cx, |s| {
        let a = s.caldav_accounts().unwrap().remove(0);
        s.caldav_calendars(&a.id).unwrap()
    });
    assert_eq!(cals[0].workspace_id, None);
    ui(cx, window, |window, _| {
        assert!(window.try_find(("caldav-link", 0usize)).is_none())
    });

    ui(cx, window, |window, cx| {
        window.click(("caldav-on", 0usize), cx)
    });
    cx.run_until_parked();
    let all = store(cx, |s| s.workspaces().unwrap());
    assert_eq!(all.len(), 2);
    let child = all
        .iter()
        .find(|w| w.parent_id.as_ref() == Some(&parent))
        .unwrap()
        .id
        .clone();
    let cals = store(cx, |s| {
        let a = s.caldav_accounts().unwrap().remove(0);
        s.caldav_calendars(&a.id).unwrap()
    });
    assert_eq!(cals[0].workspace_id.as_ref(), Some(&child));
    ui(cx, window, |window, cx| {
        window.click(("caldav-link", 0usize), cx)
    });
    pick(cx, window, "新しいワークスペース");
    let all = store(cx, |s| s.workspaces().unwrap());
    assert_eq!(all.iter().filter(|w| w.name == "チーム").count(), 1);
    assert_eq!(
        all.iter()
            .filter(|w| w.parent_id.as_ref() == Some(&parent))
            .count(),
        2
    );
    ui(cx, window, |window, cx| {
        window.click(("caldav-link", 0usize), cx)
    });
    pick(cx, window, "接続しない");
    let cals = store(cx, |s| {
        let a = s.caldav_accounts().unwrap().remove(0);
        s.caldav_calendars(&a.id).unwrap()
    });
    assert_eq!(cals[0].workspace_id, None);
}

#[gpui_kit::test]
fn caldav_provider_with_a_known_server_skips_the_server_field(cx: &mut TestAppContext) {
    start(cx);
    let tried = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let seen = tried.clone();
    cx.update(|cx| {
        cx.set_global(malakt_mahoz::caldav::CalDav {
            secrets: std::sync::Arc::new(malakt_mahoz::caldav::MemorySecrets::default()),
            discover: std::sync::Arc::new(move |url, _, _| {
                seen.lock().unwrap().push(url.to_owned());
                Err("ユーザー名かパスワードが違います".into())
            }),
            connect: std::sync::Arc::new(|_, _, _| {
                Box::new(malakt_caldav::memory::Shared::new(
                    malakt_caldav::memory::Memory::new(),
                ))
            }),
        })
    });
    let (window, view) = open(cx, wide());
    cx.run_until_parked();
    ui(cx, window, |window, cx| window.click("open-settings", cx));
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.show_appearance_section(malakt_mahoz::state::CustomizeSection::Sync, window, cx)
        })
    });
    ui(cx, window, |window, cx| window.click("caldav-add", cx));
    ui(cx, window, |window, _| {
        assert!(window.try_find("caldav-pick-reminders").is_none());
        assert!(window.find("caldav-pick-nextcloud").visible());
    });
    ui(cx, window, |window, cx| {
        window.click("caldav-pick-fastmail", cx)
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find("caldav-url").is_none());
        assert!(window.find("caldav-user").visible());
    });
    ui(cx, window, |window, cx| window.click("caldav-connect", cx));
    ui(cx, window, |window, _| {
        assert!(window.find("caldav-add-error").visible());
    });
    assert!(tried.lock().unwrap().is_empty());
    ui(cx, window, |window, cx| {
        window.input("me@ij8nrifm.example", cx)
    });
    ui(cx, window, |window, cx| window.click("caldav-password", cx));
    ui(cx, window, |window, cx| {
        window.input("app-pw", cx);
        window.press("enter", cx);
    });
    cx.run_until_parked();
    assert_eq!(
        *tried.lock().unwrap(),
        ["https://caldav.fastmail.com/".to_owned()]
    );
}

fn wait_for(cx: &mut TestAppContext, mut done: impl FnMut(&mut TestAppContext) -> bool) {
    for _ in 0..400 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(5));
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    panic!("て人間というものを見たし");
}

#[gpui_kit::test]
fn plugins_are_approved_then_run_from_the_right_click_menu(cx: &mut TestAppContext) {
    use malakt_mahoz::plugins;
    use malakt_mahoz::state::{CustomizeSection, SubModal};
    start(cx);
    let root = tempfile::tempdir().unwrap();
    let example = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/plugins/task-markdown");
    let dir = root.path().join("task-markdown");
    std::fs::create_dir(&dir).unwrap();
    for file in ["plugin.toml", "plugin.wasm"] {
        std::fs::copy(example.join(file), dir.join(file)).unwrap();
    }
    let folders = serde_json::to_string(&[root.path().display().to_string()]).unwrap();
    let (ws, task) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let s = &mut db.store;
            s.set_setting(plugins::SETTING_DEFAULT, Some("off"))
                .unwrap();
            s.set_setting(plugins::SETTING_DIRS, Some(&folders))
                .unwrap();
            let ws = s.create_workspace(None, "じが").unwrap();
            let task = s
                .create_task(
                    Some(&ws.id),
                    &malakt_core::TaskDraft {
                        title: "ここで始め".into(),
                        ..Default::default()
                    },
                )
                .unwrap();
            s.create_task(
                Some(&ws.id),
                &malakt_core::TaskDraft {
                    title: "いと".into(),
                    parent_id: Some(task.id.clone()),
                    ..Default::default()
                },
            )
            .unwrap();
            (ws, task)
        })
    });
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.open_appearance(window, cx);
            v.show_appearance_section(CustomizeSection::Plugins, window, cx);
        })
    });
    let state = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let p = plugins::get(cx);
            p.plugin("task-markdown").map(|found| p.state(found))
        })
    };
    assert_eq!(state(cx), Some(plugins::State::Off));
    ui(cx, window, |window, _| {
        assert!(window.try_find(("plugin", 0usize)).is_some());
        assert!(window.try_find(("plugin", 1usize)).is_none());
    });

    ui(cx, window, |window, cx| {
        window.click(("plugin-switch", 0usize), cx)
    });
    cx.update(|cx| assert_eq!(view.read(cx).sub_modal, Some(SubModal::EnablePlugin)));
    ui(cx, window, |window, _| {
        assert!(window.try_find(("plugin-permission", 0usize)).is_some());
        assert!(window.try_find(("plugin-permission", 1usize)).is_none());
        assert!(window.try_find(("plugin-command", 1usize)).is_some());
        assert!(window.try_find(("plugin-field-line", 0usize)).is_some());
        assert!(window.try_find(("plugin-column-line", 0usize)).is_some());
        assert!(window.try_find(("plugin-tool-line", 0usize)).is_some());
    });
    ui(cx, window, |window, cx| {
        window.click("plugin-approve-cancel", cx)
    });
    assert_eq!(state(cx), Some(plugins::State::Off));

    enable_lock(cx);
    let asked = passkey(cx, Ok(()));
    ui(cx, window, |window, cx| {
        window.click(("plugin-switch", 0usize), cx)
    });
    ui(cx, window, |window, cx| window.click("plugin-approve", cx));
    cx.run_until_parked();
    assert_eq!(
        *asked.lock().unwrap(),
        ["プラグイン「Markdown でコピー」を有効にする"]
    );
    assert_eq!(state(cx), Some(plugins::State::On));
    cx.update(|cx| assert_eq!(view.read(cx).sub_modal, None));

    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.close_top_dialog(window, cx));
    });
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    let right_click = |cx: &mut TestAppContext, id: gpui_kit::ElementId| {
        let mut at = None;
        ui(cx, window, |window, _| {
            at = Some(window.try_find(id).unwrap().bounds().center());
        });
        let mut v = gpui_kit::VisualTestContext::from_window(window, cx);
        v.simulate_mouse_down(at.unwrap(), MouseButton::Right, Modifiers::default());
        v.simulate_mouse_up(at.unwrap(), MouseButton::Right, Modifiers::default());
        v.run_until_parked();
    };
    let row_of = |cx: &mut TestAppContext, title: &str| {
        cx.update(|cx| {
            let v = view.read(cx);
            v.visible
                .iter()
                .position(|&i| v.tasks[i].title == title)
                .unwrap()
        })
    };
    let clipboard =
        |cx: &mut TestAppContext| cx.update(|cx| cx.read_from_clipboard().and_then(|i| i.text()));
    let ix = row_of(cx, &task.title);
    right_click(cx, ("title", ix).into());
    pick(cx, window, "Markdown でコピー");
    wait_for(cx, |cx| clipboard(cx).is_some());
    assert_eq!(
        clipboard(cx).as_deref(),
        Some("- [ ] ここで始め\n  - [ ] いと")
    );
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.notice.as_deref(), Some("2 行をコピーしました"));
        assert_eq!(v.error, None);
    });

    cx.update(|cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(String::new())));
    let ws_ix = cx.update(|cx| {
        view.read(cx)
            .workspaces
            .iter()
            .position(|w| w.id == ws.id)
            .unwrap()
    });
    right_click(cx, ("ws", ws_ix).into());
    pick(cx, window, "未完了のタスクを Markdown でコピー");
    wait_for(cx, |cx| clipboard(cx).is_some_and(|t| !t.is_empty()));
    assert!(clipboard(cx).unwrap().contains("- [ ] ここで始め"));

    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            let list = v
                .run_ai_tool("list_plugins", &serde_json::json!({}), window, cx)
                .unwrap();
            assert!(list.contains("\"state\":\"on\""), "{list}");
            let args = serde_json::json!({"plugin_id": "task-markdown", "enabled": false});
            v.run_ai_tool("set_plugin_enabled", &args, window, cx)
                .unwrap();
        })
    });
    assert_eq!(state(cx), Some(plugins::State::Off));
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            let args = serde_json::json!({"plugin_id": "task-markdown", "enabled": true});
            v.run_ai_tool("set_plugin_enabled", &args, window, cx)
                .unwrap();
        })
    });
    cx.update(|cx| {
        assert_eq!(view.read(cx).modal, Modal::Appearance);
        assert_eq!(view.read(cx).sub_modal, Some(SubModal::EnablePlugin));
    });
    assert_eq!(state(cx), Some(plugins::State::Off));
    ui(cx, window, |window, cx| window.click("plugin-approve", cx));
    cx.run_until_parked();
    assert_eq!(state(cx), Some(plugins::State::On));

    std::fs::write(dir.join("plugin.wasm"), b"\0asm\x01\0\0\0").unwrap();
    cx.update(plugins::refresh);
    assert_eq!(state(cx), Some(plugins::State::Changed));
    let ix = row_of(cx, &task.title);
    right_click(cx, ("title", ix).into());
    ui(cx, window, |window, _| {
        assert!(window.try_find_by_label("Markdown でコピー").is_none());
    });
}

#[gpui_kit::test]
fn plugin_settings_fields_and_columns(cx: &mut TestAppContext) {
    use malakt_mahoz::state::{CustomizeSection, SubModal};
    use malakt_mahoz::{plugin_views, plugins};
    start(cx);
    let root = tempfile::tempdir().unwrap();
    let example = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/plugins/task-markdown");
    for id in ["task-markdown", "task-markdown-2"] {
        let dir = root.path().join(id);
        std::fs::create_dir(&dir).unwrap();
        std::fs::copy(example.join("plugin.wasm"), dir.join("plugin.wasm")).unwrap();
        let toml = std::fs::read_to_string(example.join("plugin.toml"))
            .unwrap()
            .replace("id = \"task-markdown\"", &format!("id = \"{id}\""));
        std::fs::write(dir.join("plugin.toml"), toml).unwrap();
    }
    let folders = serde_json::to_string(&[root.path().display().to_string()]).unwrap();
    let task = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let s = &mut db.store;
            s.set_setting(plugins::SETTING_DEFAULT, Some("off"))
                .unwrap();
            s.set_setting(plugins::SETTING_DIRS, Some(&folders))
                .unwrap();
            let task = s
                .create_task(
                    None,
                    &malakt_core::TaskDraft {
                        title: "ここで始め".into(),
                        ..Default::default()
                    },
                )
                .unwrap();
            for (title, status) in [("いと", Status::Completed), ("画像", Status::NeedsAction)]
            {
                s.create_task(
                    None,
                    &malakt_core::TaskDraft {
                        title: title.into(),
                        status,
                        parent_id: Some(task.id.clone()),
                        ..Default::default()
                    },
                )
                .unwrap();
            }
            task
        })
    });
    cx.update(|cx| {
        plugins::refresh(cx);
        let approved: serde_json::Map<String, serde_json::Value> = plugins::get(cx)
            .found
            .plugins
            .iter()
            .map(|p| {
                (
                    p.manifest.id.clone(),
                    serde_json::json!({"hash": p.hash, "permissions": ["read"]}),
                )
            })
            .collect();
        assert_eq!(approved.len(), 2);
        db::shared(cx).update(cx, |db, _| {
            db.store
                .set_setting(
                    plugins::SETTING_APPROVED,
                    Some(&serde_json::Value::Object(approved).to_string()),
                )
                .unwrap();
        });
        plugins::refresh(cx);
    });
    let (window, view) = open(cx, win(1600., 800.));
    ui(cx, window, |window, cx| window.click("nav-all", cx));

    let cell = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).plugin_cell(0, &task.id, cx));
    wait_for(cx, |cx| cell(cx).is_some());
    assert_eq!(cell(cx).as_deref(), Some("1/2"));
    ui(cx, window, |window, _| {
        assert!(window.try_find(("plugin-col-head", 0usize)).is_some());
        assert!(window
            .try_find(gpui_kit::SharedString::from(format!(
                "plugin-cell-0-{}",
                task.id
            )))
            .is_some());
    });

    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_panel(&task.id, window, cx))
    });
    let field = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            view.read(cx)
                .plugin_fields(cx)
                .into_iter()
                .map(|(title, text)| (title, text.unwrap()))
                .collect::<Vec<_>>()
        })
    };
    wait_for(cx, |cx| field(cx).len() == 2);
    assert_eq!(
        field(cx)[0],
        (
            "サブタスクの進み具合".to_owned(),
            "■■■■■□□□□□ **1 / 2** 件が完了".to_owned()
        )
    );
    ui(cx, window, |window, _| {
        assert!(window.try_find(("plugin-field", 0usize)).is_some());
    });
    let sub = cx.update(|cx| {
        db::shared(cx)
            .read(cx)
            .store
            .subtasks(&task.id)
            .unwrap()
            .into_iter()
            .find(|t| t.title == "画像")
            .unwrap()
    });
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store
                .set_task_status(&sub.id, Status::Completed)
                .unwrap();
            cx.notify();
        })
    });
    wait_for(cx, |cx| cell(cx).as_deref() == Some("2/2"));
    wait_for(cx, |cx| {
        field(cx)
            .first()
            .is_some_and(|(_, t)| t == "■■■■■■■■■■ **2 / 2** 件が完了")
    });

    let saved = |cx: &mut TestAppContext, id: &str| {
        cx.update(|cx| {
            db::shared(cx)
                .read(cx)
                .store
                .setting(&plugin_views::values_key(id))
                .unwrap()
        })
    };
    let ix = cx.update(|cx| {
        plugins::get(cx)
            .found
            .plugins
            .iter()
            .position(|p| p.manifest.id == "task-markdown")
            .unwrap()
    });
    let open_settings = |cx: &mut TestAppContext| {
        ui(cx, window, |window, cx| {
            view.update(cx, |v, cx| {
                if v.modal != Modal::Appearance {
                    v.open_appearance(window, cx);
                }
                v.show_appearance_section(CustomizeSection::Plugins, window, cx);
            })
        });
        ui(cx, window, |window, cx| {
            window.click(("plugin-settings", ix), cx)
        });
        cx.update(|cx| assert_eq!(view.read(cx).sub_modal, Some(SubModal::PluginSettings)));
    };
    let close_settings = |cx: &mut TestAppContext| {
        ui(cx, window, |window, cx| window.press("escape", cx));
        cx.update(|cx| assert_eq!(view.read(cx).sub_modal, None));
    };
    open_settings(cx);
    ui(cx, window, |window, _| {
        for row in 0..3usize {
            assert!(window.try_find(("plugin-setting", row)).is_some());
        }
        assert!(window.try_find(("plugin-setting-toggle", 0usize)).is_some());
        assert!(window.try_find(("plugin-setting-text", 1usize)).is_some());
        assert!(window.try_find(("plugin-setting-select", 2usize)).is_some());
    });
    close_settings(cx);
    assert_eq!(saved(cx, "task-markdown"), None);

    open_settings(cx);
    ui(cx, window, |window, cx| {
        window.click(("plugin-setting-toggle", 0usize), cx)
    });
    ui(cx, window, |window, cx| {
        window.click(("plugin-setting-select", 2usize), cx)
    });
    pick(cx, window, "●○");
    ui(cx, window, |window, cx| {
        window.click(("plugin-setting-text", 1usize), cx);
        window.input("たしかも", cx);
    });
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            let args = serde_json::json!({"plugin_id": "task-markdown", "setting_id": "due", "value": "true"});
            v.run_ai_tool("set_plugin_setting", &args, window, cx)
                .unwrap();
        })
    });
    ui(cx, window, |window, cx| window.press("enter", cx));
    let values = |cx: &mut TestAppContext| -> serde_json::Value {
        serde_json::from_str(&saved(cx, "task-markdown").unwrap()).unwrap()
    };
    assert_eq!(
        values(cx),
        serde_json::json!({"due": true, "bar": "●○", "heading": "たしかも"})
    );
    close_settings(cx);
    open_settings(cx);
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).plugin_setting_text("heading", cx).as_deref(),
            Some("たしかも")
        );
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find_by_label("●○").is_some());
    });
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            let args = serde_json::json!({"plugin_id": "task-markdown", "setting_id": "heading", "value": "て人間と"});
            v.run_ai_tool("set_plugin_setting", &args, window, cx)
                .unwrap();
        })
    });
    close_settings(cx);
    assert_eq!(values(cx)["heading"], "て人間と");
    wait_for(cx, |cx| {
        field(cx)
            .first()
            .is_some_and(|(_, t)| t == "●●●●●●●●●● **2 / 2** 件が完了")
    });
    assert_eq!(saved(cx, "task-markdown-2"), None);
    assert_eq!(field(cx)[1].1, "■■■■■■■■■■ **2 / 2** 件が完了");

    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            let args = serde_json::json!({"plugin_id": "task-markdown", "setting_id": "bar", "value": "▲△"});
            let error = v
                .run_ai_tool("set_plugin_setting", &args, window, cx)
                .unwrap_err();
            assert!(error.contains("■□・●○ のどれかにしてください"), "{error}");
        })
    });
    assert_eq!(values(cx)["bar"], "●○");
}

#[gpui_kit::test]
fn the_over_estimate_filter_follows_the_clock(cx: &mut TestAppContext) {
    use malakt_core::estimate::Estimate;
    use malakt_core::timing::{Basis, EndBasis, StartBasis};
    start(cx);
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store
                .set_time_basis_standard(Basis::new(StartBasis::InProcess, EndBasis::Completed))
                .unwrap();
        })
    });
    let (window, view) = open(cx, wide());
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            cx.notify();
            let draft = malakt_core::TaskDraft {
                title: "Lorem ipsum".into(),
                status: Status::InProcess,
                estimate: Some(Estimate::new(0, 0, 1, 0)),
                ..Default::default()
            };
            db.store.create_task(None, &draft).unwrap();
        })
    });
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    cx.run_until_parked();
    let shown = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).visible.len());
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.query.time = Some(malakt_core::view::TimeFilter::Over);
            v.refilter();
            cx.notify();
        })
    });
    assert_eq!(shown(cx), 0);
    cx.update(|cx| {
        view.update(cx, |v, _| {
            let mut tasks = (*v.tasks).clone();
            std::sync::Arc::make_mut(&mut tasks[0]).started_at =
                Some(malakt_core::now_ms() - 2 * 3_600_000);
            v.tasks = std::sync::Arc::new(tasks);
        })
    });
    assert_eq!(shown(cx), 0);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(61));
    cx.run_until_parked();
    assert_eq!(shown(cx), 1);
}

#[gpui_kit::test]
fn pr_times_become_the_elapsed_basis(cx: &mut TestAppContext) {
    use malakt_ai::github::PrTimes;
    use malakt_mahoz::pr_times::{self, ReadError};
    use std::sync::{Arc, Mutex};
    const H: i64 = 3_600_000;
    start(cx);
    let now = malakt_core::now_ms();
    let merged: Arc<Mutex<Option<i64>>> = Arc::new(Mutex::new(None));
    let reads: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    {
        let (merged, reads) = (merged.clone(), reads.clone());
        cx.update(|cx| {
            pr_times::set_reader(
                Arc::new(move |url: &str| {
                    reads.lock().unwrap().push(url.to_owned());
                    if url.ends_with("/404") {
                        return Err(ReadError::Failed(
                            "Could not resolve to a PullRequest".into(),
                        ));
                    }
                    Ok(PrTimes {
                        opened: now - 3 * H,
                        reviewed: Some(now - 2 * H),
                        merged: *merged.lock().unwrap(),
                    })
                }),
                cx,
            )
        });
    }
    let (window, view) = open(cx, wide());
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            cx.notify();
            let draft = malakt_core::TaskDraft {
                title: "Lorem ipsum".into(),
                status: Status::InProcess,
                urls: vec!["https://github.com/o/r/pull/7".into()],
                ..Default::default()
            };
            db.store.create_task(None, &draft).unwrap();
        })
    });
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
    let task_span = |cx: &mut TestAppContext| {
        let task = all_tasks(cx).remove(0);
        cx.update(|cx| view.read(cx).task_span(&task))
    };

    cx.run_until_parked();
    assert!(reads.lock().unwrap().is_empty());
    ui(cx, window, |window, cx| window.click("elapsed-basis", cx));
    pick(cx, window, "PR を作った時");
    cx.run_until_parked();
    assert_eq!(reads.lock().unwrap().len(), 1);
    let task = all_tasks(cx).remove(0);
    let pr = task.pr.clone().expect("PR の時刻");
    assert_eq!(
        (pr.opened, pr.reviewed, pr.merged),
        (now - 3 * H, Some(now - 2 * H), None)
    );
    let s = task_span(cx).unwrap();
    assert_eq!((s.start, s.running), (now - 3 * H, true));
    ui(cx, window, |window, _| {
        assert!(window.try_find("elapsed-pr").is_some());
    });

    *merged.lock().unwrap() = Some(now - H);
    ui(cx, window, |window, cx| window.click("elapsed-basis", cx));
    pick(cx, window, "PR をマージした時");
    cx.run_until_parked();
    assert_eq!(reads.lock().unwrap().len(), 2);
    let s = task_span(cx).unwrap();
    assert_eq!((s.ms(), s.running), (2 * H, false));

    let id = all_tasks(cx)[0].id.clone();
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.edit_task_by_id(&id, cx, |d| {
                d.urls = vec!["https://github.com/o/r/pull/404".into()]
            })
        })
    });
    ui(cx, window, |window, cx| window.click("elapsed-basis", cx));
    pick(cx, window, "PR の時刻を読み直す");
    cx.run_until_parked();
    assert_eq!(
        reads.lock().unwrap().last().map(String::as_str),
        Some("https://github.com/o/r/pull/404")
    );
    let error = cx.update(|cx| view.read(cx).error.clone()).expect("エラー");
    assert!(error.contains("https://github.com/o/r/pull/404"), "{error}");
    assert_eq!(
        all_tasks(cx)[0].pr.as_ref().map(|p| p.url.as_str()),
        Some("https://github.com/o/r/pull/7")
    );
    assert_eq!(task_span(cx), None);
}

#[gpui_kit::test]
fn importing_another_tools_csv_into_the_workspace(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("issues.csv");
    std::fs::write(
        &path,
        "#,トラッカー,ステータス,題名,担当者\n5,なか,新規,時々我々を,zcqb7stw\n6,バグ,終了,書生という人,\n",
    )
    .unwrap();
    start(cx);
    let workspace = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| db.store.create_workspace(None, "がつ").unwrap())
    });
    let (_window, view) = open(cx, wide());
    cx.run_until_parked();
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(workspace.id.clone()), cx)));
    cx.update(|cx| view.update(cx, |v, cx| v.import_from(&path, cx)));
    cx.run_until_parked();
    let tasks = store(cx, |s| {
        s.tasks(workspace.id.as_str(), &TaskFilter::default())
            .unwrap()
    });
    assert_eq!(tasks.len(), 2);
    cx.update(|cx| {
        let notice = view.read(cx).notice.clone().unwrap();
        assert!(notice.contains("Redmine から 2 件"), "{notice}");
    });
    cx.update(|cx| view.update(cx, |v, cx| v.import_from(&path, cx)));
    assert_eq!(
        store(cx, |s| s
            .tasks(workspace.id.as_str(), &TaskFilter::default())
            .unwrap())
        .len(),
        2
    );
    cx.update(|cx| {
        let notice = view.read(cx).notice.clone().unwrap();
        assert!(notice.contains("2 件は取り込み済み"), "{notice}");
    });
}

#[gpui_kit::test]
fn importing_from_the_integrations_settings(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("issues.csv");
    std::fs::write(&path, "#,題名,ステータス\n12,ログイン画面,進行中\n").unwrap();
    start(cx);
    let (window, view) = open(cx, wide());
    cx.run_until_parked();
    pick_sync_provider(cx, window, &view, "intake-pick-redmine");
    ui(cx, window, |window, cx| window.click("intake-run", cx));
    ui(cx, window, |window, _| {
        assert!(window.find("caldav-add-error").visible());
    });
    cx.update(|cx| {
        let settings = view.read(cx).caldav_settings.clone();
        settings.update(cx, |s, cx| s.choose_file(path.clone(), cx));
    });
    ui(cx, window, |window, cx| window.click("intake-server", cx));
    ui(cx, window, |window, cx| {
        window.input("redmine.ij8nrifm.example", cx)
    });
    ui(cx, window, |window, cx| window.click("intake-run", cx));
    cx.run_until_parked();
    wait_sub_closed(cx, window);
    let ws = store(cx, |s| s.workspaces().unwrap())
        .into_iter()
        .find(|w| w.name == "Redmine")
        .expect("新しいワークスペース");
    let tasks = store(cx, |s| {
        s.tasks(ws.id.as_str(), &TaskFilter::default()).unwrap()
    });
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].status, malakt_core::Status::InProcess);
    assert_eq!(
        tasks[0].urls,
        vec!["https://redmine.ij8nrifm.example/issues/12"]
    );
    ui(cx, window, |window, _| {
        assert!(window.try_find("intake-run").is_none());
        assert!(window.find("caldav-add").visible());
    });
    cx.update(|cx| assert!(view.read(cx).notice.is_some()));
}

#[gpui_kit::test]
fn redmine_projects_are_synced_from_the_integrations_settings(cx: &mut TestAppContext) {
    use malakt_caldav::http::{Discovery, Found};
    use malakt_mahoz::caldav::{CalDav, MemorySecrets, Secrets};
    const URL: &str = "redmine+https://redmine.ij8nrifm.example/";
    start(cx);
    let server = malakt_caldav::memory::Shared::new(malakt_caldav::memory::Memory::new());
    let secrets = std::sync::Arc::new(MemorySecrets::default());
    let connect_to = server.clone();
    let caldav = CalDav {
        secrets: secrets.clone(),
        discover: std::sync::Arc::new(|url, user, key| {
            assert_eq!((url, user, key), (URL, "", "key123"));
            Ok(Discovery {
                base: URL.into(),
                addresses: vec!["urn:redmine:user:7".into()],
                calendars: vec![Found {
                    href: "1/".into(),
                    name: "イベント".into(),
                    read_only: false,
                }],
                user: Some("phj6yuzl".into()),
            })
        }),
        connect: std::sync::Arc::new(move |_, _, _| Box::new(connect_to.clone())),
    };
    cx.update(|cx| malakt_mahoz::caldav::connect(caldav, cx));
    let (window, view) = open(cx, wide());
    cx.run_until_parked();
    pick_sync_provider(cx, window, &view, "intake-pick-redmine");
    ui(cx, window, |window, _| {
        assert!(window.find("intake-mode").visible());
        assert!(window.find("intake-file").visible());
    });
    let settings = cx.update(|cx| view.read(cx).caldav_settings.clone());
    ui(cx, window, |window, cx| {
        settings.update(cx, |s, cx| s.set_sync_mode(true, window, cx))
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find("intake-file").is_none());
        assert!(window.try_find("caldav-user").is_none());
        assert!(window.find("caldav-url").visible());
        assert!(window.find("caldav-password").visible());
    });
    ui(cx, window, |window, cx| window.click("caldav-connect", cx));
    ui(cx, window, |window, _| {
        assert!(window.find("caldav-add-error").visible());
    });
    ui(cx, window, |window, cx| window.click("caldav-url", cx));
    ui(cx, window, |window, cx| {
        window.input("redmine.ij8nrifm.example", cx)
    });
    ui(cx, window, |window, cx| window.click("caldav-password", cx));
    ui(cx, window, |window, cx| {
        window.input("key123", cx);
        window.press("enter", cx);
    });
    cx.run_until_parked();
    ui(cx, window, |window, _| {
        assert!(window.find(("caldav-new-on", 0usize)).visible());
    });
    ui(cx, window, |window, cx| window.click("caldav-finish", cx));
    cx.run_until_parked();
    wait_sub_closed(cx, window);
    let accounts = store(cx, |s| s.caldav_accounts().unwrap());
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].kind(), malakt_core::caldav::Kind::Redmine);
    assert_eq!(accounts[0].label(), "phj6yuzl@redmine.ij8nrifm.example");
    assert_eq!(
        secrets.get(&accounts[0].id).unwrap().as_deref(),
        Some("key123")
    );
    let workspaces = store(cx, |s| s.workspaces().unwrap());
    assert!(workspaces.iter().any(|w| w.name == "イベント"));
}

#[gpui_kit::test]
fn backlog_projects_are_synced_from_the_integrations_settings(cx: &mut TestAppContext) {
    use malakt_caldav::http::{Discovery, Found};
    use malakt_mahoz::caldav::{CalDav, MemorySecrets, Secrets};
    const URL: &str = "backlog+https://b7r1oamz.backlog.jp/";
    start(cx);
    let server = malakt_caldav::memory::Shared::new(malakt_caldav::memory::Memory::new());
    let secrets = std::sync::Arc::new(MemorySecrets::default());
    let connect_to = server.clone();
    let caldav = CalDav {
        secrets: secrets.clone(),
        discover: std::sync::Arc::new(|url, user, key| {
            assert_eq!((url, user, key), (URL, "", "key123"));
            Ok(Discovery {
                base: URL.into(),
                addresses: vec!["urn:backlog:user:7".into()],
                calendars: vec![Found {
                    href: "10/".into(),
                    name: "イベント".into(),
                    read_only: false,
                }],
                user: Some("phj6yuzl".into()),
            })
        }),
        connect: std::sync::Arc::new(move |_, _, _| Box::new(connect_to.clone())),
    };
    cx.update(|cx| malakt_mahoz::caldav::connect(caldav, cx));
    let (window, view) = open(cx, wide());
    cx.run_until_parked();
    pick_sync_provider(cx, window, &view, "intake-pick-backlog");
    ui(cx, window, |window, _| {
        assert!(window.find("intake-mode").visible());
        assert!(window.find("intake-file").visible());
    });
    let settings = cx.update(|cx| view.read(cx).caldav_settings.clone());
    ui(cx, window, |window, cx| {
        settings.update(cx, |s, cx| s.set_sync_mode(true, window, cx))
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find("intake-file").is_none());
        assert!(window.try_find("caldav-user").is_none());
        assert!(window.find("caldav-url").visible());
        assert!(window.find("caldav-password").visible());
    });
    ui(cx, window, |window, cx| window.click("caldav-connect", cx));
    ui(cx, window, |window, _| {
        assert!(window.find("caldav-add-error").visible());
    });
    ui(cx, window, |window, cx| window.click("caldav-url", cx));
    ui(cx, window, |window, cx| {
        window.input("b7r1oamz.backlog.jp", cx)
    });
    ui(cx, window, |window, cx| window.click("caldav-password", cx));
    ui(cx, window, |window, cx| {
        window.input("key123", cx);
        window.press("enter", cx);
    });
    cx.run_until_parked();
    ui(cx, window, |window, _| {
        assert!(window.find(("caldav-new-on", 0usize)).visible());
    });
    ui(cx, window, |window, cx| window.click("caldav-finish", cx));
    cx.run_until_parked();
    wait_sub_closed(cx, window);
    let accounts = store(cx, |s| s.caldav_accounts().unwrap());
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].kind(), malakt_core::caldav::Kind::Backlog);
    assert_eq!(accounts[0].label(), "phj6yuzl@b7r1oamz.backlog.jp");
    assert_eq!(
        secrets.get(&accounts[0].id).unwrap().as_deref(),
        Some("key123")
    );
    let workspaces = store(cx, |s| s.workspaces().unwrap());
    assert!(workspaces.iter().any(|w| w.name == "イベント"));
}

#[gpui_kit::test]
fn notion_databases_are_synced_from_the_integrations_settings(cx: &mut TestAppContext) {
    use malakt_caldav::http::{Discovery, Found};
    use malakt_mahoz::caldav::{CalDav, MemorySecrets, Secrets};
    start(cx);
    let server = malakt_caldav::memory::Shared::new(malakt_caldav::memory::Memory::new());
    let secrets = std::sync::Arc::new(MemorySecrets::default());
    let connect_to = server.clone();
    let caldav = CalDav {
        secrets: secrets.clone(),
        discover: std::sync::Arc::new(|url, user, token| {
            assert_eq!(
                (url, user, token),
                (malakt_caldav::notion::BASE, "", "ntn_test")
            );
            Ok(Discovery {
                base: malakt_caldav::notion::BASE.into(),
                addresses: Vec::new(),
                calendars: vec![Found {
                    href: "db1/".into(),
                    name: "タスク".into(),
                    read_only: false,
                }],
                user: Some("チーム".into()),
            })
        }),
        connect: std::sync::Arc::new(move |_, _, _| Box::new(connect_to.clone())),
    };
    cx.update(|cx| malakt_mahoz::caldav::connect(caldav, cx));
    let (window, view) = open(cx, wide());
    cx.run_until_parked();
    pick_sync_provider(cx, window, &view, "intake-pick-notion");
    ui(cx, window, |window, _| {
        assert!(window.find("intake-mode").visible());
        assert!(window.find("intake-file").visible());
        assert!(window.try_find("caldav-password").is_none());
    });
    let settings = cx.update(|cx| view.read(cx).caldav_settings.clone());
    ui(cx, window, |window, cx| {
        settings.update(cx, |s, cx| s.set_sync_mode(true, window, cx))
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find("intake-file").is_none());
        assert!(window.try_find("caldav-user").is_none());
        assert!(window.try_find("caldav-url").is_none());
        assert!(window.find("caldav-password").visible());
    });
    ui(cx, window, |window, cx| window.click("caldav-connect", cx));
    ui(cx, window, |window, _| {
        assert!(window.find("caldav-add-error").visible());
    });
    ui(cx, window, |window, cx| window.click("caldav-password", cx));
    ui(cx, window, |window, cx| {
        window.input("ntn_test", cx);
        window.press("enter", cx);
    });
    cx.run_until_parked();
    ui(cx, window, |window, _| {
        assert!(window.find(("caldav-new-on", 0usize)).visible());
    });
    ui(cx, window, |window, cx| window.click("caldav-finish", cx));
    cx.run_until_parked();
    wait_sub_closed(cx, window);
    let accounts = store(cx, |s| s.caldav_accounts().unwrap());
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].kind(), malakt_core::caldav::Kind::Notion);
    assert_eq!(accounts[0].label(), "Notion（チーム）");
    assert_eq!(
        secrets.get(&accounts[0].id).unwrap().as_deref(),
        Some("ntn_test")
    );
    let workspaces = store(cx, |s| s.workspaces().unwrap());
    assert!(workspaces.iter().any(|w| w.name == "Notion（チーム）"));
    assert!(workspaces.iter().any(|w| w.name == "タスク"));
}

#[gpui_kit::test]
fn slack_lists_are_synced_from_the_integrations_settings(cx: &mut TestAppContext) {
    use malakt_caldav::http::{Discovery, Found};
    use malakt_mahoz::caldav::{CalDav, MemorySecrets, Secrets};
    start(cx);
    let server = malakt_caldav::memory::Shared::new(malakt_caldav::memory::Memory::new());
    let secrets = std::sync::Arc::new(MemorySecrets::default());
    let connect_to = server.clone();
    let url = malakt_caldav::slack::account_url(&["F0LIST0001".to_owned()]);
    let expected = url.clone();
    let caldav = CalDav {
        secrets: secrets.clone(),
        discover: std::sync::Arc::new(move |url, user, token| {
            assert_eq!((url, user, token), (expected.as_str(), "", ""));
            Ok(Discovery {
                base: url.into(),
                addresses: vec!["urn:slack:user:U1".into()],
                calendars: vec![Found {
                    href: "F0LIST0001/".into(),
                    name: "たし".into(),
                    read_only: false,
                }],
                user: Some("phj6yuzl".into()),
            })
        }),
        connect: std::sync::Arc::new(move |_, _, _| Box::new(connect_to.clone())),
    };
    cx.update(|cx| malakt_mahoz::caldav::connect(caldav, cx));
    let (window, view) = open(cx, wide());
    cx.run_until_parked();
    pick_sync_provider(cx, window, &view, "intake-pick-slack");
    ui(cx, window, |window, _| {
        assert!(window.find("intake-mode").visible());
        assert!(window.find("intake-slack-kind").visible());
    });
    let settings = cx.update(|cx| view.read(cx).caldav_settings.clone());
    ui(cx, window, |window, cx| {
        settings.update(cx, |s, cx| s.set_sync_mode(true, window, cx))
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find("intake-slack-kind").is_none());
        assert!(window.try_find("caldav-password").is_none());
        assert!(window.try_find("caldav-url").is_none());
        assert!(window.find("caldav-list").visible());
    });
    ui(cx, window, |window, cx| {
        window.input("https://ij8nrifm.example/lists/T1/F0LIST0001", cx);
        window.press("enter", cx);
    });
    ui(cx, window, |window, _| {
        assert!(window.find("caldav-add-error").visible());
    });
    ui(cx, window, |window, cx| window.click("caldav-list", cx));
    ui(cx, window, |window, cx| {
        window.press("secondary-a", cx);
        window.input("https://v45vilpg.slack.com/lists/T1/F0LIST0001", cx);
        window.press("enter", cx);
    });
    cx.run_until_parked();
    ui(cx, window, |window, _| {
        assert!(window.find(("caldav-new-on", 0usize)).visible());
    });
    ui(cx, window, |window, cx| window.click("caldav-finish", cx));
    cx.run_until_parked();
    wait_sub_closed(cx, window);
    let accounts = store(cx, |s| s.caldav_accounts().unwrap());
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].kind(), malakt_core::caldav::Kind::Slack);
    assert_eq!(accounts[0].url, url);
    assert_eq!(accounts[0].label(), "Slack（phj6yuzl）");
    assert_eq!(secrets.get(&accounts[0].id).unwrap(), None);
    let workspaces = store(cx, |s| s.workspaces().unwrap());
    assert!(workspaces.iter().any(|w| w.name == "Slack（phj6yuzl）"));
    assert!(workspaces.iter().any(|w| w.name == "たし"));
}

#[gpui_kit::test]
fn clickup_lists_are_synced_from_the_integrations_settings(cx: &mut TestAppContext) {
    use malakt_caldav::http::{Discovery, Found};
    use malakt_mahoz::caldav::{CalDav, MemorySecrets, Secrets};
    start(cx);
    let server = malakt_caldav::memory::Shared::new(malakt_caldav::memory::Memory::new());
    let secrets = std::sync::Arc::new(MemorySecrets::default());
    let connect_to = server.clone();
    let caldav = CalDav {
        secrets: secrets.clone(),
        discover: std::sync::Arc::new(|url, user, token| {
            assert_eq!(
                (url, user, token),
                (malakt_caldav::clickup::BASE, "", "pk_test")
            );
            Ok(Discovery {
                base: malakt_caldav::clickup::BASE.into(),
                addresses: Vec::new(),
                calendars: vec![Found {
                    href: "901/".into(),
                    name: "タスク".into(),
                    read_only: false,
                }],
                user: Some("phj6yuzl".into()),
            })
        }),
        connect: std::sync::Arc::new(move |_, _, _| Box::new(connect_to.clone())),
    };
    cx.update(|cx| malakt_mahoz::caldav::connect(caldav, cx));
    let (window, view) = open(cx, wide());
    cx.run_until_parked();
    pick_sync_provider(cx, window, &view, "intake-pick-clickup");
    ui(cx, window, |window, _| {
        assert!(window.find("intake-mode").visible());
        assert!(window.find("intake-file").visible());
        assert!(window.try_find("caldav-password").is_none());
    });
    let settings = cx.update(|cx| view.read(cx).caldav_settings.clone());
    ui(cx, window, |window, cx| {
        settings.update(cx, |s, cx| s.set_sync_mode(true, window, cx))
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find("intake-file").is_none());
        assert!(window.try_find("caldav-user").is_none());
        assert!(window.try_find("caldav-url").is_none());
        assert!(window.find("caldav-password").visible());
    });
    ui(cx, window, |window, cx| window.click("caldav-connect", cx));
    ui(cx, window, |window, _| {
        assert!(window.find("caldav-add-error").visible());
    });
    ui(cx, window, |window, cx| window.click("caldav-password", cx));
    ui(cx, window, |window, cx| {
        window.input("pk_test", cx);
        window.press("enter", cx);
    });
    cx.run_until_parked();
    ui(cx, window, |window, _| {
        assert!(window.find(("caldav-new-on", 0usize)).visible());
    });
    ui(cx, window, |window, cx| window.click("caldav-finish", cx));
    cx.run_until_parked();
    wait_sub_closed(cx, window);
    let accounts = store(cx, |s| s.caldav_accounts().unwrap());
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].kind(), malakt_core::caldav::Kind::ClickUp);
    assert_eq!(accounts[0].label(), "ClickUp（phj6yuzl）");
    assert_eq!(
        secrets.get(&accounts[0].id).unwrap().as_deref(),
        Some("pk_test")
    );
    let workspaces = store(cx, |s| s.workspaces().unwrap());
    assert!(workspaces.iter().any(|w| w.name == "ClickUp（phj6yuzl）"));
    assert!(workspaces.iter().any(|w| w.name == "タスク"));
}

#[gpui_kit::test]
fn the_default_plugin_folder_is_removed_and_added_back(cx: &mut TestAppContext) {
    use malakt_mahoz::plugins;
    use malakt_mahoz::state::CustomizeSection;
    start(cx);
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.open_appearance(window, cx);
            v.show_appearance_section(CustomizeSection::Plugins, window, cx);
        })
    });
    let default =
        |cx: &mut TestAppContext| store(cx, |s| s.setting(plugins::SETTING_DEFAULT).unwrap());
    assert_eq!(default(cx), None);
    ui(cx, window, |window, _| {
        assert!(window.try_find("plugin-default-add").is_none())
    });
    ui(cx, window, |window, cx| {
        window.click("plugin-default-remove", cx)
    });
    assert_eq!(default(cx).as_deref(), Some("off"));
    ui(cx, window, |window, _| {
        assert!(window.try_find("plugin-default-remove").is_none())
    });
    ui(cx, window, |window, cx| {
        window.click("plugin-default-add", cx)
    });
    assert_eq!(default(cx), None);
}

#[gpui_kit::test]
fn bots_in_the_sidebar(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    let first = store(cx, |s| s.ai_bots().unwrap()).remove(0);
    cx.update(|cx| {
        assert_eq!(view.read(cx).bots.len(), 1);
        assert!(!view.read(cx).ai_open);
    });

    ui(cx, window, |window, cx| window.click("add-bot", cx));
    let added = store(cx, |s| s.ai_bots().unwrap()).remove(1);
    assert_eq!(added.name, malakt_core::bots::NEW_BOT_NAME);
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.modal, Modal::None);
        assert_eq!(view.bot_naming.as_deref(), Some(added.id.as_str()));
        assert_eq!(view.shown_bot(cx), Some(added.id.clone()));
    });
    ui(cx, window, |window, cx| {
        assert!(window.find("bot-name-input").visible());
        window.input("たば", cx);
        window.press("enter", cx);
    });
    cx.update(|cx| assert_eq!(view.read(cx).bot_naming, None));
    assert_eq!(store(cx, |s| s.ai_bot(&added.id).unwrap()).name, "たば");

    ui(cx, window, |window, cx| window.click(("bot", 0usize), cx));
    cx.update(|cx| {
        assert!(view.read(cx).ai_open);
        assert_eq!(view.read(cx).shown_bot(cx), Some(first.id.clone()));
    });

    ui(cx, window, |window, cx| window.click(("bot", 1usize), cx));
    ui(cx, window, |window, cx| {
        window.click(("bot-more", 1usize), cx)
    });
    for key in ["down", "down", "enter"] {
        ui(cx, window, |window, cx| window.press(key, cx));
    }
    cx.update(|cx| assert_eq!(view.read(cx).bot_naming.as_deref(), Some(added.id.as_str())));
    ui(cx, window, |window, cx| {
        window.input("いうのは時", cx);
        window.press("escape", cx);
    });
    cx.update(|cx| assert_eq!(view.read(cx).bot_naming, None));
    assert_eq!(store(cx, |s| s.ai_bot(&added.id).unwrap()).name, "たば");

    ui(cx, window, |window, cx| window.click("bots-fold", cx));
    cx.update(|cx| assert!(view.read(cx).bots_folded));
    ui(cx, window, |window, cx| window.click("bots-fold", cx));
    cx.update(|cx| assert!(!view.read(cx).bots_folded));

    assert_eq!(store(cx, |s| s.main_ai_bot().unwrap()).id, first.id);
    cx.update(|cx| assert_eq!(view.read(cx).main_bot, Some(first.id.clone())));
    let star_on = |cx: &mut TestAppContext, row: usize| {
        let mut on = false;
        ui(cx, window, |window, _| {
            let star = window.find("bot-row-main").bounds();
            on = window.find(("bot", row)).bounds().contains(&star.center());
        });
        on
    };
    assert!(star_on(cx, 0));
    assert!(!star_on(cx, 1));
    ui(cx, window, |window, cx| {
        window.click(("bot-more", 1usize), cx)
    });
    for key in ["down", "down", "down", "down", "enter"] {
        ui(cx, window, |window, cx| window.press(key, cx));
    }
    assert_eq!(store(cx, |s| s.main_ai_bot().unwrap()).id, added.id);
    cx.update(|cx| assert_eq!(view.read(cx).main_bot, Some(added.id.clone())));
    assert_eq!(store(cx, |s| s.ai_bots().unwrap()).len(), 2);
    assert!(star_on(cx, 1));
    assert!(!star_on(cx, 0));

    ui(cx, window, |window, cx| {
        window.click(("bot-more", 1usize), cx)
    });
    for key in ["down", "down", "down", "down", "down", "enter"] {
        ui(cx, window, |window, cx| window.press(key, cx));
    }
    cx.update(|cx| assert_eq!(view.read(cx).main_bot, Some(first.id.clone())));
    let left = store(cx, |s| s.ai_bots().unwrap());
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].id, first.id);
    cx.update(|cx| assert_eq!(view.read(cx).bots.len(), 1));
}

#[gpui_kit::test]
fn panes_stack_as_tabs(cx: &mut TestAppContext) {
    use malakt_core::panes::{Action, Dir};
    start(cx);
    let (window, view) = open(cx, win(1600., 1000.));
    let act = |cx: &mut TestAppContext, action: Action| {
        cx.update(|cx| {
            window
                .update(cx, |_, window, cx| {
                    view.update(cx, |v, cx| v.pane_action(action, window, cx))
                })
                .unwrap()
        });
        ui(cx, window, |_, _| {});
        if cx.update(|cx| view.read(cx).pane_pick.is_some()) {
            cx.simulate_keystrokes(window, "escape");
            ui(cx, window, |_, _| {});
        }
    };
    let shown = |cx: &mut TestAppContext| -> Vec<u32> {
        cx.update(|cx| {
            view.read(cx)
                .layout
                .visible()
                .iter()
                .map(|(id, _)| *id)
                .collect()
        })
    };
    act(cx, Action::Split(Dir::Right));
    act(cx, Action::Tab);
    assert_eq!(cx.update(|cx| view.read(cx).layout.tabs(1)), [1, 2]);
    assert_eq!(cx.update(|cx| view.read(cx).layout.focus()), 2);
    assert_eq!(shown(cx), [0, 2]);
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::All, cx)));
    ui(cx, window, |_, _| {});
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.children[&2].read(cx).nav, Nav::All);
        assert_eq!(v.children[&1].read(cx).nav, Nav::Home);
    });
    ui(cx, window, |window, cx| {
        for tab in [0usize, 1, 2] {
            assert!(window.find(("pane-tab", tab)).visible());
            assert!(window.find(("pane-tab-close", tab)).visible());
        }
        assert!(window.find(("pane-tab-add", 0usize)).visible());
        assert!(window.find(("pane-tab-add", 2usize)).visible());
        window.click(("pane-tab", 1usize), cx)
    });
    ui(cx, window, |_, _| {});
    assert_eq!(cx.update(|cx| view.read(cx).layout.focus()), 1);
    assert_eq!(shown(cx), [0, 1]);
    act(cx, Action::TabNext);
    assert_eq!(shown(cx), [0, 2]);
    act(cx, Action::TabPrev);
    assert_eq!(shown(cx), [0, 1]);

    let saved = cx.update(|cx| view.read(cx).session_state(cx));
    assert_eq!(saved.layout.as_deref(), Some("h(0.5000,0,t(0,1,2))@1"));
    let text = serde_json::to_string(&saved).unwrap();
    let reread: malakt_mahoz::session::WindowState = serde_json::from_str(&text).unwrap();
    assert_eq!(reread, saved);
    cx.update(|cx| {
        window
            .update(cx, |_, window, cx| {
                view.update(cx, |v, cx| v.apply_pane_layout("0@0", window, cx))
            })
            .unwrap()
    });
    ui(cx, window, |_, _| {});
    assert_eq!(shown(cx), [0]);
    cx.update(|cx| {
        window
            .update(cx, |_, window, cx| {
                view.update(cx, |v, cx| v.restore_session(&reread, window, cx))
            })
            .unwrap()
    });
    ui(cx, window, |_, _| {});
    assert_eq!(cx.update(|cx| view.read(cx).session_state(cx)), saved);
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.layout.tabs(1), [1, 2]);
        assert_eq!(v.children[&2].read(cx).nav, Nav::All);
    });

    ui(cx, window, |window, cx| {
        window.click(("pane-tab-add", 1usize), cx)
    });
    ui(cx, window, |_, _| {});
    cx.simulate_keystrokes(window, "escape");
    ui(cx, window, |_, _| {});
    assert_eq!(cx.update(|cx| view.read(cx).layout.tabs(1)), [1, 3, 2]);
    assert_eq!(shown(cx), [0, 3]);
    ui(cx, window, |window, _| {
        assert!(window.find(("pane-title", 3usize)).visible());
        assert!(window.try_find(("pane-title", 1usize)).is_none());
    });
    ui(cx, window, |window, cx| {
        window.click(("pane-tab-close", 2usize), cx)
    });
    ui(cx, window, |_, _| {});
    assert_eq!(cx.update(|cx| view.read(cx).layout.tabs(1)), [1, 3]);
    assert_eq!(shown(cx), [0, 3]);
    assert!(cx.update(|cx| !view.read(cx).children.contains_key(&2)));
    act(cx, Action::Close);
    assert_eq!(shown(cx), [0, 1]);
    assert!(cx.update(|cx| view.read(cx).layout.tabs(1).is_empty()));
    ui(cx, window, |window, _| {
        assert!(window.try_find(("pane-tab", 3usize)).is_none());
        assert!(window.find(("pane-tab", 1usize)).visible());
    });

    for _ in 0..2 {
        act(cx, Action::Split(Dir::Right));
    }
    act(cx, Action::Tab);
    act(cx, Action::Tab);
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            for (path, ..) in v.layout.borders() {
                v.layout.set_ratio(&path, 0.5);
            }
            cx.notify();
        })
    });
    let narrow = cx.update(|cx| view.read(cx).layout.focus());
    let tabs = cx.update(|cx| view.read(cx).layout.tabs(narrow));
    assert_eq!(tabs.len(), 3);
    ui(cx, window, |window, _| {
        let width = |id: u32| f32::from(window.find(("pane-tab", id as usize)).bounds().size.width);
        let scale = malakt_mahoz::UI_SCALE;
        for tab in &tabs {
            let brief = *tab != narrow;
            assert_eq!(
                window.try_find(("pane-tab-close", *tab as usize)).is_none(),
                brief
            );
            assert_eq!(width(*tab) < 48. * scale, brief, "{}", width(*tab));
        }
        assert!(width(narrow) >= 80., "{}", width(narrow));
        assert!(window.try_find(("pane-close", narrow as usize)).is_none());
        assert!(window.try_find(("pane-pop-out", narrow as usize)).is_none());
        assert!(window.find(("pane-tab-add", narrow as usize)).visible());
        assert!(window.find(("pane-close", 0usize)).visible());
    });
    ui(cx, window, |window, cx| {
        window.click(("pane-tab", tabs[0] as usize), cx)
    });
    ui(cx, window, |_, _| {});
    assert_eq!(cx.update(|cx| view.read(cx).layout.focus()), tabs[0]);
    ui(cx, window, |window, cx| {
        assert!(window
            .try_find(("pane-tab-close", tabs[1] as usize))
            .is_none());
        window.click_with_options(
            ("pane-tab", tabs[1] as usize),
            gpui_kit::test::ClickOptions::new().with_button(gpui_kit::MouseButton::Middle),
            cx,
        )
    });
    ui(cx, window, |_, _| {});
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.layout.focus(), tabs[0]);
        assert_eq!(v.layout.tabs(tabs[0]), [tabs[0], tabs[2]]);
        assert!(!v.children.contains_key(&tabs[1]));
    });
}

#[gpui_kit::test]
fn panes_split_evenly_and_come_back_to_even(cx: &mut TestAppContext) {
    use gpui_kit::{Keystroke, MouseDownEvent, MouseUpEvent};
    start(cx);
    let (window, view) = open(cx, win(1600., 1000.));
    let split = |cx: &mut TestAppContext| {
        let stroke = Keystroke::parse("v").unwrap();
        cx.update(|cx| {
            window
                .update(cx, |_, window, cx| {
                    view.update(cx, |v, cx| {
                        v.pane_prefix = true;
                        assert!(v.pane_key(&stroke, window, cx));
                    })
                })
                .unwrap()
        });
        ui(cx, window, |window, cx| window.press("escape", cx));
    };
    let widths = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            view.read(cx)
                .layout
                .rects()
                .iter()
                .map(|(_, r)| r.w)
                .collect::<Vec<_>>()
        })
    };
    let even = |cx: &mut TestAppContext| {
        let w = widths(cx);
        w.len() == 3 && w.iter().all(|w| (w - 1. / 3.).abs() < 0.001)
    };
    let skew = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            view.update(cx, |v, cx| {
                for (path, ..) in v.layout.borders() {
                    v.layout.set_ratio(&path, 0.7);
                }
                cx.notify();
            })
        });
        ui(cx, window, |_, _| {});
        assert!(!even(cx));
    };
    let border = |cx: &mut TestAppContext, n: usize| {
        let mut at = None;
        ui(cx, window, |window, _| {
            at = Some(window.find(("pane-border", n)).bounds().center());
        });
        at.unwrap()
    };

    split(cx);
    split(cx);
    assert!(even(cx), "{:?}", widths(cx));

    skew(cx);
    let at = border(cx, 0);
    let mut v = gpui_kit::VisualTestContext::from_window(window, cx);
    for click_count in [1, 2] {
        v.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::default(),
            click_count,
            first_mouse: false,
        });
        v.simulate_event(MouseUpEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::default(),
            click_count,
        });
    }
    v.run_until_parked();
    assert!(even(cx), "{:?}", widths(cx));

    skew(cx);
    let at = border(cx, 1);
    let before = widths(cx);
    let mut v = gpui_kit::VisualTestContext::from_window(window, cx);
    v.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
    v.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
    v.run_until_parked();
    assert_eq!(widths(cx), before);
    let mut v = gpui_kit::VisualTestContext::from_window(window, cx);
    v.simulate_mouse_down(at, MouseButton::Right, Modifiers::shift());
    v.simulate_mouse_up(at, MouseButton::Right, Modifiers::shift());
    v.run_until_parked();
    assert!(even(cx), "{:?}", widths(cx));

    skew(cx);
    let stroke = Keystroke::parse("=").unwrap();
    cx.update(|cx| {
        window
            .update(cx, |_, window, cx| {
                view.update(cx, |v, cx| {
                    v.pane_prefix = true;
                    assert!(v.pane_key(&stroke, window, cx));
                })
            })
            .unwrap()
    });
    ui(cx, window, |_, _| {});
    assert!(even(cx), "{:?}", widths(cx));

    skew(cx);
    let mut at = None;
    ui(cx, window, |window, _| {
        at = Some(
            window.find("toggle-sidebar").bounds().center() + gpui_kit::point(px(300.), px(0.)),
        );
    });
    let mut v = gpui_kit::VisualTestContext::from_window(window, cx);
    v.simulate_mouse_down(at.unwrap(), MouseButton::Right, Modifiers::default());
    v.simulate_mouse_up(at.unwrap(), MouseButton::Right, Modifiers::default());
    v.run_until_parked();
    pick(cx, window, "幅を均等にする");
    assert!(even(cx), "{:?}", widths(cx));

    for _ in 0..2 {
        cx.update(|cx| {
            window
                .update(cx, |_, window, cx| {
                    view.update(cx, |v, cx| v.close_pane(v.layout.focus(), window, cx))
                })
                .unwrap()
        });
    }
    let mut v = gpui_kit::VisualTestContext::from_window(window, cx);
    v.simulate_mouse_down(at.unwrap(), MouseButton::Right, Modifiers::default());
    v.simulate_mouse_up(at.unwrap(), MouseButton::Right, Modifiers::default());
    v.run_until_parked();
    ui(cx, window, |window, _| {
        assert!(window.try_find_by_label("閉じる").is_some());
        assert!(window.try_find_by_label("幅を均等にする").is_none());
    });
}

#[gpui_kit::test]
fn hovering_redraws_only_that_part(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    cx.run_until_parked();
    ui(cx, window, |window, cx| window.hover("open-settings", cx));
    let mut reused = 0;
    for _ in 0..5 {
        cx.update_window(window, |_, window, cx| {
            window.simulate_next_frame(cx);
            window.render_frame(cx);
        })
        .unwrap();
        if cx.update(|cx| view.read(cx).parts.reusing()) {
            reused += 1;
        }
    }
    assert!(reused > 0, "時は何という、いる吾輩はここで始めて人");
    cx.executor().advance_clock(malakt_mahoz::part::OWED);
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| window.render_frame(cx))
        .unwrap();
    assert!(!cx.update(|cx| view.read(cx).parts.reusing()));
}

#[gpui_kit::test]
fn moving_the_window_does_not_redraw_it(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| window.render_frame(cx))
        .unwrap();
    cx.run_until_parked();
    cx.simulate_window_frame(window);
    let frames = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).parts.frames());
    let before = frames(cx);
    cx.run_until_parked();
    cx.simulate_window_frame(window);
    assert_eq!(frames(cx), before, "て食うという話であるしかしその当");
    for step in 1..=5 {
        let at = gpui_kit::point(px(40. * step as f32), px(20. * step as f32));
        cx.simulate_window_move(window, at);
        cx.run_until_parked();
        cx.simulate_window_frame(window);
    }
    assert_eq!(
        frames(cx),
        before,
        "る吾輩はここで始めて人間というものを見た"
    );
    assert_eq!(
        cx.update_window(window, |_, window, _| window.bounds().origin)
            .unwrap(),
        gpui_kit::point(px(200.), px(100.))
    );
    cx.simulate_window_resize(window, size(px(1300.), px(820.)));
    cx.run_until_parked();
    cx.simulate_window_frame(window);
    assert!(frames(cx) > before, "の書生というのは時々我々を捕えて");
    assert!(!cx.update(|cx| view.read(cx).parts.reusing()));
}

#[gpui_kit::test]
fn task_and_workspace_pages_set_the_defaults(cx: &mut TestAppContext) {
    use malakt_core::prefs::{
        NewAssignee, NewDue, StatsPrefs, TaskPref, TaskPrefs, WorkspacePrefs,
    };
    use malakt_core::timing::{Period, WeekStart};
    use malakt_mahoz::state::{CustomizeSection as Section, SettingsPage, SubModal};
    start(cx);
    let ws = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| db.store.create_workspace(None, "仕事").unwrap())
    });
    let (window, view) = open(cx, win(1600., 900.));
    let (_second, other) = open(cx, wide());
    let prefs = |cx: &mut TestAppContext| store(cx, |s| s.task_prefs().unwrap());
    let open_at = |cx: &mut TestAppContext, section: Section| {
        ui(cx, window, |window, cx| {
            view.update(cx, |v, cx| v.open_appearance(window, cx))
        });
        ui(cx, window, |window, cx| {
            view.update(cx, |v, cx| v.show_appearance_section(section, window, cx))
        });
    };
    let close = |cx: &mut TestAppContext| {
        ui(cx, window, |window, cx| {
            view.update(cx, |v, cx| v.close_top_dialog(window, cx))
        });
    };

    open_at(cx, Section::NewTask);
    ui(cx, window, |window, _| {
        assert!(window.try_find(page_nav(SettingsPage::Tasks)).is_some());
        assert!(window
            .try_find(page_nav(SettingsPage::Workspaces))
            .is_some());
        assert!(window.try_find(section_nav(Section::Stats)).is_some());
    });
    close(cx);
    assert_eq!(prefs(cx), TaskPrefs::default());
    assert_eq!(
        store(cx, |s| s.workspace_prefs().unwrap()),
        WorkspacePrefs::default()
    );
    assert_eq!(
        store(cx, |s| s.stats_prefs().unwrap()),
        StatsPrefs::default()
    );

    open_at(cx, Section::NewTask);
    ui(cx, window, |window, cx| {
        window.click(("task-status", 1usize), cx);
        window.click(("task-priority", 1usize), cx);
        window.click(("task-assignee", 1usize), cx);
        window.click(("task-due", 2usize), cx);
        window.click("task-workspace-open", cx);
    });
    assert_eq!(
        cx.read(|cx| view.read(cx).sub_modal),
        Some(SubModal::TaskWorkspace)
    );
    ui(cx, window, |window, cx| {
        window.click(("workspace-pick", 1usize), cx)
    });
    assert_eq!(cx.read(|cx| view.read(cx).sub_modal), None);
    assert_eq!(
        prefs(cx),
        TaskPrefs {
            status: Status::InProcess,
            priority: 1,
            assignee: NewAssignee::Nobody,
            due: NewDue::Tomorrow,
            workspace_id: Some(ws.id.clone()),
            ..TaskPrefs::default()
        }
    );

    cx.update(|cx| {
        other.update(cx, |v, cx| {
            v.set_task_pref(TaskPref::Priority(9), cx);
        })
    });
    ui(cx, window, |window, cx| {
        window.click(("task-due", 3usize), cx)
    });
    let after = prefs(cx);
    assert_eq!((after.priority, after.due), (9, NewDue::Week));

    close(cx);
    ui(cx, window, |window, cx| {
        window.click("nav-all", cx);
        window.click("quick-add", cx);
        window.input("て煮て食うとい", cx);
        window.press("enter", cx);
    });
    let tasks = all_tasks(cx);
    let task = tasks.iter().find(|t| t.title == "て煮て食うとい").unwrap();
    assert_eq!(task.workspace_id.as_deref(), Some(ws.id.as_str()));
    assert_eq!(task.status, Status::InProcess);
    assert_eq!(task.priority, 9);
    assert!(task.assignee_ids.is_empty());
    let week = malakt_core::view::add_days(&malakt_core::view::today(), 7);
    assert_eq!(task.due.as_deref(), Some(week.as_str()));

    let (_third, third) = open(cx, wide());
    let quick = cx.read(|cx| third.read(cx).quick.clone());
    assert_eq!((quick.status, quick.priority), (Status::InProcess, 9));

    open_at(cx, Section::NewTask);
    ui(cx, window, |window, cx| {
        window.click("task-remember-switch", cx)
    });
    assert!(!prefs(cx).remember_quick);
    ui(cx, window, |window, cx| {
        window.click("task-remember-switch", cx)
    });
    assert!(prefs(cx).remember_quick);

    open_at(cx, Section::TaskDone);
    ui(cx, window, |window, cx| {
        window.click(("task-all-done", 1usize), cx)
    });
    assert!(!prefs(cx).all_done_completes);

    open_at(cx, Section::Stats);
    ui(cx, window, |window, cx| {
        assert!(window.try_find("settings-time-basis").is_some());
        window.click(("stats-period", 2usize), cx);
        window.click(("stats-week", 1usize), cx);
    });
    assert_eq!(
        store(cx, |s| s.stats_prefs().unwrap()),
        StatsPrefs {
            period: Period::Quarter,
            week: WeekStart::Monday
        }
    );
    close(cx);
    ui(cx, window, |window, cx| window.click("open-stats", cx));
    assert_eq!(cx.read(|cx| view.read(cx).stats_period), Period::Quarter);
    close(cx);

    open_at(cx, Section::NewWorkspace);
    ui(cx, window, |window, cx| {
        window.click(("workspace-first", 1usize), cx);
        window.click("workspace-ai-icon-switch", cx);
    });
    assert_eq!(
        store(cx, |s| s.workspace_prefs().unwrap()),
        WorkspacePrefs {
            new_first: true,
            ai_icon: false
        }
    );
    let top = cx.update(|cx| {
        view.update(cx, |v, cx| v.write(cx, |s| s.create_workspace(None, "家")))
            .unwrap()
    });
    cx.run_until_parked();
    let first = store(cx, |s| {
        s.workspaces()
            .unwrap()
            .into_iter()
            .find(|w| w.parent_id.is_none())
            .unwrap()
    });
    assert_eq!(first.id, top.id);

    open_at(cx, Section::EachWorkspace);
    ui(cx, window, |window, cx| {
        window.click("workspace-settings-open", cx)
    });
    assert_eq!(
        cx.read(|cx| view.read(cx).sub_modal),
        Some(SubModal::WorkspaceSettingsPick)
    );
    ui(cx, window, |window, cx| {
        window.click(("workspace-pick", 1usize), cx)
    });
    assert_eq!(
        cx.read(|cx| view.read(cx).modal.clone()),
        Modal::WorkspaceSettings(ws.id.clone())
    );
}

#[gpui_kit::test]
fn the_task_detail_moves_to_a_pane_or_a_window(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    let id: String = cx.update(|cx| {
        view.update(cx, |v, cx| {
            let draft = malakt_core::TaskDraft {
                title: "うだこの書生".into(),
                ..Default::default()
            };
            v.write(cx, |s| Ok(s.create_task(None, &draft)?.id))
                .unwrap()
        })
    });
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    let open_task = |cx: &mut TestAppContext| {
        let (id, view) = (id.clone(), view.clone());
        ui(cx, window, move |window, cx| {
            view.update(cx, |v, cx| v.open_panel(&id, window, cx))
        });
    };
    let task_panes = |cx: &mut TestAppContext| -> Vec<(u32, Option<String>)> {
        cx.update(|cx| {
            let v = view.read(cx);
            let mut panes: Vec<_> = v
                .children
                .iter()
                .filter(|(_, c)| c.read(cx).task_pane)
                .map(|(p, c)| (*p, c.read(cx).panel.clone()))
                .collect();
            panes.sort();
            panes
        })
    };

    open_task(cx);
    ui(cx, window, |window, cx| window.click("detail-menu", cx));
    ui(cx, window, |window, cx| window.press("escape", cx));
    cx.update(|cx| assert_eq!(view.read(cx).layout.panes().len(), 1));

    ui(cx, window, |window, cx| window.click("detail-menu", cx));
    pick(cx, window, "右に分割して出す");
    let panes = task_panes(cx);
    assert_eq!(panes.len(), 1);
    let (pane, shown) = panes[0].clone();
    assert_eq!(shown.as_deref(), Some(id.as_str()));
    cx.update(|cx| {
        let v = view.read(cx);
        assert!(v.panel.is_none());
        assert!(!v.task_pane);
        assert_eq!(v.layout.panes().len(), 2);
        assert_eq!(v.layout.focus(), pane);
        assert_eq!(v.children[&pane].read(cx).nav, Nav::All);
        assert_eq!(v.shown_nav(cx), Nav::All);
    });
    ui(cx, window, |window, _| {
        let scoped = window.within(("pane", pane as usize));
        assert!(scoped.try_find("detail-menu").is_some());
        assert!(scoped.try_find("close-panel").is_some());
    });

    let saved = cx.update(|cx| view.read(cx).session_state(cx));
    assert!(!saved.task);
    let marks: Vec<(u32, bool)> = saved.panes.iter().map(|(p, s)| (*p, s.task)).collect();
    assert!(marks.contains(&(pane, true)));
    assert_eq!(marks.iter().filter(|(_, t)| *t).count(), 1);
    let text = serde_json::to_string(&saved).unwrap();
    let reread: malakt_mahoz::session::WindowState = serde_json::from_str(&text).unwrap();
    assert_eq!(reread, saved);
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| v.apply_pane_layout("0@0", window, cx))
    })
    .unwrap();
    cx.run_until_parked();
    assert!(task_panes(cx).is_empty());
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| v.restore_session(&reread, window, cx))
    })
    .unwrap();
    ui(cx, window, |_, _| {});
    assert_eq!(task_panes(cx), [(pane, Some(id.clone()))]);
    assert_eq!(
        cx.update(|cx| view.read(cx).session_state(cx).panes),
        saved.panes
    );

    ui(cx, window, |window, cx| {
        window
            .within(("pane", pane as usize))
            .click("close-panel", cx)
    });
    cx.update(|cx| assert_eq!(view.read(cx).layout.panes().len(), 1));
    assert!(task_panes(cx).is_empty());

    for (label, panes) in [("下に分割して出す", 2), ("タブで出す", 2)] {
        open_task(cx);
        ui(cx, window, |window, cx| window.click("detail-menu", cx));
        pick(cx, window, label);
        cx.update(|cx| assert_eq!(view.read(cx).layout.panes().len(), panes));
        let (pane, shown) = task_panes(cx)[0].clone();
        assert_eq!(shown.as_deref(), Some(id.as_str()));
        ui(cx, window, |window, cx| {
            window
                .within(("pane", pane as usize))
                .click("close-panel", cx)
        });
        cx.update(|cx| assert_eq!(view.read(cx).layout.panes().len(), 1));
    }

    open_task(cx);
    ui(cx, window, |window, cx| window.click("detail-menu", cx));
    pick(cx, window, "右に分割して出す");
    let (pane, _) = task_panes(cx)[0].clone();
    ui(cx, window, |window, cx| {
        window
            .within(("pane", pane as usize))
            .click("detail-menu", cx)
    });
    pick(cx, window, "一覧に戻す");
    assert!(task_panes(cx).is_empty());
    cx.update(|cx| {
        let child = view.read(cx).children[&pane].read(cx);
        assert_eq!(child.panel.as_deref(), Some(id.as_str()));
    });
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| v.close_pane(pane, window, cx))
    })
    .unwrap();
    cx.run_until_parked();

    open_task(cx);
    ui(cx, window, |window, cx| window.click("detail-menu", cx));
    pick(cx, window, "右に分割して出す");
    let (pane, _) = task_panes(cx)[0].clone();
    let before = cx.update(|cx| cx.windows().len());
    ui(cx, window, |window, cx| {
        window
            .within(("pane", pane as usize))
            .click("detail-menu", cx)
    });
    pick(cx, window, "別のウィンドウに出す");
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows().len()), before + 1);
    cx.update(|cx| assert_eq!(view.read(cx).layout.panes().len(), 1));
    assert!(task_panes(cx).is_empty());

    open_task(cx);
    let before = cx.update(|cx| cx.windows().len());
    ui(cx, window, |window, cx| window.click("detail-menu", cx));
    pick(cx, window, "別のウィンドウに出す");
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows().len()), before + 1);
    cx.update(|cx| assert!(view.read(cx).panel.is_none()));
    let moved = cx.update(|cx| {
        cx.windows()
            .into_iter()
            .filter_map(|w| w.downcast::<gpui_kit::base::Root>())
            .filter_map(|w| {
                let main: Entity<MainView> = w.read(cx).ok()?.view().clone().downcast().ok()?;
                let main = main.read(cx);
                Some((main.task_pane, main.panel.clone(), main.nav.clone()))
            })
            .next_back()
    });
    assert_eq!(moved, Some((true, Some(id.clone()), Nav::All)));
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum TaskSpot {
    Main,
    Pane,
    Window,
    Child,
}

struct TaskHere {
    window: AnyWindowHandle,
    root: Entity<MainView>,
    view: Entity<MainView>,
    pane: Option<u32>,
    app: Option<TestAppContext>,
}

impl TaskHere {
    fn cx(&self, cx: &TestAppContext) -> TestAppContext {
        self.app.clone().unwrap_or_else(|| cx.clone())
    }
}

thread_local! {
    static TASK_DB: std::cell::RefCell<Option<(tempfile::TempDir, std::path::PathBuf)>> =
        const { std::cell::RefCell::new(None) };
}

fn start_file(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    let mut store = Store::open(&path).unwrap();
    store.set_due_alert_hour(0).unwrap();
    cx.update(|cx| malakt_mahoz::init(store, cx));
    TASK_DB.with(|db| *db.borrow_mut() = Some((dir, path)));
}

fn start_task_child(cx: &mut TestAppContext) -> TestAppContext {
    let path = TASK_DB.with(|db| {
        db.borrow()
            .as_ref()
            .map(|(_, path)| path.clone())
            .expect("start_file で始める")
    });
    let child = cx.new_app();
    std::mem::forget(child.clone());
    let ((to_child, parent_in), (to_parent, child_in)) = malakt_mahoz::ipc::wire::pair();
    let me = cx.update(|cx| malakt_mahoz::ipc::add_child(to_child, parent_in, cx));
    child.update(|cx| malakt_mahoz::ipc::attach_parent(to_parent, child_in, me, |_| {}, cx));
    child.update(|cx| malakt_mahoz::init(Store::open(&path).unwrap(), cx));
    cx.run_until_parked();
    child
}

fn task_place(cx: &mut TestAppContext, spot: TaskSpot) -> TaskHere {
    task_place_sized(cx, spot, wide())
}

fn task_place_sized(cx: &mut TestAppContext, spot: TaskSpot, size: Size<Pixels>) -> TaskHere {
    let (window, root) = open(cx, size);
    let here = match spot {
        TaskSpot::Main => TaskHere {
            window,
            root: root.clone(),
            view: root,
            pane: None,
            app: None,
        },
        TaskSpot::Pane => {
            let id = cx
                .update_window(window, |_, window, cx| {
                    root.update(cx, |v, cx| {
                        let id = v.split_pane(malakt_core::panes::Dir::Right, window, cx);
                        v.pane_pick = None;
                        id
                    })
                })
                .unwrap();
            let view = cx.update(|cx| root.read(cx).children[&id].clone());
            TaskHere {
                window,
                root,
                view,
                pane: Some(id),
                app: None,
            }
        }
        TaskSpot::Window => {
            let (window, view) = open(cx, size);
            TaskHere {
                window,
                root: view.clone(),
                view,
                pane: None,
                app: None,
            }
        }
        TaskSpot::Child => {
            let mut child = start_task_child(cx);
            assert!(child.update(|cx| malakt_mahoz::ipc::is_child(cx)));
            let (window, view) = open(&mut child, size);
            TaskHere {
                window,
                root: view.clone(),
                view,
                pane: None,
                app: Some(child),
            }
        }
    };
    let mut on = here.cx(cx);
    let cx = &mut on;
    if spot == TaskSpot::Child {
        ui(cx, here.window, |window, cx| {
            assert!(window.try_find("nav-all").is_none());
            window.click("toggle-sidebar", cx);
        });
    }
    ui(cx, here.window, |window, cx| window.click("nav-all", cx));
    cx.update(|cx| assert_eq!(here.view.read(cx).nav, Nav::All));
    here
}

fn click_task_here(cx: &mut TestAppContext, here: &TaskHere, id: impl Into<gpui_kit::ElementId>) {
    let id = id.into();
    ui(cx, here.window, |window, cx| match here.pane {
        Some(pane) => window.within(("pane", pane as usize)).click(id.clone(), cx),
        None => window.click(id.clone(), cx),
    });
}

fn focus_task_here(cx: &mut TestAppContext, here: &TaskHere) {
    let view = here.view.clone();
    ui(cx, here.window, move |window, cx| {
        view.update(cx, |v, cx| {
            v.focus.focus(window, cx);
        })
    });
}

fn visible_here(cx: &mut TestAppContext, here: &TaskHere) -> usize {
    cx.update(|cx| here.view.read(cx).visible.len())
}

macro_rules! every_task_place {
    ($name:ident, $body:ident) => {
        mod $name {
            use super::*;
            #[gpui_kit::test]
            fn main_window(cx: &mut TestAppContext) {
                start(cx);
                $body(cx, TaskSpot::Main);
            }
            #[gpui_kit::test]
            fn pane(cx: &mut TestAppContext) {
                start(cx);
                $body(cx, TaskSpot::Pane);
            }
            #[gpui_kit::test]
            fn other_window(cx: &mut TestAppContext) {
                start(cx);
                $body(cx, TaskSpot::Window);
            }
            #[gpui_kit::test]
            fn another_process_window(cx: &mut TestAppContext) {
                start_file(cx);
                $body(cx, TaskSpot::Child);
            }
        }
    };
}

fn adds_and_opens_a_task_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let mut parent = cx.clone();
    let here = task_place(cx, spot);
    let mut on = here.cx(cx);
    let cx = &mut on;
    click_task_here(cx, &here, "quick-add");
    ui(cx, here.window, |window, cx| {
        window.input("たそうだこ", cx);
        window.press("enter", cx);
    });
    assert_eq!(all_tasks(cx).len(), 1);
    assert_eq!(visible_here(cx, &here), 1);
    click_task_here(cx, &here, ("title", 0usize));
    let id = all_tasks(cx)[0].id.clone();
    cx.update(|cx| {
        assert_eq!(here.view.read(cx).panel.as_deref(), Some(id.as_str()));
        if here.root != here.view {
            assert!(here.root.read(cx).panel.is_none());
        }
    });
    assert_eq!(all_tasks(&mut parent).len(), 1);
}
every_task_place!(
    every_task_place_adds_and_opens_a_task_here,
    adds_and_opens_a_task_here
);

fn found_here(
    cx: &mut TestAppContext,
    here: &TaskHere,
    id: impl Into<gpui_kit::ElementId>,
) -> bool {
    let id = id.into();
    let mut found = false;
    ui(cx, here.window, |window, _| {
        found = match here.pane {
            Some(pane) => window
                .within(("pane", pane as usize))
                .try_find(id)
                .is_some(),
            None => window.within("main-view").try_find(id).is_some(),
        }
    });
    found
}

fn marks_read_only_tasks_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let here = task_place(cx, spot);
    let mut on = here.cx(cx);
    let cx = &mut on;
    let (locked, open) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let s = &mut db.store;
            let ws = s.create_workspace(None, "猫で").unwrap().id;
            let account = s
                .add_caldav_account(
                    "https://dav.q7xk2mvp.example/dav/",
                    "u4hz9kqe",
                    "",
                    &[],
                    &[malakt_core::caldav::Found {
                        href: "/dav/r8vn2wtc/".into(),
                        name: "猫で".into(),
                        read_only: true,
                    }],
                )
                .unwrap();
            let cal = s.caldav_calendars(&account.id).unwrap().remove(0);
            s.link_caldav_calendar(&cal.id, Some(&ws)).unwrap();
            let mut make = |ws: Option<&str>, title: &str| {
                let draft = malakt_core::TaskDraft {
                    title: title.into(),
                    ..Default::default()
                };
                s.create_task(ws, &draft).unwrap().id
            };
            let ids = (make(Some(&ws), "吾輩は"), make(None, "猫である"));
            cx.notify();
            ids
        })
    });
    cx.run_until_parked();
    let row_of = |cx: &mut TestAppContext, id: &str| {
        cx.update(|cx| {
            let v = here.view.read(cx);
            v.visible.iter().position(|&i| v.tasks[i].id == id).unwrap()
        })
    };
    let (l, o) = (row_of(cx, &locked), row_of(cx, &open));
    assert!(found_here(cx, &here, ("read-only", l)));
    assert!(!found_here(cx, &here, ("read-only", o)));

    click_task_here(cx, &here, ("title", l));
    cx.run_until_parked();
    assert!(found_here(cx, &here, "detail-read-only"));
    let view = here.view.clone();
    cx.update(|cx| view.update(cx, |v, cx| v.close_panel(cx)));
    click_task_here(cx, &here, ("title", o));
    cx.run_until_parked();
    assert!(!found_here(cx, &here, "detail-read-only"));
}
every_task_place!(
    every_task_place_marks_read_only_tasks_here,
    marks_read_only_tasks_here
);

fn opening_a_task_here_reads_its_notices(cx: &mut TestAppContext, spot: TaskSpot) {
    let mut parent = cx.clone();
    let here = task_place(cx, spot);
    let mut on = here.cx(cx);
    let cx = &mut on;
    let today = malakt_core::view::today();
    let (a, b) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let s = &mut db.store;
            let me = s.people().unwrap().into_iter().find(|p| p.is_self).unwrap();
            let mut make = |title: &str| {
                let draft = malakt_core::TaskDraft {
                    title: title.into(),
                    due: Some(today.clone()),
                    assignee_ids: vec![me.id.clone()],
                    ..Default::default()
                };
                s.create_task(None, &draft).unwrap().id
            };
            let ids = (make("吾輩は"), make("猫である"));
            s.sweep_due_alerts(malakt_core::now_ms() / 1000).unwrap();
            cx.notify();
            ids
        })
    });
    cx.run_until_parked();
    let unread = |cx: &mut TestAppContext| {
        store(cx, |s| {
            s.notices(10)
                .unwrap()
                .into_iter()
                .filter(|n| n.is_unread())
                .filter_map(|n| n.task_id)
                .collect::<Vec<_>>()
        })
    };
    let mut both = unread(cx);
    both.sort();
    let mut want = vec![a.clone(), b.clone()];
    want.sort();
    assert_eq!(both, want);
    cx.update(|cx| assert_eq!(here.view.read(cx).unread_notices, 2));

    let ix = cx.update(|cx| {
        let v = here.view.read(cx);
        v.visible.iter().position(|&i| v.tasks[i].id == a).unwrap()
    });
    click_task_here(cx, &here, ("title", ix));
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(here.view.read(cx).panel.as_deref(), Some(a.as_str())));
    assert_eq!(unread(cx), std::slice::from_ref(&b));
    cx.update(|cx| assert_eq!(here.view.read(cx).unread_notices, 1));
    assert_eq!(unread(&mut parent), std::slice::from_ref(&b));

    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let s = &mut db.store;
            let mut draft = malakt_core::TaskDraft::from(&s.task(&a).unwrap());
            draft.due = Some(malakt_core::view::add_days(&today, 1));
            s.update_task(&a, &draft).unwrap();
            s.set_due_alert_date(&[0, 1]).unwrap();
            s.sweep_due_alerts(malakt_core::now_ms() / 1000).unwrap();
            cx.notify();
        })
    });
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(here.view.read(cx).panel.as_deref(), Some(a.as_str())));
    let mut both = unread(cx);
    both.sort();
    assert_eq!(both, want);
    let view = here.view.clone();
    cx.update(|cx| view.update(cx, |v, cx| v.close_panel(cx)));
    let ix = cx.update(|cx| {
        let v = here.view.read(cx);
        v.visible.iter().position(|&i| v.tasks[i].id == a).unwrap()
    });
    click_task_here(cx, &here, ("title", ix));
    cx.run_until_parked();
    assert_eq!(unread(cx), std::slice::from_ref(&b));
}
every_task_place!(
    every_task_place_reads_the_notices_of_an_opened_task,
    opening_a_task_here_reads_its_notices
);

fn a_bot_comment_on_a_task_shown_here_is_read(cx: &mut TestAppContext, spot: TaskSpot) {
    let mut parent = cx.clone();
    let here = task_place(cx, spot);
    let mut on = here.cx(cx);
    let cx = &mut on;
    let today = malakt_core::view::today();
    let answer = |cx: &mut TestAppContext, task: &str, chat: &str| {
        let (task, chat) = (task.to_owned(), chat.to_owned());
        cx.update(|cx| {
            db::shared(cx).update(cx, |db, cx| {
                assert!(db
                    .store
                    .add_bot_comment_notice("吾輩は", "猫である", &chat, &chat, &task)
                    .unwrap());
                cx.notify();
            })
        });
        cx.run_until_parked();
    };
    let (a, b) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let s = &mut db.store;
            let me = s.people().unwrap().into_iter().find(|p| p.is_self).unwrap();
            let mut make = |title: &str| {
                let draft = malakt_core::TaskDraft {
                    title: title.into(),
                    due: Some(today.clone()),
                    assignee_ids: vec![me.id.clone()],
                    ..Default::default()
                };
                s.create_task(None, &draft).unwrap().id
            };
            let ids = (make("名前は"), make("まだ無い"));
            cx.notify();
            ids
        })
    });
    cx.run_until_parked();
    let unread = |cx: &mut TestAppContext| {
        store(cx, |s| {
            s.notices(10)
                .unwrap()
                .into_iter()
                .filter(|n| n.is_unread() && n.kind == malakt_core::notice::NoticeKind::BotCheckIn)
                .filter_map(|n| n.task_id)
                .collect::<Vec<_>>()
        })
    };
    answer(cx, &a, "q7xk2mvp");
    assert_eq!(unread(cx), std::slice::from_ref(&a));

    let ix = cx.update(|cx| {
        let v = here.view.read(cx);
        v.visible.iter().position(|&i| v.tasks[i].id == a).unwrap()
    });
    click_task_here(cx, &here, ("title", ix));
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(here.view.read(cx).panel.as_deref(), Some(a.as_str())));
    assert!(unread(cx).is_empty());

    answer(cx, &a, "m2vx8rjd");
    answer(cx, &b, "w9tz4bnc");
    assert_eq!(unread(cx), std::slice::from_ref(&b));
    let listed = cx.update(|cx| {
        here.view
            .read(cx)
            .notices
            .iter()
            .filter(|n| n.is_unread() && n.kind == malakt_core::notice::NoticeKind::BotCheckIn)
            .filter_map(|n| n.task_id.clone())
            .collect::<Vec<_>>()
    });
    assert_eq!(listed, std::slice::from_ref(&b));
    assert_eq!(unread(&mut parent), std::slice::from_ref(&b));
}
every_task_place!(
    every_task_place_reads_a_bot_comment_on_the_shown_task,
    a_bot_comment_on_a_task_shown_here_is_read
);

fn keys_pick_and_open_a_task_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let here = task_place(cx, spot);
    let mut on = here.cx(cx);
    let cx = &mut on;
    click_task_here(cx, &here, "quick-add");
    for title in ["それは", "た時ば"] {
        ui(cx, here.window, |window, cx| {
            window.input(title, cx);
            window.press("enter", cx);
        });
    }
    assert_eq!(visible_here(cx, &here), 2);
    focus_task_here(cx, &here);
    ui(cx, here.window, |window, cx| {
        window.press("down", cx);
        window.press("down", cx);
    });
    cx.update(|cx| assert_eq!(here.view.read(cx).cursor_index(), Some(1)));
    ui(cx, here.window, |window, cx| window.press("enter", cx));
    let second = cx.update(|cx| {
        let v = here.view.read(cx);
        v.tasks[v.visible[1]].id.clone()
    });
    cx.update(|cx| {
        assert_eq!(here.view.read(cx).panel.as_deref(), Some(second.as_str()));
    });
}
every_task_place!(
    every_task_place_picks_and_opens_a_task_with_keys,
    keys_pick_and_open_a_task_here
);

fn a_dialog_here_holds_the_keys(cx: &mut TestAppContext, spot: TaskSpot) {
    let here = task_place(cx, spot);
    let mut on = here.cx(cx);
    let cx = &mut on;
    click_task_here(cx, &here, "quick-add");
    for title in ["それは", "た時ば"] {
        ui(cx, here.window, |window, cx| {
            window.input(title, cx);
            window.press("enter", cx);
        });
    }
    focus_task_here(cx, &here);
    ui(cx, here.window, |window, cx| window.press("down", cx));
    ui(cx, here.window, |window, cx| window.press("delete", cx));
    cx.update(|cx| {
        assert!(matches!(here.view.read(cx).modal, Modal::DeleteTasks(_)));
    });
    let before = cx.update(|cx| here.view.read(cx).cursor_index());
    assert_eq!(before, Some(0));
    ui(cx, here.window, |window, cx| {
        window.press("down", cx);
        window.press("down", cx);
    });
    cx.update(|cx| assert_eq!(here.view.read(cx).cursor_index(), before));
    ui(cx, here.window, |window, cx| window.press("escape", cx));
    cx.update(|cx| assert_eq!(here.view.read(cx).modal, Modal::None));
    assert_eq!(all_tasks(cx).len(), 2);
}
every_task_place!(
    every_task_place_holds_the_keys_under_a_dialog,
    a_dialog_here_holds_the_keys
);

fn escape_closes_the_detail_pickers_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let here = task_place(cx, spot);
    let mut on = here.cx(cx);
    let cx = &mut on;
    click_task_here(cx, &here, "quick-add");
    ui(cx, here.window, |window, cx| {
        window.input("た感じがあ", cx);
        window.press("enter", cx);
    });
    click_task_here(cx, &here, ("title", 0usize));
    let id = all_tasks(cx)[0].id.clone();
    let state = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let v = here.view.read(cx);
            (
                v.date_pick.is_some(),
                v.estimate_pick.is_some(),
                v.panel.clone(),
            )
        })
    };

    let root_modal = |cx: &mut TestAppContext| cx.update(|cx| here.root.read(cx).modal.clone());

    click_task_here(cx, &here, "due-value");
    assert_eq!(state(cx), (true, false, Some(id.clone())));
    ui(cx, here.window, |window, cx| window.press("escape", cx));
    assert_eq!(state(cx), (false, false, Some(id.clone())));

    click_task_here(cx, &here, "due-value");
    ui(cx, here.window, |window, cx| {
        window.press("secondary-,", cx)
    });
    assert_eq!(root_modal(cx), Modal::Appearance);
    assert_eq!(state(cx), (true, false, Some(id.clone())));
    ui(cx, here.window, |window, cx| window.press("escape", cx));
    assert_eq!(root_modal(cx), Modal::None);
    assert_eq!(state(cx), (true, false, Some(id.clone())));
    ui(cx, here.window, |window, cx| window.press("escape", cx));
    assert_eq!(state(cx), (false, false, Some(id.clone())));

    click_task_here(cx, &here, "estimate-value");
    assert_eq!(state(cx), (false, true, Some(id.clone())));
    ui(cx, here.window, |window, cx| window.press("escape", cx));
    assert_eq!(state(cx), (false, false, Some(id.clone())));

    ui(cx, here.window, |window, cx| window.press("escape", cx));
    assert_eq!(state(cx), (false, false, None));
    assert_eq!(all_tasks(cx)[0].due, None);
    assert_eq!(all_tasks(cx)[0].estimate, None);
}
every_task_place!(
    every_task_place_closes_the_detail_pickers_with_escape,
    escape_closes_the_detail_pickers_here
);

fn the_detail_menu_works_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let here = task_place(cx, spot);
    let mut on = here.cx(cx);
    let cx = &mut on;
    click_task_here(cx, &here, "quick-add");
    ui(cx, here.window, |window, cx| {
        window.input("たそうだこ", cx);
        window.press("enter", cx);
    });
    click_task_here(cx, &here, ("title", 0usize));
    click_task_here(cx, &here, "detail-menu");
    pick(cx, here.window, "右に分割して出す");
    let id = all_tasks(cx)[0].id.clone();
    cx.update(|cx| {
        let root = here.root.read(cx);
        assert!(here.view.read(cx).panel.is_none());
        let shown: Vec<_> = root
            .children
            .values()
            .filter(|c| c.read(cx).task_pane)
            .map(|c| c.read(cx).panel.clone())
            .collect();
        assert_eq!(shown, [Some(id.clone())]);
    });
}
every_task_place!(
    every_task_place_moves_the_detail_from_its_menu,
    the_detail_menu_works_here
);

fn a_workspace_works_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let ws = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store.create_workspace(None, "族であったそ").unwrap().id
        })
    });
    let here = task_place(cx, spot);
    let mut on = here.cx(cx);
    let cx = &mut on;
    let view = here.view.clone();
    let to = ws.clone();
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(to), cx)));
    ui(cx, here.window, |_, _| {});
    cx.update(|cx| assert_eq!(here.root.read(cx).shown_nav(cx), Nav::Workspace(ws.clone())));

    click_task_here(cx, &here, "ws-settings");
    cx.update(|cx| {
        assert_eq!(
            here.view.read(cx).modal,
            Modal::WorkspaceSettings(ws.clone())
        );
    });
    click_task_here(cx, &here, "ws-settings-save");
    cx.update(|cx| assert_eq!(here.view.read(cx).modal, Modal::None));

    click_task_here(cx, &here, "ws-delete");
    cx.update(|cx| {
        assert_eq!(here.view.read(cx).modal, Modal::DeleteWorkspace(ws.clone()));
    });
    focus_task_here(cx, &here);
    ui(cx, here.window, |window, cx| window.press("escape", cx));
    cx.update(|cx| assert_eq!(here.view.read(cx).modal, Modal::None));

    click_task_here(cx, &here, "quick-add");
    ui(cx, here.window, |window, cx| {
        window.input("た所でニャ", cx);
        window.press("enter", cx);
    });
    let tasks = all_tasks(cx);
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].workspace_id.as_deref(), Some(ws.as_str()));
}
every_task_place!(
    every_task_place_handles_its_workspace,
    a_workspace_works_here
);

fn copies_and_edits_a_comment_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let here = task_place(cx, spot);
    let mut on = here.cx(cx);
    let cx = &mut on;
    let comment = cx.update(|cx| {
        here.view.update(cx, |v, cx| {
            v.write(cx, |s| {
                let task = s.add_task_in(None, "食うという話で")?;
                s.add_comment(
                    &task.id,
                    None,
                    "会場はwybqrlivにした\nした所 18 時から\n40 しその当",
                )
            })
            .unwrap()
        })
    });
    let view = here.view.clone();
    let id = comment.id.clone();
    ui(cx, here.window, move |window, cx| {
        view.update(cx, |v, cx| v.open_comment(&id, window, cx))
    });
    ui(cx, here.window, |_, _| {});
    cx.update(|cx| {
        let v = here.view.read(cx);
        assert_eq!(
            v.panel.as_deref(),
            Some(comment.task_id.as_str()),
            "{spot:?}"
        );
        assert_eq!(
            v.comment_focus.as_ref().map(|f| f.id.clone()),
            Some(comment.id.clone()),
            "{spot:?}"
        );
    });
    click_task_here(cx, &here, ("comment-link", 0usize));
    let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|c| c.text()));
    assert_eq!(
        copied,
        Some(malakt_core::commentlink::url(&comment.id)),
        "{spot:?}"
    );
    let pane = here.pane;
    let bounds = move |cx: &mut TestAppContext, id: (&'static str, usize)| {
        cx.update_window(here.window, move |_, window, cx| {
            window.render_frame(cx);
            match pane {
                Some(pane) => window.within(("pane", pane as usize)).find(id).bounds(),
                None => window.find(id).bounds(),
            }
        })
        .unwrap()
    };
    let read = bounds(cx, ("comment-text", 0));
    click_task_here(cx, &here, ("edit-comment", 0usize));
    cx.update(|cx| {
        assert_eq!(
            here.view.read(cx).editing_comment.as_deref(),
            Some(comment.id.as_str()),
            "{spot:?}"
        )
    });
    let card = bounds(cx, ("comment", 0));
    let input = bounds(cx, ("comment-edit-input", 0));
    assert!(
        input.left() >= card.left() && input.top() >= card.top() && input.bottom() <= card.bottom(),
        "{spot:?}: {input:?} は {card:?} けは記憶してい"
    );
    cx.update(|cx| {
        assert_eq!(
            here.view.read(cx).comment_edit_floor,
            Some(read.size.height + px(16.)),
            "{spot:?}"
        )
    });
    assert!(
        input.size.height >= read.size.height + px(16.),
        "{spot:?}: いる吾輩はここで始め {input:?} が本文 {read:?} 生という"
    );
    let view = here.view.clone();
    ui(cx, here.window, move |window, cx| {
        view.update(cx, |v, cx| {
            v.inputs
                .comment_edit
                .update(cx, |s, cx| s.set_value("た所でニャーニ", window, cx))
        })
    });
    ui(cx, here.window, |window, cx| {
        window.press("end", cx);
        window.input("た", cx);
    });
    cx.update(|cx| assert_eq!(here.view.read(cx).comment_edit_floor, None, "{spot:?}"));
    ui(cx, here.window, |window, cx| {
        window.press("secondary-enter", cx)
    });
    let body = cx.update(|cx| {
        db::shared(cx)
            .read(cx)
            .store
            .comment(&comment.id)
            .unwrap()
            .body
    });
    assert_eq!(body, "た所でニャーニた", "{spot:?}");
    cx.update(|cx| assert_eq!(here.view.read(cx).editing_comment, None, "{spot:?}"));
}
every_task_place!(
    every_task_place_copies_and_edits_a_comment_here,
    copies_and_edits_a_comment_here
);

fn previews_and_widens_a_comment_edit_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let here = task_place(cx, spot);
    let mut on = here.cx(cx);
    let cx = &mut on;
    let comment = cx.update(|cx| {
        here.view.update(cx, |v, cx| {
            v.write(cx, |s| {
                let task = s.add_task_in(None, "名前はまだ無い")?;
                s.add_comment(&task.id, None, "吾輩は**猫**である")
            })
            .unwrap()
        })
    });
    let view = here.view.clone();
    let id = comment.id.clone();
    ui(cx, here.window, move |window, cx| {
        view.update(cx, |v, cx| v.open_comment(&id, window, cx))
    });
    ui(cx, here.window, |_, _| {});
    click_task_here(cx, &here, ("edit-comment", 0usize));
    let ring = cx.update(|cx| {
        use gpui_kit::component::ActiveTheme as _;
        cx.theme().ring
    });
    let found = border_here(cx, &here, "edit-write");
    assert!(
        !found.is_empty()
            && found.iter().all(|c| {
                (c.h - ring.h).abs() < 0.002
                    && (c.s - ring.s).abs() < 0.002
                    && (c.l - ring.l).abs() < 0.002
            }),
        "{spot:?}"
    );
    assert!(
        compose_bounds_here(cx, &here, "edit-grip").is_some(),
        "{spot:?}"
    );

    click_task_here(cx, &here, "edit-preview");
    assert!(
        shown_here(cx, &here, "edit-preview-body").is_some(),
        "{spot:?}"
    );
    assert!(shown_here(cx, &here, "edit-body").is_none(), "{spot:?}");
    assert!(
        cx.update(|cx| here.view.read(cx).editing_comment.clone()) == Some(comment.id.clone()),
        "{spot:?}"
    );
    click_task_here(cx, &here, "edit-write");
    assert!(shown_here(cx, &here, "edit-body").is_some(), "{spot:?}");

    click_task_here(cx, &here, "edit-wide");
    assert!(
        compose_bounds_here(cx, &here, "compose-wide").is_some(),
        "{spot:?}"
    );
    assert!(shown_here(cx, &here, "detail-title").is_none(), "{spot:?}");
    assert!(
        compose_bounds_here(cx, &here, "edit-attach").is_some(),
        "{spot:?}"
    );
    ui(cx, here.window, |window, cx| window.press("escape", cx));
    assert!(
        compose_bounds_here(cx, &here, "compose-wide").is_none(),
        "{spot:?}"
    );
    assert_eq!(
        cx.update(|cx| here.view.read(cx).editing_comment.clone()),
        Some(comment.id.clone()),
        "{spot:?}"
    );

    click_task_here(cx, &here, "edit-wide");
    let view = here.view.clone();
    ui(cx, here.window, move |window, cx| {
        view.update(cx, |v, cx| {
            v.inputs.comment_edit.update(cx, |s, cx| {
                s.set_value("吾輩は猫である。名前はまだ無い。", window, cx)
            })
        })
    });
    click_task_here(cx, &here, ("comment-edit-save", 0usize));
    assert_eq!(
        cx.update(|cx| {
            db::shared(cx)
                .read(cx)
                .store
                .comment(&comment.id)
                .unwrap()
                .body
        }),
        "吾輩は猫である。名前はまだ無い。",
        "{spot:?}"
    );
    assert!(
        compose_bounds_here(cx, &here, "compose-wide").is_none(),
        "{spot:?}"
    );
    assert!(shown_here(cx, &here, "detail-title").is_some(), "{spot:?}");
}
every_task_place!(
    every_task_place_previews_and_widens_a_comment_edit,
    previews_and_widens_a_comment_edit_here
);

fn opens_the_newest_comment_from_the_table_here(cx: &mut TestAppContext, spot: TaskSpot) {
    use malakt_core::NewComment;
    use malakt_mahoz::state::Column;
    use malakt_mahoz::theme::{self, Layout};
    let here = task_place_sized(cx, spot, win(3200., 900.));
    let mut on = here.cx(cx);
    let cx = &mut on;
    cx.update(|cx| theme::apply_layout(&Layout::PATTERNS[1], cx).unwrap());
    let view = here.view.clone();
    cx.update(|cx| view.update(cx, |v, cx| v.toggle_column(Column::Assignee, cx)));
    let (other, busy, root, reply) = cx.update(|cx| {
        here.view.update(cx, |v, cx| {
            v.write(cx, |s| {
                let other = s.add_task_in(None, "浮いた時ばか")?;
                let busy = s.add_task_in(None, "食うという話で")?;
                let root = s.add_comment_with(
                    &busy.id,
                    None,
                    &NewComment {
                        body: "wybqrlivたそうだこの書生とい？".into(),
                        review: true,
                        ..Default::default()
                    },
                )?;
                let reply = s.add_comment_with(
                    &busy.id,
                    None,
                    &NewComment {
                        body: "wybqrlivにした".into(),
                        reply_to: Some(root.id.clone()),
                        ..Default::default()
                    },
                )?;
                s.set_comment_resolved(&root.id, true)?;
                Ok((other.id, busy.id, root.id, reply.id))
            })
            .unwrap()
        })
    });
    cx.run_until_parked();
    let row_of = |cx: &mut TestAppContext, id: &str| -> usize {
        cx.update(|cx| {
            let v = here.view.read(cx);
            v.visible.iter().position(|&i| v.tasks[i].id == id).unwrap()
        })
    };
    let (busy_ix, other_ix) = (row_of(cx, &busy), row_of(cx, &other));
    ui(cx, here.window, |_, _| {});
    ui(cx, here.window, |window, _| {
        let mut found = |id| match here.pane {
            Some(pane) => window
                .within(("pane", pane as usize))
                .try_find(id)
                .is_some(),
            None => window.try_find(id).is_some(),
        };
        assert!(!found(("comment-count", other_ix)), "{spot:?}");
        assert!(found(("comment-count", busy_ix)), "{spot:?}");
    });
    cx.update(|cx| {
        let v = here.view.read(cx);
        let task = v.tasks.iter().find(|t| t.id == busy).unwrap();
        assert_eq!(task.comments.count, 2, "{spot:?}");
        assert_eq!(
            task.comments.last.as_ref().map(|c| c.id.clone()),
            Some(reply.clone()),
            "{spot:?}"
        );
    });
    for cell in ["comment-count", "last-comment"] {
        click_task_here(cx, &here, ("title", other_ix));
        cx.update(|cx| {
            let v = here.view.read(cx);
            assert_eq!(v.panel.as_deref(), Some(other.as_str()), "{spot:?}");
            assert!(!v.expanded_threads.contains(&root), "{spot:?}");
        });
        if cell == "last-comment" {
            let view = here.view.clone();
            cx.update(|cx| {
                view.update(cx, |v, cx| {
                    for column in [Column::Due, Column::Priority, Column::LastComment] {
                        v.toggle_column(column, cx);
                    }
                })
            });
        }
        let ix = row_of(cx, &busy);
        click_task_here(cx, &here, (cell, ix));
        cx.update(|cx| {
            let v = here.view.read(cx);
            assert_eq!(v.panel.as_deref(), Some(busy.as_str()), "{spot:?} {cell}");
            assert_eq!(
                v.comment_focus.as_ref().map(|f| f.id.as_str()),
                Some(reply.as_str()),
                "{spot:?} {cell}"
            );
            assert!(v.expanded_threads.contains(&root), "{spot:?} {cell}");
            if here.root != here.view {
                assert!(here.root.read(cx).panel.is_none(), "{spot:?} {cell}");
            }
        });
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(3));
        cx.run_until_parked();
        cx.update(|cx| assert!(here.view.read(cx).comment_focus.is_none(), "{spot:?}"));
        let view = here.view.clone();
        cx.update(|cx| view.update(cx, |v, cx| v.close_panel(cx)));
        cx.run_until_parked();
    }
}
every_task_place!(
    every_task_place_opens_the_newest_comment_from_the_table,
    opens_the_newest_comment_from_the_table_here
);

fn round_corners_show_what_is_around(cx: &mut TestAppContext, window: AnyWindowHandle, at: &str) {
    for scale in [1., 1.25, 1.5, 1.75, 2.] {
        cx.simulate_window_scale(window, scale);
        cx.run_until_parked();
        ui(cx, window, |_, _| {});
        let leaks = cx
            .update_window(window, |_, window, _| window.corner_leaks())
            .unwrap();
        assert!(leaks.is_empty(), "{at} {scale} {leaks:?}");
        cx.simulate_window_frame(window);
        cx.run_until_parked();
        let leaks = cx
            .update_window(window, |_, window, _| window.corner_leaks())
            .unwrap();
        assert!(leaks.is_empty(), "{at} {scale} {leaks:?}");
    }
}

fn keeps_its_content_inside_the_round_corners_here(cx: &mut TestAppContext, spot: TaskSpot) {
    use malakt_mahoz::theme::{self, Choice};
    cx.update(|cx| theme::set_floating(true, cx).unwrap());
    let here = task_place(cx, spot);
    let mut on = here.cx(cx);
    let cx = &mut on;
    let view = here.view.clone();
    let task = cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| {
                for _ in 0..40 {
                    s.add_task_in(None, "q7xk2mvp")?;
                }
                s.add_task_in(None, "吾輩は猫である。")
            })
            .unwrap()
        })
    });
    cx.run_until_parked();
    for choice in [Choice::Light, Choice::Dark] {
        ui(cx, here.window, |window, cx| {
            theme::set(choice, window, cx).unwrap()
        });
        round_corners_show_what_is_around(cx, here.window, &format!("{spot:?} {choice:?}"));
        open_detail_here(cx, &here, &task.id);
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
        round_corners_show_what_is_around(cx, here.window, &format!("{spot:?} {choice:?}"));
        let view = here.view.clone();
        cx.update(|cx| view.update(cx, |v, cx| v.close_panel(cx)));
        cx.run_until_parked();
    }
}
every_task_place!(
    every_task_place_keeps_its_content_inside_the_round_corners,
    keeps_its_content_inside_the_round_corners_here
);

fn open_detail_here(cx: &mut TestAppContext, here: &TaskHere, task: &str) {
    let view = here.view.clone();
    let id = task.to_owned();
    ui(cx, here.window, move |window, cx| {
        view.update(cx, |v, cx| v.open_panel(&id, window, cx))
    });
}

fn reveal_composer_here(cx: &mut TestAppContext, here: &TaskHere) {
    let pane = here.pane;
    ui(cx, here.window, move |window, cx| {
        let delta = gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-20000.)));
        let mut window = match pane {
            Some(pane) => window.within(("pane", pane as usize)),
            None => window.within("main-view"),
        };
        let over = ["comment-submit", "comment-report", "report-write"]
            .into_iter()
            .find(|id| window.try_find(*id).is_some_and(|found| found.visible()))
            .unwrap_or("detail-title");
        window.scroll(over, delta, cx);
    });
}

fn write_comment_here(cx: &mut TestAppContext, here: &TaskHere, text: &str) {
    let view = here.view.clone();
    let text = text.to_owned();
    ui(cx, here.window, move |window, cx| {
        view.update(cx, |v, cx| {
            v.inputs
                .comment
                .update(cx, |s, cx| s.set_value(text, window, cx))
        })
    });
}

fn fills_over(window: &gpui_kit::Window, bounds: gpui_kit::Bounds<Pixels>) -> Vec<gpui_kit::Hsla> {
    let bounds = bounds.scale(window.scale_factor());
    window
        .painted_quads()
        .into_iter()
        .filter(|quad| {
            (quad.bounds.origin.x.0 - bounds.origin.x.0).abs() < 3.
                && (quad.bounds.origin.y.0 - bounds.origin.y.0).abs() < 3.
                && (quad.bounds.size.width.0 - bounds.size.width.0).abs() < 6.
                && (quad.bounds.size.height.0 - bounds.size.height.0).abs() < 6.
        })
        .filter_map(|quad| quad.background.as_solid())
        .filter(|color| color.a > 0.)
        .collect()
}

fn filled_with(fill: &[gpui_kit::Hsla], color: gpui_kit::Hsla) -> bool {
    !fill.is_empty()
        && fill
            .iter()
            .all(|found| found.a > 0.99 && gpui_kit::Hsla { a: 1., ..*found } == color)
}

fn fill_of(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    id: &'static str,
) -> Vec<gpui_kit::Hsla> {
    cx.update_window(window, |_, window, _| {
        let bounds = window.find(id).bounds();
        fills_over(window, bounds)
    })
    .unwrap()
}

fn fill_here(
    cx: &mut TestAppContext,
    here: &TaskHere,
    id: impl Into<gpui_kit::ElementId>,
) -> Vec<gpui_kit::Hsla> {
    let pane = here.pane;
    let id = id.into();
    cx.update_window(here.window, |_, window, _| {
        let bounds = match pane {
            Some(pane) => window.within(("pane", pane as usize)).find(id).bounds(),
            None => window.find(id).bounds(),
        };
        fills_over(window, bounds)
    })
    .unwrap()
}

fn task_and_comments(
    cx: &mut TestAppContext,
    id: &str,
) -> (malakt_core::Task, Vec<malakt_core::Comment>) {
    cx.update(|cx| {
        let db = db::shared(cx).read(cx);
        (db.store.task(id).unwrap(), db.store.comments(id).unwrap())
    })
}

fn notice_here(cx: &mut TestAppContext, here: &TaskHere) -> Option<String> {
    cx.update(|cx| here.view.read(cx).notice.as_ref().map(|n| n.to_string()))
}

fn comments_and_completes_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let here = task_place(cx, spot);
    let mut on = here.cx(cx);
    let cx = &mut on;
    let (task, me, phj6yuzl) = cx.update(|cx| {
        here.view.update(cx, |v, cx| {
            v.write(cx, |s| {
                let me = s.create_person("自分", true)?.id;
                let phj6yuzl = s.create_person("zcqb7stw", false)?.id;
                let task = s.create_task(
                    None,
                    &malakt_core::TaskDraft {
                        title: "食うという話で".into(),
                        assignee_ids: vec![me.clone(), phj6yuzl.clone()],
                        ..Default::default()
                    },
                )?;
                Ok((task, me, phj6yuzl))
            })
            .unwrap()
        })
    });
    open_detail_here(cx, &here, &task.id);
    let success = cx.update(|cx| gpui_kit::component::ActiveTheme::theme(cx).success);
    let fill = fill_here(cx, &here, "to-completed");
    assert!(filled_with(&fill, success), "{spot:?} {fill:?}");
    let actions = |cx: &mut TestAppContext| cx.update(|cx| here.view.read(cx).comment_actions(cx));
    let notes = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let v = here.view.read(cx);
            (v.complete_note_text(), v.reopen_note_text())
        })
    };

    assert_eq!(
        actions(cx),
        [
            (Status::Completed, "自分の分を完了にする"),
            (Status::Cancelled, "中止にする")
        ],
        "{spot:?}"
    );
    assert_eq!(
        notes(cx),
        (
            Some("自分の分を完了にします（残り: zcqb7stw さん）".into()),
            None
        ),
        "{spot:?}"
    );
    write_comment_here(cx, &here, "のは時々我々");
    assert_eq!(
        actions(cx),
        [
            (Status::Completed, "コメントして自分の分を完了"),
            (Status::Cancelled, "中止にしてコメント")
        ],
        "{spot:?}"
    );
    reveal_composer_here(cx, &here);
    let fill = fill_here(cx, &here, "comment-complete");
    assert!(filled_with(&fill, success), "{spot:?} {fill:?}");
    click_task_here(cx, &here, "comment-complete");
    let (t, comments) = task_and_comments(cx, &task.id);
    assert_eq!(
        (t.status, t.done_count()),
        (Status::NeedsAction, (1, 2)),
        "{spot:?}"
    );
    assert!(t.is_done_by(&me), "{spot:?}");
    assert_eq!(comments.len(), 1, "{spot:?}");
    assert_eq!(comments[0].body, "のは時々我々", "{spot:?}");
    assert!(comments[0].is_completion_report(), "{spot:?}");
    cx.update(|cx| {
        assert_eq!(
            here.view.read(cx).inputs.comment.read(cx).value().as_ref(),
            "",
            "{spot:?}"
        )
    });
    assert_eq!(
        notice_here(cx, &here).as_deref(),
        Some("自分の分を完了にしました（1/2 人）。"),
        "{spot:?}"
    );

    assert_eq!(
        notes(cx),
        (
            Some("自分の分はすでに完了しています（残り: zcqb7stw さん）".into()),
            None
        ),
        "{spot:?}"
    );
    ui(cx, here.window, |window, _| {
        assert!(window.try_find("to-completed").is_none_or(|f| !f.visible()))
    });

    let view = here.view.clone();
    let id = task.id.clone();
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| s.set_assignee_done(&id, &phj6yuzl, true))
        })
    });
    cx.run_until_parked();
    assert_eq!(actions(cx), [(Status::NeedsAction, "再開する")], "{spot:?}");
    assert_eq!(
        notes(cx),
        (
            None,
            Some("自分の分だけを未完了に戻します（ほかの担当者の分は完了のままです）")
        ),
        "{spot:?}"
    );
    write_comment_here(cx, &here, "た感じがあった");
    assert_eq!(
        actions(cx),
        [(Status::NeedsAction, "再開してコメント")],
        "{spot:?}"
    );
    reveal_composer_here(cx, &here);
    click_task_here(cx, &here, "comment-reopen");
    let (t, comments) = task_and_comments(cx, &task.id);
    assert_eq!(
        (t.status, t.done_count()),
        (Status::InProcess, (1, 2)),
        "{spot:?}"
    );
    assert!(!t.is_done_by(&me) && t.is_done_by(&phj6yuzl), "{spot:?}");
    assert_eq!(comments[1].status, Some(Status::NeedsAction), "{spot:?}");
    assert_eq!(
        notice_here(cx, &here).as_deref(),
        Some("自分の分を未完了に戻しました。"),
        "{spot:?}"
    );

    write_comment_here(cx, &here, "考もなかっ");
    reveal_composer_here(cx, &here);
    click_task_here(cx, &here, "comment-cancelled");
    let (t, comments) = task_and_comments(cx, &task.id);
    assert_eq!(t.status, Status::Cancelled, "{spot:?}");
    assert_eq!(comments[2].status, Some(Status::Cancelled), "{spot:?}");
    assert_eq!(
        notice_here(cx, &here).as_deref(),
        Some("状態を「中止」にしました。"),
        "{spot:?}"
    );
    assert_eq!(actions(cx), [(Status::NeedsAction, "再開する")], "{spot:?}");
}
every_task_place!(
    every_task_place_comments_and_completes_here,
    comments_and_completes_here
);

fn border_here(
    cx: &mut TestAppContext,
    here: &TaskHere,
    id: impl Into<gpui_kit::ElementId>,
) -> Vec<gpui_kit::Hsla> {
    let pane = here.pane;
    let id = id.into();
    cx.update_window(here.window, |_, window, _| {
        let bounds = match pane {
            Some(pane) => window.within(("pane", pane as usize)).find(id).bounds(),
            None => window.find(id).bounds(),
        };
        let bounds = bounds.scale(window.scale_factor());
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| {
                (quad.bounds.origin.x.0 - bounds.origin.x.0).abs() < 3.
                    && (quad.bounds.origin.y.0 - bounds.origin.y.0).abs() < 3.
                    && (quad.bounds.size.width.0 - bounds.size.width.0).abs() < 6.
                    && (quad.bounds.size.height.0 - bounds.size.height.0).abs() < 6.
                    && quad.border_widths.top.0 > 0.
            })
            .map(|quad| quad.border_color)
            .collect()
    })
    .unwrap()
}

fn shows_comments_as_chat_bubbles_here(cx: &mut TestAppContext, spot: TaskSpot) {
    use gpui_kit::component::ActiveTheme as _;
    use malakt_mahoz::theme;
    let here = task_place(cx, spot);
    let mut on = here.cx(cx);
    let cx = &mut on;
    let task = cx.update(|cx| {
        here.view.update(cx, |v, cx| {
            v.write(cx, |s| {
                let me = s.create_person("q7xk2mvp", true)?.id;
                let other = s.create_person("zcqb7stw", false)?.id;
                let task = s.create_task(
                    None,
                    &malakt_core::TaskDraft {
                        title: "吾輩は猫である".into(),
                        ..Default::default()
                    },
                )?;
                s.add_comment(&task.id, Some(&other), "名前はまだ無い")?;
                s.add_comment(&task.id, Some(&me), "どこで生れたか")?;
                s.add_comment(&task.id, Some(&me), "とんと見当がつかぬ")?;
                Ok(task)
            })
            .unwrap()
        })
    });
    open_detail_here(cx, &here, &task.id);
    for choice in [theme::Choice::Light, theme::Choice::Dark] {
        ui(cx, here.window, move |window, cx| {
            theme::set(choice, window, cx).unwrap()
        });
        reveal_composer_here(cx, &here);
        let (mine, theirs, line) = cx.update(|cx| {
            let t = cx.theme();
            (
                t.accent,
                t.foreground.opacity(0.08),
                theme::strong_border(cx),
            )
        });
        let near = |a: &gpui_kit::Hsla, b: gpui_kit::Hsla| {
            (a.h - b.h).abs() < 0.002
                && (a.s - b.s).abs() < 0.002
                && (a.l - b.l).abs() < 0.002
                && (a.a - b.a).abs() < 0.002
        };
        let fill = fill_here(cx, &here, ("comment-bubble", 0usize));
        assert!(
            fill.iter().any(|f| near(f, theirs)),
            "{spot:?} {choice:?} {fill:?}"
        );
        for ix in [1usize, 2] {
            let fill = fill_here(cx, &here, ("comment-bubble", ix));
            assert!(
                fill.iter().any(|f| near(f, mine)),
                "{spot:?} {choice:?} {ix} {fill:?}"
            );
        }
        let pane = here.pane;
        let bounds = cx
            .update_window(here.window, move |_, window, _| {
                let window = match pane {
                    Some(pane) => window.within(("pane", pane as usize)),
                    None => window.within("main-view"),
                };
                [0usize, 1, 2].map(|ix| {
                    (
                        window.find(("comment", ix)).bounds(),
                        window.find(("comment-bubble", ix)).bounds(),
                    )
                })
            })
            .unwrap();
        let [(row0, bubble0), (row1, bubble1), (row2, bubble2)] = bounds;
        assert!(
            bubble0.center().x < row0.center().x,
            "{spot:?} {row0:?} {bubble0:?}"
        );
        assert!(
            bubble1.center().x > row1.center().x,
            "{spot:?} {row1:?} {bubble1:?}"
        );
        assert!(bubble1.top() > row1.top(), "{spot:?} {row1:?} {bubble1:?}");
        assert_eq!(bubble2.top(), row2.top(), "{spot:?}");
        for id in ["comment-body", "comment-write"] {
            let found = border_here(cx, &here, id);
            assert!(
                !found.is_empty() && found.iter().all(|c| near(c, line)),
                "{spot:?} {choice:?} {id} {found:?} {line:?}"
            );
        }
    }
}
every_task_place!(
    every_task_place_shows_comments_as_chat_bubbles,
    shows_comments_as_chat_bubbles_here
);

fn fits_comment_bubbles_and_their_tools_to_the_lane_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let here = task_place(cx, spot);
    let mut on = here.cx(cx);
    let cx = &mut on;
    let long = "吾輩は猫である。".repeat(40);
    let task = cx.update(|cx| {
        here.view.update(cx, |v, cx| {
            v.write(cx, |s| {
                let me = s.create_person("q7xk2mvp", true)?.id;
                let other = s.create_person("zcqb7stw", false)?.id;
                let task = s.create_task(
                    None,
                    &malakt_core::TaskDraft {
                        title: "吾輩は猫である".into(),
                        ..Default::default()
                    },
                )?;
                s.add_comment(&task.id, Some(&other), &long)?;
                s.add_comment(&task.id, Some(&other), "名前はまだ無い")?;
                s.add_comment(&task.id, Some(&me), &long)?;
                s.add_comment(&task.id, Some(&me), "どこで生れたか")?;
                Ok(task)
            })
            .unwrap()
        })
    });
    open_detail_here(cx, &here, &task.id);
    reveal_composer_here(cx, &here);
    let scale = malakt_mahoz::UI_SCALE;
    let basis = 360. * scale;
    let mut saids = Vec::new();
    for width in [None, Some(malakt_mahoz::state::PANEL_MIN)] {
        if let Some(width) = width {
            cx.update(|cx| here.view.update(cx, |v, cx| v.set_panel_width(width, cx)));
            gpui_kit::VisualTestContext::from_window(here.window, cx)
                .simulate_resize(win(1100., 900.));
            cx.run_until_parked();
        }
        let pane = here.pane;
        let bounds = cx
            .update_window(here.window, move |_, window, _| {
                let window = match pane {
                    Some(pane) => window.within(("pane", pane as usize)),
                    None => window.within("main-view"),
                };
                [0usize, 1, 2, 3].map(|ix| {
                    (
                        window.find(("comment", ix)).bounds(),
                        window.find(("comment-bubble", ix)).bounds(),
                        window.find(("comment-tools", ix)).bounds(),
                    )
                })
            })
            .unwrap();
        for (ix, (row, bubble, tools)) in bounds.into_iter().enumerate() {
            assert!(
                tools.top() < bubble.top() && tools.bottom() + px(8.) > bubble.top(),
                "{spot:?} {ix} {tools:?} {bubble:?}"
            );
            let near = bubble.size.width.max(px(200.));
            if ix < 2 {
                assert!(
                    tools.left() + px(1.) >= bubble.left() && tools.left() <= bubble.left() + near,
                    "{spot:?} {ix} {tools:?} {bubble:?}"
                );
            } else {
                assert!(
                    tools.right() <= bubble.right() + px(1.)
                        && tools.right() >= bubble.right() - near,
                    "{spot:?} {ix} {tools:?} {bubble:?}"
                );
            }
            let said = f32::from(row.size.width) - 32. * scale;
            saids.push(said);
            let lane = if said <= basis {
                said
            } else {
                basis + (said - basis) * 0.75
            };
            let width = f32::from(bubble.size.width);
            if ix % 2 == 0 {
                assert!(
                    width > lane - 24. && width <= lane + 2.,
                    "{spot:?} {ix} {said} {lane} {width}"
                );
            } else {
                assert!(width < lane / 2., "{spot:?} {ix} {lane} {width}");
            }
            if ix < 2 {
                assert!(bubble.left() < row.center().x, "{spot:?} {ix}");
            } else {
                assert!(bubble.right() > row.center().x, "{spot:?} {ix}");
            }
        }
    }
    assert!(
        saids.iter().any(|s| *s <= basis) && saids.iter().any(|s| *s > basis),
        "{spot:?} {saids:?}"
    );
}
every_task_place!(
    every_task_place_fits_comment_bubbles_and_their_tools_to_the_lane,
    fits_comment_bubbles_and_their_tools_to_the_lane_here
);

fn compose_bounds_here(
    cx: &mut TestAppContext,
    here: &TaskHere,
    id: &'static str,
) -> Option<gpui_kit::Bounds<Pixels>> {
    let pane = here.pane;
    cx.update_window(here.window, move |_, window, _| {
        let window = match pane {
            Some(pane) => window.within(("pane", pane as usize)),
            None => window.within("main-view"),
        };
        window
            .try_find(id)
            .filter(|found| found.visible())
            .map(|found| found.bounds())
    })
    .unwrap()
}

fn shown_here(cx: &mut TestAppContext, here: &TaskHere, id: &'static str) -> Option<()> {
    let pane = here.pane;
    cx.update_window(here.window, move |_, window, _| {
        let window = match pane {
            Some(pane) => window.within(("pane", pane as usize)),
            None => window.within("main-view"),
        };
        window.try_find(id).map(|_| ())
    })
    .unwrap()
}

fn compose_height_here(cx: &mut TestAppContext, here: &TaskHere) -> Pixels {
    compose_bounds_here(cx, here, "comment-body")
        .expect("comment-body")
        .size
        .height
}

fn neko_lines(count: usize) -> String {
    vec!["吾輩は猫である。"; count].join("\n")
}

fn grows_widens_and_resizes_the_comment_box_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let here = task_place(cx, spot);
    let mut on = here.cx(cx);
    let cx = &mut on;
    let task = cx.update(|cx| {
        here.view.update(cx, |v, cx| {
            v.write(cx, |s| {
                s.create_task(
                    None,
                    &malakt_core::TaskDraft {
                        title: "名前はまだ無い".into(),
                        ..Default::default()
                    },
                )
            })
            .unwrap()
        })
    });
    open_detail_here(cx, &here, &task.id);
    reveal_composer_here(cx, &here);
    let empty = compose_height_here(cx, &here);
    let (line, ring) = cx.update(|cx| {
        use gpui_kit::component::ActiveTheme as _;
        (malakt_mahoz::theme::strong_border(cx), cx.theme().ring)
    });
    let tab_is = |cx: &mut TestAppContext, color: gpui_kit::Hsla| {
        let found = border_here(cx, &here, "comment-write");
        !found.is_empty()
            && found.iter().all(|c| {
                (c.h - color.h).abs() < 0.002
                    && (c.s - color.s).abs() < 0.002
                    && (c.l - color.l).abs() < 0.002
            })
    };
    assert!(tab_is(cx, line), "{spot:?}");
    click_task_here(cx, &here, "comment-body");
    assert!(tab_is(cx, ring), "{spot:?}");

    write_comment_here(cx, &here, &neko_lines(12));
    reveal_composer_here(cx, &here);
    let grown = compose_height_here(cx, &here);
    assert!(grown > empty, "{spot:?} {empty:?} {grown:?}");

    write_comment_here(cx, &here, &neko_lines(40));
    reveal_composer_here(cx, &here);
    let capped = compose_height_here(cx, &here);
    assert!(capped > grown, "{spot:?} {grown:?} {capped:?}");
    write_comment_here(cx, &here, &neko_lines(60));
    reveal_composer_here(cx, &here);
    assert_eq!(compose_height_here(cx, &here), capped, "{spot:?}");

    write_comment_here(cx, &here, "");
    reveal_composer_here(cx, &here);
    assert_eq!(compose_height_here(cx, &here), empty, "{spot:?}");
    let grip = compose_bounds_here(cx, &here, "comment-grip").expect("comment-grip");
    ui(cx, here.window, move |window, cx| {
        let at = grip.center();
        let to = at + gpui_kit::point(px(0.), px(160.));
        window.pointer_down(at, MouseButton::Left, cx);
        window.pointer_move(to, Some(MouseButton::Left), cx);
        window.pointer_up(to, MouseButton::Left, cx);
    });
    let dragged = compose_height_here(cx, &here);
    assert!(
        dragged > empty + px(120.) && dragged < empty + px(200.),
        "{spot:?} {empty:?} {dragged:?}"
    );
    assert!(cx.update(|cx| here.view.read(cx).compose_drag.is_none()));
    write_comment_here(cx, &here, &neko_lines(3));
    assert_eq!(compose_height_here(cx, &here), dragged, "{spot:?}");
    ui(cx, here.window, |window, cx| {
        window.double_click("comment-grip", cx)
    });
    assert_eq!(compose_height_here(cx, &here), empty, "{spot:?}");

    click_task_here(cx, &here, "comment-wide");
    assert!(
        compose_bounds_here(cx, &here, "compose-wide").is_some(),
        "{spot:?}"
    );
    assert!(shown_here(cx, &here, "detail-title").is_none(), "{spot:?}");
    assert!(
        compose_bounds_here(cx, &here, "comment-grip").is_none(),
        "{spot:?}"
    );
    let wide = compose_height_here(cx, &here);
    assert!(wide > empty * 2., "{spot:?} {empty:?} {wide:?}");
    assert!(
        compose_bounds_here(cx, &here, "comment-submit").is_some(),
        "{spot:?}"
    );
    assert!(
        cx.update(|cx| here
            .view
            .read(cx)
            .inputs
            .comment
            .read(cx)
            .value()
            .to_string())
            == neko_lines(3),
        "{spot:?}"
    );

    ui(cx, here.window, |window, cx| window.press("escape", cx));
    assert!(
        compose_bounds_here(cx, &here, "compose-wide").is_none(),
        "{spot:?}"
    );
    assert!(shown_here(cx, &here, "detail-title").is_some(), "{spot:?}");
    assert!(
        cx.update(|cx| here.view.read(cx).detail.is_some()),
        "{spot:?}"
    );

    click_task_here(cx, &here, "comment-wide");
    click_task_here(cx, &here, "comment-wide");
    assert!(
        compose_bounds_here(cx, &here, "compose-wide").is_none(),
        "{spot:?}"
    );
    assert_eq!(
        cx.update(|cx| here
            .view
            .read(cx)
            .inputs
            .comment
            .read(cx)
            .value()
            .to_string()),
        neko_lines(3),
        "{spot:?}"
    );
}
every_task_place!(
    every_task_place_grows_widens_and_resizes_the_comment_box,
    grows_widens_and_resizes_the_comment_box_here
);

fn body_height_here(cx: &mut TestAppContext, here: &TaskHere, id: &'static str) -> Pixels {
    let pane = here.pane;
    cx.update_window(here.window, move |_, window, _| {
        let window = match pane {
            Some(pane) => window.within(("pane", pane as usize)),
            None => window.within("main-view"),
        };
        window.find(id).bounds().size.height
    })
    .unwrap()
}

fn widens_the_description_and_grows_the_status_comment_here(
    cx: &mut TestAppContext,
    spot: TaskSpot,
) {
    use malakt_mahoz::state::Editing;
    let here = task_place(cx, spot);
    let mut on = here.cx(cx);
    let cx = &mut on;
    let task = cx.update(|cx| {
        here.view.update(cx, |v, cx| {
            v.write(cx, |s| {
                s.create_task(
                    None,
                    &malakt_core::TaskDraft {
                        title: "どこで生れたか".into(),
                        ..Default::default()
                    },
                )
            })
            .unwrap()
        })
    });
    open_detail_here(cx, &here, &task.id);
    scroll_detail_to(cx, &here, "detail-description");
    click_task_here(cx, &here, "detail-description");
    let empty = body_height_here(cx, &here, "desc-body");
    let view = here.view.clone();
    ui(cx, here.window, move |window, cx| {
        view.update(cx, |v, cx| {
            v.inputs
                .description
                .update(cx, |s, cx| s.set_value(neko_lines(16), window, cx))
        })
    });
    let grown = body_height_here(cx, &here, "desc-body");
    assert!(grown > empty, "{spot:?} {empty:?} {grown:?}");
    assert!(
        compose_bounds_here(cx, &here, "desc-grip").is_some(),
        "{spot:?}"
    );

    click_task_here(cx, &here, "desc-wide");
    assert!(
        compose_bounds_here(cx, &here, "compose-wide").is_some(),
        "{spot:?}"
    );
    assert!(shown_here(cx, &here, "detail-title").is_none(), "{spot:?}");
    assert!(
        compose_bounds_here(cx, &here, "desc-save").is_some(),
        "{spot:?}"
    );
    ui(cx, here.window, |window, cx| window.press("escape", cx));
    assert!(
        compose_bounds_here(cx, &here, "compose-wide").is_none(),
        "{spot:?}"
    );
    assert_eq!(
        cx.update(|cx| here.view.read(cx).editing),
        Some(Editing::Description),
        "{spot:?}"
    );
    ui(cx, here.window, |window, cx| window.press("escape", cx));
    assert_eq!(cx.update(|cx| here.view.read(cx).editing), None, "{spot:?}");

    scroll_detail_to(cx, &here, "status-with-comment");
    click_task_here(cx, &here, "status-with-comment");
    let empty = body_height_here(cx, &here, "status-body");
    let view = here.view.clone();
    ui(cx, here.window, move |window, cx| {
        view.update(cx, |v, cx| {
            v.inputs
                .status_comment
                .update(cx, |s, cx| s.set_value(neko_lines(8), window, cx))
        })
    });
    let grown = body_height_here(cx, &here, "status-body");
    assert!(grown > empty, "{spot:?} {empty:?} {grown:?}");
    assert!(
        compose_bounds_here(cx, &here, "status-grip").is_some(),
        "{spot:?}"
    );
    assert!(shown_here(cx, &here, "status-wide").is_none(), "{spot:?}");
}
every_task_place!(
    every_task_place_widens_the_description_and_grows_the_status_comment,
    widens_the_description_and_grows_the_status_comment_here
);

fn writes_a_report_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let here = task_place(cx, spot);
    let mut on = here.cx(cx);
    let cx = &mut on;
    let task = cx.update(|cx| {
        here.view.update(cx, |v, cx| {
            v.write(cx, |s| {
                s.create_person("自分", true)?;
                let phj6yuzl = s.create_person("zcqb7stw", false)?.id;
                s.create_task(
                    None,
                    &malakt_core::TaskDraft {
                        title: "煮て食うとい".into(),
                        assignee_ids: vec![phj6yuzl],
                        ..Default::default()
                    },
                )
            })
            .unwrap()
        })
    });
    open_detail_here(cx, &here, &task.id);
    let mode = |cx: &mut TestAppContext| cx.update(|cx| here.view.read(cx).comment_mode.clone());
    assert_eq!(
        cx.update(|cx| here.view.read(cx).complete_note_text()),
        Some("担当者全員の分を完了にします".into()),
        "{spot:?}"
    );
    reveal_composer_here(cx, &here);
    click_task_here(cx, &here, "comment-complete");
    let (t, comments) = task_and_comments(cx, &task.id);
    assert_eq!(
        (t.status, t.done_count()),
        (Status::Completed, (1, 1)),
        "{spot:?}"
    );
    assert!(comments.is_empty(), "{spot:?}");
    ui(cx, here.window, |_, _| {});
    let pane = here.pane;
    let visible = move |window: &mut gpui_kit::Window, id: &'static str| {
        let window = match pane {
            Some(pane) => window.within(("pane", pane as usize)),
            None => window.within("main-view"),
        };
        window.try_find(id).is_some_and(|f| f.visible())
    };
    let view = here.view.clone();
    cx.update(|cx| view.update(cx, |v, _| v.detail_scroll.set_offset(Default::default())));
    ui(cx, here.window, move |window, _| {
        assert!(visible(window, "reports-empty"))
    });
    let view = here.view.clone();
    ui(cx, here.window, move |window, cx| {
        let top = {
            let window = match pane {
                Some(pane) => window.within(("pane", pane as usize)),
                None => window.within("main-view"),
            };
            window.find("reports-empty").bounds().origin.y
        };
        view.update(cx, |v, _| {
            let viewport = v.detail_scroll.bounds().origin.y;
            v.detail_scroll
                .set_offset(gpui_kit::point(px(0.), viewport - top));
        });
    });
    click_task_here(cx, &here, "report-write");
    assert_eq!(mode(cx), CommentMode::Report, "{spot:?}");
    ui(cx, here.window, |_, _| {});
    ui(cx, here.window, move |window, _| {
        assert!(visible(window, "comment-report"))
    });
    cx.update(|cx| {
        let v = here.view.read(cx);
        assert_eq!(
            v.comment_actions(cx),
            [(Status::Completed, "完了報告を投稿")]
        );
    });
    reveal_composer_here(cx, &here);
    click_task_here(cx, &here, "comment-report");
    assert!(task_and_comments(cx, &task.id).1.is_empty(), "{spot:?}");
    write_comment_here(cx, &here, "500 こで生れたか");
    reveal_composer_here(cx, &here);
    click_task_here(cx, &here, "comment-report");
    let (t, comments) = task_and_comments(cx, &task.id);
    assert_eq!(t.status, Status::Completed, "{spot:?}");
    assert_eq!(comments.len(), 1, "{spot:?}");
    assert!(comments[0].is_completion_report(), "{spot:?}");
    assert_eq!(mode(cx), CommentMode::New, "{spot:?}");
    assert_eq!(
        notice_here(cx, &here).as_deref(),
        Some("完了報告を投稿しました。"),
        "{spot:?}"
    );
    ui(cx, here.window, move |window, _| {
        assert!(!visible(window, "reports-empty"))
    });
}
every_task_place!(every_task_place_writes_a_report_here, writes_a_report_here);

fn tiny_png() -> Vec<u8> {
    let mut out = Vec::new();
    image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(4, 3, image::Rgb([200, 30, 30])))
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

fn drop_here(
    cx: &mut TestAppContext,
    here: &TaskHere,
    id: &'static str,
    paths: Vec<std::path::PathBuf>,
) {
    use gpui_kit::{ExternalPaths, FileDropEvent, PlatformInput};
    let pane = here.pane;
    ui(cx, here.window, move |window, cx| {
        let position = {
            let window = match pane {
                Some(pane) => window.within(("pane", pane as usize)),
                None => window.within("main-view"),
            };
            window.find(id).bounds().center()
        };
        window.dispatch_event(
            PlatformInput::FileDrop(FileDropEvent::Entered {
                position,
                paths: ExternalPaths(paths.into()),
            }),
            cx,
        );
        window.dispatch_event(
            PlatformInput::FileDrop(FileDropEvent::Submit { position }),
            cx,
        );
    });
}

fn comment_text(cx: &mut TestAppContext, here: &TaskHere) -> String {
    cx.update(|cx| {
        here.view
            .read(cx)
            .inputs
            .comment
            .read(cx)
            .value()
            .to_string()
    })
}

fn focus_comment_here(cx: &mut TestAppContext, here: &TaskHere) {
    let view = here.view.clone();
    ui(cx, here.window, move |window, cx| {
        view.update(cx, |v, cx| {
            v.inputs.comment.update(cx, |s, cx| s.focus(window, cx))
        })
    });
}

fn key(others: &'static str, mac: &'static str) -> &'static str {
    if cfg!(target_os = "macos") {
        mac
    } else {
        others
    }
}

fn attaches_files_into_comments_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let here = task_place(cx, spot);
    let mut on = here.cx(cx);
    let cx = &mut on;
    let task = cx.update(|cx| {
        here.view.update(cx, |v, cx| {
            v.write(cx, |s| {
                s.create_task(
                    None,
                    &malakt_core::TaskDraft {
                        title: "煮て食うとい".into(),
                        ..Default::default()
                    },
                )
            })
            .unwrap()
        })
    });
    open_detail_here(cx, &here, &task.id);
    let attachments = |cx: &mut TestAppContext| {
        cx.update(|cx| db::shared(cx).read(cx).store.attachments(&task.id).unwrap())
    };
    let dir = tempfile::tempdir().unwrap();
    let shot = dir.path().join("見本.png");
    std::fs::write(&shot, tiny_png()).unwrap();
    let notes = dir.path().join("notes [v2].pdf");
    std::fs::write(&notes, b"%PDF-1.4").unwrap();

    write_comment_here(cx, &here, "載せられてぷ");
    focus_comment_here(cx, &here);
    ui(cx, here.window, |window, cx| {
        window.press(key("ctrl-end", "cmd-down"), cx)
    });
    reveal_composer_here(cx, &here);
    drop_here(
        cx,
        &here,
        "comment-attach",
        vec![shot.clone(), notes.clone()],
    );
    let added = attachments(cx);
    assert_eq!(added.len(), 2, "{spot:?}");
    let link = |name: &str| {
        let a = added.iter().find(|a| a.name == name).unwrap();
        malakt_core::attachmentlink::url(&a.id)
    };
    assert_eq!(
        comment_text(cx, &here),
        format!(
            "載せられてぷ\n![見本.png]({})\n[notes \\[v2\\].pdf]({})\n",
            link("見本.png"),
            link("notes [v2].pdf")
        ),
        "{spot:?}"
    );

    focus_comment_here(cx, &here);
    ui(cx, here.window, |window, cx| {
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_image(
            &gpui_kit::Image::from_bytes(gpui_kit::ImageFormat::Png, tiny_png()),
        ));
        window.press("secondary-v", cx);
    });
    let added = attachments(cx);
    assert_eq!(added.len(), 3, "{spot:?}");
    let pasted = added
        .iter()
        .find(|a| a.name == "貼り付けた画像.png")
        .unwrap();
    assert!(
        comment_text(cx, &here).ends_with(&format!(
            "\n![貼り付けた画像.png]({})\n",
            malakt_core::attachmentlink::url(&pasted.id)
        )),
        "{spot:?}"
    );
    ui(cx, here.window, |window, cx| {
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("ある".into()));
        window.press("secondary-v", cx);
    });
    assert!(comment_text(cx, &here).ends_with(")\nある"), "{spot:?}");
    assert_eq!(attachments(cx).len(), 3, "{spot:?}");

    let big = dir.path().join("q7xk2mvp.bin");
    std::fs::File::create(&big)
        .unwrap()
        .set_len(malakt_core::MAX_ATTACHMENT_BYTES + 1)
        .unwrap();
    reveal_composer_here(cx, &here);
    drop_here(cx, &here, "comment-attach", vec![big]);
    let zipped = attachments(cx)
        .into_iter()
        .find(|a| a.name == "q7xk2mvp.bin.zip")
        .unwrap();
    assert!(
        zipped.size < malakt_core::MAX_ATTACHMENT_BYTES / 100,
        "{spot:?}"
    );
    assert!(
        comment_text(cx, &here).ends_with(&format!(
            "\n[q7xk2mvp.bin.zip]({})\n",
            malakt_core::attachmentlink::url(&zipped.id)
        )),
        "{spot:?}"
    );

    reveal_composer_here(cx, &here);
    click_task_here(cx, &here, "comment-submit");
    let (_, comments) = task_and_comments(cx, &task.id);
    assert_eq!(comments.len(), 1, "{spot:?}");
    let body = comments[0].body.clone();
    cx.update(|cx| {
        let images = here.view.read(cx).inline_images(&body, cx);
        assert_eq!(images.len(), 2, "{spot:?}");
    });

    let view = here.view.clone();
    let id = comments[0].id.clone();
    ui(cx, here.window, move |window, cx| {
        view.update(cx, |v, cx| {
            v.start_edit_comment(&id, window, cx);
            let files = malakt_mahoz::Incoming::Bytes(vec![("追加.png".to_owned(), tiny_png())]);
            v.attach_into(malakt_mahoz::Compose::Edit, files, window, cx);
        })
    });
    let edit = cx.update(|cx| {
        here.view
            .read(cx)
            .inputs
            .comment_edit
            .read(cx)
            .value()
            .to_string()
    });
    let extra = attachments(cx)
        .into_iter()
        .find(|a| a.name == "追加.png")
        .unwrap();
    assert!(
        edit.contains(&format!(
            "![追加.png]({})",
            malakt_core::attachmentlink::url(&extra.id)
        )),
        "{spot:?}: {edit}"
    );
}
every_task_place!(
    every_task_place_attaches_files_into_comments_here,
    attaches_files_into_comments_here
);

fn code_buttons_in_task_here(cx: &mut TestAppContext, here: &TaskHere) -> Vec<Bounds<Pixels>> {
    let pane = here.pane;
    let mut found = Vec::new();
    ui(cx, here.window, |window, _| {
        let window = match pane {
            Some(pane) => window.within(("pane", pane as usize)),
            None => window.within("main-view"),
        };
        found = window
            .find_all("code-copy")
            .into_iter()
            .filter(|button| button.visible())
            .map(|button| button.bounds())
            .collect();
    });
    found
}

fn scroll_detail_to(cx: &mut TestAppContext, here: &TaskHere, id: impl Into<gpui_kit::ElementId>) {
    let id = id.into();
    let pane = here.pane;
    let view = here.view.clone();
    ui(cx, here.window, move |window, cx| {
        let top = match pane {
            Some(pane) => window.within(("pane", pane as usize)),
            None => window.within("main-view"),
        }
        .find(id.clone())
        .bounds()
        .origin
        .y;
        view.update(cx, |v, _| {
            let viewport = v.detail_scroll.bounds().origin.y;
            let offset = v.detail_scroll.offset().y;
            v.detail_scroll
                .set_offset(gpui_kit::point(px(0.), offset + viewport - top));
        });
    });
}

fn press_code_button(
    cx: &mut TestAppContext,
    here: &TaskHere,
    bounds: Bounds<Pixels>,
) -> Option<String> {
    ui(cx, here.window, |window, cx| {
        let center = bounds.center();
        window.pointer_move(center, None, cx);
        window.pointer_down(center, MouseButton::Left, cx);
        window.pointer_up(center, MouseButton::Left, cx);
    });
    cx.update(|cx| cx.read_from_clipboard().and_then(|item| item.text()))
}

fn copies_code_blocks_of_the_description_and_comments_here(
    cx: &mut TestAppContext,
    spot: TaskSpot,
) {
    let here = task_place(cx, spot);
    let mut on = here.cx(cx);
    let cx = &mut on;
    let task = cx.update(|cx| {
        here.view.update(cx, |v, cx| {
            v.write(cx, |s| {
                let task = s.create_task(
                    None,
                    &malakt_core::TaskDraft {
                        title: "じめした所でニャーニ".into(),
                        description: "吾輩は猫である。\n\n```yaml\nq7xk2mvp: 1\nzr4w: 2\n```"
                            .into(),
                        ..Default::default()
                    },
                )?;
                s.add_comment(&task.id, None, "名前はまだ無い。\n\n```\nh8tn3c\n```")?;
                Ok(task)
            })
            .unwrap()
        })
    });
    open_detail_here(cx, &here, &task.id);

    scroll_detail_to(cx, &here, "detail-description");
    let buttons = code_buttons_in_task_here(cx, &here);
    assert!(!buttons.is_empty(), "{spot:?}");
    assert_eq!(
        press_code_button(cx, &here, buttons[0]).as_deref(),
        Some("q7xk2mvp: 1\nzr4w: 2"),
        "{spot:?}"
    );
    cx.update(|cx| assert_eq!(here.view.read(cx).editing, None, "{spot:?}"));

    scroll_detail_to(cx, &here, ("comment", 0usize));
    let buttons = code_buttons_in_task_here(cx, &here);
    let last = *buttons.last().expect("コメントのコピー");
    assert_eq!(
        press_code_button(cx, &here, last).as_deref(),
        Some("h8tn3c"),
        "{spot:?}"
    );
    cx.update(|cx| assert_eq!(here.view.read(cx).editing, None, "{spot:?}"));
}
every_task_place!(
    every_task_place_copies_code_blocks_of_the_description_and_comments,
    copies_code_blocks_of_the_description_and_comments_here
);

fn comments_on_a_selected_part_of_the_description_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let here = task_place(cx, spot);
    let mut on = here.cx(cx);
    let cx = &mut on;
    let description = "たから別段、種族であったそうだこの書生というのは時々我々を捕";
    let task = cx.update(|cx| {
        here.view.update(cx, |v, cx| {
            v.write(cx, |s| {
                s.create_task(
                    None,
                    &malakt_core::TaskDraft {
                        title: "じめした所でニャーニ".into(),
                        description: description.into(),
                        ..Default::default()
                    },
                )
            })
            .unwrap()
        })
    });
    open_detail_here(cx, &here, &task.id);
    let pane = here.pane;
    let description_top = move |window: &mut gpui_kit::Window| {
        let window = match pane {
            Some(pane) => window.within(("pane", pane as usize)),
            None => window.within("main-view"),
        };
        window.find("detail-description").bounds().origin
    };
    let view = here.view.clone();
    ui(cx, here.window, move |window, cx| {
        let top = description_top(window).y;
        view.update(cx, |v, _| {
            let viewport = v.detail_scroll.bounds().origin.y;
            v.detail_scroll
                .set_offset(gpui_kit::point(px(0.), viewport - top));
        });
    });
    let mut origin = Point::default();
    ui(cx, here.window, |window, _| {
        origin = description_top(window)
    });
    let from = origin + gpui_kit::point(px(12.), px(12.));
    let to = origin + gpui_kit::point(px(120.), px(12.));
    let mut v = gpui_kit::VisualTestContext::from_window(here.window, cx);
    v.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    for step in 1..=4 {
        let t = step as f32 / 4.;
        let at = Point::new(from.x + (to.x - from.x) * t, from.y);
        v.simulate_mouse_move(at, MouseButton::Left, Modifiers::default());
        v.update(|window, cx| window.render_frame(cx));
    }
    v.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    v.run_until_parked();
    let mut picked = String::new();
    ui(cx, here.window, |window, cx| {
        picked = gpui_kit::base::TextSelection::selected_text(window, cx)
    });
    let picked = picked.trim().to_owned();
    assert!(!picked.is_empty(), "{spot:?}");
    assert!(description.contains(picked.as_str()), "{spot:?}: {picked}");
    cx.update(|cx| assert_eq!(here.view.read(cx).editing, None, "{spot:?}"));

    let scrolled =
        |cx: &mut TestAppContext| cx.update(|cx| here.view.read(cx).detail_scroll.offset().y);
    let before = scrolled(cx);
    click_task_here(cx, &here, "desc-quote");
    ui(cx, here.window, |_, _| {});
    assert!(scrolled(cx) < before, "{spot:?}");
    ui(cx, here.window, move |window, _| {
        let window = match pane {
            Some(pane) => window.within(("pane", pane as usize)),
            None => window.within("main-view"),
        };
        assert!(window.find("comment-submit").visible(), "{spot:?}");
    });
    cx.update(|cx| {
        let v = here.view.read(cx);
        assert_eq!(v.error, None, "{spot:?}");
        let anchor = v.pending_anchor.as_ref().expect("選択範囲");
        assert_eq!(anchor.exact, picked, "{spot:?}");
        assert_eq!(
            format!("{}{}{}", anchor.prefix, anchor.exact, anchor.suffix),
            description,
            "{spot:?}"
        );
    });

    write_comment_here(cx, &here, "て煮て食うという話であるしかし");
    reveal_composer_here(cx, &here);
    click_task_here(cx, &here, "comment-submit");
    let (_, comments) = task_and_comments(cx, &task.id);
    assert_eq!(comments.len(), 1, "{spot:?}");
    assert!(comments[0].review, "{spot:?}");
    assert_eq!(
        comments[0].anchor.as_ref().map(|a| a.exact.as_str()),
        Some(picked.as_str()),
        "{spot:?}"
    );
    cx.update(|cx| assert!(here.view.read(cx).pending_anchor.is_none(), "{spot:?}"));
}
every_task_place!(
    every_task_place_comments_on_a_selected_part_of_the_description_here,
    comments_on_a_selected_part_of_the_description_here
);

fn opens_a_link_from_its_menu_over_a_selection_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let mut owner = cx.clone();
    let here = task_place(cx, spot);
    let mut on = here.cx(cx);
    let cx = &mut on;
    let url = "https://ij8nrifm.example/q7xk2mvp";
    let description =
        format!("[たから別段種族であった]({url}) そうだこの書生というのは時々我々を捕");
    let task = cx.update(|cx| {
        here.view.update(cx, |v, cx| {
            v.write(cx, |s| {
                s.create_task(
                    None,
                    &malakt_core::TaskDraft {
                        title: "じめした所でニャーニ".into(),
                        description: description.clone(),
                        ..Default::default()
                    },
                )
            })
            .unwrap()
        })
    });
    open_detail_here(cx, &here, &task.id);
    let pane = here.pane;
    let description_top = move |window: &mut gpui_kit::Window| {
        let window = match pane {
            Some(pane) => window.within(("pane", pane as usize)),
            None => window.within("main-view"),
        };
        window.find("detail-description").bounds().origin
    };
    let view = here.view.clone();
    ui(cx, here.window, move |window, cx| {
        let top = description_top(window).y;
        view.update(cx, |v, _| {
            let viewport = v.detail_scroll.bounds().origin.y;
            v.detail_scroll
                .set_offset(gpui_kit::point(px(0.), viewport - top));
        });
    });
    let mut origin = Point::default();
    ui(cx, here.window, |window, _| {
        origin = description_top(window)
    });
    let from = origin + gpui_kit::point(px(12.), px(12.));
    let to = origin + gpui_kit::point(px(120.), px(12.));
    let mut v = gpui_kit::VisualTestContext::from_window(here.window, cx);
    v.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    for step in 1..=4 {
        let t = step as f32 / 4.;
        let at = Point::new(from.x + (to.x - from.x) * t, from.y);
        v.simulate_mouse_move(at, MouseButton::Left, Modifiers::default());
        v.update(|window, cx| window.render_frame(cx));
    }
    v.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    v.run_until_parked();
    let mut picked = String::new();
    ui(cx, here.window, |window, cx| {
        picked = gpui_kit::base::TextSelection::selected_text(window, cx)
    });
    assert!(!picked.trim().is_empty(), "{spot:?}");

    let right_click = |cx: &mut TestAppContext| {
        let mut at = Point::default();
        ui(cx, here.window, |window, _| {
            at = description_top(window) + gpui_kit::point(px(60.), px(12.))
        });
        let mut v = gpui_kit::VisualTestContext::from_window(here.window, cx);
        v.simulate_mouse_move(at, None, Modifiers::default());
        v.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
        v.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
        v.run_until_parked();
    };
    right_click(cx);
    ui(cx, here.window, |window, _| {
        for label in [
            "リンクを開く",
            "リンクを新しいタブで開く",
            "リンクを新しいウィンドウで開く",
            "ブラウザで開く",
            "リンクをコピー",
        ] {
            assert!(
                window.try_find_by_label(label).is_some(),
                "{spot:?}: {label}"
            );
        }
    });
    pick(cx, here.window, "選択をコピー");
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()),
        Some(malakt_core::markdown::copied(picked.trim())),
        "{spot:?}"
    );

    let tabs = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            malakt_mahoz::term::shared(cx)
                .read(cx)
                .pages
                .iter()
                .filter(|p| !p.popup && p.url == url)
                .count()
        })
    };
    let choose = |cx: &mut TestAppContext, owner: &mut TestAppContext, label: &str| {
        right_click(cx);
        pick(cx, here.window, label);
        pump(cx, owner);
    };
    choose(cx, &mut owner, "リンクを開く");
    assert_eq!(tabs(&mut owner), 1, "{spot:?}");
    choose(cx, &mut owner, "リンクを開く");
    assert_eq!(tabs(&mut owner), 1, "{spot:?}");
    choose(cx, &mut owner, "リンクを新しいタブで開く");
    assert_eq!(tabs(&mut owner), 2, "{spot:?}");

    let before = cx.update(|cx| cx.windows());
    choose(cx, &mut owner, "リンクを新しいウィンドウで開く");
    pump(cx, &mut owner);
    assert_eq!(tabs(&mut owner), 2, "{spot:?}");
    let small = owner.update(|cx| {
        malakt_mahoz::term::shared(cx)
            .read(cx)
            .pages
            .iter()
            .filter(|p| p.popup && p.url == url)
            .count()
    });
    assert_eq!(small, 1, "{spot:?}");
    let opened = cx
        .update(|cx| cx.windows())
        .into_iter()
        .filter(|w| !before.contains(w))
        .count();
    assert_eq!(opened, 1, "{spot:?}");
}
every_task_place!(
    every_task_place_opens_a_link_from_its_menu_over_a_selection_here,
    opens_a_link_from_its_menu_over_a_selection_here
);

fn picks_mentions_by_keys_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let here = task_place(cx, spot);
    let mut on = here.cx(cx);
    let cx = &mut on;
    let task = cx.update(|cx| {
        here.view.update(cx, |v, cx| {
            v.write(cx, |s| {
                s.create_person("Epjomkef", false)?;
                s.create_person("Hiuc3lgt", false)?;
                s.create_task(
                    None,
                    &malakt_core::TaskDraft {
                        title: "食うという話で".into(),
                        ..Default::default()
                    },
                )
            })
            .unwrap()
        })
    });
    open_detail_here(cx, &here, &task.id);
    let names = |cx: &mut TestAppContext| -> Vec<String> {
        cx.update(|cx| {
            here.view
                .read(cx)
                .mention_candidates(cx)
                .into_iter()
                .map(|p| p.name().to_owned())
                .collect()
        })
    };
    let active = |cx: &mut TestAppContext| cx.update(|cx| here.view.read(cx).mention_active);
    write_comment_here(cx, &here, "我々を捕えて煮 @");
    focus_comment_here(cx, &here);
    ui(cx, here.window, |window, cx| {
        window.press(key("ctrl-end", "cmd-down"), cx)
    });
    assert_eq!(
        names(cx),
        ["Epjomkef", "Hiuc3lgt", "自分", "AI bot"],
        "{spot:?}"
    );
    assert_eq!(active(cx), 0, "{spot:?}");
    ui(cx, here.window, |window, cx| window.press("up", cx));
    assert_eq!(active(cx), 3, "{spot:?}");
    ui(cx, here.window, |window, cx| window.press("down", cx));
    assert_eq!(active(cx), 0, "{spot:?}");
    ui(cx, here.window, |window, cx| window.press("down", cx));
    assert_eq!(active(cx), 1, "{spot:?}");
    ui(cx, here.window, |window, cx| window.press("enter", cx));
    assert_eq!(
        comment_text(cx, &here),
        "我々を捕えて煮 @Hiuc3lgt ",
        "{spot:?}"
    );
    assert!(names(cx).is_empty(), "{spot:?}");

    ui(cx, here.window, |window, cx| window.input("@e", cx));
    assert_eq!(names(cx), ["Epjomkef"], "{spot:?}");
    ui(cx, here.window, |window, cx| window.press("tab", cx));
    assert_eq!(
        comment_text(cx, &here),
        "我々を捕えて煮 @Hiuc3lgt @Epjomkef ",
        "{spot:?}"
    );

    ui(cx, here.window, |window, cx| window.input("@", cx));
    assert_eq!(names(cx).len(), 4, "{spot:?}");
    ui(cx, here.window, |window, cx| window.press("escape", cx));
    assert!(names(cx).is_empty(), "{spot:?}");
    assert!(
        cx.update(|cx| here.view.read(cx).panel.is_some()),
        "{spot:?}"
    );
    ui(cx, here.window, |window, cx| window.input("h", cx));
    assert_eq!(names(cx), ["Hiuc3lgt"], "{spot:?}");
    ui(cx, here.window, |window, cx| window.input("iuc3lgt ", cx));
    assert!(names(cx).is_empty(), "{spot:?}");
    ui(cx, here.window, |window, cx| window.press("enter", cx));
    assert!(
        comment_text(cx, &here).ends_with("@hiuc3lgt \n"),
        "{spot:?}"
    );
}
every_task_place!(
    every_task_place_picks_mentions_by_keys_here,
    picks_mentions_by_keys_here
);

const MARKDOWN_NOTE: &str = "**(2) つかぬ何でも薄、た所でニャーニ**
**でも**

- しその当時 #5193「v4n8tq2c」ーニャー泣いていた事。https://github.com/e/x/issues/5193を見てください。
- 2024-05-29T08:13:37Z に載せられてぷ。";

fn drag_select(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    from: Point<Pixels>,
    to: Point<Pixels>,
) {
    use gpui_kit::VisualTestContext;
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    v.update(|window, cx| window.render_frame(cx));
    v.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    v.update(|window, cx| window.render_frame(cx));
    v.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    v.run_until_parked();
    ui(cx, window, |_, _| {});
}

fn markdown_is_copied_as_written_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let here = task_place(cx, spot);
    let mut on = here.cx(cx);
    let cx = &mut on;
    let id = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let draft = malakt_core::TaskDraft {
                title: "何だ".into(),
                description: MARKDOWN_NOTE.into(),
                ..Default::default()
            };
            let task = db.store.create_task(None, &draft).unwrap();
            db.store.add_comment(&task.id, None, MARKDOWN_NOTE).unwrap();
            task.id
        })
    });
    let view = here.view.clone();
    cx.update_window(here.window, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.reload(cx);
            v.open_panel(&id, window, cx);
        })
    })
    .unwrap();
    ui(cx, here.window, |_, _| {});
    let bounds = |cx: &mut TestAppContext, id: gpui_kit::ElementId| {
        let mut found = None;
        ui(cx, here.window, |window, _| {
            found = Some(match here.pane {
                Some(pane) => window.within(("pane", pane as usize)).find(id).bounds(),
                None => window.find(id).bounds(),
            })
        });
        found.unwrap()
    };
    let clipboard =
        |cx: &mut TestAppContext| cx.update(|cx| cx.read_from_clipboard().and_then(|i| i.text()));

    for (target, pad) in [
        (gpui_kit::ElementId::from("detail-description"), 4.),
        (gpui_kit::ElementId::from(("comment-text", 0usize)), 0.),
    ] {
        cx.update(|cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("before".into())));
        let mut b = bounds(cx, target.clone());
        let mut height = px(0.);
        ui(cx, here.window, |window, _| {
            height = window.viewport_size().height
        });
        for _ in 0..4 {
            let shift = if b.top() < px(60.) {
                px(60.) - b.top()
            } else if b.bottom() > height - px(60.) {
                height - px(60.) - b.bottom()
            } else {
                break;
            };
            let mut v = gpui_kit::VisualTestContext::from_window(here.window, cx);
            v.simulate_event(gpui_kit::ScrollEvent {
                position: gpui_kit::point(b.center().x, height / 2.),
                delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), shift)),
                ..Default::default()
            });
            v.run_until_parked();
            ui(cx, here.window, |_, _| {});
            b = bounds(cx, target.clone());
        }
        drag_select(
            cx,
            here.window,
            gpui_kit::point(b.left() + px(pad * 2. + 1.), b.top() + px(pad + 6.)),
            gpui_kit::point(b.left() + px(120.), b.bottom() - px(pad + 8.)),
        );
        ui(cx, here.window, |window, cx| {
            window.press("secondary-c", cx)
        });
        let copied = clipboard(cx).unwrap_or_default();
        let (head, last) = MARKDOWN_NOTE.rsplit_once('\n').unwrap();
        let rest = copied
            .strip_prefix(head)
            .and_then(|rest| rest.strip_prefix('\n'))
            .unwrap_or_else(|| panic!("{spot:?} {target:?}: れてぷうわりと浮いた時: {copied:?}"));
        assert!(
            rest.len() > 4 && last.starts_with(rest),
            "{spot:?} {target:?}: 猫である名前はまだ無い: {copied:?}"
        );
    }
}
every_task_place!(
    every_task_place_copies_markdown_as_written,
    markdown_is_copied_as_written_here
);

fn finishing_my_share_moves_to_others_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let here = task_place(cx, spot);
    let mut on = here.cx(cx);
    let cx = &mut on;
    let (task, me, phj6yuzl) = cx.update(|cx| {
        here.view.update(cx, |v, cx| {
            v.write(cx, |s| {
                let me = s.create_person("自分", true)?.id;
                let phj6yuzl = s.create_person("zcqb7stw", false)?.id;
                let task = s.create_task(
                    None,
                    &malakt_core::TaskDraft {
                        title: "食うという話で".into(),
                        assignee_ids: vec![me.clone(), phj6yuzl.clone()],
                        ..Default::default()
                    },
                )?;
                Ok((task, me, phj6yuzl))
            })
            .unwrap()
        })
    });
    let shown = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let v = here.view.read(cx);
            let titles: Vec<String> = v
                .visible
                .iter()
                .map(|&i| v.tasks[i].title.clone())
                .collect();
            (v.query.tab, (v.counts.open, v.counts.others), titles)
        })
    };
    assert_eq!(
        shown(cx),
        (Tab::Open, (1, 0), vec!["食うという話で".to_owned()]),
        "{spot:?}"
    );
    let open_detail = |cx: &mut TestAppContext| {
        let view = here.view.clone();
        let id = task.id.clone();
        ui(cx, here.window, move |window, cx| {
            view.update(cx, |v, cx| v.open_panel(&id, window, cx))
        });
    };
    let close_detail =
        |cx: &mut TestAppContext| cx.update(|cx| here.view.update(cx, |v, cx| v.close_panel(cx)));
    open_detail(cx);
    let row = |person: &str| task.assignee_ids.iter().position(|p| p == person).unwrap();
    let stored = |cx: &mut TestAppContext| store(cx, |s| s.task(&task.id).unwrap());

    click_task_here(cx, &here, ("p-done", row(&me)));
    let t = stored(cx);
    assert_eq!(
        (t.status, t.done_count()),
        (Status::NeedsAction, (1, 2)),
        "{spot:?}"
    );
    assert_eq!(shown(cx), (Tab::Open, (0, 1), vec![]), "{spot:?}");
    cx.update(|cx| assert_eq!(here.view.read(cx).panel.as_deref(), Some(task.id.as_str())));
    close_detail(cx);
    click_task_here(cx, &here, "tab-others");
    assert_eq!(
        shown(cx),
        (Tab::Others, (0, 1), vec!["食うという話で".to_owned()]),
        "{spot:?}"
    );

    open_detail(cx);
    click_task_here(cx, &here, ("p-done", row(&me)));
    assert!(!stored(cx).is_done_by(&me), "{spot:?}");
    close_detail(cx);
    click_task_here(cx, &here, "tab-open");
    assert_eq!(
        shown(cx),
        (Tab::Open, (1, 0), vec!["食うという話で".to_owned()]),
        "{spot:?}"
    );

    open_detail(cx);
    click_task_here(cx, &here, ("p-done", row(&phj6yuzl)));
    assert!(stored(cx).is_done_by(&phj6yuzl), "{spot:?}");
    assert_eq!(shown(cx).1, (1, 0), "{spot:?}");
}

every_task_place!(
    every_task_place_moves_my_finished_share_to_others,
    finishing_my_share_moves_to_others_here
);

fn hands_a_bot_comment_to_the_bot_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let mut parent = cx.clone();
    let here = task_place(cx, spot);
    let mut on = here.cx(cx);
    let cx = &mut on;
    let task = cx.update(|cx| {
        here.view.update(cx, |v, cx| {
            v.write(cx, |s| {
                s.create_task(
                    None,
                    &malakt_core::TaskDraft {
                        title: "食うという話で".into(),
                        ..Default::default()
                    },
                )
            })
            .unwrap()
        })
    });
    open_detail_here(cx, &here, &task.id);
    let calls = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            malakt_mahoz::ai::shared(cx)
                .read(cx)
                .parallel
                .iter()
                .map(|p| p.title.to_string())
                .collect::<Vec<_>>()
        })
    };
    write_comment_here(cx, &here, "我々を捕えて煮");
    reveal_composer_here(cx, &here);
    click_task_here(cx, &here, "comment-submit");
    parent.run_until_parked();
    assert!(calls(&mut parent).is_empty(), "{spot:?}");
    write_comment_here(cx, &here, "@AIbot 我々を捕えて煮");
    reveal_composer_here(cx, &here);
    click_task_here(cx, &here, "comment-submit");
    parent.run_until_parked();
    assert_eq!(task_and_comments(cx, &task.id).1.len(), 2, "{spot:?}");
    assert_eq!(
        calls(&mut parent),
        ["AI bot: 「食うという話で」のコメント"],
        "{spot:?}"
    );
    cx.run_until_parked();
    assert_eq!(calls(cx), calls(&mut parent), "{spot:?}");
}
every_task_place!(
    every_task_place_hands_a_bot_comment_to_the_bot_here,
    hands_a_bot_comment_to_the_bot_here
);

fn two_list_panes(cx: &mut TestAppContext) -> (TaskHere, Vec<String>, String) {
    start(cx);
    let here = task_place(cx, TaskSpot::Pane);
    let root = here.root.clone();
    ui(cx, here.window, |_, cx| {
        root.update(cx, |v, cx| v.go_here(Nav::All, cx))
    });
    let (ids, ws) = cx.update(|cx| {
        root.update(cx, |v, cx| {
            v.write(cx, |s| {
                let ws = s.create_workspace(None, "q7xk2mvp")?.id;
                let mut ids = Vec::new();
                for (title, at) in [("も思わなか", None), ("種族であった", Some(ws.as_str()))]
                {
                    let draft = malakt_core::TaskDraft {
                        title: title.into(),
                        ..Default::default()
                    };
                    ids.push(s.create_task(at, &draft)?.id);
                }
                Ok((ids, ws))
            })
            .unwrap()
        })
    });
    cx.run_until_parked();
    (here, ids, ws)
}

fn shown_ids(cx: &mut TestAppContext, view: &Entity<MainView>) -> Vec<String> {
    cx.update(|cx| {
        let v = view.read(cx);
        let mut ids: Vec<String> = v.visible.iter().map(|&i| v.tasks[i].id.clone()).collect();
        ids.sort();
        ids
    })
}

#[gpui_kit::test]
fn searching_in_one_list_pane_leaves_the_other_pane(cx: &mut TestAppContext) {
    let (here, ids, _) = two_list_panes(cx);
    let mut all = ids.clone();
    all.sort();
    assert_eq!(shown_ids(cx, &here.root), all);
    assert_eq!(shown_ids(cx, &here.view), all);

    click_task_here(cx, &here, "task-search");
    ui(cx, here.window, |window, cx| window.input("種族であ", cx));
    assert_eq!(shown_ids(cx, &here.view), vec![ids[1].clone()]);
    assert_eq!(shown_ids(cx, &here.root), all);
    cx.update(|cx| {
        assert_eq!(here.view.read(cx).query.q, "種族であ");
        assert_eq!(here.root.read(cx).query.q, "");
    });
}

#[gpui_kit::test]
fn opening_a_task_in_one_list_pane_leaves_the_other_pane(cx: &mut TestAppContext) {
    let (here, _, _) = two_list_panes(cx);
    click_task_here(cx, &here, ("title", 0usize));
    cx.update(|cx| {
        assert!(here.view.read(cx).panel.is_some());
        assert_eq!(here.root.read(cx).panel, None);
    });
}

#[gpui_kit::test]
fn moving_to_a_workspace_in_one_list_pane_leaves_the_other_pane(cx: &mut TestAppContext) {
    let (here, ids, ws) = two_list_panes(cx);
    let view = here.view.clone();
    ui(cx, here.window, |_, cx| {
        view.update(cx, |v, cx| v.go_here(Nav::Workspace(ws.clone()), cx))
    });
    assert_eq!(shown_ids(cx, &here.view), vec![ids[1].clone()]);
    let mut all = ids.clone();
    all.sort();
    assert_eq!(shown_ids(cx, &here.root), all);
    cx.update(|cx| {
        assert_eq!(here.view.read(cx).nav, Nav::Workspace(ws.clone()));
        assert_eq!(here.root.read(cx).nav, Nav::All);
    });
}

#[gpui_kit::test]
fn two_detail_panes_keep_their_own_task(cx: &mut TestAppContext) {
    let (here, ids, _) = two_list_panes(cx);
    let root = here.root.clone();
    let (left, right) = cx
        .update_window(here.window, |_, window, cx| {
            root.update(cx, |v, cx| {
                let left = v.split_pane(malakt_core::panes::Dir::Right, window, cx);
                let right = v.split_pane(malakt_core::panes::Dir::Right, window, cx);
                v.pane_pick = None;
                v.put_task_in_pane(left, &ids[0], Nav::All, window, cx);
                v.put_task_in_pane(right, &ids[0], Nav::All, window, cx);
                (left, right)
            })
        })
        .unwrap();
    cx.run_until_parked();
    let panel = |cx: &mut TestAppContext, id| {
        cx.update(|cx| root.read(cx).children[&id].read(cx).panel.clone())
    };
    assert_eq!(panel(cx, left).as_deref(), Some(ids[0].as_str()));
    assert_eq!(panel(cx, right).as_deref(), Some(ids[0].as_str()));

    cx.update_window(here.window, |_, window, cx| {
        root.update(cx, |v, cx| {
            v.put_task_in_pane(right, &ids[1], Nav::All, window, cx)
        })
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(panel(cx, left).as_deref(), Some(ids[0].as_str()));
    assert_eq!(panel(cx, right).as_deref(), Some(ids[1].as_str()));
}

struct TwoPanes {
    window: AnyWindowHandle,
    left: Entity<MainView>,
    right: Entity<MainView>,
    left_pane: u32,
    right_pane: u32,
}

impl TwoPanes {
    fn click(&self, cx: &mut TestAppContext, right: bool, id: impl Into<gpui_kit::ElementId>) {
        let pane = if right {
            self.right_pane
        } else {
            self.left_pane
        };
        let id = id.into();
        ui(cx, self.window, |window, cx| {
            window.within(("pane", pane as usize)).click(id, cx)
        });
    }

    fn both<R>(&self, cx: &mut TestAppContext, f: impl Fn(&MainView) -> R) -> (R, R) {
        cx.update(|cx| (f(self.left.read(cx)), f(self.right.read(cx))))
    }
}

fn two_task_panes(cx: &mut TestAppContext, titles: &[&str]) -> TwoPanes {
    let (window, left) = open(cx, wide());
    cx.update(|cx| {
        left.update(cx, |v, cx| {
            v.write(cx, |s| {
                for title in titles {
                    s.add_task_in(None, title)?;
                }
                Ok(())
            })
            .unwrap()
        })
    });
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    let right_pane = cx
        .update_window(window, |_, window, cx| {
            left.update(cx, |v, cx| {
                let id = v.split_pane(malakt_core::panes::Dir::Right, window, cx);
                v.pane_pick = None;
                id
            })
        })
        .unwrap();
    let right = cx.update(|cx| left.read(cx).children[&right_pane].clone());
    let left_pane = cx.update(|cx| left.read(cx).primary);
    let panes = TwoPanes {
        window,
        left,
        right,
        left_pane,
        right_pane,
    };
    let view = panes.right.clone();
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::All, cx)));
    ui(cx, window, |_, _| {});
    assert_eq!(
        panes.both(cx, |v| v.visible.len()),
        (titles.len(), titles.len())
    );
    panes
}

#[gpui_kit::test]
fn two_panes_open_the_same_task_without_sharing_the_detail(cx: &mut TestAppContext) {
    start(cx);
    let panes = two_task_panes(cx, &["ニャーニャ", "フワフワし"]);
    panes.click(cx, false, ("title", 0usize));
    let first = cx.update(|cx| panes.left.read(cx).panel.clone()).unwrap();
    assert_eq!(
        panes.both(cx, |v| v.panel.clone()),
        (Some(first.clone()), None)
    );

    let row = cx.update(|cx| {
        let v = panes.right.read(cx);
        v.visible
            .iter()
            .position(|&i| v.tasks[i].id == first)
            .unwrap()
    });
    panes.click(cx, true, ("title", row));
    assert_eq!(
        panes.both(cx, |v| v.panel.clone()),
        (Some(first.clone()), Some(first.clone()))
    );

    panes.click(cx, true, "due-value");
    assert_eq!(panes.both(cx, |v| v.date_pick.is_some()), (false, true));
    panes.click(cx, true, "date-clear");
    assert_eq!(panes.both(cx, |v| v.date_pick.is_some()), (false, false));
    assert_eq!(
        panes.both(cx, |v| v.detail.as_ref().map(|d| d.task.due.clone())),
        (Some(None), Some(None))
    );

    panes.click(cx, false, "estimate-value");
    assert_eq!(panes.both(cx, |v| v.estimate_pick.is_some()), (true, false));
    ui(cx, panes.window, |window, cx| {
        window.input("2時間", cx);
        window.press("enter", cx);
    });
    assert_eq!(
        panes.both(cx, |v| v.estimate_pick.is_some()),
        (false, false)
    );
    let estimate = Some(malakt_core::estimate::Estimate::new(0, 0, 2, 0));
    assert_eq!(
        panes.both(cx, |v| v.detail.as_ref().and_then(|d| d.task.estimate)),
        (estimate, estimate)
    );

    panes.click(cx, true, "close-panel");
    assert_eq!(panes.both(cx, |v| v.panel.clone()), (Some(first), None));
}

#[gpui_kit::test]
fn two_panes_keep_their_own_tab_search_and_selection(cx: &mut TestAppContext) {
    start(cx);
    let panes = two_task_panes(cx, &["わりと浮いた", "捕えて煮て食"]);
    panes.click(cx, false, "tab-closed");
    assert_eq!(panes.both(cx, |v| v.query.tab), (Tab::Closed, Tab::Open));
    assert_eq!(panes.both(cx, |v| v.visible.len()), (0, 2));
    panes.click(cx, false, "tab-open");
    panes.click(cx, true, "tab-open");

    let view = panes.right.clone();
    ui(cx, panes.window, move |window, cx| {
        view.update(cx, |v, cx| v.focus.focus(window, cx))
    });
    ui(cx, panes.window, |window, cx| {
        window.press("down", cx);
        window.press("shift-down", cx);
    });
    assert_eq!(panes.both(cx, |v| v.selected.len()), (0, 2));
    assert_eq!(panes.both(cx, |v| v.cursor.is_some()), (false, true));

    panes.click(cx, false, "quick-add");
    ui(cx, panes.window, |window, cx| {
        window.input("浮いた時ば", cx);
        window.press("enter", cx);
    });
    assert_eq!(panes.both(cx, |v| v.visible.len()), (3, 3));
    assert_eq!(panes.both(cx, |v| v.selected.len()), (0, 2));
}

#[gpui_kit::test]
fn two_panes_come_back_with_their_own_screen(cx: &mut TestAppContext) {
    start(cx);
    let panes = two_task_panes(cx, &["を見たしか", "フワした感"]);
    panes.click(cx, false, "tab-closed");
    panes.click(cx, true, ("title", 1usize));
    let opened = cx.update(|cx| panes.right.read(cx).panel.clone()).unwrap();
    let saved = cx.update(|cx| panes.left.read(cx).session_state(cx));
    assert!(saved.closed_tab);
    assert_eq!(saved.panel, None);
    assert_eq!(saved.panes.len(), 1);
    assert_eq!(saved.panes[0].0, panes.right_pane);
    assert!(!saved.panes[0].1.closed_tab);
    assert_eq!(saved.panes[0].1.panel.as_deref(), Some(opened.as_str()));

    let (window, view) = open(cx, wide());
    let state = saved.clone();
    let back = view.clone();
    ui(cx, window, move |window, cx| {
        back.update(cx, |v, cx| v.restore_session(&state, window, cx))
    });
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.query.tab, Tab::Closed);
        assert_eq!(v.panel, None);
        let child = v.children[&panes.right_pane].read(cx);
        assert_eq!(child.query.tab, Tab::Open);
        assert_eq!(child.panel.as_deref(), Some(opened.as_str()));
        assert_eq!(v.session_state(cx), saved);
    });
}

#[gpui_kit::test]
fn export_and_import_buttons_ask_for_a_file(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    let (ws, task) = cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| {
                let ws = s.create_workspace(None, "一番獰悪な")?;
                let task = s.add_task_in(Some(&ws.id), "当がつかぬ何で")?;
                Ok((ws.id, task.id))
            })
            .unwrap()
        })
    });
    let to = ws.clone();
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(to), cx)));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("q4kt9zmd.zip");

    ui(cx, window, |window, cx| window.click("ws-export", cx));
    assert!(cx.did_prompt_for_new_path());
    let chosen = path.clone();
    cx.simulate_new_path_selection(move |_| Some(chosen));
    cx.run_until_parked();
    assert!(path.exists());
    cx.update(|cx| {
        let notice = view.read(cx).notice.clone().unwrap();
        assert!(notice.contains("1 件のタスクを"), "{notice}");
    });

    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.modal = Modal::DeleteTasks(vec![task.clone()]);
            v.confirm_delete_tasks(cx);
        })
    });
    assert!(all_tasks(cx).is_empty());

    ui(cx, window, |window, cx| window.click("ws-import", cx));
    assert!(cx.did_prompt_for_paths());
    let chosen = path.clone();
    cx.simulate_path_prompt_response(move |_| Some(vec![chosen]));
    cx.run_until_parked();
    let tasks = all_tasks(cx);
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].id, task);
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).notice.as_deref(),
            Some("1 件のタスクを取り込みました。")
        )
    });

    ui(cx, window, |window, cx| window.click("ws-export", cx));
    cx.simulate_new_path_selection(|_| None);
    cx.run_until_parked();
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[gpui_kit::test]
fn attachments_are_chosen_and_saved_through_a_file_dialog(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    let task = cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| s.add_task_in(None, "掌に載せられ"))
                .unwrap()
        })
    });
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("w3xr8kqa.txt");
    std::fs::write(&file, "あとで聞くとそれは").unwrap();

    ui(cx, window, |window, cx| window.click("att-add", cx));
    let chosen = file.clone();
    cx.simulate_path_prompt_response(move |_| Some(vec![chosen]));
    cx.run_until_parked();
    let attachments = store(cx, |s| s.attachments(&task.id).unwrap());
    assert_eq!(
        attachments
            .iter()
            .map(|a| a.name.as_str())
            .collect::<Vec<_>>(),
        ["w3xr8kqa.txt"]
    );

    let saved = dir.path().join("j6pz2nvb.txt");
    ui(cx, window, |window, cx| {
        window.click(("att-save", 0usize), cx)
    });
    let to = saved.clone();
    cx.simulate_new_path_selection(move |_| Some(to));
    cx.run_until_parked();
    assert_eq!(
        std::fs::read_to_string(&saved).unwrap(),
        "あとで聞くとそれは"
    );
    cx.update(|cx| {
        let notice = view.read(cx).notice.clone().unwrap();
        assert!(notice.ends_with("に保存しました。"), "{notice}");
    });

    ui(cx, window, |window, cx| window.click("comment-attach", cx));
    let chosen = file.clone();
    cx.simulate_path_prompt_response(move |_| Some(vec![chosen]));
    cx.run_until_parked();
    let attachments = store(cx, |s| s.attachments(&task.id).unwrap());
    assert_eq!(attachments.len(), 2);
    let written = cx.update(|cx| view.read(cx).inputs.comment.read(cx).value().to_string());
    assert_eq!(
        written,
        format!(
            "{}\n",
            malakt_core::attachmentlink::snippet("w3xr8kqa.txt", &attachments[1].id)
        )
    );

    ui(cx, window, |window, cx| window.click("att-add", cx));
    cx.simulate_path_prompt_response(|_| None);
    cx.run_until_parked();
    assert_eq!(store(cx, |s| s.attachments(&task.id).unwrap()).len(), 2);
}

#[gpui_kit::test]
fn the_calendar_moves_by_keys_months_and_today(cx: &mut TestAppContext) {
    use chrono::{Datelike, Duration, NaiveDate};
    use malakt_core::calendar;
    start(cx);
    cx.update(|cx| malakt_mahoz::theme::set_overlay(false, cx).unwrap());
    let (window, view) = open(cx, wide());
    let ws = cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| {
                let ws = s.create_workspace(None, "は何という")?;
                s.set_workspace_date(&ws.id, Some("2027-03-15"))?;
                s.create_task(
                    Some(&ws.id),
                    &malakt_core::TaskDraft {
                        title: "るしかしその当".into(),
                        start: Some("2027-03-10".into()),
                        due: Some("2027-03-20".into()),
                        ..Default::default()
                    },
                )?;
                Ok(ws.id)
            })
            .unwrap()
        })
    });
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(ws), cx)));
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
    let pick = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            view.read(cx)
                .date_pick
                .as_ref()
                .map(|p| (p.month, p.focused, p.months))
        })
    };
    let due = |cx: &mut TestAppContext| all_tasks(cx)[0].due.clone();
    let click = |cx: &mut TestAppContext, id: gpui_kit::ElementId| {
        ui(cx, window, |window, cx| window.click(id, cx));
    };
    let day = |date: NaiveDate| -> gpui_kit::ElementId {
        ("date-day", date.num_days_from_ce() as usize).into()
    };
    let press = |cx: &mut TestAppContext, key: &'static str| {
        ui(cx, window, |window, cx| window.press(key, cx));
    };

    click(cx, "due-value".into());
    assert_eq!(pick(cx).unwrap().0, (2027, 3));
    ui(cx, window, |window, _| {
        assert!(window
            .find(day(NaiveDate::from_ymd_opt(2027, 3, 15).unwrap()))
            .visible());
    });

    click(cx, "date-month".into());
    assert!(pick(cx).unwrap().2);
    let choices = calendar::month_choices(
        calendar::parse_date(&malakt_core::view::today()).unwrap(),
        (2027, 3),
    );
    let shown_at = choices.iter().position(|m| *m == (2027, 3)).unwrap();
    let ix = shown_at.saturating_sub(4);
    let chosen = choices[ix];
    click(cx, ("date-month-item", ix).into());
    assert_eq!(pick(cx).unwrap().0, chosen);
    assert!(!pick(cx).unwrap().2);
    click(cx, "date-prev".into());
    assert_eq!(
        pick(cx).unwrap().0,
        calendar::shift_month(chosen.0, chosen.1, -1)
    );
    click(cx, "date-today".into());
    let today = calendar::parse_date(&malakt_core::view::today()).unwrap();
    assert_eq!(pick(cx).unwrap().0, (today.year(), today.month()));
    assert_eq!(pick(cx).unwrap().1, today);
    click(cx, "date-next".into());
    let ahead = calendar::shift_month(today.year(), today.month(), 1);
    assert_eq!(pick(cx).unwrap().0, ahead);

    let first = NaiveDate::from_ymd_opt(ahead.0, ahead.1, 14).unwrap();
    click(cx, day(first));
    assert_eq!(due(cx).as_deref(), Some(calendar::ymd(first).as_str()));
    let mut at = first;
    for (key, moved) in [
        ("left", at - Duration::days(1)),
        ("up", at - Duration::days(8)),
        ("down", at - Duration::days(1)),
    ] {
        press(cx, key);
        at = moved;
        assert_eq!(pick(cx).unwrap().1, at, "{key}");
    }
    press(cx, "home");
    at -= Duration::days(calendar::weekday(at) as i64);
    assert_eq!(pick(cx).unwrap().1, at);
    assert_eq!(calendar::weekday(at), 0);
    press(cx, "end");
    at += Duration::days(6);
    assert_eq!(pick(cx).unwrap().1, at);
    for (key, months) in [
        ("pageup", -1),
        ("pagedown", 1),
        ("shift-pageup", -12),
        ("shift-pagedown", 12),
    ] {
        press(cx, key);
        at = calendar::shift_months(at, months);
        assert_eq!(pick(cx).unwrap().1, at, "{key}");
        assert_eq!(pick(cx).unwrap().0, (at.year(), at.month()), "{key}");
    }
    press(cx, "enter");
    assert_eq!(due(cx).as_deref(), Some(calendar::ymd(at).as_str()));
    assert!(pick(cx).is_some());
    click(cx, day(at));
    assert!(pick(cx).is_none());
    assert_eq!(due(cx).as_deref(), Some(calendar::ymd(at).as_str()));
}

#[gpui_kit::test]
fn an_attached_image_opens_zooms_pans_and_closes(cx: &mut TestAppContext) {
    use gpui_kit::{point, ScrollDelta};
    start(cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    let (window, view) = open(cx, win(1280., 2400.));
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| s.add_task_in(None, "て食うとい")).unwrap()
        })
    });
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
    let dir = tempfile::tempdir().unwrap();
    let picture = dir.path().join("m2fq7xcd.png");
    image::RgbaImage::from_pixel(3000, 6000, image::Rgba([20, 80, 160, 255]))
        .save(&picture)
        .unwrap();
    cx.update(|cx| view.update(cx, |v, cx| v.attach_paths(&[picture], cx)));
    cx.run_until_parked();
    ui(cx, window, |window, cx| {
        window.click(("att-open", 0usize), cx)
    });

    let viewer = cx
        .update_window(window, |_, window, cx| {
            malakt_mahoz::image_view::opened(window, cx)
        })
        .unwrap()
        .unwrap();
    let state = |cx: &mut TestAppContext| {
        let viewer = viewer.clone();
        cx.update_window(window, move |_, window, cx| {
            let viewport = window.viewport_size();
            let v = viewer.read(cx);
            (v.fits(), v.scale(viewport), v.frame(viewport))
        })
        .unwrap()
    };
    let (fits, fit, _) = state(cx);
    assert!(fits);
    assert!(fit < 1.);
    assert_eq!(
        cx.update(|cx| viewer.read(cx).path().file_name().unwrap().to_owned()),
        "m2fq7xcd.png"
    );

    ui(cx, window, |window, cx| window.press("+", cx));
    let (fits, scale, _) = state(cx);
    assert!(!fits);
    assert!((scale - fit * 1.25).abs() < 1e-4, "{scale}");
    ui(cx, window, |window, cx| window.press("-", cx));
    assert!((state(cx).1 - fit).abs() < 1e-4);
    ui(cx, window, |window, cx| window.press("0", cx));
    assert!(state(cx).0);
    ui(cx, window, |window, cx| window.press("0", cx));
    assert_eq!(state(cx).1, 1.);
    ui(cx, window, |window, cx| window.click("image-zoom-out", cx));
    assert!((state(cx).1 - 0.8).abs() < 1e-4);
    ui(cx, window, |window, cx| window.click("image-fit", cx));
    assert!(state(cx).0);

    ui(cx, window, |window, cx| {
        window.scroll(
            "image-view",
            ScrollDelta::Pixels(point(px(0.), px(120.))),
            cx,
        )
    });
    let (fits, scale, _) = state(cx);
    assert!(!fits);
    assert!(scale > fit, "{scale}");

    ui(cx, window, |window, cx| window.press("0", cx));
    ui(cx, window, |window, cx| window.press("0", cx));
    let (_, _, before) = state(cx);
    let from = before.center();
    let to = point(from.x, from.y + px(150.));
    ui(cx, window, |window, cx| {
        window.pointer_down(from, MouseButton::Left, cx);
        window.pointer_move(point(from.x, from.y + px(60.)), Some(MouseButton::Left), cx);
        window.pointer_move(to, Some(MouseButton::Left), cx);
        window.pointer_up(to, MouseButton::Left, cx);
    });
    let (_, _, after) = state(cx);
    assert_eq!(after.origin.x, before.origin.x);
    assert_eq!(after.origin.y, before.origin.y + px(150.));
    assert!(cx
        .update_window(window, |_, window, cx| malakt_mahoz::image_view::is_open(
            window, cx
        ))
        .unwrap());

    ui(cx, window, |window, cx| {
        window.double_click("image-view-picture", cx)
    });
    assert!(state(cx).0);
    ui(cx, window, |window, cx| {
        window.double_click("image-view-picture", cx)
    });
    assert_eq!(state(cx).1, 1.);
    ui(cx, window, |window, cx| window.click("image-fit", cx));

    let (_, _, frame) = state(cx);
    let outside = point(frame.left() - px(20.), frame.center().y);
    ui(cx, window, |window, cx| {
        window.pointer_down(outside, MouseButton::Left, cx);
        window.pointer_up(outside, MouseButton::Left, cx);
    });
    assert!(!cx
        .update_window(window, |_, window, cx| malakt_mahoz::image_view::is_open(
            window, cx
        ))
        .unwrap());

    ui(cx, window, |window, cx| {
        window.click(("att-open", 0usize), cx)
    });
    ui(cx, window, |window, cx| window.press("escape", cx));
    assert!(!cx
        .update_window(window, |_, window, cx| malakt_mahoz::image_view::is_open(
            window, cx
        ))
        .unwrap());
}

#[gpui_kit::test]
fn page_keys_reload_and_fullscreen_work_on_the_list(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| {
                for n in 0..25 {
                    s.add_task_in(None, &format!("k{n:02}x7q"))?;
                }
                Ok(())
            })
            .unwrap()
        })
    });
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    ui(cx, window, |window, cx| {
        view.read(cx).focus.clone().focus(window, cx)
    });
    let cursor = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).cursor_index());
    let press =
        |cx: &mut TestAppContext, key: &str| ui(cx, window, |window, cx| window.press(key, cx));

    press(cx, "down");
    assert_eq!(cursor(cx), Some(0));
    press(cx, "pagedown");
    assert_eq!(cursor(cx), Some(10));
    press(cx, "pagedown");
    assert_eq!(cursor(cx), Some(20));
    press(cx, "pagedown");
    assert_eq!(cursor(cx), Some(24));
    press(cx, "pageup");
    assert_eq!(cursor(cx), Some(14));

    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store.add_task_in(None, "v5nd2wkr").unwrap();
        })
    });
    press(cx, "f5");
    cx.update(|cx| assert_eq!(view.read(cx).visible.len(), 26));
    press(cx, "secondary-r");
    cx.update(|cx| assert_eq!(view.read(cx).visible.len(), 26));

    let full = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, _| window.is_fullscreen())
            .unwrap()
    };
    let fullscreen_key = key("f11", "ctrl-cmd-f");
    press(cx, fullscreen_key);
    assert!(full(cx));
    ui(cx, window, |window, cx| window.blur(cx));
    press(cx, fullscreen_key);
    assert!(!full(cx));
}

#[gpui_kit::test]
fn the_window_menu_opens_the_keys(cx: &mut TestAppContext) {
    use malakt_mahoz::panes::PaneOverlay;
    start(cx);
    let (window, view) = cx.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    cx.run_until_parked();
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
    pick(cx, window, "キー操作");
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(view.read(cx).pane_overlay, Some(PaneOverlay::Help)));
}

#[gpui_kit::test]
fn the_keys_open_and_close_in_a_window_without_tasks(cx: &mut TestAppContext) {
    use malakt_mahoz::keys_help::{self, Place};
    use malakt_mahoz::now_playing::NowPlayingReader;
    use malakt_mahoz::pomodoro::{self, MediaSender};
    start(cx);
    cx.update(|cx| {
        cx.set_global(MediaSender(std::sync::Arc::new(|_| Ok(()))));
        cx.set_global(NowPlayingReader(std::sync::Arc::new(|| Ok(None))));
    });
    let window = cx.update(|cx| pomodoro::open(cx).unwrap());
    cx.run_until_parked();
    let shown = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| keys_help::opened(window, cx))
            .unwrap()
    };
    assert!(shown(cx).is_none());

    ui(cx, window, |window, cx| {
        keys_help::open_from_menu(window, cx)
    });
    cx.run_until_parked();
    let help = shown(cx).unwrap();
    assert_eq!(cx.update(|cx| help.read(cx).place()), Place::Pomodoro);
    ui(cx, window, |window, cx| window.click("dialog-close", cx));
    assert!(shown(cx).is_none());

    ui(cx, window, keys_help::toggle);
    assert!(shown(cx).is_some());
    let corner = gpui_kit::point(px(4.), px(4.));
    ui(cx, window, |window, cx| {
        window.pointer_down(corner, MouseButton::Left, cx);
        window.pointer_up(corner, MouseButton::Left, cx);
    });
    assert!(shown(cx).is_none());
}

#[gpui_kit::test]
fn history_names_the_parent_and_splits_long_descriptions(cx: &mut TestAppContext) {
    use malakt_core::TaskDraft;
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    let (parent, child) = cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| {
                let parent = s.add_task_in(None, "ある吾輩は")?;
                let child = s.add_task_in(None, "から別段恐ろ")?;
                let mut d = TaskDraft::from(&s.task(&child.id)?);
                d.parent_id = Some(parent.id.clone());
                d.description = "る吾輩はここ\nけは記".into();
                s.update_task(&child.id, &d)?;
                d.description = "る吾輩はここ\nも思わなか".into();
                s.update_task(&child.id, &d)?;
                Ok((parent, child))
            })
            .unwrap()
        })
    });
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| v.open_panel(&child.id, window, cx))
    })
    .unwrap();
    ui(cx, window, |_, _| {});
    cx.update(|cx| {
        let v = view.read(cx);
        let texts: Vec<String> = v
            .timeline_events(v.detail.as_ref().unwrap(), cx)
            .into_iter()
            .map(|e| e.text)
            .collect();
        let named = format!("親タスクを「{}」に設定しました", parent.title);
        assert!(texts.contains(&named), "{texts:?}");
    });

    ui(cx, window, |window, cx| window.click("history", cx));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::History));
    let last_field = cx.update(|cx| {
        let entries =
            malakt_core::history::entries(&view.read(cx).detail.as_ref().unwrap().changes);
        let newest = entries.last().unwrap();
        assert_eq!(
            newest.changes.last().unwrap().new_value,
            "る吾輩はここ\nも思わなか"
        );
        newest.changes.len() - 1
    });
    ui(cx, window, |window, _| {
        assert!(window
            .find(format!("history-0-{last_field}-0-before"))
            .visible());
        assert!(window
            .find(format!("history-0-{last_field}-0-after"))
            .visible());
    });
}

#[gpui_kit::test]
fn the_time_basis_and_stats_period_are_picked_in_the_stats(cx: &mut TestAppContext) {
    use malakt_core::timing::{Basis, EndBasis, Period, StartBasis};
    start(cx);
    let (window, view) = open(cx, win(1280., 1400.));
    let (top, first, second) = cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| {
                let top = s.create_workspace(None, "z4mq8tpa")?;
                let first = s.create_workspace(Some(&top.id), "h2vk9rcx")?;
                let second = s.create_workspace(Some(&top.id), "p7nw3yeb")?;
                s.add_task_in(Some(&top.id), "した所でニャー")?;
                s.add_task_in(Some(&first.id), "のは時々我々")?;
                s.add_task_in(Some(&second.id), "食うという")?;
                Ok((top.id, first.id, second.id))
            })
            .unwrap()
        })
    });
    let to = top.clone();
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(to), cx)));
    ui(cx, window, |window, cx| window.click("open-stats", cx));
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.modal, Modal::Stats(Some(top.clone())));
        let groups: Vec<&str> = v
            .stats_view
            .as_ref()
            .unwrap()
            .groups
            .iter()
            .map(|(name, _)| name.as_str())
            .collect();
        assert_eq!(groups, ["h2vk9rcx", "p7nw3yeb", "このワークスペース"]);
    });
    ui(cx, window, |window, cx| {
        window.click(("stats-period", 0usize), cx)
    });
    cx.update(|cx| assert_eq!(view.read(cx).stats_period, Period::Week));
    ui(cx, window, |window, cx| {
        window.click(("stats-period", 4usize), cx)
    });
    cx.update(|cx| assert_eq!(view.read(cx).stats_period, Period::All));

    let basis =
        |cx: &mut TestAppContext, id: &str| store(cx, |s| s.workspace(id).unwrap().time_basis);
    ui(cx, window, |window, cx| window.click("stats-basis", cx));
    pick(cx, window, "PR を作った時");
    assert_eq!(
        basis(cx, &top),
        Some(Basis::new(StartBasis::PrOpened, Basis::STANDARD.end))
    );
    ui(cx, window, |window, cx| window.click("stats-basis", cx));
    pick(
        cx,
        window,
        &format!("標準に合わせる（{}）", Basis::STANDARD.label()),
    );
    assert_eq!(basis(cx, &top), None);
    assert_eq!(basis(cx, &first), None);
    assert_eq!(basis(cx, &second), None);

    cx.update(|cx| view.update(cx, |v, cx| v.dismiss(cx)));
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    ui(cx, window, |window, cx| window.click("open-stats", cx));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Stats(None)));
    ui(cx, window, |window, cx| window.click("stats-basis", cx));
    pick(cx, window, "完了にした時");
    assert_eq!(
        store(cx, |s| s.time_basis_standard().unwrap()),
        Basis::new(Basis::STANDARD.start, EndBasis::Completed)
    );
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).time_standard,
            Basis::new(Basis::STANDARD.start, EndBasis::Completed)
        )
    });
}

fn open_settings_at(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    view: &Entity<MainView>,
    section: malakt_mahoz::state::CustomizeSection,
) {
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.open_appearance(window, cx);
            v.show_appearance_section(section, window, cx);
        })
    });
}

fn view_error(cx: &mut TestAppContext, view: &Entity<MainView>) -> Option<String> {
    cx.update(|cx| view.read(cx).error.as_ref().map(|e| e.to_string()))
}

#[gpui_kit::test]
fn caldav_works_from_another_process_window(a: &mut TestAppContext, b: &mut TestAppContext) {
    use malakt_mahoz::caldav::Secrets;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    start_pair(a, b, &path);
    let (server, secrets) = caldav(a, None);
    let child_synced = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (mut child_dav, _, _) = fake_caldav(None);
    child_dav.secrets = secrets.clone();
    child_dav.connect = std::sync::Arc::new({
        let (synced, server) = (child_synced.clone(), server.clone());
        move |_, _, _| {
            synced.store(true, std::sync::atomic::Ordering::SeqCst);
            Box::new(server.clone())
        }
    });
    b.update(|cx| malakt_mahoz::caldav::connect(child_dav, cx));
    let (_main, main_view) = open(a, wide());
    let (window, view) = open(b, wide());
    pump(a, b);

    add_caldav_account(b, window, &view);
    pump(a, b);
    let accounts = store(a, |s| s.caldav_accounts().unwrap());
    assert_eq!(
        accounts.len(),
        1,
        "子で足したアカウントが親のデータベースにない"
    );
    let id = accounts[0].id.clone();
    assert_eq!(secrets.get(&id).unwrap().as_deref(), Some("pw"));
    assert!(
        !server.lock().calls.is_empty(),
        "子で足したアカウントを親が同期しない"
    );
    assert!(
        !child_synced.load(std::sync::atomic::Ordering::SeqCst),
        "子のプロセスが同期した"
    );
    ui(b, window, |window, _| {
        assert!(window.find(("caldav-account", 0usize)).visible());
        assert!(window.try_find("caldav-add-error").is_none());
    });

    secrets.delete(&id).unwrap();
    ui(b, window, |window, cx| window.click("caldav-sync", cx));
    pump(a, b);
    let state = |cx: &mut TestAppContext| {
        cx.update(|cx| malakt_mahoz::caldav::shared(cx).read(cx).state(&id))
    };
    let failed = state(a);
    assert!(failed.error.is_some(), "親の同期が失敗していない");
    assert_eq!(state(b), failed, "親の同期の状態が子に写らない");
    ui(b, window, |window, _| {
        assert!(window.find(("caldav-error", 0usize)).visible())
    });
    let shown = failed.error.clone().unwrap();
    for (cx, v) in [(&mut *a, &main_view), (&mut *b, &view)] {
        let error = view_error(cx, v).unwrap_or_default();
        assert!(error.contains(&shown), "{error}");
    }
    assert!(!child_synced.load(std::sync::atomic::Ordering::SeqCst));

    ui(b, window, |window, cx| {
        window.click(("caldav-remove", 0usize), cx)
    });
    ui(b, window, |window, cx| {
        window.click("account-remove-yes", cx)
    });
    pump(a, b);
    assert!(store(a, |s| s.caldav_accounts().unwrap()).is_empty());
    assert_eq!(state(a), malakt_mahoz::caldav::State::default());
    assert_eq!(state(b), malakt_mahoz::caldav::State::default());
}

#[gpui_kit::test]
fn auto_update_works_from_another_process_window(a: &mut TestAppContext, b: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    start_pair(a, b, &path);
    let (main, main_view) = open(a, wide());
    let (window, view) = open(b, wide());
    pump(a, b);
    assert!(!has(b, window, "update-now"));
    b.update(|cx| assert_eq!(malakt_mahoz::update::menu_label(cx), None));

    let root = tempfile::tempdir().unwrap();
    let staged = staged_update(root.path());
    let (checked, installed) = updater(a, Ok(Some(staged.clone())), Err("r4kz8wqn"));
    pump(a, b);
    assert_eq!(checked.lock().unwrap().len(), 1);
    assert!(has(b, window, "update-now"), "親が取ってきた版が子に出ない");
    b.update(|cx| {
        assert_eq!(
            malakt_mahoz::update::menu_label(cx),
            Some("自動アップデートを無効にする")
        );
        assert_eq!(
            malakt_mahoz::update::ready_version(cx).as_deref(),
            Some("0.2.0")
        );
    });

    press_in_settings(
        b,
        window,
        &view,
        malakt_mahoz::state::CustomizeSection::Update,
        "auto-update-switch",
    );
    pump(a, b);
    assert!(
        !staged.dir.exists(),
        "子で無効にしても、親が取ってきた版を消さない"
    );
    assert!(!has(a, main, "update-now"));
    assert!(!has(b, window, "update-now"));
    b.update(|cx| {
        assert_eq!(
            malakt_mahoz::update::menu_label(cx),
            Some("自動アップデートを有効にする")
        )
    });
    assert_eq!(checked.lock().unwrap().len(), 1);

    let staged = staged_update(root.path());
    press_in_settings(
        b,
        window,
        &view,
        malakt_mahoz::state::CustomizeSection::Update,
        "auto-update-switch",
    );
    pump(a, b);
    assert_eq!(
        checked.lock().unwrap().len(),
        2,
        "子で有効にしても、親が確かめない"
    );
    assert!(has(a, main, "update-now"));
    assert!(has(b, window, "update-now"));

    ui(b, window, |window, cx| window.click("update-now", cx));
    pump(a, b);
    assert_eq!(
        *installed.lock().unwrap(),
        ["0.2.0"],
        "子の「更新」で親が入れ替えない"
    );
    assert!(!staged.dir.exists());
    for (cx, v) in [(&mut *a, &main_view), (&mut *b, &view)] {
        assert_eq!(view_error(cx, v).as_deref(), Some("r4kz8wqn"));
    }
    assert!(!has(b, window, "update-now"));
}

#[gpui_kit::test]
fn reminders_work_from_another_process_window(a: &mut TestAppContext, b: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    start_pair(a, b, &path);
    a.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store
                .create_task(
                    None,
                    &malakt_core::TaskDraft {
                        title: "たそうだこ".into(),
                        due: Some("2099-12-01".into()),
                        ..Default::default()
                    },
                )
                .unwrap();
        })
    });
    let (_main, main_view) = open(a, wide());
    let (window, view) = open(b, wide());
    pump(a, b);
    b.update(|cx| {
        assert!(!malakt_mahoz::reminders::is_app(cx));
        assert_eq!(malakt_mahoz::reminders::menu_label(cx), None);
    });

    reminders(a, Some("k2vq8xmz"));
    pump(a, b);
    b.update(|cx| {
        assert!(
            malakt_mahoz::reminders::is_app(cx),
            "親の連携先が子に写らない"
        );
        assert_eq!(
            malakt_mahoz::reminders::menu_label(cx),
            Some("リマインダーと連携する")
        );
    });
    for _ in 0..2 {
        b.update(|cx| view.update(cx, |v, _| v.error = None));
        pick_sync_provider(b, window, &view, "caldav-pick-reminders");
        pump(a, b);
        assert!(!store(a, |s| s.reminders_enabled().unwrap()));
        assert_eq!(view_error(b, &view).as_deref(), Some("k2vq8xmz"));
        assert_eq!(view_error(a, &main_view).as_deref(), Some("k2vq8xmz"));
        wait_sub_closed(b, window);
        ui(b, window, |window, cx| window.click("dialog-close", cx));
    }

    let os = reminders(a, None);
    b.update(|cx| view.update(cx, |v, _| v.error = None));
    start_reminders_sync(b, window, &view);
    pump(a, b);
    assert!(store(a, |s| s.reminders_enabled().unwrap()));
    assert_eq!(
        os.lock().unwrap().titles_in("Malakt Mahoz"),
        ["たそうだこ"],
        "子で連携しても、親がリマインダーに入れない"
    );
    assert_eq!(view_error(b, &view), None);

    stop_reminders_sync(b, window, &view);
    pump(a, b);
    assert!(!store(a, |s| s.reminders_enabled().unwrap()));
    assert!(os.lock().unwrap().items.is_empty());
    assert_eq!(view_error(b, &view), None);
}

#[gpui_kit::test]
fn mcp_http_runs_in_the_app_from_another_process_window(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    let _one = SECURITY_TESTS.lock().unwrap_or_else(|e| e.into_inner());
    use malakt_mahoz::mcp_http::{self, Config, PortMode};
    use malakt_mahoz::state::CustomizeSection;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    let free = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    mcp_http::save(
        &mut Store::open(&path).unwrap(),
        &Config {
            autostart: false,
            mode: PortMode::Fixed,
            port: free,
        },
    )
    .unwrap();
    start_pair(a, b, &path);
    let (main, main_view) = open(a, wide());
    let (window, view) = open(b, wide());
    pump(a, b);
    let port = |cx: &mut TestAppContext| cx.update(|cx| mcp_http::port(cx));
    open_settings_at(b, window, &view, CustomizeSection::McpConnection);
    open_settings_at(a, main, &main_view, CustomizeSection::McpConnection);

    ui(b, window, |window, cx| window.click("mcp-http-start", cx));
    pump(a, b);
    assert_eq!(
        port(a),
        Some(free),
        "子で開始しても、親でサーバーが動かない"
    );
    assert_eq!(port(b), Some(free));
    for (cx, w) in [(&mut *a, main), (&mut *b, window)] {
        ui(cx, w, |window, _| {
            assert!(window.find("mcp-http-url").visible());
            assert!(window.find("mcp-http-stop").visible());
        });
    }

    ui(a, main, |window, cx| window.click("mcp-http-stop", cx));
    pump(a, b);
    assert_eq!(port(a), None);
    assert_eq!(port(b), None, "親で止めたのに、子では動いて見える");
    ui(b, window, |window, _| {
        assert!(window.try_find("mcp-http-url").is_none());
        assert!(window.find("mcp-http-start").visible());
    });

    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let busy = taken.local_addr().unwrap().port();
    b.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            mcp_http::save(
                &mut db.store,
                &Config {
                    autostart: false,
                    mode: PortMode::Fixed,
                    port: busy,
                },
            )
            .unwrap()
        })
    });
    ui(b, window, |window, cx| window.click("mcp-http-start", cx));
    pump(a, b);
    assert_eq!(port(a), None);
    http_error_contains(
        b,
        &view,
        &format!("ポート {busy} はほかのアプリが使っています"),
    );
    ui(b, window, |window, _| {
        assert!(window.find("mcp-http-error").visible())
    });
    drop(taken);

    ui(b, window, |window, cx| {
        window.click(("mcp-http-port-mode", 0usize), cx)
    });
    ui(b, window, |window, cx| window.click("mcp-http-start", cx));
    pump(a, b);
    let opened = port(a).expect("自動のポートで、親でサーバーが動く");
    assert_eq!(port(b), Some(opened));
    assert_eq!(store(a, |s| mcp_http::config(s).unwrap()).port, opened);
    http_error_is_clear(b, &view);
    ui(b, window, |window, cx| window.click("mcp-http-stop", cx));
    pump(a, b);
    assert_eq!(port(a), None, "子で止めても、親のサーバーが止まらない");
    assert_eq!(port(b), None);
}

fn http_error_contains(cx: &mut TestAppContext, view: &Entity<MainView>, text: &str) {
    cx.update(|cx| {
        let error = view.read(cx).mcp_http_error.clone().unwrap_or_default();
        assert!(error.contains(text), "{error}");
    });
}

fn http_error_is_clear(cx: &mut TestAppContext, view: &Entity<MainView>) {
    cx.update(|cx| assert!(view.read(cx).mcp_http_error.is_none()));
}

fn right_click_on(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    id: impl Into<gpui_kit::ElementId>,
) {
    let id = id.into();
    let mut at = None;
    ui(cx, window, |window, _| {
        at = Some(window.find(id).bounds().center());
    });
    right_click_at(cx, window, at.unwrap());
}

fn right_click_at(cx: &mut TestAppContext, window: AnyWindowHandle, at: Point<Pixels>) {
    let mut v = gpui_kit::VisualTestContext::from_window(window, cx);
    v.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
    v.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
    v.run_until_parked();
}

#[gpui_kit::test]
fn the_workspace_menu_runs_each_item(cx: &mut TestAppContext) {
    use malakt_mahoz::state::CustomizeSection;
    start(cx);
    let (window, view) = open(cx, wide());
    let ws = cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| s.create_workspace(None, "u8ld3xqe"))
                .unwrap()
        })
    });
    let row = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            view.read(cx)
                .workspaces
                .iter()
                .position(|w| w.id == ws.id)
                .unwrap()
        })
    };
    let menu = |cx: &mut TestAppContext, label: &str| {
        let ix = row(cx);
        right_click_on(cx, window, ("ws", ix));
        pick(cx, window, label);
    };

    menu(cx, "名前を変更");
    cx.update(|cx| {
        let naming = view
            .read(cx)
            .workspace_naming
            .as_ref()
            .map(|n| (n.id.clone(), n.created));
        assert_eq!(naming, Some((ws.id.clone(), false)));
    });
    ui(cx, window, |window, cx| window.press("escape", cx));

    menu(cx, "設定");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::WorkspaceSettings(ws.id.clone())));
    cx.update(|cx| view.update(cx, |v, cx| v.dismiss(cx)));

    for (label, section) in [
        ("AI のルール", CustomizeSection::AiRules),
        ("ルーティン", CustomizeSection::AiRoutines),
        ("定時タスク", CustomizeSection::AiSchedules),
    ] {
        menu(cx, label);
        cx.update(|cx| {
            let v = view.read(cx);
            assert_eq!(v.modal, Modal::Appearance, "{label}");
            assert_eq!(v.appearance_section, section, "{label}");
        });
        cx.update(|cx| view.update(cx, |v, cx| v.dismiss(cx)));
    }

    menu(cx, "コピー");
    assert_eq!(
        cx.update(|cx| cx.read_from_clipboard().and_then(|c| c.text())),
        Some(malakt_core::wslink::url(&ws.id))
    );
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).notice.as_deref(),
            Some("リンクをコピーしました。")
        )
    });

    menu(cx, "AI bot に添える");
    cx.update(|cx| assert!(view.read(cx).ai_open));

    menu(cx, "サブワークスペースを追加");
    let children = store(cx, |s| {
        s.workspaces()
            .unwrap()
            .into_iter()
            .filter(|w| w.parent_id.as_deref() == Some(ws.id.as_str()))
            .count()
    });
    assert_eq!(children, 1);
    ui(cx, window, |window, cx| window.press("escape", cx));

    menu(cx, "削除");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::DeleteWorkspace(ws.id.clone())));
    ui(cx, window, |window, cx| {
        window.click("confirm-delete-workspace", cx)
    });
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
    assert!(store(cx, |s| s.workspaces().unwrap()).is_empty());

    let mut blank = None;
    ui(cx, window, |window, _| {
        let edge = window.find("sidebar-resize").bounds();
        blank = Some(gpui_kit::point(
            edge.left() - px(80.),
            edge.bottom() - px(40.),
        ));
    });
    right_click_at(cx, window, blank.unwrap());
    pick(cx, window, "ワークスペースを追加");
    assert_eq!(store(cx, |s| s.workspaces().unwrap()).len(), 1);
}

#[gpui_kit::test]
fn the_time_filter_and_sort_are_picked_from_their_menus(cx: &mut TestAppContext) {
    use malakt_core::view::{Sort, TimeFilter};
    start(cx);
    let (window, view) = open(cx, wide());
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let s = &mut db.store;
            s.add_task_in(None, "q8tz").unwrap();
            let estimated = s.add_task_in(None, "b3mk").unwrap();
            let mut d = malakt_core::TaskDraft::from(&estimated);
            d.estimate = Some(malakt_core::estimate::Estimate::new(0, 0, 1, 0));
            s.update_task(&estimated.id, &d).unwrap();
        })
    });
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    let titles = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let v = view.read(cx);
            v.visible
                .iter()
                .map(|&i| v.tasks[i].title.clone())
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(titles(cx).len(), 2);

    ui(cx, window, |window, cx| window.click("f-time", cx));
    pick(cx, window, "予想工数あり");
    cx.update(|cx| assert_eq!(view.read(cx).query.time, Some(TimeFilter::Estimated)));
    assert_eq!(titles(cx), ["b3mk"]);
    ui(cx, window, |window, cx| window.click("f-time", cx));
    pick(cx, window, "予想工数なし");
    assert_eq!(titles(cx), ["q8tz"]);
    ui(cx, window, |window, cx| window.click("f-time-clear", cx));
    assert_eq!(titles(cx).len(), 2);

    ui(cx, window, |window, cx| window.click("f-sort", cx));
    pick(cx, window, "タイトル順");
    cx.update(|cx| assert_eq!(view.read(cx).query.sort, Sort::Title));
    assert_eq!(titles(cx), ["b3mk", "q8tz"]);
}

#[gpui_kit::test]
fn the_bulk_bar_changes_moves_deletes_and_clears_the_selection(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store.add_task_in(None, "n5pc").unwrap();
            db.store.add_task_in(None, "w9fd").unwrap();
        })
    });
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    let selected = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).selected.len());

    ui(cx, window, |window, cx| window.click("select-all", cx));
    assert_eq!(selected(cx), 2);
    ui(cx, window, |window, cx| {
        window.click(("bulk-prio", 1usize), cx)
    });
    assert!(all_tasks(cx).iter().all(|t| t.priority == 1));
    ui(cx, window, |window, cx| {
        window.click(("bulk-status", 1usize), cx)
    });
    assert!(all_tasks(cx).iter().all(|t| t.status == Status::InProcess));

    ui(cx, window, |window, cx| window.click("bulk-clear", cx));
    assert_eq!(selected(cx), 0);
    ui(cx, window, |window, cx| window.click("select-all", cx));
    ui(cx, window, |window, cx| window.click("select-all", cx));
    assert_eq!(selected(cx), 0);

    ui(cx, window, |window, cx| window.click("select-all", cx));
    ui(cx, window, |window, cx| window.click("bulk-move", cx));
    cx.update(|cx| {
        assert!(matches!(&view.read(cx).modal, Modal::MoveTasks(ids) if ids.len() == 2))
    });
    cx.update(|cx| view.update(cx, |v, cx| v.dismiss(cx)));
    ui(cx, window, |window, cx| window.click("bulk-delete", cx));
    cx.update(|cx| {
        assert!(matches!(&view.read(cx).modal, Modal::DeleteTasks(ids) if ids.len() == 2))
    });
}

#[gpui_kit::test]
fn task_and_folder_rows_have_their_own_menus(cx: &mut TestAppContext) {
    use malakt_core::view::ListRow;
    start(cx);
    let (window, view) = open(cx, win(1600., 1000.));
    let (ws, sub, task) = cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| {
                let ws = s.create_workspace(None, "f6ta2kzr")?;
                let sub = s.create_workspace(Some(&ws.id), "c1xn7wqe")?;
                let task = s.add_task_in(Some(&ws.id), "ぷうわりと浮")?;
                s.add_task_in(Some(&sub.id), "ワフワした感じ")?;
                Ok((ws.id, sub.id, task))
            })
            .unwrap()
        })
    });
    let to = ws.clone();
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(to), cx)));
    ui(cx, window, |_, _| {});
    let folder = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            view.read(cx)
                .rows
                .iter()
                .position(|r| matches!(r, ListRow::Folder { .. }))
                .unwrap()
        })
    };
    let shown = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).rows.len());
    assert_eq!(shown(cx), 2);

    let at = folder(cx);
    right_click_on(cx, window, ("folder", at));
    pick(cx, window, "展開");
    cx.update(|cx| assert!(view.read(cx).list_open.contains(&sub)));
    assert_eq!(shown(cx), 3);
    let at = folder(cx);
    right_click_on(cx, window, ("folder", at));
    pick(cx, window, "折りたたむ");
    assert_eq!(shown(cx), 2);

    let row = cx.update(|cx| {
        let v = view.read(cx);
        v.visible
            .iter()
            .position(|&i| v.tasks[i].id == task.id)
            .unwrap()
    });
    right_click_on(cx, window, ("title", row));
    pick(cx, window, "開く");
    cx.update(|cx| assert_eq!(view.read(cx).panel.as_deref(), Some(task.id.as_str())));
    right_click_on(cx, window, ("title", row));
    pick(cx, window, "削除");
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).modal,
            Modal::DeleteTasks(vec![task.id.clone()])
        )
    });
    cx.update(|cx| view.update(cx, |v, cx| v.dismiss(cx)));

    let at = folder(cx);
    right_click_on(cx, window, ("folder", at));
    pick(cx, window, "開く");
    cx.update(|cx| assert_eq!(view.read(cx).shown_nav(cx), Nav::Workspace(sub.clone())));
}

#[gpui_kit::test]
fn workspace_dates_are_picked_from_the_calendar(cx: &mut TestAppContext) {
    use malakt_core::view::{add_days, today};
    start(cx);
    cx.update(|cx| malakt_mahoz::theme::set_overlay(false, cx).unwrap());
    let (window, view) = open(cx, win(1280., 2400.));
    let ws = cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| s.create_workspace(None, "y5gb8rtm"))
                .unwrap()
        })
    });
    let to = ws.id.clone();
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(to), cx)));
    let value = |cx: &mut TestAppContext, pick: fn(&MainView) -> &Entity<InputState>| {
        cx.update(|cx| pick(view.read(cx)).read(cx).value().to_string())
    };
    let tomorrow = add_days(&today(), 1);

    ui(cx, window, |window, cx| window.click("ws-settings", cx));
    ui(cx, window, |window, cx| window.click("ws-date", cx));
    cx.update(|cx| assert!(view.read(cx).date_pick.is_some()));
    ui(cx, window, |window, cx| {
        window.click(("date-chip", 1usize), cx)
    });
    assert_eq!(value(cx, |v| &v.inputs.ws_date), tomorrow);

    ui(cx, window, |window, cx| window.click("ws-date", cx));
    if cx.update(|cx| view.read(cx).date_pick.is_none()) {
        ui(cx, window, |window, cx| window.click("ws-date", cx));
    }
    ui(cx, window, |window, cx| {
        window.click("pick-date-input", cx);
        window.press("secondary-a", cx);
        window.press("backspace", cx);
        window.input("2027/4/9", cx);
        window.press("enter", cx);
    });
    assert_eq!(value(cx, |v| &v.inputs.ws_date), "2027-04-09");

    ui(cx, window, |window, cx| window.click("def-due-fixed", cx));
    ui(cx, window, |window, cx| window.click("def-date", cx));
    cx.update(|cx| assert!(view.read(cx).date_pick.is_some()));
    ui(cx, window, |window, cx| {
        window.click(("date-chip", 1usize), cx)
    });
    assert_eq!(value(cx, |v| &v.inputs.def_date), tomorrow);
    assert_eq!(value(cx, |v| &v.inputs.def_time), "");

    ui(cx, window, |window, cx| {
        window.click("ws-settings-save", cx)
    });
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
    assert_eq!(
        store(cx, |s| s.workspace(&ws.id).unwrap().date),
        Some("2027-04-09".to_owned())
    );
    assert_eq!(
        store(cx, |s| s.task_defaults(&ws.id).unwrap().due),
        DueRule::Fixed { date: tomorrow }
    );
}

#[gpui_kit::test]
fn the_due_cell_in_the_table_opens_the_calendar(cx: &mut TestAppContext) {
    use malakt_core::view::{add_days, today};
    start(cx);
    cx.update(|cx| malakt_mahoz::theme::set_overlay(false, cx).unwrap());
    let (window, view) = open(cx, wide());
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store.add_task_in(None, "せられてぷう").unwrap()
        });
    });
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    ui(cx, window, |window, cx| window.click(("due", 0usize), cx));
    cx.update(|cx| {
        let v = view.read(cx);
        assert!(v.panel.is_none());
        assert!(v.date_pick.is_some());
    });
    ui(cx, window, |window, cx| {
        window.click(("date-chip", 1usize), cx)
    });
    assert_eq!(all_tasks(cx)[0].due, Some(add_days(&today(), 1)));
}

#[gpui_kit::test]
fn the_repeat_ai_note_is_edited_in_place_and_removed(cx: &mut TestAppContext) {
    start(cx);
    let task = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store.add_task_in(None, "うという話で").unwrap()
        })
    });
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
    let repeat = |cx: &mut TestAppContext| store(cx, |s| s.repeat(&task.id).unwrap());

    ui(cx, window, |window, cx| window.click("task-repeat", cx));
    pick(cx, window, "毎日");
    let rule = repeat(cx).unwrap().rule;
    assert_eq!(rule.label(), "毎日");
    assert_eq!(rule.from, malakt_core::view::today());

    ui(cx, window, |window, cx| window.click("repeat-ai-add", cx));
    ui(cx, window, |window, cx| {
        window.input("はここ", cx);
        window.press("enter", cx);
    });
    assert_eq!(repeat(cx).unwrap().ai, "はここ");

    ui(cx, window, |window, cx| window.click("repeat-ai-text", cx));
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).editing,
            Some(malakt_mahoz::state::Editing::RepeatAi)
        )
    });
    ui(cx, window, |window, cx| {
        window.press("end", cx);
        window.input("で始めて", cx);
    });
    ui(cx, window, |window, cx| window.click("task-repeat", cx));
    ui(cx, window, |window, cx| window.press("escape", cx));
    assert_eq!(repeat(cx).unwrap().ai, "はここで始めて");
    cx.update(|cx| assert_eq!(view.read(cx).editing, None));

    ui(cx, window, |window, cx| {
        window.click("repeat-ai-remove", cx)
    });
    assert_eq!(repeat(cx).unwrap().ai, "");
    ui(cx, window, |window, _| {
        assert!(window.find("repeat-ai-add").visible());
        assert!(window.find("repeat-next").visible());
    });
}

#[gpui_kit::test]
fn every_filter_comes_back_with_the_screen(cx: &mut TestAppContext) {
    use malakt_core::view::{Priority, Sort, TimeFilter};
    start(cx);
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let draft = malakt_core::TaskDraft {
                title: "せられてぷう".into(),
                categories: vec!["k2vb".into()],
                ..Default::default()
            };
            db.store.create_task(None, &draft).unwrap();
        })
    });
    let (_, first) = open(cx, wide());
    cx.update(|cx| {
        first.update(cx, |v, cx| {
            v.go(Nav::All, cx);
            v.query.my_role = Some(Role::A);
            v.query.priority = Some(Priority::High);
            v.query.time = Some(TimeFilter::Over);
            v.query.sort = Sort::Title;
            v.query.descending = true;
            v.query.category = Some("k2vb".into());
        })
    });
    let saved = cx.update(|cx| first.read(cx).own_state(cx));
    assert_eq!(saved.my_role.as_deref(), Some("A"));
    assert_eq!(saved.priority.as_deref(), Some("High"));
    assert_eq!(saved.time.as_deref(), Some("Over"));
    assert_eq!(saved.sort, "Title");

    let (window, second) = open(cx, wide());
    let state = saved.clone();
    let to = second.clone();
    ui(cx, window, move |window, cx| {
        to.update(cx, |v, cx| v.restore_own(&state, window, cx))
    });
    cx.update(|cx| {
        let q = &second.read(cx).query;
        assert_eq!(q.my_role, Some(Role::A));
        assert_eq!(q.priority, Some(Priority::High));
        assert_eq!(q.time, Some(TimeFilter::Over));
        assert_eq!(q.sort, Sort::Title);
        assert!(q.descending);
        assert_eq!(q.category.as_deref(), Some("k2vb"));
        assert_eq!(second.read(cx).nav, Nav::All);
    });
}

#[gpui_kit::test]
fn the_column_menu_sorts_hides_and_shows_columns(cx: &mut TestAppContext) {
    use malakt_core::view::Sort;
    use malakt_mahoz::state::Column;
    start(cx);
    let (window, view) = open(cx, win(1600., 800.));
    ui(cx, window, |window, cx| {
        window.click("nav-all", cx);
        window.click("quick-add", cx);
        window.input("なかったただ", cx);
        window.press("enter", cx);
    });
    let right_click = |cx: &mut TestAppContext, id: gpui_kit::ElementId| {
        let mut at = None;
        ui(cx, window, |window, _| {
            at = Some(window.find(id).bounds().center());
        });
        let mut v = gpui_kit::VisualTestContext::from_window(window, cx);
        v.simulate_mouse_down(at.unwrap(), MouseButton::Right, Modifiers::default());
        v.simulate_mouse_up(at.unwrap(), MouseButton::Right, Modifiers::default());
        v.run_until_parked();
    };
    let hidden = |cx: &mut TestAppContext, column: Column| {
        cx.update(|cx| {
            view.read(cx)
                .columns
                .iter()
                .find(|c| c.column == column)
                .unwrap()
                .hidden
        })
    };
    let due = ("col-menu", Column::Due as usize);

    right_click(cx, due.into());
    pick(cx, window, "降順で並べ替え");
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!((v.query.sort, v.query.descending), (Sort::Due, true));
        assert!(v.column_menu.is_none());
    });

    right_click(cx, due.into());
    pick(cx, window, "昇順で並べ替え");
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!((v.query.sort, v.query.descending), (Sort::Due, false));
    });

    assert!(!hidden(cx, Column::Due));
    right_click(cx, due.into());
    pick(cx, window, "この列を隠す");
    assert!(hidden(cx, Column::Due));
    ui(cx, window, |window, _| {
        assert!(window
            .try_find(("col-head", Column::Due as usize))
            .is_none())
    });

    right_click(cx, "col-title".into());
    pick(cx, window, Column::Due.label());
    assert!(!hidden(cx, Column::Due));
    ui(cx, window, |window, _| {
        assert!(window
            .try_find(("col-head", Column::Due as usize))
            .is_some())
    });
}

#[gpui_kit::test]
fn workspace_defaults_link_other_workspaces(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    let (here, other) = cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| {
                let here = s.create_workspace(None, "q7xk2mvp")?.id;
                let other = s.create_workspace(None, "w3nd8tra")?.id;
                Ok((here, other))
            })
            .unwrap()
        })
    });
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(here.clone()), cx)));
    cx.run_until_parked();
    ui(cx, window, |window, cx| window.click("ws-settings", cx));
    let at = cx.update(|cx| {
        view.read(cx)
            .workspaces
            .iter()
            .position(|w| w.id == other)
            .unwrap()
    });
    let linked = |cx: &mut TestAppContext| {
        cx.update(|cx| view.read(cx).defaults_draft.link_workspace_ids.clone())
    };
    ui(cx, window, |window, cx| window.click(("def-link", at), cx));
    assert_eq!(linked(cx), std::slice::from_ref(&other));
    ui(cx, window, |window, cx| window.click(("def-link", at), cx));
    assert!(linked(cx).is_empty());
    ui(cx, window, |window, cx| window.click(("def-link", at), cx));
    ui(cx, window, |window, cx| {
        window.click("ws-settings-save", cx)
    });
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
    let saved = store(cx, |s| s.task_defaults(&here).unwrap());
    assert_eq!(saved.link_workspace_ids, [other]);
}

#[gpui_kit::test]
fn every_notice_is_marked_read_at_once(cx: &mut TestAppContext) {
    start(cx);
    let today = malakt_core::view::today();
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let me = db.store.create_person("自分", true).unwrap();
            for title in ["しかもあとで", "時ばか"] {
                let draft = malakt_core::TaskDraft {
                    title: title.into(),
                    due: Some(today.clone()),
                    assignee_ids: vec![me.id.clone()],
                    ..Default::default()
                };
                db.store.create_task(None, &draft).unwrap();
            }
        })
    });
    let (window, view) = open(cx, wide());
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(view.read(cx).unread_notices, 2));
    ui(cx, window, |window, cx| window.click("open-notices", cx));
    ui(cx, window, |window, cx| {
        window.click("notices-read-all", cx)
    });
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.unread_notices, 0);
        assert_eq!(view.modal, Modal::Notices);
        assert_eq!(view.notices.len(), 2);
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find("notices-read-all").is_none())
    });
}

#[gpui_kit::test]
fn a_ticket_is_copied_and_every_ticket_revoked(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    let id = cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| {
                let me = s.create_person("自分", true)?;
                let draft = malakt_core::TaskDraft {
                    title: "うだこの書生".into(),
                    assignee_ids: vec![me.id],
                    ..Default::default()
                };
                Ok(s.create_task(None, &draft)?.id)
            })
            .unwrap()
        })
    });
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
    ui(cx, window, |window, cx| window.click("ticket-open", cx));
    ui(cx, window, |window, cx| {
        assert!(window.try_find("ticket-revoke").is_none());
        window.click("ticket-issue", cx)
    });
    let secret = cx.update(|cx| view.read(cx).issued_ticket.clone().unwrap().secret);
    ui(cx, window, |window, cx| window.click("ticket-copy", cx));
    let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(copied.as_deref(), Some(secret.as_str()));
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).notice.as_deref(),
            Some("完了チケットをコピーしました。")
        )
    });

    ui(cx, window, |window, cx| window.click("ticket-issue", cx));
    cx.update(|cx| assert_eq!(view.read(cx).active_tickets(&id, cx), 2));
    ui(cx, window, |window, cx| window.click("ticket-revoke", cx));
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.active_tickets(&id, cx), 0);
        assert!(view.issued_ticket.is_none());
        assert_eq!(
            view.notice.as_deref(),
            Some("2 枚の完了チケットを取り消しました。")
        );
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find("ticket-revoke").is_none())
    });
}

#[gpui_kit::test]
fn the_sidebar_width_is_set_and_reset_by_a_double_click(cx: &mut TestAppContext) {
    use malakt_mahoz::state::SIDEBAR_WIDTH;
    start(cx);
    let (window, view) = open(cx, wide());
    cx.update(|cx| view.update(cx, |v, cx| v.set_sidebar_width(301.4, cx)));
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.sidebar_width, 301.);
        assert!(!v.sidebar_resizing);
    });
    assert_eq!(
        store(cx, |s| s.setting("sidebar.width").unwrap()).as_deref(),
        Some("301")
    );
    ui(cx, window, |window, cx| {
        window.double_click("sidebar-resize", cx)
    });
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.sidebar_width, SIDEBAR_WIDTH);
        assert!(!v.sidebar_resizing);
    });
    assert_eq!(
        store(cx, |s| s.setting("sidebar.width").unwrap()).as_deref(),
        Some(SIDEBAR_WIDTH.to_string().as_str())
    );
}

#[gpui_kit::test]
fn a_workspace_icon_image_is_chosen_from_a_file_dialog(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    let ws = cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| Ok(s.create_workspace(None, "q7xk2mvp")?.id))
                .unwrap()
        })
    });
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.modal = Modal::WorkspaceIcon(ws.clone());
            cx.notify();
        })
    });
    cx.run_until_parked();
    let dir = tempfile::tempdir().unwrap();
    let svg = dir.path().join("k4v9qz.svg");
    std::fs::write(
        &svg,
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40"><rect width="40" height="40" fill="#2f7d4f"/></svg>"##,
    )
    .unwrap();
    ui(cx, window, |window, cx| window.click("icon-add-image", cx));
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| Some(vec![svg.clone()]));
    cx.run_until_parked();
    let icon = store(cx, |s| s.workspace(&ws).unwrap()).icon.unwrap();
    assert!(malakt_core::icon::is_custom(&icon), "{icon}");
    cx.update(|cx| assert_eq!(view.read(cx).error, None));

    ui(cx, window, |window, cx| window.click("icon-add-image", cx));
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| None);
    cx.run_until_parked();
    assert_eq!(store(cx, |s| s.custom_icons().unwrap()).len(), 1);
}

#[gpui_kit::test]
fn a_selected_part_of_the_description_becomes_a_review_comment(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    let id = cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| {
                let draft = malakt_core::TaskDraft {
                    title: "かぬ何でも".into(),
                    description: "というのは時々我々を捕えて煮".into(),
                    ..Default::default()
                };
                Ok(s.create_task(None, &draft)?.id)
            })
            .unwrap()
        })
    });
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
    let quote = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            view.update(cx, |v, cx| {
                v.description_view.update(cx, |s, cx| s.select_all(cx))
            })
        });
        cx.run_until_parked();
        cx.update(|cx| assert!(view.read(cx).description_selected(cx)));
        ui(cx, window, |window, cx| {
            view.update(cx, |v, cx| v.quote_selection(window, cx))
        });
    };
    quote(cx);
    let anchor = cx.update(|cx| view.read(cx).pending_anchor.clone().unwrap());
    assert_eq!(anchor.exact, "というのは時々我々を捕えて煮");
    ui(cx, window, |window, cx| {
        assert!(window.find("comment-cancel").visible());
        window.click("comment-cancel", cx)
    });
    cx.update(|cx| {
        let v = view.read(cx);
        assert!(v.pending_anchor.is_none());
        assert_eq!(v.comment_mode, malakt_mahoz::state::CommentMode::New);
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find("comment-cancel").is_none())
    });

    quote(cx);
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.inputs.comment.update(cx, |s, cx| {
                s.set_value("々を捕えて煮".to_owned(), window, cx)
            })
        })
    })
    .unwrap();
    ui(cx, window, |window, cx| window.click("comment-submit", cx));
    let comments = store(cx, |s| s.comments(&id).unwrap());
    assert_eq!(comments.len(), 1);
    assert!(comments[0].review);
    assert_eq!(comments[0].anchor.as_ref(), Some(&anchor));
}

#[gpui_kit::test]
fn a_subtask_is_added_by_enter_in_the_detail(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    let parent = cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| Ok(s.add_task_in(None, "間中で一番")?.id))
                .unwrap()
        })
    });
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
    ui(cx, window, |window, cx| {
        window.click("subtask-input", cx);
        window.input("恐ろしいとも思", cx);
        window.press("enter", cx);
    });
    let subtasks = store(cx, |s| s.subtasks(&parent).unwrap());
    assert_eq!(subtasks.len(), 1);
    assert_eq!(subtasks[0].title, "恐ろしいとも思");
    assert_eq!(subtasks[0].parent_id.as_deref(), Some(parent.as_str()));
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.inputs.subtask.read(cx).value().as_ref(), "");
        assert_eq!(v.panel.as_deref(), Some(parent.as_str()));
        assert_eq!(v.detail.as_ref().unwrap().subtasks.len(), 1);
    });
}

#[gpui_kit::test]
fn the_bot_menu_opens_the_bot_settings(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    let first = store(cx, |s| s.ai_bots().unwrap()).remove(0);
    ui(cx, window, |window, cx| window.click(("bot", 0usize), cx));
    ui(cx, window, |window, cx| {
        window.click(("bot-more", 0usize), cx)
    });
    pick(cx, window, "設定");
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.modal, Modal::Appearance);
        assert_eq!(
            v.appearance_section,
            malakt_mahoz::state::CustomizeSection::AiBots
        );
        assert_eq!(
            v.ai_settings.read(cx).bot_open.as_deref(),
            Some(first.id.as_str())
        );
    });
}

#[gpui_kit::test]
fn update_now_installs_the_staged_version(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    let root = tempfile::tempdir().unwrap();
    let (_, installed) = updater(cx, Ok(Some(staged_update(root.path()))), Ok(()));
    assert!(has(cx, window, "update-now"));
    ui(cx, window, |window, cx| window.click("update-now", cx));
    assert_eq!(*installed.lock().unwrap(), ["0.2.0"]);
    cx.update(|cx| assert!(view.read(cx).error.is_none()));
}

#[gpui_kit::test]
fn due_notices_are_switched_in_settings(cx: &mut TestAppContext) {
    use malakt_mahoz::reminders::{Reminders, Target};
    start(cx);
    let (window, view) = open(cx, wide());
    cx.update(|cx| {
        cx.set_global(Reminders {
            target: Some(Target::Toasts),
            run: std::sync::Arc::new(|snapshot, links| {
                Ok(malakt_core::remind::sync(
                    &mut malakt_core::remind::Memory::default(),
                    &snapshot,
                    &links,
                ))
            }),
        })
    });
    let section = malakt_mahoz::state::CustomizeSection::Notices;
    let before = cx.update(|cx| malakt_mahoz::reminders::enabled(cx));
    press_in_settings(cx, window, &view, section, "reminders-switch");
    cx.update(|cx| {
        assert_eq!(malakt_mahoz::reminders::enabled(cx), !before);
        assert!(view.read(cx).error.is_none());
    });
    press_in_settings(cx, window, &view, section, "reminders-switch");
    cx.update(|cx| assert_eq!(malakt_mahoz::reminders::enabled(cx), before));
}

#[gpui_kit::test]
fn the_window_menu_opens_settings_and_switches_fullscreen_and_on_top(cx: &mut TestAppContext) {
    use malakt_mahoz::on_top;
    start(cx);
    let (window, view) = cx.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    cx.run_until_parked();
    let open_menu = |cx: &mut TestAppContext| {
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
    };
    let state = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            (window.is_fullscreen(), on_top::is_on(window, cx))
        })
        .unwrap()
    };

    open_menu(cx);
    pick(cx, window, "設定");
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Appearance));
    ui(cx, window, |window, cx| window.click("dialog-close", cx));
    let_dialogs_settle(cx, window);

    assert_eq!(state(cx), (false, false));
    open_menu(cx);
    pick(cx, window, "全画面");
    assert_eq!(state(cx), (true, false));
    open_menu(cx);
    pick(cx, window, "全画面を終了");
    assert_eq!(state(cx), (false, false));

    open_menu(cx);
    pick(cx, window, "常に最前面に表示");
    assert_eq!(state(cx), (false, true));
    open_menu(cx);
    pick(cx, window, "最前面の表示を解除");
    assert_eq!(state(cx), (false, false));
}

fn settle_both(cx: &mut TestAppContext, child: &mut TestAppContext) {
    for _ in 0..4 {
        cx.run_until_parked();
        child.run_until_parked();
    }
}

#[gpui_kit::test]
fn the_look_chosen_in_one_process_shows_in_every_process(cx: &mut TestAppContext) {
    use gpui_kit::component::ActiveTheme;
    use malakt_mahoz::theme::{self, Choice, Color, Slot};
    start_file(cx);
    let mut child = start_task_child(cx);
    let (window, _) = open(cx, wide());
    let (child_window, _) = open(&mut child, wide());
    let dark = |cx: &mut TestAppContext| cx.update(|cx| cx.theme().mode.is_dark());
    let background =
        |cx: &mut TestAppContext| cx.update(|cx| Color::from(cx.theme().background).hex());

    ui(cx, window, |window, cx| {
        theme::set(Choice::Dark, window, cx).unwrap()
    });
    settle_both(cx, &mut child);
    assert!(dark(cx));
    assert!(dark(&mut child));

    ui(&mut child, child_window, |window, cx| {
        theme::set(Choice::Light, window, cx).unwrap()
    });
    settle_both(cx, &mut child);
    assert!(!dark(cx));
    assert!(!dark(&mut child));

    child.update(|cx| theme::set_color(Slot::Light, Color::parse("#fdf6e3"), cx).unwrap());
    settle_both(cx, &mut child);
    assert_eq!(background(cx), "#fdf6e3");
    assert_eq!(background(&mut child), "#fdf6e3");

    cx.update(|cx| theme::set_feel(theme::Feel::Glass, cx).unwrap());
    settle_both(cx, &mut child);
    assert_eq!(child.update(|cx| theme::feel(cx)), theme::Feel::Glass);
}

#[gpui_kit::test]
fn the_pomodoro_and_timer_opened_in_another_process_open_once_in_the_app(cx: &mut TestAppContext) {
    start_file(cx);
    let mut child = start_task_child(cx);
    open(cx, wide());
    let (child_window, _) = open(&mut child, wide());
    let windows = |cx: &mut TestAppContext| cx.update(|cx| cx.windows().len());
    assert_eq!((windows(cx), windows(&mut child)), (1, 1));

    ui(&mut child, child_window, |window, cx| {
        window.dispatch_action(Box::new(malakt_mahoz::pomodoro::OpenPomodoro), cx)
    });
    settle_both(cx, &mut child);
    assert_eq!((windows(cx), windows(&mut child)), (2, 1));

    ui(&mut child, child_window, |window, cx| {
        window.dispatch_action(Box::new(malakt_mahoz::pomodoro::OpenPomodoro), cx)
    });
    settle_both(cx, &mut child);
    assert_eq!((windows(cx), windows(&mut child)), (2, 1));

    ui(&mut child, child_window, |window, cx| {
        window.dispatch_action(Box::new(malakt_mahoz::timer::OpenTimer), cx)
    });
    settle_both(cx, &mut child);
    assert_eq!((windows(cx), windows(&mut child)), (3, 1));
}

#[gpui_kit::test]
fn two_panes_keep_their_own_editing_and_drafts(cx: &mut TestAppContext) {
    use malakt_mahoz::state::Editing;
    start(cx);
    let panes = two_task_panes(cx, &["たしかもあと", "たただ彼の掌"]);
    panes.click(cx, false, ("title", 0usize));
    let first = cx.update(|cx| panes.left.read(cx).panel.clone()).unwrap();
    let row = cx.update(|cx| {
        let v = panes.right.read(cx);
        v.visible
            .iter()
            .position(|&i| v.tasks[i].id == first)
            .unwrap()
    });
    panes.click(cx, true, ("title", row));

    panes.click(cx, false, "detail-title");
    assert_eq!(panes.both(cx, |v| v.editing), (Some(Editing::Title), None));
    ui(cx, panes.window, |window, cx| window.press("enter", cx));
    assert_eq!(panes.both(cx, |v| v.editing), (None, None));

    let set = |cx: &mut TestAppContext, view: &Entity<MainView>, comment: bool, text: &str| {
        cx.update_window(panes.window, |_, window, cx| {
            let inputs = &view.read(cx).inputs;
            if comment {
                let input = inputs.comment.clone();
                input.update(cx, |s, cx| s.set_value(text.to_owned(), window, cx));
            } else {
                let input = inputs.subtask.clone();
                input.update(cx, |s, cx| s.set_value(text.to_owned(), window, cx));
            }
        })
        .unwrap();
        cx.run_until_parked();
    };
    let drafts = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let of = |v: &MainView| {
                (
                    v.inputs.comment.read(cx).value().to_string(),
                    v.inputs.subtask.read(cx).value().to_string(),
                )
            };
            (of(panes.left.read(cx)), of(panes.right.read(cx)))
        })
    };
    set(cx, &panes.left, true, "そうだこの");
    set(cx, &panes.right, false, "のを見たし");
    assert_eq!(
        drafts(cx),
        (
            ("そうだこの".to_owned(), String::new()),
            (String::new(), "のを見たし".to_owned())
        )
    );

    let left = panes.left.clone();
    ui(cx, panes.window, |window, cx| {
        left.update(cx, |v, cx| v.submit_comment(window, cx))
    });
    assert_eq!(
        panes.both(cx, |v| v.detail.as_ref().map(|d| d.comments.len())),
        (Some(1), Some(1))
    );
    assert_eq!(
        drafts(cx),
        (
            (String::new(), String::new()),
            (String::new(), "のを見たし".to_owned())
        )
    );
}

#[gpui_kit::test]
fn the_rail_opens_notices_artifacts_bots_and_adds(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    let first = store(cx, |s| s.ai_bots().unwrap()).remove(0);
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| s.create_workspace(None, "q7xk2mvp"))
                .unwrap()
        })
    });
    let hide = |cx: &mut TestAppContext| {
        ui(cx, window, |window, cx| window.click("toggle-sidebar", cx));
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(400));
        cx.update(|cx| assert!(view.read(cx).sidebar_hidden));
    };
    hide(cx);

    ui(cx, window, |window, cx| window.click("rail-notices", cx));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Notices));
    ui(cx, window, |window, cx| window.click("dialog-close", cx));
    ui(cx, window, |window, cx| window.click("rail-artifacts", cx));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Artifacts));
    ui(cx, window, |window, cx| window.click("dialog-close", cx));

    ui(cx, window, |window, cx| {
        window.click(("rail-bot", 0usize), cx)
    });
    cx.update(|cx| {
        assert!(view.read(cx).ai_open);
        assert_eq!(view.read(cx).shown_bot(cx), Some(first.id.clone()));
    });

    right_click_on(cx, window, ("rail-bot", 0usize));
    pick(cx, window, "設定");
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.modal, Modal::Appearance);
        assert_eq!(
            v.ai_settings.read(cx).bot_open.as_deref(),
            Some(first.id.as_str())
        );
    });
    ui(cx, window, |window, cx| window.click("dialog-close", cx));

    ui(cx, window, |window, cx| window.click("rail-add-bot", cx));
    assert_eq!(store(cx, |s| s.ai_bots().unwrap()).len(), 2);

    ui(cx, window, |window, cx| window.press("escape", cx));
    if !cx.update(|cx| view.read(cx).sidebar_hidden) {
        hide(cx);
    }
    ui(cx, window, |window, cx| {
        window.click("rail-add-workspace", cx)
    });
    let added = store(cx, |s| s.workspaces().unwrap());
    assert_eq!(added.len(), 2);
    cx.update(|cx| {
        let v = view.read(cx);
        assert!(!v.sidebar_hidden);
        let new = added.iter().find(|w| w.name != "q7xk2mvp").unwrap();
        assert_eq!(v.workspace_naming.as_ref().map(|n| &n.id), Some(&new.id));
    });
}

#[gpui_kit::test]
fn a_bot_name_is_saved_by_clicking_elsewhere_and_the_row_has_a_menu(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| window.click("add-bot", cx));
    let added = store(cx, |s| s.ai_bots().unwrap()).remove(1);
    cx.update(|cx| assert_eq!(view.read(cx).bot_naming.as_deref(), Some(added.id.as_str())));
    ui(cx, window, |window, cx| window.input("天皇", cx));
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    cx.update(|cx| assert_eq!(view.read(cx).bot_naming, None));
    assert_eq!(store(cx, |s| s.ai_bot(&added.id).unwrap()).name, "天皇");

    right_click_on(cx, window, ("bot", 1usize));
    pick(cx, window, "名前を変更");
    cx.update(|cx| assert_eq!(view.read(cx).bot_naming.as_deref(), Some(added.id.as_str())));
    ui(cx, window, |window, cx| window.press("escape", cx));

    ui(cx, window, |window, cx| window.click("nav-notices", cx));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Notices));
}

#[gpui_kit::test]
fn the_detail_changes_progress_parent_place_and_comments(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    let (parent, child, home) = cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| {
                let home = s.create_workspace(None, "q7xk2mvp")?.id;
                let other = s.create_workspace(None, "w3nd8tra")?.id;
                let parent = s.add_task_in(Some(&home), "のを見たし")?.id;
                let draft = malakt_core::TaskDraft {
                    title: "わりと浮いた時".into(),
                    parent_id: Some(parent.clone()),
                    ..Default::default()
                };
                let child = s.create_task(Some(&home), &draft)?.id;
                s.link_task(&child, &other)?;
                s.add_comment(&child, None, "ここで始め")?;
                Ok((parent, child, home))
            })
            .unwrap()
        })
    });
    let task = |cx: &mut TestAppContext| store(cx, |s| s.task(&child).unwrap());
    let open_panel = |cx: &mut TestAppContext, id: &str| {
        let (id, view) = (id.to_owned(), view.clone());
        ui(cx, window, move |window, cx| {
            view.update(cx, |v, cx| v.open_panel(&id, window, cx))
        });
    };
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(home.clone()), cx)));
    open_panel(cx, &parent);
    ui(cx, window, |window, cx| {
        window.click(("subtask", 0usize), cx)
    });
    cx.update(|cx| assert_eq!(view.read(cx).panel.as_deref(), Some(child.as_str())));

    ui(cx, window, |window, cx| {
        window.click(("p-percent", 2usize), cx)
    });
    assert_eq!(task(cx).percent, 50);

    let comments = |cx: &mut TestAppContext| store(cx, |s| s.comments(&child).unwrap());
    ui(cx, window, |window, cx| window.click(("pin", 0usize), cx));
    assert!(comments(cx)[0].pinned);
    ui(cx, window, |window, cx| window.click(("pin", 0usize), cx));
    assert!(!comments(cx)[0].pinned);
    ui(cx, window, |window, cx| {
        window.click(("del-comment", 0usize), cx)
    });
    assert!(comments(cx).is_empty());

    ui(cx, window, |window, cx| {
        window.click(("unlink", 0usize), cx)
    });
    assert!(task(cx).linked_workspace_ids.is_empty());
    ui(cx, window, |window, cx| window.click("parent-clear", cx));
    assert_eq!(task(cx).parent_id, None);

    ui(cx, window, |window, cx| window.click("move-task", cx));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::MoveTasks(vec![child.clone()])));
    ui(cx, window, |window, cx| window.click("move-unfiled", cx));
    assert_eq!(task(cx).workspace_id, None);
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));

    open_panel(cx, &child);
    ui(cx, window, |window, cx| window.click("move-task", cx));
    ui(cx, window, |window, cx| {
        window.click(("move-to", 0usize), cx)
    });
    assert_eq!(task(cx).workspace_id.as_deref(), Some(home.as_str()));
}

#[gpui_kit::test]
fn the_status_dialog_switches_the_next_status(cx: &mut TestAppContext) {
    use malakt_core::Status;
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    let id = cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| Ok(s.add_task_in(None, "とんと見当が")?.id))
                .unwrap()
        })
    });
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    let (to, at_view) = (id.clone(), view.clone());
    ui(cx, window, move |window, cx| {
        at_view.update(cx, |v, cx| v.ask_status(&to, window, cx))
    });
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).modal,
            Modal::Status(id.clone(), Status::Completed)
        )
    });
    let at = Status::ALL
        .iter()
        .position(|s| *s == Status::InProcess)
        .unwrap();
    ui(cx, window, |window, cx| window.click(("st-opt", at), cx));
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).modal,
            Modal::Status(id.clone(), Status::InProcess)
        )
    });
    ui(cx, window, |window, cx| window.click("status-submit", cx));
    assert_eq!(
        store(cx, |s| s.task(&id).unwrap()).status,
        Status::InProcess
    );
}

#[gpui_kit::test]
fn clearing_filters_brings_every_task_back(cx: &mut TestAppContext) {
    use malakt_core::view::Priority;
    start(cx);
    let (window, view) = open(cx, wide());
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| {
                s.add_task_in(None, "見たしかも")?;
                s.add_task_in(None, "うのは時々我")?;
                Ok(())
            })
            .unwrap()
        })
    });
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.query.priority = Some(Priority::High);
            v.inputs
                .search
                .update(cx, |s, cx| s.set_value("見た", window, cx));
            v.refilter();
            cx.notify();
        })
    })
    .unwrap();
    cx.run_until_parked();
    cx.update(|cx| assert!(view.read(cx).visible.is_empty()));
    ui(cx, window, |window, cx| window.click("clear-filters", cx));
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.query.priority, None);
        assert_eq!(v.query.q, "");
        assert_eq!(v.inputs.search.read(cx).value().as_ref(), "");
        assert_eq!(v.visible.len(), 2);
    });
}

#[gpui_kit::test]
fn the_home_lists_due_tasks_mine_only_and_opens_workspaces(cx: &mut TestAppContext) {
    start(cx);
    let today = malakt_core::view::today();
    let ws = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let s = &mut db.store;
            let me = s.create_person("自分", true).unwrap();
            let ws = s.create_workspace(None, "q7xk2mvp").unwrap().id;
            for (title, mine) in [("人間中で一番", true), ("こで生れた", false)] {
                let draft = malakt_core::TaskDraft {
                    title: title.into(),
                    due: Some(today.clone()),
                    assignee_ids: if mine {
                        vec![me.id.clone()]
                    } else {
                        Vec::new()
                    },
                    ..Default::default()
                };
                s.create_task(Some(&ws), &draft).unwrap();
            }
            ws
        })
    });
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| window.click("nav-home", cx));
    let due = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            view.read(cx)
                .due
                .iter()
                .map(|t| t.title.clone())
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(due(cx).len(), 2);
    ui(cx, window, |window, cx| window.click("due-mine", cx));
    cx.update(|cx| assert!(view.read(cx).due_mine));
    assert_eq!(due(cx), ["人間中で一番"]);
    ui(cx, window, |window, cx| window.click("due-mine", cx));
    assert_eq!(due(cx).len(), 2);

    ui(cx, window, |window, cx| {
        window.click(("home-ws", 0usize), cx)
    });
    cx.update(|cx| assert_eq!(view.read(cx).nav, Nav::Workspace(ws.clone())));
}

#[gpui_kit::test]
fn the_title_and_url_are_saved_by_clicking_elsewhere(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        window.click("nav-all", cx);
        window.click("quick-add", cx);
        window.input("だけは記憶して", cx);
        window.press("enter", cx);
    });
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));

    ui(cx, window, |window, cx| window.click("detail-title", cx));
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).editing,
            Some(malakt_mahoz::state::Editing::Title)
        )
    });
    ui(cx, window, |window, cx| {
        window.press("end", cx);
        window.input("いる吾", cx);
    });
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
    assert_eq!(all_tasks(cx)[0].title, "だけは記憶している吾");
    cx.update(|cx| assert_eq!(view.read(cx).editing, None));

    ui(cx, window, |window, cx| window.click("url-add", cx));
    ui(cx, window, |window, cx| {
        window.input("https://ij8nrifm.example/map", cx)
    });
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
    assert_eq!(all_tasks(cx)[0].urls, ["https://ij8nrifm.example/map"]);
    cx.update(|cx| assert_eq!(view.read(cx).editing, None));
}

#[gpui_kit::test]
fn pane_header_buttons_and_menu_split_zoom_tab_and_close(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, win(3600., 1000.));
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    ui(cx, window, |window, cx| window.click("pane-split", cx));
    let panes = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).layout.panes());
    let zoomed = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).layout.zoomed());
    assert_eq!(panes(cx).len(), 2);
    cx.update(|cx| view.update(cx, |v, _| v.pane_pick = None));
    let child = panes(cx)[1];
    let in_pane = |cx: &mut TestAppContext, pane: u32, id: &'static str| {
        ui(cx, window, |window, cx| {
            window.click((id, pane as usize), cx)
        });
        cx.update(|cx| view.update(cx, |v, _| v.pane_pick = None));
    };

    in_pane(cx, child, "pane-split-down");
    assert_eq!(panes(cx).len(), 3);
    let down = *panes(cx).last().unwrap();
    in_pane(cx, down, "pane-split-right");
    assert_eq!(panes(cx).len(), 4);
    let right = *panes(cx).last().unwrap();

    in_pane(cx, right, "pane-zoom");
    assert!(zoomed(cx));
    in_pane(cx, right, "pane-zoom");
    assert!(!zoomed(cx));

    let menu = |cx: &mut TestAppContext, pane: u32, row: usize| {
        right_click_on(cx, window, ("pane-bar", pane as usize));
        for _ in 0..=row {
            ui(cx, window, |window, cx| window.press("down", cx));
        }
        ui(cx, window, |window, cx| window.press("enter", cx));
        cx.update(|cx| view.update(cx, |v, _| v.pane_pick = None));
    };
    menu(cx, right, 5);
    assert!(zoomed(cx));
    menu(cx, right, 5);
    assert!(!zoomed(cx));
    menu(cx, right, 3);
    cx.update(|cx| assert_eq!(view.read(cx).layout.tabs(right).len(), 2));
    let tab = cx.update(|cx| view.read(cx).layout.focus());
    menu(cx, tab, 8);
    cx.update(|cx| assert!(view.read(cx).layout.tabs(right).is_empty()));
    menu(cx, right, 6);
    assert_eq!(panes(cx).len(), 4);
    menu(cx, right, 8);
    assert_eq!(panes(cx).len(), 3);
}

#[gpui_kit::test]
fn the_pane_bot_menu_puts_a_bot_in_the_pane(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, win(3600., 1000.));
    let first = store(cx, |s| s.ai_bots().unwrap()).remove(0);
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    ui(cx, window, |window, cx| window.click("pane-split", cx));
    cx.update(|cx| view.update(cx, |v, _| v.pane_pick = None));
    let child = cx.update(|cx| view.read(cx).layout.panes()[1]);
    ui(cx, window, |window, cx| {
        window.click(("pane-bot", child as usize), cx)
    });
    for key in ["down", "enter"] {
        ui(cx, window, |window, cx| window.press(key, cx));
    }
    let bot = cx.update(|cx| {
        let pane = view.read(cx).children[&child]
            .read(cx)
            .bot_pane
            .clone()
            .unwrap();
        pane.read(cx).pane_bot(cx)
    });
    assert_eq!(bot, Some(first.id));
    cx.update(|cx| assert_eq!(view.read(cx).layout.focus(), child));
}

#[gpui_kit::test]
fn dragging_the_pane_border_resizes_the_panes(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, win(1600., 1000.));
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    ui(cx, window, |window, cx| window.click("pane-split", cx));
    cx.update(|cx| view.update(cx, |v, _| v.pane_pick = None));
    let child = cx.update(|cx| view.read(cx).layout.panes()[1]);
    let width = |cx: &mut TestAppContext| {
        let mut w = px(0.);
        ui(cx, window, |window, _| {
            w = window.find(("pane", child as usize)).bounds().size.width
        });
        w
    };
    let before = width(cx);
    ui(cx, window, |window, cx| {
        let at = window.find(("pane-border", 0usize)).bounds().center();
        let to = at - gpui_kit::point(px(200.), px(0.));
        window.pointer_down(at, MouseButton::Left, cx);
        window.pointer_move(to, Some(MouseButton::Left), cx);
        window.pointer_up(to, MouseButton::Left, cx);
    });
    let after = width(cx);
    assert!(after > before + px(150.), "{before:?} → {after:?}");
    cx.update(|cx| assert!(view.read(cx).border_drag.is_none()));
}

#[gpui_kit::test]
fn table_cells_change_priority_and_assignees_and_rows_are_selected(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, win(1600., 800.));
    let (id, person) = cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| {
                let person = s.create_person("zcqb7stw", false)?.id;
                let id = s.add_task_in(None, "吾輩は猫である")?.id;
                s.add_task_in(None, "名前はまだ無い")?;
                Ok((id, person))
            })
            .unwrap()
        })
    });
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    let row = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let v = view.read(cx);
            v.visible.iter().position(|&i| v.tasks[i].id == id).unwrap()
        })
    };
    let task = |cx: &mut TestAppContext| store(cx, |s| s.task(&id).unwrap());
    let before = task(cx).priority;

    let r = row(cx);
    ui(cx, window, |window, cx| window.click(("prio", r), cx));
    for key in ["down", "enter"] {
        ui(cx, window, |window, cx| window.press(key, cx));
    }
    assert_ne!(task(cx).priority, before);

    let r = row(cx);
    ui(cx, window, |window, cx| window.click(("assignee", r), cx));
    pick(cx, window, "zcqb7stw");
    assert_eq!(task(cx).assignee_ids, [person]);
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.counts.others, 1);
        assert!(v.visible.iter().all(|&i| v.tasks[i].id != id));
    });
    ui(cx, window, |window, cx| window.click("tab-others", cx));
    let r = row(cx);
    ui(cx, window, |window, cx| window.click(("assignee", r), cx));
    pick(cx, window, "zcqb7stw");
    assert!(task(cx).assignee_ids.is_empty());
    ui(cx, window, |window, cx| window.click("tab-open", cx));

    let r = row(cx);
    ui(cx, window, |window, cx| window.click(("select", r), cx));
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.selected.len(), 1);
        assert!(v.selected.contains(&id));
    });
    let r = row(cx);
    ui(cx, window, |window, cx| window.click(("select", r), cx));
    cx.update(|cx| assert!(view.read(cx).selected.is_empty()));
}

#[gpui_kit::test]
fn columns_the_panel_and_the_sidebar_are_resized_by_dragging(cx: &mut TestAppContext) {
    use malakt_mahoz::state::Column;
    start(cx);
    let (window, view) = open(cx, win(1600., 800.));
    let id = cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| Ok(s.add_task_in(None, "どこで生れたか")?.id))
                .unwrap()
        })
    });
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    let drag = |cx: &mut TestAppContext, id: gpui_kit::ElementId, dx: f32| {
        ui(cx, window, |window, cx| {
            let at = window.find(id).bounds().center();
            let to = at + gpui_kit::point(px(dx), px(0.));
            window.pointer_down(at, MouseButton::Left, cx);
            window.pointer_move(to, Some(MouseButton::Left), cx);
            window.pointer_up(to, MouseButton::Left, cx);
        });
    };

    let due = cx.update(|cx| view.read(cx).column_width(Column::Due));
    drag(cx, ("col-resize", Column::Due as usize).into(), -40.);
    cx.update(|cx| {
        let v = view.read(cx);
        assert_ne!(v.column_width(Column::Due), due);
        assert!(v.column_resize.is_none());
    });

    let sidebar = cx.update(|cx| view.read(cx).sidebar_width);
    drag(cx, "sidebar-resize".into(), 60.);
    cx.update(|cx| {
        let v = view.read(cx);
        assert!(v.sidebar_width > sidebar, "{sidebar} → {}", v.sidebar_width);
        assert!(!v.sidebar_resizing);
    });

    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_panel(&id, window, cx))
    });
    let panel = cx.update(|cx| view.read(cx).panel_width);
    drag(cx, "panel-resize".into(), -80.);
    cx.update(|cx| {
        let v = view.read(cx);
        assert!(v.panel_width > panel, "{panel} → {}", v.panel_width);
        assert!(v.panel_resize.is_none());
    });
}

#[gpui_kit::test]
fn a_person_is_deleted_from_the_people_list(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| s.create_person("zcqb7stw", false)).unwrap()
        })
    });
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_people(window, cx))
    });
    let row = cx.update(|cx| {
        view.read(cx)
            .people
            .iter()
            .position(|p| p.name == "zcqb7stw")
            .unwrap()
    });
    ui(cx, window, |window, cx| {
        window.click(("del-person", row), cx)
    });
    let left: Vec<String> = store(cx, |s| s.people().unwrap())
        .into_iter()
        .map(|p| p.name)
        .collect();
    assert!(!left.contains(&"zcqb7stw".to_owned()), "{left:?}");
}

#[gpui_kit::test]
fn clearing_browser_data_can_be_cancelled(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| window.click("open-settings", cx));
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.show_appearance_section(malakt_mahoz::state::CustomizeSection::Browser, window, cx)
        })
    });
    ui(cx, window, |window, cx| window.click("browser-clear", cx));
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).sub_modal,
            Some(malakt_mahoz::state::SubModal::ClearBrowser)
        )
    });
    ui(cx, window, |window, cx| {
        window.click("browser-clear-cancel", cx)
    });
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.sub_modal, None);
        assert_eq!(v.modal, Modal::Appearance);
    });
}

#[gpui_kit::test]
fn the_data_settings_export_and_import_through_the_file_dialogs(cx: &mut TestAppContext) {
    use malakt_mahoz::state::CustomizeSection;
    start(cx);
    let (window, view) = open(cx, wide());
    let id = cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| Ok(s.add_task_in(None, "吾輩は猫である")?.id))
                .unwrap()
        })
    });
    open_settings_at(cx, window, &view, CustomizeSection::Data);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("k8rw2qzn.zip");

    ui(cx, window, |window, cx| window.click("export-all", cx));
    assert!(cx.did_prompt_for_new_path());
    let chosen = path.clone();
    cx.simulate_new_path_selection(move |_| Some(chosen));
    cx.run_until_parked();
    assert!(path.exists());
    cx.update(|cx| {
        let notice = view.read(cx).notice.clone().unwrap();
        assert!(notice.contains("1 件のタスクを"), "{notice}");
    });

    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.modal = Modal::DeleteTasks(vec![id.clone()]);
            v.confirm_delete_tasks(cx);
        })
    });
    assert!(all_tasks(cx).is_empty());
    open_settings_at(cx, window, &view, CustomizeSection::Data);
    ui(cx, window, |window, cx| window.click("import-all", cx));
    assert!(cx.did_prompt_for_paths());
    let chosen = path.clone();
    cx.simulate_path_prompt_response(move |_| Some(vec![chosen]));
    cx.run_until_parked();
    let tasks = all_tasks(cx);
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].id, id);
    cx.update(|cx| {
        let notice = view.read(cx).notice.clone().unwrap();
        assert_eq!(notice.as_ref(), "1 件のタスクを取り込みました。");
    });
}

#[gpui_kit::test]
fn the_window_settings_open_the_pomodoro_and_the_timer(cx: &mut TestAppContext) {
    use malakt_mahoz::state::CustomizeSection;
    start(cx);
    let (window, view) = open(cx, wide());
    open_settings_at(cx, window, &view, CustomizeSection::Window);
    let before = cx.update(|cx| cx.windows().len());
    ui(cx, window, |window, cx| window.click("open-pomodoro", cx));
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows().len()), before + 1);
    ui(cx, window, |window, cx| window.click("open-timer", cx));
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows().len()), before + 2);
}

#[gpui_kit::test]
fn the_alert_hour_goes_back_to_the_standard(cx: &mut TestAppContext) {
    use malakt_core::alert::{HOUR_CHOICES, STANDARD_HOUR};
    use malakt_mahoz::state::CustomizeSection;
    start(cx);
    let (window, view) = open(cx, wide());
    open_settings_at(cx, window, &view, CustomizeSection::Notices);
    let hour = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).due_alert_standard(cx).hour);
    let other = HOUR_CHOICES
        .iter()
        .position(|h| *h != STANDARD_HOUR)
        .unwrap();
    ui(cx, window, |window, cx| {
        window.click(("alert-hour", other), cx)
    });
    assert_eq!(hour(cx), HOUR_CHOICES[other]);
    ui(cx, window, |window, cx| {
        window.click("alert-hour-reset", cx)
    });
    assert_eq!(hour(cx), STANDARD_HOUR);
}

#[gpui_kit::test]
fn an_own_theme_name_is_saved_by_clicking_elsewhere(cx: &mut TestAppContext) {
    use malakt_mahoz::state::CustomizeSection;
    use malakt_mahoz::theme;
    start(cx);
    let (window, view) = open(cx, wide());
    open_settings_at(cx, window, &view, CustomizeSection::Theme);
    ui(cx, window, |window, cx| window.click("preset-save", cx));
    ui(cx, window, |window, cx| window.input("p2xv7kqm", cx));
    ui(cx, window, |window, cx| window.press("enter", cx));
    assert_eq!(
        cx.update(|cx| theme::own_presets(cx).unwrap()[0].name.clone()),
        "p2xv7kqm"
    );

    ui(cx, window, |window, cx| {
        window.click(("own-preset-name", 0usize), cx)
    });
    cx.update(|cx| assert_eq!(view.read(cx).preset_naming, Some(0)));
    ui(cx, window, |window, cx| window.input("w9tc3hbd", cx));
    ui(cx, window, |window, cx| {
        window.click(("preset", 0usize), cx)
    });
    cx.update(|cx| assert_eq!(view.read(cx).preset_naming, None));
    assert_eq!(
        cx.update(|cx| theme::own_presets(cx).unwrap()[0].name.clone()),
        "w9tc3hbd"
    );
}

#[gpui_kit::test]
fn the_round_button_adds_a_task(cx: &mut TestAppContext) {
    start(cx);
    let (window, _view) = open(cx, wide());
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    assert!(all_tasks(cx).is_empty());
    ui(cx, window, |window, cx| window.click("fab-new-task", cx));
    assert_eq!(all_tasks(cx).len(), 1);
}

#[gpui_kit::test]
fn the_detail_starts_the_description_changes_priority_and_asks_to_delete(cx: &mut TestAppContext) {
    use malakt_mahoz::state::Editing;
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    let id = cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| Ok(s.add_task_in(None, "名前はまだ無い")?.id))
                .unwrap()
        })
    });
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    let (to, at) = (id.clone(), view.clone());
    ui(cx, window, move |window, cx| {
        at.update(cx, |v, cx| v.open_panel(&to, window, cx))
    });

    ui(cx, window, |window, cx| {
        window.click("detail-description", cx)
    });
    cx.update(|cx| assert_eq!(view.read(cx).editing, Some(Editing::Description)));
    ui(cx, window, |window, cx| window.press("escape", cx));

    let before = store(cx, |s| s.task(&id).unwrap()).priority;
    ui(cx, window, |window, cx| window.click("p-prio", cx));
    for key in ["down", "enter"] {
        ui(cx, window, |window, cx| window.press(key, cx));
    }
    assert_ne!(store(cx, |s| s.task(&id).unwrap()).priority, before);

    let (background, danger) = cx.update(|cx| {
        let theme = gpui_kit::component::ActiveTheme::theme(cx);
        (theme.background, theme.danger)
    });
    let fill = fill_of(cx, window, "delete-task");
    assert!(filled_with(&fill, background), "{fill:?}");
    cx.update(|cx| cx.set_reduce_motion(true));
    let mut over = Point::default();
    ui(cx, window, |window, _| {
        over = window.find("delete-task").bounds().center()
    });
    let mut v = gpui_kit::VisualTestContext::from_window(window, cx);
    v.simulate_mouse_move(over, None, Modifiers::default());
    next_frame_after(cx, window, 300);
    let fill = fill_of(cx, window, "delete-task");
    assert!(
        fill.iter()
            .any(|found| found.a > 0.99 && gpui_kit::Hsla { a: 1., ..*found } == danger),
        "{fill:?}"
    );
    ui(cx, window, |window, cx| window.click("delete-task", cx));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::DeleteTasks(vec![id.clone()])));
    let fill = fill_of(cx, window, "confirm-delete-tasks");
    assert!(filled_with(&fill, danger), "{fill:?}");
    assert_eq!(all_tasks(cx).len(), 1);
}

#[gpui_kit::test]
fn the_bot_menu_opens_the_bot_in_a_pane(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, win(3600., 1000.));
    let first = store(cx, |s| s.ai_bots().unwrap()).remove(0);
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    right_click_on(cx, window, ("bot", 0usize));
    pick(cx, window, "ペインで開く");
    let panes = cx.update(|cx| view.read(cx).layout.panes());
    assert_eq!(panes.len(), 2);
    let bot = cx.update(|cx| {
        let pane = view.read(cx).children[&panes[1]]
            .read(cx)
            .bot_pane
            .clone()
            .unwrap();
        pane.read(cx).pane_bot(cx)
    });
    assert_eq!(bot, Some(first.id));
}

#[gpui_kit::test]
fn pane_keys_split_and_close_panes_and_open_the_ai(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, win(3600., 1000.));
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    let panes = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).layout.panes().len());
    assert_eq!(panes(cx), 1);
    ui(cx, window, |window, cx| window.press("ctrl-b", cx));
    cx.update(|cx| assert!(view.read(cx).pane_prefix));
    ui(cx, window, |window, cx| window.press("v", cx));
    cx.update(|cx| assert!(!view.read(cx).pane_prefix));
    assert_eq!(panes(cx), 2);
    cx.update(|cx| view.update(cx, |v, _| v.pane_pick = None));
    ui(cx, window, |window, cx| {
        window.press(key("ctrl-x", "cmd-x"), cx)
    });
    assert_eq!(panes(cx), 1);

    let open_ai = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).ai_open);
    let before = open_ai(cx);
    ui(cx, window, |window, cx| window.press("secondary-j", cx));
    assert_eq!(open_ai(cx), !before);
    ui(cx, window, |window, cx| window.press("secondary-j", cx));
    assert_eq!(open_ai(cx), before);
}

#[gpui_kit::test]
fn a_notice_in_a_pane_closes_by_a_click_and_stays_in_that_pane(cx: &mut TestAppContext) {
    start(cx);
    let panes = two_task_panes(cx, &["どこで生れたか", "とんと見当がつかぬ"]);
    for view in [&panes.left, &panes.right] {
        cx.update(|cx| {
            view.update(cx, |v, cx| {
                v.notice = Some("x3mf8wqa".into());
                cx.notify();
            })
        });
    }
    ui(cx, panes.window, |_, _| {});
    panes.click(cx, true, "pane-notice");
    assert_eq!(panes.both(cx, |v| v.notice.is_some()), (true, false));
}

#[gpui_kit::test]
fn a_home_due_row_opens_the_task_and_its_menu_changes_the_due_format(cx: &mut TestAppContext) {
    use malakt_core::view::DueFormat;
    start(cx);
    let today = malakt_core::view::today();
    let id = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let draft = malakt_core::TaskDraft {
                title: "薄暗いじめじめした所".into(),
                due: Some(today.clone()),
                ..Default::default()
            };
            db.store.create_task(None, &draft).unwrap().id
        })
    });
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| window.click("nav-home", cx));
    let format = |cx: &mut TestAppContext| cx.update(|cx| malakt_mahoz::theme::due_format(cx));
    let other = if format(cx) == DueFormat::Date {
        ("相対で表示", DueFormat::Relative)
    } else {
        ("日付で表示", DueFormat::Date)
    };
    right_click_on(cx, window, ("home-due", 0usize));
    pick(cx, window, other.0);
    assert_eq!(format(cx), other.1);

    ui(cx, window, |window, cx| window.click(("due", 0usize), cx));
    cx.update(|cx| assert_eq!(view.read(cx).panel.as_deref(), Some(id.as_str())));
}

#[gpui_kit::test]
fn the_backdrop_image_is_chosen_from_a_file_dialog(cx: &mut TestAppContext) {
    use malakt_mahoz::theme::{self, Scene};
    start(cx);
    let (window, view) = open(cx, wide());
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.modal = Modal::Appearance;
            v.open_scene_picker(cx);
        })
    });
    cx.run_until_parked();
    let dir = tempfile::tempdir().unwrap();
    let own = dir.path().join("h6qz3tnw.png");
    image::RgbaImage::from_pixel(8, 8, image::Rgba([20, 80, 160, 255]))
        .save(&own)
        .unwrap();
    ui(cx, window, |window, cx| window.click("scene-file", cx));
    assert!(cx.did_prompt_for_paths());
    let chosen = own.clone();
    cx.simulate_path_prompt_response(move |_| Some(vec![chosen]));
    cx.run_until_parked();
    assert!(cx.update(|cx| view.read(cx).error.is_none()));
    assert_eq!(cx.update(|cx| theme::scene(cx)), Scene::File(own.clone()));
}

#[gpui_kit::test]
fn the_history_names_a_deleted_parent_as_deleted(cx: &mut TestAppContext) {
    use malakt_core::TaskDraft;
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    let (gone, kept, child) = cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| {
                let gone = s.add_task_in(None, "ニャーニャー泣いていた")?;
                let kept = s.add_task_in(None, "書生という人間")?;
                let child = s.add_task_in(None, "掌に載せられて")?;
                let mut d = TaskDraft::from(&s.task(&child.id)?);
                d.parent_id = Some(gone.id.clone());
                s.update_task(&child.id, &d)?;
                d.parent_id = Some(kept.id.clone());
                s.update_task(&child.id, &d)?;
                s.delete_task(&gone.id)?;
                Ok((gone, kept, child))
            })
            .unwrap()
        })
    });
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| v.open_panel(&child.id, window, cx))
    })
    .unwrap();
    ui(cx, window, |_, _| {});
    cx.update(|cx| {
        let v = view.read(cx);
        let texts: Vec<String> = v
            .timeline_events(v.detail.as_ref().unwrap(), cx)
            .into_iter()
            .map(|e| e.text)
            .collect();
        assert!(
            texts.contains(&"親タスクを「削除したタスク」に設定しました".to_owned()),
            "{texts:?}"
        );
        assert!(texts.iter().any(|t| t.contains(&kept.title)), "{texts:?}");
        assert!(!texts.iter().any(|t| t.contains(&gone.title)), "{texts:?}");
    });
}

#[gpui_kit::test]
fn resizing_the_window_saves_its_size_in_the_session(cx: &mut TestAppContext) {
    use malakt_mahoz::session;
    start(cx);
    let (window, _view) = cx.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    cx.run_until_parked();
    let size = |cx: &mut TestAppContext| {
        cx.update(|cx| session::saved(cx))[0]
            .bounds
            .map(|b| (b[2], b[3]))
    };
    assert_ne!(size(cx), Some((1234., 789.)));
    let v = gpui_kit::VisualTestContext::from_window(window, cx);
    v.simulate_resize(gpui_kit::size(px(1234.), px(789.)));
    cx.run_until_parked();
    assert_eq!(size(cx), Some((1234., 789.)));
}

#[gpui_kit::test]
fn the_estimate_picker_closes_when_clicking_outside(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| Ok(s.add_task_in(None, "フワフワした感じ")?.id))
                .unwrap()
        })
    });
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
    ui(cx, window, |window, cx| window.click("estimate-value", cx));
    cx.update(|cx| assert!(view.read(cx).estimate_pick.is_some()));
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    cx.update(|cx| assert!(view.read(cx).estimate_pick.is_none()));
    assert_eq!(all_tasks(cx)[0].estimate, None);
}

#[gpui_kit::test]
fn a_done_task_outside_the_list_asks_to_reopen_with_a_comment(cx: &mut TestAppContext) {
    use malakt_core::Status;
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    let (here, id) = cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| {
                let here = s.create_workspace(None, "k5vn2rqx")?.id;
                let there = s.create_workspace(None, "t8hd4wme")?.id;
                let id = s.add_task_in(Some(&there), "どこで生れたか")?.id;
                s.set_task_status(&id, Status::Completed)?;
                Ok((here, id))
            })
            .unwrap()
        })
    });
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(here), cx)));
    let (to, at) = (id.clone(), view.clone());
    ui(cx, window, move |window, cx| {
        at.update(cx, |v, cx| v.open_panel(&to, window, cx))
    });
    cx.update(|cx| {
        let v = view.read(cx);
        assert!(v.tasks.iter().all(|t| t.id != id));
        assert_eq!(v.panel.as_deref(), Some(id.as_str()));
    });
    ui(cx, window, |window, cx| {
        window.click("status-with-comment", cx)
    });
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).modal,
            Modal::Status(id.clone(), Status::NeedsAction)
        )
    });
}

#[gpui_kit::test]
fn the_rail_menus_add_a_workspace_and_choose_the_main_bot(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    let second = cx
        .update(|cx| view.update(cx, |v, cx| v.write(cx, |s| s.create_ai_bot("n4kc8vzp", ""))))
        .unwrap();
    ui(cx, window, |window, cx| window.click("toggle-sidebar", cx));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(400));
    cx.update(|cx| assert!(view.read(cx).sidebar_hidden));

    let row = cx.update(|cx| {
        view.read(cx)
            .bots
            .iter()
            .position(|b| b.id == second.id)
            .unwrap()
    });
    right_click_on(cx, window, ("rail-bot", row));
    pick(cx, window, "メイン");
    cx.update(|cx| assert_eq!(view.read(cx).main_bot.as_deref(), Some(second.id.as_str())));

    let before = cx.update(|cx| view.read(cx).workspaces.len());
    let mut blank = None;
    ui(cx, window, |window, _| {
        let rail = window.find("rail").bounds();
        blank = Some(gpui_kit::point(rail.center().x, rail.bottom() - px(8.)));
    });
    right_click_at(cx, window, blank.unwrap());
    pick(cx, window, "ワークスペースを追加");
    cx.update(|cx| assert_eq!(view.read(cx).workspaces.len(), before + 1));
}

#[gpui_kit::test]
fn the_estimate_picker_closes_by_pressing_its_value_again(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| Ok(s.add_task_in(None, "とんと見当がつかぬ")?.id))
                .unwrap()
        })
    });
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
    ui(cx, window, |window, cx| window.click("estimate-value", cx));
    cx.update(|cx| assert!(view.read(cx).estimate_pick.is_some()));
    ui(cx, window, |window, cx| window.click("estimate-value", cx));
    cx.update(|cx| assert!(view.read(cx).estimate_pick.is_none()));
}

#[test]
fn settings_pages_list_their_sections_and_ai_sections_name_their_group() {
    use malakt_mahoz::ai_settings::AiGroup;
    use malakt_mahoz::state::{CustomizeSection, SettingsPage};
    let mut seen = Vec::new();
    for page in SettingsPage::ALL {
        for section in page.sections() {
            assert_eq!(section.page(), page);
            seen.push(section);
        }
    }
    assert_eq!(seen.len(), CustomizeSection::ALL.len());
    assert_eq!(CustomizeSection::AiBots.ai_group(), Some(AiGroup::Bots));
    assert_eq!(CustomizeSection::AiGithub.ai_group(), Some(AiGroup::Github));
    assert_eq!(CustomizeSection::Theme.ai_group(), None);
}

fn quads_over_the_last_card_corner(cx: &mut TestAppContext, window: AnyWindowHandle) -> Vec<f32> {
    cx.update_window(window, |_, window, _| {
        let scale = window.scale_factor();
        let view = window.viewport_size();
        let gap = 8. * malakt_mahoz::UI_SCALE;
        let spot = (
            (f32::from(view.width) - gap - 2.) * scale,
            (f32::from(view.height) - gap - 2.) * scale,
        );
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| !quad.background.is_transparent())
            .filter(|quad| quad.bounds.size.width.0 < f32::from(view.width) * scale * 0.9)
            .filter(|quad| {
                [quad.bounds, quad.content_mask.bounds].iter().all(|b| {
                    b.origin.x.0 <= spot.0
                        && b.origin.y.0 <= spot.1
                        && b.origin.x.0 + b.size.width.0 >= spot.0
                        && b.origin.y.0 + b.size.height.0 >= spot.1
                })
            })
            .map(|quad| quad.corner_radii.bottom_right.0 / scale)
            .collect()
    })
    .unwrap()
}

#[gpui_kit::test]
fn floating_panes_cut_their_content_to_the_round_card_corner(cx: &mut TestAppContext) {
    use malakt_core::panes::{Action, Dir};
    start(cx);
    cx.update(|cx| malakt_mahoz::theme::set_floating(true, cx).unwrap());
    let (window, view) = open(cx, win(1600., 1000.));
    cx.update(|cx| view.update(cx, |v, cx| v.reload(cx)));
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.pick_pane_content(0, window, cx))
    });
    ui(cx, window, |_, _| {});
    let alone = quads_over_the_last_card_corner(cx, window);
    assert!(alone.len() >= 2, "{alone:?}");
    assert!(alone.iter().all(|radius| *radius >= 10.), "{alone:?}");

    ui(cx, window, |_, cx| {
        view.update(cx, |v, cx| {
            v.pane_pick = None;
            cx.notify()
        })
    });
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.pane_action(Action::Split(Dir::Right), window, cx)
        })
    });
    ui(cx, window, |_, _| {});
    let split = quads_over_the_last_card_corner(cx, window);
    assert!(split.len() >= 2, "{split:?}");
    assert!(split.iter().all(|radius| *radius >= 10.), "{split:?}");
}

fn quads_cut_outside_the_side_card(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    side: &'static str,
) -> Vec<String> {
    cx.update_window(window, |_, window, _| {
        let scale = window.scale_factor();
        let gap = 8. * malakt_mahoz::UI_SCALE;
        let side = window.find(side).bounds();
        let card = (
            (f32::from(side.left()) + gap) * scale,
            (f32::from(side.top()) + gap / 2.) * scale,
            (f32::from(side.right()) - gap / 2.) * scale,
            (f32::from(side.bottom()) - gap) * scale,
        );
        let inside = |b: &gpui_kit::Bounds<gpui_kit::ScaledPixels>| {
            b.origin.x.0 >= card.0 - 0.5
                && b.origin.y.0 >= card.1 - 0.5
                && b.origin.x.0 + b.size.width.0 <= card.2 + 0.5
                && b.origin.y.0 + b.size.height.0 <= card.3 + 0.5
        };
        let area = side.scale(scale);
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| !quad.background.is_transparent())
            .filter(|quad| {
                let b = quad.bounds;
                b.origin.x >= area.origin.x
                    && b.origin.y >= area.origin.y
                    && b.origin.x.0 + b.size.width.0 <= area.origin.x.0 + area.size.width.0
                    && b.origin.y.0 + b.size.height.0 <= area.origin.y.0 + area.size.height.0
            })
            .filter(|quad| {
                (quad.bounds.size.width.0 - (card.2 - card.0)).abs() > 0.5
                    || (quad.bounds.size.height.0 - (card.3 - card.1)).abs() > 0.5
            })
            .filter(|quad| !inside(&quad.content_mask.bounds))
            .map(|quad| format!("{:?} {:?}", quad.bounds, quad.content_mask.bounds))
            .collect()
    })
    .unwrap()
}

#[gpui_kit::test]
fn the_side_menu_and_the_rail_scroll_inside_their_floating_card(cx: &mut TestAppContext) {
    start(cx);
    cx.update(|cx| malakt_mahoz::theme::set_floating(true, cx).unwrap());
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            for _ in 0..40 {
                db.store.create_workspace(None, "q7xk2mvp").unwrap();
            }
        })
    });
    let (window, view) = open(cx, win(1280., 480.));
    cx.update(|cx| view.update(cx, |v, cx| v.reload(cx)));
    ui(cx, window, |_, _| {});
    let mut top = None;
    ui(cx, window, |window, cx| {
        top = Some(window.find("nav-home").bounds().top());
        window.scroll(
            "nav-home",
            gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-3000.))),
            cx,
        )
    });
    ui(cx, window, |window, _| {
        assert!(window.find("nav-home").bounds().top() < top.unwrap());
    });
    let cut = quads_cut_outside_the_side_card(cx, window, "sidebar");
    assert!(cut.is_empty(), "{cut:?}");

    ui(cx, window, |window, cx| window.click("toggle-sidebar", cx));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(400));
    ui(cx, window, |window, cx| {
        top = Some(window.find("rail-home").bounds().top());
        window.scroll(
            "rail-home",
            gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-3000.))),
            cx,
        )
    });
    ui(cx, window, |window, _| {
        assert!(window.find("rail-home").bounds().top() < top.unwrap());
        assert!(window.find(("rail-ws", 39usize)).visible());
    });
    let cut = quads_cut_outside_the_side_card(cx, window, "rail");
    assert!(cut.is_empty(), "{cut:?}");
}

#[gpui_kit::test]
fn the_main_window_comes_to_the_front_at_launch_and_the_touched_window_asks_to_unlock(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    use malakt_mahoz::session;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    a.update(|cx| malakt_mahoz::init(Store::open(&path).unwrap(), cx));
    a.update(|cx| {
        malakt_mahoz::open_main_window(cx).unwrap();
        malakt_mahoz::open_main_window(cx).unwrap();
    });
    a.run_until_parked();
    a.update(session::quitting);
    a.run_until_parked();
    lock::enable(&mut Store::open(&path).unwrap()).unwrap();

    b.update(|cx| malakt_mahoz::init(Store::open(&path).unwrap(), cx));
    let asked = passkey(b, Ok(()));
    let (main, _view) = b.update(|cx| malakt_mahoz::open_saved_windows(cx).unwrap());
    b.run_until_parked();
    let windows = b.update(|cx| cx.windows());
    assert_eq!(windows.len(), 2);
    let other = windows.into_iter().find(|w| *w != main).unwrap();
    b.update_window(other, |_, window, _| window.activate_window())
        .unwrap();
    assert_eq!(b.update(|cx| cx.active_window()), Some(other));

    b.update(malakt_mahoz::front_main);
    b.run_until_parked();
    assert_eq!(b.update(|cx| cx.active_window()), Some(main));
    assert!(asked.lock().unwrap().is_empty());
    assert!(!unlocked(b));

    b.simulate_keystrokes(other, "a");
    b.run_until_parked();
    assert!(asked.lock().unwrap().is_empty());

    b.simulate_keystrokes(main, "a");
    b.run_until_parked();
    assert_eq!(*asked.lock().unwrap(), ["ロックを解除"]);
    assert!(unlocked(b));
}

#[gpui_kit::test]
fn only_a_key_in_a_locked_window_asks_for_the_passkey_in_that_window(cx: &mut TestAppContext) {
    start(cx);
    let (first, first_view) = open(cx, wide());
    let (second, second_view) = open(cx, wide());
    enable_lock(cx);
    cx.update(db::lock_now);
    cx.run_until_parked();
    let asked = passkey(cx, Err(Failure::Denied));
    let error = |cx: &mut TestAppContext, view: &Entity<MainView>| {
        cx.update(|cx| view.read(cx).error.clone().map(|e| e.to_string()))
    };

    for window in [second, first, second] {
        cx.update_window(window, |_, window, _| window.activate_window())
            .unwrap();
        cx.run_until_parked();
        ui(cx, window, |_, _| {});
        let mut v = gpui_kit::VisualTestContext::from_window(window, cx);
        let at = Point::new(px(40.), px(200.));
        v.simulate_mouse_move(at, None, Modifiers::default());
        v.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
        v.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
        v.run_until_parked();
    }
    assert!(asked.lock().unwrap().is_empty());
    cx.update(|cx| assert!(!first_view.read(cx).verifying(cx)));
    assert!(!unlocked(cx));

    cx.simulate_keystrokes(second, "secondary-shift-l");
    cx.run_until_parked();
    assert!(asked.lock().unwrap().is_empty());

    cx.simulate_keystrokes(second, "a");
    cx.run_until_parked();
    assert_eq!(*asked.lock().unwrap(), ["ロックを解除"]);
    assert_eq!(
        error(cx, &second_view).as_deref(),
        Some("パスキーで確認できませんでした")
    );
    assert_eq!(error(cx, &first_view), None);
    assert!(!unlocked(cx));

    let asked = passkey(cx, Ok(()));
    cx.simulate_keystrokes(first, "a");
    cx.run_until_parked();
    assert!(asked.lock().unwrap().is_empty());
    assert!(!unlocked(cx));

    cx.update_window(first, |_, window, _| window.activate_window())
        .unwrap();
    cx.run_until_parked();
    cx.simulate_keystrokes(first, "a");
    cx.run_until_parked();
    assert_eq!(*asked.lock().unwrap(), ["ロックを解除"]);
    assert!(unlocked(cx));
    cx.simulate_keystrokes(first, "a");
    cx.run_until_parked();
    assert_eq!(asked.lock().unwrap().len(), 1);
}

#[gpui_kit::test]
fn a_modifier_let_go_after_the_window_came_to_the_front_does_not_ask_for_the_passkey(
    cx: &mut TestAppContext,
) {
    start(cx);
    let (window, _view) = open(cx, wide());
    enable_lock(cx);
    cx.update(db::lock_now);
    cx.run_until_parked();
    let asked = passkey(cx, Ok(()));
    cx.update_window(window, |_, window, _| window.activate_window())
        .unwrap();
    cx.run_until_parked();
    ui(cx, window, |_, _| {});

    for held in [
        Modifiers::alt(),
        Modifiers::control(),
        Modifiers::shift(),
        Modifiers::command(),
    ] {
        let mut v = gpui_kit::VisualTestContext::from_window(window, cx);
        v.simulate_modifiers_change(held);
        v.simulate_modifiers_change(Modifiers::default());
        v.run_until_parked();
    }
    assert!(asked.lock().unwrap().is_empty());
    assert!(!unlocked(cx));

    cx.simulate_keystrokes(window, "a");
    cx.run_until_parked();
    assert_eq!(*asked.lock().unwrap(), ["ロックを解除"]);
    assert!(unlocked(cx));
}

#[gpui_kit::test]
fn a_window_restored_in_another_process_opens_behind_the_main_window(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    use malakt_mahoz::{child, ipc, session};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    lock::enable(&mut Store::open(&path).unwrap()).unwrap();
    start_pair(a, b, &path);
    a.update(child::serve);
    let asked = passkey(a, Ok(()));
    let (main, _view) = a.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    let proc = b.update(|cx| ipc::here(cx));
    a.update(|cx| session::wait_behind(proc, cx));
    a.update(malakt_mahoz::front_main);
    pump(a, b);
    assert!(asked.lock().unwrap().is_empty());
    assert_eq!(a.update(|cx| cx.active_window()), None);

    let state = session::WindowState {
        nav: "all".into(),
        q: "k3vq9mzt".into(),
        ..Default::default()
    };
    let open = child::Open::parse(&child::Open::Behind(Box::new(state)).arg()).unwrap();
    b.update(|cx| child::open_here(&open, cx)).unwrap();
    pump(a, b);
    assert_eq!(b.update(|cx| cx.windows()).len(), 1);
    assert_eq!(b.update(|cx| cx.active_window()), None);
    assert_eq!(a.update(|cx| cx.active_window()), Some(main));
    assert!(asked.lock().unwrap().is_empty());
    assert!(!unlocked(a) && !unlocked(b));
    let saved = a.update(|cx| session::saved(cx));
    assert_eq!(saved.len(), 2);
    assert_eq!(saved[1].q, "k3vq9mzt");
}

fn app_mark(cx: &mut TestAppContext, window: AnyWindowHandle) -> Option<String> {
    let mut label = None;
    ui(cx, window, |window, _| {
        label = window
            .try_find("app-mark")
            .map(|mark| mark.label().unwrap_or_default().to_owned());
    });
    label
}

fn app_look(cx: &mut TestAppContext) -> malakt_mahoz::app_look::AppLook {
    cx.update(|cx| malakt_mahoz::app_look::current(cx).clone())
}

#[gpui_kit::test]
fn the_app_name_is_hidden_and_renamed_in_settings_in_every_window(cx: &mut TestAppContext) {
    use malakt_mahoz::app_look::AppLook;
    start(cx);
    let (window, view) = open(cx, wide());
    let (other, _) = open(cx, wide());
    assert_eq!(app_mark(cx, window).as_deref(), Some("MALAKT MAHOZ"));
    assert_eq!(app_mark(cx, other).as_deref(), Some("MALAKT MAHOZ"));

    open_settings_at(
        cx,
        window,
        &view,
        malakt_mahoz::state::CustomizeSection::App,
    );
    ui(cx, window, |window, _| {
        assert!(window.try_find("app-name").is_some());
        assert!(window.try_find("app-icon-open").is_some());
    });
    ui(cx, window, |window, cx| {
        window.click(("app-name-shown", 1usize), cx)
    });
    assert!(app_look(cx).hidden);
    assert_eq!(app_mark(cx, window), None);
    assert_eq!(app_mark(cx, other), None);
    ui(cx, window, |window, _| {
        assert!(window.try_find("app-name").is_none())
    });

    ui(cx, window, |window, cx| {
        window.click(("app-name-shown", 0usize), cx)
    });
    assert!(!app_look(cx).hidden);
    let input = cx.update(|cx| view.read(cx).inputs.app_name.clone());
    ui(cx, window, |window, cx| {
        input.update(cx, |s, cx| s.focus(window, cx));
        window.input("q7xk2mvp", cx);
    });
    ui(cx, window, |window, cx| window.press("enter", cx));
    assert_eq!(app_look(cx).name.as_deref(), Some("q7xk2mvp"));
    assert_eq!(app_mark(cx, window).as_deref(), Some("q7xk2mvp"));
    assert_eq!(app_mark(cx, other).as_deref(), Some("q7xk2mvp"));
    assert_eq!(
        store(cx, |s| AppLook::read(s).unwrap()).name.as_deref(),
        Some("q7xk2mvp")
    );

    ui(cx, window, |window, cx| window.click("app-name-reset", cx));
    assert_eq!(app_look(cx).name, None);
    assert_eq!(cx.update(|cx| input.read(cx).value().to_string()), "");
    assert_eq!(app_mark(cx, other).as_deref(), Some("MALAKT MAHOZ"));
}

#[gpui_kit::test]
fn the_app_icon_is_picked_from_icons_colors_and_images(cx: &mut TestAppContext) {
    use malakt_mahoz::app_look::AppLook;
    start(cx);
    let (window, view) = open(cx, wide());
    let (other, _) = open(cx, wide());
    open_settings_at(
        cx,
        window,
        &view,
        malakt_mahoz::state::CustomizeSection::App,
    );
    ui(cx, window, |window, cx| window.click("app-icon-open", cx));
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).sub_modal,
            Some(malakt_mahoz::state::SubModal::AppIcon)
        )
    });
    ui(cx, window, |window, cx| {
        window.click(("app-icon", 0usize), cx)
    });
    let icon = malakt_mahoz::state::WORKSPACE_ICONS[0];
    assert_eq!(app_look(cx).icon.as_deref(), Some(icon));
    assert_eq!(app_look(cx).color, None);
    ui(cx, window, |window, cx| {
        window.click(("app-icon-color", 6usize), cx)
    });
    assert_eq!(
        app_look(cx).color.as_deref(),
        Some(malakt_core::WORKSPACE_COLORS[5])
    );
    assert_eq!(app_look(cx).icon.as_deref(), Some(icon));
    assert_eq!(app_mark(cx, other).as_deref(), Some("MALAKT MAHOZ"));
    cx.update(|cx| {
        let image = malakt_mahoz::profile_icon::image(cx, 64).expect("変えたアイコン");
        assert_eq!(image.dimensions(), (64, 64));
        assert_eq!(image.get_pixel(32, 2).0, [0x3e, 0x63, 0xdd, 255]);
    });

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("q7xk2mvp.png");
    image::RgbaImage::from_pixel(300, 300, image::Rgba([10, 200, 30, 255]))
        .save(&path)
        .unwrap();
    ui(cx, window, |_, cx| {
        view.update(cx, |v, cx| v.add_app_icon_file(&path, cx))
    });
    let picture = app_look(cx).icon.expect("追加した画像");
    assert!(malakt_core::icon::is_custom(&picture));
    assert_eq!(app_look(cx).color, None);
    ui(cx, window, |window, _| {
        assert!(window.try_find(("app-icon-image", 0usize)).is_some())
    });
    let png = store(cx, |s| s.custom_icon(&picture).unwrap()).unwrap();
    let decoded = image::load_from_memory(&png).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (256, 256));

    ui(cx, window, |window, cx| {
        window.click("app-icon-standard", cx)
    });
    assert_eq!(app_look(cx), AppLook::default());
    cx.update(|cx| assert!(malakt_mahoz::profile_icon::image(cx, 64).is_none()));

    ui(cx, window, |window, cx| {
        window.click(("app-icon", 1usize), cx)
    });
    ui(cx, window, |window, cx| {
        window.click(("app-icon-color", 1usize), cx)
    });
    ui(cx, window, |window, cx| window.press("escape", cx));
    ui(cx, window, |window, cx| window.click("app-icon-reset", cx));
    assert_eq!(app_look(cx), AppLook::default());
    assert_eq!(store(cx, |s| AppLook::read(s).unwrap()), AppLook::default());
}

#[gpui_kit::test]
fn opening_the_app_settings_keeps_what_others_wrote(cx: &mut TestAppContext) {
    use malakt_mahoz::app_look;
    start(cx);
    let (window, view) = open(cx, wide());
    cx.update(|cx| {
        app_look::set_name(Some("x2mnc7bt"), cx).unwrap();
        app_look::set_icon(Some("rocket"), Some("teal"), cx).unwrap();
    });
    let before = app_look(cx);
    open_settings_at(
        cx,
        window,
        &view,
        malakt_mahoz::state::CustomizeSection::App,
    );
    let input = cx.update(|cx| view.read(cx).inputs.app_name.clone());
    assert_eq!(
        cx.update(|cx| input.read(cx).value().to_string()),
        "x2mnc7bt"
    );
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.save_app_name(window, cx))
    });
    ui(cx, window, |window, cx| window.press("escape", cx));
    assert_eq!(app_look(cx), before);

    open_settings_at(
        cx,
        window,
        &view,
        malakt_mahoz::state::CustomizeSection::App,
    );
    cx.update(|cx| app_look::set_name(Some("m4pq9zct"), cx).unwrap());
    cx.run_until_parked();
    assert_eq!(
        cx.update(|cx| input.read(cx).value().to_string()),
        "m4pq9zct"
    );
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.save_app_name(window, cx))
    });
    assert_eq!(app_look(cx).name.as_deref(), Some("m4pq9zct"));

    let (again, _) = open(cx, wide());
    assert_eq!(app_mark(cx, again).as_deref(), Some("m4pq9zct"));
}

#[gpui_kit::test]
fn a_hidden_app_name_leaves_the_window_titles(cx: &mut TestAppContext) {
    use malakt_mahoz::app_look;
    start(cx);
    let (main, view) = cx.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    let bots = cx
        .update(|cx| malakt_mahoz::open_ai_window(malakt_mahoz::PaneMode::ChatWindow, cx).unwrap());
    cx.run_until_parked();
    let title = |cx: &mut TestAppContext, window: AnyWindowHandle| {
        gpui_kit::VisualTestContext::from_window(window, cx).window_title()
    };
    cx.update(|cx| {
        assert_eq!(app_look::main_title(cx), "Malakt Mahoz");
        assert_eq!(app_look::window_title("bots", cx), "bots - Malakt Mahoz");
    });

    open_settings_at(cx, main, &view, malakt_mahoz::state::CustomizeSection::App);
    ui(cx, main, |window, cx| {
        window.click(("app-name-shown", 1usize), cx)
    });
    cx.run_until_parked();
    assert_eq!(title(cx, main).as_deref(), Some(app_look::HIDDEN_TITLE));
    assert_eq!(title(cx, bots).as_deref(), Some("bots"));

    cx.update(|cx| {
        app_look::set_hidden(false, cx).unwrap();
        app_look::set_name(Some("q7xk2mvp"), cx).unwrap();
    });
    cx.run_until_parked();
    assert_eq!(title(cx, main).as_deref(), Some("q7xk2mvp"));
    assert_eq!(title(cx, bots).as_deref(), Some("bots - q7xk2mvp"));
}

#[gpui_kit::test]
fn the_app_look_follows_another_process(a: &mut TestAppContext, b: &mut TestAppContext) {
    use malakt_mahoz::app_look;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    start_pair(a, b, &path);
    let (_main, _) = open(a, wide());
    let (window, _) = open(b, wide());
    pump(a, b);
    a.update(|cx| {
        app_look::set_name(Some("q7xk2mvp"), cx).unwrap();
        app_look::set_icon(Some("rocket"), Some("green"), cx).unwrap();
    });
    pump(a, b);
    assert_eq!(app_look(b).name.as_deref(), Some("q7xk2mvp"));
    assert_eq!(app_look(b).icon.as_deref(), Some("rocket"));
    assert_eq!(app_mark(b, window).as_deref(), Some("q7xk2mvp"));
    b.update(|cx| app_look::set_hidden(true, cx).unwrap());
    pump(a, b);
    assert!(app_look(a).hidden);
    assert_eq!(app_mark(b, window).as_deref(), Some("q7xk2mvp"));
}

fn link_tip_after_hovering(cx: &mut TestAppContext, here: &TaskHere, link: &str) -> Option<String> {
    let scope: gpui_kit::ElementId = match here.pane {
        Some(pane) => ("pane", pane as usize).into(),
        None => "main-view".into(),
    };
    let link = link.to_owned();
    ui(cx, here.window, move |window, cx| {
        let text = gpui_kit::base::test_support::texts(window)
            .into_iter()
            .find(|t| t.visible() && t.text() == link && t.path().contains(&scope))
            .expect("リンクの文字");
        let at = gpui_kit::point(text.bounds().left() + px(6.), text.bounds().center().y);
        window.pointer_move(at, None, cx);
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    let mut tip = None;
    ui(cx, here.window, |window, _| {
        tip = gpui_kit::base::test_support::texts(window)
            .into_iter()
            .find(|t| t.visible() && t.path().contains(&"link-tip".into()))
            .map(|t| t.text().to_owned());
    });
    tip
}

fn shows_the_url_over_links_of_the_description_and_comments_here(
    cx: &mut TestAppContext,
    spot: TaskSpot,
) {
    let here = task_place(cx, spot);
    let mut on = here.cx(cx);
    let cx = &mut on;
    let task = cx.update(|cx| {
        here.view.update(cx, |v, cx| {
            v.write(cx, |s| {
                let task = s.create_task(
                    None,
                    &malakt_core::TaskDraft {
                        title: "じめした所でニャーニ".into(),
                        description: "[吾輩は猫](https://q7xk2mvp.example/%E5%90%BE%E8%BC%A9)"
                            .into(),
                        ..Default::default()
                    },
                )?;
                s.add_comment(
                    &task.id,
                    None,
                    "[名前](https://zr4w.example/h8tn3c?q=%E7%8C%AB)",
                )?;
                Ok(task)
            })
            .unwrap()
        })
    });
    open_detail_here(cx, &here, &task.id);

    scroll_detail_to(cx, &here, "detail-description");
    assert_eq!(
        link_tip_after_hovering(cx, &here, "吾輩は猫").as_deref(),
        Some("https://q7xk2mvp.example/吾輩"),
        "{spot:?}"
    );

    scroll_detail_to(cx, &here, ("comment", 0usize));
    assert_eq!(
        link_tip_after_hovering(cx, &here, "名前").as_deref(),
        Some("https://zr4w.example/h8tn3c?q=猫"),
        "{spot:?}"
    );

    let mut gone = None;
    ui(cx, here.window, |window, cx| {
        window.pointer_move(gpui_kit::point(px(1.), px(1.)), None, cx);
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    ui(cx, here.window, |window, _| {
        gone = Some(window.try_find("link-tip").is_none());
    });
    assert_eq!(gone, Some(true), "{spot:?}");
}
every_task_place!(
    every_task_place_shows_the_url_over_links_of_the_description_and_comments,
    shows_the_url_over_links_of_the_description_and_comments_here
);

fn fits_long_comments_with_links_to_the_lane_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let here = task_place(cx, spot);
    let mut on = here.cx(cx);
    let cx = &mut on;
    let body = (0..6)
        .map(|n| format!("吾輩は猫である。名前はまだ無い。q7xk{n}（https://q7xk2mvp.example/zcqb7stw/b8w3nz5r?k3vn8rtc=y9fz3wqd&q7xk2mvp=zcqb7stw{n}）どこで生れたかとんと見当がつかぬ。何でも薄暗いじめじめした所で\n\n- zcqb{n}: https://q7xk2mvp.example/zcqb7stw/b8w3nz5r/k3vn8rtc?y9fz3wqd={n} 吾輩はここで始めて"))
        .collect::<Vec<_>>()
        .join("\n\n");
    let task = cx.update(|cx| {
        here.view.update(cx, |v, cx| {
            v.write(cx, |s| {
                let me = s.create_person("q7xk2mvp", true)?.id;
                let other = s.create_person("zcqb7stw", false)?.id;
                let task = s.create_task(
                    None,
                    &malakt_core::TaskDraft {
                        title: "吾輩は猫である".into(),
                        ..Default::default()
                    },
                )?;
                s.add_comment(&task.id, Some(&other), &body)?;
                s.add_comment(&task.id, Some(&me), &body)?;
                Ok(task)
            })
            .unwrap()
        })
    });
    open_detail_here(cx, &here, &task.id);
    reveal_composer_here(cx, &here);
    for width in [None, Some(malakt_mahoz::state::PANEL_MIN)] {
        if let Some(width) = width {
            cx.update(|cx| here.view.update(cx, |v, cx| v.set_panel_width(width, cx)));
            gpui_kit::VisualTestContext::from_window(here.window, cx)
                .simulate_resize(win(1100., 900.));
            cx.run_until_parked();
        }
        let pane = here.pane;
        cx.update_window(here.window, move |_, window, _| {
            let painted: Vec<_> = gpui_kit::base::test_support::texts(window)
                .into_iter()
                .filter(|t| t.text().contains("q7xk2mvp.example"))
                .map(|t| t.bounds())
                .collect();
            let within = match pane {
                Some(pane) => window.within(("pane", pane as usize)),
                None => window.within("main-view"),
            };
            for ix in [0usize, 1] {
                let lane = within.find(("comment-lane", ix)).bounds();
                let bubble = within.find(("comment-bubble", ix)).bounds();
                let text = within.find(("comment-text", ix)).bounds();
                assert!(
                    bubble.left() + px(1.) >= lane.left()
                        && bubble.right() <= lane.right() + px(1.),
                    "{spot:?} {width:?} {ix} {lane:?} {bubble:?}"
                );
                assert!(
                    bubble.bottom() - text.bottom() < px(24.),
                    "{spot:?} {width:?} {ix} {bubble:?} {text:?}"
                );
                let lines: Vec<_> = painted
                    .iter()
                    .filter(|line| bubble.contains(&line.origin))
                    .collect();
                assert!(
                    lines.len() >= 12 && lines.iter().all(|line| line.right() <= bubble.right()),
                    "{spot:?} {width:?} {ix} {bubble:?} {lines:?}"
                );
            }
        })
        .unwrap();
    }
}
every_task_place!(
    every_task_place_fits_long_comments_with_links_to_the_lane,
    fits_long_comments_with_links_to_the_lane_here
);

fn fits_long_links_in_every_markdown_box_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let here = task_place(cx, spot);
    let mut on = here.cx(cx);
    let cx = &mut on;
    let body = (0..4)
        .map(|n| format!("吾輩は猫である。名前はまだ無い。q7xk{n}（https://q7xk2mvp.example/zcqb7stw/b8w3nz5r?k3vn8rtc=y9fz3wqd&q7xk2mvp=zcqb7stw{n}）どこで生れたかとんと見当がつかぬ。\n\n- zcqb{n}: https://q7xk2mvp.example/zcqb7stw/b8w3nz5r/k3vn8rtc?y9fz3wqd={n} 吾輩はここで始めて"))
        .collect::<Vec<_>>()
        .join("\n\n");
    let task = cx.update(|cx| {
        here.view.update(cx, |v, cx| {
            v.write(cx, |s| {
                let task = s.create_task(
                    None,
                    &malakt_core::TaskDraft {
                        title: "吾輩は猫である".into(),
                        description: body.clone(),
                        ..Default::default()
                    },
                )?;
                let pinned = s.add_comment(&task.id, None, &body)?;
                s.set_comment_pinned(&pinned.id, true)?;
                Ok((task, pinned))
            })
            .unwrap()
        })
    });
    let (task, pinned) = task;
    open_detail_here(cx, &here, &task.id);
    for width in [None, Some(malakt_mahoz::state::PANEL_MIN)] {
        if let Some(width) = width {
            cx.update(|cx| here.view.update(cx, |v, cx| v.set_panel_width(width, cx)));
            gpui_kit::VisualTestContext::from_window(here.window, cx)
                .simulate_resize(win(1100., 900.));
            cx.run_until_parked();
        }
        for id in ["detail-pinned", "detail-description"] {
            let pane = here.pane;
            cx.update_window(here.window, move |_, window, _| {
                let within = match pane {
                    Some(pane) => window.within(("pane", pane as usize)),
                    None => window.within("main-view"),
                };
                let outer = within.find(id).bounds();
                let painted: Vec<_> = gpui_kit::base::test_support::texts(window)
                    .into_iter()
                    .filter(|t| t.text().contains("q7xk2mvp.example"))
                    .map(|t| t.bounds())
                    .filter(|b| outer.contains(&b.origin))
                    .collect();
                assert!(
                    painted.len() >= 4 && painted.iter().all(|b| b.right() <= outer.right()),
                    "{spot:?} {width:?} {id} {outer:?} {painted:?}"
                );
            })
            .unwrap();
        }
    }
    let view = here.view.clone();
    let id = pinned.id.clone();
    ui(cx, here.window, move |window, cx| {
        view.update(cx, |v, cx| v.open_comment(&id, window, cx))
    });
    ui(cx, here.window, |_, _| {});
    click_task_here(cx, &here, ("edit-comment", 0usize));
    click_task_here(cx, &here, "edit-preview");
    let pane = here.pane;
    cx.update_window(here.window, move |_, window, _| {
        let within = match pane {
            Some(pane) => window.within(("pane", pane as usize)),
            None => window.within("main-view"),
        };
        let outer = within.find("edit-preview-body").bounds();
        let painted: Vec<_> = gpui_kit::base::test_support::texts(window)
            .into_iter()
            .filter(|t| t.text().contains("q7xk2mvp.example"))
            .map(|t| t.bounds())
            .filter(|b| outer.contains(&b.origin))
            .collect();
        assert!(
            painted.len() >= 4 && painted.iter().all(|b| b.right() <= outer.right()),
            "{spot:?} {outer:?} {painted:?}"
        );
    })
    .unwrap();
}
every_task_place!(
    every_task_place_fits_long_links_in_every_markdown_box,
    fits_long_links_in_every_markdown_box_here
);

fn tab_look(window: &gpui_kit::Window, tab: Bounds<Pixels>, cx: &gpui_kit::App) -> (bool, bool) {
    use gpui_kit::component::ActiveTheme;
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
    let (mut fill, mut mark) = (false, false);
    for quad in window.painted_quads() {
        let q = quad.bounds;
        let b = Bounds::new(
            gpui_kit::point(px(q.origin.x.0 / scale), px(q.origin.y.0 / scale)),
            size(px(q.size.width.0 / scale), px(q.size.height.0 / scale)),
        );
        if close(quad.background, theme.accent)
            && near(b.left(), tab.left())
            && near(b.right(), tab.right())
            && near(b.top(), tab.top())
            && near(b.bottom(), tab.bottom())
        {
            fill = true;
        }
        if close(quad.background, theme.primary)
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

fn tab_look_here(
    cx: &mut TestAppContext,
    here: &TaskHere,
    id: impl Into<gpui_kit::ElementId>,
) -> (bool, bool) {
    let id = id.into();
    let mut look = (false, false);
    ui(cx, here.window, |window, cx| {
        let tab = match here.pane {
            Some(pane) => window
                .within(("pane", pane as usize))
                .find(id.clone())
                .bounds(),
            None => window.within("main-view").find(id.clone()).bounds(),
        };
        look = tab_look(window, tab, cx);
    });
    look
}

fn the_open_tabs_stand_out_here(cx: &mut TestAppContext, spot: TaskSpot) {
    use malakt_mahoz::theme::{self, Choice};
    let here = task_place_sized(cx, spot, size(px(1600.), px(2400.)));
    let mut on = here.cx(cx);
    let cx = &mut on;
    click_task_here(cx, &here, "quick-add");
    ui(cx, here.window, |window, cx| {
        window.input("吾輩は猫である", cx);
        window.press("enter", cx);
    });
    for choice in [Choice::Light, Choice::Dark] {
        ui(cx, here.window, |window, cx| {
            theme::set(choice, window, cx).unwrap()
        });
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
        assert_eq!(
            tab_look_here(cx, &here, "tab-open"),
            (true, true),
            "{spot:?} {choice:?}"
        );
        for other in ["tab-closed", "tab-others"] {
            assert_eq!(
                tab_look_here(cx, &here, other),
                (false, false),
                "{spot:?} {choice:?}"
            );
        }
    }
    click_task_here(cx, &here, "tab-closed");
    assert_eq!(
        tab_look_here(cx, &here, "tab-closed"),
        (true, true),
        "{spot:?}"
    );
    assert_eq!(
        tab_look_here(cx, &here, "tab-open"),
        (false, false),
        "{spot:?}"
    );
    click_task_here(cx, &here, "tab-open");
    click_task_here(cx, &here, ("title", 0usize));
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(
        tab_look_here(cx, &here, "comment-write"),
        (true, true),
        "{spot:?}"
    );
    assert_eq!(
        tab_look_here(cx, &here, "comment-preview"),
        (false, false),
        "{spot:?}"
    );
    click_task_here(cx, &here, "comment-preview");
    assert_eq!(
        tab_look_here(cx, &here, "comment-preview"),
        (true, true),
        "{spot:?}"
    );
    assert_eq!(
        tab_look_here(cx, &here, "comment-write"),
        (false, false),
        "{spot:?}"
    );
}
every_task_place!(
    every_task_place_marks_the_open_tabs,
    the_open_tabs_stand_out_here
);

#[gpui_kit::test]
fn the_shown_pane_tab_stands_out(cx: &mut TestAppContext) {
    use malakt_core::panes::{Action, Dir};
    use malakt_mahoz::theme::{self, Choice};
    start(cx);
    let (window, view) = open(cx, win(1600., 1000.));
    for action in [Action::Split(Dir::Right), Action::Tab] {
        cx.update(|cx| {
            window
                .update(cx, |_, window, cx| {
                    view.update(cx, |v, cx| v.pane_action(action, window, cx))
                })
                .unwrap()
        });
        ui(cx, window, |_, _| {});
        if cx.update(|cx| view.read(cx).pane_pick.is_some()) {
            cx.simulate_keystrokes(window, "escape");
            ui(cx, window, |_, _| {});
        }
    }
    assert_eq!(cx.update(|cx| view.read(cx).layout.tabs(1)), [1, 2]);
    let look = |cx: &mut TestAppContext, tab: usize| {
        let mut look = (false, false);
        ui(cx, window, |window, cx| {
            let bounds = window.find(("pane-tab", tab)).bounds();
            look = tab_look(window, bounds, cx);
        });
        look
    };
    for choice in [Choice::Light, Choice::Dark] {
        ui(cx, window, |window, cx| {
            theme::set(choice, window, cx).unwrap()
        });
        assert_eq!(look(cx, 2), (true, true), "{choice:?}");
        assert_eq!(look(cx, 1), (false, false), "{choice:?}");
        assert_eq!(look(cx, 0), (false, false), "{choice:?}");
    }
    ui(cx, window, |window, cx| {
        window.click(("pane-tab", 1usize), cx)
    });
    assert_eq!(look(cx, 1), (true, true));
    assert_eq!(look(cx, 2), (false, false));
}
