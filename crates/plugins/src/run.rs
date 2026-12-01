//! プラグインの WASM を動かす（Extism）。
//!
//! プラグインが出す関数は 4 つで、使うものだけを出せばよい。
//!
//! - `command`: メニューのコマンド。入力は [`Request`] の JSON、出力は [`Outcome`] の JSON
//! - `field`: タスクの詳細の欄。入力は `{"field", "task_id", "settings"}`、出力は `{"markdown"}`（[`field_markdown`]）
//! - `column`: 一覧の列。入力は `{"column", "task_ids", "settings"}`、出力は `{"values": {ID: 文字}}`（[`column_values`]）
//! - `tool`: AI と MCP のツール。入力は `{"tool", "args", "settings"}`、出力はそのまま結果として返す
//!
//! `settings` は、設定の「プラグイン」で決めた値（[`crate::Manifest::values`]）。
//! プラグインからアプリを操作するのは、ホストの関数 `call_tool` だけ。
//! 入力は `{"name": "<ツール>", "args": {…}}`、返事は `{"ok": <結果>}` か `{"error": "<文>"}`。
//! ツールは MCP と同じもの（api/data.tsp）で、使えるかどうかはアプリが権限で決める。
//!
//! ファイルとネットワークには触れられない。WASI は付ける（TinyGo や JavaScript の PDK が使う）が、
//! フォルダーを渡さず、ネットワークも許さないので、使えるのは時計と乱数くらい。HTTP の関数は付けない
//! （extism の http の機能を入れていない）。1 回の呼び出しは
//! [`TIMEOUT`] とメモリ [`MEMORY_PAGES`] までで、超えたら止める。時間は、プラグインが `call_tool` で
//! アプリの返事を待っている間を数えない（[`Budget`]）。コンパイルしたもののキャッシュは
//! ディスクに置かない。

use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use extism::{CurrentPlugin, Function, Manifest as Wasms, PluginBuilder, UserData, Val, Wasm, PTR};
use serde::Serialize;
use serde_json::{json, Value};

use crate::discover::{self, Found};
use crate::manifest;

/// 1 回のコマンドにかけられる時間（アプリのツールの返事を待つ間は数えない）。
pub const TIMEOUT: Duration = Duration::from_secs(5);
/// 使えるメモリ（64 KiB のページの数）。1024 で 64 MiB。
pub const MEMORY_PAGES: u32 = 1024;
/// メニューのコマンドで呼ぶ関数。
pub const EXPORT: &str = "command";
/// タスクの詳細の欄で呼ぶ関数。
pub const EXPORT_FIELD: &str = "field";
/// 一覧の列で呼ぶ関数。
pub const EXPORT_COLUMN: &str = "column";
/// AI と MCP のツールで呼ぶ関数。
pub const EXPORT_TOOL: &str = "tool";
/// アプリを操作するホストの関数。
pub const HOST_CALL_TOOL: &str = "call_tool";

/// コマンドを呼ぶときにプラグインへ渡すもの。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Request {
    pub command: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<String>,
    /// 設定の値
    pub settings: Value,
}

/// コマンドの結果。どれも省ける。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcome {
    /// 画面に出す知らせ（数秒で消える）
    pub notice: Option<String>,
    /// クリップボードに入れる文字
    pub copy: Option<String>,
}

/// プラグインから呼ばれたツールを実行するもの。結果は AI に渡すのと同じ JSON の文字列。
pub type CallTool = Box<dyn FnMut(&str, &Value) -> Result<String, String> + Send>;

/// 結果の文字の上限。
const MAX_OUTCOME_CHARS: usize = 100_000;

pub fn outcome(text: &str) -> Result<Outcome, String> {
    if text.trim().is_empty() {
        return Ok(Outcome::default());
    }
    let value: Value =
        serde_json::from_str(text).map_err(|e| format!("結果が JSON ではありません: {e}"))?;
    let object = value
        .as_object()
        .ok_or("結果は JSON のオブジェクトにしてください")?;
    let field = |key: &str| -> Result<Option<String>, String> {
        match object.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(s)) if s.chars().count() > MAX_OUTCOME_CHARS => Err(format!(
                "結果の {key} が長すぎます（{MAX_OUTCOME_CHARS} 文字まで）"
            )),
            Some(Value::String(s)) => Ok(Some(s.clone())),
            Some(other) => Err(format!("結果の {key} は文字列にしてください: {other}")),
        }
    };
    if let Some(key) = object
        .keys()
        .find(|k| !["notice", "copy"].contains(&k.as_str()))
    {
        return Err(format!("結果に知らない項目 {key} があります"));
    }
    Ok(Outcome {
        notice: field("notice")?,
        copy: field("copy")?,
    })
}

fn call_tool(
    plugin: &mut CurrentPlugin,
    inputs: &[Val],
    outputs: &mut [Val],
    data: UserData<CallTool>,
) -> Result<(), extism::Error> {
    let input: String = plugin.memory_get_val(&inputs[0])?;
    let reply = match serde_json::from_str::<Value>(&input) {
        Ok(request) => match request.get("name").and_then(Value::as_str) {
            Some(name) => {
                let args = request.get("args").cloned().unwrap_or_else(|| json!({}));
                let call = data.get()?;
                let mut call = call
                    .lock()
                    .map_err(|_| extism::Error::msg("call_tool を呼べません"))?;
                match call(name, &args) {
                    // ツールの結果は JSON の文字列。JSON でなければ文字列のまま渡す
                    Ok(text) => {
                        json!({"ok": serde_json::from_str::<Value>(&text).unwrap_or(Value::String(text))})
                    }
                    Err(error) => json!({"error": error}),
                }
            }
            None => json!({"error": "call_tool の入力に name がありません"}),
        },
        Err(error) => json!({"error": format!("call_tool の入力が JSON ではありません: {error}")}),
    };
    let handle = plugin.memory_new(reply.to_string())?;
    outputs[0] = plugin.memory_to_val(handle);
    Ok(())
}

/// 欄の出力を読む。空なら欄を出さない。
pub fn field_markdown(text: &str) -> Result<Option<String>, String> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    let value: Value =
        serde_json::from_str(text).map_err(|e| format!("結果が JSON ではありません: {e}"))?;
    let object = value
        .as_object()
        .ok_or("結果は JSON のオブジェクトにしてください")?;
    if let Some(key) = object.keys().find(|k| k.as_str() != "markdown") {
        return Err(format!("結果に知らない項目 {key} があります"));
    }
    match object.get("markdown") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if s.chars().count() > MAX_OUTCOME_CHARS => Err(format!(
            "結果の markdown が長すぎます（{MAX_OUTCOME_CHARS} 文字まで）"
        )),
        Some(Value::String(s)) if s.trim().is_empty() => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(other) => Err(format!("結果の markdown は文字列にしてください: {other}")),
    }
}

/// 列の 1 つの欄の文字の上限。
const MAX_CELL_CHARS: usize = 200;

/// 列の出力を読む。タスクの ID ごとの文字。
pub fn column_values(text: &str) -> Result<std::collections::BTreeMap<String, String>, String> {
    if text.trim().is_empty() {
        return Ok(Default::default());
    }
    let value: Value =
        serde_json::from_str(text).map_err(|e| format!("結果が JSON ではありません: {e}"))?;
    let object = value
        .as_object()
        .ok_or("結果は JSON のオブジェクトにしてください")?;
    if let Some(key) = object.keys().find(|k| k.as_str() != "values") {
        return Err(format!("結果に知らない項目 {key} があります"));
    }
    let mut out = std::collections::BTreeMap::new();
    match object.get("values") {
        None | Some(Value::Null) => {}
        Some(Value::Object(values)) => {
            for (id, cell) in values {
                match cell {
                    Value::Null => {}
                    Value::String(s) if s.chars().count() > MAX_CELL_CHARS => {
                        return Err(format!(
                            "結果の values の {id} が長すぎます（{MAX_CELL_CHARS} 文字まで）"
                        ))
                    }
                    Value::String(s) => {
                        out.insert(id.clone(), s.clone());
                    }
                    other => {
                        return Err(format!(
                            "結果の values の {id} は文字列にしてください: {other}"
                        ))
                    }
                }
            }
        }
        Some(other) => {
            return Err(format!(
                "結果の values は、タスクの ID ごとの文字のオブジェクトにしてください: {other}"
            ))
        }
    }
    Ok(out)
}

/// ツールの結果の文字の上限。
const MAX_TOOL_CHARS: usize = 400_000;

/// ツールの出力を、AI に返す文字にする。空なら `{}`。
pub fn tool_result(text: &str) -> Result<String, String> {
    if text.chars().count() > MAX_TOOL_CHARS {
        return Err(format!("結果が長すぎます（{MAX_TOOL_CHARS} 文字まで）"));
    }
    Ok(if text.trim().is_empty() {
        "{}".to_owned()
    } else {
        text.to_owned()
    })
}

/// コマンドを 1 回実行する。`approved` は承認したときのハッシュ。ファイルがそのあとで変わっていれば動かさない。
pub fn run_command(
    found: &Found,
    approved: &str,
    request: &Request,
    call: CallTool,
) -> Result<Outcome, String> {
    let input = serde_json::to_value(request).map_err(|e| e.to_string())?;
    outcome(&run_export(found, approved, EXPORT, &input, call)?)
}

/// WASM の関数 `export` を 1 回呼び、出力の文字を返す。`approved` は承認したときのハッシュ。
/// ファイルがそのあとで変わっていれば動かさない。
pub fn run_export(
    found: &Found,
    approved: &str,
    export: &str,
    input: &Value,
    call: CallTool,
) -> Result<String, String> {
    let toml = std::fs::read(found.dir.join(manifest::FILE))
        .map_err(|e| format!("{} を読めませんでした: {e}", manifest::FILE))?;
    let wasm = std::fs::read(found.wasm_path())
        .map_err(|e| format!("{} を読めませんでした: {e}", found.manifest.wasm))?;
    if discover::hash(&toml, &wasm) != approved {
        return Err("有効にしたあとで、プラグインのファイルが変わりました。設定の「プラグイン」でもう一度有効にしてください".into());
    }
    call_wasm(wasm, export, input, call, TIMEOUT)
}

/// WASM の `export` を呼ぶ。プラグインが自分で動いた時間が `limit` を超えたら止める（"timeout"）。
fn call_wasm(
    wasm: Vec<u8>,
    export: &str,
    input: &Value,
    mut call: CallTool,
    limit: Duration,
) -> Result<String, String> {
    let budget = Arc::new(Budget::new(limit));
    // アプリの返事を待つ間（画面のスレッドが忙しい、テストで時計を進めていない）は、時間を止める
    let paused = budget.clone();
    let call: CallTool = Box::new(move |name, args| {
        paused.pause();
        let result = call(name, args);
        paused.resume();
        result
    });
    let wasms = Wasms::new([Wasm::data(wasm)]).with_memory_max(MEMORY_PAGES);
    let function = Function::new(HOST_CALL_TOOL, [PTR], [PTR], UserData::new(call), call_tool);
    let mut plugin = PluginBuilder::new(wasms)
        .with_wasi(true)
        .with_cache_disabled()
        .with_functions([function])
        .build()
        .map_err(|e| format!("プラグインを読み込めませんでした: {e}"))?;
    if !plugin.function_exists(export) {
        return Err(format!("プラグインに関数 {export} がありません"));
    }
    let cancel = plugin.cancel_handle();
    let watching = budget.clone();
    let watch = std::thread::Builder::new()
        .name("plugin timeout".into())
        .spawn(move || watching.watch(|| cancel.cancel().is_ok()))
        .map_err(|e| format!("プラグインの時間を測るスレッドを作れませんでした: {e}"))?;
    budget.resume();
    let input = input.to_string();
    let result = plugin
        .call::<&str, &str>(export, &input)
        .map(str::to_owned)
        .map_err(|e| format!("{e}"));
    budget.finish();
    // 測るスレッドは、終わりの印を見てすぐ抜ける。止まっていても結果は変わらない
    if watch.join().is_err() {
        return Err("プラグインの時間を測るスレッドが止まりました".into());
    }
    result
}

/// プラグインが自分で動いた時間。`call_tool` でアプリの返事を待つ間は数えない。
struct Budget {
    limit: Duration,
    state: Mutex<Spent>,
    changed: Condvar,
}

#[derive(Default)]
struct Spent {
    /// 止めるまでに数えた時間
    used: Duration,
    /// 数えている途中なら、数え始めた時刻
    since: Option<Instant>,
    done: bool,
}

impl Spent {
    fn at(&self, now: Instant) -> Duration {
        self.used
            + self
                .since
                .map_or(Duration::ZERO, |s| now.saturating_duration_since(s))
    }
}

/// 上限を超えたあと、止める知らせを送り直す間隔。呼び出しが始まる前に送った知らせは
/// 届かない（extism が呼び出しを覚える前）ので、終わるまで送り続ける。
const CANCEL_AGAIN: Duration = Duration::from_millis(50);

impl Budget {
    fn new(limit: Duration) -> Budget {
        Budget {
            limit,
            state: Mutex::new(Spent::default()),
            changed: Condvar::new(),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Spent> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn resume(&self) {
        let mut spent = self.lock();
        spent.since.get_or_insert_with(Instant::now);
        self.changed.notify_all();
    }

    fn pause(&self) {
        let mut spent = self.lock();
        if let Some(since) = spent.since.take() {
            spent.used += since.elapsed();
        }
        self.changed.notify_all();
    }

    fn finish(&self) {
        self.lock().done = true;
        self.changed.notify_all();
    }

    /// 終わるまで見張り、上限を超えたら `cancel` を呼ぶ（終わるまで間を置いて呼び直す）。
    fn watch(&self, cancel: impl Fn() -> bool) {
        let mut spent = self.lock();
        loop {
            if spent.done {
                return;
            }
            let used = spent.at(Instant::now());
            let wait = if used >= self.limit {
                // 送れなければ（extism の時計がもうない）、止める手段がない
                if !cancel() {
                    return;
                }
                CANCEL_AGAIN
            } else if spent.since.is_some() {
                self.limit - used
            } else {
                // 待っている間は時間が進まない。再開か終わりの知らせで起きる
                self.limit
            };
            spent = self
                .changed
                .wait_timeout(spent, wait)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }
}

/// [`run_export`] を別のスレッドで動かし、プラグインが呼んだツールは、呼んだこのスレッドで
/// `serve` に実行させる。データベースを持つ側（MCP のサーバーなど）が、同じスレッドのまま使う。
pub fn run_here(
    found: &Found,
    approved: &str,
    export: &'static str,
    input: &Value,
    mut serve: impl FnMut(&str, &Value) -> Result<String, String>,
) -> Result<String, String> {
    enum Msg {
        Call(
            String,
            Value,
            std::sync::mpsc::Sender<Result<String, String>>,
        ),
        Done(Result<String, String>),
    }
    let (tx, rx) = std::sync::mpsc::channel::<Msg>();
    let calls = tx.clone();
    let (found, approved, input) = (found.clone(), approved.to_owned(), input.clone());
    std::thread::Builder::new()
        .name(format!("plugin {}", found.manifest.id))
        .spawn(move || {
            let call: CallTool = Box::new(move |name, args| {
                let (reply, answer) = std::sync::mpsc::channel();
                calls
                    .send(Msg::Call(name.to_owned(), args.clone(), reply))
                    .map_err(|_| "呼んだ側が止まりました".to_owned())?;
                answer
                    .recv()
                    .map_err(|_| "呼んだ側が止まりました".to_owned())?
            });
            let result = run_export(&found, &approved, export, &input, call);
            // 呼んだ側がもう待っていなければ、返す先がない
            let _ = tx.send(Msg::Done(result));
        })
        .map_err(|e| format!("プラグインを動かすスレッドを作れませんでした: {e}"))?;
    loop {
        match rx.recv() {
            Ok(Msg::Call(name, args, reply)) => {
                // プラグインのスレッドが先に終わっていたら、返す先がない
                let _ = reply.send(serve(&name, &args));
            }
            Ok(Msg::Done(result)) => return result,
            Err(_) => return Err("プラグインが途中で止まりました".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::{Arc, Mutex};

    /// 見本のプラグイン（examples/plugins/task-markdown）
    fn example() -> Found {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/plugins/task-markdown");
        let found = crate::discover(&[crate::Folder {
            path: dir.parent().unwrap().to_owned(),
            from: crate::Source::Setting,
        }]);
        assert!(found.problems.is_empty(), "{:?}", found.problems);
        found
            .plugins
            .into_iter()
            .find(|p| p.manifest.id == "task-markdown")
            .unwrap()
    }

    fn request(command: &str) -> Request {
        Request {
            command: command.into(),
            task_id: Some("t1".into()),
            workspace_id: Some("w1".into()),
            settings: json!({}),
        }
    }

    #[test]
    fn the_example_reads_through_the_app_tools() {
        let found = example();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let seen = calls.clone();
        let call: CallTool = Box::new(move |name, args| {
            seen.lock().unwrap().push((name.to_owned(), args.clone()));
            Ok(json!({
                "title": "深く自覚す",
                "status": "in_process",
                "due": "2026-12-01",
                "subtasks": [{"title": "禍が", "status": "completed"}],
            })
            .to_string())
        });
        let got = run_command(&found, &found.hash, &request("copy"), call).unwrap();
        assert_eq!(
            got.copy.as_deref(),
            Some("- [ ] 深く自覚す（期限 2026-12-01）\n  - [x] 禍が")
        );
        assert_eq!(got.notice.as_deref(), Some("2 行をコピーしました"));
        assert_eq!(
            *calls.lock().unwrap(),
            [("get_task".to_owned(), json!({"id": "t1"}))]
        );
    }

    #[test]
    fn the_example_lists_a_workspace() {
        let found = example();
        let call: CallTool = Box::new(|name, args| {
            assert_eq!(name, "list_tasks");
            assert_eq!(*args, json!({"workspace_id": "w1"}));
            Ok(json!({
                "total": 2,
                "shown": 2,
                "tasks": [
                    {"title": "会場", "status": "completed"},
                    {"title": "勅を", "status": "not_started", "due": "2026-12-01"},
                ],
            })
            .to_string())
        });
        let got = run_command(&found, &found.hash, &request("copy-workspace"), call).unwrap();
        assert_eq!(
            got.copy.as_deref(),
            Some("- [x] 会場\n- [ ] 勅を（期限 2026-12-01）")
        );
    }

    #[test]
    fn tool_failures_and_changed_files_stop_the_command() {
        let found = example();
        let refuse: CallTool = Box::new(|name, _| Err(format!("{name} は使えません")));
        let error = run_command(&found, &found.hash, &request("copy"), refuse).unwrap_err();
        assert!(error.contains("get_task は使えません"), "{error}");
        let never: CallTool = Box::new(|_, _| panic!("がこれを行"));
        let error = run_command(&found, "other", &request("copy"), never).unwrap_err();
        assert!(error.contains("もう一度有効に"), "{error}");
        let unknown: CallTool = Box::new(|_, _| Ok("{}".into()));
        let error = run_command(&found, &found.hash, &request("nope"), unknown).unwrap_err();
        assert!(error.contains("知らないコマンド"), "{error}");
    }

    fn task_with_subtasks() -> String {
        json!({
            "title": "深く自覚す",
            "status": "in_process",
            "due": "2026-12-01",
            "subtasks": [
                {"title": "禍が", "status": "completed"},
                {"title": "画像", "status": "not_started"},
            ],
        })
        .to_string()
    }

    #[test]
    fn the_example_fills_a_field_a_column_and_a_tool() {
        let found = example();
        let get: fn() -> CallTool = || {
            Box::new(|name, args| {
                assert_eq!(name, "get_task");
                match args["id"].as_str() {
                    Some("t1") => Ok(task_with_subtasks()),
                    Some(_) => Ok(json!({"title": "x", "status": "not_started"}).to_string()),
                    None => Err("id がない".into()),
                }
            })
        };
        let text = run_export(
            &found,
            &found.hash,
            EXPORT_FIELD,
            &json!({"field": "progress", "task_id": "t1", "settings": {}}),
            get(),
        )
        .unwrap();
        assert_eq!(
            field_markdown(&text).unwrap().as_deref(),
            Some("■■■■■□□□□□ **1 / 2** 件が完了")
        );
        // 設定の印で描く
        let text = run_export(
            &found,
            &found.hash,
            EXPORT_FIELD,
            &json!({"field": "progress", "task_id": "t1", "settings": {"bar": "●○"}}),
            get(),
        )
        .unwrap();
        assert_eq!(
            field_markdown(&text).unwrap().as_deref(),
            Some("●●●●●○○○○○ **1 / 2** 件が完了")
        );
        // サブタスクがなければ、欄を出さない
        let text = run_export(
            &found,
            &found.hash,
            EXPORT_FIELD,
            &json!({"field": "progress", "task_id": "t2", "settings": {}}),
            get(),
        )
        .unwrap();
        assert_eq!(field_markdown(&text).unwrap(), None);
        let text = run_export(
            &found,
            &found.hash,
            EXPORT_COLUMN,
            &json!({"column": "subtasks", "task_ids": ["t1", "t2"], "settings": {}}),
            get(),
        )
        .unwrap();
        assert_eq!(
            column_values(&text).unwrap(),
            [("t1".to_owned(), "1/2".to_owned())].into()
        );
        // 設定で期限を外す
        let text = run_export(
            &found,
            &found.hash,
            EXPORT_TOOL,
            &json!({"tool": "checklist", "args": {"task_id": "t1"}, "settings": {"due": false, "heading": " する日本 "}}),
            get(),
        )
        .unwrap();
        let result: Value = serde_json::from_str(&tool_result(&text).unwrap()).unwrap();
        assert_eq!(
            result["markdown"],
            "## する日本\n- [ ] 深く自覚す\n  - [x] 禍が\n  - [ ] 画像"
        );
    }

    #[test]
    fn tools_run_on_the_calling_thread() {
        let found = example();
        let here = std::thread::current().id();
        let mut calls = 0;
        let text = run_here(
            &found,
            &found.hash,
            EXPORT_TOOL,
            &json!({"tool": "checklist", "args": {"task_id": "t1"}, "settings": {"due": true}}),
            |name, _| {
                assert_eq!(std::thread::current().id(), here);
                assert_eq!(name, "get_task");
                calls += 1;
                Ok(task_with_subtasks())
            },
        )
        .unwrap();
        assert_eq!(calls, 1);
        assert!(text.contains("（期限 2026-12-01）"), "{text}");
        let error = run_here(&found, "other", EXPORT_TOOL, &json!({}), |_, _| {
            panic!("がこれを行")
        })
        .unwrap_err();
        assert!(error.contains("もう一度有効に"), "{error}");
    }

    #[test]
    fn fields_and_columns_are_read_strictly() {
        assert_eq!(field_markdown("").unwrap(), None);
        assert_eq!(field_markdown(r#"{"markdown": "  "}"#).unwrap(), None);
        assert!(field_markdown(r#"{"markdown": 1}"#).is_err());
        assert!(field_markdown(r#"{"text": "x"}"#)
            .unwrap_err()
            .contains("text"));
        assert_eq!(
            column_values(r#"{"values": {"a": "1", "b": null}}"#).unwrap(),
            [("a".to_owned(), "1".to_owned())].into()
        );
        assert!(column_values(r#"{"values": {"a": 1}}"#).is_err());
        assert!(column_values(r#"{"values": []}"#).is_err());
        assert!(
            column_values(&format!(r#"{{"values": {{"a": "{}"}}}}"#, "x".repeat(201))).is_err()
        );
        assert_eq!(tool_result(" ").unwrap(), "{}");
    }

    #[test]
    fn outcomes_are_read_strictly() {
        assert_eq!(outcome("").unwrap(), Outcome::default());
        let got = outcome(r#"{"notice": "済み", "copy": null}"#).unwrap();
        assert_eq!(got.notice.as_deref(), Some("済み"));
        assert_eq!(got.copy, None);
        assert!(outcome("[]").is_err());
        assert!(outcome(r#"{"notice": 1}"#).is_err());
        assert!(outcome(r#"{"open": "x"}"#).unwrap_err().contains("open"));
    }

    /// 止まらないプラグインは、上限で止まり "timeout" になる。
    #[test]
    fn a_plugin_that_never_returns_is_stopped() {
        let wat =
            r#"(module (func (export "command") (result i32) (loop $l (br $l)) (i32.const 0)))"#;
        let call: CallTool = Box::new(|_, _| Err("あるわれ".into()));
        let started = Instant::now();
        let error = call_wasm(
            wat.as_bytes().to_vec(),
            EXPORT,
            &json!({}),
            call,
            Duration::from_millis(300),
        )
        .unwrap_err();
        assert_eq!(error, "timeout");
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "{:?}",
            started.elapsed()
        );
    }

    /// アプリがツールの返事に時間をかけても（画面のスレッドが忙しいなど）、プラグインの時間には
    /// 数えず、止めない。
    #[test]
    fn waiting_for_the_app_is_not_counted() {
        let found = example();
        let wasm = std::fs::read(found.wasm_path()).unwrap();
        let slow: CallTool = Box::new(|name, args| {
            assert_eq!(name, "get_task");
            assert_eq!(args["id"], "t1");
            std::thread::sleep(Duration::from_millis(600));
            Ok(task_with_subtasks())
        });
        let text = call_wasm(
            wasm,
            EXPORT_FIELD,
            &json!({"field": "progress", "task_id": "t1", "settings": {}}),
            slow,
            Duration::from_millis(300),
        )
        .unwrap();
        assert_eq!(
            field_markdown(&text).unwrap().as_deref(),
            Some("■■■■■□□□□□ **1 / 2** 件が完了")
        );
    }

    #[test]
    fn spent_time_stops_while_paused() {
        let start = Instant::now();
        let mut spent = Spent {
            since: Some(start),
            ..Spent::default()
        };
        assert_eq!(
            spent.at(start + Duration::from_secs(2)),
            Duration::from_secs(2)
        );
        // 2 秒で止め、3 秒待ってから再開
        spent.used = Duration::from_secs(2);
        spent.since = None;
        assert_eq!(
            spent.at(start + Duration::from_secs(5)),
            Duration::from_secs(2)
        );
        spent.since = Some(start + Duration::from_secs(5));
        assert_eq!(
            spent.at(start + Duration::from_secs(6)),
            Duration::from_secs(3)
        );
    }
}
