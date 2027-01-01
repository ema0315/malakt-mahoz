mod common;

use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    point, px, size, AnyWindowHandle, AppContext, Bounds, Entity, Modifiers, MouseButton, Pixels,
    Point, TestAppContext, VisualTestContext,
};
use malakt_core::Store;
use malakt_mahoz::ws_drag::{Spot, Zone};
use malakt_mahoz::{db, MainView, Nav};

fn start(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<MainView>) {
    cx.update(|cx| malakt_mahoz::init(Store::open_in_memory().unwrap(), cx));
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let s = &mut db.store;
            let festival = s.create_workspace(None, "のは時").unwrap().id;
            s.create_workspace(Some(&festival), "こで").unwrap();
            s.create_workspace(None, "なかっ").unwrap();
            s.create_workspace(None, "れたか").unwrap();
        })
    });
    let scale = malakt_mahoz::UI_SCALE;
    let (window, view) = common::open(cx, size(px(1400. * scale), px(900. * scale)));
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.reload(cx);
            v.go(Nav::Home, cx)
        })
    });
    frame(cx, window);
    (window, view)
}

fn frame(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.update_window(window, |_, window, cx| window.render_frame(cx))
        .unwrap();
    cx.run_until_parked();
}

fn sidebar(cx: &mut TestAppContext, view: &Entity<MainView>) -> Vec<(String, usize)> {
    cx.update(|cx| {
        let v = view.read(cx);
        v.tree
            .iter()
            .map(|r| (v.workspaces[r.index].name.clone(), r.depth))
            .collect()
    })
}

fn row(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    view: &Entity<MainView>,
    name: &str,
) -> Bounds<Pixels> {
    let ix = sidebar(cx, view)
        .iter()
        .position(|(n, _)| n == name)
        .unwrap_or_else(|| panic!("「{name}」がない"));
    let mut bounds = None;
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        bounds = window.find_all(("ws", ix)).first().map(|e| e.bounds());
    })
    .unwrap();
    bounds.unwrap()
}

fn at(bounds: Bounds<Pixels>, frac: f32) -> Point<Pixels> {
    point(bounds.center().x, bounds.top() + bounds.size.height * frac)
}

fn press_and_move(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    from: Point<Pixels>,
    to: Point<Pixels>,
) -> VisualTestContext {
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    v.update(|window, cx| window.render_frame(cx));
    for step in 1..=4 {
        let t = step as f32 / 4.;
        let p = point(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t);
        v.simulate_mouse_move(p, MouseButton::Left, Modifiers::default());
        v.update(|window, cx| window.render_frame(cx));
    }
    v
}

fn names(list: &[(&str, usize)]) -> Vec<(String, usize)> {
    list.iter().map(|(n, d)| (n.to_string(), *d)).collect()
}

#[gpui_kit::test]
fn workspaces_are_nested_and_reordered_by_dragging(cx: &mut TestAppContext) {
    let (window, view) = start(cx);
    assert_eq!(
        sidebar(cx, &view),
        names(&[("のは時", 0), ("こで", 1), ("なかっ", 0), ("れたか", 0)])
    );

    let from = row(cx, window, &view, "れたか").center();
    let to = row(cx, window, &view, "なかっ").center();
    let mut v = press_and_move(cx, window, from, to);
    let over = cx.update(|cx| view.read(cx).ws_drag.clone().unwrap().over);
    let sports = cx.update(|cx| {
        view.read(cx)
            .workspaces
            .iter()
            .find(|w| w.name == "なかっ")
            .unwrap()
            .id
            .clone()
    });
    assert_eq!(over, Some(Spot::Row(sports.clone(), Zone::Into)));
    let carried = v.update(|_, cx| malakt_mahoz::far_drag::chip_in(window, cx));
    assert!(
        matches!(carried, Some((malakt_mahoz::far_drag::Carried::Workspace { name, .. }, at)) if name == "れたか" && at == to)
    );
    v.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    v.run_until_parked();
    assert_eq!(
        sidebar(cx, &view),
        names(&[("のは時", 0), ("こで", 1), ("なかっ", 0), ("れたか", 1)])
    );
    let nav = cx.update(|cx| view.read(cx).nav.clone());
    assert_eq!(nav, Nav::Home);

    let from = row(cx, window, &view, "こで").center();
    let to = at(row(cx, window, &view, "のは時"), 0.1);
    let mut v = press_and_move(cx, window, from, to);
    v.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    v.run_until_parked();
    assert_eq!(
        sidebar(cx, &view),
        names(&[("こで", 0), ("のは時", 0), ("なかっ", 0), ("れたか", 1)])
    );

    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.undo(false, cx);
        })
    });
    frame(cx, window);
    assert_eq!(
        sidebar(cx, &view),
        names(&[("のは時", 0), ("こで", 1), ("なかっ", 0), ("れたか", 1)])
    );
}

#[gpui_kit::test]
fn dragging_into_itself_or_cancelled_changes_nothing(cx: &mut TestAppContext) {
    let (window, view) = start(cx);
    let before = sidebar(cx, &view);

    let from = row(cx, window, &view, "のは時").center();
    let to = row(cx, window, &view, "こで").center();
    let mut v = press_and_move(cx, window, from, to);
    let over = cx.update(|cx| view.read(cx).ws_drag.clone().unwrap().over);
    assert_eq!(over, None);
    v.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    v.run_until_parked();
    assert_eq!(sidebar(cx, &view), before);

    let from = row(cx, window, &view, "なかっ").center();
    let to = row(cx, window, &view, "のは時").center();
    let mut v = press_and_move(cx, window, from, to);
    assert!(cx.update(|cx| view.read(cx).ws_drag.clone().unwrap().over.is_some()));
    v.update(|window, cx| window.press("escape", cx));
    v.run_until_parked();
    assert!(cx.update(|cx| view.read(cx).ws_drag.is_none()));
    v.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    v.run_until_parked();
    assert_eq!(sidebar(cx, &view), before);
}

#[gpui_kit::test]
fn holding_a_workspace_over_a_folded_one_opens_it(cx: &mut TestAppContext) {
    let (window, view) = start(cx);
    let folded = cx.update(|cx| {
        view.read(cx)
            .workspaces
            .iter()
            .find(|w| w.name == "のは時")
            .unwrap()
            .id
            .clone()
    });
    let id = folded.clone();
    cx.update(|cx| view.update(cx, |v, cx| v.toggle_collapsed(&id, cx)));
    frame(cx, window);
    assert_eq!(
        sidebar(cx, &view),
        names(&[("のは時", 0), ("なかっ", 0), ("れたか", 0)])
    );

    let from = row(cx, window, &view, "れたか").center();
    let to = row(cx, window, &view, "のは時").center();
    let mut v = press_and_move(cx, window, from, to);
    let over = cx.update(|cx| view.read(cx).ws_drag.clone().unwrap().over);
    assert_eq!(over, Some(Spot::Row(folded.clone(), Zone::Into)));
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(5));
    cx.run_until_parked();
    frame(cx, window);
    assert_eq!(
        sidebar(cx, &view),
        names(&[("のは時", 0), ("こで", 1), ("なかっ", 0), ("れたか", 0)])
    );
    v.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    v.run_until_parked();
    assert_eq!(
        sidebar(cx, &view),
        names(&[("のは時", 0), ("こで", 1), ("れたか", 1), ("なかっ", 0)])
    );
}

#[gpui_kit::test]
fn a_workspace_moved_into_another_shows_its_tasks_there_and_undo_brings_them_back(
    cx: &mut TestAppContext,
) {
    let (window, view) = start(cx);
    let (target, moved, task) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let s = &mut db.store;
            let target = s
                .workspaces()
                .unwrap()
                .into_iter()
                .find(|w| w.name == "なかっ")
                .unwrap()
                .id;
            let moved = s
                .workspaces()
                .unwrap()
                .into_iter()
                .find(|w| w.name == "れたか")
                .unwrap()
                .id;
            let task = s.add_task_in(Some(&moved), "ここで始めて人間").unwrap().id;
            (target, moved, task)
        })
    });
    frame(cx, window);

    let from = row(cx, window, &view, "れたか").center();
    let to = row(cx, window, &view, "なかっ").center();
    let mut v = press_and_move(cx, window, from, to);
    v.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    v.run_until_parked();
    assert_eq!(
        sidebar(cx, &view),
        names(&[("のは時", 0), ("こで", 1), ("なかっ", 0), ("れたか", 1)])
    );

    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(target.clone()), cx)));
    frame(cx, window);
    let folder = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let v = view.read(cx);
            v.rows
                .iter()
                .find_map(|r| match r {
                    malakt_core::view::ListRow::Folder {
                        workspace,
                        count,
                        open,
                        ..
                    } if v.workspaces[*workspace].id == moved => Some((*count, *open)),
                    _ => None,
                })
                .unwrap()
        })
    };
    assert_eq!(folder(cx), (1, false));
    let shown = |cx: &mut TestAppContext| -> Vec<String> {
        cx.update(|cx| {
            let v = view.read(cx);
            v.visible.iter().map(|&i| v.tasks[i].id.clone()).collect()
        })
    };
    assert!(shown(cx).is_empty());
    cx.update(|cx| view.update(cx, |v, cx| v.toggle_list_folder(&moved, cx)));
    frame(cx, window);
    assert_eq!(folder(cx), (1, true));
    assert_eq!(shown(cx), std::slice::from_ref(&task));

    let from = row(cx, window, &view, "れたか").center();
    let to = at(row(cx, window, &view, "のは時"), 0.1);
    let mut v = press_and_move(cx, window, from, to);
    v.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    v.run_until_parked();
    assert_eq!(
        sidebar(cx, &view),
        names(&[("れたか", 0), ("のは時", 0), ("こで", 1), ("なかっ", 0)])
    );
    let owner = cx.update(|cx| {
        db::shared(cx)
            .read(cx)
            .store
            .task(&task)
            .unwrap()
            .workspace_id
    });
    assert_eq!(owner.as_deref(), Some(moved.as_str()));

    cx.update(|cx| view.update(cx, |v, cx| v.undo(false, cx)));
    frame(cx, window);
    assert_eq!(
        sidebar(cx, &view),
        names(&[("のは時", 0), ("こで", 1), ("なかっ", 0), ("れたか", 1)])
    );
}

#[gpui_kit::test]
fn a_parent_workspace_dragged_along_with_its_child_keeps_the_order_folded_and_reopened(
    cx: &mut TestAppContext,
) {
    let (window, view) = start(cx);
    let parent = cx.update(|cx| {
        view.read(cx)
            .workspaces
            .iter()
            .find(|w| w.name == "のは時")
            .unwrap()
            .id
            .clone()
    });

    let from = row(cx, window, &view, "のは時").center();
    let to = at(row(cx, window, &view, "れたか"), 0.1);
    let mut v = press_and_move(cx, window, from, to);
    v.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    v.run_until_parked();
    assert_eq!(
        sidebar(cx, &view),
        names(&[("なかっ", 0), ("のは時", 0), ("こで", 1), ("れたか", 0)])
    );

    cx.update(|cx| view.update(cx, |v, cx| v.toggle_collapsed(&parent, cx)));
    frame(cx, window);
    assert_eq!(
        sidebar(cx, &view),
        names(&[("なかっ", 0), ("のは時", 0), ("れたか", 0)])
    );
    let from = row(cx, window, &view, "のは時").center();
    let to = at(row(cx, window, &view, "なかっ"), 0.1);
    let mut v = press_and_move(cx, window, from, to);
    v.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    v.run_until_parked();
    assert_eq!(
        sidebar(cx, &view),
        names(&[("のは時", 0), ("なかっ", 0), ("れたか", 0)])
    );

    cx.update(|cx| view.update(cx, |v, cx| v.toggle_collapsed(&parent, cx)));
    frame(cx, window);
    assert_eq!(
        sidebar(cx, &view),
        names(&[("のは時", 0), ("こで", 1), ("なかっ", 0), ("れたか", 0)])
    );
    cx.update(|cx| view.update(cx, |v, cx| v.reload(cx)));
    frame(cx, window);
    assert_eq!(
        sidebar(cx, &view),
        names(&[("のは時", 0), ("こで", 1), ("なかっ", 0), ("れたか", 0)])
    );
}

fn start_on_file(
    cx: &mut TestAppContext,
    path: &std::path::Path,
) -> (AnyWindowHandle, Entity<MainView>) {
    cx.update(|cx| malakt_mahoz::init(Store::open(path).unwrap(), cx));
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let s = &mut db.store;
            let festival = s.create_workspace(None, "吾輩は猫である").unwrap().id;
            s.create_workspace(Some(&festival), "どこで生れたか")
                .unwrap();
            s.create_workspace(None, "名前はまだ無い").unwrap();
            s.create_workspace(None, "とんと見当がつかぬ").unwrap();
        })
    });
    let scale = malakt_mahoz::UI_SCALE;
    let (window, view) = common::open(cx, size(px(1400. * scale), px(900. * scale)));
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.reload(cx);
            v.go(Nav::Home, cx)
        })
    });
    frame(cx, window);
    (window, view)
}

#[gpui_kit::test]
fn a_workspace_deleted_and_the_drop_target_renamed_from_another_store_is_not_moved_on_release(
    cx: &mut TestAppContext,
) {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("w8cz3kfe");
    let (window, view) = start_on_file(cx, &path);
    let mut other = Store::open(&path).unwrap();
    let from = row(cx, window, &view, "とんと見当がつかぬ").center();
    let to = row(cx, window, &view, "名前はまだ無い").center();
    let mut v = press_and_move(cx, window, from, to);
    assert!(cx.update(|cx| view.read(cx).ws_drag.is_some()));
    let all = other.workspaces().unwrap();
    let id = |name: &str| all.iter().find(|w| w.name == name).unwrap().id.clone();
    let (carried, target) = (id("とんと見当がつかぬ"), id("名前はまだ無い"));
    other.delete_workspace(&carried).unwrap();
    other.rename_workspace(&target, "q7xk2mvp").unwrap();
    cx.update(|cx| view.update(cx, |v, cx| v.reload(cx)));
    frame(cx, window);
    v.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    v.run_until_parked();
    frame(cx, window);
    assert_eq!(
        sidebar(cx, &view),
        names(&[
            ("吾輩は猫である", 0),
            ("どこで生れたか", 1),
            ("q7xk2mvp", 0)
        ])
    );
    cx.update(|cx| assert!(view.read(cx).ws_drag.is_none()));
    assert_eq!(other.workspaces().unwrap().len(), 3);
}

#[gpui_kit::test]
fn a_workspace_another_store_adds_after_a_move_stays_and_undo_only_returns_the_moved_one(
    cx: &mut TestAppContext,
) {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("q7xk2mvp");
    let (window, view) = start_on_file(cx, &path);
    let mut other = Store::open(&path).unwrap();
    let from = row(cx, window, &view, "とんと見当がつかぬ").center();
    let to = row(cx, window, &view, "名前はまだ無い").center();
    let mut v = press_and_move(cx, window, from, to);
    v.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    v.run_until_parked();
    assert_eq!(
        sidebar(cx, &view),
        names(&[
            ("吾輩は猫である", 0),
            ("どこで生れたか", 1),
            ("名前はまだ無い", 0),
            ("とんと見当がつかぬ", 1)
        ])
    );

    other.create_workspace(None, "w8cz3kfe").unwrap();
    cx.update(|cx| view.update(cx, |v, cx| v.reload(cx)));
    frame(cx, window);
    assert_eq!(
        sidebar(cx, &view),
        names(&[
            ("吾輩は猫である", 0),
            ("どこで生れたか", 1),
            ("名前はまだ無い", 0),
            ("とんと見当がつかぬ", 1),
            ("w8cz3kfe", 0)
        ])
    );

    cx.update(|cx| view.update(cx, |v, cx| v.undo(false, cx)));
    frame(cx, window);
    assert_eq!(
        sidebar(cx, &view),
        names(&[
            ("吾輩は猫である", 0),
            ("どこで生れたか", 1),
            ("名前はまだ無い", 0),
            ("とんと見当がつかぬ", 0),
            ("w8cz3kfe", 0)
        ])
    );
}
