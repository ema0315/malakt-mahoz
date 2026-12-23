use malakt_core::{
    bots::{BotPatch, Motion},
    catch::CatchPatch,
    model::{DueRule, TaskDefaults},
    routine::RoutinePatch,
    rules::{Apply, RulePatch},
    schedule::SchedulePatch,
    timing::Basis,
    view, Error, Result, Store,
};
use serde::Deserialize;
use serde_json::{json, Value};

use super::{
    automation, bot_daily, bot_model, form, invalid, optional, save, save_settings, set_agent,
    settings_form, Form, Kind, Values,
};

#[derive(Deserialize)]
pub struct Source {
    kind: String,
    id: Option<String>,
    #[serde(default)]
    title: String,
    values: Values,
    #[serde(default)]
    fields: Vec<Field>,
}

#[derive(Deserialize)]
struct Field {
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    choices: Vec<Named>,
}

#[derive(Deserialize)]
struct Named {
    id: String,
    name: String,
}

#[derive(Deserialize)]
pub struct Draft {
    source: Source,
    values: Values,
}

fn ids(raw: &str) -> Vec<String> {
    let parts = raw.split(',').filter(|v| !v.is_empty());
    parts.map(str::to_owned).collect()
}

fn lines(raw: &str) -> Vec<String> {
    raw.lines().map(str::to_owned).collect()
}

fn flag(raw: &str) -> Result<bool> {
    raw.parse().map_err(|_| invalid("選択してください"))
}

fn overlay(mut now: Values, changed: &Values) -> Values {
    for (key, value) in changed {
        if let Some(slot) = now.get_mut(key) {
            slot.clone_from(value);
        }
    }
    now
}

impl Draft {
    fn changed(&self) -> Values {
        let before = &self.source.values;
        let values = self.values.iter();
        values
            .filter(|(key, value)| before.get(*key) != Some(value))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect()
    }

    fn filled(&self) -> Values {
        let changed = self.changed();
        let mut values = self.values.clone();
        values.retain(|key, value| !value.is_empty() || changed.contains_key(key));
        values
    }

    pub(super) fn shown(&self) -> Value {
        let rows = self.changed().into_iter().filter_map(|(key, value)| {
            let field = self.source.fields.iter().find(|f| f.id == key)?;
            let named = |id: &str| field.choices.iter().find(|c| c.id == id);
            let text = match named(&value) {
                Some(choice) => choice.name.clone(),
                None if field.choices.is_empty() => value,
                None => {
                    let picked = ids(&value);
                    let names = picked.iter().map(|id| named(id).map_or(&**id, |c| &c.name));
                    names.collect::<Vec<_>>().join("、")
                }
            };
            Some(json!({"name":field.name,"text":text}))
        });
        json!({"title":self.source.title,"rows":rows.collect::<Vec<_>>()})
    }

    pub(super) fn resume(self, s: &mut Store) -> Result<Value> {
        let id = self.source.id.as_deref();
        let kind = self.source.kind.as_str();
        let edits = id.is_some() || matches!(kind, "settings" | "focus");
        let changed = match (edits, kind) {
            (true, _) => self.changed(),
            (false, "task" | "artifact") => self.values.clone(),
            (false, _) => self.filled(),
        };
        let made = match kind {
            "task" | "artifact" => {
                let kind = match kind {
                    "task" => Kind::Task,
                    _ => Kind::Artifact,
                };
                let now = form(s, kind, id, false)?.values;
                save(s, kind, id, overlay(now, &changed))?
            }
            "settings" => {
                let now = settings_form(s)?.values;
                save_settings(s, overlay(now.clone(), &changed), &now)?;
                String::new()
            }
            "focus" => focus(s, &changed)?,
            "workspace" => workspace(s, id, &changed)?,
            "bot" => bot(s, id, &changed)?,
            "person" => person(s, id, &changed)?,
            "rule" | "routine" | "schedule" | "catch" => auto(s, kind, id, &changed)?,
            _ => return Err(invalid("項目を確認してください")),
        };
        Ok(json!({"kind":kind,"id":made}))
    }
}

fn focus(s: &mut Store, v: &Values) -> Result<String> {
    let mut next = s.pomodoro_settings()?;
    for (key, slot) in [
        ("work", &mut next.work),
        ("short", &mut next.short_break),
        ("long", &mut next.long_break),
        ("rounds", &mut next.rounds),
    ] {
        if let Some(raw) = v.get(key) {
            *slot = raw.parse().map_err(|_| invalid("数値を確認してください"))?;
        }
    }
    if let Some(on) = v.get("auto") {
        next.auto_break = flag(on)?;
    }
    s.set_pomodoro_settings(&next)?;
    Ok(String::new())
}

fn workspace(s: &mut Store, id: Option<&str>, v: &Values) -> Result<String> {
    let get = |key: &str| v.get(key).map(String::as_str);
    let id = match id {
        Some(id) => {
            if let Some(name) = get("name") {
                s.rename_workspace(id, name)?;
            }
            if let Some(parent) = get("parent") {
                s.move_workspace(id, optional(parent).as_deref())?;
            }
            id.to_owned()
        }
        None => {
            let parent = get("parent").and_then(optional);
            let name = get("name").unwrap_or("新規ワークスペース");
            s.create_workspace(parent.as_deref(), name)?.id
        }
    };
    if let Some(date) = get("date") {
        s.set_workspace_date(&id, optional(date).as_deref())?;
    }
    if let Some(basis) = get("basis") {
        s.set_workspace_time_basis(&id, Basis::parse(basis))?;
    }
    let before = s.task_defaults(&id)?;
    let mut next = TaskDefaults {
        assignee_ids: get("people").map_or(before.assignee_ids.clone(), ids),
        due_time: get("time").map_or(before.due_time.clone(), str::to_owned),
        categories: get("labels").map_or(before.categories.clone(), lines),
        description: get("description").map_or(before.description.clone(), str::to_owned),
        link_workspace_ids: get("links").map_or(before.link_workspace_ids.clone(), ids),
        ..before.clone()
    };
    if let Some(due) = get("due").map(str::trim) {
        next.due = match due.parse() {
            _ if due.is_empty() => DueRule::None,
            Ok(days) => DueRule::Relative { days },
            Err(_) => DueRule::Fixed { date: due.into() },
        };
    }
    if let Some(priority) = get("priority") {
        next.priority = priority.parse().ok();
    }
    if next != before {
        s.set_task_defaults(&next)?;
    }
    Ok(id)
}

fn bot(s: &mut Store, id: Option<&str>, v: &Values) -> Result<String> {
    let id = match id {
        Some(id) => id.to_owned(),
        None => s.create_ai_bot("", "")?.id,
    };
    let get = |key: &str| v.get(key).cloned();
    let empty = |key: &str| v.get(key).map(|text| optional(text));
    let patch = BotPatch {
        name: get("name"),
        instructions: get("instructions"),
        icon: empty("icon"),
        color: empty("color"),
        motion: v.get("motion").and_then(|motion| Motion::parse(motion)),
        memory: get("memory"),
        check_in: empty("checkIn"),
        background: empty("background"),
        bubbles: empty("bubbles"),
    };
    s.update_ai_bot(&id, &patch)?;
    if let Some(model) = empty("botModel") {
        s.set_setting(&bot_model(&id), model.as_deref())?;
    }
    if let Some(daily) = v.get("daily") {
        s.set_setting(&bot_daily(&id), flag(daily)?.then_some("1"))?;
    }
    if let Some(agent) = v.get("acpAgent") {
        set_agent(s, "bot", &id, agent)?;
    }
    Ok(id)
}

fn person(s: &mut Store, id: Option<&str>, v: &Values) -> Result<String> {
    let before = match id {
        Some(id) => s.people()?.into_iter().find(|p| p.id == id),
        None => Some(s.create_person(v.get("name").map_or("新規担当者", String::as_str), false)?),
    };
    let before = before.ok_or_else(|| Error::Invalid("担当者が見つかりません".into()))?;
    let name = v.get("name").unwrap_or(&before.name);
    s.update_person(&before.id, name, v.get("note").unwrap_or(&before.note))?;
    Ok(before.id)
}

fn auto(s: &mut Store, kind: &str, id: Option<&str>, v: &Values) -> Result<String> {
    let now = view::now();
    let get = |key: &str| v.get(key).cloned();
    let enabled = v.get("enabled").map(|on| flag(on)).transpose()?;
    let space = get("workspace").and_then(|id| optional(&id));
    let rhythm = ["repeat", "every", "from", "at", "weekdays"];
    let current = match (id, kind) {
        (Some(id), "routine") => Some(s.routine(id)?.rule),
        (Some(id), "schedule") => Some(s.schedule(id)?.rule),
        _ => None,
    };
    let mut form = Form::default();
    form.repeat(current.as_ref());
    let merged = overlay(form.values, v);
    let turned = rhythm.iter().any(|key| v.contains_key(*key));
    let named = v.contains_key("repeat") || !merged["repeat"].is_empty();
    let rule = match turned && named {
        true => Some(automation::rule(&merged)?),
        false => None,
    };
    let id = match (id, kind) {
        (Some(id), _) => id.to_owned(),
        (None, "rule") => s.create_ai_rule(space.as_deref(), "", "")?.id,
        (None, "routine") => s.create_routine(space.as_deref(), None, "", None, &now)?.id,
        (None, "schedule") => s.create_schedule(space.as_deref(), "", None, &now)?.id,
        (None, _) => s.create_catch_rule("")?.id,
    };
    match kind {
        "rule" => {
            let patch = RulePatch {
                name: get("name"),
                body: get("body"),
                apply: v.get("apply").and_then(|code| Apply::parse(code)),
                enabled,
            };
            s.update_ai_rule(&id, &patch)?;
        }
        "routine" => {
            let patch = RoutinePatch {
                name: get("name"),
                bot_id: get("bot"),
                prompt: get("prompt"),
                rule,
                enabled,
            };
            s.update_routine(&id, &patch, &now)?;
            if let Some(agent) = v.get("acpAgent") {
                set_agent(s, "routine", &id, agent)?;
            }
        }
        "schedule" => {
            let before = s.schedule(&id)?;
            let mut task = before.task.clone();
            if let Some(text) = v.get("description") {
                task.description = optional(text);
            }
            if let Some(urls) = v.get("urls") {
                task.urls = lines(urls);
            }
            if let Some(subtasks) = v.get("subtasks") {
                task.subtasks = lines(subtasks);
            }
            let people = v.get("people").map(|raw| ids(raw));
            if let Some(people) = &people {
                let roles = people.iter().map(|id| before.roles_of(id));
                task.roles = roles.map(Option::unwrap_or_default).collect();
            }
            let patch = SchedulePatch {
                title: get("title"),
                enabled,
                rule,
                task: Some(task),
                assignee_ids: people,
                due_days: v.get("due_days").map(|days| days.parse().ok()),
                due_time: v.get("due_time").map(|time| optional(time)),
                ..Default::default()
            };
            s.update_schedule(&id, &patch, &now)?;
        }
        _ => {
            let patch = CatchPatch {
                name: get("name"),
                app: get("app"),
                text: get("text"),
                skip: get("skip"),
                prompt: get("prompt"),
                enabled,
            };
            s.update_catch_rule(&id, &patch)?;
        }
    }
    Ok(id)
}
