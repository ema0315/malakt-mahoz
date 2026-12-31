use anyhow::Result;
use malakt_core::{
    alert::TaskAlerts,
    catch::Caught,
    folders::FolderSkill,
    repeat::{next_label, Rule},
    routine::Routine,
    schedule::{due_days_label, Schedule, DUE_DAYS, DUE_HOURS},
    skills::AiSkill,
    task_events::TaskEventKind,
    time_of, timing,
    view::{self, Priority},
    Id, Role, Scope, Status, TaskFilter,
};
use malakt_words::{say, tell};
use serde::Deserialize;
use serde_json::{json, Value};

use super::{
    field::{menu, Put},
    list::tree,
    menus::{self, alert_menu, item, line, rule_menu, Alerts, Entry, PRIORITIES},
    status_look, Ctx,
};

const PERCENTS: [u8; 5] = [0, 25, 50, 75, 100];
const MAX_PARENTS: usize = 50;
const WIDE_SPACE: &str = "　";

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Rule,
    Routine,
    Schedule,
    Catch,
}

pub fn auto(ctx: &Ctx<'_>, kind: Kind, workspace: Option<&str>) -> Result<Value> {
    let scope = workspace.filter(|id| ctx.space(id).is_some());
    let mut out = match kind {
        Kind::Rule => json!({
            "add":say!("スキルを追加"),
            "import":say!("ファイルから取り込む"),
            "rows":ctx.s.ai_skills(scope)?.iter().map(rule)
                .chain(folders(ctx, scope)?).collect::<Vec<_>>(),
            "lost":lost(ctx, scope)?
        }),
        Kind::Routine => json!({
            "add":say!("ルーティンを追加"),
            "rows":ctx.s.routines(scope)?.iter().map(|r| routine(ctx, r))
                .collect::<Result<Vec<_>>>()?
        }),
        Kind::Schedule => json!({
            "add":say!("定時タスクを追加"),
            "rows":ctx.s.schedules(scope)?.iter().map(|v| schedule(ctx, v))
                .collect::<Result<Vec<_>>>()?
        }),
        Kind::Catch => {
            return Ok(json!({"add":say!("ルールを追加"),"rows":caught_rules(ctx)?}));
        }
    };
    let none = match kind {
        Kind::Rule => say!("すべてのワークスペース"),
        _ => say!("未所属"),
    };
    let name = scope.and_then(|id| ctx.space(id)).map_or(none, |w| &w.name);
    out["scope"] = json!({"id":scope,"name":name,"menu":scopes(ctx, scope, none)});
    Ok(out)
}

fn scopes(ctx: &Ctx<'_>, scope: Option<&str>, none: &str) -> Vec<Entry> {
    let mut menu = vec![item(none)
        .checked(scope.is_none())
        .set(json!({"scope":null}))];
    menu.extend(tree(ctx).into_iter().map(|(space, depth)| {
        item(format!("{}{}", WIDE_SPACE.repeat(depth), space.name))
            .checked(scope == Some(space.id.as_str()))
            .set(json!({"scope":space.id}))
    }));
    menu
}

fn state(put: &Put<'_>, on: bool) -> Value {
    switch(put, on, say!("停止"; "state"))
}

fn switch(put: &Put<'_>, on: bool, off: &str) -> Value {
    let pick = |label: &str, value: bool| {
        item(label)
            .checked(value == on)
            .act(put.act("enabled", value))
    };
    json!({
        "text":if on { say!("有効") } else { off },"tip":say!("状態"),
        "menu":[pick(say!("有効"), true), pick(off, false)]
    })
}

fn folders(ctx: &Ctx<'_>, scope: Option<&str>) -> Result<Vec<Value>> {
    if scope.is_some() {
        return Ok(Vec::new());
    }
    Ok(ctx.s.folder_skills()?.iter().map(folder).collect())
}

fn folder(one: &FolderSkill) -> Value {
    let words = |id: &str, text: &str, quiet: bool| json!({"id":id,"name":"","look":"words","value":text,"quiet":quiet});
    let r = &one.skill;
    let mut row = rule(r);
    row["fixed"] = json!(true);
    row["fields"] = [
        words("folder", &one.shown, true),
        words("description", &r.description, false),
        words("body", &r.body, false),
    ]
    .into_iter()
    .filter(|field| field["value"] != "")
    .collect();
    row
}

fn rule(r: &AiSkill) -> Value {
    let put = Put {
        kind: "rule",
        id: &r.id,
    };
    json!({
        "id":r.id,"name":r.shown_name(),"enabled":r.enabled,"tip":say!("スキルの名前"),
        "state":switch(&put, r.enabled, say!("無効")),
        "fields":[
            put.text("description", "", r.shown_description(), say!("使うとき")),
            put.area("body", "", &r.body, say!("指示"))
        ]
    })
}

fn lost(ctx: &Ctx<'_>, scope: Option<&str>) -> Result<Vec<Value>> {
    if scope.is_some() {
        return Ok(Vec::new());
    }
    Ok(ctx
        .s
        .missing_default_ai_skills()?
        .iter()
        .map(|r| json!({"name":tell(r.name),"act":{"act":"restore_rule","key":r.key}}))
        .collect())
}

fn when(put: &Put<'_>, rule: &Rule, next: Option<&str>) -> Value {
    let mut field = menu(
        "rule",
        say!("いつ"),
        "repeat",
        rule.label(),
        rule_menu(rule, Some(rule), false, &|rule| {
            put.act("rule", json!(rule))
        }),
    );
    field["note"] = json!(next.map(next_label));
    field
}

fn routine(ctx: &Ctx<'_>, r: &Routine) -> Result<Value> {
    let put = Put {
        kind: "routine",
        id: &r.id,
    };
    let bot = ctx.bots.iter().find(|b| b.id == r.bot_id);
    let name = bot.map_or("", |b| b.name.as_str());
    let mut picker = menu(
        "bot",
        "bot",
        "bot",
        name,
        ctx.bots
            .iter()
            .map(|b| {
                item(b.name.clone())
                    .checked(b.id == r.bot_id)
                    .act(put.act("bot", b.id.clone()))
            })
            .collect(),
    );
    picker["face"] = json!(bot.map(|b| ctx.bot_face(b)));
    let mut fields = vec![picker];
    if r.timed() {
        fields.push(when(&put, &r.rule, r.enabled.then_some(r.next_at.as_str())));
    }
    let watches = crate::plugins::watches(ctx.s)?;
    let title = watches
        .iter()
        .find(|(key, _)| *key == r.watch)
        .map(|(_, title)| title.clone());
    if !r.hook && (!watches.is_empty() || !r.watch.is_empty()) {
        let shown = title.clone().unwrap_or_else(|| match r.watch.is_empty() {
            true => say!("なし").into(),
            false => r.watch.clone(),
        });
        let none = item(say!("なし"))
            .checked(r.watch.is_empty())
            .act(put.act("watch", ""));
        let choices = watches.iter().map(|(key, title)| {
            item(title.clone())
                .checked(*key == r.watch)
                .act(put.act("watch", key.clone()))
        });
        let items = std::iter::once(none).chain(choices).collect();
        fields.push(menu("watch", say!("プラグイン"), "puzzle", shown, items));
    }
    let text = r
        .task
        .map_or_else(|| say!("なし").to_string(), TaskEventKind::label);
    let choices = [
        None,
        Some(TaskEventKind::Added),
        Some(TaskEventKind::Completed),
    ];
    fields.push(menu(
        "task",
        say!("タスク"),
        "list-todo",
        text,
        choices
            .into_iter()
            .map(|choice| {
                item(choice.map_or_else(|| say!("なし").to_string(), TaskEventKind::label))
                    .checked(choice == r.task)
                    .act(put.act("task", json!(choice)))
            })
            .collect(),
    ));
    if !r.hook && r.watch.is_empty() && r.task.is_none() {
        fields.push(put.text("repo", say!("リポジトリ"), &r.repo, "owner/name"));
        fields.push(put.text("branch", say!("ブランチ"), &r.branch, "main"));
    }
    let trigger = match title {
        Some(watch) => say!("{watch} の変化", watch),
        None => r.trigger_label(),
    };
    let mut states = [(say!("有効"), true), (say!("無効"), false)]
        .map(|(label, on)| item(label).checked(r.hook == on).act(put.act("hook", on)))
        .to_vec();
    let url = if r.hook {
        let config = malakt_core::mcp_config::config(ctx.s)?;
        let path = format!("/webhook/{}?key=", r.id);
        let url = malakt_core::mcp_config::reach_url(&config.host, config.port, &path);
        states.push(line());
        states.push(item(say!("URL をコピー")).go(json!({
            "go":"copy","text":url,"notice":say!("URL をコピーしました。")
        })));
        Some(url)
    } else {
        None
    };
    let mut hook = menu(
        "hook",
        "Webhook",
        "plug",
        if r.hook {
            say!("有効")
        } else {
            say!("無効")
        },
        states,
    );
    hook["note"] = json!(url);
    fields.push(hook);
    fields.push(put.area("prompt", say!("指示"), &r.prompt, say!("bot への指示")));
    if let Some(advice) = ctx.s.advice(r)? {
        let words = |id: &str, name: &str, text: &str, quiet: bool| json!({"id":id,"name":name,"look":"words","value":text,"quiet":quiet});
        fields.push(words(
            "advice-risk",
            say!("起こりうること"),
            &advice.risk,
            false,
        ));
        fields.push(words("advice-fix", say!("指示の案"), &advice.fix, true));
        let choices = [(say!("直す"), "take"), (say!("閉じる"), "close")]
            .map(|(label, value)| item(label).act(put.act("advice", value)))
            .to_vec();
        fields.push(menu("advice", "", "wrench", say!("提案"), choices));
    }
    Ok(json!({
        "id":r.id,"name":r.name,"enabled":r.enabled,"tip":say!("ルーティンの名前"),
        "note":say!("{name}・{rule}", name, rule = trigger),
        "bot":r.bot_id,"run":!r.prompt.trim().is_empty(),
        "state":state(&put, r.enabled),"fields":fields
    }))
}

fn offset(
    put: &Put<'_>,
    (id, name, icon): (&str, &str, &str),
    days: Option<i64>,
    time: Option<&str>,
    shown: Option<String>,
    none: &str,
) -> Value {
    let (days_key, time_key) = (format!("{id}_days"), format!("{id}_time"));
    let mut items = vec![
        item(none)
            .checked(days.is_none())
            .act(put.act(&days_key, Value::Null)),
        line(),
    ];
    items.extend(DUE_DAYS.map(|n| {
        item(due_days_label(n))
            .checked(days == Some(n))
            .act(put.act(&days_key, n))
    }));
    if days.is_some() {
        let mut hours = vec![item(say!("なし"))
            .checked(time.is_none())
            .act(put.act(&time_key, Value::Null))];
        hours.extend(DUE_HOURS.map(|hour| {
            let value = format!("{hour:02}:00");
            item(format!("{hour}:00"))
                .checked(time == Some(value.as_str()))
                .act(put.act(&time_key, value))
        }));
        items.push(line());
        items.push(item(say!("時刻")).menu(hours));
    }
    menu(id, name, icon, shown.unwrap_or_else(|| none.into()), items)
}

fn people(ctx: &Ctx<'_>, put: &Put<'_>, v: &Schedule, standard: &[Id]) -> Value {
    let names = |ids: &[Id]| {
        ids.iter()
            .filter_map(|id| ctx.people.iter().find(|p| p.id == *id))
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>()
            .join(say!("、"))
    };
    let chosen = names(&v.assignee_ids);
    let shown = if !chosen.is_empty() {
        chosen
    } else if standard.is_empty() {
        say!("なし").into()
    } else {
        say!("ワークスペースの設定（{value}）", value = names(standard))
    };
    let choices = ctx
        .people
        .iter()
        .filter(|p| {
            v.assignee_ids.contains(&p.id) || ctx.person_is_in(p, v.workspace_id.as_deref())
        })
        .map(|p| {
            item(p.name.clone())
                .checked(v.assignee_ids.contains(&p.id))
                .act(put.act("person", p.id.clone()))
        })
        .collect();
    let roles = v
        .assignee_ids
        .iter()
        .filter_map(|id| ctx.people.iter().find(|p| p.id == *id))
        .map(|p| {
            let mine = v.roles_of(&p.id).unwrap_or_default();
            let items: Vec<Entry> = Role::ALL
                .iter()
                .map(|role| {
                    item(say!(
                        "{code}（{role}）",
                        code = role.code(),
                        role = role.label()
                    ))
                    .checked(mine.contains(*role))
                    .act(put.act("role", json!({"person":p.id,"role":role.code()})))
                })
                .collect();
            let code = mine
                .iter()
                .map(Role::code)
                .collect::<Vec<_>>()
                .join(say!("・"));
            json!({"name":p.name,"text":code,"menu":items})
        })
        .collect::<Vec<_>>();
    let mut field = menu("people", say!("担当"), "user", shown, choices);
    field["roles"] = json!(roles);
    field
}

fn schedule(ctx: &Ctx<'_>, v: &Schedule) -> Result<Value> {
    let put = Put {
        kind: "schedule",
        id: &v.id,
    };
    let t = &v.task;
    let place = v.workspace_id.as_deref();
    let standard = ctx.s.draft_for(place, "")?;
    let mut fields = vec![
        when(&put, &v.rule, v.enabled.then_some(v.next_at.as_str())),
        put.add(
            "urls",
            "URL",
            "urls",
            t.urls
                .iter()
                .map(|url| {
                    let shown = malakt_ai::link::shown(url);
                    json!({"id":url,"text":shown.label,"icon":shown.icon})
                })
                .collect(),
            say!("URL を追加"),
        ),
    ];
    let mut status = menu(
        "status",
        say!("状態"),
        "circle",
        t.status.label(),
        Status::ALL
            .iter()
            .map(|s| {
                item(s.label())
                    .checked(t.status == *s)
                    .act(put.act("status", json!(s)))
            })
            .collect(),
    );
    status["icon"] = status_look(t.status)["icon"].clone();
    fields.push(status);
    let inherited = say!(
        "ワークスペースの設定（{value}）",
        value = Priority::of(standard.priority).label()
    );
    let mut priorities = vec![
        item(inherited.clone())
            .checked(t.priority.is_none())
            .act(put.act("priority", Value::Null)),
        line(),
    ];
    priorities.extend(PRIORITIES.map(|p| {
        item(p.label())
            .checked(t.priority.map(Priority::of) == Some(p))
            .act(put.act("priority", p.value()))
    }));
    fields.push(menu(
        "priority",
        say!("優先度"),
        "signal-high",
        t.priority
            .map_or(inherited, |p| Priority::of(p).label().into()),
        priorities,
    ));
    fields.push(people(ctx, &put, v, &standard.assignee_ids));
    fields.push(offset(
        &put,
        ("start", say!("開始日"), "calendar-arrow-up"),
        t.start_days,
        t.start_time.as_deref(),
        v.start_label(),
        say!("なし"),
    ));
    fields.push(offset(
        &put,
        ("due", say!("期限"), "calendar"),
        v.due_days,
        v.due_time.as_deref(),
        v.due_label(),
        if standard.due.is_some() {
            say!("ワークスペースの設定")
        } else {
            say!("なし")
        },
    ));
    if v.due_days.is_some() || standard.due.is_some() {
        let timed = match v.due_days {
            Some(_) => v.due_time.is_some(),
            None => standard.due.as_deref().and_then(time_of).is_some(),
        };
        let own = TaskAlerts {
            timed: t.alerts_timed.clone(),
            date: t.alerts_date.clone(),
            ..TaskAlerts::default()
        };
        let alerts = Alerts::of(timed, own, ctx.s.due_alert_standard()?);
        fields.push(menu(
            "alert",
            say!("通知"),
            "bell",
            alerts.shown(),
            alert_menu(&alerts, &|value| {
                put.act("alert", json!({"timed":timed,"value":value}))
            }),
        ));
    }
    fields.push(menu(
        "percent",
        say!("進捗"),
        "gauge",
        format!("{}%", t.percent),
        PERCENTS
            .iter()
            .map(|n| {
                item(format!("{n}%"))
                    .checked(t.percent == *n)
                    .act(put.act("percent", *n))
            })
            .collect(),
    ));
    fields.push(put.text(
        "estimate",
        say!("予想工数"),
        &t.estimate.map(|e| e.label()).unwrap_or_default(),
        say!("1日3時間、90分、1.5h"),
    ));
    let inherited = place
        .and_then(|w| timing::workspace_basis(&ctx.workspaces, w))
        .unwrap_or(ctx.standard);
    let from = match place {
        Some(_) => say!("ワークスペースの設定"),
        None => say!("標準"),
    };
    let basis_of = |value: String| match place {
        Some(_) => say!("ワークスペースの設定（{value}）", value),
        None => say!("標準（{value}）", value),
    };
    fields.push(menu(
        "basis",
        say!("所要時間"),
        "timer",
        t.time_basis
            .map_or_else(|| basis_of(inherited.label()), |b| b.label()),
        menus::basis(t.time_basis, inherited, from, &|value| {
            put.act("basis", json!(value))
        }),
    ));
    let mut labels = put.add(
        "labels",
        say!("ラベル"),
        "tags",
        t.categories
            .iter()
            .flatten()
            .map(|c| json!({"id":c,"text":c}))
            .collect(),
        say!("ラベルを追加"),
    );
    match &t.categories {
        None => {
            let standard = match standard.categories.is_empty() {
                true => say!("なし").into(),
                false => standard.categories.join(say!("、")),
            };
            labels["note"] = json!(say!("ワークスペースの設定（{value}）", value = standard));
        }
        Some(_) => {
            labels["reset"] = json!({
                "name":say!("ワークスペースの設定に戻す"),"act":put.act("labels", Value::Null)
            });
        }
    }
    fields.push(labels);
    fields.push(parent(ctx, &put, v)?);
    if let Some(home) = place {
        fields.push(links(ctx, &put, v, home)?);
    }
    fields.push(put.area(
        "description",
        say!("説明"),
        t.description.as_deref().unwrap_or_default(),
        say!("ワークスペースの設定"),
    ));
    fields.push(
        put.add(
            "subtasks",
            say!("サブタスク"),
            "rows",
            t.subtasks
                .iter()
                .map(|title| json!({"id":title,"text":title}))
                .collect(),
            say!("サブタスクを追加"),
        ),
    );
    let files = ctx.s.schedule_files(&v.id)?;
    fields.push(json!({
        "id":"files","name":say!("添付"),"look":"files","schedule":v.id,
        "rows":files.iter().map(|f| {
            json!({"id":f.id,"text":f.name,"size":view::format_bytes(f.size)})
        }).collect::<Vec<_>>()
    }));
    fields.push(put.area("ai", say!("AI への指示"), &v.ai, say!("AI への指示")));
    Ok(json!({
        "id":v.id,"name":v.title,"enabled":v.enabled,"tip":say!("定時タスクのタイトル"),
        "note":v.rule.label(),"state":state(&put, v.enabled),"fields":fields
    }))
}

fn parent(ctx: &Ctx<'_>, put: &Put<'_>, v: &Schedule) -> Result<Value> {
    let current = v.task.parent_id.as_deref();
    let scope = v
        .workspace_id
        .as_deref()
        .map_or(Scope::Unfiled, Scope::Workspace);
    let open = TaskFilter {
        open_only: true,
        ..TaskFilter::default()
    };
    let mut items = vec![item(say!("なし"))
        .checked(current.is_none())
        .act(put.act("parent", Value::Null))];
    let tasks = ctx.s.tasks(scope, &open)?;
    if !tasks.is_empty() {
        items.push(line());
    }
    items.extend(tasks.iter().take(MAX_PARENTS).map(|t| {
        item(t.title.clone())
            .checked(current == Some(t.id.as_str()))
            .act(put.act("parent", t.id.clone()))
    }));
    let shown = match current {
        None => say!("なし").into(),
        Some(id) => ctx
            .s
            .task(id)
            .map_or_else(|_| say!("（消したタスク）").into(), |t| t.title),
    };
    Ok(menu("parent", say!("親タスク"), "list-tree", shown, items))
}

fn links(ctx: &Ctx<'_>, put: &Put<'_>, v: &Schedule, home: &str) -> Result<Value> {
    let standard = ctx.s.task_defaults(home)?.link_workspace_ids;
    let names = |ids: &[Id]| {
        let list: Vec<&str> = ids
            .iter()
            .filter_map(|id| ctx.space(id))
            .map(|w| w.name.as_str())
            .collect();
        match list.is_empty() {
            true => say!("なし").to_owned(),
            false => list.join(say!("、")),
        }
    };
    let own = v.task.linked_workspace_ids.as_ref();
    let inherited = say!("ワークスペースの設定（{value}）", value = names(&standard));
    let mut items = vec![
        item(inherited.clone())
            .checked(own.is_none())
            .act(put.act("links", Value::Null)),
        line(),
    ];
    let current = own.unwrap_or(&standard);
    items.extend(
        tree(ctx)
            .into_iter()
            .filter(|(space, _)| space.id != home)
            .map(|(space, depth)| {
                item(format!("{}{}", WIDE_SPACE.repeat(depth), space.name))
                    .checked(current.contains(&space.id))
                    .act(put.act("link", space.id.clone()))
            }),
    );
    let shown = own.map_or(inherited, |ids| names(ids));
    Ok(menu("links", say!("同期先"), "folders", shown, items))
}

fn caught_rules(ctx: &Ctx<'_>) -> Result<Vec<Value>> {
    Ok(ctx
        .s
        .catch_rules()?
        .iter()
        .map(|r| {
            let put = Put {
                kind: "catch",
                id: &r.id,
            };
            let note = match r.app.trim() {
                "" => say!("すべての通知元"),
                app => app,
            };
            json!({
                "id":r.id,"name":r.name,"enabled":r.enabled,"tip":say!("ルールの名前"),"note":note,
                "state":state(&put, r.enabled),
                "fields":[
                    put.text("app", say!("通知元"), &r.app, say!("すべて")),
                    put.text("text", say!("一致"), &r.text, say!("すべて")),
                    put.text("skip", say!("除外"), &r.skip, say!("なし")),
                    put.area("prompt", say!("指示"), &r.prompt, tell(malakt_core::catch::DEFAULT_PROMPT))
                ]
            })
        })
        .collect())
}

pub fn caught(ctx: &Ctx<'_>) -> Result<Value> {
    let row = |id: &str, at: i64, caught: &Caught| {
        json!({
            "id":id,"app":caught.app,"title":caught.title,"body":caught.body,
            "at":at,"time":view::format_datetime(at)
        })
    };
    let mut rows: Vec<Value> = Vec::new();
    for job in ctx.s.catch_jobs()? {
        let mut row = row(&job.id, job.created_at, &job.caught);
        row["held"] = json!(true);
        row["rule"] = json!(job.rule);
        row["failed"] = json!(job.failed);
        rows.push(row);
    }
    for one in malakt_core::catch::missed::missed(ctx.s) {
        let mut row = row(&one.id, one.at, &one.caught);
        row["rule"] = json!(ctx.s.catch_match(&one.caught)?.map(|rule| rule.name));
        rows.push(row);
    }
    rows.sort_by_key(|row| std::cmp::Reverse(row["at"].as_i64()));
    Ok(json!({"rows":rows}))
}
