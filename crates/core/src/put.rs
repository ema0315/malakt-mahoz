use crate::{
    act::{self, Act, Done},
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
    view, weblink, Error, Id, Result, Role, Status, Store,
};
use malakt_words::say;
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::Value;

fn invalid(text: &str) -> Error {
    Error::Invalid(text.into())
}

fn unknown() -> Error {
    invalid(say!(
        "この項目は変えられませんでした。画面を開き直してください"
    ))
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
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
        .map_err(|_| invalid(say!("入力した内容を読めませんでした。入力し直してください")))
}

pub fn put(s: &mut Store, kind: Kind, id: &str, key: &str, value: Value) -> Result<()> {
    match kind {
        Kind::Rule => rule(s, id, key, value)?,
        Kind::Routine => routine(s, id, key, value)?,
        Kind::Schedule => schedule(s, id, key, value)?,
        Kind::Catch => caught(s, id, key, value)?,
        Kind::Person => person(s, id, key, value)?,
        Kind::Bot => bot(s, id, key, value)?,
        Kind::Focus => focus(s, key, value)?,
    }
    Ok(())
}

fn rule(s: &mut Store, id: &str, key: &str, value: Value) -> Result<()> {
    let mut patch = SkillPatch::default();
    match key {
        "name" => patch.name = Some(read(value)?),
        "description" => patch.description = Some(read(value)?),
        "body" => patch.body = Some(read(value)?),
        "enabled" => patch.enabled = Some(read(value)?),
        _ => return Err(unknown()),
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
        "repo" => patch.repo = Some(read(value)?),
        "hook" => patch.hook = Some(read(value)?),
        "branch" => patch.branch = Some(read(value)?),
        "watch" => patch.watch = Some(read(value)?),
        "task" => patch.task = Some(read(value)?),
        _ => return Err(unknown()),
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
            act::toggle(&mut people, person);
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
                Reading::Unreadable => return Err(invalid(say!("解釈できません"; "estimate"))),
            }
        }
        "basis" => t.time_basis = read::<Option<String>>(value)?.and_then(|b| Basis::parse(&b)),
        "parent" => t.parent_id = read(value)?,
        "role" => {
            let of: RoleOf = read(value)?;
            let role = Role::parse(&of.role).ok_or_else(|| invalid(say!("役を選んでください")))?;
            let add = !before
                .roles_of(&of.person)
                .unwrap_or_default()
                .contains(role);
            t.roles = before.roles_turned(&of.person, role, add);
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
                act::toggle(&mut values, value);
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
            act::toggle(&mut all, read::<Id>(value)?);
            t.linked_workspace_ids = Some(all);
        }
        _ => return Err(unknown()),
    }
    Ok(())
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
        _ => return Err(unknown()),
    }
    s.update_catch_rule(id, &patch)?;
    Ok(())
}

fn person(s: &mut Store, id: &str, key: &str, value: Value) -> Result<()> {
    let id = id.to_owned();
    match key {
        "name" => {
            let text = read(value)?;
            Act::RenamePerson { id, text }.run(s)?;
        }
        "scope" => {
            let workspaces = read(value)?;
            Act::PersonScope { id, workspaces }.run(s)?;
        }
        _ => return Err(unknown()),
    }
    Ok(())
}

fn bot(s: &mut Store, id: &str, key: &str, value: Value) -> Result<()> {
    let mut patch = BotPatch::default();
    match key {
        "name" => patch.name = Some(read(value)?),
        "instructions" => patch.instructions = Some(read(value)?),
        "background" => patch.background = Some(read(value)?),
        "bubbles" => patch.bubbles = Some(read(value)?),
        "checkIn" => patch.check_in = Some(read(value)?),
        _ => return Err(unknown()),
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
        _ => return Err(unknown()),
    }
    s.set_pomodoro_settings(&settings)?;
    Ok(())
}

pub fn make(s: &mut Store, kind: Kind, workspace: Option<&str>) -> Result<Done> {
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
        Kind::Person => return Act::AddPerson.run(s),
        Kind::Bot => {
            let made = s.create_ai_bot("", "")?;
            (made.id, made.name)
        }
        Kind::Focus => return Err(unknown()),
    };
    act::made(id, name)
}

pub fn drop(s: &mut Store, kind: Kind, id: &str) -> Result<()> {
    match kind {
        Kind::Rule => s.delete_ai_skill(id)?,
        Kind::Routine => s.delete_routine(id)?,
        Kind::Schedule => s.delete_schedule(id)?,
        Kind::Catch => s.delete_catch_rule(id)?,
        Kind::Person => {
            Act::DeletePerson { id: id.to_owned() }.run(s)?;
        }
        Kind::Bot => s.delete_ai_bot(id)?,
        Kind::Focus => return Err(unknown()),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::Roles;

    #[test]
    fn each_kind_is_made_written_and_removed() {
        let mut s = Store::open_in_memory().unwrap();
        for kind in [
            Kind::Rule,
            Kind::Routine,
            Kind::Schedule,
            Kind::Catch,
            Kind::Person,
            Kind::Bot,
        ] {
            let id = make(&mut s, kind, None).unwrap().id.unwrap();
            put(&mut s, kind, &id, "name", json!("q7xk2m")).unwrap();
            let name = |s: &Store| match kind {
                Kind::Rule => s.ai_skill(&id).map(|row| row.name),
                Kind::Routine => s.routine(&id).map(|row| row.name),
                Kind::Schedule => s.schedule(&id).map(|row| row.title),
                Kind::Catch => s.catch_rule(&id).map(|row| row.name),
                Kind::Bot => s.ai_bot(&id).map(|row| row.name),
                Kind::Person | Kind::Focus => {
                    let mut people = s.people()?.into_iter().filter(|row| row.id == id);
                    people.next().map(|row| row.name).ok_or_else(unknown)
                }
            };
            assert_eq!(name(&s).unwrap(), "q7xk2m");
            drop(&mut s, kind, &id).unwrap();
            assert!(name(&s).is_err());
        }
    }

    #[test]
    fn a_schedule_keeps_one_accountable_person() {
        let mut s = Store::open_in_memory().unwrap();
        let people = ["k3vn8rtc", "w5c8hz"].map(|name| s.create_person(name, false).unwrap().id);
        let id = make(&mut s, Kind::Schedule, None).unwrap().id.unwrap();
        for person in &people {
            let now = s.schedule(&id).unwrap().assignee_ids;
            if !now.contains(person) {
                put(&mut s, Kind::Schedule, &id, "person", json!(person)).unwrap();
            }
        }
        for person in &people {
            let role = json!({"person":person,"role":Role::A.code()});
            put(&mut s, Kind::Schedule, &id, "role", role).unwrap();
        }
        let made = s.schedule(&id).unwrap();
        let has = |person: &Id| {
            made.roles_of(person)
                .is_some_and(|r: Roles| r.contains(Role::A))
        };
        assert_eq!((has(&people[0]), has(&people[1])), (false, true));
    }

    #[test]
    fn the_pomodoro_lengths_are_written() {
        let mut s = Store::open_in_memory().unwrap();
        put(&mut s, Kind::Focus, "", "rounds", json!(3)).unwrap();
        assert_eq!(s.pomodoro_settings().unwrap().rounds, 3);
    }

    #[test]
    fn single_fields_of_schedules_catches_and_the_timer_are_written() {
        let mut s = Store::open_in_memory().unwrap();
        let id = make(&mut s, Kind::Schedule, None).unwrap().id.unwrap();
        let enabled = !s.schedule(&id).unwrap().enabled;
        put(&mut s, Kind::Schedule, &id, "enabled", json!(enabled)).unwrap();
        assert_eq!(s.schedule(&id).unwrap().enabled, enabled);
        put(&mut s, Kind::Schedule, &id, "estimate", json!("2h")).unwrap();
        let written = s.schedule(&id).unwrap().task.estimate;
        assert!(matches!(estimate::read("2h"), Reading::Value(e) if written == Some(e)));
        let id = make(&mut s, Kind::Catch, None).unwrap().id.unwrap();
        put(&mut s, Kind::Catch, &id, "text", json!("q7xk2m")).unwrap();
        assert_eq!(s.catch_rule(&id).unwrap().text, "q7xk2m");
        put(&mut s, Kind::Focus, "", "work", json!(37)).unwrap();
        assert_eq!(s.pomodoro_settings().unwrap().work, 37);
    }
}
