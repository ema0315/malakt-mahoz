#[cfg(feature = "compiled")]
mod compiled;
pub mod interpreted;

use malakt_words::{mark, say};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{json, Value};

use crate::discover::Found;
use crate::files::{self, Files};
use crate::manifest::Permission;
use crate::web::{self, Web};

pub const TIMEOUT: Duration = Duration::from_secs(5);
pub const MEMORY_PAGES: u32 = 1024;
pub const EXPORT: &str = "command";
pub const EXPORT_FIELD: &str = "field";
pub const EXPORT_COLUMN: &str = "column";
pub const EXPORT_TOOL: &str = "tool";
pub const EXPORT_WATCH: &str = "watch";
pub const EXPORT_EVENT: &str = "event";
pub const HOST_CALL_TOOL: &str = "call_tool";
pub const HOST_REQUEST: &str = "request";
pub const HOST_READ_FILE: &str = "read_file";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Request {
    pub command: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<String>,
    pub settings: Value,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcome {
    pub notice: Option<String>,
    pub copy: Option<String>,
}

pub type CallTool = Box<dyn FnMut(&str, &Value) -> Result<String, String> + Send>;

const MAX_OUTCOME_CHARS: usize = 100_000;

pub fn outcome(text: &str) -> Result<Outcome, String> {
    if text.trim().is_empty() {
        return Ok(Outcome::default());
    }
    let value: Value =
        serde_json::from_str(text).map_err(|e| say!("結果が JSON ではありません: {e}", e))?;
    let object = value
        .as_object()
        .ok_or(say!("結果は JSON のオブジェクトにしてください"))?;
    let field = |key: &str| -> Result<Option<String>, String> {
        match object.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(s)) if s.chars().count() > MAX_OUTCOME_CHARS => Err(say!(
                "結果の {key} が長すぎます（{MAX_OUTCOME_CHARS} 文字まで）",
                key,
                MAX_OUTCOME_CHARS
            )),
            Some(Value::String(s)) => Ok(Some(s.clone())),
            Some(other) => Err(say!(
                "結果の {key} は文字列にしてください: {other}",
                key,
                other
            )),
        }
    };
    if let Some(key) = object
        .keys()
        .find(|k| !["notice", "copy"].contains(&k.as_str()))
    {
        return Err(say!("結果に知らない項目 {key} があります", key));
    }
    Ok(Outcome {
        notice: field("notice")?,
        copy: field("copy")?,
    })
}

fn answer(call: &mut CallTool, input: &str) -> String {
    let request = match serde_json::from_str::<Value>(input) {
        Ok(request) => request,
        Err(error) => {
            let why = say!("call_tool の入力が JSON ではありません: {error}", error);
            return json!({"error": why}).to_string();
        }
    };
    let Some(name) = request["name"].as_str() else {
        return json!({"error": say!("call_tool の入力に name がありません")}).to_string();
    };
    let args = request.get("args").cloned().unwrap_or_else(|| json!({}));
    match call(name, &args) {
        Ok(text) => {
            json!({"ok": serde_json::from_str::<Value>(&text).unwrap_or(Value::String(text))})
        }
        Err(error) => json!({"error": error}),
    }
    .to_string()
}

fn missing(export: &str) -> String {
    say!("プラグインに関数 {export} がありません", export)
}

pub fn field_markdown(text: &str) -> Result<Option<String>, String> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    let value: Value =
        serde_json::from_str(text).map_err(|e| say!("結果が JSON ではありません: {e}", e))?;
    let object = value
        .as_object()
        .ok_or(say!("結果は JSON のオブジェクトにしてください"))?;
    if let Some(key) = object.keys().find(|k| k.as_str() != "markdown") {
        return Err(say!("結果に知らない項目 {key} があります", key));
    }
    match object.get("markdown") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if s.chars().count() > MAX_OUTCOME_CHARS => Err(say!(
            "結果の markdown が長すぎます（{MAX_OUTCOME_CHARS} 文字まで）",
            MAX_OUTCOME_CHARS
        )),
        Some(Value::String(s)) if s.trim().is_empty() => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(other) => Err(say!(
            "結果の markdown は文字列にしてください: {other}",
            other
        )),
    }
}

pub fn watch_state(text: &str) -> Result<Option<String>, String> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    let value: Value =
        serde_json::from_str(text).map_err(|e| say!("結果が JSON ではありません: {e}", e))?;
    let object = value
        .as_object()
        .ok_or(say!("結果は JSON のオブジェクトにしてください"))?;
    if let Some(key) = object.keys().find(|k| k.as_str() != "state") {
        return Err(say!("結果に知らない項目 {key} があります", key));
    }
    match object.get("state") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if s.is_empty() => Ok(None),
        Some(Value::String(s)) if s.chars().count() > MAX_OUTCOME_CHARS => Err(say!(
            "結果の state が長すぎます（{MAX_OUTCOME_CHARS} 文字まで）",
            MAX_OUTCOME_CHARS
        )),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(other) => Err(say!("結果の state は文字列にしてください: {other}", other)),
    }
}

const MAX_CELL_CHARS: usize = 200;

pub fn column_values(text: &str) -> Result<std::collections::BTreeMap<String, String>, String> {
    if text.trim().is_empty() {
        return Ok(Default::default());
    }
    let value: Value =
        serde_json::from_str(text).map_err(|e| say!("結果が JSON ではありません: {e}", e))?;
    let object = value
        .as_object()
        .ok_or(say!("結果は JSON のオブジェクトにしてください"))?;
    if let Some(key) = object.keys().find(|k| k.as_str() != "values") {
        return Err(say!("結果に知らない項目 {key} があります", key));
    }
    let mut out = std::collections::BTreeMap::new();
    match object.get("values") {
        None | Some(Value::Null) => {}
        Some(Value::Object(values)) => {
            for (id, cell) in values {
                match cell {
                    Value::Null => {}
                    Value::String(s) if s.chars().count() > MAX_CELL_CHARS => {
                        return Err(say!(
                            "結果の values の {id} が長すぎます（{MAX_CELL_CHARS} 文字まで）",
                            id,
                            MAX_CELL_CHARS
                        ))
                    }
                    Value::String(s) => {
                        out.insert(id.clone(), s.clone());
                    }
                    other => {
                        return Err(say!(
                            "結果の values の {id} は文字列にしてください: {other}",
                            id,
                            other
                        ))
                    }
                }
            }
        }
        Some(other) => {
            return Err(say!(
                "結果の values は、タスクの ID ごとの文字のオブジェクトにしてください: {other}",
                other
            ))
        }
    }
    Ok(out)
}

const MAX_TOOL_CHARS: usize = 400_000;

pub fn tool_result(text: &str) -> Result<String, String> {
    if text.chars().count() > MAX_TOOL_CHARS {
        return Err(say!(
            "結果が長すぎます（{MAX_TOOL_CHARS} 文字まで）",
            MAX_TOOL_CHARS
        ));
    }
    Ok(if text.trim().is_empty() {
        "{}".to_owned()
    } else {
        text.to_owned()
    })
}

pub fn run_command(
    found: &Found,
    approved: &str,
    request: &Request,
    call: CallTool,
) -> Result<Outcome, String> {
    let input = serde_json::to_value(request).map_err(|e| e.to_string())?;
    outcome(&run_export(found, approved, EXPORT, &input, call)?)
}

pub fn run_export(
    found: &Found,
    approved: &str,
    export: &str,
    input: &Value,
    call: CallTool,
) -> Result<String, String> {
    let code = found.code(approved)?;
    let web = web::to(reached(found, export));
    let files = files::to(granted(found, export));
    call_wasm_with(code, export, input, call, web, files, TIMEOUT)
}

fn asked_for(export: &str) -> bool {
    [EXPORT, EXPORT_TOOL, EXPORT_WATCH, EXPORT_EVENT].contains(&export)
}

fn reached(found: &Found, export: &str) -> Vec<String> {
    match asked_for(export) {
        true => found.manifest.hosts.clone(),
        false => Vec::new(),
    }
}

fn granted(found: &Found, export: &str) -> Vec<std::path::PathBuf> {
    match asked_for(export) && found.manifest.allows(Permission::Files) {
        true => found.granted.clone(),
        false => Vec::new(),
    }
}

pub fn call_wasm(
    wasm: Vec<u8>,
    export: &str,
    input: &Value,
    call: CallTool,
    limit: Duration,
) -> Result<String, String> {
    let (web, files) = (web::to(Vec::new()), files::to(Vec::new()));
    call_wasm_with(wasm, export, input, call, web, files, limit)
}

pub fn call_wasm_with(
    wasm: Vec<u8>,
    export: &str,
    input: &Value,
    mut call: CallTool,
    mut web: Web,
    mut files: Files,
    limit: Duration,
) -> Result<String, String> {
    let budget = Arc::new(Budget::new(limit));
    let paused = budget.clone();
    let call: CallTool = Box::new(move |name, args| {
        paused.pause();
        let result = call(name, args);
        paused.resume();
        result
    });
    let paused = budget.clone();
    let web: Web = Box::new(move |input| {
        paused.pause();
        let result = web(input);
        paused.resume();
        result
    });
    let paused = budget.clone();
    let files: Files = Box::new(move |input| {
        paused.pause();
        let result = files(input);
        paused.resume();
        result
    });
    let input = input.to_string();
    #[cfg(feature = "compiled")]
    let run = compiled::call;
    #[cfg(not(feature = "compiled"))]
    let run = interpreted::call;
    run(wasm, export, &input, call, web, files, &budget)
}

pub struct Budget {
    limit: Duration,
    state: Mutex<Spent>,
    changed: Condvar,
}

#[derive(Default)]
struct Spent {
    used: Duration,
    since: Option<Instant>,
    #[cfg(feature = "compiled")]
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

#[cfg(feature = "compiled")]
const CANCEL_AGAIN: Duration = Duration::from_millis(50);

impl Budget {
    pub fn new(limit: Duration) -> Budget {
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

    fn over(&self) -> bool {
        self.lock().at(Instant::now()) >= self.limit
    }

    #[cfg(feature = "compiled")]
    fn finish(&self) {
        self.lock().done = true;
        self.changed.notify_all();
    }

    #[cfg(feature = "compiled")]
    fn watch(&self, cancel: impl Fn() -> bool) {
        let mut spent = self.lock();
        loop {
            if spent.done {
                return;
            }
            let used = spent.at(Instant::now());
            let wait = if used >= self.limit {
                if !cancel() {
                    return;
                }
                CANCEL_AGAIN
            } else if spent.since.is_some() {
                self.limit - used
            } else {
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

pub enum Asked {
    Call(String, Value, Sender<Result<String, String>>),
    Done(Result<String, String>),
}

pub fn start(
    found: &Found,
    approved: &str,
    export: &str,
    input: &Value,
) -> Result<Receiver<Asked>, String> {
    let (tx, rx) = channel();
    let calls = tx.clone();
    let (found, approved, input) = (found.clone(), approved.to_owned(), input.clone());
    let export = export.to_owned();
    let told = malakt_words::held();
    std::thread::Builder::new()
        .name(format!("plugin {}", found.manifest.id))
        .spawn(move || {
            let call: CallTool = Box::new(move |name, args| {
                let (reply, answer) = channel();
                calls
                    .send(Asked::Call(name.to_owned(), args.clone(), reply))
                    .map_err(|_| say!("呼んだ側が止まりました").to_owned())?;
                answer
                    .recv()
                    .map_err(|_| say!("呼んだ側が止まりました").to_owned())?
            });
            let result = told.run(|| run_export(&found, &approved, &export, &input, call));
            let _ = tx.send(Asked::Done(result));
        })
        .map_err(|e| say!("プラグインを動かすスレッドを作れませんでした: {e}", e))?;
    Ok(rx)
}

pub const STOPPED: &str = mark!("プラグインが途中で止まりました");
pub const CRASHED: &str = mark!("プラグインの実行中にエラーが起きました");

pub fn run_here(
    found: &Found,
    approved: &str,
    export: &str,
    input: &Value,
    mut serve: impl FnMut(&str, &Value) -> Result<String, String>,
) -> Result<String, String> {
    let asked = start(found, approved, export, input)?;
    loop {
        match asked.recv() {
            Ok(Asked::Call(name, args, reply)) => {
                let _ = reply.send(serve(&name, &args));
            }
            Ok(Asked::Done(result)) => return result,
            Err(_) => return Err(malakt_words::tell(STOPPED).into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::{Arc, Mutex};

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
    fn allowed_paths_reach_only_asking_functions_of_plugins_that_read_files() {
        let mut found = example();
        found.granted = vec![std::path::PathBuf::from("/q7xk2mvp")];
        assert!(granted(&found, EXPORT_TOOL).is_empty());
        found.manifest.permissions.push(Permission::Files);
        assert_eq!(granted(&found, EXPORT_TOOL), found.granted);
        assert!(granted(&found, EXPORT_FIELD).is_empty());
    }

    #[test]
    fn the_example_reads_through_the_app_tools() {
        let found = example();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let seen = calls.clone();
        let call: CallTool = Box::new(move |name, args| {
            seen.lock().unwrap().push((name.to_owned(), args.clone()));
            Ok(json!({
                "title": "ここで始め",
                "status": "in_process",
                "due": "2026-12-01",
                "subtasks": [{"title": "いと", "status": "completed"}],
            })
            .to_string())
        });
        let got = run_command(&found, &found.hash, &request("copy"), call).unwrap();
        assert_eq!(
            got.copy.as_deref(),
            Some("- [ ] ここで始め（期限 2026-12-01）\n  - [x] いと")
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
                    {"title": "じが", "status": "not_started", "due": "2026-12-01"},
                ],
            })
            .to_string())
        });
        let got = run_command(&found, &found.hash, &request("copy-workspace"), call).unwrap();
        assert_eq!(
            got.copy.as_deref(),
            Some("- [x] 会場\n- [ ] じが（期限 2026-12-01）")
        );
    }

    #[test]
    fn tool_failures_and_changed_files_stop_the_command() {
        let found = example();
        let refuse: CallTool = Box::new(|name, _| Err(format!("{name} は使えません")));
        let error = run_command(&found, &found.hash, &request("copy"), refuse).unwrap_err();
        assert!(error.contains("get_task は使えません"), "{error}");
        let never: CallTool = Box::new(|_, _| panic!("けは記憶し"));
        let error = run_command(&found, "other", &request("copy"), never).unwrap_err();
        assert!(error.contains("もう一度有効に"), "{error}");
        let unknown: CallTool = Box::new(|_, _| Ok("{}".into()));
        let error = run_command(&found, &found.hash, &request("nope"), unknown).unwrap_err();
        assert!(error.contains("知らないコマンド"), "{error}");
    }

    fn task_with_subtasks() -> String {
        json!({
            "title": "ここで始め",
            "status": "in_process",
            "due": "2026-12-01",
            "subtasks": [
                {"title": "いと", "status": "completed"},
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
        let text = run_export(
            &found,
            &found.hash,
            EXPORT_TOOL,
            &json!({"tool": "checklist", "args": {"task_id": "t1"}, "settings": {"due": false, "heading": " たしかも "}}),
            get(),
        )
        .unwrap();
        let result: Value = serde_json::from_str(&tool_result(&text).unwrap()).unwrap();
        assert_eq!(
            result["markdown"],
            "## たしかも\n- [ ] ここで始め\n  - [x] いと\n  - [ ] 画像"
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
            panic!("けは記憶し")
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
        assert_eq!(watch_state("").unwrap(), None);
        assert_eq!(watch_state(r#"{"state": null}"#).unwrap(), None);
        assert_eq!(watch_state(r#"{"state": ""}"#).unwrap(), None);
        assert_eq!(
            watch_state(r#"{"state": "w4n9zt"}"#).unwrap().as_deref(),
            Some("w4n9zt")
        );
        assert!(watch_state(r#"{"state": 1}"#).is_err());
    }

    #[test]
    fn a_tool_result_is_taken_up_to_the_length_the_refusal_names() {
        let longest = "a".repeat(400_000);
        assert_eq!(tool_result(&longest).unwrap(), longest);
        assert!(tool_result(&format!("{longest}a")).is_err());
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

    #[test]
    fn a_watch_state_is_taken_up_to_its_limit() {
        let told = |length: usize| watch_state(&json!({"state": "w".repeat(length)}).to_string());
        let most = told(MAX_OUTCOME_CHARS).unwrap().unwrap();
        assert_eq!(most.len(), MAX_OUTCOME_CHARS);
        assert!(told(MAX_OUTCOME_CHARS + 1).is_err());
    }
}
