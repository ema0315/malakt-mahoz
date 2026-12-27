use std::io::{IsTerminal, Read};
use std::path::Path;
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::time::Duration;

use malakt_ai::talk::Decision;
use malakt_core::act::{self, Act};
use malakt_core::{home, lock, new_id, view, Scope, Status, Store, Task, TaskFilter};
use malakt_words::say;
use serde_json::{json, Value};

use crate::app::Msg;
use crate::bot::{Chat, Minds, State};
use crate::desk::Desk;

const WAIT: Duration = Duration::from_secs(1);

fn text(error: malakt_core::Error) -> String {
    error.to_string()
}

fn readable(db: &Path) -> Result<Store, String> {
    let store = Store::open(db).map_err(text)?;
    if !lock::allows_outside(&store, malakt_core::now_ms() / 1000).map_err(text)? {
        return Err(say!("ロック中です").into());
    }
    Ok(store)
}

pub fn workspace(store: &Store, name: &str) -> Result<String, String> {
    let all = store.workspaces().map_err(text)?;
    let found = all.into_iter().find(|w| w.id == name || w.name == name);
    Ok(found
        .ok_or(say!("ワークスペース「{name}」が見つかりません", name))?
        .id)
}

fn line(task: &Task) -> String {
    let mut line = format!("{}  {}", task.id, task.title);
    if let Some(due) = &task.due {
        line = format!("{line}  {due}");
    }
    if task.status != Status::NeedsAction {
        line = format!("{line}  [{}]", task.status.label());
    }
    line
}

pub fn list(db: &Path, words: &[String], usage: &str) -> Result<String, String> {
    let mut filter = TaskFilter {
        include_descendants: true,
        open_only: true,
        ..Default::default()
    };
    let mut place = None;
    let mut words = words.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "--all" => filter.open_only = false,
            "--workspace" | "-w" => place = Some(words.next().ok_or(usage)?),
            "--query" | "-q" => filter.query = Some(words.next().ok_or(usage)?.clone()),
            _ => return Err(usage.into()),
        }
    }
    let store = readable(db)?;
    let place = place.map(|name| workspace(&store, name)).transpose()?;
    let scope = place.as_deref().map_or(Scope::All, Scope::Workspace);
    let tasks = store.tasks(scope, &filter).map_err(text)?;
    Ok(tasks.iter().map(|task| line(task) + "\n").collect())
}

pub fn show(db: &Path, id: &str) -> Result<String, String> {
    let store = readable(db)?;
    let task = store.task(id).map_err(text)?;
    let mut blocks = vec![line(&task), task.description.clone()];
    let subtasks = store.subtasks(id).map_err(text)?;
    blocks.push(
        subtasks
            .iter()
            .map(|t| line(t))
            .collect::<Vec<_>>()
            .join("\n"),
    );
    for comment in store.comments(id).map_err(text)? {
        let at = view::format_datetime(comment.created_at);
        blocks.push(format!("{at}\n{}", comment.body));
    }
    blocks.retain(|block| !block.is_empty());
    Ok(blocks.join("\n\n") + "\n")
}

pub fn done(db: &Path, id: &str) -> Result<String, String> {
    let mut store = Store::open(db).map_err(text)?;
    store.ensure_self().map_err(text)?;
    let act = Act::Status {
        id: id.into(),
        status: Status::Completed,
        body: String::new(),
    };
    act::from_outside(&mut store, |s| act.run(s)).map_err(text)?;
    Ok(line(&store.task(id).map_err(text)?) + "\n")
}

fn message(words: &[String], piped: &str) -> Option<String> {
    let asked = words.join(" ");
    let parts = [asked.trim(), piped.trim_end()];
    let parts: Vec<&str> = parts.into_iter().filter(|p| !p.is_empty()).collect();
    (!parts.is_empty()).then(|| parts.join("\n\n"))
}

pub fn print(db: &Path, words: &[String]) -> Result<(), String> {
    let mut piped = String::new();
    let mut input = std::io::stdin();
    if !input.is_terminal() {
        input
            .read_to_string(&mut piped)
            .map_err(|e| e.to_string())?;
    }
    let message = message(words, &piped).ok_or(say!("送る内容を入力してください"))?;
    let mut store = readable(db)?;
    store.ensure_self().map_err(text)?;
    let bot = store.main_ai_bot().map_err(text)?.id;
    let closed = home::while_app_closed(db).map_err(|e| e.to_string())?;
    let app_open = closed.is_none();
    drop(closed);
    let answer = match app_open {
        true => ask_app(db, &bot, &message)?,
        false => ask_here(db, &mut store, &bot, &message)?,
    };
    println!("{answer}");
    Ok(())
}

fn refused(question: &str) {
    eprintln!(
        "{}",
        say!("許可が必要な操作は実行しません: {question}", question)
    );
}

fn ask_here(db: &Path, store: &mut Store, bot: &str, message: &str) -> Result<String, String> {
    let (out, inbox) = channel();
    let homes = malakt_ai::tools::skill_home().into_iter().collect();
    let minds = Minds::new(db, homes, out).map_err(text)?;
    let id = new_id();
    let mut chat = Chat::new(&id, bot);
    chat.own_ai(store);
    minds.say(&id, &mut chat, message)?;
    while chat.busy() {
        match inbox.recv_timeout(WAIT) {
            Ok(Msg::Fault(why)) => eprintln!("{why}"),
            Err(RecvTimeoutError::Disconnected) => break,
            _ => {}
        }
        minds.hear(&id, &mut chat, |chat| chat.save(store, db))?;
        if let State::Asking(question) = &chat.state {
            refused(question);
            minds.decide(&id, &mut chat, Decision::Deny)?;
            chat.state = State::Thinking;
        }
    }
    match &chat.state {
        State::Failed(why) => Err(why.clone()),
        _ => Ok(chat.answer().ok_or(say!("返事が空でした"))?.to_owned()),
    }
}

fn ask_app(db: &Path, bot: &str, message: &str) -> Result<String, String> {
    let gone = say!("アプリに接続できませんでした。もう一度送信してください");
    let (out, inbox) = channel();
    let mut desk = Desk::open(db, out);
    let id = new_id();
    let say = json!({"do": "say", "bot": bot, "chat": id, "text": message});
    let sent = desk.ask(say);
    let mut asked = Value::Null;
    loop {
        let told = match inbox.recv() {
            Ok(Msg::Desk(told)) => told,
            Ok(Msg::DeskGone) | Err(_) => return Err(gone.into()),
            Ok(_) => continue,
        };
        if told["event"] != "chat" {
            let ours = told["id"].as_u64().is_some_and(|n| n <= sent);
            match told["error"].as_str() {
                Some(why) if ours => return Err(why.to_owned()),
                _ => continue,
            }
        }
        if told["chat"] != id.as_str() {
            continue;
        }
        let ask = &told["asks"];
        if !ask.is_null() && ask["id"] != asked {
            asked = ask["id"].clone();
            refused(ask["text"].as_str().unwrap_or_default());
            desk.ask(json!({"do": "decide", "chat": id, "ask": asked, "answer": "deny"}));
        }
        if told["running"] == false {
            return answered(&told);
        }
    }
}

fn answered(told: &Value) -> Result<String, String> {
    if let Some(why) = told["failed"].as_str() {
        return Err(why.to_owned());
    }
    let answer = told["text"].as_str().unwrap_or_default();
    if !answer.is_empty() {
        return Ok(answer.to_owned());
    }
    let last = told["rows"].as_array().and_then(|rows| rows.last());
    let note = last.filter(|row| row["kind"] == "note");
    let note = note.and_then(|row| row["text"].as_str());
    Err(note.unwrap_or(say!("返事が空でした")).to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bot::tests::Desk as Room;

    fn words(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_owned()).collect()
    }

    #[test]
    fn what_is_piped_in_follows_the_words() {
        assert_eq!(message(&words(&["k3", "v8"]), ""), Some("k3 v8".into()));
        assert_eq!(message(&words(&["k3"]), "m8\n"), Some("k3\n\nm8".into()));
        assert_eq!(message(&[], "m8"), Some("m8".into()));
        assert_eq!(message(&[], "\n"), None);
    }

    #[test]
    fn a_task_is_listed_until_it_is_done() {
        let mut room = Room::new();
        let task = room
            .store
            .create_task(None, &malakt_core::TaskDraft::titled("q7xk2mvp"))
            .unwrap();
        let db = room.db();
        let open = format!("{}  q7xk2mvp\n", task.id);
        assert_eq!(list(&db, &[], "u").unwrap(), open);
        let closed = format!("{}  q7xk2mvp  [{}]\n", task.id, Status::Completed.label());
        assert_eq!(done(&db, &task.id).unwrap(), closed);
        assert_eq!(list(&db, &[], "u").unwrap(), "");
        assert_eq!(list(&db, &words(&["--all"]), "u").unwrap(), closed);
        assert_eq!(show(&db, &task.id).unwrap(), closed);
        assert_eq!(list(&db, &words(&["--w5t2"]), "u"), Err("u".into()));
    }

    #[test]
    fn a_locked_store_shows_and_changes_nothing() {
        let mut room = Room::new();
        let task = room
            .store
            .create_task(None, &malakt_core::TaskDraft::titled("q7xk2mvp"))
            .unwrap();
        lock::enable(&mut room.store).unwrap();
        let db = room.db();
        assert!(list(&db, &[], "u").is_err());
        assert!(show(&db, &task.id).is_err());
        assert!(done(&db, &task.id).is_err());
        assert!(room.store.task(&task.id).unwrap().status.is_open());
    }

    #[test]
    fn an_empty_reply_from_the_app_tells_its_last_note() {
        let told = json!({"text": "", "rows": [{"kind": "note", "text": "w5t2"}]});
        assert_eq!(answered(&told), Err("w5t2".into()));
        assert_eq!(answered(&json!({"text": "k5"})), Ok("k5".into()));
        let told = json!({"text": "k5", "failed": "m9z4q"});
        assert_eq!(answered(&told), Err("m9z4q".into()));
    }
}
