use anyhow::Result;
use malakt_core::{
    alert,
    bots::AiBot,
    face::Owner,
    repeat,
    repeat::{every_label, Rule, Unit, HOURS, WEEKDAYS, WORKDAYS},
    time_of,
    timing::{self, Basis, EndBasis, StartBasis},
    view::Priority,
    Id, Status, Task, Workspace,
};
use malakt_words::{mark, say, tell};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::Ctx;

const READ_PR: &str = mark!("PR の時刻を読み直す");

pub const PRIORITIES: [Priority; 4] =
    [Priority::High, Priority::Mid, Priority::Low, Priority::None];

#[derive(Debug, Clone, Default, Serialize)]
pub struct Entry {
    #[serde(skip_serializing_if = "String::is_empty")]
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    checked: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    act: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    go: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    set: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    menu: Option<Vec<Entry>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<&'static str>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    danger: bool,
}

pub fn item(name: impl Into<String>) -> Entry {
    Entry {
        name: name.into(),
        ..Entry::default()
    }
}

fn delete() -> Entry {
    Entry {
        danger: true,
        ..item(say!("削除"))
    }
}

pub fn line() -> Entry {
    Entry {
        kind: Some("line"),
        ..Entry::default()
    }
}

pub fn heading(name: &str) -> Entry {
    Entry {
        kind: Some("heading"),
        ..item(name)
    }
}

impl Entry {
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = Some(checked);
        self
    }

    pub fn act(mut self, act: Value) -> Self {
        self.act = Some(act);
        self
    }

    pub fn go(mut self, go: Value) -> Self {
        self.go = Some(go);
        self
    }

    pub fn set(mut self, set: Value) -> Self {
        self.set = Some(set);
        self
    }

    pub fn menu(mut self, menu: Vec<Entry>) -> Self {
        self.menu = Some(menu);
        self
    }
}

#[derive(Deserialize)]
#[serde(tag = "of", rename_all = "snake_case")]
pub enum Of {
    Status {
        id: Id,
    },
    Priority {
        id: Id,
    },
    People {
        id: Id,
    },
    Task {
        id: Id,
        #[serde(default)]
        among: Vec<Id>,
    },
    Sheet {
        id: Id,
    },
    Workspace {
        id: Id,
    },
    Bot {
        id: Id,
    },
    Bots {
        current: Id,
    },
    Alerts {
        id: Id,
    },
    Repeat {
        id: Id,
    },
    TaskBasis {
        id: Id,
    },
    WorkspaceBasis {
        id: Id,
    },
    StandardBasis,
    Clock {
        owner: Owner,
    },
    OtherPeople {
        id: Id,
    },
}

impl Of {
    pub fn task(&self) -> Option<&str> {
        match self {
            Of::Task { id, .. } | Of::Sheet { id } => Some(id),
            _ => None,
        }
    }
}

pub fn menu(ctx: &Ctx<'_>, of: Of) -> Result<Vec<Entry>> {
    let task = |id: &str| ctx.s.task(id);
    Ok(match of {
        Of::Status { id } => status(&id, task(&id)?.status),
        Of::Priority { id } => priority(&id, task(&id)?.priority),
        Of::People { id } => people(ctx, &task(&id)?),
        Of::Task { id, among } => {
            let task = task(&id)?;
            let mut menu = task_items(&task);
            menu.splice(2..2, moves(ctx, &task, &among)?);
            menu
        }
        Of::Sheet { id } => {
            let mut menu = task_items(&task(&id)?);
            menu[0] = line();
            menu
        }
        Of::Workspace { id } => workspace(&ctx.s.workspace(&id)?),
        Of::Bot { id } => bot(&ctx.s.ai_bot(&id)?, ctx),
        Of::Bots { current } => bots(ctx, &current),
        Of::Alerts { id } => alerts(ctx, &task(&id)?)?,
        Of::Repeat { id } => repeats(ctx, &task(&id)?)?,
        Of::TaskBasis { id } => {
            let task = task(&id)?;
            let standard = task
                .workspace_id
                .as_deref()
                .and_then(|w| timing::workspace_basis(&ctx.workspaces, w))
                .unwrap_or(ctx.standard);
            let mut menu = basis(
                task.time_basis,
                standard,
                say!("標準に合わせる"),
                &|value| json!({"act":"task_basis","id":id,"value":value}),
            );
            if task.time_basis.unwrap_or(standard).uses_pr() {
                menu.push(line());
                menu.push(item(tell(READ_PR)).go(json!({"go":"read_pr","id":id})));
            }
            menu
        }
        Of::WorkspaceBasis { id } => space_basis(ctx, &ctx.s.workspace(&id)?),
        Of::StandardBasis => basis(
            Some(ctx.standard),
            ctx.standard,
            "",
            &|value| json!({"act":"standard_basis","value":value}),
        ),
        Of::Clock { owner } => crate::studio::menu(ctx.s, owner)?,
        Of::OtherPeople { id } => other_people(ctx, &task(&id)?),
    })
}

fn status(id: &str, current: Status) -> Vec<Entry> {
    let mut menu: Vec<Entry> = Status::ALL
        .iter()
        .map(|s| {
            item(s.label())
                .checked(*s == current)
                .act(json!({"act":"status","id":id,"status":s}))
        })
        .collect();
    menu.push(line());
    menu.push(item(say!("コメントを付けて変更…")).go(json!({"go":"status","id":id})));
    menu
}

fn priority(id: &str, current: u8) -> Vec<Entry> {
    PRIORITIES
        .iter()
        .map(|p| {
            item(p.label())
                .checked(*p == Priority::of(current))
                .act(json!({"act":"priority","id":id,"value":p.value()}))
        })
        .collect()
}

fn people(ctx: &Ctx<'_>, task: &Task) -> Vec<Entry> {
    ctx.people
        .iter()
        .filter(|p| {
            task.assignee_ids.contains(&p.id) || ctx.person_is_in(p, task.workspace_id.as_deref())
        })
        .map(|p| {
            item(p.name.clone())
                .checked(task.assignee_ids.contains(&p.id))
                .act(json!({"act":"person","id":task.id,"person":p.id}))
        })
        .collect()
}

fn other_people(ctx: &Ctx<'_>, task: &Task) -> Vec<Entry> {
    let workspace = task.workspace_id.as_deref();
    let mut menu: Vec<Entry> = ctx
        .people
        .iter()
        .filter(|p| !task.assignee_ids.contains(&p.id) && !ctx.person_is_in(p, workspace))
        .map(|p| {
            item(p.name.clone()).act(json!({
                "act":"register_person","id":task.id,"person":p.id
            }))
        })
        .collect();
    if !menu.is_empty() {
        menu.push(line());
    }
    menu.push(item(say!("新規担当として登録")).act(json!({"act":"new_person","id":task.id})));
    menu
}

fn task_items(task: &Task) -> Vec<Entry> {
    vec![
        item(say!("開く")).go(json!({"go":"task","id":task.id})),
        item(say!("状態を変更")).menu(status(&task.id, task.status)),
        line(),
        item(say!("コピー")).go(json!({
            "go":"copy","text":malakt_core::tasklink::url(&task.id),"notice":say!("リンクをコピーしました。")
        })),
        item(say!("複製")).act(json!({"act":"duplicate","ids":[task.id]})),
        item(say!("貼り付け")).go(json!({"go":"paste_tasks"})),
        line(),
        delete().go(json!({
            "go":"delete_tasks","ids":[task.id],"shared":!task.linked_workspace_ids.is_empty()
        })),
    ]
}

pub fn task_commands(menu: &mut Vec<Entry>, id: &str, commands: Vec<(String, String, String)>) {
    if commands.is_empty() {
        return;
    }
    let mut added = vec![line()];
    added.extend(commands.into_iter().map(|(plugin, command, title)| {
        item(title).go(json!({"go":"plugin","plugin":plugin,"command":command,"id":id}))
    }));
    let at = menu.len().saturating_sub(2);
    menu.splice(at..at, added);
}

fn moves(ctx: &Ctx<'_>, task: &Task, among: &[Id]) -> Result<Vec<Entry>> {
    let Some(at) = among.iter().position(|id| *id == task.id) else {
        return Ok(Vec::new());
    };
    let mut beside = Vec::new();
    for (place, id) in among.iter().enumerate() {
        let other = ctx.s.task(id)?;
        if other.parent_id == task.parent_id && other.workspace_id == task.workspace_id {
            beside.push(place);
        }
    }
    let up = beside.iter().rev().find(|place| **place < at);
    let down = beside.iter().find(|place| **place > at);
    let to = |name: &str, place: Option<&usize>| {
        place.map(|place| {
            let mut ids = among.to_vec();
            ids.swap(at, *place);
            item(name).act(json!({"act":"task_order","ids":ids}))
        })
    };
    let mut out: Vec<Entry> = [to(say!("上へ移動"), up), to(say!("下へ移動"), down)]
        .into_iter()
        .flatten()
        .collect();
    if !out.is_empty() {
        out.insert(0, line());
    }
    Ok(out)
}

fn workspace(space: &Workspace) -> Vec<Entry> {
    let id = &space.id;
    vec![
        item(say!("アイコンを変更")).go(json!({"go":"workspace_icon","id":id})),
        item(say!("名前を変更")).go(json!({"go":"rename_workspace","id":id})),
        item(say!("サブワークスペースを追加")).act(json!({"act":"new_workspace","parent":id})),
        item(say!("移動")).go(json!({"go":"move_workspace","id":id})),
        item(say!("設定")).go(json!({"go":"workspace_settings","id":id})),
        item(say!("スキル")).go(json!({"go":"rules","workspace":id})),
        item(say!("ルーティン")).go(json!({"go":"routines","workspace":id})),
        item(say!("定時タスク")).go(json!({"go":"schedules","workspace":id})),
        line(),
        item(say!("AI bot に添える")).go(json!({"go":"carry","text":malakt_core::wslink::url(id)})),
        item(say!("コピー")).go(json!({
            "go":"copy","text":malakt_core::wslink::url(id),"notice":say!("リンクをコピーしました。")
        })),
        line(),
        delete().go(json!({"go":"delete_workspace","id":id})),
    ]
}

fn bot(bot: &AiBot, ctx: &Ctx<'_>) -> Vec<Entry> {
    let id = &bot.id;
    let mut menu = vec![
        item(say!("ペインで開く")).go(json!({"go":"bot","id":id})),
        item(say!("名前を変更")).go(json!({"go":"rename_bot","id":id})),
        item(say!("設定")).go(json!({"go":"bot_settings","id":id})),
        item(say!("メイン"))
            .checked(*id == ctx.main)
            .act(json!({"act":"main_bot","id":id})),
    ];
    if ctx.bots.len() > 1 {
        menu.push(line());
        menu.push(delete().act(json!({"act":"delete_bot","id":id})));
    }
    menu
}

fn bots(ctx: &Ctx<'_>, current: &str) -> Vec<Entry> {
    let mut menu: Vec<Entry> = ctx
        .bots
        .iter()
        .map(|b| {
            let mut entry = item(b.name.clone())
                .checked(b.id == current)
                .go(json!({"go":"bot","id":b.id,"here":true}));
            entry.kind = (b.id == ctx.main).then_some("main");
            entry
        })
        .collect();
    menu.push(line());
    menu.push(item(say!("bot を追加")).act(json!({"act":"new_bot"})));
    menu.push(item(say!("bot を編集")).go(json!({"go":"bot_settings","id":current})));
    menu
}

fn alerts(ctx: &Ctx<'_>, task: &Task) -> Result<Vec<Entry>> {
    let Some(kind) = alert_kind(ctx, task)? else {
        return Ok(Vec::new());
    };
    Ok(alert_menu(
        &kind,
        &|value| json!({"act":"alert","id":task.id,"timed":kind.timed,"value":value}),
    ))
}

pub fn alert_menu(kind: &Alerts, act: &dyn Fn(Option<u32>) -> Value) -> Vec<Entry> {
    let mut menu = vec![
        item(say!(
            "標準に合わせる（{when}）",
            when = alert::summary(&kind.standard, kind.label)
        ))
        .checked(kind.own.is_none())
        .act(act(None)),
        line(),
    ];
    let chosen = kind.own.as_ref().unwrap_or(&kind.standard);
    menu.extend(kind.choices.iter().map(|value| {
        item((kind.label)(*value))
            .checked(chosen.contains(value))
            .act(act(Some(*value)))
    }));
    menu
}

pub struct Alerts {
    pub timed: bool,
    choices: &'static [u32],
    label: fn(u32) -> String,
    own: Option<Vec<u32>>,
    standard: Vec<u32>,
}

impl Alerts {
    pub fn of(timed: bool, own: alert::TaskAlerts, standard: alert::Standard) -> Self {
        if timed {
            Alerts {
                timed,
                choices: &alert::TIMED_CHOICES,
                label: alert::timed_label,
                own: own.timed,
                standard: standard.timed,
            }
        } else {
            Alerts {
                timed,
                choices: &alert::DATE_CHOICES,
                label: alert::date_label,
                own: own.date,
                standard: standard.date,
            }
        }
    }

    pub fn shown(&self) -> String {
        match &self.own {
            Some(values) => alert::summary(values, self.label),
            None => say!(
                "標準（{when}）",
                when = alert::summary(&self.standard, self.label)
            ),
        }
    }
}

pub fn alert_kind(ctx: &Ctx<'_>, task: &Task) -> Result<Option<Alerts>> {
    let Some(due) = &task.due else {
        return Ok(None);
    };
    Ok(Some(Alerts::of(
        time_of(due).is_some(),
        ctx.s.task_alerts(&task.id)?,
        ctx.s.due_alert_standard()?,
    )))
}

fn repeats(ctx: &Ctx<'_>, task: &Task) -> Result<Vec<Entry>> {
    let current = ctx.s.repeat(&task.id)?.map(|r| r.rule);
    let base = match &current {
        Some(rule) => rule.clone(),
        None => Rule::daily(&repeat::anchor(task, &ctx.now)),
    };
    Ok(rule_menu(
        &base,
        current.as_ref(),
        true,
        &|rule| json!({"act":"repeat","id":task.id,"rule":rule}),
    ))
}

pub fn rule_menu(
    base: &Rule,
    current: Option<&Rule>,
    none: bool,
    pick: &dyn Fn(Option<&Rule>) -> Value,
) -> Vec<Entry> {
    let mut menu = Vec::new();
    if none {
        menu.push(
            item(say!("なし"))
                .checked(current.is_none())
                .act(pick(None)),
        );
        menu.push(line());
    }
    let presets = [
        Rule::daily(&base.from),
        Rule::workdays(&base.from),
        Rule::weekly(&base.from),
        Rule::monthly(&base.from),
        Rule::yearly(&base.from),
    ];
    menu.extend(presets.into_iter().map(|preset| {
        let checked = current.is_some_and(|c| {
            c.unit == preset.unit && c.every == 1 && c.weekdays == preset.weekdays
        });
        let label = preset.label();
        let rule = Rule {
            time: base.time.clone(),
            ..preset
        };
        item(label).checked(checked).act(pick(Some(&rule)))
    }));
    let Some(current) = current else {
        return menu;
    };
    let with = |label: String, checked: bool, rule: Rule| {
        item(label).checked(checked).act(pick(Some(&rule)))
    };
    menu.push(line());
    menu.push(
        item(say!("間隔")).menu(
            current
                .unit
                .choices()
                .iter()
                .map(|every| {
                    with(
                        every_label(current.unit, *every),
                        current.every == *every,
                        Rule {
                            every: *every,
                            ..current.clone()
                        },
                    )
                })
                .collect(),
        ),
    );
    if current.unit == Unit::Week {
        let mut days: Vec<Entry> = WEEKDAYS
            .iter()
            .enumerate()
            .map(|(day, name)| {
                let day = day as u8;
                let on = current.weekdays.contains(&day);
                let mut weekdays = current.weekdays.clone();
                if on {
                    weekdays.retain(|d| *d != day);
                } else {
                    weekdays.push(day);
                }
                if weekdays.is_empty() {
                    return item(say!("{day}曜", day = tell(name))).checked(true);
                }
                let rule = Rule {
                    weekdays,
                    ..current.clone()
                };
                with(say!("{day}曜", day = tell(name)), on, rule)
            })
            .collect();
        days.push(line());
        days.push(with(
            say!("平日").into(),
            current.weekdays == WORKDAYS,
            Rule {
                weekdays: WORKDAYS.to_vec(),
                ..current.clone()
            },
        ));
        menu.push(item(say!("曜日")).menu(days));
    }
    let hours = HOURS
        .iter()
        .map(|hour| {
            let time = format!("{hour:02}:00");
            let on = current.time.as_deref().unwrap_or("00:00") == time;
            let rule = Rule {
                time: (*hour != 0).then_some(time),
                ..current.clone()
            };
            with(format!("{hour}:00"), on, rule)
        })
        .collect();
    menu.push(item(say!("時刻")).menu(hours));
    menu
}

fn space_basis(ctx: &Ctx<'_>, space: &Workspace) -> Vec<Entry> {
    let parent = space
        .parent_id
        .as_deref()
        .and_then(|id| timing::workspace_basis(&ctx.workspaces, id));
    let reset = if parent.is_some() {
        say!("親のワークスペースに合わせる")
    } else {
        say!("標準に合わせる")
    };
    basis(
        space.time_basis,
        parent.unwrap_or(ctx.standard),
        reset,
        &|value| json!({"act":"workspace_basis","id":space.id,"value":value}),
    )
}

pub fn basis(
    current: Option<Basis>,
    standard: Basis,
    reset: &str,
    act: &dyn Fn(Option<String>) -> Value,
) -> Vec<Entry> {
    let mut menu = Vec::new();
    if !reset.is_empty() {
        menu.push(
            item(say!("{reset}（{basis}）", reset, basis = standard.label()))
                .checked(current.is_none())
                .act(act(None)),
        );
        menu.push(line());
    }
    let shown = current.unwrap_or(standard);
    let pick = |label: &str, on: bool, next: Basis| {
        item(label)
            .checked(current.is_some() && on)
            .act(act(Some(next.code())))
    };
    menu.push(heading(say!("開始")));
    menu.extend(StartBasis::ALL.map(|start| {
        pick(
            start.label(),
            shown.start == start,
            Basis::new(start, shown.end),
        )
    }));
    menu.push(line());
    menu.push(heading(say!("完了")));
    menu.extend(
        EndBasis::ALL.map(|end| pick(end.label(), shown.end == end, Basis::new(shown.start, end))),
    );
    menu
}
