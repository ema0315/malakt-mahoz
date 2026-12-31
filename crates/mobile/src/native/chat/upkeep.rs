use super::agent::Place;
use super::hands::Reach;
use super::line::Web;
use super::{answer, jobs, open, Result, Store, Values};
use crate::gh;
use crate::native::{runs, switched};
use anyhow::{anyhow, ensure};
use malakt_ai::check::wait;
use malakt_ai::upkeep::{self, Linked, Missed};
use malakt_core::{settings, TaskDraft};
use malakt_words::say;
use serde_json::{json, Value};

pub(super) const BEGUN: &str = "begun";
pub(super) const TRACKS: &str = "tracks";
pub(super) const SHOWN: &str = "shown";

fn read(s: &Store, link: &Linked, v: &Values) -> Result<String, String> {
    match link {
        Linked::GitHub(link) if gh::connected(s, v).map_err(|why| why.to_string())? => {
            let told = gh::run(s, &link.view_args(), "", v).map_err(|why| why.to_string())?;
            match told.code {
                0 if told.output.trim().is_empty() => Err(say!("gh の出力が空でした").into()),
                0 => Ok(told.output),
                _ => Err(malakt_ai::fault(say!("gh が失敗しました。"), told.output)),
            }
        }
        Linked::GitHub(link) => {
            let (url, accept) = link.api_request();
            let body = jobs::public(&url, accept)?;
            Ok(link.format_api_response(&body))
        }
        Linked::Forge(link) => {
            let urls = link.public_requests();
            if urls.is_empty() {
                return Err(say!(
                    "{service} は API を直接読めません",
                    service = link.service.name()
                ));
            }
            let bodies = urls.iter().map(|url| jobs::public(url, "application/json"));
            Ok(link.format_responses(&bodies.collect::<Result<Vec<_>, _>>()?))
        }
        Linked::Slack(link) => Place::find(s, v)
            .and_then(|place| place.slack(&link.url()))
            .map_err(|why| why.to_string()),
    }
}

pub(in crate::native) fn arrange(
    s: &mut Store,
    id: &str,
    mut v: Values,
    comment: bool,
) -> Result<Value> {
    let bot = s.main_ai_bot()?;
    jobs::as_bot(&mut v, &bot.id)?;
    let agent = crate::web();
    let web = Web {
        place: Place::of(s, &v)?,
        agent: &agent,
    };
    edit_task(s, id, &v, comment, read, &web)
}

fn edit_task(
    s: &mut Store,
    id: &str,
    v: &Values,
    comment: bool,
    read: impl Fn(&Store, &Linked, &Values) -> Result<String, String>,
    reach: &dyn Reach,
) -> Result<Value> {
    let (row, kind, begun) = match comment {
        true => (settings::TRACK, "track", upkeep::TRACK_PLACE),
        false => (settings::ARRANGE, "arrange", upkeep::ARRANGE_PLACE),
    };
    ensure!(switched(s, row)?, say!("自動処理を有効にしてください"));
    jobs::validate(v)?;
    let task = s.task(id)?;
    let bot = s.main_ai_bot()?;
    let done = |changed: bool| Ok(json!({"changed": changed, "bot": bot.name}));
    if !task.status.is_open() {
        return done(false);
    }
    let (message, missed) = if comment {
        let comments = s.comments(id)?;
        let told = upkeep::tracking([(&task, comments.as_slice())]);
        ((!comments.is_empty()).then_some(told), Vec::new())
    } else {
        let links = upkeep::links_of(&task);
        let read = async |link: &Linked| read(s, link, v);
        let made = wait(upkeep::arranging(&[(&task, &links)], read));
        (made.message, made.missed)
    };
    if let Some(message) = message {
        let mut asked = v.clone();
        asked.remove("github");
        asked.insert(BEGUN.into(), begun.into());
        asked.insert(SHOWN.into(), serde_json::to_string(&task)?);
        if comment {
            asked.insert(TRACKS.into(), "true".into());
        }
        let draft = open(s, &bot.id, None, task.workspace_id.as_deref(), None)?;
        let chat = answer::alone(s, draft, &asked, message, None, reach)?;
        let said = runs::ended(&chat)?;
        runs::done(s, kind, &[id.to_owned()], said)?;
    }
    if !missed.is_empty() {
        let faults: Vec<String> = missed.iter().map(Missed::fault).collect();
        let first = missed[0].note();
        return Err(anyhow!(malakt_ai::fault(&first, faults.join("\n\n"))));
    }
    let now = s.task(id)?;
    done(TaskDraft::from(&now) != TaskDraft::from(&task))
}

#[cfg(test)]
mod tests {
    use super::super::line::played;
    use super::*;
    use malakt_core::Status;
    use malakt_screens::native::talk::{handed, list, tracked_label};

    const URL: &str = "https://github.com/q7xk2m/t4hz9w/pull/7";

    fn values() -> Values {
        [("model", "v36hmu"), ("token", "m3r51q"), ("endpoint", "")]
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .into()
    }

    fn store() -> Store {
        let mut s = Store::open_in_memory().unwrap();
        let bot = s.create_ai_bot("as5f1x", "q6gcs2").unwrap();
        s.set_main_ai_bot(&bot.id).unwrap();
        for key in ["ai.arrange", "ai.track"] {
            s.set_setting(key, Some("1")).unwrap();
        }
        s
    }

    fn update(args: Value) -> String {
        json!({"tool": "update_task", "args": args}).to_string()
    }

    #[test]
    fn a_new_task_is_arranged_by_the_main_bot_from_what_its_link_says() {
        let mut s = store();
        let task = s.create_task(None, &TaskDraft::titled(URL)).unwrap();
        let mut replies = vec![
            "名前はまだ無い。".to_owned(),
            update(json!({"id": task.id, "title": "mw2fkv", "priority": "mid"})),
        ];
        let mut bodies = Vec::new();
        let reach = played(|_, body| {
            bodies.push(body.to_string());
            Ok(replies.pop().unwrap())
        });
        let read = |_: &Store, link: &Linked, _: &Values| {
            assert_eq!(link.url(), URL);
            Ok("吾輩は猫である。".to_owned())
        };
        let made = edit_task(&mut s, &task.id, &values(), false, read, &reach).unwrap();
        assert_eq!(made, json!({"changed": true, "bot": "as5f1x"}));
        assert!(bodies[0].contains("吾輩は猫である。") && bodies[0].contains("q6gcs2"));
        assert!(bodies[0].contains(upkeep::ARRANGE_PLACE));
        let now = s.task(&task.id).unwrap();
        assert_eq!((now.title.as_str(), now.priority), ("mw2fkv", 5));
        assert!(list(&s).unwrap().is_empty());
        let runs = runs::all(&s).unwrap();
        assert_eq!(runs[0]["kind"], "arrange");
        assert_eq!(runs[0]["items"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn a_link_that_cannot_be_read_is_told_and_the_task_stays() {
        let mut s = store();
        let task = s.create_task(None, &TaskDraft::titled(URL)).unwrap();
        let reach = played(|_, _| unreachable!());
        let read = |_: &Store, _: &Linked, _: &Values| Err("p2syj7".to_owned());
        let why = edit_task(&mut s, &task.id, &values(), false, read, &reach).unwrap_err();
        let why = why.to_string();
        let shown = malakt_ai::brief(&why);
        assert!(shown.contains(URL) && shown.ends_with("p2syj7"), "{shown}");
        assert_eq!(s.task(&task.id).unwrap().title, URL);
    }

    #[test]
    fn comments_stop_a_task_and_move_its_start_and_it_can_be_undone() {
        let mut s = store();
        let task = s.create_task(None, &TaskDraft::titled("u86rxm")).unwrap();
        for said in ["q8ewg3", "z5kd2a"] {
            s.add_comment(&task.id, None, said).unwrap();
        }
        let change = json!({"id": task.id, "status": "cancelled", "start": "2026-11-30"});
        let mut replies = vec!["名前はまだ無い。".to_owned(), update(change)];
        let mut bodies = Vec::new();
        let reach = played(|_, body| {
            bodies.push(body.to_string());
            Ok(replies.pop().unwrap())
        });
        let read = |_: &Store, _: &Linked, _: &Values| -> Result<String, String> { unreachable!() };
        edit_task(&mut s, &task.id, &values(), true, read, &reach).unwrap();
        assert!(bodies[0].contains("q8ewg3") && bodies[0].contains("z5kd2a"));
        let now = s.task(&task.id).unwrap();
        assert_eq!(now.status, Status::Cancelled);
        assert_eq!(now.start.as_deref(), Some("2026-11-30"));
        let label = tracked_label(&s, &now).unwrap();
        assert!(label.contains("開始 2026-11-30"), "{label}");
        handed(&mut s, &task.id, "undo").unwrap();
        let undone = s.task(&task.id).unwrap();
        assert_eq!((undone.status, undone.start), (task.status, task.start));
    }
}
