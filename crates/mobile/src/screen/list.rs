use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use anyhow::Result;
use malakt_core::{
    columns::{self, Column},
    estimate::elapsed_label,
    search, timing,
    view::{self, AssigneeFilter, ListQuery, ListRow, Priority, Sort, Tab, TimeFilter, Timing},
    Id, Role, Scope, Status, Task, TaskDraft, Workspace,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::{
    menus::{self, item, line, Entry},
    priority_look, space_look, status_look, Ctx,
};

const HOME_ROWS: usize = 200;

pub fn shell(ctx: &Ctx<'_>) -> Result<Value> {
    let synced = ctx.s.sync_labels_of_workspaces()?;
    let accounts = ctx.s.caldav_accounts_of_workspaces()?;
    let mut children: HashMap<Option<&str>, Vec<&Workspace>> = HashMap::new();
    for space in &ctx.workspaces {
        children
            .entry(space.parent_id.as_deref())
            .or_default()
            .push(space);
    }
    for list in children.values_mut() {
        list.sort_by_key(|w| (w.position, w.id.as_str()));
    }
    let mut spaces = Vec::new();
    let mut stack: Vec<(&Workspace, usize)> = children
        .get(&None)
        .into_iter()
        .flatten()
        .rev()
        .map(|w| (*w, 0))
        .collect();
    while let Some((space, depth)) = stack.pop() {
        let below = children.get(&Some(space.id.as_str()));
        let mut row = space_look(space);
        row["depth"] = json!(depth);
        row["parent"] = json!(space.parent_id);
        row["children"] = json!(below.is_some());
        row["synced"] = json!(synced.get(&space.id));
        let account = accounts.get(&space.id);
        row["account"] = json!(account.map(|(id, _)| id));
        row["orphan"] = json!(account.is_some_and(|(_, kept)| !kept));
        spaces.push(row);
        stack.extend(below.into_iter().flatten().rev().map(|w| (*w, depth + 1)));
    }
    let bots: Vec<Value> = ctx.bots.iter().map(|bot| ctx.bot_face(bot)).collect();
    Ok(json!({
        "main":ctx.main,"unread":ctx.s.unread_notice_count()?,
        "workspaces":spaces,"bots":bots
    }))
}

pub fn home(ctx: &Ctx<'_>, mine: bool) -> Result<Value> {
    let until = view::add_days(ctx.today(), view::HOME_DUE_DAYS);
    let me = ctx.me().filter(|_| mine);
    let locked = ctx.s.read_only_task_ids()?;
    let due: Vec<Value> = ctx
        .s
        .listed_due(&until, me)?
        .iter()
        .take(HOME_ROWS)
        .map(|task| {
            json!({
                "id":task.id,"title":task.title,"due":ctx.due(task),
                "status":status_look(task.status),"readonly":locked.contains(&task.id)
            })
        })
        .collect();
    let mut spaces: Vec<&Workspace> = ctx
        .workspaces
        .iter()
        .filter(|w| w.parent_id.is_none())
        .collect();
    spaces.sort_by_key(|w| (w.position, w.id.as_str()));
    let spaces: Vec<Value> = spaces
        .into_iter()
        .map(|space| {
            let mut card = space_look(space);
            card["date"] = json!(space
                .date
                .as_deref()
                .map(|date| view::format_date(date, ctx.today())));
            card
        })
        .collect();
    Ok(json!({
        "heading":"期限が近いタスク","mine":mine,
        "empty":if mine {
            "自分が担当の、期限が近いタスクはありません。"
        } else {
            "期限が近いタスクはありません。"
        },
        "due":due,"spaces":spaces
    }))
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
        match self.due {
            Some(due) if due.is_empty() => draft.due = None,
            Some(due) => draft.due = Some(due),
            None => {}
        }
    }
}

#[derive(Deserialize)]
#[serde(default)]
pub struct Query {
    scope: String,
    tab: String,
    q: String,
    status: String,
    assignee: String,
    role: String,
    priority: Option<u8>,
    label: Option<String>,
    time: Option<usize>,
    sort: usize,
    descending: bool,
    open: HashSet<Id>,
    limit: usize,
    quick: Quick,
}

impl Default for Query {
    fn default() -> Self {
        Self {
            scope: "all".into(),
            tab: String::new(),
            q: String::new(),
            status: String::new(),
            assignee: String::new(),
            role: String::new(),
            priority: None,
            label: None,
            time: None,
            sort: 0,
            descending: false,
            open: HashSet::new(),
            limit: 60,
            quick: Quick::default(),
        }
    }
}

pub fn target_of(scope: &str) -> Option<&str> {
    (!matches!(scope, "" | "all" | "unfiled")).then_some(scope)
}

pub fn scope_of(scope: &str) -> Scope<'_> {
    match scope {
        "" | "all" => Scope::All,
        "unfiled" => Scope::Unfiled,
        id => Scope::Workspace(id),
    }
}

pub fn tab_key(tab: Tab) -> &'static str {
    match tab {
        Tab::Open => "open",
        Tab::Closed => "closed",
        Tab::Others => "others",
    }
}

impl Query {
    fn filters(&self) -> ListQuery {
        ListQuery {
            tab: match self.tab.as_str() {
                "closed" => Tab::Closed,
                "others" => Tab::Others,
                _ => Tab::Open,
            },
            q: self.q.clone(),
            status: Status::parse(&self.status),
            assignee: match self.assignee.as_str() {
                "" => AssigneeFilter::All,
                "me" => AssigneeFilter::Me,
                "none" => AssigneeFilter::Unassigned,
                id => AssigneeFilter::Person(id.to_owned()),
            },
            my_role: Role::parse(&self.role),
            priority: self.priority.map(Priority::of),
            category: self.label.clone(),
            time: self.time.and_then(|i| TimeFilter::ALL.get(i).copied()),
            sort: Sort::ALL.get(self.sort).copied().unwrap_or_default(),
            descending: self.descending,
        }
    }
}

fn toggles(columns: &[columns::TableColumn]) -> Vec<Entry> {
    let rows = columns.iter();
    rows.map(|c| {
        item(c.column.label())
            .checked(!c.hidden)
            .act(json!({"act":"column","id":c.column.key(),"hidden":!c.hidden}))
    })
    .collect()
}

fn column_menu(
    ctx: &Ctx<'_>,
    query: &Query,
    columns: &[columns::TableColumn],
    column: Column,
) -> Vec<Entry> {
    let sort = column.sort();
    let flip = sort.starts_from_the_largest();
    let current = Sort::ALL.get(query.sort).copied().unwrap_or_default();
    let at = Sort::ALL.iter().position(|s| *s == sort);
    let mut menu: Vec<Entry> = [("昇順で並べ替え", false), ("降順で並べ替え", true)]
        .map(|(name, down)| {
            item(name)
                .checked(current == sort && (query.descending != flip) == down)
                .set(json!({"sort":at,"descending":down != flip}))
        })
        .into();
    menu.push(line());
    if column == Column::Due {
        menu.extend(view::DueFormat::ALL.map(|format| {
            item(match format {
                view::DueFormat::Date => "日付で表示",
                view::DueFormat::Relative => "相対で表示",
            })
            .checked(ctx.format == format)
            .act(json!({"act":"due_format","value":format.key()}))
        }));
        menu.push(line());
    }
    menu.push(item("この列を隠す").act(json!({"act":"column","id":column.key(),"hidden":true})));
    menu.push(line());
    menu.extend(toggles(columns));
    menu
}

fn cell(ctx: &Ctx<'_>, task: &Task, column: Column) -> Option<Value> {
    let named = |text: String| json!({"text":format!("{} {text}", column.label())});
    let mut cell = match column {
        Column::Status => json!({"status":status_look(task.status)}),
        Column::Priority => json!({"priority":priority_look(task.priority)}),
        Column::Assignee => json!({"people":ctx.people_of(&task.assignee_ids)}),
        Column::Due => json!({"due":ctx.due(task),"value":task.due}),
        Column::Updated => named(view::format_relative(
            task.updated_at,
            malakt_core::now_ms(),
        )),
        Column::Estimate => {
            let estimate = task.estimate.map(|e| e.label());
            let mut cell = named(estimate.clone().unwrap_or_else(|| "—".into()));
            cell["value"] = json!(estimate);
            cell
        }
        Column::Elapsed => {
            let basis = timing::basis_of(task, &ctx.workspaces, ctx.standard);
            let span = timing::span(task, basis, ctx.me(), malakt_core::now_ms())?;
            named(elapsed_label(span.ms()))
        }
        Column::LastComment => {
            let last = task.comments.last.as_ref()?;
            json!({"text":view::one_line(&last.body),"comment":last.id})
        }
        Column::Comments => {
            let last = task.comments.last.as_ref()?;
            json!({"text":task.comments.count.to_string(),"comment":last.id})
        }
    };
    cell["id"] = json!(column.key());
    Some(cell)
}

fn sorts(query: &Query, columns: &[columns::TableColumn]) -> Value {
    let sort = Sort::ALL.get(query.sort).copied().unwrap_or_default();
    let falls = query.descending != sort.starts_from_the_largest();
    let mut menu: Vec<Entry> = Sort::ALL
        .iter()
        .enumerate()
        .map(|(i, s)| {
            item(s.label())
                .checked(*s == sort)
                .set(json!({"sort":i,"descending":false}))
        })
        .collect();
    menu.push(line());
    menu.push(item("列").menu(toggles(columns)));
    menu.push(line());
    menu.extend([("昇順", false), ("降順", true)].map(|(name, down)| {
        item(name)
            .checked(falls == down)
            .set(json!({"descending":down != sort.starts_from_the_largest()}))
    }));
    let value = match (query.descending, falls) {
        (false, _) => sort.label().to_owned(),
        (true, down) => format!("{}・{}", sort.label(), if down { "降順" } else { "昇順" }),
    };
    json!({
        "id":"sort","name":"並び順","value":value,"active":false,"clearable":false,
        "clear":{"sort":Value::Null},"menu":menu
    })
}

fn select(key: &str, name: &str, current: &Value, options: Vec<(String, Value)>) -> Value {
    let active = !current.is_null() && *current != json!("");
    let shown = options
        .iter()
        .find(|(_, value)| value == current)
        .or(options.first())
        .map(|(label, _)| label.clone());
    let menu: Vec<Entry> = options
        .into_iter()
        .map(|(label, value)| {
            item(label)
                .checked(value == *current)
                .set(json!({ key: value }))
        })
        .collect();
    json!({
        "id":key,"name":name,"value":shown,"active":active,"clearable":true,
        "clear":{key:if current.is_string() { json!("") } else { Value::Null }},"menu":menu
    })
}

fn selects(
    ctx: &Ctx<'_>,
    query: &Query,
    labels: Vec<String>,
    columns: &[columns::TableColumn],
) -> Vec<Value> {
    let every = |none: Value| vec![("すべて".to_owned(), none)];
    let mut status = every(json!(""));
    status.extend(
        Status::ALL
            .iter()
            .map(|s| (s.label().into(), json!(s.as_str()))),
    );
    let mut people = every(json!(""));
    people.push(("自分".into(), json!("me")));
    people.push(("未割り当て".into(), json!("none")));
    let here = target_of(&query.scope);
    people.extend(
        ctx.people
            .iter()
            .filter(|p| here.is_none() || ctx.person_is_in(p, here))
            .map(|p| (p.name.clone(), json!(p.id))),
    );
    let mut roles = every(json!(""));
    roles.extend(Role::ALL.iter().map(|role| {
        (
            format!("{}（{}）", role.code(), role.label()),
            json!(role.code()),
        )
    }));
    let mut priority = every(Value::Null);
    priority.extend(
        [Priority::High, Priority::Mid, Priority::Low, Priority::None]
            .map(|p| (p.label().into(), json!(p.value()))),
    );
    let mut category = every(Value::Null);
    category.extend(
        labels
            .into_iter()
            .map(|label| (label.clone(), json!(label))),
    );
    let mut time = every(Value::Null);
    time.extend(
        TimeFilter::ALL
            .iter()
            .enumerate()
            .map(|(i, f)| (f.label().into(), json!(i))),
    );
    vec![
        select("status", "状態", &json!(query.status), status),
        select("assignee", "担当", &json!(query.assignee), people),
        select("role", "自分の役", &json!(query.role), roles),
        select("priority", "優先度", &json!(query.priority), priority),
        select("label", "ラベル", &json!(query.label), category),
        select("time", "予想工数", &json!(query.time), time),
        sorts(query, columns),
    ]
}

pub fn list(ctx: &Ctx<'_>, query: Query) -> Result<Value> {
    let place = target_of(&query.scope).and_then(|id| ctx.space(id));
    let tasks = ctx.s.listed_tasks(scope_of(&query.scope))?;
    let filters = query.filters();
    let name = |id: &str| ctx.person_name(id);
    let texts = if filters.q.trim().is_empty() {
        None
    } else {
        let mut index = search::Index::default();
        Some(index.texts(
            &tasks,
            &ctx.s.inner_texts()?,
            search::people_key(&ctx.people),
            &|id| {
                ctx.people
                    .iter()
                    .find(|p| p.id == id)
                    .map_or_else(String::new, |p| p.name.clone())
            },
        ))
    };
    let timing = Timing {
        workspaces: &ctx.workspaces,
        standard: ctx.standard,
        now: malakt_core::now_ms(),
    };
    let hits = view::apply_timed(
        &tasks,
        &filters,
        ctx.me(),
        &name,
        &timing,
        texts.as_deref().map(Vec::as_slice),
    );
    let active = filters.active_count() > 0;
    let outline = match place {
        Some(space) => view::outline(
            &tasks,
            &hits,
            &ctx.workspaces,
            &space.id,
            &query.open,
            active,
        ),
        None => view::Outline::flat(hits),
    };
    let columns = columns::saved(ctx.s)?;
    let shown: Vec<Column> = columns
        .iter()
        .filter(|c| !c.hidden)
        .map(|c| c.column)
        .collect();
    let menus: serde_json::Map<String, Value> = shown
        .iter()
        .map(|c| {
            let menu = column_menu(ctx, &query, &columns, *c);
            (c.key().to_owned(), json!(menu))
        })
        .collect();
    let marks = Marks {
        locked: ctx.s.read_only_task_ids()?,
        repeating: ctx.s.repeating_task_ids()?,
        homes: matches!(scope_of(&query.scope), Scope::All),
        shown,
    };
    let rows: Vec<Value> = outline
        .rows
        .iter()
        .take(query.limit)
        .map(|row| match row {
            ListRow::Folder {
                workspace,
                depth,
                count,
                open,
            } => {
                let mut folder = space_look(&ctx.workspaces[*workspace]);
                folder["kind"] = json!("folder");
                folder["depth"] = json!(depth);
                folder["count"] = json!(count);
                folder["open"] = json!(open);
                folder
            }
            ListRow::Task { index, depth } => {
                task_row(ctx, &tasks[outline.visible[*index]], *depth, &marks)
            }
        })
        .collect();
    let counts = view::counts(&tasks, ctx.me());
    let tabs: Vec<Value> = [
        (Tab::Open, "circle-dot", "未完了"),
        (Tab::Closed, "circle-check", "完了"),
        (Tab::Others, "users", "担当外"),
    ]
    .into_iter()
    .map(|(tab, icon, name)| {
        json!({
            "id":tab_key(tab),"icon":icon,"name":name,
            "count":counts.of(tab),"on":filters.tab == tab
        })
    })
    .collect();
    let empty = if tasks.is_empty() {
        "まだタスクがありません"
    } else if active {
        "条件に合うタスクはありません。"
    } else {
        match filters.tab {
            Tab::Open => "未完了のタスクはありません。",
            Tab::Closed => "完了したタスクはありません。",
            Tab::Others => "担当外のタスクはありません。",
        }
    };
    let title = match scope_of(&query.scope) {
        Scope::All => "すべてのタスク".into(),
        Scope::Unfiled => "未所属のタスク".into(),
        Scope::Workspace(id) => ctx.space_name(Some(id)),
    };
    let path = place.map(|space| view::workspace_path(&ctx.workspaces, &space.id));
    let crumbs: Vec<Value> = path
        .filter(|path| path.len() >= 2)
        .into_iter()
        .flatten()
        .map(|at| space_look(&ctx.workspaces[at]))
        .collect();
    let labels = ctx.s.listed_categories(scope_of(&query.scope))?;
    let here = target_of(&query.scope);
    let everyone: Vec<Value> = ctx
        .people
        .iter()
        .filter(|p| ctx.person_is_in(p, here))
        .map(|p| json!({"id":p.id,"name":p.name}))
        .collect();
    Ok(json!({
        "title":title,"everyone":everyone,"space":place.map(space_look),"crumbs":crumbs,
        "date":place
            .and_then(|w| w.date.as_deref())
            .map(|date| view::format_date(date, ctx.today())),
        "tabs":tabs,"filters":selects(ctx, &query, labels, &columns),"filtered":active,
        "rows":rows,"more":outline.rows.len() > query.limit,
        "visible":outline.visible.iter().map(|&i| &tasks[i].id).collect::<Vec<_>>(),
        "byHand":Sort::ALL.get(query.sort) == Some(&Sort::Manual) && !query.descending,
        "linked":outline
            .visible
            .iter()
            .map(|&i| &tasks[i])
            .filter(|task| !task.linked_workspace_ids.is_empty())
            .map(|task| &task.id)
            .collect::<Vec<_>>(),
        "empty":empty,"columnMenus":menus,"quick":quick(ctx, &query)?,
        "bulk":{
            "status":Status::ALL.map(|s| json!({"name":s.label(),"value":s.as_str()})),
            "priority":Priority::ALL.map(|p| json!({"name":p.label(),"value":p.value()}))
        }
    }))
}

struct Marks {
    locked: HashSet<Id>,
    repeating: HashSet<Id>,
    homes: bool,
    shown: Vec<Column>,
}

fn task_row(ctx: &Ctx<'_>, task: &Arc<Task>, depth: usize, marks: &Marks) -> Value {
    let open = task.status.is_open();
    let mut row = json!({
        "kind":"task","id":task.id,"title":task.title,"depth":depth,
        "sub":task.parent_id.is_some(),"closed":!open,
        "readonly":marks.locked.contains(&task.id),"repeat":marks.repeating.contains(&task.id),
        "labels":task.categories,"percent":if open { task.percent } else { 0 },
        "linked":match task.linked_workspace_ids.len() {
            0 => 0,
            n => n + 1,
        },
        "cells":marks.shown.iter().filter_map(|c| cell(ctx, task, *c)).collect::<Vec<_>>()
    });
    if marks.homes {
        row["home"] = json!(ctx.home_of(task));
    }
    row
}

fn quick(ctx: &Ctx<'_>, query: &Query) -> Result<Value> {
    let place = target_of(&query.scope);
    let mut draft = ctx.s.quick_draft(place)?;
    query.quick.clone().onto(&mut draft);
    let set = |next: Quick| {
        json!({"quick":Quick {
            status: next.status.or(Some(draft.status)),
            priority: next.priority.or(Some(draft.priority)),
            people: next.people.or_else(|| Some(draft.assignee_ids.clone())),
            due: next.due.or_else(|| draft.due.clone().or(Some(String::new()))),
        }})
    };
    let current = Priority::of(draft.priority);
    let people: Vec<Entry> = ctx
        .people
        .iter()
        .filter(|p| draft.assignee_ids.contains(&p.id) || ctx.person_is_in(p, place))
        .map(|p| {
            let on = draft.assignee_ids.contains(&p.id);
            let mut ids = draft.assignee_ids.clone();
            if on {
                ids.retain(|id| *id != p.id);
            } else {
                ids.push(p.id.clone());
            }
            item(p.name.clone()).checked(on).set(set(Quick {
                people: Some(ids),
                ..Quick::default()
            }))
        })
        .collect();
    Ok(json!({
        "value":set(Quick::default())["quick"],
        "status":status_look(draft.status),
        "statusMenu":Status::ALL
            .map(|s| item(s.label()).checked(s == draft.status).set(set(Quick {
                status: Some(s),
                ..Quick::default()
            }))),
        "priority":priority_look(draft.priority),
        "priorityMenu":menus::PRIORITIES
            .map(|p| item(p.label()).checked(p == current).set(set(Quick {
                priority: Some(p.value()),
                ..Quick::default()
            }))),
        "people":ctx.people_of(&draft.assignee_ids),
        "peopleMenu":people,
        "due":match &draft.due {
            Some(due) => json!({"text":view::format_date(due, ctx.today())}),
            None => json!({"text":"—","tone":"muted"}),
        },
        "dueValue":draft.due
    }))
}

pub fn tree<'a>(ctx: &'a Ctx<'_>) -> Vec<(&'a Workspace, usize)> {
    let mut rows = Vec::new();
    let mut stack: Vec<(&Workspace, usize)> = top(ctx, None).map(|w| (w, 0)).collect();
    stack.reverse();
    while let Some((space, depth)) = stack.pop() {
        rows.push((space, depth));
        let mut below: Vec<_> = top(ctx, Some(&space.id)).map(|w| (w, depth + 1)).collect();
        below.reverse();
        stack.extend(below);
    }
    rows
}

pub fn places(ctx: &Ctx<'_>, except: &[Id]) -> Value {
    let mut rows = vec![json!({"id":null,"name":"未所属","icon":"inbox","depth":0})];
    rows.extend(
        tree(ctx)
            .into_iter()
            .filter(|(space, _)| !except.contains(&space.id))
            .map(|(space, depth)| {
                let mut row = space_look(space);
                row["depth"] = json!(depth);
                row
            }),
    );
    json!({ "rows": rows })
}

pub fn linkable(ctx: &Ctx<'_>, id: &str) -> Result<Value> {
    let task = ctx.s.task(id)?;
    let home = task.workspace_id.as_deref().and_then(|id| ctx.space(id));
    let date = home.and_then(|w| w.date.as_deref());
    let rows: Vec<Value> = ctx
        .workspaces
        .iter()
        .filter(|w| !task.is_in(&w.id))
        .map(|w| {
            let mut row = space_look(w);
            row["same"] = json!(date.is_some() && w.date.as_deref() == date);
            row
        })
        .collect();
    Ok(json!({ "rows": rows }))
}

fn top<'a>(ctx: &'a Ctx<'_>, parent: Option<&str>) -> impl Iterator<Item = &'a Workspace> {
    let mut list: Vec<&Workspace> = ctx
        .workspaces
        .iter()
        .filter(|w| w.parent_id.as_deref() == parent)
        .collect();
    list.sort_by_key(|w| (w.position, w.id.as_str()));
    list.into_iter()
}
