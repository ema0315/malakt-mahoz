mod common;
use common::*;

use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    point, px, AnyWindowHandle, AppContext, ElementId, Entity, Modifiers, MouseButton, Pixels,
    Point, Size, TestAppContext, VisualTestContext,
};
use malakt_core::panes::Dir;
use malakt_core::{Scope, Store, Task, TaskFilter};
use malakt_mahoz::drag_ghost::{GhostOs, GhostView, Native, PAD};
use malakt_mahoz::far_drag::{chip_in, ghost_window, Carried};
use malakt_mahoz::state::DropTarget;
use malakt_mahoz::{ai, db, MainView, Nav};

struct Seed {
    festival: String,
    sports: String,
}

fn start(cx: &mut TestAppContext) -> Seed {
    cx.update(|cx| malakt_mahoz::init(Store::open_in_memory().unwrap(), cx));
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let s = &mut db.store;
            let festival = s.create_workspace(None, "のは時").unwrap().id;
            let sports = s.create_workspace(None, "なかっ").unwrap().id;
            for title in ["なかったただ", "浮いた時ばか", "ろしいとも思"] {
                s.add_task_in(Some(&festival), title).unwrap();
            }
            for title in ["前はまだ無い", "いう話であるし"] {
                s.add_task_in(Some(&sports), title).unwrap();
            }
            Seed { festival, sports }
        })
    })
}

fn open(
    cx: &mut TestAppContext,
    origin: Point<Pixels>,
    window_size: Size<Pixels>,
    nav: Nav,
) -> (AnyWindowHandle, Entity<MainView>) {
    let (window, view) = common::open_at(cx, origin, window_size);
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.reload(cx);
            v.go(nav, cx)
        })
    });
    ui(cx, window, |_, _| {});
    (window, view)
}

fn all_tasks(cx: &mut TestAppContext) -> Vec<Task> {
    store(cx, |s| s.tasks(Scope::All, &TaskFilter::default()).unwrap())
}

fn task(cx: &mut TestAppContext, title: &str) -> Task {
    all_tasks(cx)
        .into_iter()
        .find(|t| t.title == title)
        .unwrap_or_else(|| panic!("「{title}」がない"))
}

fn titles(cx: &mut TestAppContext, view: &Entity<MainView>) -> Vec<String> {
    cx.update(|cx| {
        let v = view.read(cx);
        v.visible
            .iter()
            .map(|&i| v.tasks[i].title.clone())
            .collect()
    })
}

fn centers(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    id: impl Into<ElementId>,
) -> Vec<Point<Pixels>> {
    let mut at = Vec::new();
    ui(cx, window, |window, _| {
        at = window
            .find_all(id)
            .iter()
            .map(|e| e.bounds().center())
            .collect()
    });
    at.sort_by(|a, b| a.x.partial_cmp(&b.x).unwrap());
    at
}

fn center(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    id: impl Into<ElementId>,
) -> Point<Pixels> {
    centers(cx, window, id)[0]
}

fn blank(cx: &mut TestAppContext, window: AnyWindowHandle) -> Point<Pixels> {
    let fab = center(cx, window, "fab-new-task");
    point(fab.x - px(200.), fab.y)
}

fn drag(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    from: Point<Pixels>,
    to: Point<Pixels>,
    drop: bool,
) {
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    v.update(|window, cx| window.render_frame(cx));
    for step in 1..=4 {
        let t = step as f32 / 4.;
        let at = point(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t);
        v.simulate_mouse_move(at, MouseButton::Left, Modifiers::default());
        v.update(|window, cx| window.render_frame(cx));
    }
    if drop {
        v.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    }
    v.run_until_parked();
}

#[gpui_kit::test]
fn rows_are_dragged_while_the_detail_is_open(cx: &mut TestAppContext) {
    let seed = start(cx);
    let (window, view) = open(
        cx,
        Point::default(),
        win(1600., 1000.),
        Nav::Workspace(seed.festival.clone()),
    );
    let before = titles(cx, &view);
    assert_eq!(before.len(), 3);
    click(cx, window, ("title", 0usize));
    let opened = cx.update(|cx| view.read(cx).panel.clone());
    assert!(opened.is_some());

    let from = center(cx, window, ("title", 0usize));
    let third = center(cx, window, ("title", 2usize));
    let panel = center(cx, window, "detail-panel");
    drag(cx, window, from, third, false);
    cx.update(|cx| {
        let d = view.read(cx).task_drag.clone().unwrap();
        assert_eq!(d.over.map(|(t, _)| t), Some(DropTarget::Row(2)));
    });
    {
        let mut v = VisualTestContext::from_window(window, cx);
        v.simulate_mouse_move(panel, MouseButton::Left, Modifiers::default());
        v.update(|window, cx| window.render_frame(cx));
    }
    cx.update(|cx| {
        let d = view.read(cx).task_drag.clone().unwrap();
        assert_eq!(d.at, panel);
        assert_eq!(d.over, None);
    });
    {
        let mut v = VisualTestContext::from_window(window, cx);
        v.simulate_mouse_up(panel, MouseButton::Left, Modifiers::default());
        v.run_until_parked();
    }
    cx.update(|cx| assert!(view.read(cx).task_drag.is_none()));
    assert_eq!(titles(cx, &view), before);

    let from = center(cx, window, ("title", 0usize));
    let third = center(cx, window, ("title", 2usize));
    drag(cx, window, from, third, true);
    assert_eq!(
        titles(cx, &view),
        [before[1].clone(), before[2].clone(), before[0].clone()]
    );
    cx.update(|cx| {
        let v = view.read(cx);
        assert!(v.task_drag.is_none());
        assert_eq!(v.panel, opened);
    });

    let from = center(cx, window, ("title", 0usize));
    let to = center(cx, window, ("ws", 1usize));
    drag(cx, window, from, to, true);
    assert_eq!(
        task(cx, &before[1]).workspace_id.as_deref(),
        Some(seed.sports.as_str())
    );
}

#[gpui_kit::test]
fn tasks_are_dragged_to_another_window(cx: &mut TestAppContext) {
    let seed = start(cx);
    let size = win(1200., 800.);
    let (left, from_view) = open(
        cx,
        Point::default(),
        size,
        Nav::Workspace(seed.festival.clone()),
    );
    let origin = point(size.width + px(40.), px(60.));
    let (right, to_view) = open(cx, origin, size, Nav::Workspace(seed.sports.clone()));
    let across = |at: Point<Pixels>| at + origin;

    let from = center(cx, left, ("title", 0usize));
    let row = center(cx, right, ("title", 0usize));
    drag(cx, left, from, across(row), false);
    cx.update(|cx| {
        let d = to_view.read(cx).task_drop.clone().unwrap();
        assert_eq!(d.title.as_ref(), "なかったただ");
        assert_eq!(d.over, Some(DropTarget::Row(0)));
        assert!(from_view
            .read(cx)
            .task_drag
            .as_ref()
            .unwrap()
            .over_view
            .is_some());
    });
    {
        let mut v = VisualTestContext::from_window(left, cx);
        v.simulate_mouse_up(across(row), MouseButton::Left, Modifiers::default());
        v.run_until_parked();
    }
    assert_eq!(
        task(cx, "なかったただ").workspace_id.as_deref(),
        Some(seed.sports.as_str())
    );
    assert_eq!(
        titles(cx, &to_view),
        ["なかったただ", "前はまだ無い", "いう話であるし"]
    );
    assert_eq!(titles(cx, &from_view), ["浮いた時ばか", "ろしいとも思"]);
    cx.update(|cx| {
        assert!(from_view.read(cx).task_drag.is_none());
        let to = to_view.read(cx);
        assert!(to.task_drop.is_none());
        assert!(to.panel.is_none());
    });

    let from = center(cx, left, ("title", 0usize));
    let blank = blank(cx, right);
    drag(cx, left, from, across(blank), true);
    assert_eq!(
        task(cx, "浮いた時ばか").workspace_id.as_deref(),
        Some(seed.sports.as_str())
    );
    assert_eq!(titles(cx, &from_view), ["ろしいとも思"]);

    let from = center(cx, right, ("title", 0usize));
    let moving = titles(cx, &to_view)[0].clone();
    let back = center(cx, left, ("ws", 0usize));
    drag(cx, right, from, back - origin, true);
    assert_eq!(
        task(cx, &moving).workspace_id.as_deref(),
        Some(seed.festival.as_str())
    );

    let tasks = all_tasks(cx);
    let from = center(cx, left, ("title", 0usize));
    drag(cx, left, from, point(px(-500.), px(-500.)), true);
    let after = all_tasks(cx);
    assert_eq!(
        tasks
            .iter()
            .map(|t| (&t.id, &t.workspace_id))
            .collect::<Vec<_>>(),
        after
            .iter()
            .map(|t| (&t.id, &t.workspace_id))
            .collect::<Vec<_>>()
    );
    cx.update(|cx| {
        assert!(from_view.read(cx).task_drag.is_none());
        assert!(to_view.read(cx).task_drop.is_none());
    });

    click(cx, right, ("title", 0usize));
    let panel = center(cx, right, "detail-panel");
    let moving = titles(cx, &from_view)[0].clone();
    let from = center(cx, left, ("title", 0usize));
    drag(cx, left, from, across(panel), true);
    assert_eq!(
        task(cx, &moving).workspace_id.as_deref(),
        Some(seed.festival.as_str())
    );
    let from = center(cx, left, ("title", 0usize));
    let row = center(cx, right, ("title", 0usize));
    drag(cx, left, from, across(row), true);
    assert_eq!(
        task(cx, &moving).workspace_id.as_deref(),
        Some(seed.sports.as_str())
    );
}

#[gpui_kit::test]
fn the_carried_task_is_drawn_in_every_window_it_reaches(cx: &mut TestAppContext) {
    let seed = start(cx);
    let size = win(1200., 800.);
    let (left, _) = open(
        cx,
        Point::default(),
        size,
        Nav::Workspace(seed.festival.clone()),
    );
    let origin = point(size.width + px(40.), px(60.));
    let (right, _) = open(cx, origin, size, Nav::Workspace(seed.sports.clone()));
    let shown = |cx: &mut TestAppContext, window| cx.update(|cx| chip_in(window, cx));
    let title = |shown: Option<(Carried, Point<Pixels>)>| match shown {
        Some((Carried::Task { title, .. }, at)) => Some((title, at)),
        _ => None,
    };

    let from = center(cx, left, ("title", 0usize));
    let near = from + point(px(40.), px(0.));
    drag(cx, left, from, near, false);
    assert_eq!(
        title(shown(cx, left)),
        Some(("なかったただ".to_owned(), near))
    );
    assert_eq!(shown(cx, right), None);

    let edge = point(size.width - px(20.), px(300.));
    drag(cx, left, from, edge, false);
    assert_eq!(
        title(shown(cx, left)),
        Some(("なかったただ".to_owned(), edge))
    );
    assert_eq!(
        title(shown(cx, right)),
        Some(("なかったただ".to_owned(), edge - origin))
    );

    let row = center(cx, right, ("title", 0usize));
    drag(cx, left, edge, row + origin, false);
    assert_eq!(shown(cx, left), None);
    assert_eq!(
        title(shown(cx, right)),
        Some(("なかったただ".to_owned(), row))
    );

    {
        let mut v = VisualTestContext::from_window(left, cx);
        v.simulate_mouse_up(row + origin, MouseButton::Left, Modifiers::default());
        v.run_until_parked();
    }
    assert_eq!(shown(cx, left), None);
    assert_eq!(shown(cx, right), None);
}

thread_local! {
    static PLACED: std::cell::RefCell<Vec<(Native, Native, Point<Pixels>)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

fn fake_native(window: &gpui_kit::Window) -> Option<Native> {
    Some(Native::Fake(window.window_handle().window_id().as_u64()))
}

fn fake_place(ghost: Native, source: Native, at: Point<Pixels>, _: f32) {
    PLACED.with(|placed| placed.borrow_mut().push((ghost, source, at)));
}

fn carry_in_a_fake_os_window(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(GhostOs {
            native: fake_native,
            prepare: |_| {},
            place: fake_place,
        })
    });
}

fn carried_in_the_os_window(cx: &mut TestAppContext) -> Option<(AnyWindowHandle, Carried)> {
    cx.update(|cx| {
        let window = ghost_window(cx)?;
        let root = window.downcast::<gpui_kit::base::Root>()?;
        let view = root
            .read(cx)
            .ok()?
            .view()
            .clone()
            .downcast::<GhostView>()
            .ok()?;
        Some((window, view.read(cx).carried().clone()))
    })
}

#[gpui_kit::test]
fn the_carried_item_follows_the_pointer_in_its_own_os_window(cx: &mut TestAppContext) {
    let seed = start(cx);
    carry_in_a_fake_os_window(cx);
    let size = win(1200., 800.);
    let (left, from_view) = open(
        cx,
        Point::default(),
        size,
        Nav::Workspace(seed.festival.clone()),
    );
    let origin = point(size.width + px(40.), px(60.));
    let (right, to_view) = open(cx, origin, size, Nav::Workspace(seed.sports.clone()));
    let windows = cx.update(|cx| cx.windows().len());
    let source = Native::Fake(left.window_id().as_u64());
    let corner = |at: Point<Pixels>| at + point(px(10. - PAD), px(10. - PAD));

    let from = center(cx, left, ("title", 0usize));
    let desk = point(size.width + px(20.), px(300.));
    drag(cx, left, from, desk, false);
    let (ghost, carried) = carried_in_the_os_window(cx).expect("のは時");
    assert!(matches!(carried, Carried::Task { title, .. } if title == "なかったただ"));
    assert_eq!(cx.update(|cx| cx.windows().len()), windows + 1);
    assert_eq!(
        PLACED.with(|placed| placed.borrow().last().copied()),
        Some((
            Native::Fake(ghost.window_id().as_u64()),
            source,
            corner(desk)
        ))
    );
    assert_eq!(cx.update(|cx| chip_in(left, cx)), None);
    assert_eq!(cx.update(|cx| chip_in(right, cx)), None);

    let row = center(cx, right, ("title", 0usize));
    drag(cx, left, desk, row + origin, true);
    assert_eq!(
        PLACED.with(|placed| placed.borrow().last().copied()),
        Some((
            Native::Fake(ghost.window_id().as_u64()),
            source,
            corner(row + origin)
        ))
    );
    cx.run_until_parked();
    assert!(carried_in_the_os_window(cx).is_none());
    assert_eq!(cx.update(|cx| cx.windows().len()), windows);
    assert_eq!(
        titles(cx, &to_view),
        ["なかったただ", "前はまだ無い", "いう話であるし"]
    );
    assert_eq!(titles(cx, &from_view), ["浮いた時ばか", "ろしいとも思"]);

    let ws = cx.update(|cx| {
        let v = from_view.read(cx);
        v.tree
            .iter()
            .position(|r| v.workspaces[r.index].id == seed.sports)
            .unwrap()
    });
    let from = center(cx, left, ("ws", ws));
    drag(cx, left, from, desk, false);
    let (_, carried) = carried_in_the_os_window(cx).expect("のは時");
    assert!(matches!(carried, Carried::Workspace { name, .. } if name == "なかっ"));
    {
        let mut v = VisualTestContext::from_window(left, cx);
        v.simulate_mouse_up(desk, MouseButton::Left, Modifiers::default());
        v.run_until_parked();
    }
    cx.run_until_parked();
    assert!(carried_in_the_os_window(cx).is_none());
}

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
    cx.simulate_window_scale(window, 1.);
    cx.run_until_parked();
    ui(cx, window, |_, _| {});
}

fn the_carried_chips_keep_inside_their_round_corners(
    cx: &mut TestAppContext,
    os_window: bool,
    kinds: &[&str],
) {
    use malakt_core::panes::Action;
    use malakt_mahoz::theme::{self, Choice};
    let seed = start(cx);
    if os_window {
        carry_in_a_fake_os_window(cx);
    }
    let size = win(1200., 900.);
    let (left, from_view) = open(
        cx,
        Point::default(),
        size,
        Nav::Workspace(seed.festival.clone()),
    );
    let origin = point(size.width + px(40.), px(60.));
    let (right, _) = open(cx, origin, size, Nav::Workspace(seed.sports.clone()));
    cx.update(|cx| {
        left.update(cx, |_, window, cx| {
            from_view.update(cx, |v, cx| {
                v.pane_action(Action::Tab, window, cx);
                v.pane_pick = None;
            })
        })
        .unwrap()
    });
    cx.update(|cx| from_view.update(cx, |v, cx| v.go(Nav::Workspace(seed.festival.clone()), cx)));
    ui(cx, left, |_, _| {});
    let ws = cx.update(|cx| {
        let v = from_view.read(cx);
        v.tree
            .iter()
            .position(|r| v.workspaces[r.index].id == seed.sports)
            .unwrap()
    });
    let over = center(cx, right, ("title", 0usize)) + origin;
    let grips = [
        ("task", center(cx, left, ("title", 0usize))),
        ("workspace", center(cx, left, ("ws", ws))),
        ("tab", center(cx, left, ("pane-tab", 1usize))),
    ];
    for (kind, from) in grips.into_iter().filter(|(kind, _)| kinds.contains(kind)) {
        drag(cx, left, from, over, false);
        let drawn = match os_window {
            true => carried_in_the_os_window(cx).expect(kind).0,
            false => {
                assert!(cx.update(|cx| chip_in(right, cx)).is_some(), "{kind}");
                right
            }
        };
        for choice in [Choice::Light, Choice::Dark] {
            ui(cx, drawn, |window, cx| {
                theme::set(choice, window, cx).unwrap()
            });
            round_corners_show_what_is_around(cx, drawn, &format!("{kind} {choice:?}"));
        }
        {
            let mut v = VisualTestContext::from_window(left, cx);
            v.simulate_mouse_move(from, MouseButton::Left, Modifiers::default());
            v.simulate_mouse_up(from, MouseButton::Left, Modifiers::default());
            v.run_until_parked();
        }
        cx.run_until_parked();
        assert!(carried_in_the_os_window(cx).is_none(), "{kind}");
        assert_eq!(cx.update(|cx| chip_in(right, cx)), None, "{kind}");
        ui(cx, left, |_, _| {});
        ui(cx, right, |_, _| {});
    }
}

#[gpui_kit::test]
fn the_carried_chip_keeps_inside_its_round_corners_in_its_own_os_window(cx: &mut TestAppContext) {
    the_carried_chips_keep_inside_their_round_corners(cx, true, &["task", "workspace", "tab"]);
}

#[gpui_kit::test]
fn the_carried_task_keeps_inside_its_round_corners_in_the_other_window(cx: &mut TestAppContext) {
    the_carried_chips_keep_inside_their_round_corners(cx, false, &["task"]);
}

#[gpui_kit::test]
fn the_carried_workspace_keeps_inside_its_round_corners_in_the_other_window(
    cx: &mut TestAppContext,
) {
    the_carried_chips_keep_inside_their_round_corners(cx, false, &["workspace"]);
}

#[gpui_kit::test]
fn the_carried_tab_keeps_inside_its_round_corners_in_the_other_window(cx: &mut TestAppContext) {
    the_carried_chips_keep_inside_their_round_corners(cx, false, &["tab"]);
}

#[gpui_kit::test]
fn pane_tabs_are_dropped_on_another_window_under_the_os_window(cx: &mut TestAppContext) {
    use malakt_core::panes::Action;
    start(cx);
    carry_in_a_fake_os_window(cx);
    let (left, from_view) = open(cx, Point::default(), win(1200., 900.), Nav::Home);
    let far = point(px(2600.), px(40.));
    let (right, to_view) = open(cx, far, win(1200., 900.), Nav::Home);
    let act =
        |cx: &mut TestAppContext, window: AnyWindowHandle, view: &Entity<MainView>, action| {
            cx.update(|cx| {
                window
                    .update(cx, |_, window, cx| {
                        view.update(cx, |v, cx| {
                            v.pane_action(action, window, cx);
                            v.pane_pick = None;
                        })
                    })
                    .unwrap()
            });
            ui(cx, window, |_, _| {});
        };
    act(cx, left, &from_view, Action::Split(Dir::Right));
    act(cx, left, &from_view, Action::Tab);
    cx.update(|cx| from_view.update(cx, |v, cx| v.go(Nav::All, cx)));
    ui(cx, left, |_, _| {});
    act(cx, right, &to_view, Action::Split(Dir::Right));
    let windows = cx.update(|cx| cx.windows().len());
    let panes = cx.update(|cx| to_view.read(cx).layout.panes().len());

    let from = center(cx, left, ("pane-tab", 2usize));
    let over = center(cx, right, ("pane", 1usize));
    drag(cx, left, from, over + far, false);
    let (_, carried) = carried_in_the_os_window(cx).expect("のは時");
    assert_eq!(
        carried,
        Carried::Tab {
            name: "すべてのタスク".into()
        }
    );
    cx.update(|cx| {
        let (name, at, _) = to_view.read(cx).tab_guest.clone().expect("の掌に載せら");
        assert_eq!((name.as_ref(), at), ("すべてのタスク", over));
    });
    {
        let mut v = VisualTestContext::from_window(left, cx);
        v.simulate_mouse_up(over + far, MouseButton::Left, Modifiers::default());
        v.run_until_parked();
    }
    cx.run_until_parked();
    assert!(carried_in_the_os_window(cx).is_none());
    assert_eq!(cx.update(|cx| cx.windows().len()), windows);
    assert_eq!(
        cx.update(|cx| to_view.read(cx).layout.panes().len()),
        panes + 1
    );
}

#[gpui_kit::test]
fn tasks_are_dragged_to_another_pane(cx: &mut TestAppContext) {
    let seed = start(cx);
    let (window, view) = open(
        cx,
        Point::default(),
        win(1900., 1000.),
        Nav::Workspace(seed.festival.clone()),
    );
    let pane = cx.update(|cx| {
        window
            .update(cx, |_, window, cx| {
                view.update(cx, |v, cx| {
                    let id = v.split_pane(Dir::Right, window, cx);
                    v.children[&id].clone()
                })
            })
            .unwrap()
    });
    cx.update(|cx| pane.update(cx, |v, cx| v.go(Nav::Workspace(seed.sports.clone()), cx)));
    ui(cx, window, |_, _| {});
    assert_eq!(titles(cx, &pane), ["前はまだ無い", "いう話であるし"]);

    let rows = centers(cx, window, ("title", 1usize));
    assert_eq!(rows.len(), 2);
    let from = centers(cx, window, ("title", 0usize))[0];
    drag(cx, window, from, rows[1], false);
    cx.update(|cx| {
        let d = pane.read(cx).task_drop.clone().unwrap();
        assert_eq!(d.over, Some(DropTarget::Row(1)));
    });
    {
        let mut v = VisualTestContext::from_window(window, cx);
        v.simulate_mouse_up(rows[1], MouseButton::Left, Modifiers::default());
        v.run_until_parked();
    }
    assert_eq!(
        titles(cx, &pane),
        ["前はまだ無い", "なかったただ", "いう話であるし"]
    );
    assert_eq!(
        task(cx, "なかったただ").workspace_id.as_deref(),
        Some(seed.sports.as_str())
    );
    assert_eq!(titles(cx, &view), ["浮いた時ばか", "ろしいとも思"]);

    let from = centers(cx, window, ("title", 1usize))[1];
    let to = centers(cx, window, ("title", 0usize))[0];
    drag(cx, window, from, to, true);
    assert_eq!(
        titles(cx, &view),
        ["なかったただ", "浮いた時ばか", "ろしいとも思"]
    );
    cx.update(|cx| {
        assert!(pane.read(cx).task_drag.is_none());
        assert!(view.read(cx).task_drop.is_none());
    });
}

#[gpui_kit::test]
fn the_row_menu_copies_and_pastes(cx: &mut TestAppContext) {
    let seed = start(cx);
    let size = win(1200., 800.);
    let (left, from_view) = open(
        cx,
        Point::default(),
        size,
        Nav::Workspace(seed.festival.clone()),
    );
    let (right, to_view) = open(
        cx,
        point(size.width, px(0.)),
        size,
        Nav::Workspace(seed.sports.clone()),
    );
    let pick = |cx: &mut TestAppContext, window: AnyWindowHandle, at: Point<Pixels>, nth: usize| {
        {
            let mut v = VisualTestContext::from_window(window, cx);
            v.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
            v.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
            v.run_until_parked();
        }
        for _ in 0..=nth {
            press(cx, window, "down");
        }
        press(cx, window, "enter");
    };
    let clipboard = |cx: &mut TestAppContext| {
        cx.update(|cx| cx.read_from_clipboard().and_then(|item| item.text()))
    };

    let empty = blank(cx, right);
    pick(cx, right, empty, 0);
    assert_eq!(all_tasks(cx).len(), 5);

    let second = center(cx, left, ("title", 1usize));
    pick(cx, left, second, 2);
    let copied = task(cx, "浮いた時ばか");
    assert_eq!(clipboard(cx), Some(malakt_core::tasklink::url(&copied.id)));

    pick(cx, right, empty, 0);
    let made: Vec<Task> = all_tasks(cx)
        .into_iter()
        .filter(|t| t.title == "浮いた時ばか")
        .collect();
    assert_eq!(made.len(), 2);
    assert!(made
        .iter()
        .any(|t| t.workspace_id.as_deref() == Some(seed.sports.as_str())));
    assert!(made
        .iter()
        .any(|t| t.workspace_id.as_deref() == Some(seed.festival.as_str())));
    assert_eq!(titles(cx, &to_view).len(), 3);

    let first = center(cx, left, ("title", 0usize));
    pick(cx, left, first, 3);
    assert_eq!(titles(cx, &from_view).len(), 4);

    cx.update(|cx| {
        from_view.update(cx, |v, cx| {
            let ids: Vec<_> = v.visible.iter().map(|&i| v.tasks[i].id.clone()).collect();
            v.selected.extend(ids.into_iter().take(2));
            cx.notify();
        })
    });
    let first = center(cx, left, ("title", 0usize));
    pick(cx, left, first, 2);
    assert_eq!(clipboard(cx).unwrap().lines().count(), 2);
}

#[gpui_kit::test]
fn pane_tabs_are_dragged(cx: &mut TestAppContext) {
    use malakt_core::panes::Action;
    start(cx);
    let (window, view) = open(cx, Point::default(), win(1600., 1000.), Nav::Home);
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
    let tabs = |cx: &mut TestAppContext, id: u32| cx.update(|cx| view.read(cx).layout.tabs(id));
    act(cx, Action::Split(Dir::Right));
    act(cx, Action::Tab);
    act(cx, Action::Tab);
    assert_eq!(tabs(cx, 1), [1, 2, 3]);
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::All, cx)));
    ui(cx, window, |_, _| {});

    let at = center(cx, window, ("pane-tab", 3usize));
    drag(cx, window, at, at, true);
    ui(cx, window, |_, _| {});
    assert_eq!(tabs(cx, 1), [1, 2, 3]);

    let from = center(cx, window, ("pane-tab", 3usize));
    let to = center(cx, window, ("pane-tab", 1usize));
    drag(cx, window, from, to, true);
    ui(cx, window, |_, _| {});
    assert_eq!(tabs(cx, 1), [3, 1, 2]);
    assert_eq!(cx.update(|cx| view.read(cx).layout.focus()), 3);
    let from = center(cx, window, ("pane-tab", 3usize));
    let to = center(cx, window, ("pane-tab", 2usize));
    drag(cx, window, from, to, true);
    ui(cx, window, |_, _| {});
    assert_eq!(tabs(cx, 1), [1, 2, 3]);

    let from = center(cx, window, ("pane-tab", 3usize));
    let to = center(cx, window, ("pane", 0usize));
    drag(cx, window, from, to, true);
    ui(cx, window, |_, _| {});
    assert_eq!(tabs(cx, 0), [0, 3]);
    assert_eq!(tabs(cx, 1), [1, 2]);
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.children[&3].read(cx).nav, Nav::All);
        assert_eq!(v.layout.focus(), 3);
        assert!(v.tab_drag.is_none());
    });
    let saved = cx.update(|cx| view.read(cx).session_state(cx));
    assert_eq!(
        saved.layout.as_deref(),
        Some("h(0.5000,t(1,0,3),t(1,1,2))@3")
    );

    let windows = cx.update(|cx| cx.windows().len());
    let from = center(cx, window, ("pane-tab", 3usize));
    drag(cx, window, from, point(px(-80.), px(-80.)), true);
    cx.run_until_parked();
    ui(cx, window, |_, _| {});
    assert_eq!(cx.update(|cx| cx.windows().len()), windows + 1);
    assert_eq!(cx.update(|cx| view.read(cx).layout.panes()), [0, 1, 2]);
    assert!(tabs(cx, 0).is_empty());
    let moved = cx.update(|cx| {
        cx.windows()
            .into_iter()
            .filter(|w| *w != window)
            .filter_map(|w| w.downcast::<gpui_kit::base::Root>())
            .filter_map(|w| {
                let root = w.read(cx).ok()?;
                root.view().clone().downcast::<MainView>().ok()
            })
            .map(|v| v.read(cx).nav.clone())
            .collect::<Vec<_>>()
    });
    assert_eq!(moved, [Nav::All]);
}

#[gpui_kit::test]
fn pane_tabs_are_dropped_on_another_window(cx: &mut TestAppContext) {
    use malakt_core::panes::Action;
    start(cx);
    let (left, from_view) = open(cx, Point::default(), win(1200., 900.), Nav::Home);
    let far = point(px(2600.), px(40.));
    let (right, to_view) = open(cx, far, win(1200., 900.), Nav::Home);
    let act =
        |cx: &mut TestAppContext, window: AnyWindowHandle, view: &Entity<MainView>, action| {
            cx.update(|cx| {
                window
                    .update(cx, |_, window, cx| {
                        view.update(cx, |v, cx| {
                            v.pane_action(action, window, cx);
                            v.pane_pick = None;
                        })
                    })
                    .unwrap()
            });
            ui(cx, window, |_, _| {});
        };
    act(cx, left, &from_view, Action::Split(Dir::Right));
    act(cx, left, &from_view, Action::Tab);
    cx.update(|cx| from_view.update(cx, |v, cx| v.go(Nav::All, cx)));
    ui(cx, left, |_, _| {});
    assert_eq!(cx.update(|cx| from_view.read(cx).layout.tabs(1)), [1, 2]);
    act(cx, right, &to_view, Action::Split(Dir::Right));
    let windows = cx.update(|cx| cx.windows().len());

    let from = center(cx, left, ("pane-tab", 2usize));
    let over = center(cx, right, ("pane", 1usize));
    drag(cx, left, from, over + far, false);
    cx.update(|cx| {
        let (name, at, pane) = to_view.read(cx).tab_guest.clone().expect("の掌に載せら");
        assert_eq!(name.as_ref(), "すべてのタスク");
        assert_eq!((at, pane), (over, Some(1)));
        assert_eq!(
            chip_in(right, cx),
            Some((
                Carried::Tab {
                    name: "すべてのタスク".into()
                },
                over
            ))
        );
        assert_eq!(chip_in(left, cx), None);
    });
    {
        let mut v = VisualTestContext::from_window(left, cx);
        v.simulate_mouse_move(from, MouseButton::Left, Modifiers::default());
        v.run_until_parked();
    }
    assert!(cx.update(|cx| to_view.read(cx).tab_guest.is_none()));
    {
        let mut v = VisualTestContext::from_window(left, cx);
        v.simulate_mouse_move(over + far, MouseButton::Left, Modifiers::default());
        v.update(|window, cx| window.render_frame(cx));
        assert!(v.update(|_, cx| to_view.read(cx).tab_guest.is_some()));
        v.simulate_mouse_up(over + far, MouseButton::Left, Modifiers::default());
        v.run_until_parked();
    }
    cx.run_until_parked();
    assert!(cx.update(|cx| to_view.read(cx).tab_guest.is_none()));
    assert_eq!(cx.update(|cx| chip_in(right, cx)), None);
    ui(cx, left, |_, _| {});
    ui(cx, right, |_, _| {});
    assert_eq!(cx.update(|cx| cx.windows().len()), windows);
    assert_eq!(cx.update(|cx| from_view.read(cx).layout.panes()), [0, 1]);
    cx.update(|cx| {
        let v = to_view.read(cx);
        assert_eq!(v.layout.tabs(1), [1, 2]);
        assert_eq!(v.layout.focus(), 2);
        assert_eq!(v.children[&2].read(cx).nav, Nav::All);
        let saved = v.session_state(cx);
        assert_eq!(saved.layout.as_deref(), Some("h(0.5000,0,t(1,1,2))@2"));
        assert_eq!(
            saved.panes.iter().find(|(id, _)| *id == 2).unwrap().1.nav,
            "all"
        );
    });

    let below = point(px(40.), px(2400.));
    let bots = cx.update(|cx| {
        ai::shared(cx).update(cx, |s, _| {
            s.window_bounds[0] = Some([f32::from(below.x), f32::from(below.y), 900., 700.])
        });
        malakt_mahoz::open_ai_window(malakt_mahoz::PaneMode::ChatWindow, cx).unwrap()
    });
    ui(cx, bots, |_, _| {});
    let from = center(cx, right, ("pane-tab", 2usize));
    drag(
        cx,
        right,
        from,
        point(px(300.), px(300.)) + below - far,
        true,
    );
    cx.run_until_parked();
    ui(cx, right, |_, _| {});
    ui(cx, bots, |_, _| {});
    assert_eq!(cx.update(|cx| cx.windows().len()), windows + 1);
    assert_eq!(cx.update(|cx| to_view.read(cx).layout.panes()), [0, 1]);
    let host = cx
        .update_window(bots, |_, window, cx| {
            let chat: Entity<malakt_mahoz::AiPane> =
                malakt_mahoz::window_pane(window, cx).expect("bots のウィンドウ");
            chat.read(cx).panes().expect("はまだ無いどこ")
        })
        .unwrap();
    let moved = cx.update(|cx| {
        let h = host.read(cx);
        assert_eq!(h.layout.panes().len(), 2);
        let id = h.layout.focus();
        assert_eq!(h.children[&id].read(cx).nav, Nav::All);
        id
    });

    let from = center(cx, bots, ("pane-tab", moved as usize));
    let over = center(cx, left, ("pane", 0usize));
    drag(cx, bots, from, over - below, true);
    cx.run_until_parked();
    ui(cx, bots, |_, _| {});
    ui(cx, left, |_, _| {});
    assert_eq!(cx.update(|cx| cx.windows().len()), windows + 1);
    assert_eq!(cx.update(|cx| host.read(cx).layout.panes().len()), 1);
    cx.update(|cx| {
        let v = from_view.read(cx);
        let id = v.layout.focus();
        assert_eq!(v.layout.tabs(0), [0, id]);
        assert_eq!(v.children[&id].read(cx).nav, Nav::All);
    });
}

fn start_pair(a: &mut TestAppContext, b: &mut TestAppContext) -> (Seed, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    let seed = {
        let mut s = Store::open(&path).unwrap();
        let festival = s.create_workspace(None, "のは時").unwrap().id;
        let sports = s.create_workspace(None, "なかっ").unwrap().id;
        for title in ["なかったただ", "浮いた時ばか"] {
            s.add_task_in(Some(&festival), title).unwrap();
        }
        s.add_task_in(Some(&sports), "前はまだ無い").unwrap();
        Seed { festival, sports }
    };
    let ((to_child, parent_in), (to_parent, child_in)) = malakt_mahoz::ipc::wire::pair();
    a.update(|cx| malakt_mahoz::init(Store::open(&path).unwrap(), cx));
    let me = a.update(|cx| malakt_mahoz::ipc::add_child(to_child, parent_in, cx));
    b.update(|cx| malakt_mahoz::ipc::attach_parent(to_parent, child_in, me, |_| {}, cx));
    b.update(|cx| malakt_mahoz::init(Store::open(&path).unwrap(), cx));
    pump(a, b);
    (seed, dir)
}

fn drag_across(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
    window: AnyWindowHandle,
    from: Point<Pixels>,
    to: Point<Pixels>,
) {
    {
        let mut v = VisualTestContext::from_window(window, a);
        v.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        v.update(|window, cx| window.render_frame(cx));
        v.simulate_mouse_move(
            from + point(px(20.), px(0.)),
            MouseButton::Left,
            Modifiers::default(),
        );
        v.update(|window, cx| window.render_frame(cx));
    }
    pump(a, b);
    {
        let mut v = VisualTestContext::from_window(window, a);
        v.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
        v.update(|window, cx| window.render_frame(cx));
    }
    pump(a, b);
}

fn release(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
    window: AnyWindowHandle,
    at: Point<Pixels>,
) {
    {
        let mut v = VisualTestContext::from_window(window, a);
        v.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
        v.run_until_parked();
    }
    pump(a, b);
}

#[gpui_kit::test]
fn tasks_are_dragged_to_a_window_of_another_process(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    let (seed, _dir) = start_pair(a, b);
    let size = win(1200., 800.);
    let (left, from_view) = open(a, Point::default(), size, Nav::Workspace(seed.festival));
    let origin = point(size.width + px(40.), px(60.));
    let (right, to_view) = open(b, origin, size, Nav::Workspace(seed.sports.clone()));
    pump(a, b);
    let from = center(a, left, ("title", 0usize));
    let row = center(b, right, ("title", 0usize));
    drag_across(a, b, left, from, row + origin);
    b.update(|cx| {
        let d = to_view
            .read(cx)
            .task_drop
            .clone()
            .expect("ている吾輩はここで始");
        assert_eq!(d.title.as_ref(), "なかったただ");
        assert_eq!(d.over, Some(DropTarget::Row(0)));
    });
    {
        let mut v = VisualTestContext::from_window(left, a);
        v.simulate_mouse_move(from, MouseButton::Left, Modifiers::default());
        v.update(|window, cx| window.render_frame(cx));
    }
    pump(a, b);
    assert!(b.update(|cx| to_view.read(cx).task_drop.is_none()));
    {
        let mut v = VisualTestContext::from_window(left, a);
        v.simulate_mouse_move(row + origin, MouseButton::Left, Modifiers::default());
        v.update(|window, cx| window.render_frame(cx));
    }
    pump(a, b);
    release(a, b, left, row + origin);
    ui(b, right, |_, _| {});
    ui(a, left, |_, _| {});
    assert_eq!(
        task(a, "なかったただ").workspace_id.as_deref(),
        Some(seed.sports.as_str())
    );
    assert_eq!(titles(b, &to_view), ["なかったただ", "前はまだ無い"]);
    assert_eq!(titles(a, &from_view), ["浮いた時ばか"]);
    b.update(|cx| assert!(to_view.read(cx).task_drop.is_none()));
    a.update(|cx| assert!(from_view.read(cx).task_drag.is_none()));
}

#[gpui_kit::test]
fn pane_tabs_are_dropped_on_a_window_of_another_process(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    use malakt_core::panes::Action;
    start_pair(a, b);
    let (left, from_view) = open(a, Point::default(), win(1200., 900.), Nav::Home);
    let far = point(px(2600.), px(40.));
    let (right, to_view) = open(b, far, win(1200., 900.), Nav::Home);
    let act =
        |cx: &mut TestAppContext, window: AnyWindowHandle, view: &Entity<MainView>, action| {
            cx.update(|cx| {
                window
                    .update(cx, |_, window, cx| {
                        view.update(cx, |v, cx| {
                            v.pane_action(action, window, cx);
                            v.pane_pick = None;
                        })
                    })
                    .unwrap()
            });
            ui(cx, window, |_, _| {});
        };
    act(a, left, &from_view, Action::Split(Dir::Right));
    act(a, left, &from_view, Action::Tab);
    a.update(|cx| from_view.update(cx, |v, cx| v.go(Nav::All, cx)));
    ui(a, left, |_, _| {});
    act(b, right, &to_view, Action::Split(Dir::Right));
    pump(a, b);
    let from = center(a, left, ("pane-tab", 2usize));
    let over = center(b, right, ("pane", 1usize));
    drag_across(a, b, left, from, over + far);
    b.update(|cx| {
        let (name, at, pane) = to_view
            .read(cx)
            .tab_guest
            .clone()
            .expect("ったから別段恐ろしい");
        assert_eq!(name.as_ref(), "すべてのタスク");
        assert_eq!((at, pane), (over, Some(1)));
    });
    release(a, b, left, over + far);
    a.run_until_parked();
    pump(a, b);
    ui(a, left, |_, _| {});
    ui(b, right, |_, _| {});
    assert!(b.update(|cx| to_view.read(cx).tab_guest.is_none()));
    assert_eq!(a.update(|cx| from_view.read(cx).layout.panes()), [0, 1]);
    b.update(|cx| {
        let v = to_view.read(cx);
        assert_eq!(v.layout.tabs(1), [1, 2]);
        assert_eq!(v.children[&2].read(cx).nav, Nav::All);
    });
}

#[gpui_kit::test]
fn tasks_and_workspaces_are_dropped_on_the_bot_window_of_another_process(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    let (seed, _dir) = start_pair(a, b);
    let size = win(1200., 800.);
    let (left, from_view) = open(
        a,
        Point::default(),
        size,
        Nav::Workspace(seed.festival.clone()),
    );
    let origin = point(size.width + px(40.), px(60.));
    let bots = b.update(|cx| {
        ai::shared(cx).update(cx, |s, _| {
            s.window_bounds[0] = Some([f32::from(origin.x), f32::from(origin.y), 900., 700.])
        });
        malakt_mahoz::open_ai_window(malakt_mahoz::PaneMode::ChatWindow, cx).unwrap()
    });
    ui(b, bots, |_, _| {});
    pump(a, b);
    let chat = b
        .update_window(bots, |_, window, cx| {
            malakt_mahoz::window_pane(window, cx).expect("獰悪な種族であ")
        })
        .unwrap();
    let across = center(b, bots, "ai-input") + origin;
    let attached = |a: &mut TestAppContext| {
        a.update(|cx| {
            let s = ai::shared(cx).read(cx);
            (s.attached.clone(), s.attached_workspaces.clone())
        })
    };

    let from = center(a, left, ("title", 0usize));
    drag_across(a, b, left, from, across);
    assert!(b.update(|cx| chat.read(cx).drop_over()));
    let id = task(a, "なかったただ").id;
    assert_eq!(
        b.update(|cx| chip_in(bots, cx)),
        Some((
            Carried::Task {
                id: id.clone(),
                title: "なかったただ".into()
            },
            across - origin
        ))
    );
    assert_eq!(a.update(|cx| chip_in(left, cx)), None);
    release(a, b, left, across);
    assert!(!b.update(|cx| chat.read(cx).drop_over()));
    assert_eq!(b.update(|cx| chip_in(bots, cx)), None);
    let id = task(a, "なかったただ").id;
    assert_eq!(attached(a).0, vec![(id, "なかったただ".into())]);
    assert_eq!(titles(a, &from_view), ["なかったただ", "浮いた時ばか"]);

    let row = a.update(|cx| {
        let v = from_view.read(cx);
        v.tree
            .iter()
            .position(|r| v.workspaces[r.index].id == seed.sports)
            .unwrap()
    });
    let from = center(a, left, ("ws", row));
    drag_across(a, b, left, from, across);
    assert!(b.update(|cx| chat.read(cx).drop_over()));
    assert_eq!(
        b.update(|cx| chip_in(bots, cx)),
        Some((
            Carried::Workspace {
                id: seed.sports.clone(),
                name: "なかっ".into(),
                icon: None,
                color: None
            },
            across - origin
        ))
    );
    release(a, b, left, across);
    assert!(!b.update(|cx| chat.read(cx).drop_over()));
    assert_eq!(b.update(|cx| chip_in(bots, cx)), None);
    assert_eq!(attached(a).1, vec![(seed.sports.clone(), "なかっ".into())]);
    a.update(|cx| assert!(from_view.read(cx).ws_drag.is_none()));
}

#[gpui_kit::test]
fn tasks_are_dropped_on_a_workspace_of_the_menu_over_a_window_of_another_process(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    let (seed, _dir) = start_pair(a, b);
    let size = win(1600., 900.);
    open(b, Point::default(), size, Nav::All);
    pump(a, b);
    let (window, view) = open(
        a,
        Point::default(),
        size,
        Nav::Workspace(seed.festival.clone()),
    );
    pump(a, b);
    let menu = |a: &mut TestAppContext, ws: &str| {
        a.update(|cx| {
            let v = view.read(cx);
            v.tree
                .iter()
                .position(|r| v.workspaces[r.index].id == ws)
                .unwrap()
        })
    };
    let home = |a: &mut TestAppContext, title: &str| task(a, title).workspace_id;

    let from = center(a, window, ("title", 0usize));
    let sports = menu(a, &seed.sports);
    let to = center(a, window, ("ws", sports));
    drag_across(a, b, window, from, to);
    release(a, b, window, to);
    assert_eq!(home(a, "なかったただ"), Some(seed.sports.clone()));
    assert_eq!(titles(a, &view), ["浮いた時ばか"]);

    let pane = a.update(|cx| {
        window
            .update(cx, |_, window, cx| {
                view.update(cx, |v, cx| {
                    let id = v.split_pane(Dir::Right, window, cx);
                    v.pane_pick = None;
                    id
                })
            })
            .unwrap()
    });
    let pane_view = a.update(|cx| view.read(cx).children[&pane].clone());
    a.update(|cx| pane_view.update(cx, |v, cx| v.go(Nav::Workspace(seed.sports.clone()), cx)));
    ui(a, window, |_, _| {});
    let row = titles(a, &pane_view)
        .iter()
        .position(|t| t == "前はまだ無い")
        .unwrap();
    let mut from = Point::default();
    ui(a, window, |window, _| {
        from = window
            .within(("pane", pane as usize))
            .find(("title", row))
            .bounds()
            .center()
    });
    let festival = menu(a, &seed.festival);
    let to = center(a, window, ("ws", festival));
    drag_across(a, b, window, from, to);
    release(a, b, window, to);
    assert_eq!(home(a, "前はまだ無い"), Some(seed.festival.clone()));
    assert_eq!(titles(a, &pane_view), ["なかったただ"]);

    ui(a, window, |window, cx| window.click("toggle-sidebar", cx));
    assert!(a.update(|cx| view.read(cx).sidebar_hidden));
    let row = titles(a, &view)
        .iter()
        .position(|t| t == "浮いた時ばか")
        .unwrap();
    let from = centers(a, window, ("title", row))[0];
    let to = center(a, window, ("rail-ws", sports));
    drag_across(a, b, window, from, to);
    release(a, b, window, to);
    assert_eq!(home(a, "浮いた時ばか"), Some(seed.sports.clone()));
    assert_eq!(titles(a, &view), ["前はまだ無い"]);
}

#[gpui_kit::test]
fn workspaces_are_nested_in_the_menu_over_a_window_of_another_process(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    let (seed, _dir) = start_pair(a, b);
    let size = win(1600., 900.);
    open(b, Point::default(), size, Nav::All);
    pump(a, b);
    let (window, view) = open(a, Point::default(), size, Nav::Home);
    pump(a, b);
    let menu = |a: &mut TestAppContext, ws: &str| {
        a.update(|cx| {
            let v = view.read(cx);
            v.tree
                .iter()
                .position(|r| v.workspaces[r.index].id == ws)
                .unwrap()
        })
    };
    let sports = menu(a, &seed.sports);
    let festival = menu(a, &seed.festival);
    let from = center(a, window, ("ws", sports));
    let to = center(a, window, ("ws", festival));
    drag_across(a, b, window, from, to);
    release(a, b, window, to);
    let parent = store(a, |s| s.workspace(&seed.sports).unwrap().parent_id);
    assert_eq!(parent, Some(seed.festival));
}

fn full_redraws() -> u64 {
    malakt_mahoz::part::redraw_counts().1
}

fn grab(cx: &mut TestAppContext, window: AnyWindowHandle, at: Point<Pixels>) {
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    v.run_until_parked();
}

fn step(cx: &mut TestAppContext, window: AnyWindowHandle, at: Point<Pixels>) {
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_move(at, MouseButton::Left, Modifiers::default());
    v.run_until_parked();
}

fn put_back(cx: &mut TestAppContext, window: AnyWindowHandle, at: Point<Pixels>) {
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_move(at, MouseButton::Left, Modifiers::default());
    v.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
    v.run_until_parked();
}

fn grips(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    view: &Entity<MainView>,
    seed: &Seed,
) -> [(&'static str, Point<Pixels>); 4] {
    use malakt_core::panes::Action;
    cx.update(|cx| {
        window
            .update(cx, |_, window, cx| {
                view.update(cx, |v, cx| {
                    v.pane_action(Action::Tab, window, cx);
                    v.pane_pick = None;
                })
            })
            .unwrap()
    });
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(seed.festival.clone()), cx)));
    ui(cx, window, |_, _| {});
    let shown = cx.update(|cx| {
        let v = view.read(cx);
        v.children
            .get(&v.layout.focus())
            .cloned()
            .unwrap_or_else(|| view.clone())
    });
    show_link_chip(cx, window, &shown, "浮いた時ばか");
    ui(cx, window, |_, _| {});
    let ws = cx.update(|cx| {
        let v = view.read(cx);
        v.tree
            .iter()
            .position(|r| v.workspaces[r.index].id == seed.sports)
            .unwrap()
    });
    [
        ("task", center(cx, window, ("title", 0usize))),
        ("workspace", center(cx, window, ("ws", ws))),
        ("tab", center(cx, window, ("pane-tab", 1usize))),
        ("link", center(cx, window, ("task-url", 0usize))),
    ]
}

fn sideways(at: Point<Pixels>, step: usize) -> Point<Pixels> {
    at + point(px(3. * step as f32), px(0.))
}

fn carried_items_move_without_redrawing_any_window(cx: &mut TestAppContext, os_window: bool) {
    let seed = start(cx);
    if os_window {
        carry_in_a_fake_os_window(cx);
    }
    let size = win(1200., 900.);
    let (left, from_view) = open(
        cx,
        Point::default(),
        size,
        Nav::Workspace(seed.festival.clone()),
    );
    let origin = point(size.width + px(40.), px(60.));
    let (right, _) = open(cx, origin, size, Nav::Workspace(seed.sports.clone()));
    let corner = |at: Point<Pixels>| at + point(px(10. - PAD), px(10. - PAD));
    for (kind, from) in grips(cx, left, &from_view, &seed) {
        let near = from + point(px(0.), px(160.));
        let over = center(cx, right, ("title", 0usize)) + origin;
        grab(cx, left, from);
        for (spot, drawn, inside) in [(near, left, Point::default()), (over, right, origin)] {
            step(cx, left, spot);
            let before = full_redraws();
            for n in 1..=8 {
                step(cx, left, sideways(spot, n));
            }
            assert_eq!(full_redraws(), before, "{kind} {spot:?}");
            let last = sideways(spot, 8);
            if os_window {
                assert_eq!(
                    PLACED.with(|placed| placed.borrow().last().map(|p| p.2)),
                    Some(corner(last)),
                    "{kind}"
                );
                assert_eq!(cx.update(|cx| chip_in(drawn, cx)), None, "{kind}");
            } else {
                assert_eq!(
                    cx.update(|cx| chip_in(drawn, cx)).map(|(_, at)| at),
                    Some(last - inside),
                    "{kind}"
                );
            }
        }
        put_back(cx, left, from);
        assert_eq!(cx.update(|cx| chip_in(left, cx)), None, "{kind}");
        assert_eq!(cx.update(|cx| chip_in(right, cx)), None, "{kind}");
        ui(cx, left, |_, _| {});
        ui(cx, right, |_, _| {});
    }
}

#[gpui_kit::test]
fn carried_items_move_in_their_own_os_window_without_redrawing_any_window(cx: &mut TestAppContext) {
    carried_items_move_without_redrawing_any_window(cx, true);
}

#[gpui_kit::test]
fn carried_items_move_over_the_windows_without_redrawing_them(cx: &mut TestAppContext) {
    carried_items_move_without_redrawing_any_window(cx, false);
}

#[gpui_kit::test]
fn carried_items_move_over_a_window_of_another_process_without_redrawing_it(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    let (seed, _dir) = start_pair(a, b);
    let size = win(1200., 900.);
    let (left, from_view) = open(
        a,
        Point::default(),
        size,
        Nav::Workspace(seed.festival.clone()),
    );
    let origin = point(size.width + px(40.), px(60.));
    let (right, _) = open(b, origin, size, Nav::Workspace(seed.sports.clone()));
    let grips = grips(a, left, &from_view, &seed);
    pump(a, b);
    for (kind, from) in grips {
        let over = center(b, right, ("title", 0usize)) + origin;
        grab(a, left, from);
        step(a, left, from + point(px(0.), px(160.)));
        pump(a, b);
        step(a, left, over);
        pump(a, b);
        let before = full_redraws();
        for n in 1..=8 {
            step(a, left, sideways(over, n));
            pump(a, b);
        }
        assert_eq!(full_redraws(), before, "{kind}");
        assert_eq!(
            b.update(|cx| chip_in(right, cx)).map(|(_, at)| at),
            Some(sideways(over, 8) - origin),
            "{kind}"
        );
        put_back(a, left, from);
        pump(a, b);
        assert_eq!(b.update(|cx| chip_in(right, cx)), None, "{kind}");
        ui(a, left, |_, _| {});
        ui(b, right, |_, _| {});
    }
}

const LINK: &str = "https://q7xk2mvp.example/a";

fn show_link_chip(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    view: &Entity<MainView>,
    title: &str,
) {
    let id = task(cx, title).id;
    let view = view.clone();
    ui(cx, window, move |window, cx| {
        view.update(cx, |v, cx| {
            v.set_panel_width(malakt_mahoz::state::PANEL_MIN, cx);
            v.drop_urls(Some(&id), LINK, cx);
            v.open_panel(&id, window, cx);
        })
    });
}

static HANDED: std::sync::Mutex<Vec<(u64, String)>> = std::sync::Mutex::new(Vec::new());

fn hand_text(source: Native, text: &str) -> Result<(), String> {
    let Native::Fake(source) = source else {
        return Err(text.to_owned());
    };
    HANDED.lock().unwrap().push((source, text.to_owned()));
    Ok(())
}

#[gpui_kit::test]
fn link_chips_are_dragged_to_another_window_and_out_of_the_app(cx: &mut TestAppContext) {
    let seed = start(cx);
    let size = win(1200., 800.);
    let (left, from_view) = open(cx, Point::default(), size, Nav::Workspace(seed.festival));
    let far = point(px(1300.), px(0.));
    let (right, _) = open(cx, far, size, Nav::Workspace(seed.sports));
    show_link_chip(cx, left, &from_view, "なかったただ");
    let from = center(cx, left, ("task-url", 0usize));
    let row = center(cx, right, ("title", 0usize));
    drag(cx, left, from, row + far, false);
    cx.update(|cx| {
        assert_eq!(
            chip_in(right, cx),
            Some((Carried::Url { url: LINK.into() }, row))
        );
        assert_eq!(chip_in(left, cx), None);
    });
    {
        let mut v = VisualTestContext::from_window(left, cx);
        v.simulate_mouse_up(row + far, MouseButton::Left, Modifiers::default());
        v.run_until_parked();
    }
    cx.run_until_parked();
    assert_eq!(task(cx, "前はまだ無い").urls, [LINK]);
    assert_eq!(task(cx, "なかったただ").urls, [LINK]);
    assert!(task(cx, "浮いた時ばか").urls.is_empty());
    assert_eq!(cx.update(|cx| chip_in(left, cx)), None);
    assert!(!cx.update(|cx| cx.has_active_drag()));

    cx.update(|cx| {
        cx.set_global(malakt_mahoz::file_drag::FileDragOs {
            native: |_| Some(Native::Fake(7)),
            text: hand_text,
            later: false,
            ..Default::default()
        })
    });
    let out = point(px(-400.), px(-300.));
    drag(cx, left, from, out, false);
    assert_eq!(*HANDED.lock().unwrap(), [(7, LINK.to_owned())]);
    assert!(!cx.update(|cx| cx.has_active_drag()));
    assert_eq!(cx.update(|cx| chip_in(left, cx)), None);
    {
        let mut v = VisualTestContext::from_window(left, cx);
        v.simulate_mouse_up(out, MouseButton::Left, Modifiers::default());
        v.run_until_parked();
    }
    assert_eq!(HANDED.lock().unwrap().len(), 1);
    assert_eq!(task(cx, "なかったただ").urls, [LINK]);
}

#[gpui_kit::test]
fn link_chips_are_dragged_to_a_window_of_another_process(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    let (seed, _dir) = start_pair(a, b);
    let size = win(1200., 800.);
    let (left, from_view) = open(a, Point::default(), size, Nav::Workspace(seed.festival));
    let origin = point(size.width + px(40.), px(60.));
    let (right, _) = open(b, origin, size, Nav::Workspace(seed.sports));
    pump(a, b);
    show_link_chip(a, left, &from_view, "なかったただ");
    let from = center(a, left, ("task-url", 0usize));
    let row = center(b, right, ("title", 0usize));
    drag_across(a, b, left, from, row + origin);
    b.update(|cx| {
        assert_eq!(
            chip_in(right, cx).map(|(carried, _)| carried),
            Some(Carried::Url { url: LINK.into() })
        );
        assert!(cx.has_active_drag());
    });
    release(a, b, left, row + origin);
    ui(b, right, |_, _| {});
    assert_eq!(task(a, "前はまだ無い").urls, [LINK]);
    assert!(task(a, "浮いた時ばか").urls.is_empty());
    b.update(|cx| {
        assert_eq!(chip_in(right, cx), None);
        assert!(!cx.has_active_drag());
    });
}

#[gpui_kit::test]
fn a_task_deleted_while_it_is_carried_is_not_dropped_or_moved_on_release(cx: &mut TestAppContext) {
    let seed = start(cx);
    let (window, view) = open(
        cx,
        Point::default(),
        win(1600., 1000.),
        Nav::Workspace(seed.festival.clone()),
    );
    let before = titles(cx, &view);
    assert_eq!(before.len(), 3);
    let carried = task(cx, &before[0]);
    let from = center(cx, window, ("title", 0usize));
    let third = center(cx, window, ("title", 2usize));

    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    v.update(|window, cx| window.render_frame(cx));
    for step in 1..=2 {
        let t = step as f32 / 2.;
        let at = point(
            from.x + (third.x - from.x) * t,
            from.y + (third.y - from.y) * t,
        );
        v.simulate_mouse_move(at, MouseButton::Left, Modifiers::default());
        v.update(|window, cx| window.render_frame(cx));
    }
    cx.update(|cx| {
        assert!(view.read(cx).task_drag.is_some());
        db::shared(cx).update(cx, |db, _| db.store.delete_task(&carried.id).unwrap());
        view.update(cx, |v, cx| v.reload(cx));
    });
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_up(third, MouseButton::Left, Modifiers::default());
    v.run_until_parked();
    ui(cx, window, |_, _| {});

    let after = titles(cx, &view);
    assert_eq!(after, before[1..].to_vec());
    cx.update(|cx| assert!(view.read(cx).task_drag.is_none()));
    assert_eq!(all_tasks(cx).len(), 4);
}

fn start_on_file(cx: &mut TestAppContext, path: &std::path::Path) -> Seed {
    cx.update(|cx| malakt_mahoz::init(Store::open(path).unwrap(), cx));
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let s = &mut db.store;
            let festival = s.create_workspace(None, "吾輩は猫である").unwrap().id;
            let sports = s.create_workspace(None, "名前はまだ無い").unwrap().id;
            for title in [
                "どこで生れたか",
                "とんと見当がつかぬ",
                "ニャーニャー泣いていた",
            ] {
                s.add_task_in(Some(&festival), title).unwrap();
            }
            for title in ["書生という人間中で", "一番獰悪な種族"] {
                s.add_task_in(Some(&sports), title).unwrap();
            }
            Seed { festival, sports }
        })
    })
}

#[gpui_kit::test]
fn a_task_another_store_adds_after_a_reorder_stays_and_undo_only_puts_the_order_back(
    cx: &mut TestAppContext,
) {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("k3vd9wqa");
    let seed = start_on_file(cx, &path);
    let mut other = Store::open(&path).unwrap();
    let (window, view) = open(
        cx,
        Point::default(),
        win(1600., 1000.),
        Nav::Workspace(seed.festival.clone()),
    );
    let before = titles(cx, &view);
    assert_eq!(before.len(), 3);

    let from = center(cx, window, ("title", 0usize));
    let third = center(cx, window, ("title", 2usize));
    drag(cx, window, from, third, true);
    let moved = [before[1].clone(), before[2].clone(), before[0].clone()];
    assert_eq!(titles(cx, &view), moved);

    other.add_task_in(Some(&seed.festival), "w8cz3kfe").unwrap();
    cx.update(|cx| view.update(cx, |v, cx| v.reload(cx)));
    ui(cx, window, |_, _| {});
    let mut added = moved.to_vec();
    added.push("w8cz3kfe".to_string());
    assert_eq!(titles(cx, &view), added);

    cx.update(|cx| view.update(cx, |v, cx| v.undo(false, cx)));
    ui(cx, window, |_, _| {});
    let mut expected = before.clone();
    expected.push("w8cz3kfe".to_string());
    assert_eq!(titles(cx, &view), expected);
    assert_eq!(
        other
            .tasks(Scope::All, &TaskFilter::default())
            .unwrap()
            .len(),
        6
    );
}

#[gpui_kit::test]
fn a_task_moved_to_a_workspace_renamed_from_another_store_undo_keeps_the_new_name(
    cx: &mut TestAppContext,
) {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("n4c7wd2x");
    let seed = start_on_file(cx, &path);
    let mut other = Store::open(&path).unwrap();
    let (window, view) = open(
        cx,
        Point::default(),
        win(1600., 1000.),
        Nav::Workspace(seed.festival.clone()),
    );
    let before = titles(cx, &view);
    let carried = task(cx, &before[0]);

    let from = center(cx, window, ("title", 0usize));
    let to = center(cx, window, ("ws", 1usize));
    drag(cx, window, from, to, true);
    assert_eq!(
        task(cx, &before[0]).workspace_id.as_deref(),
        Some(seed.sports.as_str())
    );

    other.rename_workspace(&seed.sports, "q7xk2mvp").unwrap();
    cx.update(|cx| view.update(cx, |v, cx| v.reload(cx)));
    ui(cx, window, |_, _| {});

    cx.update(|cx| view.update(cx, |v, cx| v.undo(false, cx)));
    ui(cx, window, |_, _| {});
    assert_eq!(
        task(cx, &carried.title).workspace_id.as_deref(),
        Some(seed.festival.as_str())
    );
    assert_eq!(
        other
            .workspaces()
            .unwrap()
            .iter()
            .find(|w| w.id == seed.sports)
            .unwrap()
            .name,
        "q7xk2mvp"
    );
    assert_eq!(titles(cx, &view), before);
}
