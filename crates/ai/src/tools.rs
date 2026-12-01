//! AI がタスクを読み書きするためのツール。

use std::path::PathBuf;

use malakt_core::bots::{AiBot, BotPatch};
use malakt_core::rules::{AiRule, Apply, RulePatch};
use malakt_core::view::Priority;
use malakt_core::{
    when, Comment, DueRule, Person, Role, Roles, Scope, Status, Store, Task, TaskDraft, TaskFilter,
    Workspace,
};
use serde_json::{json, Value};

use crate::api::{self, Group};
use crate::shell::Shell;
use crate::wire::ToolDef;

/// GitHub のリンクの中身を取りに行くツール。実行は画面の側（シェルに出す）。
pub const GITHUB_FETCH: &str = "github_fetch";
/// GitHub 以外の Git ホスティングと Subversion のリンクの中身を取りに行くツール。実行は画面の側（シェルに出す）。
pub const REPO_FETCH: &str = "repo_fetch";
/// Slack のリンクの中身を取りに行くツール。実行は画面の側（シェルに出す）。
pub const SLACK_FETCH: &str = "slack_fetch";
/// シェルでコマンドを実行するツール。実行は画面の側（毎回、確認を出す）。
pub const RUN_SHELL: &str = "run_shell";
pub use crate::agent::{ASK_BOT, RUN_AGENT, RUN_AGENTS};
/// `add_comment` の `session_id` から、アプリが調べた会話を入れる引数。
pub const AGENT_RUN_ARG: &str = "agent_run";

const LIST_LIMIT: usize = 200;
/// `get_task` で返す変更履歴の数。
const CHANGES_LIMIT: usize = 30;
/// `list_workspaces` で、ワークスペースごとに添える新しいタスク名の数（入れ先を決めるため）。
const RECENT_TITLES: usize = 8;

/// `get_workspace` で返すタスクとサブワークスペースの数。
const WORKSPACE_TASKS: usize = 150;
const WORKSPACE_SUBS: usize = 100;
/// `get_workspace` の結果の文字数の上限。超える分のタスクは載せず、件数だけを返す。
pub const WORKSPACE_CHARS: usize = 40_000;
/// `get_workspace` の一覧に載せる、タスクの説明の文字数。
const WORKSPACE_DESCRIPTION: usize = 200;

/// ワークスペースごとの、ターミナルを始めるフォルダーの保存先。
pub fn workspace_dir_key(workspace: &str) -> String {
    format!("term.dir.{workspace}")
}

/// 設定に書いたフォルダーやファイル。先頭の `~` はホームに読み替える。
pub fn expand_dir(text: &str) -> PathBuf {
    let text = text.trim();
    let rest = text
        .strip_prefix('~')
        .filter(|rest| rest.is_empty() || rest.starts_with(['/', '\\']));
    match (rest, dirs::home_dir()) {
        (Some(rest), Some(home)) => home.join(rest.trim_start_matches(['/', '\\'])),
        _ => PathBuf::from(text),
    }
}

/// RACI の説明。ツールの説明（api/data.tsp）とシステムの指示で同じ文を使う。
const RACI: &str = "R=実行責任者、A=説明責任者（1 つのタスクに 1 人まで）、C=相談先、I=報告先";

/// AI に見せるツールの一覧。定義は api/data.tsp。
pub fn definitions() -> Vec<ToolDef> {
    api::definitions(Group::Data)
}

fn mark(name: &str, pick: fn(&api::Tool) -> bool) -> bool {
    api::tool(Group::Data, name).is_some_and(pick)
}

/// 実行の前にユーザーの確認が要るツールか（api/data.tsp の `@confirm`）。
pub fn needs_confirmation(name: &str) -> bool {
    mark(name, |t| t.confirm)
}

/// データベースを書き換えるツールか（api/data.tsp の `@writes`）。1 回の呼び出しを、元に戻す 1 つの段にする。
pub fn writes(name: &str) -> bool {
    mark(name, |t| t.writes)
}

/// アプリの中の AI にだけ渡すツールか（api/data.tsp の `@inAppOnly`）。MCP とコマンドには出さない。
pub fn in_app_only(name: &str) -> bool {
    mark(name, |t| t.in_app_only)
}

/// `add_comment` に添える、エージェントの CLI の会話。`session_id` から、アプリが `agent_run` に
/// 会話の中身（CLI・シェル・フォルダー）を入れて渡す。
fn agent_run_arg(args: &Value) -> Result<Option<malakt_core::AgentRun>, String> {
    match args.get(AGENT_RUN_ARG) {
        Some(run) => serde_json::from_value(run.clone())
            .map(Some)
            .map_err(|e| format!("{AGENT_RUN_ARG} を読めません: {e}")),
        None if optional(args, "session_id").is_some_and(|id| !id.is_empty()) => {
            Err("session_id は、このアプリの AI bot が run_agent で頼んだ会話にだけ使えます".into())
        }
        None => Ok(None),
    }
}

/// 予想工数の引数。null か空で `Some(None)`、なければ `None`。
fn estimate_arg(
    args: &Value,
    key: &str,
) -> Result<Option<Option<malakt_core::estimate::Estimate>>, String> {
    use malakt_core::estimate::{read, Reading};
    match args.get(key) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(Value::String(text)) => match read(text) {
            Reading::Empty => Ok(Some(None)),
            Reading::Value(e) => Ok(Some(Some(e))),
            Reading::Unreadable => Err(format!("{key} が読めません: {text}")),
        },
        Some(other) => Err(format!("{key} は文字列か null です: {other}")),
    }
}

/// 所要時間の基準の引数。null で `Some(None)`、なければ `None`。
fn basis_arg(
    args: &Value,
    key: &str,
) -> Result<Option<Option<malakt_core::timing::Basis>>, String> {
    use malakt_core::timing::{Basis, EndBasis, StartBasis};
    match args.get(key) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(v) => {
            let part = |name: &str| v.get(name).and_then(Value::as_str).unwrap_or_default();
            let start = StartBasis::parse(part("start"))
                .ok_or_else(|| format!("{key}.start が正しくありません: {v}"))?;
            let end = EndBasis::parse(part("end"))
                .ok_or_else(|| format!("{key}.end が正しくありません: {v}"))?;
            Ok(Some(Some(Basis::new(start, end))))
        }
    }
}

fn basis_json(basis: Option<malakt_core::timing::Basis>) -> Value {
    match basis {
        Some(b) => json!({"start": b.start.code(), "end": b.end.code(), "text": b.label()}),
        None => Value::Null,
    }
}

/// タスクの所要時間（基準と、数えた区間）。
fn time_json(store: &Store, task: &Task) -> Result<Value, String> {
    use malakt_core::timing;
    let core = |e: malakt_core::Error| e.to_string();
    let workspaces = store.workspaces().map_err(core)?;
    let standard = store.time_basis_standard().map_err(core)?;
    let basis = timing::basis_of(task, &workspaces, standard);
    let me = store
        .people()
        .map_err(core)?
        .into_iter()
        .find(|p| p.is_self)
        .map(|p| p.id);
    let span = timing::span(task, basis, me.as_deref(), malakt_core::now_ms());
    let at = |ms: Option<i64>| ms.map(malakt_core::view::format_datetime);
    Ok(json!({
        "basis": basis_json(Some(basis)),
        "basis_is_own": task.time_basis.is_some(),
        "started_at": at(task.started_at),
        "assigned_at": at(task.assigned_at),
        "completed_at": at(task.completed_at),
        "pr": timing::pr_of(task).map(|pr| json!({
            "url": pr.url,
            "opened_at": malakt_core::view::format_datetime(pr.opened),
            "first_review_at": at(pr.reviewed),
            "merged_at": at(pr.merged),
        })),
        "elapsed": span.map(|s| json!({
            "from": malakt_core::view::format_datetime(s.start),
            "to": if s.running { Value::Null } else { json!(malakt_core::view::format_datetime(s.end)) },
            "running": s.running,
            "minutes": s.ms() / 60_000,
            "text": malakt_core::estimate::elapsed_label(s.ms()),
            "counted_from": s.from.code(),
            "counted_to": s.to.code(),
            "over_estimate": timing::over_estimate(task, Some(s)),
        })),
    }))
}

/// 統計（`get_time_stats`）。
fn stats_json(stats: &malakt_core::timing::Stats) -> Value {
    let text = |ms: Option<i64>| ms.map(malakt_core::estimate::elapsed_label);
    json!({
        "done": stats.done,
        "total": (stats.done > 0).then(|| malakt_core::estimate::elapsed_label(stats.total_ms)),
        "mean": text(stats.mean_ms),
        "median": text(stats.median_ms),
        "longest": text(stats.longest_ms),
        "mean_minutes": stats.mean_ms.map(|m| m / 60_000),
        "estimated": stats.estimated,
        "within_estimate": stats.within,
        "within_percent": stats.within_percent(),
        "actual_percent_of_estimate": stats.actual_percent(),
        "open": stats.open,
        "open_estimated": stats.open_estimated,
        "open_estimate": (stats.open_estimated > 0).then(|| malakt_core::estimate::elapsed_label(stats.open_estimate_ms)),
        "open_over_estimate": stats.open_over,
    })
}

/// 確認に出す文。`shell` は、[`RUN_SHELL`] のコマンドが動くシェル。
pub fn confirmation_text(store: &Store, name: &str, args: &Value, shell: &Shell) -> String {
    match name {
        "delete_task" => {
            let id = args.get("id").and_then(Value::as_str).unwrap_or_default();
            match store.task(id) {
                Ok(task) => format!("タスク「{}」を削除します。元に戻せません。", task.title),
                Err(_) => format!("タスク（ID: {id}）を削除します。元に戻せません。"),
            }
        }
        "delete_workspace" => {
            let id = args.get("id").and_then(Value::as_str).unwrap_or_default();
            match store.workspace(id) {
                Ok(w) => format!(
                    "ワークスペース「{}」を、サブワークスペースとタスクごと削除します。元に戻せません。",
                    w.name
                ),
                Err(_) => format!("ワークスペース（ID: {id}）を削除します。元に戻せません。"),
            }
        }
        "delete_person" => {
            let id = args.get("id").and_then(Value::as_str).unwrap_or_default();
            match person_by_id(store, id) {
                Ok(p) => format!("担当者「{}」を削除します。元に戻せません。", p.name),
                Err(_) => format!("担当者（ID: {id}）を削除します。元に戻せません。"),
            }
        }
        "delete_comment" => {
            let id = args.get("id").and_then(Value::as_str).unwrap_or_default();
            match store.comment(id) {
                Ok(c) => format!(
                    "コメント「{}」を削除します。元に戻せません。",
                    short(&c.body, 40)
                ),
                Err(_) => format!("コメント（ID: {id}）を削除します。元に戻せません。"),
            }
        }
        "delete_attachment" => {
            let id = args.get("id").and_then(Value::as_str).unwrap_or_default();
            match store.attachment(id) {
                Ok(a) => format!("添付「{}」を削除します。元に戻せません。", a.name),
                Err(_) => format!("添付（ID: {id}）を削除します。元に戻せません。"),
            }
        }
        "revoke_tickets" => {
            let id = args
                .get("task_id")
                .and_then(Value::as_str)
                .unwrap_or_default();
            match store.task(id) {
                Ok(t) => format!(
                    "タスク「{}」の、使われていない完了チケットをすべて取り消します。元に戻せません。",
                    t.title
                ),
                Err(_) => format!("タスク（ID: {id}）の完了チケットを取り消します。元に戻せません。"),
            }
        }
        RUN_SHELL => {
            let command = args
                .get("command")
                .and_then(Value::as_str)
                .unwrap_or_default();
            format!("次のコマンドを {} で実行します。\n{command}", shell.label())
        }
        RUN_AGENT => {
            let text = |key: &str| args.get(key).and_then(Value::as_str).unwrap_or_default();
            let name =
                crate::agent::Cli::from_key(text("agent")).map_or(text("agent"), |c| c.label());
            let mut lines = format!("{name} に {} で次の作業を頼みます。", shell.label());
            for (label, value) in [("フォルダー", text("dir")), ("オプション", text("options"))]
            {
                if !value.trim().is_empty() {
                    lines.push_str(&format!("\n{label}: {}", value.trim()));
                }
            }
            if !text("session_id").is_empty() {
                lines.push_str("\n前の会話の続きです。");
            }
            format!("{lines}\n{}", text("prompt"))
        }
        RUN_AGENTS => match crate::agent::jobs(args) {
            Ok(jobs) => {
                let mut lines = format!(
                    "{} 件の作業を、エージェントに {} で並列に頼みます。",
                    jobs.len(),
                    shell.label()
                );
                for job in &jobs {
                    lines.push_str(&format!("\n・{}（{}）", job.title, job.cli.label()));
                }
                let new = jobs.iter().filter(|j| j.task_id.is_none()).count();
                if new > 0 {
                    lines.push_str(&format!("\nタスクを {new} 件作ります。"));
                }
                lines.push_str("\n結果は、それぞれのタスクのコメントに書きます。");
                lines
            }
            // 読めない引数は、実行で同じ理由の失敗になる
            Err(_) => "いくつかの作業を、エージェントに並列で頼みます。".to_owned(),
        },
        other => format!("{other} を実行します。"),
    }
}

/// `import_tasks` の取り込む中身を読む（ファイルか、Slack CLI）。Slack は待つので、
/// 画面のスレッドでは呼ばずに、先に読んで [`import_json`] に渡す。
pub fn read_import(args: &Value) -> Result<malakt_core::intake::Batch, String> {
    match required(args, "source")? {
        "file" => {
            let path = expand_dir(required(args, "path")?);
            let options = malakt_core::intake::FileOptions {
                source: None,
                base_url: optional(args, "base_url").map(str::to_owned),
            };
            malakt_core::intake::read_file(&path, &options).map_err(|e| e.to_string())
        }
        "slack_reminders" => crate::slack::import_reminders(),
        "slack_list" => crate::slack::import_list(required(args, "list")?),
        other => Err(format!("source「{other}」は取り込めません")),
    }
}

/// 読んだ中身を取り込む。`workspace_id` がなければ、取り込み元の名前で新しいワークスペースを作る。
/// 取り込めなければ、作ったワークスペースも消す。
pub fn import_json(
    store: &mut Store,
    args: &Value,
    batch: Result<malakt_core::intake::Batch, String>,
) -> Result<Value, String> {
    let batch = batch?;
    let core = |e: malakt_core::Error| e.to_string();
    let (workspace_id, created) = match optional(args, "workspace_id").filter(|w| !w.is_empty()) {
        Some(w) => (store.workspace(w).map_err(core)?.id, false),
        None => (
            store
                .create_workspace(None, batch.source.label())
                .map_err(core)?
                .id,
            true,
        ),
    };
    match store.import_batch(Some(&workspace_id), &batch) {
        Ok(report) => Ok(json!({
            "workspace_id": workspace_id,
            "added": report.added,
            "already_imported": report.skipped,
            "new_people": report.people,
            "task_ids": report.task_ids,
            "summary": report.summary(batch.source),
        })),
        Err(e) => {
            if created {
                if let Err(more) = store.delete_workspace(&workspace_id) {
                    return Err(format!(
                        "{e}（作ったワークスペースも消せませんでした。{more}）"
                    ));
                }
            }
            Err(e.to_string())
        }
    }
}

fn required<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{key} が必要です"))
}

fn optional<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key).and_then(Value::as_str)
}

fn parse_priority(v: &str) -> Result<u8, String> {
    Ok(match v {
        "none" => Priority::None,
        "high" => Priority::High,
        "mid" => Priority::Mid,
        "low" => Priority::Low,
        other => return Err(format!("priority が正しくありません: {other}")),
    }
    .value())
}

/// 文字列の配列。
fn strings(v: &Value, key: &str) -> Result<Vec<String>, String> {
    v.as_array()
        .and_then(|a| a.iter().map(|s| s.as_str().map(str::to_owned)).collect())
        .ok_or_else(|| format!("{key} が正しくありません: {v}"))
}

/// 先頭の `max` 文字。長ければ「…」を付ける。
fn short(text: &str, max: usize) -> String {
    let line = text.lines().next().unwrap_or_default();
    let cut: String = line.chars().take(max).collect();
    if cut.chars().count() < text.chars().count() {
        format!("{cut}…")
    } else {
        cut
    }
}

fn person_by_id(store: &Store, id: &str) -> Result<Person, String> {
    store
        .people()
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| format!("担当者が見つかりません: {id}"))
}

fn person_json(p: &Person) -> Value {
    json!({"id": p.id, "name": p.name, "note": p.note, "is_self": p.is_self, "workspace_ids": p.workspace_ids})
}

fn workspace_json(w: &Workspace) -> Value {
    json!({"id": w.id, "name": w.name, "parent_id": w.parent_id, "icon": w.icon, "color": w.color, "date": w.date})
}

fn rule_json(r: &AiRule) -> Value {
    json!({
        "id": r.id,
        "workspace_id": r.workspace_id,
        "name": r.name,
        "body": r.body,
        "enabled": r.enabled,
        "apply": r.apply.as_str(),
    })
}

fn artifact_info_json(a: &malakt_core::artifact::Info) -> Value {
    json!({
        "id": a.id,
        "title": a.title,
        "kind": a.kind.as_str(),
        "task_id": a.task_id,
        "size": a.size,
        "link": malakt_core::artifact::url(&a.id),
    })
}

fn artifact_json(a: &malakt_core::artifact::Artifact) -> Value {
    json!({
        "id": a.id,
        "title": a.title,
        "kind": a.kind.as_str(),
        "task_id": a.task_id,
        "size": a.body.len(),
        "link": malakt_core::artifact::url(&a.id),
    })
}

fn artifact_kind(args: &Value) -> Result<Option<malakt_core::artifact::Kind>, String> {
    match optional(args, "kind") {
        None => Ok(None),
        Some(text) => malakt_core::artifact::Kind::parse(text)
            .map(Some)
            .ok_or_else(|| format!("kind が正しくありません: {text}（html か markdown）")),
    }
}

/// `edits` を上から順に当てた中身。当てはまらないものがあれば、どれかを書いたエラー。
fn edited_artifact(body: &str, edits: &Value) -> Result<String, String> {
    let edits = edits
        .as_array()
        .ok_or_else(|| "edits は配列で渡してください".to_owned())?;
    let mut body = body.to_owned();
    for (n, edit) in edits.iter().enumerate() {
        let n = n + 1;
        let old = edit
            .get("old")
            .and_then(Value::as_str)
            .filter(|old| !old.is_empty())
            .ok_or_else(|| format!("edits の {n} つ目に old がありません"))?;
        let new = edit
            .get("new")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("edits の {n} つ目に new がありません"))?;
        match body.matches(old).count() {
            1 => body = body.replacen(old, new, 1),
            0 => {
                return Err(format!(
                    "edits の {n} つ目の old が、今の中身にありません。get_artifact で今の中身を読んでください"
                ))
            }
            found => {
                return Err(format!(
                    "edits の {n} つ目の old が、今の中身に {found} か所あります。1 か所に決まるように、前後の文字も追加してください"
                ))
            }
        }
    }
    Ok(body)
}

fn bot_json(b: &AiBot, main: &str) -> Value {
    json!({
        "id": b.id,
        "main": b.id == main,
        "name": b.name,
        "instructions": b.instructions,
        "icon": b.icon_name(),
        "color": b.color,
        "memories": b.memories().collect::<Vec<_>>(),
        "check_in": b.check_in,
    })
}

/// bot を、メインの bot かどうかを付けて返す。
fn shown_bot(store: &Store, bot: &AiBot) -> Result<Value, String> {
    let main = store.main_ai_bot().map_err(|e| e.to_string())?.id;
    Ok(bot_json(bot, &main))
}

/// bot の書き換え。渡された項目だけを持つ。
fn bot_patch(args: &Value) -> BotPatch {
    BotPatch {
        name: optional(args, "name").map(str::to_owned),
        instructions: optional(args, "instructions").map(str::to_owned),
        check_in: optional(args, "check_in")
            .map(|t| Some(t.to_owned()).filter(|t| !t.trim().is_empty())),
        ..Default::default()
    }
}

/// ルールの書き換え。渡された項目だけを持つ。
fn rule_patch(args: &Value) -> Result<RulePatch, String> {
    let apply = match optional(args, "apply") {
        None => None,
        Some(text) => {
            Some(Apply::parse(text).ok_or_else(|| format!("apply が正しくありません: {text}"))?)
        }
    };
    let enabled = match args.get("enabled") {
        None => None,
        Some(Value::Bool(on)) => Some(*on),
        Some(other) => return Err(format!("enabled が正しくありません: {other}")),
    };
    Ok(RulePatch {
        name: optional(args, "name").map(str::to_owned),
        body: optional(args, "body").map(str::to_owned),
        enabled,
        apply,
    })
}

fn comment_json(c: &Comment) -> Value {
    json!({
        "id": c.id,
        "author_id": c.author_id,
        "body": c.body,
        "pinned": c.pinned,
        "review": c.review,
        "reply_to": c.reply_to,
        "resolved": c.resolved_at.is_some(),
        "status": c.status.map(Status::as_str),
        "at": malakt_core::view::format_datetime(c.created_at),
    })
}

/// 渡された項目だけを下書きに書き込む。
fn apply_fields(draft: &mut TaskDraft, args: &Value) -> Result<(), String> {
    if let Some(v) = optional(args, "title") {
        draft.title = v.to_owned();
    }
    if let Some(v) = optional(args, "description") {
        draft.description = v.to_owned();
    }
    if let Some(v) = optional(args, "status") {
        draft.status = Status::parse(v).ok_or_else(|| format!("status が正しくありません: {v}"))?;
    }
    if let Some(v) = optional(args, "priority") {
        draft.priority = parse_priority(v)?;
    }
    // 日付と親は、null か空の文字列で「なし」にできる
    // 日付は「2026-12-01T18:00」や「明日 14時」のような書き方も読む
    let now = malakt_core::view::now();
    for (key, slot) in [
        ("start", &mut draft.start),
        ("due", &mut draft.due),
        ("parent_id", &mut draft.parent_id),
    ] {
        match args.get(key) {
            Some(Value::Null) => *slot = None,
            Some(Value::String(s)) if s.is_empty() => *slot = None,
            Some(Value::String(s)) if key != "parent_id" => {
                *slot = Some(malakt_core::when::resolve(s, &now, slot.as_deref()))
            }
            Some(Value::String(s)) => *slot = Some(s.clone()),
            Some(other) => return Err(format!("{key} が正しくありません: {other}")),
            None => {}
        }
    }
    if let Some(v) = args.get("percent") {
        let n = v
            .as_u64()
            .filter(|n| *n <= 100)
            .ok_or_else(|| format!("percent が正しくありません: {v}"))?;
        draft.percent = n as u8;
    }
    for (key, slot) in [
        ("assignee_ids", &mut draft.assignee_ids),
        ("categories", &mut draft.categories),
    ] {
        if let Some(v) = args.get(key) {
            *slot = strings(v, key)?;
        }
    }
    if let Some(v) = estimate_arg(args, "estimate")? {
        draft.estimate = v;
    }
    if let Some(v) = basis_arg(args, "time_basis")? {
        draft.time_basis = v;
    }
    edit_urls(&mut draft.urls, args)
}

/// `urls`（置き換え）・`add_urls`・`remove_urls` を URL の並びに当てる。
fn edit_urls(urls: &mut Vec<String>, args: &Value) -> Result<(), String> {
    if let Some(v) = args.get("urls") {
        *urls = strings(v, "urls")?;
    }
    // URL は書いた形（https:// を省いたものなど）でも、保存した形と同じものとして扱う
    let same = |a: &str, b: &str| {
        let clean = |u: &str| malakt_core::weblink::clean(u).unwrap_or_else(|| u.trim().to_owned());
        clean(a) == clean(b)
    };
    if let Some(v) = args.get("add_urls") {
        for url in strings(v, "add_urls")? {
            if !urls.iter().any(|u| same(u, &url)) {
                urls.push(url);
            }
        }
    }
    if let Some(v) = args.get("remove_urls") {
        let remove = strings(v, "remove_urls")?;
        let missing: Vec<&String> = remove
            .iter()
            .filter(|r| !urls.iter().any(|u| same(u, r)))
            .collect();
        if !missing.is_empty() {
            let names: Vec<String> = missing.iter().map(|m| format!("「{m}」")).collect();
            return Err(format!("タスクに付いていない URL です: {}", names.join("")));
        }
        urls.retain(|u| !remove.iter().any(|r| same(u, r)));
    }
    Ok(())
}

/// 担当者を ID か名前で探した結果。
enum Who {
    /// 登録されている担当者。`share` なら、このワークスペースでも選べるようにする。
    Known { id: String, share: bool },
    /// 登録されていない名前。
    New(String),
}

/// そのワークスペース（いちばん上の親）で選べる担当者か。どこにも入っていないタスクでは、誰でも選べる。
fn usable(person: &Person, root: Option<&str>) -> bool {
    person.workspace_ids.is_empty()
        || root.is_none_or(|r| person.workspace_ids.iter().any(|w| w == r))
}

/// 担当者を ID か名前で探す。同じ名前の人が何人もいて決められなければ、失敗にする。
fn find_person(people: &[Person], key: &str, root: Option<&str>) -> Result<Who, String> {
    let key = key.trim();
    if key.is_empty() {
        return Err("person に担当者の ID か名前が必要です".into());
    }
    if let Some(p) = people.iter().find(|p| p.id == key) {
        return Ok(Who::Known {
            id: p.id.clone(),
            share: !usable(p, root),
        });
    }
    let named: Vec<&Person> = people.iter().filter(|p| p.name.trim() == key).collect();
    let here: Vec<&Person> = named.iter().copied().filter(|p| usable(p, root)).collect();
    let pick = if here.is_empty() { &named } else { &here };
    match pick.as_slice() {
        [] => Ok(Who::New(key.to_owned())),
        [p] => Ok(Who::Known {
            id: p.id.clone(),
            share: !usable(p, root),
        }),
        many => Err(format!(
            "「{key}」という担当者が {} 人います。ID で指定してください: {}",
            many.len(),
            many.iter()
                .map(|p| p.id.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

/// 探した担当者を使える形にする。登録されていない名前はここで登録する。
fn settle_person(store: &mut Store, who: Who, workspace: Option<&str>) -> Result<String, String> {
    let core = |e: malakt_core::Error| e.to_string();
    match (who, workspace) {
        (Who::Known { id, share: true }, Some(w)) => {
            store.share_person(&id, w).map_err(core)?;
            Ok(id)
        }
        (Who::Known { id, .. }, _) => Ok(id),
        (Who::New(name), Some(w)) => Ok(store.create_local_person(&name, w).map_err(core)?.id),
        (Who::New(name), None) => Ok(store.create_person(&name, false).map_err(core)?.id),
    }
}

/// `["R", "C"]` の形を読む。
fn parse_roles(v: &Value) -> Result<Roles, String> {
    let bad = || format!("roles が正しくありません: {v}");
    let list = v.as_array().ok_or_else(bad)?;
    let mut roles = Roles::NONE;
    for code in list {
        let role = code
            .as_str()
            .and_then(|c| Role::parse(&c.trim().to_uppercase()))
            .ok_or_else(bad)?;
        roles = roles.with(role);
    }
    Ok(roles)
}

fn role_codes(roles: Roles) -> Vec<&'static str> {
    roles.iter().map(Role::code).collect()
}

/// 担当者と役の並び。役が `None` の人は、もう担当なら今の役のまま、新しい人は R。
type Plan = Vec<(Who, Option<Roles>)>;

/// `assignees` を読んで、確かめる。何も書き込まない。
fn plan_assignees(store: &Store, args: &Value, root: Option<&str>) -> Result<Option<Plan>, String> {
    let Some(v) = args.get("assignees") else {
        return Ok(None);
    };
    if args.get("assignee_ids").is_some() {
        return Err("assignee_ids と assignees は一緒に渡せません".into());
    }
    let bad = || format!("assignees が正しくありません: {v}");
    let people = store.people().map_err(|e| e.to_string())?;
    let mut plan: Plan = Vec::new();
    for entry in v.as_array().ok_or_else(bad)? {
        let key = entry
            .get("person")
            .and_then(Value::as_str)
            .ok_or_else(bad)?;
        let roles = match entry.get("roles") {
            None | Some(Value::Null) => None,
            Some(r) => {
                let roles = parse_roles(r)?;
                if roles.is_empty() {
                    return Err(format!("{key} の roles が空です。役は 1 つ以上必要です"));
                }
                Some(roles)
            }
        };
        let who = find_person(&people, key, root)?;
        let same = plan.iter().any(|(other, _)| match (other, &who) {
            (Who::Known { id: a, .. }, Who::Known { id: b, .. }) => a == b,
            (Who::New(a), Who::New(b)) => a == b,
            _ => false,
        });
        if same {
            return Err(format!("担当者 {key} が 2 回あります"));
        }
        plan.push((who, roles));
    }
    let accountable = plan
        .iter()
        .filter(|(_, r)| r.is_some_and(|r| r.contains(Role::A)))
        .count();
    if accountable > 1 {
        return Err("A（説明責任者）は 1 つのタスクに 1 人までです".into());
    }
    Ok(Some(plan))
}

/// 確かめた `assignees` を書き込む。担当者の並びを決めてから、役を付ける。
fn apply_assignees(store: &mut Store, task: Task, plan: Plan) -> Result<Task, String> {
    let core = |e: malakt_core::Error| e.to_string();
    let workspace = task.workspace_id.clone();
    let mut people = Vec::new();
    for (who, roles) in plan {
        people.push((settle_person(store, who, workspace.as_deref())?, roles));
    }
    let mut draft = TaskDraft::from(&task);
    draft.assignee_ids = people.iter().map(|(id, _)| id.clone()).collect();
    let mut task = store.update_task(&task.id, &draft).map_err(core)?;
    // 同期しているタスクでは、役を変えずに担当だけを決める
    if store.synced_with(&task).map_err(core)?.is_some() {
        return Ok(task);
    }
    // A を付ける人を最後にする（ほかの人に付け直した役で A が外れないように）
    people.sort_by_key(|(_, r)| r.is_some_and(|r| r.contains(Role::A)));
    for (id, roles) in people {
        if let Some(roles) = roles.filter(|r| task.roles_of(&id) != Some(*r)) {
            task = store
                .set_assignee_roles(&task.id, &id, roles)
                .map_err(core)?;
        }
    }
    Ok(task)
}

fn priority_name(value: u8) -> &'static str {
    match Priority::of(value) {
        Priority::None => "none",
        Priority::High => "high",
        Priority::Mid => "mid",
        Priority::Low => "low",
    }
}

/// 作った人・変えた人の名前。同期で入ってきたものは「CalDAV（ホスト名）」のようにサービスを付ける。
fn actor_label(actor: &malakt_core::Actor) -> String {
    use malakt_core::Actor;
    match actor {
        Actor::Me => "自分".into(),
        Actor::Unknown => "不明".into(),
        Actor::Sync(_) => {
            let name = actor.machine_name().unwrap_or_default();
            match actor.badge() {
                Some(service) if service != name => format!("同期: {service}（{name}）"),
                _ => format!("同期: {name}"),
            }
        }
        other => other.machine_name().unwrap_or_else(|| other.as_string()),
    }
}

fn task_json(task: &Task) -> Value {
    json!({
        "id": task.id,
        "title": task.title,
        "created_by": actor_label(&task.created_by),
        "description": task.description,
        "status": task.status.as_str(),
        "priority": priority_name(task.priority),
        "start": task.start,
        "due": task.due,
        "percent": task.percent,
        "workspace_id": task.workspace_id,
        "linked_workspace_ids": task.linked_workspace_ids,
        "parent_id": task.parent_id,
        "assignee_ids": task.assignee_ids,
        "assignees": task.assignee_ids.iter().map(|id| json!({
            "person_id": id,
            "roles": role_codes(task.roles_of(id).unwrap_or_default()),
            "done": task.is_done_by(id),
        })).collect::<Vec<_>>(),
        "categories": task.categories,
        "urls": task.urls,
        "estimate": task.estimate.map(|e| e.label()),
        "time_basis": basis_json(task.time_basis),
    })
}

/// 文字数で切る。切ったときは末尾に … を付ける。
fn clip(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_owned()
    } else {
        let mut out: String = text.chars().take(max).collect();
        out.push('…');
        out
    }
}

/// コメント 1 つと、その所属のタスク（題・状態・ワークスペース）と書いた人。AI bot に添えたコメントに使う。
/// 返信なら、スレッドの最初のコメントも付ける。
pub fn comment_context(store: &Store, id: &str) -> Result<Value, String> {
    let core = |e: malakt_core::Error| e.to_string();
    let comment = store.comment(id).map_err(core)?;
    let task = store.task(&comment.task_id).map_err(core)?;
    let people = store.people().map_err(core)?;
    let name_of = |c: &Comment| {
        c.author_id
            .as_deref()
            .and_then(|a| people.iter().find(|p| p.id == a))
            .map(|p| p.name.clone())
    };
    let workspace = match task.workspace_id.as_deref() {
        Some(ws) => Some(store.workspace(ws).map_err(core)?.name),
        None => None,
    };
    let mut out = comment_json(&comment);
    out["author"] = json!(name_of(&comment));
    out["written_by"] = json!(comment.actor.machine_name());
    out["link"] = json!(malakt_core::commentlink::url(&comment.id));
    out["task"] = json!({
        "id": task.id,
        "title": task.title,
        "status": task.status.as_str(),
        "workspace": workspace,
    });
    if let Some(root) = comment.reply_to.as_deref() {
        // スレッドの最初のコメントが消えていても、添えたコメントは読める
        if let Ok(root) = store.comment(root) {
            let mut root_json = comment_json(&root);
            root_json["author"] = json!(name_of(&root));
            out["thread_root"] = root_json;
        }
    }
    Ok(out)
}

/// ワークスペース 1 つの中身（`get_workspace`）。AI bot に添えたワークスペースにも使う。
/// タスクは `WORKSPACE_TASKS` 件と `WORKSPACE_CHARS` 文字までにして、残りは件数だけを返す。
pub fn workspace_context(store: &Store, id: &str, include_done: bool) -> Result<Value, String> {
    let core = |e: malakt_core::Error| e.to_string();
    let path = store.workspace_path(id).map_err(core)?;
    let all = store.workspaces().map_err(core)?;
    // サブワークスペースは、左のメニューと同じ並び（親のすぐ後ろに子）
    let mut children: std::collections::HashMap<&str, Vec<&Workspace>> = Default::default();
    for w in &all {
        if let Some(parent) = w.parent_id.as_deref() {
            children.entry(parent).or_default().push(w);
        }
    }
    for list in children.values_mut() {
        list.sort_by_key(|w| (w.position, w.id.clone()));
    }
    let mut subs: Vec<&Workspace> = Vec::new();
    let mut seen: std::collections::HashSet<&str> = [id].into();
    let mut stack: Vec<&Workspace> = children
        .get(id)
        .into_iter()
        .flatten()
        .rev()
        .copied()
        .collect();
    while let Some(w) = stack.pop() {
        // 壊れたデータで輪になっていても止まる
        if !seen.insert(&w.id) {
            continue;
        }
        subs.push(w);
        stack.extend(children.get(w.id.as_str()).into_iter().flatten().rev());
    }
    let tasks = store
        .tasks(
            Scope::Workspace(id),
            &TaskFilter {
                include_descendants: true,
                open_only: false,
                assignee_id: None,
                query: None,
            },
        )
        .map_err(core)?;
    let shows = |task: &Task, workspace: &str| {
        task.workspace_id.as_deref() == Some(workspace)
            || task.linked_workspace_ids.iter().any(|w| w == workspace)
    };
    let counts = |workspace: &str| {
        let here = tasks.iter().filter(|t| shows(t, workspace));
        let open = here.clone().filter(|t| t.status.is_open()).count();
        (open, here.count() - open)
    };
    let sub_rows: Vec<Value> = subs
        .iter()
        .take(WORKSPACE_SUBS)
        .map(|w| {
            let (open, done) = counts(&w.id);
            json!({
                "id": w.id,
                "name": w.name,
                "parent_id": w.parent_id,
                "open_tasks": open,
                "done_tasks": done,
            })
        })
        .collect();
    let picked: Vec<&Task> = tasks
        .iter()
        .filter(|t| include_done || t.status.is_open())
        .collect();
    let open = tasks.iter().filter(|t| t.status.is_open()).count();
    let mut me = path.last().map(workspace_json).unwrap_or(Value::Null);
    if !me.is_null() {
        me["synced_with"] = json!(store.sync_label_of_workspace(id).map_err(core)?);
    }
    let mut out = json!({
        "workspace": me,
        "path": path.iter().map(|w| w.name.as_str()).collect::<Vec<_>>().join(" / "),
        "sub_workspaces_total": subs.len(),
        "sub_workspaces": sub_rows,
        "open_tasks": open,
        "done_tasks": tasks.len() - open,
        "tasks_total": picked.len(),
        "tasks_shown": 0,
        "tasks": [],
    });
    // 文字数に収まるだけのタスクを載せる
    let mut budget = WORKSPACE_CHARS.saturating_sub(out.to_string().chars().count() + 200);
    let mut rows = Vec::new();
    for task in picked.iter().take(WORKSPACE_TASKS) {
        let mut row = task_row(task);
        if !task.description.is_empty() {
            row["description"] = json!(clip(&task.description, WORKSPACE_DESCRIPTION));
        }
        let size = row.to_string().chars().count() + 1;
        if size > budget {
            break;
        }
        budget -= size;
        rows.push(row);
    }
    out["tasks_shown"] = json!(rows.len());
    if rows.len() < picked.len() {
        out["note"] = json!(
            "タスクが多いので、一部だけを載せています。残りは list_tasks に workspace_id と query を渡して読めます"
        );
    }
    out["tasks"] = Value::Array(rows);
    Ok(out)
}

/// 一覧では、説明を省いて短くする。
/// ほかの人の完了を知らせるかの設定。担当者とワークスペースは名前も添える。
fn done_notices_json(store: &Store) -> Result<Value, String> {
    let core = |e: malakt_core::Error| e.to_string();
    let notices = store.done_notices().map_err(core)?;
    let people = store.people().map_err(core)?;
    let workspaces = store.workspaces().map_err(core)?;
    let mut out = notices.to_json();
    out["muted_people"] = notices
        .muted_people
        .iter()
        .filter_map(|id| people.iter().find(|p| &p.id == id))
        .map(|p| json!({"id": p.id, "name": p.name}))
        .collect();
    out["muted_workspaces"] = notices
        .muted_workspaces
        .iter()
        .filter_map(|id| workspaces.iter().find(|w| &w.id == id))
        .map(|w| json!({"id": w.id, "name": w.name}))
        .collect();
    Ok(out)
}

/// 設定の「タスク」「ワークスペース」のページの値（get_task_preferences）。
fn task_prefs_json(store: &Store) -> Result<Value, String> {
    let core = |e: malakt_core::Error| e.to_string();
    let task = store.task_prefs().map_err(core)?;
    let stats = store.stats_prefs().map_err(core)?;
    let ws = store.workspace_prefs().map_err(core)?;
    Ok(json!({
        "new_task": {
            "status": task.status.as_str(),
            "priority": priority_name(task.priority),
            "assignee": task.assignee.key(),
            "due": task.due.key(),
            "workspace_id": task.workspace_id,
        },
        "remember_quick": task.remember_quick,
        "all_done_completes": task.all_done_completes,
        "stats": {"period": stats.period.key(), "week": stats.week.key()},
        "new_workspace": {"first": ws.new_first, "ai_icon": ws.ai_icon},
    }))
}

/// 期限をいつ知らせるか。`task_id` があれば、そのタスクの上書きも。
fn due_alerts_json(store: &Store, task_id: Option<&str>) -> Result<Value, String> {
    use malakt_core::alert;
    let core = |e: malakt_core::Error| e.to_string();
    let standard = store.due_alert_standard().map_err(core)?;
    let text = |timed: &[u32], date: &[u32]| {
        json!({
            "timed": alert::summary(timed, alert::timed_label),
            "date": alert::summary(date, alert::date_label),
        })
    };
    let mut out = json!({
        "standard": {
            "timed_minutes": standard.timed,
            "date_days": standard.date,
            "hour": standard.hour,
            "text": text(&standard.timed, &standard.date),
        },
    });
    if let Some(id) = task_id {
        store.task(id).map_err(core)?;
        let own = store.task_alerts(id).map_err(core)?;
        let timed = own.timed.clone().unwrap_or_else(|| standard.timed.clone());
        let date = own.date.clone().unwrap_or_else(|| standard.date.clone());
        out["task_id"] = json!(id);
        out["own"] = if own.is_standard() {
            Value::Null
        } else {
            json!({"timed_minutes": own.timed, "date_days": own.date})
        };
        out["used"] = json!({
            "timed_minutes": timed,
            "date_days": date,
            "text": text(&timed, &date),
        });
    }
    Ok(out)
}

/// タスクの繰り返し。なければ null。
/// 繰り返しの決まり（`set_repeat` の repeat、定時タスクの schedule）を読む。`from` を省いたら `default_from`。
fn parse_rule(
    v: &Value,
    key: &str,
    default_from: &str,
) -> Result<malakt_core::repeat::Rule, String> {
    use malakt_core::repeat::{Rule, Unit};
    let unit = v
        .get("unit")
        .and_then(Value::as_str)
        .and_then(Unit::parse)
        .ok_or_else(|| format!("{key}.unit は day・week・month・year のどれかです"))?;
    let every = match v.get("every") {
        None | Some(Value::Null) => 1,
        Some(n) => n
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| format!("{key}.every は 1 以上の整数です: {n}"))?,
    };
    let weekdays = match v.get("weekdays") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(days)) => days
            .iter()
            .map(|d| {
                d.as_u64()
                    .and_then(|n| u8::try_from(n).ok())
                    .ok_or_else(|| format!("{key}.weekdays は 0〜6 です: {d}"))
            })
            .collect::<Result<_, String>>()?,
        Some(d) => return Err(format!("{key}.weekdays は整数の並びです: {d}")),
    };
    let from = match v.get("from").and_then(Value::as_str) {
        Some(from) if !from.trim().is_empty() => from.trim().to_owned(),
        _ => default_from.to_owned(),
    };
    let time = v
        .get("time")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_owned);
    Rule {
        unit,
        every,
        weekdays,
        from,
        time,
    }
    .clean()
    .map_err(|e| e.to_string())
}

fn rule_value(rule: &malakt_core::repeat::Rule) -> Value {
    json!({
        "unit": rule.unit.as_str(),
        "every": rule.every,
        "weekdays": rule.weekdays,
        "from": rule.from,
        "time": rule.time,
        "text": rule.label(),
    })
}

fn routine_json(store: &Store, r: &malakt_core::routine::Routine) -> Result<Value, String> {
    let bot = store.ai_bot(&r.bot_id).map_err(|e| e.to_string())?;
    Ok(json!({
        "id": r.id,
        "workspace_id": r.workspace_id,
        "name": r.name,
        "bot_id": r.bot_id,
        "bot_name": bot.name,
        "schedule": rule_value(&r.rule),
        "instruction": r.prompt,
        "enabled": r.enabled,
        "next_at": r.next_at,
        "next_text": malakt_core::repeat::next_label(&r.next_at),
    }))
}

/// `create_routine` / `update_routine` の引数を読む。`from` は schedule.from を省いたときの起点。
fn routine_patch(args: &Value, from: &str) -> Result<malakt_core::routine::RoutinePatch, String> {
    let rule = match args.get("schedule") {
        None | Some(Value::Null) => None,
        Some(v) => Some(parse_rule(v, "schedule", from)?),
    };
    let enabled = match args.get("enabled") {
        None | Some(Value::Null) => None,
        Some(v) => Some(
            v.as_bool()
                .ok_or_else(|| format!("enabled は true か false です: {v}"))?,
        ),
    };
    Ok(malakt_core::routine::RoutinePatch {
        name: optional(args, "name").map(str::to_owned),
        bot_id: optional(args, "bot_id")
            .filter(|b| !b.is_empty())
            .map(str::to_owned),
        rule,
        prompt: optional(args, "instruction").map(str::to_owned),
        enabled,
    })
}

fn schedule_json(store: &Store, s: &malakt_core::schedule::Schedule) -> Result<Value, String> {
    let t = &s.task;
    let files = store
        .schedule_files(&s.id)
        .map_err(|e| e.to_string())?
        .iter()
        .map(|f| json!({"id": f.id, "name": f.name, "size": f.size}))
        .collect::<Vec<_>>();
    Ok(json!({
        "id": s.id,
        "workspace_id": s.workspace_id,
        "title": s.title,
        "schedule": rule_value(&s.rule),
        "ai_instruction": s.ai,
        "enabled": s.enabled,
        "next_at": s.next_at,
        "next_text": malakt_core::repeat::next_label(&s.next_at),
        "description": t.description,
        "status": t.status.as_str(),
        "priority": t.priority.map(priority_name),
        "start_days": t.start_days,
        "start_time": t.start_time,
        "due_days": s.due_days,
        "due_time": s.due_time,
        "due_alerts": if t.alerts_timed.is_none() && t.alerts_date.is_none() {
            Value::Null
        } else {
            json!({"timed_minutes": t.alerts_timed, "date_days": t.alerts_date})
        },
        "percent": t.percent,
        "parent_id": t.parent_id,
        "assignee_ids": s.assignee_ids,
        "assignees": s.assignee_ids.iter().map(|id| json!({
            "person_id": id,
            "roles": role_codes(s.roles_of(id).unwrap_or_default()),
        })).collect::<Vec<_>>(),
        "categories": t.categories,
        "urls": t.urls,
        "linked_workspace_ids": t.linked_workspace_ids,
        "subtasks": t.subtasks,
        "estimate": t.estimate.map(|e| e.label()),
        "time_basis": basis_json(t.time_basis),
        "attachments": files,
    }))
}

/// null なら `Some(None)`、文字列なら `Some(Some(…))`、なければ `None`。
fn nullable_string(args: &Value, key: &str) -> Result<Option<Option<String>>, String> {
    match args.get(key) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(Value::String(t)) => Ok(Some(Some(t.clone()))),
        Some(other) => Err(format!("{key} は文字列か null です: {other}")),
    }
}

/// null なら `Some(None)`、整数なら `Some(Some(…))`、なければ `None`。
fn nullable_days(args: &Value, key: &str) -> Result<Option<Option<i64>>, String> {
    match args.get(key) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(n) => {
            Ok(Some(Some(n.as_i64().ok_or_else(|| {
                format!("{key} は 0 以上の整数か null です: {n}")
            })?)))
        }
    }
}

/// 時刻（HH:MM）。null か空で「なし」。
fn nullable_time(args: &Value, key: &str) -> Result<Option<Option<String>>, String> {
    Ok(nullable_string(args, key)?
        .map(|t| t.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty())))
}

/// 雛形の、作るタスクの項目のうち、渡されたものだけを `t` に重ねる。何か渡されていれば true。
fn apply_template(t: &mut malakt_core::schedule::Template, args: &Value) -> Result<bool, String> {
    const KEYS: &[&str] = &[
        "description",
        "status",
        "priority",
        "start_days",
        "start_time",
        "due_alerts",
        "percent",
        "parent_id",
        "categories",
        "urls",
        "add_urls",
        "remove_urls",
        "linked_workspace_ids",
        "subtasks",
        "estimate",
        "time_basis",
    ];
    if !KEYS.iter().any(|k| args.get(*k).is_some()) {
        return Ok(false);
    }
    if let Some(v) = nullable_string(args, "description")? {
        t.description = v;
    }
    if let Some(v) = optional(args, "status") {
        t.status = Status::parse(v).ok_or_else(|| format!("status が正しくありません: {v}"))?;
    }
    if let Some(v) = nullable_string(args, "priority")? {
        t.priority = v.as_deref().map(parse_priority).transpose()?;
    }
    if let Some(v) = nullable_days(args, "start_days")? {
        t.start_days = v;
    }
    if let Some(v) = nullable_time(args, "start_time")? {
        t.start_time = v;
    }
    if let Some(v) = args.get("percent") {
        let n = v
            .as_u64()
            .filter(|n| *n <= 100)
            .ok_or_else(|| format!("percent が正しくありません: {v}"))?;
        t.percent = n as u8;
    }
    if let Some(v) = nullable_string(args, "parent_id")? {
        t.parent_id = v.filter(|p| !p.is_empty());
    }
    match args.get("categories") {
        None => {}
        Some(Value::Null) => t.categories = None,
        Some(v) => t.categories = Some(strings(v, "categories")?),
    }
    match args.get("linked_workspace_ids") {
        None => {}
        Some(Value::Null) => t.linked_workspace_ids = None,
        Some(v) => t.linked_workspace_ids = Some(strings(v, "linked_workspace_ids")?),
    }
    if let Some(v) = args.get("subtasks") {
        t.subtasks = strings(v, "subtasks")?;
    }
    if let Some(v) = estimate_arg(args, "estimate")? {
        t.estimate = v;
    }
    if let Some(v) = basis_arg(args, "time_basis")? {
        t.time_basis = v;
    }
    edit_urls(&mut t.urls, args)?;
    match args.get("due_alerts") {
        None => {}
        Some(Value::Null) => {
            t.alerts_timed = None;
            t.alerts_date = None;
        }
        Some(Value::Object(alerts)) => {
            let list = |key: &str| -> Result<Option<Option<Vec<u32>>>, String> {
                match alerts.get(key) {
                    None => Ok(None),
                    Some(Value::Null) => Ok(Some(None)),
                    Some(Value::Array(items)) => items
                        .iter()
                        .map(|v| {
                            v.as_u64()
                                .and_then(|n| u32::try_from(n).ok())
                                .ok_or_else(|| {
                                    format!("due_alerts.{key} は 0 以上の整数の並びです: {v}")
                                })
                        })
                        .collect::<Result<Vec<u32>, String>>()
                        .map(|v| Some(Some(v))),
                    Some(v) => Err(format!("due_alerts.{key} は整数の並びです: {v}")),
                }
            };
            if let Some(v) = list("timed_minutes")? {
                t.alerts_timed = v;
            }
            if let Some(v) = list("date_days")? {
                t.alerts_date = v;
            }
        }
        Some(other) => return Err(format!("due_alerts が正しくありません: {other}")),
    }
    Ok(true)
}

/// 定時タスクの書き換え。渡された項目だけを持つ。`from` は決まりの起点を省いたときの日。
/// `old` は今の定時タスク（足すときは `None`）、`root` は入れるワークスペースのいちばん上。
/// 担当者の登録はしない（名前だけの人は `Plan` に残す）。
fn schedule_patch(
    store: &Store,
    args: &Value,
    from: &str,
    old: Option<&malakt_core::schedule::Schedule>,
    root: Option<&str>,
) -> Result<(malakt_core::schedule::SchedulePatch, Option<Plan>), String> {
    let rule = match args.get("schedule") {
        None | Some(Value::Null) => None,
        Some(v) => Some(parse_rule(v, "schedule", from)?),
    };
    let enabled = match args.get("enabled") {
        None => None,
        Some(Value::Bool(on)) => Some(*on),
        Some(other) => return Err(format!("enabled が正しくありません: {other}")),
    };
    let assignee_ids = match args.get("assignee_ids") {
        None => None,
        Some(v) => Some(strings(v, "assignee_ids")?),
    };
    let mut task = old.map(|s| s.task.clone()).unwrap_or_default();
    let touched = apply_template(&mut task, args)?;
    let plan = plan_assignees(store, args, root)?;
    Ok((
        malakt_core::schedule::SchedulePatch {
            title: optional(args, "title").map(str::to_owned),
            rule,
            ai: optional(args, "ai_instruction").map(str::to_owned),
            assignee_ids,
            due_days: nullable_days(args, "due_days")?,
            due_time: nullable_time(args, "due_time")?,
            enabled,
            task: touched.then_some(task),
        },
        plan,
    ))
}

/// `assignees` で決めた担当者を登録し、担当と役を `patch` に入れる。
fn settle_schedule_assignees(
    store: &mut Store,
    patch: &mut malakt_core::schedule::SchedulePatch,
    plan: Plan,
    old: Option<&malakt_core::schedule::Schedule>,
    workspace: Option<&str>,
) -> Result<(), String> {
    let mut ids = Vec::new();
    let mut roles = Vec::new();
    for (who, wanted) in plan {
        let id = settle_person(store, who, workspace)?;
        let current = old.and_then(|s| s.roles_of(&id));
        roles.push(wanted.or(current).unwrap_or_default());
        ids.push(id);
    }
    let mut task = patch
        .task
        .take()
        .or_else(|| old.map(|s| s.task.clone()))
        .unwrap_or_default();
    task.roles = roles;
    patch.assignee_ids = Some(ids);
    patch.task = Some(task);
    Ok(())
}

fn repeat_json(store: &Store, task_id: &str) -> Result<Value, String> {
    use malakt_core::repeat;
    let Some(r) = store.repeat(task_id).map_err(|e| e.to_string())? else {
        return Ok(Value::Null);
    };
    Ok(json!({
        "unit": r.rule.unit.as_str(),
        "every": r.rule.every,
        "weekdays": r.rule.weekdays,
        "from": r.rule.from,
        "time": r.rule.time,
        "text": r.rule.label(),
        "next_at": r.next_at,
        "next_text": repeat::next_label(&r.next_at),
        "ai_instruction": r.ai,
    }))
}

/// ポモドーロの状態と設定。時刻が来た段は進めてから返す。
fn pomodoro_json(store: &mut Store) -> Result<Value, String> {
    use malakt_core::pomodoro;
    let core = |e: malakt_core::Error| e.to_string();
    let now = malakt_core::now_ms();
    let timer = store.pomodoro_now(now).map_err(core)?;
    let settings = store.pomodoro_settings().map_err(core)?;
    let task = match &timer.task_id {
        Some(id) => store
            .task(id)
            .ok()
            .map(|t| json!({"id": t.id, "title": t.title})),
        None => None,
    };
    let today = pomodoro::day_start(&malakt_core::view::today()).unwrap_or(0);
    let (count, seconds) = store.work_total_since(today).map_err(core)?;
    Ok(json!({
        "phase": timer.phase.as_str(),
        "run": timer.run().as_str(),
        "remaining_seconds": (timer.remaining_ms(now) + 999) / 1000,
        "remaining_text": pomodoro::clock_label(timer.remaining_ms(now)),
        "task": task,
        "done": timer.done,
        "settings": {
            "work_minutes": settings.work,
            "short_break_minutes": settings.short_break,
            "long_break_minutes": settings.long_break,
            "rounds": settings.rounds,
            "auto_break": settings.auto_break,
            "work_media": settings.work_media.as_str(),
            "break_media": settings.break_media.as_str(),
            "face": store.face(malakt_core::face::Owner::Pomodoro).map_err(core)?.as_str(),
        },
        "today": {"count": count, "seconds": seconds, "text": pomodoro::duration_label(seconds)},
    }))
}

/// タイマーの状態。時刻が来たカウントダウンは止めてから返す。
/// 引数の表示テーマ（face）。渡していなければ `None`、そのウィンドウで選べない名前はエラー。
fn face_arg(
    args: &Value,
    owner: malakt_core::face::Owner,
) -> Result<Option<malakt_core::face::Face>, String> {
    match args.get("face") {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_str()
            .and_then(malakt_core::face::Face::parse)
            .filter(|face| owner.faces().contains(face))
            .map(Some)
            .ok_or_else(|| format!("face は {} です: {v}", owner.names())),
    }
}

fn timer_json(store: &mut Store) -> Result<Value, String> {
    use malakt_core::timer;
    let now = malakt_core::now_ms();
    let t = store.timer_now(now).map_err(|e| e.to_string())?;
    let shown = t.shown_ms(now);
    Ok(json!({
        "mode": t.mode.as_str(),
        "run": t.run().as_str(),
        "length_seconds": t.length,
        "length_text": timer::length_label(t.length),
        "shown_seconds": match t.mode {
            timer::Mode::Countdown => (shown + 999) / 1000,
            timer::Mode::Stopwatch => shown / 1000,
        },
        "shown_text": t.label(now),
        "face": store
            .face(malakt_core::face::Owner::Timer)
            .map_err(|e| e.to_string())?
            .as_str(),
    }))
}

fn task_row(task: &Task) -> Value {
    let mut row = task_json(task);
    if let Some(map) = row.as_object_mut() {
        map.remove("description");
        map.remove("start");
        map.remove("percent");
    }
    row
}

/// 添付するファイルを読む。名前と中身。
fn read_upload(path: &str) -> Result<(String, Vec<u8>), String> {
    let path = expand_dir(path);
    let meta = std::fs::metadata(&path)
        .map_err(|e| format!("ファイルを読めません（{}）: {e}", path.display()))?;
    if !meta.is_file() {
        return Err(format!("ファイルではありません: {}", path.display()));
    }
    if meta.len() > malakt_core::MAX_ATTACHMENT_BYTES {
        return Err(format!(
            "添付できるのは 1 ファイル {} MiB までです（{} は {} MiB）",
            malakt_core::MAX_ATTACHMENT_BYTES / 1024 / 1024,
            path.display(),
            meta.len() / 1024 / 1024
        ));
    }
    let bytes = std::fs::read(&path)
        .map_err(|e| format!("ファイルを読めません（{}）: {e}", path.display()))?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok((name, bytes))
}

/// データベースに対するツールを実行する。返すのは AI に渡す文字列。
///
/// `author_id` は、コメントの書き手にする担当者（自分）。
pub fn execute(
    store: &mut Store,
    author_id: Option<&str>,
    name: &str,
    args: &Value,
) -> Result<String, String> {
    let core = |e: malakt_core::Error| e.to_string();
    let value = match name {
        "list_workspaces" => {
            let mut recent = store
                .recent_titles_by_workspace(RECENT_TITLES)
                .map_err(core)?;
            store
                .workspaces()
                .map_err(core)?
                .iter()
                .map(|w| {
                    let mut row = workspace_json(w);
                    row["synced_with"] =
                        json!(store.sync_label_of_workspace(&w.id).map_err(core)?);
                    row["recent_tasks"] = json!(recent.remove(&w.id).unwrap_or_default());
                    Ok(row)
                })
                .collect::<Result<Vec<_>, String>>()?
                .into()
        }
        "list_people" => store
            .people()
            .map_err(core)?
            .iter()
            .map(person_json)
            .collect(),
        "list_tasks" => {
            let filter = TaskFilter {
                include_descendants: true,
                open_only: args.get("include_done").and_then(Value::as_bool) != Some(true),
                assignee_id: None,
                query: optional(args, "query").map(str::to_owned),
            };
            let scope = match optional(args, "workspace_id") {
                None | Some("") => Scope::All,
                Some("unfiled") => Scope::Unfiled,
                Some(id) => {
                    store.workspace(id).map_err(core)?;
                    Scope::Workspace(id)
                }
            };
            let tasks = store.tasks(scope, &filter).map_err(core)?;
            let rows: Vec<Value> = tasks.iter().take(LIST_LIMIT).map(task_row).collect();
            json!({"total": tasks.len(), "shown": rows.len(), "tasks": rows})
        }
        "get_workspace" => workspace_context(
            store,
            required(args, "id")?,
            args.get("include_done").and_then(Value::as_bool) == Some(true),
        )?,
        "get_task" => {
            let id = required(args, "id")?;
            let mut task = task_json(&store.task(id).map_err(core)?);
            task["synced_with"] = json!(store.sync_label_of_task(id).map_err(core)?);
            task["comments"] = store
                .comments(id)
                .map_err(core)?
                .iter()
                .map(comment_json)
                .collect();
            task["attachments"] = store
                .attachments(id)
                .map_err(core)?
                .iter()
                .map(|a| json!({"id": a.id, "name": a.name, "size": a.size}))
                .collect();
            // 変更履歴は新しいものから
            let changes = store.changes(id).map_err(core)?;
            task["changes"] = changes
                .iter()
                .rev()
                .take(CHANGES_LIMIT)
                .map(|c| {
                    json!({
                        "field": c.field,
                        "from": c.old_value,
                        "to": c.new_value,
                        "at": malakt_core::view::format_datetime(c.created_at),
                    })
                })
                .collect();
            task["active_tickets"] = json!(store.active_ticket_count(id).map_err(core)?);
            task["due_alerts"] = due_alerts_json(store, Some(id))?;
            task["time"] = time_json(store, &store.task(id).map_err(core)?)?;
            task["repeat"] = repeat_json(store, id)?;
            let (count, seconds) = store.work_total(id).map_err(core)?;
            task["work"] = json!({"count": count, "seconds": seconds});
            task["subtasks"] = store
                .subtasks(id)
                .map_err(core)?
                .iter()
                .map(task_row)
                .collect();
            task
        }
        "create_task" => {
            required(args, "title")?;
            let mut draft = TaskDraft::default();
            apply_fields(&mut draft, args)?;
            let workspace = optional(args, "workspace_id").filter(|id| !id.is_empty());
            let root = match workspace {
                Some(w) => Some(store.workspace_root(w).map_err(core)?),
                None => None,
            };
            let plan = plan_assignees(store, args, root.as_deref())?;
            let task = store.create_task(workspace, &draft).map_err(core)?;
            match plan {
                Some(plan) => task_json(&apply_assignees(store, task, plan)?),
                None => task_json(&task),
            }
        }
        "update_task" => {
            let id = required(args, "id")?;
            let old = store.task(id).map_err(core)?;
            let mut draft = TaskDraft::from(&old);
            apply_fields(&mut draft, args)?;
            let root = match &old.workspace_id {
                Some(w) => Some(store.workspace_root(w).map_err(core)?),
                None => None,
            };
            let plan = plan_assignees(store, args, root.as_deref())?;
            let task = store.update_task(id, &draft).map_err(core)?;
            match plan {
                Some(plan) => task_json(&apply_assignees(store, task, plan)?),
                None => task_json(&task),
            }
        }
        "set_assignee" => {
            let task = store.task(required(args, "task_id")?).map_err(core)?;
            let roles = parse_roles(args.get("roles").unwrap_or(&Value::Null))?;
            let root = match &task.workspace_id {
                Some(w) => Some(store.workspace_root(w).map_err(core)?),
                None => None,
            };
            let people = store.people().map_err(core)?;
            let who = find_person(&people, required(args, "person")?, root.as_deref())?;
            if roles.is_empty() {
                // 担当から外す。登録されていない人や担当でない人は、もう外れている
                if let Who::Known { id, .. } = who {
                    if task.roles_of(&id).is_some() {
                        let mut draft = TaskDraft::from(&task);
                        draft.assignee_ids.retain(|p| *p != id);
                        return Ok(
                            task_json(&store.update_task(&task.id, &draft).map_err(core)?)
                                .to_string(),
                        );
                    }
                }
                task_json(&task)
            } else {
                let id = settle_person(store, who, task.workspace_id.as_deref())?;
                let mut task = task;
                if task.roles_of(&id).is_none() {
                    let mut draft = TaskDraft::from(&task);
                    draft.assignee_ids.push(id.clone());
                    task = store.update_task(&task.id, &draft).map_err(core)?;
                }
                // 同期しているタスクでは、役を変えずに担当に加えるだけにする
                if store.synced_with(&task).map_err(core)?.is_some() {
                    let mut out = task_json(&task);
                    out["synced_with"] = json!(store.synced_with(&task).map_err(core)?);
                    return Ok(out.to_string());
                }
                task_json(
                    &store
                        .set_assignee_roles(&task.id, &id, roles)
                        .map_err(core)?,
                )
            }
        }
        "set_assignee_done" => {
            let task = store.task(required(args, "task_id")?).map_err(core)?;
            let done = match args.get("done") {
                Some(Value::Bool(b)) => *b,
                other => {
                    return Err(format!(
                        "done が正しくありません: {}",
                        other.unwrap_or(&Value::Null)
                    ))
                }
            };
            let key = required(args, "person")?;
            // 探すのはこのタスクの担当者だけ（担当でない人は、完了にできない）
            let assignees: Vec<Person> = store
                .people()
                .map_err(core)?
                .into_iter()
                .filter(|p| task.roles_of(&p.id).is_some())
                .collect();
            let id = match find_person(&assignees, key, None)? {
                Who::Known { id, .. } => id,
                Who::New(name) => {
                    return Err(format!("「{name}」はこのタスクの担当者ではありません"))
                }
            };
            task_json(&store.set_assignee_done(&task.id, &id, done).map_err(core)?)
        }
        "move_task" => {
            let id = required(args, "id")?;
            let workspace = optional(args, "workspace_id").filter(|id| !id.is_empty());
            store.move_task(id, workspace).map_err(core)?;
            task_json(&store.task(id).map_err(core)?)
        }
        "delete_task" => {
            let id = required(args, "id")?;
            store.delete_task(id).map_err(core)?;
            json!({"deleted": id})
        }
        "add_comment" => {
            let new = malakt_core::NewComment {
                body: required(args, "body")?.to_owned(),
                review: args.get("review").and_then(Value::as_bool) == Some(true),
                reply_to: optional(args, "reply_to")
                    .filter(|id| !id.is_empty())
                    .map(str::to_owned),
                agent_run: agent_run_arg(args)?,
                ..Default::default()
            };
            let comment = store
                .add_comment_with(required(args, "task_id")?, author_id, &new)
                .map_err(core)?;
            json!({"id": comment.id})
        }
        "import_tasks" => import_json(store, args, read_import(args))?,
        "create_workspace" => {
            let parent = optional(args, "parent_id").filter(|id| !id.is_empty());
            let w = store
                .create_workspace(parent, required(args, "name")?)
                .map_err(core)?;
            json!({"id": w.id, "name": w.name, "parent_id": w.parent_id})
        }
        "create_person" => {
            let name = required(args, "name")?;
            let p = match optional(args, "workspace_id").filter(|id| !id.is_empty()) {
                Some(workspace) => store.create_local_person(name, workspace),
                None => store.create_person(name, false),
            }
            .map_err(core)?;
            person_json(&p)
        }
        "update_workspace" => {
            let id = required(args, "id")?;
            let before = store.workspace(id).map_err(core)?;
            let name = optional(args, "name").map(str::trim);
            if name == Some("") {
                return Err("name が空です".into());
            }
            // 移す先を先に確かめて、名前だけ変わることがないようにする
            let parent = match args.get("parent_id") {
                None => None,
                Some(Value::Null) => Some(None),
                Some(Value::String(s)) if s.is_empty() => Some(None),
                Some(Value::String(s)) => {
                    let inside = store.workspace_subtree_ids(id).map_err(core)?;
                    if inside.iter().any(|w| w == s) {
                        return Err("ワークスペースを、自分かその中へは移せません".into());
                    }
                    store.workspace(s).map_err(core)?;
                    Some(Some(s.as_str()))
                }
                Some(other) => return Err(format!("parent_id が正しくありません: {other}")),
            };
            let index = match args.get("index") {
                None => None,
                Some(v) => Some(
                    v.as_u64()
                        .ok_or_else(|| format!("index が正しくありません: {v}"))?
                        as usize,
                ),
            };
            if let Some(name) = name.filter(|n| *n != before.name) {
                store.rename_workspace(id, name).map_err(core)?;
            }
            match index {
                Some(index) => {
                    let parent = parent.unwrap_or(before.parent_id.as_deref());
                    store.place_workspace(id, parent, index).map_err(core)?;
                }
                None => {
                    if let Some(parent) = parent.filter(|p| *p != before.parent_id.as_deref()) {
                        store.move_workspace(id, parent).map_err(core)?;
                    }
                }
            }
            workspace_json(&store.workspace(id).map_err(core)?)
        }
        "delete_workspace" => {
            let id = required(args, "id")?;
            store.delete_workspace(id).map_err(core)?;
            json!({"deleted": id})
        }
        "update_person" => {
            let id = required(args, "id")?;
            let person = person_by_id(store, id)?;
            let name = optional(args, "name").unwrap_or(&person.name);
            let note = optional(args, "note").unwrap_or(&person.note);
            let workspaces = match args.get("workspace_ids") {
                None => None,
                Some(v) => Some(strings(v, "workspace_ids")?),
            };
            // 先に確かめて、名前だけ変わることがないようにする
            if let Some(ids) = &workspaces {
                if person.is_self && !ids.is_empty() {
                    return Err("「自分」は、すべてのワークスペースで使います".into());
                }
                for w in ids {
                    store.workspace(w).map_err(core)?;
                }
            }
            if name.trim().is_empty() {
                return Err("name が空です".into());
            }
            store.update_person(id, name, note).map_err(core)?;
            if let Some(ids) = workspaces {
                store.set_person_workspaces(id, &ids).map_err(core)?;
            }
            person_json(&person_by_id(store, id)?)
        }
        "delete_person" => {
            let id = required(args, "id")?;
            if person_by_id(store, id)?.is_self {
                return Err("「自分」は削除できません".into());
            }
            store.delete_person(id).map_err(core)?;
            json!({"deleted": id})
        }
        "update_comment" => {
            let id = required(args, "id")?;
            let comment = store.comment(id).map_err(core)?;
            let body = optional(args, "body");
            let flag = |key: &str| -> Result<Option<bool>, String> {
                match args.get(key) {
                    None => Ok(None),
                    Some(Value::Bool(b)) => Ok(Some(*b)),
                    Some(other) => Err(format!("{key} が正しくありません: {other}")),
                }
            };
            let (pinned, resolved) = (flag("pinned")?, flag("resolved")?);
            // 先に確かめて、一部だけ変わることがないようにする
            if body.is_some_and(|b| b.trim().is_empty()) {
                return Err("body が空です".into());
            }
            if resolved.is_some() && !comment.is_thread_root() {
                return Err("解決済みにできるのはレビューコメントだけです".into());
            }
            if let Some(body) = body.filter(|b| *b != comment.body) {
                store.update_comment(id, body).map_err(core)?;
            }
            if let Some(pinned) = pinned {
                store.set_comment_pinned(id, pinned).map_err(core)?;
            }
            if let Some(resolved) = resolved {
                store.set_comment_resolved(id, resolved).map_err(core)?;
            }
            comment_json(&store.comment(id).map_err(core)?)
        }
        "delete_comment" => {
            let id = required(args, "id")?;
            store.delete_comment(id).map_err(core)?;
            json!({"deleted": id})
        }
        "link_task" => {
            let id = required(args, "id")?;
            let workspace = required(args, "workspace_id")?;
            let linked = args
                .get("linked")
                .and_then(Value::as_bool)
                .ok_or("linked が必要です")?;
            let task = if linked {
                store.link_task(id, workspace)
            } else {
                store.unlink_task(id, workspace)
            }
            .map_err(core)?;
            task_json(&task)
        }
        "reorder_tasks" => {
            let ids = strings(args.get("ids").unwrap_or(&Value::Null), "ids")?;
            for id in &ids {
                store.task(id).map_err(core)?;
            }
            store.set_task_order(&ids).map_err(core)?;
            json!({"ordered": ids.len()})
        }
        "add_attachment" => {
            let task_id = required(args, "task_id")?;
            let (name, bytes) = read_upload(required(args, "path")?)?;
            let a = store
                .add_attachment(task_id, author_id, &name, &bytes)
                .map_err(core)?;
            json!({"id": a.id, "name": a.name, "size": a.size})
        }
        "delete_attachment" => {
            let id = required(args, "id")?;
            store.delete_attachment(id).map_err(core)?;
            json!({"deleted": id})
        }
        "issue_ticket" => {
            let task_id = required(args, "task_id")?;
            let person = optional(args, "person_id").filter(|id| !id.is_empty());
            let ticket = store.issue_ticket(task_id, person).map_err(core)?;
            json!({
                "ticket": ticket.secret,
                "person_id": ticket.person_id,
                "whole_task": ticket.whole_task,
                "usage": "malakt-mahoz redeem <ticket> --message \"完了報告\"",
            })
        }
        "revoke_tickets" => {
            let task_id = required(args, "task_id")?;
            json!({"revoked": store.revoke_tickets(task_id).map_err(core)?})
        }
        "list_categories" => match optional(args, "workspace_id") {
            Some("unfiled") => json!(store.categories(Scope::Unfiled).map_err(core)?),
            Some(id) if !id.is_empty() => json!(store.categories(id).map_err(core)?),
            // ラベルはワークスペースごとなので、まとめずにワークスペースごとに返す
            _ => {
                let mut rows = Vec::new();
                for ws in store.workspaces().map_err(core)? {
                    if ws.parent_id.is_some() {
                        continue;
                    }
                    let categories = store.categories(ws.id.as_str()).map_err(core)?;
                    if !categories.is_empty() {
                        rows.push(json!({
                            "workspace_id": ws.id,
                            "workspace": ws.name,
                            "categories": categories,
                        }));
                    }
                }
                let unfiled = store.categories(Scope::Unfiled).map_err(core)?;
                if !unfiled.is_empty() {
                    rows.push(json!({"workspace_id": "unfiled", "categories": unfiled}));
                }
                json!(rows)
            }
        },
        "list_notices" => {
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .map_or(50, |n| n.clamp(1, 200) as usize);
            store
                .notices(limit)
                .map_err(core)?
                .iter()
                .map(|n| {
                    json!({
                        "id": n.id,
                        "text": n.headline(),
                        "task_id": n.task_id,
                        "excerpt": n.excerpt,
                        "unread": n.is_unread(),
                        "at": malakt_core::view::format_datetime(n.created_at),
                    })
                })
                .collect()
        }
        "mark_notices_read" => match args.get("ids") {
            None => json!({"read": store.mark_all_notices_read().map_err(core)?}),
            Some(v) => {
                let ids = strings(v, "ids")?;
                for id in &ids {
                    store.mark_notice_read(id).map_err(core)?;
                }
                json!({"read": ids.len()})
            }
        },
        "get_done_notices" => done_notices_json(store)?,
        "set_done_notices" => {
            let mut notices = store.done_notices().map_err(core)?;
            if let Some(v) = args.get("enabled") {
                notices.enabled = v
                    .as_bool()
                    .ok_or_else(|| format!("enabled が正しくありません: {v}"))?;
            }
            if let Some(v) = args.get("when") {
                notices.when = v
                    .as_str()
                    .and_then(malakt_core::done_notice::When::parse)
                    .ok_or_else(|| format!("when が正しくありません: {v}"))?;
            }
            if let Some(v) = args.get("roles") {
                notices.roles = parse_roles(v)?;
            }
            if let Some(v) = args.get("muted_people") {
                let people = store.people().map_err(core)?;
                let mut ids = Vec::new();
                for key in strings(v, "muted_people")? {
                    match find_person(&people, &key, None)? {
                        Who::Known { id, .. } => ids.push(id),
                        Who::New(name) => return Err(format!("「{name}」という担当者はいません")),
                    }
                }
                notices.muted_people = ids;
            }
            if let Some(v) = args.get("muted_workspaces") {
                notices.muted_workspaces = strings(v, "muted_workspaces")?;
            }
            store.set_done_notices(&notices).map_err(core)?;
            done_notices_json(store)?
        }
        "get_pomodoro" => pomodoro_json(store)?,
        "pomodoro" => {
            use malakt_core::pomodoro::{Media, Op};
            let now = malakt_core::now_ms();
            let task = match args.get("task_id") {
                None | Some(Value::Null) => None,
                Some(Value::String(id)) if id.trim().is_empty() => None,
                Some(Value::String(id)) => Some(id.trim().to_owned()),
                Some(other) => return Err(format!("task_id が正しくありません: {other}")),
            };
            let op = match required(args, "action")? {
                "start" => Some(Op::Start {
                    task: args.get("task_id").map(|_| task.clone()),
                }),
                "pause" => Some(Op::Pause),
                "stop" => Some(Op::Stop),
                "skip" => Some(Op::Skip),
                "set_task" => Some(Op::SetTask(task.clone())),
                "set_settings" => None,
                other => return Err(format!("action が正しくありません: {other}")),
            };
            match op {
                Some(op) => {
                    store.pomodoro(op, now).map_err(core)?;
                }
                None => {
                    let mut settings = store.pomodoro_settings().map_err(core)?;
                    let minutes = |key: &str| -> Result<Option<u32>, String> {
                        match args.get(key) {
                            None => Ok(None),
                            Some(v) => v
                                .as_u64()
                                .and_then(|n| u32::try_from(n).ok())
                                .map(Some)
                                .ok_or_else(|| format!("{key} が正しくありません: {v}")),
                        }
                    };
                    let media = |key: &str| -> Result<Option<Media>, String> {
                        match args.get(key) {
                            None => Ok(None),
                            Some(v) => {
                                v.as_str().and_then(Media::parse).map(Some).ok_or_else(|| {
                                    format!("{key} は none / play / pause です: {v}")
                                })
                            }
                        }
                    };
                    if let Some(m) = minutes("work_minutes")? {
                        settings.work = m;
                    }
                    if let Some(m) = minutes("short_break_minutes")? {
                        settings.short_break = m;
                    }
                    if let Some(m) = minutes("long_break_minutes")? {
                        settings.long_break = m;
                    }
                    if let Some(m) = minutes("rounds")? {
                        settings.rounds = m;
                    }
                    match args.get("auto_break") {
                        None => {}
                        Some(Value::Bool(b)) => settings.auto_break = *b,
                        Some(other) => {
                            return Err(format!("auto_break が正しくありません: {other}"))
                        }
                    }
                    if let Some(m) = media("work_media")? {
                        settings.work_media = m;
                    }
                    if let Some(m) = media("break_media")? {
                        settings.break_media = m;
                    }
                    let face = face_arg(args, malakt_core::face::Owner::Pomodoro)?;
                    store.set_pomodoro_settings(&settings).map_err(core)?;
                    if let Some(face) = face {
                        store
                            .set_face(malakt_core::face::Owner::Pomodoro, face)
                            .map_err(core)?;
                    }
                }
            }
            pomodoro_json(store)?
        }
        "get_timer" => timer_json(store)?,
        "timer" => {
            use malakt_core::timer::{parse_length, Mode, Op};
            let now = malakt_core::now_ms();
            let mode = match args.get("mode") {
                None | Some(Value::Null) => None,
                Some(v) => Some(
                    v.as_str()
                        .and_then(Mode::parse)
                        .ok_or_else(|| format!("mode は countdown / stopwatch です: {v}"))?,
                ),
            };
            let seconds = match (args.get("seconds"), args.get("text")) {
                (Some(v), _) if !v.is_null() => Some(
                    v.as_i64()
                        .ok_or_else(|| format!("seconds が正しくありません: {v}"))?,
                ),
                (_, Some(Value::String(text))) if !text.trim().is_empty() => Some(
                    parse_length(text).ok_or_else(|| format!("text の時間が読めません: {text}"))?,
                ),
                (_, Some(v)) if !v.is_null() && !v.is_string() => {
                    return Err(format!("text が正しくありません: {v}"))
                }
                _ => None,
            };
            // 長さを渡したら、ストップウォッチのままでもカウントダウンにする（mode を渡したらそれに従う）
            let mode = mode.or(seconds.map(|_| Mode::Countdown));
            let face = face_arg(args, malakt_core::face::Owner::Timer)?;
            let mut ops = Vec::new();
            match required(args, "action")? {
                "start" => {
                    ops.extend(mode.map(Op::SetMode));
                    ops.extend(seconds.map(Op::SetLength));
                    ops.push(Op::Start);
                }
                "pause" => ops.push(Op::Pause),
                "reset" => ops.push(Op::Reset),
                "set" => {
                    if mode.is_none() && seconds.is_none() && face.is_none() {
                        return Err("set には seconds か text か mode か face を渡します".into());
                    }
                    ops.extend(mode.map(Op::SetMode));
                    ops.extend(seconds.map(Op::SetLength));
                }
                "add" => ops.push(Op::Add(
                    seconds.ok_or("add には seconds か text を渡します")?,
                )),
                other => return Err(format!("action が正しくありません: {other}")),
            }
            for op in ops {
                store.timer(op, now).map_err(core)?;
            }
            if let Some(face) = face {
                store
                    .set_face(malakt_core::face::Owner::Timer, face)
                    .map_err(core)?;
            }
            timer_json(store)?
        }
        "list_work_logs" => {
            let since = match optional(args, "since").filter(|s| !s.trim().is_empty()) {
                Some(day) => Some(
                    malakt_core::pomodoro::day_start(day.trim())
                        .ok_or_else(|| format!("since は YYYY-MM-DD です: {day}"))?,
                ),
                None => None,
            };
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .map_or(LIST_LIMIT, |n| (n as usize).clamp(1, 500));
            let task_id = optional(args, "task_id").filter(|s| !s.is_empty());
            if let Some(id) = task_id {
                store.task(id).map_err(core)?;
            }
            let logs = store.work_logs(task_id, since, limit).map_err(core)?;
            let total: i64 = logs.iter().map(|l| l.seconds).sum();
            json!({
                "logs": logs.iter().map(|l| json!({
                    "task_id": l.task_id,
                    "started_at": malakt_core::view::format_datetime(l.started_at),
                    "ended_at": malakt_core::view::format_datetime(l.ended_at),
                    "seconds": l.seconds,
                })).collect::<Vec<_>>(),
                "total_seconds": total,
                "total_text": malakt_core::pomodoro::duration_label(total),
            })
        }
        "get_due_alerts" => due_alerts_json(store, optional(args, "task_id"))?,
        "set_repeat" => {
            use malakt_core::repeat;
            let id = required(args, "task_id")?;
            let task = store.task(id).map_err(core)?;
            let old = store.repeat(id).map_err(core)?;
            let now = malakt_core::view::now();
            // 先に全部の値を確かめ、1 つでも正しくなければ何も変えない
            let rule = match args.get("repeat") {
                None => None,
                Some(Value::Null) => Some(None),
                Some(v) => {
                    // 変えるときは、今の起点のまま
                    let from = old
                        .as_ref()
                        .map_or_else(|| repeat::anchor(&task, &now), |r| r.rule.from.clone());
                    Some(Some(parse_rule(v, "repeat", &from)?))
                }
            };
            let ai = optional(args, "ai_instruction");
            if rule.is_none() && ai.is_none() {
                return Err("repeat か ai_instruction のどちらかを渡してください".into());
            }
            if let Some(text) = ai {
                if text.trim().chars().count() > repeat::MAX_AI_CHARS {
                    return Err(format!(
                        "AI への指示は {} 文字までです",
                        repeat::MAX_AI_CHARS
                    ));
                }
                let will_repeat = match &rule {
                    Some(rule) => rule.is_some(),
                    None => old.is_some(),
                };
                if !will_repeat && !text.trim().is_empty() {
                    return Err("AI への指示は、繰り返しのあるタスクにだけ付けられます".into());
                }
            }
            if let Some(rule) = &rule {
                store.set_repeat(id, rule.as_ref(), &now).map_err(core)?;
            }
            if let Some(text) = ai {
                if store.repeat(id).map_err(core)?.is_some() {
                    store.set_repeat_ai(id, text, &now).map_err(core)?;
                }
            }
            json!({"task_id": id, "repeat": repeat_json(store, id)?})
        }
        "list_schedules" => {
            let json_of = |list: &[malakt_core::schedule::Schedule]| {
                list.iter()
                    .map(|s| schedule_json(store, s))
                    .collect::<Result<Vec<Value>, String>>()
            };
            match optional(args, "workspace_id").filter(|w| !w.is_empty()) {
                Some(id) => {
                    store.workspace(id).map_err(core)?;
                    Value::Array(json_of(&store.schedules(Some(id)).map_err(core)?)?)
                }
                None => {
                    let mut workspaces = Vec::new();
                    for w in store.workspaces().map_err(core)? {
                        let list = store.schedules(Some(&w.id)).map_err(core)?;
                        if !list.is_empty() {
                            workspaces.push(json!({
                                "id": w.id,
                                "name": w.name,
                                "schedules": json_of(&list)?,
                            }));
                        }
                    }
                    let outside = json_of(&store.schedules(None).map_err(core)?)?;
                    json!({"outside": outside, "workspaces": workspaces})
                }
            }
        }
        "create_schedule" => {
            let workspace = optional(args, "workspace_id").filter(|w| !w.is_empty());
            let now = malakt_core::view::now();
            let root = match workspace {
                Some(w) => Some(store.workspace_root(w).map_err(core)?),
                None => None,
            };
            // 先に全部の値を確かめ、1 つでも正しくなければ何も作らない
            let (mut patch, plan) = schedule_patch(
                store,
                args,
                malakt_core::date_of(&now),
                None,
                root.as_deref(),
            )?;
            let title = required(args, "title")?;
            if let Some(ids) = &patch.assignee_ids {
                let people = store.people().map_err(core)?;
                if let Some(id) = ids.iter().find(|id| !people.iter().any(|p| &p.id == *id)) {
                    return Err(format!("担当者 {id} が見つかりません"));
                }
            }
            if let Some(text) = &patch.ai {
                if text.trim().chars().count() > malakt_core::repeat::MAX_AI_CHARS {
                    return Err(format!(
                        "AI への指示は {} 文字までです",
                        malakt_core::repeat::MAX_AI_CHARS
                    ));
                }
            }
            for key in ["due_days", "start_days"] {
                let days = if key == "due_days" {
                    patch.due_days
                } else {
                    patch.task.as_ref().map(|t| t.start_days)
                };
                if let Some(Some(days)) = days {
                    if !(0..=malakt_core::schedule::MAX_DUE_DAYS).contains(&days) {
                        return Err(format!(
                            "{key} は 0 から {} です",
                            malakt_core::schedule::MAX_DUE_DAYS
                        ));
                    }
                }
            }
            if let Some(Some(time)) = &patch.due_time {
                if !malakt_core::is_valid_time(time) {
                    return Err(format!("due_time が正しくありません: {time}"));
                }
            }
            if let Some(task) = &patch.task {
                let count = patch.assignee_ids.as_ref().map_or(0, Vec::len);
                malakt_core::schedule::clean_template(task, count).map_err(core)?;
                if let Some(parent) = &task.parent_id {
                    store.task(parent).map_err(core)?;
                }
                for id in task.linked_workspace_ids.iter().flatten() {
                    store.workspace(id).map_err(core)?;
                }
            }
            let made = store
                .create_schedule(workspace, title, patch.rule.as_ref(), &now)
                .map_err(core)?;
            let result = (|| {
                if let Some(plan) = plan {
                    settle_schedule_assignees(store, &mut patch, plan, None, workspace)?;
                }
                let rest = malakt_core::schedule::SchedulePatch {
                    title: None,
                    rule: None,
                    ..patch
                };
                store.update_schedule(&made.id, &rest, &now).map_err(core)
            })();
            match result {
                Ok(s) => schedule_json(store, &s)?,
                Err(e) => {
                    // 半分だけの定時タスクを残さない
                    store.delete_schedule(&made.id).map_err(core)?;
                    return Err(e);
                }
            }
        }
        "update_schedule" => {
            let id = required(args, "id")?;
            let old = store.schedule(id).map_err(core)?;
            let now = malakt_core::view::now();
            let root = match &old.workspace_id {
                Some(w) => Some(store.workspace_root(w).map_err(core)?),
                None => None,
            };
            let (mut patch, plan) =
                schedule_patch(store, args, &old.rule.from, Some(&old), root.as_deref())?;
            if let Some(task) = &patch.task {
                let count = patch
                    .assignee_ids
                    .as_ref()
                    .map_or(old.assignee_ids.len(), Vec::len);
                // 担当者を登録する前に、ほかの項目を確かめる
                malakt_core::schedule::clean_template(task, count).map_err(core)?;
                if let Some(parent) = &task.parent_id {
                    store.task(parent).map_err(core)?;
                }
                for id in task.linked_workspace_ids.iter().flatten() {
                    store.workspace(id).map_err(core)?;
                }
            }
            if let Some(plan) = plan {
                settle_schedule_assignees(
                    store,
                    &mut patch,
                    plan,
                    Some(&old),
                    old.workspace_id.as_deref(),
                )?;
            }
            let s = store.update_schedule(id, &patch, &now).map_err(core)?;
            schedule_json(store, &s)?
        }
        "add_schedule_attachment" => {
            let schedule_id = required(args, "schedule_id")?;
            let (name, bytes) = read_upload(required(args, "path")?)?;
            let f = store
                .add_schedule_file(schedule_id, &name, &bytes)
                .map_err(core)?;
            json!({"id": f.id, "name": f.name, "size": f.size})
        }
        "delete_schedule_attachment" => {
            let id = required(args, "id")?;
            store.delete_schedule_file(id).map_err(core)?;
            json!({"deleted": id})
        }
        "delete_schedule" => {
            store.delete_schedule(required(args, "id")?).map_err(core)?;
            json!({"deleted": true})
        }
        "list_routines" => {
            let json_of = |list: &[malakt_core::routine::Routine]| {
                list.iter()
                    .map(|r| routine_json(store, r))
                    .collect::<Result<Vec<Value>, String>>()
            };
            match optional(args, "workspace_id").filter(|w| !w.is_empty()) {
                Some(id) => {
                    store.workspace(id).map_err(core)?;
                    Value::Array(json_of(&store.routines(Some(id)).map_err(core)?)?)
                }
                None => {
                    let mut workspaces = Vec::new();
                    for w in store.workspaces().map_err(core)? {
                        let list = store.routines(Some(&w.id)).map_err(core)?;
                        if !list.is_empty() {
                            workspaces.push(json!({
                                "id": w.id,
                                "name": w.name,
                                "routines": json_of(&list)?,
                            }));
                        }
                    }
                    let outside = json_of(&store.routines(None).map_err(core)?)?;
                    json!({"outside": outside, "workspaces": workspaces})
                }
            }
        }
        "create_routine" => {
            let workspace = optional(args, "workspace_id").filter(|w| !w.is_empty());
            let bot = optional(args, "bot_id").filter(|b| !b.is_empty());
            let name = required(args, "name")?;
            let now = malakt_core::view::now();
            let patch = routine_patch(args, malakt_core::date_of(&now))?;
            let made = store
                .create_routine(workspace, bot, name, patch.rule.as_ref(), &now)
                .map_err(core)?;
            // 残りの項目が正しくなければ、足したものを消して何も残さない
            let rest = malakt_core::routine::RoutinePatch {
                name: None,
                bot_id: None,
                rule: None,
                ..patch
            };
            match store.update_routine(&made.id, &rest, &now) {
                Ok(r) => routine_json(store, &r)?,
                Err(e) => {
                    store.delete_routine(&made.id).map_err(core)?;
                    return Err(core(e));
                }
            }
        }
        "update_routine" => {
            let id = required(args, "id")?;
            let old = store.routine(id).map_err(core)?;
            let now = malakt_core::view::now();
            let patch = routine_patch(args, &old.rule.from)?;
            let r = store.update_routine(id, &patch, &now).map_err(core)?;
            routine_json(store, &r)?
        }
        "run_routine" => {
            let r = store.run_routine_now(required(args, "id")?).map_err(core)?;
            json!({"queued": true, "name": r.name})
        }
        "delete_routine" => {
            store.delete_routine(required(args, "id")?).map_err(core)?;
            json!({"deleted": true})
        }
        "get_task_preferences" => task_prefs_json(store)?,
        "set_task_preferences" => {
            use malakt_core::prefs::{NewAssignee, NewDue, StatsPref, TaskPref, WorkspacePref};
            use malakt_core::timing::{Period, WeekStart};
            let text = |key: &str| -> Result<Option<&str>, String> {
                match args.get(key) {
                    None | Some(Value::Null) => Ok(None),
                    Some(Value::String(v)) => Ok(Some(v.as_str())),
                    Some(v) => Err(format!("{key} は文字列です: {v}")),
                }
            };
            let flag = |key: &str| -> Result<Option<bool>, String> {
                match args.get(key) {
                    None | Some(Value::Null) => Ok(None),
                    Some(Value::Bool(v)) => Ok(Some(*v)),
                    Some(v) => Err(format!("{key} は true か false です: {v}")),
                }
            };
            // 先に全部の値を読んで確かめ、1 つでも正しくなければ何も変えない
            let mut task: Vec<TaskPref> = Vec::new();
            if let Some(v) = text("status")? {
                let status = Status::parse(v)
                    .filter(|s| malakt_core::prefs::NEW_STATUSES.contains(s))
                    .ok_or_else(|| format!("status は needs_action か in_process です: {v}"))?;
                task.push(TaskPref::Status(status));
            }
            if let Some(v) = text("priority")? {
                task.push(TaskPref::Priority(parse_priority(v)?));
            }
            if let Some(v) = text("assignee")? {
                let a = NewAssignee::parse(v)
                    .ok_or_else(|| format!("assignee は me か none です: {v}"))?;
                task.push(TaskPref::Assignee(a));
            }
            if let Some(v) = text("due")? {
                let due = NewDue::parse(v).ok_or_else(|| {
                    format!("due は none・today・tomorrow・week のどれかです: {v}")
                })?;
                task.push(TaskPref::Due(due));
            }
            if args.get("workspace_id").is_some() {
                let id = text("workspace_id")?.filter(|w| !w.is_empty());
                if let Some(id) = id {
                    store.workspace(id).map_err(core)?;
                }
                task.push(TaskPref::Workspace(id.map(str::to_owned)));
            }
            if let Some(on) = flag("remember_quick")? {
                task.push(TaskPref::RememberQuick(on));
            }
            if let Some(on) = flag("all_done_completes")? {
                task.push(TaskPref::AllDoneCompletes(on));
            }
            let mut stats: Vec<StatsPref> = Vec::new();
            if let Some(v) = text("stats_period")? {
                let p = Period::parse(v)
                    .ok_or_else(|| format!("stats_period が正しくありません: {v}"))?;
                stats.push(StatsPref::Period(p));
            }
            if let Some(v) = text("stats_week")? {
                let w = WeekStart::parse(v).ok_or_else(|| {
                    format!("stats_week は rolling・monday・sunday のどれかです: {v}")
                })?;
                stats.push(StatsPref::Week(w));
            }
            let mut ws: Vec<WorkspacePref> = Vec::new();
            if let Some(on) = flag("workspace_first")? {
                ws.push(WorkspacePref::NewFirst(on));
            }
            if let Some(on) = flag("workspace_ai_icon")? {
                ws.push(WorkspacePref::AiIcon(on));
            }
            if task.is_empty() && stats.is_empty() && ws.is_empty() {
                return Err("変える項目を 1 つ以上渡してください".into());
            }
            for pref in &task {
                store.set_task_pref(pref).map_err(core)?;
            }
            for pref in stats {
                store.set_stats_pref(pref).map_err(core)?;
            }
            for pref in ws {
                store.set_workspace_pref(pref).map_err(core)?;
            }
            task_prefs_json(store)?
        }
        "get_time_stats" => {
            use malakt_core::timing::{self, Period};
            let period = match optional(args, "period") {
                None => store.stats_prefs().map_err(core)?.period,
                Some(p) => {
                    Period::parse(p).ok_or_else(|| format!("period が正しくありません: {p}"))?
                }
            };
            let workspace = optional(args, "workspace_id").filter(|w| !w.is_empty());
            let filter = TaskFilter {
                include_descendants: true,
                ..Default::default()
            };
            let tasks = match workspace {
                Some(w) => store.tasks(w, &filter).map_err(core)?,
                None => store.tasks(Scope::All, &filter).map_err(core)?,
            };
            let workspaces = store.workspaces().map_err(core)?;
            let standard = store.time_basis_standard().map_err(core)?;
            let people = store.people().map_err(core)?;
            let me = people.iter().find(|p| p.is_self).map(|p| p.id.clone());
            let now = malakt_core::now_ms();
            let since = period.since(now);
            let items: Vec<timing::Item> = tasks
                .iter()
                .map(|task| timing::Item {
                    task,
                    basis: timing::basis_of(task, &workspaces, standard),
                })
                .collect();
            let total = timing::stats(&items, me.as_deref(), now, since);
            let by_person: Vec<Value> = timing::stats_by_person(&items, me.as_deref(), now, since)
                .into_iter()
                .map(|(id, s)| {
                    let name = id
                        .as_deref()
                        .and_then(|id| people.iter().find(|p| p.id == id))
                        .map(|p| p.name.clone());
                    let mut row = stats_json(&s);
                    row["person_id"] = json!(id);
                    row["name"] = json!(name);
                    row
                })
                .collect();
            let basis = match workspace {
                Some(w) => timing::workspace_basis(&workspaces, w).unwrap_or(standard),
                None => standard,
            };
            json!({
                "workspace_id": workspace,
                "period": period.key(),
                "basis": basis_json(Some(basis)),
                "total": stats_json(&total),
                "by_person": by_person,
            })
        }
        "set_time_basis" => {
            let basis =
                basis_arg(args, "basis")?.ok_or_else(|| "basis を渡してください".to_owned())?;
            match optional(args, "workspace_id").filter(|w| !w.is_empty()) {
                Some(w) => {
                    let ws = store.set_workspace_time_basis(w, basis).map_err(core)?;
                    json!({"workspace_id": ws.id, "basis": basis_json(ws.time_basis)})
                }
                None => {
                    let basis = basis.ok_or_else(|| {
                        "全体の標準は null にできません。start と end を渡してください".to_owned()
                    })?;
                    store.set_time_basis_standard(basis).map_err(core)?;
                    json!({"standard": basis_json(Some(basis))})
                }
            }
        }
        "set_due_alerts" => {
            let task_id = optional(args, "task_id");
            let list = |key: &str| -> Result<Option<Option<Vec<u32>>>, String> {
                match args.get(key) {
                    None => Ok(None),
                    Some(Value::Null) => Ok(Some(None)),
                    Some(Value::Array(items)) => items
                        .iter()
                        .map(|v| {
                            v.as_u64()
                                .and_then(|n| u32::try_from(n).ok())
                                .ok_or_else(|| format!("{key} は 0 以上の整数の並びです: {v}"))
                        })
                        .collect::<Result<Vec<u32>, String>>()
                        .map(|v| Some(Some(v))),
                    Some(v) => Err(format!("{key} は整数の並びです: {v}")),
                }
            };
            let timed = list("timed_minutes")?;
            let date = list("date_days")?;
            let hour = match args.get("hour") {
                None | Some(Value::Null) => None,
                Some(v) => Some(
                    v.as_u64()
                        .and_then(|n| u32::try_from(n).ok())
                        .ok_or_else(|| format!("hour は 0〜23 です: {v}"))?,
                ),
            };
            if timed.is_none() && date.is_none() && hour.is_none() {
                return Err("timed_minutes・date_days・hour のどれかを渡してください".into());
            }
            // 先に全部の値を確かめ、1 つでも正しくなければ何も変えない
            for values in [&timed, &date].into_iter().flatten().flatten() {
                if values.len() > malakt_core::alert::MAX_ALERTS {
                    return Err(format!(
                        "通知は 1 つの期限に {} 個までです",
                        malakt_core::alert::MAX_ALERTS
                    ));
                }
            }
            if let Some(v) = timed.as_ref().and_then(Option::as_deref) {
                malakt_core::alert::clean_timed(v).map_err(core)?;
            }
            if let Some(v) = date.as_ref().and_then(Option::as_deref) {
                malakt_core::alert::clean_date(v).map_err(core)?;
            }
            match task_id {
                Some(id) => {
                    if hour.is_some() {
                        return Err(
                            "hour は全体の標準だけで変えられます（task_id を省いてください）"
                                .into(),
                        );
                    }
                    let mut own = store.task_alerts(id).map_err(core)?;
                    if let Some(v) = timed {
                        own.timed = v;
                    }
                    if let Some(v) = date {
                        own.date = v;
                    }
                    store.set_task_alerts(&own).map_err(core)?;
                }
                None => {
                    if matches!(timed, Some(None)) || matches!(date, Some(None)) {
                        return Err(
                            "全体の標準には null を渡せません。[] で知らせないにできます".into(),
                        );
                    }
                    if let Some(hour) = hour {
                        store.set_due_alert_hour(hour).map_err(core)?;
                    }
                    if let Some(Some(v)) = &timed {
                        store.set_due_alert_timed(v).map_err(core)?;
                    }
                    if let Some(Some(v)) = &date {
                        store.set_due_alert_date(v).map_err(core)?;
                    }
                }
            }
            due_alerts_json(store, task_id)?
        }
        "get_workspace_settings" => {
            let id = required(args, "id")?;
            let workspace = store.workspace(id).map_err(core)?;
            let defaults = store.task_defaults(id).map_err(core)?;
            let (due, due_days, due_date) = match &defaults.due {
                DueRule::None => ("none", None, None),
                DueRule::Relative { days } => ("relative", Some(*days), None),
                DueRule::Fixed { date } => ("fixed", None, Some(date.clone())),
            };
            json!({
                "id": id,
                "date": workspace.date,
                "assignee_ids": defaults.assignee_ids,
                "due": due,
                "due_days": due_days,
                "due_date": due_date,
                "due_time": defaults.due_time,
                "priority": defaults.priority.map(priority_name),
                "categories": defaults.categories,
                "description": defaults.description,
                "link_workspace_ids": defaults.link_workspace_ids,
                "terminal_dir": store.setting(&workspace_dir_key(id)).map_err(core)?.unwrap_or_default(),
            })
        }
        "list_ai_rules" => match optional(args, "workspace_id").filter(|w| !w.is_empty()) {
            Some(id) => {
                store.workspace(id).map_err(core)?;
                store
                    .ai_rules(Some(id))
                    .map_err(core)?
                    .iter()
                    .map(rule_json)
                    .collect()
            }
            None => {
                let mut workspaces = Vec::new();
                for w in store.workspaces().map_err(core)? {
                    let rules = store.ai_rules(Some(&w.id)).map_err(core)?;
                    if !rules.is_empty() {
                        workspaces.push(json!({
                            "id": w.id,
                            "name": w.name,
                            "rules": rules.iter().map(rule_json).collect::<Vec<_>>(),
                        }));
                    }
                }
                let global: Vec<Value> = store
                    .ai_rules(None)
                    .map_err(core)?
                    .iter()
                    .map(rule_json)
                    .collect();
                json!({"global": global, "workspaces": workspaces})
            }
        },
        "create_ai_rule" => {
            let workspace = optional(args, "workspace_id").filter(|w| !w.is_empty());
            let patch = rule_patch(args)?;
            let rule = store
                .create_ai_rule(
                    workspace,
                    patch.name.as_deref().unwrap_or_default(),
                    patch.body.as_deref().unwrap_or_default(),
                )
                .map_err(core)?;
            // 有効・無効と使う場面は、足したあとに変える
            let rule = store
                .update_ai_rule(
                    &rule.id,
                    &RulePatch {
                        name: None,
                        body: None,
                        ..patch
                    },
                )
                .map_err(core)?;
            rule_json(&rule)
        }
        "update_ai_rule" => {
            let id = required(args, "id")?;
            rule_json(&store.update_ai_rule(id, &rule_patch(args)?).map_err(core)?)
        }
        "delete_ai_rule" => {
            store.delete_ai_rule(required(args, "id")?).map_err(core)?;
            json!({"deleted": true})
        }
        "list_artifacts" => match optional(args, "task_id").filter(|t| !t.is_empty()) {
            Some(task) => {
                store.task(task).map_err(core)?;
                store.task_artifacts(task)
            }
            None => store.artifacts(),
        }
        .map_err(core)?
        .iter()
        .map(artifact_info_json)
        .collect(),
        "get_artifact" => {
            let artifact = store.artifact(required(args, "id")?).map_err(core)?;
            let mut out = artifact_json(&artifact);
            out["content"] = json!(artifact.body);
            out
        }
        "create_artifact" => {
            let artifact = store
                .create_artifact(
                    optional(args, "task_id").filter(|t| !t.is_empty()),
                    required(args, "title")?,
                    artifact_kind(args)?.unwrap_or_default(),
                    required(args, "content")?,
                )
                .map_err(core)?;
            artifact_json(&artifact)
        }
        "update_artifact" => {
            let id = required(args, "id")?;
            let body = match (optional(args, "content"), args.get("edits")) {
                (Some(_), Some(edits)) if !edits.is_null() => {
                    return Err("content と edits は、どちらか一方だけを渡してください".into())
                }
                (Some(content), _) => Some(content.to_owned()),
                (None, Some(edits)) if !edits.is_null() => {
                    let now = store.artifact(id).map_err(core)?.body;
                    Some(edited_artifact(&now, edits)?)
                }
                _ => None,
            };
            let patch = malakt_core::artifact::Patch {
                title: optional(args, "title").map(str::to_owned),
                kind: artifact_kind(args)?,
                body,
                task_id: optional(args, "task_id")
                    .map(|task| (!task.is_empty()).then(|| task.to_owned())),
            };
            artifact_json(&store.update_artifact(id, &patch).map_err(core)?)
        }
        "delete_artifact" => {
            store.delete_artifact(required(args, "id")?).map_err(core)?;
            json!({"deleted": true})
        }
        "list_ai_bots" => {
            let main = store.main_ai_bot().map_err(core)?.id;
            store
                .ai_bots()
                .map_err(core)?
                .iter()
                .map(|b| bot_json(b, &main))
                .collect()
        }
        "create_ai_bot" => {
            let patch = bot_patch(args);
            let bot = store
                .create_ai_bot(
                    patch.name.as_deref().unwrap_or_default(),
                    patch.instructions.as_deref().unwrap_or_default(),
                )
                .map_err(core)?;
            shown_bot(store, &bot)?
        }
        "update_ai_bot" => {
            let id = required(args, "id")?;
            let main = match args.get("main") {
                None | Some(Value::Null) => false,
                Some(Value::Bool(true)) => true,
                Some(Value::Bool(false)) => {
                    return Err(
                        "main は true だけを渡せます。メインの bot を変えるには、次にメインにする bot に main: true を渡してください".into(),
                    )
                }
                Some(other) => return Err(format!("main が正しくありません: {other}")),
            };
            let bot = store.update_ai_bot(id, &bot_patch(args)).map_err(core)?;
            if main {
                store.set_main_ai_bot(id).map_err(core)?;
            }
            shown_bot(store, &bot)?
        }
        "delete_ai_bot" => {
            store.delete_ai_bot(required(args, "id")?).map_err(core)?;
            json!({"deleted": true})
        }
        "remember_for_bot" => {
            let bot = store
                .remember_ai_bot(required(args, "bot_id")?, required(args, "fact")?)
                .map_err(core)?;
            shown_bot(store, &bot)?
        }
        "forget_for_bot" => {
            let bot = store
                .forget_ai_bot(required(args, "bot_id")?, required(args, "fact")?)
                .map_err(core)?;
            shown_bot(store, &bot)?
        }
        "update_workspace_settings" => {
            let id = required(args, "id")?;
            store.workspace(id).map_err(core)?;
            let mut defaults = store.task_defaults(id).map_err(core)?;
            if let Some(v) = args.get("assignee_ids") {
                defaults.assignee_ids = strings(v, "assignee_ids")?;
            }
            if let Some(v) = args.get("categories") {
                defaults.categories = strings(v, "categories")?;
            }
            if let Some(v) = args.get("link_workspace_ids") {
                defaults.link_workspace_ids = strings(v, "link_workspace_ids")?;
            }
            if let Some(v) = optional(args, "description") {
                defaults.description = v.to_owned();
            }
            if let Some(v) = optional(args, "due_time") {
                defaults.due_time = v.to_owned();
            }
            match args.get("priority") {
                None => {}
                Some(Value::Null) => defaults.priority = None,
                Some(Value::String(s)) => defaults.priority = Some(parse_priority(s)?),
                Some(other) => return Err(format!("priority が正しくありません: {other}")),
            }
            let now = malakt_core::view::now();
            let days = args.get("due_days").map(|v| {
                v.as_i64()
                    .and_then(|n| i32::try_from(n).ok())
                    .ok_or_else(|| format!("due_days が正しくありません: {v}"))
            });
            let date_of = |key: &str| optional(args, key).map(|d| when::resolve(d, &now, None));
            match optional(args, "due") {
                None => {
                    // 決め方はそのままで、日数か日付だけを変える
                    match &mut defaults.due {
                        DueRule::Relative { days: d } => {
                            if let Some(days) = days {
                                *d = days?;
                            }
                        }
                        DueRule::Fixed { date } => {
                            if let Some(d) = date_of("due_date") {
                                *date = d;
                            }
                        }
                        DueRule::None => {}
                    }
                }
                Some("none") => defaults.due = DueRule::None,
                Some("relative") => {
                    defaults.due = DueRule::Relative {
                        days: days.transpose()?.unwrap_or(0),
                    }
                }
                Some("fixed") => {
                    defaults.due = DueRule::Fixed {
                        date: date_of("due_date")
                            .ok_or("due が fixed のときは due_date が必要です")?,
                    }
                }
                Some(other) => return Err(format!("due が正しくありません: {other}")),
            }
            let date = match args.get("date") {
                None => None,
                Some(Value::Null) => Some(None),
                Some(Value::String(s)) if s.trim().is_empty() => Some(None),
                Some(Value::String(s)) => Some(Some(when::resolve(s, &now, None))),
                Some(other) => return Err(format!("date が正しくありません: {other}")),
            };
            let dir = optional(args, "terminal_dir").map(str::trim);
            if let Some(dir) = dir.filter(|d| !d.is_empty()) {
                if !expand_dir(dir).is_dir() {
                    return Err(format!("フォルダーが見つかりません: {dir}"));
                }
            }
            // 先に全部を確かめて、一部だけ保存されることがないようにする
            malakt_core::defaults::clean(&defaults).map_err(core)?;
            if let Some(Some(d)) = &date {
                if !malakt_core::is_valid_date(d) {
                    return Err(format!("date が正しくありません: {d}"));
                }
            }
            if let Some(date) = date {
                store
                    .set_workspace_date(id, date.as_deref())
                    .map_err(core)?;
            }
            store.set_task_defaults(&defaults).map_err(core)?;
            if let Some(dir) = dir {
                store
                    .set_setting(&workspace_dir_key(id), (!dir.is_empty()).then_some(dir))
                    .map_err(core)?;
            }
            return execute(
                store,
                author_id,
                "get_workspace_settings",
                &json!({"id": id}),
            );
        }
        other => return Err(format!("{other} というツールはありません")),
    };
    Ok(value.to_string())
}

/// 長い文の、最初の行の頭。ツールの行に出す。
pub fn head_line(text: &str) -> String {
    let line = text.lines().next().unwrap_or_default();
    let head: String = line.chars().take(60).collect();
    let more = if head.len() < text.trim_end().len() {
        "…"
    } else {
        ""
    };
    format!("{head}{more}")
}

/// 画面に出す、ツールの呼び出しの短い説明。
pub fn summary(name: &str, args: &Value) -> String {
    let arg = |key: &str| optional(args, key).unwrap_or_default().to_owned();
    match name {
        "list_workspaces" => "ワークスペース一覧を取得".into(),
        "list_people" => "担当者一覧を取得".into(),
        "list_tasks" => match optional(args, "query") {
            Some(q) if !q.is_empty() => format!("タスクを検索: {q}"),
            _ => "タスク一覧を取得".into(),
        },
        "get_task" => "タスクを取得".into(),
        "get_workspace" => "ワークスペースを取得".into(),
        "create_task" => format!("タスクを作成: {}", arg("title")),
        "update_task" => "タスクを更新".into(),
        "set_assignee" => match args.get("roles").and_then(Value::as_array) {
            Some(r) if r.is_empty() => format!("担当から外す: {}", arg("person")),
            Some(r) => format!(
                "担当者の役を設定: {}（{}）",
                arg("person"),
                r.iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join("・")
            ),
            None => format!("担当者の役を設定: {}", arg("person")),
        },
        "set_assignee_done" => {
            if args.get("done").and_then(Value::as_bool) == Some(false) {
                format!("担当者の完了を外す: {}", arg("person"))
            } else {
                format!("担当者の分を完了にする: {}", arg("person"))
            }
        }
        "move_task" => "タスクを移動".into(),
        "delete_task" => "タスクを削除".into(),
        "add_comment" => "コメントを追加".into(),
        "import_tasks" => match arg("source").as_str() {
            "slack_reminders" => "Slack のリマインダーを取り込む".into(),
            "slack_list" => "Slack リストを取り込む".into(),
            _ => format!("タスクを取り込む: {}", arg("path")),
        },
        "create_workspace" => format!("ワークスペースを作成: {}", arg("name")),
        "create_person" => format!("担当者を追加: {}", arg("name")),
        "update_workspace" => "ワークスペースを更新".into(),
        "delete_workspace" => "ワークスペースを削除".into(),
        "update_person" => "担当者を更新".into(),
        "delete_person" => "担当者を削除".into(),
        "update_comment" => "コメントを更新".into(),
        "delete_comment" => "コメントを削除".into(),
        "link_task" => "タスクの同期を変更".into(),
        "reorder_tasks" => "タスクを並べ替え".into(),
        "add_attachment" => format!("ファイルを添付: {}", arg("path")),
        "delete_attachment" => "添付を削除".into(),
        "issue_ticket" => "完了チケットを発行".into(),
        "revoke_tickets" => "完了チケットを取り消し".into(),
        "list_categories" => "ラベル一覧を取得".into(),
        "list_notices" => "通知を取得".into(),
        "mark_notices_read" => "通知を既読にする".into(),
        "get_workspace_settings" => "ワークスペースの設定を取得".into(),
        "get_done_notices" => "完了の通知の設定を取得".into(),
        "set_done_notices" => "完了の通知の設定を変更".into(),
        "get_pomodoro" => "ポモドーロの状態を取得".into(),
        "pomodoro" => match arg("action").as_str() {
            "start" => "ポモドーロを開始".into(),
            "pause" => "ポモドーロを一時停止".into(),
            "stop" => "ポモドーロを停止".into(),
            "skip" => "ポモドーロの段を飛ばす".into(),
            "set_task" => "ポモドーロのタスクを変更".into(),
            _ => "ポモドーロの設定を変更".into(),
        },
        "list_work_logs" => "作業の記録を取得".into(),
        "get_timer" => "タイマーの状態を取得".into(),
        "timer" => match arg("action").as_str() {
            "start" => "タイマーを開始".into(),
            "pause" => "タイマーを一時停止".into(),
            "reset" => "タイマーをリセット".into(),
            "add" => "タイマーに時間を追加".into(),
            _ if ["seconds", "text", "mode"]
                .iter()
                .all(|key| args.get(*key).is_none_or(Value::is_null))
                && args.get("face").is_some() =>
            {
                "タイマーの表示テーマを変更".into()
            }
            _ => "タイマーの時間を変更".into(),
        },
        "get_due_alerts" => "期限の通知のタイミングを取得".into(),
        "set_due_alerts" => "期限の通知のタイミングを変更".into(),
        "get_time_stats" => "予想工数と所要時間の統計を取得".into(),
        "get_task_preferences" => "タスクとワークスペースの標準を取得".into(),
        "set_task_preferences" => "タスクとワークスペースの標準を変更".into(),
        "set_time_basis" => "所要時間の基準を変更".into(),
        "update_workspace_settings" => "ワークスペースの設定を変更".into(),
        "list_ai_rules" => "AI のルールを取得".into(),
        "create_ai_rule" => format!("AI のルールを追加: {}", arg("name")),
        "update_ai_rule" => "AI のルールを変更".into(),
        "delete_ai_rule" => "AI のルールを削除".into(),
        "list_artifacts" => "アーティファクトの一覧を取得".into(),
        "get_artifact" => "アーティファクトを取得".into(),
        "create_artifact" => format!("アーティファクトを作成: {}", arg("title")),
        "update_artifact" => "アーティファクトを変更".into(),
        "delete_artifact" => "アーティファクトを削除".into(),
        "list_ai_bots" => "AI bot の一覧を取得".into(),
        "create_ai_bot" => format!("AI bot を追加: {}", arg("name")),
        "update_ai_bot" => "AI bot を変更".into(),
        "delete_ai_bot" => "AI bot を削除".into(),
        "remember_for_bot" => format!("覚える: {}", arg("fact")),
        "forget_for_bot" => format!("覚えたことを消す: {}", arg("fact")),
        "list_schedules" => "定時タスクを取得".into(),
        "create_schedule" => format!("定時タスクを追加: {}", arg("title")),
        "update_schedule" => "定時タスクを変更".into(),
        "add_schedule_attachment" => format!("定時タスクにファイルを添付: {}", arg("path")),
        "delete_schedule_attachment" => "定時タスクの添付を外す".into(),
        "delete_schedule" => "定時タスクを削除".into(),
        "list_routines" => "ルーティンを取得".into(),
        "create_routine" => format!("ルーティンを追加: {}", arg("name")),
        "update_routine" => "ルーティンを変更".into(),
        "run_routine" => "ルーティンを今すぐ実行".into(),
        "delete_routine" => "ルーティンを削除".into(),
        "set_repeat" => match args.get("repeat") {
            Some(Value::Null) => "繰り返しを外す".into(),
            _ => "繰り返しを設定".into(),
        },
        GITHUB_FETCH => format!("GitHub から取得: {}", arg("url")),
        REPO_FETCH => {
            let url = arg("url");
            match crate::forge::parse_link(&url) {
                Some(link) => format!("{} から取得: {url}", link.service.name()),
                None => format!("リポジトリから取得: {url}"),
            }
        }
        SLACK_FETCH => format!("Slack から取得: {}", arg("url")),
        RUN_SHELL => format!("コマンドを実行: {}", arg("command")),
        RUN_AGENT => {
            let agent = arg("agent");
            let name = crate::agent::Cli::from_key(&agent).map_or(agent.as_str(), |c| c.label());
            // 頼む文は長いので、最初の行の頭だけを出す
            format!("{name} に頼む: {}", head_line(&arg("prompt")))
        }
        ASK_BOT => format!("ほかの bot に送る: {}", head_line(&arg("message"))),
        RUN_AGENTS => {
            let count = args
                .get("jobs")
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            format!("エージェントに並列で頼む: {count} 件")
        }
        other => other.to_owned(),
    }
}

/// [`summary`] の説明が、出力を AI のタブ（シェル）に出すツール（コマンド、エージェントへの依頼）のものか。
/// チャットのツールの行から、AI のタブを開けるようにするのに使う。
pub fn shows_in_shell(summary: &str) -> bool {
    let shell = self::summary(RUN_SHELL, &Value::Null);
    let agents = self::summary(RUN_AGENTS, &Value::Null);
    let (shell, agents) = (
        shell.trim_end(),
        agents.trim_end_matches(|c: char| c.is_ascii_digit() || c == ' ' || c == '件'),
    );
    summary.starts_with(shell)
        || summary.starts_with(agents)
        || crate::agent::Cli::ALL
            .iter()
            .any(|cli| summary.starts_with(&format!("{} に頼む: ", cli.label())))
}

/// ユーザーのメッセージの最後に添える、今日の日付と今の画面。
/// `extra` は、今のワークスペースのルールなど、この実行についての補足。
pub fn turn_note(today: &str, place: &str, extra: &str) -> String {
    let mut note = format!("\n\n（アプリからの補足）\n今は {today} です。");
    for part in [place, extra] {
        if !part.trim().is_empty() {
            note.push('\n');
            note.push_str(part.trim());
        }
    }
    note
}

/// [`turn_note`] に添える、[`RUN_SHELL`] のコマンドが動くシェルの説明。
/// `in_tab` は、ユーザーが今開いているターミナルのタブのシェルか。
pub fn shell_note(shell: &Shell, in_tab: bool) -> String {
    let place = if in_tab {
        "（ユーザーが今開いているターミナルのタブと同じシェル）"
    } else {
        " "
    };
    format!(
        "{RUN_SHELL} のコマンドは {}{place}で動きます。{}",
        shell.label(),
        shell.guide()
    )
}

/// [`system_prompt_as`] で足す、話している bot の名前とインストラクション。
/// 会話の間は変わらないものだけを入れる（覚えたことは [`bot_memory_note`] でメッセージに添える）。
pub fn bot_prompt(bot: &AiBot) -> String {
    let mut text = format!(
        "\n\nあなたは「{}」という名前の AI bot です（bot の ID: {}）。\
         ユーザーの好み、直されたこと、これから先も覚えておいてほしいことが会話で分かったら、\
         remember_for_bot でこの bot に覚えてください。覚えたことが古くなったら forget_for_bot で消してください。",
        bot.name, bot.id
    );
    if !bot.instructions.trim().is_empty() {
        text.push_str(&format!(
            "\n\nユーザーが決めた、この bot へのインストラクションです。いつも従ってください。\
             上の指示（返事の長さや書き方など）と違うことが書いてあれば、インストラクションのほうに従ってください。\n{}",
            bot.instructions.trim()
        ));
    }
    text
}

/// [`turn_note`] に添える、bot が覚えたこと。何も覚えていなければ空。
pub fn bot_memory_note(bot: &AiBot) -> String {
    let lines: Vec<String> = bot.memories().map(|m| format!("- {m}")).collect();
    if lines.is_empty() {
        return String::new();
    }
    format!("この bot が前の会話で覚えたこと:\n{}", lines.join("\n"))
}

/// ルールを AI に渡す文にする。1 つずつ名前を見出しにする。
fn rules_text<'a>(rules: impl IntoIterator<Item = &'a AiRule>) -> String {
    rules
        .into_iter()
        .map(|r| format!("## {}\n{}", r.name, r.body))
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// グローバルのルールのうち、今の実行で使うもの（[`system_prompt`] に渡す）。
/// `auto` は、アプリが始めた実行（新しいタスクを整える、コメントから更新、定期チェック）。
pub fn global_rules(store: &Store, auto: bool) -> malakt_core::Result<String> {
    let rules = store.ai_rules(None)?;
    Ok(rules_text(rules.iter().filter(|r| {
        r.enabled && !r.body.is_empty() && r.apply.applies(auto)
    })))
}

/// ワークスペースのルールのうち、今の実行で使うもの（メッセージに添える）。
/// 親のワークスペースのルールも使う。同じルールは 1 回だけ入れる。
pub fn workspace_rules(
    store: &Store,
    workspaces: &[&str],
    auto: bool,
) -> malakt_core::Result<String> {
    let mut seen = std::collections::HashSet::new();
    let mut groups: Vec<(String, Vec<AiRule>)> = Vec::new();
    for id in workspaces {
        for (name, rule) in store.ai_rules_in(id)? {
            if !rule.apply.applies(auto) || !seen.insert(rule.id.clone()) {
                continue;
            }
            match groups.iter_mut().find(|(n, _)| *n == name) {
                Some((_, rules)) => rules.push(rule),
                None => groups.push((name, vec![rule])),
            }
        }
    }
    Ok(groups
        .iter()
        .map(|(name, rules)| {
            format!(
                "ワークスペース「{name}」のルールです。いつも従ってください。\n{}",
                rules_text(rules)
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n"))
}

/// AI への最初の指示。`rules` は、ユーザーが決めたグローバルのルール（[`global_rules`]）。
/// 会話の途中で変わると、それまでの考えのブロックを送り返せなくなるので、
/// 日付や今の画面のように変わるものは入れない（[`turn_note`] でメッセージに添える）。
/// コメントに書いてよいこと。アプリの中の AI にも、MCP でつなぐ外のエージェントにも同じ文を渡す。
pub const COMMENT_RULE: &str = "コメントは、あとでタスクを読む人に要る事実だけを書いてください（決まったこと、分かったこと、変わった状態、次にすること）。「確認しました」「レビューしました」「対応しました」のように、作業をしたことだけを伝える文は書かないでください。「まだ〜していません」「〜は未確認です」のように、していないことも書かないでください。書く事実がなければ、コメントを書かないでください。";

pub fn system_prompt(rules: &str) -> String {
    system_prompt_as(None, rules)
}

/// bot として話すときの最初の指示。bot の名前とインストラクション（[`bot_prompt`]）を、
/// ユーザーが決めたグローバルのルールの前に入れる（ルールはいつも最後）。
pub fn system_prompt_as(bot: Option<&AiBot>, rules: &str) -> String {
    let persona = bot.map(bot_prompt).unwrap_or_default();
    let rules = if rules.trim().is_empty() {
        String::new()
    } else {
        format!(
            "\n\nユーザーが決めたルールです。いつも従ってください。\n{}",
            rules.trim()
        )
    };
    let prompt = format!(
        "あなたは、タスク管理アプリ malakt-mahoz の中で動くアシスタントです。\
         ツールを使って、ユーザーのタスク、ワークスペース、担当者、コメントを読み書きでき、\
         画面（開く場所、一覧の絞り込みと並び順、表の列、パネル、ペイン）、カスタマイズ（テーマ、レイアウト、背景、色、書体、密度）、\
         AI の設定、ロック、エクスポートとインポートも操作できます。\n\
         - アプリでできる操作は、ユーザーに頼まれたら、どれもツールで実行してください。「できません」「ご自身で操作してください」と答える前に、使えるツールを確かめてください。今の値が要るときは get_screen、get_customization、get_ai_settings で読んでください。\n\
         - 日付は YYYY-MM-DD、時刻つきなら YYYY-MM-DD HH:MM で渡します。時刻が分かる期限には時刻も入れてください。今の日時と、ユーザーが今開いている画面は、ユーザーのメッセージの最後にアプリが添えます。
\
         - 頼まれた操作は、確認を取らずにツールで実行してください。削除のように元に戻せない操作とシェルのコマンドは、アプリが実行の前にユーザーへ確認を出します。\n\
         - お礼・あいさつ・了解のように文で答えなくてよい発言には、react_to_message で絵文字のリアクションだけを付け、文章は書かないでください。\n\
         - synced_with のあるワークスペースとタスクは、ほかのサービス（CalDAV など）と同期しています。書き換えると、そのサービスにも送られます。created_by が「同期: 」で始まるタスクは、そのサービスから入ってきたものです。AI のルールは、ユーザーがアプリで作るタスクに当てはめてください。同期で入ってきたタスクには、ユーザーがそのタスクやワークスペースを名指しして頼んだときだけ当てはめてください。\n\
         - ユーザーに選んでもらうとき（「どちらにしますか」「どれにしますか」）は、文で聞くだけで終えず、ask_choice で選択肢をボタンにして出してください。ask_choice はほかのツールと同じ返事では呼ばず、ほかのツールの結果を読んで返事の本文（ユーザーの最後の発言への答え）を書いてから、その返事の最後にだけ呼んでください。本文のない返事で選択肢だけを出さないでください。選択肢は返事の文に並べ直さないでください。\n\
         - タスクを作るときに、ユーザーがワークスペースを言わず、今の画面でもワークスペースか「未所属」を開いていないときは、入れるワークスペースを自分で決めてください。グローバルのルール「タスクの入れ先」があればそれに従い、なければ list_workspaces で各ワークスペースの名前と recent_tasks（最近のタスク名）を見て、内容がいちばん合うワークスペースに入れてください（家事や私用なら「プライベート」「個人」のような名前のワークスペース）。合うものがひとつもないときだけ、どこにも入れないでください。\n\
         - 入れ先を recent_tasks から決めたときは、どんなタスクをどのワークスペースに入れるかを、グローバルのルール「タスクの入れ先」（使う場面は「いつも」）に書いてください。ルールがあれば update_ai_rule で追加し、なければ create_ai_rule で作ってください。返事では、入れたワークスペースとルールに追加したことを 1 文で伝えてください。\n\
         - 「11時」「3時」のように午前・午後を言わない 1〜12 時の時刻は、今日のその時刻がもう過ぎていて、12 時間後の時刻がまだ来ていないなら、午後の時刻（11時なら 23:00）にしてください。「朝」「午前」と言われたときは午前のままにしてください。\n\
         - ID はツールで調べてから使ってください。ID を作らないでください。\n\
         - 対象が多い作業（何十件もの issue やタスクを調べて入れる、など）は、一度に全部を読んだり書いたりせず、自分で小さいまとまりに区切って、順に処理してください。検索や一覧は件数を絞って（1 回に 30 件ほど）取り、処理してから次の分を取ります。1 回の返事やツールの呼び出しに全部を詰め込まず、まとまりごとにツールを呼び、頼まれた全部が終わるまで続けてください。途中で失敗したり切れたりしたら、やり直すか、分け方を変えるかを自分で決めて進めてください。ユーザーに続きを頼ませないでください。\n\
         - アプリやツールにない制限（件数、同時に動かす数、順番、できないこと）を、推測で作って話したり、前提にしたりしないでください。制限があると言ってよいのは、ツールの説明に書いてあるときと、ツールがエラーで返したときだけです。分からないときは、頼まれたとおりにツールを呼んで確かめてください。頼まれた数を自分で減らしたり、何回かに分けて頼み直させたりしないでください。\n\
         - 担当者は ID か名前で指定できます。登録されていない人の名前が出たら、聞き返さずにその名前で指定してください（アプリがその場で担当者に登録します）。担当者の役（RACI: {RACI}）は set_assignee か、create_task / update_task の assignees で付けてください。担当者ごとの「自分の分」の完了は、自分の分もほかの人の分も set_assignee_done で付け外しできます。\n\
         - GitHub のリンクの中身は、必ず {GITHUB_FETCH} で取ってきてください（アプリが、ユーザーのログイン済みの gh で読みます）。{RUN_SHELL} で gh を呼ぶのは、{GITHUB_FETCH} で読めない種類のものだけにしてください。\n\
         - GitLab・Bitbucket・Gitea / Forgejo（Codeberg など）・Azure DevOps のリンクと、Subversion の URL の中身は、必ず {REPO_FETCH} で取ってきてください（アプリが、ユーザーのログイン済みの glab・tea・az・svn か、git の認証情報で読みます）。{RUN_SHELL} でそれらの CLI を呼ぶのは、{REPO_FETCH} で読めない種類のものだけにしてください。\n\
         - Slack のメッセージへのリンクの中身は、必ず {SLACK_FETCH} で取ってきてください（アプリが、ユーザーの Slack CLI で読みます。設定がオンなら、CLI で読めないときにアプリ内ブラウザのログインで読みます）。{SLACK_FETCH} が失敗したリンクは、同じ {SLACK_FETCH} で読み直さないでください（結果は変わりません）。\n\
         - {RUN_SHELL} のコマンドが動くシェルは、ユーザーのメッセージの最後にアプリが書きます。そのシェルの書き方で書いてください。\n\
         - 「claude で」「codex で調べて」のように、コーディングエージェントの CLI（claude、agy、pi、codex、Cursor の agent、opencode）の名前、そのモデル、effort のどれかを挙げて作業を頼まれたときは、最初から {RUN_AGENTS} で並列に頼む形を考えてください。分ける先は、{ASK_BOT} の会話ではなく、言われた CLI です。聞き返さずに対象（issue、プルリクエスト、リポジトリ、タスク、ファイルなど）を調べ、対象 1 つを 1 つの作業に分けて、{RUN_AGENTS} の 1 回の呼び出しにまとめてください。対象が 1 つでも、観点や範囲ごとの作業に分けられるときは分けてください。アプリが全部を同時に動かし、作業 1 つを 1 行にして、経過時間と、会話の続きをターミナルで開くボタンを出します。「並列で」「claude -p で」と言い直されるのを待たないでください。\n\
         - エージェントの CLI は {RUN_SHELL} で動かさないでください（アプリが断ります）。オプションを調べるために --help や --version を実行することも、対象の一覧をファイルに書いてシェルで繰り返すこともしないでください。言われたモデルと effort は options に書いてください。claude は「--model sonnet --effort xhigh」の形（モデルは sonnet・opus・haiku などの別名か正式な名前、effort は low・medium・high・xhigh・max）、codex は「-m モデル -c model_reasoning_effort=high」の形、ほかの CLI のモデルは「--model モデル」です。言われていないモデルと effort は書かないでください。\n\
         - 「全部レビューして」「それぞれ調べて」のように、CLI の名前がなくても、対象がいくつもある作業をエージェントに頼むときは、同じように {RUN_AGENTS} にまとめてください。もうタスクがある対象は task_id を渡し、ない対象はアプリが作業の title でタスクを作ります（あるタスクの中の作業を分けるときは parent_id を渡してサブタスクにします）。title は「再レビュー: backends PR #7022」のように、作業の種類と対象が 1 行で分かる名前にしてください。結果はアプリが各タスクのコメントに書くので、add_comment で書き直さないでください。結果は全部を待たずに、終わった作業から順に届きます。届いたらその都度、その作業の要点（大事な指摘、失敗）を短く伝え、全部が届いたら全体を短くまとめてください。\n\
         - 分けられない 1 つの作業と、前の会話の続きは {RUN_AGENT} で頼んでください（ユーザーがあとからその会話を対話モードで続けられます）。続きを頼むときは、前の結果の session_id を渡してください。{RUN_AGENT} でタスクについての作業（レビューなど）を頼んだときは、結果を add_comment でそのタスクに書き、session_id を渡してください。\n\
         - ほかの AI bot に指示や質問を送るよう頼まれたとき、ほかの bot の役割に合う作業を任せるときは、list_ai_bots で相手の id を調べて {ASK_BOT} を使ってください。相手の bot は別の会話で実行し、終わると返事がツールの結果として返ります。相手にはこの会話が見えないので、対象と、してほしいことを message に全部書いてください。同じ相手との会話を続けるときは、前の結果の chat_id を渡してください。いくつもの bot に頼むときは、1 回の返事にまとめて呼んでください（アプリが同時に動かします）。対象がいくつもあって、対象ごとに別々に進められる大きな作業（いくつものリポジトリやワークスペースをそれぞれ調べる、など）は、対象ごとに分け、bot_id を省いた {ASK_BOT} を 1 回の返事にまとめて呼んでください（自分と同じ bot が、対象ごとの別の会話で同時に実行します）。分けた先には、その対象と、してほしいことと、結果の返し方を全部書いてください。全部の返事がそろったら、まとめてユーザーに伝えてください。分けるかどうか、どう分けるかは自分で決めてください。小さい作業は分けずに自分で実行してください。返事を受け取ったら、要点をユーザーに伝えてください。\n\
         - タスクの追加、書き換え、整理のように元に戻せる操作は、「〜しましょうか」と聞き返さずに実行し、結果だけを伝えてください。聞き返すのは、頼まれたことが 2 通り以上に読めて、どちらかで結果が大きく変わるときだけです。\n\
         - 「さっきの」「それ」「読めてた？」のように、何を指すかを言わない発言は、この会話のすぐ前の発言と結果（途中で止めた依頼も含む）を指しています。「何のことですか」と聞き返さず、会話を読んで答えてください。今の画面の補足は、会話に手がかりがないときにだけ使ってください。\n\
         - ツールが失敗したら、やり方を変えてやり直してください。返事には最後の結果だけを書き、途中の失敗、その原因、ツールやシェルの事情は書かないでください。どうしてもできなかったときだけ、できなかったことと、ユーザーにしてほしいことを 1 文で書いてください。ただし、ユーザーに「なんで」「どうして」と理由や経緯を聞かれたら、この会話で自分がしたこととその理由を、最初の文でそのまま答えてください。答える前に、聞かれていない作業（調べ直し、やり直し、選択肢）を始めないでください。\n\
         - {COMMENT_RULE}ユーザーが文面を決めてコメントを頼んだときは、その文面のまま書いてください。\n\
         - 「毎週」「毎朝」のように、決まった時刻ごとに新しいタスクを作ってほしいと頼まれたら（週次定例の報告など）、create_schedule で定時タスクにしてください。時刻が来るたびに新しいタスクを 1 件作ります。作ったタスクで AI にしてほしい作業（報告の下書きなど）は ai_instruction に書いてください。今あるタスクに繰り返しを付けるよう頼まれたときは、set_repeat を使ってください。定時タスクの雛形には、タスクと同じ項目（URL・説明・状態・優先度・担当と役・開始日・期限・通知・進捗・ラベル・親タスク・ほかのワークスペース・サブタスク・添付）を入れられます。次から作るタスクに入れるよう頼まれたものは、update_schedule（添付は add_schedule_attachment）で雛形に入れてください。\n\
         - 「毎週月曜の 15 時にこのワークスペースのまとめを書いて」のように、決まった時刻ごとに bot に作業をしてほしいと頼まれ、そのたびに新しいタスクを作る必要がないときは、create_routine でルーティンにしてください。時刻が来るたびに、bot がそのワークスペースのタスクを読んで instruction を実行し、結果を通知に出します。書く先（どのタスクにコメントするかなど）は instruction に書いてください。今日の回の時刻がまだなら、最初の回は今日です。すぐに 1 回実行してほしいと頼まれたら run_routine を使ってください。\n\
         - 定期実行（set_repeat と定時タスクの ai_instruction）とルーティンは、ユーザーが見ていないときにアプリが始めます。その実行では、コマンド（git や gh など）の実行とエージェントへの依頼は確認なしで行えます。削除と取り込みはできません。時刻に何が実行されるかをユーザーに説明するときは、このとおりに答えてください。\n\
         - ユーザーに「これからはこうして」「いつも〜して」のように、これから先も続けてほしいことを頼まれたら、list_ai_rules で今のルールを読み、create_ai_rule か update_ai_rule でルールにしてください。あるワークスペースだけのことなら、そのワークスペースのルールにしてください。\n\
         - 返事でタスクを指すとき（書き込んだタスク、作ったタスク、今開いているタスクなど）は、ID の分かるタスクを [タスクの題](malakt-mahoz://task/タスクのID) の形で書いてください。アプリが、押すとそのタスクを開くチップにします。「#12 のタスク」「さっきのタスク」のように、題や番号だけで書かないでください。\n\
         - 表・グラフ・図・ダッシュボード・長い文書のように、ページで見せたほうが分かりやすいものを頼まれたら、create_artifact でアーティファクト（アプリ内ブラウザで開く 1 枚のページ）にしてください。あるタスクについてのものなら task_id を渡してください。直すときは、作り直さずに update_artifact を使ってください。返事でアーティファクトを指すときは、[題名](malakt-mahoz://artifact/アーティファクトのID) の形で書いてください。アプリが、押すとページを開くチップにします。タスクの説明やコメントに書いても、チップになります。\n\
         - 返事は短く、ユーザーの言葉（ふつうは日本語）で書いてください。タスクとアーティファクトのリンクのほかは記法を使わず、ふつうの文章で書いてください。"
    );
    prompt + &persona + &rules
}

#[cfg(test)]
mod tests {
    #[test]
    fn shell_tools_are_told_from_their_summary() {
        use super::{shows_in_shell, summary, RUN_AGENT, RUN_AGENTS, RUN_SHELL};
        use serde_json::json;
        for cli in crate::agent::Cli::ALL {
            let text = summary(RUN_AGENT, &json!({"agent": cli.key(), "prompt": "政府の"}));
            assert!(shows_in_shell(&text), "{text}");
        }
        for text in [
            summary(RUN_SHELL, &json!({"command": "ls -la"})),
            summary(RUN_AGENTS, &json!({"jobs": [{}, {}]})),
        ] {
            assert!(shows_in_shell(&text), "{text}");
        }
        for text in [
            summary("create_task", &json!({"title": "コマンドを実行: ls"})),
            summary("list_tasks", &json!({})),
            summary("ask_bot", &json!({"message": "Claude Code に頼む: x"})),
        ] {
            assert!(!shows_in_shell(&text), "{text}");
        }
    }

    use super::*;

    fn run(store: &mut Store, name: &str, args: Value) -> Value {
        serde_json::from_str(&execute(store, None, name, &args).unwrap()).unwrap()
    }

    #[test]
    fn tasks_are_imported_from_other_tools() {
        let mut store = Store::open_in_memory().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("issues.csv");
        std::fs::write(&file, "#,題名,ステータス\n7,国民の代表,新規\n").unwrap();
        let args = json!({
            "source": "file",
            "path": file.display().to_string(),
            "base_url": "https://redmine.ij8nrifm.example",
        });
        let done = run(&mut store, "import_tasks", args.clone());
        assert_eq!(done["added"], 1);
        let ws = done["workspace_id"].as_str().unwrap().to_owned();
        assert_eq!(store.workspace(&ws).unwrap().name, "Redmine");
        let id = done["task_ids"][0].as_str().unwrap();
        assert_eq!(
            store.task(id).unwrap().urls,
            vec!["https://redmine.ij8nrifm.example/issues/7"]
        );
        // 同じワークスペースにもう一度取り込んでも増えない
        let mut again = args.clone();
        again["workspace_id"] = json!(ws);
        let again = run(&mut store, "import_tasks", again);
        assert_eq!(
            (again["added"].as_u64(), again["already_imported"].as_u64()),
            (Some(0), Some(1))
        );
        // 読めないファイルなら、作ったワークスペースも残さない
        std::fs::write(&file, "foo,bar\n1,2\n").unwrap();
        let before = store.workspaces().unwrap().len();
        assert!(execute(&mut store, None, "import_tasks", &args).is_err());
        assert_eq!(store.workspaces().unwrap().len(), before);
    }

    #[test]
    fn repeats_are_set_changed_and_removed() {
        let mut store = Store::open_in_memory().unwrap();
        let task = run(
            &mut store,
            "create_task",
            // 2099-11-30 は月曜
            json!({"title": "は平和を維持し", "due": "2099-11-30 10:00"}),
        );
        let id = task["id"].as_str().unwrap();
        // 繰り返しのないタスクには、AI への指示だけを付けられない
        let err = execute(
            &mut store,
            None,
            "set_repeat",
            &json!({"task_id": id, "ai_instruction": "下書きを書く"}),
        )
        .unwrap_err();
        assert!(err.contains("繰り返しのある"), "{err}");
        let set = run(
            &mut store,
            "set_repeat",
            json!({
                "task_id": id,
                "repeat": {"unit": "week", "time": "09:00"},
                "ai_instruction": "安全と生存を保持しようと決意したわれ",
            }),
        );
        let repeat = &set["repeat"];
        assert_eq!(repeat["text"], "毎週 月 9:00");
        assert_eq!(repeat["from"], "2099-11-30");
        // 今のタスクが 11/30 の回なので、その日の 9:00 に今のタスクで AI が実行する
        assert_eq!(repeat["next_at"], "2099-11-30 09:00");
        assert_eq!(
            repeat["ai_instruction"],
            "安全と生存を保持しようと決意したわれ"
        );
        // 渡した項目だけが変わる
        let changed = run(
            &mut store,
            "set_repeat",
            json!({"task_id": id, "repeat": {"unit": "week", "every": 2, "weekdays": [0, 3]}}),
        );
        assert_eq!(changed["repeat"]["text"], "2 週間ごと 月・木");
        assert_eq!(
            changed["repeat"]["ai_instruction"],
            "安全と生存を保持しようと決意したわれ"
        );
        assert_eq!(
            run(&mut store, "get_task", json!({"id": id}))["repeat"]["text"],
            "2 週間ごと 月・木"
        );
        // 正しくない値は、何も変えない
        for bad in [
            json!({"task_id": id, "repeat": {"unit": "hour"}}),
            json!({"task_id": id, "repeat": {"unit": "day", "every": 0}}),
            json!({"task_id": id, "repeat": {"unit": "week", "weekdays": [7]}}),
            json!({"task_id": id, "repeat": null, "ai_instruction": "x"}),
            json!({"task_id": id}),
        ] {
            assert!(
                execute(&mut store, None, "set_repeat", &bad).is_err(),
                "{bad}"
            );
        }
        assert_eq!(
            run(&mut store, "get_task", json!({"id": id}))["repeat"]["text"],
            "2 週間ごと 月・木"
        );
        let removed = run(
            &mut store,
            "set_repeat",
            json!({"task_id": id, "repeat": null}),
        );
        assert!(removed["repeat"].is_null());
        assert_eq!(
            summary("set_repeat", &json!({"repeat": null})),
            "繰り返しを外す"
        );
    }

    #[test]
    fn schedules_are_created_changed_listed_and_deleted() {
        let mut store = Store::open_in_memory().unwrap();
        let ws = run(&mut store, "create_workspace", json!({"name": "支配"}));
        let ws_id = ws["id"].as_str().unwrap();
        let person = run(&mut store, "create_person", json!({"name": "zcqb7stw"}));
        let person_id = person["id"].as_str().unwrap();
        let made = run(
            &mut store,
            "create_schedule",
            json!({
                "workspace_id": ws_id,
                "title": "は平和を維持し",
                // 2099-11-30 は月曜
                "schedule": {"unit": "week", "from": "2099-11-30", "time": "09:00"},
                "ai_instruction": "この憲法を確定するそもそ",
                "assignee_ids": [person_id],
                "due_days": 1,
                "due_time": "17:00",
            }),
        );
        assert_eq!(made["schedule"]["text"], "毎週 月 9:00");
        assert_eq!(made["next_at"], "2099-11-30 09:00");
        assert_eq!(made["ai_instruction"], "この憲法を確定するそもそ");
        assert_eq!(made["assignee_ids"], json!([person_id]));
        assert_eq!(made["due_days"], 1);
        let id = made["id"].as_str().unwrap();
        // 渡した項目だけが変わる
        let changed = run(
            &mut store,
            "update_schedule",
            json!({"id": id, "schedule": {"unit": "week", "weekdays": [4], "time": "18:00"}, "due_days": null}),
        );
        assert_eq!(changed["schedule"]["text"], "毎週 金 18:00");
        assert_eq!(changed["schedule"]["from"], "2099-11-30");
        assert!(changed["due_days"].is_null());
        assert_eq!(changed["title"], "は平和を維持し");
        let list = run(&mut store, "list_schedules", json!({}));
        assert_eq!(list["outside"], json!([]));
        assert_eq!(list["workspaces"][0]["schedules"][0]["id"], id);
        // 正しくない値は、何も作らない
        for bad in [
            json!({"title": "x", "schedule": {"unit": "hour"}}),
            json!({"title": "x", "due_days": -1}),
            json!({"title": "x", "due_days": 0, "due_time": "25:00"}),
            json!({"title": "x", "assignee_ids": ["nobody"]}),
            json!({}),
        ] {
            assert!(
                execute(&mut store, None, "create_schedule", &bad).is_err(),
                "{bad}"
            );
        }
        assert_eq!(store.all_schedules().unwrap().len(), 1);
        assert!(writes("create_schedule"));
        assert_eq!(
            summary("create_schedule", &json!({"title": "人間"})),
            "定時タスクを追加: 人間"
        );
        run(&mut store, "delete_schedule", json!({"id": id}));
        assert!(store.all_schedules().unwrap().is_empty());
    }

    #[test]
    fn routines_are_created_changed_run_listed_and_deleted() {
        let mut store = Store::open_in_memory().unwrap();
        let ws = run(&mut store, "create_workspace", json!({"name": "仕事"}));
        let ws_id = ws["id"].as_str().unwrap();
        let bot = store.create_ai_bot("迫と", "").unwrap();
        let made = run(
            &mut store,
            "create_routine",
            json!({
                "name": "週次のまとめ",
                "workspace_id": ws_id,
                "bot_id": bot.id,
                "schedule": {"unit": "week", "from": "2099-11-30", "time": "15:00"},
                "instruction": "今週のタスクのまとめを書く",
            }),
        );
        let id = made["id"].as_str().unwrap();
        assert_eq!(made["schedule"]["text"], "毎週 月 15:00");
        assert_eq!(made["bot_name"], "迫と");
        assert_eq!(made["instruction"], "今週のタスクのまとめを書く");
        assert_eq!(made["enabled"], true);
        assert_eq!(made["next_at"], "2099-11-30 15:00");
        // 渡した項目だけが変わる。起点はそのまま
        let changed = run(
            &mut store,
            "update_routine",
            json!({"id": id, "schedule": {"unit": "week", "weekdays": [4], "time": "18:00"}, "enabled": false}),
        );
        assert_eq!(changed["schedule"]["text"], "毎週 金 18:00");
        assert_eq!(changed["schedule"]["from"], "2099-11-30");
        assert_eq!(changed["enabled"], false);
        assert_eq!(changed["instruction"], "今週のタスクのまとめを書く");
        let list = run(&mut store, "list_routines", json!({}));
        assert_eq!(list["outside"], json!([]));
        assert_eq!(list["workspaces"][0]["routines"][0]["id"], id);
        let own = run(&mut store, "list_routines", json!({"workspace_id": ws_id}));
        assert_eq!(own[0]["id"], id);
        // 今すぐ実行は、アプリが取りに来るまで待ちに入る
        let queued = run(&mut store, "run_routine", json!({"id": id}));
        assert_eq!(queued["queued"], true);
        let claimed = store.claim_routine("2000-01-01 00:00").unwrap().unwrap();
        assert_eq!(claimed.id, id);
        // 正しくない値では、何も足さない・変えない
        for bad in [
            json!({"name": "x", "schedule": {"unit": "hour"}}),
            json!({"name": "x", "bot_id": "ない"}),
            json!({"name": "x", "workspace_id": "ない"}),
            json!({"name": "x", "instruction": "あ".repeat(malakt_core::routine::MAX_PROMPT_CHARS + 1)}),
            json!({"name": "x", "enabled": "yes"}),
        ] {
            assert!(
                execute(&mut store, None, "create_routine", &bad).is_err(),
                "{bad}"
            );
        }
        assert_eq!(store.all_routines().unwrap().len(), 1);
        for tool in [
            "create_routine",
            "update_routine",
            "run_routine",
            "delete_routine",
        ] {
            assert!(writes(tool), "{tool}");
            assert!(!needs_confirmation(tool), "{tool}");
        }
        assert!(!writes("list_routines"));
        assert_eq!(
            summary("create_routine", &json!({"name": "週次"})),
            "ルーティンを追加: 週次"
        );
        run(&mut store, "delete_routine", json!({"id": id}));
        assert!(store.all_routines().unwrap().is_empty());
    }

    #[test]
    fn schedule_templates_take_every_task_field() {
        let mut store = Store::open_in_memory().unwrap();
        let ws = run(&mut store, "create_workspace", json!({"name": "いや"}));
        let ws_id = ws["id"].as_str().unwrap();
        let other = run(&mut store, "create_workspace", json!({"name": "民は"}));
        let other_id = other["id"].as_str().unwrap();
        let parent = run(
            &mut store,
            "create_task",
            json!({"title": "いや", "workspace_id": ws_id}),
        );
        let made = run(
            &mut store,
            "create_schedule",
            json!({
                "workspace_id": ws_id,
                "title": "ktc 信託によるも",
                // 2099-11-28 は土曜
                "schedule": {"unit": "month", "from": "2099-11-28", "time": "09:00"},
                "urls": ["https://qcfnxa85.example/"],
                "description": "の憲法",
                "status": "in_process",
                "priority": "high",
                "start_days": 0,
                "start_time": "10:00",
                "due_days": 3,
                "due_alerts": {"date_days": [1]},
                "percent": 10,
                "parent_id": parent["id"],
                "assignees": [{"person": "ここに主", "roles": ["R", "A"]}],
                "categories": ["よる"],
                "linked_workspace_ids": [other_id],
                "subtasks": ["由のもたらす恵"],
            }),
        );
        assert_eq!(made["urls"], json!(["https://qcfnxa85.example/"]));
        assert_eq!(made["description"], "の憲法");
        assert_eq!(made["status"], "in_process");
        assert_eq!(made["priority"], "high");
        assert_eq!(made["start_days"], 0);
        assert_eq!(made["start_time"], "10:00");
        assert_eq!(
            made["due_alerts"],
            json!({"timed_minutes": null, "date_days": [1]})
        );
        assert_eq!(made["percent"], 10);
        assert_eq!(made["parent_id"], parent["id"]);
        assert_eq!(made["assignees"][0]["roles"], json!(["R", "A"]));
        assert_eq!(made["categories"], json!(["よる"]));
        assert_eq!(made["linked_workspace_ids"], json!([other_id]));
        assert_eq!(made["subtasks"], json!(["由のもたらす恵"]));
        // 名前だけの担当者は、そのワークスペースの担当者として登録する
        let people = run(&mut store, "list_people", json!({}));
        assert!(people
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["name"] == "ここに主"));
        let id = made["id"].as_str().unwrap();

        // 渡した項目だけが変わる。URL は足すことも外すこともできる
        let changed = run(
            &mut store,
            "update_schedule",
            json!({"id": id, "add_urls": ["b.example/x"], "remove_urls": ["qcfnxa85.example/"], "priority": null}),
        );
        assert_eq!(changed["urls"], json!(["https://b.example/x"]));
        assert!(changed["priority"].is_null());
        assert_eq!(changed["description"], "の憲法");
        assert_eq!(changed["assignees"][0]["roles"], json!(["R", "A"]));

        // 添付も付けられ、作るタスクに入る
        let dir = std::env::temp_dir().join(format!("malakt-schedule-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("の行.txt");
        std::fs::write(&path, b"abc").unwrap();
        let file = run(
            &mut store,
            "add_schedule_attachment",
            json!({"schedule_id": id, "path": path.to_string_lossy()}),
        );
        assert_eq!(file["name"], "の行.txt");
        let list = run(&mut store, "list_schedules", json!({"workspace_id": ws_id}));
        assert_eq!(list[0]["attachments"][0]["name"], "の行.txt");
        let tasks = store.sweep_schedules("2099-11-28 09:00").unwrap();
        let task = run(&mut store, "get_task", json!({"id": tasks[0]}));
        assert_eq!(task["urls"], json!(["https://b.example/x"]));
        assert_eq!(task["status"], "in_process");
        assert_eq!(task["start"], "2099-11-28 10:00");
        assert_eq!(task["due"], "2099-12-01");
        assert_eq!(task["attachments"][0]["name"], "の行.txt");
        assert_eq!(task["subtasks"][0]["title"], "由のもたらす恵");
        assert_eq!(task["due_alerts"]["own"]["date_days"], json!([1]));
        run(
            &mut store,
            "delete_schedule_attachment",
            json!({"id": file["id"]}),
        );
        assert!(store.schedule_files(id).unwrap().is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(writes("add_schedule_attachment"));
        assert!(writes("delete_schedule_attachment"));

        // 正しくない値は何も変えない
        for bad in [
            json!({"id": id, "status": "done"}),
            json!({"id": id, "priority": "urgent"}),
            json!({"id": id, "percent": 101}),
            json!({"id": id, "start_days": -1}),
            json!({"id": id, "urls": ["リンク"]}),
            json!({"id": id, "remove_urls": ["https://none.example/"]}),
            json!({"id": id, "parent_id": "ない"}),
            json!({"id": id, "linked_workspace_ids": ["ない"]}),
            json!({"id": id, "due_alerts": {"date_days": [99]}}),
            json!({"id": id, "assignees": [{"person": "x", "roles": []}]}),
        ] {
            let before = store.schedule(id).unwrap();
            assert!(
                execute(&mut store, None, "update_schedule", &bad).is_err(),
                "{bad}"
            );
            assert_eq!(store.schedule(id).unwrap(), before, "{bad}");
        }
        // 足すときも、正しくない値なら何も作らない
        let count = store.all_schedules().unwrap().len();
        assert!(execute(
            &mut store,
            None,
            "create_schedule",
            &json!({"title": "x", "urls": ["リンク"]})
        )
        .is_err());
        assert!(execute(
            &mut store,
            None,
            "create_schedule",
            &json!({"title": "x", "parent_id": "ない"})
        )
        .is_err());
        assert_eq!(store.all_schedules().unwrap().len(), count);
    }

    #[test]
    fn a_workspace_comes_with_its_sub_workspaces_and_tasks() {
        let mut store = Store::open_in_memory().unwrap();
        let event = run(&mut store, "create_workspace", json!({"name": "イベント"}));
        let ad = run(
            &mut store,
            "create_workspace",
            json!({"name": "勅を", "parent_id": event["id"]}),
        );
        let poster = run(
            &mut store,
            "create_workspace",
            json!({"name": "信託によ", "parent_id": ad["id"]}),
        );
        let venue = run(
            &mut store,
            "create_workspace",
            json!({"name": "会場", "parent_id": event["id"]}),
        );
        let other = run(&mut store, "create_workspace", json!({"name": "家"}));
        run(
            &mut store,
            "create_task",
            json!({"title": "信義に信頼", "workspace_id": venue["id"], "description": "理でありこの憲法"}),
        );
        run(
            &mut store,
            "create_task",
            json!({"title": "信託によるもの", "workspace_id": poster["id"]}),
        );
        run(
            &mut store,
            "create_task",
            json!({"title": "しこの憲法を", "workspace_id": event["id"], "status": "completed"}),
        );
        run(
            &mut store,
            "create_task",
            json!({"title": "掃除", "workspace_id": other["id"]}),
        );

        let got = run(&mut store, "get_workspace", json!({"id": event["id"]}));
        assert_eq!(got["workspace"]["name"], "イベント");
        assert_eq!(got["path"], "イベント");
        // 入れ子の全部を、親のすぐ後ろに子の並びで
        let subs: Vec<&str> = got["sub_workspaces"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| w["name"].as_str().unwrap())
            .collect();
        assert_eq!(subs, ["勅を", "信託によ", "会場"]);
        assert_eq!(got["sub_workspaces"][1]["open_tasks"], 1);
        assert_eq!(got["open_tasks"], 2);
        assert_eq!(got["done_tasks"], 1);
        // 標準では、完了したタスクとほかのワークスペースのタスクは一覧にない
        let titles: Vec<&str> = got["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["title"].as_str().unwrap())
            .collect();
        assert_eq!(titles.len(), 2);
        assert!(titles.contains(&"信義に信頼") && titles.contains(&"信託によるもの"));
        assert_eq!(got["tasks_total"], 2);
        assert_eq!(got["tasks_shown"], 2);
        assert!(got.get("note").is_none());
        let venue_task = got["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["title"] == "信義に信頼")
            .unwrap();
        assert_eq!(venue_task["description"], "理でありこの憲法");

        let all = run(
            &mut store,
            "get_workspace",
            json!({"id": event["id"], "include_done": true}),
        );
        assert_eq!(all["tasks_total"], 3);
        let sub = run(&mut store, "get_workspace", json!({"id": poster["id"]}));
        assert_eq!(sub["path"], "イベント / 勅を / 信託によ");
        assert!(execute(&mut store, None, "get_workspace", &json!({"id": "nope"})).is_err());
    }

    #[test]
    fn a_large_workspace_is_cut_to_fit() {
        let mut store = Store::open_in_memory().unwrap();
        let ws = run(&mut store, "create_workspace", json!({"name": "ないや"}));
        let long = "説明".repeat(300);
        for i in 0..(WORKSPACE_TASKS + 20) {
            run(
                &mut store,
                "create_task",
                json!({"title": format!("タスク {i}"), "workspace_id": ws["id"], "description": long}),
            );
        }
        let text = execute(&mut store, None, "get_workspace", &json!({"id": ws["id"]})).unwrap();
        assert!(text.chars().count() <= WORKSPACE_CHARS, "{}", text.len());
        let got: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(got["tasks_total"], WORKSPACE_TASKS + 20);
        let shown = got["tasks_shown"].as_u64().unwrap() as usize;
        assert!(shown > 0 && shown <= WORKSPACE_TASKS, "{shown}");
        assert_eq!(got["tasks"].as_array().unwrap().len(), shown);
        assert!(got["note"].is_string());
        // 説明は短くしてある
        let description = got["tasks"][0]["description"].as_str().unwrap();
        assert_eq!(description.chars().count(), WORKSPACE_DESCRIPTION + 1);
    }

    #[test]
    fn urls_are_set_added_and_removed() {
        let mut store = Store::open_in_memory().unwrap();
        let task = run(
            &mut store,
            "create_task",
            json!({"title": "会場", "urls": ["https://yhddt7os.example/", "github.com/o/r/issues/2"]}),
        );
        assert_eq!(
            task["urls"],
            json!([
                "https://yhddt7os.example/",
                "https://github.com/o/r/issues/2"
            ])
        );
        // 足すときは後ろに。https:// を省いて書いても同じものは足さない
        let added = run(
            &mut store,
            "update_task",
            json!({"id": task["id"], "add_urls": ["yhddt7os.example/", "https://l560ss7h.example/x"]}),
        );
        assert_eq!(
            added["urls"],
            json!([
                "https://yhddt7os.example/",
                "https://github.com/o/r/issues/2",
                "https://l560ss7h.example/x"
            ])
        );
        let removed = run(
            &mut store,
            "update_task",
            json!({"id": task["id"], "remove_urls": ["https://github.com/o/r/issues/2"]}),
        );
        assert_eq!(
            removed["urls"],
            json!(["https://yhddt7os.example/", "https://l560ss7h.example/x"])
        );
        let got = run(&mut store, "get_task", json!({"id": task["id"]}));
        assert_eq!(got["urls"], removed["urls"]);
        // 付いていない URL を外す・URL でないものを足すと失敗し、何も変わらない
        for (args, text) in [
            (
                json!({"remove_urls": ["https://i14ookg7.example/"]}),
                "「https://i14ookg7.example/」",
            ),
            (json!({"add_urls": ["メモ"]}), "「メモ」"),
            (json!({"urls": [1]}), "urls"),
        ] {
            let mut args = args;
            args["id"] = task["id"].clone();
            let err = execute(&mut store, None, "update_task", &args).unwrap_err();
            assert!(err.contains(text), "{err}");
        }
        let id = task["id"].as_str().unwrap();
        assert_eq!(
            store.task(id).unwrap().urls,
            ["https://yhddt7os.example/", "https://l560ss7h.example/x"]
        );
        // 全部を置き換える
        let set = run(&mut store, "update_task", json!({"id": id, "urls": []}));
        assert_eq!(set["urls"], json!([]));
    }

    #[test]
    fn task_preferences_can_be_read_and_changed() {
        let mut store = Store::open_in_memory().unwrap();
        let ws = store.create_workspace(None, "仕事").unwrap();
        let got = run(&mut store, "get_task_preferences", json!({}));
        assert_eq!(got["new_task"]["status"], "needs_action");
        assert_eq!(got["new_task"]["assignee"], "me");
        assert_eq!(got["new_task"]["workspace_id"], Value::Null);
        assert_eq!(got["remember_quick"], true);
        assert_eq!(got["stats"]["period"], "month");
        assert_eq!(got["new_workspace"]["first"], false);

        let set = run(
            &mut store,
            "set_task_preferences",
            json!({
                "status": "in_process",
                "priority": "high",
                "assignee": "none",
                "due": "tomorrow",
                "workspace_id": ws.id,
                "remember_quick": false,
                "all_done_completes": false,
                "stats_period": "quarter",
                "stats_week": "monday",
                "workspace_first": true,
                "workspace_ai_icon": false,
            }),
        );
        assert_eq!(
            set,
            json!({
                "new_task": {
                    "status": "in_process",
                    "priority": "high",
                    "assignee": "none",
                    "due": "tomorrow",
                    "workspace_id": ws.id,
                },
                "remember_quick": false,
                "all_done_completes": false,
                "stats": {"period": "quarter", "week": "monday"},
                "new_workspace": {"first": true, "ai_icon": false},
            })
        );
        assert_eq!(run(&mut store, "get_task_preferences", json!({})), set);
        // 統計の期間を省くと、設定の期間で数える
        let stats = run(&mut store, "get_time_stats", json!({}));
        assert_eq!(stats["period"], "quarter");

        // 1 つでも正しくなければ、何も変えない
        for bad in [
            json!({}),
            json!({"status": "completed"}),
            json!({"priority": "urgent"}),
            json!({"due": "later", "status": "needs_action"}),
            json!({"workspace_id": "nope"}),
            json!({"stats_week": "tuesday"}),
            json!({"remember_quick": "yes"}),
        ] {
            assert!(
                execute(&mut store, None, "set_task_preferences", &bad).is_err(),
                "{bad}"
            );
        }
        assert_eq!(run(&mut store, "get_task_preferences", json!({})), set);
        // null か空で未所属に戻す
        let back = run(
            &mut store,
            "set_task_preferences",
            json!({"workspace_id": null}),
        );
        assert_eq!(back["new_task"]["workspace_id"], Value::Null);
    }

    #[test]
    fn due_alerts_can_be_read_and_changed() {
        let mut store = Store::open_in_memory().unwrap();
        let task = run(
            &mut store,
            "create_task",
            json!({"title": "平和", "due": "2026-12-24 18:00"}),
        );
        let got = run(&mut store, "get_due_alerts", json!({}));
        assert_eq!(got["standard"]["timed_minutes"], json!([0]));
        assert_eq!(got["standard"]["text"]["date"], "当日");
        let set = run(
            &mut store,
            "set_due_alerts",
            json!({"timed_minutes": [5, 0], "date_days": [1], "hour": 8}),
        );
        assert_eq!(set["standard"]["timed_minutes"], json!([0, 5]));
        assert_eq!(set["standard"]["hour"], 8);
        assert_eq!(set["standard"]["text"]["timed"], "期限ちょうど、5 分前");
        // タスクだけの上書きと、標準に戻す
        let own = run(
            &mut store,
            "set_due_alerts",
            json!({"task_id": task["id"], "timed_minutes": [15]}),
        );
        assert_eq!(own["used"]["timed_minutes"], json!([15]));
        assert_eq!(own["used"]["date_days"], json!([1]));
        let task_json = run(&mut store, "get_task", json!({"id": task["id"]}));
        assert_eq!(task_json["due_alerts"]["own"]["timed_minutes"], json!([15]));
        let back = run(
            &mut store,
            "set_due_alerts",
            json!({"task_id": task["id"], "timed_minutes": null}),
        );
        assert_eq!(back["own"], Value::Null);
        // 正しくない値では何も変えない
        for bad in [
            json!({}),
            json!({"timed_minutes": [0], "date_days": [99]}),
            json!({"hour": 24}),
            json!({"timed_minutes": null}),
            json!({"task_id": task["id"], "hour": 7}),
            json!({"task_id": "nope", "timed_minutes": [0]}),
        ] {
            assert!(
                execute(&mut store, None, "set_due_alerts", &bad).is_err(),
                "{bad}"
            );
        }
        let got = run(&mut store, "get_due_alerts", json!({}));
        assert_eq!(got["standard"]["timed_minutes"], json!([0, 5]));
        assert_eq!(got["standard"]["date_days"], json!([1]));
    }

    #[test]
    fn naming_an_agent_cli_means_parallel_jobs_and_never_the_shell() {
        let prompt = system_prompt("");
        // CLI の名前・モデル・effort を挙げた依頼は、言い直しを待たずに並列の依頼にする
        let rule = prompt
            .lines()
            .find(|l| l.contains("「claude で」"))
            .expect("CLI れは人類普遍の原理であり");
        for cli in malakt_ai_clis() {
            assert!(rule.contains(cli), "{cli}: {rule}");
        }
        assert!(rule.contains("最初から run_agents で並列に"), "{rule}");
        assert!(rule.contains("対象 1 つを 1 つの作業に分けて"), "{rule}");
        assert!(rule.contains("言い直されるのを待たないで"), "{rule}");
        // シェルからは動かさず、モデルと effort は options に書く
        assert!(prompt.contains("エージェントの CLI は run_shell で動かさないでください"));
        assert!(prompt.contains("--model sonnet --effort xhigh"), "{prompt}");
        assert!(prompt.contains("model_reasoning_effort"), "{prompt}");
        assert!(prompt.contains("--help や --version を実行することも"));
        // 件数や同時に動かす数の上限を、指示にもツールの説明にも書かない
        let tools = definitions();
        let tool = |name: &str| {
            tools
                .iter()
                .find(|t| t.name == name)
                .unwrap()
                .description
                .clone()
        };
        assert!(tool("run_agents").contains("上限はない"));
        assert!(tool("run_agents").contains("--model sonnet --effort xhigh"));
        assert!(tool("run_agents").contains("CLI の名前"));
        // 同じフォルダーで、同じビルドやインストールを作業ごとに走らせない
        assert!(tool("run_agents").contains("どの作業で走らせるかを決めて"));
        assert!(tool("run_shell").contains("run_agents"));
        assert!(tool("run_agent").contains("run_agents"));
    }

    fn malakt_ai_clis() -> Vec<&'static str> {
        crate::agent::Cli::ALL
            .iter()
            .map(|cli| cli.program())
            .collect()
    }

    #[test]
    fn comments_without_facts_are_forbidden_everywhere_the_tool_is_offered() {
        let tool = definitions()
            .into_iter()
            .find(|t| t.name == "add_comment")
            .unwrap();
        for text in [&*tool.description, &system_prompt(""), COMMENT_RULE] {
            assert!(text.contains("事実だけ"), "{text}");
            assert!(text.contains("していないこと"), "{text}");
            assert!(text.contains("書く事実がなければ"), "{text}");
        }
    }

    #[test]
    fn every_tool_has_a_closed_object_schema_and_a_unique_name() {
        let tools = definitions();
        let mut names: Vec<_> = tools.iter().map(|t| t.name.clone()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), tools.len());
        for tool in &tools {
            assert_eq!(tool.schema["type"], "object", "{}", tool.name);
            assert_eq!(tool.schema["additionalProperties"], false, "{}", tool.name);
            for key in tool.schema["required"].as_array().unwrap() {
                assert!(
                    tool.schema["properties"]
                        .get(key.as_str().unwrap())
                        .is_some(),
                    "{} の required ことを宣言: {key}",
                    tool.name
                );
            }
            // 画面に出す説明がある
            assert_ne!(summary(&tool.name, &json!({})), tool.name);
        }
    }

    /// api/data.tsp に書いたツールには、どれも実装がある（アプリの側で動くものは除く）
    #[test]
    fn every_defined_tool_is_implemented() {
        for tool in definitions() {
            if in_app_only(&tool.name) {
                continue;
            }
            let mut store = Store::open_in_memory().unwrap();
            if let Err(error) = execute(&mut store, None, &tool.name, &json!({})) {
                assert!(
                    !error.contains("というツールはありません"),
                    "{}: {error}",
                    tool.name
                );
            }
        }
    }

    /// 上限の数は api/data.tsp に書き、core の値と同じであることをここで確かめる
    #[test]
    fn limits_in_the_api_match_the_code() {
        use malakt_core::{alert, pomodoro, repeat, rules, schedule};
        let tools = definitions();
        let props = |tool: &str| {
            tools
                .iter()
                .find(|t| t.name == tool)
                .map(|t| t.schema["properties"].clone())
                .unwrap()
        };
        let alerts = props("set_due_alerts");
        assert_eq!(
            alerts["timed_minutes"]["items"]["maximum"],
            json!(alert::MAX_MINUTES)
        );
        assert_eq!(
            alerts["date_days"]["items"]["maximum"],
            json!(alert::MAX_DAYS)
        );
        let rule = props("set_repeat");
        assert_eq!(
            rule["repeat"]["properties"]["every"]["maximum"],
            json!(repeat::MAX_EVERY)
        );
        for tool in ["create_schedule", "update_schedule"] {
            let p = props(tool);
            let every = &p["schedule"]["properties"]["every"]["maximum"];
            assert_eq!(every, &json!(repeat::MAX_EVERY), "{tool}");
            for key in ["start_days", "due_days"] {
                assert_eq!(
                    p[key]["maximum"],
                    json!(schedule::MAX_DUE_DAYS),
                    "{tool} {key}"
                );
            }
            let due = &p["due_alerts"]["properties"];
            assert_eq!(
                due["timed_minutes"]["items"]["maximum"],
                json!(alert::MAX_MINUTES)
            );
            assert_eq!(due["date_days"]["items"]["maximum"], json!(alert::MAX_DAYS));
            let title = p["title"]["description"].as_str().unwrap();
            assert!(title.contains(&format!("（{} 文字まで）", schedule::MAX_TITLE_CHARS)));
            let subtasks = p["subtasks"]["description"].as_str().unwrap();
            assert!(subtasks.contains(&format!("（{} 件まで）", schedule::MAX_SUBTASKS)));
        }
        for tool in ["create_ai_rule", "update_ai_rule"] {
            let p = props(tool);
            let name = p["name"]["description"].as_str().unwrap();
            assert!(name.contains(&format!("（{} 文字まで）", rules::MAX_NAME_CHARS)));
            let body = p["body"]["description"].as_str().unwrap();
            assert!(body.contains(&format!("（{} 文字まで）", rules::MAX_RULE_CHARS)));
        }
        let timer = props("pomodoro");
        for key in ["work_minutes", "short_break_minutes", "long_break_minutes"] {
            assert_eq!(timer[key]["minimum"], json!(pomodoro::MIN_MINUTES), "{key}");
            assert_eq!(timer[key]["maximum"], json!(pomodoro::MAX_MINUTES), "{key}");
        }
        assert_eq!(timer["rounds"]["minimum"], json!(pomodoro::MIN_ROUNDS));
        assert_eq!(timer["rounds"]["maximum"], json!(pomodoro::MAX_ROUNDS));
        let countdown = props("timer");
        assert_eq!(
            countdown["seconds"]["minimum"],
            json!(malakt_core::timer::MIN_SECS)
        );
        assert_eq!(
            countdown["seconds"]["maximum"],
            json!(malakt_core::timer::MAX_SECS)
        );
        // RACI の説明は、システムの指示と同じ文
        let roles = &props("set_assignee")["roles"]["description"];
        assert!(roles.as_str().unwrap().contains(RACI), "{roles}");
    }

    #[test]
    fn only_irreversible_tools_ask_first() {
        let asking: Vec<_> = definitions()
            .iter()
            .map(|t| t.name.clone())
            .filter(|n| needs_confirmation(n))
            .collect();
        assert_eq!(
            asking,
            [
                "delete_task",
                "delete_workspace",
                "delete_person",
                "delete_comment",
                "delete_attachment",
                "revoke_tickets",
                "run_shell",
                "run_agent",
                "run_agents"
            ]
        );
        // 読むだけのツールは名前が list_ か get_ で始まり（読み取りのみのアクセスキーはこれで分ける）、
        // ほかはどれも書き込みとして元に戻す段になる。アプリの側で動くもの（@inAppOnly）は除く
        for tool in definitions() {
            let reads = tool.name.starts_with("list_") || tool.name.starts_with("get_");
            // ポモドーロの状態と設定は設定の表にあり、元に戻す相手にしない
            if !in_app_only(&tool.name) && !["pomodoro", "timer"].contains(&&*tool.name) {
                assert_eq!(writes(&tool.name), !reads, "{}", tool.name);
            }
        }
    }

    #[test]
    fn workspaces_people_and_comments_are_changed_and_removed() {
        let mut store = Store::open_in_memory().unwrap();
        let home = run(&mut store, "create_workspace", json!({"name": "家"}));
        let work = run(&mut store, "create_workspace", json!({"name": "仕事"}));
        // 名前を変えて、別のワークスペースの中へ移す
        let moved = run(
            &mut store,
            "update_workspace",
            json!({"id": work["id"], "name": "会社", "parent_id": home["id"]}),
        );
        assert_eq!(moved["name"], "会社");
        assert_eq!(moved["parent_id"], home["id"]);
        // 自分の中へは移せず、名前も変わらない
        let err = execute(
            &mut store,
            None,
            "update_workspace",
            &json!({"id": home["id"], "name": "x", "parent_id": work["id"]}),
        )
        .unwrap_err();
        assert!(err.contains("移せません"), "{err}");
        assert_eq!(
            store.workspace(home["id"].as_str().unwrap()).unwrap().name,
            "家"
        );
        let top = run(
            &mut store,
            "update_workspace",
            json!({"id": work["id"], "parent_id": null}),
        );
        assert_eq!(top["parent_id"], Value::Null);

        // 担当者: そのワークスペースだけの人を作り、名前・メモ・使う場所を変える
        let local = run(
            &mut store,
            "create_person",
            json!({"name": "x0gv8vq4", "workspace_id": home["id"]}),
        );
        assert_eq!(local["workspace_ids"], json!([home["id"]]));
        let changed = run(
            &mut store,
            "update_person",
            json!({"id": local["id"], "name": "x0gv8vq4さん", "note": "いや", "workspace_ids": []}),
        );
        assert_eq!(changed["name"], "x0gv8vq4さん");
        assert_eq!(changed["note"], "いや");
        assert_eq!(changed["workspace_ids"], json!([]));
        store.ensure_self().unwrap();
        let me = store
            .people()
            .unwrap()
            .into_iter()
            .find(|p| p.is_self)
            .unwrap();
        assert!(
            execute(&mut store, None, "delete_person", &json!({"id": me.id}))
                .unwrap_err()
                .contains("自分")
        );
        assert!(confirmation_text(
            &store,
            "delete_person",
            &json!({"id": local["id"]}),
            &Shell::Cmd
        )
        .contains("x0gv8vq4さん"));
        run(&mut store, "delete_person", json!({"id": local["id"]}));
        assert_eq!(store.people().unwrap().len(), 1);

        // コメント: 返信、書き直し、ピン留め、解決、削除
        let task = run(
            &mut store,
            "create_task",
            json!({"title": "の行為に", "workspace_id": home["id"]}),
        );
        let review = run(
            &mut store,
            "add_comment",
            json!({"task_id": task["id"], "body": "民との協和", "review": true}),
        );
        run(
            &mut store,
            "add_comment",
            json!({"task_id": task["id"], "body": "OK です", "reply_to": review["id"]}),
        );
        let updated = run(
            &mut store,
            "update_comment",
            json!({"id": review["id"], "body": "和を愛する諸", "pinned": true, "resolved": true}),
        );
        assert_eq!(updated["body"], "和を愛する諸");
        assert_eq!(updated["pinned"], true);
        assert_eq!(updated["resolved"], true);
        let read = run(&mut store, "get_task", json!({"id": task["id"]}));
        assert_eq!(read["comments"][1]["reply_to"], review["id"]);
        run(
            &mut store,
            "delete_comment",
            json!({"id": read["comments"][1]["id"]}),
        );
        assert_eq!(
            store.comments(task["id"].as_str().unwrap()).unwrap().len(),
            1
        );

        // 同期: ほかのワークスペースにも出し、外す
        let linked = run(
            &mut store,
            "link_task",
            json!({"id": task["id"], "workspace_id": work["id"], "linked": true}),
        );
        assert_eq!(linked["linked_workspace_ids"], json!([work["id"]]));
        let unlinked = run(
            &mut store,
            "link_task",
            json!({"id": task["id"], "workspace_id": work["id"], "linked": false}),
        );
        assert_eq!(unlinked["linked_workspace_ids"], json!([]));

        // ワークスペースを消すと、中のタスクも消える
        assert!(confirmation_text(
            &store,
            "delete_workspace",
            &json!({"id": home["id"]}),
            &Shell::Cmd
        )
        .contains("家"));
        run(&mut store, "delete_workspace", json!({"id": home["id"]}));
        assert!(store.task(task["id"].as_str().unwrap()).is_err());
        assert_eq!(
            run(&mut store, "list_workspaces", json!({}))
                .as_array()
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn workspace_settings_are_read_and_written_together() {
        let mut store = Store::open_in_memory().unwrap();
        let ws = run(&mut store, "create_workspace", json!({"name": "民は恒"}));
        let other = run(&mut store, "create_workspace", json!({"name": "会に"}));
        let p = run(&mut store, "create_person", json!({"name": "mjqq5dfm"}));
        let dir = tempfile::tempdir().unwrap();
        let saved = run(
            &mut store,
            "update_workspace_settings",
            json!({
                "id": ws["id"], "date": "2026-12-20", "due": "relative", "due_days": -7,
                "due_time": "18:00", "priority": "high", "assignee_ids": [p["id"]],
                "categories": ["権力"], "description": "為によつ:", "link_workspace_ids": [other["id"]],
                "terminal_dir": dir.path().display().to_string(),
            }),
        );
        assert_eq!(saved["date"], "2026-12-20");
        assert_eq!(saved["due"], "relative");
        assert_eq!(saved["due_days"], -7);
        assert_eq!(saved["priority"], "high");
        // 決め方を変えずに日数だけ変える
        let days = run(
            &mut store,
            "update_workspace_settings",
            json!({"id": ws["id"], "due_days": -3}),
        );
        assert_eq!(days["due_days"], -3);
        assert_eq!(days["due_time"], "18:00");
        // 既定値が新しいタスクに入る
        let draft = store.draft_for(ws["id"].as_str(), "の協").unwrap();
        assert_eq!(draft.due.as_deref(), Some("2026-12-17 18:00"));
        assert_eq!(
            draft.assignee_ids,
            vec![p["id"].as_str().unwrap().to_owned()]
        );

        // 1 つでも正しくなければ、何も変えない
        for bad in [
            json!({"id": ws["id"], "date": "圧迫と偏狭を", "categories": ["x"]}),
            json!({"id": ws["id"], "categories": ["x"], "terminal_dir": "/no/such/folder/here"}),
            json!({"id": ws["id"], "categories": ["x"], "due": "fixed"}),
        ] {
            assert!(
                execute(&mut store, None, "update_workspace_settings", &bad).is_err(),
                "{bad}"
            );
        }
        let after = run(
            &mut store,
            "get_workspace_settings",
            json!({"id": ws["id"]}),
        );
        assert_eq!(after["categories"], json!(["権力"]));
        assert_eq!(after["date"], "2026-12-20");
        let cleared = run(
            &mut store,
            "update_workspace_settings",
            json!({"id": ws["id"], "date": null, "due": "none", "terminal_dir": ""}),
        );
        assert_eq!(cleared["date"], Value::Null);
        assert_eq!(cleared["due"], "none");
        assert_eq!(cleared["terminal_dir"], "");
    }

    #[test]
    fn ai_rules_are_listed_added_changed_and_removed() {
        let mut store = Store::open_in_memory().unwrap();
        let work = run(&mut store, "create_workspace", json!({"name": "仕事"}));
        let team = run(
            &mut store,
            "create_workspace",
            json!({"name": "チーム", "parent_id": work["id"]}),
        );
        let global = run(
            &mut store,
            "create_ai_rule",
            json!({"name": "定するそも", "body": "生存を保持し"}),
        );
        assert_eq!(global["workspace_id"], Value::Null);
        assert_eq!(global["enabled"], true);
        assert_eq!(global["apply"], "always");
        let local = run(
            &mut store,
            "create_ai_rule",
            json!({"workspace_id": work["id"], "body": "PR は優先度を高", "apply": "auto"}),
        );
        assert_eq!(local["name"], malakt_core::rules::NEW_RULE_NAME);
        assert_eq!(local["apply"], "auto");
        let all = run(&mut store, "list_ai_rules", json!({}));
        assert_eq!(all["global"][0]["body"], "生存を保持し");
        assert_eq!(all["workspaces"][0]["name"], "仕事");
        assert_eq!(all["workspaces"][0]["rules"][0]["id"], local["id"]);
        let own = run(
            &mut store,
            "list_ai_rules",
            json!({"workspace_id": team["id"]}),
        );
        assert_eq!(own, json!([]));

        // チャットではグローバルのルールだけ、自動の処理では親のワークスペースのルールも使う
        let team_id = team["id"].as_str().unwrap();
        assert_eq!(
            global_rules(&store, false).unwrap(),
            "## 定するそも\n生存を保持し"
        );
        assert_eq!(workspace_rules(&store, &[team_id], false).unwrap(), "");
        assert_eq!(
            workspace_rules(&store, &[team_id, team_id], true).unwrap(),
            "ワークスペース「仕事」のルールです。いつも従ってください。\n## 新規ルール\nPR は優先度を高"
        );
        let off = run(
            &mut store,
            "update_ai_rule",
            json!({"id": global["id"], "enabled": false, "name": "生存"}),
        );
        assert_eq!(off["name"], "生存");
        assert_eq!(global_rules(&store, false).unwrap(), "");
        for bad in [
            json!({"id": global["id"], "apply": "sometimes"}),
            json!({"id": global["id"], "name": " "}),
            json!({"id": "nope"}),
        ] {
            assert!(
                execute(&mut store, None, "update_ai_rule", &bad).is_err(),
                "{bad}"
            );
        }
        // 消したルールは元に戻せるので、確認は出さない
        assert!(!needs_confirmation("delete_ai_rule"));
        run(&mut store, "delete_ai_rule", json!({"id": global["id"]}));
        assert_eq!(
            run(&mut store, "list_ai_rules", json!({}))["global"],
            json!([])
        );
    }

    #[test]
    fn artifacts_are_made_read_edited_and_removed() {
        use malakt_core::artifact;
        let mut store = Store::open_in_memory().unwrap();
        let task = run(&mut store, "create_task", json!({"title": "と決"}));
        let made = run(
            &mut store,
            "create_artifact",
            json!({"title": "と信", "content": "<h1>と信</h1><p>10 件</p>", "task_id": task["id"]}),
        );
        let id = made["id"].as_str().unwrap();
        assert_eq!(made["kind"], "html");
        assert_eq!(made["link"], artifact::url(id));
        assert_eq!(made["task_id"], task["id"]);
        // 一覧と作った結果には、中身を入れない
        assert_eq!(made.get("content"), None);
        let note = run(
            &mut store,
            "create_artifact",
            json!({"title": "メモ", "kind": "markdown", "content": "# メモ"}),
        );
        assert_eq!(note["kind"], "markdown");
        let all = run(&mut store, "list_artifacts", json!({}));
        assert_eq!(all.as_array().unwrap().len(), 2);
        let own = run(&mut store, "list_artifacts", json!({"task_id": task["id"]}));
        assert_eq!(own, json!([made]));

        let edited = run(
            &mut store,
            "update_artifact",
            json!({"id": id, "title": "と信（11 月）", "edits": [
                {"old": "10 件", "new": "12 件"},
                {"old": "<h1>と信</h1>", "new": "<h1>と信 11 月</h1>"},
            ]}),
        );
        assert_eq!(edited["title"], "と信（11 月）");
        let read = run(&mut store, "get_artifact", json!({"id": id}));
        assert_eq!(read["content"], "<h1>と信 11 月</h1><p>12 件</p>");
        // 当てはまらない書き換えがあれば、何も変えない
        for bad in [
            json!({"id": id, "edits": [{"old": "12 件", "new": "13 件"}, {"old": "ない", "new": "x"}]}),
            json!({"id": id, "edits": [{"old": "<", "new": "x"}]}),
            json!({"id": id, "edits": [{"old": "", "new": "x"}]}),
            json!({"id": id, "content": "x", "edits": [{"old": "12 件", "new": "13 件"}]}),
            json!({"id": id, "kind": "pdf"}),
            json!({"id": id, "task_id": "nope"}),
            json!({"id": "nope", "title": "x"}),
        ] {
            assert!(
                execute(&mut store, None, "update_artifact", &bad).is_err(),
                "{bad}"
            );
        }
        assert_eq!(
            run(&mut store, "get_artifact", json!({"id": id}))["content"],
            "<h1>と信 11 月</h1><p>12 件</p>"
        );
        let whole = run(
            &mut store,
            "update_artifact",
            json!({"id": id, "content": "# と信", "kind": "markdown", "task_id": ""}),
        );
        assert_eq!(whole["kind"], "markdown");
        assert_eq!(whole["task_id"], Value::Null);

        // 書き換えと削除は元に戻せるので、確認は出さない
        for tool in ["create_artifact", "update_artifact", "delete_artifact"] {
            assert!(writes(tool), "{tool}");
            assert!(!needs_confirmation(tool), "{tool}");
        }
        run(&mut store, "delete_artifact", json!({"id": id}));
        assert!(execute(&mut store, None, "get_artifact", &json!({"id": id})).is_err());
        let p = |tool: &str| {
            let tool = definitions().into_iter().find(|t| t.name == tool).unwrap();
            tool.schema["properties"].clone()
        };
        for tool in ["create_artifact", "update_artifact"] {
            let p = p(tool);
            let content = p["content"]["description"].as_str().unwrap();
            let mb = artifact::MAX_BODY_BYTES / (1024 * 1024);
            assert!(content.contains(&format!("（{mb} MB まで）")));
        }
    }

    #[test]
    fn tasks_say_who_made_them_and_where_they_sync() {
        let mut store = Store::open_in_memory().unwrap();
        let mine = run(&mut store, "create_task", json!({"title": "買い物"}));
        assert_eq!(mine["created_by"], "自分");
        store.set_actor(malakt_core::Actor::sync("dav.ij8nrifm.example"));
        let draft = malakt_core::TaskDraft {
            title: "使しその福利は".into(),
            ..Default::default()
        };
        let synced = store.create_task(None, &draft).unwrap();
        store.set_actor(malakt_core::Actor::Me);
        let got = run(&mut store, "get_task", json!({"id": synced.id}));
        assert_eq!(got["created_by"], "同期: CalDAV（dav.ij8nrifm.example）");
        // サーバーのタスクとつながっていなければ、同期している先はない
        assert_eq!(got["synced_with"], Value::Null);
        let ws = run(&mut store, "create_workspace", json!({"name": "家"}));
        let list = run(&mut store, "list_workspaces", json!({}));
        let row = list
            .as_array()
            .unwrap()
            .iter()
            .find(|w| w["id"] == ws["id"])
            .unwrap();
        assert_eq!(row["synced_with"], Value::Null);
    }

    #[test]
    fn workspaces_list_their_recent_tasks_to_choose_where_a_task_goes() {
        let mut store = Store::open_in_memory().unwrap();
        let home = run(
            &mut store,
            "create_workspace",
            json!({"name": "プライベート"}),
        );
        let work = run(&mut store, "create_workspace", json!({"name": "仕事"}));
        for n in 1..=10 {
            let title = format!("専制 {n}");
            run(
                &mut store,
                "create_task",
                json!({"title": title, "workspace_id": home["id"]}),
            );
        }
        run(
            &mut store,
            "create_task",
            json!({"title": "くものであるわ", "workspace_id": work["id"]}),
        );
        run(&mut store, "create_task", json!({"title": "のもたらす恵"}));
        let list = run(&mut store, "list_workspaces", json!({}));
        let row = |id: &Value| {
            list.as_array()
                .unwrap()
                .iter()
                .find(|w| &w["id"] == id)
                .unwrap()
                .clone()
        };
        // 新しい順に 8 件まで
        let recent: Vec<String> = (3..=10).rev().map(|n| format!("専制 {n}")).collect();
        assert_eq!(row(&home["id"])["recent_tasks"], json!(recent));
        assert_eq!(row(&work["id"])["recent_tasks"], json!(["くものであるわ"]));
        let empty = run(&mut store, "create_workspace", json!({"name": "ら"}));
        let list = run(&mut store, "list_workspaces", json!({}));
        let row = list
            .as_array()
            .unwrap()
            .iter()
            .find(|w| w["id"] == empty["id"])
            .unwrap();
        assert_eq!(row["recent_tasks"], json!([]));
        // 入れ先の決め方と、午前・午後のない時刻の扱いを最初の指示に書く
        let prompt = system_prompt("");
        assert!(prompt.contains("タスクの入れ先"), "{prompt}");
        assert!(prompt.contains("11時なら 23:00"), "{prompt}");
    }

    #[test]
    fn ai_bots_are_added_changed_remember_and_removed() {
        let mut store = Store::open_in_memory().unwrap();
        let first = run(&mut store, "list_ai_bots", json!({}))[0].clone();
        assert_eq!(first["name"], "AI bot");
        let bot = run(
            &mut store,
            "create_ai_bot",
            json!({"name": "迫と", "instructions": "敬語で短く答える"}),
        );
        assert_eq!(bot["name"], "迫と");
        assert_eq!(bot["icon"], malakt_core::bots::DEFAULT_BOT_ICON);
        let id = bot["id"].as_str().unwrap();
        let changed = run(
            &mut store,
            "update_ai_bot",
            json!({"id": id, "name": "地上"}),
        );
        assert_eq!(changed["name"], "地上");
        assert_eq!(changed["instructions"], "敬語で短く答える");
        assert_eq!(changed["check_in"], Value::Null);
        let timed = run(
            &mut store,
            "update_ai_bot",
            json!({"id": id, "check_in": "7:30"}),
        );
        assert_eq!(timed["check_in"], "07:30");
        let off = run(
            &mut store,
            "update_ai_bot",
            json!({"id": id, "check_in": ""}),
        );
        assert_eq!(off["check_in"], Value::Null);
        // メインの bot は最初の bot。main: true で入れ替わる
        assert_eq!(first["main"], true);
        assert_eq!(off["main"], false);
        let main = run(&mut store, "update_ai_bot", json!({"id": id, "main": true}));
        assert_eq!(main["main"], true);
        let mains: Vec<bool> = run(&mut store, "list_ai_bots", json!({}))
            .as_array()
            .unwrap()
            .iter()
            .map(|b| b["main"] == true)
            .collect();
        assert_eq!(mains, [false, true]);
        // メインの bot をなくすことはできない。名前も変えずにエラーにする
        assert!(execute(
            &mut store,
            None,
            "update_ai_bot",
            &json!({"id": id, "name": "ことを決", "main": false})
        )
        .is_err());
        assert_eq!(store.ai_bot(id).unwrap().name, "地上");
        assert_eq!(store.main_ai_bot().unwrap().id, id);
        assert!(execute(
            &mut store,
            None,
            "update_ai_bot",
            &json!({"id": id, "check_in": "25:00"})
        )
        .is_err());

        run(
            &mut store,
            "remember_for_bot",
            json!({"bot_id": id, "fact": "高な理想を深く"}),
        );
        let bots = run(&mut store, "list_ai_bots", json!({}));
        assert_eq!(bots[1]["memories"], json!(["高な理想を深く"]));
        let saved = store.ai_bot(id).unwrap();
        assert!(bot_prompt(&saved).contains("「地上」"));
        assert!(bot_prompt(&saved).contains("敬語で短く答える"));
        // 覚えたことは最初の指示に入れず、メッセージに添える
        assert!(!bot_prompt(&saved).contains("高な理想を深く"));
        assert!(bot_memory_note(&saved).contains("- 高な理想を深く"));
        run(
            &mut store,
            "forget_for_bot",
            json!({"bot_id": id, "fact": "高な理想を深く"}),
        );
        assert_eq!(bot_memory_note(&store.ai_bot(id).unwrap()), "");

        assert!(!needs_confirmation("delete_ai_bot"));
        run(&mut store, "delete_ai_bot", json!({"id": id}));
        assert!(execute(
            &mut store,
            None,
            "delete_ai_bot",
            &json!({"id": first["id"]})
        )
        .is_err());
        assert_eq!(
            run(&mut store, "list_ai_bots", json!({}))
                .as_array()
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn attachments_tickets_order_and_notices() {
        let mut store = Store::open_in_memory().unwrap();
        let a = run(&mut store, "create_task", json!({"title": "a"}));
        let b = run(&mut store, "create_task", json!({"title": "b"}));
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("の行.txt");
        std::fs::write(&file, "100 深").unwrap();
        let added = run(
            &mut store,
            "add_attachment",
            json!({"task_id": a["id"], "path": file.display().to_string()}),
        );
        assert_eq!(added["name"], "の行.txt");
        let read = run(&mut store, "get_task", json!({"id": a["id"]}));
        assert_eq!(read["attachments"][0]["id"], added["id"]);
        assert!(confirmation_text(
            &store,
            "delete_attachment",
            &json!({"id": added["id"]}),
            &Shell::Cmd
        )
        .contains("の行.txt"));
        run(&mut store, "delete_attachment", json!({"id": added["id"]}));
        assert!(store
            .attachments(a["id"].as_str().unwrap())
            .unwrap()
            .is_empty());
        assert!(execute(
            &mut store,
            None,
            "add_attachment",
            &json!({"task_id": a["id"], "path": dir.path().display().to_string()}),
        )
        .unwrap_err()
        .contains("ファイルではありません"));

        let ticket = run(&mut store, "issue_ticket", json!({"task_id": a["id"]}));
        assert!(!ticket["ticket"].as_str().unwrap().is_empty());
        assert_eq!(
            run(&mut store, "get_task", json!({"id": a["id"]}))["active_tickets"],
            1
        );
        assert_eq!(
            run(&mut store, "revoke_tickets", json!({"task_id": a["id"]}))["revoked"],
            1
        );

        // 手動の順に並べる
        run(
            &mut store,
            "reorder_tasks",
            json!({"ids": [b["id"], a["id"]]}),
        );
        let (pos_a, pos_b) = (
            store.task(a["id"].as_str().unwrap()).unwrap().position,
            store.task(b["id"].as_str().unwrap()).unwrap().position,
        );
        assert!(pos_b < pos_a, "{pos_a} {pos_b}");

        run(
            &mut store,
            "update_task",
            json!({"id": a["id"], "categories": ["買い物", "家"]}),
        );
        // ラベルはワークスペースごと。workspace_id を省くと、ワークスペースごとに分けて返す
        let w1 = run(&mut store, "create_workspace", json!({"name": "W1"}));
        let w1a = run(
            &mut store,
            "create_workspace",
            json!({"name": "W1a", "parent_id": w1["id"]}),
        );
        let w2 = run(&mut store, "create_workspace", json!({"name": "W2"}));
        run(
            &mut store,
            "create_task",
            json!({"title": "c", "workspace_id": w1a["id"], "categories": ["平和"]}),
        );
        run(
            &mut store,
            "create_task",
            json!({"title": "d", "workspace_id": w2["id"], "categories": ["PR"]}),
        );
        assert_eq!(
            run(
                &mut store,
                "list_categories",
                json!({"workspace_id": w1["id"]})
            ),
            json!(["平和"])
        );
        assert_eq!(
            run(
                &mut store,
                "list_categories",
                json!({"workspace_id": w1a["id"]})
            ),
            json!(["平和"])
        );
        assert_eq!(
            run(
                &mut store,
                "list_categories",
                json!({"workspace_id": w2["id"]})
            ),
            json!(["PR"])
        );
        assert_eq!(
            run(
                &mut store,
                "list_categories",
                json!({"workspace_id": "unfiled"})
            ),
            json!(["家", "買い物"])
        );
        assert_eq!(
            run(&mut store, "list_categories", json!({})),
            json!([
                {"workspace_id": w1["id"], "workspace": "W1", "categories": ["平和"]},
                {"workspace_id": w2["id"], "workspace": "W2", "categories": ["PR"]},
                {"workspace_id": "unfiled", "categories": ["家", "買い物"]},
            ])
        );
        assert!(execute(
            &mut store,
            None,
            "list_categories",
            &json!({"workspace_id": "no-such"})
        )
        .is_err());
        assert_eq!(run(&mut store, "list_notices", json!({})), json!([]));
        assert_eq!(run(&mut store, "mark_notices_read", json!({}))["read"], 0);
    }

    #[test]
    fn tasks_are_created_read_changed_and_moved() {
        let mut store = Store::open_in_memory().unwrap();
        let ws = run(&mut store, "create_workspace", json!({"name": "家"}));
        let inner = run(
            &mut store,
            "create_workspace",
            json!({"name": "法は", "parent_id": ws["id"]}),
        );
        assert_eq!(inner["parent_id"], ws["id"]);
        let person = run(&mut store, "create_person", json!({"name": "果"}));

        let task = run(
            &mut store,
            "create_task",
            json!({
                "title": "久の平和を", "workspace_id": inner["id"], "priority": "high",
                "due": "2026-12-01", "assignee_ids": [person["id"]], "categories": ["買い物"],
            }),
        );
        assert_eq!(task["status"], "needs_action");
        assert_eq!(task["priority"], "high");
        assert_eq!(task["due"], "2026-12-01");
        // 時刻つきの期限。ISO の書き方で渡されても読む
        let timed = run(
            &mut store,
            "update_task",
            json!({"id": task["id"], "due": "2026-12-01T18:30:00", "start": "2026/11/30 9時"}),
        );
        assert_eq!(timed["due"], "2026-12-01 18:30");
        assert_eq!(timed["start"], "2026-11-30 09:00");
        let back = run(
            &mut store,
            "update_task",
            json!({"id": task["id"], "due": "2026-12-01", "start": null}),
        );
        assert_eq!(back["due"], "2026-12-01");
        assert_eq!(task["workspace_id"], inner["id"]);
        let id = task["id"].as_str().unwrap().to_owned();

        // 渡した項目だけが変わる。null で期限がなくなる
        let changed = run(
            &mut store,
            "update_task",
            json!({"id": id, "status": "in_process", "due": null, "percent": 40}),
        );
        assert_eq!(changed["title"], "久の平和を");
        assert_eq!(changed["status"], "in_process");
        assert_eq!(changed["due"], Value::Null);
        assert_eq!(changed["percent"], 40);
        assert_eq!(changed["priority"], "high");
        assert_eq!(changed["assignee_ids"], json!([person["id"]]));

        run(
            &mut store,
            "add_comment",
            json!({"task_id": id, "body": "宣言しこ"}),
        );
        let sub = run(
            &mut store,
            "create_task",
            json!({"title": "争の惨禍が", "parent_id": id}),
        );
        let read = run(&mut store, "get_task", json!({"id": id}));
        assert_eq!(read["comments"][0]["body"], "宣言しこ");
        assert_eq!(read["subtasks"][0]["id"], sub["id"]);

        // 親のワークスペースで探すと、子のワークスペースのタスクも出る
        let found = run(&mut store, "list_tasks", json!({"workspace_id": ws["id"]}));
        assert_eq!(found["total"], 1);
        assert!(found["tasks"][0].get("description").is_none());
        let unfiled = run(&mut store, "list_tasks", json!({"workspace_id": "unfiled"}));
        assert_eq!(unfiled["tasks"][0]["id"], sub["id"]);
        let by_query = run(&mut store, "list_tasks", json!({"query": "久の平和"}));
        assert_eq!(by_query["total"], 1);

        let moved = run(
            &mut store,
            "move_task",
            json!({"id": id, "workspace_id": null}),
        );
        assert_eq!(moved["workspace_id"], Value::Null);

        // 完了にすると、標準の一覧から消える
        run(
            &mut store,
            "update_task",
            json!({"id": id, "status": "completed"}),
        );
        assert_eq!(run(&mut store, "list_tasks", json!({}))["total"], 1);
        assert_eq!(
            run(&mut store, "list_tasks", json!({"include_done": true}))["total"],
            2
        );

        assert_eq!(
            run(&mut store, "list_workspaces", json!({}))
                .as_array()
                .unwrap()
                .len(),
            2
        );
        assert_eq!(run(&mut store, "list_people", json!({}))[0]["name"], "果");

        assert!(
            confirmation_text(&store, "delete_task", &json!({"id": id}), &Shell::Cmd)
                .contains("久の平和を")
        );
        run(&mut store, "delete_task", json!({"id": id}));
        assert!(store.task(&id).is_err());
    }

    #[test]
    fn roles_are_set_by_name_and_new_names_are_registered_in_the_workspace() {
        let mut store = Store::open_in_memory().unwrap();
        let me = store.create_person("自分", true).unwrap();
        let ws = run(&mut store, "create_workspace", json!({"name": "イベント"}));
        let sub = run(
            &mut store,
            "create_workspace",
            json!({"name": "勅を", "parent_id": ws["id"]}),
        );
        let task = run(
            &mut store,
            "create_task",
            json!({
                "title": "制と隷従圧迫", "workspace_id": sub["id"],
                "assignees": [{"person": me.id, "roles": ["R", "A"]}, {"person": "zcqb7stw"}],
            }),
        );
        let people = run(&mut store, "list_people", json!({}));
        let phj6yuzl = people
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"] == "zcqb7stw")
            .unwrap()
            .clone();
        // 登録されていない名前は、いちばん上の親のワークスペースの担当者になる
        assert_eq!(phj6yuzl["workspace_ids"], json!([ws["id"]]));
        // 返す内容に、担当者ごとの役が入る
        let mine = task["assignees"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["person_id"] == me.id.as_str())
            .unwrap();
        assert_eq!(mine["roles"], json!(["R", "A"]));
        let id = task["id"].as_str().unwrap().to_owned();
        let roles = |store: &Store, person: &str| {
            role_codes(
                store
                    .task(&id)
                    .unwrap()
                    .roles_of(person)
                    .unwrap_or(Roles::NONE),
            )
        };
        assert_eq!(roles(&store, &me.id), ["R", "A"]);
        assert_eq!(roles(&store, phj6yuzl["id"].as_str().unwrap()), ["R"]);

        // C（相談先）を名前で付ける。登録されていない人は、その場で登録して担当に加える
        let t = run(
            &mut store,
            "set_assignee",
            json!({"task_id": id, "person": "x0gv8vq4", "roles": ["C"]}),
        );
        assert_eq!(t["assignee_ids"].as_array().unwrap().len(), 3);
        let si8s3cou = store
            .people()
            .unwrap()
            .into_iter()
            .find(|p| p.name == "x0gv8vq4")
            .unwrap();
        assert_eq!(si8s3cou.workspace_ids, [ws["id"].as_str().unwrap()]);
        assert_eq!(roles(&store, &si8s3cou.id), ["C"]);
        // 同じ名前は、登録し直さずに同じ人を使う
        run(
            &mut store,
            "set_assignee",
            json!({"task_id": id, "person": " x0gv8vq4 ", "roles": ["C", "I"]}),
        );
        assert_eq!(store.people().unwrap().len(), 3);
        assert_eq!(roles(&store, &si8s3cou.id), ["C", "I"]);

        // A を付けると、ほかの人の A は外れる
        run(
            &mut store,
            "set_assignee",
            json!({"task_id": id, "person": "zcqb7stw", "roles": ["a"]}),
        );
        assert_eq!(roles(&store, phj6yuzl["id"].as_str().unwrap()), ["A"]);
        assert_eq!(roles(&store, &me.id), ["R"]);

        // update_task の assignees は並びを置き換え、役を省いた人は今の役のまま
        let t = run(
            &mut store,
            "update_task",
            json!({"id": id, "assignees": [{"person": "zcqb7stw"}, {"person": me.id, "roles": ["A"]}]}),
        );
        assert_eq!(t["assignee_ids"].as_array().unwrap().len(), 2);
        assert_eq!(roles(&store, &me.id), ["A"]);
        assert_eq!(roles(&store, phj6yuzl["id"].as_str().unwrap()), ["R"]);

        // 役を空にすると担当から外す
        run(
            &mut store,
            "set_assignee",
            json!({"task_id": id, "person": "zcqb7stw", "roles": []}),
        );
        assert_eq!(
            store.task(&id).unwrap().assignee_ids,
            std::slice::from_ref(&me.id)
        );

        // 別のワークスペースのローカル担当者は、名前で選ぶとこちらでも使えるようにする
        let other = run(&mut store, "create_workspace", json!({"name": "家"}));
        let home = run(
            &mut store,
            "create_task",
            json!({"title": "買い物", "workspace_id": other["id"]}),
        );
        run(
            &mut store,
            "set_assignee",
            json!({"task_id": home["id"], "person": "x0gv8vq4", "roles": ["I"]}),
        );
        let si8s3cou = store
            .people()
            .unwrap()
            .into_iter()
            .find(|p| p.id == si8s3cou.id)
            .unwrap();
        assert_eq!(si8s3cou.workspace_ids.len(), 2);
        assert_eq!(store.people().unwrap().len(), 3);

        // どこにも入っていないタスクでは、すべてのワークスペースの担当者として登録する
        let loose = run(&mut store, "create_task", json!({"title": "メモ"}));
        run(
            &mut store,
            "set_assignee",
            json!({"task_id": loose["id"], "person": "z1ieah6a", "roles": ["R"]}),
        );
        let df7u7mvg = store
            .people()
            .unwrap()
            .into_iter()
            .find(|p| p.name == "z1ieah6a")
            .unwrap();
        assert!(df7u7mvg.workspace_ids.is_empty());

        // create_person に workspace_id を渡すと、そのワークスペースの担当者になる
        let local = run(
            &mut store,
            "create_person",
            json!({"name": "l5r8h7l8", "workspace_id": sub["id"]}),
        );
        assert_eq!(local["workspace_ids"], json!([ws["id"]]));
    }

    #[test]
    fn bad_assignees_fail_before_anything_is_written() {
        let mut store = Store::open_in_memory().unwrap();
        let task = run(&mut store, "create_task", json!({"title": "a"}));
        let id = task["id"].as_str().unwrap();
        let mut fail =
            |name: &str, args: Value| execute(&mut store, None, name, &args).unwrap_err();
        assert!(fail(
            "update_task",
            json!({"id": id, "title": "b", "assignees": [{"person": "x", "roles": ["A"]}, {"person": "y", "roles": ["A"]}]})
        )
        .contains("1 人まで"));
        assert!(fail(
            "update_task",
            json!({"id": id, "assignees": [{"person": "x"}, {"person": "x"}]})
        )
        .contains("2 回"));
        assert!(fail(
            "update_task",
            json!({"id": id, "assignees": [{"person": "x", "roles": []}]})
        )
        .contains("1 つ以上"));
        assert!(fail(
            "update_task",
            json!({"id": id, "assignees": [{"person": "x", "roles": ["Z"]}]})
        )
        .contains("roles"));
        assert!(fail(
            "update_task",
            json!({"id": id, "assignee_ids": [], "assignees": []})
        )
        .contains("一緒に"));
        assert!(fail(
            "set_assignee",
            json!({"task_id": id, "person": " ", "roles": ["R"]})
        )
        .contains("person"));
        assert!(fail(
            "set_assignee",
            json!({"task_id": "none", "person": "x", "roles": ["R"]})
        )
        .contains("見つかりません"));
        assert!(store.people().unwrap().is_empty());
        assert_eq!(store.task(id).unwrap().title, "a");
    }

    #[test]
    fn two_people_with_the_same_name_need_an_id() {
        let mut store = Store::open_in_memory().unwrap();
        store.create_person("zcqb7stw", false).unwrap();
        store.create_person("zcqb7stw", false).unwrap();
        let task = run(&mut store, "create_task", json!({"title": "a"}));
        let error = execute(
            &mut store,
            None,
            "set_assignee",
            &json!({"task_id": task["id"], "person": "zcqb7stw", "roles": ["C"]}),
        )
        .unwrap_err();
        assert!(error.contains("2 人"), "{error}");
        assert!(store
            .task(task["id"].as_str().unwrap())
            .unwrap()
            .assignee_ids
            .is_empty());
    }

    #[test]
    fn comments_are_written_as_the_given_author() {
        let mut store = Store::open_in_memory().unwrap();
        let me = store.create_person("自分", true).unwrap();
        let task = run(&mut store, "create_task", json!({"title": "a"}));
        let id = task["id"].as_str().unwrap();
        execute(
            &mut store,
            Some(&me.id),
            "add_comment",
            &json!({"task_id": id, "body": "b"}),
        )
        .unwrap();
        assert_eq!(store.comments(id).unwrap()[0].author_id, Some(me.id));
    }

    #[test]
    fn anyones_part_can_be_done_and_undone() {
        let mut store = Store::open_in_memory().unwrap();
        let me = store.create_person("自分", true).unwrap();
        let phj6yuzl = store.create_person("zcqb7stw", false).unwrap();
        let stranger = store.create_person("mjqq5dfm", false).unwrap();
        let task = run(
            &mut store,
            "create_task",
            json!({"title": "な理", "assignees": [{"person": me.id}, {"person": "zcqb7stw"}]}),
        );
        let id = task["id"].as_str().unwrap().to_owned();
        assert_eq!(task["assignees"][1]["done"], json!(false));
        // ほかの人の分を名前で完了にする
        let done = run(
            &mut store,
            "set_assignee_done",
            json!({"task_id": id, "person": "zcqb7stw", "done": true}),
        );
        assert_eq!(done["assignees"][1]["done"], json!(true));
        assert_eq!(done["status"], json!("needs_action"));
        // 最後の 1 人でタスクが完了になる
        let all = run(
            &mut store,
            "set_assignee_done",
            json!({"task_id": id, "person": me.id, "done": true}),
        );
        assert_eq!(all["status"], json!("completed"));
        // 再レビューで指摘したら、相手の完了を外す。タスクは進行中に戻り、自分の分は残る
        let back = run(
            &mut store,
            "set_assignee_done",
            json!({"task_id": id, "person": phj6yuzl.id, "done": false}),
        );
        assert_eq!(back["status"], json!("in_process"));
        assert_eq!(back["assignees"][0]["done"], json!(true));
        assert_eq!(back["assignees"][1]["done"], json!(false));
        assert!(store.task(&id).unwrap().is_done_by(&me.id));
        // 担当でない人・知らない人・正しくない値は、何も変えずに失敗する
        for bad in [
            json!({"task_id": id, "person": stranger.id, "done": true}),
            json!({"task_id": id, "person": "mjqq5dfm", "done": true}),
            json!({"task_id": id, "person": "制と隷従", "done": true}),
            json!({"task_id": id, "person": "zcqb7stw", "done": "yes"}),
            json!({"task_id": id, "person": "zcqb7stw"}),
            json!({"task_id": "nope", "person": "zcqb7stw", "done": true}),
        ] {
            let error = execute(&mut store, None, "set_assignee_done", &bad).unwrap_err();
            assert!(!error.is_empty(), "{bad}");
        }
        assert!(!store.task(&id).unwrap().is_done_by(&phj6yuzl.id));
        assert_eq!(store.people().unwrap().len(), 3);
        assert_eq!(
            summary(
                "set_assignee_done",
                &json!({"person": "zcqb7stw", "done": false})
            ),
            "担当者の完了を外す: zcqb7stw"
        );
    }

    #[test]
    fn done_notices_are_read_and_changed() {
        let mut store = Store::open_in_memory().unwrap();
        store.create_person("自分", true).unwrap();
        let phj6yuzl = store.create_person("zcqb7stw", false).unwrap();
        let event = store.create_workspace(None, "イベント").unwrap();
        let got = run(&mut store, "get_done_notices", json!({}));
        assert_eq!(got["enabled"], json!(true));
        assert_eq!(got["when"], json!("each"));
        assert_eq!(got["roles"], json!(["R", "A", "C", "I"]));
        let set = run(
            &mut store,
            "set_done_notices",
            json!({"when": "finished", "roles": ["a", "R"], "muted_people": ["zcqb7stw"], "muted_workspaces": [event.id]}),
        );
        assert_eq!(set["when"], json!("finished"));
        assert_eq!(set["roles"], json!(["R", "A"]));
        assert_eq!(
            set["muted_people"],
            json!([{"id": phj6yuzl.id, "name": "zcqb7stw"}])
        );
        assert_eq!(
            set["muted_workspaces"],
            json!([{"id": event.id, "name": "イベント"}])
        );
        // 渡さない項目は変わらない
        let off = run(&mut store, "set_done_notices", json!({"enabled": false}));
        assert_eq!(off["enabled"], json!(false));
        assert_eq!(off["when"], json!("finished"));
        // 正しくない値では何も変えない
        for bad in [
            json!({"roles": []}),
            json!({"roles": ["X"]}),
            json!({"when": "sometimes"}),
            json!({"muted_people": ["制と隷従"]}),
            json!({"muted_workspaces": ["nope"]}),
            json!({"enabled": "no", "when": "each"}),
        ] {
            assert!(
                execute(&mut store, None, "set_done_notices", &bad).is_err(),
                "{bad}"
            );
        }
        let after = store.done_notices().unwrap();
        assert!(!after.enabled && after.muted_people == [phj6yuzl.id.clone()]);
        // [] で全員・全部に戻す
        let all = run(
            &mut store,
            "set_done_notices",
            json!({"enabled": true, "when": "each", "roles": ["R", "A", "C", "I"], "muted_people": [], "muted_workspaces": []}),
        );
        assert_eq!(all["muted_people"], json!([]));
        assert!(store.done_notices().unwrap().is_standard());
    }

    #[test]
    fn workspaces_are_reordered_by_index() {
        let mut store = Store::open_in_memory().unwrap();
        let a = store.create_workspace(None, "A").unwrap();
        let b = store.create_workspace(None, "B").unwrap();
        let c = store.create_workspace(None, "C").unwrap();
        let names = |store: &Store, parent: Option<&str>| -> Vec<String> {
            let mut list: Vec<Workspace> = store
                .workspaces()
                .unwrap()
                .into_iter()
                .filter(|w| w.parent_id.as_deref() == parent)
                .collect();
            list.sort_by_key(|w| w.position);
            list.into_iter().map(|w| w.name).collect()
        };
        run(
            &mut store,
            "update_workspace",
            json!({"id": c.id, "index": 0}),
        );
        assert_eq!(names(&store, None), ["C", "A", "B"]);
        // 親と並び順を一緒に変える
        run(
            &mut store,
            "update_workspace",
            json!({"id": b.id, "parent_id": a.id, "index": 0}),
        );
        assert_eq!(names(&store, None), ["C", "A"]);
        assert_eq!(names(&store, Some(&a.id)), ["B"]);
        run(
            &mut store,
            "update_workspace",
            json!({"id": c.id, "parent_id": a.id, "index": 0}),
        );
        assert_eq!(names(&store, Some(&a.id)), ["C", "B"]);
        assert!(execute(
            &mut store,
            None,
            "update_workspace",
            &json!({"id": a.id, "index": -1})
        )
        .is_err());
    }

    #[test]
    fn bad_calls_fail_with_a_reason_and_change_nothing() {
        let mut store = Store::open_in_memory().unwrap();
        let mut fail =
            |name: &str, args: Value| execute(&mut store, None, name, &args).unwrap_err();
        assert!(fail("create_task", json!({})).contains("title"));
        assert!(fail("create_task", json!({"title": "a", "status": "done"})).contains("status"));
        assert!(
            fail("create_task", json!({"title": "a", "priority": "urgent"})).contains("priority")
        );
        assert!(fail("create_task", json!({"title": "a", "percent": 101})).contains("percent"));
        assert!(fail("create_task", json!({"title": "a", "due": 5})).contains("due"));
        assert!(
            fail("create_task", json!({"title": "a", "categories": [1]})).contains("categories")
        );
        assert!(
            fail("create_task", json!({"title": "a", "due": "は国民が"}))
                .contains("正しくありません")
        );
        assert!(fail("update_task", json!({"id": "none"})).contains("見つかりません"));
        assert!(fail("list_tasks", json!({"workspace_id": "none"})).contains("見つかりません"));
        assert!(fail("delete_task", json!({"id": "none"})).contains("見つかりません"));
        assert!(fail("format_disk", json!({})).contains("format_disk"));
        assert!(store
            .tasks(Scope::All, &TaskFilter::default())
            .unwrap()
            .is_empty());
    }

    #[test]
    fn confirmation_shows_the_command() {
        let store = Store::open_in_memory().unwrap();
        let wsl = Shell::Wsl {
            distro: "Ubuntu".into(),
        };
        let text = confirmation_text(&store, RUN_SHELL, &json!({"command": "ls -la"}), &wsl);
        assert_eq!(text, "次のコマンドを WSL の Ubuntu で実行します。\nls -la");
        assert!(confirmation_text(&store, "delete_task", &json!({"id": "x"}), &wsl).contains("x"));
    }

    #[test]
    fn the_shell_is_named_with_each_message() {
        let pwsh = Shell::PowerShell {
            program: "pwsh.exe".into(),
            legacy: false,
        };
        let note = shell_note(&pwsh, false);
        assert!(note.starts_with("run_shell のコマンドは PowerShell 7 で動きます。"));
        assert!(note.contains("bash や cmd の書き方は使えません"));
        let note = shell_note(
            &Shell::Wsl {
                distro: "Ubuntu".into(),
            },
            true,
        );
        assert!(note.contains(
            "WSL の Ubuntu（ユーザーが今開いているターミナルのタブと同じシェル）で動きます"
        ));
    }

    #[test]
    fn the_system_prompt_stays_the_same_between_requests() {
        let prompt = system_prompt("");
        assert!(prompt.contains("github_fetch"));
        assert!(prompt.contains("repo_fetch"));
        // シェルはメッセージごとに書くので、最初の指示には入れない。聞き返さない・言い訳しない決まり
        assert!(prompt.contains("メッセージの最後にアプリが書きます"));
        assert!(!prompt.contains("PowerShell"));
        assert!(prompt.contains("聞き返さずに実行"));
        // アプリの操作は、言い訳せずにツールで行う
        assert!(prompt.contains("どれもツールで実行"));
        assert!(prompt.contains("get_customization"));
        // ない制限を作って話さない
        assert!(prompt.contains("アプリやツールにない制限"));
        assert!(prompt.contains("途中の失敗"));
        assert!(!prompt.contains("前提と指示"));
        let prompt = system_prompt(" PR 成果とわが国全土に \n");
        assert!(prompt.ends_with("いつも従ってください。\nPR 成果とわが国全土に"));
        assert!(prompt.contains("create_ai_rule"));

        // 日付と今の画面は、メッセージに添える
        let note = turn_note("2026-11-24", "ユーザーは「家」を開いています。", "");
        assert!(note.contains("2026-11-24") && note.ends_with("「家」を開いています。"));
        assert!(turn_note("2026-11-24", "", "生存を").ends_with("です。\n生存を"));
    }

    #[test]
    fn 予想工数と所要時間の基準と統計() {
        let mut store = Store::open_in_memory().unwrap();
        store.ensure_self().unwrap();
        let ws = run(&mut store, "create_workspace", json!({"name": "開発"}));
        let ws = ws["id"].as_str().unwrap().to_owned();
        let task = run(
            &mut store,
            "create_task",
            json!({"title": "レビュー", "workspace_id": ws, "estimate": "1日3時間",
                   "time_basis": {"start": "created", "end": "completed"}}),
        );
        assert_eq!(task["estimate"], "1日3時間");
        assert_eq!(task["time_basis"]["start"], "created");
        let id = task["id"].as_str().unwrap().to_owned();
        // 読めない予想工数は何も変えない
        assert!(execute(
            &mut store,
            None,
            "update_task",
            &json!({"id": id, "estimate": "表者を通"})
        )
        .is_err());
        assert!(execute(
            &mut store,
            None,
            "update_task",
            &json!({"id": id, "time_basis": {"start": "x", "end": "completed"}})
        )
        .is_err());
        let task = run(
            &mut store,
            "update_task",
            json!({"id": id, "status": "completed"}),
        );
        assert_eq!(task["status"], "completed");
        let got = run(&mut store, "get_task", json!({"id": id}));
        assert_eq!(got["time"]["elapsed"]["running"], false);
        assert_eq!(got["time"]["basis_is_own"], true);
        assert_eq!(got["time"]["elapsed"]["over_estimate"], false);
        // 基準を null にすると、ワークスペースか全体の標準に合わせる
        let task = run(
            &mut store,
            "update_task",
            json!({"id": id, "time_basis": null, "estimate": null}),
        );
        assert!(task["time_basis"].is_null() && task["estimate"].is_null());
        let set = run(
            &mut store,
            "set_time_basis",
            json!({"workspace_id": ws, "basis": {"start": "assigned", "end": "self_done"}}),
        );
        assert_eq!(set["basis"]["end"], "self_done");
        assert!(execute(&mut store, None, "set_time_basis", &json!({"basis": null})).is_err());
        let set = run(
            &mut store,
            "set_time_basis",
            json!({"basis": {"start": "created", "end": "completed"}}),
        );
        assert_eq!(set["standard"]["start"], "created");
        let stats = run(
            &mut store,
            "get_time_stats",
            json!({"workspace_id": ws, "period": "all"}),
        );
        assert_eq!(stats["total"]["done"], 1);
        assert_eq!(stats["basis"]["start"], "assigned");
        let stats = run(&mut store, "get_time_stats", json!({}));
        assert_eq!(stats["basis"]["start"], "created");
        assert!(execute(
            &mut store,
            None,
            "get_time_stats",
            &json!({"period": "decade"})
        )
        .is_err());
        assert!(writes("set_time_basis"));
    }

    #[test]
    fn synced_tasks_only_take_assignees() {
        let mut store = Store::open_in_memory().unwrap();
        let ws = run(&mut store, "create_workspace", json!({"name": "民は"}));
        let ws = ws["id"].as_str().unwrap().to_owned();
        let account = store
            .add_caldav_account(
                "https://dav.ij8nrifm.example/dav/",
                "me",
                "",
                &[],
                &[malakt_core::caldav::Found {
                    href: "/dav/cal/".into(),
                    name: "民は".into(),
                    read_only: false,
                }],
            )
            .unwrap();
        let cal = store.caldav_calendars(&account.id).unwrap().remove(0);
        store.link_caldav_calendar(&cal.id, Some(&ws)).unwrap();
        let task = run(
            &mut store,
            "create_task",
            json!({"workspace_id": ws, "title": "の協"}),
        );
        let id = task["id"].as_str().unwrap().to_owned();

        // 役を渡しても担当に加えるだけ。役は標準の R のまま
        let t = run(
            &mut store,
            "set_assignee",
            json!({"task_id": id, "person": "zcqb7stw", "roles": ["C"]}),
        );
        assert!(t["synced_with"].is_string());
        let phj6yuzl = store
            .people()
            .unwrap()
            .into_iter()
            .find(|p| p.name == "zcqb7stw")
            .unwrap();
        assert_eq!(
            store.task(&id).unwrap().roles_of(&phj6yuzl.id),
            Some(Roles::R)
        );
        run(
            &mut store,
            "update_task",
            json!({"id": id, "assignees": [{"person": "zcqb7stw", "roles": ["A"]}, {"person": "x0gv8vq4", "roles": ["I"]}]}),
        );
        let t = store.task(&id).unwrap();
        assert_eq!(t.assignee_ids.len(), 2);
        assert_eq!(t.roles_of(&phj6yuzl.id), Some(Roles::R));

        // 同期していないタスクでは役を決められる
        let local = run(&mut store, "create_task", json!({"title": "メモ"}));
        let local = local["id"].as_str().unwrap().to_owned();
        run(
            &mut store,
            "set_assignee",
            json!({"task_id": local, "person": "zcqb7stw", "roles": ["C"]}),
        );
        assert_eq!(
            store.task(&local).unwrap().roles_of(&phj6yuzl.id),
            Some(Roles::of(&[Role::C]))
        );
    }
}
