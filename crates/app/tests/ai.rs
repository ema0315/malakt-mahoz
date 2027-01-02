mod common;

use common::executable;
use common::*;

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui_kit::test::{TestQueryExt, TestWindowExt};
use gpui_kit::{
    point, px, size, AnyWindowHandle, AppContext, Bounds, Entity, Pixels, Point, ScrollDelta,
    TestAppContext,
};
use malakt_ai::compact::Part;
use malakt_ai::forge;
use malakt_ai::keys::{KeyStore, MemoryKeys, Source};
use malakt_ai::route::PROMPT as ROUTE_PROMPT;
use malakt_ai::shell::{Shell, Spec};
use malakt_ai::tools::persona_head;
use malakt_ai::{Effort, Provider, Turn};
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
    writing: Arc<AtomicBool>,
    parts: Arc<AtomicUsize>,
    fetched: Arc<Mutex<Vec<String>>>,
    cursor_fails: Arc<Mutex<usize>>,
    lists_down: Arc<Mutex<bool>>,
    model_lists: Arc<Mutex<std::collections::HashMap<String, Vec<String>>>>,
    routes: Arc<Mutex<VecDeque<String>>>,
    routed: Arc<Mutex<Vec<Value>>>,
    files: tempfile::TempDir,
    local: Arc<Mutex<std::collections::HashMap<String, (u16, Value)>>>,
    shows: Arc<Mutex<std::collections::HashMap<String, Value>>>,
    probed: Arc<Mutex<Vec<String>>>,
    config: Option<AiConfig>,
    agents: Arc<Mutex<Vec<String>>>,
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

    fn tool(&self, id: &str, name: &str, input: Value) {
        self.reply(tool_reply(id, name, input));
    }

    fn fail(&self, error: &str) {
        self.replies.lock().unwrap().push_back(Err(error.into()));
    }

    fn fail_after(&self, written: &str, error: &str) {
        self.written.lock().unwrap().push_back(written.into());
        self.fail(error);
    }

    fn write_until_stopped(&self, text: &str) {
        self.written.lock().unwrap().push_back(text.into());
        self.writing.store(true, Ordering::SeqCst);
    }

    fn route(&self, answer: &str) {
        self.routes.lock().unwrap().push_back(answer.into());
    }

    fn sent(&self) -> Vec<Request> {
        self.sent.lock().unwrap().clone()
    }
}

thread_local! {
    static SLACK_WAIT: std::cell::Cell<Duration> = const { std::cell::Cell::new(Duration::from_secs(5)) };
    static GRACE: std::cell::Cell<Duration> = const { std::cell::Cell::new(malakt_ai::agent::TURN_GRACE) };
}

thread_local! {
    static CURSOR_API: std::cell::RefCell<Option<Arc<dyn malakt_ai::cursor_api::Web>>> =
        const { std::cell::RefCell::new(None) };
}

struct CursorCloud(u16);

impl malakt_ai::cursor_api::Web for CursorCloud {
    fn call(
        &self,
        _: &str,
        _: &[(&str, String)],
        _: Option<&Value>,
    ) -> Result<malakt_ai::cursor_api::Answered, String> {
        Ok(malakt_ai::cursor_api::Answered {
            status: self.0,
            retry_after: None,
            body: json!({"agent": {"id": "bc-q7xk"}, "run": {"id": "run-k3v8"}}).to_string(),
        })
    }

    fn listen(
        &self,
        _: &str,
        _: &[(&str, String)],
        line: &mut dyn FnMut(&str) -> bool,
    ) -> Result<u16, String> {
        line("event: result");
        line(&format!(
            "data: {}",
            json!({"status": "FINISHED", "text": "名前はまだ無い。"})
        ));
        Ok(200)
    }
}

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
        writing: Arc::default(),
        parts: Arc::new(AtomicUsize::new(usize::MAX)),
        fetched: Arc::default(),
        cursor_fails: Arc::default(),
        lists_down: Arc::default(),
        model_lists: Arc::default(),
        routes: Arc::default(),
        routed: Arc::default(),
        files: tempfile::tempdir().unwrap(),
        local: Arc::default(),
        shows: Arc::default(),
        probed: Arc::default(),
        config: None,
        agents: Arc::default(),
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
    let (written, writing) = (world.written.clone(), world.writing.clone());
    let parts = world.parts.clone();
    let cursor_fails = world.cursor_fails.clone();
    let lists_down = world.lists_down.clone();
    let model_lists = world.model_lists.clone();
    let github = world.github.clone();
    let (progress, inline) = (world.progress.clone(), world.inline.clone());
    let forge_watch = world.forge_watch.clone();
    let slack = world.slack.clone();
    let account = world.account.clone();
    let printer = Printer::default();
    let slack_printer = printer.clone();
    let (gh, forge, forge_login, forge_progress, whoami, gh_progress) = (
        printer.clone(),
        printer.clone(),
        printer.clone(),
        printer.clone(),
        printer.clone(),
        printer,
    );
    let agents = world.agents.clone();
    let config = AiConfig {
        cursor: CURSOR_API.with(|web| web.take()),
        sdk: malakt_ai::cursor_sdk::installed_in("q7xk2mvp".into()),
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
            if body["system"]
                .to_string()
                .contains(ROUTE_PROMPT.lines().next().unwrap())
            {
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
            if writing.load(Ordering::SeqCst) {
                while writing.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(1));
                }
                return Err("感じがあったばかりである吾輩は猫".into());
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
                        for (ix, part) in chars.chunks(3).enumerate() {
                            while parts.load(Ordering::SeqCst) <= ix {
                                std::thread::sleep(Duration::from_millis(1));
                            }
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
                if !headers.is_empty() {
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
            if let Some(ids) = model_lists.lock().unwrap().get(url) {
                let rows: Vec<Value> = ids.iter().map(|id| json!({"id": id})).collect();
                return Ok(json!({"data": rows}).to_string());
            }
            if *lists_down.lock().unwrap()
                && (url.ends_with("/go/v1/models") || url == malakt_ai::cursor::MODELS_URL)
            {
                return Err(format!("{url} に接続できませんでした"));
            }
            if url.ends_with("/go/v1/models") {
                return Ok(json!({"data": [
                    {"id": "glm-5.4", "type": "chat", "recommended_api": "chat-completions",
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
            if url == malakt_ai::cursor::MODELS_URL {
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
            let text = format!("fetched {}", link.url());
            let shell = Spec::shell(&format!("echo '{text}'{state}"));
            if state.is_empty() {
                gh.print(&text, shell)
            } else {
                shell
            }
        }),
        forge: Arc::new(move |link, login| match link.service {
            forge::Service::Svn => vec![Spec::direct("malakt-mahoz-no-such-program", Vec::new())],
            _ => {
                let text = format!("fetched {} as {}", link.url(), login.unwrap_or("-"));
                vec![forge.print(&text, Spec::shell(&format!("echo '{text}'")))]
            }
        }),
        forge_login: Arc::new(move |link| match link.service {
            forge::Service::Gitea => Some(forge_login.print(
                r#"[{"name":"cb","url":"https://codeberg.org","default":"false"}]"#,
                Spec::default(),
            )),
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
                        *spec = forge_progress.print(&output.to_string(), spec.clone());
                    }
                    specs
                }
                _ => vec![fails()],
            }
        }),
        slack_wait: SLACK_WAIT.get(),
        turn_grace: GRACE.get(),
        slack: Arc::new(move |link| {
            let state = slack.lock().unwrap().clone();
            let echo = |text: String, exit: i32| {
                let shown = Spec::shell(&format!("echo '{text}'; exit {exit}"));
                slack_printer.print_then_exit(&text, exit, shown)
            };
            let missing = Spec::direct("malakt-mahoz-no-such-program", Vec::new());
            match state.as_str() {
                "missing" => vec![missing],
                "hang" => vec![Spec::shell("sleep 30")],
                "not_authed" => vec![echo(r#"{"ok":false,"error":"not_authed"}"#.into(), 1)],
                "gone" => vec![echo("q7xk2mvp".into(), 127)],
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
        agents: Arc::new(move |_| Some(agents.lock().unwrap().clone())),
        whoami: Arc::new(move |_| match &*account.lock().unwrap() {
            Some(login) => vec![fails(), whoami.print(login, Spec::default())],
            None => vec![fails()],
        }),
        gh_progress: Arc::new(move |link| {
            let mut specs = malakt_ai::watch::commands(link);
            let value = progress.lock().unwrap().clone();
            match value {
                Value::Null => vec![fails()],
                Value::String(s) if s == "missing" => {
                    vec![Spec::direct("malakt-mahoz-no-such-program", Vec::new())]
                }
                value => {
                    let outputs = [value, inline.lock().unwrap().clone()];
                    for (spec, output) in specs.iter_mut().zip(outputs.iter()) {
                        *spec = gh_progress.print(&output.to_string(), spec.clone());
                    }
                    specs
                }
            }
        }),
        files: world.files.path().to_path_buf(),
        staged: world.files.path().join("staged"),
        warming: world.warming.clone(),
        refreshed: Arc::default(),
    };
    let world = World {
        config: Some(config.clone()),
        ..world
    };
    cx.update(|cx| {
        malakt_mahoz::init_with(store, config, cx);
        wait_for_rooms(cx);
    });
    world
}

#[derive(Clone)]
struct Printer {
    dir: Arc<tempfile::TempDir>,
    printed: Arc<std::sync::atomic::AtomicUsize>,
}

impl Default for Printer {
    fn default() -> Self {
        Self {
            dir: Arc::new(tempfile::tempdir().unwrap()),
            printed: Arc::default(),
        }
    }
}

impl Printer {
    fn print(&self, text: &str, shown_as: Spec) -> Spec {
        self.print_then_exit(text, 0, shown_as)
    }

    fn print_then_exit(&self, text: &str, exit: i32, shown_as: Spec) -> Spec {
        let n = self
            .printed
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let path = self.dir.path().join(n.to_string());
        std::fs::write(&path, format!("{text}\n")).unwrap();
        let path = path.to_string_lossy();
        let light = if cfg!(windows) {
            let line = format!("type \"{path}\" & exit {exit}");
            Spec::direct("cmd", vec!["/C".into(), line])
        } else {
            let line = format!("cat '{path}'; exit {exit}");
            Spec::direct("sh", vec!["-c".into(), line])
        };
        Spec {
            display: shown_as.display,
            mark: shown_as.mark,
            ..light
        }
    }
}

fn fails() -> Spec {
    if cfg!(windows) {
        Spec::direct("cmd", vec!["/C".into(), "exit 1".into()])
    } else {
        Spec::direct("false", Vec::new())
    }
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

fn handle(cx: &mut TestAppContext, at: malakt_mahoz::ipc::WinRef) -> gpui_kit::AnyWindowHandle {
    cx.update(|cx| malakt_mahoz::ipc::local_window(at, cx))
        .expect("う話であるしかしその当時")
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

fn fake_agent(cx: &mut TestAppContext, fake: &std::path::Path, script: impl AsRef<[u8]>) {
    executable::write(fake, script);
    let program = fake.to_string_lossy().into_owned();
    cx.update(|cx| ai::shared(cx).update(cx, |s, _| s.agent_program = Some(program.clone())));
}

fn chat(
    cx: &mut TestAppContext,
    key: &str,
) -> (World, AnyWindowHandle, Entity<MainView>, Entity<AiPane>) {
    chat_with(cx, Store::open_in_memory().unwrap(), key)
}

fn start_keyed(cx: &mut TestAppContext, store: Store, key: &str) -> World {
    let world = start_with(cx, store);
    world.keys.set(Provider::Claude, key).unwrap();
    world
}

fn chat_with(
    cx: &mut TestAppContext,
    store: Store,
    key: &str,
) -> (World, AnyWindowHandle, Entity<MainView>, Entity<AiPane>) {
    let world = start_keyed(cx, store, key);
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    (world, window, view, pane)
}

fn say(cx: &mut TestAppContext, window: AnyWindowHandle, pane: &Entity<AiPane>, text: &str) {
    if cx.update(|cx| pane.read(cx).settings_open) {
        click(cx, window, "ai-settings-toggle");
    }
    common::say(cx, window, pane, text);
}

fn open_settings(cx: &mut TestAppContext, window: AnyWindowHandle, pane: &Entity<AiPane>) {
    if !cx.update(|cx| pane.read(cx).settings_open) {
        menu(cx, window, 0);
    }
}

fn pick_service(cx: &mut TestAppContext, window: AnyWindowHandle, provider: Provider) {
    click(cx, window, "ai-service-open");
    let label = &provider.full_label().replace('　', " ");
    input(cx, window, label);
    let ix = read(cx, |s| {
        malakt_mahoz::ai_pick::entries(malakt_mahoz::ai_pick::Kind::Service, label, s)
            .iter()
            .position(|e| *e == malakt_mahoz::ai_pick::Entry::Service(provider))
    })
    .unwrap();
    click(cx, window, ("ai-service-row", ix));
}

fn menu(cx: &mut TestAppContext, window: AnyWindowHandle, n: usize) {
    click(cx, window, "ai-menu");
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

fn tool_reply(id: &str, name: &str, input: Value) -> Value {
    json!({"stop_reason": "tool_use", "content": [
        {"type": "text", "text": "た時ばか"},
        {"type": "tool_use", "id": id, "name": name, "input": input},
    ]})
}

fn all_tasks(cx: &mut TestAppContext) -> Vec<malakt_core::Task> {
    store(cx, |s| s.tasks(Scope::All, &TaskFilter::default()).unwrap())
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
    press(cx, window, "enter");
    let items = read(cx, |s| s.items.clone());
    assert_eq!(items[0], Item::User("吾輩はここで始".into()));
    let unsent = ai::NoKey::Send.text(read(cx, |s| s.provider));
    assert!(matches!(&items[1], Item::Error(e) if e.contains(&unsent)));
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
    click_input_press(cx, window, "ai-key-edit", "sk-ant-other", "escape");
    ui(cx, window, |window, _| {
        assert!(window.try_find("ai-key-input").is_none());
        assert!(window.find("ai-key-state").visible());
    });
    assert_eq!(
        world.keys.get(Provider::Claude).unwrap().as_deref(),
        Some("sk-ant-test-12345678")
    );
    click_input_press(cx, window, "ai-key-edit", "sk-ant-next-87654321", "enter");
    assert_eq!(
        world.keys.get(Provider::Claude).unwrap().as_deref(),
        Some("sk-ant-next-87654321")
    );
    assert!(!found(cx, window, "ai-key-input"));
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

    click(cx, window, "ai-key-delete");
    assert_eq!(world.keys.get(Provider::Claude).unwrap(), None);
    assert_eq!(read(cx, |s| s.key.clone()), KeyState::Missing);
}

#[gpui_kit::test]
fn chatgpt_switches_refused_one_after_another_are_both_taken_off(cx: &mut TestAppContext) {
    let world = start(cx);
    let mut account = malakt_ai::chatgpt::Account::for_this_pc();
    account.client_id = Some("oaiapp_r4vw8kzn".into());
    account.email = Some("qm9z4s7s@ij8nrifm.example".into());
    account.refresh_token = Some("rt_test".into());
    account.save(&*world.keys).unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    menu(cx, window, 0);
    pick_service(cx, window, Provider::ChatGpt);
    wait(cx, "ものを見たしかも", |s| {
        s.key != KeyState::Unknown
    });
    cx.update(|cx| {
        ai::shared(cx).update(cx, |s, cx| {
            s.set_model("gpt-6.3-astra", cx);
            s.set_model_param("fast", "true", cx);
            s.set_model_param("persistent", "true", cx);
        })
    });

    world.fail("400 service_tier");
    world.fail("400 persistent");
    world.reply(json!({"status": "completed", "output": [
        {"type": "message", "content": [{"type": "output_text", "text": "は記憶して"}]},
    ]}));
    say(cx, window, &pane, "名前はまだ無い");
    wait(cx, "かしその当", |s| !s.busy);

    let sent = world.sent();
    let switches: Vec<(bool, bool)> = sent
        .iter()
        .map(|(_, _, body)| {
            (
                body["service_tier"] == "fast",
                !body["reasoning"]["experimental"]["persistent"].is_null(),
            )
        })
        .collect();
    assert_eq!(switches, [(true, true), (false, true), (false, false)]);
    assert_eq!(
        read(cx, |s| s.items.last().cloned()),
        Some(Item::Assistant("は記憶して".into()))
    );
}

#[gpui_kit::test]
fn chatgpt_uses_the_account_and_chatgpt_api_uses_the_api_key(cx: &mut TestAppContext) {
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
    pick_service(cx, window, Provider::ChatGpt);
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
    pick_service(cx, window, Provider::OpenAi);
    wait(cx, "ものを見たしかも", |s| {
        s.key != KeyState::Unknown
    });
    assert_eq!(
        read(cx, |s| s.key.clone()),
        KeyState::Present {
            masked: "••••5678".into(),
            source: Source::Keychain
        }
    );
    ui(cx, window, |window, _| {
        assert!(window.find("ai-key-state").visible());
        assert!(window.try_find("ai-chatgpt-state").is_none());
        assert!(window.try_find("ai-chatgpt-sign-in").is_none());
    });
    assert_eq!(Provider::ChatGpt.full_label(), "ChatGPT　サブスク");
    assert_eq!(Provider::OpenAi.full_label(), "ChatGPT　API");
    world.reply(json!({"status": "completed", "output": [
        {"type": "message", "content": [{"type": "output_text", "text": "恐ろ"}]},
    ]}));
    say(cx, window, &pane, "名前はまだ無い。");
    wait(cx, "かしその当", |s| !s.busy);
    let sent = world.sent();
    assert_eq!(sent.len(), 3);
    let (url, headers, body) = &sent[2];
    assert_eq!(url, "https://api.openai.com/v1/responses");
    assert!(headers.contains(&("authorization".into(), "Bearer sk-proj-12345678".into())));
    assert_eq!(body["store"], false);
    assert!(body.get("stream").is_none());
    assert!(body.get("messages").is_none());
    assert_eq!(body["tools"][0]["type"], "function");
    assert_eq!(
        read(cx, |s| s.items.last().cloned()),
        Some(Item::Assistant("恐ろ".into()))
    );

    open_settings(cx, window, &pane);
    pick_service(cx, window, Provider::ChatGpt);
    wait(cx, "ものを見たしかも", |s| {
        matches!(
            s.key,
            KeyState::Present {
                source: Source::ChatGpt,
                ..
            }
        )
    });
    click(cx, window, "ai-chatgpt-sign-out");
    wait(cx, "しかもあとで聞く", |s| {
        s.key == KeyState::Missing
    });
    assert!(!malakt_ai::chatgpt::Account::load(&*world.keys)
        .unwrap()
        .unwrap()
        .signed_in());
    ui(cx, window, |window, _| {
        assert!(window.find("ai-chatgpt-sign-in").visible());
        assert!(window.find("ai-chatgpt-error").visible());
        assert!(window.try_find("ai-key-state").is_none());
    });
}

#[gpui_kit::test]
fn the_ai_creates_a_task_and_the_list_updates(cx: &mut TestAppContext) {
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "sk-ant-1");
    let (window, view) = open(cx, wide());
    click(cx, window, "nav-all");
    let pane = open_chat(cx, window, &view);

    world.tool(
        "toolu_1",
        "create_task",
        json!({"title": "たそうだこ", "due": "2026-12-01", "priority": "high"}),
    );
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
                state: ToolState::Done,
                tab: None,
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
    assert!(visible(cx, window, ("ai-tool", 2usize)));

    let sent = world.sent();
    assert_eq!(sent.len(), 2);
    let (url, headers, first) = &sent[0];
    assert_eq!(url, "https://api.anthropic.com/v1/messages");
    assert!(headers.contains(&("x-api-key".into(), "sk-ant-1".into())));
    assert_eq!(first["model"], "claude-opus-5-6");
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
    let (world, window, _view, pane) = chat(cx, "sk-ant-1");

    world.reply(json!({"stop_reason": "max_tokens", "content": [
        {"type": "text", "text": "う人間中で一番"},
    ]}));
    world.reply(json!({"stop_reason": "max_tokens", "content": [
        {"type": "text", "text": "獰悪な種。"},
        {"type": "tool_use", "id": "toolu_cut", "name": "create_task", "input": {}},
    ]}));
    world.tool("toolu_1", "create_task", json!({"title": "たそうだこ"}));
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
                state: ToolState::Done,
                tab: None,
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
    let (world, window, _view, pane) = chat(cx, "sk-ant-1");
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
fn a_depth_the_model_refuses_is_dropped_and_the_message_is_sent_again(cx: &mut TestAppContext) {
    let (world, window, _view, pane) = chat(cx, "sk-ant-1");
    let shared = session(cx);
    cx.update(|cx| shared.update(cx, |s, cx| s.set_effort(Effort::High, cx)));

    world.fail(&malakt_ai::reply::describe(
        400,
        "This model does not support the effort parameter.",
    ));
    world.reply(text_reply("泣いていた。"));
    say(cx, window, &pane, "泣いていた");

    let items = read(cx, |s| s.items.clone());
    assert_eq!(items.last(), Some(&Item::Assistant("泣いていた。".into())));
    let sent = world.sent();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0].2["output_config"]["effort"], "high");
    assert!(!sent[1].2.to_string().contains("\"effort\":\"high\""));
}

#[gpui_kit::test]
fn a_miscalled_tool_tells_the_bot_the_reason_and_the_user_a_plain_one(cx: &mut TestAppContext) {
    let (world, window, _view, pane) = chat(cx, "sk-ant-1");
    world.tool("t1", "get_task", json!({}));
    world.tool("t2", "read_context_pool", json!({}));
    world.reply(text_reply("泣いていた。"));
    say(cx, window, &pane, "泣いていた");

    let items = read(cx, |s| s.items.clone());
    let states: Vec<&ToolState> = items
        .iter()
        .filter_map(|item| match item {
            Item::Tool { state, .. } => Some(state),
            _ => None,
        })
        .collect();
    let plain = ToolState::Failed(malakt_ai::tools::MISCALLED.into());
    assert_eq!(states, [&plain, &ToolState::Done]);
    let told = &world.sent()[1].2["messages"][2]["content"][0];
    assert_eq!(told["is_error"], true);
    assert!(told["content"].to_string().contains("id"), "{told}");
}

#[gpui_kit::test]
fn deleting_a_task_does_not_ask(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let task = store
        .create_task(None, &TaskDraft::titled("名前はまだ無い。"))
        .unwrap();
    let (world, window, _view, pane) = chat_with(cx, store, "k");
    world.tool("t1", "delete_task", json!({"id": task.id}));
    world.reply(text_reply("とんと見当がつかぬ。"));
    say(cx, window, &pane, "どこで生れたか");
    wait(cx, "どこで生れたか", |s| !s.busy);
    assert!(read(cx, |s| s.pending.is_none()));
    assert!(all_tasks(cx).is_empty());
}

#[gpui_kit::test]
fn deleting_asks_first_when_the_rule_says_to_ask(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let task = store
        .create_task(None, &malakt_core::TaskDraft::titled("名前はまだ無い。"))
        .unwrap();
    let (world, window, _view, pane) = chat_with(cx, store, "k");
    cx.update(|cx| db::shared(cx).update(cx, |db, _| ask_before_deleting(&mut db.store)));

    world.tool("t1", "delete_task", json!({"id": task.id}));
    world.reply(text_reply("は時々我々を捕えて。"));
    say(cx, window, &pane, "ャーニャー");
    let asked = read(cx, |s| {
        s.pending.as_ref().map(|p| (p.text.clone(), p.shell))
    });
    let (text, shell) = asked.expect("であったそ");
    assert!(text.contains("名前はまだ無い。"));
    assert!(!shell);
    assert_eq!(all_tasks(cx).len(), 1, "う話であるしかしそ");
    assert_eq!(world.sent().len(), 1);

    click(cx, window, "ai-deny");
    assert_eq!(all_tasks(cx).len(), 1);
    let items = read(cx, |s| s.items.clone());
    assert!(items.contains(&Item::Tool {
        summary: "タスクを削除".into(),
        state: ToolState::Denied,
        tab: None,
    }));
    let result = &world.sent()[1].2["messages"][2]["content"][0];
    assert_eq!(result["is_error"], true);
    assert_eq!(result["content"], "ユーザーが拒否しました");

    world.tool("t2", "delete_task", json!({"id": task.id}));
    world.reply(text_reply("削除しました。"));
    say(cx, window, &pane, "めじめした所で");
    click(cx, window, "ai-allow");
    assert!(all_tasks(cx).is_empty());
    assert!(!read(cx, |s| s.busy));

    let shared = session(cx);
    cx.update(|cx| shared.update(cx, |s, cx| s.set_arrange(false, cx)));
    let mut tasks = Vec::new();
    for title in ["a", "b"] {
        let made = cx.update(|cx| {
            db::shared(cx).update(cx, |db, _| {
                db.store
                    .create_task(None, &TaskDraft::titled(title))
                    .unwrap()
            })
        });
        tasks.push(made.id);
    }
    world.tool("t3", "delete_task", json!({"id": tasks[0]}));
    world.tool("t4", "delete_task", json!({"id": tasks[1]}));
    world.reply(text_reply("2 つ削除しました。"));
    say(cx, window, &pane, "a と b は時々我");
    click(cx, window, "ai-allow-always");
    assert!(all_tasks(cx).is_empty(), "2 た時ばかりは何だかフワ");
    assert!(read(cx, |s| s.pending.is_none()));
    assert_eq!(
        read(cx, |s| s.allowed.clone()),
        vec!["delete_task".to_owned()]
    );
}

#[gpui_kit::test]
fn shell_commands_run_after_confirmation(cx: &mut TestAppContext) {
    let (world, window, _view, pane) = chat(cx, "k");
    open_shell(cx, window);

    world.tool(
        "t1",
        "run_shell",
        json!({"command": "echo hello-shell", "explain": "q7xk2mvp"}),
    );
    world.reply(text_reply("ていた事だ。"));
    say(cx, window, &pane, "echo して");
    let pending = read(cx, |s| {
        s.pending.as_ref().map(|p| (p.text.clone(), p.shell))
    });
    let (text, shell) = pending.expect("であったそ");
    assert!(text.contains("echo hello-shell"));
    assert!(shell);
    assert!(read(cx, |s| s.shell.is_empty()), "られてぷうわりと浮");

    click(cx, window, "ai-allow");
    wait(cx, "じめした所でニャーニャー泣い", |s| {
        !s.busy
    });
    let lines = read(cx, |s| s.shell.clone());
    assert_eq!(lines[0].kind, LineKind::Command);
    assert_eq!(lines[0].text, cmd_line("echo hello-shell"));
    assert!(lines
        .iter()
        .any(|l| l.kind == LineKind::Out && l.text.trim() == "hello-shell"));
    assert!(visible(cx, window, ("ai-shell-line", 0usize)));
    let result = world.sent()[1].2["messages"][2]["content"][0]["content"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(result.contains("終了コード: 0"));
    assert!(result.contains("hello-shell"));

    world.tool(
        "t2",
        "run_shell",
        json!({"command": "echo second", "explain": "q7xk2mvp"}),
    );
    world.tool("t3", "run_shell", json!({"command": "echo third"}));
    world.reply(text_reply("時ばか。"));
    say(cx, window, &pane, "もう 2 回");
    click(cx, window, "ai-allow-always");
    wait(cx, "2 いうのは時々", |s| !s.busy);
    let lines = read(cx, |s| s.shell.clone());
    assert!(lines.iter().any(|l| l.text == cmd_line("echo third")));
    assert!(read(cx, |s| s.pending.is_none()));
    click(cx, window, "ai-new-chat");
    assert!(read(cx, |s| s.allowed.is_empty()));
    assert!(read(cx, |s| s.items.is_empty()));
}

#[gpui_kit::test]
fn the_ai_terminal_opens_only_when_asked(cx: &mut TestAppContext) {
    let (world, window, _view, pane) = chat(cx, "k");
    assert_eq!(read(cx, |s| s.shell_place), ShellPlace::Closed);
    ui(cx, window, |window, _| {
        assert!(
            window.try_find("ai-shell").is_none(),
            "書生という人間中で一番"
        );
    });

    world.tool(
        "t1",
        "run_shell",
        json!({"command": "echo hidden-run", "explain": "q7xk2mvp"}),
    );
    world.reply(text_reply("ていた事だ。"));
    say(cx, window, &pane, "echo して");
    click(cx, window, "ai-allow");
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
    click(cx, window, ("ai-tools-shell", at));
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
    let (world, window, _view, pane) = chat(cx, "k");

    world.tool(
        "t1",
        "run_shell",
        json!({"command": "claude -p --model sonnet --effort xhigh 'issue を調べて'"}),
    );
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
    assert!(result.contains("run_agents"), "{result}");
    assert!(result.contains("claude"), "{result}");
}

fn assert_stopped_notice(item: Option<&Item>, asked: std::time::Instant) {
    let longest = asked.elapsed().as_secs() as i64;
    let Some(Item::Notice(notice)) = item else {
        panic!("中止の通知がない: {item:?}");
    };
    let timed = (1..=longest)
        .filter_map(|seconds| malakt_core::view::chat_elapsed_label(seconds * 1000))
        .any(|label| *notice == format!("中止しました　{label}"));
    assert!(
        timed || notice == "中止しました。",
        "{longest} 秒以内の中止の通知ではない: {notice}"
    );
}

#[gpui_kit::test]
fn ctrl_c_kills_the_running_command(cx: &mut TestAppContext) {
    let (world, window, _view, pane) = chat(cx, "k");
    open_shell(cx, window);

    let command = if cfg!(windows) {
        "ping -n 120 127.0.0.1"
    } else {
        "sleep 120"
    };
    world.tool(
        "t1",
        "run_shell",
        json!({"command": command, "explain": "q7xk2mvp"}),
    );
    let asked = std::time::Instant::now();
    say(cx, window, &pane, "待って");
    click(cx, window, "ai-allow");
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
    assert_stopped_notice(items.last(), asked);
    assert!(items.contains(&Item::Tool {
        summary: format!("コマンドを実行: {command}").into(),
        state: ToolState::Failed("中止しました".into()),
        tab: None,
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

fn told_now(text: &str) -> bool {
    let today = malakt_core::view::today();
    text.contains(&format!("今は {today} ")) && text.contains("曜日 ") && text.contains(" UTC")
}

#[gpui_kit::test]
fn every_turn_tells_the_bot_the_local_date_weekday_time_and_time_zone(cx: &mut TestAppContext) {
    let (world, window, _view, pane) = chat(cx, "k");
    world.reply(text_reply("のを見た。"));
    say(cx, window, &pane, "吾輩は猫である");
    wait(cx, "名前はまだ無い", |s| !s.busy);
    world.reply(text_reply("のを見た。"));
    say(cx, window, &pane, "名前はまだ無い");
    wait(cx, "吾輩は猫", |s| !s.busy);
    let sent = world.sent();
    assert_eq!(sent.len(), 2);
    let system = sent[1].2["system"][0]["text"].as_str().unwrap();
    assert!(
        system.contains("whichever of that hour and 12 hours later comes next from now"),
        "{system}"
    );
    assert!(!system.contains(&malakt_core::view::today()), "{system}");
    assert_eq!(sent[0].2["system"], sent[1].2["system"]);
    let messages = sent[1].2["messages"].as_array().unwrap();
    for at in [0, 2] {
        let text = messages[at]["content"][0]["text"].as_str().unwrap();
        assert!(told_now(text), "{text}");
    }
    assert_eq!(
        messages[0]["content"][0]["text"],
        sent[0].2["messages"][0]["content"][0]["text"]
    );
}

#[gpui_kit::test]
fn the_stop_button_cancels_a_pending_confirmation(cx: &mut TestAppContext) {
    let (world, window, _view, pane) = chat(cx, "k");
    world.tool(
        "t1",
        "run_shell",
        json!({"command": "echo never", "explain": "q7xk2mvp"}),
    );
    say(cx, window, &pane, "実行して");
    assert!(read(cx, |s| s.pending.is_some()));
    click(cx, window, "ai-stop");
    assert!(read(cx, |s| !s.busy && s.pending.is_none()));
    assert!(read(cx, |s| s.shell.is_empty()), "時ばかりは何だかフワフ");
}

#[gpui_kit::test]
fn the_github_account_is_read_from_gh(cx: &mut TestAppContext) {
    let (world, window, _view, pane) = chat(cx, "k");
    open_settings(cx, window, &pane);
    ui(cx, window, |window, cx| {
        window.scroll(
            "ai-key-state",
            ScrollDelta::Pixels(point(px(0.), px(-3000.))),
            cx,
        )
    });

    click(cx, window, "ai-github-read");
    wait(cx, "である吾輩は猫である名", |s| {
        *s.github() == GithubAccount::Missing
    });
    assert!(visible(cx, window, "ai-github-account"));

    *world.account.lock().unwrap() = Some("cse85tc2".into());
    click(cx, window, "ai-github-read");
    wait(cx, "である吾輩は猫である名", |s| {
        *s.github() == GithubAccount::Login("cse85tc2".into())
    });
    assert_eq!(read(cx, |s| s.shell.len()), 0);

    world.reply(text_reply("はい"));
    say(cx, window, &pane, "自分のレビュー待ちは？");
    wait(cx, "かしその当", |s| !s.busy);
    let body = world.sent()[0].2.to_string();
    assert!(body.contains(&malakt_ai::github::account_note("cse85tc2")));
}

#[gpui_kit::test]
fn github_links_are_fetched_before_sending(cx: &mut TestAppContext) {
    let (world, window, _view, pane) = chat(cx, "k");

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

    world.tool(
        "t1",
        "github_fetch",
        json!({"url": "https://github.com/o/r/pull/4"}),
    );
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
    let (world, window, _view, pane) = chat(cx, "k");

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
    assert!(lines
        .iter()
        .any(|l| l.text.contains("Bitbucket の公開の API を読みます")));
}

#[gpui_kit::test]
fn a_repository_without_its_command_says_the_command_is_missing(cx: &mut TestAppContext) {
    let (world, window, _view, pane) = chat(cx, "k");
    world.tool(
        "t1",
        "repo_fetch",
        json!({"url": "svn://svn.ij8nrifm.example/repo/trunk/a.c"}),
    );
    world.reply(text_reply("読めませんでした。"));
    say(cx, window, &pane, "svn である名前はまだ");
    wait(cx, "かったただ", |s| !s.busy);
    assert!(read(cx, |s| s.pending.is_none()));
    let result = world.sent()[1].2["messages"]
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
    let (world, window, _view, pane) = chat(cx, "k");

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

    world.tool(
        "t1",
        "slack_fetch",
        json!({"url": "https://v45vilpg.slack.com/archives/C0123ABCD/p1700000111000200?thread_ts=1700000000.123456&cid=C0123ABCD"}),
    );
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

    world.tool(
        "t2",
        "slack_fetch",
        json!({"url": "https://evil.example/archives/C0123ABCD/p1700000000123456"}),
    );
    world.reply(text_reply("読めませんでした。"));
    let before = read(cx, |s| s.shell.len());
    say(cx, window, &pane, "これも");
    wait(cx, "かったただ", |s| !s.busy);
    assert_eq!(read(cx, |s| s.shell.len()), before);
}

#[gpui_kit::test]
fn a_request_stopped_while_reading_a_link_stays_in_the_conversation(cx: &mut TestAppContext) {
    const URL: &str = "https://v45vilpg.slack.com/archives/C0123ABCD/p1700000000123456";
    let (world, window, _view, pane) = chat(cx, "k");

    *world.slack.lock().unwrap() = "slow".into();
    say(cx, window, &pane, &format!("{URL} をタスクにして"));
    wait(cx, "Slack がつかぬ何で", |s| s.command_running());
    std::thread::sleep(Duration::from_millis(1100));
    click(cx, window, "ai-stop");
    wait(cx, "に載せ", |s| !s.busy && !s.command_running());
    assert!(world.sent().is_empty(), "ー泣いていた AI 浮いた時ばかり");
    let notice = read(cx, |s| s.items.last().cloned());
    let Some(Item::Notice(notice)) = notice else {
        panic!("れたかとんと見当がつかぬ: {notice:?}");
    };
    let elapsed = notice.strip_prefix("中止しました　").unwrap_or_default();
    assert!(elapsed.ends_with('秒'), "のを見たしかも: {notice}");
    let at = read(cx, |s| s.items.len()) - 1;
    assert!(visible(cx, window, ("ai-notice-elapsed", at)));

    world.slack.lock().unwrap().clear();
    world.reply(text_reply("られてぷうわりと浮い。"));
    say(cx, window, &pane, "猫である名前はまだ？");
    wait(cx, "かったただ", |s| !s.busy);
    assert!(visible(cx, window, ("ai-notice-elapsed", at)));
    assert!(!found(cx, window, ("ai-again", at)));
    let sent = world.sent();
    let messages = sent[0].2["messages"].to_string();
    assert!(
        messages.contains(&format!("{URL} をタスクにして")),
        "番獰悪な種族であったそ: {messages}"
    );
    assert!(
        messages.contains(malakt_ai::queue::STOPPED_NOTE),
        "なかったから AI いうのは: {messages}"
    );

    world.reply(text_reply("はい。"));
    say(cx, window, &pane, "を捕えて煮て食");
    wait(cx, "かったただ", |s| !s.busy);
    let messages = world.sent()[1].2["messages"].to_string();
    assert_eq!(messages.matches(malakt_ai::queue::STOPPED_NOTE).count(), 1);
}

#[gpui_kit::test]
fn provider_model_and_effort_are_chosen_in_settings(cx: &mut TestAppContext) {
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
    world.keys.set(Provider::OpenCodeGo, "oc_sk_1").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    menu(cx, window, 0);

    click(cx, window, "ai-model-open");
    click(cx, window, ("ai-model", 2usize));
    ui(cx, window, |window, cx| {
        assert!(window.try_find("ai-model-list").is_none());
        assert!(window.try_find_by_label("Claude Sonnet 5.6").is_some());
        assert!(window.try_find_by_label("claude-sonnet-5-6").is_none());
        window.click(common::effort_chip(Effort::High), cx);
    });
    assert_eq!(
        read(cx, |s| (s.model().to_owned(), s.effort)),
        ("claude-sonnet-5-6".into(), Effort::High)
    );
    world.reply(text_reply("はい"));
    say(cx, window, &pane, "泣いていた");
    let body = world.sent()[0].2.clone();
    assert_eq!(body["model"], "claude-sonnet-5-6");
    assert_eq!(body["output_config"], json!({"effort": "high"}));
    assert_eq!(body["fallbacks"], "default");

    open_settings(cx, window, &pane);
    click(cx, window, "ai-model-open");
    click_input(cx, window, "ai-model-input", "haiku 5.5");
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
            s.set_model("claude-sonnet-5-6", cx);
        })
    });
    assert_eq!(read(cx, |s| s.effort), Effort::High);
    cx.update(|cx| shared.update(cx, |s, cx| s.set_model("claude-haiku-5-5", cx)));
    assert_eq!(read(cx, |s| s.effort), Effort::Low);

    open_settings(cx, window, &pane);
    pick_service(cx, window, Provider::OpenCodeGo);
    assert_eq!(read(cx, |s| s.model().to_owned()), "glm-5.4");
    assert!(matches!(
        read(cx, |s| s.key.clone()),
        KeyState::Present { .. }
    ));
    assert_eq!(read(cx, |s| s.effort), Effort::Default);
    click(cx, window, common::effort_chip(Effort::High));
    assert_eq!(read(cx, |s| s.effort), Effort::High);
    world.reply(json!({"choices": [{"finish_reason": "stop", "message": {"content": "恐ろ"}}]}));
    click(cx, window, "ai-settings-toggle");
    click(cx, window, "ai-new-chat");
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
    assert_eq!(body["model"], "glm-5.4");
    assert_eq!(body["reasoning_effort"], "high");
    assert_eq!(body["stream"], true);
    assert_eq!(
        read(cx, |s| s.items.last().cloned()),
        Some(Item::Assistant("恐ろ".into()))
    );
    let mut fetched = world.fetched.lock().unwrap().clone();
    fetched.sort();
    assert_eq!(
        fetched,
        [
            "https://api.anthropic.com/v1/models?limit=100",
            "https://api.anthropic.com/v1/models?limit=100",
            "https://api.anthropic.com/v1/models?limit=100",
            "https://opencode.ai/inference/go/v1/models",
            malakt_ai::usage::GO_USAGE_URL,
        ]
    );

    assert_eq!(
        read(cx, |s| Effort::ALL.map(|e| s.effort_allowed(e))),
        [true, true, false, true, false, true]
    );
    open_settings(cx, window, &pane);
    assert!(!found(cx, window, common::effort_chip(Effort::Medium)));
    assert!(found(cx, window, common::effort_chip(Effort::Max)));
    assert_eq!(read(cx, |s| s.effort), Effort::High);
    let session = session(cx);
    cx.update(|cx| session.update(cx, |s, cx| s.set_effort(Effort::Medium, cx)));
    assert_eq!(read(cx, |s| s.effort_label()), Effort::Default.label());
    world.reply(json!({"choices": [{"finish_reason": "stop", "message": {"content": "名前は"}}]}));
    say(cx, window, &pane, "のは時々");
    let sent = world.sent();
    assert_eq!(sent.len(), 3);
    assert_eq!(sent[2].2.get("reasoning_effort"), None);
    assert_eq!(
        read(cx, |s| s.items.last().cloned()),
        Some(Item::Assistant("名前は".into()))
    );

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
                r#"{"claude:claude-haiku-5-5":"low","claude:claude-sonnet-5-6":"high","opencode-go:glm-5.4":"medium"}"#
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
    let (world, window, view, pane) = chat(cx, "k");
    open_shell(cx, window);
    world.reply(text_reply("はい"));
    say(cx, window, &pane, "泣いていた");

    shell_menu(cx, window, "別ウィンドウで開く");
    let shell_window = match read(cx, |s| s.shell_place) {
        ShellPlace::Window(at) => handle(cx, at),
        other => panic!("した感じがあったばかりであ: {other:?}"),
    };
    assert_eq!(cx.update(|cx| cx.windows().len()), 2);
    ui(cx, window, |window, _| {
        assert!(window.try_find("ai-shell").is_none(), "かりは何だかフ");
    });
    ui(cx, shell_window, |window, _| {
        assert!(window.find("ai-shell").visible());
    });
    shell_menu(cx, shell_window, "チャットの横に戻す");
    assert_eq!(read(cx, |s| s.shell_place), ShellPlace::Docked);
    assert_eq!(cx.update(|cx| cx.windows().len()), 1);

    menu(cx, window, 2);
    let chat_window = read(cx, |s| s.chat_window)
        .map(|at| handle(cx, at))
        .expect("いた事だけは記憶している吾輩");
    cx.update(|cx| assert!(!view.read(cx).ai_docked(cx)));
    assert!(!found(cx, window, "ai-chat"));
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
        let scale = malakt_mahoz::UI_SCALE;
        assert!(chat.right() <= px(1475.) && chat.right() >= px(1475. - 16.));
        let narrowest = px(malakt_mahoz::ai::CHAT_MIN_WIDTH * scale);
        assert!(chat.size.width >= narrowest - px(2.), "{chat:?}");
        assert!(
            chat.size.width < px(malakt_mahoz::ai::CHAT_WIDTH * scale),
            "{chat:?}"
        );
        let shell = window.find("ai-shell").bounds();
        assert_eq!(shell.origin.x, chat.origin.x);
        assert!(shell.origin.y > chat.origin.y);
        assert!(window.find("nav-home").visible());
        assert!(window.find("header-lock").visible());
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
        let scale = malakt_mahoz::UI_SCALE;
        assert!(chat.left() > px(2000. / 2.), "{chat:?}");
        let narrowest = px(malakt_mahoz::ai::CHAT_MIN_WIDTH * scale);
        assert!(chat.size.width >= narrowest - px(2.), "{chat:?}");
        assert!(shell.left() >= chat.right() - px(1.), "{chat:?} {shell:?}");
        assert!(shell.right() <= px(2000.) && shell.right() >= px(2000. - 16.));
        let usual = px(malakt_mahoz::ai::SHELL_WIDTH * scale);
        assert!((shell.size.width - usual).abs() <= px(2.), "{shell:?}");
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
            let bar = window.find("header-lock").bounds();
            assert!(chat.origin.y >= bar.origin.y + bar.size.height);
            assert_eq!(chat.origin.x + chat.size.width, px(width));
            assert!(chat.origin.x >= px(width) - px(475.));
            toggle_bots_in(window, cx);
        });
        cx.update(|cx| assert!(!view.read(cx).ai_open));
        open_chat(cx, window, &view);
        click(cx, window, "ai-close");
        cx.update(|cx| assert!(!view.read(cx).ai_open));
        assert!(!found(cx, window, "ai-chat"));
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
            assert!(chat.right() - x.right() < x.size.width, "{x:?} {chat:?}");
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
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
    let (window, view) = open(cx, size(px(1280.), px(720.)));
    let pane = open_chat(cx, window, &view);
    world.reply(text_reply("はい"));
    say(cx, window, &pane, "泣いていた");
    wait(cx, "かしその当", |s| !s.busy && s.items.len() >= 2);
    let shown = |cx: &mut TestAppContext| cx.update(|cx| pane.read(cx).chats_drawer);

    click(cx, window, "ai-chats");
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
    press(cx, window, "escape");
    assert!(!shown(cx));
    assert!(cx.update(|cx| view.read(cx).ai_open));
    assert!(!found(cx, window, "ai-chats-drawer"));
    click(cx, window, "ai-chats");
    ui(cx, window, |window, cx| {
        let shade = window.find("ai-chats-shade").bounds();
        window.click_at(
            "ai-chats-shade",
            point(shade.size.width - px(10.), px(10.)),
            cx,
        );
    });
    assert!(!shown(cx));
    click(cx, window, "ai-chats");
    assert!(shown(cx));
    click(cx, window, "ai-chats");
    assert!(!shown(cx));
    click(cx, window, "ai-chats");
    click(cx, window, ("ai-chat-row", 0usize));
    assert!(!shown(cx));
    assert!(cx.update(|cx| view.read(cx).ai_open));
    assert!(read(cx, |s| s.chats_shown));
}

#[gpui_kit::test]
fn the_chat_list_switches_bots_and_shows_the_last_message(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let first = store.ai_bots().unwrap().remove(0);
    let helper = store.create_ai_bot("t7xq3hvk", "").unwrap();
    let world = start_keyed(cx, store, "k");
    let (window, view) = open(cx, size(px(1280.), px(720.)));
    let pane = open_chat(cx, window, &view);
    world.reply(text_reply("はい、るしか\n2 行目"));
    say(cx, window, &pane, "泣いていた");
    wait(cx, "かしその当", |s| !s.busy && s.items.len() >= 2);
    let bot = |cx: &mut TestAppContext| read(cx, |s| s.bot.clone());
    assert_eq!(read(cx, |s| s.chats[0].preview.to_string()), "はい、るしか");

    click(cx, window, "ai-chats");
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
    click(cx, window, "ai-chats");
    click(cx, window, ("ai-side-bot", 0usize));
    assert_eq!(bot(cx).as_deref(), Some(first.id.as_str()));

    click(cx, window, "ai-chats");
    click_input(cx, window, "ai-chats-search", "るしか");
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
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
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
    assert!(visible(cx, window, "ai-chats-column"));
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
    assert!(visible(cx, window, "ai-chats-column"));
    click(cx, window, "ai-chats");
    assert!(!read(cx, |s| s.chats_shown));
    assert!(!found(cx, window, "ai-chats-column"));
    cx.run_until_parked();
    let saved: Value = serde_json::from_str(&setting(cx, "ai.ui").unwrap()).unwrap();
    assert_eq!(saved["chats_hidden"], json!(true));
    click(cx, window, "ai-chats");
    assert!(read(cx, |s| s.chats_shown));
}

#[gpui_kit::test]
fn a_locked_app_does_not_talk_to_the_ai(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    malakt_core::lock::enable(&mut store).unwrap();
    let world = start_keyed(cx, store, "k");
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
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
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
    let world = start_keyed(cx, store, "k");
    set_pull(&world, pull("OPEN", json!([]), json!([])));
    watched_task(cx, 1440);
    tick(cx, 58);
    assert_eq!(gh_runs(cx), 0);
    tick(cx, 2);
    assert_eq!(gh_runs(cx), 1);
}

#[gpui_kit::test]
fn progress_on_github_is_summarized_into_a_task_comment(cx: &mut TestAppContext) {
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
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
    set_pull(&world, pull("OPEN", comments, reviews));
    *world.inline.lock().unwrap() = json!([{"user": {"login": "qm9z4s7s"}, "body": "None いじめじめした", "created_at": "2026-11-25T01:00:10Z", "path": "src/login.rs", "line": 12}]);
    let summary = "qm9z4s7s 族であったそうだこの書、epjomkef う話であ push した。次は再レビュー。";
    world.tool(
        "t1",
        "add_comment",
        json!({"task_id": task, "body": summary}),
    );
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
}

#[gpui_kit::test]
fn a_bot_asked_by_a_github_check_runs_its_commands_without_asking(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let helper = store.create_ai_bot("t7xq3hvk", "").unwrap();
    let world = start_keyed(cx, store, "k");
    let task = watched_task(cx, 1440);
    set_pull(&world, pull("OPEN", json!([]), json!([])));
    tick(cx, 1);
    let comments = json!([{"author": {"login": "epjomkef"}, "body": "も思わなか", "createdAt": "2026-11-25T03:00:00Z"}]);
    set_pull(&world, pull("OPEN", comments, json!([])));
    world.tool(
        "a1",
        "ask_bot",
        json!({"bot_id": helper.id, "message": "吾輩は猫である"}),
    );
    world.tool("b1", "run_shell", json!({"command": "echo q7xk2mvp"}));
    world.reply(text_reply("名前はまだ無い。"));
    world.reply(text_reply("どこで生れたか"));
    cx.executor().advance_clock(Duration::from_secs(1440 * 60));
    wait(cx, "とんと見当がつかぬ", |s| {
        !s.busy && world.sent().len() == 4
    });
    assert!(read(cx, |s| s.pending.is_none()));
    let ran = world.sent()[2].2["messages"].to_string();
    assert!(ran.contains("q7xk2mvp"), "{ran}");
    assert!(cx.update(|cx| db::shared(cx).read(cx).store.task(&task).is_ok()));
}

#[gpui_kit::test]
fn a_merge_on_github_is_told_until_the_task_is_completed(cx: &mut TestAppContext) {
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
    let task = watched_task(cx, 1440);
    let comments = json!([{"author": {"login": "epjomkef"}, "body": "も思わなか", "createdAt": "2026-11-25T03:00:00Z"}]);
    set_pull(&world, pull("OPEN", comments.clone(), json!([])));
    tick(cx, 1);
    assert!(world.sent().is_empty());

    let mut merged = pull("MERGED", comments, json!([]));
    merged["mergedAt"] = json!("2026-11-27T00:00:00Z");
    set_pull(&world, merged);
    world.reply(text_reply("マージをコメントしました。"));
    tick(cx, 1440);
    let sent = world.sent();
    assert_eq!(sent.len(), 1);
    let message = sent[0].2["messages"][0]["content"][0]["text"]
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
    assert_eq!(world.sent().len(), 1);
    let seen = store(cx, |s| s.setting("ai.watch.seen").unwrap());
    assert_eq!(seen.as_deref(), Some("{}"));
}

#[gpui_kit::test]
fn the_periodic_check_runs_while_locked(cx: &mut TestAppContext) {
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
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
    world.tool(
        "t1",
        "add_comment",
        json!({"task_id": task, "body": summary}),
    );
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
fn the_periodic_check_asks_only_before_work_outside_its_instruction(cx: &mut TestAppContext) {
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
    let task = watched_task(cx, 60);
    set_pull(&world, pull("OPEN", json!([]), json!([])));
    tick(cx, 1);
    set_pull(&world, pull("CLOSED", json!([]), json!([])));
    world.tool("t1", "delete_task", json!({"id": task}));
    world.tool("t2", "run_shell", json!({"command": "echo never"}));
    world.reply(text_reply("削除しました。"));
    cx.executor().advance_clock(Duration::from_secs(60 * 60));
    allow_the_delete(cx);
    wait(cx, "とんと見当がつかぬ", |s| {
        !s.busy && world.sent().len() == 3
    });
    assert!(all_tasks(cx).is_empty());
    assert!(read(cx, |s| s.pending.is_none()));
    let sent = world.sent();
    assert_eq!(sent.len(), 3);
    let ran = &sent[2].2["messages"].as_array().unwrap().last().unwrap()["content"][0];
    assert_ne!(ran["is_error"], true, "{ran}");
    assert!(ran["content"].as_str().unwrap().contains("never"), "{ran}");
    let arrange = session(cx);
    cx.update(|cx| arrange.update(cx, |s, cx| s.set_arrange(false, cx)));
    let task = new_task(cx, "吾輩は猫である");
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    cx.update(|cx| db::shared(cx).update(cx, |db, _| ask_before_deleting(&mut db.store)));
    world.tool("t3", "delete_task", json!({"id": task}));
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
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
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
    world.tool(
        "t1",
        "add_comment",
        json!({"task_id": task, "body": summary}),
    );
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
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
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
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
    watched_task(cx, 60);
    set_pull(&world, json!("missing"));
    tick(cx, 1);
    let run = read(cx, |s| s.runs.last().cloned().unwrap());
    assert_eq!(run.kind, RunKind::Watch);
    assert!(run
        .error
        .as_deref()
        .is_some_and(|e| e.contains(malakt_ai::check::NO_GH)));
    assert!(world.sent().is_empty());
}

#[gpui_kit::test]
fn the_periodic_check_is_set_up_in_settings(cx: &mut TestAppContext) {
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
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
    click(cx, window, ("ai-watch-minutes", 720usize));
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
    click(cx, window, "ai-watch-now");
    wait(cx, "名前はまだ無", |s| !s.busy);
    assert!(visible(cx, window, "ai-watch-status"));
    assert_eq!(gh_runs(cx), 1);

    click(cx, window, "ai-watch");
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
    let (world, window, _view, pane) = chat(cx, "k");
    assert!(!read(cx, |s| s.auto_run));
    assert!(!found(cx, window, "ai-auto-badge"));

    world.tool(
        "t1",
        "run_shell",
        json!({"command": "echo first-auto", "explain": "q7xk2mvp"}),
    );
    world.reply(text_reply("実行しました。"));
    say(cx, window, &pane, "実行して");
    assert!(read(cx, |s| s.pending.is_some()));
    menu(cx, window, 0);
    click(cx, window, "ai-auto");
    wait(cx, "は書生という人間", |s| !s.busy);
    assert!(read(cx, |s| s.auto_run));
    assert!(read(cx, |s| s.shell.iter().any(|l| l.text == "first-auto")));
    assert!(visible(cx, window, "ai-auto-badge"));

    world.tool("t2", "create_task", json!({"title": "消すタスク"}));
    world.reply(text_reply("作りました。"));
    say(cx, window, &pane, "輩はこ");
    wait(cx, "思わなかっ", |s| !s.busy);
    let id = all_tasks(cx)[0].id.clone();
    world.tool("t3", "run_shell", json!({"command": "echo second-auto"}));
    world.tool("t4", "delete_task", json!({"id": id}));
    world.reply(text_reply("を見た、実行しました。"));
    say(cx, window, &pane, "生というのは時");
    wait(cx, "れてぷ", |s| !s.busy);
    assert!(read(cx, |s| s
        .shell
        .iter()
        .any(|l| l.text == "second-auto")));
    assert!(read(cx, |s| s.pending.is_none()));
    assert!(all_tasks(cx).is_empty());

    let saved = store(cx, |s| s.setting("ai.auto_run").unwrap());
    assert_eq!(saved.as_deref(), Some("1"));
    open_settings(cx, window, &pane);
    click(cx, window, "ai-auto");
    assert!(!found(cx, window, "ai-auto-badge"));
    world.tool(
        "t5",
        "run_shell",
        json!({"command": "echo third-auto", "explain": "q7xk2mvp"}),
    );
    say(cx, window, &pane, "のは時々");
    assert!(read(cx, |s| s.pending.is_some()));
    assert!(read(cx, |s| s.shell.iter().all(|l| l.text != "third-auto")));
}

#[gpui_kit::test]
fn the_periodic_check_runs_the_same_with_auto_run_on(cx: &mut TestAppContext) {
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
    let task = watched_task(cx, 60);
    let session = session(cx);
    cx.update(|cx| session.update(cx, |s, cx| s.set_auto_run(true, cx)));
    set_pull(&world, pull("OPEN", json!([]), json!([])));
    tick(cx, 1);
    set_pull(&world, pull("CLOSED", json!([]), json!([])));
    world.tool(
        "t0",
        "add_comment",
        json!({"task_id": task, "body": "名前はまだ無い。"}),
    );
    world.tool("t1", "delete_task", json!({"id": task}));
    world.tool("t2", "run_shell", json!({"command": "echo never"}));
    world.reply(text_reply("削除しました。"));
    cx.executor().advance_clock(Duration::from_secs(60 * 60));
    wait(cx, "とんと見当がつかぬ", |s| s.pending.is_some());
    assert!(comments_of(cx, &task)
        .iter()
        .any(|body| body == "名前はまだ無い。"));
    assert_eq!(all_tasks(cx).len(), 1);
    allow_the_delete(cx);
    wait(cx, "とんと見当がつかぬ", |s| {
        !s.busy && world.sent().len() == 4
    });
    assert!(read(cx, |s| s.pending.is_none()));
    assert!(all_tasks(cx).is_empty());
    let sent = world.sent();
    assert_eq!(sent.len(), 4);
    let ran = &sent[3].2["messages"].as_array().unwrap().last().unwrap()["content"][0];
    assert_ne!(ran["is_error"], true, "{ran}");
    assert!(ran["content"].as_str().unwrap().contains("never"), "{ran}");
}

fn type_line(cx: &mut TestAppContext, window: AnyWindowHandle, line: &str) {
    click_input_press(cx, window, "ai-shell-input", line, "enter");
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
    assert!(!found(cx, window, ("ai-shell-line", 0usize)));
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
    assert!(visible(cx, window, ("ai-shell-line", 4usize)));
    shell_menu(cx, window, "クリア（Ctrl+L）");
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
    click_input_press(cx, window, "ai-shell-input", command, "enter");
    wait(cx, "暗いじめじめした所", |s| s.command_running());
    let started = std::time::Instant::now();
    press(cx, window, "ctrl-c");
    wait(cx, "に載せ", |s| !s.busy && !s.command_running());
    assert!(started.elapsed() < Duration::from_secs(30));
    assert!(shell_texts(cx).iter().any(|l| l == "強制終了しました"));
    assert!(read(cx, |s| s.items.is_empty()), "めした所でニャーニャー泣");
}

fn new_task(cx: &mut TestAppContext, title: &str) -> String {
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let draft = TaskDraft::titled(title);
            let task = db.store.create_task(None, &draft).unwrap();
            cx.notify();
            task.id
        })
    })
}

#[gpui_kit::test]
fn a_new_task_is_arranged_by_the_ai(cx: &mut TestAppContext) {
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
    let (window, view) = open(cx, wide());
    click(cx, window, "nav-all");
    cx.run_until_parked();

    *world.github.lock().unwrap() = if cfg!(windows) {
        "; Start-Sleep -Milliseconds 500".into()
    } else {
        "; sleep 0.5".into()
    };
    let task = new_task(cx, "https://github.com/o/r/pull/7 のレビュー");
    wait(cx, "AI いる吾輩はこ", |s| !s.arranging.is_empty());
    assert_eq!(read(cx, |s| s.arranging.clone()), vec![task.clone()]);
    assert!(found(cx, window, ("ai-working", 0usize)));
    world.tool(
        "t1",
        "update_task",
        json!({"id": task, "title": "当時は何という PR のレビュー"}),
    );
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
    assert!(!found(cx, window, ("ai-working", 0usize)));

    cx.run_until_parked();
    assert_eq!(world.sent().len(), 2);
    let _ = view;
}

fn skills_in(
    cx: &mut TestAppContext,
    workspace: Option<&str>,
) -> Vec<malakt_core::skills::AiSkill> {
    cx.update(|cx| db::shared(cx).read(cx).store.ai_skills(workspace).unwrap())
}

fn without_default_skills(cx: &mut TestAppContext) {
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            for rule in db.store.ai_skills(None).unwrap() {
                if rule.preset.is_some() {
                    db.store.delete_ai_skill(&rule.id).unwrap();
                }
            }
            cx.notify();
        })
    });
}

fn add_skill(cx: &mut TestAppContext, workspace: Option<&str>, name: &str, body: &str) -> String {
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let skill = db.store.create_ai_skill(workspace, name, body).unwrap();
            cx.notify();
            skill.id
        })
    })
}

#[gpui_kit::test]
fn skills_written_in_settings_reach_the_ai(cx: &mut TestAppContext) {
    let (world, window, view, pane) = chat(cx, "k");
    without_default_skills(cx);
    let settings = |cx: &mut TestAppContext, open: bool| {
        ui(cx, window, |window, cx| {
            view.update(cx, |v, cx| {
                if open {
                    v.open_appearance(window, cx);
                    v.show_appearance_section(
                        malakt_mahoz::state::CustomizeSection::AiSkills,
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
    click(cx, window, "ai-skill-add");
    cx.run_until_parked();
    let rules = skills_in(cx, None);
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].name, "新規スキル");
    name_keeps_apart(cx, window, "ai-skill-name", ("ai-skill-on", 0usize));
    write_skill(cx, window, 0, "優先度", "PR のタスクは優先度を高にする");
    let rules = skills_in(cx, None);
    assert_eq!(rules[0].name, "優先度");
    assert_eq!(rules[0].body, "PR のタスクは優先度を高にする");
    click(cx, window, "ai-skill-add");
    cx.run_until_parked();
    write_skill(cx, window, 1, "整理", "説明は 3 行まで");
    let second = skills_in(cx, None)[1].id.clone();
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store
                .update_ai_skill(
                    &second,
                    &malakt_core::skills::SkillPatch {
                        enabled: Some(false),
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
    let first_rule = skills_in(cx, None)[0].id.clone();
    assert!(
        system.ends_with(&format!(
            "as is, without reading.\n- 優先度（ID: {first_rule}）: PR のタスクは優先度を高にする"
        )),
        "{system}"
    );

    settings(cx, true);
    click(cx, window, ("ai-skill-on", 0usize));
    assert!(!skills_in(cx, None)[0].enabled);
    settings(cx, false);
    world.reply(text_reply("はい。"));
    say(cx, window, &pane, "のは時々");
    wait(cx, "かしその当", |s| !s.busy && s.items.len() >= 4);
    let system = world.sent()[1].2["system"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(!system.contains(malakt_ai::tools::SKILLS_HEAD), "{system}");
    settings(cx, true);
    click(cx, window, ("ai-skill-on", 0usize));
    assert!(skills_in(cx, None)[0].enabled);
    settings(cx, false);

    settings(cx, true);
    click(cx, window, ("ai-skill-fold", 0usize));
    click(cx, window, ("ai-skill-delete", 0usize));
    let left = skills_in(cx, None);
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].name, "整理");
}

#[gpui_kit::test]
fn a_skill_reaches_the_ai_as_when_to_use_it(cx: &mut TestAppContext) {
    let (world, window, view, pane) = chat(cx, "k");
    without_default_skills(cx);
    let section = malakt_mahoz::state::CustomizeSection::AiSkills;
    open_section(cx, window, &view, section);
    click(cx, window, "ai-skill-add");
    cx.run_until_parked();
    ui(cx, window, |window, _| window.activate_window());
    input(cx, window, "h3nd8wzr");
    press(cx, window, "enter");
    click(cx, window, "ai-skill-about");
    input(cx, window, "吾輩は猫である");
    press(cx, window, "enter");
    click(cx, window, "ai-skill-body");
    input(cx, window, "名前はまだ無い");
    click(cx, window, ("ai-skill-fold", 0usize));
    let made = skills_in(cx, None).remove(0);
    assert_eq!(
        (&*made.name, &*made.description, &*made.body),
        ("h3nd8wzr", "吾輩は猫である", "名前はまだ無い")
    );
    click(cx, window, ("ai-skill-fold", 0usize));
    click(cx, window, ("ai-skill-fold", 0usize));
    assert_eq!(skills_in(cx, None), std::slice::from_ref(&made));
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.close_top_dialog(window, cx))
    });
    world.reply(text_reply("はい。"));
    say(cx, window, &pane, "泣いていた");
    wait(cx, "かしその当", |s| !s.busy && s.items.len() >= 2);
    let system = world.sent()[0].2["system"][0]["text"].to_string();
    let line = format!("- h3nd8wzr（ID: {}）: 吾輩は猫である", made.id);
    assert!(system.contains(&line), "{system}");
    assert!(!system.contains("名前はまだ無い"), "{system}");
}

#[gpui_kit::test]
fn a_pasted_skill_md_fills_the_open_skill(cx: &mut TestAppContext) {
    let _world = start(cx);
    without_default_skills(cx);
    let (window, view) = open(cx, wide());
    let section = malakt_mahoz::state::CustomizeSection::AiSkills;
    open_section(cx, window, &view, section);
    click(cx, window, "ai-skill-add");
    cx.run_until_parked();
    ui(cx, window, |window, _| window.activate_window());
    click(cx, window, "ai-skill-body");
    let text = "---\nname: h3nd8wzr\ndescription: 吾輩は猫である\n---\n名前はまだ無い";
    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text.into()));
    press(cx, window, "secondary-v");
    click(cx, window, "ai-skill-about");
    cx.run_until_parked();
    let read = |cx: &mut TestAppContext| {
        let skill = skills_in(cx, None).remove(0);
        (skill.name, skill.description, skill.body)
    };
    let filled = (
        "h3nd8wzr".to_owned(),
        "吾輩は猫である".to_owned(),
        "名前はまだ無い".to_owned(),
    );
    assert_eq!(read(cx), filled);
    click(cx, window, ("ai-skill-fold", 0usize));
    assert_eq!(read(cx), filled);
}

#[gpui_kit::test]
fn a_file_chosen_in_the_skills_settings_becomes_a_skill(cx: &mut TestAppContext) {
    let _world = start(cx);
    without_default_skills(cx);
    let (window, view) = open(cx, wide());
    let section = malakt_mahoz::state::CustomizeSection::AiSkills;
    open_section(cx, window, &view, section);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("h3nd8wzr.md");
    std::fs::write(&file, "吾輩は猫である").unwrap();
    drop_on(cx, window, "ai-skills-drop", vec![file.clone()]);
    let made = skills_in(cx, None).remove(0);
    assert_eq!((&*made.name, &*made.body), ("h3nd8wzr", "吾輩は猫である"));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "吾輩は猫である");
}

#[gpui_kit::test]
fn the_open_skill_keeps_inside_its_round_corners(cx: &mut TestAppContext) {
    use malakt_mahoz::theme::{self, Choice};
    let _world = start(cx);
    without_default_skills(cx);
    let workspace = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let workspace = db.store.create_workspace(None, "q7xk2mvp").unwrap();
            cx.notify();
            workspace.id
        })
    });
    let body = "吾輩は猫である。\n".repeat(40);
    for place in [None, Some(workspace.as_str())] {
        add_skill(cx, place, "h3nd8wzr", &body);
    }
    for in_workspace in [false, true] {
        let (window, view) = open(cx, wide());
        if in_workspace {
            ui(cx, window, |window, cx| {
                view.update(cx, |v, cx| {
                    v.open_workspace_settings(&workspace, window, cx)
                })
            });
            click(cx, window, "ws-skills");
        } else {
            let section = malakt_mahoz::state::CustomizeSection::AiSkills;
            open_section(cx, window, &view, section);
        }
        click(cx, window, ("ai-skill", 0usize));
        ui(cx, window, |window, _| {
            window.find("ai-skill-about");
            window.find("ai-skill-body");
        });
        for choice in [Choice::Light, Choice::Dark] {
            ui(cx, window, |window, cx| {
                theme::set(choice, window, cx).unwrap()
            });
            round_corners_show_what_is_around(cx, window, &format!("{in_workspace} {choice:?}"));
        }
    }
}

fn skill_folder(cx: &mut TestAppContext, tool: &str, name: &str, body: &str) -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    put_skill_file(home.path(), tool, name, body);
    let at = malakt_core::folders::Home::at(home.path());
    cx.update(|cx| malakt_mahoz::skill_folders::connect(Some(at), cx));
    cx.run_until_parked();
    home
}

fn put_skill_file(home: &std::path::Path, tool: &str, name: &str, body: &str) {
    let dir = home.join(tool).join("skills").join(name);
    std::fs::create_dir_all(&dir).unwrap();
    let text = format!("---\nname: {name}\ndescription: 名前はまだ無い。\n---\n{body}");
    std::fs::write(dir.join("SKILL.md"), text).unwrap();
}

#[gpui_kit::test]
fn a_skill_in_a_folder_reaches_the_bot_and_a_new_edit_does_so_in_the_next_message(
    cx: &mut TestAppContext,
) {
    let (world, window, view, pane) = chat(cx, "k");
    without_default_skills(cx);
    let home = skill_folder(cx, ".claude", "q7xk2m", "吾輩は猫である。");
    open_section(
        cx,
        window,
        &view,
        malakt_mahoz::state::CustomizeSection::AiSkills,
    );
    click(cx, window, ("ai-folder-skill", 0usize));
    ui(cx, window, |window, _| {
        window.find("ai-folder-skill-body");
        assert!(window.try_find("ai-skill-name").is_none());
        assert!(window.try_find(("ai-skill-delete", 0usize)).is_none());
    });
    for on in [false, true] {
        click(cx, window, ("ai-folder-skill-on", 0usize));
        let shown = cx.update(|cx| db::shared(cx).read(cx).store.folder_skills().unwrap());
        assert_eq!(shown[0].skill.enabled, on);
    }
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.close_top_dialog(window, cx));
    });
    let system = |n: usize| {
        let sent = world.sent()[n].2["system"][0]["text"].clone();
        sent.as_str().unwrap().to_owned()
    };
    world.reply(text_reply("はい。"));
    say(cx, window, &pane, "どこで生れたか");
    wait(cx, "1 つ目の返事", |s| !s.busy && s.items.len() >= 2);
    assert!(
        system(0).ends_with("- q7xk2m（ID: folder:q7xk2m）: 名前はまだ無い。"),
        "{}",
        system(0)
    );
    put_skill_file(home.path(), ".claude", "q7xk2m", "書生という人間");
    put_skill_file(home.path(), ".agents", "w3n8c5", "どこで生れたか");
    world.tool("t1", "list_ai_skills", json!({"ids": ["folder:q7xk2m"]}));
    world.reply(text_reply("はい。"));
    say(cx, window, &pane, "見当がつかぬ");
    wait(cx, "2 つ目の返事", |s| !s.busy && s.items.len() >= 5);
    assert!(system(1).contains("- w3n8c5（ID: folder:w3n8c5）"));
    let read = world.sent()[2].2["messages"].to_string();
    assert!(read.contains("書生という人間"), "{read}");
}

#[gpui_kit::test]
fn an_open_folder_skill_keeps_inside_its_round_corners(cx: &mut TestAppContext) {
    use malakt_mahoz::theme::{self, Choice};
    let _world = start(cx);
    without_default_skills(cx);
    let body = "吾輩は猫である。\n".repeat(40);
    let _home = skill_folder(cx, ".agents", "q7xk2m", &body);
    let (window, view) = open(cx, wide());
    let section = malakt_mahoz::state::CustomizeSection::AiSkills;
    open_section(cx, window, &view, section);
    click(cx, window, ("ai-folder-skill", 0usize));
    ui(cx, window, |window, _| {
        window.find("ai-folder-skill-body");
    });
    for choice in [Choice::Light, Choice::Dark] {
        ui(cx, window, |window, cx| {
            theme::set(choice, window, cx).unwrap()
        });
        round_corners_show_what_is_around(cx, window, &format!("{choice:?}"));
    }
}

#[gpui_kit::test]
fn escape_while_naming_a_skill_keeps_the_settings_open(cx: &mut TestAppContext) {
    let _world = start(cx);
    without_default_skills(cx);
    add_skill(cx, None, "た時", "た時ばかりは");
    let (window, view) = open(cx, wide());
    open_section(
        cx,
        window,
        &view,
        malakt_mahoz::state::CustomizeSection::AiSkills,
    );
    click(cx, window, ("ai-skill", 0usize));
    click_input_press(cx, window, "ai-skill-name", "がつかぬ", "escape");
    cx.run_until_parked();
    assert_eq!(skills_in(cx, None)[0].name, "た時");
    cx.update(|cx| assert_eq!(view.read(cx).modal, malakt_mahoz::state::Modal::Appearance));
    assert!(ui_find(cx, window, "ai-skill-name").is_none());
    press(cx, window, "escape");
    cx.update(|cx| assert_eq!(view.read(cx).modal, malakt_mahoz::state::Modal::None));
}

#[gpui_kit::test]
fn the_default_skill_is_removed_and_brought_back_in_settings(cx: &mut TestAppContext) {
    let (world, window, view, pane) = chat(cx, "k");
    let workspace = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let workspace = db.store.create_workspace(None, "仕事").unwrap();
            cx.notify();
            workspace.id
        })
    });
    add_skill(cx, None, "た時", "た時ばかりは");
    let given = skills_in(cx, None);
    assert_eq!(given.len(), 3);
    assert_eq!(given[0].name, "編集は表示の上で");
    assert_eq!(given[0].preset.as_deref(), Some("direct-edit"));
    assert!(given[0].enabled);

    world.reply(text_reply("はい。"));
    say(cx, window, &pane, "泣いていた");
    wait(cx, "かしその当", |s| !s.busy && s.items.len() >= 2);
    let system = world.sent()[0].2["system"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        system.contains(&format!(
            "- 編集は表示の上で（ID: {}）: 編集できるページや画面を作るとき\n",
            given[0].id
        )),
        "{system}"
    );

    open_section(
        cx,
        window,
        &view,
        malakt_mahoz::state::CustomizeSection::AiSkills,
    );
    assert!(!found(cx, window, ("ai-skill-restore", 0usize)));
    click(cx, window, ("ai-skill", 0usize));
    click(cx, window, ("ai-skill-delete", 0usize));
    let left = skills_in(cx, None);
    assert_eq!(left.len(), 2);
    assert_eq!(left[1].name, "た時");
    assert!(found(cx, window, ("ai-skill-restore", 0usize)));

    click(cx, window, ("ai-skill-restore", 0usize));
    cx.run_until_parked();
    let back = skills_in(cx, None);
    assert_eq!(back.len(), 3);
    assert_eq!(back[0].id, left[0].id);
    assert_eq!(back[2].name, given[0].name);
    assert_eq!(back[2].body, given[0].body);
    assert_eq!(back[2].preset.as_deref(), Some("direct-edit"));
    assert!(!found(cx, window, ("ai-skill-restore", 0usize)));

    click(cx, window, ("ai-skill", 2usize));
    click(cx, window, ("ai-skill-delete", 2usize));
    assert!(found(cx, window, ("ai-skill-restore", 0usize)));
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.close_top_dialog(window, cx);
            v.open_workspace_settings(&workspace, window, cx)
        });
    });
    click(cx, window, "ws-skills");
    assert!(ui_find(cx, window, "ai-skill-add").is_some());
    assert!(!found(cx, window, ("ai-skill-restore", 0usize)));
    assert_eq!(skills_in(cx, Some(&workspace)).len(), 0);
}

fn write_skill(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    ix: usize,
    name: &str,
    body: &str,
) {
    ui(cx, window, |window, _| window.activate_window());
    input(cx, window, name);
    press(cx, window, "enter");
    click(cx, window, "ai-skill-body");
    input(cx, window, body);
    click(cx, window, ("ai-skill-fold", ix));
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
        assert!(
            gap >= window.rem_size() * 0.25,
            "別段恐ろしいとも思わなか {gap:?}"
        );
    });
}

#[gpui_kit::test]
fn workspace_rules_reach_the_ai_in_that_workspace(cx: &mut TestAppContext) {
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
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
    without_default_skills(cx);
    add_skill(cx, None, "た時", "た時ばかりは");
    let (window, view) = open(cx, wide());

    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.open_workspace_settings(&workspace, window, cx)
        });
    });
    click(cx, window, "ws-skills");
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).sub_modal,
            Some(malakt_mahoz::state::SubModal::Skills)
        )
    });
    click(cx, window, "ai-skill-add");
    cx.run_until_parked();
    write_skill(cx, window, 0, "優先度", "PR のタスクは優先度を高にする");
    let own = skills_in(cx, Some(&workspace));
    assert_eq!(own.len(), 1);
    assert_eq!(own[0].body, "PR のタスクは優先度を高にする");
    assert!(skills_in(cx, None).iter().all(|r| r.name != "優先度"));
    press(cx, window, "escape");
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.sub_modal, None);
        assert!(matches!(
            v.modal,
            malakt_mahoz::state::Modal::WorkspaceSettings(_)
        ));
    });
    click(cx, window, "ws-settings-save");

    let pane = open_chat(cx, window, &view);
    world.reply(text_reply("はい。"));
    say(cx, window, &pane, "泣いていた");
    wait(cx, "かしその当", |s| !s.busy && s.items.len() >= 2);
    let system = world.sent()[0].2["system"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    let global = skills_in(cx, None)[0].id.clone();
    assert!(
        system.ends_with(&format!("- た時（ID: {global}）: た時ばかりは")),
        "{system}"
    );
    let first = world.sent()[0].2["messages"][0]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(!first.contains("ワークスペース「仕事」のスキル"), "{first}");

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
    let own_rule = own[0].id.clone();
    assert!(
        message.ends_with(&format!(
            "{}\nワークスペース「仕事」のスキル\n- 優先度（ID: {own_rule}）: PR のタスクは優先度を高にする",
            malakt_ai::tools::WORKSPACE_SKILLS_HEAD
        )),
        "{message}"
    );
    assert_eq!(
        second["messages"][0]["content"][0]["text"]
            .as_str()
            .unwrap(),
        first
    );

    world.tool("r1", "list_ai_skills", json!({"ids": [own_rule]}));
    world.reply(text_reply("はい。"));
    say(cx, window, &pane, "ここで始め");
    wait(cx, "かしその当", |s| !s.busy && s.items.len() >= 7);
    let read = world.sent()[3].2["messages"].to_string();
    assert!(read.contains("PR のタスクは優先度を高にする"), "{read}");
    assert_eq!(
        read.matches(malakt_ai::tools::WORKSPACE_SKILLS_HEAD)
            .count(),
        1
    );

    world.tool("r2", "list_ai_skills", json!({"ids": [own_rule]}));
    world.reply(text_reply("はい。"));
    say(cx, window, &pane, "のは時々");
    wait(cx, "かしその当", |s| !s.busy && s.items.len() >= 10);
    let read = world.sent()[5].2["messages"].to_string();
    assert_eq!(read.matches("前に読んだ中身と同じ").count(), 1, "{read}");
}

#[gpui_kit::test]
fn the_workspace_menu_opens_its_skills(cx: &mut TestAppContext) {
    let _world = start(cx);
    let workspace = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let workspace = db.store.create_workspace(None, "仕事").unwrap();
            cx.notify();
            workspace.id
        })
    });
    add_skill(cx, Some(&workspace), "優先度", "PR は高");
    add_skill(cx, None, "た時", "た時ばかりは");
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_workspace_skills(&workspace, window, cx))
    });
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(
            v.modal,
            malakt_mahoz::state::Modal::AiEditor(malakt_mahoz::state::AiEditor::Skills)
        );
    });
    let scope = |cx: &mut TestAppContext| {
        cx.update(|cx| view.read(cx).ai_settings.read(cx).skills_scope.clone())
    };
    assert_eq!(scope(cx).as_deref(), Some(workspace.as_str()));
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_workspace_skills(&workspace, window, cx))
    });
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_appearance(window, cx))
    });
    assert_eq!(scope(cx), None);
}

#[gpui_kit::test]
fn a_rejected_thinking_block_is_dropped_and_retried(cx: &mut TestAppContext) {
    let (world, window, _view, pane) = chat(cx, "k");
    world.reply(json!({"stop_reason": "end_turn", "content": [
        {"type": "thinking", "thinking": "", "signature": "sig"},
        {"type": "text", "text": "はい。"},
    ]}));
    say(cx, window, &pane, "泣いていた");
    wait(cx, "かしその当", |s| !s.busy && s.items.len() >= 2);

    add_skill(cx, None, "た時", "た時ばかりは");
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
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
    let session = session(cx);
    cx.update(|cx| session.update(cx, |s, cx| s.set_arrange(false, cx)));
    let task = new_task(cx, "に載せられてぷ");
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    click(cx, window, "nav-all");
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
    click(cx, window, ("ai-ref", 0usize));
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
    let (world, window, _view, pane) = chat(cx, "k");
    world.reply(text_reply("はい。"));
    ui(cx, window, |window, cx| {
        pane.update(cx, |pane, cx| pane.focus_input(window, cx));
        window.input("1 行目", cx);
        window.press("shift-enter", cx);
        window.input("2 行目", cx);
    });
    assert!(world.sent().is_empty());
    press(cx, window, "enter");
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
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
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
    world.tool(
        "t1",
        "update_task",
        json!({"id": task, "title": "当時は何という"}),
    );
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
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
    let task = new_task(cx, URL);
    world.tool(
        "t1",
        "update_task",
        json!({"id": task, "title": "何だかフワフワした感"}),
    );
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
        let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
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
fn a_failed_slack_read_says_why_and_keeps_what_ran(cx: &mut TestAppContext) {
    const URL: &str = "https://v45vilpg.slack.com/archives/C0123ABCD/p1700000000123456";
    for (state, reason, ran) in [
        ("missing", "Slack CLI が見つかりません", URL),
        (
            "not_authed",
            "Slack にサインインし直してください",
            "終了コード 1",
        ),
        ("hang", "Slack の読み取りが時間切れになりました", "sleep 30"),
        ("gone", "Slack CLI が見つかりません", "終了コード 127"),
    ] {
        SLACK_WAIT.set(Duration::from_secs(if state == "hang" { 1 } else { 5 }));
        let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
        *world.slack.lock().unwrap() = state.into();
        let task = new_task(cx, URL);
        wait(cx, "人間という", |s| {
            !s.busy && s.runs.iter().any(|run| run.error.is_some())
        });
        let run = read(cx, |s| s.runs_for(&task)[0].clone());
        assert_eq!(run.error.as_deref(), Some(reason), "{state}");
        assert!(run.detail.contains(URL), "{state}: {}", run.detail);
        assert!(run.detail.contains(ran), "{state}: {}", run.detail);
        cx.run_until_parked();
        let saved: Value = serde_json::from_str(&setting(cx, "ai.runs").unwrap()).unwrap();
        assert_eq!(saved[0]["detail"], json!(run.detail.to_string()), "{state}");
    }
}

#[gpui_kit::test]
fn a_failed_run_keeps_only_what_it_ran_itself(cx: &mut TestAppContext) {
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
    *world.github.lock().unwrap() = if cfg!(windows) {
        "; Start-Sleep -Milliseconds 500; exit 1".into()
    } else {
        "; sleep 0.5; exit 1".into()
    };
    let links = [
        "https://github.com/o/r/issues/3",
        "https://github.com/o/r/issues/4",
    ];
    let first = new_task(cx, links[0]);
    wait(cx, "吾輩は猫である", |s| {
        s.autos_running().len() == 1
    });
    let second = new_task(cx, links[1]);
    wait(cx, "名前はまだ無い", |s| {
        s.autos_running().len() == 2
    });
    wait(cx, "どこで生れたか", |s| {
        s.autos_running().is_empty() && s.runs.len() == 2
    });
    for (task, own, other) in [
        (&first, "issues/3", "issues/4"),
        (&second, "issues/4", "issues/3"),
    ] {
        let detail = read(cx, |s| s.runs_for(task)[0].detail.clone());
        assert!(detail.contains(own), "{detail}");
        assert!(detail.contains("終了コード 1"), "{detail}");
        assert!(!detail.contains(other), "{detail}");
    }
}

#[gpui_kit::test]
fn why_a_run_failed_is_kept_across_a_restart(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
    c: &mut TestAppContext,
) {
    const URL: &str = "https://v45vilpg.slack.com/archives/C8K3VQ7XWD/p1738261904573826";
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    let world = start_with(a, Store::open(&path).unwrap());
    world.keys.set(Provider::Claude, "k").unwrap();
    *world.slack.lock().unwrap() = "not_authed".into();
    let task = new_task(a, URL);
    wait(a, "吾輩は猫である", |s| {
        !s.busy && s.runs.iter().any(|run| run.error.is_some())
    });
    a.run_until_parked();
    let run = read(a, |s| s.runs_for(&task)[0].clone());
    assert_eq!(
        run.error.as_deref(),
        Some("Slack にサインインし直してください")
    );
    assert!(run.detail.contains(URL), "{}", run.detail);
    let saved = setting(a, "ai.runs");
    assert!(saved.is_some());

    for again in [b, c] {
        let _world = start_with(again, Store::open(&path).unwrap());
        again.run_until_parked();
        assert_eq!(
            read(again, |s| s.runs_for(&task)[0].clone()).detail,
            run.detail
        );
        assert_eq!(
            read(again, |s| s.runs_for(&task)[0].clone()).error,
            run.error
        );
        assert_eq!(setting(again, "ai.runs"), saved);
    }
}

#[gpui_kit::test]
fn a_slack_cli_that_does_not_finish_is_stopped(cx: &mut TestAppContext) {
    SLACK_WAIT.set(Duration::from_secs(1));
    const URL: &str = "https://v45vilpg.slack.com/archives/C0123ABCD/p1700000000123456";
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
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
            SLACK_WAIT.get().as_secs()
        )),
        "{message}"
    );
    assert!(read(cx, |s| !s.command_running()));
}

#[gpui_kit::test]
fn fetch_notes_never_reach_the_task(cx: &mut TestAppContext) {
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
    let task = new_task(cx, "https://github.com/o/r/pull/7");
    world.tool(
        "t1",
        "update_task",
        json!({
            "id": task,
            "title": "PR 7（題名は未確認）",
            "description": "PR: https://github.com/o/r/pull/7\n\n※取得できなかったため、未確認（吾輩はここで始めて）。",
        }),
    );
    world.reply(text_reply("たばかりで。"));
    wait(cx, "AI まだ無いどこ", |s| {
        !s.busy && !s.runs.is_empty()
    });
    assert_eq!(world.sent().len(), 2);
    let message = world.sent()[0].2["messages"][0]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(message.contains(malakt_ai::upkeep::ARRANGE), "{message}");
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
    let draft = TaskDraft::titled("https://github.com/o/r/issues/1");
    let old = store.create_task(None, &draft).unwrap();
    let world = start_keyed(cx, store, "k");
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
    let (world, window, _view, pane) = chat(cx, "k");
    for id in ["opencode-go", "gemini"] {
        let named = |p: &Provider| p.as_str() == id;
        let provider = Provider::ALL.into_iter().find(named).unwrap();
        world.keys.set(provider, "q7xk2mvp").unwrap();
    }
    ui(cx, window, |window, _| {
        assert!(window.find("ai-pick-model").visible());
    });
    let before = read(cx, |s| (s.effort, s.model().to_owned()));
    click(cx, window, "ai-pick-model");
    press_keys(cx, window, &["right", "escape"]);
    assert_eq!(read(cx, |s| s.effort), malakt_ai::Effort::ALL[1]);
    assert_ne!(read(cx, |s| s.effort), before.0);

    click(cx, window, "ai-pick-model");
    press_keys(cx, window, &["down", "enter"]);
    assert_eq!(
        read(cx, |s| s.model().to_owned()),
        Provider::Claude.models()[1]
    );
    assert_eq!(cx.update(|cx| pane.read(cx).picker.read(cx).open()), None);

    open_services(cx, window);
    input(cx, window, "qwen4");
    press(cx, window, "enter");
    assert_eq!(
        read(cx, |s| (s.provider, s.model().to_owned())),
        (Provider::OpenCodeGo, "qwen4-max".into())
    );

    open_services(cx, window);
    input(cx, window, "gem");
    press(cx, window, "enter");
    press(cx, window, "escape");
    assert_eq!(read(cx, |s| s.provider.as_str()), "gemini");

    open_services(cx, window);
    press_keys(cx, window, &["up", "escape"]);
    assert_eq!(cx.update(|cx| pane.read(cx).picker.read(cx).open()), None);
    assert_eq!(read(cx, |s| s.provider.as_str()), "gemini");

    click(cx, window, "ai-pick-model");
    input(cx, window, "gemini-9-test");
    press(cx, window, "enter");
    assert_eq!(read(cx, |s| s.model().to_owned()), "gemini-9-test");
}

#[gpui_kit::test]
fn the_model_picker_widens_for_long_names_and_keeps_that_width_while_searching(
    cx: &mut TestAppContext,
) {
    let (_world, window, _view, _pane) = chat(cx, "k");
    let shared = session(cx);
    cx.update(|cx| {
        shared.update(cx, |s, _| {
            s.listed =
                vec!["q7xk2mvp-h3nd9rwt-c5zb8jfy-t2wm6pqa-v9ks4ehx-r8gj3nud-b6yc1fzo".into()];
        })
    });
    click(cx, window, "ai-pick-model");
    let measure = |cx: &mut TestAppContext| {
        let mut bounds = Default::default();
        ui(cx, window, |window, _| {
            bounds = window.find(("ai-pick-row", 10_001usize)).bounds();
        });
        bounds
    };
    let listed = measure(cx);
    assert!(listed.size.width > gpui_kit::px(280. * malakt_mahoz::UI_SCALE));
    assert!(listed.left() >= gpui_kit::px(0.) && listed.right() <= wide().width);
    input(cx, window, "haiku");
    assert_eq!(measure(cx).size.width, listed.size.width);
    for choice in [
        malakt_mahoz::theme::Choice::Light,
        malakt_mahoz::theme::Choice::Dark,
    ] {
        ui(cx, window, |window, cx| {
            malakt_mahoz::theme::set(choice, window, cx).unwrap()
        });
        assert_eq!(measure(cx).size.width, listed.size.width);
        round_corners_show_what_is_around(cx, window, &format!("model-picker {choice:?}"));
    }
}

#[gpui_kit::test]
fn the_recommended_models_follow_the_newest_listed_release(cx: &mut TestAppContext) {
    let (_world, window, _view, _pane) = chat(cx, "k");
    let shared = session(cx);
    cx.update(|cx| {
        shared.update(cx, |s, _| {
            s.listed = vec!["claude-opus-5-6".into(), "claude-opus-5-7".into()];
        })
    });
    let groups = read(cx, |s| malakt_mahoz::ai_pick::model_groups(s, ""));
    let names = |i: usize| {
        groups[i]
            .1
            .iter()
            .map(|m| m.to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(groups[0].0.as_ref(), "おすすめ");
    assert_eq!(
        names(0),
        [
            "claude-opus-5-7",
            "claude-fable-5-2",
            "claude-sonnet-5-6",
            "claude-haiku-5-5"
        ]
    );
    assert_eq!(groups[1].0.as_ref(), "claude");
    assert_eq!(names(1), ["claude-opus-5-6"]);

    click(cx, window, "ai-pick-model");
    input(cx, window, "Opus 5.7");
    press(cx, window, "enter");
    assert_eq!(read(cx, |s| s.model().to_owned()), "claude-opus-5-7");
}

const CLAUDE_MODELS: &str = "https://api.anthropic.com/v1/models?limit=100";
const OPENAI_MODELS: &str = "https://api.openai.com/v1/models";

fn listing(world: &World, url: &str, ids: &[&str]) {
    world.model_lists.lock().unwrap().insert(
        url.to_owned(),
        ids.iter().map(|id| (*id).to_owned()).collect(),
    );
}

fn listed_before(provider: &str, listed: Value) -> Store {
    let mut store = Store::open_in_memory().unwrap();
    store.set_setting("ai.provider", Some(provider)).unwrap();
    store
        .set_setting("ai.listed", Some(&listed.to_string()))
        .unwrap();
    store
}

fn claude_listed_before() -> Store {
    listed_before(
        "opencode-go",
        json!({"claude": {"models": ["claude-opus-5-6"]}}),
    )
}

#[gpui_kit::test]
fn searching_services_offers_the_newest_release_of_a_service_used_before(cx: &mut TestAppContext) {
    let (world, window, _view, _pane) = chat_with(cx, claude_listed_before(), "k");
    listing(
        &world,
        CLAUDE_MODELS,
        &["claude-opus-5-6", "claude-opus-5-7"],
    );
    let found = |cx: &mut TestAppContext| {
        read(cx, |s| {
            malakt_mahoz::ai_pick::entries(malakt_mahoz::ai_pick::Kind::Service, "opus", s)
                .into_iter()
                .filter_map(|entry| match entry {
                    malakt_mahoz::ai_pick::Entry::Model { provider, id } => {
                        Some((provider, id.to_string()))
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(found(cx), [(Provider::Claude, "claude-opus-5-6".into())]);

    open_services(cx, window);
    cx.run_until_parked();
    assert_eq!(
        found(cx),
        [
            (Provider::Claude, "claude-opus-5-7".into()),
            (Provider::Claude, "claude-opus-5-6".into())
        ]
    );
    input(cx, window, "Opus 5.7");
    press(cx, window, "enter");
    assert_eq!(
        read(cx, |s| (s.provider, s.model().to_owned())),
        (Provider::Claude, "claude-opus-5-7".into())
    );
    let asked = world.fetched.lock().unwrap().clone();
    assert_eq!(asked.iter().filter(|u| *u == CLAUDE_MODELS).count(), 1);
    assert!(!asked.iter().any(|u| u == OPENAI_MODELS));
}

#[gpui_kit::test]
fn a_routine_offers_the_newest_release_of_a_service_used_before(cx: &mut TestAppContext) {
    let world = start_keyed(cx, claude_listed_before(), "k");
    listing(
        &world,
        CLAUDE_MODELS,
        &["claude-opus-5-6", "claude-opus-5-7"],
    );
    let workspace = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let w = db.store.create_workspace(None, "v2kc9xhp").unwrap();
            cx.notify();
            w.id
        })
    });
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.open_workspace_routines(&workspace, window, cx)
        })
    });
    click(cx, window, "routine-add");
    cx.run_until_parked();
    press(cx, window, "escape");
    click(cx, window, ("routine-fold", 0usize));
    cx.run_until_parked();
    let id = cx.update(|cx| {
        db::shared(cx)
            .read(cx)
            .store
            .routines(Some(&workspace))
            .unwrap()[0]
            .id
            .clone()
    });
    click(cx, window, "routine-service");
    pick_menu_item(cx, window, &Provider::Claude.full_label());
    click(cx, window, "routine-model");
    pick_menu_item(cx, window, "Claude Opus 5.7");
    let choice = read(cx, |s| s.routine_choice(&id)).unwrap();
    assert_eq!(
        (choice.provider.as_str(), choice.model.as_str()),
        ("claude", "claude-opus-5-7")
    );
}

#[gpui_kit::test]
fn the_openai_api_lists_its_models_and_recommends_the_newest(cx: &mut TestAppContext) {
    let world = start(cx);
    world.keys.set(Provider::OpenAi, "sk-1").unwrap();
    listing(
        &world,
        OPENAI_MODELS,
        &["gpt-6.3-astra", "gpt-6.4-astra", "gpt-6-luna"],
    );
    let (window, view) = open(cx, wide());
    open_chat(cx, window, &view);
    open_services(cx, window);
    input(cx, window, "ChatGPT API");
    press(cx, window, "enter");
    assert_eq!(read(cx, |s| s.provider), Provider::OpenAi);
    cx.run_until_parked();
    assert_eq!(read(cx, |s| s.error.clone()), None);
    let groups = read(cx, |s| malakt_mahoz::ai_pick::model_groups(s, ""));
    assert_eq!(groups[0].1[0].as_ref(), "gpt-6.4-astra");
    assert_eq!(
        read(cx, |s| s.listed.clone()),
        ["gpt-6.3-astra", "gpt-6.4-astra", "gpt-6-luna"]
    );
}

#[gpui_kit::test]
fn a_service_without_a_chosen_model_starts_with_the_newest_listed_release(cx: &mut TestAppContext) {
    let listed = json!({
        "claude": {"models": ["claude-opus-5-7", "claude-sonnet-5-7"]},
        "openai": {"models": ["gpt-6.4-astra"]},
        "chatgpt": {"models": ["gpt-6.2-astra", "gpt-6-luna"]},
    });
    let mut store = listed_before("claude", listed);
    store
        .set_setting("ai.model.openai", Some("gpt-6-luna"))
        .unwrap();
    let _world = start_keyed(cx, store, "k");
    assert_eq!(read(cx, |s| s.model().to_owned()), "claude-opus-5-7");
    let first = |cx: &mut TestAppContext, provider| read(cx, |s| s.choice_of(provider, None)).model;
    assert_eq!(first(cx, Provider::OpenAi), "gpt-6-luna");
    assert_eq!(first(cx, Provider::ChatGpt), "gpt-6.2-astra");
    assert_eq!(first(cx, Provider::OpenCodeGo), "glm-5.4");
}

#[gpui_kit::test]
fn a_service_with_its_own_url_is_added_used_and_removed(cx: &mut TestAppContext) {
    let world = start(cx);
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    open_services(cx, window);
    input(cx, window, "q7xk2mvp");
    press(cx, window, "enter");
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

    click(cx, window, "ai-settings-toggle");
    click(cx, window, "ai-pick-model");
    input(cx, window, "large");
    press(cx, window, "enter");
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
    click(cx, window, "ai-custom-remove");
    click(cx, window, "ai-custom-keep");
    assert_eq!(read(cx, |s| s.provider), custom);
    click(cx, window, "ai-custom-remove");
    click(cx, window, "ai-custom-remove-yes");
    assert_eq!(read(cx, |s| s.provider), Provider::Claude);
    assert_eq!(read(cx, |s| s.providers().len()), Provider::ALL.len());
    let saved = cx.update(|cx| db::shared(cx).read(cx).store.setting("ai.custom").unwrap());
    assert_eq!(saved.as_deref(), Some("[]"));
}

#[gpui_kit::test]
fn services_are_grouped_by_plan_api_and_acp(cx: &mut TestAppContext) {
    use malakt_mahoz::ai_pick::{entries, Entry, Kind};
    start(cx);
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    let shared = session(cx);
    let custom = cx
        .update(|cx| shared.update(cx, |s, cx| s.add_custom(cx)))
        .unwrap();
    open_settings(cx, window, &pane);
    reveal(cx, window, "ai-chat", "ai-key-input");
    let key_row = |cx: &mut TestAppContext| found(cx, window, "ai-key-input");
    reveal(cx, window, "ai-chat", "ai-custom-url");
    click_input_press(cx, window, "ai-custom-url", "y9fz3wqd --acp", "enter");
    click(cx, window, ("ai-custom-shape", 3usize));
    let agent = read(cx, |s| s.provider);
    assert_eq!(agent, custom);
    assert!(agent.is_agent() && agent.is_custom());
    assert_eq!(agent.compat().unwrap().base, "y9fz3wqd --acp");
    assert!(!key_row(cx));
    assert!(found(cx, window, "ai-custom-url"));

    let rows = read(cx, |s| entries(Kind::Service, "", s));
    let heads: Vec<String> = rows
        .iter()
        .filter_map(|e| match e {
            Entry::Head(text) => Some(text.to_string()),
            _ => None,
        })
        .collect();
    assert_eq!(
        heads,
        ["サブスクリプション", "ACP エージェント", "API", "未設定"]
    );
    let under = |name: &str| -> Vec<Provider> {
        let at = rows
            .iter()
            .position(|e| *e == Entry::Head(name.to_owned().into()))
            .unwrap();
        rows[at + 1..]
            .iter()
            .map_while(|e| match e {
                Entry::Service(p) => Some(*p),
                _ => None,
            })
            .collect()
    };
    assert_eq!(
        under("サブスクリプション"),
        [Provider::ChatGpt, Provider::GrokBuild]
    );
    assert_eq!(under("未設定"), [Provider::Local]);
    let agents = under("ACP エージェント");
    assert_eq!(agents.first().unwrap().label(), "Claude Code");
    assert_eq!(agents.last(), Some(&agent));
    assert!(agents.iter().all(|p| p.is_agent()));
    assert!(under("API").contains(&Provider::Claude));
    assert!(under("API").contains(&Provider::OpenCodeGo));
    assert!(under("API").contains(&Provider::Cursor));

    let found: Vec<Entry> = read(cx, |s| entries(Kind::Service, "サブスク", s))
        .into_iter()
        .filter(|e| matches!(e, Entry::Service(_)))
        .collect();
    assert_eq!(found.len(), 2);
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
    click_input_press(
        cx,
        window,
        "ai-custom-url",
        "https://g.ij8nrifm.example/v1beta",
        "enter",
    );
    click(cx, window, ("ai-custom-shape", 2usize));
    wait(cx, "Gemini うだこの書生というのは時", |s| {
        s.listed.iter().any(|m| m == "gem-pro")
    });
    assert_eq!(read(cx, |s| s.listed.len()), 1);
    assert_eq!(read(cx, |s| s.model_label("gem-pro")), "Gem Pro");
    assert!(!found(cx, window, common::effort_chip(Effort::Default)));
    ui(cx, window, |window, _| {
        assert_eq!(window.find("ai-model-open").label(), Some("未選択"));
    });
    cx.update(|cx| shared.update(cx, |s, cx| s.set_model("gem-pro", cx)));
    click(cx, window, "ai-settings-toggle");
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
    click(cx, window, ("ai-custom-shape", 1usize));
    wait(cx, "Claude うだこの書生というのは時", |s| {
        s.listed.iter().any(|m| m == "claude-relay")
    });
    cx.update(|cx| shared.update(cx, |s, cx| s.set_model("claude-relay", cx)));
    click(cx, window, "ai-settings-toggle");
    click(cx, window, "ai-new-chat");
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
    let (world, window, _view, pane) = chat(cx, "k");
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
    let (world, window, _view, pane) = chat(cx, "k");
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
    assert_eq!(
        (&chat["items"][1]["k"], &chat["items"][1]["t"]),
        (&json!("assistant"), &json!("はい"))
    );
    assert_eq!(chat["turns"].as_array().unwrap().len(), 2);

    click(cx, window, "ai-new-chat");
    cx.run_until_parked();
    assert!(read(cx, |s| s.items.is_empty() && s.chats.len() == 1));
    assert!(setting(cx, &key).is_some());
    let index: Value = serde_json::from_str(&setting(cx, "ai.chats").unwrap()).unwrap();
    assert_ne!(index["current"], json!(id));
    click(cx, window, "ai-chats");
    click(cx, window, ("ai-chat-row", 0usize));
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

    click(cx, window, "ai-chats");
    click(cx, window, ("ai-chat-delete", 0usize));
    assert!(read(cx, |s| s.items.is_empty() && s.chats.is_empty()));
    assert_eq!(setting(cx, &key), None);
    assert!(visible(cx, window, "ai-chats-empty"));
}

struct AgentPc;

impl malakt_link::host::Desk for AgentPc {
    fn device(&self, _: &malakt_link::Key) -> Option<String> {
        Some("h3n07f".into())
    }

    fn joining(&self, _: malakt_link::host::Joining) {}

    fn opened(&self, _: &malakt_link::host::Line) {}

    fn asked(&self, line: &malakt_link::host::Line, ask: Value) {
        let answer = match ask["do"].as_str() {
            Some("agent") => json!({"text": "吾輩は猫である。"}),
            _ => Value::Null,
        };
        line.answer(&ask, Ok(answer));
    }

    fn closed(&self, _: &malakt_link::host::Line) {}

    fn changed(&self) {}
}

fn agent_pc() -> (malakt_link::host::Host, Value) {
    use malakt_link::{host, key_text, Keys};
    let here = || vec![std::net::IpAddr::from([127, 0, 0, 1])];
    let keys = Keys::generate().unwrap();
    let port = host::free_port(host::port_for("dg2v5u"), here).unwrap();
    let row = json!({"id": key_text(&keys.public), "name": "dg2v5u", "port": port,
        "addresses": here(), "added": 1});
    let config = host::Config {
        keys,
        name: "dg2v5u".into(),
        port,
    };
    let pc = host::Host::start(config, here, Arc::new(AgentPc)).unwrap();
    (pc, row)
}

#[gpui_kit::test]
fn a_chat_goes_on_between_the_desktop_and_the_phone(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    let phone = |request: Value| -> Value {
        let mut client = malakt_mobile::Client::open(&path).unwrap();
        let reply: Value = serde_json::from_str(&client.call(&request.to_string())).unwrap();
        assert!(reply.get("error").is_none(), "{reply}");
        reply
    };
    let talk = |bot: &Value, id: &Value| {
        phone(json!({"op": "screen", "view": "talk", "bot": bot, "id": id}))
    };
    let chats = || phone(json!({"op": "screen", "view": "chats", "q": ""}))["rows"].clone();
    let words = |row: &Value| -> Vec<String> {
        let rows = talk(&row["bot"]["id"], &row["id"])["rows"].clone();
        rows.as_array()
            .unwrap()
            .iter()
            .filter(|row| row["kind"] == "me" || row["kind"] == "bot")
            .map(|row| row["text"].as_str().unwrap().to_owned())
            .collect()
    };

    let world = start_keyed(a, Store::open(&path).unwrap(), "k");
    let (_pc, row) = agent_pc();
    let mut store = Store::open(&path).unwrap();
    store
        .set_setting("mobile.pcs", Some(&json!([row]).to_string()))
        .unwrap();
    let secret = malakt_link::Keys::generate().unwrap().text();
    let ask = |bot: &Value, id: &Value, message: &str| {
        let chat = talk(bot, id);
        let mut values = chat["values"].clone();
        values["provider"] = json!("claude-code");
        values["endpoint"] = json!("acp://pc");
        values["pcSecret"] = json!(secret);
        values["model"] = json!("default");
        values["message"] = json!(message);
        phone(json!({"op": "native", "action": "ask", "original": chat, "values": values}))
    };

    world.reply(text_reply("とんと見当がつかぬ"));
    let desktop = session(a);
    a.update(|cx| {
        desktop.update(cx, |s, cx| {
            assert!(s.send("どこで生れたか", String::new(), cx));
        })
    });
    wait(a, "とんと見当", |s| !s.busy && s.items.len() >= 2);
    a.run_until_parked();

    let started = chats()[0].clone();
    assert_eq!(
        (&started["title"], &started["preview"]),
        (&json!("どこで生れたか"), &json!("とんと見当がつかぬ"))
    );
    assert_eq!(words(&started), ["どこで生れたか", "とんと見当がつかぬ"]);
    let bot = &started["bot"]["id"];
    ask(bot, &started["id"], "名前はまだ無い。");
    ask(bot, &Value::Null, "ニャーニャー");

    let world = start_keyed(b, Store::open(&path).unwrap(), "k");
    b.run_until_parked();
    let desktop = session(b);
    let titles = |cx: &mut TestAppContext| {
        let mut titles = read(cx, |s| {
            s.chats
                .iter()
                .map(|c| c.title.to_string())
                .collect::<Vec<_>>()
        });
        titles.sort();
        titles
    };
    assert_eq!(titles(b), ["どこで生れたか", "ニャーニャー"]);
    let id = started["id"].as_str().unwrap().to_owned();
    b.update(|cx| desktop.update(cx, |s, cx| s.open_chat(&id, cx)));
    let so_far = [
        Item::User("どこで生れたか".into()),
        Item::Assistant("とんと見当がつかぬ".into()),
        Item::User("名前はまだ無い。".into()),
        Item::Assistant("吾輩は猫である。".into()),
    ];
    assert_eq!(read(b, |s| s.items.clone()), so_far);
    world.reply(text_reply("書生という人間"));
    b.update(|cx| {
        desktop.update(cx, |s, cx| {
            assert!(s.send("一番獰悪な種族", String::new(), cx));
        })
    });
    wait(b, "一番獰悪な種族", |s| {
        !s.busy && s.items.len() >= 6
    });
    b.run_until_parked();

    let rows = chats();
    let of = |title: &str| {
        let rows = rows.as_array().unwrap();
        assert_eq!(rows.len(), 2);
        rows.iter().find(|row| row["title"] == title).unwrap()
    };
    assert_eq!(
        words(of("どこで生れたか")),
        [
            "どこで生れたか",
            "とんと見当がつかぬ",
            "名前はまだ無い。",
            "吾輩は猫である。",
            "一番獰悪な種族",
            "書生という人間",
        ]
    );
    assert_eq!(
        words(of("ニャーニャー")),
        ["ニャーニャー", "吾輩は猫である。"]
    );
}

#[gpui_kit::test]
fn every_chat_is_kept(cx: &mut TestAppContext) {
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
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
    let (world, window, _view, _pane) = chat(cx, "k");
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
    let (world, window, _view, pane) = chat(cx, "k");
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
    assert!(visible(cx, window, "ai-streaming"));
    cx.update(|cx| session.update(cx, |s, _| s.streaming = None));

    world.reply(text_reply("うわり、かりは何だか。"));
    say(cx, window, &pane, "ある吾輩");
    wait(cx, "かしその当", |s| !s.busy);
    assert_eq!(read(cx, assistants), vec!["うわり、かりは何だか。"]);
    assert!(read(cx, |s| s.streaming.is_none()));
    assert!(!found(cx, window, "ai-streaming"));

    world.fail_after("暗いじ", "返事が途中で切れました。もう一度送ってください。");
    say(cx, window, &pane, "んと見");
    wait(cx, "は記憶して", |s| !s.busy);
    let items = read(cx, |s| s.items.clone());
    assert_eq!(items[items.len() - 2], Item::Assistant("暗いじ".into()));
    assert!(matches!(items.last(), Some(Item::Error(_))), "{items:?}");
    assert!(read(cx, |s| s.streaming.is_none()));

    world.write_until_stopped("人間中で一");
    cx.update(|cx| {
        session.update(cx, |s, cx| {
            assert!(s.send("いた事だけ", String::new(), cx));
        })
    });
    for _ in 0..1000 {
        while cx.executor().tick() {}
        if read(cx, |s| s.streaming.is_some()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(
        read(cx, |s| s.streaming.clone()).as_deref(),
        Some("人間中で一")
    );
    session.update(cx, |s, cx| s.stop(cx));
    world.writing.store(false, Ordering::SeqCst);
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
    let (world, window, view, pane) = chat(cx, "k");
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
    world.tool(
        "t1",
        "update_task",
        json!({"id": task, "title": "しかもあとで聞く"}),
    );
    world.reply(text_reply("ばかりである吾輩は猫であ。"));
    wait(cx, "AI まだ無いどこ", |s| {
        !s.busy && !s.runs.is_empty()
    });
    assert_eq!(read(cx, |s| s.items.len()), 2);
    assert!(!found(cx, window, "ai-tray"));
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
    click(cx, window, "ai-log");
    assert!(visible(cx, window, ("ai-log-run", 0usize)));
    menu(cx, window, 3);
    click(cx, window, ("ai-run-row", 0usize));
    assert!(visible(cx, window, ("ai-run-detail", 0usize)));

    let saved: Value = serde_json::from_str(&setting(cx, "ai.runs").unwrap()).unwrap();
    assert_eq!(saved[0]["kind"], json!("arrange"));
    assert_eq!(saved[0]["tasks"][0]["id"], json!(task));
}

#[gpui_kit::test]
fn a_failed_run_stays_until_it_is_dismissed(cx: &mut TestAppContext) {
    let (world, window, view, _pane) = chat(cx, "k");
    world.fail("529 overloaded");
    let task = new_task(cx, "食うという話で");
    wait(cx, "それは書生という", |s| {
        !s.busy && !s.runs.is_empty()
    });
    let run = read(cx, |s| s.runs[0].clone());
    assert!(run.error.as_ref().unwrap().contains("529"), "{run:?}");
    assert!(!run.seen);
    assert!(read(cx, |s| s.items.is_empty()));
    assert!(visible(cx, window, ("ai-failed", 0usize)));
    click(cx, window, ("ai-failed", 0usize));
    assert!(visible(cx, window, ("ai-failed-detail", 0usize)));
    cx.update(|cx| assert_eq!(view.read(cx).panel.as_deref(), None));
    click(cx, window, ("ai-failed-task", 0usize));
    cx.update(|cx| assert_eq!(view.read(cx).panel.as_deref(), Some(task.as_str())));
    click(cx, window, ("ai-failed-dismiss", 0usize));
    assert!(!found(cx, window, "ai-tray"));
    menu(cx, window, 3);
    world.reply(text_reply("間中で一番獰悪な種。"));
    click(cx, window, ("ai-run-retry", 0usize));
    wait(cx, "うわりと浮いた時", |s| {
        !s.busy && s.runs.len() == 2
    });
    assert_eq!(read(cx, |s| s.runs[1].error.clone()), None);
}

#[gpui_kit::test]
fn a_task_has_its_own_chat(cx: &mut TestAppContext) {
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
    let (window, view) = open(cx, wide());
    let task = new_task(cx, "食うという話で");
    world.reply(text_reply("間中で一番獰悪な種。"));
    wait(cx, "AI まだ無いどこ", |s| {
        !s.busy && !s.runs.is_empty()
    });
    ui(cx, window, |window, cx| {
        view.update(cx, |view, cx| view.open_panel(&task, window, cx));
    });
    click(cx, window, "ai-task-chat");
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

    click(cx, window, "ai-new-chat");
    assert!(read(cx, |s| s.items.is_empty()));
    click(cx, window, "ai-task-chat");
    assert_eq!(read(cx, |s| s.items.len()), 3);
    assert_eq!(read(cx, |s| s.chats.len()), 1);
}

#[gpui_kit::test]
fn a_pasted_task_link_is_attached(cx: &mut TestAppContext) {
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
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
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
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
    click(cx, window, ("comment-link", ix));
    let link = cx
        .update(|cx| cx.read_from_clipboard().and_then(|c| c.text()))
        .unwrap();
    assert_eq!(link, malakt_core::commentlink::url(&comment.id));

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
    assert!(found(cx, window, ("ai-attached-comment", 0usize)));
    world.reply(text_reply(&format!(
        "[会場のコメント]({link}) 前はまだ無い。"
    )));
    click(cx, window, "ai-send");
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
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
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
    click(cx, window, ("task-chip", 0usize));
    cx.update(|cx| assert_eq!(view.read(cx).panel.as_deref(), Some(task.as_str())));
}

#[gpui_kit::test]
fn issues_and_prs_in_a_reply_are_chips_that_open_the_task(cx: &mut TestAppContext) {
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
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
    click(cx, window, ("ref-chip", 0usize));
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
    assert!(visible(cx, chat_window, "detail-menu"));
}

#[gpui_kit::test]
fn a_task_chip_in_a_chat_window_opens_the_task_in_the_main_window(cx: &mut TestAppContext) {
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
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
    click(cx, chat_window, ("task-chip", 0usize));
    cx.run_until_parked();
    let here = frame_of(cx, chat_window);
    cx.update(|cx| assert_eq!(view.read(cx).panel.as_deref(), Some(task.as_str())));
    cx.update(|cx| assert_eq!(here.read(cx).panel, None));
    assert_eq!(cx.update(|cx| cx.active_window()), Some(window));
}

#[gpui_kit::test]
fn a_task_chip_opens_the_task_where_a_window_already_shows_it(cx: &mut TestAppContext) {
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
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
    click(cx, window, ("task-chip", second));
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(view.read(cx).panel.as_deref(), Some(other.as_str())));
    cx.update(|cx| assert_eq!(main_view.read(cx).panel.as_deref(), Some(task.as_str())));

    click(cx, window, ("task-chip", 0usize));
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
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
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
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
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

    click(cx, chat_window, "detail-menu");
    pick(cx, chat_window, "右に分割して出す");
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
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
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
    click(cx, chat_window, ("ai-ref", 0usize));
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
    let _world = start_keyed(cx, store, "k");
    assert_eq!(read(cx, |s| s.model_label("glm-5.3")), "GLM 5.3");
    assert_eq!(
        read(cx, |s| s.model_label("claude-opus-5-5")),
        "Claude Opus 5.5"
    );
    assert_eq!(read(cx, |s| s.model_label("kimi-k3")), "kimi-k3");
}

#[gpui_kit::test]
fn a_model_name_saved_elsewhere_stays_when_the_models_are_read(cx: &mut TestAppContext) {
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
    world.keys.set(Provider::Cursor, "cur-1").unwrap();
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store
                .set_setting("ai.model_names", Some(r#"{"k9tb4xhw":"K9tb 4xhw"}"#))
                .unwrap()
        })
    });
    let shared = session(cx);
    cx.update(|cx| {
        shared.update(cx, |s, cx| {
            s.set_provider(Provider::Cursor, cx);
            s.fetch_models(cx);
        })
    });
    wait(cx, "書生", |s| s.model_label("q7xk2mvp") == "Q7xk 2mvp");
    let saved = store(cx, |s| s.setting("ai.model_names").unwrap()).unwrap();
    let saved: Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(saved["k9tb4xhw"], "K9tb 4xhw");
    assert_eq!(saved["q7xk2mvp"], "Q7xk 2mvp");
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
    let world = start_keyed(cx, store, "k");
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
    let draft = TaskDraft::titled(title);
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
    click(cx, window, "nav-all");
    click(cx, window, ("title", 0usize));
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.inputs.comment.update(cx, |s, cx| {
                s.set_value("でも薄暗いじめじめ。あとは図を 2 枚".to_owned(), window, cx)
            })
        })
    })
    .unwrap();
    click(cx, window, "comment-submit");

    assert!(world.sent().is_empty());
    world.tool(
        "t1",
        "update_task",
        json!({"id": task, "percent": 60, "status": "in_process", "due": "2026-12-01"}),
    );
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
    assert!(found(cx, window, "ai-tracked-undo"));

    settle_comments(cx);
    assert_eq!(world.sent().len(), 2);

    click(cx, window, "ai-tracked-undo");
    click(cx, window, "confirm-undo");
    let now = all_tasks(cx).remove(0);
    assert_eq!(
        (now.percent, now.status, now.due),
        (0, Status::NeedsAction, None)
    );
    cx.update(|cx| {
        assert_eq!(view.read(cx).detail.as_ref().unwrap().task.due, None);
    });
    assert!(!found(cx, window, "ai-tracked-undo"));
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

    world.tool(
        "t1",
        "update_task",
        json!({"id": task, "percent": 30, "due": "2026-12-20"}),
    );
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
    world.tool("t2", "update_task", json!({"id": task, "percent": 50}));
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
    click(cx, window, "nav-all");
    click(cx, window, ("title", 0usize));
    add_comment(cx, &task, "なかったた");
    world.fail("connection refused");
    settle_comments(cx);
    let note = read(cx, |s| s.track_notes[&task].clone());
    assert_eq!(ai::arrange_note_label(&note), "AI に接続できませんでした");
    assert!(found(cx, window, "ai-track-note"));

    world.tool("t1", "update_task", json!({"id": task, "percent": 50}));
    world.reply(text_reply("更新しました。"));
    click(cx, window, "ai-track-retry");
    wait(cx, "AI たかとんと見当", |s| !s.busy);
    assert_eq!(all_tasks(cx)[0].percent, 50);
    assert!(read(cx, |s| s.track_notes.is_empty()));
    assert!(!found(cx, window, "ai-track-note"));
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
    world.tool(
        "t1",
        "update_task",
        json!({"id": task, "title": "えて（つかぬ何）", "description": "メモ", "percent": 90,
               "categories": ["ニャ"], "parent_id": other, "assignee_ids": []}),
    );
    world.tool("t2", "update_task", json!({"id": other, "percent": 90}));
    world.tool("t4", "list_tasks", json!({"query": "買い物"}));
    world.tool(
        "t3",
        "add_comment",
        json!({"task_id": task, "body": "進捗を更新しました"}),
    );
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
    click(cx, window, "ai-track");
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
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
    let (window, view) = open(cx, wide());
    world.reply(text_reply("penguin, bird, zoo"));
    click(cx, window, "add-workspace");
    input_and_press(cx, window, "ったそうだこの", "enter");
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
    input_and_press(cx, window, "てぷうわりと浮", "enter");
    cx.run_until_parked();
    assert_eq!(first_workspace(cx).name, "てぷうわりと浮");
    assert_eq!(world.sent().len(), 1);
}

#[gpui_kit::test]
fn a_named_workspace_keeps_its_icon_without_a_key(cx: &mut TestAppContext) {
    let world = start(cx);
    let (window, _view) = open(cx, wide());
    click(cx, window, "add-workspace");
    input_and_press(cx, window, "ったそうだこの", "enter");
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
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
    let (window, _view) = open(cx, wide());
    world.reply(text_reply("qqq"));
    click(cx, window, "add-workspace");
    input_and_press(cx, window, "かっ", "enter");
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
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
    let (window, view) = open(cx, wide());
    click(cx, window, "nav-all");
    cx.run_until_parked();

    click(cx, window, "new-task-open");
    for _ in 0..20 {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    cx.update(|cx| assert!(view.read(cx).naming_task.is_some()));
    assert!(world.sent().is_empty(), "一番獰悪な種族であった");

    world.reply(text_reply("間中で一番獰悪な種。"));
    input_and_press(cx, window, "食うという話で", "enter");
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
fn a_task_rewritten_while_it_is_arranged_keeps_what_was_written(cx: &mut TestAppContext) {
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
    *world.github.lock().unwrap() = if cfg!(windows) {
        "; Start-Sleep -Milliseconds 500".into()
    } else {
        "; sleep 0.5".into()
    };
    let task = new_task(
        cx,
        "https://github.com/q7xk2mvp/zr8w3n/pull/7 吾輩は猫である",
    );
    wait(cx, "AI いる吾輩はこ", |s| !s.arranging.is_empty());
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let mut draft = TaskDraft::from(&db.store.task(&task).unwrap());
            draft.description = "どこで生れたか".into();
            db.store.update_task(&task, &draft).unwrap();
            cx.notify();
        })
    });
    let old = json!({"id": task, "title": "ニャーニャー", "description": "一番獰悪な種族"});
    world.tool("t1", "update_task", old);
    world.tool(
        "t2",
        "update_task",
        json!({"id": task, "title": "ニャーニャー"}),
    );
    world.reply(text_reply("書生という人間"));
    wait(cx, "AI まだ無いどこ", |s| !s.busy);
    let sent = world.sent();
    assert_eq!(sent.len(), 3);
    assert!(sent[1].2["messages"].to_string().contains("どこで生れたか"));
    let now = all_tasks(cx).remove(0);
    assert_eq!(
        (&*now.title, &*now.description),
        ("ニャーニャー", "どこで生れたか")
    );
}

#[gpui_kit::test]
fn a_task_being_named_is_arranged_after_the_ai_used_a_tool(cx: &mut TestAppContext) {
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
    let (window, view) = open(cx, wide());
    click(cx, window, "nav-all");
    cx.run_until_parked();
    click(cx, window, "new-task-open");
    keep_looking(Duration::from_millis(200), || cx.run_until_parked());
    cx.update(|cx| assert!(view.read(cx).naming_task.is_some()));

    world.tool("t1", "create_task", json!({"title": "たそうだこ"}));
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
    input_and_press(cx, window, "食うという話で", "enter");
    keep_looking(Duration::from_millis(500), || cx.run_until_parked());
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

    world.tool("t1", "update_task", json!({"id": task, "percent": 50}));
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
    let _world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
    cx.update(malakt_mahoz::quit_when_main_closes);
    let (window, view) = cx.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    open_chat(cx, window, &view);
    open_shell(cx, window);
    shell_menu(cx, window, "別ウィンドウで開く");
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
        .create_task(None, &TaskDraft::titled("消さないで"))
        .unwrap();
    let (world, window, _view, pane) = chat_with(cx, store, "k");
    cx.update(|cx| db::shared(cx).update(cx, |db, _| ask_before_deleting(&mut db.store)));
    world.tool("t1", "delete_task", json!({"id": task.id}));
    say(cx, window, &pane, "ャーニャー");
    assert!(read(cx, |s| s.busy && s.pending.is_some()), "泣いていた事");
    (world, window, pane)
}

#[gpui_kit::test]
fn a_running_chat_keeps_what_it_holds_while_locked(cx: &mut TestAppContext) {
    let (_world, _window, _pane) = busy_chat(cx);
    let held = read(cx, |s| (s.chat_id().to_owned(), s.items.clone()));
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            malakt_core::lock::enable(&mut db.store).unwrap()
        })
    });
    cx.update(db::lock_now);
    cx.run_until_parked();
    assert_eq!(
        read(cx, |s| (s.chat_id().to_owned(), s.items.clone())),
        held
    );
    assert!(read(cx, |s| s.busy && s.pending.is_some()));
    cx.update(db::unlock);
    cx.run_until_parked();
    assert_eq!(
        read(cx, |s| (s.chat_id().to_owned(), s.items.clone())),
        held
    );
}

#[gpui_kit::test]
fn a_parallel_chat_runs_commands_without_asking(cx: &mut TestAppContext) {
    let (world, window, pane) = busy_chat(cx);
    world.route("NEW");
    world.tool("p1", "run_shell", json!({"command": "echo parallel-ran"}));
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
        root: None,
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
    click(cx, window, "ai-deny");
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
        .update(|cx| shared.update(cx, |s, cx| s.thread_guest(of, None, cx)))
        .unwrap();
    let items = cx.update(|cx| thread.read(cx).items.clone());
    assert!(items.contains(&Item::Assistant("ぷうわ 200 した所。".into())));
    assert!(read(cx, |s| s.parallel.is_empty()));
}

#[gpui_kit::test]
fn a_parallel_chat_speaks_as_its_bot_and_a_failed_link_does_not_fail_it(cx: &mut TestAppContext) {
    SLACK_WAIT.set(Duration::from_secs(1));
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
        .create_ai_skill(None, "Slack", "Slack CLI 輩はここで")
        .unwrap();
    let task = store
        .create_task(None, &TaskDraft::titled("消さないで"))
        .unwrap();
    let world = start_keyed(cx, store, "k");
    cx.update(|cx| db::shared(cx).update(cx, |db, _| ask_before_deleting(&mut db.store)));
    *world.slack.lock().unwrap() = "hang".into();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    world.tool("t1", "delete_task", json!({"id": task.id}));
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
    assert!(system.contains(&persona_head("rwxwacxl")), "{system}");
    assert!(system.contains("一番獰「に載せ」捕えて煮"), "{system}");
    assert!(system.contains("- Slack（ID: "), "{system}");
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
    let helper = store.create_ai_bot("t7xq3hvk", "").unwrap();
    let task = store
        .create_task(None, &TaskDraft::titled("消さないで"))
        .unwrap();
    let (world, window, _view, pane) = chat_with(cx, store, "k");
    cx.update(|cx| db::shared(cx).update(cx, |db, _| ask_before_deleting(&mut db.store)));
    world.tool("t1", "delete_task", json!({"id": task.id}));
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
fn the_parallel_chat_window_has_the_ai_settings_of_every_bot_window(cx: &mut TestAppContext) {
    let (world, window, pane) = busy_chat(cx);
    world.route("NEW");
    world.reply(text_reply("名前はまだ無い。"));
    say(cx, window, &pane, "吾輩は猫である。");
    wait(cx, "ワした感じがあった", |s| {
        s.parallel.len() == 1 && s.parallel[0].done
    });
    let shared = session(cx);
    let (worker, chat, bot) = cx.update(|cx| {
        let worker = shared.read(cx).parallel[0].session.clone();
        let chat = worker.read(cx).chat_id().to_owned();
        let bot = worker.read(cx).current_bot(cx).unwrap().id;
        (worker, chat, bot)
    });
    let before = cx.update(|cx| cx.windows().len());
    cx.update(|cx| malakt_mahoz::open_threads(&chat, cx).unwrap());
    let threads = cx.update(|cx| cx.windows()[before]);
    ui(cx, threads, |window, _| {
        for id in ["ai-pick-model", "ai-menu"] {
            assert!(window.try_find(id).is_some(), "{id}");
        }
    });

    let effort = Effort::High;
    assert_ne!(cx.update(|cx| worker.read(cx).effort), effort);
    click(cx, threads, "ai-pick-model");
    click(cx, threads, "ai-pick-effort-high");
    press(cx, threads, "escape");
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| worker.read(cx).effort), effort);
    assert_eq!(read(cx, |s| s.bot_choice(&bot).effort), effort);
    let (model, other) = cx.update(|cx| {
        let model = worker.read(cx).model().to_owned();
        let other = shared
            .read(cx)
            .provider
            .models()
            .iter()
            .find(|m| **m != model)
            .unwrap()
            .to_string();
        (model, other)
    });
    let saved = cx.update(|cx| {
        db::shared(cx)
            .read(cx)
            .store
            .setting("ai.efforts")
            .unwrap()
            .unwrap_or_default()
    });
    assert!(saved.contains(&format!(":{model}\":\"high\"")), "{saved}");
    cx.update(|cx| {
        shared.update(cx, |s, cx| {
            s.set_model(&other, cx);
            s.set_model(&model, cx);
        })
    });
    assert_eq!(read(cx, |s| s.effort), effort);

    click(cx, threads, "ai-menu");
    pick_menu_item(cx, threads, "設定");
    ui(cx, threads, |window, _| {
        assert!(window.try_find("ai-settings-toggle").is_some());
        assert!(window.try_find("ai-service-open").is_some());
    });
    click(cx, threads, common::effort_chip(Effort::Low));
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| worker.read(cx).effort), Effort::Low);
    assert_eq!(read(cx, |s| s.bot_choice(&bot).effort), Effort::Low);
    click(cx, threads, "ai-settings-toggle");
    ui(cx, threads, |window, _| {
        assert!(window.try_find("ai-service-open").is_none());
        assert!(window.try_find("ai-pick-model").is_some());
    });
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
    click(cx, window, "ai-deny");
    wait(cx, "ニャーニャー泣い", |s| !s.busy);
    let ix = user_at(cx, "吾輩は猫であ？").unwrap();
    let before = read(cx, |s| s.items.len());

    click(cx, window, ("ai-thread-chip", ix));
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
    click(cx, window, "ai-deny");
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
    click(cx, window, "ai-deny");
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
    let task = store(cx, |s| {
        s.tasks(Scope::All, &TaskFilter::default())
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
    click(cx, window, "ai-deny");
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
    click(cx, window, "ai-deny");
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
    click(cx, window, ("ai-waiting-cancel", bread));
    assert_eq!(read(cx, |s| s.queued.len()), 1);
    assert_eq!(
        read(cx, |s| [s.items[milk].clone(), s.items[bread].clone()]),
        [
            Item::Notice("「前はま」をキャンセルしました".into()),
            Item::User("中で一番獰".into()),
        ]
    );

    world.reply(text_reply("思わなかっ。"));
    click(cx, window, "ai-deny");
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
    click(cx, window, ("ai-waiting-cancel", ix));
    let items = read(cx, |s| s.items.clone());
    assert_eq!(
        items[ix],
        Item::Notice("「メモ.txt」をキャンセルしました".into())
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
    click(cx, window, "ai-new-chat");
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
    let told = malakt_ai::queue::unread_note("吾輩は猫であ？");
    assert!(last.contains(&told), "{last}");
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

    click(cx, window, "ai-deny");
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
    click(cx, window, ("ai-waiting-parallel", ix));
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

#[cfg(unix)]
#[gpui_kit::test]
fn an_answer_that_an_agent_never_ends_reaches_the_bot(cx: &mut TestAppContext) {
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
    let dir = tempfile::tempdir().unwrap();
    let agent = add_agent_command(cx, &common::acp_agent_that_never_ends(dir.path()));
    let shared = session(cx);
    cx.update(|cx| shared.update(cx, |s, cx| s.set_provider(agent, cx)));
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    say(cx, window, &pane, "吾輩は猫である");
    for _ in 0..200 {
        if !read(cx, |s| s.busy) {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
        cx.run_until_parked();
        cx.executor()
            .advance_clock(malakt_ai::acp::ANSWERED_PATIENCE);
        cx.run_until_parked();
    }
    assert!(read(cx, |s| s.items.iter().any(
        |item| format!("{item:?}").contains("終わりの知らせが届かない")
    )));
    assert!(world.sent().is_empty());
}

#[cfg(unix)]
#[gpui_kit::test]
fn an_agent_keeps_its_session_while_it_uses_a_tool(cx: &mut TestAppContext) {
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
    let dir = tempfile::tempdir().unwrap();
    let agent = add_agent_command(cx, &common::acp_agent_that_uses_a_tool(dir.path()));
    let shared = session(cx);
    cx.update(|cx| shared.update(cx, |s, cx| s.set_provider(agent, cx)));
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    say(cx, window, &pane, "吾輩は猫である");
    wait(cx, "返事", |s| !s.busy);
    let said: Vec<Value> = std::fs::read_to_string(dir.path().join("said.jsonl"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let of =
        |method: &str| -> Vec<&Value> { said.iter().filter(|m| m["method"] == method).collect() };
    let started_again = said
        .iter()
        .skip_while(|m| m["method"] != "session/prompt")
        .filter(|m| m["method"] == "session/new")
        .count();
    assert_eq!(started_again, 0);
    let prompts: Vec<&str> = of("session/prompt")
        .iter()
        .map(|m| m["params"]["prompt"][0]["text"].as_str().unwrap())
        .collect();
    assert_eq!(prompts.len(), 2);
    assert!(prompts[0].contains("# これまでの会話"));
    assert!(!prompts[1].contains("# これまでの会話"));
    assert!(prompts[1].starts_with("## ツール list_tasks の結果"));
    assert!(world.sent().is_empty());
}

#[cfg(unix)]
#[gpui_kit::test]
fn an_agent_keeps_its_session_for_the_next_message(cx: &mut TestAppContext) {
    start_keyed(cx, Store::open_in_memory().unwrap(), "k");
    let dir = tempfile::tempdir().unwrap();
    let agent = add_agent_command(cx, &common::acp_agent_that_uses_a_tool(dir.path()));
    let shared = session(cx);
    cx.update(|cx| shared.update(cx, |s, cx| s.set_provider(agent, cx)));
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    say(cx, window, &pane, "吾輩は猫である");
    wait(cx, "返事", |s| !s.busy);
    say(cx, window, &pane, "名前はまだ無い");
    wait(cx, "返事", |s| !s.busy);
    let said: Vec<Value> = std::fs::read_to_string(dir.path().join("said.jsonl"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let after: Vec<&Value> = said
        .iter()
        .skip_while(|m| m["method"] != "session/prompt")
        .collect();
    assert!(after.iter().all(|m| m["method"] != "session/new"));
    let last = after.last().unwrap()["params"]["prompt"][0]["text"]
        .as_str()
        .unwrap();
    assert!(last.starts_with("## ユーザー\n名前はまだ無い"), "{last}");
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_waiting_message_to_an_agent_is_put_in_parallel_by_hand(cx: &mut TestAppContext) {
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
    let dir = tempfile::tempdir().unwrap();
    let agent = add_agent_command(cx, &acp_agent_that_waits(dir.path()));
    let shared = session(cx);
    cx.update(|cx| shared.update(cx, |s, cx| s.set_provider(agent, cx)));
    cx.update(|cx| shared.update(cx, |s, cx| s.set_agent_profile(Some("q7xk2mvp"), cx)));
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    say(cx, window, &pane, "吾輩は猫である");
    wait(cx, "書きはじめる", |_| {
        dir.path().join("asked").exists()
    });
    say(cx, window, &pane, "どこで生れたか");
    wait(cx, "送信待ち", |s| s.queued.len() == 1);
    let ix = user_at(cx, "どこで生れたか").unwrap();
    click(cx, window, ("ai-waiting-parallel", ix));
    wait(cx, "並列の返事", |s| {
        s.parallel.len() == 1 && s.parallel[0].done
    });
    assert!(read(cx, |s| s.queued.is_empty()));
    let branch = read(cx, |s| s.parallel[0].session.clone());
    let shell = cx.update(|cx| branch.read(cx).agent_profile.clone());
    assert_eq!(shell.as_deref(), Some("q7xk2mvp"));
    std::fs::write(dir.path().join("gate"), "").unwrap();
    wait(cx, "元の返事", |s| !s.busy);
    assert!(world.sent().is_empty());
}

fn task_count(cx: &mut TestAppContext) -> usize {
    store(cx, |s| {
        s.tasks(Scope::All, &TaskFilter::default()).unwrap().len()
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
    let (world, window, view, pane) = chat(cx, "sk-ant-1");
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

    click(cx, window, ("ai-edit", 0usize));
    assert!(editing(cx, 0));
    press(cx, window, "secondary-a");
    input(cx, window, "ぷうわり");
    press(cx, window, "escape");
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

    click(cx, window, ("ai-edit", 0usize));
    press(cx, window, "enter");
    assert!(!editing(cx, 0));
    assert!(read(cx, |s| s.edited.is_empty() && !s.busy));
    assert_eq!(world.sent().len(), 1);

    world.reply(text_reply("3 に載せられてぷ。"));
    click(cx, window, ("ai-edit", 0usize));
    press(cx, window, "secondary-a");
    input(cx, window, "ーニャ 3 ら別段");
    press(cx, window, "enter");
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
    assert!(visible(cx, window, ("ai-edited", 0usize)));
    assert_eq!(world.sent().len(), 2);
    let asked = last_asked(&world);
    assert!(asked.starts_with("ーニャ 3 ら別段"), "{asked}");
    assert!(asked.contains(malakt_ai::tools::REWRITTEN_HEAD), "{asked}");
    assert!(
        asked.contains(&malakt_ai::tools::previous_message("ーニャ 2 ら別段")),
        "{asked}"
    );

    world.reply(text_reply("4 に載せられてぷ。"));
    ui(cx, window, |window, cx| {
        pane.update(cx, |pane, cx| pane.focus_input(window, cx));
        window.press("up", cx);
    });
    assert!(editing(cx, 0));
    press(cx, window, "secondary-a");
    input(cx, window, "ーニャ 4 ら別段");
    click(cx, window, "ai-input");
    wait(cx, "かもあと", |s| !s.busy && s.items.len() == 4);
    assert!(!editing(cx, 0));
    assert_eq!(
        read(cx, |s| s.items[0].clone()),
        Item::User("ーニャ 4 ら別段".into())
    );
    assert!(last_asked(&world).contains(&malakt_ai::tools::previous_message("ーニャ 3 ら別段")));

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
    click(cx, window, "ai-deny");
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
    assert!(
        asked.contains(&malakt_ai::tools::previous_message("ャーニャー")),
        "{asked}"
    );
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
    let started = std::time::Instant::now();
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
    assert_stopped_notice(items.last(), started);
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
    click(cx, window, "ai-deny");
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
    assert!(!sent[1]
        .2
        .to_string()
        .contains(malakt_ai::queue::STOPPED_NOTE));
    assert_eq!(task_count(cx), 1);
}

#[gpui_kit::test]
fn a_failed_routing_falls_back_to_a_follow_up(cx: &mut TestAppContext) {
    let (_world, window, pane) = busy_chat(cx);
    say(cx, window, &pane, "当時は何という");
    wait(cx, "感じがあったば", |s| s.queued.len() == 1);
    let error = read(cx, |s| s.error.clone()).expect("まだ無いどこ");
    assert!(error.contains(&malakt_ai::queue::unrouted("")), "{error}");
    let ix = user_at(cx, "当時は何という").unwrap();
    click(cx, window, ("ai-waiting-cancel", ix));
    assert!(read(cx, |s| s.queued.is_empty()));
}

#[gpui_kit::test]
fn the_coordinator_model_is_chosen_in_settings(cx: &mut TestAppContext) {
    let (world, window, pane) = busy_chat(cx);
    let current = read(cx, |s| s.model().to_owned());
    assert_eq!(read(cx, |s| s.coordinator_model()), current);
    open_settings(cx, window, &pane);
    let pick = |cx: &mut TestAppContext, n: usize| {
        click(cx, window, "ai-coordinator");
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

    let (world, window, _view, pane) = chat(cx, "k");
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

    let in_tab = json!({"command": "echo in-tab", "explain": "q7xk2mvp"});
    world.tool("t1", "run_shell", in_tab);
    world.reply(text_reply("ていた事だ。"));
    say(cx, window, &pane, "echo して");
    let text = read(cx, |s| s.pending.as_ref().map(|p| p.text.clone())).expect("であったそ");
    assert!(
        text.starts_with("q7xk2mvp") && text.ends_with("echo in-tab"),
        "{text}"
    );
    click(cx, window, "ai-allow");
    wait(cx, "は書生という人間", |s| !s.busy);
    let message = world.sent()[0].2["messages"][0]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        message.contains(&format!(
            "{} {}",
            malakt_ai::tools::shell_place("sh", true),
            malakt_ai::shell::SH_GUIDE
        )),
        "{message}"
    );
    let lines = shell_texts(cx);
    let standard = Shell::standard();
    if standard.name() != "sh" {
        assert_eq!(lines[0], "[sh] $ echo in-tab");
    }
    assert!(lines.iter().any(|l| l == "in-tab"));

    cx.update(|cx| term::shared(cx).update(cx, |terms, cx| terms.activate(None, cx)));
    let on_ai = json!({"command": "echo on-ai", "explain": "h4n8wz"});
    world.tool("t2", "run_shell", on_ai);
    world.reply(text_reply("ていた事だ。"));
    say(cx, window, &pane, "のは時々");
    let text = read(cx, |s| s.pending.as_ref().map(|p| p.text.clone())).expect("であったそ");
    assert!(
        text.starts_with("h4n8wz") && text.ends_with("echo on-ai"),
        "{text}"
    );
    click(cx, window, "ai-allow");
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
    let saved = store(cx, |s| s.setting("ai.shell").unwrap());
    assert_eq!(saved.as_deref(), Some("dash"));

    cx.update(|cx| term::shared(cx).update(cx, |terms, cx| terms.set_ai_profile(None, cx)));
    assert_eq!(cx.update(|cx| term::ai_shell(cx)), standard);
}

fn wsl_profiles(distros: &[&str]) -> Vec<malakt_term::Profile> {
    distros
        .iter()
        .map(|distro| malakt_term::Profile {
            id: format!("wsl:{distro}"),
            name: (*distro).into(),
            kind: malakt_term::profile::Kind::Wsl,
            program: "wsl.exe".into(),
            args: vec!["-d".into(), (*distro).into()],
        })
        .collect()
}

#[gpui_kit::test]
fn the_usage_shell_follows_the_ai_tab_shell_until_chosen_and_is_kept_across_a_restart(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    use malakt_mahoz::term;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    let _world = start_with(a, Store::open(&path).unwrap());
    a.update(|cx| {
        term::shared(cx).update(cx, |terms, cx| {
            terms.set_profiles(wsl_profiles(&["q7xk2mvp", "h3nd8wzr"]), cx)
        })
    });
    assert_eq!(a.update(|cx| term::usage_shell(cx)), Shell::standard());
    a.update(|cx| {
        term::shared(cx).update(cx, |terms, cx| {
            terms.set_ai_profile(Some("wsl:q7xk2mvp"), cx)
        })
    });
    assert_eq!(a.update(|cx| term::usage_shell(cx)).name(), "q7xk2mvp");
    a.update(|cx| {
        term::shared(cx).update(cx, |terms, cx| {
            terms.set_usage_profile(Some("wsl:h3nd8wzr"), cx)
        })
    });
    assert_eq!(a.update(|cx| term::usage_shell(cx)).name(), "h3nd8wzr");
    assert_eq!(a.update(|cx| term::ai_shell(cx)).name(), "q7xk2mvp");
    let saved = store(a, |s| s.setting("ai.usage_shell").unwrap());
    assert_eq!(saved.as_deref(), Some("wsl:h3nd8wzr"));

    let _again = start_with(b, Store::open(&path).unwrap());
    b.update(|cx| {
        let terms = term::shared(cx).read(cx);
        assert_eq!(terms.usage_profile.as_deref(), Some("wsl:h3nd8wzr"));
        assert_eq!(terms.ai_profile.as_deref(), Some("wsl:q7xk2mvp"));
    });
    assert_eq!(b.update(|cx| term::usage_shell(cx)).name(), "h3nd8wzr");
    b.update(|cx| term::shared(cx).update(cx, |terms, cx| terms.set_usage_profile(None, cx)));
    assert_eq!(b.update(|cx| term::usage_shell(cx)).name(), "q7xk2mvp");
    assert_eq!(store(b, |s| s.setting("ai.usage_shell").unwrap()), None);
}

#[gpui_kit::test]
fn the_chatgpt_usage_is_read_by_codex_in_the_shell_chosen_in_the_model_settings(
    cx: &mut TestAppContext,
) {
    use malakt_mahoz::term;

    let world = start(cx);
    let spawned: Arc<Mutex<Vec<Vec<String>>>> = Arc::default();
    let seen = spawned.clone();
    cx.update(|cx| {
        malakt_mahoz::usage::set_talk(
            Arc::new(move |spec: &Spec, _: &[String]| {
                seen.lock()
                    .unwrap()
                    .push(std::iter::once(spec.program.clone()).chain(spec.args.clone()).collect());
                Ok(vec![
                    json!({"id": 0, "result": {}}).to_string(),
                    json!({"id": 1, "result": {"account": {"type": "chatgpt", "email": "qm9z4s7s@ij8nrifm.example", "planType": "plus"}}}).to_string(),
                    json!({"id": 2, "result": {"rateLimits": {"primary": {"usedPercent": 7, "windowDurationMins": 300}}}}).to_string(),
                ])
            }),
            cx,
        )
    });
    let mut account = malakt_ai::chatgpt::Account::for_this_pc();
    account.client_id = Some("oaiapp_h2xq6pjt".into());
    account.email = Some("qm9z4s7s@ij8nrifm.example".into());
    account.refresh_token = Some("rt_test".into());
    account.save(&*world.keys).unwrap();
    cx.update(|cx| {
        term::shared(cx).update(cx, |terms, cx| {
            terms.set_profiles(wsl_profiles(&["q7xk2mvp", "h3nd8wzr"]), cx);
            terms.set_ai_profile(Some("wsl:q7xk2mvp"), cx);
        })
    });
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    open_settings(cx, window, &pane);
    assert!(!found(cx, window, "usage-shell-choice"));
    pick_service(cx, window, Provider::ChatGpt);
    wait(cx, "ものを見たしかも", |s| s.on_chatgpt_plan());
    let distros = |cx: &mut TestAppContext, count: usize| {
        for _ in 0..200 {
            if spawned.lock().unwrap().len() >= count {
                break;
            }
            cx.executor().advance_clock(Duration::from_millis(50));
            cx.run_until_parked();
        }
        let spawned = spawned.lock().unwrap();
        assert_eq!(spawned.len(), count);
        assert!(spawned.iter().all(|args| args[0] == "wsl.exe"));
        spawned
            .iter()
            .map(|args| args[2].clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(distros(cx, 1), ["q7xk2mvp"]);

    reveal(cx, window, "ai-chat", "usage-shell-choice");
    let shows = |window: &mut gpui_kit::Window, label: &str| {
        window
            .find_all_by_label(label)
            .into_iter()
            .any(|e| e.visible() && e.path().contains(&"usage-shell-choice-name".into()))
    };
    ui(cx, window, |window, _| {
        assert!(shows(window, "AI のタブと同じ（q7xk2mvp）"));
        assert!(!window.find("usage-shell-choice-reset").visible());
    });
    click(cx, window, "usage-shell-choice");
    pick_menu_item(cx, window, "h3nd8wzr");
    assert_eq!(cx.update(|cx| term::usage_shell(cx)).name(), "h3nd8wzr");
    assert_eq!(distros(cx, 2), ["q7xk2mvp", "h3nd8wzr"]);
    ui(cx, window, |window, _| {
        assert!(shows(window, "h3nd8wzr"));
        assert!(window.find("usage-shell-choice-reset").visible());
    });

    cx.update(|cx| {
        term::shared(cx).update(cx, |terms, cx| {
            terms.set_ai_profile(Some("wsl:h3nd8wzr"), cx)
        })
    });
    cx.run_until_parked();
    assert_eq!(spawned.lock().unwrap().len(), 2);

    click(cx, window, "usage-shell-choice-reset");
    assert_eq!(cx.update(|cx| term::usage_shell(cx)).name(), "h3nd8wzr");
    cx.update(|cx| {
        term::shared(cx).update(cx, |terms, cx| {
            terms.set_ai_profile(Some("wsl:q7xk2mvp"), cx)
        })
    });
    assert_eq!(distros(cx, 3), ["q7xk2mvp", "h3nd8wzr", "q7xk2mvp"]);
    assert_eq!(
        cx.update(|cx| malakt_mahoz::usage::shared(cx)
            .read(cx)
            .meter(malakt_mahoz::usage::Plan::ChatGpt)
            .and_then(|m| m.plan.clone())),
        Some("Plus".into())
    );
}

fn agents_do_not_start(cx: &mut TestAppContext) {
    cx.update(|cx| {
        malakt_mahoz::ai::agents::set_ask(
            Arc::new(
                |_: &malakt_ai::provider::Compat, _: &malakt_ai::shell::Shell, _: &str| {
                    Err("名前はまだ無い。".into())
                },
            ),
            cx,
        )
    });
}

#[gpui_kit::test]
fn the_plan_left_of_agents_over_acp_is_read_in_the_agents_shell(cx: &mut TestAppContext) {
    use malakt_mahoz::term;
    use malakt_mahoz::usage::Plan;

    agents_do_not_start(cx);
    let _world = start(cx);
    let spawned: Arc<Mutex<Vec<Vec<String>>>> = Arc::default();
    let seen = spawned.clone();
    let ran_in: Arc<Mutex<Vec<String>>> = Arc::default();
    let ran = ran_in.clone();
    cx.update(|cx| {
        malakt_mahoz::usage::set_talk(
            Arc::new(move |spec: &Spec, _: &[String]| {
                seen.lock()
                    .unwrap()
                    .push(std::iter::once(spec.program.clone()).chain(spec.args.clone()).collect());
                Ok(vec![
                    json!({"id": 1, "result": {"account": {"type": "chatgpt", "planType": "pro"}}}).to_string(),
                    json!({"id": 2, "result": {"rateLimits": {"primary": {"usedPercent": 30, "windowDurationMins": 300}}}}).to_string(),
                ])
            }),
            cx,
        );
        malakt_mahoz::usage::set_shell_run(
            Arc::new(move |command: &str, shell: &malakt_ai::shell::Shell| {
                if command == "cursor-agent --help" {
                    return Ok("  usage [options]".into());
                }
                if command == "cursor-agent usage --help" {
                    return Ok("Usage: cursor-agent usage [options]\n  --json".into());
                }
                ran.lock().unwrap().push(shell.name());
                if command == "cursor-agent usage --json" {
                    return Ok(json!({"status": "planUsage", "period": "monthly",
                        "usedPercent": 55})
                    .to_string());
                }
                assert_eq!(command, "agy usage --json");
                Ok(json!({"groups": [{"name": "Gemini Pro", "buckets": [
                    {"window": "weekly", "remaining_fraction": 0.6}]}]})
                .to_string())
            }),
            cx,
        );
        term::shared(cx).update(cx, |terms, cx| {
            terms.set_profiles(wsl_profiles(&["q7xk2mvp", "h3nd8wzr"]), cx);
            terms.set_ai_profile(Some("wsl:q7xk2mvp"), cx);
        })
    });
    let agent = |id: &str| *Provider::ALL.iter().find(|p| p.as_str() == id).unwrap();
    let shared = session(cx);
    cx.update(|cx| {
        shared.update(cx, |s, cx| {
            s.set_provider(agent("acp-codex"), cx);
            s.set_agent_profile(Some("wsl:h3nd8wzr"), cx);
        })
    });
    let (window, view) = open(cx, wide());
    open_chat(cx, window, &view);
    let meter = |cx: &mut TestAppContext, plan: Plan| {
        for _ in 0..200 {
            let found = cx.update(|cx| {
                malakt_mahoz::usage::shared(cx)
                    .read(cx)
                    .meter(plan)
                    .map(|m| (m.service.clone(), m.plan.clone(), m.windows[0].percent))
            });
            if let Some(found) = found {
                return found;
            }
            cx.executor().advance_clock(Duration::from_millis(50));
            cx.run_until_parked();
        }
        panic!("{plan:?}");
    };
    assert_eq!(
        meter(cx, Plan::Codex),
        ("ChatGPT".into(), Some("Pro".into()), 30.)
    );
    let spawned = spawned.lock().unwrap().clone();
    assert_eq!(spawned.len(), 1);
    assert_eq!(spawned[0][..3], ["wsl.exe", "-d", "h3nd8wzr"]);
    assert!(found(cx, window, "ai-usage-face"));

    cx.update(|cx| shared.update(cx, |s, cx| s.set_provider(agent("acp-claude"), cx)));
    cx.run_until_parked();
    cx.update(|cx| {
        let usage = malakt_mahoz::usage::shared(cx);
        assert!(usage.read(cx).meter(Plan::ClaudeCode).is_none());
        assert_eq!(
            usage.read(cx).meter_error(Plan::ClaudeCode).as_deref(),
            Some("未設定")
        );
    });
    click(cx, window, "ai-usage");
    assert!(found(cx, window, "ai-usage-page"));
    click(cx, window, "ai-usage");

    cx.update(|cx| shared.update(cx, |s, cx| s.set_provider(agent("acp-agy"), cx)));
    assert_eq!(
        meter(cx, Plan::Antigravity),
        ("Antigravity".into(), None, 40.)
    );
    assert_eq!(ran_in.lock().unwrap().clone(), ["h3nd8wzr"]);

    cx.update(|cx| shared.update(cx, |s, cx| s.set_provider(agent("acp-cursor"), cx)));
    assert_eq!(
        meter(cx, Plan::CursorAgent),
        ("Grok Build".into(), None, 55.)
    );
    assert_eq!(ran_in.lock().unwrap().clone(), ["h3nd8wzr", "h3nd8wzr"]);
    click(cx, window, "ai-usage");
    let shell_row = |cx: &mut TestAppContext| {
        let mut shown = String::new();
        look(cx, window, |window, _| {
            let row = window.find("ai-context-shell");
            shown = row.label().unwrap_or_default().to_string();
        });
        shown
    };
    assert_eq!(shell_row(cx), "シェル h3nd8wzr");
    cx.update(|cx| shared.update(cx, |s, cx| s.set_agent_profile(None, cx)));
    cx.run_until_parked();
    assert!(shell_row(cx).starts_with("シェル 標準（"));
}

#[gpui_kit::test]
fn a_go_model_of_opencode_over_acp_shows_what_is_left_of_go(cx: &mut TestAppContext) {
    use malakt_mahoz::usage::Plan;

    agents_do_not_start(cx);
    let world = start(cx);
    let asked: Arc<Mutex<Vec<(String, String)>>> = Arc::default();
    let seen = asked.clone();
    let mut config = world.config.clone().unwrap();
    config.get = Arc::new(move |url: &str, headers: &[(&'static str, String)]| {
        let key = headers.iter().map(|(_, v)| v.clone()).collect();
        seen.lock().unwrap().push((url.to_owned(), key));
        Ok(json!({"usage": {"weekly": {"percent": 20}}}).to_string())
    });
    cx.update(|cx| {
        ai::init(config.clone(), cx);
        malakt_mahoz::usage::init(config.clone(), cx);
        config.keys.set(Provider::OpenCodeGo, "q7xk2mvp").unwrap();
    });
    agents_do_not_start(cx);
    let opencode = *Provider::ALL
        .iter()
        .find(|p| p.as_str() == "acp-opencode")
        .unwrap();
    let shared = session(cx);
    cx.update(|cx| {
        shared.update(cx, |s, cx| {
            s.set_provider(opencode, cx);
            s.set_model("opencode-go/h3nd8wzr", cx);
        })
    });
    let (window, view) = open(cx, wide());
    open_chat(cx, window, &view);
    for _ in 0..200 {
        cx.executor().advance_clock(Duration::from_millis(50));
        cx.run_until_parked();
    }
    assert!(found(cx, window, "ai-usage-face"));
    let percent = cx.update(|cx| {
        malakt_mahoz::usage::shared(cx)
            .read(cx)
            .meter(Plan::OpenCode)
            .map(|m| m.windows[0].percent)
    });
    assert_eq!(percent, Some(20.));
    assert_eq!(
        asked.lock().unwrap().last().unwrap(),
        &(
            malakt_ai::usage::GO_USAGE_URL.to_owned(),
            "Bearer q7xk2mvp".to_owned()
        )
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn endless_output_stays_bounded_and_can_be_stopped(cx: &mut TestAppContext) {
    let _world = start(cx);
    let (window, view) = open(cx, wide());
    open_chat(cx, window, &view);
    open_shell(cx, window);
    click_input_press(cx, window, "ai-shell-input", "yes q7xk2mvp", "enter");
    wait(cx, "所でニャ", |s| s.shell_dropped > 20_000);
    let (lines, last) = read(cx, |s| {
        (s.shell.len(), s.shell.last().map(|l| l.text.to_string()))
    });
    assert!(lines <= 5000, "{lines}");
    assert_eq!(last.as_deref(), Some("q7xk2mvp"));
    click(cx, window, "ai-shell-kill");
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
    click_input_press(
        cx,
        window,
        "ai-shell-input",
        "seq 1 3000; sleep 2; seq 3001 7000",
        "enter",
    );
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
    press(cx, window, CTRL_C_COPIES_SHELL_OUTPUT_ON_EVERY_OS);
    assert_eq!(clipboard(cx).as_deref(), Some("hello-copy"));

    let command = row(cx, 0);
    drag(
        cx,
        point(command.left() + px(1.), command.center().y),
        point(out.left() + px(400.), out.center().y),
    );
    press(cx, window, "secondary-shift-c");
    assert_eq!(
        clipboard(cx),
        Some(format!("{}\nhello-copy", cmd_line("echo hello-copy")))
    );

    cx.update(|cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("before".into())));
    let at = point(out.left() + px(30.), out.center().y);
    drag(cx, at, at);
    press(cx, window, CTRL_C_COPIES_SHELL_OUTPUT_ON_EVERY_OS);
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

    click(cx, window, "ai-input");
    let picked = drag_across(cx, ("ai-user", 0), 19.);
    assert_eq!(picked.trim(), "で聞くとそれは書生とい");
    press(cx, window, "secondary-c");
    let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|i| i.text()));
    assert_eq!(copied.as_deref(), Some("で聞くとそれは書生とい"));

    assert_eq!(
        drag_across(cx, ("ai-notice", 1), 15.).trim(),
        "AI で生れたかと"
    );
    assert_eq!(
        drag_across(cx, ("ai-error-body", 2), 0.).trim(),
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
            let draft = TaskDraft::titled("恐ろしいとも思");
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
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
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
    click(cx, window, "nav-home");
    click(cx, window, ("ai-ref", 0usize));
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
    assert!(visible(cx, window, ("ai-ref", 0usize)));
}

#[gpui_kit::test]
fn workspaces_and_tasks_are_dropped_on_bots_in_panes_and_other_windows(cx: &mut TestAppContext) {
    use gpui_kit::{Modifiers, MouseButton, VisualTestContext};
    use malakt_mahoz::state::Nav;
    let mut store = Store::open_in_memory().unwrap();
    let helper = store.create_ai_bot("ghk0jent", "").unwrap();
    let _world = start_keyed(cx, store, "k");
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
    click(cx, window, ("ws", row));
    cx.update(|cx| assert_eq!(view.read(cx).nav, Nav::Workspace(event.clone())));
    press(cx, window, "secondary-c");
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
        press(cx, window, "down");
        press(cx, window, "secondary-c");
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
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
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
    let pick = |cx: &mut TestAppContext, label: &str| pick(cx, window, label);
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
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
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
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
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
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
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
    assert!(
        error.contains(&ai::NoKey::Instruction.text(Provider::Claude)),
        "{error}"
    );
    assert!(!run.seen, "書生という人間中で一番");
    let jobs = cx.update(|cx| db::shared(cx).read(cx).store.repeat_ai_jobs().unwrap());
    assert!(jobs[0].failed);

    world.keys.set(Provider::Claude, "k").unwrap();
    world.tool(
        "t1",
        "add_comment",
        json!({"task_id": copy, "body": "下書き"}),
    );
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
fn a_repeat_run_runs_commands_and_deletes_without_asking(cx: &mut TestAppContext) {
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
    let replies = world.replies.clone();
    let copy = repeated_copy(cx, "PR じめじ");
    replies.lock().unwrap().push_back(Ok(tool_reply(
        "t1",
        "run_shell",
        json!({"command": "echo repeat-ran"}),
    )));
    world.tool("t2", "delete_task", json!({"id": copy}));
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
    assert!(first.contains("確認なしで使えます"), "{first}");
    let ran = &sent[1].2["messages"].as_array().unwrap().last().unwrap()["content"][0];
    assert_ne!(ran["is_error"], true, "{ran}");
    assert!(
        ran["content"].as_str().unwrap().contains("repeat-ran"),
        "{ran}"
    );
    let deleted = &sent[2].2["messages"].as_array().unwrap().last().unwrap()["content"][0];
    assert_ne!(deleted["is_error"], true, "{deleted}");
    assert!(cx.update(|cx| db::shared(cx).read(cx).store.task(&copy).is_err()));
}

#[gpui_kit::test]
fn a_stopped_repeat_keeps_its_instruction_for_a_retry(cx: &mut TestAppContext) {
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
    let session = session(cx);
    cx.update(|cx| session.update(cx, |s, cx| s.refresh_key(cx)));
    cx.run_until_parked();
    let copy = repeated_copy(cx, "捕えて煮て食うという話で");
    assert!(read(cx, |s| s.busy), "番獰悪な種族であっ");
    cx.update(|cx| session.update(cx, |s, cx| s.stop(cx)));
    cx.run_until_parked();
    let run = read(cx, |s| s.runs.last().cloned().unwrap());
    assert_eq!(run.kind, RunKind::Repeat);
    assert_eq!(run.error.as_deref(), Some(ai::stopped_reason()));
    let jobs = cx.update(|cx| db::shared(cx).read(cx).store.repeat_ai_jobs().unwrap());
    assert_eq!(jobs.len(), 1, "とで聞くとそれは");
    assert!(jobs[0].failed, "どこで生れたかとんと");

    world.tool(
        "t1",
        "add_comment",
        json!({"task_id": copy, "body": "下書き"}),
    );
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
    let _world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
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
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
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
    click(cx, window, "ws-schedules");
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).sub_modal,
            Some(malakt_mahoz::state::SubModal::Schedules)
        )
    });
    click(cx, window, "schedule-add");
    cx.run_until_parked();
    assert_eq!(
        schedules_in(cx, Some(&workspace))[0].title,
        "新規定時タスク"
    );
    name_keeps_apart(cx, window, "schedule-title", ("schedule-state", 0usize));
    ui(cx, window, |window, _| window.activate_window());
    input(cx, window, "いた事だけは記");
    press(cx, window, "enter");
    click(cx, window, "schedule-ai");
    input(cx, window, "捕えて煮て食うという話で");
    press(cx, window, "enter");
    let made = schedules_in(cx, Some(&workspace)).remove(0);
    assert_eq!(made.title, "いた事だけは記");
    assert_eq!(made.ai, "捕えて煮て食うという話で");
    assert!(
        made.rule.label().starts_with("毎週 "),
        "{}",
        made.rule.label()
    );
    assert!(schedules_in(cx, None).is_empty());
    click(cx, window, ("schedule-state", 0usize));
    pick(cx, window, "停止");
    assert!(!schedules_in(cx, Some(&workspace))[0].enabled);
    click(cx, window, ("schedule-state", 0usize));
    pick(cx, window, "有効");
    assert!(schedules_in(cx, Some(&workspace))[0].enabled);
    press(cx, window, "escape");
    press(cx, window, "escape");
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
    world.tool("t1", "add_comment", json!({"task_id": task, "body": draft}));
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

    click(cx, window, "ai-promo-open");
    let pane = cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.modal, malakt_mahoz::Modal::None);
        assert!(view.ai_open);
        view.ai_pane.clone().expect("チャットが開く")
    });
    click(cx, window, "ai-empty-key");
    assert!(cx.update(|cx| pane.read(cx).settings_open));
    assert!(world.sent().is_empty());
    assert!(world.fetched.lock().unwrap().is_empty());
}

fn agents_here(world: &World, ids: &[&str]) {
    *world.agents.lock().unwrap() = ids.iter().map(|id| (*id).to_owned()).collect();
}

#[gpui_kit::test]
fn the_first_start_takes_the_agent_in_use_and_lists_it_first(cx: &mut TestAppContext) {
    let world = start(cx);
    agents_here(&world, &["acp-codex", "acp-claude"]);
    let (window, view) = open(cx, wide());
    offer_ai(cx, &view);
    cx.update(|cx| assert_eq!(view.read(cx).modal, malakt_mahoz::Modal::AiPromo));
    ui(cx, window, |window, _| {
        assert!(window.find("ai-promo-acp-codex").visible());
        assert!(window.find("ai-promo-acp-claude").visible());
    });
    assert_eq!(read(cx, |s| s.provider.as_str()), "acp-codex");
    let saved = store(cx, |s| s.setting("ai.provider").unwrap());
    assert_eq!(saved.as_deref(), Some("acp-codex"));
    let listed = read(cx, |s| s.providers());
    let first: Vec<&str> = listed.iter().take(3).map(|p| p.as_str()).collect();
    assert_eq!(first, ["acp-codex", "acp-claude", "claude"]);
    assert_eq!(listed.len(), Provider::ALL.len());
    assert!(!read(cx, |s| s.models_loading()));
    assert!(world.sent().is_empty());

    click(cx, window, "ai-promo-acp-claude");
    assert_eq!(read(cx, |s| s.provider.as_str()), "acp-claude");
    let saved = store(cx, |s| s.setting("ai.provider").unwrap());
    assert_eq!(saved.as_deref(), Some("acp-claude"));
    cx.update(|cx| assert_eq!(view.read(cx).modal, malakt_mahoz::Modal::AiPromo));
}

#[gpui_kit::test]
fn an_agent_in_use_leaves_the_service_already_chosen(cx: &mut TestAppContext) {
    let mut saved = Store::open_in_memory().unwrap();
    saved.set_setting("ai.provider", Some("openai")).unwrap();
    let world = start_with(cx, saved);
    agents_here(&world, &["acp-codex"]);
    let (_window, view) = open(cx, wide());
    offer_ai(cx, &view);
    assert_eq!(read(cx, |s| s.provider), Provider::OpenAi);
    assert_eq!(read(cx, |s| s.providers()[0].as_str()), "acp-codex");
}

#[gpui_kit::test]
fn an_agent_in_use_leaves_the_service_with_a_saved_key(cx: &mut TestAppContext) {
    let world = start(cx);
    world
        .keys
        .set(Provider::Claude, "sk-ant-test-12345678")
        .unwrap();
    agents_here(&world, &["acp-codex"]);
    let (_window, view) = open(cx, wide());
    offer_ai(cx, &view);
    assert_eq!(read(cx, |s| s.provider), Provider::Claude);
    assert_eq!(store(cx, |s| s.setting("ai.provider").unwrap()), None);
}

#[gpui_kit::test]
fn an_agent_in_use_leaves_the_service_with_a_key_in_the_environment(cx: &mut TestAppContext) {
    let world = start(cx);
    let mut config = world.config.clone().unwrap();
    config.env = Arc::new(|name| (name == "ANTHROPIC_API_KEY").then(|| "q7xk2mvp".to_owned()));
    cx.update(|cx| malakt_mahoz::ai::init(config, cx));
    agents_here(&world, &["acp-codex"]);
    let (_window, view) = open(cx, wide());
    offer_ai(cx, &view);
    assert_eq!(read(cx, |s| s.provider), Provider::Claude);
    cx.update(|cx| assert_eq!(view.read(cx).modal, malakt_mahoz::Modal::None));
}

#[gpui_kit::test]
fn the_ai_promo_keeps_its_buttons_in_a_low_window_and_its_round_corners(cx: &mut TestAppContext) {
    use malakt_mahoz::theme::{self, Choice};
    let world = start(cx);
    let agents = Provider::ALL.into_iter().filter(|p| p.is_agent());
    let ids: Vec<&str> = agents.map(|p| p.as_str()).collect();
    agents_here(&world, &ids);
    let low = size(px(900.), px(420.));
    let (window, view) = open(cx, low);
    offer_ai(cx, &view);
    ui(cx, window, |window, _| {
        for id in ["ai-promo-never", "modal-cancel", "ai-promo-open"] {
            let bounds = window.find(id).bounds();
            assert!(bounds.bottom() < low.height, "{id} {bounds:?}");
        }
    });
    for choice in [Choice::Light, Choice::Dark] {
        ui(cx, window, |window, cx| {
            theme::set(choice, window, cx).unwrap()
        });
        round_corners_show_what_is_around(cx, window, &format!("ai-promo {choice:?}"));
    }
}

#[gpui_kit::test]
fn the_first_look_follows_the_ai_promo(cx: &mut TestAppContext) {
    let _world = start(cx);
    let (window, view) = open(cx, wide());
    cx.update(|cx| {
        view.update(cx, |view, cx| {
            view.offer_first_look(cx);
            view.offer_ai(cx);
        })
    });
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(view.read(cx).modal, malakt_mahoz::Modal::AiPromo));
    click(cx, window, "modal-cancel");
    cx.update(|cx| assert_eq!(view.read(cx).modal, malakt_mahoz::Modal::FirstLook));
    click(cx, window, "first-look-done");
    cx.update(|cx| assert_eq!(view.read(cx).modal, malakt_mahoz::Modal::None));
}

#[gpui_kit::test]
fn the_ai_promo_and_the_first_look_are_told_in_both_languages(cx: &mut TestAppContext) {
    use malakt_words::{within, Lang};
    let _world = start(cx);
    let (window, view) = open(cx, wide());
    let told = |cx: &mut TestAppContext, lang: Lang, ids: &[&'static str]| {
        within(lang, || {
            cx.update(|cx| view.update(cx, |_, cx| cx.notify()));
            cx.run_until_parked();
            let mut labels = Vec::new();
            ui(cx, window, |window, _| {
                for id in ids {
                    labels.extend(window.find(*id).label().map(str::to_owned));
                }
            });
            labels
        })
    };
    cx.update(|cx| {
        view.update(cx, |view, cx| {
            view.offer_first_look(cx);
            view.offer_ai(cx);
        })
    });
    cx.run_until_parked();
    let promo = ["ai-promo-never", "modal-cancel", "ai-promo-open"];
    let japanese = ["二度と表示しない", "キャンセル", "botsを開く"];
    let english = ["Don't show again", "Cancel", "Open bots"];
    assert_eq!(told(cx, Lang::En, &promo), english);
    assert_eq!(told(cx, Lang::Ja, &promo), japanese);
    click(cx, window, "modal-cancel");
    let done = ["first-look-done"];
    assert_eq!(told(cx, Lang::En, &done), ["Get started"]);
    assert_eq!(told(cx, Lang::Ja, &done), ["始める"]);
}

#[gpui_kit::test]
fn the_first_look_comes_alone_when_the_ai_promo_stays_hidden(cx: &mut TestAppContext) {
    let world = start(cx);
    world
        .keys
        .set(Provider::Claude, "sk-ant-test-12345678")
        .unwrap();
    let (_window, view) = open(cx, wide());
    cx.update(|cx| {
        view.update(cx, |view, cx| {
            view.offer_first_look(cx);
            view.offer_ai(cx);
        })
    });
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(view.read(cx).modal, malakt_mahoz::Modal::FirstLook));
}

#[gpui_kit::test]
fn the_ai_promo_can_be_hidden_for_good(cx: &mut TestAppContext) {
    let _world = start(cx);
    let (window, view) = open(cx, wide());
    let hidden = |cx: &mut TestAppContext| {
        store(cx, |s| {
            s.setting(malakt_mahoz::state::AI_PROMO_SETTING).unwrap()
        })
    };

    offer_ai(cx, &view);
    click(cx, window, "modal-cancel");
    cx.update(|cx| {
        assert_eq!(view.read(cx).modal, malakt_mahoz::Modal::None);
        assert!(!view.read(cx).ai_open);
    });
    assert_eq!(hidden(cx), None);
    offer_ai(cx, &view);
    cx.update(|cx| assert_eq!(view.read(cx).modal, malakt_mahoz::Modal::AiPromo));
    press(cx, window, "escape");
    cx.update(|cx| assert_eq!(view.read(cx).modal, malakt_mahoz::Modal::None));

    offer_ai(cx, &view);
    click(cx, window, "ai-promo-never");
    assert_eq!(hidden(cx).as_deref(), Some("1"));
    cx.update(|cx| assert_eq!(view.read(cx).modal, malakt_mahoz::Modal::None));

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
    click(cx, window, "ws-schedules");
    click(cx, window, "schedule-add");
    cx.run_until_parked();
    ui(cx, window, |window, _| window.activate_window());
    input(cx, window, "捕えて煮て食");
    press(cx, window, "enter");

    click(cx, window, "schedule-url-input");
    input(cx, window, "https://qcfnxa85.example/ b.example/x");
    press(cx, window, "enter");
    click(cx, window, "schedule-status");
    pick(cx, window, "進行中");
    click(cx, window, "schedule-priority");
    pick(cx, window, "高");
    click(cx, window, "schedule-start");
    pick(cx, window, "翌日");
    click(cx, window, "schedule-percent");
    pick(cx, window, "50%");
    click(cx, window, "schedule-description");
    input(cx, window, "ぬ何でも薄暗いじ");
    press(cx, window, "enter");
    click(cx, window, "schedule-category-input");
    input(cx, window, "かと");
    press(cx, window, "enter");
    click(cx, window, "schedule-subtask-input");
    input(cx, window, "いどこで生れた");
    press(cx, window, "enter");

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

    click(cx, window, ("schedule-url-remove", 1usize));
    assert_eq!(
        schedules_in(cx, Some(&workspace))[0].task.urls,
        ["https://qcfnxa85.example/"]
    );
    drop_text_on(
        cx,
        window,
        "schedule-status",
        "吾輩は猫である。 https://w3nd8r.example/b",
    );
    assert_eq!(
        schedules_in(cx, Some(&workspace))[0].task.urls,
        ["https://qcfnxa85.example/", "https://w3nd8r.example/b"]
    );
    click(cx, window, ("schedule-url-remove", 1usize));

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

fn drop_files(cx: &mut TestAppContext, window: AnyWindowHandle, paths: Vec<std::path::PathBuf>) {
    drop_on(cx, window, "ai-input", paths);
}

#[gpui_kit::test]
fn files_are_attached_by_drop_and_paste(cx: &mut TestAppContext) {
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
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
    click(cx, window, ("ai-file-open", 2usize));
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
    click(cx, window, ("ai-file-remove", 2usize));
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
    assert!(visible(cx, window, ("ai-sent-file", 0usize)));
    click(cx, window, ("ai-sent-file", 0usize));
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

#[gpui_kit::test]
fn a_file_that_cannot_be_passed_is_told_with_the_shown_name_of_the_model(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    store
        .set_setting("ai.model_names", Some(r#"{"k9tb4xhw":"K9tb 4xhw"}"#))
        .unwrap();
    let world = start_keyed(cx, store, "k");
    let session = session(cx);
    cx.update(|cx| {
        session.update(cx, |s, cx| {
            s.set_arrange(false, cx);
            s.set_model("k9tb4xhw", cx);
        })
    });
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    let dir = tempfile::tempdir().unwrap();
    let song = dir.path().join("h4nd.mp3");
    std::fs::write(&song, [0xFF, 0xFB, 0x90, 0, 1, 2, 3]).unwrap();
    drop_files(cx, window, vec![song]);
    wait(cx, "いうものを見た", |s| {
        s.files.len() == 1 && !s.files_loading()
    });

    world.reply(text_reply("とも思わなか。"));
    say(cx, window, &pane, "たしかも？");
    wait(cx, "かしその当", |s| !s.busy && s.items.len() >= 3);
    assert_eq!(world.sent()[0].2["model"], "k9tb4xhw");
    let items = read(cx, |s| s.items.clone());
    assert!(
        items.iter().any(|item| matches!(item, Item::Notice(n)
            if n.contains("h4nd.mp3")
                && n.contains(Provider::Claude.label())
                && n.contains("K9tb 4xhw")
                && !n.contains("k9tb4xhw"))),
        "{items:?}"
    );
}

fn ollama_text(text: &str) -> Value {
    json!({"done": true, "done_reason": "stop", "message": {"role": "assistant", "content": text}})
}

fn choose_local(cx: &mut TestAppContext, window: AnyWindowHandle, pane: &Entity<AiPane>) {
    open_settings(cx, window, pane);
    let shared = session(cx);
    cx.update(|cx| shared.update(cx, |s, cx| s.set_provider(Provider::Local, cx)));
    wait(cx, "種族であったそうだこ", |s| !s.local_searching);
}

#[gpui_kit::test]
fn a_local_model_without_depths_shows_none_and_sends_none(cx: &mut TestAppContext) {
    let world = start(cx);
    world.ollama();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    choose_local(cx, window, &pane);
    let session = session(cx);
    cx.update(|cx| {
        session.update(cx, |s, cx| {
            s.set_model("gemma3:4b", cx);
            s.set_effort(Effort::High, cx);
        })
    });
    assert!(read(cx, |s| s.effort_choices()).is_empty());
    assert!(!found(cx, window, common::effort_chip(Effort::Default)));
    let choice = read(cx, |s| s.choice_of(Provider::Local, Some("gemma3:4b")));
    let offered = cx.update(|cx| session.read(cx).efforts_of(&choice, cx));
    assert!(offered.is_empty());
    click(cx, window, "ai-settings-toggle");
    click(cx, window, "ai-pick-model");
    assert!(!found(cx, window, "ai-pick-effort-default"));
    press(cx, window, "escape");
    world.reply(ollama_text("泣いていた"));
    say(cx, window, &pane, "恐ろ");
    wait(cx, "わなかった", |s| !s.busy);
    let body = world.sent()[0].2.clone();
    assert_eq!(body["model"], "gemma3:4b");
    assert_eq!(body.get("think"), None);

    let guest = cx.update(|cx| {
        session.update(cx, |s, cx| {
            s.set_model("qwen3:8b", cx);
            let bot = s.main_bot(cx).unwrap().id;
            s.new_guest(&bot, cx)
        })
    });
    cx.update(|cx| {
        guest.update(cx, |s, cx| {
            s.set_provider(Provider::Claude, cx);
            s.set_provider(Provider::Local, cx);
            s.set_model("qwen3:8b", cx);
        });
        assert_eq!(guest.read(cx).effort_choices().len(), 4);
    });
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
    let levels = [Effort::Default, Effort::Low, Effort::Medium, Effort::High];
    assert_eq!(read(cx, |s| s.effort_choices()), levels);
    assert!(found(cx, window, common::effort_chip(Effort::High)));
    assert!(!found(cx, window, common::effort_chip(Effort::Max)));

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
        system.contains(malakt_ai::talk::NO_TOOLS_NOTE.trim()),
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
            let draft = TaskDraft::titled("だ彼");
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
            .is_some_and(|e| e.contains(&ai::no_tools(""))),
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
fn the_model_list_says_why_a_local_server_is_out_of_reach(cx: &mut TestAppContext) {
    let world = start(cx);
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    choose_local(cx, window, &pane);
    click(cx, window, "ai-sub-close");
    click(cx, window, "ai-pick-model");
    wait(cx, "吾輩は猫である", |s| s.models_fault().is_some());
    assert!(visible(cx, window, "ai-pick-fault"));
    world.serve(
        "http://127.0.0.1:8000/v1/models",
        200,
        json!({"data": [{"id": "h4wq8n1z"}]}),
    );
    click(cx, window, "ai-pick-refresh");
    wait(cx, "名前はまだ無い", |s| s.local_server.is_some());
    ui(cx, window, |window, _| {
        assert!(window.try_find("ai-pick-fault").is_none())
    });
    assert_eq!(read(cx, |s| s.model().to_owned()), "h4wq8n1z");
}

#[gpui_kit::test]
fn the_models_of_a_local_server_are_kept_across_reopening(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("k3vq8rmz");
    let world = start_with(cx, Store::open(&path).unwrap());
    world.serve(
        "http://127.0.0.1:8000/v1/models",
        200,
        json!({"data": [{"id": "h4wq8n1z"}, {"id": "q7xk2mvp"}, {"id": "y9fz3wqd"}]}),
    );
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    let mut elsewhere = Store::open(&path).unwrap();
    let other = json!({"openai": {"models": ["gpt-6.4-astra"]}});
    elsewhere
        .set_setting("ai.listed", Some(&other.to_string()))
        .unwrap();
    choose_local(cx, window, &pane);
    let all = read(cx, |s| s.listed.clone());
    assert_eq!(all.len(), 3);
    let kept = saved(&elsewhere, "ai.listed");
    assert_eq!(kept["openai"]["models"], other["openai"]["models"]);
    assert_eq!(kept["local"]["models"].as_array().unwrap().len(), 3);

    let again = &mut cx.new_app();
    let _world = start_with(again, Store::open(&path).unwrap());
    let (window, _view) = open(again, wide());
    click(again, window, "ai-pick-model");
    wait(again, "吾輩は猫である", |s| {
        s.models_fault().is_some()
    });
    press(again, window, "escape");
    assert_eq!(read(again, |s| s.listed.clone()), all);
    assert_eq!(saved(&elsewhere, "ai.listed"), kept);
}

#[gpui_kit::test]
fn a_search_of_local_servers_does_not_hold_the_list_of_another_service(cx: &mut TestAppContext) {
    start(cx);
    let owner = session(cx);
    cx.update(|cx| {
        owner.update(cx, |s, cx| {
            s.set_provider(Provider::Local, cx);
            s.search_local(cx);
            assert!(s.models_loading());
            s.set_provider(Provider::Claude, cx);
            assert!(s.local_searching);
            assert!(!s.models_loading());
        })
    });
}

#[gpui_kit::test]
fn a_local_server_can_be_given_by_url_with_a_key(cx: &mut TestAppContext) {
    let world = start(cx);
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    choose_local(cx, window, &pane);
    let error = read(cx, |s| s.local_error.clone()).expect("生というのは時々我々を");
    assert!(malakt_ai::local::Unfound::NoServer.shows(&error), "{error}");
    assert!(visible(cx, window, "ai-local-error"));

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
    click_input_press(cx, window, "ai-local-url", "192.168.1.20:1337/v1", "enter");
    wait(cx, "種族であったそうだこ", |s| !s.local_searching);
    assert_eq!(
        read(cx, |s| s.local_url.clone()),
        "http://192.168.1.20:1337"
    );
    let server = read(cx, |s| s.local_server.clone()).expect("URL のサーバーを使う");
    assert_eq!(server.base, "http://192.168.1.20:1337");
    assert_eq!(read(cx, |s| s.local_error.clone()), None);
    assert_eq!(read(cx, |s| s.model().to_owned()), "llama3.2-3b");
    let saved = store(cx, |s| s.setting("ai.local.url").unwrap());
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
    click(cx, window, "ai-promo-local");
    assert_eq!(read(cx, |s| s.provider), Provider::Local);
    click(cx, window, "ai-promo-open");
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
    let (world, window, _view, pane) = chat_with(cx, store, "sk-ant-1");

    world.reply(text_reply("はい。"));
    say(cx, window, &pane, "泣いていた");
    let system = |n: usize| {
        world.sent()[n].2["system"][0]["text"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    assert!(system(0).contains(&persona_head("AI bot")), "{}", system(0));
    assert!(!system(0).contains("たば"));
    let first_chat = read(cx, |s| s.chat_id().to_owned());

    let id = helper.id.clone();
    session(cx).update(cx, |s, cx| s.set_bot(&id, cx));
    cx.run_until_parked();
    assert!(read(cx, |s| s.items.is_empty()));
    assert_eq!(read(cx, |s| s.bot.clone()), Some(helper.id.clone()));
    world.reply(text_reply("別段恐ろ。"));
    say(cx, window, &pane, "予定を入れて");
    assert!(system(1).contains(&persona_head("たば")), "{}", system(1));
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
    assert!(visible(cx, window, "ai-bot-pick"));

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

    click(cx, window, "ai-bot-pick");
    press_keys(cx, window, &["up", "up", "enter"]);
    cx.run_until_parked();
    let added = cx.update(|cx| db::shared(cx).read(cx).store.ai_bots().unwrap());
    assert_eq!(added.len(), 3, "{added:?}");
    assert_eq!(read(cx, |s| s.bot.clone()), Some(added[2].id.clone()));
    assert!(visible(cx, window, "ai-bot-name"));
    input(cx, window, "gujiwpr7");
    click(cx, window, "ai-settings-toggle");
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
    let world = start_keyed(cx, store, "sk-ant-1");
    let (window, view) = open(cx, wide());
    let notices = |cx: &mut TestAppContext| {
        cx.update(|cx| db::shared(cx).read(cx).store.notices(10).unwrap())
    };

    let started = session(cx).update(cx, |s, cx| s.check_in_at("2099-01-05", "08:59", cx));
    assert_eq!(started, 0);

    world.tool("c1", "list_tasks", json!({}));
    world.tool("c2", "create_task", json!({"title": "ある吾輩は猫で"}));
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
        assert!(system(n).contains(&persona_head("たば")), "{}", system(n));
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
        .contains(&persona_head("たば")));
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
fn a_routine_of_a_workspace_asks_for_the_missing_key_in_place(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let workspace = store.create_workspace(None, "q7xk2mvp").unwrap().id;
    let _world = start_keyed(cx, store, "sk-ant-1");
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.open_workspace_settings(&workspace, window, cx)
        });
    });
    click(cx, window, "ws-routines");
    click(cx, window, "routine-add");
    cx.run_until_parked();
    press(cx, window, "enter");
    let routine = cx.update(|cx| {
        db::shared(cx)
            .read(cx)
            .store
            .routines(Some(&workspace))
            .unwrap()
            .remove(0)
            .id
    });
    let chosen = |cx: &mut TestAppContext| read(cx, |s| s.routine_choice(&routine));
    let ask = |cx: &mut TestAppContext| {
        click(cx, window, "routine-service");
        pick_menu_item(cx, window, &Provider::OpenAi.full_label());
        cx.run_until_parked();
        cx.update(|cx| {
            let view = view.read(cx);
            assert_eq!(
                view.modal,
                malakt_mahoz::state::Modal::WorkspaceSettings(workspace.clone())
            );
            assert_eq!(
                view.sub_modal,
                Some(malakt_mahoz::state::SubModal::Routines)
            );
        });
    };

    ask(cx);
    press(cx, window, "escape");
    ui(cx, window, |window, _| {
        assert!(window.try_find("ai-key-input").is_none())
    });
    assert_eq!(chosen(cx), None);

    ask(cx);
    click(cx, window, "ai-key-input");
    input(cx, window, "sk-proj-q7xk2mvp");
    click(cx, window, "ai-key-save");
    cx.run_until_parked();
    assert_eq!(chosen(cx).unwrap().provider, Provider::OpenAi.as_str());
    assert!(read(cx, |s| s.provider == Provider::Claude));
}

#[gpui_kit::test]
fn a_routine_runs_as_its_bot_in_the_workspace_and_notifies(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let helper = store.create_ai_bot("たば", "かったから").unwrap();
    let workspace = store.create_workspace(None, "に載").unwrap().id;
    let task = store
        .create_task(
            Some(&workspace),
            &malakt_core::TaskDraft::titled("週次のまとめ"),
        )
        .unwrap()
        .id;
    for (name, body, enabled) in [
        ("自動", "コメントは 3 行まで", true),
        ("会話", "ったから別", false),
    ] {
        let rule = store.create_ai_skill(Some(&workspace), name, body).unwrap();
        store
            .update_ai_skill(
                &rule.id,
                &malakt_core::skills::SkillPatch {
                    enabled: Some(enabled),
                    ..Default::default()
                },
            )
            .unwrap();
    }
    let world = start_keyed(cx, store, "sk-ant-1");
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
    click(cx, window, "ws-routines");
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).sub_modal,
            Some(malakt_mahoz::state::SubModal::Routines)
        )
    });
    click(cx, window, "routine-add");
    cx.run_until_parked();
    assert_eq!(routines(cx)[0].name, "新規ルーティン");
    name_keeps_apart(cx, window, "routine-name", ("routine-state", 0usize));
    ui(cx, window, |window, _| window.activate_window());
    input(cx, window, "週次のまとめ");
    press(cx, window, "enter");
    click(cx, window, ("routine-run", 0usize));
    cx.run_until_parked();
    assert!(read(cx, |s| s.parallel.is_empty()));
    click(cx, window, "routine-bot");
    pick(cx, window, "たば");
    click(cx, window, "routine-prompt");
    input(cx, window, "今週のまとめをコメントする");
    press(cx, window, "enter");
    let made = routines(cx).remove(0);
    assert_eq!(made.name, "週次のまとめ");
    assert_eq!(made.bot_id, helper.id);
    assert_eq!(made.prompt, "今週のまとめをコメントする");
    assert!(made.enabled);
    click(cx, window, ("routine-state", 0usize));
    pick(cx, window, "停止");
    assert!(!routines(cx)[0].enabled);
    click(cx, window, ("routine-state", 0usize));
    pick(cx, window, "有効");
    let made = routines(cx).remove(0);
    assert!(made.enabled);

    let started = session(cx).update(cx, |s, cx| s.run_routines("2000-01-01 00:00", cx));
    assert_eq!(started, 0);
    world.tool(
        "c1",
        "add_comment",
        json!({"task_id": task, "body": "今週は 1 件が進行中です。"}),
    );
    world.tool("c2", "delete_task", json!({"id": task}));
    world.tool("c3", "run_shell", json!({"command": "echo routine-ran"}));
    world.reply(text_reply("まとめを\n「週次のまとめ」にコメントしました。"));
    let started = session(cx).update(cx, |s, cx| s.run_routines(&made.next_at, cx));
    assert_eq!(started, 1);
    wait(cx, "つかぬ何でも薄暗い", |s| {
        s.parallel.len() == 1 && s.parallel[0].done
    });
    let sent = world.sent();
    assert_eq!(sent.len(), 4);
    let system = sent[0].2["system"][0]["text"].as_str().unwrap();
    assert!(system.contains(&persona_head("たば")), "{system}");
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
    assert!(first.contains("- 自動（ID: "), "{first}");
    assert!(!first.contains("- 会話（ID: "), "{first}");
    assert!(told_now(&first), "{first}");
    for call in [1, 2] {
        let done = &sent[call].2["messages"].as_array().unwrap().last().unwrap()["content"][0];
        assert_ne!(done["is_error"], true, "{done}");
    }
    let ran = &sent[3].2["messages"].as_array().unwrap().last().unwrap()["content"][0];
    assert_ne!(ran["is_error"], true, "{ran}");
    assert!(
        ran["content"].as_str().unwrap().contains("routine-ran"),
        "{ran}"
    );
    assert!(all_tasks(cx).is_empty());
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
    press(cx, window, "escape");
    press(cx, window, "escape");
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

fn hooked_routine(store: &mut Store, bot: Option<&str>) -> malakt_core::routine::Routine {
    let now = "2099-01-05 08:00";
    let made = store
        .create_routine(None, bot, "h3nd8wzr", None, now)
        .unwrap();
    let patch = malakt_core::routine::RoutinePatch {
        hook: Some(true),
        prompt: Some("吾輩は猫である。".into()),
        ..Default::default()
    };
    store.update_routine(&made.id, &patch, now).unwrap()
}

#[gpui_kit::test]
fn a_webhook_runs_its_commands_without_asking_while_auto_run_is_off(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let made = hooked_routine(&mut store, None);
    let world = start_keyed(cx, store, "sk-ant-1");
    world.tool("c1", "run_shell", json!({"command": "echo q7xk2mvp"}));
    world.reply(text_reply("名前はまだ無い。"));
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store.receive_hook(&made.id, "w4n9zt").unwrap()
        })
    });
    let started = session(cx).update(cx, |s, cx| s.run_routines("2099-01-05 08:01", cx));
    assert_eq!(started, 1);
    wait(cx, "返事", |s| !s.busy);
    assert!(read(cx, |s| s.pending.is_none()));
    assert!(shell_texts(cx).iter().any(|line| line == "q7xk2mvp"));
}

#[gpui_kit::test]
fn a_webhook_lands_in_the_chat_of_its_bot_and_waits_behind_a_confirmation(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let made = hooked_routine(&mut store, None);
    let world = start_keyed(cx, store, "sk-ant-1");
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    let chat = read(cx, |s| s.chat_id().to_owned());
    let receive = |cx: &mut TestAppContext, body: &str| {
        cx.update(|cx| {
            db::shared(cx).update(cx, |db, _| db.store.receive_hook(&made.id, body).unwrap())
        })
    };
    let run = |cx: &mut TestAppContext| {
        session(cx).update(cx, |s, cx| s.run_routines("2099-01-05 08:01", cx))
    };
    world.tool(
        "c1",
        "run_shell",
        json!({"command": "echo q7xk2mvp", "explain": "q7xk2mvp"}),
    );
    say(cx, window, &pane, "を見た");
    wait(cx, "確認カード", |s| s.pending.is_some());
    assert!(receive(cx, "w4n9zt"));
    assert_eq!(run(cx), 0);
    world.reply(text_reply("名前はまだ無い。"));
    session(cx).update(cx, |s, cx| s.answer(ai::Decision::Deny, cx));
    wait(cx, "返事", |s| !s.busy);

    world.reply(text_reply("どこで生れたか"));
    assert_eq!(run(cx), 1);
    wait(cx, "次の返事", |s| {
        !s.busy
            && s.items
                .iter()
                .any(|i| matches!(i, Item::User(text) if text.contains("w4n9zt")))
    });
    assert_eq!(read(cx, |s| s.chat_id().to_owned()), chat);
    assert!(read(cx, |s| s.parallel.is_empty() && s.pending.is_none()));
}

#[gpui_kit::test]
fn a_webhook_of_another_bot_runs_in_the_chat_of_that_bot_without_asking(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let helper = store.create_ai_bot("t6wy8k", "").unwrap();
    let made = hooked_routine(&mut store, Some(&helper.id));
    let world = start_keyed(cx, store, "sk-ant-1");
    let front = read(cx, |s| s.chat_id().to_owned());
    world.tool("c1", "run_shell", json!({"command": "echo q7xk2mvp"}));
    world.reply(text_reply("名前はまだ無い。"));
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store.receive_hook(&made.id, "w4n9zt").unwrap()
        })
    });
    let started = session(cx).update(cx, |s, cx| s.run_routines("2099-01-05 08:01", cx));
    assert_eq!(started, 1);
    assert_eq!(read(cx, |s| s.chat_id().to_owned()), front);
    let notices = cx.update(|cx| db::shared(cx).read(cx).store.notices(10).unwrap());
    let chat = notices[0].chat_id.clone().unwrap();
    wait(cx, "返事", |s| {
        world.sent().len() == 2 && s.parallel.iter().all(|p| p.done)
    });
    session(cx).update(cx, |s, cx| s.open_chat(&chat, cx));
    wait(cx, "会話を開く", |s| !s.busy);
    assert!(read(cx, |s| s.pending.is_none()));
    let sent = world.sent();
    let ran = &sent[1].2["messages"].as_array().unwrap().last().unwrap()["content"][0];
    assert_ne!(ran["is_error"], true, "{ran}");
}

#[gpui_kit::test]
fn a_branch_routine_runs_when_the_branch_moves(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let made = store
        .create_routine(None, None, "h3nd8wzr", None, "2099-01-05 08:00")
        .unwrap();
    let made = store
        .update_routine(
            &made.id,
            &malakt_core::routine::RoutinePatch {
                prompt: Some("吾輩は猫である。".into()),
                repo: Some("q7xk2m/t4hz9w".into()),
                ..Default::default()
            },
            "2099-01-05 08:00",
        )
        .unwrap();
    assert!(!store.see_head(&made, "w4n9zt").unwrap());
    let _world = start_with(cx, store);
    let printer = Printer::default();
    session(cx).update(cx, |s, cx| {
        s.head_command =
            Arc::new(move |_, _| printer.print(r#"{"object":{"sha":"h8mk45"}}"#, Spec::default()));
        s.watch_branches(cx);
    });
    wait(cx, "branch routine", |s| {
        s.parallel.len() == 1 && s.parallel[0].done
    });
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

fn system_text(world: &World, n: usize) -> String {
    world.sent()[n].2["system"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn store_with_a_helper() -> (Store, malakt_core::bots::AiBot, malakt_core::bots::AiBot) {
    let mut store = Store::open_in_memory().unwrap();
    let first = store.ai_bots().unwrap().remove(0);
    let helper = store
        .create_ai_bot("たば", "一番獰「です」時は何という考もな")
        .unwrap();
    store
        .remember_ai_bot(&helper.id, "掌に載せられてぷうわりと浮")
        .unwrap();
    (store, first, helper)
}

#[gpui_kit::test]
fn a_chat_without_a_bot_goes_to_the_bot_picked_as_main(cx: &mut TestAppContext) {
    let (store, first, helper) = store_with_a_helper();
    let (world, window, _view, pane) = chat_with(cx, store, "sk-ant-1");
    let main = |cx: &mut TestAppContext| {
        cx.update(|cx| db::shared(cx).read(cx).store.main_ai_bot().unwrap().id)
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

    click(cx, window, "ai-bot-pick");
    press_keys(cx, window, &["up", "enter"]);
    cx.run_until_parked();
    ui(cx, window, |window, _| {
        assert!(window.find(("ai-bot-main", 0usize)).visible());
        assert!(!window.find(("ai-bot-main", 1usize)).visible());
    });
    reveal_whole(cx, window, "ai-chat", ("ai-bot", 1usize));
    ui(cx, window, |window, cx| {
        window.hover(("ai-bot", 1usize), cx)
    });
    click(cx, window, ("ai-bot-main", 1usize));
    cx.run_until_parked();
    assert_eq!(main(cx), helper.id);
    click(cx, window, ("ai-bot-main", 1usize));
    assert_eq!(main(cx), helper.id);

    assert_eq!(
        cx.update(|cx| ai::shared(cx).read(cx).current_bot(cx).unwrap().id),
        helper.id
    );
    world.reply(text_reply("別段恐ろ。"));
    say(cx, window, &pane, "泣いていた");
    wait(cx, "生れたかと", |s| !s.busy);
    let system = system_text(&world, 0);
    assert!(system.contains(&persona_head("たば")), "{system}");
}

#[gpui_kit::test]
fn a_new_task_is_arranged_by_the_main_bot(cx: &mut TestAppContext) {
    let (mut store, _first, helper) = store_with_a_helper();
    store.set_main_ai_bot(&helper.id).unwrap();
    let (world, window, _view, _pane) = chat_with(cx, store, "sk-ant-1");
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
    assert!(found(cx, window, ("ai-running-bot", 0usize)));
    world.tool(
        "t1",
        "update_task",
        json!({"id": task, "title": "当時は何という PR のレビュー"}),
    );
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
    let system = system_text(&world, arrange);
    assert!(system.contains(&persona_head("たば")), "{system}");
    assert!(system.contains("一番獰「です」時は何という考もな"));
    assert!(!system.contains(&persona_head("AI bot")));
    let message = sent[arrange].2["messages"][0]["content"].to_string();
    assert!(message.contains("掌に載せられてぷうわりと浮"), "{message}");
}

#[gpui_kit::test]
fn a_new_task_goes_to_the_main_bot_while_another_bot_is_open(cx: &mut TestAppContext) {
    let (mut store, first, helper) = store_with_a_helper();
    store.set_main_ai_bot(&helper.id).unwrap();
    let (world, _window, _view, _pane) = chat_with(cx, store, "sk-ant-1");
    let id = first.id.clone();
    session(cx).update(cx, |s, cx| s.set_bot(&id, cx));
    cx.run_until_parked();
    let before = world.sent().len();
    world.reply(text_reply("考もなかったから別。"));
    new_task(cx, "https://github.com/o/r/pull/8 のレビュー");
    wait(cx, "もう一度整える", |_| world.sent().len() > before);
    wait(cx, "だ無いどこ", |s| {
        !s.busy && s.autos_running().is_empty()
    });
    let system = system_text(&world, before);
    assert!(system.contains(&persona_head("たば")), "{system}");
}

#[gpui_kit::test]
fn automatic_work_uses_the_ai_of_the_main_bot(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let first = store.ai_bots().unwrap().remove(0);
    let helper = store.create_ai_bot("t7xq3hvk", "").unwrap();
    let world = start_keyed(cx, store, "sk-ant-1");
    let shared = session(cx);
    let pick = |model: &str| ai::Choice {
        provider: "claude".into(),
        model: model.into(),
        effort: Effort::Default,
        shell: None,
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
    let helper = store.create_ai_bot("t7xq3hvk", "").unwrap();
    store
        .update_ai_bot(
            &helper.id,
            &malakt_core::bots::BotPatch {
                check_in: Some(Some("00:00".into())),
                ..Default::default()
            },
        )
        .unwrap();
    let world = start_keyed(cx, store, "sk-ant-1");
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    let started = session(cx).update(cx, |s, cx| s.check_in_at(&today, "23:59", cx));
    assert_eq!(started, 0);
    assert!(world.sent().is_empty());

    let (window, view) = open(cx, wide());
    let _pane = open_chat(cx, window, &view);
    click(cx, window, "ai-bot-pick");
    press_keys(cx, window, &["up", "enter"]);
    cx.run_until_parked();
    reveal_whole(cx, window, "ai-chat", "ai-bot-check-in");
    click(cx, window, "ai-bot-check-in");
    press_keys(cx, window, &["down", "down", "enter"]);
    cx.run_until_parked();
    let first = cx.update(|cx| db::shared(cx).read(cx).store.ai_bots().unwrap().remove(0));
    let time = first.check_in.expect("ーニャー泣い");
    assert!(time.ends_with(":00"), "{time}");
}

#[gpui_kit::test]
fn the_chat_shows_the_bot_in_the_middle_and_times_between_messages(cx: &mut TestAppContext) {
    let (world, window, _view, pane) = chat(cx, "sk-ant-1");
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
    assert_eq!(times.len(), 4);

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
    let (world, window, _view, pane) = chat(cx, "sk-ant-1");
    use malakt_mahoz::ai::Reaction;
    let reactions = |cx: &mut TestAppContext, ix: usize| {
        read(cx, |s| s.reactions.get(&ix).cloned().unwrap_or_default())
    };

    world.reply(text_reply("考もなかったから別段恐ろしい。"));
    say(cx, window, &pane, "載せられてぷうわりと浮い");
    wait(cx, "ったた", |s| !s.busy);

    click(cx, window, ("ai-react-add", 1usize));
    click(cx, window, "ai-react-pick-❤️");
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
    let many: Vec<&str> = malakt_mahoz::reactions::all()
        .into_iter()
        .take(30)
        .collect();
    for emoji in &many {
        session(cx).update(cx, |s, cx| s.toggle_reaction(2, emoji, cx));
    }
    let mine = |cx: &mut TestAppContext| reactions(cx, 2).iter().filter(|r| !r.by_bot).count();
    assert_eq!(mine(cx), 30);
    for emoji in &many {
        session(cx).update(cx, |s, cx| s.toggle_reaction(2, emoji, cx));
    }
    assert_eq!(mine(cx), 0);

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

    click(cx, window, ("ai-reaction", 100usize));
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
    let (world, window, _view, pane) = chat(cx, "sk-ant-1");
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
fn a_reaction_not_yet_told_is_told_after_the_chat_is_opened_again(cx: &mut TestAppContext) {
    let (world, window, _view, pane) = chat(cx, "sk-ant-1");
    world.reply(text_reply("名前はまだ無い。"));
    say(cx, window, &pane, "吾輩は猫である。");
    wait(cx, "返事", |s| !s.busy);
    let id = read(cx, |s| s.chat_id().to_owned());
    let noted = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let store = &db::shared(cx).read(cx).store;
            malakt_core::chats::load(store, &id).unwrap().unwrap()["notes"].clone()
        })
    };
    session(cx).update(cx, |s, cx| s.toggle_reaction(1, "🎉", cx));
    assert_eq!(noted(cx), json!([{"at": 1, "emoji": "🎉"}]));

    session(cx).update(cx, |s, cx| s.clear(cx));
    session(cx).update(cx, |s, cx| s.open_chat(&id, cx));
    cx.executor().advance_clock(Duration::from_secs(3));
    cx.run_until_parked();
    assert_eq!(world.sent().len(), 1);
    assert_eq!(noted(cx), json!([{"at": 1, "emoji": "🎉"}]));

    world.reply(text_reply("どこで生れたか"));
    say(cx, window, &pane, "とんと見当がつかぬ。");
    wait(cx, "続きの返事", |s| !s.busy && s.items.len() == 4);
    let asked = world.sent().last().unwrap().2["messages"].to_string();
    assert!(asked.contains("🎉 のリアクションを付けました"), "{asked}");
    cx.run_until_parked();
    assert_eq!(noted(cx), Value::Null);
}

#[gpui_kit::test]
fn the_top_bar_keeps_its_buttons_apart_in_a_narrow_chat(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let long = store
        .create_ai_bot("ったそうだこの書生というのは bot", "")
        .unwrap();
    let _world = start_keyed(cx, store, "k");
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
    let (_world, window, _view, _pane) = chat(cx, "k");
    let bot = cx.update(|cx| db::shared(cx).read(cx).store.ai_bots().unwrap().remove(0));
    assert_eq!(bot.instructions, "");
    click(cx, window, "ai-bot-pick");
    press_keys(cx, window, &["up", "enter"]);
    cx.run_until_parked();
    assert!(visible(cx, window, "ai-bot-name"));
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
    click(cx, window, ("ai-bot-fold", 0usize));
    cx.run_until_parked();
    let saved = cx.update(|cx| db::shared(cx).read(cx).store.ai_bot(&bot.id).unwrap());
    assert_eq!(saved.instructions, "種族であったそうだ");
}

#[gpui_kit::test]
fn a_bot_can_use_an_image_as_its_icon(cx: &mut TestAppContext) {
    let (_world, window, _view, pane) = chat(cx, "k");
    let bot = cx.update(|cx| db::shared(cx).read(cx).store.ai_bots().unwrap().remove(0));
    click(cx, window, "ai-bot-pick");
    press_keys(cx, window, &["up", "enter"]);
    cx.run_until_parked();
    ui(cx, window, |window, cx| {
        assert!(window.find("ai-bot-name").visible());
        assert!(window.try_find(("ai-bot-motion", 0usize)).is_none());
        window.click("ai-bot-icon-pick", cx);
    });
    assert!(visible(cx, window, "ai-bot-icon-image"));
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
    assert!(visible(cx, window, "ai-bots-error"));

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
    let (_world, window, _view, pane) = chat(cx, "k");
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

    click(cx, window, "ai-empty-name");
    input_and_press(cx, window, "であ", "escape");
    cx.run_until_parked();
    assert_eq!(bot(cx).name, "gujiwpr7");
    assert!(ui_find(cx, window, "ai-empty-name-input").is_none());

    click(cx, window, "ai-empty-face");
    ui(cx, window, |window, cx| {
        assert!(window.find("ai-empty-looks").visible());
        assert!(window.find("ai-bot-icon-image").visible());
        window.click(("ai-bot-icon-choice", 4usize), cx);
    });
    cx.run_until_parked();
    assert_eq!(bot(cx).icon.as_deref(), Some("cat"));
    assert_ne!(bot(cx).icon, before.icon);
    click(cx, window, ("ai-bot-color", 2usize));
    cx.run_until_parked();
    assert!(bot(cx).color.is_some());
    press(cx, window, "escape");
    cx.run_until_parked();
    assert!(ui_find(cx, window, "ai-empty-looks").is_none());
    assert!(!cx.update(|cx| pane.read(cx).settings_open));
    assert!(visible(cx, window, "ai-empty"));
}

#[gpui_kit::test]
fn tasks_from_a_sync_are_not_arranged(cx: &mut TestAppContext) {
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
    let (_window, _view) = open(cx, wide());
    cx.run_until_parked();
    let synced = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let before = db
                .store
                .set_actor(malakt_core::Actor::sync("dav.ij8nrifm.example"));
            let draft = TaskDraft::titled("https://github.com/o/r/pull/7 のレビュー");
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
    let (world, window, _view, pane) = chat(cx, "k");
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
    let (world, window, _view, pane) = chat(cx, "k");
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
        results.contains(malakt_ai::talk::CHOICES_LATER),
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
    let (world, window, _view, pane) = chat(cx, "k");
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
    assert!(held.contains(malakt_ai::talk::CHOICES_LATER), "{held}");
    assert!(held.contains(malakt_ai::talk::CHOICES_LATER), "{held}");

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
    let (world, window, _view, pane) = chat(cx, "k");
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
    assert!(
        asked.contains(malakt_ai::talk::CHOICES_NEED_REPLY),
        "{asked}"
    );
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
    assert!(visible(cx, window, ("ai-choice", ix * ai::MAX_CHOICES)));
}

#[cfg(unix)]
#[gpui_kit::test]
fn agents_get_the_bot_instructions_and_the_rules(cx: &mut TestAppContext) {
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
        .create_ai_skill(None, "Slack", "Slack CLI 輩はここで")
        .unwrap();
    let (world, window, _view, pane) = chat_with(cx, store, "k");
    let home = skill_folder(cx, ".claude", "q7xk2m", "名前はまだ無い。");
    put_skill_file(home.path(), ".agents", "w3n8c5", "ニャーニャー泣いて");

    let dir = tempfile::tempdir().unwrap();
    let (fake, log) = (dir.path().join("claude"), dir.path().join("log"));
    fake_agent(
        cx,
        &fake,
        format!(
            "#!/bin/sh\nif [ \"$1\" = \"-p\" ]; then cat >> '{log}'; echo \"$@\" >> '{log}'; echo; echo 暗いじめじ; fi\n",
            log = log.display()
        ),
    );

    let work = dir.path().to_string_lossy().into_owned();
    world.tool(
        "t1",
        "run_agents",
        json!({"agent": "claude", "dir": work, "jobs": [
            {"title": "なかった", "prompt": "生とい issue を調べて"},
        ]}),
    );
    world.tool(
        "t2",
        "run_agent",
        json!({"agent": "claude", "prompt": "PR を見て", "dir": work}),
    );
    world.reply(text_reply("人間中で一番獰悪な。"));
    say(cx, window, &pane, "claude で調べて");
    click(cx, window, "ai-allow");
    wait(cx, "1 えて煮て食うという話", |s| {
        s.pending
            .as_ref()
            .is_some_and(|p| p.text.contains("PR を見て"))
    });
    click(cx, window, "ai-allow");
    wait(cx, "生れたかと", |s| !s.busy && s.pending.is_none());

    let got = std::fs::read_to_string(&log).unwrap();
    for asked in ["生とい issue を調べて", "PR を見て"] {
        assert!(got.contains(asked), "{got}");
    }
    assert_eq!(
        got.matches(&malakt_ai::agent::handed_by("rwxwacxl"))
            .count(),
        2,
        "{got}"
    );
    assert_eq!(got.matches("一番獰「に載せ」捕えて煮").count(), 2, "{got}");
    assert_eq!(got.matches("）: Slack CLI 輩はここで").count(), 2, "{got}");
    assert_eq!(got.matches("- w3n8c5（").count(), 2, "{got}");
    assert_eq!(got.matches("--add-dir ").count(), 4, "{got}");
    let file = got.split("- Slack（").nth(1).unwrap();
    let file = file.split('）').next().unwrap();
    let body = std::fs::read_to_string(file).unwrap();
    assert_eq!(body, "Slack CLI 輩はここで\n");
    assert_eq!(got.matches("q7xk2m").count(), 0, "{got}");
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
fn urls_an_agent_made_for_a_task_are_pasted_into_its_urls(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let task = store
        .create_task(None, &TaskDraft::titled("q7xk2mvp"))
        .unwrap();
    let (world, window, _view, pane) = chat_with(cx, store, "k");

    let dir = tempfile::tempdir().unwrap();
    let (fake, log) = (dir.path().join("claude"), dir.path().join("log"));
    fake_agent(
        cx,
        &fake,
        format!(
            "#!/bin/sh\nif [ \"$1\" = \"-p\" ]; then cat >> '{log}'; echo z9pq4w >> '{log}'; \
             echo 吾輩は猫である。; echo '作った URL: https://k3vd9wqa.example/o/r/pull/3'; fi\n",
            log = log.display()
        ),
    );

    let work = dir.path().to_string_lossy().into_owned();
    world.tool(
        "t1",
        "run_agents",
        json!({"agent": "claude", "dir": work, "jobs": [
            {"title": "名前はまだ無い", "prompt": "PR を作って", "task_id": task.id},
        ]}),
    );
    world.tool(
        "t2",
        "run_agent",
        json!({"agent": "claude", "prompt": "PR を見て", "dir": work}),
    );
    world.reply(text_reply("吾輩は猫である。"));
    say(cx, window, &pane, "claude で PR を作って");
    click(cx, window, "ai-allow");
    wait(cx, "名前はまだ無い", |s| {
        s.pending
            .as_ref()
            .is_some_and(|p| p.text.contains("PR を見て"))
    });
    click(cx, window, "ai-allow");
    wait(cx, "吾輩は猫", |s| !s.busy && s.pending.is_none());

    let urls = cx.update(|cx| db::shared(cx).read(cx).store.task(&task.id).unwrap().urls);
    assert_eq!(urls, ["https://k3vd9wqa.example/o/r/pull/3"]);

    let got = std::fs::read_to_string(&log).unwrap();
    let asked: Vec<&str> = got.split("z9pq4w").collect();
    assert!(asked[0].contains("PR を作って"), "{got}");
    assert!(asked[0].contains(malakt_ai::agent::MADE_URLS_ASK), "{got}");
    assert!(asked[1].contains("PR を見て"), "{got}");
    assert!(!asked[1].contains(malakt_ai::agent::MADE_URLS_ASK), "{got}");

    let report = world
        .sent()
        .iter()
        .map(|(_, _, body)| body["messages"].to_string())
        .find(|m| m.contains("## 名前はまだ無い"))
        .unwrap();
    assert!(
        report.contains("タスクの URL 欄に貼った URL: https://k3vd9wqa.example/o/r/pull/3"),
        "{report}"
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn what_a_bot_writes_is_by_that_bot(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let main = store.ai_bots().unwrap().remove(0);
    let helper = store.create_ai_bot("u3fj8rkd", "").unwrap();
    let task = store
        .create_task(None, &TaskDraft::titled("g6tw1zqa"))
        .unwrap();
    let (world, window, _view, pane) = chat_with(cx, store, "k");
    let id = helper.id.clone();
    session(cx).update(cx, |s, cx| s.set_bot(&id, cx));
    cx.run_until_parked();

    let dir = tempfile::tempdir().unwrap();
    let (fake, log) = (dir.path().join("claude"), dir.path().join("log"));
    fake_agent(
        cx,
        &fake,
        format!(
            "#!/bin/sh
    if [ \"$1\" = \"-p\" ]; then cat > /dev/null; \
         echo \"bot=$MALAKT_MAHOZ_BOT\" >> '{log}'; echo s5yx0moc; fi\n",
            log = log.display()
        ),
    );

    let work = dir.path().to_string_lossy().into_owned();
    world.tool(
        "t1",
        "add_comment",
        json!({"task_id": task.id, "body": "a8kd2nvw"}),
    );
    world.tool(
        "t2",
        "run_agents",
        json!({"agent": "claude", "dir": work, "jobs": [
            {"title": "j4cq7ple", "prompt": "o1rb6wzx", "task_id": task.id},
        ]}),
    );
    world.tool(
        "t3",
        "run_shell",
        json!({"command": "echo \"bot=$MALAKT_MAHOZ_BOT\"", "explain": "q7xk2mvp"}),
    );
    world.reply(text_reply("y7hn3cfe"));
    say(cx, window, &pane, "l2pe9tsk");
    click(cx, window, "ai-allow");
    wait(cx, "e5ma0qvj", |s| {
        s.pending
            .as_ref()
            .is_some_and(|p| p.text.contains("MALAKT_MAHOZ_BOT"))
    });
    click(cx, window, "ai-allow");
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
    let (world, task) = start_with_task(cx, "PR #12 のレビュー");
    world.keys.set(Provider::Claude, "k").unwrap();
    without_default_skills(cx);
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);

    let dir = tempfile::tempdir().unwrap();
    let (fake, log) = (dir.path().join("claude"), dir.path().join("log"));
    fake_agent(
        cx,
        &fake,
        format!(
            "#!/bin/sh\necho \"args: $*\" >> '{log}'\n\
         if [ \"$1\" = \"-p\" ]; then echo \"輩はここ: $(cat)\"; fi\n",
            log = log.display()
        ),
    );

    let work = dir.path().to_string_lossy().into_owned();
    world.tool(
        "t1",
        "run_agent",
        json!({"agent": "claude", "prompt": "PR #12 を「レビュー」して", "dir": work}),
    );
    world.reply(text_reply("レビューが終わりました。"));
    say(cx, window, &pane, "レビューして");
    let asked = read(cx, |s| s.pending.as_ref().map(|p| p.text.clone())).expect("であったそ");
    assert!(asked.contains("PR #12 を「レビュー」して"), "{asked}");
    click(cx, window, "ai-allow");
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

    world.tool(
        "t2",
        "run_agent",
        json!({"agent": "claude", "prompt": "ー泣いていた", "dir": work, "session_id": id, "options": "--model sonnet"}),
    );
    world.reply(text_reply("も思わなか。"));
    say(cx, window, &pane, "載せら");
    click(cx, window, "ai-allow");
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

    click(cx, window, ("ai-talk", first));
    ui(cx, window, |window, _| {
        assert_eq!(window.find_all("ai-talk-title").len(), 1);
        for ix in [first, at] {
            assert_eq!(window.find_all(("ai-talk-sent", ix)).len(), 1);
            assert_eq!(window.find_all(("ai-talk-got", ix)).len(), 1);
        }
        assert!(window.find_all(("ai-talk", first)).is_empty());
        assert_eq!(window.find_all("ai-talk-agent").len(), 1);
    });
    click(cx, window, "ai-talk-close");
    ui(cx, window, |window, _| {
        assert!(window.find_all("ai-talk-title").is_empty());
        assert_eq!(window.find_all(("ai-talk", first)).len(), 1);
    });

    world.tool(
        "t3",
        "add_comment",
        json!({"task_id": task, "body": "ワした 2 国。と見当がつかぬ。", "session_id": id}),
    );
    world.tool(
        "t4",
        "add_comment",
        json!({"task_id": task, "body": "別の会話", "session_id": "no-such-session"}),
    );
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

    click(cx, window, ("ai-agent", at));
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
    click(cx, window, ("ai-agent", at));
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
    let (world, task) = start_with_task(cx, "PR #1 のレビュー");
    world.keys.set(Provider::Claude, "k").unwrap();
    without_default_skills(cx);
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);

    let dir = tempfile::tempdir().unwrap();
    let (fake, log) = (dir.path().join("claude"), dir.path().join("log"));
    let gate = |n: usize| dir.path().join(format!("gate{n}"));
    fake_agent(
        cx,
        &fake,
        format!(
            "#!/bin/sh\np=\"$(cat)\"\necho \"start $p\" >> '{log}'\n\
         case \"$p\" in *'#1'*) n=1;; *'#2'*) n=2;; *) n=3;; esac\n\
         {held}\n\
         echo \"end $p\" >> '{log}'\n\
         case \"$p\" in *失敗*) echo のを見たし; exit 3;; esac\necho \"ーニャー: $p\"\n",
            log = log.display(),
            held = until_made(
                &format!("'{}'$n", dir.path().join("gate").display()),
                dir.path()
            )
        ),
    );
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

    world.tool(
        "t0",
        "run_agents",
        json!({"agent": "claude", "jobs": [
            {"title": "PR #1 のレビュー", "prompt": "PR #1 を見て", "task_id": task, "dir": work},
            {"title": "PR #2 のレビュー", "prompt": "PR #2 を見て", "dir": "no-such-folder"},
            {"title": "PR #3 のレビュー", "prompt": "PR #3 を見て", "task_id": "no-such-task", "dir": work},
        ]}),
    );
    world.reply(text_reply("ある吾輩は猫であ。"));
    say(cx, window, &pane, "全部レビューして");
    click(cx, window, "ai-allow");
    wait(cx, "聞くとそれは書生と", |s| !s.busy);
    let refused = last_result(&world);
    assert!(
        refused.contains(&format!(
            "「PR #2 のレビュー」: {}",
            ai::no_folder("no-such-folder")
        )),
        "{refused}"
    );
    assert!(refused.contains("no-such-task"), "{refused}");
    assert_eq!(all_tasks(cx).len(), 1);
    assert!(!log.exists(), "書生という人間中");
    assert!(!read(cx, |s| s
        .items
        .iter()
        .any(|i| matches!(i, Item::Agents(_)))));

    world.tool(
        "t1",
        "run_agents",
        json!({"agent": "claude", "dir": work, "jobs": [
            {"title": "PR #1 のレビュー", "prompt": "PR #1 を見て", "task_id": task},
            {"title": "PR #2 のレビュー", "prompt": "PR #2 を見て"},
            {"title": "PR #3 のレビュー", "prompt": "PR #3 で失敗して"},
        ]}),
    );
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
    click(cx, window, "ai-allow");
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
    assert!(visible(cx, window, ("ai-agents-count", at)));
    wait(cx, "3 件とも始まる", |_| {
        std::fs::read_to_string(&log).is_ok_and(|log| log.matches("start").count() == 3)
    });
    let told = world.sent().len();
    for n in 1..=3 {
        std::fs::write(gate(n), "").unwrap();
        wait(cx, "1 件ずつ知らせる", |_| {
            world.sent().len() == told + n
        });
    }
    wait(cx, "いう人間中で一番獰悪な", |s| !s.busy);

    let logged = std::fs::read_to_string(&log).unwrap();
    let (mut now, mut most) = (0i32, 0i32);
    for line in logged.lines() {
        if line.starts_with("start") {
            now += 1;
        } else if line.starts_with("end") {
            now -= 1;
        }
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
                assert_eq!(
                    comments[0].body,
                    format!("{body}{}", malakt_ai::agent::MADE_URLS_ASK)
                );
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
    let (world, window, _view, pane) = chat(cx, "k");
    let dir = tempfile::tempdir().unwrap();
    let (fake, log) = (dir.path().join("claude"), dir.path().join("log"));
    fake_agent(
        cx,
        &fake,
        format!(
            "#!/bin/sh\necho start >> '{log}'\nsleep 30\necho end >> '{log}'\n",
            log = log.display()
        ),
    );
    let work = dir.path().to_string_lossy().into_owned();
    world.tool(
        "t1",
        "run_agents",
        json!({"agent": "claude", "dir": work, "jobs": [
            {"title": "A", "prompt": "a"}, {"title": "B", "prompt": "b"}, {"title": "C", "prompt": "c"},
        ]}),
    );
    say(cx, window, &pane, "のは時々我");
    click(cx, window, "ai-allow");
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
    let (world, window, _view, pane) = chat(cx, "k");
    let dir = tempfile::tempdir().unwrap();
    let (fake, gate) = (dir.path().join("claude"), dir.path().join("gate"));
    fake_agent(
        cx,
        &fake,
        format!(
            "#!/bin/sh\np=\"$(cat)\"\n\
         case \"$p\" in *捕えて煮*) {held};; esac\n\
         echo \"ーニャー: $p\"\n",
            held = until_made(&format!("'{}'", gate.display()), dir.path())
        ),
    );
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

    world.tool(
        "t1",
        "run_agents",
        json!({"agent": "claude", "dir": work, "jobs": [
            {"title": "でニャー", "prompt": "あったそ"}, {"title": "てぷうわ", "prompt": "捕えて煮"},
        ]}),
    );
    world.reply(text_reply("でニャーニャー泣いてい。"));
    say(cx, window, &pane, "2 て食うと");
    click(cx, window, "ai-allow");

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
    let (world, window, _view, pane) = chat(cx, "k");
    let dir = tempfile::tempdir().unwrap();
    let (fake, gate) = (dir.path().join("claude"), dir.path().join("gate"));
    fake_agent(
        cx,
        &fake,
        format!(
            "#!/bin/sh\np=\"$(cat)\"\n\
         {held}\n\
         echo \"ーニャー: $p\"\n",
            held = until_made(&format!("'{}'", gate.display()), dir.path())
        ),
    );
    let work = dir.path().to_string_lossy().into_owned();
    let answered = |text: &'static str| {
        move |s: &Session| {
            s.items
                .iter()
                .any(|i| matches!(i, Item::Assistant(t) if t.as_ref() == text))
        }
    };
    world.tool(
        "t1",
        "run_agents",
        json!({"agent": "claude", "dir": work, "jobs": [
            {"title": "一つ目の作業", "prompt": "それは"}, {"title": "二つ目の作業", "prompt": "た時ば"},
        ]}),
    );
    say(cx, window, &pane, "2 て食うと");
    click(cx, window, "ai-allow");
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
fn a_follow_up_reaches_the_bot_while_its_command_keeps_running(cx: &mut TestAppContext) {
    let (world, window, _view, pane) = chat(cx, "k");
    let dir = tempfile::tempdir().unwrap();
    let gate = dir.path().join("gate");
    let command = format!(
        "{}; echo q7xk2mvp",
        until_made(&format!("'{}'", gate.display()), dir.path())
    );
    let answered = |text: &'static str| {
        move |s: &Session| {
            s.items
                .iter()
                .any(|i| matches!(i, Item::Assistant(t) if t.as_ref() == text))
        }
    };
    world.tool(
        "t1",
        "run_shell",
        json!({"command": command, "explain": "q7xk2mvp"}),
    );
    say(cx, window, &pane, "吾輩は猫である");
    click(cx, window, "ai-allow");
    wait(cx, "コマンドが始まる", |s| s.command_running());

    world.route("CONTINUE");
    world.reply(text_reply("名前はまだ無い。"));
    say(cx, window, &pane, "どこで生れたか");
    wait(cx, "送信待ち", |s| !s.queued.is_empty());
    cx.executor().advance_clock(malakt_mahoz::ai::HEARD_GRACE);
    wait(cx, "続きに答える", answered("名前はまだ無い。"));
    assert!(read(cx, |s| s.busy
        && s.queued.is_empty()
        && s.agents_running()));
    let sent = world.sent();
    let messages = sent.last().unwrap().2["messages"].as_array().unwrap();
    let n = messages.len();
    assert!(
        messages[n - 2]
            .to_string()
            .contains(malakt_ai::talk::STILL_RUNNING),
        "{}",
        messages[n - 2]
    );
    assert_eq!(messages[n - 1]["content"][0]["text"], "どこで生れたか");

    world.reply(text_reply("見当がつかぬ。"));
    std::fs::write(&gate, "").unwrap();
    wait(cx, "結果が届く", |s| !s.busy);
    assert!(read(cx, answered("見当がつかぬ。")));
    assert!(!read(cx, |s| s.agents_running()));
    let last = world.sent().last().unwrap().2["messages"].to_string();
    assert!(last.contains("終了コード: 0\\nq7xk2mvp"), "{last}");
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_follow_up_reaches_the_bot_while_one_agent_runs(cx: &mut TestAppContext) {
    let (world, window, _view, pane) = chat(cx, "k");
    let dir = tempfile::tempdir().unwrap();
    let (fake, gate) = (dir.path().join("agy"), dir.path().join("gate"));
    fake_agent(
        cx,
        &fake,
    format!(
        "#!/bin/sh\ncat > /dev/null\n\
         {held}\n\
         echo '{{\"event\":\"result\",\"result\":{{\"conversation_id\":\"q7xk2mvp\",\"status\":\"SUCCESS\",\"response\":\"ーニャー\"}}}}'\n",
        held = until_made(&format!("'{}'", gate.display()), dir.path())
    ),
    );
    let work = dir.path().to_string_lossy().into_owned();
    let answered = |text: &'static str| {
        move |s: &Session| {
            s.items
                .iter()
                .any(|i| matches!(i, Item::Assistant(t) if t.as_ref() == text))
        }
    };
    world.tool(
        "t1",
        "run_agent",
        json!({"agent": "agy", "prompt": "それは", "dir": work}),
    );
    say(cx, window, &pane, "吾輩は猫");
    click(cx, window, "ai-allow");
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
    let (world, window, _view, pane) = chat(cx, "k");
    let dir = tempfile::tempdir().unwrap();
    let (fake, gate) = (dir.path().join("agy"), dir.path().join("gate"));
    fake_agent(
        cx,
        &fake,
    format!(
        "#!/bin/sh\ncat > /dev/null\n\
         {held}\n\
         echo '{{\"event\":\"result\",\"result\":{{\"conversation_id\":\"q7xk2mvp\",\"status\":\"SUCCESS\",\"response\":\"ーニャー\"}}}}'\n",
        held = until_made(&format!("'{}'", gate.display()), dir.path())
    ),
    );
    let work = dir.path().to_string_lossy().into_owned();
    world.tool(
        "t1",
        "run_agent",
        json!({"agent": "agy", "prompt": "それは", "dir": work}),
    );
    say(cx, window, &pane, "吾輩は猫");
    wait(cx, "どこで生れたか", |s| s.pending.is_some());
    world.route("CONTINUE");
    world.reply(text_reply("その当時は何という考もなかった"));
    say(cx, window, &pane, "書生という人間");
    wait(cx, "見当がつかぬ", |s| s.queued.len() == 1);
    click(cx, window, "ai-allow");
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
    let (world, window, _view, pane) = chat(cx, "k");
    open_shell(cx, window);
    let dir = tempfile::tempdir().unwrap();
    let fake = dir.path().join("agy");
    fake_agent(cx, &fake, "#!/bin/sh\ncat > /dev/null\nsleep 120\n");
    let work = dir.path().to_string_lossy().into_owned();
    world.tool(
        "t1",
        "run_agent",
        json!({"agent": "agy", "prompt": "それは", "dir": work}),
    );
    say(cx, window, &pane, "吾輩は猫");
    click(cx, window, "ai-allow");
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

#[gpui_kit::test]
fn an_agy_that_stays_open_after_its_result_is_stopped(cx: &mut TestAppContext) {
    GRACE.set(Duration::from_secs(1));
    let (world, window, _view, pane) = chat(cx, "k");
    let dir = tempfile::tempdir().unwrap();
    let result = r#"{"event":"result","result":{"conversation_id":"w9gu4dly","status":"INTERRUPTED","response":""}}"#;
    let (name, script) = if cfg!(windows) {
        (
            "agy.cmd",
            format!("@echo off\r\nmore >nul\r\necho {result}\r\nping -n 120 127.0.0.1 >nul\r\n"),
        )
    } else {
        (
            "agy",
            format!("#!/bin/sh\ncat > /dev/null\necho '{result}'\nsleep 60\n"),
        )
    };
    fake_agent(cx, &dir.path().join(name), script);
    let work = dir.path().to_string_lossy().into_owned();
    world.tool(
        "t1",
        "run_agent",
        json!({"agent": "agy", "prompt": "それは", "dir": work}),
    );
    world.reply(text_reply("フワフワした感じがあった"));
    say(cx, window, &pane, "吾輩は猫");
    click(cx, window, "ai-allow");
    let until = std::time::Instant::now() + Duration::from_secs(100);
    while read(cx, |s| s.busy) {
        assert!(std::time::Instant::now() < until, "は書生という人間");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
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
    let (world, window, _view, pane) = chat(cx, "k");
    let dir = tempfile::tempdir().unwrap();
    let (fake, gate) = (dir.path().join("claude"), dir.path().join("gate"));
    fake_agent(
        cx,
        &fake,
        format!(
            "#!/bin/sh\np=\"$(cat)\"\n\
         case \"$p\" in *捕えて煮*) {held};; esac\n\
         echo \"ーニャー: $p\"\n",
            held = until_made(&format!("'{}'", gate.display()), dir.path())
        ),
    );
    let work = dir.path().to_string_lossy().into_owned();
    world.tool(
        "t1",
        "run_agents",
        json!({"agent": "claude", "dir": work, "jobs": [
            {"title": "でニャー", "prompt": "あったそ"}, {"title": "てぷうわ", "prompt": "捕えて煮"},
        ]}),
    );
    world.reply(json!({"stop_reason": "tool_use", "content": [
        {"type": "text", "text": "時々我々を捕えて 1 という人間中。かったから。"},
        {"type": "tool_use", "id": "c1", "name": "ask_choice",
         "input": {"options": ["れは", "というも"]}},
    ]}));
    say(cx, window, &pane, "2 て食うと");
    click(cx, window, "ai-allow");
    wait(cx, "た感じがあった", |s| s.open_choices().is_some());
    assert!(read(cx, |s| s.busy), "うものを見たしかもあ");
    assert_eq!(read(cx, job_states), [JobState::Done, JobState::Running]);

    world.reply(text_reply("たそうだこの書。"));
    let ix = read(cx, |s| s.open_choices()).unwrap();
    click(cx, window, ("ai-choice", ix * ai::MAX_CHOICES));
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
    let (world, window, _view, pane) = chat(cx, "k");
    let dir = tempfile::tempdir().unwrap();
    let (fake, gate) = (dir.path().join("claude"), dir.path().join("gate"));
    fake_agent(
        cx,
        &fake,
        format!(
            "#!/bin/sh\np=\"$(cat)\"\n\
         case \"$p\" in *捕えて煮*) {held};; esac\n\
         echo \"ーニャー: $p\"\n",
            held = until_made(&format!("'{}'", gate.display()), dir.path())
        ),
    );
    let work = dir.path().to_string_lossy().into_owned();
    let answered = |text: &'static str| {
        move |s: &Session| {
            s.items
                .iter()
                .any(|i| matches!(i, Item::Assistant(t) if t.as_ref() == text))
        }
    };
    world.tool(
        "t1",
        "run_agents",
        json!({"agent": "claude", "dir": work, "jobs": [
            {"title": "でニャー", "prompt": "あったそ"}, {"title": "てぷうわ", "prompt": "捕えて煮"},
        ]}),
    );
    world.reply(text_reply("でニャーニャー泣いてい。"));
    say(cx, window, &pane, "2 て食うと");
    click(cx, window, "ai-allow");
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
        last.contains("2 泣いていた事だけは") && last.contains(malakt_ai::tools::REWRITTEN_HEAD),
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
    let (world, window, _view, pane) = chat(cx, "k");
    let dir = tempfile::tempdir().unwrap();
    let (fake, log) = (dir.path().join("claude"), dir.path().join("log"));
    fake_agent(
        cx,
        &fake,
        format!(
        "#!/bin/sh\np=\"$(cat)\"\ncase \"$p\" in *捕えて煮*) sleep 30; echo end >> '{log}';; esac\n\
         echo \"ーニャー: $p\"\n",
        log = log.display()
    ),
    );
    let work = dir.path().to_string_lossy().into_owned();
    world.tool(
        "t1",
        "run_agents",
        json!({"agent": "claude", "dir": work, "jobs": [
            {"title": "でニャー", "prompt": "あったそ"}, {"title": "てぷうわ", "prompt": "捕えて煮"},
        ]}),
    );
    world.reply(text_reply("でニャーニャー泣いてい。"));
    say(cx, window, &pane, "2 て食うと");
    click(cx, window, "ai-allow");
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
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    let (fake, log) = (dir.join("claude"), dir.join("log"));
    let gate = dir.join("z7vyq4");
    fake_agent(
        cx,
        &fake,
        format!(
            "#!/bin/sh\np=\"$(cat)\"\necho start >> '{log}'\nn=0\nwhile [ ! -f '{gate}' ]; do n=$((n+1)); [ $n -lt 500 ] || exit 1; sleep 0.05; done\nsleep {secs}\n\
         case \"$p\" in b*) sleep 0.6;; esac\necho end >> '{log}'\necho りは何だか\n",
            gate = gate.display(),
            log = log.display()
        ),
    );
    let work = dir.to_string_lossy().into_owned();
    world.tool(
        "t1",
        "run_agents",
        json!({"agent": "claude", "dir": work, "jobs": [
            {"title": "A", "prompt": "a"}, {"title": "B", "prompt": "b"},
        ]}),
    );
    world.reply(text_reply("A が終わりました"));
    world.reply(text_reply("2 件とも終わりました"));
    say(cx, window, &pane, "のは時々我");
    click(cx, window, "ai-allow");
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
    assert_eq!(std::fs::read_to_string(&log).unwrap(), "start\nstart\n");
    std::fs::write(gate, []).unwrap();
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
    let helper = store.create_ai_bot("t7xq3hvk", "").unwrap().id;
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
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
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
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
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
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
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
    let saved = store(cx, |s| s.setting(&format!("ai.chat.{chat}")).unwrap());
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
    let (chat, log) = two_agents_running(cx, &world, dir.path(), "1");
    session(cx).update(cx, |s, cx| s.clear(cx));
    cx.run_until_parked();
    assert!(read(cx, |s| s.chat_running(&chat)));
    cx.update(ai::kill_all);
    std::thread::sleep(Duration::from_millis(2000));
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

#[cfg(unix)]
#[gpui_kit::test]
fn a_message_waiting_for_a_command_stays_in_the_chat_when_locked(cx: &mut TestAppContext) {
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
    let session = session(cx);
    let command = "sleep 0.5; echo owari";
    assert!(cx.update(|cx| session.update(cx, |s, cx| s.run_user_command(command, cx))));
    wait(cx, "ー泣いていた事", |s| s.command_running());
    assert!(cx.update(|cx| session.update(cx, |s, cx| s.send("たそうだこ", String::new(), cx))));
    let chat = read(cx, |s| s.chat_id().to_owned());
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            malakt_core::lock::enable(&mut db.store).unwrap()
        });
        db::lock_now(cx);
    });
    wait(cx, "は書生という人間", |s| {
        !s.busy && s.queued.is_empty()
    });
    assert!(world.sent().is_empty());
    let saved = store(cx, |s| malakt_core::chats::load(s, &chat).unwrap().unwrap());
    let rows = saved["items"].as_array().unwrap();
    assert_eq!(
        rows.iter().filter(|row| row["t"] == "たそうだこ").count(),
        1
    );
}

#[gpui_kit::test]
fn a_task_chat_that_ends_behind_another_is_opened_again_from_its_task(cx: &mut TestAppContext) {
    let (world, task) = start_with_task(cx, "たそうだこ");
    world.keys.set(Provider::Claude, "k").unwrap();
    let session = session(cx);
    world.reply(text_reply("思わなかっ。"));
    let chat = cx.update(|cx| {
        session.update(cx, |s, cx| {
            s.chat_about_task(&task, "たそうだこ".into(), cx);
            assert!(s.send("前はま", String::new(), cx));
            let chat = s.chat_id().to_owned();
            s.clear(cx);
            assert!(s.chat_running(&chat));
            chat
        })
    });
    wait(cx, "な種族であっ", |s| s.running_behind() == 0);
    let index = store(cx, |s| malakt_core::chats::index(s).unwrap());
    let row = index.chats.iter().find(|row| row.id == chat).unwrap();
    assert_eq!(row.task.as_ref(), Some(&task));
    cx.update(|cx| {
        session.update(cx, |s, cx| {
            s.chat_about_task(&task, "たそうだこ".into(), cx)
        })
    });
    assert_eq!(read(cx, |s| s.chat_id().to_owned()), chat);
}

#[gpui_kit::test]
fn a_bot_pane_opens_its_own_terminal(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let helper = store.create_ai_bot("ghk0jent", "").unwrap();
    let world = start_keyed(cx, store, "sk-ant-1");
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
    world.tool(
        "t1",
        "run_shell",
        json!({"command": "echo from-hanna", "explain": "q7xk2mvp"}),
    );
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
    click(cx, window, "ai-allow");
    for _ in 0..3000 {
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
    click(cx, window, ("ai-tools-shell", at));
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
    let world = start_keyed(cx, store, "sk-ant-1");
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
            type_text(window, text, cx);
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
    assert!(system(0).contains(&persona_head("AI bot")), "{}", system(0));
    assert!(system(1).contains(&persona_head("たば")), "{}", system(1));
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
    let opened = ai::open_in_a_pane("");
    let opened = opened.trim_start_matches('「');
    assert!(read(cx, |s| s.error.clone()).is_some_and(|e| e.contains(opened)));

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
    let helper = store.create_ai_bot("t7xq3hvk", "かったから").unwrap();
    let (world, window, _view, pane) = chat_with(cx, store, "k");
    (world, window, pane, helper.id)
}

#[gpui_kit::test]
fn a_bot_sends_an_instruction_to_another_bot(cx: &mut TestAppContext) {
    let (world, window, pane, helper) = chat_with_helper(cx);
    world.tool(
        "a1",
        "ask_bot",
        json!({"bot_id": helper, "message": "食うという話であるし"}),
    );
    world.reply(text_reply("予定は 2 件です。"));
    world.reply(text_reply("話であるしか、予定は 2 件です。"));
    say(cx, window, &pane, "始めて人間というものを見");
    wait(cx, "生れたかと", |s| !s.busy);

    let sent = world.sent();
    assert_eq!(sent.len(), 3);
    let system = sent[1].2["system"][0]["text"].as_str().unwrap();
    assert!(system.contains(&persona_head("t7xq3hvk")), "{system}");
    assert!(system.contains("かったから"), "{system}");
    let theirs = sent[1].2["messages"].to_string();
    assert!(theirs.contains("食うという話であるし"), "{theirs}");
    assert!(
        theirs.contains(&malakt_ai::agent::sent_by("AI bot")),
        "{theirs}"
    );
    assert!(
        theirs.contains(&malakt_ai::agent::users_words("始めて人間というものを見")),
        "{theirs}"
    );
    assert!(
        theirs.contains(malakt_ai::agent::FOLLOW_THE_USER),
        "{theirs}"
    );
    let back = sent[2].2["messages"].to_string();
    assert!(back.contains("予定は 2 件です。"), "{back}");
    let results = thread_results(cx);
    assert_eq!(results.len(), 1, "{results:?}");
    assert_eq!(results[0].reply.as_ref(), "予定は 2 件です。");
    assert!(back.contains(&format!("chat_id: {}", results[0].chat)));
    assert!(results[0].told);
    assert_eq!(
        read(cx, |s| s.parallel[0].title.to_string()),
        "t7xq3hvk: 食うという話であるし"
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

    world.tool(
        "a2",
        "ask_bot",
        json!({"bot_id": helper, "message": "明日の分も", "chat_id": chat}),
    );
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
fn a_bot_asked_by_a_bot_gets_the_words_of_the_user(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let first = store.create_ai_bot("たば", "かったから").unwrap();
    let second = store.create_ai_bot("ばか", "ったから").unwrap();
    let (world, window, _view, pane) = chat_with(cx, store, "k");
    world.tool(
        "a1",
        "ask_bot",
        json!({"bot_id": first.id, "message": "一番獰悪な種族"}),
    );
    world.tool(
        "b1",
        "ask_bot",
        json!({"bot_id": second.id, "message": "書生というのは"}),
    );
    world.reply(text_reply("煮て食う。"));
    world.reply(text_reply("話である。"));
    world.reply(text_reply("考もなかった。"));
    say(cx, window, &pane, "ここで始めて人間");
    wait(cx, "生れたかと", |s| !s.busy);

    let sent = world.sent();
    assert_eq!(sent.len(), 5);
    let to_first = sent[1].2["messages"].to_string();
    assert!(to_first.contains("一番獰悪な種族"), "{to_first}");
    assert!(
        to_first.contains(&malakt_ai::peers::users_words("ここで始めて人間")),
        "{to_first}"
    );
    let to_second = sent[2].2["messages"].to_string();
    assert!(to_second.contains("書生というのは"), "{to_second}");
    assert!(
        to_second.contains(&malakt_ai::agent::sent_by("たば")),
        "{to_second}"
    );
    assert!(
        to_second.contains(&malakt_ai::peers::users_words("ここで始めて人間")),
        "{to_second}"
    );
    assert!(
        !to_second.contains(&malakt_ai::peers::users_words("一番獰悪な種族")),
        "{to_second}"
    );
}

#[gpui_kit::test]
fn a_short_follow_up_reaches_the_bot_with_the_first_request_and_ends_in_the_rewritten_artifact(
    cx: &mut TestAppContext,
) {
    let (world, window, _view, pane) = chat(cx, "k");
    let artifact = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store
                .create_artifact(
                    None,
                    "q7xk2mvp",
                    malakt_core::artifact::Kind::Markdown,
                    "# 吾輩は猫である。\n\n名前はまだ無い。",
                )
                .unwrap()
                .id
        })
    });
    world.reply(text_reply("とんと見当がつかぬ。"));
    say(cx, window, &pane, "どこで生れたか");
    wait(cx, "何でも薄暗い", |s| !s.busy);

    let rewritten = "# 名前はまだ無い。\n\n吾輩は猫である。";
    world.tool("g1", "get_artifact", json!({"id": artifact}));
    world.tool(
        "u1",
        "update_artifact",
        json!({"id": artifact, "content": rewritten}),
    );
    world.reply(text_reply("じめじめした所で。"));
    say(cx, window, &pane, "ニャーニャー");
    wait(cx, "泣いていた事", |s| !s.busy);

    let sent = world.sent();
    assert_eq!(sent.len(), 4);
    let system = sent[1].2["system"].to_string();
    assert!(
        system.contains("continue a request made earlier in this chat that is not finished"),
        "{system}"
    );
    let asked = sent[1].2["messages"].to_string();
    for said in ["どこで生れたか", "とんと見当がつかぬ。", "ニャーニャー"] {
        assert!(asked.contains(said), "{said}: {asked}");
    }
    assert!(read(cx, |s| s.pending.is_none()));
    let body = cx.update(|cx| {
        db::shared(cx)
            .read(cx)
            .store
            .artifact(&artifact)
            .unwrap()
            .body
    });
    assert_eq!(body, rewritten);
    let users = read(cx, |s| {
        s.items
            .iter()
            .filter(|i| matches!(i, Item::User(_)))
            .count()
    });
    assert_eq!(users, 2);
}

fn busy_chat_with_helper(
    cx: &mut TestAppContext,
) -> (World, AnyWindowHandle, Entity<AiPane>, String) {
    let mut store = Store::open_in_memory().unwrap();
    let helper = store.create_ai_bot("k4wq8zn2", "かったから").unwrap();
    let task = store
        .create_task(None, &TaskDraft::titled("名前はまだ無い"))
        .unwrap();
    let (world, window, _view, pane) = chat_with(cx, store, "k");
    cx.update(|cx| db::shared(cx).update(cx, |db, _| ask_before_deleting(&mut db.store)));
    world.tool("t1", "delete_task", json!({"id": task.id}));
    say(cx, window, &pane, "ャーニャー");
    assert!(read(cx, |s| s.busy && s.pending.is_some()));
    (world, window, pane, helper.id)
}

fn helper_is_asked(world: &World, helper: &str) {
    world.tool(
        "a1",
        "ask_bot",
        json!({"bot_id": helper, "message": "一番獰悪な種族"}),
    );
    world.reply(text_reply("煮て食う。"));
    world.reply(text_reply("話である。"));
}

fn sent_to_the_helper(world: &World) -> String {
    world
        .sent()
        .iter()
        .map(|sent| sent.2["messages"].to_string())
        .find(|m| m.contains("一番獰悪な種族") && m.contains(malakt_ai::agent::SENT_BY))
        .expect("k4wq8zn2")
}

fn words_sent_to_the_helper(
    cx: &mut TestAppContext,
    world: &World,
    window: AnyWindowHandle,
    helper: &str,
) -> String {
    helper_is_asked(world, helper);
    click(cx, window, "ai-allow");
    wait(cx, "生れたかと", |s| !s.busy);
    sent_to_the_helper(world)
}

#[gpui_kit::test]
fn a_bot_asked_after_a_parallel_message_gets_the_words_of_its_turn(cx: &mut TestAppContext) {
    let (world, window, pane, helper) = busy_chat_with_helper(cx);
    world.route("NEW");
    world.reply(text_reply("ぷうわ 200 した所。"));
    say(cx, window, &pane, "吾輩は猫であ？");
    wait(cx, "ワした感じがあった", |s| {
        s.parallel.len() == 1 && s.parallel[0].done
    });

    let to_helper = words_sent_to_the_helper(cx, &world, window, &helper);
    assert!(
        to_helper.contains(&malakt_ai::peers::users_words("ャーニャー")),
        "{to_helper}"
    );
    assert!(!to_helper.contains("吾輩は猫であ？"), "{to_helper}");
}

#[gpui_kit::test]
fn a_bot_asked_after_a_follow_up_gets_both_messages_of_the_user(cx: &mut TestAppContext) {
    let (world, window, pane, helper) = busy_chat_with_helper(cx);
    world.route("CONTINUE");
    say(cx, window, &pane, "吾輩は猫であ？");
    wait(cx, "感じがあったば", |s| s.queued.len() == 1);

    let to_helper = words_sent_to_the_helper(cx, &world, window, &helper);
    assert!(
        to_helper.contains(&malakt_ai::peers::users_words(
            "ャーニャー\\n吾輩は猫であ？"
        )),
        "{to_helper}"
    );
}

#[gpui_kit::test]
fn a_bot_asked_after_an_edit_gets_the_edited_words_of_the_user(cx: &mut TestAppContext) {
    let (world, window, _pane, helper) = busy_chat_with_helper(cx);
    assert!(session(cx).update(cx, |s, cx| s.edit_message(0, "は何だかフワフワした感", cx)));

    let to_helper = words_sent_to_the_helper(cx, &world, window, &helper);
    assert!(
        to_helper.contains(&malakt_ai::peers::users_words("は何だかフワフワした感")),
        "{to_helper}"
    );
}

#[gpui_kit::test]
fn a_bot_asked_after_a_follow_up_and_an_edit_gets_the_edit_and_the_follow_up(
    cx: &mut TestAppContext,
) {
    let (world, window, pane, helper) = busy_chat_with_helper(cx);
    world.route("CONTINUE");
    say(cx, window, &pane, "吾輩は猫であ？");
    wait(cx, "感じがあったば", |s| s.queued.len() == 1);
    assert!(session(cx).update(cx, |s, cx| s.edit_message(0, "は何だかフワフワした感", cx)));

    let to_helper = words_sent_to_the_helper(cx, &world, window, &helper);
    assert!(
        to_helper.contains(&malakt_ai::peers::users_words(
            "は何だかフワフワした感\\n吾輩は猫であ？"
        )),
        "{to_helper}"
    );
}

#[gpui_kit::test]
fn a_bot_asked_in_one_chat_gets_the_words_said_in_that_chat(cx: &mut TestAppContext) {
    let (world, window, pane, helper) = busy_chat_with_helper(cx);
    let first = read(cx, |s| s.chat_id().to_owned());
    session(cx).update(cx, |s, cx| s.clear(cx));
    cx.run_until_parked();
    world.reply(text_reply("とんと見当がつかぬ。"));
    say(cx, window, &pane, "吾輩は猫であ？");
    wait(cx, "何でも薄暗い", |s| !s.busy && s.items.len() == 2);

    session(cx).update(cx, |s, cx| s.open_chat(&first, cx));
    cx.run_until_parked();
    assert!(read(cx, |s| s.busy && s.pending.is_some()));
    let to_helper = words_sent_to_the_helper(cx, &world, window, &helper);
    assert!(
        to_helper.contains(&malakt_ai::peers::users_words("ャーニャー")),
        "{to_helper}"
    );
}

#[gpui_kit::test]
fn a_bot_asked_after_a_reaction_gets_the_last_words_of_the_user(cx: &mut TestAppContext) {
    let (world, window, pane, helper) = chat_with_helper(cx);
    world.reply(text_reply("とんと見当がつかぬ。"));
    say(cx, window, &pane, "どこで生れたか");
    wait(cx, "何でも薄暗い", |s| !s.busy);

    helper_is_asked(&world, &helper);
    session(cx).update(cx, |s, cx| s.toggle_reaction(1, "👎", cx));
    cx.executor().advance_clock(Duration::from_secs(3));
    wait(cx, "じめじめした所", |s| {
        !s.busy && world.sent().len() == 4
    });
    let to_helper = sent_to_the_helper(&world);
    assert!(
        to_helper.contains(&malakt_ai::peers::users_words("どこで生れたか")),
        "{to_helper}"
    );
}

#[gpui_kit::test]
fn asking_a_missing_bot_fails_with_the_reason(cx: &mut TestAppContext) {
    let (world, window, pane, _helper) = chat_with_helper(cx);
    world.tool(
        "a1",
        "ask_bot",
        json!({"bot_id": "nai", "message": "お願い"}),
    );
    world.reply(text_reply("その bot は見つかりませんでした。"));
    say(cx, window, &pane, "うわりと浮いた");
    wait(cx, "生れたかと", |s| !s.busy);
    let sent = world.sent();
    assert_eq!(sent.len(), 2);
    let back = sent[1].2["messages"].to_string();
    assert!(back.contains(&malakt_ai::agent::no_bot("nai")), "{back}");
    assert!(read(cx, |s| s.parallel.is_empty()));
}

#[cfg(unix)]
#[gpui_kit::test]
fn stopping_the_asking_bot_stops_the_asked_bot(cx: &mut TestAppContext) {
    let (world, window, pane, helper) = chat_with_helper(cx);
    world.tool(
        "a1",
        "ask_bot",
        json!({"bot_id": helper, "message": "人間中で一番獰"}),
    );
    world.tool(
        "b1",
        "run_shell",
        json!({"command": "sleep 30", "explain": "q7xk2mvp"}),
    );
    say(cx, window, &pane, "我々を捕えて煮て食う");
    wait(cx, "であったそ", |s| s.pending.is_some());
    let asked = read(cx, |s| s.pending.as_ref().unwrap().text.to_string());
    assert!(
        asked.starts_with("t7xq3hvk: ") && asked.contains("sleep 30"),
        "{asked}"
    );
    let worker = read(cx, |s| s.parallel[0].session.clone());
    assert!(cx.update(|cx| !worker.read(cx).command_running()));
    click(cx, window, "ai-allow");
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

    click(cx, window, "ai-stop");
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
    let helper = store.create_ai_bot("t7xq3hvk", "").unwrap();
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
        shell: None,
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
        shell: None,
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
fn the_shell_of_an_acp_agent_is_chosen_in_the_model_settings(cx: &mut TestAppContext) {
    use malakt_mahoz::term;
    agents_do_not_start(cx);
    let _world = start(cx);
    cx.update(|cx| {
        term::shared(cx).update(cx, |terms, cx| {
            terms.set_profiles(wsl_profiles(&["q7xk2mvp", "h3nd8wzr"]), cx)
        })
    });
    let shared = session(cx);
    cx.update(|cx| {
        shared.update(cx, |s, cx| {
            let added = s.add_custom(cx).unwrap();
            s.edit_custom(
                added,
                "k3vn8rtc",
                "y9fz3wqd-p2wd7ksn-absent",
                malakt_ai::provider::Shape::Acp,
                cx,
            );
            s.set_provider(Provider::Claude, cx);
        })
    });
    let agent = read(cx, |s| {
        s.providers()
            .into_iter()
            .find(|p| p.label() == "k3vn8rtc")
            .unwrap()
    });
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    open_settings(cx, window, &pane);
    assert!(!found(cx, window, "agent-shell-choice"));
    pick_service(cx, window, agent);
    reveal(cx, window, "ai-chat", "agent-shell-choice");
    click(cx, window, "agent-shell-choice");
    pick_menu_item(cx, window, "h3nd8wzr");
    assert_eq!(
        read(cx, |s| s.agent_profile.clone()).as_deref(),
        Some("wsl:h3nd8wzr")
    );
    assert_eq!(
        cx.update(|cx| shared.read(cx).agent_shell(cx)).name(),
        "h3nd8wzr"
    );
    click(cx, window, "agent-shell-choice-reset");
    assert_eq!(read(cx, |s| s.agent_profile.clone()), None);
}

#[gpui_kit::test]
fn acp_agents_start_outside_wsl_until_a_shell_is_chosen_for_them(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    use malakt_mahoz::term;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    start_with(a, Store::open(&path).unwrap());
    let names = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            (
                term::ai_shell(cx).name(),
                term::agent_shell(None, cx).name(),
                term::agent_shell(Some("wsl:h3nd8wzr"), cx).name(),
            )
        })
    };
    let standard = malakt_ai::shell::Shell::standard().name();
    a.update(|cx| {
        term::shared(cx).update(cx, |terms, cx| {
            terms.set_profiles(wsl_profiles(&["q7xk2mvp", "h3nd8wzr"]), cx);
            terms.set_ai_profile(Some("wsl:q7xk2mvp"), cx);
        })
    });
    assert_eq!(names(a), ("q7xk2mvp".into(), standard, "h3nd8wzr".into()));
    a.update(|cx| {
        term::shared(cx).update(cx, |terms, cx| {
            terms.set_acp_profile(Some("wsl:q7xk2mvp"), cx)
        })
    });
    assert_eq!(names(a).1, "q7xk2mvp");
    start_with(b, Store::open(&path).unwrap());
    assert_eq!(names(b).1, "q7xk2mvp");
}

#[gpui_kit::test]
fn models_asked_in_the_previous_standard_shell_are_asked_again_in_the_new_one(
    cx: &mut TestAppContext,
) {
    use malakt_ai::provider::CatalogModel;
    use malakt_mahoz::ai::agents::{self, Target};
    use malakt_mahoz::ai::Choice;
    use malakt_mahoz::term;
    let _world = start(cx);
    cx.update(|cx| {
        agents::set_ask(
            Arc::new(
                |_: &malakt_ai::provider::Compat, shell: &malakt_ai::shell::Shell, _: &str| {
                    Ok(vec![CatalogModel {
                        id: shell.name(),
                        name: None,
                        api: None,
                        efforts: Vec::new(),
                        tools: None,
                        vision: None,
                        context: None,
                        cursor: None,
                        agent: None,
                    }])
                },
            ),
            cx,
        );
        term::shared(cx).update(cx, |terms, cx| {
            terms.set_profiles(wsl_profiles(&["q7xk2mvp", "h3nd8wzr"]), cx);
            terms.set_acp_profile(Some("wsl:q7xk2mvp"), cx);
        });
    });
    cx.run_until_parked();
    let shared = session(cx);
    let targets = ["acp-codex", "acp-claude"].map(|id| Target {
        provider: *Provider::ALL.iter().find(|p| p.as_str() == id).unwrap(),
        shell: None,
        model: String::new(),
    });
    cx.update(|cx| {
        shared.update(cx, |s, cx| {
            for target in &targets {
                let choice = Choice {
                    provider: target.provider.as_str().into(),
                    model: String::new(),
                    effort: Effort::Default,
                    shell: None,
                };
                s.want_choice_models(&choice, false, cx);
            }
        });
        for target in &targets {
            assert!(agents::news(cx).busy(target), "{target:?}");
        }
        term::shared(cx).update(cx, |terms, cx| {
            terms.set_acp_profile(Some("wsl:h3nd8wzr"), cx)
        });
    });
    cx.run_until_parked();
    cx.update(|cx| {
        for target in &targets {
            let ids: Vec<String> = agents::models(shared.read(cx), target, cx)
                .unwrap()
                .iter()
                .map(|m| m.id.clone())
                .collect();
            assert_eq!(ids, ["h3nd8wzr"], "{target:?}");
            assert!(agents::is_fresh(target, cx), "{target:?}");
            assert!(!agents::news(cx).busy(target), "{target:?}");
        }
    });
}

#[gpui_kit::test]
fn each_bot_keeps_the_shell_of_its_acp_agent_across_a_restart(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    use malakt_mahoz::ai::Choice;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    let mut store = Store::open(&path).unwrap();
    let first = store.ai_bots().unwrap().remove(0);
    let helper = store.create_ai_bot("t7xq3hvk", "").unwrap();
    drop(store);
    agents_do_not_start(a);
    let _world = start_with(a, Store::open(&path).unwrap());
    let codex = *Provider::ALL
        .iter()
        .find(|p| p.as_str() == "acp-codex")
        .unwrap();
    let shared = session(a);
    let now = |cx: &mut TestAppContext| read(cx, |s| s.choice());
    a.update(|cx| {
        shared.update(cx, |s, cx| {
            s.set_bot(&first.id, cx);
            s.set_provider(codex, cx);
            s.set_agent_profile(Some("wsl:q7xk2mvp"), cx);
            s.set_bot(&helper.id, cx);
            s.set_provider(codex, cx);
            s.set_agent_profile(None, cx);
        })
    });
    assert_eq!(now(a).shell, None);
    a.update(|cx| shared.update(cx, |s, cx| s.set_bot(&first.id, cx)));
    assert_eq!(now(a).shell.as_deref(), Some("wsl:q7xk2mvp"));
    a.update(|cx| shared.update(cx, |s, cx| s.set_provider(Provider::Claude, cx)));
    assert_eq!(now(a).shell, None);
    a.update(|cx| shared.update(cx, |s, cx| s.set_provider(codex, cx)));
    assert_eq!(now(a).shell.as_deref(), Some("wsl:q7xk2mvp"));
    let claude = Choice {
        provider: "claude".into(),
        model: "claude-haiku-5-5".into(),
        effort: Effort::Default,
        shell: Some("wsl:q7xk2mvp".into()),
    };
    a.update(|cx| shared.update(cx, |s, cx| s.set_bot_choice(&helper.id, claude, cx)));
    assert_eq!(read(a, |s| s.bot_choice(&helper.id)).shell, None);

    agents_do_not_start(b);
    let _again = start_with(b, Store::open(&path).unwrap());
    let shared = session(b);
    assert_eq!(
        read(b, |s| s.bot_choice(&first.id)),
        Choice {
            provider: "acp-codex".into(),
            model: String::new(),
            effort: Effort::Default,
            shell: Some("wsl:q7xk2mvp".into()),
        }
    );
    b.update(|cx| shared.update(cx, |s, cx| s.set_bot(&first.id, cx)));
    assert_eq!(
        read(b, |s| (s.provider, s.agent_profile.clone())),
        (codex, Some("wsl:q7xk2mvp".to_owned()))
    );
}

#[cfg(unix)]
fn choose_a_model_of_the_agent(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    names: [&'static str; 4],
) {
    click(cx, window, names[0]);
    pick_menu_item(cx, window, "k3vn8rtc　ACP");
    for _ in 0..1500 {
        cx.run_until_parked();
        if found(cx, window, names[3]) && !found(cx, window, names[2]) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(!found(cx, window, names[2]), "標準のモデルに深さはない");
    click(cx, window, names[1]);
    pick_menu_item(cx, window, "Y9fz");
    for _ in 0..1500 {
        cx.run_until_parked();
        if found(cx, window, names[3]) && found(cx, window, names[2]) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    click(cx, window, names[2]);
    pick_menu_item(cx, window, "ultra");
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_bot_chooses_from_the_models_of_an_agent(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let helper = store.create_ai_bot("t7xq3hvk", "").unwrap();
    let world = start_keyed(cx, store, "sk-ant-1");
    let dir = tempfile::tempdir().unwrap();
    add_acp_agent(cx, dir.path());
    let shared = session(cx);
    cx.update(|cx| shared.update(cx, |s, cx| s.set_provider(Provider::Claude, cx)));
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    open_settings(cx, window, &pane);
    reveal(cx, window, "ai-chat", ("ai-bot-fold", 1usize));
    click(cx, window, ("ai-bot-fold", 1usize));
    reveal_whole(cx, window, "ai-chat", "ai-bot-service");
    choose_a_model_of_the_agent(
        cx,
        window,
        [
            "ai-bot-service",
            "ai-bot-model",
            "ai-bot-effort",
            "ai-bot-models",
        ],
    );
    let picked = read(cx, |s| s.bot_choice(&helper.id));
    assert_eq!(
        (picked.model.as_str(), picked.effort.label()),
        ("y9fz3wqd", "ultra")
    );
    assert_eq!(read(cx, |s| s.provider), Provider::Claude);
    assert!(world.sent().is_empty());
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_routine_chooses_from_the_models_of_an_agent(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let workspace = store.create_workspace(None, "v2kc9xhp").unwrap().id;
    let world = start_keyed(cx, store, "sk-ant-1");
    let dir = tempfile::tempdir().unwrap();
    add_acp_agent(cx, dir.path());
    let shared = session(cx);
    cx.update(|cx| shared.update(cx, |s, cx| s.set_provider(Provider::Claude, cx)));
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.open_workspace_routines(&workspace, window, cx)
        })
    });
    click(cx, window, "routine-add");
    cx.run_until_parked();
    press(cx, window, "escape");
    click(cx, window, ("routine-fold", 0usize));
    choose_a_model_of_the_agent(
        cx,
        window,
        [
            "routine-service",
            "routine-model",
            "routine-effort",
            "routine-models",
        ],
    );
    let id = cx.update(|cx| {
        let store = &db::shared(cx).read(cx).store;
        store.routines(Some(&workspace)).unwrap()[0].id.clone()
    });
    let picked = read(cx, |s| s.routine_choice(&id)).unwrap();
    assert_eq!(
        (picked.model.as_str(), picked.effort.label()),
        ("y9fz3wqd", "ultra")
    );
    assert!(world.sent().is_empty());
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_settings_of_the_models_of_an_agent_are_kept_across_a_restart(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    let _world = start_with(a, Store::open(&path).unwrap());
    let agent = add_acp_agent(a, dir.path());
    let shared = session(a);
    a.update(|cx| shared.update(cx, |s, cx| s.set_provider(agent, cx)));
    wait(a, "モデルの一覧", |s| {
        s.listed.len() == 2 && !s.models_busy()
    });
    a.update(|cx| shared.update(cx, |s, cx| s.set_model("y9fz3wqd", cx)));
    wait(a, "選んだモデルの設定", |s| {
        s.model_controls().len() == 1
    });
    a.update(|cx| {
        shared.update(cx, |s, cx| {
            s.set_effort(Effort::read("ultra"), cx);
            s.set_model_param("fast", "on", cx);
        })
    });
    let shown = |s: &Session| {
        (
            s.model_label(s.model()).to_string(),
            s.listed.clone(),
            s.effort_choices(),
            s.effort_label(),
            s.model_controls(),
            s.model_values("y9fz3wqd"),
            s.agent_version().map(str::to_owned),
        )
    };
    let before = read(a, shown);
    assert_eq!(before.6.as_deref(), Some("0.1.0"));
    assert_eq!((before.0.as_str(), before.3), ("Y9fz", "ultra"));
    let saved = store(a, |s| s.setting("ai.agent_models").unwrap());
    assert!(saved.is_some());

    std::fs::write(agent.compat().unwrap().base, "#!/bin/sh\nexit 1\n").unwrap();
    let _again = start_with(b, Store::open(&path).unwrap());
    assert_eq!(read(b, shown), before);
    let (window, view) = open(b, wide());
    open_chat(b, window, &view);
    click(b, window, "ai-pick-model");
    assert!(found(b, window, "ai-pick-effort-ultra"));
    press(b, window, "escape");
    assert_eq!(read(b, |s| s.settings_label()), "ultra　Fast");
    wait(b, "取り直しの失敗", |s| s.models_fault().is_some());
    assert_eq!(read(b, shown), before);
    assert_eq!(store(b, |s| s.setting("ai.agent_models").unwrap()), saved);
}

#[gpui_kit::test]
fn a_routine_runs_on_its_bot_or_its_own_ai(cx: &mut TestAppContext) {
    use malakt_mahoz::ai::Choice;
    let mut store = Store::open_in_memory().unwrap();
    let helper = store.create_ai_bot("t7xq3hvk", "").unwrap();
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
    let world = start_keyed(cx, store, "sk-ant-1");
    let shared = session(cx);
    let pick = |model: &str| Choice {
        provider: "claude".into(),
        model: model.into(),
        effort: Effort::Default,
        shell: None,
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
    let helper = store.create_ai_bot("t7xq3hvk", "").unwrap();
    let world = start_keyed(cx, store, "sk-ant-1");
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
    assert_eq!(saved.as_deref(), Some("claude-haiku-5-5"));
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
    let (world, window, _view, pane) = chat(cx, "k");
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
            state: ToolState::Done,
            tab: None,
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

#[gpui_kit::test]
fn a_bot_does_a_single_piece_of_work_itself_instead_of_splitting_it(cx: &mut TestAppContext) {
    let (world, window, _view, pane) = chat(cx, "k");
    world.tool("a1", "ask_bot", json!({"message": "吾輩は猫である"}));
    world.reply(text_reply("名前はまだ無い。"));
    say(cx, window, &pane, "吾輩は猫である");
    wait(cx, "どこで生れたか", |s| !s.busy);
    assert!(read(cx, |s| s.parallel.is_empty()));
    let items = read(cx, |s| s.items.clone());
    assert!(
        items.contains(&Item::Tool {
            summary: "分けて実行: 吾輩は猫である".into(),
            state: ToolState::Failed(malakt_ai::tools::MISCALLED.into()),
            tab: None,
        }),
        "{items:?}"
    );
    assert_eq!(
        items.last(),
        Some(&Item::Assistant("名前はまだ無い。".into()))
    );
    let sent = world.sent();
    assert_eq!(sent.len(), 2);
    assert!(sent[1].2["messages"]
        .to_string()
        .contains(malakt_ai::agent::LONE_SPLIT));
}

#[cfg(unix)]
#[gpui_kit::test]
fn bots_asked_in_one_reply_run_at_the_same_time(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let helper = store.create_ai_bot("たば", "かったから").unwrap();
    let clerk = store.create_ai_bot("うと", "こで始めて人間").unwrap();
    let (world, window, _view, pane) = chat_with(cx, store, "k");
    world.reply(json!({"stop_reason": "tool_use", "content": [
        {"type": "tool_use", "id": "a1", "name": "ask_bot",
         "input": {"bot_id": helper.id, "message": "予定を調べて"}},
        {"type": "tool_use", "id": "a2", "name": "ask_bot",
         "input": {"bot_id": clerk.id, "message": "浮いた時ばか"}},
    ]}));
    world.tool(
        "b1",
        "run_shell",
        json!({"command": "echo hi", "explain": "q7xk2mvp"}),
    );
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
    click(cx, window, "ai-deny");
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
    let (world, window, _view, pane) = chat_with(cx, store, "k");
    world.reply(json!({"stop_reason": "tool_use", "content": [
        {"type": "tool_use", "id": "a1", "name": "ask_bot",
         "input": {"bot_id": helper.id, "message": "予定を調べて"}},
        {"type": "tool_use", "id": "a2", "name": "ask_bot",
         "input": {"bot_id": clerk.id, "message": "浮いた時ばか"}},
    ]}));
    world.tool(
        "b1",
        "run_shell",
        json!({"command": "echo hi", "explain": "q7xk2mvp"}),
    );
    world.tool(
        "b2",
        "run_shell",
        json!({"command": "echo hi", "explain": "q7xk2mvp"}),
    );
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
    click(cx, window, "ai-deny");
    wait(cx, "生れたかと", |s| !s.busy);
    assert!(read(cx, |s| s.pending.is_none()));
    assert!(read(cx, |s| s.parallel.iter().all(|p| p.done)));
}

#[gpui_kit::test]
fn many_tool_calls_in_a_row_are_not_cut(cx: &mut TestAppContext) {
    const CALLS: usize = 60;
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
    for n in 0..CALLS {
        world.tool(&format!("t{n}"), "list_tasks", json!({}));
    }
    world.reply(text_reply("聞くとそれは書。"));
    let shared = session(cx);
    cx.update(|cx| shared.update(cx, |s, cx| assert!(s.send("のは時々我", String::new(), cx))));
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
    world.tool("p1", "delete_task", json!({"id": task}));
    say(cx, window, &pane, "た時ばかりは何");
    wait(cx, "並列の会話が削除を頼む", |_| {
        world.sent().len() == 2
    });

    world.reply(text_reply("は時々我々を捕えて。"));
    click(cx, window, "ai-deny");
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_secs(1));
    wait(cx, "生という人間中で一番獰", |s| {
        !s.busy && s.pending.is_some()
    });
    assert_eq!(all_tasks(cx).len(), 1, "吾輩は猫である名前");
    assert!(read(cx, |s| !s.parallel[0].done));

    world.reply(text_reply("ある名前は。"));
    click(cx, window, "ai-allow");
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
    let helper = store.create_ai_bot("t7xq3hvk", "かったから").unwrap();
    let task = store
        .create_task(None, &TaskDraft::titled("古いメモ"))
        .unwrap();
    let (world, window, _view, pane) = chat_with(cx, store, "k");
    cx.update(|cx| db::shared(cx).update(cx, |db, _| ask_before_deleting(&mut db.store)));
    world.tool(
        "a1",
        "ask_bot",
        json!({"bot_id": helper.id, "message": "載せられてぷうわ"}),
    );
    world.tool("b1", "delete_task", json!({"id": task.id}));
    say(cx, window, &pane, "の掌に載せられてぷうわりと浮い");
    wait(cx, "であったそ", |s| s.pending.is_some());
    let text = read(cx, |s| s.pending.as_ref().unwrap().text.to_string());
    assert!(text.starts_with("t7xq3hvk: "), "{text}");
    assert!(text.contains("古いメモ"), "{text}");
    assert_eq!(all_tasks(cx).len(), 1, "吾輩は猫である名前");

    world.reply(text_reply("ある名前は。"));
    world.reply(text_reply("あとで聞くとそれ。"));
    click(cx, window, "ai-allow");
    wait(cx, "生れたかと", |s| !s.busy);
    assert!(all_tasks(cx).is_empty());
    let sent = world.sent();
    let deleted = &sent[2].2["messages"].as_array().unwrap().last().unwrap()["content"][0];
    assert_ne!(deleted["is_error"], true, "{deleted}");
}

#[gpui_kit::test]
fn a_repeat_run_uses_the_tools_of_the_screen(cx: &mut TestAppContext) {
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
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
    let _world = start_keyed(cx, store, "sk-ant-1");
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
    assert!(visible(cx, window, "pane-mode"));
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
    assert!(!found(cx, window, "pane-mode"));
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
    let _world = start_keyed(cx, store, "sk-ant-1");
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
    click(cx, window, ("pane-pop-out", id as usize));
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
    let _world = start_keyed(cx, store, "sk-ant-1");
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
    let _world = start_keyed(cx, store, "sk-ant-1");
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
    let _world = start_keyed(cx, store, "sk-ant-1");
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
    assert!(
        read(cx, |s| s.error.clone()).is_some_and(|e| e.contains(malakt_mahoz::panes::kept_pane()))
    );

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
    enable_example_plugin_with(cx, "")
}

fn enable_example_plugin_with(cx: &mut TestAppContext, top: &str) -> tempfile::TempDir {
    use malakt_mahoz::plugins;
    let root = tempfile::tempdir().unwrap();
    let example = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/plugins/task-markdown");
    let dir = root.path().join("task-markdown");
    std::fs::create_dir(&dir).unwrap();
    for file in ["plugin.toml", "plugin.wasm"] {
        std::fs::copy(example.join(file), dir.join(file)).unwrap();
    }
    let manifest = dir.join("plugin.toml");
    let text = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(&manifest, format!("{top}{text}")).unwrap();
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
fn a_tool_of_a_plugin_with_hosts_is_not_a_reading_tool(cx: &mut TestAppContext) {
    let store = Store::open_in_memory().unwrap();
    let _world = start_keyed(cx, store, "sk-ant-1");
    let reads = |cx: &mut TestAppContext| {
        cx.update(|cx| malakt_mahoz::plugins::plugin_tool("task-markdown__checklist", cx))
            .map(|(_, _, reads)| reads)
    };
    let _plain = enable_example_plugin(cx);
    assert_eq!(reads(cx), Some(true));
    let _hosted = enable_example_plugin_with(cx, "hosts = [\"q7xk2mvp.example\"]\n");
    assert_eq!(reads(cx), Some(false));
}

#[gpui_kit::test]
fn the_ai_calls_a_tool_a_plugin_added(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let task = store
        .create_task(None, &TaskDraft::titled("ここで始め"))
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
    let world = start_keyed(cx, store, "sk-ant-1");
    let _plugins = enable_example_plugin(cx);
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    world.tool("toolu_d", "delegate", json!({}));
    world.tool(
        "toolu_0",
        "read_tools",
        json!({"names": ["task-markdown__checklist"]}),
    );
    world.tool(
        "toolu_1",
        "use_tool",
        json!({"name": "task-markdown__checklist", "args": {"task_id": task.id}}),
    );
    world.reply(text_reply("done"));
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
            tab: None,
        }),
        "{items:?}"
    );
    assert!(
        items.contains(&Item::Tool {
            summary: "ツールの説明を読む: task-markdown__checklist".into(),
            state: ToolState::Done,
            tab: None,
        }),
        "{items:?}"
    );
    let sent = world.sent();
    assert_eq!(sent.len(), 5);
    let offered = sent[1].2["tools"].as_array().unwrap();
    assert!(offered
        .iter()
        .all(|t| t["name"] != "task-markdown__checklist"));
    let index = offered.iter().find(|t| t["name"] == "read_tools").unwrap()["description"]
        .as_str()
        .unwrap();
    assert!(
        index.contains("\ntask-markdown__checklist: プラグイン「Markdown でコピー」のツール。"),
        "{index}"
    );
    let read = &sent[2].2["messages"][4]["content"][0];
    assert_eq!(read["is_error"], false);
    let read: Value = serde_json::from_str(read["content"].as_str().unwrap()).unwrap();
    assert!(read[0]["description"]
        .as_str()
        .unwrap()
        .starts_with("プラグイン「Markdown でコピー」のツール。"));
    assert_eq!(read[0]["input_schema"]["required"], json!(["task_id"]));
    let result = &sent[3].2["messages"][6]["content"][0];
    assert_eq!(result["is_error"], false);
    let text: Value = serde_json::from_str(result["content"].as_str().unwrap()).unwrap();
    assert_eq!(
        text["markdown"],
        "## たしかも\n- [ ] ここで始め\n  - [ ] いと"
    );

    #[cfg(unix)]
    {
        sh_terminals(cx);
        for _ in 0..3 {
            let id = cx.update(|cx| {
                malakt_mahoz::term::shared(cx)
                    .update(cx, |terms, cx| terms.open(None, None, cx))
                    .unwrap()
            });
            cx.run_until_parked();
            assert!(terminal_tabs(cx).iter().any(|tab| tab.0 == id));
            cx.update(|cx| {
                malakt_mahoz::term::shared(cx).update(cx, |terms, cx| terms.end(id, cx))
            });
            cx.run_until_parked();
            assert!(!terminal_tabs(cx).iter().any(|tab| tab.0 == id));
        }
    }

    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store
                .set_setting(malakt_mahoz::plugins::SETTING_APPROVED, None)
                .unwrap();
        });
        malakt_mahoz::plugins::refresh(cx);
    });
    world.tool("toolu_e", "delegate", json!({}));
    world.reply(text_reply("done"));
    world.reply(text_reply("はい"));
    say(cx, window, &pane, "のは時々");
    let sent = world.sent();
    assert_eq!(sent.len(), 8);
    assert!(!sent[6].2["tools"]
        .to_string()
        .contains("task-markdown__checklist"));
}

#[gpui_kit::test]
fn the_chat_list_sits_in_a_pane(cx: &mut TestAppContext) {
    use malakt_core::panes::{Action, Dir};
    use malakt_mahoz::pane_pick::Target;
    use malakt_mahoz::Nav;
    let mut store = Store::open_in_memory().unwrap();
    let first = store.ai_bots().unwrap().remove(0);
    let helper = store.create_ai_bot("t7xq3hvk", "").unwrap();
    let (world, window, view, pane) = chat_with(cx, store, "k");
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

    click(cx, window, ("chats-pane-row", 1usize));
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
    click(cx, window, ("chats-pane-row", 0usize));
    assert_eq!(cx.update(|cx| view.read(cx).layout.focus()), talk);
    assert!(!cx.update(|cx| talk_pane.read(cx).settings_open));
    drop(talk_pane);
    cx.update(|cx| view.update(cx, |v, cx| v.focus_pane(id, cx)));
    click(cx, window, ("chats-pane-bot", 1usize));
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
    click(cx, window, ("chats-pane-row", 1usize));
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
    let helper = store.create_ai_bot("t7xq3hvk", "").unwrap();
    let _world = start_keyed(cx, store, "sk-ant-1");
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
    click(cx, window, ("chats-pane-bot", 1usize));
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
    world.parts.store(0, Ordering::SeqCst);
    b.update(|cx| mirror.update(cx, |s, cx| s.send("載せら", String::new(), cx)));
    for (parts, written) in [(1, "じめじ"), (2, "じめじめした")] {
        world.parts.store(parts, Ordering::SeqCst);
        let started = std::time::Instant::now();
        while read(b, |s| s.streaming.as_deref() != Some(written)) {
            assert!(started.elapsed() < Duration::from_secs(15), "{written}");
            pump(a, b);
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    world.parts.store(usize::MAX, Ordering::SeqCst);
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

#[gpui_kit::test]
fn a_task_chip_opens_the_task_where_a_window_of_another_process_shows_it(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    let world = start_with(a, Store::open(&path).unwrap());
    world.keys.set(Provider::Claude, "k").unwrap();
    let (window, view) = a.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    let task = new_task(a, "とも思わなかっ");
    world.reply(text_reply("う考もなかったから。"));
    wait(a, "AI と見当がつか", |s| {
        !s.busy && !s.runs.is_empty()
    });
    let pane = open_chat(a, window, &view);
    world.reply(text_reply(&format!(
        "[会場のタスク](malakt-mahoz://task/{task}) のは時々我々を捕えて。"
    )));
    say(a, window, &pane, "たから別段恐ろし");
    wait(a, "かしその当", |s| !s.busy && s.items.len() >= 2);
    let ((to_child, parent_in), (to_parent, child_in)) = malakt_mahoz::ipc::wire::pair();
    let me = a.update(|cx| malakt_mahoz::ipc::add_child(to_child, parent_in, cx));
    b.update(|cx| malakt_mahoz::ipc::attach_parent(to_parent, child_in, me, |_| {}, cx));
    let _child = start_with(b, Store::open(&path).unwrap());
    pump(a, b);
    let (other, shown) = b.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    pump(a, b);
    b.update_window(other, |_, window, cx| {
        shown.update(cx, |v, cx| {
            v.reload(cx);
            v.open_panel(&task, window, cx);
        })
    })
    .unwrap();
    pump(a, b);

    click(a, window, ("task-chip", 0usize));
    pump(a, b);
    a.update(|cx| assert_eq!(view.read(cx).panel, None));
    b.update(|cx| assert_eq!(shown.read(cx).panel.as_deref(), Some(task.as_str())));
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
    click(cx, window, "comment-submit");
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
            &malakt_core::TaskDraft::titled("浮いた時ばかり"),
        )
        .unwrap()
        .id;
    let world = start_keyed(cx, store, "sk-ant-1");
    session(cx).update(cx, |s, cx| s.set_track(false, cx));
    let (window, view) = open(cx, size(px(2000.), px(2400.)));
    click(cx, window, "nav-all");
    click(cx, window, ("title", 0usize));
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
    click(cx, window, ("mention", 0usize));
    let typed = cx.update(|cx| view.read(cx).inputs.comment.read(cx).value().to_string());
    assert_eq!(typed, "@q7xk2mvp ");

    world.tool(
        "c1",
        "add_comment",
        json!({"task_id": task, "body": "何という考、かフワフワした感じがあったばかりである吾輩は猫で。"}),
    );
    world.reply(text_reply("えて煮て食うという話であるし。"));
    comment_on_detail(cx, window, &view, "@q7xk2mvp 々我々を捕えて煮て食うと");
    wait(cx, "う考もなかったから", |s| {
        s.parallel.len() == 1 && s.parallel[0].done
    });
    let sent = world.sent();
    assert_eq!(sent.len(), 2);
    let system = sent[0].2["system"][0]["text"].as_str().unwrap();
    assert!(system.contains(&persona_head("q7xk2mvp")), "{system}");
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
        s.parallel.len() == 1 && s.parallel[0].done && s.chats.len() == 1
    });
    let sent = world.sent();
    assert_eq!(sent.len(), 3);
    let again = without_cache_marks(sent[2].2.clone());
    let before = without_cache_marks(sent[1].2.clone());
    assert_eq!(again["system"], before["system"]);
    let messages = again["messages"].as_array().unwrap();
    assert_eq!(messages[0], before["messages"][0]);
    assert_eq!(messages.len(), 3);
    assert!(
        last_said(&sent[2].2).contains("[添えたコメント「q7xk2mvpさん、という考もなかったか」]")
    );
    assert_eq!(notices(cx).len(), 2);
    assert_eq!(notices(cx)[0].chat_id.as_deref(), Some(chat.as_str()));

    comment_on_detail(cx, window, &view, "@Epjomkef ニャー泣いていた事だ");
    comment_on_detail(cx, window, &view, "であった q7xk2mvp と");
    comment_on_detail(cx, window, &view, "かしその当時は何と");
    cx.run_until_parked();
    assert_eq!(world.sent().len(), 3);
    assert_eq!(read(cx, |s| s.parallel.len()), 1);
}

fn last_said(body: &Value) -> String {
    body["messages"].as_array().unwrap().last().unwrap()["content"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|block| block["text"].as_str())
        .collect()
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
                &malakt_core::TaskDraft::titled("浮いた時ばかり"),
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

    click(cx, window, "nav-all");
    click(cx, window, ("title", 0usize));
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
        s.parallel.len() == 1 && s.parallel[0].done && world.sent().len() == 2
    });
    cx.run_until_parked();
    let sent = world.sent();
    assert_eq!(sent.len(), 2);
    let first = last_said(&sent[1].2);
    assert!(first.contains("何という考"), "{first}");

    world.reply(text_reply("は猫である名前はまだ無いどこで生。"));
    comment_on_detail(cx, window, &view, "@q7xk2mvp かしその当時は何と");
    wait(cx, "かしその当", |s| {
        s.parallel.len() == 1 && s.parallel[0].done && world.sent().len() == 3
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
        .create_task(None, &malakt_core::TaskDraft::titled("浮いた時ばかり"))
        .unwrap()
        .id;
    let world = start_keyed(cx, store, "sk-ant-1");
    cx.update(|cx| db::shared(cx).update(cx, |db, _| ask_before_deleting(&mut db.store)));
    session(cx).update(cx, |s, cx| s.set_track(false, cx));
    let (window, view) = open(cx, size(px(2000.), px(2400.)));
    click(cx, window, "nav-all");
    click(cx, window, ("title", 0usize));
    let comments = |cx: &mut TestAppContext| {
        cx.update(|cx| db::shared(cx).read(cx).store.comments(&task).unwrap())
    };
    let notices = |cx: &mut TestAppContext| {
        cx.update(|cx| db::shared(cx).read(cx).store.notices(10).unwrap().len())
    };
    let done =
        |n: usize| move |s: &Session| s.parallel.len() == n && s.parallel.iter().all(|p| p.done);

    world.tool(
        "c1",
        "add_comment",
        json!({"task_id": task, "body": "何という考、かフワフワした感じがあったばかりである吾輩は猫で。", "review": true}),
    );
    world.reply(text_reply("という人間中で一。"));
    comment_on_detail(cx, window, &view, "@q7xk2mvp 々我々を捕えて煮て食うと");
    wait(cx, "う考もなかったから", done(1));
    let root = comments(cx)[1].clone();
    assert!(root.is_thread_root());
    assert_eq!(root.actor.bot_id(), Some(helper.id.as_str()));
    assert_eq!(notices(cx), 1);

    let chat = read(cx, |s| s.chats[0].id.clone());
    let saved = |cx: &mut TestAppContext| {
        let key = format!("ai.chat.{chat}");
        cx.update(|cx| db::shared(cx).read(cx).store.setting(&key).unwrap())
    };
    let answered = saved(cx);

    world.reply(text_reply("NONE"));
    comment_on_detail(cx, window, &view, "かしその当時は何と");
    wait(cx, "かしその当時は何", |s| s.parallel.is_empty());
    let sent = world.sent();
    assert_eq!(sent.len(), 3);
    let first = last_said(&sent[2].2);
    assert!(first.contains("NONE とだけ答えてください"), "{first}");
    assert_eq!(sent[2].2["messages"].as_array().unwrap().len(), 3);
    assert_eq!(notices(cx), 1);
    assert_eq!(read(cx, |s| s.chats.len()), 1);
    assert_eq!(saved(cx), answered);
    assert_eq!(comments(cx).len(), 3);

    world.tool("d1", "delete_task", json!({"id": task}));
    world.tool(
        "c2",
        "add_comment",
        json!({"task_id": task, "body": "かとんと見当", "reply_to": root.id}),
    );
    world.reply(text_reply("は猫である名前はまだ無いどこで生。"));
    let root_id = root.id.clone();
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| v.start_reply(&root_id, window, cx))
    })
    .unwrap();
    comment_on_detail(cx, window, &view, "この書生というのは時々我");
    wait(cx, "この書生という", |s| {
        s.parallel.len() == 1 && !s.parallel[0].done
    });
    let worker = read(cx, |s| s.parallel[0].session.clone());
    assert_eq!(cx.update(|cx| worker.read(cx).chat_id().to_owned()), chat);
    cx.run_until_parked();
    assert!(cx.update(|cx| worker.read(cx).pending.is_some()));
    let answering = |cx: &mut TestAppContext| {
        read(cx, |s| {
            s.answering(&task)
                .into_iter()
                .map(|(id, name)| (id.to_owned(), name.to_owned()))
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(answering(cx), [(helper.id.clone(), "q7xk2mvp".to_owned())]);
    ui(cx, window, |window, _| {
        let bubble = window.find(("bot-answering-bubble", 0usize)).bounds();
        let face = window.find(("bot-answering-face", 0usize)).bounds();
        assert!(face.right() < bubble.left());
        assert!(face.top() < bubble.top());
        assert!(window.try_find(("bot-answering-main", 0usize)).is_none());
    });
    worker.update(cx, |w, cx| w.answer(malakt_mahoz::ai::Decision::Deny, cx));
    wait(cx, "かとんと見当がつかぬ", done(1));
    assert!(answering(cx).is_empty());
    assert_eq!(read(cx, |s| s.chats.len()), 1);
    assert_eq!(world.sent()[3].2["messages"].as_array().unwrap().len(), 3);
    let first = last_said(&world.sent()[3].2);
    assert!(first.contains(&format!("reply_to: {}", root.id)), "{first}");
    assert!(!first.contains("NONE"), "{first}");
    let list = comments(cx);
    assert_eq!(list.len(), 5);
    assert_eq!(list[4].reply_to.as_deref(), Some(root.id.as_str()));
    assert_eq!(notices(cx), 2);
}

#[gpui_kit::test]
fn a_comment_to_the_same_bot_on_the_task_continues_its_chat_after_the_app_opens_again(
    cx: &mut TestAppContext,
) {
    let mut store = Store::open_in_memory().unwrap();
    let helper = store.create_ai_bot("q7xk2mvp", "かったから").unwrap();
    let task = store
        .create_task(None, &malakt_core::TaskDraft::titled("浮いた時ばかり"))
        .unwrap()
        .id;
    let world = start_keyed(cx, store, "sk-ant-1");
    session(cx).update(cx, |s, cx| s.set_track(false, cx));
    world.reply(text_reply("えて煮て食うという話であるし。"));
    add_comment(cx, &task, "@q7xk2mvp 々我々を捕えて煮て食うと");
    wait(cx, "々我々を捕えて", |s| {
        s.parallel.len() == 1 && s.parallel[0].done && s.chats.len() == 1
    });
    let chat = read(cx, |s| s.chats[0].clone());
    assert_eq!(chat.comment.as_deref(), Some(task.as_str()));
    assert_eq!(chat.bot.as_deref(), Some(helper.id.as_str()));

    let shared = session(cx);
    shared.update(cx, |s, cx| s.open_chat(&chat.id, cx));
    cx.run_until_parked();
    shared.update(cx, |s, cx| s.clear(cx));
    cx.run_until_parked();
    assert_eq!(read(cx, |s| s.chats[0].comment.clone()), Some(task.clone()));
    drop(shared);

    let config = world.config.clone().unwrap();
    cx.update(|cx| malakt_mahoz::ai::init(config, cx));
    cx.run_until_parked();
    assert_eq!(read(cx, |s| s.chats[0].clone()).comment, chat.comment);
    assert!(read(cx, |s| s.parallel.is_empty()));

    world.reply(text_reply("なかったただ彼、ったばかりである吾輩は猫であ。"));
    add_comment(cx, &task, "q7xk2mvpさん、という考もなかったか");
    wait(cx, "という考もなかった", |s| {
        s.parallel.len() == 1 && s.parallel[0].done
    });
    let sent = world.sent();
    assert_eq!(sent.len(), 2);
    let (before, again) = (
        without_cache_marks(sent[0].2.clone()),
        without_cache_marks(sent[1].2.clone()),
    );
    assert_eq!(again["system"], before["system"]);
    assert_eq!(again["messages"][0], before["messages"][0]);
    assert_eq!(again["messages"].as_array().unwrap().len(), 3);
    assert!(last_said(&sent[1].2).contains("という考もなかったか"));
    assert_eq!(
        read(cx, |s| s
            .chats
            .iter()
            .map(|c| c.id.clone())
            .collect::<Vec<_>>()),
        std::slice::from_ref(&chat.id)
    );
    let notes = cx.update(|cx| db::shared(cx).read(cx).store.notices(10).unwrap());
    assert_eq!(notes.len(), 2);
    assert!(notes
        .iter()
        .all(|n| n.chat_id.as_deref() == Some(chat.id.as_str())));
}

#[gpui_kit::test]
fn searching_in_one_chats_pane_leaves_the_other_pane(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let helper = store.create_ai_bot("q7xk2mvp", "").unwrap();
    let (world, window, view, pane) = chat_with(cx, store, "k");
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
fn a_schedule_is_folded_and_edited_from_its_menus(cx: &mut TestAppContext) {
    use malakt_core::timing::{EndBasis, StartBasis};
    start(cx);
    let (workspace, person, parent) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let w = db.store.create_workspace(None, "k3vz8qwn").unwrap();
            let p = db.store.create_person("f5nq9cye", false).unwrap();
            let draft = TaskDraft::titled("j2wp6hsa");
            let t = db.store.create_task(Some(&w.id), &draft).unwrap();
            cx.notify();
            (w.id, p, t)
        })
    });
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.open_workspace_schedules(&workspace, window, cx)
        })
    });
    click(cx, window, "schedule-add");
    cx.run_until_parked();
    assert!(schedule_shown_open(cx, window));
    let made = |cx: &mut TestAppContext| schedules_in(cx, Some(&workspace)).remove(0);

    press(cx, window, "escape");
    assert!(!schedule_shown_open(cx, window));
    click(cx, window, ("schedule", 0usize));
    assert!(schedule_shown_open(cx, window));

    let daily = malakt_core::repeat::Rule::daily("2026-01-01").label();
    click(cx, window, "schedule-rule");
    pick(cx, window, &daily);
    let rule = made(cx).rule;
    assert_eq!((rule.unit, rule.every), (malakt_core::repeat::Unit::Day, 1));

    click(cx, window, "schedule-assignees");
    pick(cx, window, "f5nq9cye");
    assert_eq!(made(cx).assignee_ids, vec![person.id.clone()]);

    click(cx, window, "schedule-due");
    pick(cx, window, "翌日");
    assert_eq!(made(cx).due_days, Some(1));
    let base = store(cx, |s| s.due_alert_standard().unwrap().date);
    let value = malakt_core::alert::DATE_CHOICES
        .into_iter()
        .find(|v| !base.contains(v))
        .unwrap();
    click(cx, window, "schedule-alerts");
    pick(cx, window, &malakt_core::alert::date_label(value));
    let mut wanted = base.clone();
    wanted.push(value);
    assert_eq!(made(cx).task.alerts_date, Some(wanted));

    click(cx, window, "schedule-time-basis");
    pick(cx, window, StartBasis::InProcess.label());
    assert_eq!(
        made(cx).task.time_basis.map(|b| b.start),
        Some(StartBasis::InProcess)
    );
    click(cx, window, "schedule-time-basis");
    pick(cx, window, EndBasis::PrMerged.label());
    let basis = made(cx).task.time_basis.unwrap();
    assert_eq!(
        (basis.start, basis.end),
        (StartBasis::InProcess, EndBasis::PrMerged)
    );

    click(cx, window, "schedule-estimate");
    input(cx, window, "90分");
    press(cx, window, "enter");
    let estimate = made(cx).task.estimate.expect("予想工数が入る");
    assert_eq!(estimate.total_minutes(), 90);

    click(cx, window, "schedule-category-input");
    input(cx, window, "獰悪");
    press(cx, window, "enter");
    input(cx, window, "何と");
    press(cx, window, "enter");
    assert_eq!(
        made(cx).task.categories,
        Some(vec!["何と".to_owned(), "獰悪".to_owned()])
    );
    click(cx, window, ("schedule-cat-remove", 0usize));
    assert_eq!(made(cx).task.categories, Some(vec!["獰悪".to_owned()]));
    click(cx, window, "schedule-cat-reset");
    assert_eq!(made(cx).task.categories, None);

    click(cx, window, "schedule-parent");
    pick(cx, window, "j2wp6hsa");
    assert_eq!(made(cx).task.parent_id.as_deref(), Some(parent.id.as_str()));
    click(cx, window, "schedule-parent");
    pick(cx, window, "なし");
    assert_eq!(made(cx).task.parent_id, None);

    click(cx, window, ("schedule-fold", 0usize));
    assert!(!schedule_shown_open(cx, window));
}

#[gpui_kit::test]
fn schedules_are_added_and_deleted_in_the_chosen_workspace(cx: &mut TestAppContext) {
    start(cx);
    let (workspace, other) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let w = db.store.create_workspace(None, "k3vz8qwn").unwrap();
            let o = db.store.create_workspace(None, "x7rb2mtd").unwrap();
            cx.notify();
            (w.id, o.id)
        })
    });
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.open_workspace_schedules(&workspace, window, cx)
        })
    });
    click(cx, window, "schedule-add");
    cx.run_until_parked();

    let show = |cx: &mut TestAppContext, scope: &str| {
        ui(cx, window, |window, cx| {
            view.update(cx, |v, cx| v.open_workspace_schedules(scope, window, cx))
        });
    };
    show(cx, &other);
    assert!(!found(cx, window, ("schedule", 0usize)));
    click(cx, window, "schedule-add");
    cx.run_until_parked();
    assert_eq!(schedules_in(cx, Some(&other)).len(), 1);
    assert_eq!(schedules_in(cx, Some(&workspace)).len(), 1);

    show(cx, &workspace);
    click(cx, window, ("schedule-delete", 0usize));
    assert!(schedules_in(cx, Some(&workspace)).is_empty());
    assert_eq!(schedules_in(cx, Some(&other)).len(), 1);
}

fn routine_shown_open(cx: &mut TestAppContext, window: AnyWindowHandle) -> bool {
    let mut open = false;
    ui(cx, window, |window, _| {
        open = window.try_find("routine-name").is_some()
    });
    open
}

#[gpui_kit::test]
fn a_routine_keeps_the_repository_and_the_branch_typed_into_it(cx: &mut TestAppContext) {
    start_keyed(cx, Store::open_in_memory().unwrap(), "sk-ant-1");
    let workspace = new_workspace(cx, None, "吾輩は猫である");
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.open_workspace_routines(&workspace, window, cx)
        })
    });
    click(cx, window, "routine-add");
    cx.run_until_parked();
    click(cx, window, "routine-repo");
    input(cx, window, "q7xk2mvp/w2nq8vkd");
    press(cx, window, "enter");
    cx.run_until_parked();
    click(cx, window, "routine-branch");
    press(cx, window, "secondary-a");
    input(cx, window, "h5tz9rbc");
    press(cx, window, "enter");
    cx.run_until_parked();
    let made = cx.update(|cx| {
        let store = &db::shared(cx).read(cx).store;
        store.routines(Some(&workspace)).unwrap()[0].clone()
    });
    assert_eq!(
        (made.repo.as_str(), made.branch.as_str()),
        ("q7xk2mvp/w2nq8vkd", "h5tz9rbc")
    );
}

#[gpui_kit::test]
fn a_routine_is_folded_given_its_own_ai_and_deleted(cx: &mut TestAppContext) {
    start_keyed(cx, Store::open_in_memory().unwrap(), "sk-ant-1");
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
    click(cx, window, "routine-add");
    cx.run_until_parked();
    press(cx, window, "escape");
    click(cx, window, "routine-add");
    cx.run_until_parked();
    assert_eq!(routines(cx, &workspace).len(), 2);
    press(cx, window, "escape");
    assert!(!routine_shown_open(cx, window));

    click(cx, window, ("routine-fold", 1usize));
    assert!(routine_shown_open(cx, window));
    let id = routines(cx, &workspace)[1].id.clone();

    click(cx, window, "routine-rule");
    pick(
        cx,
        window,
        &malakt_core::repeat::Rule::daily("2026-01-01").label(),
    );
    let rule = routines(cx, &workspace)[1].rule.clone();
    assert_eq!((rule.unit, rule.every), (malakt_core::repeat::Unit::Day, 1));

    let choice = |cx: &mut TestAppContext| read(cx, |s| s.routine_choice(&id));
    assert_eq!(choice(cx), None);
    click(cx, window, "routine-service");
    pick_menu_item(cx, window, &Provider::OpenAi.full_label());
    cx.run_until_parked();
    assert_eq!(choice(cx), None);
    let editor = malakt_mahoz::Modal::AiEditor(malakt_mahoz::state::AiEditor::Routines);
    assert!(cx.update(|cx| view.read(cx).modal == editor));
    assert!(found(cx, window, "ai-key-input"));
    press(cx, window, "escape");
    assert!(cx.update(|cx| view.read(cx).modal == editor));
    assert!(!found(cx, window, "ai-key-input"));
    assert!(routine_shown_open(cx, window));
    click(cx, window, "routine-service");
    pick_menu_item(cx, window, &Provider::Claude.full_label());
    assert_eq!(choice(cx).unwrap().provider, Provider::Claude.as_str());
    let model = Provider::Claude
        .models()
        .iter()
        .find(|m| **m != choice(cx).unwrap().model)
        .unwrap()
        .to_string();
    let label = read(cx, |s| s.model_label(&model)).to_string();
    click(cx, window, "routine-model");
    pick_menu_item(cx, window, &label);
    assert_eq!(choice(cx).unwrap().model, model);
    click(cx, window, "routine-effort");
    pick_menu_item(cx, window, Effort::Low.label());
    assert_eq!(choice(cx).unwrap().effort, Effort::Low);
    click(cx, window, "routine-service");
    pick_menu_item(cx, window, "bot の AI");
    assert_eq!(choice(cx), None);

    click(cx, window, ("routine-state", 1usize));
    pick(cx, window, "停止");
    click(cx, window, ("routine-fold", 1usize));
    assert!(!routine_shown_open(cx, window));
    assert!(!routines(cx, &workspace)[1].enabled);

    ui(cx, window, |window, cx| {
        use gpui_kit::test::TestEventExt;
        let center = window.find(("routine", 0usize)).bounds().center();
        window.pointer_move(center, None, cx);
    });
    click(cx, window, ("routine-delete", 0usize));
    let left = routines(cx, &workspace);
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].id, id);

    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_workspace_routines(&other, window, cx))
    });
    assert!(!found(cx, window, ("routine", 0usize)));
    click(cx, window, "routine-add");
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

fn reveal_whole(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    scroller: &'static str,
    id: impl Into<gpui_kit::ElementId>,
) {
    let id: gpui_kit::ElementId = id.into();
    for _ in 0..80 {
        let mut seen = false;
        ui(cx, window, |window, _| {
            let area = window.find(scroller).bounds();
            seen = window.try_find(id.clone()).is_some_and(|e| {
                let at = e.bounds();
                e.visible()
                    && area.contains(&at.origin)
                    && area.contains(&gpui_kit::point(at.right(), at.bottom() + px(120.)))
            });
        });
        if seen {
            return;
        }
        ui(cx, window, |window, cx| {
            window.scroll(
                scroller,
                gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-60.))),
                cx,
            )
        });
    }
    panic!("could not scroll {id:?} fully into view");
}

#[gpui_kit::test]
fn the_switches_in_ai_settings_turn_arrange_and_links_on_and_off(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    open_settings(cx, window, &pane);
    let now = |cx: &mut TestAppContext| read(cx, |s| (s.arrange, s.browser_links));
    let (arrange, links) = now(cx);

    reveal_whole(cx, window, "ai-chat", "ai-arrange");
    click(cx, window, "ai-arrange");
    assert_eq!(now(cx), (!arrange, links));
    reveal_whole(cx, window, "ai-chat", "ai-browser-links");
    click(cx, window, "ai-browser-links");
    assert_eq!(now(cx), (!arrange, !links));
    reveal_whole(cx, window, "ai-chat", "ai-arrange");
    click(cx, window, "ai-arrange");
    assert_eq!(now(cx), (arrange, !links));
}

#[gpui_kit::test]
fn the_model_list_is_fetched_again_from_its_button(cx: &mut TestAppContext) {
    let (world, window, _view, pane) = chat(cx, "sk-ant-1");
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
    click(cx, window, "ai-model-open");
    cx.run_until_parked();
    let before = asked(&world);
    reveal(cx, window, "ai-chat", "ai-fetch-models");
    click(cx, window, "ai-fetch-models");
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
    click(cx, window, "ai-model-open");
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
        .contains(&malakt_ai::cursor::MODELS_URL.to_owned()));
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
            malakt_ai::cursor::preset_key(&s.model_values(model)),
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
            .model_controls()
            .iter()
            .map(|c| c.label.clone())
            .collect::<Vec<_>>()),
        ["Effort", "Fast"]
    );

    click(cx, window, ("ai-model-param", 16usize));
    assert_eq!(
        cursor_choice(cx, "q7xk2mvp"),
        (
            "effort=xhigh,fast=true".into(),
            "q7xk2mvp-xhigh-fast".into()
        )
    );
    click(cx, window, "ai-settings-toggle");
    click(cx, window, "ai-pick-model");
    click(cx, window, ("ai-pick-param", 0usize));
    assert_eq!(
        cursor_choice(cx, "q7xk2mvp"),
        ("effort=low,fast=true".into(), "q7xk2mvp-low-fast".into())
    );
    let saved = store(cx, |s| s.setting("ai.cursor_params").unwrap());
    assert_eq!(saved, Some(r#"{"q7xk2mvp":"effort=low,fast=true"}"#.into()));

    cx.update(|cx| shared.update(cx, |s, cx| s.set_model("h3nd8wzr", cx)));
    assert_eq!(
        cursor_choice(cx, "h3nd8wzr"),
        ("effort=high,fast=false".into(), "h3nd8wzr-high".into())
    );
    cx.update(|cx| shared.update(cx, |s, cx| s.set_model_param("fast", "true", cx)));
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

#[gpui_kit::test]
fn a_cursor_bot_with_an_api_key_answers_without_its_cli(cx: &mut TestAppContext) {
    CURSOR_API.with(|web| web.replace(Some(Arc::new(CursorCloud(200)))));
    let (_world, window, pane) = cursor_chat(cx, Store::open_in_memory().unwrap());
    say(cx, window, &pane, "吾輩は猫である");
    wait(cx, "返事", |s| !s.busy);
    assert_eq!(
        read(cx, |s| s.items.last().cloned()),
        Some(Item::Assistant("名前はまだ無い。".into()))
    );
    assert!(shell_texts(cx).iter().all(|l| !l.contains("agent -p")));
}

#[gpui_kit::test]
fn a_cursor_bot_refused_by_the_api_says_why_without_starting_the_cli(cx: &mut TestAppContext) {
    CURSOR_API.with(|web| web.replace(Some(Arc::new(CursorCloud(403)))));
    let (_world, window, pane) = cursor_chat(cx, Store::open_in_memory().unwrap());
    say(cx, window, &pane, "吾輩は猫である");
    wait(cx, "返事", |s| !s.busy);
    let refusals = |cx: &mut TestAppContext| {
        read(cx, |s| {
            let refused = |item: &&Item| matches!(item, Item::Error(why) if why.contains("403"));
            s.items.iter().filter(refused).count()
        })
    };
    assert_eq!(refusals(cx), 1);
    say(cx, window, &pane, "名前はまだ無い");
    wait(cx, "もう一度の返事", |s| !s.busy);
    assert_eq!(refusals(cx), 2);
    assert!(shell_texts(cx).iter().all(|l| !l.contains("agent -p")));
}

#[cfg(unix)]
#[gpui_kit::test]
fn cursor_replies_show_while_written_and_end_at_the_result_line(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let delta = |text: &str| {
        json!({"type": "assistant", "message": {"role": "assistant", "content": [{"type": "text", "text": text}]},
               "session_id": "q7xk2mvp", "timestamp_ms": 1})
    };
    let tool = |subtype: &str| json!({"type": "tool_call", "subtype": subtype, "call_id": "y9fz3wqd", "session_id": "q7xk2mvp"});
    let result = json!({"type": "result", "subtype": "success", "result": "名前はまだ無い。吾輩は猫である。", "session_id": "q7xk2mvp"});
    let [first, rest] = ["j4nq8x", "t6wy8k"].map(|name| dir.path().join(name));
    let held = |gate: &std::path::Path| until_made(&format!("'{}'", gate.display()), dir.path());
    let script = format!(
        "#!/bin/sh\ncat > /dev/null\n{}\necho '{}'\necho '{}'\necho '{}'\necho '{}'\n{}\necho '{}'\necho '{}'\nsleep 60\n",
        held(&first),
        delta("名前はまだ無い。"),
        tool("started"),
        tool("completed"),
        delta("吾輩は"),
        held(&rest),
        delta("猫である。"),
        result
    );
    let program = dir.path().join("cursor-agent");
    executable::write(&program, script);
    let path = std::env::var("PATH").unwrap_or_default();
    std::env::set_var("PATH", format!("{}:{path}", dir.path().display()));
    let (_world, window, pane) = cursor_chat(cx, Store::open_in_memory().unwrap());
    let started = std::time::Instant::now();
    say(cx, window, &pane, "吾輩は猫である");
    wait(cx, "考え中の CLI", |s| {
        s.thinking_in_cli() && s.command_running() && s.streaming.is_none()
    });
    std::fs::write(&first, "").unwrap();
    wait(cx, "書いている途中の返事", |s| {
        s.streaming.as_deref() == Some("名前はまだ無い。\n\n吾輩は")
    });
    std::fs::write(&rest, "").unwrap();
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
            s.set_model_param("fast", "true", cx);
        })
    });
    pick_service(a, window, Provider::OpenCodeGo);
    reveal(a, window, "ai-chat", "ai-model-open");
    ui(a, window, |window, cx| window.click("ai-model-open", cx));
    wait(a, "OpenCode Go の一覧", |s| s.listed_fresh);
    ui(a, window, |window, cx| window.click("ai-model-open", cx));
    ui(a, window, |window, cx| {
        window.click(common::effort_chip(Effort::High), cx)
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
    assert_eq!(before.2, ["glm-5.4"]);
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
            s.model_controls().len(),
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

    click(cx, window, ("ai-local-server", 0usize));
    assert_eq!(read(cx, |s| s.local_url.clone()), "http://127.0.0.1:11434");
    let probes = world.probed.lock().unwrap().len();
    click(cx, window, "ai-local-search");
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
    let (world, window, view, pane) = chat_with(cx, store, "k");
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
    press_keys(cx, window, &["secondary-a", "backspace"]);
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
    shell_menu(cx, window, "すべてコピー");
    let copied = cx
        .update(|cx| cx.read_from_clipboard().and_then(|c| c.text()))
        .unwrap();
    assert_eq!(copied, shell_texts(cx).join("\n"));
    assert!(copied.ends_with("q7xk2mvp"), "{copied}");
    cx.executor().advance_clock(Duration::from_millis(1300));
    cx.run_until_parked();
    shell_menu(cx, window, "すべてコピー");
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
    open_services(cx, window);
    let mut shown = 0;
    ui(cx, window, |window, _| {
        shown = window.find_all_by_label("q7xk2mvp　API").len();
    });
    assert!(shown > 0);
}

#[gpui_kit::test]
fn a_comment_attached_to_the_chat_is_taken_off_from_its_chip(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let task = store
        .create_task(None, &TaskDraft::titled("吾輩は猫である"))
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
    click(cx, window, ("ai-attached-comment-remove", 0usize));
    assert!(read(cx, |s| s.attached_comments.is_empty()));
    assert!(!found(cx, window, ("ai-attached-comment", 0usize)));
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
    click(cx, window, "schedule-add");
    cx.run_until_parked();
    let made = |cx: &mut TestAppContext| schedules_in(cx, Some(&workspace)).remove(0);

    for name in ["f5nq9cye", "r8tm4pzu"] {
        click(cx, window, "schedule-assignees");
        pick(cx, window, name);
    }
    assert_eq!(made(cx).assignee_ids, vec![first.clone(), second.clone()]);

    click(cx, window, ("schedule-roles", 0usize));
    pick(
        cx,
        window,
        &format!("{}（{}）", Role::A.code(), Role::A.label()),
    );
    let roles = made(cx).roles_of(&first).unwrap();
    assert!(roles.contains(Role::A), "{roles:?}");

    click(cx, window, "schedule-assignees");
    pick(cx, window, "r8tm4pzu");
    assert_eq!(made(cx).assignee_ids, vec![first.clone()]);

    click(cx, window, "schedule-links");
    pick(cx, window, "x7rb2mtd");
    assert_eq!(
        made(cx).task.linked_workspace_ids,
        Some(vec![other.clone()])
    );
    click(cx, window, "schedule-links");
    pick(cx, window, "ワークスペースの設定（なし）");
    assert_eq!(made(cx).task.linked_workspace_ids, None);

    reveal(cx, window, "dialog", "schedule-subtask-input");
    click(cx, window, "schedule-subtask-input");
    for title in ["吾輩は猫である", "名前はまだ無い"] {
        input(cx, window, title);
        press(cx, window, "enter");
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
    click(cx, window, ("schedule-sub-remove", 0usize));
    assert_eq!(made(cx).task.subtasks, vec!["名前はまだ無い".to_owned()]);

    ui(cx, window, |window, cx| {
        window.scroll(
            "dialog",
            gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(4000.))),
            cx,
        )
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    click(cx, window, "schedule-add");
    cx.run_until_parked();
    assert_eq!(schedules_in(cx, Some(&workspace)).len(), 2);
    reveal(cx, window, "dialog", ("schedule", 0usize));
    reveal(cx, window, "dialog", ("schedule", 1usize));
}

#[gpui_kit::test]
fn the_reply_menu_copies_the_reply_and_the_message_menu_starts_an_edit(cx: &mut TestAppContext) {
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
    let pick = |cx: &mut TestAppContext, label: &str| pick(cx, window, label);

    right_click(cx, ("ai-assistant", 1));
    pick(cx, "回答をコピー");
    assert_eq!(
        cx.update(|cx| cx.read_from_clipboard().and_then(|i| i.text()))
            .as_deref(),
        Some("名前はまだ無い")
    );

    right_click(cx, ("ai-user", 0));
    pick(cx, "編集");
    assert!(found(cx, window, ("ai-user-edit", 0usize)));
    press(cx, window, "escape");
    assert!(!found(cx, window, ("ai-user-edit", 0usize)));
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
    let (world, window, _view, _pane) = chat(cx, "k");
    world.fail("529 overloaded");
    new_task(cx, "吾輩は猫である");
    wait(cx, "名前はまだ無い", |s| {
        !s.busy && !s.runs.is_empty()
    });
    assert!(read(cx, |s| s.runs[0].error.is_some()));
    world.reply(text_reply("見当がつかぬ"));
    click(cx, window, ("ai-failed-retry", 0usize));
    wait(cx, "どこで生れたか", |s| {
        !s.busy && s.runs.len() == 2
    });
    assert_eq!(read(cx, |s| s.runs[1].error.clone()), None);
    assert!(!found(cx, window, ("ai-failed", 0usize)));
}

#[gpui_kit::test]
fn the_agent_chip_menu_copies_the_resume_command_and_the_talk_menu_copies_the_reply(
    cx: &mut TestAppContext,
) {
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
    let pick = |cx: &mut TestAppContext, label: &str| pick(cx, window, label);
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
    click(cx, window, "ai-settings-toggle");
    click(cx, window, "ai-pick-model");
    let mut rows = 0;
    ui(cx, window, |window, _| {
        rows = (0..20usize)
            .filter(|ix| window.try_find(("ai-pick-row", *ix)).is_some())
            .count();
    });
    assert!(rows >= 2, "{rows}");
    press(cx, window, "down");
    press(cx, window, "enter");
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
    open_section(
        cx,
        window,
        &view,
        malakt_mahoz::state::CustomizeSection::AiSkills,
    );
    click(cx, window, "ai-skill-add");
    cx.run_until_parked();
    let id = skills_in(cx, None)[0].id.clone();
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store
                .update_ai_skill(
                    &id,
                    &malakt_core::skills::SkillPatch {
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
    click(cx, window, ("ai-skill-fold", 0usize));
    let rule = skills_in(cx, None).remove(0);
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
    let world = start_keyed(cx, store, "sk-ant-1");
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
    click(cx, window, ("chats-pane-row", row(&helper_older)));
    assert_eq!(
        cx.update(|cx| held_pane.read(cx).pane_chat(cx)),
        helper_older
    );
    assert_eq!(cx.update(|cx| panes.read(cx).layout.focus()), held);
    assert_eq!(read(cx, |s| s.chat_id().to_owned()), newer);

    cx.update(|cx| panes.update(cx, |p, cx| p.focus_pane(list, cx)));
    click(cx, window, ("chats-pane-row", row(&older)));
    assert_eq!(read(cx, |s| s.chat_id().to_owned()), older);
    let primary = cx.update(|cx| panes.read(cx).primary);
    assert_eq!(cx.update(|cx| panes.read(cx).layout.focus()), primary);

    let before = cx
        .update(|cx| db::shared(cx).read(cx).store.ai_bots().unwrap())
        .len();
    cx.update(|cx| panes.update(cx, |p, cx| p.focus_pane(list, cx)));
    click(cx, window, "chats-pane-add-bot");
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
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
    let (window, view) = open(cx, wide());
    *world.github.lock().unwrap() = "; exit 1".into();
    let task = new_task(cx, "https://github.com/q7xk2mvp/r/pull/7");
    wait(cx, "吾輩は猫である", |s| {
        !s.busy && !s.arrange_notes.is_empty()
    });
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_panel(&task, window, cx))
    });
    assert!(visible(cx, window, "ai-note"));
    world.github.lock().unwrap().clear();
    world.tool(
        "t1",
        "update_task",
        json!({"id": task, "title": "名前はまだ無い"}),
    );
    world.reply(text_reply("どこで生れたか"));
    click(cx, window, "ai-note-retry");
    wait(cx, "とんと見当がつかぬ", |s| {
        !s.busy && s.arrange_notes.is_empty()
    });
    assert_eq!(all_tasks(cx)[0].title, "名前はまだ無い");
    assert!(!found(cx, window, "ai-note"));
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
    assert_eq!(read(cx, |s| s.shell_place), ShellPlace::Closed);
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.reveal_shell(window, cx))
    });
    assert_eq!(read(cx, |s| s.shell_place), ShellPlace::Docked);
    assert!(visible(cx, window, "ai-shell"));
}

#[gpui_kit::test]
fn the_bots_window_splits_and_opens_settings_and_bots_by_key(cx: &mut TestAppContext) {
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

    click(cx, window, "pane-split");
    assert_eq!(cx.update(|cx| panes.read(cx).layout.panes().len()), 2);

    ui(cx, window, |window, cx| {
        let focus = view.read(cx).focus.clone();
        window.focus(&focus, cx);
    });
    cx.simulate_keystrokes(window, "secondary-,");
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Appearance));
    press(cx, window, "escape");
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
    click(cx, window, ("ai-parallel", 0usize));
    assert!(read(cx, |s| s.parallel.is_empty()));
    assert_eq!(read(cx, |s| s.chat_id().to_owned()), chat);
}

fn texts_in(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    id: impl Into<gpui_kit::ElementId>,
) -> Vec<String> {
    let id = id.into();
    let mut found = Vec::new();
    ui(cx, window, |window, _| {
        found = gpui_kit::base::test_support::texts(window)
            .into_iter()
            .filter(|t| t.visible() && t.path().contains(&id))
            .map(|t| t.text().to_owned())
            .collect();
    });
    found
}

fn height_of(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    id: impl Into<gpui_kit::ElementId>,
) -> gpui_kit::Pixels {
    let mut height = gpui_kit::px(0.);
    ui(cx, window, |window, _| {
        height = window.find(id).bounds().size.height
    });
    height
}

#[gpui_kit::test]
fn a_failed_parallel_chat_says_why_on_its_row(cx: &mut TestAppContext) {
    let (world, window, pane) = busy_chat(cx);
    world.route("CONTINUE");
    say(cx, window, &pane, "吾輩は猫である");
    wait(cx, "名前はまだ無い", |s| s.queued.len() == 1);
    let ix = user_at(cx, "吾輩は猫である").unwrap();
    let origin = read(cx, |s| s.chat_id().to_owned());
    world.fail("どこで生れたか\nq7xk2mvp");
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
    let row = texts_in(cx, window, ("ai-parallel-reason", 0usize));
    assert_eq!(row.len(), 2, "{row:?}");
    assert!(row[0].starts_with("並列: "), "{row:?}");
    assert_eq!(row[1], "どこで生れたか");
}

#[gpui_kit::test]
fn a_long_failure_detail_scrolls_inside_its_round_frame(cx: &mut TestAppContext) {
    let (world, window, _view, _pane) = chat(cx, "k");
    world.fail("名前はまだ無い");
    new_task(cx, "吾輩は猫である");
    wait(cx, "名前はまだ無い", |s| {
        !s.busy && !s.runs.is_empty()
    });
    let (shared, detail) = (session(cx), ("ai-failed-detail", 0usize));
    let set = |cx: &mut TestAppContext, lines: usize| {
        cx.update(|cx| {
            shared.update(cx, |s, cx| {
                s.runs[0].detail = vec!["q7xk2mvp"; lines].join("\n").into();
                cx.notify();
            })
        });
        cx.run_until_parked();
    };
    click(cx, window, ("ai-failed", 0usize));
    set(cx, 60);
    let tall = height_of(cx, window, detail);
    set(cx, 120);
    assert_eq!(height_of(cx, window, detail), tall);
    ui(cx, window, |window, cx| {
        window.scroll(detail, ScrollDelta::Pixels(point(px(0.), px(-150.))), cx);
    });
    round_corners_show_what_is_around(cx, window, "ai-failed-detail");
}

#[gpui_kit::test]
fn a_long_reason_wraps_and_shows_only_its_first_line(cx: &mut TestAppContext) {
    let (world, window, _view, _pane) = chat(cx, "k");
    world.fail("名前はまだ無い");
    new_task(cx, "吾輩は猫である");
    wait(cx, "名前はまだ無い", |s| {
        !s.busy && !s.runs.is_empty()
    });
    let set = |cx: &mut TestAppContext, error: String| {
        let shared = session(cx);
        cx.update(|cx| {
            shared.update(cx, |s, cx| {
                s.runs[0].error = Some(error.into());
                cx.notify();
            })
        });
        cx.run_until_parked();
    };
    let row = ("ai-failed-reason", 0usize);
    set(cx, "名前はまだ無い".into());
    let short = height_of(cx, window, row);
    set(cx, "名前はまだ無い\nq7xk2mvp".into());
    assert_eq!(height_of(cx, window, row), short);
    assert_eq!(texts_in(cx, window, row)[1], "名前はまだ無い");
    set(cx, "吾輩は猫である。名前はまだ無い。".repeat(6));
    assert!(height_of(cx, window, row) > short);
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
        let slept = sleep_and_measure(Duration::from_millis(5));
        let passed = (slept * 20).clamp(Duration::from_millis(100), Duration::from_millis(500));
        cx.executor().advance_clock(passed);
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
    let (world, window, _view, pane) = chat(cx, "k");
    sh_terminals(cx);
    let bot = {
        let session = session(cx);
        cx.update(|cx| session.read(cx).current_bot(cx).unwrap().name)
    };

    world.tool(
        "t1",
        "terminal",
        json!({"action": "open", "name": "q7xk2mvp", "group": "m3vd8wpa"}),
    );
    world.reply(text_reply("吾輩は猫である。"));
    say(cx, window, &pane, "名前はまだ無い");
    wait_ticking(cx, "どこで生れたか", |s| s.pending.is_some());
    assert_eq!(
        read(cx, |s| s.pending.as_ref().map(|p| p.text.to_string())).as_deref(),
        Some("ターミナルを開きます。")
    );
    click(cx, window, "ai-allow-always");
    wait_ticking(cx, "とんと見当がつかぬ", |s| !s.busy);
    let tabs = terminal_tabs(cx);
    assert_eq!(tabs.len(), 1);
    let (id, label, by_bot, lent) = tabs[0].clone();
    assert_eq!(label, format!("q7xk2mvp（{bot}#1）"));
    assert!(by_bot && !lent);
    assert_eq!(read(cx, |s| s.shell_place), ShellPlace::Closed);
    let opened: Value = serde_json::from_str(&tool_results(&world)[0].0).unwrap();
    assert_eq!(opened["id"], json!(id));
    assert_eq!(opened["opened_by"], json!("bot"));
    let grouped = cx.update(|cx| {
        let terms = malakt_mahoz::term::shared(cx).read(cx);
        terms.group_of(id).map(|g| (g.name.clone(), g.tabs.clone()))
    });
    assert_eq!(grouped, Some(("m3vd8wpa".to_owned(), vec![id])));

    let at = read(cx, |s| {
        s.items
            .iter()
            .position(|item| matches!(item, Item::Tool { .. }))
            .expect("ツールの行がある")
    });
    click(cx, window, ("ai-tools-shell", at));
    assert_eq!(read(cx, |s| s.shell_place), ShellPlace::Docked);
    let shown = cx.update(|cx| {
        let terms = malakt_mahoz::term::shared(cx).read(cx);
        (terms.ai_shown, terms.active)
    });
    assert_eq!(shown, (false, Some(id)));

    world.tool(
        "t2",
        "terminal",
        json!({"action": "send", "id": id, "text": "cat"}),
    );
    world.tool(
        "t3",
        "terminal",
        json!({"action": "send", "id": id, "text": "h3nd8wzr", "keys": ["ctrl+d"]}),
    );
    world.tool(
        "t4",
        "terminal",
        json!({"action": "send", "id": id, "text": "echo code-$?", "enter": false, "keys": ["enter"]}),
    );
    world.reply(text_reply("吾輩は猫である。"));
    say(cx, window, &pane, "名前はまだ無い");
    wait_ticking(cx, "とんと見当がつかぬ", |s| !s.busy);
    assert!(read(cx, |s| s.pending.is_none()));
    wait_terminal(cx, id, "code-0");
    let text = terminal_text(cx, id);
    assert_eq!(text.matches("h3nd8wzr").count(), 2, "{text}");

    world.tool(
        "t5",
        "terminal",
        json!({"action": "read", "id": id, "lines": 2}),
    );
    world.tool("t6", "terminal", json!({"action": "close", "id": id}));
    world.tool("t7", "terminal", json!({"action": "list"}));
    world.reply(text_reply("吾輩は猫である。"));
    say(cx, window, &pane, "名前はまだ無い");
    wait_ticking(cx, "とんと見当がつかぬ", |s| !s.busy);
    let results = tool_results(&world);
    let read_back: Value = serde_json::from_str(&results[0].0).unwrap();
    let screen = read_back["screen"].as_str().unwrap();
    assert!(screen.contains("code-0"), "{screen}");
    assert!(!screen.contains("h3nd8wzr"), "{screen}");
    assert_eq!(
        results[1].0,
        json!({"closed": id, "name": label}).to_string()
    );
    assert_eq!(results[2].0, json!({"terminals": []}).to_string());
    assert!(terminal_tabs(cx).is_empty());
    assert!(cx.update(|cx| malakt_mahoz::term::shared(cx).read(cx).groups.is_empty()));
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_repeat_and_a_routine_send_the_rules_and_tools_of_a_chat_and_open_terminals(
    cx: &mut TestAppContext,
) {
    use malakt_core::repeat::Rule;
    let mut store = Store::open_in_memory().unwrap();
    store
        .create_ai_skill(None, "q7xk2mvp", "吾輩は猫である")
        .unwrap();
    let workspace = store.create_workspace(None, "h3nd8wzr").unwrap().id;
    store
        .create_ai_skill(Some(&workspace), "v9pt4cja", "名前はまだ無い")
        .unwrap();
    let routine = store
        .create_routine(Some(&workspace), None, "r5kq8wme", None, "2099-01-05 08:00")
        .unwrap();
    store
        .update_routine(
            &routine.id,
            &malakt_core::routine::RoutinePatch {
                prompt: Some("どこで生れたか".into()),
                ..Default::default()
            },
            "2099-01-05 08:00",
        )
        .unwrap();
    let (world, window, _view, pane) = chat_with(cx, store, "k");
    sh_terminals(cx);
    let shared = session(cx);

    world.reply(text_reply("吾輩は猫である。"));
    say(cx, window, &pane, "名前はまだ無い");
    wait_ticking(cx, "どこで生れたか", |s| !s.busy);

    world.tool(
        "t1",
        "terminal",
        json!({"action": "open", "name": "m4zq7tbe"}),
    );
    world.reply(text_reply("吾輩は猫である。"));
    cx.update(|cx| shared.update(cx, |s, cx| s.set_arrange(false, cx)));
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let task = db
                .store
                .create_task(Some(&workspace), &TaskDraft::titled("いた事だけは記"))
                .unwrap()
                .id;
            db.store
                .set_repeat(&task, Some(&Rule::weekly("2099-11-30")), "2099-11-27 12:00")
                .unwrap();
            db.store
                .set_repeat_ai(&task, "とんと見当がつかぬ", "2099-11-27 12:00")
                .unwrap();
            assert!(db.sweep_repeats("2099-12-07 00:00"));
            cx.notify();
        })
    });
    wait_ticking(cx, "何でも薄暗い", |s| {
        s.runs.iter().any(|r| r.kind == RunKind::Repeat)
    });
    assert_eq!(read(cx, |s| s.runs.last().unwrap().error.clone()), None);

    world.tool(
        "t2",
        "terminal",
        json!({"action": "open", "name": "k8wd3nfx"}),
    );
    world.reply(text_reply("吾輩は猫である。"));
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| db.store.run_routine_now(&routine.id).unwrap())
    });
    let started = shared.update(cx, |s, cx| s.run_routines("2099-01-05 08:01", cx));
    assert_eq!(started, 1);
    wait_ticking(cx, "じめじめした所", |s| {
        s.parallel.len() == 1 && s.parallel.iter().all(|p| p.done)
    });
    assert!(read(cx, |s| s.pending.is_none()));

    let sent = world.sent();
    assert_eq!(sent.len(), 5);
    let tools = |body: &Value| body["tools"].to_string();
    let chat = &sent[0].2;
    assert!(chat["system"].to_string().contains("- q7xk2mvp（ID: "));
    assert!(tools(chat).contains("\"name\":\"delegate\""));
    for ix in [1, 3] {
        let body = &sent[ix].2;
        assert_eq!(body["system"], chat["system"], "{ix}");
        assert_eq!(tools(body), tools(chat), "{ix}");
        let asked = body["messages"][0]["content"][0]["text"].as_str().unwrap();
        assert!(asked.contains("- v9pt4cja（ID: "), "{asked}");
        assert!(asked.contains("ユーザーが決めたスキルに従って"), "{asked}");
    }
    for ix in [2, 4] {
        let ran = &sent[ix].2["messages"].as_array().unwrap().last().unwrap()["content"][0];
        assert_ne!(ran["is_error"], true, "{ran}");
        assert!(
            ran["content"]
                .as_str()
                .unwrap()
                .contains("\"opened_by\":\"bot\""),
            "{ran}"
        );
    }
    let tabs = terminal_tabs(cx);
    assert_eq!(tabs.len(), 2);
    assert!(tabs.iter().all(|(_, _, by_bot, lent)| *by_bot && !lent));
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_terminal_the_user_opened_is_used_only_after_the_user_lends_it(cx: &mut TestAppContext) {
    let (world, window, _view, pane) = chat(cx, "k");
    sh_terminals(cx);
    let id = cx
        .update(|cx| {
            malakt_mahoz::term::shared(cx).update(cx, |terms, cx| terms.open(Some("sh"), None, cx))
        })
        .expect("ターミナルを開く");
    cx.update(|cx| ai::shared(cx).update(cx, |s, _| s.auto_run = true));
    let send =
        json!({"action": "send", "id": id, "text": "echo lent-$((3+4))", "explain": "q7xk2mvp"});

    world.tool("t1", "terminal", send.clone());
    world.reply(text_reply("吾輩は猫である。"));
    say(cx, window, &pane, "名前はまだ無い");
    wait_ticking(cx, "どこで生れたか", |s| s.pending.is_some());
    let text = read(cx, |s| s.pending.as_ref().map(|p| p.text.to_string())).unwrap();
    assert!(
        text.starts_with("q7xk2mvp")
            && text.contains("「sh」")
            && text.ends_with("echo lent-$((3+4))"),
        "{text}"
    );
    click(cx, window, "ai-deny");
    wait_ticking(cx, "とんと見当がつかぬ", |s| !s.busy);
    assert_eq!(terminal_tabs(cx), [(id, "sh".to_owned(), false, false)]);
    assert!(!terminal_text(cx, id).contains("lent-7"));

    world.tool("t2", "terminal", send.clone());
    world.reply(text_reply("吾輩は猫である。"));
    say(cx, window, &pane, "名前はまだ無い");
    wait_ticking(cx, "どこで生れたか", |s| s.pending.is_some());
    click(cx, window, "ai-allow");
    wait_ticking(cx, "とんと見当がつかぬ", |s| !s.busy);
    assert_eq!(terminal_tabs(cx), [(id, "sh".to_owned(), false, true)]);
    wait_terminal(cx, id, "lent-7");

    world.tool(
        "t3",
        "terminal",
        json!({"action": "send", "id": id, "text": "echo again-$((4+4))"}),
    );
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
    let (world, window, _view, pane) = chat(cx, "k");
    sh_terminals(cx);
    cx.update(|cx| ai::shared(cx).update(cx, |s, _| s.auto_run = true));
    for (call, name) in [("t1", "q7xk2mvp"), ("t2", "h3nd8wzr")] {
        world.tool(call, "terminal", json!({"action": "open", "name": name}));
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
        click(cx, window, ("ai-tools-shell", at));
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
    let (world, window, _view, pane) = chat(cx, "k");
    sh_terminals(cx);
    cx.update(|cx| ai::shared(cx).update(cx, |s, _| s.auto_run = true));
    let bin = world.files.path().join("q7xk2mvp");
    std::fs::create_dir(&bin).unwrap();
    let work = world.files.path().join("h3nd8wzr");
    std::fs::create_dir(&work).unwrap();
    let seen = "0b9e8d7c-6a5f-4e3d-9c2b-1a0f9e8d7c6b";
    for (name, body) in [
        ("claude", "echo \"got-$1\"; echo \"id-$2-end\"".to_owned()),
        ("codex", format!("echo \"run codex resume {seen}\"")),
    ] {
        let path = bin.join(name);
        executable::write(&path, format!("#!/bin/sh\n{body}\n"));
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
        world.tool(call, "terminal", args);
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
    wait_terminal(cx, two, seen);
    ask(cx, "t3", json!({"action": "read", "id": two}));
    let found = runs(cx);
    assert_eq!(found.len(), 2);
    assert_eq!(
        (found[1].cli.as_str(), found[1].id.as_str()),
        ("codex", seen)
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_session_told_while_reading_a_terminal_leaves_a_chip_in_its_folder(cx: &mut TestAppContext) {
    let (world, window, _view, pane) = chat(cx, "k");
    sh_terminals(cx);
    cx.update(|cx| ai::shared(cx).update(cx, |s, _| s.auto_run = true));
    let bin = world.files.path().join("q7xk2mvp");
    std::fs::create_dir(&bin).unwrap();
    let work = world.files.path().join("h3nd8wzr");
    std::fs::create_dir(&work).unwrap();
    let told = "7d1f0c52-9a4e-4b6f-8c3d-2e5a6b7c8d90";
    let agy = bin.join("agy");
    executable::write(
        &agy,
        "#!/bin/sh
echo ready-agy
",
    );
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
        world.tool(call, "terminal", args);
        world.reply(text_reply("吾輩は猫である。"));
        say(cx, window, &pane, "名前はまだ無い");
        wait_ticking(cx, "とんと見当がつかぬ", |s| !s.busy);
    };

    let moved = work.join("w8rnp5ke");
    std::fs::create_dir(&moved).unwrap();
    ask(
        cx,
        "t4",
        json!({"action": "open", "dir": work, "command": "cd w8rnp5ke"}),
    );
    let three = terminal_tabs(cx)[0].0;
    ask(
        cx,
        "t4b",
        json!({"action": "send", "id": three, "text": agy}),
    );
    assert!(runs(cx).is_empty());
    wait_terminal(cx, three, "ready-agy");
    let last_screen =
        || serde_json::from_str::<Value>(&tool_results(&world).last().unwrap().0).unwrap();
    world.tool(
        "t4c",
        "terminal",
        json!({"action": "read", "id": three, "lines": 200}),
    );
    ask(cx, "t4d", json!({"action": "read", "id": three}));
    let mut reads: Vec<Value> = tool_results(&world)
        .iter()
        .map(|(read, _)| serde_json::from_str(read).unwrap())
        .collect();
    let again = reads.pop().unwrap();
    let full = reads.pop().unwrap();
    assert!(full["screen"].as_str().unwrap().contains("ready-agy"));
    assert_eq!(
        again["screen_skip"],
        full["screen"].as_str().unwrap().lines().count()
    );
    assert_eq!(again["screen"], "");
    ask(
        cx,
        "t5",
        json!({"action": "read", "id": three, "session": told}),
    );
    assert_eq!(last_screen()["screen"], full["screen"]);
    ask(cx, "t6", json!({"action": "read", "id": three}));
    let found = runs(cx);
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].cli.as_str(), found[0].id.as_str()), ("agy", told));
    assert_eq!(
        std::fs::canonicalize(&found[0].dir).unwrap(),
        std::fs::canonicalize(&moved).unwrap()
    );
    let at = read(cx, |s| {
        s.items
            .iter()
            .position(|item| matches!(item, Item::Agent(run) if run.id == told))
            .unwrap()
    });
    assert!(visible(cx, window, ("ai-agent", at)));
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_closed_agent_talk_is_resumed_and_an_open_one_is_never_opened_twice(cx: &mut TestAppContext) {
    let (world, window, _view, pane) = chat(cx, "k");
    sh_terminals(cx);
    cx.update(|cx| ai::shared(cx).update(cx, |s, _| s.auto_run = true));
    let bin = world.files.path().join("q7xk2mvp");
    std::fs::create_dir(&bin).unwrap();
    let work = world.files.path().join("h3nd8wzr");
    std::fs::create_dir(&work).unwrap();
    let claude = bin.join("claude");
    executable::write(&claude, "#!/bin/sh\necho ready-q7xk\nread x\n");
    let ask = |cx: &mut TestAppContext, call: &str, tool: &str, args: serde_json::Value| {
        world.tool(call, tool, args);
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
fn an_agent_talk_is_closed_once_its_cli_is_left_and_the_next_launch_is_its_own(
    cx: &mut TestAppContext,
) {
    let (world, window, _view, pane) = chat(cx, "k");
    sh_terminals(cx);
    cx.update(|cx| ai::shared(cx).update(cx, |s, _| s.auto_run = true));
    let claude = world.files.path().join("claude");
    executable::write(
        &claude,
        "#!/bin/sh\necho ready-q7xk\nread x\necho \"bye-$x\"\n",
    );
    let ask = |cx: &mut TestAppContext, call: &str, args: serde_json::Value| {
        world.tool(call, "terminal", args);
        world.reply(text_reply("吾輩は猫である。"));
        say(cx, window, &pane, "名前はまだ無い");
        wait_ticking(cx, "とんと見当がつかぬ", |s| !s.busy);
    };
    let note = |cx: &mut TestAppContext| {
        let runs = read(cx, |s| s.agent_runs());
        cx.update(|cx| malakt_mahoz::term::bot::ai_note(&runs, cx).unwrap())
    };

    ask(cx, "t1", json!({"action": "open", "command": claude}));
    let id = terminal_tabs(cx)[0].0;
    let opened = format!("ターミナル {id} で開いている");
    assert!(note(cx).contains(&opened));
    ask(
        cx,
        "t2",
        json!({"action": "send", "id": id, "text": "h3nd"}),
    );
    wait_terminal(cx, id, "bye-h3nd");
    assert!(!note(cx).contains(&opened));

    ask(
        cx,
        "t3",
        json!({"action": "send", "id": id, "text": claude}),
    );
    let runs = read(cx, |s| s.agent_runs());
    assert_eq!(runs.len(), 2);
    assert_ne!(runs[0].id, runs[1].id);
    assert!(note(cx).contains(&opened));
}

#[cfg(unix)]
#[gpui_kit::test]
fn arrow_keys_and_enter_reach_a_program_that_reads_single_keys(cx: &mut TestAppContext) {
    let (world, window, _view, pane) = chat(cx, "k");
    sh_terminals(cx);
    cx.update(|cx| ai::shared(cx).update(cx, |s, _| s.auto_run = true));
    let script = world.files.path().join("q7xk2mvp.sh");
    std::fs::write(
        &script,
        "stty raw -echo\nprintf 'ready-%s' q7xk\nk=$(dd bs=1 count=4 2>/dev/null | od -An -tx1 | tr -d '[:space:]')\nstty sane\necho \"got-$k-end\"\n",
    )
    .unwrap();

    world.tool(
        "t1",
        "terminal",
        json!({"action": "open", "command": format!("sh {}", script.display())}),
    );
    world.reply(text_reply("吾輩は猫である。"));
    say(cx, window, &pane, "名前はまだ無い");
    wait_ticking(cx, "とんと見当がつかぬ", |s| !s.busy);
    let id = terminal_tabs(cx)[0].0;
    wait_terminal(cx, id, "ready-q7xk");

    world.tool(
        "t2",
        "terminal",
        json!({"action": "send", "id": id, "keys": ["down", "enter"]}),
    );
    world.reply(text_reply("吾輩は猫である。"));
    say(cx, window, &pane, "名前はまだ無い");
    wait_ticking(cx, "とんと見当がつかぬ", |s| !s.busy);
    wait_terminal(cx, id, "got-1b5b420d-end");
}

fn allow_the_delete(cx: &mut TestAppContext) {
    wait(cx, "とんと見当がつかぬ", |s| s.pending.is_some());
    let asked = read(cx, |s| s.pending.as_ref().unwrap().text.to_string());
    assert!(asked.contains("delete_task"), "{asked}");
    let session = session(cx);
    cx.update(|cx| session.update(cx, |s, cx| s.answer(ai::Decision::Allow, cx)));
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
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
    catch_rule(cx, "^r4tn$", "吾輩は猫である");
    world.tool("t1", "create_task", json!({"title": "名前はまだ無い"}));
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
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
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
fn a_caught_run_asks_only_before_work_outside_the_rule(cx: &mut TestAppContext) {
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
    let arrange = session(cx);
    cx.update(|cx| arrange.update(cx, |s, cx| s.set_arrange(false, cx)));
    let task = new_task(cx, "名前はまだ無い");
    catch_rule(cx, "", "");
    world.tool("t1", "delete_task", json!({"id": task}));
    world.tool("t2", "run_shell", json!({"command": "echo never"}));
    world.reply(text_reply("削除しました。"));
    hear(cx, "r4tn", "w8dz", "c6ni");
    allow_the_delete(cx);
    wait(
        cx,
        "どこで生れたかとんと見当がつかぬ",
        |s| s.runs.iter().any(|r| r.kind == RunKind::Catch),
    );
    assert!(all_tasks(cx).is_empty());
    assert!(read(cx, |s| s.pending.is_none()));
    let sent = world.sent();
    let first = sent[0].2["messages"][0]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        first.contains(&format!("指示: {}", malakt_core::catch::DEFAULT_PROMPT)),
        "{first}"
    );
    let ran = &sent[2].2["messages"].as_array().unwrap().last().unwrap()["content"][0];
    assert_ne!(ran["is_error"], true, "{ran}");
    assert!(ran["content"].as_str().unwrap().contains("never"), "{ran}");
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
    assert!(
        error.contains(&ai::NoKey::Notice.text(Provider::Claude)),
        "{error}"
    );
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
    let saved = store(cx, |s| s.setting(malakt_core::catch::OS_SETTING).unwrap());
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
    let saved = store(cx, |s| s.setting(malakt_core::catch::OS_SETTING).unwrap());
    assert_eq!(saved, None);
}

#[gpui_kit::test]
fn os_notifications_start_again_after_the_app_opens_again(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    store
        .set_setting(malakt_core::catch::OS_SETTING, Some("1"))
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
    assert!(cx.update(|cx| catcher.read(cx).os));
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
fn every_notification_is_listed_newest_first(cx: &mut TestAppContext) {
    start(cx);
    for i in 0..22 {
        hear(cx, "r4tn", &format!("w8dz{i}"), "c6ni");
    }
    let recent = catch_recent(cx);
    assert_eq!(recent.len(), 22);
    assert_eq!(recent[0].caught.title, "w8dz21");
    assert_eq!(recent[21].caught.title, "w8dz0");
    hear(cx, "r4tn", "", "");
    let after = catch_recent(cx).len();
    assert_eq!(after, 22);
}

fn catch_rules(cx: &mut TestAppContext) -> Vec<malakt_core::catch::CatchRule> {
    cx.update(|cx| db::shared(cx).read(cx).store.catch_rules().unwrap())
}

fn open_catch_settings(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<MainView>) {
    let (window, view) = open(cx, wide());
    open_section(
        cx,
        window,
        &view,
        malakt_mahoz::state::CustomizeSection::AiCatch,
    );
    (window, view)
}

#[gpui_kit::test]
fn a_notification_rule_is_added_and_written_in_the_settings(cx: &mut TestAppContext) {
    let _world = start(cx);
    let (window, view) = open_catch_settings(cx);
    ui(cx, window, |window, _| window.activate_window());
    click(cx, window, "catch-add");
    let made = catch_rules(cx);
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].name, malakt_core::catch::NEW_NAME);
    input(cx, window, "q7xk2mvp");
    click(cx, window, "catch-app");
    input(cx, window, "^r4tn$");
    click(cx, window, "catch-text");
    input(cx, window, "w8dz");
    click(cx, window, "catch-skip");
    input(cx, window, "x5gt");
    click(cx, window, "catch-prompt");
    input(cx, window, "吾輩は猫である");
    click(cx, window, ("catch-fold", 0usize));
    let rule = catch_rules(cx).remove(0);
    assert_eq!(rule.name, "q7xk2mvp");
    assert_eq!(rule.app, "^r4tn$");
    assert_eq!(rule.text, "w8dz");
    assert_eq!(rule.skip, "x5gt");
    assert_eq!(rule.prompt, "吾輩は猫である");
    assert!(ui_find(cx, window, "catch-app").is_none());

    click(cx, window, ("catch-fold", 0usize));
    click(cx, window, "catch-text");
    ui(cx, window, |window, cx| window.input("(", cx));
    click(cx, window, ("catch-fold", 0usize));
    assert_eq!(catch_rules(cx)[0].text, "w8dz");
    assert!(ui_find(cx, window, "catch-error").is_some());

    click(cx, window, ("catch-fold", 0usize));
    click(cx, window, "catch-skip");
    input(cx, window, "g7hu");
    press(cx, window, "escape");
    assert_eq!(catch_rules(cx)[0].skip, "x5gt");
    assert!(ui_find(cx, window, "catch-skip").is_none());
    cx.update(|cx| assert_eq!(view.read(cx).modal, malakt_mahoz::state::Modal::Appearance));

    click(cx, window, ("catch-state", 0usize));
    pick(cx, window, "停止");
    assert!(!catch_rules(cx)[0].enabled);

    ui(cx, window, |window, cx| window.hover(("catch", 0usize), cx));
    click(cx, window, ("catch-delete", 0usize));
    assert!(catch_rules(cx).is_empty());
}

#[gpui_kit::test]
fn the_recent_notifications_list_opens_after_a_rule_list_was_closed(cx: &mut TestAppContext) {
    use malakt_mahoz::ai_settings::AiRow;
    let _world = start(cx);
    hear(cx, "r4tn.q7xk", "w8dz", "c6ni");
    let (window, view) = open(cx, wide());
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.set_settings_arrange(malakt_core::prefs::Arrange::Rows, cx)
        })
    });
    open_section(
        cx,
        window,
        &view,
        malakt_mahoz::state::CustomizeSection::AiCatch,
    );
    click(cx, window, ("settings-list", AiRow::CatchRules as usize));
    click(cx, window, "catch-add");
    ui(cx, window, |window, cx| {
        window.within("dialog-list").click("dialog-close", cx)
    });
    click(cx, window, ("settings-list", AiRow::CatchRecent as usize));
    assert!(ui_find(cx, window, "catch-recent").is_some());
    assert!(ui_find(cx, window, "catch-add").is_none());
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
    click(cx, window, ("catch-recent-add", 0usize));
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
    click(cx, window, "catch-os");
    assert_eq!(catch_state(cx), malakt_mahoz::catch::State::Listening);
    assert_eq!(*fake.started.lock().unwrap(), 1);
    click(cx, window, "catch-os");
    assert_eq!(catch_state(cx), malakt_mahoz::catch::State::Off);
}

#[gpui_kit::test]
fn a_chat_compacted_on_request_stays_compacted_when_opened_again(cx: &mut TestAppContext) {
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
    let shared = session(cx);
    for said in ["吾輩は猫", "名前はまだ無い"] {
        world.reply(text_reply("はい"));
        cx.update(|cx| shared.update(cx, |s, cx| s.send(said, String::new(), cx)));
        wait(cx, "名前はまだ無い", |s| !s.busy);
    }
    world.tool("c1", "compact_context", json!({}));
    world.reply(text_reply("詰めました"));
    cx.update(|cx| shared.update(cx, |s, cx| s.send("どこで生れたか", String::new(), cx)));
    wait(cx, "とんと見当がつかぬ", |s| !s.busy);
    let chat = read(cx, |s| s.chat_id().to_owned());
    cx.update(|cx| shared.update(cx, |s, cx| s.clear(cx)));
    cx.run_until_parked();
    shared.update(cx, |s, cx| s.open_chat(&chat, cx));
    cx.run_until_parked();
    world.reply(text_reply("はい"));
    cx.update(|cx| shared.update(cx, |s, cx| s.send("何でも薄暗い", String::new(), cx)));
    wait(cx, "じめじめした所", |s| !s.busy);
    let sent = world.sent();
    assert_eq!(sent.len(), 5);
    let note = malakt_ai::tools::CONTEXT_NOTE_HEAD;
    assert!(!sent[0].2["messages"].to_string().contains(note));
    assert!(sent[1].2["messages"][2].to_string().contains(note));
    let first = |n: usize| sent[n].2["messages"][0]["content"][0]["text"].to_string();
    assert!(first(3).contains("会話が長いので"), "{}", first(3));
    assert_eq!(first(4), first(3));
    assert_eq!(read(cx, |s| s.pool_turns().len()), 10);
}

#[gpui_kit::test]
fn a_task_from_before_a_compaction_is_fixed_and_the_talk_stays_when_reopened(
    cx: &mut TestAppContext,
) {
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
    let shared = session(cx);
    world.tool(
        "t0",
        "create_task",
        json!({"title": "獰悪な種族", "due": "2099-12-01"}),
    );
    world.reply(text_reply("一番獰悪な種族であった"));
    cx.update(|cx| shared.update(cx, |s, cx| s.send("書生という人間中で", String::new(), cx)));
    wait(cx, "書生という人間中で", |s| !s.busy);
    let task = all_tasks(cx)[0].id.clone();
    for said in ["吾輩は猫", "名前はまだ無い", "どこで生れたか"] {
        world.reply(text_reply("ニャーニャー泣いていた"));
        cx.update(|cx| shared.update(cx, |s, cx| s.send(said, String::new(), cx)));
        wait(cx, said, |s| !s.busy);
    }
    world.tool("c1", "compact_context", json!({}));
    world.reply(text_reply("一番獰悪な種族であった"));
    cx.update(|cx| shared.update(cx, |s, cx| s.send("とんと見当がつかぬ", String::new(), cx)));
    wait(cx, "とんと見当がつかぬ", |s| !s.busy);

    world.tool(
        "u1",
        "update_task",
        json!({"id": task, "due": "2099-12-05"}),
    );
    world.reply(text_reply("その当時は何という考もなかった"));
    cx.update(|cx| {
        shared.update(cx, |s, cx| {
            s.send("しかもあとで聞くとそれは", String::new(), cx)
        })
    });
    wait(cx, "その当時", |s| !s.busy);

    let tasks = all_tasks(cx);
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].due.as_deref(), Some("2099-12-05"));
    let sent = world.sent();
    let summary = sent
        .iter()
        .position(|s| {
            s.2["messages"][0]["content"][0]["text"]
                .to_string()
                .contains("会話が長いので")
        })
        .expect("the summary is sent after compacting");
    assert!(sent[summary + 1..].iter().any(|s| s.2["messages"]
        .to_string()
        .contains("しかもあとで聞くとそれは")));

    let chat = read(cx, |s| s.chat_id().to_owned());
    cx.update(|cx| shared.update(cx, |s, cx| s.clear(cx)));
    cx.run_until_parked();
    shared.update(cx, |s, cx| s.open_chat(&chat, cx));
    cx.run_until_parked();
    let items = read(cx, |s| s.items.clone());
    assert!(items.contains(&Item::User("書生という人間中で".into())));
    assert!(items.contains(&Item::User("どこで生れたか".into())));
    assert!(items.contains(&Item::Assistant("その当時は何という考もなかった".into())));
}

#[gpui_kit::test]
fn a_task_added_while_a_reply_is_cut_off_is_listed_once_and_the_next_request_sees_it(
    cx: &mut TestAppContext,
) {
    let (world, window, view, pane) = chat(cx, "k");
    let session = session(cx);
    world.parts.store(1, Ordering::SeqCst);
    world.reply(text_reply("吾輩は猫である。名前はまだ無い。どこで生れたか"));
    cx.update(|cx| session.update(cx, |s, cx| s.send("書生という人間中で", String::new(), cx)));
    for _ in 0..1000 {
        while cx.executor().tick() {}
        if read(cx, |s| s.streaming.is_some()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(read(cx, |s| s.streaming.clone()).as_deref(), Some("吾輩は"));

    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click("nav-all", cx);
        window.render_frame(cx);
        window.click("quick-add", cx);
        type_text(window, "獰悪な種族", cx);
        strike(window, "enter", cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.update(|cx| assert_eq!(view.read(cx).visible.len(), 1));
    let tasks = all_tasks(cx);
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].title, "獰悪な種族");
    assert!(read(cx, |s| s.busy && s.streaming.is_some()));

    world.parts.store(usize::MAX, Ordering::SeqCst);
    wait(cx, "どこで生れたか", |s| !s.busy);
    assert_eq!(
        read(cx, |s| s.items.last().cloned()),
        Some(Item::Assistant(
            "吾輩は猫である。名前はまだ無い。どこで生れたか".into()
        ))
    );
    assert_eq!(all_tasks(cx).len(), 1);

    world.tool("l1", "list_tasks", json!({"query": "獰悪な種族"}));
    world.reply(text_reply("その当時は何という考もなかった"));
    say(cx, window, &pane, "しかしその当時");
    wait(cx, "その当時は", |s| !s.busy && s.items.len() >= 5);
    let sent = world.sent();
    let last = sent.last().unwrap().2["messages"].to_string();
    assert!(last.contains("獰悪な種族"), "{last}");
    assert_eq!(all_tasks(cx).len(), 1);
}

#[gpui_kit::test]
fn a_bots_shell_result_is_a_task_comment_and_the_typed_follow_up_stays_in_the_same_shell(
    cx: &mut TestAppContext,
) {
    let (world, window, _view, pane) = chat(cx, "k");
    let task = new_task(cx, "獰悪な種族");
    open_shell(cx, window);
    world.tool(
        "t1",
        "run_shell",
        json!({"command": "echo in-tab", "explain": "q7xk2mvp"}),
    );
    world.reply(text_reply("ていた事だ"));
    say(cx, window, &pane, "吾輩は猫");
    click(cx, window, "ai-allow");
    wait(cx, "ていた事だ", |s| !s.busy);
    assert!(shell_texts(cx).iter().any(|l| l == "in-tab"));

    world.tool(
        "t2",
        "add_comment",
        json!({"task_id": task, "body": "ニャーニャー泣いていた"}),
    );
    world.reply(text_reply("名前はまだ無い"));
    say(cx, window, &pane, "どこで生れたか");
    wait(cx, "名前はまだ無い", |s| !s.busy);
    let comments = store(cx, |s| s.comments(&task).unwrap());
    assert_eq!(comments.len(), 1);
    assert!(comments[0].body.contains("ニャーニャー泣いていた"));

    type_line(cx, window, "echo next");
    let texts = shell_texts(cx);
    assert_eq!(
        &texts[texts.len() - 2..],
        [cmd_line("echo next"), "next".into()]
    );
    assert_eq!(
        read(cx, |s| s
            .shell
            .iter()
            .filter(|l| l.text.as_ref() == "in-tab")
            .count()),
        1
    );
}

#[gpui_kit::test]
fn a_conversation_over_the_window_is_shortened_and_the_pool_keeps_every_word(
    cx: &mut TestAppContext,
) {
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
    let shared = session(cx);
    cx.update(|cx| shared.update(cx, |s, cx| s.set_model("y9fz3wqd", cx)));
    let long = "吾輩は猫である。".repeat(7_500);
    for round in 0..5 {
        world.reply(text_reply("はい"));
        let text = format!("q7xk2mvp{round}\n{long}");
        cx.update(|cx| shared.update(cx, |s, cx| s.send(&text, String::new(), cx)));
        wait(cx, "名前はまだ無い", |s| !s.busy);
    }
    assert_eq!(world.sent().len(), 5);

    world.fail(
        "サーバーがエラーを返しました（400）。prompt is too long: 400000 tokens > 300000 maximum",
    );
    world.tool("p1", "read_context_pool", json!({"query": "q7xk2mvp0"}));
    world.reply(text_reply("どこで生れたか"));
    cx.update(|cx| shared.update(cx, |s, cx| s.send("q7xk2mvp0 の話", String::new(), cx)));
    wait(cx, "とんと見当がつかぬ", |s| !s.busy);

    let sent = world.sent();
    assert_eq!(sent.len(), 8);
    let size = |ix: usize| sent[ix].2["messages"].to_string().chars().count();
    let fifth = sent[4].2["messages"].to_string();
    for round in 0..5 {
        let whole = fifth.contains(&format!("q7xk2mvp{round}\\n{long}"));
        assert_eq!(whole, round >= 3, "{round}");
    }
    assert!(size(6) < size(5), "{} {}", size(6), size(5));
    let first = sent[6].2["messages"][0]["content"].to_string();
    assert!(first.contains("q7xk2mvp0"), "{first}");
    let pool = sent[7].2["messages"].to_string();
    assert!(pool.contains("\\\"n\\\":0"), "{pool}");
    assert!(size(7) - size(6) < 2_000);

    let kept = read(cx, |s| {
        s.pool_turns()
            .iter()
            .filter(|t| matches!(t, Turn::User(text) if text.contains(&long)))
            .count()
    });
    assert_eq!(kept, 5);
    let meter = read(cx, |s| s.context_meter()).unwrap();
    assert!(meter.text().contains(" / 300K "), "{meter:?}");
    let parts: Vec<Part> = meter.parts.iter().map(|(part, _)| *part).collect();
    assert_eq!(
        parts,
        [
            Part::System,
            Part::Skills,
            Part::Tools,
            Part::Index,
            Part::Notes,
            Part::Talk,
            Part::Results
        ],
        "{meter:?}"
    );
    assert!(meter.parts.iter().map(|(_, size)| size).sum::<u64>() <= meter.used);

    let chat = read(cx, |s| s.chat_id().to_owned());
    cx.update(|cx| shared.update(cx, |s, cx| s.clear(cx)));
    cx.run_until_parked();
    assert_eq!(read(cx, |s| s.context_meter()), None);
    shared.update(cx, |s, cx| s.open_chat(&chat, cx));
    cx.run_until_parked();
    assert_eq!(read(cx, |s| s.context_meter()), Some(meter));
    assert_eq!(read(cx, |s| s.pool_turns().len()), 14);
}

#[gpui_kit::test]
fn editing_a_long_message_shows_every_line_in_the_bubble(cx: &mut TestAppContext) {
    let (world, window, _view, pane) = chat(cx, "sk-ant-1");
    ui(cx, window, |window, _| window.activate_window());
    world.reply(text_reply("q7xk2mvp"));
    let long = vec!["名前はまだ無い。"; 30].join("\n");
    say(cx, window, &pane, &long);
    wait(cx, "q7xk2mvp", |s| !s.busy);
    assert_eq!(
        read(cx, |s| s.items[0].clone()),
        Item::User(long.clone().into())
    );
    click(cx, window, ("ai-edit", 0usize));
    for scale in [1., 1.25, 1.5, 2.] {
        cx.simulate_window_scale(window, scale);
        cx.run_until_parked();
        let (mut bubble, mut field, mut line) = (None, None, px(0.));
        ui(cx, window, |window, _| {
            line = window.rem_size() * (0.875 * 1.625);
            bubble = Some(window.find(("ai-user", 0usize)).bounds());
            field = Some(
                window
                    .within(("ai-user-edit", 0usize))
                    .find("input-state")
                    .bounds(),
            );
        });
        let (bubble, field) = (bubble.unwrap(), field.unwrap());
        assert!(
            field.size.height >= line * 30. - px(1.),
            "{scale} {field:?} {line:?}"
        );
        assert!(
            field.bottom() <= bubble.bottom(),
            "{scale} {field:?} {bubble:?}"
        );
    }
    round_corners_show_what_is_around(cx, window, "ai-user-edit");
}

fn staged_result(world: &World, at: usize) -> Value {
    let (text, failed) = tool_results(world)[at].clone();
    assert!(!failed, "{text}");
    serde_json::from_str(&text).unwrap()
}

#[gpui_kit::test]
fn a_bot_hands_an_artifact_a_task_and_the_last_input_to_a_cli_as_files(cx: &mut TestAppContext) {
    let (world, window, _view, pane) = chat(cx, "k");
    let (artifact, task) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let task = db.store.add_task_in(None, "m3vd8wpa").unwrap();
            let artifact = db
                .store
                .create_artifact(
                    None,
                    "q7xk2mvp",
                    malakt_core::artifact::Kind::Html,
                    "<p>吾輩は猫である。</p>",
                )
                .unwrap();
            (artifact.id, task.id)
        })
    });

    world.tool(
        "s1",
        "stage_files",
        json!({"artifacts": [artifact], "tasks": [task], "inputs": 1}),
    );
    world.reply(text_reply("名前はまだ無い。"));
    let dir = tempfile::tempdir().unwrap();
    let memo = dir.path().join("z3k8wq1b.txt");
    std::fs::write(&memo, "じめじめした所で").unwrap();
    drop_files(cx, window, vec![memo]);
    wait(cx, "ニャーニャー泣いていた", |s| {
        s.files.len() == 1 && !s.files_loading()
    });
    say(cx, window, &pane, "どこで生れたかとんと見当がつかぬ。");
    wait(cx, "何でも薄暗い", |s| !s.busy);

    assert!(read(cx, |s| s.pending.is_none()));
    let folder = read(cx, |s| s.staged_folder());
    assert!(folder.starts_with(world.files.path().join("staged")));
    let out = staged_result(&world, 0);
    assert_eq!(out["path"], json!(folder.display().to_string()));
    assert_eq!((&out["written"], &out["unchanged"]), (&json!(3), &json!(0)));
    let page = folder.join("artifacts").join(&artifact).join("index.html");
    assert_eq!(
        out["artifacts"][0]["path"],
        json!(page.parent().unwrap().display().to_string())
    );
    assert_eq!(
        std::fs::read_to_string(&page).unwrap(),
        "<p>吾輩は猫である。</p>"
    );
    let exported: Value = serde_json::from_str(
        &std::fs::read_to_string(folder.join("tasks").join(format!("{task}.json"))).unwrap(),
    )
    .unwrap();
    assert_eq!(exported["title"], "m3vd8wpa");
    assert_eq!(
        std::fs::read_to_string(folder.join("inputs").join("1.md")).unwrap(),
        "どこで生れたかとんと見当がつかぬ。\n"
    );
    let attached =
        std::path::PathBuf::from(out["inputs"][0]["attached"][0]["path"].as_str().unwrap());
    assert!(attached.starts_with(world.files.path()), "{attached:?}");
    assert_eq!(
        std::fs::read_to_string(&attached).unwrap(),
        "じめじめした所で"
    );
    assert!(read(cx, |s| s.items.iter().any(|item| matches!(
        item,
        Item::Tool { summary, .. } if summary.as_ref() == "ファイルに書き出す: 3 件"
    ))));

    world.tool(
        "s2",
        "stage_files",
        json!({"artifacts": [artifact], "tasks": [task]}),
    );
    world.tool("s3", "stage_files", json!({"action": "list"}));
    world.tool("s4", "stage_files", json!({"action": "remove"}));
    world.reply(text_reply("名前はまだ無い。"));
    say(cx, window, &pane, "何でも薄暗い");
    wait(cx, "じめじめした所で", |s| !s.busy);

    let again = staged_result(&world, 0);
    assert_eq!(
        (&again["written"], &again["unchanged"]),
        (&json!(0), &json!(2))
    );
    assert_eq!(
        staged_result(&world, 1)["files"].as_array().unwrap().len(),
        3
    );
    assert_eq!(staged_result(&world, 2), json!({"removed": 3}));
    assert!(!folder.exists());
}

#[gpui_kit::test]
fn a_bot_brings_what_a_cli_changed_in_a_staged_artifact_back_into_the_artifact(
    cx: &mut TestAppContext,
) {
    let (world, window, _view, pane) = chat(cx, "k");
    let artifact = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store
                .create_artifact(
                    None,
                    "q7xk2mvp",
                    malakt_core::artifact::Kind::Html,
                    "<p>吾輩は猫である。</p>",
                )
                .unwrap()
                .id
        })
    });
    let body = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            db::shared(cx)
                .read(cx)
                .store
                .artifact(&artifact)
                .unwrap()
                .body
        })
    };
    world.tool("s1", "stage_files", json!({"artifacts": [artifact]}));
    world.reply(text_reply("名前はまだ無い。"));
    say(cx, window, &pane, "どこで生れたかとんと見当がつかぬ。");
    wait(cx, "何でも薄暗い", |s| !s.busy);
    let folder = read(cx, |s| s.staged_folder());
    let page = folder.join("artifacts").join(&artifact).join("index.html");
    std::fs::write(&page, "<main>じめじめした所で</main>").unwrap();

    world.tool("s2", "import_staged_artifacts", json!({}));
    world.tool("s3", "stage_files", json!({"action": "remove"}));
    world.reply(text_reply("名前はまだ無い。"));
    say(cx, window, &pane, "何でも薄暗い");
    wait(cx, "ニャーニャー泣いていた", |s| !s.busy);

    let brought = staged_result(&world, 0);
    assert_eq!(brought["artifacts"][0]["imported"], true);
    assert_eq!(brought["artifacts"][0]["changed"], json!(["content"]));
    assert_eq!(body(cx), "<main>じめじめした所で</main>");
    assert!(read(cx, |s| s.items.iter().any(|item| matches!(
        item,
        Item::Tool { summary, .. } if summary.as_ref() == "CLI の変更をアーティファクトに取り込む"
    ))));
    assert_eq!(staged_result(&world, 1), json!({"removed": 1}));
    assert!(!folder.exists());

    let undone = cx.update(|cx| db::shared(cx).update(cx, |db, _| db.store.undo().unwrap()));
    assert!(undone);
    assert_eq!(body(cx), "<p>吾輩は猫である。</p>");
}

#[gpui_kit::test]
fn a_bot_reads_a_composed_page_as_its_markdown_and_hands_the_markdown_to_a_cli(
    cx: &mut TestAppContext,
) {
    let (world, window, _view, pane) = chat(cx, "k");
    let (frame, text, made) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            use malakt_core::artifact::{Composition, Kind, Part};
            let layout = "<article class=\"y9fz3wqd\"><malakt-slot></malakt-slot></article>";
            let frame = db
                .store
                .create_artifact(None, "q7xk2mvp", Kind::Html, layout)
                .unwrap();
            let text = db
                .store
                .create_artifact(None, "w3n8c5rd", Kind::Markdown, "# 吾輩は猫である。")
                .unwrap();
            let wired = Composition {
                frame: Some(frame.id.clone()),
                parts: vec![Part {
                    slot: "main".into(),
                    id: text.id.clone(),
                }],
            };
            let made = db
                .store
                .create_artifact(None, "p5tj2xnc", Kind::Composed, &wired.body())
                .unwrap();
            (frame.id, text.id, made.id)
        })
    });
    let page = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let store = &db::shared(cx).read(cx).store;
            store.artifact_page(&made).unwrap()
        })
    };

    world.tool("g1", "get_artifact", json!({"id": made}));
    world.tool("s1", "stage_files", json!({"artifacts": [made]}));
    world.reply(text_reply("名前はまだ無い。"));
    say(cx, window, &pane, "どこで生れたかとんと見当がつかぬ。");
    wait(cx, "何でも薄暗い", |s| !s.busy);

    let got = staged_result(&world, 0);
    assert_eq!(got["kind"], "composed");
    assert_eq!(got["frame"]["id"], json!(frame));
    assert_eq!(got["parts"][0]["content"], "# 吾輩は猫である。");
    let sent = world.sent();
    let all = sent.last().unwrap().2.to_string();
    assert!(all.contains("吾輩は猫である。") && !all.contains("y9fz3wqd"));
    let folder = read(cx, |s| s.staged_folder());
    assert!(!folder.join("artifacts").join(&frame).exists());
    let part = folder.join("artifacts").join(&text).join("index.md");
    std::fs::write(&part, "# じめじめした所で\n").unwrap();

    world.tool(
        "s2",
        "import_staged_artifacts",
        json!({"artifacts": [made]}),
    );
    world.reply(text_reply("名前はまだ無い。"));
    say(cx, window, &pane, "何でも薄暗い");
    wait(cx, "ニャーニャー泣いていた", |s| !s.busy);

    let now = page(cx);
    assert!(
        now.contains("<article class=\"y9fz3wqd\"><h1>じめじめした所で</h1>"),
        "{now}"
    );
    let undone = cx.update(|cx| db::shared(cx).update(cx, |db, _| db.store.undo().unwrap()));
    assert!(undone);
    assert!(page(cx).contains("<h1>吾輩は猫である。</h1>"));
}

#[gpui_kit::test]
fn staged_files_stay_with_their_chat_and_go_with_it_and_when_the_app_quits(
    cx: &mut TestAppContext,
) {
    let (world, window, _view, pane) = chat(cx, "k");
    let session = session(cx);
    let stage = |cx: &mut TestAppContext, call: &str| {
        world.tool(
            call,
            "stage_files",
            json!({"texts": [{"name": "p5tj2xnc.md", "content": "吾輩は猫である。"}]}),
        );
        world.reply(text_reply("名前はまだ無い。"));
        say(cx, window, &pane, "どこで生れたか");
        wait(cx, "とんと見当がつかぬ", |s| !s.busy);
        let folder = read(cx, |s| s.staged_folder());
        assert_eq!(
            std::fs::read_to_string(folder.join("texts").join("p5tj2xnc.md")).unwrap(),
            "吾輩は猫である。"
        );
        folder
    };

    let first = stage(cx, "s1");
    let first_chat = read(cx, |s| s.chats[0].id.clone());
    cx.update(|cx| session.update(cx, |s, cx| s.clear(cx)));
    let second = stage(cx, "s2");
    assert_ne!(first, second);
    assert!(first.exists());

    cx.update(|cx| session.update(cx, |s, cx| s.delete_chat(&first_chat, cx)));
    assert!(!first.exists());
    assert!(second.exists());

    cx.update(malakt_mahoz::session::quitting);
    assert!(!world.files.path().join("staged").exists());
}

fn openai_choices(store: &mut Store) {
    let choice =
        |provider: &str| json!({"provider": provider, "model": "gpt-6.2-sol", "effort": "high"});
    let settings = [
        ("ai.provider", "openai".to_owned()),
        ("ai.model.openai", "gpt-6.2-sol".to_owned()),
        (
            "ai.efforts",
            json!({"openai:gpt-6.2-sol": "high", "claude:claude-opus-5-5": "low"}).to_string(),
        ),
        (
            "ai.listed",
            json!({"openai": {"models": ["gpt-6.2-sol"]}}).to_string(),
        ),
        (
            "ai.bot.ai",
            json!({"k3vq8rmz": choice("openai"), "p9wd2xne": choice("claude")}).to_string(),
        ),
        (
            "ai.routine.ai",
            json!({"t5hc7jyb": choice("openai")}).to_string(),
        ),
        (
            "ai.chat.r2mx6qwa",
            json!({"id": "r2mx6qwa", "items": [], "ai": choice("openai")}).to_string(),
        ),
    ];
    for (key, value) in settings {
        store.set_setting(key, Some(&value)).unwrap();
    }
}

fn signed_in_keys() -> MemoryKeys {
    let keys = MemoryKeys::default();
    let mut account = malakt_ai::chatgpt::Account::for_this_pc();
    account.client_id = Some("oaiapp_m9bc3fys".into());
    account.refresh_token = Some("rt_test".into());
    account.save(&keys).unwrap();
    keys
}

fn saved(store: &Store, key: &str) -> Value {
    serde_json::from_str(&store.setting(key).unwrap().unwrap()).unwrap()
}

#[gpui_kit::test]
fn choices_of_a_signed_in_chatgpt_move_to_chatgpt_once(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    openai_choices(&mut store);
    ai::split_chatgpt(&mut store, &signed_in_keys()).unwrap();
    assert_eq!(
        store.setting("ai.provider").unwrap().as_deref(),
        Some("chatgpt")
    );
    assert_eq!(
        store.setting("ai.model.chatgpt").unwrap().as_deref(),
        Some("gpt-6.2-sol")
    );
    assert_eq!(
        saved(&store, "ai.efforts"),
        json!({"openai:gpt-6.2-sol": "high", "chatgpt:gpt-6.2-sol": "high", "claude:claude-opus-5-5": "low"})
    );
    assert_eq!(
        saved(&store, "ai.listed"),
        json!({"chatgpt": {"models": ["gpt-6.2-sol"]}})
    );
    let bots = saved(&store, "ai.bot.ai");
    assert_eq!(bots["k3vq8rmz"]["provider"], "chatgpt");
    assert_eq!(bots["p9wd2xne"]["provider"], "claude");
    assert_eq!(
        saved(&store, "ai.routine.ai")["t5hc7jyb"]["provider"],
        "chatgpt"
    );
    assert_eq!(
        saved(&store, "ai.chat.r2mx6qwa")["ai"]["provider"],
        "chatgpt"
    );

    store.set_setting("ai.provider", Some("openai")).unwrap();
    ai::split_chatgpt(&mut store, &signed_in_keys()).unwrap();
    assert_eq!(
        store.setting("ai.provider").unwrap().as_deref(),
        Some("openai")
    );

    store.set_setting("ai.provider", Some("chatgpt")).unwrap();
    let _world = start_with(cx, store);
    assert_eq!(read(cx, |s| s.provider), Provider::ChatGpt);
    assert_eq!(read(cx, |s| s.model().to_owned()), "gpt-6.2-sol");
    assert_eq!(read(cx, |s| s.effort), Effort::High);
    assert_eq!(read(cx, |s| s.bot_choice("k3vq8rmz").provider), "chatgpt");
}

#[test]
fn choices_stay_on_chatgpt_api_without_a_signed_in_account() {
    let mut store = Store::open_in_memory().unwrap();
    openai_choices(&mut store);
    let before = [
        "ai.provider",
        "ai.efforts",
        "ai.listed",
        "ai.bot.ai",
        "ai.chat.r2mx6qwa",
    ]
    .map(|key| store.setting(key).unwrap());
    ai::split_chatgpt(&mut store, &MemoryKeys::default()).unwrap();
    let after = [
        "ai.provider",
        "ai.efforts",
        "ai.listed",
        "ai.bot.ai",
        "ai.chat.r2mx6qwa",
    ]
    .map(|key| store.setting(key).unwrap());
    assert_eq!(before, after);
    assert_eq!(store.setting("ai.model.chatgpt").unwrap(), None);
    ai::split_chatgpt(&mut store, &signed_in_keys()).unwrap();
    assert_eq!(
        store.setting("ai.provider").unwrap().as_deref(),
        Some("openai")
    );
}

#[gpui_kit::test]
fn an_empty_chatgpt_chat_offers_the_sign_in_and_not_the_api_key(cx: &mut TestAppContext) {
    let world = start(cx);
    world
        .keys
        .set(Provider::OpenAi, "sk-proj-12345678")
        .unwrap();
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    menu(cx, window, 0);
    let shared = session(cx);
    cx.update(|cx| shared.update(cx, |s, cx| s.set_provider(Provider::ChatGpt, cx)));
    wait(cx, "ものを見たしかも", |s| {
        s.key != KeyState::Unknown
    });
    assert_eq!(read(cx, |s| s.key.clone()), KeyState::Missing);
    ui(cx, window, |window, _| {
        assert!(window.find("ai-chatgpt-sign-in").visible());
        assert!(window.try_find("ai-key-state").is_none());
        assert!(window.try_find("ai-key-input").is_none());
    });
    click(cx, window, "ai-settings-toggle");
    assert!(!cx.update(|cx| pane.read(cx).settings_open));
    ui(cx, window, |window, _| {
        assert!(window.find("ai-empty-sign-in").visible());
        assert!(window.try_find("ai-empty-key").is_none());
    });
    let session = session(cx);
    let blocked = cx.update(|cx| session.read(cx).send_blocked("名前はまだ無い。", cx));
    assert_eq!(blocked, Some(ai::UNSENT_SIGNED_OUT));
    assert!(world.sent().is_empty());
}

#[gpui_kit::test]
fn the_model_picker_draws_only_the_rows_in_view(cx: &mut TestAppContext) {
    use malakt_mahoz::ai_pick::{entries, Entry, Kind};
    let (_world, window, _view, _pane) = chat(cx, "k");
    let shared = session(cx);
    cx.update(|cx| {
        shared.update(cx, |s, _| {
            s.listed = (0..300).map(|i| format!("w8pt{i:03}").into()).collect();
        })
    });
    click(cx, window, "ai-pick-model");
    let drawn = |cx: &mut TestAppContext| {
        let mut drawn = Vec::new();
        ui(cx, window, |window, _| {
            drawn = (0..320usize)
                .filter(|ix| window.try_find(("ai-pick-row", *ix)).is_some())
                .collect();
        });
        drawn
    };
    let first = drawn(cx);
    assert!(first.len() >= 5 && first.len() < 30, "{first:?}");

    let rows = read(cx, |s| entries(Kind::Model, "", s));
    let model = read(cx, |s| s.model().to_owned());
    let mut at = rows
        .iter()
        .position(|e| matches!(e, Entry::Model { id, .. } if id.as_ref() == model))
        .unwrap();
    for _ in 0..120 {
        at += 1;
        while !matches!(rows[at], Entry::Model { .. }) {
            at += 1;
        }
    }
    act(cx, window, |window, cx| {
        for _ in 0..120 {
            key_down(window, "down", cx);
        }
    });
    assert!(drawn(cx).contains(&at), "{at}");
    press(cx, window, "enter");
    let Entry::Model { id, .. } = &rows[at] else {
        unreachable!()
    };
    assert_eq!(read(cx, |s| s.model().to_owned()), id.as_ref());

    menu(cx, window, 0);
    click(cx, window, "ai-model-open");
    let mut listed = Vec::new();
    ui(cx, window, |window, _| {
        listed = (0..320usize)
            .filter(|ix| window.try_find(("ai-model", *ix)).is_some())
            .collect();
    });
    assert!(listed.len() >= 5 && listed.len() < 30, "{listed:?}");
}

#[gpui_kit::test]
fn models_asked_for_again_while_being_read_are_read_once(cx: &mut TestAppContext) {
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
    let (window, view) = open(cx, wide());
    open_chat(cx, window, &view);
    cx.run_until_parked();
    let shared = session(cx);
    let read_so_far = world.fetched.lock().unwrap().len();
    cx.update(|cx| {
        shared.update(cx, |s, cx| {
            s.fetch_models(cx);
            s.fetch_models(cx);
        })
    });
    cx.run_until_parked();
    wait(cx, "モデルの一覧の読み込み", |_| {
        world.fetched.lock().unwrap().len() > read_so_far
    });
    cx.run_until_parked();
    let asked = world.fetched.lock().unwrap()[read_so_far..].to_vec();
    assert_eq!(asked, ["https://api.anthropic.com/v1/models?limit=100"]);
}

#[cfg(unix)]
#[test]
fn a_fake_agent_left_waiting_ends_once_its_test_is_gone() {
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Command, Stdio};

    let left = |mut agent: std::process::Child| {
        for _ in 0..200 {
            if agent.try_wait().unwrap().is_some() {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        agent.kill().unwrap();
        true
    };
    let dir = tempfile::tempdir().unwrap();
    let mut agent = Command::new(acp_agent_that_waits(dir.path()))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut said = agent.stdin.take().unwrap();
    writeln!(
        said,
        r#"{{"id":1,"method":"session/prompt","params":{{}}}}"#
    )
    .unwrap();
    let mut heard = String::new();
    BufReader::new(agent.stdout.take().unwrap())
        .read_line(&mut heard)
        .unwrap();
    assert!(heard.contains("書生という"), "{heard}");
    drop(said);
    drop(dir);
    assert!(!left(agent));

    let dir = tempfile::tempdir().unwrap();
    let held = until_made("gate", dir.path());
    let parent = Command::new("sh")
        .args([
            "-c",
            r#"sh -c "$1" >/dev/null 2>&1 & echo $!; sleep 0.3"#,
            "sh",
            &held,
        ])
        .current_dir(dir.path())
        .output()
        .unwrap();
    let pid = String::from_utf8(parent.stdout).unwrap().trim().to_owned();
    let running = || {
        let seen = Command::new("ps")
            .args(["-o", "stat=", "-p", &pid])
            .output()
            .unwrap();
        let state = String::from_utf8_lossy(&seen.stdout);
        !state.trim().is_empty() && !state.trim().starts_with('Z')
    };
    for _ in 0..200 {
        if !running() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!running());
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_message_waiting_for_a_cli_service_is_offered_as_a_parallel_chat(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let gate = dir.path().join("gate");
    let script = format!(
        "#!/bin/sh\nif grep -q '{}'; then echo '{}'; exit; fi\n{}\necho '{}'\n",
        ROUTE_PROMPT.split('.').next().unwrap(),
        json!({"type": "result", "subtype": "success", "result": "CONTINUE", "session_id": "q7xk2mvp"}),
        until_made(&format!("'{}'", gate.display()), dir.path()),
        json!({"type": "result", "subtype": "success", "result": "名前はまだ無い", "session_id": "q7xk2mvp"})
    );
    let program = dir.path().join("cursor-agent");
    executable::write(&program, script);
    let path = std::env::var("PATH").unwrap_or_default();
    std::env::set_var("PATH", format!("{}:{path}", dir.path().display()));
    let (_world, window, pane) = cursor_chat(cx, Store::open_in_memory().unwrap());
    say(cx, window, &pane, "吾輩は猫である");
    wait(cx, "考え中の CLI", |s| s.command_running());
    say(cx, window, &pane, "どこで生れたか");
    wait(cx, "待っている発言", |s| s.queued.len() == 1);
    ui(cx, window, |window, cx| {
        window.render_frame(cx);
        let waiting = (0..10usize)
            .find(|ix| window.try_find(("ai-waiting", *ix)).is_some())
            .expect("待っている発言の印");
        assert!(window.try_find(("ai-waiting-now", waiting)).is_some());
        assert!(window.try_find(("ai-waiting-parallel", waiting)).is_some());
        assert!(window.try_find(("ai-queued-parallel", 0usize)).is_none());
    });
    std::fs::write(&gate, "").unwrap();
    wait(cx, "返事", |s| !s.busy && s.queued.is_empty());
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_routine_of_an_agent_is_done_and_reported_without_a_worker(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let asked = dir.path().join("asked");
    let script = format!(
        "#!/bin/sh\ncat >> '{}'\necho '{}'\n",
        asked.display(),
        json!({"type": "result", "subtype": "success", "result": "名前はまだ無い。", "session_id": "q7xk2mvp"})
    );
    let program = dir.path().join("cursor-agent");
    executable::write(&program, script);
    let path = std::env::var("PATH").unwrap_or_default();
    std::env::set_var("PATH", format!("{}:{path}", dir.path().display()));
    let mut store = Store::open_in_memory().unwrap();
    let routine = store
        .create_routine(None, None, "r5kq8wme", None, "2099-01-05 08:00")
        .unwrap();
    store
        .update_routine(
            &routine.id,
            &malakt_core::routine::RoutinePatch {
                prompt: Some("どこで生れたか".into()),
                ..Default::default()
            },
            "2099-01-05 08:00",
        )
        .unwrap();
    let (_world, _window, _pane) = cursor_chat(cx, store);
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| db.store.run_routine_now(&routine.id).unwrap())
    });
    let shared = session(cx);
    let started = shared.update(cx, |s, cx| s.run_routines("2099-01-05 08:01", cx));
    assert_eq!(started, 1);
    wait(cx, "ルーティンの返事", |s| {
        s.parallel.len() == 1 && s.parallel[0].done
    });
    let prompt = std::fs::read_to_string(&asked).unwrap();
    assert!(prompt.contains("どこで生れたか"), "{prompt}");
    assert!(prompt.contains("- read_tools:"), "{prompt}");
    assert!(!prompt.contains("- delegate:"), "{prompt}");
    let notices = cx.update(|cx| db::shared(cx).read(cx).store.notices(10).unwrap());
    assert_eq!(notices[0].excerpt, "名前はまだ無い。");
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_cursor_cli_that_ends_partway_is_resumed_once_without_resending(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let asked = dir.path().join("asked");
    let script = format!(
        "#!/bin/sh\ncat >> '{}'\ncase \"$*\" in\n*--resume*) echo '{}' ;;\n*) echo '{}' ;;\nesac\n",
        asked.display(),
        json!({"type": "result", "subtype": "success", "result": "名前はまだ無い。", "session_id": "q7xk2mvp"}),
        json!({"type": "assistant", "timestamp_ms": 1, "session_id": "q7xk2mvp",
            "message": {"content": [{"text": "吾輩は猫である。"}]}})
    );
    let program = dir.path().join("cursor-agent");
    executable::write(&program, script);
    let path = std::env::var("PATH").unwrap_or_default();
    std::env::set_var("PATH", format!("{}:{path}", dir.path().display()));
    let (_world, window, pane) = cursor_chat(cx, Store::open_in_memory().unwrap());
    say(cx, window, &pane, "どこで生れたか");
    wait(cx, "返事", |s| !s.busy && !s.command_running());
    let prompt = std::fs::read_to_string(&asked).unwrap();
    assert_eq!(prompt.matches("どこで生れたか").count(), 1, "{prompt}");
    assert!(prompt.contains(malakt_ai::wire::ANSWER_NOW), "{prompt}");
}

#[gpui_kit::test]
fn choices_made_in_a_parallel_chat_join_the_ones_of_the_app(cx: &mut TestAppContext) {
    let (world, window, pane) = busy_chat(cx);
    world.keys.set(Provider::Cursor, "cur-1").unwrap();
    world.route("NEW");
    world.reply(text_reply("名前はまだ無い。"));
    say(cx, window, &pane, "吾輩は猫である。");
    wait(cx, "どこで生れたか", |s| {
        s.parallel.len() == 1 && s.parallel[0].done
    });
    let shared = session(cx);
    let worker = read(cx, |s| s.parallel[0].session.clone());
    let own = cx
        .update(|cx| shared.update(cx, |s, cx| s.add_custom(cx)))
        .unwrap();
    let added = cx
        .update(|cx| worker.update(cx, |s, cx| s.add_custom(cx)))
        .unwrap();
    cx.run_until_parked();
    assert_ne!(own, added);
    assert_eq!(
        read(cx, |s| (s.custom(own), s.custom(added))),
        (Some(own), Some(added))
    );
    let customs: Value =
        serde_json::from_str(&store(cx, |s| s.setting("ai.custom").unwrap()).unwrap()).unwrap();
    assert_eq!(customs.as_array().unwrap().len(), 2);

    for (session, model) in [(&shared, "q7xk2mvp"), (&worker, "h3nd8wzr")] {
        cx.update(|cx| {
            session.update(cx, |s, cx| {
                s.set_provider(Provider::Cursor, cx);
                s.set_model(model, cx);
            })
        });
        for _ in 0..1500 {
            cx.run_until_parked();
            if !cx.update(|cx| session.read(cx).model_controls().is_empty()) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        cx.update(|cx| session.update(cx, |s, cx| s.set_model_param("fast", "true", cx)));
        cx.run_until_parked();
    }
    let params: Value =
        serde_json::from_str(&store(cx, |s| s.setting("ai.cursor_params").unwrap()).unwrap())
            .unwrap();
    for model in ["q7xk2mvp", "h3nd8wzr"] {
        assert!(
            params[model].as_str().unwrap().contains("fast=true"),
            "{params}"
        );
    }
}

#[cfg(unix)]
#[test]
fn a_long_conversation_starts_the_cursor_cli() {
    let prompt = "k3vn8rtc吾輩は猫である。".repeat(20_000);
    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("agent");
    executable::write(&program, "#!/bin/sh\nwc -c\n");
    let mut spec = ai::cursor_spec("cursor-agent", "y9fz3wqd", "q7xk2mvp", prompt.clone()).unwrap();
    spec.program = program.display().to_string();
    let (tx, rx) = std::sync::mpsc::channel();
    malakt_ai::shell::spawn(&spec, move |event| {
        let _ = tx.send(event);
    })
    .unwrap();
    let mut out = Vec::new();
    loop {
        match rx.recv_timeout(std::time::Duration::from_secs(30)).unwrap() {
            malakt_ai::shell::Event::Exit(code) => {
                assert_eq!(code, Some(0), "{out:?}");
                break;
            }
            malakt_ai::shell::Event::Stdout(line) => out.push(line),
            malakt_ai::shell::Event::Stderr(_) => {}
        }
    }
    assert_eq!(
        out.last().map(|l| l.trim().to_owned()),
        Some(prompt.len().to_string())
    );
}

#[gpui_kit::test]
fn a_subtask_finished_by_the_user_is_told_to_the_bot_in_the_next_comment(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    store.create_ai_bot("q7xk2mvp", "かったから").unwrap();
    let task = store
        .create_task(None, &TaskDraft::titled("名前はまだ無い"))
        .unwrap()
        .id;
    let mut first_draft = TaskDraft::titled("どこで生れた");
    first_draft.parent_id = Some(task.clone());
    let first = store.create_task(None, &first_draft).unwrap().id;
    let mut second_draft = TaskDraft::titled("何でも薄暗いじめじめした");
    second_draft.parent_id = Some(task.clone());
    store.create_task(None, &second_draft).unwrap();
    let world = start_keyed(cx, store, "sk-ant-1");
    session(cx).update(cx, |s, cx| s.set_track(false, cx));
    let (window, view) = open(cx, size(px(2000.), px(2400.)));
    click(cx, window, "nav-all");
    click(cx, window, ("title", 0usize));
    let comments = |cx: &mut TestAppContext| {
        cx.update(|cx| db::shared(cx).read(cx).store.comments(&task).unwrap())
    };
    let subtasks = |cx: &mut TestAppContext| {
        cx.update(|cx| db::shared(cx).read(cx).store.subtasks(&task).unwrap())
    };
    assert!(subtasks(cx).iter().all(|t| t.status == Status::NeedsAction));

    comment_on_detail_text(cx, window, &view, "@q7");
    click(cx, window, ("mention", 0usize));
    world.tool(
        "c1",
        "add_comment",
        json!({"task_id": task, "body": "吾輩は猫である。名前はまだ無い。"}),
    );
    world.reply(text_reply("どこで生れたかとんと見当がつかぬ。"));
    comment_on_detail(cx, window, &view, "@q7xk2mvp 何でも薄暗いじめじめした所で");
    wait(cx, "かしその当", |s| {
        s.parallel.len() == 1 && s.parallel[0].done
    });
    assert_eq!(world.sent().len(), 2);
    let list = comments(cx);
    assert_eq!(list.len(), 2);
    assert_eq!(list[1].body, "吾輩は猫である。名前はまだ無い。");

    click(cx, window, ("subtask", 0usize));
    click(cx, window, "to-completed");
    let after = subtasks(cx);
    assert_eq!(after[0].id, first);
    assert_eq!(after[0].status, Status::Completed);
    assert_eq!(after[1].status, Status::NeedsAction);

    world.tool("g1", "get_task", json!({"id": task}));
    world.reply(text_reply("何でも薄暗いじめじめした所で"));
    comment_on_detail(cx, window, &view, "q7xk2mvpさん、ニャーニャー泣いていた事");
    wait(cx, "でニャーニャー泣い", |s| {
        !s.busy && world.sent().len() == 4
    });
    let sent = world.sent();
    let result = sent[3].2["messages"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .flat_map(|m| m["content"].as_array().cloned().unwrap_or_default())
        .find(|c| c["type"] == "tool_result")
        .unwrap();
    assert_ne!(result["is_error"], true, "{result}");
    let got: Value = serde_json::from_str(result["content"].as_str().unwrap()).unwrap();
    let seen = got["subtasks"].as_array().unwrap();
    assert_eq!(seen[0]["id"], first.as_str());
    assert_eq!(seen[0]["status"], "completed");
    assert_eq!(seen[1]["status"], "needs_action");
}

#[gpui_kit::test]
fn a_file_the_bot_attaches_to_a_task_shows_in_its_detail_and_after_reopening_the_chat(
    cx: &mut TestAppContext,
) {
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
    let task = new_task(cx, "食うという話で");
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    let dir = tempfile::tempdir().unwrap();
    let memo = dir.path().join("ニャーニャー泣.txt");
    std::fs::write(&memo, "獰悪な種族").unwrap();

    drop_files(cx, window, vec![memo.clone()]);
    wait(cx, "いうものを見た", |s| {
        s.files.len() == 1 && !s.files_loading()
    });
    world.reply(tool_reply(
        "t1",
        "add_attachment",
        json!({"task_id": task, "path": memo.display().to_string()}),
    ));
    world.reply(text_reply(&format!(
        "[名前はまだ無い。](malakt-mahoz://task/{task}) 吾輩は猫である。"
    )));
    say(cx, window, &pane, "なかったから別段恐しい");
    wait(cx, "かしその当", |s| !s.busy && !s.runs.is_empty());

    let stored = cx.update(|cx| db::shared(cx).read(cx).store.attachments(&task).unwrap());
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].name, "ニャーニャー泣.txt");

    click(cx, window, ("task-chip", 0usize));
    cx.update(|cx| {
        assert_eq!(view.read(cx).panel.as_deref(), Some(task.as_str()));
        assert_eq!(view.read(cx).detail.as_ref().unwrap().attachments.len(), 1);
    });

    let chat = read(cx, |s| s.chat_id().to_owned());
    session(cx).update(cx, |s, cx| {
        s.clear(cx);
        s.open_chat(&chat, cx);
    });
    let items = read(cx, |s| s.items.clone());
    assert!(items.iter().any(
        |i| matches!(i, Item::Files(files) if files[0].name.as_ref() == "ニャーニャー泣.txt")
    ));
    cx.update(|cx| assert_eq!(view.read(cx).detail.as_ref().unwrap().attachments.len(), 1));
}

#[gpui_kit::test]
fn each_catch_rule_runs_the_bot_for_its_own_notifications_and_a_disabled_rule_stops(
    cx: &mut TestAppContext,
) {
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
    let first = catch_rule(cx, "^r4tn$", "吾輩は猫である");
    catch_rule(cx, "^m7bq$", "名前はまだ無い");
    world.tool("t1", "create_task", json!({"title": "食うという話で"}));
    world.reply(text_reply("吾輩は猫である。"));
    world.tool("t2", "create_task", json!({"title": "ここで始めて人間"}));
    world.reply(text_reply("名前はまだ無い。"));
    world.reply(text_reply("名前はまだ無い。"));

    hear(cx, "r4tn", "w8dz", "c6ni");
    wait(cx, "どこで生れたか", |s| {
        !s.busy && s.runs.iter().any(|r| r.kind == RunKind::Catch)
    });
    assert_eq!(world.sent().len(), 2);
    let message = world.sent()[0].2["messages"][0]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(message.contains("指示: 吾輩は猫である"), "{message}");
    assert_eq!(all_tasks(cx).len(), 1);

    hear(cx, "m7bq", "w8dz", "c6ni");
    wait(cx, "とんと見当がつかぬ", |s| {
        !s.busy && s.runs.iter().filter(|r| r.kind == RunKind::Catch).count() == 2
    });
    assert_eq!(world.sent().len(), 4);
    let message = world.sent()[2].2["messages"][0]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(message.contains("指示: 名前はまだ無い"), "{message}");
    assert!(message.contains("通知元: m7bq"), "{message}");
    let titles: Vec<String> = all_tasks(cx).into_iter().map(|t| t.title).collect();
    assert_eq!(titles, ["食うという話で", "ここで始めて人間"]);

    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store
                .update_catch_rule(
                    &first.id,
                    &malakt_core::catch::CatchPatch {
                        enabled: Some(false),
                        ..Default::default()
                    },
                )
                .unwrap();
        })
    });
    let rules = catch_rules(cx);
    assert!(!rules.iter().find(|r| r.id == first.id).unwrap().enabled);
    assert_eq!(rules.iter().filter(|r| r.enabled).count(), 1);

    hear(cx, "r4tn", "w8dz", "c6ni");
    assert_eq!(world.sent().len(), 4);
    assert!(catch_jobs(cx).is_empty());
    assert!(catch_recent(cx)
        .iter()
        .any(|r| r.caught.app == "r4tn" && r.rule.is_none()));

    hear(cx, "m7bq", "w8dz", "c6ni");
    wait(cx, "とんと見当がつかぬ", |s| {
        !s.busy && s.runs.iter().filter(|r| r.kind == RunKind::Catch).count() == 3
    });
    assert_eq!(world.sent().len(), 5);
    assert_eq!(all_tasks(cx).len(), 2);
}

#[gpui_kit::test]
fn a_task_chip_of_a_reply_opens_the_task_and_a_task_completed_there_is_read_by_the_bot(
    cx: &mut TestAppContext,
) {
    let world = start_keyed(cx, Store::open_in_memory().unwrap(), "k");
    let first = new_task(cx, "食うという話で");
    let second = new_task(cx, "ここで始めて人間");
    let (window, view) = open(cx, wide());
    let pane = open_chat(cx, window, &view);
    let text = format!(
        "[名前はまだ無い。](malakt-mahoz://task/{first}) と [吾輩は猫である。](malakt-mahoz://task/{second}) "
    );
    let second_at = format!("[名前はまだ無い。](malakt-mahoz://task/{first}) と ").len();
    world.reply(text_reply(&text));
    say(cx, window, &pane, "書生という人間");
    wait(cx, "かしその当", |s| !s.busy && s.items.len() >= 2);
    ui(cx, window, |window, _| {
        assert!(window.find(("task-chip", 0usize)).visible());
        assert!(window.find(("task-chip", second_at)).visible());
    });

    click(cx, window, ("task-chip", second_at));
    cx.update(|cx| assert_eq!(view.read(cx).panel.as_deref(), Some(second.as_str())));
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store
                .set_status_as(&second, malakt_core::model::Status::Completed, None)
                .unwrap();
            cx.notify();
        })
    });
    cx.run_until_parked();
    let status = cx.update(|cx| db::shared(cx).read(cx).store.task(&second).unwrap().status);
    assert_eq!(status, malakt_core::model::Status::Completed);

    world.tool("t3", "get_task", json!({"id": second}));
    world.reply(text_reply("名前はまだ無い。"));
    let before = world.sent().len();
    say(cx, window, &pane, "ニャーニャー泣いていた事");
    wait(cx, "しかしその当時", |s| !s.busy);
    let sent = world.sent();
    assert_eq!(sent.len(), before + 2);
    let messages = sent.last().unwrap().2["messages"].as_array().unwrap();
    let result = messages.last().unwrap()["content"][0]["content"]
        .as_str()
        .unwrap();
    let read_back: Value = serde_json::from_str(result).unwrap();
    assert_eq!(read_back["id"].as_str(), Some(second.as_str()), "{result}");
    assert_eq!(read_back["status"].as_str(), Some("completed"), "{result}");
    ui(cx, window, |window, _| {
        assert!(window.find(("task-chip", 0usize)).visible());
    });
}

#[gpui_kit::test]
fn an_edit_left_for_a_new_chat_is_saved_in_its_own_chat(cx: &mut TestAppContext) {
    let (world, window, _view, pane) = chat_with(cx, Store::open_in_memory().unwrap(), "sk-ant-1");
    world.reply(text_reply("吾輩は猫である。"));
    say(cx, window, &pane, "ニャーニャー泣いていた");
    wait(cx, "吾輩は猫である", |s| {
        !s.busy && s.items.len() >= 2
    });
    let first = read(cx, |s| s.chat_id().to_owned());
    click(cx, window, ("ai-edit", 0usize));
    ui(cx, window, |window, cx| {
        window.press(key("ctrl-a", "cmd-a"), cx);
        window.input("どこで生れたかとんと見当がつかぬ", cx)
    });
    world.reply(text_reply("吾輩はここで始めて人間というものを見た。"));
    click(cx, window, "ai-new-chat");
    cx.run_until_parked();
    world.reply(text_reply(
        "この書生というのは時々我々を捕えて煮て食うという話である。",
    ));
    say(cx, window, &pane, "何でも薄暗いじめじめした所で");
    wait(cx, "この書生というのは", |s| {
        !s.busy && s.items.len() >= 2
    });
    assert_eq!(
        read(cx, |s| s.items.clone()),
        vec![
            Item::User("何でも薄暗いじめじめした所で".into()),
            Item::Assistant("この書生というのは時々我々を捕えて煮て食うという話である。".into()),
        ]
    );

    let shared = session(cx);
    cx.update(|cx| shared.update(cx, |s, cx| s.open_chat(&first, cx)));
    cx.run_until_parked();
    assert_eq!(
        read(cx, |s| s.items.clone()),
        vec![
            Item::User("どこで生れたかとんと見当がつかぬ".into()),
            Item::Assistant("吾輩は猫である。".into()),
            Item::Assistant("吾輩はここで始めて人間というものを見た。".into()),
        ]
    );
}

#[gpui_kit::test]
fn a_confirmation_of_one_bot_waits_while_another_bot_confirms(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let task_a = store
        .create_task(None, &TaskDraft::titled("名前はまだ無い"))
        .unwrap();
    let task_b = store
        .create_task(None, &TaskDraft::titled("どこで生れたか"))
        .unwrap();
    let helper = store.create_ai_bot("t7xq3hvk", "かったから").unwrap();
    let (world, window, _view, pane) = chat_with(cx, store, "k");
    cx.update(|cx| db::shared(cx).update(cx, |db, _| ask_before_deleting(&mut db.store)));
    let shared = session(cx);
    let first = cx.update(|cx| shared.read(cx).current_bot(cx).unwrap().id);
    world.tool("t1", "delete_task", json!({"id": task_a.id}));
    say(cx, window, &pane, "ャーニャー");
    wait(cx, "どこで生れたか", |s| s.pending.is_some());

    cx.update(|cx| shared.update(cx, |s, cx| s.set_bot(&helper.id, cx)));
    cx.run_until_parked();
    world.tool("t2", "delete_task", json!({"id": task_b.id}));
    world.reply(text_reply("吾輩はここで始めて人間"));
    world.reply(text_reply("何でも薄暗いじめじめした所で"));
    say(cx, window, &pane, "めじめした所で");
    wait(cx, "どこで生れたか", |s| s.pending.is_some());
    click(cx, window, "ai-allow");
    wait(cx, "吾輩はここで始めて人間", |s| !s.busy);
    let b_result = world.sent()[2].2.to_string();
    assert!(
        b_result.contains("\"t2\"") && !b_result.contains("\"t1\""),
        "{b_result}"
    );
    assert!(all_tasks(cx).iter().any(|t| t.id == task_a.id));
    assert!(!all_tasks(cx).iter().any(|t| t.id == task_b.id));

    let a_chat = read(cx, |s| {
        s.chats
            .iter()
            .find(|c| c.bot.as_deref() == Some(first.as_str()))
            .map(|c| c.id.clone())
    })
    .expect("吾輩は猫");
    cx.update(|cx| shared.update(cx, |s, cx| s.open_chat(&a_chat, cx)));
    cx.run_until_parked();
    assert!(read(cx, |s| s
        .pending
        .as_ref()
        .is_some_and(|p| p.text.contains("名前はまだ無い"))));
    click(cx, window, "ai-deny");
    wait(cx, "何でも薄暗いじめじめした所で", |s| {
        !s.busy
    });
    let last = world.sent().last().unwrap().2.to_string();
    assert!(last.contains("ユーザーが拒否しました"), "{last}");
    assert!(
        last.contains("\"t1\"") && !last.contains("\"t2\""),
        "{last}"
    );
    assert!(all_tasks(cx).iter().any(|t| t.id == task_a.id));
}

#[gpui_kit::test]
fn a_task_removed_while_its_deletion_waits_fails_the_bot_call_and_the_reply_goes_on(
    cx: &mut TestAppContext,
) {
    let mut store = Store::open_in_memory().unwrap();
    let task = store
        .create_task(None, &TaskDraft::titled("名前はまだ無い"))
        .unwrap();
    let (world, window, view, pane) = chat_with(cx, store, "k");
    cx.update(|cx| db::shared(cx).update(cx, |db, _| ask_before_deleting(&mut db.store)));
    world.tool("t1", "delete_task", json!({"id": task.id}));
    world.reply(text_reply("しかもあとで聞くとそれは書生"));
    say(cx, window, &pane, "ャーニャー");
    wait(cx, "どこで生れたか", |s| s.pending.is_some());
    assert!(write_in(cx, &view, |s| s.delete_task(&task.id)).is_some());
    click(cx, window, "ai-allow");
    wait(cx, "しかもあとで聞くとそれは書生", |s| {
        !s.busy
    });
    let result = &world.sent()[1].2["messages"][2]["content"][0];
    assert_eq!(result["is_error"], true);
    assert!(result["content"].to_string().contains("見つかりません"));
    let items = read(cx, |s| s.items.clone());
    assert!(items.iter().any(|i| matches!(
        i,
        Item::Tool {
            state: ToolState::Failed(_),
            ..
        }
    )));
    assert_eq!(
        items.last(),
        Some(&Item::Assistant("しかもあとで聞くとそれは書生".into()))
    );
    assert!(all_tasks(cx).is_empty());
}

#[gpui_kit::test]
fn a_reply_left_behind_by_a_new_chat_finishes_and_opens_whole(cx: &mut TestAppContext) {
    let (world, window, _view, _pane) = chat(cx, "k");
    let session = session(cx);
    world.parts.store(1, Ordering::SeqCst);
    world.reply(text_reply("吾輩は猫である。名前はまだ無い。どこで生れたか"));
    cx.update(|cx| {
        session.update(cx, |s, cx| {
            assert!(s.send("書生という人間中で", String::new(), cx))
        })
    });
    for _ in 0..1000 {
        while cx.executor().tick() {}
        if read(cx, |s| s.streaming.is_some()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click("ai-new-chat", cx);
        window.render_frame(cx);
    })
    .unwrap();
    assert!(read(cx, |s| !s.busy && s.items.is_empty()));
    let left = read(cx, |s| {
        s.chats.iter().map(|c| c.id.clone()).collect::<Vec<_>>()
    });
    assert_eq!(left.len(), 1);

    world.parts.store(usize::MAX, Ordering::SeqCst);
    for _ in 0..1000 {
        while cx.executor().tick() {}
        std::thread::sleep(Duration::from_millis(1));
    }
    cx.update(|cx| session.update(cx, |s, cx| s.open_chat(&left[0], cx)));
    wait(cx, "どこで生れたか", |s| {
        !s.busy && s.items.len() >= 2
    });
    assert_eq!(
        read(cx, |s| s.items.clone()),
        vec![
            Item::User("書生という人間中で".into()),
            Item::Assistant("吾輩は猫である。名前はまだ無い。どこで生れたか".into()),
        ]
    );
}

#[gpui_kit::test]
fn deleting_a_background_chat_leaves_the_new_chat_thinking_and_finishing(cx: &mut TestAppContext) {
    let (world, window, _view, _pane) = chat(cx, "k");
    let session = session(cx);
    world.parts.store(1, Ordering::SeqCst);
    world.reply(text_reply("吾輩は猫である。名前はまだ無い。どこで生れたか"));
    cx.update(|cx| {
        session.update(cx, |s, cx| {
            assert!(s.send("書生という人間中で", String::new(), cx))
        })
    });
    for _ in 0..1000 {
        while cx.executor().tick() {}
        if read(cx, |s| s.streaming.is_some()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click("ai-new-chat", cx);
        window.render_frame(cx);
    })
    .unwrap();
    world.reply(text_reply("ここで始めて人間というものを見た"));
    cx.update(|cx| {
        session.update(cx, |s, cx| {
            assert!(s.send("じめじめした所", String::new(), cx))
        })
    });
    for _ in 0..1000 {
        while cx.executor().tick() {}
        if read(cx, |s| s.streaming.is_some()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let chats = read(cx, |s| s.chats.clone());
    let old = chats
        .iter()
        .find(|c| c.title == "書生という人間中で")
        .expect("chat listed")
        .id
        .clone();
    cx.update(|cx| session.update(cx, |s, cx| s.delete_chat(&old, cx)));
    for _ in 0..200 {
        while cx.executor().tick() {}
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(read(cx, |s| s.busy && s.streaming.is_some()));
    assert_eq!(read(cx, |s| s.items.len()), 1);

    world.parts.store(usize::MAX, Ordering::SeqCst);
    wait(cx, "ここで始めて人間", |s| !s.busy);
    assert_eq!(
        read(cx, |s| s.items.clone()),
        vec![
            Item::User("じめじめした所".into()),
            Item::Assistant("ここで始めて人間というものを見た".into()),
        ]
    );
    assert_eq!(
        read(cx, |s| s
            .chats
            .iter()
            .map(|c| c.title.to_string())
            .collect::<Vec<_>>()),
        vec!["じめじめした所".to_string()]
    );
}

#[gpui_kit::test]
fn a_waiting_message_stays_with_the_chat_it_was_sent_in_after_a_new_chat(cx: &mut TestAppContext) {
    let (world, window, pane) = busy_chat(cx);
    world.route("CONTINUE");
    say(cx, window, &pane, "一番獰悪な種族");
    wait(cx, "感じがあったば", |s| s.queued.len() == 1);
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click("ai-new-chat", cx);
        window.render_frame(cx);
    })
    .unwrap();
    assert_eq!(read(cx, |s| s.queued.len()), 0);
    assert!(!read(cx, |s| s.items.iter().any(
        |i| matches!(i, Item::User(t) if t.as_ref() == "一番獰悪な種族")
    )));

    let shared = session(cx);
    let old = read(cx, |s| {
        s.chats.iter().map(|c| c.id.clone()).collect::<Vec<_>>()
    });
    cx.update(|cx| shared.update(cx, |s, cx| s.open_chat(&old[0], cx)));
    wait(cx, "一番獰悪な種族", |s| s.queued.len() == 1);
    assert!(read(cx, |s| s.items.iter().any(
        |i| matches!(i, Item::User(t) if t.as_ref() == "一番獰悪な種族")
    )));
}

#[gpui_kit::test]
fn a_bot_renamed_while_it_replies_keeps_the_chat_and_is_named_anew_in_the_next_request(
    cx: &mut TestAppContext,
) {
    let mut store = Store::open_in_memory().unwrap();
    let helper = store.create_ai_bot("書生", "一番獰").unwrap();
    let (world, window, _view, pane) = chat_with(cx, store, "sk-ant-1");
    let session = session(cx);
    let id = helper.id.clone();
    session.update(cx, |s, cx| s.set_bot(&id, cx));
    cx.run_until_parked();
    world.parts.store(1, Ordering::SeqCst);
    world.reply(text_reply("吾輩は猫である。名前はまだ無い。どこで生れたか"));
    cx.update(|cx| {
        session.update(cx, |s, cx| {
            assert!(s.send("書生という人間中で", String::new(), cx))
        })
    });
    for _ in 0..1000 {
        while cx.executor().tick() {}
        if read(cx, |s| s.streaming.is_some()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let chat = read(cx, |s| s.chat_id().to_owned());
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let patch = malakt_core::bots::BotPatch {
                name: Some("獰悪".into()),
                ..Default::default()
            };
            db.store.update_ai_bot(&id, &patch).unwrap();
            cx.notify();
        })
    });
    world.parts.store(usize::MAX, Ordering::SeqCst);
    wait(cx, "どこで生れたか", |s| {
        !s.busy && s.items.len() >= 2
    });
    assert_eq!(read(cx, |s| s.chat_id().to_owned()), chat);
    assert_eq!(
        read(cx, |s| s.items.clone()),
        vec![
            Item::User("書生という人間中で".into()),
            Item::Assistant("吾輩は猫である。名前はまだ無い。どこで生れたか".into()),
        ]
    );

    world.reply(text_reply("しかしその当時は何という考もなかった"));
    say(cx, window, &pane, "時々我々を捕えて煮て食う");
    let system = world.sent()[1].2["system"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(system.contains("獰悪"), "{system}");
    assert!(!system.contains("書生"), "{system}");
    assert_eq!(read(cx, |s| s.chat_id().to_owned()), chat);
}

#[gpui_kit::test]
fn an_enabled_plugin_runs_once_for_an_added_task_and_once_for_its_completion(
    cx: &mut TestAppContext,
) {
    use malakt_mahoz::plugins;
    use malakt_plugins::{shelf, Approval};

    start(cx);
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("q7xk2mvp");
    std::fs::create_dir(&folder).unwrap();
    let request = json!({"name": "create_task", "args": {"title": "名前はまだ無い"}}).to_string();
    let stores: String = request
        .bytes()
        .enumerate()
        .map(|(i, b)| {
            format!("(call $store (i64.add (local.get $p) (i64.const {i})) (i32.const {b}))")
        })
        .collect();
    let wasm = format!(
        r#"(module
            (import "extism:host/env" "alloc" (func $alloc (param i64) (result i64)))
            (import "extism:host/env" "store_u8" (func $store (param i64 i32)))
            (import "extism:host/user" "call_tool" (func $call (param i64) (result i64)))
            (func (export "event") (result i32) (local $p i64)
              (local.set $p (call $alloc (i64.const {})))
              {stores}
              (drop (call $call (local.get $p)))
              (i32.const 0)))"#,
        request.len()
    );
    std::fs::write(folder.join("plugin.wasm"), wat::parse_str(wasm).unwrap()).unwrap();
    let about = "id = \"q7xk2mvp\"\nname = \"h3nd8wzr\"\nversion = \"1\"\napi = 1\n\
                 permissions = [\"write\"]\nevents = [\"added\", \"completed\"]\n";
    std::fs::write(folder.join("plugin.toml"), about).unwrap();
    let folders = serde_json::to_string(&[root.path().display().to_string()]).unwrap();
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let s = &mut db.store;
            s.set_setting(plugins::SETTING_DEFAULT, Some("off"))
                .unwrap();
            s.set_setting(plugins::SETTING_DIRS, Some(&folders))
                .unwrap();
        });
        plugins::refresh(cx);
        let approved = plugins::get(cx)
            .found
            .plugins
            .iter()
            .map(|p| (p.manifest.id.clone(), Approval::of(p)))
            .collect();
        db::shared(cx).update(cx, |db, _| {
            shelf::save_approved(&mut db.store, &approved).unwrap();
        });
        plugins::refresh(cx);
    });
    let made = |cx: &mut TestAppContext| {
        all_tasks(cx)
            .iter()
            .filter(|t| t.title == "名前はまだ無い")
            .count()
    };
    let hand = |cx: &mut TestAppContext, expected: usize| {
        session(cx).update(cx, |s, cx| s.hand_task_events(cx));
        for _ in 0..500 {
            cx.run_until_parked();
            if made(cx) == expected {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
            cx.executor().advance_clock(Duration::from_millis(100));
        }
        for _ in 0..10 {
            cx.executor().advance_clock(Duration::from_millis(100));
            cx.run_until_parked();
        }
        assert_eq!(made(cx), expected);
    };
    hand(cx, 0);
    let task = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store
                .create_task(None, &TaskDraft::titled("吾輩は猫である"))
                .unwrap()
        })
    });
    hand(cx, 1);
    hand(cx, 1);
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store
                .set_task_status(&task.id, Status::Completed)
                .unwrap();
        })
    });
    hand(cx, 2);
    hand(cx, 2);
}

#[gpui_kit::test]
fn a_repeat_lights_only_the_main_bot_while_another_is_picked(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let helper = store.create_ai_bot("t7xq3hvk", "").unwrap().id;
    let world = start_keyed(cx, store, "k");
    let session = session(cx);
    cx.update(|cx| session.update(cx, |s, cx| s.set_bot(&helper, cx)));
    cx.run_until_parked();
    world.write_until_stopped("名前はまだ無い。");
    repeated_copy(cx, "捕えて煮て食うという話で");
    cx.update(|cx| db::shared(cx).update(cx, |_, cx| cx.notify()));
    for _ in 0..1000 {
        while cx.executor().tick() {}
        if read(cx, |s| s.busy) {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let (lit, talking, main) = cx.update(|cx| {
        let store = &db::shared(cx).read(cx).store;
        let bots = store.ai_bots().unwrap();
        let main = store.main_ai_bot().unwrap().id;
        let s = session.read(cx);
        (s.lit_bots(&bots, Some(&main), cx), s.talking(), main)
    });
    cx.update(|cx| session.update(cx, |s, cx| s.stop(cx)));
    world.writing.store(false, Ordering::SeqCst);
    cx.run_until_parked();
    assert_eq!(lit.into_iter().collect::<Vec<_>>(), vec![main]);
    assert!(!talking);
}

fn open_services(cx: &mut TestAppContext, window: AnyWindowHandle) {
    click(cx, window, "ai-pick-model");
    click(cx, window, "ai-pick-service");
}

#[gpui_kit::test]
fn only_a_refused_sign_in_offers_to_sign_in_from_the_terminal(cx: &mut TestAppContext) {
    let (world, window, _view, pane) = chat(cx, "k");
    world.fail("q7xk2mvp");
    say(cx, window, &pane, "どこで生れたか");
    wait(cx, "とんと見当がつかぬ", |s| {
        !s.busy && s.items.len() >= 2
    });
    assert!(visible(cx, window, ("ai-again", 1usize)));
    assert!(!found(cx, window, ("ai-sign-in", 1usize)));

    let name = malakt_ai::provider::Compat::AGENTS[0].name;
    world.fail(&format!(
        "{name} にサインインしていません。ターミナルで {name} を開いてサインインしてください"
    ));
    say(cx, window, &pane, "名前はまだ無い");
    wait(cx, "薄暗いじめじめ", |s| {
        !s.busy && s.items.len() >= 4
    });
    assert!(visible(cx, window, ("ai-sign-in", 3usize)));
    assert!(!found(cx, window, ("ai-again", 1usize)));
}

#[gpui_kit::test]
fn a_routine_field_name_sits_level_with_its_control(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let workspace = store.create_workspace(None, "q7xk2mvp").unwrap().id;
    let _world = start_keyed(cx, store, "sk-ant-1");
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.open_workspace_routines(&workspace, window, cx)
        });
    });
    click(cx, window, "routine-add");
    cx.run_until_parked();
    press(cx, window, "escape");
    click(cx, window, ("routine-fold", 0usize));
    cx.run_until_parked();
    level(cx, window, &[("field-bot".into(), "routine-bot".into())]);
}

fn scroll_into_editor(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str) {
    for step in 0..80 {
        let mut seen = false;
        ui(cx, window, |window, _| {
            let area = window.find("ai-editor-body").bounds();
            seen = window.try_find(id).is_some_and(|e| {
                let at = e.bounds();
                e.visible() && at.top() >= area.top() && at.bottom() <= area.bottom()
            });
        });
        if seen {
            return;
        }
        let way = if step < 40 { -40. } else { 40. };
        ui(cx, window, |window, cx| {
            window.scroll(
                "ai-editor-body",
                gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(way))),
                cx,
            )
        });
    }
    panic!("could not scroll {id} into view");
}

#[gpui_kit::test]
fn a_webhook_routine_is_written_copied_advised_and_deleted_from_its_settings(
    cx: &mut TestAppContext,
) {
    start_keyed(cx, Store::open_in_memory().unwrap(), "sk-ant-1");
    let workspace = new_workspace(cx, None, "吾輩は猫である");
    let (window, view) = open(cx, wide());
    let routine = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let store = &db::shared(cx).read(cx).store;
            store.routines(Some(&workspace)).unwrap().first().cloned()
        })
    };
    let settings = |cx: &mut TestAppContext| {
        ui(cx, window, |window, cx| {
            view.update(cx, |v, cx| {
                v.open_workspace_routines(&workspace, window, cx)
            })
        });
        if !routine_shown_open(cx, window) && found(cx, window, ("routine-fold", 0usize)) {
            click(cx, window, ("routine-fold", 0usize));
        }
    };

    settings(cx);
    click(cx, window, "routine-add");
    cx.run_until_parked();
    click(cx, window, "routine-name");
    press(cx, window, "secondary-a");
    input(cx, window, "q7xk2mvp");
    scroll_into_editor(cx, window, "routine-prompt");
    click(cx, window, "routine-prompt");
    input(cx, window, "名前はまだ無い。");
    scroll_into_editor(cx, window, "routine-hook");
    click(cx, window, "routine-hook");
    cx.run_until_parked();
    scroll_into_editor(cx, window, "routine-hook-copy");
    click(cx, window, "routine-hook-copy");
    let id = routine(cx).unwrap().id;
    let copied = cx
        .read_from_clipboard()
        .and_then(|item| item.text())
        .unwrap();
    assert!(copied.starts_with("http://"), "{copied}");
    assert!(copied.ends_with(&format!("/webhook/{id}?key=")), "{copied}");

    click(cx, window, "dialog-close");
    let made = routine(cx).unwrap();
    assert_eq!(
        (made.name.as_str(), made.prompt.as_str(), made.hook),
        ("q7xk2mvp", "名前はまだ無い。", true)
    );
    settings(cx);
    scroll_into_editor(cx, window, "routine-hook");
    ui(cx, window, |window, _| {
        assert_eq!(window.find("routine-hook").checked(), Some(true));
    });

    let advise = |cx: &mut TestAppContext, fix: &str| {
        cx.run_until_parked();
        cx.update(|cx| {
            db::shared(cx).update(cx, |db, cx| {
                let now = db.store.routine(&id).unwrap();
                db.store.want_advice(&now).unwrap();
                let judged = malakt_core::advice::Judged {
                    expects: Vec::new(),
                    advice: Some(malakt_core::advice::Advice {
                        risk: "w5c8hz4n".into(),
                        fix: fix.into(),
                    }),
                };
                db.store.advised(&now, Some(judged)).unwrap();
                cx.notify();
            })
        });
        cx.run_until_parked();
    };
    advise(cx, "どこで生れたか");
    scroll_into_editor(cx, window, "routine-advice-take");
    click(cx, window, "routine-advice-take");
    cx.run_until_parked();
    assert_eq!(routine(cx).unwrap().prompt, "どこで生れたか");
    assert!(!found(cx, window, "routine-advice"));

    advise(cx, "とんと見当がつかぬ");
    scroll_into_editor(cx, window, "routine-advice-close");
    click(cx, window, "routine-advice-close");
    cx.run_until_parked();
    assert!(!found(cx, window, "routine-advice"));
    click(cx, window, "dialog-close");
    assert_eq!(routine(cx).unwrap().prompt, "どこで生れたか");

    settings(cx);
    scroll_into_editor(cx, window, "routine-hook");
    click(cx, window, "routine-hook");
    cx.run_until_parked();
    assert!(!routine(cx).unwrap().hook);
    assert!(!found(cx, window, "routine-hook-copy"));

    scroll_into_editor(cx, window, "routine-name");
    click(cx, window, ("routine-fold", 0usize));
    assert!(!routine_shown_open(cx, window));
    ui(cx, window, |window, cx| {
        use gpui_kit::test::TestEventExt;
        let center = window.find(("routine", 0usize)).bounds().center();
        window.pointer_move(center, None, cx);
    });
    click(cx, window, ("routine-delete", 0usize));
    assert!(routine(cx).is_none());
    click(cx, window, "dialog-close");
    settings(cx);
    assert!(!found(cx, window, ("routine", 0usize)));
}

fn ai_switch(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    view: &Entity<MainView>,
    id: &'static str,
    flip: bool,
) -> bool {
    open_section(
        cx,
        window,
        view,
        malakt_mahoz::state::CustomizeSection::AiBehavior,
    );
    if flip {
        click(cx, window, id);
        cx.run_until_parked();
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

#[gpui_kit::test]
fn the_switches_of_the_ai_behavior_stay_flipped_after_a_restart(
    first: &mut TestAppContext,
    second: &mut TestAppContext,
) {
    let ids = ["ai-arrange", "ai-track", "ai-browser-links", "ai-auto"];
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("q7xk2mvp.sqlite3");
    let launch = |cx: &mut TestAppContext| {
        start_with(cx, Store::open(&path).unwrap());
        open(cx, size(px(1600.), px(2000.)))
    };

    let (window, view) = launch(first);
    let mut flipped = Vec::new();
    for id in ids {
        let before = ai_switch(first, window, &view, id, false);
        let after = ai_switch(first, window, &view, id, true);
        assert_ne!(after, before, "{id}");
        flipped.push(after);
    }

    let (window, view) = launch(second);
    for (id, on) in ids.into_iter().zip(flipped) {
        assert_eq!(ai_switch(second, window, &view, id, false), on, "{id}");
        assert_ne!(ai_switch(second, window, &view, id, true), on, "{id}");
    }
}

#[gpui_kit::test]
fn the_experimental_switch_is_offered_for_claude_code_only(cx: &mut TestAppContext) {
    agents_do_not_start(cx);
    start(cx);
    let (window, view) = open(cx, size(px(1600.), px(2000.)));
    let shown = |cx: &mut TestAppContext| {
        open_section(
            cx,
            window,
            &view,
            malakt_mahoz::state::CustomizeSection::AiModel,
        );
        found(cx, window, "ai-claude-quota")
    };
    assert!(!shown(cx));
    click(cx, window, "dialog-close");
    let claude = *Provider::ALL
        .iter()
        .find(|p| p.as_str() == "acp-claude")
        .unwrap();
    let shared = session(cx);
    cx.update(|cx| shared.update(cx, |s, cx| s.set_provider(claude, cx)));
    cx.run_until_parked();
    assert!(shown(cx));
    assert_eq!(setting(cx, "ai.claude_quota"), None);
    click(cx, window, "ai-claude-quota");
    cx.run_until_parked();
    assert_eq!(setting(cx, "ai.claude_quota").as_deref(), Some("1"));
}

fn scoped_settings(
    cx: &mut TestAppContext,
    section: malakt_mahoz::state::CustomizeSection,
) -> (AnyWindowHandle, String) {
    start(cx);
    without_default_skills(cx);
    let workspace = new_workspace(cx, None, "q7xk2mvp");
    let (window, view) = open(cx, size(px(1600.), px(2000.)));
    open_section(cx, window, &view, section);
    (window, workspace)
}

fn pick_scope(cx: &mut TestAppContext, window: AnyWindowHandle, menu: &'static str, label: &str) {
    click(cx, window, menu);
    pick_menu_item(cx, window, label);
    cx.run_until_parked();
}

#[gpui_kit::test]
fn the_skill_scope_menu_saves_the_open_skill_and_lists_each_scope(cx: &mut TestAppContext) {
    let section = malakt_mahoz::state::CustomizeSection::AiSkills;
    let (window, workspace) = scoped_settings(cx, section);
    let menu = "ai-skills-scope";
    let names = |cx: &mut TestAppContext, scope: Option<&str>| {
        skills_in(cx, scope)
            .into_iter()
            .map(|skill| skill.name)
            .collect::<Vec<_>>()
    };

    pick_scope(cx, window, menu, "q7xk2mvp");
    click(cx, window, "ai-skill-add");
    cx.run_until_parked();
    ui(cx, window, |window, _| window.activate_window());
    input(cx, window, "w5c8hz4n");
    pick_scope(cx, window, menu, "すべてのワークスペース");
    assert_eq!(names(cx, Some(&workspace)), ["w5c8hz4n"]);
    assert!(names(cx, None).is_empty());
    assert!(!found(cx, window, ("ai-skill", 0usize)));

    pick_scope(cx, window, menu, "q7xk2mvp");
    assert!(found(cx, window, ("ai-skill", 0usize)));
}

#[gpui_kit::test]
fn the_routine_scope_menu_saves_the_open_routine_and_lists_each_scope(cx: &mut TestAppContext) {
    let section = malakt_mahoz::state::CustomizeSection::AiRoutines;
    let (window, workspace) = scoped_settings(cx, section);
    let menu = "routines-scope";
    let names = |cx: &mut TestAppContext, scope: Option<&str>| {
        cx.update(|cx| db::shared(cx).read(cx).store.routines(scope).unwrap())
            .into_iter()
            .map(|routine| routine.name)
            .collect::<Vec<_>>()
    };

    pick_scope(cx, window, menu, "q7xk2mvp");
    click(cx, window, "routine-add");
    cx.run_until_parked();
    click(cx, window, "routine-name");
    press(cx, window, "secondary-a");
    input(cx, window, "w5c8hz4n");
    pick_scope(cx, window, menu, "未所属");
    assert_eq!(names(cx, Some(&workspace)), ["w5c8hz4n"]);
    assert!(names(cx, None).is_empty());
    assert!(!found(cx, window, ("routine", 0usize)));

    pick_scope(cx, window, menu, "q7xk2mvp");
    assert!(found(cx, window, ("routine", 0usize)));
}

#[gpui_kit::test]
fn the_schedule_scope_menu_saves_the_open_schedule_and_lists_each_scope(cx: &mut TestAppContext) {
    let section = malakt_mahoz::state::CustomizeSection::AiSchedules;
    let (window, workspace) = scoped_settings(cx, section);
    let menu = "schedules-scope";
    let titles = |cx: &mut TestAppContext, scope: Option<&str>| {
        schedules_in(cx, scope)
            .into_iter()
            .map(|schedule| schedule.title)
            .collect::<Vec<_>>()
    };

    pick_scope(cx, window, menu, "q7xk2mvp");
    click(cx, window, "schedule-add");
    cx.run_until_parked();
    ui(cx, window, |window, _| window.activate_window());
    input(cx, window, "w5c8hz4n");
    pick_scope(cx, window, menu, "未所属");
    assert_eq!(titles(cx, Some(&workspace)), ["w5c8hz4n"]);
    assert!(titles(cx, None).is_empty());
    assert!(!found(cx, window, ("schedule", 0usize)));

    pick_scope(cx, window, menu, "q7xk2mvp");
    assert!(found(cx, window, ("schedule", 0usize)));
}

#[gpui_kit::test]
fn the_cancel_buttons_leave_the_saved_key_and_stop_the_sign_in(cx: &mut TestAppContext) {
    let (world, window, _view, pane) = chat(cx, "sk-ant-1");
    open_settings(cx, window, &pane);
    cx.run_until_parked();
    let saved = |world: &World| world.keys.get(Provider::Claude).unwrap();

    reveal(cx, window, "ai-chat", "ai-key-edit");
    click(cx, window, "ai-key-edit");
    input(cx, window, "sk-ant-2");
    reveal(cx, window, "ai-chat", "ai-key-cancel");
    click(cx, window, "ai-key-cancel");
    assert!(!found(cx, window, "ai-key-input"));
    assert_eq!(saved(&world).as_deref(), Some("sk-ant-1"));
    click(cx, window, "ai-key-edit");
    press(cx, window, "enter");
    assert_eq!(saved(&world).as_deref(), Some("sk-ant-1"));

    ui(cx, window, |window, cx| {
        window.scroll(
            "ai-chat",
            ScrollDelta::Pixels(point(px(0.), px(10_000.))),
            cx,
        )
    });
    pick_service(cx, window, Provider::ChatGpt);
    cx.run_until_parked();
    let stopped = Arc::new(AtomicBool::new(false));
    let picked = cx.update(|cx| pane.read(cx).settings.read(cx).picked().clone());
    cx.update(|cx| {
        picked.update(cx, |s, cx| {
            s.chatgpt = ai::ChatGptSignIn::Waiting(stopped.clone());
            cx.notify();
        })
    });
    cx.run_until_parked();
    reveal(cx, window, "ai-chat", "ai-chatgpt-cancel");
    click(cx, window, "ai-chatgpt-cancel");
    assert!(stopped.load(Ordering::SeqCst));
}

#[gpui_kit::test]
fn a_reply_stopped_while_written_is_followed_by_a_new_send(cx: &mut TestAppContext) {
    let (world, window, _view, pane) = chat(cx, "k");
    let session = session(cx);
    for (round, text) in ["q7xk1", "y9fz2"].into_iter().enumerate() {
        world.write_until_stopped("名前はまだ無い。");
        cx.update(|cx| {
            session.update(cx, |s, cx| {
                assert!(s.send(text, String::new(), cx));
            })
        });
        for _ in 0..1000 {
            while cx.executor().tick() {}
            if read(cx, |s| s.streaming.is_some()) {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(read(cx, |s| s.busy), "{text}");
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click("ai-stop", cx);
        })
        .unwrap();
        world.writing.store(false, Ordering::SeqCst);
        cx.run_until_parked();
        assert!(read(cx, |s| !s.busy && s.streaming.is_none()), "{text}");

        world.reply(text_reply("吾輩は猫である。"));
        say(cx, window, &pane, "w4kd3");
        wait(cx, text, |s| !s.busy);
        assert_eq!(world.sent().len(), round * 2 + 2, "{text}");
        assert_eq!(
            read(cx, |s| s.items.last().cloned()),
            Some(Item::Assistant("吾輩は猫である。".into())),
            "{text}"
        );
    }
    let asked = world.sent().last().unwrap().2["messages"].to_string();
    for text in ["q7xk1", "y9fz2"] {
        assert!(asked.contains(text), "{asked}");
    }
}

#[gpui_kit::test]
fn a_failed_send_goes_again_on_the_model_picked_after_it(cx: &mut TestAppContext) {
    let (world, window, _view, pane) = chat(cx, "k");
    world.fail("どこで生れたか");
    say(cx, window, &pane, "q7xk1");
    wait(cx, "とんと見当がつかぬ", |s| !s.busy);
    let failed = world.sent().last().unwrap().2["model"].clone();
    assert_eq!(failed, json!(Provider::Claude.models()[0]));

    click(cx, window, "ai-pick-model");
    press_keys(cx, window, &["down", "enter"]);
    for text in ["y9fz2", "w4kd3"] {
        world.reply(text_reply("名前はまだ無い。"));
        say(cx, window, &pane, text);
        wait(cx, text, |s| !s.busy);
        let body = world.sent().last().unwrap().2.clone();
        assert_eq!(body["model"], json!(Provider::Claude.models()[1]));
        let asked = body["messages"].to_string();
        assert!(asked.contains("q7xk1") && asked.contains(text), "{asked}");
    }
}

#[gpui_kit::test]
fn the_periodic_check_switch_stays_flipped_after_closing_the_settings_and_after_a_restart(
    first: &mut TestAppContext,
    second: &mut TestAppContext,
) {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("q7xk2mvp.sqlite3");
    let launch = |cx: &mut TestAppContext| {
        start_with(cx, Store::open(&path).unwrap());
        open(cx, size(px(1600.), px(2000.)))
    };
    let shown =
        |cx: &mut TestAppContext, window: AnyWindowHandle, view: &Entity<MainView>, flip: bool| {
            open_section(
                cx,
                window,
                view,
                malakt_mahoz::state::CustomizeSection::AiGithub,
            );
            if flip {
                click(cx, window, "ai-watch");
                cx.run_until_parked();
            }
            let mut on = None;
            ui(cx, window, |window, _| {
                on = window.find("ai-watch").checked();
            });
            click(cx, window, "dialog-close");
            on.unwrap()
        };

    let (window, view) = launch(first);
    let before = shown(first, window, &view, false);
    assert_eq!(shown(first, window, &view, true), !before);
    assert_eq!(shown(first, window, &view, false), !before);

    let (window, view) = launch(second);
    assert_eq!(shown(second, window, &view, false), !before);
    assert_eq!(shown(second, window, &view, true), before);
}

#[gpui_kit::test]
fn a_send_after_a_failed_attach_goes_on_the_model_picked_for_it(cx: &mut TestAppContext) {
    let (world, window, _view, pane) = chat(cx, "k");
    let dir = tempfile::tempdir().unwrap();
    let kept = dir.path().join("y9fz2.txt");
    std::fs::write(&kept, "吾輩は猫である。").unwrap();
    let missing = dir.path().join("q7xk2mvp.txt");
    drop_files(cx, window, vec![kept, missing]);
    wait(cx, "添付の失敗", |s| {
        s.error.as_ref().is_some_and(|e| e.contains("q7xk2mvp.txt"))
            && s.files.len() == 1
            && !s.files_loading()
    });

    click(cx, window, "ai-pick-model");
    press_keys(cx, window, &["down", "enter"]);
    for text in ["w4kd3", "m2pv4"] {
        world.reply(text_reply("名前はまだ無い。"));
        say(cx, window, &pane, text);
        wait(cx, text, |s| !s.busy);
        let body = world.sent().last().unwrap().2.clone();
        assert_eq!(body["model"], json!(Provider::Claude.models()[1]));
        let asked = body["messages"].to_string();
        assert!(
            asked.contains("吾輩は猫である。") && asked.contains(text),
            "{asked}"
        );
        assert!(!asked.contains("q7xk2mvp"), "{asked}");
    }
    assert_eq!(world.sent().len(), 2);
    assert!(read(cx, |s| s.files.is_empty()));
}
