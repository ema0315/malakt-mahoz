use anyhow::Result;
use malakt_ai::tools::{expand_dir, workspace_dir_key};
use malakt_core::{
    act::{Act, Done},
    defaults::WorkspaceSettings,
    text::split_list,
    timing, view, DueRule, Error, Id, Store, TaskDefaults,
};
use malakt_words::say;
use serde::Deserialize;
use serde_json::{json, Value};

use super::{person_face, space_look, Ctx};
use crate::native;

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
    let rules = ctx.s.ai_skills(Some(id))?;
    let routines = ctx.s.routines(Some(id))?;
    let schedules = ctx.s.schedules(Some(id))?;
    let folder = match native::on_desktop() {
        true => ctx.s.setting(&workspace_dir_key(id))?.unwrap_or_default(),
        false => String::new(),
    };
    let on = |count: usize, all: usize, verb: &str| view::enabled_summary(all, count, verb);
    Ok(json!({
        "terminal":native::on_desktop(),"folder":folder,
        "id":id,"name":space.name,"date":space.date,
        "before":WorkspaceSettings{date:space.date.clone(),defaults:defaults.clone()},
        "people":people,"links":links,
        "due":{"kind":kind,"days":days,"date":date,"time":defaults.due_time},
        "dues":[
            {"value":"none","name":say!("なし")},{"value":"relative","name":say!("基準日からの日数")},
            {"value":"fixed","name":say!("日付を指定")}
        ],
        "priority":defaults.priority,
        "priorities":[
            {"value":null,"name":say!("指定しない")},{"value":1,"name":say!("高")},
            {"value":5,"name":say!("中")},{"value":9,"name":say!("低")}
        ],
        "labels":defaults.categories.join(say!("、")),"description":defaults.description,
        "rules":on(rules.iter().filter(|r| r.enabled).count(), rules.len(), say!("使う"; "count")),
        "routines":on(routines.iter().filter(|r| r.enabled).count(), routines.len(), say!("動かす"; "count")),
        "schedules":on(schedules.iter().filter(|r| r.enabled).count(), schedules.len(), say!("動かす"; "count")),
        "basis":timing::workspace_basis(&ctx.workspaces, id).unwrap_or(ctx.standard).label()
    }))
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
    before: WorkspaceSettings,
    #[serde(default)]
    folder: Option<String>,
}

impl Saved {
    pub fn save(self, s: &mut Store) -> malakt_core::Result<Done> {
        let folder = self.folder.map(|dir| dir.trim().to_owned());
        if let Some(dir) = folder.as_deref().filter(|dir| !dir.is_empty()) {
            if !expand_dir(dir).is_dir() {
                return Err(Error::Invalid(say!(
                    "フォルダーが見つかりません: {dir}",
                    dir
                )));
            }
        }
        let dir_key = workspace_dir_key(&self.id);
        let input = WorkspaceSettings {
            date: (!self.date.is_empty()).then_some(self.date),
            defaults: TaskDefaults {
                workspace_id: self.id,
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
            },
        };
        if let Some(dir) = folder {
            s.set_setting(&dir_key, (!dir.is_empty()).then_some(dir.as_str()))?;
        }
        Act::SaveWorkspace {
            opened: Box::new(self.before),
            input: Box::new(input),
        }
        .run(s)
    }
}

pub fn tickets(ctx: &Ctx<'_>, id: &str) -> Result<Value> {
    let task = ctx.s.task(id)?;
    let me = ctx.people.iter().find(|p| p.is_self);
    let mut who = vec![match me {
        Some(me) => json!({"id":me.id,"name":say!("{name}（自分）", name = me.name)}),
        None => json!({"id":null,"name":say!("自分")}),
    }];
    who.extend(
        ctx.people
            .iter()
            .filter(|p| !p.is_self && task.roles_of(&p.id).is_some())
            .map(|p| json!({"id":p.id,"name":p.name})),
    );
    Ok(json!({"who":who,"active":ctx.s.active_ticket_count(id)?}))
}
