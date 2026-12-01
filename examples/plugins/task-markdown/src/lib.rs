//! 見本のプラグイン: タスク（とサブタスク）や、ワークスペースの未完了のタスクを、
//! Markdown のチェックリストにしてクリップボードに入れる。
//!
//! プラグインが足せるものを 1 つずつ使う。
//!
//! - コマンド（`command`）: タスクとワークスペースの右クリックの「Markdown でコピー」
//! - 設定（`settings`）: チェックリストに期限を付けるか、チェックリストの見出し、進み具合の印
//! - 詳細の欄（`field`）: サブタスクの進み具合
//! - 一覧の列（`column`）: 完了したサブタスクの数
//! - AI と MCP のツール（`tool`）: タスクを Markdown のチェックリストにする

use extism_pdk::*;
use serde::Deserialize;
use serde_json::{json, Map, Value};

#[host_fn]
extern "ExtismHost" {
    fn call_tool(request: String) -> String;
}

#[derive(Deserialize)]
struct Request {
    command: String,
    task_id: Option<String>,
    workspace_id: Option<String>,
    #[serde(default)]
    settings: Value,
}

/// アプリのツールを呼ぶ。返事の `ok` を返し、`error` ならそのまま失敗にする。
fn app(name: &str, args: Value) -> Result<Value, Error> {
    let request = json!({"name": name, "args": args}).to_string();
    let reply: Value = serde_json::from_str(&unsafe { call_tool(request)? })?;
    match reply.get("error").and_then(Value::as_str) {
        Some(error) => Err(Error::msg(error.to_owned())),
        None => Ok(reply["ok"].clone()),
    }
}

fn done(task: &Value) -> bool {
    matches!(task["status"].as_str(), Some("completed" | "cancelled"))
}

/// 設定「期限を付ける」。決めていなければ付ける。
fn with_due(settings: &Value) -> bool {
    settings.get("due").and_then(Value::as_bool).unwrap_or(true)
}

fn line(task: &Value, indent: &str, due: bool) -> String {
    let mark = if done(task) { "x" } else { " " };
    let title = task["title"].as_str().unwrap_or_default();
    match task["due"].as_str().filter(|d| due && !d.is_empty()) {
        Some(due) => format!("{indent}- [{mark}] {title}（期限 {due}）"),
        None => format!("{indent}- [{mark}] {title}"),
    }
}

/// 設定「見出し」。書いていれば、チェックリストの前に `## 見出し` を付ける。
fn heading(settings: &Value) -> Vec<String> {
    match settings
        .get("heading")
        .and_then(Value::as_str)
        .map(str::trim)
    {
        Some(text) if !text.is_empty() => vec![format!("## {text}")],
        _ => Vec::new(),
    }
}

/// タスクとサブタスクのチェックリスト。
fn checklist(id: &str, settings: &Value) -> Result<Vec<String>, Error> {
    let due = with_due(settings);
    let task = app("get_task", json!({"id": id}))?;
    let mut lines = heading(settings);
    lines.push(line(&task, "", due));
    for sub in task["subtasks"].as_array().into_iter().flatten() {
        lines.push(line(sub, "  ", due));
    }
    Ok(lines)
}

#[plugin_fn]
pub fn command(input: String) -> FnResult<String> {
    let request: Request = serde_json::from_str(&input)?;
    let due = with_due(&request.settings);
    let lines = match request.command.as_str() {
        "copy" => {
            let id = request
                .task_id
                .ok_or_else(|| Error::msg("タスクがありません"))?;
            checklist(&id, &request.settings)?
        }
        "copy-workspace" => {
            let id = request
                .workspace_id
                .ok_or_else(|| Error::msg("ワークスペースがありません"))?;
            let found = app("list_tasks", json!({"workspace_id": id}))?;
            let mut lines = heading(&request.settings);
            lines.extend(
                found["tasks"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|t| line(t, "", due)),
            );
            lines
        }
        other => return Err(Error::msg(format!("知らないコマンドです: {other}")).into()),
    };
    let count = lines.len();
    Ok(
        json!({"copy": lines.join("\n"), "notice": format!("{count} 行をコピーしました")})
            .to_string(),
    )
}

/// サブタスクの数と、完了した数。
fn subtask_count(task: &Value) -> (usize, usize) {
    let subs = task["subtasks"].as_array().cloned().unwrap_or_default();
    let finished = subs.iter().filter(|s| done(s)).count();
    (finished, subs.len())
}

#[derive(Deserialize)]
struct FieldRequest {
    field: String,
    task_id: String,
    #[serde(default)]
    settings: Value,
}

#[plugin_fn]
pub fn field(input: String) -> FnResult<String> {
    let request: FieldRequest = serde_json::from_str(&input)?;
    if request.field != "progress" {
        return Err(Error::msg(format!("知らない欄です: {}", request.field)).into());
    }
    let task = app("get_task", json!({"id": request.task_id}))?;
    let (finished, all) = subtask_count(&task);
    if all == 0 {
        // サブタスクがなければ、欄を出さない
        return Ok(json!({"markdown": null}).to_string());
    }
    // 設定「進み具合の印」: 1 文字目が完了、2 文字目が未完了
    let marks: Vec<char> = request.settings["bar"]
        .as_str()
        .unwrap_or("■□")
        .chars()
        .collect();
    let (on, off) = match marks.as_slice() {
        [on, off] => (*on, *off),
        _ => ('■', '□'),
    };
    let filled = finished * 10 / all;
    let bar: String = std::iter::repeat_n(on, filled)
        .chain(std::iter::repeat_n(off, 10 - filled))
        .collect();
    Ok(json!({"markdown": format!("{bar} **{finished} / {all}** 件が完了")}).to_string())
}

#[derive(Deserialize)]
struct ColumnRequest {
    column: String,
    task_ids: Vec<String>,
}

#[plugin_fn]
pub fn column(input: String) -> FnResult<String> {
    let request: ColumnRequest = serde_json::from_str(&input)?;
    if request.column != "subtasks" {
        return Err(Error::msg(format!("知らない列です: {}", request.column)).into());
    }
    let mut values = Map::new();
    for id in request.task_ids {
        let task = app("get_task", json!({"id": id}))?;
        let (finished, all) = subtask_count(&task);
        if all > 0 {
            values.insert(id, json!(format!("{finished}/{all}")));
        }
    }
    Ok(json!({"values": values}).to_string())
}

#[derive(Deserialize)]
struct ToolRequest {
    tool: String,
    args: Value,
    #[serde(default)]
    settings: Value,
}

#[plugin_fn]
pub fn tool(input: String) -> FnResult<String> {
    let request: ToolRequest = serde_json::from_str(&input)?;
    if request.tool != "checklist" {
        return Err(Error::msg(format!("知らないツールです: {}", request.tool)).into());
    }
    let id = request.args["task_id"]
        .as_str()
        .ok_or_else(|| Error::msg("task_id が必要です"))?;
    let lines = checklist(id, &request.settings)?;
    Ok(json!({"markdown": lines.join("\n")}).to_string())
}
