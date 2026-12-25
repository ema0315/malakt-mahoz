mod put;

use std::{collections::BTreeMap, path::Path};

use anyhow::Result;
use malakt_core::{
    alert, archive,
    artifact::{Kind, NEW_TITLE},
    bots::BotPatch,
    bulk::{BulkOp, ListMode},
    columns::{self, Column},
    commentlink,
    estimate::{self, Reading},
    face::Owner,
    intake, lock, repeat,
    timing::Basis,
    view, weblink, Anchor, Error, Id, NewComment, Role, Status, Store, Task, TaskDraft,
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::screen::{scope_target, Quick, SavedSpace};

const NEW_TASK: &str = "新規タスク";
const NEW_PERSON: &str = "新規担当者";
const NEW_WORKSPACE: &str = "新規ワークスペース";
const CUSTOM_ICON_PX: u32 = 96;

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Bulk {
    Status(Status),
    Priority(u8),
    Due(Option<String>),
    People { mode: usize, ids: Vec<Id> },
    Labels { add: bool, text: String },
}

#[derive(Deserialize)]
#[serde(tag = "act", rename_all = "snake_case")]
pub enum Act {
    Sweep,
    Undo,
    ClockStyle {
        owner: Owner,
        set: BTreeMap<String, String>,
    },
    ClockFile {
        owner: Owner,
        field: String,
        path: String,
    },
    Redo,
    Theme {
        value: String,
    },
    AddTask {
        #[serde(default)]
        scope: String,
        #[serde(default)]
        title: String,
        quick: Option<Quick>,
    },
    Quick {
        #[serde(default)]
        scope: String,
        quick: Quick,
    },
    Status {
        id: Id,
        status: Status,
        #[serde(default)]
        body: String,
    },
    Title {
        id: Id,
        text: String,
    },
    Description {
        id: Id,
        text: String,
    },
    Priority {
        id: Id,
        value: u8,
    },
    Percent {
        id: Id,
        value: u8,
    },
    Date {
        id: Id,
        field: String,
        value: Option<String>,
    },
    Estimate {
        id: Id,
        text: String,
    },
    TaskBasis {
        id: Id,
        value: Option<String>,
    },
    WorkspaceBasis {
        id: Id,
        value: Option<String>,
    },
    StandardBasis {
        value: String,
    },
    Person {
        id: Id,
        person: Id,
    },
    RegisterPerson {
        id: Id,
        person: Id,
    },
    NewPerson {
        id: Id,
    },
    RenamePerson {
        id: Id,
        text: String,
    },
    Role {
        id: Id,
        person: Id,
        role: String,
    },
    Share {
        id: Id,
        person: Id,
    },
    Alert {
        id: Id,
        timed: bool,
        value: Option<u32>,
    },
    Repeat {
        id: Id,
        rule: Option<repeat::Rule>,
    },
    Column {
        id: String,
        hidden: bool,
    },
    DueFormat {
        value: String,
    },
    RepeatAi {
        id: Id,
        text: String,
    },
    AddLabel {
        id: Id,
        text: String,
    },
    RemoveLabel {
        id: Id,
        text: String,
    },
    AddUrl {
        id: Id,
        text: String,
    },
    RemoveUrl {
        id: Id,
        text: String,
    },
    Parent {
        id: Id,
        parent: Option<Id>,
    },
    Subtask {
        id: Id,
        text: String,
    },
    Move {
        ids: Vec<Id>,
        workspace: Option<Id>,
    },
    Link {
        id: Id,
        workspace: Id,
    },
    Unlink {
        id: Id,
        workspace: Id,
    },
    Bulk {
        ids: Vec<Id>,
        to: Bulk,
    },
    DeleteTasks {
        ids: Vec<Id>,
    },
    Comment {
        id: Id,
        body: String,
        #[serde(default)]
        review: bool,
        reply: Option<Id>,
        status: Option<Status>,
        quote: Option<String>,
    },
    EditComment {
        id: Id,
        text: String,
    },
    PinComment {
        id: Id,
        on: bool,
    },
    ResolveComment {
        id: Id,
        on: bool,
    },
    DeleteComment {
        id: Id,
    },
    DeleteArtifact {
        id: Id,
    },
    NewArtifact {
        task: Option<Id>,
        kind: Option<Kind>,
        body: Option<String>,
    },
    NewWorkspace {
        parent: Option<Id>,
    },
    RenameWorkspace {
        id: Id,
        text: String,
    },
    WorkspaceIcon {
        id: Id,
        icon: Option<String>,
        color: Option<String>,
    },
    PlaceWorkspace {
        id: Id,
        parent: Option<Id>,
        at: usize,
    },
    DeleteWorkspace {
        id: Id,
    },
    SaveSpace(Box<SavedSpace>),
    AddIcon {
        path: String,
    },
    IssueTicket {
        id: Id,
        person: Option<Id>,
    },
    RevokeTickets {
        id: Id,
    },
    Export {
        path: String,
    },
    Import {
        scope: String,
        path: String,
    },
    NewBot,
    RenameBot {
        id: Id,
        text: String,
    },
    BotIcon {
        id: Id,
        icon: Option<String>,
        color: Option<String>,
    },
    MainBot {
        id: Id,
    },
    DeleteBot {
        id: Id,
    },
    ReadNotice {
        id: Id,
    },
    ReadNotices,
    ReadReports,
    ReadTask {
        id: Id,
        #[serde(default)]
        all: bool,
    },
    ReadChat {
        id: Id,
    },
    TaskOrder {
        ids: Vec<Id>,
    },
    CheckNotice {
        id: Id,
    },
    Put {
        kind: put::Kind,
        #[serde(default)]
        id: Id,
        key: String,
        value: Value,
    },
    Make {
        kind: put::Kind,
        workspace: Option<Id>,
    },
    Drop {
        kind: put::Kind,
        id: Id,
    },
    RestoreRule {
        key: String,
    },
    Forget {
        id: Id,
        fact: String,
    },
    AppIcon {
        icon: Option<String>,
        color: Option<String>,
    },
    ExceptPerson {
        id: Id,
    },
    ExceptWorkspace {
        id: Id,
    },
}

fn invalid(text: &str) -> Error {
    Error::Invalid(text.into())
}

fn edit(s: &mut Store, id: &str, change: impl FnOnce(&mut TaskDraft)) -> malakt_core::Result<Task> {
    let mut draft = TaskDraft::from(&s.task(id)?);
    change(&mut draft);
    s.update_task(id, &draft)
}

fn toggle<T: PartialEq>(list: &mut Vec<T>, value: T) {
    match list.iter().position(|v| *v == value) {
        Some(at) => {
            list.remove(at);
        }
        None => list.push(value),
    }
}

fn me(s: &Store) -> malakt_core::Result<Option<Id>> {
    Ok(s.people()?.into_iter().find(|p| p.is_self).map(|p| p.id))
}

fn done() -> malakt_core::Result<Value> {
    Ok(json!({}))
}

fn notice(text: impl Into<String>) -> malakt_core::Result<Value> {
    let text: String = text.into();
    Ok(json!({"notice":text}))
}

fn removed(name: &str) -> malakt_core::Result<Value> {
    Ok(json!({"notice":format!("「{name}」を削除しました。"),"undo":true}))
}

fn place_name(s: &Store, id: Option<&str>) -> malakt_core::Result<String> {
    Ok(match id {
        Some(id) => s.workspace(id)?.name,
        None => "未所属".into(),
    })
}

fn import(s: &mut Store, place: Option<&str>, path: &Path) -> Result<Value> {
    if archive::is_export(path) {
        let manifest = archive::import_from_path(s, path)?;
        return Ok(json!({
            "notice":format!("{} 件のタスクを取り込みました。", manifest.counts.tasks)
        }));
    }
    let batch = intake::read_file(path, &intake::FileOptions::default())?;
    let made = match place {
        Some(_) => None,
        None => Some(s.create_workspace(None, batch.source.label())?.id),
    };
    let report = match s.import_batch(place.or(made.as_deref()), &batch) {
        Ok(report) => report,
        Err(error) => {
            if let Some(id) = made {
                s.delete_workspace(&id)?;
            }
            return Err(error.into());
        }
    };
    Ok(json!({"notice":report.summary(batch.source)}))
}

impl Act {
    pub fn run(self, s: &mut Store) -> Result<Value> {
        match self {
            Act::Undo => {
                let undone = s.undo()?;
                let notice = if undone {
                    "元に戻しました。"
                } else {
                    "元に戻せる操作がありません。"
                };
                return Ok(json!({"undone":undone,"notice":notice}));
            }
            Act::Redo => {
                let redone = s.redo()?;
                let notice = if redone {
                    "やり直しました。"
                } else {
                    "やり直せる操作がありません。"
                };
                return Ok(json!({"redone":redone,"notice":notice}));
            }
            Act::Sweep => {
                let now = view::now();
                s.undo_mark()?;
                let seconds = malakt_core::now_ms() / 1000;
                malakt_core::pulse::Pulse::default().beat(s, &now, seconds)?;
                s.undo_skip()?;
                return Ok(json!({}));
            }
            Act::Export { path } => {
                let manifest = archive::export_to_path(s, path)?;
                return Ok(json!({
                    "notice":format!("{} 件のタスクを書き出しました。", manifest.counts.tasks)
                }));
            }
            Act::Import { scope, path } => {
                return import(s, scope_target(&scope), Path::new(&path));
            }
            _ => {}
        }
        s.undo_mark()?;
        let out = lock::write_while_unlocked(s, |s| self.write(s))?;
        s.undo_mark()?;
        Ok(out)
    }

    fn write(self, s: &mut Store) -> malakt_core::Result<Value> {
        match self {
            Act::Sweep | Act::Undo | Act::Redo | Act::Export { .. } | Act::Import { .. } => done(),
            Act::ClockStyle { owner, set } => {
                let changes: Vec<(&str, &str)> =
                    set.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
                s.patch_clock_style(owner, &changes)?;
                let sound = changes
                    .iter()
                    .find(|(field, key)| field.ends_with("sound") && !key.is_empty());
                Ok(json!({"ring":sound.map(|(field, _)| json!({"owner":owner,"field":field}))}))
            }
            Act::ClockFile { owner, field, path } => {
                crate::studio::keep(s, owner, &field, Path::new(&path))
                    .map_err(|why| Error::Invalid(why.to_string()))?;
                let ring = field
                    .ends_with("sound")
                    .then(|| json!({"owner":owner,"field":field}));
                Ok(json!({"ring":ring}))
            }
            Act::Theme { value } => {
                if !["light", "dark", "system"].contains(&value.as_str()) {
                    return Err(invalid("表示の色を選んでください"));
                }
                s.set_setting("theme", Some(&value))?;
                done()
            }
            Act::AddTask {
                scope,
                title,
                quick,
            } => {
                let place = scope_target(&scope);
                let title = title.trim();
                let title = if title.is_empty() { NEW_TASK } else { title };
                let now = view::now();
                let mut draft = s.new_task_draft(place, title, malakt_core::date_of(&now))?;
                if let Some(quick) = quick {
                    quick.onto(&mut draft);
                }
                let task = s.create_task_shown(place, &draft)?;
                let me = me(s)?;
                Ok(json!({
                    "id":task.id,"tab":crate::screen::tab_key(view::tab_of(&task, me.as_deref()))
                }))
            }
            Act::Quick { scope, quick } => {
                let place = scope_target(&scope);
                let mut draft = s.quick_draft(place)?;
                quick.onto(&mut draft);
                s.remember_quick(place, &draft)?;
                done()
            }
            Act::Status { id, status, body } => {
                let me = me(s)?;
                let before = s.task(&id)?;
                let wrote = !body.trim().is_empty();
                let after = if wrote {
                    s.comment_with_status(&id, me.as_deref(), &body, status)?
                } else {
                    s.set_status_as(&id, status, me.as_deref())?
                };
                let mut said = match view::status_notice(&before, &after, status, wrote) {
                    Some(text) => json!({"notice":text,"undo":!wrote}),
                    None => json!({}),
                };
                if wrote {
                    call_after_status(s, &id, &mut said)?;
                }
                Ok(said)
            }
            Act::Title { id, text } => {
                edit(s, &id, |d| d.title = text)?;
                done()
            }
            Act::Description { id, text } => {
                edit(s, &id, |d| d.description = text)?;
                done()
            }
            Act::Priority { id, value } => {
                edit(s, &id, |d| d.priority = value)?;
                done()
            }
            Act::Percent { id, value } => {
                edit(s, &id, |d| d.percent = value)?;
                done()
            }
            Act::Date { id, field, value } => {
                let value = value.filter(|v| !v.is_empty());
                match field.as_str() {
                    "start" => edit(s, &id, |d| d.start = value)?,
                    "due" => edit(s, &id, |d| d.due = value)?,
                    _ => return Err(invalid("日付の種類を選んでください")),
                };
                done()
            }
            Act::Estimate { id, text } => {
                let value = match estimate::read(&text) {
                    Reading::Empty => None,
                    Reading::Value(e) => Some(e),
                    Reading::Unreadable => return Err(invalid("解釈できません")),
                };
                edit(s, &id, |d| d.estimate = value)?;
                done()
            }
            Act::TaskBasis { id, value } => {
                let basis = value.as_deref().and_then(Basis::parse);
                edit(s, &id, |d| d.time_basis = basis)?;
                Ok(json!({ "readPr": id }))
            }
            Act::WorkspaceBasis { id, value } => {
                s.set_workspace_time_basis(&id, value.as_deref().and_then(Basis::parse))?;
                Ok(json!({"readPr":""}))
            }
            Act::StandardBasis { value } => {
                s.set_time_basis_standard(Basis::parse(&value).unwrap_or_default())?;
                Ok(json!({"readPr":""}))
            }
            Act::Person { id, person } => {
                edit(s, &id, |d| toggle(&mut d.assignee_ids, person))?;
                done()
            }
            Act::RegisterPerson { id, person } => {
                if let Some(workspace) = s.task(&id)?.workspace_id {
                    s.share_person(&person, &workspace)?;
                }
                edit(s, &id, |d| {
                    if !d.assignee_ids.contains(&person) {
                        d.assignee_ids.push(person);
                    }
                })?;
                done()
            }
            Act::NewPerson { id } => {
                let person = match s.task(&id)?.workspace_id {
                    Some(workspace) => s.create_local_person(NEW_PERSON, &workspace)?,
                    None => s.create_person(NEW_PERSON, false)?,
                };
                edit(s, &id, |d| d.assignee_ids.push(person.id.clone()))?;
                Ok(json!({"id":person.id,"name":person.name}))
            }
            Act::RenamePerson { id, text } => {
                let note = s
                    .people()?
                    .into_iter()
                    .find(|p| p.id == id)
                    .map(|p| p.note)
                    .unwrap_or_default();
                s.update_person(&id, &text, &note)?;
                done()
            }
            Act::Role { id, person, role } => {
                let role = Role::parse(&role).ok_or_else(|| invalid("役を選んでください"))?;
                let current = s
                    .task(&id)?
                    .roles_of(&person)
                    .ok_or_else(|| invalid("担当者を選んでください"))?;
                let next = if current.contains(role) {
                    current.without(role)
                } else {
                    current.with(role)
                };
                if next.is_empty() {
                    return Err(invalid(
                        "役は 1 つ以上必要です。別の役を付けてから外してください。",
                    ));
                }
                s.set_assignee_roles(&id, &person, next)?;
                done()
            }
            Act::Share { id, person } => {
                let finished = !s.task(&id)?.is_done_by(&person);
                s.set_assignee_done(&id, &person, finished)?;
                done()
            }
            Act::Alert { id, timed, value } => {
                let standard = s.due_alert_standard()?;
                let mut own: alert::TaskAlerts = s.task_alerts(&id)?;
                let slot = if timed { &mut own.timed } else { &mut own.date };
                *slot = value.map(|value| {
                    let mut values =
                        slot.take()
                            .unwrap_or(if timed { standard.timed } else { standard.date });
                    toggle(&mut values, value);
                    values.sort_unstable();
                    values
                });
                s.set_task_alerts(&own)?;
                done()
            }
            Act::Repeat { id, rule } => {
                s.set_repeat(&id, rule.as_ref(), &view::now())?;
                done()
            }
            Act::Column { id, hidden } => {
                let column = Column::of(&id)
                    .ok_or_else(|| Error::Invalid(format!("列がありません: {id}")))?;
                columns::hide(s, column, hidden)?;
                done()
            }
            Act::DueFormat { value } => {
                let value = view::DueFormat::from_key(Some(&value));
                let saved = (value != view::DueFormat::default()).then(|| value.key());
                s.set_setting("due.format", saved)?;
                done()
            }
            Act::RepeatAi { id, text } => {
                s.set_repeat_ai(&id, &text, &view::now())?;
                done()
            }
            Act::AddLabel { id, text } => {
                edit(s, &id, |d| d.categories.push(text))?;
                done()
            }
            Act::RemoveLabel { id, text } => {
                edit(s, &id, |d| d.categories.retain(|c| *c != text))?;
                done()
            }
            Act::AddUrl { id, text } => {
                let urls = weblink::split(&text).into_iter().map(str::to_owned);
                edit(s, &id, |d| d.urls.extend(urls))?;
                done()
            }
            Act::RemoveUrl { id, text } => {
                edit(s, &id, |d| d.urls.retain(|u| *u != text))?;
                done()
            }
            Act::Parent { id, parent } => {
                edit(s, &id, |d| d.parent_id = parent)?;
                done()
            }
            Act::Subtask { id, text } => {
                let workspace = s.task(&id)?.workspace_id;
                let draft = TaskDraft {
                    title: text,
                    parent_id: Some(id),
                    ..Default::default()
                };
                let task = s.create_task_shown(workspace.as_deref(), &draft)?;
                Ok(json!({"id":task.id}))
            }
            Act::Move { ids, workspace } => {
                for id in &ids {
                    s.move_task(id, workspace.as_deref())?;
                }
                let name = place_name(s, workspace.as_deref())?;
                notice(format!("{} 件を「{name}」に移しました。", ids.len()))
            }
            Act::Link { id, workspace } => {
                s.link_task(&id, &workspace)?;
                let name = place_name(s, Some(&workspace))?;
                notice(format!("「{name}」と同期しました。"))
            }
            Act::Unlink { id, workspace } => {
                s.unlink_task(&id, &workspace)?;
                done()
            }
            Act::Bulk { ids, to } => {
                let changed = s.bulk_apply(&ids, &to.op()?)?;
                notice(if changed == ids.len() {
                    format!("{changed} 件のタスクを変更しました。")
                } else {
                    format!(
                        "{changed} 件のタスクを変更しました（{} 件は、もともと同じでした）。",
                        ids.len() - changed
                    )
                })
            }
            Act::DeleteTasks { ids } => {
                for id in &ids {
                    s.delete_task(id)?;
                }
                Ok(json!({
                    "notice":format!("{} 件のタスクを削除しました。", ids.len()),"undo":true
                }))
            }
            Act::Comment {
                id,
                body,
                review,
                reply,
                status,
                quote,
            } => comment(s, &id, body, review, reply, status, quote),
            Act::EditComment { id, text } => {
                s.update_comment(&id, &text)?;
                done()
            }
            Act::PinComment { id, on } => {
                s.set_comment_pinned(&id, on)?;
                done()
            }
            Act::ResolveComment { id, on } => {
                s.set_comment_resolved(&id, on)?;
                done()
            }
            Act::DeleteComment { id } => {
                s.delete_comment(&id)?;
                Ok(json!({"notice":"コメントを削除しました。","undo":true}))
            }
            Act::DeleteArtifact { id } => {
                let title = s.artifact(&id)?.title;
                s.delete_artifact(&id)?;
                removed(&title)
            }
            Act::NewArtifact { task, kind, body } => {
                let kind = kind.unwrap_or_default();
                let (title, body) = match body.filter(|b| !b.trim().is_empty()) {
                    Some(text) => (
                        commentlink::label(text.trim_start_matches(['#', ' '])),
                        text,
                    ),
                    None => (NEW_TITLE.into(), kind.starter()),
                };
                let made = s.create_artifact(task.as_deref(), &title, kind, &body)?;
                Ok(json!({"id":made.id}))
            }
            Act::NewWorkspace { parent } => {
                let made = s.create_workspace(parent.as_deref(), NEW_WORKSPACE)?;
                Ok(json!({"id":made.id,"name":made.name}))
            }
            Act::RenameWorkspace { id, text } => {
                s.rename_workspace(&id, &text)?;
                done()
            }
            Act::WorkspaceIcon { id, icon, color } => {
                s.set_workspace_icon(&id, icon.as_deref(), color.as_deref())?;
                done()
            }
            Act::PlaceWorkspace { id, parent, at } => {
                s.place_workspace(&id, parent.as_deref(), at)?;
                done()
            }
            Act::SaveSpace(saved) => {
                saved.save(s)?;
                notice("ワークスペースの設定を保存しました。")
            }
            Act::AddIcon { path } => {
                let png = malakt_ai::picture::shrink_file_to(Path::new(&path), CUSTOM_ICON_PX)
                    .map_err(Error::Invalid)?;
                Ok(json!({"name":s.add_custom_icon(&png)?}))
            }
            Act::IssueTicket { id, person } => {
                let made = s.issue_ticket(&id, person.as_deref())?;
                Ok(json!({
                    "secret":made.secret,"until":view::format_datetime(made.expires_at)
                }))
            }
            Act::RevokeTickets { id } => {
                let count = s.revoke_tickets(&id)?;
                notice(format!("{count} 枚の完了チケットを取り消しました。"))
            }
            Act::DeleteWorkspace { id } => {
                let name = s.workspace(&id)?.name;
                s.delete_workspace(&id)?;
                removed(&name)
            }
            Act::NewBot => {
                let made = s.create_ai_bot("", "")?;
                Ok(json!({"id":made.id,"name":made.name}))
            }
            Act::RenameBot { id, text } => bot(
                s,
                &id,
                BotPatch {
                    name: Some(text),
                    ..Default::default()
                },
            ),
            Act::BotIcon { id, icon, color } => bot(
                s,
                &id,
                BotPatch {
                    icon: Some(icon),
                    color: Some(color),
                    ..Default::default()
                },
            ),
            Act::MainBot { id } => {
                s.set_main_ai_bot(&id)?;
                done()
            }
            Act::DeleteBot { id } => {
                let name = s.ai_bot(&id)?.name;
                s.delete_ai_bot(&id)?;
                removed(&name)
            }
            Act::ReadNotice { id } => {
                s.mark_notice_read(&id)?;
                done()
            }
            Act::ReadNotices => {
                s.mark_all_notices_read()?;
                done()
            }
            Act::ReadReports => {
                s.mark_bot_notices_read()?;
                done()
            }
            Act::ReadTask { id, all } => {
                if all {
                    s.mark_task_notices_read(&id)?;
                } else {
                    s.mark_task_bot_notices_read(&id)?;
                }
                done()
            }
            Act::ReadChat { id } => {
                s.mark_chat_notices_read(&id)?;
                done()
            }
            Act::TaskOrder { ids } => {
                s.set_task_order(&ids)?;
                done()
            }
            Act::CheckNotice { id } => check_notice(s, &id),
            Act::Put {
                kind,
                id,
                key,
                value,
            } => put::put(s, kind, &id, &key, value),
            Act::Make { kind, workspace } => put::make(s, kind, workspace.as_deref()),
            Act::Drop { kind, id } => put::drop(s, kind, &id),
            Act::RestoreRule { key } => {
                let made = s.restore_default_ai_skill(&key)?;
                Ok(json!({"id":made.id}))
            }
            Act::Forget { id, fact } => {
                s.forget_ai_bot(&id, &fact)?;
                done()
            }
            Act::AppIcon { icon, color } => {
                s.set_setting("app.icon", icon.as_deref())?;
                s.set_setting("app.icon_color", color.as_deref())?;
                done()
            }
            Act::ExceptPerson { id } => {
                let mut notices = s.done_notices()?;
                toggle(&mut notices.muted_people, id);
                s.set_done_notices(&notices)?;
                done()
            }
            Act::ExceptWorkspace { id } => {
                let mut notices = s.done_notices()?;
                toggle(&mut notices.muted_workspaces, id);
                s.set_done_notices(&notices)?;
                done()
            }
        }
    }
}

impl Bulk {
    fn op(self) -> malakt_core::Result<BulkOp> {
        Ok(match self {
            Bulk::Status(status) => BulkOp::Status(status),
            Bulk::Priority(value) => BulkOp::Priority(value),
            Bulk::Due(due) => BulkOp::Due(due),
            Bulk::People { mode, ids } => BulkOp::Assignees {
                mode: ListMode::ALL.get(mode).copied().unwrap_or_default(),
                ids,
            },
            Bulk::Labels { add, text } => {
                let values = malakt_core::text::split_list(&text);
                if values.is_empty() {
                    return Err(invalid("ラベルを入力してください。"));
                }
                BulkOp::Categories { add, values }
            }
        })
    }
}

fn bot(s: &mut Store, id: &str, patch: BotPatch) -> malakt_core::Result<Value> {
    s.update_ai_bot(id, &patch)?;
    done()
}

fn comment(
    s: &mut Store,
    id: &str,
    body: String,
    review: bool,
    reply: Option<Id>,
    status: Option<Status>,
    quote: Option<String>,
) -> malakt_core::Result<Value> {
    let me = me(s)?;
    if let Some(status) = status {
        let before = s.task(id)?;
        let wrote = !body.trim().is_empty();
        let after = s.comment_with_status(id, me.as_deref(), &body, status)?;
        let mut said = match view::status_notice(&before, &after, status, wrote) {
            Some(text) => json!({"notice":text}),
            None => json!({}),
        };
        if wrote {
            call_after_status(s, id, &mut said)?;
        }
        return Ok(said);
    }
    let anchor = match quote {
        Some(quote) => Anchor::find(&s.task(id)?.description, &quote),
        None => None,
    };
    let made = s.add_comment_with(
        id,
        me.as_deref(),
        &NewComment {
            body,
            review: review && reply.is_none(),
            reply_to: reply,
            anchor,
            ..Default::default()
        },
    )?;
    Ok(json!({"id":made.id,"calls":calls(s, &made)?}))
}

fn call_after_status(s: &Store, task: &str, said: &mut Value) -> malakt_core::Result<()> {
    let mine = |c: &malakt_core::Comment| c.actor == malakt_core::Actor::Me;
    let written = s.comments(task)?.into_iter().filter(mine);
    if let Some(made) = written.max_by_key(|c| (c.created_at, c.id.clone())) {
        said["calls"] = calls(s, &made)?;
        said["id"] = json!(made.id);
    }
    Ok(())
}

fn calls(s: &Store, made: &malakt_core::Comment) -> malakt_core::Result<Value> {
    let calls = malakt_core::botcall::called_by(s, made)?;
    Ok(calls.into_iter().map(|call| json!(call.bot)).collect())
}

fn check_notice(s: &mut Store, id: &str) -> malakt_core::Result<Value> {
    let task = s
        .notices(usize::MAX)?
        .into_iter()
        .find(|n| n.id == id)
        .and_then(|n| n.task_id)
        .ok_or_else(|| invalid("タスクが見つかりません"))?;
    let status = if s.task(&task)?.status.is_open() {
        Status::Completed
    } else {
        Status::NeedsAction
    };
    let me = me(s)?;
    s.set_status_as(&task, status, me.as_deref())?;
    s.mark_notice_read(id)?;
    Ok(json!({
        "notice":format!("状態を「{}」にしました。", status.label()),"undo":true
    }))
}
