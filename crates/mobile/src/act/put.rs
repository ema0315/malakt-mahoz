use malakt_core::{
    alert::Standard,
    bots::BotPatch,
    catch::CatchPatch,
    estimate::{self, Reading},
    repeat::Rule,
    routine::RoutinePatch,
    schedule::{Schedule, SchedulePatch, Template},
    skills::SkillPatch,
    text,
    timing::Basis,
    view, weblink, Id, Result, Role, Roles, Status, Store,
};
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::{json, Value};

use super::{done, invalid, toggle, NEW_PERSON};
use crate::native;

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Settings,
    Rule,
    Routine,
    Schedule,
    Catch,
    Person,
    Bot,
    Focus,
}

fn read<T: DeserializeOwned>(value: Value) -> Result<T> {
    serde_json::from_value(value)
        .map_err(|_| invalid("入力した内容を読めませんでした。入力し直してください"))
}

pub fn put(s: &mut Store, kind: Kind, id: &str, key: &str, value: Value) -> Result<Value> {
    match kind {
        Kind::Settings => native::change_settings(s, key, plain(value))?,
        Kind::Rule => rule(s, id, key, value)?,
        Kind::Routine => routine(s, id, key, value)?,
        Kind::Schedule => schedule(s, id, key, value)?,
        Kind::Catch => caught(s, id, key, value)?,
        Kind::Person => person(s, id, key, value)?,
        Kind::Bot => bot(s, id, key, value)?,
        Kind::Focus => focus(s, key, value)?,
    }
    done()
}

fn plain(value: Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text,
        Value::Array(items) => items.into_iter().map(plain).collect::<Vec<_>>().join(","),
        other => other.to_string(),
    }
}

fn rule(s: &mut Store, id: &str, key: &str, value: Value) -> Result<()> {
    let mut patch = SkillPatch::default();
    match key {
        "name" => patch.name = Some(read(value)?),
        "description" => patch.description = Some(read(value)?),
        "body" => patch.body = Some(read(value)?),
        "enabled" => patch.enabled = Some(read(value)?),
        _ => {
            return Err(invalid(
                "この項目は変えられませんでした。画面を開き直してください",
            ))
        }
    }
    s.update_ai_skill(id, &patch)?;
    Ok(())
}

fn routine(s: &mut Store, id: &str, key: &str, value: Value) -> Result<()> {
    let mut patch = RoutinePatch::default();
    match key {
        "name" => patch.name = Some(read(value)?),
        "bot" => patch.bot_id = Some(read(value)?),
        "rule" => patch.rule = Some(read::<Rule>(value)?),
        "prompt" => patch.prompt = Some(read(value)?),
        "enabled" => patch.enabled = Some(read(value)?),
        _ => {
            return Err(invalid(
                "この項目は変えられませんでした。画面を開き直してください",
            ))
        }
    }
    s.update_routine(id, &patch, &view::now())?;
    Ok(())
}

fn schedule(s: &mut Store, id: &str, key: &str, value: Value) -> Result<()> {
    let before = s.schedule(id)?;
    let mut patch = SchedulePatch::default();
    let mut t = before.task.clone();
    match key {
        "name" => patch.title = Some(read(value)?),
        "enabled" => patch.enabled = Some(read(value)?),
        "rule" => patch.rule = Some(read::<Rule>(value)?),
        "ai" => patch.ai = Some(read(value)?),
        "person" => {
            let person: Id = read(value)?;
            let mut people = before.assignee_ids.clone();
            toggle(&mut people, person);
            t.roles = people
                .iter()
                .map(|id| before.roles_of(id).unwrap_or_default())
                .collect();
            patch.assignee_ids = Some(people);
        }
        "due_days" => patch.due_days = Some(read(value)?),
        "due_time" => patch.due_time = Some(read(value)?),
        _ => template(s, &before, &mut t, key, value)?,
    }
    patch.task = Some(t);
    s.update_schedule(id, &patch, &view::now())?;
    Ok(())
}

#[derive(Deserialize)]
struct RoleOf {
    person: Id,
    role: String,
}

#[derive(Deserialize)]
struct AlertAt {
    timed: bool,
    value: Option<u32>,
}

fn template(s: &Store, before: &Schedule, t: &mut Template, key: &str, value: Value) -> Result<()> {
    match key {
        "status" => t.status = read::<Status>(value)?,
        "priority" => t.priority = read(value)?,
        "start_days" => t.start_days = read(value)?,
        "start_time" => t.start_time = read(value)?,
        "percent" => t.percent = read(value)?,
        "description" => {
            t.description = Some(read::<String>(value)?).filter(|text| !text.trim().is_empty())
        }
        "estimate" => {
            t.estimate = match estimate::read(&read::<String>(value)?) {
                Reading::Empty => None,
                Reading::Value(e) => Some(e),
                Reading::Unreadable => return Err(invalid("解釈できません")),
            }
        }
        "basis" => t.time_basis = read::<Option<String>>(value)?.and_then(|b| Basis::parse(&b)),
        "parent" => t.parent_id = read(value)?,
        "role" => {
            let of: RoleOf = read(value)?;
            let role = Role::parse(&of.role).ok_or_else(|| invalid("役を選んでください"))?;
            t.roles = roles(before, &of.person, role);
        }
        "alert" => {
            let at: AlertAt = read(value)?;
            let Standard { timed, date, .. } = s.due_alert_standard()?;
            let (slot, standard) = match at.timed {
                true => (&mut t.alerts_timed, timed),
                false => (&mut t.alerts_date, date),
            };
            *slot = at.value.map(|value| {
                let mut values = slot.take().unwrap_or(standard);
                toggle(&mut values, value);
                values.sort_unstable();
                values
            });
        }
        "labels" => {
            t.categories = read::<Option<String>>(value)?.map(|added| {
                let mut all = t.categories.take().unwrap_or_default();
                all.extend(text::split_list(&added));
                all
            })
        }
        "labels.remove" => {
            let gone: String = read(value)?;
            t.categories
                .iter_mut()
                .for_each(|all| all.retain(|c| *c != gone));
        }
        "urls" => {
            let added: String = read(value)?;
            t.urls
                .extend(weblink::split(&added).into_iter().map(str::to_owned));
        }
        "urls.remove" => {
            let gone: String = read(value)?;
            t.urls.retain(|u| *u != gone);
        }
        "subtasks" => t.subtasks.push(read(value)?),
        "subtasks.remove" => {
            let at: usize = read(value)?;
            if at < t.subtasks.len() {
                t.subtasks.remove(at);
            }
        }
        "links" => t.linked_workspace_ids = read(value)?,
        "link" => {
            let mut all = match (&t.linked_workspace_ids, &before.workspace_id) {
                (Some(own), _) => own.clone(),
                (None, Some(home)) => s.task_defaults(home)?.link_workspace_ids,
                (None, None) => Vec::new(),
            };
            toggle(&mut all, read::<Id>(value)?);
            t.linked_workspace_ids = Some(all);
        }
        _ => {
            return Err(invalid(
                "この項目は変えられませんでした。画面を開き直してください",
            ))
        }
    }
    Ok(())
}

fn roles(schedule: &Schedule, person: &str, role: Role) -> Vec<Roles> {
    let mine = schedule.roles_of(person).unwrap_or_default();
    let removed = mine.contains(role);
    let next = if removed {
        mine.without(role)
    } else {
        mine.with(role)
    };
    let next = if next.is_empty() { mine } else { next };
    schedule
        .assignee_ids
        .iter()
        .map(|id| {
            let theirs = schedule.roles_of(id).unwrap_or_default();
            if id == person {
                next
            } else if role == Role::A && !removed {
                match theirs.without(Role::A) {
                    rest if rest.is_empty() => Roles::R,
                    rest => rest,
                }
            } else {
                theirs
            }
        })
        .collect()
}

fn caught(s: &mut Store, id: &str, key: &str, value: Value) -> Result<()> {
    let mut patch = CatchPatch::default();
    match key {
        "name" => patch.name = Some(read(value)?),
        "app" => patch.app = Some(read(value)?),
        "text" => patch.text = Some(read(value)?),
        "skip" => patch.skip = Some(read(value)?),
        "prompt" => patch.prompt = Some(read(value)?),
        "enabled" => patch.enabled = Some(read(value)?),
        _ => {
            return Err(invalid(
                "この項目は変えられませんでした。画面を開き直してください",
            ))
        }
    }
    s.update_catch_rule(id, &patch)?;
    Ok(())
}

fn person(s: &mut Store, id: &str, key: &str, value: Value) -> Result<()> {
    match key {
        "name" => {
            let note = s
                .people()?
                .into_iter()
                .find(|p| p.id == id)
                .map(|p| p.note)
                .unwrap_or_default();
            s.update_person(id, &read::<String>(value)?, &note)?;
            Ok(())
        }
        "scope" => s.set_person_workspaces(id, &read::<Vec<Id>>(value)?),
        _ => Err(invalid(
            "この項目は変えられませんでした。画面を開き直してください",
        )),
    }
}

fn bot(s: &mut Store, id: &str, key: &str, value: Value) -> Result<()> {
    let mut patch = BotPatch::default();
    match key {
        "name" => patch.name = Some(read(value)?),
        "instructions" => patch.instructions = Some(read(value)?),
        "background" => patch.background = Some(read(value)?),
        "bubbles" => patch.bubbles = Some(read(value)?),
        "checkIn" => {
            let time: Option<String> = read(value)?;
            if !native::on_desktop() {
                let key = native::bot_daily(id);
                s.set_setting(&key, time.is_some().then_some("1"))?;
            }
            patch.check_in = Some(time);
        }
        "model" => {
            let model: String = read(value)?;
            let model = model.trim();
            let key = native::bot_model(id);
            return s.set_setting(&key, (!model.is_empty()).then_some(model));
        }
        _ => {
            return Err(invalid(
                "この項目は変えられませんでした。画面を開き直してください",
            ))
        }
    }
    s.update_ai_bot(id, &patch)?;
    Ok(())
}

fn focus(s: &mut Store, key: &str, value: Value) -> Result<()> {
    let mut settings = s.pomodoro_settings()?;
    match key {
        "work" => settings.work = read(value)?,
        "short_break" => settings.short_break = read(value)?,
        "long_break" => settings.long_break = read(value)?,
        "rounds" => settings.rounds = read(value)?,
        "auto_break" => settings.auto_break = read(value)?,
        "work_media" => settings.work_media = read(value)?,
        "break_media" => settings.break_media = read(value)?,
        _ => {
            return Err(invalid(
                "この項目は変えられませんでした。画面を開き直してください",
            ))
        }
    }
    s.set_pomodoro_settings(&settings)?;
    Ok(())
}

pub fn make(s: &mut Store, kind: Kind, workspace: Option<&str>) -> Result<Value> {
    let now = view::now();
    let (id, name) = match kind {
        Kind::Rule => {
            let made = s.create_ai_skill(workspace, "", "")?;
            (made.id, made.name)
        }
        Kind::Routine => {
            let made = s.create_routine(workspace, None, "", None, &now)?;
            (made.id, made.name)
        }
        Kind::Schedule => {
            let made = s.create_schedule(workspace, "", None, &now)?;
            (made.id, made.title)
        }
        Kind::Catch => {
            let made = s.create_catch_rule("")?;
            (made.id, made.name)
        }
        Kind::Person => {
            let made = s.create_person(NEW_PERSON, false)?;
            (made.id, made.name)
        }
        Kind::Bot => {
            let made = s.create_ai_bot("", "")?;
            (made.id, made.name)
        }
        Kind::Settings | Kind::Focus => {
            return Err(invalid(
                "この項目は変えられませんでした。画面を開き直してください",
            ))
        }
    };
    Ok(json!({"id":id,"name":name}))
}

pub fn drop(s: &mut Store, kind: Kind, id: &str) -> Result<Value> {
    match kind {
        Kind::Rule => s.delete_ai_skill(id)?,
        Kind::Routine => s.delete_routine(id)?,
        Kind::Schedule => s.delete_schedule(id)?,
        Kind::Catch => s.delete_catch_rule(id)?,
        Kind::Person => s.delete_person(id)?,
        Kind::Bot => s.delete_ai_bot(id)?,
        Kind::Settings | Kind::Focus => {
            return Err(invalid(
                "この項目は変えられませんでした。画面を開き直してください",
            ))
        }
    }
    done()
}
