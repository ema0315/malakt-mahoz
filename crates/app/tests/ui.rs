//! 画面を通したシナリオテスト。実際のウィンドウ（ヘッドレス）を開き、クリックと入力で操作する。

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
    // 日付だけの期限は 0:00 に知らせる。テストを走らせる時刻によらず、当日の通知が出る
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
                // 出入りの動きを待たずに、すぐ最後の位置で確かめる
                view.motion = false;
                view
            })
        })
        .expect("ウィンドウを開く")
    })
}

/// OS の本人確認を、決まった答えを返すものに差し替える。戻り値は、確認を求めた目的の記録。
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

/// ウィンドウの大きさ。画面の拡大率に合わせて、同じ見え方になる大きさにする。
fn win(width: f32, height: f32) -> Size<Pixels> {
    let scale = malakt_mahoz::UI_SCALE;
    size(px(width * scale), px(height * scale))
}

fn wide() -> Size<Pixels> {
    win(1280., 800.)
}

/// 画面を操作する。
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

/// データベースを直接読む。
fn store<R>(cx: &mut TestAppContext, f: impl FnOnce(&Store) -> R) -> R {
    cx.update(|cx| f(&db::shared(cx).read(cx).store))
}

fn all_tasks(cx: &mut TestAppContext) -> Vec<malakt_core::Task> {
    store(cx, |s| s.tasks(Scope::All, &TaskFilter::default()).unwrap())
}

/// 何も設定していない状態で開き、そのままタスクを足して進められる。
#[gpui_kit::test]
fn works_right_after_first_launch(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());

    ui(cx, window, |window, cx| {
        window.click("nav-all", cx);
        window.click("quick-add", cx);
        window.input("久の平和を", cx);
        window.press("enter", cx);
    });
    let tasks = all_tasks(cx);
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].title, "久の平和を");
    assert_eq!(tasks[0].workspace_id, None);
    // 入力欄は空に戻り、続けて足せる
    ui(cx, window, |window, cx| {
        assert_eq!(window.find("quick-add").value(), Some(""));
        window.input("て再び戦", cx);
        window.click("quick-add-submit", cx);
    });
    assert_eq!(all_tasks(cx).len(), 2);

    // 未所属の一覧に出て、タイトルを押すと詳細が開く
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

    // 完了にする。ダイアログは出ず、すぐ変わる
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
            "公正と信義に信頼してわれらの安全と生"
        );
    });

    // 完了のタブに移る
    ui(cx, window, |window, cx| window.click("tab-closed", cx));
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.query.tab, Tab::Closed);
        assert_eq!(view.visible.len(), 1);
    });
}

/// ほかの人だけが担当している未完了のタスクは「担当外」のタブに入る。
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
                s.create_task(None, &draft("ために諸国民と", vec![phj6yuzl.clone()]))?;
                s.create_task(None, &draft("するのであ", vec![]))?;
                Ok(phj6yuzl)
            })
            .unwrap()
        })
    });
    ui(cx, window, |window, cx| {
        window.click("nav-all", cx);
        window.click("quick-add", cx);
        window.input("ることのな", cx);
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
    assert_eq!(titles(cx), ["するのであ", "ることのな"]);

    ui(cx, window, |window, cx| window.click("tab-others", cx));
    cx.update(|cx| assert_eq!(view.read(cx).query.tab, Tab::Others));
    assert_eq!(titles(cx), ["ために諸国民と"]);

    // 詳細で自分を担当に足すと、未完了のタブへ移る
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
    ui(cx, window, |window, cx| window.click("p-assignees", cx));
    ui(cx, window, |window, cx| window.click(("p-as", 0usize), cx));
    let task = all_tasks(cx)
        .into_iter()
        .find(|t| t.title == "ために諸国民と")
        .unwrap();
    assert_eq!(task.assignee_ids.len(), 2);
    assert!(task.assignee_ids.contains(&phj6yuzl));
    assert!(titles(cx).is_empty());
    cx.update(|cx| assert_eq!(view.read(cx).counts.others, 0));
}

/// ワークスペースを入れ子で作り、タスクをあとから入れる。
#[gpui_kit::test]
fn nested_workspaces_and_filing_later(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());

    // 先に、どこにも入れないタスクを作る
    ui(cx, window, |window, cx| {
        window.click("nav-all", cx);
        window.click("quick-add", cx);
        window.input("権力は国民", cx);
        window.press("enter", cx);
    });
    let unfiled = all_tasks(cx).remove(0);

    // ワークスペースを作ると、そこへ移動する
    ui(cx, window, |window, cx| window.click("add-workspace", cx));
    // ダイアログは出ず、「新規ワークスペース」という名前で増えて、その行で名前を書ける
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.modal, Modal::None);
        assert!(view.workspace_naming.as_ref().is_some_and(|n| n.created));
    });
    let parent = store(cx, |s| s.workspaces().unwrap()).remove(0);
    assert_eq!(parent.name, malakt_mahoz::state::NEW_WORKSPACE_NAME);
    // 名前は全部選ばれているので、打つと置き換わる
    ui(cx, window, |window, cx| {
        assert!(window.find("workspace-name-input").visible());
        window.input("の安全と生存", cx);
        window.press("enter", cx);
    });
    let parent = store(cx, |s| s.workspaces().unwrap()).remove(0);
    assert_eq!(parent.name, "の安全と生存");
    cx.update(|cx| assert_eq!(view.read(cx).workspace_naming, None));
    cx.update(|cx| assert_eq!(view.read(cx).nav, Nav::Workspace(parent.id.clone())));

    // その中に子を作る
    ui(cx, window, |window, cx| {
        window.click(("ws-more", 0usize), cx)
    });
    for key in ["down", "down", "down", "enter"] {
        ui(cx, window, |window, cx| window.press(key, cx));
    }
    // ほかの場所を押しても保存される
    ui(cx, window, |window, cx| window.input("会場", cx));
    ui(cx, window, |window, cx| window.click("quick-add", cx));
    cx.update(|cx| assert_eq!(view.read(cx).workspace_naming, None));
    let all = store(cx, |s| s.workspaces().unwrap());
    let child = all
        .iter()
        .find(|w| w.name == "会場")
        .expect("は平和を維")
        .clone();
    assert_eq!(child.parent_id.as_deref(), Some(parent.id.as_str()));

    // 子の中で足したタスクは子に入る
    ui(cx, window, |window, cx| {
        window.click("quick-add", cx);
        window.input("法はかかる", cx);
        window.press("enter", cx);
    });
    let inside = store(cx, |s| s.tasks(&child.id, &TaskFilter::default()).unwrap());
    assert_eq!(inside.len(), 1);
    assert_eq!(inside[0].title, "法はかかる");

    // 親を開くと、子は見出しの行で出る。見出しを開くと、子のタスクも見える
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

    // 未所属のタスクを、あとから子のワークスペースに入れる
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
        assert!(view.visible.is_empty(), "反する一切の憲法法");
        assert!(view.selected.is_empty());
        assert_eq!(view.open_counts.get(&child.id), Some(&2));
    });

    // 何も打たずに Enter を押すと、「新規ワークスペース」のまま残る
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

    // 行のメニューの「名前を変更」も、その行で書く。空にして Enter を押すと、前の名前のまま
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
            .expect("に主権が国民に存");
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
    // Esc は書きかけを捨てる
    rename(cx);
    ui(cx, window, |window, cx| window.input("自覚するの", cx));
    ui(cx, window, |window, cx| window.press("escape", cx));
    cx.update(|cx| assert_eq!(view.read(cx).workspace_naming, None));
    assert_eq!(
        store(cx, |s| s.workspace(&added).unwrap()).name,
        malakt_mahoz::state::NEW_WORKSPACE_NAME
    );
    // 書いて Enter で変わる
    rename(cx);
    ui(cx, window, |window, cx| {
        window.input("ことを宣", cx);
        window.press("enter", cx);
    });
    assert_eq!(store(cx, |s| s.workspace(&added).unwrap()).name, "ことを宣");
}

/// ウィンドウを 2 枚開くと、片方の変更がもう片方にもすぐ出る。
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
        window.input("代表者を通じて行", cx);
        window.press("enter", cx);
    });
    ui(cx, second, |_, _| {});
    cx.update(|cx| {
        assert_eq!(first_view.read(cx).visible.len(), 1);
        assert_eq!(second_view.read(cx).visible.len(), 1);
        assert_eq!(second_view.read(cx).tasks[0].title, "代表者を通じて行");
    });

    // 2 枚目で詳細を開いているタスクを 1 枚目で消すと、2 枚目の詳細は閉じる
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

/// ロックを掛けると全部のウィンドウが隠れ、パスキーで確認できたときだけ開く。
#[gpui_kit::test]
fn lock_hides_every_window(cx: &mut TestAppContext) {
    start(cx);
    let (first, first_view) = open(cx, wide());
    let (_second, second_view) = open(cx, wide());

    enable_lock(cx);
    // ロックが無効なら「今すぐロック」は何もしないが、有効なら全部を隠す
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
            "ことを宣言しこの憲法を確定す"
        );
        assert!(first_view.read(cx).error.is_none());
    });
}

/// ロックの有効・無効は、パスキーで確認できたときだけ変わる。
#[gpui_kit::test]
fn lock_changes_only_after_the_passkey(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    let enabled = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).lock_enabled(cx));

    // パスキーのない端末では、有効にならない（開けなくなるのを防ぐ）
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
    cx.update(|cx| assert!(view.read(cx).unlocked(cx), "しその権力は国民の代表者が"));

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

/// 確認の答えを待っている間は、もう 1 つ確認を出さない。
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

/// ロックが無効なら「今すぐロック」をしても隠れない。
#[gpui_kit::test]
fn lock_now_while_disabled_does_nothing(cx: &mut TestAppContext) {
    start(cx);
    let (_window, view) = open(cx, wide());
    cx.update(db::lock_now);
    cx.run_until_parked();
    cx.update(|cx| assert!(view.read(cx).unlocked(cx)));
}

/// 同じデータベースのファイルを開いて、`a` を親、`b` を子のプロセスの代わりにつなぐ。
fn start_pair(a: &mut TestAppContext, b: &mut TestAppContext, path: &std::path::Path) {
    let ((to_child, parent_in), (to_parent, child_in)) = malakt_mahoz::ipc::wire::pair();
    a.update(|cx| malakt_mahoz::init(Store::open(path).unwrap(), cx));
    let me = a.update(|cx| malakt_mahoz::ipc::add_child(to_child, parent_in, cx));
    b.update(|cx| malakt_mahoz::ipc::attach_parent(to_parent, child_in, me, |_| {}, cx));
    b.update(|cx| malakt_mahoz::init(Store::open(path).unwrap(), cx));
    pump(a, b);
}

/// 親と子の間のやりとりが落ち着くまで回す。
fn pump(a: &mut TestAppContext, b: &mut TestAppContext) {
    for _ in 0..4 {
        a.run_until_parked();
        b.run_until_parked();
    }
}

fn unlocked(cx: &mut TestAppContext) -> bool {
    cx.update(|cx| db::shared(cx).read(cx).unlocked)
}

/// ロックは別のプロセスのウィンドウとも同じ。どのウィンドウでロックしても全部がロックし、
/// どのウィンドウで解除しても全部が開く。自動のロックは、どのウィンドウの操作からも数え直す。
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
    // 親で解除すると、子も開く
    a.update(db::unlock);
    pump(a, b);
    assert!(unlocked(b), "親で解除しても、子が開かない");
    // 子でロックすると、親もロックする
    b.update(db::lock_now);
    pump(a, b);
    assert!(
        !unlocked(a) && !unlocked(b),
        "子でロックしても、親がロックしない"
    );
    // 子のロックの画面でパスキーで確認すると、親も開く
    passkey(b, Ok(()));
    ui(b, window, |window, cx| window.click("unlock", cx));
    pump(a, b);
    b.update(|cx| assert!(view.read(cx).unlocked(cx)));
    assert!(unlocked(a), "子で解除しても、親が開かない");
    // 子のウィンドウの操作で、親の自動のロックまでの時間を数え直す
    a.update(|cx| db::shared(cx).update(cx, |db, _| db.last_input = 0));
    b.update(db::note_input);
    pump(a, b);
    let seen = a.update(|cx| db::shared(cx).read(cx).last_input);
    assert!(seen > 0, "子の操作が親に届かない");
    // 子は自分だけでは自動でロックしない（ほかのウィンドウの操作を知らない）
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

/// 追加のタスクの画面のウィンドウを、別のプロセスで開ける。画面の状態は親が受け取って保存し
/// （子はデータベースに書かない）、次の起動で戻す。子のウィンドウを閉じると一覧から外れ、
/// 終了の途中に閉じたものは次の起動で戻すので残す。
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
    // 親から頼まれた画面で、子のプロセスに開く
    let asked = session::WindowState {
        nav: "all".into(),
        q: "k3vq9mzt".into(),
        ..Default::default()
    };
    let arg = child::Open::Main(Some(Box::new(asked))).arg();
    let open = child::Open::parse(&arg).expect("自由のもたらす恵沢");
    b.update(|cx| child::open_here(&open, cx)).unwrap();
    pump(a, b);
    assert_eq!(
        saved(a),
        [
            ("home".to_owned(), String::new()),
            ("all".to_owned(), "k3vq9mzt".to_owned())
        ],
        "政府の行為によつて"
    );
    // 子のウィンドウで画面を変えると、親の一覧も変わる
    let (second, view) = b.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    pump(a, b);
    view.update(b, |view, cx| view.go(Nav::All, cx));
    pump(a, b);
    assert_eq!(saved(a).len(), 3);
    assert_eq!(saved(a)[2].0, "all", "主権が国民に存する");
    // 変わるたびには書き込まない。親が 5 分ごとに、子のウィンドウの画面もまとめて保存する
    assert_eq!(stored(a), 0);
    a.executor()
        .advance_clock(std::time::Duration::from_secs(5 * 60));
    pump(a, b);
    assert_eq!(stored(a), 3, "この憲法を確定する");
    // 子のウィンドウを閉じると、次の起動で戻す一覧から外れる
    drop(view);
    b.update(|cx| {
        second
            .update(cx, |_, window, _| window.remove_window())
            .unwrap()
    });
    pump(a, b);
    assert_eq!(saved(a).len(), 2, "国民の厳粛な信託");
    // 終了の途中に閉じたウィンドウは、次の起動で戻す
    a.update(session::quitting);
    let first = b.update(|cx| cx.windows()[0]);
    b.update(|cx| {
        first
            .update(cx, |_, window, _| window.remove_window())
            .unwrap()
    });
    pump(a, b);
    assert_eq!(saved(a).len(), 2, "その権威は国民に由来し");
    assert_eq!(stored(a), 2);
}

/// AI の画面のツールは、いちばん最近使ったタスクの画面のウィンドウで動く。そのウィンドウが別のプロセスに
/// あれば、そのプロセスで動かして答えを返す。あとで親のウィンドウを使えば、親で動かす。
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
        .update(|cx| ai_tools::run_view_tool_elsewhere("get_screen", &args, cx))
        .expect("恒久の平和を念願し");
    pump(a, b);
    let screen = answer
        .try_recv()
        .expect("崇高な理想を深く自覚する")
        .unwrap();
    let screen: serde_json::Value = serde_json::from_str(&screen).unwrap();
    assert_eq!(screen["shown"], "all", "公正と信義に信頼して");
    // 親のウィンドウを使うと、親で動かす
    a.update(|cx| ai_tools::register(main, main_view.downgrade(), cx));
    assert!(a
        .update(|cx| ai_tools::run_view_tool_elsewhere("get_screen", &args, cx))
        .is_none());
}

/// 親と子の間を、止めたり流したりできるつなぎ。`open` が false の間は、どちらへも届かない
/// （相手のプロセスが重い仕事で止まっていて、受け取りも返事もしないのと同じ）。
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

/// [`start_pair`] と同じだが、親と子の間に [`Gate`] を挟む。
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

/// 片方のプロセスが重い仕事で止まっている間も、もう片方のプロセスのウィンドウは返事を待たずに
/// 操作でき、描き続ける。止まっていた側が動き出すと、その間の変化が届く。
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
    // 親が止まっている間に、子のウィンドウで画面を変え、タスクを足して描く
    gate.open = false;
    view.update(b, |view, cx| view.go(Nav::All, cx));
    add(b, "q7xk2mvp");
    ui(b, second, |_, _| {});
    ui(b, second, |_, _| {});
    assert_eq!(
        b.update(|cx| view.read(cx).nav.clone()),
        Nav::All,
        "正当に選挙された国会"
    );
    assert_eq!(titles(b, &view), ["q7xk2mvp"], "代表者を通じて行動し");
    // 子が止まっている間も、親のウィンドウは同じように動く
    main_view.update(a, |view, cx| view.go(Nav::All, cx));
    add(a, "z4nw8rtc");
    ui(a, main, |_, _| {});
    assert_eq!(titles(a, &main_view).len(), 2, "われらとわれらの子孫");
    // 止まっている間の子の画面の変化は、親にまだ届いていない（親が知っているのは、開いたときの画面）
    let saved = |cx: &mut TestAppContext| -> Vec<String> {
        cx.update(|cx| session::saved(cx))
            .into_iter()
            .map(|s| s.nav)
            .collect()
    };
    assert_eq!(saved(a), ["all", "home"]);
    // 動き出すと、その間の変化が両方に届く
    gate.open = true;
    pump_gated(a, b, &gate);
    ui(b, second, |_, _| {});
    assert_eq!(saved(a), ["all", "all"], "諸国民との協和");
    assert_eq!(titles(b, &view).len(), 2, "自由のもたらす恵沢");
}

/// OS の通知は親のプロセスだけが出す。別のプロセスのウィンドウは通知を取り出さない
/// （どちらも取り出すと、同じ通知が 2 回出ることがある）。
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
    // 親のウィンドウを開く前に、子のウィンドウで通知を作る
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
    assert_eq!(pending(b), 1, "その福利は国民がこれを享受する");
    let (_main, _) = open(a, wide());
    pump(a, b);
    assert_eq!(pending(a), 0, "人類普遍の原理");
}

/// 別のプロセスのウィンドウでデータベースを書き換えると、親はすぐ（見張りの間隔を待たずに）読み直す。
/// 親が書き換えると、子もすぐ読み直す。タイマーとポモドーロも、どのウィンドウで動かしても同じ。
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
    // 子が書き換えると、親が読み直す
    b.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store.add_task_in(None, "q7zt3wkp").unwrap();
            cx.notify();
        })
    });
    pump(a, b);
    assert!(in_a.get() > 0, "子の変更で、親が読み直さない");
    // 親が書き換えると、子が読み直す
    let before = in_b.get();
    a.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store.add_task_in(None, "m2vx8rjd").unwrap();
            cx.notify();
        })
    });
    pump(a, b);
    assert!(in_b.get() > before, "親の変更で、子が読み直さない");
    // 子のウィンドウで動かしたタイマーとポモドーロは、親でもすぐ動いている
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
    // 親で止めると、子でも止まる
    a.update(|cx| {
        malakt_mahoz::timer::shared(cx)
            .update(cx, |t, cx| t.act(malakt_core::timer::Op::Pause, cx));
    });
    pump(a, b);
    b.update(|cx| assert!(!malakt_mahoz::timer::shared(cx).read(cx).timer.running()));
    // 書き換えていないのに、読み直し合い続けない
    let (a_now, b_now) = (in_a.get(), in_b.get());
    pump(a, b);
    assert_eq!((in_a.get(), in_b.get()), (a_now, b_now));
}

/// 上のバーを右クリックすると、ウィンドウのメニューが出る。「ロックする」は、ロックが無効なら
/// ロックの設定を開き、有効ならロックする。ロック中は「ロックする」を押せない。
#[gpui_kit::test]
fn header_menu_locks_the_app(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    // バーの、ボタンのない所（今の画面の名前のあたり）を右クリックする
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
    // ロックが無効なら、ロックを有効にする設定を開く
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

    // ロック中のメニューは、ウィンドウの操作だけ
    right_click_header(cx);
    ui(cx, window, |window, _| {
        assert!(window.try_find_by_label("閉じる").is_some());
        assert!(window.try_find_by_label("設定").is_none());
    });
    pick(cx, window, "ロックする");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
}

/// 画面の状態は、変わるたびには書き込まない。5 分ごとにまとめて保存し、終了を始めるときはすぐ保存する。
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
    // 画面を何度切り替えても、データベースには書かない
    for nav in [Nav::All, Nav::Home, Nav::All] {
        view.update(cx, |view, cx| view.go(nav, cx));
        cx.run_until_parked();
    }
    assert_eq!(navs(stored(cx)), before);
    // 次に戻す状態は、今の画面
    assert_eq!(navs(cx.update(|cx| session::saved(cx))), ["all"]);
    // 5 分たつと、まとめて 1 度保存する
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(5 * 60));
    cx.run_until_parked();
    assert_eq!(navs(stored(cx)), ["all"]);
    // 終了を始めるときは、待たずに保存する
    view.update(cx, |view, cx| view.go(Nav::Home, cx));
    cx.run_until_parked();
    assert_eq!(navs(stored(cx)), ["all"]);
    cx.update(session::quitting);
    assert_eq!(navs(stored(cx)), ["home"]);
}

/// 上のバーの右クリックの「常に最前面に表示」で、ウィンドウを最前面に出す。ヘッダーにピンが出て、
/// ピンを押すと元に戻る。状態はウィンドウごとに保存し、次の起動で開き直したウィンドウも最前面に出る。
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
        assert!(window.try_find("window-on-top").is_some(), "理でありこ");
    });
    // ほかのウィンドウは変わらない
    ui(cx, second, |window, _| {
        assert!(window.try_find("window-on-top").is_none());
    });
    let saved = cx.update(|cx| session::saved(cx));
    assert!(saved[0].on_top);
    assert!(!saved[1].on_top);

    // メニューの項目は「解除」に変わる
    right_click_header(cx);
    ui(cx, window, |window, _| {
        assert!(window.try_find_by_label("最前面の表示を解除").is_some());
        assert!(window.try_find_by_label("常に最前面に表示").is_none());
    });
    ui(cx, window, |window, cx| window.press("escape", cx));

    // ピンを押すと解除する
    ui(cx, window, |window, cx| window.click("window-on-top", cx));
    assert!(!cx.update(|cx| view.read(cx).on_top));
    ui(cx, window, |window, _| {
        assert!(window.try_find("window-on-top").is_none());
    });
    assert!(!cx.update(|cx| session::saved(cx))[0].on_top);

    // 2 枚目を最前面にして閉じ直すと、開き直したときも最前面に出る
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
    assert_eq!(pinned, 1, "2 愛する諸国民の公正と信");
}

/// ロックのキー（Ctrl+Shift+L / ⇧⌘L）は、ロックが無効ならロックの設定を開き、有効ならロックする。
/// Ctrl+L だけではロックしない（シェルやターミナルの「画面を消す」）。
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

/// ロックが無効なときにロックのキーを押すと、ロックの設定を開く。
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

/// 書き出したものを、空の別のアプリに取り込める。
#[gpui_kit::test]
fn export_then_import(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("書き出し.zip");
    start(cx);
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        window.click("nav-all", cx);
        window.click("quick-add", cx);
        window.input("人間相互の関係", cx);
        window.press("enter", cx);
    });
    cx.update(|cx| view.update(cx, |v, cx| v.export_to(&path, cx)));
    assert!(path.exists());
    cx.update(|cx| assert!(view.read(cx).notice.is_some()));

    // 中身を消してから取り込むと、元に戻る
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

    // 壊れたファイルはエラーを出して、何も変えない
    let broken = dir.path().join("broken.zip");
    std::fs::write(&broken, b"not a zip").unwrap();
    cx.update(|cx| view.update(cx, |v, cx| v.import_from(&broken, cx)));
    cx.update(|cx| assert!(view.read(cx).error.is_some()));
    assert_eq!(all_tasks(cx).len(), 1);
}

/// 狭いウィンドウでも、広いウィンドウでも、どの画面も描ける。
/// 「すべてのタスク」では、所属するワークスペースが行に出て、押すとそこへ移る。未所属の行には出ない。
#[gpui_kit::test]
fn all_tasks_show_their_workspace(cx: &mut TestAppContext) {
    start(cx);
    let child = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let s = &mut db.store;
            let parent = s.create_workspace(None, "の安全と生存").unwrap();
            let child = s.create_workspace(Some(&parent.id), "会場").unwrap();
            let draft = |title: &str| malakt_core::TaskDraft {
                title: title.into(),
                ..Default::default()
            };
            s.create_task(Some(&child.id), &draft("法はかかる"))
                .unwrap();
            s.create_task(None, &draft("久の平和を")).unwrap();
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
            (at("法はかかる"), at("久の平和を"))
        });
        ui(cx, window, |window, cx| {
            assert!(window.try_find(("home", unfiled)).is_none());
            window.click(("home", filed), cx);
        });
        cx.update(|cx| assert_eq!(view.read(cx).nav, Nav::Workspace(child.clone())));
        // ワークスペースの中の一覧には出さない
        ui(cx, window, |window, _| {
            assert!(window.try_find(("home", 0usize)).is_none())
        });
    }
}

/// ラベルはワークスペースごと。絞り込みのラベルには、開いているワークスペース（のいちばん上の親と、
/// その中のサブワークスペース）のタスクのラベルだけが出る。「すべてのタスク」には全部、未所属には
/// 未所属のタスクのものが出る。移った先にないラベルで絞り込んだままにしない。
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
            mk(s, Some(&a1.id), &["平和"]);
            mk(s, Some(&b.id), &["issue", "平和"]);
            mk(s, None, &["買い物"]);
            (a.id, a1.id, b.id)
        })
    });
    let (window, view) = open(cx, wide());
    let go = |cx: &mut TestAppContext, nav: Nav| {
        cx.update(|cx| view.update(cx, |v, cx| v.go(nav, cx)));
        cx.update(|cx| view.read(cx).categories.clone())
    };
    assert_eq!(go(cx, Nav::Workspace(a.clone())), ["PR", "平和"]);
    assert_eq!(go(cx, Nav::Workspace(a1.clone())), ["PR", "平和"]);
    assert_eq!(go(cx, Nav::Workspace(b.clone())), ["issue", "平和"]);
    assert_eq!(go(cx, Nav::Unfiled), ["買い物"]);
    assert_eq!(go(cx, Nav::All), ["PR", "issue", "平和", "買い物"]);

    // 絞り込みのラベルの欄が描ける
    ui(cx, window, |window, _| {
        assert!(window.find("f-category").visible())
    });

    // 移った先にもあるラベルなら、絞り込みはそのまま。ないラベルなら外す
    go(cx, Nav::Workspace(a.clone()));
    cx.update(|cx| {
        view.update(cx, |v, _| {
            v.query.category = Some("平和".into());
            v.refilter();
        })
    });
    go(cx, Nav::Workspace(b.clone()));
    cx.update(|cx| assert_eq!(view.read(cx).query.category.as_deref(), Some("平和")));
    cx.update(|cx| {
        view.update(cx, |v, _| {
            v.query.category = Some("issue".into());
            v.refilter();
        })
    });
    go(cx, Nav::Workspace(a1.clone()));
    cx.update(|cx| assert_eq!(view.read(cx).query.category, None));

    // ほかの場所（AI や別ウィンドウ）でラベルを付けると、開いているワークスペースの一覧に出る。
    // ほかのワークスペースには出ない
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let s = &mut db.store;
            let task = s
                .tasks(b.as_str(), &TaskFilter::default())
                .unwrap()
                .remove(0);
            let mut draft = malakt_core::TaskDraft::from(&task);
            draft.categories.push("諸国民".into());
            s.update_task(&task.id, &draft).unwrap();
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert_eq!(go(cx, Nav::Workspace(a.clone())), ["PR", "平和"]);
    assert_eq!(go(cx, Nav::Workspace(b)), ["issue", "平和", "諸国民"]);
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
                title: "するそも".into(),
                due: Some(malakt_core::view::today()),
                assignee_ids: vec![me.id],
                categories: vec!["れら".into()],
                priority: 1,
                ..Default::default()
            };
            let t = s.create_task(Some(&w.id), &d).unwrap();
            d.title = "民の".into();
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
        // 選択中の一括操作のバーと、詳細パネル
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
        // Esc は手前のものから順に閉じる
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

/// 狭いウィンドウでは、メニューを開いて行き先を選ぶと、メニューが閉じて中身が出る。
#[gpui_kit::test]
fn narrow_window_menu_opens_and_closes(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, win(520., 800.));

    // 最初はメニューが閉じている。メニューから一覧へ移ると、すぐタスクを足せる
    assert!(!cx.update(|cx| view.read(cx).sidebar_open));
    ui(cx, window, |window, cx| window.click("toggle-sidebar", cx));
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    ui(cx, window, |window, cx| {
        window.click("quick-add", cx);
        window.input("久の平和を", cx);
        window.press("enter", cx);
    });
    assert_eq!(all_tasks(cx).len(), 1);

    ui(cx, window, |window, cx| window.click("toggle-sidebar", cx));
    assert!(cx.update(|cx| view.read(cx).sidebar_open));

    // メニューを開いていても「閉じる」は押せる
    ui(cx, window, |window, cx| window.click("toggle-sidebar", cx));
    assert!(!cx.update(|cx| view.read(cx).sidebar_open));

    ui(cx, window, |window, cx| window.click("toggle-sidebar", cx));
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    cx.update(|cx| {
        let view = view.read(cx);
        assert!(!view.sidebar_open);
        assert_eq!(view.nav, Nav::All);
    });
    // 中身が出ているので、一覧のタスクを開ける
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
    assert!(cx.update(|cx| view.read(cx).panel.is_some()));
}

/// 詳細で担当者を選び、役（RACI）を付け、1 人ずつ完了にしていく。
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
        window.input("することを決", cx);
        window.press("enter", cx);
    });
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
    let id = all_tasks(cx).remove(0).id;
    let load = |cx: &mut TestAppContext| store(cx, |s| s.task(&id).unwrap());

    // 追加行から足したタスクの担当は自分。担当を押すと選ぶところが開く。
    // もう 1 人を足して 2 人を担当にすると、どちらも R から始まる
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

    // 自分に A を足し、zcqb7stwを C だけにする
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

    // 最後の 1 つの役は外せず、理由が出る
    ui(cx, window, |window, cx| {
        window.click(role_chip(theirs, Role::C), cx)
    });
    assert_eq!(load(cx).roles_of(&phj6yuzl).unwrap().to_string(), "C");
    cx.update(|cx| assert!(view.read(cx).error.is_some()));

    // A をzcqb7stwに移すと、自分の A は外れる
    ui(cx, window, |window, cx| {
        window.click(role_chip(theirs, Role::A), cx)
    });
    let t = load(cx);
    assert_eq!(t.roles_of(&me).unwrap().to_string(), "R");
    assert_eq!(t.roles_of(&phj6yuzl).unwrap().to_string(), "A,C");
    cx.update(|cx| assert!(view.read(cx).error.is_none()));

    // 「自分の役」で絞り込める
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

    // 1 人ずつ完了にする。全員そろうとタスクが完了になる
    ui(cx, window, |window, cx| window.click(("p-done", mine), cx));
    let t = load(cx);
    assert_eq!((t.status, t.done_count()), (Status::NeedsAction, (1, 2)));
    ui(cx, window, |window, cx| {
        window.click(("p-done", theirs), cx)
    });
    let t = load(cx);
    assert_eq!((t.status, t.done_count()), (Status::Completed, (2, 2)));

    // 1 人の分を取り消すと、タスクは進行中に戻る
    ui(cx, window, |window, cx| {
        window.click(("p-done", theirs), cx)
    });
    let t = load(cx);
    assert_eq!((t.status, t.done_count()), (Status::InProcess, (1, 2)));
    assert!(t.is_done_by(&me));
}

/// コメント欄: 書く、書き直す、メンション、レビューのスレッド、完了報告。
#[gpui_kit::test]
fn comments_edit_mention_review_and_report(cx: &mut TestAppContext) {
    start(cx);
    // コメント欄は詳細の下のほうにあるので、縦に長いウィンドウで開く
    let (window, view) = open(cx, win(1280., 2400.));
    let phj6yuzl = cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| {
                s.create_task(
                    None,
                    &malakt_core::TaskDraft {
                        title: "代表者がこ".into(),
                        description: "確保し政府。**本文**を書く。".into(),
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

    // `@` を打つと候補が出て、選ぶと名前が入る
    write(cx, "諸国民との協和 @z");
    ui(cx, window, |window, cx| {
        window.click(("mention", 0usize), cx)
    });
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).inputs.comment.read(cx).value().as_ref(),
            "諸国民との協和 @zcqb7stwn3vypxli "
        );
    });
    ui(cx, window, |window, cx| window.click("comment-submit", cx));
    let list = comments(cx);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].mentions, std::slice::from_ref(&phj6yuzl));
    assert!(!list[0].review);
    cx.update(|cx| assert_eq!(view.read(cx).inputs.comment.read(cx).value().as_ref(), ""));

    // 「編集」で、本文がその場で入力欄になる（下のコメント欄はそのまま）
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
            "諸国民との協和 @zcqb7stwn3vypxli"
        );
        assert_eq!(view.inputs.comment.read(cx).value().as_ref(), "");
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find(("comment-edit-input", 0usize)).is_some());
    });
    rewrite(cx, "が起ることのないやうに");
    ui(cx, window, |window, cx| {
        window.click(("comment-edit-save", 0usize), cx)
    });
    let list = comments(cx);
    assert_eq!(list[0].body, "が起ることのないやうに");
    assert!(list[0].mentions.is_empty());
    cx.update(|cx| assert_eq!(view.read(cx).editing_comment, None));
    ui(cx, window, |window, _| {
        assert!(window.try_find(("comment-edit-input", 0usize)).is_none());
    });

    // キャンセルと Esc では、本文は変わらない
    ui(cx, window, |window, cx| {
        window.click(("edit-comment", 0usize), cx)
    });
    rewrite(cx, "に存するこ");
    ui(cx, window, |window, cx| {
        window.click(("comment-edit-cancel", 0usize), cx)
    });
    assert_eq!(body(cx), "が起ることのないやうに");
    cx.update(|cx| assert_eq!(view.read(cx).editing_comment, None));
    ui(cx, window, |window, cx| {
        window.click(("edit-comment", 0usize), cx)
    });
    rewrite(cx, "に存するこ");
    ui(cx, window, |window, cx| window.press("escape", cx));
    assert_eq!(body(cx), "が起ることのないやうに");
    cx.update(|cx| assert_eq!(view.read(cx).editing_comment, None));

    // Ctrl / ⌘ + Enter で保存する
    ui(cx, window, |window, cx| {
        window.click(("edit-comment", 0usize), cx)
    });
    rewrite(cx, "キーで保存");
    ui(cx, window, |window, cx| window.press("secondary-enter", cx));
    assert_eq!(body(cx), "キーで保存");
    cx.update(|cx| assert_eq!(view.read(cx).editing_comment, None));

    // ほかの場所を押しても保存する
    ui(cx, window, |window, cx| {
        window.click(("edit-comment", 0usize), cx)
    });
    rewrite(cx, "な信託によるも");
    ui(cx, window, |window, cx| window.click("detail-title", cx));
    assert_eq!(body(cx), "な信託によるも");
    cx.update(|cx| assert_eq!(view.read(cx).editing_comment, None));
    cx.update_window(window, |_, _, cx| {
        view.update(cx, |v, cx| {
            v.editing = None;
            cx.notify();
        })
    })
    .unwrap();

    // 説明の選択範囲に付けるレビューコメント
    let anchor = malakt_mahoz::anchor_at("確保し政府。**本文**を書く。", 18..28);
    assert_eq!(anchor.exact, "**本文**");
    assert_eq!(anchor.prefix, "確保し政府。");
    assert_eq!(anchor.suffix, "を書く。");
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| v.set_pending_anchor(anchor.clone(), window, cx))
    })
    .unwrap();
    write(cx, "全土にわたつて自由");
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

    // 返信して、解決済みにし、再開する
    ui(cx, window, |window, cx| {
        window.click(("thread-reply", root_ix), cx)
    });
    write(cx, "戦争の惨禍");
    ui(cx, window, |window, cx| window.click("comment-submit", cx));
    let list = comments(cx);
    let reply = list.iter().find(|c| c.reply_to.is_some()).expect("返信");
    assert_eq!(reply.reply_to.as_deref(), Some(root.id.as_str()));
    ui(cx, window, |window, cx| {
        window.click(("thread-resolve", root_ix), cx)
    });
    assert!(comments(cx)[root_ix].resolved_at.is_some());
    // 解決済みはたためて、開ける
    ui(cx, window, |window, cx| {
        window.click(("thread-toggle", root_ix), cx)
    });
    cx.update(|cx| assert!(view.read(cx).expanded_threads.contains(&root.id)));
    ui(cx, window, |window, cx| {
        window.click(("thread-resolve", root_ix), cx)
    });
    assert!(comments(cx)[root_ix].resolved_at.is_none());

    // 文書全体へのレビューコメント
    write(cx, "会における代表者を通");
    ui(cx, window, |window, cx| window.click("comment-review", cx));
    let list = comments(cx);
    assert_eq!(list.iter().filter(|c| c.is_thread_root()).count(), 2);
    assert!(list.iter().any(|c| c.review && c.anchor.is_none()));

    // 完了にしてコメントすると、完了報告として残る
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.ask_status(&id, window, cx);
            v.inputs
                .status_comment
                .update(cx, |s, cx| s.set_value("は正当に選挙", window, cx));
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
    assert_eq!(report.body, "は正当に選挙");
    assert_eq!(
        store(cx, |s| s.task(&id).unwrap()).status,
        Status::Completed
    );
    ui(cx, window, |_, _| {});
}

/// 説明の本文を押すと編集になり、入力欄は「書く」「プレビュー」で切り替えられる。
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
                        title: "代表者がこ".into(),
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

    // 説明の本文を押すと、元の文のまま編集になる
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

    // プレビューにすると入力欄が消えて本文が描かれ、「書く」で入力欄に戻る
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.inputs
                .description
                .update(cx, |s, cx| s.set_value("**の憲**\n- らす", window, cx))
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
    // プレビューのままでも保存でき、次に編集するときは「書く」から始まる
    ui(cx, window, |window, cx| window.click("desc-preview", cx));
    ui(cx, window, |window, cx| window.click("desc-save", cx));
    assert_eq!(
        store(cx, |s| s.task(&id).unwrap()).description,
        "**の憲**\n- らす"
    );
    cx.update(|cx| assert_eq!(view.read(cx).editing, None));
    ui(cx, window, |window, cx| window.click("desc-edit", cx));
    cx.update(|cx| assert!(!view.read(cx).previewing.contains(&Compose::Description)));
    ui(cx, window, |window, cx| window.click("desc-cancel", cx));

    // コメント欄: 空のプレビュー、書いてからのプレビュー、送ると「書く」に戻る
    ui(cx, window, |window, cx| window.click("comment-preview", cx));
    ui(cx, window, |window, _| {
        assert!(window.find("comment-preview-body").visible());
    });
    ui(cx, window, |window, cx| window.click("comment-write", cx));
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.inputs
                .comment
                .update(cx, |s, cx| s.set_value("自覚する\n迫と偏狭", window, cx))
        })
    })
    .unwrap();
    ui(cx, window, |window, cx| window.click("comment-preview", cx));
    ui(cx, window, |window, cx| window.click("comment-submit", cx));
    let comments = store(cx, |s| s.comments(&id).unwrap());
    assert_eq!(comments[0].body, "自覚する\n迫と偏狭");
    cx.update(|cx| assert!(!view.read(cx).previewing.contains(&Compose::Comment)));
}

/// ファイルを添付し、保存し、消せる。大きすぎるファイルは断る。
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
                        title: "選挙された国会".into(),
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
    let estimate = dir.path().join("の行為に.txt");
    std::fs::write(&estimate, "合計 12,000 深\n".repeat(200)).unwrap();
    let copy = dir.path().join("ので.txt");
    std::fs::copy(&estimate, &copy).unwrap();
    let huge = dir.path().join("huge.bin");
    std::fs::File::create(&huge)
        .unwrap()
        .set_len(malakt_core::MAX_ATTACHMENT_BYTES + 1)
        .unwrap();
    // 詳細の上に落とすと添付になる
    drop_on(
        cx,
        window,
        "detail-panel",
        vec![estimate.clone(), copy.clone(), huge.clone()],
    );
    cx.run_until_parked();
    // 大きすぎるものだけ断り、ほかは入る
    let attachments = store(cx, |s| s.attachments(&id).unwrap());
    assert_eq!(
        attachments
            .iter()
            .map(|a| a.name.as_str())
            .collect::<Vec<_>>(),
        ["の行為に.txt", "ので.txt"]
    );
    cx.update(|cx| {
        let view = view.read(cx);
        assert!(view.error.as_ref().is_some_and(|e| e.contains("huge.bin")));
        assert_eq!(view.detail.as_ref().unwrap().attachments.len(), 2);
        // 同じ中身は 1 つ分、しかも圧縮されている
        let used = view.usage(cx).attachment_bytes;
        assert!(used > 0 && used < attachments[0].size / 2, "{used}");
    });

    // 保存すると、元と同じ中身が出てくる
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

    // 開くための写しは一時フォルダーに出し、まとめて消せる
    let opened = cx.update(|cx| view.read(cx).opened_copy(&attachments[0].id, cx).unwrap());
    assert_eq!(opened.file_name().unwrap(), "の行為に.txt");
    assert_eq!(
        std::fs::read(&opened).unwrap(),
        std::fs::read(&estimate).unwrap()
    );
    cx.update(|cx| db::shared(cx).read(cx).clear_opened());
    assert!(!opened.exists());

    ui(cx, window, |window, cx| {
        window.click(("att-del", 0usize), cx)
    });
    ui(cx, window, |window, cx| {
        window.click(("att-del", 0usize), cx)
    });
    assert!(store(cx, |s| s.attachments(&id).unwrap()).is_empty());
    cx.update(|cx| assert_eq!(view.read(cx).usage(cx).attachment_bytes, 0));
}

/// 同期しているタスクでは、詳細に担当者の役を出さない。同期していないタスクには出す。
#[gpui_kit::test]
fn synced_tasks_hide_roles(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    let (synced, local) = cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| {
                let synced = s.create_workspace(None, "民は")?.id;
                let local = s.create_workspace(None, "家")?.id;
                let account = s.add_caldav_account(
                    "https://dav.ij8nrifm.example/dav/",
                    "me",
                    "",
                    &[],
                    &[malakt_core::caldav::Found {
                        href: "/dav/cal/".into(),
                        name: "民は".into(),
                        read_only: false,
                    }],
                )?;
                let cal = s.caldav_calendars(&account.id)?.remove(0);
                s.link_caldav_calendar(&cal.id, Some(&synced))?;
                let me = s.create_person("自分", true)?.id;
                for ws in [&synced, &local] {
                    let draft = malakt_core::TaskDraft {
                        title: "恵沢を確保".into(),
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
    // 同期していないタスクには役を出す
    open_task(cx, &local);
    assert!(has_id(cx, window, ("p-roles", 0usize)));
    assert!(has_id(cx, window, ("p-role", 0usize)));

    // 同期しているタスクには役を出さない。担当の選び方はそのまま
    cx.update(|cx| view.update(cx, |v, cx| v.close_panel(cx)));
    cx.run_until_parked();
    open_task(cx, &synced);
    assert!(has_id(cx, window, ("p-as", 0usize)));
    assert!(!has_id(cx, window, ("p-roles", 0usize)));
    assert!(!has_id(cx, window, ("p-role", 0usize)));
}

/// ワークスペースの設定で決めた既定値が、そこで足すタスクに入る。
#[gpui_kit::test]
fn workspace_defaults_fill_new_tasks(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    let (ws, phj6yuzl) = cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| {
                Ok((
                    s.create_workspace(None, "の安全と生存")?.id,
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

    // 正しくない日付は保存せず、ダイアログに理由を出す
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
    // 全角で入れても読む
    set(cx, |v| &v.inputs.def_days, "－７");
    set(cx, |v| &v.inputs.def_time, "18:00");
    ui(cx, window, |window, cx| {
        window.click(("def-as", 1usize), cx)
    });
    ui(cx, window, |window, cx| {
        window.click(("def-prio", 1usize), cx)
    });
    set(cx, |v| &v.inputs.def_categories, "権力、会場, 権力");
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
    assert_eq!(saved.categories, ["権力", "会場"]);
    assert_eq!(
        store(cx, |s| s.workspace(&ws).unwrap()).date.as_deref(),
        Some("2027-01-03")
    );

    set(cx, |v| &v.inputs.quick_add, "国民との協和に");
    ui(cx, window, |window, cx| {
        window.click("quick-add-submit", cx)
    });
    let task = all_tasks(cx).remove(0);
    assert_eq!(task.due.as_deref(), Some("2026-12-27 18:00"));
    assert_eq!(task.assignee_ids, std::slice::from_ref(&phj6yuzl));
    assert_eq!(task.priority, 1);
    assert_eq!(task.categories, ["会場", "権力"]);

    // 開き直すと、保存した値が入っている
    ui(cx, window, |window, cx| window.click("ws-settings", cx));
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.inputs.def_days.read(cx).value().as_ref(), "-7");
        assert_eq!(
            view.defaults_draft.assignee_ids,
            std::slice::from_ref(&phj6yuzl)
        );
    });

    // ワークスペースの外で足すタスクには、既定値は入らない。担当は自分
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

/// 1 つのタスクをほかのワークスペースにも表示し、片方から外せる。
#[gpui_kit::test]
fn task_shown_in_two_workspaces(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, win(1280., 2400.));
    let (event, press) = cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| {
                let event = s.create_workspace(None, "の安全と生存")?.id;
                let press = s.create_workspace(None, "会に")?.id;
                s.add_task_in(Some(&event), "深く自覚す")?;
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
    // 候補は「広報」だけ（いまの場所は出ない）
    ui(cx, window, |window, cx| {
        window.click(("link-to", 1usize), cx)
    });
    let task = store(cx, |s| s.task(&id).unwrap());
    assert_eq!(task.linked_workspace_ids, std::slice::from_ref(&press));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));

    // どちらの一覧にも出て、全体では 1 件
    go(cx, &press);
    assert_eq!(shown(cx), 1);
    assert_eq!(all_tasks(cx).len(), 1);

    // 削除のダイアログから「ここから外すだけ」を選ぶと、タスクは残る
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

    // 詳細の「外す」でも外せる。入っている場所を外すと、表示先に入れ直す
    go(cx, &event);
    cx.update(|cx| view.update(cx, |v, cx| v.write(cx, |s| s.link_task(&id, &press))));
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
    ui(cx, window, |window, cx| window.click("unlink-home", cx));
    let task = store(cx, |s| s.task(&id).unwrap());
    assert_eq!(task.workspace_id.as_deref(), Some(press.as_str()));
    assert!(task.linked_workspace_ids.is_empty());
    assert_eq!(shown(cx), 0);
}

/// 選んだタスクの期限・担当者・ラベルをまとめて変え、項目を入れてタスクを作れる。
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

    // 1 行目を選び、Shift つきで 3 行目を押すと、あいだもまとめて選ばれる
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.click_select(&shown[0], false, cx);
            v.click_select(&shown[2], true, cx);
        })
    });
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(view.read(cx).selected_ids(), shown[..3]));

    // 期限: 選ばずに変更すると断り、ダイアログを開いたままにする
    ui(cx, window, |window, cx| window.click("bulk-due", cx));
    ui(cx, window, |window, cx| window.click("bulk-due-submit", cx));
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.modal, Modal::BulkDue);
        assert!(view.error.is_some());
    });
    // ダイアログの中のカレンダーの日付の欄に書いて Enter で変える
    ui(cx, window, |window, cx| {
        window.click("pick-date-input", cx);
        window.input("2026/12/24 午後6時", cx);
        window.press("enter", cx);
    });
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
    let due = |cx: &mut TestAppContext, id: &str| store(cx, |s| s.task(id).unwrap().due);
    assert_eq!(due(cx, &shown[1]).as_deref(), Some("2026-12-24 18:00"));
    assert_eq!(due(cx, &shown[3]), None);

    // 担当者: 追加してから、置き換えで空にする。
    // 自分も足すので、担当外のタブへは移らず、選んだまま続けられる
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

    // ラベル: 足して、片方を外す
    ui(cx, window, |window, cx| window.click("bulk-categories", cx));
    set(cx, |v| &v.inputs.bulk_categories, "権力、会場");
    ui(cx, window, |window, cx| {
        window.click("bulk-categories-submit", cx)
    });
    ui(cx, window, |window, cx| window.click("bulk-categories", cx));
    ui(cx, window, |window, cx| {
        window.click(("bulk-cat-mode", 1usize), cx)
    });
    set(cx, |v| &v.inputs.bulk_categories, "権力");
    ui(cx, window, |window, cx| {
        window.click("bulk-categories-submit", cx)
    });
    assert_eq!(
        store(cx, |s| s.task(&shown[0]).unwrap().categories),
        ["会場"]
    );

    // 期限をなくす
    ui(cx, window, |window, cx| window.click("bulk-due", cx));
    ui(cx, window, |window, cx| window.click("bulk-due-clear", cx));
    assert_eq!(due(cx, &shown[0]), None);

    // 書きかけのタイトルがあれば、ダイアログなしでそのタイトルで作り、詳細を開く
    set(cx, |v| &v.inputs.quick_add, "選挙された国会");
    ui(cx, window, |window, cx| window.click("new-task-open", cx));
    let made = all_tasks(cx)
        .into_iter()
        .find(|t| t.title == "選挙された国会")
        .unwrap();
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.modal, Modal::None);
        assert_eq!(view.panel.as_deref(), Some(made.id.as_str()));
        assert_eq!(view.editing, None);
        assert_eq!(view.inputs.quick_add.read(cx).value().as_ref(), "");
    });

    // 何も書いていなければ「新規タスク」で作り、詳細でそのままタイトルを書く
    // （詳細は入力欄に重なるので、先に閉じる）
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
    // タイトルは全部選ばれているので、打つと置き換わる
    ui(cx, window, |window, cx| {
        window.input("関係を支配する崇", cx);
        window.press("enter", cx);
    });
    cx.run_until_parked();
    assert_eq!(
        store(cx, |s| s.task(&added.id).unwrap()).title,
        "関係を支配する崇"
    );
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.editing, None);
        assert_eq!(view.naming_task, None);
    });
    // 書き終えたあとも Esc を受けられて、詳細が閉じる
    ui(cx, window, |window, cx| window.press("escape", cx));
    cx.update(|cx| assert_eq!(view.read(cx).panel, None));

    // Esc で取り消すと、「新規タスク」のまま残る
    ui(cx, window, |window, cx| window.click("new-task-open", cx));
    ui(cx, window, |window, cx| window.input("国民は恒久の平", cx));
    ui(cx, window, |window, cx| window.press("escape", cx));
    cx.run_until_parked();
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.editing, None);
        assert_eq!(view.naming_task, None);
    });
    let titles: Vec<String> = all_tasks(cx).into_iter().map(|t| t.title).collect();
    assert!(titles.contains(&malakt_mahoz::state::NEW_TASK_TITLE.to_owned()));
    assert!(!titles.contains(&"国民は恒久の平".to_owned()));
}

/// 期限が今日のタスクは、通知の一覧と OS の通知に 1 回だけ出る。
#[gpui_kit::test]
fn due_today_reaches_the_notice_list_and_the_os(cx: &mut TestAppContext) {
    start(cx);
    let today = malakt_core::view::today();
    let task = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let me = db.store.create_person("自分", true).unwrap();
            let draft = malakt_core::TaskDraft {
                title: "表者を通じて".into(),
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
    assert_eq!(shown[0].title.as_ref(), "「表者を通じて」の期限は今日です");
    cx.update(|cx| assert_eq!(view.read(cx).unread_notices, 1));

    // ウィンドウを増やしても、読み直しても、同じ通知は出し直さない
    let (_second, second_view) = open(cx, wide());
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| s.create_person("zcqb7stw", false))
        })
    });
    cx.run_until_parked();
    assert_eq!(cx.shown_system_notifications().len(), 1);
    cx.update(|cx| assert_eq!(second_view.read(cx).unread_notices, 1));

    // 一覧のチェックボックスで、一覧を開いたままタスクを完了にして既読にする。もう一度押すと戻る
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

    // 一覧から開くと、そのタスクの詳細が出る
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

/// 設定の「通知」で、ほかの人が完了にしたときに知らせるかを、役・担当者・ワークスペースで選ぶ。
/// オフにすると細かい行は隠れる。担当者とワークスペースは重ねた一覧で、押すたびに入れる・外す。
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
            db.store.create_workspace(Some(&event.id), "の協").unwrap();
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

    // 役は R・A・C・I を押すたびに入れる・外す。最後の 1 つは外れない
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

    // 担当者は、自分を除いた一覧。押すと「知らせない」になる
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

    // ワークスペースは、親を外すとサブワークスペースも外れて見える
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

    // 知らせるときを選ぶ
    ui(cx, window, |window, cx| window.click("done-when", cx));
    pick(cx, window, When::Finished.label());
    assert_eq!(notices(cx).when, When::Finished);

    // オフにすると細かい行は隠れ、オンに戻すと前の選び方のまま出る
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

/// 設定の「通知」で、期限をいつ知らせるかを選ぶ。選んだ時刻が来ていれば、すぐ OS の通知が出る。
/// タスクの詳細の「通知」のメニューでは、そのタスクだけを変え、標準に戻せる。
#[gpui_kit::test]
fn due_alert_timing_can_be_chosen(cx: &mut TestAppContext) {
    use malakt_core::alert::TaskAlerts;
    use malakt_mahoz::state::CustomizeSection;
    start(cx);
    // 2 時間後（分は切り捨て）が期限のタスク
    let due = (chrono::Local::now() + chrono::Duration::hours(2))
        .format("%Y-%m-%d %H:%M")
        .to_string();
    let task = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let me = db.store.create_person("自分", true).unwrap();
            let draft = malakt_core::TaskDraft {
                title: "平和".into(),
                due: Some(due.clone()),
                assignee_ids: vec![me.id],
                ..Default::default()
            };
            db.store.create_task(None, &draft).unwrap()
        })
    });
    let (window, view) = open(cx, wide());
    cx.run_until_parked();
    // 標準は期限ちょうどなので、まだ知らせない
    assert!(cx.shown_system_notifications().is_empty());

    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.open_appearance(window, cx);
            v.show_appearance_section(CustomizeSection::Notices, window, cx);
        })
    });
    // 「2 時間前」を足すと、その時刻はもう来ているので、すぐ知らせる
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
        shown[0].title.starts_with("「平和」の期限は"),
        "{}",
        shown[0].title
    );
    // 日付だけの期限の側と時刻も変えられる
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

    // タスクの詳細では、そのタスクだけを変える。標準から始まる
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

/// 開いているメニューの中の、`label` の項目を押す。
fn pick(cx: &mut TestAppContext, window: AnyWindowHandle, label: &str) {
    ui(cx, window, |window, cx| {
        let center = window.find_by_label(label).bounds().center();
        window.pointer_move(center, None, cx);
        window.pointer_down(center, MouseButton::Left, cx);
        window.pointer_up(center, MouseButton::Left, cx);
    });
}

/// ロック中も OS の通知は届く。押すと解除を求め、解除したらそのタスクを開く。
#[gpui_kit::test]
fn notices_arrive_while_locked(cx: &mut TestAppContext) {
    start(cx);
    let today = malakt_core::view::today();
    let task = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let draft = malakt_core::TaskDraft {
                title: "確保し政府の".into(),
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
    assert_eq!(shown[0].title.as_ref(), "「確保し政府の」の期限は今日です");

    // 押すと解除を求め、通ったらそのタスクを開く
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
    // 解除しても、同じ通知は出し直さない
    assert_eq!(cx.shown_system_notifications().len(), 1);
}

/// ロック中にコメントの通知が来たら、本文は出さない。「タイトルを出さない」にすると、1 行も出さない。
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
                    .redeem_ticket(&ticket.secret, "享受するこれは人類普")
                    .unwrap();
                cx.notify();
            })
        });
        cx.run_until_parked();
    };
    cx.update(db::lock_now);
    cx.run_until_parked();
    comment(cx, "託によるもの");
    let shown = cx.shown_system_notifications();
    assert_eq!(shown.len(), 1);
    assert!(
        shown[0].title.contains("託によるもの"),
        "{}",
        shown[0].title
    );
    assert_eq!(shown[0].body.as_ref(), "", "その福利は国民がこれを享");

    cx.update(|cx| {
        view.update(cx, |v, cx| {
            assert!(v.set_locked_notices(lock::LockedNotices::Hidden, cx))
        })
    });
    comment(cx, "を維持し専制と");
    let shown = cx.shown_system_notifications();
    assert_eq!(shown.len(), 2);
    assert_eq!(shown[1].title.as_ref(), "新しい通知があります");
    assert_eq!(shown[1].body.as_ref(), "");
}

/// 「設定」の左のページ。
fn page_nav(page: malakt_mahoz::state::SettingsPage) -> (&'static str, usize) {
    (
        "settings-page",
        malakt_mahoz::state::SettingsPage::ALL
            .iter()
            .position(|p| *p == page)
            .unwrap(),
    )
}

/// 「設定」の左で、開いているページの下に並ぶ見出し。
fn section_nav(section: malakt_mahoz::state::CustomizeSection) -> (&'static str, usize) {
    (
        "customize-nav",
        malakt_mahoz::state::CustomizeSection::ALL
            .iter()
            .position(|s| *s == section)
            .unwrap(),
    )
}

/// 「設定」のロックで、自動でロックするまでの時間と、ロック中の通知をメニューから選ぶ。
/// 操作がないまま選んだ時間が過ぎるとロックし、操作すると数え直す。
#[gpui_kit::test]
fn auto_lock_after_the_chosen_minutes(cx: &mut TestAppContext) {
    use malakt_mahoz::state::CustomizeSection;
    start(cx);
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_lock_settings(window, cx))
    });
    // 「設定」がロックのカテゴリで開く
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.modal, Modal::Appearance);
        assert_eq!(v.appearance_section, CustomizeSection::Lock);
    });
    // ロックが無効なうちは、時間と通知の行は出ない
    ui(cx, window, |window, _| {
        assert!(window.try_find("auto-lock").is_none());
        assert!(window.try_find("locked-notices").is_none());
    });

    // 「パスキー」を選んで有効にする（パスキーで確認する）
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

    // 選んであるほうをもう一度押しても、何も聞かない
    let again = passkey(cx, Ok(()));
    ui(cx, window, |window, cx| window.click("lock-passkey", cx));
    assert!(again.lock().unwrap().is_empty());

    // 時間はその場のメニューで選ぶ
    ui(cx, window, |window, cx| window.click("auto-lock", cx));
    pick(cx, window, "15 分");
    cx.update(|cx| assert_eq!(view.read(cx).auto_lock(cx), Some(15)));
    // ロック中の通知は、ロックの下に並ぶ
    ui(cx, window, |window, cx| window.click("locked-notices", cx));
    pick(cx, window, "タイトルを出さない");
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).locked_notices(cx),
            lock::LockedNotices::Hidden
        )
    });

    // 15 分たつ前はロックしない。過ぎたらロックする
    let last = cx.update(|cx| db::shared(cx).read(cx).last_input);
    cx.update(|cx| db::lock_if_idle(last + 15 * 60 - 1, cx));
    cx.update(|cx| assert!(view.read(cx).unlocked(cx)));
    cx.update(|cx| db::lock_if_idle(last + 15 * 60, cx));
    cx.run_until_parked();
    cx.update(|cx| assert!(!view.read(cx).unlocked(cx)));

    // 解除したら、そこから数え直す
    passkey(cx, Ok(()));
    ui(cx, window, |window, cx| window.click("unlock", cx));
    let unlocked_at = cx.update(|cx| db::shared(cx).read(cx).last_input);
    assert!(unlocked_at >= last);
    cx.update(|cx| db::lock_if_idle(unlocked_at + 15 * 60 - 1, cx));
    cx.update(|cx| assert!(view.read(cx).unlocked(cx)));

    // マウスを動かすと、数え直す
    cx.update(|cx| db::shared(cx).update(cx, |db, _| db.last_input = 0));
    ui(cx, window, |window, cx| {
        window.pointer_move(Point::new(px(200.), px(200.)), None, cx)
    });
    let moved = cx.update(|cx| db::shared(cx).read(cx).last_input);
    assert!(moved > 0, "しわれらとわれらの子孫のた");
    // キーを押しても、数え直す
    cx.update(|cx| db::shared(cx).update(cx, |db, _| db.last_input = 0));
    cx.simulate_keystrokes(window, "a");
    let typed = cx.update(|cx| db::shared(cx).read(cx).last_input);
    assert!(typed > 0, "に基くものであるわれらは");

    // 「しない」にすると、いくら待ってもロックしない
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

    // 「なし」を選ぶと、パスキーで確認してから無効にする。時間と通知の行は消える
    let asked = passkey(cx, Ok(()));
    ui(cx, window, |window, cx| window.click("lock-none", cx));
    assert_eq!(*asked.lock().unwrap(), ["ロックを無効にする"]);
    cx.update(|cx| assert!(!view.read(cx).lock_enabled(cx)));
    ui(cx, window, |window, _| {
        assert!(window.try_find("auto-lock").is_none());
        assert!(window.try_find("locked-notices").is_none());
    });
}

/// MCP の HTTP のサーバーとクリップボードはプロセスに 1 つずつで、セキュリティの画面はどちらも使う
/// （HTTP の状態で区画の高さが変わる）。セキュリティの画面のテストは 1 つずつ動かす。
static SECURITY_TESTS: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// 設定の「アクセスキー」で、アクセスキーを発行し、名前を付け、できることを変え、失効させる。
/// 一覧には状態を文字で出し、押すと詳細を開く。キーの文字列は発行したキーの詳細にだけ出る。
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

    // 「アクセスキーを発行」で「新規アクセスキー」が増え、その詳細でそのまま名前を書ける。
    // キーの文字列は詳細の上に出る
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
    // 発行したキーで、外からつなげる
    let check = |cx: &mut TestAppContext, secret: &str| {
        cx.update(|cx| {
            db::shared(cx).update(cx, |db, _| {
                access::check(&mut db.store, Some(secret), 1_000).unwrap()
            })
        })
    };
    let grant = check(cx, &secret).unwrap();
    assert!(!grant.read_only);

    // コピーのボタンは、キーと、Claude Code に登録するコマンド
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

    // できることは「読み書き」「読み取りのみ」から選ぶ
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
    // ロック中は「アクセスを許可する」「アクセスを不可能にする」から選ぶ。標準は不可能。
    // ロックが無効なら、パスキーは聞かない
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
    // ロックが有効なら、許可するときだけパスキーで確かめる。断ったら変えない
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

    // 文字列は ✕ で隠すと、もう出ない
    ui(cx, window, |window, cx| window.click("access-key-hide", cx));
    ui(cx, window, |window, _| {
        assert!(window.try_find("access-key-secret").is_none())
    });

    // Esc で一覧に戻る。一覧の行には、できること・ロック中・使える時間・今使えるかを文字で出す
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

    // 行を押して詳細を開き、「ローテート」のメニューで新しいキーにする。
    // 設定はそのままで、前のキーは使えなくなり、新しいキーの文字列が 1 回だけ出る
    ui(cx, window, |window, cx| {
        window.click(("access-key", 0usize), cx)
    });
    let before = keys(cx).remove(0);
    // ロック中も使えるキーは、ロックが有効ならパスキーで確かめる。断ったら何も変えない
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

    // 「失効させる」のメニューで失効させる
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

    // 発行したキーの文字列は、設定を閉じると消える（Esc は詳細、設定の順に閉じる）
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

/// 設定の「MCP の接続」で、キーなしの接続の決まりを足し・変え・外す。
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
    // 最初は「読み書き・いつでも」の 1 つ（アクセスキーを入れる前と同じ）
    assert_eq!(rules(cx).len(), 1);
    ui(cx, window, |window, _| {
        assert!(window.find(("keyless", 0usize)).visible());
        assert!(window.try_find("keyless-none").is_none());
    });
    // 押すと詳細。読み取りのみにして、平日だけにする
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
    // 「←」で一覧に戻る
    ui(cx, window, |window, cx| {
        window.click("access-entry-back", cx)
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find("keyless-detail").is_none());
        assert!(window.find(("keyless", 0usize)).visible());
    });
    // 足すと、その詳細が開く。ロック中のアクセスを許可する（ロックしていなければ、そのまま切り替わる）
    ui(cx, window, |window, cx| window.click("keyless-add", cx));
    assert_eq!(rules(cx).len(), 2);
    assert!(!rules(cx)[1].read_only);
    ui(cx, window, |window, cx| {
        assert!(window.find("keyless-detail").visible());
        window.click(("access-entry-lock", 0usize), cx);
    });
    assert!(rules(cx)[1].while_locked);
    // 「この決まりを外す」で外すと、一覧に戻る。全部外すと、キーが必要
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

/// 設定の「MCP の接続」で、HTTP を開き、ポートの決め方を変え、閉じる。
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
    // 「起動する」で受付中になり、URL が出る。起動時に自動起動の設定は変えない
    ui(cx, window, |window, cx| window.click("mcp-http-start", cx));
    assert_eq!(mcp_http::running_port(), Some(first));
    ui(cx, window, |window, _| {
        assert!(window.find("mcp-http-url").visible());
    });
    ui(cx, window, |window, cx| window.click("mcp-http-copy", cx));
    let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|i| i.text()));
    assert_eq!(copied, Some(mcp_http::url(first)));
    // 固定にすると、今のポートのまま。ポートをその場で書き直すと、そのポートで開き直す
    ui(cx, window, |window, cx| {
        window.click(("mcp-http-port-mode", 1usize), cx)
    });
    assert_eq!(saved(cx).mode, PortMode::Fixed);
    assert_eq!(mcp_http::running_port(), Some(first));
    ui(cx, window, |window, cx| window.click("mcp-http-port", cx));
    ui(cx, window, |window, cx| {
        window.input(&second.to_string(), cx);
        window.press("enter", cx);
    });
    assert_eq!(mcp_http::running_port(), Some(second));
    assert_eq!(saved(cx).port, second);
    // 読めないポートは、何も変えずに欄の中に理由を出す（画面の下のエラーには出さない）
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
    assert_eq!(mcp_http::running_port(), Some(second));
    // 発行したばかりのキーの欄に、HTTP で登録するコマンドのコピーが出る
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
    // 「停止する」で止まる
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.close_access_entry();
            v.show_appearance_section(CustomizeSection::McpConnection, window, cx);
        })
    });
    assert!(!saved(cx).autostart);
    ui(cx, window, |window, cx| window.click("mcp-http-stop", cx));
    assert_eq!(mcp_http::running_port(), None);
    // 起動時に自動起動はスイッチ。今の状態は変えない
    ui(cx, window, |window, cx| {
        window.click("mcp-http-autostart", cx)
    });
    assert!(saved(cx).autostart);
    assert_eq!(mcp_http::running_port(), None);
    // アプリを起動したときと同じく、自動起動なら開く（裏で開く）
    ui(cx, window, |_, cx| {
        view.update(cx, |v, cx| v.start_mcp_http_at_launch(cx))
    });
    assert_eq!(mcp_http::running_port(), Some(second));
    ui(cx, window, |window, cx| window.click("mcp-http-stop", cx));
    assert_eq!(mcp_http::running_port(), None);
    ui(cx, window, |window, _| {
        assert!(window.try_find("mcp-http-url").is_none());
        assert!(window.try_find("mcp-http-error").is_none());
    });
}

/// 開こうとしたポートを先にほかのアプリが使っているとき（Windows の os error 10048）。
/// 固定なら開かずに欄の中に理由を出し、自動なら空いているポートで開いて覚える。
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

    // 固定: 「起動する」を押しても開かず、停止中のまま。理由は欄の中に 1 回だけ（OS の文は出さない）
    ui(cx, window, |window, cx| window.click("mcp-http-start", cx));
    assert_eq!(mcp_http::running_port(), None);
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

    // 自動にして起動すると、空いているポートで開き、そのポートを覚える。理由の文は消える
    ui(cx, window, |window, cx| {
        window.click(("mcp-http-port-mode", 0usize), cx)
    });
    ui(cx, window, |window, cx| window.click("mcp-http-start", cx));
    let port = mcp_http::running_port().unwrap();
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
    // 停止・起動を繰り返しても、同じポートで開き直せる
    for _ in 0..3 {
        ui(cx, window, |window, cx| window.click("mcp-http-stop", cx));
        assert_eq!(mcp_http::running_port(), None);
        ui(cx, window, |window, cx| window.click("mcp-http-start", cx));
        assert_eq!(mcp_http::running_port(), Some(port));
    }
    // アプリを起動したときに固定のポートが使われていたら、画面の上のエラーに出す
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
    assert_eq!(mcp_http::running_port(), None);
    cx.update(|cx| {
        let error = view.read(cx).error.clone().unwrap_or_default();
        assert!(error.contains("ほかのアプリが使っています"), "{error}");
    });
    ui(cx, window, |window, cx| {
        window.click(("mcp-http-port-mode", 0usize), cx)
    });
    ui(cx, window, |window, cx| window.click("mcp-http-start", cx));
    assert!(mcp_http::running_port().is_some());
    ui(cx, window, |window, cx| window.click("mcp-http-stop", cx));
    assert_eq!(mcp_http::running_port(), None);
    drop(taken);
}

/// アクセスキーの詳細で、開始・期限（カレンダー）と使える時間（いつでも・毎日・平日・曜日ごと）を決める。
/// 今使えないキーは、一覧に理由が出る。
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

    // 期限はカレンダーで決める。過ぎた期限なら、今の状態が「使えません（期限切れ）」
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
    // 今からの長さで選ぶと、使える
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
    // 開始もカレンダーで決め、「外す」で発行したときから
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

    // 使える時間は「いつでも / 毎日 / 平日 / 曜日ごと」。毎日にすると 9:00〜18:00
    ui(cx, window, |window, cx| {
        window.click(("access-entry-hours", 1usize), cx)
    });
    assert_eq!(key(cx).windows, vec![Hours::standard()]);
    // 時刻はメニューで選ぶ（メニューは今の時刻のあたりを出して開く）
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
    // 平日にしても、時刻はそのまま
    ui(cx, window, |window, cx| {
        window.click(("access-entry-hours", 2usize), cx)
    });
    let w = key(cx).windows[0].clone();
    assert_eq!(
        (w.days, w.from, w.to),
        (vec![0, 1, 2, 3, 4], 10 * 60, 19 * 60)
    );

    // 曜日ごと: 曜日のスイッチで使う日を選び、曜日ごとに時刻を変える
    ui(cx, window, |window, cx| {
        window.click(("access-entry-hours", 3usize), cx)
    });
    ui(cx, window, |window, _| {
        assert!(window.find(("access-entry-day", 6usize)).visible())
    });
    // 日曜を足す（ほかの曜日と同じ時刻）、月曜を外す。日曜は欄の下に隠れているので、土曜の上で送る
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
    // 曜日ごとのまま（時刻が平日と同じでも、曜日ごとの欄が出たまま）
    ui(cx, window, |window, _| {
        assert!(window.find(("access-entry-day", 0usize)).visible())
    });
    // 日曜（曜日 6、1 つ目の時刻）の始まりだけ変える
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

    // 「いつでも」にすると、時間帯なし
    ui(cx, window, |window, cx| {
        window.click(("access-entry-hours", 0usize), cx)
    });
    assert!(key(cx).windows.is_empty());
    // カレンダーで期限を消す（クリア）と、期限なし
    ui(cx, window, |window, cx| {
        window.click("access-entry-expires", cx)
    });
    ui(cx, window, |window, cx| window.click("date-clear", cx));
    assert!(!key(cx).limited());
}

/// 歯車を押すと、メニューを挟まずに「設定」が開く。担当者・キー操作・新しいウィンドウ・今すぐロック・版も
/// 「設定」の中にある。すべての設定は 1 本のスクロールに並び、左のページを押すとそのページまで、
/// ページの下に並ぶ見出しを押すとその見出しまでスクロールして、その行が光る。
#[gpui_kit::test]
fn the_gear_opens_settings_with_everything_inside(cx: &mut TestAppContext) {
    use malakt_mahoz::state::CustomizeSection as Section;
    use malakt_mahoz::state::SettingsPage as Page;
    start(cx);
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| window.click("open-settings", cx));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Appearance));
    // 最初は「見た目」のいちばん上。ほかのページの設定は、スクロールした先にある
    ui(cx, window, |window, _| {
        assert!(window.find(page_nav(Page::Appearance)).visible());
        assert!(window.find(("preset", 0usize)).visible());
        assert!(!window.find("person-add").visible());
        assert!(!window.find("new-window").visible());
    });

    // 担当者
    ui(cx, window, |window, cx| {
        window.click(page_nav(Page::People), cx)
    });
    ui(cx, window, |window, _| {
        assert!(window.find("person-add").visible());
        assert!(!window.find(("preset", 0usize)).visible());
    });
    cx.update(|cx| {
        let view = view.read(cx);
        assert!(view.appearance_pinned);
        assert_eq!(view.appearance_section, Section::People);
    });
    // キー操作
    ui(cx, window, |window, cx| {
        window.click(page_nav(Page::Keys), cx)
    });
    ui(cx, window, |window, _| {
        assert!(window.find("keys-open").visible())
    });

    // 見た目のページでは、見出しが左のページの下に並び、押すとその見出しまでスクロールする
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
        assert!(!window.find(("preset", 0usize)).visible());
    });

    // 新しいウィンドウは「一般」の「ウィンドウ」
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

    // 今すぐロックは、ロックが有効なときだけ出る。押すと「設定」を閉じてロックする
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

/// 「設定」で検索すると、ページをまたいで当たった設定を並べる。
/// ページを押すと検索をやめて、そのページまでスクロールする。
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
    // ページを押すと検索をやめ、すべての設定の並びに戻って、そのページまでスクロールする
    ui(cx, window, |window, cx| {
        window.click(page_nav(Page::Appearance), cx)
    });
    cx.update(|cx| {
        assert_eq!(view.read(cx).inputs.customize_search.read(cx).value(), "");
    });
    ui(cx, window, |window, _| {
        assert!(window.find(("preset", 0usize)).visible());
        assert!(!window.find("lock-passkey").visible());
    });
    ui(cx, window, |window, cx| {
        window.click(page_nav(Page::Security), cx)
    });
    ui(cx, window, |window, _| {
        assert!(window.find("lock-passkey").visible());
        assert!(!window.find(("preset", 0usize)).visible());
    });
}

/// 狭いウィンドウでは、「設定」の左はアイコンだけの列になり、検索はまん中の上に出る。
/// 見た目のプレビューは出さない。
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
        // 見出しは左に並べない
        assert!(window
            .try_find(section_nav(malakt_mahoz::state::CustomizeSection::Layout))
            .is_none());
    });
}

/// 動きを付けているときは、ダイアログは薄い所から浮かび上がり、閉じると薄くなってから消える。
/// 消えるまでの間は上を覆い、閉じたダイアログのボタンは押せない。
#[gpui_kit::test]
fn dialogs_fade_in_and_out(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    cx.update(|cx| view.update(cx, |v, _| v.motion = true));
    // 動いている間は次の描画が続けて来るので、待つ（run_until_parked）前に見る
    let press = |cx: &mut TestAppContext, id: &'static str| {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
            window.render_frame(cx);
        })
        .unwrap();
    };
    press(cx, "open-settings");
    cx.update(|cx| assert!(view.read(cx).dialog_t.get() < 1.));
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(250));
    ui(cx, window, |_, _| {});
    cx.update(|cx| assert_eq!(view.read(cx).dialog_t.get(), 1.));

    press(cx, "dialog-close");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find("dialog-closing").is_some())
    })
    .unwrap();
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(200));
    ui(cx, window, |_, _| {});
    ui(cx, window, |window, _| {
        assert!(window.try_find("dialog-closing").is_none())
    });
}

/// 動きを付けているときは、タスクの詳細は閉じると右へ抜けながら薄くなって消える。
/// ×・Esc・行き先の切り替えのどれで閉じても同じで、消えるまでの間は閉じた詳細のボタンを
/// 押せない。消えかけのときに別のタスクを開くと、消えかけの詳細はすぐ消える。
#[gpui_kit::test]
fn task_detail_slides_out_when_closed(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    let ids: Vec<String> = cx.update(|cx| {
        view.update(cx, |v, cx| {
            ["託によるもの", "のないやうに"]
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
    // 動いている間は次の描画が続けて来るので、待つ（run_until_parked）前に見る
    let act = |cx: &mut TestAppContext, f: Step| {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            f(window, cx);
            window.render_frame(cx);
        })
        .unwrap();
    };
    // 開く動きも消える動きも画面の時計で進む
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
        // 閉じた詳細の「完了チケット」は、消えるまでの間も押せない
        act(cx, &|window, cx| window.click("ticket-open", cx));
        cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
        settle(cx);
        assert!(!closing(cx));
        ui(cx, window, |window, cx| window.click("nav-all", cx));
    }

    // 消えかけのときに別のタスクを開くと、開いたタスクだけが残る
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

/// 動きを付けているときは、設定の上に重ねたダイアログは、閉じると薄くなってから消える。
/// 消えるまでの間は上を覆い、下の設定は開いたまま。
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

    // 描くのに時間がかかっても、閉じた直後の画面には消えかけのダイアログが出る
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
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(200));
    ui(cx, window, |_, _| {});
    ui(cx, window, |window, _| {
        assert!(window.try_find("sub-modal-closing").is_none());
        assert!(window.try_find("font-open").is_some());
    });
}

/// 画面で発行した完了チケットをコマンドで引き換えると、開いている画面に届く。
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
                    title: "託によるもの".into(),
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
    // zcqb7stwさんの分として発行する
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
    // チケットの文字列は閉じると二度と出せないので、外側を押しても閉じない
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
    // 閉じると、チケットの文字列は画面から消える
    ui(cx, window, |window, cx| window.click("dialog-close", cx));
    cx.update(|cx| assert!(view.read(cx).issued_ticket.is_none()));

    // 別のプロセスとして引き換える
    let args: Vec<String> = ["redeem", &secret, "--message", "享受するこれは人類普"]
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

    // 見張りが気づくのと同じことをする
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
        "zcqb7stw さんが「託によるもの」の自分の分を完了にしました（1/2 人）"
    );
    assert_eq!(shown[0].body.as_ref(), "享受するこれは人類普");
}

/// 「自分」は最初からいて、担当者を足さなくても既定の担当に選べる。
/// ワークスペースには、メニューからアイコンと色を付けられる。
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

    // 設定の担当者に、自分が出ている
    ui(cx, window, |window, cx| window.click("ws-settings", cx));
    ui(cx, window, |window, cx| {
        window.click(("def-as", 0usize), cx)
    });
    ui(cx, window, |window, cx| {
        window.click("ws-settings-save", cx)
    });
    let saved = store(cx, |s| s.task_defaults(&ws).unwrap());
    assert_eq!(saved.assignee_ids, [me[0].id.clone()]);

    // 行の「…」からアイコンを変える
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
    // 色なしに戻しても、アイコンは残る
    ui(cx, window, |window, cx| {
        window.click(("ws-color", 0usize), cx)
    });
    let saved = store(cx, |s| s.workspace(&ws).unwrap());
    assert_eq!(saved.icon.as_deref(), Some("rocket"));
    assert_eq!(saved.color, None);
}

/// 一覧の最後の追加行で、状態と優先度を選んでからタスクを足す。
#[gpui_kit::test]
fn quick_add_row_takes_status_and_priority(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, win(1280., 800.));
    ui(cx, window, |window, cx| window.click("nav-all", cx));

    // 優先度のメニューの 1 つ目は「高」
    ui(cx, window, |window, cx| window.click("quick-priority", cx));
    ui(cx, window, |window, cx| {
        window.press("down", cx);
        window.press("enter", cx);
    });
    // 状態のメニューの 2 つ目は「進行中」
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
        window.input("選挙された国会", cx);
        window.press("enter", cx);
    });
    let task = all_tasks(cx).remove(0);
    assert_eq!(task.title, "選挙された国会");
    assert_eq!(task.priority, 1);
    assert_eq!(task.status, Status::InProcess);
    // 足したあとも、選んだ値のまま次の 1 件を足せる
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.quick.priority, 1);
        assert_eq!(view.quick.status, Status::InProcess);
    });
}

/// 追加行の担当は、最初は自分。選び直した値は、足したあとも、ウィンドウを開き直しても残る。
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
        window.input("信義に信頼して", cx);
        window.press("enter", cx);
    });
    assert_eq!(all_tasks(cx)[0].assignee_ids, vec![me.clone()]);

    // 担当のメニューの 1 つ目は自分。押すと外れる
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
        window.input("選挙された国会", cx);
        window.press("enter", cx);
    });
    let task = all_tasks(cx)
        .into_iter()
        .find(|t| t.title == "選挙された国会")
        .unwrap();
    assert!(task.assignee_ids.is_empty());
    assert_eq!(task.status, Status::InProcess);

    // 開き直したウィンドウでも、選んだ値で始まる
    let (again, view) = open(cx, win(1280., 800.));
    ui(cx, again, |window, cx| window.click("nav-all", cx));
    cx.update(|cx| {
        let view = view.read(cx);
        assert!(view.quick.assignee_ids.is_empty());
        assert_eq!(view.quick.status, Status::InProcess);
    });
}

/// 詳細のタイトルは、押すとその場で書き直せる。Enter で保存し、Esc で元に戻る。
#[gpui_kit::test]
fn title_is_edited_in_place(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        window.click("nav-all", cx);
        window.click("quick-add", cx);
        window.input("久の平和を", cx);
        window.press("enter", cx);
    });
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));

    ui(cx, window, |window, cx| window.click("detail-title", cx));
    ui(cx, window, |window, cx| {
        assert_eq!(window.find("title-input").value(), Some("久の平和を"));
        window.input("成果", cx);
        window.press("enter", cx);
    });
    assert_eq!(all_tasks(cx)[0].title, "久の平和を成果");
    assert!(cx.update(|cx| view.read(cx).editing.is_none()));

    // Esc は書きかけを捨てて、読むときの表示に戻す
    ui(cx, window, |window, cx| window.click("detail-title", cx));
    ui(cx, window, |window, cx| {
        window.input("も", cx);
        window.press("escape", cx);
    });
    assert_eq!(all_tasks(cx)[0].title, "久の平和を成果");
    assert!(cx.update(|cx| view.read(cx).editing.is_none()));
}

/// 詳細のラベルは、名前と × のチップで出る。外すのは × だけで、名前を押しても外れない。
/// 外したものは元に戻せる。
#[gpui_kit::test]
fn categories_are_removed_only_by_their_x(cx: &mut TestAppContext) {
    start(cx);
    let (window, _view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        window.click("nav-all", cx);
        window.click("quick-add", cx);
        window.input("ために諸国民と", cx);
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

    // 名前を押しても外れない
    ui(cx, window, |window, cx| window.click(("p-cat", 0usize), cx));
    assert_eq!(categories(cx), ["PR", "会場"]);

    // × で、そのラベルだけ外れる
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

/// タイトルの下に URL をいくつも付けられる。その場の欄に書いて Enter で足し、✕ で外す。
/// URL でないものは足さずにエラーを出し、Esc で書きかけを捨てる。
#[gpui_kit::test]
fn urls_are_added_and_removed_under_the_title(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        window.click("nav-all", cx);
        window.click("quick-add", cx);
        window.input("ために諸国民と", cx);
        window.press("enter", cx);
    });
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
    let urls = |cx: &mut TestAppContext| all_tasks(cx)[0].urls.clone();

    // 貼った文の空白・改行で区切って、まとめて足せる。https:// は省いてよい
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

    // URL でないものは足さない。欄は開いたまま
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
    // Esc は書きかけを捨てる
    ui(cx, window, |window, cx| window.press("escape", cx));
    assert!(cx.update(|cx| view.read(cx).editing.is_none()));
    assert_eq!(urls(cx).len(), 2);

    // ✕ で外す。外したものは元に戻せる
    ui(cx, window, |window, cx| {
        window.click(("task-url-remove", 0usize), cx)
    });
    assert_eq!(urls(cx), ["https://ij8nrifm.example/map"]);
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| assert!(db.store.undo().unwrap()));
    });
    assert_eq!(urls(cx).len(), 2);
}

/// 詳細の開始日と期限は、値を押すとその場に開くカレンダーで決める。日付の欄は「明日」「11/27 14時」の
/// ような書き方も読み、Enter で保存して閉じる。カレンダーの日やチップは押すとすぐ保存し、開いたまま
/// 続けて選べる。選んでいる日をもう 1 度押すと閉じる。書きかけは外を押したときにも保存する。
#[gpui_kit::test]
fn due_picker_takes_days_times_and_spellings(cx: &mut TestAppContext) {
    use chrono::{Datelike, NaiveDate};
    use malakt_core::view::{add_days, today};
    start(cx);
    // 詳細を開いたまま一覧の期限のセルも押すので、詳細を一覧の右のカラムにする「一覧と詳細」で確かめる
    cx.update(|cx| malakt_mahoz::theme::set_overlay(false, cx).unwrap());
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        window.click("nav-all", cx);
        window.click("quick-add", cx);
        window.input("したわれら", cx);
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

    // 値を押すと開き、日付の欄に「明日」と書いて Enter で保存して閉じる
    click(cx, "due-value");
    assert!(open_now(cx));
    type_in(cx, "pick-date-input", "明日");
    assert_eq!(due(cx), Some(tomorrow.clone()));
    assert!(!open_now(cx));

    // 時刻の欄に書くと、日付はそのままで時刻が付く
    click(cx, "due-value");
    assert_eq!(shown(cx), (slash(&tomorrow), String::new()));
    type_in(cx, "pick-time-input", "14時");
    assert_eq!(due(cx), Some(format!("{tomorrow} 14:00")));

    // 日付の欄に時刻まで書くと、両方が変わる
    click(cx, "due-value");
    type_in(cx, "pick-date-input", "2027/1/5 午後3時半");
    assert_eq!(due(cx).as_deref(), Some("2027-01-05 15:30"));

    // 読めない書き方では保存せず、開いたまま。Esc で書きかけを捨てて閉じる
    click(cx, "due-value");
    type_in(cx, "pick-time-input", "25時");
    assert!(open_now(cx));
    assert_eq!(due(cx).as_deref(), Some("2027-01-05 15:30"));
    ui(cx, window, |window, cx| window.press("escape", cx));
    assert!(!open_now(cx));
    assert_eq!(due(cx).as_deref(), Some("2027-01-05 15:30"));

    // チップは押すとすぐ保存し、開いたまま続けて選べる。日付のチップは時刻を残す
    click(cx, "due-value");
    chip(cx, "time-chip", 4);
    assert_eq!(due(cx).as_deref(), Some("2027-01-05"));
    chip(cx, "time-chip", 0);
    assert_eq!(due(cx).as_deref(), Some("2027-01-05 09:00"));
    chip(cx, "date-chip", 1);
    assert_eq!(due(cx), Some(format!("{tomorrow} 09:00")));
    assert!(open_now(cx));
    assert_eq!(shown(cx), (slash(&tomorrow), "09:00".to_owned()));
    // 選んでいる日をもう 1 度押すと閉じる
    chip(cx, "date-chip", 1);
    assert!(!open_now(cx));

    // 次の月を出して、カレンダーの日を押す
    click(cx, "due-value");
    click(cx, "date-next");
    let (year, month) = cx.update(|cx| view.read(cx).date_pick.as_ref().unwrap().month);
    let first = NaiveDate::from_ymd_opt(year, month, 1).unwrap();
    ui(cx, window, |window, cx| {
        window.click(("date-day", first.num_days_from_ce() as usize), cx)
    });
    assert_eq!(due(cx), Some(format!("{} 09:00", first.format("%Y-%m-%d"))));

    // キーでも日を選べる（→ で次の日、Enter で選ぶ）
    ui(cx, window, |window, cx| {
        window.press("right", cx);
        window.press("enter", cx);
    });
    let second = first.succ_opt().unwrap();
    assert_eq!(
        due(cx),
        Some(format!("{} 09:00", second.format("%Y-%m-%d")))
    );

    // 「クリア」で期限をなくして閉じる
    click(cx, "date-clear");
    assert_eq!(due(cx), None);
    assert!(!open_now(cx));

    // 開始日も同じ書き方を読む
    click(cx, "start-value");
    type_in(cx, "pick-date-input", "20270104 10時");
    assert_eq!(start(cx).as_deref(), Some("2027-01-04 10:00"));

    // 書きかけのまま外（一覧の行）を押すと、書いたものを保存して閉じる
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

    // 開始と期限が同じ日なら、一覧では時間帯で出る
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

    // 一覧の期限のセルからも開き、選ぶとすぐ保存する
    ui(cx, window, |window, cx| window.click(("due", 0usize), cx));
    assert!(open_now(cx));
    chip(cx, "date-chip", 0);
    assert_eq!(due(cx), Some(format!("{} 18:00", today())));
}

/// 上のバーの配色のボタンで、画面の色がその場で変わり、選択が保存される。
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

    // 行き来しても毎回変わる
    ui(cx, window, |window, cx| window.click(("theme", 1usize), cx));
    assert_eq!(look(cx), (true, dark_bg));
    ui(cx, window, |window, cx| window.click(("theme", 2usize), cx));
    assert_eq!(saved(cx).as_deref(), Some("system"));
}

/// 設定の「フォントとカラー」で、書体と色がその場で変わり、保存される。開き直しても残り、標準に戻せる。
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

    // 設定のダイアログの上に、書体の一覧が重なって開く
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
            // この PC に入っている書体の代わり
            v.fonts = ["LINE Seed JP", "Noto Sans", "Noto Serif"]
                .map(String::from)
                .to_vec();
            cx.notify();
        })
    });
    let chain = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).font_list(false, cx));
    // 検索の言葉を入れ直す
    let search = |cx: &mut TestAppContext, text: &str| {
        ui(cx, window, |window, cx| {
            let input = view.read(cx).inputs.font_search.clone();
            input.update(cx, |s, cx| s.set_value("", window, cx));
            window.input(text, cx);
        })
    };

    // 検索で絞って押すと、優先順の末尾に足される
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
    // 先頭が主の書体
    assert_eq!(font(cx), "LINE Seed JP");
    search(cx, "sans");
    ui(cx, window, |window, cx| window.click(("font", 0usize), cx));
    assert_eq!(chain(cx), ["LINE Seed JP", "Noto Serif", "Noto Sans"]);

    // 行をドラッグして並べ替える。少し動かしただけでは動かない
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

    // × で外す。入っている書体を一覧で押しても外れる。最後の 1 つは外せない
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

    // Esc は重ねたほうだけを閉じ、もう一度で設定を閉じる
    ui(cx, window, |window, cx| window.press("escape", cx));
    assert!(cx.update(|cx| {
        let v = view.read(cx);
        v.sub_modal.is_none() && v.modal == Modal::Appearance
    }));
    ui(cx, window, |window, cx| window.press("escape", cx));
    assert!(cx.update(|cx| view.read(cx).modal == Modal::None));

    // 色を選ぶと、ライトとダークの両方に使われる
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
        // 色の見本を押すと、色を選ぶところが開く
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
    // 暗い地では、同じ青を見える明るさまで上げて使う
    assert_ne!(dark.0, light.0);

    // 起動し直しても残る
    cx.update(|cx| {
        Theme::global_mut(cx).font_family = "x".into();
        theme::init(cx);
    });
    assert_eq!(font(cx), "Noto Serif");
    assert_eq!(hex(cx.update(|cx| cx.theme().background)), "#002b36");

    // 標準に戻すボタンで、同梱の書体と色に戻る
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

/// 等幅フォントの優先順は、標準が配色の等幅の書体と同梱の Nerd Font。足すと保存され、標準に戻せる。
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
    // 検索の言葉を入れ直す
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
    // 画面のフォントは変わらない
    assert_eq!(
        cx.update(|cx| view.read(cx).font_list(false, cx)),
        ["LINE Seed JP"]
    );
    // 外して標準と同じ並びに戻ると、何も選んでいない形になる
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

/// 前の形（書体 1 つだけ）の設定は、1 つだけの優先順として読み、変えたら新しい形で書く。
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

/// 設定の「カスタマイズ」で、背景の画像・透明度・ぼかし・カード表示を変えられ、開き直しても残る。
#[gpui_kit::test]
fn backdrop_and_cards_are_chosen_in_settings(cx: &mut TestAppContext) {
    use gpui_kit::component::ActiveTheme;
    use malakt_mahoz::state::SubModal;
    use malakt_mahoz::theme::{self, Color, Scene};
    start(cx);
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store.add_task_in(None, "法を確定す").unwrap();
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

    // 背景の画像の一覧は、設定の上に重なって開く。選ぶと、その画像に合う色になる
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_appearance(window, cx))
    });
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.show_appearance_section(malakt_mahoz::state::CustomizeSection::Backdrop, window, cx)
        })
    });
    ui(cx, window, |window, cx| {
        // 画像を出していないときは、透明度とぼかしは出ない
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

    // 透明度とぼかしは、押したところの値になる
    let alpha = |cx: &mut TestAppContext| cx.update(|cx| theme::backdrop(cx).unwrap().alpha);
    let before = alpha(cx);
    ui(cx, window, |window, cx| {
        let slider = window.find("clear-slider").bounds();
        let right = gpui_kit::point(slider.size.width * 0.9, slider.size.height / 2.);
        window.click_at("clear-slider", right, cx)
    });
    assert!(alpha(cx) < before, "もそも国政は国民、反する一切の");
    assert_eq!(
        saved(cx, "scene.clear").and_then(|v| v.parse::<u8>().ok()),
        Some(cx.update(|cx| theme::clear(cx)))
    );
    assert!(cx.update(|cx| theme::clear(cx)) > theme::DEFAULT_CLEAR);
    ui(cx, window, |window, cx| window.click("blur-slider", cx));
    assert_eq!(saved(cx, "scene.blur").as_deref(), Some("50"));

    // 自分で選んだ色は、画像に合う色より優先する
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

    // カードとパネルの行は「表示」にある
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.show_appearance_section(malakt_mahoz::state::CustomizeSection::Display, window, cx)
        })
    });
    // カードで表示にすると、広い画面でも表の見出しがなくなる
    ui(cx, window, |window, cx| {
        assert!(window.try_find(("col-head", 0usize)).is_some());
        window.click("cards-switch", cx)
    });
    assert_eq!(saved(cx, "list.cards").as_deref(), Some("1"));
    ui(cx, window, |window, _| {
        assert!(window.try_find(("col-head", 0usize)).is_none())
    });

    // パネルを浮かせても、設定のスイッチと一覧の場所は変わらない（カードは中身の後ろに敷くだけ）
    let place = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, _| {
            ["cards-switch", "float-switch", "nav-home"].map(|id| window.find(id).bounds())
        })
        .unwrap()
    };
    // 上のバーのボタンは、どれも同じ高さに並ぶ（縦の中央にそろう）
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
    // 浮かせると、バーの中身はカードの内側に収まる。そこでも同じ高さに並ぶ
    let centers = bar_centers(cx);
    assert!(centers.iter().all(|y| *y == centers[0]), "{centers:?}");
    ui(cx, window, |window, cx| window.click("float-switch", cx));
    assert_eq!(saved(cx, "panels.float"), None);
    ui(cx, window, |window, cx| window.click("float-switch", cx));

    // 起動し直しても残る。ダークでは夜の絵に変わる
    let day = cx.update(|cx| theme::backdrop(cx).unwrap().image.id);
    cx.update(theme::init);
    assert!(cx.update(|cx| theme::backdrop(cx).is_some()));
    ui(cx, window, |window, cx| {
        theme::set(theme::Choice::Dark, window, cx).unwrap()
    });
    assert_ne!(cx.update(|cx| theme::backdrop(cx).unwrap().image.id), day);

    // 自分の画像。読めない画像は、前のままにして理由を出す
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("ない.png");
    let broken = dir.path().join("し人間.png");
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
    // 画像がなくなっていたら、次の起動では画像なしで始めて、理由を知らせる
    std::fs::remove_file(&own).unwrap();
    cx.update(theme::init);
    assert!(cx.update(|cx| theme::backdrop(cx).is_none()));
    assert!(cx.update(theme::take_failure).unwrap().contains("海.png"));

    // 標準に戻すと、画像も、画像に合わせた色もなくなる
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

/// 「カスタマイズ」のいちばん上でテーマを選ぶと、画像・色・カードがまとめて変わる。
/// 今の見た目は自分のテーマとして保存でき、名前を変えられ、消せる。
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
    // 開くとテーマの見出しが上に見えている。下の見出しは、左で押すとそこまでスクロールする
    ui(cx, window, |window, cx| {
        assert!(window.find(("preset", 0usize)).visible());
        assert!(!window.find("font-open").visible());
        view.update(cx, |v, cx| {
            v.show_appearance_section(malakt_mahoz::state::CustomizeSection::Look, window, cx)
        })
    });
    ui(cx, window, |window, cx| {
        assert!(window.find("font-open").visible());
        assert!(!window.find(("preset", 0usize)).visible());
        view.update(cx, |v, cx| {
            v.show_appearance_section(malakt_mahoz::state::CustomizeSection::Theme, window, cx)
        })
    });

    // ダークフォレスト: 森の画像、ダーク、浮かせたパネル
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

    // 色だけのテーマ（さくら）は、画像を外して色を変える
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

    // 少し変えてから保存すると、「マイテーマ 1」ができて、そのまま名前を書ける
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.set_cards(true, cx));
        window.click("preset-save", cx)
    });
    assert_eq!(
        cx.update(|cx| view.read(cx).preset_naming),
        Some(0),
        "ことを決意しここに主権が国民に存"
    );
    ui(cx, window, |window, cx| window.input("うにするこ", cx));
    ui(cx, window, |window, cx| window.press("enter", cx));
    let own = cx.update(|cx| theme::own_presets(cx).unwrap());
    assert_eq!(own.len(), 1);
    assert_eq!(own[0].name, "うにするこ");
    assert!(own[0].cards && own[0].mode == Some(Choice::Light));
    assert_eq!(own[0].look.accent, Color::parse("#c2477a"));

    // 標準に戻してから自分のテーマを選ぶと、保存したときの見た目に戻る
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

    // 名前を押すと書き直せる。Esc は書きかけだけを捨てて、ダイアログは開いたまま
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
        "うにするこ"
    );

    // 開き直しても残る
    ui(cx, window, |window, cx| window.press("escape", cx));
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_appearance(window, cx))
    });
    assert_eq!(cx.update(|cx| view.read(cx).own_presets.len()), 1);

    // 画像がなくなったテーマは使えない。前の見た目のまま、理由が出る
    let gone = Preset {
        name: "海".into(),
        scene: Scene::File("/ない/海.png".into()),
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

    // 消しても、今の見た目は変わらない
    ui(cx, window, |window, cx| {
        window.click(("own-preset-delete", 0usize), cx)
    });
    assert_eq!(saved(cx, "presets"), None);
    assert!(cx.update(|cx| view.read(cx).own_presets.is_empty()));
    assert_eq!(hex(cx.update(|cx| cx.theme().background)), "#fdf1f5");
}

/// 「カスタマイズ」でレイアウトを選ぶと、詳細の出し方・一覧の形・パネルの形・AI bot の並びが変わる。
#[gpui_kit::test]
fn layouts_are_chosen_in_settings(cx: &mut TestAppContext) {
    use malakt_mahoz::theme::{self, Layout};
    start(cx);
    let task = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let task = db.store.add_task_in(None, "法を確定す").unwrap();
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
    // 最初は、詳細が一覧の上に重なり、一覧の幅は変わらない
    assert_eq!(list(cx), full);
    assert!(cx.update(|cx| Layout::PATTERNS[0].shown(false, cx)));
    assert_eq!(Layout::PATTERNS[0].name, "重ねる詳細");

    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_appearance(window, cx))
    });
    // テーマとレイアウトは、見た目のページの見出しで行き来する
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

    // 一覧と詳細: 詳細が一覧の右のカラムで、一覧はその分せまくなる
    choose(cx, "一覧と詳細");
    assert_eq!(saved(cx, "panel.overlay").as_deref(), Some("0"));
    let beside = list(cx);
    assert!(beside < full);
    // テーマを選んでも、詳細の出し方は変わらない
    section(cx, 0);
    ui(cx, window, |window, cx| {
        window.click(("preset", 1usize), cx)
    });
    assert_eq!(saved(cx, "panel.overlay").as_deref(), Some("0"));
    ui(cx, window, |window, cx| {
        window.click(("preset", 0usize), cx)
    });

    // 重ねる詳細: 一覧は全幅のままで、詳細がその上に乗る
    choose(cx, "重ねる詳細");
    assert_eq!(saved(cx, "panel.overlay"), None);
    assert_eq!(list(cx), full);

    // カードと浮いたパネルも、詳細は重ねて一覧の幅を変えない
    choose(cx, "カード");
    assert_eq!(saved(cx, "panel.overlay"), None);
    assert_eq!(saved(cx, "list.cards").as_deref(), Some("1"));
    assert_eq!(list(cx), full);

    choose(cx, "浮いたパネル");
    assert_eq!(saved(cx, "list.cards"), None);
    assert_eq!(saved(cx, "panels.float").as_deref(), Some("1"));
    assert_eq!(list(cx), full);

    // 3 カラムは AI bot も右に並べ、「一覧と詳細」はチャットを閉じる
    choose(cx, "3 カラム");
    assert_eq!(saved(cx, "panels.float"), None);
    assert_eq!(saved(cx, "panel.overlay").as_deref(), Some("0"));
    assert!(cx.update(|cx| view.read(cx).ai_docked(cx)));
    // チャットを開いても、Esc は「カスタマイズ」を閉じる
    assert!(cx.update(|cx| view.read(cx).modal == Modal::Appearance));
    choose(cx, "一覧と詳細");
    assert!(!cx.update(|cx| view.read(cx).ai_docked(cx)));
    ui(cx, window, |window, cx| window.press("escape", cx));
    assert!(cx.update(|cx| view.read(cx).modal == Modal::None));

    // 起動し直しても残る
    cx.update(|cx| theme::apply_layout(&Layout::PATTERNS[1], cx).unwrap());
    cx.update(theme::init);
    assert_eq!(saved(cx, "panel.overlay").as_deref(), Some("0"));
    assert!(!cx.update(|cx| theme::overlay(cx)));
    // 前の版で「重ねる詳細」を選んで保存した値も、重ねるとして読む
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store.set_setting("panel.overlay", Some("1")).unwrap()
        })
    });
    assert!(cx.update(|cx| theme::overlay(cx)));
}

/// 「設定」は開くとすぐ設定を検索でき、合う設定だけがページごとに出る。当たらなかったページは
/// 左で薄くなる。左のページを押すと検索をやめてそのページを出し、Esc で閉じる。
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
        // 左にはページがすべて並ぶ
        assert!(Page::ALL.iter().all(|p| page(window, *p)));
    });

    // 書いた言葉に合う設定だけが出る。補足の言葉でも当たる
    ui(cx, window, |window, cx| window.input("行の間隔", cx));
    ui(cx, window, |window, _| {
        assert!(window.try_find(("density", 0usize)).is_some());
        assert!(window.try_find(("feel", 0usize)).is_none());
        assert!(window.try_find(("preset", 0usize)).is_none());
        // 検索している間も、ページは並んだまま（当たらなかったものは薄く出る）
        assert!(Page::ALL.iter().all(|p| page(window, *p)));
    });

    // いくつもの見出しに合うときは、見出しごとに並ぶ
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
        // 「カード」というレイアウトがある
        assert!(window.try_find(("layout", 0usize)).is_some());
        assert!(window.try_find("font-open").is_none());
    });

    // 何にも合わなければ、そう出る
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.inputs
                .customize_search
                .update(cx, |s, cx| s.set_value("本国民は正当に", window, cx))
        })
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find("cards-switch").is_none());
        assert!(window.try_find("preset-save").is_none());
    });

    // ページを押すと、検索をやめてそのページだけを出す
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

    // 検索欄に書いている途中でも、Esc で閉じる
    ui(cx, window, |window, cx| window.input("色", cx));
    ui(cx, window, |window, cx| window.press("escape", cx));
    assert!(cx.update(|cx| view.read(cx).modal == Modal::None));
}

/// 1920 幅の画面でも、3 カラムにすると一覧・詳細・AI bot の 3 つが並ぶ。
#[gpui_kit::test]
fn three_columns_fit_a_1920_wide_screen(cx: &mut TestAppContext) {
    use malakt_mahoz::state::PANEL_MIN;
    use malakt_mahoz::theme::Layout;
    start(cx);
    let task = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let task = db.store.add_task_in(None, "法を確定す").unwrap();
            cx.notify();
            task.id
        })
    });
    let scale = malakt_mahoz::UI_SCALE;
    // 実際の画面の 1920×1080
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
        // 左から、一覧・詳細・チャットの順に、重ならずに並ぶ
        assert!(list.right() <= detail.left(), "{list:?} {detail:?}");
        assert!(detail.right() <= chat.left(), "{detail:?} {chat:?}");
        assert!(chat.right() <= px(1920.));
        assert!(detail.size.width + px(1.) >= px(PANEL_MIN * scale));
    });
    // 一覧には、タイトルを読める幅が残る
    assert!(cx.update(|cx| view.read(cx).list_width) >= 400.);
}

/// 密度を変えると一覧の行の高さが変わる。エディタ風のテーマは行を詰め、
/// この PC に等幅の書体があればそれを使い、なければ標準の書体のままにする。
#[gpui_kit::test]
fn density_and_editor_themes(cx: &mut TestAppContext) {
    use malakt_mahoz::theme::{self, Density, Preset};
    start(cx);
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store.add_task_in(None, "法を確定す").unwrap();
            cx.notify();
        })
    });
    let (window, view) = open(cx, wide());
    let saved = |cx: &mut TestAppContext, key: &str| store(cx, |s| s.setting(key).unwrap());
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::All, cx)));
    // 表の 1 行の高さ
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
    // 起動し直しても残る
    cx.update(|cx| theme::set_density(Density::Compact, cx).unwrap());
    assert_eq!(cx.update(|cx| theme::density(cx)), Density::Compact);
    assert_eq!(row(cx), compact);
    cx.update(|cx| theme::set_density(Density::Standard, cx).unwrap());

    // エディタ風: 等幅の書体が入っていれば、それを使って行を詰める
    let editor = Preset::recommended()
        .iter()
        .position(|p| p.name == "エディタ風")
        .unwrap();
    let pick = |cx: &mut TestAppContext, fonts: &[&str]| {
        let fonts: Vec<String> = fonts.iter().map(|f| f.to_string()).collect();
        ui(cx, window, |window, cx| {
            view.update(cx, |v, cx| {
                v.open_appearance(window, cx);
                // この PC に入っている書体の代わり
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
    // 候補の並びで先にあるものを使う
    assert_eq!(
        saved(cx, "font.families").as_deref(),
        Some(r#"["Consolas"]"#)
    );
    assert_eq!(saved(cx, "theme").as_deref(), Some("dark"));
    assert_eq!(row(cx), compact);

    // 等幅の書体がなければ、標準の書体のまま
    pick(cx, &["LINE Seed JP", "Noto Serif"]);
    assert_eq!(saved(cx, "font.families"), None);
    assert_eq!(saved(cx, "density").as_deref(), Some("compact"));

    // 標準のテーマに戻すと、密度も書体も戻る
    ui(cx, window, |window, cx| {
        window.click(("preset", 0usize), cx)
    });
    assert_eq!(saved(cx, "density"), None);
    assert_eq!(row(cx), standard);
}

/// 乗せたとき・押したときの描き方（ホバー）は「カスタマイズ」の詳細で選べ、テーマにも含まれる。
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
    // テーマを選ぶと、そのテーマの描き方になる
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

    // 「表示」の「ホバー」でも選べる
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

    // 自分のテーマにも入る
    cx.update(|cx| theme::set_feel(Feel::Glass, cx).unwrap());
    assert_eq!(cx.update(|cx| theme::current("x", cx)).feel, Feel::Glass);
    cx.update(|cx| theme::set_feel(Feel::Standard, cx).unwrap());
}

/// アイコンは検索して選べる。日本語でも探せ、見つからなければその旨が出る。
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
    // 開いているワークスペースの行には「…」が出ている
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(ws.clone()), cx)));
    ui(cx, window, |window, cx| {
        window.click(("ws-more", 0usize), cx)
    });
    ui(cx, window, |window, cx| window.press("down", cx));
    ui(cx, window, |window, cx| window.press("enter", cx));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::WorkspaceIcon(ws.clone())));

    // 同梱の 48 個にない「飛行機の離陸」を名前で探して選ぶ
    ui(cx, window, |window, cx| {
        window.click("icon-search", cx);
        window.input("plane-takeoff", cx);
    });
    ui(cx, window, |window, cx| {
        window.click(("ws-icon", 0usize), cx)
    });
    let saved = store(cx, |s| s.workspace(&ws).unwrap());
    assert_eq!(saved.icon.as_deref(), Some("plane-takeoff"));

    // 日本語でも探せる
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

    // カテゴリで絞る。「動物・自然」の中で、ひらがなで探して絵文字のペンギンを選ぶ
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
    // ほかのカテゴリに切り替える
    ui(cx, window, |window, cx| {
        window.click(("icon-category", 1usize), cx)
    });
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).icon_category,
            Some(malakt_mahoz::icons::Category::Food)
        )
    });
    // もう一度押すとカテゴリが外れる
    ui(cx, window, |window, cx| {
        window.click(("icon-category", 1usize), cx)
    });
    cx.update(|cx| assert_eq!(view.read(cx).icon_category, None));
    // どのカテゴリのボタンも押せて、その中の先頭のアイコンを選べる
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

/// 未読の数の丸は、1 桁なら正円、2 桁以上は高さのまま横に伸びる。100 以上は「99+」。
/// 上のバーのベル、左のメニューの「通知」、畳んだ列のベルのどれも同じ。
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
                    // 横に伸びても高さは同じ
                    assert_eq!(size.height, widths[&(id, 1)], "{id} {n}");
                }
                widths.insert((id, n), size.width);
            }
        });
    }
    for id in ids {
        assert!(widths[&(id, 150)] > widths[&(id, 12)], "{id}");
    }
    // 畳んだ列のベルも同じ丸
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

/// 上のバーのメニューのボタンで左のメニューをアイコンだけの列に畳んで、また広げる。
/// 境界で変えた幅は保存される。
#[gpui_kit::test]
fn sidebar_toggles_and_keeps_its_width(cx: &mut TestAppContext) {
    use malakt_mahoz::state::{RAIL_WIDTH, SIDEBAR_MAX, SIDEBAR_WIDTH};
    start(cx);
    let ws = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store.create_workspace(None, "民は恒").unwrap().id
        })
    });
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        assert!(window.try_find("nav-all").is_some());
        assert!(window.try_find("rail").is_none());
        window.click("toggle-sidebar", cx);
    });
    // 動きが終わるまで進める
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(400));
    let scale = malakt_mahoz::UI_SCALE;
    ui(cx, window, |window, _| {
        assert!(window.try_find("nav-all").is_none());
        assert!(window.try_find("sidebar-resize").is_none());
        // 畳んだ列は細く、アイコンだけが並ぶ
        let rail = window.find("rail").bounds();
        assert_eq!(rail.size.width, px(RAIL_WIDTH * scale));
        for id in ["rail-home", "rail-notices", "rail-all", "rail-unfiled"] {
            assert!(window.try_find(id).is_some(), "{id}");
        }
        assert_eq!(window.find("rail-all").label(), Some("すべてのタスク"));
        assert_eq!(window.find(("rail-ws", 0usize)).label(), Some("民は恒"));
    });
    // アイコンを押すと、その画面に移る。畳んだまま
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

    // 畳んだ列から名前を変えるときは、名前を書く行が見えるように広げる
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

    // 境界をドラッグした幅は、範囲の中に収めて保存する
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
    // 新しく開いたウィンドウも同じ幅で始まる
    let (_second, second_view) = open(cx, wide());
    cx.update(|cx| assert_eq!(second_view.read(cx).sidebar_width, SIDEBAR_MAX));
}

/// 表の担当の欄は、人が多くて折り返しても、頭文字の丸を上下で切らない。行に入る段だけ出す。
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
                title: "の協".into(),
                assignee_ids: ids,
                ..Default::default()
            };
            s.create_task(None, &draft).unwrap();
        })
    });
    let (window, view) = open(cx, wide());
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::All, cx)));
    // ほかの人だけが担当しているので、担当外のタブに出る
    ui(cx, window, |window, cx| window.click("tab-others", cx));
    let rem = cx.update(|cx| {
        use gpui_kit::component::ActiveTheme;
        cx.theme().font_size
    });
    // 頭文字の丸 1 段（size_6）と、段の間（gap_y_1）
    let (line, gap) = (rem * 1.5, rem * 0.25);
    // 担当のボタンの高さと、表の 1 行の高さ
    let heights = |cx: &mut TestAppContext| {
        let mut cell = px(0.);
        ui(cx, window, |window, _| {
            cell = window.find(("assignee", 0usize)).bounds().size.height;
        });
        let density = cx.update(|cx| view.read(cx).row_density);
        (cell, px(60. * malakt_mahoz::UI_SCALE * density.rows()))
    };
    // 標準の詰め方では 2 段に折り返し、ボタンは 2 段の高さまで伸びて、行の中に収まる
    let (cell, row) = heights(cx);
    assert!(cell >= line * 2. + gap, "{cell:?}");
    assert!(cell <= row, "{cell:?} > {row:?}");
    // 詰めると 2 段は入らないので、1 段だけ出す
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

/// 表の値（状態・優先度・担当・期限）は、セルの左から並ぶ。列を狭めても、ボタンの左右の外へははみ出さない。
#[gpui_kit::test]
fn table_values_start_at_the_left_of_the_cell(cx: &mut TestAppContext) {
    use malakt_mahoz::state::{Column, COLUMN_MIN};
    start(cx);
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        window.click("nav-all", cx);
        window.click("quick-add", cx);
        window.input("することを決", cx);
        window.press("enter", cx);
    });
    let scale = malakt_mahoz::UI_SCALE;
    let check = |cx: &mut TestAppContext| {
        ui(cx, window, |window, _| {
            for id in ["status", "prio", "assignee", "due"] {
                let button = window.find((id, 0usize)).bounds();
                let value = window.within((id, 0usize)).find("value").bounds();
                // ボタンの左の余白（px_2）だけ空けて、左から始まる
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
    // 担当の列をいちばん狭くしても、「未割り当て」は真ん中から両側へはみ出さない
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

/// 左のメニューの「…」は、行の面の内側の右の端にある。
#[gpui_kit::test]
fn row_more_sits_inside_the_row(cx: &mut TestAppContext) {
    start(cx);
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store.create_workspace(None, "民は恒").unwrap();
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

/// 左のメニューの矢印は、小さくても押しやすい大きさで押せる。
#[gpui_kit::test]
fn tree_caret_has_room_to_press(cx: &mut TestAppContext) {
    start(cx);
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let ws = db.store.create_workspace(None, "民は恒").unwrap();
            db.store.create_workspace(Some(&ws.id), "れら").unwrap();
        })
    });
    let scale = malakt_mahoz::UI_SCALE;
    let (window, _view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        let caret = window.find(("caret", 0usize)).bounds();
        assert!(caret.size.width >= px(22. * scale), "{caret:?}");
        assert!(caret.size.height >= px(28. * scale), "{caret:?}");
        // 「＋」と「…」も、押しやすい大きさがある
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
        // 行の名前とは重ならず、押すとたたむ
        let name = window.find(("ws", 0usize)).bounds();
        assert!(caret.right() <= name.left());
        assert!(window.try_find(("ws", 1usize)).is_some());
        window.click(("caret", 0usize), cx);
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find(("ws", 1usize)).is_none());
    });
}

/// 「一覧と詳細」のタスクの詳細は、左の境界をドラッグして幅を変えられる。幅は保存され、一覧より広くはならない。
#[gpui_kit::test]
fn detail_panel_resizes_and_keeps_its_width(cx: &mut TestAppContext) {
    use malakt_mahoz::state::{PANEL_MAX, PANEL_MIN, PANEL_WIDTH};
    start(cx);
    // 詳細を一覧の右のカラムにする「一覧と詳細」のレイアウトで確かめる
    cx.update(|cx| malakt_mahoz::theme::set_overlay(false, cx).unwrap());
    let scale = malakt_mahoz::UI_SCALE;
    let (window, view) = open(cx, win(1600., 800.));
    ui(cx, window, |window, cx| {
        window.click("nav-all", cx);
        window.click("quick-add", cx);
        window.input("することを決", cx);
        window.press("enter", cx);
    });
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
    let width = |cx: &mut TestAppContext| {
        let mut width = px(0.);
        ui(cx, window, |window, _| {
            // 左の枠の 1px を足すと、カラムの幅になる
            width = window.find("detail-panel").bounds().size.width + px(1.);
        });
        width
    };
    assert_eq!(width(cx), px(PANEL_WIDTH * scale));
    // 詳細は一覧の右に並ぶ。一覧の行は詳細の下に隠れない
    let beside = |cx: &mut TestAppContext| {
        ui(cx, window, |window, _| {
            let panel = window.find("detail-panel").bounds();
            let row = window.find(("title", 0usize)).bounds();
            assert!(row.right() <= panel.left(), "とわが国全土にわたつて");
            assert!(row.size.width >= px(120. * scale), "その福利は国民がこ");
            let add = window.find("new-task-open").bounds();
            assert!(add.right() <= panel.left(), "もそも国政は国民の厳粛な信");
        });
    };
    beside(cx);

    // 境界を左へ動かすと広がり、右へ動かすと狭まる。範囲の外には出ない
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

    // いちばん広くしても、一覧の幅に収まる
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.start_panel_resize(1000., cx);
            v.drag_panel(-99999., cx);
            v.finish_panel_resize(cx);
            assert_eq!(v.panel_width, PANEL_MAX);
        })
    });
    beside(cx);

    // 一覧を並べる幅がないウィンドウでは、詳細が全面を使う。境界は出ない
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

    // 新しく開いたウィンドウも同じ幅で始まる。境界のダブルクリックで最初の幅に戻る
    let (_second, second_view) = open(cx, wide());
    cx.update(|cx| {
        assert_eq!(second_view.read(cx).panel_width, PANEL_MAX);
        view.update(cx, |v, cx| v.reset_panel_width(cx));
    });
    assert_eq!(width(cx), px(PANEL_WIDTH * scale));
    let saved = store(cx, |s| s.setting("panel.width").unwrap());
    assert_eq!(saved.as_deref(), Some(PANEL_WIDTH.to_string().as_str()));
}

/// 表の列は、幅を変え、並べ替え、隠せる。見出しのメニューで並び順を変えられる。どれも保存される。
#[gpui_kit::test]
fn table_columns_resize_reorder_hide_and_sort(cx: &mut TestAppContext) {
    use malakt_core::view::Sort;
    use malakt_mahoz::state::{Column, COLUMN_MAX, COLUMN_MIN};
    start(cx);
    // 最初に出す列が全部入る幅
    let (window, view) = open(cx, win(1600., 800.));
    ui(cx, window, |window, cx| {
        window.click("nav-all", cx);
        window.click("quick-add", cx);
        window.input("することを決", cx);
        window.press("enter", cx);
    });
    let head = |column: Column| ("col-head", column as usize);
    ui(cx, window, |window, _| {
        for column in Column::ALL {
            // 予想工数・所要時間・最後のコメントは、最初は隠してある（見出しの右クリックで出す）
            let shown = !column.hidden_at_first();
            assert_eq!(window.try_find(head(column)).is_some(), shown);
            assert_eq!(
                window.try_find(("col-resize", column as usize)).is_some(),
                shown
            );
        }
        assert!(window.try_find("col-title").is_some());
    });

    // 左の境界を左へ動かすと広がり、右へ動かすと狭まる。範囲の外には出ない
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
            // ダブルクリックで最初の幅に戻す
            v.reset_column_width(Column::Due, cx);
            assert_eq!(width(v, Column::Due), Column::Due.default_width());
            v.start_column_resize(Column::Status, 0., cx);
            v.drag_column(-20. * scale, cx);
            v.finish_column_resize(cx);

            // 見出しをほかの列の上まで動かして離すと、そこへ入る
            v.column_drag = Some(malakt_mahoz::state::ColumnDrag {
                column: Column::Updated,
                start_x: 0.,
                moved: true,
                over: Some(Column::Status),
            });
            v.finish_column_drag(cx);
            assert_eq!(v.columns[0].column, Column::Updated);
            // 動かさずに離したら（クリック）、並びは変わらない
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
        // 追加のボタンは、どの列を隠しても残る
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

    // 新しく開いたウィンドウも同じ列で始まる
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

    // 見出しのメニューの並べ替え。同じものをもう一度選ぶと、最初の並び順に戻る
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.sort_by(Sort::Title, true, cx);
            assert_eq!((v.query.sort, v.query.descending), (Sort::Title, true));
            v.sort_by(Sort::Title, true, cx);
            assert_eq!((v.query.sort, v.query.descending), (Sort::Due, false));
        })
    });
    // 見出しを押すと、その列で並べ替える。押すたびに昇順と降順が入れ替わる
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
    // 更新の昇順は古い順（もとの「新しい順」の逆）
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
    // 担当の列も並べ替えられる（この表では隠しているので、見出しを押したときの処理を呼ぶ）
    cx.update(|cx| view.update(cx, |v, cx| v.sort_by_column(Some(Column::Assignee), cx)));
    assert_eq!(sorted(cx), (Sort::Assignee, false));

    // 右クリックでメニューが開き、もう一度右クリックすると閉じる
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
    // 右クリックでは並べ替えない
    assert_eq!(sorted(cx), (Sort::Assignee, false));
    right_click(cx, "col-title".into());
    assert_eq!(menu_of(cx), None);
    right_click(cx, ("col-menu", Column::Due as usize).into());
    assert_eq!(menu_of(cx), Some(Some(Column::Due)));
    // メニューを開いたまま見出しを押すと、メニューを閉じて並べ替える
    ui(cx, window, |window, cx| {
        window.click(("col-menu", Column::Due as usize), cx)
    });
    assert_eq!(menu_of(cx), None);
    assert_eq!(sorted(cx), (Sort::Due, false));
}

/// タスクのリンクをコピーできる。コメントに貼ったリンクはカードになり、押すとそのタスクが開く。
#[gpui_kit::test]
fn task_link_is_copied_and_opens_from_a_comment_card(cx: &mut TestAppContext) {
    start(cx);
    // コメントまで見える高さにする
    let (window, view) = open(cx, win(1600., 2400.));
    let (first, second) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let s = &mut db.store;
            let first = s.add_task_in(None, "することを決").unwrap();
            let second = s.add_task_in(None, "の協和による").unwrap();
            (first, second)
        })
    });

    // 詳細の上のボタンで、リンクがクリップボードに入る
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

    // もう 1 つのタスクのコメントに貼ると、カードになる。消したタスクへのリンクもカードで知らせる
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let body = format!("覚するので {url}");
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

/// 表の「最後のコメント」と「コメント数」。コメントを書く・消すとすぐ変わり、見出しで並べ替えられる。
#[gpui_kit::test]
fn table_shows_last_comment_and_comment_count(cx: &mut TestAppContext) {
    use malakt_core::view::Sort;
    use malakt_mahoz::state::Column;
    start(cx);
    let (window, view) = open(cx, win(1600., 800.));
    let (quiet, busy) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let s = &mut db.store;
            let quiet = s.add_task_in(None, "することを決").unwrap();
            let busy = s.add_task_in(None, "の協和による").unwrap();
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
    // 最初はコメント数だけを出す。コメントがなければ空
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
                .add_comment(&busy.id, None, "マイクは 2 本\nにわたつて")
                .unwrap();
            let c = db
                .store
                .add_comment(&busy.id, None, "つて再び戦争の惨")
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
            "つて再び戦争の惨"
        );
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find(("comment-count", ix)).is_some());
        assert!(window.try_find(("comment-count", 1 - ix)).is_none());
    });

    // 最後のコメントの列を出すと、コメントのあるタスクにだけ出る
    cx.update(|cx| view.update(cx, |v, cx| v.toggle_column(Column::LastComment, cx)));
    ui(cx, window, |window, _| {
        assert!(window
            .try_find(("col-head", Column::LastComment as usize))
            .is_some());
        assert!(window.try_find(("last-comment", ix)).is_some());
        assert!(window.try_find(("last-comment", 1 - ix)).is_none());
    });

    // 見出しを押すと並べ替える。昇順は古い順・少ない順（もとの「新しい順」「多い順」の逆）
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

    // コメントを消すと、数も最後のコメントも戻る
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
            "マイクは 2 本\nにわたつて"
        );
    });

    // 最後のコメントやコメント数を押すと、そのタスクの詳細が開き、最新のコメントを強調する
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

/// タスクの行をドラッグすると並べ替えられ、左のワークスペースに落とすと移る。
#[gpui_kit::test]
fn task_rows_are_dragged_to_reorder_and_to_another_workspace(cx: &mut TestAppContext) {
    use gpui_kit::VisualTestContext;
    start(cx);
    let (window, view) = open(cx, win(1600., 1000.));
    let (ws, _ids) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let s = &mut db.store;
            let ws = s.create_workspace(None, "民は恒").unwrap();
            let ids: Vec<_> = ["することを決", "の協和による", "意しここに主"]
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
    // 押して、少しずつ動かして、離す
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

    // 少し動かしただけでは、ドラッグにならない
    let first = center(cx, ("title", 0usize).into());
    drag(cx, first, Point::new(first.x + px(3.), first.y), true);
    assert_eq!(order(cx), before);

    // 動かしている間は、マウスに付いてタイトルが出て、落とし先が決まる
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
    // 離すと、その行の位置に入り、並び順が手動になる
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

    // 左のワークスペースに落とすと、そこへ移る
    let from = center(cx, ("title", 0usize).into());
    let to = center(cx, ("ws", 0usize).into());
    drag(cx, from, to, true);
    let moved = store(cx, |s| s.task(&before[1]).unwrap());
    assert_eq!(moved.workspace_id.as_deref(), Some(ws.id.as_str()));
    cx.update(|cx| assert!(view.read(cx).notice.is_some()));
    // 「未所属」に落とすと戻る
    let ix = order(cx).iter().position(|id| *id == before[1]).unwrap();
    let from = center(cx, ("title", ix).into());
    let to = center(cx, "nav-unfiled".into());
    drag(cx, from, to, true);
    let back = store(cx, |s| s.task(&before[1]).unwrap());
    assert_eq!(back.workspace_id, None);
}

/// 見ていた場所・絞り込み・開いていた詳細・ウィンドウの位置は設定に残り、次に開いたウィンドウに戻る。
#[gpui_kit::test]
fn the_last_screen_comes_back_after_a_restart(cx: &mut TestAppContext) {
    use malakt_mahoz::session;
    start(cx);
    let (ws, sub, task) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let s = &mut db.store;
            let ws = s.create_workspace(None, "民は恒").unwrap();
            let sub = s.create_workspace(Some(&ws.id), "会場").unwrap();
            let task = s.add_task_in(Some(&ws.id), "の協和による").unwrap();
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
                    v.query.q = "行為".into();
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

    // 設定に残っている
    let saved = cx.update(|cx| session::saved(cx));
    assert_eq!(saved, std::slice::from_ref(&before));

    // 新しく開いたウィンドウに戻すと、同じ画面になる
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
        assert_eq!(v.query.q, "行為");
        assert_eq!(v.query.status, Some(Status::NeedsAction));
        assert!(v.query.descending && v.sidebar_hidden);
        assert!(v.collapsed.contains(&ws.id));
        assert_eq!(v.panel.as_deref(), Some(task.id.as_str()));
        assert_eq!(v.inputs.search.read(cx).value().as_ref(), "行為");
        let mut state = v.session_state(cx);
        state.bounds = before.bounds;
        state.maximized = before.maximized;
        assert_eq!(state, before);
    });

    // なくなったワークスペースやタスクは開かず、ホームに戻る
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

    // 画面の外に出た位置や、壊れた設定は使わない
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

/// 画面はペインに分けられる。Ctrl+B のキーで分割・移動・入れ替え・拡大・リサイズ・閉じるができ、
/// どのペインも別々の場所を持ち、配置は再起動しても戻る。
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
    // 3 つに分けて、プリセットの一覧から保存する
    act(cx, Action::Split(Dir::Right));
    act(cx, Action::Split(Dir::Down));
    // 分けたペインの中身の一覧は Esc で閉じる
    ui(cx, window, |window, cx| window.press("escape", cx));
    assert!(cx.update(|cx| view.read(cx).pane_pick.is_none()));
    let saved = cx.update(|cx| view.read(cx).layout.encode());
    act(cx, Action::Presets);
    ui(cx, window, |window, cx| {
        window.click("pane-preset-save", cx)
    });
    // 「配置 1」ができて、そのまま名前を書ける
    assert_eq!(
        cx.update(|cx| view.read(cx).pane_preset_naming.clone()),
        Some("配置 1".to_string()),
        "との協和による成果とわが国全土"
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
    // 同じ配置は 2 つにならない。書いた名前はそのまま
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
            "Esc 来しその権力は国民の代"
        );
        assert!(v.pane_preset_naming.is_none());
    });
    // もう一度 Esc を押すと、プリセットの一覧が閉じる
    ui(cx, window, |window, cx| window.press("escape", cx));
    assert_eq!(cx.update(|cx| view.read(cx).pane_overlay), None);
    act(cx, Action::Presets);

    // 鉛筆で名前を変えられる。最初からある配置と同じ名前にはできず、理由が出る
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
    ui(cx, window, |window, cx| window.input("平和", cx));
    ui(cx, window, |window, cx| window.press("enter", cx));
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).pane_presets,
            vec![("平和".to_string(), saved.clone())]
        )
    });

    // 一覧を開いている間に AI が別の配置を足しても、名前を変えたときに消さない
    let other = "v1|0:1".to_string();
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let json = serde_json::to_string(&vec![
                ("平和".to_string(), saved.clone()),
                ("AI 令及び詔".to_string(), other.clone()),
            ])
            .unwrap();
            db.store.set_setting("panes.presets", Some(&json)).unwrap();
        })
    });
    ui(cx, window, |window, cx| {
        window.click(("pane-preset-rename", 0usize), cx)
    });
    ui(cx, window, |window, cx| window.input("る日本国民", cx));
    ui(cx, window, |window, cx| window.press("enter", cx));
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).pane_presets,
            vec![
                ("る日本国民".to_string(), saved.clone()),
                ("AI 令及び詔".to_string(), other.clone()),
            ]
        )
    });
    ui(cx, window, |window, cx| {
        window.click(("pane-preset-delete", 1usize), cx)
    });

    // 1 画面に戻してから、保存した配置を選ぶと 3 つに戻る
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

    // 開き直したウィンドウにも、書いた名前で出る。消すと一覧からなくなる
    let (window, view) = open(cx, win(1600., 1000.));
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).pane_presets,
            vec![("る日本国民".to_string(), saved.clone())]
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
            let ws = db.store.create_workspace(None, "民は恒").unwrap();
            db.store.add_task_in(Some(&ws.id), "の協和による").unwrap();
            ws
        })
    });
    let (window, view) = open(cx, win(1600., 1000.));
    // Ctrl+B のあとにキーを押す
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

    // 分けていないときは、ペインの枠を出さない
    ui(cx, window, |window, _| {
        assert!(window.try_find(("pane", 0usize)).is_none());
    });

    // v で右に、- で下に分ける。新しいペインが今のペインになり、ホームから始まる
    keys(cx, &["v", "-"]);
    assert_eq!((panes(cx), focus(cx)), (vec![0, 1, 2], 2));
    ui(cx, window, |window, _| {
        for id in 0..3usize {
            assert!(window.try_find(("pane", id)).is_some());
        }
        assert!(window.try_find(("pane-border", 1usize)).is_some());
    });

    // 左のメニューは、今のペインだけを動かす
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(ws.id.clone()), cx)));
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.nav, Nav::Home);
        assert_eq!(v.shown_nav(cx), Nav::Workspace(ws.id.clone()));
        assert_eq!(v.children[&2].read(cx).nav, Nav::Workspace(ws.id.clone()));
        assert_eq!(v.children[&2].read(cx).visible.len(), 1);
        assert_eq!(v.children[&1].read(cx).nav, Nav::Home);
    });

    // 向きと順番で移る
    keys(cx, &["k"]);
    assert_eq!(focus(cx), 1);
    keys(cx, &["left"]);
    assert_eq!(focus(cx), 0);
    keys(cx, &["tab"]);
    assert_eq!(focus(cx), 1);
    keys(cx, &["shift-tab"]);
    assert_eq!(focus(cx), 0);
    // 押したペインが今のペインになる
    ui(cx, window, |window, cx| {
        window.click(("pane-bar", 2usize), cx)
    });
    assert_eq!(focus(cx), 2);

    // Shift+K で上のペインと入れ替える
    keys(cx, &["shift-k"]);
    assert_eq!((panes(cx), focus(cx)), (vec![0, 2, 1], 2));

    // z で拡大し、Esc で戻る
    keys(cx, &["z"]);
    cx.update(|cx| assert!(view.read(cx).layout.zoomed()));
    ui(cx, window, |window, _| {
        assert!(window.try_find(("pane", 0usize)).is_none())
    });
    cx.update(|cx| view.update(cx, |v, cx| v.dismiss(cx)));
    cx.update(|cx| assert!(!view.read(cx).layout.zoomed()));

    // r でリサイズモード。キーを押すたびに境界が動き、Esc で終わる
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

    // ? でキーの一覧、b でプリセット。Esc で閉じる
    keys(cx, &["shift-/"]);
    cx.update(|cx| assert_eq!(view.read(cx).pane_overlay, Some(PaneOverlay::Help)));
    cx.update(|cx| view.update(cx, |v, cx| v.dismiss(cx)));
    keys(cx, &["b"]);
    cx.update(|cx| assert_eq!(view.read(cx).pane_overlay, Some(PaneOverlay::Presets)));
    cx.update(|cx| view.update(cx, |v, cx| v.dismiss(cx)));
    cx.update(|cx| assert_eq!(view.read(cx).pane_overlay, None));

    // d で同じ中身のペインを右に足す
    keys(cx, &["d"]);
    assert_eq!(panes(cx).len(), 4);
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.children[&3].read(cx).nav, Nav::Workspace(ws.id.clone()));
    });

    // 配置とそれぞれのペインの中身は、保存した形から戻る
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
    // ペインの数が合わない保存は、配置を戻さない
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

    // x で閉じる。ウィンドウが兼ねているペインを閉じると、ほかのペインの中身を引き取る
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
    // プリセットで 4 つに分け、1 画面に戻す。最後の 1 つは閉じない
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

/// 浮かせたパネルで上下に分けても、上のペインの中身はカードの内側で止まる。
/// ペインの名前のメニューから、そのペインに出す画面を選べる。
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
        // カードは、ペインの下端からすき間の半分だけ上で閉じる
        assert!(page.bottom() < top.bottom() - px(4.), "{page:?} {top:?}");
        assert!(page.bottom() < below.top(), "{page:?} {below:?}");
    });

    // 上のペインの名前を押して、「すべてのタスク」を選ぶ。下のペインはホームのまま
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

/// OS のリマインダーを、メモリの中のものに差し替える。戻り値は、その中身。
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

/// 「設定」の「連携と同期」の「連携を追加」でリマインダーを選び、設定を閉じる。
fn start_reminders_sync(cx: &mut TestAppContext, window: AnyWindowHandle, view: &Entity<MainView>) {
    pick_sync_provider(cx, window, view, "caldav-pick-reminders");
    ui(cx, window, |window, _| {
        // 選ぶとダイアログが閉じ、「連携と同期」の一覧にリマインダーが出る
        assert!(window.try_find("caldav-pick-other").is_none());
        assert!(window.find("reminders-account").visible());
    });
    wait_sub_closed(cx, window);
    ui(cx, window, |window, cx| window.click("dialog-close", cx));
}

/// 「設定」の「連携と同期」で、リマインダーのごみ箱を押し、確認で「はい」を選ぶ。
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
    // 同期をやめたら、また選べる
    ui(cx, window, |window, cx| window.click("caldav-add", cx));
    ui(cx, window, |window, _| {
        assert!(window.find("caldav-pick-reminders").visible());
    });
    ui(cx, window, |window, cx| window.press("escape", cx));
    wait_sub_closed(cx, window);
    ui(cx, window, |window, cx| window.click("dialog-close", cx));
}

/// 歯車で「設定」を開いてそのカテゴリまでスクロールし、スイッチを押して閉じる。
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

/// リマインダーとの連携は、選ぶまで動かない。選ぶと、タスクが期限つきでリストに入り、
/// 完了は両方向に伝わり、解除すると作ったものが消える。
#[gpui_kit::test]
fn reminders_follow_tasks_once_chosen(cx: &mut TestAppContext) {
    start(cx);
    let os = reminders(cx, None);
    let (desk, milk) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let event = db.store.create_workspace(None, "の安全と生存").unwrap();
            let venue = db.store.create_workspace(Some(&event.id), "会場").unwrap();
            let draft = |title: &str, due: &str| malakt_core::TaskDraft {
                title: title.into(),
                due: Some(due.into()),
                ..Default::default()
            };
            let desk = db
                .store
                .create_task(Some(&venue.id), &draft("であつて平", "2099-12-20 18:30"))
                .unwrap();
            let milk = db
                .store
                .create_task(None, &draft("久の平和を", "2099-12-01"))
                .unwrap();
            (desk, milk)
        })
    });
    let (window, view) = open(cx, wide());
    cx.run_until_parked();
    // 標準では何も作らない
    assert!(os.lock().unwrap().items.is_empty());

    start_reminders_sync(cx, window, &view);
    cx.run_until_parked();
    {
        let os = os.lock().unwrap();
        assert_eq!(os.titles_in("の安全と生存 / 会場"), ["であつて平"]);
        assert_eq!(os.titles_in("Malakt Mahoz"), ["久の平和を"]);
        assert_eq!(
            os.find("であつて平").unwrap().due_parts(),
            Some((2099, 12, 20, Some((18, 30))))
        );
    }

    // アプリで完了にすると、リマインダーも完了になる
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| s.set_task_status(&desk.id, Status::Completed))
        })
    });
    cx.run_until_parked();
    assert!(os.lock().unwrap().find("であつて平").unwrap().done);

    // リマインダーで完了にすると、1 分以内にタスクも完了になる
    os.lock().unwrap().set_done("久の平和を", true);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(61));
    cx.run_until_parked();
    assert_eq!(
        store(cx, |s| s.task(&milk.id).unwrap().status),
        Status::Completed
    );

    // 落ち着いたら、もう書き直さない
    let writes = os.lock().unwrap().writes;
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(61));
    cx.run_until_parked();
    assert_eq!(os.lock().unwrap().writes, writes);

    // 解除すると、作ったリマインダーとリストが消える。タスクは残る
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

/// アクセスが許可されなかったら、設定はオフに戻り、理由が画面に出る。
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
                        title: "久の平和を".into(),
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

/// 自動アップデートの外とのやり取りを差し替える。`check` は探した結果、`install` は入れ替えの結果。
/// 戻り値は、探したときに渡された「見送っている版」と、入れ替えた版の記録。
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

/// 取ってきて置いてある v0.2.0。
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

/// 新しい版を取ってくると上のバーに印が出て、アプリを閉じるときに 1 回だけ入れ替わる。
#[gpui_kit::test]
fn a_new_version_is_installed_when_the_app_closes(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    // つないでいなければ（開発用のビルドなど）、印もメニューの項目も出ない
    assert!(!has(cx, window, "update-now"));
    cx.update(|cx| assert_eq!(malakt_mahoz::update::menu_label(cx), None));

    let root = tempfile::tempdir().unwrap();
    let (checked, installed) = updater(cx, Ok(Some(staged_update(root.path()))), Ok(()));
    assert_eq!(*checked.lock().unwrap(), [None]);
    assert!(has(cx, window, "update-now"));
    // 取ってきただけでは入れ替えない
    assert!(installed.lock().unwrap().is_empty());
    // もう置いてあるので、探し直さない
    cx.update(malakt_mahoz::update::check_now);
    cx.run_until_parked();
    assert_eq!(checked.lock().unwrap().len(), 1);

    cx.update(malakt_mahoz::update::install_on_quit);
    assert_eq!(*installed.lock().unwrap(), ["0.2.0"]);
    // 終了の途中でもう一度呼ばれても、入れ替えは 1 回
    cx.update(malakt_mahoz::update::install_on_quit);
    assert_eq!(installed.lock().unwrap().len(), 1);
    assert!(!has(cx, window, "update-now"));
    cx.update(|cx| assert!(view.read(cx).error.is_none()));
}

/// 設定のメニューで無効にすると、取ってきた版を消し、閉じても入れ替えない。
/// 有効に戻すと、もう一度探す。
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
    // 無効の間は、探しに行かない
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

/// スタートアップの OS への登録を差し替える。返すのは、登録しているかどうか。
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

/// 設定の「スタートアップ」のスイッチで、OS に登録する・外す。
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

/// 登録できなかったら、理由が画面に出て、オフのまま。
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

/// 登録できない OS では、設定に出さない。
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

/// 閉じるときに入れ替えられなかったら、次に開いたウィンドウに理由が 1 回だけ出て、
/// その版はもう取ってこない。
#[gpui_kit::test]
fn a_failed_install_is_shown_on_the_next_launch(cx: &mut TestAppContext) {
    start(cx);
    let root = tempfile::tempdir().unwrap();
    let staged = staged_update(root.path());
    let (checked, installed) = updater(
        cx,
        Ok(Some(staged.clone())),
        Err("v0.2.0 に更新できませんでした。/Applications れた国会における"),
    );
    cx.update(malakt_mahoz::update::install_on_quit);
    assert_eq!(*installed.lock().unwrap(), ["0.2.0"]);
    assert!(!staged.dir.exists());

    let (_, view) = open(cx, wide());
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).error.as_deref(),
            Some("v0.2.0 に更新できませんでした。/Applications れた国会における")
        )
    });
    let (_, second) = open(cx, wide());
    cx.update(|cx| assert!(second.read(cx).error.is_none()));
    // 次に探すときは、失敗した版を見送る
    cx.update(malakt_mahoz::update::check_now);
    cx.run_until_parked();
    assert_eq!(*checked.lock().unwrap(), [None, Some("0.2.0".to_owned())]);
}

/// 取ってきたものが使えなかったら画面に出す。つながらないだけなら何も出さない。
#[gpui_kit::test]
fn a_bad_download_is_reported_but_being_offline_is_not(cx: &mut TestAppContext) {
    use malakt_mahoz::update::Error;
    start(cx);
    let (window, view) = open(cx, wide());
    updater(cx, Err(Error::Offline("てその権威は国".into())), Ok(()));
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

/// どの幅でも、一覧の上のボタンは重ならず、タイトルは読める幅で残る。サブワークスペースの見出しも出る。
/// AI bot を開いても、列を広げても同じ。
#[gpui_kit::test]
fn narrow_widths_keep_the_title_and_never_overlap(cx: &mut TestAppContext) {
    use malakt_mahoz::state::{Column, COLUMN_MAX, TITLE_MIN};
    start(cx);
    let ws = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let s = &mut db.store;
            let ws = s.create_workspace(None, "民は恒").unwrap();
            s.create_workspace(Some(&ws.id), "れら").unwrap();
            s.set_workspace_date(&ws.id, Some(&malakt_core::view::today()))
                .unwrap();
            let d = malakt_core::TaskDraft {
                title: "の協和による".into(),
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
            let case = format!("憲 {width}、AI bot {ai}、との協和に {widened}");
            ui(cx, window, |window, _| {
                // 右のボタンは、たがいに重ならない
                let mut right = px(0.);
                for id in header {
                    let button = window.find(id).bounds();
                    assert!(button.left() >= px(0.), "{case}: {id} 維持し専制と隷");
                    if button.left() >= right {
                        right = button.right();
                    } else {
                        // 次の行へ送ったボタンは、左から並び直す
                        assert!(
                            button.left() < px(200.) || button.left() >= right,
                            "{case}: {id} るもので"
                        );
                        right = button.right();
                    }
                }
                // AI bot がウィンドウを覆う幅では、一覧は見えない
                let chat = window.try_find("ai-resize").map(|e| e.bounds().left());
                if chat.is_some_and(|left| left < px(200.)) {
                    return;
                }
                // サブワークスペースの見出しは、表でもカードでもタスクの上に出る
                let folder = window
                    .try_find(("folder", 0usize))
                    .unwrap_or_else(|| panic!("{case}: 民の代表者がこれを行使しその福利は国民"))
                    .bounds();
                // タイトルは、表でもカードでも読める幅がある。重ねた AI bot にも隠れない
                let title = window
                    .try_find(("title", 0usize))
                    .unwrap_or_else(|| panic!("{case}: 制と隷従圧迫と偏狭を"))
                    .bounds();
                assert!(folder.bottom() <= title.top(), "{case}");
                let shown = chat.map_or(title.right(), |left| left.min(title.right()));
                assert!(
                    shown - title.left() >= px(TITLE_MIN * scale * 0.6),
                    "{case}: 争の惨禍が起る {:?}",
                    shown - title.left()
                );
                // 表では、見出しと行の列がそろう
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

    // 列を広げて入らなくなったら、右の列から出さなくなる。追加のボタンは右の端に残る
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

    // ホームの「期限が近いタスク」も、タイトルが残る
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

/// 名前の書きかけを Esc で捨てたあと、もう一度 Esc を押すとダイアログが閉じる。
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
    ui(cx, window, |window, cx| window.input("自覚するの", cx));
    ui(cx, window, |window, cx| window.press("escape", cx));
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.person_naming, None);
        assert_eq!(view.modal, Modal::Appearance);
    });
    ui(cx, window, |window, cx| window.press("escape", cx));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));

    // ワークスペースの名前を捨てたあとも、キーが画面に届く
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

/// タスクの「担当者を登録」はメニューを開く。いちばん下の「新規担当として登録」は、ダイアログを
/// 出さずに「新規担当者」を足して担当にし、その行で名前を書ける。足した人は親のワークスペースと
/// そのサブワークスペースで選べる。ほかのワークスペースの人は、メニューから選ぶとここでも選べる。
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
    // ほかのワークスペースの人は、担当を選ぶところに並ばない
    cx.update(|cx| {
        let view = view.read(cx);
        let here = view.people_in(Some(&sub));
        assert!(here.iter().all(|p| p.id != g6lrz0o8));
        assert!(view.people_in(Some(&b)).iter().any(|p| p.id == g6lrz0o8));
        assert!(view.people_in(None).iter().all(|p| p.id != g6lrz0o8));
    });

    // メニューのいちばん下が「新規担当として登録」。押すとすぐ増えて担当に入り、名前を書ける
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
    // 名前を書いても、担当のまま
    assert_eq!(assignees(cx), std::slice::from_ref(&new.id));
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.person_naming, None);
        // 親のワークスペースでもサブワークスペースでも選べて、ほかのワークスペースでは選べない
        assert!(view.people_in(Some(&a)).iter().any(|p| p.id == new.id));
        assert!(view.people_in(Some(&sub)).iter().any(|p| p.id == new.id));
        assert!(view.people_in(Some(&b)).iter().all(|p| p.id != new.id));
    });

    // メニューの上には、ほかのワークスペースの人が並ぶ。選ぶと、ここでも選べるようになって担当に入る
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

    // 元に戻すと、担当からも、このワークスペースからも外れる
    cx.update(|cx| view.update(cx, |v, cx| v.undo(false, cx)));
    assert_eq!(
        person(cx, "mjqq5dfm").unwrap().workspace_ids,
        std::slice::from_ref(&b)
    );
    assert_eq!(assignees(cx), std::slice::from_ref(&new.id));

    // 担当者のダイアログで、すべてのワークスペースで使う担当者にできる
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
    // 3 つ目は 2 つ目のワークスペース。選ぶと、そこでだけ使う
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
}

/// 担当者は、ダイアログの中で「新規担当者」として増やし、その行で名前を書く。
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

    // 押すとすぐ増えて、名前が全部選ばれた入力欄になる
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

    // 名前を押すと書き直せる。Esc は書きかけを捨てて、ダイアログは開いたまま
    let row = cx.update(|cx| {
        let view = view.read(cx);
        view.people
            .iter()
            .position(|p| p.name == "zcqb7stw")
            .unwrap()
    });
    ui(cx, window, |window, cx| window.click(("person", row), cx));
    ui(cx, window, |window, cx| window.input("自覚するの", cx));
    ui(cx, window, |window, cx| window.press("escape", cx));
    assert_eq!(names(cx), ["zcqb7stw"]);
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.person_naming, None);
        assert_eq!(view.modal, Modal::Appearance);
    });

    // 書き直して、ほかの場所（追加のボタン）を押すと保存され、次の人が増える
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

    // 空にして Enter を押すと、「新規担当者」のまま
    ui(cx, window, |window, cx| {
        window.press("backspace", cx);
        window.press("enter", cx);
    });
    assert_eq!(names(cx).len(), 2);
    assert!(names(cx).contains(&malakt_mahoz::state::NEW_PERSON_NAME.to_owned()));
    // もう一度 Esc でダイアログが閉じる
    ui(cx, window, |window, cx| window.press("escape", cx));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
}

/// ふつうのキーで操作する。↑↓ で選び、Enter で開き、F2 で名前を変え、Delete で確認を出して消す。
/// 入力欄の中では、同じキーは文字の編集のまま。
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

    // 何も選んでいないときの F2 は、見ているワークスペースの名前の変更
    key(cx, "f2");
    cx.update(|cx| {
        let naming = view.read(cx).workspace_naming.clone();
        assert_eq!(naming.map(|n| n.id), Some(ws.clone()));
    });
    // 名前の入力欄の中では、↓ や Delete は一覧に届かない
    key(cx, "down");
    key(cx, "delete");
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.cursor, None);
        assert_eq!(v.modal, Modal::None);
    });
    // ↓ は名前の末尾へ動く（選んでいた名前は選ばれていない）。選び直して打ち替える
    ui(cx, window, |window, cx| {
        window.press("secondary-a", cx);
        window.input("しごと", cx);
        window.press("enter", cx);
    });
    assert_eq!(store(cx, |s| s.workspace(&ws).unwrap()).name, "しごと");

    // ↓ で 1 行目、もう一度で 2 行目。End と Home で端へ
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

    // Shift+↓ で続けてチェックが付き、Space で 1 行ずつ変わる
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

    // Ctrl+C でリンクがクリップボードに入る
    key(cx, "secondary-c");
    let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(copied, Some(malakt_core::tasklink::url(&second)));

    // Enter で開き、Esc で閉じる
    key(cx, "enter");
    cx.update(|cx| assert_eq!(view.read(cx).panel, Some(second.clone())));
    key(cx, "escape");
    cx.update(|cx| assert_eq!(view.read(cx).panel, None));

    // F2 でタイトルをその場で変える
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

    // Ctrl+D で複製。できたタスクが選ばれる
    key(cx, "secondary-d");
    let tasks = all_tasks(cx);
    assert_eq!(tasks.len(), 4);
    let copy = tasks.iter().find(|t| t.title == "二の次 のコピー").unwrap();
    assert_eq!(copy.workspace_id.as_deref(), Some(ws.as_str()));
    cx.update(|cx| assert_eq!(view.read(cx).cursor, Some(copy.id.clone())));

    // Delete は確認を出す。Esc でやめると消えない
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

    // Ctrl+F で検索欄へ。その中の Delete や ↓ は文字の編集で、一覧は動かない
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

    // Esc で検索欄を出て、もう一度で行の選択も外れる。そのあとの F2 はワークスペースの名前
    key(cx, "escape");
    key(cx, "escape");
    cx.update(|cx| assert_eq!(view.read(cx).cursor, None));

    // Ctrl+N で新しいタスクができて、そのままタイトルを書ける
    key(cx, "secondary-n");
    ui(cx, window, |window, cx| {
        window.input("四", cx);
        window.press("enter", cx);
    });
    let tasks = all_tasks(cx);
    assert_eq!(tasks.len(), 4);
    assert!(tasks.iter().any(|t| t.title == "四"));
    key(cx, "escape");

    // F1 でキーの一覧、Ctrl+, でフォントとカラー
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

/// 一覧の中のまとまりの名前（上から順）。
fn keys_shown(cx: &mut TestAppContext, view: &Entity<MainView>) -> Vec<&'static str> {
    cx.update(|cx| {
        let help = view.read(cx).keys_help.clone().expect("キー操作の一覧");
        help.read(cx).shown(cx).iter().map(|g| g.title).collect()
    })
}

/// Ctrl+?（⌘?）でキー操作の一覧が開く。今いる場所のキーが先頭で、書いた言葉で絞れる。Esc で一覧だけが閉じ、
/// 開く前の場所に戻る。設定の「キー操作の一覧」からも、設定の上に開く。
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

    // タスクの画面で開くと、タスクの画面のキーが先頭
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
    // 書いた言葉で絞る。一覧のキー（↓ や Space）は検索の欄の文字のまま
    ui(cx, window, |window, cx| window.input("新しいタブ", cx));
    assert_eq!(keys_shown(cx, &view), ["ブラウザのタブ"]);
    key(cx, "down");
    cx.update(|cx| assert_eq!(view.read(cx).cursor, None));
    ui(cx, window, |window, cx| {
        window.press("secondary-a", cx);
        window.input("原理に基く", cx);
    });
    assert!(keys_shown(cx, &view).is_empty());
    ui(cx, window, |window, _| {
        assert!(window.try_find(("keys-group", 0usize)).is_none())
    });

    // Esc で一覧だけが閉じ、元の場所でキーが効く
    key(cx, "escape");
    cx.update(|cx| assert_eq!(view.read(cx).pane_overlay, None));
    ui(cx, window, |window, cx| {
        assert!(view.read(cx).focus.is_focused(window))
    });

    // Ctrl+/ でも開き、もう一度押すと閉じる。開き直すと検索の欄は空
    key(cx, "secondary-/");
    cx.update(|cx| assert_eq!(view.read(cx).pane_overlay, Some(PaneOverlay::Help)));
    assert_eq!(keys_shown(cx, &view)[0], "タスクの画面");
    key(cx, "secondary-/");
    cx.update(|cx| assert_eq!(view.read(cx).pane_overlay, None));

    // 設定の「キー操作の一覧」から、設定の上に開く。Esc で閉じても設定は開いたまま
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
    // ペインのキーの割り当ては設定で選ぶ
    ui(cx, window, |window, cx| {
        window.click(("pane-keys", 1usize), cx)
    });
    cx.update(|cx| assert_eq!(view.read(cx).pane_keys, Keys::Tmux));
    assert_eq!(
        store(cx, |s| s.setting("panes.keys").unwrap()).as_deref(),
        Some("tmux")
    );
}

/// Ctrl+Z で元に戻し、Ctrl+Y でやり直す。編集、削除、画面の外からの変更（AI など）、貼り付けのどれも戻せる。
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

    // タイトルを変えて、戻して、やり直す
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

    // 削除を戻す
    key(cx, "delete");
    ui(cx, window, |window, cx| {
        window.click("confirm-delete-tasks", cx)
    });
    assert_eq!(titles(cx), ["二"]);
    key(cx, "secondary-z");
    assert_eq!(titles(cx), ["一二", "二"]);

    // 画面の操作を通らない変更（AI が変えた分）も、1 つ前の操作として戻せる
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

    // 文字を貼り付けると、1 行が 1 つのタスクになる。戻すと、まとめて消える
    cx.update(|cx| {
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
            "諸国民を\n\nhttps://ij8nrifm.example/a\n".into(),
        ))
    });
    key(cx, "secondary-v");
    assert_eq!(
        titles(cx),
        ["https://ij8nrifm.example/a", "一二", "二", "諸国民を"]
    );
    assert!(all_tasks(cx)
        .iter()
        .all(|t| t.workspace_id.as_deref() == Some(ws.as_str())));
    key(cx, "secondary-z");
    assert_eq!(titles(cx), ["一二", "二"]);

    // コピーしたタスクを貼り付けると、写しができる
    key(cx, "home");
    key(cx, "secondary-c");
    key(cx, "secondary-v");
    assert_eq!(titles(cx), ["一二", "一二", "二"]);

    // 入力欄の中の Ctrl+Z は文字の編集で、タスクは戻らない
    key(cx, "secondary-f");
    ui(cx, window, |window, cx| window.input("一", cx));
    key(cx, "secondary-z");
    assert_eq!(all_tasks(cx).len(), 3);
}

/// ワークスペースの一覧に、サブワークスペースが見出しの行として入る。見出しは開く・閉じるができ、
/// 開くと中のタスクと、さらに下のサブワークスペースが出る。
#[gpui_kit::test]
fn sub_workspaces_fold_inside_the_task_list(cx: &mut TestAppContext) {
    use gpui_kit::VisualTestContext;
    use malakt_core::view::ListRow;
    start(cx);
    let (ws, hall, setup, press) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let s = &mut db.store;
            let ws = s.create_workspace(None, "民は恒").unwrap();
            let hall = s.create_workspace(Some(&ws.id), "会場").unwrap();
            let setup = s.create_workspace(Some(&hall.id), "れら").unwrap();
            let press = s.create_workspace(Some(&ws.id), "会に").unwrap();
            s.add_task_in(Some(&ws.id), "和による成果").unwrap();
            s.add_task_in(Some(&hall.id), "法はかかる").unwrap();
            s.add_task_in(Some(&setup.id), "われらとわ").unwrap();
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
    // 行を「名前 数」（見出し）と「タイトル」（タスク）で書き出す。見出しは、開いていれば v、閉じていれば > を付ける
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

    // 最初は、見出しだけが閉じて並ぶ。数は、さらに下のサブワークスペースの分も含む
    assert_eq!(rows(cx), ["0:>会場 2", "0:>会に 0", "0:和による成果"]);
    assert!(!has(cx, window, "include-descendants"));
    cx.update(|cx| assert_eq!(view.read(cx).counts.open, 3));

    // 矢印を押すと開き、サブのサブも同じように開ける。中の行は 1 段ずつ下がる
    click(cx, ("folder-toggle", 0usize).into());
    assert_eq!(
        rows(cx),
        [
            "0:v会場 2",
            "1:>れら 1",
            "1:法はかかる",
            "0:>会に 0",
            "0:和による成果"
        ]
    );
    click(cx, ("folder-toggle", 1usize).into());
    assert_eq!(
        rows(cx),
        [
            "0:v会場 2",
            "1:vれら 1",
            "2:われらとわ",
            "1:法はかかる",
            "0:>会に 0",
            "0:和による成果"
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

    // 開いた見出しは設定に残る
    let saved = cx.update(|cx| view.read(cx).session_state(cx));
    let mut open_ids = vec![hall.id.clone(), setup.id.clone()];
    open_ids.sort();
    assert_eq!(saved.list_open, open_ids);

    // 絞り込むと、条件に合うタスクがないサブワークスペースは出ない
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.query.q = "わ".into();
            v.refilter();
            cx.notify();
        })
    });
    assert_eq!(rows(cx), ["0:v会場 1", "1:vれら 1", "2:われらとわ"]);
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.query.clear_filters();
            v.refilter();
            cx.notify();
        })
    });

    // 完了のタブでも、見出しは残る
    click(cx, "tab-closed".into());
    assert_eq!(rows(cx), ["0:v会場 0", "1:vれら 0", "0:>会に 0"]);
    click(cx, "tab-open".into());

    // ↑↓ は見出しにも止まり、Space で開く・閉じる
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
            "1:>れら 1",
            "1:法はかかる",
            "0:>会に 0",
            "0:和による成果"
        ]
    );
    // 見出しから Shift+↓ を押すと、すぐ下のタスクまでを選ぶ。いちばん上のタスクへは飛ばない
    key(cx, "shift-down");
    cx.update(|cx| {
        let v = view.read(cx);
        let picked: Vec<_> = v
            .tasks
            .iter()
            .filter(|t| v.selected.contains(&t.id))
            .map(|t| t.title.clone())
            .collect();
        assert_eq!(picked, ["法はかかる"]);
    });
    // 見出しへ戻って Shift+↑ を押しても、上にタスクがないので何も変わらない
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
    // 上の見出しを閉じると、中の見出しを選んでいたのは外れる
    click(cx, ("folder-toggle", 0usize).into());
    assert_eq!(rows(cx), ["0:>会場 2", "0:>会に 0", "0:和による成果"]);
    cx.update(|cx| assert_eq!(view.read(cx).cursor, None));
    // Enter は、選んでいる見出しのワークスペースへ移る
    key(cx, "down");
    key(cx, "down");
    key(cx, "enter");
    cx.update(|cx| assert_eq!(view.read(cx).nav, Nav::Workspace(press.id.clone())));
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(ws.id.clone()), cx)));

    // タスクを見出しへドラッグすると、そのサブワークスペースへ移る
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
    assert_eq!(rows(cx), ["0:>会場 2", "0:>会に 1"]);
    cx.update(|cx| assert_eq!(view.read(cx).nav, Nav::Workspace(ws.id.clone())));

    // 開いたサブワークスペースのタスクの行へ落とすと、そのサブワークスペースのその位置に入る
    click(cx, ("folder-toggle", 0usize).into());
    click(cx, ("folder-toggle", 3usize).into());
    assert_eq!(
        rows(cx),
        [
            "0:v会場 2",
            "1:>れら 1",
            "1:法はかかる",
            "0:v会に 1",
            "1:和による成果"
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
            "1:>れら 1",
            "0:v会に 2",
            "1:和による成果",
            "1:法はかかる"
        ]
    );
    let moved = all_tasks(cx)
        .into_iter()
        .find(|t| t.title == "法はかかる")
        .unwrap();
    assert_eq!(moved.workspace_id.as_deref(), Some(press.id.as_str()));

    // 見出しの行を押すと、そのワークスペースへ移る
    click(cx, ("folder", 0usize).into());
    cx.update(|cx| assert_eq!(view.read(cx).nav, Nav::Workspace(hall.id.clone())));
    assert_eq!(rows(cx), ["0:>れら 1"]);

    // 狭い幅のカード表示でも、同じ行が出て同じように開ける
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
        assert_eq!(v.tasks[v.visible[0]].title, "われらとわ");
    });
}

/// サブワークスペースの一覧の上に、最上位からのパンくずが出る。押すとその段のワークスペースへ移る。
/// 深いときは間を「…」にまとめ、そこから選べる。最上位では出さない。
#[gpui_kit::test]
fn breadcrumbs_lead_to_upper_workspaces(cx: &mut TestAppContext) {
    start(cx);
    let (top, hall, setup, desk, chair) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let s = &mut db.store;
            let top = s.create_workspace(None, "民は恒").unwrap();
            let hall = s.create_workspace(Some(&top.id), "会場").unwrap();
            let setup = s.create_workspace(Some(&hall.id), "れら").unwrap();
            let desk = s.create_workspace(Some(&setup.id), "わ").unwrap();
            let chair = s.create_workspace(Some(&desk.id), "由の").unwrap();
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

    // 最上位では出さない
    go(cx, &top);
    assert!(!has(cx, window, "crumbs"));

    // 3 段目では、上の 2 段と今いる所が並ぶ
    go(cx, &setup);
    assert!(has(cx, window, "crumbs"));
    for id in [&top, &hall, &setup] {
        let at = crumb(cx, id);
        assert!(has_id(cx, window, at), "{id}");
    }
    assert!(!has(cx, window, "crumb-more"));

    // 段を押すと、そのワークスペースへ移る
    let at = crumb(cx, &hall);
    ui(cx, window, |window, cx| window.click(at, cx));
    cx.update(|cx| assert_eq!(view.read(cx).nav, Nav::Workspace(hall.clone())));

    // 今いる所は押しても移らない
    go(cx, &setup);
    let at = crumb(cx, &setup);
    ui(cx, window, |window, cx| window.click(at, cx));
    cx.update(|cx| assert_eq!(view.read(cx).nav, Nav::Workspace(setup.clone())));

    // 5 段目では、最上位・「…」・上の 1 段・今いる所の 4 つにまとめる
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

/// ファイルを、その id の要素の上に落とす。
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

/// 背景の画像を選ぶところに画像を落とすと、その画像が背景になる。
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

/// 自分の画像を足すと、小さくして保存され、ワークスペースのアイコンになる。足した画像はあとからも選べる。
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
    // 開けないファイルは、名前を出して断る。アイコンはそのまま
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

    // SVG は色のまま小さな PNG になる
    let svg = dir.path().join("logo.svg");
    std::fs::write(
        &svg,
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 400 400"><circle cx="200" cy="200" r="180" fill="#e5484d"/></svg>"##,
    )
    .unwrap();
    // 画像は、ダイアログの上に落としてもアイコンになる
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

    // ほかのアイコンにしても、足した画像は一覧の先頭に残っていて、押すと戻せる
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

    // 同じ画像をもう一度足しても増えない
    cx.update(|cx| view.update(cx, |v, cx| v.add_icon_file(&ws, &svg, cx)));
    assert_eq!(store(cx, |s| s.custom_icons().unwrap()), [custom]);

    // 絞り込んでいる間は、足した画像を出さない
    ui(cx, window, |window, cx| {
        window.click(("icon-category", 0usize), cx)
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find(("ws-custom-icon", 0usize)).is_none());
    });
}

/// 値のボタンを押すとメニューが開き、もう一度押すと閉じる。外を押しても、Esc でも閉じる。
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
    // 同じボタンを押すと閉じる（閉じてすぐ開き直さない）
    ui(cx, window, |window, cx| {
        window.click(("status", 0usize), cx)
    });
    assert!(!open(cx));
    // もう一度押すと開く
    ui(cx, window, |window, cx| {
        window.click(("status", 0usize), cx)
    });
    assert!(open(cx));
    // ほかの値のボタンを押すと、そちらが開く
    ui(cx, window, |window, cx| window.click(("prio", 0usize), cx));
    assert!(open(cx));
    ui(cx, window, |window, cx| window.press("escape", cx));
    assert!(!open(cx));
    // Esc で閉じたあと、同じボタンですぐ開ける
    ui(cx, window, |window, cx| window.click(("prio", 0usize), cx));
    assert!(open(cx));
    // 外を押すと閉じる
    ui(cx, window, |window, cx| window.click("task-search", cx));
    assert!(!open(cx));
}

/// 状態は押して選ぶとすぐ変わる。コメントを付けるときだけダイアログが開く。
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

    // 一覧の状態を押すとメニューが開く。2 つ目は「進行中」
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

    // 最後の項目は「コメントを付けて変更…」。ここからだけダイアログが開く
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

    // 詳細のボタンも、押すとすぐ変わる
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

    // 知らせの「元に戻す」で、すぐ戻せる
    ui(cx, window, |window, cx| window.click("notice-undo", cx));
    assert_eq!(status(cx), Status::NeedsAction);
    ui(cx, window, |window, _| {
        assert!(window.try_find("notice-undo").is_none());
    });
    // 知らせは一覧の右下の「＋」に重なる。知らせを押しても、下のボタンは押されない
    cx.update(|cx| assert_eq!(view.read(cx).detail.as_ref().unwrap().task.id, id));
    ui(cx, window, |window, cx| window.click("to-cancelled", cx));

    // 詳細の状態からも選べる。1 つ目は「未着手」
    ui(cx, window, |window, cx| window.click("p-status", cx));
    ui(cx, window, |window, cx| {
        window.press("down", cx);
        window.press("enter", cx);
    });
    assert_eq!(status(cx), Status::NeedsAction);

    // コメントを付けるボタンでダイアログが開く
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

/// ダイアログの外側の暗い所を押すと、いちばん上の 1 枚だけが閉じる。
/// 中で押し始めて外で離したときは閉じない。書きかけのコメントは残る。
#[gpui_kit::test]
fn clicking_outside_closes_the_top_dialog(cx: &mut TestAppContext) {
    use malakt_mahoz::state::SubModal;
    start(cx);
    let (window, view) = open(cx, wide());
    let id = cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| {
                let draft = malakt_core::TaskDraft {
                    title: "託によるもの".into(),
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

    // 設定の上に書体の一覧を重ねる。外側を押すと一覧だけが閉じ、もう一度押すと設定が閉じる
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

    // 中で押し始めて外で離しても、外で押し始めて中で離しても、閉じない
    let inside = spot(cx, "dialog", true);
    let outside = spot(cx, "dialog", false);
    press(cx, inside, outside);
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Appearance));
    press(cx, outside, inside);
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Appearance));
    press(cx, outside, outside);
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));

    // 状態の変更に書きかけたコメントは、外側を押して閉じても、同じタスクで開き直すと残っている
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
                .update(cx, |s, cx| s.set_value("らはこれに", window, cx))
        })
    })
    .unwrap();
    let outside = spot(cx, "dialog", false);
    press(cx, outside, outside);
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
    ask(cx);
    assert_eq!(comment(cx), "らはこれに");
    // キャンセルで閉じたときは残さない
    ui(cx, window, |window, cx| window.click("modal-cancel", cx));
    ask(cx);
    assert_eq!(comment(cx), "");
}

/// メインのウィンドウを閉じると、追加のウィンドウと AI bot のウィンドウも閉じる。
/// 閉じたメインのウィンドウは、次の起動で追加のウィンドウと一緒に戻る。
#[gpui_kit::test]
fn closing_main_window_closes_the_others(cx: &mut TestAppContext) {
    start(cx);
    cx.update(malakt_mahoz::quit_when_main_closes);
    let (main, _) = cx.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    let (second, second_view) = cx.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    let (third, _) = cx.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    cx.update(|cx| {
        malakt_mahoz::open_ai_window(malakt_mahoz::PaneMode::ChatWindow, cx).unwrap();
        second_view.update(cx, |v, cx| v.go(Nav::All, cx));
    });
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows().len()), 4);

    // 追加のウィンドウを閉じても、ほかのウィンドウは残る
    cx.update_window(third, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows().len()), 3);
    assert_eq!(cx.update(|cx| malakt_mahoz::session::saved(cx)).len(), 2);
    assert!(cx.update_window(second, |_, _, _| ()).is_ok());

    // メインを閉じると、全部閉じる
    cx.update_window(main, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows().len()), 0);

    // 次の起動では、メインと追加のウィンドウが戻る
    let saved = cx.update(|cx| malakt_mahoz::session::saved(cx));
    assert_eq!(saved.len(), 2);
    assert_eq!(saved[0].nav, "home");
    assert_eq!(saved[1].nav, "all");
}

/// メインと一緒に最小化するウィンドウを覚えて、メインを戻すときに、開いているものだけを返す。
#[gpui_kit::test]
fn windows_minimized_with_the_main_window_come_back_together(cx: &mut TestAppContext) {
    use malakt_mahoz::session;
    start(cx);
    let (main, _) = cx.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    let (second, _) = cx.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    let (third, _) = cx.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| session::main_window(cx)), Some(main));

    // メインを最小化したときに開いていた 2 枚を覚える。もう 1 度呼んでも、覚えは変わらない
    let tucked = cx.update(|cx| session::tuck(vec![second, third], cx));
    assert_eq!(tucked, vec![second, third]);
    assert!(cx.update(|cx| session::tuck(vec![second], cx)).is_empty());

    // 最小化している間に閉じたウィンドウは、戻すものに入らない
    cx.update_window(third, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    assert_eq!(cx.update(session::untuck), vec![second]);

    // 戻したあとは、覚えが空になる
    assert!(cx.update(session::untuck).is_empty());
}

/// 画面の下のバーは、知らせも失敗も 1 分で閉じる。マウスが乗っている間は閉じない。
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
        window.input("持し専制と隷従圧迫", cx);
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

    // 出し直した知らせは、そこから 1 分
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

    // マウスが乗っている間は閉じず、離れたら閉じる
    set_status(cx, Status::NeedsAction);
    ui(cx, window, |window, cx| window.hover("notice", cx));
    cx.executor().advance_clock(NOTICE_LIFE * 2);
    cx.run_until_parked();
    assert!(notice(cx).is_some());
    ui(cx, window, |window, cx| window.hover("nav-all", cx));
    assert!(notice(cx).is_none());

    // 動きを付けているときは、薄くなってから消える。消えかけでも、乗れば戻る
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

    // 失敗も 1 分で閉じる。後ろに隠れていた知らせも一緒に閉じる
    // 定数の文は、何度入れても同じ置き場所の文字列になる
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

    // 失敗を出し直したら、同じ文でも別の文でも、そこから 1 分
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

    // 失敗も、マウスが乗っている間は閉じない
    fail(cx, "保存できませんでした。");
    ui(cx, window, |window, cx| window.hover("notice", cx));
    cx.executor().advance_clock(NOTICE_LIFE * 2);
    cx.run_until_parked();
    assert!(error(cx).is_some());
    ui(cx, window, |window, cx| window.hover("nav-all", cx));
    assert!(error(cx).is_none());

    // 失敗が閉じたあとに出した知らせは、そこから 1 分
    set_status(cx, Status::Completed);
    cx.executor().advance_clock(NOTICE_LIFE - second);
    cx.run_until_parked();
    assert!(notice(cx).is_some());
    cx.executor().advance_clock(second);
    cx.run_until_parked();
    assert!(notice(cx).is_none());
}

/// 設定の「動作」に「AI のタブのシェル」があり、押すとシェルを選ぶメニューが開く。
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

/// 絞り込みの右の × は、いつも同じ場所にあり、効いているときだけ押せる。押すとその絞り込みだけ外れる。
#[gpui_kit::test]
fn each_filter_is_cleared_by_its_own_x(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let s = &mut db.store;
            s.add_task_in(None, "することを決").unwrap();
            s.add_task_in(None, "の協和による").unwrap();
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
    // 何も絞り込んでいないときも置いてあり、押せない
    let before: Vec<_> = ids.iter().map(|id| place(cx, id)).collect();
    for id in ids {
        assert!(disabled(cx, id), "{id} 惨禍が起る");
    }

    // キーワードを打つと、検索の × だけが押せるようになる
    ui(cx, window, |window, cx| {
        window.click("task-search", cx);
        window.input("することを", cx);
    });
    cx.update(|cx| assert_eq!(view.read(cx).visible.len(), 1));
    assert!(!disabled(cx, "task-search-clear"));
    assert!(disabled(cx, "f-status-clear"));
    // × が押せるようになっても、欄の場所と大きさは変わらない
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

    // 状態と優先度を絞り込む。状態の × は状態だけを外す
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.query.status = Some(Status::InProcess);
            v.query.priority = Some(malakt_core::view::Priority::High);
            v.query.my_role = Some(Role::A);
            v.query.assignee = malakt_core::view::AssigneeFilter::Unassigned;
            v.query.category = Some("れら".into());
            v.refilter();
            cx.notify();
        })
    });
    for id in &ids[1..] {
        assert!(!disabled(cx, id), "{id} の憲法は");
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
        assert!(disabled(cx, id), "{id} 惨禍が起る");
    }
}

/// 一覧の検索は、タイトルのほかにラベル・説明・担当者・URL・コメント・添付のファイル名の中も探す。空白で区切ると、
/// 全部の語を含むタスクだけが残る。検索している間にコメントを書く・直す・消すと、すぐ結果が変わる。
#[gpui_kit::test]
fn the_search_looks_inside_tasks(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    let (venue, gear) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let s = &mut db.store;
            let jl1czvlt = s.create_person("Jl1czvlt", false).unwrap();
            // 自分も担当にして、未完了のタブに出す
            let me = s.people().unwrap().into_iter().find(|p| p.is_self).unwrap();
            let venue = s
                .create_task(
                    None,
                    &malakt_core::TaskDraft {
                        title: "することを決".into(),
                        description: "民に存 3 つ".into(),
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
                        title: "の協和による".into(),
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
        ("民に", vec![venue.id.clone()]),
        ("jl1czvlt", vec![venue.id.clone()]),
        ("ＧＥＡＲ", vec![gear.id.clone()]),
        ("マイク", vec![gear.id.clone()]),
        ("協和 マイク", vec![gear.id.clone()]),
        ("決 マイク", vec![]),
    ] {
        search(cx, text);
        assert_eq!(shown(cx), want, "{text}");
    }

    // 検索している間に書いたコメントでも見つかり、直す・消すと外れる
    search(cx, "代表");
    assert!(shown(cx).is_empty());
    let note = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let note = db
                .store
                .add_comment(&venue.id, None, "の代表 10 とを")
                .unwrap();
            cx.notify();
            note
        })
    });
    cx.run_until_parked();
    assert_eq!(shown(cx), std::slice::from_ref(&venue.id));
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store.update_comment(&note.id, "しその福利は国").unwrap();
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert!(shown(cx).is_empty());
    search(cx, "福利");
    assert_eq!(shown(cx), std::slice::from_ref(&venue.id));
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store.delete_comment(&note.id).unwrap();
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert!(shown(cx).is_empty());

    // 添付のファイル名でも見つかる。検索している間に添付しても、すぐ出る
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

    // 検索をやめると、コメントの写しを手放して全部が出る
    ui(cx, window, |window, cx| {
        window.click("task-search-clear", cx)
    });
    assert_eq!(shown(cx).len(), 2);
}

/// 入力欄を 2 つだけ置いた画面。↑↓ の動きを確かめる。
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

/// 1 行の欄では、↑ で文の先頭へ、↓ で文の末尾へ動く。Shift を押せば、そこまで選ぶ。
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
        window.input("久の平和を", cx);
    });
    let len = "久の平和を".len();

    at(cx, 6..6);
    ui(cx, window, |window, cx| window.press("up", cx));
    assert_eq!(selected(cx), (0..0, false), "↑ で先頭へ");
    ui(cx, window, |window, cx| window.press("down", cx));
    assert_eq!(selected(cx), (len..len, false), "↓ で末尾へ");
    // 押し続けても、そこにとどまる
    ui(cx, window, |window, cx| window.press("down", cx));
    assert_eq!(selected(cx), (len..len, false));

    at(cx, 6..6);
    ui(cx, window, |window, cx| window.press("shift-up", cx));
    assert_eq!(selected(cx), (0..6, true), "Shift+↑ るそもそも国政");
    ui(cx, window, |window, cx| window.press("shift-down", cx));
    assert_eq!(
        selected(cx),
        (6..len, false),
        "Shift+↓ で、ることを決意しここに主権が国"
    );

    // 選んでいるときの ↑ も、選ぶのをやめて先頭へ
    at(cx, 3..9);
    ui(cx, window, |window, cx| window.press("up", cx));
    assert_eq!(selected(cx), (0..0, false));
}

/// 複数行の欄では、↑↓ はまず行を動き、いちばん上の行の ↑ で文の先頭へ、いちばん下の行の ↓ で
/// 文の末尾へ動く。折り返した行も、見た目の行で数える。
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
        "↑ がこれ 1 行目へ: {range:?}"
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

/// 1 行の文が折り返していれば、上の見た目の行の ↑ で先頭へ動く前に、まず見た目の行を上がる。
#[gpui_kit::test]
fn up_moves_by_wrapped_rows_first(cx: &mut TestAppContext) {
    let (window, view) = open_fields(cx);
    let area = cx.update(|cx| view.read(cx).area.clone());
    let text = "に信頼してわれらの安、切の憲法法令及び詔勅を排、法を確定するそもそも国政は国民。";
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
        "信託によるもので、狭を 1 つ上の見た目の行へ: {range:?}"
    );
}

/// アプリの入力欄（タスクを追加する欄）でも、↑ で先頭へ、↓ で末尾へ動く。
#[gpui_kit::test]
fn up_goes_to_the_start_in_quick_add(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        window.click("nav-all", cx);
        window.click("quick-add", cx);
        window.input("久の平和を", cx);
    });
    let quick_add = cx.update(|cx| view.read(cx).inputs.quick_add.clone());
    let cursor = |cx: &mut TestAppContext| cx.update(|cx| quick_add.read(cx).selected_range());
    let len = "久の平和を".len();
    assert_eq!(cursor(cx), len..len);
    ui(cx, window, |window, cx| window.press("up", cx));
    assert_eq!(cursor(cx), 0..0, "↑ で先頭へ");
    ui(cx, window, |window, cx| window.press("down", cx));
    assert_eq!(cursor(cx), len..len, "↓ で末尾へ");
}

/// 期限は開始日からの範囲で出る。見せ方（日付・相対）は、期限のセルと見出しの右クリックと、
/// 設定の「表示」で選べ、どのウィンドウの一覧にも同じように出る。
#[gpui_kit::test]
fn due_format_is_picked_from_the_due_column_and_settings(cx: &mut TestAppContext) {
    use malakt_core::view::{self, DueFormat};
    use malakt_mahoz::state::Column;
    start(cx);
    let today = view::today();
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let draft = malakt_core::TaskDraft {
                title: "ために諸国民と".into(),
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

    // 期限のセルを右クリックすると、見せ方のメニューが開く（行のメニューは開かない）
    right_click(cx, ("due-cell", 0usize).into());
    ui(cx, window, |window, _| {
        assert!(window.try_find_by_label("日付で表示").is_some());
        assert!(window.try_find_by_label("削除").is_none());
    });
    pick(cx, window, "相対で表示");
    assert_eq!(format(cx), DueFormat::Relative);
    assert_eq!(saved(cx).as_deref(), Some("relative"));

    // 見出しの右クリックのメニューにも同じ項目がある。日付に戻すと、保存した値は消える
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
    // ほかの見出しのメニューには出さない
    right_click(cx, ("col-menu", Column::Status as usize).into());
    ui(cx, window, |window, _| {
        assert!(window.try_find_by_label("昇順で並べ替え").is_some());
        assert!(window.try_find_by_label("相対で表示").is_none());
    });
    right_click(cx, ("col-menu", Column::Status as usize).into());

    // 設定の「タスク」の「一覧」にも同じ項目がある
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
    // 設定の検索でも見つかる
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

/// AI bot が書いたコメント（bot が起こしたエージェントの CLI・コマンドからも）は、bot の今の名前と顔で出し、
/// メインの bot には星を付ける。どこから書いたか（エージェント・コマンド）は印で出す。消した bot は、
/// 書いたときの名前で出す。詳細の上の「更新」と、コメント欄の出来事も同じ。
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
            // 書いたあとで名前を変えた・消した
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
    // 星はメインの bot のコメントにだけ付く。詳細の上の「更新」にも付く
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

/// 誰がいつ作り、何をどう変えたかが、詳細の上・変更履歴・コメント欄の出来事に出る。
/// 自分・AI（自動の実行）・外のエージェント・リマインダーを分けて残す。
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
                    title: "その権力は".into(),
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
            d.description = "こに主権が国".into();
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
        // 変更履歴は 1 回の変更ごとにまとまり、作成から全部記録されている
        let entries = history::entries(&detail.changes);
        assert_eq!(entries.len(), 4);
        assert!(!history::misses_older(&entries));
    });

    // 変更履歴を開く。説明の出来事からも開ける
    ui(cx, window, |window, cx| window.click("history", cx));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::History));
    cx.update(|cx| view.update(cx, |v, cx| v.dismiss(cx)));
    ui(cx, window, |window, cx| {
        window.click(("event-history", 2usize), cx)
    });
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::History));

    // 差分の文字は、ドラッグで選んで Ctrl+C（macOS は ⌘C）でコピーできる
    let ids: Vec<String> = cx
        .update_window(window, |_, window, _| {
            ["history-1-0-after", "history-1-0-0-after"]
                .into_iter()
                .filter(|id| window.try_find(*id).is_some())
                .map(String::from)
                .collect()
        })
        .unwrap();
    let added = ids.first().expect("原理でありこの憲法はかかる").clone();
    let mut bounds = None;
    ui(cx, window, |window, _| {
        bounds = Some(
            window
                .find(gpui_kit::SharedString::from(added.clone()))
                .bounds(),
        )
    });
    let b = bounds.unwrap();
    // ダイアログを開いている間も、フォーカスはタスクの画面にある
    cx.update_window(window, |_, window, cx| {
        let focus = view.read(cx).focus.clone();
        window.focus(&focus, cx)
    })
    .unwrap();
    {
        use gpui_kit::{point, Modifiers, MouseButton, VisualTestContext};
        // 枠の余白（左右 0.625rem）の内側から、右の端まで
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
    assert_eq!(copied.as_deref(), Some("こに主権が国"));
}

/// 詳細の「繰り返し」をその場のメニューで選び、時刻と AI への指示を付ける。
/// 時刻が来ると次の回が一覧に出て、繰り返しは新しい回へ移る。Ctrl+Z で設定を戻せる。
#[gpui_kit::test]
fn repeat_is_chosen_in_place_and_makes_the_next_copy(cx: &mut TestAppContext) {
    start(cx);
    // 2099-11-30 は月曜
    let task = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let draft = malakt_core::TaskDraft {
                title: "は平和を維持し".into(),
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

    // 時刻は、メニューの「時刻」から
    ui(cx, window, |window, cx| window.click("task-repeat", cx));
    pick(cx, window, "時刻");
    pick(cx, window, "9:00");
    assert_eq!(repeat(cx).unwrap().rule.label(), "毎週 月 9:00");
    assert_eq!(repeat(cx).unwrap().next_at, "2099-12-07 09:00");

    // AI への指示は、その場で書いて Enter
    ui(cx, window, |window, cx| window.click("repeat-ai-add", cx));
    ui(cx, window, |window, cx| {
        window.input("て自由のもたらす恵沢を確", cx);
        // Shift+Enter で改行できる。長い指示は折り返して全部見える
        window.press("shift-enter", cx);
        window.input("法令及び詔勅を排除する日", cx);
        window.press("enter", cx);
    });
    assert_eq!(
        repeat(cx).unwrap().ai,
        "て自由のもたらす恵沢を確\n法令及び詔勅を排除する日"
    );
    ui(cx, window, |window, _| {
        assert!(window.find("repeat-ai-text").visible());
    });

    // Ctrl+Z で、指示を書く前に戻る
    ui(cx, window, |window, cx| window.press("secondary-z", cx));
    assert_eq!(repeat(cx).unwrap().ai, "");

    // 時刻が来ると次の回ができ、繰り返しはそちらへ移る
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
    // 開いている前の回は「なし」に戻る
    ui(cx, window, |window, _| {
        assert!(window.find_by_label("繰り返し: なし").visible());
    });
    // 外す
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_panel(&copy.id, window, cx))
    });
    ui(cx, window, |window, cx| window.click("task-repeat", cx));
    pick(cx, window, "なし");
    assert!(store(cx, |s| s.repeat(&copy.id).unwrap()).is_none());
}

/// 詳細の予想工数は、値を押すとその場に開く欄で決める。「1日3時間」のような書き方を Enter で保存し、
/// チップはすぐ保存、単位ごとの − ＋ で足し引きし、クリアで外して閉じる。完了にすると所要時間が出て、
/// 統計のダイアログで完了の数が数えられる。
#[gpui_kit::test]
fn estimate_is_typed_picked_and_counted_in_the_stats(cx: &mut TestAppContext) {
    use malakt_core::estimate::Estimate;
    start(cx);
    cx.update(|cx| malakt_mahoz::theme::set_overlay(false, cx).unwrap());
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        window.click("nav-all", cx);
        window.click("quick-add", cx);
        window.input("したわれら", cx);
        window.press("enter", cx);
    });
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
    let estimate = |cx: &mut TestAppContext| all_tasks(cx)[0].estimate;
    let open_now = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).estimate_pick.is_some());
    let click = |cx: &mut TestAppContext, id: &'static str| {
        ui(cx, window, |window, cx| window.click(id, cx));
    };

    // 書いて Enter で保存して閉じる
    click(cx, "estimate-value");
    assert!(open_now(cx));
    ui(cx, window, |window, cx| {
        window.input("1日3時間", cx);
        window.press("enter", cx);
    });
    assert_eq!(estimate(cx), Some(Estimate::new(0, 1, 3, 0)));
    assert!(!open_now(cx));

    // 読めない書き方では保存せず、開いたまま。Esc で閉じる
    click(cx, "estimate-value");
    ui(cx, window, |window, cx| {
        window.press("secondary-a", cx);
        window.input("は国民が", cx);
        window.press("enter", cx);
    });
    assert!(open_now(cx));
    assert_eq!(estimate(cx), Some(Estimate::new(0, 1, 3, 0)));
    ui(cx, window, |window, cx| window.press("escape", cx));
    assert!(!open_now(cx));

    // チップはすぐ保存し、開いたまま。＋ − は単位ごとに足し引きする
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
    // クリアで外して閉じる
    click(cx, "estimate-clear");
    assert_eq!(estimate(cx), None);
    assert!(!open_now(cx));
    click(cx, "estimate-value");
    click(cx, "estimate-hours-plus");
    assert_eq!(estimate(cx), Some(Estimate::new(0, 0, 1, 0)));
    ui(cx, window, |window, cx| window.press("escape", cx));

    // 進行中にしてから完了にすると、所要時間が出て、統計で数えられる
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
        // 予想工数（1時間）に対する所要時間の棒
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
        // グラフ: 推移は 1 か月の日ごと、今日の棒に 1 件。分布と比は 1 時間以内・50% 以内に 1 件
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

/// CalDAV のサーバー（メモリの中）とパスワードの置き場を差し替える。
fn caldav(
    cx: &mut TestAppContext,
    refuse: Option<&'static str>,
) -> (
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
                        name: "われらの子孫の".into(),
                        read_only: false,
                    }],
                    user: None,
                })
            }
        }),
        connect: std::sync::Arc::new(move |_, _, _| Box::new(connect_to.clone())),
    };
    cx.update(|cx| malakt_mahoz::caldav::connect(caldav, cx));
    (server, secrets)
}

/// 「設定」の「連携と同期」を開き、「連携を追加」でプロバイダを選ぶ。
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

/// 「その他の CalDAV アカウント」を選び、サーバー（`https://` は省く）・ユーザー名・
/// パスワード・説明を入れて Enter で足す。
fn fill_caldav_form(cx: &mut TestAppContext, window: AnyWindowHandle, view: &Entity<MainView>) {
    pick_sync_provider(cx, window, view, "caldav-pick-other");
    // サーバーの欄から書き始める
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

/// アカウントの欄を書いて「次へ」、見つかったカレンダー（最初は全部チェック）のまま「追加」。
fn add_caldav_account(cx: &mut TestAppContext, window: AnyWindowHandle, view: &Entity<MainView>) {
    fill_caldav_form(cx, window, view);
    ui(cx, window, |window, _| {
        assert!(window.find(("caldav-new-on", 0usize)).visible());
    });
    ui(cx, window, |window, cx| window.click("caldav-finish", cx));
    cx.run_until_parked();
    wait_sub_closed(cx, window);
}

/// 閉じた重ねたダイアログが消えるのを待つ。消えるまでは、下のダイアログを押せない。
fn wait_sub_closed(cx: &mut TestAppContext, window: AnyWindowHandle) {
    std::thread::sleep(std::time::Duration::from_millis(200));
    ui(cx, window, |_, _| {});
}

/// アカウントを足し、カレンダーを新しいワークスペースにつなぐと、サーバーのタスクが入り、
/// アプリのタスクがサーバーへ出る。説明の末尾の URL は URL 欄に出る。外してもタスクは残る。
#[gpui_kit::test]
fn caldav_calendar_syncs_with_a_workspace(cx: &mut TestAppContext) {
    start(cx);
    let (server, secrets) = caldav(cx, None);
    server.lock().edit(
        "/dav/cal/r1.ics",
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Other//EN\r\nBEGIN:VTODO\r\nUID:r1\r\n\
         SUMMARY:使しその福利は\r\nDESCRIPTION:れらとわれら\\n\\nhttps://tasks.ij8nrifm.example/t/r1\r\n\
         ESTIMATED-DURATION:PT1H30M\r\nSTATUS:NEEDS-ACTION\r\nEND:VTODO\r\nEND:VCALENDAR\r\n",
    );
    let (window, view) = open(cx, wide());
    cx.run_until_parked();
    // アカウントを足すまでは、サーバーに触らない
    assert!(server.lock().calls.is_empty());

    add_caldav_account(cx, window, &view);
    let accounts = store(cx, |s| s.caldav_accounts().unwrap());
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].label(), "チーム");
    ui(cx, window, |window, _| {
        // 足したら重ねたダイアログは閉じ、「連携と同期」の一覧にアカウントが出る
        assert!(window.try_find("caldav-name").is_none());
        assert!(window.find(("caldav-account", 0usize)).visible());
    });
    use malakt_mahoz::caldav::Secrets;
    assert_eq!(secrets.get(&accounts[0].id).unwrap().as_deref(), Some("pw"));

    // アカウントの名前のワークスペースの下に、カレンダーの名前のサブワークスペースができ、
    // すぐ同期する
    let workspaces = store(cx, |s| s.workspaces().unwrap());
    let parent = workspaces
        .iter()
        .find(|w| w.name == "チーム")
        .expect("アカウントの名前のワークスペース");
    assert_eq!(parent.parent_id, None);
    let w = workspaces
        .iter()
        .find(|w| w.name == "われらの子孫の")
        .expect("カレンダーの名前のワークスペース")
        .clone();
    assert_eq!(w.parent_id.as_ref(), Some(&parent.id));
    let task = store(cx, |s| {
        s.tasks(w.id.as_str(), &TaskFilter::default()).unwrap()
    })
    .into_iter()
    .find(|t| t.title == "使しその福利は")
    .expect("サーバーのタスク");
    assert_eq!(task.description, "れらとわれら");
    assert_eq!(
        task.urls,
        vec!["https://tasks.ij8nrifm.example/t/r1".to_owned()]
    );
    assert_eq!(
        task.estimate,
        Some(malakt_core::estimate::Estimate::new(0, 0, 1, 30))
    );

    // アプリで足したタスクは、少し待つとサーバーへ出る
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.write(cx, |s| {
                s.add_task_in(Some(&w.id), "ために諸国民と").map(|_| ())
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
        .any(|(_, ics)| ics.contains("SUMMARY:ために諸国民と")));
    cx.update(|cx| assert!(view.read(cx).error.is_none()));

    // 外すと、アカウントとパスワードが消え、タスクは両方に残る
    ui(cx, window, |window, cx| {
        window.click(("caldav-remove", 0usize), cx)
    });
    // ごみ箱ではまだ外れず、確認が出る。「いいえ」なら残る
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

/// サーバーに接続できなければ、アカウントは足さず、理由をダイアログの中に出す。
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
        // 欄は開いたまま、直してもう一度送れる
        assert!(window.find("caldav-url").visible());
    });
    // キャンセルで閉じ、もう一度開くとプロバイダを選ぶところから始まる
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

/// 調べている間に Esc でダイアログを閉じたら、あとで答えが来てもアカウントは足さない。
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
        // 閉じたのは重ねたダイアログだけで、設定は開いたまま
        assert!(window.try_find("caldav-url").is_none());
        assert!(window.find("caldav-add").visible());
    });
}

/// 追加のときにチェックを外したカレンダーはつながない。あとから一覧のチェックボックスで
/// つなぐと、アカウントの名前のワークスペースの下にサブワークスペースを作る。外すと
/// 「接続しない」になり、付け直すと前のワークスペースにつなぎ直す。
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

    // チェックを付けると、親とサブワークスペースを作ってつなぎ、同期する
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

    // 外すと接続しない。ワークスペースは残る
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

    // チェックを付け直すと、前のワークスペースにつなぎ直す（同じ名前を増やさない）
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
    // メニューの「新しいワークスペース」は、同じ親の下にもう 1 つ作る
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
    // メニューの「接続しない」でも外せる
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

/// サーバーが決まっているプロバイダ（Fastmail）は、サーバーの欄を出さずにそのサーバーへ
/// つなぐ。リマインダーのない OS では、リマインダーを選べない。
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
    // 欄が空のまま押すと、足りないものを挙げる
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

/// プラグインを待つ。コマンドは別のスレッドで動くので、終わるまで画面のタスクを回す。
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
    panic!("の行為によつて再び戦争の");
}

/// 設定の「プラグイン」で見本のプラグインを承認して有効にし、タスクとワークスペースの右クリックから
/// 動かす。結果はクリップボードに入り、知らせが出る。ファイルが変わったら「変更あり」になって動かない。
#[gpui_kit::test]
fn plugins_are_approved_then_run_from_the_right_click_menu(cx: &mut TestAppContext) {
    use malakt_mahoz::plugins;
    use malakt_mahoz::state::{CustomizeSection, SubModal};
    start(cx);
    // 見本のプラグインを、作業用のフォルダーに写して読む（標準のフォルダーは読まない）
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
            let ws = s.create_workspace(None, "勅を").unwrap();
            let task = s
                .create_task(
                    Some(&ws.id),
                    &malakt_core::TaskDraft {
                        title: "深く自覚す".into(),
                        ..Default::default()
                    },
                )
                .unwrap();
            s.create_task(
                Some(&ws.id),
                &malakt_core::TaskDraft {
                    title: "禍が".into(),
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

    // スイッチで承認の画面が出る。キャンセルしたら有効にならない
    ui(cx, window, |window, cx| {
        window.click(("plugin-switch", 0usize), cx)
    });
    cx.update(|cx| assert_eq!(view.read(cx).sub_modal, Some(SubModal::EnablePlugin)));
    // 許すこと（読むだけ）と、コマンドを出す場所（タスクとワークスペース）が並ぶ
    ui(cx, window, |window, _| {
        assert!(window.try_find(("plugin-permission", 0usize)).is_some());
        assert!(window.try_find(("plugin-permission", 1usize)).is_none());
        assert!(window.try_find(("plugin-command", 1usize)).is_some());
        // 詳細の欄・一覧の列・AI と MCP のツールも並ぶ
        assert!(window.try_find(("plugin-field-line", 0usize)).is_some());
        assert!(window.try_find(("plugin-column-line", 0usize)).is_some());
        assert!(window.try_find(("plugin-tool-line", 0usize)).is_some());
    });
    ui(cx, window, |window, cx| {
        window.click("plugin-approve-cancel", cx)
    });
    assert_eq!(state(cx), Some(plugins::State::Off));

    // ロックが有効なら、パスキーで確かめてから有効にする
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

    // タスクの右クリックから動かすと、Markdown がクリップボードに入る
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
        Some("- [ ] 深く自覚す\n  - [ ] 禍が")
    );
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.notice.as_deref(), Some("2 行をコピーしました"));
        assert_eq!(v.error, None);
    });

    // ワークスペースの右クリックにも出る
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
    assert!(clipboard(cx).unwrap().contains("- [ ] 深く自覚す"));

    // AI からも、一覧・無効にする・有効にする（承認の画面を出す）ができる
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

    // 有効にしたあとでファイルが変わったら「変更あり」になり、メニューから消える
    std::fs::write(dir.join("plugin.wasm"), b"\0asm\x01\0\0\0").unwrap();
    cx.update(plugins::refresh);
    assert_eq!(state(cx), Some(plugins::State::Changed));
    let ix = row_of(cx, &task.title);
    right_click(cx, ("title", ix).into());
    ui(cx, window, |window, _| {
        assert!(window.try_find_by_label("Markdown でコピー").is_none());
    });
}

/// プラグインが足した設定の画面・詳細の欄・一覧の列。設定は保存して開き直すと同じものが戻り、
/// 開いて閉じるだけでは何も変わらず、開いている間にほかの場所が変えた項目を古い中身で上書きしない。
/// 設定はプラグインごとで、ほかのプラグインに移らない。
#[gpui_kit::test]
fn plugin_settings_fields_and_columns(cx: &mut TestAppContext) {
    use malakt_mahoz::state::{CustomizeSection, SubModal};
    use malakt_mahoz::{plugin_views, plugins};
    start(cx);
    // 見本のプラグインを 2 つ（ID だけ違う）、作業用のフォルダーに写す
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
                        title: "深く自覚す".into(),
                        ..Default::default()
                    },
                )
                .unwrap();
            for (title, status) in [("禍が", Status::Completed), ("画像", Status::NeedsAction)]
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
    // 承認したものとして保存する（承認の画面は plugins_are_approved_then_run_from_the_right_click_menu）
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
    // 表の列の右に、プラグインの列が入る幅
    let (window, view) = open(cx, win(1600., 800.));
    ui(cx, window, |window, cx| window.click("nav-all", cx));

    // 一覧の列に、完了したサブタスクの数が出る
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

    // 詳細に、サブタスクの進み具合の欄が出る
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
    // サブタスクを完了にすると、列と欄が作り直される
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

    // 設定の画面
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
    // 開いて閉じるだけでは、何も保存しない
    close_settings(cx);
    assert_eq!(saved(cx, "task-markdown"), None);

    // オンとオフ・選ぶもの・文字を変えて保存する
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
        window.input("する日本", cx);
    });
    // 書いている間に、ほかの場所（AI）がオンとオフを変えても、保存で戻さない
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
        serde_json::json!({"due": true, "bar": "●○", "heading": "する日本"})
    );
    close_settings(cx);
    // 開き直すと、同じものが戻る
    open_settings(cx);
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).plugin_setting_text("heading", cx).as_deref(),
            Some("する日本")
        );
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find_by_label("●○").is_some());
    });
    // 開いている間に、ほかの場所が見出しを変えたら、触らずに閉じても古い中身で上書きしない
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            let args = serde_json::json!({"plugin_id": "task-markdown", "setting_id": "heading", "value": "存を保持"});
            v.run_ai_tool("set_plugin_setting", &args, window, cx)
                .unwrap();
        })
    });
    close_settings(cx);
    assert_eq!(values(cx)["heading"], "存を保持");
    // 印の設定で、欄が作り直される
    wait_for(cx, |cx| {
        field(cx)
            .first()
            .is_some_and(|(_, t)| t == "●●●●●●●●●● **2 / 2** 件が完了")
    });
    // もう 1 つのプラグインの設定は変わらず、欄も最初の印のまま
    assert_eq!(saved(cx, "task-markdown-2"), None);
    assert_eq!(field(cx)[1].1, "■■■■■■■■■■ **2 / 2** 件が完了");

    // 正しくない値は保存せず、理由を返す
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

/// 「予想工数を超えた」の絞り込みは、時間がたって超えたタスクも 1 分のうちに出す。
#[gpui_kit::test]
fn the_over_estimate_filter_follows_the_clock(cx: &mut TestAppContext) {
    use malakt_core::estimate::Estimate;
    use malakt_core::timing::{Basis, EndBasis, StartBasis};
    start(cx);
    // 進行中にした時から数える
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
    // 2 時間前に進行中にしたことにする（画面の中の値だけ。データベースは読み直さない）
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

/// 所要時間の基準に PR の時刻を選ぶと、タスクに付けた PR の時刻を gh で読んで数える。
/// 読み直すと新しい時刻（マージ）が入り、読めなければ何が読めなかったかをエラーに出す。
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

    // 基準を選ぶまでは読まない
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

    // 終わりを「PR をマージした時」に。マージしたあとに読み直すと、そこまでになる
    *merged.lock().unwrap() = Some(now - H);
    ui(cx, window, |window, cx| window.click("elapsed-basis", cx));
    pick(cx, window, "PR をマージした時");
    cx.run_until_parked();
    assert_eq!(reads.lock().unwrap().len(), 2);
    let s = task_span(cx).unwrap();
    assert_eq!((s.ms(), s.running), (2 * H, false));

    // 読めない PR は、どの PR かをエラーに出す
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
    // 前に読んだ時刻（別の PR）では数えない
    assert_eq!(
        all_tasks(cx)[0].pr.as_ref().map(|p| p.url.as_str()),
        Some("https://github.com/o/r/pull/7")
    );
    assert_eq!(task_span(cx), None);
}

/// 一覧の上のインポートで、ほかのツール（Redmine）の CSV を今のワークスペースに取り込める。
/// もう一度取り込んでも増えない。
#[gpui_kit::test]
fn importing_another_tools_csv_into_the_workspace(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("issues.csv");
    std::fs::write(
        &path,
        "#,トラッカー,ステータス,題名,担当者\n5,るこ,新規,国民の代表,zcqb7stw\n6,バグ,終了,われらはこれ,\n",
    )
    .unwrap();
    start(cx);
    let workspace = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| db.store.create_workspace(None, "久の").unwrap())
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

/// 「連携と同期」の「連携を追加」で Redmine を選び、ファイルとサーバーを入れて取り込むと、
/// 新しいワークスペースにチケットの URL つきで入る。ファイルを選ばずに押すとエラーが出る。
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

/// 「連携を追加」で Redmine を選び、「方法」で「同期する」にすると、サーバーと API キーを入れて
/// プロジェクトを選べる。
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
    // サーバーと API キーだけ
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

/// 「連携を追加」で Backlog を選び、「方法」で「同期する」にすると、スペースと API キーを入れて
/// プロジェクトを選べる。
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
    // サーバーと API キーだけ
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

/// 「連携を追加」で Notion を選び、「方法」で「同期する」にすると、トークンだけを入れて
/// データベースを選べる。足したアカウントは Notion のワークスペースの名前で出る。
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
    // 最初はファイルからの取り込み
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
    // トークンを入れずに進めると、何が足りないかが出る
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

/// 「連携を追加」で Slack を選び、「方法」で「同期する」にすると、リストの URL だけを入れて
/// リストを選べる。トークンは Slack CLI が持つので、アプリには保存しない。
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
                    name: "権力".into(),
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
    // 最初は取り込み（リマインダーかリスト）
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
    // Slack リストでない URL は、そう出る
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
    assert!(workspaces.iter().any(|w| w.name == "権力"));
}

/// 「連携を追加」で ClickUp を選び、「方法」で「同期する」にすると、トークンだけを入れて
/// リストを選べる。足したアカウントは ClickUp のユーザーの名前で出る。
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
    // 最初はファイルからの取り込み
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
    // トークンを入れずに進めると、何が足りないかが出る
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

/// プラグインの標準のフォルダーは、足したフォルダーと同じ × で外し、外したあとは「追加」で戻す。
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

/// 左のメニューの AI bot。「+」ですぐ足してその場で名前を書き、行を押すとその bot のチャットが開く。
#[gpui_kit::test]
fn bots_in_the_sidebar(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    let first = store(cx, |s| s.ai_bots().unwrap()).remove(0);
    cx.update(|cx| {
        assert_eq!(view.read(cx).bots.len(), 1);
        assert!(!view.read(cx).ai_open);
    });

    // ダイアログは出ず、「新しい bot」が増えて、その行で名前を書ける。チャットもその bot で開く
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
        window.input("迫と", cx);
        window.press("enter", cx);
    });
    cx.update(|cx| assert_eq!(view.read(cx).bot_naming, None));
    assert_eq!(store(cx, |s| s.ai_bot(&added.id).unwrap()).name, "迫と");

    // 行を押すと、その bot と話す
    ui(cx, window, |window, cx| window.click(("bot", 0usize), cx));
    cx.update(|cx| {
        assert!(view.read(cx).ai_open);
        assert_eq!(view.read(cx).shown_bot(cx), Some(first.id.clone()));
    });

    // 「…」から名前を変える。Esc は書きかけを捨てる
    ui(cx, window, |window, cx| window.click(("bot", 1usize), cx));
    ui(cx, window, |window, cx| {
        window.click(("bot-more", 1usize), cx)
    });
    for key in ["down", "down", "enter"] {
        ui(cx, window, |window, cx| window.press(key, cx));
    }
    cx.update(|cx| assert_eq!(view.read(cx).bot_naming.as_deref(), Some(added.id.as_str())));
    ui(cx, window, |window, cx| {
        window.input("よる成果と", cx);
        window.press("escape", cx);
    });
    cx.update(|cx| assert_eq!(view.read(cx).bot_naming, None));
    assert_eq!(store(cx, |s| s.ai_bot(&added.id).unwrap()).name, "迫と");

    // 見出しを押すと畳む。もう一度押すと開く
    ui(cx, window, |window, cx| window.click("bots-fold", cx));
    cx.update(|cx| assert!(view.read(cx).bots_folded));
    ui(cx, window, |window, cx| window.click("bots-fold", cx));
    cx.update(|cx| assert!(!view.read(cx).bots_folded));

    // 「…」の「メイン」で、メインの bot にする。選ぶまでは最初の bot がメイン
    assert_eq!(store(cx, |s| s.main_ai_bot().unwrap()).id, first.id);
    cx.update(|cx| assert_eq!(view.read(cx).main_bot, Some(first.id.clone())));
    // メインの bot の行には、アイコンの右下に星が付く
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
    // 星は、新しいメインの bot の行に移る
    assert!(star_on(cx, 1));
    assert!(!star_on(cx, 0));

    // 「…」から消す。メインの bot を消すと、最初の bot がメインになる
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

/// ペインは同じ場所にタブとして重ねられる。タブごとに別の中身を持ち、バーの名前で切り替え、
/// 保存して戻すと同じタブが同じ中身で戻る。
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
        // 足したペインに出る、中身を選ぶところを閉じる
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
    // 右のペインにタブを足すと、そこへ移り、同じ場所に出る
    act(cx, Action::Tab);
    assert_eq!(cx.update(|cx| view.read(cx).layout.tabs(1)), [1, 2]);
    assert_eq!(cx.update(|cx| view.read(cx).layout.focus()), 2);
    assert_eq!(shown(cx), [0, 2]);
    // タブごとに別の場所を持つ
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::All, cx)));
    ui(cx, window, |_, _| {});
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.children[&2].read(cx).nav, Nav::All);
        assert_eq!(v.children[&1].read(cx).nav, Nav::Home);
    });
    // バーに並んだ名前を押すと、そのタブが出る
    // バーには、タブ（名前と ×）と、その右の ＋ が並ぶ。1 つだけのペインも同じ形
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
    // キーでも前後のタブへ移る
    act(cx, Action::TabNext);
    assert_eq!(shown(cx), [0, 2]);
    act(cx, Action::TabPrev);
    assert_eq!(shown(cx), [0, 1]);

    // 保存して戻すと、同じタブが同じ中身で戻る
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

    // ＋ で、そのペインにタブが足される
    ui(cx, window, |window, cx| {
        window.click(("pane-tab-add", 1usize), cx)
    });
    ui(cx, window, |_, _| {});
    cx.simulate_keystrokes(window, "escape");
    ui(cx, window, |_, _| {});
    assert_eq!(cx.update(|cx| view.read(cx).layout.tabs(1)), [1, 3, 2]);
    assert_eq!(shown(cx), [0, 3]);
    // 今のタブが先頭でなくても、名前を押すと中身を選ぶメニューが開くボタンになる
    ui(cx, window, |window, _| {
        assert!(window.find(("pane-title", 3usize)).visible());
        assert!(window.try_find(("pane-title", 1usize)).is_none());
    });
    // 隠れているタブの × で、そのタブだけが閉じる。出しているタブはそのまま
    ui(cx, window, |window, cx| {
        window.click(("pane-tab-close", 2usize), cx)
    });
    ui(cx, window, |_, _| {});
    assert_eq!(cx.update(|cx| view.read(cx).layout.tabs(1)), [1, 3]);
    assert_eq!(shown(cx), [0, 3]);
    assert!(cx.update(|cx| !view.read(cx).children.contains_key(&2)));
    // 出しているタブを閉じると、残りはふつうのペインに戻る
    act(cx, Action::Close);
    assert_eq!(shown(cx), [0, 1]);
    assert!(cx.update(|cx| view.read(cx).layout.tabs(1).is_empty()));
    ui(cx, window, |window, _| {
        assert!(window.try_find(("pane-tab", 3usize)).is_none());
        assert!(window.find(("pane-tab", 1usize)).visible());
    });

    // 狭いペインでは、今のタブだけが名前と × を出し、ほかのタブはアイコンだけになる。
    // 拡大・別ウィンドウ・閉じるのボタンは出さず、タブの行を広く使う
    for _ in 0..2 {
        act(cx, Action::Split(Dir::Right));
    }
    act(cx, Action::Tab);
    act(cx, Action::Tab);
    // 分けると同じ幅に並ぶので、どの境界も半分ずつにして、右の端のペインを狭くする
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
        // 広いペインには、いつものボタンが並ぶ
        assert!(window.find(("pane-close", 0usize)).visible());
    });
    // アイコンだけのタブを押すと、そのタブに替わる
    ui(cx, window, |window, cx| {
        window.click(("pane-tab", tabs[0] as usize), cx)
    });
    ui(cx, window, |_, _| {});
    assert_eq!(cx.update(|cx| view.read(cx).layout.focus()), tabs[0]);
    // × のないアイコンだけのタブも、ホイールクリックで閉じる。今のタブはそのまま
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

/// 分けると、同じ向きに並ぶペインは同じ幅になる。ずらした幅は、境界のダブルクリック・Shift+右クリック、
/// ペインのバーの右クリックのメニュー、ウィンドウのヘッダーの右クリックのメニューで均等に戻る。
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

    // 右に 2 回分けると、3 つとも同じ幅
    split(cx);
    split(cx);
    assert!(even(cx), "{:?}", widths(cx));

    // 境界をダブルクリックすると戻る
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

    // Shift+右クリックでも戻る。Shift なしの右クリックでは変えない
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

    // Ctrl+B = でも戻る（ペインのバーの右クリックのメニューの「幅を均等にする」と同じ）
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

    // ウィンドウのヘッダーの右クリックのメニュー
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

    // 1 つだけに戻すと、ヘッダーのメニューに出さない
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

/// ボタンにマウスを乗せて色が移る間は、乗せたボタンのある部分（上のバー）だけを描き直し、
/// ほかの部分（左のメニュー、一覧）は前の絵を使う。少しあとに、全部を 1 回描き直す。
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
    assert!(reused > 0, "理でありこの、と信義に信頼してわれらの");
    // 前の絵を使ったあとは、少し待って全部を描き直す（見張っていないものの変化も出す）
    cx.executor().advance_clock(malakt_mahoz::part::OWED);
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| window.render_frame(cx))
        .unwrap();
    assert!(!cx.update(|cx| view.read(cx).parts.reusing()));
}

/// ウィンドウを動かすだけでは、画面を描き直さない（中身はウィンドウの中の位置で描いているので、
/// 前の絵のままでよい）。前は動かすたびに全部を作り直し、bot の実行中は特に重かった。
/// 大きさを変えたときは、全部を描き直す。
#[gpui_kit::test]
fn moving_the_window_does_not_redraw_it(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| window.render_frame(cx))
        .unwrap();
    // 描いたあとに残っている描き直し（ホバーの色など）を先に済ませる
    cx.run_until_parked();
    cx.simulate_window_frame(window);
    let frames = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).parts.frames());
    let before = frames(cx);
    cx.run_until_parked();
    cx.simulate_window_frame(window);
    assert_eq!(frames(cx), before, "ものであつてその権威は国民に由来");
    for step in 1..=5 {
        let at = gpui_kit::point(px(40. * step as f32), px(20. * step as f32));
        cx.simulate_window_move(window, at);
        cx.run_until_parked();
        cx.simulate_window_frame(window);
    }
    assert_eq!(
        frames(cx),
        before,
        "及び詔勅を排除する日本国民は恒久の平和を"
    );
    assert_eq!(
        cx.update_window(window, |_, window, _| window.bounds().origin)
            .unwrap(),
        gpui_kit::point(px(200.), px(100.))
    );
    cx.simulate_window_resize(window, size(px(1300.), px(820.)));
    cx.run_until_parked();
    cx.simulate_window_frame(window);
    assert!(frames(cx) > before, "もたらす恵沢を確保し政府の行為に");
    assert!(!cx.update(|cx| view.read(cx).parts.reusing()));
}

/// 設定の「タスク」「ワークスペース」のページ。選んだ値は保存され、開き直しても同じで、
/// 新しいタスク・ワークスペース・統計に効く。開いて閉じるだけでは何も変わらず、
/// 別のウィンドウで変えた値を古い値で上書きしない。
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

    // 左のページに「タスク」「ワークスペース」がある。開いて閉じるだけでは何も書かない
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

    // 新しいタスクの値を選ぶ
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
    // 0 は未所属、1 が「仕事」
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

    // 別のウィンドウで優先度を変えてから、こちらで期限を変えても、優先度は戻らない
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

    // すべてのタスクで追加すると、選んだワークスペースに、選んだ値で入る
    close(cx);
    ui(cx, window, |window, cx| {
        window.click("nav-all", cx);
        window.click("quick-add", cx);
        window.input("ために諸国民と", cx);
        window.press("enter", cx);
    });
    let tasks = all_tasks(cx);
    let task = tasks.iter().find(|t| t.title == "ために諸国民と").unwrap();
    assert_eq!(task.workspace_id.as_deref(), Some(ws.id.as_str()));
    assert_eq!(task.status, Status::InProcess);
    assert_eq!(task.priority, 9);
    assert!(task.assignee_ids.is_empty());
    let week = malakt_core::view::add_days(&malakt_core::view::today(), 7);
    assert_eq!(task.due.as_deref(), Some(week.as_str()));

    // 開き直した（新しく開いた）ウィンドウでも同じ値から始まる
    let (_third, third) = open(cx, wide());
    let quick = cx.read(|cx| third.read(cx).quick.clone());
    assert_eq!((quick.status, quick.priority), (Status::InProcess, 9));

    // 追加行の記憶をオフにすると、追加行で選んだ値を覚えない
    open_at(cx, Section::NewTask);
    ui(cx, window, |window, cx| {
        window.click("task-remember-switch", cx)
    });
    assert!(!prefs(cx).remember_quick);
    ui(cx, window, |window, cx| {
        window.click("task-remember-switch", cx)
    });
    assert!(prefs(cx).remember_quick);

    // 担当者全員の完了
    open_at(cx, Section::TaskDone);
    ui(cx, window, |window, cx| {
        window.click(("task-all-done", 1usize), cx)
    });
    assert!(!prefs(cx).all_done_completes);

    // 統計の期間と週の区切り。統計を開くと、選んだ期間から始まる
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

    // 新しいワークスペースの追加位置とアイコンの自動選択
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

    // ワークスペースごとの設定を選んで開く
    open_at(cx, Section::EachWorkspace);
    ui(cx, window, |window, cx| {
        window.click("workspace-settings-open", cx)
    });
    assert_eq!(
        cx.read(|cx| view.read(cx).sub_modal),
        Some(SubModal::WorkspaceSettingsPick)
    );
    // 並びは 家（先頭に追加）、仕事
    ui(cx, window, |window, cx| {
        window.click(("workspace-pick", 1usize), cx)
    });
    assert_eq!(
        cx.read(|cx| view.read(cx).modal.clone()),
        Modal::WorkspaceSettings(ws.id.clone())
    );
}

/// タスクの詳細は、ヘッダーの「…」のメニューから右や下に分けたペイン、タブ、別のウィンドウに出せる。
/// 詳細だけを置いたペインは、保存して戻すと同じペインに戻り、× でペインごと閉じる。
#[gpui_kit::test]
fn the_task_detail_moves_to_a_pane_or_a_window(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    let id: String = cx.update(|cx| {
        view.update(cx, |v, cx| {
            let draft = malakt_core::TaskDraft {
                title: "託によるもの".into(),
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
    // 詳細だけを置いたペイン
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

    // 開いて閉じるだけでは、ペインは増えない
    open_task(cx);
    ui(cx, window, |window, cx| window.click("detail-menu", cx));
    ui(cx, window, |window, cx| window.press("escape", cx));
    cx.update(|cx| assert_eq!(view.read(cx).layout.panes().len(), 1));

    // 右に分けて出すと、一覧の詳細は閉じ、右のペインに詳細だけが出る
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
        // 詳細のペインは、詳細を開いていた場所にそろう
        assert_eq!(v.children[&pane].read(cx).nav, Nav::All);
        assert_eq!(v.shown_nav(cx), Nav::All);
    });
    ui(cx, window, |window, _| {
        let scoped = window.within(("pane", pane as usize));
        assert!(scoped.try_find("detail-menu").is_some());
        assert!(scoped.try_find("close-panel").is_some());
    });

    // 保存して戻すと、同じペインに同じタスクの詳細が戻る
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

    // 詳細のペインの × で、ペインごと閉じる
    ui(cx, window, |window, cx| {
        window
            .within(("pane", pane as usize))
            .click("close-panel", cx)
    });
    cx.update(|cx| assert_eq!(view.read(cx).layout.panes().len(), 1));
    assert!(task_panes(cx).is_empty());

    // 下に分けても、タブで重ねても出せる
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

    // 詳細のペインの「一覧に戻す」で、そのペインはタスクの一覧に戻り、詳細は一覧の上に開いたまま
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

    // 詳細のペインの「別のウィンドウに出す」で、ペインごと新しいウィンドウに移る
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

    // 別のウィンドウに出すと、新しいウィンドウが詳細だけを出す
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

// ---- どこに置いたタスクの画面でも、同じ操作ができる ----

/// タスクの画面を置く場所。ウィンドウのメインの画面、そのウィンドウのペイン、2 枚目のウィンドウ、
/// 別のプロセスのウィンドウ。
#[derive(Clone, Copy, Debug)]
enum TaskSpot {
    Main,
    Pane,
    Window,
    Child,
}

/// 置いたタスクの画面。`root` はそのウィンドウのメインのビュー、`view` は画面そのもの。
struct TaskHere {
    window: AnyWindowHandle,
    root: Entity<MainView>,
    view: Entity<MainView>,
    pane: Option<u32>,
    /// 別のプロセスのウィンドウなら、そのプロセスの代わりのアプリ。
    app: Option<TestAppContext>,
}

impl TaskHere {
    /// 置いた画面があるアプリ。画面とそのプロセスのデータベースは、これで触る。
    fn cx(&self, cx: &TestAppContext) -> TestAppContext {
        self.app.clone().unwrap_or_else(|| cx.clone())
    }
}

thread_local! {
    /// 別のプロセスのウィンドウのテストで開いた、データベースのファイル。
    static TASK_DB: std::cell::RefCell<Option<(tempfile::TempDir, std::path::PathBuf)>> =
        const { std::cell::RefCell::new(None) };
}

/// `start` を、別のプロセスの代わりのアプリからも開けるファイルのデータベースでする。
fn start_file(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    let mut store = Store::open(&path).unwrap();
    store.set_due_alert_hour(0).unwrap();
    cx.update(|cx| malakt_mahoz::init(store, cx));
    TASK_DB.with(|db| *db.borrow_mut() = Some((dir, path)));
}

/// 子のプロセスの代わりのアプリを作り、親につないで同じデータベースのファイルを開く。
fn start_task_child(cx: &mut TestAppContext) -> TestAppContext {
    let path = TASK_DB.with(|db| {
        db.borrow()
            .as_ref()
            .map(|(_, path)| path.clone())
            .expect("start_file で始める")
    });
    let child = cx.new_app();
    // 本物の子のプロセスは親より先に終わらない。テストが終わるまで、この代わりのアプリも残す
    std::mem::forget(child.clone());
    let ((to_child, parent_in), (to_parent, child_in)) = malakt_mahoz::ipc::wire::pair();
    let me = cx.update(|cx| malakt_mahoz::ipc::add_child(to_child, parent_in, cx));
    child.update(|cx| malakt_mahoz::ipc::attach_parent(to_parent, child_in, me, |_| {}, cx));
    child.update(|cx| malakt_mahoz::init(Store::open(&path).unwrap(), cx));
    cx.run_until_parked();
    child
}

/// `spot` に「すべてのタスク」の画面を置く。
fn task_place(cx: &mut TestAppContext, spot: TaskSpot) -> TaskHere {
    task_place_sized(cx, spot, wide())
}

/// `task_place` を、`size` のウィンドウで作る。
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
    // 左のメニューは、今のペインの場所を変える
    let mut on = here.cx(cx);
    let cx = &mut on;
    ui(cx, here.window, |window, cx| window.click("nav-all", cx));
    cx.update(|cx| assert_eq!(here.view.read(cx).nav, Nav::All));
    here
}

/// 置いた画面の中の `id` の部品を押す。
fn click_task_here(cx: &mut TestAppContext, here: &TaskHere, id: impl Into<gpui_kit::ElementId>) {
    let id = id.into();
    ui(cx, here.window, |window, cx| match here.pane {
        Some(pane) => window.within(("pane", pane as usize)).click(id.clone(), cx),
        None => window.click(id.clone(), cx),
    });
}

/// 置いた画面の一覧にキーを渡せるよう、その画面にフォーカスを置く。
fn focus_task_here(cx: &mut TestAppContext, here: &TaskHere) {
    let view = here.view.clone();
    ui(cx, here.window, move |window, cx| {
        view.update(cx, |v, cx| {
            v.focus.focus(window, cx);
        })
    });
}

/// 置いた画面の一覧に出ているタスクの数。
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

/// どこに置いたタスクの画面でも、下の入力欄でタスクを追加でき、題を押すとその画面で詳細が開く。
fn adds_and_opens_a_task_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let mut parent = cx.clone();
    let here = task_place(cx, spot);
    let mut on = here.cx(cx);
    let cx = &mut on;
    click_task_here(cx, &here, "quick-add");
    ui(cx, here.window, |window, cx| {
        window.input("久の平和を", cx);
        window.press("enter", cx);
    });
    assert_eq!(all_tasks(cx).len(), 1);
    assert_eq!(visible_here(cx, &here), 1);
    click_task_here(cx, &here, ("title", 0usize));
    let id = all_tasks(cx)[0].id.clone();
    cx.update(|cx| {
        assert_eq!(here.view.read(cx).panel.as_deref(), Some(id.as_str()));
        // ほかの画面では開かない
        if here.root != here.view {
            assert!(here.root.read(cx).panel.is_none());
        }
    });
    // 別のプロセスのウィンドウで足したタスクも、親のプロセスに出る
    assert_eq!(all_tasks(&mut parent).len(), 1);
}
every_task_place!(
    every_task_place_adds_and_opens_a_task_here,
    adds_and_opens_a_task_here
);

/// どこに置いたタスクの画面でも、↓ と Enter でタスクを選んで開ける。
fn keys_pick_and_open_a_task_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let here = task_place(cx, spot);
    let mut on = here.cx(cx);
    let cx = &mut on;
    click_task_here(cx, &here, "quick-add");
    for title in ["正当に", "正と信"] {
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

/// どこに置いたタスクの画面でも、開いたダイアログは Esc で閉じ、開いている間は一覧がキーを受けない。
fn a_dialog_here_holds_the_keys(cx: &mut TestAppContext, spot: TaskSpot) {
    let here = task_place(cx, spot);
    let mut on = here.cx(cx);
    let cx = &mut on;
    click_task_here(cx, &here, "quick-add");
    for title in ["正当に", "正と信"] {
        ui(cx, here.window, |window, cx| {
            window.input(title, cx);
            window.press("enter", cx);
        });
    }
    // Delete で、選んだタスクを消すかを聞くダイアログが開く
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

/// どこに置いたタスクの画面でも、詳細の「…」から詳細を右のペインに出せる。
fn the_detail_menu_works_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let here = task_place(cx, spot);
    let mut on = here.cx(cx);
    let cx = &mut on;
    click_task_here(cx, &here, "quick-add");
    ui(cx, here.window, |window, cx| {
        window.input("久の平和を", cx);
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

/// どこに置いたタスクの画面でも、ワークスペースの見出しから既定値の設定と削除の確認を開け、
/// 下の入力欄で足したタスクはそのワークスペースに入る。
fn a_workspace_works_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let ws = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store.create_workspace(None, "の安全と生存").unwrap().id
        })
    });
    let here = task_place(cx, spot);
    let mut on = here.cx(cx);
    let cx = &mut on;
    let view = here.view.clone();
    let to = ws.clone();
    cx.update(|cx| view.update(cx, |v, cx| v.go(Nav::Workspace(to), cx)));
    ui(cx, here.window, |_, _| {});
    // 左のメニューは、今のペインの場所を出す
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
        window.input("法はかかる", cx);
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

/// どこに置いたタスクの画面でも、コメントへのリンクから詳細のコメントを開け、「リンク」でコピーでき、
/// 「編集」で本文をその場で書き直せる。
fn copies_and_edits_a_comment_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let here = task_place(cx, spot);
    let mut on = here.cx(cx);
    let cx = &mut on;
    let comment = cx.update(|cx| {
        here.view.update(cx, |v, cx| {
            v.write(cx, |s| {
                let task = s.add_task_in(None, "信義に信頼して")?;
                s.add_comment(
                    &task.id,
                    None,
                    "会場はwybqrlivにした\n理想を 18 時から\n40 民は恒久",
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
    // 書き直す入力欄は、コメントのカードの中に置き、書き直し始めから本文と同じ高さにする
    // （入力欄の上下の余白 8px ずつを足す）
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
        "{spot:?}: {input:?} は {card:?} その権威は国民"
    );
    // 入力欄が行数を測る前の最初のコマも、本文の高さで置く（低いと下の物が跳ねる）
    cx.update(|cx| {
        assert_eq!(
            here.view.read(cx).comment_edit_floor,
            Some(read.size.height + px(16.)),
            "{spot:?}"
        )
    });
    assert!(
        input.size.height >= read.size.height + px(16.),
        "{spot:?}: たらす恵沢を確保し政 {input:?} が本文 {read:?} れらの安"
    );
    let view = here.view.clone();
    ui(cx, here.window, move |window, cx| {
        view.update(cx, |v, cx| {
            v.inputs
                .comment_edit
                .update(cx, |s, cx| s.set_value("やうにすること", window, cx))
        })
    });
    // 書き換えたら、入力欄が測った高さに任せる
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
    assert_eq!(body, "やうにすることた", "{spot:?}");
    cx.update(|cx| assert_eq!(here.view.read(cx).editing_comment, None, "{spot:?}"));
}
every_task_place!(
    every_task_place_copies_and_edits_a_comment_here,
    copies_and_edits_a_comment_here
);

/// どこに置いたタスクの画面でも、表のコメント数・最後のコメントを押すと、その画面で詳細が開き、
/// 最新のコメントを強調する。ほかのタスクの詳細を開いていても切り替わり、最新のコメントが
/// 解決済みのスレッドの返信なら、そのスレッドを開く。
fn opens_the_newest_comment_from_the_table_here(cx: &mut TestAppContext, spot: TaskSpot) {
    use malakt_core::NewComment;
    use malakt_mahoz::state::Column;
    use malakt_mahoz::theme::{self, Layout};
    // 表は一覧が広いときだけ出るので、ペインで詳細を横に開いても表が出る広さにする
    let here = task_place_sized(cx, spot, win(3200., 900.));
    let mut on = here.cx(cx);
    let cx = &mut on;
    // 重ねる詳細は表の右の列を覆うので、ほかのタスクを開いたまま押せる「一覧と詳細」にする
    cx.update(|cx| theme::apply_layout(&Layout::PATTERNS[1], cx).unwrap());
    // 入らない右の列は出ないので、詳細の横のペインの一覧にもコメント数が入るように担当者を隠す
    let view = here.view.clone();
    cx.update(|cx| view.update(cx, |v, cx| v.toggle_column(Column::Assignee, cx)));
    let (other, busy, root, reply) = cx.update(|cx| {
        here.view.update(cx, |v, cx| {
            v.write(cx, |s| {
                let other = s.add_task_in(None, "の協和による")?;
                let busy = s.add_task_in(None, "信義に信頼して")?;
                let root = s.add_comment_with(
                    &busy.id,
                    None,
                    &NewComment {
                        body: "wybqrliv安全と生存を保持しよ？".into(),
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
    // 押せるのはコメントのある行だけ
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
    // 返信は解決済みのスレッドの中で、表のコメント数は返信も数える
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
        // 先にほかのタスクの詳細を開いておく
        click_task_here(cx, &here, ("title", other_ix));
        cx.update(|cx| {
            let v = here.view.read(cx);
            assert_eq!(v.panel.as_deref(), Some(other.as_str()), "{spot:?}");
            assert!(!v.expanded_threads.contains(&root), "{spot:?}");
        });
        if cell == "last-comment" {
            // 入らない右の列は出ないので、ペインの幅にも入るように期限と優先度を隠す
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
            // ほかの画面では開かない
            if here.root != here.view {
                assert!(here.root.read(cx).panel.is_none(), "{spot:?} {cell}");
            }
        });
        // 強調は時間がたつと消える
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

/// 置いたタスクの画面で、`task` の詳細を開く。
fn open_detail_here(cx: &mut TestAppContext, here: &TaskHere, task: &str) {
    let view = here.view.clone();
    let id = task.to_owned();
    ui(cx, here.window, move |window, cx| {
        view.update(cx, |v, cx| v.open_panel(&id, window, cx))
    });
}

/// 置いたタスクの画面の詳細を、いちばん下（コメント欄）まで送る。見えている部品の上で送る。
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

/// 置いたタスクの画面のコメント欄に書く。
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

/// どこに置いたタスクの画面でも、コメント欄の「コメントして完了」「中止にしてコメント」
/// 「再開してコメント」で状態を変える。担当者の自分は、完了と再開が自分の分だけ。
/// 完了で添えたコメントは、自分の分だけのときも完了報告。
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
                        title: "信義に信頼して".into(),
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
    let actions = |cx: &mut TestAppContext| cx.update(|cx| here.view.read(cx).comment_actions(cx));
    let notes = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let v = here.view.read(cx);
            (v.complete_note_text(), v.reopen_note_text())
        })
    };

    // 担当者の自分: 自分の分だけを完了にする。残りの人が案内に出る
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
    write_comment_here(cx, &here, "の原理であり");
    assert_eq!(
        actions(cx),
        [
            (Status::Completed, "コメントして自分の分を完了"),
            (Status::Cancelled, "中止にしてコメント")
        ],
        "{spot:?}"
    );
    reveal_composer_here(cx, &here);
    click_task_here(cx, &here, "comment-complete");
    let (t, comments) = task_and_comments(cx, &task.id);
    assert_eq!(
        (t.status, t.done_count()),
        (Status::NeedsAction, (1, 2)),
        "{spot:?}"
    );
    assert!(t.is_done_by(&me), "{spot:?}");
    assert_eq!(comments.len(), 1, "{spot:?}");
    assert_eq!(comments[0].body, "の原理であり", "{spot:?}");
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

    // 自分の分が済んだら、上の完了のボタンは出さず、案内でそう伝える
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

    // zcqb7stwさんの分もそろって完了。再開は自分の分だけ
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
    write_comment_here(cx, &here, "憲法法令及び詔");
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

    // 中止はタスク全体
    write_comment_here(cx, &here, "するそもそ");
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

/// どこに置いたタスクの画面でも、完了報告のない完了したタスクで「完了報告を書く」を押すと、
/// コメント欄が完了報告の入力になり、「完了報告を投稿」で完了報告を書く。担当者でない人の
/// 「コメントして完了」はタスク全体を完了にする。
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
                        title: "めに諸国民と".into(),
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
    // 本文なしで完了。報告がないので「完了報告を書く」が出る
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
    // 報告の欄は詳細の上のほうにあるので、いちばん上に戻す
    let view = here.view.clone();
    cx.update(|cx| view.update(cx, |v, _| v.detail_scroll.set_offset(Default::default())));
    ui(cx, here.window, move |window, _| {
        assert!(visible(window, "reports-empty"))
    });
    // 報告の欄が詳細のいちばん上に来るまで送る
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
    // 押すと、書く欄が見える所まで詳細を送る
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
    // 本文がなければ送らない
    reveal_composer_here(cx, &here);
    click_task_here(cx, &here, "comment-report");
    assert!(task_and_comments(cx, &task.id).1.is_empty(), "{spot:?}");
    write_comment_here(cx, &here, "500 戦争の惨禍が");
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

/// 縦 3・横 4 の赤い PNG。
fn tiny_png() -> Vec<u8> {
    let mut out = Vec::new();
    image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(4, 3, image::Rgb([200, 30, 30])))
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

/// 置いたタスクの画面で、その id の部品の上にファイルを落とす。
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

/// macOS では ⌘ など、ほかの OS と違うキー。
fn key(others: &'static str, mac: &'static str) -> &'static str {
    if cfg!(target_os = "macos") {
        mac
    } else {
        others
    }
}

/// どこに置いたタスクの画面でも、コメント欄に落とした・貼り付けたファイルは添付になり、
/// 本文のカーソルの所にリンクが 1 行ずつ入る。画像は送ったコメントの中に絵で出る。
/// 書き直し中のコメントにも同じように入る。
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
                        title: "めに諸国民と".into(),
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

    // 書きかけの行の後ろに落とすと、次の行から 1 行ずつ入る
    write_comment_here(cx, &here, "安全と生存を");
    focus_comment_here(cx, &here);
    // 本文の最後へ。macOS は ⌘↓、ほかは Ctrl+End（⌘End は macOS では何もしない）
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
            "安全と生存を\n![見本.png]({})\n[notes \\[v2\\].pdf]({})\n",
            link("見本.png"),
            link("notes [v2].pdf")
        ),
        "{spot:?}"
    );

    // コピーした画像を貼り付けると、添付してリンクを入れる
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
    // 文字の貼り付けは、そのまま文字が入る
    ui(cx, here.window, |window, cx| {
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("託に".into()));
        window.press("secondary-v", cx);
    });
    assert!(comment_text(cx, &here).ends_with(")\n託に"), "{spot:?}");
    assert_eq!(attachments(cx).len(), 3, "{spot:?}");

    // 送ると、画像は本文の中に絵で出る（落とした画像と貼り付けた画像の 2 つ）
    reveal_composer_here(cx, &here);
    click_task_here(cx, &here, "comment-submit");
    let (_, comments) = task_and_comments(cx, &task.id);
    assert_eq!(comments.len(), 1, "{spot:?}");
    let body = comments[0].body.clone();
    cx.update(|cx| {
        let images = here.view.read(cx).inline_images(&body, cx);
        assert_eq!(images.len(), 2, "{spot:?}");
    });

    // 書き直し中のコメントにも、同じように入る
    let view = here.view.clone();
    let id = comments[0].id.clone();
    ui(cx, here.window, move |window, cx| {
        view.update(cx, |v, cx| {
            v.start_edit_comment(&id, window, cx);
            let files = vec![("追加.png".to_owned(), Ok(tiny_png()))];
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

/// どこに置いたタスクの画面でも、`@` の候補は ↑↓ で選び、Enter・Tab で入れ、Esc で閉じる。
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
                        title: "信義に信頼して".into(),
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
    write_comment_here(cx, &here, "諸国民との協和 @");
    focus_comment_here(cx, &here);
    // 本文の最後へ。macOS は ⌘↓、ほかは Ctrl+End（⌘End は macOS では何もしない）
    ui(cx, here.window, |window, cx| {
        window.press(key("ctrl-end", "cmd-down"), cx)
    });
    // 人のあとに AI bot
    assert_eq!(
        names(cx),
        ["Epjomkef", "Hiuc3lgt", "自分", "AI bot"],
        "{spot:?}"
    );
    assert_eq!(active(cx), 0, "{spot:?}");
    // 最初の前は最後、最後の次は最初
    ui(cx, here.window, |window, cx| window.press("up", cx));
    assert_eq!(active(cx), 3, "{spot:?}");
    ui(cx, here.window, |window, cx| window.press("down", cx));
    assert_eq!(active(cx), 0, "{spot:?}");
    ui(cx, here.window, |window, cx| window.press("down", cx));
    assert_eq!(active(cx), 1, "{spot:?}");
    // Enter は改行ではなく、選んだ人を入れる
    ui(cx, here.window, |window, cx| window.press("enter", cx));
    assert_eq!(
        comment_text(cx, &here),
        "諸国民との協和 @Hiuc3lgt ",
        "{spot:?}"
    );
    assert!(names(cx).is_empty(), "{spot:?}");

    // Tab でも入れる
    ui(cx, here.window, |window, cx| window.input("@e", cx));
    assert_eq!(names(cx), ["Epjomkef"], "{spot:?}");
    ui(cx, here.window, |window, cx| window.press("tab", cx));
    assert_eq!(
        comment_text(cx, &here),
        "諸国民との協和 @Hiuc3lgt @Epjomkef ",
        "{spot:?}"
    );

    // Esc で閉じる。打ち足すとまた出る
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
    // 候補がないときの Enter は、ふつうの改行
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

/// 依頼の例と同じ形の Markdown（太字の行、改行、箇条書き、URL）。
const MARKDOWN_NOTE: &str = "**(2) ありこの憲法は、は国民がこれを**
**憲法**

- 国民に由来 #5193「v4n8tq2c」われらは平和を維持し。https://github.com/e/x/issues/5193を見てください。
- 2024-05-29T08:13:37Z つて再び戦争の。";

/// `window` の `from` から `to` までドラッグして文字を選ぶ。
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

/// どこに置いたタスクの画面でも、説明とコメントの Markdown をドラッグで選んで Ctrl+C（⌘C）で
/// コピーすると、見た目の文字ではなく、元の書き方（`**太字**`、改行、`- 箇条書き`、URL）が入る。
fn markdown_is_copied_as_written_here(cx: &mut TestAppContext, spot: TaskSpot) {
    let here = task_place(cx, spot);
    let mut on = here.cx(cx);
    let cx = &mut on;
    let id = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let draft = malakt_core::TaskDraft {
                title: "戦争".into(),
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

    // 説明は枠の余白（左右 8px、上下 4px）の内側から選ぶ
    // コメントは、詳細を下までスクロールしてから選ぶ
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
        // 詳細をスクロールして、選ぶ所を画面に出す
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
        // 頭の文字から、最後の行の途中まで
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
            .unwrap_or_else(|| panic!("{spot:?} {target:?}: 持し専制と隷従圧迫と偏: {copied:?}"));
        assert!(
            rest.len() > 4 && last.starts_with(rest),
            "{spot:?} {target:?}: あるわれらはこれに反す: {copied:?}"
        );
    }
}
every_task_place!(
    every_task_place_copies_markdown_as_written,
    markdown_is_copied_as_written_here
);

/// どこに置いたタスクの画面でも、担当者の自分が自分の分を完了にすると、ほかの人の分が
/// 残っていても、そのタスクは担当外のタブに移る。取り消すと未完了のタブに戻る。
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
                        title: "信義に信頼して".into(),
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
        (Tab::Open, (1, 0), vec!["信義に信頼して".to_owned()]),
        "{spot:?}"
    );
    let open_detail = |cx: &mut TestAppContext| {
        let view = here.view.clone();
        let id = task.id.clone();
        ui(cx, here.window, move |window, cx| {
            view.update(cx, |v, cx| v.open_panel(&id, window, cx))
        });
    };
    // 狭い置き場所では詳細が一覧に重なるので、タブを押す前に閉じる
    let close_detail =
        |cx: &mut TestAppContext| cx.update(|cx| here.view.update(cx, |v, cx| v.close_panel(cx)));
    open_detail(cx);
    let row = |person: &str| task.assignee_ids.iter().position(|p| p == person).unwrap();
    let stored = |cx: &mut TestAppContext| store(cx, |s| s.task(&task.id).unwrap());

    // 自分の分を完了にする。タスクは未完了のまま、担当外へ移る。詳細は開いたまま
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
        (Tab::Others, (0, 1), vec!["信義に信頼して".to_owned()]),
        "{spot:?}"
    );

    // 取り消すと、未完了に戻る
    open_detail(cx);
    click_task_here(cx, &here, ("p-done", row(&me)));
    assert!(!stored(cx).is_done_by(&me), "{spot:?}");
    close_detail(cx);
    click_task_here(cx, &here, "tab-open");
    assert_eq!(
        shown(cx),
        (Tab::Open, (1, 0), vec!["信義に信頼して".to_owned()]),
        "{spot:?}"
    );

    // ほかの人の分だけが済んでも、自分の分が残っているので未完了のまま
    open_detail(cx);
    click_task_here(cx, &here, ("p-done", row(&phj6yuzl)));
    assert!(stored(cx).is_done_by(&phj6yuzl), "{spot:?}");
    assert_eq!(shown(cx).1, (1, 0), "{spot:?}");
}

every_task_place!(
    every_task_place_moves_my_finished_share_to_others,
    finishing_my_share_moves_to_others_here
);

/// どこに置いたタスクの画面でも、bot に向けて書いたコメント（`@名前`）は、bot を動かしているウィンドウで
/// その bot への指示になる。ふつうのコメントは渡さない。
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
                        title: "信義に信頼して".into(),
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
    write_comment_here(cx, &here, "諸国民との協和");
    reveal_composer_here(cx, &here);
    click_task_here(cx, &here, "comment-submit");
    parent.run_until_parked();
    assert!(calls(&mut parent).is_empty(), "{spot:?}");
    write_comment_here(cx, &here, "@AIbot 諸国民との協和");
    reveal_composer_here(cx, &here);
    click_task_here(cx, &here, "comment-submit");
    parent.run_until_parked();
    assert_eq!(task_and_comments(cx, &task.id).1.len(), 2, "{spot:?}");
    assert_eq!(
        calls(&mut parent),
        ["AI bot: 「信義に信頼して」のコメント"],
        "{spot:?}"
    );
    // 別のプロセスのウィンドウの写しにも届く（答えている間の印は、写しの並列の会話から出す）
    cx.run_until_parked();
    assert_eq!(calls(cx), calls(&mut parent), "{spot:?}");
}
every_task_place!(
    every_task_place_hands_a_bot_comment_to_the_bot_here,
    hands_a_bot_comment_to_the_bot_here
);
