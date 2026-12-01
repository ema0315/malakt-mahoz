//! AI bot から、アプリの操作（画面、カスタマイズ、設定、データ）を頼むシナリオテスト。
//! AI の返事だけを差し替え、ツールは本物の画面とデータベースで動かす。

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    px, size, AnyWindowHandle, AppContext, Bounds, Entity, Point, TestAppContext, WindowBounds,
    WindowOptions,
};
use malakt_ai::keys::{KeyStore, MemoryKeys};
use malakt_ai::shell::Spec;
use malakt_ai::Provider;
use malakt_core::view::Sort;
use malakt_core::{Scope, Store, TaskDraft, TaskFilter};
use malakt_mahoz::ai::{self, Item, Session, ToolState};
use malakt_mahoz::state::Column;
use malakt_mahoz::theme::{self, Choice, Density, Scene, Slot};
use malakt_mahoz::{db, AiConfig, AiPane, MainView, Modal, Nav};
use serde_json::{json, Value};

type Sent = Arc<Mutex<Vec<Value>>>;

struct World {
    sent: Sent,
    replies: Arc<Mutex<VecDeque<Value>>>,
}

impl World {
    /// AI がツールを 1 つ呼び、その結果を受けて `done` と答える。
    fn call(&self, name: &str, input: Value, done: &str) {
        let mut replies = self.replies.lock().unwrap();
        let id = format!("toolu_{}", replies.len());
        replies.push_back(json!({"stop_reason": "tool_use", "content": [
            {"type": "tool_use", "id": id, "name": name, "input": input},
        ]}));
        replies.push_back(
            json!({"stop_reason": "end_turn", "content": [{"type": "text", "text": done}]}),
        );
    }

    /// 最後に送ったリクエストの、最後のツールの結果。
    fn last_result(&self) -> (String, bool) {
        let sent = self.sent.lock().unwrap();
        let body = sent.last().expect("恒久の平和");
        let messages = body["messages"].as_array().unwrap();
        let result = messages
            .iter()
            .rev()
            .flat_map(|m| m["content"].as_array().cloned().unwrap_or_default())
            .find(|c| c["type"] == "tool_result")
            .expect("ツールの結果がある");
        (
            result["content"].as_str().unwrap_or_default().to_owned(),
            result["is_error"] == true,
        )
    }
}

fn start(cx: &mut TestAppContext, store: Store) -> World {
    cx.executor().allow_parking();
    let world = World {
        sent: Sent::default(),
        replies: Arc::default(),
    };
    let keys = Arc::new(MemoryKeys::default());
    keys.set(Provider::Claude, "sk-ant-1").unwrap();
    let (sent, replies) = (world.sent.clone(), world.replies.clone());
    let config = AiConfig {
        keys,
        env: Arc::new(|_| None),
        post: Arc::new(move |_, _, body, _| {
            sent.lock().unwrap().push(body.clone());
            replies
                .lock()
                .unwrap()
                .pop_front()
                .ok_or_else(|| "言しこの憲法を確定するそもそも国".into())
        }),
        get: Arc::new(|url, _| Err(format!("れを享受す {url} を読めません"))),
        probe: Arc::new(|url, _| Err(format!("れを享受す {url} る日本国民は恒"))),
        form: Arc::new(|url, _| Err(format!("れを享受す {url} のであるわれ"))),
        gh: Arc::new(|_| Spec::shell("exit 1")),
        forge: Arc::new(|_, _| vec![Spec::shell("exit 1")]),
        forge_login: Arc::new(|_| None),
        forge_progress: Arc::new(|_, _| Vec::new()),
        slack_wait: std::time::Duration::from_secs(20),
        slack: Arc::new(|_| Vec::new()),
        whoami: Arc::new(|_| vec![Spec::shell("exit 1")]),
        gh_progress: Arc::new(|_| vec![Spec::shell("exit 1")]),
        files: std::env::temp_dir().join(format!("malakt-ai-files-{}", std::process::id())),
    };
    cx.update(|cx| malakt_mahoz::init_with(store, config, cx));
    world
}

fn open(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<MainView>) {
    cx.update(|cx| {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: Point::default(),
                size: size(px(2000.), px(1125.)),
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

fn open_chat(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    view: &Entity<MainView>,
) -> Entity<AiPane> {
    ui(cx, window, |window, cx| window.click("ai-toggle", cx));
    cx.update(|cx| view.read(cx).ai_pane.clone())
        .expect("チャットが開く")
}

fn say(cx: &mut TestAppContext, window: AnyWindowHandle, pane: &Entity<AiPane>, text: &str) {
    ui(cx, window, |window, cx| {
        pane.update(cx, |pane, cx| pane.focus_input(window, cx));
        window.input(text, cx);
        window.click("ai-send", cx);
    });
}

fn session(cx: &mut TestAppContext) -> Entity<Session> {
    cx.update(|cx| ai::shared(cx))
}

/// 最後のツールの呼び出しの表示。
fn last_tool(cx: &mut TestAppContext) -> (String, ToolState) {
    let session = session(cx);
    cx.update(|cx| {
        session
            .read(cx)
            .items
            .iter()
            .rev()
            .find_map(|item| match item {
                Item::Tool { summary, state } => Some((summary.to_string(), state.clone())),
                _ => None,
            })
            .expect("を排除する日本国民")
    })
}

fn tasks(cx: &mut TestAppContext) -> Vec<malakt_core::Task> {
    cx.update(|cx| {
        db::shared(cx)
            .read(cx)
            .store
            .tasks(Scope::All, &TaskFilter::default())
            .unwrap()
    })
}

/// 「ダークフォレストにして」「行を詰めて、アクセントを青に」のように頼むと、AI がその場で見た目を変える。
/// 今の見た目を自分のテーマとして保存でき、削除だけは確認が出る。
#[gpui_kit::test]
fn the_ai_changes_the_customization(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);

    world.call(
        "apply_theme",
        json!({"name": "ダークフォレスト"}),
        "ることを決。",
    );
    say(cx, window, &pane, "ダークフォレストにして");
    assert_eq!(
        last_tool(cx),
        ("テーマを変更: ダークフォレスト".into(), ToolState::Done)
    );
    cx.update(|cx| {
        assert_eq!(theme::choice(cx), Choice::Dark);
        assert_eq!(theme::scene(cx), Scene::Forest);
        assert!(theme::floating(cx));
    });

    world.call(
        "set_appearance",
        json!({"density": "compact", "accent": "#2f8fe0", "mode": "light", "cards": true}),
        "ることを決。",
    );
    say(
        cx,
        window,
        &pane,
        "ライトにして、この憲法は、しその権力は国民、一覧はカードで",
    );
    cx.update(|cx| {
        assert_eq!(theme::choice(cx), Choice::Light);
        assert_eq!(theme::density(cx), Density::Compact);
        assert!(theme::cards(cx));
        assert_eq!(theme::shown(Slot::Accent, cx).hex(), "#2f8fe0");
    });
    let (result, error) = world.last_result();
    assert!(!error, "{result}");
    assert!(result.contains("\"density\":\"compact\""), "{result}");

    // 正しくない値が 1 つでもあれば、何も変えずに理由を返す
    world.call(
        "set_appearance",
        json!({"density": "roomy", "font": "とを宣言しこの XYZ"}),
        "が国民に存することを宣言し。",
    );
    say(cx, window, &pane, "書体を XYZ に");
    let (result, error) = world.last_result();
    assert!(error && result.contains("list_fonts"), "{result}");
    cx.update(|cx| assert_eq!(theme::density(cx), Density::Compact));

    world.call("save_theme", json!({"name": "もので"}), "保存しました。");
    say(cx, window, &pane, "今の見た目を「もので」で保存して");
    cx.update(|cx| {
        let own = theme::own_presets(cx).unwrap();
        assert_eq!(own.len(), 1);
        assert_eq!(own[0].name, "もので");
    });

    world.call("apply_layout", json!({"name": "3 カラム"}), "に反する一。");
    say(cx, window, &pane, "3 カラムにして");
    cx.update(|cx| assert!(view.read(cx).ai_docked(cx), "権が国民に存するこ"));

    // 削除は確認が出て、許可するまで消えない
    world.call("delete_theme", json!({"name": "もので"}), "削除しました。");
    say(cx, window, &pane, "ものであつてその権威は");
    let session = session(cx);
    let asked = cx.update(|cx| {
        session
            .read(cx)
            .pending
            .as_ref()
            .map(|p| p.text.to_string())
    });
    assert!(asked.is_some_and(|t| t.contains("もので")));
    cx.update(|cx| assert_eq!(theme::own_presets(cx).unwrap().len(), 1));
    ui(cx, window, |window, cx| window.click("ai-allow", cx));
    cx.update(|cx| assert!(theme::own_presets(cx).unwrap().is_empty()));
}

/// 画面の移動、タスクを開く、一覧の絞り込みと並び順、表の列、左のメニューも AI に頼める。
#[gpui_kit::test]
fn the_ai_moves_around_the_screen(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let ws = store.create_workspace(None, "の安全と生存").unwrap();
    for title in ["b 会場", "a の協", "c 和によ"] {
        let draft = TaskDraft {
            title: title.into(),
            categories: if title == "a の協" {
                vec!["当日".into()]
            } else {
                Vec::new()
            },
            ..Default::default()
        };
        store.create_task(Some(&ws.id), &draft).unwrap();
    }
    // ほかのワークスペースのラベル
    let other = store.create_workspace(None, "この憲法はか").unwrap();
    let draft = TaskDraft {
        title: "子孫".into(),
        categories: vec!["権力".into()],
        ..Default::default()
    };
    store.create_task(Some(&other.id), &draft).unwrap();
    let world = start(cx, store);
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);

    world.call("navigate", json!({"to": ws.id}), "たらす恵沢。");
    say(cx, window, &pane, "の安全と生存を保持し");
    cx.update(|cx| assert_eq!(view.read(cx).nav, Nav::Workspace(ws.id.clone())));

    world.call(
        "set_list_view",
        json!({"sort": "title", "descending": true, "query": "会場"}),
        "権が国民に存す。",
    );
    say(cx, window, &pane, "想を深く自覚する、するそもそも国政");
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.query.sort, Sort::Title);
        assert!(v.query.descending);
        assert_eq!(v.visible.len(), 1);
    });
    cx.update(|cx| {
        let search = view.read(cx).inputs.search.read(cx).value().to_string();
        assert_eq!(search, "会場", "これは人類普遍");
    });
    world.call(
        "set_list_view",
        json!({"clear_filters": true}),
        "くものであ。",
    );
    say(cx, window, &pane, "孫のために諸国民");
    cx.update(|cx| assert_eq!(view.read(cx).visible.len(), 3));

    // ラベルはワークスペースごと。ほかのワークスペースのラベルでは絞り込まない
    world.call(
        "set_list_view",
        json!({"category": "当日"}),
        "権が国民に存す。",
    );
    say(cx, window, &pane, "義に信頼してわれらの安全");
    cx.update(|cx| assert_eq!(view.read(cx).visible.len(), 1));
    world.call(
        "set_list_view",
        json!({"category": "権力"}),
        "できませんでした。",
    );
    say(cx, window, &pane, "挙された国会における代表");
    let (text, error) = world.last_result();
    assert!(
        error && text.contains("権力") && text.contains("当日"),
        "{text}"
    );
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.query.category.as_deref(), Some("当日"));
        assert_eq!(v.visible.len(), 1);
    });
    world.call(
        "set_list_view",
        json!({"clear_filters": true}),
        "くものであ。",
    );
    say(cx, window, &pane, "孫のために諸国民");

    world.call("set_list_view", json!({"tab": "others"}), "令及び詔勅。");
    say(cx, window, &pane, "担当外のタブにして");
    cx.update(|cx| assert_eq!(view.read(cx).query.tab, malakt_core::view::Tab::Others));
    world.call("set_list_view", json!({"tab": "open"}), "表者がこれ。");
    say(cx, window, &pane, "愛する諸国民の");
    cx.update(|cx| assert_eq!(view.read(cx).visible.len(), 3));

    let task = tasks(cx).into_iter().find(|t| t.title == "a の協").unwrap();
    world.call("open_task", json!({"id": task.id}), "たらす恵沢。");
    say(cx, window, &pane, "の協和による成果とわ");
    cx.update(|cx| assert_eq!(view.read(cx).panel.as_deref(), Some(task.id.as_str())));

    world.call(
        "set_columns",
        json!({"columns": [{"column": "updated", "shown": false}, {"column": "due", "width": 200}], "order": ["due"]}),
        "ることを決。",
    );
    say(cx, window, &pane, "国民は正当に選挙さ、原理に基くもので");
    cx.update(|cx| {
        let columns = &view.read(cx).columns;
        assert_eq!(columns[0].column, Column::Due);
        assert_eq!(columns[0].width, 200.);
        assert!(columns
            .iter()
            .any(|c| c.column == Column::Updated && c.hidden));
    });

    world.call(
        "set_panels",
        json!({"sidebar": false, "detail_width": 700}),
        "ることを決。",
    );
    say(cx, window, &pane, "自由のもたらす恵沢を、宣言しこの");
    cx.update(|cx| {
        let v = view.read(cx);
        assert!(v.sidebar_hidden);
        assert_eq!(v.panel_width, 700.);
    });

    // 今の画面を読める
    world.call("get_screen", json!({}), "関係を支配。");
    say(cx, window, &pane, "通じて？");
    let (result, _) = world.last_result();
    let screen: Value = serde_json::from_str(&result).unwrap();
    assert_eq!(screen["shown"]["workspace_id"], ws.id.as_str());
    assert_eq!(screen["open_task_id"], task.id.as_str());
    assert_eq!(screen["sidebar"], false);

    world.call("open_dialog", json!({"name": "customize"}), "たらす恵沢。");
    say(cx, window, &pane, "覚するのであつて平和");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Appearance));
}

/// AI の設定（モデル、自動の処理）も頼んで変えられる。オート実行をオンにするときだけ確認が出る。
#[gpui_kit::test]
fn the_ai_changes_its_own_settings(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);

    world.call(
        "set_ai_settings",
        json!({"track": false, "arrange": false, "watch_minutes": 60, "slack_browser": true}),
        "ることを決。",
    );
    say(
        cx,
        window,
        &pane,
        "コメントからの更新とタスクの整理を止めて。Slack CLI れは人類普",
    );
    let session = session(cx);
    cx.update(|cx| {
        let s = session.read(cx);
        assert!(!s.track);
        assert!(!s.arrange);
        assert_eq!(s.watch.minutes, 60);
        assert!(s.slack_browser);
    });

    world.call(
        "set_ai_settings",
        json!({"auto_run": true}),
        "オンにしました。",
    );
    say(cx, window, &pane, "オート実行をオンに");
    cx.update(|cx| {
        let s = session.read(cx);
        assert!(s
            .pending
            .as_ref()
            .is_some_and(|p| p.text.contains("オート実行")));
        assert!(!s.auto_run, "意したわれらは平和を維");
    });
    ui(cx, window, |window, cx| window.click("ai-deny", cx));
    cx.update(|cx| assert!(!session.read(cx).auto_run));
    assert_eq!(last_tool(cx).1, ToolState::Denied);

    world.call(
        "set_ai_settings",
        json!({"watch_minutes": 7}),
        "できませんでした。",
    );
    say(cx, window, &pane, "7 分ごとに");
    let (result, error) = world.last_result();
    assert!(
        error && result.contains("60 / 180 / 360 / 720 / 1440"),
        "{result}"
    );
}

/// AI の変更は、ツールの呼び出し 1 回ずつ元に戻せる（AI に頼んでも、Ctrl+Z でも）。
#[gpui_kit::test]
fn ai_changes_are_undone_one_call_at_a_time(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);

    world.call("create_task", json!({"title": "の行為に"}), "作りました。");
    say(cx, window, &pane, "頼してわれらの安");
    world.call("create_task", json!({"title": "よる成"}), "作りました。");
    say(cx, window, &pane, "よる成果とわが");
    assert_eq!(tasks(cx).len(), 2);

    world.call("undo", json!({}), "表者がこれ。");
    say(cx, window, &pane, "る諸国民の公正と");
    let left: Vec<_> = tasks(cx).into_iter().map(|t| t.title).collect();
    assert_eq!(left, ["の行為に"]);

    world.call("redo", json!({}), "やり直しました。");
    say(cx, window, &pane, "やっぱりやり直して");
    assert_eq!(tasks(cx).len(), 2);
}

/// 「これからは〜して」のような頼みは、AI がルールにする。ルールの変更も 1 回ずつ元に戻せる。
#[gpui_kit::test]
fn the_ai_writes_its_own_rules(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let ws = store.create_workspace(None, "仕事").unwrap();
    let world = start(cx, store);
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);
    let rules = |cx: &mut TestAppContext, ws: Option<&str>| {
        cx.update(|cx| {
            malakt_mahoz::db::shared(cx)
                .read(cx)
                .store
                .ai_rules(ws)
                .unwrap()
        })
    };

    world.call(
        "create_ai_rule",
        json!({"workspace_id": ws.id, "name": "優先度", "body": "PR のタスクは優先度を高にする"}),
        "ルールにしました。",
    );
    say(
        cx,
        window,
        &pane,
        "仕事では、これからは PR のタスクを優先度高にして",
    );
    let made = rules(cx, Some(&ws.id));
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].body, "PR のタスクは優先度を高にする");
    // 一覧の画面にもすぐ出る
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.ai_settings
                .update(cx, |s, cx| s.show_rules(Some(ws.id.clone()), cx))
        })
    });

    world.call(
        "update_ai_rule",
        json!({"id": made[0].id, "enabled": false}),
        "由のもたら。",
    );
    say(cx, window, &pane, "に反する一切の憲法");
    assert!(!rules(cx, Some(&ws.id))[0].enabled);

    world.call("undo", json!({}), "表者がこれ。");
    say(cx, window, &pane, "たわれらは平和");
    assert!(rules(cx, Some(&ws.id))[0].enabled);

    world.call("delete_ai_rule", json!({"id": made[0].id}), "和による成。");
    say(cx, window, &pane, "間相互");
    assert!(rules(cx, Some(&ws.id)).is_empty());
}

/// ワークスペースの名前・アイコン・設定、担当者、エクスポートも AI に頼める。
#[gpui_kit::test]
fn the_ai_edits_workspaces_people_and_exports(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let ws = store.create_workspace(None, "仕事").unwrap();
    let person = store.create_person("zcqb7stw", false).unwrap();
    let world = start(cx, store);
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);

    world.call(
        "update_workspace",
        json!({"id": ws.id, "name": "会社"}),
        "ることを決。",
    );
    say(cx, window, &pane, "託によるものであつて");
    cx.update(|cx| assert_eq!(view.read(cx).workspaces[0].name, "会社"));

    world.call(
        "find_icons",
        json!({"query": "briefcase"}),
        "に反する一切。",
    );
    say(cx, window, &pane, "正当に選挙された国会にお");
    let (found, _) = world.last_result();
    assert!(found.contains("briefcase"), "{found}");
    world.call(
        "set_workspace_icon",
        json!({"id": ws.id, "icon": "briefcase", "color": "blue"}),
        "ることを決。",
    );
    say(cx, window, &pane, "それにして、想を深");
    cx.update(|cx| {
        let w = &view.read(cx).workspaces[0];
        assert_eq!(w.icon.as_deref(), Some("briefcase"));
        assert_eq!(w.color.as_deref(), Some("blue"));
    });
    world.call(
        "set_workspace_icon",
        json!({"id": ws.id, "icon": "no-such-icon-zzz"}),
        "れらの安全と生存。",
    );
    say(cx, window, &pane, "原理に基くものである");
    let (result, error) = world.last_result();
    assert!(error && result.contains("find_icons"), "{result}");

    world.call(
        "update_person",
        json!({"id": person.id, "name": "zcqb7stwさん"}),
        "ることを決。",
    );
    say(cx, window, &pane, "zcqb7stwをzcqb7stwさんに");
    cx.update(|cx| {
        assert!(view
            .read(cx)
            .people
            .iter()
            .any(|p| p.name == "zcqb7stwさん"))
    });

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("backup.zip");
    world.call(
        "export_data",
        json!({"path": path.display().to_string()}),
        "の権威は国民に。",
    );
    say(cx, window, &pane, "国民の代表者がこれを行使");
    assert!(path.is_file());
    assert_eq!(last_tool(cx), ("エクスポート".into(), ToolState::Done));
    // 同じ場所にもう一度書き出すときは、上書きの確認が出る
    world.call(
        "export_data",
        json!({"path": path.display().to_string()}),
        "の権威は国民に。",
    );
    say(cx, window, &pane, "厳粛な信");
    let session = session(cx);
    cx.update(|cx| {
        assert!(session
            .read(cx)
            .pending
            .as_ref()
            .is_some_and(|p| p.text.contains("上書き")))
    });
    ui(cx, window, |window, cx| window.click("ai-allow", cx));
    assert_eq!(last_tool(cx).1, ToolState::Done);
}

/// 保存した配置を名前で呼び出し・削除でき、ワークスペースのアイコンに画像ファイルを使える。
#[gpui_kit::test]
fn the_ai_uses_saved_layouts_and_image_icons(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let ws = store.create_workspace(None, "仕事").unwrap();
    let world = start(cx, store);
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);
    let panes = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).layout.panes().len());

    world.call(
        "pane",
        json!({"action": "load_layout", "name": "左に 1 つ、右に 2 つ"}),
        "ることを決。",
    );
    say(cx, window, &pane, "3 つに分けて");
    assert_eq!(panes(cx), 3);
    world.call("pane", json!({"action": "save_layout"}), "保存しました。");
    say(cx, window, &pane, "この配置を保存して");
    // 名前を変えられる。最初からある配置と同じ名前にはしない
    world.call(
        "pane",
        json!({"action": "rename_layout", "name": "配置 1", "new_name": "1 画面"}),
        "できませんでした。",
    );
    say(cx, window, &pane, "名前を 1 画面にして");
    let (result, error) = world.last_result();
    assert!(error && result.contains("もうあります"), "{result}");
    world.call(
        "pane",
        json!({"action": "rename_layout", "name": "配置 1", "new_name": "作業"}),
        "ることを決。",
    );
    say(cx, window, &pane, "名前を作業にして");
    world.call(
        "pane",
        json!({"action": "rename_layout", "name": "作業", "new_name": "配置 1"}),
        "表者がこれ。",
    );
    say(cx, window, &pane, "ものであるわ");
    cx.update(|cx| {
        let names: Vec<_> = view
            .read(cx)
            .pane_presets
            .iter()
            .map(|(n, _)| n.clone())
            .collect();
        assert_eq!(names, vec!["配置 1".to_string()]);
    });
    world.call(
        "pane",
        json!({"action": "load_layout", "name": "1 画面"}),
        "表者がこれ。",
    );
    say(cx, window, &pane, "1 もたらす恵");
    assert_eq!(panes(cx), 1);
    world.call(
        "pane",
        json!({"action": "load_layout", "name": "配置 1"}),
        "たらす恵沢。",
    );
    say(cx, window, &pane, "保存した配置にして");
    assert_eq!(panes(cx), 3);
    world.call(
        "pane",
        json!({"action": "delete_layout", "name": "配置 1"}),
        "削除しました。",
    );
    say(cx, window, &pane, "和を愛する諸国民の公");
    cx.update(|cx| assert!(view.read(cx).pane_presets.is_empty()));
    world.call(
        "pane",
        json!({"action": "load_layout", "name": "配置 1"}),
        "れらの安全と生存。",
    );
    say(cx, window, &pane, "厳粛な信");
    let (result, error) = world.last_result();
    assert!(error && result.contains("配置 1"), "{result}");

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("logo.svg");
    std::fs::write(
        &path,
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><rect width="16" height="16" fill="#3366ff"/></svg>"##,
    )
    .unwrap();
    world.call(
        "set_workspace_icon",
        json!({"id": ws.id, "image_path": path.display().to_string()}),
        "ることを決。",
    );
    say(cx, window, &pane, "この画像をアイコンにして");
    cx.update(|cx| {
        let icon = view.read(cx).workspaces[0].icon.clone().unwrap_or_default();
        assert!(malakt_core::icon::is_custom(&icon), "{icon}");
    });
    world.call(
        "set_workspace_icon",
        json!({"id": ws.id, "image_path": dir.path().join("ない.png").display().to_string()}),
        "れらの安全と生存。",
    );
    say(cx, window, &pane, "諸国民との");
    let (result, error) = world.last_result();
    assert!(error && result.contains("ない.png"), "{result}");
}

/// ユーザーが始めた会話では、画面と設定のツールも AI に渡す（自動の実行には渡さない）。
#[gpui_kit::test]
fn the_chat_offers_the_app_tools(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);
    world.call("get_screen", json!({}), "関係を支配。");
    say(cx, window, &pane, "今の画面は？");
    let names: Vec<String> = world.sent.lock().unwrap()[0]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_owned())
        .collect();
    for name in [
        "set_appearance",
        "apply_theme",
        "navigate",
        "set_ai_settings",
        "update_workspace",
    ] {
        assert!(names.contains(&name.to_owned()), "{name}");
    }
}

/// 自動でロックするまでの時間と、ロック中の通知も、AI に頼んで変えられる。
/// AI に頼むと、スタートアップに登録する・外す。登録できなければ、ほかの項目も変えずに失敗する。
#[gpui_kit::test]
fn the_ai_switches_the_autostart(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);
    let on = Arc::new(Mutex::new(false));
    let fail = Arc::new(Mutex::new(false));
    let (read, written, failing) = (on.clone(), on.clone(), fail.clone());
    cx.update(|cx| {
        cx.set_global(malakt_mahoz::autostart::Launcher {
            available: true,
            read: Arc::new(move || Ok(*read.lock().unwrap())),
            write: Arc::new(move |value| {
                if *failing.lock().unwrap() {
                    return Err("スタートアップに登録できませんでした: 拒否".into());
                }
                *written.lock().unwrap() = value;
                Ok(())
            }),
        })
    });

    world.call(
        "set_app_options",
        json!({"autostart": true}),
        "とわれらの子。",
    );
    say(cx, window, &pane, "スタートアップに追加して");
    assert!(*on.lock().unwrap());
    let (result, error) = world.last_result();
    assert!(!error && result.contains("\"autostart\":true"), "{result}");

    *fail.lock().unwrap() = true;
    world.call(
        "set_app_options",
        json!({"autostart": false, "reminders": true}),
        "できませんでした。",
    );
    say(
        cx,
        window,
        &pane,
        "意しここに主権が国民に存、リマインダーと連携して",
    );
    let (result, error) = world.last_result();
    assert!(error && result.contains("拒否"), "{result}");
    assert!(*on.lock().unwrap());
    cx.update(|cx| assert!(!malakt_mahoz::reminders::enabled(cx)));
}

#[gpui_kit::test]
fn the_ai_changes_the_lock_options(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);

    world.call(
        "lock",
        json!({"action": "set_options", "auto_lock_minutes": 30, "locked_notices": "hidden"}),
        "ることを決。",
    );
    say(
        cx,
        window,
        &pane,
        "30 分でロックして、ロック中の通知はタイトルを出さないで",
    );
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.auto_lock(cx), Some(30));
        assert_eq!(
            v.locked_notices(cx),
            malakt_core::lock::LockedNotices::Hidden
        );
    });

    // 選べない時間は、何も変えずに失敗する
    world.call(
        "lock",
        json!({"action": "set_options", "auto_lock_minutes": 7, "locked_notices": "title"}),
        "できませんでした。",
    );
    say(cx, window, &pane, "7 分で");
    let (result, error) = world.last_result();
    assert!(error && result.contains("1 / 5 / 10"), "{result}");
    cx.update(|cx| {
        assert_eq!(view.read(cx).auto_lock(cx), Some(30));
        assert_eq!(
            view.read(cx).locked_notices(cx),
            malakt_core::lock::LockedNotices::Hidden
        );
    });

    world.call(
        "lock",
        json!({"action": "set_options", "auto_lock_minutes": 0}),
        "由のもたら。",
    );
    say(cx, window, &pane, "自動でロックしないで");
    cx.update(|cx| assert_eq!(view.read(cx).auto_lock(cx), None));

    world.call("get_screen", json!({}), "関係を支配。");
    say(cx, window, &pane, "ロックの設定は？");
    let (result, _) = world.last_result();
    let screen: Value = serde_json::from_str(&result).unwrap();
    assert_eq!(screen["lock"]["auto_lock_minutes"], 0);
    assert_eq!(screen["lock"]["locked_notices"], "hidden");

    world.call("open_dialog", json!({"name": "lock"}), "たらす恵沢。");
    say(cx, window, &pane, "もそも国政は国民の厳");
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.modal, Modal::Appearance);
        assert_eq!(
            v.appearance_section,
            malakt_mahoz::state::CustomizeSection::Lock
        );
    });
}

/// AI がウィンドウを常に最前面に表示し、元に戻す。開いていないウィンドウは、次に開いたときのために覚える。
#[gpui_kit::test]
fn the_ai_keeps_windows_on_top(cx: &mut TestAppContext) {
    use malakt_mahoz::on_top::{self, Kind};
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);
    let on = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| on_top::is_on(window, cx))
            .unwrap()
    };

    world.call("set_on_top", json!({"on": true}), "と隷従圧迫と偏狭。");
    say(cx, window, &pane, "国民は恒久の平和を念願し");
    assert!(on(cx));
    ui(cx, window, |window, _| {
        assert!(window.try_find("window-on-top").is_some());
    });

    world.call(
        "set_on_top",
        json!({"on": true, "window": "pomodoro"}),
        "決意したわ。",
    );
    say(cx, window, &pane, "し専制と隷従圧迫と偏");
    assert!(cx.update(|cx| on_top::saved(Kind::Pomodoro, cx)));

    world.call("set_on_top", json!({"on": false}), "表者がこれ。");
    say(cx, window, &pane, "民の公正と");
    assert!(!on(cx));
    let (text, error) = world.last_result();
    assert!(!error, "{text}");
}
