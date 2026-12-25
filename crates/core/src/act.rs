use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::{
    alert, botcall,
    bulk::{BulkOp, ListMode},
    estimate::{self, Reading},
    lock, repeat,
    timing::Basis,
    view::{self, Tab},
    weblink, Actor, Anchor, Comment, Error, Id, NewComment, Result, Role, Status, Store, Task,
    TaskDraft,
};

pub const NEW_TASK: &str = "新規タスク";
pub const NEW_PERSON: &str = "新規担当者";
pub const NEW_WORKSPACE: &str = "新規ワークスペース";

pub const ALL: &str = "all";
pub const UNFILED: &str = "unfiled";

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
    CheckNotice {
        id: Id,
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

fn made(id: Id, name: String) -> Result<Done> {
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

fn toggle<T: PartialEq>(list: &mut Vec<T>, value: T) {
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
        None => "未所属".into(),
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

fn check_notice(s: &mut Store, id: &str) -> Result<Done> {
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
    undoable(format!("状態を「{}」にしました。", status.label()))
}

pub fn from_outside<T>(s: &mut Store, write: impl FnOnce(&mut Store) -> Result<T>) -> Result<T> {
    s.undo_mark()?;
    let done = lock::write_while_unlocked(s, write);
    let marked = s.undo_mark();
    done.and_then(|value| marked.map(|()| value))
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
                let title = if title.is_empty() { NEW_TASK } else { title };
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
                    Reading::Unreadable => return Err(invalid("解釈できません")),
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
                    Some(workspace) => s.create_local_person(NEW_PERSON, &workspace)?,
                    None => s.create_person(NEW_PERSON, false)?,
                };
                edit(s, &id, |d| d.assignee_ids.push(person.id.clone()))?;
                made(person.id, person.name)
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
                Ok(Done::default())
            }
            Act::Bulk { ids, to } => {
                if matches!(&to, BulkOp::Categories { values, .. } if values.is_empty()) {
                    return Err(invalid("ラベルを入力してください。"));
                }
                let changed = s.bulk_apply(&ids, &to)?;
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
                undoable(format!("{} 件のタスクを削除しました。", ids.len()))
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
                undoable("コメントを削除しました。".into())
            }
            Act::NewWorkspace { parent } => {
                let workspace = s.create_workspace(parent.as_deref(), NEW_WORKSPACE)?;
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
            Act::PlaceWorkspace { id, parent, at } => {
                s.place_workspace(&id, parent.as_deref(), at)?;
                Ok(Done::default())
            }
            Act::DeleteWorkspace { id } => {
                let name = s.workspace(&id)?.name;
                s.delete_workspace(&id)?;
                undoable(format!("「{name}」を削除しました。"))
            }
            Act::TaskOrder { ids } => {
                s.set_task_order(&ids)?;
                Ok(Done::default())
            }
            Act::CheckNotice { id } => check_notice(s, &id),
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
}
