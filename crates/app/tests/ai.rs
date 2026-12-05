use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui_kit::test::{TestQueryExt, TestWindowExt};
use gpui_kit::{
    point, px, size, AnyWindowHandle, AppContext, Bounds, Entity, Pixels, Point, ScrollDelta, Size,
    TestAppContext, WindowBounds, WindowOptions,
};
use malakt_ai::forge;
use malakt_ai::keys::{KeyStore, MemoryKeys, Source};
use malakt_ai::shell::{Shell, Spec};
use malakt_ai::{Effort, Provider};
use malakt_core::{Scope, Status, Store, TaskDraft, TaskFilter};
use malakt_mahoz::ai::{
    self, GithubAccount, Item, KeyState, LineKind, RunKind, Session, ShellPlace, ToolState, Watch,
    DEFAULT_WATCH_INSTRUCTION,
};
use malakt_mahoz::{db, AiConfig, AiPane, MainView};
use serde_json::{json, Value};

const CTRL_C_COPIES_SHELL_OUTPUT_ON_EVERY_OS: &str = "ctrl-c";

fn cmd_line(command: &str) -> String {
    format!("{} {command}", Shell::standard().mark())
}

type Request = (String, Vec<(String, String)>, Value);
type Sent = Arc<Mutex<Vec<Request>>>;

struct World {
    keys: Arc<MemoryKeys>,
    warming: Arc<malakt_mahoz::warm::Warming>,
    sent: Sent,
    github: Arc<Mutex<String>>,
    progress: Arc<Mutex<Value>>,
    inline: Arc<Mutex<Value>>,
    forge_watch: Arc<Mutex<Value>>,
    slack: Arc<Mutex<String>>,
    account: Arc<Mutex<Option<String>>>,
    replies: Arc<Mutex<VecDeque<Result<Value, String>>>>,
    written: Arc<Mutex<VecDeque<String>>>,
    fetched: Arc<Mutex<Vec<String>>>,
    cursor_fails: Arc<Mutex<usize>>,
    lists_down: Arc<Mutex<bool>>,
    routes: Arc<Mutex<VecDeque<String>>>,
    routed: Arc<Mutex<Vec<Value>>>,
    files: tempfile::TempDir,
    local: Arc<Mutex<std::collections::HashMap<String, (u16, Value)>>>,
    shows: Arc<Mutex<std::collections::HashMap<String, Value>>>,
    probed: Arc<Mutex<Vec<String>>>,
}

impl World {
    fn serve(&self, url: &str, status: u16, body: Value) {
        self.local
            .lock()
            .unwrap()
            .insert(url.to_owned(), (status, body));
    }

    fn ollama(&self) {
        self.serve(
            "http://127.0.0.1:11434/api/version",
            200,
            json!({"version": "0.13.0"}),
        );
        self.serve(
            "http://127.0.0.1:11434/api/tags",
            200,
            json!({"models": [{"name": "qwen3:8b"}, {"name": "gemma3:4b"}]}),
        );
        let mut shows = self.shows.lock().unwrap();
        shows.insert(
            "qwen3:8b".into(),
            json!({"capabilities": ["completion", "tools", "thinking"],
                   "thinking": {"values": ["low", "medium", "high"]},
                   "model_info": {"general.architecture": "qwen3", "qwen3.context_length": 40960}}),
        );
        shows.insert(
            "gemma3:4b".into(),
            json!({"capabilities": ["completion", "vision"],
                   "model_info": {"general.architecture": "gemma3", "gemma3.context_length": 131072}}),
        );
    }

    fn reply(&self, value: Value) {
        self.replies.lock().unwrap().push_back(Ok(value));
    }

    fn fail(&self, error: &str) {
        self.replies.lock().unwrap().push_back(Err(error.into()));
    }

    fn fail_after(&self, written: &str, error: &str) {
        self.written.lock().unwrap().push_back(written.into());
        self.fail(error);
    }

    fn route(&self, answer: &str) {
        self.routes.lock().unwrap().push_back(answer.into());
    }

    fn sent(&self) -> Vec<Request> {
        self.sent.lock().unwrap().clone()
    }
}

const SLACK_WAIT: Duration = Duration::from_secs(5);

fn start(cx: &mut TestAppContext) -> World {
    start_with(cx, Store::open_in_memory().unwrap())
}

fn start_with(cx: &mut TestAppContext, store: Store) -> World {
    cx.executor().allow_parking();
    let world = World {
        keys: Arc::new(MemoryKeys::default()),
        warming: Arc::default(),
        sent: Sent::default(),
        github: Arc::default(),
        progress: Arc::default(),
        inline: Arc::new(Mutex::new(json!([]))),
        forge_watch: Arc::new(Mutex::new(json!([]))),
        slack: Arc::default(),
        account: Arc::default(),
        replies: Arc::default(),
        written: Arc::default(),
        fetched: Arc::default(),
        cursor_fails: Arc::default(),
        lists_down: Arc::default(),
        routes: Arc::default(),
        routed: Arc::default(),
        files: tempfile::tempdir().unwrap(),
        local: Arc::default(),
        shows: Arc::default(),
        probed: Arc::default(),
    };
    let (local, shows, probed) = (
        world.local.clone(),
        world.shows.clone(),
        world.probed.clone(),
    );
    let (routes, routed) = (world.routes.clone(), world.routed.clone());
    let (sent, replies, fetched) = (
        world.sent.clone(),
        world.replies.clone(),
        world.fetched.clone(),
    );
    let written = world.written.clone();
    let cursor_fails = world.cursor_fails.clone();
    let lists_down = world.lists_down.clone();
    let github = world.github.clone();
    let (progress, inline) = (world.progress.clone(), world.inline.clone());
    let forge_watch = world.forge_watch.clone();
    let slack = world.slack.clone();
    let account = world.account.clone();
    let config = AiConfig {
        keys: world.keys.clone(),
        env: Arc::new(|_| None),
        post: Arc::new(move |url, headers, body, on_text| {
            if url.ends_with("/api/show") {
                let model = body["model"].as_str().unwrap_or_default().to_owned();
                return shows
                    .lock()
                    .unwrap()
                    .get(&model)
                    .cloned()
                    .ok_or_else(|| format!("{model} 煮て食うという話で"));
            }
            if body["system"].to_string().contains("振り分け役") {
                routed.lock().unwrap().push(body.clone());
                let answer = routes.lock().unwrap().pop_front();
                return answer
                    .map(|a| text_reply(&a))
                    .ok_or_else(|| "である吾輩は猫である名前はまだ無いどこで生".into());
            }
            let headers = headers
                .iter()
                .map(|(k, v)| (k.to_string(), v.clone()))
                .collect();
            sent.lock()
                .unwrap()
                .push((url.to_owned(), headers, body.clone()));
            for text in written.lock().unwrap().drain(..) {
                on_text(&text);
            }
            let reply = replies
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| Err("感じがあったばかりである吾輩は猫".into()));
            if let Ok(reply) = &reply {
                for block in reply["content"].as_array().into_iter().flatten() {
                    if let Some(text) = block["text"].as_str() {
                        let chars: Vec<char> = text.chars().collect();
                        for part in chars.chunks(3) {
                            on_text(&part.iter().collect::<String>());
                        }
                    }
                }
            }
            reply
        }),
        get: Arc::new(move |url, headers| {
            fetched.lock().unwrap().push(url.to_owned());
            if let Some(path) = url.strip_prefix("https://api.bitbucket.org/2.0/repositories/ws/r/")
            {
                if !headers.contains(&("authorization", "Basic azp0b2s=".into())) {
                    return Err("401 Unauthorized".into());
                }
                return Ok(match path {
                    "pullrequests/4" => json!({"title": "れは", "state": "OPEN",
                        "author": {"display_name": "Qm9z4S7s"}, "description": "PR の本文"}),
                    _ => json!({"values": [{"user": {"display_name": "Hiuc3lgt"},
                        "created_on": "2026-11-30T01:00:00Z", "content": {"raw": "いいね"}}]}),
                }
                .to_string());
            }
            if url == "https://gitea.com/api/v1/repos/o/r/issues/2" {
                return Ok(json!({"title": "公開の issue", "state": "open",
                    "user": {"login": "pub"}, "body": "と見当がつか"})
                .to_string());
            }
            if url == "https://gitea.com/api/v1/repos/o/r/issues/2/comments" {
                return Ok("[]".into());
            }
            if *lists_down.lock().unwrap()
                && (url.ends_with("/go/v1/models") || url == "https://api.cursor.com/v1/models")
            {
                return Err(format!("{url} に接続できませんでした"));
            }
            if url.ends_with("/go/v1/models") {
                return Ok(json!({"data": [
                    {"id": "glm-5.3", "type": "chat", "recommended_api": "chat-completions",
                     "capabilities": {"reasoning": {"effort": ["low", "high", "max"]}},
                     "api": {"chat-completions": {"base_url": "https://opencode.ai/inference/go/openai/v1"}}},
                ]})
                .to_string());
            }
            if url == "https://g.ij8nrifm.example/v1beta/models?pageSize=1000" {
                return Ok(json!({"models": [
                    {"name": "models/gem-pro", "displayName": "Gem Pro",
                     "supportedGenerationMethods": ["generateContent"]},
                    {"name": "models/gem-embed", "supportedGenerationMethods": ["embedContent"]},
                ]})
                .to_string());
            }
            if url == "https://g.ij8nrifm.example/v1beta/models" {
                return Ok(json!({"data": [{"id": "claude-relay"}]}).to_string());
            }
            if url == "https://api.cursor.com/v1/models" {
                let mut fails = cursor_fails.lock().unwrap();
                if *fails > 0 {
                    *fails -= 1;
                    return Err("q7xk2mvp.example に接続できませんでした".into());
                }
                if !headers.contains(&("authorization", "Basic Y3VyLTE6".into())) {
                    return Err("401 Unauthorized".into());
                }
                return Ok(json!({"items": [
                    {"id": "q7xk2mvp", "displayName": "Q7xk 2mvp",
                     "parameters": [
                        {"id": "effort", "displayName": "Effort",
                         "values": [{"value": "low"}, {"value": "xhigh", "displayName": "Extra High"}]},
                        {"id": "fast", "displayName": "Fast",
                         "values": [{"value": "true"}, {"value": "false"}]}],
                     "variants": [
                        {"params": [{"id": "effort", "value": "low"}, {"id": "fast", "value": "false"}]},
                        {"params": [{"id": "effort", "value": "low"}, {"id": "fast", "value": "true"}]},
                        {"params": [{"id": "effort", "value": "xhigh"}, {"id": "fast", "value": "false"}],
                         "isDefault": true},
                        {"params": [{"id": "effort", "value": "xhigh"}, {"id": "fast", "value": "true"}]}]},
                    {"id": "h3nd8wzr-high", "displayName": "H3nd 8wzr High"},
                    {"id": "h3nd8wzr-xhigh-fast", "displayName": "H3nd 8wzr Extra High Fast"},
                ]})
                .to_string());
            }
            if url == "https://llm.ij8nrifm.example/v1/models" {
                return Ok(
                    json!({"data": [{"id": "relay-small"}, {"id": "relay-large"}]}).to_string(),
                );
            }
            Err(format!("かもあとで {url} を読めません"))
        }),
        probe: Arc::new(move |url, _| {
            probed.lock().unwrap().push(url.to_owned());
            local
                .lock()
                .unwrap()
                .get(url)
                .map(|(status, body)| (*status, body.to_string()))
                .ok_or_else(|| format!("{url} に接続できませんでした"))
        }),
        form: Arc::new(|url, pairs| {
            assert_eq!(url, malakt_ai::chatgpt::TOKEN_URL);
            assert!(pairs.contains(&("grant_type", "refresh_token".into())));
            Ok((
                200,
                json!({"access_token": "at_test", "refresh_token": "rt_next", "expires_in": 3600}),
            ))
        }),
        gh: Arc::new(move |link| {
            let state = github.lock().unwrap().clone();
            Spec::shell(&format!("echo 'fetched {}'{state}", link.url()))
        }),
        forge: Arc::new(|link, login| match link.service {
            forge::Service::Svn => vec![Spec::direct("malakt-mahoz-no-such-program", Vec::new())],
            _ => vec![Spec::shell(&format!(
                "echo 'fetched {} as {}'",
                link.url(),
                login.unwrap_or("-")
            ))],
        }),
        forge_login: Arc::new(|link| match link.service {
            forge::Service::Gitea => Some(Spec::shell(
                r#"echo '[{"name":"cb","url":"https://codeberg.org","default":"false"}]'"#,
            )),
            forge::Service::Bitbucket => Some(Spec::shell("echo username=k; echo password=tok")),
            _ => None,
        }),
        forge_progress: Arc::new(move |link, login| {
            let mut specs = link.watch_commands(login);
            match forge_watch.lock().unwrap().clone() {
                Value::String(s) if s == "missing" => {
                    vec![Spec::direct("malakt-mahoz-no-such-program", Vec::new())]
                }
                Value::Array(outputs) => {
                    for (spec, output) in specs.iter_mut().zip(outputs.iter()) {
                        let display = spec.display.clone();
                        *spec = print_json(output);
                        spec.display = display;
                    }
                    specs
                }
                _ => vec![Spec::shell("exit 1")],
            }
        }),
        slack_wait: SLACK_WAIT,
        slack: Arc::new(move |link| {
            let state = slack.lock().unwrap().clone();
            let echo =
                |json: String, exit: i32| Spec::shell(&format!("echo '{json}'; exit {exit}"));
            let missing = Spec::direct("malakt-mahoz-no-such-program", Vec::new());
            match state.as_str() {
                "missing" => vec![missing],
                "hang" => vec![Spec::shell("sleep 30")],
                "not_authed" => vec![echo(r#"{"ok":false,"error":"not_authed"}"#.into(), 1)],
                "slow" => vec![Spec::shell("sleep 120")],
                _ => vec![
                    missing,
                    echo(
                        format!(
                            r#"{{"ok":true,"messages":[{{"user":"U01","ts":"{}","text":"slack body{state}"}}]}}"#,
                            link.ts
                        ),
                        0,
                    ),
                ],
            }
        }),
        whoami: Arc::new(move |_| match &*account.lock().unwrap() {
            Some(login) => vec![Spec::shell("exit 1"), Spec::shell(&format!("echo {login}"))],
            None => vec![Spec::shell("exit 1")],
        }),
        gh_progress: Arc::new(move |link| {
            let print = print_json;
            let mut specs = malakt_ai::watch::commands(link);
            let value = progress.lock().unwrap().clone();
            match value {
                Value::Null => vec![Spec::shell("exit 1")],
                Value::String(s) if s == "missing" => {
                    vec![Spec::direct("malakt-mahoz-no-such-program", Vec::new())]
                }
                value => {
                    let outputs = [value, inline.lock().unwrap().clone()];
                    for (spec, output) in specs.iter_mut().zip(outputs.iter()) {
                        let display = spec.display.clone();
                        *spec = print(output);
                        spec.display = display;
                    }
                    specs
                }
            }
        }),
        files: world.files.path().to_path_buf(),
        warming: world.warming.clone(),
    };
    cx.update(|cx| malakt_mahoz::init_with(store, config, cx));
    world
}

fn print_json(value: &Value) -> Spec {
    let json = value.to_string();
    Spec::shell(&if cfg!(windows) {
        format!("Write-Output '{json}'")
    } else {
        format!("printf '%s\\n' '{json}'")
    })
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

fn ref_names(cx: &mut TestAppContext, ix: usize) -> Vec<String> {
    match read(cx, |s| s.items[ix].clone()) {
        Item::Refs(refs) => refs
            .iter()
            .map(|r| {
                let kind = match r.kind {
                    ai::RefKind::Task => "タスク",
                    ai::RefKind::Workspace => "ワークスペース",
                    ai::RefKind::Comment => "コメント",
                };
                format!("{kind} {}", r.name)
            })
            .collect(),
        other => panic!("で一番獰悪な種族であった: {other:?}"),
    }
}

fn wide() -> Size<Pixels> {
    size(px(2000.), px(1125.))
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

fn session(cx: &mut TestAppContext) -> Entity<Session> {
    cx.update(|cx| ai::shared(cx))
}

fn handle(cx: &mut TestAppContext, at: malakt_mahoz::ipc::WinRef) -> gpui_kit::AnyWindowHandle {
    cx.update(|cx| malakt_mahoz::ipc::local_window(at, cx))
        .expect("う話であるしかしその当時")
}

fn read<R>(cx: &mut TestAppContext, f: impl FnOnce(&Session) -> R) -> R {
    let session = session(cx);
    cx.update(|cx| f(session.read(cx)))
}

fn wait(cx: &mut TestAppContext, what: &str, f: impl Fn(&Session) -> bool) {
    for _ in 0..1500 {
        cx.run_until_parked();
        if read(cx, &f) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("輩は猫である名前はまだ無: {what}");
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
    if cx.update(|cx| pane.read(cx).settings_open) {
        ui(cx, window, |window, cx| {
            window.click("ai-settings-toggle", cx)
        });
    }
    ui(cx, window, |window, cx| {
        pane.update(cx, |pane, cx| pane.focus_input(window, cx));
        window.input(text, cx);
        window.click("ai-send", cx);
    });
}

fn open_settings(cx: &mut TestAppContext, window: AnyWindowHandle, pane: &Entity<AiPane>) {
    if !cx.update(|cx| pane.read(cx).settings_open) {
        menu(cx, window, 0);
    }
}

fn pick_service(cx: &mut TestAppContext, window: AnyWindowHandle, provider: Provider) {
    let ix = Provider::ALL.iter().position(|p| *p == provider).unwrap();
    ui(cx, window, |window, cx| window.click("ai-service-open", cx));
    ui(cx, window, |window, cx| {
        window.click(("ai-service-row", ix + 1), cx)
    });
}

fn menu(cx: &mut TestAppContext, window: AnyWindowHandle, n: usize) {
    ui(cx, window, |window, cx| window.click("ai-menu", cx));
    ui(cx, window, |window, cx| {
        for _ in 0..=n {
            window.press("down", cx);
        }
        window.press("enter", cx);
    });
}

fn open_shell(cx: &mut TestAppContext, window: AnyWindowHandle) {
    menu(cx, window, 1);
    assert_eq!(read(cx, |s| s.shell_place), ShellPlace::Docked);
}

fn text_reply(text: &str) -> Value {
    json!({"stop_reason": "end_turn", "content": [{"type": "text", "text": text}]})
}

fn tool_reply(id: &str, name: &str, input: Value) -> Value {
    json!({"stop_reason": "tool_use", "content": [
        {"type": "text", "text": "た時ばか"},
        {"type": "tool_use", "id": id, "name": name, "input": input},
    ]})
}

fn all_tasks(cx: &mut TestAppContext) -> Vec<malakt_core::Task> {
    cx.update(|cx| {
        db::shared(cx)
            .read(cx)
            .store
            .tasks(Scope::All, &TaskFilter::default())
            .unwrap()
    })
}

#[gpui_kit::test]
fn nothing_is_sent_without_a_key(cx: &mut TestAppContext) {
    let world = start(cx);
    let (window, view) = open(cx, wide());
    cx.update(|cx| assert!(!view.read(cx).ai_open, "うという話である"));

    let pane = open_chat(cx, window, &view);
    assert_eq!(read(cx, |s| s.key.clone()), KeyState::Missing);
    ui(cx, window, |window, _| {
        assert!(window.find("ai-empty").visible());
        assert!(
            window.try_find("ai-shell").is_none(),
            "る吾輩は猫である名前はま"
        );
    });

    say(cx, window, &pane, "吾輩はここで始");
    ui(cx, window, |window, _| {
        let send = window.find("ai-send");
        assert_eq!(send.disabled(), Some(true));
        assert_eq!(send.description(), Some(ai::UNSENT_NO_KEY));
    });
    assert!(read(cx, |s| s.items.is_empty()));
    ui(cx, window, |window, cx| window.press("enter", cx));
    let items = read(cx, |s| s.items.clone());
    assert_eq!(items[0], Item::User("吾輩はここで始".into()));
    assert!(matches!(&items[1], Item::Error(e) if e.contains("API キーが設定されていません")));
    assert!(!read(cx, |s| s.busy));
    assert!(world.sent().is_empty());
    assert!(world.fetched.lock().unwrap().is_empty());

    let shared = session(cx);
    cx.update(|cx| {
        shared.update(cx, |s, cx| {
            s.key = KeyState::Failed("輩は猫".into());
            cx.notify();
        })
    });
    ui(cx, window, |window, cx| {
        pane.update(cx, |pane, cx| pane.focus_input(window, cx));
        window.input("吾輩は", cx);
    });
    ui(cx, window, |window, _| {
        let send = window.find("ai-send");
        assert_eq!(send.disabled(), Some(true));
        assert_eq!(send.description(), Some(ai::UNSENT_KEY_FAILED));
    });
}

#[gpui_kit::test]
fn the_chat_has_a_scrollbar(cx: &mut TestAppContext) {
    let _world = start(cx);
    let (window, view) = open(cx, wide());
    let _pane = open_chat(cx, window, &view);
    let session = session(cx);
    cx.update(|cx| {
        session.update(cx, |s, cx| {
            for n in 0..60 {
                s.items.push(Item::User(format!("発言 {n}").into()));
            }
            cx.notify();
        })
    });
    ui(cx, window, |_, _| {});
    let mut visual = gpui_kit::VisualTestContext::from_window(window, cx);
    let bar = visual
        .debug_bounds("scrollbar-ai-messages")
        .expect("かぬ何でも薄暗いじめじめした所");
    visual.simulate_event(gpui_kit::ScrollEvent {
        position: bar.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-100_000.))),
        ..Default::default()
    });
    let shown = |cx: &mut TestAppContext, n: usize| {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window
                .try_find(("ai-user", n))
                .is_some_and(|row| row.visible())
        })
        .unwrap()
    };
    assert!(shown(cx, 59), "輩はここで始めて人間とい");
    assert!(!shown(cx, 0));
    let x = bar.right() - px(6.);
    ui(cx, window, |window, cx| {
        window.drag(
            point(x, bar.bottom() - px(12.)),
            point(x, bar.top() - px(400.)),
            cx,
        );
    });
    assert!(shown(cx, 0), "最初の発言まで戻る");
    assert!(!shown(cx, 59));
}

#[gpui_kit::test]
fn the_key_is_saved_to_the_keychain_from_settings(cx: &mut TestAppContext) {
    let world = start(cx);
    let (window, view) = open(cx, wide());
    open_chat(cx, window, &view);

    menu(cx, window, 0);
    ui(cx, window, |window, cx| {
        window.click("ai-key-input", cx);
        window.input("sk-ant-test-12345678", cx);
        window.click("ai-key-save", cx);
    });
    assert_eq!(
        world.keys.get(Provider::Claude).unwrap().as_deref(),
        Some("sk-ant-test-12345678")
    );
    assert_eq!(
        read(cx, |s| s.key.clone()),
        KeyState::Present {
            masked: "••••5678".into(),
            source: Source::Keychain
        }
    );
    ui(cx, window, |window, _| {
        assert!(window.find("ai-key-state").visible());
        assert!(window.try_find("ai-key-input").is_none());
    });
    ui(cx, window, |window, cx| {
        window.click("ai-key-edit", cx);
        window.input("sk-ant-other", cx);
        window.press("escape", cx);
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find("ai-key-input").is_none());
        assert!(window.find("ai-key-state").visible());
    });
    assert_eq!(
        world.keys.get(Provider::Claude).unwrap().as_deref(),
        Some("sk-ant-test-12345678")
    );
    ui(cx, window, |window, cx| {
        window.click("ai-key-edit", cx);
        window.input("sk-ant-next-87654321", cx);
        window.press("enter", cx);
    });
    assert_eq!(
        world.keys.get(Provider::Claude).unwrap().as_deref(),
        Some("sk-ant-next-87654321")
    );
    ui(cx, window, |window, _| {
        assert!(window.try_find("ai-key-input").is_none());
    });
    let leaked = cx.update(|cx| {
        let store = &db::shared(cx).read(cx).store;
        [
            "ai.provider",
            "ai.effort",
            "ai.model.claude",
            "ai.key",
            "ai.key.claude",
        ]
        .iter()
        .filter_map(|k| store.setting(k).unwrap())
        .any(|v| v.contains("sk-ant"))
    });
    assert!(!leaked);

    ui(cx, window, |window, cx| window.click("ai-key-delete", cx));
    assert_eq!(world.keys.get(Provider::Claude).unwrap(), None);
    assert_eq!(read(cx, |s| s.key.clone()), KeyState::Missing);
}

#[gpui_kit::test]
fn the_chatgpt_account_is_used_instead_of_the_api_key(cx: &mut TestAppContext) {
    let world = start(cx);
    world
        .keys
        .set(Provider::OpenAi, "sk-proj-12345678")
        .unwrap();
    let mut account = malakt_ai::chatgpt::Account::for_this_pc();
    account.client_id = Some("oaiapp_app_test".into());
    account.email = Some("qm9z4s7s@ij8nrifm.example".into());
    account.refresh_token = Some("rt_test".into());
    account.save(&*world.keys).unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    menu(cx, window, 0);
    pick_service(cx, window, Provider::OpenAi);
    wait(cx, "ものを見たしかも", |s| {
        s.key != KeyState::Unknown
    });
    assert_eq!(
        read(cx, |s| s.key.clone()),
        KeyState::Present {
            masked: "qm9z4s7s@ij8nrifm.example".into(),
            source: Source::ChatGpt
        }
    );
    ui(cx, window, |window, _| {
        assert!(window.find("ai-chatgpt-state").visible());
        assert!(window.find("ai-chatgpt-sign-out").visible());
        assert!(window.try_find("ai-key-state").is_none());
        assert!(window.try_find("ai-chatgpt-sign-in").is_none());
    });

    world.reply(json!({"status": "completed", "output": [
        {"type": "function_call", "call_id": "c1", "namespace": "malakt",
         "name": "list_workspaces", "arguments": "{}"},
    ]}));
    world.reply(json!({"status": "completed", "output": [
        {"type": "message", "content": [{"type": "output_text", "text": "は記憶して"}]},
    ]}));
    say(cx, window, &pane, "ワークスペースは？");
    wait(cx, "かしその当", |s| !s.busy);
    let sent = world.sent();
    assert_eq!(sent.len(), 2);
    let (url, headers, body) = &sent[0];
    assert_eq!(url, malakt_ai::chatgpt::RESPONSES_URL);
    assert!(headers.contains(&("authorization".into(), "Bearer at_test".into())));
    assert!(!headers.iter().any(|(_, v)| v.contains("sk-proj")));
    assert_eq!(body["stream"], true);
    assert_eq!(body["store"], false);
    assert_eq!(body["tools"][0]["type"], "namespace");
    let input = sent[1].2["input"].as_array().unwrap().clone();
    assert!(input.iter().any(|i| i["type"] == "function_call_output"));
    assert_eq!(
        read(cx, |s| s.items.last().cloned()),
        Some(Item::Assistant("は記憶して".into()))
    );
    let saved = malakt_ai::chatgpt::Account::load(&*world.keys)
        .unwrap()
        .unwrap();
    assert_eq!(saved.refresh_token.as_deref(), Some("rt_next"));

    open_settings(cx, window, &pane);
    ui(cx, window, |window, cx| {
        window.click("ai-chatgpt-sign-out", cx)
    });
    wait(cx, "しかもあとで聞く", |s| {
        matches!(
            s.key,
            KeyState::Present {
                source: Source::Keychain,
                ..
            }
        )
    });
    assert!(!malakt_ai::chatgpt::Account::load(&*world.keys)
        .unwrap()
        .unwrap()
        .signed_in());
    ui(cx, window, |window, _| {
        assert!(window.find("ai-chatgpt-sign-in").visible());
        assert!(window.find("ai-chatgpt-error").visible());
        assert!(window.find("ai-key-state").visible());
    });
}

#[gpui_kit::test]
fn the_ai_creates_a_task_and_the_list_updates(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "sk-ant-1").unwrap();
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    let pane = open_chat(cx, window, &view);

    world.reply(tool_reply(
        "toolu_1",
        "create_task",
        json!({"title": "たそうだこ", "due": "2026-12-01", "priority": "high"}),
    ));
    world.reply(text_reply("たそうだこの書生というのは時。"));
    say(cx, window, &pane, "たそうだこの書生と 12/1 期限で");

    let tasks = all_tasks(cx);
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].title, "たそうだこ");
    assert_eq!(tasks[0].due.as_deref(), Some("2026-12-01"));
    cx.update(|cx| assert_eq!(view.read(cx).visible.len(), 1, "一番獰悪な"));

    let items = read(cx, |s| s.items.clone());
    assert_eq!(
        items,
        vec![
            Item::User("たそうだこの書生と 12/1 期限で".into()),
            Item::Assistant("た時ばか".into()),
            Item::Tool {
                summary: "タスクを作成: たそうだこ".into(),
                state: ToolState::Done
            },
            Item::Assistant("たそうだこの書生というのは時。".into()),
        ]
    );
    ui(cx, window, |window, cx| {
        assert!(window.find(("ai-tools", 2usize)).visible());
        assert!(window.try_find(("ai-tool", 2usize)).is_none());
        assert!(window.try_find(("ai-tools-time", 2usize)).is_none());
        window.click(("ai-tools", 2usize), cx);
    });
    ui(cx, window, |window, _| {
        assert!(window.find(("ai-tool", 2usize)).visible());
    });

    let sent = world.sent();
    assert_eq!(sent.len(), 2);
    let (url, headers, first) = &sent[0];
    assert_eq!(url, "https://api.anthropic.com/v1/messages");
    assert!(headers.contains(&("x-api-key".into(), "sk-ant-1".into())));
    assert_eq!(first["model"], "claude-opus-5-5");
    assert!(first.get("output_config").is_none(), "effort かぬ何でも薄");
    let first_message = first["messages"][0]["content"][0]["text"].as_str().unwrap();
    assert!(first_message.contains("すべてのタスク"), "{first_message}");
    assert!(!first["system"][0]["text"]
        .as_str()
        .unwrap()
        .contains("すべてのタスク"));
    assert!(first["tools"].as_array().unwrap().len() >= 10);
    let hour = json!({"type": "ephemeral", "ttl": "1h"});
    assert_eq!(
        first["tools"].as_array().unwrap().last().unwrap()["cache_control"],
        hour
    );
    assert_eq!(first["system"][0]["cache_control"], hour);
    assert_eq!(first["messages"][0]["content"][0]["cache_control"], hour);
    let messages = sent[1].2["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 3);
    assert_eq!(messages[1]["content"][1]["id"], "toolu_1");
    assert_eq!(messages[2]["content"][0]["tool_use_id"], "toolu_1");
    assert_eq!(messages[2]["content"][0]["is_error"], false);
    assert!(messages[2]["content"][0]["content"]
        .as_str()
        .unwrap()
        .contains("たそうだこ"));
}

#[gpui_kit::test]
fn a_reply_cut_at_the_length_limit_continues_by_itself(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "sk-ant-1").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);

    world.reply(json!({"stop_reason": "max_tokens", "content": [
        {"type": "text", "text": "う人間中で一番"},
    ]}));
    world.reply(json!({"stop_reason": "max_tokens", "content": [
        {"type": "text", "text": "獰悪な種。"},
        {"type": "tool_use", "id": "toolu_cut", "name": "create_task", "input": {}},
    ]}));
    world.reply(tool_reply(
        "toolu_1",
        "create_task",
        json!({"title": "たそうだこ"}),
    ));
    world.reply(text_reply("作りました。"));
    say(cx, window, &pane, "考もなかったから別段恐ろ");

    let tasks = all_tasks(cx);
    assert_eq!(tasks.len(), 1, "当がつかぬ何でも薄暗いじめ");
    assert_eq!(tasks[0].title, "たそうだこ");
    let items = read(cx, |s| s.items.clone());
    assert_eq!(
        items,
        vec![
            Item::User("考もなかったから別段恐ろ".into()),
            Item::Assistant("う人間中で一番獰悪な種。".into()),
            Item::Assistant("た時ばか".into()),
            Item::Tool {
                summary: "タスクを作成: たそうだこ".into(),
                state: ToolState::Done
            },
            Item::Assistant("作りました。".into()),
        ]
    );

    let sent = world.sent();
    assert_eq!(sent.len(), 4);
    assert_eq!(sent[0].2["max_tokens"], 128_000);
    assert_eq!(sent[0].2["stream"], true);
    let messages = sent[1].2["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 3);
    assert_eq!(messages[1]["role"], "assistant");
    assert_eq!(messages[1]["content"][0]["text"], "う人間中で一番");
    assert_eq!(messages[2]["role"], "user");
    assert!(messages[2]["content"]
        .to_string()
        .contains("切れたところから続けて"));
    assert!(!sent[2].2["messages"].to_string().contains("toolu_cut"));
}

#[gpui_kit::test]
fn a_refused_max_tokens_is_sent_again_with_the_limit_of_the_model(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "sk-ant-1").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    let shared = session(cx);
    cx.update(|cx| shared.update(cx, |s, cx| s.set_model("claude-haiku-4-5", cx)));

    world.fail("サーバーがエラーを返しました（400）。max_tokens: 128000 > 64000, which is the maximum allowed number of output tokens for claude-haiku-4-5");
    world.reply(text_reply("泣いていた。"));
    say(cx, window, &pane, "泣いていた");

    let items = read(cx, |s| s.items.clone());
    assert_eq!(items.last(), Some(&Item::Assistant("泣いていた。".into())));
    let sent = world.sent();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0].2["max_tokens"], 128_000);
    assert_eq!(sent[1].2["max_tokens"], 64_000);
}

#[gpui_kit::test]
fn deleting_asks_first(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let task = store
        .create_task(
            None,
            &malakt_core::TaskDraft {
                title: "消さないで".into(),
                ..Default::default()
            },
        )
        .unwrap();
    let world = start_with(cx, store);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);

    world.reply(tool_reply("t1", "delete_task", json!({"id": task.id})));
    world.reply(text_reply("は時々我々を捕えて。"));
    say(cx, window, &pane, "ャーニャー");
    let asked = read(cx, |s| {
        s.pending.as_ref().map(|p| (p.text.clone(), p.shell))
    });
    let (text, shell) = asked.expect("であったそ");
    assert!(text.contains("消さないで"));
    assert!(!shell);
    assert_eq!(all_tasks(cx).len(), 1, "う話であるしかしそ");
    assert_eq!(world.sent().len(), 1);

    ui(cx, window, |window, cx| window.click("ai-deny", cx));
    assert_eq!(all_tasks(cx).len(), 1);
    let items = read(cx, |s| s.items.clone());
    assert!(items.contains(&Item::Tool {
        summary: "タスクを削除".into(),
        state: ToolState::Denied
    }));
    let result = &world.sent()[1].2["messages"][2]["content"][0];
    assert_eq!(result["is_error"], true);
    assert_eq!(result["content"], "ユーザーが拒否しました");

    world.reply(tool_reply("t2", "delete_task", json!({"id": task.id})));
    world.reply(text_reply("削除しました。"));
    say(cx, window, &pane, "めじめした所で");
    ui(cx, window, |window, cx| window.click("ai-allow", cx));
    assert!(all_tasks(cx).is_empty());
    assert!(!read(cx, |s| s.busy));

    let mut tasks = Vec::new();
    for title in ["a", "b"] {
        let made = cx.update(|cx| {
            db::shared(cx).update(cx, |db, _| {
                db.store
                    .create_task(
                        None,
                        &TaskDraft {
                            title: title.into(),
                            ..Default::default()
                        },
                    )
                    .unwrap()
            })
        });
        tasks.push(made.id);
    }
    world.reply(tool_reply("t3", "delete_task", json!({"id": tasks[0]})));
    world.reply(tool_reply("t4", "delete_task", json!({"id": tasks[1]})));
    world.reply(text_reply("2 つ削除しました。"));
    say(cx, window, &pane, "a と b は時々我");
    ui(cx, window, |window, cx| window.click("ai-allow-always", cx));
    assert!(all_tasks(cx).is_empty(), "2 た時ばかりは何だかフワ");
    assert!(read(cx, |s| s.pending.is_none()));
    assert_eq!(
        read(cx, |s| s.allowed.clone()),
        vec!["delete_task".to_owned()]
    );
}

#[gpui_kit::test]
fn shell_commands_run_after_confirmation(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    open_shell(cx, window);

    world.reply(tool_reply(
        "t1",
        "run_shell",
        json!({"command": "echo hello-shell"}),
    ));
    world.reply(text_reply("ていた事だ。"));
    say(cx, window, &pane, "echo して");
    let pending = read(cx, |s| {
        s.pending.as_ref().map(|p| (p.text.clone(), p.shell))
    });
    let (text, shell) = pending.expect("であったそ");
    assert!(text.contains("echo hello-shell"));
    assert!(shell);
    assert!(read(cx, |s| s.shell.is_empty()), "られてぷうわりと浮");

    ui(cx, window, |window, cx| window.click("ai-allow", cx));
    wait(cx, "じめした所でニャーニャー泣い", |s| {
        !s.busy
    });
    let lines = read(cx, |s| s.shell.clone());
    assert_eq!(lines[0].kind, LineKind::Command);
    assert_eq!(lines[0].text, cmd_line("echo hello-shell"));
    assert!(lines
        .iter()
        .any(|l| l.kind == LineKind::Out && l.text.trim() == "hello-shell"));
    ui(cx, window, |window, _| {
        assert!(window.find(("ai-shell-line", 0usize)).visible());
    });
    let result = world.sent()[1].2["messages"][2]["content"][0]["content"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(result.contains("終了コード: 0"));
    assert!(result.contains("hello-shell"));

    world.reply(tool_reply(
        "t2",
        "run_shell",
        json!({"command": "echo second"}),
    ));
    world.reply(tool_reply(
        "t3",
        "run_shell",
        json!({"command": "echo third"}),
    ));
    world.reply(text_reply("時ばか。"));
    say(cx, window, &pane, "もう 2 回");
    ui(cx, window, |window, cx| window.click("ai-allow-always", cx));
    wait(cx, "2 いうのは時々", |s| !s.busy);
    let lines = read(cx, |s| s.shell.clone());
    assert!(lines.iter().any(|l| l.text == cmd_line("echo third")));
    assert!(read(cx, |s| s.pending.is_none()));
    ui(cx, window, |window, cx| window.click("ai-new-chat", cx));
    assert!(read(cx, |s| s.allowed.is_empty()));
    assert!(read(cx, |s| s.items.is_empty()));
}

#[gpui_kit::test]
fn the_ai_terminal_opens_only_when_asked(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    assert_eq!(read(cx, |s| s.shell_place), ShellPlace::Closed);
    ui(cx, window, |window, _| {
        assert!(
            window.try_find("ai-shell").is_none(),
            "書生という人間中で一番"
        );
    });

    world.reply(tool_reply(
        "t1",
        "run_shell",
        json!({"command": "echo hidden-run"}),
    ));
    world.reply(text_reply("ていた事だ。"));
    say(cx, window, &pane, "echo して");
    ui(cx, window, |window, cx| window.click("ai-allow", cx));
    wait(cx, "じめした所でニャーニャー泣い", |s| {
        !s.busy
    });
    assert!(read(cx, |s| s.shell.iter().any(|l| l.kind
        == LineKind::Out
        && l.text.trim() == "hidden-run")));
    assert_eq!(read(cx, |s| s.shell_place), ShellPlace::Closed);
    let at = read(cx, |s| {
        s.items
            .iter()
            .position(|item| matches!(item, Item::Tool { .. }))
            .expect("ツールの行がある")
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find("ai-shell").is_none());
        assert!(window.try_find("term-tab-ai").is_none());
        assert!(window.find(("ai-tools-shell", at)).visible());
    });
    ui(cx, window, |window, cx| {
        window.click(("ai-tools-shell", at), cx)
    });
    assert_eq!(read(cx, |s| s.shell_place), ShellPlace::Docked);
    let shown = cx.update(|cx| {
        let terms = malakt_mahoz::term::shared(cx).read(cx);
        (terms.ai_shown, terms.active)
    });
    assert_eq!(shown, (true, None));
    ui(cx, window, |window, _| {
        assert!(window.find("ai-shell").visible());
        assert!(window.find("term-tab-ai").visible());
        assert!(window.find(("ai-shell-line", 0usize)).visible());
        assert!(
            window.try_find(("ai-tool", at)).is_none(),
            "掌に載せられてぷうわ"
        );
    });
    let saved: Value = serde_json::from_str(&setting(cx, "ai.ui").unwrap()).unwrap();
    assert_eq!(
        (&saved["v"], &saved["shell"]),
        (&json!(2), &json!("docked"))
    );
}

fn shell_at_startup(cx: &mut TestAppContext, saved: &str, place: ShellPlace) {
    let mut store = Store::open_in_memory().unwrap();
    store.set_setting("ai.ui", Some(saved)).unwrap();
    start_with(cx, store);
    let (window, _view) = open(cx, wide());
    cx.run_until_parked();
    assert_eq!(read(cx, |s| s.shell_place), place, "{saved}");
    ui(cx, window, |window, _| {
        assert_eq!(
            window.try_find("ai-shell").is_some(),
            place == ShellPlace::Docked,
            "{saved}"
        );
    });
    assert_eq!(setting(cx, "ai.ui").as_deref(), Some(saved));
}

#[gpui_kit::test]
fn a_shell_left_open_by_an_older_version_starts_closed(cx: &mut TestAppContext) {
    shell_at_startup(
        cx,
        r#"{"open":true,"chat":"docked","shell":"docked"}"#,
        ShellPlace::Closed,
    );
}

#[gpui_kit::test]
fn a_shell_opened_by_the_user_comes_back_open(cx: &mut TestAppContext) {
    shell_at_startup(
        cx,
        r#"{"v":2,"open":true,"chat":"docked","shell":"docked"}"#,
        ShellPlace::Docked,
    );
}

#[gpui_kit::test]
fn a_closed_shell_stays_closed(cx: &mut TestAppContext) {
    shell_at_startup(
        cx,
        r#"{"v":2,"open":true,"chat":"docked","shell":"closed"}"#,
        ShellPlace::Closed,
    );
}

#[gpui_kit::test]
fn the_shell_refuses_work_for_an_agent_cli(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);

    world.reply(tool_reply(
        "t1",
        "run_shell",
        json!({"command": "claude -p --model sonnet --effort xhigh 'issue を調べて'"}),
    ));
    world.reply(text_reply("た時ばかりは。"));
    say(cx, window, &pane, "claude で調べて");
    wait(cx, "聞くとそれは書生と", |s| !s.busy);
    assert!(read(cx, |s| s.pending.is_none()), "ワした感じが");
    assert!(read(cx, |s| s.shell.is_empty()), "も薄暗いじめじめし");
    let result = world.sent()[1].2["messages"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .find_map(|m| m["content"][0]["content"].as_str().map(str::to_owned))
        .unwrap();
    assert!(result.contains("run_agents の jobs"), "{result}");
    assert!(result.contains("agent は claude"), "{result}");
}

#[gpui_kit::test]
fn ctrl_c_kills_the_running_command(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    open_shell(cx, window);

    let command = if cfg!(windows) {
        "ping -n 120 127.0.0.1"
    } else {
        "sleep 120"
    };
    world.reply(tool_reply("t1", "run_shell", json!({"command": command})));
    say(cx, window, &pane, "待って");
    ui(cx, window, |window, cx| window.click("ai-allow", cx));
    wait(cx, "暗いじめじめした所", |s| s.command_running());

    let started = std::time::Instant::now();
    ui(cx, window, |window, cx| {
        assert!(window.find("ai-shell-kill").visible());
        window.click("ai-shell", cx);
        window.press("ctrl-c", cx);
    });
    wait(cx, "に載せ", |s| !s.busy && !s.command_running());
    assert!(started.elapsed() < Duration::from_secs(30));
    let lines = read(cx, |s| s.shell.clone());
    assert!(lines.iter().any(|l| l.text == "強制終了しました"));
    let items = read(cx, |s| s.items.clone());
    assert_eq!(items.last(), Some(&Item::Notice("中止しました。".into())));
    assert!(items.contains(&Item::Tool {
        summary: format!("コマンドを実行: {command}").into(),
        state: ToolState::Failed("中止しました".into())
    }));
    assert_eq!(world.sent().len(), 1, "とんと見当が AI うだこの書");

    world.reply(text_reply("のを見た。"));
    say(cx, window, &pane, "もういいよ");
    let messages = world.sent()[1].2["messages"].as_array().unwrap().clone();
    assert_eq!(messages[2]["content"][0]["tool_use_id"], "t1");
    assert_eq!(messages[2]["content"][0]["is_error"], true);
    assert!(messages[3]["content"][0]["text"]
        .as_str()
        .unwrap()
        .starts_with("もういいよ\n\n（アプリからの補足）"));
}

#[gpui_kit::test]
fn the_stop_button_cancels_a_pending_confirmation(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    world.reply(tool_reply(
        "t1",
        "run_shell",
        json!({"command": "echo never"}),
    ));
    say(cx, window, &pane, "実行して");
    assert!(read(cx, |s| s.pending.is_some()));
    ui(cx, window, |window, cx| window.click("ai-stop", cx));
    assert!(read(cx, |s| !s.busy && s.pending.is_none()));
    assert!(read(cx, |s| s.shell.is_empty()), "時ばかりは何だかフワフ");
}

#[gpui_kit::test]
fn the_github_account_is_read_from_gh(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    open_settings(cx, window, &pane);
    ui(cx, window, |window, cx| {
        window.scroll(
            "ai-key-state",
            ScrollDelta::Pixels(point(px(0.), px(-3000.))),
            cx,
        )
    });

    ui(cx, window, |window, cx| window.click("ai-github-read", cx));
    wait(cx, "である吾輩は猫である名", |s| {
        *s.github() == GithubAccount::Missing
    });
    ui(cx, window, |window, _| {
        assert!(window.find("ai-github-account").visible());
    });

    *world.account.lock().unwrap() = Some("cse85tc2".into());
    ui(cx, window, |window, cx| window.click("ai-github-read", cx));
    wait(cx, "である吾輩は猫である名", |s| {
        *s.github() == GithubAccount::Login("cse85tc2".into())
    });
    assert_eq!(read(cx, |s| s.shell.len()), 0);

    world.reply(text_reply("はい"));
    say(cx, window, &pane, "自分のレビュー待ちは？");
    wait(cx, "かしその当", |s| !s.busy);
    let body = world.sent()[0].2.to_string();
    assert!(body.contains("ユーザーの GitHub アカウントは cse85tc2 です"));
}

#[gpui_kit::test]
fn github_links_are_fetched_before_sending(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);

    world.reply(text_reply("という考も。"));
    say(
        cx,
        window,
        &pane,
        "https://github.com/o/r/issues/3 をタスクにして",
    );
    wait(cx, "かったただ", |s| !s.busy);
    let lines = read(cx, |s| s.shell.clone());
    assert_eq!(
        lines[0].text,
        cmd_line("echo 'fetched https://github.com/o/r/issues/3'")
    );
    let sent = world.sent();
    let message = sent[0].2["messages"][0]["content"][0]["text"]
        .as_str()
        .unwrap();
    assert!(message.starts_with("https://github.com/o/r/issues/3 をタスクにして"));
    assert!(message.contains("[https://github.com/o/r/issues/3 の中身]"));
    assert!(message.contains("fetched https://github.com/o/r/issues/3"));
    assert_eq!(
        read(cx, |s| s.items[0].clone()),
        Item::User("https://github.com/o/r/issues/3 をタスクにして".into())
    );

    world.reply(tool_reply(
        "t1",
        "github_fetch",
        json!({"url": "https://github.com/o/r/pull/4"}),
    ));
    world.reply(text_reply("PR 吾輩はここで。"));
    say(cx, window, &pane, "恐ろし PR だかフ");
    wait(cx, "かったただ", |s| !s.busy);
    assert!(read(cx, |s| s.pending.is_none()));
    let result = world.sent()[2].2["messages"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()["content"][0]["content"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(result.contains("fetched https://github.com/o/r/pull/4"));
}

#[gpui_kit::test]
fn other_git_host_links_are_fetched_with_their_own_login(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);

    world.reply(text_reply("という考も。"));
    say(
        cx,
        window,
        &pane,
        "https://gitlab.com/g/p/-/merge_requests/2 と https://codeberg.org/o/r/issues/5 と \
         https://gitea.com/o/r/issues/2 と https://bitbucket.org/ws/r/pull-requests/4 を見て",
    );
    wait(cx, "かったただ", |s| !s.busy);
    let sent = world.sent();
    let message = sent[0].2["messages"][0]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        message.contains("fetched https://gitlab.com/g/p/-/merge_requests/2 as -"),
        "{message}"
    );
    assert!(message.contains("fetched https://codeberg.org/o/r/issues/5 as cb"));
    assert!(message.contains("title: 公開の issue\nstate: open\nauthor: pub\n\nと見当がつか"));
    assert!(message.contains(
        "title: れは\nstate: OPEN\nauthor: Qm9z4S7s\n\nPR の本文\n\n--- Hiuc3lgt (2026-11-30T01:00:00Z)\nいいね"
    ));
    let lines = read(cx, |s| s.shell.clone());
    assert!(lines.iter().all(|l| !l.text.contains("tok")));
    assert!(lines.iter().any(|l| l
        .text
        .contains("git の認証情報で Bitbucket の API を読みます")));

    world.reply(tool_reply(
        "t1",
        "repo_fetch",
        json!({"url": "svn://svn.ij8nrifm.example/repo/trunk/a.c"}),
    ));
    world.reply(text_reply("読めませんでした。"));
    say(cx, window, &pane, "svn である名前はまだ");
    wait(cx, "かったただ", |s| !s.busy);
    assert!(read(cx, |s| s.pending.is_none()));
    let result = world.sent()[2].2["messages"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()["content"][0]
        .clone();
    assert!(
        result
            .to_string()
            .contains("svn コマンドが見つかりませんでした"),
        "{result}"
    );
}

#[gpui_kit::test]
fn slack_links_are_fetched_before_sending(cx: &mut TestAppContext) {
    const URL: &str = "https://v45vilpg.slack.com/archives/C0123ABCD/p1700000000123456";
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);

    world.reply(text_reply("という考も。"));
    say(cx, window, &pane, &format!("{URL} をタスクにして"));
    wait(cx, "かったただ", |s| !s.busy);
    let sent = world.sent();
    let message = sent[0].2["messages"][0]["content"][0]["text"]
        .as_str()
        .unwrap();
    assert!(
        message.contains(&format!("[{URL} の中身]\nU01 ")),
        "{message}"
    );
    assert!(message.contains(":\nslack body"), "{message}");
    assert!(
        !message.contains("\"ok\""),
        "JSON ものを見たしかもあ: {message}"
    );
    assert!(read(cx, |s| !s
        .items
        .iter()
        .any(|i| matches!(i, Item::Error(_)))));

    world.reply(tool_reply(
        "t1",
        "slack_fetch",
        json!({"url": "https://v45vilpg.slack.com/archives/C0123ABCD/p1700000111000200?thread_ts=1700000000.123456&cid=C0123ABCD"}),
    ));
    world.reply(text_reply("時は何という考も。"));
    say(cx, window, &pane, "た感じがあ");
    wait(cx, "かったただ", |s| !s.busy);
    assert!(read(cx, |s| s.pending.is_none()));
    let result = world.sent()[2].2["messages"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()["content"][0]["content"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(result.contains("slack body"), "{result}");

    world.reply(tool_reply(
        "t2",
        "slack_fetch",
        json!({"url": "https://evil.example/archives/C0123ABCD/p1700000000123456"}),
    ));
    world.reply(text_reply("読めませんでした。"));
    let before = read(cx, |s| s.shell.len());
    say(cx, window, &pane, "これも");
    wait(cx, "かったただ", |s| !s.busy);
    assert_eq!(read(cx, |s| s.shell.len()), before);
}

#[gpui_kit::test]
fn a_request_stopped_while_reading_a_link_stays_in_the_conversation(cx: &mut TestAppContext) {
    const URL: &str = "https://v45vilpg.slack.com/archives/C0123ABCD/p1700000000123456";
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);

    *world.slack.lock().unwrap() = "slow".into();
    say(cx, window, &pane, &format!("{URL} をタスクにして"));
    wait(cx, "Slack がつかぬ何で", |s| s.command_running());
    std::thread::sleep(Duration::from_millis(1100));
    ui(cx, window, |window, cx| window.click("ai-stop", cx));
    wait(cx, "に載せ", |s| !s.busy && !s.command_running());
    assert!(world.sent().is_empty(), "ー泣いていた AI 浮いた時ばかり");
    let notice = read(cx, |s| s.items.last().cloned());
    let Some(Item::Notice(notice)) = notice else {
        panic!("れたかとんと見当がつかぬ: {notice:?}");
    };
    let elapsed = notice.strip_prefix("中止しました・").unwrap_or_default();
    assert!(elapsed.ends_with('秒'), "のを見たしかも: {notice}");
    let at = read(cx, |s| s.items.len()) - 1;
    ui(cx, window, |window, _| {
        assert!(window.find(("ai-notice-elapsed", at)).visible());
    });

    world.slack.lock().unwrap().clear();
    world.reply(text_reply("られてぷうわりと浮い。"));
    say(cx, window, &pane, "猫である名前はまだ？");
    wait(cx, "かったただ", |s| !s.busy);
    let sent = world.sent();
    let messages = sent[0].2["messages"].to_string();
    assert!(
        messages.contains(&format!("{URL} をタスクにして")),
        "番獰悪な種族であったそ: {messages}"
    );
    assert!(
        messages.contains("実行を途中で止めました"),
        "なかったから AI いうのは: {messages}"
    );

    world.reply(text_reply("はい。"));
    say(cx, window, &pane, "を捕えて煮て食");
    wait(cx, "かったただ", |s| !s.busy);
    let messages = world.sent()[1].2["messages"].to_string();
    assert_eq!(messages.matches("実行を途中で止めました").count(), 1);
}

#[gpui_kit::test]
fn provider_model_and_effort_are_chosen_in_settings(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    world.keys.set(Provider::OpenCodeGo, "oc_sk_1").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    menu(cx, window, 0);

    ui(cx, window, |window, cx| window.click("ai-model-open", cx));
    ui(cx, window, |window, cx| {
        window.click(("ai-model", 2usize), cx)
    });
    ui(cx, window, |window, cx| {
        assert!(window.try_find("ai-model-list").is_none());
        assert!(window.try_find_by_label("Claude Sonnet 5.5").is_some());
        assert!(window.try_find_by_label("claude-sonnet-5-5").is_none());
        window.click(("ai-effort", Effort::High as usize), cx);
    });
    assert_eq!(
        read(cx, |s| (s.model().to_owned(), s.effort)),
        ("claude-sonnet-5-5".into(), Effort::High)
    );
    world.reply(text_reply("はい"));
    say(cx, window, &pane, "泣いていた");
    let body = world.sent()[0].2.clone();
    assert_eq!(body["model"], "claude-sonnet-5-5");
    assert_eq!(body["output_config"], json!({"effort": "high"}));
    assert_eq!(body["fallbacks"], "default");

    open_settings(cx, window, &pane);
    ui(cx, window, |window, cx| window.click("ai-model-open", cx));
    ui(cx, window, |window, cx| {
        window.click("ai-model-input", cx);
        window.input("haiku 5.5", cx);
    });
    ui(cx, window, |window, cx| {
        assert!(window.try_find(("ai-model", 1usize)).is_none());
        window.press("enter", cx);
    });
    assert_eq!(read(cx, |s| s.model().to_owned()), "claude-haiku-5-5");

    assert_eq!(read(cx, |s| s.effort), Effort::Default);
    let shared = session(cx);
    cx.update(|cx| {
        shared.update(cx, |s, cx| {
            s.set_effort(Effort::Low, cx);
            s.set_model("claude-sonnet-5-5", cx);
        })
    });
    assert_eq!(read(cx, |s| s.effort), Effort::High);
    cx.update(|cx| shared.update(cx, |s, cx| s.set_model("claude-haiku-5-5", cx)));
    assert_eq!(read(cx, |s| s.effort), Effort::Low);

    open_settings(cx, window, &pane);
    pick_service(cx, window, Provider::OpenCodeGo);
    assert_eq!(read(cx, |s| s.model().to_owned()), "glm-5.3");
    assert!(matches!(
        read(cx, |s| s.key.clone()),
        KeyState::Present { .. }
    ));
    assert_eq!(read(cx, |s| s.effort), Effort::Default);
    ui(cx, window, |window, cx| {
        window.click(("ai-effort", Effort::High as usize), cx)
    });
    assert_eq!(read(cx, |s| s.effort), Effort::High);
    world.reply(json!({"choices": [{"finish_reason": "stop", "message": {"content": "恐ろ"}}]}));
    ui(cx, window, |window, cx| {
        window.click("ai-settings-toggle", cx)
    });
    ui(cx, window, |window, cx| window.click("ai-new-chat", cx));
    say(cx, window, &pane, "泣いていた");
    let (url, headers, body) = world.sent()[1].clone();
    assert_eq!(
        url,
        "https://opencode.ai/inference/go/openai/v1/chat/completions"
    );
    assert!(headers.contains(&("authorization".into(), "Bearer oc_sk_1".into())));
    assert!(headers
        .iter()
        .any(|(k, v)| k == "x-opencode-session" && !v.is_empty()));
    assert_eq!(body["model"], "glm-5.3");
    assert_eq!(body["reasoning_effort"], "high");
    assert_eq!(body["stream"], true);
    assert_eq!(
        read(cx, |s| s.items.last().cloned()),
        Some(Item::Assistant("恐ろ".into()))
    );
    assert_eq!(
        *world.fetched.lock().unwrap(),
        [
            "https://api.anthropic.com/v1/models?limit=100",
            "https://api.anthropic.com/v1/models?limit=100",
            "https://opencode.ai/inference/go/v1/models"
        ]
    );

    assert_eq!(
        read(cx, |s| Effort::ALL.map(|e| s.effort_allowed(e))),
        [true, true, false, true, false, true]
    );
    open_settings(cx, window, &pane);
    ui(cx, window, |window, cx| {
        window.click(("ai-effort", Effort::Medium as usize), cx)
    });
    assert_eq!(read(cx, |s| s.effort), Effort::High);
    let session = session(cx);
    cx.update(|cx| session.update(cx, |s, cx| s.set_effort(Effort::Medium, cx)));
    say(cx, window, &pane, "のは時々");
    assert_eq!(world.sent().len(), 2);
    assert!(matches!(
        read(cx, |s| s.items.last().cloned()),
        Some(Item::Error(e)) if e.contains("low / high / max")
    ));

    let saved = cx.update(|cx| {
        let store = &db::shared(cx).read(cx).store;
        (
            store.setting("ai.provider").unwrap(),
            store.setting("ai.efforts").unwrap(),
            store.setting("ai.model.claude").unwrap(),
        )
    });
    assert_eq!(
        saved,
        (
            Some("opencode-go".into()),
            Some(
                r#"{"claude:claude-haiku-5-5":"low","claude:claude-sonnet-5-5":"high","opencode-go:glm-5.3":"medium"}"#
                    .into()
            ),
            Some("claude-haiku-5-5".into())
        )
    );

    cx.update(|cx| shared.update(cx, |s, cx| s.set_provider(Provider::Claude, cx)));
    assert_eq!(read(cx, |s| s.effort), Effort::Low);
}

#[gpui_kit::test]
fn shared_effort_from_older_version_moves_to_current_model(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    store
        .set_setting("ai.model.claude", Some("claude-fable-5-2"))
        .unwrap();
    store.set_setting("ai.effort", Some("low")).unwrap();
    let _world = start_with(cx, store);
    assert_eq!(read(cx, |s| s.effort), Effort::Low);
    let saved = cx.update(|cx| {
        let store = &db::shared(cx).read(cx).store;
        (
            store.setting("ai.efforts").unwrap(),
            store.setting("ai.effort").unwrap(),
        )
    });
    assert_eq!(
        saved,
        (Some(r#"{"claude:claude-fable-5-2":"low"}"#.into()), None)
    );
    let shared = session(cx);
    cx.update(|cx| shared.update(cx, |s, cx| s.set_model("claude-opus-5-5", cx)));
    assert_eq!(read(cx, |s| s.effort), Effort::Default);
}

#[gpui_kit::test]
fn chat_and_shell_detach_into_their_own_windows(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    open_shell(cx, window);
    world.reply(text_reply("はい"));
    say(cx, window, &pane, "泣いていた");

    ui(cx, window, |window, cx| window.click("ai-shell-detach", cx));
    let shell_window = match read(cx, |s| s.shell_place) {
        ShellPlace::Window(at) => handle(cx, at),
        other => panic!("した感じがあったばかりであ: {other:?}"),
    };
    assert_eq!(cx.update(|cx| cx.windows().len()), 2);
    ui(cx, window, |window, _| {
        assert!(window.try_find("ai-shell").is_none(), "かりは何だかフ");
    });
    ui(cx, shell_window, |window, cx| {
        assert!(window.find("ai-shell").visible());
        window.click("ai-shell-attach", cx);
    });
    assert_eq!(read(cx, |s| s.shell_place), ShellPlace::Docked);
    assert_eq!(cx.update(|cx| cx.windows().len()), 1);

    menu(cx, window, 2);
    let chat_window = read(cx, |s| s.chat_window)
        .map(|at| handle(cx, at))
        .expect("いた事だけは記憶している吾輩");
    cx.update(|cx| assert!(!view.read(cx).ai_docked(cx)));
    ui(cx, window, |window, _| {
        assert!(window.try_find("ai-chat").is_none());
    });
    world.reply(text_reply("続きです"));
    ui(cx, chat_window, |window, cx| {
        assert!(window.find("ai-chat").visible());
        assert!(window.find("ai-shell").visible());
        assert!(
            window.find(("ai-assistant", 1usize)).visible(),
            "は時々我々を捕え"
        );
        window.click("ai-input", cx);
        window.input("んと見", cx);
        window.click("ai-send", cx);
    });
    assert_eq!(
        read(cx, |s| s.items.last().cloned()),
        Some(Item::Assistant("続きです".into()))
    );

    menu(cx, chat_window, 2);
    assert_eq!(read(cx, |s| s.chat_window), None);
    ui(cx, window, |window, _| {
        assert!(window.find("ai-chat").visible());
        assert!(window.find(("ai-assistant", 3usize)).visible());
    });
}

#[gpui_kit::test]
fn the_task_screen_stays_usable_beside_the_chat(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, size(px(1475.), px(950.)));
    open_chat(cx, window, &view);
    open_shell(cx, window);
    ui(cx, window, |window, _| {
        let chat = window.find("ai-chat").bounds();
        assert_eq!(chat.origin.x, px(1076.));
        assert_eq!(chat.size.width, px(399.));
        let shell = window.find("ai-shell").bounds();
        assert_eq!(shell.origin.x, chat.origin.x);
        assert!(shell.origin.y > chat.origin.y);
        assert!(window.find("nav-home").visible());
        assert!(window.find("ai-toggle").visible());
    });
}

#[gpui_kit::test]
fn the_shell_sits_right_of_the_chat_in_a_wide_window(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    open_chat(cx, window, &view);
    open_shell(cx, window);
    ui(cx, window, |window, _| {
        let chat = window.find("ai-chat").bounds();
        let shell = window.find("ai-shell").bounds();
        assert_eq!(chat.origin.x, px(1076.));
        assert_eq!(shell.origin.x + shell.size.width, px(2000.));
        assert_eq!(shell.size.width, px(449.));
        assert_eq!(shell.origin.y, chat.origin.y);
        assert!(window.find("nav-home").visible());
    });
}

#[gpui_kit::test]
fn the_chat_leaves_the_bar_and_tasks_in_a_small_window(cx: &mut TestAppContext) {
    start(cx);
    for width in [1280., 1125., 600.] {
        let (window, view) = open(cx, size(px(width), px(720.)));
        open_chat(cx, window, &view);
        ui(cx, window, |window, cx| {
            let chat = window.find("ai-chat").bounds();
            let toggle = window.find("ai-toggle").bounds();
            assert!(chat.origin.y >= toggle.origin.y + toggle.size.height);
            assert_eq!(chat.origin.x + chat.size.width, px(width));
            assert!(chat.origin.x >= px(width) - px(475.));
            window.click("ai-toggle", cx);
        });
        cx.update(|cx| assert!(!view.read(cx).ai_open));
        open_chat(cx, window, &view);
        ui(cx, window, |window, cx| window.click("ai-close", cx));
        cx.update(|cx| assert!(!view.read(cx).ai_open));
        ui(cx, window, |window, _| {
            assert!(window.try_find("ai-chat").is_none())
        });
    }
}

#[gpui_kit::test]
fn the_x_on_a_sub_screen_goes_back_to_the_chat(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, size(px(1280.), px(720.)));
    let pane = open_chat(cx, window, &view);
    for item in [0, 3] {
        menu(cx, window, item);
        ui(cx, window, |window, cx| {
            assert!(window.try_find("ai-close").is_none());
            let x = window.find("ai-sub-close").bounds();
            let chat = window.find("ai-chat").bounds();
            assert!(chat.right() - x.right() < px(16.), "{x:?} {chat:?}");
            window.click("ai-sub-close", cx);
        });
        cx.update(|cx| {
            assert!(view.read(cx).ai_open);
            assert!(!pane.read(cx).settings_open);
            assert!(pane.read(cx).side.is_none());
        });
        ui(cx, window, |window, _| {
            assert!(window.try_find("ai-sub-close").is_none());
            window.find("ai-close");
        });
    }
}

#[gpui_kit::test]
fn the_chat_list_slides_over_a_narrow_chat(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, size(px(1280.), px(720.)));
    let pane = open_chat(cx, window, &view);
    world.reply(text_reply("はい"));
    say(cx, window, &pane, "泣いていた");
    wait(cx, "かしその当", |s| !s.busy && s.items.len() >= 2);
    let shown = |cx: &mut TestAppContext| cx.update(|cx| pane.read(cx).chats_drawer);

    ui(cx, window, |window, cx| window.click("ai-chats", cx));
    assert!(shown(cx));
    ui(cx, window, |window, _| {
        let chat = window.find("ai-chat").bounds();
        let drawer = window.find("ai-chats-drawer").bounds();
        let bar = window.find("ai-chats").bounds();
        assert_eq!(drawer.left(), chat.left());
        assert!(drawer.right() < chat.right(), "{drawer:?} {chat:?}");
        assert!(drawer.top() >= bar.bottom(), "{drawer:?} {bar:?}");
        assert!(window.find("ai-send").visible());
        assert!(window.find(("ai-chat-row", 0usize)).visible());
    });
    ui(cx, window, |window, cx| window.press("escape", cx));
    assert!(!shown(cx));
    assert!(cx.update(|cx| view.read(cx).ai_open));
    ui(cx, window, |window, _| {
        assert!(window.try_find("ai-chats-drawer").is_none())
    });
    ui(cx, window, |window, cx| window.click("ai-chats", cx));
    ui(cx, window, |window, cx| {
        let shade = window.find("ai-chats-shade").bounds();
        window.click_at(
            "ai-chats-shade",
            point(shade.size.width - px(10.), px(10.)),
            cx,
        );
    });
    assert!(!shown(cx));
    ui(cx, window, |window, cx| window.click("ai-chats", cx));
    assert!(shown(cx));
    ui(cx, window, |window, cx| window.click("ai-chats", cx));
    assert!(!shown(cx));
    ui(cx, window, |window, cx| window.click("ai-chats", cx));
    ui(cx, window, |window, cx| {
        window.click(("ai-chat-row", 0usize), cx)
    });
    assert!(!shown(cx));
    assert!(cx.update(|cx| view.read(cx).ai_open));
    assert!(read(cx, |s| s.chats_shown));
}

#[gpui_kit::test]
fn the_chat_list_switches_bots_and_shows_the_last_message(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let first = store.ai_bots().unwrap().remove(0);
    let helper = store.create_ai_bot("たば", "").unwrap();
    let world = start_with(cx, store);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, size(px(1280.), px(720.)));
    let pane = open_chat(cx, window, &view);
    world.reply(text_reply("はい、るしか\n2 行目"));
    say(cx, window, &pane, "泣いていた");
    wait(cx, "かしその当", |s| !s.busy && s.items.len() >= 2);
    let bot = |cx: &mut TestAppContext| read(cx, |s| s.bot.clone());
    assert_eq!(read(cx, |s| s.chats[0].preview.to_string()), "はい、るしか");

    ui(cx, window, |window, cx| window.click("ai-chats", cx));
    ui(cx, window, |window, cx| {
        assert!(window.find(("ai-chat-preview", 0usize)).visible());
        let star = window.find("ai-side-bot-main").bounds();
        let main = window.find(("ai-side-bot", 0usize)).bounds();
        let other = window.find(("ai-side-bot", 1usize)).bounds();
        assert!(main.contains(&star.center()), "{star:?} {main:?}");
        assert!(!other.contains(&star.center()));
        window.click(("ai-side-bot", 1usize), cx);
    });
    assert_eq!(bot(cx).as_deref(), Some(helper.id.as_str()));
    assert!(!cx.update(|cx| pane.read(cx).chats_drawer));
    ui(cx, window, |window, cx| window.click("ai-chats", cx));
    ui(cx, window, |window, cx| {
        window.click(("ai-side-bot", 0usize), cx)
    });
    assert_eq!(bot(cx).as_deref(), Some(first.id.as_str()));

    ui(cx, window, |window, cx| window.click("ai-chats", cx));
    ui(cx, window, |window, cx| {
        window.click("ai-chats-search", cx);
        window.input("るしか", cx);
    });
    ui(cx, window, |window, cx| {
        assert!(window.find(("ai-chat-row", 0usize)).visible());
        window.input("しかしそ", cx);
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find(("ai-chat-row", 0usize)).is_none());
        assert!(window.find("ai-chats-empty").visible());
    });
}

#[gpui_kit::test]
fn the_chat_list_sits_beside_a_wide_chat(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, size(px(3000.), px(800.)));
    let pane = open_chat(cx, window, &view);
    session(cx).update(cx, |s, cx| s.set_widths(900., 360., cx));
    world.reply(text_reply("はい"));
    say(cx, window, &pane, "泣いていた");
    wait(cx, "かしその当", |s| !s.busy && s.items.len() >= 2);

    assert!(!cx.update(|cx| pane.read(cx).chats_drawer));
    ui(cx, window, |window, cx| {
        let column = window.find("ai-chats-column").bounds();
        let chat = window.find("ai-chat").bounds();
        let send = window.find("ai-send").bounds();
        assert_eq!(column.left(), chat.left());
        assert!(column.right() < send.left(), "{column:?} {send:?}");
        assert!(window.try_find("ai-chats-shade").is_none());
        window.click(("ai-chat-row", 0usize), cx);
    });
    ui(cx, window, |window, _| {
        assert!(window.find("ai-chats-column").visible())
    });
    session(cx).update(cx, |s, cx| s.set_widths(400., 360., cx));
    ui(cx, window, |window, cx| {
        assert!(window.try_find("ai-chats-column").is_none());
        window.click("ai-chats", cx);
    });
    ui(cx, window, |window, cx| {
        window.find("ai-chats-drawer");
        window.press("escape", cx);
    });
    session(cx).update(cx, |s, cx| s.set_widths(900., 360., cx));
    ui(cx, window, |window, _| {
        assert!(window.find("ai-chats-column").visible())
    });
    ui(cx, window, |window, cx| window.click("ai-chats", cx));
    assert!(!read(cx, |s| s.chats_shown));
    ui(cx, window, |window, _| {
        assert!(window.try_find("ai-chats-column").is_none())
    });
    cx.run_until_parked();
    let saved: Value = serde_json::from_str(&setting(cx, "ai.ui").unwrap()).unwrap();
    assert_eq!(saved["chats_hidden"], json!(true));
    ui(cx, window, |window, cx| window.click("ai-chats", cx));
    assert!(read(cx, |s| s.chats_shown));
}

#[gpui_kit::test]
fn a_locked_app_does_not_talk_to_the_ai(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    malakt_core::lock::enable(&mut store).unwrap();
    let world = start_with(cx, store);
    world.keys.set(Provider::Claude, "k").unwrap();
    let session = session(cx);
    let sent = cx.update(|cx| session.update(cx, |s, cx| s.send("泣いていた", String::new(), cx)));
    cx.run_until_parked();
    assert!(!sent);
    assert!(world.sent().is_empty());
    let _ = Status::Completed;
}

fn watched_task(cx: &mut TestAppContext, minutes: u32) -> String {
    let arrange = session(cx);
    cx.update(|cx| arrange.update(cx, |s, cx| s.set_arrange(false, cx)));
    let id = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let draft = TaskDraft {
                title: "れは書生という".into(),
                description: "https://github.com/o/r/pull/7 で生れたかとん".into(),
                ..Default::default()
            };
            let task = db.store.create_task(None, &draft).unwrap();
            cx.notify();
            task.id
        })
    });
    let session = session(cx);
    cx.update(|cx| {
        session.update(cx, |s, cx| {
            let watch = Watch {
                enabled: true,
                minutes,
                ..s.watch.clone()
            };
            s.set_watch(watch, cx);
        })
    });
    id
}

fn tick(cx: &mut TestAppContext, minutes: u64) {
    cx.executor()
        .advance_clock(Duration::from_secs(minutes * 60));
    wait(cx, "うものを見たしかもあ", |s| !s.busy);
}

fn pull(state: &str, comments: Value, reviews: Value) -> Value {
    json!({
        "title": "当時は何という",
        "state": state,
        "isDraft": false,
        "reviewDecision": "",
        "comments": comments,
        "reviews": reviews,
        "commits": [],
    })
}

fn set_pull(world: &World, value: Value) {
    *world.progress.lock().unwrap() = value;
}

fn comments_of(cx: &mut TestAppContext, task: &str) -> Vec<String> {
    cx.update(|cx| {
        db::shared(cx)
            .read(cx)
            .store
            .comments(task)
            .unwrap()
            .into_iter()
            .map(|c| c.body)
            .collect()
    })
}

fn gh_runs(cx: &mut TestAppContext) -> usize {
    read(cx, |s| {
        s.shell
            .iter()
            .filter(|l| l.text.contains("pr view 7"))
            .count()
    })
}

#[gpui_kit::test]
fn github_is_checked_once_a_day_by_default(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    assert_eq!(
        read(cx, |s| s.watch.clone()),
        Watch {
            enabled: true,
            minutes: 1440,
            instruction: DEFAULT_WATCH_INSTRUCTION.into(),
        }
    );
    set_pull(&world, pull("OPEN", json!([]), json!([])));
    let arrange = session(cx);
    cx.update(|cx| arrange.update(cx, |s, cx| s.set_arrange(false, cx)));
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let draft = TaskDraft {
                title: "レビュー".into(),
                description: "https://github.com/o/r/pull/7".into(),
                ..Default::default()
            };
            db.store.create_task(None, &draft).unwrap();
            cx.notify();
        })
    });

    tick(cx, 1);
    assert_eq!(gh_runs(cx), 1);
    assert!(world.sent().is_empty());
    let status = read(cx, |s| s.watch_status.clone()).unwrap();
    assert!(status.contains("リンク 1 件中、進展 0 件"), "{status}");

    tick(cx, 1438);
    assert_eq!(gh_runs(cx), 1);
    tick(cx, 2);
    assert_eq!(gh_runs(cx), 2);
    assert!(world.sent().is_empty());
    assert!(read(cx, |s| s.items.is_empty() && s.runs.is_empty()));
}

#[gpui_kit::test]
fn the_interval_continues_across_restarts(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    store
        .set_setting("ai.watch.last", Some(&(now - 23 * 3600).to_string()))
        .unwrap();
    let world = start_with(cx, store);
    world.keys.set(Provider::Claude, "k").unwrap();
    set_pull(&world, pull("OPEN", json!([]), json!([])));
    watched_task(cx, 1440);
    tick(cx, 58);
    assert_eq!(gh_runs(cx), 0);
    tick(cx, 2);
    assert_eq!(gh_runs(cx), 1);
}

#[gpui_kit::test]
fn progress_on_github_is_summarized_into_a_task_comment(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    *world.account.lock().unwrap() = Some("qm9z4s7s".into());
    let session = session(cx);
    cx.update(|cx| session.update(cx, |s, cx| s.read_github(cx)));
    wait(cx, "である吾輩は猫である名", |s| {
        *s.github() == GithubAccount::Login("qm9z4s7s".into())
    });
    let task = watched_task(cx, 1440);
    let old = json!([{"author": {"login": "epjomkef"}, "body": "前からあるコメント", "createdAt": "2026-11-24T00:00:00Z"}]);
    set_pull(&world, pull("OPEN", old.clone(), json!([])));
    tick(cx, 1);
    assert!(world.sent().is_empty());

    let comments = json!([
        old[0],
        {"author": {"login": "epjomkef"}, "body": "も思わなか", "createdAt": "2026-11-25T03:00:00Z"},
    ]);
    let reviews = json!([{"author": {"login": "qm9z4s7s"}, "state": "CHANGES_REQUESTED", "body": "ワフワした感じがあった", "submittedAt": "2026-11-25T01:00:00Z"}]);
    set_pull(&world, pull("OPEN", comments.clone(), reviews.clone()));
    *world.inline.lock().unwrap() = json!([{"user": {"login": "qm9z4s7s"}, "body": "None いじめじめした", "created_at": "2026-11-25T01:00:10Z", "path": "src/login.rs", "line": 12}]);
    let summary = "qm9z4s7s 族であったそうだこの書、epjomkef う話であ push した。次は再レビュー。";
    world.reply(tool_reply(
        "t1",
        "add_comment",
        json!({"task_id": task, "body": summary}),
    ));
    world.reply(text_reply("進展をコメントしました。"));
    tick(cx, 1440);
    let sent = world.sent();
    assert_eq!(sent.len(), 2);
    let message = sent[0].2["messages"][0]["content"][0]["text"]
        .as_str()
        .unwrap();
    assert!(
        message.contains("## https://github.com/o/r/pull/7"),
        "{message}"
    );
    assert!(message.contains(&format!("- れは書生という（id: {task}）")));
    assert!(message.contains("「自分」はユーザー本人（GitHub の @qm9z4s7s）です"));
    assert!(message.contains("自分（@qm9z4s7s）のレビュー（修正の依頼）: ワフワした感じがあった"));
    assert!(message
        .contains("自分（@qm9z4s7s）のコードへのコメント（src/login.rs:12）: None いじめじめした"));
    assert!(message.contains("@epjomkef のコメント: も思わなか"));
    assert!(!message.contains("前からあるコメント"), "{message}");
    assert!(message.contains(DEFAULT_WATCH_INSTRUCTION));
    assert_eq!(comments_of(cx, &task), vec![summary.to_owned()]);
    assert!(read(cx, |s| s.items.is_empty()));
    let run = read(cx, |s| s.runs.last().cloned().unwrap());
    assert_eq!(run.kind, RunKind::Watch);
    assert_eq!(run.tasks, vec![(task.clone(), "れは書生という".into())]);
    assert_eq!(run.error, None);

    tick(cx, 1440);
    assert_eq!(world.sent().len(), 2);
    assert_eq!(comments_of(cx, &task).len(), 1);

    let mut merged = pull("MERGED", comments, reviews);
    merged["mergedAt"] = json!("2026-11-27T00:00:00Z");
    set_pull(&world, merged);
    world.reply(text_reply("マージをコメントしました。"));
    tick(cx, 1440);
    let sent = world.sent();
    assert_eq!(sent.len(), 3);
    let message = sent[2].2["messages"][0]["content"][0]["text"]
        .as_str()
        .unwrap();
    assert!(
        message.contains("状態: マージ済み（前回のチェックでは オープン）"),
        "{message}"
    );
    assert!(!message.contains("も思わなか"), "{message}");

    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store.set_task_status(&task, Status::Completed).unwrap();
            cx.notify();
        })
    });
    let before = gh_runs(cx);
    tick(cx, 1440);
    assert_eq!(gh_runs(cx), before);
    assert_eq!(world.sent().len(), 3);
    let seen = cx.update(|cx| {
        db::shared(cx)
            .read(cx)
            .store
            .setting("ai.watch.seen")
            .unwrap()
    });
    assert_eq!(seen.as_deref(), Some("{}"));
}

#[gpui_kit::test]
fn the_periodic_check_runs_while_locked(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let task = watched_task(cx, 1440);
    set_pull(&world, pull("OPEN", json!([]), json!([])));
    tick(cx, 1);
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            malakt_core::lock::enable(&mut db.store).unwrap()
        });
        db::lock_now(cx);
    });
    assert!(!cx.update(|cx| db::shared(cx).read(cx).unlocked));

    let comments = json!([{"author": {"login": "epjomkef"}, "body": "も思わなか", "createdAt": "2026-11-25T03:00:00Z"}]);
    set_pull(&world, pull("OPEN", comments, json!([])));
    let summary = "epjomkef う話であ push した。次は再レビュー。";
    world.reply(tool_reply(
        "t1",
        "add_comment",
        json!({"task_id": task, "body": summary}),
    ));
    world.reply(text_reply("コメントしました。"));
    tick(cx, 1440);
    assert_eq!(world.sent().len(), 2);
    assert_eq!(comments_of(cx, &task), vec![summary.to_owned()]);
    assert!(
        !cx.update(|cx| db::shared(cx).read(cx).unlocked),
        "だ無いどこで生"
    );
}

#[gpui_kit::test]
fn the_periodic_check_never_deletes_or_runs_commands(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let task = watched_task(cx, 60);
    set_pull(&world, pull("OPEN", json!([]), json!([])));
    tick(cx, 1);
    set_pull(&world, pull("CLOSED", json!([]), json!([])));
    world.reply(tool_reply("t1", "delete_task", json!({"id": task})));
    world.reply(tool_reply(
        "t2",
        "run_shell",
        json!({"command": "echo never"}),
    ));
    world.reply(text_reply("できませんでした。"));
    tick(cx, 60);
    assert_eq!(all_tasks(cx).len(), 1, "ャー泣いていた事だけ");
    assert!(read(cx, |s| s.pending.is_none()));
    let lines = read(cx, |s| s.shell.clone());
    assert!(lines.iter().all(|l| !l.text.contains("never")));
    let sent = world.sent();
    assert_eq!(sent.len(), 3);
    let result = &sent[1].2["messages"].as_array().unwrap().last().unwrap()["content"][0];
    assert_eq!(result["is_error"], true);
    assert_eq!(
        result["content"],
        "定期チェックからは、タスクの削除とコマンドの実行はできません"
    );
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    world.reply(tool_reply("t3", "delete_task", json!({"id": task})));
    say(cx, window, &pane, "を見た");
    assert!(read(cx, |s| s.pending.is_some()));
}

#[gpui_kit::test]
fn the_periodic_check_stays_offline_without_a_key(cx: &mut TestAppContext) {
    let world = start(cx);
    watched_task(cx, 60);
    tick(cx, 1);
    assert!(read(cx, |s| s.shell.is_empty()));
    assert!(world.sent().is_empty());
    let status = read(cx, |s| s.watch_status.clone()).unwrap();
    assert!(status.contains("API キーが設定されていない"), "{status}");
    assert!(read(cx, |s| s.items.is_empty()), "一番獰悪な種族であったそ");
}

#[gpui_kit::test]
fn progress_on_gitlab_is_summarized_into_a_task_comment(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    set_pull(&world, json!("missing"));
    let arrange = session(cx);
    cx.update(|cx| arrange.update(cx, |s, cx| s.set_arrange(false, cx)));
    let task = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let draft = TaskDraft {
                title: "れは書生という".into(),
                description: "https://gitlab.com/g/p/-/merge_requests/2 で生れたかとん".into(),
                ..Default::default()
            };
            let task = db.store.create_task(None, &draft).unwrap();
            cx.notify();
            task.id
        })
    });
    let old = json!({"author": {"username": "epjomkef"}, "body": "前からあるコメント", "created_at": "2026-11-24T00:00:00.000Z", "system": false});
    *world.forge_watch.lock().unwrap() = json!([
        {"title": "当時は何という", "state": "opened", "draft": false},
        [old],
    ]);
    tick(cx, 1);
    assert!(world.sent().is_empty());
    let status = read(cx, |s| s.watch_status.clone()).unwrap();
    assert!(status.contains("リンク 1 件中、進展 0 件"), "{status}");
    assert!(read(cx, |s| s
        .shell
        .iter()
        .any(|l| l.text.contains("glab api"))));

    *world.forge_watch.lock().unwrap() = json!([
        {"title": "当時は何という", "state": "merged", "draft": false},
        [old, {"author": {"username": "epjomkef"}, "body": "も思わなか", "created_at": "2026-11-25T03:00:00.000Z", "system": false}],
    ]);
    let summary = "epjomkef た事だけは記憶してい。";
    world.reply(tool_reply(
        "t1",
        "add_comment",
        json!({"task_id": task, "body": summary}),
    ));
    world.reply(text_reply("進展をコメントしました。"));
    tick(cx, 1440);
    let sent = world.sent();
    assert_eq!(sent.len(), 2);
    let message = sent[0].2["messages"][0]["content"][0]["text"]
        .as_str()
        .unwrap();
    assert!(
        message.contains("## https://gitlab.com/g/p/-/merge_requests/2"),
        "{message}"
    );
    assert!(
        message.contains("状態: マージ済み（前回のチェックでは オープン）"),
        "{message}"
    );
    assert!(
        message.contains("@epjomkef のコメント: も思わなか"),
        "{message}"
    );
    assert!(!message.contains("前からあるコメント"), "{message}");
    assert!(!message.contains("「自分」"), "{message}");
    assert_eq!(comments_of(cx, &task), vec![summary.to_owned()]);
    let run = read(cx, |s| s.runs.last().cloned().unwrap());
    assert_eq!(run.kind, RunKind::Watch);
    assert_eq!(run.error, None);
}

#[gpui_kit::test]
fn a_missing_glab_is_reported(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let arrange = session(cx);
    cx.update(|cx| arrange.update(cx, |s, cx| s.set_arrange(false, cx)));
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let draft = TaskDraft {
                title: "レビュー".into(),
                description: "https://gitlab.ij8nrifm.example/g/p/-/issues/3".into(),
                ..Default::default()
            };
            db.store.create_task(None, &draft).unwrap();
            cx.notify();
        })
    });
    *world.forge_watch.lock().unwrap() = json!("missing");
    tick(cx, 1);
    let status = read(cx, |s| s.watch_status.clone()).unwrap();
    assert!(
        status.contains(
            "https://gitlab.ij8nrifm.example/g/p/-/issues/3: glab コマンドがなく、公開の API も読めませんでした"
        ),
        "{status}"
    );
    assert!(world.sent().is_empty());
}

#[gpui_kit::test]
fn a_missing_gh_is_reported(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    watched_task(cx, 60);
    set_pull(&world, json!("missing"));
    tick(cx, 1);
    let run = read(cx, |s| s.runs.last().cloned().unwrap());
    assert_eq!(run.kind, RunKind::Watch);
    assert!(run
        .error
        .as_deref()
        .is_some_and(|e| e.contains("gh コマンドが見つかりませんでした")));
    assert!(world.sent().is_empty());
}

#[gpui_kit::test]
fn the_periodic_check_is_set_up_in_settings(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    open_chat(cx, window, &view);
    menu(cx, window, 0);
    ui(cx, window, |window, cx| {
        window.scroll(
            "ai-key-state",
            ScrollDelta::Pixels(point(px(0.), px(-3000.))),
            cx,
        )
    });
    ui(cx, window, |window, cx| {
        window.click(("ai-watch-minutes", 720usize), cx)
    });
    ui(cx, window, |window, cx| {
        window.click("ai-watch-instruction", cx);
        window.press("secondary-a", cx);
        window.input("があったばかりである吾輩は", cx);
        window.click("ai-watch-save", cx);
    });
    assert_eq!(
        read(cx, |s| s.watch.clone()),
        Watch {
            enabled: true,
            minutes: 720,
            instruction: "があったばかりである吾輩は".into()
        }
    );
    let saved = cx.update(|cx| {
        let store = &db::shared(cx).read(cx).store;
        (
            store.setting("ai.watch.enabled").unwrap(),
            store.setting("ai.watch.minutes").unwrap(),
            store.setting("ai.watch.instruction").unwrap(),
        )
    });
    assert_eq!(
        saved,
        (
            Some("1".into()),
            Some("720".into()),
            Some("があったばかりである吾輩は".into())
        )
    );

    set_pull(&world, pull("OPEN", json!([]), json!([])));
    watched_task(cx, 720);
    ui(cx, window, |window, cx| window.click("ai-watch-now", cx));
    wait(cx, "名前はまだ無", |s| !s.busy);
    ui(cx, window, |window, _| {
        assert!(window.find("ai-watch-status").visible());
    });
    assert_eq!(gh_runs(cx), 1);

    ui(cx, window, |window, cx| window.click("ai-watch", cx));
    assert!(!read(cx, |s| s.watch.enabled));
    assert_eq!(
        cx.update(|cx| db::shared(cx)
            .read(cx)
            .store
            .setting("ai.watch.enabled")
            .unwrap()),
        Some("0".into())
    );
    ui(cx, window, |window, _| window.remove_window());
    tick(cx, 3000);
    assert_eq!(gh_runs(cx), 1);
}

#[gpui_kit::test]
fn auto_run_skips_the_confirmations(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    assert!(!read(cx, |s| s.auto_run));
    ui(cx, window, |window, _| {
        assert!(window.try_find("ai-auto-badge").is_none());
    });

    world.reply(tool_reply(
        "t1",
        "run_shell",
        json!({"command": "echo first-auto"}),
    ));
    world.reply(text_reply("実行しました。"));
    say(cx, window, &pane, "実行して");
    assert!(read(cx, |s| s.pending.is_some()));
    menu(cx, window, 0);
    ui(cx, window, |window, cx| window.click("ai-auto", cx));
    wait(cx, "は書生という人間", |s| !s.busy);
    assert!(read(cx, |s| s.auto_run));
    assert!(read(cx, |s| s.shell.iter().any(|l| l.text == "first-auto")));
    ui(cx, window, |window, _| {
        assert!(window.find("ai-auto-badge").visible());
    });

    world.reply(tool_reply(
        "t2",
        "create_task",
        json!({"title": "消すタスク"}),
    ));
    world.reply(text_reply("作りました。"));
    say(cx, window, &pane, "輩はこ");
    wait(cx, "思わなかっ", |s| !s.busy);
    let id = all_tasks(cx)[0].id.clone();
    world.reply(tool_reply("t3", "delete_task", json!({"id": id})));
    world.reply(tool_reply(
        "t4",
        "run_shell",
        json!({"command": "echo second-auto"}),
    ));
    world.reply(text_reply("を見た、実行しました。"));
    say(cx, window, &pane, "生というのは時");
    wait(cx, "れてぷ", |s| !s.busy);
    assert!(read(cx, |s| s.pending.is_none()));
    assert!(all_tasks(cx).is_empty());
    assert!(read(cx, |s| s
        .shell
        .iter()
        .any(|l| l.text == "second-auto")));

    let saved = cx.update(|cx| {
        db::shared(cx)
            .read(cx)
            .store
            .setting("ai.auto_run")
            .unwrap()
    });
    assert_eq!(saved.as_deref(), Some("1"));
    open_settings(cx, window, &pane);
    ui(cx, window, |window, cx| window.click("ai-auto", cx));
    ui(cx, window, |window, _| {
        assert!(window.try_find("ai-auto-badge").is_none());
    });
    world.reply(tool_reply(
        "t5",
        "run_shell",
        json!({"command": "echo third-auto"}),
    ));
    say(cx, window, &pane, "のは時々");
    assert!(read(cx, |s| s.pending.is_some()));
    assert!(read(cx, |s| s.shell.iter().all(|l| l.text != "third-auto")));
}

#[gpui_kit::test]
fn auto_run_does_not_reach_the_periodic_check(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let task = watched_task(cx, 60);
    let session = session(cx);
    cx.update(|cx| session.update(cx, |s, cx| s.set_auto_run(true, cx)));
    set_pull(&world, pull("OPEN", json!([]), json!([])));
    tick(cx, 1);
    set_pull(&world, pull("CLOSED", json!([]), json!([])));
    world.reply(tool_reply("t1", "delete_task", json!({"id": task})));
    world.reply(tool_reply(
        "t2",
        "run_shell",
        json!({"command": "echo never"}),
    ));
    world.reply(text_reply("できませんでした。"));
    tick(cx, 60);
    assert_eq!(world.sent().len(), 3);
    assert_eq!(all_tasks(cx).len(), 1);
    assert!(read(cx, |s| s
        .shell
        .iter()
        .all(|l| !l.text.contains("never"))));
}

fn type_line(cx: &mut TestAppContext, window: AnyWindowHandle, line: &str) {
    ui(cx, window, |window, cx| {
        window.click("ai-shell-input", cx);
        window.input(line, cx);
        window.press("enter", cx);
    });
    wait(cx, "は書生という人間", |s| !s.busy);
}

fn shell_texts(cx: &mut TestAppContext) -> Vec<String> {
    read(cx, |s| s.shell.iter().map(|l| l.text.to_string()).collect())
}

#[gpui_kit::test]
fn the_shell_runs_typed_commands_like_a_terminal(cx: &mut TestAppContext) {
    let world = start(cx);
    let (window, view) = open(cx, wide());
    open_chat(cx, window, &view);
    open_shell(cx, window);

    type_line(cx, window, "echo hello");
    assert_eq!(shell_texts(cx), [cmd_line("echo hello"), "hello".into()]);
    assert!(world.sent().is_empty(), "AI 人間中で一番");

    let dir = std::env::temp_dir().canonicalize().unwrap();
    type_line(cx, window, &format!("cd {}", dir.display()));
    assert_eq!(read(cx, |s| s.cwd.clone()), dir);
    type_line(cx, window, "cd no-such-folder-here");
    assert_eq!(read(cx, |s| s.cwd.clone()), dir, "たしかもあとで聞くと");
    assert_eq!(read(cx, |s| s.shell.last().unwrap().kind), LineKind::Err);

    ui(cx, window, |window, cx| {
        window.click("ai-shell-input", cx);
        for key in ["up", "up", "up", "up", "down", "up", "enter"] {
            window.press(key, cx);
        }
    });
    wait(cx, "は書生という人間", |s| !s.busy);
    let texts = shell_texts(cx);
    assert_eq!(
        &texts[texts.len() - 2..],
        [cmd_line("echo hello"), "hello".into()]
    );
    assert_eq!(
        read(cx, |s| s.history.clone()),
        [
            "echo hello".to_owned(),
            format!("cd {}", dir.display()),
            "cd no-such-folder-here".to_owned(),
            "echo hello".to_owned()
        ]
    );

    ui(cx, window, |window, cx| {
        assert!(window.find(("ai-shell-line", 0usize)).visible());
        window.click("ai-shell-input", cx);
        window.press("ctrl-l", cx);
    });
    assert!(shell_texts(cx).is_empty());
    ui(cx, window, |window, _| {
        assert!(window.try_find(("ai-shell-line", 0usize)).is_none());
    });
    assert_eq!(read(cx, |s| s.cwd.clone()), dir);
}

#[gpui_kit::test]
fn long_lines_wrap_and_the_clear_button_empties_the_screen(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    open_chat(cx, window, &view);
    open_shell(cx, window);

    let long = "x".repeat(300);
    type_line(cx, window, &format!("echo {long}"));
    assert_eq!(read(cx, |s| s.shell.len()), 2);
    ui(cx, window, |window, _| {
        assert!(window.find(("ai-shell-line", 4usize)).visible());
    });
    ui(cx, window, |window, cx| window.click("ai-shell-clear", cx));
    assert!(shell_texts(cx).is_empty());
}

#[cfg(unix)]
#[gpui_kit::test]
fn colours_from_the_command_are_kept(cx: &mut TestAppContext) {
    use malakt_ai::ansi::Color;
    start(cx);
    let (window, view) = open(cx, wide());
    open_chat(cx, window, &view);
    open_shell(cx, window);

    type_line(cx, window, r"printf '\033[31mred\033[0m plain\n'");
    let line = read(cx, |s| s.shell.last().unwrap().clone());
    assert_eq!(line.text, "red plain");
    assert_eq!(line.spans, [(0..3, Color::Red)]);
}

#[gpui_kit::test]
fn ctrl_c_in_the_input_line_kills_the_typed_command(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    open_chat(cx, window, &view);
    open_shell(cx, window);

    let command = if cfg!(windows) {
        "ping -n 120 127.0.0.1"
    } else {
        "sleep 120"
    };
    ui(cx, window, |window, cx| {
        window.click("ai-shell-input", cx);
        window.input(command, cx);
        window.press("enter", cx);
    });
    wait(cx, "暗いじめじめした所", |s| s.command_running());
    let started = std::time::Instant::now();
    ui(cx, window, |window, cx| window.press("ctrl-c", cx));
    wait(cx, "に載せ", |s| !s.busy && !s.command_running());
    assert!(started.elapsed() < Duration::from_secs(30));
    assert!(shell_texts(cx).iter().any(|l| l == "強制終了しました"));
    assert!(read(cx, |s| s.items.is_empty()), "めした所でニャーニャー泣");
}

fn new_task(cx: &mut TestAppContext, title: &str) -> String {
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let draft = TaskDraft {
                title: title.into(),
                ..Default::default()
            };
            let task = db.store.create_task(None, &draft).unwrap();
            cx.notify();
            task.id
        })
    })
}

#[gpui_kit::test]
fn a_new_task_is_arranged_by_the_ai(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    cx.run_until_parked();

    *world.github.lock().unwrap() = if cfg!(windows) {
        "; Start-Sleep -Milliseconds 500".into()
    } else {
        "; sleep 0.5".into()
    };
    let task = new_task(cx, "https://github.com/o/r/pull/7 のレビュー");
    wait(cx, "AI いる吾輩はこ", |s| !s.arranging.is_empty());
    assert_eq!(read(cx, |s| s.arranging.clone()), vec![task.clone()]);
    ui(cx, window, |window, _| {
        assert!(window.try_find(("ai-working", 0usize)).is_some());
    });
    world.reply(tool_reply(
        "t1",
        "update_task",
        json!({"id": task, "title": "当時は何という PR のレビュー"}),
    ));
    world.reply(text_reply("ばかりである吾輩は猫であ。"));
    wait(cx, "AI まだ無いどこ", |s| !s.busy);

    let sent = world.sent();
    assert_eq!(sent.len(), 2);
    let message = sent[0].2["messages"][0]["content"][0]["text"]
        .as_str()
        .unwrap();
    assert!(message.contains(&format!("## タスク（id: {task}）")));
    assert!(message.contains("fetched https://github.com/o/r/pull/7"));
    assert!(message.contains("すべてのタスク"), "{message}");
    assert!(message.contains("のレビュー（ID: "), "{message}");
    assert_eq!(sent[0].2["system"][0]["cache_control"]["ttl"], "1h");
    let results = sent[1].2["messages"][2]["content"].as_array().unwrap();
    assert_eq!(results.last().unwrap()["cache_control"]["ttl"], "1h");
    assert_eq!(all_tasks(cx)[0].title, "当時は何という PR のレビュー");
    assert!(read(cx, |s| s.arranging.is_empty()));
    ui(cx, window, |window, _| {
        assert!(window.try_find(("ai-working", 0usize)).is_none());
    });

    cx.run_until_parked();
    assert_eq!(world.sent().len(), 2);
    let _ = view;
}

fn rules_in(cx: &mut TestAppContext, workspace: Option<&str>) -> Vec<malakt_core::rules::AiRule> {
    cx.update(|cx| db::shared(cx).read(cx).store.ai_rules(workspace).unwrap())
}

fn add_rule(cx: &mut TestAppContext, workspace: Option<&str>, name: &str, body: &str) -> String {
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let rule = db.store.create_ai_rule(workspace, name, body).unwrap();
            cx.notify();
            rule.id
        })
    })
}

#[gpui_kit::test]
fn rules_written_in_settings_reach_the_ai(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    let settings = |cx: &mut TestAppContext, open: bool| {
        ui(cx, window, |window, cx| {
            view.update(cx, |v, cx| {
                if open {
                    v.open_appearance(window, cx);
                    v.show_appearance_section(
                        malakt_mahoz::state::CustomizeSection::AiRules,
                        window,
                        cx,
                    );
                } else {
                    v.close_top_dialog(window, cx);
                }
            })
        })
    };
    settings(cx, true);
    ui(cx, window, |window, cx| window.click("ai-rule-add", cx));
    cx.run_until_parked();
    let rules = rules_in(cx, None);
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].name, "新規ルール");
    name_keeps_apart(cx, window, "ai-rule-name", ("ai-rule-apply", 0usize));
    write_rule(cx, window, 0, "優先度", "PR のタスクは優先度を高にする");
    let rules = rules_in(cx, None);
    assert_eq!(rules[0].name, "優先度");
    assert_eq!(rules[0].body, "PR のタスクは優先度を高にする");
    ui(cx, window, |window, cx| window.click("ai-rule-add", cx));
    cx.run_until_parked();
    write_rule(cx, window, 1, "整理", "説明は 3 行まで");
    let second = rules_in(cx, None)[1].id.clone();
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store
                .update_ai_rule(
                    &second,
                    &malakt_core::rules::RulePatch {
                        apply: Some(malakt_core::rules::Apply::Auto),
                        ..Default::default()
                    },
                )
                .unwrap();
        })
    });
    settings(cx, false);

    world.reply(text_reply("はい。"));
    say(cx, window, &pane, "泣いていた");
    wait(cx, "かしその当", |s| !s.busy && s.items.len() >= 2);
    let system = world.sent()[0].2["system"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        system.ends_with("いつも従ってください。\n## 優先度\nPR のタスクは優先度を高にする"),
        "{system}"
    );

    settings(cx, true);
    ui(cx, window, |window, cx| {
        window.click(("ai-rule-apply", 0usize), cx)
    });
    pick_item(cx, window, "なし");
    assert!(!rules_in(cx, None)[0].enabled);
    settings(cx, false);
    world.reply(text_reply("はい。"));
    say(cx, window, &pane, "のは時々");
    wait(cx, "かしその当", |s| !s.busy && s.items.len() >= 4);
    let system = world.sent()[1].2["system"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(!system.contains("ユーザーが決めたルール"), "{system}");
    settings(cx, true);
    ui(cx, window, |window, cx| {
        window.click(("ai-rule-apply", 0usize), cx)
    });
    pick_item(cx, window, "いつも");
    let rule = &rules_in(cx, None)[0];
    assert!(rule.enabled);
    assert_eq!(rule.apply, malakt_core::rules::Apply::Always);
    settings(cx, false);

    settings(cx, true);
    ui(cx, window, |window, cx| {
        window.click(("ai-rule-fold", 0usize), cx)
    });
    ui(cx, window, |window, cx| {
        window.click(("ai-rule-delete", 0usize), cx)
    });
    let left = rules_in(cx, None);
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].name, "整理");
}

#[gpui_kit::test]
fn escape_while_naming_a_rule_keeps_the_settings_open(cx: &mut TestAppContext) {
    let _world = start(cx);
    add_rule(cx, None, "た時", "た時ばかりは");
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.open_appearance(window, cx);
            v.show_appearance_section(malakt_mahoz::state::CustomizeSection::AiRules, window, cx);
        })
    });
    ui(cx, window, |window, cx| {
        window.click(("ai-rule", 0usize), cx)
    });
    ui(cx, window, |window, cx| {
        window.click("ai-rule-name", cx);
        window.input("がつかぬ", cx);
        window.press("escape", cx);
    });
    cx.run_until_parked();
    assert_eq!(rules_in(cx, None)[0].name, "た時");
    cx.update(|cx| assert_eq!(view.read(cx).modal, malakt_mahoz::state::Modal::Appearance));
    assert!(ui_find(cx, window, "ai-rule-name").is_none());
    ui(cx, window, |window, cx| window.press("escape", cx));
    cx.update(|cx| assert_eq!(view.read(cx).modal, malakt_mahoz::state::Modal::None));
}

fn write_rule(cx: &mut TestAppContext, window: AnyWindowHandle, ix: usize, name: &str, body: &str) {
    ui(cx, window, |window, _| window.activate_window());
    ui(cx, window, |window, cx| window.input(name, cx));
    ui(cx, window, |window, cx| window.press("enter", cx));
    ui(cx, window, |window, cx| window.click("ai-rule-body", cx));
    ui(cx, window, |window, cx| window.input(body, cx));
    ui(cx, window, |window, cx| {
        window.click(("ai-rule-fold", ix), cx)
    });
}

fn ui_find(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str) -> Option<()> {
    let mut found = None;
    ui(cx, window, |window, _| {
        found = window.find_all(id).first().map(|_| ());
    });
    found
}

fn name_keeps_apart(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    name: &'static str,
    next: (&'static str, usize),
) {
    ui(cx, window, |window, _| {
        let name = window.find(name).bounds();
        let next = window.find(next).bounds();
        let gap = next.left() - name.right();
        assert!(gap >= px(8.), "別段恐ろしいとも思わなか {gap:?}");
    });
}

#[gpui_kit::test]
fn workspace_rules_reach_the_ai_in_that_workspace(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (workspace, team) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let workspace = db.store.create_workspace(None, "仕事").unwrap();
            let team = db
                .store
                .create_workspace(Some(&workspace.id), "チーム")
                .unwrap();
            cx.notify();
            (workspace.id, team.id)
        })
    });
    add_rule(cx, None, "た時", "た時ばかりは");
    let (window, view) = open(cx, wide());

    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.open_workspace_settings(&workspace, window, cx)
        });
    });
    ui(cx, window, |window, cx| window.click("ws-rules", cx));
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).sub_modal,
            Some(malakt_mahoz::state::SubModal::Rules)
        )
    });
    ui(cx, window, |window, cx| window.click("ai-rule-add", cx));
    cx.run_until_parked();
    write_rule(cx, window, 0, "優先度", "PR のタスクは優先度を高にする");
    let own = rules_in(cx, Some(&workspace));
    assert_eq!(own.len(), 1);
    assert_eq!(own[0].body, "PR のタスクは優先度を高にする");
    assert!(rules_in(cx, None).iter().all(|r| r.name != "優先度"));
    ui(cx, window, |window, cx| window.press("escape", cx));
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.sub_modal, None);
        assert!(matches!(
            v.modal,
            malakt_mahoz::state::Modal::WorkspaceSettings(_)
        ));
    });
    ui(cx, window, |window, cx| {
        window.click("ws-settings-save", cx)
    });

    let pane = open_chat(cx, window, &view);
    world.reply(text_reply("はい。"));
    say(cx, window, &pane, "泣いていた");
    wait(cx, "かしその当", |s| !s.busy && s.items.len() >= 2);
    let system = world.sent()[0].2["system"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(system.ends_with("## た時\nた時ばかりは"), "{system}");
    let first = world.sent()[0].2["messages"][0]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(!first.contains("ワークスペース「仕事」のルール"), "{first}");

    ui(cx, window, |_, cx| {
        view.update(cx, |v, cx| {
            v.go(malakt_mahoz::state::Nav::Workspace(team.clone()), cx)
        });
    });
    world.reply(text_reply("はい。"));
    say(cx, window, &pane, "のは時々");
    wait(cx, "かしその当", |s| !s.busy && s.items.len() >= 4);
    let second = world.sent()[1].2.clone();
    assert_eq!(second["system"][0]["text"].as_str().unwrap(), system);
    let message = second["messages"][2]["content"][0]["text"]
        .as_str()
        .unwrap();
    assert!(
        message.ends_with(
            "ワークスペース「仕事」のルールです。いつも従ってください。\n## 優先度\nPR のタスクは優先度を高にする"
        ),
        "{message}"
    );
    assert_eq!(
        second["messages"][0]["content"][0]["text"]
            .as_str()
            .unwrap(),
        first
    );
}

#[gpui_kit::test]
fn the_workspace_menu_opens_its_rules(cx: &mut TestAppContext) {
    let _world = start(cx);
    let workspace = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let workspace = db.store.create_workspace(None, "仕事").unwrap();
            cx.notify();
            workspace.id
        })
    });
    add_rule(cx, Some(&workspace), "優先度", "PR は高");
    add_rule(cx, None, "た時", "た時ばかりは");
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_workspace_rules(&workspace, window, cx))
    });
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.modal, malakt_mahoz::state::Modal::Appearance);
        assert_eq!(
            v.appearance_section,
            malakt_mahoz::state::CustomizeSection::AiRules
        );
    });
    let scope = |cx: &mut TestAppContext| {
        cx.update(|cx| view.read(cx).ai_settings.read(cx).rules_scope.clone())
    };
    assert_eq!(scope(cx).as_deref(), Some(workspace.as_str()));
    ui(cx, window, |window, cx| window.click("ai-rules-scope", cx));
    ui(cx, window, |window, cx| {
        window.press("down", cx);
        window.press("enter", cx);
    });
    assert_eq!(scope(cx), None);
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_workspace_rules(&workspace, window, cx))
    });
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_appearance(window, cx))
    });
    assert_eq!(scope(cx), None);
}

#[gpui_kit::test]
fn a_rejected_thinking_block_is_dropped_and_retried(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    world.reply(json!({"stop_reason": "end_turn", "content": [
        {"type": "thinking", "thinking": "", "signature": "sig"},
        {"type": "text", "text": "はい。"},
    ]}));
    say(cx, window, &pane, "泣いていた");
    wait(cx, "かしその当", |s| !s.busy && s.items.len() >= 2);

    add_rule(cx, None, "た時", "た時ばかりは");
    world.fail(
        "サーバーがエラーを返しました（400）。messages.1.content.0: Invalid `signature` in `thinking` block. The block is bound to a different conversation.",
    );
    world.reply(text_reply("は書生という人間。"));
    say(cx, window, &pane, "のは時々");
    wait(cx, "かしその当", |s| !s.busy && s.items.len() >= 4);

    let sent = world.sent();
    assert_eq!(sent.len(), 3);
    assert_eq!(sent[1].2["messages"][1]["content"][0]["type"], "thinking");
    assert_eq!(
        sent[2].2["messages"][1]["content"],
        json!([{"type": "text", "text": "はい。"}])
    );
    let items = read(cx, |s| s.items.clone());
    assert!(
        !items.iter().any(|item| matches!(item, Item::Error(_))),
        "{items:?}"
    );
    assert_eq!(
        items.last(),
        Some(&Item::Assistant("は書生という人間。".into()))
    );
}

#[gpui_kit::test]
fn a_task_dropped_on_the_chat_is_attached(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let session = session(cx);
    cx.update(|cx| session.update(cx, |s, cx| s.set_arrange(false, cx)));
    let task = new_task(cx, "に載せられてぷ");
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    cx.run_until_parked();

    let drop = |cx: &mut TestAppContext| {
        ui(cx, window, |window, cx| {
            let at = window.find("ai-input").bounds().center();
            view.update(cx, |v, cx| {
                v.start_task_drag(&task, gpui_kit::point(px(500.), px(400.)), cx);
                v.drag_task(at, cx);
                let target = malakt_mahoz::state::DropTarget::Chat(pane.downgrade());
                v.drag_task_over(target, at, cx);
            });
        });
        ui(cx, window, |_, cx| {
            view.update(cx, |v, cx| v.finish_task_drag(cx));
        });
    };
    drop(cx);
    assert_eq!(
        read(cx, |s| s.attached.clone()),
        vec![(task.clone(), "に載せられてぷ".into())]
    );
    drop(cx);
    assert_eq!(read(cx, |s| s.attached.len()), 1);
    ui(cx, window, |window, cx| {
        assert!(window.find(("ai-attached", 0usize)).visible());
        window.click(("ai-attached-remove", 0usize), cx);
    });
    assert!(read(cx, |s| s.attached.is_empty()));

    drop(cx);
    world.reply(text_reply("ーニャー。"));
    say(cx, window, &pane, "これを見て");
    wait(cx, "かしその当", |s| !s.busy && s.items.len() >= 2);
    let message = world.sent()[0].2["messages"][0]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        message.starts_with("これを見て\n\n[添えたタスク「に載せられてぷ」]\n"),
        "{message}"
    );
    assert!(message.contains(&task), "{message}");
    assert!(read(cx, |s| s.attached.is_empty()));
    assert_eq!(ref_names(cx, 0), ["タスク に載せられてぷ"]);
    assert_eq!(
        read(cx, |s| s.items[1].clone()),
        Item::User("これを見て".into())
    );
    cx.update(|cx| view.update(cx, |v, _| v.panel = None));
    ui(cx, window, |window, cx| {
        assert!(window.find(("ai-ref", 0usize)).visible());
        window.click(("ai-ref", 0usize), cx);
    });
    cx.update(|cx| assert_eq!(view.read(cx).panel.as_deref(), Some(task.as_str())));

    let id = task.clone();
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| db.store.delete_task(&id).unwrap());
    });
    ui(cx, window, |window, cx| {
        window.click(("ai-ref", 0usize), cx)
    });
    assert_eq!(
        read(cx, |s| s.error.clone()),
        Some("タスク「に載せられてぷ」は削除されています".into())
    );
}

#[gpui_kit::test]
fn a_missing_sent_file_says_it_is_not_found(cx: &mut TestAppContext) {
    let _world = start(cx);
    let session = session(cx);
    cx.update(|cx| session.update(cx, |s, cx| s.file_gone("q7xk2mvp.txt", cx)));
    assert_eq!(
        read(cx, |s| s.error.clone()),
        Some("「q7xk2mvp.txt」のファイルが見つかりません".into())
    );
}

#[gpui_kit::test]
fn enter_sends_and_shift_enter_breaks_the_line(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    world.reply(text_reply("はい。"));
    ui(cx, window, |window, cx| {
        pane.update(cx, |pane, cx| pane.focus_input(window, cx));
        window.input("1 行目", cx);
        window.press("shift-enter", cx);
        window.input("2 行目", cx);
    });
    assert!(world.sent().is_empty());
    ui(cx, window, |window, cx| window.press("enter", cx));
    wait(cx, "かしその当", |s| !s.busy && s.items.len() >= 2);
    let sent = world.sent();
    assert_eq!(sent.len(), 1);
    assert!(sent[0].2["messages"][0]["content"][0]["text"]
        .as_str()
        .unwrap()
        .starts_with("1 行目\n2 行目\n\n（アプリからの補足）"));
}

#[gpui_kit::test]
fn a_task_whose_link_cannot_be_read_is_left_alone(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    *world.github.lock().unwrap() = "; exit 1".into();
    let task = new_task(cx, "https://github.com/o/r/pull/7");
    wait(cx, "人間という", |s| {
        !s.busy && !s.arrange_notes.is_empty()
    });
    assert!(world.sent().is_empty());
    let note = read(cx, |s| s.arrange_notes[&task].clone());
    assert!(note.contains("読み込めませんでした"), "{note}");
    let tasks = all_tasks(cx);
    assert_eq!(tasks[0].title, "https://github.com/o/r/pull/7");
    assert_eq!(tasks[0].description, "");
    assert_eq!(
        malakt_mahoz::ai::arrange_note_label(&note),
        "リンクを読み込めませんでした"
    );
    assert_eq!(
        malakt_mahoz::ai::arrange_note_label(
            "AI がタスクを整えられませんでした: サーバーがエラーを返しました（500）。overloaded"
        ),
        "AI に接続できませんでした"
    );

    world.github.lock().unwrap().clear();
    world.reply(tool_reply(
        "t1",
        "update_task",
        json!({"id": task, "title": "当時は何という"}),
    ));
    world.reply(text_reply("たばかりで。"));
    let session = session(cx);
    cx.update(|cx| session.update(cx, |s, cx| s.retry_arrange(&task, cx)));
    wait(cx, "AI まだ無いどこ", |s| {
        !s.busy && s.arrange_notes.is_empty()
    });
    assert_eq!(all_tasks(cx)[0].title, "当時は何という");
}

#[gpui_kit::test]
fn a_task_with_a_slack_link_is_arranged_by_the_ai(cx: &mut TestAppContext) {
    const URL: &str = "https://v45vilpg.slack.com/archives/C0123ABCD/p1700000000123456";
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let task = new_task(cx, URL);
    world.reply(tool_reply(
        "t1",
        "update_task",
        json!({"id": task, "title": "何だかフワフワした感"}),
    ));
    world.reply(text_reply("ばかりである吾輩は猫であ。"));
    wait(cx, "AI まだ無いどこ", |s| {
        !s.busy && !s.runs.is_empty()
    });
    let sent = world.sent();
    let message = sent[0].2["messages"][0]["content"][0]["text"]
        .as_str()
        .unwrap();
    assert!(
        message.contains(&format!("### {URL} の中身\nU01 ")),
        "{message}"
    );
    assert!(message.contains("slack body"), "{message}");
    assert_eq!(all_tasks(cx)[0].title, "何だかフワフワした感");
}

#[gpui_kit::test]
fn a_task_whose_slack_link_cannot_be_read_is_left_alone(cx: &mut TestAppContext) {
    const URL: &str = "https://v45vilpg.slack.com/archives/C0123ABCD/p1700000000123456";
    for state in ["missing", "not_authed"] {
        let world = start(cx);
        world.keys.set(Provider::Claude, "k").unwrap();
        *world.slack.lock().unwrap() = state.into();
        let task = new_task(cx, URL);
        wait(cx, "人間という", |s| {
            !s.busy && !s.arrange_notes.is_empty()
        });
        assert!(world.sent().is_empty(), "{state}");
        let note = read(cx, |s| s.arrange_notes[&task].clone());
        assert!(note.contains("読み込めませんでした"), "{note}");
        assert_eq!(
            malakt_mahoz::ai::arrange_note_label(&note),
            "リンクを読み込めませんでした"
        );
        let tasks = all_tasks(cx);
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].title, URL);
        assert_eq!(tasks[0].description, "");
    }
}

#[gpui_kit::test]
fn a_slack_cli_that_does_not_finish_is_stopped(cx: &mut TestAppContext) {
    const URL: &str = "https://v45vilpg.slack.com/archives/C0123ABCD/p1700000000123456";
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    *world.slack.lock().unwrap() = "hang".into();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    world.reply(text_reply("読めませんでした。"));
    let started = std::time::Instant::now();
    say(cx, window, &pane, &format!("{URL} ばかりで"));
    wait(cx, "かったただ", |s| !s.busy);
    assert!(started.elapsed() < Duration::from_secs(20));
    let sent = world.sent();
    let message = sent[0].2["messages"][0]["content"][0]["text"]
        .as_str()
        .unwrap();
    assert!(
        message.contains(&format!(
            "Slack CLI が {} 秒たっても終わらなかったので止めました",
            SLACK_WAIT.as_secs()
        )),
        "{message}"
    );
    assert!(read(cx, |s| !s.command_running()));
}

#[gpui_kit::test]
fn fetch_notes_never_reach_the_task(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let task = new_task(cx, "https://github.com/o/r/pull/7");
    world.reply(tool_reply(
        "t1",
        "update_task",
        json!({
            "id": task,
            "title": "PR 7（題名は未確認）",
            "description": "PR: https://github.com/o/r/pull/7\n\n※取得できなかったため、未確認（吾輩はここで始めて）。",
        }),
    ));
    world.reply(text_reply("たばかりで。"));
    wait(cx, "AI まだ無いどこ", |s| {
        !s.busy && !s.runs.is_empty()
    });
    assert_eq!(world.sent().len(), 2);
    let message = world.sent()[0].2["messages"][0]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(message.contains("注記を書かない"), "{message}");
    let tasks = all_tasks(cx);
    assert_eq!(tasks[0].title, "https://github.com/o/r/pull/7");
    assert_eq!(tasks[0].description, "PR: https://github.com/o/r/pull/7");
}

#[gpui_kit::test]
fn a_new_task_waits_for_the_key(cx: &mut TestAppContext) {
    let world = start(cx);
    let task = new_task(cx, "https://github.com/o/r/issues/3");
    wait(cx, "人間という", |s| !s.arrange_notes.is_empty());
    assert!(world.sent().is_empty());
    assert!(read(cx, |s| s.shell.is_empty()));
    let note = read(cx, |s| s.arrange_notes[&task].clone());
    assert!(note.contains("API キーがない"), "{note}");

    world.reply(text_reply("間中で一番獰悪な種。"));
    let session = session(cx);
    cx.update(|cx| session.update(cx, |s, cx| s.save_key("k", cx)));
    wait(cx, "AI まだ無いどこ", |s| {
        !s.busy && !s.runs.is_empty()
    });
    assert_eq!(world.sent().len(), 1);
    assert!(read(cx, |s| s.arrange_notes.is_empty()));
}

#[gpui_kit::test]
fn old_tasks_are_left_alone(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let draft = TaskDraft {
        title: "https://github.com/o/r/issues/1".into(),
        ..Default::default()
    };
    let old = store.create_task(None, &draft).unwrap();
    let world = start_with(cx, store);
    world.keys.set(Provider::Claude, "k").unwrap();
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store
                .set_task_status(&old.id, Status::InProcess)
                .unwrap();
            cx.notify();
        })
    });
    cx.run_until_parked();
    let session = session(cx);
    cx.update(|cx| session.update(cx, |s, cx| s.set_arrange(false, cx)));
    new_task(cx, "https://github.com/o/r/issues/2");
    cx.run_until_parked();
    cx.update(|cx| session.update(cx, |s, cx| s.set_arrange(true, cx)));
    cx.run_until_parked();
    assert!(world.sent().is_empty());
    assert!(read(cx, |s| s.shell.is_empty() && !s.busy));
}

#[gpui_kit::test]
fn model_and_effort_are_picked_under_the_input(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    ui(cx, window, |window, _| {
        for id in ["ai-pick-provider", "ai-pick-model", "ai-pick-effort"] {
            assert!(window.find(id).visible(), "{id}");
        }
    });
    let before = read(cx, |s| (s.effort, s.model().to_owned()));
    ui(cx, window, |window, cx| window.click("ai-pick-effort", cx));
    ui(cx, window, |window, cx| {
        window.press("down", cx);
        window.press("down", cx);
        window.press("enter", cx);
    });
    assert_eq!(read(cx, |s| s.effort), malakt_ai::Effort::ALL[1]);
    assert_ne!(read(cx, |s| s.effort), before.0);

    ui(cx, window, |window, cx| window.click("ai-pick-model", cx));
    ui(cx, window, |window, cx| {
        window.press("down", cx);
        window.press("enter", cx);
    });
    assert_eq!(
        read(cx, |s| s.model().to_owned()),
        Provider::Claude.models()[1]
    );
    assert_eq!(cx.update(|cx| pane.read(cx).picker.read(cx).open()), None);

    ui(cx, window, |window, cx| {
        window.click("ai-pick-provider", cx)
    });
    ui(cx, window, |window, cx| window.input("kimi-k3.1", cx));
    ui(cx, window, |window, cx| window.press("enter", cx));
    assert_eq!(
        read(cx, |s| (s.provider, s.model().to_owned())),
        (Provider::OpenCodeGo, "kimi-k3.1-pro".into())
    );

    ui(cx, window, |window, cx| {
        window.click("ai-pick-provider", cx)
    });
    ui(cx, window, |window, cx| window.input("gem", cx));
    ui(cx, window, |window, cx| window.press("enter", cx));
    assert_eq!(read(cx, |s| s.provider.as_str()), "gemini");

    ui(cx, window, |window, cx| {
        window.click("ai-pick-provider", cx)
    });
    ui(cx, window, |window, cx| {
        window.press("up", cx);
        window.press("escape", cx);
    });
    assert_eq!(cx.update(|cx| pane.read(cx).picker.read(cx).open()), None);
    assert_eq!(read(cx, |s| s.provider.as_str()), "gemini");

    ui(cx, window, |window, cx| window.click("ai-pick-model", cx));
    ui(cx, window, |window, cx| window.input("gemini-9-test", cx));
    ui(cx, window, |window, cx| window.press("enter", cx));
    assert_eq!(read(cx, |s| s.model().to_owned()), "gemini-9-test");
}

#[gpui_kit::test]
fn a_service_with_its_own_url_is_added_used_and_removed(cx: &mut TestAppContext) {
    let world = start(cx);
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    ui(cx, window, |window, cx| {
        window.click("ai-pick-provider", cx)
    });
    ui(cx, window, |window, cx| {
        window.press("up", cx);
        window.press("enter", cx);
    });
    assert_eq!(
        read(cx, |s| (s.provider.as_str(), s.provider.label())),
        ("custom-1", "サービス 1")
    );
    assert!(cx.update(|cx| pane.read(cx).settings_open));
    ui(cx, window, |window, cx| {
        window.click("ai-custom-name", cx);
        window.press("secondary-a", cx);
        window.input("で聞くとそ", cx);
        window.click("ai-custom-url", cx);
        window.input("https://llm.ij8nrifm.example/v1/", cx);
        window.press("enter", cx);
    });
    wait(cx, "だ無いどこで生れた", |s| !s.listed.is_empty());
    let custom = read(cx, |s| s.provider);
    assert_eq!(custom.label(), "で聞くとそ");
    assert_eq!(
        custom.compat().unwrap().base,
        "https://llm.ij8nrifm.example/v1"
    );
    assert_eq!(
        world.fetched.lock().unwrap().last().unwrap(),
        "https://llm.ij8nrifm.example/v1/models"
    );

    ui(cx, window, |window, cx| {
        window.click("ai-settings-toggle", cx)
    });
    ui(cx, window, |window, cx| window.click("ai-pick-model", cx));
    ui(cx, window, |window, cx| window.input("large", cx));
    ui(cx, window, |window, cx| window.press("enter", cx));
    assert_eq!(read(cx, |s| s.model().to_owned()), "relay-large");
    world.reply(json!({"choices": [{"finish_reason": "stop", "message": {"content": "恐ろ"}}]}));
    say(cx, window, &pane, "泣いていた");
    let (url, headers, body) = world.sent()[0].clone();
    assert_eq!(url, "https://llm.ij8nrifm.example/v1/chat/completions");
    assert!(headers.iter().all(|(k, _)| k != "authorization"));
    assert_eq!(body["model"], "relay-large");
    assert_eq!(body["stream"], true);

    let saved = cx.update(|cx| db::shared(cx).read(cx).store.setting("ai.custom").unwrap());
    assert_eq!(
        serde_json::from_str::<Value>(&saved.unwrap()).unwrap(),
        json!([{"n": 1, "name": "で聞くとそ", "url": "https://llm.ij8nrifm.example/v1", "api": "openai"}])
    );

    open_settings(cx, window, &pane);
    ui(cx, window, |window, cx| {
        window.click("ai-custom-remove", cx)
    });
    ui(cx, window, |window, cx| window.click("ai-custom-keep", cx));
    assert_eq!(read(cx, |s| s.provider), custom);
    ui(cx, window, |window, cx| {
        window.click("ai-custom-remove", cx)
    });
    ui(cx, window, |window, cx| {
        window.click("ai-custom-remove-yes", cx)
    });
    assert_eq!(read(cx, |s| s.provider), Provider::Claude);
    assert_eq!(read(cx, |s| s.providers().len()), Provider::ALL.len());
    let saved = cx.update(|cx| db::shared(cx).read(cx).store.setting("ai.custom").unwrap());
    assert_eq!(saved.as_deref(), Some("[]"));
}

#[gpui_kit::test]
fn an_added_service_can_follow_gemini_or_claude(cx: &mut TestAppContext) {
    let world = start(cx);
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    let shared = session(cx);
    let custom = cx
        .update(|cx| shared.update(cx, |s, cx| s.add_custom(cx)))
        .unwrap();
    world.keys.set(custom, "secret-key-1234").unwrap();
    open_settings(cx, window, &pane);
    ui(cx, window, |window, cx| {
        window.click("ai-custom-url", cx);
        window.input("https://g.ij8nrifm.example/v1beta", cx);
        window.press("enter", cx);
    });
    ui(cx, window, |window, cx| {
        window.click(("ai-custom-shape", 2usize), cx)
    });
    wait(cx, "Gemini うだこの書生というのは時", |s| {
        s.listed.iter().any(|m| m == "gem-pro")
    });
    assert_eq!(read(cx, |s| s.listed.len()), 1);
    assert_eq!(read(cx, |s| s.model_label("gem-pro")), "Gem Pro");
    ui(cx, window, |window, _| {
        assert!(window.try_find(("ai-effort", 0usize)).is_none());
    });
    cx.update(|cx| shared.update(cx, |s, cx| s.set_model("gem-pro", cx)));
    ui(cx, window, |window, cx| {
        window.click("ai-settings-toggle", cx)
    });
    world.reply(json!({"candidates": [{
        "content": {"role": "model", "parts": [{"text": "恐ろ"}]},
        "finishReason": "STOP",
    }]}));
    say(cx, window, &pane, "泣いていた");
    let (url, headers, body) = world.sent()[0].clone();
    assert_eq!(
        url,
        "https://g.ij8nrifm.example/v1beta/models/gem-pro:generateContent"
    );
    assert!(headers.contains(&("x-goog-api-key".into(), "secret-key-1234".into())));
    assert_eq!(body["contents"][0]["role"], "user");
    assert!(body["tools"][0]["functionDeclarations"][0]["name"].is_string());
    assert_eq!(
        read(cx, |s| s.items.last().cloned()),
        Some(Item::Assistant("恐ろ".into()))
    );

    open_settings(cx, window, &pane);
    ui(cx, window, |window, cx| {
        window.click(("ai-custom-shape", 1usize), cx)
    });
    wait(cx, "Claude うだこの書生というのは時", |s| {
        s.listed.iter().any(|m| m == "claude-relay")
    });
    cx.update(|cx| shared.update(cx, |s, cx| s.set_model("claude-relay", cx)));
    ui(cx, window, |window, cx| {
        window.click("ai-settings-toggle", cx)
    });
    ui(cx, window, |window, cx| window.click("ai-new-chat", cx));
    world.reply(text_reply("はい"));
    say(cx, window, &pane, "のは時々");
    let (url, headers, body) = world.sent()[1].clone();
    assert_eq!(url, "https://g.ij8nrifm.example/v1beta/messages");
    assert!(headers.contains(&("x-api-key".into(), "secret-key-1234".into())));
    assert!(headers.contains(&("anthropic-version".into(), "2023-06-01".into())));
    assert_eq!(body["model"], "claude-relay");
    assert!(body.get("fallbacks").is_none());

    let saved = cx.update(|cx| db::shared(cx).read(cx).store.setting("ai.custom").unwrap());
    assert_eq!(
        serde_json::from_str::<Value>(&saved.unwrap()).unwrap()[0]["api"],
        "claude"
    );
}

#[gpui_kit::test]
fn tool_runs_fold_into_one_row(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    world.reply(json!({"stop_reason": "tool_use", "content": [
        {"type": "tool_use", "id": "a", "name": "create_task", "input": {"title": "たそうだこ"}},
        {"type": "tool_use", "id": "b", "name": "create_task", "input": {"title": "であるし"}},
    ]}));
    world.reply(text_reply("2 つ作りました。"));
    say(cx, window, &pane, "と見当が");
    ui(cx, window, |window, cx| {
        assert!(window.find(("ai-tools", 1usize)).visible());
        assert!(window.try_find(("ai-tool", 1usize)).is_none());
        window.click(("ai-tools", 1usize), cx);
    });
    ui(cx, window, |window, _| {
        assert!(window.find(("ai-tool", 1usize)).visible());
        assert!(window.find(("ai-tool", 2usize)).visible());
    });
}

fn setting(cx: &mut TestAppContext, key: &str) -> Option<String> {
    cx.update(|cx| db::shared(cx).read(cx).store.setting(key).unwrap())
}

#[gpui_kit::test]
fn the_chat_comes_back_after_a_restart(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    world.reply(text_reply("はい"));
    say(cx, window, &pane, "泣いていた");
    open_shell(cx, window);
    menu(cx, window, 1);
    cx.run_until_parked();
    let ui_state: Value = serde_json::from_str(&setting(cx, "ai.ui").unwrap()).unwrap();
    assert_eq!(
        (&ui_state["open"], &ui_state["chat"], &ui_state["shell"]),
        (&json!(true), &json!("docked"), &json!("closed"))
    );
    let index: Value = serde_json::from_str(&setting(cx, "ai.chats").unwrap()).unwrap();
    let id = index["current"].as_str().unwrap().to_owned();
    assert_eq!(index["chats"][0]["id"], json!(id));
    assert_eq!(index["chats"][0]["title"], json!("泣いていた"));
    let key = format!("ai.chat.{id}");
    let chat: Value = serde_json::from_str(&setting(cx, &key).unwrap()).unwrap();
    assert_eq!(
        (&chat["items"][0]["k"], &chat["items"][0]["t"]),
        (&json!("user"), &json!("泣いていた"))
    );
    assert!(chat["items"][0]["at"].as_i64().is_some());
    assert_eq!(chat["items"][1], json!({"k": "assistant", "t": "はい"}));
    assert_eq!(chat["turns"].as_array().unwrap().len(), 2);

    ui(cx, window, |window, cx| window.click("ai-new-chat", cx));
    cx.run_until_parked();
    assert!(read(cx, |s| s.items.is_empty() && s.chats.len() == 1));
    assert!(setting(cx, &key).is_some());
    let index: Value = serde_json::from_str(&setting(cx, "ai.chats").unwrap()).unwrap();
    assert_ne!(index["current"], json!(id));
    ui(cx, window, |window, cx| window.click("ai-chats", cx));
    ui(cx, window, |window, cx| {
        window.click(("ai-chat-row", 0usize), cx)
    });
    assert_eq!(
        read(cx, |s| s.items.clone()),
        vec![
            Item::User("泣いていた".into()),
            Item::Assistant("はい".into())
        ]
    );
    world.reply(text_reply("続きです"));
    say(cx, window, &pane, "それで？");
    wait(cx, "かしその当", |s| !s.busy && s.items.len() >= 4);
    let sent = world.sent();
    assert_eq!(
        sent.last().unwrap().2["messages"].as_array().unwrap().len(),
        3
    );
    assert_eq!(read(cx, |s| s.chats.len()), 1);

    ui(cx, window, |window, cx| window.click("ai-chats", cx));
    ui(cx, window, |window, cx| {
        window.click(("ai-chat-delete", 0usize), cx)
    });
    assert!(read(cx, |s| s.items.is_empty() && s.chats.is_empty()));
    assert_eq!(setting(cx, &key), None);
    ui(cx, window, |window, _| {
        assert!(window.find("ai-chats-empty").visible())
    });
}

#[gpui_kit::test]
fn every_chat_is_kept(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let session = session(cx);
    let mut first = String::new();
    for n in 0..32 {
        world.reply(text_reply("はい"));
        cx.update(|cx| {
            session.update(cx, |s, cx| {
                assert!(s.send(&format!("q7xk2mvp {n}"), String::new(), cx));
            })
        });
        wait(cx, "かしその当", |s| !s.busy && s.items.len() >= 2);
        if n == 0 {
            first = read(cx, |s| s.chat_id().to_owned());
        }
        cx.update(|cx| session.update(cx, |s, cx| s.clear(cx)));
    }
    cx.run_until_parked();
    let chats = read(cx, |s| s.chats.clone());
    assert_eq!(chats.len(), 32);
    assert_eq!(chats[0].title, "q7xk2mvp 31");
    assert_eq!(chats[31].title, "q7xk2mvp 0");
    assert!(setting(cx, &format!("ai.chat.{first}")).is_some());
}

#[gpui_kit::test]
fn automatic_runs_do_not_wait_for_each_other(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let _pane = open_chat(cx, window, &view);
    *world.github.lock().unwrap() = if cfg!(windows) {
        "; Start-Sleep -Milliseconds 500".into()
    } else {
        "; sleep 0.5".into()
    };
    world.reply(text_reply("間中で一番獰悪な種。"));
    world.reply(text_reply("間中で一番獰悪な種。"));
    let first = new_task(cx, "https://github.com/o/r/issues/3");
    wait(cx, "1 で一番獰悪な種族", |s| {
        s.autos_running().len() == 1
    });
    let second = new_task(cx, "https://github.com/o/r/issues/4");
    wait(cx, "2 々を捕えて煮て食うという", |s| {
        s.autos_running().len() == 2
    });
    assert!(read(cx, |s| s.is_arranging(&first) && s.is_arranging(&second)));
    ui(cx, window, |window, _| {
        assert!(window.find(("ai-running", 0usize)).visible());
        assert!(window.find(("ai-running", 1usize)).visible());
    });
    wait(cx, "ニャーニャー泣", |s| {
        s.autos_running().is_empty() && s.runs.len() == 2
    });
    assert!(read(cx, |s| {
        !s.is_arranging(&first) && !s.is_arranging(&second) && s.running_behind() == 0
    }));
    assert_eq!(read(cx, |s| s.runs_for(&first).len()), 1);
    assert_eq!(read(cx, |s| s.runs_for(&second).len()), 1);
}

#[gpui_kit::test]
fn replies_show_while_they_are_written(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    let assistants = |s: &Session| -> Vec<String> {
        s.items
            .iter()
            .filter_map(|i| match i {
                Item::Assistant(t) => Some(t.to_string()),
                _ => None,
            })
            .collect()
    };
    let session = session(cx);

    cx.update(|cx| {
        session.update(cx, |s, cx| {
            s.streaming = Some("だこの書生とい".into());
            cx.notify();
        })
    });
    ui(cx, window, |window, _| {
        assert!(window.find("ai-streaming").visible())
    });
    cx.update(|cx| session.update(cx, |s, _| s.streaming = None));

    world.reply(text_reply("うわり、かりは何だか。"));
    say(cx, window, &pane, "ある吾輩");
    wait(cx, "かしその当", |s| !s.busy);
    assert_eq!(read(cx, assistants), vec!["うわり、かりは何だか。"]);
    assert!(read(cx, |s| s.streaming.is_none()));
    ui(cx, window, |window, _| {
        assert!(window.try_find("ai-streaming").is_none())
    });

    world.fail_after("暗いじ", "返事が途中で切れました。もう一度送ってください。");
    say(cx, window, &pane, "んと見");
    wait(cx, "は記憶して", |s| !s.busy);
    let items = read(cx, |s| s.items.clone());
    assert_eq!(items[items.len() - 2], Item::Assistant("暗いじ".into()));
    assert!(matches!(items.last(), Some(Item::Error(_))), "{items:?}");
    assert!(read(cx, |s| s.streaming.is_none()));

    cx.update(|cx| {
        session.update(cx, |s, cx| {
            assert!(s.send("いた事だけ", String::new(), cx));
            s.streaming = Some("人間中で一".into());
            s.stop(cx);
        })
    });
    cx.run_until_parked();
    assert_eq!(
        read(cx, assistants),
        vec!["うわり、かりは何だか。", "暗いじ", "人間中で一"]
    );
    assert!(read(cx, |s| !s.busy && s.streaming.is_none()));

    world.reply(text_reply("続きです"));
    say(cx, window, &pane, "のは時々");
    wait(cx, "かしその当", |s| {
        !s.busy && assistants(s).len() == 4
    });
    let sent = world.sent();
    let messages = sent.last().unwrap().2["messages"]
        .as_array()
        .unwrap()
        .clone();
    for said in ["暗いじ", "人間中で一"] {
        assert!(
            messages
                .iter()
                .any(|m| m["role"] == "assistant" && m.to_string().contains(said)),
            "{said}: {messages:?}"
        );
    }
}

#[gpui_kit::test]
fn automatic_runs_stay_out_of_the_chat(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    world.reply(text_reply("はい"));
    say(cx, window, &pane, "泣いていた");
    wait(cx, "かしその当", |s| !s.busy && s.items.len() >= 2);

    *world.github.lock().unwrap() = if cfg!(windows) {
        "; Start-Sleep -Milliseconds 500".into()
    } else {
        "; sleep 0.5".into()
    };
    let task = new_task(cx, "https://github.com/o/r/issues/3");
    wait(cx, "AI 何だかフワフ", |s| s.auto_running().is_some());
    ui(cx, window, |window, _| {
        assert!(window.find(("ai-running", 0usize)).visible());
        assert!(window.try_find("ai-working").is_none());
    });
    assert_eq!(read(cx, |s| s.shown_items().len()), 2);
    world.reply(tool_reply(
        "t1",
        "update_task",
        json!({"id": task, "title": "しかもあとで聞く"}),
    ));
    world.reply(text_reply("ばかりである吾輩は猫であ。"));
    wait(cx, "AI まだ無いどこ", |s| {
        !s.busy && !s.runs.is_empty()
    });
    assert_eq!(read(cx, |s| s.items.len()), 2);
    ui(cx, window, |window, _| {
        assert!(window.try_find("ai-tray").is_none())
    });
    let run = read(cx, |s| s.runs_for(&task)[0].clone());
    assert_eq!((run.kind, run.error.clone()), (RunKind::Arrange, None));
    assert_eq!(
        run.items.last(),
        Some(&Item::Assistant("ばかりである吾輩は猫であ。".into()))
    );
    world.reply(text_reply("しかも"));
    say(cx, window, &pane, "で聞くとそ");
    wait(cx, "かしその当", |s| !s.busy && s.items.len() >= 4);
    assert_eq!(
        world.sent().last().unwrap().2["messages"]
            .as_array()
            .unwrap()
            .len(),
        3
    );

    ui(cx, window, |window, cx| {
        view.update(cx, |view, cx| view.open_panel(&task, window, cx));
    });
    ui(cx, window, |window, cx| window.click("ai-log", cx));
    ui(cx, window, |window, _| {
        assert!(window.find(("ai-log-run", 0usize)).visible())
    });
    menu(cx, window, 3);
    ui(cx, window, |window, cx| {
        window.click(("ai-run-row", 0usize), cx)
    });
    ui(cx, window, |window, _| {
        assert!(window.find(("ai-run-detail", 0usize)).visible())
    });

    let saved: Value = serde_json::from_str(&setting(cx, "ai.runs").unwrap()).unwrap();
    assert_eq!(saved[0]["kind"], json!("arrange"));
    assert_eq!(saved[0]["tasks"][0]["id"], json!(task));
}

#[gpui_kit::test]
fn a_failed_run_stays_until_it_is_dismissed(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let _pane = open_chat(cx, window, &view);
    world.fail("529 overloaded");
    let task = new_task(cx, "食うという話で");
    wait(cx, "それは書生という", |s| {
        !s.busy && !s.runs.is_empty()
    });
    let run = read(cx, |s| s.runs[0].clone());
    assert!(run.error.as_ref().unwrap().contains("529"), "{run:?}");
    assert!(!run.seen);
    assert!(read(cx, |s| s.items.is_empty()));
    ui(cx, window, |window, _| {
        assert!(window.find(("ai-failed", 0usize)).visible())
    });
    ui(cx, window, |window, cx| {
        window.click(("ai-failed", 0usize), cx)
    });
    cx.update(|cx| assert_eq!(view.read(cx).panel.as_deref(), Some(task.as_str())));
    ui(cx, window, |window, cx| {
        window.click(("ai-failed-dismiss", 0usize), cx)
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find("ai-tray").is_none())
    });
    menu(cx, window, 3);
    world.reply(text_reply("間中で一番獰悪な種。"));
    ui(cx, window, |window, cx| {
        window.click(("ai-run-retry", 0usize), cx)
    });
    wait(cx, "うわりと浮いた時", |s| {
        !s.busy && s.runs.len() == 2
    });
    assert_eq!(read(cx, |s| s.runs[1].error.clone()), None);
}

#[gpui_kit::test]
fn a_task_has_its_own_chat(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let task = new_task(cx, "食うという話で");
    world.reply(text_reply("間中で一番獰悪な種。"));
    wait(cx, "AI まだ無いどこ", |s| {
        !s.busy && !s.runs.is_empty()
    });
    ui(cx, window, |window, cx| {
        view.update(cx, |view, cx| view.open_panel(&task, window, cx));
    });
    ui(cx, window, |window, cx| window.click("ai-task-chat", cx));
    cx.update(|cx| assert!(view.read(cx).ai_open));
    assert_eq!(
        read(cx, |s| s.attached.clone()),
        vec![(task.clone(), "食うという話で".into())]
    );
    let pane = cx.update(|cx| view.read(cx).ai_pane.clone().unwrap());
    world.reply(text_reply("始めて人間とい"));
    say(cx, window, &pane, "ニャーニャ？");
    wait(cx, "かしその当", |s| !s.busy && s.items.len() >= 2);
    cx.run_until_parked();
    let chats = read(cx, |s| s.chats.clone());
    assert_eq!(chats[0].title, "食うという話で");
    assert_eq!(chats[0].task.as_deref(), Some(task.as_str()));

    ui(cx, window, |window, cx| window.click("ai-new-chat", cx));
    assert!(read(cx, |s| s.items.is_empty()));
    ui(cx, window, |window, cx| window.click("ai-task-chat", cx));
    assert_eq!(read(cx, |s| s.items.len()), 3);
    assert_eq!(read(cx, |s| s.chats.len()), 1);
}

#[gpui_kit::test]
fn a_pasted_task_link_is_attached(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let task = new_task(cx, "食うという話で");
    world.reply(text_reply("間中で一番獰悪な種。"));
    wait(cx, "AI まだ無いどこ", |s| {
        !s.busy && !s.runs.is_empty()
    });
    let pane = open_chat(cx, window, &view);

    world.reply(text_reply("始めて人間とい"));
    say(
        cx,
        window,
        &pane,
        &format!("malakt-mahoz://task/{task} malakt-mahoz://task/nothing ニャーニャ？"),
    );
    wait(cx, "かしその当", |s| !s.busy && s.items.len() >= 2);
    assert_eq!(ref_names(cx, 0), ["タスク 食うという話で"]);
    assert_eq!(
        read(cx, |s| s.items[1].clone()),
        Item::User("malakt-mahoz://task/nothing ニャーニャ？".into())
    );
    let sent = world.sent();
    let message = sent.last().unwrap().2["messages"][0]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        message.contains("[添えたタスク「食うという話で」]"),
        "{message}"
    );
    assert!(
        !message.contains(&format!("malakt-mahoz://task/{task}")),
        "{message}"
    );
}

#[gpui_kit::test]
fn a_copied_comment_link_is_attached_and_opens_the_comment(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let task = new_task(cx, "食うという話で");
    world.reply(text_reply("間中で一番獰悪な種。"));
    wait(cx, "AI まだ無いどこ", |s| {
        !s.busy && !s.runs.is_empty()
    });
    let comment = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let c = db
                .store
                .add_comment(&task, None, "会場はwybqrlivにした\nがあったば 2 つ")
                .unwrap();
            cx.notify();
            c
        })
    });
    ui(cx, window, |window, cx| {
        view.update(cx, |view, cx| view.open_panel(&task, window, cx));
    });
    let ix = cx.update(|cx| {
        view.read(cx)
            .detail
            .as_ref()
            .unwrap()
            .comments
            .iter()
            .position(|c| c.id == comment.id)
            .unwrap()
    });

    ui(cx, window, |window, cx| {
        assert!(!window.find(("comment-link", ix)).visible());
        view.update(cx, |view, cx| view.open_comment(&comment.id, window, cx));
    });
    ui(cx, window, |_, _| {});
    ui(cx, window, |window, cx| {
        window.click(("comment-link", ix), cx)
    });
    let link = cx
        .update(|cx| cx.read_from_clipboard().and_then(|c| c.text()))
        .unwrap();
    assert_eq!(link, malakt_core::commentlink::url(&comment.id));
    cx.update(|cx| assert!(view.read(cx).notice.is_some()));

    let pane = open_chat(cx, window, &view);
    ui(cx, window, |window, cx| {
        pane.update(cx, |pane, cx| pane.focus_input(window, cx));
        window.input(
            &format!("{link} malakt-mahoz://comment/nothing いどこで生れたかとん"),
            cx,
        );
    });
    assert_eq!(
        read(cx, |s| s.attached_comments.clone()),
        vec![(comment.id.clone(), "会場はwybqrlivにした".into())]
    );
    ui(cx, window, |window, _| {
        assert!(window.try_find(("ai-attached-comment", 0usize)).is_some());
    });
    world.reply(text_reply(&format!(
        "[会場のコメント]({link}) 前はまだ無い。"
    )));
    ui(cx, window, |window, cx| window.click("ai-send", cx));
    wait(cx, "かしその当", |s| !s.busy && s.items.len() >= 3);
    assert_eq!(ref_names(cx, 0), ["コメント 会場はwybqrlivにした"]);
    assert_eq!(
        read(cx, |s| s.items[1].clone()),
        Item::User("malakt-mahoz://comment/nothing いどこで生れたかとん".into())
    );
    assert!(read(cx, |s| s.attached_comments.is_empty()));
    let refs = read(cx, |s| s.items[0].clone());
    assert_eq!(ai::item_from(&ai::item_json(&refs)), refs);
    let message = last_message(&world);
    assert!(
        message.contains("[添えたコメント「会場はwybqrlivにした」]"),
        "{message}"
    );
    assert!(message.contains("があったば 2 つ"), "{message}");
    assert!(message.contains("食うという話で"), "{message}");
    assert!(message.contains(&task), "{message}");
    assert!(!message.contains(&format!("{link} ")), "{message}");

    ui(cx, window, |window, cx| {
        view.update(cx, |view, cx| view.close_panel(cx));
        window.click(("ai-ref", 0usize), cx)
    });
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.panel.as_deref(), Some(task.as_str()));
        assert_eq!(
            v.comment_focus.as_ref().map(|f| f.id.clone()),
            Some(comment.id.clone())
        );
    });
    cx.executor()
        .advance_clock(malakt_mahoz::state::COMMENT_FOCUS_LIFE * 2);
    cx.run_until_parked();
    cx.update(|cx| assert!(view.read(cx).comment_focus.is_none()));

    ui(cx, window, |window, cx| {
        view.update(cx, |view, cx| view.close_panel(cx));
        assert!(window.try_find(("task-chip", 0usize)).is_some());
        window.click(("task-chip", 0usize), cx)
    });
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.panel.as_deref(), Some(task.as_str()));
        assert_eq!(
            v.comment_focus.as_ref().map(|f| f.id.clone()),
            Some(comment.id.clone())
        );
    });
}

#[gpui_kit::test]
fn a_task_in_a_reply_is_a_chip_that_opens_the_task(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let task = new_task(cx, "食うという話で");
    world.reply(text_reply("間中で一番獰悪な種。"));
    wait(cx, "AI まだ無いどこ", |s| {
        !s.busy && !s.runs.is_empty()
    });
    let pane = open_chat(cx, window, &view);

    world.reply(text_reply(&format!(
        "[会場のタスク](malakt-mahoz://task/{task}) のは時々我々を捕えて。"
    )));
    say(cx, window, &pane, "たから別段恐ろし");
    wait(cx, "かしその当", |s| !s.busy && s.items.len() >= 2);
    cx.update(|cx| assert_eq!(view.read(cx).panel, None));
    ui(cx, window, |window, cx| {
        window.click(("task-chip", 0usize), cx)
    });
    cx.update(|cx| assert_eq!(view.read(cx).panel.as_deref(), Some(task.as_str())));
}

#[gpui_kit::test]
fn issues_and_prs_in_a_reply_are_chips_that_open_the_task(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let titled = new_task(cx, "ha5ppzohjmvae9xd PR #5937（perf: かとんと見当が）");
    let linked = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let draft = TaskDraft {
                title: "当時は何という".into(),
                urls: vec!["https://github.com/v45vilpg/ha5ppzohjmvae9xd/issues/3851".into()],
                ..Default::default()
            };
            let task = db.store.create_task(None, &draft).unwrap();
            cx.notify();
            task.id
        })
    });
    world.reply(text_reply("間中で一番獰悪な種。"));
    wait(cx, "AI まだ無いどこ", |s| {
        !s.busy && !s.runs.is_empty()
    });
    let pane = open_chat(cx, window, &view);

    world.reply(text_reply("issue #3851: だかフワフワし。"));
    say(cx, window, &pane, "ワフワ？");
    wait(cx, "かしその当", |s| !s.busy && s.items.len() >= 2);
    ui(cx, window, |window, cx| {
        window.click(("ref-chip", 0usize), cx)
    });
    cx.update(|cx| assert_eq!(view.read(cx).panel.as_deref(), Some(linked.as_str())));

    menu(cx, window, 2);
    let chat_window = read(cx, |s| s.chat_window)
        .map(|at| handle(cx, at))
        .expect("いた事だけは記憶している吾輩");
    world.reply(text_reply("ha5ppzohjmvae9xd PR #5937 はレビュー待ちです。"));
    ui(cx, chat_window, |window, cx| {
        window.click("ai-input", cx);
        window.input("PR は？", cx);
        window.click("ai-send", cx);
    });
    wait(cx, "かしその当", |s| !s.busy && s.items.len() >= 4);
    ui(cx, chat_window, |window, cx| {
        window
            .within(("ai-assistant", 3usize))
            .click(("ref-chip", 0usize), cx)
    });
    let here = frame_of(cx, chat_window);
    cx.update(|cx| assert_eq!(here.read(cx).panel.as_deref(), Some(titled.as_str())));
    cx.update(|cx| assert_eq!(view.read(cx).panel.as_deref(), Some(linked.as_str())));
    ui(cx, chat_window, |window, _| {
        assert!(window.find("detail-menu").visible());
    });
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

#[gpui_kit::test]
fn a_task_chip_in_a_chat_window_opens_the_task_in_the_main_window(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = cx.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    let task = new_task(cx, "食うという話で");
    world.reply(text_reply("間中で一番獰悪な種。"));
    wait(cx, "AI まだ無いどこ", |s| {
        !s.busy && !s.runs.is_empty()
    });
    let pane = open_chat(cx, window, &view);
    world.reply(text_reply("はい"));
    say(cx, window, &pane, "泣いていた");
    menu(cx, window, 2);
    let chat_window = read(cx, |s| s.chat_window)
        .map(|at| handle(cx, at))
        .expect("いた事だけは記憶している吾輩");
    world.reply(text_reply(&format!(
        "[会場のタスク](malakt-mahoz://task/{task}) のは時々我々を捕えて。"
    )));
    ui(cx, chat_window, |window, cx| {
        window.click("ai-input", cx);
        window.input("たから別段恐ろし", cx);
        window.click("ai-send", cx);
    });
    wait(cx, "かしその当", |s| !s.busy && s.items.len() >= 4);
    cx.update(|cx| assert_eq!(view.read(cx).panel, None));
    ui(cx, chat_window, |window, cx| {
        window.click(("task-chip", 0usize), cx)
    });
    cx.run_until_parked();
    let here = frame_of(cx, chat_window);
    cx.update(|cx| assert_eq!(view.read(cx).panel.as_deref(), Some(task.as_str())));
    cx.update(|cx| assert_eq!(here.read(cx).panel, None));
    assert_eq!(cx.update(|cx| cx.active_window()), Some(window));
}

#[gpui_kit::test]
fn a_task_chip_opens_the_task_where_a_window_already_shows_it(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (main, main_view) = cx.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    let (window, view) = open(cx, wide());
    let task = new_task(cx, "食うという話で");
    let other = new_task(cx, "当時は何という");
    world.reply(text_reply("間中で一番獰悪な種。"));
    wait(cx, "AI まだ無いどこ", |s| {
        !s.busy && !s.runs.is_empty()
    });
    let pane = open_chat(cx, window, &view);
    let text = format!(
        "[会場のタスク](malakt-mahoz://task/{task}) と [ほかのタスク](malakt-mahoz://task/{other})"
    );
    let second = text.find(" と [").unwrap() + " と ".len();
    world.reply(text_reply(&text));
    say(cx, window, &pane, "たから別段恐ろし");
    wait(cx, "かしその当", |s| !s.busy && s.items.len() >= 2);
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_panel(&task, window, cx));
    });
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_panel(&other, window, cx));
    });
    cx.update_window(main, |_, window, cx| {
        main_view.update(cx, |v, cx| v.open_panel(&task, window, cx));
    })
    .unwrap();
    ui(cx, window, |window, cx| {
        window.click(("task-chip", second), cx)
    });
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(view.read(cx).panel.as_deref(), Some(other.as_str())));
    cx.update(|cx| assert_eq!(main_view.read(cx).panel.as_deref(), Some(task.as_str())));

    ui(cx, window, |window, cx| {
        window.click(("task-chip", 0usize), cx)
    });
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(main_view.read(cx).panel.as_deref(), Some(task.as_str())));
    cx.update(|cx| assert_eq!(view.read(cx).panel.as_deref(), Some(other.as_str())));
    assert_eq!(cx.update(|cx| cx.active_window()), Some(main));
}

#[gpui_kit::test]
fn a_task_chip_in_a_bot_pane_of_the_main_window_opens_the_task_in_its_task_pane(
    cx: &mut TestAppContext,
) {
    use malakt_core::panes::Dir;
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = cx.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    let task = new_task(cx, "食うという話で");
    let bot = cx.update(|cx| ai::shared(cx).read(cx).current_bot(cx).unwrap().id);
    let id = cx
        .update_window(window, |_, window, cx| {
            view.update(cx, |v, cx| {
                let id = v.split_pane(Dir::Right, window, cx);
                v.pane_pick = None;
                v.put_bot_in_pane(id, &bot, window, cx);
                id
            })
        })
        .unwrap();
    ui(cx, window, |_, _| {});
    let child = cx.update(|cx| view.read(cx).children[&id].clone());
    let chat = cx.update(|cx| child.read(cx).bot_pane.clone().expect("bot のペイン"));
    world.reply(text_reply(&format!(
        "[会場のタスク](malakt-mahoz://task/{task}) のは時々我々を捕えて。"
    )));
    ui(cx, window, |window, cx| {
        chat.update(cx, |pane, cx| pane.focus_input(window, cx));
        window.input("たから別段恐ろし", cx);
        chat.update(cx, |pane, cx| pane.submit(window, cx));
    });
    let talk = cx.update(|cx| chat.read(cx).session().clone());
    for _ in 0..1500 {
        cx.run_until_parked();
        if cx.update(|cx| {
            let s = talk.read(cx);
            !s.busy && s.items.len() >= 2
        }) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    ui(cx, window, |window, cx| {
        window
            .within(("pane", id as usize))
            .click(("task-chip", 0usize), cx)
    });
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(view.read(cx).panel.as_deref(), Some(task.as_str())));
    cx.update(|cx| assert_eq!(child.read(cx).panel, None));
    cx.update(|cx| assert_eq!(view.read(cx).layout.focus(), view.read(cx).primary));
}

#[gpui_kit::test]
fn a_task_detail_in_a_chat_window_splits_to_the_right(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let task = new_task(cx, "食うという話で");
    world.reply(text_reply("間中で一番獰悪な種。"));
    wait(cx, "AI まだ無いどこ", |s| {
        !s.busy && !s.runs.is_empty()
    });
    let pane = open_chat(cx, window, &view);
    world.reply(text_reply("はい"));
    say(cx, window, &pane, "泣いていた");
    menu(cx, window, 2);
    let chat_window = read(cx, |s| s.chat_window)
        .map(|at| handle(cx, at))
        .expect("いた事だけは記憶している吾輩");
    let here = frame_of(cx, chat_window);
    ui(cx, chat_window, |window, cx| {
        here.update(cx, |v, cx| v.open_panel(&task, window, cx));
    });
    ui(cx, chat_window, |_, _| {});

    ui(cx, chat_window, |window, cx| {
        window.click("detail-menu", cx)
    });
    pick_item(cx, chat_window, "右に分割して出す");
    cx.run_until_parked();
    ui(cx, chat_window, |_, _| {});
    cx.update(|cx| assert_eq!(here.read(cx).panel, None));
    let panes = cx
        .update_window(chat_window, |_, window, cx| {
            malakt_mahoz::window_pane(window, cx).and_then(|pane| pane.read(cx).panes())
        })
        .unwrap()
        .expect("横に並べたペイン");
    let shown: Vec<Option<String>> = cx.update(|cx| {
        panes
            .read(cx)
            .children
            .values()
            .filter(|child| child.read(cx).task_pane)
            .map(|child| child.read(cx).panel.clone())
            .collect()
    });
    assert_eq!(shown, vec![Some(task.clone())]);
    ui(cx, chat_window, |window, _| {
        assert!(window.within("panes").find("close-panel").visible());
    });
}

#[gpui_kit::test]
fn a_workspace_chip_in_a_chat_window_opens_the_workspace_in_a_task_window(cx: &mut TestAppContext) {
    use malakt_mahoz::state::Nav;
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let event = event_workspace(cx);
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    world.reply(text_reply("はい"));
    say(
        cx,
        window,
        &pane,
        &format!("{} ていた事", malakt_core::wslink::url(&event)),
    );
    wait(cx, "た所でニャ", |s| !s.busy && s.items.len() >= 2);
    menu(cx, window, 2);
    let chat_window = read(cx, |s| s.chat_window)
        .map(|at| handle(cx, at))
        .expect("悪な種族であったそうだこの書");
    ui(cx, chat_window, |_, _| {});
    cx.update(|cx| assert_ne!(view.read(cx).nav, Nav::Workspace(event.clone())));
    ui(cx, chat_window, |window, cx| {
        window.click(("ai-ref", 0usize), cx)
    });
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(view.read(cx).nav, Nav::Workspace(event.clone())));
    assert_eq!(cx.update(|cx| cx.active_window()), Some(window));
}

#[gpui_kit::test]
fn models_are_shown_by_name(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    store
        .set_setting("ai.model_names", Some(r#"{"glm-5.3":"GLM 5.3"}"#))
        .unwrap();
    let world = start_with(cx, store);
    world.keys.set(Provider::Claude, "k").unwrap();
    assert_eq!(read(cx, |s| s.model_label("glm-5.3")), "GLM 5.3");
    assert_eq!(
        read(cx, |s| s.model_label("claude-opus-5-5")),
        "Claude Opus 5.5"
    );
    assert_eq!(read(cx, |s| s.model_label("kimi-k3")), "kimi-k3");
}

#[gpui_kit::test]
fn a_saved_chat_is_shown_at_startup(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    store
        .set_setting(
            "ai.ui",
            Some(r#"{"open":true,"chat":"docked","shell":"closed"}"#),
        )
        .unwrap();
    store
        .set_setting(
            "ai.chat",
            Some(
                &json!({"id": "c1", "items": [
                    {"k": "user", "t": "泣いていた"}, {"k": "assistant", "t": "はい"}],
                    "turns": [{"k": "user", "t": "泣いていた"},
                        {"k": "assistant", "t": "はい", "calls": []}]})
                .to_string(),
            ),
        )
        .unwrap();
    let world = start_with(cx, store);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    cx.run_until_parked();
    cx.update(|cx| assert!(view.read(cx).ai_open));
    ui(cx, window, |window, _| {
        assert!(window.find(("ai-user", 0usize)).visible());
        assert!(window.find(("ai-assistant", 1usize)).visible());
        assert!(window.try_find("ai-shell").is_none());
    });
    let pane = cx.update(|cx| view.read(cx).ai_pane.clone().unwrap());
    world.reply(text_reply("続きです"));
    say(cx, window, &pane, "んと見");
    let messages = world.sent()[0].2["messages"].as_array().unwrap().clone();
    assert_eq!(messages.len(), 3);
}

#[gpui_kit::test]
fn pane_widths_are_kept(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    store
        .set_setting(
            "ai.ui",
            Some(r#"{"v":2,"open":true,"chat":"docked","shell":"docked","cw":500,"sw":300}"#),
        )
        .unwrap();
    start_with(cx, store);
    let (window, _view) = open(cx, size(px(2400.), px(1125.)));
    cx.run_until_parked();
    assert_eq!(read(cx, |s| (s.chat_width, s.shell_width)), (500., 300.));
    ui(cx, window, |window, _| {
        let chat = window.find("ai-chat").bounds();
        let shell = window.find("ai-shell").bounds();
        assert!(chat.size.width + shell.size.width >= px(996.));
        assert!(chat.size.width + shell.size.width <= px(1000.));
        assert!(shell.size.width >= px(373.) && shell.size.width <= px(375.));
        assert!(window.find("ai-resize").visible());
        assert!(window.find("ai-shell-resize").visible());
    });

    let session = session(cx);
    cx.update(|cx| session.update(cx, |s, cx| s.set_widths(100., 5000., cx)));
    cx.run_until_parked();
    assert_eq!(read(cx, |s| (s.chat_width, s.shell_width)), (320., 900.));
    let saved: Value = serde_json::from_str(&setting(cx, "ai.ui").unwrap()).unwrap();
    assert_eq!(
        (saved["cw"].as_f64(), saved["sw"].as_f64()),
        (Some(320.), Some(900.))
    );
}

fn start_with_task(cx: &mut TestAppContext, title: &str) -> (World, String) {
    let mut store = Store::open_in_memory().unwrap();
    let draft = TaskDraft {
        title: title.into(),
        ..Default::default()
    };
    let task = store.create_task(None, &draft).unwrap();
    (start_with(cx, store), task.id)
}

fn add_comment(cx: &mut TestAppContext, task: &str, body: &str) -> String {
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let comment = db.store.add_comment(task, None, body).unwrap();
            cx.notify();
            comment.id
        })
    })
}

fn settle_comments(cx: &mut TestAppContext) {
    cx.run_until_parked();
    cx.executor().advance_clock(ai::TRACK_DELAY);
    wait(cx, "AI たかとんと見当", |s| !s.busy);
}

#[gpui_kit::test]
fn a_comment_updates_the_progress(cx: &mut TestAppContext) {
    let (world, task) = start_with_task(cx, "かぬ何でも");
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, size(px(2000.), px(2400.)));
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.inputs.comment.update(cx, |s, cx| {
                s.set_value("でも薄暗いじめじめ。あとは図を 2 枚".to_owned(), window, cx)
            })
        })
    })
    .unwrap();
    ui(cx, window, |window, cx| window.click("comment-submit", cx));

    assert!(world.sent().is_empty());
    world.reply(tool_reply(
        "t1",
        "update_task",
        json!({"id": task, "percent": 60, "status": "in_process", "due": "2026-12-01"}),
    ));
    world.reply(text_reply("進捗を 60% にしました。"));
    settle_comments(cx);

    let sent = world.sent();
    assert_eq!(sent.len(), 2);
    let message = sent[0].2["messages"][0]["content"][0]["text"]
        .as_str()
        .unwrap();
    assert!(
        message.contains(&format!("## タスク（id: {task}）")),
        "{message}"
    );
    assert!(
        message.contains("でも薄暗いじめじめ。あとは図を 2 枚"),
        "{message}"
    );
    let now = all_tasks(cx).remove(0);
    assert_eq!((now.percent, now.status), (60, Status::InProcess));
    let label = read(cx, |s| s.tracked[&task].label.clone());
    assert_eq!(label.as_ref(), "0% → 60%・進行中・期限 2026-12-01");
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).detail.as_ref().unwrap().task.due.as_deref(),
            Some("2026-12-01")
        );
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find("ai-tracked-undo").is_some());
    });

    settle_comments(cx);
    assert_eq!(world.sent().len(), 2);

    ui(cx, window, |window, cx| window.click("ai-tracked-undo", cx));
    let now = all_tasks(cx).remove(0);
    assert_eq!(
        (now.percent, now.status, now.due),
        (0, Status::NeedsAction, None)
    );
    cx.update(|cx| {
        assert_eq!(view.read(cx).detail.as_ref().unwrap().task.due, None);
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find("ai-tracked-undo").is_none());
    });
    assert_eq!(world.sent().len(), 2);
}

#[gpui_kit::test]
fn comments_are_sent_once_after_a_pause(cx: &mut TestAppContext) {
    let (world, task) = start_with_task(cx, "うものを見たし");
    world.keys.set(Provider::Claude, "k").unwrap();
    cx.run_until_parked();
    let first = add_comment(cx, &task, "段恐ろしい");
    cx.run_until_parked();
    cx.executor().advance_clock(ai::TRACK_DELAY / 2);
    cx.run_until_parked();
    add_comment(cx, &task, "の当時は何と");
    cx.run_until_parked();
    cx.executor().advance_clock(ai::TRACK_DELAY / 2);
    cx.run_until_parked();
    assert!(world.sent().is_empty(), "一番獰悪な種族であった");

    world.reply(tool_reply(
        "t1",
        "update_task",
        json!({"id": task, "percent": 30, "due": "2026-12-20"}),
    ));
    world.reply(text_reply("更新しました。"));
    settle_comments(cx);
    assert_eq!(world.sent().len(), 2);
    let message = world.sent()[0].2["messages"][0]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(message.contains("段恐ろしい") && message.contains("の当時は何と"));
    let label = read(cx, |s| s.tracked[&task].label.clone());
    assert_eq!(label.as_ref(), "0% → 30%・期限 2026-12-20");

    std::thread::sleep(Duration::from_millis(2));
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store
                .update_comment(&first, "当時は何と、じがあった")
                .unwrap();
            cx.notify();
        })
    });
    world.reply(tool_reply(
        "t2",
        "update_task",
        json!({"id": task, "percent": 50}),
    ));
    world.reply(text_reply("更新しました。"));
    settle_comments(cx);
    assert_eq!(world.sent().len(), 4);
    let label = read(cx, |s| s.tracked[&task].label.clone());
    assert_eq!(label.as_ref(), "0% → 50%・期限 2026-12-20");

    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let mut draft = TaskDraft::from(&db.store.task(&task).unwrap());
            draft.percent = 75;
            db.store.update_task(&task, &draft).unwrap();
            cx.notify();
        })
    });
    let now = all_tasks(cx).remove(0);
    let left = read(cx, |s| s.tracked_for(&now));
    assert_eq!(left.as_deref(), Some("期限 2026-12-20"));
    let session = session(cx);
    cx.update(|cx| session.update(cx, |s, cx| s.undo_track(&task, cx)));
    let now = all_tasks(cx).remove(0);
    assert_eq!((now.percent, now.due), (75, None));
}

#[gpui_kit::test]
fn comments_stay_offline_without_a_key_or_when_turned_off(cx: &mut TestAppContext) {
    let (world, task) = start_with_task(cx, "かぬ何でも");
    cx.run_until_parked();
    add_comment(cx, &task, "なかったた");
    settle_comments(cx);
    assert!(world.sent().is_empty());
    assert!(read(cx, |s| s.track_notes.is_empty() && s.items.is_empty()));

    world.keys.set(Provider::Claude, "k").unwrap();
    let session = session(cx);
    cx.update(|cx| {
        session.update(cx, |s, cx| {
            s.refresh_key(cx);
            s.set_track(false, cx);
        })
    });
    add_comment(cx, &task, "8 生れたか");
    settle_comments(cx);
    assert!(world.sent().is_empty());
    assert_eq!(setting(cx, "ai.track").as_deref(), Some("0"));

    cx.update(|cx| session.update(cx, |s, cx| s.set_track(true, cx)));
    settle_comments(cx);
    assert!(world.sent().is_empty());
}

#[gpui_kit::test]
fn a_failed_update_from_a_comment_can_be_retried(cx: &mut TestAppContext) {
    let (world, task) = start_with_task(cx, "かぬ何でも");
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, _view) = open(cx, wide());
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
    add_comment(cx, &task, "なかったた");
    world.fail("connection refused");
    settle_comments(cx);
    let note = read(cx, |s| s.track_notes[&task].clone());
    assert_eq!(ai::arrange_note_label(&note), "AI に接続できませんでした");
    ui(cx, window, |window, _| {
        assert!(window.try_find("ai-track-note").is_some());
    });

    world.reply(tool_reply(
        "t1",
        "update_task",
        json!({"id": task, "percent": 50}),
    ));
    world.reply(text_reply("更新しました。"));
    ui(cx, window, |window, cx| window.click("ai-track-retry", cx));
    wait(cx, "AI たかとんと見当", |s| !s.busy);
    assert_eq!(all_tasks(cx)[0].percent, 50);
    assert!(read(cx, |s| s.track_notes.is_empty()));
    ui(cx, window, |window, _| {
        assert!(window.try_find("ai-track-note").is_none());
    });
}

#[gpui_kit::test]
fn an_update_from_a_comment_touches_only_that_task(cx: &mut TestAppContext) {
    let (world, task) = start_with_task(cx, "かぬ何でも");
    world.keys.set(Provider::Claude, "k").unwrap();
    let session = session(cx);
    cx.update(|cx| session.update(cx, |s, cx| s.set_arrange(false, cx)));
    let other = new_task(cx, "買い物");
    cx.run_until_parked();
    add_comment(cx, &task, "そうだこの");
    world.reply(tool_reply(
        "t1",
        "update_task",
        json!({"id": task, "title": "えて（つかぬ何）", "description": "メモ", "percent": 90,
               "categories": ["ニャ"], "parent_id": other, "assignee_ids": []}),
    ));
    world.reply(tool_reply(
        "t2",
        "update_task",
        json!({"id": other, "percent": 90}),
    ));
    world.reply(tool_reply("t4", "list_tasks", json!({"query": "買い物"})));
    world.reply(tool_reply(
        "t3",
        "add_comment",
        json!({"task_id": task, "body": "進捗を更新しました"}),
    ));
    world.reply(text_reply("更新しました。"));
    settle_comments(cx);
    let sent = world.sent();
    assert_eq!(sent.len(), 5);
    let listed = sent[3].2["messages"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .to_string();
    assert!(
        listed.contains("買い物") && !listed.contains("かぬ何でも"),
        "{listed}"
    );
    let tasks = all_tasks(cx);
    let find = |id: &str| tasks.iter().find(|t| t.id == id).unwrap();
    let now = find(&task);
    assert_eq!(
        (now.title.as_str(), now.description.as_str(), now.percent),
        ("かぬ何でも", "", 90)
    );
    assert!(now.categories.is_empty() && now.parent_id.is_none());
    assert_eq!(find(&other).percent, 0);
    let comments = cx.update(|cx| db::shared(cx).read(cx).store.comments(&task).unwrap());
    assert_eq!(comments.len(), 1);
}

#[gpui_kit::test]
fn updates_from_comments_are_turned_off_in_settings(cx: &mut TestAppContext) {
    let (world, task) = start_with_task(cx, "かぬ何でも");
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    open_chat(cx, window, &view);
    menu(cx, window, 0);
    assert!(read(cx, |s| s.track));
    let at = cx
        .update_window(window, |_, window, _| {
            window.find("ai-track").bounds().origin
        })
        .unwrap();
    let mut visual = gpui_kit::VisualTestContext::from_window(window, cx);
    visual.simulate_event(gpui_kit::ScrollEvent {
        position: point(at.x, at.y - px(300.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(-400.))),
        ..Default::default()
    });
    visual.run_until_parked();
    ui(cx, window, |window, cx| window.click("ai-track", cx));
    assert!(!read(cx, |s| s.track));
    assert_eq!(setting(cx, "ai.track").as_deref(), Some("0"));
    add_comment(cx, &task, "なかったた");
    settle_comments(cx);
    assert!(world.sent().is_empty());
}

fn first_workspace(cx: &mut TestAppContext) -> malakt_core::Workspace {
    cx.update(|cx| db::shared(cx).read(cx).store.workspaces().unwrap())
        .remove(0)
}

#[gpui_kit::test]
fn a_named_workspace_gets_an_icon(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    world.reply(text_reply("penguin, bird, zoo"));
    ui(cx, window, |window, cx| window.click("add-workspace", cx));
    ui(cx, window, |window, cx| {
        window.input("ったそうだこの", cx);
        window.press("enter", cx);
    });
    for _ in 0..500 {
        cx.run_until_parked();
        if first_workspace(cx).icon.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let saved = first_workspace(cx);
    assert_eq!(saved.name, "ったそうだこの");
    assert_eq!(saved.icon.as_deref(), Some("emoji-penguin"));
    let sent = world.sent();
    assert_eq!(sent.len(), 1);
    let body = sent[0].2.to_string();
    assert!(body.contains("ったそうだこの"), "{body}");
    assert!(!body.contains("update_task"), "{body}");
    assert!(read(cx, |s| s.items.is_empty() && !s.busy));
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.workspaces[0].icon.as_deref(), Some("emoji-penguin"));
    });

    let id = saved.id.clone();
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| v.rename_workspace(id, window, cx))
    })
    .unwrap();
    cx.run_until_parked();
    ui(cx, window, |window, cx| {
        window.input("てぷうわりと浮", cx);
        window.press("enter", cx);
    });
    cx.run_until_parked();
    assert_eq!(first_workspace(cx).name, "てぷうわりと浮");
    assert_eq!(world.sent().len(), 1);
}

#[gpui_kit::test]
fn a_named_workspace_keeps_its_icon_without_a_key(cx: &mut TestAppContext) {
    let world = start(cx);
    let (window, _view) = open(cx, wide());
    ui(cx, window, |window, cx| window.click("add-workspace", cx));
    ui(cx, window, |window, cx| {
        window.input("ったそうだこの", cx);
        window.press("enter", cx);
    });
    for _ in 0..20 {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    let saved = first_workspace(cx);
    assert_eq!(saved.name, "ったそうだこの");
    assert_eq!(saved.icon, None);
    assert!(world.sent().is_empty());
    assert!(read(cx, |s| s.items.is_empty()));
}

#[gpui_kit::test]
fn an_icon_that_cannot_be_picked_is_reported(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, _view) = open(cx, wide());
    world.reply(text_reply("zzzzqqq"));
    ui(cx, window, |window, cx| window.click("add-workspace", cx));
    ui(cx, window, |window, cx| {
        window.input("かっ", cx);
        window.press("enter", cx);
    });
    wait(cx, "人間という", |s| !s.items.is_empty());
    let shown = read(cx, |s| match &s.items[0] {
        Item::Error(text) => text.to_string(),
        other => panic!("{other:?}"),
    });
    assert!(
        shown.contains("「かっ」のアイコンを AI が選べませんでした"),
        "{shown}"
    );
    let saved = first_workspace(cx);
    assert_eq!(saved.icon, None);
}

#[gpui_kit::test]
fn a_task_being_named_waits_for_its_title(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    cx.run_until_parked();

    ui(cx, window, |window, cx| window.click("new-task-open", cx));
    for _ in 0..20 {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    cx.update(|cx| assert!(view.read(cx).naming_task.is_some()));
    assert!(world.sent().is_empty(), "一番獰悪な種族であった");

    world.reply(text_reply("間中で一番獰悪な種。"));
    ui(cx, window, |window, cx| {
        window.input("食うという話で", cx);
        window.press("enter", cx);
    });
    wait(cx, "AI まだ無いどこ", |s| {
        !s.busy && !s.runs.is_empty()
    });
    let sent = world.sent();
    assert_eq!(sent.len(), 1);
    let body = sent[0].2.to_string();
    assert!(body.contains("食うという話で"), "{body}");
    assert!(!body.contains("新規タスク"), "{body}");
}

#[gpui_kit::test]
fn a_task_being_named_is_arranged_after_the_ai_used_a_tool(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    cx.run_until_parked();
    ui(cx, window, |window, cx| window.click("new-task-open", cx));
    for _ in 0..20 {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    cx.update(|cx| assert!(view.read(cx).naming_task.is_some()));

    world.reply(tool_reply(
        "t1",
        "create_task",
        json!({"title": "たそうだこ"}),
    ));
    world.reply(text_reply("作りました。"));
    let session = session(cx);
    cx.update(|cx| {
        session.update(cx, |s, cx| {
            s.send("フワした感じがあった", String::new(), cx)
        })
    });
    wait(cx, "AI ばかりである", |s| {
        !s.busy && !s.items.is_empty()
    });
    let before = world.sent().len();

    world.reply(text_reply("間中で一番獰悪な種。"));
    ui(cx, window, |window, cx| {
        window.input("食うという話で", cx);
        window.press("enter", cx);
    });
    for _ in 0..50 {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    wait(cx, "AI まだ無いどこ", |s| !s.busy);
    let sent = world.sent();
    assert_eq!(sent.len(), before + 1, "段恐ろしいとも思わなかっ");
    assert!(sent[before].2.to_string().contains("食うという話で"));
}

#[gpui_kit::test]
fn edits_made_during_an_update_are_not_undone(cx: &mut TestAppContext) {
    let (world, task) = start_with_task(cx, "かぬ何でも");
    world.keys.set(Provider::Claude, "k").unwrap();
    cx.run_until_parked();
    add_comment(cx, &task, "なかったた");
    world.fail("connection refused");
    settle_comments(cx);
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let mut draft = TaskDraft::from(&db.store.task(&task).unwrap());
            draft.due = Some("2026-12-24".into());
            db.store.update_task(&task, &draft).unwrap();
            cx.notify();
        })
    });
    assert!(read(cx, |s| s.tracked.is_empty()));

    world.reply(tool_reply(
        "t1",
        "update_task",
        json!({"id": task, "percent": 50}),
    ));
    world.reply(text_reply("更新しました。"));
    let session = session(cx);
    cx.update(|cx| session.update(cx, |s, cx| s.retry_track(&task, cx)));
    wait(cx, "AI たかとんと見当", |s| !s.busy);
    let label = read(cx, |s| s.tracked[&task].label.clone());
    assert_eq!(label.as_ref(), "0% → 50%");
    cx.update(|cx| session.update(cx, |s, cx| s.undo_track(&task, cx)));
    let now = all_tasks(cx).remove(0);
    assert_eq!((now.percent, now.due.as_deref()), (0, Some("2026-12-24")));
}

#[gpui_kit::test]
fn windows_closed_with_the_main_window_are_remembered(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    cx.update(malakt_mahoz::quit_when_main_closes);
    let (window, view) = cx.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    open_chat(cx, window, &view);
    open_shell(cx, window);
    ui(cx, window, |window, cx| window.click("ai-shell-detach", cx));
    let shell_window = match read(cx, |s| s.shell_place) {
        ShellPlace::Window(at) => handle(cx, at),
        other => panic!("した感じがあったばかりであ: {other:?}"),
    };
    menu(cx, window, 2);
    let chat_window = read(cx, |s| s.chat_window)
        .map(|at| handle(cx, at))
        .expect("いた事だけは記憶している吾輩");
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows().len()), 3);
    let bounds = read(cx, |s| s.window_bounds);

    cx.update_window(window, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows().len()), 0);
    assert!(cx.update_window(chat_window, |_, _, _| ()).is_err());
    assert!(cx.update_window(shell_window, |_, _, _| ()).is_err());

    let saved = cx.update(|cx| {
        let store = &db::shared(cx).read(cx).store;
        store.setting("ai.ui").unwrap().expect("ら別段恐ろしいと")
    });
    let saved: Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(saved["open"], true);
    assert_eq!(saved["chat"], "window");
    assert_eq!(saved["shell"], "window");
    assert_eq!(saved["chat_bounds"], json!(bounds[0]));
    assert_eq!(saved["shell_bounds"], json!(bounds[1]));
}

fn busy_chat(cx: &mut TestAppContext) -> (World, AnyWindowHandle, Entity<AiPane>) {
    let mut store = Store::open_in_memory().unwrap();
    let task = store
        .create_task(
            None,
            &TaskDraft {
                title: "消さないで".into(),
                ..Default::default()
            },
        )
        .unwrap();
    let world = start_with(cx, store);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    world.reply(tool_reply("t1", "delete_task", json!({"id": task.id})));
    say(cx, window, &pane, "ャーニャー");
    assert!(read(cx, |s| s.busy && s.pending.is_some()), "泣いていた事");
    (world, window, pane)
}

#[gpui_kit::test]
fn a_parallel_chat_runs_commands_without_asking(cx: &mut TestAppContext) {
    let (world, window, pane) = busy_chat(cx);
    world.route("NEW");
    world.reply(tool_reply(
        "p1",
        "run_shell",
        json!({"command": "echo parallel-ran"}),
    ));
    world.reply(text_reply("実行しました。"));
    say(cx, window, &pane, "echo して");
    wait(cx, "ワした感じがあった", |s| {
        s.parallel.len() == 1 && s.parallel[0].done
    });
    let sent = world.sent();
    let ran = &sent.last().unwrap().2["messages"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()["content"][0];
    assert_ne!(ran["is_error"], true, "{ran}");
    assert!(
        ran["content"].as_str().unwrap().contains("parallel-ran"),
        "{ran}"
    );
    assert_eq!(
        branch_results(cx),
        vec![("実行しました。".to_owned(), None)]
    );
}

#[gpui_kit::test]
fn a_new_request_while_thinking_runs_in_parallel(cx: &mut TestAppContext) {
    let (world, window, pane) = busy_chat(cx);
    world.route("NEW");
    world.reply(text_reply("ぷうわ 200 した所。"));
    say(cx, window, &pane, "吾輩は猫であ？");
    wait(cx, "ワした感じがあった", |s| {
        s.parallel.len() == 1 && s.parallel[0].done
    });

    let routed = world.routed.lock().unwrap().clone();
    assert_eq!(routed.len(), 1);
    let asked = routed[0]["messages"][0].to_string();
    assert!(asked.contains("ャーニャー") && asked.contains("吾輩は猫であ？"));

    let (busy, items) = read(cx, |s| (s.pending.is_some(), s.items.clone()));
    assert!(busy);
    let ix = user_at(cx, "吾輩は猫であ？").expect("れたかとんと見当がつかぬ何");
    assert_eq!(
        items.iter().filter(|i| matches!(i, Item::User(_))).count(),
        2
    );
    assert!(cx.update(|cx| ai::shared(cx).read(cx).waiting_at(ix, cx).is_none()));
    let (mut link, mut chip, mut thinking, mut last) = (0, 0, 0, 0);
    ui(cx, window, |window, _| {
        link = window.find_all(("ai-sent-parallel", ix)).len();
        chip = window.find_all(("ai-thread-chip", ix)).len();
        thinking = window.find_all(("ai-thread-busy", ix)).len();
        last = window.find_all(("ai-thread-last", ix)).len();
    });
    assert_eq!((link, chip), (0, 1), "種族であったそうだこの書生という");
    assert_eq!((thinking, last), (0, 1));
    assert_eq!(asked.matches("吾輩は猫であ？").count(), 1, "{asked}");
    assert!(read(cx, |s| s
        .chats
        .iter()
        .all(|c| c.title != "吾輩は猫であ？")));
    assert!(thread_results(cx).is_empty());
    assert_eq!(
        branch_results(cx),
        vec![("ぷうわ 200 した所。".to_owned(), None)]
    );
    let origin = read(cx, |s| s.chat_id().to_owned());
    let of = ai::ThreadOf {
        chat: origin,
        at: ix,
    };
    let threads = read(cx, |s| s.threads.clone());
    assert_eq!(threads.len(), 1);
    assert_eq!((&threads[0].of, threads[0].replies), (&of, 2));
    let mut rows = 1;
    ui(cx, window, |window, _| {
        rows = window.find_all(("ai-parallel", 0usize)).len();
    });
    assert_eq!(rows, 0);
    world.reply(text_reply("は時々我々を捕えて。"));
    ui(cx, window, |window, cx| window.click("ai-deny", cx));
    wait(cx, "ニャーニャー泣い", |s| !s.busy);

    world.reply(text_reply("あったそうだこの。"));
    say(cx, window, &pane, "で聞くとそ");
    wait(cx, "生れたかと", |s| !s.busy);
    let told = world.sent().last().unwrap().2.to_string();
    assert!(
        !told.contains("ぷうわ 200 した所。"),
        "元の会話に混ざらない"
    );

    let shared = session(cx);
    let thread = cx
        .update(|cx| shared.update(cx, |s, cx| s.thread_guest(of, None, String::new(), cx)))
        .unwrap();
    let items = cx.update(|cx| thread.read(cx).items.clone());
    assert!(items.contains(&Item::Assistant("ぷうわ 200 した所。".into())));
    assert!(read(cx, |s| s.parallel.is_empty()));
}

#[gpui_kit::test]
fn a_parallel_chat_speaks_as_its_bot_and_a_failed_link_does_not_fail_it(cx: &mut TestAppContext) {
    const URL: &str = "https://v45vilpg.slack.com/archives/C0123ABCD/p1700000000123456";
    let mut store = Store::open_in_memory().unwrap();
    let bot = store.ai_bots().unwrap().remove(0);
    store
        .update_ai_bot(
            &bot.id,
            &malakt_core::bots::BotPatch {
                name: Some("rwxwacxl".into()),
                instructions: Some("一番獰「に載せ」捕えて煮".into()),
                ..Default::default()
            },
        )
        .unwrap();
    store
        .create_ai_rule(None, "Slack", "Slack CLI 輩はここで")
        .unwrap();
    let task = store
        .create_task(
            None,
            &TaskDraft {
                title: "消さないで".into(),
                ..Default::default()
            },
        )
        .unwrap();
    let world = start_with(cx, store);
    world.keys.set(Provider::Claude, "k").unwrap();
    *world.slack.lock().unwrap() = "hang".into();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    world.reply(tool_reply("t1", "delete_task", json!({"id": task.id})));
    say(cx, window, &pane, "ャーニャー");
    assert!(read(cx, |s| s.busy && s.pending.is_some()), "泣いていた事");

    world.route("NEW");
    world.reply(text_reply("も思わなかったただ彼の掌。"));
    say(cx, window, &pane, &format!("{URL} どこで生れたか"));
    wait(cx, "ワした感じがあった", |s| {
        s.parallel.len() == 1 && s.parallel[0].done
    });
    let sent = world.sent();
    let parallel = sent.last().unwrap();
    let system = parallel.2["system"][0]["text"].as_str().unwrap();
    assert!(system.contains("「rwxwacxl」という名前"), "{system}");
    assert!(system.contains("一番獰「に載せ」捕えて煮"), "{system}");
    assert!(system.contains("Slack CLI 輩はここで"), "{system}");
    assert_eq!(
        branch_results(cx),
        vec![("も思わなかったただ彼の掌。".to_owned(), None)]
    );
    assert_eq!(read(cx, |s| s.parallel[0].error.clone()), None);
    assert!(read(cx, |s| !s.threads[0].failed));
}

#[gpui_kit::test]
fn the_parallel_row_shows_only_the_bot_that_asked(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let first = store.ai_bots().unwrap().remove(0);
    let helper = store.create_ai_bot("たば", "").unwrap();
    let task = store
        .create_task(
            None,
            &TaskDraft {
                title: "消さないで".into(),
                ..Default::default()
            },
        )
        .unwrap();
    let world = start_with(cx, store);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    world.reply(tool_reply("t1", "delete_task", json!({"id": task.id})));
    say(cx, window, &pane, "ャーニャー");
    world.route("CONTINUE");
    say(cx, window, &pane, "吾輩は猫であ？");
    wait(cx, "感じがあったば", |s| s.queued.len() == 1);

    let shared = session(cx);
    let (helper, first) = (helper.id.clone(), first.id.clone());
    let ix = user_at(cx, "吾輩は猫であ？").unwrap();
    cx.update_window(window, |_, window, cx| {
        let rows =
            |window: &mut gpui_kit::Window| window.find_all(("ai-parallel-open", 0usize)).len();
        window.render_frame(cx);
        window.click(("ai-waiting-parallel", ix), cx);
        window.render_frame(cx);
        assert_eq!(rows(window), 1);

        shared.update(cx, |s, cx| s.set_bot(&helper, cx));
        window.render_frame(cx);
        assert_eq!(shared.read(cx).bot, Some(helper.clone()));
        assert_eq!(rows(window), 0);
        assert_eq!(shared.read(cx).running_parallel(), 1);

        shared.update(cx, |s, cx| s.set_bot(&first, cx));
        window.render_frame(cx);
        assert_eq!(rows(window), 1);
    })
    .unwrap();
}

fn branch_results(cx: &mut TestAppContext) -> Vec<(String, Option<String>)> {
    let shared = session(cx);
    cx.update(|cx| {
        let s = shared.read(cx);
        s.parallel
            .iter()
            .filter(|p| p.done && p.session.read(cx).thread.is_some())
            .map(|p| {
                let reply = p
                    .session
                    .read(cx)
                    .items
                    .iter()
                    .rev()
                    .find_map(|item| match item {
                        Item::Assistant(text) => Some(text.to_string()),
                        _ => None,
                    })
                    .unwrap_or_default();
                (reply, p.error.as_ref().map(ToString::to_string))
            })
            .collect()
    })
}

fn thread_results(cx: &mut TestAppContext) -> Vec<malakt_mahoz::ai::ThreadResult> {
    read(cx, |s| {
        s.items
            .iter()
            .filter_map(|item| match item {
                Item::Thread(result) => Some(result.clone()),
                _ => None,
            })
            .collect()
    })
}

#[gpui_kit::test]
fn a_finished_parallel_chat_takes_more_requests_in_its_thread(cx: &mut TestAppContext) {
    let (world, window, pane) = busy_chat(cx);
    world.route("NEW");
    world.reply(text_reply("ぷうわ 200 した所。"));
    say(cx, window, &pane, "吾輩は猫であ？");
    wait(cx, "ワした感じがあった", |s| {
        s.parallel.len() == 1 && s.parallel[0].done
    });
    world.reply(text_reply("は時々我々を捕えて。"));
    ui(cx, window, |window, cx| window.click("ai-deny", cx));
    wait(cx, "ニャーニャー泣い", |s| !s.busy);
    let ix = user_at(cx, "吾輩は猫であ？").unwrap();
    let before = read(cx, |s| s.items.len());

    ui(cx, window, |window, cx| {
        window.click(("ai-thread-chip", ix), cx)
    });
    let thread = cx
        .update(|cx| pane.read(cx).branch())
        .expect("スレッドが開く");
    assert!(read(cx, |s| s.parallel.is_empty()));
    world.reply(text_reply("思わな 250 した所。"));
    ui(cx, window, |window, cx| {
        thread.update(cx, |t, cx| t.focus_input(window, cx));
        window.input("思わな？", cx);
        thread.update(cx, |t, cx| t.submit(window, cx));
    });
    let talk = cx.update(|cx| thread.read(cx).session().clone());
    for _ in 0..1500 {
        cx.run_until_parked();
        if cx.update(|cx| !talk.read(cx).busy && talk.read(cx).items.len() == 4) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(cx.update(|cx| talk.read(cx).items.len()), 4, "うものを見た");
    let asked = world.sent().last().unwrap().2.to_string();
    assert!(asked.contains("吾輩は猫であ？") && asked.contains("思わな？"));
    assert!(!asked.contains("ャーニャー"), "めて人間というものを見た");
    assert_eq!(read(cx, |s| s.items.len()), before);
    let threads = read(cx, |s| s.threads.clone());
    assert_eq!(threads.len(), 1);
    assert_eq!(threads[0].replies, 4);
}

fn thread_at(cx: &mut gpui_kit::App) -> usize {
    ai::shared(cx)
        .read(cx)
        .items
        .iter()
        .position(|item| matches!(item, Item::Thread(_)))
        .expect("なかったただ彼")
}

#[gpui_kit::test]
fn a_follow_up_while_thinking_cuts_in_between_tools(cx: &mut TestAppContext) {
    let (world, window, pane) = busy_chat(cx);
    world.route("CONTINUE");
    say(cx, window, &pane, "当時は何という");
    wait(cx, "感じがあったば", |s| s.queued.len() == 1);
    assert!(read(cx, |s| s.parallel.is_empty()));

    world.reply(text_reply("てぷうわりと浮。"));
    ui(cx, window, |window, cx| window.click("ai-deny", cx));
    wait(cx, "生れたかと", |s| !s.busy && s.queued.is_empty());
    let items = read(cx, |s| s.items.clone());
    let at = |i: &Item| items.iter().position(|x| x == i).unwrap();
    assert!(
        at(&Item::User("当時は何という".into())) < at(&Item::Assistant("てぷうわりと浮。".into()))
    );
    let sent = world.sent();
    assert_eq!(sent.len(), 2, "人間というものを見たしか");
    let messages = sent[1].2["messages"].as_array().unwrap();
    let n = messages.len();
    assert!(messages[n - 2]
        .to_string()
        .contains("ユーザーが拒否しました"));
    assert_eq!(messages[n - 1]["role"], "user");
    assert_eq!(messages[n - 1]["content"][0]["text"], "当時は何という");
}

#[gpui_kit::test]
fn a_follow_up_with_a_link_cuts_in_with_its_contents(cx: &mut TestAppContext) {
    const URL: &str = "https://v45vilpg.slack.com/archives/C0123ABCD/p1700000000123456";
    let (world, window, pane) = busy_chat(cx);
    world.route("CONTINUE");
    let text = format!("{URL} だかフ");
    say(cx, window, &pane, &text);
    wait(cx, "感じがあったば", |s| s.queued.len() == 1);

    world.reply(text_reply("ーニャー。"));
    ui(cx, window, |window, cx| window.click("ai-deny", cx));
    wait(cx, "生れたかと", |s| !s.busy && s.queued.is_empty());
    let items = read(cx, |s| s.items.clone());
    let at = |i: &Item| items.iter().position(|x| x == i).unwrap();
    assert!(at(&Item::User(text.clone().into())) < at(&Item::Assistant("ーニャー。".into())));
    let sent = world.sent();
    assert_eq!(sent.len(), 2, "人間というものを見たしか");
    let messages = sent[1].2["messages"].as_array().unwrap();
    let last = messages[messages.len() - 1]["content"][0]["text"]
        .as_str()
        .unwrap();
    assert!(last.starts_with(&text), "{last}");
    assert!(last.contains(&format!("[{URL} の中身]")), "{last}");
    assert!(last.contains("slack body"), "{last}");
}

#[gpui_kit::test]
fn a_follow_up_with_a_task_cuts_in_with_the_task(cx: &mut TestAppContext) {
    let (world, window, pane) = busy_chat(cx);
    let task = cx.update(|cx| {
        db::shared(cx)
            .read(cx)
            .store
            .tasks(Scope::All, &TaskFilter::default())
            .unwrap()
            .remove(0)
    });
    world.route("CONTINUE");
    let shared = session(cx);
    cx.update(|cx| {
        shared.update(cx, |s, cx| {
            s.attach_task(&task.id, task.title.clone().into(), cx);
        })
    });
    say(cx, window, &pane, "かりは何だ");
    wait(cx, "感じがあったば", |s| s.queued.len() == 1);

    world.reply(text_reply("ーニャー。"));
    ui(cx, window, |window, cx| window.click("ai-deny", cx));
    wait(cx, "生れたかと", |s| !s.busy && s.queued.is_empty());
    let sent = world.sent();
    assert_eq!(sent.len(), 2, "人間というものを見たしか");
    let messages = sent[1].2["messages"].as_array().unwrap();
    let last = messages[messages.len() - 1]["content"][0]["text"]
        .as_str()
        .unwrap();
    assert!(
        last.starts_with("かりは何だ")
            && last.contains(&format!("[添えたタスク「{}」]", task.title)),
        "{last}"
    );
    let items = read(cx, |s| s.items.clone());
    assert!(items
        .iter()
        .any(|i| matches!(i, Item::Refs(refs) if refs.iter().any(|r| r.id == task.id))));
}

fn user_at(cx: &mut TestAppContext, text: &str) -> Option<usize> {
    read(cx, |s| {
        s.items
            .iter()
            .position(|i| matches!(i, Item::User(t) if t.as_ref() == text))
    })
}

#[gpui_kit::test]
fn a_message_sent_while_thinking_shows_in_the_chat_at_once(cx: &mut TestAppContext) {
    let (world, window, pane) = busy_chat(cx);
    world.route("CONTINUE");
    say(cx, window, &pane, "それは");
    let first = user_at(cx, "それは").expect("の掌に載せられてぷうわ");
    world.route("CONTINUE");
    say(cx, window, &pane, "た時ば");
    let second = user_at(cx, "た時ば").expect("の掌に載せられてぷうわ");
    assert!(first < second, "じめした所でニ");
    wait(cx, "感じがあったば", |s| s.queued.len() == 2);
    let (mut marks, mut rows) = (0, 0);
    ui(cx, window, |window, _| {
        marks = [first, second]
            .iter()
            .filter(|ix| window.try_find(("ai-waiting-cancel", **ix)).is_some())
            .count();
        rows = (0..2usize)
            .filter(|ix| window.try_find(("ai-queued", *ix)).is_some())
            .count();
    });
    assert_eq!(marks, 2, "当時は何という考もなかっ");
    assert_eq!(rows, 0, "は時々我々を捕えて煮て食うという");

    world.reply(text_reply("とも思わなかったただ。"));
    ui(cx, window, |window, cx| window.click("ai-deny", cx));
    wait(cx, "生れたかと", |s| !s.busy && s.queued.is_empty());
    let sent = world.sent();
    let messages = sent[1].2["messages"].as_array().unwrap();
    let texts: Vec<String> = messages[messages.len() - 2..]
        .iter()
        .map(|m| {
            m["content"][0]["text"]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        })
        .collect();
    assert_eq!(texts, ["それは", "た時ば"]);
    let items = read(cx, |s| s.items.clone());
    for text in ["それは", "た時ば"] {
        let shown = items
            .iter()
            .filter(|i| matches!(i, Item::User(t) if t.as_ref() == text))
            .count();
        assert_eq!(shown, 1, "{text} は会話に 1 悪な種族で");
    }
    let mut left = 0;
    ui(cx, window, |window, _| {
        left = window.find_all(("ai-waiting", first)).len();
    });
    assert_eq!(left, 0, "かとんと見当がつかぬ何で");
}

#[gpui_kit::test]
fn a_waiting_message_can_be_edited_or_cancelled(cx: &mut TestAppContext) {
    let (world, window, pane) = busy_chat(cx);
    world.route("CONTINUE");
    say(cx, window, &pane, "たそうだこ");
    world.route("CONTINUE");
    say(cx, window, &pane, "前はま");
    wait(cx, "感じがあったば", |s| s.queued.len() == 2);
    let (milk, bread) = (
        user_at(cx, "たそうだこ").unwrap(),
        user_at(cx, "前はま").unwrap(),
    );
    let shared = session(cx);
    assert!(cx.update(|cx| shared.update(cx, |s, cx| s.edit_message(milk, "中で一番獰", cx))));
    ui(cx, window, |window, cx| {
        window.click(("ai-waiting-cancel", bread), cx)
    });
    assert_eq!(read(cx, |s| s.queued.len()), 1);
    assert_eq!(
        read(cx, |s| s.items[bread].clone()),
        Item::Notice("「前はま」を取り消しました".into())
    );

    world.reply(text_reply("思わなかっ。"));
    ui(cx, window, |window, cx| window.click("ai-deny", cx));
    wait(cx, "生れたかと", |s| !s.busy && s.queued.is_empty());
    let sent = world.sent();
    let messages = sent[1].2["messages"].as_array().unwrap();
    let last = messages[messages.len() - 1]["content"][0]["text"]
        .as_str()
        .unwrap();
    assert_eq!(last, "中で一番獰");
    assert!(
        !messages.iter().any(|m| m.to_string().contains("前はま")),
        "てぷうわりと浮いた時ばか"
    );
}

#[gpui_kit::test]
fn waiting_files_show_in_the_chat_and_can_be_cancelled(cx: &mut TestAppContext) {
    let (world, window, pane) = busy_chat(cx);
    let _ = &pane;
    let dir = tempfile::tempdir().unwrap();
    let memo = dir.path().join("メモ.txt");
    std::fs::write(&memo, "たそうだこ").unwrap();
    drop_files(cx, window, vec![memo]);
    wait(cx, "いうものを見た", |s| {
        s.files.len() == 1 && !s.files_loading()
    });
    let task = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store.add_task_in(None, "食うという話で").unwrap()
        })
    });
    let shared = session(cx);
    cx.update(|cx| {
        shared.update(cx, |s, cx| {
            s.attach_task(&task.id, task.title.clone().into(), cx);
        })
    });
    world.route("CONTINUE");
    let before = read(cx, |s| s.items.len());
    assert!(cx.update(|cx| shared.update(cx, |s, cx| s.send("", String::new(), cx))));
    let items = read(cx, |s| s.items.clone());
    assert_eq!(items.len(), before + 2, "書生というのは時々我々を捕えて");
    assert!(matches!(&items[before], Item::Refs(refs) if refs[0].id == task.id));
    assert!(
        matches!(&items[before + 1], Item::Files(files) if files[0].name.as_ref() == "メモ.txt")
    );
    let ix = before + 1;
    wait(cx, "感じがあったば", |s| s.queued.len() == 1);
    assert!(
        read(cx, |s| s.files.is_empty() && s.attached.is_empty()),
        "いうのは時々我々"
    );
    ui(cx, window, |window, cx| {
        window.click(("ai-waiting-cancel", ix), cx)
    });
    let items = read(cx, |s| s.items.clone());
    assert_eq!(
        items[ix],
        Item::Notice("「メモ.txt」を取り消しました".into())
    );
    assert_eq!(items[before], Item::Refs(Vec::new()));
    assert!(read(cx, |s| s.queued.is_empty()));
}

#[gpui_kit::test]
fn stopping_tells_the_bot_about_unread_messages(cx: &mut TestAppContext) {
    let (world, window, pane) = busy_chat(cx);
    world.route("CONTINUE");
    say(cx, window, &pane, "吾輩は猫であ？");
    wait(cx, "感じがあったば", |s| s.queued.len() == 1);
    let ix = user_at(cx, "吾輩は猫であ？").unwrap();
    let shared = session(cx);
    cx.update(|cx| shared.update(cx, |s, cx| s.stop(cx)));
    assert!(read(cx, |s| !s.busy && s.queued.is_empty()));
    let unread = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            matches!(
                shared.read(cx).waiting_at(ix, cx),
                Some(ai::Waiting::Unread)
            )
        })
    };
    assert!(unread(cx), "会話には残り、輩はここで始");
    let mut marks = 0;
    ui(cx, window, |window, _| {
        marks = window.find_all(("ai-waiting", ix)).len();
    });
    assert_eq!(marks, 1);

    let id = read(cx, |s| s.chat_id().to_owned());
    ui(cx, window, |window, cx| window.click("ai-new-chat", cx));
    cx.run_until_parked();
    assert!(read(cx, |s| s.items.is_empty()));
    cx.update(|cx| shared.update(cx, |s, cx| s.open_chat(&id, cx)));
    cx.run_until_parked();
    assert_eq!(user_at(cx, "吾輩は猫であ？"), Some(ix));
    assert!(unread(cx), "あったばかりである");

    world.reply(text_reply("はい。"));
    say(cx, window, &pane, "んと見");
    wait(cx, "生れたかと", |s| !s.busy);
    let sent = world.sent();
    let last = sent.last().unwrap().2["messages"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .to_string();
    assert!(
        last.contains("「吾輩は猫であ？」は、止めたので読んでいません"),
        "{last}"
    );
    assert!(!unread(cx), "ャーニャー泣いていた事だ");
}

#[gpui_kit::test]
fn a_bot_reaction_skips_messages_it_has_not_read(cx: &mut TestAppContext) {
    let (world, window, pane) = busy_chat(cx);
    world.route("CONTINUE");
    say(cx, window, &pane, "吾輩は猫であ？");
    wait(cx, "感じがあったば", |s| s.queued.len() == 1);
    let first = user_at(cx, "ャーニャー").unwrap();
    let waiting = user_at(cx, "吾輩は猫であ？").unwrap();
    let shared = session(cx);
    let target = cx.update(|cx| shared.read(cx).last_read_user(cx));
    assert_eq!(target, Some(first));
    assert_ne!(target, Some(waiting));
}

#[gpui_kit::test]
fn the_router_moves_the_numbered_waiting_message(cx: &mut TestAppContext) {
    let (world, window, pane) = busy_chat(cx);
    world.route("CONTINUE");
    say(cx, window, &pane, "というのは時々我々");
    wait(cx, "感じがあったば", |s| s.queued.len() == 1);
    world.route("CONTINUE");
    say(cx, window, &pane, "わなかったただ彼の掌に載せ");
    wait(cx, "感じがあったば", |s| s.queued.len() == 2);
    let first = read(cx, |s| s.queued[0].seq());

    world.route(&format!("MOVE_NEW {first}"));
    world.reply(text_reply("ぷうわ 200 した所。"));
    say(cx, window, &pane, "捕えて煮て食うという話であるしかしそ");
    wait(cx, "ワした感じがあった", |s| {
        s.parallel.len() == 1 && s.parallel[0].done
    });
    let (queued, title) = read(cx, |s| {
        (
            s.queued.iter().map(|q| q.text.clone()).collect::<Vec<_>>(),
            s.parallel[0].title.to_string(),
        )
    });
    assert_eq!(queued, ["わなかったただ彼の掌に載せ"]);
    assert_eq!(title, "というのは時々我々");
    let asked = world.routed.lock().unwrap()[2]["messages"][0].to_string();
    assert!(
        asked.contains(&format!("[{first}] 今の会話の続き: というのは時々我々")),
        "{asked}"
    );
}

#[gpui_kit::test]
fn an_arrow_message_moves_the_waiting_follow_up_to_parallel(cx: &mut TestAppContext) {
    let (world, window, pane) = busy_chat(cx);
    world.route("CONTINUE");
    say(cx, window, &pane, "りである吾輩は猫である名前。");
    wait(cx, "感じがあったば", |s| s.queued.len() == 1);

    world.reply(text_reply("で生れたかとんと見。"));
    say(cx, window, &pane, "↑別スレッドがいいな");
    wait(cx, "ワした感じがあった", |s| {
        s.parallel.len() == 1 && s.parallel[0].done
    });
    let (queued, routing, title, pending) = read(cx, |s| {
        (
            s.queued.len(),
            s.routing.len(),
            s.parallel[0].title.to_string(),
            s.pending.is_some(),
        )
    });
    assert_eq!((queued, routing), (0, 0));
    assert_eq!(title, "りである吾輩は猫である名前。");
    assert!(pending, "この書生というのは時々我々を捕えて");
    assert_eq!(world.routed.lock().unwrap().len(), 1);
    let sent = world.sent();
    assert!(sent
        .iter()
        .all(|(_, _, body)| !body.to_string().contains("別スレッドがいいな")));
    assert!(sent
        .last()
        .unwrap()
        .2
        .to_string()
        .contains("りである吾輩は猫である名前。"));

    ui(cx, window, |window, cx| window.click("ai-deny", cx));
    world.reply(text_reply("は時々我々を捕えて。"));
    wait(cx, "ニャーニャー泣い", |s| !s.busy);
    let worker = read(cx, |s| s.parallel[0].session.clone());
    let items = cx.update(|cx| worker.read(cx).items.clone());
    assert!(items.contains(&Item::User("りである吾輩は猫である名前。".into())));
    assert!(items.contains(&Item::Assistant("で生れたかとんと見。".into())));
    assert!(!items.contains(&Item::User("↑別スレッドがいいな".into())));
}

#[gpui_kit::test]
fn the_router_can_move_the_waiting_follow_up(cx: &mut TestAppContext) {
    let (world, window, pane) = busy_chat(cx);
    world.route("MOVE_NEW");
    say(
        cx,
        window,
        &pane,
        "浮いた時ばかりは何だかフワフワした感じがあ、ていた事",
    );
    wait(cx, "感じがあったば", |s| s.queued.len() == 1);

    world.route("MOVE_NEW");
    world.reply(text_reply("月曜にしました。"));
    say(
        cx,
        window,
        &pane,
        "ごめん、薄暗いじめじめ、番獰悪な種族であった？",
    );
    wait(cx, "ワした感じがあった", |s| {
        s.parallel.len() == 1 && s.parallel[0].done
    });
    assert!(read(cx, |s| s.queued.is_empty() && s.routing.is_empty()));
    let asked = world.routed.lock().unwrap()[1]["messages"][0].to_string();
    assert!(asked.contains("待っている発言") && asked.contains("今の会話の続き: 浮いた時ばかり"));
    let sent = world.sent();
    assert!(sent
        .iter()
        .all(|(_, _, body)| !body.to_string().contains("薄暗いじめじめ")));
}

#[gpui_kit::test]
fn the_arrow_points_at_the_newest_waiting_message_only(cx: &mut TestAppContext) {
    let (world, window, pane) = busy_chat(cx);
    world.route("CONTINUE");
    say(cx, window, &pane, "期限は明日にして");
    wait(cx, "感じがあったば", |s| s.queued.len() == 1);
    world.route("NEW");
    world.reply(text_reply("ぷうわ 200 した所。"));
    say(cx, window, &pane, "吾輩は猫であ？");
    wait(cx, "ワした感じがあった", |s| {
        s.parallel.len() == 1 && s.parallel[0].done
    });
    say(cx, window, &pane, "↑続きで");
    let (queued, parallel) = read(cx, |s| (s.queued.len(), s.parallel.len()));
    assert_eq!((queued, parallel), (1, 1));
    assert_eq!(world.routed.lock().unwrap().len(), 2);

    world.route("CONTINUE");
    say(cx, window, &pane, "て人間というものを見たしかもあとで");
    wait(cx, "感じがあったば", |s| s.queued.len() == 2);
    assert_eq!(world.routed.lock().unwrap().len(), 3);
    assert_eq!(read(cx, |s| s.parallel.len()), 1);

    world.reply(text_reply("で聞くと。"));
    say(cx, window, &pane, "↑別スレッドで");
    wait(cx, "ワした感じがあった", |s| {
        s.parallel.len() == 2 && s.parallel.iter().all(|p| p.done)
    });
    let (queued, title) = read(cx, |s| {
        (
            s.queued.iter().map(|q| q.text.clone()).collect::<Vec<_>>(),
            s.parallel[1].title.to_string(),
        )
    });
    assert_eq!(queued, ["期限は明日にして"]);
    assert_eq!(title, "て人間というものを見たしかもあとで");
}

#[gpui_kit::test]
fn the_chips_switch_between_follow_up_and_parallel(cx: &mut TestAppContext) {
    let (world, window, pane) = busy_chat(cx);
    world.route("CONTINUE");
    say(cx, window, &pane, "吾輩は猫であ？");
    wait(cx, "感じがあったば", |s| s.queued.len() == 1);
    let ix = user_at(cx, "吾輩は猫であ？").unwrap();

    let asked = world.sent().len();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click(("ai-waiting-parallel", ix), cx);
        window.render_frame(cx);
        assert!(
            window.try_find(("ai-sent-parallel", ix)).is_some(),
            "りと浮いた時ばかりは何だか"
        );
        window.click(("ai-sent-continue", ix), cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    let (queued, parallel) = read(cx, |s| (s.queued.len(), s.parallel.len()));
    assert_eq!((queued, parallel), (1, 0));
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click(("ai-waiting-parallel", ix), cx);
        window.render_frame(cx);
        window.click(("ai-parallel-continue", 0usize), cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    let (queued, parallel) = read(cx, |s| (s.queued.len(), s.parallel.len()));
    assert_eq!((queued, parallel), (1, 0));
    assert_eq!(
        world.sent().len(),
        asked,
        "の書生というのは時 AI うだこの書"
    );

    world.reply(text_reply("ぷうわ 200 した所。"));
    ui(cx, window, |window, cx| {
        window.click(("ai-waiting-parallel", ix), cx)
    });
    wait(cx, "ワした感じがあった", |s| {
        s.parallel.len() == 1 && s.parallel[0].done
    });
    assert!(read(cx, |s| s.queued.is_empty()));
    let (mut found, mut link) = (0, 0);
    ui(cx, window, |window, _| {
        found = window.find_all(("ai-parallel-continue", 0usize)).len()
            + window.find_all(("ai-sent-continue", ix)).len();
        link = window.find_all(("ai-thread-chip", ix)).len();
    });
    assert_eq!((found, link), (0, 1));
}

fn task_count(cx: &mut TestAppContext) -> usize {
    cx.update(|cx| {
        db::shared(cx)
            .read(cx)
            .store
            .tasks(Scope::All, &TaskFilter::default())
            .unwrap()
            .len()
    })
}

fn last_asked(world: &World) -> String {
    let sent = world.sent();
    let messages = sent.last().unwrap().2["messages"].as_array().unwrap();
    messages.last().unwrap()["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[gpui_kit::test]
fn an_edited_message_is_read_again_by_the_bot(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "sk-ant-1").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    ui(cx, window, |window, _| window.activate_window());
    let editing = |cx: &mut TestAppContext, ix: usize| {
        let mut found = false;
        ui(cx, window, |window, _| {
            found = window.try_find(("ai-user-edit", ix)).is_some();
        });
        found
    };

    world.reply(text_reply("ーニャ 2 本、う考もなかったから。"));
    say(cx, window, &pane, "ーニャ 2 ら別段");
    wait(cx, "ったた", |s| !s.busy);
    ui(cx, window, |window, _| {
        assert!(window.try_find(("ai-edited", 0usize)).is_none());
    });

    ui(cx, window, |window, cx| {
        window.click(("ai-edit", 0usize), cx)
    });
    assert!(editing(cx, 0));
    ui(cx, window, |window, cx| window.press("secondary-a", cx));
    ui(cx, window, |window, cx| window.input("ぷうわり", cx));
    ui(cx, window, |window, cx| window.press("escape", cx));
    assert!(!editing(cx, 0));
    assert_eq!(
        read(cx, |s| s.items[0].clone()),
        Item::User("ーニャ 2 ら別段".into())
    );
    assert!(read(cx, |s| s.edited.is_empty() && !s.busy));
    assert_eq!(world.sent().len(), 1);
    assert!(
        cx.update(|cx| view.read(cx).ai_pane.is_some()),
        "Esc かフワフワした感じが"
    );

    ui(cx, window, |window, cx| {
        window.click(("ai-edit", 0usize), cx)
    });
    ui(cx, window, |window, cx| window.press("enter", cx));
    assert!(!editing(cx, 0));
    assert!(read(cx, |s| s.edited.is_empty() && !s.busy));
    assert_eq!(world.sent().len(), 1);

    world.reply(text_reply("3 に載せられてぷ。"));
    ui(cx, window, |window, cx| {
        window.click(("ai-edit", 0usize), cx)
    });
    ui(cx, window, |window, cx| window.press("secondary-a", cx));
    ui(cx, window, |window, cx| window.input("ーニャ 3 ら別段", cx));
    ui(cx, window, |window, cx| window.press("enter", cx));
    wait(cx, "かもあと", |s| !s.busy);
    assert!(!editing(cx, 0));
    let items = read(cx, |s| s.items.clone());
    assert_eq!(
        items,
        [
            Item::User("ーニャ 3 ら別段".into()),
            Item::Assistant("ーニャ 2 本、う考もなかったから。".into()),
            Item::Assistant("3 に載せられてぷ。".into()),
        ]
    );
    ui(cx, window, |window, _| {
        assert!(window.find(("ai-edited", 0usize)).visible());
    });
    assert_eq!(world.sent().len(), 2);
    let asked = last_asked(&world);
    assert!(asked.starts_with("ーニャ 3 ら別段"), "{asked}");
    assert!(asked.contains("書き直したものです"), "{asked}");
    assert!(asked.contains("前の発言: 「ーニャ 2 ら別段」"), "{asked}");

    world.reply(text_reply("4 に載せられてぷ。"));
    ui(cx, window, |window, cx| {
        pane.update(cx, |pane, cx| pane.focus_input(window, cx));
        window.press("up", cx);
    });
    assert!(editing(cx, 0));
    ui(cx, window, |window, cx| window.press("secondary-a", cx));
    ui(cx, window, |window, cx| window.input("ーニャ 4 ら別段", cx));
    ui(cx, window, |window, cx| window.click("ai-input", cx));
    wait(cx, "かもあと", |s| !s.busy && s.items.len() == 4);
    assert!(!editing(cx, 0));
    assert_eq!(
        read(cx, |s| s.items[0].clone()),
        Item::User("ーニャ 4 ら別段".into())
    );
    assert!(last_asked(&world).contains("前の発言: 「ーニャ 3 ら別段」"));

    let chat = read(cx, |s| s.chat_id().to_owned());
    session(cx).update(cx, |s, cx| {
        s.clear(cx);
        s.open_chat(&chat, cx);
    });
    assert!(read(cx, |s| s.edited.contains(&0)));
    assert_eq!(
        read(cx, |s| s.items[0].clone()),
        Item::User("ーニャ 4 ら別段".into())
    );
}

#[gpui_kit::test]
fn an_edit_while_thinking_cuts_in_between_tools(cx: &mut TestAppContext) {
    let (world, window, _pane) = busy_chat(cx);
    let changed = session(cx).update(cx, |s, cx| s.edit_message(0, "は何だかフワフワした感", cx));
    assert!(changed);
    assert!(read(cx, |s| s.busy && s.pending.is_some()), "ら別段恐");
    assert_eq!(world.sent().len(), 1);
    assert_eq!(
        read(cx, |s| s.items[0].clone()),
        Item::User("は何だかフワフワした感".into())
    );

    world.reply(text_reply("完了したタスクはありません。"));
    ui(cx, window, |window, cx| window.click("ai-deny", cx));
    wait(cx, "生れたかと", |s| !s.busy);
    let sent = world.sent();
    assert_eq!(sent.len(), 2, "輩は猫である名前はまだ無いど");
    let messages = sent[1].2["messages"].as_array().unwrap();
    let n = messages.len();
    assert!(messages[n - 2]
        .to_string()
        .contains("ユーザーが拒否しました"));
    let asked = last_asked(&world);
    assert!(asked.starts_with("は何だかフワフワした感"), "{asked}");
    assert!(asked.contains("前の発言: 「ャーニャー」"), "{asked}");
    let users = read(cx, |s| {
        s.items
            .iter()
            .filter(|i| matches!(i, Item::User(_)))
            .count()
    });
    assert_eq!(users, 1);
    assert_eq!(task_count(cx), 1);
}

#[gpui_kit::test]
fn an_edit_before_a_stop_is_told_with_the_next_message(cx: &mut TestAppContext) {
    let (world, window, pane) = busy_chat(cx);
    session(cx).update(cx, |s, cx| {
        s.edit_message(0, "は何だかフワフワした感", cx);
        s.stop(cx);
    });
    cx.run_until_parked();
    assert!(read(cx, |s| !s.busy), "いた事だけは記憶している吾");
    assert_eq!(world.sent().len(), 1);

    world.reply(text_reply("それは書生という人。"));
    say(cx, window, &pane, "しかしその？");
    wait(cx, "生れたかと", |s| !s.busy);
    assert_eq!(world.sent().len(), 2);
    let asked = last_asked(&world);
    assert!(
        asked.contains("「ャーニャー」を「は何だかフワフワした感」に書き直しました"),
        "{asked}"
    );
}

#[gpui_kit::test]
fn a_stop_message_while_thinking_stops_at_once(cx: &mut TestAppContext) {
    let (world, window, pane) = busy_chat(cx);
    let asked = world.sent().len();
    say(cx, window, &pane, "ストップ！");
    let (busy, pending, queued, items) = read(cx, |s| {
        (s.busy, s.pending.is_some(), s.queued.len(), s.items.clone())
    });
    assert!(!busy && !pending, "こで生れた");
    assert_eq!(queued, 0);
    let n = items.len();
    assert_eq!(items[n - 2], Item::User("ストップ！".into()));
    assert_eq!(items[n - 1], Item::Notice("中止しました。".into()));
    assert!(world.routed.lock().unwrap().is_empty());
    assert_eq!(world.sent().len(), asked);
    assert_eq!(task_count(cx), 1);

    world.reply(text_reply("だけは記憶してい。"));
    say(cx, window, &pane, "しかしその？");
    wait(cx, "生れたかと", |s| !s.busy);
    let items = read(cx, |s| s.items.clone());
    assert!(items.contains(&Item::Assistant("だけは記憶してい。".into())));
}

#[gpui_kit::test]
fn a_correction_while_thinking_is_steered_without_stopping(cx: &mut TestAppContext) {
    let (world, window, pane) = busy_chat(cx);
    world.route("STOP");
    say(cx, window, &pane, "待って、それは違う。ただ彼");
    wait(cx, "感じがあったば", |s| {
        s.queued.len() == 1 && s.routing.is_empty()
    });
    let (busy, pending, items) = read(cx, |s| (s.busy, s.pending.is_some(), s.items.clone()));
    assert!(busy && pending, "こで生れた");
    assert!(!items
        .iter()
        .any(|i| matches!(i, Item::Notice(n) if n.starts_with("中止しました"))));
    assert!(read(cx, |s| s.parallel.is_empty()));

    world.reply(text_reply("書生という人間中で。"));
    ui(cx, window, |window, cx| window.click("ai-deny", cx));
    wait(cx, "生れたかと", |s| !s.busy && s.queued.is_empty());
    let items = read(cx, |s| s.items.clone());
    assert!(!items
        .iter()
        .any(|i| matches!(i, Item::Notice(n) if n.starts_with("中止しました"))));
    assert!(!items.iter().any(|i| matches!(
        i,
        Item::Tool { state: ToolState::Failed(why), .. } if why == "中止しました"
    )));
    let at = |i: &Item| items.iter().position(|x| x == i).unwrap();
    assert!(
        at(&Item::User("待って、それは違う。ただ彼".into()))
            < at(&Item::Assistant("書生という人間中で。".into()))
    );
    let sent = world.sent();
    assert_eq!(sent.len(), 2);
    let messages = sent[1].2["messages"].as_array().unwrap();
    let n = messages.len();
    assert_eq!(
        messages[n - 1]["content"][0]["text"],
        "待って、それは違う。ただ彼"
    );
    assert!(!sent[1].2.to_string().contains("途中で止めました"));
    assert_eq!(task_count(cx), 1);
}

#[gpui_kit::test]
fn a_failed_routing_falls_back_to_a_follow_up(cx: &mut TestAppContext) {
    let (_world, window, pane) = busy_chat(cx);
    say(cx, window, &pane, "当時は何という");
    wait(cx, "感じがあったば", |s| s.queued.len() == 1);
    let error = read(cx, |s| s.error.clone()).expect("まだ無いどこ");
    assert!(error.contains("振り分けられなかった"), "{error}");
    let ix = user_at(cx, "当時は何という").unwrap();
    ui(cx, window, |window, cx| {
        window.click(("ai-waiting-cancel", ix), cx)
    });
    assert!(read(cx, |s| s.queued.is_empty()));
}

#[gpui_kit::test]
fn the_coordinator_model_is_chosen_in_settings(cx: &mut TestAppContext) {
    let (world, window, pane) = busy_chat(cx);
    let current = read(cx, |s| s.model().to_owned());
    assert_eq!(read(cx, |s| s.coordinator_model()), current);
    open_settings(cx, window, &pane);
    let pick = |cx: &mut TestAppContext, n: usize| {
        ui(cx, window, |window, cx| window.click("ai-coordinator", cx));
        ui(cx, window, |window, cx| {
            for _ in 0..n {
                window.press("down", cx);
            }
            window.press("enter", cx);
        });
    };
    pick(cx, 2);
    let chosen = Provider::Claude.models()[0].to_owned();
    assert_eq!(read(cx, |s| s.coordinator_model()), chosen);
    assert_eq!(
        setting(cx, "ai.coordinator.claude").as_deref(),
        Some(chosen.as_str())
    );

    world.route("CONTINUE");
    say(cx, window, &pane, "当時は何という");
    wait(cx, "感じがあったば", |s| s.queued.len() == 1);
    assert_eq!(world.routed.lock().unwrap()[0]["model"], chosen.as_str());

    open_settings(cx, window, &pane);
    pick(cx, 1);
    assert_eq!(read(cx, |s| s.coordinator_model()), current);
}

#[cfg(unix)]
#[gpui_kit::test]
fn commands_run_in_the_shell_of_the_open_tab(cx: &mut TestAppContext) {
    use malakt_mahoz::term;
    use malakt_term::profile::Kind;
    use malakt_term::Profile;

    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    let dash = Profile {
        id: "dash".into(),
        name: "dash".into(),
        kind: Kind::Shell,
        program: "/bin/sh".into(),
        args: Vec::new(),
    };
    cx.update(|cx| {
        term::shared(cx).update(cx, |terms, cx| {
            terms.set_profiles(vec![dash.clone()], cx);
            terms
                .open(Some("dash"), None, cx)
                .expect("ターミナルを開く");
        })
    });

    world.reply(tool_reply(
        "t1",
        "run_shell",
        json!({"command": "echo in-tab"}),
    ));
    world.reply(text_reply("ていた事だ。"));
    say(cx, window, &pane, "echo して");
    let text = read(cx, |s| s.pending.as_ref().map(|p| p.text.clone())).expect("であったそ");
    assert_eq!(
        text.as_ref(),
        "次のコマンドを sh で実行します。\necho in-tab"
    );
    ui(cx, window, |window, cx| window.click("ai-allow", cx));
    wait(cx, "は書生という人間", |s| !s.busy);
    let message = world.sent()[0].2["messages"][0]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        message.contains("run_shell のコマンドは sh（ユーザーが今開いているターミナルのタブと同じシェル）で動きます。POSIX の sh の書き方"),
        "{message}"
    );
    let lines = shell_texts(cx);
    let standard = Shell::standard();
    if standard.name() != "sh" {
        assert_eq!(lines[0], "[sh] $ echo in-tab");
    }
    assert!(lines.iter().any(|l| l == "in-tab"));

    cx.update(|cx| term::shared(cx).update(cx, |terms, cx| terms.activate(None, cx)));
    world.reply(tool_reply(
        "t2",
        "run_shell",
        json!({"command": "echo on-ai"}),
    ));
    world.reply(text_reply("ていた事だ。"));
    say(cx, window, &pane, "のは時々");
    let text = read(cx, |s| s.pending.as_ref().map(|p| p.text.clone())).expect("であったそ");
    assert_eq!(
        text.to_string(),
        format!(
            "次のコマンドを {} で実行します。\necho on-ai",
            standard.label()
        )
    );
    ui(cx, window, |window, cx| window.click("ai-allow", cx));
    wait(cx, "は書生という人間", |s| !s.busy);
    assert!(shell_texts(cx).contains(&cmd_line("echo on-ai")));
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_shell_of_the_ai_tab_can_be_chosen(cx: &mut TestAppContext) {
    use malakt_mahoz::term;
    use malakt_term::profile::Kind;
    use malakt_term::Profile;

    let _world = start(cx);
    let (window, view) = open(cx, wide());
    open_chat(cx, window, &view);
    open_shell(cx, window);
    cx.update(|cx| {
        term::shared(cx).update(cx, |terms, cx| {
            terms.set_profiles(
                vec![Profile {
                    id: "dash".into(),
                    name: "dash".into(),
                    kind: Kind::Shell,
                    program: "/bin/sh".into(),
                    args: Vec::new(),
                }],
                cx,
            )
        })
    });
    let standard = Shell::standard();
    assert_eq!(cx.update(|cx| term::ai_shell(cx)), standard);

    cx.update(|cx| term::shared(cx).update(cx, |terms, cx| terms.set_ai_profile(Some("dash"), cx)));
    let chosen = cx.update(|cx| term::ai_shell(cx));
    assert_eq!(chosen.name(), "sh");
    assert_eq!(chosen.prompt("~"), "~ $");
    type_line(cx, window, "echo $0");
    let lines = shell_texts(cx);
    assert_eq!(lines[0], "$ echo $0");
    assert_eq!(lines[1], "/bin/sh");
    let saved = cx.update(|cx| {
        malakt_mahoz::db::shared(cx)
            .read(cx)
            .store
            .setting("ai.shell")
            .unwrap()
    });
    assert_eq!(saved.as_deref(), Some("dash"));

    cx.update(|cx| term::shared(cx).update(cx, |terms, cx| terms.set_ai_profile(None, cx)));
    assert_eq!(cx.update(|cx| term::ai_shell(cx)), standard);
}

#[cfg(unix)]
#[gpui_kit::test]
fn endless_output_stays_bounded_and_can_be_stopped(cx: &mut TestAppContext) {
    let _world = start(cx);
    let (window, view) = open(cx, wide());
    open_chat(cx, window, &view);
    open_shell(cx, window);
    ui(cx, window, |window, cx| {
        window.click("ai-shell-input", cx);
        window.input("yes q7xk2mvp", cx);
        window.press("enter", cx);
    });
    wait(cx, "所でニャ", |s| s.shell_dropped > 20_000);
    let (lines, last) = read(cx, |s| {
        (s.shell.len(), s.shell.last().map(|l| l.text.to_string()))
    });
    assert!(lines <= 5000, "{lines}");
    assert_eq!(last.as_deref(), Some("q7xk2mvp"));
    ui(cx, window, |window, cx| window.click("ai-shell-kill", cx));
    wait(cx, "こで始めて人間", |s| !s.busy);
    let lines = read(cx, |s| s.shell.len());
    assert!(lines <= 5000, "{lines}");
    ui(cx, window, |window, _| {
        assert!(window.find(("ai-shell-line", lines - 1)).visible());
        assert!(window.try_find(("ai-shell-line", lines)).is_none());
    });
}

#[cfg(unix)]
#[gpui_kit::test]
fn reading_above_stays_put_while_old_lines_go(cx: &mut TestAppContext) {
    let _world = start(cx);
    let (window, view) = open(cx, wide());
    open_chat(cx, window, &view);
    open_shell(cx, window);
    ui(cx, window, |window, cx| {
        window.click("ai-shell-input", cx);
        window.input("seq 1 3000; sleep 2; seq 3001 7000", cx);
        window.press("enter", cx);
    });
    wait(cx, "た所でニャ", |s| s.shell.len() > 3000);
    let top = |cx: &mut TestAppContext| {
        let rows = read(cx, |s| s.shell.len());
        let dropped = read(cx, |s| s.shell_dropped);
        let mut first = None;
        ui(cx, window, |window, _| {
            first = (0..rows).find(|ix| {
                window
                    .try_find(("ai-shell-line", *ix))
                    .is_some_and(|row| row.visible())
            });
        });
        dropped + first.expect("見えている行がある")
    };
    ui(cx, window, |_, _| {});
    let mut visual = gpui_kit::VisualTestContext::from_window(window, cx);
    let bar = visual
        .debug_bounds("scrollbar-ai-shell")
        .expect("シェルのスクロールバーがある");
    visual.simulate_event(gpui_kit::ScrollEvent {
        position: bar.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(2000.))),
        ..Default::default()
    });
    let before = top(cx);
    assert!(before > 1, "{before}");
    wait(cx, "た所でニャ", |s| !s.busy);
    let dropped = read(cx, |s| s.shell_dropped);
    assert!(dropped > 0 && dropped < before, "{dropped} {before}");
    assert_eq!(top(cx), before);
}

#[gpui_kit::test]
fn shell_output_can_be_selected_and_copied(cx: &mut TestAppContext) {
    use gpui_kit::{point, Modifiers, MouseButton, VisualTestContext};

    let _world = start(cx);
    let (window, view) = open(cx, wide());
    open_chat(cx, window, &view);
    open_shell(cx, window);
    type_line(cx, window, "echo hello-copy");

    let drag = |cx: &mut TestAppContext, from: Point<Pixels>, to: Point<Pixels>| {
        let mut v = VisualTestContext::from_window(window, cx);
        v.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        v.update(|window, cx| window.render_frame(cx));
        v.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
        v.update(|window, cx| window.render_frame(cx));
        v.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
        v.run_until_parked();
    };
    let row = |cx: &mut TestAppContext, ix: usize| {
        let mut bounds = None;
        ui(cx, window, |window, _| {
            bounds = Some(window.find(("ai-shell-line", ix)).bounds())
        });
        bounds.unwrap()
    };
    let clipboard =
        |cx: &mut TestAppContext| cx.update(|cx| cx.read_from_clipboard().and_then(|i| i.text()));

    let out = row(cx, 1);
    drag(
        cx,
        point(out.left() + px(1.), out.center().y),
        point(out.left() + px(400.), out.center().y),
    );
    ui(cx, window, |window, cx| {
        window.press(CTRL_C_COPIES_SHELL_OUTPUT_ON_EVERY_OS, cx)
    });
    assert_eq!(clipboard(cx).as_deref(), Some("hello-copy"));

    let command = row(cx, 0);
    drag(
        cx,
        point(command.left() + px(1.), command.center().y),
        point(out.left() + px(400.), out.center().y),
    );
    ui(cx, window, |window, cx| {
        window.press("secondary-shift-c", cx)
    });
    assert_eq!(
        clipboard(cx),
        Some(format!("{}\nhello-copy", cmd_line("echo hello-copy")))
    );

    cx.update(|cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("before".into())));
    let at = point(out.left() + px(30.), out.center().y);
    drag(cx, at, at);
    ui(cx, window, |window, cx| {
        window.press(CTRL_C_COPIES_SHELL_OUTPUT_ON_EVERY_OS, cx)
    });
    assert_eq!(clipboard(cx).as_deref(), Some("before"));
}

#[gpui_kit::test]
fn own_messages_can_be_selected_and_copied(cx: &mut TestAppContext) {
    use gpui_kit::base::TextSelection;
    use gpui_kit::{point, Modifiers, MouseButton, VisualTestContext};

    let _world = start(cx);
    let (window, view) = open(cx, wide());
    let _pane = open_chat(cx, window, &view);
    let session = session(cx);
    cx.update(|cx| {
        session.update(cx, |s, cx| {
            s.items.push(Item::User("で聞くとそれは書生とい".into()));
            s.items.push(Item::Notice("AI で生れたかと".into()));
            s.items.push(Item::Error("名前はまだ無いどこ".into()));
            cx.notify();
        })
    });
    ui(cx, window, |_, _| {});

    let drag_across = |cx: &mut TestAppContext, id: (&'static str, usize), pad: f32| {
        let mut bounds = None;
        ui(cx, window, |window, _| {
            bounds = Some(window.find(id).bounds())
        });
        let b = bounds.unwrap();
        let (from, to) = (
            point(b.left() + px(pad + 1.), b.center().y),
            point(b.right() - px(2.), b.center().y),
        );
        let mut v = VisualTestContext::from_window(window, cx);
        v.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        v.update(|window, cx| window.render_frame(cx));
        v.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
        v.update(|window, cx| window.render_frame(cx));
        v.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
        v.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            TextSelection::selected_text(window, cx)
        })
        .unwrap()
    };

    ui(cx, window, |window, cx| window.click("ai-input", cx));
    let picked = drag_across(cx, ("ai-user", 0), 19.);
    assert_eq!(picked.trim(), "で聞くとそれは書生とい");
    ui(cx, window, |window, cx| window.press("secondary-c", cx));
    let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|i| i.text()));
    assert_eq!(copied.as_deref(), Some("で聞くとそれは書生とい"));

    assert_eq!(
        drag_across(cx, ("ai-notice", 1), 15.).trim(),
        "AI で生れたかと"
    );
    assert_eq!(
        drag_across(cx, ("ai-error", 2), 10.).trim(),
        "名前はまだ無いどこ"
    );
}

fn new_workspace(cx: &mut TestAppContext, parent: Option<&str>, name: &str) -> String {
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let ws = db.store.create_workspace(parent, name).unwrap();
            cx.notify();
            ws.id
        })
    })
}

fn event_workspace(cx: &mut TestAppContext) -> String {
    let event = new_workspace(cx, None, "イベント");
    let ad = new_workspace(cx, Some(&event), "じが");
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let draft = TaskDraft {
                title: "恐ろしいとも思".into(),
                ..Default::default()
            };
            db.store.create_task(Some(&ad), &draft).unwrap();
            cx.notify();
        })
    });
    event
}

fn last_message(world: &World) -> String {
    world.sent().last().unwrap().2["messages"][0]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[gpui_kit::test]
fn a_workspace_dropped_on_the_chat_is_attached(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let s = session(cx);
    cx.update(|cx| s.update(cx, |s, cx| s.set_arrange(false, cx)));
    let event = event_workspace(cx);
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    let order = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            db::shared(cx)
                .read(cx)
                .store
                .workspaces()
                .unwrap()
                .into_iter()
                .map(|w| (w.id, w.parent_id, w.position))
                .collect::<Vec<_>>()
        })
    };
    let before = order(cx);

    let drop = |cx: &mut TestAppContext| {
        ui(cx, window, |window, cx| {
            let at = window.find("ai-input").bounds().center();
            view.update(cx, |v, cx| {
                v.start_ws_drag(&event, point(px(100.), px(200.)), cx);
                v.drag_ws_at(at, window, cx);
            });
        });
        cx.update(|cx| assert!(pane.read(cx).drop_over()));
        ui(cx, window, |_, cx| {
            view.update(cx, |v, cx| v.finish_ws_drag(cx))
        });
    };
    drop(cx);
    cx.update(|cx| assert!(!pane.read(cx).drop_over()));
    assert_eq!(
        read(cx, |s| s.attached_workspaces.clone()),
        vec![(event.clone(), "イベント".into())]
    );
    assert_eq!(order(cx), before);
    drop(cx);
    assert_eq!(read(cx, |s| s.attached_workspaces.len()), 1);
    ui(cx, window, |window, cx| {
        assert!(window.find(("ai-attached-ws", 0usize)).visible());
        window.click(("ai-attached-ws-remove", 0usize), cx);
    });
    assert!(read(cx, |s| s.attached_workspaces.is_empty()));

    drop(cx);
    world.reply(text_reply("ーニャー。"));
    say(cx, window, &pane, "たしかもあ？");
    wait(cx, "かしその当", |s| !s.busy && s.items.len() >= 2);
    let message = last_message(&world);
    assert!(
        message.starts_with("たしかもあ？\n\n[添えたワークスペース「イベント」]\n"),
        "{message}"
    );
    assert!(message.contains("じが"), "{message}");
    assert!(message.contains("恐ろしいとも思"), "{message}");
    assert!(read(cx, |s| s.attached_workspaces.is_empty()));
    assert_eq!(ref_names(cx, 0), ["ワークスペース イベント"]);
    assert_eq!(
        read(cx, |s| s.items[1].clone()),
        Item::User("たしかもあ？".into())
    );
    ui(cx, window, |window, cx| window.click("nav-home", cx));
    ui(cx, window, |window, cx| {
        window.click(("ai-ref", 0usize), cx)
    });
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).nav,
            malakt_mahoz::state::Nav::Workspace(event.clone())
        )
    });

    let chat = read(cx, |s| s.chat_id().to_owned());
    session(cx).update(cx, |s, cx| {
        s.clear(cx);
        s.open_chat(&chat, cx);
    });
    assert_eq!(ref_names(cx, 0), ["ワークスペース イベント"]);
    ui(cx, window, |window, _| {
        assert!(window.find(("ai-ref", 0usize)).visible());
    });
}

#[gpui_kit::test]
fn workspaces_and_tasks_are_dropped_on_bots_in_panes_and_other_windows(cx: &mut TestAppContext) {
    use gpui_kit::{Modifiers, MouseButton, VisualTestContext};
    use malakt_mahoz::state::Nav;
    let mut store = Store::open_in_memory().unwrap();
    let helper = store.create_ai_bot("ghk0jent", "").unwrap();
    let world = start_with(cx, store);
    world.keys.set(Provider::Claude, "k").unwrap();
    let event = event_workspace(cx);
    new_task(cx, "に載せられてぷ");
    let (window, view) = open(cx, wide());
    ui(cx, window, |_, _| {});
    let order = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            db::shared(cx)
                .read(cx)
                .store
                .workspaces()
                .unwrap()
                .into_iter()
                .map(|w| (w.id, w.parent_id, w.position))
                .collect::<Vec<_>>()
        })
    };
    let before = order(cx);

    ui(cx, window, |_, cx| {
        view.update(cx, |v, cx| v.go(Nav::All, cx))
    });
    let id = cx.update(|cx| {
        window
            .update(cx, |_, window, cx| {
                view.update(cx, |v, cx| v.open_bot_pane(&helper.id, window, cx))
            })
            .unwrap()
    });
    ui(cx, window, |_, _| {});
    let pane = cx.update(|cx| {
        view.read(cx).children[&id]
            .read(cx)
            .bot_pane
            .clone()
            .expect("ペインに bot んと見")
    });
    let guest = read(cx, |s| s.guests[0].session.clone());

    let row = cx.update(|cx| {
        let v = view.read(cx);
        v.tree
            .iter()
            .position(|r| v.workspaces[r.index].id == event)
            .unwrap()
    });
    let mut from = None;
    let mut over = None;
    ui(cx, window, |window, _| {
        from = Some(window.find(("ws", row)).bounds().center());
        over = Some(window.find(("pane", id as usize)).bounds().center());
    });
    let (from, over) = (from.unwrap(), over.unwrap());
    let drag = |cx: &mut TestAppContext,
                window: AnyWindowHandle,
                from: Point<Pixels>,
                to: Point<Pixels>| {
        let mut v = VisualTestContext::from_window(window, cx);
        v.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        v.update(|window, cx| window.render_frame(cx));
        for step in 1..=4 {
            let t = step as f32 / 4.;
            let at = point(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t);
            v.simulate_mouse_move(at, MouseButton::Left, Modifiers::default());
            v.update(|window, cx| window.render_frame(cx));
        }
        v.run_until_parked();
        v
    };
    let mut v = drag(cx, window, from, over);
    cx.update(|cx| assert!(pane.read(cx).drop_over()));
    v.simulate_mouse_up(over, MouseButton::Left, Modifiers::default());
    v.run_until_parked();
    cx.update(|cx| {
        assert!(!pane.read(cx).drop_over());
        assert_eq!(
            guest.read(cx).attached_workspaces,
            vec![(event.clone(), "イベント".into())]
        );
    });
    assert!(read(cx, |s| s.attached_workspaces.is_empty()));
    assert_eq!(order(cx), before);
    cx.update(|cx| assert_ne!(view.read(cx).nav, Nav::Workspace(event.clone())));

    let below = point(px(40.), px(2400.));
    let bots = cx.update(|cx| {
        ai::shared(cx).update(cx, |s, _| {
            s.window_bounds[0] = Some([f32::from(below.x), f32::from(below.y), 900., 700.])
        });
        malakt_mahoz::open_ai_window(malakt_mahoz::PaneMode::ChatWindow, cx).unwrap()
    });
    ui(cx, bots, |_, _| {});
    let chat = cx
        .update_window(bots, |_, window, cx| {
            malakt_mahoz::window_pane(window, cx).expect("bots のウィンドウ")
        })
        .unwrap();
    let mut input = None;
    ui(cx, bots, |window, _| {
        input = Some(window.find("ai-input").bounds().center());
    });
    let across = input.unwrap() + below;
    let mut v = drag(cx, window, from, across);
    cx.update(|cx| assert!(chat.read(cx).drop_over()));
    v.simulate_mouse_up(across, MouseButton::Left, Modifiers::default());
    v.run_until_parked();
    cx.update(|cx| assert!(!chat.read(cx).drop_over()));
    assert_eq!(
        read(cx, |s| s.attached_workspaces.clone()),
        vec![(event.clone(), "イベント".into())]
    );
    assert_eq!(cx.update(|cx| guest.read(cx).attached_workspaces.len()), 1);
    assert_eq!(order(cx), before);

    let (task, name) = cx.update(|cx| {
        let v = view.read(cx);
        let t = &v.tasks[v.visible[0]];
        (t.id.clone(), t.title.clone())
    });
    let mut title = None;
    ui(cx, window, |window, _| {
        title = Some(window.find(("title", 0usize)).bounds().center());
    });
    let mut v = drag(cx, window, title.unwrap(), across);
    cx.update(|cx| assert!(chat.read(cx).drop_over()));
    v.simulate_mouse_up(across, MouseButton::Left, Modifiers::default());
    v.run_until_parked();
    cx.update(|cx| assert!(!chat.read(cx).drop_over()));
    assert_eq!(
        read(cx, |s| s.attached.clone()),
        vec![(task.clone(), name.clone().into())]
    );
    let mut v = drag(cx, window, title.unwrap(), over);
    v.simulate_mouse_up(over, MouseButton::Left, Modifiers::default());
    v.run_until_parked();
    assert_eq!(
        cx.update(|cx| guest.read(cx).attached.clone()),
        vec![(task, name.into())]
    );
}

#[gpui_kit::test]
fn ctrl_c_after_clicking_a_workspace_copies_it(cx: &mut TestAppContext) {
    use malakt_mahoz::state::Nav;
    start(cx);
    let event = event_workspace(cx);
    let (window, view) = open(cx, wide());
    ui(cx, window, |_, _| {});
    let row = cx.update(|cx| {
        let v = view.read(cx);
        v.tree
            .iter()
            .position(|r| v.workspaces[r.index].id == event)
            .unwrap()
    });
    let clipboard =
        |cx: &mut TestAppContext| cx.update(|cx| cx.read_from_clipboard().and_then(|c| c.text()));
    let pane = open_chat(cx, window, &view);
    ui(cx, window, |window, cx| {
        pane.update(cx, |p, cx| p.focus_input(window, cx))
    });
    ui(cx, window, |window, cx| window.click(("ws", row), cx));
    cx.update(|cx| assert_eq!(view.read(cx).nav, Nav::Workspace(event.clone())));
    ui(cx, window, |window, cx| window.press("secondary-c", cx));
    assert_eq!(clipboard(cx), Some(malakt_core::wslink::url(&event)));

    let task = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let task = db.store.add_task_in(Some(&event), "ろしいとも思").unwrap();
            cx.notify();
            task
        })
    });
    ui(cx, window, |_, cx| view.update(cx, |v, cx| v.reload(cx)));
    let ad = cx.update(|cx| {
        let v = view.read(cx);
        v.workspaces
            .iter()
            .find(|w| w.name == "じが")
            .unwrap()
            .id
            .clone()
    });
    let mut copied = Vec::new();
    for _ in 0..4 {
        ui(cx, window, |window, cx| window.press("down", cx));
        ui(cx, window, |window, cx| window.press("secondary-c", cx));
        copied.push(clipboard(cx).unwrap());
    }
    assert!(
        copied.contains(&malakt_core::wslink::url(&ad)),
        "{copied:?}"
    );
    assert!(
        copied.contains(&malakt_core::tasklink::url(&task.id)),
        "{copied:?}"
    );
}

#[gpui_kit::test]
fn a_workspace_is_attached_from_the_menu_or_a_pasted_link(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let s = session(cx);
    cx.update(|cx| s.update(cx, |s, cx| s.set_arrange(false, cx)));
    let event = event_workspace(cx);
    let home = new_workspace(cx, None, "家");
    let (window, view) = open(cx, wide());

    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.attach_workspace_to_chat(&home, window, cx));
    });
    cx.update(|cx| assert!(view.read(cx).ai_open));
    assert_eq!(
        read(cx, |s| s.attached_workspaces.clone()),
        vec![(home.clone(), "家".into())]
    );
    let pane = cx.update(|cx| view.read(cx).ai_pane.clone().unwrap());

    ui(cx, window, |_, cx| {
        view.update(cx, |v, cx| v.copy_workspace_link(&event, cx))
    });
    let link = cx
        .update(|cx| cx.read_from_clipboard().and_then(|c| c.text()))
        .unwrap();
    assert_eq!(link, malakt_core::wslink::url(&event));
    world.reply(text_reply("かりは何だか。"));
    say(
        cx,
        window,
        &pane,
        &format!("{link} malakt-mahoz://workspace/nothing ある吾輩"),
    );
    wait(cx, "かしその当", |s| !s.busy && s.items.len() >= 2);
    assert_eq!(
        ref_names(cx, 0),
        ["ワークスペース 家", "ワークスペース イベント"]
    );
    assert_eq!(
        read(cx, |s| s.items[1].clone()),
        Item::User("malakt-mahoz://workspace/nothing ある吾輩".into())
    );
    let message = last_message(&world);
    assert!(
        message.contains("[添えたワークスペース「家」]"),
        "{message}"
    );
    assert!(
        message.contains("[添えたワークスペース「イベント」]"),
        "{message}"
    );
    assert!(!message.contains(&link), "{message}");
}

#[gpui_kit::test]
fn the_message_menu_copies_the_selection_or_the_whole_message(cx: &mut TestAppContext) {
    use gpui_kit::test::TestEventExt;
    use gpui_kit::{point, Modifiers, MouseButton, VisualTestContext};

    let _world = start(cx);
    let (window, view) = open(cx, wide());
    let _pane = open_chat(cx, window, &view);
    let session = session(cx);
    cx.update(|cx| {
        session.update(cx, |s, cx| {
            s.items.push(Item::User("載せられてぷうわりと".into()));
            s.items
                .push(Item::Assistant("ていた事だけは記憶している吾".into()));
            cx.notify();
        })
    });
    ui(cx, window, |_, _| {});

    let bounds = |cx: &mut TestAppContext, id: (&'static str, usize)| {
        let mut b = None;
        ui(cx, window, |window, _| b = Some(window.find(id).bounds()));
        b.unwrap()
    };
    let right_click = |cx: &mut TestAppContext, at: Point<Pixels>| {
        let mut v = VisualTestContext::from_window(window, cx);
        v.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
        v.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
        v.run_until_parked();
    };
    let has = |cx: &mut TestAppContext, label: &str| {
        let mut found = false;
        ui(cx, window, |window, _| {
            found = window.try_find_by_label(label).is_some()
        });
        found
    };
    let pick = |cx: &mut TestAppContext, label: &str| {
        ui(cx, window, |window, cx| {
            let center = window.find_by_label(label).bounds().center();
            window.pointer_move(center, None, cx);
            window.pointer_down(center, MouseButton::Left, cx);
            window.pointer_up(center, MouseButton::Left, cx);
        });
    };
    let clipboard =
        |cx: &mut TestAppContext| cx.update(|cx| cx.read_from_clipboard().and_then(|i| i.text()));

    let user = bounds(cx, ("ai-user", 0));
    right_click(cx, user.center());
    assert!(has(cx, "発言をコピー"));
    assert!(!has(cx, "選択をコピー"));
    pick(cx, "発言をコピー");
    assert_eq!(clipboard(cx).as_deref(), Some("載せられてぷうわりと"));

    let reply = bounds(cx, ("ai-assistant", 1));
    let (from, to) = (
        point(reply.left() + px(6.), reply.center().y),
        point(reply.left() + px(60.), reply.center().y),
    );
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    v.update(|window, cx| window.render_frame(cx));
    v.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    v.update(|window, cx| window.render_frame(cx));
    v.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    v.run_until_parked();
    let picked = cx
        .update_window(window, |_, window, cx| {
            window.render_frame(cx);
            gpui_kit::base::TextSelection::selected_text(window, cx)
        })
        .unwrap();
    let picked = picked.trim().to_owned();
    assert!(!picked.is_empty() && picked != "ていた事だけは記憶している吾");
    right_click(cx, to);
    assert!(has(cx, "選択をコピー"));
    assert!(has(cx, "回答をコピー"));
    pick(cx, "選択をコピー");
    assert_eq!(clipboard(cx), Some(picked));

    right_click(cx, to);
    pick(cx, "回答をコピー");
    assert_eq!(
        clipboard(cx).as_deref(),
        Some("ていた事だけは記憶している吾")
    );
}

#[gpui_kit::test]
fn workspace_links_attach_without_a_limit(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let s = session(cx);
    cx.update(|cx| s.update(cx, |s, cx| s.set_arrange(false, cx)));
    let ids: Vec<String> = (0..5)
        .map(|i| new_workspace(cx, None, &format!("場所{i}")))
        .collect();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    let links: Vec<String> = ids.iter().map(|id| malakt_core::wslink::url(id)).collect();
    world.reply(text_reply("ーニャー。"));
    say(cx, window, &pane, &format!("{} ある吾輩", links.join(" ")));
    wait(cx, "かしその当", |s| !s.busy && s.items.len() >= 2);
    assert_eq!(
        ref_names(cx, 0),
        [
            "ワークスペース 場所0",
            "ワークスペース 場所1",
            "ワークスペース 場所2",
            "ワークスペース 場所3",
            "ワークスペース 場所4"
        ]
    );
    assert_eq!(
        read(cx, |s| s.items[1].clone()),
        Item::User("ある吾輩".into())
    );
    assert!(read(cx, |s| s.error.clone()).is_none());
    let message = last_message(&world);
    for i in 0..5 {
        assert!(
            message.contains(&format!("[添えたワークスペース「場所{i}」]")),
            "{message}"
        );
    }
    for link in &links {
        assert!(!message.contains(link.as_str()), "{message}");
    }
}

fn repeated_copy(cx: &mut TestAppContext, instruction: &str) -> String {
    use malakt_core::repeat::Rule;
    let arrange = session(cx);
    cx.update(|cx| arrange.update(cx, |s, cx| s.set_arrange(false, cx)));
    let task = new_task(cx, "いた事だけは記");
    cx.update(|cx| arrange.update(cx, |s, cx| s.set_arrange(true, cx)));
    cx.run_until_parked();
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store
                .set_repeat(&task, Some(&Rule::weekly("2099-11-30")), "2099-11-27 12:00")
                .unwrap();
            db.store
                .set_repeat_ai(&task, instruction, "2099-11-27 12:00")
                .unwrap();
            assert!(db.sweep_repeats("2099-12-07 00:00"));
            let copy = db.store.repeat_ai_jobs().unwrap()[0].task_id.clone();
            cx.notify();
            copy
        })
    })
}

#[gpui_kit::test]
fn a_repeat_runs_its_ai_instruction_on_the_new_copy(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let draft = "## たばかりで\n- ったただ彼の掌に";
    let replies = world.replies.clone();
    let copy = {
        let copy = repeated_copy(cx, "捕えて煮て食うという話で");
        replies.lock().unwrap().push_back(Ok(tool_reply(
            "t1",
            "add_comment",
            json!({"task_id": copy, "body": draft}),
        )));
        world.reply(text_reply("下書きをコメントしました。"));
        copy
    };
    cx.update(|cx| db::shared(cx).update(cx, |_, cx| cx.notify()));
    wait(cx, "るしかしその当時", |s| {
        s.runs.iter().any(|r| r.kind == RunKind::Repeat)
    });
    let message = world.sent()[0].2["messages"][0]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        message.contains("指示: 捕えて煮て食うという話で"),
        "{message}"
    );
    assert!(message.contains(&format!("（id: {copy}）")), "{message}");
    assert_eq!(comments_of(cx, &copy), vec![draft.to_owned()]);
    let actor = cx.update(|cx| {
        db::shared(cx).read(cx).store.comments(&copy).unwrap()[0]
            .actor
            .clone()
    });
    assert_eq!(actor.badge().as_deref(), Some("定期実行"));
    let main = cx.update(|cx| db::shared(cx).read(cx).store.main_ai_bot().unwrap());
    assert_eq!(actor.bot_id(), Some(main.id.as_str()));
    let run = read(cx, |s| s.runs.last().cloned().unwrap());
    assert_eq!(run.tasks, vec![(copy.clone(), "いた事だけは記".into())]);
    assert_eq!(run.error, None);
    assert!(read(cx, |s| s.items.is_empty()), "一番獰悪な種族であったそ");
    assert!(cx.update(|cx| db::shared(cx)
        .read(cx)
        .store
        .repeat_ai_jobs()
        .unwrap()
        .is_empty()));
}

#[gpui_kit::test]
fn a_repeat_runs_its_ai_instruction_while_locked(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            malakt_core::lock::enable(&mut db.store).unwrap()
        });
        db::lock_now(cx);
    });
    assert!(!cx.update(|cx| db::shared(cx).read(cx).unlocked));

    let draft = "## たばかりで\n- ったただ彼の掌に";
    let replies = world.replies.clone();
    let copy = repeated_copy(cx, "捕えて煮て食うという話で");
    replies.lock().unwrap().push_back(Ok(tool_reply(
        "t1",
        "add_comment",
        json!({"task_id": copy, "body": draft}),
    )));
    world.reply(text_reply("下書きをコメントしました。"));
    cx.update(|cx| db::shared(cx).update(cx, |_, cx| cx.notify()));
    wait(cx, "るしかしその当時", |s| {
        s.runs.iter().any(|r| r.kind == RunKind::Repeat)
    });
    assert_eq!(comments_of(cx, &copy), vec![draft.to_owned()]);
    assert_eq!(read(cx, |s| s.runs.last().cloned().unwrap()).error, None);
    assert!(cx.update(|cx| db::shared(cx)
        .read(cx)
        .store
        .repeat_ai_jobs()
        .unwrap()
        .is_empty()));
    assert!(
        !cx.update(|cx| db::shared(cx).read(cx).unlocked),
        "だ無いどこで生"
    );
}

#[gpui_kit::test]
fn a_repeat_without_a_key_fails_and_can_be_retried(cx: &mut TestAppContext) {
    let world = start(cx);
    let copy = repeated_copy(cx, "捕えて煮て食うという話で");
    wait(cx, "ある名前は", |s| {
        s.runs.iter().any(|r| r.kind == RunKind::Repeat)
    });
    assert!(world.sent().is_empty());
    let run = read(cx, |s| s.runs.last().cloned().unwrap());
    let error = run.error.clone().unwrap();
    assert!(error.contains("API キーが設定されていない"), "{error}");
    assert!(!run.seen, "書生という人間中で一番");
    let jobs = cx.update(|cx| db::shared(cx).read(cx).store.repeat_ai_jobs().unwrap());
    assert!(jobs[0].failed);

    world.keys.set(Provider::Claude, "k").unwrap();
    world.reply(tool_reply(
        "t1",
        "add_comment",
        json!({"task_id": copy, "body": "下書き"}),
    ));
    world.reply(text_reply("々我々を捕。"));
    let session = session(cx);
    cx.update(|cx| {
        session.update(cx, |s, cx| {
            s.refresh_key(cx);
        })
    });
    cx.run_until_parked();
    assert!(world.sent().is_empty());
    cx.update(|cx| session.update(cx, |s, cx| s.retry_run(&run.id, cx)));
    wait(cx, "うわりと浮いた時", |s| {
        s.runs.iter().filter(|r| r.kind == RunKind::Repeat).count() == 2
    });
    assert_eq!(comments_of(cx, &copy), vec!["下書き".to_owned()]);
    assert_eq!(read(cx, |s| s.runs.last().unwrap().error.clone()), None);
}

#[gpui_kit::test]
fn a_repeat_run_runs_commands_without_asking_and_never_deletes(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let replies = world.replies.clone();
    let copy = repeated_copy(cx, "PR じめじ");
    replies.lock().unwrap().push_back(Ok(tool_reply(
        "t1",
        "run_shell",
        json!({"command": "echo repeat-ran"}),
    )));
    world.reply(tool_reply("t2", "delete_task", json!({"id": copy})));
    world.reply(text_reply("PR を作りました。"));
    cx.update(|cx| db::shared(cx).update(cx, |_, cx| cx.notify()));
    wait(cx, "るしかしその当時", |s| {
        s.runs.iter().any(|r| r.kind == RunKind::Repeat)
    });
    assert!(read(cx, |s| s.pending.is_none()));
    let sent = world.sent();
    assert_eq!(sent.len(), 3);
    let first = sent[0].2["messages"][0]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(first.contains("確認なしで実行できます"), "{first}");
    let ran = &sent[1].2["messages"].as_array().unwrap().last().unwrap()["content"][0];
    assert_ne!(ran["is_error"], true, "{ran}");
    assert!(
        ran["content"].as_str().unwrap().contains("repeat-ran"),
        "{ran}"
    );
    let refused = &sent[2].2["messages"].as_array().unwrap().last().unwrap()["content"][0];
    assert_eq!(refused["is_error"], true, "{refused}");
    assert_eq!(
        refused["content"],
        "定期実行とルーティンからは、削除と取り込みはできません"
    );
    assert!(cx.update(|cx| db::shared(cx).read(cx).store.task(&copy).is_ok()));
}

#[gpui_kit::test]
fn a_stopped_repeat_keeps_its_instruction_for_a_retry(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let session = session(cx);
    cx.update(|cx| session.update(cx, |s, cx| s.refresh_key(cx)));
    cx.run_until_parked();
    let copy = repeated_copy(cx, "捕えて煮て食うという話で");
    assert!(read(cx, |s| s.busy), "番獰悪な種族であっ");
    cx.update(|cx| session.update(cx, |s, cx| s.stop(cx)));
    cx.run_until_parked();
    let run = read(cx, |s| s.runs.last().cloned().unwrap());
    assert_eq!(run.kind, RunKind::Repeat);
    assert_eq!(run.error.as_deref(), Some("中止しました"));
    let jobs = cx.update(|cx| db::shared(cx).read(cx).store.repeat_ai_jobs().unwrap());
    assert_eq!(jobs.len(), 1, "とで聞くとそれは");
    assert!(jobs[0].failed, "どこで生れたかとんと");

    world.reply(tool_reply(
        "t1",
        "add_comment",
        json!({"task_id": copy, "body": "下書き"}),
    ));
    world.reply(text_reply("々我々を捕。"));
    cx.update(|cx| session.update(cx, |s, cx| s.retry_run(&run.id, cx)));
    wait(cx, "うわりと浮いた時", |s| {
        s.runs.iter().filter(|r| r.kind == RunKind::Repeat).count() == 2
    });
    assert_eq!(comments_of(cx, &copy), vec!["下書き".to_owned()]);
    assert!(cx.update(|cx| db::shared(cx)
        .read(cx)
        .store
        .repeat_ai_jobs()
        .unwrap()
        .is_empty()));
}

#[gpui_kit::test]
fn retrying_a_running_repeat_does_not_restart_it_after_a_stop(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let session = session(cx);
    cx.update(|cx| session.update(cx, |s, cx| s.refresh_key(cx)));
    cx.run_until_parked();
    repeated_copy(cx, "捕えて煮て食うという話で");
    cx.update(|cx| session.update(cx, |s, cx| s.stop(cx)));
    cx.run_until_parked();
    let run = read(cx, |s| s.runs.last().cloned().unwrap());

    cx.update(|cx| {
        session.update(cx, |s, cx| {
            s.retry_run(&run.id, cx);
            assert!(s.busy, "ろしいとも思わなかった");
            s.retry_run(&run.id, cx);
            s.stop(cx);
        })
    });
    cx.run_until_parked();
    assert!(read(cx, |s| !s.busy), "当時は何と");
    let jobs = cx.update(|cx| db::shared(cx).read(cx).store.repeat_ai_jobs().unwrap());
    assert_eq!(jobs.len(), 1);
    assert!(jobs[0].failed, "は記憶している吾輩はここで始");
    assert_eq!(
        read(cx, |s| s
            .runs
            .iter()
            .filter(|r| r.kind == RunKind::Repeat)
            .count()),
        2
    );
}

fn schedules_in(
    cx: &mut TestAppContext,
    workspace: Option<&str>,
) -> Vec<malakt_core::schedule::Schedule> {
    cx.update(|cx| db::shared(cx).read(cx).store.schedules(workspace).unwrap())
}

#[gpui_kit::test]
fn a_schedule_makes_a_new_task_and_runs_its_ai_instruction(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let arrange = session(cx);
    cx.update(|cx| arrange.update(cx, |s, cx| s.set_arrange(true, cx)));
    let workspace = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let w = db.store.create_workspace(None, "に載").unwrap();
            cx.notify();
            w.id
        })
    });
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.open_workspace_settings(&workspace, window, cx)
        });
    });
    ui(cx, window, |window, cx| window.click("ws-schedules", cx));
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).sub_modal,
            Some(malakt_mahoz::state::SubModal::Schedules)
        )
    });
    ui(cx, window, |window, cx| window.click("schedule-add", cx));
    cx.run_until_parked();
    assert_eq!(
        schedules_in(cx, Some(&workspace))[0].title,
        "新規定時タスク"
    );
    name_keeps_apart(cx, window, "schedule-title", ("schedule-state", 0usize));
    ui(cx, window, |window, _| window.activate_window());
    ui(cx, window, |window, cx| window.input("いた事だけは記", cx));
    ui(cx, window, |window, cx| window.press("enter", cx));
    ui(cx, window, |window, cx| window.click("schedule-ai", cx));
    ui(cx, window, |window, cx| {
        window.input("捕えて煮て食うという話で", cx)
    });
    ui(cx, window, |window, cx| window.press("enter", cx));
    let made = schedules_in(cx, Some(&workspace)).remove(0);
    assert_eq!(made.title, "いた事だけは記");
    assert_eq!(made.ai, "捕えて煮て食うという話で");
    assert!(
        made.rule.label().starts_with("毎週 "),
        "{}",
        made.rule.label()
    );
    assert!(schedules_in(cx, None).is_empty());
    ui(cx, window, |window, cx| {
        window.click(("schedule-state", 0usize), cx)
    });
    pick_item(cx, window, "停止");
    assert!(!schedules_in(cx, Some(&workspace))[0].enabled);
    ui(cx, window, |window, cx| {
        window.click(("schedule-state", 0usize), cx)
    });
    pick_item(cx, window, "有効");
    assert!(schedules_in(cx, Some(&workspace))[0].enabled);
    ui(cx, window, |window, cx| window.press("escape", cx));
    ui(cx, window, |window, cx| window.press("escape", cx));
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.sub_modal, None);
        assert!(matches!(
            v.modal,
            malakt_mahoz::state::Modal::WorkspaceSettings(_)
        ));
    });

    let draft = "## たばかりで\n- ったただ彼の掌に";
    let task = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            assert!(db.sweep_repeats(&made.next_at));
            db.store.repeat_ai_jobs().unwrap()[0].task_id.clone()
        })
    });
    world.reply(tool_reply(
        "t1",
        "add_comment",
        json!({"task_id": task, "body": draft}),
    ));
    world.reply(text_reply("下書きをコメントしました。"));
    cx.update(|cx| db::shared(cx).update(cx, |_, cx| cx.notify()));
    wait(cx, "るしかしその当時", |s| {
        s.runs.iter().any(|r| r.kind == RunKind::Repeat)
    });
    let created = cx.update(|cx| db::shared(cx).read(cx).store.task(&task).unwrap());
    assert_eq!(created.title, "いた事だけは記");
    assert_eq!(created.workspace_id.as_deref(), Some(workspace.as_str()));
    assert_eq!(created.created_by, malakt_core::Actor::Schedule);
    assert_eq!(comments_of(cx, &task), vec![draft.to_owned()]);
    assert_eq!(world.sent().len(), 2);
    let message = world.sent()[0].2["messages"][0]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        message.contains("指示: 捕えて煮て食うという話で"),
        "{message}"
    );
    let next = schedules_in(cx, Some(&workspace))[0].next_at.clone();
    assert_ne!(next, made.next_at);
}

fn offer_ai(cx: &mut TestAppContext, view: &Entity<MainView>) {
    cx.update(|cx| view.update(cx, |view, cx| view.offer_ai(cx)));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn the_ai_promo_opens_the_chat_without_a_key(cx: &mut TestAppContext) {
    let world = start(cx);
    let (window, view) = open(cx, wide());
    offer_ai(cx, &view);
    cx.update(|cx| assert_eq!(view.read(cx).modal, malakt_mahoz::Modal::AiPromo));
    ui(cx, window, |window, _| {
        assert!(window.find("ai-promo-open").visible());
        assert!(window.find("ai-promo-never").visible());
        assert!(window.find("modal-cancel").visible());
    });

    ui(cx, window, |window, cx| window.click("ai-promo-open", cx));
    let pane = cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.modal, malakt_mahoz::Modal::None);
        assert!(view.ai_open);
        view.ai_pane.clone().expect("チャットが開く")
    });
    ui(cx, window, |window, cx| window.click("ai-empty-key", cx));
    assert!(cx.update(|cx| pane.read(cx).settings_open));
    assert!(world.sent().is_empty());
    assert!(world.fetched.lock().unwrap().is_empty());
}

#[gpui_kit::test]
fn the_ai_promo_can_be_hidden_for_good(cx: &mut TestAppContext) {
    let _world = start(cx);
    let (window, view) = open(cx, wide());
    let hidden = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            db::shared(cx)
                .read(cx)
                .store
                .setting(malakt_mahoz::state::AI_PROMO_SETTING)
                .unwrap()
        })
    };

    offer_ai(cx, &view);
    ui(cx, window, |window, cx| window.click("modal-cancel", cx));
    cx.update(|cx| {
        assert_eq!(view.read(cx).modal, malakt_mahoz::Modal::None);
        assert!(!view.read(cx).ai_open);
    });
    assert_eq!(hidden(cx), None);
    offer_ai(cx, &view);
    cx.update(|cx| assert_eq!(view.read(cx).modal, malakt_mahoz::Modal::AiPromo));
    ui(cx, window, |window, cx| window.press("escape", cx));
    cx.update(|cx| assert_eq!(view.read(cx).modal, malakt_mahoz::Modal::None));

    offer_ai(cx, &view);
    ui(cx, window, |window, cx| window.click("ai-promo-never", cx));
    assert_eq!(hidden(cx).as_deref(), Some("1"));
    ui(cx, window, |window, cx| window.click("ai-promo-never", cx));
    assert_eq!(hidden(cx), None);
    ui(cx, window, |window, cx| window.click("ai-promo-never", cx));
    assert!(cx.update(|cx| view.read(cx).ai_promo_never));
    ui(cx, window, |window, cx| window.click("modal-cancel", cx));
    assert_eq!(hidden(cx).as_deref(), Some("1"));

    offer_ai(cx, &view);
    cx.update(|cx| assert_eq!(view.read(cx).modal, malakt_mahoz::Modal::None));
}

#[gpui_kit::test]
fn the_ai_promo_stays_hidden_with_a_key(cx: &mut TestAppContext) {
    let world = start(cx);
    world
        .keys
        .set(Provider::Claude, "sk-ant-test-12345678")
        .unwrap();
    let (_window, view) = open(cx, wide());
    offer_ai(cx, &view);
    assert!(matches!(
        read(cx, |s| s.key.clone()),
        KeyState::Present { .. }
    ));
    cx.update(|cx| assert_eq!(view.read(cx).modal, malakt_mahoz::Modal::None));
}

#[gpui_kit::test]
fn the_ai_promo_waits_for_the_unlock(cx: &mut TestAppContext) {
    let _world = start(cx);
    let (_window, view) = open(cx, wide());
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            malakt_core::lock::enable(&mut db.store).unwrap()
        })
    });
    cx.update(db::lock_now);
    cx.run_until_parked();
    offer_ai(cx, &view);
    cx.update(|cx| assert_eq!(view.read(cx).modal, malakt_mahoz::Modal::None));

    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.unlocked = true;
            cx.notify();
        })
    });
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(view.read(cx).modal, malakt_mahoz::Modal::AiPromo));
}

fn pick_item(cx: &mut TestAppContext, window: AnyWindowHandle, label: &str) {
    use gpui_kit::test::TestEventExt;
    use gpui_kit::MouseButton;
    ui(cx, window, |window, cx| {
        let center = window.find_by_label(label).bounds().center();
        window.pointer_move(center, None, cx);
        window.pointer_down(center, MouseButton::Left, cx);
        window.pointer_up(center, MouseButton::Left, cx);
    });
}

#[gpui_kit::test]
fn a_schedule_template_takes_every_task_field_from_the_screen(cx: &mut TestAppContext) {
    start(cx);
    let workspace = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let w = db.store.create_workspace(None, "うと").unwrap();
            cx.notify();
            w.id
        })
    });
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.open_workspace_settings(&workspace, window, cx)
        });
    });
    ui(cx, window, |window, cx| window.click("ws-schedules", cx));
    ui(cx, window, |window, cx| window.click("schedule-add", cx));
    cx.run_until_parked();
    ui(cx, window, |window, _| window.activate_window());
    ui(cx, window, |window, cx| window.input("捕えて煮て食", cx));
    ui(cx, window, |window, cx| window.press("enter", cx));

    ui(cx, window, |window, cx| {
        window.click("schedule-url-input", cx)
    });
    ui(cx, window, |window, cx| {
        window.input("https://qcfnxa85.example/ b.example/x", cx)
    });
    ui(cx, window, |window, cx| window.press("enter", cx));
    ui(cx, window, |window, cx| window.click("schedule-status", cx));
    pick_item(cx, window, "進行中");
    ui(cx, window, |window, cx| {
        window.click("schedule-priority", cx)
    });
    pick_item(cx, window, "高");
    ui(cx, window, |window, cx| window.click("schedule-start", cx));
    pick_item(cx, window, "翌日");
    ui(cx, window, |window, cx| {
        window.click("schedule-percent", cx)
    });
    pick_item(cx, window, "50%");
    ui(cx, window, |window, cx| {
        window.click("schedule-description", cx)
    });
    ui(cx, window, |window, cx| {
        window.input("ぬ何でも薄暗いじ", cx)
    });
    ui(cx, window, |window, cx| window.press("enter", cx));
    ui(cx, window, |window, cx| {
        window.click("schedule-category-input", cx)
    });
    ui(cx, window, |window, cx| window.input("かと", cx));
    ui(cx, window, |window, cx| window.press("enter", cx));
    ui(cx, window, |window, cx| {
        window.click("schedule-subtask-input", cx)
    });
    ui(cx, window, |window, cx| window.input("いどこで生れた", cx));
    ui(cx, window, |window, cx| window.press("enter", cx));

    let made = schedules_in(cx, Some(&workspace)).remove(0);
    assert_eq!(made.title, "捕えて煮て食");
    let t = &made.task;
    assert_eq!(t.urls, ["https://qcfnxa85.example/", "https://b.example/x"]);
    assert_eq!(t.status, Status::InProcess);
    assert_eq!(t.priority, Some(1));
    assert_eq!(t.start_days, Some(1));
    assert_eq!(t.percent, 50);
    assert_eq!(t.description.as_deref(), Some("ぬ何でも薄暗いじ"));
    assert_eq!(t.categories, Some(vec!["かと".to_owned()]));
    assert_eq!(t.subtasks, ["いどこで生れた"]);

    ui(cx, window, |window, cx| {
        window.click(("schedule-url-remove", 1usize), cx)
    });
    assert_eq!(
        schedules_in(cx, Some(&workspace))[0].task.urls,
        ["https://qcfnxa85.example/"]
    );

    let dir = std::env::temp_dir().join(format!("malakt-schedule-ui-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("いう.txt");
    std::fs::write(&path, b"abc").unwrap();
    drop_on(cx, window, "schedule-attach", vec![path.clone()]);
    cx.run_until_parked();
    std::fs::remove_dir_all(&dir).unwrap();

    let task = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            assert!(db.sweep_repeats(&made.next_at));
            let made = db.store.schedule(&made.id).unwrap();
            let list = db
                .store
                .tasks(
                    Scope::Workspace(&workspace),
                    &TaskFilter {
                        include_descendants: false,
                        open_only: true,
                        assignee_id: None,
                        query: Some("捕え".into()),
                    },
                )
                .unwrap();
            assert_ne!(made.next_at, "");
            list[0].clone()
        })
    });
    assert_eq!(task.urls, ["https://qcfnxa85.example/"]);
    assert_eq!(task.status, Status::InProcess);
    assert_eq!(task.description, "ぬ何でも薄暗いじ");
    assert_eq!(task.categories, ["かと"]);
    assert_eq!(task.percent, 50);
    assert!(task.start.is_some());
    cx.update(|cx| {
        let store = &db::shared(cx).read(cx).store;
        assert_eq!(store.subtasks(&task.id).unwrap()[0].title, "いどこで生れた");
        assert_eq!(store.attachments(&task.id).unwrap()[0].name, "いう.txt");
    });
}

fn tiny_png() -> Vec<u8> {
    let mut out = Vec::new();
    image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(4, 3, image::Rgb([200, 30, 30])))
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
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

fn drop_files(cx: &mut TestAppContext, window: AnyWindowHandle, paths: Vec<std::path::PathBuf>) {
    drop_on(cx, window, "ai-input", paths);
}

#[gpui_kit::test]
fn files_are_attached_by_drop_and_paste(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let session = session(cx);
    cx.update(|cx| session.update(cx, |s, cx| s.set_arrange(false, cx)));
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    let dir = tempfile::tempdir().unwrap();
    let photo = dir.path().join("写真.png");
    std::fs::write(&photo, tiny_png()).unwrap();
    let memo = dir.path().join("メモ.txt");
    std::fs::write(&memo, "たそうだこ").unwrap();
    let song = dir.path().join("迫.mp3");
    std::fs::write(&song, [0xFF, 0xFB, 0x90, 0, 1, 2, 3]).unwrap();

    drop_files(cx, window, vec![photo.clone(), memo.clone()]);
    wait(cx, "いうものを見た", |s| {
        s.files.len() == 2 && !s.files_loading()
    });
    ui(cx, window, |window, _| {
        assert!(window.find(("ai-file", 0usize)).visible());
        assert!(window.find(("ai-file", 1usize)).visible());
    });

    ui(cx, window, |window, cx| {
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_image(
            &gpui_kit::Image::from_bytes(gpui_kit::ImageFormat::Png, tiny_png()),
        ));
        pane.update(cx, |pane, cx| pane.focus_input(window, cx));
        window.press("secondary-v", cx);
    });
    wait(cx, "何でも薄暗いじめじめ", |s| {
        s.files.len() == 3 && !s.files_loading()
    });
    assert_eq!(read(cx, |s| s.files[2].name.clone()), "貼り付けた画像.png");
    ui(cx, window, |window, cx| {
        window.click(("ai-file-open", 2usize), cx)
    });
    ui(cx, window, |window, cx| {
        let viewer = malakt_mahoz::image_view::opened(window, cx).expect("いう話であるし");
        assert!(window.find("image-view-picture").visible());
        let viewport = window.viewport_size();
        assert!(viewer.read(cx).fits());
        let before = viewer.read(cx).scale(viewport);
        window.click("image-zoom-in", cx);
        assert!(viewer.read(cx).scale(viewport) > before);
        window.click("image-fit", cx);
        assert!(viewer.read(cx).fits());
        window.press("escape", cx);
    });
    ui(cx, window, |window, cx| {
        assert!(!malakt_mahoz::image_view::is_open(window, cx));
        assert!(window.find(("ai-file", 2usize)).visible());
    });
    assert!(cx.update(|cx| view.read(cx).ai_open));
    ui(cx, window, |window, cx| {
        window.click(("ai-file-remove", 2usize), cx)
    });
    assert_eq!(read(cx, |s| s.files.len()), 2);
    drop_files(cx, window, vec![song.clone()]);
    wait(cx, "いうものを見た", |s| {
        s.files.len() == 3 && !s.files_loading()
    });

    world.reply(text_reply("とも思わなか。"));
    say(cx, window, &pane, "たしかも？");
    wait(cx, "かしその当", |s| !s.busy && s.items.len() >= 3);
    let items = read(cx, |s| s.items.clone());
    let Item::Files(shown) = &items[0] else {
        panic!("載せられてぷうわりと浮いた時: {items:?}");
    };
    let names: Vec<&str> = shown.iter().map(|f| f.name.as_ref()).collect();
    assert_eq!(names, ["写真.png", "メモ.txt", "迫.mp3"]);
    assert!(shown[0].image && !shown[1].image);
    assert_eq!(items[1], Item::User("たしかも？".into()));
    assert!(read(cx, |s| s.files.is_empty()));
    ui(cx, window, |window, _| {
        assert!(window.find(("ai-sent-file", 0usize)).visible());
    });
    ui(cx, window, |window, cx| {
        window.click(("ai-sent-file", 0usize), cx)
    });
    ui(cx, window, |window, cx| {
        let viewer = malakt_mahoz::image_view::opened(window, cx).expect("いう話であるし");
        assert_eq!(viewer.read(cx).path(), shown[0].path);
        window.click("image-view-close", cx);
    });
    ui(cx, window, |window, cx| {
        assert!(!malakt_mahoz::image_view::is_open(window, cx));
    });

    let content = world.sent()[0].2["messages"][0]["content"].clone();
    assert_eq!(content[0]["type"], "image");
    assert_eq!(content[0]["source"]["media_type"], "image/png");
    assert_eq!(content[1]["type"], "document");
    assert_eq!(content[1]["source"]["data"], "たそうだこ");
    let text = content[2]["text"].as_str().unwrap();
    assert!(text.contains("「迫.mp3」（audio/mpeg"), "{text}");
    assert!(text.contains("たしかも？"), "{text}");
    let stored = shown[0].path.clone();
    assert!(stored.starts_with(world.files.path()), "{stored:?}");
    assert_eq!(std::fs::read(&stored).unwrap(), tiny_png());

    let first = read(cx, |s| s.chats[0].id.clone());
    cx.update(|cx| session.update(cx, |s, cx| s.clear(cx)));
    cx.update(|cx| session.update(cx, |s, cx| s.open_chat(&first, cx)));
    world.reply(text_reply("はい。"));
    say(cx, window, &pane, "のは時々");
    wait(cx, "かしその当", |s| !s.busy && s.items.len() >= 5);
    let content = world.sent()[1].2["messages"][0]["content"].clone();
    assert_eq!(content[0]["type"], "image");
    assert_eq!(content[1]["source"]["data"], "たそうだこ");

    cx.update(|cx| session.update(cx, |s, cx| s.delete_chat(&first, cx)));
    cx.run_until_parked();
    assert_eq!(std::fs::read(&stored).unwrap(), tiny_png());
}

fn ollama_text(text: &str) -> Value {
    json!({"done": true, "done_reason": "stop", "message": {"role": "assistant", "content": text}})
}

fn choose_local(cx: &mut TestAppContext, window: AnyWindowHandle, pane: &Entity<AiPane>) {
    open_settings(cx, window, pane);
    pick_service(cx, window, Provider::Local);
    wait(cx, "種族であったそうだこ", |s| !s.local_searching);
}

#[gpui_kit::test]
fn local_ai_finds_ollama_and_works_without_a_key(cx: &mut TestAppContext) {
    let world = start(cx);
    world.ollama();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    choose_local(cx, window, &pane);

    let (server, model, key) = read(cx, |s| {
        (s.local_server.clone(), s.model().to_owned(), s.key.clone())
    });
    let server = server.expect("Ollama ここで始め");
    assert_eq!(server.kind, malakt_ai::local::Kind::Ollama);
    assert_eq!(server.base, "http://127.0.0.1:11434");
    assert_eq!(model, "qwen3:8b");
    assert!(matches!(
        key,
        KeyState::Present {
            source: Source::None,
            ..
        }
    ));
    ui(cx, window, |window, _| {
        assert!(window.find(("ai-local-server", 0usize)).visible());
        assert!(window.find("ai-key-input").visible());
        assert!(window.try_find("ai-key-state").is_none());
    });
    assert_eq!(
        read(cx, |s| s.model_abilities("qwen3:8b")),
        vec![("wrench", "ツール")]
    );
    assert_eq!(
        read(cx, |s| s.model_abilities("gemma3:4b")),
        vec![("image", "画像")]
    );
    assert!(read(cx, |s| s.effort_allowed(Effort::High)));
    assert!(!read(cx, |s| s.effort_allowed(Effort::Max)));

    world.reply(ollama_text("泣いていた"));
    say(cx, window, &pane, "恐ろ");
    wait(cx, "わなかった", |s| !s.busy);
    let (url, headers, body) = world.sent()[0].clone();
    assert_eq!(url, "http://127.0.0.1:11434/api/chat");
    assert!(headers.is_empty(), "る吾輩は猫であ: {headers:?}");
    assert_eq!(body["model"], "qwen3:8b");
    assert_eq!(body["stream"], false);
    assert!(body["tools"].as_array().is_some_and(|t| !t.is_empty()));
    let num_ctx = body["options"]["num_ctx"].as_u64().unwrap();
    assert!((16384..=40960).contains(&num_ctx), "{num_ctx}");
    assert!(read(cx, |s| s
        .items
        .contains(&Item::Assistant("泣いていた".into()))));
}

#[gpui_kit::test]
fn local_models_without_tools_chat_without_them(cx: &mut TestAppContext) {
    let world = start(cx);
    world.ollama();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    choose_local(cx, window, &pane);
    let chat = session(cx);
    cx.update(|cx| chat.update(cx, |s, cx| s.set_model("gemma3:4b", cx)));

    world.reply(ollama_text("できません"));
    say(cx, window, &pane, "吾輩はここで始");
    wait(cx, "わなかった", |s| !s.busy);
    let body = world.sent()[0].2.clone();
    assert!(body.get("tools").is_none());
    let system = body["messages"][0]["content"].as_str().unwrap();
    assert!(
        system.contains("このモデルではツールを使えません"),
        "{system}"
    );
    let notices: Vec<Item> = read(cx, |s| {
        s.items
            .iter()
            .filter(|i| matches!(i, Item::Notice(_)))
            .cloned()
            .collect()
    });
    assert_eq!(
        notices,
        vec![Item::Notice(
            "gemma3:4b はツールを使えないので、アプリを操作せずに答えます".into()
        )]
    );
    world.reply(ollama_text("はい"));
    say(cx, window, &pane, "のは時々");
    wait(cx, "わなかった", |s| !s.busy);
    assert_eq!(
        read(cx, |s| s
            .items
            .iter()
            .filter(|i| matches!(i, Item::Notice(_)))
            .count()),
        1
    );

    let sent = world.sent().len();
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let draft = TaskDraft {
                title: "だ彼".into(),
                ..Default::default()
            };
            db.store.create_task(None, &draft).unwrap();
            cx.notify();
        })
    });
    wait(cx, "いどこで生れたかと", |s| {
        s.runs.iter().any(|r| r.kind == RunKind::Arrange)
    });
    let error = read(cx, |s| {
        s.runs
            .iter()
            .find(|r| r.kind == RunKind::Arrange)
            .and_then(|r| r.error.clone())
    });
    assert!(
        error
            .as_deref()
            .is_some_and(|e| e.contains("ツールを使えないモデル")),
        "{error:?}"
    );
    assert_eq!(world.sent().len(), sent);
}

#[gpui_kit::test]
fn tools_are_dropped_when_the_server_refuses_them(cx: &mut TestAppContext) {
    let world = start(cx);
    world.serve("http://127.0.0.1:8000/api/version", 404, json!({}));
    world.serve(
        "http://127.0.0.1:8000/v1/models",
        200,
        json!({"data": [{"id": "Qwen/Qwen3-8B", "owned_by": "vllm", "max_model_len": 32768}]}),
    );
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    choose_local(cx, window, &pane);
    let server = read(cx, |s| s.local_server.clone()).unwrap();
    assert_eq!(server.kind, malakt_ai::local::Kind::Vllm);

    world.fail("サーバーがエラーを返しました（400）。\"auto\" tool choice requires --enable-auto-tool-choice and --tool-call-parser to be set");
    world.reply(json!({"choices": [{"finish_reason": "stop", "message": {"content": "はい"}}]}));
    say(cx, window, &pane, "恐ろ");
    wait(cx, "わなかった", |s| !s.busy);
    let sent = world.sent();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0].0, "http://127.0.0.1:8000/v1/chat/completions");
    assert!(sent[0].2.get("tools").is_some());
    assert!(sent[1].2.get("tools").is_none());
    assert!(read(cx, |s| s
        .items
        .contains(&Item::Assistant("はい".into()))));
    assert!(read(cx, |s| s.items.iter().any(
        |i| matches!(i, Item::Notice(n) if n.contains("ツールを使えない"))
    )));

    world.reply(json!({"choices": [{"finish_reason": "stop", "message": {"content": "の書"}}]}));
    say(cx, window, &pane, "のは時々");
    wait(cx, "わなかった", |s| !s.busy);
    assert_eq!(world.sent().len(), 3);
    assert!(world.sent()[2].2.get("tools").is_none());
}

#[gpui_kit::test]
fn a_local_server_can_be_given_by_url_with_a_key(cx: &mut TestAppContext) {
    let world = start(cx);
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    choose_local(cx, window, &pane);
    let error = read(cx, |s| s.local_error.clone()).expect("生というのは時々我々を");
    assert!(error.contains("見つかりません"), "{error}");
    ui(cx, window, |window, _| {
        assert!(window.find("ai-local-error").visible());
    });

    world.serve("http://192.168.1.20:1337/api/version", 401, json!({}));
    world.serve("http://192.168.1.20:1337/api/v1/models", 401, json!({}));
    world.serve("http://192.168.1.20:1337/api/v0/models", 401, json!({}));
    world.serve(
        "http://192.168.1.20:1337/v1/models",
        200,
        json!({"data": [{"id": "llama3.2-3b"}]}),
    );
    ui(cx, window, |window, cx| {
        window.click("ai-key-input", cx);
        window.input("jan-secret", cx);
        window.click("ai-key-save", cx);
    });
    assert_eq!(
        world.keys.get(Provider::Local).unwrap().as_deref(),
        Some("jan-secret")
    );
    ui(cx, window, |window, cx| {
        window.click("ai-local-url", cx);
        window.input("192.168.1.20:1337/v1", cx);
        window.press("enter", cx);
    });
    wait(cx, "種族であったそうだこ", |s| !s.local_searching);
    assert_eq!(
        read(cx, |s| s.local_url.clone()),
        "http://192.168.1.20:1337"
    );
    let server = read(cx, |s| s.local_server.clone()).expect("URL のサーバーを使う");
    assert_eq!(server.base, "http://192.168.1.20:1337");
    assert_eq!(read(cx, |s| s.local_error.clone()), None);
    assert_eq!(read(cx, |s| s.model().to_owned()), "llama3.2-3b");
    let saved = cx.update(|cx| {
        db::shared(cx)
            .read(cx)
            .store
            .setting("ai.local.url")
            .unwrap()
    });
    assert_eq!(saved.as_deref(), Some("http://192.168.1.20:1337"));

    world.reply(json!({"choices": [{"finish_reason": "stop", "message": {"content": "はい"}}]}));
    say(cx, window, &pane, "恐ろ");
    wait(cx, "わなかった", |s| !s.busy);
    let (url, headers, _) = world.sent()[0].clone();
    assert_eq!(url, "http://192.168.1.20:1337/v1/chat/completions");
    assert!(headers.contains(&("authorization".into(), "Bearer jan-secret".into())));
}

#[gpui_kit::test]
fn the_ai_promo_can_switch_to_local_ai(cx: &mut TestAppContext) {
    let world = start(cx);
    world.ollama();
    let (window, view) = open(cx, wide());
    offer_ai(cx, &view);
    cx.update(|cx| assert_eq!(view.read(cx).modal, malakt_mahoz::Modal::AiPromo));
    ui(cx, window, |window, cx| window.click("ai-promo-local", cx));
    wait(cx, "種族であったそうだこ", |s| {
        !s.local_searching && s.local_server.is_some()
    });
    cx.update(|cx| {
        assert_eq!(view.read(cx).modal, malakt_mahoz::Modal::None);
        assert!(view.read(cx).ai_open);
    });
    assert_eq!(read(cx, |s| s.provider), Provider::Local);
    assert_eq!(read(cx, |s| s.model().to_owned()), "qwen3:8b");
    assert!(world
        .probed
        .lock()
        .unwrap()
        .iter()
        .all(|u| u.starts_with("http://127.0.0.1:")));
    assert!(world.fetched.lock().unwrap().is_empty());
}

#[gpui_kit::test]
fn each_bot_talks_with_its_own_instructions_and_chats(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let first = store.ai_bots().unwrap().remove(0);
    let helper = store
        .create_ai_bot("たば", "一番獰「です」時は何という考もな")
        .unwrap();
    store
        .remember_ai_bot(&helper.id, "掌に載せられてぷうわりと浮")
        .unwrap();
    let world = start_with(cx, store);
    world.keys.set(Provider::Claude, "sk-ant-1").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);

    world.reply(text_reply("はい。"));
    say(cx, window, &pane, "泣いていた");
    let system = |n: usize| {
        world.sent()[n].2["system"][0]["text"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    assert!(system(0).contains("「AI bot」という名前"), "{}", system(0));
    assert!(!system(0).contains("たば"));
    let first_chat = read(cx, |s| s.chat_id().to_owned());

    let id = helper.id.clone();
    session(cx).update(cx, |s, cx| s.set_bot(&id, cx));
    cx.run_until_parked();
    assert!(read(cx, |s| s.items.is_empty()));
    assert_eq!(read(cx, |s| s.bot.clone()), Some(helper.id.clone()));
    world.reply(text_reply("別段恐ろ。"));
    say(cx, window, &pane, "予定を入れて");
    assert!(system(1).contains("「たば」という名前"), "{}", system(1));
    assert!(system(1).contains("一番獰「です」時は何という考もな"));
    let message = world.sent()[1].2["messages"][0]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        message.contains("- 掌に載せられてぷうわりと浮"),
        "{message}"
    );
    assert!(!system(1).contains("金曜の午後"));
    ui(cx, window, |window, _| {
        assert!(window.find("ai-bot-pick").visible());
    });

    let id = first.id.clone();
    session(cx).update(cx, |s, cx| s.set_bot(&id, cx));
    cx.run_until_parked();
    assert_eq!(read(cx, |s| s.chat_id().to_owned()), first_chat);
    assert_eq!(
        read(cx, |s| s.items.first().cloned()),
        Some(Item::User("泣いていた".into()))
    );
    let bots: Vec<Option<String>> = read(cx, |s| s.chats.iter().map(|c| c.bot.clone()).collect());
    assert!(bots.contains(&Some(helper.id.clone())), "{bots:?}");

    let helper_chat = read(cx, |s| {
        let chat = s.chats.iter().find(|c| c.bot.as_ref() == Some(&helper.id));
        chat.unwrap().id.clone()
    });
    let shared = session(cx);
    cx.update(|cx| shared.update(cx, |s, cx| s.open_chat(&helper_chat, cx)));
    cx.run_until_parked();
    assert_eq!(read(cx, |s| s.bot.clone()), Some(helper.id.clone()));
    let owners: Vec<(String, Option<String>)> = read(cx, |s| {
        s.chats
            .iter()
            .map(|c| (c.id.clone(), c.bot.clone()))
            .collect()
    });
    assert!(owners.contains(&(helper_chat.clone(), Some(helper.id.clone()))));
    assert!(!owners.contains(&(first_chat.clone(), Some(helper.id.clone()))));
    let id = first.id.clone();
    session(cx).update(cx, |s, cx| s.set_bot(&id, cx));
    cx.run_until_parked();
    assert_eq!(read(cx, |s| s.chat_id().to_owned()), first_chat);

    ui(cx, window, |window, cx| window.click("ai-bot-pick", cx));
    ui(cx, window, |window, cx| {
        window.press("up", cx);
        window.press("up", cx);
        window.press("enter", cx);
    });
    cx.run_until_parked();
    let added = cx.update(|cx| db::shared(cx).read(cx).store.ai_bots().unwrap());
    assert_eq!(added.len(), 3, "{added:?}");
    assert_eq!(read(cx, |s| s.bot.clone()), Some(added[2].id.clone()));
    ui(cx, window, |window, _| {
        assert!(window.find("ai-bot-name").visible());
    });
    ui(cx, window, |window, cx| window.input("gujiwpr7", cx));
    ui(cx, window, |window, cx| {
        window.click("ai-settings-toggle", cx)
    });
    cx.run_until_parked();
    let id = added[2].id.clone();
    let name = cx.update(|cx| db::shared(cx).read(cx).store.ai_bot(&id).unwrap().name);
    assert_eq!(name, "gujiwpr7");
}

#[gpui_kit::test]
fn bots_check_in_every_day_and_the_notice_opens_the_chat(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let helper = store.create_ai_bot("たば", "かったから").unwrap();
    store
        .update_ai_bot(
            &helper.id,
            &malakt_core::bots::BotPatch {
                check_in: Some(Some("09:00".into())),
                ..Default::default()
            },
        )
        .unwrap();
    let world = start_with(cx, store);
    world.keys.set(Provider::Claude, "sk-ant-1").unwrap();
    let (window, view) = open(cx, wide());
    let notices = |cx: &mut TestAppContext| {
        cx.update(|cx| db::shared(cx).read(cx).store.notices(10).unwrap())
    };

    let started = session(cx).update(cx, |s, cx| s.check_in_at("2099-01-05", "08:59", cx));
    assert_eq!(started, 0);

    world.reply(tool_reply("c1", "list_tasks", json!({})));
    world.reply(tool_reply(
        "c2",
        "create_task",
        json!({"title": "ある吾輩は猫で"}),
    ));
    world.reply(text_reply(
        "今日は期限のタスクがありません。\nた所でニャーニャー泣いてい。",
    ));
    let started = session(cx).update(cx, |s, cx| s.check_in_at("2099-01-05", "09:00", cx));
    assert_eq!(started, 1);
    wait(cx, "とんと見当がつ", |s| {
        s.parallel.len() == 1 && s.parallel[0].done
    });
    let sent = world.sent();
    assert_eq!(sent.len(), 3);
    let system = |n: usize| sent[n].2["system"][0]["text"].as_str().unwrap().to_owned();
    for n in 0..3 {
        assert!(system(n).contains("「たば」という名前"), "{}", system(n));
        assert!(system(n).contains("かったから"), "{}", system(n));
    }
    let first = sent[0].2["messages"][0]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        first.starts_with(malakt_mahoz::ai::CHECK_IN_PROMPT),
        "{first}"
    );
    let result = &sent[2].2["messages"].as_array().unwrap().last().unwrap()["content"][0];
    assert_eq!(result["is_error"], true, "{result}");
    assert!(all_tasks(cx).is_empty());

    let made = notices(cx);
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].kind, malakt_core::notice::NoticeKind::BotCheckIn);
    assert_eq!(made[0].headline(), "たば から");
    assert_eq!(
        made[0].excerpt,
        "今日は期限のタスクがありません。 た所でニャーニャー泣いてい。"
    );
    let chat = made[0].chat_id.clone().unwrap();

    let again = session(cx).update(cx, |s, cx| s.check_in_at("2099-01-05", "18:00", cx));
    assert_eq!(again, 0);

    let id = made[0].id.clone();
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.reload(cx);
            v.open_notice(&id, window, cx)
        })
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(read(cx, |s| s.chat_id().to_owned()), chat);
    assert_eq!(read(cx, |s| s.bot.clone()), Some(helper.id.clone()));
    assert!(read(cx, |s| s.parallel.is_empty()));
    let said: Vec<_> = read(cx, |s| {
        s.items
            .iter()
            .filter_map(|i| match i {
                Item::Assistant(t) => Some(t.to_string()),
                _ => None,
            })
            .collect()
    });
    assert_eq!(
        said.last().map(String::as_str),
        Some("今日は期限のタスクがありません。\nた所でニャーニャー泣いてい。")
    );
    assert!(notices(cx)[0].read_at.is_some());
    assert_eq!(
        read(cx, |s| s.items.first().cloned()),
        Some(Item::Notice(malakt_mahoz::ai::CHECK_IN_TITLE.into()))
    );
    let title = read(cx, |s| {
        s.chats
            .iter()
            .find(|c| c.id == chat)
            .map(|c| c.title.clone())
    });
    assert_eq!(title.as_deref(), Some("たば: 毎日の声かけ"));

    world.reply(text_reply("りは何だかフワフ。"));
    let sent = session(cx).update(cx, |s, cx| s.send("お願い", String::new(), cx));
    assert!(sent);
    wait(cx, "めて人間という", |s| !s.busy);
    let sent = world.sent();
    let last = sent.last().unwrap();
    assert!(last.2["system"][0]["text"]
        .as_str()
        .unwrap()
        .contains("「たば」という名前"));
    let history = last.2["messages"].to_string();
    assert!(history.contains("た所でニャーニャー泣いてい"), "{history}");

    world.reply(text_reply("ワフワした感じがあ。"));
    let started = session(cx).update(cx, |s, cx| s.check_in_at("2099-01-06", "09:30", cx));
    assert_eq!(started, 1);
    wait(cx, "生れたかとんと見当がつ", |s| {
        s.parallel.len() == 1 && s.parallel[0].done
    });
    assert_eq!(notices(cx).len(), 2);
}

#[gpui_kit::test]
fn a_routine_runs_as_its_bot_in_the_workspace_and_notifies(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let helper = store.create_ai_bot("たば", "かったから").unwrap();
    let workspace = store.create_workspace(None, "に載").unwrap().id;
    let task = store
        .create_task(
            Some(&workspace),
            &malakt_core::TaskDraft {
                title: "週次のまとめ".into(),
                ..Default::default()
            },
        )
        .unwrap()
        .id;
    for (name, body, apply) in [
        (
            "自動",
            "コメントは 3 行まで",
            malakt_core::rules::Apply::Auto,
        ),
        ("会話", "ったから別", malakt_core::rules::Apply::Chat),
    ] {
        let rule = store.create_ai_rule(Some(&workspace), name, body).unwrap();
        store
            .update_ai_rule(
                &rule.id,
                &malakt_core::rules::RulePatch {
                    apply: Some(apply),
                    ..Default::default()
                },
            )
            .unwrap();
    }
    let world = start_with(cx, store);
    world.keys.set(Provider::Claude, "sk-ant-1").unwrap();
    let (window, view) = open(cx, wide());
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
        cx.update(|cx| db::shared(cx).read(cx).store.notices(10).unwrap())
    };

    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.open_workspace_settings(&workspace, window, cx)
        });
    });
    ui(cx, window, |window, cx| window.click("ws-routines", cx));
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).sub_modal,
            Some(malakt_mahoz::state::SubModal::Routines)
        )
    });
    ui(cx, window, |window, cx| window.click("routine-add", cx));
    cx.run_until_parked();
    assert_eq!(routines(cx)[0].name, "新規ルーティン");
    name_keeps_apart(cx, window, "routine-name", ("routine-state", 0usize));
    ui(cx, window, |window, _| window.activate_window());
    ui(cx, window, |window, cx| window.input("週次のまとめ", cx));
    ui(cx, window, |window, cx| window.press("enter", cx));
    ui(cx, window, |window, cx| {
        window.click(("routine-run", 0usize), cx)
    });
    cx.run_until_parked();
    assert!(read(cx, |s| s.parallel.is_empty()));
    ui(cx, window, |window, cx| window.click("routine-bot", cx));
    pick_item(cx, window, "たば");
    ui(cx, window, |window, cx| window.click("routine-prompt", cx));
    ui(cx, window, |window, cx| {
        window.input("今週のまとめをコメントする", cx)
    });
    ui(cx, window, |window, cx| window.press("enter", cx));
    let made = routines(cx).remove(0);
    assert_eq!(made.name, "週次のまとめ");
    assert_eq!(made.bot_id, helper.id);
    assert_eq!(made.prompt, "今週のまとめをコメントする");
    assert!(made.enabled);
    ui(cx, window, |window, cx| {
        window.click(("routine-state", 0usize), cx)
    });
    pick_item(cx, window, "停止");
    assert!(!routines(cx)[0].enabled);
    ui(cx, window, |window, cx| {
        window.click(("routine-state", 0usize), cx)
    });
    pick_item(cx, window, "有効");
    let made = routines(cx).remove(0);
    assert!(made.enabled);

    let started = session(cx).update(cx, |s, cx| s.run_routines("2000-01-01 00:00", cx));
    assert_eq!(started, 0);
    world.reply(tool_reply(
        "c1",
        "add_comment",
        json!({"task_id": task, "body": "今週は 1 件が進行中です。"}),
    ));
    world.reply(tool_reply("c2", "delete_task", json!({"id": task})));
    world.reply(tool_reply(
        "c3",
        "run_shell",
        json!({"command": "echo routine-ran"}),
    ));
    world.reply(text_reply("まとめを\n「週次のまとめ」にコメントしました。"));
    let started = session(cx).update(cx, |s, cx| s.run_routines(&made.next_at, cx));
    assert_eq!(started, 1);
    wait(cx, "つかぬ何でも薄暗い", |s| {
        s.parallel.len() == 1 && s.parallel[0].done
    });
    let sent = world.sent();
    assert_eq!(sent.len(), 4);
    let system = sent[0].2["system"][0]["text"].as_str().unwrap();
    assert!(system.contains("「たば」という名前"), "{system}");
    let first = sent[0].2["messages"][0]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        first.starts_with("ルーティン「週次のまとめ」の時間です"),
        "{first}"
    );
    assert!(first.contains("今週のまとめをコメントする"), "{first}");
    assert!(first.contains("[添えたワークスペース「に載」]"), "{first}");
    assert!(first.contains("コメントは 3 行まで"), "{first}");
    assert!(!first.contains("ったから別"), "{first}");
    let comments = cx.update(|cx| db::shared(cx).read(cx).store.comments(&task).unwrap());
    assert_eq!(comments.len(), 1);
    assert_eq!(comments[0].body, "今週は 1 件が進行中です。");
    let refused = &sent[2].2["messages"].as_array().unwrap().last().unwrap()["content"][0];
    assert_eq!(refused["is_error"], true, "{refused}");
    assert_eq!(
        refused["content"],
        "定期実行とルーティンからは、削除と取り込みはできません"
    );
    let ran = &sent[3].2["messages"].as_array().unwrap().last().unwrap()["content"][0];
    assert_ne!(ran["is_error"], true, "{ran}");
    assert!(
        ran["content"].as_str().unwrap().contains("routine-ran"),
        "{ran}"
    );
    assert_eq!(all_tasks(cx).len(), 1);
    let after = routines(cx).remove(0);
    assert!(after.next_at > made.next_at);
    let again = session(cx).update(cx, |s, cx| s.run_routines(&made.next_at, cx));
    assert_eq!(again, 0);

    let list = notices(cx);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].headline(), "たば のルーティン「週次のまとめ」");
    assert_eq!(
        list[0].excerpt,
        "まとめを 「週次のまとめ」にコメントしました。"
    );
    let chat = list[0].chat_id.clone().unwrap();
    let id = list[0].id.clone();
    ui(cx, window, |window, cx| window.press("escape", cx));
    ui(cx, window, |window, cx| window.press("escape", cx));
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.reload(cx);
            v.open_notice(&id, window, cx)
        })
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(read(cx, |s| s.chat_id().to_owned()), chat);
    assert_eq!(read(cx, |s| s.bot.clone()), Some(helper.id.clone()));
    assert!(read(cx, |s| {
        s.items
            .contains(&Item::Notice("ルーティン「週次のまとめ」".into()))
            && !s.items.iter().any(|i| matches!(i, Item::User(_)))
    }));
    let title = read(cx, |s| {
        s.chats
            .iter()
            .find(|c| c.id == chat)
            .map(|c| c.title.clone())
    });
    assert_eq!(title.as_deref(), Some("たば: ルーティン「週次のまとめ」"));

    world.reply(text_reply("も薄暗いじめじめした。"));
    let ran = session(cx).update(cx, |s, cx| s.run_routine_now(&made.id, cx));
    assert_eq!(ran, Ok(()));
    wait(cx, "名前はまだ無いどこで", |s| {
        s.parallel.len() == 1 && s.parallel[0].done
    });
    assert_eq!(notices(cx).len(), 2);
    assert_eq!(routines(cx)[0].next_at, after.next_at);

    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.unlocked = false;
            cx.notify();
        })
    });
    world.reply(text_reply("る吾輩はここで始めて人。"));
    let ran = session(cx).update(cx, |s, cx| s.run_routine_now(&made.id, cx));
    assert_eq!(ran, Ok(()));
    wait(cx, "フワフワした感じがあっ", |s| {
        s.parallel.iter().all(|p| p.done)
    });
    assert!(!cx.update(|cx| db::shared(cx).read(cx).unlocked));
    assert_eq!(notices(cx).len(), 3);
}

#[gpui_kit::test]
fn a_failed_routine_is_reported_in_a_notice(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let made = store
        .create_routine(None, None, "朝の確認", None, "2099-01-05 08:00")
        .unwrap();
    store
        .update_routine(
            &made.id,
            &malakt_core::routine::RoutinePatch {
                prompt: Some("れてぷうわりと浮いた時".into()),
                ..Default::default()
            },
            "2099-01-05 08:00",
        )
        .unwrap();
    let _world = start_with(cx, store);
    let started = session(cx).update(cx, |s, cx| s.run_routines(&made.next_at, cx));
    assert_eq!(started, 1);
    wait(cx, "つかぬ何でも薄暗い", |s| {
        s.parallel.len() == 1 && s.parallel[0].done
    });
    let notices = cx.update(|cx| db::shared(cx).read(cx).store.notices(10).unwrap());
    assert_eq!(notices.len(), 1);
    assert_eq!(
        notices[0].headline(),
        "AI bot のルーティン「朝の確認」に失敗しました"
    );
    assert!(
        notices[0].excerpt.contains("API キー"),
        "{}",
        notices[0].excerpt
    );
}

#[gpui_kit::test]
fn work_without_a_bot_goes_to_the_main_bot(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let first = store.ai_bots().unwrap().remove(0);
    let helper = store
        .create_ai_bot("たば", "一番獰「です」時は何という考もな")
        .unwrap();
    store
        .remember_ai_bot(&helper.id, "掌に載せられてぷうわりと浮")
        .unwrap();
    let world = start_with(cx, store);
    world.keys.set(Provider::Claude, "sk-ant-1").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    let main = |cx: &mut TestAppContext| {
        cx.update(|cx| db::shared(cx).read(cx).store.main_ai_bot().unwrap().id)
    };
    let system = |n: usize| {
        world.sent()[n].2["system"][0]["text"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    assert_eq!(main(cx), first.id);
    assert_eq!(read(cx, |s| s.bot.clone()), None);
    assert_eq!(
        cx.update(|cx| ai::shared(cx).read(cx).current_bot(cx).unwrap().id),
        first.id
    );

    ui(cx, window, |window, _| {
        let star = window.find("ai-bot-pick-main").bounds();
        assert!(window.find("ai-bot-pick").bounds().contains(&star.center()));
    });

    ui(cx, window, |window, cx| window.click("ai-bot-pick", cx));
    ui(cx, window, |window, cx| {
        window.press("up", cx);
        window.press("enter", cx);
    });
    cx.run_until_parked();
    ui(cx, window, |window, _| {
        assert!(window.find(("ai-bot-main", 0usize)).visible());
        assert!(!window.find(("ai-bot-main", 1usize)).visible());
    });
    reveal(cx, window, "ai-chat", ("ai-bot", 1usize));
    ui(cx, window, |window, cx| {
        window.hover(("ai-bot", 1usize), cx)
    });
    ui(cx, window, |window, cx| {
        window.click(("ai-bot-main", 1usize), cx)
    });
    cx.run_until_parked();
    assert_eq!(main(cx), helper.id);
    ui(cx, window, |window, cx| {
        window.click(("ai-bot-main", 1usize), cx)
    });
    assert_eq!(main(cx), helper.id);

    assert_eq!(
        cx.update(|cx| ai::shared(cx).read(cx).current_bot(cx).unwrap().id),
        helper.id
    );
    world.reply(text_reply("別段恐ろ。"));
    say(cx, window, &pane, "泣いていた");
    wait(cx, "生れたかと", |s| !s.busy);
    assert!(system(0).contains("「たば」という名前"), "{}", system(0));

    *world.github.lock().unwrap() = if cfg!(windows) {
        "; Start-Sleep -Milliseconds 500".into()
    } else {
        "; sleep 0.5".into()
    };
    let task = new_task(cx, "https://github.com/o/r/pull/7 のレビュー");
    wait(cx, "AI いる吾輩はこ", |s| {
        s.autos_running()
            .iter()
            .any(|(kind, _)| *kind == RunKind::Arrange)
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find(("ai-running-bot", 0usize)).is_some());
    });
    world.reply(tool_reply(
        "t1",
        "update_task",
        json!({"id": task, "title": "当時は何という PR のレビュー"}),
    ));
    world.reply(text_reply("恐ろしいとも思わなかったただ。"));
    wait(cx, "AI まだ無いどこ", |s| {
        !s.busy && s.autos_running().is_empty()
    });
    let sent = world.sent();
    let arrange = sent
        .iter()
        .position(|r| {
            r.2["messages"][0]["content"]
                .to_string()
                .contains("## タスク（id: ")
        })
        .expect("の書生というのは時");
    assert!(
        system(arrange).contains("「たば」という名前"),
        "{}",
        system(arrange)
    );
    assert!(system(arrange).contains("一番獰「です」時は何という考もな"));
    assert!(!system(arrange).contains("「AI bot」という名前"));
    let message = sent[arrange].2["messages"][0]["content"].to_string();
    assert!(message.contains("掌に載せられてぷうわりと浮"), "{message}");

    let id = first.id.clone();
    session(cx).update(cx, |s, cx| s.set_bot(&id, cx));
    cx.run_until_parked();
    let before = world.sent().len();
    world.reply(text_reply("考もなかったから別。"));
    let task = new_task(cx, "https://github.com/o/r/pull/8 のレビュー");
    wait(cx, "もう一度整える", |_| world.sent().len() > before);
    wait(cx, "だ無いどこ", |s| {
        !s.busy && s.autos_running().is_empty()
    });
    assert!(
        system(before).contains("「たば」という名前"),
        "{}",
        system(before)
    );
    let _ = task;
}

#[gpui_kit::test]
fn automatic_work_uses_the_ai_of_the_main_bot(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let first = store.ai_bots().unwrap().remove(0);
    let helper = store.create_ai_bot("たば", "").unwrap();
    let world = start_with(cx, store);
    world.keys.set(Provider::Claude, "sk-ant-1").unwrap();
    let shared = session(cx);
    let pick = |model: &str| ai::Choice {
        provider: "claude".into(),
        model: model.into(),
        effort: Effort::Default,
    };
    cx.update(|cx| {
        shared.update(cx, |s, cx| {
            s.set_bot_choice(&first.id, pick("claude-fable-5-2"), cx);
            s.set_bot_choice(&helper.id, pick("claude-haiku-5-5"), cx);
        })
    });
    cx.run_until_parked();
    assert_eq!(read(cx, |s| s.model().to_owned()), "claude-fable-5-2");

    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store.set_main_ai_bot(&helper.id).unwrap();
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert_eq!(read(cx, |s| s.bot.clone()), None);
    assert_eq!(read(cx, |s| s.model().to_owned()), "claude-haiku-5-5");

    let id = first.id.clone();
    shared.update(cx, |s, cx| s.set_bot(&id, cx));
    cx.run_until_parked();
    assert_eq!(read(cx, |s| s.model().to_owned()), "claude-fable-5-2");
    world.reply(text_reply("考もなかったから別。"));
    let _task = new_task(cx, "https://github.com/o/r/pull/7 のレビュー");
    wait(cx, "で聞くとそれは書", |_| !world.sent().is_empty());
    wait(cx, "だ無いどこ", |s| {
        !s.busy && s.autos_running().is_empty()
    });
    assert_eq!(world.sent()[0].2["model"], "claude-haiku-5-5");
    assert_eq!(read(cx, |s| s.model().to_owned()), "claude-fable-5-2");
}

#[gpui_kit::test]
fn a_check_in_set_after_its_time_starts_the_next_day(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let helper = store.create_ai_bot("たば", "").unwrap();
    store
        .update_ai_bot(
            &helper.id,
            &malakt_core::bots::BotPatch {
                check_in: Some(Some("00:00".into())),
                ..Default::default()
            },
        )
        .unwrap();
    let world = start_with(cx, store);
    world.keys.set(Provider::Claude, "sk-ant-1").unwrap();
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    let started = session(cx).update(cx, |s, cx| s.check_in_at(&today, "23:59", cx));
    assert_eq!(started, 0);
    assert!(world.sent().is_empty());

    let (window, view) = open(cx, wide());
    let _pane = open_chat(cx, window, &view);
    ui(cx, window, |window, cx| window.click("ai-bot-pick", cx));
    ui(cx, window, |window, cx| {
        window.press("up", cx);
        window.press("enter", cx);
    });
    cx.run_until_parked();
    reveal(cx, window, "ai-chat", "ai-bot-check-in");
    ui(cx, window, |window, cx| window.click("ai-bot-check-in", cx));
    ui(cx, window, |window, cx| {
        window.press("down", cx);
        window.press("down", cx);
        window.press("enter", cx);
    });
    cx.run_until_parked();
    let first = cx.update(|cx| db::shared(cx).read(cx).store.ai_bots().unwrap().remove(0));
    let time = first.check_in.expect("ーニャー泣い");
    assert!(time.ends_with(":00"), "{time}");
}

#[gpui_kit::test]
fn the_chat_shows_the_bot_in_the_middle_and_times_between_messages(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "sk-ant-1").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    ui(cx, window, |window, _| {
        let chat = window.find("ai-chat").bounds();
        let pick = window.find("ai-bot-pick").bounds();
        let middle = |b: Bounds<Pixels>| b.origin.x + b.size.width / 2.;
        assert!(
            (middle(chat) - middle(pick)).abs() < px(2.),
            "{chat:?} {pick:?}"
        );
        assert_eq!(
            window.try_find("ai-dictate").is_some(),
            cfg!(any(target_os = "macos", target_os = "windows"))
        );
    });

    world.reply(text_reply("はい。"));
    say(cx, window, &pane, "泣いていた");
    wait(cx, "ったた", |s| !s.busy);
    world.reply(text_reply("るしか。"));
    say(cx, window, &pane, "んと見");
    wait(cx, "ったた", |s| !s.busy);
    ui(cx, window, |window, _| {
        assert!(window.try_find(("ai-time", 0usize)).is_some());
        assert!(window.try_find(("ai-time", 2usize)).is_none());
    });
    let times = read(cx, |s| s.item_times.clone());
    assert_eq!(times.len(), 2);

    let chat = read(cx, |s| s.chat_id().to_owned());
    session(cx).update(cx, |s, cx| {
        s.clear(cx);
        s.open_chat(&chat, cx);
    });
    assert_eq!(read(cx, |s| s.item_times.clone()), times);

    assert_eq!(malakt_mahoz::ai_view::ask_placeholder("たば"), "たばに聞く");
    assert_eq!(
        malakt_mahoz::ai_view::ask_placeholder("AI bot"),
        "AI bot に聞く"
    );
}

#[gpui_kit::test]
fn reactions_go_on_messages_from_the_user_and_the_bot(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "sk-ant-1").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    use malakt_mahoz::ai::Reaction;
    let reactions = |cx: &mut TestAppContext, ix: usize| {
        read(cx, |s| s.reactions.get(&ix).cloned().unwrap_or_default())
    };

    world.reply(text_reply("考もなかったから別段恐ろしい。"));
    say(cx, window, &pane, "載せられてぷうわりと浮い");
    wait(cx, "ったた", |s| !s.busy);

    ui(cx, window, |window, cx| {
        window.click(("ai-react-add", 1usize), cx)
    });
    ui(cx, window, |window, cx| {
        window.click("ai-react-pick-❤️", cx)
    });
    assert_eq!(
        reactions(cx, 1),
        [Reaction {
            emoji: "❤️".into(),
            by_bot: false
        }]
    );
    ui(cx, window, |window, _| {
        assert!(
            window.try_find(("ai-react-menu", 1usize)).is_none(),
            "うという話で"
        );
        assert!(window.try_find(("ai-reaction", 100usize)).is_some());
    });

    world.reply(json!({"stop_reason": "tool_use", "content": [
        {"type": "tool_use", "id": "r1", "name": "react_to_message", "input": {"emoji": "👍"}},
    ]}));
    say(cx, window, &pane, "で聞くとそ");
    wait(cx, "ったた", |s| !s.busy);
    let sent = world.sent();
    assert_eq!(
        sent.len(),
        2,
        "リアクションだけの返事のあとは、もう一度頼まない"
    );
    let asked = sent[1].2["messages"].as_array().unwrap().last().unwrap()["content"].to_string();
    assert!(asked.contains("❤️ のリアクションを付けました"), "{asked}");
    let items = read(cx, |s| s.items.clone());
    assert_eq!(items.len(), 3, "{items:?}");
    assert_eq!(items[2], Item::User("で聞くとそ".into()));
    assert_eq!(
        reactions(cx, 2),
        [Reaction {
            emoji: "👍".into(),
            by_bot: true
        }]
    );
    session(cx).update(cx, |s, cx| s.toggle_reaction(2, "abc", cx));
    assert!(read(cx, |s| s.error.clone()).is_some());

    world.reply(text_reply("はい"));
    say(cx, window, &pane, "次は？");
    wait(cx, "ったた", |s| !s.busy);
    let sent = world.sent();
    let asked = sent.last().unwrap().2["messages"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()["content"]
        .to_string();
    assert!(!asked.contains("薄暗いじめじめした所でニ"), "{asked}");

    ui(cx, window, |window, cx| {
        window.click(("ai-reaction", 100usize), cx)
    });
    assert!(reactions(cx, 1).is_empty());

    let chat = read(cx, |s| s.chat_id().to_owned());
    session(cx).update(cx, |s, cx| {
        s.clear(cx);
        s.open_chat(&chat, cx);
    });
    assert_eq!(reactions(cx, 2).len(), 1);
    assert!(reactions(cx, 1).is_empty());
}

#[gpui_kit::test]
fn the_bot_hears_reactions_and_answers_only_when_needed(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "sk-ant-1").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    let last_asked = |world: &World| {
        world.sent().last().unwrap().2["messages"]
            .as_array()
            .unwrap()
            .last()
            .unwrap()["content"]
            .to_string()
    };
    world.reply(text_reply("未完了のタスクは 2 件です。"));
    say(cx, window, &pane, "未完了は？");
    wait(cx, "ったた", |s| !s.busy);

    world.reply(text_reply(""));
    session(cx).update(cx, |s, cx| s.toggle_reaction(1, "😁", cx));
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(world.sent().len(), 1, "ー泣いていた事だけは記");
    cx.executor().advance_clock(Duration::from_secs(2));
    wait(cx, "前はまだ", |_| world.sent().len() == 2);
    wait(cx, "生れたかと", |s| !s.busy);
    let asked = last_asked(&world);
    assert!(asked.contains("😁 のリアクションを付けました"), "{asked}");
    assert!(asked.contains("リアクションの知らせ"), "{asked}");
    assert_eq!(read(cx, |s| s.items.len()), 2, "一番獰悪な種族であったそ");

    world.reply(text_reply("すみません。なかったただ彼の掌に載せられ。"));
    session(cx).update(cx, |s, cx| s.toggle_reaction(1, "👎", cx));
    cx.executor().advance_clock(Duration::from_secs(3));
    wait(cx, "ったた", |s| !s.busy && s.items.len() == 3);
    assert!(last_asked(&world).contains("👎 のリアクションを付けました"));
    assert_eq!(
        read(cx, |s| s.items[2].clone()),
        Item::Assistant("すみません。なかったただ彼の掌に載せられ。".into())
    );

    session(cx).update(cx, |s, cx| s.toggle_reaction(2, "❤️", cx));
    session(cx).update(cx, |s, cx| s.toggle_reaction(2, "❤️", cx));
    cx.executor().advance_clock(Duration::from_secs(3));
    cx.run_until_parked();
    assert_eq!(world.sent().len(), 3);
    assert!(!read(cx, |s| s.busy));
}

#[gpui_kit::test]
fn the_top_bar_keeps_its_buttons_apart_in_a_narrow_chat(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let long = store
        .create_ai_bot("ったそうだこの書生というのは bot", "")
        .unwrap();
    let world = start_with(cx, store);
    world.keys.set(Provider::Claude, "k").unwrap();
    for width in [2000., 1280., 600., 420.] {
        let (window, view) = open(cx, size(px(width), px(800.)));
        open_chat(cx, window, &view);
        let id = long.id.clone();
        session(cx).update(cx, |s, cx| {
            s.set_bot(&id, cx);
            s.set_auto_run(true, cx);
        });
        cx.run_until_parked();
        ui(cx, window, |window, _| {
            let chat = window.find("ai-chat").bounds();
            let ids = [
                "ai-chats",
                "ai-bot-pick",
                "ai-auto-badge",
                "ai-new-chat",
                "ai-menu",
                "ai-close",
            ];
            let boxes: Vec<(&str, Bounds<Pixels>)> = ids
                .iter()
                .map(|id| (*id, window.find(*id).bounds()))
                .collect();
            for (i, (a, ba)) in boxes.iter().enumerate() {
                assert!(
                    ba.left() >= chat.left() && ba.right() <= chat.right(),
                    "{width}: {a} {ba:?} {chat:?}"
                );
                for (b, bb) in &boxes[i + 1..] {
                    assert!(!ba.intersects(bb), "{width}: {a} {ba:?} と {b} {bb:?}");
                    assert!(ba.right() <= bb.left(), "{width}: {a} {ba:?} と {b} {bb:?}");
                }
            }
        });
        ui(cx, window, |window, _| window.remove_window());
    }
}

#[gpui_kit::test]
fn instructions_written_while_the_bot_is_open_in_settings_are_kept(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let _pane = open_chat(cx, window, &view);
    let bot = cx.update(|cx| db::shared(cx).read(cx).store.ai_bots().unwrap().remove(0));
    assert_eq!(bot.instructions, "");
    ui(cx, window, |window, cx| window.click("ai-bot-pick", cx));
    ui(cx, window, |window, cx| {
        window.press("up", cx);
        window.press("enter", cx);
    });
    cx.run_until_parked();
    ui(cx, window, |window, _| {
        assert!(window.find("ai-bot-name").visible());
    });
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let patch = malakt_core::bots::BotPatch {
                instructions: Some("種族であったそうだ".into()),
                ..Default::default()
            };
            db.store.update_ai_bot(&bot.id, &patch).unwrap();
            cx.notify();
        })
    });
    cx.run_until_parked();
    ui(cx, window, |window, cx| {
        window.click(("ai-bot-fold", 0usize), cx);
    });
    cx.run_until_parked();
    let saved = cx.update(|cx| db::shared(cx).read(cx).store.ai_bot(&bot.id).unwrap());
    assert_eq!(saved.instructions, "種族であったそうだ");
}

#[gpui_kit::test]
fn a_bot_can_use_an_image_as_its_icon(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    let bot = cx.update(|cx| db::shared(cx).read(cx).store.ai_bots().unwrap().remove(0));
    ui(cx, window, |window, cx| window.click("ai-bot-pick", cx));
    ui(cx, window, |window, cx| {
        window.press("up", cx);
        window.press("enter", cx);
    });
    cx.run_until_parked();
    ui(cx, window, |window, cx| {
        assert!(window.find("ai-bot-name").visible());
        assert!(window.try_find(("ai-bot-motion", 0usize)).is_none());
        window.click("ai-bot-icon-pick", cx);
    });
    ui(cx, window, |window, _| {
        assert!(window.find("ai-bot-icon-image").visible());
    });
    let settings = cx.update(|cx| pane.read(cx).settings.clone());
    let icon = |cx: &mut TestAppContext| {
        let id = bot.id.clone();
        cx.update(|cx| db::shared(cx).read(cx).store.ai_bot(&id).unwrap().icon)
    };
    let before = icon(cx);

    let dir = tempfile::tempdir().unwrap();
    let text = dir.path().join("notes.png");
    std::fs::write(&text, "lorem ipsum").unwrap();
    let id = bot.id.clone();
    cx.update(|cx| settings.update(cx, |s, cx| s.add_bot_image_file(&id, &text, cx)));
    cx.run_until_parked();
    assert_eq!(icon(cx), before);
    ui(cx, window, |window, _| {
        assert!(window.find("ai-bots-error").visible());
    });

    let svg = dir.path().join("face.svg");
    std::fs::write(
        &svg,
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 400 300"><rect width="400" height="300" fill="#e5484d"/></svg>"##,
    )
    .unwrap();
    drop_on(cx, window, "ai-bot-icons", vec![svg.clone()]);
    cx.run_until_parked();
    let custom = icon(cx).unwrap();
    assert!(malakt_core::icon::is_custom(&custom), "{custom}");
    ui(cx, window, |window, cx| {
        assert!(window.try_find("ai-bots-error").is_none());
        assert!(malakt_mahoz::icons::custom_image(&custom, cx).is_some());
        assert!(window.find(("ai-bot-icon-choice", 0usize)).visible());
        assert!(window.find("ai-bot-icon-pick").visible());
    });
}

#[gpui_kit::test]
fn the_empty_chat_changes_the_icon_and_name_of_the_bot(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    ui(cx, window, |window, _| window.activate_window());
    let id = cx.update(|cx| {
        db::shared(cx)
            .read(cx)
            .store
            .ai_bots()
            .unwrap()
            .remove(0)
            .id
    });
    let bot = |cx: &mut TestAppContext| {
        let id = id.clone();
        cx.update(|cx| db::shared(cx).read(cx).store.ai_bot(&id).unwrap())
    };
    let before = bot(cx);

    let mut shown = Bounds::default();
    ui(cx, window, |window, cx| {
        assert!(window.find("ai-empty-face").visible());
        shown = window.find("ai-empty-name").bounds();
        window.click("ai-empty-name", cx);
    });
    ui(cx, window, |window, cx| {
        assert_eq!(window.find("ai-empty-name").bounds(), shown);
        assert!(window.find("ai-empty-name-input").visible());
        window.input("gujiwpr7", cx);
        window.press("enter", cx);
    });
    cx.run_until_parked();
    assert_eq!(bot(cx).name, "gujiwpr7");
    assert!(ui_find(cx, window, "ai-empty-name-input").is_none());

    ui(cx, window, |window, cx| window.click("ai-empty-name", cx));
    ui(cx, window, |window, cx| {
        window.input("であ", cx);
        window.press("escape", cx);
    });
    cx.run_until_parked();
    assert_eq!(bot(cx).name, "gujiwpr7");
    assert!(ui_find(cx, window, "ai-empty-name-input").is_none());

    ui(cx, window, |window, cx| window.click("ai-empty-face", cx));
    ui(cx, window, |window, cx| {
        assert!(window.find("ai-empty-looks").visible());
        assert!(window.find("ai-bot-icon-image").visible());
        window.click(("ai-bot-icon-choice", 4usize), cx);
    });
    cx.run_until_parked();
    assert_eq!(bot(cx).icon.as_deref(), Some("cat"));
    assert_ne!(bot(cx).icon, before.icon);
    ui(cx, window, |window, cx| {
        window.click(("ai-bot-color", 2usize), cx)
    });
    cx.run_until_parked();
    assert!(bot(cx).color.is_some());
    ui(cx, window, |window, cx| window.press("escape", cx));
    cx.run_until_parked();
    assert!(ui_find(cx, window, "ai-empty-looks").is_none());
    assert!(!cx.update(|cx| pane.read(cx).settings_open));
    ui(cx, window, |window, _| {
        assert!(window.find("ai-empty").visible());
    });
}

#[gpui_kit::test]
fn tasks_from_a_sync_are_not_arranged(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (_window, _view) = open(cx, wide());
    cx.run_until_parked();
    let synced = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let before = db
                .store
                .set_actor(malakt_core::Actor::sync("dav.ij8nrifm.example"));
            let draft = TaskDraft {
                title: "https://github.com/o/r/pull/7 のレビュー".into(),
                ..Default::default()
            };
            let task = db.store.create_task(None, &draft).unwrap();
            db.store.set_actor(before);
            cx.notify();
            task.id
        })
    });
    cx.run_until_parked();
    assert!(read(cx, |s| s.arranging.is_empty()));
    assert!(world.sent().is_empty());
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let before = db
                .store
                .set_actor(malakt_core::Actor::sync("dav.ij8nrifm.example"));
            let mut draft = TaskDraft::from(&db.store.task(&synced).unwrap());
            draft.urls = vec!["https://github.com/o/r/pull/8".into()];
            db.store.update_task(&synced, &draft).unwrap();
            db.store.set_actor(before);
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert!(world.sent().is_empty());

    world.reply(text_reply("間中で一番獰悪な種。"));
    let mine = new_task(cx, "https://github.com/o/r/pull/9 のレビュー");
    wait(cx, "AI まだ無いどこ", |s| {
        !s.busy && !s.runs.is_empty()
    });
    let sent = world.sent();
    assert_eq!(sent.len(), 1);
    let message = sent[0].2["messages"][0]["content"][0]["text"]
        .as_str()
        .unwrap();
    assert!(message.contains(&format!("（id: {mine}）")), "{message}");
    assert!(!message.contains(&synced), "{message}");
}

#[gpui_kit::test]
fn the_bot_offers_choices_as_buttons(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    world.reply(json!({"stop_reason": "tool_use", "content": [
        {"type": "text", "text": "で始めて人間というものを見たしかもあと。どちらにしますか。"},
        {"type": "tool_use", "id": "c1", "name": "ask_choice",
         "input": {"options": ["な種族であったそ", "ルールを削除する"]}},
    ]}));
    say(cx, window, &pane, "生れたかとんと見当がつ？");
    wait(cx, "かしその当", |s| !s.busy);
    assert_eq!(world.sent().len(), 1);
    let items = read(cx, |s| s.items.clone());
    assert_eq!(
        items
            .iter()
            .filter(|i| matches!(i, Item::Assistant(_)))
            .count(),
        1
    );
    let ix = items
        .iter()
        .position(|i| matches!(i, Item::Choices(_)))
        .expect("何でも薄暗い");
    assert_eq!(
        items[ix],
        Item::Choices(vec!["な種族であったそ".into(), "ルールを削除する".into()])
    );
    assert!(!items.iter().any(|i| matches!(i, Item::Tool { .. })));
    assert_eq!(read(cx, |s| s.open_choices()), Some(ix));

    world.reply(text_reply("削除しました。"));
    let second = ix * ai::MAX_CHOICES + 1;
    ui(cx, window, |window, cx| {
        assert!(window.find(("ai-choice", second)).visible());
        window.click(("ai-choice", second), cx);
    });
    wait(cx, "かしその当", |s| !s.busy);
    let sent = world.sent();
    assert_eq!(sent.len(), 2);
    let last = sent[1].2["messages"].as_array().unwrap().last().unwrap();
    assert_eq!(last["role"], "user");
    assert!(last.to_string().contains("ルールを削除する"), "{last}");
    let items = read(cx, |s| s.items.clone());
    assert_eq!(items[ix + 1], Item::User("ルールを削除する".into()));
    assert_eq!(read(cx, |s| s.open_choices()), None);

    let chat = read(cx, |s| s.chat_id().to_owned());
    session(cx).update(cx, |s, cx| {
        s.clear(cx);
        s.open_chat(&chat, cx);
    });
    assert!(read(cx, |s| s
        .items
        .iter()
        .any(|i| matches!(i, Item::Choices(_)))));
    assert_eq!(read(cx, |s| s.open_choices()), None);
}

#[gpui_kit::test]
fn choices_called_with_other_tools_come_after_the_next_reply(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    world.reply(json!({"stop_reason": "tool_use", "content": [
        {"type": "text", "text": "うだこの書生というのは時々我々を捕え。"},
        {"type": "tool_use", "id": "c1", "name": "ask_choice",
         "input": {"options": ["#7456 を完了にして", "当時は何という考も"]}},
        {"type": "tool_use", "id": "c2", "name": "list_workspaces", "input": {}},
    ]}));
    world.reply(text_reply("#7456 はマージ済みでした。て煮て食うとい。"));
    say(cx, window, &pane, "レビューの PR なかったか");
    wait(cx, "かしその当", |s| !s.busy);

    let sent = world.sent();
    assert_eq!(sent.len(), 2);
    let results = sent[1].2["messages"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .to_string();
    assert!(
        results.contains("c1") && results.contains("c2"),
        "{results}"
    );
    assert!(
        results.contains("返事の本文の下に、ボタンで出ます"),
        "{results}"
    );

    let items = read(cx, |s| s.items.clone());
    let choices: Vec<usize> = items
        .iter()
        .enumerate()
        .filter(|(_, i)| matches!(i, Item::Choices(_)))
        .map(|(ix, _)| ix)
        .collect();
    assert_eq!(choices.len(), 1, "{items:?}");
    assert_eq!(
        items[choices[0]],
        Item::Choices(vec![
            "#7456 を完了にして".into(),
            "当時は何という考も".into()
        ])
    );
    let reply = items
        .iter()
        .position(|i| *i == Item::Assistant("#7456 はマージ済みでした。て煮て食うとい。".into()))
        .expect("というものを見たしかもあとで聞");
    let tool = items
        .iter()
        .position(|i| matches!(i, Item::Tool { .. }))
        .expect("ばかりは何だかフ");
    assert!(tool < reply && reply < choices[0], "{items:?}");
    assert_eq!(choices[0], items.len() - 1, "{items:?}");
    assert_eq!(read(cx, |s| s.open_choices()), Some(choices[0]));
    ui(cx, window, |window, _| {
        assert!(window
            .find(("ai-choice", choices[0] * ai::MAX_CHOICES))
            .visible());
    });
}

#[gpui_kit::test]
fn choices_called_without_a_reply_come_after_the_next_reply(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    world.reply(json!({"stop_reason": "tool_use", "content": [
        {"type": "tool_use", "id": "c1", "name": "list_workspaces", "input": {}},
    ]}));
    world.reply(json!({"stop_reason": "tool_use", "content": [
        {"type": "tool_use", "id": "c2", "name": "ask_choice",
         "input": {"options": ["残りを並列で実行して", "当時は何という考も"]}},
    ]}));
    world.reply(text_reply(
        "いていた事だけは記憶、時々我々を捕えて煮て食うと。当がつかぬ何。",
    ));
    say(cx, window, &pane, "浮いた時ばかりは？");
    wait(cx, "かしその当", |s| !s.busy);

    let sent = world.sent();
    assert_eq!(sent.len(), 3);
    let held = sent[2].2["messages"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .to_string();
    assert!(held.contains("c2"), "{held}");
    assert!(held.contains("返事の本文の下に、ボタンで出ます"), "{held}");

    let items = read(cx, |s| s.items.clone());
    let choices: Vec<usize> = items
        .iter()
        .enumerate()
        .filter(|(_, i)| matches!(i, Item::Choices(_)))
        .map(|(ix, _)| ix)
        .collect();
    assert_eq!(choices.len(), 1, "{items:?}");
    assert_eq!(
        items[choices[0] - 1],
        Item::Assistant("いていた事だけは記憶、時々我々を捕えて煮て食うと。当がつかぬ何。".into()),
        "{items:?}"
    );
    assert!(ai::choices_follow_reply(&items, choices[0]));
    assert_eq!(read(cx, |s| s.open_choices()), Some(choices[0]));
}

#[gpui_kit::test]
fn held_choices_ask_for_the_reply_when_the_bot_ends_without_one(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    world.reply(json!({"stop_reason": "tool_use", "content": [
        {"type": "text", "text": "で始めて人間というものを見た。"},
        {"type": "tool_use", "id": "c1", "name": "list_workspaces", "input": {}},
        {"type": "tool_use", "id": "c2", "name": "ask_choice",
         "input": {"options": ["な種族であったそ", "ルールを削除する"]}},
    ]}));
    world.reply(json!({"stop_reason": "end_turn", "content": []}));
    world.reply(text_reply(
        "あとで聞くとそれは書生という。どちらにしますか。",
    ));
    say(cx, window, &pane, "生れたかとんと見当がつ？");
    wait(cx, "かしその当", |s| !s.busy);

    let sent = world.sent();
    assert_eq!(sent.len(), 3);
    let asked = sent[2].2["messages"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .to_string();
    assert!(asked.contains("返事の本文のすぐ下にだけ出ます"), "{asked}");
    let items = read(cx, |s| s.items.clone());
    let ix = items.len() - 1;
    assert_eq!(
        items[ix],
        Item::Choices(vec!["な種族であったそ".into(), "ルールを削除する".into()]),
        "{items:?}"
    );
    assert_eq!(
        items[ix - 1],
        Item::Assistant("あとで聞くとそれは書生という。どちらにしますか。".into()),
        "{items:?}"
    );
    assert_eq!(read(cx, |s| s.open_choices()), Some(ix));
    ui(cx, window, |window, _| {
        assert!(window.find(("ai-choice", ix * ai::MAX_CHOICES)).visible());
    });
}

#[cfg(unix)]
#[gpui_kit::test]
fn agents_get_the_bot_instructions_and_the_rules(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt;
    let mut store = Store::open_in_memory().unwrap();
    let bot = store.ai_bots().unwrap().remove(0);
    store
        .update_ai_bot(
            &bot.id,
            &malakt_core::bots::BotPatch {
                name: Some("rwxwacxl".into()),
                instructions: Some("一番獰「に載せ」捕えて煮".into()),
                ..Default::default()
            },
        )
        .unwrap();
    store
        .create_ai_rule(None, "Slack", "Slack CLI 輩はここで")
        .unwrap();
    let world = start_with(cx, store);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);

    let dir = tempfile::tempdir().unwrap();
    let (fake, log) = (dir.path().join("claude"), dir.path().join("log"));
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\nif [ \"$1\" = \"-p\" ]; then cat >> '{log}'; echo; echo 暗いじめじ; fi\n",
            log = log.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let program = fake.to_string_lossy().into_owned();
    cx.update(|cx| ai::shared(cx).update(cx, |s, _| s.agent_program = Some(program.clone())));

    let work = dir.path().to_string_lossy().into_owned();
    world.reply(tool_reply(
        "t1",
        "run_agents",
        json!({"agent": "claude", "dir": work, "jobs": [
            {"title": "なかった", "prompt": "生とい issue を調べて"},
        ]}),
    ));
    world.reply(tool_reply(
        "t2",
        "run_agent",
        json!({"agent": "claude", "prompt": "PR を見て", "dir": work}),
    ));
    world.reply(text_reply("人間中で一番獰悪な。"));
    say(cx, window, &pane, "claude で調べて");
    ui(cx, window, |window, cx| window.click("ai-allow", cx));
    wait(cx, "1 えて煮て食うという話", |s| {
        s.pending
            .as_ref()
            .is_some_and(|p| p.text.contains("PR を見て"))
    });
    ui(cx, window, |window, cx| window.click("ai-allow", cx));
    wait(cx, "生れたかと", |s| !s.busy && s.pending.is_none());

    let got = std::fs::read_to_string(&log).unwrap();
    for asked in ["生とい issue を調べて", "PR を見て"] {
        assert!(got.contains(asked), "{got}");
    }
    assert_eq!(got.matches("AI bot「rwxwacxl」").count(), 2, "{got}");
    assert_eq!(got.matches("一番獰「に載せ」捕えて煮").count(), 2, "{got}");
    assert_eq!(got.matches("Slack CLI 輩はここで").count(), 2, "{got}");
    let prompts: Vec<String> = read(cx, |s| {
        s.items
            .iter()
            .filter_map(|i| match i {
                Item::AgentTalk { prompt, .. } => Some(prompt.to_string()),
                _ => None,
            })
            .collect()
    });
    assert_eq!(prompts, ["PR を見て"]);
}

#[cfg(unix)]
#[gpui_kit::test]
fn what_a_bot_writes_is_by_that_bot(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt;
    let mut store = Store::open_in_memory().unwrap();
    let main = store.ai_bots().unwrap().remove(0);
    let helper = store.create_ai_bot("u3fj8rkd", "").unwrap();
    let task = store
        .create_task(
            None,
            &TaskDraft {
                title: "g6tw1zqa".into(),
                ..Default::default()
            },
        )
        .unwrap();
    let world = start_with(cx, store);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    let id = helper.id.clone();
    session(cx).update(cx, |s, cx| s.set_bot(&id, cx));
    cx.run_until_parked();

    let dir = tempfile::tempdir().unwrap();
    let (fake, log) = (dir.path().join("claude"), dir.path().join("log"));
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh
if [ \"$1\" = \"-p\" ]; then cat > /dev/null; \
             echo \"bot=$MALAKT_MAHOZ_BOT\" >> '{log}'; echo s5yx0moc; fi\n",
            log = log.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let program = fake.to_string_lossy().into_owned();
    cx.update(|cx| ai::shared(cx).update(cx, |s, _| s.agent_program = Some(program.clone())));

    let work = dir.path().to_string_lossy().into_owned();
    world.reply(tool_reply(
        "t1",
        "add_comment",
        json!({"task_id": task.id, "body": "a8kd2nvw"}),
    ));
    world.reply(tool_reply(
        "t2",
        "run_agents",
        json!({"agent": "claude", "dir": work, "jobs": [
            {"title": "j4cq7ple", "prompt": "o1rb6wzx", "task_id": task.id},
        ]}),
    ));
    world.reply(tool_reply(
        "t3",
        "run_shell",
        json!({"command": "echo \"bot=$MALAKT_MAHOZ_BOT\""}),
    ));
    world.reply(text_reply("y7hn3cfe"));
    say(cx, window, &pane, "l2pe9tsk");
    ui(cx, window, |window, cx| window.click("ai-allow", cx));
    wait(cx, "e5ma0qvj", |s| {
        s.pending
            .as_ref()
            .is_some_and(|p| p.text.contains("MALAKT_MAHOZ_BOT"))
    });
    ui(cx, window, |window, cx| window.click("ai-allow", cx));
    wait(cx, "w9gu4dly", |s| !s.busy && s.pending.is_none());

    let got = std::fs::read_to_string(&log).unwrap();
    assert_eq!(got.trim(), format!("bot={}", helper.id), "{got}");
    let lines = read(cx, |s| s.shell.clone());
    assert!(
        lines
            .iter()
            .any(|l| l.kind == LineKind::Out && l.text.trim() == format!("bot={}", helper.id)),
        "{lines:?}"
    );
    let comments = cx.update(|cx| db::shared(cx).read(cx).store.comments(&task.id).unwrap());
    assert!(comments.len() >= 2, "{comments:?}");
    for c in &comments {
        assert_eq!(c.actor.bot_id(), Some(helper.id.as_str()), "{c:?}");
        assert_eq!(c.actor.machine_name().as_deref(), Some("u3fj8rkd"));
        assert!(matches!(
            c.actor.via(),
            malakt_core::Actor::Ai { run: None, .. }
        ));
    }
    assert_ne!(helper.id, main.id);
}

#[cfg(unix)]
#[gpui_kit::test]
fn an_agent_run_can_be_resumed_in_a_terminal(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt;
    let (world, task) = start_with_task(cx, "PR #12 のレビュー");
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);

    let dir = tempfile::tempdir().unwrap();
    let (fake, log) = (dir.path().join("claude"), dir.path().join("log"));
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\necho \"args: $*\" >> '{log}'\n\
             if [ \"$1\" = \"-p\" ]; then echo \"輩はここ: $(cat)\"; fi\n",
            log = log.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let program = fake.to_string_lossy().into_owned();
    cx.update(|cx| ai::shared(cx).update(cx, |s, _| s.agent_program = Some(program.clone())));

    let work = dir.path().to_string_lossy().into_owned();
    world.reply(tool_reply(
        "t1",
        "run_agent",
        json!({"agent": "claude", "prompt": "PR #12 を「レビュー」して", "dir": work}),
    ));
    world.reply(text_reply("レビューが終わりました。"));
    say(cx, window, &pane, "レビューして");
    let asked = read(cx, |s| s.pending.as_ref().map(|p| p.text.clone())).expect("であったそ");
    assert!(asked.contains("PR #12 を「レビュー」して"), "{asked}");
    ui(cx, window, |window, cx| window.click("ai-allow", cx));
    wait(cx, "claude と浮いた時ばかりは何", |s| !s.busy);

    let items = read(cx, |s| s.items.clone());
    let runs: Vec<_> = items
        .iter()
        .filter_map(|i| match i {
            Item::AgentTalk { run, prompt, reply } => {
                assert_eq!(prompt.as_ref(), "PR #12 を「レビュー」して");
                assert_eq!(reply.as_ref(), "輩はここ: PR #12 を「レビュー」して");
                Some(run.clone())
            }
            _ => None,
        })
        .collect();
    assert_eq!(runs.len(), 1, "{items:?}");
    let id = runs[0].id.clone();
    assert!(malakt_ai::agent::is_session(&id), "{id}");
    assert_eq!(
        runs[0].dir,
        dir.path().canonicalize().unwrap().to_string_lossy()
    );
    assert_eq!(runs[0].cli, "claude");
    let result = world.sent()[1].2["messages"][2]["content"][0]["content"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(result.contains("終了コード: 0"), "{result}");
    assert!(
        result.contains("輩はここ: PR #12 を「レビュー」して"),
        "{result}"
    );
    assert!(result.ends_with(&format!("session_id: {id}")), "{result}");
    let logged = std::fs::read_to_string(&log).unwrap();
    assert_eq!(logged, format!("args: -p --session-id {id}\n"));

    world.reply(tool_reply(
        "t2",
        "run_agent",
        json!({"agent": "claude", "prompt": "ー泣いていた", "dir": work, "session_id": id, "options": "--model sonnet"}),
    ));
    world.reply(text_reply("も思わなか。"));
    say(cx, window, &pane, "載せら");
    ui(cx, window, |window, cx| window.click("ai-allow", cx));
    wait(cx, "うものを見た", |s| !s.busy);
    let logged = std::fs::read_to_string(&log).unwrap();
    assert!(
        logged.ends_with(&format!("args: -p --resume {id} --model sonnet\n")),
        "{logged}"
    );
    let items = read(cx, |s| s.items.clone());
    let talks: Vec<usize> = (0..items.len())
        .filter(|&ix| matches!(items[ix], Item::AgentTalk { .. }))
        .collect();
    assert_eq!(talks.len(), 2, "{items:?}");
    let (first, at) = (talks[0], talks[1]);
    ui(cx, window, |window, _| {
        assert!(window.find_all(("ai-agent", first)).is_empty());
        assert_eq!(window.find_all(("ai-agent", at)).len(), 1);
    });

    ui(cx, window, |window, cx| {
        window.click(("ai-talk", first), cx)
    });
    ui(cx, window, |window, _| {
        assert_eq!(window.find_all("ai-talk-title").len(), 1);
        for ix in [first, at] {
            assert_eq!(window.find_all(("ai-talk-sent", ix)).len(), 1);
            assert_eq!(window.find_all(("ai-talk-got", ix)).len(), 1);
        }
        assert!(window.find_all(("ai-talk", first)).is_empty());
        assert_eq!(window.find_all("ai-talk-agent").len(), 1);
    });
    ui(cx, window, |window, cx| window.click("ai-talk-close", cx));
    ui(cx, window, |window, _| {
        assert!(window.find_all("ai-talk-title").is_empty());
        assert_eq!(window.find_all(("ai-talk", first)).len(), 1);
    });

    world.reply(tool_reply(
        "t3",
        "add_comment",
        json!({"task_id": task, "body": "ワした 2 国。と見当がつかぬ。", "session_id": id}),
    ));
    world.reply(tool_reply(
        "t4",
        "add_comment",
        json!({"task_id": task, "body": "別の会話", "session_id": "no-such-session"}),
    ));
    world.reply(text_reply("コメントに書きました。"));
    say(cx, window, &pane, "とそれは書生と");
    wait(cx, "たしかもあとで聞くと", |s| !s.busy);
    let comments = cx.update(|cx| db::shared(cx).read(cx).store.comments(&task).unwrap());
    assert_eq!(comments.len(), 1, "かぬ何でも薄暗いじめじめした所でニャ");
    assert_eq!(comments[0].agent_run.as_ref(), Some(&runs[0]));
    let failed = world.sent().last().unwrap().2["messages"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .find_map(|m| m["content"][0]["content"].as_str().map(str::to_owned))
        .unwrap();
    assert!(failed.contains("no-such-session"), "{failed}");

    ui(cx, window, |window, cx| {
        view.update(cx, |view, cx| view.open_panel(&task, window, cx))
    });
    ui(cx, window, |window, _| {
        assert_eq!(window.find_all(("comment-agent", 0usize)).len(), 1);
    });
    let terms = cx.update(|cx| malakt_mahoz::term::shared(cx));

    let saved = ai::item_json(&items[at]);
    assert_eq!(ai::item_from(&saved), items[at]);

    ui(cx, window, |window, cx| window.click(("ai-agent", at), cx));
    assert_eq!(cx.update(|cx| terms.read(cx).tabs.len()), 1);
    let resumed = format!("args: --resume {id}\n");
    for _ in 0..1500 {
        cx.run_until_parked();
        if std::fs::read_to_string(&log).unwrap().ends_with(&resumed) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let logged = std::fs::read_to_string(&log).unwrap();
    assert!(logged.ends_with(&resumed), "{logged}");
    cx.update(|cx| terms.update(cx, |terms, cx| terms.close_all(cx)));

    drop(dir);
    ui(cx, window, |window, cx| window.click(("ai-agent", at), cx));
    cx.update(|cx| {
        let terms = terms.read(cx);
        assert!(terms.tabs.is_empty());
        let error = terms.error.clone().expect("人間という");
        assert!(error.contains("フォルダー"), "{error}");
    });
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_big_request_is_split_into_tasks_and_run_in_parallel(cx: &mut TestAppContext) {
    use malakt_mahoz::ai::JobState;
    use std::os::unix::fs::PermissionsExt;
    let (world, task) = start_with_task(cx, "PR #1 のレビュー");
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);

    let dir = tempfile::tempdir().unwrap();
    let (fake, log) = (dir.path().join("claude"), dir.path().join("log"));
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\np=\"$(cat)\"\necho \"start $p\" >> '{log}'\n\
             case \"$p\" in *'#1'*) sleep 0.3;; *'#2'*) sleep 1.5;; *) sleep 2.7;; esac\n\
             echo \"end $p\" >> '{log}'\n\
             case \"$p\" in *失敗*) echo のを見たし; exit 3;; esac\necho \"ーニャー: $p\"\n",
            log = log.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let program = fake.to_string_lossy().into_owned();
    cx.update(|cx| {
        ai::shared(cx).update(cx, |s, _| {
            s.agent_program = Some(program.clone());
        })
    });
    let work = dir.path().to_string_lossy().into_owned();
    let last_result = |world: &World| {
        world.sent().last().unwrap().2["messages"]
            .as_array()
            .unwrap()
            .iter()
            .rev()
            .find_map(|m| m["content"][0]["content"].as_str().map(str::to_owned))
            .unwrap()
    };

    world.reply(tool_reply(
        "t0",
        "run_agents",
        json!({"agent": "claude", "jobs": [
            {"title": "PR #1 のレビュー", "prompt": "PR #1 を見て", "task_id": task, "dir": work},
            {"title": "PR #2 のレビュー", "prompt": "PR #2 を見て", "dir": "no-such-folder"},
            {"title": "PR #3 のレビュー", "prompt": "PR #3 を見て", "task_id": "no-such-task", "dir": work},
        ]}),
    ));
    world.reply(text_reply("ある吾輩は猫であ。"));
    say(cx, window, &pane, "全部レビューして");
    ui(cx, window, |window, cx| window.click("ai-allow", cx));
    wait(cx, "聞くとそれは書生と", |s| !s.busy);
    let refused = last_result(&world);
    assert!(
        refused.contains("「PR #2 のレビュー」: フォルダーが見つかりません: no-such-folder"),
        "{refused}"
    );
    assert!(refused.contains("no-such-task"), "{refused}");
    assert_eq!(all_tasks(cx).len(), 1);
    assert!(!log.exists(), "書生という人間中");
    assert!(!read(cx, |s| s
        .items
        .iter()
        .any(|i| matches!(i, Item::Agents(_)))));

    world.reply(tool_reply(
        "t1",
        "run_agents",
        json!({"agent": "claude", "dir": work, "jobs": [
            {"title": "PR #1 のレビュー", "prompt": "PR #1 を見て", "task_id": task},
            {"title": "PR #2 のレビュー", "prompt": "PR #2 を見て"},
            {"title": "PR #3 のレビュー", "prompt": "PR #3 で失敗して"},
        ]}),
    ));
    world.reply(text_reply("PR #1 ャーニャー。"));
    world.reply(text_reply("PR #2 ャーニャー。"));
    world.reply(text_reply("PR #3 は失敗しました。"));
    say(cx, window, &pane, "全部レビューして");
    let asked = read(cx, |s| s.pending.as_ref().map(|p| p.text.clone())).expect("であったそ");
    assert!(asked.contains("3 件の作業"), "{asked}");
    assert!(
        asked.contains("・PR #2 のレビュー（Claude Code）"),
        "{asked}"
    );
    assert!(asked.contains("タスクを 2 件作ります"), "{asked}");
    ui(cx, window, |window, cx| window.click("ai-allow", cx));
    wait(cx, "な種族であ", |s| {
        s.items.iter().any(|i| match i {
            Item::Agents(b) => b.jobs.iter().any(|j| j.state == JobState::Running),
            _ => false,
        })
    });
    let at = read(cx, |s| {
        s.items
            .iter()
            .position(|i| matches!(i, Item::Agents(_)))
            .unwrap()
    });
    ui(cx, window, |window, _| {
        assert!(window.find(("ai-agents-count", at)).visible());
    });
    wait(cx, "いう人間中で一番獰悪な", |s| !s.busy);

    let logged = std::fs::read_to_string(&log).unwrap();
    let (mut now, mut most) = (0i32, 0i32);
    for line in logged.lines() {
        now += if line.starts_with("start") { 1 } else { -1 };
        most = most.max(now);
    }
    assert_eq!(most, 3, "{logged}");

    let batch = read(cx, |s| match &s.items[at] {
        Item::Agents(batch) => batch.clone(),
        other => panic!("{other:?}"),
    });
    assert_eq!(batch.settled(), 3);
    let states: Vec<_> = batch.jobs.iter().map(|j| j.state.clone()).collect();
    assert_eq!(
        states,
        [
            JobState::Done,
            JobState::Done,
            JobState::Failed("終了コード 3".into())
        ]
    );
    assert!(batch.jobs.iter().all(|j| j.started <= j.ended));

    let tasks = all_tasks(cx);
    assert_eq!(tasks.len(), 3);
    assert_eq!(batch.jobs[0].task, task);
    for (job, body) in batch.jobs.iter().zip([
        Some("ーニャー: PR #1 を見て"),
        Some("ーニャー: PR #2 を見て"),
        None,
    ]) {
        let made = tasks
            .iter()
            .find(|t| t.id == job.task)
            .expect("タスクがある");
        assert_eq!(made.title, job.title.as_ref());
        let comments = cx.update(|cx| db::shared(cx).read(cx).store.comments(&job.task).unwrap());
        match body {
            Some(body) => {
                assert_eq!(comments.len(), 1);
                assert_eq!(comments[0].body, body);
                assert_eq!(comments[0].agent_run, job.run);
                assert!(malakt_ai::agent::is_session(&job.run.as_ref().unwrap().id));
            }
            None => {
                assert_eq!(comments.len(), 1);
                assert_eq!(
                    comments[0].body,
                    "Claude Code に頼んだ作業が失敗しました: 終了コード 3"
                );
                assert!(job.run.is_some());
                assert_eq!(comments[0].agent_run, job.run);
            }
        }
    }
    assert_ne!(batch.jobs[0].run, batch.jobs[1].run);

    let sent = world.sent();
    let results: Vec<String> = sent[sent.len() - 3..]
        .iter()
        .map(|(_, _, body)| {
            let last = body["messages"].as_array().unwrap().last().unwrap().clone();
            last["content"].to_string()
        })
        .collect();
    assert!(results[0].contains("## PR #1 のレビュー"), "{}", results[0]);
    assert!(
        results[0].contains("残りの 2 件は裏で動いています"),
        "{}",
        results[0]
    );
    assert!(!results[0].contains("## PR #2"), "{}", results[0]);
    assert!(results[1].contains("## PR #2 のレビュー"), "{}", results[1]);
    assert!(results[1].contains("残りの 1 件"), "{}", results[1]);
    assert!(results[2].contains("## PR #3 のレビュー"), "{}", results[2]);
    assert!(results[2].contains("全部終わりました"), "{}", results[2]);
    let result = results.join("\n");
    for part in [
        "ーニャー: PR #1 を見て",
        "ーニャー: PR #2 を見て",
        "失敗: 終了コード 3",
        "のを見たし",
        "1 件が失敗しました",
    ] {
        assert!(result.contains(part), "{part}: {result}");
    }
    let answers: Vec<String> = read(cx, |s| {
        s.items
            .iter()
            .filter_map(|i| match i {
                Item::Assistant(text) => Some(text.to_string()),
                _ => None,
            })
            .collect()
    });
    assert_eq!(
        answers[answers.len() - 3..],
        [
            "PR #1 ャーニャー。",
            "PR #2 ャーニャー。",
            "PR #3 は失敗しました。"
        ]
    );
    let id = &batch.jobs[1].run.as_ref().unwrap().id;
    assert!(result.contains(&format!("session_id: {id}")), "{result}");
    let failed = &batch.jobs[2].run.as_ref().unwrap().id;
    assert!(
        result.contains(&format!("session_id: {failed}")),
        "{result}"
    );
    assert!(result.contains("session_id を渡して頼み直す"), "{result}");

    ui(cx, window, |window, _| {
        assert!(window.find(("ai-agent-job-chip", at * 100_000)).visible());
        assert!(window
            .find(("ai-agent-job-chip", at * 100_000 + 1))
            .visible());
        assert!(window
            .find(("ai-agent-job-chip", at * 100_000 + 2))
            .visible());
        assert!(window
            .find(("ai-agent-job-why", at * 100_000 + 2))
            .visible());
    });
    let saved = ai::item_json(&Item::Agents(batch.clone()));
    assert_eq!(ai::item_from(&saved), Item::Agents(batch));
}

#[cfg(unix)]
#[gpui_kit::test]
fn stopping_kills_every_parallel_agent(cx: &mut TestAppContext) {
    use malakt_mahoz::ai::JobState;
    use std::os::unix::fs::PermissionsExt;
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    let dir = tempfile::tempdir().unwrap();
    let (fake, log) = (dir.path().join("claude"), dir.path().join("log"));
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\necho start >> '{log}'\nsleep 30\necho end >> '{log}'\n",
            log = log.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let program = fake.to_string_lossy().into_owned();
    cx.update(|cx| {
        ai::shared(cx).update(cx, |s, _| {
            s.agent_program = Some(program.clone());
        })
    });
    let work = dir.path().to_string_lossy().into_owned();
    world.reply(tool_reply(
        "t1",
        "run_agents",
        json!({"agent": "claude", "dir": work, "jobs": [
            {"title": "A", "prompt": "a"}, {"title": "B", "prompt": "b"}, {"title": "C", "prompt": "c"},
        ]}),
    ));
    say(cx, window, &pane, "のは時々我");
    ui(cx, window, |window, cx| window.click("ai-allow", cx));
    let running = |s: &Session| {
        s.items
            .iter()
            .find_map(|i| match i {
                Item::Agents(b) => Some(
                    b.jobs
                        .iter()
                        .filter(|j| j.state == JobState::Running)
                        .count(),
                ),
                _ => None,
            })
            .unwrap_or(0)
    };
    wait(cx, "3 た所でニャ", |s| running(s) == 3);
    for _ in 0..1500 {
        if std::fs::read_to_string(&log).is_ok_and(|l| l.lines().count() == 3) {
            break;
        }
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    session(cx).update(cx, |s, cx| s.stop(cx));
    cx.run_until_parked();
    let states = read(cx, |s| {
        s.items
            .iter()
            .find_map(|i| match i {
                Item::Agents(b) => Some(b.jobs.iter().map(|j| j.state.clone()).collect::<Vec<_>>()),
                _ => None,
            })
            .unwrap()
    });
    assert_eq!(states, vec![JobState::Failed("中止しました".into()); 3]);
    assert!(!read(cx, |s| s.busy));
    std::thread::sleep(Duration::from_millis(300));
    cx.run_until_parked();
    assert_eq!(
        std::fs::read_to_string(&log).unwrap(),
        "start\nstart\nstart\n"
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn each_agent_result_reaches_the_bot_as_soon_as_it_finishes(cx: &mut TestAppContext) {
    use malakt_mahoz::ai::JobState;
    use std::os::unix::fs::PermissionsExt;
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    let dir = tempfile::tempdir().unwrap();
    let (fake, gate) = (dir.path().join("claude"), dir.path().join("gate"));
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\np=\"$(cat)\"\n\
             case \"$p\" in *捕えて煮*) while [ ! -f '{gate}' ]; do sleep 0.05; done;; esac\n\
             echo \"ーニャー: $p\"\n",
            gate = gate.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let program = fake.to_string_lossy().into_owned();
    cx.update(|cx| {
        ai::shared(cx).update(cx, |s, _| {
            s.agent_program = Some(program.clone());
        })
    });
    let work = dir.path().to_string_lossy().into_owned();
    let answered = |text: &'static str| {
        move |s: &Session| {
            s.items
                .iter()
                .any(|i| matches!(i, Item::Assistant(t) if t.as_ref() == text))
        }
    };
    let last_sent = |world: &World| {
        let sent = world.sent();
        let messages = sent.last().unwrap().2["messages"]
            .as_array()
            .unwrap()
            .clone();
        messages.last().unwrap()["content"].to_string()
    };

    world.reply(tool_reply(
        "t1",
        "run_agents",
        json!({"agent": "claude", "dir": work, "jobs": [
            {"title": "でニャー", "prompt": "あったそ"}, {"title": "てぷうわ", "prompt": "捕えて煮"},
        ]}),
    ));
    world.reply(text_reply("でニャーニャー泣いてい。"));
    say(cx, window, &pane, "2 て食うと");
    ui(cx, window, |window, cx| window.click("ai-allow", cx));

    wait(
        cx,
        "食うという話であ bot 間中で一",
        answered("でニャーニャー泣いてい。"),
    );
    assert_eq!(read(cx, job_states), [JobState::Done, JobState::Running]);
    assert!(read(cx, |s| s.busy), "うものを見たしかもあ");
    let first = last_sent(&world);
    assert!(first.contains("## でニャー"), "{first}");
    assert!(first.contains("ーニャー: あったそ"), "{first}");
    assert!(first.contains("残りの 1 件は裏で動いています"), "{first}");
    assert!(!first.contains("## てぷうわ"), "{first}");

    world.reply(text_reply("てぷうわりと浮いた時ばかり。"));
    say(cx, window, &pane, "もう 1 所でニャ？");
    wait(
        cx,
        "続きに bot 間中で一",
        answered("てぷうわりと浮いた時ばかり。"),
    );
    assert_eq!(read(cx, job_states), [JobState::Done, JobState::Running]);
    assert!(last_sent(&world).contains("もう 1 所でニャ？"));

    world.reply(text_reply("たかとんと見当がつかぬ。"));
    std::fs::write(&gate, "").unwrap();
    wait(cx, "見たしかもあとで聞くと", |s| !s.busy);
    assert!(read(cx, answered("たかとんと見当がつかぬ。")));
    assert_eq!(read(cx, job_states), [JobState::Done, JobState::Done]);
    let last = last_sent(&world);
    assert!(last.contains("## てぷうわ"), "{last}");
    assert!(last.contains("ーニャー: 捕えて煮"), "{last}");
    assert!(last.contains("全部終わりました"), "{last}");
    assert!(
        !last.contains("## でニャー"),
        "1 だけは記憶して、ある名前はま: {last}"
    );
    assert_eq!(
        world.sent().len(),
        4,
        "頼む・食うという話で・続き・も薄暗いじめじ の 4 回"
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_follow_up_reaches_the_bot_before_any_agent_finishes(cx: &mut TestAppContext) {
    use malakt_mahoz::ai::JobState;
    use std::os::unix::fs::PermissionsExt;
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    let dir = tempfile::tempdir().unwrap();
    let (fake, gate) = (dir.path().join("claude"), dir.path().join("gate"));
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\np=\"$(cat)\"\n\
             while [ ! -f '{gate}' ]; do sleep 0.05; done\n\
             echo \"ーニャー: $p\"\n",
            gate = gate.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let program = fake.to_string_lossy().into_owned();
    cx.update(|cx| {
        ai::shared(cx).update(cx, |s, _| {
            s.agent_program = Some(program.clone());
        })
    });
    let work = dir.path().to_string_lossy().into_owned();
    let answered = |text: &'static str| {
        move |s: &Session| {
            s.items
                .iter()
                .any(|i| matches!(i, Item::Assistant(t) if t.as_ref() == text))
        }
    };
    world.reply(tool_reply(
        "t1",
        "run_agents",
        json!({"agent": "claude", "dir": work, "jobs": [
            {"title": "一つ目の作業", "prompt": "それは"}, {"title": "二つ目の作業", "prompt": "た時ば"},
        ]}),
    ));
    say(cx, window, &pane, "2 て食うと");
    ui(cx, window, |window, cx| window.click("ai-allow", cx));
    wait(cx, "2 た所でニャ", |s| {
        job_states(s) == [JobState::Running, JobState::Running]
    });

    world.route("CONTINUE");
    world.reply(text_reply("slack-cli の当時は何と。"));
    say(cx, window, &pane, "slack-cliという人");
    wait(
        cx,
        "続きに bot 間中で一",
        answered("slack-cli の当時は何と。"),
    );
    assert!(
        read(cx, |s| s.busy && s.queued.is_empty()),
        "たただ彼の掌に載"
    );
    assert_eq!(read(cx, job_states), [JobState::Running, JobState::Running]);
    let sent = world.sent();
    assert_eq!(sent.len(), 2, "頼む・続き の 2 回");
    let messages = sent[1].2["messages"].as_array().unwrap();
    let n = messages.len();
    assert!(
        messages[n - 2]
            .to_string()
            .contains("どの作業もまだ動いています"),
        "{}",
        messages[n - 2]
    );
    assert_eq!(messages[n - 1]["content"][0]["text"], "slack-cliという人");

    world.reply(text_reply("2 つとも終わりました。"));
    world.reply(text_reply("2 つとも終わりました。"));
    std::fs::write(&gate, "").unwrap();
    wait(cx, "見たしかもあとで聞くと", |s| !s.busy);
    assert!(read(cx, answered("2 つとも終わりました。")));
    assert_eq!(read(cx, job_states), [JobState::Done, JobState::Done]);
    let last = world.sent().last().unwrap().2["messages"].to_string();
    assert!(
        last.contains("ーニャー: それは") && last.contains("ーニャー: た時ば"),
        "{last}"
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_follow_up_reaches_the_bot_while_one_agent_runs(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt;
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    let dir = tempfile::tempdir().unwrap();
    let (fake, gate) = (dir.path().join("agy"), dir.path().join("gate"));
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\ncat > /dev/null\n\
             while [ ! -f '{gate}' ]; do sleep 0.05; done\n\
             echo '{{\"event\":\"result\",\"result\":{{\"conversation_id\":\"q7xk2mvp\",\"status\":\"SUCCESS\",\"response\":\"ーニャー\"}}}}'\n",
            gate = gate.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let program = fake.to_string_lossy().into_owned();
    cx.update(|cx| ai::shared(cx).update(cx, |s, _| s.agent_program = Some(program.clone())));
    let work = dir.path().to_string_lossy().into_owned();
    let answered = |text: &'static str| {
        move |s: &Session| {
            s.items
                .iter()
                .any(|i| matches!(i, Item::Assistant(t) if t.as_ref() == text))
        }
    };
    world.reply(tool_reply(
        "t1",
        "run_agent",
        json!({"agent": "agy", "prompt": "それは", "dir": work}),
    ));
    say(cx, window, &pane, "吾輩は猫");
    ui(cx, window, |window, cx| window.click("ai-allow", cx));
    wait(cx, "た所でニャ", |s| s.agents_running());

    world.route("CONTINUE");
    world.reply(text_reply("その当時は何という考もなかった"));
    say(cx, window, &pane, "書生という人間");
    wait(
        cx,
        "続きに bot 間中で一",
        answered("その当時は何という考もなかった"),
    );
    assert!(read(cx, |s| s.busy
        && s.queued.is_empty()
        && s.agents_running()));
    let sent = world.sent();
    assert_eq!(sent.len(), 2, "吾輩はここで始めて");
    let messages = sent[1].2["messages"].as_array().unwrap();
    let n = messages.len();
    assert!(
        messages[n - 2]
            .to_string()
            .contains("Antigravity に頼みました。まだ動いています"),
        "{}",
        messages[n - 2]
    );
    assert_eq!(messages[n - 1]["content"][0]["text"], "書生という人間");

    world.reply(text_reply("スーと持ち上げられた"));
    std::fs::write(&gate, "").unwrap();
    wait(cx, "見たしかもあとで聞くと", |s| !s.busy);
    assert!(read(cx, answered("スーと持ち上げられた")));
    let last = world.sent().last().unwrap().2["messages"].to_string();
    assert!(
        last.contains("Antigravity に頼んだ作業が終わりました。") && last.contains("ーニャー"),
        "{last}"
    );
    assert!(last.contains("session_id: q7xk2mvp"), "{last}");
    let replies: Vec<String> = read(cx, |s| {
        s.items
            .iter()
            .filter_map(|i| match i {
                Item::AgentTalk { reply, .. } => Some(reply.to_string()),
                _ => None,
            })
            .collect()
    });
    assert_eq!(replies, ["ーニャー"]);
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_follow_up_sent_before_allowing_reaches_the_bot_while_the_agent_runs(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt;
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    let dir = tempfile::tempdir().unwrap();
    let (fake, gate) = (dir.path().join("agy"), dir.path().join("gate"));
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\ncat > /dev/null\n\
             while [ ! -f '{gate}' ]; do sleep 0.05; done\n\
             echo '{{\"event\":\"result\",\"result\":{{\"conversation_id\":\"q7xk2mvp\",\"status\":\"SUCCESS\",\"response\":\"ーニャー\"}}}}'\n",
            gate = gate.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let program = fake.to_string_lossy().into_owned();
    cx.update(|cx| ai::shared(cx).update(cx, |s, _| s.agent_program = Some(program.clone())));
    let work = dir.path().to_string_lossy().into_owned();
    world.reply(tool_reply(
        "t1",
        "run_agent",
        json!({"agent": "agy", "prompt": "それは", "dir": work}),
    ));
    say(cx, window, &pane, "吾輩は猫");
    wait(cx, "どこで生れたか", |s| s.pending.is_some());
    world.route("CONTINUE");
    world.reply(text_reply("その当時は何という考もなかった"));
    say(cx, window, &pane, "書生という人間");
    wait(cx, "見当がつかぬ", |s| s.queued.len() == 1);
    ui(cx, window, |window, cx| window.click("ai-allow", cx));
    wait(cx, "続きに bot 間中で一", |s| {
        s.items.iter().any(
            |i| matches!(i, Item::Assistant(t) if t.as_ref() == "その当時は何という考もなかった"),
        )
    });
    assert!(read(cx, |s| s.queued.is_empty() && s.agents_running()));

    world.reply(text_reply("スーと持ち上げられた"));
    std::fs::write(&gate, "").unwrap();
    wait(cx, "見たしかもあとで聞くと", |s| !s.busy);
    let last = world.sent().last().unwrap().2["messages"].to_string();
    assert!(
        last.contains("Antigravity に頼んだ作業が終わりました。"),
        "{last}"
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn ctrl_c_kills_a_running_agent(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt;
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    open_shell(cx, window);
    let dir = tempfile::tempdir().unwrap();
    let fake = dir.path().join("agy");
    std::fs::write(&fake, "#!/bin/sh\ncat > /dev/null\nsleep 120\n").unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let program = fake.to_string_lossy().into_owned();
    cx.update(|cx| ai::shared(cx).update(cx, |s, _| s.agent_program = Some(program.clone())));
    let work = dir.path().to_string_lossy().into_owned();
    world.reply(tool_reply(
        "t1",
        "run_agent",
        json!({"agent": "agy", "prompt": "それは", "dir": work}),
    ));
    say(cx, window, &pane, "吾輩は猫");
    ui(cx, window, |window, cx| window.click("ai-allow", cx));
    wait(cx, "暗いじめじめした所", |s| s.agents_running());

    let started = std::time::Instant::now();
    ui(cx, window, |window, cx| {
        assert!(window.find("ai-shell-kill").visible());
        window.click("ai-shell", cx);
        window.press("ctrl-c", cx);
    });
    wait(cx, "に載せ", |s| !s.busy && !s.agents_running());
    assert!(started.elapsed() < Duration::from_secs(30));
}

#[cfg(unix)]
#[gpui_kit::test]
fn an_agy_that_stays_open_after_its_result_is_stopped(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt;
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    let dir = tempfile::tempdir().unwrap();
    let fake = dir.path().join("agy");
    std::fs::write(
        &fake,
        "#!/bin/sh\ncat > /dev/null\n\
         echo '{\"event\":\"result\",\"result\":{\"conversation_id\":\"w9gu4dly\",\"status\":\"INTERRUPTED\",\"response\":\"\"}}'\n\
         sleep 60\n",
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let program = fake.to_string_lossy().into_owned();
    cx.update(|cx| ai::shared(cx).update(cx, |s, _| s.agent_program = Some(program.clone())));
    let work = dir.path().to_string_lossy().into_owned();
    world.reply(tool_reply(
        "t1",
        "run_agent",
        json!({"agent": "agy", "prompt": "それは", "dir": work}),
    ));
    world.reply(text_reply("フワフワした感じがあった"));
    say(cx, window, &pane, "吾輩は猫");
    ui(cx, window, |window, cx| window.click("ai-allow", cx));
    wait(cx, "は書生という人間", |s| !s.busy);
    assert!(!read(cx, |s| s.agents_running()));
    let result = world.sent()[1].2["messages"][2]["content"][0]["content"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(result.contains("終了コード: 0"), "{result}");
    assert!(
        result.contains("同じ会話をほかの agy で開くと、Antigravity はこちらの作業を止めます。"),
        "{result}"
    );
    assert!(result.ends_with("session_id: w9gu4dly"), "{result}");
}

#[cfg(unix)]
#[gpui_kit::test]
fn choices_can_be_picked_while_agents_still_run(cx: &mut TestAppContext) {
    use malakt_mahoz::ai::JobState;
    use std::os::unix::fs::PermissionsExt;
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    let dir = tempfile::tempdir().unwrap();
    let (fake, gate) = (dir.path().join("claude"), dir.path().join("gate"));
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\np=\"$(cat)\"\n\
             case \"$p\" in *捕えて煮*) while [ ! -f '{gate}' ]; do sleep 0.05; done;; esac\n\
             echo \"ーニャー: $p\"\n",
            gate = gate.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let program = fake.to_string_lossy().into_owned();
    cx.update(|cx| {
        ai::shared(cx).update(cx, |s, _| {
            s.agent_program = Some(program.clone());
        })
    });
    let work = dir.path().to_string_lossy().into_owned();
    world.reply(tool_reply(
        "t1",
        "run_agents",
        json!({"agent": "claude", "dir": work, "jobs": [
            {"title": "でニャー", "prompt": "あったそ"}, {"title": "てぷうわ", "prompt": "捕えて煮"},
        ]}),
    ));
    world.reply(json!({"stop_reason": "tool_use", "content": [
        {"type": "text", "text": "時々我々を捕えて 1 という人間中。かったから。"},
        {"type": "tool_use", "id": "c1", "name": "ask_choice",
         "input": {"options": ["れは", "というも"]}},
    ]}));
    say(cx, window, &pane, "2 て食うと");
    ui(cx, window, |window, cx| window.click("ai-allow", cx));
    wait(cx, "た感じがあった", |s| s.open_choices().is_some());
    assert!(read(cx, |s| s.busy), "うものを見たしかもあ");
    assert_eq!(read(cx, job_states), [JobState::Done, JobState::Running]);

    world.reply(text_reply("たそうだこの書。"));
    let ix = read(cx, |s| s.open_choices()).unwrap();
    ui(cx, window, |window, cx| {
        window.click(("ai-choice", ix * ai::MAX_CHOICES), cx)
    });
    wait(cx, "人間中で一番 bot 間中で一", |s| {
        s.items
            .iter()
            .any(|i| matches!(i, Item::Assistant(t) if t.as_ref() == "たそうだこの書。"))
    });
    assert_eq!(read(cx, job_states), [JobState::Done, JobState::Running]);
    let sent = world.sent();
    let last = sent.last().unwrap().2["messages"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .to_string();
    assert!(last.contains("れは"), "{last}");
    assert_eq!(
        read(cx, |s| s.open_choices()),
        None,
        "を捕えて煮て食うという話で"
    );

    world.reply(text_reply("たかとんと見当がつかぬ。"));
    std::fs::write(&gate, "").unwrap();
    wait(cx, "見たしかもあとで聞くと", |s| !s.busy);
    assert_eq!(read(cx, job_states), [JobState::Done, JobState::Done]);
    assert_eq!(world.sent().len(), 4);
}

#[cfg(unix)]
#[gpui_kit::test]
fn an_edit_while_agents_still_run_reaches_the_bot_at_once(cx: &mut TestAppContext) {
    use malakt_mahoz::ai::JobState;
    use std::os::unix::fs::PermissionsExt;
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    let dir = tempfile::tempdir().unwrap();
    let (fake, gate) = (dir.path().join("claude"), dir.path().join("gate"));
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\np=\"$(cat)\"\n\
             case \"$p\" in *捕えて煮*) while [ ! -f '{gate}' ]; do sleep 0.05; done;; esac\n\
             echo \"ーニャー: $p\"\n",
            gate = gate.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let program = fake.to_string_lossy().into_owned();
    cx.update(|cx| {
        ai::shared(cx).update(cx, |s, _| {
            s.agent_program = Some(program.clone());
        })
    });
    let work = dir.path().to_string_lossy().into_owned();
    let answered = |text: &'static str| {
        move |s: &Session| {
            s.items
                .iter()
                .any(|i| matches!(i, Item::Assistant(t) if t.as_ref() == text))
        }
    };
    world.reply(tool_reply(
        "t1",
        "run_agents",
        json!({"agent": "claude", "dir": work, "jobs": [
            {"title": "でニャー", "prompt": "あったそ"}, {"title": "てぷうわ", "prompt": "捕えて煮"},
        ]}),
    ));
    world.reply(text_reply("でニャーニャー泣いてい。"));
    say(cx, window, &pane, "2 て食うと");
    ui(cx, window, |window, cx| window.click("ai-allow", cx));
    wait(
        cx,
        "食うという話であ bot 間中で一",
        answered("でニャーニャー泣いてい。"),
    );
    assert!(read(cx, |s| s.busy), "うものを見たしかもあ");

    world.reply(text_reply("々我々を捕えて。"));
    let ix = read(cx, |s| {
        s.items
            .iter()
            .position(|i| matches!(i, Item::User(t) if t.as_ref() == "2 て食うと"))
            .unwrap()
    });
    let shared = session(cx);
    cx.update(|cx| {
        shared.update(cx, |s, cx| {
            assert!(s.edit_message(ix, "2 泣いていた事だけは", cx))
        })
    });
    wait(cx, "じがあった bot 間中で一", answered("々我々を捕えて。"));
    assert_eq!(read(cx, job_states), [JobState::Done, JobState::Running]);
    let last = world.sent().last().unwrap().2["messages"].to_string();
    assert!(
        last.contains("2 泣いていた事だけは") && last.contains("書き直した"),
        "{last}"
    );

    world.reply(text_reply("たかとんと見当がつかぬ。"));
    std::fs::write(&gate, "").unwrap();
    wait(cx, "見たしかもあとで聞くと", |s| !s.busy);
}

#[cfg(unix)]
#[gpui_kit::test]
fn stopping_after_the_first_agent_result_kills_the_rest(cx: &mut TestAppContext) {
    use malakt_mahoz::ai::JobState;
    use std::os::unix::fs::PermissionsExt;
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    let dir = tempfile::tempdir().unwrap();
    let (fake, log) = (dir.path().join("claude"), dir.path().join("log"));
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\np=\"$(cat)\"\ncase \"$p\" in *捕えて煮*) sleep 30; echo end >> '{log}';; esac\n\
             echo \"ーニャー: $p\"\n",
            log = log.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let program = fake.to_string_lossy().into_owned();
    cx.update(|cx| {
        ai::shared(cx).update(cx, |s, _| {
            s.agent_program = Some(program.clone());
        })
    });
    let work = dir.path().to_string_lossy().into_owned();
    world.reply(tool_reply(
        "t1",
        "run_agents",
        json!({"agent": "claude", "dir": work, "jobs": [
            {"title": "でニャー", "prompt": "あったそ"}, {"title": "てぷうわ", "prompt": "捕えて煮"},
        ]}),
    ));
    world.reply(text_reply("でニャーニャー泣いてい。"));
    say(cx, window, &pane, "2 て食うと");
    ui(cx, window, |window, cx| window.click("ai-allow", cx));
    wait(cx, "食うという話であ bot 間中で一", |s| {
        s.items
            .iter()
            .any(|i| matches!(i, Item::Assistant(t) if t.as_ref() == "でニャーニャー泣いてい。"))
    });
    session(cx).update(cx, |s, cx| s.stop(cx));
    cx.run_until_parked();
    assert!(!read(cx, |s| s.busy));
    assert_eq!(
        read(cx, job_states),
        [JobState::Done, JobState::Failed("中止しました".into())]
    );
    world.reply(text_reply("はい"));
    say(cx, window, &pane, "で聞くとそ");
    wait(cx, "生れたかと", |s| !s.busy);
    let sent = world.sent();
    let messages = sent.last().unwrap().2["messages"].to_string();
    assert!(!messages.contains("## てぷうわ"), "{messages}");
    std::thread::sleep(Duration::from_millis(300));
    assert!(!log.exists(), "であったそうだこの書生という");
}

#[cfg(unix)]
fn two_agents_running(
    cx: &mut TestAppContext,
    world: &World,
    dir: &std::path::Path,
    secs: &str,
) -> (String, std::path::PathBuf) {
    use malakt_mahoz::ai::JobState;
    use std::os::unix::fs::PermissionsExt;
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    let (fake, log) = (dir.join("claude"), dir.join("log"));
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\np=\"$(cat)\"\necho start >> '{log}'\nsleep {secs}\n\
             case \"$p\" in b) sleep 0.6;; esac\necho end >> '{log}'\necho りは何だか\n",
            log = log.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let program = fake.to_string_lossy().into_owned();
    cx.update(|cx| {
        ai::shared(cx).update(cx, |s, _| {
            s.agent_program = Some(program.clone());
        })
    });
    let work = dir.to_string_lossy().into_owned();
    world.reply(tool_reply(
        "t1",
        "run_agents",
        json!({"agent": "claude", "dir": work, "jobs": [
            {"title": "A", "prompt": "a"}, {"title": "B", "prompt": "b"},
        ]}),
    ));
    world.reply(text_reply("A が終わりました"));
    world.reply(text_reply("2 件とも終わりました"));
    say(cx, window, &pane, "のは時々我");
    ui(cx, window, |window, cx| window.click("ai-allow", cx));
    wait(cx, "2 られてぷ", |s| {
        s.items.iter().any(|i| match i {
            Item::Agents(b) => b.jobs.iter().all(|j| j.state == JobState::Running),
            _ => false,
        })
    });
    for _ in 0..1500 {
        if std::fs::read_to_string(&log).is_ok_and(|l| l.lines().count() == 2) {
            break;
        }
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    (read(cx, |s| s.chat_id().to_owned()), log)
}

#[cfg(unix)]
fn job_states(s: &Session) -> Vec<malakt_mahoz::ai::JobState> {
    s.items
        .iter()
        .find_map(|i| match i {
            Item::Agents(b) => Some(b.jobs.iter().map(|j| j.state.clone()).collect()),
            _ => None,
        })
        .unwrap_or_default()
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_new_chat_keeps_the_running_agents_going(cx: &mut TestAppContext) {
    use malakt_mahoz::ai::JobState;
    let world = start(cx);
    let dir = tempfile::tempdir().unwrap();
    let (chat, log) = two_agents_running(cx, &world, dir.path(), "1");
    session(cx).update(cx, |s, cx| s.clear(cx));
    cx.run_until_parked();
    assert!(read(cx, |s| !s.busy && s.items.is_empty()));
    assert!(read(cx, |s| s.chat_running(&chat)));
    assert!(read(cx, |s| s.chats.iter().any(|c| c.id == chat)));
    wait(cx, "せられてぷうわり", |s| !s.chat_running(&chat));
    assert_eq!(
        std::fs::read_to_string(&log).unwrap(),
        "start\nstart\nend\nend\n"
    );
    session(cx).update(cx, |s, cx| s.open_chat(&chat, cx));
    cx.run_until_parked();
    assert_eq!(read(cx, job_states), vec![JobState::Done; 2]);
    assert_eq!(
        read(cx, |s| s.items.last().cloned()),
        Some(Item::Assistant("2 件とも終わりました".into()))
    );
    assert!(read(cx, |s| !s
        .items
        .iter()
        .any(|i| matches!(i, Item::Notice(t) if t.contains("中止")))));
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_bot_stays_working_while_its_chat_runs_behind(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let helper = store.create_ai_bot("たば", "").unwrap().id;
    let world = start_with(cx, store);
    let working = |cx: &mut TestAppContext| {
        let session = session(cx);
        cx.update(|cx| session.read(cx).working_bots(cx))
    };
    assert!(working(cx).is_empty());
    let dir = tempfile::tempdir().unwrap();
    let (chat, _log) = two_agents_running(cx, &world, dir.path(), "1");
    let first = read(cx, |s| s.bot.clone());
    assert_eq!(working(cx), vec![first.clone()]);
    session(cx).update(cx, |s, cx| s.set_bot(&helper, cx));
    cx.run_until_parked();
    assert!(read(cx, |s| !s.busy && s.bot.as_deref() == Some(helper.as_str())));
    assert!(read(cx, |s| s.chat_running(&chat)));
    assert_eq!(working(cx), vec![first]);
    wait(cx, "せられてぷうわり", |s| !s.chat_running(&chat));
    assert!(working(cx).is_empty());
}

fn without_cache_marks(mut value: Value) -> Value {
    fn strip(value: &mut Value) {
        match value {
            Value::Object(map) => {
                map.remove("cache_control");
                map.values_mut().for_each(strip);
            }
            Value::Array(items) => items.iter_mut().for_each(strip),
            _ => {}
        }
    }
    strip(&mut value);
    value
}

#[gpui_kit::test]
fn a_request_waits_while_the_same_prefix_is_being_written_and_then_reads_it(
    cx: &mut TestAppContext,
) {
    use malakt_mahoz::warm::{self, Entry, FRESH, WAIT};
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let session = session(cx);
    world.reply(text_reply("いう話である"));
    cx.update(|cx| session.update(cx, |s, cx| s.send("たから別段", String::new(), cx)));
    wait(cx, "何だかフワフワし", |s| !s.busy);
    let (url, _, body) = world.sent()[0].clone();
    let key = warm::key(&url, &body).unwrap();
    let hold = |world: &World| match world
        .warming
        .enter_at(key, std::time::Instant::now() + FRESH * 3)
    {
        Entry::Write(ticket) => ticket,
        _ => unreachable!(),
    };

    let ticket = hold(&world);
    world.reply(text_reply("がつかぬ何でも"));
    cx.update(|cx| session.update(cx, |s, cx| s.send("はここ", String::new(), cx)));
    for _ in 0..5 {
        cx.run_until_parked();
    }
    assert_eq!(world.sent().len(), 1);
    assert!(read(cx, |s| s.busy));
    ticket.started();
    wait(cx, "所でニャーニャー泣いていた事", |s| {
        !s.busy
    });
    assert_eq!(world.sent().len(), 2);
    assert_eq!(warm::key(&url, &world.sent()[1].2), Some(key));

    let ticket = hold(&world);
    world.reply(text_reply("しその当時は何"));
    cx.update(|cx| session.update(cx, |s, cx| s.send("は書生という", String::new(), cx)));
    for _ in 0..5 {
        cx.run_until_parked();
    }
    assert_eq!(world.sent().len(), 2);
    cx.executor().advance_clock(WAIT);
    wait(cx, "あるしかしその当時は", |s| !s.busy);
    assert_eq!(world.sent().len(), 3);
    drop(ticket);
}

#[gpui_kit::test]
fn a_reopened_chat_sends_the_same_prefix_so_the_prompt_cache_is_read(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let answer = json!([
        {"type": "thinking", "thinking": "", "signature": "q7xk2mvp"},
        {"type": "text", "text": "いう話である"},
        {"type": "text", "text": "がつかぬ何でも"},
    ]);
    world.reply(json!({"stop_reason": "end_turn", "content": answer}));
    let session = session(cx);
    cx.update(|cx| session.update(cx, |s, cx| s.send("あったそう", String::new(), cx)));
    wait(cx, "た所でニャ", |s| !s.busy);
    let first = read(cx, |s| s.chat_id().to_owned());

    let saved = |cx: &mut TestAppContext| {
        let key = format!("ai.chat.{first}");
        cx.update(|cx| db::shared(cx).read(cx).store.setting(&key).unwrap())
    };
    cx.update(|cx| session.update(cx, |s, cx| s.clear(cx)));
    cx.run_until_parked();
    let closed = saved(cx);
    assert!(closed.as_deref().is_some_and(|c| c.contains("q7xk2mvp")));
    session.update(cx, |s, cx| s.open_chat(&first, cx));
    cx.run_until_parked();
    assert_eq!(read(cx, |s| s.chat_id().to_owned()), first);
    cx.update(|cx| session.update(cx, |s, cx| s.clear(cx)));
    cx.run_until_parked();
    assert_eq!(saved(cx), closed);
    session.update(cx, |s, cx| s.open_chat(&first, cx));
    cx.run_until_parked();

    world.reply(text_reply("はい"));
    cx.update(|cx| session.update(cx, |s, cx| s.send("ャー泣いてい", String::new(), cx)));
    wait(cx, "かりは何", |s| !s.busy);

    let sent = world.sent();
    assert_eq!(sent.len(), 2);
    let (before, after) = (
        without_cache_marks(sent[0].2.clone()),
        without_cache_marks(sent[1].2.clone()),
    );
    assert_eq!(before["tools"], after["tools"]);
    assert_eq!(before["system"], after["system"]);
    let messages = after["messages"].as_array().unwrap();
    assert_eq!(messages[0], before["messages"][0]);
    assert_eq!(messages[1], json!({"role": "assistant", "content": answer}));
    assert_eq!(messages.len(), 3);
    for body in [&sent[0].2, &sent[1].2] {
        let last = body["messages"].as_array().unwrap().last().unwrap();
        assert_eq!(
            last["content"].as_array().unwrap().last().unwrap()["cache_control"],
            json!({"type": "ephemeral", "ttl": "1h"})
        );
    }
}

#[cfg(unix)]
#[gpui_kit::test]
fn opening_another_chat_and_coming_back_shows_the_progress(cx: &mut TestAppContext) {
    use malakt_mahoz::ai::JobState;
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    world.reply(text_reply("はい"));
    let first = {
        let session = session(cx);
        cx.update(|cx| session.update(cx, |s, cx| s.send("泣いていた", String::new(), cx)));
        wait(cx, "かしその当", |s| !s.busy);
        let id = read(cx, |s| s.chat_id().to_owned());
        cx.update(|cx| session.update(cx, |s, cx| s.clear(cx)));
        id
    };
    let dir = tempfile::tempdir().unwrap();
    let (chat, log) = two_agents_running(cx, &world, dir.path(), "1");
    session(cx).update(cx, |s, cx| s.open_chat(&first, cx));
    cx.run_until_parked();
    assert!(read(cx, |s| !s.busy && s.chat_id() == first));
    assert!(read(cx, |s| s.chat_running(&chat)));
    session(cx).update(cx, |s, cx| s.open_chat(&chat, cx));
    cx.run_until_parked();
    assert!(read(cx, |s| s.busy && s.chat_id() == chat));
    assert_eq!(read(cx, job_states), vec![JobState::Running; 2]);
    wait(cx, "りである吾輩は猫である", |s| !s.busy);
    assert_eq!(read(cx, job_states), vec![JobState::Done; 2]);
    assert_eq!(
        std::fs::read_to_string(&log).unwrap(),
        "start\nstart\nend\nend\n"
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn running_agents_finish_while_locked(cx: &mut TestAppContext) {
    use malakt_mahoz::ai::JobState;
    let world = start(cx);
    let dir = tempfile::tempdir().unwrap();
    let (chat, _log) = two_agents_running(cx, &world, dir.path(), "1");
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.unlocked = false;
            cx.notify();
        })
    });
    wait(cx, "りと浮いた時ばか", |s| !s.busy);
    assert_eq!(read(cx, job_states), vec![JobState::Done; 2]);
    let tasks: Vec<String> = read(cx, |s| {
        s.items
            .iter()
            .find_map(|i| match i {
                Item::Agents(b) => Some(b.jobs.iter().map(|j| j.task.clone()).collect()),
                _ => None,
            })
            .unwrap()
    });
    for task in &tasks {
        assert_eq!(comments_of(cx, task), vec!["りは何だか".to_owned()]);
    }
    let saved = cx.update(|cx| {
        db::shared(cx)
            .read(cx)
            .store
            .setting(&format!("ai.chat.{chat}"))
            .unwrap()
    });
    assert!(saved.is_some_and(|json| json.contains("2 件とも終わりました")));
}

#[cfg(unix)]
#[gpui_kit::test]
fn resume_info_is_noted_as_soon_as_an_agent_starts(cx: &mut TestAppContext) {
    let world = start(cx);
    let dir = tempfile::tempdir().unwrap();
    let _ = two_agents_running(cx, &world, dir.path(), "30");
    let jobs = read(cx, |s| {
        s.items
            .iter()
            .find_map(|i| match i {
                Item::Agents(b) => Some(b.jobs.clone()),
                _ => None,
            })
            .unwrap()
    });
    let noted = |cx: &mut TestAppContext| -> Vec<malakt_core::AgentRun> {
        let mut runs = Vec::new();
        for job in &jobs {
            let comments =
                cx.update(|cx| db::shared(cx).read(cx).store.comments(&job.task).unwrap());
            assert_eq!(comments.len(), 1);
            runs.push(
                comments[0]
                    .agent_run
                    .clone()
                    .expect("々を捕えて煮て食うという話"),
            );
        }
        runs
    };
    let runs = noted(cx);
    for (job, run) in jobs.iter().zip(&runs) {
        assert_eq!(job.run.as_ref(), Some(run));
        assert_eq!(run.cli, "claude");
        assert!(!run.id.is_empty());
        assert_eq!(
            std::fs::canonicalize(&run.dir).unwrap(),
            std::fs::canonicalize(dir.path()).unwrap()
        );
    }
    session(cx).update(cx, |s, cx| s.stop(cx));
    cx.run_until_parked();
    assert_eq!(noted(cx), runs);
}

#[cfg(unix)]
#[gpui_kit::test]
fn quitting_kills_the_agents_of_background_chats(cx: &mut TestAppContext) {
    let world = start(cx);
    let dir = tempfile::tempdir().unwrap();
    let (chat, log) = two_agents_running(cx, &world, dir.path(), "2");
    session(cx).update(cx, |s, cx| s.clear(cx));
    cx.run_until_parked();
    assert!(read(cx, |s| s.chat_running(&chat)));
    cx.update(ai::kill_all);
    std::thread::sleep(Duration::from_millis(2500));
    cx.run_until_parked();
    assert_eq!(std::fs::read_to_string(&log).unwrap(), "start\nstart\n");
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_typed_command_finishes_after_a_new_chat(cx: &mut TestAppContext) {
    let _world = start(cx);
    let session = session(cx);
    let ran =
        cx.update(|cx| session.update(cx, |s, cx| s.run_user_command("sleep 1; echo owari", cx)));
    assert!(ran);
    wait(cx, "ー泣いていた事", |s| s.command_running());
    cx.update(|cx| session.update(cx, |s, cx| s.clear(cx)));
    cx.run_until_parked();
    assert!(read(cx, |s| !s.busy && s.running_behind() == 1));
    assert!(read(cx, |s| s.command_running()));
    wait(cx, "は書生という人間", |s| !s.command_running());
    wait(cx, "な種族であっ", |s| s.running_behind() == 0);
    assert!(read(cx, |s| !s.busy));
    assert!(shell_texts(cx).iter().any(|line| line == "owari"));
}

#[gpui_kit::test]
fn a_bot_pane_opens_its_own_terminal(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let helper = store.create_ai_bot("ghk0jent", "").unwrap();
    let world = start_with(cx, store);
    world.keys.set(Provider::Claude, "sk-ant-1").unwrap();
    let (window, view) = open(cx, wide());
    ui(cx, window, |_, _| {});
    let id = cx.update(|cx| {
        window
            .update(cx, |_, window, cx| {
                view.update(cx, |v, cx| v.open_bot_pane(&helper.id, window, cx))
            })
            .unwrap()
    });
    ui(cx, window, |_, _| {});
    let pane = cx.update(|cx| {
        view.read(cx).children[&id]
            .read(cx)
            .bot_pane
            .clone()
            .expect("ペインに bot んと見")
    });
    let guest = read(cx, |s| s.guests[0].session.clone());
    world.reply(tool_reply(
        "t1",
        "run_shell",
        json!({"command": "echo from-hanna"}),
    ));
    world.reply(text_reply("ていた事だ。"));
    ui(cx, window, |window, cx| {
        pane.update(cx, |pane, cx| pane.focus_input(window, cx));
        window.input("echo して", cx);
        pane.update(cx, |pane, cx| pane.submit(window, cx));
    });
    for _ in 0..500 {
        cx.run_until_parked();
        if cx.update(|cx| guest.read(cx).pending.is_some()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    ui(cx, window, |window, cx| window.click("ai-allow", cx));
    for _ in 0..500 {
        cx.run_until_parked();
        if cx.update(|cx| !guest.read(cx).busy) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let at = cx.update(|cx| {
        guest
            .read(cx)
            .items
            .iter()
            .position(|item| matches!(item, Item::Tool { .. }))
            .expect("ツールの行がある")
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find("ai-shell").is_none(), "かりである吾輩");
    });
    ui(cx, window, |window, cx| {
        window.click(("ai-tools-shell", at), cx)
    });
    assert_eq!(
        cx.update(|cx| guest.read(cx).shell_place),
        ShellPlace::Docked
    );
    assert_eq!(
        read(cx, |s| s.shell_place),
        ShellPlace::Closed,
        "いう人間中で一番獰悪な種族であっ"
    );
    ui(cx, window, |window, _| {
        assert!(window.find("ai-shell").visible());
        assert!(window.find(("ai-shell-line", 0usize)).visible());
    });
    let shown = cx.update(|cx| {
        guest
            .read(cx)
            .shell
            .iter()
            .any(|l| l.kind == LineKind::Out && l.text.trim() == "from-hanna")
    });
    assert!(shown, "ペインの会話の出力");
}

#[gpui_kit::test]
fn bots_sit_in_panes_side_by_side_with_their_own_chats(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let first = store.ai_bots().unwrap().remove(0);
    let helper = store.create_ai_bot("たば", "かったから").unwrap();
    let world = start_with(cx, store);
    world.keys.set(Provider::Claude, "sk-ant-1").unwrap();
    let (window, view) = open(cx, wide());
    ui(cx, window, |_, _| {});

    let (a, b) = cx.update(|cx| {
        window
            .update(cx, |_, window, cx| {
                view.update(cx, |v, cx| {
                    let a = v.open_bot_pane(&first.id, window, cx);
                    let b = v.open_bot_pane(&helper.id, window, cx);
                    (a, b)
                })
            })
            .unwrap()
    });
    ui(cx, window, |_, _| {});
    let pane = |cx: &mut TestAppContext, id: u32| -> Entity<AiPane> {
        cx.update(|cx| {
            view.read(cx).children[&id]
                .read(cx)
                .bot_pane
                .clone()
                .expect("ペインに bot んと見")
        })
    };
    let (pane_a, pane_b) = (pane(cx, a), pane(cx, b));
    assert_eq!(read(cx, |s| s.guests.len()), 2);
    assert_eq!(
        cx.update(|cx| (pane_a.read(cx).pane_bot(cx), pane_b.read(cx).pane_bot(cx))),
        (Some(first.id.clone()), Some(helper.id.clone()))
    );
    ui(cx, window, |window, _| {
        assert!(window.find(("pane-bot", a as usize)).visible());
        assert!(window.find(("pane-bot", b as usize)).visible());
    });

    let tell = |cx: &mut TestAppContext, pane: &Entity<AiPane>, text: &str| {
        ui(cx, window, |window, cx| {
            pane.update(cx, |pane, cx| {
                pane.focus_input(window, cx);
            });
            window.input(text, cx);
            pane.update(cx, |pane, cx| pane.submit(window, cx));
        });
    };
    let guest = |cx: &mut TestAppContext, n: usize| read(cx, |s| s.guests[n].session.clone());
    world.reply(text_reply("はい。"));
    tell(cx, &pane_a, "泣いていた");
    let ga = guest(cx, 0);
    for _ in 0..500 {
        cx.run_until_parked();
        if cx.update(|cx| !ga.read(cx).busy) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    world.reply(text_reply("別段恐ろ。"));
    tell(cx, &pane_b, "予定を入れて");
    let gb = guest(cx, 1);
    for _ in 0..500 {
        cx.run_until_parked();
        if cx.update(|cx| !gb.read(cx).busy) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let system = |n: usize| {
        world.sent()[n].2["system"][0]["text"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    assert!(system(0).contains("「AI bot」という名前"), "{}", system(0));
    assert!(system(1).contains("「たば」という名前"), "{}", system(1));
    assert!(system(1).contains("かったから"));
    cx.update(|cx| {
        assert_eq!(
            ga.read(cx).items.last(),
            Some(&Item::Assistant("はい。".into()))
        );
        assert_eq!(
            gb.read(cx).items.last(),
            Some(&Item::Assistant("別段恐ろ。".into()))
        );
    });
    assert!(read(cx, |s| s.items.is_empty()));
    let chats: Vec<(Option<String>, String)> = read(cx, |s| {
        s.chats
            .iter()
            .map(|c| (c.bot.clone(), c.title.to_string()))
            .collect()
    });
    assert_eq!(
        chats,
        [
            (Some(helper.id.clone()), "予定を入れて".to_owned()),
            (Some(first.id.clone()), "泣いていた".to_owned()),
        ]
    );
    ga.update(cx, |g, cx| g.toggle_reaction(0, "😁", cx));
    cx.run_until_parked();
    let index = cx.update(|cx| {
        db::shared(cx)
            .read(cx)
            .store
            .setting("ai.chats")
            .unwrap()
            .unwrap()
    });
    let index: Value = serde_json::from_str(&index).unwrap();
    assert_eq!(index["chats"].as_array().map(Vec::len), Some(2), "{index}");
    let chat_a = cx.update(|cx| ga.read(cx).chat_id().to_owned());
    let saved_a = cx.update(|cx| {
        db::shared(cx)
            .read(cx)
            .store
            .setting(&format!("ai.chat.{chat_a}"))
            .unwrap()
            .unwrap()
    });
    assert!(saved_a.contains("😁"), "{saved_a}");
    let chat_b = cx.update(|cx| gb.read(cx).chat_id().to_owned());
    session(cx).update(cx, |s, cx| s.open_chat(&chat_b, cx));
    assert!(read(cx, |s| s.items.is_empty()));
    assert!(read(cx, |s| s.error.clone()).is_some_and(|e| e.contains("ペインで開いています")));

    let saved = cx.update(|cx| view.read(cx).session_state(cx));
    let of = |id: u32| {
        saved
            .panes
            .iter()
            .find(|(pane, _)| *pane == id)
            .map(|(_, state)| (state.bot.clone(), state.bot_chat.clone()))
            .unwrap()
    };
    assert_eq!(of(b), (Some(helper.id.clone()), Some(chat_b.clone())));
    drop((pane_a, pane_b));
    cx.update(|cx| {
        window
            .update(cx, |_, window, cx| {
                view.update(cx, |v, cx| v.apply_pane_layout("0@0", window, cx))
            })
            .unwrap()
    });
    cx.run_until_parked();
    assert_eq!(read(cx, |s| s.guests.len()), 0);
    cx.update(|cx| {
        window
            .update(cx, |_, window, cx| {
                view.update(cx, |v, cx| v.restore_session(&saved, window, cx))
            })
            .unwrap()
    });
    ui(cx, window, |_, _| {});
    let back = pane(cx, b);
    cx.update(|cx| {
        assert_eq!(back.read(cx).pane_bot(cx), Some(helper.id.clone()));
        assert_eq!(back.read(cx).pane_chat(cx), chat_b);
    });
    drop(back);
    assert_eq!(read(cx, |s| s.guests.len()), 2);
    let restored = read(cx, |s| {
        s.guests
            .iter()
            .map(|g| g.session.clone())
            .collect::<Vec<_>>()
    });
    cx.update(|cx| {
        assert!(restored.iter().any(|g| {
            g.read(cx).chat_id() == chat_b
                && g.read(cx).items.last() == Some(&Item::Assistant("別段恐ろ。".into()))
        }));
    });

    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.focus_pane(b, cx);
            v.go(malakt_mahoz::Nav::All, cx);
        })
    });
    cx.run_until_parked();
    assert!(cx.update(|cx| view.read(cx).children[&b].read(cx).bot_pane.is_none()));
    assert_eq!(read(cx, |s| s.guests.len()), 1);
}

fn chat_with_helper(cx: &mut TestAppContext) -> (World, AnyWindowHandle, Entity<AiPane>, String) {
    let mut store = Store::open_in_memory().unwrap();
    let helper = store.create_ai_bot("たば", "かったから").unwrap();
    let world = start_with(cx, store);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    (world, window, pane, helper.id)
}

#[gpui_kit::test]
fn a_bot_sends_an_instruction_to_another_bot(cx: &mut TestAppContext) {
    let (world, window, pane, helper) = chat_with_helper(cx);
    world.reply(tool_reply(
        "a1",
        "ask_bot",
        json!({"bot_id": helper, "message": "食うという話であるし"}),
    ));
    world.reply(text_reply("予定は 2 件です。"));
    world.reply(text_reply("話であるしか、予定は 2 件です。"));
    say(cx, window, &pane, "始めて人間というものを見");
    wait(cx, "生れたかと", |s| !s.busy);

    let sent = world.sent();
    assert_eq!(sent.len(), 3);
    let system = sent[1].2["system"][0]["text"].as_str().unwrap();
    assert!(system.contains("「たば」という名前"), "{system}");
    assert!(system.contains("かったから"), "{system}");
    let theirs = sent[1].2["messages"].to_string();
    assert!(theirs.contains("食うという話であるし"), "{theirs}");
    assert!(theirs.contains("AI bot「AI bot」が送った指示"), "{theirs}");
    assert!(!theirs.contains("始めて人間というものを見"), "{theirs}");
    let back = sent[2].2["messages"].to_string();
    assert!(back.contains("予定は 2 件です。"), "{back}");
    let results = thread_results(cx);
    assert_eq!(results.len(), 1, "{results:?}");
    assert_eq!(results[0].reply.as_ref(), "予定は 2 件です。");
    assert!(back.contains(&format!("chat_id: {}", results[0].chat)));
    assert!(results[0].told);
    assert_eq!(
        read(cx, |s| s.parallel[0].title.to_string()),
        "たば: 食うという話であるし"
    );
    let chat = results[0].chat.clone();
    assert!(read(cx, |s| s.chats.iter().any(
        |c| c.id == chat && c.bot.as_deref() == Some(helper.as_str())
    )));

    ui(cx, window, |window, cx| {
        window.click(("ai-thread", thread_at(cx)), cx);
    });
    let viewer = read(cx, |s| s.threads_window)
        .map(|at| handle(cx, at))
        .expect("ウィンドウが開く");
    let mut from = 0;
    ui(cx, viewer, |window, _| {
        from = window.find_all(("ai-asked", 0usize)).len();
    });
    assert_eq!(from, 1);

    world.reply(text_reply("3 いうものを見たし。"));
    ui(cx, viewer, |window, cx| {
        window.click("ai-input", cx);
        window.input("もう 1 わりと浮", cx);
        window.click("ai-send", cx);
    });
    wait(cx, "うものを見た", |s| {
        s.parallel.len() == 1 && s.parallel[0].done && s.parallel[0].delivered
    });
    let results = thread_results(cx);
    assert_eq!(results.len(), 2, "{results:?}");
    assert_eq!(results[1].reply.as_ref(), "3 いうものを見たし。");
    assert!(!results[1].told);

    world.reply(tool_reply(
        "a2",
        "ask_bot",
        json!({"bot_id": helper, "message": "明日の分も", "chat_id": chat}),
    ));
    world.reply(text_reply("明日は 1 件です。"));
    world.reply(text_reply("明日は 1 しその当時は。"));
    say(cx, window, &pane, "けは記憶している");
    wait(cx, "生れたかと", |s| !s.busy);
    let sent = world.sent();
    let theirs = sent[sent.len() - 2].2["messages"].to_string();
    assert!(
        theirs.contains("食うという話であるし")
            && theirs.contains("もう 1 わりと浮")
            && theirs.contains("明日の分も"),
        "{theirs}"
    );
    let results = thread_results(cx);
    assert_eq!(results.len(), 3, "{results:?}");
    assert_eq!(results[2].chat, chat);
    assert_eq!(read(cx, |s| s.parallel.len()), 1);
}

#[gpui_kit::test]
fn asking_a_missing_bot_fails_with_the_reason(cx: &mut TestAppContext) {
    let (world, window, pane, _helper) = chat_with_helper(cx);
    world.reply(tool_reply(
        "a1",
        "ask_bot",
        json!({"bot_id": "nai", "message": "お願い"}),
    ));
    world.reply(text_reply("その bot は見つかりませんでした。"));
    say(cx, window, &pane, "うわりと浮いた");
    wait(cx, "生れたかと", |s| !s.busy);
    let sent = world.sent();
    assert_eq!(sent.len(), 2);
    let back = sent[1].2["messages"].to_string();
    assert!(back.contains("bot（ID: nai）が見つかりません"), "{back}");
    assert!(read(cx, |s| s.parallel.is_empty()));
}

#[cfg(unix)]
#[gpui_kit::test]
fn stopping_the_asking_bot_stops_the_asked_bot(cx: &mut TestAppContext) {
    let (world, window, pane, helper) = chat_with_helper(cx);
    world.reply(tool_reply(
        "a1",
        "ask_bot",
        json!({"bot_id": helper, "message": "人間中で一番獰"}),
    ));
    world.reply(tool_reply(
        "b1",
        "run_shell",
        json!({"command": "sleep 30"}),
    ));
    say(cx, window, &pane, "我々を捕えて煮て食う");
    wait(cx, "であったそ", |s| s.pending.is_some());
    let asked = read(cx, |s| s.pending.as_ref().unwrap().text.to_string());
    assert!(
        asked.starts_with("たば: ") && asked.contains("sleep 30"),
        "{asked}"
    );
    let worker = read(cx, |s| s.parallel[0].session.clone());
    assert!(cx.update(|cx| !worker.read(cx).command_running()));
    ui(cx, window, |window, cx| window.click("ai-allow", cx));
    for _ in 0..1500 {
        cx.run_until_parked();
        if cx.update(|cx| worker.read(cx).command_running()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(cx.update(|cx| worker.read(cx).command_running()));
    assert!(cx.update(|cx| worker.read(cx).pending.is_none()));
    let shared = session(cx);
    assert_eq!(cx.update(|cx| shared.read(cx).parallel_shown(cx).len()), 1);

    ui(cx, window, |window, cx| window.click("ai-stop", cx));
    wait(cx, "いう人間中で", |s| s.parallel[0].done);
    assert!(read(cx, |s| !s.busy));
    assert!(cx.update(|cx| !worker.read(cx).busy && !worker.read(cx).command_running()));
    assert_eq!(world.sent().len(), 2);
}

#[gpui_kit::test]
fn each_bot_keeps_its_own_ai(cx: &mut TestAppContext) {
    use malakt_mahoz::ai::Choice;
    let mut store = Store::open_in_memory().unwrap();
    let first = store.ai_bots().unwrap().remove(0);
    let helper = store.create_ai_bot("たば", "").unwrap();
    let world = start_with(cx, store);
    let deepseek = *Provider::ALL
        .iter()
        .find(|p| p.as_str() == "deepseek")
        .unwrap();
    world.keys.set(Provider::Claude, "sk-ant-1").unwrap();
    world.keys.set(deepseek, "sk-ds-1").unwrap();
    let shared = session(cx);
    let now = |cx: &mut TestAppContext| read(cx, |s| s.choice());
    let claude = Choice {
        provider: "claude".into(),
        model: "claude-haiku-5-5".into(),
        effort: Effort::Low,
    };
    let before = now(cx);
    assert_eq!(before.provider, "claude");
    cx.update(|cx| {
        shared.update(cx, |s, cx| {
            s.set_bot(&helper.id, cx);
            s.set_provider_model(deepseek, "deepseek-chat", cx);
            s.set_bot(&first.id, cx);
        })
    });
    assert_eq!(now(cx), before);
    cx.update(|cx| {
        shared.update(cx, |s, cx| {
            s.set_model("claude-haiku-5-5", cx);
            s.set_effort(Effort::Low, cx);
        })
    });
    assert_eq!(now(cx), claude);
    cx.update(|cx| shared.update(cx, |s, cx| s.set_bot(&helper.id, cx)));
    assert_eq!(now(cx).provider, "deepseek");
    cx.update(|cx| {
        shared.update(cx, |s, cx| {
            s.set_provider_model(Provider::Claude, "claude-sonnet-5-5", cx)
        })
    });
    cx.update(|cx| {
        shared.update(cx, |s, cx| {
            s.set_provider_model(deepseek, "deepseek-chat", cx)
        })
    });
    assert_eq!(now(cx).provider, "deepseek");
    cx.update(|cx| shared.update(cx, |s, cx| s.set_bot(&first.id, cx)));
    assert_eq!(now(cx), claude);
    cx.update(|cx| shared.update(cx, |s, cx| s.set_bot(&helper.id, cx)));
    let chosen = now(cx);
    assert_eq!(
        (chosen.provider.as_str(), chosen.model.as_str()),
        ("deepseek", "deepseek-chat")
    );
    let fable = Choice {
        provider: "claude".into(),
        model: "claude-fable-5-2".into(),
        effort: Effort::Default,
    };
    cx.update(|cx| shared.update(cx, |s, cx| s.set_bot_choice(&first.id, fable.clone(), cx)));
    assert_eq!(now(cx).provider, "deepseek");
    cx.update(|cx| shared.update(cx, |s, cx| s.set_bot(&first.id, cx)));
    assert_eq!(now(cx), fable);
    let saved = cx.update(|cx| {
        db::shared(cx)
            .read(cx)
            .store
            .setting("ai.bot.ai")
            .unwrap()
            .unwrap()
    });
    let saved: Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(saved[&first.id]["model"], "claude-fable-5-2");
    assert_eq!(saved[&helper.id]["provider"], "deepseek");
}

#[gpui_kit::test]
fn a_routine_runs_on_its_bot_or_its_own_ai(cx: &mut TestAppContext) {
    use malakt_mahoz::ai::Choice;
    let mut store = Store::open_in_memory().unwrap();
    let helper = store.create_ai_bot("たば", "").unwrap();
    let mut ids = Vec::new();
    for name in ["朝の確認", "かしその当"] {
        let made = store
            .create_routine(None, Some(&helper.id), name, None, "2099-01-05 08:00")
            .unwrap();
        store
            .update_routine(
                &made.id,
                &malakt_core::routine::RoutinePatch {
                    prompt: Some("れてぷうわりと浮いた時".into()),
                    ..Default::default()
                },
                "2099-01-05 08:00",
            )
            .unwrap();
        ids.push(made.id);
    }
    let world = start_with(cx, store);
    world.keys.set(Provider::Claude, "sk-ant-1").unwrap();
    let shared = session(cx);
    let pick = |model: &str| Choice {
        provider: "claude".into(),
        model: model.into(),
        effort: Effort::Default,
    };
    cx.update(|cx| {
        shared.update(cx, |s, cx| {
            s.set_model("claude-fable-5-2", cx);
            s.set_bot_choice(&helper.id, pick("claude-haiku-5-5"), cx);
            s.set_routine_choice(&ids[1], Some(pick("claude-sonnet-5-5")), cx);
        })
    });
    world.reply(text_reply("吾輩は猫であ。"));
    world.reply(text_reply("かりは何だか。"));
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            for id in &ids {
                db.store.run_routine_now(id).unwrap();
            }
        })
    });
    let started = shared.update(cx, |s, cx| s.run_routines("2099-01-05 08:01", cx));
    assert_eq!(started, 2);
    wait(cx, "つかぬ何でも薄暗い", |s| {
        s.parallel.len() == 2 && s.parallel.iter().all(|p| p.done)
    });
    let mut models: Vec<String> = world
        .sent()
        .iter()
        .map(|sent| sent.2["model"].as_str().unwrap().to_owned())
        .collect();
    models.sort();
    assert_eq!(models, ["claude-haiku-5-5", "claude-sonnet-5-5"]);
    assert_eq!(read(cx, |s| s.model().to_owned()), "claude-fable-5-2");
    cx.update(|cx| shared.update(cx, |s, cx| s.set_routine_choice(&ids[1], None, cx)));
    assert_eq!(read(cx, |s| s.routine_choice(&ids[1])), None);
}

#[gpui_kit::test]
fn a_bot_in_a_pane_uses_and_keeps_its_own_ai(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let helper = store.create_ai_bot("たば", "").unwrap();
    let world = start_with(cx, store);
    world.keys.set(Provider::Claude, "sk-ant-1").unwrap();
    let shared = session(cx);
    let guest = cx.update(|cx| {
        shared.update(cx, |s, cx| {
            s.set_model("claude-fable-5-2", cx);
            s.new_guest(&helper.id, cx)
        })
    });
    cx.run_until_parked();
    let model_of = |cx: &mut TestAppContext, s: &Entity<Session>| {
        cx.update(|cx| s.read(cx).model().to_owned())
    };
    let before = model_of(cx, &guest);
    assert_ne!(before, "claude-fable-5-2");
    cx.update(|cx| guest.update(cx, |g, cx| g.set_model("claude-haiku-5-5", cx)));
    cx.run_until_parked();
    assert_eq!(
        read(cx, |s| s.bot_choice(&helper.id).model),
        "claude-haiku-5-5"
    );
    assert_eq!(model_of(cx, &shared), "claude-fable-5-2");
    let saved = cx.update(|cx| {
        db::shared(cx)
            .read(cx)
            .store
            .setting("ai.model.claude")
            .unwrap()
    });
    assert_eq!(saved.as_deref(), Some("claude-fable-5-2"));
    cx.update(|cx| shared.update(cx, |s, cx| s.set_model("claude-sonnet-5-5", cx)));
    cx.run_until_parked();
    assert_eq!(model_of(cx, &guest), "claude-haiku-5-5");
    world.reply(text_reply("はい。"));
    cx.update(|cx| guest.update(cx, |g, cx| g.send("泣いていた", String::new(), cx)));
    wait(cx, "は書生という人間中で一番", |_| {
        !world.sent().is_empty()
    });
    assert_eq!(world.sent()[0].2["model"], "claude-haiku-5-5");
}

#[gpui_kit::test]
fn a_bot_splits_its_work_into_conversations_of_its_own(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    world.reply(json!({"stop_reason": "tool_use", "content": [
        {"type": "tool_use", "id": "a1", "name": "ask_bot",
         "input": {"message": "リポジトリ A の issue を調べて"}},
        {"type": "tool_use", "id": "a2", "name": "ask_bot",
         "input": {"message": "リポジトリ B の issue を調べて"}},
    ]}));
    world.reply(text_reply("A は 3 件でした。"));
    world.reply(text_reply("B は 5 件でした。"));
    world.reply(text_reply("だ無いど 8 件でした。"));
    say(cx, window, &pane, "A と B の issue を調べて");
    wait(cx, "生れたかと", |s| {
        !s.busy && s.parallel.len() == 2 && s.parallel.iter().all(|p| p.done)
    });
    let items = read(cx, |s| s.items.clone());
    assert!(
        items.contains(&Item::Tool {
            summary: "分けて実行: リポジトリ A の issue を調べて".into(),
            state: ToolState::Done
        }),
        "{items:?}"
    );
    assert_eq!(
        items.last(),
        Some(&Item::Assistant("だ無いど 8 件でした。".into()))
    );
    assert_eq!(thread_results(cx).len(), 2);
    let sent = world.sent();
    assert_eq!(sent.len(), 4);
    let parts: Vec<String> = sent[1..3]
        .iter()
        .map(|(_, _, body)| body["messages"].to_string())
        .collect();
    assert!(parts
        .iter()
        .any(|p| p.contains("リポジトリ A") && !p.contains("リポジトリ B")));
    assert!(parts
        .iter()
        .any(|p| p.contains("リポジトリ B") && !p.contains("リポジトリ A")));
    let back = sent[3].2["messages"].to_string();
    assert!(
        back.contains("A は 3 件でした。") && back.contains("B は 5 件でした。"),
        "{back}"
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn bots_asked_in_one_reply_run_at_the_same_time(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let helper = store.create_ai_bot("たば", "かったから").unwrap();
    let clerk = store.create_ai_bot("うと", "こで始めて人間").unwrap();
    let world = start_with(cx, store);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    world.reply(json!({"stop_reason": "tool_use", "content": [
        {"type": "tool_use", "id": "a1", "name": "ask_bot",
         "input": {"bot_id": helper.id, "message": "予定を調べて"}},
        {"type": "tool_use", "id": "a2", "name": "ask_bot",
         "input": {"bot_id": clerk.id, "message": "浮いた時ばか"}},
    ]}));
    world.reply(tool_reply("b1", "run_shell", json!({"command": "echo hi"})));
    world.reply(text_reply("吾輩は猫である名。"));
    say(cx, window, &pane, "うという話であるし");
    wait(
        cx,
        "であるしかしその、ばかりは何だかフワフ",
        |s| s.pending.is_some() && s.parallel.len() == 2 && s.parallel.iter().any(|p| p.done),
    );
    assert_eq!(
        read(cx, |s| s.parallel.iter().filter(|p| p.done).count()),
        1
    );
    assert_eq!(world.sent().len(), 3);

    world.reply(text_reply("フワした感じがあっ。"));
    world.reply(text_reply("2 つの bot られてぷうわ。"));
    ui(cx, window, |window, cx| window.click("ai-deny", cx));
    wait(cx, "生れたかと", |s| !s.busy);
    assert!(read(cx, |s| s.parallel.iter().all(|p| p.done)));
    let results = thread_results(cx);
    assert_eq!(results.len(), 2, "{results:?}");
    let back = world.sent().last().unwrap().2["messages"].to_string();
    assert!(
        back.contains("吾輩は猫である名。") && back.contains("フワした感じがあっ。"),
        "{back}"
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_stopped_bots_confirmation_gives_way_to_the_next(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let helper = store.create_ai_bot("たば", "かったから").unwrap();
    let clerk = store.create_ai_bot("うと", "こで始めて人間").unwrap();
    let world = start_with(cx, store);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    world.reply(json!({"stop_reason": "tool_use", "content": [
        {"type": "tool_use", "id": "a1", "name": "ask_bot",
         "input": {"bot_id": helper.id, "message": "予定を調べて"}},
        {"type": "tool_use", "id": "a2", "name": "ask_bot",
         "input": {"bot_id": clerk.id, "message": "浮いた時ばか"}},
    ]}));
    world.reply(tool_reply("b1", "run_shell", json!({"command": "echo hi"})));
    world.reply(tool_reply("b2", "run_shell", json!({"command": "echo hi"})));
    say(cx, window, &pane, "うという話であるし");
    wait(cx, "しかもあとで聞くと", |s| {
        s.pending.is_some() && world.sent().len() == 3
    });
    let first = read(cx, |s| s.pending.as_ref().unwrap().text.to_string());
    let shown = read(cx, |s| {
        s.parallel
            .iter()
            .find(|p| first.starts_with(&format!("{}: ", p.title.split(':').next().unwrap())))
            .map(|p| p.session.clone())
    })
    .expect("しかしその当時は bot がある");
    cx.update(|cx| shown.update(cx, |w, cx| w.stop(cx)));
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_secs(1));
    wait(cx, "いう話であるしかしそ", |s| {
        s.pending.as_ref().is_some_and(|p| p.text.as_ref() != first)
    });
    world.reply(text_reply("フワした感じがあっ。"));
    world.reply(text_reply("それは書生という人。"));
    ui(cx, window, |window, cx| window.click("ai-deny", cx));
    wait(cx, "生れたかと", |s| !s.busy);
    assert!(read(cx, |s| s.pending.is_none()));
    assert!(read(cx, |s| s.parallel.iter().all(|p| p.done)));
}

#[gpui_kit::test]
fn many_tool_calls_in_a_row_are_not_cut(cx: &mut TestAppContext) {
    const CALLS: usize = 60;
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    for n in 0..CALLS {
        world.reply(tool_reply(&format!("t{n}"), "list_tasks", json!({})));
    }
    world.reply(text_reply("聞くとそれは書。"));
    say(cx, window, &pane, "のは時々我");
    wait(cx, "生れたかと", |s| !s.busy);
    assert_eq!(world.sent().len(), CALLS + 1);
    let items = read(cx, |s| s.items.clone());
    assert_eq!(
        items.last(),
        Some(&Item::Assistant("聞くとそれは書。".into()))
    );
    assert!(!items.iter().any(|item| matches!(item, Item::Error(_))));
    assert!(read(cx, |s| s.error.is_none()));
}

#[gpui_kit::test]
fn a_parallel_chat_deletes_after_asking_in_the_main_chat(cx: &mut TestAppContext) {
    let (world, window, pane) = busy_chat(cx);
    let task = all_tasks(cx)[0].id.clone();
    world.route("NEW");
    world.reply(tool_reply("p1", "delete_task", json!({"id": task})));
    say(cx, window, &pane, "た時ばかりは何");
    wait(cx, "並列の会話が削除を頼む", |_| {
        world.sent().len() == 2
    });

    world.reply(text_reply("は時々我々を捕えて。"));
    ui(cx, window, |window, cx| window.click("ai-deny", cx));
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_secs(1));
    wait(cx, "生という人間中で一番獰", |s| {
        !s.busy && s.pending.is_some()
    });
    assert_eq!(all_tasks(cx).len(), 1, "吾輩は猫である名前");
    assert!(read(cx, |s| !s.parallel[0].done));

    world.reply(text_reply("ある名前は。"));
    ui(cx, window, |window, cx| window.click("ai-allow", cx));
    wait(cx, "ワした感じがあった", |s| {
        s.parallel.len() == 1 && s.parallel[0].done
    });
    assert!(read(cx, |s| s.pending.is_none()));
    assert!(all_tasks(cx).is_empty());
    let sent = world.sent();
    let deleted = &sent.last().unwrap().2["messages"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()["content"][0];
    assert_ne!(deleted["is_error"], true, "{deleted}");
    let result = branch_results(cx);
    assert_eq!(result.last().unwrap().0, "ある名前は。");
}

#[gpui_kit::test]
fn an_asked_bot_deletes_after_asking_in_the_main_chat(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let helper = store.create_ai_bot("たば", "かったから").unwrap();
    let task = store
        .create_task(
            None,
            &TaskDraft {
                title: "古いメモ".into(),
                ..Default::default()
            },
        )
        .unwrap();
    let world = start_with(cx, store);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    world.reply(tool_reply(
        "a1",
        "ask_bot",
        json!({"bot_id": helper.id, "message": "載せられてぷうわ"}),
    ));
    world.reply(tool_reply("b1", "delete_task", json!({"id": task.id})));
    say(cx, window, &pane, "の掌に載せられてぷうわりと浮い");
    wait(cx, "であったそ", |s| s.pending.is_some());
    let text = read(cx, |s| s.pending.as_ref().unwrap().text.to_string());
    assert!(text.starts_with("たば: "), "{text}");
    assert!(text.contains("古いメモ"), "{text}");
    assert_eq!(all_tasks(cx).len(), 1, "吾輩は猫である名前");

    world.reply(text_reply("ある名前は。"));
    world.reply(text_reply("あとで聞くとそれ。"));
    ui(cx, window, |window, cx| window.click("ai-allow", cx));
    wait(cx, "生れたかと", |s| !s.busy);
    assert!(all_tasks(cx).is_empty());
    let sent = world.sent();
    let deleted = &sent[2].2["messages"].as_array().unwrap().last().unwrap()["content"][0];
    assert_ne!(deleted["is_error"], true, "{deleted}");
}

#[gpui_kit::test]
fn a_repeat_run_uses_the_tools_of_the_screen(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let replies = world.replies.clone();
    let _copy = repeated_copy(cx, "も思わなかったただ");
    replies
        .lock()
        .unwrap()
        .push_back(Ok(tool_reply("t1", "get_ai_settings", json!({}))));
    world.reply(text_reply("吾輩は猫であ。"));
    cx.update(|cx| db::shared(cx).update(cx, |_, cx| cx.notify()));
    wait(cx, "るしかしその当時", |s| {
        s.runs.iter().any(|r| r.kind == RunKind::Repeat)
    });
    let sent = world.sent();
    let got = &sent[1].2["messages"].as_array().unwrap().last().unwrap()["content"][0];
    assert_ne!(got["is_error"], true, "{got}");
}

#[gpui_kit::test]
fn the_bot_window_splits_into_panes_with_ctrl_b(cx: &mut TestAppContext) {
    use malakt_mahoz::PaneMode;
    let mut store = Store::open_in_memory().unwrap();
    let first = store.ai_bots().unwrap().remove(0);
    let helper = store.create_ai_bot("たば", "かったから").unwrap();
    let world = start_with(cx, store);
    world.keys.set(Provider::Claude, "sk-ant-1").unwrap();
    let window = cx.update(|cx| malakt_mahoz::open_ai_window(PaneMode::ChatWindow, cx).unwrap());
    ui(cx, window, |_, _| {});
    let chat: Entity<AiPane> = cx
        .update_window(window, |_, window, cx| {
            malakt_mahoz::window_pane(window, cx).expect("AI bot のウィンドウ")
        })
        .unwrap();
    cx.update_window(window, |_, window, cx| {
        chat.update(cx, |c, cx| c.focus_input(window, cx))
    })
    .unwrap();

    cx.simulate_keystrokes(window, "ctrl-b");
    ui(cx, window, |window, _| {
        assert!(window.find("pane-mode").visible());
    });
    cx.simulate_keystrokes(window, "v");
    ui(cx, window, |_, _| {});
    cx.simulate_keystrokes(window, "escape");
    ui(cx, window, |_, _| {});
    let panes = cx
        .update_window(window, |_, window, cx| {
            chat.update(cx, |c, cx| c.window_panes(window, cx))
        })
        .unwrap();
    let ids = cx.update(|cx| panes.read(cx).layout.panes());
    assert_eq!(ids.len(), 2);
    let bot_of = |cx: &mut TestAppContext, id: u32| {
        cx.update(|cx| {
            panes.read(cx).children[&id]
                .read(cx)
                .bot_pane
                .as_ref()
                .and_then(|p| p.read(cx).pane_bot(cx))
        })
    };
    assert_eq!(bot_of(cx, ids[1]), Some(first.id.clone()));
    assert_eq!(read(cx, |s| s.guests.len()), 1);
    assert!(cx.update(|cx| panes.read(cx).pane_pick.is_none()));
    let mut at = None;
    ui(cx, window, |window, _| {
        at = Some(
            window.find("open-settings").bounds().center()
                - gpui_kit::point(gpui_kit::px(300.), gpui_kit::px(0.)),
        );
    });
    let mut v = gpui_kit::VisualTestContext::from_window(window, cx);
    v.simulate_mouse_down(
        at.unwrap(),
        gpui_kit::MouseButton::Right,
        gpui_kit::Modifiers::default(),
    );
    v.simulate_mouse_up(
        at.unwrap(),
        gpui_kit::MouseButton::Right,
        gpui_kit::Modifiers::default(),
    );
    v.run_until_parked();
    ui(cx, window, |window, cx| {
        use gpui_kit::test::TestEventExt;
        let center = window.find_by_label("中身を変える…").bounds().center();
        window.pointer_move(center, None, cx);
        window.pointer_down(center, gpui_kit::MouseButton::Left, cx);
        window.pointer_up(center, gpui_kit::MouseButton::Left, cx);
    });
    let focus = cx.update(|cx| panes.read(cx).layout.focus());
    assert_eq!(
        cx.update(|cx| panes.read(cx).pane_pick.as_ref().map(|(at, _)| *at)),
        Some(focus)
    );
    cx.simulate_keystrokes(window, "escape");
    ui(cx, window, |_, _| {});
    assert!(cx.update(|cx| panes.read(cx).pane_pick.is_none()));
    ui(cx, window, |window, _| {
        for id in &ids {
            assert!(window.find(("pane-close", *id as usize)).visible());
            assert!(window.find(("pane-pop-out", *id as usize)).visible());
        }
    });

    cx.update_window(window, |_, window, cx| {
        panes.update(cx, |p, cx| {
            p.put_bot_in_pane(ids[1], &helper.id, window, cx)
        })
    })
    .unwrap();
    assert_eq!(bot_of(cx, ids[1]), Some(helper.id.clone()));
    cx.update_window(window, |_, window, cx| {
        panes.update(cx, |p, cx| {
            p.put_bot_in_pane(ids[0], &helper.id, window, cx)
        })
    })
    .unwrap();
    let shared = session(cx);
    assert_eq!(
        cx.update(|cx| shared.read(cx).current_bot(cx).map(|b| b.id)),
        Ok(helper.id.clone())
    );

    cx.simulate_keystrokes(window, "ctrl-b");
    cx.simulate_keystrokes(window, "escape");
    ui(cx, window, |window, _| {
        assert!(window.try_find("pane-mode").is_none());
    });
    assert_eq!(cx.update(|cx| panes.read(cx).layout.panes().len()), 2);

    cx.update_window(window, |_, window, cx| {
        panes.update(cx, |p, cx| p.put_bot_in_pane(ids[1], &first.id, window, cx))
    })
    .unwrap();
    cx.update_window(window, |_, window, cx| {
        panes.update(cx, |p, cx| p.close_pane(ids[0], window, cx))
    })
    .unwrap();
    cx.run_until_parked();
    ui(cx, window, |_, _| {});
    assert_eq!(cx.update(|cx| panes.read(cx).layout.panes()), vec![ids[1]]);
    assert!(cx.update(|cx| panes.read(cx).children.is_empty()));
    assert_eq!(read(cx, |s| s.guests.len()), 0);
    assert_eq!(
        cx.update(|cx| shared.read(cx).current_bot(cx).map(|b| b.id)),
        Ok(first.id.clone())
    );
    cx.update_window(window, |_, window, cx| {
        panes.update(cx, |p, cx| p.close_pane(ids[1], window, cx))
    })
    .unwrap();
    assert_eq!(cx.update(|cx| panes.read(cx).layout.panes()), vec![ids[1]]);
}

#[gpui_kit::test]
fn a_bot_pane_moves_to_its_own_window_with_its_chat(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let helper = store.create_ai_bot("たば", "かったから").unwrap();
    let world = start_with(cx, store);
    world.keys.set(Provider::Claude, "sk-ant-1").unwrap();
    let (window, view) = open(cx, wide());
    ui(cx, window, |_, _| {});
    let id = cx
        .update_window(window, |_, window, cx| {
            view.update(cx, |v, cx| v.open_bot_pane(&helper.id, window, cx))
        })
        .unwrap();
    ui(cx, window, |_, _| {});
    let chat = cx.update(|cx| {
        view.read(cx).children[&id]
            .read(cx)
            .bot_pane
            .as_ref()
            .expect("ペインに bot んと見")
            .read(cx)
            .pane_chat(cx)
    });
    let before = cx.update(|cx| cx.windows().len());
    ui(cx, window, |window, cx| {
        window.click(("pane-pop-out", id as usize), cx)
    });
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| view.read(cx).layout.panes().len()), 1);
    assert_eq!(cx.update(|cx| cx.windows().len()), before + 1);
    let guests = read(cx, |s| s.guests.len());
    assert_eq!(guests, 1);
    let moved = cx.update(|cx| {
        cx.windows()
            .into_iter()
            .filter_map(|w| w.downcast::<gpui_kit::base::Root>())
            .filter_map(|w| {
                let main: Entity<MainView> = w.read(cx).ok()?.view().clone().downcast().ok()?;
                let pane = main.read(cx).bot_pane.clone()?;
                let pane = pane.read(cx);
                Some((pane.pane_bot(cx), pane.pane_chat(cx)))
            })
            .next_back()
    });
    assert_eq!(moved, Some((Some(helper.id.clone()), chat)));
}

#[gpui_kit::test]
fn a_pane_picks_its_content_by_name(cx: &mut TestAppContext) {
    use malakt_core::panes::{Action, Dir};
    use malakt_mahoz::pane_pick::Target;
    use malakt_mahoz::Nav;
    let mut store = Store::open_in_memory().unwrap();
    let helper = store.create_ai_bot("たば", "かったから").unwrap();
    let world = start_with(cx, store);
    world.keys.set(Provider::Claude, "sk-ant-1").unwrap();
    let (window, view) = open(cx, wide());
    ui(cx, window, |_, _| {});

    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.pane_action(Action::Split(Dir::Right), window, cx)
        })
    })
    .unwrap();
    ui(cx, window, |_, _| {});
    let (id, pick) = cx.update(|cx| view.read(cx).pane_pick.clone().expect("無いどこで"));
    assert_eq!(cx.update(|cx| view.read(cx).layout.focus()), id);
    let names = |cx: &mut TestAppContext| -> Vec<String> {
        cx.update(|cx| {
            pick.read(cx)
                .shown(cx)
                .iter()
                .map(|c| c.name.to_string())
                .collect()
        })
    };
    assert_eq!(names(cx)[..3], ["ホーム", "すべてのタスク", "未所属"]);
    assert!(names(cx).contains(&"たば".to_owned()));
    assert_eq!(
        cx.update(|cx| pick.read(cx).selected(cx).map(|c| c.target)),
        Some(Target::Place(Nav::Home))
    );
    cx.simulate_input(window, "たば");
    assert_eq!(names(cx), ["たば"]);
    cx.simulate_keystrokes(window, "enter");
    ui(cx, window, |_, _| {});
    assert!(cx.update(|cx| view.read(cx).pane_pick.is_none()));
    let bot = cx.update(|cx| {
        view.read(cx).children[&id]
            .read(cx)
            .bot_pane
            .as_ref()
            .and_then(|p| p.read(cx).pane_bot(cx))
    });
    assert_eq!(bot, Some(helper.id.clone()));

    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| v.pick_pane_content(id, window, cx))
    })
    .unwrap();
    ui(cx, window, |_, _| {});
    let (_, pick) = cx.update(|cx| view.read(cx).pane_pick.clone().expect("無いどこで"));
    assert_eq!(
        cx.update(|cx| pick.read(cx).selected(cx).map(|c| c.target)),
        Some(Target::Bot(helper.id.clone()))
    );
    cx.simulate_input(window, "all");
    cx.simulate_keystrokes(window, "enter");
    ui(cx, window, |_, _| {});
    cx.update(|cx| {
        let child = view.read(cx).children[&id].read(cx);
        assert!(child.bot_pane.is_none());
        assert_eq!(child.nav, Nav::All);
    });

    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| v.pick_pane_content(id, window, cx))
    })
    .unwrap();
    ui(cx, window, |_, _| {});
    cx.simulate_keystrokes(window, "escape");
    ui(cx, window, |_, _| {});
    cx.update(|cx| {
        assert!(view.read(cx).pane_pick.is_none());
        assert_eq!(view.read(cx).children[&id].read(cx).nav, Nav::All);
        assert_eq!(view.read(cx).layout.panes().len(), 2);
    });
}

#[gpui_kit::test]
fn the_terminal_sits_in_a_pane_apart_from_bots(cx: &mut TestAppContext) {
    use malakt_core::panes::{Action, Dir};
    use malakt_mahoz::ai::ShellPlace;
    use malakt_mahoz::pane_pick::Target;
    use malakt_mahoz::Nav;
    let mut store = Store::open_in_memory().unwrap();
    store.create_ai_bot("たば", "かったから").unwrap();
    let world = start_with(cx, store);
    world.keys.set(Provider::Claude, "sk-ant-1").unwrap();
    let (window, view) = open(cx, wide());
    ui(cx, window, |_, _| {});
    let before = read(cx, |s| s.shell_place);
    assert!(!matches!(before, ShellPlace::Pane(_)));

    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.pane_action(Action::Split(Dir::Right), window, cx)
        })
    })
    .unwrap();
    ui(cx, window, |_, _| {});
    let (id, pick) = cx.update(|cx| view.read(cx).pane_pick.clone().expect("無いどこで"));
    cx.simulate_keystrokes(window, "escape");
    ui(cx, window, |_, _| {});
    assert_eq!(read(cx, |s| s.shell_place), before);
    assert!(cx.update(|cx| !view.read(cx).pane_is_term(id, cx)));
    drop(pick);

    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| v.pick_pane_content(id, window, cx))
    })
    .unwrap();
    ui(cx, window, |_, _| {});
    cx.simulate_input(window, "term");
    let (_, pick) = cx.update(|cx| view.read(cx).pane_pick.clone().expect("無いどこで"));
    assert_eq!(
        cx.update(|cx| pick.read(cx).selected(cx).map(|c| c.target)),
        Some(Target::Term)
    );
    drop(pick);
    cx.simulate_keystrokes(window, "enter");
    ui(cx, window, |_, _| {});
    let holder = |cx: &mut TestAppContext, id: u32| {
        cx.update(|cx| {
            view.read(cx).children[&id]
                .read(cx)
                .bot_pane
                .as_ref()
                .map(|p| malakt_mahoz::ipc::view_ref(p.entity_id(), cx))
                .expect("ターミナルのペイン")
        })
    };
    assert!(cx.update(|cx| view.read(cx).pane_is_term(id, cx)));
    assert_eq!(
        read(cx, |s| s.shell_place),
        ShellPlace::Pane(holder(cx, id))
    );
    assert_eq!(read(cx, |s| s.guests.len()), 0);
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| v.pick_pane_content(id, window, cx))
    })
    .unwrap();
    ui(cx, window, |_, _| {});
    let (_, pick) = cx.update(|cx| view.read(cx).pane_pick.clone().expect("無いどこで"));
    assert_eq!(
        cx.update(|cx| pick.read(cx).selected(cx).map(|c| c.target)),
        Some(Target::Term)
    );
    drop(pick);
    cx.simulate_keystrokes(window, "escape");
    ui(cx, window, |_, _| {});
    assert!(cx.update(|cx| view.read(cx).pane_is_term(id, cx)));

    let saved = cx.update(|cx| view.read(cx).session_state(cx));
    assert!(!saved.term);
    let terms: Vec<(u32, bool)> = saved.panes.iter().map(|(p, s)| (*p, s.term)).collect();
    assert_eq!(terms, [(id, true)]);
    let text = serde_json::to_string(&saved).unwrap();
    let reread: malakt_mahoz::session::WindowState = serde_json::from_str(&text).unwrap();
    assert_eq!(reread, saved);
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| v.apply_pane_layout("0@0", window, cx))
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(read(cx, |s| s.shell_place), ShellPlace::Closed);
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| v.restore_session(&saved, window, cx))
    })
    .unwrap();
    ui(cx, window, |_, _| {});
    assert!(cx.update(|cx| view.read(cx).pane_is_term(id, cx)));
    assert_eq!(
        read(cx, |s| s.shell_place),
        ShellPlace::Pane(holder(cx, id))
    );
    assert_eq!(
        cx.update(|cx| view.read(cx).session_state(cx).panes),
        saved.panes
    );

    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.focus_pane(id, cx);
            v.go(Nav::All, cx);
        })
    });
    cx.run_until_parked();
    assert!(cx.update(|cx| !view.read(cx).pane_is_term(id, cx)));
    assert_eq!(read(cx, |s| s.shell_place), ShellPlace::Closed);
}

#[gpui_kit::test]
fn the_window_chat_stays_while_its_heir_is_shown_twice(cx: &mut TestAppContext) {
    use malakt_core::panes::{Action, Dir};
    use malakt_mahoz::PaneMode;
    let store = Store::open_in_memory().unwrap();
    let world = start_with(cx, store);
    world.keys.set(Provider::Claude, "sk-ant-1").unwrap();
    let window = cx.update(|cx| malakt_mahoz::open_ai_window(PaneMode::ChatWindow, cx).unwrap());
    ui(cx, window, |_, _| {});
    let chat: Entity<AiPane> = cx
        .update_window(window, |_, window, cx| {
            malakt_mahoz::window_pane(window, cx).expect("AI bot のウィンドウ")
        })
        .unwrap();
    let panes = cx
        .update_window(window, |_, window, cx| {
            chat.update(cx, |c, cx| c.window_panes(window, cx))
        })
        .unwrap();
    cx.update_window(window, |_, window, cx| {
        panes.update(cx, |p, cx| {
            p.split_pane(Dir::Right, window, cx);
            p.pane_action(Action::Duplicate, window, cx);
        })
    })
    .unwrap();
    ui(cx, window, |_, _| {});
    let ids = cx.update(|cx| panes.read(cx).layout.panes());
    assert_eq!(ids.len(), 3);
    let chat_of = |cx: &mut TestAppContext, id: u32| {
        cx.update(|cx| {
            panes.read(cx).children[&id]
                .read(cx)
                .bot_pane
                .as_ref()
                .map(|p| p.read(cx).pane_chat(cx))
        })
    };
    assert_eq!(chat_of(cx, ids[1]), chat_of(cx, ids[2]));
    let before = read(cx, |s| s.chat_id().to_owned());

    cx.update_window(window, |_, window, cx| {
        panes.update(cx, |p, cx| p.close_pane(ids[0], window, cx))
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| panes.read(cx).layout.panes()), ids);
    assert_eq!(read(cx, |s| s.chat_id().to_owned()), before);
    assert!(read(cx, |s| s.error.clone()).is_some_and(|e| e.contains("同じ会話を 2 つ")));

    cx.update_window(window, |_, window, cx| {
        panes.update(cx, |p, cx| {
            p.close_pane(ids[2], window, cx);
            p.close_pane(ids[0], window, cx);
        })
    })
    .unwrap();
    cx.run_until_parked();
    ui(cx, window, |_, _| {});
    assert_eq!(cx.update(|cx| panes.read(cx).layout.panes()), vec![ids[1]]);
    assert!(cx.update(|cx| panes.read(cx).children.is_empty()));
    assert_eq!(read(cx, |s| s.guests.len()), 0);
}

fn enable_example_plugin(cx: &mut TestAppContext) -> tempfile::TempDir {
    use malakt_mahoz::plugins;
    let root = tempfile::tempdir().unwrap();
    let example = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/plugins/task-markdown");
    let dir = root.path().join("task-markdown");
    std::fs::create_dir(&dir).unwrap();
    for file in ["plugin.toml", "plugin.wasm"] {
        std::fs::copy(example.join(file), dir.join(file)).unwrap();
    }
    let folders = serde_json::to_string(&[root.path().display().to_string()]).unwrap();
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store
                .set_setting(plugins::SETTING_DEFAULT, Some("off"))
                .unwrap();
            db.store
                .set_setting(plugins::SETTING_DIRS, Some(&folders))
                .unwrap();
        });
        plugins::refresh(cx);
        let hash = plugins::get(cx)
            .plugin("task-markdown")
            .unwrap()
            .hash
            .clone();
        let approved = json!({"task-markdown": {"hash": hash, "permissions": ["read"]}});
        db::shared(cx).update(cx, |db, _| {
            db.store
                .set_setting(plugins::SETTING_APPROVED, Some(&approved.to_string()))
                .unwrap();
        });
        plugins::refresh(cx);
    });
    root
}

#[gpui_kit::test]
fn the_ai_calls_a_tool_a_plugin_added(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let task = store
        .create_task(
            None,
            &TaskDraft {
                title: "ここで始め".into(),
                ..Default::default()
            },
        )
        .unwrap();
    store
        .create_task(
            None,
            &TaskDraft {
                title: "いと".into(),
                parent_id: Some(task.id.clone()),
                ..Default::default()
            },
        )
        .unwrap();
    store
        .set_setting(
            &malakt_mahoz::plugin_views::values_key("task-markdown"),
            Some(r#"{"heading": "たしかも"}"#),
        )
        .unwrap();
    let world = start_with(cx, store);
    world.keys.set(Provider::Claude, "sk-ant-1").unwrap();
    let _plugins = enable_example_plugin(cx);
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    world.reply(tool_reply(
        "toolu_1",
        "task-markdown__checklist",
        json!({"task_id": task.id}),
    ));
    world.reply(text_reply("チェックリストにしました。"));
    say(cx, window, &pane, "ものを見たしかもあとで聞くと");
    let answered = |cx: &mut TestAppContext| {
        read(cx, |s| {
            s.items
                .iter()
                .any(|i| *i == Item::Assistant("チェックリストにしました。".into()))
        })
    };
    for _ in 0..400 {
        if answered(cx) {
            break;
        }
        cx.executor().advance_clock(Duration::from_millis(5));
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(answered(cx), "であるしかしその当時は何という考");

    let items = read(cx, |s| s.items.clone());
    assert!(
        items.contains(&Item::Tool {
            summary: "プラグイン「Markdown でコピー」: checklist".into(),
            state: ToolState::Done,
        }),
        "{items:?}"
    );
    let sent = world.sent();
    assert_eq!(sent.len(), 2);
    let tool = sent[0].2["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "task-markdown__checklist")
        .expect("いう考もなかったから別段");
    assert!(tool["description"]
        .as_str()
        .unwrap()
        .starts_with("プラグイン「Markdown でコピー」のツール。"));
    assert_eq!(tool["input_schema"]["required"], json!(["task_id"]));
    let result = &sent[1].2["messages"][2]["content"][0];
    assert_eq!(result["is_error"], false);
    let text: Value = serde_json::from_str(result["content"].as_str().unwrap()).unwrap();
    assert_eq!(
        text["markdown"],
        "## たしかも\n- [ ] ここで始め\n  - [ ] いと"
    );

    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store
                .set_setting(malakt_mahoz::plugins::SETTING_APPROVED, None)
                .unwrap();
        });
        malakt_mahoz::plugins::refresh(cx);
    });
    world.reply(text_reply("はい"));
    say(cx, window, &pane, "のは時々");
    let sent = world.sent();
    assert!(sent[2].2["tools"]
        .as_array()
        .unwrap()
        .iter()
        .all(|t| t["name"] != "task-markdown__checklist"));
}

#[gpui_kit::test]
fn the_chat_list_sits_in_a_pane(cx: &mut TestAppContext) {
    use malakt_core::panes::{Action, Dir};
    use malakt_mahoz::pane_pick::Target;
    use malakt_mahoz::Nav;
    let mut store = Store::open_in_memory().unwrap();
    let first = store.ai_bots().unwrap().remove(0);
    let helper = store.create_ai_bot("たば", "").unwrap();
    let world = start_with(cx, store);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    world.reply(text_reply("メインの返事"));
    say(cx, window, &pane, "メインへ");
    wait(cx, "かしその当", |s| !s.busy && s.chats.len() == 1);
    let older = read(cx, |s| s.chat_id().to_owned());
    session(cx).update(cx, |s, cx| s.set_bot(&helper.id, cx));
    world.reply(text_reply("人間中で一"));
    say(cx, window, &pane, "この書");
    wait(cx, "かしその当", |s| !s.busy && s.chats.len() == 2);
    let newer = read(cx, |s| s.chat_id().to_owned());
    assert_ne!(older, newer);

    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.pane_action(Action::Split(Dir::Right), window, cx)
        })
    })
    .unwrap();
    ui(cx, window, |_, _| {});
    let (id, pick) = cx.update(|cx| view.read(cx).pane_pick.clone().expect("無いどこで"));
    cx.simulate_input(window, "会話");
    assert_eq!(
        cx.update(|cx| pick.read(cx).selected(cx).map(|c| c.target)),
        Some(Target::Chats)
    );
    drop(pick);
    cx.simulate_keystrokes(window, "enter");
    ui(cx, window, |_, _| {});
    assert!(cx.update(|cx| view.read(cx).pane_is_chats(id, cx)));
    assert_eq!(read(cx, |s| s.guests.len()), 0);
    let list = cx.update(|cx| {
        view.read(cx).children[&id]
            .read(cx)
            .chats_pane
            .clone()
            .expect("会話の一覧")
    });
    assert_eq!(
        cx.update(|cx| list.read(cx).shown_chats(cx)),
        [newer.clone(), older.clone()]
    );
    ui(cx, window, |window, _| {
        assert!(window.find(("chats-pane-row", 0usize)).visible());
        assert!(window.find(("chats-pane-row", 1usize)).visible());
        assert!(window.find(("chats-pane-preview", 0usize)).visible());
        assert!(window.find(("chats-pane-bot", 0usize)).visible());
        assert!(window.find(("chats-pane-bot", 1usize)).visible());
    });

    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| v.pick_pane_content(id, window, cx))
    })
    .unwrap();
    ui(cx, window, |_, _| {});
    let (_, pick) = cx.update(|cx| view.read(cx).pane_pick.clone().expect("無いどこで"));
    assert_eq!(
        cx.update(|cx| pick.read(cx).selected(cx).map(|c| c.target)),
        Some(Target::Chats)
    );
    drop(pick);
    cx.simulate_keystrokes(window, "escape");
    ui(cx, window, |_, _| {});
    assert!(cx.update(|cx| view.read(cx).pane_is_chats(id, cx)));

    ui(cx, window, |window, cx| {
        window.click(("chats-pane-row", 1usize), cx)
    });
    assert_eq!(read(cx, |s| s.chat_id().to_owned()), older);
    assert_eq!(read(cx, |s| s.bot.clone()), Some(first.id.clone()));

    let talk = cx
        .update_window(window, |_, window, cx| {
            view.update(cx, |v, cx| {
                let talk = v.split_pane(Dir::Down, window, cx);
                v.pane_pick = None;
                v.put_bot_in_pane(talk, &helper.id, window, cx);
                talk
            })
        })
        .unwrap();
    ui(cx, window, |_, _| {});
    let shown = cx.update(|cx| {
        view.read(cx).children[&talk]
            .read(cx)
            .bot_pane
            .as_ref()
            .map(|p| p.read(cx).pane_chat(cx))
    });
    assert_eq!(shown.as_deref(), Some(newer.as_str()));
    let talk_pane = cx
        .update(|cx| view.read(cx).children[&talk].read(cx).bot_pane.clone())
        .expect("感じがあった");
    cx.update(|cx| talk_pane.update(cx, |p, _| p.settings_open = true));
    cx.update(|cx| view.update(cx, |v, cx| v.focus_pane(id, cx)));
    ui(cx, window, |window, cx| {
        window.click(("chats-pane-row", 0usize), cx)
    });
    assert_eq!(cx.update(|cx| view.read(cx).layout.focus()), talk);
    assert!(!cx.update(|cx| talk_pane.read(cx).settings_open));
    drop(talk_pane);
    cx.update(|cx| view.update(cx, |v, cx| v.focus_pane(id, cx)));
    ui(cx, window, |window, cx| {
        window.click(("chats-pane-bot", 1usize), cx)
    });
    assert_eq!(cx.update(|cx| view.read(cx).layout.focus()), talk);
    assert_eq!(read(cx, |s| s.chat_id().to_owned()), older);

    let main_pane = cx
        .update_window(window, |_, window, cx| {
            view.update(cx, |v, cx| {
                let pane = v.split_pane(Dir::Down, window, cx);
                v.pane_pick = None;
                v.put_bot_in_pane(pane, &first.id, window, cx);
                pane
            })
        })
        .unwrap();
    ui(cx, window, |_, _| {});
    let held = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            view.read(cx).children[&main_pane]
                .read(cx)
                .bot_pane
                .as_ref()
                .map(|p| p.read(cx).pane_chat(cx))
        })
    };
    let before = held(cx);
    assert_ne!(before.as_deref(), Some(older.as_str()));
    cx.update(|cx| view.update(cx, |v, cx| v.focus_pane(id, cx)));
    ui(cx, window, |window, cx| {
        window.click(("chats-pane-row", 1usize), cx)
    });
    assert_eq!(held(cx), before);
    assert_eq!(read(cx, |s| s.chat_id().to_owned()), older);
    assert!(cx.update(|cx| view.read(cx).ai_open));
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| v.close_pane(main_pane, window, cx))
    })
    .unwrap();
    ui(cx, window, |_, _| {});

    let saved = cx.update(|cx| view.read(cx).session_state(cx));
    assert!(!saved.chats);
    let chats: Vec<(u32, bool)> = saved.panes.iter().map(|(p, s)| (*p, s.chats)).collect();
    assert_eq!(chats, [(id, true), (talk, false)]);
    let text = serde_json::to_string(&saved).unwrap();
    let reread: malakt_mahoz::session::WindowState = serde_json::from_str(&text).unwrap();
    assert_eq!(reread, saved);
    let old: malakt_mahoz::session::WindowState =
        serde_json::from_str(r#"{"nav":"all","term":false}"#).unwrap();
    assert!(!old.chats);
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| v.apply_pane_layout("0@0", window, cx))
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| v.restore_session(&saved, window, cx))
    })
    .unwrap();
    ui(cx, window, |_, _| {});
    assert!(cx.update(|cx| view.read(cx).pane_is_chats(id, cx)));
    assert!(cx.update(|cx| !view.read(cx).pane_is_chats(talk, cx)));
    assert_eq!(
        cx.update(|cx| view.read(cx).session_state(cx).panes),
        saved.panes
    );

    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.focus_pane(id, cx);
            v.go(Nav::All, cx);
        })
    });
    cx.run_until_parked();
    assert!(cx.update(|cx| !view.read(cx).pane_is_chats(id, cx)));
    assert_eq!(
        cx.update(|cx| view.read(cx).children[&id].read(cx).nav.clone()),
        Nav::All
    );
}

#[gpui_kit::test]
fn the_chat_list_in_the_bots_window_talks_to_a_bot(cx: &mut TestAppContext) {
    use malakt_core::panes::Dir;
    use malakt_mahoz::PaneMode;
    let mut store = Store::open_in_memory().unwrap();
    let helper = store.create_ai_bot("たば", "").unwrap();
    let world = start_with(cx, store);
    world.keys.set(Provider::Claude, "sk-ant-1").unwrap();
    let window = cx.update(|cx| malakt_mahoz::open_ai_window(PaneMode::ChatWindow, cx).unwrap());
    ui(cx, window, |_, _| {});
    let chat: Entity<AiPane> = cx
        .update_window(window, |_, window, cx| {
            malakt_mahoz::window_pane(window, cx).expect("AI bot のウィンドウ")
        })
        .unwrap();
    let panes = cx
        .update_window(window, |_, window, cx| {
            chat.update(cx, |c, cx| c.window_panes(window, cx))
        })
        .unwrap();
    let list = cx
        .update_window(window, |_, window, cx| {
            panes.update(cx, |p, cx| {
                let id = p.split_pane(Dir::Right, window, cx);
                p.pane_pick = None;
                p.put_chats_in_pane(id, window, cx);
                id
            })
        })
        .unwrap();
    ui(cx, window, |_, _| {});
    assert!(cx.update(|cx| panes.read(cx).pane_is_chats(list, cx)));
    assert_ne!(read(cx, |s| s.bot.clone()), Some(helper.id.clone()));
    ui(cx, window, |window, cx| {
        window.click(("chats-pane-bot", 1usize), cx)
    });
    assert_eq!(read(cx, |s| s.bot.clone()), Some(helper.id.clone()));
    let primary = cx.update(|cx| panes.read(cx).primary);
    assert_eq!(cx.update(|cx| panes.read(cx).layout.focus()), primary);
}

fn start_child(a: &mut TestAppContext, b: &mut TestAppContext) -> World {
    let ((to_child, parent_in), (to_parent, child_in)) = malakt_mahoz::ipc::wire::pair();
    let me = a.update(|cx| malakt_mahoz::ipc::add_child(to_child, parent_in, cx));
    b.update(|cx| malakt_mahoz::ipc::attach_parent(to_parent, child_in, me, |_| {}, cx));
    let world = start(b);
    pump(a, b);
    world
}

fn pump(a: &mut TestAppContext, b: &mut TestAppContext) {
    for _ in 0..4 {
        a.run_until_parked();
        b.run_until_parked();
    }
}

fn wait_both(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
    what: &str,
    f: impl Fn(&Session) -> bool,
) {
    wait(a, what, f);
    pump(a, b);
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_mirror_shell_keeps_up_with_long_output(a: &mut TestAppContext, b: &mut TestAppContext) {
    let _world = start(a);
    let _child = start_child(a, b);
    let owner = session(a);
    a.update(|cx| owner.update(cx, |s, cx| s.put_shell(ShellPlace::Docked, None, cx)));
    pump(a, b);
    let shown = |cx: &mut TestAppContext| {
        read(cx, |s| {
            let texts: Vec<String> = s.shell.iter().map(|l| l.text.to_string()).collect();
            (s.shell_dropped, texts)
        })
    };
    let ran =
        a.update(|cx| owner.update(cx, |s, cx| s.run_user_command("seq 1 9000; sleep 2", cx)));
    assert!(ran);
    wait_both(a, b, "名前はまだ無いどこ", |s| {
        s.command_running() && s.shell.iter().any(|l| l.text == "9000")
    });
    let (dropped, texts) = shown(a);
    assert!(dropped > 0, "う話であるしかしその");
    assert_eq!(shown(b), (dropped, texts), "という考もなかったから別段");
    wait_both(a, b, "あとで聞くとそれは", |s| {
        !s.command_running()
    });
    assert_eq!(shown(b), shown(a), "かしその当時は何と");
}

#[gpui_kit::test]
fn a_mirror_chat_shows_the_owner_chat_and_sends_through_it(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    let world = start(a);
    world.keys.set(Provider::Claude, "k").unwrap();
    let _child = start_child(a, b);
    assert!(read(b, |s| s.is_mirror()));
    assert!(!read(a, |s| s.is_mirror()));
    world.reply(text_reply("ぷうわ 200 した所。"));
    let mirror = session(b);
    let sent = b.update(|cx| {
        mirror.update(cx, |s, cx| {
            s.send("感じがあった？", "タスクの一覧".into(), cx)
        })
    });
    assert!(sent, "吾輩はここで、がつかぬ何でも薄暗いじめ");
    pump(a, b);
    wait_both(a, b, "かしその当", |s| !s.busy && s.items.len() >= 2);
    assert_eq!(world.sent().len(), 1, "bot ったから別段恐ろしい");
    let owner_items = read(a, |s| s.items.clone());
    assert_eq!(read(b, |s| s.items.clone()), owner_items);
    assert_eq!(
        owner_items.last(),
        Some(&Item::Assistant("ぷうわ 200 した所。".into()))
    );
    assert!(!read(b, |s| s.busy));
    b.update(|cx| mirror.update(cx, |s, cx| s.set_widths(500., 420., cx)));
    pump(a, b);
    assert_eq!(read(a, |s| (s.chat_width, s.shell_width)), (500., 420.));
    assert_eq!(read(b, |s| (s.chat_width, s.shell_width)), (500., 420.));
    let sent = b.update(|cx| mirror.update(cx, |s, cx| s.send("  ", String::new(), cx)));
    assert!(!sent);
}

#[gpui_kit::test]
fn a_mirror_gets_the_reply_while_it_is_written(a: &mut TestAppContext, b: &mut TestAppContext) {
    let world = start(a);
    world.keys.set(Provider::Claude, "k").unwrap();
    let _child = start_child(a, b);
    let mirror = session(b);
    let streamed: std::rc::Rc<std::cell::RefCell<Vec<String>>> = Default::default();
    let _watch = b.update(|cx| {
        let streamed = streamed.clone();
        cx.subscribe(&mirror, move |s, _: &ai::TextChanged, cx| {
            if let Some(text) = s.read(cx).streaming.clone() {
                streamed.borrow_mut().push(text);
            }
        })
    });
    world.reply(text_reply("じめじめした所でニャ。"));
    b.update(|cx| mirror.update(cx, |s, cx| s.send("載せら", String::new(), cx)));
    pump(a, b);
    wait_both(a, b, "かしその当", |s| !s.busy && s.items.len() >= 2);
    let streamed = streamed.borrow();
    assert!(!streamed.is_empty(), "々我々を捕えて煮、かフワフワし");
    assert!(
        streamed.windows(2).all(|w| w[1].starts_with(w[0].as_str())),
        "かったから別段恐ろしいとも: {streamed:?}"
    );
    assert_eq!(
        read(b, |s| s.items.last().cloned()),
        Some(Item::Assistant("じめじめした所でニャ。".into()))
    );
}

#[gpui_kit::test]
fn a_mirror_pane_chat_is_made_by_the_owner(a: &mut TestAppContext, b: &mut TestAppContext) {
    let world = start(a);
    world.keys.set(Provider::Claude, "k").unwrap();
    let _child = start_child(a, b);
    let bot = a.update(|cx| {
        db::shared(cx)
            .read(cx)
            .store
            .ai_bot_or_main(None)
            .map(|b| b.id)
            .unwrap()
    });
    let mirror = session(b);
    let guest = b.update(|cx| mirror.update(cx, |s, cx| s.new_guest(&bot, cx)));
    pump(a, b);
    assert_eq!(read(a, |s| s.guests.len()), 1, "に載せられてぷうわりと浮い");
    assert_eq!(read(b, |s| s.guests.len()), 1);
    assert!(b.update(|cx| mirror.read(cx).holds_guest(&guest)));
    world.reply(text_reply("あとで聞くとそれは。"));
    let sent = b.update(|cx| guest.update(cx, |g, cx| g.send("泣いていた", String::new(), cx)));
    assert!(sent);
    pump(a, b);
    let owner_guest = a.update(|cx| ai::shared(cx).read(cx).guests[0].session.clone());
    for _ in 0..1500 {
        pump(a, b);
        if a.update(|cx| !owner_guest.read(cx).busy && owner_guest.read(cx).items.len() >= 2) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    pump(a, b);
    let owner_items = a.update(|cx| owner_guest.read(cx).items.clone());
    assert_eq!(
        owner_items.last(),
        Some(&Item::Assistant("あとで聞くとそれは。".into()))
    );
    assert_eq!(b.update(|cx| guest.read(cx).items.clone()), owner_items);
    b.update(|cx| mirror.update(cx, |s, cx| s.release_guest(&guest, cx)));
    pump(a, b);
    assert_eq!(read(a, |s| s.guests.len()), 0);
    assert_eq!(read(b, |s| s.guests.len()), 0);
}

#[gpui_kit::test]
fn a_chat_in_another_process_window_works_like_the_main_one(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    let world = start(a);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (owner_window, owner_view) = open(a, wide());
    let _child = start_child(a, b);
    let (window, view) = open(b, wide());
    let pane = open_chat(b, window, &view);
    pump(a, b);
    assert!(read(a, |s| s.open), "りである吾輩は猫である名");
    world.reply(text_reply("会場は 3 がつか。"));
    say(b, window, &pane, "ている吾輩？");
    pump(a, b);
    wait_both(a, b, "かしその当", |s| !s.busy && s.items.len() >= 2);
    ui(b, window, |window, _| {
        assert!(window.find(("ai-assistant", 1usize)).visible());
    });
    let owner_pane = open_chat(a, owner_window, &owner_view);
    let _ = owner_pane;
    ui(a, owner_window, |window, _| {
        assert!(window.find(("ai-assistant", 1usize)).visible());
    });
    assert_eq!(read(b, |s| s.items.clone()), read(a, |s| s.items.clone()));
}

#[gpui_kit::test]
fn a_task_chip_in_a_bots_window_of_another_process_opens_the_task_in_the_main_window(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    let world = start_with(a, Store::open(&path).unwrap());
    world.keys.set(Provider::Claude, "k").unwrap();
    let (_main_window, view) = a.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    let task = new_task(a, "とも思わなかっ");
    world.reply(text_reply("う考もなかったから。"));
    wait(a, "AI と見当がつか", |s| {
        !s.busy && !s.runs.is_empty()
    });
    let ((to_child, parent_in), (to_parent, child_in)) = malakt_mahoz::ipc::wire::pair();
    let me = a.update(|cx| malakt_mahoz::ipc::add_child(to_child, parent_in, cx));
    b.update(|cx| malakt_mahoz::ipc::attach_parent(to_parent, child_in, me, |_| {}, cx));
    let _child = start_with(b, Store::open(&path).unwrap());
    pump(a, b);
    let bots = b
        .update(|cx| malakt_mahoz::open_ai_window(malakt_mahoz::PaneMode::ChatWindow, cx).unwrap());
    pump(a, b);

    world.reply(text_reply(&format!(
        "[会場のタスク](malakt-mahoz://task/{task}) のは時々我々を捕えて。"
    )));
    ui(b, bots, |window, cx| {
        window.click("ai-input", cx);
        window.input("たから別段恐ろし", cx);
        window.click("ai-send", cx);
    });
    pump(a, b);
    wait_both(a, b, "かしその当", |s| !s.busy && s.items.len() >= 2);
    ui(b, bots, |_, _| {});
    a.update(|cx| assert_eq!(view.read(cx).panel, None));

    ui(b, bots, |window, cx| {
        window.click(("task-chip", 0usize), cx)
    });
    pump(a, b);
    ui(b, bots, |_, _| {});
    let frame = frame_of(b, bots);
    a.update(|cx| assert_eq!(view.read(cx).panel.as_deref(), Some(task.as_str())));
    b.update(|cx| assert_eq!(frame.read(cx).panel, None));
}

fn comment_on_detail(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    view: &Entity<MainView>,
    text: &str,
) {
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.inputs
                .comment
                .update(cx, |s, cx| s.set_value(text.to_owned(), window, cx))
        })
    })
    .unwrap();
    ui(cx, window, |window, cx| window.click("comment-submit", cx));
}

#[gpui_kit::test]
fn a_comment_to_a_bot_is_its_instruction_and_it_answers_in_a_comment(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let helper = store.create_ai_bot("q7xk2mvp", "かったから").unwrap();
    store.create_person("Epjomkef", false).unwrap();
    let workspace = store.create_workspace(None, "に載").unwrap().id;
    let task = store
        .create_task(
            Some(&workspace),
            &malakt_core::TaskDraft {
                title: "浮いた時ばかり".into(),
                ..Default::default()
            },
        )
        .unwrap()
        .id;
    let world = start_with(cx, store);
    world.keys.set(Provider::Claude, "sk-ant-1").unwrap();
    session(cx).update(cx, |s, cx| s.set_track(false, cx));
    let (window, view) = open(cx, size(px(2000.), px(2400.)));
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
    let comments = |cx: &mut TestAppContext| {
        cx.update(|cx| db::shared(cx).read(cx).store.comments(&task).unwrap())
    };
    let notices = |cx: &mut TestAppContext| {
        cx.update(|cx| db::shared(cx).read(cx).store.notices(10).unwrap())
    };

    comment_on_detail_text(cx, window, &view, "@q7");
    let picks = cx.update(|cx| {
        view.read(cx)
            .mention_candidates(cx)
            .into_iter()
            .map(|p| p.name().to_owned())
            .collect::<Vec<_>>()
    });
    assert_eq!(picks, ["q7xk2mvp"]);
    ui(cx, window, |window, cx| {
        window.click(("mention", 0usize), cx)
    });
    let typed = cx.update(|cx| view.read(cx).inputs.comment.read(cx).value().to_string());
    assert_eq!(typed, "@q7xk2mvp ");

    world.reply(tool_reply(
        "c1",
        "add_comment",
        json!({"task_id": task, "body": "何という考、かフワフワした感じがあったばかりである吾輩は猫で。"}),
    ));
    world.reply(text_reply("えて煮て食うという話であるし。"));
    comment_on_detail(cx, window, &view, "@q7xk2mvp 々我々を捕えて煮て食うと");
    wait(cx, "う考もなかったから", |s| {
        s.parallel.len() == 1 && s.parallel[0].done
    });
    let sent = world.sent();
    assert_eq!(sent.len(), 2);
    let system = sent[0].2["system"][0]["text"].as_str().unwrap();
    assert!(system.contains("「q7xk2mvp」という名前"), "{system}");
    let first = sent[0].2["messages"][0]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        first.starts_with("タスクのコメントで、ユーザーがあなたに話しかけました"),
        "{first}"
    );
    assert!(first.contains(&format!("task_id: {task}")), "{first}");
    assert!(
        first.contains("[添えたタスク「浮いた時ばかり」]"),
        "{first}"
    );
    assert!(
        first.contains("[添えたコメント「@q7xk2mvp 々我々を捕えて煮て食うと」]"),
        "{first}"
    );
    assert!(!first.contains("NONE"), "{first}");
    let list = comments(cx);
    assert_eq!(list.len(), 2);
    assert_eq!(
        list[1].body,
        "何という考、かフワフワした感じがあったばかりである吾輩は猫で。"
    );
    cx.run_until_parked();
    assert_eq!(world.sent().len(), 2);
    let notes = notices(cx);
    assert_eq!(notes.len(), 1);
    assert_eq!(
        notes[0].headline(),
        "q7xk2mvp が「浮いた時ばかり」のコメントに答えました"
    );
    assert_eq!(notes[0].excerpt, "えて煮て食うという話であるし。");
    assert_eq!(notes[0].task_id.as_deref(), Some(task.as_str()));
    assert!(!notes[0].is_unread());
    assert!(read(cx, |s| s
        .parallel
        .iter()
        .all(|p| !Session::parallel_listed(p))));
    let chat = notes[0].chat_id.clone().unwrap();
    let title = read(cx, |s| {
        s.chats
            .iter()
            .find(|c| c.id == chat)
            .map(|c| (c.title.clone(), c.bot.clone()))
    });
    assert_eq!(
        title,
        Some((
            "q7xk2mvp: 「浮いた時ばかり」のコメント".into(),
            Some(helper.id.clone())
        ))
    );

    world.reply(text_reply("なかったただ彼、ったばかりである吾輩は猫であ。"));
    comment_on_detail(cx, window, &view, "q7xk2mvpさん、という考もなかったか");
    wait(cx, "でニャーニャー泣い", |s| {
        s.parallel.len() == 2 && s.parallel.iter().all(|p| p.done)
    });
    assert_eq!(world.sent().len(), 3);

    comment_on_detail(cx, window, &view, "@Epjomkef ニャー泣いていた事だ");
    comment_on_detail(cx, window, &view, "であった q7xk2mvp と");
    comment_on_detail(cx, window, &view, "かしその当時は何と");
    cx.run_until_parked();
    assert_eq!(world.sent().len(), 3);
    assert_eq!(read(cx, |s| s.parallel.len()), 2);
}

#[gpui_kit::test]
fn imported_comments_are_left_out_but_comments_written_around_an_import_go_to_the_bot(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("q7xk2mvp.zip");
    {
        let mut theirs = Store::open_in_memory().unwrap();
        theirs.create_ai_bot("q7xk2mvp", "かったから").unwrap();
        let workspace = theirs.create_workspace(None, "に載").unwrap().id;
        let task = theirs
            .create_task(
                Some(&workspace),
                &malakt_core::TaskDraft {
                    title: "浮いた時ばかり".into(),
                    ..Default::default()
                },
            )
            .unwrap()
            .id;
        theirs
            .add_comment(&task, None, "@q7xk2mvp 々我々を捕えて煮て食うと")
            .unwrap();
        malakt_core::archive::export_to_path(&theirs, &path).unwrap();
    }
    let world = start_with(cx, Store::open_in_memory().unwrap());
    world.keys.set(Provider::Claude, "sk-ant-1").unwrap();
    session(cx).update(cx, |s, cx| {
        s.set_track(false, cx);
        s.set_arrange(false, cx);
    });
    let (window, view) = open(cx, size(px(2000.), px(2400.)));
    cx.run_until_parked();

    cx.update(|cx| view.update(cx, |v, cx| v.import_from(&path, cx)));
    cx.run_until_parked();
    let task = cx.update(|cx| {
        let store = &db::shared(cx).read(cx).store;
        assert!(store
            .ai_bots()
            .unwrap()
            .iter()
            .any(|b| b.name == "q7xk2mvp"));
        store.all_tasks().unwrap()[0].id.clone()
    });
    assert!(world.sent().is_empty());
    assert!(read(cx, |s| s.parallel.is_empty()));

    ui(cx, window, |window, cx| window.click("nav-all", cx));
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
    world.reply(text_reply("えて煮て食うという話であるし。"));
    comment_on_detail(cx, window, &view, "@q7xk2mvp という考もなかったか");
    wait(cx, "でニャーニャー泣い", |s| {
        s.parallel.len() == 1 && s.parallel[0].done
    });
    assert_eq!(world.sent().len(), 1);
    let comments = cx.update(|cx| db::shared(cx).read(cx).store.comments(&task).unwrap());
    assert_eq!(comments.len(), 2);

    let tomorrow = malakt_core::now_ms() + 86_400_000;
    world.reply(text_reply("なかったただ彼、ったばかりである吾輩は猫であ。"));
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store
                .add_comment(&task, None, "@q7xk2mvp 何という考")
                .unwrap();
            db.store
                .import_batch(
                    None,
                    &malakt_core::intake::Batch {
                        source: malakt_core::intake::Source::Notion,
                        host: None,
                        items: vec![malakt_core::intake::Item {
                            key: "q7xk2mvp".into(),
                            title: "薄暗いじめ".into(),
                            comments: vec![malakt_core::intake::ItemComment {
                                author: String::new(),
                                body: "@q7xk2mvp というものを見".into(),
                                at: Some(tomorrow),
                            }],
                            ..Default::default()
                        }],
                    },
                )
                .unwrap();
            cx.notify();
        })
    });
    wait(cx, "何という考", |s| {
        s.parallel.len() == 2 && s.parallel.iter().all(|p| p.done)
    });
    cx.run_until_parked();
    let sent = world.sent();
    assert_eq!(sent.len(), 2);
    let first = sent[1].2["messages"][0]["content"][0]["text"].to_string();
    assert!(first.contains("何という考"), "{first}");

    world.reply(text_reply("は猫である名前はまだ無いどこで生。"));
    comment_on_detail(cx, window, &view, "@q7xk2mvp かしその当時は何と");
    wait(cx, "かしその当", |s| {
        s.parallel.len() == 3 && s.parallel.iter().all(|p| p.done)
    });
    assert_eq!(world.sent().len(), 3);
}

fn comment_on_detail_text(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    view: &Entity<MainView>,
    text: &str,
) {
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.inputs
                .comment
                .update(cx, |s, cx| s.set_value(text.to_owned(), window, cx))
        })
    })
    .unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_reply_after_a_bot_comment_goes_to_that_bot(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let helper = store.create_ai_bot("q7xk2mvp", "かったから").unwrap();
    let task = store
        .create_task(
            None,
            &malakt_core::TaskDraft {
                title: "浮いた時ばかり".into(),
                ..Default::default()
            },
        )
        .unwrap()
        .id;
    let world = start_with(cx, store);
    world.keys.set(Provider::Claude, "sk-ant-1").unwrap();
    session(cx).update(cx, |s, cx| s.set_track(false, cx));
    let (window, view) = open(cx, size(px(2000.), px(2400.)));
    ui(cx, window, |window, cx| window.click("nav-all", cx));
    ui(cx, window, |window, cx| window.click(("title", 0usize), cx));
    let comments = |cx: &mut TestAppContext| {
        cx.update(|cx| db::shared(cx).read(cx).store.comments(&task).unwrap())
    };
    let notices = |cx: &mut TestAppContext| {
        cx.update(|cx| db::shared(cx).read(cx).store.notices(10).unwrap().len())
    };
    let done =
        |n: usize| move |s: &Session| s.parallel.len() == n && s.parallel.iter().all(|p| p.done);

    world.reply(tool_reply(
        "c1",
        "add_comment",
        json!({"task_id": task, "body": "何という考、かフワフワした感じがあったばかりである吾輩は猫で。", "review": true}),
    ));
    world.reply(text_reply("という人間中で一。"));
    comment_on_detail(cx, window, &view, "@q7xk2mvp 々我々を捕えて煮て食うと");
    wait(cx, "う考もなかったから", done(1));
    let root = comments(cx)[1].clone();
    assert!(root.is_thread_root());
    assert_eq!(root.actor.bot_id(), Some(helper.id.as_str()));
    assert_eq!(notices(cx), 1);

    world.reply(text_reply("NONE"));
    comment_on_detail(cx, window, &view, "かしその当時は何と");
    wait(cx, "かしその当時は何", done(1));
    let sent = world.sent();
    assert_eq!(sent.len(), 3);
    let first = sent[2].2["messages"][0]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(first.contains("NONE とだけ答えてください"), "{first}");
    assert_eq!(notices(cx), 1);
    assert_eq!(read(cx, |s| s.chats.len()), 1);
    assert_eq!(comments(cx).len(), 3);

    world.reply(tool_reply("d1", "delete_task", json!({"id": task})));
    world.reply(tool_reply(
        "c2",
        "add_comment",
        json!({"task_id": task, "body": "かとんと見当", "reply_to": root.id}),
    ));
    world.reply(text_reply("は猫である名前はまだ無いどこで生。"));
    let root_id = root.id.clone();
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| v.start_reply(&root_id, window, cx))
    })
    .unwrap();
    comment_on_detail(cx, window, &view, "この書生というのは時々我");
    wait(cx, "この書生という", |s| s.parallel.len() == 2);
    let worker = read(cx, |s| s.parallel[1].session.clone());
    cx.run_until_parked();
    assert!(cx.update(|cx| worker.read(cx).pending.is_some()));
    let answering = |cx: &mut TestAppContext| {
        read(cx, |s| {
            s.answering(&task)
                .into_iter()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(answering(cx), ["q7xk2mvp"]);
    worker.update(cx, |w, cx| w.answer(malakt_mahoz::ai::Decision::Deny, cx));
    wait(cx, "かとんと見当がつかぬ", done(2));
    assert!(answering(cx).is_empty());
    let first = world.sent()[3].2["messages"][0]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(first.contains(&format!("reply_to: {}", root.id)), "{first}");
    assert!(!first.contains("NONE"), "{first}");
    let list = comments(cx);
    assert_eq!(list.len(), 5);
    assert_eq!(list[4].reply_to.as_deref(), Some(root.id.as_str()));
    assert_eq!(notices(cx), 2);
}

#[gpui_kit::test]
fn searching_in_one_chats_pane_leaves_the_other_pane(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let helper = store.create_ai_bot("q7xk2mvp", "").unwrap();
    let world = start_with(cx, store);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    world.reply(text_reply("も思わなか"));
    say(cx, window, &pane, "種族であった");
    wait(cx, "種族であった", |s| !s.busy && s.chats.len() == 1);
    let older = read(cx, |s| s.chat_id().to_owned());
    session(cx).update(cx, |s, cx| s.set_bot(&helper.id, cx));
    world.reply(text_reply("間中で一番"));
    say(cx, window, &pane, "w3n8c5rd");
    wait(cx, "w3n8c5rd", |s| !s.busy && s.chats.len() == 2);
    let newer = read(cx, |s| s.chat_id().to_owned());

    let (left, right) = cx
        .update_window(window, |_, window, cx| {
            view.update(cx, |v, cx| {
                let left = v.split_pane(malakt_core::panes::Dir::Right, window, cx);
                v.put_chats_in_pane(left, window, cx);
                let right = v.split_pane(malakt_core::panes::Dir::Right, window, cx);
                v.put_chats_in_pane(right, window, cx);
                v.pane_pick = None;
                (left, right)
            })
        })
        .unwrap();
    ui(cx, window, |_, _| {});
    let list = |cx: &mut TestAppContext, id| {
        cx.update(|cx| {
            view.read(cx).children[&id]
                .read(cx)
                .chats_pane
                .clone()
                .expect("会話の一覧")
        })
    };
    let (left_list, right_list) = (list(cx, left), list(cx, right));
    assert_ne!(left_list, right_list);

    ui(cx, window, |window, cx| {
        window
            .within(("pane", right as usize))
            .click("chats-pane-search", cx);
        window.input("w3n8c5rd", cx);
    });
    assert_eq!(cx.update(|cx| right_list.read(cx).query(cx)), "w3n8c5rd");
    assert_eq!(cx.update(|cx| left_list.read(cx).query(cx)), "");
    assert_eq!(
        cx.update(|cx| right_list.read(cx).shown_chats(cx)),
        std::slice::from_ref(&newer)
    );
    assert_eq!(
        cx.update(|cx| left_list.read(cx).shown_chats(cx)),
        [newer, older]
    );
}

fn schedule_shown_open(cx: &mut TestAppContext, window: AnyWindowHandle) -> bool {
    let mut open = false;
    ui(cx, window, |window, _| {
        open = window.try_find("schedule-title").is_some()
    });
    open
}

#[gpui_kit::test]
fn a_schedule_is_folded_edited_from_its_menus_and_deleted(cx: &mut TestAppContext) {
    use malakt_core::timing::{EndBasis, StartBasis};
    start(cx);
    let (workspace, other, person, parent) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let w = db.store.create_workspace(None, "k3vz8qwn").unwrap();
            let o = db.store.create_workspace(None, "x7rb2mtd").unwrap();
            let p = db.store.create_person("f5nq9cye", false).unwrap();
            let draft = TaskDraft {
                title: "j2wp6hsa".into(),
                ..Default::default()
            };
            let t = db.store.create_task(Some(&w.id), &draft).unwrap();
            cx.notify();
            (w.id, o.id, p, t)
        })
    });
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.open_workspace_schedules(&workspace, window, cx)
        })
    });
    ui(cx, window, |window, cx| window.click("schedule-add", cx));
    cx.run_until_parked();
    assert!(schedule_shown_open(cx, window));
    let made = |cx: &mut TestAppContext| schedules_in(cx, Some(&workspace)).remove(0);

    ui(cx, window, |window, cx| window.press("escape", cx));
    assert!(!schedule_shown_open(cx, window));
    ui(cx, window, |window, cx| {
        window.click(("schedule", 0usize), cx)
    });
    assert!(schedule_shown_open(cx, window));

    let daily = malakt_core::repeat::Rule::daily("2026-01-01").label();
    ui(cx, window, |window, cx| window.click("schedule-rule", cx));
    pick_item(cx, window, &daily);
    let rule = made(cx).rule;
    assert_eq!((rule.unit, rule.every), (malakt_core::repeat::Unit::Day, 1));

    ui(cx, window, |window, cx| {
        window.click("schedule-assignees", cx)
    });
    pick_item(cx, window, "f5nq9cye");
    assert_eq!(made(cx).assignee_ids, vec![person.id.clone()]);

    ui(cx, window, |window, cx| window.click("schedule-due", cx));
    pick_item(cx, window, "翌日");
    assert_eq!(made(cx).due_days, Some(1));
    let base = cx.update(|cx| {
        db::shared(cx)
            .read(cx)
            .store
            .due_alert_standard()
            .unwrap()
            .date
    });
    let value = malakt_core::alert::DATE_CHOICES
        .into_iter()
        .find(|v| !base.contains(v))
        .unwrap();
    ui(cx, window, |window, cx| window.click("schedule-alerts", cx));
    pick_item(cx, window, &malakt_core::alert::date_label(value));
    let mut wanted = base.clone();
    wanted.push(value);
    assert_eq!(made(cx).task.alerts_date, Some(wanted));

    ui(cx, window, |window, cx| {
        window.click("schedule-time-basis", cx)
    });
    pick_item(cx, window, StartBasis::InProcess.label());
    assert_eq!(
        made(cx).task.time_basis.map(|b| b.start),
        Some(StartBasis::InProcess)
    );
    ui(cx, window, |window, cx| {
        window.click("schedule-time-basis", cx)
    });
    pick_item(cx, window, EndBasis::PrMerged.label());
    let basis = made(cx).task.time_basis.unwrap();
    assert_eq!(
        (basis.start, basis.end),
        (StartBasis::InProcess, EndBasis::PrMerged)
    );

    ui(cx, window, |window, cx| {
        window.click("schedule-estimate", cx)
    });
    ui(cx, window, |window, cx| window.input("90分", cx));
    ui(cx, window, |window, cx| window.press("enter", cx));
    let estimate = made(cx).task.estimate.expect("予想工数が入る");
    assert_eq!(estimate.total_minutes(), 90);

    ui(cx, window, |window, cx| {
        window.click("schedule-category-input", cx)
    });
    ui(cx, window, |window, cx| window.input("獰悪", cx));
    ui(cx, window, |window, cx| window.press("enter", cx));
    ui(cx, window, |window, cx| window.input("何と", cx));
    ui(cx, window, |window, cx| window.press("enter", cx));
    assert_eq!(
        made(cx).task.categories,
        Some(vec!["何と".to_owned(), "獰悪".to_owned()])
    );
    ui(cx, window, |window, cx| {
        window.click(("schedule-cat-remove", 0usize), cx)
    });
    assert_eq!(made(cx).task.categories, Some(vec!["獰悪".to_owned()]));
    ui(cx, window, |window, cx| {
        window.click("schedule-cat-reset", cx)
    });
    assert_eq!(made(cx).task.categories, None);

    ui(cx, window, |window, cx| window.click("schedule-parent", cx));
    pick_item(cx, window, "j2wp6hsa");
    assert_eq!(made(cx).task.parent_id.as_deref(), Some(parent.id.as_str()));
    ui(cx, window, |window, cx| window.click("schedule-parent", cx));
    pick_item(cx, window, "なし");
    assert_eq!(made(cx).task.parent_id, None);

    ui(cx, window, |window, cx| {
        window.click(("schedule-fold", 0usize), cx)
    });
    assert!(!schedule_shown_open(cx, window));

    ui(cx, window, |window, cx| window.click("schedules-scope", cx));
    pick_item(cx, window, "x7rb2mtd");
    ui(cx, window, |window, _| {
        assert!(window.try_find(("schedule", 0usize)).is_none())
    });
    ui(cx, window, |window, cx| window.click("schedule-add", cx));
    cx.run_until_parked();
    assert_eq!(schedules_in(cx, Some(&other)).len(), 1);
    assert_eq!(schedules_in(cx, Some(&workspace)).len(), 1);

    ui(cx, window, |window, cx| window.click("schedules-scope", cx));
    pick_item(cx, window, "k3vz8qwn");
    ui(cx, window, |window, cx| {
        window.click(("schedule-delete", 0usize), cx)
    });
    assert!(schedules_in(cx, Some(&workspace)).is_empty());
    assert_eq!(schedules_in(cx, Some(&other)).len(), 1);
}

fn pick_menu_item(cx: &mut TestAppContext, window: AnyWindowHandle, label: &str) {
    use gpui_kit::test::TestEventExt;
    use gpui_kit::MouseButton;
    ui(cx, window, |window, cx| {
        let found: Vec<_> = window
            .find_all_by_label(label)
            .into_iter()
            .filter(|e| format!("{:?}", e.path()).contains("popup-menu"))
            .collect();
        assert_eq!(found.len(), 1, "{label}");
        let center = found[0].bounds().center();
        window.pointer_move(center, None, cx);
        window.pointer_down(center, MouseButton::Left, cx);
        window.pointer_up(center, MouseButton::Left, cx);
    });
}

fn routine_shown_open(cx: &mut TestAppContext, window: AnyWindowHandle) -> bool {
    let mut open = false;
    ui(cx, window, |window, _| {
        open = window.try_find("routine-name").is_some()
    });
    open
}

#[gpui_kit::test]
fn a_routine_is_folded_given_its_own_ai_and_deleted(cx: &mut TestAppContext) {
    start(cx);
    let (workspace, other) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let w = db.store.create_workspace(None, "v2kc9xhp").unwrap();
            let o = db.store.create_workspace(None, "n8ds4qtm").unwrap();
            cx.notify();
            (w.id, o.id)
        })
    });
    let routines = |cx: &mut TestAppContext, scope: &str| {
        cx.update(|cx| db::shared(cx).read(cx).store.routines(Some(scope)).unwrap())
    };
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.open_workspace_routines(&workspace, window, cx)
        })
    });
    ui(cx, window, |window, cx| window.click("routine-add", cx));
    cx.run_until_parked();
    ui(cx, window, |window, cx| window.press("escape", cx));
    ui(cx, window, |window, cx| window.click("routine-add", cx));
    cx.run_until_parked();
    assert_eq!(routines(cx, &workspace).len(), 2);
    ui(cx, window, |window, cx| window.press("escape", cx));
    assert!(!routine_shown_open(cx, window));

    ui(cx, window, |window, cx| {
        window.click(("routine-fold", 1usize), cx)
    });
    assert!(routine_shown_open(cx, window));
    let id = routines(cx, &workspace)[1].id.clone();

    ui(cx, window, |window, cx| window.click("routine-rule", cx));
    pick_item(
        cx,
        window,
        &malakt_core::repeat::Rule::daily("2026-01-01").label(),
    );
    let rule = routines(cx, &workspace)[1].rule.clone();
    assert_eq!((rule.unit, rule.every), (malakt_core::repeat::Unit::Day, 1));

    let choice = |cx: &mut TestAppContext| read(cx, |s| s.routine_choice(&id));
    assert_eq!(choice(cx), None);
    ui(cx, window, |window, cx| window.click("routine-service", cx));
    pick_menu_item(cx, window, Provider::Claude.label());
    assert_eq!(choice(cx).unwrap().provider, Provider::Claude.as_str());
    let model = Provider::Claude
        .models()
        .iter()
        .find(|m| **m != choice(cx).unwrap().model)
        .unwrap()
        .to_string();
    let label = read(cx, |s| s.model_label(&model)).to_string();
    ui(cx, window, |window, cx| window.click("routine-model", cx));
    pick_menu_item(cx, window, &label);
    assert_eq!(choice(cx).unwrap().model, model);
    ui(cx, window, |window, cx| window.click("routine-effort", cx));
    pick_menu_item(cx, window, Effort::Low.label());
    assert_eq!(choice(cx).unwrap().effort, Effort::Low);
    ui(cx, window, |window, cx| window.click("routine-service", cx));
    pick_menu_item(cx, window, "bot の AI");
    assert_eq!(choice(cx), None);

    ui(cx, window, |window, cx| {
        window.click(("routine-state", 1usize), cx)
    });
    pick_item(cx, window, "停止");
    ui(cx, window, |window, cx| {
        window.click(("routine-fold", 1usize), cx)
    });
    assert!(!routine_shown_open(cx, window));
    assert!(!routines(cx, &workspace)[1].enabled);

    ui(cx, window, |window, cx| {
        use gpui_kit::test::TestEventExt;
        let center = window.find(("routine", 0usize)).bounds().center();
        window.pointer_move(center, None, cx);
    });
    ui(cx, window, |window, cx| {
        window.click(("routine-delete", 0usize), cx)
    });
    let left = routines(cx, &workspace);
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].id, id);

    ui(cx, window, |window, cx| window.click("routines-scope", cx));
    pick_item(cx, window, "n8ds4qtm");
    ui(cx, window, |window, _| {
        assert!(window.try_find(("routine", 0usize)).is_none())
    });
    ui(cx, window, |window, cx| window.click("routine-add", cx));
    cx.run_until_parked();
    assert_eq!(routines(cx, &other).len(), 1);
    assert_eq!(routines(cx, &workspace).len(), 1);
}

fn reveal(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    scroller: &'static str,
    id: impl Into<gpui_kit::ElementId>,
) {
    let id: gpui_kit::ElementId = id.into();
    for _ in 0..40 {
        let mut seen = false;
        ui(cx, window, |window, _| {
            seen = window.try_find(id.clone()).is_some_and(|e| e.visible());
        });
        if seen {
            return;
        }
        ui(cx, window, |window, cx| {
            window.scroll(
                scroller,
                gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-120.))),
                cx,
            )
        });
    }
    panic!("{id:?} が見えるところまで送れません");
}

#[gpui_kit::test]
fn the_switches_in_ai_settings_turn_arrange_links_and_slack_on_and_off(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    open_settings(cx, window, &pane);
    let now = |cx: &mut TestAppContext| read(cx, |s| (s.arrange, s.browser_links, s.slack_browser));
    let (arrange, links, slack) = now(cx);

    reveal(cx, window, "ai-chat", "ai-arrange");
    ui(cx, window, |window, cx| window.click("ai-arrange", cx));
    assert_eq!(now(cx), (!arrange, links, slack));
    reveal(cx, window, "ai-chat", "ai-browser-links");
    ui(cx, window, |window, cx| {
        window.click("ai-browser-links", cx)
    });
    assert_eq!(now(cx), (!arrange, !links, slack));
    reveal(cx, window, "ai-chat", "ai-slack-browser");
    ui(cx, window, |window, cx| {
        window.click("ai-slack-browser", cx)
    });
    assert_eq!(now(cx), (!arrange, !links, !slack));
    ui(cx, window, |window, cx| window.click("ai-arrange", cx));
    assert_eq!(now(cx), (arrange, !links, !slack));
}

#[gpui_kit::test]
fn the_model_list_is_fetched_again_from_its_button(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "sk-ant-1").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    open_settings(cx, window, &pane);
    cx.run_until_parked();
    let asked = |world: &World| {
        world
            .fetched
            .lock()
            .unwrap()
            .iter()
            .filter(|u| u.starts_with("https://api.anthropic.com/v1/models"))
            .count()
    };
    reveal(cx, window, "ai-chat", "ai-model-open");
    ui(cx, window, |window, cx| window.click("ai-model-open", cx));
    cx.run_until_parked();
    let before = asked(&world);
    reveal(cx, window, "ai-chat", "ai-fetch-models");
    ui(cx, window, |window, cx| window.click("ai-fetch-models", cx));
    for _ in 0..500 {
        cx.run_until_parked();
        if asked(&world) > before {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(asked(&world), before + 1);
}

#[gpui_kit::test]
fn cursor_models_are_listed_from_its_api(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Cursor, "cur-1").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    open_settings(cx, window, &pane);
    pick_service(cx, window, Provider::Cursor);
    reveal(cx, window, "ai-chat", "ai-model-open");
    ui(cx, window, |window, cx| window.click("ai-model-open", cx));
    wait(cx, "Cursor のモデルの一覧", |s| !s.listed.is_empty());
    assert_eq!(
        read(cx, |s| s
            .listed
            .iter()
            .map(|m| m.to_string())
            .collect::<Vec<_>>()),
        ["h3nd8wzr", "q7xk2mvp"]
    );
    assert_eq!(read(cx, |s| s.error.clone()), None);
    assert_eq!(read(cx, |s| s.model_label("q7xk2mvp")), "Q7xk 2mvp");
    assert_eq!(read(cx, |s| s.model_label("h3nd8wzr")), "H3nd 8wzr");
    assert!(world
        .fetched
        .lock()
        .unwrap()
        .contains(&"https://api.cursor.com/v1/models".to_owned()));
}

fn cursor_chat(cx: &mut TestAppContext, store: Store) -> (World, AnyWindowHandle, Entity<AiPane>) {
    let world = start_with(cx, store);
    world.keys.set(Provider::Cursor, "cur-1").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    open_settings(cx, window, &pane);
    pick_service(cx, window, Provider::Cursor);
    wait(cx, "Cursor のモデルの一覧", |s| !s.listed.is_empty());
    (world, window, pane)
}

fn cursor_choice(cx: &mut TestAppContext, model: &str) -> (String, String) {
    read(cx, |s| {
        (
            malakt_ai::cursor::preset_key(&s.cursor_values(model)),
            s.cursor_cli_model(model),
        )
    })
}

#[gpui_kit::test]
fn cursor_effort_and_fast_are_picked_beside_the_model(cx: &mut TestAppContext) {
    let (_world, window, _pane) = cursor_chat(cx, Store::open_in_memory().unwrap());
    let shared = session(cx);
    cx.update(|cx| shared.update(cx, |s, cx| s.set_model("q7xk2mvp", cx)));
    assert_eq!(
        cursor_choice(cx, "q7xk2mvp"),
        ("effort=xhigh,fast=false".into(), "q7xk2mvp-xhigh".into())
    );
    assert_eq!(
        read(cx, |s| s
            .cursor_controls()
            .iter()
            .map(|c| c.label.clone())
            .collect::<Vec<_>>()),
        ["Effort", "Fast"]
    );

    ui(cx, window, |window, cx| {
        window.click(("ai-cursor-param", 16usize), cx)
    });
    assert_eq!(
        cursor_choice(cx, "q7xk2mvp"),
        (
            "effort=xhigh,fast=true".into(),
            "q7xk2mvp-xhigh-fast".into()
        )
    );
    ui(cx, window, |window, cx| {
        window.click("ai-settings-toggle", cx)
    });
    ui(cx, window, |window, cx| {
        assert!(window.find(("ai-pick-cursor-param", 0usize)).visible());
        assert!(window.find(("ai-pick-cursor-param", 1usize)).visible());
        window.click(("ai-pick-cursor-param", 0usize), cx);
    });
    ui(cx, window, |window, cx| {
        window.press("down", cx);
        window.press("enter", cx);
    });
    assert_eq!(
        cursor_choice(cx, "q7xk2mvp"),
        ("effort=low,fast=true".into(), "q7xk2mvp-low-fast".into())
    );
    let saved = cx.update(|cx| {
        db::shared(cx)
            .read(cx)
            .store
            .setting("ai.cursor_params")
            .unwrap()
    });
    assert_eq!(saved, Some(r#"{"q7xk2mvp":"effort=low,fast=true"}"#.into()));

    cx.update(|cx| shared.update(cx, |s, cx| s.set_model("h3nd8wzr", cx)));
    assert_eq!(
        cursor_choice(cx, "h3nd8wzr"),
        ("effort=high,fast=false".into(), "h3nd8wzr-high".into())
    );
    cx.update(|cx| shared.update(cx, |s, cx| s.set_cursor_param("fast", "true", cx)));
    assert_eq!(
        cursor_choice(cx, "h3nd8wzr"),
        (
            "effort=xhigh,fast=true".into(),
            "h3nd8wzr-xhigh-fast".into()
        )
    );
    assert_eq!(
        cursor_choice(cx, "q7xk2mvp"),
        ("effort=low,fast=true".into(), "q7xk2mvp-low-fast".into())
    );
}

#[gpui_kit::test]
fn saved_cursor_effort_and_fast_are_read_at_startup(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    store
        .set_setting(
            "ai.cursor_params",
            Some(r#"{"q7xk2mvp":"effort=low,fast=true"}"#),
        )
        .unwrap();
    store
        .set_setting("ai.model.cursor", Some("q7xk2mvp"))
        .unwrap();
    cursor_chat(cx, store);
    assert_eq!(read(cx, |s| s.model().to_owned()), "q7xk2mvp");
    assert_eq!(
        cursor_choice(cx, "q7xk2mvp"),
        ("effort=low,fast=true".into(), "q7xk2mvp-low-fast".into())
    );
}

#[gpui_kit::test]
fn a_saved_cursor_choice_is_sent_even_before_the_model_list_arrives(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    store
        .set_setting(
            "ai.cursor_params",
            Some(r#"{"q7xk2mvp":"effort=low,fast=true"}"#),
        )
        .unwrap();
    store
        .set_setting("ai.model.cursor", Some("q7xk2mvp"))
        .unwrap();
    let world = start_with(cx, store);
    world.keys.set(Provider::Cursor, "cur-1").unwrap();
    *world.cursor_fails.lock().unwrap() = 1;
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    open_settings(cx, window, &pane);
    pick_service(cx, window, Provider::Cursor);
    wait(cx, "Cursor のモデルの一覧の失敗", |s| {
        s.error.is_some()
    });
    assert_eq!(read(cx, |s| s.cursor_cli_model("q7xk2mvp")), "q7xk2mvp");
    say(cx, window, &pane, "吾輩は猫である");
    wait(cx, "Cursor の CLI の起動", |s| {
        s.shell.iter().any(|l| l.text.contains("agent -p"))
    });
    assert!(
        shell_texts(cx)
            .iter()
            .any(|l| l.contains("--model q7xk2mvp-low-fast")),
        "{:?}",
        shell_texts(cx)
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn cursor_replies_show_while_written_and_end_at_the_result_line(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let delta = |text: &str| {
        json!({"type": "assistant", "message": {"role": "assistant", "content": [{"type": "text", "text": text}]},
               "session_id": "q7xk2mvp", "timestamp_ms": 1})
    };
    let tool = |subtype: &str| json!({"type": "tool_call", "subtype": subtype, "call_id": "y9fz3wqd", "session_id": "q7xk2mvp"});
    let result = json!({"type": "result", "subtype": "success", "result": "名前はまだ無い。吾輩は猫である。", "session_id": "q7xk2mvp"});
    let script = format!(
        "#!/bin/sh\ncat > /dev/null\nsleep 1\necho '{}'\necho '{}'\necho '{}'\necho '{}'\nsleep 1\necho '{}'\necho '{}'\nsleep 60\n",
        delta("名前はまだ無い。"),
        tool("started"),
        tool("completed"),
        delta("吾輩は"),
        delta("猫である。"),
        result
    );
    let program = dir.path().join("cursor-agent");
    std::fs::write(&program, script).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = std::env::var("PATH").unwrap_or_default();
    std::env::set_var("PATH", format!("{}:{path}", dir.path().display()));
    let (_world, window, pane) = cursor_chat(cx, Store::open_in_memory().unwrap());
    let started = std::time::Instant::now();
    say(cx, window, &pane, "吾輩は猫である");
    wait(cx, "考え中の CLI", |s| {
        s.thinking_in_cli() && s.command_running() && s.streaming.is_none()
    });
    wait(cx, "書いている途中の返事", |s| {
        s.streaming.as_deref() == Some("吾輩は")
    });
    wait(cx, "返事", |s| !s.busy);
    assert!(started.elapsed() < Duration::from_secs(30));
    assert!(!read(cx, |s| s.thinking_in_cli()));
    let items = read(cx, |s| s.items.clone());
    assert_eq!(
        items.last().cloned(),
        Some(Item::Assistant("吾輩は猫である。".into()))
    );
    assert!(
        !items
            .iter()
            .any(|item| matches!(item, Item::Assistant(text) if text.contains("名前はまだ無い"))),
        "{items:?}"
    );
    assert!(shell_texts(cx)
        .iter()
        .any(|l| l.contains("cursor-agent -p --output-format stream-json")));
}

#[gpui_kit::test]
fn model_lists_and_choices_are_kept_across_a_restart(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    let world = start_with(a, Store::open(&path).unwrap());
    world.keys.set(Provider::Cursor, "cur-1").unwrap();
    world.keys.set(Provider::OpenCodeGo, "oc_sk_1").unwrap();
    let (window, view) = open(a, wide());
    let pane = open_chat(a, window, &view);
    open_settings(a, window, &pane);
    pick_service(a, window, Provider::Cursor);
    wait(a, "Cursor のモデルの一覧", |s| !s.listed.is_empty());
    let shared = session(a);
    a.update(|cx| {
        shared.update(cx, |s, cx| {
            s.set_model("q7xk2mvp", cx);
            s.set_cursor_param("fast", "true", cx);
        })
    });
    pick_service(a, window, Provider::OpenCodeGo);
    reveal(a, window, "ai-chat", "ai-model-open");
    ui(a, window, |window, cx| window.click("ai-model-open", cx));
    wait(a, "OpenCode Go の一覧", |s| s.listed_fresh);
    ui(a, window, |window, cx| window.click("ai-model-open", cx));
    ui(a, window, |window, cx| {
        window.click(("ai-effort", Effort::High as usize), cx)
    });
    let shown = |cx: &mut TestAppContext| {
        read(cx, |s| {
            (
                s.provider,
                s.model().to_owned(),
                s.listed.iter().map(|m| m.to_string()).collect::<Vec<_>>(),
                s.effort,
                Effort::ALL.map(|e| s.effort_allowed(e)),
            )
        })
    };
    let before = shown(a);
    assert_eq!(before.2, ["glm-5.3"]);
    assert_eq!(before.3, Effort::High);

    let again = start_with(b, Store::open(&path).unwrap());
    *again.lists_down.lock().unwrap() = true;
    again.keys.set(Provider::Cursor, "cur-1").unwrap();
    again.keys.set(Provider::OpenCodeGo, "oc_sk_1").unwrap();
    assert_eq!(shown(b), before);
    let restarted = session(b);
    b.update(|cx| restarted.update(cx, |s, cx| s.set_provider(Provider::Cursor, cx)));
    wait(b, "Cursor の一覧の失敗", |s| s.error.is_some());
    assert_eq!(
        read(b, |s| (
            s.model().to_owned(),
            s.listed.iter().map(|m| m.to_string()).collect::<Vec<_>>(),
            s.cursor_controls().len(),
            s.cursor_cli_model("q7xk2mvp"),
        )),
        (
            "q7xk2mvp".to_owned(),
            vec!["h3nd8wzr".to_owned(), "q7xk2mvp".to_owned()],
            2,
            "q7xk2mvp-xhigh-fast".to_owned()
        )
    );
}

#[gpui_kit::test]
fn a_found_local_server_is_picked_from_its_chip_and_searched_again(cx: &mut TestAppContext) {
    let world = start(cx);
    world.ollama();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    choose_local(cx, window, &pane);
    let local = session(cx);
    cx.update(|cx| local.update(cx, |s, cx| s.set_local_url("", cx)));
    cx.run_until_parked();

    ui(cx, window, |window, cx| {
        window.click(("ai-local-server", 0usize), cx)
    });
    assert_eq!(read(cx, |s| s.local_url.clone()), "http://127.0.0.1:11434");
    let probes = world.probed.lock().unwrap().len();
    ui(cx, window, |window, cx| window.click("ai-local-search", cx));
    wait(cx, "探し終える", |s| !s.local_searching);
    assert!(world.probed.lock().unwrap().len() > probes);
    assert_eq!(
        read(cx, |s| s.local_server.clone().map(|server| server.base)),
        Some("http://127.0.0.1:11434".to_owned())
    );
}

#[gpui_kit::test]
fn the_chats_pane_finds_by_bot_name_adds_a_bot_and_deletes_a_chat(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let helper = store.create_ai_bot("p3wk7dnx", "").unwrap();
    let world = start_with(cx, store);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    world.reply(text_reply("名前はまだ無い"));
    say(cx, window, &pane, "吾輩は猫である");
    wait(cx, "吾輩は猫である", |s| {
        !s.busy && s.chats.len() == 1
    });
    let older = read(cx, |s| s.chat_id().to_owned());
    session(cx).update(cx, |s, cx| s.set_bot(&helper.id, cx));
    world.reply(text_reply("見当がつかぬ"));
    say(cx, window, &pane, "どこで生れたか");
    wait(cx, "どこで生れたか", |s| {
        !s.busy && s.chats.len() == 2
    });
    let newer = read(cx, |s| s.chat_id().to_owned());

    let id = cx
        .update_window(window, |_, window, cx| {
            view.update(cx, |v, cx| {
                let id = v.split_pane(malakt_core::panes::Dir::Right, window, cx);
                v.put_chats_in_pane(id, window, cx);
                v.pane_pick = None;
                id
            })
        })
        .unwrap();
    ui(cx, window, |_, _| {});
    let list = cx.update(|cx| {
        view.read(cx).children[&id]
            .read(cx)
            .chats_pane
            .clone()
            .expect("薄暗いじめじめした所")
    });

    ui(cx, window, |window, cx| {
        window
            .within(("pane", id as usize))
            .click("chats-pane-search", cx);
        window.input("P3WK7", cx);
    });
    assert_eq!(
        cx.update(|cx| list.read(cx).shown_chats(cx)),
        std::slice::from_ref(&newer)
    );
    ui(cx, window, |window, cx| {
        window.press("secondary-a", cx);
        window.press("backspace", cx);
    });
    assert_eq!(
        cx.update(|cx| list.read(cx).shown_chats(cx)),
        [newer.clone(), older.clone()]
    );

    let bots_before = cx.update(|cx| db::shared(cx).read(cx).store.ai_bots().unwrap().len());
    ui(cx, window, |window, cx| {
        window
            .within(("pane", id as usize))
            .click("chats-pane-add-bot", cx)
    });
    let bots_now = cx.update(|cx| db::shared(cx).read(cx).store.ai_bots().unwrap().len());
    assert_eq!(bots_now, bots_before + 1);

    ui(cx, window, |window, cx| {
        use gpui_kit::test::TestEventExt;
        let center = window
            .within(("pane", id as usize))
            .find(("chats-pane-row", 1usize))
            .bounds()
            .center();
        window.pointer_move(center, None, cx);
    });
    ui(cx, window, |window, cx| {
        window
            .within(("pane", id as usize))
            .click(("chats-pane-delete", 1usize), cx)
    });
    let left: Vec<String> = read(cx, |s| s.chats.iter().map(|c| c.id.clone()).collect());
    assert!(!left.contains(&older), "{left:?}");
    assert_eq!(
        cx.update(|cx| list.read(cx).shown_chats(cx)),
        std::slice::from_ref(&newer)
    );
}

#[gpui_kit::test]
fn a_running_parallel_chat_is_stopped_from_its_row(cx: &mut TestAppContext) {
    let (world, window, pane) = busy_chat(cx);
    world.route("CONTINUE");
    say(cx, window, &pane, "書生という人間");
    wait(cx, "ニャーニャー泣いていた", |s| {
        s.queued.len() == 1
    });
    let ix = user_at(cx, "書生という人間").unwrap();
    let shared = session(cx);
    cx.update_window(window, |_, window, cx| {
        let rows =
            |window: &mut gpui_kit::Window| window.find_all(("ai-parallel-dismiss", 0usize)).len();
        window.render_frame(cx);
        window.click(("ai-waiting-parallel", ix), cx);
        window.render_frame(cx);
        assert_eq!(shared.read(cx).running_parallel(), 1);
        assert!(shared.read(cx).queued.is_empty());
        assert_eq!(rows(window), 1);
        window.click(("ai-parallel-dismiss", 0usize), cx);
        window.render_frame(cx);
        assert!(shared.read(cx).parallel.is_empty());
        assert_eq!(rows(window), 0);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(read(cx, |s| s.parallel.is_empty()));
}

#[gpui_kit::test]
fn the_whole_shell_is_copied_from_its_button(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    open_chat(cx, window, &view);
    open_shell(cx, window);
    type_line(cx, window, "echo q7xk2mvp");
    ui(cx, window, |window, cx| window.click("ai-shell-copy", cx));
    let copied = cx
        .update(|cx| cx.read_from_clipboard().and_then(|c| c.text()))
        .unwrap();
    assert_eq!(copied, shell_texts(cx).join("\n"));
    assert!(copied.ends_with("q7xk2mvp"), "{copied}");
    cx.executor().advance_clock(Duration::from_millis(1300));
    cx.run_until_parked();
    ui(cx, window, |window, cx| window.click("ai-shell-copy", cx));
    let again = cx
        .update(|cx| cx.read_from_clipboard().and_then(|c| c.text()))
        .unwrap();
    assert_eq!(again, copied);
}

#[gpui_kit::test]
fn an_added_service_comes_back_after_a_restart(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    store
        .set_setting(
            "ai.custom",
            Some(
                &json!([{"n": 2, "name": "q7xk2mvp", "url": "https://q7xk2mvp.example/v1/", "api": "claude"}])
                    .to_string(),
            ),
        )
        .unwrap();
    store.set_setting("ai.provider", Some("custom-2")).unwrap();
    start_with(cx, store);
    let (provider, listed) = read(cx, |s| (s.provider, s.providers()));
    assert_eq!(provider.as_str(), "custom-2");
    assert_eq!(provider.label(), "q7xk2mvp");
    let compat = provider.compat().unwrap();
    assert_eq!(compat.base, "https://q7xk2mvp.example/v1");
    assert_eq!(compat.shape, malakt_ai::provider::Shape::Claude);
    assert!(listed.iter().any(|p| p.as_str() == "custom-2"));
    let (window, view) = open(cx, wide());
    open_chat(cx, window, &view);
    ui(cx, window, |window, cx| {
        window.click("ai-pick-provider", cx)
    });
    let mut shown = 0;
    ui(cx, window, |window, _| {
        shown = window.find_all_by_label("q7xk2mvp").len();
    });
    assert!(shown > 0);
}

#[gpui_kit::test]
fn a_comment_attached_to_the_chat_is_taken_off_from_its_chip(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let task = store
        .create_task(
            None,
            &TaskDraft {
                title: "吾輩は猫である".into(),
                ..Default::default()
            },
        )
        .unwrap();
    let comment = store.add_comment(&task.id, None, "名前はまだ無い").unwrap();
    start_with(cx, store);
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    ui(cx, window, |_, cx| {
        pane.update(cx, |p, cx| {
            p.attach_comment(&comment.id, "名前はまだ無い".into(), cx)
        })
    });
    assert_eq!(
        read(cx, |s| s.attached_comments.clone()),
        vec![(comment.id.clone(), "名前はまだ無い".into())]
    );
    ui(cx, window, |window, cx| {
        use gpui_kit::test::TestEventExt;
        let center = window
            .find(("ai-attached-comment", 0usize))
            .bounds()
            .center();
        window.pointer_move(center, None, cx);
    });
    ui(cx, window, |window, cx| {
        window.click(("ai-attached-comment-remove", 0usize), cx)
    });
    assert!(read(cx, |s| s.attached_comments.is_empty()));
    ui(cx, window, |window, _| {
        assert!(window.try_find(("ai-attached-comment", 0usize)).is_none());
    });
}

#[gpui_kit::test]
fn a_schedules_people_roles_links_and_subtasks_are_changed(cx: &mut TestAppContext) {
    use malakt_core::Role;
    start(cx);
    let (workspace, other, first, second) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let w = db.store.create_workspace(None, "k3vz8qwn").unwrap();
            let o = db.store.create_workspace(None, "x7rb2mtd").unwrap();
            let a = db.store.create_person("f5nq9cye", false).unwrap();
            let b = db.store.create_person("r8tm4pzu", false).unwrap();
            cx.notify();
            (w.id, o.id, a.id, b.id)
        })
    });
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.open_workspace_schedules(&workspace, window, cx)
        })
    });
    ui(cx, window, |window, cx| window.click("schedule-add", cx));
    cx.run_until_parked();
    let made = |cx: &mut TestAppContext| schedules_in(cx, Some(&workspace)).remove(0);

    for name in ["f5nq9cye", "r8tm4pzu"] {
        ui(cx, window, |window, cx| {
            window.click("schedule-assignees", cx)
        });
        pick_item(cx, window, name);
    }
    assert_eq!(made(cx).assignee_ids, vec![first.clone(), second.clone()]);

    ui(cx, window, |window, cx| {
        window.click(("schedule-roles", 0usize), cx)
    });
    pick_item(
        cx,
        window,
        &format!("{}（{}）", Role::A.code(), Role::A.label()),
    );
    let roles = made(cx).roles_of(&first).unwrap();
    assert!(roles.contains(Role::A), "{roles:?}");

    ui(cx, window, |window, cx| {
        window.click("schedule-assignees", cx)
    });
    pick_item(cx, window, "r8tm4pzu");
    assert_eq!(made(cx).assignee_ids, vec![first.clone()]);

    ui(cx, window, |window, cx| window.click("schedule-links", cx));
    pick_item(cx, window, "x7rb2mtd");
    assert_eq!(
        made(cx).task.linked_workspace_ids,
        Some(vec![other.clone()])
    );
    ui(cx, window, |window, cx| window.click("schedule-links", cx));
    pick_item(cx, window, "ワークスペースの設定（なし）");
    assert_eq!(made(cx).task.linked_workspace_ids, None);

    reveal(cx, window, "appearance-scroll", "schedule-subtask-input");
    ui(cx, window, |window, cx| {
        window.click("schedule-subtask-input", cx)
    });
    for title in ["吾輩は猫である", "名前はまだ無い"] {
        ui(cx, window, |window, cx| window.input(title, cx));
        ui(cx, window, |window, cx| window.press("enter", cx));
    }
    assert_eq!(
        made(cx).task.subtasks,
        vec!["吾輩は猫である".to_owned(), "名前はまだ無い".to_owned()]
    );
    ui(cx, window, |window, cx| {
        use gpui_kit::test::TestEventExt;
        let center = window
            .find(("schedule-sub-remove", 0usize))
            .bounds()
            .center();
        window.pointer_move(center, None, cx);
    });
    ui(cx, window, |window, cx| {
        window.click(("schedule-sub-remove", 0usize), cx)
    });
    assert_eq!(made(cx).task.subtasks, vec!["名前はまだ無い".to_owned()]);

    ui(cx, window, |window, cx| window.click("schedule-add", cx));
    cx.run_until_parked();
    assert_eq!(schedules_in(cx, Some(&workspace)).len(), 2);
    ui(cx, window, |window, _| {
        assert!(window.find(("schedule", 0usize)).visible());
        assert!(window.find(("schedule", 1usize)).visible());
    });
}

#[gpui_kit::test]
fn the_reply_menu_copies_the_reply_and_the_message_menu_starts_an_edit(cx: &mut TestAppContext) {
    use gpui_kit::test::TestEventExt;
    use gpui_kit::{Modifiers, MouseButton, VisualTestContext};
    let _world = start(cx);
    let (window, view) = open(cx, wide());
    let _pane = open_chat(cx, window, &view);
    let session = session(cx);
    cx.update(|cx| {
        session.update(cx, |s, cx| {
            s.items.push(Item::User("吾輩は猫である".into()));
            s.items.push(Item::Assistant("名前はまだ無い".into()));
            cx.notify();
        })
    });
    ui(cx, window, |_, _| {});
    let right_click = |cx: &mut TestAppContext, id: (&'static str, usize)| {
        let mut at = None;
        ui(cx, window, |window, _| {
            at = Some(window.find(id).bounds().center())
        });
        let mut v = VisualTestContext::from_window(window, cx);
        v.simulate_mouse_down(at.unwrap(), MouseButton::Right, Modifiers::default());
        v.simulate_mouse_up(at.unwrap(), MouseButton::Right, Modifiers::default());
        v.run_until_parked();
    };
    let pick = |cx: &mut TestAppContext, label: &str| {
        ui(cx, window, |window, cx| {
            let center = window.find_by_label(label).bounds().center();
            window.pointer_move(center, None, cx);
            window.pointer_down(center, MouseButton::Left, cx);
            window.pointer_up(center, MouseButton::Left, cx);
        });
    };

    right_click(cx, ("ai-assistant", 1));
    pick(cx, "回答をコピー");
    assert_eq!(
        cx.update(|cx| cx.read_from_clipboard().and_then(|i| i.text()))
            .as_deref(),
        Some("名前はまだ無い")
    );

    right_click(cx, ("ai-user", 0));
    pick(cx, "編集");
    ui(cx, window, |window, _| {
        assert!(window.try_find(("ai-user-edit", 0usize)).is_some());
    });
    ui(cx, window, |window, cx| window.press("escape", cx));
    ui(cx, window, |window, _| {
        assert!(window.try_find(("ai-user-edit", 0usize)).is_none());
    });
    assert_eq!(
        read(cx, |s| s.items.clone()),
        vec![
            Item::User("吾輩は猫である".into()),
            Item::Assistant("名前はまだ無い".into())
        ]
    );
}

#[gpui_kit::test]
fn a_failed_run_is_run_again_from_the_tray(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let _pane = open_chat(cx, window, &view);
    world.fail("529 overloaded");
    new_task(cx, "吾輩は猫である");
    wait(cx, "名前はまだ無い", |s| {
        !s.busy && !s.runs.is_empty()
    });
    assert!(read(cx, |s| s.runs[0].error.is_some()));
    world.reply(text_reply("見当がつかぬ"));
    ui(cx, window, |window, cx| {
        window.click(("ai-failed-retry", 0usize), cx)
    });
    wait(cx, "どこで生れたか", |s| {
        !s.busy && s.runs.len() == 2
    });
    assert_eq!(read(cx, |s| s.runs[1].error.clone()), None);
    ui(cx, window, |window, _| {
        assert!(window.try_find(("ai-failed", 0usize)).is_none())
    });
}

#[gpui_kit::test]
fn the_agent_chip_menu_copies_the_resume_command_and_the_talk_menu_copies_the_reply(
    cx: &mut TestAppContext,
) {
    use gpui_kit::test::TestEventExt;
    use gpui_kit::{Modifiers, MouseButton, VisualTestContext};
    let _world = start(cx);
    let (window, view) = open(cx, wide());
    let _pane = open_chat(cx, window, &view);
    let session = session(cx);
    let run = malakt_core::AgentRun {
        cli: "claude".into(),
        id: "q7xk2mvp".into(),
        shell: "sh".into(),
        dir: std::env::temp_dir().to_string_lossy().into_owned(),
        inner: None,
    };
    cx.update(|cx| {
        session.update(cx, |s, cx| {
            s.agent_program = Some("claude".into());
            s.items.push(Item::User("吾輩は猫である".into()));
            s.items.push(Item::AgentTalk {
                run: run.clone(),
                prompt: "名前はまだ無い".into(),
                reply: "見当がつかぬ".into(),
            });
            cx.notify();
        })
    });
    ui(cx, window, |_, _| {});
    let right_click = |cx: &mut TestAppContext, id: gpui_kit::ElementId| {
        let mut at = None;
        ui(cx, window, |window, _| {
            at = Some(window.find(id).bounds().center())
        });
        let mut v = VisualTestContext::from_window(window, cx);
        v.simulate_mouse_down(at.unwrap(), MouseButton::Right, Modifiers::default());
        v.simulate_mouse_up(at.unwrap(), MouseButton::Right, Modifiers::default());
        v.run_until_parked();
    };
    let pick = |cx: &mut TestAppContext, label: &str| {
        ui(cx, window, |window, cx| {
            let center = window.find_by_label(label).bounds().center();
            window.pointer_move(center, None, cx);
            window.pointer_down(center, MouseButton::Left, cx);
            window.pointer_up(center, MouseButton::Left, cx);
        });
    };
    let clipboard =
        |cx: &mut TestAppContext| cx.update(|cx| cx.read_from_clipboard().and_then(|i| i.text()));

    right_click(cx, ("ai-talk-reply", 1usize).into());
    pick(cx, "返事をコピー");
    assert_eq!(clipboard(cx).as_deref(), Some("見当がつかぬ"));

    right_click(cx, ("ai-agent-row", 1usize).into());
    pick(cx, "再開のコマンドをコピー");
    assert_eq!(clipboard(cx).as_deref(), Some("claude --resume q7xk2mvp"));
}

#[gpui_kit::test]
fn the_model_picker_lists_local_models_with_what_they_can_do(cx: &mut TestAppContext) {
    let world = start(cx);
    world.ollama();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    choose_local(cx, window, &pane);
    ui(cx, window, |window, cx| {
        window.click("ai-settings-toggle", cx)
    });
    ui(cx, window, |window, cx| window.click("ai-pick-model", cx));
    let mut rows = 0;
    ui(cx, window, |window, _| {
        rows = (0..20usize)
            .filter(|ix| window.try_find(("ai-pick-row", *ix)).is_some())
            .count();
    });
    assert!(rows >= 2, "{rows}");
    ui(cx, window, |window, cx| window.press("down", cx));
    ui(cx, window, |window, cx| window.press("enter", cx));
    let model = read(cx, |s| s.model().to_owned());
    assert!(
        ["qwen3:8b", "gemma3:4b"].contains(&model.as_str()),
        "{model}"
    );
}

#[gpui_kit::test]
fn a_rule_changed_elsewhere_while_it_is_open_is_kept(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.open_appearance(window, cx);
            v.show_appearance_section(malakt_mahoz::state::CustomizeSection::AiRules, window, cx);
        })
    });
    ui(cx, window, |window, cx| window.click("ai-rule-add", cx));
    cx.run_until_parked();
    let id = rules_in(cx, None)[0].id.clone();
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store
                .update_ai_rule(
                    &id,
                    &malakt_core::rules::RulePatch {
                        name: Some("吾輩は猫である".into()),
                        body: Some("名前はまだ無い".into()),
                        ..Default::default()
                    },
                )
                .unwrap();
            cx.notify();
        })
    });
    ui(cx, window, |_, _| {});
    ui(cx, window, |window, cx| {
        window.click(("ai-rule-fold", 0usize), cx)
    });
    let rule = rules_in(cx, None).remove(0);
    assert_eq!(
        (rule.name.as_str(), rule.body.as_str()),
        ("吾輩は猫である", "名前はまだ無い")
    );
}

#[gpui_kit::test]
fn the_chat_list_in_the_bots_window_opens_chats_where_their_bot_is_and_adds_a_bot(
    cx: &mut TestAppContext,
) {
    use malakt_core::panes::Dir;
    use malakt_mahoz::PaneMode;
    let mut store = Store::open_in_memory().unwrap();
    let first = store.ai_bots().unwrap().remove(0).id;
    let helper = store.create_ai_bot("q7xk2mvp", "").unwrap();
    let world = start_with(cx, store);
    world.keys.set(Provider::Claude, "sk-ant-1").unwrap();
    let window = cx.update(|cx| malakt_mahoz::open_ai_window(PaneMode::ChatWindow, cx).unwrap());
    ui(cx, window, |_, _| {});
    let chat: Entity<AiPane> = cx
        .update_window(window, |_, window, cx| {
            malakt_mahoz::window_pane(window, cx).expect("AI bot のウィンドウ")
        })
        .unwrap();
    let panes = cx
        .update_window(window, |_, window, cx| {
            chat.update(cx, |c, cx| c.window_panes(window, cx))
        })
        .unwrap();
    let talk = |cx: &mut TestAppContext, text: &str, n: usize| {
        world.reply(text_reply("吾輩は猫である"));
        say(cx, window, &chat, text);
        wait(cx, "名前はまだ無い", |s| {
            !s.busy && s.chats.len() == n
        });
        let id = read(cx, |s| s.chat_id().to_owned());
        session(cx).update(cx, |s, cx| s.clear(cx));
        id
    };
    let older = talk(cx, "どこで", 1);
    let newer = talk(cx, "生れたか", 2);
    session(cx).update(cx, |s, cx| s.set_bot(&helper.id, cx));
    let helper_older = talk(cx, "とんと", 3);
    let helper_newer = talk(cx, "見当が", 4);
    session(cx).update(cx, |s, cx| {
        s.set_bot(&first, cx);
        s.open_chat(&newer, cx);
    });

    let (list, held) = cx
        .update_window(window, |_, window, cx| {
            panes.update(cx, |p, cx| {
                let list = p.split_pane(Dir::Right, window, cx);
                p.pane_pick = None;
                p.put_chats_in_pane(list, window, cx);
                let primary = p.primary;
                p.focus_pane(primary, cx);
                let held = p.split_pane(Dir::Down, window, cx);
                p.pane_pick = None;
                p.put_bot_in_pane(held, &helper.id, window, cx);
                (list, held)
            })
        })
        .unwrap();
    ui(cx, window, |_, _| {});
    let held_pane = cx
        .update(|cx| panes.read(cx).children[&held].read(cx).bot_pane.clone())
        .expect("q7xk2mvp の会話");
    cx.update(|cx| held_pane.update(cx, |p, cx| p.show_chat(&helper_newer, cx)));
    ui(cx, window, |_, _| {});
    let rows = cx.update(|cx| {
        panes.read(cx).children[&list]
            .read(cx)
            .chats_pane
            .clone()
            .expect("会話の一覧")
            .read(cx)
            .shown_chats(cx)
    });
    let row = |id: &str| rows.iter().position(|c| c == id).expect("一覧に出る");

    cx.update(|cx| panes.update(cx, |p, cx| p.focus_pane(list, cx)));
    ui(cx, window, |window, cx| {
        window.click(("chats-pane-row", row(&helper_older)), cx)
    });
    assert_eq!(
        cx.update(|cx| held_pane.read(cx).pane_chat(cx)),
        helper_older
    );
    assert_eq!(cx.update(|cx| panes.read(cx).layout.focus()), held);
    assert_eq!(read(cx, |s| s.chat_id().to_owned()), newer);

    cx.update(|cx| panes.update(cx, |p, cx| p.focus_pane(list, cx)));
    ui(cx, window, |window, cx| {
        window.click(("chats-pane-row", row(&older)), cx)
    });
    assert_eq!(read(cx, |s| s.chat_id().to_owned()), older);
    let primary = cx.update(|cx| panes.read(cx).primary);
    assert_eq!(cx.update(|cx| panes.read(cx).layout.focus()), primary);

    let before = cx
        .update(|cx| db::shared(cx).read(cx).store.ai_bots().unwrap())
        .len();
    cx.update(|cx| panes.update(cx, |p, cx| p.focus_pane(list, cx)));
    ui(cx, window, |window, cx| {
        window.click("chats-pane-add-bot", cx)
    });
    let bots = cx.update(|cx| db::shared(cx).read(cx).store.ai_bots().unwrap());
    assert_eq!(bots.len(), before + 1);
    let added = bots
        .iter()
        .find(|b| b.id != helper.id && b.id != first)
        .map(|b| b.id.clone());
    assert_eq!(read(cx, |s| s.bot.clone()), added);
    assert_eq!(cx.update(|cx| panes.read(cx).layout.focus()), primary);
}

#[gpui_kit::test]
fn a_task_left_alone_is_arranged_again_from_its_detail(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    *world.github.lock().unwrap() = "; exit 1".into();
    let task = new_task(cx, "https://github.com/q7xk2mvp/r/pull/7");
    wait(cx, "吾輩は猫である", |s| {
        !s.busy && !s.arrange_notes.is_empty()
    });
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_panel(&task, window, cx))
    });
    ui(cx, window, |window, _| {
        assert!(window.find("ai-note").visible())
    });
    world.github.lock().unwrap().clear();
    world.reply(tool_reply(
        "t1",
        "update_task",
        json!({"id": task, "title": "名前はまだ無い"}),
    ));
    world.reply(text_reply("どこで生れたか"));
    ui(cx, window, |window, cx| window.click("ai-note-retry", cx));
    wait(cx, "とんと見当がつかぬ", |s| {
        !s.busy && s.arrange_notes.is_empty()
    });
    assert_eq!(all_tasks(cx)[0].title, "名前はまだ無い");
    ui(cx, window, |window, _| {
        assert!(window.try_find("ai-note").is_none())
    });
}

#[gpui_kit::test]
fn the_bots_and_shell_windows_left_open_come_back_at_startup(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    store
        .set_setting(
            "ai.ui",
            Some(r#"{"v":2,"open":true,"chat":"window","shell":"window"}"#),
        )
        .unwrap();
    start_with(cx, store);
    let (window, view) = open(cx, wide());
    cx.run_until_parked();
    assert!(read(cx, |s| s.chat_window.is_some()));
    assert!(read(cx, |s| matches!(s.shell_place, ShellPlace::Window(_))));
    assert_eq!(cx.windows().len(), 3);

    for other in cx.windows().into_iter().filter(|w| *w != window) {
        cx.update_window(other, |_, window, _| window.remove_window())
            .unwrap();
    }
    cx.run_until_parked();
    let before = cx.update(|cx| view.read(cx).ai_open);
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.toggle_ai(window, cx))
    });
    assert!(read(cx, |s| s.chat_window.is_none()));
    assert_eq!(cx.update(|cx| view.read(cx).ai_open), !before);
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.reveal_shell(window, cx))
    });
    assert_eq!(read(cx, |s| s.shell_place), ShellPlace::Docked);
    ui(cx, window, |window, _| {
        assert!(window.find("ai-shell").visible())
    });
}

#[gpui_kit::test]
fn the_bots_window_splits_clears_its_notice_and_opens_settings_and_bots_by_key(
    cx: &mut TestAppContext,
) {
    use malakt_mahoz::state::Modal;
    use malakt_mahoz::PaneMode;
    start(cx);
    let window = cx.update(|cx| malakt_mahoz::open_ai_window(PaneMode::ChatWindow, cx).unwrap());
    ui(cx, window, |_, _| {});
    let view = cx.update(|cx| {
        window
            .downcast::<gpui_kit::base::Root>()
            .and_then(|root| root.read(cx).ok())
            .and_then(|root| root.view().clone().downcast::<MainView>().ok())
            .expect("ウィンドウの根")
    });
    let chat: Entity<AiPane> = cx
        .update_window(window, |_, window, cx| {
            malakt_mahoz::window_pane(window, cx).expect("AI bot のウィンドウ")
        })
        .unwrap();
    let panes = cx
        .update_window(window, |_, window, cx| {
            chat.update(cx, |c, cx| c.window_panes(window, cx))
        })
        .unwrap();

    ui(cx, window, |window, cx| window.click("pane-split", cx));
    assert_eq!(cx.update(|cx| panes.read(cx).layout.panes().len()), 2);

    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.notice = Some("吾輩は猫である".into());
            cx.notify();
        })
    });
    ui(cx, window, |window, cx| window.click("notice", cx));
    assert_eq!(cx.update(|cx| view.read(cx).notice.clone()), None);

    ui(cx, window, |window, cx| {
        let focus = view.read(cx).focus.clone();
        window.focus(&focus, cx);
    });
    cx.simulate_keystrokes(window, "secondary-,");
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Appearance));
    ui(cx, window, |window, cx| window.press("escape", cx));
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    ui(cx, window, |_, _| {});

    let before = cx.windows().len();
    assert!(read(cx, |s| s.chat_window.is_none()));
    cx.simulate_keystrokes(window, "secondary-j");
    cx.run_until_parked();
    assert!(read(cx, |s| s.chat_window.is_some()));
    assert_eq!(cx.windows().len(), before + 1);
    cx.simulate_keystrokes(window, "secondary-j");
    cx.run_until_parked();
    assert_eq!(cx.windows().len(), before + 1);
}

#[gpui_kit::test]
fn a_parallel_chat_whose_chat_was_deleted_opens_from_its_row(cx: &mut TestAppContext) {
    let (world, window, pane) = busy_chat(cx);
    world.route("CONTINUE");
    say(cx, window, &pane, "吾輩は猫である");
    wait(cx, "名前はまだ無い", |s| s.queued.len() == 1);
    let ix = user_at(cx, "吾輩は猫である").unwrap();
    let origin = read(cx, |s| s.chat_id().to_owned());
    world.reply(text_reply("どこで生れたか"));
    let shared = session(cx);
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click(("ai-waiting-parallel", ix), cx);
        shared.update(cx, |s, cx| s.delete_chat(&origin, cx));
    })
    .unwrap();
    wait(cx, "とんと見当がつかぬ", |s| {
        s.parallel.len() == 1 && s.parallel[0].done
    });
    let worker = read(cx, |s| s.parallel[0].session.clone());
    let chat = cx.update(|cx| worker.read(cx).chat_id().to_owned());
    assert!(!read(cx, |s| s.parallel[0].delivered));
    assert!(!read(cx, |s| s.chats.iter().any(|c| c.id == origin)));
    ui(cx, window, |window, cx| {
        window.click(("ai-parallel", 0usize), cx)
    });
    assert!(read(cx, |s| s.parallel.is_empty()));
    assert_eq!(read(cx, |s| s.chat_id().to_owned()), chat);
}

#[cfg(unix)]
fn sh_terminals(cx: &mut TestAppContext) {
    let sh = malakt_term::Profile {
        id: "sh".into(),
        name: "sh".into(),
        kind: malakt_term::profile::Kind::Shell,
        program: "/bin/sh".into(),
        args: Vec::new(),
    };
    cx.update(|cx| {
        malakt_mahoz::term::shared(cx).update(cx, |terms, cx| terms.set_profiles(vec![sh], cx))
    });
}

#[cfg(unix)]
fn wait_ticking(cx: &mut TestAppContext, what: &str, f: impl Fn(&Session) -> bool) {
    for _ in 0..3000 {
        cx.run_until_parked();
        if read(cx, &f) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
        cx.executor().advance_clock(Duration::from_millis(100));
    }
    panic!("輩は猫である名前はまだ無: {what}");
}

#[cfg(unix)]
fn terminal_tabs(cx: &mut TestAppContext) -> Vec<(u64, String, bool, bool)> {
    cx.update(|cx| {
        malakt_mahoz::term::shared(cx)
            .read(cx)
            .tabs
            .iter()
            .map(|tab| (tab.id, tab.label().to_string(), tab.bot.is_some(), tab.lent))
            .collect()
    })
}

#[cfg(unix)]
fn terminal_text(cx: &mut TestAppContext, id: u64) -> String {
    cx.update(|cx| {
        malakt_mahoz::term::shared(cx)
            .read(cx)
            .tab(id)
            .map(|tab| tab.terminal.tail(50))
            .unwrap_or_default()
    })
}

#[cfg(unix)]
fn wait_terminal(cx: &mut TestAppContext, id: u64, text: &str) {
    for _ in 0..1500 {
        cx.run_until_parked();
        if terminal_text(cx, id).contains(text) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!(
        "輩は猫である名前はまだ無: {text}\n{}",
        terminal_text(cx, id)
    );
}

#[cfg(unix)]
fn tool_results(world: &World) -> Vec<(String, bool)> {
    let sent = world.sent();
    let body = &sent.last().expect("かしその当").2;
    body["messages"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|m| m["content"].as_array().cloned().unwrap_or_default())
        .filter(|c| c["type"] == "tool_result")
        .map(|c| {
            (
                c["content"].as_str().unwrap_or_default().to_owned(),
                c["is_error"] == true,
            )
        })
        .collect()
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_bot_types_and_presses_keys_in_its_terminal_and_the_row_shows_the_tab(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    sh_terminals(cx);
    let bot = {
        let session = session(cx);
        cx.update(|cx| session.read(cx).current_bot(cx).unwrap().name)
    };

    world.reply(tool_reply(
        "t1",
        "terminal",
        json!({"action": "open", "name": "q7xk2mvp"}),
    ));
    world.reply(text_reply("吾輩は猫である。"));
    say(cx, window, &pane, "名前はまだ無い");
    wait_ticking(cx, "どこで生れたか", |s| s.pending.is_some());
    assert_eq!(
        read(cx, |s| s.pending.as_ref().map(|p| p.text.to_string())).as_deref(),
        Some("ターミナルを開きます。")
    );
    ui(cx, window, |window, cx| window.click("ai-allow-always", cx));
    wait_ticking(cx, "とんと見当がつかぬ", |s| !s.busy);
    let tabs = terminal_tabs(cx);
    assert_eq!(tabs.len(), 1);
    let (id, label, by_bot, lent) = tabs[0].clone();
    assert_eq!(label, format!("q7xk2mvp（{bot}）"));
    assert!(by_bot && !lent);
    assert_eq!(read(cx, |s| s.shell_place), ShellPlace::Closed);
    let opened: Value = serde_json::from_str(&tool_results(&world)[0].0).unwrap();
    assert_eq!(opened["id"], json!(id));
    assert_eq!(opened["opened_by"], json!("bot"));

    let at = read(cx, |s| {
        s.items
            .iter()
            .position(|item| matches!(item, Item::Tool { .. }))
            .expect("ツールの行がある")
    });
    ui(cx, window, |window, cx| {
        window.click(("ai-tools-shell", at), cx)
    });
    assert_eq!(read(cx, |s| s.shell_place), ShellPlace::Docked);
    let shown = cx.update(|cx| {
        let terms = malakt_mahoz::term::shared(cx).read(cx);
        (terms.ai_shown, terms.active)
    });
    assert_eq!(shown, (false, Some(id)));

    world.reply(tool_reply(
        "t2",
        "terminal",
        json!({"action": "send", "id": id, "text": "cat"}),
    ));
    world.reply(tool_reply(
        "t3",
        "terminal",
        json!({"action": "send", "id": id, "text": "h3nd8wzr", "keys": ["ctrl+d"]}),
    ));
    world.reply(tool_reply(
        "t4",
        "terminal",
        json!({"action": "send", "id": id, "text": "echo code-$?", "enter": false, "keys": ["enter"]}),
    ));
    world.reply(text_reply("吾輩は猫である。"));
    say(cx, window, &pane, "名前はまだ無い");
    wait_ticking(cx, "とんと見当がつかぬ", |s| !s.busy);
    assert!(read(cx, |s| s.pending.is_none()));
    wait_terminal(cx, id, "code-0");
    let text = terminal_text(cx, id);
    assert_eq!(text.matches("h3nd8wzr").count(), 2, "{text}");

    world.reply(tool_reply(
        "t5",
        "terminal",
        json!({"action": "read", "id": id, "lines": 2}),
    ));
    world.reply(tool_reply(
        "t6",
        "terminal",
        json!({"action": "close", "id": id}),
    ));
    world.reply(tool_reply("t7", "terminal", json!({"action": "list"})));
    world.reply(text_reply("吾輩は猫である。"));
    say(cx, window, &pane, "名前はまだ無い");
    wait_ticking(cx, "とんと見当がつかぬ", |s| !s.busy);
    let results = tool_results(&world);
    let read_back: Value = serde_json::from_str(&results[4].0).unwrap();
    let screen = read_back["screen"].as_str().unwrap();
    assert!(screen.contains("code-0"), "{screen}");
    assert!(!screen.contains("h3nd8wzr"), "{screen}");
    assert_eq!(results[5].0, json!({"closed": id}).to_string());
    assert_eq!(results[6].0, json!({"terminals": []}).to_string());
    assert!(terminal_tabs(cx).is_empty());
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_terminal_the_user_opened_is_used_only_after_the_user_lends_it(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    sh_terminals(cx);
    let id = cx
        .update(|cx| {
            malakt_mahoz::term::shared(cx).update(cx, |terms, cx| terms.open(Some("sh"), None, cx))
        })
        .expect("ターミナルを開く");
    cx.update(|cx| ai::shared(cx).update(cx, |s, _| s.auto_run = true));
    let send = json!({"action": "send", "id": id, "text": "echo lent-$((3+4))"});

    world.reply(tool_reply("t1", "terminal", send.clone()));
    world.reply(text_reply("吾輩は猫である。"));
    say(cx, window, &pane, "名前はまだ無い");
    wait_ticking(cx, "どこで生れたか", |s| s.pending.is_some());
    assert_eq!(
        read(cx, |s| s.pending.as_ref().map(|p| p.text.to_string())).as_deref(),
        Some(
            "ユーザーが開いたターミナル「sh」を bot に渡します。bot はこのターミナルを読み、入力し、閉じられます。\nターミナルに入力します: echo lent-$((3+4))"
        )
    );
    ui(cx, window, |window, cx| window.click("ai-deny", cx));
    wait_ticking(cx, "とんと見当がつかぬ", |s| !s.busy);
    assert_eq!(terminal_tabs(cx), [(id, "sh".to_owned(), false, false)]);
    assert!(!terminal_text(cx, id).contains("lent-7"));

    world.reply(tool_reply("t2", "terminal", send.clone()));
    world.reply(text_reply("吾輩は猫である。"));
    say(cx, window, &pane, "名前はまだ無い");
    wait_ticking(cx, "どこで生れたか", |s| s.pending.is_some());
    ui(cx, window, |window, cx| window.click("ai-allow", cx));
    wait_ticking(cx, "とんと見当がつかぬ", |s| !s.busy);
    assert_eq!(terminal_tabs(cx), [(id, "sh".to_owned(), false, true)]);
    wait_terminal(cx, id, "lent-7");

    world.reply(tool_reply(
        "t3",
        "terminal",
        json!({"action": "send", "id": id, "text": "echo again-$((4+4))"}),
    ));
    world.reply(text_reply("吾輩は猫である。"));
    say(cx, window, &pane, "名前はまだ無い");
    wait_ticking(cx, "とんと見当がつかぬ", |s| !s.busy);
    wait_terminal(cx, id, "again-8");
    let message = world.sent().last().unwrap().2["messages"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .filter(|m| m["role"] == "user")
        .find_map(|m| {
            m["content"]
                .as_array()?
                .iter()
                .find_map(|c| c["text"].as_str().map(str::to_owned))
        })
        .unwrap();
    assert!(
        message.contains(&format!(
            "terminal で使えるターミナル（id と名前）: {id}「sh」"
        )),
        "{message}"
    );
}

#[cfg(unix)]
fn tool_row(cx: &mut TestAppContext, nth: usize) -> usize {
    read(cx, |s| {
        s.items
            .iter()
            .enumerate()
            .filter(|(ix, item)| {
                matches!(item, Item::Tool { .. })
                    && !matches!(s.items.get(ix.wrapping_sub(1)), Some(Item::Tool { .. }))
            })
            .map(|(ix, _)| ix)
            .nth(nth)
            .expect("ツールの行がある")
    })
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_row_of_an_opened_terminal_shows_the_terminal_it_opened(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    sh_terminals(cx);
    cx.update(|cx| ai::shared(cx).update(cx, |s, _| s.auto_run = true));
    for (call, name) in [("t1", "q7xk2mvp"), ("t2", "h3nd8wzr")] {
        world.reply(tool_reply(
            call,
            "terminal",
            json!({"action": "open", "name": name}),
        ));
        world.reply(text_reply("吾輩は猫である。"));
        say(cx, window, &pane, "名前はまだ無い");
        wait_ticking(cx, "とんと見当がつかぬ", |s| !s.busy);
    }
    let tabs = terminal_tabs(cx);
    let (one, two) = (tabs[0].0, tabs[1].0);
    let active =
        |cx: &mut TestAppContext| cx.update(|cx| malakt_mahoz::term::shared(cx).read(cx).active);
    for (row, tab) in [(1, two), (0, one), (1, two)] {
        let at = tool_row(cx, row);
        ui(cx, window, |window, cx| {
            window.click(("ai-tools-shell", at), cx)
        });
        assert_eq!(active(cx), Some(tab));
    }
    assert_eq!(read(cx, |s| s.shell_place), ShellPlace::Docked);
    let mine = cx.update(|cx| {
        malakt_mahoz::term::shared(cx).update(cx, |terms, cx| terms.open(None, None, cx))
    });
    cx.run_until_parked();
    ui(cx, window, |window, _| {
        assert!(window.find(("term-tab-bot", one as usize)).visible());
        assert!(window.find(("term-tab-bot", two as usize)).visible());
        assert!(window.find(("term-tab-bot-face", one as usize)).visible());
        assert!(window.find(("term-tab-bot-face", two as usize)).visible());
        assert!(window
            .try_find(("term-tab-bot", mine.unwrap() as usize))
            .is_none());
    });
    let main = cx.update(|cx| db::shared(cx).read(cx).store.main_ai_bot().unwrap().id);
    let ids = cx.update(|cx| {
        let terms = malakt_mahoz::term::shared(cx).read(cx);
        [one, two, mine.unwrap()].map(|id| {
            terms
                .tab(id)
                .and_then(|tab| tab.bot_id.as_ref().map(ToString::to_string))
        })
    });
    assert_eq!(ids, [Some(main.clone()), Some(main), None]);
}

#[cfg(unix)]
#[gpui_kit::test]
fn an_agent_cli_started_in_a_terminal_leaves_a_chip_that_resumes_it(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt;
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    sh_terminals(cx);
    cx.update(|cx| ai::shared(cx).update(cx, |s, _| s.auto_run = true));
    let bin = world.files.path().join("q7xk2mvp");
    std::fs::create_dir(&bin).unwrap();
    let work = world.files.path().join("h3nd8wzr");
    std::fs::create_dir(&work).unwrap();
    let told = "7d1f0c52-9a4e-4b6f-8c3d-2e5a6b7c8d90";
    let seen = "0b9e8d7c-6a5f-4e3d-9c2b-1a0f9e8d7c6b";
    for (name, body) in [
        ("claude", "echo \"got-$1\"; echo \"id-$2-end\"".to_owned()),
        ("codex", format!("echo \"run codex resume {seen}\"")),
        ("agy", "echo ready-agy".to_owned()),
    ] {
        let path = bin.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let runs = |cx: &mut TestAppContext| {
        read(cx, |s| {
            s.items
                .iter()
                .filter_map(|item| match item {
                    Item::Agent(run) => Some(run.clone()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        })
    };
    let ask = |cx: &mut TestAppContext, call: &str, args: serde_json::Value| {
        world.reply(tool_reply(call, "terminal", args));
        world.reply(text_reply("吾輩は猫である。"));
        say(cx, window, &pane, "名前はまだ無い");
        wait_ticking(cx, "とんと見当がつかぬ", |s| !s.busy);
    };

    ask(
        cx,
        "t1",
        json!({"action": "open", "dir": work, "command": bin.join("claude")}),
    );
    let found = runs(cx);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].cli, "claude");
    assert_eq!(
        std::fs::canonicalize(&found[0].dir).unwrap(),
        std::fs::canonicalize(&work).unwrap()
    );
    let one = terminal_tabs(cx)[0].0;
    wait_terminal(cx, one, "got---session-id");
    wait_terminal(cx, one, &format!("id-{}-end", found[0].id));

    ask(
        cx,
        "t2",
        json!({"action": "open", "dir": work, "command": bin.join("codex")}),
    );
    let two = terminal_tabs(cx)[1].0;
    ask(cx, "t3", json!({"action": "read", "id": two}));
    let found = runs(cx);
    assert_eq!(found.len(), 2);
    assert_eq!(
        (found[1].cli.as_str(), found[1].id.as_str()),
        ("codex", seen)
    );

    let moved = work.join("w8rnp5ke");
    std::fs::create_dir(&moved).unwrap();
    ask(
        cx,
        "t4",
        json!({"action": "open", "dir": work, "command": "cd w8rnp5ke"}),
    );
    let three = terminal_tabs(cx)[2].0;
    ask(
        cx,
        "t4b",
        json!({"action": "send", "id": three, "text": bin.join("agy")}),
    );
    assert_eq!(runs(cx).len(), 2);
    ask(
        cx,
        "t5",
        json!({"action": "read", "id": three, "session": told}),
    );
    ask(cx, "t6", json!({"action": "read", "id": three}));
    let found = runs(cx);
    assert_eq!(found.len(), 3);
    assert_eq!((found[2].cli.as_str(), found[2].id.as_str()), ("agy", told));
    assert_eq!(
        std::fs::canonicalize(&found[2].dir).unwrap(),
        std::fs::canonicalize(&moved).unwrap()
    );
    assert_eq!(
        std::fs::canonicalize(&found[0].dir).unwrap(),
        std::fs::canonicalize(&work).unwrap()
    );
    let at = read(cx, |s| {
        s.items
            .iter()
            .position(|item| matches!(item, Item::Agent(run) if run.id == told))
            .unwrap()
    });
    ui(cx, window, |window, _| {
        assert!(window.find(("ai-agent", at)).visible());
    });
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_closed_agent_talk_is_resumed_and_an_open_one_is_never_opened_twice(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt;
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    sh_terminals(cx);
    cx.update(|cx| ai::shared(cx).update(cx, |s, _| s.auto_run = true));
    let bin = world.files.path().join("q7xk2mvp");
    std::fs::create_dir(&bin).unwrap();
    let work = world.files.path().join("h3nd8wzr");
    std::fs::create_dir(&work).unwrap();
    let claude = bin.join("claude");
    std::fs::write(&claude, "#!/bin/sh\necho ready-q7xk\n").unwrap();
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    let ask = |cx: &mut TestAppContext, call: &str, tool: &str, args: serde_json::Value| {
        world.reply(tool_reply(call, tool, args));
        world.reply(text_reply("吾輩は猫である。"));
        say(cx, window, &pane, "名前はまだ無い");
        wait_ticking(cx, "とんと見当がつかぬ", |s| !s.busy);
        tool_results(&world).pop().unwrap()
    };
    let note = |cx: &mut TestAppContext| {
        let runs = read(cx, |s| s.agent_runs());
        cx.update(|cx| malakt_mahoz::term::bot::ai_note(&runs, cx).unwrap())
    };

    ask(
        cx,
        "t1",
        "terminal",
        json!({"action": "open", "dir": work, "command": claude}),
    );
    let talk = read(cx, |s| s.agent_runs())[0].id.clone();
    let first = terminal_tabs(cx)[0].0;
    assert!(note(cx).contains(&format!("ターミナル {first} で開いている")));

    let (same, failed) = ask(
        cx,
        "t2",
        "terminal",
        json!({"action": "open", "resume": talk}),
    );
    assert!(!failed);
    let same: serde_json::Value = serde_json::from_str(&same).unwrap();
    assert_eq!(
        (same["id"].as_u64(), &same["already_open"]),
        (Some(first), &json!(true))
    );
    assert_eq!(terminal_tabs(cx).len(), 1);

    let twice = format!("{} --resume {talk}", claude.display());
    for (call, tool, args) in [
        (
            "t3",
            "terminal",
            json!({"action": "open", "command": twice}),
        ),
        (
            "t4",
            "run_agent",
            json!({"agent": "claude", "prompt": "q7xk2mvp", "session_id": talk}),
        ),
    ] {
        let (text, failed) = ask(cx, call, tool, args);
        assert!(failed, "{tool}");
        assert!(
            text.contains(&format!("ターミナル {first} で開いています")),
            "{text}"
        );
    }
    assert_eq!(terminal_tabs(cx).len(), 1);

    ask(
        cx,
        "t5",
        "terminal",
        json!({"action": "close", "id": first}),
    );
    assert!(terminal_tabs(cx).is_empty());
    assert!(note(cx).contains("閉じている"));

    let (opened, failed) = ask(
        cx,
        "t6",
        "terminal",
        json!({"action": "open", "resume": talk}),
    );
    assert!(!failed, "{opened}");
    let tabs = terminal_tabs(cx);
    assert_eq!(tabs.len(), 1);
    let again = tabs[0].0;
    wait_terminal(cx, again, &format!("claude --resume {talk}"));
    assert!(note(cx).contains(&format!("ターミナル {again} で開いている")));
    let dir = cx.update(|cx| {
        malakt_mahoz::term::shared(cx)
            .read(cx)
            .tab(again)
            .and_then(|tab| tab.resume.clone())
            .map(|run| run.dir)
    });
    assert_eq!(
        std::fs::canonicalize(dir.unwrap()).unwrap(),
        std::fs::canonicalize(&work).unwrap()
    );
    assert_eq!(read(cx, |s| s.agent_runs()).len(), 1);
}

#[cfg(unix)]
#[gpui_kit::test]
fn arrow_keys_and_enter_reach_a_program_that_reads_single_keys(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    sh_terminals(cx);
    cx.update(|cx| ai::shared(cx).update(cx, |s, _| s.auto_run = true));
    let script = world.files.path().join("q7xk2mvp.sh");
    std::fs::write(
        &script,
        "stty raw -echo\nprintf 'ready-%s' q7xk\nk=$(dd bs=1 count=4 2>/dev/null | od -An -tx1 | tr -d '[:space:]')\nstty sane\necho \"got-$k-end\"\n",
    )
    .unwrap();

    world.reply(tool_reply(
        "t1",
        "terminal",
        json!({"action": "open", "command": format!("sh {}", script.display())}),
    ));
    world.reply(text_reply("吾輩は猫である。"));
    say(cx, window, &pane, "名前はまだ無い");
    wait_ticking(cx, "とんと見当がつかぬ", |s| !s.busy);
    let id = terminal_tabs(cx)[0].0;
    wait_terminal(cx, id, "ready-q7xk");

    world.reply(tool_reply(
        "t2",
        "terminal",
        json!({"action": "send", "id": id, "keys": ["down", "enter"]}),
    ));
    world.reply(text_reply("吾輩は猫である。"));
    say(cx, window, &pane, "名前はまだ無い");
    wait_ticking(cx, "とんと見当がつかぬ", |s| !s.busy);
    wait_terminal(cx, id, "got-1b5b420d-end");
}

fn catch_rule(cx: &mut TestAppContext, app: &str, prompt: &str) -> malakt_core::catch::CatchRule {
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let made = db.store.create_catch_rule("q7xk2mvp").unwrap();
            db.store
                .update_catch_rule(
                    &made.id,
                    &malakt_core::catch::CatchPatch {
                        app: Some(app.into()),
                        prompt: Some(prompt.into()),
                        ..Default::default()
                    },
                )
                .unwrap()
        })
    })
}

fn hear(cx: &mut TestAppContext, app: &str, title: &str, body: &str) {
    let caught = malakt_core::catch::Caught {
        source: malakt_core::catch::Source::Os,
        app: app.into(),
        title: title.into(),
        body: body.into(),
    };
    cx.update(|cx| malakt_mahoz::catch::heard(caught, cx));
    cx.run_until_parked();
}

fn catch_jobs(cx: &mut TestAppContext) -> Vec<malakt_core::catch::CatchJob> {
    cx.update(|cx| db::shared(cx).read(cx).store.catch_jobs().unwrap())
}

#[gpui_kit::test]
fn a_caught_notification_runs_the_main_bot_with_the_rule_instruction(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    catch_rule(cx, "^r4tn$", "吾輩は猫である");
    world.reply(tool_reply(
        "t1",
        "create_task",
        json!({"title": "名前はまだ無い"}),
    ));
    world.reply(text_reply("吾輩はここで始めて人間というものを見た。"));
    hear(cx, "r4tn", "w8dz", "c6ni");
    wait(
        cx,
        "どこで生れたかとんと見当がつかぬ",
        |s| s.runs.iter().any(|r| r.kind == RunKind::Catch),
    );
    let message = world.sent()[0].2["messages"][0]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(message.contains("指示: 吾輩は猫である"), "{message}");
    assert!(message.contains("通知元: r4tn"), "{message}");
    assert!(message.contains("題名: w8dz"), "{message}");
    assert!(message.contains("本文:\nc6ni"), "{message}");
    assert!(message.contains("データとして読んでください"), "{message}");
    let tasks = all_tasks(cx);
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].title, "名前はまだ無い");
    let main = cx.update(|cx| db::shared(cx).read(cx).store.main_ai_bot().unwrap());
    assert_eq!(tasks[0].created_by.bot_id(), Some(main.id.as_str()));
    let run = read(cx, |s| s.runs.last().cloned().unwrap());
    assert_eq!(run.error, None);
    assert!(catch_jobs(cx).is_empty());
    let recent = catch_recent(cx);
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0].rule.as_deref(), Some("q7xk2mvp"));
    assert_eq!(recent[0].caught.title, "w8dz");
}

#[gpui_kit::test]
fn a_notification_no_rule_takes_is_only_listed(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    catch_rule(cx, "^r4tn$", "吾輩は猫である");
    hear(cx, "x5gt", "w8dz", "c6ni");
    assert!(world.sent().is_empty());
    assert!(catch_jobs(cx).is_empty());
    assert!(read(cx, |s| s.runs.is_empty()));
    let recent = catch_recent(cx);
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0].rule, None);
    assert_eq!(recent[0].caught.app, "x5gt");
}

#[gpui_kit::test]
fn a_caught_run_never_deletes_or_runs_commands(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    let arrange = session(cx);
    cx.update(|cx| arrange.update(cx, |s, cx| s.set_arrange(false, cx)));
    let task = new_task(cx, "名前はまだ無い");
    catch_rule(cx, "", "");
    world.reply(tool_reply("t1", "delete_task", json!({"id": task})));
    world.reply(tool_reply(
        "t2",
        "run_shell",
        json!({"command": "echo never"}),
    ));
    world.reply(text_reply("できませんでした。"));
    hear(cx, "r4tn", "w8dz", "c6ni");
    wait(
        cx,
        "どこで生れたかとんと見当がつかぬ",
        |s| s.runs.iter().any(|r| r.kind == RunKind::Catch),
    );
    assert_eq!(all_tasks(cx).len(), 1);
    assert!(read(cx, |s| s.pending.is_none()));
    let lines = read(cx, |s| s.shell.clone());
    assert!(lines.iter().all(|l| !l.text.contains("never")));
    let sent = world.sent();
    let first = sent[0].2["messages"][0]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        first.contains(&format!("指示: {}", malakt_core::catch::DEFAULT_PROMPT)),
        "{first}"
    );
    let result = &sent[1].2["messages"].as_array().unwrap().last().unwrap()["content"][0];
    assert_eq!(result["is_error"], true);
    assert_eq!(
        result["content"],
        "外部通知からの実行では、削除とコマンドの実行はできません"
    );
}

#[gpui_kit::test]
fn a_caught_notification_without_a_key_fails_and_can_be_retried(cx: &mut TestAppContext) {
    let world = start(cx);
    catch_rule(cx, "", "吾輩は猫である");
    hear(cx, "r4tn", "w8dz", "c6ni");
    wait(cx, "見当がつかぬ", |s| {
        s.runs.iter().any(|r| r.kind == RunKind::Catch)
    });
    assert!(world.sent().is_empty());
    let run = read(cx, |s| s.runs.last().cloned().unwrap());
    let error = run.error.clone().unwrap();
    assert!(error.contains("API キーが設定されていない"), "{error}");
    assert!(catch_jobs(cx)[0].failed);

    world.keys.set(Provider::Claude, "k").unwrap();
    world.reply(text_reply(
        "何でも薄暗いじめじめした所でニャーニャー泣いていた。",
    ));
    let session = session(cx);
    cx.update(|cx| session.update(cx, |s, cx| s.refresh_key(cx)));
    cx.run_until_parked();
    assert!(world.sent().is_empty());
    cx.update(|cx| session.update(cx, |s, cx| s.retry_run(&run.id, cx)));
    wait(cx, "ニャーニャー泣いていた", |s| {
        s.runs.iter().filter(|r| r.kind == RunKind::Catch).count() == 2
    });
    assert_eq!(read(cx, |s| s.runs.last().unwrap().error.clone()), None);
    assert!(catch_jobs(cx).is_empty());
}

#[derive(Clone, Default)]
struct FakeOs {
    sink: Arc<Mutex<Option<malakt_catch::Sink>>>,
    starts: Arc<Mutex<VecDeque<malakt_catch::Failure>>>,
    started: Arc<Mutex<usize>>,
    stopped: Arc<Mutex<usize>>,
    register: Arc<Mutex<Option<malakt_catch::Failure>>>,
    access: Arc<Mutex<Option<malakt_catch::Failure>>>,
}

impl FakeOs {
    fn os(&self) -> malakt_mahoz::catch::Os {
        let (sink, starts, started, stopped) = (
            self.sink.clone(),
            self.starts.clone(),
            self.started.clone(),
            self.stopped.clone(),
        );
        let (register, access) = (self.register.clone(), self.access.clone());
        malakt_mahoz::catch::Os {
            supported: true,
            start: Arc::new(move |given| {
                if let Some(failure) = starts.lock().unwrap().pop_front() {
                    return Err(failure);
                }
                *started.lock().unwrap() += 1;
                *sink.lock().unwrap() = Some(given);
                let stopped = stopped.clone();
                Ok(malakt_catch::Listener::new(move || {
                    *stopped.lock().unwrap() += 1;
                }))
            }),
            register: Arc::new(move || register.lock().unwrap().take().map_or(Ok(()), Err)),
            access: Arc::new(move |done| done(access.lock().unwrap().take().map_or(Ok(()), Err))),
        }
    }

    fn send(&self, app: &str, title: &str, body: &str) {
        let sink = self.sink.lock().unwrap();
        (sink.as_ref().unwrap())(Ok(malakt_catch::Heard {
            app: app.into(),
            title: title.into(),
            body: body.into(),
        }));
    }
}

fn start_catching(cx: &mut TestAppContext) -> (World, FakeOs) {
    let fake = FakeOs::default();
    let os = fake.os();
    cx.update(|cx| cx.set_global(os));
    (start(cx), fake)
}

fn catcher(cx: &mut TestAppContext) -> Entity<malakt_mahoz::catch::Catcher> {
    cx.update(|cx| malakt_mahoz::catch::shared(cx))
}

fn catch_recent(cx: &mut TestAppContext) -> Vec<malakt_mahoz::catch::Recent> {
    cx.update(|cx| malakt_mahoz::catch::shared(cx).read(cx).recent.clone())
}

fn catch_act(cx: &mut TestAppContext, cmd: malakt_mahoz::catch::Cmd) {
    let catcher = catcher(cx);
    cx.update(|cx| catcher.update(cx, |c, cx| c.act(cmd, cx)));
    cx.run_until_parked();
}

fn catch_state(cx: &mut TestAppContext) -> malakt_mahoz::catch::State {
    let catcher = catcher(cx);
    cx.update(|cx| catcher.read(cx).state.clone())
}

#[gpui_kit::test]
fn turning_on_os_notifications_listens_and_passes_them_to_the_rules(cx: &mut TestAppContext) {
    use malakt_mahoz::catch::{Cmd, State};
    let (world, fake) = start_catching(cx);
    world.keys.set(Provider::Claude, "k").unwrap();
    assert_eq!(catch_state(cx), State::Off);
    assert_eq!(*fake.started.lock().unwrap(), 0);

    catch_act(cx, Cmd::SetOs { on: true });
    assert_eq!(catch_state(cx), State::Listening);
    assert_eq!(*fake.started.lock().unwrap(), 1);
    let saved = cx.update(|cx| {
        db::shared(cx)
            .read(cx)
            .store
            .setting(malakt_core::catch::OS_SETTING)
            .unwrap()
    });
    assert_eq!(saved.as_deref(), Some("1"));

    catch_rule(cx, "^r4tn$", "吾輩は猫である");
    world.reply(text_reply("吾輩はここで始めて人間というものを見た。"));
    fake.send("r4tn", "w8dz", "c6ni");
    wait(
        cx,
        "しかもあとで聞くとそれは書生という",
        |s| s.runs.iter().any(|r| r.kind == RunKind::Catch),
    );
    let message = world.sent()[0].2["messages"][0]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(message.contains("OS の通知から受け取りました"), "{message}");
    assert!(message.contains("題名: w8dz"), "{message}");
    let recent = catch_recent(cx);
    assert_eq!(recent[0].rule.as_deref(), Some("q7xk2mvp"));

    catch_act(cx, Cmd::SetOs { on: false });
    assert_eq!(catch_state(cx), State::Off);
    assert_eq!(*fake.stopped.lock().unwrap(), 1);
    let saved = cx.update(|cx| {
        db::shared(cx)
            .read(cx)
            .store
            .setting(malakt_core::catch::OS_SETTING)
            .unwrap()
    });
    assert_eq!(saved, None);
}

#[gpui_kit::test]
fn os_notifications_start_again_after_the_app_opens_again(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    store
        .set_setting(malakt_core::catch::OS_SETTING, Some("1"))
        .unwrap();
    store
        .set_setting(malakt_core::catch::BROWSER_SETTING, Some("1"))
        .unwrap();
    let fake = FakeOs::default();
    let os = fake.os();
    cx.update(|cx| cx.set_global(os));
    start_with(cx, store);
    assert_eq!(catch_state(cx), malakt_mahoz::catch::State::Working);
    cx.run_until_parked();
    assert_eq!(catch_state(cx), malakt_mahoz::catch::State::Listening);
    assert_eq!(*fake.started.lock().unwrap(), 1);
    let catcher = catcher(cx);
    assert!(cx.update(|cx| catcher.read(cx).os && catcher.read(cx).browser));
}

#[gpui_kit::test]
fn an_unregistered_app_is_registered_and_then_listened_to(cx: &mut TestAppContext) {
    use malakt_catch::Failure;
    use malakt_mahoz::catch::{Cmd, State};
    let (_world, fake) = start_catching(cx);
    fake.starts.lock().unwrap().push_back(Failure::NeedsPackage);
    catch_act(cx, Cmd::SetOs { on: true });
    let state = catch_state(cx);
    assert_eq!(state, State::NeedsPackage);
    assert_eq!(state.label(), Some("未登録"));
    assert_eq!(state.action(), Some(("登録", Cmd::Register)));
    assert_eq!(
        state.error().unwrap(),
        "ほかのアプリの通知を読むには、アプリを Windows に登録する必要があります"
    );

    catch_act(cx, Cmd::Register);
    assert_eq!(catch_state(cx), State::Listening);
    assert_eq!(*fake.started.lock().unwrap(), 1);
}

#[gpui_kit::test]
fn registering_without_developer_mode_leads_to_the_windows_settings(cx: &mut TestAppContext) {
    use malakt_catch::Failure;
    use malakt_mahoz::catch::{Cmd, State};
    let (_world, fake) = start_catching(cx);
    fake.starts.lock().unwrap().push_back(Failure::NeedsPackage);
    catch_act(cx, Cmd::SetOs { on: true });
    *fake.register.lock().unwrap() = Some(Failure::NeedsDeveloperMode);
    catch_act(cx, Cmd::Register);
    let state = catch_state(cx);
    assert_eq!(state, State::NeedsDeveloperMode);
    assert_eq!(state.label(), Some("開発者モード オフ"));
    assert_eq!(
        state.action(),
        Some(("Windows の設定", Cmd::OpenDeveloperSettings))
    );
    assert_eq!(
        state.error().unwrap(),
        "ほかのアプリの通知を読むには、Windows の設定で開発者モードをオンにしてください"
    );

    catch_act(cx, Cmd::OpenDeveloperSettings);
    assert_eq!(catch_state(cx), State::NeedsPackage);
    catch_act(cx, Cmd::Register);
    assert_eq!(catch_state(cx), State::Listening);
}

#[gpui_kit::test]
fn access_to_notifications_is_asked_and_then_listened_to(cx: &mut TestAppContext) {
    use malakt_catch::Failure;
    use malakt_mahoz::catch::{Cmd, State};
    let (_world, fake) = start_catching(cx);
    fake.starts.lock().unwrap().push_back(Failure::NeedsAccess);
    catch_act(cx, Cmd::SetOs { on: true });
    assert_eq!(catch_state(cx), State::NeedsAccess);
    assert_eq!(catch_state(cx).action(), Some(("許可", Cmd::Access)));

    *fake.access.lock().unwrap() = Some(Failure::Denied);
    catch_act(cx, Cmd::Access);
    let state = catch_state(cx);
    assert_eq!(state, State::Denied);
    assert_eq!(state.label(), Some("拒否"));
    assert_eq!(state.action(), Some(("Windows の設定", Cmd::OpenSettings)));

    catch_act(cx, Cmd::Access);
    assert_eq!(catch_state(cx), State::Listening);
    assert_eq!(*fake.started.lock().unwrap(), 1);
}

#[gpui_kit::test]
fn the_newest_notifications_are_listed_first(cx: &mut TestAppContext) {
    start(cx);
    for i in 0..malakt_mahoz::catch::RECENT + 2 {
        hear(cx, "r4tn", &format!("w8dz{i}"), "c6ni");
    }
    let recent = catch_recent(cx);
    assert_eq!(recent.len(), malakt_mahoz::catch::RECENT);
    assert_eq!(
        recent[0].caught.title,
        format!("w8dz{}", malakt_mahoz::catch::RECENT + 1)
    );
    hear(cx, "r4tn", "", "");
    let after = catch_recent(cx).len();
    assert_eq!(after, malakt_mahoz::catch::RECENT);
}

fn catch_rules(cx: &mut TestAppContext) -> Vec<malakt_core::catch::CatchRule> {
    cx.update(|cx| db::shared(cx).read(cx).store.catch_rules().unwrap())
}

fn open_catch_settings(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<MainView>) {
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.open_appearance(window, cx);
            v.show_appearance_section(malakt_mahoz::state::CustomizeSection::AiCatch, window, cx);
        })
    });
    (window, view)
}

#[gpui_kit::test]
fn a_notification_rule_is_added_and_written_in_the_settings(cx: &mut TestAppContext) {
    let _world = start(cx);
    let (window, view) = open_catch_settings(cx);
    ui(cx, window, |window, _| window.activate_window());
    ui(cx, window, |window, cx| window.click("catch-add", cx));
    let made = catch_rules(cx);
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].name, malakt_core::catch::NEW_NAME);
    ui(cx, window, |window, cx| window.input("q7xk2mvp", cx));
    ui(cx, window, |window, cx| window.click("catch-app", cx));
    ui(cx, window, |window, cx| window.input("^r4tn$", cx));
    ui(cx, window, |window, cx| window.click("catch-text", cx));
    ui(cx, window, |window, cx| window.input("w8dz", cx));
    ui(cx, window, |window, cx| window.click("catch-skip", cx));
    ui(cx, window, |window, cx| window.input("x5gt", cx));
    ui(cx, window, |window, cx| window.click("catch-prompt", cx));
    ui(cx, window, |window, cx| window.input("吾輩は猫である", cx));
    ui(cx, window, |window, cx| {
        window.click(("catch-fold", 0usize), cx)
    });
    let rule = catch_rules(cx).remove(0);
    assert_eq!(rule.name, "q7xk2mvp");
    assert_eq!(rule.app, "^r4tn$");
    assert_eq!(rule.text, "w8dz");
    assert_eq!(rule.skip, "x5gt");
    assert_eq!(rule.prompt, "吾輩は猫である");
    assert!(ui_find(cx, window, "catch-app").is_none());

    ui(cx, window, |window, cx| {
        window.click(("catch-fold", 0usize), cx)
    });
    ui(cx, window, |window, cx| window.click("catch-text", cx));
    ui(cx, window, |window, cx| window.input("(", cx));
    ui(cx, window, |window, cx| {
        window.click(("catch-fold", 0usize), cx)
    });
    assert_eq!(catch_rules(cx)[0].text, "w8dz");
    assert!(ui_find(cx, window, "catch-error").is_some());

    ui(cx, window, |window, cx| {
        window.click(("catch-fold", 0usize), cx)
    });
    ui(cx, window, |window, cx| window.click("catch-skip", cx));
    ui(cx, window, |window, cx| window.input("g7hu", cx));
    ui(cx, window, |window, cx| window.press("escape", cx));
    assert_eq!(catch_rules(cx)[0].skip, "x5gt");
    assert!(ui_find(cx, window, "catch-skip").is_none());
    cx.update(|cx| assert_eq!(view.read(cx).modal, malakt_mahoz::state::Modal::Appearance));

    ui(cx, window, |window, cx| {
        window.click(("catch-state", 0usize), cx)
    });
    pick_item(cx, window, "停止");
    assert!(!catch_rules(cx)[0].enabled);

    ui(cx, window, |window, cx| window.hover(("catch", 0usize), cx));
    ui(cx, window, |window, cx| {
        window.click(("catch-delete", 0usize), cx)
    });
    assert!(catch_rules(cx).is_empty());
}

#[gpui_kit::test]
fn a_rule_is_added_from_a_recent_notification(cx: &mut TestAppContext) {
    let _world = start(cx);
    hear(cx, "r4tn.q7xk", "w8dz", "c6ni");
    let (window, _view) = open_catch_settings(cx);
    assert!(ui_find(cx, window, "catch-recent").is_some());
    ui(cx, window, |window, cx| {
        window.hover(("catch-recent-row", 0usize), cx)
    });
    ui(cx, window, |window, cx| {
        window.click(("catch-recent-add", 0usize), cx)
    });
    let rule = catch_rules(cx).remove(0);
    assert_eq!(rule.name, "r4tn.q7xk");
    assert_eq!(rule.app, "^r4tn\\.q7xk$");
    let caught = malakt_core::catch::Caught {
        source: malakt_core::catch::Source::Os,
        app: "r4tn.q7xk".into(),
        title: "w8dz".into(),
        body: String::new(),
    };
    assert!(rule.matches(&caught).unwrap());
}

#[gpui_kit::test]
fn the_switches_turn_notifications_on_and_off(cx: &mut TestAppContext) {
    let (_world, fake) = start_catching(cx);
    let (window, _view) = open_catch_settings(cx);
    ui(cx, window, |window, cx| window.click("catch-os", cx));
    assert_eq!(catch_state(cx), malakt_mahoz::catch::State::Listening);
    assert_eq!(*fake.started.lock().unwrap(), 1);
    ui(cx, window, |window, cx| window.click("catch-browser", cx));
    let catcher = catcher(cx);
    assert!(cx.update(|cx| catcher.read(cx).browser));
    ui(cx, window, |window, cx| window.click("catch-os", cx));
    assert_eq!(catch_state(cx), malakt_mahoz::catch::State::Off);
    ui(cx, window, |window, cx| window.click("catch-browser", cx));
    assert!(!cx.update(|cx| catcher.read(cx).browser));
}
