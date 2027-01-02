mod common;
use common::*;
use malakt_core::act::Act;

use gpui_kit::component::input::InputState;
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{
    px, size, AnyWindowHandle, AppContext, Bounds, Entity, Modifiers, MouseButton, Pixels, Point,
    Size, TestAppContext, WindowOptions,
};
use malakt_core::view::Tab;
use malakt_core::{lock, DueRule, Role, Roles, Scope, Status, Store, TaskFilter};
use malakt_mahoz::page_tone::{self, Tone};
use malakt_mahoz::passkey::{Failure, Passkey};
use malakt_mahoz::{db, CommentMode, MainView, Modal, Nav};

fn start(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    store.set_due_alert_hour(0).unwrap();
    cx.update(|cx| malakt_mahoz::init(store, cx));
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

fn let_bots_answer(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    cx.update(|cx| wait_for_rooms(cx));
}

fn enable_lock(cx: &mut TestAppContext) {
    cx.update(|cx| db::shared(cx).update(cx, |db, _| lock::enable(&mut db.store).unwrap()));
}

fn wide() -> Size<Pixels> {
    win(1280., 800.)
}

fn unseen(window: &gpui_kit::Window, id: impl Into<gpui_kit::ElementId>) -> bool {
    window.try_find(id).is_none_or(|found| !found.visible())
}

fn quick_add(cx: &mut TestAppContext, window: AnyWindowHandle, title: &str) {
    ui(cx, window, |window, cx| {
        tap(window, "nav-all", cx);
        tap(window, "quick-add", cx);
        type_text(window, title, cx);
        strike(window, "enter", cx);
    });
}

fn all_tasks(cx: &mut TestAppContext) -> Vec<malakt_core::Task> {
    store(cx, |s| s.tasks(Scope::All, &TaskFilter::default()).unwrap())
}

#[gpui_kit::test]
fn works_right_after_first_launch(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());

    quick_add(cx, window, "たそうだこ");
    let tasks = all_tasks(cx);
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].title, "たそうだこ");
    assert_eq!(tasks[0].workspace_id, None);
    ui(cx, window, |window, cx| {
        assert_eq!(window.find("quick-add").value(), Some(""));
        type_text(window, "から別段", cx);
        tap(window, "quick-add-submit", cx);
    });
    assert_eq!(all_tasks(cx).len(), 2);

    click(cx, window, "nav-unfiled");
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.nav, Nav::Unfiled);
        assert_eq!(view.visible.len(), 2);
        assert_eq!((view.counts.open, view.counts.closed), (2, 0));
    });
    click(cx, window, ("title", 0usize));
    let opened = cx
        .update(|cx| view.read(cx).panel.clone())
        .expect("詳細が開く");

    click(cx, window, "to-completed");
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

    click(cx, window, "tab-closed");
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.query.tab, Tab::Closed);
        assert_eq!(view.visible.len(), 1);
    });
}

#[gpui_kit::test]
fn the_tutorial_is_offered_beside_a_usable_window_and_guides_one_thing_at_a_time(
    cx: &mut TestAppContext,
) {
    use malakt_mahoz::theme::{self, Choice};
    start(cx);
    let (window, view) = open(cx, wide());
    cx.update(|cx| view.update(cx, |view, cx| view.offer_tutorial(cx)));
    click(cx, window, "nav-all");
    assert!(has(cx, window, "tutorial-welcome"));
    for choice in [Choice::Light, Choice::Dark] {
        ui(cx, window, |window, cx| {
            theme::set(choice, window, cx).unwrap()
        });
        round_corners_show_what_is_around(cx, window, &format!("tutorial-welcome {choice:?}"));
    }
    click(cx, window, "tutorial-start");
    assert!(!has(cx, window, "tutorial-welcome"));
    assert!(has(cx, window, "tutorial-add"));
    let task = malakt_core::TaskDraft::titled("q7xk2mvp");
    let task = write_in(cx, &view, |s| s.create_task(None, &task)).unwrap();
    assert!(!has(cx, window, "tutorial-add"));
    assert!(has(cx, window, "tutorial-complete"));
    click(cx, window, "tutorial-hint-close");
    assert!(!has(cx, window, "tutorial-complete"));
    click(cx, window, "open-tutorial");
    assert!(has(cx, window, "tutorial-complete"));
    write_in(cx, &view, |s| {
        s.set_status_as(&task.id, Status::Completed, None)
    });
    assert!(!has(cx, window, "tutorial-complete"));
    cx.update(|cx| view.update(cx, |view, cx| view.offer_tutorial(cx)));
    assert!(!has(cx, window, "tutorial-welcome"));
}

#[gpui_kit::test]
fn the_tutorial_hints_keep_their_content_inside_the_round_corners(cx: &mut TestAppContext) {
    use malakt_mahoz::theme::{self, Choice};
    start(cx);
    let (window, view) = open(cx, wide());
    cx.update(|cx| view.update(cx, |view, cx| view.offer_tutorial(cx)));
    click(cx, window, "nav-all");
    click(cx, window, "tutorial-start");
    assert!(has(cx, window, "tutorial-add"));
    for choice in [Choice::Light, Choice::Dark] {
        ui(cx, window, |window, cx| {
            theme::set(choice, window, cx).unwrap()
        });
        round_corners_show_what_is_around(cx, window, &format!("tutorial-add {choice:?}"));
    }
    let task = malakt_core::TaskDraft::titled("q7xk2mvp");
    write_in(cx, &view, |s| s.create_task(None, &task)).unwrap();
    assert!(has(cx, window, "tutorial-complete"));
    for choice in [Choice::Light, Choice::Dark] {
        ui(cx, window, |window, cx| {
            theme::set(choice, window, cx).unwrap()
        });
        round_corners_show_what_is_around(cx, window, &format!("tutorial-complete {choice:?}"));
    }
}

#[gpui_kit::test]
fn the_tutorial_offer_is_closed_for_good(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        view.read(cx).focus.clone().focus(window, cx)
    });
    for way in ["tutorial-card-x", "tutorial-dismiss", "escape"] {
        write_in(cx, &view, |s| {
            s.set_setting(malakt_core::tutorial::SETTING, None)
        });
        cx.update(|cx| view.update(cx, |view, cx| view.offer_tutorial(cx)));
        assert!(has(cx, window, "tutorial-welcome"), "{way}");
        if way == "escape" {
            press(cx, window, way);
        } else {
            click(cx, window, way);
        }
        assert!(!has(cx, window, "tutorial-welcome"), "{way}");
        cx.update(|cx| view.update(cx, |view, cx| view.offer_tutorial(cx)));
        assert!(!has(cx, window, "tutorial-welcome"), "{way}");
    }
}

#[gpui_kit::test]
fn the_tutorial_points_at_the_bot_composer_once_bots_are_open(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    cx.update(|cx| view.update(cx, |view, cx| view.offer_tutorial(cx)));
    click(cx, window, "tutorial-start");
    toggle_bots(cx, window);
    assert!(has(cx, window, "tutorial-choose") || has(cx, window, "tutorial-send"));
    assert!(!has(cx, window, "tutorial-add"));
    click(cx, window, "tutorial-hint-close");
    assert!(!has(cx, window, "tutorial-choose") && !has(cx, window, "tutorial-send"));
}

#[gpui_kit::test]
fn the_first_look_applies_a_theme_at_once_and_keeps_it(cx: &mut TestAppContext) {
    use malakt_mahoz::theme::{self, Choice, Preset};
    start(cx);
    let (window, view) = open(cx, wide());
    cx.update(|cx| view.update(cx, |view, cx| view.offer_first_look(cx)));
    ui(cx, window, |window, _| {
        for ix in 0..Preset::recommended().len() {
            assert!(window.try_find(("preset", ix)).is_some(), "{ix}");
        }
        assert!(window.try_find("preset-save").is_none());
    });
    let midnight = Preset::recommended()
        .iter()
        .position(|preset| preset.name == "ミッドナイト")
        .unwrap();
    click(cx, window, ("preset", midnight));
    cx.update(|cx| {
        assert_eq!(theme::choice(cx), Choice::Dark);
        assert_eq!(view.read(cx).modal, Modal::FirstLook);
    });
    click(cx, window, "first-look-done");
    cx.update(|cx| {
        assert_eq!(view.read(cx).modal, Modal::None);
        assert!(Preset::recommended()[midnight].same_look(&theme::current("", cx)));
    });
}

#[gpui_kit::test]
fn the_first_look_keeps_its_content_inside_the_round_corners(cx: &mut TestAppContext) {
    use malakt_mahoz::theme::{self, Choice};
    start(cx);
    let (window, view) = open(cx, wide());
    cx.update(|cx| view.update(cx, |view, cx| view.offer_first_look(cx)));
    for choice in [Choice::Light, Choice::Dark] {
        ui(cx, window, |window, cx| {
            theme::set(choice, window, cx).unwrap()
        });
        round_corners_show_what_is_around(cx, window, &format!("{choice:?}"));
    }
}

#[gpui_kit::test]
fn tasks_only_others_hold_go_to_the_others_tab(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    let phj6yuzl = write_in(cx, &view, |s| {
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
    .unwrap();
    quick_add(cx, window, "の書生とい");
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

    click(cx, window, "tab-others");
    cx.update(|cx| assert_eq!(view.read(cx).query.tab, Tab::Others));
    assert_eq!(titles(cx), ["て煮て食うとい"]);

    click(cx, window, ("title", 0usize));
    click(cx, window, "p-assignees");
    click(cx, window, ("p-as", 0usize));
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

    quick_add(cx, window, "たしかもあ");
    let unfiled = all_tasks(cx).remove(0);

    click(cx, window, "add-workspace");
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.modal, Modal::None);
        assert!(view.workspace_naming.as_ref().is_some_and(|n| n.created));
    });
    let parent = store(cx, |s| s.workspaces().unwrap()).remove(0);
    assert_eq!(parent.name, malakt_mahoz::state::NEW_WORKSPACE_NAME);
    ui(cx, window, |window, cx| {
        assert!(window.find("workspace-name-input").visible());
        type_text(window, "族であったそ", cx);
        strike(window, "enter", cx);
    });
    let parent = store(cx, |s| s.workspaces().unwrap()).remove(0);
    assert_eq!(parent.name, "族であったそ");
    cx.update(|cx| assert_eq!(view.read(cx).workspace_naming, None));
    cx.update(|cx| assert_eq!(view.read(cx).nav, Nav::Workspace(parent.id.clone())));

    click(cx, window, ("ws-more", 0usize));
    for key in ["down", "down", "down", "enter"] {
        press(cx, window, key);
    }
    input(cx, window, "会場");
    click(cx, window, "quick-add");
    cx.update(|cx| assert_eq!(view.read(cx).workspace_naming, None));
    let all = store(cx, |s| s.workspaces().unwrap());
    let child = all
        .iter()
        .find(|w| w.name == "会場")
        .expect("も思わなか")
        .clone();
    assert_eq!(child.parent_id.as_deref(), Some(parent.id.as_str()));

    click_input_press(cx, window, "quick-add", "た所でニャ", "enter");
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
    click(cx, window, ("folder-toggle", 0usize));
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

    click(cx, window, "add-workspace");
    press(cx, window, "enter");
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
    press_keys(cx, window, &["backspace", "enter"]);
    assert_eq!(
        store(cx, |s| s.workspace(&added).unwrap()).name,
        malakt_mahoz::state::NEW_WORKSPACE_NAME
    );
    rename(cx);
    input(cx, window, "かったただ");
    press(cx, window, "escape");
    cx.update(|cx| assert_eq!(view.read(cx).workspace_naming, None));
    assert_eq!(
        store(cx, |s| s.workspace(&added).unwrap()).name,
        malakt_mahoz::state::NEW_WORKSPACE_NAME
    );
    rename(cx);
    input_and_press(cx, window, "は猫であ", "enter");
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

    click_input_press(cx, first, "quick-add", "あるしかしその当", "enter");
    ui(cx, second, |_, _| {});
    cx.update(|cx| {
        assert_eq!(first_view.read(cx).visible.len(), 1);
        assert_eq!(second_view.read(cx).visible.len(), 1);
        assert_eq!(second_view.read(cx).tasks[0].title, "あるしかしその当");
    });

    let id = all_tasks(cx).remove(0).id;
    click(cx, second, ("title", 0usize));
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
    click(cx, first, "unlock");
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
    click(cx, first, "unlock");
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
        let draft = |title: &str| malakt_core::TaskDraft::titled(title);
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
    let greeting = |cx: &mut TestAppContext| cx.update(|cx| db::greeting(cx));
    let at_start = greeting(a);
    assert_eq!(greeting(b), at_start);
    a.update(db::unlock);
    pump(a, b);
    assert!(unlocked(b), "親で解除しても、子が開かない");
    assert_eq!(greeting(a), at_start);
    b.update(db::lock_now);
    pump(a, b);
    let next = greeting(a);
    assert_ne!(next, at_start);
    assert_eq!(greeting(b), next);
    a.update(db::lock_now);
    b.update(db::lock_now);
    pump(a, b);
    assert_eq!((greeting(a), greeting(b)), (next, next));
    assert!(
        !unlocked(a) && !unlocked(b),
        "子でロックしても、親がロックしない"
    );
    passkey(b, Ok(()));
    ui(b, window, |window, cx| tap(window, "unlock", cx));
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
    ui(b, bots, |window, cx| tap(window, "unlock", cx));
    pump(a, b);
    assert_eq!(*asked_there.lock().unwrap(), ["ロックを解除"]);
    assert!(asked_here.lock().unwrap().is_empty());
    assert!(unlocked(a) && unlocked(b));
    shows_unlock(a, b, false);

    a.update(db::lock_now);
    pump(a, b);
    shows_unlock(a, b, true);
    ui(a, second, |window, cx| tap(window, "unlock", cx));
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

#[gpui_kit::test]
fn only_showing_a_tab_is_asked_of_a_window_in_another_process(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    use malakt_mahoz::ai_tools;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    start_pair(a, b, &path);
    a.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    pump(a, b);
    b.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    pump(a, b);
    let asked = |a: &mut TestAppContext, name: &str, action: &str| {
        let args = serde_json::json!({ "action": action });
        a.update(|cx| ai_tools::run_view_tool_elsewhere(name, &args, None, cx))
            .is_some()
    };
    assert!(!asked(a, "browser", "open"));
    assert!(!asked(a, "browser", "list"));
    assert!(!asked(a, malakt_mahoz::term::groups::TOOL, "group"));
    assert!(asked(a, "browser", "show"));
}

#[gpui_kit::test]
fn undo_and_redo_stay_in_this_process_when_another_window_was_used_last(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    use malakt_mahoz::ai_tools;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    start_pair(a, b, &path);
    a.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    pump(a, b);
    b.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    pump(a, b);
    let asked = |a: &mut TestAppContext, name: &str| {
        let args = serde_json::json!({});
        a.update(|cx| ai_tools::run_view_tool_elsewhere(name, &args, None, cx))
            .is_some()
    };
    assert!(!asked(a, "undo"));
    assert!(!asked(a, "redo"));
    assert!(asked(a, "get_screen"));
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
    let pending = |cx: &mut TestAppContext| store(cx, |s| s.undelivered_notices().unwrap().len());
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
        for label in [
            "ロックする",
            "新しいウィンドウ",
            "設定",
            "全画面",
            "ウィンドウを閉じる",
            "終了",
        ] {
            assert!(window.try_find_by_label(label).is_some(), "{label} がない");
        }
    });
    pick(cx, window, "ロックする");
    cx.update(|cx| {
        let view = view.read(cx);
        assert!(view.unlocked(cx));
        assert_eq!(
            view.modal,
            Modal::Section(malakt_mahoz::state::CustomizeSection::Lock)
        );
    });
    press(cx, window, "escape");

    enable_lock(cx);
    right_click_header(cx);
    pick(cx, window, "ロックする");
    cx.update(|cx| assert!(!view.read(cx).unlocked(cx)));

    right_click_header(cx);
    ui(cx, window, |window, _| {
        assert!(window.try_find_by_label("終了").is_some());
        assert!(window.try_find_by_label("ウィンドウを閉じる").is_none());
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
    press(cx, window, "escape");

    ui(cx, window, |window, cx| tap(window, "window-on-top", cx));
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
    press(cx, window, "ctrl-l");
    cx.update(|cx| assert!(view.read(cx).unlocked(cx)));
    press(cx, window, "secondary-shift-l");
    cx.update(|cx| assert!(!view.read(cx).unlocked(cx)));
}

#[gpui_kit::test]
fn lock_key_without_lock_opens_the_setting(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    press(cx, window, "secondary-shift-l");
    cx.update(|cx| {
        let view = view.read(cx);
        assert!(view.unlocked(cx));
        assert_eq!(
            view.modal,
            Modal::Section(malakt_mahoz::state::CustomizeSection::Lock)
        );
    });
}

#[gpui_kit::test]
fn export_then_import(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("書き出し.zip");
    start(cx);
    let (window, view) = open(cx, wide());
    quick_add(cx, window, "この書生という");
    cx.update(|cx| view.update(cx, |v, cx| v.export_to(&path, cx)));
    assert!(path.exists());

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
            let draft = |title: &str| malakt_core::TaskDraft::titled(title);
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
            tap(window, ("home", filed), cx);
        });
        cx.update(|cx| assert_eq!(view.read(cx).nav, Nav::Workspace(child.clone())));
        assert!(!found(cx, window, ("home", 0usize)));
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

    click(cx, window, "filters-toggle");
    assert!(visible(cx, window, "f-category"));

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
fn every_screen_renders_in_a_narrow_window(cx: &mut TestAppContext) {
    every_screen_renders(cx, win(380., 520.));
}

#[gpui_kit::test]
fn every_screen_renders_in_a_middle_window(cx: &mut TestAppContext) {
    every_screen_renders(cx, win(900., 600.));
}

#[gpui_kit::test]
fn every_screen_renders_in_a_wide_window(cx: &mut TestAppContext) {
    every_screen_renders(cx, win(1600., 1000.));
}

fn every_screen_renders(cx: &mut TestAppContext, window_size: Size<Pixels>) {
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

#[gpui_kit::test]
fn narrow_window_menu_opens_and_closes(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, win(520., 800.));

    assert!(!cx.update(|cx| view.read(cx).sidebar_open));
    click(cx, window, "toggle-sidebar");
    click(cx, window, "nav-all");
    click_input_press(cx, window, "quick-add", "たそうだこ", "enter");
    assert_eq!(all_tasks(cx).len(), 1);

    click(cx, window, "toggle-sidebar");
    assert!(cx.update(|cx| view.read(cx).sidebar_open));

    click(cx, window, "toggle-sidebar");
    assert!(!cx.update(|cx| view.read(cx).sidebar_open));

    click(cx, window, "toggle-sidebar");
    click(cx, window, "nav-all");
    cx.update(|cx| {
        let view = view.read(cx);
        assert!(!view.sidebar_open);
        assert_eq!(view.nav, Nav::All);
    });
    click(cx, window, ("title", 0usize));
    assert!(cx.update(|cx| view.read(cx).panel.is_some()));
}

#[gpui_kit::test]
fn assignee_roles_and_per_person_completion(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    let (me, phj6yuzl) = write_in(cx, &view, |s| {
        Ok((
            s.create_person("自分", true)?.id,
            s.create_person("zcqb7stw", false)?.id,
        ))
    })
    .unwrap();
    quick_add(cx, window, "なかったただ");
    click(cx, window, "nav-all");
    click(cx, window, ("title", 0usize));
    let id = all_tasks(cx).remove(0).id;
    let load = |cx: &mut TestAppContext| store(cx, |s| s.task(&id).unwrap());

    assert_eq!(load(cx).assignee_ids, std::slice::from_ref(&me));
    click(cx, window, "p-assignees");
    click(cx, window, ("p-as", 1usize));
    let t = load(cx);
    assert_eq!(t.assignee_ids.len(), 2);
    assert!(t.assignee_roles.iter().all(|r| *r == Roles::R));
    let row_of = |t: &malakt_core::Task, person: &str| {
        t.assignee_ids.iter().position(|p| p == person).unwrap()
    };
    let (mine, theirs) = (row_of(&t, &me), row_of(&t, &phj6yuzl));
    let role_chip = |row: usize, role: Role| ("p-role", row * 4 + role as usize);

    click(cx, window, role_chip(mine, Role::A));
    click(cx, window, role_chip(theirs, Role::C));
    click(cx, window, role_chip(theirs, Role::R));
    let t = load(cx);
    assert_eq!(t.roles_of(&me).unwrap().to_string(), "R,A");
    assert_eq!(t.roles_of(&phj6yuzl).unwrap().to_string(), "C");

    click(cx, window, role_chip(theirs, Role::C));
    assert_eq!(load(cx).roles_of(&phj6yuzl).unwrap().to_string(), "C");
    cx.update(|cx| assert!(view.read(cx).error.is_some()));

    click(cx, window, role_chip(theirs, Role::A));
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

    click(cx, window, ("p-done", mine));
    let t = load(cx);
    assert_eq!((t.status, t.done_count()), (Status::NeedsAction, (1, 2)));
    click(cx, window, ("p-done", theirs));
    let t = load(cx);
    assert_eq!((t.status, t.done_count()), (Status::Completed, (2, 2)));

    click(cx, window, ("p-done", theirs));
    let t = load(cx);
    assert_eq!((t.status, t.done_count()), (Status::InProcess, (1, 2)));
    assert!(t.is_done_by(&me));
}

#[gpui_kit::test]
fn comments_edit_mention_review_and_report(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    let phj6yuzl = write_in(cx, &view, |s| {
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
    .unwrap();
    click(cx, window, "nav-all");
    click(cx, window, ("title", 0usize));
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
    click(cx, window, ("mention", 0usize));
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).inputs.comment.read(cx).value().as_ref(),
            "我々を捕えて煮 @zcqb7stwn3vypxli "
        );
    });
    click(cx, window, "comment-submit");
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
    click(cx, window, ("edit-comment", 0usize));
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
    assert!(found(cx, window, ("comment-edit-input", 0usize)));
    rewrite(cx, "たから別段恐ろしいとも");
    click(cx, window, ("comment-edit-save", 0usize));
    let list = comments(cx);
    assert_eq!(list[0].body, "たから別段恐ろしいとも");
    assert!(list[0].mentions.is_empty());
    cx.update(|cx| assert_eq!(view.read(cx).editing_comment, None));
    assert!(!found(cx, window, ("comment-edit-input", 0usize)));

    click(cx, window, ("edit-comment", 0usize));
    rewrite(cx, "たしかもあ");
    click(cx, window, ("comment-edit-cancel", 0usize));
    assert_eq!(body(cx), "たから別段恐ろしいとも");
    cx.update(|cx| assert_eq!(view.read(cx).editing_comment, None));
    click(cx, window, ("edit-comment", 0usize));
    rewrite(cx, "たしかもあ");
    press(cx, window, "escape");
    assert_eq!(body(cx), "たから別段恐ろしいとも");
    cx.update(|cx| assert_eq!(view.read(cx).editing_comment, None));

    click(cx, window, ("edit-comment", 0usize));
    rewrite(cx, "キーで保存");
    press(cx, window, "secondary-enter");
    assert_eq!(body(cx), "キーで保存");
    cx.update(|cx| assert_eq!(view.read(cx).editing_comment, None));

    click(cx, window, ("edit-comment", 0usize));
    rewrite(cx, "吾輩はここで始");
    click(cx, window, "detail-title");
    assert_eq!(body(cx), "吾輩はここで始");
    cx.update(|cx| assert_eq!(view.read(cx).editing_comment, None));
    cx.update_window(window, |_, _, cx| {
        view.update(cx, |v, cx| {
            v.editing = None;
            cx.notify();
        })
    })
    .unwrap();

    let anchor = malakt_core::Anchor::at("ったそうだ。**本文**を書く。", 18..28);
    assert_eq!(anchor.exact, "**本文**");
    assert_eq!(anchor.prefix, "ったそうだ。");
    assert_eq!(anchor.suffix, "を書く。");
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| v.set_pending_anchor(anchor.clone(), window, cx))
    })
    .unwrap();
    write(cx, "めじめした所でニャ");
    click(cx, window, "comment-submit");
    let list = comments(cx);
    let root = list
        .iter()
        .find(|c| c.review)
        .expect("レビューコメント")
        .clone();
    assert_eq!(root.anchor.as_ref(), Some(&anchor));
    let root_ix = list.iter().position(|c| c.id == root.id).unwrap();
    cx.update(|cx| assert!(view.read(cx).pending_anchor.is_none()));

    click(cx, window, ("thread-reply", root_ix));
    write(cx, "は猫である");
    click(cx, window, "comment-submit");
    let list = comments(cx);
    let reply = list.iter().find(|c| c.reply_to.is_some()).expect("返信");
    assert_eq!(reply.reply_to.as_deref(), Some(root.id.as_str()));
    click(cx, window, ("thread-resolve", root_ix));
    assert!(comments(cx)[root_ix].resolved_at.is_some());
    click(cx, window, ("thread-toggle", root_ix));
    cx.update(|cx| assert!(view.read(cx).expanded_threads.contains(&root.id)));
    click(cx, window, ("thread-resolve", root_ix));
    assert!(comments(cx)[root_ix].resolved_at.is_none());

    write(cx, "る名前はまだ無いどこ");
    click(cx, window, "comment-review");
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
    write_in(cx, &view, |s| {
        s.create_task(
            None,
            &malakt_core::TaskDraft {
                title: "かぬ何でも".into(),
                description: "1 行目\n2 行目".into(),
                ..Default::default()
            },
        )
    })
    .unwrap();
    click(cx, window, "nav-all");
    click(cx, window, ("title", 0usize));
    let id = all_tasks(cx).remove(0).id;

    click(cx, window, "detail-description");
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
    click(cx, window, "desc-preview");
    cx.update(|cx| assert!(view.read(cx).previewing.contains(&Compose::Description)));
    assert!(visible(cx, window, "desc-preview-body"));
    click(cx, window, "desc-write");
    cx.update(|cx| assert!(!view.read(cx).previewing.contains(&Compose::Description)));
    assert!(!found(cx, window, "desc-preview-body"));
    click(cx, window, "desc-preview");
    click(cx, window, "desc-save");
    assert_eq!(
        store(cx, |s| s.task(&id).unwrap()).description,
        "**であ**\n- たた"
    );
    cx.update(|cx| assert_eq!(view.read(cx).editing, None));
    click(cx, window, "desc-edit");
    cx.update(|cx| assert!(!view.read(cx).previewing.contains(&Compose::Description)));
    click(cx, window, "desc-cancel");

    click(cx, window, "comment-preview");
    assert!(visible(cx, window, "comment-preview-body"));
    click(cx, window, "comment-write");
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.inputs
                .comment
                .update(cx, |s, cx| s.set_value("ーニャー\nろしいと", window, cx))
        })
    })
    .unwrap();
    click(cx, window, "comment-preview");
    click(cx, window, "comment-submit");
    let comments = store(cx, |s| s.comments(&id).unwrap());
    assert_eq!(comments[0].body, "ーニャー\nろしいと");
    cx.update(|cx| assert!(!view.read(cx).previewing.contains(&Compose::Comment)));
}

#[gpui_kit::test]
fn attachments_add_save_and_delete(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    write_in(cx, &view, |s| {
        s.create_task(None, &malakt_core::TaskDraft::titled("まだ無いどこで"))
    })
    .unwrap();
    click(cx, window, "nav-all");
    click(cx, window, ("title", 0usize));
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
        click(cx, window, ("att-del", 0usize));
    }
    assert!(store(cx, |s| s.attachments(&id).unwrap()).is_empty());
    cx.update(|cx| assert_eq!(view.read(cx).usage(cx).attachment_bytes, 0));
}

#[gpui_kit::test]
fn synced_tasks_hide_roles(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    let (synced, local) = write_in(cx, &view, |s| {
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
    .unwrap();
    let open_task = |cx: &mut TestAppContext, ws: &str| {
        cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(ws.to_owned()), cx)));
        cx.run_until_parked();
        click(cx, window, ("title", 0usize));
        click(cx, window, "p-assignees");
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
fn workspace_settings_take_two_columns_only_in_a_wide_window(cx: &mut TestAppContext) {
    start(cx);
    for (size, two) in [(win(1280., 1200.), true), (win(420., 1200.), false)] {
        let (window, view) = open(cx, size);
        let ws = write_in(cx, &view, |s| {
            Ok(s.create_workspace(None, "名前はまだ無い")?.id)
        })
        .unwrap();
        cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(ws.clone()), cx)));
        cx.run_until_parked();
        click(cx, window, "ws-settings");
        ui(cx, window, |window, _| {
            let task = window.find("def-due-none").bounds();
            let workspace = window.find("ws-routines").bounds();
            if two {
                assert!(task.right() <= workspace.left());
            } else {
                assert!(task.bottom() <= workspace.top());
            }
        });
        for choice in [
            malakt_mahoz::theme::Choice::Light,
            malakt_mahoz::theme::Choice::Dark,
        ] {
            ui(cx, window, |window, cx| {
                malakt_mahoz::theme::set(choice, window, cx).unwrap()
            });
            round_corners_show_what_is_around(cx, window, &format!("workspace {two} {choice:?}"));
        }
    }
}

#[gpui_kit::test]
fn workspace_defaults_fill_new_tasks(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    let (ws, phj6yuzl) = write_in(cx, &view, |s| {
        Ok((
            s.create_workspace(None, "族であったそ")?.id,
            s.create_person("zcqb7stw n3vypxli", false)?.id,
        ))
    })
    .unwrap();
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

    click(cx, window, "ws-settings");
    set(cx, |v| &v.inputs.ws_date, "2026-02-30");
    click(cx, window, "ws-settings-save");
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.modal, Modal::WorkspaceSettings(ws.clone()));
        let bad = malakt_core::defaults::bad_basis_date("2026-02-30");
        assert!(view.error.as_ref().is_some_and(|e| e.contains(&bad)));
    });

    set(cx, |v| &v.inputs.ws_date, "2027-01-03");
    click(cx, window, "def-due-relative");
    set(cx, |v| &v.inputs.def_days, "－７");
    set(cx, |v| &v.inputs.def_time, "18:00");
    click(cx, window, ("def-as", 1usize));
    click(cx, window, ("def-prio", 1usize));
    set(cx, |v| &v.inputs.def_categories, "たし、会場, たし");
    click(cx, window, "ws-settings-save");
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
    click(cx, window, "quick-add-submit");
    let task = all_tasks(cx).remove(0);
    assert_eq!(task.due.as_deref(), Some("2026-12-27 18:00"));
    assert_eq!(task.assignee_ids, std::slice::from_ref(&phj6yuzl));
    assert_eq!(task.priority, 1);
    assert_eq!(task.categories, ["たし", "会場"]);

    click(cx, window, "ws-settings");
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.inputs.def_days.read(cx).value().as_ref(), "-7");
        assert_eq!(
            view.defaults_draft.assignee_ids,
            std::slice::from_ref(&phj6yuzl)
        );
    });

    click(cx, window, "modal-cancel");
    click(cx, window, "nav-all");
    set(cx, |v| &v.inputs.quick_add, "メモ");
    click(cx, window, "quick-add-submit");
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
    let (event, press) = write_in(cx, &view, |s| {
        let event = s.create_workspace(None, "族であったそ")?.id;
        let press = s.create_workspace(None, "かも")?.id;
        s.add_task_in(Some(&event), "ここで始め")?;
        Ok((event, press))
    })
    .unwrap();
    let go = |cx: &mut TestAppContext, ws: &str| {
        cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(ws.to_owned()), cx)));
        cx.run_until_parked();
    };
    let shown = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).tasks.len());
    let id = all_tasks(cx).remove(0).id;

    go(cx, &event);
    click(cx, window, ("title", 0usize));
    click(cx, window, "link-add");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::LinkTask(id.clone())));
    click(cx, window, ("link-to", 1usize));
    let task = store(cx, |s| s.task(&id).unwrap());
    assert_eq!(task.linked_workspace_ids, std::slice::from_ref(&press));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));

    go(cx, &press);
    assert_eq!(shown(cx), 1);
    assert_eq!(all_tasks(cx).len(), 1);

    click(cx, window, ("title", 0usize));
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.modal = Modal::DeleteTasks(vec![id.clone()]);
            cx.notify();
        })
    });
    click(cx, window, "unlink-here");
    assert_eq!(shown(cx), 0);
    let task = store(cx, |s| s.task(&id).unwrap());
    assert_eq!(task.workspace_id.as_deref(), Some(event.as_str()));
    assert!(task.linked_workspace_ids.is_empty());

    go(cx, &event);
    cx.update(|cx| view.update(cx, |v, cx| v.write(cx, |s| s.link_task(&id, &press))));
    click(cx, window, ("title", 0usize));
    click(cx, window, "unlink-home");
    let task = store(cx, |s| s.task(&id).unwrap());
    assert_eq!(task.workspace_id.as_deref(), Some(press.as_str()));
    assert!(task.linked_workspace_ids.is_empty());
    assert_eq!(shown(cx), 0);
}

#[gpui_kit::test]
fn bulk_changes_and_full_new_task_form(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    let phj6yuzl = write_in(cx, &view, |s| {
        for title in ["a", "b", "c", "d"] {
            s.add_task_in(None, title)?;
        }
        Ok(s.create_person("zcqb7stw n3vypxli", false)?.id)
    })
    .unwrap();
    let set = |cx: &mut TestAppContext, pick: fn(&MainView) -> &Entity<InputState>, text: &str| {
        cx.update_window(window, |_, window, cx| {
            let input = pick(view.read(cx)).clone();
            input.update(cx, |s, cx| s.set_value(text.to_owned(), window, cx));
        })
        .unwrap();
        cx.run_until_parked();
    };
    click(cx, window, "nav-all");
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

    click(cx, window, "bulk-due");
    click(cx, window, "bulk-due-submit");
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.modal, Modal::BulkDue);
        assert!(view.error.is_some());
    });
    click_input_press(cx, window, "pick-date-input", "2026/12/24 午後6時", "enter");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
    let due = |cx: &mut TestAppContext, id: &str| store(cx, |s| s.task(id).unwrap().due);
    assert_eq!(due(cx, &shown[1]).as_deref(), Some("2026-12-24 18:00"));
    assert_eq!(due(cx, &shown[3]), None);

    click(cx, window, "bulk-assignees");
    ui(cx, window, |window, cx| {
        tap(window, ("bulk-person", 0usize), cx);
        tap(window, ("bulk-person", 1usize), cx);
    });
    click(cx, window, "bulk-assignees-submit");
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
    click(cx, window, "bulk-assignees");
    click(cx, window, ("bulk-mode", 2usize));
    click(cx, window, "bulk-assignees-submit");
    assert!(assignees(cx, &shown[0]).is_empty());

    click(cx, window, "bulk-categories");
    set(cx, |v| &v.inputs.bulk_categories, "たし、会場");
    click(cx, window, "bulk-categories-submit");
    click(cx, window, "bulk-categories");
    click(cx, window, ("bulk-cat-mode", 1usize));
    set(cx, |v| &v.inputs.bulk_categories, "たし");
    click(cx, window, "bulk-categories-submit");
    assert_eq!(
        store(cx, |s| s.task(&shown[0]).unwrap().categories),
        ["会場"]
    );

    click(cx, window, "bulk-due");
    click(cx, window, "bulk-due-clear");
    assert_eq!(due(cx, &shown[0]), None);

    set(cx, |v| &v.inputs.quick_add, "まだ無いどこで");
    click(cx, window, "new-task-open");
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
    click(cx, window, "new-task-open");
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
    input_and_press(cx, window, "煮て食うという話", "enter");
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
    press(cx, window, "escape");
    cx.update(|cx| assert_eq!(view.read(cx).panel, None));

    click(cx, window, "new-task-open");
    ui(cx, window, |window, cx| {
        type_text(window, "はここで始めて", cx)
    });
    press(cx, window, "escape");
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

fn bell_with_faults(cx: &mut TestAppContext) -> AnyWindowHandle {
    start(cx);
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            for key in ["w9tz4bnc", "h5pk7qse", "m2vx8rjd", "q7xk2mvp"] {
                db.store.put_fault_notice(key, key).unwrap();
            }
        })
    });
    let (window, _) = open(cx, wide());
    cx.run_until_parked();
    click(cx, window, "open-notices");
    window
}

fn notice_ids(cx: &mut TestAppContext) -> Vec<String> {
    store(cx, |s| {
        s.notices(10).unwrap().into_iter().map(|n| n.id).collect()
    })
}

fn notice_center(cx: &mut TestAppContext, window: AnyWindowHandle, ix: usize) -> Point<Pixels> {
    let mut at = Point::default();
    ui(cx, window, |w, _| {
        at = w.find(("notice", ix)).bounds().center()
    });
    at
}

#[cfg(target_os = "linux")]
#[gpui_kit::test]
fn bell_groups_linux_pointer_scroll_until_idle(cx: &mut TestAppContext) {
    use gpui_kit::{point, ScrollDelta, ScrollEvent, ScrollSource, TouchPhase, VisualTestContext};
    let window = bell_with_faults(cx);
    let mut expected = notice_ids(cx);
    let send = |cx: &mut TestAppContext, ix, delta, touch_phase| {
        let position = notice_center(cx, window, ix);
        let mut v = VisualTestContext::from_window(window, cx);
        v.simulate_event(ScrollEvent {
            position,
            delta,
            touch_phase,
            source: ScrollSource::Pointer,
            ..Default::default()
        });
        v.run_until_parked();
    };
    let pixels = |x, y| ScrollDelta::Pixels(point(px(x), px(y)));
    let lines = |x, y| ScrollDelta::Lines(point(x, y));
    let moved = TouchPhase::Moved;
    for vertical in [pixels(0., 32.), lines(0., -1.)] {
        send(cx, 1, vertical, moved);
        send(cx, 1, pixels(-90., 0.), moved);
        next_frame_after(cx, window, 250);
        assert_eq!(notice_ids(cx), expected);
    }
    send(cx, 1, pixels(-90., 0.), moved);
    send(cx, 1, pixels(0., 0.), TouchPhase::Cancelled);
    next_frame_after(cx, window, 250);
    send(cx, 1, pixels(-50., 0.), moved);
    send(cx, 2, pixels(-90., 0.), moved);
    next_frame_after(cx, window, 250);
    for _ in 0..3 {
        send(cx, 1, lines(-3., 0.), moved);
    }
    next_frame_after(cx, window, 250);
    assert_eq!(notice_ids(cx), expected);
    for delta in [pixels(-20., 0.), lines(-1.25, 0.)] {
        for _ in 0..8 {
            send(cx, 1, delta, moved);
            next_frame_after(cx, window, 30);
        }
        assert_eq!(notice_ids(cx), expected);
        next_frame_after(cx, window, 250);
        expected.remove(1);
        assert_eq!(notice_ids(cx), expected);
    }
}

#[cfg(target_os = "linux")]
#[gpui_kit::test]
fn a_left_swipe_goes_on_past_a_motion_that_only_moved_up_or_down(cx: &mut TestAppContext) {
    use gpui_kit::{point, ScrollDelta, ScrollEvent, ScrollSource, TouchPhase, VisualTestContext};
    let window = bell_with_faults(cx);
    let mut expected = notice_ids(cx);
    for (x, y) in [
        (-1.25, 0.),
        (0., -0.25),
        (-1.25, 0.),
        (-1.25, 0.),
        (-1.25, 0.),
    ] {
        let position = notice_center(cx, window, 1);
        let mut v = VisualTestContext::from_window(window, cx);
        v.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Lines(point(x, y)),
            touch_phase: TouchPhase::Moved,
            source: ScrollSource::Pointer,
            ..Default::default()
        });
        v.run_until_parked();
    }
    next_frame_after(cx, window, 250);
    expected.remove(1);
    assert_eq!(notice_ids(cx), expected);
}

#[gpui_kit::test]
fn bell_removes_only_the_chosen_notice(cx: &mut TestAppContext) {
    use gpui_kit::{point, ScrollDelta, ScrollEvent, ScrollSource, TouchPhase, VisualTestContext};
    let window = bell_with_faults(cx);
    let mut expected = notice_ids(cx);
    assert_eq!(expected.len(), 4);
    let at = notice_center(cx, window, 1);
    {
        let mut v = VisualTestContext::from_window(window, cx);
        v.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
        v.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
        v.run_until_parked();
    }
    assert_eq!(notice_ids(cx), expected);
    pick_menu_item(cx, window, "削除");
    expected.remove(1);
    assert_eq!(notice_ids(cx), expected);

    let pan = |cx: &mut TestAppContext, y, end| {
        let position = notice_center(cx, window, 1);
        let mut v = VisualTestContext::from_window(window, cx);
        for (touch_phase, x, dy) in [
            (TouchPhase::Started, 0., y),
            (TouchPhase::Moved, -100., 0.),
            (end, 0., 0.),
        ] {
            v.simulate_event(ScrollEvent {
                position,
                delta: ScrollDelta::Pixels(point(px(x), px(dy))),
                touch_phase,
                source: ScrollSource::Touch,
                ..Default::default()
            });
        }
        v.run_until_parked();
    };
    pan(cx, 40., TouchPhase::Ended);
    pan(cx, 0., TouchPhase::Cancelled);
    assert_eq!(notice_ids(cx), expected);
    pan(cx, 0., TouchPhase::Ended);
    expected.remove(1);
    assert_eq!(notice_ids(cx), expected);
    let at = notice_center(cx, window, 0);
    let to = at - point(px(100.), px(0.));
    {
        let mut v = VisualTestContext::from_window(window, cx);
        v.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
        v.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
        v.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
        v.run_until_parked();
    }
    expected.remove(0);
    assert_eq!(notice_ids(cx), expected);
    click(cx, window, ("notice", 0usize));
    ui(cx, window, |w, _| {
        w.find(("notice-copy", 0usize));
    });
    assert_eq!(notice_ids(cx), expected);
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

    click(cx, window, "open-notices");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Notices));
    assert!(!has_id(cx, window, ("notice-done", 0usize)));

    click(cx, window, ("notice", 0usize));
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.modal, Modal::None);
        assert_eq!(view.panel.as_deref(), Some(task.id.as_str()));
        assert_eq!(view.unread_notices, 0);
        assert_eq!(second_view.read(cx).unread_notices, 0);
    });
}

#[gpui_kit::test]
fn every_notices_button_reads_the_bot_reports(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    for (button, chat) in [
        ("nav-notices", "q7xk2mvp"),
        ("open-notices", "w9tz4bnc"),
        ("rail-notices", "h5pk7qse"),
    ] {
        if button == "rail-notices" {
            click(cx, window, "toggle-sidebar");
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(400));
        }
        cx.update(|cx| {
            db::shared(cx).update(cx, |db, cx| {
                db.store
                    .add_bot_check_in_notice("吾輩は", "", chat, chat)
                    .unwrap();
                cx.notify();
            })
        });
        cx.run_until_parked();
        cx.update(|cx| assert_eq!(view.read(cx).unread_notices, 1, "{button}"));
        click(cx, window, button);
        cx.run_until_parked();
        cx.update(|cx| {
            assert_eq!(view.read(cx).modal, Modal::Notices, "{button}");
            assert_eq!(view.read(cx).unread_notices, 0, "{button}");
        });
        click(cx, window, "dialog-close");
    }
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
    open_section(cx, window, &view, CustomizeSection::Notices);
    let notices = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).done_notices(cx));
    assert!(notices(cx).is_standard());

    for ix in [0usize, 2, 3] {
        click(cx, window, ("done-role", ix));
    }
    assert_eq!(notices(cx).roles, Roles::of(&[Role::A]));
    click(cx, window, ("done-role", 1usize));
    assert_eq!(notices(cx).roles, Roles::of(&[Role::A]));
    click(cx, window, "done-roles-reset");
    assert_eq!(notices(cx).roles, malakt_core::done_notice::all_roles());

    click(cx, window, "done-people-open");
    cx.update(|cx| assert_eq!(view.read(cx).sub_modal, Some(SubModal::DonePeople)));
    click(cx, window, ("done-pick", 0usize));
    assert_eq!(notices(cx).muted_people, std::slice::from_ref(&phj6yuzl.id));
    press(cx, window, "escape");
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.sub_modal, None);
        assert_eq!(v.modal, Modal::Appearance);
    });

    click(cx, window, "done-workspaces-open");
    click(cx, window, ("done-pick", 0usize));
    assert_eq!(
        notices(cx).muted_workspaces,
        std::slice::from_ref(&event.id)
    );
    press(cx, window, "escape");
    click(cx, window, "done-workspaces-reset");
    assert!(notices(cx).muted_workspaces.is_empty());

    click(cx, window, "done-when");
    pick(cx, window, When::Finished.label());
    assert_eq!(notices(cx).when, When::Finished);

    click(cx, window, "done-switch");
    assert!(!notices(cx).enabled);
    assert!(!found(cx, window, "done-when"));
    click(cx, window, "done-switch");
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

    open_section(cx, window, &view, CustomizeSection::Notices);
    click(cx, window, ("alert-timed", 6usize));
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
    click(cx, window, ("alert-date", 1usize));
    click(cx, window, ("alert-hour", 3usize));
    cx.update(|cx| {
        let standard = view.read(cx).due_alert_standard(cx);
        assert_eq!((standard.date, standard.hour), (vec![0, 1], 8));
    });
    click(cx, window, "alert-timed-reset");
    cx.update(|cx| assert_eq!(view.read(cx).due_alert_standard(cx).timed, [0]));

    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.modal = Modal::None;
            v.open_panel(&task.id, window, cx);
        })
    });
    click(cx, window, "task-alerts");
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
    click(cx, window, "task-alerts");
    pick(cx, window, "期限ちょうど");
    assert_eq!(own(cx).timed, Some(vec![15]));
    click(cx, window, "task-alerts");
    pick(cx, window, "標準に合わせる（期限ちょうど）");
    assert!(own(cx).is_standard());
}

#[gpui_kit::test]
fn the_lock_button_on_the_header_locks_at_once(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    click(cx, window, "header-lock");
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).modal,
            Modal::Section(malakt_mahoz::state::CustomizeSection::Lock)
        )
    });
    cx.update(|cx| assert!(view.read(cx).unlocked(cx)));
    press(cx, window, "escape");
    let_dialogs_settle(cx, window);
    enable_lock(cx);
    click(cx, window, "header-lock");
    cx.update(|cx| assert!(!view.read(cx).unlocked(cx)));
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

fn section_page(section: malakt_mahoz::state::CustomizeSection) -> (&'static str, usize) {
    (
        "settings-page",
        malakt_mahoz::state::SettingsPage::ALL
            .iter()
            .position(|p| *p == section.page())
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
    click(cx, window, "lock-passkey");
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
    click(cx, window, "lock-passkey");
    assert!(again.lock().unwrap().is_empty());

    click(cx, window, "auto-lock");
    pick(cx, window, "15 分");
    cx.update(|cx| assert_eq!(view.read(cx).auto_lock(cx), Some(15)));
    click(cx, window, "locked-notices");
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
    click(cx, window, "unlock");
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

    click(
        cx,
        window,
        page_nav(malakt_mahoz::state::SettingsPage::Security),
    );
    click(cx, window, "auto-lock");
    pick(cx, window, "しない");
    cx.update(|cx| {
        assert_eq!(view.read(cx).auto_lock(cx), None);
        db::lock_if_idle(i64::MAX / 2, cx);
        assert!(view.read(cx).unlocked(cx));
    });

    let asked = passkey(cx, Ok(()));
    click(cx, window, "lock-none");
    assert_eq!(*asked.lock().unwrap(), ["ロックを無効にする"]);
    cx.update(|cx| assert!(!view.read(cx).lock_enabled(cx)));
    ui(cx, window, |window, _| {
        assert!(window.try_find("auto-lock").is_none());
        assert!(window.try_find("locked-notices").is_none());
    });
}

#[gpui_kit::test]
fn access_keys_are_issued_named_limited_and_revoked(cx: &mut TestAppContext) {
    use malakt_core::access::{self, NEW_KEY_NAME};
    use malakt_mahoz::state::CustomizeSection;
    start(cx);
    let (window, view) = open(cx, wide());
    open_section(cx, window, &view, CustomizeSection::AccessKeys);
    let keys = |cx: &mut TestAppContext| store(cx, |s| s.access_keys().unwrap());
    assert!(visible(cx, window, "access-key-none"));

    click(cx, window, "access-key-add");
    assert_eq!(keys(cx)[0].name, NEW_KEY_NAME);
    let secret = cx.update(|cx| view.read(cx).issued_access_key.clone().unwrap().secret);
    ui(cx, window, |window, cx| {
        assert!(window.find("access-key-detail").visible());
        assert!(window.find("access-key-input").visible());
        assert!(window.find("access-key-secret").visible());
        type_text(window, "Claude Code", cx);
        strike(window, "enter", cx);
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

    click(cx, window, "access-key-copy");
    let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|i| i.text()));
    assert_eq!(copied.as_deref(), Some(secret.as_str()));
    click(cx, window, "access-key-copy-claude");
    let copied = cx
        .update(|cx| cx.read_from_clipboard().and_then(|i| i.text()))
        .unwrap();
    assert!(
        copied.starts_with("claude mcp add --scope user malakt-mahoz -e MALAKT_MAHOZ_KEY="),
        "{copied}"
    );
    assert!(copied.contains(&secret));
    click(cx, window, "access-key-copy-config");
    let copied = cx
        .update(|cx| cx.read_from_clipboard().and_then(|i| i.text()))
        .unwrap();
    let config: serde_json::Value = serde_json::from_str(&copied).unwrap();
    assert_eq!(
        config["mcpServers"]["malakt-mahoz"]["env"]["MALAKT_MAHOZ_KEY"],
        secret.as_str()
    );

    click(cx, window, "access-entry-read");
    assert!(keys(cx)[0].read_only);
    click(cx, window, "access-entry-write");
    assert!(!keys(cx)[0].read_only);
    click(cx, window, "access-entry-read");
    assert!(!keys(cx)[0].while_locked);
    let asked = passkey(cx, Ok(()));
    click(cx, window, ("access-entry-lock", 0usize));
    assert!(keys(cx)[0].while_locked);
    assert!(asked.lock().unwrap().is_empty());
    click(cx, window, ("access-entry-lock", 1usize));
    assert!(!keys(cx)[0].while_locked);
    enable_lock(cx);
    passkey(cx, Err(Failure::Denied));
    click(cx, window, ("access-entry-lock", 0usize));
    cx.run_until_parked();
    assert!(!keys(cx)[0].while_locked);
    let asked = passkey(cx, Ok(()));
    click(cx, window, ("access-entry-lock", 0usize));
    cx.run_until_parked();
    assert_eq!(
        *asked.lock().unwrap(),
        ["ロック中もこのアクセスキーを許可する"]
    );
    assert!(keys(cx)[0].while_locked);

    click(cx, window, "access-key-hide");
    assert!(!found(cx, window, "access-key-secret"));

    press(cx, window, "escape");
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.modal, Modal::Appearance);
        assert!(v.key_limits_open.is_none());
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find("access-key-detail").is_none());
        assert!(window.find(("access-key", 0usize)).visible());
    });

    click(cx, window, ("access-key", 0usize));
    let before = keys(cx).remove(0);
    assert!(before.while_locked);
    passkey(cx, Err(Failure::Denied));
    click(cx, window, "access-key-rotate");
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
    click(cx, window, "access-key-rotate");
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

    click(cx, window, "access-key-revoke");
    pick(cx, window, "このキーを失効させる（元に戻せません）");
    assert!(keys(cx).is_empty());
    assert_eq!(check(cx, &secret), Err(access::Denied::BadKey));
    ui(cx, window, |window, _| {
        assert!(window.try_find("access-key-detail").is_none());
        assert!(window.find("access-key-none").visible());
    });

    click(cx, window, "access-key-add");
    press(cx, window, "enter");
    press(cx, window, "escape");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Appearance));
    press(cx, window, "escape");
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.modal, Modal::None);
        assert!(v.issued_access_key.is_none());
    });
}

#[gpui_kit::test]
fn keyless_rules_are_added_changed_and_removed(cx: &mut TestAppContext) {
    use malakt_mahoz::state::CustomizeSection;
    start(cx);
    let (window, view) = open(cx, wide());
    open_section(cx, window, &view, CustomizeSection::McpConnection);
    let rules = |cx: &mut TestAppContext| store(cx, |s| s.keyless_rules().unwrap());
    assert_eq!(rules(cx).len(), 1);
    ui(cx, window, |window, _| {
        assert!(window.find(("keyless", 0usize)).visible());
        assert!(window.try_find("keyless-none").is_none());
    });
    click(cx, window, ("keyless", 0usize));
    ui(cx, window, |window, cx| {
        assert!(window.find("keyless-detail").visible());
        tap(window, "access-entry-read", cx);
    });
    assert!(rules(cx)[0].read_only);
    click(cx, window, ("access-entry-hours", 2usize));
    assert_eq!(rules(cx)[0].when_label(), "平日 9:00〜18:00");
    click(cx, window, "access-entry-back");
    ui(cx, window, |window, _| {
        assert!(window.try_find("keyless-detail").is_none());
        assert!(window.find(("keyless", 0usize)).visible());
    });
    click(cx, window, "keyless-add");
    assert_eq!(rules(cx).len(), 2);
    assert!(!rules(cx)[1].read_only);
    ui(cx, window, |window, cx| {
        assert!(window.find("keyless-detail").visible());
        tap(window, ("access-entry-lock", 0usize), cx);
    });
    assert!(rules(cx)[1].while_locked);
    click(cx, window, "keyless-remove");
    assert_eq!(rules(cx).len(), 1);
    ui(cx, window, |window, cx| {
        assert!(window.try_find("keyless-detail").is_none());
        tap(window, ("keyless", 0usize), cx);
    });
    ui(cx, window, |window, cx| {
        assert!(window.find("keyless-detail").visible());
        tap(window, "keyless-remove", cx);
    });
    assert!(rules(cx).is_empty());
    assert!(visible(cx, window, "keyless-none"));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Appearance));
}

#[gpui_kit::test]
fn mcp_opens_over_http_from_the_settings(cx: &mut TestAppContext) {
    use malakt_mahoz::mcp_http::{self, Config, PortMode};
    use malakt_mahoz::state::CustomizeSection;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    let (first, second) = (free_port(), free_port());
    let mut opened = Store::open(&path).unwrap();
    mcp_http::save(
        &mut opened,
        &Config {
            autostart: false,
            mode: PortMode::Auto,
            port: first,
            ..Config::default()
        },
    )
    .unwrap();
    cx.update(|cx| malakt_mahoz::init(opened, cx));
    let (window, view) = open(cx, wide());
    open_section(cx, window, &view, CustomizeSection::McpConnection);
    let saved = |cx: &mut TestAppContext| store(cx, |s| mcp_http::config(s).unwrap());
    assert!(!found(cx, window, "mcp-http-url"));
    click(cx, window, "mcp-http-start");
    assert_eq!(cx.update(|cx| mcp_http::port(cx)), Some(first));
    assert!(visible(cx, window, "mcp-http-url"));
    click(cx, window, "mcp-http-copy");
    let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|i| i.text()));
    assert_eq!(copied, Some(mcp_http::url(first)));
    click(cx, window, ("mcp-http-port-mode", 1usize));
    assert_eq!(saved(cx).mode, PortMode::Fixed);
    assert_eq!(cx.update(|cx| mcp_http::port(cx)), Some(first));
    click(cx, window, "mcp-http-port");
    input_and_press(cx, window, &second.to_string(), "enter");
    assert_eq!(cx.update(|cx| mcp_http::port(cx)), Some(second));
    assert_eq!(saved(cx).port, second);
    click(cx, window, "mcp-http-port");
    input_and_press(cx, window, "http", "enter");
    cx.update(|cx| {
        let v = view.read(cx);
        let error = v.mcp_http_error.clone().unwrap_or_default();
        assert!(error.contains(&mcp_http::bad_port("http")), "{error}");
        assert!(v.error.is_none());
    });
    assert!(visible(cx, window, "mcp-http-error"));
    press(cx, window, "escape");
    assert_eq!(cx.update(|cx| mcp_http::port(cx)), Some(second));
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.show_appearance_section(CustomizeSection::AccessKeys, window, cx);
            v.issue_access_key(window, cx);
            v.save_access_key_name(window, cx);
        })
    });
    click(cx, window, "access-key-copy-http");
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
    click(cx, window, "mcp-http-stop");
    assert_eq!(cx.update(|cx| mcp_http::port(cx)), None);
    click(cx, window, "mcp-http-autostart");
    assert!(saved(cx).autostart);
    assert_eq!(cx.update(|cx| mcp_http::port(cx)), None);
    ui(cx, window, |_, cx| {
        view.update(cx, |v, cx| v.start_mcp_http_at_launch(cx))
    });
    assert_eq!(cx.update(|cx| mcp_http::port(cx)), Some(second));
    click(cx, window, "mcp-http-stop");
    assert_eq!(cx.update(|cx| mcp_http::port(cx)), None);
    ui(cx, window, |window, _| {
        assert!(window.try_find("mcp-http-url").is_none());
        assert!(window.try_find("mcp-http-error").is_none());
    });
}

#[gpui_kit::test]
fn mcp_http_on_a_port_that_is_already_taken(cx: &mut TestAppContext) {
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
            ..Config::default()
        },
    )
    .unwrap();
    cx.update(|cx| malakt_mahoz::init(opened, cx));
    let (window, view) = open(cx, wide());
    open_section(cx, window, &view, CustomizeSection::McpConnection);
    let saved = |cx: &mut TestAppContext| store(cx, |s| mcp_http::config(s).unwrap());

    click(cx, window, "mcp-http-start");
    assert_eq!(cx.update(|cx| mcp_http::port(cx)), None);
    cx.update(|cx| {
        let v = view.read(cx);
        let error = v.mcp_http_error.clone().unwrap();
        assert!(
            error.contains(
                &mcp_http::OpenError::Busy {
                    port: busy,
                    ours: false
                }
                .to_string()
            ),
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

    click(cx, window, ("mcp-http-port-mode", 0usize));
    click(cx, window, "mcp-http-start");
    let port = cx.update(|cx| mcp_http::port(cx)).unwrap();
    assert_ne!(port, busy);
    assert_eq!(
        saved(cx),
        Config {
            autostart: false,
            mode: PortMode::Auto,
            port,
            ..Config::default()
        }
    );
    cx.update(|cx| assert!(view.read(cx).mcp_http_error.is_none()));
    ui(cx, window, |window, _| {
        assert!(window.try_find("mcp-http-error").is_none());
        assert!(window.find("mcp-http-url").visible());
    });
    click(cx, window, "mcp-http-stop");
    let own = free_port();
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let config = Config {
                autostart: false,
                mode: PortMode::Auto,
                port: own,
                ..Config::default()
            };
            mcp_http::save(&mut db.store, &config).unwrap()
        })
    });
    for _ in 0..3 {
        click(cx, window, "mcp-http-start");
        assert_eq!(cx.update(|cx| mcp_http::port(cx)), Some(own));
        click(cx, window, "mcp-http-stop");
        assert_eq!(cx.update(|cx| mcp_http::port(cx)), None);
    }
    drop(taken);
}

#[gpui_kit::test]
fn mcp_http_started_at_launch_on_a_port_that_is_already_taken(cx: &mut TestAppContext) {
    use malakt_mahoz::mcp_http::{self, Config, PortMode};
    use malakt_mahoz::state::CustomizeSection;
    let dir = tempfile::tempdir().unwrap();
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let mut opened = Store::open(dir.path().join("data.sqlite3")).unwrap();
    mcp_http::save(
        &mut opened,
        &Config {
            autostart: true,
            mode: PortMode::Fixed,
            port: taken.local_addr().unwrap().port(),
            ..Config::default()
        },
    )
    .unwrap();
    cx.update(|cx| malakt_mahoz::init(opened, cx));
    let (window, view) = open(cx, wide());
    open_section(cx, window, &view, CustomizeSection::McpConnection);
    ui(cx, window, |_, cx| {
        view.update(cx, |v, cx| v.start_mcp_http_at_launch(cx))
    });
    assert_eq!(cx.update(|cx| mcp_http::port(cx)), None);
    cx.update(|cx| {
        let error = view.read(cx).error.clone().unwrap_or_default();
        let busy = mcp_http::OpenError::Busy {
            port: taken.local_addr().unwrap().port(),
            ours: false,
        };
        assert!(error.contains(&busy.to_string()), "{error}");
    });
    click(cx, window, ("mcp-http-port-mode", 0usize));
    click(cx, window, "mcp-http-start");
    assert!(cx.update(|cx| mcp_http::port(cx)).is_some());
    click(cx, window, "mcp-http-stop");
    assert_eq!(cx.update(|cx| mcp_http::port(cx)), None);
    drop(taken);
}

#[gpui_kit::test]
fn access_keys_get_a_period_and_hours(cx: &mut TestAppContext) {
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
    open_section(cx, window, &view, CustomizeSection::AccessKeys);
    let key = |cx: &mut TestAppContext| store(cx, |s| s.access_keys().unwrap().remove(0));
    let type_in = |cx: &mut TestAppContext, id: &'static str, text: &'static str| {
        ui(cx, window, |window, cx| {
            tap(window, id, cx);
            strike(window, "secondary-a", cx);
            strike(window, "backspace", cx);
            if !text.is_empty() {
                type_text(window, text, cx);
            }
            strike(window, "enter", cx);
        });
    };
    ui(cx, window, |window, cx| {
        assert!(window.try_find("access-entry-expires").is_none());
        tap(window, ("access-key", 0usize), cx);
    });

    click(cx, window, "access-entry-expires");
    cx.update(|cx| assert!(view.read(cx).date_pick.is_some()));
    type_in(cx, "pick-date-input", "2000/1/1");
    assert_eq!(key(cx).expires.as_deref(), Some("2000-01-01"));
    let usable = |cx: &mut TestAppContext| key(cx).usable_at(malakt_core::access::now_local());
    assert!(matches!(
        usable(cx),
        Err(malakt_core::access::Denied::Expired { .. })
    ));
    assert!(visible(cx, window, "access-entry-status"));
    click(cx, window, "access-entry-expiry-menu");
    pick(cx, window, "7 日");
    let expires = key(cx).expires.unwrap();
    assert!(
        expires.as_str() > malakt_core::view::now().as_str(),
        "{expires}"
    );
    assert_eq!(usable(cx), Ok(()));
    click(cx, window, "access-entry-starts");
    type_in(cx, "pick-date-input", "2099/1/1");
    assert_eq!(key(cx).starts.as_deref(), Some("2099-01-01"));
    assert!(matches!(
        usable(cx),
        Err(malakt_core::access::Denied::NotYet { .. })
    ));
    click(cx, window, "access-entry-starts-clear");
    assert_eq!(key(cx).starts, None);

    click(cx, window, ("access-entry-hours", 1usize));
    assert_eq!(key(cx).windows, vec![Hours::standard()]);
    click(cx, window, ("access-entry-to", 0usize));
    pick(cx, window, "19:00");
    let hours = key(cx).windows[0].clone();
    assert_eq!((hours.from, hours.to), (9 * 60, 19 * 60));
    click(cx, window, ("access-entry-from", 0usize));
    pick(cx, window, "10:00");
    assert_eq!(key(cx).windows[0].from, 10 * 60);
    click(cx, window, ("access-entry-hours", 2usize));
    let w = key(cx).windows[0].clone();
    assert_eq!(
        (w.days, w.from, w.to),
        (vec![0, 1, 2, 3, 4], 10 * 60, 19 * 60)
    );

    click(cx, window, ("access-entry-hours", 3usize));
    assert!(visible(cx, window, ("access-entry-day", 6usize)));
    ui(cx, window, |window, cx| {
        window.scroll(
            ("access-entry-day", 5usize),
            gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-300.))),
            cx,
        )
    });
    click(cx, window, ("access-entry-day", 6usize));
    click(cx, window, ("access-entry-day", 0usize));
    assert_eq!(key(cx).windows[0].days, vec![1, 2, 3, 4, 6]);
    assert!(visible(cx, window, ("access-entry-day", 0usize)));
    click(cx, window, ("access-entry-from", 1 + 6 * 8usize));
    pick(cx, window, "11:00");
    let windows = key(cx).windows;
    assert_eq!(windows.len(), 2);
    assert_eq!(windows[0].days, vec![1, 2, 3, 4]);
    assert_eq!(
        (windows[1].days.clone(), windows[1].from),
        (vec![6], 11 * 60)
    );

    click(cx, window, ("access-entry-hours", 0usize));
    assert!(key(cx).windows.is_empty());
    click(cx, window, "access-entry-expires");
    click(cx, window, "date-clear");
    assert!(!key(cx).limited());
}

#[gpui_kit::test]
fn the_gear_opens_settings_with_everything_inside(cx: &mut TestAppContext) {
    use malakt_mahoz::state::CustomizeSection as Section;
    use malakt_mahoz::state::SettingsPage as Page;
    start(cx);
    let (window, view) = open(cx, wide());
    click(cx, window, "open-settings");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Appearance));
    ui(cx, window, |window, _| {
        assert!(window.find(page_nav(Page::Appearance)).visible());
        assert!(window.find(("preset", 0usize)).visible());
        assert!(unseen(window, "person-add"));
        assert!(unseen(window, "new-window"));
    });

    click(cx, window, page_nav(Page::People));
    ui(cx, window, |window, _| {
        assert!(window.find("person-add").visible());
        assert!(unseen(window, ("preset", 0usize)));
    });
    cx.update(|cx| {
        let view = view.read(cx);
        assert!(view.appearance_pinned);
        assert_eq!(view.appearance_section, Section::People);
    });
    click(cx, window, page_nav(Page::Keys));
    assert!(visible(cx, window, "keys-open"));

    click(cx, window, page_nav(Page::Appearance));
    ui(cx, window, |window, cx| {
        assert!(window.find(("preset", 0usize)).visible());
        assert!(window.find("appearance-preview").visible());
        tap(window, section_nav(Section::Display), cx)
    });
    cx.update(|cx| assert_eq!(view.read(cx).appearance_section, Section::Display));
    ui(cx, window, |window, _| {
        assert!(unseen(window, ("preset", 0usize)));
    });

    let before = cx.update(|cx| cx.windows().len());
    click(cx, window, page_nav(Page::General));
    click(cx, window, section_nav(Section::Window));
    ui(cx, window, |window, cx| tap(window, "new-window", cx));
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows().len()), before + 1);

    let asked = passkey(cx, Ok(()));
    click(cx, window, page_nav(Page::Security));
    assert!(!found(cx, window, "lock-now"));
    click(cx, window, "lock-passkey");
    assert_eq!(*asked.lock().unwrap(), ["ロックを有効にする"]);
    click(cx, window, "lock-now");
    cx.run_until_parked();
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.modal, Modal::None);
        assert!(!view.unlocked(cx));
    });
}

#[gpui_kit::test]
fn the_preview_stays_with_the_appearance_page(cx: &mut TestAppContext) {
    use malakt_mahoz::state::CustomizeSection as Section;
    use malakt_mahoz::state::SettingsPage as Page;
    start(cx);
    let (window, _) = open(cx, wide());
    click(cx, window, "open-settings");
    let card = |cx: &mut TestAppContext, section: Section| {
        cx.update_window(window, |_, window, _| {
            window
                .find(("settings-card", section.index()))
                .bounds()
                .size
                .width
        })
        .unwrap()
    };

    click(cx, window, page_nav(Page::Appearance));
    assert!(visible(cx, window, "appearance-preview"));
    let beside = card(cx, Section::Theme);

    click(cx, window, page_nav(Page::Tasks));
    assert!(!found(cx, window, "appearance-preview"));
    assert!(card(cx, Section::NewTask) > beside);

    click(cx, window, page_nav(Page::Appearance));
    assert!(visible(cx, window, "appearance-preview"));
    assert_eq!(card(cx, Section::Theme), beside);
    for choice in [
        malakt_mahoz::theme::Choice::Light,
        malakt_mahoz::theme::Choice::Dark,
    ] {
        ui(cx, window, |window, cx| {
            malakt_mahoz::theme::set(choice, window, cx).unwrap()
        });
        round_corners_show_what_is_around(cx, window, &format!("preview {choice:?}"));
    }
}

#[gpui_kit::test]
fn settings_search_spans_pages(cx: &mut TestAppContext) {
    use malakt_mahoz::state::SettingsPage as Page;
    start(cx);
    let (window, view) = open(cx, wide());
    click(cx, window, "open-settings");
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
    click(cx, window, page_nav(Page::Appearance));
    cx.update(|cx| {
        assert_eq!(view.read(cx).inputs.customize_search.read(cx).value(), "");
    });
    ui(cx, window, |window, _| {
        assert!(window.find(("preset", 0usize)).visible());
        assert!(unseen(window, "lock-passkey"));
    });
    click(cx, window, page_nav(Page::Security));
    ui(cx, window, |window, _| {
        assert!(window.find("lock-passkey").visible());
        assert!(unseen(window, ("preset", 0usize)));
    });
}

#[gpui_kit::test]
fn settings_search_finds_the_ai_service_by_the_name_of_a_provider(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    click(cx, window, "open-settings");
    ui(cx, window, |window, _| {
        assert!(window.try_find("ai-service-open").is_none());
    });
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.inputs
                .customize_search
                .update(cx, |s, cx| s.set_value("Ollama", window, cx))
        })
    });
    ui(cx, window, |window, _| {
        assert!(window.find("ai-service-open").visible());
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
    click(cx, window, page_nav(Page::Appearance));
    ui(cx, window, |window, _| {
        assert!(window.find("customize-search").visible());
        assert!(window.find(("preset", 0usize)).visible());
        assert!(window.try_find("appearance-preview").is_none());
        assert!(window
            .try_find(section_nav(malakt_mahoz::state::CustomizeSection::Layout))
            .is_none());
    });
}

#[gpui_kit::test]
fn settings_arrangement_moves_the_section_names_and_is_kept(cx: &mut TestAppContext) {
    use malakt_core::prefs::Arrange;
    start(cx);
    let (window, view) = open(cx, wide());
    click(cx, window, "open-settings");
    let tile = |cx: &mut TestAppContext| {
        let mut x = px(0.);
        ui(cx, window, |window, _| {
            x = window.find(("preset", 0usize)).bounds().origin.x
        });
        x
    };
    let columns = tile(cx);
    let (there, other) = open(cx, wide());
    click(cx, there, "open-settings");
    let tile_there = |cx: &mut TestAppContext| {
        let mut x = px(0.);
        ui(cx, there, |window, _| {
            x = window.find(("preset", 0usize)).bounds().origin.x
        });
        x
    };
    let columns_there = tile_there(cx);
    let search = |cx: &mut TestAppContext, text: &'static str| {
        ui(cx, window, |window, cx| {
            view.update(cx, |v, cx| {
                v.inputs
                    .customize_search
                    .update(cx, |s, cx| s.set_value(text, window, cx))
            })
        })
    };
    search(cx, "設定の並べ方");
    click(cx, window, ("settings-arrange", 1usize));
    cx.update(|cx| assert_eq!(view.read(cx).settings_arrange, Arrange::Stacked));
    assert_eq!(
        store(cx, |s| s.setting("settings.arrange").unwrap()).as_deref(),
        Some("stacked")
    );
    search(cx, "");
    assert!(tile(cx) < columns);
    cx.update(|cx| assert_eq!(other.read(cx).settings_arrange, Arrange::Stacked));
    assert!(tile_there(cx) < columns_there);
    cx.simulate_keystrokes(there, "escape");
    click(cx, there, "open-settings");
    assert!(tile_there(cx) < columns_there);
    assert_eq!(
        store(cx, |s| s.setting("settings.arrange").unwrap()).as_deref(),
        Some("stacked")
    );
    search(cx, "設定の並べ方");
    click(cx, window, ("settings-arrange", Arrange::Rows as usize));
    assert_eq!(
        store(cx, |s| s.setting("settings.arrange").unwrap()).as_deref(),
        Some("rows")
    );
    cx.update(|cx| assert_eq!(other.read(cx).settings_arrange, Arrange::Rows));
    let (again, reopened) = open(cx, wide());
    click(cx, again, "open-settings");
    cx.update(|cx| assert_eq!(reopened.read(cx).settings_arrange, Arrange::Rows));
    cx.simulate_keystrokes(there, "escape");
    click(cx, there, "open-settings");
    assert_eq!(
        store(cx, |s| s.setting("settings.arrange").unwrap()).as_deref(),
        Some("rows")
    );
    click(cx, window, ("settings-arrange", 0usize));
    assert_eq!(store(cx, |s| s.setting("settings.arrange").unwrap()), None);
    search(cx, "");
    assert_eq!(tile(cx), columns);
    assert_eq!(tile_there(cx), columns_there);
}

#[gpui_kit::test]
fn settings_details_stay_folded_until_opened(cx: &mut TestAppContext) {
    use malakt_mahoz::state::CustomizeSection as Section;
    start(cx);
    let (window, view) = open(cx, wide());
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.set_settings_arrange(malakt_core::prefs::Arrange::Fold, cx)
        })
    });
    click(cx, window, "open-settings");
    click(cx, window, section_page(Section::Look));
    click(cx, window, section_nav(Section::Look));
    let more = ("settings-more", Section::Look.index());
    ui(cx, window, |window, _| {
        assert!(window.find(more).visible());
    });
    click(cx, window, more);
    cx.update(|cx| assert!(view.read(cx).unfolded.contains(&Section::Look)));
    click(cx, window, more);
    cx.update(|cx| assert!(view.read(cx).unfolded.is_empty()));
}

#[gpui_kit::test]
fn settings_lists_open_over_the_settings_and_close_one_at_a_time(cx: &mut TestAppContext) {
    use malakt_mahoz::state::CustomizeSection as Section;
    start(cx);
    let (window, view) = open(cx, wide());
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.set_settings_arrange(malakt_core::prefs::Arrange::Rows, cx)
        })
    });
    click(cx, window, "open-settings");
    click(cx, window, section_page(Section::AiBots));
    click(cx, window, section_nav(Section::AiBots));
    let bots = ("settings-list", 0usize);
    ui(cx, window, |window, _| {
        assert!(window.try_find("ai-bots").is_none());
    });
    click(cx, window, bots);
    ui(cx, window, |window, _| {
        assert!(window.find("ai-bots").visible());
    });
    press(cx, window, "escape");
    ui(cx, window, |window, _| {
        assert!(window.try_find("ai-bots").is_none());
    });
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Appearance));
    press(cx, window, "escape");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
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
    click(cx, window, "open-settings");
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

    click(cx, window, "dialog-close");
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
    click(cx, window, "open-settings");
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

    click(cx, window, "dialog-close");
    for _ in 0..3 {
        next_frame_after(cx, window, 300);
        assert!(found(cx, window, "dialog-closing"));
    }
    for _ in 0..10 {
        next_frame_after(cx, window, 300);
    }
    assert!(!found(cx, window, "dialog-closing"));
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
                    let draft = malakt_core::TaskDraft::titled(title);
                    v.write(cx, |s| Ok(s.create_task(None, &draft)?.id))
                        .unwrap()
                })
                .collect()
        })
    });
    click(cx, window, "nav-all");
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
        &|window, cx| tap(window, "close-panel", cx),
        &|window, cx| strike(window, "escape", cx),
        &|_, cx| view.update(cx, |v, cx| v.go(Nav::Home, cx)),
    ];
    for close in close_ways {
        open_task(cx, &ids[0]);
        settle(cx);
        assert!(!closing(cx));
        act(cx, close);
        cx.update(|cx| assert!(view.read(cx).detail.is_none()));
        assert!(closing(cx));
        act(cx, &|window, cx| tap(window, "ticket-open", cx));
        cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
        settle(cx);
        assert!(!closing(cx));
        click(cx, window, "nav-all");
    }

    open_task(cx, &ids[0]);
    settle(cx);
    act(cx, &|window, cx| tap(window, "close-panel", cx));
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
    click(cx, window, "font-open");
    cx.update(|cx| assert_eq!(view.read(cx).sub_modal, Some(SubModal::Font)));
    cx.update(|cx| view.update(cx, |v, _| v.motion = true));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(250));
    ui(cx, window, |_, _| {});

    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        strike(window, "escape", cx);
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
    let id = write_in(cx, &view, |s| {
        let me = s.create_person("自分", true)?;
        let phj6yuzl = s.create_person("zcqb7stw", false)?;
        let draft = malakt_core::TaskDraft {
            title: "うだこの書生".into(),
            assignee_ids: vec![me.id, phj6yuzl.id],
            ..Default::default()
        };
        Ok(s.create_task(None, &draft)?.id)
    })
    .unwrap();
    click(cx, window, "nav-all");
    click(cx, window, ("title", 0usize));
    click(cx, window, "ticket-open");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Ticket(id.clone())));
    click(cx, window, ("ticket-who", 1usize));
    click(cx, window, "ticket-issue");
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
    click(cx, window, "dialog-close");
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

    click(cx, window, "ws-settings");
    click(cx, window, ("def-as", 0usize));
    click(cx, window, "ws-settings-save");
    let saved = store(cx, |s| s.task_defaults(&ws).unwrap());
    assert_eq!(saved.assignee_ids, [me[0].id.clone()]);

    click(cx, window, ("ws-more", 0usize));
    press(cx, window, "down");
    press(cx, window, "enter");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::WorkspaceIcon(ws.clone())));
    click(cx, window, ("ws-icon", 13usize));
    click(cx, window, ("ws-color", 2usize));
    let saved = store(cx, |s| s.workspace(&ws).unwrap());
    assert_eq!(saved.icon.as_deref(), Some("rocket"));
    assert_eq!(saved.color.as_deref(), Some("orange"));
    click(cx, window, ("ws-color", 0usize));
    let saved = store(cx, |s| s.workspace(&ws).unwrap());
    assert_eq!(saved.icon.as_deref(), Some("rocket"));
    assert_eq!(saved.color, None);
    press(cx, window, "escape");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
}

#[gpui_kit::test]
fn quick_add_row_takes_status_and_priority(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, win(1280., 800.));
    click(cx, window, "nav-all");

    click(cx, window, "quick-priority");
    press_keys(cx, window, &["down", "enter"]);
    click(cx, window, "quick-status");
    press_keys(cx, window, &["down", "down", "enter"]);
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.quick.priority, 1);
        assert_eq!(view.quick.status, Status::InProcess);
    });

    click_input_press(cx, window, "quick-add", "まだ無いどこで", "enter");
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
    click(cx, window, "nav-all");
    let me = cx.update(|cx| {
        let people = db::shared(cx).read(cx).store.people().unwrap();
        people.into_iter().find(|p| p.is_self).unwrap().id
    });
    cx.update(|cx| assert_eq!(view.read(cx).quick.assignee_ids, vec![me.clone()]));

    click_input_press(cx, window, "quick-add", "食うという話で", "enter");
    assert_eq!(all_tasks(cx)[0].assignee_ids, vec![me.clone()]);

    click(cx, window, "quick-assignee");
    press_keys(cx, window, &["down", "enter"]);
    click(cx, window, "quick-status");
    press_keys(cx, window, &["down", "down", "enter"]);
    click_input_press(cx, window, "quick-add", "まだ無いどこで", "enter");
    let task = all_tasks(cx)
        .into_iter()
        .find(|t| t.title == "まだ無いどこで")
        .unwrap();
    assert!(task.assignee_ids.is_empty());
    assert_eq!(task.status, Status::InProcess);

    let (again, view) = open(cx, win(1280., 800.));
    click(cx, again, "nav-all");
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
    quick_add(cx, window, "ら別段恐ろ");
    click(cx, window, ("title", 0usize));

    click(cx, window, "detail-title");
    ui(cx, window, |window, cx| {
        assert_eq!(window.find("title-input").value(), Some("ら別段恐ろ"));
        type_text(window, "しい", cx);
        strike(window, "enter", cx);
    });
    assert_eq!(all_tasks(cx)[0].title, "ら別段恐ろしい");
    assert!(cx.update(|cx| view.read(cx).editing.is_none()));

    click(cx, window, "detail-title");
    input_and_press(cx, window, "も", "escape");
    assert_eq!(all_tasks(cx)[0].title, "ら別段恐ろしい");
    assert!(cx.update(|cx| view.read(cx).editing.is_none()));
}

#[gpui_kit::test]
fn categories_are_removed_only_by_their_x(cx: &mut TestAppContext) {
    start(cx);
    let (window, _view) = open(cx, wide());
    quick_add(cx, window, "て煮て食うとい");
    click(cx, window, ("title", 0usize));
    let categories = |cx: &mut TestAppContext| all_tasks(cx)[0].categories.clone();
    for name in ["PR", "会場"] {
        click(cx, window, "category-input");
        input_and_press(cx, window, name, "enter");
    }
    assert_eq!(categories(cx), ["PR", "会場"]);

    click(cx, window, ("p-cat", 0usize));
    assert_eq!(categories(cx), ["PR", "会場"]);

    click(cx, window, ("p-cat-remove", 0usize));
    assert_eq!(categories(cx), ["会場"]);
    assert!(visible(cx, window, ("p-cat", 0usize)));
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| assert!(db.store.undo().unwrap()));
    });
    assert_eq!(categories(cx), ["PR", "会場"]);
}

#[gpui_kit::test]
fn urls_are_added_and_removed_under_the_title(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    quick_add(cx, window, "て煮て食うとい");
    click(cx, window, ("title", 0usize));
    let urls = |cx: &mut TestAppContext| all_tasks(cx)[0].urls.clone();

    click(cx, window, "url-add");
    ui(cx, window, |window, cx| {
        type_text(
            window,
            "github.com/v45vilpg/app/pull/7 https://ij8nrifm.example/map",
            cx,
        );
        strike(window, "enter", cx);
    });
    assert_eq!(
        urls(cx),
        [
            "https://github.com/v45vilpg/app/pull/7",
            "https://ij8nrifm.example/map"
        ]
    );
    assert!(cx.update(|cx| view.read(cx).editing.is_none()));
    assert!(visible(cx, window, ("task-url", 1usize)));

    click(cx, window, "url-add");
    input_and_press(cx, window, "メモ", "enter");
    assert_eq!(urls(cx).len(), 2);
    cx.update(|cx| {
        let view = view.read(cx);
        assert!(view.error.as_ref().is_some_and(|e| e.contains("「メモ」")));
        assert_eq!(view.editing, Some(malakt_mahoz::state::Editing::Url));
    });
    press(cx, window, "escape");
    assert!(cx.update(|cx| view.read(cx).editing.is_none()));
    assert_eq!(urls(cx).len(), 2);

    click(cx, window, ("task-url-remove", 0usize));
    assert_eq!(urls(cx), ["https://ij8nrifm.example/map"]);
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| assert!(db.store.undo().unwrap()));
    });
    assert_eq!(urls(cx).len(), 2);
}

struct DuePicker {
    window: AnyWindowHandle,
    view: Entity<MainView>,
}

impl DuePicker {
    fn new(cx: &mut TestAppContext, due: Option<&str>) -> Self {
        start(cx);
        cx.update(|cx| malakt_mahoz::theme::set_overlay(false, cx).unwrap());
        let (window, view) = open(cx, wide());
        let draft = malakt_core::TaskDraft {
            title: "の掌に載せ".into(),
            due: due.map(str::to_owned),
            ..Default::default()
        };
        write_in(cx, &view, |s| s.create_task(None, &draft)).unwrap();
        click(cx, window, "nav-all");
        click(cx, window, ("title", 0usize));
        Self { window, view }
    }

    fn due(&self, cx: &mut TestAppContext) -> Option<String> {
        all_tasks(cx)[0].due.clone()
    }

    fn start(&self, cx: &mut TestAppContext) -> Option<String> {
        all_tasks(cx)[0].start.clone()
    }

    fn is_open(&self, cx: &mut TestAppContext) -> bool {
        cx.update(|cx| self.view.read(cx).date_pick.is_some())
    }

    fn shown(&self, cx: &mut TestAppContext) -> (String, String) {
        cx.update(|cx| {
            let inputs = &self.view.read(cx).inputs;
            (
                inputs.pick_date.read(cx).value().to_string(),
                inputs.pick_time.read(cx).value().to_string(),
            )
        })
    }

    fn click(&self, cx: &mut TestAppContext, id: impl Into<gpui_kit::ElementId>) {
        click(cx, self.window, id);
    }

    fn type_in(&self, cx: &mut TestAppContext, id: &'static str, text: &str) {
        act(cx, self.window, |window, cx| {
            tap(window, id, cx);
            strike(window, "secondary-a", cx);
            strike(window, "backspace", cx);
            type_text(window, text, cx);
            strike(window, "enter", cx);
        });
    }
}

fn day_with_slashes(date: &str) -> String {
    use chrono::{Datelike, NaiveDate};
    let d = NaiveDate::parse_from_str(date, "%Y-%m-%d").unwrap();
    format!("{}/{}/{}", d.year(), d.month(), d.day())
}

fn tomorrow() -> String {
    malakt_core::view::add_days(&malakt_core::view::today(), 1)
}

#[gpui_kit::test]
fn due_picker_takes_spellings(cx: &mut TestAppContext) {
    let p = DuePicker::new(cx, None);
    let tomorrow = tomorrow();
    p.click(cx, "due-value");
    assert!(p.is_open(cx));
    p.type_in(cx, "pick-date-input", "明日");
    assert_eq!(p.due(cx), Some(tomorrow.clone()));
    assert!(!p.is_open(cx));

    p.click(cx, "due-value");
    assert_eq!(p.shown(cx), (day_with_slashes(&tomorrow), String::new()));
    p.type_in(cx, "pick-time-input", "14時");
    assert_eq!(p.due(cx), Some(format!("{tomorrow} 14:00")));

    p.click(cx, "due-value");
    p.type_in(cx, "pick-date-input", "2027/1/5 午後3時半");
    assert_eq!(p.due(cx).as_deref(), Some("2027-01-05 15:30"));

    p.click(cx, "due-value");
    p.type_in(cx, "pick-time-input", "25時");
    assert!(p.is_open(cx));
    assert_eq!(p.due(cx).as_deref(), Some("2027-01-05 15:30"));
    press(cx, p.window, "escape");
    assert!(!p.is_open(cx));
    assert_eq!(p.due(cx).as_deref(), Some("2027-01-05 15:30"));
}

#[gpui_kit::test]
fn due_picker_takes_chips_and_days_of_the_calendar(cx: &mut TestAppContext) {
    use chrono::{Datelike, NaiveDate};
    let p = DuePicker::new(cx, Some("2099-01-05 15:30"));
    let tomorrow = tomorrow();
    p.click(cx, "due-value");
    p.click(cx, ("time-chip", 4usize));
    assert_eq!(p.due(cx).as_deref(), Some("2099-01-05"));
    p.click(cx, ("time-chip", 0usize));
    assert_eq!(p.due(cx).as_deref(), Some("2099-01-05 09:00"));
    p.click(cx, ("date-chip", 1usize));
    assert_eq!(p.due(cx), Some(format!("{tomorrow} 09:00")));
    assert!(p.is_open(cx));
    assert_eq!(
        p.shown(cx),
        (day_with_slashes(&tomorrow), "09:00".to_owned())
    );
    p.click(cx, ("date-chip", 1usize));
    assert!(!p.is_open(cx));

    p.click(cx, "due-value");
    p.click(cx, "date-next");
    let (year, month) = cx.update(|cx| p.view.read(cx).date_pick.as_ref().unwrap().month);
    let first = NaiveDate::from_ymd_opt(year, month, 1).unwrap();
    ui(cx, p.window, |window, cx| {
        tap(window, ("date-day", first.num_days_from_ce() as usize), cx)
    });
    assert_eq!(
        p.due(cx),
        Some(format!("{} 09:00", first.format("%Y-%m-%d")))
    );

    press_keys(cx, p.window, &["right", "enter"]);
    let second = first.succ_opt().unwrap();
    assert_eq!(
        p.due(cx),
        Some(format!("{} 09:00", second.format("%Y-%m-%d")))
    );

    p.click(cx, "date-clear");
    assert_eq!(p.due(cx), None);
    assert!(!p.is_open(cx));
}

#[gpui_kit::test]
fn due_picker_takes_the_start_and_shows_the_span(cx: &mut TestAppContext) {
    use malakt_core::view::today;
    let p = DuePicker::new(cx, None);
    let tomorrow = tomorrow();
    p.click(cx, "start-value");
    p.type_in(cx, "pick-date-input", "20990104 10時");
    assert_eq!(p.start(cx).as_deref(), Some("2099-01-04 10:00"));

    p.click(cx, "start-value");
    p.click(cx, ("date-chip", 1usize));
    assert_eq!(p.start(cx), Some(format!("{tomorrow} 10:00")));
    ui(cx, p.window, |window, cx| {
        tap(window, "pick-time-input", cx);
        strike(window, "secondary-a", cx);
        strike(window, "backspace", cx);
        type_text(window, "17時", cx);
    });
    ui(cx, p.window, |window, cx| {
        tap(window, ("title", 0usize), cx)
    });
    assert_eq!(p.start(cx), Some(format!("{tomorrow} 17:00")));
    assert!(!p.is_open(cx));

    p.click(cx, "due-value");
    p.type_in(cx, "pick-date-input", "明日 18時");
    let day = malakt_core::view::format_date(&tomorrow, &today());
    cx.update(|cx| {
        let task = &p.view.read(cx).tasks[0];
        assert_eq!(
            malakt_core::view::format_span(
                task.start.as_deref(),
                task.due.as_deref().unwrap(),
                &today()
            ),
            format!("{day} 17:00–18:00")
        );
    });

    ui(cx, p.window, |window, cx| tap(window, ("due", 0usize), cx));
    assert!(p.is_open(cx));
    p.click(cx, ("date-chip", 0usize));
    assert_eq!(p.due(cx), Some(format!("{} 18:00", today())));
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

    click(cx, window, ("theme", 1usize));
    let (dark, dark_bg) = look(cx);
    assert!(dark);
    assert_eq!(saved(cx).as_deref(), Some("dark"));

    click(cx, window, ("theme", 0usize));
    let (dark, light_bg) = look(cx);
    assert!(!dark);
    assert_ne!(dark_bg, light_bg);
    assert_eq!(saved(cx).as_deref(), Some("light"));

    click(cx, window, ("theme", 1usize));
    assert_eq!(look(cx), (true, dark_bg));
    click(cx, window, ("theme", 2usize));
    assert_eq!(saved(cx).as_deref(), Some("system"));
}

#[gpui_kit::test]
fn fonts_are_chosen_in_settings(cx: &mut TestAppContext) {
    use gpui_kit::component::ActiveTheme;
    use malakt_mahoz::state::SubModal;
    start(cx);
    let (window, view) = open(cx, wide());
    let saved = |cx: &mut TestAppContext, key: &str| store(cx, |s| s.setting(key).unwrap());
    let font = |cx: &mut TestAppContext| cx.update(|cx| cx.theme().font_family.to_string());
    assert_eq!(font(cx), "LINE Seed JP");

    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_appearance(window, cx))
    });
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.show_appearance_section(malakt_mahoz::state::CustomizeSection::Look, window, cx)
        })
    });
    click(cx, window, "font-open");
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
            type_text(window, text, cx);
        })
    };

    search(cx, "serif");
    ui(cx, window, |window, cx| {
        assert!(window.try_find(("font", 1usize)).is_none());
        tap(window, ("font", 0usize), cx)
    });
    assert_eq!(chain(cx), ["LINE Seed JP", "Noto Serif"]);
    assert_eq!(
        saved(cx, "font.families").as_deref(),
        Some(r#"["LINE Seed JP","Noto Serif"]"#)
    );
    assert_eq!(font(cx), "LINE Seed JP");
    search(cx, "sans");
    click(cx, window, ("font", 0usize));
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

    click(cx, window, ("font-remove", 0usize));
    assert_eq!(chain(cx), ["LINE Seed JP", "Noto Serif"]);
    search(cx, "serif");
    click(cx, window, ("font", 0usize));
    assert_eq!(chain(cx), ["LINE Seed JP"]);
    assert_eq!(saved(cx, "font.families"), None);
    assert!(!found(cx, window, ("font-remove", 0usize)));
    search(cx, "serif");
    click(cx, window, ("font", 0usize));
    click(cx, window, ("font-remove", 0usize));
    assert_eq!(chain(cx), ["Noto Serif"]);
    assert_eq!(font(cx), "Noto Serif");
    assert_eq!(
        saved(cx, "font.families").as_deref(),
        Some(r#"["Noto Serif"]"#)
    );

    press(cx, window, "escape");
    assert!(cx.update(|cx| {
        let v = view.read(cx);
        v.sub_modal.is_none() && v.modal == Modal::Appearance
    }));
    press(cx, window, "escape");
    assert!(cx.update(|cx| view.read(cx).modal == Modal::None));
}

#[gpui_kit::test]
fn colors_are_chosen_in_settings_and_all_go_back_with_the_font(cx: &mut TestAppContext) {
    use gpui_kit::component::{ActiveTheme, Theme};
    use malakt_mahoz::theme::{self, Color, Slot};
    start(cx);
    let (window, view) = open(cx, wide());
    let saved = |cx: &mut TestAppContext, key: &str| store(cx, |s| s.setting(key).unwrap());
    let font = |cx: &mut TestAppContext| cx.update(|cx| cx.theme().font_family.to_string());
    let stock = cx.update(|cx| (cx.theme().primary, cx.theme().background));
    write_in(cx, &view, |s| {
        s.set_setting("font.families", Some(r#"["Noto Serif"]"#))
    })
    .unwrap();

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
        click(cx, window, ("color-open", slot));
        assert!(cx.update(|cx| view.read(cx).color_pickers[slot].read(cx).is_open()));
        ui(cx, window, |window, cx| {
            let picker = view.read(cx).color_pickers[slot].clone();
            picker.update(cx, |p, cx| {
                p.select_color(theme::hsla_of(color), window, cx)
            });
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
    let hex = |color: gpui_kit::Hsla| theme::color_of(color).hex();
    ui(cx, window, |window, cx| {
        theme::set(theme::Choice::Light, window, cx).unwrap()
    });
    let light = cx.update(|cx| (cx.theme().primary, cx.theme().background));
    let page = "artifact://a01q7xk2mvp/";
    assert_eq!(page_tone::of_page(page), Some(Tone::Light));
    assert_eq!(page_tone::of_page("https://q7xk2mvp.example/"), None);
    assert_eq!(hex(light.0), "#1d4ed8");
    assert_eq!(hex(light.1), "#fdf6e3");
    ui(cx, window, |window, cx| {
        theme::set(theme::Choice::Dark, window, cx).unwrap()
    });
    let dark = cx.update(|cx| (cx.theme().primary, cx.theme().background));
    assert_eq!(page_tone::of_page(page), Some(Tone::Dark));
    ui(cx, window, |window, cx| {
        theme::set(theme::Choice::System, window, cx).unwrap()
    });
    assert_eq!(page_tone::of_page(page), None);
    assert_eq!(page_tone::device_dark(), Some(false));
    ui(cx, window, |window, cx| {
        theme::set(theme::Choice::Dark, window, cx).unwrap()
    });
    assert_eq!(hex(dark.1), "#002b36");
    assert_ne!(dark.0, light.0);

    cx.update(|cx| {
        Theme::global_mut(cx).font_family = "x".into();
        theme::init(cx);
    });
    assert_eq!(font(cx), "Noto Serif");
    assert_eq!(hex(cx.update(|cx| cx.theme().background)), "#002b36");

    for id in ["font-reset", "accent-reset", "light-reset", "dark-reset"] {
        click(cx, window, id);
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
            type_text(window, text, cx);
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
    click(cx, window, "mono-font-open");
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
    click(cx, window, ("font", 0usize));
    assert_eq!(chain(cx), [stock.as_str(), SYMBOL_FONT, "Sarasa Mono SC"]);
    assert!(saved(cx).is_some());
    assert_eq!(
        cx.update(|cx| view.read(cx).font_list(false, cx)),
        ["LINE Seed JP"]
    );
    click(cx, window, ("font-remove", 2usize));
    assert_eq!(saved(cx), None);
    click(cx, window, ("font-remove", 0usize));
    assert_eq!(chain(cx), [SYMBOL_FONT]);
    assert_eq!(
        cx.update(|cx| cx.theme().mono_font_family.to_string()),
        SYMBOL_FONT
    );
    press(cx, window, "escape");
    click(cx, window, "mono-font-reset");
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
    let primary =
        |cx: &mut TestAppContext| cx.update(|cx| theme::color_of(cx.theme().primary).hex());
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
        tap(window, "scene-open", cx)
    });
    assert_eq!(
        cx.update(|cx| view.read(cx).sub_modal),
        Some(SubModal::Scene)
    );
    click(cx, window, ("scene", 1usize));
    assert_eq!(saved(cx, "scene").as_deref(), Some("sky"));
    assert!(cx.update(|cx| theme::backdrop(cx).is_some()));
    assert_eq!(primary(cx), "#1f6fd0");
    press(cx, window, "escape");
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
    click(cx, window, "blur-slider");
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
    click(cx, window, "accent-reset");
    assert_eq!(primary(cx), "#1f6fd0");

    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.show_appearance_section(malakt_mahoz::state::CustomizeSection::Display, window, cx)
        })
    });
    ui(cx, window, |window, cx| {
        assert!(window.try_find(("col-head", 0usize)).is_some());
        tap(window, "cards-switch", cx)
    });
    assert_eq!(saved(cx, "list.cards").as_deref(), Some("1"));
    assert!(!found(cx, window, ("col-head", 0usize)));

    let place = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, _| {
            ["cards-switch", "float-switch"].map(|id| window.find(id).bounds())
        })
        .unwrap()
    };
    let bar_centers = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, _| {
            [
                window.find("toggle-sidebar").bounds(),
                window.find(("theme", 0usize)).bounds(),
                window.find("pane-split").bounds(),
                window.find("header-lock").bounds(),
                window.find("open-notices").bounds(),
                window.find("open-settings").bounds(),
            ]
            .map(|bounds| bounds.center().y)
        })
        .unwrap()
    };
    let home_room = |cx: &mut TestAppContext, gap: f32| {
        cx.update_window(window, |_, window, _| {
            let side = window.find("sidebar").bounds();
            let home = window.find("nav-home").bounds();
            [
                home.top() - side.top() - px(gap / 2.),
                side.right() - home.right() - px(gap / 2.),
                home.left() - side.left() - px(gap),
            ]
            .map(f32::from)
        })
        .unwrap()
    };
    let flat = place(cx);
    let flat_room = home_room(cx, 0.);
    let centers = bar_centers(cx);
    assert!(centers.iter().all(|y| *y == centers[0]), "{centers:?}");
    click(cx, window, "float-switch");
    assert_eq!(saved(cx, "panels.float").as_deref(), Some("1"));
    assert!(cx.update(|cx| theme::floating(cx)));
    assert_eq!(place(cx), flat);
    let card_room = home_room(cx, 8. * malakt_mahoz::UI_SCALE);
    for (card, flat) in card_room.into_iter().zip(flat_room) {
        assert!(card >= flat - 0.5, "{card_room:?} {flat_room:?}");
    }
    let centers = bar_centers(cx);
    assert!(centers.iter().all(|y| *y == centers[0]), "{centers:?}");
    click(cx, window, "float-switch");
    assert_eq!(saved(cx, "panels.float"), None);
    click(cx, window, "float-switch");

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
    click(cx, window, "scene-reset");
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
    let hex = |color: gpui_kit::Hsla| theme::color_of(color).hex();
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

    click(cx, window, ("preset", 2usize));
    assert_eq!(saved(cx, "scene").as_deref(), Some("forest"));
    assert_eq!(saved(cx, "theme").as_deref(), Some("dark"));
    assert_eq!(saved(cx, "panels.float").as_deref(), Some("1"));
    assert_eq!(saved(cx, "scene.clear").as_deref(), Some("45"));
    assert!(cx.update(|cx| cx.theme().is_dark() && theme::backdrop(cx).is_some()));
    assert!(cx.update(|cx| (theme::backdrop(cx).unwrap().alpha - 0.55).abs() < 0.001));
    assert!(cx.update(|cx| Preset::recommended()[2].same_look(&theme::current("", cx))));

    let sakura = stock.iter().position(|n| n == "さくら").unwrap();
    click(cx, window, ("preset", sakura));
    assert_eq!(saved(cx, "scene"), None);
    assert_eq!(saved(cx, "theme").as_deref(), Some("light"));
    assert_eq!(saved(cx, "panels.float"), None);
    assert!(cx.update(|cx| theme::backdrop(cx).is_none()));
    assert_eq!(hex(cx.update(|cx| cx.theme().background)), "#fdf1f5");
    assert_eq!(hex(cx.update(|cx| cx.theme().primary)), "#c2477a");

    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.set_cards(true, cx));
        tap(window, "preset-save", cx)
    });
    assert_eq!(
        cx.update(|cx| view.read(cx).preset_naming),
        Some(0),
        "だかフワフワした感じがあったばか"
    );
    input(cx, window, "えて煮て食");
    press(cx, window, "enter");
    let own = cx.update(|cx| theme::own_presets(cx).unwrap());
    assert_eq!(own.len(), 1);
    assert_eq!(own[0].name, "えて煮て食");
    assert!(own[0].cards && own[0].mode == Some(Choice::Light));
    assert_eq!(own[0].look.accent, Color::parse("#c2477a"));

    click(cx, window, ("preset", 0usize));
    assert_eq!(saved(cx, "color.accent"), None);
    assert_eq!(saved(cx, "list.cards"), None);
    assert_eq!(hex(cx.update(|cx| cx.theme().primary)), "#86600f");
    click(cx, window, ("own-preset", 0usize));
    assert_eq!(saved(cx, "list.cards").as_deref(), Some("1"));
    assert_eq!(hex(cx.update(|cx| cx.theme().background)), "#fdf1f5");

    click(cx, window, ("own-preset-name", 0usize));
    input(cx, window, "x");
    press(cx, window, "escape");
    assert!(cx.update(|cx| {
        let v = view.read(cx);
        v.preset_naming.is_none() && v.modal == Modal::Appearance
    }));
    assert_eq!(
        cx.update(|cx| theme::own_presets(cx).unwrap()[0].name.clone()),
        "えて煮て食"
    );

    press(cx, window, "escape");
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
        error.starts_with(&theme::unusable("海", "")) && error.contains("海.png"),
        "{error}"
    );
    assert_eq!(saved(cx, "scene"), None);

    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.show_appearance_section(malakt_mahoz::state::CustomizeSection::Theme, window, cx)
        })
    });
    click(cx, window, ("own-preset-delete", 0usize));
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
        click(cx, window, ("layout", ix));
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
    click(cx, window, ("preset", 1usize));
    assert_eq!(saved(cx, "panel.overlay").as_deref(), Some("0"));
    click(cx, window, ("preset", 0usize));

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
    press(cx, window, "escape");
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

    input(cx, window, "行の間隔");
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
    click(cx, window, page_nav(Page::Ai));
    assert!(cx.update(|cx| {
        let v = view.read(cx);
        v.appearance_section.page() == Page::Ai
            && v.inputs.customize_search.read(cx).value().is_empty()
    }));
    click(cx, window, section_nav(CustomizeSection::AiBehavior));
    ui(cx, window, |window, _| {
        assert!(window.try_find("shell-choice").is_some());
        assert!(Page::ALL.iter().all(|p| page(window, *p)));
    });

    input(cx, window, "色");
    press(cx, window, "escape");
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
    click(cx, window, ("density", 2usize));
    assert_eq!(saved(cx, "density").as_deref(), Some("compact"));
    let compact = row(cx);
    assert!(compact < standard, "{compact:?} {standard:?}");
    click(cx, window, ("density", 0usize));
    assert_eq!(saved(cx, "density").as_deref(), Some("roomy"));
    assert!(row(cx) > standard);
    click(cx, window, ("density", 1usize));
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
            view.update(cx, |v, cx| {
                v.show_appearance_section(malakt_mahoz::state::CustomizeSection::Theme, window, cx)
            })
        });
        click(cx, window, ("preset", editor));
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

    click(cx, window, ("preset", 0usize));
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
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.show_appearance_section(malakt_mahoz::state::CustomizeSection::Theme, window, cx)
        })
    });
    let presets = Preset::recommended();
    let pick = |cx: &mut TestAppContext, name: &str| {
        let ix = presets.iter().position(|p| p.name == name).unwrap();
        click(cx, window, ("preset", ix));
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
        click(cx, window, ("feel", ix));
        assert_eq!(saved(cx).as_deref(), Some(key));
        assert_eq!(feel(cx), Feel::ALL[ix]);
    }
    click(cx, window, ("feel", 0usize));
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
    click(cx, window, ("ws-more", 0usize));
    press(cx, window, "down");
    press(cx, window, "enter");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::WorkspaceIcon(ws.clone())));

    click_input(cx, window, "icon-search", "plane-takeoff");
    click(cx, window, ("ws-icon", 0usize));
    let saved = store(cx, |s| s.workspace(&ws).unwrap());
    assert_eq!(saved.icon.as_deref(), Some("plane-takeoff"));

    act(cx, window, |window, cx| {
        tap(window, "icon-search", cx);
        strike(window, "secondary-a", cx);
        type_text(window, "猫", cx);
    });
    click(cx, window, ("ws-icon", 0usize));
    let saved = store(cx, |s| s.workspace(&ws).unwrap());
    assert_eq!(saved.icon.as_deref(), Some("cat"));

    click(cx, window, ("icon-category", 0usize));
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).icon_category,
            Some(malakt_mahoz::icons::Category::Nature)
        )
    });
    act(cx, window, |window, cx| {
        tap(window, "icon-search", cx);
        strike(window, "secondary-a", cx);
        type_text(window, "ぺんぎん", cx);
    });
    click(cx, window, ("ws-icon", 0usize));
    let saved = store(cx, |s| s.workspace(&ws).unwrap());
    assert_eq!(saved.icon.as_deref(), Some("emoji-penguin"));
    click(cx, window, ("icon-category", 1usize));
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).icon_category,
            Some(malakt_mahoz::icons::Category::Food)
        )
    });
    click(cx, window, ("icon-category", 1usize));
    cx.update(|cx| assert_eq!(view.read(cx).icon_category, None));
    act(cx, window, |window, cx| {
        tap(window, "icon-search", cx);
        strike(window, "secondary-a", cx);
        strike(window, "backspace", cx);
    });
    for (ix, category) in malakt_mahoz::icons::Category::ALL.into_iter().enumerate() {
        click(cx, window, ("icon-category", ix));
        cx.update(|cx| assert_eq!(view.read(cx).icon_category, Some(category)));
        click(cx, window, ("ws-icon", 0usize));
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
    click(cx, window, "toggle-sidebar");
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
        tap(window, "toggle-sidebar", cx);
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
    click(cx, window, ("rail-ws", 0usize));
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.nav, Nav::Workspace(ws.clone()));
        assert!(v.sidebar_hidden);
    });
    click(cx, window, "rail-all");
    cx.update(|cx| assert_eq!(view.read(cx).nav, Nav::All));

    click(cx, window, "toggle-sidebar");
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(400));
    ui(cx, window, |window, _| {
        assert!(window.try_find("rail").is_none());
        assert!(window.try_find("nav-all").is_some());
        assert!(window.try_find("sidebar-resize").is_some());
    });

    click(cx, window, "toggle-sidebar");
    cx.update(|cx| assert!(view.read(cx).sidebar_hidden));
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| v.rename_workspace(ws.clone(), window, cx))
    })
    .unwrap();
    cx.run_until_parked();
    cx.update(|cx| assert!(!view.read(cx).sidebar_hidden));
    assert!(found(cx, window, "workspace-name-input"));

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
    click(cx, window, "tab-others");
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
    quick_add(cx, window, "なかったただ");
    let cells = [
        ("status", Column::Status),
        ("prio", Column::Priority),
        ("assignee", Column::Assignee),
        ("due", Column::Due),
    ];
    let check = |cx: &mut TestAppContext| {
        let mut seen = Vec::new();
        ui(cx, window, |window, _| {
            for (id, column) in cells {
                let head = window.find(("col-head", column as usize)).bounds();
                let button = window.find((id, 0usize)).bounds();
                let value = window.within((id, 0usize)).find("value").bounds();
                assert!(value.left() >= button.left(), "{id}: {value:?} {button:?}");
                assert!(
                    value.right() <= button.right(),
                    "{id}: {value:?} {button:?}"
                );
                seen.push((value.left() - head.left(), head.size.width));
            }
        });
        seen
    };
    let first = check(cx);
    for (ix, (id, column)) in cells.into_iter().enumerate() {
        cx.update(|cx| {
            view.update(cx, |v, cx| {
                v.start_column_resize(column, 0., cx);
                v.drag_column(-100., cx);
                v.finish_column_resize(cx);
            })
        });
        let widened = check(cx);
        assert!(widened[ix].1 > first[ix].1, "{id}: {widened:?} {first:?}");
        assert!(
            (widened[ix].0 - first[ix].0).abs() <= px(1.),
            "{id}: {widened:?} {first:?}"
        );
        cx.update(|cx| view.update(cx, |v, cx| v.reset_column_width(column, cx)));
    }
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.start_column_resize(Column::Assignee, 0., cx);
            v.drag_column(9999., cx);
            v.finish_column_resize(cx);
            let width = v.columns.iter().find(|c| c.column == Column::Assignee);
            assert_eq!(width.unwrap().width, COLUMN_MIN);
        })
    });
    let narrowed = check(cx);
    assert!(
        (narrowed[2].0 - first[2].0).abs() <= px(1.),
        "{narrowed:?} {first:?}"
    );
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
        tap(window, ("caret", 0usize), cx);
    });
    assert!(!found(cx, window, ("ws", 1usize)));
}

#[gpui_kit::test]
fn detail_panel_resizes_and_keeps_its_width(cx: &mut TestAppContext) {
    use malakt_mahoz::state::{PANEL_MAX, PANEL_MIN, PANEL_WIDTH};
    start(cx);
    cx.update(|cx| malakt_mahoz::theme::set_overlay(false, cx).unwrap());
    let scale = malakt_mahoz::UI_SCALE;
    let (window, view) = open(cx, win(1600., 800.));
    quick_add(cx, window, "なかったただ");
    click(cx, window, ("title", 0usize));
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
        tap(window, ("title", 0usize), cx);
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
    quick_add(cx, window, "なかったただ");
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
    click(cx, second, "nav-all");
    assert!(!found(cx, second, head(Column::Assignee)));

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
    click(cx, window, "col-title");
    assert_eq!(sorted(cx), (Sort::Title, false));
    cx.update(|cx| assert_eq!(view.read(cx).column_sorted(None), Some(false)));
    click(cx, window, "col-title");
    assert_eq!(sorted(cx), (Sort::Title, true));
    cx.update(|cx| assert_eq!(view.read(cx).column_sorted(None), Some(true)));
    click(cx, window, "col-title");
    assert_eq!(sorted(cx), (Sort::Title, false));
    let updated = ("col-menu", Column::Updated as usize);
    click(cx, window, updated);
    assert_eq!(sorted(cx), (Sort::Updated, true));
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).column_sorted(Some(Column::Updated)),
            Some(false)
        )
    });
    click(cx, window, updated);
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
    click(cx, window, ("col-menu", Column::Due as usize));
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
    click(cx, window, "nav-all");
    cx.update(|cx| {
        window
            .update(cx, |_, window, cx| {
                view.update(cx, |v, cx| v.open_panel(&first.id, window, cx))
            })
            .unwrap()
    });
    click(cx, window, "copy-link");
    let url = malakt_core::tasklink::url(&first.id);
    let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(copied.as_deref(), Some(url.as_str()));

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
        tap(window, ("task-card", 0usize), cx)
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
    click(cx, window, "nav-all");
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
    click(cx, window, head(Column::Comments));
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!((v.query.sort, v.query.descending), (Sort::Comments, true));
        assert_eq!(v.column_sorted(Some(Column::Comments)), Some(false));
    });
    assert_eq!(order(cx), [quiet.id.clone(), busy.id.clone()]);
    click(cx, window, head(Column::Comments));
    assert_eq!(order(cx), [busy.id.clone(), quiet.id.clone()]);
    click(cx, window, head(Column::LastComment));
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(
            (v.query.sort, v.query.descending),
            (Sort::LastComment, true)
        );
    });
    click(cx, window, head(Column::LastComment));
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
        click(cx, window, (cell, ix));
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
    press(cx, window, "escape");
    assert!(cx.update(|cx| view.read(cx).pane_pick.is_none()));
    let saved = cx.update(|cx| view.read(cx).layout.encode());
    act(cx, Action::Presets);
    click(cx, window, "pane-preset-save");
    assert_eq!(
        cx.update(|cx| view.read(cx).pane_preset_naming.clone()),
        Some("配置 1".to_string()),
        "であるしかしその当時は何という"
    );
    input(cx, window, "作業と確認");
    press(cx, window, "enter");
    cx.update(|cx| {
        let v = view.read(cx);
        assert!(v.pane_preset_naming.is_none());
        assert_eq!(
            v.pane_presets,
            vec![("作業と確認".to_string(), saved.clone())]
        );
    });
    click(cx, window, "pane-preset-save");
    press(cx, window, "escape");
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
    press(cx, window, "escape");
    assert_eq!(cx.update(|cx| view.read(cx).pane_overlay), None);
    act(cx, Action::Presets);

    click(cx, window, ("pane-preset-rename", 0usize));
    input(cx, window, "1 画面");
    press(cx, window, "enter");
    let error = cx.update(|cx| view.read(cx).error.clone()).unwrap();
    assert!(
        error.contains(&malakt_mahoz::panes::name_taken("1 画面")),
        "{error}"
    );
    click(cx, window, ("pane-preset-rename", 0usize));
    input(cx, window, "感じ");
    press(cx, window, "enter");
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
    click(cx, window, ("pane-preset-rename", 0usize));
    input(cx, window, "憶している");
    press(cx, window, "enter");
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).pane_presets,
            vec![
                ("憶している".to_string(), saved.clone()),
                ("AI ャーニャ".to_string(), other.clone()),
            ]
        )
    });
    click(cx, window, ("pane-preset-delete", 1usize));

    click(cx, window, ("pane-preset", 0usize));
    cx.update(|cx| assert_eq!(view.read(cx).layout.panes().len(), 1));
    act(cx, Action::Presets);
    click(cx, window, ("pane-preset-own", 0usize));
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
    click(cx, window, ("pane-preset-delete", 0usize));
    assert!(!found(cx, window, ("pane-preset-own", 0usize)));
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

    assert!(!found(cx, window, ("pane", 0usize)));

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
    click(cx, window, ("pane-bar", 2usize));
    assert_eq!(focus(cx), 2);

    keys(cx, &["shift-k"]);
    assert_eq!((panes(cx), focus(cx)), (vec![0, 2, 1], 2));

    keys(cx, &["z"]);
    cx.update(|cx| assert!(view.read(cx).layout.zoomed()));
    assert!(!found(cx, window, ("pane", 0usize)));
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
        assert!(page.bottom() < top.bottom(), "{page:?} {top:?}");
        assert!(page.bottom() < below.top(), "{page:?} {below:?}");
    });

    click(cx, window, ("pane-title", 0usize));
    for key in ["down", "down", "enter"] {
        press(cx, window, key);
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
    press(cx, window, "escape");
    assert!(!found(cx, window, "pane-pick"));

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
    assert!(visible(cx, window, "pane-pick"));
    for key in ["right", "enter"] {
        press(cx, window, key);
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
        press(cx, window, key);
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
    assert!(visible(cx, moved, "pane-pick"));
    for key in ["right", "enter"] {
        press(cx, moved, key);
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
    press(cx, window, "escape");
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
    click(cx, window, "dialog-close");
}

fn stop_reminders_sync(cx: &mut TestAppContext, window: AnyWindowHandle, view: &Entity<MainView>) {
    click(cx, window, "open-settings");
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.show_appearance_section(malakt_mahoz::state::CustomizeSection::Sync, window, cx)
        })
    });
    click(cx, window, "reminders-remove");
    click(cx, window, "account-remove-yes");
    assert!(!found(cx, window, "reminders-account"));
    click(cx, window, "caldav-add");
    assert!(visible(cx, window, "caldav-pick-reminders"));
    press(cx, window, "escape");
    wait_sub_closed(cx, window);
    click(cx, window, "dialog-close");
}

fn press_in_settings(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    view: &Entity<MainView>,
    section: malakt_mahoz::state::CustomizeSection,
    id: &'static str,
) {
    click(cx, window, "open-settings");
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.show_appearance_section(section, window, cx))
    });
    click(cx, window, id);
    click(cx, window, "dialog-close");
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
                .create_task(None, &malakt_core::TaskDraft::titled("たそうだこ"))
                .unwrap();
        })
    });
    let (window, view) = open(cx, wide());
    cx.run_until_parked();
    pick_sync_provider(cx, window, &view, "caldav-pick-reminders");
    cx.run_until_parked();
    assert!(!store(cx, |s| s.reminders_enabled().unwrap()));
    ui(cx, window, |_, _| {});
    assert_eq!(
        told(cx, &view),
        ["リマインダーへのアクセスが許可されていません"]
    );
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
            check: std::sync::Arc::new(move |wanted: malakt_mahoz::update::Wanted| {
                check_log.lock().unwrap().push(wanted.skipped);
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

fn offers_update(cx: &mut TestAppContext, window: AnyWindowHandle) -> bool {
    click(cx, window, "open-settings");
    let offered = has(cx, window, "settings-update-now");
    click(cx, window, "dialog-close");
    offered
}

#[gpui_kit::test]
fn a_new_version_is_installed_when_the_app_closes(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    assert!(!offers_update(cx, window));
    cx.update(|cx| assert_eq!(malakt_mahoz::update::menu_label(cx), None));

    let root = tempfile::tempdir().unwrap();
    let (checked, installed) = updater(cx, Ok(Some(staged_update(root.path()))), Ok(()));
    assert_eq!(*checked.lock().unwrap(), [None]);
    assert!(offers_update(cx, window));
    assert!(installed.lock().unwrap().is_empty());
    cx.update(malakt_mahoz::update::check_now);
    cx.run_until_parked();
    assert_eq!(checked.lock().unwrap().len(), 2);

    cx.update(malakt_mahoz::update::install_on_quit);
    assert_eq!(*installed.lock().unwrap(), ["0.2.0"]);
    cx.update(malakt_mahoz::update::install_on_quit);
    assert_eq!(installed.lock().unwrap().len(), 1);
    assert!(!offers_update(cx, window));
    cx.update(|cx| assert!(view.read(cx).error.is_none()));
}

#[gpui_kit::test]
fn settings_show_the_version_of_the_app_without_an_updater(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    click(cx, window, "open-settings");
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.show_appearance_section(malakt_mahoz::state::CustomizeSection::Update, window, cx)
        })
    });
    ui(cx, window, |window, _| {
        assert_eq!(
            window.find("app-version").label(),
            Some(env!("CARGO_PKG_VERSION"))
        );
        assert!(unseen(window, "auto-update-switch"));
    });
}

fn an_early_build() -> malakt_mahoz::build_label::Build {
    malakt_mahoz::build_label::Build {
        version: "1.0.20261207".into(),
        commit: Some("0123456789abcdef0123456789abcdef01234567".into()),
        early: Some("1.0.20261208-linux.rc-2".into()),
    }
}

fn an_early_release_page() -> String {
    format!(
        "{}v1.0.20261208-linux.rc-2",
        malakt_mahoz::build_label::RELEASES
    )
}

#[gpui_kit::test]
fn the_version_opens_its_release_on_github(cx: &mut TestAppContext) {
    start(cx);
    cx.update(|cx| cx.set_global(an_early_build()));
    let (window, view) = open(cx, wide());
    click(cx, window, "open-settings");
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.show_appearance_section(malakt_mahoz::state::CustomizeSection::Update, window, cx)
        })
    });
    ui(cx, window, |window, _| {
        assert_eq!(
            window.find("app-version").label(),
            Some("v1.0.20261208-linux.rc-2")
        );
    });
    click(cx, window, "app-version");
    cx.update(|cx| {
        assert_eq!(view.read(cx).modal, Modal::None);
        let terms = malakt_mahoz::term::shared(cx).read(cx);
        assert_eq!(
            terms.active_page().map(|page| page.url.as_str()),
            Some(an_early_release_page().as_str())
        );
    });
}

#[gpui_kit::test]
fn a_right_click_on_the_version_offers_the_link_menu_of_its_release(cx: &mut TestAppContext) {
    start(cx);
    cx.update(|cx| cx.set_global(an_early_build()));
    let (window, _view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        window.click_with_options(
            "sidebar-version",
            gpui_kit::test::ClickOptions::new().with_button(MouseButton::Right),
            cx,
        )
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find_by_label("リンクを開く").is_some());
        assert!(!window
            .find_all_by_label("ワークスペースを追加")
            .into_iter()
            .any(|e| format!("{:?}", e.path()).contains("popup-menu")));
    });
    pick_menu_item(cx, window, "ブラウザで開く");
    assert_eq!(
        cx.opened_url().as_deref(),
        Some(an_early_release_page().as_str())
    );
}

#[gpui_kit::test]
fn the_update_note_stays_over_a_usable_window_until_closed(cx: &mut TestAppContext) {
    use malakt_mahoz::theme::{self, Choice};
    start(cx);
    let (window, view) = open(cx, wide());
    for way in ["update-note-x", "update-note-close", "escape"] {
        cx.update_window(window, |_, _, cx| {
            view.update(cx, |view, cx| view.offer_update_note(None, cx))
        })
        .unwrap();
        ui(cx, window, |window, _| {
            let note = window.find("update-note").bounds();
            let side = window.find("sidebar").bounds();
            assert!(note.size.width > side.size.width);
            assert!(note.size.height > note.size.width);
        });
        click(cx, window, "nav-all");
        assert!(has(cx, window, "update-note"));
        if way == "escape" {
            press(cx, window, way);
        } else {
            click(cx, window, way);
        }
        assert!(!has(cx, window, "update-note"));
        cx.update(|cx| assert_eq!(malakt_mahoz::update::arrived(true, cx), None));
    }
    cx.update_window(window, |_, _, cx| {
        view.update(cx, |view, cx| view.offer_update_note(None, cx))
    })
    .unwrap();
    for choice in [Choice::Light, Choice::Dark] {
        ui(cx, window, |window, cx| {
            theme::set(choice, window, cx).unwrap()
        });
        round_corners_show_what_is_around(cx, window, &format!("update-note {choice:?}"));
    }
}

#[gpui_kit::test]
fn the_bottom_left_of_the_sidebar_shows_the_version(cx: &mut TestAppContext) {
    start(cx);
    let (window, _) = open(cx, wide());
    ui(cx, window, |window, _| {
        let version = window.find("sidebar-version");
        assert_eq!(
            version.label(),
            Some(concat!("v", env!("CARGO_PKG_VERSION")))
        );
        let side = window.find("sidebar").bounds();
        let shown = version.bounds();
        assert!(shown.left() >= side.left() && shown.right() <= side.right());
        assert!(shown.bottom() <= side.bottom());
        assert!(shown.top() >= window.find("bots-fold").bounds().bottom());
    });
}

#[gpui_kit::test]
fn the_sidebar_version_has_the_same_room_above_and_below(cx: &mut TestAppContext) {
    use malakt_mahoz::theme;
    start(cx);
    cx.update(|cx| cx.set_global(an_early_build()));
    let (window, _) = open(cx, wide());
    for floating in [false, true] {
        cx.update(|cx| theme::set_floating(floating, cx).unwrap());
        for scale in [1., 1.25, 1.5] {
            cx.simulate_window_scale(window, scale);
            cx.run_until_parked();
            ui(cx, window, |window, _| {
                let row = window.find("sidebar-version-row").bounds();
                let shown = window.find("sidebar-version").bounds();
                let above = shown.top() - row.top();
                let below = row.bottom() - shown.bottom();
                assert!(
                    (above - below).abs() <= gpui_kit::px(1.),
                    "{floating} {scale} {above:?} {below:?}"
                );
            });
        }
    }
}

#[gpui_kit::test]
fn the_floating_sidebar_keeps_the_version_inside_the_round_corners(cx: &mut TestAppContext) {
    use malakt_mahoz::theme::{self, Choice};
    start(cx);
    cx.update(|cx| theme::set_floating(true, cx).unwrap());
    let (window, _) = open(cx, wide());
    assert!(has(cx, window, "sidebar-version"));
    for choice in [Choice::Light, Choice::Dark] {
        ui(cx, window, |window, cx| {
            theme::set(choice, window, cx).unwrap()
        });
        round_corners_show_what_is_around(cx, window, &format!("sidebar-version {choice:?}"));
    }
}

#[gpui_kit::test]
fn an_early_update_card_shows_its_release_and_opens_it(cx: &mut TestAppContext) {
    use malakt_mahoz::theme::{self, Choice};
    start(cx);
    let (window, view) = open(cx, wide());
    let root = tempfile::tempdir().unwrap();
    let commit = "0123456789abcdef0123456789abcdef01234567";
    let staged = malakt_mahoz::update::Staged {
        version: commit.into(),
        ..staged_update(root.path())
    };
    std::fs::write(
        staged.dir.join("ready.json"),
        r#"{"tag":"v1.0.20261208-linux.rc-2"}"#,
    )
    .unwrap();
    cx.update(|cx| malakt_mahoz::update::set_early(true, cx).unwrap());
    updater(cx, Ok(Some(staged)), Ok(()));
    click(cx, window, "open-settings");
    ui(cx, window, |window, _| {
        assert_eq!(
            window.find("settings-update-release").label(),
            Some("v1.0.20261208-linux.rc-2")
        );
    });
    for choice in [Choice::Light, Choice::Dark] {
        ui(cx, window, |window, cx| {
            theme::set(choice, window, cx).unwrap()
        });
        round_corners_show_what_is_around(cx, window, &format!("early-update-card {choice:?}"));
    }
    click(cx, window, "settings-update-release");
    cx.update(|cx| {
        assert_eq!(view.read(cx).modal, Modal::None);
        let terms = malakt_mahoz::term::shared(cx).read(cx);
        assert_eq!(
            terms.active_page().map(|page| page.url.as_str()),
            Some(an_early_release_page().as_str())
        );
    });
}

#[gpui_kit::test]
fn the_button_under_the_settings_list_installs_and_restarts(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    click(cx, window, "open-settings");
    assert!(!has(cx, window, "settings-update-now"));

    let root = tempfile::tempdir().unwrap();
    let (_, installed) = updater(cx, Ok(Some(staged_update(root.path()))), Ok(()));
    let mut restart = cx.expect_restart();
    ui(cx, window, |window, _| {
        assert_eq!(
            window.find("settings-update-version").label(),
            Some("0.2.0")
        );
        assert_eq!(
            window.find("settings-update-now").label(),
            Some("再起動して更新")
        );
    });
    click(cx, window, "settings-update-now");
    wait_for_update_window(cx);
    assert_eq!(*installed.lock().unwrap(), ["0.2.0"]);
    assert!(restart.try_recv().unwrap().is_some());
    cx.update(|cx| assert!(view.read(cx).error.is_none()));
}

#[gpui_kit::test]
fn the_buttons_beside_the_version_check_and_restart(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    let (checked, _) = updater(cx, Ok(None), Ok(()));
    click(cx, window, "open-settings");
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.show_appearance_section(malakt_mahoz::state::CustomizeSection::Update, window, cx)
        })
    });
    assert!(!has(cx, window, "update-restart"));
    click(cx, window, "update-check");
    cx.run_until_parked();
    assert_eq!(*checked.lock().unwrap(), [None, None]);

    let root = tempfile::tempdir().unwrap();
    let (_, installed) = updater(cx, Ok(Some(staged_update(root.path()))), Ok(()));
    let mut restart = cx.expect_restart();
    assert!(!has(cx, window, "update-check"));
    click(cx, window, "update-restart");
    wait_for_update_window(cx);
    assert_eq!(*installed.lock().unwrap(), ["0.2.0"]);
    assert!(restart.try_recv().unwrap().is_some());
    cx.update(|cx| assert!(view.read(cx).error.is_none()));
}

#[gpui_kit::test]
fn the_update_card_keeps_its_content_inside_the_round_corners(cx: &mut TestAppContext) {
    use malakt_mahoz::theme::{self, Choice};
    start(cx);
    let (window, _) = open(cx, wide());
    let root = tempfile::tempdir().unwrap();
    updater(cx, Ok(Some(staged_update(root.path()))), Ok(()));
    click(cx, window, "open-settings");
    assert!(has(cx, window, "settings-update-card"));
    for choice in [Choice::Light, Choice::Dark] {
        ui(cx, window, |window, cx| {
            theme::set(choice, window, cx).unwrap()
        });
        round_corners_show_what_is_around(cx, window, &format!("update-card {choice:?}"));
    }
}

#[gpui_kit::test]
fn narrow_settings_still_reach_the_version_and_the_update_card(cx: &mut TestAppContext) {
    use malakt_mahoz::theme::{self, Choice};
    start(cx);
    let (window, view) = open(cx, win(800., 800.));
    let root = tempfile::tempdir().unwrap();
    let (_, installed) = updater(cx, Ok(Some(staged_update(root.path()))), Ok(()));
    click(cx, window, "open-settings");
    assert!(!has(cx, window, "settings-update-card"));
    click(cx, window, "settings-version");
    assert!(has(cx, window, "settings-update-card"));
    for choice in [Choice::Light, Choice::Dark] {
        ui(cx, window, |window, cx| {
            theme::set(choice, window, cx).unwrap()
        });
        round_corners_show_what_is_around(cx, window, &format!("narrow-update {choice:?}"));
    }
    let mut restart = cx.expect_restart();
    click(cx, window, "settings-update-now");
    wait_for_update_window(cx);
    assert_eq!(*installed.lock().unwrap(), ["0.2.0"]);
    assert!(restart.try_recv().unwrap().is_some());
    cx.update(|cx| assert!(view.read(cx).error.is_none()));
}

fn wait_for_update_window(cx: &mut TestAppContext) {
    cx.executor().advance_clock(malakt_mahoz::update::SHOWN);
    cx.run_until_parked();
}

fn update_window(cx: &mut TestAppContext) -> Option<AnyWindowHandle> {
    cx.windows()
        .into_iter()
        .find(|window| has(cx, *window, "update-window"))
}

fn shown_in_update_window(cx: &mut TestAppContext) -> (AnyWindowHandle, [String; 2]) {
    let window = update_window(cx).expect("update window");
    let texts = cx
        .update_window(window, |_, window, cx| {
            window.render_frame(cx);
            ["update-window-title", "update-window-versions"]
                .map(|id| window.find(id).label().unwrap().to_string())
        })
        .unwrap();
    (window, texts)
}

fn expected_update_texts() -> [String; 2] {
    [
        "Malakt Mahoz を更新しています".to_owned(),
        format!("v{} → v0.2.0", env!("CARGO_PKG_VERSION")),
    ]
}

#[gpui_kit::test]
fn a_window_is_shown_before_the_update_restarts_the_app(cx: &mut TestAppContext) {
    use malakt_mahoz::theme::{self, Choice};
    start(cx);
    let (main, _) = open(cx, wide());
    let root = tempfile::tempdir().unwrap();
    let (_, installed) = updater(cx, Ok(Some(staged_update(root.path()))), Ok(()));
    assert!(update_window(cx).is_none());
    cx.update(malakt_mahoz::update::install_and_restart)
        .unwrap();
    let (window, texts) = shown_in_update_window(cx);
    assert_eq!(texts, expected_update_texts());
    for choice in [Choice::Light, Choice::Dark] {
        ui(cx, main, |window, cx| {
            theme::set(choice, window, cx).unwrap()
        });
        round_corners_show_what_is_around(cx, window, &format!("update-window {choice:?}"));
    }
    assert!(installed.lock().unwrap().is_empty());
    let mut restart = cx.expect_restart();
    wait_for_update_window(cx);
    assert_eq!(*installed.lock().unwrap(), ["0.2.0"]);
    assert!(restart.try_recv().unwrap().is_some());
}

#[gpui_kit::test]
fn long_early_versions_keep_clear_of_the_update_window_edges(cx: &mut TestAppContext) {
    start(cx);
    cx.update(|cx| cx.set_global(an_early_build()));
    let _main = open(cx, wide());
    let root = tempfile::tempdir().unwrap();
    let staged = malakt_mahoz::update::Staged {
        version: "1.0.20261209-linux.rc-10".into(),
        ..staged_update(root.path())
    };
    updater(cx, Ok(Some(staged)), Ok(()));
    cx.update(malakt_mahoz::update::install_and_restart)
        .unwrap();
    let window = update_window(cx).expect("update window");
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let width = window.viewport_size().width;
        for id in ["update-window-from", "update-window-next"] {
            let bounds = window.find(id).bounds();
            assert!(bounds.left() > px(0.), "{id}: {bounds:?}");
            assert!(bounds.right() < width, "{id}: {bounds:?}");
        }
    })
    .unwrap();
}

#[gpui_kit::test]
fn the_update_installs_the_newest_version_found_when_it_is_pressed(cx: &mut TestAppContext) {
    start(cx);
    let _main = open(cx, wide());
    let root = tempfile::tempdir().unwrap();
    updater(cx, Ok(Some(staged_update(root.path()))), Ok(()));
    let newer = malakt_mahoz::update::Staged {
        version: "0.3.0".into(),
        ..staged_update(root.path())
    };
    let installed = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = installed.clone();
    cx.update(|cx| {
        cx.set_global(malakt_mahoz::update::Updater {
            available: true,
            check: std::sync::Arc::new(move |_| Ok(Some(newer.clone()))),
            install: std::sync::Arc::new(move |staged| {
                log.lock().unwrap().push(staged.version.clone());
                Ok(())
            }),
        });
    });
    let mut restart = cx.expect_restart();
    cx.update(malakt_mahoz::update::install_and_restart)
        .unwrap();
    wait_for_update_window(cx);
    assert_eq!(*installed.lock().unwrap(), ["0.3.0"]);
    assert!(restart.try_recv().unwrap().is_some());
}

#[gpui_kit::test]
fn a_failed_update_closes_its_window_and_shows_the_error(cx: &mut TestAppContext) {
    start(cx);
    let (_, view) = open(cx, wide());
    let root = tempfile::tempdir().unwrap();
    updater(
        cx,
        Ok(Some(staged_update(root.path()))),
        Err("名前はまだ無い。"),
    );
    cx.update(malakt_mahoz::update::install_and_restart)
        .unwrap();
    assert!(update_window(cx).is_some());
    wait_for_update_window(cx);
    assert!(update_window(cx).is_none());
    cx.update(|cx| {
        let view = view.read(cx);
        assert!(view
            .shown_faults()
            .iter()
            .chain(&view.error)
            .any(|fault| fault.as_ref() == "名前はまだ無い。"));
    });
}

#[gpui_kit::test]
fn closing_the_app_leaves_only_the_update_window_until_it_is_installed(cx: &mut TestAppContext) {
    start(cx);
    let (main, _) = open(cx, wide());
    let root = tempfile::tempdir().unwrap();
    let (_, installed) = updater(cx, Ok(Some(staged_update(root.path()))), Ok(()));
    cx.update(malakt_mahoz::quit_app);
    let (window, texts) = shown_in_update_window(cx);
    assert_eq!(texts, expected_update_texts());
    assert_ne!(window, main);
    assert_eq!(cx.windows(), [window]);
    assert!(installed.lock().unwrap().is_empty());
    wait_for_update_window(cx);
    assert_eq!(*installed.lock().unwrap(), ["0.2.0"]);
}

#[gpui_kit::test]
fn early_updates_stay_off_until_turned_on_in_settings(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    updater(cx, Ok(None), Ok(()));
    cx.update(|cx| assert!(!malakt_mahoz::update::early(cx)));

    for on in [true, false] {
        press_in_settings(
            cx,
            window,
            &view,
            malakt_mahoz::state::CustomizeSection::Update,
            "early-update-switch",
        );
        cx.update(|cx| assert_eq!(malakt_mahoz::update::early(cx), on));
    }
}

#[gpui_kit::test]
fn auto_update_can_be_turned_off(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    let root = tempfile::tempdir().unwrap();
    let staged = staged_update(root.path());
    let (checked, installed) = updater(cx, Ok(Some(staged.clone())), Ok(()));
    assert!(offers_update(cx, window));

    press_in_settings(
        cx,
        window,
        &view,
        malakt_mahoz::state::CustomizeSection::Update,
        "auto-update-switch",
    );
    assert!(!offers_update(cx, window));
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
    assert!(offers_update(cx, window));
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
    click(cx, window, "open-settings");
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
    assert!(!offers_update(cx, window));

    updater(
        cx,
        Err(Error::Failed(
            "v0.2.0 の a.zip が SHA256SUMS と合いません。".into(),
        )),
        Ok(()),
    );
    ui(cx, window, |_, _| {});
    assert_eq!(
        told(cx, &view),
        ["v0.2.0 の a.zip が SHA256SUMS と合いません。"]
    );
    assert!(!offers_update(cx, window));
}

fn a_workspace_dated_today(cx: &mut TestAppContext) -> malakt_core::Workspace {
    start(cx);
    cx.update(|cx| {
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
    })
}

fn narrow_widths_keep_the_title_and_never_overlap(
    cx: &mut TestAppContext,
    from: u32,
    ai: bool,
    widened: bool,
) {
    use malakt_mahoz::state::{Column, COLUMN_MAX, TITLE_MIN};
    let ws = a_workspace_dated_today(cx);
    let scale = malakt_mahoz::UI_SCALE;
    let header = [
        "ws-settings",
        "ws-export",
        "ws-import",
        "ws-delete",
        "new-task-open",
    ];
    for width in (from..=1600).step_by(80) {
        let width = width as f32;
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
}

macro_rules! narrow_widths {
    ($($name:ident: $ai:expr, $widened:expr;)*) => {$(
        mod $name {
            use super::*;
            #[gpui_kit::test]
            fn every_80_from_380(cx: &mut TestAppContext) {
                narrow_widths_keep_the_title_and_never_overlap(cx, 380, $ai, $widened);
            }
            #[gpui_kit::test]
            fn every_80_from_400(cx: &mut TestAppContext) {
                narrow_widths_keep_the_title_and_never_overlap(cx, 400, $ai, $widened);
            }
            #[gpui_kit::test]
            fn every_80_from_420(cx: &mut TestAppContext) {
                narrow_widths_keep_the_title_and_never_overlap(cx, 420, $ai, $widened);
            }
            #[gpui_kit::test]
            fn every_80_from_440(cx: &mut TestAppContext) {
                narrow_widths_keep_the_title_and_never_overlap(cx, 440, $ai, $widened);
            }
        }
    )*};
}
narrow_widths! {
    narrow_widths_fit: false, false;
    narrow_widths_fit_beside_the_bot: true, false;
    narrow_widths_fit_with_wide_columns: false, true;
    narrow_widths_fit_with_wide_columns_beside_the_bot: true, true;
}

#[gpui_kit::test]
fn the_widest_columns_and_the_bot_leave_room_for_the_title(cx: &mut TestAppContext) {
    use malakt_mahoz::state::{Column, COLUMN_MAX, TITLE_MIN};
    let ws = a_workspace_dated_today(cx);
    let scale = malakt_mahoz::UI_SCALE;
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
    click(cx, window, "person-add");
    press(cx, window, "enter");
    let row = cx.update(|cx| {
        let people = &view.read(cx).people;
        people
            .iter()
            .position(|p| p.name == malakt_mahoz::state::NEW_PERSON_NAME)
            .unwrap()
    });
    click(cx, window, ("person", row));
    input(cx, window, "かったただ");
    press(cx, window, "escape");
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.person_naming, None);
        assert_eq!(view.modal, Modal::Appearance);
    });
    press(cx, window, "escape");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));

    click(cx, window, "add-workspace");
    cx.run_until_parked();
    cx.update(|cx| assert!(view.read(cx).workspace_naming.is_some()));
    press(cx, window, "escape");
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
            let draft = malakt_core::TaskDraft::titled("Lorem ipsum");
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

    click(cx, window, "p-assignees");
    click(cx, window, "p-add-person");
    press_keys(cx, window, &["up", "enter"]);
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
        type_text(window, "zcqb7stw", cx);
        strike(window, "enter", cx);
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

    click(cx, window, "p-add-person");
    press_keys(cx, window, &["down", "enter"]);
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
    click(cx, window, ("person-scope", row));
    press_keys(cx, window, &["down", "enter"]);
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
    click(cx, window, ("person-scope", row));
    press_keys(cx, window, &["down", "down", "down", "enter"]);
    assert_eq!(person(cx, "zcqb7stw").unwrap().workspace_ids, [b]);

    click(cx, window, ("person-scope", row));
    press_keys(cx, window, &["down", "down", "down", "enter"]);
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

    click(cx, window, "person-add");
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
        type_text(window, "zcqb7stw", cx);
        strike(window, "enter", cx);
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
    click(cx, window, ("person", row));
    input(cx, window, "かったただ");
    press(cx, window, "escape");
    assert_eq!(names(cx), ["zcqb7stw"]);
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.person_naming, None);
        assert_eq!(view.modal, Modal::Appearance);
    });

    click(cx, window, ("person", row));
    input(cx, window, "zcqb7stw n3vypxli");
    click(cx, window, "person-add");
    cx.run_until_parked();
    let mut all = names(cx);
    all.sort();
    let mut expected =
        ["zcqb7stw n3vypxli", malakt_mahoz::state::NEW_PERSON_NAME].map(String::from);
    expected.sort();
    assert_eq!(all, expected);

    press_keys(cx, window, &["backspace", "enter"]);
    assert_eq!(names(cx).len(), 2);
    assert!(names(cx).contains(&malakt_mahoz::state::NEW_PERSON_NAME.to_owned()));
    press(cx, window, "escape");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
}

#[gpui_kit::test]
fn standard_keys_work_on_the_list(cx: &mut TestAppContext) {
    start(cx);
    let ws = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let ws = db.store.create_workspace(None, "仕事").unwrap();
            for title in ["一", "二", "三"] {
                let draft = malakt_core::TaskDraft::titled(title);
                db.store.create_task(Some(&ws.id), &draft).unwrap();
            }
            ws.id
        })
    });
    let (window, view) = open(cx, wide());
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(ws.clone()), cx)));
    let key =
        |cx: &mut TestAppContext, key: &str| ui(cx, window, |window, cx| strike(window, key, cx));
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
        strike(window, "secondary-a", cx);
        type_text(window, "しごと", cx);
        strike(window, "enter", cx);
    });
    assert_eq!(store(cx, |s| s.workspace(&ws).unwrap()).name, "しごと");

    key(cx, "down");
    cx.update(|cx| assert_eq!(view.read(cx).cursor, Some(first.clone())));
    assert!(found(cx, window, ("row-cursor", 0usize)));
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
    input_and_press(cx, window, "二の次", "enter");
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
    click(cx, window, "confirm-delete-tasks");
    assert_eq!(all_tasks(cx).len(), 3);

    key(cx, "home");
    key(cx, "secondary-f");
    input(cx, window, "三");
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
    input_and_press(cx, window, "四", "enter");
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
    assert!(found(cx, window, "keys-search"));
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
fn keys_help_lists_the_chat_keys_of_bots(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        view.read(cx).focus.clone().focus(window, cx)
    });
    ui(cx, window, |window, cx| {
        strike(window, "secondary-shift-/", cx)
    });
    for about in ["動いている bot を止めて送信", "最後の発言を編集"] {
        ui(cx, window, |window, cx| strike(window, "secondary-a", cx));
        input(cx, window, about);
        assert_eq!(keys_shown(cx, &view), ["bots"], "{about}");
    }
}

#[gpui_kit::test]
fn keys_help_opens_with_ctrl_question(cx: &mut TestAppContext) {
    use malakt_core::panes::Keys;
    use malakt_mahoz::panes::PaneOverlay;
    start(cx);
    let (window, view) = open(cx, wide());
    let key =
        |cx: &mut TestAppContext, key: &str| ui(cx, window, |window, cx| strike(window, key, cx));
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
    input(cx, window, "新しいタブ");
    assert_eq!(keys_shown(cx, &view), ["ブラウザのタブ"]);
    key(cx, "down");
    cx.update(|cx| assert_eq!(view.read(cx).cursor, None));
    ui(cx, window, |window, cx| {
        strike(window, "secondary-a", cx);
        type_text(window, "たばかりで", cx);
    });
    assert!(keys_shown(cx, &view).is_empty());
    assert!(!found(cx, window, ("keys-group", 0usize)));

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
    click_input(cx, window, "customize-search", "キー操作");
    click(cx, window, "keys-open");
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.pane_overlay, Some(PaneOverlay::Help));
        assert_eq!(v.modal, Modal::Appearance);
    });
    assert!(found(cx, window, "keys-search"));
    key(cx, "escape");
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.pane_overlay, None);
        assert_eq!(v.modal, Modal::Appearance);
    });
    click(cx, window, ("pane-keys", 1usize));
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
                let draft = malakt_core::TaskDraft::titled(title);
                db.store.create_task(Some(&ws.id), &draft).unwrap();
            }
            ws.id
        })
    });
    let (window, view) = open(cx, wide());
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(ws.clone()), cx)));
    let key =
        |cx: &mut TestAppContext, key: &str| ui(cx, window, |window, cx| strike(window, key, cx));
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
    input_and_press(cx, window, "一二", "enter");
    key(cx, "escape");
    assert_eq!(store(cx, |s| s.task(&first).unwrap()).title, "一二");
    key(cx, "secondary-z");
    assert_eq!(store(cx, |s| s.task(&first).unwrap()).title, "一");
    key(cx, "secondary-shift-z");
    assert_eq!(store(cx, |s| s.task(&first).unwrap()).title, "一二");
    ui(cx, window, |window, cx| {
        window.dispatch_action(Box::new(malakt_mahoz::shortcuts::AskUndo), cx)
    });
    cx.run_until_parked();
    assert_eq!(store(cx, |s| s.task(&first).unwrap()).title, "一二");
    click(cx, window, "confirm-undo");
    assert_eq!(store(cx, |s| s.task(&first).unwrap()).title, "一");
    ui(cx, window, |window, cx| {
        window.dispatch_action(Box::new(malakt_mahoz::shortcuts::AskRedo), cx)
    });
    cx.run_until_parked();
    click(cx, window, "confirm-undo");
    assert_eq!(store(cx, |s| s.task(&first).unwrap()).title, "一二");

    key(cx, "delete");
    click(cx, window, "confirm-delete-tasks");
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
    input(cx, window, "一");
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
        ui(cx, window, |window, cx| tap(window, id, cx))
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
        |cx: &mut TestAppContext, key: &str| ui(cx, window, |window, cx| strike(window, key, cx));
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
        tap(window, ("folder-toggle", 0usize), cx)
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
    click(cx, window, at);
    cx.update(|cx| assert_eq!(view.read(cx).nav, Nav::Workspace(hall.clone())));

    go(cx, &setup);
    let at = crumb(cx, &setup);
    click(cx, window, at);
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
    click(cx, window, "crumb-more");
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
        tap(window, ("ws-icon", 13usize), cx)
    });
    assert_eq!(
        store(cx, |s| s.workspace(&ws).unwrap()).icon.as_deref(),
        Some("rocket")
    );
    click(cx, window, ("ws-custom-icon", 0usize));
    assert_eq!(
        store(cx, |s| s.workspace(&ws).unwrap()).icon,
        Some(custom.clone())
    );

    cx.update(|cx| view.update(cx, |v, cx| v.add_icon_file(&ws, &svg, cx)));
    assert_eq!(store(cx, |s| s.custom_icons().unwrap()), [custom]);

    click(cx, window, ("icon-category", 0usize));
    assert!(!found(cx, window, ("ws-custom-icon", 0usize)));
}

#[gpui_kit::test]
fn a_value_menu_opens_and_closes_from_its_button(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            cx.notify();
            let draft = malakt_core::TaskDraft::titled("Lorem ipsum");
            db.store.create_task(None, &draft).unwrap();
        })
    });
    click(cx, window, "nav-all");
    cx.run_until_parked();
    let open = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).cell_menu_open());

    click(cx, window, ("status", 0usize));
    assert!(open(cx));
    click(cx, window, ("status", 0usize));
    assert!(!open(cx));
    click(cx, window, ("status", 0usize));
    assert!(open(cx));
    click(cx, window, ("prio", 0usize));
    assert!(open(cx));
    press(cx, window, "escape");
    assert!(!open(cx));
    click(cx, window, ("prio", 0usize));
    assert!(open(cx));
    click(cx, window, "task-search");
    assert!(!open(cx));
}

#[gpui_kit::test]
fn status_changes_from_a_menu_without_a_dialog(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    let id = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            cx.notify();
            let draft = malakt_core::TaskDraft::titled("Lorem ipsum");
            db.store.create_task(None, &draft).unwrap().id
        })
    });
    click(cx, window, "nav-all");
    cx.run_until_parked();
    let status = |cx: &mut TestAppContext| store(cx, |s| s.task(&id).unwrap()).status;

    click(cx, window, ("status", 0usize));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
    press_keys(cx, window, &["down", "down", "enter"]);
    assert_eq!(status(cx), Status::InProcess);
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));

    click(cx, window, ("status", 0usize));
    press_keys(cx, window, &["up", "enter"]);
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).modal,
            Modal::Status(id.clone(), Status::Completed)
        );
    });
    ui(cx, window, |window, cx| {
        type_text(window, "dolor sit amet", cx);
        tap(window, "status-submit", cx);
    });
    assert_eq!(status(cx), Status::Completed);
    let comments = store(cx, |s| s.comments(&id).unwrap());
    assert!(comments.iter().any(|c| c.is_completion_report()));

    click(cx, window, "tab-closed");
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| v.open_panel(&id, window, cx))
    })
    .unwrap();
    cx.run_until_parked();
    click(cx, window, "to-reopen");
    assert_eq!(status(cx), Status::NeedsAction);
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
    click(cx, window, "to-cancelled");
    assert_eq!(status(cx), Status::Cancelled);

    cx.update(|cx| view.update(cx, |v, cx| v.undo(false, cx)));
    ui(cx, window, |_, _| {});
    assert_eq!(status(cx), Status::NeedsAction);
    cx.update(|cx| assert_eq!(view.read(cx).detail.as_ref().unwrap().task.id, id));
    click(cx, window, "to-cancelled");

    click(cx, window, "p-status");
    press_keys(cx, window, &["down", "enter"]);
    assert_eq!(status(cx), Status::NeedsAction);

    click(cx, window, "status-with-comment");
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
    let id = write_in(cx, &view, |s| {
        let draft = malakt_core::TaskDraft::titled("うだこの書生");
        Ok(s.create_task(None, &draft)?.id)
    })
    .unwrap();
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
    click(cx, window, "font-open");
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
    cx.update(|cx| view.update(cx, |v, _| v.motion = true));
    press(cx, outside, outside);
    cx.update(|cx| {
        assert!(matches!(view.read(cx).modal, Modal::Status(..)));
        assert!(view.read(cx).dialog_refused.is_some());
    });
    cx.update(|cx| view.update(cx, |v, _| v.motion = false));
    assert_eq!(comment(cx), "間というも");
    click(cx, window, "modal-cancel");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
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

fn header_spot(cx: &mut TestAppContext, window: AnyWindowHandle) -> Point<Pixels> {
    let mut at = None;
    ui(cx, window, |window, _| {
        let menu = window.find("toggle-sidebar").bounds();
        at = Some(menu.center() + gpui_kit::point(px(300.), px(0.)));
    });
    at.unwrap()
}

fn open_window_menu(cx: &mut TestAppContext, window: AnyWindowHandle, at: Point<Pixels>) {
    let mut v = gpui_kit::VisualTestContext::from_window(window, cx);
    v.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
    v.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
    v.run_until_parked();
}

fn window_menu_has(cx: &mut TestAppContext, window: AnyWindowHandle, label: &str) -> bool {
    let mut found = false;
    ui(cx, window, |window, _| {
        found = window.try_find_by_label(label).is_some();
    });
    found
}

fn close_from_the_window_menu(cx: &mut TestAppContext, window: AnyWindowHandle, at: Point<Pixels>) {
    open_window_menu(cx, window, at);
    pick(cx, window, "ウィンドウを閉じる");
}

fn quit_from_the_window_menu(cx: &mut TestAppContext, window: AnyWindowHandle, at: Point<Pixels>) {
    open_window_menu(cx, window, at);
    pick(cx, window, "終了");
}

#[gpui_kit::test]
fn the_main_window_menu_offers_only_quit(cx: &mut TestAppContext) {
    use malakt_mahoz::session;
    start(cx);
    cx.update(malakt_mahoz::quit_when_main_closes);
    let (main, _) = cx.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    let (second, _) = cx.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| session::main_window(cx)), Some(main));

    let in_main = header_spot(cx, main);
    open_window_menu(cx, main, in_main);
    assert!(window_menu_has(cx, main, "終了"));
    assert!(!window_menu_has(cx, main, "ウィンドウを閉じる"));
    press(cx, main, "escape");

    let in_second = header_spot(cx, second);
    open_window_menu(cx, second, in_second);
    assert!(window_menu_has(cx, second, "終了"));
    assert!(window_menu_has(cx, second, "ウィンドウを閉じる"));
}

#[gpui_kit::test]
fn quit_in_the_window_menu_of_another_window_ends_the_app(cx: &mut TestAppContext) {
    use malakt_mahoz::session;
    start(cx);
    cx.update(malakt_mahoz::quit_when_main_closes);
    let (_main, _) = cx.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    let (second, _) = cx.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    cx.run_until_parked();
    let in_second = header_spot(cx, second);

    quit_from_the_window_menu(cx, second, in_second);
    assert_eq!(cx.update(|cx| cx.windows().len()), 0);
    assert!(cx.update(session::is_quitting));
}

fn os_close(cx: &mut TestAppContext, window: AnyWindowHandle) -> bool {
    let mut v = gpui_kit::VisualTestContext::from_window(window, cx);
    let closes = v.simulate_close();
    if closes {
        cx.update_window(window, |_, window, _| window.remove_window())
            .unwrap();
    }
    cx.run_until_parked();
    closes
}

#[gpui_kit::test]
fn quitting_from_the_menu_while_locked_closes_every_window(cx: &mut TestAppContext) {
    use malakt_mahoz::session;
    start(cx);
    cx.update(malakt_mahoz::quit_when_main_closes);
    let (main, _) = cx.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    let (second, _) = cx.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    let (third, _) = cx.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| session::main_window(cx)), Some(main));
    let in_third = header_spot(cx, third);
    let in_second = header_spot(cx, second);

    close_from_the_window_menu(cx, third, in_third);
    assert_eq!(cx.update(|cx| cx.windows().len()), 2);
    assert!(!cx.update(session::is_quitting));

    enable_lock(cx);
    cx.update(db::lock_now);
    cx.run_until_parked();
    quit_from_the_window_menu(cx, second, in_second);
    assert_eq!(cx.update(|cx| cx.windows().len()), 0);
    assert!(cx.update(session::is_quitting));
    assert_eq!(cx.update(|cx| session::saved(cx)).len(), 2);
}

#[gpui_kit::test]
fn closing_any_window_by_the_os_while_locked_closes_every_window(cx: &mut TestAppContext) {
    use malakt_mahoz::session;
    start(cx);
    cx.update(malakt_mahoz::quit_when_main_closes);
    let (main, _) = cx.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    let (second, _) = cx.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    let bots = cx
        .update(|cx| malakt_mahoz::open_ai_window(malakt_mahoz::PaneMode::ChatWindow, cx).unwrap());
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| session::main_window(cx)), Some(main));

    assert_eq!(cx.update(|cx| cx.windows().len()), 3);
    assert!(os_close(cx, bots));
    assert_eq!(cx.update(|cx| cx.windows().len()), 2);
    assert!(!cx.update(session::is_quitting));

    enable_lock(cx);
    cx.update(db::lock_now);
    cx.run_until_parked();
    assert!(!os_close(cx, second));
    assert_eq!(cx.update(|cx| cx.windows().len()), 0);
    assert!(cx.update(session::is_quitting));
}

#[gpui_kit::test]
fn closing_a_window_in_another_process_while_locked_ends_the_app(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    use malakt_mahoz::{child, ipc, session};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    lock::enable(&mut Store::open(&path).unwrap()).unwrap();
    start_pair(a, b, &path);
    a.update(child::serve);
    a.update(malakt_mahoz::quit_when_main_closes);
    b.update(ipc::watch_windows);
    a.update(db::unlock);
    let (_main, _) = a.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    let (first, _) = b.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    let (second, _) = b.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    pump(a, b);
    assert_eq!(a.update(|cx| ipc::remote_windows(cx).len()), 2);

    assert!(os_close(b, first));
    pump(a, b);
    assert!(!a.update(session::is_quitting));
    assert_eq!(a.update(|cx| ipc::remote_windows(cx).len()), 1);

    a.update(db::lock_now);
    pump(a, b);
    assert!(b.update(|cx| db::locked(cx)));
    assert!(!os_close(b, second));
    pump(a, b);
    assert!(a.update(session::is_quitting));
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

    click(cx, second, "toggle-sidebar");
    click(cx, second, "nav-all");
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(second_view.read(cx).nav, Nav::All));
    ui(cx, second, |window, _| {
        assert!(window.try_find("nav-home").is_none());
        assert!(window.try_find("rail-home").is_none());
    });

    click(cx, main, "toggle-sidebar");
    cx.run_until_parked();
    assert!(visible(cx, main, "rail-home"));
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
                "header-lock",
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
    click(cx, bots, "toggle-sidebar");
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(chats(cx), !before);

    for handle in [bots, shell] {
        let view = frame_of(cx, handle);
        assert!(cx.update(|cx| view.read(cx).hosted.is_some()));

        click(cx, handle, "open-settings");
        cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Appearance));
        press(cx, handle, "escape");
        cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
        let_dialogs_settle(cx, handle);

        right_click_title(cx, handle);
        pick(cx, handle, "設定");
        cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Appearance));
        press(cx, handle, "escape");
        let_dialogs_settle(cx, handle);

        click(cx, handle, "pane-split");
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
    click(cx, shell, "toggle-sidebar");
    pick(cx, shell, "設定");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Appearance));

    let count = cx.update(|cx| cx.windows().len());
    toggle_bots(cx, bots);
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows().len()), count + 1);
}

#[gpui_kit::test]
fn a_failure_is_hidden_while_locked_and_comes_back_after_unlock(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    enable_lock(cx);
    cx.update(db::lock_now);
    cx.run_until_parked();
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.error = Some("吾輩は猫である。".into());
            cx.notify();
        })
    });
    ui(cx, window, |_, _| {});
    assert!(!found(cx, window, "fault-card"));
    passkey(cx, Ok(()));
    click(cx, window, "unlock");
    cx.run_until_parked();
    assert!(found(cx, window, "fault-card"));
}

#[gpui_kit::test]
fn a_locked_bots_window_unlocks_by_itself(cx: &mut TestAppContext) {
    use malakt_mahoz::PaneMode;
    start(cx);
    let bots = cx.update(|cx| malakt_mahoz::open_ai_window(PaneMode::ChatWindow, cx).unwrap());
    cx.run_until_parked();
    let view = frame_of(cx, bots);
    enable_lock(cx);
    click(cx, bots, "open-notices");
    assert!(visible(cx, bots, "dialog-close"));
    cx.update(db::lock_now);
    cx.run_until_parked();
    ui(cx, bots, |window, _| {
        assert!(window.find("unlock").visible());
        assert!(window.try_find("ai-input").is_none());
        assert!(window.try_find("open-settings").is_none());
        assert!(window.try_find("dialog").is_none());
    });
    passkey(cx, Ok(()));
    click(cx, bots, "unlock");
    cx.run_until_parked();
    cx.update(|cx| assert!(view.read(cx).unlocked(cx)));
    ui(cx, bots, |window, _| {
        assert!(window.find("ai-input").visible());
        assert!(window.find("open-settings").visible());
    });
}

#[gpui_kit::test]
fn a_failure_stays_in_a_card_until_closed_and_is_listed(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    for text in ["吾輩は猫である。", "名前はまだ無い。"] {
        cx.update(|cx| {
            view.update(cx, |v, cx| {
                v.error = Some(text.into());
                cx.notify();
            })
        });
        ui(cx, window, |_, _| {});
    }
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(180));
    cx.run_until_parked();
    cx.update(|cx| view.update(cx, |v, _| v.error = None));
    assert!(found(cx, window, "fault-card"));
    assert_eq!(cx.update(|cx| view.read(cx).faults.len()), 2);
    let listed = store(cx, |s| s.notices(10).unwrap());
    assert_eq!(listed.len(), 2);

    click(cx, window, "fault-card");
    assert!(found(cx, window, "fault-detail"));
    round_corners_show_what_is_around(cx, window, "fault-card");
    click(cx, window, "fault-copy");
    let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(
        copied.as_deref(),
        Some("名前はまだ無い。\n吾輩は猫である。")
    );
    press(cx, window, "escape");
    assert!(!found(cx, window, "fault-detail"));
    click(cx, window, "fault-close");
    assert!(!found(cx, window, "fault-card"));
}

fn raise(cx: &mut TestAppContext, parts: &[&str], text: &str) {
    let parts = parts.iter().map(|part| (*part).to_owned()).collect();
    cx.update(|cx| malakt_mahoz::faults::raise("q7xk2mvp", parts, text.into(), cx));
    cx.run_until_parked();
}

fn told(cx: &mut TestAppContext, view: &Entity<MainView>) -> Vec<String> {
    cx.update(|cx| {
        view.read(cx)
            .shown_faults()
            .iter()
            .map(|text| text.to_string())
            .collect()
    })
}

#[gpui_kit::test]
fn a_background_failure_is_one_card_in_one_window(cx: &mut TestAppContext) {
    start(cx);
    let (first, first_view) = open(cx, wide());
    let (second, second_view) = open(cx, wide());
    ui(cx, first, |_, _| {});
    ui(cx, second, |_, _| {});
    raise(cx, &["a", "b"], "吾輩は猫である。");
    raise(cx, &["a"], "名前はまだ無い。");
    let shown = [told(cx, &first_view), told(cx, &second_view)].concat();
    assert_eq!(shown, ["名前はまだ無い。"]);
    let listed = store(cx, |s| s.notices(10).unwrap());
    assert_eq!(listed.len(), 1);

    let (window, view, other) = if told(cx, &first_view).is_empty() {
        (second, second_view, first_view)
    } else {
        (first, first_view, second_view)
    };
    click(cx, window, "fault-close");
    cx.run_until_parked();
    assert!(told(cx, &view).is_empty());
    raise(cx, &["a"], "名前はまだ無い。");
    assert!(told(cx, &view).is_empty());
    assert!(told(cx, &other).is_empty());
    raise(cx, &["a", "c"], "吾輩は猫である。");
    let shown = [told(cx, &view), told(cx, &other)].concat();
    assert_eq!(shown, ["吾輩は猫である。"]);
}

#[gpui_kit::test]
fn a_background_failure_is_shown_and_closed_across_processes(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    start_pair(a, b, &path);
    let (here, here_view) = open(a, wide());
    let (there, there_view) = open(b, wide());
    ui(a, here, |_, _| {});
    ui(b, there, |_, _| {});
    pump(a, b);
    raise(a, &["a"], "吾輩は猫である。");
    pump(a, b);
    let shown = [told(a, &here_view), told(b, &there_view)].concat();
    assert_eq!(shown, ["吾輩は猫である。"]);
    if told(a, &here_view).is_empty() {
        click(b, there, "fault-close");
    } else {
        click(a, here, "fault-close");
    }
    pump(a, b);
    assert!(told(a, &here_view).is_empty());
    assert!(told(b, &there_view).is_empty());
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
        tap(window, "shell-choice", cx)
    });
    assert!(found(cx, window, "popup-menu"));
    ui(cx, window, |window, cx| window.press("escape", cx));
    ui(cx, window, |window, cx| tap(window, "acp-shell-choice", cx));
    pick_menu_item(cx, window, "dash");
    let kept = cx.update(|cx| {
        let terms = malakt_mahoz::term::shared(cx).read(cx);
        (terms.ai_profile.clone(), terms.acp_profile.clone())
    });
    assert_eq!(kept, (None, Some("dash".into())));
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
    click(cx, window, "nav-all");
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
    click(cx, window, "filters-toggle");
    let before: Vec<_> = ids.iter().map(|id| place(cx, id)).collect();
    for id in ids {
        assert!(disabled(cx, id), "{id} めじめした");
    }

    click_input(cx, window, "task-search", "なかったた");
    cx.update(|cx| assert_eq!(view.read(cx).visible.len(), 1));
    assert!(!disabled(cx, "task-search-clear"));
    assert!(disabled(cx, "f-status-clear"));
    assert_eq!(place(cx, "task-search-clear"), before[0]);
    click(cx, window, "task-search-clear");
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
    click(cx, window, "f-status-clear");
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
        click(cx, window, id);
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
    click(cx, window, "nav-all");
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
            tap(window, "task-search", cx);
            type_text(window, text, cx);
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

    click(cx, window, "task-search-clear");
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
        type_text(window, "たそうだこ", cx);
    });
    let len = "たそうだこ".len();

    at(cx, 6..6);
    press(cx, window, "up");
    assert_eq!(selected(cx), (0..0, false), "↑ で先頭へ");
    press(cx, window, "down");
    assert_eq!(selected(cx), (len..len, false), "↓ で末尾へ");
    press(cx, window, "down");
    assert_eq!(selected(cx), (len..len, false));

    at(cx, 6..6);
    press(cx, window, "shift-up");
    assert_eq!(selected(cx), (0..6, true), "Shift+↑ うのは時々我々");
    press(cx, window, "shift-down");
    assert_eq!(
        selected(cx),
        (6..len, false),
        "Shift+↓ で、名前はまだ無いどこで生れたか"
    );

    at(cx, 3..9);
    press(cx, window, "up");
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

    press(cx, window, "up");
    let range = cursor(cx);
    assert!(
        range.is_empty() && range.start > 0 && range.start < first.len(),
        "↑ 何だか 1 行目へ: {range:?}"
    );
    press(cx, window, "up");
    assert_eq!(cursor(cx), 0..0, "1 行目の ↑ で先頭へ");

    press_keys(cx, window, &["down", "down"]);
    let range = cursor(cx);
    assert!(
        range.start > second && range.start < text.len(),
        "↓ で 3 行目へ: {range:?}"
    );
    press(cx, window, "down");
    assert_eq!(cursor(cx), text.len()..text.len(), "最後の行の ↓ で末尾へ");
}

#[gpui_kit::test]
fn up_and_down_with_a_selection_go_to_the_ends_in_a_textarea(cx: &mut TestAppContext) {
    let (window, view) = open_fields(cx);
    let area = cx.update(|cx| view.read(cx).area.clone());
    let text = "吾輩は猫\nである名前は\nまだ無い";
    ui(cx, window, |window, cx| {
        area.update(cx, |s, cx| {
            s.set_value(text, window, cx);
            s.focus(window, cx);
        });
    });
    let select = |cx: &mut TestAppContext, range: std::ops::Range<usize>| {
        cx.update(|cx| area.update(cx, |s, cx| s.set_selected_range(range, cx)));
    };
    let cursor = |cx: &mut TestAppContext| cx.update(|cx| area.read(cx).selected_range());
    let last = text.rfind('\n').unwrap() + 1;

    select(cx, 6..9);
    press(cx, window, "up");
    assert_eq!(cursor(cx), 0..0, "1 行目で選んだまま ↑ で先頭へ");
    select(cx, last + 3..last + 6);
    press(cx, window, "down");
    assert_eq!(
        cursor(cx),
        text.len()..text.len(),
        "最後の行で選んだまま ↓ で末尾へ"
    );
}

#[gpui_kit::test]
fn up_and_down_go_to_the_ends_in_a_code_editor(cx: &mut TestAppContext) {
    start(cx);
    let text = "吾輩は猫\nである";
    let editor = cx.update(|cx| {
        let mut editor = None;
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            let state = cx.new(|cx| {
                let mut s = gpui_kit::component::input::EditorState::new(window, cx);
                s.set_value(text, window, cx);
                s
            });
            editor = Some(state.clone());
            cx.new(|_| Editor { state })
        })
        .expect("ウィンドウを開く");
        editor.unwrap()
    });
    let window = cx.windows().last().copied().unwrap();
    ui(cx, window, |window, cx| {
        editor.update(cx, |s, cx| s.focus(window, cx))
    });
    let cursor = |cx: &mut TestAppContext| cx.update(|cx| editor.read(cx).selected_range());
    cx.update(|cx| editor.update(cx, |s, cx| s.set_selected_range(6..6, cx)));
    press(cx, window, "up");
    assert_eq!(cursor(cx), 0..0, "1 行目の ↑ で先頭へ");
    cx.update(|cx| editor.update(cx, |s, cx| s.set_selected_range(16..16, cx)));
    press(cx, window, "down");
    assert_eq!(cursor(cx), text.len()..text.len(), "最後の行の ↓ で末尾へ");
}

struct Editor {
    state: Entity<gpui_kit::component::input::EditorState>,
}

impl gpui_kit::Render for Editor {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{div, ParentElement, Styled};
        div()
            .size_full()
            .child(gpui_kit::component::input::Editor::new(&self.state).h(px(200.)))
    }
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
    press(cx, window, "up");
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
        tap(window, "nav-all", cx);
        tap(window, "quick-add", cx);
        type_text(window, "たそうだこ", cx);
    });
    let quick_add = cx.update(|cx| view.read(cx).inputs.quick_add.clone());
    let cursor = |cx: &mut TestAppContext| cx.update(|cx| quick_add.read(cx).selected_range());
    let len = "たそうだこ".len();
    assert_eq!(cursor(cx), len..len);
    press(cx, window, "up");
    assert_eq!(cursor(cx), 0..0, "↑ で先頭へ");
    press(cx, window, "down");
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
    click(cx, window, "nav-all");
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
    click(cx, window, ("due-format", 1usize));
    assert_eq!(format(cx), DueFormat::Relative);
    click(cx, window, ("due-format", 0usize));
    assert_eq!(format(cx), DueFormat::Date);
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.inputs
                .customize_search
                .update(cx, |s, cx| s.set_value("相対", window, cx))
        })
    });
    assert!(found(cx, window, ("due-format", 1usize)));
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
            let draft = TaskDraft::titled("f1kz6syd");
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
    let id = write_in(cx, &view, |s| {
        let draft = TaskDraft::titled("した感じが");
        Ok(s.create_task(None, &draft)?.id)
    })
    .unwrap();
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

    click(cx, window, "history");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::History));
    cx.update(|cx| view.update(cx, |v, cx| v.dismiss(cx)));
    click(cx, window, ("event-history", 2usize));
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
    press(cx, window, "secondary-c");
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
    click(cx, window, "nav-all");
    click(cx, window, ("title", 0usize));
    let repeat = |cx: &mut TestAppContext| store(cx, |s| s.repeat(&task.id).unwrap());
    assert!(repeat(cx).is_none());

    click(cx, window, "task-repeat");
    pick(cx, window, "毎週 月");
    let r = repeat(cx).unwrap();
    assert_eq!(r.rule.label(), "毎週 月");
    assert_eq!(r.next_at, "2099-12-07 00:00");
    ui(cx, window, |window, _| {
        assert!(window.find_by_label("繰り返し: 毎週 月").visible());
    });

    click(cx, window, "task-repeat");
    pick(cx, window, "時刻");
    pick(cx, window, "9:00");
    assert_eq!(repeat(cx).unwrap().rule.label(), "毎週 月 9:00");
    assert_eq!(repeat(cx).unwrap().next_at, "2099-12-07 09:00");

    click(cx, window, "repeat-ai-add");
    ui(cx, window, |window, cx| {
        type_text(window, "捕えて煮て食うという話で", cx);
        strike(window, "shift-enter", cx);
        type_text(window, "ある名前はまだ無いどこで", cx);
        strike(window, "enter", cx);
    });
    assert_eq!(
        repeat(cx).unwrap().ai,
        "捕えて煮て食うという話で\nある名前はまだ無いどこで"
    );
    assert!(visible(cx, window, "repeat-ai-text"));

    press(cx, window, "secondary-z");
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
    click(cx, window, "task-repeat");
    pick(cx, window, "なし");
    assert!(store(cx, |s| s.repeat(&copy.id).unwrap()).is_none());
}

#[gpui_kit::test]
fn estimate_is_typed_picked_and_counted_in_the_stats(cx: &mut TestAppContext) {
    use malakt_core::estimate::Estimate;
    start(cx);
    cx.update(|cx| malakt_mahoz::theme::set_overlay(false, cx).unwrap());
    let (window, view) = open(cx, wide());
    quick_add(cx, window, "の掌に載せ");
    ui(cx, window, |window, cx| tap(window, ("title", 0usize), cx));
    let estimate = |cx: &mut TestAppContext| all_tasks(cx)[0].estimate;
    let open_now = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).estimate_pick.is_some());
    let click = |cx: &mut TestAppContext, id: &'static str| {
        ui(cx, window, |window, cx| tap(window, id, cx));
    };

    click(cx, "estimate-value");
    assert!(open_now(cx));
    input_and_press(cx, window, "1日3時間", "enter");
    assert_eq!(estimate(cx), Some(Estimate::new(0, 1, 3, 0)));
    assert!(!open_now(cx));

    click(cx, "estimate-value");
    ui(cx, window, |window, cx| {
        strike(window, "secondary-a", cx);
        type_text(window, "なかった", cx);
        strike(window, "enter", cx);
    });
    assert!(open_now(cx));
    assert_eq!(estimate(cx), Some(Estimate::new(0, 1, 3, 0)));
    press(cx, window, "escape");
    assert!(!open_now(cx));

    click(cx, "estimate-value");
    ui(cx, window, |window, cx| {
        tap(window, ("estimate-chip", 1usize), cx)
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
    press(cx, window, "escape");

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
        assert_eq!(stats.report.total.done, 1);
        assert_eq!(stats.report.total.estimated, 1);
        assert_eq!(stats.report.total.within, 1);
        let charts = &stats.report.charts;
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
    click(cx, window, "open-settings");
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.show_appearance_section(malakt_mahoz::state::CustomizeSection::Sync, window, cx)
        })
    });
    click(cx, window, "caldav-add");
    click(cx, window, provider);
}

fn fill_caldav_form(cx: &mut TestAppContext, window: AnyWindowHandle, view: &Entity<MainView>) {
    pick_sync_provider(cx, window, view, "caldav-pick-other");
    input(cx, window, "dav.ij8nrifm.example/");
    click(cx, window, "caldav-user");
    input(cx, window, "me");
    click(cx, window, "caldav-password");
    input(cx, window, "pw");
    click(cx, window, "caldav-name");
    input_and_press(cx, window, "チーム", "enter");
    cx.run_until_parked();
}

fn add_caldav_account(cx: &mut TestAppContext, window: AnyWindowHandle, view: &Entity<MainView>) {
    fill_caldav_form(cx, window, view);
    assert!(visible(cx, window, ("caldav-new-on", 0usize)));
    click(cx, window, "caldav-finish");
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

    write_in(cx, &view, |s| {
        s.add_task_in(Some(&w.id), "て煮て食うとい").map(|_| ())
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

    click(cx, window, ("caldav-remove", 0usize));
    assert!(visible(cx, window, "account-remove-yes"));
    assert_eq!(store(cx, |s| s.caldav_accounts().unwrap()).len(), 1);
    click(cx, window, "account-remove-no");
    wait_sub_closed(cx, window);
    assert_eq!(store(cx, |s| s.caldav_accounts().unwrap()).len(), 1);
    assert_eq!(server.lock().objects.len(), 2);
    click(cx, window, ("caldav-remove", 0usize));
    click(cx, window, "account-remove-yes");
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
    click(cx, window, "caldav-cancel");
    assert!(!found(cx, window, "caldav-url"));
    wait_sub_closed(cx, window);
    click(cx, window, "caldav-add");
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
    input(cx, window, "dav.ij8nrifm.example/");
    click(cx, window, "caldav-user");
    input(cx, window, "me");
    click(cx, window, "caldav-password");
    ui(cx, window, |window, cx| {
        type_text(window, "pw", cx);
        strike(window, "enter", cx);
        strike(window, "escape", cx);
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
    click(cx, window, ("caldav-new-on", 0usize));
    click(cx, window, "caldav-finish");
    cx.run_until_parked();
    wait_sub_closed(cx, window);
    assert_eq!(store(cx, |s| s.caldav_accounts().unwrap()).len(), 1);
    assert!(store(cx, |s| s.workspaces().unwrap()).is_empty());
    assert!(server.lock().calls.is_empty());
    assert!(!found(cx, window, ("caldav-link", 0usize)));

    click(cx, window, ("caldav-on", 0usize));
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
    assert!(!found(cx, window, ("caldav-link", 0usize)));
    click(cx, window, ("caldav-calendar", 0usize));
    assert!(visible(cx, window, ("caldav-link", 0usize)));
    click(cx, window, ("caldav-calendar", 0usize));
    assert!(!found(cx, window, ("caldav-link", 0usize)));

    click(cx, window, ("caldav-on", 0usize));
    cx.run_until_parked();
    let cals = store(cx, |s| {
        let a = s.caldav_accounts().unwrap().remove(0);
        s.caldav_calendars(&a.id).unwrap()
    });
    assert_eq!(cals[0].workspace_id, None);
    assert!(!found(cx, window, ("caldav-link", 0usize)));

    click(cx, window, ("caldav-on", 0usize));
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
    click(cx, window, ("caldav-calendar", 0usize));
    click(cx, window, ("caldav-link", 0usize));
    pick(cx, window, "新しいワークスペース");
    let all = store(cx, |s| s.workspaces().unwrap());
    assert_eq!(all.iter().filter(|w| w.name == "チーム").count(), 1);
    assert_eq!(
        all.iter()
            .filter(|w| w.parent_id.as_ref() == Some(&parent))
            .count(),
        2
    );
    click(cx, window, ("caldav-link", 0usize));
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
    click(cx, window, "open-settings");
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.show_appearance_section(malakt_mahoz::state::CustomizeSection::Sync, window, cx)
        })
    });
    click(cx, window, "caldav-add");
    ui(cx, window, |window, _| {
        assert!(window.try_find("caldav-pick-reminders").is_none());
        assert!(window.find("caldav-pick-nextcloud").visible());
    });
    click(cx, window, "caldav-pick-fastmail");
    ui(cx, window, |window, _| {
        assert!(window.try_find("caldav-url").is_none());
        assert!(window.find("caldav-user").visible());
    });
    click(cx, window, "caldav-connect");
    assert!(visible(cx, window, "caldav-add-error"));
    assert!(tried.lock().unwrap().is_empty());
    input(cx, window, "me@ij8nrifm.example");
    click(cx, window, "caldav-password");
    input_and_press(cx, window, "app-pw", "enter");
    cx.run_until_parked();
    assert_eq!(
        *tried.lock().unwrap(),
        ["https://caldav.fastmail.com/".to_owned()]
    );
}

fn wait_for(cx: &mut TestAppContext, mut done: impl FnMut(&mut TestAppContext) -> bool) {
    for _ in 0..5000 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(5));
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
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
                .create_task(Some(&ws.id), &malakt_core::TaskDraft::titled("ここで始め"))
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
    open_section(cx, window, &view, CustomizeSection::Plugins);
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

    click(cx, window, ("plugin-switch", 0usize));
    cx.update(|cx| assert_eq!(view.read(cx).sub_modal, Some(SubModal::EnablePlugin)));
    ui(cx, window, |window, _| {
        assert!(window.try_find(("plugin-permission", 0usize)).is_some());
        assert!(window.try_find(("plugin-permission", 1usize)).is_none());
        assert!(window.try_find(("plugin-command", 1usize)).is_some());
        assert!(window.try_find(("plugin-field-line", 0usize)).is_some());
        assert!(window.try_find(("plugin-column-line", 0usize)).is_some());
        assert!(window.try_find(("plugin-tool-line", 0usize)).is_some());
    });
    click(cx, window, "plugin-approve-cancel");
    assert_eq!(state(cx), Some(plugins::State::Off));

    enable_lock(cx);
    let asked = passkey(cx, Ok(()));
    click(cx, window, ("plugin-switch", 0usize));
    click(cx, window, "plugin-approve");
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
    click(cx, window, "nav-all");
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
        assert_eq!(view.read(cx).modal, Modal::PluginApproval);
    });
    assert_eq!(state(cx), Some(plugins::State::Off));
    click(cx, window, "plugin-approve");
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

struct LanguageFolder(std::path::PathBuf);

impl Drop for LanguageFolder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

#[gpui_kit::test]
fn a_bot_makes_a_language_plugin_that_the_user_approves(cx: &mut TestAppContext) {
    use malakt_mahoz::plugins;
    start(cx);
    let path = malakt_plugins::default_dir().unwrap().join("language-qx");
    assert!(!path.exists(), "{}", path.display());
    let folder = LanguageFolder(path);
    let (window, view) = open(cx, wide());
    let mut made = String::new();
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            let args = serde_json::json!({"code": "qx", "name": "q7xk2mvp"});
            made = v
                .run_ai_tool("new_language_plugin", &args, window, cx)
                .unwrap();
        })
    });
    let made: serde_json::Value = serde_json::from_str(&made).unwrap();
    assert_eq!(made["plugin_id"], "language-qx");
    let file = folder.0.join("words.tsv");
    assert_eq!(made["file"], serde_json::json!(file));
    assert!(file.is_file());
    assert!(folder.0.join("plugin.toml").is_file());
    let state = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            plugins::get(cx)
                .plugin("language-qx")
                .map(|p| plugins::get(cx).state(p))
        })
    };
    assert_eq!(state(cx), Some(plugins::State::Off));

    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            let args = serde_json::json!({"plugin_id": "language-qx", "enabled": true});
            v.run_ai_tool("set_plugin_enabled", &args, window, cx)
                .unwrap();
        })
    });
    click(cx, window, "plugin-approve");
    cx.run_until_parked();
    assert_eq!(state(cx), Some(plugins::State::On));
}

fn task_with_two_plugins(
    cx: &mut TestAppContext,
) -> (
    tempfile::TempDir,
    malakt_core::Task,
    AnyWindowHandle,
    Entity<MainView>,
) {
    use malakt_mahoz::plugins;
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
                .create_task(None, &malakt_core::TaskDraft::titled("ここで始め"))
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
    click(cx, window, "nav-all");
    (root, task, window, view)
}

fn plugin_fields_shown(cx: &mut TestAppContext, view: &Entity<MainView>) -> Vec<(String, String)> {
    cx.update(|cx| {
        view.read(cx)
            .plugin_fields(cx)
            .into_iter()
            .map(|(title, text)| (title, text.unwrap()))
            .collect()
    })
}

fn complete_the_open_subtask(cx: &mut TestAppContext, task: &str) {
    let sub = cx.update(|cx| {
        db::shared(cx)
            .read(cx)
            .store
            .subtasks(task)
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
}

#[gpui_kit::test]
fn plugin_columns_follow_the_task(cx: &mut TestAppContext) {
    let (_root, task, window, view) = task_with_two_plugins(cx);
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
    complete_the_open_subtask(cx, &task.id);
    wait_for(cx, |cx| cell(cx).as_deref() == Some("2/2"));
}

#[gpui_kit::test]
fn plugin_fields_follow_the_task(cx: &mut TestAppContext) {
    let (_root, task, window, view) = task_with_two_plugins(cx);
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_panel(&task.id, window, cx))
    });
    wait_for(cx, |cx| plugin_fields_shown(cx, &view).len() == 2);
    assert_eq!(
        plugin_fields_shown(cx, &view)[0],
        (
            "サブタスクの進み具合".to_owned(),
            "■■■■■□□□□□ **1 / 2** 件が完了".to_owned()
        )
    );
    assert!(found(cx, window, ("plugin-field", 0usize)));
    complete_the_open_subtask(cx, &task.id);
    wait_for(cx, |cx| {
        plugin_fields_shown(cx, &view)
            .first()
            .is_some_and(|(_, t)| t == "■■■■■■■■■■ **2 / 2** 件が完了")
    });
}

#[gpui_kit::test]
fn a_plugin_from_a_url_is_warned_about_kept_off_and_renewed_by_the_button(cx: &mut TestAppContext) {
    use malakt_mahoz::plugin_net::Net;
    use malakt_mahoz::plugins;
    use malakt_mahoz::state::{CustomizeSection, SubModal};
    use malakt_mahoz::theme::{self, Choice};
    start(cx);
    let root = tempfile::tempdir().unwrap();
    let folders = serde_json::to_string(&[root.path().display().to_string()]).unwrap();
    change_store(cx, |s| {
        s.set_setting(plugins::SETTING_DEFAULT, Some("off"))?;
        s.set_setting(plugins::SETTING_DIRS, Some(&folders))
    });
    let toml = |version: &str, permissions: &str| {
        format!(
            "id = \"q7xk2mvp\"\nname = \"t4hz9w\"\nversion = \"{version}\"\napi = 1\npermissions = [{permissions}]\nwasm_base64 = \"AGFzbQ==\"\n"
        )
    };
    let page = std::sync::Arc::new(std::sync::Mutex::new(Some(toml("1", "\"read\""))));
    let served = page.clone();
    cx.update(|cx| {
        cx.set_global(Net(std::sync::Arc::new(move |_, _, _| {
            let body = served.lock().unwrap().clone();
            Ok(malakt_plugins::Reply {
                status: if body.is_some() { 200 } else { 404 },
                location: None,
                body: body.unwrap_or_default().into_bytes(),
            })
        })))
    });
    let (window, view) = open(cx, wide());
    open_section(cx, window, &view, CustomizeSection::Plugins);
    let now = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let all = plugins::get(cx);
            all.plugin("q7xk2mvp")
                .map(|found| (found.manifest.version.clone(), all.state(found)))
        })
    };
    let sub = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).sub_modal);
    let ask = |cx: &mut TestAppContext| {
        click(cx, window, "plugin-from-url");
        ui(cx, window, |window, cx| {
            tap(window, "plugin-url", cx);
            type_text(window, "https://q7xk2mvp.example/w5c8hz.toml", cx);
        });
        click(cx, window, "plugin-url-fetch");
        cx.run_until_parked();
        assert_eq!(sub(cx), Some(SubModal::KeepPlugin));
    };

    ask(cx);
    assert!(found(cx, window, "plugin-warning"));
    for choice in [Choice::Light, Choice::Dark] {
        ui(cx, window, |window, cx| {
            theme::set(choice, window, cx).unwrap()
        });
        round_corners_show_what_is_around(cx, window, &format!("plugin-warning {choice:?}"));
    }
    assert!(found(cx, window, "plugin-source"));
    assert!(found(cx, window, "plugin-revision"));
    assert!(found(cx, window, ("plugin-permission", 0usize)));
    click(cx, window, "plugin-keep-cancel");
    assert_eq!(now(cx), None);
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);

    ask(cx);
    click(cx, window, "plugin-keep");
    assert_eq!(sub(cx), None);
    assert_eq!(now(cx), Some(("1".to_owned(), plugins::State::Off)));
    click(cx, window, ("plugin-switch", 0usize));
    click(cx, window, "plugin-approve");
    assert_eq!(now(cx), Some(("1".to_owned(), plugins::State::On)));

    click(cx, window, ("plugin-update", 0usize));
    cx.run_until_parked();
    assert_eq!(sub(cx), None);
    cx.update(|cx| assert!(view.read(cx).error.is_none()));

    *page.lock().unwrap() = None;
    click(cx, window, ("plugin-update", 0usize));
    cx.run_until_parked();
    cx.update(|cx| assert!(view.read(cx).error.is_some()));
    assert_eq!(now(cx), Some(("1".to_owned(), plugins::State::On)));

    *page.lock().unwrap() = Some(toml("2", "\"read\", \"write\""));
    click(cx, window, ("plugin-update", 0usize));
    cx.run_until_parked();
    assert_eq!(sub(cx), Some(SubModal::KeepPlugin));
    assert!(!found(cx, window, ("plugin-permission-added", 0usize)));
    assert!(found(cx, window, ("plugin-permission-added", 1usize)));
    assert_eq!(now(cx), Some(("1".to_owned(), plugins::State::On)));
    let file = root.path().join("q7xk2mvp/plugin.toml");
    let elsewhere = toml("3", "\"read\"");
    std::fs::write(&file, &elsewhere).unwrap();
    click(cx, window, "plugin-keep");
    assert_eq!(sub(cx), Some(SubModal::KeepPlugin));
    cx.update(|cx| {
        let error = view.read(cx).error.clone();
        assert_eq!(error.as_deref(), Some(malakt_plugins::shelf::MOVED_ON));
    });
    assert_eq!(std::fs::read_to_string(&file).unwrap(), elsewhere);
    click(cx, window, "plugin-keep-cancel");
    std::fs::write(&file, toml("1", "\"read\"")).unwrap();
    click(cx, window, ("plugin-update", 0usize));
    cx.run_until_parked();
    click(cx, window, "plugin-keep");
    assert_eq!(now(cx), Some(("2".to_owned(), plugins::State::On)));
}

#[gpui_kit::test]
fn plugin_settings_are_saved_from_the_settings_and_by_the_bot(cx: &mut TestAppContext) {
    use malakt_mahoz::state::{CustomizeSection, SubModal};
    use malakt_mahoz::{plugin_views, plugins};
    let (_root, _task, window, view) = task_with_two_plugins(cx);
    let saved = |cx: &mut TestAppContext, id: &str| {
        store(cx, |s| s.setting(&plugin_views::values_key(id)).unwrap())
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
        click(cx, window, ("plugin-settings", ix));
        cx.update(|cx| assert_eq!(view.read(cx).sub_modal, Some(SubModal::PluginSettings)));
    };
    let close_settings = |cx: &mut TestAppContext| {
        press(cx, window, "escape");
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
    click(cx, window, ("plugin-setting-toggle", 0usize));
    click(cx, window, ("plugin-setting-select", 2usize));
    pick(cx, window, "●○");
    ui(cx, window, |window, cx| {
        tap(window, ("plugin-setting-text", 1usize), cx);
        type_text(window, "たしかも", cx);
    });
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            let args = serde_json::json!({"plugin_id": "task-markdown", "setting_id": "due", "value": "true"});
            v.run_ai_tool("set_plugin_setting", &args, window, cx)
                .unwrap();
        })
    });
    press(cx, window, "enter");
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
    assert_eq!(saved(cx, "task-markdown-2"), None);
}

#[gpui_kit::test]
fn a_plugin_setting_changes_the_field_of_that_plugin_only(cx: &mut TestAppContext) {
    use malakt_mahoz::plugin_views;
    let (_root, task, window, view) = task_with_two_plugins(cx);
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_panel(&task.id, window, cx))
    });
    let saved = |cx: &mut TestAppContext, id: &str| {
        store(cx, |s| s.setting(&plugin_views::values_key(id)).unwrap())
    };
    wait_for(cx, |cx| plugin_fields_shown(cx, &view).len() == 2);
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            let args = serde_json::json!({"plugin_id": "task-markdown", "setting_id": "bar", "value": "●○"});
            v.run_ai_tool("set_plugin_setting", &args, window, cx)
                .unwrap();
        })
    });
    wait_for(cx, |cx| {
        plugin_fields_shown(cx, &view)
            .first()
            .is_some_and(|(_, t)| t == "●●●●●○○○○○ **1 / 2** 件が完了")
    });
    assert_eq!(saved(cx, "task-markdown-2"), None);
    assert_eq!(
        plugin_fields_shown(cx, &view)[1].1,
        "■■■■■□□□□□ **1 / 2** 件が完了"
    );

    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            let args = serde_json::json!({"plugin_id": "task-markdown", "setting_id": "bar", "value": "▲△"});
            let error = v
                .run_ai_tool("set_plugin_setting", &args, window, cx)
                .unwrap_err();
            let choices = ["■□".to_owned(), "●○".to_owned()];
            let refused = malakt_plugins::manifest::not_an_option("進み具合の印", &choices);
            assert!(error.contains(&refused), "{error}");
        })
    });
    let values: serde_json::Value =
        serde_json::from_str(&saved(cx, "task-markdown").unwrap()).unwrap();
    assert_eq!(values["bar"], "●○");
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
    click(cx, window, "nav-all");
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
    click(cx, window, "nav-all");
    click(cx, window, ("title", 0usize));
    let task_span = |cx: &mut TestAppContext| {
        let task = all_tasks(cx).remove(0);
        cx.update(|cx| view.read(cx).task_span(&task))
    };

    cx.run_until_parked();
    assert!(reads.lock().unwrap().is_empty());
    click(cx, window, "elapsed-basis");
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
    assert!(found(cx, window, "elapsed-pr"));

    *merged.lock().unwrap() = Some(now - H);
    click(cx, window, "elapsed-basis");
    pick(cx, window, "PR をマージした時");
    cx.run_until_parked();
    assert_eq!(reads.lock().unwrap().len(), 2);
    let s = task_span(cx).unwrap();
    assert_eq!((s.ms(), s.running), (2 * H, false));

    let id = all_tasks(cx)[0].id.clone();
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            let old = "https://github.com/o/r/pull/7".into();
            let new = "https://github.com/o/r/pull/404".into();
            let first = id.clone();
            v.act(
                Act::RemoveUrl {
                    id: first,
                    text: old,
                },
                cx,
            );
            v.act(Act::AddUrl { id, text: new }, cx);
        })
    });
    click(cx, window, "elapsed-basis");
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
    cx.update(|cx| view.update(cx, |v, cx| v.import_from(&path, cx)));
    assert_eq!(
        store(cx, |s| s
            .tasks(workspace.id.as_str(), &TaskFilter::default())
            .unwrap())
        .len(),
        2
    );
    cx.update(|cx| assert!(view.read(cx).error.is_none()));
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
    let settings = cx.update(|cx| view.read(cx).caldav_settings.clone());
    ui(cx, window, |window, cx| {
        settings.update(cx, |s, cx| s.set_sync_mode(false, window, cx))
    });
    click(cx, window, "intake-run");
    assert!(visible(cx, window, "caldav-add-error"));
    cx.update(|cx| {
        let settings = view.read(cx).caldav_settings.clone();
        settings.update(cx, |s, cx| s.choose_file(path.clone(), cx));
    });
    click(cx, window, "intake-server");
    input(cx, window, "redmine.ij8nrifm.example");
    click(cx, window, "intake-run");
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
}

fn open_sync_service(
    cx: &mut TestAppContext,
    provider: &'static str,
    discover: malakt_mahoz::caldav::Discover,
) -> (
    AnyWindowHandle,
    Entity<MainView>,
    std::sync::Arc<malakt_mahoz::caldav::MemorySecrets>,
) {
    use malakt_mahoz::caldav::{CalDav, MemorySecrets};
    start(cx);
    let server = malakt_caldav::memory::Shared::new(malakt_caldav::memory::Memory::new());
    let secrets = std::sync::Arc::new(MemorySecrets::default());
    let connect_to = server.clone();
    let caldav = CalDav {
        secrets: secrets.clone(),
        discover,
        connect: std::sync::Arc::new(move |_, _, _| Box::new(connect_to.clone())),
    };
    cx.update(|cx| malakt_mahoz::caldav::connect(caldav, cx));
    let (window, view) = open(cx, wide());
    cx.run_until_parked();
    pick_sync_provider(cx, window, &view, provider);
    (window, view, secrets)
}

fn finish_sync(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.run_until_parked();
    assert!(visible(cx, window, ("caldav-new-on", 0usize)));
    click(cx, window, "caldav-finish");
    cx.run_until_parked();
    wait_sub_closed(cx, window);
}

fn keyed_projects_are_synced(
    cx: &mut TestAppContext,
    url: &'static str,
    user_urn: &'static str,
    href: &'static str,
    provider: &'static str,
    host: &str,
    kind: malakt_core::caldav::Kind,
) {
    use malakt_caldav::http::{Discovery, Found};
    use malakt_mahoz::caldav::Secrets;
    let (window, _, secrets) = open_sync_service(
        cx,
        provider,
        std::sync::Arc::new(move |got, user, key| {
            assert_eq!((got, user, key), (url, "", "key123"));
            Ok(Discovery {
                base: url.into(),
                addresses: vec![user_urn.into()],
                calendars: vec![Found {
                    href: href.into(),
                    name: "イベント".into(),
                    read_only: false,
                }],
                user: Some("phj6yuzl".into()),
            })
        }),
    );
    ui(cx, window, |window, _| {
        assert!(window.try_find("intake-file").is_none());
        assert!(window.try_find("caldav-user").is_none());
        assert!(window.find("caldav-url").visible());
        assert!(window.find("caldav-password").visible());
    });
    click(cx, window, "caldav-connect");
    assert!(visible(cx, window, "caldav-add-error"));
    click(cx, window, "caldav-url");
    input(cx, window, host);
    click(cx, window, "caldav-password");
    input_and_press(cx, window, "key123", "enter");
    finish_sync(cx, window);
    let accounts = store(cx, |s| s.caldav_accounts().unwrap());
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].kind(), kind);
    assert_eq!(accounts[0].label(), format!("phj6yuzl@{host}"));
    assert_eq!(
        secrets.get(&accounts[0].id).unwrap().as_deref(),
        Some("key123")
    );
    let workspaces = store(cx, |s| s.workspaces().unwrap());
    assert!(workspaces.iter().any(|w| w.name == "イベント"));
}

#[gpui_kit::test]
fn redmine_projects_are_synced_from_the_integrations_settings(cx: &mut TestAppContext) {
    keyed_projects_are_synced(
        cx,
        "redmine+https://redmine.ij8nrifm.example/",
        "urn:redmine:user:7",
        "1/",
        "intake-pick-redmine",
        "redmine.ij8nrifm.example",
        malakt_core::caldav::Kind::Redmine,
    );
}

#[gpui_kit::test]
fn backlog_projects_are_synced_from_the_integrations_settings(cx: &mut TestAppContext) {
    keyed_projects_are_synced(
        cx,
        "backlog+https://b7r1oamz.backlog.jp/",
        "urn:backlog:user:7",
        "10/",
        "intake-pick-backlog",
        "b7r1oamz.backlog.jp",
        malakt_core::caldav::Kind::Backlog,
    );
}

#[allow(clippy::too_many_arguments)]
fn token_lists_are_synced(
    cx: &mut TestAppContext,
    base: &'static str,
    token: &'static str,
    href: &'static str,
    user: Option<&'static str>,
    provider: &'static str,
    kind: malakt_core::caldav::Kind,
    label: &str,
) {
    use malakt_caldav::http::{Discovery, Found};
    use malakt_mahoz::caldav::Secrets;
    let (window, _, secrets) = open_sync_service(
        cx,
        provider,
        std::sync::Arc::new(move |url, login, key| {
            assert_eq!((url, login, key), (base, "", token));
            Ok(Discovery {
                base: base.into(),
                addresses: Vec::new(),
                calendars: vec![Found {
                    href: href.into(),
                    name: "タスク".into(),
                    read_only: false,
                }],
                user: user.map(Into::into),
            })
        }),
    );
    ui(cx, window, |window, _| {
        assert!(window.try_find("intake-file").is_none());
        assert!(window.try_find("caldav-user").is_none());
        assert!(window.try_find("caldav-url").is_none());
        assert!(window.find("caldav-password").visible());
    });
    click(cx, window, "caldav-connect");
    assert!(visible(cx, window, "caldav-add-error"));
    click(cx, window, "caldav-password");
    input_and_press(cx, window, token, "enter");
    finish_sync(cx, window);
    let accounts = store(cx, |s| s.caldav_accounts().unwrap());
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].kind(), kind);
    assert_eq!(accounts[0].label(), label);
    assert_eq!(
        secrets.get(&accounts[0].id).unwrap().as_deref(),
        Some(token)
    );
    let workspaces = store(cx, |s| s.workspaces().unwrap());
    assert!(workspaces.iter().any(|w| w.name == label));
    assert!(workspaces.iter().any(|w| w.name == "タスク"));
}

#[gpui_kit::test]
fn notion_databases_are_synced_from_the_integrations_settings(cx: &mut TestAppContext) {
    token_lists_are_synced(
        cx,
        malakt_caldav::notion::BASE,
        "ntn_test",
        "db1/",
        Some("チーム"),
        "intake-pick-notion",
        malakt_core::caldav::Kind::Notion,
        "Notion（チーム）",
    );
}

#[gpui_kit::test]
fn slack_lists_are_synced_from_the_integrations_settings(cx: &mut TestAppContext) {
    use malakt_caldav::http::{Discovery, Found};
    use malakt_mahoz::caldav::Secrets;
    let url = malakt_caldav::slack::account_url(&["F0LIST0001".to_owned()]);
    let expected = url.clone();
    let (window, _, secrets) = open_sync_service(
        cx,
        "intake-pick-slack",
        std::sync::Arc::new(move |url, user, token| {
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
    );
    ui(cx, window, |window, _| {
        assert!(window.try_find("intake-slack-kind").is_none());
        assert!(window.try_find("caldav-password").is_none());
        assert!(window.try_find("caldav-url").is_none());
        assert!(window.find("caldav-list").visible());
    });
    input_and_press(
        cx,
        window,
        "https://ij8nrifm.example/lists/T1/F0LIST0001",
        "enter",
    );
    assert!(visible(cx, window, "caldav-add-error"));
    click(cx, window, "caldav-list");
    ui(cx, window, |window, cx| {
        strike(window, "secondary-a", cx);
        type_text(window, "https://v45vilpg.slack.com/lists/T1/F0LIST0001", cx);
        strike(window, "enter", cx);
    });
    finish_sync(cx, window);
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
    token_lists_are_synced(
        cx,
        malakt_caldav::clickup::BASE,
        "pk_test",
        "901/",
        Some("phj6yuzl"),
        "intake-pick-clickup",
        malakt_core::caldav::Kind::ClickUp,
        "ClickUp（phj6yuzl）",
    );
}

#[gpui_kit::test]
fn the_default_plugin_folder_is_removed_and_added_back(cx: &mut TestAppContext) {
    use malakt_mahoz::plugins;
    use malakt_mahoz::state::CustomizeSection;
    start(cx);
    let (window, view) = open(cx, wide());
    open_section(cx, window, &view, CustomizeSection::Plugins);
    let default =
        |cx: &mut TestAppContext| store(cx, |s| s.setting(plugins::SETTING_DEFAULT).unwrap());
    assert_eq!(default(cx), None);
    assert!(!found(cx, window, "plugin-default-add"));
    click(cx, window, "plugin-default-remove");
    assert_eq!(default(cx).as_deref(), Some("off"));
    assert!(!found(cx, window, "plugin-default-remove"));
    click(cx, window, "plugin-default-add");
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

    click(cx, window, "add-bot");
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
        type_text(window, "たば", cx);
        strike(window, "enter", cx);
    });
    cx.update(|cx| assert_eq!(view.read(cx).bot_naming, None));
    assert_eq!(store(cx, |s| s.ai_bot(&added.id).unwrap()).name, "たば");

    click(cx, window, ("bot", 0usize));
    cx.update(|cx| {
        assert!(view.read(cx).ai_open);
        assert_eq!(view.read(cx).shown_bot(cx), Some(first.id.clone()));
    });

    click(cx, window, ("bot", 1usize));
    click(cx, window, ("bot-more", 1usize));
    for key in ["down", "down", "enter"] {
        press(cx, window, key);
    }
    cx.update(|cx| assert_eq!(view.read(cx).bot_naming.as_deref(), Some(added.id.as_str())));
    input_and_press(cx, window, "いうのは時", "escape");
    cx.update(|cx| assert_eq!(view.read(cx).bot_naming, None));
    assert_eq!(store(cx, |s| s.ai_bot(&added.id).unwrap()).name, "たば");

    click(cx, window, "bots-fold");
    cx.update(|cx| assert!(view.read(cx).bots_folded));
    click(cx, window, "bots-fold");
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
    click(cx, window, ("bot-more", 1usize));
    for key in ["down", "down", "down", "down", "enter"] {
        press(cx, window, key);
    }
    assert_eq!(store(cx, |s| s.main_ai_bot().unwrap()).id, added.id);
    cx.update(|cx| assert_eq!(view.read(cx).main_bot, Some(added.id.clone())));
    assert_eq!(store(cx, |s| s.ai_bots().unwrap()).len(), 2);
    assert!(star_on(cx, 1));
    assert!(!star_on(cx, 0));

    click(cx, window, ("bot-more", 1usize));
    for key in ["down", "down", "down", "down", "down", "enter"] {
        press(cx, window, key);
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
        tap(window, ("pane-tab", 1usize), cx)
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

    click(cx, window, ("pane-tab-add", 1usize));
    ui(cx, window, |_, _| {});
    cx.simulate_keystrokes(window, "escape");
    ui(cx, window, |_, _| {});
    assert_eq!(cx.update(|cx| view.read(cx).layout.tabs(1)), [1, 3, 2]);
    assert_eq!(shown(cx), [0, 3]);
    ui(cx, window, |window, _| {
        assert!(window.find(("pane-title", 3usize)).visible());
        assert!(window.try_find(("pane-title", 1usize)).is_none());
    });
    click(cx, window, ("pane-tab-close", 2usize));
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
    click(cx, window, ("pane-tab", tabs[0] as usize));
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
        press(cx, window, "escape");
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
        assert!(window.try_find_by_label("ウィンドウを閉じる").is_some());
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
        tap(window, ("task-status", 1usize), cx);
        tap(window, ("task-priority", 1usize), cx);
        tap(window, ("task-assignee", 1usize), cx);
        tap(window, ("task-due", 2usize), cx);
        tap(window, "task-workspace-open", cx);
    });
    assert_eq!(
        cx.read(|cx| view.read(cx).sub_modal),
        Some(SubModal::TaskWorkspace)
    );
    click(cx, window, ("workspace-pick", 1usize));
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
    click(cx, window, ("task-due", 3usize));
    let after = prefs(cx);
    assert_eq!((after.priority, after.due), (9, NewDue::Week));

    close(cx);
    quick_add(cx, window, "て煮て食うとい");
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
    click(cx, window, "task-remember-switch");
    assert!(!prefs(cx).remember_quick);
    click(cx, window, "task-remember-switch");
    assert!(prefs(cx).remember_quick);

    open_at(cx, Section::TaskDone);
    click(cx, window, ("task-all-done", 1usize));
    assert!(!prefs(cx).all_done_completes);

    open_at(cx, Section::Stats);
    ui(cx, window, |window, cx| {
        assert!(window.try_find("settings-time-basis").is_some());
        tap(window, ("stats-period", 2usize), cx);
        tap(window, ("stats-week", 1usize), cx);
    });
    assert_eq!(
        store(cx, |s| s.stats_prefs().unwrap()),
        StatsPrefs {
            period: Period::Quarter,
            week: WeekStart::Monday
        }
    );
    close(cx);
    click(cx, window, "open-stats");
    assert_eq!(cx.read(|cx| view.read(cx).stats_period), Period::Quarter);
    close(cx);

    open_at(cx, Section::NewWorkspace);
    ui(cx, window, |window, cx| {
        tap(window, ("workspace-first", 1usize), cx);
        tap(window, "workspace-ai-icon-switch", cx);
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
    click(cx, window, "workspace-settings-open");
    assert_eq!(
        cx.read(|cx| view.read(cx).sub_modal),
        Some(SubModal::WorkspaceSettingsPick)
    );
    click(cx, window, ("workspace-pick", 1usize));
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
            let draft = malakt_core::TaskDraft::titled("うだこの書生");
            v.write(cx, |s| Ok(s.create_task(None, &draft)?.id))
                .unwrap()
        })
    });
    click(cx, window, "nav-all");
    let open_task = |cx: &mut TestAppContext| {
        let (id, view) = (id.clone(), view.clone());
        act(cx, window, move |window, cx| {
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
    click(cx, window, "detail-menu");
    press(cx, window, "escape");
    cx.update(|cx| assert_eq!(view.read(cx).layout.panes().len(), 1));

    click(cx, window, "detail-menu");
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
    look(cx, window, |window, _| {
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
    look(cx, window, |_, _| {});
    assert_eq!(task_panes(cx), [(pane, Some(id.clone()))]);
    assert_eq!(
        cx.update(|cx| view.read(cx).session_state(cx).panes),
        saved.panes
    );

    look(cx, window, |window, cx| {
        window
            .within(("pane", pane as usize))
            .click("close-panel", cx)
    });
    cx.update(|cx| assert_eq!(view.read(cx).layout.panes().len(), 1));
    assert!(task_panes(cx).is_empty());

    for (label, panes) in [("下に分割して出す", 2), ("タブで出す", 2)] {
        open_task(cx);
        click(cx, window, "detail-menu");
        pick(cx, window, label);
        cx.update(|cx| assert_eq!(view.read(cx).layout.panes().len(), panes));
        let (pane, shown) = task_panes(cx)[0].clone();
        assert_eq!(shown.as_deref(), Some(id.as_str()));
        look(cx, window, |window, cx| {
            window
                .within(("pane", pane as usize))
                .click("close-panel", cx)
        });
        cx.update(|cx| assert_eq!(view.read(cx).layout.panes().len(), 1));
    }

    open_task(cx);
    click(cx, window, "detail-menu");
    pick(cx, window, "右に分割して出す");
    let (pane, _) = task_panes(cx)[0].clone();
    look(cx, window, |window, cx| {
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
    click(cx, window, "detail-menu");
    pick(cx, window, "右に分割して出す");
    let (pane, _) = task_panes(cx)[0].clone();
    let before = cx.update(|cx| cx.windows().len());
    look(cx, window, |window, cx| {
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
    click(cx, window, "detail-menu");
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
    let cx = &mut here.cx(cx);
    if spot == TaskSpot::Child {
        ui(cx, here.window, |window, cx| {
            assert!(window.try_find("nav-all").is_none());
            tap(window, "toggle-sidebar", cx);
        });
    }
    ui(cx, here.window, |window, cx| tap(window, "nav-all", cx));
    cx.update(|cx| assert_eq!(here.view.read(cx).nav, Nav::All));
    here
}

fn click_task_here(cx: &mut TestAppContext, here: &TaskHere, id: impl Into<gpui_kit::ElementId>) {
    let id = id.into();
    act(cx, here.window, |window, cx| match here.pane {
        Some(pane) => {
            window.render_frame(cx);
            let target = window.within(("pane", pane as usize)).find(id.clone());
            assert!(target.visible(), "{id:?}");
            tap_at(window, target.bounds().center(), cx);
        }
        None => tap(window, id, cx),
    });
}

fn hover_task_here(cx: &mut TestAppContext, here: &TaskHere, id: &'static str) {
    let pane = here.pane;
    ui(cx, here.window, move |window, cx| {
        let found = match pane {
            Some(pane) => window.within(("pane", pane as usize)).find(id),
            None => window.within("main-view").find(id),
        };
        assert!(found.visible(), "{id}");
        window.pointer_move(found.bounds().center(), None, cx);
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
    ($name:ident, $body:expr) => {
        mod $name {
            use super::*;
            const BODY: fn(&mut TestAppContext, TaskSpot) = $body;
            #[gpui_kit::test]
            fn main_window(cx: &mut TestAppContext) {
                start(cx);
                BODY(cx, TaskSpot::Main);
            }
            #[gpui_kit::test]
            fn pane(cx: &mut TestAppContext) {
                start(cx);
                BODY(cx, TaskSpot::Pane);
            }
            #[gpui_kit::test]
            fn other_window(cx: &mut TestAppContext) {
                start(cx);
                BODY(cx, TaskSpot::Window);
            }
            #[gpui_kit::test]
            fn another_process_window(cx: &mut TestAppContext) {
                start_file(cx);
                BODY(cx, TaskSpot::Child);
            }
        }
    };
}

fn adds_and_opens_a_task_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let mut parent = cx.clone();
    let here = task_place(cx, spot);
    let cx = &mut here.cx(cx);
    click_task_here(cx, &here, "quick-add");
    ui(cx, here.window, |window, cx| {
        type_text(window, "たそうだこ", cx);
        strike(window, "enter", cx);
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

fn forgets_tasks_while_locked_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let mut parent = cx.clone();
    let here = task_place(cx, spot);
    let cx = &mut here.cx(cx);
    click_task_here(cx, &here, "quick-add");
    ui(cx, here.window, |window, cx| {
        type_text(window, "q7xk2mvp", cx);
        strike(window, "enter", cx);
    });
    click_task_here(cx, &here, ("title", 0usize));
    let id = all_tasks(cx)[0].id.clone();
    let held = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let v = here.view.read(cx);
            (
                v.tasks.len(),
                v.visible.len(),
                v.people.is_empty(),
                v.detail.as_ref().map(|d| d.task.title.clone()),
                v.panel.clone(),
            )
        })
    };
    let shown = (1, 1, false, Some("q7xk2mvp".to_owned()), Some(id.clone()));
    assert_eq!(held(cx), shown);

    enable_lock(&mut parent);
    parent.update(db::lock_now);
    pump(&mut parent, cx);
    assert_eq!(held(cx), (0, 0, true, None, Some(id.clone())), "{spot:?}");
    cx.update(|cx| here.view.update(cx, |v, cx| v.reload(cx)));
    assert_eq!(held(cx), (0, 0, true, None, Some(id.clone())), "{spot:?}");

    parent.update(db::unlock);
    pump(&mut parent, cx);
    assert_eq!(held(cx), shown, "{spot:?}");
}
every_task_place!(
    every_task_place_forgets_tasks_while_locked_here,
    forgets_tasks_while_locked_here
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
    let cx = &mut here.cx(cx);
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
                let draft = malakt_core::TaskDraft::titled(title);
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
    let cx = &mut here.cx(cx);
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
    let cx = &mut here.cx(cx);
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

fn opening_the_notices_here_reads_the_bot_reports(cx: &mut TestAppContext, spot: TaskSpot) {
    let mut parent = cx.clone();
    let here = task_place(cx, spot);
    let cx = &mut here.cx(cx);
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let s = &mut db.store;
            let me = s.people().unwrap().into_iter().find(|p| p.is_self).unwrap();
            let draft = malakt_core::TaskDraft {
                title: "吾輩は".into(),
                due: Some(malakt_core::view::today()),
                assignee_ids: vec![me.id],
                ..Default::default()
            };
            let task = s.create_task(None, &draft).unwrap().id;
            s.sweep_due_alerts(malakt_core::now_ms() / 1000).unwrap();
            s.add_bot_check_in_notice("猫である", "", "q7xk2mvp", "m2vx8rjd")
                .unwrap();
            s.add_bot_comment_notice("名前は", "", "w9tz4bnc", "h5pk7qse", &task)
                .unwrap();
            cx.notify();
        })
    });
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(here.view.read(cx).unread_notices, 3));

    let view = here.view.clone();
    cx.update(|cx| view.update(cx, |v, cx| v.open_notices(cx)));
    cx.run_until_parked();
    cx.update(|cx| {
        let v = here.view.read(cx);
        assert_eq!(v.modal, Modal::Notices);
        assert_eq!(v.unread_notices, 0);
    });
    for cx in [cx, &mut parent] {
        let unread = store(cx, |s| s.notices(10).unwrap())
            .into_iter()
            .filter(|n| n.is_unread())
            .map(|n| n.kind)
            .collect::<Vec<_>>();
        assert_eq!(unread, []);
    }
}
every_task_place!(
    every_task_place_reads_the_bot_reports_by_opening_the_notices,
    opening_the_notices_here_reads_the_bot_reports
);

fn keys_pick_and_open_a_task_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let here = task_place(cx, spot);
    let cx = &mut here.cx(cx);
    click_task_here(cx, &here, "quick-add");
    for title in ["それは", "た時ば"] {
        ui(cx, here.window, |window, cx| {
            type_text(window, title, cx);
            strike(window, "enter", cx);
        });
    }
    assert_eq!(visible_here(cx, &here), 2);
    focus_task_here(cx, &here);
    ui(cx, here.window, |window, cx| {
        strike(window, "down", cx);
        strike(window, "down", cx);
    });
    cx.update(|cx| assert_eq!(here.view.read(cx).cursor_index(), Some(1)));
    ui(cx, here.window, |window, cx| strike(window, "enter", cx));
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
    let cx = &mut here.cx(cx);
    click_task_here(cx, &here, "quick-add");
    for title in ["それは", "た時ば"] {
        ui(cx, here.window, |window, cx| {
            type_text(window, title, cx);
            strike(window, "enter", cx);
        });
    }
    focus_task_here(cx, &here);
    ui(cx, here.window, |window, cx| strike(window, "down", cx));
    ui(cx, here.window, |window, cx| strike(window, "delete", cx));
    cx.update(|cx| {
        assert!(matches!(here.view.read(cx).modal, Modal::DeleteTasks(_)));
    });
    let before = cx.update(|cx| here.view.read(cx).cursor_index());
    assert_eq!(before, Some(0));
    ui(cx, here.window, |window, cx| {
        strike(window, "down", cx);
        strike(window, "down", cx);
    });
    cx.update(|cx| assert_eq!(here.view.read(cx).cursor_index(), before));
    ui(cx, here.window, |window, cx| strike(window, "escape", cx));
    cx.update(|cx| assert_eq!(here.view.read(cx).modal, Modal::None));
    assert_eq!(all_tasks(cx).len(), 2);
}
every_task_place!(
    every_task_place_holds_the_keys_under_a_dialog,
    a_dialog_here_holds_the_keys
);

fn escape_closes_the_detail_pickers_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let here = task_place(cx, spot);
    let cx = &mut here.cx(cx);
    click_task_here(cx, &here, "quick-add");
    ui(cx, here.window, |window, cx| {
        type_text(window, "た感じがあ", cx);
        strike(window, "enter", cx);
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
    ui(cx, here.window, |window, cx| strike(window, "escape", cx));
    assert_eq!(state(cx), (false, false, Some(id.clone())));

    click_task_here(cx, &here, "due-value");
    ui(cx, here.window, |window, cx| {
        strike(window, "secondary-,", cx)
    });
    assert_eq!(root_modal(cx), Modal::Appearance);
    assert_eq!(state(cx), (true, false, Some(id.clone())));
    ui(cx, here.window, |window, cx| strike(window, "escape", cx));
    assert_eq!(root_modal(cx), Modal::None);
    assert_eq!(state(cx), (true, false, Some(id.clone())));
    ui(cx, here.window, |window, cx| strike(window, "escape", cx));
    assert_eq!(state(cx), (false, false, Some(id.clone())));

    click_task_here(cx, &here, "estimate-value");
    assert_eq!(state(cx), (false, true, Some(id.clone())));
    ui(cx, here.window, |window, cx| strike(window, "escape", cx));
    assert_eq!(state(cx), (false, false, Some(id.clone())));

    ui(cx, here.window, |window, cx| strike(window, "escape", cx));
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
    let cx = &mut here.cx(cx);
    click_task_here(cx, &here, "quick-add");
    ui(cx, here.window, |window, cx| {
        type_text(window, "たそうだこ", cx);
        strike(window, "enter", cx);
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
    let cx = &mut here.cx(cx);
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
    ui(cx, here.window, |window, cx| strike(window, "escape", cx));
    cx.update(|cx| assert_eq!(here.view.read(cx).modal, Modal::None));

    click_task_here(cx, &here, "quick-add");
    ui(cx, here.window, |window, cx| {
        type_text(window, "た所でニャ", cx);
        strike(window, "enter", cx);
    });
    let tasks = all_tasks(cx);
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].workspace_id.as_deref(), Some(ws.as_str()));
}
every_task_place!(
    every_task_place_handles_its_workspace,
    a_workspace_works_here
);

struct WorkspacesHere {
    ws: String,
    links: [String; 2],
    people: [String; 2],
}

fn workspaces_with_people(cx: &mut TestAppContext) -> WorkspacesHere {
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let s = &mut db.store;
            let mut space = |name: &str| s.create_workspace(None, name).unwrap().id;
            let (ws, links) = (space("b8kt5rwm"), [space("g4xp9nzc"), space("w3hj6ytd")]);
            let mut person = |name: &str| s.create_person(name, false).unwrap().id;
            WorkspacesHere {
                ws,
                links,
                people: [person("zcqb7stw"), person("n3vypxli")],
            }
        })
    })
}

fn open_settings_here(cx: &mut TestAppContext, here: &TaskHere, ws: &str) {
    cx.update(|cx| {
        here.view
            .update(cx, |v, cx| v.go(Nav::Workspace(ws.to_owned()), cx))
    });
    ui(cx, here.window, |_, _| {});
    click_task_here(cx, here, "ws-settings");
}

fn type_here(
    cx: &mut TestAppContext,
    here: &TaskHere,
    id: impl Into<gpui_kit::ElementId>,
    text: &str,
) {
    click_task_here(cx, here, id);
    act(cx, here.window, |window, cx| {
        strike(window, "secondary-a", cx);
        type_text(window, text, cx);
    });
}

fn change_settings_elsewhere(
    cx: &mut TestAppContext,
    settings: &malakt_core::defaults::WorkspaceSettings,
    folder: &str,
) {
    let key = malakt_mahoz::term::workspace_dir_key(&settings.defaults.workspace_id);
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let s = &mut db.store;
            s.set_workspace_date(&settings.defaults.workspace_id, settings.date.as_deref())
                .unwrap();
            s.set_task_defaults(&settings.defaults).unwrap();
            s.set_setting(&key, Some(folder)).unwrap();
            cx.notify();
        })
    });
    cx.run_until_parked();
}

fn settings_changed_elsewhere_are_kept_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let mut elsewhere = cx.clone();
    let all = workspaces_with_people(cx);
    let here = task_place_sized(cx, spot, win(1280., 2400.));
    let cx = &mut here.cx(cx);
    open_settings_here(cx, &here, &all.ws);

    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path().to_string_lossy().to_string();
    let changed = malakt_core::defaults::WorkspaceSettings {
        date: Some("2027-01-03".into()),
        defaults: malakt_core::TaskDefaults {
            workspace_id: all.ws.clone(),
            assignee_ids: vec![all.people[0].clone()],
            due: DueRule::Relative { days: -7 },
            due_time: "18:00".into(),
            priority: Some(5),
            categories: vec!["書生".into()],
            description: "吾輩は猫である。".into(),
            link_workspace_ids: vec![all.links[0].clone()],
        },
    };
    change_settings_elsewhere(&mut elsewhere, &changed, &folder);
    ui(cx, here.window, |_, _| {});
    cx.update(|cx| {
        let v = here.view.read(cx);
        let text = |input: &Entity<InputState>| input.read(cx).value().to_string();
        assert_eq!(v.modal, Modal::WorkspaceSettings(all.ws.clone()));
        assert_eq!(text(&v.inputs.ws_date), "2027-01-03");
        assert_eq!(text(&v.inputs.def_days), "-7");
        assert_eq!(text(&v.inputs.def_time), "18:00");
        assert_eq!(text(&v.inputs.def_categories), "書生");
        assert_eq!(text(&v.inputs.ws_term_dir), folder);
        assert_eq!(
            v.inputs.def_description.read(cx).value().as_ref(),
            "吾輩は猫である。"
        );
        let (draft, now) = (&v.defaults_draft, &changed.defaults);
        assert_eq!(draft.assignee_ids, now.assignee_ids);
        assert_eq!(draft.link_workspace_ids, now.link_workspace_ids);
        assert_eq!((&draft.due, draft.priority), (&now.due, now.priority));
    });

    click_task_here(cx, &here, ("def-prio", 1usize));
    click_task_here(cx, &here, "ws-settings-save");
    cx.update(|cx| {
        let v = here.view.read(cx);
        assert_eq!((v.modal.clone(), v.error.clone()), (Modal::None, None));
    });
    let mut expected = changed;
    expected.defaults.priority = Some(1);
    let key = malakt_mahoz::term::workspace_dir_key(&all.ws);
    let (saved, saved_folder) = store(&mut elsewhere, |s| {
        (
            s.workspace_settings(&all.ws).unwrap(),
            s.setting(&key).unwrap(),
        )
    });
    assert_eq!(saved, expected);
    assert_eq!(saved_folder, Some(folder));
}
every_task_place!(
    every_task_place_keeps_workspace_settings_changed_elsewhere,
    settings_changed_elsewhere_are_kept_here
);

fn settings_being_edited_here_stay(cx: &mut TestAppContext, spot: TaskSpot) {
    let mut elsewhere = cx.clone();
    let all = workspaces_with_people(cx);
    let here = task_place_sized(cx, spot, win(1280., 2400.));
    let cx = &mut here.cx(cx);
    open_settings_here(cx, &here, &all.ws);
    let (people, links) = chips_here(cx, &here, &all);
    click_task_here(cx, &here, ("def-as", people[1]));
    click_task_here(cx, &here, ("def-link", links[1]));
    click_task_here(cx, &here, "def-due-relative");
    type_here(cx, &here, "def-time", "09:30");
    type_here(cx, &here, "def-categories", "人間、");
    type_here(cx, &here, "def-days", "-");

    change_settings_elsewhere(
        &mut elsewhere,
        &malakt_core::defaults::WorkspaceSettings {
            date: Some("2027-01-03".into()),
            defaults: malakt_core::TaskDefaults {
                workspace_id: all.ws.clone(),
                assignee_ids: vec![all.people[0].clone()],
                due: DueRule::Fixed {
                    date: "2026-12-20".into(),
                },
                due_time: "18:00".into(),
                priority: Some(5),
                categories: vec!["書生".into()],
                description: "吾輩は猫である。".into(),
                link_workspace_ids: vec![all.links[0].clone()],
            },
        },
        "",
    );
    ui(cx, here.window, |_, _| {});
    cx.update(|cx| {
        let v = here.view.read(cx);
        let text = |input: &Entity<InputState>| input.read(cx).value().to_string();
        assert_eq!(text(&v.inputs.def_days), "-");
        assert_eq!(text(&v.inputs.def_time), "09:30");
        assert_eq!(text(&v.inputs.def_categories), "人間、");
        assert_eq!(text(&v.inputs.ws_date), "2027-01-03");
        assert_eq!(
            v.inputs.def_description.read(cx).value().as_ref(),
            "吾輩は猫である。"
        );
        assert_eq!(v.defaults_draft.assignee_ids, all.people);
        assert_eq!(v.defaults_draft.link_workspace_ids, all.links);
        assert_eq!(v.defaults_draft.priority, Some(5));
    });

    ui(cx, here.window, |window, cx| type_text(window, "3", cx));
    click_task_here(cx, &here, "ws-settings-save");
    cx.update(|cx| {
        let v = here.view.read(cx);
        assert_eq!((v.modal.clone(), v.error.clone()), (Modal::None, None));
    });
    let saved = store(&mut elsewhere, |s| s.workspace_settings(&all.ws).unwrap());
    assert_eq!(
        saved,
        malakt_core::defaults::WorkspaceSettings {
            date: Some("2027-01-03".into()),
            defaults: malakt_core::TaskDefaults {
                workspace_id: all.ws.clone(),
                assignee_ids: all.people.to_vec(),
                due: DueRule::Relative { days: -3 },
                due_time: "09:30".into(),
                priority: Some(5),
                categories: vec!["書生".into(), "人間".into()],
                description: "吾輩は猫である。".into(),
                link_workspace_ids: all.links.to_vec(),
            },
        }
    );
}
every_task_place!(
    every_task_place_keeps_workspace_settings_being_edited,
    settings_being_edited_here_stay
);

fn chips_here(
    cx: &mut TestAppContext,
    here: &TaskHere,
    all: &WorkspacesHere,
) -> ([usize; 2], [usize; 2]) {
    cx.update(|cx| {
        here.view.update(cx, |v, _| {
            let people = v.people_in(Some(&all.ws));
            let person = |id: &String| people.iter().position(|p| &p.id == id).unwrap();
            let link = |id: &String| v.workspaces.iter().position(|w| &w.id == id).unwrap();
            (
                all.people.each_ref().map(person),
                all.links.each_ref().map(link),
            )
        })
    })
}

fn change_defaults_elsewhere(
    cx: &mut TestAppContext,
    ws: &str,
    change: impl FnOnce(&mut malakt_core::TaskDefaults),
) {
    let mut settings = store(cx, |s| s.workspace_settings(ws).unwrap());
    change(&mut settings.defaults);
    change_settings_elsewhere(cx, &settings, "");
}

fn due_shown_here(cx: &mut TestAppContext, here: &TaskHere) -> (DueRule, String) {
    cx.update(|cx| {
        let v = here.view.read(cx);
        let text = |input: &Entity<InputState>| input.read(cx).value().to_string();
        let due = match &v.defaults_draft.due {
            DueRule::None => DueRule::None,
            DueRule::Relative { .. } => DueRule::Relative {
                days: text(&v.inputs.def_days).parse().unwrap(),
            },
            DueRule::Fixed { .. } => DueRule::Fixed {
                date: text(&v.inputs.def_date),
            },
        };
        (due, text(&v.inputs.def_time))
    })
}

fn saves_the_due_it_shows_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let elsewhere = cx.clone();
    let ws = workspaces_with_people(cx).ws;
    let here = task_place_sized(cx, spot, win(1280., 2400.));
    let cx = &mut here.cx(cx);
    let days = |days| DueRule::Relative { days };
    let fixed = |date: &str| DueRule::Fixed { date: date.into() };
    let change = |due: DueRule, time: &str| {
        change_defaults_elsewhere(&mut elsewhere.clone(), &ws, |d| {
            (d.due, d.due_time) = (due, time.into());
        })
    };
    let save = |cx: &mut TestAppContext, due: DueRule, time: &str| {
        let wanted = (due, time.to_owned());
        ui(cx, here.window, |_, _| {});
        assert_eq!(due_shown_here(cx, &here), wanted);
        click_task_here(cx, &here, "ws-settings-save");
        let saved = store(&mut elsewhere.clone(), |s| s.task_defaults(&ws).unwrap());
        assert_eq!((saved.due, saved.due_time), wanted);
    };

    change(days(-7), "18:00");
    open_settings_here(cx, &here, &ws);
    type_here(cx, &here, "def-time", "09:30");
    change(days(-3), "18:00");
    change(DueRule::None, "");
    save(cx, days(-3), "09:30");

    open_settings_here(cx, &here, &ws);
    type_here(cx, &here, "def-days", "-5");
    change(days(-3), "20:00");
    change(DueRule::None, "");
    save(cx, days(-5), "20:00");

    open_settings_here(cx, &here, &ws);
    click_task_here(cx, &here, "def-due-fixed");
    click_task_here(cx, &here, "def-due-relative");
    change(fixed("2027-01-03"), "18:00");
    save(cx, fixed("2027-01-03"), "18:00");

    open_settings_here(cx, &here, &ws);
    click_task_here(cx, &here, "def-due-relative");
    change(days(-2), "18:00");
    click_task_here(cx, &here, "def-due-fixed");
    save(cx, fixed("2027-01-03"), "18:00");

    open_settings_here(cx, &here, &ws);
    click_task_here(cx, &here, "def-date");
    change(fixed("2027-02-05"), "");
    ui(cx, here.window, |_, _| {});
    assert_eq!(due_shown_here(cx, &here).0, fixed("2027-01-03"));
    press(cx, here.window, "escape");
    save(cx, fixed("2027-02-05"), "");
}
every_task_place!(
    every_task_place_saves_the_due_it_shows,
    saves_the_due_it_shows_here
);

fn a_priority_picked_again_here_is_saved(cx: &mut TestAppContext, spot: TaskSpot) {
    let mut elsewhere = cx.clone();
    let ws = workspaces_with_people(cx).ws;
    let here = task_place_sized(cx, spot, win(1280., 2400.));
    let cx = &mut here.cx(cx);
    change_defaults_elsewhere(&mut elsewhere, &ws, |d| d.priority = Some(5));
    open_settings_here(cx, &here, &ws);
    click_task_here(cx, &here, ("def-prio", 1usize));
    change_defaults_elsewhere(&mut elsewhere, &ws, |d| d.priority = Some(9));
    click_task_here(cx, &here, ("def-prio", 2usize));
    click_task_here(cx, &here, "ws-settings-save");
    let saved = store(&mut elsewhere, |s| s.task_defaults(&ws).unwrap());
    assert_eq!(saved.priority, Some(5));
}
every_task_place!(
    every_task_place_saves_a_priority_picked_again,
    a_priority_picked_again_here_is_saved
);

fn choices_deleted_elsewhere_leave_the_open_settings_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let mut elsewhere = cx.clone();
    let all = workspaces_with_people(cx);
    let here = task_place_sized(cx, spot, win(1280., 2400.));
    let cx = &mut here.cx(cx);
    open_settings_here(cx, &here, &all.ws);
    let (people, links) = chips_here(cx, &here, &all);
    for at in people {
        click_task_here(cx, &here, ("def-as", at));
    }
    for at in links {
        click_task_here(cx, &here, ("def-link", at));
    }
    elsewhere.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store.delete_person(&all.people[0]).unwrap();
            db.store.delete_workspace(&all.links[0]).unwrap();
            cx.notify();
        })
    });
    elsewhere.run_until_parked();
    click_task_here(cx, &here, "ws-settings-save");
    cx.update(|cx| {
        let v = here.view.read(cx);
        assert_eq!((v.modal.clone(), v.error.clone()), (Modal::None, None));
    });
    let saved = store(&mut elsewhere, |s| s.task_defaults(&all.ws).unwrap());
    assert_eq!(saved.assignee_ids, [all.people[1].clone()]);
    assert_eq!(saved.link_workspace_ids, [all.links[1].clone()]);
}
every_task_place!(
    every_task_place_drops_choices_deleted_elsewhere_from_open_settings,
    choices_deleted_elsewhere_leave_the_open_settings_here
);

fn change_routine(cx: &mut TestAppContext, id: &str, patch: malakt_core::routine::RoutinePatch) {
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store
                .update_routine(id, &patch, &malakt_core::view::now())
                .unwrap();
            cx.notify();
        })
    });
    cx.run_until_parked();
}

fn an_open_routine_changed_elsewhere_is_kept_here(cx: &mut TestAppContext, spot: TaskSpot) {
    use malakt_core::routine::RoutinePatch;
    let elsewhere = cx.clone();
    let ws = workspaces_with_people(cx).ws;
    let id = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store
                .create_routine(Some(&ws), None, "r6tn2wqd", None, &malakt_core::view::now())
                .unwrap()
                .id
        })
    });
    let here = task_place_sized(cx, spot, win(1280., 1600.));
    let cx = &mut here.cx(cx);
    open_settings_here(cx, &here, &ws);
    click_task_here(cx, &here, "ws-routines");
    click_task_here(cx, &here, ("routine-fold", 0usize));
    let changed = |name: &str, prompt: &str| RoutinePatch {
        name: Some(name.into()),
        prompt: Some(prompt.into()),
        ..Default::default()
    };
    let saved = || {
        let r = store(&mut elsewhere.clone(), |s| s.routine(&id).unwrap());
        (r.name, r.prompt)
    };
    change_routine(
        &mut elsewhere.clone(),
        &id,
        changed("h4vz9kbc", "名前はまだ無い"),
    );
    click_task_here(cx, &here, "routine-prompt");
    ui(cx, here.window, |window, cx| {
        strike(window, "end", cx);
        type_text(window, "書生", cx);
    });
    click_task_here(cx, &here, ("routine-fold", 0usize));
    assert_eq!(
        saved(),
        ("h4vz9kbc".into(), "名前はまだ無い書生".to_owned())
    );

    click_task_here(cx, &here, ("routine-fold", 0usize));
    type_here(cx, &here, "routine-prompt", "吾輩は猫である");
    change_routine(&mut elsewhere.clone(), &id, changed("p7ycm3xs", "書生"));
    click_task_here(cx, &here, ("routine-fold", 0usize));
    assert_eq!(saved(), ("p7ycm3xs".into(), "吾輩は猫である".to_owned()));

    let set_rule = |rule: malakt_core::repeat::Rule| {
        let patch = RoutinePatch {
            rule: Some(rule),
            ..Default::default()
        };
        change_routine(&mut elsewhere.clone(), &id, patch)
    };
    set_rule(weekly_on(&[0], None));
    click_task_here(cx, &here, ("routine-fold", 0usize));
    click_task_here(cx, &here, "routine-rule");
    pick(cx, here.window, "曜日");
    set_rule(weekly_on(&[0], Some("09:00")));
    pick(cx, here.window, "金曜");
    let rule = store(&mut elsewhere.clone(), |s| s.routine(&id).unwrap().rule);
    assert_eq!(rule, weekly_on(&[0, 4], Some("09:00")));
}
every_task_place!(
    every_task_place_keeps_an_open_routine_changed_elsewhere,
    an_open_routine_changed_elsewhere_is_kept_here
);

fn an_open_schedule_changed_elsewhere_is_kept_here(cx: &mut TestAppContext, spot: TaskSpot) {
    use malakt_core::schedule::{Schedule, SchedulePatch};
    let elsewhere = cx.clone();
    let ws = workspaces_with_people(cx).ws;
    let id = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store
                .create_schedule(Some(&ws), "r6tn2wqd", None, &malakt_core::view::now())
                .unwrap()
                .id
        })
    });
    let here = task_place_sized(cx, spot, win(1280., 2400.));
    let cx = &mut here.cx(cx);
    open_settings_here(cx, &here, &ws);
    click_task_here(cx, &here, "ws-schedules");
    click_task_here(cx, &here, ("schedule-fold", 0usize));
    let saved = || -> Schedule {
        store(&mut elsewhere.clone(), |s| s.schedules(Some(&ws)).unwrap()).remove(0)
    };
    let change = |title: &str, ai: &str, description: &str, estimate: &str, percent: u8| {
        let mut task = saved().task;
        task.description = Some(description.into());
        task.estimate = malakt_core::estimate::parse(estimate);
        task.percent = percent;
        let patch = SchedulePatch {
            title: Some(title.into()),
            ai: Some(ai.into()),
            task: Some(task),
            ..Default::default()
        };
        let cx = elsewhere.clone();
        cx.update(|cx| {
            db::shared(cx).update(cx, |db, cx| {
                db.store
                    .update_schedule(&id, &patch, &malakt_core::view::now())
                    .unwrap();
                cx.notify();
            })
        });
        cx.run_until_parked();
    };
    change("h4vz9kbc", "書生", "名前はまだ無い", "90分", 30);
    for (field, more) in [
        ("schedule-ai", "という"),
        ("schedule-description", "吾輩"),
        ("schedule-estimate", ""),
    ] {
        click_task_here(cx, &here, field);
        ui(cx, here.window, |window, cx| {
            strike(window, "end", cx);
            type_text(window, more, cx);
        });
    }
    click_task_here(cx, &here, ("schedule-fold", 0usize));
    let now = saved();
    assert_eq!(
        (now.title.as_str(), now.ai.as_str()),
        ("h4vz9kbc", "書生という")
    );
    assert_eq!(now.task.description.as_deref(), Some("名前はまだ無い吾輩"));
    assert_eq!(now.task.estimate.unwrap().total_minutes(), 90);
    assert_eq!(now.task.percent, 30);

    click_task_here(cx, &here, ("schedule-fold", 0usize));
    type_here(cx, &here, "schedule-description", "吾輩は猫である");
    change("p7ycm3xs", "人間", "書生", "45分", 60);
    click_task_here(cx, &here, "schedule-priority");
    pick(cx, here.window, malakt_core::view::Priority::High.label());
    click_task_here(cx, &here, ("schedule-fold", 0usize));
    let now = saved();
    assert_eq!((now.title.as_str(), now.ai.as_str()), ("p7ycm3xs", "人間"));
    assert_eq!(now.task.description.as_deref(), Some("吾輩は猫である"));
    assert_eq!(now.task.estimate.unwrap().total_minutes(), 45);
    assert_eq!(now.task.percent, 60);
    assert_eq!(now.task.priority, Some(1));
}
every_task_place!(
    every_task_place_keeps_an_open_schedule_changed_elsewhere,
    an_open_schedule_changed_elsewhere_is_kept_here
);

fn weekly_on(weekdays: &[u8], time: Option<&str>) -> malakt_core::repeat::Rule {
    malakt_core::repeat::Rule {
        weekdays: weekdays.to_vec(),
        time: time.map(str::to_owned),
        ..malakt_core::repeat::Rule::weekly("2027-01-04")
    }
}

fn an_open_schedule_menu_keeps_what_was_added_elsewhere_here(
    cx: &mut TestAppContext,
    spot: TaskSpot,
) {
    use malakt_core::repeat::Rule;
    use malakt_core::schedule::{Schedule, SchedulePatch, Template};
    use malakt_core::timing::{Basis, EndBasis, StartBasis};
    use malakt_core::{alert, Role, Roles};
    let elsewhere = cx.clone();
    let all = workspaces_with_people(cx);
    let id = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store
                .create_schedule(Some(&all.ws), "r6tn2wqd", None, &malakt_core::view::now())
                .unwrap()
                .id
        })
    });
    let here = task_place_sized(cx, spot, win(1280., 2400.));
    let cx = &mut here.cx(cx);
    let saved = || -> Schedule {
        store(&mut elsewhere.clone(), |s| {
            s.schedules(Some(&all.ws)).unwrap()
        })
        .remove(0)
    };
    let write = |patch: SchedulePatch| {
        let cx = elsewhere.clone();
        cx.update(|cx| {
            db::shared(cx).update(cx, |db, cx| {
                db.store
                    .update_schedule(&id, &patch, &malakt_core::view::now())
                    .unwrap();
                cx.notify();
            })
        });
        cx.run_until_parked();
    };
    let change = |f: &dyn Fn(&mut Template)| {
        let mut task = saved().task;
        f(&mut task);
        write(SchedulePatch {
            task: Some(task),
            ..Default::default()
        })
    };
    let assign = |people: &[String]| {
        write(SchedulePatch {
            assignee_ids: Some(people.to_vec()),
            due_days: Some(Some(3)),
            ..Default::default()
        })
    };
    assign(&[]);
    open_settings_here(cx, &here, &all.ws);
    click_task_here(cx, &here, "ws-schedules");
    click_task_here(cx, &here, ("schedule-fold", 0usize));
    let pick_here = |cx: &mut TestAppContext, label: &str| {
        ui(cx, here.window, |window, cx| {
            click_menu_item(window, label, cx)
        })
    };

    let rule = weekly_on(&[0], None);
    let set_rule = |rule: &Rule| {
        write(SchedulePatch {
            rule: Some(rule.clone()),
            ..Default::default()
        })
    };
    set_rule(&rule);
    ui(cx, here.window, |_, _| {});
    click_task_here(cx, &here, "schedule-rule");
    pick(cx, here.window, "時刻");
    set_rule(&weekly_on(&[4], None));
    pick(cx, here.window, "9:00");
    assert_eq!(saved().rule, weekly_on(&[4], Some("09:00")));

    click_task_here(cx, &here, "schedule-assignees");
    assign(&all.people[..1]);
    pick_here(cx, "n3vypxli");
    assert_eq!(saved().assignee_ids, all.people);

    click_task_here(cx, &here, ("schedule-roles", 0usize));
    change(&|t| t.roles = vec![Roles::R.with(Role::C), Roles::R]);
    pick_here(cx, &format!("{}（{}）", Role::I.code(), Role::I.label()));
    assert_eq!(
        saved().task.roles,
        [Roles::R.with(Role::C).with(Role::I), Roles::R]
    );

    click_task_here(cx, &here, "schedule-links");
    change(&|t| t.linked_workspace_ids = Some(vec![all.links[0].clone()]));
    pick_here(cx, "w3hj6ytd");
    assert_eq!(saved().task.linked_workspace_ids, Some(all.links.to_vec()));

    let [first, second] = [alert::DATE_CHOICES[0], alert::DATE_CHOICES[1]];
    change(&|t| t.alerts_date = Some(vec![]));
    ui(cx, here.window, |_, _| {});
    click_task_here(cx, &here, "schedule-alerts");
    change(&|t| t.alerts_date = Some(vec![first]));
    pick_here(cx, &alert::date_label(second));
    let mut alerts = saved().task.alerts_date.unwrap();
    alerts.sort_unstable();
    let mut wanted = vec![first, second];
    wanted.sort_unstable();
    assert_eq!(alerts, wanted);

    click_task_here(cx, &here, "schedule-time-basis");
    let end = EndBasis::PrMerged;
    change(&|t| t.time_basis = Some(Basis::new(StartBasis::Created, end)));
    pick_here(cx, StartBasis::InProcess.label());
    assert_eq!(
        saved().task.time_basis,
        Some(Basis::new(StartBasis::InProcess, end))
    );
}
every_task_place!(
    every_task_place_keeps_what_was_added_to_an_open_schedule_menu,
    an_open_schedule_menu_keeps_what_was_added_elsewhere_here
);

fn copies_and_edits_a_comment_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let here = task_place(cx, spot);
    let cx = &mut here.cx(cx);
    let comment = write_in(cx, &here.view, |s| {
        let task = s.add_task_in(None, "食うという話で")?;
        s.add_comment(
            &task.id,
            None,
            "会場はwybqrlivにした\nした所 18 時から\n40 しその当",
        )
    })
    .unwrap();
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
    let floor = cx
        .update(|cx| here.view.read(cx).comment_edit_floor)
        .expect("吾輩は猫である");
    assert!(floor > read.size.height, "{spot:?}: {floor:?} {read:?}");
    assert!(
        input.size.height >= floor,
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
        strike(window, "end", cx);
        type_text(window, "た", cx);
    });
    cx.update(|cx| assert_eq!(here.view.read(cx).comment_edit_floor, None, "{spot:?}"));
    ui(cx, here.window, |window, cx| {
        strike(window, "secondary-enter", cx)
    });
    let body = store(cx, |s| s.comment(&comment.id).unwrap().body);
    assert_eq!(body, "た所でニャーニた", "{spot:?}");
    cx.update(|cx| assert_eq!(here.view.read(cx).editing_comment, None, "{spot:?}"));
}
every_task_place!(
    every_task_place_copies_and_edits_a_comment_here,
    copies_and_edits_a_comment_here
);

fn previews_and_widens_a_comment_edit_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let here = task_place(cx, spot);
    let cx = &mut here.cx(cx);
    let comment = write_in(cx, &here.view, |s| {
        let task = s.add_task_in(None, "名前はまだ無い")?;
        s.add_comment(&task.id, None, "吾輩は**猫**である")
    })
    .unwrap();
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
    ui(cx, here.window, |window, cx| strike(window, "escape", cx));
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
        store(cx, |s| s.comment(&comment.id).unwrap().body),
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
    let cx = &mut here.cx(cx);
    cx.update(|cx| theme::apply_layout(&Layout::PATTERNS[1], cx).unwrap());
    let view = here.view.clone();
    cx.update(|cx| view.update(cx, |v, cx| v.toggle_column(Column::Assignee, cx)));
    let (other, busy, root, reply) = write_in(cx, &here.view, |s| {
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
    .unwrap();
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

fn keeps_its_content_inside_the_round_corners_here(cx: &mut TestAppContext, spot: TaskSpot) {
    use malakt_mahoz::theme::{self, Choice};
    cx.update(|cx| theme::set_floating(true, cx).unwrap());
    let here = task_place(cx, spot);
    let cx = &mut here.cx(cx);
    let view = here.view.clone();
    let task = write_in(cx, &view, |s| {
        for _ in 0..40 {
            s.add_task_in(None, "q7xk2mvp")?;
        }
        s.add_task_in(None, "吾輩は猫である。")
    })
    .unwrap();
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
        reveal_composer_here(cx, &here);
        hover_task_here(cx, &here, "comment-attach");
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
        round_corners_show_what_is_around(cx, here.window, &format!("tip {spot:?} {choice:?}"));
        let view = here.view.clone();
        cx.update(|cx| view.update(cx, |v, cx| v.close_panel(cx)));
        cx.run_until_parked();
    }
}
every_task_place!(
    every_task_place_keeps_its_content_inside_the_round_corners,
    keeps_its_content_inside_the_round_corners_here
);

fn keeps_a_failed_run_inside_the_round_corners_here(cx: &mut TestAppContext, spot: TaskSpot) {
    use malakt_mahoz::ai::{self, Run, RunKind};
    use malakt_mahoz::theme::{self, Choice};
    let here = task_place(cx, spot);
    let cx = &mut here.cx(cx);
    let view = here.view.clone();
    let task = write_in(cx, &view, |s| s.add_task_in(None, "吾輩は猫である。")).unwrap();
    cx.update(|cx| {
        ai::shared(cx).update(cx, |s, cx| {
            s.runs.push(Run {
                id: "h3nd8wzr".into(),
                kind: RunKind::Arrange,
                tasks: vec![(task.id.clone(), task.title.clone().into())],
                at: malakt_core::now_ms(),
                error: Some("名前はまだ無い".into()),
                detail: ["q7xk2mvp"; 60].join("\n").into(),
                seen: true,
                items: Vec::new(),
            });
            cx.notify();
        })
    });
    open_detail_here(cx, &here, &task.id);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    click_task_here(cx, &here, "ai-log");
    for choice in [Choice::Light, Choice::Dark] {
        ui(cx, here.window, |window, cx| {
            theme::set(choice, window, cx).unwrap()
        });
        ui(cx, here.window, |window, _| {
            let found = match here.pane {
                Some(pane) => window
                    .within(("pane", pane as usize))
                    .try_find(("ai-log-run", 0usize))
                    .is_some(),
                None => window.try_find(("ai-log-run", 0usize)).is_some(),
            };
            assert!(found, "{spot:?} {choice:?}");
        });
        round_corners_show_what_is_around(cx, here.window, &format!("{spot:?} {choice:?}"));
    }
}
every_task_place!(
    every_task_place_keeps_a_failed_run_inside_the_round_corners,
    keeps_a_failed_run_inside_the_round_corners_here
);

fn open_detail_here(cx: &mut TestAppContext, here: &TaskHere, task: &str) {
    let view = here.view.clone();
    let id = task.to_owned();
    act(cx, here.window, move |window, cx| {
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
        let over = [
            "comment-submit",
            "comment-report",
            "report-write",
            "detail-title",
        ]
        .into_iter()
        .find(|id| window.try_find(*id).is_some_and(|found| found.visible()))
        .unwrap_or("detail-panel");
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

fn comments_and_completes_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let here = task_place(cx, spot);
    let cx = &mut here.cx(cx);
    let (task, me, phj6yuzl) = write_in(cx, &here.view, |s| {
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
    .unwrap();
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

    write_comment_here(cx, &here, "考もなかっ");
    reveal_composer_here(cx, &here);
    click_task_here(cx, &here, "comment-cancelled");
    let (t, comments) = task_and_comments(cx, &task.id);
    assert_eq!(t.status, Status::Cancelled, "{spot:?}");
    assert_eq!(comments[2].status, Some(Status::Cancelled), "{spot:?}");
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
    let cx = &mut here.cx(cx);
    let task = write_in(cx, &here.view, |s| {
        let me = s.create_person("q7xk2mvp", true)?.id;
        let other = s.create_person("zcqb7stw", false)?.id;
        let task = s.create_task(None, &malakt_core::TaskDraft::titled("吾輩は猫である"))?;
        s.add_comment(&task.id, Some(&other), "名前はまだ無い")?;
        s.add_comment(&task.id, Some(&me), "どこで生れたか")?;
        s.add_comment(&task.id, Some(&me), "とんと見当がつかぬ")?;
        Ok(task)
    })
    .unwrap();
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
#[gpui_kit::test]
fn a_narrow_window_puts_the_description_and_comments_higher_in_the_detail(cx: &mut TestAppContext) {
    start(cx);
    let here = task_place(cx, TaskSpot::Main);
    let cx = &mut here.cx(cx);
    let task = write_in(cx, &here.view, |s| {
        s.create_task(None, &malakt_core::TaskDraft::titled("どこで生れたか"))
    })
    .unwrap();
    open_detail_here(cx, &here, &task.id);
    let ids = [
        "detail-description",
        "p-status",
        "comment-submit",
        "subtask-input",
    ];
    let order = |cx: &mut TestAppContext| {
        let mut tops = ids.map(|id| (place_here(cx, &here, id).top(), id));
        tops.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        tops.map(|(_, id)| id)
    };
    assert_eq!(
        order(cx),
        [
            "p-status",
            "detail-description",
            "subtask-input",
            "comment-submit"
        ]
    );
    gpui_kit::VisualTestContext::from_window(here.window, cx).simulate_resize(win(390., 844.));
    cx.run_until_parked();
    assert_eq!(order(cx), ids);
}

#[gpui_kit::test]
fn a_narrow_pane_in_a_wide_window_puts_the_description_above_the_properties(
    cx: &mut TestAppContext,
) {
    start(cx);
    let here = task_place(cx, TaskSpot::Pane);
    let cx = &mut here.cx(cx);
    let task = write_in(cx, &here.view, |s| {
        s.create_task(None, &malakt_core::TaskDraft::titled("どこで生れたか"))
    })
    .unwrap();
    open_detail_here(cx, &here, &task.id);
    let above = |cx: &mut TestAppContext| {
        place_here(cx, &here, "detail-description").top() < place_here(cx, &here, "p-status").top()
    };
    assert!(!above(cx));
    gpui_kit::VisualTestContext::from_window(here.window, cx).simulate_resize(win(1000., 900.));
    cx.run_until_parked();
    ui(cx, here.window, |_, _| {});
    assert!(above(cx));
}

every_task_place!(
    every_task_place_shows_comments_as_chat_bubbles,
    shows_comments_as_chat_bubbles_here
);

fn fits_comment_bubbles_and_their_tools_to_the_lane_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let here = task_place(cx, spot);
    let cx = &mut here.cx(cx);
    let long = "吾輩は猫である。".repeat(40);
    let task = write_in(cx, &here.view, |s| {
        let me = s.create_person("q7xk2mvp", true)?.id;
        let other = s.create_person("zcqb7stw", false)?.id;
        let task = s.create_task(None, &malakt_core::TaskDraft::titled("吾輩は猫である"))?;
        s.add_comment(&task.id, Some(&other), &long)?;
        s.add_comment(&task.id, Some(&other), "名前はまだ無い")?;
        s.add_comment(&task.id, Some(&me), &long)?;
        s.add_comment(&task.id, Some(&me), "どこで生れたか")?;
        Ok(task)
    })
    .unwrap();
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
                tools.top() < bubble.top()
                    && tools.bottom() + tools.size.height / 2. > bubble.top(),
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
    let cx = &mut here.cx(cx);
    let task = write_in(cx, &here.view, |s| {
        s.create_task(None, &malakt_core::TaskDraft::titled("名前はまだ無い"))
    })
    .unwrap();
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

    ui(cx, here.window, |window, cx| strike(window, "escape", cx));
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
    let cx = &mut here.cx(cx);
    let task = write_in(cx, &here.view, |s| {
        s.create_task(None, &malakt_core::TaskDraft::titled("どこで生れたか"))
    })
    .unwrap();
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
    ui(cx, here.window, |window, cx| strike(window, "escape", cx));
    assert!(
        compose_bounds_here(cx, &here, "compose-wide").is_none(),
        "{spot:?}"
    );
    assert_eq!(
        cx.update(|cx| here.view.read(cx).editing),
        Some(Editing::Description),
        "{spot:?}"
    );
    ui(cx, here.window, |window, cx| strike(window, "escape", cx));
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
    let cx = &mut here.cx(cx);
    let task = write_in(cx, &here.view, |s| {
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
    .unwrap();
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
    ui(cx, here.window, move |window, _| {
        assert!(!visible(window, "reports-empty"))
    });
}
every_task_place!(every_task_place_writes_a_report_here, writes_a_report_here);

fn drop_here(
    cx: &mut TestAppContext,
    here: &TaskHere,
    id: impl Into<gpui_kit::ElementId>,
    paths: Vec<std::path::PathBuf>,
) {
    use gpui_kit::{ExternalPaths, FileDropEvent};
    drop_event_here(cx, here, id, move |position| FileDropEvent::Entered {
        position,
        paths: ExternalPaths(paths.into()),
    });
}

fn drop_text_here(
    cx: &mut TestAppContext,
    here: &TaskHere,
    id: impl Into<gpui_kit::ElementId>,
    text: &str,
) {
    use gpui_kit::{ExternalText, FileDropEvent};
    let text = text.to_owned();
    drop_event_here(cx, here, id, move |position| FileDropEvent::TextEntered {
        position,
        text: ExternalText(text),
    });
}

fn drop_event_here(
    cx: &mut TestAppContext,
    here: &TaskHere,
    id: impl Into<gpui_kit::ElementId>,
    entered: impl FnOnce(gpui_kit::Point<Pixels>) -> gpui_kit::FileDropEvent,
) {
    use gpui_kit::{FileDropEvent, PlatformInput};
    let pane = here.pane;
    let id = id.into();
    ui(cx, here.window, move |window, cx| {
        let position = match pane {
            Some(pane) => window.within(("pane", pane as usize)).find(id),
            None => window.find(id),
        }
        .bounds()
        .center();
        window.dispatch_event(PlatformInput::FileDrop(entered(position)), cx);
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

fn takes_dropped_links_and_files_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let here = task_place(cx, spot);
    let cx = &mut here.cx(cx);
    click_task_here(cx, &here, "quick-add");
    for title in ["それは", "た時ば"] {
        ui(cx, here.window, |window, cx| {
            type_text(window, title, cx);
            strike(window, "enter", cx);
        });
    }
    let ids: Vec<String> = cx.update(|cx| {
        let v = here.view.read(cx);
        v.visible.iter().map(|&i| v.tasks[i].id.clone()).collect()
    });
    let urls = |cx: &mut TestAppContext, id: &str| {
        cx.update(|cx| db::shared(cx).read(cx).store.task(id).unwrap().urls)
    };
    let attachments = |cx: &mut TestAppContext, id: &str| {
        cx.update(|cx| db::shared(cx).read(cx).store.attachments(id).unwrap())
    };

    drop_text_here(
        cx,
        &here,
        ("title", 1usize),
        "吾輩は猫である。 https://q7xk2mvp.example/a",
    );
    assert_eq!(
        urls(cx, &ids[1]),
        ["https://q7xk2mvp.example/a"],
        "{spot:?}"
    );
    drop_text_here(cx, &here, ("title", 0usize), "吾輩は猫である。");
    assert!(urls(cx, &ids[0]).is_empty(), "{spot:?}");
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("q7xk2mvp.txt");
    std::fs::write(&file, "吾輩は猫である。").unwrap();
    drop_here(cx, &here, ("title", 1usize), vec![file]);
    cx.run_until_parked();
    let added = attachments(cx, &ids[1]);
    assert_eq!(added.len(), 1, "{spot:?}");
    assert_eq!(added[0].name, "q7xk2mvp.txt", "{spot:?}");
    assert!(attachments(cx, &ids[0]).is_empty(), "{spot:?}");

    open_detail_here(cx, &here, &ids[0]);
    drop_text_here(
        cx,
        &here,
        "task-urls",
        "https://w3nd8r.example/b\nhttps://q7xk2mvp.example/a",
    );
    assert_eq!(
        urls(cx, &ids[0]),
        ["https://w3nd8r.example/b", "https://q7xk2mvp.example/a"],
        "{spot:?}"
    );
    assert!(found_here(cx, &here, ("task-url", 1usize)), "{spot:?}");
    reveal_composer_here(cx, &here);
    drop_text_here(cx, &here, "comment-body", "名前はまだ無い。");
    assert_eq!(comment_text(cx, &here), "名前はまだ無い。", "{spot:?}");
    assert_eq!(urls(cx, &ids[0]).len(), 2, "{spot:?}");
}
every_task_place!(
    every_task_place_takes_dropped_links_and_files,
    takes_dropped_links_and_files_here
);

fn place_here(
    cx: &mut TestAppContext,
    here: &TaskHere,
    id: impl Into<gpui_kit::ElementId>,
) -> gpui_kit::Bounds<Pixels> {
    let pane = here.pane;
    let id = id.into();
    let mut at = gpui_kit::Bounds::default();
    ui(cx, here.window, |window, _| {
        at = match pane {
            Some(pane) => window.within(("pane", pane as usize)).find(id),
            None => window.find(id),
        }
        .bounds();
    });
    at
}

fn mouse_drag_here(
    cx: &mut TestAppContext,
    here: &TaskHere,
    from: impl Into<gpui_kit::ElementId>,
    to: gpui_kit::Point<Pixels>,
) {
    use gpui_kit::{point, Modifiers, MouseButton, VisualTestContext};
    let from = place_here(cx, here, from).center();
    let mut v = VisualTestContext::from_window(here.window, cx);
    v.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    v.update(|window, cx| window.render_frame(cx));
    for step in 1..=4 {
        let t = step as f32 / 4.;
        let at = point(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t);
        v.simulate_mouse_move(at, MouseButton::Left, Modifiers::default());
        v.update(|window, cx| window.render_frame(cx));
    }
    v.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    v.run_until_parked();
}

fn drags_link_chips_to_other_places_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let here = task_place(cx, spot);
    let cx = &mut here.cx(cx);
    click_task_here(cx, &here, "quick-add");
    for title in ["それは", "た時ば"] {
        ui(cx, here.window, |window, cx| {
            type_text(window, title, cx);
            strike(window, "enter", cx);
        });
    }
    let ids: Vec<String> = cx.update(|cx| {
        let v = here.view.read(cx);
        v.visible.iter().map(|&i| v.tasks[i].id.clone()).collect()
    });
    let urls = |cx: &mut TestAppContext, id: &str| {
        cx.update(|cx| db::shared(cx).read(cx).store.task(id).unwrap().urls)
    };
    cx.update(|cx| {
        here.view.update(cx, |v, cx| {
            v.set_panel_width(malakt_mahoz::state::PANEL_MIN, cx)
        })
    });
    gpui_kit::VisualTestContext::from_window(here.window, cx).simulate_resize(win(2400., 900.));
    cx.run_until_parked();
    open_detail_here(cx, &here, &ids[0]);
    drop_text_here(cx, &here, "task-urls", "https://q7xk2mvp.example/a");

    let row = place_here(cx, &here, ("title", 1usize));
    let detail = place_here(cx, &here, "detail-panel");
    let x = (row.left() + px(4.)).min(detail.left() - px(6.));
    mouse_drag_here(
        cx,
        &here,
        ("task-url", 0usize),
        gpui_kit::point(x, row.center().y),
    );
    assert_eq!(
        urls(cx, &ids[1]),
        ["https://q7xk2mvp.example/a"],
        "{spot:?}"
    );
    assert_eq!(
        urls(cx, &ids[0]),
        ["https://q7xk2mvp.example/a"],
        "{spot:?}"
    );

    assert_eq!(
        cx.update(|cx| malakt_mahoz::far_drag::chip_in(here.window, cx)),
        None,
        "{spot:?}"
    );
}
every_task_place!(
    every_task_place_drags_link_chips_to_other_places,
    drags_link_chips_to_other_places_here
);

fn attaches_files_into_comments_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let here = task_place(cx, spot);
    let cx = &mut here.cx(cx);
    let task = write_in(cx, &here.view, |s| {
        s.create_task(None, &malakt_core::TaskDraft::titled("煮て食うとい"))
    })
    .unwrap();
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
        strike(window, key("ctrl-end", "cmd-down"), cx)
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
        strike(window, "secondary-v", cx);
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
        strike(window, "secondary-v", cx);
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
    look(cx, here.window, move |window, cx| {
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
    let cx = &mut here.cx(cx);
    let task = write_in(cx, &here.view, |s| {
        let task = s.create_task(
            None,
            &malakt_core::TaskDraft {
                title: "じめした所でニャーニ".into(),
                description: "吾輩は猫である。\n\n```yaml\nq7xk2mvp: 1\nzr4w: 2\n```".into(),
                ..Default::default()
            },
        )?;
        s.add_comment(&task.id, None, "名前はまだ無い。\n\n```\nh8tn3c\n```")?;
        Ok(task)
    })
    .unwrap();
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
    for choice in [
        malakt_mahoz::theme::Choice::Light,
        malakt_mahoz::theme::Choice::Dark,
    ] {
        ui(cx, here.window, |window, cx| {
            malakt_mahoz::theme::set(choice, window, cx).unwrap()
        });
        round_corners_show_what_is_around(cx, here.window, &format!("{spot:?} {choice:?}"));
    }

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

fn copies_marks_of_each(cx: &mut TestAppContext, spot: TaskSpot, cases: &[(&str, f32, &str)]) {
    let here = task_place(cx, spot);
    let cx = &mut here.cx(cx);
    let pane = here.pane;
    for &(description, x, copied) in cases {
        let task = write_in(cx, &here.view, |s| {
            s.create_task(
                None,
                &malakt_core::TaskDraft {
                    title: "じめした所でニャーニ".into(),
                    description: description.into(),
                    ..Default::default()
                },
            )
        })
        .unwrap();
        open_detail_here(cx, &here, &task.id);
        scroll_detail_to(cx, &here, "detail-description");
        let mut origin = Point::default();
        look(cx, here.window, |window, _| {
            let window = match pane {
                Some(pane) => window.within(("pane", pane as usize)),
                None => window.within("main-view"),
            };
            origin = window.find("detail-description").bounds().origin;
        });
        let at = origin + gpui_kit::point(px(x), px(14.));
        let mut v = gpui_kit::VisualTestContext::from_window(here.window, cx);
        v.simulate_event(gpui_kit::MouseDownEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::default(),
            click_count: 2,
            first_mouse: false,
        });
        v.simulate_event(gpui_kit::MouseUpEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::default(),
            click_count: 2,
        });
        v.run_until_parked();
        act(cx, here.window, |window, cx| {
            strike(window, "secondary-c", cx)
        });
        assert_eq!(
            cx.update(|cx| cx.read_from_clipboard().and_then(|item| item.text()))
                .as_deref(),
            Some(copied),
            "{spot:?} {description}"
        );
    }
}

fn copies_heading_and_bold_marks_here(cx: &mut TestAppContext, spot: TaskSpot) {
    copies_marks_of_each(
        cx,
        spot,
        &[
            ("## q7xk2mvp", 16., "## q7xk2mvp"),
            ("## q7xk2mvp zr4wh8tn", 16., "q7xk2mvp"),
            ("**q7xk2mvp**", 16., "**q7xk2mvp**"),
            ("**q7xk2mvp zr4wh8tn**", 16., "q7xk2mvp"),
        ],
    );
}
every_task_place!(
    every_task_place_copies_heading_and_bold_marks_only_with_a_whole_element,
    copies_heading_and_bold_marks_here
);

fn copies_link_list_and_code_marks_here(cx: &mut TestAppContext, spot: TaskSpot) {
    copies_marks_of_each(
        cx,
        spot,
        &[
            (
                "[q7xk2mvp](https://h8tn3c.example)",
                16.,
                "[q7xk2mvp](https://h8tn3c.example)",
            ),
            (
                "[q7xk2mvp zr4wh8tn](https://h8tn3c.example)",
                16.,
                "q7xk2mvp",
            ),
            ("- q7xk2mvp", 40., "- q7xk2mvp"),
            ("- q7xk2mvp zr4wh8tn", 40., "q7xk2mvp"),
            ("`q7xk2mvp`", 16., "q7xk2mvp"),
        ],
    );
}
every_task_place!(
    every_task_place_copies_link_list_and_code_marks_only_with_a_whole_element,
    copies_link_list_and_code_marks_here
);

fn comments_on_a_selected_part_of_the_description_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let here = task_place(cx, spot);
    let cx = &mut here.cx(cx);
    let description = "たから別段、種族であったそうだこの書生というのは時々我々を捕";
    let task = write_in(cx, &here.view, |s| {
        s.create_task(
            None,
            &malakt_core::TaskDraft {
                title: "じめした所でニャーニ".into(),
                description: description.into(),
                ..Default::default()
            },
        )
    })
    .unwrap();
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
    let reveal = |cx: &mut TestAppContext| {
        let view = here.view.clone();
        ui(cx, here.window, move |window, cx| {
            let top = description_top(window).y;
            view.update(cx, |v, _| {
                let viewport = v.detail_scroll.bounds().origin.y;
                let offset = v.detail_scroll.offset();
                v.detail_scroll
                    .set_offset(gpui_kit::point(px(0.), offset.y + viewport - top));
            });
        });
    };
    reveal(cx);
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
        reveal(cx);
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

fn opens_an_attachment_in_a_tab_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let mut owner = cx.clone();
    let here = task_place(cx, spot);
    let mut on = here.cx(cx);
    let cx = &mut on;
    let (task, pdf) = write_in(cx, &here.view, |s| {
        let task = s.create_task(None, &malakt_core::TaskDraft::titled("じめした所で"))?;
        let pdf = s.add_attachment(&task.id, None, "q7xk2mvp.pdf", b"%PDF-1.4 q7xk2mvp")?;
        let description = format!(
            "[たから別段種族であった]({}) そうだこの書生というのは時々我々を捕",
            malakt_core::attachmentlink::url(&pdf.id)
        );
        s.update_task(
            &task.id,
            &malakt_core::TaskDraft {
                title: "じめした所で".into(),
                description,
                ..Default::default()
            },
        )?;
        Ok((task, pdf))
    })
    .unwrap();
    let url = malakt_mahoz::attachment_page::page_url(&pdf.id, &pdf.name);
    open_detail_here(cx, &here, &task.id);
    let pages = |owner: &mut TestAppContext, popup: bool| {
        owner.update(|cx| {
            malakt_mahoz::term::shared(cx)
                .read(cx)
                .pages
                .iter()
                .filter(|p| p.popup == popup && p.url == url)
                .map(|p| p.task.clone())
                .collect::<Vec<_>>()
        })
    };
    let view = here.view.clone();
    let pdf_id = pdf.id.clone();
    ui(cx, here.window, move |window, cx| {
        view.update(cx, |v, cx| v.view_attachment(&pdf_id, window, cx))
    });
    pump(cx, &mut owner);
    assert_eq!(
        pages(&mut owner, false),
        [Some(task.id.clone())],
        "{spot:?}"
    );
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
    let right_click = |cx: &mut TestAppContext| {
        let mut at = Point::default();
        ui(cx, here.window, |window, _| {
            at = description_top(window) + gpui_kit::point(px(30.), px(12.))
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
            "アプリで開く",
            "リンクをコピー",
        ] {
            assert!(
                window.try_find_by_label(label).is_some(),
                "{spot:?}: {label}"
            );
        }
        assert!(
            window.try_find_by_label("ブラウザで開く").is_none(),
            "{spot:?}"
        );
    });
    pick(cx, here.window, "リンクをコピー");
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()),
        Some(malakt_core::attachmentlink::url(&pdf.id)),
        "{spot:?}"
    );
    let choose = |cx: &mut TestAppContext, owner: &mut TestAppContext, label: &str| {
        right_click(cx);
        pick(cx, here.window, label);
        pump(cx, owner);
    };
    choose(cx, &mut owner, "リンクを開く");
    assert_eq!(pages(&mut owner, false).len(), 1, "{spot:?}");
    choose(cx, &mut owner, "リンクを新しいタブで開く");
    assert_eq!(pages(&mut owner, false).len(), 2, "{spot:?}");

    let windows = cx.update(|cx| cx.windows());
    choose(cx, &mut owner, "リンクを新しいウィンドウで開く");
    pump(cx, &mut owner);
    assert_eq!(pages(&mut owner, false).len(), 2, "{spot:?}");
    assert_eq!(pages(&mut owner, true).len(), 1, "{spot:?}");
    let opened = cx
        .update(|cx| cx.windows())
        .into_iter()
        .filter(|w| !windows.contains(w))
        .count();
    assert_eq!(opened, 1, "{spot:?}");
}
every_task_place!(
    every_task_place_opens_an_attachment_in_a_tab_here,
    opens_an_attachment_in_a_tab_here
);

fn picks_mentions_by_keys_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let here = task_place(cx, spot);
    let cx = &mut here.cx(cx);
    let task = write_in(cx, &here.view, |s| {
        s.create_person("Epjomkef", false)?;
        s.create_person("Hiuc3lgt", false)?;
        s.create_task(None, &malakt_core::TaskDraft::titled("食うという話で"))
    })
    .unwrap();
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
        strike(window, key("ctrl-end", "cmd-down"), cx)
    });
    assert_eq!(
        names(cx),
        ["Epjomkef", "Hiuc3lgt", "自分", "AI bot"],
        "{spot:?}"
    );
    assert_eq!(active(cx), 0, "{spot:?}");
    ui(cx, here.window, |window, cx| strike(window, "up", cx));
    assert_eq!(active(cx), 3, "{spot:?}");
    ui(cx, here.window, |window, cx| strike(window, "down", cx));
    assert_eq!(active(cx), 0, "{spot:?}");
    ui(cx, here.window, |window, cx| strike(window, "down", cx));
    assert_eq!(active(cx), 1, "{spot:?}");
    ui(cx, here.window, |window, cx| strike(window, "enter", cx));
    assert_eq!(
        comment_text(cx, &here),
        "我々を捕えて煮 @Hiuc3lgt ",
        "{spot:?}"
    );
    assert!(names(cx).is_empty(), "{spot:?}");

    ui(cx, here.window, |window, cx| type_text(window, "@e", cx));
    assert_eq!(names(cx), ["Epjomkef"], "{spot:?}");
    ui(cx, here.window, |window, cx| strike(window, "tab", cx));
    assert_eq!(
        comment_text(cx, &here),
        "我々を捕えて煮 @Hiuc3lgt @Epjomkef ",
        "{spot:?}"
    );

    ui(cx, here.window, |window, cx| type_text(window, "@", cx));
    assert_eq!(names(cx).len(), 4, "{spot:?}");
    ui(cx, here.window, |window, cx| strike(window, "escape", cx));
    assert!(names(cx).is_empty(), "{spot:?}");
    assert!(
        cx.update(|cx| here.view.read(cx).panel.is_some()),
        "{spot:?}"
    );
    ui(cx, here.window, |window, cx| type_text(window, "h", cx));
    assert_eq!(names(cx), ["Hiuc3lgt"], "{spot:?}");
    ui(cx, here.window, |window, cx| {
        type_text(window, "iuc3lgt ", cx)
    });
    assert!(names(cx).is_empty(), "{spot:?}");
    ui(cx, here.window, |window, cx| strike(window, "enter", cx));
    assert!(
        comment_text(cx, &here).ends_with("@hiuc3lgt \n"),
        "{spot:?}"
    );
}
every_task_place!(
    every_task_place_picks_mentions_by_keys_here,
    picks_mentions_by_keys_here
);

fn shows_bot_faces_in_mentions_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let here = task_place(cx, spot);
    let cx = &mut here.cx(cx);
    let task = write_in(cx, &here.view, |s| {
        s.create_person("Epjomkef", false)?;
        s.create_ai_bot("Hiuc3lgt", "")?;
        s.create_task(None, &malakt_core::TaskDraft::titled("食うという話で"))
    })
    .unwrap();
    open_detail_here(cx, &here, &task.id);
    write_comment_here(cx, &here, "我々を捕えて煮 @");
    let names: Vec<String> = cx.update(|cx| {
        here.view
            .read(cx)
            .mention_candidates(cx)
            .into_iter()
            .map(|p| p.name().to_owned())
            .collect()
    });
    assert_eq!(
        names,
        ["Epjomkef", "自分", "AI bot", "Hiuc3lgt"],
        "{spot:?}"
    );
    reveal_composer_here(cx, &here);
    let pane = here.pane;
    ui(cx, here.window, move |window, _| {
        let window = match pane {
            Some(pane) => window.within(("pane", pane as usize)),
            None => window.within("main-view"),
        };
        let shown = |id: (&'static str, usize)| window.try_find(id).is_some_and(|e| e.visible());
        let faces: Vec<bool> = (0..4).map(|i| shown(("mention-face", i))).collect();
        let stars: Vec<bool> = (0..4).map(|i| shown(("mention-main", i))).collect();
        assert_eq!(faces, [true, true, true, true], "{spot:?}");
        assert_eq!(stars, [false, false, true, false], "{spot:?}");
        let chip = window.find(("mention", 2usize)).bounds();
        let face = window.find(("mention-face", 2usize)).bounds();
        assert!(chip.contains(&face.origin), "{spot:?}");
        assert!(
            face.right() < window.find(("mention-main", 2usize)).bounds().left(),
            "{spot:?}"
        );
    });
}
fn shows_picked_mentions_with_faces_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let_bots_answer(cx);
    let here = task_place(cx, spot);
    let cx = &mut here.cx(cx);
    let (task, bot) = write_in(cx, &here.view, |s| {
        let bot = s.create_ai_bot("Hiuc3lgt", "")?;
        let task = s.create_task(None, &malakt_core::TaskDraft::titled("食うという話で"))?;
        s.add_comment(&task.id, None, "@Hiuc3lgt 我々を捕えて煮")?;
        Ok((task, bot))
    })
    .unwrap();
    open_detail_here(cx, &here, &task.id);
    let tokens = |cx: &mut TestAppContext| -> Vec<(String, String, usize)> {
        cx.update(|cx| {
            here.view
                .read(cx)
                .inputs
                .comment
                .read(cx)
                .tokens()
                .iter()
                .map(|span| {
                    (
                        span.token().id().to_string(),
                        span.token().text().to_string(),
                        span.range().start,
                    )
                })
                .collect()
        })
    };
    write_comment_here(cx, &here, "@Hiu");
    focus_comment_here(cx, &here);
    ui(cx, here.window, |window, cx| {
        strike(window, key("ctrl-end", "cmd-down"), cx)
    });
    assert!(tokens(cx).is_empty(), "{spot:?}");
    ui(cx, here.window, |window, cx| strike(window, "enter", cx));
    assert_eq!(comment_text(cx, &here), "@Hiuc3lgt ", "{spot:?}");
    assert_eq!(
        tokens(cx),
        [(format!("bot/{}", bot.id), "@Hiuc3lgt".to_owned(), 0)],
        "{spot:?}"
    );
    reveal_composer_here(cx, &here);
    let pane = here.pane;
    ui(cx, here.window, move |window, _| {
        let window = match pane {
            Some(pane) => window.within(("pane", pane as usize)),
            None => window.within("main-view"),
        };
        assert!(window.find(("mention-token", 0usize)).visible(), "{spot:?}");
        assert!(
            window.try_find(("mention-chip", 0usize)).is_some(),
            "{spot:?}"
        );
    });
}
fn suggests_kana_names_by_romaji_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let here = task_place(cx, spot);
    let cx = &mut here.cx(cx);
    let task = write_in(cx, &here.view, |s| {
        s.create_ai_bot("ニャーニャー", "")?;
        s.create_person("しかも", false)?;
        s.create_task(None, &malakt_core::TaskDraft::titled("食うという話で"))
    })
    .unwrap();
    open_detail_here(cx, &here, &task.id);
    let names = |cx: &mut TestAppContext, text: &str| -> Vec<String> {
        write_comment_here(cx, &here, text);
        cx.update(|cx| {
            here.view
                .read(cx)
                .mention_candidates(cx)
                .into_iter()
                .map(|p| p.name().to_owned())
                .collect()
        })
    };
    for query in ["@ny", "@にゃ", "@ニャ"] {
        assert_eq!(names(cx, query), ["ニャーニャー"], "{spot:?} {query}");
    }
    for query in ["@sh", "@si", "@し"] {
        assert_eq!(names(cx, query), ["しかも"], "{spot:?} {query}");
    }
    names(cx, "@ny");
    focus_comment_here(cx, &here);
    ui(cx, here.window, |window, cx| {
        strike(window, key("ctrl-end", "cmd-down"), cx)
    });
    ui(cx, here.window, |window, cx| strike(window, "enter", cx));
    assert_eq!(comment_text(cx, &here), "@ニャーニャー ", "{spot:?}");
}
every_task_place!(
    every_task_place_suggests_kana_names_by_romaji_here,
    suggests_kana_names_by_romaji_here
);

every_task_place!(
    every_task_place_shows_picked_mentions_with_faces_here,
    shows_picked_mentions_with_faces_here
);

every_task_place!(
    every_task_place_shows_bot_faces_in_mentions_here,
    shows_bot_faces_in_mentions_here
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
    let cx = &mut here.cx(cx);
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
            strike(window, "secondary-c", cx)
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
    let cx = &mut here.cx(cx);
    let (task, me, phj6yuzl) = write_in(cx, &here.view, |s| {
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
    .unwrap();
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
    let_bots_answer(cx);
    let mut parent = cx.clone();
    let here = task_place(cx, spot);
    let cx = &mut here.cx(cx);
    let task = write_in(cx, &here.view, |s| {
        s.create_task(None, &malakt_core::TaskDraft::titled("食うという話で"))
    })
    .unwrap();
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
    let (ids, ws) = write_in(cx, &root, |s| {
        let ws = s.create_workspace(None, "q7xk2mvp")?.id;
        let mut ids = Vec::new();
        for (title, at) in [("も思わなか", None), ("種族であった", Some(ws.as_str()))] {
            let draft = malakt_core::TaskDraft::titled(title);
            ids.push(s.create_task(at, &draft)?.id);
        }
        Ok((ids, ws))
    })
    .unwrap();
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
    ui(cx, here.window, |window, cx| {
        type_text(window, "種族であ", cx)
    });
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
    write_in(cx, &left, |s| {
        for title in titles {
            s.add_task_in(None, title)?;
        }
        Ok(())
    })
    .unwrap();
    click(cx, window, "nav-all");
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
        type_text(window, "2時間", cx);
        strike(window, "enter", cx);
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
        strike(window, "down", cx);
        strike(window, "shift-down", cx);
    });
    assert_eq!(panes.both(cx, |v| v.selected.len()), (0, 2));
    assert_eq!(panes.both(cx, |v| v.cursor.is_some()), (false, true));

    panes.click(cx, false, "quick-add");
    ui(cx, panes.window, |window, cx| {
        type_text(window, "浮いた時ば", cx);
        strike(window, "enter", cx);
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
    let (ws, task) = write_in(cx, &view, |s| {
        let ws = s.create_workspace(None, "一番獰悪な")?;
        let task = s.add_task_in(Some(&ws.id), "当がつかぬ何で")?;
        Ok((ws.id, task.id))
    })
    .unwrap();
    let to = ws.clone();
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(to), cx)));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("q4kt9zmd.zip");

    click(cx, window, "ws-export");
    assert!(cx.did_prompt_for_new_path());
    let chosen = path.clone();
    cx.simulate_new_path_selection(move |_| Some(chosen));
    cx.run_until_parked();
    assert!(path.exists());

    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.modal = Modal::DeleteTasks(vec![task.clone()]);
            v.confirm_delete_tasks(cx);
        })
    });
    assert!(all_tasks(cx).is_empty());

    click(cx, window, "ws-import");
    assert!(cx.did_prompt_for_paths());
    let chosen = path.clone();
    cx.simulate_path_prompt_response(move |_| Some(vec![chosen]));
    cx.run_until_parked();
    let tasks = all_tasks(cx);
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].id, task);

    click(cx, window, "ws-export");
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
    click(cx, window, "nav-all");
    click(cx, window, ("title", 0usize));
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("w3xr8kqa.txt");
    std::fs::write(&file, "あとで聞くとそれは").unwrap();

    click(cx, window, "att-add");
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
    click(cx, window, ("att-save", 0usize));
    let to = saved.clone();
    cx.simulate_new_path_selection(move |_| Some(to));
    cx.run_until_parked();
    assert_eq!(
        std::fs::read_to_string(&saved).unwrap(),
        "あとで聞くとそれは"
    );

    click(cx, window, "comment-attach");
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

    click(cx, window, "att-add");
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
    let ws = write_in(cx, &view, |s| {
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
    .unwrap();
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(ws), cx)));
    ui(cx, window, |window, cx| tap(window, ("title", 0usize), cx));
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
        ui(cx, window, |window, cx| tap(window, id, cx));
    };
    let day = |date: NaiveDate| -> gpui_kit::ElementId {
        ("date-day", date.num_days_from_ce() as usize).into()
    };
    let press = |cx: &mut TestAppContext, key: &'static str| {
        ui(cx, window, |window, cx| strike(window, key, cx));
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
    click(cx, window, "nav-all");
    click(cx, window, ("title", 0usize));
    let dir = tempfile::tempdir().unwrap();
    let picture = dir.path().join("m2fq7xcd.png");
    image::RgbaImage::from_pixel(3000, 6000, image::Rgba([20, 80, 160, 255]))
        .save(&picture)
        .unwrap();
    cx.update(|cx| view.update(cx, |v, cx| v.attach_paths(&[picture], cx)));
    cx.run_until_parked();
    let id = all_tasks(cx).remove(0).id;
    let attached = store(cx, |s| s.attachments(&id).unwrap()).remove(0);
    click(cx, window, ("att-open", 0usize));
    let page = malakt_mahoz::attachment_page::page_url(&attached.id, &attached.name);
    cx.update(|cx| {
        let terms = malakt_mahoz::term::shared(cx).read(cx);
        assert_eq!(
            terms.active_page().map(|p| p.url.as_str()),
            Some(page.as_str())
        );
        assert_eq!(
            terms.active_page().map(|p| p.label()),
            Some("m2fq7xcd.png".into())
        );
    });
    assert!(!cx
        .update_window(window, |_, window, cx| malakt_mahoz::image_view::is_open(
            window, cx
        ))
        .unwrap());
    let copy = cx.update(|cx| view.read(cx).opened_copy(&attached.id, cx).unwrap());
    let show = |cx: &mut TestAppContext| {
        let copy = copy.clone();
        ui(cx, window, move |window, cx| {
            malakt_mahoz::image_view::open(copy, "m2fq7xcd.png", window, cx)
        });
    };
    show(cx);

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

    press(cx, window, "+");
    let (fits, scale, _) = state(cx);
    assert!(!fits);
    assert!((scale - fit * 1.25).abs() < 1e-4, "{scale}");
    press(cx, window, "-");
    assert!((state(cx).1 - fit).abs() < 1e-4);
    press(cx, window, "0");
    assert!(state(cx).0);
    press(cx, window, "0");
    assert_eq!(state(cx).1, 1.);
    click(cx, window, "image-zoom-out");
    assert!((state(cx).1 - 0.8).abs() < 1e-4);
    click(cx, window, "image-fit");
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

    press(cx, window, "0");
    press(cx, window, "0");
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

    double_click(cx, window, "image-view-picture");
    assert!(state(cx).0);
    double_click(cx, window, "image-view-picture");
    assert_eq!(state(cx).1, 1.);
    click(cx, window, "image-fit");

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

    show(cx);
    press(cx, window, "escape");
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
    write_in(cx, &view, |s| {
        for n in 0..25 {
            s.add_task_in(None, &format!("k{n:02}x7q"))?;
        }
        Ok(())
    })
    .unwrap();
    click(cx, window, "nav-all");
    ui(cx, window, |window, cx| {
        view.read(cx).focus.clone().focus(window, cx)
    });
    let cursor = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).cursor_index());
    let press =
        |cx: &mut TestAppContext, key: &str| ui(cx, window, |window, cx| strike(window, key, cx));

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
    click(cx, window, "dialog-close");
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
    let (parent, child) = write_in(cx, &view, |s| {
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
    .unwrap();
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

    click(cx, window, "history");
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
    let (top, first, second) = write_in(cx, &view, |s| {
        let top = s.create_workspace(None, "z4mq8tpa")?;
        let first = s.create_workspace(Some(&top.id), "h2vk9rcx")?;
        let second = s.create_workspace(Some(&top.id), "p7nw3yeb")?;
        s.add_task_in(Some(&top.id), "した所でニャー")?;
        s.add_task_in(Some(&first.id), "のは時々我々")?;
        s.add_task_in(Some(&second.id), "食うという")?;
        Ok((top.id, first.id, second.id))
    })
    .unwrap();
    let to = top.clone();
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(to), cx)));
    click(cx, window, "open-stats");
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.modal, Modal::Stats(Some(top.clone())));
        let groups: Vec<&str> = v
            .stats_view
            .as_ref()
            .unwrap()
            .report
            .groups
            .iter()
            .map(|(name, _)| name.as_str())
            .collect();
        assert_eq!(groups, ["h2vk9rcx", "p7nw3yeb", "このワークスペース"]);
    });
    click(cx, window, ("stats-period", 0usize));
    cx.update(|cx| assert_eq!(view.read(cx).stats_period, Period::Week));
    click(cx, window, ("stats-period", 4usize));
    cx.update(|cx| assert_eq!(view.read(cx).stats_period, Period::All));

    let basis =
        |cx: &mut TestAppContext, id: &str| store(cx, |s| s.workspace(id).unwrap().time_basis);
    click(cx, window, "stats-basis");
    pick(cx, window, "PR を作った時");
    assert_eq!(
        basis(cx, &top),
        Some(Basis::new(StartBasis::PrOpened, Basis::STANDARD.end))
    );
    click(cx, window, "stats-basis");
    pick(
        cx,
        window,
        &format!("標準に合わせる（{}）", Basis::STANDARD.label()),
    );
    assert_eq!(basis(cx, &top), None);
    assert_eq!(basis(cx, &first), None);
    assert_eq!(basis(cx, &second), None);

    cx.update(|cx| view.update(cx, |v, cx| v.dismiss(cx)));
    click(cx, window, "nav-all");
    click(cx, window, "open-stats");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Stats(None)));
    click(cx, window, "stats-basis");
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
    open_section(cx, window, view, section);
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
    ui(b, window, |window, cx| tap(window, "caldav-sync", cx));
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
    let cards = [told(a, &main_view), told(b, &view)].concat();
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert!(cards[0].contains(&shown), "{cards:?}");
    assert!(!child_synced.load(std::sync::atomic::Ordering::SeqCst));

    ui(b, window, |window, cx| {
        tap(window, ("caldav-remove", 0usize), cx)
    });
    ui(b, window, |window, cx| {
        tap(window, "account-remove-yes", cx)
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
    assert!(!offers_update(b, window));
    b.update(|cx| assert_eq!(malakt_mahoz::update::menu_label(cx), None));

    let root = tempfile::tempdir().unwrap();
    let staged = staged_update(root.path());
    let (checked, installed) = updater(a, Ok(Some(staged.clone())), Err("r4kz8wqn"));
    pump(a, b);
    assert_eq!(checked.lock().unwrap().len(), 1);
    assert!(offers_update(b, window), "親が取ってきた版が子に出ない");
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
    assert!(!offers_update(a, main));
    assert!(!offers_update(b, window));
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
    assert!(offers_update(a, main));
    assert!(offers_update(b, window));

    click(b, window, "open-settings");
    ui(b, window, |window, cx| {
        tap(window, "settings-update-now", cx)
    });
    pump(a, b);
    assert!(installed.lock().unwrap().is_empty());
    a.executor().advance_clock(malakt_mahoz::update::SHOWN);
    pump(a, b);
    assert_eq!(
        *installed.lock().unwrap(),
        ["0.2.0"],
        "子の「更新」で親が入れ替えない"
    );
    assert!(!staged.dir.exists());
    click(b, window, "dialog-close");
    assert_eq!([told(a, &main_view), told(b, &view)].concat(), ["r4kz8wqn"]);
    assert!(!offers_update(b, window));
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
        assert_eq!([told(a, &main_view), told(b, &view)].concat(), ["k2vq8xmz"]);
        wait_sub_closed(b, window);
        ui(b, window, |window, cx| tap(window, "dialog-close", cx));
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
    use malakt_mahoz::mcp_http::{self, Config, PortMode};
    use malakt_mahoz::state::CustomizeSection;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    let free = free_port();
    mcp_http::save(
        &mut Store::open(&path).unwrap(),
        &Config {
            autostart: false,
            mode: PortMode::Fixed,
            port: free,
            ..Config::default()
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

    ui(b, window, |window, cx| tap(window, "mcp-http-start", cx));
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

    ui(a, main, |window, cx| tap(window, "mcp-http-stop", cx));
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
                    ..Config::default()
                },
            )
            .unwrap()
        })
    });
    ui(b, window, |window, cx| tap(window, "mcp-http-start", cx));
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
        tap(window, ("mcp-http-port-mode", 0usize), cx)
    });
    ui(b, window, |window, cx| tap(window, "mcp-http-start", cx));
    pump(a, b);
    let opened = port(a).expect("自動のポートで、親でサーバーが動く");
    assert_eq!(port(b), Some(opened));
    assert_eq!(store(a, |s| mcp_http::config(s).unwrap()).port, opened);
    http_error_is_clear(b, &view);
    ui(b, window, |window, cx| tap(window, "mcp-http-stop", cx));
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
    use malakt_mahoz::state::AiEditor;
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
    press(cx, window, "escape");

    menu(cx, "設定");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::WorkspaceSettings(ws.id.clone())));
    cx.update(|cx| view.update(cx, |v, cx| v.dismiss(cx)));

    for (label, editor) in [
        ("スキル", AiEditor::Skills),
        ("ルーティン", AiEditor::Routines),
        ("定時タスク", AiEditor::Schedules),
    ] {
        menu(cx, label);
        cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::AiEditor(editor), "{label}"));
        cx.update(|cx| view.update(cx, |v, cx| v.dismiss(cx)));
    }

    menu(cx, "コピー");
    assert_eq!(
        cx.update(|cx| cx.read_from_clipboard().and_then(|c| c.text())),
        Some(malakt_core::wslink::url(&ws.id))
    );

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
    press(cx, window, "escape");

    menu(cx, "削除");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::DeleteWorkspace(ws.id.clone())));
    click(cx, window, "confirm-delete-workspace");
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
    use malakt_core::view::{Sort, TimeFilter, WorkspaceFilter};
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
    click(cx, window, "nav-all");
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

    click(cx, window, "filters-toggle");
    click(cx, window, "f-time");
    pick(cx, window, "予想工数あり");
    cx.update(|cx| assert_eq!(view.read(cx).query.time, Some(TimeFilter::Estimated)));
    assert_eq!(titles(cx), ["b3mk"]);
    click(cx, window, "f-time");
    pick(cx, window, "予想工数なし");
    assert_eq!(titles(cx), ["q8tz"]);
    click(cx, window, "f-time-clear");
    assert_eq!(titles(cx).len(), 2);

    click(cx, window, "f-workspace");
    pick(cx, window, "未所属");
    cx.update(|cx| assert_eq!(view.read(cx).query.workspace, WorkspaceFilter::Unfiled));
    click(cx, window, "f-workspace-clear");
    assert_eq!(titles(cx).len(), 2);

    click(cx, window, "f-sort");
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
    click(cx, window, "nav-all");
    let selected = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).selected.len());

    click(cx, window, "select-all");
    assert_eq!(selected(cx), 2);
    click(cx, window, ("bulk-prio", 1usize));
    assert!(all_tasks(cx).iter().all(|t| t.priority == 1));
    click(cx, window, ("bulk-status", 1usize));
    assert!(all_tasks(cx).iter().all(|t| t.status == Status::InProcess));

    click(cx, window, "bulk-clear");
    assert_eq!(selected(cx), 0);
    click(cx, window, "select-all");
    click(cx, window, "select-all");
    assert_eq!(selected(cx), 0);

    click(cx, window, "select-all");
    click(cx, window, "bulk-move");
    cx.update(|cx| {
        assert!(matches!(&view.read(cx).modal, Modal::MoveTasks(ids) if ids.len() == 2))
    });
    cx.update(|cx| view.update(cx, |v, cx| v.dismiss(cx)));
    click(cx, window, "bulk-delete");
    cx.update(|cx| {
        assert!(matches!(&view.read(cx).modal, Modal::DeleteTasks(ids) if ids.len() == 2))
    });
}

#[gpui_kit::test]
fn task_and_folder_rows_have_their_own_menus(cx: &mut TestAppContext) {
    use malakt_core::view::ListRow;
    start(cx);
    let (window, view) = open(cx, win(1600., 1000.));
    let (ws, sub, task) = write_in(cx, &view, |s| {
        let ws = s.create_workspace(None, "f6ta2kzr")?;
        let sub = s.create_workspace(Some(&ws.id), "c1xn7wqe")?;
        let task = s.add_task_in(Some(&ws.id), "ぷうわりと浮")?;
        s.add_task_in(Some(&sub.id), "ワフワした感じ")?;
        Ok((ws.id, sub.id, task))
    })
    .unwrap();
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

    click(cx, window, "ws-settings");
    click(cx, window, "ws-date");
    cx.update(|cx| assert!(view.read(cx).date_pick.is_some()));
    click(cx, window, ("date-chip", 1usize));
    assert_eq!(value(cx, |v| &v.inputs.ws_date), tomorrow);

    click(cx, window, "ws-date");
    if cx.update(|cx| view.read(cx).date_pick.is_none()) {
        click(cx, window, "ws-date");
    }
    ui(cx, window, |window, cx| {
        tap(window, "pick-date-input", cx);
        strike(window, "secondary-a", cx);
        strike(window, "backspace", cx);
        type_text(window, "2027/4/9", cx);
        strike(window, "enter", cx);
    });
    assert_eq!(value(cx, |v| &v.inputs.ws_date), "2027-04-09");

    click(cx, window, "def-due-fixed");
    click(cx, window, "def-date");
    cx.update(|cx| assert!(view.read(cx).date_pick.is_some()));
    click(cx, window, ("date-chip", 1usize));
    assert_eq!(value(cx, |v| &v.inputs.def_date), tomorrow);
    assert_eq!(value(cx, |v| &v.inputs.def_time), "");

    click(cx, window, "ws-settings-save");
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
    click(cx, window, "nav-all");
    click(cx, window, ("due", 0usize));
    cx.update(|cx| {
        let v = view.read(cx);
        assert!(v.panel.is_none());
        assert!(v.date_pick.is_some());
    });
    click(cx, window, ("date-chip", 1usize));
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
    click(cx, window, "nav-all");
    click(cx, window, ("title", 0usize));
    let repeat = |cx: &mut TestAppContext| store(cx, |s| s.repeat(&task.id).unwrap());

    click(cx, window, "task-repeat");
    pick(cx, window, "毎日");
    let rule = repeat(cx).unwrap().rule;
    assert_eq!(rule.label(), "毎日");
    assert_eq!(rule.from, malakt_core::view::today());

    click(cx, window, "repeat-ai-add");
    input_and_press(cx, window, "はここ", "enter");
    assert_eq!(repeat(cx).unwrap().ai, "はここ");

    click(cx, window, "repeat-ai-text");
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).editing,
            Some(malakt_mahoz::state::Editing::RepeatAi)
        )
    });
    ui(cx, window, |window, cx| {
        strike(window, "end", cx);
        type_text(window, "で始めて", cx);
    });
    click(cx, window, "task-repeat");
    press(cx, window, "escape");
    assert_eq!(repeat(cx).unwrap().ai, "はここで始めて");
    cx.update(|cx| assert_eq!(view.read(cx).editing, None));

    click(cx, window, "repeat-ai-remove");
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
    quick_add(cx, window, "なかったただ");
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
    let (here, other) = write_in(cx, &view, |s| {
        let here = s.create_workspace(None, "q7xk2mvp")?.id;
        let other = s.create_workspace(None, "w3nd8tra")?.id;
        Ok((here, other))
    })
    .unwrap();
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(here.clone()), cx)));
    cx.run_until_parked();
    click(cx, window, "ws-settings");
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
    click(cx, window, ("def-link", at));
    assert_eq!(linked(cx), std::slice::from_ref(&other));
    click(cx, window, ("def-link", at));
    assert!(linked(cx).is_empty());
    click(cx, window, ("def-link", at));
    click(cx, window, "ws-settings-save");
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
    click(cx, window, "open-notices");
    cx.run_until_parked();
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.unread_notices, 0);
        assert_eq!(view.modal, Modal::Notices);
        assert_eq!(view.notices.len(), 2);
    });
    assert!(!found(cx, window, "notices-read-all"));
}

#[gpui_kit::test]
fn a_ticket_is_copied_and_every_ticket_revoked(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    let id = write_in(cx, &view, |s| {
        let me = s.create_person("自分", true)?;
        let draft = malakt_core::TaskDraft {
            title: "うだこの書生".into(),
            assignee_ids: vec![me.id],
            ..Default::default()
        };
        Ok(s.create_task(None, &draft)?.id)
    })
    .unwrap();
    click(cx, window, "nav-all");
    click(cx, window, ("title", 0usize));
    click(cx, window, "ticket-open");
    ui(cx, window, |window, cx| {
        assert!(window.try_find("ticket-revoke").is_none());
        tap(window, "ticket-issue", cx)
    });
    let secret = cx.update(|cx| view.read(cx).issued_ticket.clone().unwrap().secret);
    click(cx, window, "ticket-copy");
    let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(copied.as_deref(), Some(secret.as_str()));

    click(cx, window, "ticket-issue");
    cx.update(|cx| assert_eq!(view.read(cx).active_tickets(&id, cx), 2));
    click(cx, window, "ticket-revoke");
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.active_tickets(&id, cx), 0);
        assert!(view.issued_ticket.is_none());
    });
    assert!(!found(cx, window, "ticket-revoke"));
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
    double_click(cx, window, "sidebar-resize");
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
    click(cx, window, "icon-add-image");
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| Some(vec![svg.clone()]));
    cx.run_until_parked();
    let icon = store(cx, |s| s.workspace(&ws).unwrap()).icon.unwrap();
    assert!(malakt_core::icon::is_custom(&icon), "{icon}");
    cx.update(|cx| assert_eq!(view.read(cx).error, None));

    click(cx, window, "icon-add-image");
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| None);
    cx.run_until_parked();
    assert_eq!(store(cx, |s| s.custom_icons().unwrap()).len(), 1);
}

#[gpui_kit::test]
fn a_selected_part_of_the_description_becomes_a_review_comment(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    let id = write_in(cx, &view, |s| {
        let draft = malakt_core::TaskDraft {
            title: "かぬ何でも".into(),
            description: "というのは時々我々を捕えて煮".into(),
            ..Default::default()
        };
        Ok(s.create_task(None, &draft)?.id)
    })
    .unwrap();
    click(cx, window, "nav-all");
    click(cx, window, ("title", 0usize));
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
        tap(window, "comment-cancel", cx)
    });
    cx.update(|cx| {
        let v = view.read(cx);
        assert!(v.pending_anchor.is_none());
        assert_eq!(v.comment_mode, malakt_mahoz::state::CommentMode::New);
    });
    assert!(!found(cx, window, "comment-cancel"));

    quote(cx);
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.inputs.comment.update(cx, |s, cx| {
                s.set_value("々を捕えて煮".to_owned(), window, cx)
            })
        })
    })
    .unwrap();
    click(cx, window, "comment-submit");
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
    click(cx, window, "nav-all");
    click(cx, window, ("title", 0usize));
    click_input_press(cx, window, "subtask-input", "恐ろしいとも思", "enter");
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
    click(cx, window, ("bot", 0usize));
    click(cx, window, ("bot-more", 0usize));
    pick(cx, window, "設定");
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.modal, Modal::AiEditor(malakt_mahoz::state::AiEditor::Bot));
        assert_eq!(
            v.ai_settings.read(cx).bot_open.as_deref(),
            Some(first.id.as_str())
        );
    });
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
fn the_time_notices_are_kept_stays_as_chosen_here_or_elsewhere(cx: &mut TestAppContext) {
    use malakt_core::notice::NoticeKeep;
    start(cx);
    let (window, view) = open(cx, wide());
    let section = malakt_mahoz::state::CustomizeSection::NoticeList;
    let kept = |cx: &mut TestAppContext| store(cx, |s| s.notice_keep().unwrap());
    let show = |cx: &mut TestAppContext| {
        click(cx, window, "open-settings");
        ui(cx, window, |window, cx| {
            view.update(cx, |v, cx| v.show_appearance_section(section, window, cx))
        });
    };
    let chosen = |cx: &mut TestAppContext, ix: usize| {
        ui(cx, window, |window, _| {
            assert_eq!(window.find(("notice-keep", ix)).selected(), Some(true));
        });
    };
    show(cx);
    click(cx, window, ("notice-keep", 0usize));
    click(cx, window, "dialog-close");
    assert_eq!(kept(cx), NoticeKeep::Day);
    show(cx);
    chosen(cx, 0);
    click(cx, window, "dialog-close");
    assert_eq!(kept(cx), NoticeKeep::Day);
    show(cx);
    write_in(cx, &view, |s| s.set_notice_keep(NoticeKeep::Month)).unwrap();
    chosen(cx, 3);
    click(cx, window, "dialog-close");
    assert_eq!(kept(cx), NoticeKeep::Month);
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
    click(cx, window, "dialog-close");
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
        |cx: &mut TestAppContext| cx.update(|cx| theme::color_of(cx.theme().background).hex());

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
fn text_size_keys_scale_the_text_in_every_window_and_stay_after_a_restart(cx: &mut TestAppContext) {
    use gpui_kit::component::ActiveTheme;
    start_file(cx);
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store.add_task_in(None, "吾輩は猫である").unwrap();
            cx.notify();
        })
    });
    let (window, view) = open(cx, wide());
    let (second, _) = open(cx, wide());
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::All, cx)));
    let size = |cx: &mut TestAppContext| cx.update(|cx| f32::from(cx.theme().font_size));
    let saved = |cx: &mut TestAppContext| store(cx, |s| s.setting("text.zoom").unwrap());
    let row = |cx: &mut TestAppContext| {
        ui(cx, window, |_, _| ());
        f32::from(cx.update(|cx| view.read(cx).row_sizes[0].1))
    };
    let base = size(cx);
    let base_row = row(cx);

    cx.simulate_keystrokes(window, "secondary-=");
    assert_eq!(saved(cx).as_deref(), Some("110"));
    assert!((size(cx) - base * 1.1).abs() < 0.01, "{}", size(cx));
    assert!((row(cx) - base_row * 1.1).abs() < 0.01, "{}", row(cx));

    cx.simulate_keystrokes(second, "secondary--");
    assert_eq!(saved(cx), None);
    assert_eq!(size(cx), base);
    assert_eq!(row(cx), base_row);

    cx.simulate_keystrokes(second, "secondary--");
    assert_eq!(saved(cx).as_deref(), Some("90"));
    assert!((size(cx) - base * 0.9).abs() < 0.01, "{}", size(cx));

    cx.simulate_keystrokes(window, "secondary-0");
    assert_eq!(saved(cx), None);
    assert_eq!(size(cx), base);

    for _ in 0..12 {
        cx.simulate_keystrokes(window, "secondary-=");
    }
    assert_eq!(saved(cx).as_deref(), Some("200"));
    assert!((size(cx) - base * 2.).abs() < 0.01, "{}", size(cx));

    let path = TASK_DB.with(|db| db.borrow().as_ref().unwrap().1.clone());
    let again = cx.new_app();
    again.update(|cx| malakt_mahoz::init(Store::open(&path).unwrap(), cx));
    let reopened = again.update(|cx| f32::from(cx.theme().font_size));
    assert!((reopened - base * 2.).abs() < 0.01, "{reopened}");
}

#[gpui_kit::test]
fn the_text_size_row_in_the_settings_steps_and_resets_the_size(cx: &mut TestAppContext) {
    use gpui_kit::component::ActiveTheme;
    start(cx);
    let (window, view) = open(cx, wide());
    let saved = |cx: &mut TestAppContext| store(cx, |s| s.setting("text.zoom").unwrap());
    let size = |cx: &mut TestAppContext| cx.update(|cx| f32::from(cx.theme().font_size));
    let base = size(cx);
    let show = |cx: &mut TestAppContext| {
        ui(cx, window, |window, cx| {
            view.update(cx, |v, cx| v.open_appearance(window, cx))
        });
        ui(cx, window, |window, cx| {
            view.update(cx, |v, cx| {
                v.show_appearance_section(
                    malakt_mahoz::state::CustomizeSection::Display,
                    window,
                    cx,
                )
            })
        });
    };
    show(cx);
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.close_top_dialog(window, cx))
    });
    assert_eq!(saved(cx), None);
    assert_eq!(size(cx), base);

    show(cx);
    click(cx, window, "text-larger");
    assert_eq!(saved(cx).as_deref(), Some("110"));
    assert!((size(cx) - base * 1.1).abs() < 0.01, "{}", size(cx));
    click(cx, window, "text-larger");
    assert_eq!(saved(cx).as_deref(), Some("125"));
    click(cx, window, "text-smaller");
    assert_eq!(saved(cx).as_deref(), Some("110"));
    click(cx, window, "text-zoom-reset");
    assert_eq!(saved(cx), None);
    assert_eq!(size(cx), base);
    click(cx, window, "text-smaller");
    assert_eq!(saved(cx).as_deref(), Some("90"));
    assert!((size(cx) - base * 0.9).abs() < 0.01, "{}", size(cx));
}

#[gpui_kit::test]
fn the_text_size_chosen_in_one_process_shows_in_every_process(cx: &mut TestAppContext) {
    use gpui_kit::component::ActiveTheme;
    start_file(cx);
    let mut child = start_task_child(cx);
    let (window, _) = open(cx, wide());
    let (child_window, _) = open(&mut child, wide());
    let size = |cx: &mut TestAppContext| cx.update(|cx| f32::from(cx.theme().font_size));
    let base = size(cx);

    child.simulate_keystrokes(child_window, "secondary-=");
    settle_both(cx, &mut child);
    assert!((size(cx) - base * 1.1).abs() < 0.01, "{}", size(cx));
    assert!((size(&mut child) - base * 1.1).abs() < 0.01);

    cx.simulate_keystrokes(window, "secondary-0");
    settle_both(cx, &mut child);
    assert_eq!(size(cx), base);
    assert_eq!(size(&mut child), base);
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
    ui(cx, panes.window, |window, cx| strike(window, "enter", cx));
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
        click(cx, window, "toggle-sidebar");
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(400));
        cx.update(|cx| assert!(view.read(cx).sidebar_hidden));
    };
    hide(cx);

    click(cx, window, "rail-notices");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Notices));
    click(cx, window, "dialog-close");
    click(cx, window, "rail-artifacts");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Artifacts));
    assert!(found(cx, window, "artifact-search"));
    press(cx, window, "escape");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));

    click(cx, window, ("rail-bot", 0usize));
    cx.update(|cx| {
        assert!(view.read(cx).ai_open);
        assert_eq!(view.read(cx).shown_bot(cx), Some(first.id.clone()));
    });

    right_click_on(cx, window, ("rail-bot", 0usize));
    pick(cx, window, "設定");
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.modal, Modal::AiEditor(malakt_mahoz::state::AiEditor::Bot));
        assert_eq!(
            v.ai_settings.read(cx).bot_open.as_deref(),
            Some(first.id.as_str())
        );
    });
    click(cx, window, "dialog-close");

    click(cx, window, "rail-add-bot");
    assert_eq!(store(cx, |s| s.ai_bots().unwrap()).len(), 2);

    press(cx, window, "escape");
    if !cx.update(|cx| view.read(cx).sidebar_hidden) {
        hide(cx);
    }
    click(cx, window, "rail-add-workspace");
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
    click(cx, window, "add-bot");
    let added = store(cx, |s| s.ai_bots().unwrap()).remove(1);
    cx.update(|cx| assert_eq!(view.read(cx).bot_naming.as_deref(), Some(added.id.as_str())));
    input(cx, window, "天皇");
    click(cx, window, "nav-all");
    cx.update(|cx| assert_eq!(view.read(cx).bot_naming, None));
    assert_eq!(store(cx, |s| s.ai_bot(&added.id).unwrap()).name, "天皇");

    right_click_on(cx, window, ("bot", 1usize));
    pick(cx, window, "名前を変更");
    cx.update(|cx| assert_eq!(view.read(cx).bot_naming.as_deref(), Some(added.id.as_str())));
    press(cx, window, "escape");

    click(cx, window, "nav-notices");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Notices));
}

#[gpui_kit::test]
fn the_detail_changes_progress_parent_place_and_comments(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    let (parent, child, home) = write_in(cx, &view, |s| {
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
    .unwrap();
    let task = |cx: &mut TestAppContext| store(cx, |s| s.task(&child).unwrap());
    let open_panel = |cx: &mut TestAppContext, id: &str| {
        let (id, view) = (id.to_owned(), view.clone());
        ui(cx, window, move |window, cx| {
            view.update(cx, |v, cx| v.open_panel(&id, window, cx))
        });
    };
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(home.clone()), cx)));
    open_panel(cx, &parent);
    click(cx, window, ("subtask", 0usize));
    cx.update(|cx| assert_eq!(view.read(cx).panel.as_deref(), Some(child.as_str())));

    click(cx, window, ("p-percent", 2usize));
    assert_eq!(task(cx).percent, 50);

    let comments = |cx: &mut TestAppContext| store(cx, |s| s.comments(&child).unwrap());
    click(cx, window, ("pin", 0usize));
    assert!(comments(cx)[0].pinned);
    click(cx, window, ("pin", 0usize));
    assert!(!comments(cx)[0].pinned);
    click(cx, window, ("del-comment", 0usize));
    assert!(comments(cx).is_empty());

    click(cx, window, ("unlink", 0usize));
    assert!(task(cx).linked_workspace_ids.is_empty());
    click(cx, window, "parent-clear");
    assert_eq!(task(cx).parent_id, None);

    click(cx, window, "move-task");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::MoveTasks(vec![child.clone()])));
    click(cx, window, "move-unfiled");
    assert_eq!(task(cx).workspace_id, None);
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));

    open_panel(cx, &child);
    click(cx, window, "move-task");
    click(cx, window, ("move-to", 0usize));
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
    click(cx, window, "nav-all");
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
    click(cx, window, ("st-opt", at));
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).modal,
            Modal::Status(id.clone(), Status::InProcess)
        )
    });
    click(cx, window, "status-submit");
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
    write_in(cx, &view, |s| {
        s.add_task_in(None, "見たしかも")?;
        s.add_task_in(None, "うのは時々我")?;
        Ok(())
    })
    .unwrap();
    click(cx, window, "nav-all");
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
    click(cx, window, "clear-filters");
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
    click(cx, window, "nav-home");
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
    click(cx, window, "due-mine");
    cx.update(|cx| assert!(view.read(cx).due_mine));
    assert_eq!(due(cx), ["人間中で一番"]);
    click(cx, window, "due-mine");
    assert_eq!(due(cx).len(), 2);

    ui(cx, window, |window, _| {
        let workspace = window.find(("home-ws", 0usize)).bounds();
        assert!(workspace.bottom() < window.find("due-mine").bounds().top());
    });
    assert!(visible(cx, window, ("home-ws-count", 0usize)));

    click(cx, window, ("home-ws", 0usize));
    cx.update(|cx| assert_eq!(view.read(cx).nav, Nav::Workspace(ws.clone())));
}

#[gpui_kit::test]
fn the_title_and_url_are_saved_by_clicking_elsewhere(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    quick_add(cx, window, "だけは記憶して");
    click(cx, window, ("title", 0usize));

    click(cx, window, "detail-title");
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).editing,
            Some(malakt_mahoz::state::Editing::Title)
        )
    });
    ui(cx, window, |window, cx| {
        strike(window, "end", cx);
        type_text(window, "いる吾", cx);
    });
    click(cx, window, ("title", 0usize));
    assert_eq!(all_tasks(cx)[0].title, "だけは記憶している吾");
    cx.update(|cx| assert_eq!(view.read(cx).editing, None));

    click(cx, window, "url-add");
    input(cx, window, "https://ij8nrifm.example/map");
    click(cx, window, ("title", 0usize));
    assert_eq!(all_tasks(cx)[0].urls, ["https://ij8nrifm.example/map"]);
    cx.update(|cx| assert_eq!(view.read(cx).editing, None));
}

#[gpui_kit::test]
fn pane_header_buttons_split_and_zoom(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, win(3600., 1000.));
    click(cx, window, "nav-all");
    click(cx, window, "pane-split");
    let panes = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).layout.panes());
    let zoomed = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).layout.zoomed());
    assert_eq!(panes(cx).len(), 2);
    cx.update(|cx| view.update(cx, |v, _| v.pane_pick = None));
    let child = panes(cx)[1];
    let in_pane = |cx: &mut TestAppContext, pane: u32, id: &'static str| {
        click(cx, window, (id, pane as usize));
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
}

#[gpui_kit::test]
fn the_menu_of_a_pane_header_zooms_adds_a_tab_splits_and_closes(cx: &mut TestAppContext) {
    use malakt_core::panes::Dir;
    start(cx);
    let (window, view) = open(cx, win(3600., 1000.));
    click(cx, window, "nav-all");
    let panes = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).layout.panes());
    let zoomed = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).layout.zoomed());
    for dir in [Dir::Right, Dir::Down, Dir::Right] {
        cx.update_window(window, |_, window, cx| {
            view.update(cx, |v, cx| {
                v.split_pane(dir, window, cx);
                v.pane_pick = None;
            })
        })
        .unwrap();
    }
    assert_eq!(panes(cx).len(), 4);
    let right = *panes(cx).last().unwrap();

    let menu = |cx: &mut TestAppContext, pane: u32, row: usize| {
        right_click_on(cx, window, ("pane-bar", pane as usize));
        for _ in 0..=row {
            press(cx, window, "down");
        }
        press(cx, window, "enter");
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
    click(cx, window, "nav-all");
    click(cx, window, "pane-split");
    cx.update(|cx| view.update(cx, |v, _| v.pane_pick = None));
    let child = cx.update(|cx| view.read(cx).layout.panes()[1]);
    click(cx, window, ("pane-bot", child as usize));
    for key in ["down", "enter"] {
        press(cx, window, key);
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
    click(cx, window, "nav-all");
    click(cx, window, "pane-split");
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
    let (id, person) = write_in(cx, &view, |s| {
        let person = s.create_person("zcqb7stw", false)?.id;
        let id = s.add_task_in(None, "吾輩は猫である")?.id;
        s.add_task_in(None, "名前はまだ無い")?;
        Ok((id, person))
    })
    .unwrap();
    click(cx, window, "nav-all");
    let row = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let v = view.read(cx);
            v.visible.iter().position(|&i| v.tasks[i].id == id).unwrap()
        })
    };
    let task = |cx: &mut TestAppContext| store(cx, |s| s.task(&id).unwrap());
    let before = task(cx).priority;

    let r = row(cx);
    click(cx, window, ("prio", r));
    for key in ["down", "enter"] {
        press(cx, window, key);
    }
    assert_ne!(task(cx).priority, before);

    let r = row(cx);
    click(cx, window, ("assignee", r));
    pick(cx, window, "zcqb7stw");
    assert_eq!(task(cx).assignee_ids, [person]);
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.counts.others, 1);
        assert!(v.visible.iter().all(|&i| v.tasks[i].id != id));
    });
    click(cx, window, "tab-others");
    let r = row(cx);
    click(cx, window, ("assignee", r));
    pick(cx, window, "zcqb7stw");
    assert!(task(cx).assignee_ids.is_empty());
    click(cx, window, "tab-open");

    let r = row(cx);
    click(cx, window, ("select", r));
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.selected.len(), 1);
        assert!(v.selected.contains(&id));
    });
    let r = row(cx);
    click(cx, window, ("select", r));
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
    click(cx, window, "nav-all");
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
    click(cx, window, ("del-person", row));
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
    click(cx, window, "open-settings");
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.show_appearance_section(malakt_mahoz::state::CustomizeSection::Browser, window, cx)
        })
    });
    click(cx, window, "browser-clear");
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).sub_modal,
            Some(malakt_mahoz::state::SubModal::ClearBrowser)
        )
    });
    click(cx, window, "browser-clear-cancel");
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

    click(cx, window, "export-all");
    assert!(cx.did_prompt_for_new_path());
    let chosen = path.clone();
    cx.simulate_new_path_selection(move |_| Some(chosen));
    cx.run_until_parked();
    assert!(path.exists());

    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.modal = Modal::DeleteTasks(vec![id.clone()]);
            v.confirm_delete_tasks(cx);
        })
    });
    assert!(all_tasks(cx).is_empty());
    open_settings_at(cx, window, &view, CustomizeSection::Data);
    click(cx, window, "import-all");
    assert!(cx.did_prompt_for_paths());
    let chosen = path.clone();
    cx.simulate_path_prompt_response(move |_| Some(vec![chosen]));
    cx.run_until_parked();
    let tasks = all_tasks(cx);
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].id, id);
}

#[gpui_kit::test]
fn the_window_settings_open_the_pomodoro_and_the_timer(cx: &mut TestAppContext) {
    use malakt_mahoz::state::CustomizeSection;
    start(cx);
    let (window, view) = open(cx, wide());
    open_settings_at(cx, window, &view, CustomizeSection::Window);
    let before = cx.update(|cx| cx.windows().len());
    click(cx, window, "open-pomodoro");
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows().len()), before + 1);
    click(cx, window, "open-timer");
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
    click(cx, window, ("alert-hour", other));
    assert_eq!(hour(cx), HOUR_CHOICES[other]);
    click(cx, window, "alert-hour-reset");
    assert_eq!(hour(cx), STANDARD_HOUR);
}

#[gpui_kit::test]
fn the_hour_reset_shares_the_title_line_so_the_card_ends_at_the_hours(cx: &mut TestAppContext) {
    use malakt_mahoz::state::CustomizeSection;
    start(cx);
    let (window, view) = open(cx, wide());
    open_settings_at(cx, window, &view, CustomizeSection::Notices);
    ui(cx, window, |window, _| {
        let reset = window.find("alert-hour-reset").bounds();
        let chip = window.find(("alert-hour", 0usize)).bounds();
        assert!(reset.bottom() <= chip.top(), "{reset:?} {chip:?}");
    });
}

#[gpui_kit::test]
fn the_heading_column_holds_ten_full_width_letters_beside_the_icon(cx: &mut TestAppContext) {
    use malakt_mahoz::state::CustomizeSection;
    start(cx);
    let (window, view) = open(cx, wide());
    open_settings_at(cx, window, &view, CustomizeSection::NewWorkspace);
    ui(cx, window, |window, _| {
        let at = CustomizeSection::NewWorkspace.index();
        let label = window.find(("settings-heading", at)).bounds();
        let card = window.find(("settings-card", at)).bounds();
        let letter = window.rem_size() * 0.875;
        let title = letter * "新しいワークスペース".chars().count() as f32;
        let room = card.left() - label.left() - window.rem_size();
        assert!(room >= title, "{label:?} {card:?}");
    });
}

#[gpui_kit::test]
fn an_own_theme_name_is_saved_by_clicking_elsewhere(cx: &mut TestAppContext) {
    use malakt_mahoz::state::CustomizeSection;
    use malakt_mahoz::theme;
    start(cx);
    let (window, view) = open(cx, wide());
    open_settings_at(cx, window, &view, CustomizeSection::Theme);
    click(cx, window, "preset-save");
    input(cx, window, "p2xv7kqm");
    press(cx, window, "enter");
    assert_eq!(
        cx.update(|cx| theme::own_presets(cx).unwrap()[0].name.clone()),
        "p2xv7kqm"
    );

    click(cx, window, ("own-preset-name", 0usize));
    cx.update(|cx| assert_eq!(view.read(cx).preset_naming, Some(0)));
    input(cx, window, "w9tc3hbd");
    click(cx, window, ("preset", 0usize));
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
    click(cx, window, "nav-all");
    assert!(all_tasks(cx).is_empty());
    click(cx, window, "fab-new-task");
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
    click(cx, window, "nav-all");
    let (to, at) = (id.clone(), view.clone());
    ui(cx, window, move |window, cx| {
        at.update(cx, |v, cx| v.open_panel(&to, window, cx))
    });

    click(cx, window, "detail-description");
    cx.update(|cx| assert_eq!(view.read(cx).editing, Some(Editing::Description)));
    press(cx, window, "escape");

    let before = store(cx, |s| s.task(&id).unwrap()).priority;
    click(cx, window, "p-prio");
    for key in ["down", "enter"] {
        press(cx, window, key);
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
    click(cx, window, "delete-task");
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
    click(cx, window, "nav-all");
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
    click(cx, window, "nav-all");
    let panes = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).layout.panes().len());
    assert_eq!(panes(cx), 1);
    press(cx, window, "ctrl-b");
    cx.update(|cx| assert!(view.read(cx).pane_prefix));
    press(cx, window, "v");
    cx.update(|cx| assert!(!view.read(cx).pane_prefix));
    assert_eq!(panes(cx), 2);
    cx.update(|cx| view.update(cx, |v, _| v.pane_pick = None));
    press(cx, window, key("ctrl-x", "cmd-x"));
    assert_eq!(panes(cx), 1);

    let open_ai = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).ai_open);
    let before = open_ai(cx);
    press(cx, window, "secondary-j");
    assert_eq!(open_ai(cx), !before);
    press(cx, window, "secondary-j");
    assert_eq!(open_ai(cx), before);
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
    click(cx, window, "nav-home");
    let format = |cx: &mut TestAppContext| cx.update(|cx| malakt_mahoz::theme::due_format(cx));
    let other = if format(cx) == DueFormat::Date {
        ("相対で表示", DueFormat::Relative)
    } else {
        ("日付で表示", DueFormat::Date)
    };
    right_click_on(cx, window, ("home-due", 0usize));
    pick(cx, window, other.0);
    assert_eq!(format(cx), other.1);

    click(cx, window, ("due", 0usize));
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
    click(cx, window, "scene-file");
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
    let (gone, kept, child) = write_in(cx, &view, |s| {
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
    .unwrap();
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
    click(cx, window, "nav-all");
    click(cx, window, ("title", 0usize));
    click(cx, window, "estimate-value");
    cx.update(|cx| assert!(view.read(cx).estimate_pick.is_some()));
    click(cx, window, "nav-all");
    cx.update(|cx| assert!(view.read(cx).estimate_pick.is_none()));
    assert_eq!(all_tasks(cx)[0].estimate, None);
}

#[gpui_kit::test]
fn a_done_task_outside_the_list_asks_to_reopen_with_a_comment(cx: &mut TestAppContext) {
    use malakt_core::Status;
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    let (here, id) = write_in(cx, &view, |s| {
        let here = s.create_workspace(None, "k5vn2rqx")?.id;
        let there = s.create_workspace(None, "t8hd4wme")?.id;
        let id = s.add_task_in(Some(&there), "どこで生れたか")?.id;
        s.set_task_status(&id, Status::Completed)?;
        Ok((here, id))
    })
    .unwrap();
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
    click(cx, window, "status-with-comment");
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
    click(cx, window, "toggle-sidebar");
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
    click(cx, window, "nav-all");
    click(cx, window, ("title", 0usize));
    click(cx, window, "estimate-value");
    cx.update(|cx| assert!(view.read(cx).estimate_pick.is_some()));
    click(cx, window, "estimate-value");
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

    click(cx, window, "toggle-sidebar");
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
    click(cx, window, ("app-name-shown", 1usize));
    assert!(app_look(cx).hidden);
    assert_eq!(app_mark(cx, window), None);
    assert_eq!(app_mark(cx, other), None);
    assert!(!found(cx, window, "app-name"));

    click(cx, window, ("app-name-shown", 0usize));
    assert!(!app_look(cx).hidden);
    let input = cx.update(|cx| view.read(cx).inputs.app_name.clone());
    ui(cx, window, |window, cx| {
        input.update(cx, |s, cx| s.focus(window, cx));
        type_text(window, "q7xk2mvp", cx);
    });
    press(cx, window, "enter");
    assert_eq!(app_look(cx).name.as_deref(), Some("q7xk2mvp"));
    assert_eq!(app_mark(cx, window).as_deref(), Some("q7xk2mvp"));
    assert_eq!(app_mark(cx, other).as_deref(), Some("q7xk2mvp"));
    assert_eq!(
        store(cx, |s| AppLook::read(s).unwrap()).name.as_deref(),
        Some("q7xk2mvp")
    );

    click(cx, window, "app-name-reset");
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
    click(cx, window, "app-icon-open");
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).sub_modal,
            Some(malakt_mahoz::state::SubModal::AppIcon)
        )
    });
    click(cx, window, ("app-icon", 0usize));
    let icon = malakt_mahoz::state::WORKSPACE_ICONS[0];
    assert_eq!(app_look(cx).icon.as_deref(), Some(icon));
    assert_eq!(app_look(cx).color, None);
    click(cx, window, ("app-icon-color", 6usize));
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
    assert!(found(cx, window, ("app-icon-image", 0usize)));
    let png = store(cx, |s| s.custom_icon(&picture).unwrap()).unwrap();
    let decoded = image::load_from_memory(&png).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (256, 256));

    click(cx, window, "app-icon-standard");
    assert_eq!(app_look(cx), AppLook::default());
    cx.update(|cx| assert!(malakt_mahoz::profile_icon::image(cx, 64).is_none()));

    click(cx, window, ("app-icon", 1usize));
    click(cx, window, ("app-icon-color", 1usize));
    press(cx, window, "escape");
    click(cx, window, "app-icon-reset");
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
    press(cx, window, "escape");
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
    click(cx, main, ("app-name-shown", 1usize));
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
    let cx = &mut here.cx(cx);
    let task = write_in(cx, &here.view, |s| {
        let task = s.create_task(
            None,
            &malakt_core::TaskDraft {
                title: "じめした所でニャーニ".into(),
                description: "[吾輩は猫](https://q7xk2mvp.example/%E5%90%BE%E8%BC%A9)".into(),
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
    .unwrap();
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
    let cx = &mut here.cx(cx);
    let body = (0..6)
        .map(|n| format!("吾輩は猫である。名前はまだ無い。q7xk{n}（https://q7xk2mvp.example/zcqb7stw/b8w3nz5r?k3vn8rtc=y9fz3wqd&q7xk2mvp=zcqb7stw{n}）どこで生れたかとんと見当がつかぬ。何でも薄暗いじめじめした所で\n\n- zcqb{n}: https://q7xk2mvp.example/zcqb7stw/b8w3nz5r/k3vn8rtc?y9fz3wqd={n} 吾輩はここで始めて"))
        .collect::<Vec<_>>()
        .join("\n\n");
    let task = write_in(cx, &here.view, |s| {
        let me = s.create_person("q7xk2mvp", true)?.id;
        let other = s.create_person("zcqb7stw", false)?.id;
        let task = s.create_task(None, &malakt_core::TaskDraft::titled("吾輩は猫である"))?;
        s.add_comment(&task.id, Some(&other), &body)?;
        s.add_comment(&task.id, Some(&me), &body)?;
        Ok(task)
    })
    .unwrap();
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
    let cx = &mut here.cx(cx);
    let body = (0..4)
        .map(|n| format!("吾輩は猫である。名前はまだ無い。q7xk{n}（https://q7xk2mvp.example/zcqb7stw/b8w3nz5r?k3vn8rtc=y9fz3wqd&q7xk2mvp=zcqb7stw{n}）どこで生れたかとんと見当がつかぬ。\n\n- zcqb{n}: https://q7xk2mvp.example/zcqb7stw/b8w3nz5r/k3vn8rtc?y9fz3wqd={n} 吾輩はここで始めて"))
        .collect::<Vec<_>>()
        .join("\n\n");
    let task = write_in(cx, &here.view, |s| {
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
    .unwrap();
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
        type_text(window, "吾輩は猫である", cx);
        strike(window, "enter", cx);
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
        tap(window, ("pane-tab", 1usize), cx)
    });
    assert_eq!(look(cx, 1), (true, true));
    assert_eq!(look(cx, 2), (false, false));
}

#[gpui_kit::test]
fn round_icons_show_the_drawing_in_the_middle_and_backdrops_keep_it_as_drawn(
    cx: &mut TestAppContext,
) {
    let mut drawing = image::RgbaImage::new(64, 64);
    for y in 16..64 {
        for x in 8..56 {
            drawing.put_pixel(x, y, image::Rgba([0x21, 0x21, 0x26, 0xff]));
        }
    }
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(drawing)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let mut store = Store::open_in_memory().unwrap();
    let name = store.add_custom_icon(png.get_ref()).unwrap();
    cx.update(|cx| malakt_mahoz::init(store, cx));

    let inked_rows = |image: &gpui_kit::RenderImage| -> (usize, usize) {
        let bytes = image.as_bytes(0).unwrap();
        let rows: Vec<usize> = bytes
            .chunks(64 * 4)
            .enumerate()
            .filter(|(_, row)| row.chunks(4).any(|pixel| pixel[3] > 0))
            .map(|(y, _)| y)
            .collect();
        (rows[0], *rows.last().unwrap())
    };
    cx.update(|cx| {
        let icon = malakt_mahoz::icons::custom_image(&name, cx).unwrap();
        assert_eq!(inked_rows(&icon), (8, 55));
        let backdrop = malakt_mahoz::icons::custom_picture(&name, 64, cx).unwrap();
        assert_eq!(inked_rows(&backdrop), (16, 63));
    });
}

fn wheel_over_here(
    cx: &mut TestAppContext,
    here: &TaskHere,
    over: impl Into<gpui_kit::ElementId>,
    by: f32,
) {
    let over = over.into();
    let pane = here.pane;
    ui(cx, here.window, move |window, cx| {
        let delta = gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(by)));
        match pane {
            Some(pane) => window
                .within(("pane", pane as usize))
                .scroll(over.clone(), delta, cx),
            None => window.scroll(over.clone(), delta, cx),
        }
    });
}

fn the_wheel_moves_only_the_task_list_under_it_here(cx: &mut TestAppContext, spot: TaskSpot) {
    use malakt_mahoz::theme::{self, Choice};
    let parent = cx.clone();
    let here = task_place_sized(cx, spot, win(1280., 420.));
    let cx = &mut here.cx(cx);
    let today = malakt_core::view::today();
    parent.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            for _ in 0..40 {
                let draft = malakt_core::TaskDraft {
                    title: "吾輩は猫である。".into(),
                    due: Some(today.clone()),
                    ..Default::default()
                };
                db.store.create_task(None, &draft).unwrap();
            }
            cx.notify();
        })
    });
    parent.run_until_parked();
    cx.run_until_parked();
    let view = here.view.clone();
    ui(cx, here.window, |_, cx| {
        view.update(cx, |v, cx| v.reload(cx))
    });
    let moved = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let view = view.read(cx);
            (view.list_scroll.offset().y, view.page_scroll.offset().y)
        })
    };
    assert_eq!(moved(cx), (px(0.), px(0.)), "{spot:?}");
    wheel_over_here(cx, &here, ("title", 0usize), -60.);
    assert_eq!(moved(cx), (px(-60.), px(0.)), "{spot:?}");
    let corners = |cx: &mut TestAppContext, list: &str| {
        for choice in [Choice::Light, Choice::Dark] {
            ui(cx, here.window, |window, cx| {
                theme::set(choice, window, cx).unwrap()
            });
            let at = format!("{spot:?} {list} {choice:?}");
            round_corners_show_what_is_around(cx, here.window, &at);
        }
        cx.simulate_window_scale(here.window, 1.);
        ui(cx, here.window, |_, _| {});
    };
    corners(cx, "task-list");

    let mut before = None;
    ui(cx, here.window, |window, cx| {
        view.update(cx, |v, cx| v.go(Nav::Home, cx));
        window.render_frame(cx);
    });
    let mine = |window: &mut gpui_kit::Window| {
        let window = match here.pane {
            Some(pane) => window.within(("pane", pane as usize)),
            None => window.within("main-view"),
        };
        window.find("due-mine").bounds().top()
    };
    ui(cx, here.window, |window, _| before = Some(mine(window)));
    let due = |cx: &mut TestAppContext| {
        cx.update(|cx| view.read(cx).due_scroll.0.borrow().base_handle.offset().y)
    };
    assert_eq!(due(cx), px(0.), "{spot:?}");
    wheel_over_here(cx, &here, ("due", 1usize), -60.);
    assert_eq!(due(cx), px(-60.), "{spot:?}");
    ui(cx, here.window, |window, _| {
        assert_eq!(Some(mine(window)), before, "{spot:?}")
    });
    wheel_over_here(cx, &here, "due-mine", -60.);
    assert_eq!(due(cx), px(-60.), "{spot:?}");
    ui(cx, here.window, |window, _| {
        assert!(Some(mine(window)) < before, "{spot:?}")
    });
    corners(cx, "due-list");
}
every_task_place!(
    every_task_place_keeps_the_wheel_in_the_list_under_it,
    the_wheel_moves_only_the_task_list_under_it_here
);

fn change_store(cx: &mut TestAppContext, f: impl FnOnce(&mut Store) -> malakt_core::Result<()>) {
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            f(&mut db.store).unwrap();
            cx.notify();
        })
    });
    cx.run_until_parked();
}

fn change_task(cx: &mut TestAppContext, id: &str, f: impl FnOnce(&mut malakt_core::TaskDraft)) {
    change_store(cx, |s| {
        let mut draft = malakt_core::TaskDraft::from(&s.task(id)?);
        f(&mut draft);
        s.update_task(id, &draft).map(|_| ())
    });
}

fn an_opened_task_text_changed_elsewhere_is_kept_here(
    cx: &mut TestAppContext,
    spot: TaskSpot,
    tried: std::ops::Range<usize>,
) {
    let mut elsewhere = cx.clone();
    let (id, comment) = write_store(cx, |s| {
        let draft = malakt_core::TaskDraft {
            title: "r6tn2wqd".into(),
            description: "名前はまだ無い".into(),
            ..Default::default()
        };
        let id = s.create_task(None, &draft)?.id;
        let now = malakt_core::view::now();
        let rule = weekly_on(&[0], None);
        s.set_repeat(&id, Some(&rule), &now)?;
        s.set_repeat_ai(&id, "書生", &now)?;
        let comment = s.add_comment(&id, None, "人間")?.id;
        Ok((id, comment))
    });
    let here = task_place_sized(cx, spot, win(1280., 2400.));
    let cx = &mut here.cx(cx);
    click_task_here(cx, &here, ("title", 0usize));
    let saved = |cx: &mut TestAppContext| {
        store(cx, |s| {
            let task = s.task(&id).unwrap();
            let comment = s.comments(&id).unwrap().remove(0);
            let ai = s.repeat(&id).unwrap().unwrap().ai;
            [task.title, task.description, ai, comment.body]
        })
    };
    let change = |cx: &mut TestAppContext, texts: &[String; 4]| {
        let [title, description, ai, body] = texts.clone();
        change_task(cx, &id, |d| (d.title, d.description) = (title, description));
        change_store(cx, |s| {
            s.set_repeat_ai(&id, &ai, &malakt_core::view::now())?;
            s.update_comment(&comment, &body).map(|_| ())
        });
    };
    type Open = fn(&mut TestAppContext, &TaskHere);
    let fields: [(Open, &str); 4] = [
        (
            |cx, here| click_task_here(cx, here, "detail-title"),
            "enter",
        ),
        (
            |cx, here| click_task_here(cx, here, "desc-edit"),
            "secondary-enter",
        ),
        (
            |cx, here| click_task_here(cx, here, "repeat-ai-text"),
            "enter",
        ),
        (
            |cx, here| click_task_here(cx, here, ("edit-comment", 0usize)),
            "secondary-enter",
        ),
    ];
    for n in tried {
        let (open, save) = fields[n];
        open(cx, &here);
        let written = ["h4vz9kbc", "p7ycm3xs", "w5jz8nqe", "k3vn8rtc"].map(|t| format!("{t}{n}"));
        change(&mut elsewhere, &written);
        press(cx, here.window, save);
        assert_eq!(saved(&mut elsewhere), written, "{spot:?} {n}");

        open(cx, &here);
        ui(cx, here.window, |window, cx| {
            strike(window, "secondary-a", cx);
            type_text(window, "吾輩は猫である", cx);
        });
        let mut later = ["b8kt5rwm", "g4xp9nzc", "w3hj6ytd", "z6qm4vfb"].map(|t| format!("{t}{n}"));
        change(&mut elsewhere, &later);
        press(cx, here.window, save);
        later[n] = "吾輩は猫である".into();
        assert_eq!(saved(&mut elsewhere), later, "{spot:?} {n}");
    }
}
every_task_place!(
    every_task_place_keeps_an_opened_title_and_description_changed_elsewhere,
    |cx, spot| an_opened_task_text_changed_elsewhere_is_kept_here(cx, spot, 0..2)
);
every_task_place!(
    every_task_place_keeps_an_opened_bot_order_and_comment_changed_elsewhere,
    |cx, spot| an_opened_task_text_changed_elsewhere_is_kept_here(cx, spot, 2..4)
);

fn spaces_typed_in_a_description_stay_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let mut elsewhere = cx.clone();
    let id = write_store(cx, |s| {
        let draft = malakt_core::TaskDraft {
            title: "r6tn2wqd".into(),
            description: "名前はまだ無い".into(),
            ..Default::default()
        };
        Ok(s.create_task(None, &draft)?.id)
    });
    let here = task_place_sized(cx, spot, win(1280., 2400.));
    let cx = &mut here.cx(cx);
    click_task_here(cx, &here, ("title", 0usize));
    click_task_here(cx, &here, "desc-edit");
    ui(cx, here.window, |window, cx| {
        strike(window, "secondary-a", cx);
        type_text(window, "    名前はまだ無い", cx);
    });
    change_task(&mut elsewhere, &id, |d| d.description = "h4vz9kbc".into());
    press(cx, here.window, "secondary-enter");
    assert_eq!(
        store(&mut elsewhere, |s| s.task(&id).unwrap().description),
        "    名前はまだ無い",
        "{spot:?}"
    );
}
every_task_place!(
    every_task_place_keeps_spaces_typed_in_a_description_changed_elsewhere,
    spaces_typed_in_a_description_stay_here
);

fn write_store<R>(
    cx: &mut TestAppContext,
    f: impl FnOnce(&mut Store) -> malakt_core::Result<R>,
) -> R {
    cx.update(|cx| db::shared(cx).update(cx, |db, _| f(&mut db.store).unwrap()))
}

fn a_name_changed_elsewhere_is_kept_here(cx: &mut TestAppContext, spot: TaskSpot) {
    use malakt_mahoz::state::CustomizeSection;
    type View<'a> = gpui_kit::Context<'a, MainView>;
    type Open = fn(&mut MainView, String, &mut gpui_kit::Window, &mut View);
    type Rename = fn(&mut Store, &str, &str) -> malakt_core::Result<()>;
    type Name = fn(&Store, &str) -> String;
    let mut elsewhere = cx.clone();
    let [ws, person, key, bot] = write_store(cx, |s| {
        Ok([
            s.create_workspace(None, "r6tn2wqd")?.id,
            s.create_person("r6tn2wqd", false)?.id,
            s.issue_access_key("r6tn2wqd", false, false)?.key.id,
            s.create_ai_bot("r6tn2wqd", "")?.id,
        ])
    });
    let here = task_place_sized(cx, spot, win(1280., 1600.));
    let cx = &mut here.cx(cx);
    let cases: [(String, Open, Rename, Name); 4] = [
        (
            ws,
            |v, id, window, cx| {
                v.sidebar_open = true;
                v.rename_workspace(id, window, cx)
            },
            |s, id, name| s.rename_workspace(id, name).map(|_| ()),
            |s, id| s.workspace(id).unwrap().name,
        ),
        (
            bot,
            |v, id, window, cx| {
                v.sidebar_open = true;
                v.rename_bot(id, window, cx)
            },
            |s, id, name| {
                let name = Some(name.to_owned());
                let patch = malakt_core::bots::BotPatch {
                    name,
                    ..Default::default()
                };
                s.update_ai_bot(id, &patch).map(|_| ())
            },
            |s, id| s.ai_bot(id).unwrap().name,
        ),
        (
            person,
            |v, id, window, cx| {
                v.open_appearance(window, cx);
                v.show_appearance_section(CustomizeSection::People, window, cx);
                v.rename_person(id, window, cx)
            },
            |s, id, name| s.update_person(id, name, "").map(|_| ()),
            |s, id| {
                let all = s.people().unwrap();
                all.into_iter().find(|p| p.id == id).unwrap().name
            },
        ),
        (
            key,
            |v, id, window, cx| {
                v.open_appearance(window, cx);
                v.show_appearance_section(CustomizeSection::AccessKeys, window, cx);
                v.open_access_entry(&id, cx);
                v.rename_access_key(id, window, cx)
            },
            |s, id, name| {
                let patch = malakt_core::access::KeyPatch {
                    name: Some(name.to_owned()),
                    ..Default::default()
                };
                s.update_access_key(id, &patch).map(|_| ())
            },
            |s, id| {
                let all = s.access_keys().unwrap();
                all.into_iter().find(|k| k.id == id).unwrap().name
            },
        ),
    ];
    for (n, (id, open, rename, name)) in cases.into_iter().enumerate() {
        let start = |cx: &mut TestAppContext| {
            ui(cx, here.window, |window, cx| {
                here.root
                    .update(cx, |v, cx| open(v, id.clone(), window, cx))
            });
            ui(cx, here.window, |_, _| {});
        };
        start(cx);
        change_store(&mut elsewhere, |s| rename(s, &id, "h4vz9kbc"));
        press(cx, here.window, "enter");
        assert_eq!(store(&mut elsewhere, |s| name(s, &id)), "h4vz9kbc", "{n}");

        start(cx);
        change_store(&mut elsewhere, |s| rename(s, &id, "p7ycm3xs"));
        input_and_press(cx, here.window, "w5jz8nqe", "enter");
        assert_eq!(store(&mut elsewhere, |s| name(s, &id)), "w5jz8nqe", "{n}");
    }
}
every_task_place!(
    every_task_place_keeps_a_name_changed_elsewhere,
    a_name_changed_elsewhere_is_kept_here
);

fn schedule_texts_typed_without_enter_are_saved_here(
    cx: &mut TestAppContext,
    spot: TaskSpot,
    leave: impl Into<gpui_kit::ElementId>,
) {
    let mut elsewhere = cx.clone();
    let ws = workspaces_with_people(cx).ws;
    write_store(cx, |s| {
        let now = malakt_core::view::now();
        s.create_schedule(Some(&ws), "r6tn2wqd", None, &now)?;
        s.create_schedule(Some(&ws), "h4vz9kbc", None, &now)
    });
    let here = task_place_sized(cx, spot, win(1280., 2400.));
    let cx = &mut here.cx(cx);
    open_settings_here(cx, &here, &ws);
    click_task_here(cx, &here, "ws-schedules");
    let leave = leave.into();
    click_task_here(cx, &here, ("schedule-fold", 0usize));
    type_here(cx, &here, "schedule-estimate", "90分");
    click_task_here(cx, &here, leave.clone());
    click_task_here(cx, &here, ("schedule-fold", 0usize));
    let url = "https://p7ycm3xs.example/";
    type_here(cx, &here, "schedule-url-input", url);
    click_task_here(cx, &here, leave);
    let saved = store(&mut elsewhere, |s| s.schedules(Some(&ws)).unwrap()).remove(0);
    let minutes = saved.task.estimate.map(|e| e.total_minutes());
    assert_eq!(minutes, Some(90), "{spot:?}");
    assert_eq!(
        saved.task.urls.last().map(String::as_str),
        Some(url),
        "{spot:?}"
    );
}
every_task_place!(
    every_task_place_saves_schedule_texts_before_folding_it,
    |cx, spot| schedule_texts_typed_without_enter_are_saved_here(
        cx,
        spot,
        ("schedule-fold", 0usize)
    )
);
every_task_place!(
    every_task_place_saves_schedule_texts_before_opening_another,
    |cx, spot| schedule_texts_typed_without_enter_are_saved_here(
        cx,
        spot,
        ("schedule-fold", 1usize)
    )
);
every_task_place!(
    every_task_place_saves_schedule_texts_before_adding_one,
    |cx, spot| schedule_texts_typed_without_enter_are_saved_here(cx, spot, "schedule-add")
);

fn written_here(cx: &mut TestAppContext, here: &TaskHere, id: &'static str) -> String {
    click_task_here(cx, here, id);
    press(cx, here.window, "secondary-a");
    press(cx, here.window, "secondary-c");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    copied.unwrap_or_default()
}

fn a_long_text_is_saved_and_a_refused_one_stays_in_its_row_here(
    cx: &mut TestAppContext,
    spot: TaskSpot,
    case: usize,
) {
    type Saved = fn(&Store, &str) -> Vec<String>;
    let mut elsewhere = cx.clone();
    let ws = workspaces_with_people(cx).ws;
    write_store(cx, |s| {
        let now = malakt_core::view::now();
        for name in ["r6tn2wqd", "h4vz9kbc"] {
            s.create_ai_skill(Some(&ws), name, "")?;
            s.create_routine(Some(&ws), None, name, None, &now)?;
            s.create_schedule(Some(&ws), name, None, &now)?;
        }
        Ok(())
    });
    let here = task_place_sized(cx, spot, win(1280., 2400.));
    let cx = &mut here.cx(cx);
    open_settings_here(cx, &here, &ws);
    let rules: Saved = |s, ws| {
        let all = s.ai_skills(Some(ws)).unwrap();
        all.into_iter().flat_map(|r| [r.name, r.body]).collect()
    };
    let routines: Saved = |s, ws| {
        let all = s.routines(Some(ws)).unwrap();
        all.into_iter().flat_map(|r| [r.name, r.prompt]).collect()
    };
    let schedules: Saved = |s, ws| {
        let all = s.schedules(Some(ws)).unwrap();
        let texts = |s: malakt_core::schedule::Schedule| {
            let estimate = s.task.estimate.map(|e| e.label());
            [s.title, estimate.unwrap_or_default()]
        };
        all.into_iter().flat_map(texts).collect()
    };
    let long = "吾輩".repeat(5000);
    let cases = [
        (
            "ws-skills",
            "ai-skill-fold",
            ["ai-skill-name", "ai-skill-body"],
            [(long.clone(), true), (long.clone(), true)],
            rules,
        ),
        (
            "ws-routines",
            "routine-fold",
            ["routine-name", "routine-prompt"],
            [(long.clone(), true), (long.clone(), true)],
            routines,
        ),
        (
            "ws-schedules",
            "schedule-fold",
            ["schedule-title", "schedule-estimate"],
            [(long.clone(), true), ("名前はまだ無い".into(), false)],
            schedules,
        ),
    ];
    for (open, fold, fields, written, saved) in cases.into_iter().skip(case).take(1) {
        click_task_here(cx, &here, open);
        for (n, (field, (text, fits))) in fields.into_iter().zip(written).enumerate() {
            let other = fields[1 - n];
            click_task_here(cx, &here, (fold, 0usize));
            click_task_here(cx, &here, field);
            press(cx, here.window, "secondary-a");
            cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text.clone()));
            press(cx, here.window, "secondary-v");
            let before = store(&mut elsewhere, |s| saved(s, &ws));
            if fits {
                if n == 0 {
                    click_task_here(cx, &here, other);
                }
                click_task_here(cx, &here, (fold, 0usize));
                let mut whole = before.clone();
                whole[n] = text;
                assert_eq!(
                    store(&mut elsewhere, |s| saved(s, &ws)),
                    whole,
                    "{spot:?} {field}"
                );
                click_task_here(cx, &here, (fold, 0usize));
            } else {
                for leave in [0usize, 1] {
                    if n == 0 {
                        click_task_here(cx, &here, other);
                    }
                    click_task_here(cx, &here, (fold, leave));
                    assert_eq!(written_here(cx, &here, field), text, "{spot:?} {field}");
                }
                assert_eq!(store(&mut elsewhere, |s| saved(s, &ws)), before);
            }
            type_here(cx, &here, field, "90分");
            if n == 0 {
                click_task_here(cx, &here, other);
            }
            click_task_here(cx, &here, (fold, 0usize));
            let mut after = before;
            after[n] = "90分".into();
            if field == "schedule-estimate" {
                after[n] = malakt_core::estimate::parse("90分").unwrap().label();
            }
            assert_eq!(store(&mut elsewhere, |s| saved(s, &ws)), after, "{field}");
        }
        press(cx, here.window, "escape");
    }
}
every_task_place!(every_task_place_saves_a_long_text_of_a_skill, |cx, spot| {
    a_long_text_is_saved_and_a_refused_one_stays_in_its_row_here(cx, spot, 0)
});
every_task_place!(
    every_task_place_saves_a_long_text_of_a_routine,
    |cx, spot| a_long_text_is_saved_and_a_refused_one_stays_in_its_row_here(cx, spot, 1)
);
every_task_place!(
    every_task_place_saves_a_long_text_and_keeps_a_refused_one_of_a_schedule,
    |cx, spot| a_long_text_is_saved_and_a_refused_one_stays_in_its_row_here(cx, spot, 2)
);

#[gpui_kit::test]
fn themes_changed_in_another_window_are_kept(cx: &mut TestAppContext) {
    use malakt_mahoz::state::CustomizeSection;
    use malakt_mahoz::theme;
    start(cx);
    let (first, view) = open(cx, wide());
    let (second, other) = open(cx, wide());
    let names = |cx: &mut TestAppContext| -> Vec<String> {
        let own = cx.update(|cx| theme::own_presets(cx).unwrap());
        own.into_iter().map(|p| p.name).collect()
    };
    let add = |cx: &mut TestAppContext, window, name: &str| {
        click(cx, window, "preset-save");
        input_and_press(cx, window, name, "enter");
    };
    open_section(cx, first, &view, CustomizeSection::Theme);
    add(cx, first, "r6tn2wqd");
    add(cx, first, "h4vz9kbc");
    open_section(cx, second, &other, CustomizeSection::Theme);
    add(cx, second, "p7ycm3xs");
    click(cx, second, ("own-preset-delete", 0usize));
    assert_eq!(names(cx), ["h4vz9kbc", "p7ycm3xs"]);

    click(cx, first, ("own-preset-name", 1usize));
    input_and_press(cx, first, "w5jz8nqe", "enter");
    assert_eq!(names(cx), ["w5jz8nqe", "p7ycm3xs"]);
    add(cx, first, "k3vn8rtc");
    assert_eq!(names(cx), ["w5jz8nqe", "p7ycm3xs", "k3vn8rtc"]);
    click(cx, first, ("own-preset-delete", 0usize));
    assert_eq!(names(cx), ["p7ycm3xs", "k3vn8rtc"]);
}

#[gpui_kit::test]
fn table_columns_changed_in_another_window_are_kept(cx: &mut TestAppContext) {
    use malakt_mahoz::state::Column;
    start(cx);
    let (_, view) = open(cx, win(1600., 800.));
    let (_, other) = open(cx, win(1600., 800.));
    let saved = |cx: &mut TestAppContext| store(cx, |s| s.setting("table.columns").unwrap());
    cx.update(|cx| view.update(cx, |v, cx| v.toggle_column(Column::Assignee, cx)));
    cx.update(|cx| {
        other.update(cx, |v, cx| {
            v.start_column_resize(Column::Due, 500., cx);
            v.drag_column(500. - 40. * malakt_mahoz::UI_SCALE, cx);
            v.finish_column_resize(cx);
        })
    });
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.move_column(Column::Updated, Column::Status, cx)
        })
    });
    cx.update(|cx| other.update(cx, |v, cx| v.toggle_column(Column::Comments, cx)));
    let columns = saved(cx).unwrap();
    assert!(columns.starts_with("updated:"), "{columns}");
    for kept in ["-assignee:160", ",due:190,", "-comments:84"] {
        assert!(columns.contains(kept), "{kept}: {columns}");
    }
}

#[gpui_kit::test]
fn a_plugin_enabled_elsewhere_stays_enabled_when_another_is_disabled(cx: &mut TestAppContext) {
    use malakt_mahoz::plugins::{Approval, SETTING_APPROVED};
    start(cx);
    let (_, view) = open(cx, wide());
    let approve = |cx: &mut TestAppContext, ids: &[&str]| {
        let approval = |id: &&str| {
            let approval = Approval {
                hash: "k3vn8rtc".into(),
                permissions: Vec::new(),
            };
            (id.to_string(), approval)
        };
        let approved: std::collections::BTreeMap<_, _> = ids.iter().map(approval).collect();
        let text = serde_json::to_string(&approved).unwrap();
        change_store(cx, |s| s.set_setting(SETTING_APPROVED, Some(&text)));
    };
    approve(cx, &["h4vz9kbc"]);
    cx.update(malakt_mahoz::plugins::refresh);
    approve(cx, &["h4vz9kbc", "p7ycm3xs"]);
    assert!(cx.update(|cx| view.update(cx, |v, cx| v.disable_plugin("h4vz9kbc", cx))));
    let left = store(cx, |s| s.setting(SETTING_APPROVED).unwrap()).unwrap();
    assert!(!left.contains("h4vz9kbc"), "{left}");
    assert!(left.contains("p7ycm3xs"), "{left}");
}

#[derive(Clone, Copy, Debug)]
enum Leave {
    AnotherTask,
    NewTask,
    ClosePanel,
    AnotherList,
}

fn a_task_text_typed_before_leaving_is_saved_here(
    cx: &mut TestAppContext,
    spot: TaskSpot,
    way: Leave,
    tried: std::ops::Range<usize>,
) {
    let mut elsewhere = cx.clone();
    let (id, other) = write_store(cx, |s| {
        let draft = malakt_core::TaskDraft {
            title: "r6tn2wqd".into(),
            description: "名前はまだ無い".into(),
            ..Default::default()
        };
        let id = s.create_task(None, &draft)?.id;
        let now = malakt_core::view::now();
        s.set_repeat(&id, Some(&weekly_on(&[0], None)), &now)?;
        s.set_repeat_ai(&id, "書生", &now)?;
        s.add_comment(&id, None, "人間")?;
        Ok((id, s.add_task_in(None, "g4xp9nzc")?.id))
    });
    let here = task_place_sized(cx, spot, win(1280., 2400.));
    let cx = &mut here.cx(cx);
    let show = |cx: &mut TestAppContext, here: &TaskHere, id: &str| {
        ui(cx, here.window, |window, cx| {
            here.view.update(cx, |v, cx| v.open_panel(id, window, cx))
        });
    };
    let fields: [gpui_kit::ElementId; 5] = [
        "detail-title".into(),
        "desc-edit".into(),
        "url-add".into(),
        "repeat-ai-text".into(),
        ("edit-comment", 0usize).into(),
    ];
    let written = [
        "h4vz9kbc",
        "吾輩は猫である",
        "https://p7ycm3xs.example/",
        "どこで生れたか",
        "とんと見当がつかぬ",
    ];
    for n in tried {
        show(cx, &here, &id);
        click_task_here(cx, &here, fields[n].clone());
        press(cx, here.window, "secondary-a");
        input(cx, here.window, written[n]);
        match way {
            Leave::AnotherTask => show(cx, &here, &other),
            Leave::NewTask => press(cx, here.window, "secondary-n"),
            Leave::ClosePanel => click_task_here(cx, &here, "close-panel"),
            Leave::AnotherList => cx.update(|cx| {
                here.view.update(cx, |v, cx| {
                    let to = if v.nav == Nav::Home {
                        Nav::All
                    } else {
                        Nav::Home
                    };
                    v.go_here(to, cx)
                })
            }),
        }
        ui(cx, here.window, |_, _| {});
        assert_ne!(
            cx.update(|cx| here.view.read(cx).panel.clone()).as_ref(),
            Some(&id)
        );
        let saved = store(&mut elsewhere, |s| {
            let task = s.task(&id).unwrap();
            [
                task.title,
                task.description,
                task.urls.last().cloned().unwrap_or_default(),
                s.repeat(&id).unwrap().unwrap().ai,
                s.comments(&id).unwrap().remove(0).body,
            ]
        });
        assert_eq!(saved[n], written[n], "{spot:?} {n} {way:?}");
    }
}
every_task_place!(
    every_task_place_saves_the_title_the_description_and_a_url_typed_before_opening_another_task,
    |cx, spot| a_task_text_typed_before_leaving_is_saved_here(cx, spot, Leave::AnotherTask, 0..3)
);
every_task_place!(
    every_task_place_saves_the_bot_order_and_a_comment_typed_before_opening_another_task,
    |cx, spot| a_task_text_typed_before_leaving_is_saved_here(cx, spot, Leave::AnotherTask, 3..5)
);
every_task_place!(
    every_task_place_saves_the_title_the_description_and_a_url_typed_before_adding_a_task,
    |cx, spot| a_task_text_typed_before_leaving_is_saved_here(cx, spot, Leave::NewTask, 0..3)
);
every_task_place!(
    every_task_place_saves_the_bot_order_and_a_comment_typed_before_adding_a_task,
    |cx, spot| a_task_text_typed_before_leaving_is_saved_here(cx, spot, Leave::NewTask, 3..5)
);
every_task_place!(
    every_task_place_saves_the_title_the_description_and_a_url_typed_before_closing_the_panel,
    |cx, spot| a_task_text_typed_before_leaving_is_saved_here(cx, spot, Leave::ClosePanel, 0..3)
);
every_task_place!(
    every_task_place_saves_the_bot_order_and_a_comment_typed_before_closing_the_panel,
    |cx, spot| a_task_text_typed_before_leaving_is_saved_here(cx, spot, Leave::ClosePanel, 3..5)
);
every_task_place!(
    every_task_place_saves_the_title_the_description_and_a_url_typed_before_going_to_another_list,
    |cx, spot| a_task_text_typed_before_leaving_is_saved_here(cx, spot, Leave::AnotherList, 0..3)
);
every_task_place!(
    every_task_place_saves_the_bot_order_and_a_comment_typed_before_going_to_another_list,
    |cx, spot| a_task_text_typed_before_leaving_is_saved_here(cx, spot, Leave::AnotherList, 3..5)
);

fn found_in(cx: &mut TestAppContext, here: &TaskHere, id: &'static str) -> bool {
    let mut found = false;
    ui(cx, here.window, |window, _| {
        found = !window.find_all(id).is_empty()
    });
    found
}

fn close_the_top_dialog_here(cx: &mut TestAppContext, here: &TaskHere, by_button: bool) {
    ui(cx, here.window, |window, cx| {
        let bounds = match by_button {
            true => window.within("dialog").find("dialog-close").bounds(),
            false => window.find_all("dialog").last().unwrap().bounds(),
        };
        let at = match by_button {
            true => bounds.center(),
            false => bounds.origin - gpui_kit::point(px(8.), px(8.)),
        };
        window.pointer_move(at, None, cx);
        window.pointer_down(at, MouseButton::Left, cx);
        window.pointer_up(at, MouseButton::Left, cx);
    });
}

fn a_dialog_closed_with_the_mouse_saves_the_typed_text_here(
    cx: &mut TestAppContext,
    spot: TaskSpot,
    (case, by_button): (usize, bool),
) {
    type Saved = fn(&Store, &str) -> [String; 2];
    let mut elsewhere = cx.clone();
    let ws = workspaces_with_people(cx).ws;
    write_store(cx, |s| {
        let now = malakt_core::view::now();
        s.create_ai_skill(Some(&ws), "r6tn2wqd", "")?;
        s.create_routine(Some(&ws), None, "r6tn2wqd", None, &now)?;
        s.create_schedule(Some(&ws), "r6tn2wqd", None, &now)
    });
    let here = task_place_sized(cx, spot, win(1280., 2400.));
    let cx = &mut here.cx(cx);
    open_settings_here(cx, &here, &ws);
    let cases: [(&str, &str, [&str; 2], Saved); 3] = [
        (
            "ws-skills",
            "ai-skill-fold",
            ["ai-skill-name", "ai-skill-body"],
            |s, ws| {
                let r = s.ai_skills(Some(ws)).unwrap().remove(0);
                [r.name, r.body]
            },
        ),
        (
            "ws-routines",
            "routine-fold",
            ["routine-name", "routine-prompt"],
            |s, ws| {
                let r = s.routines(Some(ws)).unwrap().remove(0);
                [r.name, r.prompt]
            },
        ),
        (
            "ws-schedules",
            "schedule-fold",
            ["schedule-title", "schedule-ai"],
            |s, ws| {
                let r = s.schedules(Some(ws)).unwrap().remove(0);
                [r.title, r.ai]
            },
        ),
    ];
    let (open, fold, fields, saved) = cases[case];
    for (n, field) in fields.into_iter().enumerate() {
        let text = format!("h4vz9kbc{by_button}");
        click_task_here(cx, &here, open);
        if !found_in(cx, &here, field) {
            click_task_here(cx, &here, (fold, 0usize));
        }
        type_here(cx, &here, field, &text);
        close_the_top_dialog_here(cx, &here, by_button);
        assert!(!found_in(cx, &here, field), "{spot:?} {field}");
        assert!(found_in(cx, &here, open), "{spot:?} {field}");
        let now = store(&mut elsewhere, |s| saved(s, &ws));
        assert_eq!(now[n], text, "{spot:?} {field}");
    }
}
every_task_place!(
    every_task_place_saves_the_text_of_a_skill_closed_with_the_button,
    |cx, spot| a_dialog_closed_with_the_mouse_saves_the_typed_text_here(cx, spot, (0, true))
);
every_task_place!(
    every_task_place_saves_the_text_of_a_skill_closed_from_outside,
    |cx, spot| a_dialog_closed_with_the_mouse_saves_the_typed_text_here(cx, spot, (0, false))
);
every_task_place!(
    every_task_place_saves_the_text_of_a_routine_closed_with_the_button,
    |cx, spot| a_dialog_closed_with_the_mouse_saves_the_typed_text_here(cx, spot, (1, true))
);
every_task_place!(
    every_task_place_saves_the_text_of_a_routine_closed_from_outside,
    |cx, spot| a_dialog_closed_with_the_mouse_saves_the_typed_text_here(cx, spot, (1, false))
);
every_task_place!(
    every_task_place_saves_the_text_of_a_schedule_closed_with_the_button,
    |cx, spot| a_dialog_closed_with_the_mouse_saves_the_typed_text_here(cx, spot, (2, true))
);
every_task_place!(
    every_task_place_saves_the_text_of_a_schedule_closed_from_outside,
    |cx, spot| a_dialog_closed_with_the_mouse_saves_the_typed_text_here(cx, spot, (2, false))
);

fn a_typed_date_and_estimate_are_kept_by_the_buttons_beside_them_here(
    cx: &mut TestAppContext,
    spot: TaskSpot,
) {
    let mut elsewhere = cx.clone();
    let id = write_store(cx, |s| {
        let draft = malakt_core::TaskDraft {
            title: "r6tn2wqd".into(),
            due: Some("2027-01-05 21:00".into()),
            ..Default::default()
        };
        Ok(s.create_task(None, &draft)?.id)
    });
    let here = task_place_sized(cx, spot, win(1280., 2400.));
    let cx = &mut here.cx(cx);
    click_task_here(cx, &here, ("title", 0usize));
    let mut saved = || store(&mut elsewhere, |s| s.task(&id).unwrap());

    click_task_here(cx, &here, "due-value");
    type_here(cx, &here, "pick-date-input", "2027/2/3");
    click_task_here(cx, &here, ("time-chip", 0usize));
    assert_eq!(saved().due.as_deref(), Some("2027-02-03 09:00"), "{spot:?}");
    type_here(cx, &here, "pick-time-input", "17時");
    click_task_here(cx, &here, ("date-chip", 1usize));
    let tomorrow = malakt_core::view::add_days(&malakt_core::view::today(), 1);
    assert_eq!(saved().due, Some(format!("{tomorrow} 17:00")), "{spot:?}");
    press(cx, here.window, "escape");

    click_task_here(cx, &here, "estimate-value");
    type_here(cx, &here, "estimate-input", "3時間");
    click_task_here(cx, &here, "estimate-hours-plus");
    assert_eq!(
        saved().estimate,
        malakt_core::estimate::parse("4時間"),
        "{spot:?}"
    );
}
every_task_place!(
    every_task_place_keeps_a_typed_date_and_estimate_beside_the_buttons,
    a_typed_date_and_estimate_are_kept_by_the_buttons_beside_them_here
);

#[gpui_kit::test]
fn the_button_of_the_bulk_due_dialog_uses_the_typed_date(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    quick_add(cx, window, "r6tn2wqd");
    quick_add(cx, window, "h4vz9kbc");
    click(cx, window, "nav-all");
    click(cx, window, "select-all");
    click(cx, window, "bulk-due");
    click(cx, window, "pick-date-input");
    input(cx, window, "2027/2/3 17時");
    click(cx, window, "bulk-due-submit");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
    for task in all_tasks(cx) {
        assert_eq!(task.due.as_deref(), Some("2027-02-03 17:00"));
    }
}

fn typed_texts_stay_over_the_app_lock_here(cx: &mut TestAppContext, spot: TaskSpot) {
    use malakt_mahoz::state::CustomizeSection;
    let mut elsewhere = cx.clone();
    let (id, person) = write_store(cx, |s| {
        malakt_core::lock::enable(s)?;
        Ok((
            s.add_task_in(None, "r6tn2wqd")?.id,
            s.create_person("r6tn2wqd", false)?.id,
        ))
    });
    let here = task_place_sized(cx, spot, win(1280., 1600.));
    let cx = &mut here.cx(cx);
    ui(cx, here.window, |window, _| window.activate_window());
    let lock_and_unlock = |cx: &mut TestAppContext| {
        cx.update(db::lock_now);
        ui(cx, here.window, |_, _| {});
        cx.update(db::unlock);
        ui(cx, here.window, |_, _| {});
    };
    click_task_here(cx, &here, ("title", 0usize));
    click_task_here(cx, &here, "detail-title");
    press(cx, here.window, "secondary-a");
    input(cx, here.window, "h4vz9kbc");
    lock_and_unlock(cx);
    click_task_here(cx, &here, "title-input");
    press(cx, here.window, "enter");
    let title = store(&mut elsewhere, |s| s.task(&id).unwrap().title);
    assert_eq!(title, "h4vz9kbc", "{spot:?}");

    ui(cx, here.window, |window, cx| {
        here.root.update(cx, |v, cx| {
            v.open_appearance(window, cx);
            v.show_appearance_section(CustomizeSection::People, window, cx);
            v.rename_person(person.clone(), window, cx)
        })
    });
    ui(cx, here.window, |_, _| {});
    input(cx, here.window, "p7ycm3xs");
    lock_and_unlock(cx);
    let people = store(&mut elsewhere, |s| s.people().unwrap());
    let person = people.into_iter().find(|p| p.id == person).unwrap();
    assert_eq!(person.name, "p7ycm3xs", "{spot:?}");
}
every_task_place!(
    every_task_place_keeps_typed_texts_over_the_app_lock,
    typed_texts_stay_over_the_app_lock_here
);

#[gpui_kit::test]
fn a_text_typed_before_a_window_or_the_app_closes_is_saved(cx: &mut TestAppContext) {
    type Close = fn(&mut TestAppContext, AnyWindowHandle);
    let ways: [Close; 4] = [
        |cx, window| assert!(os_close(cx, window)),
        |cx, window| {
            let at = header_spot(cx, window);
            close_from_the_window_menu(cx, window, at)
        },
        |cx, window| {
            let at = header_spot(cx, window);
            quit_from_the_window_menu(cx, window, at)
        },
        |cx, _| cx.update(|cx| cx.shutdown()),
    ];
    for (n, close) in ways.into_iter().enumerate() {
        let cx = &mut cx.new_app();
        start(cx);
        cx.update(malakt_mahoz::quit_when_main_closes);
        let id = write_store(cx, |s| Ok(s.add_task_in(None, "r6tn2wqd")?.id));
        cx.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
        let (window, view) = cx.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
        cx.run_until_parked();
        ui(cx, window, |window, cx| {
            view.update(cx, |v, cx| v.open_panel(&id, window, cx))
        });
        ui(cx, window, |window, cx| {
            view.update(cx, |v, cx| {
                v.start_editing(malakt_mahoz::state::Editing::Description, window, cx)
            })
        });
        input(cx, window, "吾輩は猫である");
        close(cx, window);
        cx.run_until_parked();
        let saved = store(cx, |s| s.task(&id).unwrap().description);
        assert_eq!(saved, "吾輩は猫である", "{n}");
    }
}

#[gpui_kit::test]
fn material_plugins_offer_backgrounds_and_sounds_only_while_approved(cx: &mut TestAppContext) {
    use malakt_mahoz::plugins;
    use malakt_mahoz::state::CustomizeSection;
    start(cx);
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("q7xk2mvp");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(
        dir.join("plugin.toml"),
        r##"id = "q7xk2mvp"
name = "吾輩"
version = "1.0.0"
api = 1
[[styles]]
id = "k3vn8rtc"
title = "猫"
css = "background-color: #123456"
[[sounds]]
id = "y9fz3wqd"
title = "名前"
file = "y9fz3wqd.wav"
"##,
    )
    .unwrap();
    std::fs::write(
        dir.join("y9fz3wqd.wav"),
        include_bytes!("../plugins/studio/wood.wav"),
    )
    .unwrap();
    let folders = serde_json::to_string(&[root.path().display().to_string()]).unwrap();
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store
                .set_setting(plugins::SETTING_DEFAULT, Some("off"))
                .unwrap();
            db.store
                .set_setting(plugins::SETTING_DIRS, Some(&folders))
                .unwrap();
        })
    });
    let (window, view) = open(cx, wide());
    open_section(cx, window, &view, CustomizeSection::Plugins);
    let check = |cx: &mut TestAppContext, enabled: bool| {
        ui(cx, window, |window, cx| {
            let list = view.update(cx, |v, cx| {
                v.run_ai_tool("list_plugins", &serde_json::json!({}), window, cx)
                    .unwrap()
            });
            assert_eq!(list.contains("plugin:q7xk2mvp/k3vn8rtc"), enabled);
            assert_eq!(list.contains("plugin:q7xk2mvp/y9fz3wqd"), enabled);
        });
    };
    check(cx, false);
    click(cx, window, ("plugin-switch", 0usize));
    ui(cx, window, |window, _| {
        assert!(window.try_find(("plugin-material", 0usize)).is_some());
    });
    click(cx, window, "plugin-approve");
    check(cx, true);
    click(cx, window, ("plugin-switch", 0usize));
    check(cx, false);
}

#[gpui_kit::test]
fn a_hint_that_is_replaced_later_is_told_in_the_shown_language(cx: &mut TestAppContext) {
    use malakt_mahoz::language::{hint_line, retell};
    use malakt_words::{within, Lang};
    start(cx);
    let (window, view) = open(cx, win(1600., 900.));
    let input = cx.update(|cx| view.read(cx).inputs.customize_search.clone());
    let shown = |cx: &mut TestAppContext| {
        cx.update(|cx| input.read(cx).presentation().placeholder().to_string())
    };
    within(Lang::En, || {
        ui(cx, window, |window, cx| {
            hint_line(&input, "任意", window, cx)
        });
        assert_eq!(shown(cx), "Optional");
    });
    ui(cx, window, |_, cx| retell(cx));
    assert_eq!(shown(cx), "任意");
    ui(cx, window, |window, cx| hint_line(&input, "", window, cx));
    ui(cx, window, |_, cx| retell(cx));
    assert_eq!(shown(cx), "");
}

#[gpui_kit::test]
fn the_language_is_picked_in_settings_and_the_hints_follow(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    start(cx);
    let (window, view) = open(cx, win(1600., 900.));
    let hint = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let input = &view.read(cx).inputs.customize_search;
            input.read(cx).presentation().placeholder().to_string()
        })
    };
    let saved = |cx: &mut TestAppContext| store(cx, |s| s.setting("language").unwrap());
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_appearance(window, cx))
    });
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.show_appearance_section(malakt_mahoz::state::CustomizeSection::Language, window, cx)
        })
    });
    assert_eq!(saved(cx), None);
    assert_eq!(hint(cx), "設定を検索");
    for (chip, code, told) in [
        (2usize, Some("en"), "Search settings"),
        (1, Some("ja"), "設定を検索"),
        (2, Some("en"), "Search settings"),
        (0, None, "設定を検索"),
    ] {
        click(cx, window, ("language", chip));
        assert_eq!(saved(cx).as_deref(), code);
        assert_eq!(hint(cx), told);
    }
}

#[gpui_kit::test]
fn the_languages_stand_in_one_column_and_an_added_one_brings_a_search_box(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    start(cx);
    let (window, view) = open(cx, win(1600., 900.));
    let show = |cx: &mut TestAppContext| {
        ui(cx, window, |window, cx| {
            view.update(cx, |v, cx| v.open_appearance(window, cx))
        });
        ui(cx, window, |window, cx| {
            view.update(cx, |v, cx| {
                v.show_appearance_section(
                    malakt_mahoz::state::CustomizeSection::Language,
                    window,
                    cx,
                )
            })
        });
    };
    show(cx);
    ui(cx, window, |window, _| {
        let rows: Vec<_> = (0..6usize)
            .map(|ix| window.find(("language", ix)).bounds())
            .collect();
        for pair in rows.windows(2) {
            assert_eq!(pair[0].origin.x, pair[1].origin.x);
            assert_eq!(pair[0].size.width, pair[1].size.width);
            assert!(pair[1].origin.y >= pair[0].bottom());
        }
        assert!(window.try_find("language-search").is_none());
    });

    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("language-qx");
    std::fs::create_dir(&dir).unwrap();
    for (file, text) in malakt_plugins::languages::started("qx", "Q7xk2mvp").unwrap() {
        std::fs::write(dir.join(file), text).unwrap();
    }
    let folders = serde_json::to_string(&[root.path().display().to_string()]).unwrap();
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store
                .set_setting(malakt_mahoz::plugins::SETTING_DEFAULT, Some("off"))
                .unwrap();
            db.store
                .set_setting(malakt_mahoz::plugins::SETTING_DIRS, Some(&folders))
                .unwrap();
        })
    });
    cx.update(malakt_mahoz::plugins::refresh);
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            let args = serde_json::json!({"plugin_id": "language-qx", "enabled": true});
            v.run_ai_tool("set_plugin_enabled", &args, window, cx)
                .unwrap();
        })
    });
    click(cx, window, "plugin-approve");
    cx.run_until_parked();
    cx.update(|cx| view.update(cx, |v, cx| v.dismiss(cx)));
    show(cx);
    ui(cx, window, |window, cx| {
        tap(window, "language-search", cx);
        type_text(window, "q7xk", cx);
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find(("language", 6usize)).is_some());
        assert!(window.try_find(("language", 0usize)).is_none());
    });
    for choice in [
        malakt_mahoz::theme::Choice::Light,
        malakt_mahoz::theme::Choice::Dark,
    ] {
        ui(cx, window, |window, cx| {
            malakt_mahoz::theme::set(choice, window, cx).unwrap()
        });
        round_corners_show_what_is_around(cx, window, &format!("languages {choice:?}"));
    }
}

#[gpui_kit::test]
fn a_morning_in_a_new_workspace_adds_tasks_subtasks_and_completes_one(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));

    click(cx, window, "add-workspace");
    ui(cx, window, |window, cx| {
        type_text(window, "族であったそ", cx);
        strike(window, "enter", cx);
    });
    let workspace = store(cx, |s| s.workspaces().unwrap()).remove(0);
    cx.update(|cx| assert_eq!(view.read(cx).nav, Nav::Workspace(workspace.id.clone())));

    for title in ["じめじめした所", "書生という人間", "一番獰悪な種族"] {
        click_input_press(cx, window, "quick-add", title, "enter");
    }
    let inside = store(cx, |s| {
        s.tasks(&workspace.id, &TaskFilter::default()).unwrap()
    });
    assert_eq!(inside.len(), 3);
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.visible.len(), 3);
        assert_eq!(v.counts.open, 3);
    });

    click(cx, window, ("title", 0usize));
    let opened = cx
        .update(|cx| view.read(cx).panel.clone())
        .expect("詳細が開く");
    click_input_press(cx, window, "subtask-input", "恐しいとも思わ", "enter");
    click_input_press(cx, window, "subtask-input", "何でも薄暗い", "enter");
    let subtasks = store(cx, |s| s.subtasks(&opened).unwrap());
    assert_eq!(subtasks.len(), 2);
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.detail.as_ref().unwrap().subtasks.len(), 2);
        assert_eq!(v.inputs.subtask.read(cx).value().as_ref(), "");
        assert_eq!(v.visible.len(), 5);
        assert_eq!((v.counts.open, v.counts.closed), (5, 0));
    });

    let first = subtasks[0].id.clone();
    click(cx, window, ("subtask", 0usize));
    cx.update(|cx| assert_eq!(view.read(cx).panel.as_deref(), Some(first.as_str())));
    click(cx, window, "to-completed");
    let done = store(cx, |s| s.subtasks(&opened).unwrap())
        .iter()
        .filter(|t| t.status == Status::Completed)
        .count();
    assert_eq!(done, 1);
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(workspace.id.clone()), cx)));
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_panel(&opened, window, cx))
    });
    cx.update(|cx| assert_eq!(view.read(cx).detail.as_ref().unwrap().subtasks.len(), 2));

    click(cx, window, "to-completed");
    let task = store(cx, |s| s.task(&opened).unwrap());
    assert_eq!(task.status, Status::Completed);
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.modal, Modal::None);
        assert_eq!(v.visible.len(), 3);
        assert_eq!((v.counts.open, v.counts.closed), (3, 2));
    });

    click(cx, window, "close-panel");
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.panel, None);
        assert_eq!(v.visible.len(), 3);
        assert_eq!((v.counts.open, v.counts.closed), (3, 2));
    });
}

#[gpui_kit::test]
fn a_low_priority_filter_bulk_change_then_undo_and_redo_keep_the_hidden_rows(
    cx: &mut TestAppContext,
) {
    start(cx);
    let made = |title: &str, priority: u8| malakt_core::TaskDraft {
        title: title.into(),
        priority,
        ..Default::default()
    };
    let ids = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            [
                ("じめじめした所", 9u8),
                ("書生という人間", 9),
                ("一番獰悪な種族", 1),
                ("何でも薄暗い", 5),
                ("ニャーニャー泣いて", 9),
            ]
            .map(|(title, priority)| {
                db.store
                    .create_task(None, &made(title, priority))
                    .unwrap()
                    .id
            })
        })
    });
    let (a, b, c, d, e) = (&ids[0], &ids[1], &ids[2], &ids[3], &ids[4]);
    let (window, view) = open(cx, wide());
    click(cx, window, "nav-all");

    let visible = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let v = view.read(cx);
            v.visible
                .iter()
                .map(|&ix| v.tasks[ix].id.clone())
                .collect::<Vec<_>>()
        })
    };
    let state = |cx: &mut TestAppContext, id: &str| {
        let task = store(cx, |s| s.task(id).unwrap());
        (task.status, task.priority)
    };

    click(cx, window, "filters-toggle");
    click(cx, window, "f-priority");
    pick(cx, window, "低");
    let low = visible(cx);
    assert_eq!(low.len(), 3);
    assert!(low.contains(a) && low.contains(b) && low.contains(e));
    let row = |cx: &mut TestAppContext, id: &str| visible(cx).iter().position(|x| x == id).unwrap();

    let (ra, rb) = (row(cx, a), row(cx, b));
    click(cx, window, ("select", ra));
    click(cx, window, ("select", rb));
    cx.update(|cx| assert_eq!(view.read(cx).selected.len(), 2));

    click(cx, window, ("bulk-status", 1usize));
    assert_eq!(state(cx, a), (Status::InProcess, 9));
    assert_eq!(state(cx, b), (Status::InProcess, 9));
    assert_eq!(state(cx, e), (Status::NeedsAction, 9));
    assert_eq!(visible(cx).len(), 3);

    click(cx, window, ("bulk-prio", 1usize));
    assert_eq!(state(cx, a), (Status::InProcess, 1));
    assert_eq!(state(cx, b), (Status::InProcess, 1));
    assert_eq!(visible(cx), vec![e.clone()]);
    assert_eq!(state(cx, c), (Status::NeedsAction, 1));
    assert_eq!(state(cx, d), (Status::NeedsAction, 5));

    click(cx, window, "f-priority-clear");
    assert_eq!(visible(cx).len(), 5);

    press(cx, window, "secondary-z");
    assert_eq!(state(cx, a), (Status::InProcess, 9));
    assert_eq!(state(cx, b), (Status::InProcess, 9));
    assert_eq!(visible(cx).len(), 5);

    press(cx, window, "secondary-z");
    assert_eq!(state(cx, a), (Status::NeedsAction, 9));
    assert_eq!(state(cx, b), (Status::NeedsAction, 9));
    assert_eq!(state(cx, c), (Status::NeedsAction, 1));
    assert_eq!(state(cx, d), (Status::NeedsAction, 5));
    assert_eq!(state(cx, e), (Status::NeedsAction, 9));

    press(cx, window, "secondary-shift-z");
    assert_eq!(state(cx, a), (Status::InProcess, 9));
    assert_eq!(state(cx, b), (Status::InProcess, 9));
    assert_eq!(state(cx, c), (Status::NeedsAction, 1));
    assert_eq!(state(cx, d), (Status::NeedsAction, 5));
    assert_eq!(state(cx, e), (Status::NeedsAction, 9));
}

#[gpui_kit::test]
fn a_weekly_task_completed_with_a_comment_leaves_a_fresh_next_copy_after_reopening(
    cx: &mut TestAppContext,
) {
    start(cx);
    let task = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let draft = malakt_core::TaskDraft {
                title: "何でも薄暗いじめじめした所".into(),
                due: Some("2099-11-30 10:00".into()),
                ..Default::default()
            };
            db.store.create_task(None, &draft).unwrap()
        })
    });
    let (window, view) = open(cx, wide());
    click(cx, window, "nav-all");
    click(cx, window, ("title", 0usize));

    click(cx, window, "task-repeat");
    pick(cx, window, "毎週 月");
    assert_eq!(
        store(cx, |s| s.repeat(&task.id).unwrap()).unwrap().next_at,
        "2099-12-07 00:00"
    );

    click(cx, window, "status-with-comment");
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).modal,
            Modal::Status(task.id.clone(), Status::Completed)
        )
    });
    ui(cx, window, |window, cx| {
        type_text(window, "捕えて煮て食うという話である", cx);
        tap(window, "status-submit", cx);
    });
    assert_eq!(
        store(cx, |s| s.task(&task.id).unwrap()).status,
        Status::Completed
    );
    let comments = store(cx, |s| s.comments(&task.id).unwrap());
    assert_eq!(comments.len(), 1);
    assert!(comments[0].is_completion_report());
    assert!(comments[0].body.contains("捕えて煮て食う"));

    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            assert!(db.sweep_repeats("2099-12-07 09:00"));
            cx.notify();
        })
    });
    cx.run_until_parked();
    let copy = all_tasks(cx)
        .into_iter()
        .find(|t| t.id != task.id)
        .expect("次の回ができる");
    assert_eq!(copy.due.as_deref(), Some("2099-12-07 10:00"));
    assert!(store(cx, |s| s.comments(&copy.id).unwrap()).is_empty());

    let (window2, view2) = open(cx, wide());
    click(cx, window2, "nav-all");
    cx.update(|cx| {
        let v = view2.read(cx);
        assert_eq!(v.visible.len(), 1);
        assert_eq!((v.counts.open, v.counts.closed), (1, 1));
        assert!(v
            .tasks
            .iter()
            .any(|t| t.id == copy.id && t.status == Status::NeedsAction));
    });
    click(cx, window2, ("title", 0usize));
    cx.update(|cx| {
        let v = view2.read(cx);
        assert!(v.detail.is_some());
    });
    let shown = cx
        .update(|cx| view2.read(cx).panel.clone())
        .expect("詳細が開く");
    let opened_copy = store(cx, |s| s.task(&shown).unwrap());
    assert_eq!(opened_copy.id, copy.id);
    assert!(store(cx, |s| s.comments(&shown).unwrap()).is_empty());
    assert_eq!(opened_copy.due.as_deref(), Some("2099-12-07 10:00"));
}

#[gpui_kit::test]
fn deleting_a_workspace_moves_a_linked_task_and_undo_brings_the_rows_back(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    let (ws1, ws2, t1, t2) = write_in(cx, &view, |s| {
        let ws1 = s.create_workspace(None, "族であったそ")?.id;
        let ws2 = s.create_workspace(None, "見当がつかぬ")?.id;
        s.set_workspace_icon(&ws1, Some("rocket"), Some("orange"))?;
        let t1 = s.add_task_in(Some(&ws1), "ここで始め")?.id;
        let t2 = s.add_task_in(Some(&ws1), "何でも薄暗い")?.id;
        s.link_task(&t1, &ws2)?;
        Ok((ws1, ws2, t1, t2))
    })
    .unwrap();
    let go = |cx: &mut TestAppContext, ws: &str| {
        cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(ws.to_owned()), cx)));
        cx.run_until_parked();
    };
    let shown = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).visible.len());
    let order = |cx: &mut TestAppContext| {
        store(cx, |s| s.workspaces().unwrap())
            .into_iter()
            .map(|w| w.id)
            .collect::<Vec<_>>()
    };

    assert_eq!(order(cx), vec![ws1.clone(), ws2.clone()]);
    go(cx, &ws2);
    assert_eq!(shown(cx), 1);
    go(cx, &ws1);
    assert_eq!(shown(cx), 2);

    let row = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            view.read(cx)
                .workspaces
                .iter()
                .position(|w| w.id == ws1)
                .unwrap()
        })
    };
    let at = row(cx);
    click(cx, window, ("ws-more", at));
    pick(cx, window, "削除");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::DeleteWorkspace(ws1.clone())));
    click(cx, window, "confirm-delete-workspace");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));

    assert_eq!(order(cx), vec![ws2.clone()]);
    let moved = store(cx, |s| s.task(&t1).unwrap());
    assert_eq!(moved.workspace_id.as_deref(), Some(ws2.as_str()));
    go(cx, &ws2);
    assert_eq!(shown(cx), 1);

    press(cx, window, "secondary-z");
    assert_eq!(order(cx), vec![ws1.clone(), ws2.clone()]);
    let back = store(cx, |s| s.workspaces().unwrap()).remove(0);
    assert_eq!(back.name, "族であったそ");
    assert_eq!(back.icon.as_deref(), Some("rocket"));
    assert_eq!(back.color.as_deref(), Some("orange"));
    assert_eq!(
        store(cx, |s| s.task(&t1).unwrap()).workspace_id.as_deref(),
        Some(ws1.as_str())
    );
    go(cx, &ws1);
    assert_eq!(shown(cx), 2);
    assert!(
        store(cx, |s| s.tasks(&ws1, &TaskFilter::default()).unwrap())
            .iter()
            .any(|t| t.id == t2)
    );
}

#[gpui_kit::test]
fn a_task_found_by_search_moves_to_another_workspace_and_stays_found_there(
    cx: &mut TestAppContext,
) {
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    let (src, dst, moving, staying) = write_in(cx, &view, |s| {
        let src = s.create_workspace(None, "族であったそ")?.id;
        let dst = s.create_workspace(None, "見当がつかぬ")?.id;
        let moving = s.add_task_in(Some(&src), "ここで始め")?.id;
        let staying = s.add_task_in(Some(&src), "何でも薄暗い")?.id;
        Ok((src, dst, moving, staying))
    })
    .unwrap();
    let go = |cx: &mut TestAppContext, ws: &str| {
        cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(ws.to_owned()), cx)));
        cx.run_until_parked();
    };
    let shown = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let v = view.read(cx);
            v.visible
                .iter()
                .map(|&ix| v.tasks[ix].id.clone())
                .collect::<Vec<_>>()
        })
    };

    go(cx, &src);
    assert_eq!(shown(cx).len(), 2);
    click_input(cx, window, "task-search", "ここで始め");
    assert_eq!(shown(cx), vec![moving.clone()]);

    click(cx, window, ("title", 0usize));
    click(cx, window, "move-task");
    click(cx, window, ("move-to", 1usize));
    assert_eq!(
        store(cx, |s| s.task(&moving).unwrap())
            .workspace_id
            .as_deref(),
        Some(dst.as_str())
    );
    assert_eq!(
        store(cx, |s| s.task(&staying).unwrap())
            .workspace_id
            .as_deref(),
        Some(src.as_str())
    );

    click(cx, window, "close-panel");
    click(cx, window, "task-search-clear");
    cx.update(|cx| assert_eq!(view.read(cx).query.q, ""));
    go(cx, &dst);
    assert_eq!(shown(cx), vec![moving.clone()]);
    go(cx, &src);
    assert_eq!(shown(cx), vec![staying.clone()]);
}

#[gpui_kit::test]
fn a_task_due_today_opened_from_home_and_moved_to_tomorrow_shows_the_new_day_at_home(
    cx: &mut TestAppContext,
) {
    start(cx);
    let today = malakt_core::view::today();
    let task = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let draft = malakt_core::TaskDraft {
                title: "何でも薄暗い".into(),
                due: Some(today.clone()),
                ..Default::default()
            };
            db.store.create_task(None, &draft).unwrap().id
        })
    });
    let (window, view) = open(cx, wide());
    click(cx, window, "nav-home");
    let due = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            view.read(cx)
                .due
                .iter()
                .map(|t| t.id.clone())
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(due(cx), vec![task.clone()]);

    click(cx, window, ("home-due", 0usize));
    cx.update(|cx| assert_eq!(view.read(cx).panel.as_deref(), Some(task.as_str())));
    let picker = DuePicker {
        window,
        view: view.clone(),
    };
    picker.click(cx, "due-value");
    picker.type_in(cx, "pick-date-input", "明日");
    let tomorrow = tomorrow();
    assert_eq!(picker.due(cx), Some(tomorrow.clone()));
    assert_eq!(
        store(cx, |s| s.task(&task).unwrap()).due.as_deref(),
        Some(tomorrow.as_str())
    );

    click(cx, window, "nav-home");
    cx.update(|cx| {
        let v = view.read(cx);
        let listed: Vec<_> = v.due.iter().filter(|t| t.id == task).collect();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].due.as_deref(), Some(tomorrow.as_str()));
    });
}

#[gpui_kit::test]
fn two_panes_move_rows_between_the_lists_and_undo_brings_them_back(cx: &mut TestAppContext) {
    start(cx);
    let panes = two_task_panes(cx, &["じめじめした所", "書生という人間"]);
    let id_of = |cx: &mut TestAppContext, title: &str| {
        all_tasks(cx)
            .into_iter()
            .find(|t| t.title == title)
            .unwrap()
            .id
    };
    let first = id_of(cx, "じめじめした所");
    let second = id_of(cx, "書生という人間");

    panes.click(cx, false, ("select", 1usize));
    cx.update(|cx| assert_eq!(panes.left.read(cx).selected.len(), 1));

    let row_on_right = |cx: &mut TestAppContext, id: &str| {
        cx.update(|cx| {
            let v = panes.right.read(cx);
            v.visible.iter().position(|&i| v.tasks[i].id == id).unwrap()
        })
    };
    let row = row_on_right(cx, &first);
    panes.click(cx, true, ("title", row));
    panes.click(cx, true, "to-completed");
    assert_eq!(panes.both(cx, |v| v.visible.len()), (1, 1));
    assert_eq!(panes.both(cx, |v| v.counts.closed), (1, 1));
    cx.update(|cx| assert_eq!(panes.left.read(cx).selected.len(), 1));

    panes.click(cx, true, "close-panel");
    let row = row_on_right(cx, &second);
    panes.click(cx, true, ("title", row));
    cx.update(|cx| assert_eq!(panes.right.read(cx).panel.as_deref(), Some(second.as_str())));
    panes.click(cx, true, "to-cancelled");
    assert_eq!(
        store(cx, |s| s.task(&second).unwrap().status),
        Status::Cancelled
    );
    assert_eq!(panes.both(cx, |v| v.visible.len()), (0, 0));
    assert_eq!(panes.both(cx, |v| v.counts.closed), (2, 2));
    cx.update(|cx| assert_eq!(panes.left.read(cx).selected.len(), 0));

    press(cx, panes.window, "secondary-z");
    assert_eq!(
        store(cx, |s| s.task(&second).unwrap().status),
        Status::NeedsAction
    );
    assert_eq!(panes.both(cx, |v| v.visible.len()), (1, 1));
    assert_eq!(panes.both(cx, |v| v.counts.closed), (1, 1));

    press(cx, panes.window, "secondary-z");
    assert_eq!(
        store(cx, |s| s.task(&first).unwrap().status),
        Status::NeedsAction
    );
    assert_eq!(panes.both(cx, |v| v.visible.len()), (2, 2));
    assert_eq!(panes.both(cx, |v| v.counts.closed), (0, 0));
}

#[gpui_kit::test]
fn a_long_notice_ends_left_of_the_scrollbar(cx: &mut TestAppContext) {
    use malakt_mahoz::theme::{self, Choice};
    start(cx);
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store.set_due_alert_hour(0).unwrap();
            let me = db.store.create_person("q7xk2mvp", true).unwrap();
            let draft = malakt_core::TaskDraft {
                title: "吾輩は猫である。名前はまだ無い。".repeat(4),
                due: Some(malakt_core::view::today()),
                assignee_ids: vec![me.id.clone()],
                ..Default::default()
            };
            db.store.create_task(None, &draft).unwrap();
        })
    });
    let (window, _) = open(cx, wide());
    cx.run_until_parked();
    click(cx, window, "open-notices");
    ui(cx, window, |window, _| {
        let row = window.find(("notice", 0usize)).bounds();
        let list = window.find("notices-list").bounds();
        assert!(row.right() <= list.right() - px(16.));
    });
    for choice in [Choice::Light, Choice::Dark] {
        ui(cx, window, |window, cx| {
            theme::set(choice, window, cx).unwrap()
        });
        round_corners_show_what_is_around(cx, window, &format!("notices {choice:?}"));
    }
}

#[gpui_kit::test]
fn an_opened_failure_keeps_its_content_inside_the_round_corners(cx: &mut TestAppContext) {
    use malakt_core::notice::{Failure, Place};
    use malakt_mahoz::theme::{self, Choice};
    start(cx);
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let failure = Failure {
                what: "吾輩は猫である。名前はまだ無い。".repeat(4),
                target: "m2vx8rjd".into(),
                reason: "w9tz4bnc".into(),
                count: 3,
                detail: "h5pk7qse ".repeat(40),
                place: Some(Place::Sync),
            };
            db.store.put_failure_notice("c4wn8rtd", &failure).unwrap();
        })
    });
    let (window, _) = open(cx, wide());
    cx.run_until_parked();
    click(cx, window, "open-notices");
    click(cx, window, ("notice", 0usize));
    ui(cx, window, |window, _| {
        let row = window.find(("notice", 0usize)).bounds();
        for button in [("notice-place", 0usize), ("notice-copy", 0usize)] {
            let button = window.find(button).bounds();
            assert!(row.contains(&button.origin) && button.right() <= row.right());
        }
    });
    for choice in [Choice::Light, Choice::Dark] {
        ui(cx, window, |window, cx| {
            theme::set(choice, window, cx).unwrap()
        });
        round_corners_show_what_is_around(cx, window, &format!("opened failure {choice:?}"));
    }
}

#[gpui_kit::test]
fn due_notices_open_the_task_extend_it_and_finish_it_from_the_list(cx: &mut TestAppContext) {
    start(cx);
    let today = malakt_core::view::today();
    let ids = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store.set_due_alert_hour(0).unwrap();
            let me = db.store.create_person("q7xk2mvp", true).unwrap();
            ["じめじめした所", "書生という人間"].map(|title| {
                let draft = malakt_core::TaskDraft {
                    title: title.into(),
                    due: Some(today.clone()),
                    assignee_ids: vec![me.id.clone()],
                    ..Default::default()
                };
                db.store.create_task(None, &draft).unwrap().id
            })
        })
    });
    let (window, view) = open(cx, wide());
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(view.read(cx).unread_notices, 2));

    click(cx, window, "open-notices");
    click(cx, window, ("notice", 0usize));
    let opened = cx.update(|cx| view.read(cx).panel.clone()).unwrap();
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.modal, Modal::None);
        assert_eq!(v.unread_notices, 0);
    });

    click(cx, window, "due-value");
    ui(cx, window, |window, cx| {
        tap(window, "pick-date-input", cx);
        strike(window, "secondary-a", cx);
        strike(window, "backspace", cx);
        type_text(window, "2099-12-28", cx);
        strike(window, "enter", cx);
    });
    assert_eq!(
        store(cx, |s| s.task(&opened).unwrap().due),
        Some("2099-12-28".to_owned())
    );
    cx.update(|cx| assert_eq!(view.read(cx).unread_notices, 0));

    click(cx, window, "to-completed");
    assert_eq!(
        store(cx, |s| s.task(&opened).unwrap().status),
        Status::Completed
    );
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.modal, Modal::None);
        assert_eq!(v.unread_notices, 0);
    });

    click(cx, window, "close-panel");
    click(cx, window, "open-notices");
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.modal, Modal::Notices);
        assert_eq!(v.unread_notices, 0);
    });
    let other = ids.iter().find(|id| **id != opened).unwrap().clone();
    assert!(!has_id(cx, window, ("notice-done", 1usize)));
    assert_eq!(
        store(cx, |s| (
            s.task(&opened).unwrap().status,
            s.task(&other).unwrap().status
        )),
        (Status::Completed, Status::NeedsAction)
    );
}

#[gpui_kit::test]
fn a_changed_default_priority_leaves_the_earlier_quick_adds_alone_and_bulk_undo_restores_them(
    cx: &mut TestAppContext,
) {
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    let ws = write_in(cx, &view, |s| {
        Ok(s.create_workspace(None, "吾輩は猫である")?.id)
    })
    .unwrap();
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(ws.clone()), cx)));
    cx.run_until_parked();

    click(cx, window, "ws-settings");
    click(cx, window, ("def-prio", 1usize));
    click(cx, window, "ws-settings-save");
    let first_default = store(cx, |s| s.task_defaults(&ws).unwrap().priority).unwrap();
    for title in ["じめじめした所", "書生という人間"] {
        click_input_press(cx, window, "quick-add", title, "enter");
    }
    let priorities = |cx: &mut TestAppContext| {
        store(cx, |s| {
            s.tasks(&ws, &TaskFilter::default())
                .unwrap()
                .iter()
                .map(|t| (t.title.clone(), t.priority))
                .collect::<std::collections::BTreeMap<_, _>>()
        })
    };
    assert_eq!(priorities(cx).len(), 2);
    assert!(priorities(cx).values().all(|&p| p == first_default));

    click(cx, window, "ws-settings");
    click(cx, window, ("def-prio", 3usize));
    click(cx, window, "ws-settings-save");
    let changed = store(cx, |s| s.task_defaults(&ws).unwrap().priority).unwrap();
    assert_ne!(changed, first_default);
    click_input_press(cx, window, "quick-add", "一番獰悪な種族", "enter");
    let after = priorities(cx);
    assert_eq!(after.len(), 3);
    assert_eq!(after["一番獰悪な種族"], changed);
    assert_eq!(after["じめじめした所"], first_default);
    assert_eq!(after["書生という人間"], first_default);

    for row in 0..2usize {
        click(cx, window, ("select", row));
    }
    click(cx, window, ("bulk-prio", 2usize));
    let bulked = priorities(cx);
    assert_eq!(bulked["じめじめした所"], 5);
    assert_eq!(bulked["書生という人間"], 5);
    assert_eq!(bulked["一番獰悪な種族"], changed);

    press(cx, window, "secondary-z");
    assert_eq!(priorities(cx), after);
}

#[gpui_kit::test]
fn a_workspace_and_its_tasks_come_back_as_exported_after_a_delete_and_a_change(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("q7xk2mvp.zip");
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    click(cx, window, "add-workspace");
    ui(cx, window, |window, cx| {
        type_text(window, "吾輩は猫である", cx);
        strike(window, "enter", cx);
    });
    let ws = store(cx, |s| s.workspaces().unwrap()).remove(0).id;
    for title in ["じめじめした所", "書生という人間"] {
        click_input_press(cx, window, "quick-add", title, "enter");
    }
    let exported_ids: Vec<String> = all_tasks(cx).iter().map(|t| t.id.clone()).collect();
    assert_eq!(exported_ids.len(), 2);
    cx.update(|cx| view.update(cx, |v, cx| v.export_to(&path, cx)));
    assert!(path.exists());

    let row_of = |cx: &mut TestAppContext, title: &str| {
        cx.update(|cx| {
            let v = view.read(cx);
            v.visible
                .iter()
                .position(|&i| v.tasks[i].title == title)
                .unwrap()
        })
    };
    let row = row_of(cx, "じめじめした所");
    click(cx, window, ("title", row));
    click(cx, window, "to-completed");
    cx.update(|cx| view.update(cx, |v, cx| v.close_panel(cx)));
    let gone = all_tasks(cx)
        .into_iter()
        .find(|t| t.title == "書生という人間")
        .unwrap()
        .id;
    let row = row_of(cx, "書生という人間");
    click(cx, window, ("select", row));
    press(cx, window, "delete");
    click(cx, window, "confirm-delete-tasks");
    assert_eq!(all_tasks(cx).len(), 1);
    assert_eq!(
        store(cx, |s| s.task(&exported_ids[0]).unwrap().status),
        Status::Completed
    );

    cx.update(|cx| view.update(cx, |v, cx| v.import_from(&path, cx)));
    cx.run_until_parked();
    let tasks = all_tasks(cx);
    assert_eq!(tasks.len(), 2);
    assert!(tasks.iter().any(|t| t.id == gone));
    assert!(tasks
        .iter()
        .all(|t| t.workspace_id.as_deref() == Some(ws.as_str())));
    assert_eq!(
        store(cx, |s| s.task(&exported_ids[0]).unwrap().status),
        Status::NeedsAction
    );
    assert_eq!(store(cx, |s| s.workspaces().unwrap()).len(), 1);
}

#[gpui_kit::test]
fn a_subtask_taken_out_of_its_parent_moves_the_progress_and_undo_puts_it_back(
    cx: &mut TestAppContext,
) {
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    quick_add(cx, window, "じめじめした所");
    click(cx, window, ("title", 0usize));
    let parent = cx.update(|cx| view.read(cx).panel.clone()).unwrap();
    click_input_press(cx, window, "subtask-input", "書生という人間", "enter");
    click_input_press(cx, window, "subtask-input", "一番獰悪な種族", "enter");
    let children = store(cx, |s| s.subtasks(&parent).unwrap());
    assert_eq!(children.len(), 2);
    let (done, lone) = (children[0].id.clone(), children[1].id.clone());
    let finished = |cx: &mut TestAppContext| {
        store(cx, |s| {
            s.subtasks(&parent)
                .unwrap()
                .iter()
                .filter(|t| t.status == Status::Completed)
                .count()
        })
    };
    assert_eq!(finished(cx), 0);

    click(cx, window, ("subtask", 0usize));
    click(cx, window, "to-completed");
    assert_eq!(
        store(cx, |s| s.task(&done).unwrap().status),
        Status::Completed
    );
    assert_eq!(finished(cx), 1);
    cx.update(|cx| assert_eq!(view.read(cx).panel.as_deref(), Some(done.as_str())));

    click(cx, window, "parent-open");
    cx.update(|cx| assert_eq!(view.read(cx).panel.as_deref(), Some(parent.as_str())));
    click(cx, window, ("subtask", 1usize));
    cx.update(|cx| assert_eq!(view.read(cx).panel.as_deref(), Some(lone.as_str())));
    click(cx, window, "parent-clear");
    assert_eq!(store(cx, |s| s.task(&lone).unwrap().parent_id), None);
    assert_eq!(store(cx, |s| s.subtasks(&parent).unwrap().len()), 1);
    assert_eq!(finished(cx), 1);

    cx.update(|cx| view.update(cx, |v, cx| v.undo(false, cx)));
    ui(cx, window, |_, _| {});
    assert_eq!(
        store(cx, |s| s.task(&lone).unwrap().parent_id),
        Some(parent.clone())
    );
    assert_eq!(store(cx, |s| s.subtasks(&parent).unwrap().len()), 2);
    assert_eq!(finished(cx), 1);
}

#[gpui_kit::test]
fn due_order_follows_a_due_edit_and_a_new_task_and_survives_a_reopen(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let dated = |title: &str, due: &str| malakt_core::TaskDraft {
                title: title.into(),
                due: Some(due.into()),
                ..Default::default()
            };
            db.store
                .create_task(None, &dated("書生という人間", "2099-01-20"))
                .unwrap();
            db.store
                .create_task(None, &dated("じめじめした所", "2099-01-10"))
                .unwrap();
            db.store
                .create_task(None, &malakt_core::TaskDraft::titled("一番獰悪な種族"))
                .unwrap();
        })
    });
    click(cx, window, "nav-all");
    let titles = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let v = view.read(cx);
            v.visible
                .iter()
                .map(|&i| v.tasks[i].title.clone())
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(
        titles(cx),
        ["じめじめした所", "書生という人間", "一番獰悪な種族"]
    );

    quick_add(cx, window, "ニャーニャー泣いて");
    let after_add = titles(cx);
    assert_eq!(after_add.len(), 4);
    assert_eq!(after_add[..2], ["じめじめした所", "書生という人間"]);
    assert_eq!(after_add.last().unwrap(), "ニャーニャー泣いて");

    let row = after_add
        .iter()
        .position(|t| t == "書生という人間")
        .unwrap();
    click(cx, window, ("title", row));
    click(cx, window, "due-value");
    ui(cx, window, |window, cx| {
        tap(window, "pick-date-input", cx);
        strike(window, "secondary-a", cx);
        strike(window, "backspace", cx);
        type_text(window, "2099-01-05", cx);
        strike(window, "enter", cx);
    });
    click(cx, window, "close-panel");
    let moved = titles(cx);
    assert_eq!(moved[0], "書生という人間");
    assert_eq!(moved[1], "じめじめした所");
    assert_eq!(moved.len(), 4);

    let saved = cx.update(|cx| view.read(cx).session_state(cx));
    let (window, back) = open(cx, wide());
    let state = saved.clone();
    let restored = back.clone();
    ui(cx, window, move |window, cx| {
        restored.update(cx, |v, cx| v.restore_session(&state, window, cx))
    });
    let again = cx.update(|cx| {
        let v = back.read(cx);
        v.visible
            .iter()
            .map(|&i| v.tasks[i].title.clone())
            .collect::<Vec<_>>()
    });
    assert_eq!(again, moved);
    cx.update(|cx| assert_eq!(back.read(cx).session_state(cx), saved));
}

#[gpui_kit::test]
fn a_dropped_file_is_removed_from_the_detail_and_undo_brings_it_back(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    quick_add(cx, window, "吾輩は猫である");
    click(cx, window, ("title", 0usize));
    let id = all_tasks(cx).remove(0).id;

    let dir = tempfile::tempdir().unwrap();
    let notes = dir.path().join("q7xk2mvp.txt");
    std::fs::write(&notes, "何でも薄暗い\n".repeat(20)).unwrap();
    let shot = dir.path().join("q7xk2mvp.png");
    std::fs::write(&shot, tiny_png()).unwrap();
    drop_on(
        cx,
        window,
        "detail-panel",
        vec![notes.clone(), shot.clone()],
    );
    cx.run_until_parked();
    let names = |cx: &mut TestAppContext| {
        store(cx, |s| {
            s.attachments(&id)
                .unwrap()
                .iter()
                .map(|a| a.name.clone())
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(names(cx), ["q7xk2mvp.txt", "q7xk2mvp.png"]);
    cx.update(|cx| assert_eq!(view.read(cx).detail.as_ref().unwrap().attachments.len(), 2));

    click(cx, window, ("att-del", 0usize));
    assert_eq!(names(cx), ["q7xk2mvp.png"]);
    cx.update(|cx| assert_eq!(view.read(cx).detail.as_ref().unwrap().attachments.len(), 1));

    press(cx, window, "secondary-z");
    assert_eq!(names(cx), ["q7xk2mvp.txt", "q7xk2mvp.png"]);
    cx.update(|cx| assert_eq!(view.read(cx).detail.as_ref().unwrap().attachments.len(), 2));
}

#[gpui_kit::test]
fn a_hidden_column_sort_and_status_filter_survive_a_completion_and_a_reopen(
    cx: &mut TestAppContext,
) {
    use malakt_core::view::Sort;
    use malakt_mahoz::state::Column;
    start(cx);
    let made = |title: &str, status: Status, priority: u8| malakt_core::TaskDraft {
        title: title.into(),
        status,
        priority,
        ..Default::default()
    };
    let ids = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            [
                ("じめじめした所", Status::InProcess, 1u8),
                ("書生という人間", Status::NeedsAction, 9),
                ("一番獰悪な種族", Status::InProcess, 5),
            ]
            .map(|(title, status, priority)| {
                db.store
                    .create_task(None, &made(title, status, priority))
                    .unwrap()
                    .id
            })
        })
    });
    let (a, b, c) = (ids[0].clone(), ids[1].clone(), ids[2].clone());
    let (window, view) = open(cx, win(1600., 800.));
    click(cx, window, "nav-all");

    let visible = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let v = view.read(cx);
            v.visible
                .iter()
                .map(|&ix| v.tasks[ix].id.clone())
                .collect::<Vec<_>>()
        })
    };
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

    right_click(cx, ("col-menu", Column::Due as usize).into());
    pick(cx, window, "この列を隠す");
    cx.update(|cx| {
        assert!(
            view.read(cx)
                .columns
                .iter()
                .find(|c| c.column == Column::Due)
                .unwrap()
                .hidden
        )
    });

    right_click(cx, ("col-menu", Column::Priority as usize).into());
    pick(cx, window, "降順で並べ替え");
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!((v.query.sort, v.query.descending), (Sort::Priority, true));
    });
    assert_eq!(visible(cx), vec![b.clone(), c.clone(), a.clone()]);

    click(cx, window, "filters-toggle");
    click(cx, window, "f-status");
    pick(cx, window, "進行中");
    cx.update(|cx| assert_eq!(view.read(cx).query.status, Some(Status::InProcess)));
    assert_eq!(visible(cx), vec![c.clone(), a.clone()]);

    click(cx, window, ("title", 0usize));
    cx.update(|cx| assert_eq!(view.read(cx).panel.as_deref(), Some(c.as_str())));
    click(cx, window, "to-completed");
    assert_eq!(store(cx, |s| s.task(&c).unwrap().status), Status::Completed);
    assert_eq!(visible(cx), vec![a.clone()]);
    click(cx, window, "close-panel");
    assert_eq!(visible(cx), vec![a.clone()]);

    let saved = cx.update(|cx| view.read(cx).session_state(cx));
    let (window2, back) = open(cx, win(1600., 800.));
    let state = saved.clone();
    let restored = back.clone();
    ui(cx, window2, move |window, cx| {
        restored.update(cx, |v, cx| v.restore_session(&state, window, cx))
    });
    cx.update(|cx| {
        let v = back.read(cx);
        assert_eq!(v.query.status, Some(Status::InProcess));
        assert_eq!((v.query.sort, v.query.descending), (Sort::Priority, true));
        assert!(
            v.columns
                .iter()
                .find(|c| c.column == Column::Due)
                .unwrap()
                .hidden
        );
        assert_eq!(v.counts.closed, 1);
        let listed: Vec<_> = v.visible.iter().map(|&ix| v.tasks[ix].id.clone()).collect();
        assert_eq!(listed, vec![a.clone()]);
    });
}

#[gpui_kit::test]
fn a_title_and_priority_changed_in_a_detail_pane_update_a_search_in_the_other_pane(
    cx: &mut TestAppContext,
) {
    start(cx);
    let panes = two_task_panes(cx, &["じめじめした所", "書生という人間"]);
    let id_of = |cx: &mut TestAppContext, title: &str| {
        all_tasks(cx)
            .into_iter()
            .find(|t| t.title == title)
            .unwrap()
            .id
    };
    let first = id_of(cx, "じめじめした所");
    let second = id_of(cx, "書生という人間");

    panes.click(cx, false, "task-search");
    ui(cx, panes.window, |window, cx| {
        type_text(window, "じめじめ", cx)
    });
    assert_eq!(panes.both(cx, |v| v.visible.len()), (1, 2));

    let row = cx.update(|cx| {
        let v = panes.right.read(cx);
        v.visible
            .iter()
            .position(|&i| v.tasks[i].id == first)
            .unwrap()
    });
    panes.click(cx, true, ("title", row));
    cx.update(|cx| assert_eq!(panes.right.read(cx).panel.as_deref(), Some(first.as_str())));

    panes.click(cx, true, "detail-title");
    ui(cx, panes.window, |window, cx| {
        strike(window, "secondary-a", cx);
        strike(window, "backspace", cx);
        type_text(window, "何でも薄暗い", cx);
        strike(window, "enter", cx);
    });
    assert_eq!(store(cx, |s| s.task(&first).unwrap().title), "何でも薄暗い");
    assert_eq!(panes.both(cx, |v| v.visible.len()), (0, 2));

    let before = store(cx, |s| s.task(&first).unwrap().priority);
    panes.click(cx, true, "p-prio");
    press(cx, panes.window, "down");
    press(cx, panes.window, "enter");
    let after = store(cx, |s| s.task(&first).unwrap().priority);
    assert_ne!(after, before);
    assert_eq!(
        store(cx, |s| s.task(&second).unwrap().title),
        "書生という人間"
    );

    panes.click(cx, false, "task-search-clear");
    cx.update(|cx| assert_eq!(panes.left.read(cx).query.q, ""));
    let titles = cx.update(|cx| {
        let v = panes.left.read(cx);
        let mut titles: Vec<String> = v
            .visible
            .iter()
            .map(|&i| v.tasks[i].title.clone())
            .collect();
        titles.sort();
        titles
    });
    assert_eq!(
        titles,
        vec!["何でも薄暗い".to_owned(), "書生という人間".to_owned()]
    );
}

#[gpui_kit::test]
fn a_weekly_copy_with_a_moved_due_keeps_the_weekly_day_for_the_one_after(cx: &mut TestAppContext) {
    start(cx);
    let task = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let draft = malakt_core::TaskDraft {
                title: "ニャーニャー泣いて".into(),
                due: Some("2099-11-30 10:00".into()),
                ..Default::default()
            };
            db.store.create_task(None, &draft).unwrap()
        })
    });
    let (window, view) = open(cx, wide());
    click(cx, window, "nav-all");
    click(cx, window, ("title", 0usize));

    click(cx, window, "task-repeat");
    pick(cx, window, "毎週 月");
    assert_eq!(
        store(cx, |s| s.repeat(&task.id).unwrap()).unwrap().next_at,
        "2099-12-07 00:00"
    );

    click(cx, window, "to-completed");
    assert_eq!(
        store(cx, |s| s.task(&task.id).unwrap().status),
        Status::Completed
    );
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            assert!(db.sweep_repeats("2099-12-07 09:00"));
            cx.notify();
        })
    });
    cx.run_until_parked();
    let first_copy = all_tasks(cx)
        .into_iter()
        .find(|t| t.id != task.id)
        .expect("次の回ができる");
    assert_eq!(first_copy.due.as_deref(), Some("2099-12-07 10:00"));
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!((v.counts.open, v.counts.closed), (1, 1));
    });

    click(cx, window, "nav-all");
    click(cx, window, ("title", 0usize));
    cx.update(|cx| assert_eq!(view.read(cx).panel.as_deref(), Some(first_copy.id.as_str())));
    click(cx, window, "due-value");
    ui(cx, window, |window, cx| {
        tap(window, "pick-date-input", cx);
        strike(window, "secondary-a", cx);
        strike(window, "backspace", cx);
        type_text(window, "2099-12-09", cx);
        strike(window, "enter", cx);
    });
    assert_eq!(
        store(cx, |s| s.task(&first_copy.id).unwrap().due),
        Some("2099-12-09 10:00".to_owned())
    );
    assert!(store(cx, |s| s.repeat(&first_copy.id).unwrap()).is_some());

    click(cx, window, "to-completed");
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            assert!(db.sweep_repeats("2099-12-14 09:00"));
            cx.notify();
        })
    });
    cx.run_until_parked();
    let second_copy = all_tasks(cx)
        .into_iter()
        .find(|t| t.id != task.id && t.id != first_copy.id)
        .expect("その次の回ができる");
    assert_eq!(second_copy.due.as_deref(), Some("2099-12-16 10:00"));
    assert_eq!(
        store(cx, |s| s.repeat(&second_copy.id).unwrap())
            .unwrap()
            .next_at,
        "2099-12-21 00:00"
    );

    click(cx, window, "nav-all");
    cx.update(|cx| {
        let v = view.read(cx);
        let listed: Vec<_> = v.visible.iter().map(|&i| v.tasks[i].id.clone()).collect();
        assert_eq!(listed, vec![second_copy.id.clone()]);
        assert_eq!((v.counts.open, v.counts.closed), (1, 2));
    });
}

#[gpui_kit::test]
fn a_text_size_column_width_and_a_title_typed_in_the_list_are_kept_on_reopen(
    cx: &mut TestAppContext,
) {
    use malakt_mahoz::state::Column;
    start(cx);
    let id = write_store(cx, |s| Ok(s.add_task_in(None, "吾輩は猫である")?.id));
    let (window, view) = open(cx, win(1600., 800.));
    click(cx, window, "nav-all");
    let saved_zoom = |cx: &mut TestAppContext| store(cx, |s| s.setting("text.zoom").unwrap());
    let listed = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let v = view.read(cx);
            v.visible
                .iter()
                .map(|&i| v.tasks[i].title.clone())
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(listed(cx), vec!["吾輩は猫である".to_owned()]);

    cx.simulate_keystrokes(window, "secondary-=");
    assert_eq!(saved_zoom(cx).as_deref(), Some("110"));

    let due = cx.update(|cx| view.read(cx).column_width(Column::Due));
    let drag = |cx: &mut TestAppContext, id: gpui_kit::ElementId, dx: f32| {
        ui(cx, window, |window, cx| {
            let at = window.find(id).bounds().center();
            let to = at + gpui_kit::point(px(dx), px(0.));
            window.pointer_down(at, MouseButton::Left, cx);
            window.pointer_move(to, Some(MouseButton::Left), cx);
            window.pointer_up(to, MouseButton::Left, cx);
        });
    };
    drag(cx, ("col-resize", Column::Due as usize).into(), -60.);
    let widened = cx.update(|cx| view.read(cx).column_width(Column::Due));
    assert!(widened > due, "{due} → {widened}");

    ui(cx, window, |window, cx| {
        view.read(cx).focus.clone().focus(window, cx)
    });
    ui(cx, window, |window, cx| {
        strike(window, "down", cx);
        strike(window, "f2", cx);
        type_text(window, "名前はまだ無い", cx);
        strike(window, "enter", cx);
    });
    assert_eq!(store(cx, |s| s.task(&id).unwrap().title), "名前はまだ無い");
    assert_eq!(listed(cx), vec!["名前はまだ無い".to_owned()]);

    let saved = cx.update(|cx| view.read(cx).session_state(cx));
    let (window2, back) = open(cx, win(1600., 800.));
    let state = saved.clone();
    let restored = back.clone();
    ui(cx, window2, move |window, cx| {
        restored.update(cx, |v, cx| v.restore_session(&state, window, cx))
    });
    cx.update(|cx| {
        let v = back.read(cx);
        assert_eq!(v.column_width(Column::Due), widened);
        let titles: Vec<_> = v
            .visible
            .iter()
            .map(|&i| v.tasks[i].title.clone())
            .collect();
        assert_eq!(titles, vec!["名前はまだ無い".to_owned()]);
    });
    assert_eq!(saved_zoom(cx).as_deref(), Some("110"));
}

#[gpui_kit::test]
fn a_renamed_assignee_shows_under_the_new_name_in_the_filter_and_the_list(cx: &mut TestAppContext) {
    use malakt_mahoz::state::CustomizeSection;
    start(cx);
    let other = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let me = db.store.create_person("q7xk2mvp", true).unwrap().id;
            let other = db.store.create_person("w3nd8tra", false).unwrap().id;
            let assigned = |title: &str, who: &str| malakt_core::TaskDraft {
                title: title.into(),
                assignee_ids: vec![who.to_owned()],
                ..Default::default()
            };
            db.store
                .create_task(None, &assigned("じめじめした所", &other))
                .unwrap();
            db.store
                .create_task(None, &assigned("書生という人間", &me))
                .unwrap();
            other
        })
    });
    let (window, view) = open(cx, wide());
    click(cx, window, "nav-all");
    click(cx, window, "tab-others");
    let listed = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let v = view.read(cx);
            v.visible
                .iter()
                .map(|&i| v.tasks[i].title.clone())
                .collect::<Vec<_>>()
        })
    };
    click(cx, window, "filters-toggle");
    click(cx, window, "f-assignee");
    pick(cx, window, "w3nd8tra");
    assert_eq!(listed(cx), vec!["じめじめした所".to_owned()]);
    press(cx, window, "escape");

    open_section(cx, window, &view, CustomizeSection::People);
    let row = cx.update(|cx| {
        view.read(cx)
            .people
            .iter()
            .position(|p| p.id == other)
            .unwrap()
    });
    click(cx, window, ("person", row));
    ui(cx, window, |window, cx| {
        type_text(window, "k3pz9vdw", cx);
        strike(window, "enter", cx);
    });
    assert_eq!(
        store(cx, |s| s.people().unwrap())
            .into_iter()
            .find(|p| p.id == other)
            .unwrap()
            .name,
        "k3pz9vdw"
    );
    press(cx, window, "escape");
    click(cx, window, "nav-all");
    click(cx, window, "tab-others");
    assert_eq!(listed(cx), vec!["じめじめした所".to_owned()]);
    click(cx, window, "filters-toggle");
    click(cx, window, "f-assignee");
    pick(cx, window, "k3pz9vdw");
    assert_eq!(listed(cx), vec!["じめじめした所".to_owned()]);
    press(cx, window, "escape");
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).query.assignee,
            malakt_core::view::AssigneeFilter::Person(other.clone())
        )
    });
}

#[gpui_kit::test]
fn home_mine_only_follows_an_unassign_and_a_completion_and_keeps_the_others(
    cx: &mut TestAppContext,
) {
    start(cx);
    let today = malakt_core::view::today();
    let tomorrow = tomorrow();
    let (me, ids) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let me = db.store.create_person("q7xk2mvp", true).unwrap().id;
            let made = |title: &str, due: &str, mine: bool| malakt_core::TaskDraft {
                title: title.into(),
                due: Some(due.into()),
                assignee_ids: if mine { vec![me.clone()] } else { Vec::new() },
                ..Default::default()
            };
            let ids = [
                db.store
                    .create_task(None, &made("じめじめした所", "2000-01-03", true))
                    .unwrap()
                    .id,
                db.store
                    .create_task(None, &made("書生という人間", &today, true))
                    .unwrap()
                    .id,
                db.store
                    .create_task(None, &made("一番獰悪な種族", &tomorrow, true))
                    .unwrap()
                    .id,
                db.store
                    .create_task(None, &made("何でも薄暗い", &today, false))
                    .unwrap()
                    .id,
            ];
            cx.notify();
            (me, ids)
        })
    });
    let [overdue, mine_today, mine_tomorrow, others_today] = ids;
    let (window, view) = open(cx, wide());
    click(cx, window, "nav-home");
    let due = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let v = view.read(cx);
            let mut titles: Vec<String> = v.due.iter().map(|t| t.title.clone()).collect();
            titles.sort();
            titles
        })
    };
    let mut every = vec![
        "じめじめした所".to_owned(),
        "書生という人間".to_owned(),
        "一番獰悪な種族".to_owned(),
        "何でも薄暗い".to_owned(),
    ];
    every.sort();
    assert_eq!(due(cx), every);

    click(cx, window, "due-mine");
    let mut mine = vec![
        "じめじめした所".to_owned(),
        "書生という人間".to_owned(),
        "一番獰悪な種族".to_owned(),
    ];
    mine.sort();
    assert_eq!(due(cx), mine);

    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let mut draft = malakt_core::TaskDraft::from(&db.store.task(&mine_today).unwrap());
            draft.assignee_ids.clear();
            db.store.update_task(&mine_today, &draft).unwrap();
            cx.notify();
        })
    });
    cx.run_until_parked();
    let without_b = vec!["じめじめした所".to_owned(), "一番獰悪な種族".to_owned()];
    assert_eq!(due(cx), without_b);

    click(cx, window, "due-mine");
    assert_eq!(due(cx), every);

    cx.update(|cx| assert!(!view.read(cx).due_mine));
    let index = cx.update(|cx| {
        view.read(cx)
            .due
            .iter()
            .position(|t| t.id == mine_tomorrow)
            .unwrap()
    });
    click(cx, window, ("home-due", index));
    click(cx, window, "to-completed");
    assert_eq!(
        store(cx, |s| s.task(&mine_tomorrow).unwrap().status),
        Status::Completed
    );
    click(cx, window, "nav-home");
    assert_eq!(
        due(cx),
        vec![
            "じめじめした所".to_owned(),
            "何でも薄暗い".to_owned(),
            "書生という人間".to_owned()
        ]
    );
    assert!(store(cx, |s| s
        .task(&overdue)
        .unwrap()
        .assignee_ids
        .contains(&me)));
    assert!(store(cx, |s| s
        .task(&others_today)
        .unwrap()
        .assignee_ids
        .is_empty()));
}

#[gpui_kit::test]
fn a_copy_moved_to_another_workspace_is_edited_apart_and_undo_reverts_both_edits(
    cx: &mut TestAppContext,
) {
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    let (src, dst, original) = write_in(cx, &view, |s| {
        let src = s.create_workspace(None, "族であったそ")?.id;
        let dst = s.create_workspace(None, "見当がつかぬ")?.id;
        let original = s.add_task_in(Some(&src), "何でも薄暗い")?.id;
        Ok((src, dst, original))
    })
    .unwrap();
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(src.clone()), cx)));
    cx.run_until_parked();

    click(cx, window, ("title", 0usize));
    press(cx, window, "secondary-d");
    let copy = all_tasks(cx)
        .into_iter()
        .find(|t| t.id != original)
        .expect("写しができる");
    assert_eq!(copy.title, "何でも薄暗い のコピー");
    assert_eq!(copy.workspace_id.as_deref(), Some(src.as_str()));

    let open_task = |cx: &mut TestAppContext, id: &str| {
        let (id, at) = (id.to_owned(), view.clone());
        ui(cx, window, move |window, cx| {
            at.update(cx, |v, cx| v.open_panel(&id, window, cx))
        });
    };
    open_task(cx, &copy.id);
    click(cx, window, "move-task");
    click(cx, window, ("move-to", 1usize));
    assert_eq!(
        store(cx, |s| s.task(&copy.id).unwrap().workspace_id),
        Some(dst.clone())
    );
    assert_eq!(
        store(cx, |s| s.task(&original).unwrap().workspace_id),
        Some(src.clone())
    );

    open_task(cx, &original);
    click(cx, window, "detail-title");
    ui(cx, window, |window, cx| {
        strike(window, "secondary-a", cx);
        strike(window, "backspace", cx);
        type_text(window, "ここで始め", cx);
        strike(window, "enter", cx);
    });
    open_task(cx, &copy.id);
    click(cx, window, "detail-title");
    ui(cx, window, |window, cx| {
        strike(window, "secondary-a", cx);
        strike(window, "backspace", cx);
        type_text(window, "じめじめした所", cx);
        strike(window, "enter", cx);
    });
    let titles = |cx: &mut TestAppContext| {
        (
            store(cx, |s| s.task(&original).unwrap().title),
            store(cx, |s| s.task(&copy.id).unwrap().title),
        )
    };
    assert_eq!(
        titles(cx),
        ("ここで始め".to_owned(), "じめじめした所".to_owned())
    );

    press(cx, window, "secondary-z");
    assert_eq!(
        titles(cx),
        ("ここで始め".to_owned(), "何でも薄暗い のコピー".to_owned())
    );
    press(cx, window, "secondary-z");
    assert_eq!(
        titles(cx),
        (
            "何でも薄暗い".to_owned(),
            "何でも薄暗い のコピー".to_owned()
        )
    );
    assert_eq!(
        store(cx, |s| s.task(&copy.id).unwrap().workspace_id),
        Some(dst.clone())
    );
    assert_eq!(all_tasks(cx).len(), 2);
}

#[gpui_kit::test]
fn a_task_link_in_a_comment_follows_a_rename_and_drops_out_after_the_task_is_deleted(
    cx: &mut TestAppContext,
) {
    start(cx);
    let (window, view) = open(cx, win(1600., 2400.));
    let (target, source) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let s = &mut db.store;
            let target = s.add_task_in(None, "の掌に載せ").unwrap();
            let source = s.add_task_in(None, "しかもあとで聞くとそれは").unwrap();
            let body = format!("て食うとい {}", malakt_core::tasklink::url(&target.id));
            s.add_comment(&source.id, None, &body).unwrap();
            (target, source)
        })
    });
    cx.update(|cx| view.update(cx, |v, cx| v.reload(cx)));
    click(cx, window, "nav-all");
    let open_source = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            window
                .update(cx, |_, window, cx| {
                    view.update(cx, |v, cx| v.open_panel(&source.id, window, cx))
                })
                .unwrap()
        });
    };
    let linked_titles = |cx: &mut TestAppContext| -> Vec<String> {
        cx.update(|cx| {
            view.read(cx)
                .detail
                .as_ref()
                .unwrap()
                .linked
                .iter()
                .map(|task| task.title.clone())
                .collect()
        })
    };
    open_source(cx);
    assert_eq!(linked_titles(cx), ["の掌に載せ"]);

    let draft = malakt_core::TaskDraft::titled("ニャーニャー泣いていた");
    write_in(cx, &view, |s| s.update_task(&target.id, &draft)).unwrap();
    cx.update(|cx| view.update(cx, |v, cx| v.reload(cx)));
    open_source(cx);
    assert_eq!(linked_titles(cx), ["ニャーニャー泣いていた"]);

    write_in(cx, &view, |s| s.delete_task(&target.id)).unwrap();
    cx.update(|cx| view.update(cx, |v, cx| v.reload(cx)));
    open_source(cx);
    assert!(linked_titles(cx).is_empty());
    cx.update(|cx| assert_eq!(view.read(cx).panel.as_deref(), Some(source.id.as_str())));
    let bodies: Vec<String> = store(cx, |s| s.comments(&source.id).unwrap())
        .into_iter()
        .map(|comment| comment.body)
        .collect();
    assert_eq!(bodies.len(), 1);
    assert!(bodies[0].contains(&malakt_core::tasklink::url(&target.id)));
}

#[gpui_kit::test]
fn a_weekly_task_with_people_and_subtasks_takes_a_new_title_only_in_the_copies_after(
    cx: &mut TestAppContext,
) {
    start(cx);
    let (task, person) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let person = db
                .store
                .people()
                .unwrap()
                .into_iter()
                .find(|p| p.is_self)
                .unwrap();
            let draft = malakt_core::TaskDraft {
                title: "ニャーニャー泣いていた".into(),
                due: Some("2099-11-30 10:00".into()),
                priority: 2,
                assignee_ids: vec![person.id.clone()],
                ..Default::default()
            };
            (db.store.create_task(None, &draft).unwrap(), person)
        })
    });
    let (window, view) = open(cx, wide());
    click(cx, window, "nav-all");
    click(cx, window, ("title", 0usize));
    click(cx, window, "task-repeat");
    pick(cx, window, "毎週 月");
    write_in(cx, &view, |s| {
        let draft = malakt_core::TaskDraft {
            title: "吾輩はここで始めて人間".into(),
            parent_id: Some(task.id.clone()),
            ..Default::default()
        };
        s.create_task(None, &draft)
    })
    .unwrap();
    click(cx, window, "to-completed");
    let sweep = |cx: &mut TestAppContext, at: &str| {
        cx.update(|cx| {
            db::shared(cx).update(cx, |db, cx| {
                assert!(db.sweep_repeats(at));
                cx.notify();
            })
        });
        cx.run_until_parked();
    };
    sweep(cx, "2099-12-07 09:00");
    let copy_of = |cx: &mut TestAppContext, ids: &[&str]| {
        all_tasks(cx)
            .into_iter()
            .find(|t| t.parent_id.is_none() && !ids.contains(&t.id.as_str()))
            .expect("何でも薄暗いじめじめした所")
    };
    let first = copy_of(cx, &[task.id.as_str()]);
    assert_eq!(first.title, "ニャーニャー泣いていた");
    assert_eq!(first.due.as_deref(), Some("2099-12-07 10:00"));
    assert_eq!(first.priority, 2);
    assert_eq!(first.assignee_ids, vec![person.id.clone()]);
    assert_eq!(store(cx, |s| s.subtasks(&first.id).unwrap()).len(), 1);

    click(cx, window, "nav-all");
    click(cx, window, ("title", 0usize));
    click(cx, window, "detail-title");
    ui(cx, window, |window, cx| {
        assert_eq!(
            window.find("title-input").value(),
            Some("ニャーニャー泣いていた")
        );
        type_text(window, "事だけは", cx);
        strike(window, "enter", cx);
    });
    assert_eq!(
        store(cx, |s| s.task(&first.id).unwrap().title),
        "ニャーニャー泣いていた事だけは"
    );
    assert_eq!(
        store(cx, |s| s.task(&task.id).unwrap().title),
        "ニャーニャー泣いていた"
    );

    click(cx, window, "to-completed");
    sweep(cx, "2099-12-14 09:00");
    let second = copy_of(cx, &[task.id.as_str(), first.id.as_str()]);
    assert_eq!(second.title, "ニャーニャー泣いていた事だけは");
    assert_eq!(second.due.as_deref(), Some("2099-12-14 10:00"));
    assert_eq!(second.priority, 2);
    assert_eq!(second.assignee_ids, vec![person.id]);
    assert_eq!(store(cx, |s| s.subtasks(&second.id).unwrap()).len(), 1);
    assert_eq!(
        store(cx, |s| s.task(&task.id).unwrap().title),
        "ニャーニャー泣いていた"
    );
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!((v.counts.open, v.counts.closed), (4, 2));
    });
}

#[gpui_kit::test]
fn a_filtered_bulk_due_and_move_then_a_rename_and_three_undos_go_back_one_by_one(
    cx: &mut TestAppContext,
) {
    start(cx);
    let (window, view) = open(cx, wide());
    let (src, dst, low, high) = write_in(cx, &view, |s| {
        let src = s.create_workspace(None, "q7xk2mvp")?.id;
        let dst = s.create_workspace(None, "w3hd8rtz")?.id;
        let mut low = Vec::new();
        for title in ["じめじめした所", "書生という人間", "一番獰悪な種族"] {
            let draft = malakt_core::TaskDraft {
                title: title.into(),
                priority: 9,
                ..Default::default()
            };
            low.push(s.create_task(Some(&src), &draft)?.id);
        }
        let draft = malakt_core::TaskDraft {
            title: "何でも薄暗い".into(),
            priority: 1,
            ..Default::default()
        };
        let high = s.create_task(Some(&src), &draft)?.id;
        Ok((src, dst, low, high))
    })
    .unwrap();

    let to = src.clone();
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(to), cx)));
    cx.run_until_parked();
    let visible = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).visible.len());
    let snapshot = |cx: &mut TestAppContext| {
        [&low[0], &low[1], &high].map(|id| {
            let task = store(cx, |s| s.task(id).unwrap());
            (task.title, task.workspace_id, task.due)
        })
    };

    click(cx, window, "filters-toggle");
    click(cx, window, "f-priority");
    pick(cx, window, "低");
    assert_eq!(visible(cx), 3);
    click(cx, window, "select-all");
    assert_eq!(cx.update(|cx| view.read(cx).selected.len()), 3);

    click(cx, window, "bulk-due");
    click(cx, window, "pick-date-input");
    input(cx, window, "2099/2/3 17時");
    click(cx, window, "bulk-due-submit");
    let due = Some("2099-02-03 17:00".to_owned());
    assert_eq!(
        snapshot(cx),
        [
            ("じめじめした所".to_owned(), Some(src.clone()), due.clone()),
            ("書生という人間".to_owned(), Some(src.clone()), due.clone()),
            ("何でも薄暗い".to_owned(), Some(src.clone()), None),
        ]
    );
    assert_eq!(visible(cx), 3);

    click(cx, window, "bulk-move");
    click(cx, window, ("move-to", 1usize));
    assert_eq!(
        snapshot(cx),
        [
            ("じめじめした所".to_owned(), Some(dst.clone()), due.clone()),
            ("書生という人間".to_owned(), Some(dst.clone()), due.clone()),
            ("何でも薄暗い".to_owned(), Some(src.clone()), None),
        ]
    );

    let to = dst.clone();
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(to), cx)));
    cx.run_until_parked();
    let at = low[0].clone();
    ui(cx, window, move |window, cx| {
        view.update(cx, |v, cx| v.open_panel(&at, window, cx))
    });
    click(cx, window, "detail-title");
    ui(cx, window, |window, cx| {
        strike(window, "secondary-a", cx);
        strike(window, "backspace", cx);
        type_text(window, "ここで始め", cx);
        strike(window, "enter", cx);
    });
    assert_eq!(
        snapshot(cx),
        [
            ("ここで始め".to_owned(), Some(dst.clone()), due.clone()),
            ("書生という人間".to_owned(), Some(dst.clone()), due.clone()),
            ("何でも薄暗い".to_owned(), Some(src.clone()), None),
        ]
    );

    press(cx, window, "secondary-z");
    assert_eq!(
        snapshot(cx)[0].0,
        "じめじめした所",
        "only the renamed title goes back"
    );
    assert_eq!(snapshot(cx)[0].1, Some(dst.clone()));

    press(cx, window, "secondary-z");
    assert_eq!(
        snapshot(cx),
        [
            ("じめじめした所".to_owned(), Some(src.clone()), due.clone()),
            ("書生という人間".to_owned(), Some(src.clone()), due.clone()),
            ("何でも薄暗い".to_owned(), Some(src.clone()), None),
        ]
    );

    press(cx, window, "secondary-z");
    assert_eq!(
        snapshot(cx),
        [
            ("じめじめした所".to_owned(), Some(src.clone()), None),
            ("書生という人間".to_owned(), Some(src.clone()), None),
            ("何でも薄暗い".to_owned(), Some(src.clone()), None),
        ]
    );
}

#[gpui_kit::test]
fn a_parent_and_child_keep_their_own_default_priority_for_quick_adds(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    let (parent, child) = write_in(cx, &view, |s| {
        let parent = s.create_workspace(None, "吾輩は猫である")?.id;
        let child = s.create_workspace(Some(&parent), "名前はまだ無い")?.id;
        Ok((parent, child))
    })
    .unwrap();
    let go = |cx: &mut TestAppContext, id: &str| {
        let to = id.to_owned();
        cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(to), cx)));
        cx.run_until_parked();
    };
    let priority_of = |cx: &mut TestAppContext, id: &str| {
        store(cx, |s| s.task_defaults(id).unwrap().priority).unwrap()
    };
    let priorities = |cx: &mut TestAppContext, id: &str| {
        store(cx, |s| {
            s.tasks(id, &TaskFilter::default())
                .unwrap()
                .iter()
                .map(|t| (t.title.clone(), t.priority))
                .collect::<std::collections::BTreeMap<_, _>>()
        })
    };
    let set_default = |cx: &mut TestAppContext, row: usize| {
        click(cx, window, "ws-settings");
        click(cx, window, ("def-prio", row));
        click(cx, window, "ws-settings-save");
    };

    go(cx, &parent);
    set_default(cx, 1);
    let parent_first = priority_of(cx, &parent);
    go(cx, &child);
    set_default(cx, 3);
    let child_default = priority_of(cx, &child);
    assert_ne!(parent_first, child_default);
    assert_eq!(priority_of(cx, &parent), parent_first);

    click_input_press(cx, window, "quick-add", "じめじめした所", "enter");
    assert_eq!(
        priorities(cx, &child),
        std::collections::BTreeMap::from([("じめじめした所".to_owned(), child_default)])
    );
    go(cx, &parent);
    click_input_press(cx, window, "quick-add", "書生という人間", "enter");
    assert_eq!(
        priorities(cx, &parent),
        std::collections::BTreeMap::from([("書生という人間".to_owned(), parent_first)])
    );

    set_default(cx, 2);
    let parent_second = priority_of(cx, &parent);
    assert_ne!(parent_second, parent_first);
    click_input_press(cx, window, "quick-add", "一番獰悪な種族", "enter");
    go(cx, &child);
    click_input_press(cx, window, "quick-add", "ニャーニャー泣いて", "enter");
    assert_eq!(
        priorities(cx, &parent),
        std::collections::BTreeMap::from([
            ("一番獰悪な種族".to_owned(), parent_second),
            ("書生という人間".to_owned(), parent_first),
        ])
    );
    assert_eq!(
        priorities(cx, &child),
        std::collections::BTreeMap::from([
            ("じめじめした所".to_owned(), child_default),
            ("ニャーニャー泣いて".to_owned(), child_default),
        ])
    );
}

#[gpui_kit::test]
fn finished_tasks_in_two_child_workspaces_split_in_the_stats_and_reopening_one_drops_it_everywhere(
    cx: &mut TestAppContext,
) {
    start(cx);
    let (window, view) = open(cx, win(1280., 1400.));
    let (top, first_task, second_task) = write_in(cx, &view, |s| {
        let top = s.create_workspace(None, "z4mq8tpa")?.id;
        let first = s.create_workspace(Some(&top), "h2vk9rcx")?.id;
        let second = s.create_workspace(Some(&top), "p7nw3yeb")?.id;
        let first_task = s
            .create_task(
                Some(&first),
                &malakt_core::TaskDraft::titled("のは時々我々"),
            )?
            .id;
        let second_task = s
            .create_task(Some(&second), &malakt_core::TaskDraft::titled("食うという"))?
            .id;
        Ok((top, first_task, second_task))
    })
    .unwrap();
    let set = |cx: &mut TestAppContext, id: &str, status: Status| {
        let id = id.to_owned();
        cx.update(|cx| view.update(cx, |v, cx| v.set_status(&id, status, cx)));
        cx.run_until_parked();
    };
    let stats = |cx: &mut TestAppContext| {
        let to = top.clone();
        cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(to), cx)));
        cx.run_until_parked();
        click(cx, window, "open-stats");
        let report = cx.update(|cx| view.read(cx).stats_view.as_ref().unwrap().report.clone());
        cx.update(|cx| view.update(cx, |v, cx| v.dismiss(cx)));
        report
    };
    let done_in = |report: &malakt_core::timing::Report, name: &str| {
        report
            .groups
            .iter()
            .find(|(group, _)| group == name)
            .map(|(_, stats)| stats.done)
            .unwrap()
    };

    set(cx, &first_task, Status::Completed);
    set(cx, &second_task, Status::Completed);
    let report = stats(cx);
    assert_eq!(done_in(&report, "h2vk9rcx"), 1);
    assert_eq!(done_in(&report, "p7nw3yeb"), 1);
    assert_eq!(report.total.done, 2);

    set(cx, &first_task, Status::NeedsAction);
    let report = stats(cx);
    assert_eq!(done_in(&report, "h2vk9rcx"), 0);
    assert_eq!(done_in(&report, "p7nw3yeb"), 1);
    assert_eq!(report.total.done, 1);

    let all = |cx: &mut TestAppContext| {
        click(cx, window, "nav-all");
        click(cx, window, "open-stats");
        let report = cx.update(|cx| view.read(cx).stats_view.as_ref().unwrap().report.clone());
        cx.update(|cx| view.update(cx, |v, cx| v.dismiss(cx)));
        report
    };
    assert_eq!(all(cx).total.done, 1);
}

#[gpui_kit::test]
fn a_ticket_redeemed_by_command_then_the_own_share_done_in_the_pane_completes_the_task(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    cx.update(|cx| malakt_mahoz::init(Store::open(&path).unwrap(), cx));
    let (window, view) = open(cx, wide());
    let (me, other, id) = write_in(cx, &view, |s| {
        let me = s.create_person("q7xk2mvp", true)?.id;
        let other = s.create_person("zcqb7stw", false)?.id;
        let draft = malakt_core::TaskDraft {
            title: "一番獰悪な種族".into(),
            assignee_ids: vec![me.clone(), other.clone()],
            ..Default::default()
        };
        let id = s.create_task(None, &draft)?.id;
        Ok((me, other, id))
    })
    .unwrap();
    click(cx, window, "nav-all");
    click(cx, window, ("title", 0usize));
    click(cx, window, "ticket-open");
    click(cx, window, ("ticket-who", 1usize));
    click(cx, window, "ticket-issue");
    let secret = cx.update(|cx| {
        view.read(cx)
            .issued_ticket
            .as_ref()
            .expect("issued")
            .secret
            .clone()
    });
    click(cx, window, "dialog-close");
    cx.update(|cx| assert!(view.read(cx).issued_ticket.is_none()));

    let args: Vec<String> = ["redeem", &secret, "--message", "じめじめした所"]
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
    let mine = task.assignee_ids.iter().position(|p| *p == me).unwrap();
    assert!(task.assignee_ids.contains(&other));
    click(cx, window, ("p-done", mine));
    let task = store(cx, |s| s.task(&id).unwrap());
    assert_eq!(
        (task.status, task.done_count()),
        (Status::Completed, (2, 2))
    );
    assert!(task.is_done_by(&me));

    let comments = store(cx, |s| s.comments(&id).unwrap());
    assert_eq!(comments.len(), 1);
    assert_eq!(comments[0].body, "じめじめした所");
    cx.update(|cx| {
        let v = view.read(cx);
        let detail = v.detail.as_ref().unwrap();
        let lines: Vec<String> = v
            .timeline_events(detail, cx)
            .iter()
            .map(|e| format!("{}|{}", v.actor_name(&e.actor).unwrap_or_default(), e.text))
            .collect();
        assert!(
            lines.iter().any(|l| l.starts_with("zcqb7stw|")),
            "{lines:?}"
        );
        assert!(
            lines.last().is_some_and(|l| l.starts_with("q7xk2mvp|")),
            "{lines:?}"
        );
    });
}

#[gpui_kit::test]
fn the_screen_turns_english_and_back_while_a_typed_title_stays(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    start(cx);
    let (window, view) = open(cx, wide());
    let hint = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let input = &view.read(cx).inputs.customize_search;
            input.read(cx).presentation().placeholder().to_string()
        })
    };
    let set_language = |cx: &mut TestAppContext, chip: usize| {
        ui(cx, window, |window, cx| {
            view.update(cx, |v, cx| v.open_appearance(window, cx))
        });
        ui(cx, window, |window, cx| {
            view.update(cx, |v, cx| {
                v.show_appearance_section(
                    malakt_mahoz::state::CustomizeSection::Language,
                    window,
                    cx,
                )
            })
        });
        click(cx, window, ("language", chip));
        cx.update(|cx| view.update(cx, |v, cx| v.dismiss(cx)));
    };

    set_language(cx, 2);
    assert_eq!(
        store(cx, |s| s.setting("language").unwrap()).as_deref(),
        Some("en")
    );
    click(cx, window, "nav-all");
    quick_add(cx, window, "吾輩は猫である");
    assert_eq!(all_tasks(cx)[0].title, "吾輩は猫である");
    cx.run_until_parked();
    ui(cx, window, |_, _| {});
    click(cx, window, ("title", 0usize));
    ui(cx, window, |window, _| {
        assert!(!window.find_all_by_label("Mark as done").is_empty());
        assert!(window.find_all_by_label("完了にする").is_empty());
    });
    click(cx, window, "to-completed");
    let task = all_tasks(cx).remove(0);
    assert_eq!(
        (task.title.as_str(), task.status),
        ("吾輩は猫である", Status::Completed)
    );

    click(cx, window, "open-notices");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Notices));
    cx.update(|cx| view.update(cx, |v, cx| v.dismiss(cx)));

    set_language(cx, 1);
    assert_eq!(
        store(cx, |s| s.setting("language").unwrap()).as_deref(),
        Some("ja")
    );
    assert_eq!(hint(cx), "設定を検索");
    assert_eq!(all_tasks(cx)[0].title, "吾輩は猫である");
    click(cx, window, "tab-closed");
    ui(cx, window, |window, _| {
        assert!(window.try_find(("title", 0usize)).is_some());
        assert!(window.find_all_by_label("完了にする").is_empty());
    });
}

#[gpui_kit::test]
fn a_quick_add_draft_typed_in_all_stays_when_another_workspace_opens_and_enter_adds_it_there(
    cx: &mut TestAppContext,
) {
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    click(cx, window, "add-workspace");
    ui(cx, window, |window, cx| {
        type_text(window, "r6tn2wqd", cx);
        strike(window, "enter", cx);
    });
    click(cx, window, "add-workspace");
    ui(cx, window, |window, cx| {
        type_text(window, "g4xp9nzc", cx);
        strike(window, "enter", cx);
    });
    let names = store(cx, |s| s.workspaces().unwrap());
    let first = names
        .iter()
        .find(|w| w.name == "r6tn2wqd")
        .unwrap()
        .id
        .clone();
    ui(cx, window, |window, cx| {
        tap(window, "toggle-sidebar", cx);
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(400));
    click(cx, window, "rail-all");
    click(cx, window, "quick-add");
    input(cx, window, "h4vz9kbc");
    click(cx, window, ("rail-ws", 0usize));
    ui(cx, window, |window, _| {
        assert_eq!(window.find("quick-add").value(), Some("h4vz9kbc"));
    });
    cx.update(|cx| assert_eq!(view.read(cx).nav, Nav::Workspace(first.clone())));
    assert!(all_tasks(cx).is_empty());
    click(cx, window, "quick-add");
    press(cx, window, "enter");
    let tasks = all_tasks(cx);
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].title, "h4vz9kbc");
    assert_eq!(tasks[0].workspace_id, Some(first.clone()));
    cx.update(|cx| assert_eq!(view.read(cx).visible.len(), 1));
    click(cx, window, "rail-all");
    ui(cx, window, |window, _| {
        assert_eq!(window.find("quick-add").value(), Some(""));
    });
    cx.update(|cx| assert_eq!(view.read(cx).visible.len(), 1));
}

#[gpui_kit::test]
fn a_closed_tab_picked_in_a_workspace_stays_when_all_and_the_workspace_are_opened_again(
    cx: &mut TestAppContext,
) {
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    click(cx, window, "add-workspace");
    ui(cx, window, |window, cx| {
        type_text(window, "r6tn2wqd", cx);
        strike(window, "enter", cx);
    });
    let ws = store(cx, |s| s.workspaces().unwrap()).remove(0).id;
    write_store(cx, |s| {
        s.add_task_in(Some(&ws), "g4xp9nzc")?;
        let done = s.add_task_in(Some(&ws), "h4vz9kbc")?.id;
        s.set_status_as(&done, Status::Completed, None)?;
        Ok(())
    });
    ui(cx, window, |window, cx| tap(window, "toggle-sidebar", cx));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(400));
    click(cx, window, ("rail-ws", 0usize));
    click(cx, window, "tab-closed");
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.query.tab, Tab::Closed);
        assert_eq!(v.visible.len(), 1);
    });
    click(cx, window, "rail-all");
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.nav, Nav::All);
        assert_eq!(v.query.tab, Tab::Closed);
        assert_eq!(v.visible.len(), 1);
    });
    click(cx, window, ("rail-ws", 0usize));
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.nav, Nav::Workspace(ws.clone()));
        assert_eq!(v.query.tab, Tab::Closed);
        assert_eq!(v.visible.len(), 1);
    });
}

#[gpui_kit::test]
fn rows_selected_then_hidden_by_a_search_are_left_out_of_a_bulk_priority_change(
    cx: &mut TestAppContext,
) {
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    let (a, b) = write_store(cx, |s| {
        Ok((
            s.add_task_in(None, "r6tn2wqd")?.id,
            s.add_task_in(None, "g4xp9nzc")?.id,
        ))
    });
    click(cx, window, "nav-all");
    click(cx, window, ("select", 0usize));
    click(cx, window, ("select", 1usize));
    cx.update(|cx| assert_eq!(view.read(cx).selected.len(), 2));
    click(cx, window, "task-search");
    input(cx, window, "r6tn2wqd");
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.visible.len(), 1);
        assert_eq!(v.selected.len(), 1);
    });
    click(cx, window, ("bulk-prio", 1usize));
    assert_eq!(store(cx, |s| s.task(&a).unwrap()).priority, 1);
    assert_eq!(store(cx, |s| s.task(&b).unwrap()).priority, 0);
    click(cx, window, "task-search-clear");
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.visible.len(), 2);
        assert_eq!(v.selected.len(), 1);
    });
    assert_eq!(store(cx, |s| s.task(&b).unwrap()).priority, 0);
}

#[gpui_kit::test]
fn the_cursor_stays_on_its_task_when_a_row_above_is_deleted_outside(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    let [first, second, third] = write_in(cx, &view, |s| {
        let mut ids = Vec::new();
        for title in ["q7xk2mvp", "w3hd8rtz", "g4xp9nzc"] {
            let draft = malakt_core::TaskDraft {
                title: title.into(),
                ..Default::default()
            };
            ids.push(s.create_task(None, &draft)?.id);
        }
        Ok([ids[0].clone(), ids[1].clone(), ids[2].clone()])
    })
    .unwrap();
    click(cx, window, "nav-all");
    press(cx, window, "down");
    press(cx, window, "down");
    let cursor = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).cursor.clone());
    assert_eq!(cursor(cx), Some(second.clone()));

    write_store(cx, |s| s.delete_task(&first));
    cx.update(|cx| db::shared(cx).update(cx, |_, cx| cx.notify()));
    ui(cx, window, |_, _| {});
    cx.update(|cx| {
        let view = view.read(cx);
        let titles: Vec<&str> = view
            .visible
            .iter()
            .map(|&i| view.tasks[i].title.as_str())
            .collect();
        assert_eq!(titles, ["w3hd8rtz", "g4xp9nzc"]);
    });
    assert_eq!(cursor(cx), Some(second.clone()));

    press(cx, window, "space");
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.selected, [second.clone()].into_iter().collect());
    });
    press(cx, window, "down");
    assert_eq!(cursor(cx), Some(third.clone()));
    press(cx, window, "enter");
    cx.update(|cx| assert_eq!(view.read(cx).panel, Some(third.clone())));
    press(cx, window, "escape");
    cx.update(|cx| assert_eq!(view.read(cx).panel, None));

    let statuses: Vec<(String, Status)> = all_tasks(cx)
        .into_iter()
        .map(|t| (t.title, t.status))
        .collect();
    assert_eq!(
        statuses,
        [
            ("w3hd8rtz".to_owned(), Status::NeedsAction),
            ("g4xp9nzc".to_owned(), Status::NeedsAction)
        ]
    );
}

#[gpui_kit::test]
fn a_routine_swept_while_its_detail_is_open_moves_on_once_after_a_rename(cx: &mut TestAppContext) {
    start(cx);
    let task = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let draft = malakt_core::TaskDraft {
                title: "ニャーニャー泣いていた".into(),
                due: Some("2099-11-30 10:00".into()),
                ..Default::default()
            };
            db.store.create_task(None, &draft).unwrap()
        })
    });
    let (window, view) = open(cx, wide());
    click(cx, window, "nav-all");
    click(cx, window, ("title", 0usize));
    click(cx, window, "task-repeat");
    pick(cx, window, "毎週 月");
    let holders = |cx: &mut TestAppContext| store(cx, |s| s.repeating_task_ids().unwrap());
    let repeat_of = |cx: &mut TestAppContext, id: &str| store(cx, |s| s.repeat(id).unwrap());
    assert_eq!(
        repeat_of(cx, &task.id).map(|r| r.next_at),
        Some("2099-12-07 00:00".to_owned())
    );
    let sweep = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            db::shared(cx).update(cx, |db, cx| {
                let made = db.sweep_repeats("2099-12-07 09:00");
                cx.notify();
                made
            })
        })
    };
    assert!(sweep(cx));
    cx.run_until_parked();
    assert!(repeat_of(cx, &task.id).is_none());
    assert_eq!(holders(cx).len(), 1);
    assert_eq!(all_tasks(cx).len(), 2);

    click(cx, window, "detail-title");
    ui(cx, window, |window, cx| {
        type_text(window, "事だけは", cx);
        strike(window, "enter", cx);
    });
    assert_eq!(
        store(cx, |s| s.task(&task.id).unwrap().title),
        "ニャーニャー泣いていた事だけは"
    );
    let holder = holders(cx).into_iter().next().unwrap();
    assert_eq!(
        repeat_of(cx, &holder).map(|r| r.next_at),
        Some("2099-12-14 00:00".to_owned())
    );
    assert!(!sweep(cx));
    assert_eq!(all_tasks(cx).len(), 2);
    cx.update(|cx| assert_eq!(view.read(cx).error, None));
}

#[gpui_kit::test]
fn a_title_typed_then_another_task_clicked_is_saved_to_its_own_task(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    quick_add(cx, window, "k3v8x1");
    quick_add(cx, window, "n9zt4q");
    let row = |cx: &mut TestAppContext, title: &str| {
        all_tasks(cx)
            .iter()
            .position(|task| task.title == title)
            .unwrap()
    };
    let (first, second) = (row(cx, "k3v8x1"), row(cx, "n9zt4q"));
    click(cx, window, ("title", first));

    click(cx, window, "detail-title");
    ui(cx, window, |window, cx| {
        strike(window, "end", cx);
        type_text(window, "猫である", cx);
    });
    click(cx, window, ("title", second));

    let titles = |cx: &mut TestAppContext| {
        let tasks = all_tasks(cx);
        ["k3v8x1", "n9zt4q"].map(|title| {
            tasks
                .iter()
                .find(|task| task.title.starts_with(title))
                .map(|task| task.title.clone())
                .unwrap()
        })
    };
    assert_eq!(titles(cx), ["k3v8x1猫である", "n9zt4q"]);
    assert_eq!(all_tasks(cx).len(), 2);
    cx.update(|cx| assert_eq!(view.read(cx).editing, None));
}

#[gpui_kit::test]
fn lines_pasted_into_a_workspace_come_back_in_their_order_on_redo_and_take_a_bulk_change(
    cx: &mut TestAppContext,
) {
    start(cx);
    let ws = write_store(cx, |s| s.create_workspace(None, "d3hx7k").map(|w| w.id));
    let (window, view) = open(cx, wide());
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(ws), cx)));
    ui(cx, window, |window, cx| {
        view.read(cx).focus.clone().focus(window, cx)
    });
    let shown = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let v = view.read(cx);
            v.visible
                .iter()
                .map(|&ix| (v.tasks[ix].title.clone(), v.tasks[ix].status))
                .collect::<Vec<_>>()
        })
    };
    let rows = |status: Status| {
        ["x8wm2c", "b5kt6r", "p9fn4z"]
            .map(|title| (title.to_owned(), status))
            .to_vec()
    };
    cx.update(|cx| {
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
            "x8wm2c\nb5kt6r\np9fn4z\n".into(),
        ))
    });
    press(cx, window, "secondary-v");
    assert_eq!(shown(cx), rows(Status::NeedsAction));
    press(cx, window, "secondary-z");
    assert_eq!(shown(cx), []);
    press(cx, window, "secondary-shift-z");
    assert_eq!(shown(cx), rows(Status::NeedsAction));

    click(cx, window, "select-all");
    click(cx, window, ("bulk-status", 1usize));
    assert_eq!(shown(cx), rows(Status::InProcess));
    ui(cx, window, |window, cx| {
        view.read(cx).focus.clone().focus(window, cx)
    });
    press(cx, window, "secondary-z");
    assert_eq!(shown(cx), rows(Status::NeedsAction));
    press(cx, window, "secondary-z");
    assert_eq!(shown(cx), []);
}

#[gpui_kit::test]
fn shift_range_gets_a_bulk_person_and_label_and_each_undo_reverts_one(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    let person = write_in(cx, &view, |s| {
        for title in ["q7xk2m", "w4nz8r", "e2tp6y", "r9hd3v"] {
            s.add_task_in(None, title)?;
        }
        Ok(s.create_person("m5ps1kcw", false)?.id)
    })
    .unwrap();
    click(cx, window, "nav-all");
    let shown: Vec<String> = cx.update(|cx| {
        let v = view.read(cx);
        v.visible.iter().map(|&i| v.tasks[i].id.clone()).collect()
    });
    let select_three = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            view.update(cx, |v, cx| {
                v.click_select(&shown[0], false, cx);
                v.click_select(&shown[2], true, cx);
            })
        });
        cx.run_until_parked();
    };
    select_three(cx);
    cx.update(|cx| assert_eq!(view.read(cx).selected_ids(), shown[..3]));

    click(cx, window, "bulk-assignees");
    ui(cx, window, |window, cx| {
        tap(window, ("bulk-person", 1usize), cx)
    });
    click(cx, window, "bulk-assignees-submit");
    let assignees =
        |cx: &mut TestAppContext, id: &str| store(cx, |s| s.task(id).unwrap().assignee_ids);
    assert_eq!(assignees(cx, &shown[0]), std::slice::from_ref(&person));
    assert_eq!(assignees(cx, &shown[2]), std::slice::from_ref(&person));
    assert!(assignees(cx, &shown[3]).is_empty());
    press(cx, window, "secondary-z");
    assert!(assignees(cx, &shown[0]).is_empty());
    assert!(assignees(cx, &shown[2]).is_empty());

    select_three(cx);
    click(cx, window, "bulk-categories");
    cx.update_window(window, |_, window, cx| {
        let input = view.read(cx).inputs.bulk_categories.clone();
        input.update(cx, |s, cx| s.set_value("k3v8x1".to_owned(), window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    click(cx, window, "bulk-categories-submit");
    let categories =
        |cx: &mut TestAppContext, id: &str| store(cx, |s| s.task(id).unwrap().categories);
    assert_eq!(categories(cx, &shown[0]), ["k3v8x1"]);
    assert_eq!(categories(cx, &shown[2]), ["k3v8x1"]);
    assert!(categories(cx, &shown[3]).is_empty());
    press(cx, window, "secondary-z");
    assert!(categories(cx, &shown[0]).is_empty());
    assert!(categories(cx, &shown[2]).is_empty());
}

#[gpui_kit::test]
fn the_order_follows_a_due_picked_in_the_table_and_its_undo_and_redo(cx: &mut TestAppContext) {
    use malakt_core::view::{add_days, today};
    start(cx);
    let (window, view) = open(cx, wide());
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let dated = |title: &str, due: &str| malakt_core::TaskDraft {
                title: title.into(),
                due: Some(due.into()),
                ..Default::default()
            };
            db.store
                .create_task(None, &dated("書生という人間", "2099-01-20"))
                .unwrap();
            db.store
                .create_task(None, &dated("じめじめした所", "2099-01-10"))
                .unwrap();
            db.store
                .create_task(None, &malakt_core::TaskDraft::titled("一番獰悪な種族"))
                .unwrap();
        })
    });
    click(cx, window, "nav-all");
    let titles = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let v = view.read(cx);
            v.visible
                .iter()
                .map(|&i| v.tasks[i].title.clone())
                .collect::<Vec<_>>()
        })
    };
    let before = ["じめじめした所", "書生という人間", "一番獰悪な種族"];
    let after = ["一番獰悪な種族", "じめじめした所", "書生という人間"];
    assert_eq!(titles(cx), before);

    click(cx, window, ("due", 2usize));
    click(cx, window, ("date-chip", 1usize));
    assert_eq!(titles(cx), after);
    let tomorrow = add_days(&today(), 1);
    let due_of = |cx: &mut TestAppContext| {
        all_tasks(cx)
            .into_iter()
            .find(|t| t.title == "一番獰悪な種族")
            .unwrap()
            .due
    };
    assert_eq!(due_of(cx), Some(tomorrow));

    ui(cx, window, |window, cx| {
        view.read(cx).focus.clone().focus(window, cx)
    });
    press(cx, window, "secondary-z");
    assert_eq!(titles(cx), before);
    assert_eq!(due_of(cx), None);

    press(cx, window, "secondary-shift-z");
    assert_eq!(titles(cx), after);
    assert_eq!(due_of(cx), Some(add_days(&today(), 1)));
}

#[gpui_kit::test]
fn a_routine_name_typed_before_another_is_opened_stays_with_the_first(cx: &mut TestAppContext) {
    start(cx);
    let mut elsewhere = cx.clone();
    let ws = workspaces_with_people(cx).ws;
    let (first, second) = write_store(cx, |s| {
        let now = malakt_core::view::now();
        let a = s.create_routine(Some(&ws), None, "r6tn2wqd", None, &now)?;
        let b = s.create_routine(Some(&ws), None, "h4vz9kbc", None, &now)?;
        Ok((a.id, b.id))
    });
    let here = task_place_sized(cx, TaskSpot::Main, win(1280., 2400.));
    let cx = &mut here.cx(cx);
    open_settings_here(cx, &here, &ws);
    click_task_here(cx, &here, "ws-routines");
    click_task_here(cx, &here, ("routine-fold", 0usize));
    type_here(cx, &here, "routine-name", "書生");
    click_task_here(cx, &here, ("routine-fold", 1usize));

    let name_of = |elsewhere: &mut TestAppContext, id: &str| {
        store(elsewhere, |s| s.routine(id).unwrap().name)
    };
    assert_eq!(name_of(&mut elsewhere, &first), "書生");
    assert_eq!(name_of(&mut elsewhere, &second), "h4vz9kbc");

    click_task_here(cx, &here, ("routine-fold", 0usize));
    click_task_here(cx, &here, ("routine-fold", 0usize));
    assert_eq!(name_of(&mut elsewhere, &first), "書生");
    assert_eq!(name_of(&mut elsewhere, &second), "h4vz9kbc");
}

#[gpui_kit::test]
fn a_task_moved_with_its_detail_open_leaves_the_list_and_undo_brings_it_back(
    cx: &mut TestAppContext,
) {
    start(cx);
    let (window, view) = open(cx, wide());
    let (src, dst, id) = write_in(cx, &view, |s| {
        let src = s.create_workspace(None, "q7xk2mvp")?.id;
        let dst = s.create_workspace(None, "w3hd8rtz")?.id;
        let id = s.add_task_in(Some(&src), "何でも薄暗い")?.id;
        Ok((src, dst, id))
    })
    .unwrap();
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(src.clone()), cx)));
    cx.run_until_parked();
    let visible = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).visible.len());
    assert_eq!(visible(cx), 1);

    click(cx, window, ("title", 0usize));
    assert_eq!(
        cx.update(|cx| view.read(cx).panel.clone()),
        Some(id.clone())
    );
    click(cx, window, "move-task");
    click(cx, window, ("move-to", 1usize));
    assert_eq!(
        store(cx, |s| s.task(&id).unwrap().workspace_id),
        Some(dst.clone())
    );
    assert_eq!(visible(cx), 0);

    ui(cx, window, |window, cx| {
        view.read(cx).focus.clone().focus(window, cx)
    });
    press(cx, window, "secondary-z");
    assert_eq!(
        store(cx, |s| s.task(&id).unwrap().workspace_id),
        Some(src.clone())
    );
    assert_eq!(visible(cx), 1);
}

fn typed_here(cx: &mut TestAppContext, here: &TaskHere) -> (String, String) {
    cx.update(|cx| {
        let inputs = &here.view.read(cx).inputs;
        (
            inputs.comment.read(cx).value().to_string(),
            inputs.subtask.read(cx).value().to_string(),
        )
    })
}

fn open_here(cx: &mut TestAppContext, here: &TaskHere, id: &str) {
    let view = here.view.clone();
    ui(cx, here.window, move |window, cx| {
        view.update(cx, |v, cx| v.open_panel(id, window, cx))
    });
}

fn two_tasks_here(cx: &mut TestAppContext, here: &TaskHere) -> [String; 2] {
    click_task_here(cx, here, "quick-add");
    for title in ["じめじめした所", "書生という人間"] {
        ui(cx, here.window, |window, cx| {
            type_text(window, title, cx);
            strike(window, "enter", cx);
        });
    }
    let tasks = all_tasks(cx);
    ["じめじめした所", "書生という人間"]
        .map(|title| tasks.iter().find(|t| t.title == title).unwrap().id.clone())
}

fn typed_comment_and_subtask_stay_on_their_task_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let here = task_place(cx, spot);
    let cx = &mut here.cx(cx);
    let [first, second] = two_tasks_here(cx, &here);
    let empty = (String::new(), String::new());
    let typed = ("一番獰悪な種族".to_owned(), "何でも薄暗い".to_owned());

    open_here(cx, &here, &first);
    write_comment_here(cx, &here, &typed.0);
    let (view, subtask) = (here.view.clone(), typed.1.clone());
    ui(cx, here.window, move |window, cx| {
        view.update(cx, |v, cx| {
            v.inputs
                .subtask
                .update(cx, |s, cx| s.set_value(subtask, window, cx))
        })
    });

    open_here(cx, &here, &second);
    assert_eq!(typed_here(cx, &here), empty, "{spot:?}");
    write_comment_here(cx, &here, "ニャーニャー泣いて");
    open_here(cx, &here, &first);
    assert_eq!(typed_here(cx, &here), typed, "{spot:?}");

    let view = here.view.clone();
    ui(cx, here.window, move |_, cx| {
        view.update(cx, |v, cx| v.close_panel(cx))
    });
    open_here(cx, &here, &second);
    assert_eq!(
        typed_here(cx, &here),
        ("ニャーニャー泣いて".to_owned(), String::new()),
        "{spot:?}"
    );
    let view = here.view.clone();
    ui(cx, here.window, move |window, cx| {
        view.update(cx, |v, cx| v.submit_comment(window, cx))
    });
    let bodies = |cx: &mut TestAppContext, id: &str| {
        let comments = store(cx, |s| s.comments(id).unwrap());
        comments.into_iter().map(|c| c.body).collect::<Vec<_>>()
    };
    assert_eq!(bodies(cx, &second), ["ニャーニャー泣いて"], "{spot:?}");
    assert!(bodies(cx, &first).is_empty(), "{spot:?}");
    open_here(cx, &here, &first);
    assert_eq!(typed_here(cx, &here), typed, "{spot:?}");
    open_here(cx, &here, &second);
    assert_eq!(typed_here(cx, &here), empty, "{spot:?}");
}
every_task_place!(
    every_task_place_keeps_the_typed_comment_and_subtask_on_their_task,
    typed_comment_and_subtask_stay_on_their_task_here
);

fn a_typed_reply_comes_back_as_a_reply_here(cx: &mut TestAppContext, spot: TaskSpot) {
    use malakt_mahoz::state::CommentMode;
    let here = task_place(cx, spot);
    let cx = &mut here.cx(cx);
    let [first, second] = two_tasks_here(cx, &here);
    open_here(cx, &here, &first);
    write_comment_here(cx, &here, "一番獰悪な種族");
    let view = here.view.clone();
    ui(cx, here.window, move |window, cx| {
        view.update(cx, |v, cx| v.submit_comment(window, cx))
    });
    let root = store(cx, |s| s.comments(&first).unwrap()).remove(0).id;
    let (view, to) = (here.view.clone(), root.clone());
    ui(cx, here.window, move |window, cx| {
        view.update(cx, |v, cx| v.start_reply(&to, window, cx))
    });
    write_comment_here(cx, &here, "何でも薄暗い");
    let mode = |cx: &mut TestAppContext| cx.update(|cx| here.view.read(cx).comment_mode.clone());

    open_here(cx, &here, &second);
    assert_eq!(mode(cx), CommentMode::New, "{spot:?}");
    open_here(cx, &here, &first);
    assert_eq!(mode(cx), CommentMode::Reply(root), "{spot:?}");
    assert_eq!(typed_here(cx, &here).0, "何でも薄暗い", "{spot:?}");
}
every_task_place!(
    every_task_place_brings_a_typed_reply_back_as_a_reply,
    a_typed_reply_comes_back_as_a_reply_here
);

fn escape_leaves_the_search_for_the_rows_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let here = task_place(cx, spot);
    let cx = &mut here.cx(cx);
    let [first, _] = two_tasks_here(cx, &here);
    open_here(cx, &here, &first);
    let view = here.view.clone();
    ui(cx, here.window, move |_, cx| {
        view.update(cx, |v, cx| v.close_panel(cx))
    });
    click_task_here(cx, &here, "task-search");
    ui(cx, here.window, |window, cx| {
        type_text(window, "じめじめ", cx);
        strike(window, "escape", cx);
        strike(window, "space", cx);
    });
    cx.update(|cx| {
        let v = here.view.read(cx);
        assert_eq!(v.query.q, "じめじめ", "{spot:?}");
        assert_eq!(
            v.selected.iter().collect::<Vec<_>>(),
            vec![&first],
            "{spot:?}"
        );
    });
}
every_task_place!(
    every_task_place_leaves_the_search_for_the_rows_by_escape,
    escape_leaves_the_search_for_the_rows_here
);

fn undo_after_clearing_the_parent_brings_it_back_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let here = task_place(cx, spot);
    let cx = &mut here.cx(cx);
    let [parent, _] = two_tasks_here(cx, &here);
    open_here(cx, &here, &parent);
    let view = here.view.clone();
    ui(cx, here.window, move |window, cx| {
        view.update(cx, |v, cx| {
            v.inputs.subtask.update(cx, |s, cx| s.focus(window, cx))
        })
    });
    ui(cx, here.window, |window, cx| {
        type_text(window, "一番獰悪な種族", cx);
        strike(window, "enter", cx);
    });
    let child = store(cx, |s| s.subtasks(&parent).unwrap()).remove(0).id;
    let parent_of = |cx: &mut TestAppContext| store(cx, |s| s.task(&child).unwrap()).parent_id;

    open_here(cx, &here, &child);
    let clear = |cx: &mut TestAppContext| {
        let view = here.view.clone();
        ui(cx, here.window, move |window, cx| {
            view.update(cx, |v, cx| v.clear_parent(window, cx))
        });
        assert_eq!(parent_of(cx), None, "{spot:?}");
        ui(cx, here.window, |window, cx| {
            strike(window, "secondary-z", cx)
        });
        assert_eq!(parent_of(cx), Some(parent.clone()), "{spot:?}");
    };
    clear(cx);

    let view = here.view.clone();
    ui(cx, here.window, move |window, cx| {
        view.update(cx, |v, cx| {
            v.inputs.subtask.update(cx, |s, cx| s.focus(window, cx))
        })
    });
    clear(cx);
}
every_task_place!(
    every_task_place_undoes_a_cleared_parent_after_typing_a_subtask,
    undo_after_clearing_the_parent_brings_it_back_here
);

fn keeps_the_status_dialog_open_while_a_comment_is_typed_here(
    cx: &mut TestAppContext,
    spot: TaskSpot,
) {
    let here = task_place(cx, spot);
    let cx = &mut here.cx(cx);
    let (window, view) = (here.window, here.view.clone());
    let id = write_in(cx, &view, |s| Ok(s.add_task_in(None, "じめじめした所")?.id)).unwrap();
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.ask_status(&id, window, cx))
    });
    let write = |cx: &mut TestAppContext, text: &'static str| {
        ui(cx, window, |window, cx| {
            view.update(cx, |v, cx| {
                v.inputs
                    .status_comment
                    .update(cx, |s, cx| s.set_value(text, window, cx));
                v.dismiss_outside(window, cx);
                v.dismiss_in(window, cx);
            })
        });
    };
    write(cx, "一番獰悪な種族");
    cx.update(|cx| assert!(matches!(view.read(cx).modal, Modal::Status(..))));
    write(cx, "");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
}
every_task_place!(
    every_task_place_keeps_the_status_dialog_open_while_a_comment_is_typed,
    keeps_the_status_dialog_open_while_a_comment_is_typed_here
);

#[gpui_kit::test]
fn a_dialog_with_changed_fields_stays_open_outside(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    let id = write_in(cx, &view, |s| {
        Ok(s.create_workspace(None, "書生という人間")?.id)
    })
    .unwrap();
    let outside = |cx: &mut TestAppContext| {
        ui(cx, window, |window, cx| {
            view.update(cx, |v, cx| v.dismiss_outside(window, cx))
        });
    };
    let open_settings = |cx: &mut TestAppContext| {
        ui(cx, window, |window, cx| {
            view.update(cx, |v, cx| v.open_workspace_settings(&id, window, cx))
        });
    };
    open_settings(cx);
    outside(cx);
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));

    open_settings(cx);
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.inputs
                .def_categories
                .update(cx, |s, cx| s.set_value("吾輩", window, cx))
        })
    });
    outside(cx);
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::WorkspaceSettings(id.clone())));
}

#[gpui_kit::test]
fn a_person_deleted_elsewhere_leaves_the_assignee_filter(cx: &mut TestAppContext) {
    use malakt_core::view::AssigneeFilter;
    start(cx);
    let (window, view) = open(cx, wide());
    let person = write_in(cx, &view, |s| {
        s.add_task_in(None, "じめじめした所")?;
        Ok(s.create_person("w3nd8tra", false)?.id)
    })
    .unwrap();
    click(cx, window, "nav-all");
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.query.assignee = AssigneeFilter::Person(person.clone());
            v.reload(cx);
            assert_eq!(v.query.assignee, AssigneeFilter::Person(person.clone()));
            assert!(v.visible.is_empty());
        })
    });
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store.delete_person(&person).unwrap();
            cx.notify();
        })
    });
    cx.run_until_parked();
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.query.assignee, AssigneeFilter::All);
        assert_eq!(v.visible.len(), 1);
    });
}

#[gpui_kit::test]
fn asking_to_undo_over_the_artifact_list_comes_back_to_the_list(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    write_store(cx, |s| {
        s.create_task(None, &malakt_core::TaskDraft::titled("吾輩は猫である"))
    });
    for answer in ["modal-cancel", "confirm-undo"] {
        ui(cx, window, |window, cx| {
            view.update(cx, |v, cx| v.open_artifacts(window, cx))
        });
        ui(cx, window, |window, cx| {
            window.dispatch_action(Box::new(malakt_mahoz::shortcuts::AskUndo), cx)
        });
        cx.run_until_parked();
        click(cx, window, answer);
        cx.update(|cx| {
            assert!(view.read(cx).modal == Modal::Artifacts);
        });
    }
}

fn shows_the_main_fields_in_a_row_above_the_description_here(
    cx: &mut TestAppContext,
    spot: TaskSpot,
) {
    let here = task_place(cx, spot);
    let cx = &mut here.cx(cx);
    let task = write_in(cx, &here.view, |s| {
        s.create_task(None, &malakt_core::TaskDraft::titled("どこで生れたか"))
    })
    .unwrap();
    open_detail_here(cx, &here, &task.id);
    gpui_kit::VisualTestContext::from_window(here.window, cx).simulate_resize(win(1600., 900.));
    cx.run_until_parked();
    let title = place_here(cx, &here, "detail-title");
    let chips = place_here(cx, &here, "detail-chips");
    for id in [
        "p-status",
        "p-prio",
        "due-value",
        "p-assignees",
        "chip-workspace",
    ] {
        let field = place_here(cx, &here, id);
        assert!(
            field.top() >= chips.top() && field.bottom() <= chips.bottom(),
            "{spot:?} {id} {field:?} {chips:?}"
        );
    }
    assert!(chips.top() > title.bottom(), "{spot:?} {chips:?} {title:?}");
    for id in ["title-status", "ai-task-chat", "task-terminal"] {
        let tool = place_here(cx, &here, id);
        assert!(
            tool.top() < title.bottom(),
            "{spot:?} {id} {tool:?} {title:?}"
        );
    }
}

every_task_place!(
    every_task_place_shows_the_main_fields_in_a_row,
    shows_the_main_fields_in_a_row_above_the_description_here
);

#[gpui_kit::test]
fn the_filters_open_under_one_button_and_close_by_escape(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    click(cx, window, "nav-all");
    assert!(!found(cx, window, "f-status"));
    assert!(visible(cx, window, "f-sort"));
    click(cx, window, "filters-toggle");
    assert!(visible(cx, window, "f-status"));
    press(cx, window, "escape");
    assert!(!found(cx, window, "f-status"));
    click(cx, window, "filters-toggle");
    click(cx, window, "filters-toggle");
    cx.update(|cx| assert!(!view.read(cx).list_filters_open));
}

#[gpui_kit::test]
fn the_lock_screen_shows_the_main_bot_unless_it_is_turned_off(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let bot = db.store.create_ai_bot("q7xk2mvp", "").unwrap();
            db.store.set_main_ai_bot(&bot.id).unwrap();
            cx.notify();
        })
    });
    enable_lock(cx);
    cx.update(db::lock_now);
    cx.run_until_parked();
    ui(cx, window, |window, _| {
        assert!(window.find("lock-face").visible())
    });

    cx.update(|cx| view.update(cx, |v, cx| assert!(v.set_lock_screen_bot(false, cx))));
    cx.run_until_parked();
    ui(cx, window, |window, _| assert!(unseen(window, "lock-face")));
}

#[gpui_kit::test]
fn the_title_of_a_dialog_moves_the_window(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| v.open_appearance(window, cx))
    })
    .unwrap();
    cx.run_until_parked();
    let mut at = None;
    ui(cx, window, |window, _| {
        let grip = window.within("dialog").find("dialog-title-grip").bounds();
        let close = window.within("dialog").find("dialog-close").bounds();
        assert!(grip.right() <= close.left());
        at = Some(grip.center());
    });
    let at = at.unwrap();
    let mut v = gpui_kit::VisualTestContext::from_window(window, cx);
    v.simulate_mouse_move(at, None, Modifiers::default());
    v.update(|window, cx| window.render_frame(cx));
    assert_eq!(
        cx.window_control_under_mouse(window),
        Some(gpui_kit::WindowControlArea::Drag)
    );
    let to = at - gpui_kit::point(px(6.), px(3.));
    let mut v = gpui_kit::VisualTestContext::from_window(window, cx);
    let left_to_the_platform = v.update(|window, cx| {
        let down = gpui_kit::PlatformInput::MouseDown(gpui_kit::MouseDownEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        });
        window.dispatch_event(down, cx).propagate
    });
    assert!(left_to_the_platform);
    v.run_until_parked();
    v.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    v.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    v.run_until_parked();
    let started_by_the_app = usize::from(!cfg!(target_os = "windows"));
    assert_eq!(cx.window_moves_started(window), started_by_the_app);
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Appearance));
    click(cx, window, "dialog-close");
    cx.update(|cx| assert_ne!(view.read(cx).modal, Modal::Appearance));
}

#[gpui_kit::test]
fn the_paths_a_plugin_may_read_are_picked_on_approval_and_changed_in_its_settings(
    cx: &mut TestAppContext,
) {
    use malakt_mahoz::plugins;
    use malakt_mahoz::state::{CustomizeSection, SubModal};
    use malakt_mahoz::theme::{self, Choice};
    start(cx);
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("q7xk2mvp");
    std::fs::create_dir(&dir).unwrap();
    let toml = "id = \"q7xk2mvp\"\nname = \"t4hz9w\"\nversion = \"1\"\napi = 1\npermissions = [\"files\"]\n";
    std::fs::write(dir.join("plugin.toml"), toml).unwrap();
    std::fs::write(dir.join("plugin.wasm"), b"\0asm").unwrap();
    let picked: Vec<_> = (0..12)
        .map(|n| {
            let path = root.path().join(format!("k3vn8rtc{n}"));
            std::fs::write(&path, "").unwrap();
            path
        })
        .collect();
    let folders = serde_json::to_string(&[root.path().display().to_string()]).unwrap();
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let s = &mut db.store;
            s.set_setting(plugins::SETTING_DEFAULT, Some("off"))
                .unwrap();
            s.set_setting(plugins::SETTING_DIRS, Some(&folders))
                .unwrap();
        })
    });
    let (window, view) = open(cx, wide());
    open_section(cx, window, &view, CustomizeSection::Plugins);
    let granted = |cx: &mut TestAppContext| {
        cx.update(|cx| plugins::get(cx).plugin("q7xk2mvp").unwrap().granted.clone())
    };
    click(cx, window, ("plugin-switch", 0usize));
    cx.update(|cx| assert_eq!(view.read(cx).sub_modal, Some(SubModal::EnablePlugin)));
    ui(cx, window, |window, _| {
        assert!(window.try_find(("plugin-file", 0usize)).is_none());
    });
    click(cx, window, "plugin-file-add");
    let mut expected: Vec<_> = picked
        .iter()
        .map(|path| malakt_plugins::files::canonical(path).unwrap())
        .collect();
    expected.sort();
    cx.simulate_path_prompt_response(move |_| Some(picked));
    cx.run_until_parked();
    let chosen = granted(cx);
    let mut sorted = chosen.clone();
    sorted.sort();
    assert_eq!(sorted, expected);
    let corners = |cx: &mut TestAppContext, at: &str| {
        for choice in [Choice::Light, Choice::Dark] {
            ui(cx, window, |window, cx| {
                theme::set(choice, window, cx).unwrap()
            });
            round_corners_show_what_is_around(cx, window, &format!("{at} {choice:?}"));
        }
    };
    corners(cx, "plugin-approval-paths");
    click(cx, window, "plugin-approve");
    cx.run_until_parked();
    assert_eq!(granted(cx), chosen);

    click(cx, window, ("plugin-settings", 0usize));
    ui(cx, window, |window, _| {
        assert!(window.try_find(("plugin-file", 0usize)).is_some());
    });
    corners(cx, "plugin-settings-paths");
    press(cx, window, "escape");
    assert_eq!(granted(cx), chosen);
    click(cx, window, ("plugin-settings", 0usize));
    click(cx, window, ("plugin-file-remove", 0usize));
    cx.run_until_parked();
    assert_eq!(granted(cx), chosen[1..]);
}

fn an_unsent_task_keeps_the_app_busy_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let mut parent = cx.clone();
    let here = task_place(cx, spot);
    let mut on = here.cx(cx);
    let apart = here.app.is_some();
    assert_eq!(
        why_busy_left_alone(&mut parent, apart.then_some(&mut on)),
        None
    );
    click_task_here(&mut on, &here, "quick-add");
    ui(&mut on, here.window, |window, cx| {
        type_text(window, "たそうだこ", cx)
    });
    assert_eq!(
        why_busy_left_alone(&mut parent, apart.then_some(&mut on)),
        Some(malakt_mahoz::idle::Why::Draft)
    );
}
every_task_place!(
    every_task_place_keeps_the_app_busy_while_a_task_is_unsent,
    an_unsent_task_keeps_the_app_busy_here
);

#[gpui_kit::test]
fn a_single_line_property_name_sits_level_with_its_value(cx: &mut TestAppContext) {
    start(cx);
    cx.update(|cx| malakt_mahoz::theme::set_overlay(false, cx).unwrap());
    let (window, _view) = open(cx, wide());
    quick_add(cx, window, "の掌に載せ");
    ui(cx, window, |window, cx| tap(window, ("title", 0usize), cx));
    level(
        cx,
        window,
        &[
            ("property-予想工数".into(), "estimate-value".into()),
            ("property-繰り返し".into(), "task-repeat".into()),
        ],
    );
}

#[gpui_kit::test]
fn the_progress_name_sits_level_with_the_first_row_of_its_chips(cx: &mut TestAppContext) {
    start(cx);
    cx.update(|cx| malakt_mahoz::theme::set_overlay(false, cx).unwrap());
    let (window, view) = open(cx, win(2400., 900.));
    quick_add(cx, window, "の掌に載せ");
    ui(cx, window, |window, cx| tap(window, ("title", 0usize), cx));
    for (width, wraps) in [(malakt_mahoz::state::PANEL_MIN, true), (800., false)] {
        cx.update(|cx| view.update(cx, |v, cx| v.set_panel_width(width, cx)));
        cx.run_until_parked();
        ui(cx, window, |window, _| {
            let first = window.find(("p-percent", 0usize)).bounds();
            let last = window.find(("p-percent", 4usize)).bounds();
            assert_eq!(last.top() > first.bottom(), wraps, "{first:?} {last:?}");
        });
        level(
            cx,
            window,
            &[("property-進捗".into(), ("p-percent", 0usize).into())],
        );
    }
}
#[gpui_kit::test]
fn a_long_workspace_name_stays_inside_the_task_detail(cx: &mut TestAppContext) {
    start(cx);
    cx.update(|cx| malakt_mahoz::theme::set_overlay(false, cx).unwrap());
    let long = "吾輩は猫である名前はまだ無い".repeat(8);
    let (window, _view) = open(cx, wide());
    quick_add(cx, window, "の掌に載せ");
    let id = all_tasks(cx)[0].id.clone();
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let workspace = db.store.create_workspace(None, &long).unwrap();
            db.store.move_task(&id, Some(&workspace.id)).unwrap();
            cx.notify();
        })
    });
    cx.run_until_parked();
    ui(cx, window, |window, cx| tap(window, ("title", 0usize), cx));
    ui(cx, window, |window, _| {
        let name = window.find("task-workspace-name").bounds();
        let panel = window.find("detail-panel").bounds();
        assert!(name.right() <= panel.right(), "{name:?} {panel:?}");
    });
}

fn shortens_long_labels_inside_the_task_row_here(cx: &mut TestAppContext, spot: TaskSpot) {
    use malakt_mahoz::theme::{self, Choice};
    let long = "吾輩は猫である名前はまだ無い".repeat(8);
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let draft = malakt_core::TaskDraft {
                title: "の掌に載せ".into(),
                categories: vec![long.clone(), format!("{long}書生"), format!("{long}人間")],
                ..Default::default()
            };
            db.store.create_task(None, &draft).unwrap();
        })
    });
    let here = task_place_sized(cx, spot, win(2400., 900.));
    let cx = &mut here.cx(cx);
    let right = place_here(cx, &here, ("title", 0usize)).right();
    for at in 0..3 {
        let label = place_here(
            cx,
            &here,
            gpui_kit::SharedString::from(format!("row-label-0-{at}")),
        );
        assert!(label.right() <= right, "{spot:?} {at} {label:?} {right:?}");
    }
    for choice in [Choice::Light, Choice::Dark] {
        ui(cx, here.window, |window, cx| {
            theme::set(choice, window, cx).unwrap()
        });
        round_corners_show_what_is_around(cx, here.window, &format!("{spot:?} {choice:?}"));
    }
}
every_task_place!(
    every_task_place_shortens_long_labels_inside_the_task_row_here,
    shortens_long_labels_inside_the_task_row_here
);

fn counts_the_people_a_row_cannot_hold_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let names: Vec<String> = (0..6)
        .map(|at| format!("{}{at}", "吾輩は猫である".repeat(3)))
        .collect();
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let s = &mut db.store;
            let ids = names
                .iter()
                .map(|name| s.create_person(name, false).unwrap().id)
                .collect();
            let draft = malakt_core::TaskDraft {
                title: "こで".into(),
                assignee_ids: ids,
                ..Default::default()
            };
            s.create_task(None, &draft).unwrap();
        })
    });
    let here = task_place_sized(cx, spot, win(2400., 900.));
    let cx = &mut here.cx(cx);
    click_task_here(cx, &here, "tab-others");
    let cell = place_here(cx, &here, ("assignee", 0usize));
    let more = place_here(cx, &here, "assignee-more");
    assert!(more.right() <= cell.right(), "{spot:?} {more:?} {cell:?}");
    assert!(more.bottom() <= cell.bottom(), "{spot:?} {more:?} {cell:?}");
    assert!(
        !found_here(cx, &here, ("assignee-name", 5usize)),
        "{spot:?}"
    );
    ui(cx, here.window, |window, cx| {
        window.pointer_move(more.center(), None, cx)
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    ui(cx, here.window, |window, _| {
        let shown = gpui_kit::base::test_support::texts(window)
            .into_iter()
            .any(|t| t.visible() && names.iter().all(|name| t.text().contains(name)));
        assert!(shown, "{spot:?}");
    });
}
every_task_place!(
    every_task_place_counts_the_people_a_row_cannot_hold_here,
    counts_the_people_a_row_cannot_hold_here
);

fn shown_titles(cx: &mut TestAppContext, view: &Entity<MainView>) -> Vec<String> {
    cx.update(|cx| {
        let v = view.read(cx);
        let mut titles = v
            .visible
            .iter()
            .map(|&ix| v.tasks[ix].title.clone())
            .collect::<Vec<_>>();
        titles.sort();
        titles
    })
}

fn tab_counts(cx: &mut TestAppContext, view: &Entity<MainView>) -> (usize, usize) {
    cx.update(|cx| {
        let counts = view.read(cx).counts;
        (counts.open, counts.closed)
    })
}

fn row_titled(cx: &mut TestAppContext, view: &Entity<MainView>, title: &str) -> usize {
    cx.update(|cx| {
        let v = view.read(cx);
        v.visible
            .iter()
            .position(|&ix| v.tasks[ix].title == title)
            .unwrap()
    })
}

fn titles(expected: &[&str]) -> Vec<String> {
    let mut titles = expected.iter().map(|t| t.to_string()).collect::<Vec<_>>();
    titles.sort();
    titles
}

#[gpui_kit::test]
fn tasks_finished_reopened_and_deleted_in_turn_stay_that_way_in_a_new_window(
    cx: &mut TestAppContext,
) {
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    click(cx, window, "nav-all");
    for title in [
        "吾輩は猫",
        "名前はまだ",
        "どこで生れた",
        "薄暗い所",
        "泣いていた",
    ] {
        click_input_press(cx, window, "quick-add", title, "enter");
    }
    assert_eq!(tab_counts(cx, &view), (5, 0));

    for title in ["吾輩は猫", "名前はまだ"] {
        let row = row_titled(cx, &view, title);
        click(cx, window, ("title", row));
        click(cx, window, "to-completed");
        click(cx, window, "close-panel");
    }
    assert_eq!(
        shown_titles(cx, &view),
        titles(&["どこで生れた", "薄暗い所", "泣いていた"])
    );
    assert_eq!(tab_counts(cx, &view), (3, 2));

    click(cx, window, "tab-closed");
    assert_eq!(shown_titles(cx, &view), titles(&["吾輩は猫", "名前はまだ"]));
    let row = row_titled(cx, &view, "名前はまだ");
    click(cx, window, ("title", row));
    click(cx, window, "to-reopen");
    click(cx, window, "close-panel");
    assert_eq!(shown_titles(cx, &view), titles(&["吾輩は猫"]));
    assert_eq!(tab_counts(cx, &view), (4, 1));

    click(cx, window, "tab-open");
    for title in ["どこで生れた", "薄暗い所"] {
        let row = row_titled(cx, &view, title);
        click(cx, window, ("select", row));
    }
    click(cx, window, "bulk-delete");
    click(cx, window, "confirm-delete-tasks");
    assert_eq!(
        shown_titles(cx, &view),
        titles(&["名前はまだ", "泣いていた"])
    );
    assert_eq!(tab_counts(cx, &view), (2, 1));

    press(cx, window, "secondary-z");
    assert_eq!(
        shown_titles(cx, &view),
        titles(&["名前はまだ", "どこで生れた", "薄暗い所", "泣いていた"])
    );
    assert_eq!(tab_counts(cx, &view), (4, 1));
    press(cx, window, "secondary-shift-z");
    assert_eq!(tab_counts(cx, &view), (2, 1));

    let (again, view) = open(cx, win(1280., 2400.));
    click(cx, again, "nav-all");
    click(cx, again, "tab-open");
    assert_eq!(
        shown_titles(cx, &view),
        titles(&["名前はまだ", "泣いていた"])
    );
    click(cx, again, "tab-closed");
    assert_eq!(shown_titles(cx, &view), titles(&["吾輩は猫"]));
}

fn server_ics(server: &malakt_caldav::memory::Shared, title: &str) -> Option<String> {
    let summary = format!("SUMMARY:{title}\r\n");
    server
        .lock()
        .objects
        .values()
        .map(|(_, ics)| ics.clone())
        .find(|ics| ics.contains(&summary))
}

fn let_the_sync_settle(cx: &mut TestAppContext) {
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    cx.run_until_parked();
}

fn let_the_next_poll_run(cx: &mut TestAppContext) {
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(61));
    cx.run_until_parked();
}

fn synced_workspace(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    view: &Entity<MainView>,
) -> String {
    add_caldav_account(cx, window, view);
    click(cx, window, "dialog-close");
    let id = store(cx, |s| s.workspaces().unwrap())
        .into_iter()
        .find(|w| w.name == "という話である")
        .unwrap()
        .id;
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(id.clone()), cx)));
    cx.run_until_parked();
    id
}

#[gpui_kit::test]
fn a_task_finished_reopened_deleted_and_undone_here_keeps_one_copy_on_the_caldav_server(
    cx: &mut TestAppContext,
) {
    start(cx);
    let (server, _secrets) = caldav(cx, None);
    let (window, view) = open(cx, win(1280., 2400.));
    cx.run_until_parked();
    synced_workspace(cx, window, &view);

    for title in ["吾輩は猫", "名前はまだ"] {
        click_input_press(cx, window, "quick-add", title, "enter");
    }
    let_the_sync_settle(cx);
    assert_eq!(server.lock().objects.len(), 2);
    assert!(server_ics(&server, "吾輩は猫")
        .unwrap()
        .contains("STATUS:NEEDS-ACTION"));

    let row = row_titled(cx, &view, "吾輩は猫");
    click(cx, window, ("title", row));
    click(cx, window, "to-completed");
    let_the_sync_settle(cx);
    assert!(server_ics(&server, "吾輩は猫")
        .unwrap()
        .contains("STATUS:COMPLETED"));
    assert!(server_ics(&server, "名前はまだ")
        .unwrap()
        .contains("STATUS:NEEDS-ACTION"));

    click(cx, window, "to-reopen");
    let_the_sync_settle(cx);
    assert!(server_ics(&server, "吾輩は猫")
        .unwrap()
        .contains("STATUS:NEEDS-ACTION"));

    let hrefs = |server: &malakt_caldav::memory::Shared| {
        server.lock().objects.keys().cloned().collect::<Vec<_>>()
    };
    let before = hrefs(&server);
    click(cx, window, "delete-task");
    click(cx, window, "confirm-delete-tasks");
    let_the_sync_settle(cx);
    let_the_next_poll_run(cx);
    assert_eq!(hrefs(&server), before);
    assert!(server_ics(&server, "吾輩は猫")
        .unwrap()
        .contains("STATUS:NEEDS-ACTION"));
    assert_eq!(shown_titles(cx, &view), titles(&["名前はまだ"]));
    assert_eq!(all_tasks(cx).len(), 1);

    press(cx, window, "secondary-z");
    let_the_sync_settle(cx);
    let_the_next_poll_run(cx);
    assert_eq!(hrefs(&server), before);
    assert_eq!(shown_titles(cx, &view), titles(&["吾輩は猫", "名前はまだ"]));
    assert_eq!(all_tasks(cx).len(), 2);

    let row = row_titled(cx, &view, "吾輩は猫");
    click(cx, window, ("title", row));
    click(cx, window, "to-completed");
    let_the_sync_settle(cx);
    assert_eq!(hrefs(&server), before);
    assert!(server_ics(&server, "吾輩は猫")
        .unwrap()
        .contains("STATUS:COMPLETED"));
    assert!(server
        .lock()
        .calls
        .iter()
        .all(|call| !call.starts_with("delete")));
}

#[gpui_kit::test]
fn tasks_added_finished_and_removed_on_the_caldav_server_follow_on_the_open_screen(
    cx: &mut TestAppContext,
) {
    start(cx);
    let (server, _secrets) = caldav(cx, None);
    let (window, view) = open(cx, win(1280., 2400.));
    cx.run_until_parked();
    synced_workspace(cx, window, &view);

    let todo = |uid: &str, title: &str, status: &str| {
        format!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//q7xk2mvp//EN\r\nBEGIN:VTODO\r\n\
             UID:{uid}\r\nSUMMARY:{title}\r\nSTATUS:{status}\r\nEND:VTODO\r\nEND:VCALENDAR\r\n"
        )
    };
    server
        .lock()
        .edit("/dav/cal/r1.ics", &todo("r1", "吾輩は猫", "NEEDS-ACTION"));
    server
        .lock()
        .edit("/dav/cal/r2.ics", &todo("r2", "名前はまだ", "NEEDS-ACTION"));
    let_the_next_poll_run(cx);
    assert_eq!(shown_titles(cx, &view), titles(&["吾輩は猫", "名前はまだ"]));

    server
        .lock()
        .edit("/dav/cal/r1.ics", &todo("r1", "吾輩は猫", "COMPLETED"));
    let_the_next_poll_run(cx);
    assert_eq!(shown_titles(cx, &view), titles(&["名前はまだ"]));
    assert_eq!(tab_counts(cx, &view), (1, 1));

    let row = row_titled(cx, &view, "名前はまだ");
    click(cx, window, ("title", row));
    cx.update(|cx| assert!(view.read(cx).panel.is_some()));
    server.lock().remove("/dav/cal/r2.ics");
    let_the_next_poll_run(cx);
    cx.update(|cx| assert_eq!(view.read(cx).panel, None));
    assert!(shown_titles(cx, &view).is_empty());
    assert_eq!(tab_counts(cx, &view), (0, 1));

    server.lock().edit(
        "/dav/cal/r1.ics",
        &todo("r1", "どこで生れた", "NEEDS-ACTION"),
    );
    let_the_next_poll_run(cx);
    assert_eq!(shown_titles(cx, &view), titles(&["どこで生れた"]));
    assert_eq!(tab_counts(cx, &view), (1, 0));
    assert_eq!(all_tasks(cx).len(), 1);
    assert_eq!(server.lock().objects.len(), 1);
}

#[gpui_kit::test]
fn tasks_added_and_finished_while_the_caldav_server_is_away_go_out_and_a_deleted_one_stays_on_it(
    cx: &mut TestAppContext,
) {
    start(cx);
    let (server, _secrets) = caldav(cx, None);
    let (window, view) = open(cx, win(1280., 2400.));
    cx.run_until_parked();
    synced_workspace(cx, window, &view);
    for title in ["吾輩は猫", "名前はまだ"] {
        click_input_press(cx, window, "quick-add", title, "enter");
    }
    let_the_sync_settle(cx);
    assert_eq!(server.lock().objects.len(), 2);

    server.lock().offline = true;
    click_input_press(cx, window, "quick-add", "どこで生れた", "enter");
    let row = row_titled(cx, &view, "吾輩は猫");
    click(cx, window, ("title", row));
    click(cx, window, "to-completed");
    click(cx, window, "close-panel");
    let row = row_titled(cx, &view, "名前はまだ");
    click(cx, window, ("title", row));
    click(cx, window, "delete-task");
    click(cx, window, "confirm-delete-tasks");
    let_the_sync_settle(cx);

    let account = store(cx, |s| s.caldav_accounts().unwrap()).remove(0).id;
    let offline = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            malakt_mahoz::caldav::shared(cx)
                .read(cx)
                .state(&account)
                .offline
        })
    };
    assert!(offline(cx));
    assert_eq!(shown_titles(cx, &view), titles(&["どこで生れた"]));
    assert_eq!(tab_counts(cx, &view), (1, 1));
    assert_eq!(server.lock().objects.len(), 2);
    assert!(server_ics(&server, "吾輩は猫")
        .unwrap()
        .contains("STATUS:NEEDS-ACTION"));
    assert!(server_ics(&server, "どこで生れた").is_none());

    server.lock().calls.clear();
    server.lock().offline = false;
    let_the_next_poll_run(cx);
    let_the_next_poll_run(cx);
    assert!(!offline(cx));
    let calls = server.lock().calls.clone();
    let sent = |verb: &str| calls.iter().filter(|call| call.starts_with(verb)).count();
    assert_eq!((sent("put"), sent("delete")), (2, 0), "{calls:?}");
    assert_eq!(server.lock().objects.len(), 3);
    assert!(server_ics(&server, "吾輩は猫")
        .unwrap()
        .contains("STATUS:COMPLETED"));
    assert!(server_ics(&server, "名前はまだ")
        .unwrap()
        .contains("STATUS:NEEDS-ACTION"));
    assert!(server_ics(&server, "どこで生れた").is_some());
    assert_eq!(shown_titles(cx, &view), titles(&["どこで生れた"]));
    assert_eq!(tab_counts(cx, &view), (1, 1));
    assert_eq!(all_tasks(cx).len(), 2);
}

fn switch_in_settings(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    view: &Entity<MainView>,
    section: malakt_mahoz::state::CustomizeSection,
    id: &'static str,
    flip: bool,
) -> bool {
    open_section(cx, window, view, section);
    if flip {
        click(cx, window, id);
    }
    let mut on = None;
    ui(cx, window, |window, _| {
        let switch = window.find(id);
        assert!(switch.visible(), "{id}");
        on = switch.checked();
    });
    click(cx, window, "dialog-close");
    on.unwrap_or_else(|| panic!("{id}"))
}

fn switches_stay_flipped(
    switches: &[(malakt_mahoz::state::CustomizeSection, &'static str)],
    first: &mut TestAppContext,
    second: &mut TestAppContext,
) {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("q7xk2mvp.sqlite3");
    let launch = |cx: &mut TestAppContext| {
        cx.update(|cx| malakt_mahoz::init(Store::open(&path).unwrap(), cx));
        updater(cx, Ok(None), Ok(()));
        open(cx, win(1280., 1600.))
    };

    let (window, view) = launch(first);
    let mut flipped = Vec::new();
    for &(section, id) in switches {
        let before = switch_in_settings(first, window, &view, section, id, false);
        let after = switch_in_settings(first, window, &view, section, id, true);
        assert_ne!(after, before, "{id}");
        flipped.push(after);
    }
    for (&(section, id), on) in switches.iter().zip(&flipped) {
        let shown = switch_in_settings(first, window, &view, section, id, false);
        assert_eq!(shown, *on, "{id}");
    }

    let (window, view) = launch(second);
    for (&(section, id), on) in switches.iter().zip(&flipped) {
        let shown = switch_in_settings(second, window, &view, section, id, false);
        assert_eq!(shown, *on, "{id}");
        let back = switch_in_settings(second, window, &view, section, id, true);
        assert_ne!(back, *on, "{id}");
    }
}

#[gpui_kit::test]
fn the_display_notice_and_tab_switches_stay_flipped_after_closing_the_settings_and_after_a_restart(
    first: &mut TestAppContext,
    second: &mut TestAppContext,
) {
    use malakt_mahoz::state::CustomizeSection as Section;
    let switches = [
        (Section::Display, "cards-switch"),
        (Section::Display, "float-switch"),
        (Section::DoneNotices, "done-switch"),
        (Section::Browser, "tabs-beside-switch"),
    ];
    switches_stay_flipped(&switches, first, second);
}

#[gpui_kit::test]
fn the_download_and_new_item_switches_stay_flipped_after_closing_the_settings_and_after_a_restart(
    first: &mut TestAppContext,
    second: &mut TestAppContext,
) {
    use malakt_mahoz::state::CustomizeSection as Section;
    let switches = [
        (Section::Browser, "download-ask"),
        (Section::Browser, "download-subfolder"),
        (Section::NewTask, "task-remember-switch"),
        (Section::NewWorkspace, "workspace-ai-icon-switch"),
    ];
    switches_stay_flipped(&switches, first, second);
}

#[gpui_kit::test]
fn the_update_switches_stay_flipped_after_closing_the_settings_and_after_a_restart(
    first: &mut TestAppContext,
    second: &mut TestAppContext,
) {
    use malakt_mahoz::state::CustomizeSection as Section;
    let switches = [
        (Section::Update, "early-update-switch"),
        (Section::Update, "smart-update-switch"),
        (Section::Update, "auto-update-switch"),
    ];
    switches_stay_flipped(&switches, first, second);
}

#[gpui_kit::test]
fn a_plugin_folder_is_added_read_again_and_removed_from_the_settings(cx: &mut TestAppContext) {
    use malakt_mahoz::plugins;
    use malakt_mahoz::state::CustomizeSection;
    start(cx);
    change_store(cx, |s| s.set_setting(plugins::SETTING_DEFAULT, Some("off")));
    let root = tempfile::tempdir().unwrap();
    let put = |id: &str| {
        let dir = root.path().join(id);
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(
            dir.join("plugin.toml"),
            format!(
                "id = \"{id}\"\nname = \"{id}\"\nversion = \"1\"\napi = 1\npermissions = []\nwasm_base64 = \"AGFzbQ==\"\n"
            ),
        )
        .unwrap();
    };
    put("q7xk2mvp");
    let has_plugin =
        |cx: &mut TestAppContext, id: &str| cx.update(|cx| plugins::get(cx).plugin(id).is_some());
    let (window, view) = open(cx, win(1280., 1600.));
    open_section(cx, window, &view, CustomizeSection::Plugins);
    assert!(!has_plugin(cx, "q7xk2mvp"));

    click(cx, window, "plugin-folder-add");
    cx.simulate_path_prompt_response(|_| None);
    cx.run_until_parked();
    assert!(!has_plugin(cx, "q7xk2mvp"));

    click(cx, window, "plugin-folder-add");
    let chosen = root.path().to_path_buf();
    cx.simulate_path_prompt_response(move |_| Some(vec![chosen]));
    cx.run_until_parked();
    assert!(has_plugin(cx, "q7xk2mvp"));

    put("w5c8hz4n");
    assert!(!has_plugin(cx, "w5c8hz4n"));
    click(cx, window, "plugins-reload");
    assert!(has_plugin(cx, "w5c8hz4n"));
    assert!(found(cx, window, ("plugin", 1usize)));

    std::fs::remove_dir_all(root.path().join("q7xk2mvp")).unwrap();
    click(cx, window, "plugins-reload");
    assert!(!has_plugin(cx, "q7xk2mvp"));
    assert!(!found(cx, window, ("plugin", 1usize)));

    click(cx, window, "dialog-close");
    open_section(cx, window, &view, CustomizeSection::Plugins);
    assert!(found(cx, window, ("plugin", 0usize)));
    click(cx, window, ("plugin-folder-remove", 1usize));
    assert!(!has_plugin(cx, "w5c8hz4n"));
    assert!(!found(cx, window, ("plugin", 0usize)));
    assert!(root.path().join("w5c8hz4n/plugin.toml").is_file());
}

#[gpui_kit::test]
fn an_update_is_found_and_installed_after_a_failed_check_and_a_failed_install(
    cx: &mut TestAppContext,
) {
    use malakt_mahoz::state::CustomizeSection;
    use malakt_mahoz::update::{Error, Staged, Updater, Wanted};
    use std::sync::{Arc, Mutex};
    start(cx);
    let (window, view) = open(cx, win(1280., 1600.));
    let found_now: Arc<Mutex<Result<Option<Staged>, Error>>> =
        Arc::new(Mutex::new(Err(Error::Offline("q7xk2mvp".into()))));
    let install_fails = Arc::new(Mutex::new(true));
    let skipped = Arc::new(Mutex::new(Vec::new()));
    let (answer, fails, log) = (found_now.clone(), install_fails.clone(), skipped.clone());
    cx.update(|cx| {
        cx.set_global(Updater {
            available: true,
            check: Arc::new(move |wanted: Wanted| {
                log.lock().unwrap().push(wanted.skipped);
                answer.lock().unwrap().clone()
            }),
            install: Arc::new(move |_| {
                if *fails.lock().unwrap() {
                    Err("w5c8hz4n".to_owned())
                } else {
                    Ok(())
                }
            }),
        });
        malakt_mahoz::update::check_now(cx);
    });
    cx.run_until_parked();
    let failed = |cx: &mut TestAppContext| !told(cx, &view).is_empty();
    let acknowledge = |cx: &mut TestAppContext| {
        click(cx, window, "dialog-close");
        click(cx, window, "fault-close");
        assert!(told(cx, &view).is_empty());
        open_section(cx, window, &view, CustomizeSection::Update);
    };
    assert!(!failed(cx));

    open_section(cx, window, &view, CustomizeSection::Update);
    click(cx, window, "update-check");
    cx.run_until_parked();
    assert!(failed(cx));
    acknowledge(cx);

    *found_now.lock().unwrap() = Ok(None);
    click(cx, window, "update-check");
    cx.run_until_parked();
    assert!(!failed(cx));
    assert!(!has(cx, window, "update-restart"));

    let root = tempfile::tempdir().unwrap();
    *found_now.lock().unwrap() = Ok(Some(staged_update(root.path())));
    click(cx, window, "update-check");
    cx.run_until_parked();
    click(cx, window, "dialog-close");
    open_section(cx, window, &view, CustomizeSection::Update);
    let mut restart = cx.expect_restart();
    click(cx, window, "update-restart");
    wait_for_update_window(cx);
    assert!(update_window(cx).is_none());
    assert!(restart.try_recv().unwrap().is_none());
    assert!(failed(cx));
    assert!(!has(cx, window, "update-restart"));
    acknowledge(cx);

    *install_fails.lock().unwrap() = false;
    *found_now.lock().unwrap() = Ok(Some(staged_update(root.path())));
    click(cx, window, "update-check");
    cx.run_until_parked();
    assert_eq!(skipped.lock().unwrap().last().unwrap(), &None);
    assert!(!failed(cx));
    click(cx, window, "update-restart");
    wait_for_update_window(cx);
    assert!(restart.try_recv().unwrap().is_some());
}

#[gpui_kit::test]
fn attachments_added_one_after_another_stay_after_reopening_and_go_one_at_a_time(
    cx: &mut TestAppContext,
) {
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    let task = cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| s.add_task_in(None, "吾輩は猫である"))
                .unwrap()
        })
    });
    click(cx, window, "nav-all");
    click(cx, window, ("title", 0usize));
    let dir = tempfile::tempdir().unwrap();
    let names = ["q7xk2mvp.zip", "w3nq8tdz.zip", "h6pv9sne.zip"];
    let files = names.map(|name| {
        let path = dir.path().join(name);
        std::fs::write(&path, name).unwrap();
        path
    });
    let add = |cx: &mut TestAppContext, chosen: Vec<std::path::PathBuf>| {
        click(cx, window, "att-add");
        cx.simulate_path_prompt_response(move |_| Some(chosen));
        cx.run_until_parked();
    };
    let attached = |cx: &mut TestAppContext| -> Vec<String> {
        store(cx, |s| s.attachments(&task.id).unwrap())
            .into_iter()
            .map(|a| a.name)
            .collect()
    };
    let opens = |cx: &mut TestAppContext, at: usize, name: &str| {
        click(cx, window, ("att-open", at));
        let opened = cx.opened_paths().pop().expect("吾輩は猫である");
        assert_eq!(opened.file_name().unwrap(), name);
        assert_eq!(std::fs::read_to_string(opened).unwrap(), name);
    };
    let reopen = |cx: &mut TestAppContext| {
        click(cx, window, "close-panel");
        click(cx, window, ("title", 0usize));
    };

    add(cx, files[..2].to_vec());
    add(cx, files[2..].to_vec());
    assert_eq!(attached(cx), names);
    reopen(cx);
    for (at, name) in names.iter().enumerate() {
        opens(cx, at, name);
    }
    opens(cx, 0, names[0]);

    let saved = dir.path().join("m2vx8rjd.zip");
    click(cx, window, ("att-save", 2usize));
    cx.simulate_new_path_selection(|_| None);
    cx.run_until_parked();
    assert!(!saved.exists());
    for (at, name) in [(2usize, names[2]), (0, names[0])] {
        click(cx, window, ("att-save", at));
        let to = saved.clone();
        cx.simulate_new_path_selection(move |_| Some(to));
        cx.run_until_parked();
        assert_eq!(std::fs::read_to_string(&saved).unwrap(), name);
    }

    click(cx, window, ("att-del", 1usize));
    assert_eq!(attached(cx), [names[0], names[2]]);
    opens(cx, 1, names[2]);
    reopen(cx);
    add(cx, files[1..2].to_vec());
    assert_eq!(attached(cx), [names[0], names[2], names[1]]);
    opens(cx, 2, names[1]);
    assert!(files.iter().all(|f| f.is_file()));
    cx.update(|cx| assert!(view.read(cx).error.is_none()));
}

#[gpui_kit::test]
fn the_last_of_many_long_named_workspaces_and_tasks_is_reached_renamed_and_finished(
    cx: &mut TestAppContext,
) {
    start(cx);
    let long = "吾輩は猫である名前はまだ無い".repeat(4);
    let (window, view) = open(cx, win(1280., 600.));
    let ids = write_in(cx, &view, |s| {
        let mut ids = Vec::new();
        for n in 0..30 {
            ids.push(s.create_workspace(None, &format!("{long}{n}"))?.id);
        }
        for n in 0..30 {
            s.add_task_in(Some(&ids[29]), &format!("{long}{n}"))?;
        }
        Ok(ids)
    })
    .unwrap();
    ui(cx, window, |window, cx| {
        window.scroll(
            "nav-home",
            gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-5000.))),
            cx,
        )
    });
    ui(cx, window, |window, _| {
        let row = window.find(("ws", 29usize));
        assert!(row.visible());
        let row = row.bounds();
        let edge = window.find("sidebar-resize").bounds();
        assert!(row.right() <= edge.right(), "{row:?} {edge:?}");
        assert!(row.bottom() <= window.viewport_size().height, "{row:?}");
    });

    click(cx, window, ("ws", 29usize));
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.nav, Nav::Workspace(ids[29].clone()));
        assert_eq!(v.visible.len(), 30);
    });
    ui(cx, window, |window, cx| {
        window.scroll(
            ("title", 0usize),
            gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-5000.))),
            cx,
        )
    });
    ui(cx, window, |window, _| {
        let row = window.find(("row", 29usize));
        assert!(row.visible());
        let row = row.bounds();
        let title = window.find(("title", 29usize)).bounds();
        let screen = window.viewport_size();
        assert!(row.bottom() <= screen.height, "{row:?}");
        assert!(row.right() <= screen.width, "{row:?}");
        assert!(title.right() <= row.right(), "{title:?} {row:?}");
    });
    click(cx, window, ("title", 29usize));
    for _ in 0..60 {
        let mut seen = false;
        ui(cx, window, |window, _| {
            let panel = window.find("detail-panel").bounds();
            seen = window
                .try_find("to-completed")
                .is_some_and(|e| e.visible() && e.bounds().bottom() <= panel.bottom());
        });
        if seen {
            break;
        }
        ui(cx, window, |window, cx| {
            window.scroll(
                "detail-panel",
                gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-60.))),
                cx,
            )
        });
    }
    click(cx, window, "to-completed");
    click(cx, window, "close-panel");
    assert_eq!(tab_counts(cx, &view), (29, 1));

    right_click_on(cx, window, ("ws", 29usize));
    pick(cx, window, "名前を変更");
    input_and_press(cx, window, "q7xk2mvp", "enter");
    assert_eq!(
        store(cx, |s| s.workspaces().unwrap())
            .into_iter()
            .find(|w| w.id == ids[29])
            .unwrap()
            .name,
        "q7xk2mvp"
    );
    assert_eq!(tab_counts(cx, &view), (29, 1));

    let (_, again) = open(cx, win(1280., 600.));
    cx.update(|cx| {
        let v = again.read(cx);
        assert_eq!(v.workspaces.len(), 30);
        assert!(v
            .workspaces
            .iter()
            .any(|w| w.id == ids[29] && w.name == "q7xk2mvp"));
    });
}

#[gpui_kit::test]
fn the_last_of_more_due_notices_than_fit_is_scrolled_to_and_opens_its_task(
    cx: &mut TestAppContext,
) {
    start(cx);
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store.set_due_alert_hour(0).unwrap();
            let me = db.store.create_person("q7xk2mvp", true).unwrap();
            for n in 0..30 {
                let draft = malakt_core::TaskDraft {
                    title: format!("{}{n}", "吾輩は猫である名前はまだ無い".repeat(4)),
                    due: Some(malakt_core::view::today()),
                    assignee_ids: vec![me.id.clone()],
                    ..Default::default()
                };
                db.store.create_task(None, &draft).unwrap();
            }
        })
    });
    let (window, view) = open(cx, wide());
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(view.read(cx).unread_notices, 30));

    click(cx, window, "open-notices");
    ui(cx, window, |window, cx| {
        window.scroll(
            ("notice", 0usize),
            gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-5000.))),
            cx,
        )
    });
    ui(cx, window, |window, _| {
        let row = window.find(("notice", 29usize));
        assert!(row.visible());
        let row = row.bounds();
        let list = window.find("notices-list").bounds();
        assert!(row.right() <= list.right(), "{row:?} {list:?}");
        assert!(row.bottom() <= window.viewport_size().height, "{row:?}");
    });
    let task = cx
        .update(|cx| view.read(cx).notices[29].task_id.clone())
        .unwrap();
    click(cx, window, ("notice", 29usize));
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.modal, Modal::None);
        assert_eq!(v.panel.as_ref(), Some(&task));
    });

    click(cx, window, "close-panel");
    click(cx, window, "open-notices");
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.notices.len(), 30);
        assert_eq!(v.unread_notices, 0);
    });
}

#[gpui_kit::test]
fn a_title_changed_both_here_and_on_the_caldav_server_takes_the_server_one_and_says_so(
    cx: &mut TestAppContext,
) {
    start(cx);
    let (server, _secrets) = caldav(cx, None);
    let (window, view) = open(cx, win(1280., 2400.));
    cx.run_until_parked();
    synced_workspace(cx, window, &view);
    click_input_press(cx, window, "quick-add", "吾輩は猫", "enter");
    let_the_sync_settle(cx);
    let id = all_tasks(cx)[0].id.clone();
    let (href, ics) = server
        .lock()
        .objects
        .iter()
        .map(|(href, (_, ics))| (href.clone(), ics.clone()))
        .next()
        .unwrap();
    server.lock().edit(
        &href,
        &ics.replace("SUMMARY:吾輩は猫", "SUMMARY:名前はまだ"),
    );

    click(cx, window, ("title", 0usize));
    click(cx, window, "detail-title");
    ui(cx, window, |window, cx| {
        strike(window, "secondary-a", cx);
        type_text(window, "どこで生れた", cx);
        strike(window, "enter", cx);
    });
    let_the_sync_settle(cx);

    assert_eq!(shown_titles(cx, &view), titles(&["名前はまだ"]));
    cx.update(|cx| {
        let detail = view.read(cx).detail.as_ref().unwrap();
        assert_eq!(detail.task.title, "名前はまだ");
    });
    assert!(server_ics(&server, "名前はまだ").is_some());
    assert!(server_ics(&server, "どこで生れた").is_none());
    assert!(store(cx, |s| s.changes(&id).unwrap())
        .iter()
        .any(|c| c.old_value == "どこで生れた" && c.new_value == "名前はまだ"));
    assert_eq!(store(cx, |s| s.notices(10).unwrap()).len(), 1);
    assert!(found(cx, window, "fault-card"));
    click(cx, window, "fault-close");
    assert!(!found(cx, window, "fault-card"));
}

#[gpui_kit::test]
fn a_plugin_url_is_cancelled_and_an_added_folder_is_opened(cx: &mut TestAppContext) {
    use malakt_mahoz::plugin_net::Net;
    use malakt_mahoz::plugins;
    use malakt_mahoz::state::CustomizeSection;
    start(cx);
    let root = tempfile::tempdir().unwrap();
    let folders = serde_json::to_string(&[root.path().display().to_string()]).unwrap();
    change_store(cx, |s| {
        s.set_setting(plugins::SETTING_DEFAULT, Some("off"))?;
        s.set_setting(plugins::SETTING_DIRS, Some(&folders))
    });
    let asked = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = asked.clone();
    cx.update(|cx| {
        cx.set_global(Net(std::sync::Arc::new(move |_, _, _| {
            count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(malakt_plugins::Reply {
                status: 404,
                location: None,
                body: Vec::new(),
            })
        })))
    });
    let (window, view) = open(cx, win(1280., 1600.));
    open_section(cx, window, &view, CustomizeSection::Plugins);

    for _ in 0..2 {
        click(cx, window, "plugin-from-url");
        ui(cx, window, |window, cx| {
            tap(window, "plugin-url", cx);
            type_text(window, "https://q7xk2mvp.example/w5c8hz.toml", cx);
        });
        click(cx, window, "plugin-url-cancel");
        cx.run_until_parked();
        assert!(!found(cx, window, "plugin-url"));
    }
    assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 0);

    click(cx, window, ("plugin-folder-open", 1usize));
    assert_eq!(cx.opened_paths(), [root.path().to_path_buf()]);
}

#[gpui_kit::test]
fn an_app_icon_image_is_chosen_with_its_button(cx: &mut TestAppContext) {
    use malakt_mahoz::app_look::AppLook;
    start(cx);
    let (window, view) = open(cx, wide());
    open_settings_at(
        cx,
        window,
        &view,
        malakt_mahoz::state::CustomizeSection::App,
    );
    click(cx, window, "app-icon-open");
    let dir = tempfile::tempdir().unwrap();
    let text = dir.path().join("w5c8hz4n.txt");
    std::fs::write(&text, "吾輩は猫である。").unwrap();
    let picture = dir.path().join("q7xk2mvp.png");
    image::RgbaImage::from_pixel(64, 64, image::Rgba([10, 200, 30, 255]))
        .save(&picture)
        .unwrap();
    let choose = |cx: &mut TestAppContext, path: Option<std::path::PathBuf>| {
        click(cx, window, "app-icon-add-image");
        cx.simulate_path_prompt_response(move |_| path.map(|path| vec![path]));
        cx.run_until_parked();
    };

    choose(cx, None);
    assert_eq!(app_look(cx), AppLook::default());

    choose(cx, Some(text));
    assert_eq!(app_look(cx), AppLook::default());
    cx.update(|cx| assert!(view.read(cx).error.is_some()));

    choose(cx, Some(picture));
    let chosen = app_look(cx).icon.expect("追加した画像");
    assert!(malakt_core::icon::is_custom(&chosen));
    assert!(found(cx, window, ("app-icon-image", 0usize)));
}

#[gpui_kit::test]
fn every_choice_of_the_settings_stays_chosen_after_closing_them_and_after_a_restart(
    first: &mut TestAppContext,
    second: &mut TestAppContext,
) {
    use malakt_mahoz::state::CustomizeSection as Section;
    let choices: [(Section, &str, usize); 9] = [
        (Section::NewTask, "task-status", 1),
        (Section::NewTask, "task-priority", 1),
        (Section::NewTask, "task-due", 3),
        (Section::TaskDone, "task-all-done", 1),
        (Section::Stats, "stats-period", 2),
        (Section::Stats, "stats-week", 1),
        (Section::NewWorkspace, "workspace-first", 1),
        (Section::NoticeList, "notice-keep", 0),
        (Section::Display, "settings-arrange", 1),
    ];
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("q7xk2mvp.sqlite3");
    let launch = |cx: &mut TestAppContext| {
        cx.update(|cx| malakt_mahoz::init(Store::open(&path).unwrap(), cx));
        open(cx, win(1280., 1600.))
    };

    let (window, view) = launch(first);
    for (section, id, ix) in choices {
        open_section(first, window, &view, section);
        ui(first, window, |window, _| {
            assert_ne!(window.find((id, ix)).selected(), Some(true), "{id}");
        });
        click(first, window, (id, ix));
        click(first, window, "dialog-close");
        open_section(first, window, &view, section);
        ui(first, window, |window, _| {
            assert_eq!(window.find((id, ix)).selected(), Some(true), "{id}");
        });
        click(first, window, "dialog-close");
    }

    let (window, view) = launch(second);
    for (section, id, ix) in choices {
        open_section(second, window, &view, section);
        ui(second, window, |window, _| {
            assert_eq!(window.find((id, ix)).selected(), Some(true), "{id}");
        });
        click(second, window, "dialog-close");
    }
}

#[gpui_kit::test]
fn the_lock_screen_bot_switch_and_the_lock_menus_stay_set_after_a_restart(
    first: &mut TestAppContext,
    second: &mut TestAppContext,
) {
    use malakt_mahoz::state::CustomizeSection;
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("q7xk2mvp.sqlite3");
    lock::enable(&mut Store::open(&path).unwrap()).unwrap();
    let launch = |cx: &mut TestAppContext| {
        cx.update(|cx| malakt_mahoz::init(Store::open(&path).unwrap(), cx));
        let (window, view) = open(cx, win(1280., 1600.));
        passkey(cx, Ok(()));
        click(cx, window, "unlock");
        assert!(unlocked(cx));
        (window, view)
    };

    let (window, view) = launch(first);
    open_section(first, window, &view, CustomizeSection::Lock);
    let before = first.update(|cx| view.read(cx).lock_screen_bot(cx));
    click(first, window, "lock-bot-switch");
    click(first, window, "auto-lock");
    pick(first, window, "15 分");
    click(first, window, "locked-notices");
    pick(first, window, "タイトルを出さない");
    click(first, window, "dialog-close");

    let (window, view) = launch(second);
    open_section(second, window, &view, CustomizeSection::Lock);
    ui(second, window, |window, _| {
        assert_eq!(window.find("lock-bot-switch").checked(), Some(!before));
    });
    second.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.lock_screen_bot(cx), !before);
        assert_eq!(v.auto_lock(cx), Some(15));
        assert_eq!(v.locked_notices(cx), lock::LockedNotices::Hidden);
    });
}

#[gpui_kit::test]
fn a_task_moved_from_its_open_detail_takes_its_label_to_the_labels_of_the_other_workspace(
    cx: &mut TestAppContext,
) {
    start(cx);
    let (window, view) = open(cx, wide());
    let (src, dst, id) = write_in(cx, &view, |s| {
        let src = s.create_workspace(None, "q7xk2mvp")?.id;
        let dst = s.create_workspace(None, "w3hd8rtz")?.id;
        let labeled = |title: &str, category: &str| malakt_core::TaskDraft {
            title: title.into(),
            categories: vec![category.to_owned()],
            ..Default::default()
        };
        let id = s
            .create_task(Some(&src), &labeled("何でも薄暗い", "h5ta9wzs"))?
            .id;
        s.create_task(Some(&src), &labeled("ニャーニャー泣いていた", "k3vn8rtc"))?;
        s.create_task(Some(&dst), &labeled("ここで始めて", "p7ycm3xs"))?;
        Ok((src, dst, id))
    })
    .unwrap();
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(src.clone()), cx)));
    cx.run_until_parked();
    let sorted_categories = |cx: &mut TestAppContext| {
        let mut categories = cx.update(|cx| view.read(cx).categories.clone());
        categories.sort();
        categories
    };
    assert_eq!(sorted_categories(cx), ["h5ta9wzs", "k3vn8rtc"]);

    click(cx, window, ("title", 0usize));
    assert_eq!(
        cx.update(|cx| view.read(cx).panel.clone()),
        Some(id.clone())
    );
    click(cx, window, "move-task");
    click(cx, window, ("move-to", 1usize));
    assert_eq!(
        store(cx, |s| s.task(&id).unwrap().workspace_id),
        Some(dst.clone())
    );
    assert_eq!(
        cx.update(|cx| view.read(cx).panel.clone()),
        Some(id.clone())
    );
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(dst.clone()), cx)));
    cx.run_until_parked();
    assert_eq!(sorted_categories(cx), ["h5ta9wzs", "p7ycm3xs"]);
}

fn keeps_the_mention_list_inside_the_round_corners_here(cx: &mut TestAppContext, spot: TaskSpot) {
    use malakt_mahoz::theme::{self, Choice};
    let here = task_place(cx, spot);
    let cx = &mut here.cx(cx);
    let task = write_in(cx, &here.view, |s| {
        s.create_task(None, &malakt_core::TaskDraft::titled("食うという話で"))
    })
    .unwrap();
    open_detail_here(cx, &here, &task.id);
    write_comment_here(cx, &here, "我々を捕えて煮 @");
    reveal_composer_here(cx, &here);
    for choice in [Choice::Light, Choice::Dark] {
        ui(cx, here.window, |window, cx| {
            theme::set(choice, window, cx).unwrap()
        });
        round_corners_show_what_is_around(cx, here.window, &format!("{spot:?} {choice:?}"));
    }
}

every_task_place!(
    every_task_place_keeps_the_mention_list_inside_the_round_corners,
    keeps_the_mention_list_inside_the_round_corners_here
);
