use malakt_core::task_events::TaskEventKind;
use malakt_core::{
    act::Act,
    bots::{BotPatch, Motion},
    catch::CatchPatch,
    defaults::WorkspaceSettings,
    model::{DueRule, TaskDefaults},
    routine::RoutinePatch,
    schedule::SchedulePatch,
    skills::SkillPatch,
    view, Error, Result, Store,
};
use malakt_words::say;
use serde::Deserialize;
use serde_json::{json, Value};

use super::seat::EARLIER_EFFORT;
use super::{
    automation, bot_model, form, invalid, optional, save, save_settings, settings_form, Form, Kind,
    Values,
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
    raw.parse().map_err(|_| invalid(say!("選択してください")))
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

    pub fn shown(&self) -> Value {
        let rows = self.changed().into_iter().filter_map(|(key, value)| {
            let field = self.source.fields.iter().find(|f| f.id == key)?;
            let named = |id: &str| field.choices.iter().find(|c| c.id == id);
            let text = match named(&value) {
                Some(choice) => choice.name.clone(),
                None if field.choices.is_empty() => value,
                None => {
                    let picked = ids(&value);
                    let names = picked.iter().map(|id| named(id).map_or(&**id, |c| &c.name));
                    names.collect::<Vec<_>>().join(say!("、"))
                }
            };
            Some(json!({"name":field.name,"text":text}))
        });
        json!({"title":self.source.title,"rows":rows.collect::<Vec<_>>()})
    }

    pub fn resume(self, s: &mut Store) -> Result<Value> {
        let id = self.source.id.as_deref();
        let kind = self.source.kind.as_str();
        let edits = id.is_some() || matches!(kind, "settings" | "focus");
        let mut changed = match (edits, kind) {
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
                let effort = changed.remove("AiEffort");
                let now = settings_form(s)?.values;
                save_settings(s, overlay(now.clone(), &changed), &now)?;
                if let Some(effort) = effort {
                    s.set_setting(EARLIER_EFFORT, optional(&effort).as_deref())?;
                }
                String::new()
            }
            "focus" => focus(s, &changed)?,
            "workspace" => workspace(s, id, &changed)?,
            "bot" => bot(s, id, &changed)?,
            "person" => person(s, id, &changed)?,
            "rule" | "routine" | "schedule" | "catch" => auto(s, kind, id, &changed)?,
            _ => {
                return Err(invalid(say!(
                    "この項目は変えられませんでした。画面を開き直してください"
                )))
            }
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
            *slot = raw
                .parse()
                .map_err(|_| invalid(say!("数字で入力してください")))?;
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
                let (id, text) = (id.to_owned(), name.to_owned());
                Act::RenameWorkspace { id, text }.run(s)?;
            }
            if let Some(parent) = get("parent") {
                let act = Act::PlaceWorkspace {
                    id: id.to_owned(),
                    parent: optional(parent),
                    at: usize::MAX,
                };
                act.run(s)?;
            }
            id.to_owned()
        }
        None => {
            let parent = get("parent").and_then(optional);
            let made = Act::NewWorkspace { parent }.run(s)?;
            let id = made.id.unwrap_or_default();
            if let Some(name) = get("name") {
                let (id, text) = (id.clone(), name.to_owned());
                Act::RenameWorkspace { id, text }.run(s)?;
            }
            id
        }
    };
    if let Some(basis) = get("basis") {
        let (id, value) = (id.clone(), optional(basis));
        Act::WorkspaceBasis { id, value }.run(s)?;
    }
    let opened = s.workspace_settings(&id)?;
    let before = opened.defaults.clone();
    let mut next = TaskDefaults {
        assignee_ids: get("people").map_or(before.assignee_ids.clone(), ids),
        due_time: get("time").map_or(before.due_time.clone(), str::to_owned),
        categories: get("labels").map_or(before.categories.clone(), lines),
        description: get("description").map_or(before.description.clone(), str::to_owned),
        link_workspace_ids: get("links").map_or(before.link_workspace_ids.clone(), ids),
        ..before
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
    let input = WorkspaceSettings {
        date: get("date").map_or(opened.date.clone(), optional),
        defaults: next,
    };
    if input != opened {
        let act = Act::SaveWorkspace {
            opened: Box::new(opened),
            input: Box::new(input),
        };
        act.run(s)?;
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
    Ok(id)
}

fn person(s: &mut Store, id: Option<&str>, v: &Values) -> Result<String> {
    let before = match id {
        Some(id) => s.people()?.into_iter().find(|p| p.id == id),
        None => {
            let made = Act::AddPerson.run(s)?.id;
            s.people()?
                .into_iter()
                .find(|p| Some(&p.id) == made.as_ref())
        }
    };
    let before = before.ok_or_else(|| Error::Invalid(say!("担当者が見つかりません").into()))?;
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
        (None, "rule") => s.create_ai_skill(space.as_deref(), "", "")?.id,
        (None, "routine") => s.create_routine(space.as_deref(), None, "", None, &now)?.id,
        (None, "schedule") => s.create_schedule(space.as_deref(), "", None, &now)?.id,
        (None, _) => s.create_catch_rule("")?.id,
    };
    match kind {
        "rule" => {
            let patch = SkillPatch {
                name: get("name"),
                description: get("description"),
                body: get("body"),
                enabled,
            };
            s.update_ai_skill(&id, &patch)?;
        }
        "routine" if v.get("advice").is_some_and(|v| v == "take") => {
            s.take_advice(&id, &now)?;
        }
        "routine" if v.get("advice").is_some_and(|v| v == "close") => {
            s.close_advice(&id)?;
        }
        "routine" => {
            let patch = RoutinePatch {
                name: get("name"),
                bot_id: get("bot"),
                prompt: get("prompt"),
                repo: get("repo"),
                branch: get("branch"),
                hook: v.get("hook").map(|v| v == "true"),
                watch: get("watch"),
                task: get("task").map(|text| TaskEventKind::parse(&text)),
                rule,
                enabled,
            };
            let changed = s.update_routine(&id, &patch, &now)?;
            s.want_advice(&changed)?;
            s.retry_advice(&id)?;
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
            s.want_expects()?;
        }
    }
    Ok(id)
}
