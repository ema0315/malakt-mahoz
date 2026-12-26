use anyhow::Result;
use malakt_core::{
    estimate::elapsed_label,
    notice::NoticeKind,
    pomodoro::duration_label,
    repeat, tasklink,
    timing::{self, Basis},
    view, Actor, CompleteNote, Role, Status, Task,
};
use malakt_words::say;
use serde_json::{json, Value};

use super::{menus, person_face, priority_look, prose, space_look, status_look, talk, Ctx};

const PERCENTS: [u8; 5] = [0, 25, 50, 75, 100];

pub fn task(ctx: &Ctx<'_>, id: &str) -> Result<Value> {
    let task = ctx.s.task(id)?;
    let comments = ctx.s.comments(id)?;
    let subtasks = ctx.s.subtasks(id)?;
    let done = subtasks.iter().filter(|t| !t.status.is_open()).count();
    let files: Vec<Value> = ctx
        .s
        .attachments(id)?
        .iter()
        .map(|a| {
            json!({
                "id":a.id,"name":a.name,"size":view::format_bytes(a.size),"image":a.is_image()
            })
        })
        .collect();
    let artifacts: Vec<Value> = ctx
        .s
        .task_artifacts(id)?
        .iter()
        .map(|a| json!({"id":a.id,"title":a.title}))
        .collect();
    let urls: Vec<Value> = task
        .urls
        .iter()
        .map(|url| {
            let shown = malakt_ai::link::shown(url);
            json!({"url":url,"icon":shown.icon,"label":shown.label})
        })
        .collect();
    let mut sheet = json!({
        "id":task.id,"title":task.title,"url":tasklink::url(&task.id),
        "readonly":ctx.s.read_only_task_ids()?.contains(&task.id),
        "closed":!task.status.is_open(),"status":status_look(task.status),
        "urls":urls,"artifacts":artifacts,
        "workspace":place(ctx, task.workspace_id.as_deref()),
        "synced":ctx.s.sync_label_of_task(&task.id)?.map(|label| say!("同期: {label}", label)),
        "made":made(ctx, &task),"props":props(ctx, &task)?,
        "actions":status_actions(ctx, &task),
        "note":if task.status.is_open() {
            view::complete_note_text(&task, ctx.me(), &|id| ctx.person_name(id))
        } else {
            view::reopen_note_text(&task, ctx.me()).map(str::to_owned)
        },
        "description":task.description,"prose":prose::blocks(ctx, &task.description),
        "subtasks":{
            "text":if subtasks.is_empty() {
                String::new()
            } else {
                say!("（{done}/{all} 件が完了）", done, all = subtasks.len())
            },
            "rows":subtasks
                .iter()
                .map(|t| json!({
                    "id":t.id,"title":t.title,"status":status_look(t.status),
                    "closed":!t.status.is_open()
                }))
                .collect::<Vec<_>>()
        },
        "files":files,"filesText":if files.is_empty() {
            String::new()
        } else {
            say!("{n} 件"; "file", n = files.len())
        }
    });
    let unread = ctx.s.unread_task_notices(id)?;
    sheet["unread"] = json!(!unread.is_empty());
    sheet["answered"] = json!(unread.contains(&NoticeKind::BotCheckIn));
    sheet["tracked"] = json!(crate::native::tracked_label(ctx.s, &task));
    sheet["runs"] = json!(super::runs::of_task(ctx, id)?);
    talk::onto(ctx, &task, &comments, &mut sheet)?;
    Ok(sheet)
}

fn place(ctx: &Ctx<'_>, id: Option<&str>) -> Value {
    match id.and_then(|id| ctx.space(id)) {
        Some(space) => space_look(space),
        None => json!({"id":null,"name":say!("未所属"),"icon":"inbox"}),
    }
}

fn made(ctx: &Ctx<'_>, task: &Task) -> Value {
    let line = |actor: &Actor, known: String, unknown: String| match ctx.who(actor) {
        Some(who) => json!({"who":who,"text":known}),
        None => json!({"who":null,"text":unknown}),
    };
    let created = view::format_datetime(task.created_at);
    let updated = view::format_relative(task.updated_at, malakt_core::now_ms());
    json!([
        line(
            &task.created_by,
            say!("が作成 {at}", at = created),
            say!("作成 {at}", at = created)
        ),
        line(
            &task.updated_by,
            say!("が更新 {at}", at = updated),
            say!("更新 {at}", at = updated)
        )
    ])
}

fn props(ctx: &Ctx<'_>, task: &Task) -> Result<Vec<Value>> {
    let id = &task.id;
    let mut out = vec![
        json!({
            "id":"status","name":say!("状態"),"kind":"status","status":status_look(task.status),
            "menu":{"of":"status","id":id}
        }),
        json!({
            "id":"priority","name":say!("優先度"),"kind":"priority",
            "priority":priority_look(task.priority),"menu":{"of":"priority","id":id}
        }),
        people(ctx, task)?,
        date(ctx, task, "start", say!("開始日"), task.start.as_deref()),
        date(ctx, task, "due", say!("期限"), task.due.as_deref()),
    ];
    if let Some(alerts) = menus::alert_kind(ctx, task)? {
        out.push(json!({
            "id":"alerts","name":say!("通知"),"kind":"menu","text":alerts.shown(),
            "menu":{"of":"alerts","id":id}
        }));
    }
    let repeated = ctx.s.repeat(id)?;
    out.push(json!({
        "id":"repeat","name":say!("繰り返し"),"kind":"menu","icon":"repeat",
        "text":repeated.as_ref().map_or_else(|| say!("なし").into(), |r| r.rule.label()),
        "note":repeated.as_ref().map(|r| repeat::next_label(&r.next_at)),
        "menu":{"of":"repeat","id":id}
    }));
    if let Some(repeated) = &repeated {
        out.push(json!({
            "id":"repeat_ai","name":say!("AI への指示"),"kind":"words","text":repeated.ai
        }));
    }
    out.push(json!({
        "id":"percent","name":say!("進捗"),"kind":"percent","value":task.percent,"choices":PERCENTS
    }));
    let (count, spent) = ctx.s.work_total(id)?;
    if count > 0 {
        out.push(json!({
            "id":"work","name":say!("作業時間"),"kind":"text",
            "text":say!("{length}（{n} 回）", length = duration_label(spent), n = count)
        }));
    }
    out.push(json!({
        "id":"estimate","name":say!("予想工数"),"kind":"estimate",
        "text":task.estimate.map(|e| e.label())
    }));
    out.push(elapsed(ctx, task));
    out.push(json!({
        "id":"labels","name":say!("ラベル"),"kind":"labels","labels":task.categories
    }));
    let parent = task
        .parent_id
        .as_deref()
        .and_then(|id| ctx.s.task(id).ok())
        .map(|t| json!({"id":t.id,"title":t.title}));
    out.push(json!({"id":"parent","name":say!("親タスク"),"kind":"parent","parent":parent}));
    let linked: Vec<Value> = task
        .linked_workspace_ids
        .iter()
        .map(|id| place(ctx, Some(id)))
        .collect();
    out.push(json!({
        "id":"places","name":say!("ワークスペース"),"kind":"places",
        "home":place(ctx, task.workspace_id.as_deref()),"linked":linked,
        "linkable":task.workspace_id.is_some()
    }));
    if let Some(at) = task.completed_at {
        out.push(json!({
            "id":"completed","name":say!("完了日時"),"kind":"text","text":view::format_datetime(at)
        }));
    }
    Ok(out)
}

fn date(ctx: &Ctx<'_>, task: &Task, id: &str, name: &str, value: Option<&str>) -> Value {
    json!({
        "id":id,"name":name,"kind":"date","value":value,"task":task.id,
        "text":value.map(|value| view::format_date(value, ctx.today()))
    })
}

fn people(ctx: &Ctx<'_>, task: &Task) -> Result<Value> {
    let roles_on = ctx.s.synced_with(task)?.is_none();
    let roles_of = |at: usize| task.assignee_roles.get(at).copied().unwrap_or_default();
    let assigned: Vec<Value> = task
        .assignee_ids
        .iter()
        .enumerate()
        .map(|(at, person)| {
            let mut face = person_face(&ctx.person_name(person));
            face["id"] = json!(person);
            face["done"] = json!(task.assignee_done.get(at).is_some_and(Option::is_some));
            if roles_on {
                face["roles"] = json!(roles_of(at)
                    .iter()
                    .map(Role::code)
                    .collect::<Vec<_>>()
                    .join(say!("・")));
            }
            face
        })
        .collect();
    let choices: Vec<Value> = ctx
        .people
        .iter()
        .filter(|p| {
            task.assignee_ids.contains(&p.id) || ctx.person_is_in(p, task.workspace_id.as_deref())
        })
        .map(|p| {
            let at = task.assignee_ids.iter().position(|id| *id == p.id);
            let mut face = person_face(&p.name);
            face["id"] = json!(p.id);
            face["on"] = json!(at.is_some());
            if let Some(at) = at.filter(|_| roles_on) {
                let roles = roles_of(at);
                face["roles"] = json!(Role::ALL.map(|role| json!({
                    "code":role.code(),"label":role.label(),"on":roles.contains(role)
                })));
            }
            face
        })
        .collect();
    Ok(json!({
        "id":"people","name":say!("担当"),"kind":"people","people":assigned,"choices":choices,
        "menu":{"of":"other_people","id":task.id}
    }))
}

fn elapsed(ctx: &Ctx<'_>, task: &Task) -> Value {
    let basis: Basis = timing::basis_of(task, &ctx.workspaces, ctx.standard);
    let span = timing::span(task, basis, ctx.me(), malakt_core::now_ms());
    let mut row = json!({
        "id":"elapsed","name":say!("所要時間"),"kind":"elapsed","basis":basis.label(),
        "menu":{"of":"task_basis","id":task.id},
        "pr":basis.uses_pr()
            .then(|| timing::pr_text(task, &|url| malakt_ai::link::shown(url).label))
    });
    let Some(span) = span else {
        row["text"] = json!("—");
        return row;
    };
    row["text"] = json!(elapsed_label(span.ms()));
    row["running"] = json!(span.running);
    row["over"] = json!(timing::over_estimate(task, Some(span)));
    row["span"] = json!(span.text());
    if let Some((text, over)) = timing::diff_text(task, &span) {
        row["diff"] = json!({"text":text,"over":over});
    }
    if let Some(estimate) = task.estimate.map(|e| e.total_ms()).filter(|ms| *ms > 0) {
        row["meter"] = json!({"spent":span.ms(),"estimate":estimate});
    }
    row
}

fn status_actions(ctx: &Ctx<'_>, task: &Task) -> Vec<Value> {
    let set = |label: &str, status: Status| {
        json!({
            "name":label,"look":status_look(status),
            "act":{"act":"status","id":task.id,"status":status}
        })
    };
    if !task.status.is_open() {
        return vec![set(say!("再開する"), Status::NeedsAction)];
    }
    let mut out = match task.complete_note(ctx.me()) {
        Some(CompleteNote::MineDone(_)) => Vec::new(),
        Some(CompleteNote::Mine(_)) => vec![set(say!("自分の分を完了にする"), Status::Completed)],
        _ => vec![set(say!("完了にする"), Status::Completed)],
    };
    out.push(set(say!("中止にする"), Status::Cancelled));
    out
}
