use anyhow::Result;
use malakt_core::{text::split_list, timing, view, DueRule, Id, Store, TaskDefaults};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::{person_face, space_look, Ctx};

pub fn space(ctx: &Ctx<'_>, id: &str) -> Result<Value> {
    let space = ctx.s.workspace(id)?;
    let defaults = ctx.s.task_defaults(id)?;
    let people: Vec<Value> = ctx
        .people
        .iter()
        .filter(|p| defaults.assignee_ids.contains(&p.id) || ctx.person_is_in(p, Some(id)))
        .map(|p| {
            let mut face = person_face(&p.name);
            face["id"] = json!(p.id);
            face["on"] = json!(defaults.assignee_ids.contains(&p.id));
            face
        })
        .collect();
    let links: Vec<Value> = ctx
        .workspaces
        .iter()
        .filter(|w| w.id != id)
        .map(|w| {
            let mut look = space_look(w);
            look["on"] = json!(defaults.link_workspace_ids.contains(&w.id));
            look
        })
        .collect();
    let (kind, days, date) = match &defaults.due {
        DueRule::None => ("none", String::new(), ""),
        DueRule::Relative { days } => ("relative", days.to_string(), ""),
        DueRule::Fixed { date } => ("fixed", String::new(), date.as_str()),
    };
    let rules = ctx.s.ai_rules(Some(id))?;
    let routines = ctx.s.routines(Some(id))?;
    let schedules = ctx.s.schedules(Some(id))?;
    let on = |count: usize, all: usize, verb: &str| view::enabled_summary(all, count, verb);
    Ok(json!({
        "id":id,"name":space.name,"date":space.date,
        "before":Shown{date:space.date.clone(),defaults:defaults.clone()},
        "people":people,"links":links,
        "due":{"kind":kind,"days":days,"date":date,"time":defaults.due_time},
        "dues":[
            {"value":"none","name":"なし"},{"value":"relative","name":"基準日からの日数"},
            {"value":"fixed","name":"日付を指定"}
        ],
        "priority":defaults.priority,
        "priorities":[
            {"value":null,"name":"指定しない"},{"value":1,"name":"高"},
            {"value":5,"name":"中"},{"value":9,"name":"低"}
        ],
        "labels":defaults.categories.join("、"),"description":defaults.description,
        "rules":on(rules.iter().filter(|r| r.enabled).count(), rules.len(), "使う"),
        "routines":on(routines.iter().filter(|r| r.enabled).count(), routines.len(), "動かす"),
        "schedules":on(schedules.iter().filter(|r| r.enabled).count(), schedules.len(), "動かす"),
        "basis":timing::workspace_basis(&ctx.workspaces, id).unwrap_or(ctx.standard).label()
    }))
}

#[derive(Serialize, Deserialize)]
struct Shown {
    date: Option<String>,
    defaults: TaskDefaults,
}

fn chosen<T: PartialEq>(new: &mut T, before: &T, now: T) {
    if new == before {
        *new = now;
    }
}

fn picked(new: &mut Vec<Id>, before: &[Id], now: Vec<Id>) {
    if new.len() == before.len() && new.iter().all(|id| before.contains(id)) {
        *new = now;
    }
}

#[derive(Deserialize)]
pub struct Saved {
    id: Id,
    date: String,
    people: Vec<Id>,
    links: Vec<Id>,
    due: String,
    days: String,
    fixed: String,
    time: String,
    priority: Option<u8>,
    labels: String,
    description: String,
    before: Shown,
}

impl Saved {
    pub fn save(self, s: &mut Store) -> malakt_core::Result<()> {
        let mut defaults = TaskDefaults {
            workspace_id: self.id.clone(),
            assignee_ids: self.people,
            due: match self.due.as_str() {
                "relative" => DueRule::Relative {
                    days: malakt_core::defaults::days(&self.days)?,
                },
                "fixed" => DueRule::Fixed { date: self.fixed },
                _ => DueRule::None,
            },
            due_time: self.time,
            priority: self.priority,
            categories: split_list(&self.labels),
            description: self.description,
            link_workspace_ids: self.links,
        };
        malakt_core::defaults::clean(&defaults)?;
        let now = s.task_defaults(&self.id)?;
        let Shown {
            date,
            defaults: old,
        } = self.before;
        picked(
            &mut defaults.assignee_ids,
            &old.assignee_ids,
            now.assignee_ids,
        );
        picked(
            &mut defaults.link_workspace_ids,
            &old.link_workspace_ids,
            now.link_workspace_ids,
        );
        chosen(&mut defaults.due, &old.due, now.due);
        chosen(&mut defaults.due_time, &old.due_time, now.due_time);
        chosen(&mut defaults.priority, &old.priority, now.priority);
        chosen(&mut defaults.categories, &old.categories, now.categories);
        chosen(&mut defaults.description, &old.description, now.description);
        if self.date != date.unwrap_or_default() {
            s.set_workspace_date(&self.id, Some(&self.date))?;
        }
        s.set_task_defaults(&defaults)?;
        Ok(())
    }
}

pub fn tickets(ctx: &Ctx<'_>, id: &str) -> Result<Value> {
    let task = ctx.s.task(id)?;
    let me = ctx.people.iter().find(|p| p.is_self);
    let mut who = vec![match me {
        Some(me) => json!({"id":me.id,"name":format!("{}（自分）", me.name)}),
        None => json!({"id":null,"name":"自分"}),
    }];
    who.extend(
        ctx.people
            .iter()
            .filter(|p| !p.is_self && task.roles_of(&p.id).is_some())
            .map(|p| json!({"id":p.id,"name":p.name})),
    );
    Ok(json!({"who":who,"active":ctx.s.active_ticket_count(id)?}))
}
