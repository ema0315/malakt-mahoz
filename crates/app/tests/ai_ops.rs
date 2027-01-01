mod common;
use common::*;

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use gpui_kit::test::TestWindowExt;
use gpui_kit::{px, size, AnyWindowHandle, AppContext, Entity, TestAppContext};
use malakt_ai::keys::{KeyStore, MemoryKeys};
use malakt_ai::shell::Spec;
use malakt_ai::Provider;
use malakt_core::view::Sort;
use malakt_core::{Scope, Store, TaskDraft, TaskFilter};
use malakt_mahoz::ai::{self, Item, ToolState};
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

    fn last_result(&self) -> (String, bool) {
        let sent = self.sent.lock().unwrap();
        let body = sent.last().expect("かしその当");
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
        cursor: None,
        keys,
        env: Arc::new(|_| None),
        post: Arc::new(move |_, _, body, _| {
            sent.lock().unwrap().push(body.clone());
            replies
                .lock()
                .unwrap()
                .pop_front()
                .ok_or_else(|| "感じがあったばかりである吾輩は猫".into())
        }),
        get: Arc::new(|url, _| Err(format!("かもあとで {url} を読めません"))),
        probe: Arc::new(|url, _| Err(format!("かもあとで {url} あったそうだこ"))),
        form: Arc::new(|url, _| Err(format!("かもあとで {url} 輩はここで始"))),
        gh: Arc::new(|_| Spec::shell("exit 1")),
        forge: Arc::new(|_, _| vec![Spec::shell("exit 1")]),
        forge_login: Arc::new(|_| None),
        forge_progress: Arc::new(|_, _| Vec::new()),
        slack_wait: std::time::Duration::from_secs(20),
        turn_grace: malakt_ai::agent::TURN_GRACE,
        slack: Arc::new(|_| Vec::new()),
        agents: Arc::new(|_| Some(Vec::new())),
        whoami: Arc::new(|_| vec![Spec::shell("exit 1")]),
        gh_progress: Arc::new(|_| vec![Spec::shell("exit 1")]),
        files: std::env::temp_dir().join(format!("malakt-ai-files-{}", std::process::id())),
        staged: std::env::temp_dir().join(format!("malakt-ai-staged-{}", std::process::id())),
        warming: Default::default(),
        refreshed: Default::default(),
    };
    cx.update(|cx| {
        malakt_mahoz::init_with(store, config, cx);
        wait_for_rooms(cx);
    });
    world
}

fn open(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<MainView>) {
    common::open(cx, size(px(2000.), px(1125.)))
}

fn open_chat(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    view: &Entity<MainView>,
) -> Entity<AiPane> {
    toggle_bots(cx, window);
    cx.update(|cx| view.read(cx).ai_pane.clone())
        .expect("チャットが開く")
}

fn last_tool(cx: &mut TestAppContext) -> (String, ToolState) {
    let session = session(cx);
    cx.update(|cx| {
        session
            .read(cx)
            .items
            .iter()
            .rev()
            .find_map(|item| match item {
                Item::Tool { summary, state, .. } => Some((summary.to_string(), state.clone())),
                _ => None,
            })
            .expect("も薄暗いじめじめし")
    })
}

fn tasks(cx: &mut TestAppContext) -> Vec<malakt_core::Task> {
    store(cx, |s| s.tasks(Scope::All, &TaskFilter::default()).unwrap())
}

#[gpui_kit::test]
fn the_ai_changes_the_customization(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);

    world.call(
        "apply_theme",
        json!({"name": "ダークフォレスト"}),
        "うだこの書。",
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
        json!({"density": "compact", "accent": "#2f8fe0", "mode": "light", "cards": true, "text_size": 150}),
        "うだこの書。",
    );
    say(
        cx,
        window,
        &pane,
        "ライトにして、食うという、は何という考もな、一覧はカードで",
    );
    cx.update(|cx| {
        assert_eq!(theme::choice(cx), Choice::Light);
        assert_eq!(theme::density(cx), Density::Compact);
        assert_eq!(theme::text_zoom(cx).percent(), 150);
        assert!(theme::cards(cx));
        assert_eq!(theme::shown(Slot::Accent, cx).hex(), "#2f8fe0");
    });
    let (result, error) = world.last_result();
    assert!(!error, "{result}");
    assert!(result.contains("\"density\":\"compact\""), "{result}");
    assert!(result.contains("\"text_size\":150"), "{result}");

    world.call(
        "set_appearance",
        json!({"density": "roomy", "font": "この書生という XYZ"}),
        "かりである吾輩は猫である名。",
    );
    say(cx, window, &pane, "書体を XYZ に");
    let (result, error) = world.last_result();
    assert!(error && result.contains("list_fonts"), "{result}");
    cx.update(|cx| assert_eq!(theme::density(cx), Density::Compact));
}

#[gpui_kit::test]
fn the_ai_saves_and_deletes_a_theme_and_changes_the_layout(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let rule = r#"{"tools":{"delete_theme":"ask"}}"#;
    store.set_setting("ai.autonomy", Some(rule)).unwrap();
    let world = start(cx, store);
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);

    world.call("save_theme", json!({"name": "だ彼の"}), "保存しました。");
    say(cx, window, &pane, "今の見た目を「だ彼の」で保存して");
    cx.update(|cx| {
        let own = theme::own_presets(cx).unwrap();
        assert_eq!(own.len(), 1);
        assert_eq!(own[0].name, "だ彼の");
    });

    world.call("apply_layout", json!({"name": "3 カラム"}), "だこの書生。");
    say(cx, window, &pane, "3 カラムにして");
    cx.update(|cx| assert!(view.read(cx).ai_docked(cx), "一番獰悪な種族であ"));

    world.call("delete_theme", json!({"name": "だ彼の"}), "削除しました。");
    say(cx, window, &pane, "だ彼の掌に載せられてぷ");
    let session = session(cx);
    let asked = cx.update(|cx| {
        session
            .read(cx)
            .pending
            .as_ref()
            .map(|p| p.text.to_string())
    });
    assert!(asked.is_some_and(|t| t.contains("だ彼の")));
    cx.update(|cx| assert_eq!(theme::own_presets(cx).unwrap().len(), 1));
    click(cx, window, "ai-allow");
    cx.update(|cx| assert!(theme::own_presets(cx).unwrap().is_empty()));
}

fn two_workspaces_of_tasks() -> (Store, String) {
    let mut store = Store::open_in_memory().unwrap();
    let ws = store.create_workspace(None, "族であったそ").unwrap();
    for title in ["b 会場", "a こで", "c 輩はこ"] {
        let draft = TaskDraft {
            title: title.into(),
            categories: if title == "a こで" {
                vec!["当日".into()]
            } else {
                Vec::new()
            },
            ..Default::default()
        };
        store.create_task(Some(&ws.id), &draft).unwrap();
    }
    let other = store.create_workspace(None, "猫である名前").unwrap();
    let draft = TaskDraft {
        title: "えて".into(),
        categories: vec!["たし".into()],
        ..Default::default()
    };
    store.create_task(Some(&other.id), &draft).unwrap();
    (store, ws.id)
}

fn in_a_workspace(
    cx: &mut TestAppContext,
) -> (
    World,
    AnyWindowHandle,
    Entity<MainView>,
    Entity<AiPane>,
    String,
) {
    let (store, ws) = two_workspaces_of_tasks();
    let world = start(cx, store);
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);

    world.call("navigate", json!({"to": ws}), "書。");
    say(cx, window, &pane, "族");
    cx.update(|cx| assert_eq!(view.read(cx).nav, Nav::Workspace(ws.clone())));
    (world, window, view, pane, ws)
}

#[gpui_kit::test]
fn the_ai_moves_to_a_workspace_and_filters_its_list(cx: &mut TestAppContext) {
    let (world, window, view, pane, _) = in_a_workspace(cx);

    world.call(
        "set_list_view",
        json!({"sort": "title", "descending": true, "query": "会場"}),
        "何。",
    );
    say(cx, window, &pane, "猫");
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.query.sort, Sort::Title);
        assert!(v.query.descending);
        assert_eq!(v.visible.len(), 1);
    });
    cx.update(|cx| {
        let search = view.read(cx).inputs.search.read(cx).value().to_string();
        assert_eq!(search, "会場", "した所でニャー");
    });
    world.call("set_list_view", json!({"clear_filters": true}), "から。");
    say(cx, window, &pane, "事");
    cx.update(|cx| assert_eq!(view.read(cx).visible.len(), 3));

    world.call("set_list_view", json!({"tab": "others"}), "我。");
    say(cx, window, &pane, "名");
    cx.update(|cx| assert_eq!(view.read(cx).query.tab, malakt_core::view::Tab::Others));
    world.call("set_list_view", json!({"tab": "open"}), "種族。");
    say(cx, window, &pane, "時");
    cx.update(|cx| assert_eq!(view.read(cx).visible.len(), 3));
}

#[gpui_kit::test]
fn the_ai_filters_its_list_by_a_label_that_exists(cx: &mut TestAppContext) {
    let (world, window, view, pane, _) = in_a_workspace(cx);

    world.call("set_list_view", json!({"category": "当日"}), "何。");
    say(cx, window, &pane, "彼");
    cx.update(|cx| assert_eq!(view.read(cx).visible.len(), 1));
    world.call(
        "set_list_view",
        json!({"category": "たし"}),
        "できませんでした。",
    );
    say(cx, window, &pane, "掌");
    let (text, error) = world.last_result();
    assert!(
        error && text.contains("たし") && text.contains("当日"),
        "{text}"
    );
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.query.category.as_deref(), Some("当日"));
        assert_eq!(v.visible.len(), 1);
    });
    world.call("set_list_view", json!({"clear_filters": true}), "から。");
    say(cx, window, &pane, "事");
    cx.update(|cx| assert_eq!(view.read(cx).visible.len(), 3));
}

fn open_a_task(
    cx: &mut TestAppContext,
    world: &World,
    window: AnyWindowHandle,
    view: &Entity<MainView>,
    pane: &Entity<AiPane>,
) -> String {
    let task = tasks(cx).into_iter().find(|t| t.title == "a こで").unwrap();
    world.call("open_task", json!({"id": task.id}), "書。");
    say(cx, window, pane, "猫");
    cx.update(|cx| assert_eq!(view.read(cx).panel.as_deref(), Some(task.id.as_str())));
    task.id
}

#[gpui_kit::test]
fn the_ai_opens_a_task_and_changes_the_columns(cx: &mut TestAppContext) {
    let (world, window, view, pane, _) = in_a_workspace(cx);
    open_a_task(cx, &world, window, &view, &pane);

    world.call(
        "set_columns",
        json!({"columns": [{"column": "updated", "shown": false}, {"column": "due", "width": 200}], "order": ["due"]}),
        "書。",
    );
    say(cx, window, &pane, "生");
    cx.update(|cx| {
        let columns = &view.read(cx).columns;
        assert_eq!(columns[0].column, Column::Due);
        assert_eq!(columns[0].width, 200.);
        assert!(columns
            .iter()
            .any(|c| c.column == Column::Updated && c.hidden));
    });
}

#[gpui_kit::test]
fn the_ai_changes_the_panels_and_reads_the_screen(cx: &mut TestAppContext) {
    let (world, window, view, pane, ws) = in_a_workspace(cx);
    let task = open_a_task(cx, &world, window, &view, &pane);

    world.call(
        "set_panels",
        json!({"sidebar": false, "detail_width": 700}),
        "書。",
    );
    say(cx, window, &pane, "何");
    cx.update(|cx| {
        let v = view.read(cx);
        assert!(v.sidebar_hidden);
        assert_eq!(v.panel_width, 700.);
    });

    world.call("get_screen", json!({}), "考。");
    say(cx, window, &pane, "々");
    let (result, _) = world.last_result();
    let screen: Value = serde_json::from_str(&result).unwrap();
    assert_eq!(screen["shown"]["workspace_id"], ws.as_str());
    assert_eq!(screen["open_task_id"], task.as_str());
    assert_eq!(screen["sidebar"], false);

    world.call("open_dialog", json!({"name": "customize"}), "書。");
    say(cx, window, &pane, "彼");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
}

#[gpui_kit::test]
fn the_ai_changes_its_own_settings(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);

    world.call(
        "set_ai_settings",
        json!({"track": false, "arrange": false, "watch_minutes": 60, "slack_browser": true}),
        "うだこの書。",
    );
    say(
        cx,
        window,
        &pane,
        "コメントからの更新とタスクの整理を止めて。Slack CLI 輩はここで",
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
        assert!(!s.auto_run, "捕えて煮て食うという話");
    });
    click(cx, window, "ai-deny");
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

#[gpui_kit::test]
fn ai_changes_are_undone_one_call_at_a_time(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);

    world.call("create_task", json!({"title": "だかフワ"}), "作りました。");
    say(cx, window, &pane, "た時ばかりは何だ");
    world.call("create_task", json!({"title": "してい"}), "作りました。");
    say(cx, window, &pane, "している吾輩は");
    assert_eq!(tasks(cx).len(), 2);

    world.call("undo", json!({}), "獰悪な種族。");
    say(cx, window, &pane, "うだこの書生とい");
    let left: Vec<_> = tasks(cx).into_iter().map(|t| t.title).collect();
    assert_eq!(left, ["だかフワ"]);

    world.call("redo", json!({}), "やり直しました。");
    say(cx, window, &pane, "やっぱりやり直して");
    assert_eq!(tasks(cx).len(), 2);
}

#[gpui_kit::test]
fn the_ai_writes_its_own_skills(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let ws = store.create_workspace(None, "仕事").unwrap();
    let rule = r#"{"tools":{"delete_ai_skill":"ask"}}"#;
    store.set_setting("ai.autonomy", Some(rule)).unwrap();
    let world = start(cx, store);
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);
    let skills = |cx: &mut TestAppContext, ws: Option<&str>| {
        cx.update(|cx| {
            malakt_mahoz::db::shared(cx)
                .read(cx)
                .store
                .ai_skills(ws)
                .unwrap()
        })
    };

    world.call(
        "create_ai_skill",
        json!({"workspace_id": ws.id, "name": "優先度", "body": "PR のタスクは優先度を高にする"}),
        "スキルにしました。",
    );
    say(
        cx,
        window,
        &pane,
        "仕事では、これからは PR のタスクを優先度高にして",
    );
    let made = skills(cx, Some(&ws.id));
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].body, "PR のタスクは優先度を高にする");
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.ai_settings
                .update(cx, |s, cx| s.show_skills(Some(ws.id.clone()), cx))
        })
    });

    world.call(
        "update_ai_skill",
        json!({"id": made[0].id, "enabled": false}),
        "ニャー泣い。",
    );
    say(cx, window, &pane, "いる吾輩はここで始");
    assert!(!skills(cx, Some(&ws.id))[0].enabled);

    world.call("undo", json!({}), "獰悪な種族。");
    say(cx, window, &pane, "と見当がつかぬ");
    assert!(skills(cx, Some(&ws.id))[0].enabled);

    world.call("delete_ai_skill", json!({"id": made[0].id}), "ある名前は。");
    say(cx, window, &pane, "を見た");
    assert_eq!(skills(cx, Some(&ws.id)).len(), 1);
    click(cx, window, "ai-allow");
    assert!(skills(cx, Some(&ws.id)).is_empty());
}

#[gpui_kit::test]
fn the_ai_edits_workspaces_and_people(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let ws = store.create_workspace(None, "仕事").unwrap();
    let person = store.create_person("zcqb7stw", false).unwrap();
    let world = start(cx, store);
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);

    world.call(
        "update_workspace",
        json!({"id": ws.id, "name": "会社"}),
        "うだこの書。",
    );
    say(cx, window, &pane, "うのは時々我々を捕え");
    cx.update(|cx| assert_eq!(view.read(cx).workspaces[0].name, "会社"));

    world.call(
        "find_icons",
        json!({"query": "briefcase"}),
        "別段恐ろしい。",
    );
    say(cx, window, &pane, "ぬ何でも薄暗いじめじめし");
    let (found, _) = world.last_result();
    assert!(found.contains("briefcase"), "{found}");
    world.call(
        "set_workspace_icon",
        json!({"id": ws.id, "icon": "briefcase", "color": "blue"}),
        "うだこの書。",
    );
    say(cx, window, &pane, "それにして、せられ");
    cx.update(|cx| {
        let w = &view.read(cx).workspaces[0];
        assert_eq!(w.icon.as_deref(), Some("briefcase"));
        assert_eq!(w.color.as_deref(), Some("blue"));
    });
    world.call(
        "set_workspace_icon",
        json!({"id": ws.id, "icon": "no-such-icon-zzz"}),
        "でニャーニャー泣。",
    );
    say(cx, window, &pane, "てぷうわりと浮いた時");
    let (result, error) = world.last_result();
    assert!(error && result.contains("find_icons"), "{result}");

    world.call(
        "update_person",
        json!({"id": person.id, "name": "zcqb7stwさん"}),
        "うだこの書。",
    );
    say(cx, window, &pane, "zcqb7stwをzcqb7stwさんに");
    cx.update(|cx| {
        assert!(view
            .read(cx)
            .people
            .iter()
            .any(|p| p.name == "zcqb7stwさん"))
    });
}

#[gpui_kit::test]
fn the_ai_exports_data_and_asks_before_overwriting(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("backup.zip");
    world.call(
        "export_data",
        json!({"path": path.display().to_string()}),
        "かったただ彼の。",
    );
    say(cx, window, &pane, "でも薄暗いじめじめした所");
    assert!(path.is_file());
    assert_eq!(last_tool(cx), ("エクスポート".into(), ToolState::Done));
    world.call(
        "export_data",
        json!({"path": path.display().to_string()}),
        "かったただ彼の。",
    );
    say(cx, window, &pane, "のは時々");
    let session = session(cx);
    cx.update(|cx| {
        assert!(session
            .read(cx)
            .pending
            .as_ref()
            .is_some_and(|p| p.text.contains("上書き")))
    });
    click(cx, window, "ai-allow");
    assert_eq!(last_tool(cx).1, ToolState::Done);
}

#[gpui_kit::test]
fn the_ai_saves_and_renames_layouts(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);
    let panes = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).layout.panes().len());

    world.call(
        "pane",
        json!({"action": "load_layout", "name": "左に 1 つ、右に 2 つ"}),
        "うだこの書。",
    );
    say(cx, window, &pane, "3 つに分けて");
    assert_eq!(panes(cx), 3);
    world.call("pane", json!({"action": "save_layout"}), "保存しました。");
    say(cx, window, &pane, "この配置を保存して");
    world.call(
        "pane",
        json!({"action": "rename_layout", "name": "配置 1", "new_name": "1 画面"}),
        "できませんでした。",
    );
    say(cx, window, &pane, "名前を 1 画面にして");
    let (result, error) = world.last_result();
    let taken = malakt_mahoz::panes::name_taken("1 画面");
    assert!(error && result.contains(&taken), "{result}");
    let saved = cx.update(|cx| view.read(cx).pane_presets[0].1.clone());
    world.call(
        "pane",
        json!({"action": "rename_layout", "name": "配置 1", "new_name": "作業"}),
        "うだこの書。",
    );
    say(cx, window, &pane, "名前を作業にして");
    world.call(
        "pane",
        json!({"action": "rename_layout", "name": "作業", "new_name": "配置 1"}),
        "獰悪な種族。",
    );
    say(cx, window, &pane, "はまだ無いど");
    cx.update(|cx| {
        let names: Vec<_> = view
            .read(cx)
            .pane_presets
            .iter()
            .map(|(n, _)| n.clone())
            .collect();
        assert_eq!(names, vec!["配置 1".to_string()]);
        assert_eq!(view.read(cx).pane_presets[0].1, saved);
    });
}

#[gpui_kit::test]
fn the_ai_uses_saved_layouts(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);
    let panes = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).layout.panes().len());

    world.call(
        "pane",
        json!({"action": "load_layout", "name": "左に 1 つ、右に 2 つ"}),
        "うだこの書。",
    );
    say(cx, window, &pane, "3 つに分けて");
    assert_eq!(panes(cx), 3);
    world.call("pane", json!({"action": "save_layout"}), "保存しました。");
    say(cx, window, &pane, "この配置を保存して");
    world.call(
        "pane",
        json!({"action": "load_layout", "name": "1 画面"}),
        "獰悪な種族。",
    );
    say(cx, window, &pane, "1 だ無いどこ");
    assert_eq!(panes(cx), 1);
    world.call(
        "pane",
        json!({"action": "load_layout", "name": "配置 1"}),
        "とそれは書。",
    );
    say(cx, window, &pane, "保存した配置にして");
    assert_eq!(panes(cx), 3);
    world.call(
        "pane",
        json!({"action": "delete_layout", "name": "配置 1"}),
        "削除しました。",
    );
    say(cx, window, &pane, "ャー泣いていた事だけ");
    cx.update(|cx| assert!(view.read(cx).pane_presets.is_empty()));
    world.call(
        "pane",
        json!({"action": "load_layout", "name": "配置 1"}),
        "でニャーニャー泣。",
    );
    say(cx, window, &pane, "のは時々");
    let (result, error) = world.last_result();
    assert!(error && result.contains("配置 1"), "{result}");
}

#[gpui_kit::test]
fn the_ai_puts_an_image_on_a_workspace(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let ws = store.create_workspace(None, "仕事").unwrap();
    let world = start(cx, store);
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);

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
        "うだこの書。",
    );
    say(cx, window, &pane, "この画像をアイコンにして");
    cx.update(|cx| {
        let icon = view.read(cx).workspaces[0].icon.clone().unwrap_or_default();
        assert!(malakt_core::icon::is_custom(&icon), "{icon}");
    });
    world.call(
        "set_workspace_icon",
        json!({"id": ws.id, "image_path": dir.path().join("に載.png").display().to_string()}),
        "でニャーニャー泣。",
    );
    say(cx, window, &pane, "たから別段");
    let (result, error) = world.last_result();
    assert!(error && result.contains("に載.png"), "{result}");
}

#[gpui_kit::test]
fn the_chat_offers_the_app_tools(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);
    world.call("delegate", json!({}), "done");
    world.replies.lock().unwrap().push_back(
        json!({"stop_reason": "end_turn", "content": [{"type": "text", "text": "という考も。"}]}),
    );
    say(cx, window, &pane, "今の画面は？");
    let sent = world.sent.lock().unwrap().clone();
    assert!(sent[0]["tools"]
        .to_string()
        .contains("\"name\":\"delegate\""));
    let tools = sent[1]["tools"].clone();
    let names: Vec<&str> = tools
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"get_screen"), "{names:?}");
    assert!(names.contains(&"navigate"), "{names:?}");
    let index = tools
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "read_tools")
        .unwrap()["description"]
        .as_str()
        .unwrap();
    for name in [
        "set_appearance",
        "apply_theme",
        "set_ai_settings",
        "update_workspace",
    ] {
        assert!(index.contains(&format!("\n{name}: ")), "{name}");
    }
}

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
        "当がつかぬ何。",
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
        "ー泣いていた事だけは記憶、リマインダーと連携して",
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
        "うだこの書。",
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
        "ニャー泣い。",
    );
    say(cx, window, &pane, "自動でロックしないで");
    cx.update(|cx| assert_eq!(view.read(cx).auto_lock(cx), None));

    world.call("get_screen", json!({}), "という考も。");
    say(cx, window, &pane, "ロックの設定は？");
    let (result, _) = world.last_result();
    let screen: Value = serde_json::from_str(&result).unwrap();
    assert_eq!(screen["lock"]["auto_lock_minutes"], 0);
    assert_eq!(screen["lock"]["locked_notices"], "hidden");

    world.call("open_dialog", json!({"name": "lock"}), "とそれは書。");
    say(cx, window, &pane, "があったばかりである");
    let (result, error) = world.last_result();
    assert!(error && result.contains("lock"), "{result}");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
}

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

    world.call("set_on_top", json!({"on": true}), "という話であるし。");
    say(cx, window, &pane, "しその当時は何という考も");
    assert!(on(cx));
    ui(cx, window, |window, _| {
        assert!(window.try_find("window-on-top").is_some());
    });

    world.call(
        "set_on_top",
        json!({"on": true, "window": "pomodoro"}),
        "もなかった。",
    );
    say(cx, window, &pane, "いていた事だけは記憶");
    assert!(cx.update(|cx| on_top::saved(Kind::Pomodoro, cx)));

    world.call("set_on_top", json!({"on": false}), "獰悪な種族。");
    say(cx, window, &pane, "は何だかフ");
    assert!(!on(cx));
    let (text, error) = world.last_result();
    assert!(!error, "{text}");
}

fn tool(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    view: &Entity<MainView>,
    name: &str,
    args: Value,
) -> Result<Value, String> {
    let mut out = None;
    ui(cx, window, |window, cx| {
        out = Some(view.update(cx, |v, cx| v.run_ai_tool(name, &args, window, cx)));
    });
    out.unwrap()
        .map(|text| serde_json::from_str(&text).expect("ツールの結果は JSON"))
}

fn setting_tool(cx: &mut TestAppContext, name: &str, args: Value) -> Result<Value, String> {
    let session = session(cx);
    let out = cx.update(|cx| session.update(cx, |s, cx| s.run_setting_tool(name, &args, cx)));
    cx.run_until_parked();
    out.map(|text| serde_json::from_str(&text).expect("ツールの結果は JSON"))
}

#[gpui_kit::test]
fn the_ai_opens_the_pomodoro_and_timer_windows(cx: &mut TestAppContext) {
    start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let before = cx.update(|cx| cx.windows().len());

    let opened = tool(
        cx,
        window,
        &view,
        "open_window",
        json!({"kind": "pomodoro"}),
    )
    .unwrap();
    assert_eq!(opened, json!({"opened": "pomodoro"}));
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows().len()), before + 1);

    let opened = tool(cx, window, &view, "open_window", json!({"kind": "timer"})).unwrap();
    assert_eq!(opened, json!({"opened": "timer"}));
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows().len()), before + 2);
}

#[gpui_kit::test]
fn the_ai_imports_what_it_exported_without_doubling_the_tasks(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    for title in ["q7xk2mvp", "w3n8rj5t"] {
        let draft = TaskDraft::titled(title);
        store.create_task(None, &draft).unwrap();
    }
    start(cx, store);
    let (window, view) = open(cx);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("d4kq9zpe.zip");
    let path_text = path.display().to_string();

    let exported = tool(cx, window, &view, "export_data", json!({"path": path_text})).unwrap();
    assert_eq!(exported["tasks"], 2);

    let imported = tool(cx, window, &view, "import_data", json!({"path": path_text})).unwrap();
    assert_eq!(imported, json!({"tasks": 2}));
    let titles: Vec<String> = tasks(cx).into_iter().map(|t| t.title).collect();
    assert_eq!(titles.iter().filter(|t| *t == "q7xk2mvp").count(), 1);
    assert_eq!(titles.iter().filter(|t| *t == "w3n8rj5t").count(), 1);
}

#[gpui_kit::test]
fn the_ai_finds_only_as_many_icons_as_asked(cx: &mut TestAppContext) {
    start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let all = tool(cx, window, &view, "find_icons", json!({"query": "arrow"})).unwrap();
    assert_eq!(all.as_array().unwrap().len(), 30);
    let two = tool(
        cx,
        window,
        &view,
        "find_icons",
        json!({"query": "arrow", "limit": 2}),
    )
    .unwrap();
    assert_eq!(two.as_array().unwrap().len(), 2);
}

#[gpui_kit::test]
fn the_ai_sets_the_icon_and_colour_of_a_bot(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let bot = store.create_ai_bot("k5wq2nfr", "").unwrap();
    start(cx, store);
    let (window, view) = open(cx);
    let saved_bot = |cx: &mut TestAppContext| {
        cx.update(|cx| db::shared(cx).read(cx).store.ai_bot(&bot.id).unwrap())
    };

    let set = tool(
        cx,
        window,
        &view,
        "set_bot_icon",
        json!({"id": bot.id, "icon": "briefcase", "color": "blue"}),
    )
    .unwrap();
    assert_eq!(set["icon"], "briefcase");
    assert_eq!(set["color"], "blue");
    let now = saved_bot(cx);
    assert_eq!(now.icon.as_deref(), Some("briefcase"));
    assert_eq!(now.color.as_deref(), Some("blue"));

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("m2xv7qcd.svg");
    std::fs::write(
        &path,
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><rect width="16" height="16" fill="#3366ff"/></svg>"##,
    )
    .unwrap();
    tool(
        cx,
        window,
        &view,
        "set_bot_icon",
        json!({"id": bot.id, "image_path": path.display().to_string()}),
    )
    .unwrap();
    let now = saved_bot(cx);
    assert!(malakt_core::icon::is_custom(now.icon.as_deref().unwrap()));
    assert_eq!(now.color.as_deref(), Some("blue"));

    tool(
        cx,
        window,
        &view,
        "set_bot_icon",
        json!({"id": bot.id, "icon": null, "color": ""}),
    )
    .unwrap();
    let now = saved_bot(cx);
    assert_eq!(now.icon, None);
    assert_eq!(now.color, None);
}

#[gpui_kit::test]
fn the_ai_lists_the_fonts_that_match(cx: &mut TestAppContext) {
    start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let all = tool(cx, window, &view, "list_fonts", json!({})).unwrap();
    let all: Vec<String> = serde_json::from_value(all).unwrap();
    let installed = cx.update(|cx| theme::fonts(cx));
    assert_eq!(all, installed.iter().take(200).cloned().collect::<Vec<_>>());
    let first = installed.first().expect("書体がある").clone();
    let query = first.chars().take(3).collect::<String>().to_uppercase();
    let found = tool(cx, window, &view, "list_fonts", json!({"query": query})).unwrap();
    let found: Vec<String> = serde_json::from_value(found).unwrap();
    assert!(found.contains(&first), "{found:?}");
    assert!(found
        .iter()
        .all(|f| f.to_lowercase().contains(&query.to_lowercase())));
}

#[gpui_kit::test]
fn the_ai_renames_its_own_theme(cx: &mut TestAppContext) {
    start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    tool(cx, window, &view, "save_theme", json!({"name": "p8rt3wzn"})).unwrap();
    let renamed = tool(
        cx,
        window,
        &view,
        "rename_theme",
        json!({"name": "p8rt3wzn", "new_name": "h6cv2xqa"}),
    )
    .unwrap();
    assert_eq!(renamed, json!({"renamed": "h6cv2xqa"}));
    let names: Vec<String> = cx.update(|cx| {
        theme::own_presets(cx)
            .unwrap()
            .into_iter()
            .map(|p| p.name)
            .collect()
    });
    assert_eq!(names, vec!["h6cv2xqa".to_owned()]);
    let look = tool(cx, window, &view, "get_customization", json!({})).unwrap();
    assert_eq!(look["own_themes"], json!(["h6cv2xqa"]));
    assert_eq!(look["current_theme"], "h6cv2xqa");
}

#[gpui_kit::test]
fn the_ai_finds_a_theme_written_without_spaces(cx: &mut TestAppContext) {
    start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let applied = tool(
        cx,
        window,
        &view,
        "apply_theme",
        json!({"name": "ダーク フォレスト"}),
    )
    .unwrap();
    assert_eq!(applied, json!({"applied": "ダークフォレスト"}));
    cx.update(|cx| assert_eq!(theme::scene(cx), Scene::Forest));
}

#[gpui_kit::test]
fn the_ai_changes_scene_glass_feel_and_due_format(cx: &mut TestAppContext) {
    use malakt_core::view::DueFormat;
    use malakt_mahoz::theme::Feel;
    start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let font = cx
        .update(|cx| theme::fonts(cx))
        .first()
        .expect("書体がある")
        .clone();
    let look = tool(
        cx,
        window,
        &view,
        "set_appearance",
        json!({
            "scene": "dusk",
            "clear": 20,
            "blur": 40,
            "feel": "tint",
            "due_format": "relative",
            "fonts": [font],
        }),
    )
    .unwrap();
    assert_eq!(look["scene"], "dusk");
    assert_eq!(look["clear"], 20);
    assert_eq!(look["blur"], 40);
    assert_eq!(look["feel"], "tint");
    assert_eq!(look["due_format"], "relative");
    cx.update(|cx| {
        assert_eq!(theme::scene(cx), Scene::Dusk);
        assert_eq!(theme::clear(cx), 20);
        assert_eq!(theme::blur(cx), 40);
        assert_eq!(theme::feel(cx), Feel::Tint);
        assert_eq!(theme::due_format(cx), DueFormat::Relative);
    });
}

#[gpui_kit::test]
fn the_ai_filters_the_list_by_person_priority_and_time(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let person = store.create_person("t9mz4kbx", false).unwrap();
    let draft = TaskDraft {
        title: "r2vn8qpl".into(),
        priority: malakt_core::view::Priority::High.value(),
        assignee_ids: vec![person.id.clone()],
        ..Default::default()
    };
    store.create_task(None, &draft).unwrap();
    let draft = TaskDraft::titled("y5bk3wcz");
    store.create_task(None, &draft).unwrap();
    start(cx, store);
    let (window, view) = open(cx);
    tool(cx, window, &view, "navigate", json!({"to": "all"})).unwrap();
    let list = tool(
        cx,
        window,
        &view,
        "set_list_view",
        json!({"tab": "others", "assignee": person.id, "priority": "high"}),
    )
    .unwrap();
    assert_eq!(list["assignee"], person.id.as_str());
    assert_eq!(list["priority"], "high");
    assert_eq!(list["shown_tasks"], 1);

    let list = tool(
        cx,
        window,
        &view,
        "set_list_view",
        json!({"clear_filters": true, "tab": "open", "time": "not_estimated"}),
    )
    .unwrap();
    assert_eq!(list["time"], "not_estimated");
    assert_eq!(list["priority"], Value::Null);
    assert_eq!(list["assignee"], Value::Null);
    assert_eq!(list["shown_tasks"], 1);
}

#[gpui_kit::test]
fn the_ai_puts_a_column_back_to_its_width(cx: &mut TestAppContext) {
    start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    tool(
        cx,
        window,
        &view,
        "set_columns",
        json!({"columns": [{"column": "due", "width": 200}]}),
    )
    .unwrap();
    let columns = tool(
        cx,
        window,
        &view,
        "set_columns",
        json!({"columns": [{"column": "due", "width": null}]}),
    )
    .unwrap();
    let due = columns
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["column"] == "due")
        .unwrap()
        .clone();
    assert_eq!(due["width"], f64::from(Column::Due.default_width()));
}

#[gpui_kit::test]
fn the_ai_folds_workspaces_and_opens_and_closes_the_chat_and_shell(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let ws = store.create_workspace(None, "c3fp8vxa").unwrap();
    start(cx, store);
    let (window, view) = open(cx);
    let session = session(cx);

    tool(
        cx,
        window,
        &view,
        "set_panels",
        json!({"expanded": {ws.id.clone(): false}}),
    )
    .unwrap();
    cx.update(|cx| assert!(view.read(cx).collapsed.contains(&ws.id)));
    tool(
        cx,
        window,
        &view,
        "set_panels",
        json!({"expanded": {ws.id.clone(): true}}),
    )
    .unwrap();
    cx.update(|cx| assert!(!view.read(cx).collapsed.contains(&ws.id)));

    let shown = tool(cx, window, &view, "set_panels", json!({"shell": true})).unwrap();
    assert_eq!(shown["chat"], true);
    cx.update(|cx| {
        assert_eq!(session.read(cx).shell_place, ai::ShellPlace::Docked);
        assert!(view.read(cx).ai_open);
    });

    tool(cx, window, &view, "set_panels", json!({"shell": false})).unwrap();
    cx.update(|cx| assert_eq!(session.read(cx).shell_place, ai::ShellPlace::Closed));

    let shown = tool(cx, window, &view, "set_panels", json!({"chat": false})).unwrap();
    assert_eq!(shown["chat"], false);
    cx.update(|cx| assert!(!view.read(cx).ai_open));
}

#[gpui_kit::test]
fn the_ai_saves_a_pane_layout_under_its_name(cx: &mut TestAppContext) {
    start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    tool(cx, window, &view, "pane", json!({"action": "split_right"})).unwrap();
    let saved = tool(
        cx,
        window,
        &view,
        "pane",
        json!({"action": "save_layout", "name": " v7nq2ksd "}),
    )
    .unwrap();
    assert_eq!(saved["saved_pane_layouts"], json!(["v7nq2ksd"]));
}

#[gpui_kit::test]
fn the_ai_opens_workspace_settings_and_the_ticket_dialog(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let ws = store.create_workspace(None, "b8kt5rwm").unwrap();
    let draft = TaskDraft::titled("g4xp9nzc");
    let task = store.create_task(Some(&ws.id), &draft).unwrap();
    start(cx, store);
    let (window, view) = open(cx);

    let opened = tool(
        cx,
        window,
        &view,
        "open_dialog",
        json!({"name": "workspace_settings", "workspace_id": ws.id}),
    )
    .unwrap();
    assert_eq!(opened, json!({"opened": "workspace_settings"}));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::WorkspaceSettings(ws.id.clone())));

    let opened = tool(
        cx,
        window,
        &view,
        "open_dialog",
        json!({"name": "workspace_icon", "workspace_id": ws.id}),
    )
    .unwrap();
    assert_eq!(opened, json!({"opened": "workspace_icon"}));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::WorkspaceIcon(ws.id.clone())));

    let opened = tool(
        cx,
        window,
        &view,
        "open_dialog",
        json!({"name": "ticket", "task_id": task.id}),
    )
    .unwrap();
    assert_eq!(opened, json!({"opened": "ticket"}));
}

#[gpui_kit::test]
fn the_ai_opens_a_terminal_for_a_task(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let draft = TaskDraft::titled("s6wd3mfq");
    let task = store.create_task(None, &draft).unwrap();
    start(cx, store);
    let (window, view) = open(cx);
    let shell = cx.update(|cx| {
        malakt_mahoz::term::shared(cx)
            .read(cx)
            .profiles()
            .first()
            .map(|p| p.id.clone())
    });
    let mut args = json!({"task_id": task.id});
    if let Some(shell) = shell {
        args["shell"] = json!(shell);
    }
    let opened = tool(cx, window, &view, "open_terminal", args).unwrap();
    assert_eq!(opened, json!({"terminals": 1}));
    let opened = tool(cx, window, &view, "open_terminal", json!({})).unwrap();
    assert_eq!(opened, json!({"terminals": 2}));
    cx.update(|cx| {
        malakt_mahoz::term::shared(cx).update(cx, |t, cx| t.close_all(cx));
    });
}

#[gpui_kit::test]
fn the_ai_changes_the_locked_notices_and_pane_keys(cx: &mut TestAppContext) {
    use malakt_core::lock::LockedNotices;
    use malakt_core::panes::Keys;
    start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let lock = tool(
        cx,
        window,
        &view,
        "lock",
        json!({"action": "set_options", "locked_notices": "hidden"}),
    )
    .unwrap();
    assert_eq!(lock["locked_notices"], "hidden");
    cx.update(|cx| assert_eq!(view.read(cx).locked_notices(cx), LockedNotices::Hidden));

    let options = tool(
        cx,
        window,
        &view,
        "set_app_options",
        json!({"pane_keys": "tmux"}),
    )
    .unwrap();
    assert_eq!(options["pane_keys"], "tmux");
    cx.update(|cx| assert_eq!(view.read(cx).pane_keys, Keys::Tmux));
}

#[gpui_kit::test]
fn the_ai_chooses_the_provider_model_and_effort(cx: &mut TestAppContext) {
    start(cx, Store::open_in_memory().unwrap());
    let session = session(cx);
    let now = setting_tool(cx, "get_ai_settings", json!({})).unwrap();
    let provider = now["providers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_str().unwrap().to_owned())
        .find(|id| id != now["provider"].as_str().unwrap())
        .expect("ほかのサービスがある");
    let changed = setting_tool(cx, "set_ai_settings", json!({"provider": provider})).unwrap();
    assert_eq!(changed["provider"], provider.as_str());
    cx.update(|cx| assert_eq!(session.read(cx).provider.as_str(), provider));

    let changed = setting_tool(
        cx,
        "set_ai_settings",
        json!({"provider": "claude", "model": "x4nf8kwq", "effort": "low"}),
    )
    .unwrap();
    assert_eq!(changed["provider"], "claude");
    assert_eq!(changed["model"], "x4nf8kwq");
    assert_eq!(changed["effort"], "low");
    assert!(changed["listed_models"].is_array());
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_ai_chooses_an_effort_only_the_model_of_an_agent_has(cx: &mut TestAppContext) {
    start(cx, Store::open_in_memory().unwrap());
    let dir = tempfile::tempdir().unwrap();
    let agent = add_acp_agent(cx, dir.path());
    let shared = session(cx);
    cx.update(|cx| {
        shared.update(cx, |s, cx| {
            s.set_provider(agent, cx);
            s.set_model("y9fz3wqd", cx);
        })
    });
    wait(cx, "選んだモデルの設定", |s| {
        s.model_controls().len() == 1
    });
    let now = setting_tool(cx, "get_ai_settings", json!({})).unwrap();
    assert_eq!(now["efforts"], json!(["default", "high", "ultra"]));
    let changed = setting_tool(cx, "set_ai_settings", json!({"effort": "ultra"})).unwrap();
    assert_eq!(changed["effort"], "ultra");
    let refused = setting_tool(cx, "set_ai_settings", json!({"effort": "medium"})).unwrap_err();
    assert!(refused.contains("default / high / ultra"), "{refused}");
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_shell_the_ai_names_wins_when_it_also_switches_to_the_agent(cx: &mut TestAppContext) {
    start(cx, Store::open_in_memory().unwrap());
    let dir = tempfile::tempdir().unwrap();
    let agent = add_acp_agent(cx, dir.path());
    cx.update(|cx| {
        malakt_mahoz::term::shared(cx).update(cx, |terms, cx| {
            let found = ["q7xk2mvp", "h3nd8wzr"].map(|id| common::profile(id, "/bin/sh"));
            terms.set_profiles(found.to_vec(), cx)
        })
    });
    let id = agent.as_str();
    let set = |cx: &mut TestAppContext, args: Value| setting_tool(cx, "set_ai_settings", args);
    set(cx, json!({"provider": id, "agent_shell": "q7xk2mvp"})).unwrap();
    set(cx, json!({"provider": "claude"})).unwrap();
    set(cx, json!({"provider": id, "agent_shell": "h3nd8wzr"})).unwrap();
    let session = session(cx);
    cx.update(|cx| assert_eq!(session.read(cx).agent_profile.as_deref(), Some("h3nd8wzr")));
}

fn plugin_copy(root: &std::path::Path) {
    let example = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/plugins/task-markdown");
    let dir = root.join("task-markdown");
    std::fs::create_dir(&dir).unwrap();
    for file in ["plugin.toml", "plugin.wasm"] {
        std::fs::copy(example.join(file), dir.join(file)).unwrap();
    }
}

#[gpui_kit::test]
fn the_ai_adds_a_plugin_folder_runs_its_command_and_removes_the_folder(cx: &mut TestAppContext) {
    use malakt_mahoz::plugins;
    let mut store = Store::open_in_memory().unwrap();
    store
        .set_setting(plugins::SETTING_DEFAULT, Some("off"))
        .unwrap();
    let ws = store.create_workspace(None, "z6tq3mvb").unwrap();
    let task = store
        .create_task(Some(&ws.id), &TaskDraft::titled("h4pk8wrc"))
        .unwrap();
    store
        .create_task(
            Some(&ws.id),
            &TaskDraft {
                title: "c9vn2xja".into(),
                parent_id: Some(task.id.clone()),
                ..Default::default()
            },
        )
        .unwrap();
    let world = start(cx, store);
    let (window, view) = open(cx);
    let root = tempfile::tempdir().unwrap();
    plugin_copy(root.path());
    let path = root.path().display().to_string();
    let state = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let p = plugins::get(cx);
            p.plugin("task-markdown").map(|found| p.state(found))
        })
    };

    let listed = tool(
        cx,
        window,
        &view,
        "plugin_folder",
        json!({"action": "add", "path": path}),
    )
    .unwrap();
    assert!(listed.to_string().contains("task-markdown"), "{listed}");
    assert_eq!(state(cx), Some(plugins::State::Off));

    let asked = tool(
        cx,
        window,
        &view,
        "set_plugin_enabled",
        json!({"plugin_id": "task-markdown", "enabled": true}),
    )
    .unwrap();
    assert_eq!(asked, json!({"approval_shown": true}));
    click(cx, window, "plugin-approve");
    assert_eq!(state(cx), Some(plugins::State::On));
    press(cx, window, "escape");

    let pane = open_chat(cx, window, &view);
    world.call(
        "run_plugin_command",
        json!({"plugin_id": "task-markdown", "command_id": "copy", "task_id": task.id}),
        "コピーしました。",
    );
    say(cx, window, &pane, "h4pk8wrc をコピーして");
    let session = session(cx);
    for _ in 0..400 {
        cx.run_until_parked();
        if cx.update(|cx| !session.read(cx).busy) {
            break;
        }
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(5));
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let (result, error) = world.last_result();
    assert!(!error, "{result}");
    let copied = cx
        .read_from_clipboard()
        .and_then(|item| item.text())
        .unwrap_or_default();
    assert!(copied.contains("h4pk8wrc"), "{copied}");
    assert!(copied.contains("c9vn2xja"), "{copied}");
    let outcome: Value = serde_json::from_str(&result).unwrap();
    assert_eq!(outcome["copied"].as_str(), Some(copied.as_str()));

    tool(
        cx,
        window,
        &view,
        "plugin_folder",
        json!({"action": "remove", "path": path}),
    )
    .unwrap();
    assert_eq!(state(cx), None);
}

#[gpui_kit::test]
fn the_ai_exports_into_a_folder_under_the_dated_name(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    store
        .create_task(None, &TaskDraft::titled("q7xk2mvp"))
        .unwrap();
    start(cx, store);
    let (window, view) = open(cx);
    let dir = tempfile::tempdir().unwrap();
    let out = tool(
        cx,
        window,
        &view,
        "export_data",
        json!({"path": dir.path().display().to_string()}),
    )
    .unwrap();
    let file = dir
        .path()
        .join(format!("malakt-mahoz-{}.zip", malakt_core::view::today()));
    assert_eq!(
        out["path"].as_str(),
        Some(file.display().to_string().as_str())
    );
    assert_eq!(out["tasks"], 1);
    assert!(file.is_file());
}

#[gpui_kit::test]
fn the_ai_narrows_the_list_by_status(cx: &mut TestAppContext) {
    start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let shown = tool(
        cx,
        window,
        &view,
        "set_list_view",
        json!({"status": "in_process"}),
    )
    .unwrap();
    assert_eq!(shown["status"], "in_process");
    let cleared = tool(cx, window, &view, "set_list_view", json!({"status": null})).unwrap();
    assert_eq!(cleared["status"], Value::Null);
}

#[gpui_kit::test]
fn a_bot_with_its_own_picture_is_shown_while_it_works(cx: &mut TestAppContext) {
    let store = Store::open_in_memory().unwrap();
    let bot = store.ai_bots().unwrap().remove(0);
    let world = start(cx, store);
    let (window, view) = open(cx);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("m2xv7qcd.svg");
    std::fs::write(
        &path,
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><rect width="16" height="16" fill="#3366ff"/></svg>"##,
    )
    .unwrap();
    tool(
        cx,
        window,
        &view,
        "set_bot_icon",
        json!({"id": bot.id, "image_path": path.display().to_string()}),
    )
    .unwrap();
    let pane = open_chat(cx, window, &view);
    world.call(
        "import_data",
        json!({"path": dir.path().join("q7xk2mvp.zip").display().to_string()}),
        "取り込みました。",
    );
    say(cx, window, &pane, "吾輩は猫である");
    let session = session(cx);
    assert!(cx.update(|cx| session.read(cx).busy && session.read(cx).pending.is_some()));
    for _ in 0..3 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(350));
        assert!(visible(cx, window, "ai-bot-pick"));
    }
    click(cx, window, "ai-deny");
    assert!(cx.update(|cx| session.read(cx).pending.is_none()));
}

#[gpui_kit::test]
fn the_ai_opens_a_task_in_the_focused_pane_only(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let task = store
        .create_task(None, &TaskDraft::titled("吾輩は猫である"))
        .unwrap();
    start(cx, store);
    let (window, view) = open(cx);
    let id = cx
        .update_window(window, |_, window, cx| {
            view.update(cx, |v, cx| {
                v.split_pane(malakt_core::panes::Dir::Right, window, cx)
            })
        })
        .unwrap();
    ui(cx, window, |_, _| {});
    let child = cx.update(|cx| view.read(cx).children[&id].clone());

    let opened = tool(cx, window, &view, "open_task", json!({"id": task.id})).unwrap();
    assert_eq!(opened["opened"], "吾輩は猫である");
    assert_eq!(
        cx.update(|cx| child.read(cx).panel.clone()),
        Some(task.id.clone())
    );
    assert_eq!(cx.update(|cx| view.read(cx).panel.clone()), None);

    tool(cx, window, &view, "close_task", json!({})).unwrap();
    assert_eq!(cx.update(|cx| child.read(cx).panel.clone()), None);
}

#[gpui_kit::test]
fn the_ai_closes_the_bots_and_shell_windows(cx: &mut TestAppContext) {
    use malakt_mahoz::PaneMode;
    start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let session = session(cx);
    let bots = cx.update(|cx| malakt_mahoz::open_ai_window(PaneMode::ChatWindow, cx).unwrap());
    let shell = cx.update(|cx| malakt_mahoz::open_ai_window(PaneMode::ShellWindow, cx).unwrap());
    cx.update(|cx| {
        let (bots, shell) = (
            malakt_mahoz::ipc::win_ref(bots, cx),
            malakt_mahoz::ipc::win_ref(shell, cx),
        );
        session.update(cx, |s, cx| {
            s.set_chat_window(Some(bots), cx);
            s.put_shell(ai::ShellPlace::Window(shell), None, cx);
        })
    });
    cx.run_until_parked();
    assert_eq!(cx.windows().len(), 3);

    tool(
        cx,
        window,
        &view,
        "set_panels",
        json!({"shell": false, "chat": false}),
    )
    .unwrap();
    cx.run_until_parked();
    cx.update(|cx| {
        assert_eq!(session.read(cx).shell_place, ai::ShellPlace::Closed);
        assert_eq!(session.read(cx).chat_window, None);
    });
    assert_eq!(cx.windows(), vec![window]);
}

#[gpui_kit::test]
fn the_ai_saves_a_second_theme_beside_the_first(cx: &mut TestAppContext) {
    start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    tool(cx, window, &view, "save_theme", json!({"name": "p8rt3wzn"})).unwrap();
    let saved = tool(cx, window, &view, "save_theme", json!({"name": "h6cv2xqa"})).unwrap();
    assert_eq!(saved, json!({"saved": "h6cv2xqa"}));
    let names: Vec<String> = cx.update(|cx| {
        theme::own_presets(cx)
            .unwrap()
            .into_iter()
            .map(|p| p.name)
            .collect()
    });
    assert_eq!(names, ["p8rt3wzn", "h6cv2xqa"]);
}

#[gpui_kit::test]
fn the_ai_hides_the_app_name_and_changes_the_icon(cx: &mut TestAppContext) {
    use malakt_mahoz::app_look;
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);

    world.call(
        "set_appearance",
        json!({"show_app_name": false}),
        "うだこの書。",
    );
    say(cx, window, &pane, "吾輩は猫である。");
    assert_eq!(last_tool(cx), ("見た目を変更".into(), ToolState::Done));
    cx.update(|cx| assert!(app_look::current(cx).hidden));
    let (result, error) = world.last_result();
    assert!(!error, "{result}");
    assert!(result.contains("\"show_app_name\":false"), "{result}");

    world.call(
        "set_app_icon",
        json!({"icon": "rocket", "color": "purple"}),
        "うだこの書。",
    );
    say(cx, window, &pane, "名前はまだ無い。");
    assert_eq!(
        last_tool(cx),
        ("アプリのアイコンを変更".into(), ToolState::Done)
    );
    cx.update(|cx| {
        let look = app_look::current(cx);
        assert_eq!(look.icon.as_deref(), Some("rocket"));
        assert_eq!(look.color.as_deref(), Some("purple"));
    });

    let look = tool(
        cx,
        window,
        &view,
        "set_appearance",
        json!({"show_app_name": true, "app_name": "q7xk2mvp"}),
    )
    .unwrap();
    assert_eq!(look["show_app_name"], true);
    assert_eq!(look["app_name"], "q7xk2mvp");
    assert_eq!(look["app_icon"], "rocket");
    assert_eq!(look["app_icon_color"], "purple");

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("q7xk2mvp.png");
    image::RgbaImage::from_pixel(8, 8, image::Rgba([10, 200, 30, 255]))
        .save(&path)
        .unwrap();
    let icon = tool(
        cx,
        window,
        &view,
        "set_app_icon",
        json!({"image_path": path.display().to_string()}),
    )
    .unwrap();
    assert!(malakt_core::icon::is_custom(
        icon["app_icon"].as_str().unwrap()
    ));
    assert_eq!(icon["app_icon_color"], Value::Null);

    let plain = tool(cx, window, &view, "set_app_icon", json!({"icon": null})).unwrap();
    assert_eq!(plain["app_icon"], Value::Null);
    let named = tool(
        cx,
        window,
        &view,
        "set_appearance",
        json!({"app_name": null}),
    )
    .unwrap();
    assert_eq!(named["app_name"], Value::Null);
    cx.update(|cx| assert_eq!(*app_look::current(cx), app_look::AppLook::default()));
}

#[gpui_kit::test]
fn the_ai_turns_notifications_from_the_browser_on_and_off(cx: &mut TestAppContext) {
    start(cx, Store::open_in_memory().unwrap());
    let before = setting_tool(cx, "get_ai_settings", json!({})).unwrap();
    assert_eq!(before["catch_browser"], false);
    let changed = setting_tool(cx, "set_ai_settings", json!({"catch_browser": true})).unwrap();
    assert_eq!(changed["catch_browser"], true);
    let catcher = cx.update(|cx| malakt_mahoz::catch::shared(cx));
    assert!(cx.update(|cx| catcher.read(cx).browser));
    let changed = setting_tool(cx, "set_ai_settings", json!({"catch_browser": false})).unwrap();
    assert_eq!(changed["catch_browser"], false);
    assert!(!cx.update(|cx| catcher.read(cx).browser));
}

#[gpui_kit::test]
fn the_ai_changes_only_the_asked_columns_of_the_saved_table(cx: &mut TestAppContext) {
    start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let (_, other) = open(cx);
    let args = json!({"columns": [{"column": "due", "width": 200}]});
    tool(cx, window, &view, "set_columns", args).unwrap();
    cx.update(|cx| other.update(cx, |v, cx| v.toggle_column(Column::Assignee, cx)));
    let args = json!({"order": ["updated"]});
    tool(cx, window, &view, "set_columns", args).unwrap();
    let saved = cx.update(|cx| {
        let store = &malakt_mahoz::db::shared(cx).read(cx).store;
        store.setting("table.columns").unwrap().unwrap()
    });
    assert!(saved.starts_with("updated:"), "{saved}");
    for kept in [",due:200,", ",-assignee:"] {
        assert!(saved.contains(kept), "{kept}: {saved}");
    }
}

#[gpui_kit::test]
fn the_ai_filters_the_list_and_the_user_changes_only_the_selected_rows(cx: &mut TestAppContext) {
    let mut seed = Store::open_in_memory().unwrap();
    for (title, category) in [
        ("吾輩は猫", Some("書生")),
        ("名前はまだ無い", None),
        ("どこで生れた", Some("書生")),
        ("薄暗い", None),
    ] {
        let draft = TaskDraft {
            title: title.into(),
            categories: category.map(|c| vec![c.into()]).unwrap_or_default(),
            ..Default::default()
        };
        seed.create_task(None, &draft).unwrap();
    }
    let world = start(cx, seed);
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);
    click(cx, window, "nav-all");

    world.call(
        "set_list_view",
        json!({"category": "書生"}),
        "吾輩はここで始めて人間",
    );
    say(cx, window, &pane, "書生という人間");
    cx.update(|cx| assert_eq!(view.read(cx).visible.len(), 2));

    let shown: Vec<String> = cx.update(|cx| {
        let v = view.read(cx);
        v.visible.iter().map(|&i| v.tasks[i].id.clone()).collect()
    });
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.click_select(&shown[0], false, cx);
            v.click_select(&shown[1], true, cx);
        })
    });
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(view.read(cx).selected_ids(), shown));

    click(cx, window, "bulk-due");
    click_input_press(cx, window, "pick-date-input", "2026/12/24 午後6時", "enter");
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.modal, Modal::None);
        assert_eq!(v.visible.len(), 2);
    });
    let dues: Vec<Option<String>> = tasks(cx).into_iter().map(|t| t.due).collect();
    assert_eq!(dues.iter().flatten().count(), 2, "{dues:?}");
    let mut due_of = |id: &str| store(cx, |s| s.task(id).unwrap().due);
    assert_eq!(due_of(&shown[0]).as_deref(), Some("2026-12-24 18:00"));
    assert_eq!(due_of(&shown[1]).as_deref(), Some("2026-12-24 18:00"));

    world.call(
        "set_list_view",
        json!({"clear_filters": true}),
        "何でも薄暗いじめじめした所で",
    );
    say(cx, window, &pane, "かったから");
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.query.category, None);
        assert_eq!(v.visible.len(), 4);
    });
    let dued = tasks(cx).into_iter().filter(|t| t.due.is_some()).count();
    assert_eq!(dued, 2);
}

#[gpui_kit::test]
fn the_ai_splits_a_task_the_user_renames_one_part_and_undo_goes_back_in_order(
    cx: &mut TestAppContext,
) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);
    click(cx, window, "nav-all");

    world.call(
        "create_task",
        json!({"title": "吾輩は猫", "due": "2026-12-24", "priority": "high"}),
        "しかしその当時は何という考もなかった",
    );
    say(cx, window, &pane, "吾輩は猫である");
    let (parent_text, error) = world.last_result();
    assert!(!error, "{parent_text}");
    let parent: Value = serde_json::from_str(&parent_text).unwrap();
    let parent = parent["id"].as_str().unwrap().to_owned();

    world.call(
        "create_task",
        json!({"title": "名前はまだ無い", "parent_id": parent}),
        "ニャーニャー泣いていた事",
    );
    say(cx, window, &pane, "名前はまだ無い");
    world.call(
        "create_task",
        json!({"title": "どこで生れた", "parent_id": parent}),
        "吾輩はここで始めて人間",
    );
    say(cx, window, &pane, "どこで生れた");
    cx.update(|cx| assert_eq!(view.read(cx).visible.len(), 3));
    let children: Vec<malakt_core::Task> = tasks(cx)
        .into_iter()
        .filter(|t| t.parent_id.as_deref() == Some(parent.as_str()))
        .collect();
    assert_eq!(children.len(), 2);
    let (first, second) = (children[0].id.clone(), children[1].id.clone());
    let title_of = |cx: &mut TestAppContext, id: &str| store(cx, |s| s.task(id).unwrap().title);

    let shown: Vec<String> = cx.update(|cx| {
        let v = view.read(cx);
        v.visible.iter().map(|&i| v.tasks[i].id.clone()).collect()
    });
    let index = shown.iter().position(|id| *id == first).unwrap();
    act(cx, window, |window, cx| {
        view.read(cx).focus.clone().focus(window, cx)
    });
    for _ in 0..=index {
        press(cx, window, "down");
    }
    press(cx, window, "f2");
    input_and_press(cx, window, "名前はまだ", "enter");
    assert_eq!(title_of(cx, &first), "名前はまだ");

    world.call(
        "update_task",
        json!({"id": second, "status": "completed"}),
        "しかもあとで聞くとそれは書生",
    );
    say(cx, window, &pane, "とんと見当がつかぬ");
    let status_of =
        |cx: &mut TestAppContext, id: &str| store(cx, |s| s.task(id).unwrap().status.as_str());
    assert_eq!(status_of(cx, &second), "completed");
    assert_eq!(title_of(cx, &first), "名前はまだ");

    act(cx, window, |window, cx| {
        view.read(cx).focus.clone().focus(window, cx)
    });
    press(cx, window, "secondary-z");
    assert_eq!(
        status_of(cx, &second),
        "needs_action",
        "title={} status={}",
        title_of(cx, &first),
        status_of(cx, &second)
    );
    assert_eq!(title_of(cx, &first), "名前はまだ");

    press(cx, window, "secondary-z");
    assert_eq!(title_of(cx, &first), "名前はまだ無い");
    assert_eq!(status_of(cx, &second), "needs_action");
    assert_eq!(tasks(cx).len(), 3);
}

#[gpui_kit::test]
fn the_ai_sets_workspace_defaults_and_the_hand_added_task_takes_them_into_the_bot_list(
    cx: &mut TestAppContext,
) {
    let mut seed = Store::open_in_memory().unwrap();
    let ws = seed.create_workspace(None, "族であったそ").unwrap().id;
    let person = seed.create_person("q7xk2mvp n3vypxli", false).unwrap().id;
    let world = start(cx, seed);
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);

    world.call(
        "update_workspace_settings",
        json!({"id": ws, "categories": ["書生"], "priority": "high", "due_time": "18:00", "assignee_ids": [person]}),
        "この書生というのは時々我々を捕えて煮て食う",
    );
    say(cx, window, &pane, "この書生というのは時々");
    let saved = store(cx, |s| s.task_defaults(&ws).unwrap());
    assert_eq!(saved.categories, ["書生"]);
    assert_eq!(saved.assignee_ids, std::slice::from_ref(&person));

    world.call("navigate", json!({"to": ws}), "書生という人間中");
    say(cx, window, &pane, "煮て食うという話である");
    cx.update(|cx| assert_eq!(view.read(cx).nav, Nav::Workspace(ws.clone())));

    click(cx, window, "quick-add");
    input_and_press(cx, window, "吾輩は猫", "enter");
    cx.update(|cx| assert_eq!(view.read(cx).visible.len(), 1));
    let added = tasks(cx).remove(0);
    assert_eq!(added.title, "吾輩は猫");
    assert_eq!(added.categories, ["書生"]);
    assert_eq!(added.assignee_ids, std::slice::from_ref(&person));
    assert_eq!(added.priority, 1);

    world.call(
        "list_tasks",
        json!({"query": "吾輩は猫"}),
        "しかしその当時は何という考もなかった",
    );
    say(cx, window, &pane, "吾輩は猫である");
    let (listed, error) = world.last_result();
    assert!(!error, "{listed}");
    assert!(listed.contains(&added.id), "{listed}");
    assert!(listed.contains("書生"), "{listed}");
    assert!(listed.contains(&person), "{listed}");
}

#[gpui_kit::test]
fn the_user_changes_the_density_in_settings_and_the_ai_reads_it_back(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);

    world.call(
        "set_appearance",
        json!({"density": "compact"}),
        "吾輩は猫である",
    );
    say(cx, window, &pane, "ここで始めて人間");
    cx.update(|cx| assert_eq!(theme::density(cx), Density::Compact));

    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.open_appearance(window, cx);
            v.show_appearance_section(malakt_mahoz::state::CustomizeSection::Display, window, cx);
        })
    });
    let roomy = Density::ALL
        .iter()
        .position(|d| *d == Density::Roomy)
        .unwrap();
    click(cx, window, ("density", roomy));
    cx.update(|cx| assert_eq!(theme::density(cx), Density::Roomy));
    press(cx, window, "escape");

    world.call("get_customization", json!({}), "別段恐しいとも思わなかった");
    say(cx, window, &pane, "何という考もなかった");
    let (look, error) = world.last_result();
    assert!(!error, "{look}");
    assert!(look.contains("\"density\":\"roomy\""), "{look}");
    cx.update(|cx| assert_eq!(theme::density(cx), Density::Roomy));
}

#[gpui_kit::test]
fn the_user_rewrites_an_artifact_the_ai_made_and_the_ai_restores_the_version_it_wrote(
    cx: &mut TestAppContext,
) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);

    world.call(
        "create_artifact",
        json!({"title": "q7xk2mvp", "kind": "markdown", "content": "名前はまだ無い"}),
        "吾輩はここで始めて人間",
    );
    say(cx, window, &pane, "吾輩は猫である");
    let (made, error) = world.last_result();
    assert!(!error, "{made}");
    let id = serde_json::from_str::<Value>(&made).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let body_of = |cx: &mut TestAppContext| store(cx, |s| s.artifact(&id).unwrap().body);
    assert_eq!(body_of(cx), "名前はまだ無い");

    cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, cx| {
            let patch = malakt_core::artifact::Patch {
                body: Some("どこで生れた".into()),
                ..Default::default()
            };
            db.store.update_artifact(&id, &patch).unwrap();
            cx.notify();
        })
    });
    assert_eq!(body_of(cx), "どこで生れた");

    world.call(
        "update_artifact",
        json!({"id": id, "content": "薄暗いじめじめ"}),
        "しかもあとで聞くと",
    );
    say(cx, window, &pane, "何でも薄暗い");
    assert_eq!(body_of(cx), "薄暗いじめじめ");

    world.call(
        "list_artifact_versions",
        json!({"id": id}),
        "この書生というのは",
    );
    say(cx, window, &pane, "しかしその当時は何");
    let (versions, error) = world.last_result();
    assert!(!error, "{versions}");
    let listed: Vec<Value> = serde_json::from_str(&versions).unwrap();
    assert_eq!(listed.len(), 3, "{versions}");

    world.call(
        "restore_artifact_version",
        json!({"id": id, "revision": 2}),
        "時々我々を捕えて煮て食う",
    );
    say(cx, window, &pane, "ニャーニャー泣いていた事");
    assert_eq!(body_of(cx), "どこで生れた");
    let (restored, error) = world.last_result();
    assert!(!error && restored.contains("\"restored\":2"), "{restored}");
}

#[gpui_kit::test]
fn a_routine_the_ai_makes_moves_to_the_time_the_user_sets_and_runs_only_then(
    cx: &mut TestAppContext,
) {
    let mut seed = Store::open_in_memory().unwrap();
    let bot = seed.create_ai_bot("h3nd8wzr", "").unwrap();
    let workspace = seed.create_workspace(None, "v2kc9xhp").unwrap().id;
    let world = start(cx, seed);
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);
    let routines = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            db::shared(cx)
                .read(cx)
                .store
                .routines(Some(&workspace))
                .unwrap()
        })
    };

    world.call(
        "create_routine",
        json!({
            "name": "q7xk2mvp",
            "workspace_id": workspace,
            "bot_id": bot.id,
            "schedule": {"unit": "week", "from": "2099-11-30", "time": "15:00"},
            "instruction": "名前はまだ無い",
        }),
        "どこで生れたかとんと見当がつかぬ。",
    );
    say(cx, window, &pane, "吾輩はここで始めて人間というものを見た");
    wait(cx, "何でも薄暗いじめじめした", |s| {
        !s.busy && world.sent.lock().unwrap().len() == 2
    });
    assert_eq!(
        last_tool(cx),
        ("ルーティンを追加: q7xk2mvp".into(), ToolState::Done)
    );
    let made = routines(cx);
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].bot_id, bot.id);
    assert_eq!(made[0].next_at, "2099-11-30 15:00");
    assert!(made[0].enabled);

    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.open_workspace_routines(&workspace, window, cx)
        })
    });
    click(cx, window, ("routine-fold", 0usize));
    assert!(found(cx, window, "routine-name"));
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.close_top_dialog(window, cx))
    });

    let rule = malakt_core::repeat::Rule {
        unit: malakt_core::repeat::Unit::Week,
        every: 1,
        weekdays: Vec::new(),
        from: "2099-11-30".into(),
        time: Some("18:00".into()),
    };
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store
                .update_routine(
                    &made[0].id,
                    &malakt_core::routine::RoutinePatch {
                        name: None,
                        bot_id: None,
                        rule: Some(rule),
                        prompt: None,
                        enabled: None,
                        ..Default::default()
                    },
                    "2099-11-01 00:00",
                )
                .unwrap();
            cx.notify();
        })
    });
    assert_eq!(routines(cx)[0].next_at, "2099-11-30 18:00");

    world.call(
        "list_routines",
        json!({"workspace_id": workspace}),
        "何でも薄暗いじめじめした所で",
    );
    say(cx, window, &pane, "ニャーニャー泣いていた事");
    wait(cx, "何でも薄暗い", |s| {
        !s.busy && world.sent.lock().unwrap().len() >= 4
    });
    let (listed, error) = world.last_result();
    assert!(!error, "{listed}");
    assert!(listed.contains("2099-11-30 18:00"), "{listed}");
    assert!(!listed.contains("2099-11-30 15:00"), "{listed}");

    let quiet = session(cx).update(cx, |s, cx| s.run_routines("2099-11-30 15:00", cx));
    assert_eq!(quiet, 0);
    world
        .replies
        .lock()
        .unwrap()
        .push_back(text_reply("ここで始めて人間というものを見た。"));
    let started = session(cx).update(cx, |s, cx| s.run_routines("2099-11-30 18:00", cx));
    assert_eq!(started, 1);
    wait(cx, "つかぬ何でも薄暗い", |s| {
        s.parallel.len() == 1 && s.parallel[0].done
    });
    let sent = world.sent.lock().unwrap();
    let first = sent.last().unwrap()["messages"][0]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    drop(sent);
    assert!(
        first.starts_with("ルーティン「q7xk2mvp」の時間です"),
        "{first}"
    );
    assert!(first.contains("名前はまだ無い"), "{first}");

    let notices = cx.update(|cx| db::shared(cx).read(cx).store.notices(10).unwrap());
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].headline(), "h3nd8wzr のルーティン「q7xk2mvp」");
    assert!(routines(cx)[0].next_at.as_str() > "2099-11-30 18:00");
}

#[gpui_kit::test]
fn the_ai_moves_only_the_due_of_a_task_the_user_rewrote_and_one_undo_takes_the_due_back(
    cx: &mut TestAppContext,
) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);
    world.call(
        "create_task",
        json!({"title": "h4wz8n", "due": "2099-12-24", "priority": "high"}),
        "しかしその当時は何という考もなかった",
    );
    say(cx, window, &pane, "吾輩は猫である");
    let (made, _) = world.last_result();
    let made: Value = serde_json::from_str(&made).unwrap();
    let id = made["id"].as_str().unwrap().to_owned();

    write_in(cx, &view, |s| {
        let mut draft = malakt_core::TaskDraft::from(&s.task(&id)?);
        draft.title = "v9kd3r".into();
        draft.description = "どこで生れたか".into();
        s.update_task(&id, &draft)
    })
    .unwrap();

    world.call("list_tasks", json!({}), "名前はまだ無い");
    say(cx, window, &pane, "名前はまだ無い");
    let (listed, _) = world.last_result();
    assert!(listed.contains("v9kd3r"), "{listed}");
    assert!(!listed.contains("h4wz8n"), "{listed}");

    world.call(
        "update_task",
        json!({"id": id, "due": "2099-12-31"}),
        "ニャーニャー泣いていた事",
    );
    say(cx, window, &pane, "どこで生れたか");
    let task = |cx: &mut TestAppContext| {
        let task = store(cx, |s| s.task(&id).unwrap());
        (task.title, task.description, task.priority, task.due)
    };
    let with_due = |due: &str| {
        (
            "v9kd3r".to_owned(),
            "どこで生れたか".to_owned(),
            1,
            Some(due.to_owned()),
        )
    };
    assert_eq!(task(cx), with_due("2099-12-31"));

    click(cx, window, "nav-all");
    ui(cx, window, |window, cx| {
        view.read(cx).focus.clone().focus(window, cx)
    });
    press(cx, window, "secondary-z");
    assert_eq!(task(cx), with_due("2099-12-24"));
}

#[gpui_kit::test]
fn the_app_settings_the_ai_changes_are_saved_past_the_open_settings_screen(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("q7xk2mvp.db");
    let folder = dir.path().join("w3nd8kfa");
    start(cx, Store::open(&database).unwrap());
    let (window, view) = open(cx);
    cx.update(|cx| {
        malakt_mahoz::term::shared(cx).update(cx, |terms, cx| {
            let shells = ["m3vd8wpa", "p2hw7ncv", "x9rt4kzd"];
            terms.set_profiles(shells.map(|id| profile(id, "/bin/sh")).to_vec(), cx)
        });
    });
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_appearance(window, cx))
    });
    tool(
        cx,
        window,
        &view,
        "set_app_options",
        json!({
            "tabs_beside": true,
            "download_folder": folder,
            "download_ask": true,
            "download_subfolder": "yyyy/mm",
            "language": "ja",
        }),
    )
    .unwrap();
    setting_tool(
        cx,
        "set_ai_settings",
        json!({"ai_shell": "m3vd8wpa", "acp_shell": "p2hw7ncv", "usage_shell": "x9rt4kzd"}),
    )
    .unwrap();
    ui(cx, window, |window, cx| window.press("escape", cx));
    let mut again = cx.new_app();
    std::mem::forget(again.clone());
    start(&mut again, Store::open(&database).unwrap());
    again.update(|cx| {
        let terms = malakt_mahoz::term::shared(cx).read(cx);
        assert!(terms.tabs_beside);
        assert_eq!(terms.ai_profile.as_deref(), Some("m3vd8wpa"));
        assert_eq!(terms.acp_profile.as_deref(), Some("p2hw7ncv"));
        assert_eq!(terms.usage_profile.as_deref(), Some("x9rt4kzd"));
        let rules = &malakt_mahoz::downloads::shared(cx).read(cx).rules;
        assert_eq!(rules.folder.as_ref(), Some(&folder));
        assert!(rules.ask);
        assert_eq!(rules.subfolder.as_deref(), Some("yyyy/mm"));
        assert_eq!(malakt_mahoz::language::chosen(cx).as_deref(), Some("ja"));
    });
}

#[gpui_kit::test]
fn a_deletion_the_user_denies_stays_and_the_same_ask_allowed_later_is_taken_back_by_undo(
    cx: &mut TestAppContext,
) {
    let mut seed = Store::open_in_memory().unwrap();
    ask_before_deleting(&mut seed);
    let kept = seed
        .create_task(None, &TaskDraft::titled("名前はまだ無い"))
        .unwrap();
    let world = start(cx, seed);
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);
    let session = session(cx);

    world.call(
        "delete_task",
        json!({"id": kept.id}),
        "とんと見当がつかぬ。",
    );
    say(cx, window, &pane, "どこで生れたか");
    let asked = read(cx, |s| s.pending.as_ref().map(|p| p.text.to_string()));
    assert!(asked.is_some_and(|text| text.contains("名前はまだ無い")));
    assert_eq!(tasks(cx).len(), 1);

    click(cx, window, "ai-deny");
    assert_eq!(tasks(cx).len(), 1);
    assert_eq!(last_tool(cx).1, ToolState::Denied);

    world.call("delete_task", json!({"id": kept.id}), "ここで始めて人間");
    say(cx, window, &pane, "めじめした所で");
    click(cx, window, "ai-allow");
    assert!(tasks(cx).is_empty());
    assert_eq!(last_tool(cx).1, ToolState::Done);

    world.call("undo", json!({}), "獰悪な種族");
    say(cx, window, &pane, "どこで生れたか");
    let left: Vec<String> = tasks(cx).into_iter().map(|t| t.title).collect();
    assert_eq!(left, ["名前はまだ無い"]);
    cx.update(|cx| assert!(!session.read(cx).busy));
}

#[gpui_kit::test]
fn an_artifact_the_ai_edits_twice_goes_back_to_its_first_version_and_stays_under_its_task(
    cx: &mut TestAppContext,
) {
    let mut seed = Store::open_in_memory().unwrap();
    let task = seed
        .create_task(None, &TaskDraft::titled("名前はまだ無い"))
        .unwrap();
    let world = start(cx, seed);
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);

    world.call(
        "create_artifact",
        json!({"title": "q7xk2mvp", "kind": "markdown", "content": "吾輩は猫である", "task_id": task.id}),
        "ここで始めて人間",
    );
    say(cx, window, &pane, "どこで生れたか");
    let (made, error) = world.last_result();
    assert!(!error, "{made}");
    let id = serde_json::from_str::<Value>(&made).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let body_of = |cx: &mut TestAppContext| store(cx, |s| s.artifact(&id).unwrap().body);
    let under_task = |cx: &mut TestAppContext| {
        store(cx, |s| s.task_artifacts(&task.id).unwrap())
            .into_iter()
            .map(|a| a.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(body_of(cx), "吾輩は猫である");
    assert_eq!(under_task(cx), std::slice::from_ref(&id));

    world.call(
        "update_artifact",
        json!({"id": id, "content": "どこで生れた"}),
        "とんと見当がつかぬ",
    );
    say(cx, window, &pane, "何でも薄暗い");
    assert_eq!(body_of(cx), "どこで生れた");

    world.call(
        "update_artifact",
        json!({"id": id, "content": "薄暗いじめじめ"}),
        "しかもあとで聞くと",
    );
    say(cx, window, &pane, "ニャーニャー泣いていた事");
    assert_eq!(body_of(cx), "薄暗いじめじめ");

    world.call(
        "restore_artifact_version",
        json!({"id": id, "revision": 1}),
        "この書生というのは",
    );
    say(cx, window, &pane, "しかしその当時は何");
    assert_eq!(body_of(cx), "吾輩は猫である");
    let (restored, error) = world.last_result();
    assert!(!error && restored.contains("\"restored\":1"), "{restored}");

    world.call("open_task", json!({"id": task.id}), "時々我々を捕えて");
    say(cx, window, &pane, "煮て食う");
    cx.update(|cx| assert_eq!(view.read(cx).panel.as_deref(), Some(task.id.as_str())));
    ui(cx, window, |window, _| {
        assert!(window.find(("task-artifact", 0usize)).visible());
        assert!(window.try_find(("task-artifact", 1usize)).is_none());
    });
    assert_eq!(under_task(cx), [id]);
}

#[gpui_kit::test]
fn a_routine_the_user_turns_off_in_the_chat_stops_running_and_its_notices_and_chats_stop(
    cx: &mut TestAppContext,
) {
    let mut seed = Store::open_in_memory().unwrap();
    let bot = seed.create_ai_bot("k7vw2dqz", "").unwrap();
    let workspace = seed.create_workspace(None, "b4jn6tgm").unwrap().id;
    let world = start(cx, seed);
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);
    let routines = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            db::shared(cx)
                .read(cx)
                .store
                .routines(Some(&workspace))
                .unwrap()
        })
    };
    let notices = |cx: &mut TestAppContext| {
        cx.update(|cx| db::shared(cx).read(cx).store.notices(10).unwrap().len())
    };

    world.call(
        "create_routine",
        json!({
            "name": "r8ms5hcl",
            "workspace_id": workspace,
            "bot_id": bot.id,
            "schedule": {"unit": "week", "from": "2099-11-30", "time": "15:00"},
            "instruction": "名前はまだ無い",
        }),
        "どこで生れたかとんと見当がつかぬ。",
    );
    say(cx, window, &pane, "吾輩はここで始めて人間");
    wait(cx, "何でも薄暗いじめじめした", |s| {
        !s.busy && world.sent.lock().unwrap().len() == 2
    });
    let id = routines(cx)[0].id.clone();

    world
        .replies
        .lock()
        .unwrap()
        .push_back(text_reply("ここで始めて人間というものを見た。"));
    let started = session(cx).update(cx, |s, cx| s.run_routines("2099-11-30 15:00", cx));
    assert_eq!(started, 1);
    wait(cx, "つかぬ何でも薄暗い", |s| {
        s.parallel.len() == 1 && s.parallel[0].done
    });
    assert_eq!(notices(cx), 1);

    world.call(
        "update_routine",
        json!({"id": id, "enabled": false}),
        "とんと見当がつかぬ",
    );
    say(cx, window, &pane, "ニャーニャー泣いていた事");
    let (stopped, error) = world.last_result();
    assert!(!error, "{stopped}");
    assert!(!routines(cx)[0].enabled);

    let later = session(cx).update(cx, |s, cx| s.run_routines("2099-12-07 15:00", cx));
    assert_eq!(later, 0);
    cx.run_until_parked();
    assert_eq!(read(cx, |s| s.parallel.len()), 1);
    assert_eq!(notices(cx), 1);
    assert!(!routines(cx)[0].enabled);
}
