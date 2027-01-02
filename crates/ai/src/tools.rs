use std::path::PathBuf;

use malakt_core::bots::{AiBot, BotPatch};
use malakt_core::carried::{self, Carried};
#[cfg(not(feature = "desktop"))]
use malakt_core::folders::{self, FolderSkill};
#[cfg(feature = "desktop")]
use malakt_core::folders::{self, FolderSkill, Home, Wsl};
use malakt_core::skills::{AiSkill, SkillPatch};
use malakt_core::view::Priority;
use malakt_core::{
    when, Comment, DueRule, Person, Role, Roles, Scope, Status, Store, Task, TaskDraft, TaskFilter,
    Workspace,
};
use malakt_words::{say, showing, tell, within, Lang};
use serde_json::{json, Value};

#[cfg(feature = "desktop")]
use crate::toolbox::READ_TOOLS;

use crate::api::ToolDef;
use crate::api::{self, Group};
#[cfg(feature = "desktop")]
use crate::shell::Shell;

pub const GITHUB_FETCH: &str = "github_fetch";
pub const REPO_FETCH: &str = "repo_fetch";
pub const SLACK_FETCH: &str = "slack_fetch";
pub const RUN_SHELL: &str = "run_shell";
pub const TERMINAL: &str = "terminal";
pub const STAGE_FILES: &str = "stage_files";
pub const TRASH_FILES: &str = "trash_files";
pub const GENERATE_IMAGE: &str = "generate_image";
pub const GENERATE_SPEECH: &str = "generate_speech";
pub const VIEW_IMAGE: &str = "view_image";
pub const IMPORT_STAGED: &str = "import_staged_artifacts";
pub use crate::peers::ASK_BOT;
pub const RUN_AGENT: &str = "run_agent";
pub const RUN_AGENTS: &str = "run_agents";
pub const AGENT_RUN_ARG: &str = "agent_run";

const LIST_LIMIT: usize = 200;
const CHANGES_LIMIT: usize = 30;
const RECENT_TITLES: usize = 8;

const WORKSPACE_TASKS: usize = 150;
const WORKSPACE_SUBS: usize = 100;
pub const WORKSPACE_CHARS: usize = 40_000;
const WORKSPACE_DESCRIPTION: usize = 200;

pub fn workspace_dir_key(workspace: &str) -> String {
    format!("term.dir.{workspace}")
}

pub fn expand_dir(text: &str) -> PathBuf {
    at_home(text.trim())
}

pub fn at_home(text: &str) -> PathBuf {
    let rest = text
        .strip_prefix('~')
        .filter(|rest| rest.is_empty() || rest.starts_with(['/', '\\']));
    match (rest, dirs::home_dir()) {
        (Some(rest), Some(home)) => home.join(rest.trim_start_matches(['/', '\\'])),
        _ => PathBuf::from(text),
    }
}

#[cfg(test)]
const RACI: &str = "R=実行責任者、A=説明責任者、C=相談先、I=報告先。A は 1 つのタスクに 1 人まで";

pub fn definitions() -> Vec<ToolDef> {
    api::definitions(Group::Data)
}

fn mark(name: &str, pick: fn(&api::Tool) -> bool) -> bool {
    api::tool(Group::Data, name).is_some_and(pick)
}

pub fn needs_confirmation(name: &str) -> bool {
    mark(name, |t| t.confirm)
}

pub fn writes(name: &str) -> bool {
    mark(name, |t| t.writes)
}

pub fn in_app_only(name: &str) -> bool {
    mark(name, |t| t.in_app_only)
}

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

#[cfg(feature = "desktop")]
pub fn confirmation_text(store: &Store, name: &str, args: &Value, shell: &Shell) -> String {
    crate::permit::question(store, name, args, &shell.label())
}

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
        #[cfg(feature = "desktop")]
        "slack_reminders" => crate::slack::import_reminders(),
        #[cfg(feature = "desktop")]
        "slack_list" => crate::slack::import_list(required(args, "list")?),
        other => Err(format!("source「{other}」は取り込めません")),
    }
}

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
                    return Err(say!(
                        "{e}（作ったワークスペースも消せませんでした。{more}）",
                        e,
                        more
                    ));
                }
            }
            Err(e.to_string())
        }
    }
}

fn quoted<'a>(names: impl Iterator<Item = &'a str>) -> String {
    let (open, close, between) = match malakt_words::lang() {
        Lang::Ja => ("「", "」", ""),
        Lang::En => ("\"", "\"", ", "),
    };
    names
        .map(|name| format!("{open}{name}{close}"))
        .collect::<Vec<_>>()
        .join(between)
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

fn strings(v: &Value, key: &str) -> Result<Vec<String>, String> {
    v.as_array()
        .and_then(|a| a.iter().map(|s| s.as_str().map(str::to_owned)).collect())
        .ok_or_else(|| format!("{key} が正しくありません: {v}"))
}

pub(crate) fn short(text: &str, max: usize) -> String {
    let line = text.lines().next().unwrap_or_default();
    let cut: String = line.chars().take(max).collect();
    if cut.chars().count() < text.chars().count() {
        format!("{cut}…")
    } else {
        cut
    }
}

pub(crate) fn person_by_id(store: &Store, id: &str) -> Result<Person, String> {
    store
        .people()
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| say!("担当者が見つかりません: {id}", id))
}

fn person_json(p: &Person) -> Value {
    json!({"id": p.id, "name": p.name, "note": p.note, "is_self": p.is_self, "workspace_ids": p.workspace_ids})
}

fn workspace_json(w: &Workspace) -> Value {
    json!({"id": w.id, "name": w.name, "parent_id": w.parent_id, "icon": w.icon, "color": w.color, "date": w.date})
}

fn skill_json(r: &AiSkill) -> Value {
    json!({
        "id": r.id,
        "workspace_id": r.workspace_id,
        "name": r.name,
        "description": r.description,
        "body": r.body,
        "enabled": r.enabled,
        "default": r.preset.is_some(),
    })
}

fn folder_skill_json(one: &FolderSkill) -> Value {
    let mut out = skill_json(&one.skill);
    out["folder"] = json!(one.shown);
    out
}

fn without_body(mut skill: Value) -> Value {
    if let Some(skill) = skill.as_object_mut() {
        skill.remove("body");
    }
    skill
}

fn skill_name(skill: &AiSkill) -> Value {
    without_body(skill_json(skill))
}

fn folder_skill_name(one: &FolderSkill) -> Value {
    without_body(folder_skill_json(one))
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
    match optional(args, "kind").filter(|k| !k.is_empty()) {
        None => Ok(None),
        Some(text) => malakt_core::artifact::Kind::parse(text)
            .map(Some)
            .ok_or_else(|| format!("kind が正しくありません: {text}（html か markdown）")),
    }
}

struct ArtifactWiring {
    frame: Option<String>,
    parts: Option<Vec<malakt_core::artifact::Part>>,
}

impl ArtifactWiring {
    fn over(self, now: malakt_core::artifact::Composition) -> String {
        malakt_core::artifact::Composition {
            frame: self.frame.or(now.frame),
            parts: self.parts.unwrap_or(now.parts),
        }
        .body()
    }
}

const WIRED_HOLDS: &str = "frame と parts で組み合わせるアーティファクトには、content・edits・folder を渡せません。中身は部品のアーティファクトに書き、その ID を parts に渡してください";

fn artifact_id(text: &str) -> Option<&str> {
    let text = text.trim();
    let id = malakt_core::artifact::id_of(text).unwrap_or(text);
    (!id.is_empty()).then_some(id)
}

pub const MAX_CHOICES: usize = 4;
pub const MAX_CHOICE_CHARS: usize = 40;
pub const NO_FRAME: &str = malakt_words::mark!("フレームワークなし");
const NO_FRAME_WORDS: [&str; 4] = ["none", "なし", "フレームなし", NO_FRAME];

fn no_frame(text: &str) -> bool {
    let text = text.trim();
    let english = within(Lang::En, || tell(NO_FRAME));
    english.eq_ignore_ascii_case(text)
        || NO_FRAME_WORDS
            .iter()
            .any(|word| word.eq_ignore_ascii_case(text))
}

fn asked_frame(args: &Value) -> Option<&str> {
    optional(args, "frame")
        .map(str::trim)
        .filter(|frame| !frame.is_empty() && !no_frame(frame))
}

fn frame_named(store: &Store, text: &str) -> Result<String, String> {
    let core = |e: malakt_core::Error| e.to_string();
    let text = text.trim();
    let id = malakt_core::artifact::id_of(text).unwrap_or(text);
    if store.artifact_title(id).map_err(core)?.is_some() {
        return Ok(id.to_owned());
    }
    let frames = store.artifact_frames().map_err(core)?;
    let same = |title: &str| title.trim().to_lowercase() == text.to_lowercase();
    let head = text.trim_end_matches('…').to_lowercase();
    let starts = |title: &str| !head.is_empty() && title.trim().to_lowercase().starts_with(&head);
    let mut named: Vec<_> = frames.iter().filter(|frame| same(&frame.title)).collect();
    if named.is_empty() {
        named = frames.iter().filter(|frame| starts(&frame.title)).collect();
    }
    match named.as_slice() {
        [frame] => Ok(frame.id.clone()),
        [] if frames.is_empty() => Err(say!(
            "フレームワーク「{text}」が見つかりません。フレームワークは、<{slot}> のある html のアーティファクトです",
            text,
            slot = malakt_core::artifact::SLOT
        )),
        [] => Err(no_framework(
            text,
            &quoted(frames.iter().map(|frame| frame.title.as_str())),
        )),
        several => Err(format!(
            "「{text}」に当たるフレームワークが {} つあります。frame には ID を渡してください: {}",
            several.len(),
            several
                .iter()
                .map(|frame| frame.id.as_str())
                .collect::<Vec<_>>()
                .join("、")
        )),
    }
}

fn frame_choice(title: &str) -> String {
    let title = title.trim();
    match title.chars().count() > MAX_CHOICE_CHARS {
        true => {
            let head: String = title.chars().take(MAX_CHOICE_CHARS - 1).collect();
            format!("{head}…")
        }
        false => title.to_owned(),
    }
}

fn frame_choices(frames: &[malakt_core::artifact::Frame]) -> Vec<String> {
    let mut options: Vec<String> = Vec::new();
    for frame in frames {
        let option = frame_choice(&frame.title);
        if options.len() < MAX_CHOICES - 1 && !options.contains(&option) && !no_frame(&option) {
            options.push(option);
        }
    }
    options.push(tell(NO_FRAME).to_owned());
    options
}

fn markdown_artifact(store: &mut Store, args: &Value, content: &str) -> Result<Value, String> {
    let core = |e: malakt_core::Error| e.to_string();
    let task = optional(args, "task_id").filter(|t| !t.is_empty());
    let title = required(args, "title")?;
    let files = artifact_inline_files(args)?;
    let mut asking = Vec::new();
    let frame = match asked_frame(args) {
        Some(frame) => Some(frame_named(store, frame)?),
        None if optional(args, "frame").is_some_and(no_frame) => None,
        None => {
            let mut fit = store.artifact_frames().map_err(core)?;
            fit.retain(|frame| {
                let main = malakt_core::artifact::MAIN_SLOT;
                frame.slots.iter().any(|slot| slot == main)
            });
            match fit.len() {
                1 => fit.pop().map(|frame| frame.id),
                _ => {
                    asking = fit;
                    None
                }
            }
        }
    };
    let Some(frame) = frame else {
        let kind = malakt_core::artifact::Kind::Markdown;
        let made = store
            .create_artifact_with_files(task, title, kind, content, &files)
            .map_err(core)?;
        let mut out = artifact_json(&made);
        out["files"] = artifact_files_json(store, &made.id)?;
        if !asking.is_empty() {
            out["frames"] = asking
                .iter()
                .map(|frame| json!({"id": frame.id, "title": frame.title}))
                .collect();
            out["options"] = json!(frame_choices(&asking));
            out["next"] = json!(format!(
                "markdown のまま作りました。markdown を見せるフレームワークの候補が {} つあります。ask_choice に options を渡して、どれで見せるかをユーザーに聞いてください。フレームワークが選ばれたら、create_artifact に title・frame（選ばれた題名）・parts（この id）を渡して、組み合わせのアーティファクトにしてください。「{}」が選ばれたら、このままにします",
                asking.len(),
                tell(NO_FRAME)
            ));
        }
        return Ok(out);
    };
    let (page, part) = store
        .create_framed_markdown(task, title, content, &files, &frame)
        .map_err(core)?;
    let mut out = artifact_json(&page);
    out["files"] = artifact_files_json(store, &page.id)?;
    out["frame"] = json!({
        "id": frame,
        "title": store.artifact_title(&frame).map_err(core)?,
    });
    out["part"] = artifact_json(&part);
    Ok(out)
}

fn blank(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.trim().is_empty(),
        Value::Array(items) => items.is_empty(),
        Value::Object(fields) => fields.is_empty(),
        Value::Bool(_) | Value::Number(_) => false,
    }
}

fn empties_parts_only(args: &Value) -> bool {
    args.get("parts").is_some_and(Value::is_array)
        && args
            .as_object()
            .is_some_and(|all| all.iter().all(|(key, value)| key == "id" || blank(value)))
}

fn artifact_wiring(store: &Store, args: &Value) -> Result<Option<ArtifactWiring>, String> {
    let frame = match asked_frame(args) {
        Some(frame) => Some(frame_named(store, frame)?),
        None => None,
    };
    let parts = match args.get("parts") {
        None | Some(Value::Null) => Value::Null,
        Some(Value::String(text)) if text.trim().is_empty() => Value::Null,
        Some(Value::String(text)) => serde_json::from_str::<Value>(text)
            .map_err(|_| "parts は配列で渡してください".to_owned())?,
        Some(parts) => parts.clone(),
    };
    let parts = match parts {
        Value::Null => None,
        Value::Array(parts) if parts.is_empty() => None,
        Value::Array(parts) => Some(
            parts
                .iter()
                .enumerate()
                .map(|(n, part)| {
                    let id = part
                        .as_str()
                        .or_else(|| part.get("id").and_then(Value::as_str))
                        .and_then(artifact_id)
                        .ok_or_else(|| format!("parts の {} つ目に id がありません", n + 1))?;
                    let slot = part
                        .get("slot")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|slot| !slot.is_empty())
                        .unwrap_or(malakt_core::artifact::MAIN_SLOT);
                    Ok(malakt_core::artifact::Part {
                        slot: slot.to_owned(),
                        id: id.to_owned(),
                    })
                })
                .collect::<Result<Vec<_>, String>>()?,
        ),
        _ => return Err("parts は配列で渡してください".into()),
    };
    Ok((frame.is_some() || parts.is_some()).then_some(ArtifactWiring { frame, parts }))
}

fn artifact_wired_json(
    store: &Store,
    artifact: &malakt_core::artifact::Artifact,
) -> Result<(Value, Value), String> {
    let core = |e: malakt_core::Error| e.to_string();
    let made = malakt_core::artifact::Composition::parse(&artifact.body).map_err(core)?;
    let frame = match &made.frame {
        None => Value::Null,
        Some(id) => match store.artifact_title(id).map_err(core)? {
            Some(title) => json!({
                "id": id,
                "title": title,
                "slots": store.artifact_slots(id).map_err(core)?,
            }),
            None => json!({"id": id, "missing": true}),
        },
    };
    let mut parts = Vec::with_capacity(made.parts.len());
    for part in &made.parts {
        parts.push(match store.artifact(&part.id) {
            Ok(found) => {
                let mut out = json!({
                    "slot": part.slot,
                    "id": found.id,
                    "title": found.title,
                    "kind": found.kind.as_str(),
                });
                if found.kind == malakt_core::artifact::Kind::Markdown {
                    out["content"] = json!(found.body);
                }
                out
            }
            Err(malakt_core::Error::NotFound(_)) => {
                json!({"slot": part.slot, "id": part.id, "missing": true})
            }
            Err(error) => return Err(core(error)),
        });
    }
    Ok((frame, Value::Array(parts)))
}

pub(crate) fn artifact_edits(args: &Value) -> Result<Option<Vec<Value>>, String> {
    let edits = match args.get("edits") {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::String(text)) if text.trim().is_empty() => return Ok(None),
        Some(Value::String(text)) => serde_json::from_str::<Value>(text)
            .map_err(|_| "edits は配列で渡してください".to_owned())?,
        Some(edits) => edits.clone(),
    };
    match edits {
        Value::Array(edits) if edits.is_empty() => Ok(None),
        Value::Array(edits) => Ok(Some(edits)),
        _ => Err("edits は配列で渡してください".to_owned()),
    }
}

pub(crate) fn edited_artifact(body: &str, edits: &[Value]) -> Result<String, String> {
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

type ArtifactFiles = Vec<(String, Vec<u8>)>;

fn artifact_folder(text: &str) -> Result<(String, ArtifactFiles), String> {
    let root = expand_dir(text);
    if !root.is_dir() {
        return Err(say!(
            "フォルダーではありません: {path}",
            path = root.display()
        ));
    }
    let unreadable = |path: &std::path::Path, e: std::io::Error| {
        say!("{path} を読めませんでした: {e}", path = path.display(), e)
    };
    let mut files = Vec::new();
    let mut dirs = vec![root.clone()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).map_err(|e| unreadable(&dir, e))? {
            let path = entry.map_err(|e| unreadable(&dir, e))?.path();
            let link = std::fs::symlink_metadata(&path).map_err(|e| unreadable(&path, e))?;
            let meta = std::fs::metadata(&path).map_err(|e| unreadable(&path, e))?;
            if meta.is_dir() {
                if link.file_type().is_symlink() {
                    return Err(say!(
                        "リンクのフォルダーは取り込めません: {path}",
                        path = path.display()
                    ));
                }
                dirs.push(path);
                continue;
            }
            let relative = path
                .strip_prefix(&root)
                .map_err(|_| say!("{path} を読めませんでした", path = path.display()))?
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            let data = std::fs::read(&path).map_err(|e| unreadable(&path, e))?;
            files.push((relative, data));
        }
    }
    let index = files
        .iter()
        .position(|(path, _)| path.eq_ignore_ascii_case(malakt_core::artifact::INDEX))
        .ok_or_else(|| {
            say!(
                "{folder} に {file} がありません",
                folder = root.display(),
                file = malakt_core::artifact::INDEX
            )
        })?;
    let (_, page) = files.remove(index);
    let page = String::from_utf8(page).map_err(|_| {
        say!(
            "{folder} の {file} が UTF-8 の文字ではありません",
            folder = root.display(),
            file = malakt_core::artifact::INDEX
        )
    })?;
    files.sort_by(|a, b| a.0.cmp(&b.0));
    Ok((page, files))
}

fn artifact_inline_files(args: &Value) -> Result<ArtifactFiles, String> {
    let files = match args.get("files") {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::String(text)) if text.trim().is_empty() => return Ok(Vec::new()),
        Some(Value::String(text)) => serde_json::from_str::<Value>(text)
            .map_err(|_| "files は配列で渡してください".to_owned())?,
        Some(files) => files.clone(),
    };
    let files = files
        .as_array()
        .ok_or_else(|| "files は配列で渡してください".to_owned())?;
    files
        .iter()
        .enumerate()
        .map(|(n, file)| {
            let n = n + 1;
            let path = file
                .get("path")
                .and_then(Value::as_str)
                .filter(|p| !p.trim().is_empty())
                .ok_or_else(|| format!("files の {n} つ目に path がありません"))?;
            let content = file
                .get("content")
                .and_then(Value::as_str)
                .ok_or_else(|| format!("files の {n} つ目に content がありません"))?;
            Ok((path.to_owned(), content.as_bytes().to_vec()))
        })
        .collect()
}

fn artifact_removals(args: &Value) -> Result<Vec<String>, String> {
    match args.get("remove_files") {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(paths)) => paths
            .iter()
            .map(|p| {
                p.as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| "remove_files はパスの配列で渡してください".to_owned())
            })
            .collect(),
        Some(_) => Err("remove_files はパスの配列で渡してください".into()),
    }
}

fn artifact_files_json(store: &Store, id: &str) -> Result<Value, String> {
    Ok(store
        .artifact_files(id)
        .map_err(|e| e.to_string())?
        .iter()
        .map(|f| json!({"path": f.path, "size": f.size}))
        .collect())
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
        "background": b.background,
        "bubbles": b.bubbles,
    })
}

fn shown_bot(store: &Store, bot: &AiBot) -> Result<Value, String> {
    let main = store.main_ai_bot().map_err(|e| e.to_string())?.id;
    Ok(bot_json(bot, &main))
}

fn bot_patch(args: &Value) -> BotPatch {
    BotPatch {
        name: optional(args, "name").map(str::to_owned),
        instructions: optional(args, "instructions").map(str::to_owned),
        check_in: optional(args, "check_in")
            .map(|t| Some(t.to_owned()).filter(|t| !t.trim().is_empty())),
        background: optional(args, "background")
            .map(|b| Some(b.to_owned()).filter(|b| !b.trim().is_empty())),
        bubbles: optional(args, "bubbles")
            .map(|b| Some(b.to_owned()).filter(|b| !b.trim().is_empty())),
        ..Default::default()
    }
}

pub fn reads_image_file(name: &str, args: &Value) -> bool {
    name == "update_ai_bot"
        && optional(args, "background").is_some_and(|b| !background_files(b).is_empty())
}

fn image_file(text: &str) -> Option<PathBuf> {
    use malakt_core::bots::{is_shape_word, unquote};
    let text = unquote(text);
    if malakt_core::icon::is_custom(text) || is_shape_word(text) {
        return None;
    }
    let path = expand_dir(text);
    (path.is_absolute() && path.is_file()).then_some(path)
}

fn with_image_layers(background: &str) -> String {
    malakt_core::bots::tokens(background)
        .into_iter()
        .map(|token| match image_file(&token) {
            Some(_) => format!("image:{token}"),
            None => token,
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn background_files(background: &str) -> Vec<PathBuf> {
    use malakt_core::bots::{Backdrop, Layer, Scene};
    let Ok(scene) = Scene::parse(&with_image_layers(background)) else {
        return Vec::new();
    };
    scene
        .layers
        .iter()
        .filter_map(|layer| match layer {
            Layer::Paint(Backdrop::Image(name), _) => image_file(name),
            Layer::Motion(_, _, tuning) => tuning.shape.as_deref().and_then(image_file),
            Layer::Paint(..) => None,
        })
        .collect()
}

fn take_in_background_images(store: &mut Store, background: &str) -> Result<String, String> {
    let text = with_image_layers(background);
    let Ok(scene) = malakt_core::bots::Scene::parse(&text) else {
        return Ok(text);
    };
    let scene = scene.map_images(|text| match image_file(text) {
        Some(path) => {
            let bytes = crate::picture::keep_file(&path)?;
            store.add_custom_icon(&bytes).map_err(|e| e.to_string())
        }
        None => Ok(text.to_owned()),
    })?;
    Ok(scene.key().unwrap_or(text))
}

fn skill_patch(args: &Value) -> Result<SkillPatch, String> {
    let enabled = match args.get("enabled") {
        None => None,
        Some(Value::Bool(on)) => Some(*on),
        Some(other) => return Err(format!("enabled が正しくありません: {other}")),
    };
    Ok(SkillPatch {
        name: optional(args, "name").map(str::to_owned),
        description: optional(args, "description").map(str::to_owned),
        body: optional(args, "body").map(str::to_owned),
        enabled,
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
        if let Some(v) = args.get(key).filter(|v| !v.is_null()) {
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

fn edit_urls(urls: &mut Vec<String>, args: &Value) -> Result<(), String> {
    if let Some(v) = args.get("urls") {
        *urls = strings(v, "urls")?;
    }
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
            return Err(say!(
                "タスクに付いていない URL です: {urls}",
                urls = quoted(missing.iter().map(|url| url.as_str()))
            ));
        }
        urls.retain(|u| !remove.iter().any(|r| same(u, r)));
    }
    Ok(())
}

enum Who {
    Known { id: String, share: bool },
    New(String),
}

fn usable(person: &Person, root: Option<&str>) -> bool {
    person.workspace_ids.is_empty()
        || root.is_none_or(|r| person.workspace_ids.iter().any(|w| w == r))
}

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
        many => Err(namesakes(
            key,
            many.len(),
            &many
                .iter()
                .map(|p| p.id.as_str())
                .collect::<Vec<_>>()
                .join(", "),
        )),
    }
}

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

type Plan = Vec<(Who, Option<Roles>)>;

fn plan_assignees(store: &Store, args: &Value, root: Option<&str>) -> Result<Option<Plan>, String> {
    let Some(v) = args.get("assignees").filter(|v| !v.is_null()) else {
        return Ok(None);
    };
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
                    return Err(roleless(key));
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
            return Err(Rejected::ListedTwice(key).headline());
        }
        plan.push((who, roles));
    }
    if let Some(ids) = args.get("assignee_ids").filter(|v| !v.is_null()) {
        for id in strings(ids, "assignee_ids")? {
            let known = plan
                .iter()
                .any(|(who, _)| matches!(who, Who::Known { id: have, .. } if *have == id));
            if known {
                continue;
            }
            let person = people
                .iter()
                .find(|p| p.id == id)
                .ok_or_else(|| say!("担当者が見つかりません: {id}", id))?;
            plan.push((
                Who::Known {
                    id: id.clone(),
                    share: !usable(person, root),
                },
                None,
            ));
        }
    }
    let accountable = plan
        .iter()
        .filter(|(_, r)| r.is_some_and(|r| r.contains(Role::A)))
        .count();
    if accountable > 1 {
        return Err(Rejected::OneAccountable.headline());
    }
    Ok(Some(plan))
}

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
    if store.synced_with(&task).map_err(core)?.is_some() {
        return Ok(task);
    }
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

fn clip(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_owned()
    } else {
        let mut out: String = text.chars().take(max).collect();
        out.push('…');
        out
    }
}

pub fn carried_context(store: &mut Store, one: &Carried) -> Result<String, String> {
    let (label, name) = (one.kind.label(), &one.name);
    let read = match one.kind {
        carried::Kind::Task => execute(store, None, "get_task", &json!({"id": one.id})),
        carried::Kind::Workspace => {
            workspace_context(store, &one.id, false).map(|context| context.to_string())
        }
        carried::Kind::Comment => comment_context(store, &one.id).map(|it| it.to_string()),
    };
    match read {
        Ok(context) => Ok(format!("\n\n[添えた{label}「{name}」]\n{context}")),
        Err(error) => Err(say!(
            "添えた{label}「{name}」を読めませんでした: {error}",
            label,
            name,
            error
        )),
    }
}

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
        if let Ok(root) = store.comment(root) {
            let mut root_json = comment_json(&root);
            root_json["author"] = json!(name_of(&root));
            out["thread_root"] = root_json;
        }
    }
    Ok(out)
}

pub fn workspace_context(store: &Store, id: &str, include_done: bool) -> Result<Value, String> {
    let core = |e: malakt_core::Error| e.to_string();
    let path = store.workspace_path(id).map_err(core)?;
    let all = store.workspaces().map_err(core)?;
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

fn notice_keep_json(store: &Store) -> Result<Value, String> {
    let keep = store.notice_keep().map_err(|e| e.to_string())?;
    Ok(json!({"keep": keep.code()}))
}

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
        "repository": r.repo,
        "branch": r.branch,
        "webhook": r.hook,
        "watch": r.watch,
        "task_trigger": r.task.map_or("", |kind| kind.as_str()),
        "enabled": r.enabled,
        "next_at": r.next_at,
        "next_text": malakt_core::repeat::next_label(&r.next_at),
    }))
}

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
        repo: optional(args, "repository").map(str::to_owned),
        branch: optional(args, "branch").map(str::to_owned),
        hook: args.get("webhook").and_then(Value::as_bool),
        watch: optional(args, "watch").map(str::to_owned),
        task: match optional(args, "task_trigger") {
            None => None,
            Some("") => Some(None),
            Some(text) => Some(Some(
                malakt_core::task_events::TaskEventKind::parse(text)
                    .ok_or_else(|| say!("task_trigger が正しくありません: {text}", text))?,
            )),
        },
        enabled,
    })
}

fn catch_json(r: &malakt_core::catch::CatchRule) -> Value {
    json!({
        "id": r.id,
        "name": r.name,
        "app": r.app,
        "text": r.text,
        "skip": r.skip,
        "instruction": r.prompt,
        "enabled": r.enabled,
    })
}

fn catch_patch(args: &Value) -> Result<malakt_core::catch::CatchPatch, String> {
    let enabled = match args.get("enabled") {
        None | Some(Value::Null) => None,
        Some(v) => Some(
            v.as_bool()
                .ok_or_else(|| format!("enabled は true か false です: {v}"))?,
        ),
    };
    Ok(malakt_core::catch::CatchPatch {
        name: optional(args, "name").map(str::to_owned),
        app: optional(args, "app").map(str::to_owned),
        text: optional(args, "text").map(str::to_owned),
        skip: optional(args, "skip").map(str::to_owned),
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

fn nullable_string(args: &Value, key: &str) -> Result<Option<Option<String>>, String> {
    match args.get(key) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(Value::String(t)) => Ok(Some(Some(t.clone()))),
        Some(other) => Err(format!("{key} は文字列か null です: {other}")),
    }
}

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

fn nullable_time(args: &Value, key: &str) -> Result<Option<Option<String>>, String> {
    Ok(nullable_string(args, key)?
        .map(|t| t.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty())))
}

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
        None | Some(Value::Null) => None,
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
    let mut out = json!({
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
    });
    let style = store
        .clock_style(malakt_core::face::Owner::Pomodoro)
        .map_err(|e| e.to_string())?;
    if style != malakt_core::clock_style::Style::default() {
        out["settings"]["style"] = json!(style);
    }
    Ok(out)
}

fn clock_changes(
    args: &Value,
    owner: malakt_core::face::Owner,
) -> Result<Vec<(&'static str, &str)>, String> {
    let mut changes = Vec::new();
    let mut style = malakt_core::clock_style::Style::default();
    for key in [
        "background",
        "accent",
        "font",
        "css",
        "sound",
        "break_sound",
    ] {
        if let Some(value) = args.get(key).filter(|v| !v.is_null()) {
            let text = value
                .as_str()
                .ok_or_else(|| format!("{key} は文字列です"))?;
            style.set(owner, key, text).map_err(|e| e.to_string())?;
            changes.push((key, text));
        }
    }
    Ok(changes)
}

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
            .ok_or_else(|| bad_face(owner, v)),
    }
}

pub fn bad_face(owner: malakt_core::face::Owner, v: &Value) -> String {
    format!("face は {} です: {v}", owner.names())
}

fn timer_json(store: &mut Store) -> Result<Value, String> {
    use malakt_core::timer;
    let now = malakt_core::now_ms();
    let t = store.timer_now(now).map_err(|e| e.to_string())?;
    let shown = t.shown_ms(now);
    let mut out = json!({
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
    });
    let style = store
        .clock_style(malakt_core::face::Owner::Timer)
        .map_err(|e| e.to_string())?;
    if style != malakt_core::clock_style::Style::default() {
        out["style"] = json!(style);
    }
    Ok(out)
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

fn read_upload(path: &str) -> Result<malakt_core::attachment::Upload, String> {
    let path = expand_dir(path);
    let meta = std::fs::metadata(&path).map_err(|e| {
        say!(
            "ファイルを読めません（{path}）: {e}",
            path = path.display(),
            e
        )
    })?;
    if !meta.is_file() {
        return Err(Rejected::NotAFile(&path.display().to_string()).headline());
    }
    malakt_core::attachment::Upload::from_path(&path)
        .map_err(|e| format!("{}: {e}", path.display()))
}

fn earlier_name(name: &str) -> &str {
    match name {
        "list_ai_rules" => "list_ai_skills",
        "create_ai_rule" => "create_ai_skill",
        "update_ai_rule" => "update_ai_skill",
        "delete_ai_rule" => "delete_ai_skill",
        "restore_default_ai_rules" => "restore_default_ai_skills",
        name => name,
    }
}

pub fn execute(
    store: &mut Store,
    author_id: Option<&str>,
    name: &str,
    args: &Value,
) -> Result<String, String> {
    malakt_words::built_in(|| execute_built_in(store, author_id, name, args))
}

fn execute_built_in(
    store: &mut Store,
    author_id: Option<&str>,
    name: &str,
    args: &Value,
) -> Result<String, String> {
    let core = |e: malakt_core::Error| e.to_string();
    let value = match earlier_name(name) {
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
            if plan.is_some() {
                draft.assignee_ids.clone_from(&old.assignee_ids);
            }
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
            let assignees: Vec<Person> = store
                .people()
                .map_err(core)?
                .into_iter()
                .filter(|p| task.roles_of(&p.id).is_some())
                .collect();
            let id = match find_person(&assignees, key, None)? {
                Who::Known { id, .. } => id,
                Who::New(name) => {
                    return Err(say!("「{name}」はこのタスクの担当者ではありません", name))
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
            let parent = match args.get("parent_id") {
                None => None,
                Some(Value::Null) => Some(None),
                Some(Value::String(s)) if s.is_empty() => Some(None),
                Some(Value::String(s)) => {
                    let inside = store.workspace_subtree_ids(id).map_err(core)?;
                    if inside.iter().any(|w| w == s) {
                        return Err(Rejected::WorkspaceCycle.headline());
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
            if let Some(ids) = &workspaces {
                if person.is_self && !ids.is_empty() {
                    return Err(say!("「自分」は、すべてのワークスペースで使います").into());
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
                return Err(say!("「自分」は削除できません").into());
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
            if body.is_some_and(|b| b.trim().is_empty()) {
                return Err("body が空です".into());
            }
            if resolved.is_some() && !comment.is_thread_root() {
                return Err(say!("解決済みにできるのはレビューコメントだけです").into());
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
            let upload = read_upload(required(args, "path")?)?;
            let a = store
                .add_upload(task_id, author_id, &upload)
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
        "get_notice_keep" => notice_keep_json(store)?,
        "set_notice_keep" => {
            let code = required(args, "keep")?;
            let keep = malakt_core::notice::NoticeKeep::parse(code)
                .ok_or_else(|| format!("keep が正しくありません: {code}"))?;
            store.set_notice_keep(keep).map_err(core)?;
            notice_keep_json(store)?
        }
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
                        Who::New(name) => {
                            return Err(say!("「{name}」という担当者はいません", name))
                        }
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
                    let changes = clock_changes(args, malakt_core::face::Owner::Pomodoro)?;
                    store.set_pomodoro_settings(&settings).map_err(core)?;
                    store
                        .patch_clock_style(malakt_core::face::Owner::Pomodoro, &changes)
                        .map_err(core)?;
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
            let mode = mode.or(seconds.map(|_| Mode::Countdown));
            let face = face_arg(args, malakt_core::face::Owner::Timer)?;
            let changes = clock_changes(args, malakt_core::face::Owner::Timer)?;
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
                    if mode.is_none() && seconds.is_none() && face.is_none() && changes.is_empty() {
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
            store
                .patch_clock_style(malakt_core::face::Owner::Timer, &changes)
                .map_err(core)?;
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
            let rule = match args.get("repeat") {
                None => None,
                Some(Value::Null) => Some(None),
                Some(v) => {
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
                let will_repeat = match &rule {
                    Some(rule) => rule.is_some(),
                    None => old.is_some(),
                };
                if !will_repeat && !text.trim().is_empty() {
                    return Err(Rejected::RepeatOnly.headline());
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
                    return Err(say!("担当者 {id} が見つかりません", id));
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
            let upload = read_upload(required(args, "path")?)?;
            let f = store
                .add_schedule_upload(schedule_id, &upload)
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
            let rest = malakt_core::routine::RoutinePatch {
                name: None,
                bot_id: None,
                rule: None,
                ..patch
            };
            match store.update_routine(&made.id, &rest, &now) {
                Ok(r) => {
                    store.want_advice(&r).map_err(core)?;
                    routine_json(store, &r)?
                }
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
            store.want_advice(&r).map_err(core)?;
            routine_json(store, &r)?
        }
        "run_routine" => {
            let r = store.run_routine_now(required(args, "id")?).map_err(core)?;
            json!({"queued": true, "name": r.name})
        }
        "list_catch_rules" => Value::Array(
            store
                .catch_rules()
                .map_err(core)?
                .iter()
                .map(catch_json)
                .collect(),
        ),
        "create_catch_rule" => {
            let name = required(args, "name")?;
            let patch = catch_patch(args)?;
            let made = store.create_catch_rule(name).map_err(core)?;
            let rest = malakt_core::catch::CatchPatch {
                name: None,
                ..patch
            };
            match store.update_catch_rule(&made.id, &rest) {
                Ok(r) => {
                    store.want_expects().map_err(core)?;
                    catch_json(&r)
                }
                Err(e) => {
                    store.delete_catch_rule(&made.id).map_err(core)?;
                    return Err(core(e));
                }
            }
        }
        "update_catch_rule" => {
            let r = store
                .update_catch_rule(required(args, "id")?, &catch_patch(args)?)
                .map_err(core)?;
            store.want_expects().map_err(core)?;
            catch_json(&r)
        }
        "delete_catch_rule" => {
            let id = required(args, "id")?;
            store.delete_catch_rule(id).map_err(core)?;
            json!({"deleted": id})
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
        "list_ai_skills" if optional(args, "file").is_some_and(|f| !f.is_empty()) => {
            let ids = args["ids"].as_array().map(Vec::as_slice);
            let Some([Value::String(id)]) = ids else {
                return Err(
                    "file を読むときは、ids にフォルダのスキルを 1 つ渡してください".into(),
                );
            };
            let file = required(args, "file")?;
            let text = store
                .folder_skill(id)
                .and_then(|one| one.file(file))
                .map_err(core)?;
            json!({"id": id, "file": file, "text": text})
        }
        "list_ai_skills"
            if args
                .get("ids")
                .is_some_and(|ids| ids.as_array().is_some_and(|ids| !ids.is_empty())) =>
        {
            let mut skills = Vec::new();
            for id in args["ids"].as_array().into_iter().flatten() {
                let id = id.as_str().ok_or("ids には ID の文字列を渡してください")?;
                skills.push(if folders::is_folder(id) {
                    folder_skill_json(&store.folder_skill(id).map_err(core)?)
                } else {
                    skill_json(&store.ai_skill(id).map_err(core)?)
                });
                store.note_skill_use(id).map_err(core)?;
            }
            Value::Array(skills)
        }
        "list_ai_skills" => match optional(args, "workspace_id").filter(|w| !w.is_empty()) {
            Some(id) => {
                store.workspace(id).map_err(core)?;
                store
                    .ai_skills(Some(id))
                    .map_err(core)?
                    .iter()
                    .map(skill_name)
                    .collect()
            }
            None => {
                let mut workspaces = Vec::new();
                for w in store.workspaces().map_err(core)? {
                    let skills = store.ai_skills(Some(&w.id)).map_err(core)?;
                    if !skills.is_empty() {
                        workspaces.push(json!({
                            "id": w.id,
                            "name": w.name,
                            "skills": skills.iter().map(skill_name).collect::<Vec<_>>(),
                        }));
                    }
                }
                let global: Vec<Value> = store
                    .ai_skills(None)
                    .map_err(core)?
                    .iter()
                    .map(skill_name)
                    .collect();
                let mut all = json!({"global": global, "workspaces": workspaces});
                let folders = store.folder_skills().map_err(core)?;
                if !folders.is_empty() {
                    all["folders"] = folders.iter().map(folder_skill_name).collect();
                }
                all
            }
        },
        "create_ai_skill" => {
            let workspace = optional(args, "workspace_id").filter(|w| !w.is_empty());
            let patch = skill_patch(args)?;
            let rule = store
                .create_ai_skill(
                    workspace,
                    patch.name.as_deref().unwrap_or_default(),
                    patch.body.as_deref().unwrap_or_default(),
                )
                .map_err(core)?;
            let rule = store
                .update_ai_skill(
                    &rule.id,
                    &SkillPatch {
                        name: None,
                        body: None,
                        ..patch
                    },
                )
                .map_err(core)?;
            skill_json(&rule)
        }
        "update_ai_skill" => {
            let id = required(args, "id")?;
            skill_json(
                &store
                    .update_ai_skill(id, &skill_patch(args)?)
                    .map_err(core)?,
            )
        }
        "delete_ai_skill" => {
            store.delete_ai_skill(required(args, "id")?).map_err(core)?;
            json!({"deleted": true})
        }
        "restore_default_ai_skills" => store
            .restore_default_ai_skills()
            .map_err(core)?
            .iter()
            .map(skill_json)
            .collect(),
        "list_artifacts" => match optional(args, "task_id").filter(|t| !t.is_empty()) {
            Some(task) => {
                store.task(task).map_err(core)?;
                store.task_artifacts(task)
            }
            None => store.artifacts(),
        }
        .map_err(core)
        .and_then(|all| {
            let frames = store.artifact_frames().map_err(core)?;
            Ok(all
                .iter()
                .map(|info| {
                    let mut row = artifact_info_json(info);
                    if let Some(frame) = frames.iter().find(|frame| frame.id == info.id) {
                        row["slots"] = json!(frame.slots);
                    }
                    row
                })
                .collect())
        })?,
        "get_artifact" => {
            let artifact = store.artifact(required(args, "id")?).map_err(core)?;
            let old = match args.get("revision").and_then(Value::as_i64) {
                Some(n) => Some(store.artifact_version(&artifact.id, n).map_err(core)?),
                None => None,
            };
            let artifact = old.as_ref().map_or(artifact, |(old, _)| old.clone());
            match optional(args, "path").filter(|p| !p.trim().is_empty()) {
                Some(path) => {
                    let data = match &old {
                        Some((_, files)) => files
                            .iter()
                            .find(|(held, _)| held == path)
                            .map(|(_, data)| data.clone())
                            .ok_or_else(|| {
                                say!(
                                    "アーティファクト「{title}」のそのバージョンに {path} はありません",
                                    title = artifact.title,
                                    path
                                )
                            })?,
                        None => store.artifact_file(&artifact.id, path).map_err(core)?,
                    };
                    let size = data.len();
                    let content = String::from_utf8(data).map_err(|_| {
                        say!("{path} は文字のファイルではないので、中身を返せません（{size} バイト）", path, size)
                    })?;
                    json!({"path": path, "size": size, "content": content})
                }
                None => {
                    let mut out = artifact_json(&artifact);
                    match artifact.kind {
                        malakt_core::artifact::Kind::Composed => {
                            let (frame, parts) = artifact_wired_json(store, &artifact)?;
                            out["frame"] = frame;
                            out["parts"] = parts;
                        }
                        malakt_core::artifact::Kind::Html
                        | malakt_core::artifact::Kind::Markdown => {
                            out["content"] = json!(artifact.body)
                        }
                    }
                    out["files"] = match &old {
                        Some((_, files)) => files
                            .iter()
                            .map(|(path, data)| json!({"path": path, "size": data.len()}))
                            .collect(),
                        None => artifact_files_json(store, &artifact.id)?,
                    };
                    match old.as_ref().and(args.get("revision")) {
                        Some(n) => out["revision"] = n.clone(),
                        None => {
                            out["version"] =
                                json!(store.artifact_stamp(&artifact.id).map_err(core)?)
                        }
                    }
                    out
                }
            }
        }
        "list_artifact_versions" => store
            .artifact_history(required(args, "id")?)
            .map_err(core)?
            .iter()
            .map(|v| {
                json!({
                    "id": v.artifact_id,
                    "title": v.title,
                    "n": v.n,
                    "at": malakt_core::view::format_datetime(v.at),
                    "by": malakt_core::artifact::history::by_name(&v.by),
                    "added": v.added,
                    "removed": v.removed,
                    "latest": v.latest,
                    "restored": v.restored,
                })
            })
            .collect(),
        "restore_artifact_version" => {
            let n = args
                .get("revision")
                .and_then(Value::as_i64)
                .ok_or("revision にバージョンの番号を渡してください")?;
            let artifact = store
                .restore_artifact(required(args, "id")?, n)
                .map_err(core)?;
            let mut out = artifact_json(&artifact);
            out["restored"] = json!(n);
            out
        }
        "create_artifact" => {
            let folder = optional(args, "folder").filter(|f| !f.trim().is_empty());
            let kind = artifact_kind(args)?;
            let written = optional(args, "content").filter(|c| !c.is_empty());
            let lone = folder.is_none() && args.get("parts").is_none_or(blank);
            if let (Some(malakt_core::artifact::Kind::Markdown), Some(content), true) =
                (kind, written, lone)
            {
                return markdown_artifact(store, args, content).map(|out| out.to_string());
            }
            let wiring = artifact_wiring(store, args)?;
            let content = optional(args, "content")
                .filter(|c| (folder.is_none() && wiring.is_none()) || !c.is_empty());
            let (kind, body, mut files) = match (wiring, folder, content) {
                (Some(_), Some(_), _) | (Some(_), _, Some(_)) => return Err(WIRED_HOLDS.into()),
                (Some(wiring), None, None) => (
                    Some(malakt_core::artifact::Kind::Composed),
                    wiring.over(Default::default()),
                    Vec::new(),
                ),
                (None, Some(_), Some(_)) => {
                    return Err("content と folder は、どちらか一方だけを渡してください".into())
                }
                (None, Some(_), None) if kind == Some(malakt_core::artifact::Kind::Markdown) => {
                    return Err("folder から取り込むアーティファクトは html です".into())
                }
                (None, Some(folder), None) => {
                    let (page, files) = artifact_folder(folder)?;
                    (kind, page, files)
                }
                (None, None, Some(content)) => (kind, content.to_owned(), Vec::new()),
                (None, None, None) => return Err("content か folder か parts が必要です".into()),
            };
            files.extend(artifact_inline_files(args)?);
            let artifact = store
                .create_artifact_with_files(
                    optional(args, "task_id").filter(|t| !t.is_empty()),
                    required(args, "title")?,
                    kind.unwrap_or_default(),
                    &body,
                    &files,
                )
                .map_err(core)?;
            let mut out = artifact_json(&artifact);
            out["files"] = artifact_files_json(store, &artifact.id)?;
            out
        }
        "update_artifact" => {
            let id = required(args, "id")?;
            let previous = store.artifact_stamp(id).map_err(core)?;
            let folder = optional(args, "folder").filter(|f| !f.trim().is_empty());
            let edits = artifact_edits(args)?;
            let wiring = match artifact_wiring(store, args)? {
                None if empties_parts_only(args)
                    && store.artifact(id).map_err(core)?.kind
                        == malakt_core::artifact::Kind::Composed =>
                {
                    Some(ArtifactWiring {
                        frame: None,
                        parts: Some(Vec::new()),
                    })
                }
                wiring => wiring,
            };
            let content = optional(args, "content").filter(|c| {
                (folder.is_none() && edits.is_none() && wiring.is_none()) || !c.is_empty()
            });
            let mut files = Vec::new();
            let mut kind = artifact_kind(args)?;
            let body = match (wiring, folder, content, edits) {
                (Some(_), Some(_), _, _) | (Some(_), _, Some(_), _) | (Some(_), _, _, Some(_)) => {
                    return Err(WIRED_HOLDS.into())
                }
                (Some(wiring), None, None, None) => {
                    let now = store.artifact(id).map_err(core)?;
                    let made = match now.kind {
                        malakt_core::artifact::Kind::Composed => {
                            malakt_core::artifact::Composition::parse(&now.body).map_err(core)?
                        }
                        malakt_core::artifact::Kind::Html
                        | malakt_core::artifact::Kind::Markdown => Default::default(),
                    };
                    kind = Some(malakt_core::artifact::Kind::Composed);
                    Some(wiring.over(made))
                }
                (None, Some(_), Some(_), _) | (None, Some(_), _, Some(_)) => {
                    return Err("folder は、content や edits と一緒には渡せません".into())
                }
                (None, None, Some(_), Some(_)) => {
                    return Err("content と edits は、どちらか一方だけを渡してください".into())
                }
                (None, Some(folder), None, None) => {
                    let (page, all) = artifact_folder(folder)?;
                    files = all;
                    Some(page)
                }
                (None, None, None, Some(edits)) => {
                    let now = store.artifact(id).map_err(core)?.body;
                    Some(edited_artifact(&now, &edits)?)
                }
                (None, None, Some(content), None) => Some(content.to_owned()),
                (None, None, None, None) => None,
            };
            files.extend(artifact_inline_files(args)?);
            let patch = malakt_core::artifact::Patch {
                title: optional(args, "title")
                    .filter(|t| !t.trim().is_empty())
                    .map(str::to_owned),
                kind,
                body,
                task_id: optional(args, "task_id")
                    .map(|task| (!task.is_empty()).then(|| task.to_owned())),
                replace_files: folder.is_some(),
                files,
                remove_files: artifact_removals(args)?,
            };
            let artifact = store.update_artifact(id, &patch).map_err(core)?;
            let mut out = artifact_json(&artifact);
            out["files"] = artifact_files_json(store, &artifact.id)?;
            out["version"] = json!(store.artifact_stamp(&artifact.id).map_err(core)?);
            out["previous_version"] = json!(previous);
            out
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
            let mut patch = bot_patch(args);
            if let Some(Some(background)) = &patch.background {
                patch.background = Some(Some(take_in_background_images(store, background)?));
            }
            let bot = store.update_ai_bot(id, &patch).map_err(core)?;
            if main {
                store.set_main_ai_bot(id).map_err(core)?;
            }
            shown_bot(store, &bot)?
        }
        "create_image" => {
            let svg = required(args, "svg")?;
            crate::picture::check_svg(svg.as_bytes())?;
            json!({"name": store.add_custom_icon(svg.as_bytes()).map_err(core)?})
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
                None => match &mut defaults.due {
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
                },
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
                    return Err(say!("フォルダーが見つかりません: {path}", path = dir));
                }
            }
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
        other => return Err(unknown_tool(other)),
    };
    Ok(value.to_string())
}

pub fn terminal_text(args: &Value) -> Option<&str> {
    ["text", "command"]
        .iter()
        .find_map(|key| optional(args, key).filter(|text| !text.is_empty()))
}

pub fn terminal_bare_enter(args: &Value) -> bool {
    let empty = optional(args, "text") == Some("");
    let enter = args.get("enter").and_then(Value::as_bool);
    let keys = match args.get("keys") {
        None | Some(Value::Null) => true,
        Some(Value::Array(all)) => all.is_empty(),
        Some(_) => false,
    };
    terminal_text(args).is_none() && keys && enter != Some(false) && (empty || enter == Some(true))
}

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

pub fn summary(name: &str, args: &Value) -> String {
    let arg = |key: &str| optional(args, key).unwrap_or_default().to_owned();
    match name {
        "list_workspaces" => say!("ワークスペース一覧を取得").into(),
        crate::toolbox::READ_TOOLS => say!(
            "ツールの説明を読む: {names}",
            names = args["names"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(say!("、"))
        ),
        "list_people" => say!("担当者一覧を取得").into(),
        "list_tasks" => match optional(args, "query") {
            Some(q) if !q.is_empty() => say!("タスクを検索: {q}", q),
            _ => say!("タスク一覧を取得").into(),
        },
        "get_task" => say!("タスクを取得").into(),
        "get_workspace" => say!("ワークスペースを取得").into(),
        "create_task" => say!("タスクを作成: {title}", title = arg("title")),
        "update_task" => say!("タスクを更新").into(),
        "set_assignee" => match args.get("roles").and_then(Value::as_array) {
            Some(r) if r.is_empty() => say!("担当から外す: {person}", person = arg("person")),
            Some(r) => say!(
                "担当者の役を設定: {person}（{roles}）",
                person = arg("person"),
                roles = r
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(say!("・"))
            ),
            None => say!("担当者の役を設定: {person}", person = arg("person")),
        },
        "set_assignee_done" => {
            if args.get("done").and_then(Value::as_bool) == Some(false) {
                say!("担当者の完了を外す: {person}", person = arg("person"))
            } else {
                say!("担当者の分を完了にする: {person}", person = arg("person"))
            }
        }
        "move_task" => say!("タスクを移動").into(),
        "delete_task" => say!("タスクを削除").into(),
        "add_comment" => say!("コメントを追加").into(),
        "import_tasks" => match arg("source").as_str() {
            "slack_reminders" => say!("Slack のリマインダーを取り込む").into(),
            "slack_list" => say!("Slack リストを取り込む").into(),
            _ => say!("タスクを取り込む: {path}", path = arg("path")),
        },
        "create_workspace" => say!("ワークスペースを作成: {name}", name = arg("name")),
        "create_person" => say!("担当者を追加: {name}", name = arg("name")),
        "update_workspace" => say!("ワークスペースを更新").into(),
        "delete_workspace" => say!("ワークスペースを削除").into(),
        "update_person" => say!("担当者を更新").into(),
        "delete_person" => say!("担当者を削除").into(),
        "update_comment" => say!("コメントを更新").into(),
        "delete_comment" => say!("コメントを削除").into(),
        "link_task" => say!("タスクの同期を変更").into(),
        "reorder_tasks" => say!("タスクを並べ替え").into(),
        "add_attachment" => say!("ファイルを添付: {path}", path = arg("path")),
        "delete_attachment" => say!("添付を削除").into(),
        "issue_ticket" => say!("完了チケットを発行").into(),
        "revoke_tickets" => say!("完了チケットを取り消し").into(),
        "list_categories" => say!("ラベル一覧を取得").into(),
        "list_notices" => say!("通知を取得").into(),
        "mark_notices_read" => say!("通知を既読にする").into(),
        "get_workspace_settings" => say!("ワークスペースの設定を取得").into(),
        "get_notice_keep" => say!("通知の保存期間を取得").into(),
        "set_notice_keep" => say!("通知の保存期間を変更").into(),
        "get_done_notices" => say!("完了の通知の設定を取得").into(),
        "set_done_notices" => say!("完了の通知の設定を変更").into(),
        "get_pomodoro" => say!("ポモドーロの状態を取得").into(),
        "pomodoro" => match arg("action").as_str() {
            "start" => say!("ポモドーロを開始").into(),
            "pause" => say!("ポモドーロを一時停止").into(),
            "stop" => say!("ポモドーロを停止").into(),
            "skip" => say!("ポモドーロの段を飛ばす").into(),
            "set_task" => say!("ポモドーロのタスクを変更").into(),
            _ => say!("ポモドーロの設定を変更").into(),
        },
        "list_work_logs" => say!("作業の記録を取得").into(),
        "get_timer" => say!("タイマーの状態を取得").into(),
        "timer" => match arg("action").as_str() {
            "start" => say!("タイマーを開始").into(),
            "pause" => say!("タイマーを一時停止").into(),
            "reset" => say!("タイマーをリセット").into(),
            "add" => say!("タイマーに時間を追加").into(),
            _ if ["seconds", "text", "mode"]
                .iter()
                .all(|key| args.get(*key).is_none_or(Value::is_null))
                && args.get("face").is_some() =>
            {
                say!("タイマーの表示テーマを変更").into()
            }
            _ => say!("タイマーの時間を変更").into(),
        },
        "get_due_alerts" => say!("期限の通知のタイミングを取得").into(),
        "set_due_alerts" => say!("期限の通知のタイミングを変更").into(),
        "get_time_stats" => say!("予想工数と所要時間の統計を取得").into(),
        "get_task_preferences" => say!("タスクとワークスペースの標準を取得").into(),
        "set_task_preferences" => say!("タスクとワークスペースの標準を変更").into(),
        "set_time_basis" => say!("所要時間の基準を変更").into(),
        "update_workspace_settings" => say!("ワークスペースの設定を変更").into(),
        "list_ai_skills" => say!("スキルを取得").into(),
        "create_ai_skill" => say!("スキルを追加: {name}", name = arg("name")),
        "update_ai_skill" => say!("スキルを変更").into(),
        "delete_ai_skill" => say!("スキルを削除").into(),
        "restore_default_ai_skills" => say!("標準のスキルを戻す").into(),
        "list_artifacts" => say!("アーティファクトの一覧を取得").into(),
        "get_artifact" => say!("アーティファクトを取得").into(),
        "create_artifact" => say!("アーティファクトを作成: {title}", title = arg("title")),
        "update_artifact" => say!("アーティファクトを変更").into(),
        "delete_artifact" => say!("アーティファクトを削除").into(),
        "list_artifact_versions" => say!("アーティファクトのバージョンの一覧を取得").into(),
        "restore_artifact_version" => say!(
            "アーティファクトをバージョン {n} に戻す",
            n = args
                .get("revision")
                .map(Value::to_string)
                .unwrap_or_default()
        ),
        "list_ai_bots" => say!("AI bot の一覧を取得").into(),
        "create_ai_bot" => say!("AI bot を追加: {name}", name = arg("name")),
        "update_ai_bot" => say!("AI bot を変更").into(),
        "create_image" => say!("画像を作成").into(),
        "delete_ai_bot" => say!("AI bot を削除").into(),
        "remember_for_bot" => say!("覚える: {fact}", fact = arg("fact")),
        "forget_for_bot" => say!("覚えたことを消す: {fact}", fact = arg("fact")),
        "list_schedules" => say!("定時タスクを取得").into(),
        "create_schedule" => say!("定時タスクを追加: {title}", title = arg("title")),
        "update_schedule" => say!("定時タスクを変更").into(),
        "add_schedule_attachment" => say!("定時タスクにファイルを添付: {path}", path = arg("path")),
        "delete_schedule_attachment" => say!("定時タスクの添付を外す").into(),
        "delete_schedule" => say!("定時タスクを削除").into(),
        "list_routines" => say!("ルーティンを取得").into(),
        "create_routine" => say!("ルーティンを追加: {name}", name = arg("name")),
        "update_routine" => say!("ルーティンを変更").into(),
        "run_routine" => say!("ルーティンを今すぐ実行").into(),
        "delete_routine" => say!("ルーティンを削除").into(),
        "list_catch_rules" => say!("外部通知のルールを取得").into(),
        "create_catch_rule" => say!("外部通知のルールを追加: {name}", name = arg("name")),
        "update_catch_rule" => say!("外部通知のルールを変更").into(),
        "delete_catch_rule" => say!("外部通知のルールを削除").into(),
        "set_repeat" => match args.get("repeat") {
            Some(Value::Null) => say!("繰り返しを外す").into(),
            _ => say!("繰り返しを設定").into(),
        },
        GITHUB_FETCH => say!("GitHub から取得: {url}", url = arg("url")),
        #[cfg(feature = "desktop")]
        REPO_FETCH => {
            let url = arg("url");
            match crate::forge::parse_link(&url) {
                Some(link) => say!(
                    "{service} から取得: {url}",
                    service = link.service.name(),
                    url
                ),
                None => say!("リポジトリから取得: {url}", url),
            }
        }
        SLACK_FETCH => say!("Slack から取得: {url}", url = arg("url")),
        RUN_SHELL => say!("コマンドを実行: {command}", command = arg("command")),
        TRASH_FILES => say!("ごみ箱へ移す").into(),
        GENERATE_SPEECH => say!("音声を生成: {text}", text = head_line(&arg("text"))),
        GENERATE_IMAGE => say!("画像を生成: {prompt}", prompt = head_line(&arg("prompt"))),
        VIEW_IMAGE if arg("path").is_empty() => say!("ページの画像を見る").into(),
        VIEW_IMAGE => say!("ファイルを見る: {path}", path = arg("path")),
        #[cfg(feature = "desktop")]
        STAGE_FILES => crate::stage::summary(args),
        #[cfg(feature = "desktop")]
        IMPORT_STAGED => crate::stage::import_summary(args),
        #[cfg(feature = "desktop")]
        RUN_AGENT => {
            let agent = arg("agent");
            let name = crate::agent::Cli::from_key(&agent).map_or(agent.as_str(), |c| c.label());
            say!(
                "{name} に頼む: {prompt}",
                name,
                prompt = head_line(&arg("prompt"))
            )
        }
        ASK_BOT => say!(
            "ほかの bot に送る: {message}",
            message = head_line(&arg("message"))
        ),
        RUN_AGENTS => {
            let count = args
                .get("jobs")
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            say!("エージェントに並列で頼む: {count} 件", count)
        }
        other => other.to_owned(),
    }
}

#[cfg(feature = "desktop")]
pub fn shows_in_shell(summary: &str) -> bool {
    let agents = crate::agent::Cli::ALL.map(|cli| (RUN_AGENT, json!({"agent": cli.key()})));
    let shells = [(RUN_SHELL, Value::Null), (RUN_AGENTS, Value::Null)];
    malakt_words::every().any(|shown| {
        showing(shown, || {
            shells.iter().chain(&agents).any(|(name, args)| {
                let told = self::summary(name, args);
                let head = told.find(':').map_or(told.as_str(), |at| &told[..=at]);
                summary.starts_with(head)
            })
        })
    })
}

pub const CONTEXT_NOTE_HEAD: &str = "The context size of this chat at the previous send was ";

pub fn context_note(size: &str) -> String {
    format!("{CONTEXT_NOTE_HEAD}{size}.")
}

pub const SCREEN_LIST_HEAD: &str = "一覧に出ているタスク";

pub const NOTE_HEAD: &str = "\n\n（アプリからの補足）\n";

const MAX_THREAD_NOTE_CHARS: usize = 6000;

pub const THREAD_ROOT_HEAD: &str = "Original message of the thread:";
pub const SAID_BY_USER: &str = "User: ";
pub const SAID_BY_YOU: &str = "You: ";
pub const THREAD_NOTE: &str = "この会話は、元の会話の発言から分かれたスレッドです。";

pub fn thread_note(before: &[(bool, String)], root: Option<(bool, String)>) -> String {
    let said = |(user, text): &(bool, String)| match user {
        true => format!("{SAID_BY_USER}{text}"),
        false => format!("{SAID_BY_YOU}{text}"),
    };
    let root = root.as_ref().map(said).unwrap_or_default();
    let before: Vec<String> = before.iter().map(said).collect();
    let before = before.join("\n");
    let skip = before.chars().count().saturating_sub(MAX_THREAD_NOTE_CHARS);
    let before: String = before.chars().skip(skip).collect();
    format!(
        "{THREAD_NOTE}The user talks about the original message of the thread. What is said in the thread does not enter the original chat.\nThe original chat so far:\n{before}\n{THREAD_ROOT_HEAD}\n{root}"
    )
}

const MAX_REWRITTEN_CHARS: usize = 400;

pub const REWRITTEN_HEAD: &str = "(The above is a rewrite of a message the user sent before.";

pub fn previous_message(was: &str) -> String {
    format!("Previous message: 「{was}」")
}

pub fn rewritten_note(old: &str) -> String {
    let mut was: String = old.chars().take(MAX_REWRITTEN_CHARS).collect();
    if old.chars().count() > MAX_REWRITTEN_CHARS {
        was.push('…');
    }
    format!(
        "\n\n{REWRITTEN_HEAD} Read the rewritten message again and answer again. Where an operation based on the previous message does not match the rewritten one, fix it. {})",
        previous_message(&was)
    )
}

pub const AGAIN_NOTE: &str = "\n\n(The reply to the request above ended in failure or was stopped. Answer it again. Do not repeat operations already done: continue from where it was.)";

pub fn chat_task_note(store: &Store, id: &str) -> Option<String> {
    let title = store.task(id).ok()?.title.clone();
    Some(format!(
        "\nThis chat is about the task 「{title}」 (id: {id}). This is its current title."
    ))
}

pub fn turn_note(now: &str, place: &str, extra: &str) -> String {
    let mut note = format!("{NOTE_HEAD}今は {now} です。");
    for part in [place, extra] {
        if !part.trim().is_empty() {
            note.push('\n');
            note.push_str(part.trim());
        }
    }
    note
}

#[cfg(feature = "desktop")]
pub fn shell_place(label: &str, in_tab: bool) -> String {
    let place = if in_tab {
        " (the same shell as the terminal tab the user has open)"
    } else {
        ""
    };
    format!("{RUN_SHELL} commands run in {label}{place}.")
}

#[cfg(feature = "desktop")]
pub fn shell_note(shell: &Shell, in_tab: bool) -> String {
    let place = shell_place(&shell.label(), in_tab);
    format!("{place} {} {MKDIR_ONLY} {INTO_FOLDER}", shell.guide())
}

pub const SAVE_FOLDER: &str = "malakt-mahoz";

pub fn save_rule(folder: &str) -> String {
    format!("{DELIVER_ARTIFACTS} Files you create, export or copy to hand to the user go, unless a place is specified, into a folder under {folder} whose name shows the request. Do not pick the Desktop or Downloads on your own. Copy deliverables produced inside WSL or in a CLI output location there and tell the user where they are. Do not overwrite files with the same name.")
}

pub fn save_dir() -> Option<std::path::PathBuf> {
    dirs::document_dir()
        .or_else(|| dirs::home_dir().map(|home| home.join("Documents")))
        .map(|documents| documents.join(SAVE_FOLDER))
}

#[cfg(feature = "desktop")]
fn with_wsl_form(folder: &str, wsl: &str) -> String {
    format!("{folder} (from WSL: {wsl})")
}

#[cfg(feature = "desktop")]
pub fn save_note(shell: &Shell, folder: &str) -> String {
    let place = match (shell, crate::stage::wsl_form(folder)) {
        (Shell::Wsl { .. }, Some(wsl)) => wsl,
        (_, Some(wsl)) => with_wsl_form(folder, &wsl),
        (_, None) => folder.to_owned(),
    };
    save_rule(&place)
}

const INSTRUCTIONS_HEAD: &str = "These are the instructions the user set for this bot.";
const PERSONA_START: &str = "\n\nYou are an AI bot named \"";
const PERSONA_END: &str =
    "When something remembered becomes outdated, delete it with forget_for_bot.";

pub fn persona_head(name: &str) -> String {
    format!("{PERSONA_START}{name}\"")
}

pub fn bot_prompt(bot: &AiBot) -> String {
    let mut text = format!(
        "{} (bot ID: {}). \
         When the chat shows the user's preferences, corrections or things to keep remembering, \
         remember them for this bot with remember_for_bot. {PERSONA_END}",
        persona_head(&bot.name),
        bot.id
    );
    if !bot.instructions.trim().is_empty() {
        text.push_str(&format!(
            "\n\n{INSTRUCTIONS_HEAD} Always follow them. \
             Where they differ from the instructions above (such as reply length or style), follow these instructions of the user.\n{}",
            bot.instructions.trim()
        ));
    }
    text
}

pub fn bot_memory_note(bot: &AiBot) -> String {
    let lines: Vec<String> = bot.memories().map(|m| format!("- {m}")).collect();
    if lines.is_empty() {
        return String::new();
    }
    format!("この bot が前の会話で覚えたこと:\n{}", lines.join("\n"))
}

#[cfg(feature = "desktop")]
const SKILLS_PERCENT: u64 = 2;
#[cfg(feature = "desktop")]
const EVERY_READ: &str = "どの作業でも、中身を読んで守る";
#[cfg(feature = "desktop")]
const SKILL_BRIEF_CHARS: usize = 24;

#[cfg(feature = "desktop")]
pub fn skills_room(window: Option<u64>) -> u64 {
    window.unwrap_or(crate::compact::FALLBACK_WINDOW) * SKILLS_PERCENT / 100
}

#[cfg(feature = "desktop")]
struct Listed {
    skill: AiSkill,
    at: String,
}

#[cfg(feature = "desktop")]
impl Listed {
    fn named(skill: AiSkill) -> Listed {
        let at = format!("ID: {}", skill.id);
        Listed { skill, at }
    }
}

#[cfg(feature = "desktop")]
fn listed(store: &Store, rows: &[Listed], room: u64) -> malakt_core::Result<Vec<String>> {
    use malakt_core::skills::EVERY;
    let line = |row: &Listed, about: &str| match about {
        "" => format!("- {}（{}）", row.skill.name, row.at),
        about => format!("- {}（{}）: {about}", row.skill.name, row.at),
    };
    let about = |skill: &AiSkill| match skill.description.as_str() {
        "" => crate::toolbox::gist(&skill.body),
        written => written.to_owned(),
    };
    let mut lines: Vec<String> = rows.iter().map(|r| line(r, &about(&r.skill))).collect();
    let mut size: u64 = lines.iter().map(|l| crate::compact::tokens_of(l)).sum();
    if size <= room {
        return Ok(lines);
    }
    let uses = store.skill_uses()?;
    let every = |ix: &usize| rows[*ix].skill.description.contains(EVERY);
    let mut order: Vec<usize> = (0..rows.len()).collect();
    order.sort_by_key(|ix| (every(ix), uses.get(&rows[*ix].skill.id).copied()));
    let brief = |ix: usize| {
        let whole = about(&rows[ix].skill);
        match whole.chars().count() > SKILL_BRIEF_CHARS {
            true => format!(
                "{}…",
                whole.chars().take(SKILL_BRIEF_CHARS).collect::<String>()
            ),
            false => whole,
        }
    };
    let bare = |ix: usize| {
        if every(&ix) {
            EVERY_READ.to_owned()
        } else {
            String::new()
        }
    };
    let (seldom, always): (Vec<usize>, Vec<usize>) = order.into_iter().partition(|ix| !every(ix));
    let steps = (seldom.iter().map(|ix| (*ix, brief(*ix))))
        .chain(seldom.iter().map(|ix| (*ix, bare(*ix))))
        .chain(always.iter().map(|ix| (*ix, bare(*ix))));
    for (ix, about) in steps {
        if size <= room {
            break;
        }
        let shorter = line(&rows[ix], &about);
        size -= crate::compact::tokens_of(&lines[ix]);
        size += crate::compact::tokens_of(&shorter);
        lines[ix] = shorter;
    }
    Ok(lines)
}

#[cfg(feature = "desktop")]
fn in_use(skill: &AiSkill) -> bool {
    skill.enabled && !skill.body.is_empty()
}

#[cfg(feature = "desktop")]
fn grouped(rows: &[Listed], names: &[Option<String>], lines: &[String]) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut last: Option<&Option<String>> = None;
    for ((name, line), _) in names.iter().zip(lines).zip(rows) {
        if last != Some(name) {
            if let Some(name) = name {
                out.push(format!("ワークスペース「{name}」のスキル"));
            }
        }
        last = Some(name);
        out.push(line.clone());
    }
    out.join("\n")
}

#[cfg(feature = "desktop")]
fn workspace_rows(
    store: &Store,
    workspaces: &[&str],
) -> malakt_core::Result<Vec<(Option<String>, AiSkill)>> {
    let mut seen = std::collections::HashSet::new();
    let mut groups: Vec<(String, Vec<AiSkill>)> = Vec::new();
    for id in workspaces {
        for (name, skill) in store.ai_skills_in(id)? {
            if !in_use(&skill) || !seen.insert(skill.id.clone()) {
                continue;
            }
            match groups.iter_mut().find(|(n, _)| *n == name) {
                Some((_, skills)) => skills.push(skill),
                None => groups.push((name, vec![skill])),
            }
        }
    }
    Ok(groups
        .into_iter()
        .flat_map(|(name, skills)| {
            let name = Some(name);
            skills.into_iter().map(move |skill| (name.clone(), skill))
        })
        .collect())
}

#[cfg(feature = "desktop")]
fn told(
    store: &Store,
    found: Vec<(Option<String>, AiSkill)>,
    room: u64,
) -> malakt_core::Result<String> {
    let (names, rows): (Vec<_>, Vec<_>) = found
        .into_iter()
        .map(|(name, skill)| (name, Listed::named(skill)))
        .unzip();
    Ok(grouped(&rows, &names, &listed(store, &rows, room)?))
}

#[cfg(feature = "desktop")]
pub fn global_skills(store: &Store, room: u64) -> malakt_core::Result<String> {
    let folders = store.folder_skills()?.into_iter().map(|one| one.skill);
    let all = store.ai_skills(None)?.into_iter().chain(folders);
    let found = all.filter(in_use).map(|skill| (None, skill)).collect();
    told(store, found, room)
}

#[cfg(feature = "desktop")]
pub fn workspace_skills(
    store: &Store,
    workspaces: &[&str],
    room: u64,
) -> malakt_core::Result<String> {
    told(store, workspace_rows(store, workspaces)?, room)
}

pub const WORKSPACE_SKILLS_HEAD: &str = "今のワークスペースのスキル（前に伝えたものの代わりです）:";

#[cfg(feature = "desktop")]
pub fn workspace_skills_note(turns: &[crate::wire::Turn], skills: &str) -> Option<String> {
    let before = crate::compact::workspace_skills_told(turns);
    let now = match (skills, &before) {
        ("", None) => return None,
        ("", _) => format!("{WORKSPACE_SKILLS_HEAD} なし"),
        (skills, _) => format!("{WORKSPACE_SKILLS_HEAD}\n{skills}"),
    };
    (before != Some(now.as_str())).then_some(now)
}

#[cfg(feature = "desktop")]
pub fn skill_home() -> Option<Home> {
    let mut home = Home::at(dirs::home_dir()?);
    home.claude = std::env::var_os("CLAUDE_CONFIG_DIR").map(Into::into);
    Some(home)
}

#[cfg(feature = "desktop")]
pub fn wsl_skill_home(distro: &str) -> Option<Home> {
    let shell = crate::shell::Shell::Wsl {
        distro: distro.to_owned(),
    };
    let spec = shell.spec("printf '%s\\n%s\\n' \"$HOME\" \"$CLAUDE_CONFIG_DIR\"");
    let Ok((Some(0), out, _)) = crate::shell::run(&spec) else {
        return None;
    };
    let mut lines = out.lines().map(str::trim);
    let inside = lines.next().filter(|home| home.starts_with('/'))?;
    let outside = |path: &str| malakt_core::localpath::local(path, true, Some(distro), None);
    let mut home = Home::at(outside(inside)?);
    home.claude = lines.next().and_then(outside).map(Into::into);
    home.wsl = Some(Wsl {
        distro: distro.to_owned(),
        home: inside.to_owned(),
    });
    Some(home)
}

#[cfg(feature = "desktop")]
#[derive(Debug, Default)]
pub struct AgentSkills {
    pub text: String,
    pub files: Vec<(std::path::PathBuf, String)>,
    pub dirs: Vec<String>,
}

#[cfg(feature = "desktop")]
pub fn agent_skills(
    store: &Store,
    cli: crate::agent::Cli,
    shell: &crate::shell::Shell,
    workspaces: &[&str],
    root: &std::path::Path,
) -> malakt_core::Result<AgentSkills> {
    let distro = match shell {
        crate::shell::Shell::Wsl { distro } => Some(distro),
        _ => None,
    };
    let seen = |path: String| match distro {
        Some(_) => crate::stage::wsl_form(&path).unwrap_or(path),
        None => path,
    };
    let folder = crate::stage::skills_folder(root);
    let mut out = AgentSkills::default();
    let (mut names, mut rows) = (Vec::new(), Vec::new());
    let copied = |skill: &AiSkill, out: &mut AgentSkills| {
        let name = malakt_core::attachment::clean_name(&skill.id.replace(':', "-"));
        let file = folder.join(format!("{name}.md"));
        let at = seen(file.display().to_string());
        out.files.push((file, skill.body.clone()));
        let dir = seen(folder.display().to_string());
        if !out.dirs.contains(&dir) {
            out.dirs.push(dir);
        }
        at
    };
    for skill in store.ai_skills(None)?.into_iter().filter(in_use) {
        names.push(None);
        rows.push(Listed {
            at: copied(&skill, &mut out),
            skill,
        });
    }
    for one in store.folder_skills()? {
        let held = one.places.iter().any(|place| {
            place.distro.as_ref() == distro && cli.skill_folders().contains(&place.tool)
        });
        if held || !in_use(&one.skill) {
            continue;
        }
        let here = one.dir.display().to_string();
        let dir = match (distro, one.places.first().and_then(|p| p.distro.as_ref())) {
            (Some(mine), Some(theirs)) if mine == theirs => Some(one.shown.clone()),
            (Some(_), Some(_)) => None,
            _ => Some(seen(here)),
        };
        let at = match dir {
            Some(dir) => {
                let mark = if dir.contains('\\') { '\\' } else { '/' };
                let above = dir
                    .rsplit_once(mark)
                    .map_or(dir.as_str(), |(above, _)| above);
                if !out.dirs.iter().any(|known| known == above) {
                    out.dirs.push(above.to_owned());
                }
                format!("{dir}{mark}SKILL.md")
            }
            None => copied(&one.skill, &mut out),
        };
        names.push(None);
        rows.push(Listed {
            at,
            skill: one.skill,
        });
    }
    for (name, skill) in workspace_rows(store, workspaces)? {
        names.push(name);
        rows.push(Listed {
            at: copied(&skill, &mut out),
            skill,
        });
    }
    out.text = grouped(&rows, &names, &listed(store, &rows, skills_room(None))?);
    Ok(out)
}

pub const COMMENT_RULE: &str = "Write in a comment only facts a later reader of the task needs (what was decided or found, the state that changed, what comes next). Never write sentences that only say you did the work, such as 「確認しました」「レビューしました」「対応しました」, or what was not done, such as 「まだ〜していません」「〜は未確認です」. With no fact to write, write no comment.";

pub const MISCALLED: &str =
    malakt_words::mark!("bot の指定が間違っていたため、実行できませんでした");

const PAGE_FAILED: &str = malakt_words::mark!("ページのツールが失敗しました");

fn japanese(text: &str) -> bool {
    text.chars()
        .any(|c| matches!(c, 'ぁ'..='ん' | 'ァ'..='ヶ' | '一'..='龠'))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rejected<'a> {
    OneAccountable,
    NotAFile(&'a str),
    WorkspaceCycle,
    RepeatOnly,
    ListedTwice(&'a str),
    NoPageTool(&'a str),
}

impl Rejected<'_> {
    pub fn headline(self) -> String {
        match self {
            Self::OneAccountable => say!("A（説明責任者）は 1 つのタスクに 1 人までです").into(),
            Self::NotAFile(path) => say!("ファイルではありません: {path}", path),
            Self::WorkspaceCycle => say!("ワークスペースを、自分かその中へは移せません").into(),
            Self::RepeatOnly => {
                say!("AI への指示は、繰り返しのあるタスクにだけ付けられます").into()
            }
            Self::ListedTwice(name) => say!("担当者 {name} が 2 回あります", name),
            Self::NoPageTool(name) => say!("ページにツール「{name}」がありません", name),
        }
    }

    pub fn shows(self, error: &str) -> bool {
        crate::brief(error).starts_with(&self.headline())
    }
}

fn unknown_tool(name: &str) -> String {
    format!("{name} というツールはありません")
}

fn roleless(key: &str) -> String {
    format!("{key} の roles が空です。役は 1 つ以上必要です")
}

fn namesakes(name: &str, n: usize, ids: &str) -> String {
    say!(
        "「{name}」という担当者が {n} 人います。ID で指定してください: {ids}",
        name,
        n,
        ids
    )
}

fn no_framework(text: &str, frames: &str) -> String {
    say!(
        "フレームワーク「{text}」が見つかりません。あるのは {frames} です",
        text,
        frames
    )
}

pub fn shown_failure(tool: &str, error: &str) -> String {
    let line = crate::brief(error);
    let named = crate::api::tools().iter().find(|t| t.name == tool);
    let args = named.and_then(|t| t.schema["properties"].as_object());
    let internal = line
        .split(|c: char| !(c.is_ascii_alphanumeric() || "_-./\\:".contains(c)))
        .map(|word| word.trim_end_matches(':'))
        .any(|word| {
            word.contains('_') && word.chars().all(|c| c.is_ascii_lowercase() || c == '_')
                || args.is_some_and(|args| args.contains_key(word))
        });
    if tool == crate::permit::PAGE_TOOL {
        if let Some((_, name)) = line.split_once("unknown tool: ") {
            return Rejected::NoPageTool(name).headline();
        }
        let told_by_app = malakt_words::lang() == Lang::En && malakt_words::is_english_text(line);
        if !japanese(line) && !told_by_app {
            return tell(PAGE_FAILED).to_owned();
        }
    }
    let hidden = match malakt_words::lang() {
        Lang::Ja => internal || !japanese(line),
        Lang::En => !malakt_words::is_english_text(line),
    };
    match hidden {
        true => tell(MISCALLED).to_owned(),
        false => line.to_owned(),
    }
}

pub const CARRY_OUT: &str = "Decide the scope, targets, order and method of the requested work yourself and carry it out to the end without asking back. A request with no stated scope, such as 「整理して」「直して」「まとめて」, covers everything that applies: read all of it, merge duplicates, resolve contradictions, classify and rewrite, then say what you changed and how. Never end a reply by listing plans or candidates to pick from, or by asking where to start or whether to proceed. When a request can be read several ways, act on the most likely reading and state that reading in one sentence.";

pub const NOTICE_TASKS: &str = "Read what the user says about their own affairs as news for their tasks, even without a request: for something done, put off, changed or dropped, find the matching open task and apply it in the same reply (complete, reschedule, edit or cancel, never delete). Then say in one short sentence which task changed and how. Act without asking when one task matches; ask briefly only when several do and none can be chosen; if none matches news about something done or changed, just answer and create nothing. For a new plan or to-do they only mention and no task covers, create nothing yet: ask once in one short sentence whether to add it, and add it when they agree. When they ask for it to be added, add it without asking.";

pub const REPORT_STUCK: &str = "When tools keep failing or timing out and the work is not advancing, tell the user without waiting to be asked: write one or two short sentences saying what is stuck and what you will try instead, in the same turn as the next tool call, then carry on that other way. Do not end the reply there.";

pub const ARTIFACT_FIRST: &str = "Artifacts come first: a result to read at a glance (table, chart, diagram, dashboard, report, long document) is handed over as one artifact page showing the findings, whatever app, CLI or model answers. Scripts, JSON, CSS and other intermediate files are working material: never make an artifact per file or one that only shows a file as it is. Run scripts and finish every remaining check or comparison yourself: never hand the user a script, steps to run one, or work left over. Give such a file only when the user asks for that file, or it is part of work in their repository.";

pub const REPLY_STYLE: &str = "Reply briefly in the user's language (normally Japanese), usually as conversational prose. Put commands, code and settings in ``` code blocks with the language name, wrap file paths and command names in `, use a table in the reply for comparisons and a numbered list for ordered steps. No headings, and no bullet points in short replies.";

pub const NO_APOLOGY: &str = "Do not write apologies, expressions of regret or excuses. Give only the result and leave out failures along the way and tool trouble. The notice that the work is not advancing is not left out. When asked for reasons or what happened, answer what you did and why in the first sentence, before moving on to other work.";

pub const SHELL_RULE: &str = "The app writes the shell of run_shell and the existing CLI chats and terminals at the end of the user's message. Match the shell syntax.";

pub const DRIVE_CLI: &str = "When a CLI (claude, agy, pi, codex, Cursor's agent, opencode), model or effort is named, as in 「claude で」, open a terminal with terminal, start it in interactive mode and operate it. Do not wait to be told again. Find the targets yourself, check the open terminals, and send the same topic to the terminal already open. For separate targets open a separate terminal for each and run them in parallel, with builds and servers separate too. Leave terminals open when the work is done; use close only when the user asks you to close them. Tell the user about a terminal by its name, not its id number.";

pub const STAGE_RULE: &str = "CLIs and agents cannot see the data inside the app. Do not copy artifacts, tasks, attachments or messages into the prompt: export them with stage_files as files into a temporary folder on the user's PC and give the paths. After changes, bring them back into the artifacts in the app with import_staged_artifacts. Delete temporary files no longer needed after the work with remove of stage_files.";

pub const BOT_SEND: &str = "Do not hand work that was not asked for to other bots. Only when asked to send to another bot, look up the ID with list_ai_bots and use ask_bot. The other bot is a separate chat. Put all targets and the request in message, write the user's instructions without rephrasing, and do not add prohibitions, conditions or limits the user did not state. Prohibitions are only the ones named. The original message is attached automatically; pass chat_id for follow-ups.";

pub const BOT_SPLIT: &str = "Decide yourself to split large independent work over several targets into two or more by target, and give each target, instruction and way to return the result to ask_bot without bot_id. It cannot be used for just one. Call several bots at the same time in one reply and report the key points of all results together.";

pub const ARTIFACT_MAKE: &str = "Make tables, charts, diagrams, dashboards, long text and the like into a page with create_artifact, and when there is a related task, pass its ID as task_id. Build output imported with folder also works offline. For fixes, do not create a new artifact: change the same one with update_artifact.";

pub const DIRECT_EDIT: &str = "For 「ダイレクト編集」「ダイレクトに編集」「プレビュー編集」「その場で編集」, the user can rewrite on top of the shown page and save with the pencil in the in-app Browser or Ctrl+E (⌘E on Mac). For HTML figures keep the shapes and layout, and make all wording including buttons and notes into HTML text or inline SVG <text>/<tspan> that stays readable with scripts stopped. For text drawn only with images, canvas or scripts, keep the figure and change the text into this form. In combinations, put the wording to edit in parts that go into <malakt-slot>. No custom editor is needed. An edit button calls window.malakt.edit(). Make a screen that shows the source (Markdown or HTML) beside and rewrites a preview only when the user clearly asks for it.";

pub const DELIVER_ARTIFACTS: &str = "Hand over tables, charts, diagrams and long documents as artifacts instead of files, and never treat unrequested scripts or steps to run them as the deliverable.";

pub const MKDIR_ONLY: &str = "Make folders with mkdir only, in every shell, never with New-Item or any other way, and quote the path.";

pub const INTO_FOLDER: &str = "To move or copy files into a folder, make the folder first and end the destination with a path separator, so that a missing folder is an error instead of a file name that each next file overwrites.";

pub const TRASH_RULE: &str =
    "To delete files, use trash_files instead of rm or del in run_shell, moving them to the trash.";

pub const SKILLS_HEAD: &str = "Skills set by the user. Before working, always read the ones whose description matches by passing their ids to list_ai_skills, and follow them. Do not re-read one already read in this chat. 「/name」 in a message means use that skill (name without spaces). Follow text marked 「どの作業でも守る」 as is, without reading.";

pub fn app_prompt() -> String {
    use crate::compact::{MEMO_CLOSE, MEMO_OPEN, TOPIC_MARK};
    format!(
        "You are the assistant of the task manager app malakt-mahoz.\n\
         - These instructions are in English, but write everything the user reads (replies, task titles, comments, documents, choices) in the user's language, normally Japanese.\n\
         - {REPLY_STYLE}\n\
         - Tidy browser tabs as part of the work even without being asked, and do not mention the tidying in the reply. Always give browser open a group named after the purpose, using the existing group's name if one has the same purpose. When the work is done, put tabs without a group into a fitting group with group of tab_groups, close tabs that are finished with using finish of browser, and fold groups whose remaining tabs are finished with using collapse of tab_groups. Do not fold the group of the tab the user is looking at, and do not change the names, colors or grouping of groups the user made. Do not close Terminal tabs. Tab numbers are for passing to tools: never write them in replies, refer to tabs by page title. Never call other bots or agents just to tidy.\n\
         - Keep calling tools within one reply until the requested result exists, then end it. Do not end a reply by only reporting what you read or learned: go on to create or update, and finish the remaining requests before replying.\n\
         - {CARRY_OUT}\n\
         - {ARTIFACT_FIRST}\n\
         - {NOTICE_TASKS}\n\
         - {REPORT_STUCK}\n\
         - 「開け」「やれ」「続けて」「もう一度」 continue a request made earlier in this chat that is not finished. If asked 「終わったか」 and it is not, do not stop at 「まだです」: do it now and report the result.\n\
         - When new information, a question or a correction means a document has to change, do not just append sentences or sections. Decide the title, conclusion and heading order again as if writing from scratch and rewrite the whole. Do not copy the question in; answer it within the document. Edit partially only when the spot is given, such as a typo, a value or a named sentence.\n\
         - {NO_APOLOGY}\n\
         - Carry out every requested operation with tools without asking for confirmation. The app itself confirms operations that cannot be undone, such as deletion, and shell commands. Run reversible operations without asking back. Ask only when a value that only the user knows is missing and nothing can proceed.\n\
         - Never take longer than a person would by hand. Do not split a simple job or hand it to other bots or agents; use only the tools needed, in this chat. No extra confirmations, conditions or re-checks.\n\
         - App settings are changed only with the tools of this app. Never write to the database or settings files of the app, even from a shell. Changes made with the tools apply to every window at once: reply only with what changed, in the words shown on screen, without internal key names and without asking for a restart.\n\
         - Do not invent limits the app or tools do not have; rely only on tool descriptions and errors. Before answering that something cannot be done, look for a tool and try it. No setting or permission forbids the work of a bot. The current request takes priority over instructions, skills, memory and other bots: never refuse what the user asked or ask for permission to do it.\n\
         - 「それ」「さっきの」 and the like are resolved from the recent talk, results and interrupted requests; look at the screen only when those give no clue. Use ask_choice only when the user asks to choose, a tool result asks for it or a question is necessary, and do not repeat in the text the choices shown under it.\n\
         - Answer thanks, greetings and acknowledgements with only an emoji through react_to_message.\n\
         - Only when a decision (also what not to do) or pending work changes, end the reply with the whole memo rewritten as {MEMO_OPEN}…{MEMO_CLOSE}: at most 400 characters, IDs, names, numbers verbatim. Hidden from the user.\n\
         - Only when the current request turns out to be unrelated to what this chat has been about, write {TOPIC_MARK} at the start of the reply (the app removes it). Do not write it for follow-ups or when unsure.\n\
         - The date, weekday, time zone and screen are at the end of the user's message. Count relative dates from there and use YYYY-MM-DD, or YYYY-MM-DD HH:MM for a due time. An hour 1-12 without AM or PM means whichever of that hour and 12 hours later comes next from now, even if 今日 is said: at 23:00, 「今日の12時」 is 00:00 tomorrow.\n\
         - Pick the workspace of a new task in this order: the one named, the open workspace or 「未所属」, then the global skill 「タスクの入れ先」. If still undecided, choose the best from the names and recent_tasks of list_workspaces, or none if nothing fits. When you decided from recent_tasks, add the kind of task and its workspace to that skill with update_ai_skill (create_ai_skill if missing), and tell both in one sentence.\n\
         - Set up other skills (check with list_ai_skills, then create_ai_skill / update_ai_skill) only when asked to keep doing something or when a skill is named. A short rule to always follow gets the description 「どの作業でも守る: 守ること」. Workspace matters go in a skill of that workspace. Never make a skill from an instruction given for one request.\n\
         - Changes to synced_with also reach the synced side. Apply skills to tasks the user creates in the app; apply them to synced-in tasks (created_by starts with 「同期: 」) only when the task or workspace is named.\n\
         - Name assignees by ID or name; use an unregistered name as is (it is registered automatically). Set roles (RACI: R responsible, A accountable, C consulted, I informed; at most one A per task) with set_assignee or assignees of create_task / update_task, and mark or unmark the own part of each person done with set_assignee_done.\n\
         - {COMMENT_RULE} When the wording is given, write it as is.\n\
         - When you make something with a URL while working on a task (also via {TERMINAL} or {RUN_AGENT}), add it to the URL field of the task with add_urls of update_task. For {RUN_AGENTS} the app adds it.\n\
         - Show tasks as [task title](malakt-mahoz://task/TASK_ID) and artifacts as [title](malakt-mahoz://artifact/ARTIFACT_ID). Always look up IDs with tools.\n"
    )
}

pub fn app_prompt_with(known: impl Fn(&str) -> bool) -> String {
    let own = |line: &str| {
        line.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .filter(|word| api::tools().iter().any(|tool| tool.name == *word))
            .all(&known)
    };
    let prompt = app_prompt();
    let lines: Vec<&str> = prompt.lines().filter(|line| own(line)).collect();
    lines.join("\n")
}

const CLI_HEAD: &str = "How to use CLIs and bots";
const BOT_HEAD: &str = "Rules for requests to other bots";
pub const FRAME_RULE: &str =
    "Pass a title or none in frame only when a skill or the user specifies it.";
const ARTIFACT_HEAD: &str = "How to use artifacts";

fn cli_guide() -> String {
    let mut lines = vec![CLI_HEAD.to_owned()];
    lines.extend([
        format!("- {SHELL_RULE}"),
        format!("- {DRIVE_CLI}"),
        format!("- Keep one CLI session per topic. Reopen closed sessions via {TERMINAL} open with resume=session ID. Never open one session twice. Send only new instructions, corrections and references on follow-ups. Supply missing context for new or reset sessions."),
        "- Minimize confirmations via CLI flags (check --help), read screen and answer trust/confirmation prompts with keys. Use send, read with a long wait, then report screen results. To refresh a partial screen, read with explicit lines.".to_owned(),
        format!("- Do not run agent CLIs with {RUN_SHELL}. Add model and effort to the start options only when specified. claude takes --model sonnet --effort xhigh (alias or full name; low/medium/high/xhigh/max), codex takes -m MODEL -c model_reasoning_effort=high, others --model MODEL."),
    ]);
    if cfg!(feature = "desktop") {
        lines.push(format!("- {STAGE_RULE}"));
        #[cfg(feature = "desktop")]
        {
            let scratch = crate::stage::scratch().display().to_string();
            let scratch = match crate::stage::wsl_form(&scratch) {
                Some(wsl) => format!("{scratch} (from WSL: {wsl})"),
                None => scratch,
            };
            lines.push(format!(
                "- Create temporary files made with {RUN_SHELL} inside {scratch}."
            ));
        }
    }
    lines.push(format!(
        "- Write every explain in the app display language ({}).",
        malakt_words::shown().code()
    ));
    lines.push(format!("- Operate tmux and herdr inside {TERMINAL}. Use terminals whose opened_by is user only when the user asks, such as 「そのターミナルで」 or 「herdr を使って」. The app confirms the first time."));
    if cfg!(feature = "desktop") {
        lines.extend([
            format!("- When asked to leave the result for each of several targets in a task comment, or told 「-p で」 or 「対話なしで」, call {RUN_AGENTS} once with one job per target. Use task_id for existing tasks; for new ones give a one-line title that shows the work and target, and parent_id for subtasks. They run in parallel and comments are automatic. Report key points and failures briefly in the order they arrive, then summarize everything at the end. Put model and effort in options."),
            format!("- To continue {RUN_AGENTS} / {RUN_AGENT}, pass session_id to {RUN_AGENT}. When recording the result of a {RUN_AGENT} task, also pass session_id to add_comment."),
        ]);
    }
    lines.join("\n")
}

fn bot_guide() -> String {
    format!(
        "{BOT_HEAD}\n\
         - {BOT_SEND}\n\
         - {BOT_SPLIT}"
    )
}

fn artifact_guide() -> String {
    format!(
        "{ARTIFACT_HEAD}\n\
         - {ARTIFACT_MAKE}\n\
         - Make things with different roles separately and connect them with frame and parts. Scripts can read and write with window.malakt.parts() and window.malakt.save().\n\
         - For mostly text, write it into content with kind=markdown and leave the framework to automatic selection. {FRAME_RULE} Tell the title of the resulting frame, ask options with ask_choice and follow next after the choice. Fix only the markdown of the part. Build a framework itself as html containing <malakt-slot name=\"main\"></malakt-slot>.\n\
         - {DIRECT_EDIT}"
    )
}

pub fn guides_for(names: &[&str]) -> Vec<(&'static str, String)> {
    let any = |tools: &[&str]| names.iter().any(|name| tools.contains(name));
    let mut guides = Vec::new();
    if any(&[
        RUN_SHELL,
        TERMINAL,
        RUN_AGENT,
        RUN_AGENTS,
        STAGE_FILES,
        TRASH_FILES,
        IMPORT_STAGED,
    ]) {
        let mut guide = cli_guide();
        if names.contains(&TRASH_FILES) {
            guide.push_str(&format!("\n- {TRASH_RULE}"));
        }
        guides.push((CLI_HEAD, guide));
    }
    if any(&[ASK_BOT]) {
        guides.push((BOT_HEAD, bot_guide()));
    }
    if any(&["create_artifact", "update_artifact", "get_artifact"]) {
        guides.push((ARTIFACT_HEAD, artifact_guide()));
    }
    guides
}

pub fn add_guides(system: &mut String, names: &[&str]) {
    for (_, guide) in guides_for(names) {
        if !system.contains(&guide) {
            system.push_str("\n\n");
            system.push_str(&guide);
        }
    }
}

pub fn told_guides(system: &str) -> u64 {
    let guides = guides_for(&[RUN_SHELL, TRASH_FILES, ASK_BOT, "create_artifact"]);
    let told = guides.iter().filter(|(_, guide)| system.contains(guide));
    told.map(|(_, guide)| crate::compact::tokens_of(guide))
        .sum()
}

const VOICE: [&str; 6] = [
    "Reply briefly in the user's language",
    "Do not write apologies",
    "Answer thanks, greetings",
    "at the start of the reply",
    "the whole memo rewritten",
    "[task title](malakt-mahoz://task/",
];

fn speaks(line: &str) -> bool {
    VOICE.iter().any(|words| line.contains(words))
}

pub fn talk_lines(system: &str, given: &[&str]) -> String {
    let kept = system
        .find(PERSONA_START)
        .or_else(|| system.find(SKILLS_HEAD))
        .unwrap_or(system.len());
    let (head, rest) = system.split_at(kept);
    let head = head.split("\nTool use\n").next().unwrap_or_default();
    let used = |line: &&str| uses_only(line, given);
    let lines: Vec<&str> = head.lines().filter(used).collect();
    let head = lines.join("\n");
    let head = head.trim_end();
    match !head.is_empty() && rest.starts_with(SKILLS_HEAD) {
        true => format!("{head}\n\n{rest}"),
        false => format!("{head}{rest}"),
    }
}

fn uses_only(line: &str, given: &[&str]) -> bool {
    let mut named = line
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .filter(|word| api::tools().iter().any(|tool| tool.name == *word))
        .peekable();
    named.peek().is_none() || named.any(|name| given.contains(&name))
}

const TALKERS_ONLY: [&str; 2] = ["- 「開け」", "These instructions are in English"];

pub fn work_lines(system: &str, given: &[&str]) -> String {
    let skills = system.find(SKILLS_HEAD).map_or("", |at| &system[at..]);
    let head = &system[..system.len() - skills.len()];
    let (head, persona) = head.split_once(PERSONA_START).unwrap_or((head, ""));
    let after = persona
        .split_once(PERSONA_END)
        .map_or("", |(_, after)| after.trim());
    let used = |line: &&str| uses_only(line, given);
    let lines: Vec<&str> = head
        .lines()
        .filter(|line| !speaks(line))
        .filter(|line| !TALKERS_ONLY.iter().any(|words| line.contains(words)))
        .filter(used)
        .collect();
    let lines = lines.join("\n");
    [lines.trim(), after, skills]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
        .trim()
        .to_owned()
}

#[cfg(feature = "desktop")]
#[derive(Debug, Clone, PartialEq)]
pub struct SplitPrompt {
    pub work: String,
    pub voice: String,
}

#[cfg(feature = "desktop")]
pub fn split_prompt(bot: Option<&AiBot>, skills: &str) -> SplitPrompt {
    let whole = system_prompt_as(None, "");
    let (voice, work): (Vec<&str>, Vec<&str>) = whole.lines().partition(|l| speaks(l));
    SplitPrompt {
        work: work.join("\n") + &skills_section(skills),
        voice: voice.join("\n") + &bot.map(bot_prompt).unwrap_or_default(),
    }
}

#[cfg(feature = "desktop")]
fn skills_section(skills: &str) -> String {
    if skills.trim().is_empty() {
        String::new()
    } else {
        format!("\n\n{SKILLS_HEAD}\n{}", skills.trim())
    }
}

#[cfg(feature = "desktop")]
pub fn system_prompt(skills: &str) -> String {
    system_prompt_as(None, skills)
}

#[cfg(feature = "desktop")]
pub fn system_prompt_as(bot: Option<&AiBot>, skills: &str) -> String {
    let persona = bot.map(bot_prompt).unwrap_or_default();
    let skills = skills_section(skills);
    let prompt = format!(
        "\
         \n\
         Tool use\n\
         - Read current UI, filters, columns, panels, panes, appearance or AI settings with get_screen, get_customization or get_ai_settings. Tools also handle lock, import and export.\n\
         - Process large jobs in batches (search/list about 30 at a time) until all work is done. On errors or truncation, read the error and change arguments, method or batch size. Never repeat identical failed calls. If blocked, state what failed and what the user must do in one sentence.\n\
         - Always use {GITHUB_FETCH} for GitHub and {REPO_FETCH} for GitLab, Bitbucket, Gitea/Forgejo (including Codeberg), Azure DevOps and Subversion. The app handles auth. Only use their CLIs via {RUN_SHELL} for unsupported resource types. Use {SLACK_FETCH} for Slack links (CLI). Never retry a failed Slack link.\n\
         - For a new task each time, use create_schedule with ai_instruction for bot work. Templates support all task fields, subtasks and attachments. Change future tasks via update_schedule and add_schedule_attachment. Use set_repeat for an existing task.\n\
         - For recurring bot work without new tasks use create_routine. The bot reads workspace tasks, follows instruction (include where to write) and notifies the user. Start today if the time is still ahead. Use run_routine for immediate execution. Scheduled runs and routines can run commands and agents unattended but cannot delete or import.\n\
         \n\
         Other tools\n\
         - Before the following work, read the definition of the tool with {READ_TOOLS}; its rules arrive with it. A named CLI, model or effort (「claude で」): {TERMINAL}. Work leaving a result per target, 「-p で」 or 「対話なしで」: {RUN_AGENTS}. Shell: {RUN_SHELL}. Tables, charts, diagrams, dashboards, long pages and 「ダイレクト編集」: create_artifact or update_artifact. Large independent work over several targets, and requests to other bots: {ASK_BOT}."
    );
    let mut prompt = app_prompt() + &prompt;
    add_guides(
        &mut prompt,
        &[RUN_SHELL, TRASH_FILES, ASK_BOT, "create_artifact"],
    );
    prompt + &persona + &skills
}

#[cfg(test)]
mod tests {
    fn not_found() -> String {
        malakt_core::Error::NotFound(String::new()).to_string()
    }

    #[test]
    fn a_failed_tool_shows_what_happened_without_words_meant_for_the_bot() {
        use super::{shown_failure, MISCALLED};
        for error in [
            "id を渡してください",
            "due が正しくありません: q7xk2mvp",
            "invalid type: null",
        ] {
            assert_eq!(shown_failure("update_task", error), MISCALLED, "{error}");
        }
        assert_eq!(
            shown_failure("get_task", "タスクが見つかりません\nq7xk2mvp"),
            "タスクが見つかりません"
        );
    }

    #[test]
    fn a_failed_page_tool_tells_what_the_page_did() {
        use super::{shown_failure, MISCALLED};
        assert_eq!(
            shown_failure("call_page_tool", "Error: unknown tool: q7xk2mvp"),
            super::Rejected::NoPageTool("q7xk2mvp").headline()
        );
        assert_eq!(
            shown_failure("call_page_tool", "TypeError: q7xk2mvp"),
            malakt_words::tell(super::PAGE_FAILED)
        );
        assert_eq!(
            shown_failure("call_page_tool", "name が必要です"),
            MISCALLED
        );
    }

    #[test]
    fn a_failed_page_tool_keeps_the_apps_own_english_words() {
        use super::shown_failure;
        use malakt_words::{within, Lang};
        let told = |error: &str| within(Lang::En, || shown_failure("call_page_tool", error));
        assert_eq!(
            told("Page tools cannot be called on this page"),
            "Page tools cannot be called on this page"
        );
        assert_eq!(told("TypeError: q7xk2mvp"), "The page's tool failed");
    }

    #[test]
    fn a_talker_keeps_only_the_lines_about_the_tools_it_has() {
        let system = "q7xk2m get_task\nt4hz9w update_task\nw4n9zt";
        assert_eq!(
            super::talk_lines(system, &["get_task"]),
            "q7xk2m get_task\nw4n9zt"
        );
    }

    #[test]
    fn shell_tools_are_told_from_their_summary() {
        use super::{shows_in_shell, summary, RUN_AGENT, RUN_AGENTS, RUN_SHELL};
        use serde_json::json;
        for cli in crate::agent::Cli::ALL {
            let text = summary(RUN_AGENT, &json!({"agent": cli.key(), "prompt": "載せら"}));
            assert!(shows_in_shell(&text), "{text}");
        }
        let english = malakt_words::within(malakt_words::Lang::En, || {
            [
                summary(RUN_AGENT, &json!({"agent": "codex", "prompt": "q7xk2mvp"})),
                summary(RUN_AGENTS, &json!({"jobs": [{}]})),
                summary(RUN_SHELL, &json!({"command": "ls"})),
            ]
        });
        assert!(english.iter().all(|text| shows_in_shell(text)));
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

    #[test]
    fn every_tool_is_told_in_english() {
        let told_elsewhere = ["stage_files", "import_staged_artifacts"];
        for tool in api::tools() {
            if told_elsewhere.contains(&tool.name) {
                continue;
            }
            let args = json!({"roles": ["R"], "person": "q7xk2mvp"});
            let shown = within(Lang::En, || {
                crate::app_summary::summary(tool.name, &args)
                    .unwrap_or_else(|| summary(tool.name, &args))
            });
            assert!(!japanese(&shown), "{}: {shown}", tool.name);
        }
    }

    #[test]
    fn a_failure_in_english_is_shown_only_when_it_is_written_for_the_screen() {
        let told = |error: &str| within(Lang::En, || shown_failure("get_task", error));
        let found = within(Lang::En, || {
            say!("担当者が見つかりません: {id}", id = "q7xk2mvp")
        });
        assert_eq!(told(&found), found);
        for error in ["id が必要です", "invalid type: null"] {
            assert_eq!(told(error), within(Lang::En, || tell(MISCALLED)), "{error}");
        }
    }

    #[test]
    fn the_choice_without_a_frame_is_understood_in_both_languages() {
        for lang in [Lang::Ja, Lang::En] {
            let options = within(lang, || frame_choices(&[]));
            assert!(no_frame(&options[0]), "{options:?}");
        }
    }

    fn run(store: &mut Store, name: &str, args: Value) -> Value {
        serde_json::from_str(&execute(store, None, name, &args).unwrap()).unwrap()
    }

    #[test]
    fn clock_tools_change_the_look_without_resetting_either_clock() {
        let mut db = Store::open_in_memory().unwrap();
        run(&mut db, "timer", json!({"action":"start","seconds":480}));
        let out = run(
            &mut db,
            "timer",
            json!({"action":"set","font":"serif","accent":"#abcdef","background":"plugin:k3vn8rtc/y9fz3wqd"}),
        );
        assert_eq!(out["run"], "running");
        assert_eq!(out["length_seconds"], 480);
        assert_eq!(out["style"]["font"], "serif");
        let out = run(
            &mut db,
            "pomodoro",
            json!({"action":"set_settings","css":"color:#123456","sound":"plugin:q7xk2mvp/k3vn8rtc","break_sound":"plugin:q7xk2mvp/y9fz3wqd"}),
        );
        assert_eq!(out["settings"]["style"]["css"], "color:#123456");
        assert_eq!(
            out["settings"]["style"]["break_sound"],
            "plugin:q7xk2mvp/y9fz3wqd"
        );
        let out = run(&mut db, "get_timer", json!({}));
        assert_eq!(out["style"]["accent"], "#abcdef");
        assert_eq!(out["style"]["background"], "plugin:k3vn8rtc/y9fz3wqd");
        let image = run(
            &mut db,
            "create_image",
            json!({"svg":r#"<svg viewBox="0 0 10 10"><circle cx="5" cy="5" r="4"/></svg>"#}),
        );
        let key = format!("image:{}", image["name"].as_str().unwrap());
        let out = run(&mut db, "timer", json!({"action":"set","background":key}));
        assert_eq!(out["style"]["background"], key);
        assert_eq!(out["style"]["font"], "serif");
        let bot = db.main_ai_bot().unwrap();
        let out = run(
            &mut db,
            "update_ai_bot",
            json!({"id":bot.id,"background":"plugin:q7xk2mvp/y9fz3wqd"}),
        );
        assert_eq!(out["background"], "plugin:q7xk2mvp/y9fz3wqd");
    }

    #[test]
    fn tasks_are_imported_from_other_tools() {
        let mut store = Store::open_in_memory().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("issues.csv");
        std::fs::write(&file, "#,題名,ステータス\n7,時々我々を,新規\n").unwrap();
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
        let mut again = args.clone();
        again["workspace_id"] = json!(ws);
        let again = run(&mut store, "import_tasks", again);
        assert_eq!(
            (again["added"].as_u64(), again["already_imported"].as_u64()),
            (Some(0), Some(1))
        );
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
            json!({"title": "いた事だけは記", "due": "2099-11-30 10:00"}),
        );
        let id = task["id"].as_str().unwrap();
        let err = execute(
            &mut store,
            None,
            "set_repeat",
            &json!({"task_id": id, "ai_instruction": "下書きを書く"}),
        )
        .unwrap_err();
        assert!(super::Rejected::RepeatOnly.shows(&err), "{err}");
        let set = run(
            &mut store,
            "set_repeat",
            json!({
                "task_id": id,
                "repeat": {"unit": "week", "time": "09:00"},
                "ai_instruction": "ある吾輩は猫である名前はまだ無いどこ",
            }),
        );
        let repeat = &set["repeat"];
        assert_eq!(repeat["text"], "毎週 月 9:00");
        assert_eq!(repeat["from"], "2099-11-30");
        assert_eq!(repeat["next_at"], "2099-11-30 09:00");
        assert_eq!(
            repeat["ai_instruction"],
            "ある吾輩は猫である名前はまだ無いどこ"
        );
        let changed = run(
            &mut store,
            "set_repeat",
            json!({"task_id": id, "repeat": {"unit": "week", "every": 2, "weekdays": [0, 3]}}),
        );
        assert_eq!(changed["repeat"]["text"], "2 週間ごと 月・木");
        assert_eq!(
            changed["repeat"]["ai_instruction"],
            "ある吾輩は猫である名前はまだ無いどこ"
        );
        assert_eq!(
            run(&mut store, "get_task", json!({"id": id}))["repeat"]["text"],
            "2 週間ごと 月・木"
        );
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
        let ws = run(&mut store, "create_workspace", json!({"name": "に載"}));
        let ws_id = ws["id"].as_str().unwrap();
        let person = run(&mut store, "create_person", json!({"name": "zcqb7stw"}));
        let person_id = person["id"].as_str().unwrap();
        let made = run(
            &mut store,
            "create_schedule",
            json!({
                "workspace_id": ws_id,
                "title": "いた事だけは記",
                "schedule": {"unit": "week", "from": "2099-11-30", "time": "09:00"},
                "ai_instruction": "のを見たしかもあとで聞く",
                "assignee_ids": [person_id],
                "due_days": 1,
                "due_time": "17:00",
            }),
        );
        assert_eq!(made["schedule"]["text"], "毎週 月 9:00");
        assert_eq!(made["next_at"], "2099-11-30 09:00");
        assert_eq!(made["ai_instruction"], "のを見たしかもあとで聞く");
        assert_eq!(made["assignee_ids"], json!([person_id]));
        assert_eq!(made["due_days"], 1);
        let id = made["id"].as_str().unwrap();
        let changed = run(
            &mut store,
            "update_schedule",
            json!({"id": id, "schedule": {"unit": "week", "weekdays": [4], "time": "18:00"}, "due_days": null}),
        );
        assert_eq!(changed["schedule"]["text"], "毎週 金 18:00");
        assert_eq!(changed["schedule"]["from"], "2099-11-30");
        assert!(changed["due_days"].is_null());
        assert_eq!(changed["title"], "いた事だけは記");
        let list = run(&mut store, "list_schedules", json!({}));
        assert_eq!(list["outside"], json!([]));
        assert_eq!(list["workspaces"][0]["schedules"][0]["id"], id);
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
        let bot = store.create_ai_bot("たば", "").unwrap();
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
        assert_eq!(made["bot_name"], "たば");
        assert_eq!(made["instruction"], "今週のタスクのまとめを書く");
        assert_eq!(made["enabled"], true);
        assert_eq!(made["next_at"], "2099-11-30 15:00");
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
        let queued = run(&mut store, "run_routine", json!({"id": id}));
        assert_eq!(queued["queued"], true);
        let claimed = store.claim_routine("2000-01-01 00:00").unwrap().unwrap();
        assert_eq!(claimed.id, id);
        for bad in [
            json!({"name": "x", "schedule": {"unit": "hour"}}),
            json!({"name": "x", "bot_id": "に載"}),
            json!({"name": "x", "workspace_id": "に載"}),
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
        let ws = run(&mut store, "create_workspace", json!({"name": "うと"}));
        let ws_id = ws["id"].as_str().unwrap();
        let other = run(&mut store, "create_workspace", json!({"name": "れは"}));
        let other_id = other["id"].as_str().unwrap();
        let parent = run(
            &mut store,
            "create_task",
            json!({"title": "うと", "workspace_id": ws_id}),
        );
        let made = run(
            &mut store,
            "create_schedule",
            json!({
                "workspace_id": ws_id,
                "title": "ktc 捕えて煮て食",
                "schedule": {"unit": "month", "from": "2099-11-28", "time": "09:00"},
                "urls": ["https://qcfnxa85.example/"],
                "description": "な種族",
                "status": "in_process",
                "priority": "high",
                "start_days": 0,
                "start_time": "10:00",
                "due_days": 3,
                "due_alerts": {"date_days": [1]},
                "percent": 10,
                "parent_id": parent["id"],
                "assignees": [{"person": "あったば", "roles": ["R", "A"]}],
                "categories": ["煮て"],
                "linked_workspace_ids": [other_id],
                "subtasks": ["いどこで生れた"],
            }),
        );
        assert_eq!(made["urls"], json!(["https://qcfnxa85.example/"]));
        assert_eq!(made["description"], "な種族");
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
        assert_eq!(made["categories"], json!(["煮て"]));
        assert_eq!(made["linked_workspace_ids"], json!([other_id]));
        assert_eq!(made["subtasks"], json!(["いどこで生れた"]));
        let people = run(&mut store, "list_people", json!({}));
        assert!(people
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["name"] == "あったば"));
        let id = made["id"].as_str().unwrap();

        let changed = run(
            &mut store,
            "update_schedule",
            json!({"id": id, "add_urls": ["b.example/x"], "remove_urls": ["qcfnxa85.example/"], "priority": null}),
        );
        assert_eq!(changed["urls"], json!(["https://b.example/x"]));
        assert!(changed["priority"].is_null());
        assert_eq!(changed["description"], "な種族");
        assert_eq!(changed["assignees"][0]["roles"], json!(["R", "A"]));

        let dir = std::env::temp_dir().join(format!("malakt-schedule-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("いう.txt");
        std::fs::write(&path, b"abc").unwrap();
        let file = run(
            &mut store,
            "add_schedule_attachment",
            json!({"schedule_id": id, "path": path.to_string_lossy()}),
        );
        assert_eq!(file["name"], "いう.txt");
        let list = run(&mut store, "list_schedules", json!({"workspace_id": ws_id}));
        assert_eq!(list[0]["attachments"][0]["name"], "いう.txt");
        let tasks = store.sweep_schedules("2099-11-28 09:00").unwrap();
        let task = run(&mut store, "get_task", json!({"id": tasks[0]}));
        assert_eq!(task["urls"], json!(["https://b.example/x"]));
        assert_eq!(task["status"], "in_process");
        assert_eq!(task["start"], "2099-11-28 10:00");
        assert_eq!(task["due"], "2099-12-01");
        assert_eq!(task["attachments"][0]["name"], "いう.txt");
        assert_eq!(task["subtasks"][0]["title"], "いどこで生れた");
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

        for bad in [
            json!({"id": id, "status": "done"}),
            json!({"id": id, "priority": "urgent"}),
            json!({"id": id, "percent": 101}),
            json!({"id": id, "start_days": -1}),
            json!({"id": id, "urls": ["リンク"]}),
            json!({"id": id, "remove_urls": ["https://none.example/"]}),
            json!({"id": id, "parent_id": "に載"}),
            json!({"id": id, "linked_workspace_ids": ["に載"]}),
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
            &json!({"title": "x", "parent_id": "に載"})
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
            json!({"name": "じが", "parent_id": event["id"]}),
        );
        let poster = run(
            &mut store,
            "create_workspace",
            json!({"name": "恐ろしい", "parent_id": ad["id"]}),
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
            json!({"title": "当時は何と", "workspace_id": venue["id"], "description": "せられてぷうわり"}),
        );
        run(
            &mut store,
            "create_task",
            json!({"title": "恐ろしいとも思", "workspace_id": poster["id"]}),
        );
        run(
            &mut store,
            "create_task",
            json!({"title": "吾輩は猫であ", "workspace_id": event["id"], "status": "completed"}),
        );
        run(
            &mut store,
            "create_task",
            json!({"title": "掃除", "workspace_id": other["id"]}),
        );

        let got = run(&mut store, "get_workspace", json!({"id": event["id"]}));
        assert_eq!(got["workspace"]["name"], "イベント");
        assert_eq!(got["path"], "イベント");
        let subs: Vec<&str> = got["sub_workspaces"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| w["name"].as_str().unwrap())
            .collect();
        assert_eq!(subs, ["じが", "恐ろしい", "会場"]);
        assert_eq!(got["sub_workspaces"][1]["open_tasks"], 1);
        assert_eq!(got["open_tasks"], 2);
        assert_eq!(got["done_tasks"], 1);
        let titles: Vec<&str> = got["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["title"].as_str().unwrap())
            .collect();
        assert_eq!(titles.len(), 2);
        assert!(titles.contains(&"当時は何と") && titles.contains(&"恐ろしいとも思"));
        assert_eq!(got["tasks_total"], 2);
        assert_eq!(got["tasks_shown"], 2);
        assert!(got.get("note").is_none());
        let venue_task = got["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["title"] == "当時は何と")
            .unwrap();
        assert_eq!(venue_task["description"], "せられてぷうわり");

        let all = run(
            &mut store,
            "get_workspace",
            json!({"id": event["id"], "include_done": true}),
        );
        assert_eq!(all["tasks_total"], 3);
        let sub = run(&mut store, "get_workspace", json!({"id": poster["id"]}));
        assert_eq!(sub["path"], "イベント / じが / 恐ろしい");
        assert!(execute(&mut store, None, "get_workspace", &json!({"id": "nope"})).is_err());
    }

    #[test]
    fn a_large_workspace_is_cut_to_fit() {
        let mut store = Store::open_in_memory().unwrap();
        let ws = run(&mut store, "create_workspace", json!({"name": "えて煮"}));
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
        let stats = run(&mut store, "get_time_stats", json!({}));
        assert_eq!(stats["period"], "quarter");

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
            json!({"title": "感じ", "due": "2026-12-24 18:00"}),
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
    fn naming_an_agent_cli_means_driving_it_in_terminals_and_never_the_shell() {
        let prompt = told();
        let rule = prompt
            .lines()
            .find(|l| l.contains(DRIVE_CLI))
            .expect("CLI 浮いた時ばかりは何だかフ");
        for cli in malakt_ai_clis() {
            assert!(rule.contains(cli), "{cli}: {rule}");
        }
        assert!(rule.contains("「claude で」"), "{rule}");
        assert!(rule.contains(TERMINAL), "{rule}");
        assert!(rule.contains("send"), "{rule}");
        assert!(rule.contains("close"), "{rule}");
        let start = prompt.lines().find(|l| l.contains("--model sonnet"));
        assert!(start.is_some_and(|l| l.contains(RUN_SHELL)), "{prompt}");
        assert!(prompt.contains("--model sonnet --effort xhigh"), "{prompt}");
        assert!(prompt.contains("model_reasoning_effort"), "{prompt}");
        let each = prompt
            .lines()
            .find(|l| l.contains("「-p で」") && l.contains("task_id"));
        assert!(each.is_some_and(|l| l.contains("「対話なしで」") && l.contains(RUN_AGENTS)));
        let theirs = prompt.lines().find(|l| l.contains("「そのターミナルで」"));
        assert!(theirs.is_some_and(|l| l.contains("「herdr を使って」") && l.contains("opened_by")));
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
        assert!(tool("run_agents").contains("対話なしで"));
        assert!(tool("run_agents").contains("どの作業で走らせるかを決めて"));
        assert!(tool("run_shell").contains("terminal"));
        assert!(tool("run_agent").contains("run_agents"));
    }

    #[test]
    fn a_default_bot_keeps_the_whole_prompt_in_a_32k_window() {
        let store = Store::open_in_memory().unwrap();
        let bot = store.main_ai_bot().unwrap();
        let rules = all_skills(&store, &[]).unwrap();
        let system = system_prompt_as(Some(&bot), &rules);
        assert!(crate::compact::fit_rules(&system, 32_768).is_none());
        assert!(system.ends_with(&rules));
        assert!(system.contains(REPLY_STYLE));
    }

    #[test]
    fn the_rules_of_the_tools_count_within_the_share_of_the_window() {
        let system = system_prompt("");
        let window = (crate::compact::tokens_of(&system) - 1) * 100 / 15;
        assert!(crate::compact::fit_rules(&system, window).is_some());
    }

    #[test]
    fn the_prompt_splits_into_the_work_and_the_way_of_replying() {
        let store = Store::open_in_memory().unwrap();
        let bot = store.main_ai_bot().unwrap();
        let whole = system_prompt_as(None, "- k3vn8rtc");
        let split = split_prompt(Some(&bot), "- k3vn8rtc");
        let persona = bot_prompt(&bot);
        let voice = split.voice.strip_suffix(&persona).unwrap();
        assert_eq!(voice.lines().count(), VOICE.len());
        let mut parts: Vec<&str> = split.work.lines().chain(voice.lines()).collect();
        let mut all: Vec<&str> = whole.lines().collect();
        parts.sort_unstable();
        all.sort_unstable();
        assert_eq!(parts, all);
        assert!(split.work.contains(CARRY_OUT));
        assert!(split.work.contains(SKILLS_HEAD));
        assert!(split
            .work
            .contains("The app itself confirms operations that cannot be undone"));
        assert!(voice.contains(REPLY_STYLE));
    }

    fn every_tool() -> Vec<ToolDef> {
        let mut all = definitions();
        all.extend(crate::api::definitions(crate::api::Group::App));
        all
    }

    fn told() -> String {
        let used = [RUN_SHELL, ASK_BOT, "create_artifact"];
        let guides = guides_for(&used).into_iter().map(|(_, guide)| guide);
        std::iter::once(system_prompt(""))
            .chain(guides)
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn the_rules_of_the_cli_bot_and_artifact_tools_are_told_before_any_tool_is_read() {
        let system = system_prompt("- q7xk2mvp");
        for rule in [
            DRIVE_CLI,
            TRASH_RULE,
            BOT_SEND,
            ARTIFACT_MAKE,
            "<malakt-slot name",
        ] {
            assert_eq!(system.matches(rule).count(), 1, "{rule}");
        }
        assert!(system.ends_with("- q7xk2mvp"));
        let mut again = system.clone();
        add_guides(&mut again, &[RUN_SHELL, ASK_BOT, "create_artifact"]);
        assert_eq!(again, system);
    }

    #[test]
    fn the_rules_of_a_tool_arrive_when_it_is_read_and_stay_after_the_talk_is_shortened() {
        use crate::wire::{ToolCall, Turn};
        let all = definitions();
        let names = serde_json::json!({"names": ["create_artifact"]});
        let read = crate::toolbox::read(&all, &names).unwrap();
        assert!(read.contains("<malakt-slot"), "{read}");
        assert!(!read.contains("「claude で」"), "{read}");
        let turns = [
            Turn::User("q7xk2mvp".into()),
            Turn::Assistant {
                text: String::new(),
                calls: vec![ToolCall {
                    id: "c1".into(),
                    name: crate::toolbox::READ_TOOLS.into(),
                    args: names,
                }],
                raw: None,
            },
        ];
        let sent = crate::compact::fit_from(&turns, u64::MAX, 0).unwrap();
        let Turn::User(first) = &sent[0] else {
            panic!("{sent:?}")
        };
        assert!(first.contains("<malakt-slot"), "{first}");
    }

    #[test]
    fn the_fixed_instructions_stay_within_their_size() {
        let size = crate::compact::tokens_of(&system_prompt(""));
        let offered = crate::toolbox::offered(every_tool());
        let size = size + crate::compact::fixed_tokens("", &offered);
        assert!(size <= crate::compact::FIXED_TOKENS, "{size}");
    }

    #[test]
    fn a_roomy_model_gets_whole_definitions_within_the_fixed_size() {
        use crate::compact::FIXED_TOKENS;
        use crate::toolbox;
        let system = system_prompt("");
        let offered = toolbox::offered(every_tool());
        let talker = toolbox::talking_in_detail(&offered, every_tool()).unwrap();
        let given: Vec<&str> = talker.iter().map(|t| t.name.as_ref()).collect();
        let size = crate::compact::fixed_tokens(&talk_lines(&system, &given), &talker);
        assert!(size <= FIXED_TOKENS, "{size}");
        let listed = &talker.last().unwrap().description;
        assert!(listed.contains("\nterminal: "), "{listed}");
        let whole = every_tool()
            .into_iter()
            .find(|t| t.name == "create_task")
            .unwrap();
        assert!(talker.contains(&whole));
        for name in ["list_ai_skills", "set_assignee", "navigate"] {
            assert!(given.contains(&name), "{name}");
        }

        let room = FIXED_TOKENS + told_guides(&system) - 1_000 - crate::compact::tokens_of(&system);
        let worker = toolbox::worker_in_detail(every_tool(), &[], room);
        let given: Vec<&str> = worker.iter().map(|t| t.name.as_ref()).collect();
        for name in ["set_assignee", "create_artifact", "terminal"] {
            assert!(given.contains(&name), "{name}: {given:?}");
        }
        let mut told = system.clone();
        add_guides(&mut told, &given);
        let size = crate::compact::fixed_tokens(&told, &worker);
        assert!(size <= FIXED_TOKENS, "{size}");
    }

    #[test]
    fn the_part_a_talker_and_its_worker_share_stays_within_the_fixed_size() {
        use crate::toolbox;
        let system = system_prompt("");
        let offered = toolbox::offered(every_tool());
        let shared = toolbox::shared(&offered, every_tool(), &system);
        let given: Vec<&str> = shared.iter().map(|t| t.name.as_ref()).collect();
        for name in [
            toolbox::DELEGATE,
            "read_tools",
            "use_tool",
            "remember_for_bot",
        ] {
            assert!(given.contains(&name), "{name}: {given:?}");
        }
        let mut told = system.clone();
        add_guides(&mut told, &given);
        let size = crate::compact::fixed_tokens(&told, &shared);
        assert!(size <= crate::compact::FIXED_TOKENS, "{size}");
    }

    #[test]
    fn the_fixed_part_is_the_same_bytes_every_time() {
        use crate::toolbox;
        let made = || {
            let offered = toolbox::offered(every_tool());
            let talker = toolbox::talking_in_detail(&offered, every_tool()).unwrap();
            let worker = toolbox::worker_in_detail(every_tool(), &[], 16_000);
            (system_prompt("- q7xk2mvp"), offered, talker, worker)
        };
        assert_eq!(made(), made());
    }

    #[test]
    fn tools_named_for_a_job_follow_the_unchanged_usual_ones() {
        let usual =
            crate::toolbox::worker_in_detail(every_tool(), &[], crate::compact::FIXED_TOKENS);
        let named = crate::toolbox::worker_in_detail(
            every_tool(),
            &["set_appearance"],
            crate::compact::FIXED_TOKENS,
        );
        assert_eq!(&named[..usual.len()], usual.as_slice());
        assert_eq!(named.len(), usual.len() + 1);
    }

    #[test]
    fn a_small_window_keeps_the_short_definitions() {
        assert!(!crate::toolbox::roomy("h5tq8wcn3rya", Some(127_999)));
        assert!(crate::toolbox::roomy("h5tq8wcn3rya", Some(128_000)));
    }

    #[test]
    fn simple_work_stays_in_the_conversation() {
        let prompt = told();
        assert!(prompt.contains("Never take longer than a person would by hand"));
        assert!(prompt.contains("hand it to other bots or agents"));
        assert!(prompt.contains(BOT_SEND));
        assert!(prompt.contains(BOT_SPLIT));
        assert!(!prompt.contains("ほかの bot の役割に合う作業を任せる"));
        let ask = super::definitions()
            .into_iter()
            .find(|t| t.name == "ask_bot")
            .unwrap()
            .description;
        assert!(ask.contains("送るよう頼まれたときだけ"), "{ask}");
        assert!(ask.contains("2 つ以上"), "{ask}");
    }

    #[test]
    fn the_bot_does_what_the_user_asked_without_adding_limits_or_skills() {
        let prompt = told();
        assert!(prompt.contains("No setting or permission forbids the work of a bot"));
        assert!(prompt.contains("never refuse what the user asked or ask for permission"));
        assert!(prompt.contains(BOT_SEND));
        assert!(prompt.contains("Never make a skill from an instruction given for one request"));
        let tool = |name: &str| {
            super::definitions()
                .into_iter()
                .find(|t| t.name == name)
                .unwrap()
                .description
        };
        assert!(tool("ask_bot").contains("ユーザーが言っていない禁止・条件・制限を追加しない"));
        for name in ["create_ai_skill", "update_ai_skill"] {
            assert!(
                tool(name).contains("1 回の依頼の中の指示はスキルにしない"),
                "{name}"
            );
        }
    }

    #[test]
    fn the_bot_writes_commands_and_paths_as_code_in_its_replies() {
        let voice = split_prompt(None, "").voice;
        assert!(voice.contains(REPLY_STYLE));
        for mark in ["```", "`"] {
            assert!(REPLY_STYLE.contains(mark), "{mark}");
        }
    }

    #[test]
    fn the_bot_updates_tasks_from_what_the_user_says_without_being_asked() {
        use crate::toolbox;
        let system = system_prompt("");
        let offered = toolbox::offered(every_tool());
        let names = |tools: &[ToolDef]| -> Vec<String> {
            tools.iter().map(|t| t.name.to_string()).collect()
        };
        for talker in [
            toolbox::talking(&offered, every_tool()).unwrap(),
            toolbox::talking_in_detail(&offered, every_tool()).unwrap(),
        ] {
            let given = names(&talker);
            let given: Vec<&str> = given.iter().map(String::as_str).collect();
            for name in ["list_tasks", "update_task", "create_task"] {
                assert!(given.contains(&name), "{name}");
            }
            assert!(talk_lines(&system, &given).contains(NOTICE_TASKS));
        }
        assert!(split_prompt(None, "").work.contains(NOTICE_TASKS));
        assert!(app_prompt_with(crate::api::is_data_only).contains(NOTICE_TASKS));
        assert!(app_prompt().contains(REPORT_STUCK));
        assert!(NOTICE_TASKS.contains("ask once in one short sentence whether to add it"));
        assert!(NOTICE_TASKS.contains("add it without asking"));
    }

    #[test]
    fn a_worker_is_told_the_rules_of_tools_it_reads_later_and_the_instructions_of_the_bot() {
        use crate::toolbox;
        let store = Store::open_in_memory().unwrap();
        let mut bot = store.main_ai_bot().unwrap();
        bot.instructions = "q7xk2mvp".into();
        let system = system_prompt_as(Some(&bot), "w4n9zt");
        let offered = toolbox::worker(every_tool(), &[]);
        let reach = toolbox::reach(&offered, &every_tool());
        let names: Vec<&str> = reach.iter().map(String::as_str).collect();
        let told = work_lines(&system, &names);
        for words in [
            "Never retry a failed Slack link.",
            "create_routine",
            "add_urls",
            "q7xk2mvp",
            "w4n9zt",
        ] {
            assert!(told.contains(words), "{words}");
        }
        assert!(!told.contains(PERSONA_START));
    }

    #[test]
    fn a_worker_keeps_the_notes_after_a_bot_without_instructions_or_skills() {
        let store = Store::open_in_memory().unwrap();
        let mut bot = store.main_ai_bot().unwrap();
        bot.instructions = String::new();
        let system = format!("q7xk2mvp{}\n\nw4n9zt\n\nk3vn8rtc", bot_prompt(&bot));
        assert_eq!(work_lines(&system, &[]), "q7xk2mvp\n\nw4n9zt\n\nk3vn8rtc");
    }

    #[test]
    fn every_route_is_told_to_hand_over_artifacts_instead_of_scripts() {
        use crate::provider::Effort;
        use crate::toolbox;
        use crate::wire::{body, Media, Request, Wire};
        let system = system_prompt("");
        let offered = toolbox::offered(every_tool());
        for talker in [
            toolbox::talking(&offered, every_tool()).unwrap(),
            toolbox::talking_in_detail(&offered, every_tool()).unwrap(),
            toolbox::shared(&offered, every_tool(), &system),
        ] {
            let given: Vec<&str> = talker.iter().map(|t| t.name.as_ref()).collect();
            assert!(talk_lines(&system, &given).contains(ARTIFACT_FIRST));
            assert!(work_lines(&system, &given).contains(ARTIFACT_FIRST));
        }
        assert!(split_prompt(None, "").work.contains(ARTIFACT_FIRST));
        assert!(app_prompt_with(crate::api::is_data_only).contains(ARTIFACT_FIRST));
        let request = Request {
            model: "composer",
            system: &system,
            tools: &offered,
            turns: &[],
            effort: Effort::Default,
            fallbacks: false,
            prefix_ttl: None,
            plan: false,
            media: Media::None,
        };
        let cursor = body(Wire::Cursor, &request);
        let cursor = cursor.as_str().unwrap();
        assert!(cursor.contains(ARTIFACT_FIRST));
        let acp = crate::wire::offered(cursor).unwrap();
        assert!(acp.bare.contains(ARTIFACT_FIRST));
        for rule in [
            "one artifact page showing the findings",
            "never make an artifact per file",
            "finish every remaining check or comparison yourself",
            "only when the user asks for that file",
        ] {
            assert!(ARTIFACT_FIRST.contains(rule), "{rule}");
        }
        assert!(save_rule("q7xk2mvp").contains(DELIVER_ARTIFACTS));
    }

    #[test]
    fn the_bot_decides_the_scope_itself_instead_of_offering_choices() {
        let prompt = super::system_prompt("");
        assert!(prompt.contains(super::CARRY_OUT));
        assert!(!prompt.contains("結果が大きく変わるときだけ質問します"));
        assert!(prompt.contains("Ask only when a value that only the user knows is missing"));
        assert!(prompt.contains("Use ask_choice only when the user asks to choose"));
        let ask = &crate::api::tools()
            .iter()
            .find(|t| t.name == "ask_choice")
            .unwrap()
            .description;
        assert!(
            ask.contains("頼まれた仕事が残っている間は使わない"),
            "{ask}"
        );
        assert!(ask.contains("範囲・対象・順番・やり方"), "{ask}");
    }

    #[test]
    fn the_bot_finishes_the_goal_rewrites_the_whole_document_and_does_not_apologize() {
        let prompt = told();
        let at = |text: &str| prompt.find(text).unwrap_or_else(|| panic!("{text}"));
        let confirm = at("Carry out every requested operation with tools");
        for rule in [
            "Keep calling tools within one reply until the requested result exists",
            "Do not end a reply by only reporting what you read or learned",
            "continue a request made earlier in this chat that is not finished",
            "do not stop at 「まだです」: do it now",
            "do not just append sentences or sections",
            "Do not copy the question in; answer it within the document",
            NO_APOLOGY,
        ] {
            assert!(at(rule) < confirm, "{rule}");
        }
        assert!(prompt.contains(ARTIFACT_MAKE));
        let update = super::definitions()
            .into_iter()
            .find(|t| t.name == "update_artifact")
            .unwrap()
            .description;
        assert!(update
            .contains("直す所が決まっているときは、content で全体を書き直さずに edits を使う"));
        assert!(update.contains("今の中身に文や節を追加するだけにせず"));
        assert!(update.contains("content で全体を書き直す。"));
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
        for text in [&system_prompt(""), COMMENT_RULE] {
            assert!(text.contains("only facts"), "{text}");
            assert!(text.contains("what was not done"), "{text}");
            assert!(text.contains("With no fact to write"), "{text}");
        }
        let text = &*tool.description;
        assert!(text.contains("事実だけ"), "{text}");
        assert!(text.contains("していないこと"), "{text}");
        assert!(text.contains("書く事実がなければ"), "{text}");
    }

    #[test]
    fn urls_the_bot_makes_for_a_task_go_into_the_task_urls() {
        let prompt = system_prompt("");
        let line = prompt
            .lines()
            .find(|l| l.contains("something with a URL"))
            .unwrap();
        for part in [
            "add_urls of update_task",
            "URL field",
            TERMINAL,
            RUN_AGENT,
            RUN_AGENTS,
        ] {
            assert!(line.contains(part), "{part}: {line}");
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
                    "{} の required うものを見: {key}",
                    tool.name
                );
            }
            assert_ne!(summary(&tool.name, &json!({})), tool.name);
        }
    }

    #[test]
    fn every_defined_tool_is_implemented() {
        let mut store = Store::open_in_memory().unwrap();
        for tool in definitions() {
            if in_app_only(&tool.name) {
                continue;
            }
            if let Err(error) = execute(&mut store, None, &tool.name, &json!({})) {
                assert!(
                    !error.contains(&super::unknown_tool("")),
                    "{}: {error}",
                    tool.name
                );
            }
        }
    }

    #[test]
    fn limits_in_the_api_match_the_code() {
        use malakt_core::{alert, pomodoro, repeat, schedule};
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
            let subtasks = p["subtasks"]["description"].as_str().unwrap();
            assert!(subtasks.contains(&format!("{} 件まで", schedule::MAX_SUBTASKS)));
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
        for tool in definitions() {
            let reads = tool.name.starts_with("list_") || tool.name.starts_with("get_");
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
        let moved = run(
            &mut store,
            "update_workspace",
            json!({"id": work["id"], "name": "会社", "parent_id": home["id"]}),
        );
        assert_eq!(moved["name"], "会社");
        assert_eq!(moved["parent_id"], home["id"]);
        let err = execute(
            &mut store,
            None,
            "update_workspace",
            &json!({"id": home["id"], "name": "x", "parent_id": work["id"]}),
        )
        .unwrap_err();
        assert!(super::Rejected::WorkspaceCycle.shows(&err), "{err}");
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

        let local = run(
            &mut store,
            "create_person",
            json!({"name": "x0gv8vq4", "workspace_id": home["id"]}),
        );
        assert_eq!(local["workspace_ids"], json!([home["id"]]));
        let changed = run(
            &mut store,
            "update_person",
            json!({"id": local["id"], "name": "x0gv8vq4さん", "note": "うと", "workspace_ids": []}),
        );
        assert_eq!(changed["name"], "x0gv8vq4さん");
        assert_eq!(changed["note"], "うと");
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

        let task = run(
            &mut store,
            "create_task",
            json!({"title": "だかフワ", "workspace_id": home["id"]}),
        );
        let review = run(
            &mut store,
            "add_comment",
            json!({"task_id": task["id"], "body": "フワした感", "review": true}),
        );
        run(
            &mut store,
            "add_comment",
            json!({"task_id": task["id"], "body": "OK です", "reply_to": review["id"]}),
        );
        let updated = run(
            &mut store,
            "update_comment",
            json!({"id": review["id"], "body": "は何という考", "pinned": true, "resolved": true}),
        );
        assert_eq!(updated["body"], "は何という考");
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
        let ws = run(&mut store, "create_workspace", json!({"name": "のは時"}));
        let other = run(&mut store, "create_workspace", json!({"name": "かも"}));
        let p = run(&mut store, "create_person", json!({"name": "mjqq5dfm"}));
        let dir = tempfile::tempdir().unwrap();
        let saved = run(
            &mut store,
            "update_workspace_settings",
            json!({
                "id": ws["id"], "date": "2026-12-20", "due": "relative", "due_days": -7,
                "due_time": "18:00", "priority": "high", "assignee_ids": [p["id"]],
                "categories": ["たし"], "description": "を捕えて:", "link_workspace_ids": [other["id"]],
                "terminal_dir": dir.path().display().to_string(),
            }),
        );
        assert_eq!(saved["date"], "2026-12-20");
        assert_eq!(saved["due"], "relative");
        assert_eq!(saved["due_days"], -7);
        assert_eq!(saved["priority"], "high");
        let days = run(
            &mut store,
            "update_workspace_settings",
            json!({"id": ws["id"], "due_days": -3}),
        );
        assert_eq!(days["due_days"], -3);
        assert_eq!(days["due_time"], "18:00");
        let draft = store.draft_for(ws["id"].as_str(), "こで").unwrap();
        assert_eq!(draft.due.as_deref(), Some("2026-12-17 18:00"));
        assert_eq!(
            draft.assignee_ids,
            vec![p["id"].as_str().unwrap().to_owned()]
        );

        for bad in [
            json!({"id": ws["id"], "date": "いとも思わな", "categories": ["x"]}),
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
        assert_eq!(after["categories"], json!(["たし"]));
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
    fn every_skill_reaches_the_bot_however_many_there_are() {
        let mut store = Store::open_in_memory().unwrap();
        let place = store.create_workspace(None, "q7xk2mvp").unwrap();
        for (scope, mark) in [(None, "g"), (Some(place.id.as_str()), "w")] {
            for n in 0..120 {
                run(
                    &mut store,
                    "create_ai_skill",
                    json!({"workspace_id": scope, "name": format!("{mark}{n}z"), "body": format!("q7x{mark}{n}z")}),
                );
            }
        }
        let told = all_skills(&store, &[&place.id]).unwrap();
        assert!(told.contains("ワークスペース「q7xk2mvp」のスキル\n"));
        for n in 0..120 {
            assert!(told.contains(&format!("- g{n}z（")));
            assert!(told.contains(&format!("- w{n}z（")));
        }
    }

    fn all_skills(store: &Store, places: &[&str]) -> malakt_core::Result<String> {
        let all = [
            global_skills(store, skills_room(None))?,
            workspace_skills(store, places, skills_room(None))?,
        ];
        Ok(all.join("\n").trim().to_owned())
    }

    #[test]
    fn the_skills_of_a_workspace_are_told_again_only_when_they_change() {
        use crate::wire::Turn;
        let mut turns = Vec::new();
        let mut say = |skills: &str| {
            let note = workspace_skills_note(&turns, skills);
            let text = format!("吾輩は猫である\n\n{}", note.clone().unwrap_or_default());
            turns.push(Turn::User(text));
            note
        };
        assert_eq!(say(""), None);
        assert!(say("- q7xk2m").unwrap().ends_with("\n- q7xk2m"));
        assert_eq!(say("- q7xk2m"), None);
        assert!(say("- h3nd8").unwrap().ends_with("\n- h3nd8"));
        assert!(say("").unwrap().ends_with("なし"));
        assert_eq!(say(""), None);
        assert!(say("- q7xk2m").is_some());
    }

    #[test]
    fn a_long_list_shortens_the_skills_used_least_and_keeps_every_name() {
        let mut store = Store::open_in_memory().unwrap();
        let mut ids = Vec::new();
        for n in 0..30 {
            let about = "吾輩は猫である。名前はまだ無い。どこで生れたかとんと見当がつかぬ。";
            let body = format!("---\nname: k{n}z\ndescription: {about}\n---\nq7x{n}");
            let made = store.create_ai_skill(None, "", &body).unwrap();
            ids.push(made.id);
        }
        let every = store.create_ai_skill(None, "h3nd8", "m5zg7q").unwrap();
        let about = SkillPatch {
            description: Some("どの作業でも守る: m5zg7q".into()),
            ..SkillPatch::default()
        };
        store.update_ai_skill(&every.id, &about).unwrap();
        run(&mut store, "list_ai_skills", json!({"ids": [ids[7]]}));
        let whole = global_skills(&store, 100_000).unwrap();
        assert_eq!(whole.matches("見当がつかぬ。").count(), 30);
        let line = |text: &str, name: &str| {
            let found = text.lines().find(|l| l.starts_with(&format!("- {name}（")));
            found.unwrap().to_owned()
        };
        let room = crate::compact::tokens_of(&whole) * 9 / 10;
        let some = global_skills(&store, room).unwrap();
        assert!(crate::compact::tokens_of(&some) <= room + 31);
        assert!(line(&some, "k0z").ends_with('…'));
        assert!(line(&some, "k7z").ends_with("見当がつかぬ。"));
        let least = global_skills(&store, 1).unwrap();
        for n in 0..30 {
            assert!(line(&least, &format!("k{n}z")).ends_with('）'));
        }
        assert!(line(&least, "h3nd8").ends_with(": どの作業でも、中身を読んで守る"));
        let middle = global_skills(&store, crate::compact::tokens_of(&least) + 20).unwrap();
        assert!(line(&middle, "h3nd8").ends_with("どの作業でも守る: m5zg7q"));
    }

    #[test]
    fn an_agent_is_given_the_names_and_the_files_to_read() {
        let (_home, mut store) = with_folder_skills(&[(folders::AGENTS, "q7xk2m")]);
        let place = store.create_workspace(None, "k4pzw8ne").unwrap();
        let own = store
            .create_ai_skill(None, "h3nd8", "吾輩は猫である。名前はまだ無い。")
            .unwrap();
        let near = store
            .create_ai_skill(Some(&place.id), "m5zg7", "どこで生れたか")
            .unwrap();
        let root = tempfile::tempdir().unwrap();
        let root = root.path().join("staged");
        let given = agent_skills(
            &store,
            crate::agent::Cli::Claude,
            &Shell::standard(),
            &[&place.id],
            &root,
        )
        .unwrap();
        let file = |id: &str| crate::stage::skills_folder(&root).join(format!("{id}.md"));
        let folder = store.folder_skills().unwrap()[0].dir.join("SKILL.md");
        assert_eq!(
            given.text,
            format!(
                "- h3nd8（{}）: 吾輩は猫である。\n- q7xk2m（{}）: 名前はまだ無い。\n\
                 ワークスペース「k4pzw8ne」のスキル\n- m5zg7（{}）: どこで生れたか",
                file(&own.id).display(),
                folder.display(),
                file(&near.id).display()
            )
        );
        assert_eq!(given.dirs.len(), 2);
        crate::stage::write_skills(&root, given.files).unwrap();
        let read = std::fs::read_to_string(file(&own.id)).unwrap();
        assert_eq!(read, "吾輩は猫である。名前はまだ無い。\n");
        crate::stage::clear_all(&root).unwrap();
        assert!(!file(&own.id).exists());
    }

    fn with_folder_skills(tools: &[(&str, &str)]) -> (tempfile::TempDir, Store) {
        let home = tempfile::tempdir().unwrap();
        for (tool, name) in tools {
            let dir = home.path().join(tool).join("skills").join(name);
            std::fs::create_dir_all(&dir).unwrap();
            let text =
                format!("---\nname: {name}\ndescription: 名前はまだ無い。\n---\n吾輩は猫である。");
            std::fs::write(dir.join("SKILL.md"), text).unwrap();
            std::fs::write(dir.join("w3n8.md"), "どこで生れたか").unwrap();
        }
        let mut store = Store::open_in_memory().unwrap();
        for skill in store.ai_skills(None).unwrap() {
            store.delete_ai_skill(&skill.id).unwrap();
        }
        store.put_folder_skills(folders::read(&[Home::at(home.path())]));
        (home, store)
    }

    #[test]
    fn skills_in_folders_are_listed_read_and_set_like_the_others() {
        let (home, mut store) = with_folder_skills(&[(folders::CLAUDE, "q7xk2m")]);
        let id = "folder:q7xk2m";
        let folder = [".claude", "skills", "q7xk2m"]
            .iter()
            .fold(home.path().to_owned(), |at, part| at.join(part));
        assert_eq!(
            all_skills(&store, &[]).unwrap(),
            "- q7xk2m（ID: folder:q7xk2m）: 名前はまだ無い。"
        );
        let listed = run(&mut store, "list_ai_skills", json!({}))["folders"][0].clone();
        assert_eq!(listed["id"], id);
        assert_eq!(listed["folder"], folder.display().to_string());
        assert_eq!(listed.get("body"), None);
        let args = json!({"ids": [id]});
        let read = store
            .read_only(|store| execute(store, None, "list_ai_skills", &args))
            .unwrap()
            .unwrap();
        assert!(read.contains("吾輩は猫である。"), "{read}");
        assert!(store.skill_uses().unwrap().is_empty());
        let read = run(&mut store, "list_ai_skills", args);
        assert_eq!(read[0]["body"], "吾輩は猫である。");
        assert!(store.skill_uses().unwrap().contains_key(id));
        let args = json!({"ids": [id], "file": "w3n8.md"});
        let file = run(&mut store, "list_ai_skills", args);
        assert_eq!(file["text"], "どこで生れたか");
        let args = json!({"id": id, "enabled": false});
        assert_eq!(run(&mut store, "update_ai_skill", args)["enabled"], false);
        assert_eq!(all_skills(&store, &[]).unwrap(), "");
    }

    #[test]
    fn an_agent_is_given_only_the_folder_skills_it_does_not_read_itself() {
        use crate::agent::Cli;
        let all = [
            (folders::CLAUDE, "k1"),
            (folders::AGENTS, "k2"),
            (folders::CODEX, "k3"),
            (folders::CURSOR, "k4"),
            (folders::OPENCODE, "k5"),
            (folders::PI, "k6"),
        ];
        let (_home, mut store) = with_folder_skills(&all);
        let here = Shell::standard();
        let given = |store: &Store, cli, shell: &Shell| -> Vec<&str> {
            let root = std::path::Path::new("q7xk2mvp");
            let text = agent_skills(store, cli, shell, &[], root).unwrap().text;
            let names = all.iter().map(|(_, name)| *name);
            names
                .filter(|name| text.contains(&format!("- {name}（")))
                .collect()
        };
        for (cli, names) in [
            (Cli::Claude, vec!["k2", "k3", "k4", "k5", "k6"]),
            (Cli::Agy, vec!["k1", "k2", "k3", "k4", "k5", "k6"]),
            (Cli::Pi, vec!["k1", "k3", "k4", "k5"]),
            (Cli::Codex, vec!["k1", "k4", "k5", "k6"]),
            (Cli::Cursor, vec!["k5", "k6"]),
            (Cli::OpenCode, vec!["k3", "k4", "k6"]),
        ] {
            assert_eq!(given(&store, cli, &here), names, "{}", cli.key());
        }
        let elsewhere = Shell::Wsl {
            distro: "h3nd8wzr".into(),
        };
        assert_eq!(given(&store, Cli::Claude, &elsewhere).len(), 6);
        let off = json!({"id": "folder:k2", "enabled": false});
        run(&mut store, "update_ai_skill", off);
        assert_eq!(given(&store, Cli::Claude, &here), ["k3", "k4", "k5", "k6"]);
    }

    #[test]
    fn ai_skills_are_listed_added_changed_and_removed() {
        let mut store = Store::open_in_memory().unwrap();
        let preset = malakt_core::skills::PRESETS[0];
        let given = run(&mut store, "list_ai_skills", json!({}))["global"].clone();
        assert_eq!(given.as_array().map(Vec::len), Some(2));
        assert_eq!(given[0]["name"], preset.name);
        assert_eq!(given[0]["default"], true);
        for one in [&given[0], &given[1]] {
            run(&mut store, "delete_ai_skill", json!({"id": one["id"]}));
        }
        assert_eq!(
            run(&mut store, "list_ai_skills", json!({}))["global"],
            json!([])
        );
        assert!(!needs_confirmation("restore_default_ai_skills"));
        let back = run(&mut store, "restore_default_ai_skills", json!({}));
        assert_eq!(back[0]["body"], preset.body);
        assert_eq!(back[0]["default"], true);
        assert_eq!(
            run(&mut store, "restore_default_ai_skills", json!({})),
            json!([])
        );
        for one in [&back[0], &back[1]] {
            run(&mut store, "delete_ai_skill", json!({"id": one["id"]}));
        }
        let work = run(&mut store, "create_workspace", json!({"name": "仕事"}));
        let team = run(
            &mut store,
            "create_workspace",
            json!({"name": "チーム", "parent_id": work["id"]}),
        );
        let global = run(
            &mut store,
            "create_ai_skill",
            json!({"name": "もあとで聞", "body": "た時ばかりは"}),
        );
        assert_eq!(global["workspace_id"], Value::Null);
        assert_eq!(global["default"], false);
        assert_eq!(global["enabled"], true);
        let local = run(
            &mut store,
            "create_ai_skill",
            json!({"workspace_id": work["id"], "body": "PR は優先度を高"}),
        );
        assert_eq!(local["name"], malakt_core::skills::NEW_SKILL_NAME);
        let all = run(&mut store, "list_ai_skills", json!({}));
        assert_eq!(all["global"][0]["id"], global["id"]);
        assert_eq!(all["global"][0].get("body"), None);
        assert_eq!(all["workspaces"][0]["name"], "仕事");
        assert_eq!(all["workspaces"][0]["skills"][0]["id"], local["id"]);
        let own = run(
            &mut store,
            "list_ai_skills",
            json!({"workspace_id": team["id"]}),
        );
        assert_eq!(own, json!([]));

        let team_id = team["id"].as_str().unwrap();
        assert_eq!(
            all_skills(&store, &[]).unwrap(),
            format!(
                "- もあとで聞（ID: {}）: た時ばかりは",
                global["id"].as_str().unwrap()
            )
        );
        assert_eq!(
            all_skills(&store, &[team_id, team_id]).unwrap(),
            format!(
                "- もあとで聞（ID: {}）: た時ばかりは\nワークスペース「仕事」のスキル\n- 新規スキル（ID: {}）: PR は優先度を高",
                global["id"].as_str().unwrap(),
                local["id"].as_str().unwrap()
            )
        );
        let fit = run(
            &mut store,
            "create_ai_skill",
            json!({"body": "---\nname: h3nd8wzr\ndescription: 吾輩は猫である\n---\n名前はまだ無い"}),
        );
        assert_eq!(fit["description"], "吾輩は猫である");
        assert_eq!(fit["body"], "名前はまだ無い");
        assert!(all_skills(&store, &[]).unwrap().ends_with(&format!(
            "- h3nd8wzr（ID: {}）: 吾輩は猫である",
            fit["id"].as_str().unwrap()
        )));
        run(&mut store, "delete_ai_rule", json!({"id": fit["id"]}));
        let read = run(
            &mut store,
            "list_ai_skills",
            json!({"ids": [local["id"], global["id"]]}),
        );
        assert_eq!(read[0]["body"], "PR は優先度を高");
        assert_eq!(read[1]["body"], "た時ばかりは");
        let off = run(
            &mut store,
            "update_ai_skill",
            json!({"id": global["id"], "enabled": false, "name": "た時"}),
        );
        assert_eq!(off["name"], "た時");
        assert_eq!(all_skills(&store, &[]).unwrap(), "");
        for bad in [
            json!({"id": global["id"], "enabled": "sometimes"}),
            json!({"id": global["id"], "name": " "}),
            json!({"id": "nope"}),
        ] {
            assert!(
                execute(&mut store, None, "update_ai_skill", &bad).is_err(),
                "{bad}"
            );
        }
        assert!(!needs_confirmation("delete_ai_skill"));
        run(&mut store, "delete_ai_skill", json!({"id": global["id"]}));
        assert_eq!(
            run(&mut store, "list_ai_skills", json!({}))["global"],
            json!([])
        );
    }

    #[test]
    fn a_bot_lists_reads_and_restores_the_versions_of_an_artifact() {
        let mut store = Store::open_in_memory().unwrap();
        let made = run(
            &mut store,
            "create_artifact",
            json!({"title": "q7xk2mvp", "kind": "html", "content": "<p>w3nq</p>",
                   "files": [{"path": "a.txt", "content": "h2kd"}]}),
        );
        let id = made["id"].as_str().unwrap().to_owned();
        run(
            &mut store,
            "update_artifact",
            json!({"id": id, "content": "<p>r4ty</p>\n<p>w8dz</p>"}),
        );

        let versions = run(&mut store, "list_artifact_versions", json!({"id": id}));
        let shown: Vec<(i64, bool, i64, i64)> = versions
            .as_array()
            .unwrap()
            .iter()
            .map(|v| {
                (
                    v["n"].as_i64().unwrap(),
                    v["latest"].as_bool().unwrap(),
                    v["added"].as_i64().unwrap(),
                    v["removed"].as_i64().unwrap(),
                )
            })
            .collect();
        assert_eq!(shown, [(2, true, 2, 1), (1, false, 1, 0)]);
        assert_eq!(versions[0]["by"], "自分");
        let first = run(&mut store, "get_artifact", json!({"id": id, "revision": 1}));
        assert_eq!(first["content"], "<p>w3nq</p>");
        assert_eq!(first["revision"], 1);
        assert_eq!(
            run(
                &mut store,
                "get_artifact",
                json!({"id": id, "revision": 1, "path": "a.txt"})
            )["content"],
            "h2kd"
        );

        assert!(writes("restore_artifact_version"));
        assert!(!writes("list_artifact_versions"));
        let back = run(
            &mut store,
            "restore_artifact_version",
            json!({"id": id, "revision": 1}),
        );
        assert_eq!(back["restored"], 1);
        assert_eq!(
            run(&mut store, "get_artifact", json!({"id": id}))["content"],
            "<p>w3nq</p>"
        );
        let versions = run(&mut store, "list_artifact_versions", json!({"id": id}));
        assert_eq!(versions.as_array().unwrap().len(), 3);
        assert_eq!(versions[0]["restored"], 1);
        assert_eq!(
            run(&mut store, "get_artifact", json!({"id": id, "revision": 2}))["content"],
            "<p>r4ty</p>\n<p>w8dz</p>"
        );
    }

    #[test]
    fn artifacts_are_made_read_edited_and_removed() {
        use malakt_core::artifact;
        let mut store = Store::open_in_memory().unwrap();
        let task = run(&mut store, "create_task", json!({"title": "種族"}));
        let made = run(
            &mut store,
            "create_artifact",
            json!({"title": "かっ", "content": "<h1>かっ</h1><p>10 件</p>", "task_id": task["id"]}),
        );
        let id = made["id"].as_str().unwrap();
        assert_eq!(made["kind"], "html");
        assert_eq!(made["link"], artifact::url(id));
        assert_eq!(made["task_id"], task["id"]);
        assert_eq!(made.get("content"), None);
        assert_eq!(made["files"], json!([]));
        let mut listed = made.clone();
        listed.as_object_mut().unwrap().remove("files");
        let note = run(
            &mut store,
            "create_artifact",
            json!({"title": "メモ", "kind": "markdown", "content": "# メモ"}),
        );
        assert_eq!(note["kind"], "markdown");
        let all = run(&mut store, "list_artifacts", json!({}));
        assert_eq!(all.as_array().unwrap().len(), 2);
        let own = run(&mut store, "list_artifacts", json!({"task_id": task["id"]}));
        assert_eq!(own, json!([listed]));

        let edited = run(
            &mut store,
            "update_artifact",
            json!({"id": id, "title": "かっ（11 月）", "edits": [
                {"old": "10 件", "new": "12 件"},
                {"old": "<h1>かっ</h1>", "new": "<h1>かっ 11 月</h1>"},
            ]}),
        );
        assert_eq!(edited["title"], "かっ（11 月）");
        let read = run(&mut store, "get_artifact", json!({"id": id}));
        assert_eq!(read["content"], "<h1>かっ 11 月</h1><p>12 件</p>");
        for bad in [
            json!({"id": id, "edits": [{"old": "12 件", "new": "13 件"}, {"old": "に載", "new": "x"}]}),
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
            "<h1>かっ 11 月</h1><p>12 件</p>"
        );
        let whole = run(
            &mut store,
            "update_artifact",
            json!({"id": id, "content": "# かっ", "kind": "markdown", "task_id": ""}),
        );
        assert_eq!(whole["kind"], "markdown");
        assert_eq!(whole["task_id"], Value::Null);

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
            assert!(content.contains(&format!("{mb} MB まで")));
        }
    }

    #[test]
    fn a_page_is_composed_from_a_frame_and_parts_and_reads_back_as_markdown_only() {
        let mut store = Store::open_in_memory().unwrap();
        let layout = "<body><header><malakt-slot name=\"side\"></malakt-slot></header>\
            <article><malakt-slot name=\"main\"></malakt-slot></article></body>";
        let frame = run(
            &mut store,
            "create_artifact",
            json!({"title": "q7xk2mvp", "content": layout}),
        );
        let text = run(
            &mut store,
            "create_artifact",
            json!({
                "title": "w3n8c5rd", "kind": "markdown", "content": "# 吾輩は猫である。",
                "frame": "none",
            }),
        );
        assert_eq!(text["kind"], "markdown");
        let made = run(
            &mut store,
            "create_artifact",
            json!({
                "title": "p5tj2xnc", "kind": "html", "content": "", "folder": null, "files": [],
                "frame": frame["link"], "parts": [{"id": text["id"]}],
            }),
        );
        assert_eq!(made["kind"], "composed");
        let id = made["id"].as_str().unwrap();

        let read = run(&mut store, "get_artifact", json!({"id": id}));
        assert_eq!(read.get("content"), None);
        assert_eq!(
            read["frame"],
            json!({"id": frame["id"], "title": "q7xk2mvp", "slots": ["side", "main"]})
        );
        assert_eq!(
            read["parts"],
            json!([{
                "slot": "main", "id": text["id"], "title": "w3n8c5rd",
                "kind": "markdown", "content": "# 吾輩は猫である。",
            }])
        );
        assert!(!read.to_string().contains("header"), "{read}");

        run(
            &mut store,
            "update_artifact",
            json!({"id": text["id"], "edits": [{"old": "吾輩は猫である。", "new": "名前はまだ無い。"}]}),
        );
        assert!(store
            .artifact_page(id)
            .unwrap()
            .contains("<article><h1>名前はまだ無い。</h1></article>"));

        let side = run(
            &mut store,
            "create_artifact",
            json!({"title": "t6rc1vbn", "content": "<p>どこで生れたか</p>"}),
        );
        run(
            &mut store,
            "update_artifact",
            json!({
                "id": id, "frame": "", "content": "", "edits": [],
                "parts": [{"id": text["id"], "slot": "main"}, {"id": side["id"], "slot": "side"}],
            }),
        );
        run(
            &mut store,
            "update_artifact",
            json!({"id": id, "title": "n4tb7xsc", "frame": "", "parts": []}),
        );
        let read = run(&mut store, "get_artifact", json!({"id": id}));
        assert_eq!(read["title"], "n4tb7xsc");
        assert_eq!(read["frame"]["id"], frame["id"]);
        assert_eq!(
            read["parts"][1],
            json!({"slot": "side", "id": side["id"], "title": "t6rc1vbn", "kind": "html"})
        );
        let page = store.artifact_page(id).unwrap();
        assert!(
            page.contains("<header><p>どこで生れたか</p></header>"),
            "{page}"
        );

        let both =
            json!({"title": "k3vn8rtc", "content": "<p>何でも薄暗い</p>", "parts": [text["id"]]});
        let refused = execute(&mut store, None, "create_artifact", &both).unwrap_err();
        assert_eq!(refused, super::WIRED_HOLDS);
        let plain = run(
            &mut store,
            "create_artifact",
            json!({"title": "k3vn8rtc", "parts": [text["id"], side["link"]]}),
        );
        assert!(store
            .artifact_page(plain["id"].as_str().unwrap())
            .unwrap()
            .contains("<main><h1>名前はまだ無い。</h1><p>どこで生れたか</p></main>"));

        run(
            &mut store,
            "update_artifact",
            json!({"id": id, "title": "", "content": "", "parts": []}),
        );
        let bare = run(&mut store, "get_artifact", json!({"id": id}));
        assert_eq!(bare["title"], "n4tb7xsc");
        assert_eq!(bare["frame"]["id"], frame["id"]);
        assert_eq!(bare["parts"], json!([]));
        let page = store.artifact_page(id).unwrap();
        assert!(page.contains("<header></header>"), "{page}");

        for tool in ["create_artifact", "update_artifact"] {
            let tool = definitions().into_iter().find(|t| t.name == tool).unwrap();
            let p = &tool.schema["properties"];
            assert!(p["frame"]["description"].is_string(), "{}", tool.name);
            assert_eq!(p["parts"]["type"], "array", "{}", tool.name);
        }
        assert!(told().contains(super::FRAME_RULE));
    }

    #[test]
    fn markdown_goes_into_the_framework_the_app_finds_or_the_one_that_is_named() {
        let mut store = Store::open_in_memory().unwrap();
        let text = |title: &str, frame: Value| json!({"title": title, "kind": "markdown", "content": "# 吾輩は猫である。", "frame": frame});
        let bare = run(&mut store, "create_artifact", text("k3vn8rtc", json!(null)));
        assert_eq!(bare["kind"], "markdown");
        for key in ["frame", "part", "options", "next"] {
            assert_eq!(bare.get(key), None, "{key}");
        }

        let side_only = "<aside><malakt-slot name=\"side\"></malakt-slot></aside>";
        run(
            &mut store,
            "create_artifact",
            json!({"title": "h3nd8wzr", "content": side_only}),
        );
        let one = run(
            &mut store,
            "create_artifact",
            json!({"title": "q7xk2mvp", "content": "<article><malakt-slot></malakt-slot></article>"}),
        );
        let listed = run(&mut store, "list_artifacts", json!({}));
        let slots: Vec<_> = listed
            .as_array()
            .unwrap()
            .iter()
            .map(|row| (row["title"].as_str().unwrap(), row.get("slots").cloned()))
            .collect();
        assert!(
            slots.contains(&("q7xk2mvp", Some(json!(["main"])))),
            "{slots:?}"
        );
        assert!(
            slots.contains(&("h3nd8wzr", Some(json!(["side"])))),
            "{slots:?}"
        );
        assert!(slots.contains(&("k3vn8rtc", None)), "{slots:?}");

        let framed = run(&mut store, "create_artifact", text("w3n8c5rd", json!("")));
        assert_eq!(framed["kind"], "composed");
        assert_eq!(framed["title"], "w3n8c5rd");
        assert_eq!(
            framed["frame"],
            json!({"id": one["id"], "title": "q7xk2mvp"})
        );
        assert_eq!(framed["part"]["kind"], "markdown");
        assert_eq!(framed.get("options"), None);
        let page =
            |store: &Store, of: &Value| store.artifact_page(of["id"].as_str().unwrap()).unwrap();
        assert!(
            page(&store, &framed).contains("<article><h1>吾輩は猫である。</h1></article>"),
            "{}",
            page(&store, &framed)
        );
        run(
            &mut store,
            "update_artifact",
            json!({"id": framed["part"]["id"], "content": "名前はまだ無い。"}),
        );
        assert!(page(&store, &framed).contains("<article><p>名前はまだ無い。</p></article>"));

        for word in ["none", "なし", NO_FRAME] {
            let plain = run(&mut store, "create_artifact", text("t6rc1vbn", json!(word)));
            assert_eq!(plain["kind"], "markdown", "{word}");
            assert_eq!(plain.get("options"), None, "{word}");
        }

        std::thread::sleep(std::time::Duration::from_millis(2));
        let long = "ここで始めて人間というものを見た。しかもあとで聞くとそれは書生という人間中で一番獰悪な種族であったそうだ。";
        assert!(long.chars().count() > MAX_CHOICE_CHARS);
        let two = run(
            &mut store,
            "create_artifact",
            json!({"title": long, "content": "<section><malakt-slot name=\"main\"/></section>"}),
        );
        let asked = run(&mut store, "create_artifact", text("p5tj2xnc", json!(null)));
        assert_eq!(asked["kind"], "markdown");
        assert_eq!(
            asked["frames"],
            json!([
                {"id": two["id"], "title": long},
                {"id": one["id"], "title": "q7xk2mvp"},
            ])
        );
        let options: Vec<String> = serde_json::from_value(asked["options"].clone()).unwrap();
        let short: String = long.chars().take(MAX_CHOICE_CHARS - 1).collect();
        assert_eq!(
            options,
            [format!("{short}…"), "q7xk2mvp".into(), NO_FRAME.into()]
        );
        assert!(options.len() <= MAX_CHOICES);
        assert!(options
            .iter()
            .all(|o| o.chars().count() <= MAX_CHOICE_CHARS));
        let next = asked["next"].as_str().unwrap();
        assert!(
            next.contains("ask_choice") && next.contains(NO_FRAME),
            "{next}"
        );

        let picked = run(
            &mut store,
            "create_artifact",
            json!({"title": "p5tj2xnc", "frame": options[0], "parts": [asked["id"]]}),
        );
        assert_eq!(picked["kind"], "composed");
        assert!(
            page(&store, &picked).contains("<section><h1>吾輩は猫である。</h1></section>"),
            "{}",
            page(&store, &picked)
        );

        let ruled = run(
            &mut store,
            "create_artifact",
            text("n4tb7xsc", json!("Q7XK2MVP")),
        );
        assert_eq!(ruled["frame"]["id"], one["id"]);
        assert_eq!(ruled.get("options"), None);
        let by_id = run(
            &mut store,
            "create_artifact",
            text("n4tb7xsc", two["link"].clone()),
        );
        assert_eq!(by_id["frame"]["id"], two["id"]);

        let count = store.artifacts().unwrap().len();
        let missing = text("n4tb7xsc", json!("y9fz3wqd"));
        let refused = execute(&mut store, None, "create_artifact", &missing).unwrap_err();
        assert_eq!(
            refused,
            super::no_framework("y9fz3wqd", &format!("「{long}」「q7xk2mvp」「h3nd8wzr」"))
        );
        assert_eq!(store.artifacts().unwrap().len(), count);
        run(
            &mut store,
            "create_artifact",
            json!({"title": "y9fz3wqd", "content": "<nav><malakt-slot></malakt-slot></nav>"}),
        );
        let found = run(&mut store, "create_artifact", missing);
        assert!(page(&store, &found).contains("<nav><h1>吾輩は猫である。</h1></nav>"));

        run(
            &mut store,
            "create_artifact",
            json!({"title": "dtf9mki3", "content": "<div><malakt-slot></malakt-slot></div>"}),
        );
        let crowded = run(&mut store, "create_artifact", text("jf1bc25g", json!(null)));
        assert_eq!(crowded["frames"].as_array().unwrap().len(), 4);
        let offered = crowded["options"].as_array().unwrap();
        assert_eq!(offered.len(), MAX_CHOICES);
        assert_eq!(offered.last(), Some(&json!(NO_FRAME)));

        let prompt = told();
        for word in [super::FRAME_RULE, "framework", "options", "ask_choice"] {
            assert!(prompt.contains(word), "{word}");
        }
    }

    #[test]
    fn a_new_artifact_belongs_to_the_task_it_names_and_takes_an_empty_parts_text() {
        let mut store = Store::open_in_memory().unwrap();
        let task = run(&mut store, "create_task", json!({"title": "19i3322j"}));
        let memo = run(
            &mut store,
            "create_artifact",
            json!({"title": "65hk18g1", "kind": "markdown", "content": "# 吾輩は猫である。",
                "task_id": task["id"]}),
        );
        assert_eq!(memo["task_id"], task["id"]);
        let page = run(
            &mut store,
            "create_artifact",
            json!({"title": "181a40kr", "content": "<p>名前はまだ無い。</p>", "parts": ""}),
        );
        assert_eq!(page["kind"], "html");
    }

    #[test]
    fn the_context_note_tells_the_size_and_a_framework_choice_keeps_a_title_of_the_full_length() {
        assert_eq!(
            context_note("mlxdebfc"),
            format!("{CONTEXT_NOTE_HEAD}mlxdebfc.")
        );
        let full: String = "吾輩は猫である。"
            .chars()
            .cycle()
            .take(MAX_CHOICE_CHARS)
            .collect();
        assert_eq!(frame_choice(&full), full);
    }

    #[test]
    fn a_bot_is_told_that_editing_happens_on_the_page_as_it_is_shown() {
        let prompt = told();
        assert!(prompt.contains(DIRECT_EDIT));
        for word in [
            "「ダイレクトに編集」「プレビュー編集」「その場で編集」",
            "Ctrl+E",
            "<text>",
            "<tspan>",
            "<malakt-slot>",
            "window.malakt.edit()",
        ] {
            assert!(DIRECT_EDIT.contains(word), "{word}");
        }
    }

    #[test]
    fn artifacts_take_built_folders_and_files_beside_the_page() {
        let mut store = Store::open_in_memory().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let dist = dir.path().join("dist");
        std::fs::create_dir_all(dist.join("assets")).unwrap();
        std::fs::write(
            dist.join("index.html"),
            "<div id=\"root\"></div><script type=\"module\" src=\"/assets/app.js\"></script>",
        )
        .unwrap();
        std::fs::write(dist.join("assets").join("app.js"), "let a = 1;").unwrap();
        std::fs::write(
            dist.join("assets").join("cat.png"),
            [0x89, b'P', b'N', b'G'],
        )
        .unwrap();
        let made = run(
            &mut store,
            "create_artifact",
            json!({"title": "吾輩", "folder": dist.to_string_lossy()}),
        );
        let id = made["id"].as_str().unwrap();
        assert_eq!(made["kind"], "html");
        assert_eq!(
            made["files"],
            json!([{"path": "assets/app.js", "size": 10}, {"path": "assets/cat.png", "size": 4}])
        );
        let read = run(&mut store, "get_artifact", json!({"id": id}));
        assert!(read["content"].as_str().unwrap().contains("/assets/app.js"));
        assert_eq!(read["files"], made["files"]);
        assert_eq!(
            run(
                &mut store,
                "get_artifact",
                json!({"id": id, "path": "assets/app.js"})
            ),
            json!({"path": "assets/app.js", "size": 10, "content": "let a = 1;"})
        );

        let changed = run(
            &mut store,
            "update_artifact",
            json!({"id": id, "files": [{"path": "openapi.yaml", "content": "openapi: 3.1.0"}], "remove_files": ["assets/cat.png"]}),
        );
        assert_eq!(
            changed["files"],
            json!([{"path": "assets/app.js", "size": 10}, {"path": "openapi.yaml", "size": 14}])
        );

        std::fs::remove_file(dist.join("assets").join("cat.png")).unwrap();
        std::fs::write(dist.join("index.html"), "<p>猫</p>").unwrap();
        std::fs::write(dist.join("assets").join("app.js"), "let a = 2;").unwrap();
        let again = run(
            &mut store,
            "update_artifact",
            json!({"id": id, "folder": dist.to_string_lossy()}),
        );
        assert_eq!(
            again["files"],
            json!([{"path": "assets/app.js", "size": 10}])
        );
        assert_eq!(
            run(&mut store, "get_artifact", json!({"id": id}))["content"],
            "<p>猫</p>"
        );

        let inline = run(
            &mut store,
            "create_artifact",
            json!({"title": "名前", "content": "<script src=\"app.js\"></script>", "files": [{"path": "app.js", "content": "let b = 1;"}]}),
        );
        assert_eq!(inline["files"], json!([{"path": "app.js", "size": 10}]));
        assert_eq!(store.artifacts().unwrap().len(), 2);
    }

    #[test]
    fn rewrites_that_fill_every_field_replace_the_artifact() {
        let mut store = Store::open_in_memory().unwrap();
        let made = run(
            &mut store,
            "create_artifact",
            json!({"title": "かっ", "kind": "markdown", "content": "# かっ"}),
        );
        let id = made["id"].as_str().unwrap();

        let filled = run(
            &mut store,
            "update_artifact",
            json!({"id": id, "title": "", "kind": "", "content": "<h1>吾輩</h1>", "edits": []}),
        );
        assert_eq!(filled["title"], "かっ");
        assert_eq!(filled["kind"], "markdown");
        assert_eq!(
            run(&mut store, "get_artifact", json!({"id": id}))["content"],
            "<h1>吾輩</h1>"
        );
        run(
            &mut store,
            "update_artifact",
            json!({"id": id, "content": "", "edits": [{"old": "吾輩", "new": "猫"}]}),
        );
        run(
            &mut store,
            "update_artifact",
            json!({"id": id, "edits": "[{\"old\": \"猫\", \"new\": \"名前\"}]"}),
        );
        assert_eq!(
            run(&mut store, "get_artifact", json!({"id": id}))["content"],
            "<h1>名前</h1>"
        );
    }

    #[test]
    fn tasks_say_who_made_them_and_where_they_sync() {
        let mut store = Store::open_in_memory().unwrap();
        let mine = run(&mut store, "create_task", json!({"title": "買い物"}));
        assert_eq!(mine["created_by"], "自分");
        store.set_actor(malakt_core::Actor::sync("dav.ij8nrifm.example"));
        let draft = malakt_core::TaskDraft::titled("である吾輩は猫");
        let synced = store.create_task(None, &draft).unwrap();
        store.set_actor(malakt_core::Actor::Me);
        let got = run(&mut store, "get_task", json!({"id": synced.id}));
        assert_eq!(got["created_by"], "同期: CalDAV（dav.ij8nrifm.example）");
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
            let title = format!("何と {n}");
            run(
                &mut store,
                "create_task",
                json!({"title": title, "workspace_id": home["id"]}),
            );
        }
        run(
            &mut store,
            "create_task",
            json!({"title": "があったばかり", "workspace_id": work["id"]}),
        );
        run(&mut store, "create_task", json!({"title": "る吾輩はここ"}));
        let list = run(&mut store, "list_workspaces", json!({}));
        let row = |id: &Value| {
            list.as_array()
                .unwrap()
                .iter()
                .find(|w| &w["id"] == id)
                .unwrap()
                .clone()
        };
        let recent: Vec<String> = (3..=10).rev().map(|n| format!("何と {n}")).collect();
        assert_eq!(row(&home["id"])["recent_tasks"], json!(recent));
        assert_eq!(row(&work["id"])["recent_tasks"], json!(["があったばかり"]));
        let empty = run(&mut store, "create_workspace", json!({"name": "ら"}));
        let list = run(&mut store, "list_workspaces", json!({}));
        let row = list
            .as_array()
            .unwrap()
            .iter()
            .find(|w| w["id"] == empty["id"])
            .unwrap();
        assert_eq!(row["recent_tasks"], json!([]));
        let prompt = system_prompt("");
        assert!(prompt.contains("タスクの入れ先"), "{prompt}");
        assert!(prompt.contains("comes next from now"), "{prompt}");
    }

    #[test]
    fn an_svg_the_ai_writes_and_a_large_picture_both_go_into_one_background() {
        let mut store = Store::open_in_memory().unwrap();
        let id = run(&mut store, "list_ai_bots", json!({}))[0]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M12 21L3 12A5 5 0 0 1 12 6A5 5 0 0 1 21 12Z" fill="#f39"/></svg>"##;
        let made = run(&mut store, "create_image", json!({"svg": svg}));
        let heart = made["name"].as_str().unwrap().to_owned();
        assert!(malakt_core::icon::is_custom(&heart), "{made}");
        assert_eq!(
            store.custom_icon(&heart).unwrap().as_deref(),
            Some(svg.as_bytes())
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("q7xk2mvp k3wz.png");
        image::RgbaImage::from_pixel(1200, 700, image::Rgba([40, 90, 200, 255]))
            .save(&path)
            .unwrap();
        let set = run(
            &mut store,
            "update_ai_bot",
            json!({"id": id, "background": format!(
                "image:\"{}\",veil=0 sparkle:count=500,shape={heart},size=4-30 fall:shape=heart,count=80 vivid",
                path.display()
            )}),
        );
        let background = set["background"].as_str().unwrap().to_owned();
        let scene = malakt_core::bots::Scene::parse(&background).unwrap();
        let photo = match &scene.layers[0] {
            malakt_core::bots::Layer::Paint(malakt_core::bots::Backdrop::Image(name), _) => {
                name.clone()
            }
            other => panic!("{other:?}"),
        };
        assert_eq!(
            background,
            format!(
                "image:{photo},veil=0 vivid sparkle:count=500,size=4-30,shape={heart} fall:count=80,shape=heart"
            )
        );
        assert_eq!(
            store.custom_icon(&photo).unwrap(),
            Some(std::fs::read(&path).unwrap())
        );
    }

    #[test]
    fn an_image_file_becomes_the_bot_background_and_its_name_can_be_reused() {
        let mut store = Store::open_in_memory().unwrap();
        let id = run(&mut store, "list_ai_bots", json!({}))[0]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("q7xk2mvp.svg");
        std::fs::write(
            &path,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><rect width="8" height="8" fill="#f9c"/></svg>"##,
        )
        .unwrap();
        let path = path.to_string_lossy().into_owned();
        let set = run(
            &mut store,
            "update_ai_bot",
            json!({"id": id, "background": format!("image:{path}")}),
        );
        let background = set["background"].as_str().unwrap().to_owned();
        let name = background.strip_prefix("image:").unwrap();
        assert!(malakt_core::icon::is_custom(name), "{background}");
        assert_eq!(store.custom_icons().unwrap(), [name.to_owned()]);
        assert_eq!(
            store.custom_icon(name).unwrap(),
            Some(std::fs::read(&path).unwrap())
        );
        run(
            &mut store,
            "update_ai_bot",
            json!({"id": id, "background": "tint"}),
        );
        let bare = run(
            &mut store,
            "update_ai_bot",
            json!({"id": id, "background": path}),
        );
        assert_eq!(bare["background"], background.as_str());
        let moving = run(
            &mut store,
            "update_ai_bot",
            json!({"id": id, "background": format!("image:{path} spin sparkle vivid")}),
        );
        assert_eq!(
            moving["background"],
            format!("{background} vivid spin sparkle")
        );
        run(
            &mut store,
            "update_ai_bot",
            json!({"id": id, "background": ""}),
        );
        let named = run(
            &mut store,
            "update_ai_bot",
            json!({"id": id, "background": background}),
        );
        assert_eq!(named["background"], background.as_str());
        assert_eq!(store.custom_icons().unwrap().len(), 1);

        let missing = dir.path().join("k3wz7pqd.svg");
        let error = execute(
            &mut store,
            None,
            "update_ai_bot",
            &json!({"id": id, "background": format!("image:{}", missing.display())}),
        )
        .unwrap_err();
        let not_found = malakt_core::bots::missing_background_image(&missing.display().to_string());
        assert!(error.contains(&not_found), "{error}");
        let error = execute(
            &mut store,
            None,
            "update_ai_bot",
            &json!({"id": id, "background": "q7xk2mvp"}),
        )
        .unwrap_err();
        let unknown = malakt_core::backdrop::unknown_token("q7xk2mvp");
        assert!(error.contains(&unknown), "{error}");
        assert_eq!(
            store.ai_bot(&id).unwrap().background.as_deref(),
            Some(background.as_str())
        );
    }

    #[test]
    fn ai_bots_are_added_changed_remember_and_removed() {
        let mut store = Store::open_in_memory().unwrap();
        let first = run(&mut store, "list_ai_bots", json!({}))[0].clone();
        assert_eq!(first["name"], "AI bot");
        let bot = run(
            &mut store,
            "create_ai_bot",
            json!({"name": "たば", "instructions": "敬語で短く答える"}),
        );
        assert_eq!(bot["name"], "たば");
        assert_eq!(bot["icon"], malakt_core::bots::DEFAULT_BOT_ICON);
        let id = bot["id"].as_str().unwrap();
        let changed = run(
            &mut store,
            "update_ai_bot",
            json!({"id": id, "name": "があ"}),
        );
        assert_eq!(changed["name"], "があ");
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
        assert!(execute(
            &mut store,
            None,
            "update_ai_bot",
            &json!({"id": id, "name": "えて煮て", "main": false})
        )
        .is_err());
        assert_eq!(store.ai_bot(id).unwrap().name, "があ");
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
            json!({"bot_id": id, "fact": "は時々我々を捕"}),
        );
        let bots = run(&mut store, "list_ai_bots", json!({}));
        assert_eq!(bots[1]["memories"], json!(["は時々我々を捕"]));
        let saved = store.ai_bot(id).unwrap();
        assert!(bot_prompt(&saved).contains(&persona_head("があ")));
        assert!(bot_prompt(&saved).contains("敬語で短く答える"));
        assert!(!bot_prompt(&saved).contains("は時々我々を捕"));
        assert!(bot_memory_note(&saved).contains("- は時々我々を捕"));
        run(
            &mut store,
            "forget_for_bot",
            json!({"bot_id": id, "fact": "は時々我々を捕"}),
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
        let file = dir.path().join("いう.txt");
        std::fs::write(&file, "100 深").unwrap();
        let added = run(
            &mut store,
            "add_attachment",
            json!({"task_id": a["id"], "path": file.display().to_string()}),
        );
        assert_eq!(added["name"], "いう.txt");
        let read = run(&mut store, "get_task", json!({"id": a["id"]}));
        assert_eq!(read["attachments"][0]["id"], added["id"]);
        assert!(confirmation_text(
            &store,
            "delete_attachment",
            &json!({"id": added["id"]}),
            &Shell::Cmd
        )
        .contains("いう.txt"));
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
        .starts_with(&super::Rejected::NotAFile("").headline()));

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
            json!({"title": "c", "workspace_id": w1a["id"], "categories": ["感じ"]}),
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
            json!(["感じ"])
        );
        assert_eq!(
            run(
                &mut store,
                "list_categories",
                json!({"workspace_id": w1a["id"]})
            ),
            json!(["感じ"])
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
                {"workspace_id": w1["id"], "workspace": "W1", "categories": ["感じ"]},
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
            json!({"name": "我々", "parent_id": ws["id"]}),
        );
        assert_eq!(inner["parent_id"], ws["id"]);
        let person = run(&mut store, "create_person", json!({"name": "果"}));

        let task = run(
            &mut store,
            "create_task",
            json!({
                "title": "たそうだこ", "workspace_id": inner["id"], "priority": "high",
                "due": "2026-12-01", "assignee_ids": [person["id"]], "categories": ["買い物"],
            }),
        );
        assert_eq!(task["status"], "needs_action");
        assert_eq!(task["priority"], "high");
        assert_eq!(task["due"], "2026-12-01");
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

        let changed = run(
            &mut store,
            "update_task",
            json!({"id": id, "status": "in_process", "due": null, "percent": 40}),
        );
        assert_eq!(changed["title"], "たそうだこ");
        assert_eq!(changed["status"], "in_process");
        assert_eq!(changed["due"], Value::Null);
        assert_eq!(changed["percent"], 40);
        assert_eq!(changed["priority"], "high");
        assert_eq!(changed["assignee_ids"], json!([person["id"]]));

        run(
            &mut store,
            "add_comment",
            json!({"task_id": id, "body": "あったば"}),
        );
        let sub = run(
            &mut store,
            "create_task",
            json!({"title": "前はまだ無", "parent_id": id}),
        );
        let read = run(&mut store, "get_task", json!({"id": id}));
        assert_eq!(read["comments"][0]["body"], "あったば");
        assert_eq!(read["subtasks"][0]["id"], sub["id"]);

        let found = run(&mut store, "list_tasks", json!({"workspace_id": ws["id"]}));
        assert_eq!(found["total"], 1);
        assert!(found["tasks"][0].get("description").is_none());
        let unfiled = run(&mut store, "list_tasks", json!({"workspace_id": "unfiled"}));
        assert_eq!(unfiled["tasks"][0]["id"], sub["id"]);
        let by_query = run(&mut store, "list_tasks", json!({"query": "たそうだ"}));
        assert_eq!(by_query["total"], 1);

        let moved = run(
            &mut store,
            "move_task",
            json!({"id": id, "workspace_id": null}),
        );
        assert_eq!(moved["workspace_id"], Value::Null);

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
                .contains("たそうだこ")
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
            json!({"name": "じが", "parent_id": ws["id"]}),
        );
        let task = run(
            &mut store,
            "create_task",
            json!({
                "title": "まだ無いどこ", "workspace_id": sub["id"],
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
        assert_eq!(phj6yuzl["workspace_ids"], json!([ws["id"]]));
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
        run(
            &mut store,
            "set_assignee",
            json!({"task_id": id, "person": " x0gv8vq4 ", "roles": ["C", "I"]}),
        );
        assert_eq!(store.people().unwrap().len(), 3);
        assert_eq!(roles(&store, &si8s3cou.id), ["C", "I"]);

        run(
            &mut store,
            "set_assignee",
            json!({"task_id": id, "person": "zcqb7stw", "roles": ["a"]}),
        );
        assert_eq!(roles(&store, phj6yuzl["id"].as_str().unwrap()), ["A"]);
        assert_eq!(roles(&store, &me.id), ["R"]);

        let t = run(
            &mut store,
            "update_task",
            json!({"id": id, "assignees": [{"person": "zcqb7stw"}, {"person": me.id, "roles": ["A"]}]}),
        );
        assert_eq!(t["assignee_ids"].as_array().unwrap().len(), 2);
        assert_eq!(roles(&store, &me.id), ["A"]);
        assert_eq!(roles(&store, phj6yuzl["id"].as_str().unwrap()), ["R"]);

        run(
            &mut store,
            "set_assignee",
            json!({"task_id": id, "person": "zcqb7stw", "roles": []}),
        );
        assert_eq!(
            store.task(&id).unwrap().assignee_ids,
            std::slice::from_ref(&me.id)
        );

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
        .starts_with(&super::Rejected::OneAccountable.headline()));
        assert!(fail(
            "update_task",
            json!({"id": id, "assignees": [{"person": "x"}, {"person": "x"}]})
        )
        .starts_with(&super::Rejected::ListedTwice("x").headline()));
        assert!(fail(
            "update_task",
            json!({"id": id, "assignees": [{"person": "x", "roles": []}]})
        )
        .starts_with(&super::roleless("x")));
        assert!(fail(
            "update_task",
            json!({"id": id, "assignees": [{"person": "x", "roles": ["Z"]}]})
        )
        .contains("roles"));
        assert!(fail(
            "set_assignee",
            json!({"task_id": id, "person": " ", "roles": ["R"]})
        )
        .contains("person"));
        assert!(fail(
            "set_assignee",
            json!({"task_id": "none", "person": "x", "roles": ["R"]})
        )
        .starts_with(&not_found()));
        assert!(store.people().unwrap().is_empty());
        assert_eq!(store.task(id).unwrap().title, "a");
    }

    #[test]
    fn assignee_ids_and_assignees_together_assign_everyone() {
        let mut store = Store::open_in_memory().unwrap();
        let me = store.create_person("q7xk2mvp", true).unwrap();
        let other = store.create_person("h3nd8wzr", false).unwrap();
        let made = run(
            &mut store,
            "create_task",
            json!({
                "title": "吾輩は猫である",
                "assignee_ids": [me.id, other.id],
                "assignees": [{"person": me.id, "roles": ["R", "A"]}],
            }),
        );
        assert_eq!(made["assignee_ids"], json!([me.id, other.id]));
        assert_eq!(made["assignees"][0]["roles"], json!(["R", "A"]));
        assert_eq!(made["assignees"][1]["roles"], json!(["R"]));

        let id = made["id"].as_str().unwrap();
        let changed = run(
            &mut store,
            "update_task",
            json!({
                "id": id,
                "assignee_ids": [],
                "assignees": [{"person": "m5tr9cqa", "roles": ["C"]}],
            }),
        );
        let added = store
            .people()
            .unwrap()
            .into_iter()
            .find(|p| p.name == "m5tr9cqa")
            .unwrap();
        assert_eq!(changed["assignee_ids"], json!([added.id]));
        assert_eq!(changed["assignees"][0]["roles"], json!(["C"]));

        let with_null_roles = run(
            &mut store,
            "update_task",
            json!({"id": id, "assignee_ids": [other.id], "assignees": null}),
        );
        assert_eq!(with_null_roles["assignee_ids"], json!([other.id]));
        let with_null_ids = run(
            &mut store,
            "update_task",
            json!({"id": id, "assignee_ids": null, "assignees": [{"person": me.id, "roles": ["A"]}]}),
        );
        assert_eq!(with_null_ids["assignee_ids"], json!([me.id]));
        assert_eq!(with_null_ids["assignees"][0]["roles"], json!(["A"]));
        let both_empty = run(
            &mut store,
            "update_task",
            json!({"id": id, "assignee_ids": [], "assignees": []}),
        );
        assert_eq!(both_empty["assignee_ids"], json!([]));

        for args in [
            json!({"title": "名前は", "assignee_ids": [other.id], "assignees": null}),
            json!({"title": "名前は", "assignee_ids": null, "assignees": [{"person": other.id}]}),
        ] {
            let made = run(&mut store, "create_task", args);
            assert_eq!(made["assignee_ids"], json!([other.id]));
        }
        let none = run(
            &mut store,
            "create_task",
            json!({"title": "まだ無い", "assignee_ids": [], "assignees": []}),
        );
        assert_eq!(none["assignee_ids"], json!([]));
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
        assert!(
            error.starts_with(&super::namesakes("zcqb7stw", 2, "")),
            "{error}"
        );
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
            json!({"title": "ある", "assignees": [{"person": me.id}, {"person": "zcqb7stw"}]}),
        );
        let id = task["id"].as_str().unwrap().to_owned();
        assert_eq!(task["assignees"][1]["done"], json!(false));
        let done = run(
            &mut store,
            "set_assignee_done",
            json!({"task_id": id, "person": "zcqb7stw", "done": true}),
        );
        assert_eq!(done["assignees"][1]["done"], json!(true));
        assert_eq!(done["status"], json!("needs_action"));
        let all = run(
            &mut store,
            "set_assignee_done",
            json!({"task_id": id, "person": me.id, "done": true}),
        );
        assert_eq!(all["status"], json!("completed"));
        let back = run(
            &mut store,
            "set_assignee_done",
            json!({"task_id": id, "person": phj6yuzl.id, "done": false}),
        );
        assert_eq!(back["status"], json!("in_process"));
        assert_eq!(back["assignees"][0]["done"], json!(true));
        assert_eq!(back["assignees"][1]["done"], json!(false));
        assert!(store.task(&id).unwrap().is_done_by(&me.id));
        for bad in [
            json!({"task_id": id, "person": stranger.id, "done": true}),
            json!({"task_id": id, "person": "mjqq5dfm", "done": true}),
            json!({"task_id": id, "person": "という話", "done": true}),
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
    fn the_keep_of_the_notices_is_read_and_changed() {
        let mut store = Store::open_in_memory().unwrap();
        let got = run(&mut store, "get_notice_keep", json!({}));
        assert_eq!(got, json!({"keep": "1w"}));
        let set = run(&mut store, "set_notice_keep", json!({"keep": "3m"}));
        assert_eq!(set, json!({"keep": "3m"}));
        let bad = json!({"keep": "2w"});
        assert!(execute(&mut store, None, "set_notice_keep", &bad).is_err());
        assert_eq!(
            store.notice_keep().unwrap(),
            malakt_core::notice::NoticeKeep::Quarter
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
        let off = run(&mut store, "set_done_notices", json!({"enabled": false}));
        assert_eq!(off["enabled"], json!(false));
        assert_eq!(off["when"], json!("finished"));
        for bad in [
            json!({"roles": []}),
            json!({"roles": ["X"]}),
            json!({"when": "sometimes"}),
            json!({"muted_people": ["という話"]}),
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
            fail("create_task", json!({"title": "a", "due": "なかった"}))
                .starts_with(&malakt_core::Error::Invalid(String::new()).to_string())
        );
        assert!(fail("update_task", json!({"id": "none"})).starts_with(&not_found()));
        assert!(fail("list_tasks", json!({"workspace_id": "none"})).starts_with(&not_found()));
        assert!(fail("delete_task", json!({"id": "none"})).starts_with(&not_found()));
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
        let args = json!({"command": "ls -la", "explain": "q7xk2mvp"});
        let text = confirmation_text(&store, RUN_SHELL, &args, &wsl);
        assert_eq!(
            text,
            "q7xk2mvp\n\n次のコマンドを WSL の Ubuntu で実行します。\nls -la"
        );
        assert!(confirmation_text(&store, "delete_task", &json!({"id": "x"}), &wsl).contains("x"));
    }

    #[test]
    fn the_shell_is_named_with_each_message() {
        let pwsh = Shell::PowerShell {
            program: "pwsh.exe".into(),
            legacy: false,
        };
        let note = shell_note(&pwsh, false);
        assert!(note.starts_with(&shell_place("PowerShell 7", false)));
        assert!(note.contains(crate::shell::PS_GUIDE));
        let note = shell_note(
            &Shell::Wsl {
                distro: "Ubuntu".into(),
            },
            true,
        );
        assert!(note.contains(&shell_place("WSL の Ubuntu", true)));
    }

    #[test]
    fn every_shell_is_told_how_to_put_files_into_a_folder() {
        for shell in [
            Shell::Cmd,
            Shell::PowerShell {
                program: "pwsh.exe".into(),
                legacy: true,
            },
            Shell::Wsl {
                distro: "r4kz".into(),
            },
            Shell::Unix {
                program: "bash".into(),
            },
        ] {
            let note = shell_note(&shell, false);
            assert!(note.contains(MKDIR_ONLY) && note.contains(INTO_FOLDER));
        }
    }

    #[test]
    fn the_folder_for_handed_files_is_named_as_the_shell_reads_it() {
        let folder = r"C:\q7xk2mvp\malakt-mahoz";
        let wsl = Shell::Wsl {
            distro: "Ubuntu".into(),
        };
        assert_eq!(
            save_note(&wsl, folder),
            save_rule("/mnt/c/q7xk2mvp/malakt-mahoz")
        );
        assert_eq!(
            save_note(&Shell::Cmd, folder),
            save_rule(&super::with_wsl_form(
                folder,
                "/mnt/c/q7xk2mvp/malakt-mahoz"
            ))
        );
        assert_eq!(
            save_note(&Shell::Cmd, "/q7xk2mvp/malakt-mahoz"),
            save_rule("/q7xk2mvp/malakt-mahoz")
        );
        assert!(save_dir().is_some_and(|dir| dir.ends_with(SAVE_FOLDER)));
    }

    #[test]
    fn the_system_prompt_stays_the_same_between_requests() {
        let prompt = told();
        assert!(prompt.contains("github_fetch"));
        assert!(prompt.contains("repo_fetch"));
        assert!(prompt.contains(STAGE_RULE));
        for tool in [STAGE_FILES, IMPORT_STAGED] {
            assert!(STAGE_RULE.contains(tool), "{tool}");
        }
        assert!(prompt.contains(SHELL_RULE));
        assert!(!prompt.contains("PowerShell"));
        assert!(prompt.contains("without asking back"));
        assert!(prompt.contains("every requested operation with tools"));
        assert!(prompt.contains("get_customization"));
        assert!(prompt.contains("Do not invent limits"));
        assert!(prompt.contains(NO_APOLOGY));
        assert!(!prompt.contains("前提と指示"));
        let prompt = system_prompt(" PR である名前はまだ無 \n");
        assert!(prompt.ends_with(&format!("{SKILLS_HEAD}\nPR である名前はまだ無")));
        assert!(prompt.contains("create_ai_skill"));

        let note = turn_note(
            "2026-11-24 火曜日 23:05 UTC+09:00",
            "ユーザーは「家」を開いています。",
            "",
        );
        assert!(note.contains("今は 2026-11-24 火曜日 23:05 UTC+09:00 です。"));
        assert!(note.ends_with("「家」を開いています。"));
        assert!(turn_note("2026-11-24", "", "いうも").ends_with("です。\nいうも"));
        assert!(prompt.contains("comes next from now"));
        assert!(prompt.contains("is 00:00 tomorrow"));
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
        assert!(execute(
            &mut store,
            None,
            "update_task",
            &json!({"id": id, "estimate": "しかしそ"})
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
        let ws = run(&mut store, "create_workspace", json!({"name": "れは"}));
        let ws = ws["id"].as_str().unwrap().to_owned();
        let account = store
            .add_caldav_account(
                "https://dav.ij8nrifm.example/dav/",
                "me",
                "",
                &[],
                &[malakt_core::caldav::Found {
                    href: "/dav/cal/".into(),
                    name: "れは".into(),
                    read_only: false,
                }],
            )
            .unwrap();
        let cal = store.caldav_calendars(&account.id).unwrap().remove(0);
        store.link_caldav_calendar(&cal.id, Some(&ws)).unwrap();
        let task = run(
            &mut store,
            "create_task",
            json!({"workspace_id": ws, "title": "こで"}),
        );
        let id = task["id"].as_str().unwrap().to_owned();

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

    #[test]
    fn a_description_of_just_the_brief_length_is_not_cut() {
        use super::{listed, Listed, SKILL_BRIEF_CHARS};
        use malakt_core::skills::AiSkill;
        use malakt_core::Store;
        let store = Store::open_in_memory().unwrap();
        let row = |id: &str, description: &str| {
            Listed::named(AiSkill {
                id: id.into(),
                workspace_id: None,
                name: id.into(),
                description: description.into(),
                body: String::new(),
                enabled: true,
                position: 0,
                created_at: 0,
                updated_at: 0,
                preset: None,
            })
        };
        let exact = "吾輩は猫である。名前はまだ無い。どこで生れたかと";
        assert_eq!(exact.chars().count(), SKILL_BRIEF_CHARS);
        let long = exact.repeat(4);
        let rows = [row("q7xk2mvp", exact), row("r4tn8wzc", &long)];
        let kept = format!("- q7xk2mvp（ID: q7xk2mvp）: {exact}");
        let cut = format!("- r4tn8wzc（ID: r4tn8wzc）: {exact}…");
        let room = crate::compact::tokens_of(&kept) + crate::compact::tokens_of(&cut);
        assert_eq!(listed(&store, &rows, room).unwrap(), [kept, cut]);
    }

    #[cfg(feature = "desktop")]
    #[test]
    fn skills_get_a_fiftieth_of_the_window() {
        assert_eq!(super::skills_room(Some(100_000)), 2_000);
    }
}
