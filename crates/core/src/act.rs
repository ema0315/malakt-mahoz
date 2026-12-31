use malakt_words::{mark, say, tell};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::{
    alert, botcall,
    bulk::{BulkOp, ListMode},
    defaults::WorkspaceSettings,
    estimate::{self, Reading},
    intake::{Batch, Report},
    lock, repeat, tasklink,
    timing::Basis,
    view::{self, Tab},
    weblink, Actor, Anchor, Comment, Error, Id, NewComment, Result, Role, Status, Store, Task,
    TaskDraft,
};

pub const NEW_TASK: &str = mark!("新規タスク");
pub const NEW_PERSON: &str = mark!("新規担当者");
pub const NEW_WORKSPACE: &str = mark!("新規ワークスペース");

pub const ALL: &str = "all";
pub const UNFILED: &str = "unfiled";
pub const PASTE_MAX: usize = 200;

pub fn place_of(s: &Store, scope: &str) -> Result<Option<Id>> {
    match scope {
        "" | ALL => Ok(s.task_prefs()?.workspace_id),
        UNFILED => Ok(None),
        id => Ok(Some(id.to_owned())),
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Quick {
    pub status: Option<Status>,
    pub priority: Option<u8>,
    pub people: Option<Vec<Id>>,
    pub due: Option<String>,
}

impl Quick {
    pub fn of(draft: &TaskDraft) -> Self {
        Quick {
            status: Some(draft.status),
            priority: Some(draft.priority),
            people: Some(draft.assignee_ids.clone()),
            due: Some(draft.due.clone().unwrap_or_default()),
        }
    }

    pub fn onto(self, draft: &mut TaskDraft) {
        if let Some(status) = self.status {
            draft.status = status;
        }
        if let Some(priority) = self.priority {
            draft.priority = priority;
        }
        if let Some(people) = self.people {
            draft.assignee_ids = people;
        }
        if let Some(due) = self.due {
            draft.due = (!due.is_empty()).then_some(due);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum When {
    Start,
    Due,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Bulk {
    Status(Status),
    Priority(u8),
    Due(Option<String>),
    People { mode: usize, ids: Vec<Id> },
    Labels { add: bool, text: String },
}

fn bulk_op<'de, D: Deserializer<'de>>(from: D) -> std::result::Result<BulkOp, D::Error> {
    Ok(match Bulk::deserialize(from)? {
        Bulk::Status(status) => BulkOp::Status(status),
        Bulk::Priority(value) => BulkOp::Priority(value),
        Bulk::Due(due) => BulkOp::Due(due),
        Bulk::People { mode, ids } => BulkOp::Assignees {
            mode: ListMode::ALL.get(mode).copied().unwrap_or_default(),
            ids,
        },
        Bulk::Labels { add, text } => BulkOp::Categories {
            add,
            values: crate::text::split_list(&text),
        },
    })
}

#[derive(Debug, Deserialize)]
#[serde(tag = "act", rename_all = "snake_case")]
pub enum Act {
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
        field: When,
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
    AddPerson,
    PersonScope {
        id: Id,
        workspaces: Vec<Id>,
    },
    DeletePerson {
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
    UnlinkTasks {
        ids: Vec<Id>,
        workspace: Id,
    },
    Duplicate {
        ids: Vec<Id>,
    },
    Paste {
        scope: String,
        lines: Vec<String>,
    },
    Bulk {
        ids: Vec<Id>,
        #[serde(deserialize_with = "bulk_op")]
        to: BulkOp,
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
        #[serde(default)]
        anchor: Option<Anchor>,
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
    WorkspaceBasis {
        id: Id,
        value: Option<String>,
    },
    SaveWorkspace {
        opened: Box<WorkspaceSettings>,
        input: Box<WorkspaceSettings>,
    },
    PlaceWorkspace {
        id: Id,
        parent: Option<Id>,
        at: usize,
    },
    DeleteWorkspace {
        id: Id,
    },
    TaskOrder {
        ids: Vec<Id>,
    },
}

#[derive(Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Done {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notice: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub undo: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<Id>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", serialize_with = "tab_key")]
    pub tab: Option<Tab>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub calls: Option<Vec<Id>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_pr: Option<Id>,
}

fn tab_key<S: Serializer>(tab: &Option<Tab>, to: S) -> std::result::Result<S::Ok, S::Error> {
    tab.map(Tab::key).serialize(to)
}

fn invalid(text: &str) -> Error {
    Error::Invalid(text.into())
}

fn notice(text: String) -> Result<Done> {
    Ok(Done {
        notice: Some(text),
        ..Done::default()
    })
}

fn undoable(text: String) -> Result<Done> {
    Ok(Done {
        notice: Some(text),
        undo: true,
        ..Done::default()
    })
}

pub(crate) fn made(id: Id, name: String) -> Result<Done> {
    Ok(Done {
        id: Some(id),
        name: Some(name),
        ..Done::default()
    })
}

fn edit(s: &mut Store, id: &str, change: impl FnOnce(&mut TaskDraft)) -> Result<Task> {
    let mut draft = TaskDraft::from(&s.task(id)?);
    change(&mut draft);
    s.update_task(id, &draft)
}

pub(crate) fn toggle<T: PartialEq>(list: &mut Vec<T>, value: T) {
    match list.iter().position(|v| *v == value) {
        Some(at) => {
            list.remove(at);
        }
        None => list.push(value),
    }
}

fn me(s: &Store) -> Result<Option<Id>> {
    Ok(s.people()?.into_iter().find(|p| p.is_self).map(|p| p.id))
}

fn place_name(s: &Store, id: Option<&str>) -> Result<String> {
    Ok(match id {
        Some(id) => s.workspace(id)?.name,
        None => say!("未所属").into(),
    })
}

fn call_after_status(s: &Store, task: &str, said: &mut Done) -> Result<()> {
    let mine = |c: &Comment| c.actor == Actor::Me;
    let written = s.comments(task)?.into_iter().filter(mine);
    if let Some(made) = written.max_by_key(|c| (c.created_at, c.id.clone())) {
        said.calls = Some(calls(s, &made)?);
        said.id = Some(made.id);
    }
    Ok(())
}

fn calls(s: &Store, made: &Comment) -> Result<Vec<Id>> {
    let calls = botcall::called_by(s, made)?;
    Ok(calls.into_iter().map(|call| call.bot).collect())
}

pub fn from_outside<T>(s: &mut Store, write: impl FnOnce(&mut Store) -> Result<T>) -> Result<T> {
    s.undo_mark()?;
    let done = lock::write_while_unlocked(s, write);
    let marked = s.undo_mark();
    done.and_then(|value| marked.map(|()| value))
}

pub fn import(s: &mut Store, place: Option<&str>, name: &str, batch: &Batch) -> Result<Report> {
    if place.is_some() {
        return s.import_batch(place, batch);
    }
    let made = s.create_workspace(None, name)?.id;
    s.import_batch(Some(&made), batch)
        .map_err(|error| match s.delete_workspace(&made) {
            Ok(()) => error,
            Err(more) => Error::Invalid(say!(
                "{error}（作ったワークスペースも消せませんでした。{more}）",
                error,
                more
            )),
        })
}

impl Act {
    pub fn run(self, s: &mut Store) -> Result<Done> {
        match self {
            Act::AddTask {
                scope,
                title,
                quick,
            } => {
                let place = place_of(s, &scope)?;
                let title = title.trim();
                let title = if title.is_empty() {
                    tell(NEW_TASK)
                } else {
                    title
                };
                let now = view::now();
                let mut draft = s.new_task_draft(place.as_deref(), title, crate::date_of(&now))?;
                if let Some(quick) = quick {
                    quick.onto(&mut draft);
                }
                let task = s.create_task_shown(place.as_deref(), &draft)?;
                let me = me(s)?;
                Ok(Done {
                    tab: Some(view::tab_of(&task, me.as_deref())),
                    id: Some(task.id),
                    ..Done::default()
                })
            }
            Act::Quick { scope, quick } => {
                let place = place_of(s, &scope)?;
                let mut draft = s.quick_draft(place.as_deref())?;
                quick.onto(&mut draft);
                s.remember_quick(place.as_deref(), &draft)?;
                Ok(Done::default())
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
                let notice = view::status_notice(&before, &after, status, wrote);
                let mut said = Done {
                    undo: notice.is_some() && !wrote,
                    notice,
                    ..Done::default()
                };
                if wrote {
                    call_after_status(s, &id, &mut said)?;
                }
                Ok(said)
            }
            Act::Title { id, text } => {
                edit(s, &id, |d| d.title = text)?;
                Ok(Done::default())
            }
            Act::Description { id, text } => {
                edit(s, &id, |d| d.description = text)?;
                Ok(Done::default())
            }
            Act::Priority { id, value } => {
                edit(s, &id, |d| d.priority = value)?;
                Ok(Done::default())
            }
            Act::Percent { id, value } => {
                edit(s, &id, |d| d.percent = value)?;
                Ok(Done::default())
            }
            Act::Date { id, field, value } => {
                let value = value.filter(|v| !v.is_empty());
                edit(s, &id, |d| match field {
                    When::Start => d.start = value,
                    When::Due => d.due = value,
                })?;
                Ok(Done::default())
            }
            Act::Estimate { id, text } => {
                let value = match estimate::read(&text) {
                    Reading::Empty => None,
                    Reading::Value(e) => Some(e),
                    Reading::Unreadable => return Err(invalid(say!("解釈できません"; "estimate"))),
                };
                edit(s, &id, |d| d.estimate = value)?;
                Ok(Done::default())
            }
            Act::TaskBasis { id, value } => {
                let basis = value.as_deref().and_then(Basis::parse);
                edit(s, &id, |d| d.time_basis = basis)?;
                Ok(Done {
                    read_pr: Some(id),
                    ..Done::default()
                })
            }
            Act::Person { id, person } => {
                edit(s, &id, |d| toggle(&mut d.assignee_ids, person))?;
                Ok(Done::default())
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
                Ok(Done::default())
            }
            Act::NewPerson { id } => {
                let person = match s.task(&id)?.workspace_id {
                    Some(workspace) => s.create_local_person(tell(NEW_PERSON), &workspace)?,
                    None => s.create_person(tell(NEW_PERSON), false)?,
                };
                edit(s, &id, |d| d.assignee_ids.push(person.id.clone()))?;
                made(person.id, person.name)
            }
            Act::AddPerson => {
                let person = s.create_person(tell(NEW_PERSON), false)?;
                made(person.id, person.name)
            }
            Act::PersonScope { id, workspaces } => {
                s.set_person_workspaces(&id, &workspaces)?;
                Ok(Done::default())
            }
            Act::DeletePerson { id } => {
                s.delete_person(&id)?;
                Ok(Done::default())
            }
            Act::RenamePerson { id, text } => {
                let note = s
                    .people()?
                    .into_iter()
                    .find(|p| p.id == id)
                    .map(|p| p.note)
                    .unwrap_or_default();
                s.update_person(&id, &text, &note)?;
                Ok(Done::default())
            }
            Act::Role { id, person, role } => {
                let role = Role::parse(&role).ok_or_else(|| invalid(say!("役を選んでください")))?;
                let current = s
                    .task(&id)?
                    .roles_of(&person)
                    .ok_or_else(|| invalid(say!("担当者を選んでください")))?;
                let next = if current.contains(role) {
                    current.without(role)
                } else {
                    current.with(role)
                };
                if next.is_empty() {
                    return Err(invalid(say!(
                        "役は 1 つ以上必要です。別の役を付けてから外してください。"
                    )));
                }
                s.set_assignee_roles(&id, &person, next)?;
                Ok(Done::default())
            }
            Act::Share { id, person } => {
                let finished = !s.task(&id)?.is_done_by(&person);
                s.set_assignee_done(&id, &person, finished)?;
                Ok(Done::default())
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
                Ok(Done::default())
            }
            Act::Repeat { id, rule } => {
                s.set_repeat(&id, rule.as_ref(), &view::now())?;
                Ok(Done::default())
            }
            Act::RepeatAi { id, text } => {
                s.set_repeat_ai(&id, &text, &view::now())?;
                Ok(Done::default())
            }
            Act::AddLabel { id, text } => {
                edit(s, &id, |d| d.categories.push(text))?;
                Ok(Done::default())
            }
            Act::RemoveLabel { id, text } => {
                edit(s, &id, |d| d.categories.retain(|c| *c != text))?;
                Ok(Done::default())
            }
            Act::AddUrl { id, text } => {
                let urls = weblink::split(&text).into_iter().map(str::to_owned);
                edit(s, &id, |d| d.urls.extend(urls))?;
                Ok(Done::default())
            }
            Act::RemoveUrl { id, text } => {
                edit(s, &id, |d| d.urls.retain(|u| *u != text))?;
                Ok(Done::default())
            }
            Act::Parent { id, parent } => {
                edit(s, &id, |d| d.parent_id = parent)?;
                Ok(Done::default())
            }
            Act::Subtask { id, text } => {
                let workspace = s.task(&id)?.workspace_id;
                let draft = TaskDraft {
                    title: text,
                    parent_id: Some(id),
                    ..Default::default()
                };
                let task = s.create_task_shown(workspace.as_deref(), &draft)?;
                Ok(Done {
                    id: Some(task.id),
                    ..Done::default()
                })
            }
            Act::Move { ids, workspace } => {
                let moved = s.together(|s| {
                    let left = s.tasks_left(&ids)?;
                    for id in &left {
                        s.move_task(id, workspace.as_deref())?;
                    }
                    Ok(left.len())
                })?;
                let name = place_name(s, workspace.as_deref())?;
                notice(say!("{n} 件を「{name}」に移しました。", name, n = moved))
            }
            Act::Link { id, workspace } => {
                s.link_task(&id, &workspace)?;
                let name = place_name(s, Some(&workspace))?;
                notice(say!("「{name}」と同期しました。", name))
            }
            Act::Unlink { id, workspace } => {
                s.unlink_task(&id, &workspace)?;
                Ok(Done::default())
            }
            Act::UnlinkTasks { ids, workspace } => {
                let (removed, kept) = s.together(|s| {
                    let left = s.tasks_left(&ids)?;
                    let mut removed = 0;
                    for id in &left {
                        if s.task(id)?.places().count() > 1 {
                            s.unlink_task(id, &workspace)?;
                            removed += 1;
                        }
                    }
                    Ok((removed, left.len() - removed))
                })?;
                let mut said = say!("{removed} 件をこのワークスペースから外しました。", removed);
                if kept > 0 {
                    said.push_str(&say!("同期先のない {kept} 件はそのままです。", kept));
                }
                notice(said)
            }
            Act::Duplicate { ids } => {
                let (n, last) = s.together(|s| {
                    let left = s.tasks_left(&ids)?;
                    let mut last = None;
                    for id in &left {
                        let task = s.task(id)?;
                        let mut draft = TaskDraft::from(&task);
                        draft.title = say!("{title} のコピー", title = task.title);
                        last = Some(s.create_task(task.workspace_id.as_deref(), &draft)?.id);
                    }
                    Ok((left.len(), last))
                })?;
                Ok(Done {
                    notice: Some(say!("{n} 件のタスクを複製しました。", n)),
                    id: last,
                    ..Done::default()
                })
            }
            Act::Paste { scope, lines } => {
                if lines.len() > PASTE_MAX {
                    return Err(invalid(&say!(
                        "貼り付けられるのは {max} 行までです（クリップボードは {n} 行）。",
                        max = PASTE_MAX,
                        n = lines.len()
                    )));
                }
                let place = place_of(s, &scope)?;
                let today = view::today();
                let mut drafts = Vec::new();
                for line in &lines {
                    let linked = line.strip_prefix(tasklink::PREFIX);
                    drafts.push(match linked.and_then(|id| s.task(id).ok()) {
                        Some(task) => TaskDraft {
                            parent_id: None,
                            ..TaskDraft::from(&task)
                        },
                        None => s.new_task_draft(place.as_deref(), line, &today)?,
                    });
                }
                let last = s.together(|s| {
                    let mut last = None;
                    for draft in &drafts {
                        last = Some(s.create_task_shown(place.as_deref(), draft)?);
                    }
                    Ok(last)
                })?;
                let me = me(s)?;
                Ok(Done {
                    notice: Some(say!("{n} 件のタスクを追加しました。", n = drafts.len())),
                    tab: last.as_ref().map(|task| view::tab_of(task, me.as_deref())),
                    id: last.map(|task| task.id),
                    ..Done::default()
                })
            }
            Act::Bulk { ids, to } => {
                if matches!(&to, BulkOp::Categories { values, .. } if values.is_empty()) {
                    return Err(invalid(say!("ラベルを入力してください。")));
                }
                let (left, changed) = s.together(|s| {
                    let left = s.tasks_left(&ids)?;
                    Ok((left.len(), s.bulk_apply(&left, &to)?))
                })?;
                notice(if changed == left {
                    say!("{changed} 件のタスクを変更しました。", changed)
                } else {
                    say!(
                        "{changed} 件のタスクを変更しました（{same} 件は、もともと同じでした）。",
                        changed,
                        same = left - changed
                    )
                })
            }
            Act::DeleteTasks { ids } => {
                let n = s.together(|s| {
                    let left = s.tasks_left(&ids)?;
                    for id in &left {
                        s.delete_task(id)?;
                    }
                    Ok(left.len())
                })?;
                undoable(say!("{n} 件のタスクを削除しました。", n))
            }
            Act::Comment {
                id,
                body,
                review,
                reply,
                status: None,
                quote,
                anchor,
            } => {
                let me = me(s)?;
                let anchor = match (anchor, quote) {
                    (None, Some(quote)) => Anchor::find(&s.task(&id)?.description, &quote),
                    (anchor, _) => anchor,
                };
                let made = s.add_comment_with(
                    &id,
                    me.as_deref(),
                    &NewComment {
                        body,
                        review: review && reply.is_none(),
                        reply_to: reply,
                        anchor,
                        ..Default::default()
                    },
                )?;
                Ok(Done {
                    calls: Some(calls(s, &made)?),
                    id: Some(made.id),
                    ..Done::default()
                })
            }
            Act::Comment {
                id,
                body,
                status: Some(status),
                ..
            } => {
                let said = Act::Status { id, status, body }.run(s)?;
                Ok(Done {
                    undo: false,
                    ..said
                })
            }
            Act::EditComment { id, text } => {
                s.update_comment(&id, &text)?;
                Ok(Done::default())
            }
            Act::PinComment { id, on } => {
                s.set_comment_pinned(&id, on)?;
                Ok(Done::default())
            }
            Act::ResolveComment { id, on } => {
                s.set_comment_resolved(&id, on)?;
                Ok(Done::default())
            }
            Act::DeleteComment { id } => {
                s.delete_comment(&id)?;
                undoable(say!("コメントを削除しました。").into())
            }
            Act::NewWorkspace { parent } => {
                let workspace = s.create_workspace(parent.as_deref(), tell(NEW_WORKSPACE))?;
                made(workspace.id, workspace.name)
            }
            Act::RenameWorkspace { id, text } => {
                s.rename_workspace(&id, &text)?;
                Ok(Done::default())
            }
            Act::WorkspaceIcon { id, icon, color } => {
                s.set_workspace_icon(&id, icon.as_deref(), color.as_deref())?;
                Ok(Done::default())
            }
            Act::WorkspaceBasis { id, value } => {
                s.set_workspace_time_basis(&id, value.as_deref().and_then(Basis::parse))?;
                Ok(Done {
                    read_pr: Some(Id::new()),
                    ..Done::default()
                })
            }
            Act::SaveWorkspace { opened, input } => {
                s.save_workspace_settings(&opened, &input)?;
                notice(say!("ワークスペースの設定を保存しました。").into())
            }
            Act::PlaceWorkspace { id, parent, at } => {
                s.place_workspace(&id, parent.as_deref(), at)?;
                Ok(Done::default())
            }
            Act::DeleteWorkspace { id } => {
                let name = s.workspace(&id)?.name;
                s.delete_workspace(&id)?;
                undoable(say!("「{name}」を削除しました。", name))
            }
            Act::TaskOrder { ids } => {
                s.set_task_order(&ids)?;
                Ok(Done::default())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Value};

    use super::*;
    use crate::prefs::{NewAssignee, TaskPref};
    use crate::{DueRule, TaskDefaults};

    fn store() -> Store {
        let mut s = Store::open_in_memory().unwrap();
        s.ensure_self().unwrap();
        s
    }

    fn act(s: &mut Store, act: Value) -> Result<Done> {
        serde_json::from_value::<Act>(act).unwrap().run(s)
    }

    fn task(s: &mut Store, title: &str) -> Id {
        let added = act(s, json!({"act":"add_task","scope":UNFILED,"title":title}));
        added.unwrap().id.unwrap()
    }

    #[test]
    fn a_task_added_in_all_tasks_goes_to_the_standard_workspace() {
        let mut s = store();
        let home = s.create_workspace(None, "v8k2m").unwrap().id;
        s.set_task_pref(&TaskPref::Workspace(Some(home.clone())))
            .unwrap();
        for (scope, place) in [
            ("all", Some(&home)),
            (home.as_str(), Some(&home)),
            (UNFILED, None),
        ] {
            let made = act(&mut s, json!({"act":"add_task","scope":scope,"title":" "})).unwrap();
            let task = s.task(&made.id.unwrap()).unwrap();
            assert_eq!(task.workspace_id.as_ref(), place, "{scope}");
            assert_eq!(task.title, NEW_TASK);
            assert_eq!(made.tab, Some(Tab::Open));
        }
    }

    #[test]
    fn a_new_task_takes_the_defaults_and_links_of_its_workspace() {
        let mut s = store();
        let near = s.create_workspace(None, "v8k2m").unwrap().id;
        let far = s.create_workspace(None, "r4t9x").unwrap().id;
        let who = s.create_person("b7n3q", false).unwrap().id;
        s.set_task_defaults(&TaskDefaults {
            workspace_id: near.clone(),
            assignee_ids: vec![who.clone()],
            due: DueRule::Fixed {
                date: "2027-01-03".into(),
            },
            priority: Some(1),
            link_workspace_ids: vec![far.clone()],
            ..TaskDefaults::default()
        })
        .unwrap();
        let made = act(
            &mut s,
            json!({"act":"add_task","scope":near,"title":"h2w6z"}),
        )
        .unwrap();
        let task = s.task(&made.id.unwrap()).unwrap();
        assert_eq!(task.assignee_ids, [who]);
        assert_eq!(task.priority, 1);
        assert_eq!(task.due.as_deref(), Some("2027-01-03"));
        assert_eq!(task.linked_workspace_ids, [far]);
    }

    #[test]
    fn a_new_task_follows_the_standard_of_the_settings() {
        let mut s = store();
        let mine = task(&mut s, "j5c8p");
        assert_eq!(s.task(&mine).unwrap().assignee_ids.len(), 1);
        s.set_task_pref(&TaskPref::Assignee(NewAssignee::Nobody))
            .unwrap();
        s.set_task_pref(&TaskPref::Priority(5)).unwrap();
        let id = task(&mut s, "m3d7f");
        let task = s.task(&id).unwrap();
        assert!(task.assignee_ids.is_empty());
        assert_eq!(task.priority, 5);
    }

    #[test]
    fn a_task_takes_the_choices_of_the_quick_row() {
        let mut s = store();
        let quick = json!({"status":"in_process","priority":1,"people":[],"due":"2027-01-03"});
        let made = act(
            &mut s,
            json!({"act":"add_task","title":"h2w6z","quick":quick}),
        );
        let task = s.task(&made.unwrap().id.unwrap()).unwrap();
        assert_eq!((task.status, task.priority), (Status::InProcess, 1));
        assert_eq!(task.due.as_deref(), Some("2027-01-03"));
        assert!(task.assignee_ids.is_empty());
        let mut again = TaskDraft::from(&task);
        Quick::of(&TaskDraft::from(&task)).onto(&mut again);
        assert_eq!(again.due, task.due);
        Quick {
            due: Some(String::new()),
            ..Quick::default()
        }
        .onto(&mut again);
        assert_eq!((again.due, again.priority), (None, 1));
    }

    #[test]
    fn only_a_status_without_words_can_be_taken_back_from_the_notice() {
        let mut s = store();
        let id = task(&mut s, "x9g4b");
        let done = act(&mut s, json!({"act":"status","id":id,"status":"completed"})).unwrap();
        assert!(done.undo && done.notice.is_some() && done.calls.is_none());
        let body = "吾輩は猫である。";
        let open = json!({"act":"status","id":id,"status":"needs_action","body":body});
        let open = act(&mut s, open).unwrap();
        assert!(!open.undo && open.notice.is_some());
        assert_eq!(open.calls, Some(vec![]));
        assert_eq!(s.comment(&open.id.unwrap()).unwrap().body, body);
        let said = json!({"act":"comment","id":id,"body":"","status":"completed"});
        assert!(!act(&mut s, said).unwrap().undo);
        assert_eq!(s.task(&id).unwrap().status, Status::Completed);
    }

    #[test]
    fn a_comment_keeps_the_quoted_place_and_the_reply() {
        let mut s = store();
        let id = task(&mut s, "t6y1k");
        act(
            &mut s,
            json!({"act":"description","id":id,"text":"名前はまだ無い。"}),
        )
        .unwrap();
        let first = json!({"act":"comment","id":id,"body":"m3d7f","quote":"名前","review":true});
        let first = act(&mut s, first).unwrap().id.unwrap();
        let made = s.comment(&first).unwrap();
        assert_eq!(made.anchor.unwrap().exact, "名前");
        let reply = json!({"act":"comment","id":id,"body":"j5c8p","reply":first,"review":true});
        let reply = act(&mut s, reply).unwrap().id.unwrap();
        assert_eq!(s.comment(&reply).unwrap().reply_to, Some(first.clone()));
        act(
            &mut s,
            json!({"act":"edit_comment","id":reply,"text":"b7n3q"}),
        )
        .unwrap();
        act(&mut s, json!({"act":"pin_comment","id":first,"on":true})).unwrap();
        assert_eq!(s.comment(&reply).unwrap().body, "b7n3q");
        assert!(s.comment(&first).unwrap().pinned);
        assert!(
            act(&mut s, json!({"act":"delete_comment","id":reply}))
                .unwrap()
                .undo
        );
        assert!(s.comment(&reply).is_err());
    }

    #[test]
    fn each_field_of_a_task_is_written() {
        let mut s = store();
        let top = task(&mut s, "c8v2n");
        let id = task(&mut s, "r4t9x");
        for (name, rest) in [
            ("title", json!({"text":"q7xk2mvp"})),
            ("priority", json!({"value":1})),
            ("percent", json!({"value":25})),
            ("date", json!({"field":"start","value":"2027-01-02"})),
            ("date", json!({"field":"due","value":"2027-01-03"})),
            ("estimate", json!({"text":"2時間"})),
            ("task_basis", json!({"value":Basis::STANDARD.code()})),
            ("add_label", json!({"text":"w2rk9d"})),
            ("add_label", json!({"text":"z8fd5s"})),
            ("remove_label", json!({"text":"w2rk9d"})),
            (
                "add_url",
                json!({"text":"https://q7xk2mvp.example/a https://q7xk2mvp.example/b"}),
            ),
            ("remove_url", json!({"text":"https://q7xk2mvp.example/a"})),
            ("parent", json!({"parent":top})),
        ] {
            let mut full = rest;
            full["act"] = json!(name);
            full["id"] = json!(id);
            act(&mut s, full).unwrap();
        }
        let t = s.task(&id).unwrap();
        assert_eq!(
            (t.title.as_str(), t.priority, t.percent),
            ("q7xk2mvp", 1, 25)
        );
        assert_eq!(t.start.as_deref(), Some("2027-01-02"));
        assert_eq!(t.due.as_deref(), Some("2027-01-03"));
        assert_eq!(t.estimate.unwrap().label(), "2時間");
        assert_eq!(t.time_basis, Some(Basis::STANDARD));
        assert_eq!(t.categories, ["z8fd5s"]);
        assert_eq!(t.urls, ["https://q7xk2mvp.example/b"]);
        assert_eq!(t.parent_id, Some(top));
        act(
            &mut s,
            json!({"act":"date","id":id,"field":"due","value":""}),
        )
        .unwrap();
        assert_eq!(s.task(&id).unwrap().due, None);
        let child = act(&mut s, json!({"act":"subtask","id":id,"text":"n6vb3x"})).unwrap();
        assert_eq!(s.task(&child.id.unwrap()).unwrap().parent_id, Some(id));
    }

    #[test]
    fn a_person_keeps_at_least_one_role() {
        let mut s = store();
        let id = task(&mut s, "k1dq8wmv");
        let person = act(&mut s, json!({"act":"new_person","id":id})).unwrap();
        assert_eq!(person.name.as_deref(), Some(NEW_PERSON));
        let person = person.id.unwrap();
        let role = |role: Role| json!({"act":"role","id":id,"person":person,"role":role.code()});
        act(&mut s, role(Role::A)).unwrap();
        act(&mut s, role(Role::R)).unwrap();
        assert!(act(&mut s, role(Role::A)).is_err());
        let roles = s.task(&id).unwrap().roles_of(&person).unwrap();
        assert!(roles.contains(Role::A) && !roles.contains(Role::R));
        act(&mut s, json!({"act":"share","id":id,"person":person})).unwrap();
        assert!(s.task(&id).unwrap().is_done_by(&person));
        act(&mut s, json!({"act":"person","id":id,"person":person})).unwrap();
        assert!(!s.task(&id).unwrap().assignee_ids.contains(&person));
        act(
            &mut s,
            json!({"act":"register_person","id":id,"person":person}),
        )
        .unwrap();
        assert!(s.task(&id).unwrap().assignee_ids.contains(&person));
    }

    #[test]
    fn an_alert_starts_from_the_standard_and_goes_back_to_it() {
        let mut s = store();
        let id = task(&mut s, "z6pt3hrc");
        let mut expected = s.due_alert_standard().unwrap().timed;
        toggle(&mut expected, 7);
        expected.sort_unstable();
        act(
            &mut s,
            json!({"act":"alert","id":id,"timed":true,"value":7}),
        )
        .unwrap();
        assert_eq!(s.task_alerts(&id).unwrap().timed, Some(expected));
        act(
            &mut s,
            json!({"act":"alert","id":id,"timed":true,"value":null}),
        )
        .unwrap();
        assert_eq!(s.task_alerts(&id).unwrap().timed, None);
    }

    #[test]
    fn several_tasks_change_move_and_go_together() {
        let mut s = store();
        let ids = [task(&mut s, "h5cnp6"), task(&mut s, "j4tq8m")];
        let label =
            |text: &str| json!({"act":"bulk","ids":ids,"to":{"labels":{"add":true,"text":text}}});
        assert!(act(&mut s, label(" ")).is_err());
        let one = json!({"act":"add_label","id":ids[0],"text":"w5c8hz"});
        act(&mut s, one).unwrap();
        let said = act(&mut s, label("w5c8hz")).unwrap().notice.unwrap();
        assert!(
            said.contains("1 件のタスクを変更しました（1 件は"),
            "{said}"
        );
        let place = act(&mut s, json!({"act":"new_workspace","parent":null})).unwrap();
        assert_eq!(place.name.as_deref(), Some(NEW_WORKSPACE));
        let place = place.id.unwrap();
        let moved = act(&mut s, json!({"act":"move","ids":ids,"workspace":place})).unwrap();
        assert_eq!(
            moved.notice.unwrap(),
            "2 件を「新規ワークスペース」に移しました。"
        );
        assert_eq!(s.task(&ids[1]).unwrap().workspace_id, Some(place));
        let gone = act(&mut s, json!({"act":"delete_tasks","ids":ids})).unwrap();
        assert_eq!(
            json!(gone),
            json!({"notice":"2 件のタスクを削除しました。","undo":true})
        );
        assert!(s.task(&ids[0]).is_err());
    }

    #[test]
    fn a_task_deleted_elsewhere_does_not_stop_the_rest_of_a_bulk_action() {
        let mut s = store();
        let place = s.create_workspace(None, "h3nd8wzr").unwrap().id;
        let far = s.create_workspace(None, "n6x2pb").unwrap().id;
        let ids: Vec<Id> = ["x9g4b", "t6y1k", "c8v2n"]
            .iter()
            .map(|title| task(&mut s, title))
            .collect();
        s.delete_task(&ids[1]).unwrap();
        let left = [&ids[0], &ids[2]];
        let mut said = |ask: Value| act(&mut s, ask).unwrap().notice.unwrap();
        assert_eq!(
            said(json!({"act":"move","ids":ids,"workspace":place})),
            "2 件を「h3nd8wzr」に移しました。"
        );
        assert_eq!(
            said(json!({"act":"bulk","ids":ids,"to":{"due":"2026-12-27"}})),
            "2 件のタスクを変更しました。"
        );
        assert_eq!(
            said(json!({"act":"duplicate","ids":ids})),
            "2 件のタスクを複製しました。"
        );
        for id in left {
            let task = s.task(id).unwrap();
            assert_eq!(task.workspace_id.as_ref(), Some(&place));
            assert_eq!(task.due.as_deref(), Some("2026-12-27"));
            s.link_task(id, &far).unwrap();
        }
        let ask = json!({"act":"unlink_tasks","ids":ids,"workspace":far});
        assert_eq!(
            act(&mut s, ask).unwrap().notice.unwrap(),
            "2 件をこのワークスペースから外しました。"
        );
        let gone = act(&mut s, json!({"act":"delete_tasks","ids":ids})).unwrap();
        assert_eq!(gone.notice.unwrap(), "2 件のタスクを削除しました。");
        assert!(left.iter().all(|id| s.task(id).is_err()));
    }

    #[test]
    fn a_missing_task_or_bot_is_told_by_its_name() {
        let mut s = store();
        let gone = task(&mut s, "x9g4b");
        s.all_tasks().unwrap();
        s.delete_task(&gone).unwrap();
        let ask = json!({"act":"status","id":gone,"status":"completed"});
        let told = s.missing_task(&gone).to_string();
        assert!(told.contains("x9g4b"), "{told}");
        assert_eq!(act(&mut s, ask.clone()).unwrap_err().to_string(), told);
        s.all_tasks().unwrap();
        assert_eq!(act(&mut s, ask.clone()).unwrap_err().to_string(), told);
        let all = json!({"act":"delete_tasks","ids":[gone]});
        assert_eq!(act(&mut s, all).unwrap_err().to_string(), told);
        s.forget_in_memory().unwrap();
        let unnamed = act(&mut s, ask).unwrap_err().to_string();
        assert_eq!(unnamed, s.missing_task(&gone).to_string());
        assert!(!unnamed.contains("x9g4b"), "{unnamed}");

        let bot = s.create_ai_bot("q7xk2mvp", "").unwrap().id;
        s.ai_bots().unwrap();
        s.delete_ai_bot(&bot).unwrap();
        assert!(matches!(
            s.delete_ai_bot(&bot),
            Err(crate::Error::NotFound(what)) if what.contains("q7xk2mvp")
        ));

        let skill = s.create_ai_skill(None, "h2w6z", "k3vn8rtc").unwrap().id;
        s.ai_skills(None).unwrap();
        s.delete_ai_skill(&skill).unwrap();
        assert!(matches!(
            s.ai_skill(&skill),
            Err(crate::Error::NotFound(what)) if what.contains("h2w6z")
        ));
        let place = s.create_workspace(None, "h3nd8wzr").unwrap().id;
        s.workspaces().unwrap();
        s.delete_workspace(&place).unwrap();
        assert!(matches!(
            s.workspace(&place),
            Err(crate::Error::NotFound(what)) if what.contains("h3nd8wzr")
        ));
        s.forget_in_memory().unwrap();
        let unnamed = s.ai_skill(&skill).unwrap_err().to_string();
        assert_eq!(unnamed, s.ai_skill("に載").unwrap_err().to_string());
        assert!(!unnamed.contains("h2w6z"), "{unnamed}");
    }

    #[test]
    fn a_task_shows_in_another_workspace_until_it_is_unlinked() {
        let mut s = store();
        let id = task(&mut s, "c3ym7g");
        let home = s.create_workspace(None, "h3nd8wzr").unwrap().id;
        let far = s.create_workspace(None, "n6x2pb").unwrap().id;
        act(&mut s, json!({"act":"move","ids":[id],"workspace":home})).unwrap();
        let linked = act(&mut s, json!({"act":"link","id":id,"workspace":far})).unwrap();
        assert_eq!(linked.notice.unwrap(), "「n6x2pb」と同期しました。");
        assert_eq!(s.task(&id).unwrap().linked_workspace_ids, [far.clone()]);
        act(&mut s, json!({"act":"unlink","id":id,"workspace":far})).unwrap();
        assert!(s.task(&id).unwrap().linked_workspace_ids.is_empty());
    }

    #[test]
    fn tasks_leave_a_workspace_only_when_they_are_in_another() {
        let mut s = store();
        let home = s.create_workspace(None, "h3nd8wzr").unwrap().id;
        let far = s.create_workspace(None, "n6x2pb").unwrap().id;
        let ids = [task(&mut s, "c3ym7g"), task(&mut s, "w2rk9d")];
        act(&mut s, json!({"act":"move","ids":ids,"workspace":home})).unwrap();
        act(&mut s, json!({"act":"link","id":ids[0],"workspace":far})).unwrap();
        let mut leave = |ids: &[Id]| {
            let leave = json!({"act":"unlink_tasks","ids":ids,"workspace":home});
            act(&mut s, leave).unwrap().notice.unwrap()
        };
        assert_eq!(
            leave(&ids),
            "1 件をこのワークスペースから外しました。同期先のない 1 件はそのままです。"
        );
        assert_eq!(s.task(&ids[0]).unwrap().workspace_id, Some(far.clone()));
        assert_eq!(s.task(&ids[1]).unwrap().workspace_id, Some(home.clone()));
        act(&mut s, json!({"act":"link","id":ids[1],"workspace":far})).unwrap();
        let leave = json!({"act":"unlink_tasks","ids":[ids[1]],"workspace":home});
        assert_eq!(
            act(&mut s, leave).unwrap().notice.unwrap(),
            "1 件をこのワークスペースから外しました。"
        );
    }

    #[test]
    fn a_copy_stays_in_the_workspace_of_the_task() {
        let mut s = store();
        let home = s.create_workspace(None, "h3nd8wzr").unwrap().id;
        let id = task(&mut s, "c3ym7g");
        act(&mut s, json!({"act":"move","ids":[id],"workspace":home})).unwrap();
        let made = act(&mut s, json!({"act":"duplicate","ids":[id]})).unwrap();
        assert_eq!(made.notice.unwrap(), "1 件のタスクを複製しました。");
        let copy = s.task(&made.id.unwrap()).unwrap();
        assert_eq!(copy.title, "c3ym7g のコピー");
        assert_eq!(copy.workspace_id, Some(home));
    }

    #[test]
    fn pasted_lines_become_tasks_and_links_become_copies() {
        let mut s = store();
        let home = s.create_workspace(None, "h3nd8wzr").unwrap().id;
        let top = task(&mut s, "c3ym7g");
        let id = act(&mut s, json!({"act":"subtask","id":top,"text":"w2rk9d"}));
        let id = id.unwrap().id.unwrap();
        act(&mut s, json!({"act":"priority","id":id,"value":1})).unwrap();
        let lines = ["z8fd5s".to_owned(), tasklink::url(&id)];
        let paste = json!({"act":"paste","scope":home,"lines":lines});
        let made = act(&mut s, paste).unwrap();
        assert_eq!(made.notice.unwrap(), "2 件のタスクを追加しました。");
        assert_eq!(made.tab, Some(Tab::Open));
        let copy = s.task(&made.id.unwrap()).unwrap();
        assert_eq!((copy.title.as_str(), copy.priority), ("w2rk9d", 1));
        assert_eq!((copy.parent_id, copy.workspace_id), (None, Some(home)));
        let all = s.tasks(crate::Scope::All, &crate::TaskFilter::default());
        assert!(all.unwrap().iter().any(|task| task.title == "z8fd5s"));
    }

    #[test]
    fn a_person_is_limited_to_the_chosen_workspaces() {
        let mut s = store();
        let home = s.create_workspace(None, "h3nd8wzr").unwrap().id;
        let made = act(&mut s, json!({"act":"add_person"})).unwrap();
        assert_eq!(made.name.as_deref(), Some(NEW_PERSON));
        let id = made.id.unwrap();
        let find = |s: &Store| s.people().unwrap().into_iter().find(|p| p.id == id);
        for workspaces in [vec![home], vec![]] {
            let scope = json!({"act":"person_scope","id":id,"workspaces":workspaces});
            act(&mut s, scope).unwrap();
            assert_eq!(find(&s).unwrap().workspace_ids, workspaces);
        }
        act(&mut s, json!({"act":"delete_person","id":id})).unwrap();
        assert!(find(&s).is_none());
    }

    #[test]
    fn the_settings_of_a_workspace_are_written() {
        let mut s = store();
        let id = s.create_workspace(None, "h3nd8wzr").unwrap().id;
        let code = Basis::STANDARD.code();
        let basis = json!({"act":"workspace_basis","id":id,"value":code});
        assert!(act(&mut s, basis).unwrap().read_pr.is_some());
        assert_eq!(s.workspace(&id).unwrap().time_basis, Some(Basis::STANDARD));
        let opened = s.workspace_settings(&id).unwrap();
        let mut input = opened.clone();
        input.date = Some("2027-01-03".into());
        input.defaults.priority = Some(1);
        let save = json!({"act":"save_workspace","opened":opened,"input":input});
        assert!(act(&mut s, save).unwrap().notice.is_some());
        assert_eq!(s.workspace_settings(&id).unwrap(), input);
    }

    #[test]
    fn an_import_without_a_place_makes_its_workspace() {
        let mut s = store();
        let batch = Batch {
            source: crate::intake::Source::Notion,
            items: vec![crate::intake::Item {
                key: "q7xk2mvp".into(),
                title: "c3ym7g".into(),
                ..Default::default()
            }],
            host: None,
        };
        assert_eq!(import(&mut s, None, "h3nd8wzr", &batch).unwrap().added, 1);
        let made = s.workspaces().unwrap().pop().unwrap();
        assert_eq!(made.name, "h3nd8wzr");
        let tasks = s.tasks(crate::Scope::All, &crate::TaskFilter::default());
        assert_eq!(tasks.unwrap()[0].workspace_id, Some(made.id.clone()));
        assert_eq!(
            import(&mut s, Some(&made.id), "n6x2pb", &batch)
                .unwrap()
                .skipped,
            1
        );
        assert_eq!(s.workspaces().unwrap().len(), 1);
    }

    #[test]
    fn each_write_from_outside_is_one_step_to_undo() {
        let mut s = store();
        let first = from_outside(&mut s, |s| Ok(task(s, "x9g4b"))).unwrap();
        let second = from_outside(&mut s, |s| Ok(task(s, "t6y1k"))).unwrap();
        assert!(s.undo().unwrap());
        assert!(s.task(&second).is_err());
        assert!(s.task(&first).is_ok());
    }

    #[test]
    fn nothing_is_written_from_outside_while_locked() {
        let mut s = store();
        lock::enable(&mut s).unwrap();
        lock::mark_closed(&mut s).unwrap();
        assert!(from_outside(&mut s, |s| Ok(task(s, "c8v2n"))).is_err());
        lock::mark_open(&mut s, crate::now_ms() / 1000).unwrap();
        assert!(from_outside(&mut s, |s| Ok(task(s, "c8v2n"))).is_ok());
    }

    #[test]
    fn a_comment_that_names_a_bot_calls_it() {
        let mut s = store();
        let id = task(&mut s, "w4n9zt");
        let bot = s.create_ai_bot("q7xk2mvp", "").unwrap().id;
        let comment = json!({"act":"comment","id":id,"body":"q7xk2mvp 吾輩は猫である"});
        let done = act(&mut s, comment).unwrap();
        assert_eq!(done.calls, Some(vec![bot]));
    }

    #[test]
    fn a_renamed_person_keeps_their_note() {
        let mut s = store();
        let who = s.create_person("b7n3q", false).unwrap().id;
        s.update_person(&who, "b7n3q", "w4n9zt").unwrap();
        act(
            &mut s,
            json!({"act":"rename_person","id":who,"text":"m3d7f"}),
        )
        .unwrap();
        let person = s.people().unwrap().into_iter().find(|p| p.id == who);
        let person = person.unwrap();
        assert_eq!(
            (person.name.as_str(), person.note.as_str()),
            ("m3d7f", "w4n9zt")
        );
    }
}
