//! タスクのドラッグと、右クリックのコピー・貼り付けのシナリオテスト。
//! 詳細を開いたまま、ほかのペインへ、ほかのウィンドウへ、のどれでも同じように落とせることを確かめる。

use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    point, px, size, AnyWindowHandle, AppContext, Bounds, ElementId, Entity, Modifiers,
    MouseButton, Pixels, Point, Size, TestAppContext, VisualTestContext, WindowBounds,
    WindowOptions,
};
use malakt_core::panes::Dir;
use malakt_core::{Scope, Store, Task, TaskFilter};
use malakt_mahoz::state::DropTarget;
use malakt_mahoz::{ai, db, MainView, Nav};

/// 2 つのワークスペースと、そのタスク。
struct Seed {
    festival: String,
    sports: String,
}

fn start(cx: &mut TestAppContext) -> Seed {
    cx.update(|cx| malakt_mahoz::init(Store::open_in_memory().unwrap(), cx));
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let s = &mut db.store;
            let festival = s.create_workspace(None, "民は恒").unwrap().id;
            let sports = s.create_workspace(None, "するこ").unwrap().id;
            for title in ["することを決", "の協和による", "意しここに主"] {
                s.add_task_in(Some(&festival), title).unwrap();
            }
            for title in ["言しこの憲法", "ものであつてそ"] {
                s.add_task_in(Some(&sports), title).unwrap();
            }
            Seed { festival, sports }
        })
    })
}

fn win(width: f32, height: f32) -> Size<Pixels> {
    let scale = malakt_mahoz::UI_SCALE;
    size(px(width * scale), px(height * scale))
}

/// 画面の上の `origin` に、`nav` を開いたウィンドウを出す。
fn open(
    cx: &mut TestAppContext,
    origin: Point<Pixels>,
    window_size: Size<Pixels>,
    nav: Nav,
) -> (AnyWindowHandle, Entity<MainView>) {
    let (window, view) = cx.update(|cx| {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin,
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
    });
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.reload(cx);
            v.go(nav, cx)
        })
    });
    ui(cx, window, |_, _| {});
    (window, view)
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

fn all_tasks(cx: &mut TestAppContext) -> Vec<Task> {
    cx.update(|cx| {
        db::shared(cx)
            .read(cx)
            .store
            .tasks(Scope::All, &TaskFilter::default())
            .unwrap()
    })
}

fn task(cx: &mut TestAppContext, title: &str) -> Task {
    all_tasks(cx)
        .into_iter()
        .find(|t| t.title == title)
        .unwrap_or_else(|| panic!("「{title}」がない"))
}

/// 一覧に出ているタイトル。上から順。
fn titles(cx: &mut TestAppContext, view: &Entity<MainView>) -> Vec<String> {
    cx.update(|cx| {
        let v = view.read(cx);
        v.visible
            .iter()
            .map(|&i| v.tasks[i].title.clone())
            .collect()
    })
}

/// ウィンドウの中の、その要素の真ん中。同じ名前の要素がいくつもあるとき（ペイン）は、全部を左から。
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

/// 一覧の、行のないところ（右下の「＋」の左）。
fn blank(cx: &mut TestAppContext, window: AnyWindowHandle) -> Point<Pixels> {
    let fab = center(cx, window, "fab-new-task");
    point(fab.x - px(200.), fab.y)
}

/// `window` の中で押して、少しずつ動かす。`drop` なら最後に離す。
/// 押している間のマウスの動きは、ウィンドウの外へ出ても、押し始めたウィンドウに届く。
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

/// 詳細を開いたままでも、行をドラッグして並べ替えられる。詳細の上でもマウスを追い、
/// 詳細の上で離したら、何も動かさずにドラッグを終える。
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
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
    let opened = cx.update(|cx| view.read(cx).panel.clone());
    assert!(opened.is_some());

    // 詳細の上へ動かす。マウスに付いたタイトルは詳細の上まで来て、落とし先はなくなる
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
    // 詳細の上で離すと、ドラッグは終わり、並びは変わらない
    {
        let mut v = VisualTestContext::from_window(window, cx);
        v.simulate_mouse_up(panel, MouseButton::Left, Modifiers::default());
        v.run_until_parked();
    }
    cx.update(|cx| assert!(view.read(cx).task_drag.is_none()));
    assert_eq!(titles(cx, &view), before);

    // 詳細を開いたまま、3 行目へ落とすと並びが変わる。詳細は開いていたタスクのまま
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

    // 詳細を開いたまま、左のワークスペースへ落とすと、そこへ移る
    let from = center(cx, window, ("title", 0usize));
    let to = center(cx, window, ("ws", 1usize));
    drag(cx, window, from, to, true);
    assert_eq!(
        task(cx, &before[1]).workspace_id.as_deref(),
        Some(seed.sports.as_str())
    );
}

/// ほかのウィンドウへドラッグすると、そのウィンドウの行・一覧・左のワークスペースに落とせる。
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
    // 右隣に、少し下げて置く
    let origin = point(size.width + px(40.), px(60.));
    let (right, to_view) = open(cx, origin, size, Nav::Workspace(seed.sports.clone()));
    // 右のウィンドウの中の位置を、左のウィンドウから見た位置にする
    let across = |at: Point<Pixels>| at + origin;

    // 動かしている間、右のウィンドウに落とし先が出て、マウスにタイトルが付く
    let from = center(cx, left, ("title", 0usize));
    let row = center(cx, right, ("title", 0usize));
    drag(cx, left, from, across(row), false);
    cx.update(|cx| {
        let d = to_view.read(cx).task_drop.clone().unwrap();
        assert_eq!(d.title.as_ref(), "することを決");
        assert_eq!(d.at, Some(row));
        assert_eq!(d.over, Some(DropTarget::Row(0)));
        assert!(from_view
            .read(cx)
            .task_drag
            .as_ref()
            .unwrap()
            .over_view
            .is_some());
    });
    // 離すと、その行の上に入り、その行のワークスペースへ移る
    {
        let mut v = VisualTestContext::from_window(left, cx);
        v.simulate_mouse_up(across(row), MouseButton::Left, Modifiers::default());
        v.run_until_parked();
    }
    assert_eq!(
        task(cx, "することを決").workspace_id.as_deref(),
        Some(seed.sports.as_str())
    );
    assert_eq!(
        titles(cx, &to_view),
        ["することを決", "言しこの憲法", "ものであつてそ"]
    );
    assert_eq!(titles(cx, &from_view), ["の協和による", "意しここに主"]);
    cx.update(|cx| {
        assert!(from_view.read(cx).task_drag.is_none());
        let to = to_view.read(cx);
        assert!(to.task_drop.is_none());
        assert!(to.notice.is_some());
        // 落としたことが、落とした先の行のクリックにならない
        assert!(to.panel.is_none());
    });

    // 行のないところに落とすと、右のウィンドウが開いているワークスペースへ移る
    let from = center(cx, left, ("title", 0usize));
    let blank = blank(cx, right);
    drag(cx, left, from, across(blank), true);
    assert_eq!(
        task(cx, "の協和による").workspace_id.as_deref(),
        Some(seed.sports.as_str())
    );
    assert_eq!(titles(cx, &from_view), ["意しここに主"]);

    // 右のウィンドウの、左のメニューのワークスペースにも落とせる
    let from = center(cx, right, ("title", 0usize));
    let moving = titles(cx, &to_view)[0].clone();
    let back = center(cx, left, ("ws", 0usize));
    drag(cx, right, from, back - origin, true);
    assert_eq!(
        task(cx, &moving).workspace_id.as_deref(),
        Some(seed.festival.as_str())
    );

    // どのウィンドウでもないところで離すと、何も動かない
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

    // 右のウィンドウで詳細を開いていると、詳細の下に隠れた場所には落ちない
    ui(cx, right, |window, cx| window.click(("title", 0usize), cx));
    let panel = center(cx, right, "detail-panel");
    let moving = titles(cx, &from_view)[0].clone();
    let from = center(cx, left, ("title", 0usize));
    drag(cx, left, from, across(panel), true);
    assert_eq!(
        task(cx, &moving).workspace_id.as_deref(),
        Some(seed.festival.as_str())
    );
    // 詳細を開いたままの行には落とせる
    let from = center(cx, left, ("title", 0usize));
    let row = center(cx, right, ("title", 0usize));
    drag(cx, left, from, across(row), true);
    assert_eq!(
        task(cx, &moving).workspace_id.as_deref(),
        Some(seed.sports.as_str())
    );
}

/// 同じウィンドウの中の、ほかのペインへもドラッグできる。
#[gpui_kit::test]
fn tasks_are_dragged_to_another_pane(cx: &mut TestAppContext) {
    let seed = start(cx);
    let (window, view) = open(
        cx,
        Point::default(),
        win(1900., 1000.),
        Nav::Workspace(seed.festival.clone()),
    );
    // 右に分けて、右のペインで体育祭を開く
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
    assert_eq!(titles(cx, &pane), ["言しこの憲法", "ものであつてそ"]);

    let rows = centers(cx, window, ("title", 1usize));
    assert_eq!(rows.len(), 2);
    let from = centers(cx, window, ("title", 0usize))[0];
    // 左のペインから、右のペインの 2 行目へ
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
        ["言しこの憲法", "することを決", "ものであつてそ"]
    );
    assert_eq!(
        task(cx, "することを決").workspace_id.as_deref(),
        Some(seed.sports.as_str())
    );
    assert_eq!(titles(cx, &view), ["の協和による", "意しここに主"]);

    // 右のペインから、左のペインの 1 行目へ戻す
    let from = centers(cx, window, ("title", 1usize))[1];
    let to = centers(cx, window, ("title", 0usize))[0];
    drag(cx, window, from, to, true);
    assert_eq!(
        titles(cx, &view),
        ["することを決", "の協和による", "意しここに主"]
    );
    cx.update(|cx| {
        assert!(pane.read(cx).task_drag.is_none());
        assert!(view.read(cx).task_drop.is_none());
    });
}

/// 行の右クリックの「コピー」でコピーし、ほかのワークスペースやウィンドウの右クリックの「貼り付け」で写しを作る。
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
    // メニューを開いて、上から `nth` 番目（0 から）の項目を押す
    let pick = |cx: &mut TestAppContext, window: AnyWindowHandle, at: Point<Pixels>, nth: usize| {
        {
            let mut v = VisualTestContext::from_window(window, cx);
            v.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
            v.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
            v.run_until_parked();
        }
        for _ in 0..=nth {
            ui(cx, window, |window, cx| window.press("down", cx));
        }
        ui(cx, window, |window, cx| window.press("enter", cx));
    };
    let clipboard = |cx: &mut TestAppContext| {
        cx.update(|cx| cx.read_from_clipboard().and_then(|item| item.text()))
    };

    // クリップボードが空の間は、「貼り付け」を押しても何も起きない
    let empty = blank(cx, right);
    pick(cx, right, empty, 0);
    assert_eq!(all_tasks(cx).len(), 5);

    // 開く、状態を変更、コピー、貼り付け、削除 の順
    let second = center(cx, left, ("title", 1usize));
    pick(cx, left, second, 2);
    let copied = task(cx, "の協和による");
    assert_eq!(clipboard(cx), Some(malakt_core::tasklink::url(&copied.id)));
    cx.update(|cx| assert!(from_view.read(cx).notice.is_some()));

    // ほかのウィンドウの、行のないところで貼り付けると、そこのワークスペースに写しができる
    pick(cx, right, empty, 0);
    let made: Vec<Task> = all_tasks(cx)
        .into_iter()
        .filter(|t| t.title == "の協和による")
        .collect();
    assert_eq!(made.len(), 2);
    assert!(made
        .iter()
        .any(|t| t.workspace_id.as_deref() == Some(seed.sports.as_str())));
    assert!(made
        .iter()
        .any(|t| t.workspace_id.as_deref() == Some(seed.festival.as_str())));
    assert_eq!(titles(cx, &to_view).len(), 3);

    // 行の上の右クリックからも貼り付けられる
    let first = center(cx, left, ("title", 0usize));
    pick(cx, left, first, 3);
    assert_eq!(titles(cx, &from_view).len(), 4);

    // 選んでいる行の上でコピーすると、選んでいる全部がコピーされる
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

/// ペインのタブは、ドラッグで並べ替え、ほかのペインへ移し、ウィンドウの外で放すと別のウィンドウに出る。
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
        // 足したペインに出る、中身を選ぶところを閉じる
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
    // タブごとに別の場所にしておく（動かしても中身が付いてくるのを確かめる）
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::All, cx)));
    ui(cx, window, |_, _| {});

    // 押して放すだけ（動かさない）なら、並びは変わらない
    let at = center(cx, window, ("pane-tab", 3usize));
    drag(cx, window, at, at, true);
    ui(cx, window, |_, _| {});
    assert_eq!(tabs(cx, 1), [1, 2, 3]);

    // 右のタブを左のタブに落とすと、その前に入る
    let from = center(cx, window, ("pane-tab", 3usize));
    let to = center(cx, window, ("pane-tab", 1usize));
    drag(cx, window, from, to, true);
    ui(cx, window, |_, _| {});
    assert_eq!(tabs(cx, 1), [3, 1, 2]);
    assert_eq!(cx.update(|cx| view.read(cx).layout.focus()), 3);
    // 左のタブを右のタブに落とすと、そのうしろに入る
    let from = center(cx, window, ("pane-tab", 3usize));
    let to = center(cx, window, ("pane-tab", 2usize));
    drag(cx, window, from, to, true);
    ui(cx, window, |_, _| {});
    assert_eq!(tabs(cx, 1), [1, 2, 3]);

    // ほかのペインの中に落とすと、そのペインのタブになる。中身も付いてくる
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
    // 動かした配置は、保存する形に入る
    let saved = cx.update(|cx| view.read(cx).session_state(cx));
    assert_eq!(
        saved.layout.as_deref(),
        Some("h(0.5000,t(1,0,3),t(1,1,2))@3")
    );

    // ウィンドウの外で放すと、そのタブが別のウィンドウに出て、元のウィンドウからなくなる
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

/// タブをほかのウィンドウのペインの上で放すと、そのペインのタブになる。中身も付いてくる。
/// bots のウィンドウにも落とせ、bots のウィンドウのタブも、タスクの画面のウィンドウへ落とせる。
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
                            // 足したペインに出る、中身を選ぶところを閉じる
                            v.pane_pick = None;
                        })
                    })
                    .unwrap()
            });
            ui(cx, window, |_, _| {});
        };
    // 左のウィンドウは、右のペインにタブを 2 つ。今のタブは「すべてのタスク」
    act(cx, left, &from_view, Action::Split(Dir::Right));
    act(cx, left, &from_view, Action::Tab);
    cx.update(|cx| from_view.update(cx, |v, cx| v.go(Nav::All, cx)));
    ui(cx, left, |_, _| {});
    assert_eq!(cx.update(|cx| from_view.read(cx).layout.tabs(1)), [1, 2]);
    // 右のウィンドウは、左右に分ける
    act(cx, right, &to_view, Action::Split(Dir::Right));
    let windows = cx.update(|cx| cx.windows().len());

    // 左のウィンドウのタブを、右のウィンドウの右のペインの上で放す
    let from = center(cx, left, ("pane-tab", 2usize));
    let over = center(cx, right, ("pane", 1usize));
    // 放す前は、マウスの下のウィンドウが、タブの名前と落ちる先のペインを見せる
    drag(cx, left, from, over + far, false);
    cx.update(|cx| {
        let (name, at, pane) = to_view.read(cx).tab_guest.clone().expect("利は国民がこ");
        assert_eq!(name.as_ref(), "すべてのタスク");
        assert_eq!((at, pane), (over, Some(1)));
    });
    // 元のウィンドウへ戻ると、見せるのをやめる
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
    ui(cx, left, |_, _| {});
    ui(cx, right, |_, _| {});
    // 新しいウィンドウは開かず、元のウィンドウからタブがなくなる
    assert_eq!(cx.update(|cx| cx.windows().len()), windows);
    assert_eq!(cx.update(|cx| from_view.read(cx).layout.panes()), [0, 1]);
    cx.update(|cx| {
        let v = to_view.read(cx);
        assert_eq!(v.layout.tabs(1), [1, 2]);
        assert_eq!(v.layout.focus(), 2);
        assert_eq!(v.children[&2].read(cx).nav, Nav::All);
        // 落とした配置は、保存する形に入る
        let saved = v.session_state(cx);
        assert_eq!(saved.layout.as_deref(), Some("h(0.5000,0,t(1,1,2))@2"));
        assert_eq!(
            saved.panes.iter().find(|(id, _)| *id == 2).unwrap().1.nav,
            "all"
        );
    });

    // bots のウィンドウにも落とせる。分けていないウィンドウでは、チャットと並ぶタブになる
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
            let chat: Entity<malakt_mahoz::AiPane> = window
                .root::<gpui_kit::base::Root>()
                .flatten()
                .and_then(|root| root.read(cx).view().clone().downcast().ok())
                .expect("bots のウィンドウ");
            chat.read(cx).panes().expect("一切の憲法法令")
        })
        .unwrap();
    let moved = cx.update(|cx| {
        let h = host.read(cx);
        assert_eq!(h.layout.panes().len(), 2);
        let id = h.layout.focus();
        assert_eq!(h.children[&id].read(cx).nav, Nav::All);
        id
    });

    // bots のウィンドウのタブを、タスクの画面のウィンドウへ落とす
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

// ---- 別のプロセスのウィンドウ ----

/// 親（`a`）と子（`b`）のプロセスを、同じデータベースでつなぐ。
fn start_pair(a: &mut TestAppContext, b: &mut TestAppContext) -> (Seed, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    let seed = {
        let mut s = Store::open(&path).unwrap();
        let festival = s.create_workspace(None, "民は恒").unwrap().id;
        let sports = s.create_workspace(None, "するこ").unwrap().id;
        for title in ["することを決", "の協和による"] {
            s.add_task_in(Some(&festival), title).unwrap();
        }
        s.add_task_in(Some(&sports), "言しこの憲法").unwrap();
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

fn pump(a: &mut TestAppContext, b: &mut TestAppContext) {
    for _ in 0..4 {
        a.run_until_parked();
        b.run_until_parked();
    }
}

/// 押し始めたウィンドウ（`a` の `window`）から、`to`（そのウィンドウから見た位置）までマウスを動かす。
/// 動かし始めたところで、ほかのプロセスとのやりとりを落ち着かせる（ウィンドウの位置を聞く）。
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

/// ほかのプロセスのウィンドウへも、タスクをドラッグして落とせる。動かしている間はそのウィンドウに
/// 落とし先とタイトルが出て、離すとその行のワークスペースへ移る。元のウィンドウへ戻ると、見せるのをやめる。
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
            .expect("子のウィンドウに落とし先が出ない");
        assert_eq!(d.title.as_ref(), "することを決");
        assert_eq!(d.over, Some(DropTarget::Row(0)));
    });
    // 元のウィンドウへ戻ると、子のウィンドウは見せるのをやめる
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
        task(a, "することを決").workspace_id.as_deref(),
        Some(seed.sports.as_str())
    );
    assert_eq!(titles(b, &to_view), ["することを決", "言しこの憲法"]);
    assert_eq!(titles(a, &from_view), ["の協和による"]);
    b.update(|cx| assert!(to_view.read(cx).task_drop.is_none()));
    a.update(|cx| assert!(from_view.read(cx).task_drag.is_none()));
}

/// タブを、ほかのプロセスのウィンドウのペインの上で放すと、そのペインのタブになる。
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
            .expect("子のウィンドウにタブが出ない");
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
