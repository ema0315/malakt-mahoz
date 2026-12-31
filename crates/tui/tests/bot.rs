use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use malakt_ai::talk::Decision;
use malakt_ai::watch::{Activity, Snapshot};
use malakt_ai::watched::{self, Watched};
use malakt_ai::{runs, MAX_TOOL_OUTPUT_CHARS};
use malakt_core::bots::AiBot;
use malakt_core::catch::{CatchPatch, Caught, Source};
use malakt_core::settings::WATCH;
use malakt_core::{chats, Store, TaskDraft};
use malakt_core::{Scope, Status, TaskFilter};
use malakt_tui::bot::{runs_here, Chat, Minds, State};
use malakt_tui::errand::{Errands, Eyes};
use malakt_tui::Msg;
use serde_json::{json, Value};

struct Desk {
    dir: tempfile::TempDir,
    store: Store,
}

impl Desk {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("q7.sqlite3")).unwrap();
        Self { dir, store }
    }

    fn db(&self) -> PathBuf {
        self.dir.path().join("q7.sqlite3")
    }
}

fn service(answers: Vec<(u16, Value)>) -> (String, std::thread::JoinHandle<Vec<Value>>) {
    use std::io::{BufRead, BufReader, Read, Write};
    let door = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", door.local_addr().unwrap());
    let served = std::thread::spawn(move || {
        let mut asked = Vec::new();
        for (status, answer) in answers {
            let (stream, _) = door.accept().unwrap();
            let mut reader = BufReader::new(stream);
            let mut size = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let line = line.trim().to_lowercase();
                if let Some(length) = line.strip_prefix("content-length:") {
                    size = length.trim().parse().unwrap();
                }
                if line.is_empty() {
                    break;
                }
            }
            let mut body = vec![0; size];
            reader.read_exact(&mut body).unwrap();
            asked.push(serde_json::from_slice(&body).unwrap());
            let text = answer.to_string();
            let head = format!(
                "HTTP/1.1 {status} q7\r\ncontent-type: application/json\r\n\
                 content-length: {}\r\nconnection: close\r\n\r\n",
                text.len()
            );
            let mut stream = reader.into_inner();
            stream.write_all((head + &text).as_bytes()).unwrap();
        }
        asked
    });
    (url, served)
}

fn says(text: &str) -> (u16, Value) {
    (200, json!({"choices": [{"message": {"content": text}}]}))
}

fn calls(name: &str, args: Value) -> (u16, Value) {
    let call = json!({"id": "c1", "type": "function",
        "function": {"name": name, "arguments": args.to_string()}});
    let message = json!({"content": null, "tool_calls": [call]});
    (200, json!({"choices": [{"message": message}]}))
}

fn seat(desk: &mut Desk, url: &str) -> AiBot {
    let bot = desk.store.ai_bots().unwrap().remove(0);
    let custom = json!([{"n": 3, "name": "w5t2", "url": url, "api": "openai"}]);
    let own = json!({&bot.id: {"provider": "custom-3", "model": "k3v8", "effort": "high"}});
    for (key, value) in [("ai.custom", custom), ("ai.bot.ai", own)] {
        let done = desk.store.set_setting(key, Some(&value.to_string()));
        done.unwrap();
    }
    bot
}

fn until_answered(
    desk: &mut Desk,
    minds: &Minds,
    inbox: &Receiver<Msg>,
    chat: &mut Chat,
    allow: bool,
) -> usize {
    let (db, mut asked) = (desk.db(), 0);
    while chat.busy() {
        let Msg::Bot(id) = inbox.recv_timeout(Duration::from_secs(2)).unwrap() else {
            continue;
        };
        let save = |chat: &mut Chat| chat.save(&mut desk.store, &db);
        minds.hear(&id, chat, save).unwrap();
        if let State::Asking(_) = chat.state {
            asked += 1;
            let answer = match allow {
                true => Decision::Allow,
                false => Decision::Deny,
            };
            minds.decide(&id, chat, answer).unwrap();
        }
    }
    asked
}

fn talk(desk: &mut Desk, url: &str, allow: bool) -> (Vec<Value>, usize) {
    let bot = seat(desk, url);
    let (out, inbox) = channel();
    let minds = Minds::new(&desk.db(), Vec::new(), out).unwrap();
    let mut chat = Chat::new("c4", &bot.id);
    minds.say("c4", &mut chat, "k3").unwrap();
    let asked = until_answered(desk, &minds, &inbox, &mut chat, allow);
    let saved = chats::load(&desk.store, "c4").unwrap().unwrap();
    assert_eq!(saved, chat.saved);
    (saved["turns"].as_array().unwrap()[1..].to_vec(), asked)
}

#[test]
fn a_check_in_becomes_a_chat_of_its_bot_and_a_notice_when_it_ends() {
    let mut desk = Desk::new();
    let (url, served) = service(vec![says("名前は\nまだ無い。")]);
    let id = seat(&mut desk, &url).id;
    let patch = malakt_core::bots::BotPatch {
        name: Some("q7xk2mvp".into()),
        check_in: Some(Some("09:00".into())),
        ..Default::default()
    };
    desk.store.update_ai_bot(&id, &patch).unwrap();
    let job = desk.store.begin_job("2026-07-11 09:00", runs_here);
    let (out, inbox) = channel();
    let minds = Minds::new(&desk.db(), Vec::new(), out).unwrap();
    let (mut chat, sent) = minds.begin("c4", job.unwrap().unwrap(), String::new());
    sent.unwrap();
    until_answered(&mut desk, &minds, &inbox, &mut chat, true);
    let asked = served.join().unwrap()[0].to_string();
    assert!(asked.contains(malakt_core::pulse::CHECK_IN_PROMPT));
    let first = &chat.items()[0];
    assert_eq!(
        (&first["k"], &first["t"]),
        (&json!("notice"), &json!("毎日の声かけ"))
    );
    assert_eq!(chat.title(), "q7xk2mvp: 毎日の声かけ");
    chat.end_job(&mut desk.store).unwrap();
    chat.end_job(&mut desk.store).unwrap();
    let told = desk.store.notices(10).unwrap();
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].text, "q7xk2mvp から");
    assert_eq!(told[0].excerpt, "名前は まだ無い。");
}

#[test]
fn a_reply_that_is_stopped_ends_the_thinking() {
    let mut desk = Desk::new();
    let door = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", door.local_addr().unwrap());
    let bot = seat(&mut desk, &url);
    let (out, inbox) = channel();
    let minds = Minds::new(&desk.db(), Vec::new(), out).unwrap();
    let mut chat = Chat::new("c4", &bot.id);
    minds.say("c4", &mut chat, "k3").unwrap();
    minds.stop("c4");
    until_answered(&mut desk, &minds, &inbox, &mut chat, true);
    assert!(!minds.running("c4"));
}

#[test]
fn a_message_sent_while_the_bot_thinks_is_answered_next() {
    let mut desk = Desk::new();
    let (url, served) = service(vec![says("m9z4q"), says("k5")]);
    let bot = seat(&mut desk, &url);
    let (out, inbox) = channel();
    let minds = Minds::new(&desk.db(), Vec::new(), out).unwrap();
    let mut chat = Chat::new("c4", &bot.id);
    minds.say("c4", &mut chat, "k3").unwrap();
    minds.say("c4", &mut chat, "w5t2").unwrap();
    until_answered(&mut desk, &minds, &inbox, &mut chat, true);
    let said = chat.items().iter().filter(|item| item["k"] == "assistant");
    let said: Vec<_> = said.map(|item| item["t"].as_str().unwrap()).collect();
    assert_eq!(said, ["m9z4q", "k5"]);
    assert!(chat.queued.is_empty());
    assert!(served.join().unwrap()[1].to_string().contains("w5t2"));
}

#[test]
fn a_message_sent_before_the_screen_hears_the_answer_keeps_the_answer() {
    let mut desk = Desk::new();
    let (url, served) = service(vec![says("m9z4q"), says("k5")]);
    let bot = seat(&mut desk, &url);
    let (out, inbox) = channel();
    let minds = Minds::new(&desk.db(), Vec::new(), out).unwrap();
    let mut chat = Chat::new("c4", &bot.id);
    minds.say("c4", &mut chat, "k3").unwrap();
    while minds.running("c4") {
        std::thread::sleep(Duration::from_millis(5));
    }
    minds.say("c4", &mut chat, "w5t2").unwrap();
    until_answered(&mut desk, &minds, &inbox, &mut chat, true);
    let said = chat.items().iter().filter(|item| item["k"] == "assistant");
    let said: Vec<_> = said.map(|item| item["t"].as_str().unwrap()).collect();
    assert_eq!(said, ["m9z4q", "k5"]);
    assert!(served.join().unwrap()[1].to_string().contains("m9z4q"));
}

fn add_task(desk: &mut Desk, description: String) -> String {
    let draft = malakt_core::TaskDraft {
        title: "m9z4q".into(),
        description,
        ..Default::default()
    };
    desk.store.create_task(None, &draft).unwrap().id
}

#[test]
fn a_bot_is_asked_with_its_own_model_and_depth() {
    let mut desk = Desk::new();
    let (url, served) = service(vec![says("m9z4q")]);
    let (turns, _) = talk(&mut desk, &url, true);
    assert_eq!(turns[0]["t"], "m9z4q");
    let asked = served.join().unwrap();
    assert_eq!(asked[0]["model"], "k3v8");
    assert_eq!(asked[0]["reasoning_effort"], "high");
}

#[test]
fn deleting_a_task_never_asks() {
    for auto in ["0", "1"] {
        let mut desk = Desk::new();
        let id = add_task(&mut desk, String::new());
        desk.store.set_setting("ai.auto_run", Some(auto)).unwrap();
        let (url, _) = service(vec![calls("delete_task", json!({"id": id})), says("k5")]);
        let (_, asked) = talk(&mut desk, &url, false);
        assert_eq!(asked, 0);
        assert!(desk.store.task(&id).is_err());
    }
}

#[test]
fn a_long_tool_output_keeps_only_its_end() {
    let mut desk = Desk::new();
    let id = add_task(&mut desk, "k".repeat(MAX_TOOL_OUTPUT_CHARS + 50));
    let (url, _) = service(vec![calls("get_task", json!({"id": id})), says("k5")]);
    let (turns, _) = talk(&mut desk, &url, true);
    let output = turns[1]["t"].as_str().unwrap();
    assert!(output.starts_with("（長いので先頭の"), "{output}");
    assert!(output.chars().count() < MAX_TOOL_OUTPUT_CHARS + 50);
}

struct Table {
    room: Desk,
    minds: Minds,
    out: Sender<Msg>,
    inbox: Receiver<Msg>,
    errands: Errands,
    at: Arc<Mutex<&'static str>>,
}

impl Table {
    fn new(url: &str) -> Self {
        let mut room = Desk::new();
        seat(&mut room, url);
        Self::of(room)
    }

    fn of(room: Desk) -> Self {
        let (out, inbox) = channel();
        let minds = Minds::new(&room.db(), Vec::new(), out.clone()).unwrap();
        let at = Arc::new(Mutex::new("2026-11-25T02:00:00Z"));
        let now = at.clone();
        let read = move |_: &Watched| {
            Ok(Snapshot {
                title: "k3vn8rtc".into(),
                state: "オープン".into(),
                events: vec![Activity {
                    at: (*now.lock().unwrap()).into(),
                    who: "h3nd8wzr".into(),
                    what: "コメント".into(),
                    body: "名前はまだ無い。".into(),
                }],
            })
        };
        let mut errands = Errands::default();
        errands.eyes = Eyes {
            read: Arc::new(read),
            me: Arc::new(|| None),
            key: Arc::new(|_| true),
        };
        Self {
            room,
            minds,
            out,
            inbox,
            errands,
            at,
        }
    }

    fn begin(&mut self) {
        let (db, store) = (self.room.db(), &mut self.room.store);
        let begun = self.errands.begin(store, &self.minds, &db, &self.out);
        begun.unwrap();
    }

    fn finish(&mut self) {
        self.begin();
        while self.errands.checking || self.errands.busy() {
            let db = self.room.db();
            let store = &mut self.room.store;
            match self.inbox.recv_timeout(Duration::from_secs(2)).unwrap() {
                Msg::Bot(id) => {
                    let heard = self.errands.hear(&id, store, &self.minds);
                    heard.transpose().unwrap();
                }
                Msg::Errand(told) => {
                    self.errands.told(told, store, &self.minds, &db).unwrap();
                }
                _ => {}
            }
            self.begin();
        }
    }

    fn catch(&mut self) {
        let store = &mut self.room.store;
        let rule = store.create_catch_rule("p2syj7").unwrap();
        let patch = CatchPatch {
            prompt: Some("吾輩は猫である。".into()),
            ..Default::default()
        };
        store.update_catch_rule(&rule.id, &patch).unwrap();
        store.set_setting(WATCH.key, Some("0")).unwrap();
        let caught = Caught {
            source: Source::Os,
            app: "v8kq3m".into(),
            title: "m9z4q".into(),
            body: "どこで生れたか".into(),
        };
        store.hear_catch(&caught).unwrap();
    }
}

#[test]
fn progress_on_a_link_of_a_task_is_given_to_the_main_bot_and_kept_in_the_runs() {
    let (url, served) = service(vec![says("k5")]);
    let mut table = Table::new(&url);
    let mut draft = TaskDraft::titled("w4n9zt");
    draft.urls = vec!["https://github.com/q7xk2m/t4hz9w/pull/7".into()];
    table.room.store.create_task(None, &draft).unwrap();
    table.finish();
    assert!(runs::all(&table.room.store).unwrap().is_empty());
    *table.at.lock().unwrap() = "2026-11-25T03:00:00Z";
    table.finish();
    assert!(runs::all(&table.room.store).unwrap().is_empty());
    let store = &mut table.room.store;
    store.set_setting(watched::LAST, Some("0")).unwrap();
    table.finish();
    assert!(served.join().unwrap()[0].to_string().contains("w4n9zt"));
    let kept = runs::all(&table.room.store).unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0]["kind"], "watch");
    assert_eq!(kept[0]["tasks"][0]["title"], "w4n9zt");
    assert_eq!(kept[0]["items"][0]["t"], "k5");
}

#[test]
fn a_caught_notification_is_given_to_the_main_bot_which_deletes_without_asking() {
    let mut desk = Desk::new();
    let id = add_task(&mut desk, String::new());
    let delete = calls("delete_task", json!({"id": id}));
    let (url, served) = service(vec![delete, says("k5")]);
    seat(&mut desk, &url);
    let mut table = Table::of(desk);
    table.catch();
    table.finish();
    let asked = served.join().unwrap();
    assert!(asked[0].to_string().contains("どこで生れたか"));
    assert!(table.room.store.task(&id).is_err());
    assert!(table.room.store.catch_jobs().unwrap().is_empty());
    assert_eq!(runs::all(&table.room.store).unwrap()[0]["kind"], "catch");
}

#[test]
fn a_task_the_bot_adds_waits_for_the_user_and_the_kept_chat_goes_on_when_loaded_again() {
    let mut desk = Desk::new();
    let (url, served) = service(vec![
        calls("create_task", json!({"title": "m3vd8wpa"})),
        says("k5"),
        says("k7"),
    ]);
    let bot = seat(&mut desk, &url);
    let (out, inbox) = channel();
    let minds = Minds::new(&desk.db(), Vec::new(), out).unwrap();
    let mut chat = Chat::new("c4", &bot.id);
    minds.say("c4", &mut chat, "k3").unwrap();
    until_answered(&mut desk, &minds, &inbox, &mut chat, true);
    let made = desk
        .store
        .tasks(Scope::All, &TaskFilter::default())
        .unwrap();
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].title, "m3vd8wpa");
    assert!(made[0].status.is_open());

    desk.store
        .set_status_as(&made[0].id, Status::Completed, None)
        .unwrap();
    let saved = chats::load(&desk.store, "c4").unwrap().unwrap();
    let (out, inbox) = channel();
    let minds = Minds::new(&desk.db(), Vec::new(), out).unwrap();
    let mut chat = Chat::load(&bot.id, saved);
    minds.say("c4", &mut chat, "w5t2").unwrap();
    until_answered(&mut desk, &minds, &inbox, &mut chat, true);

    let asked = served.join().unwrap();
    let resent = asked[2].to_string();
    assert!(resent.contains("- ok create_task title=m3vd8wpa"));
    assert_eq!(resent.matches("m3vd8wpa").count(), 1);
    assert!(asked[2].to_string().contains("k3"));
    assert!(asked[2].to_string().contains("k5"));
    let said: Vec<_> = chat
        .items()
        .iter()
        .filter(|item| item["k"] == "assistant" || item["k"] == "user")
        .map(|item| item["t"].as_str().unwrap())
        .collect();
    assert_eq!(said, ["k3", "k5", "w5t2", "k7"]);
}

#[test]
fn a_comment_written_on_a_task_the_bot_added_reaches_the_bot_when_the_kept_chat_goes_on() {
    let mut desk = Desk::new();
    let (url, _) = service(vec![
        calls("create_task", json!({"title": "m3vd8wpa"})),
        says("k5"),
    ]);
    let bot = seat(&mut desk, &url);
    let (out, inbox) = channel();
    let minds = Minds::new(&desk.db(), Vec::new(), out).unwrap();
    let mut chat = Chat::new("c4", &bot.id);
    minds.say("c4", &mut chat, "r6tw2c").unwrap();
    until_answered(&mut desk, &minds, &inbox, &mut chat, true);
    let made = desk
        .store
        .tasks(Scope::All, &TaskFilter::default())
        .unwrap();
    assert_eq!(made.len(), 1);
    let task = made[0].id.clone();
    desk.store.add_comment(&task, None, "w5t2n6").unwrap();

    let (url, served) = service(vec![calls("get_task", json!({"id": task})), says("k7")]);
    seat(&mut desk, &url);
    let saved = chats::load(&desk.store, "c4").unwrap().unwrap();
    let (out, inbox) = channel();
    let minds = Minds::new(&desk.db(), Vec::new(), out).unwrap();
    let mut chat = Chat::load(&bot.id, saved);
    minds.say("c4", &mut chat, "b8wd4k").unwrap();
    until_answered(&mut desk, &minds, &inbox, &mut chat, true);

    let asked = served.join().unwrap();
    assert!(asked[1].to_string().contains("r6tw2c"));
    assert!(asked[1].to_string().contains("w5t2n6"));
    let said: Vec<_> = chat
        .items()
        .iter()
        .filter(|item| item["k"] == "assistant" || item["k"] == "user")
        .map(|item| item["t"].as_str().unwrap())
        .collect();
    assert_eq!(said, ["r6tw2c", "k5", "b8wd4k", "k7"]);
}
