mod common;

use common::far::{alone, until, Far};
use common::service::{linked, native, serve, stop, watch, web, Values};
use malakt_core::repeat::Rule;
use malakt_core::routine::Routine;
use malakt_core::Store;
use malakt_link::Keys;
use malakt_mobile::{ask, conversation};
use malakt_screens::native::conversation as opened;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard};
use std::time::Duration;

const CUT: &str = "中止しました。";

struct Room {
    s: Store,
    bot: String,
    values: Values,
    far: Far,
    replies: Arc<Mutex<VecDeque<Value>>>,
    seen: Arc<Mutex<Vec<Value>>>,
    dir: tempfile::TempDir,
    _one: MutexGuard<'static, ()>,
}

fn room() -> Room {
    room_in(
        tempfile::tempdir().unwrap(),
        Store::open_in_memory().unwrap(),
    )
}

fn saved_room() -> Room {
    let dir = tempfile::tempdir().unwrap();
    let s = Store::open(dir.path().join("x6r82k")).unwrap();
    room_in(dir, s)
}

fn room_in(dir: tempfile::TempDir, mut s: Store) -> Room {
    let one = alone();
    let far = Far::start("p7a2b4");
    let bot = s.create_ai_bot("t6wy8k", "").unwrap().id;
    s.set_setting("mobile.pcs", Some(&json!([far.row()]).to_string()))
        .unwrap();
    let replies: Arc<Mutex<VecDeque<Value>>> = Arc::default();
    let seen: Arc<Mutex<Vec<Value>>> = Arc::default();
    let (given, asked) = (replies.clone(), seen.clone());
    let endpoint = serve(move |body| {
        asked.lock().unwrap().push(body["messages"].clone());
        let next = given.lock().unwrap().pop_front();
        next.unwrap()
    });
    let secret = Keys::generate().unwrap().text();
    let values = [
        ("pcSecret", secret.as_str()),
        ("provider", "local"),
        ("endpoint", &endpoint),
        ("model", "k27bz"),
        ("message", "吾輩は猫である。"),
    ];
    Room {
        s,
        bot,
        values: Values::from(values.map(|(key, value)| (key.to_owned(), value.to_owned()))),
        far,
        replies,
        seen,
        dir,
        _one: one,
    }
}

impl Room {
    fn path(&self) -> PathBuf {
        self.dir.path().join("x6r82k")
    }

    fn open(&self) -> Value {
        conversation(&self.s, &self.bot, None).unwrap()
    }

    fn values_for(&self, chat: &Value) -> Values {
        let mut values: Values = serde_json::from_value(chat["values"].clone()).unwrap();
        values.extend(self.values.clone());
        values
    }

    fn say(&mut self, replies: &[Value]) -> (Value, Vec<Value>) {
        let original = self.open();
        self.say_in(original, replies)
    }

    fn say_in(&mut self, original: Value, replies: &[Value]) -> (Value, Vec<Value>) {
        let values = self.values_for(&original);
        self.replies.lock().unwrap().extend(replies.iter().cloned());
        let done = ask(&mut self.s, original, values, &web()).unwrap();
        let seen = std::mem::take(&mut *self.seen.lock().unwrap());
        (done, seen)
    }

    fn ran(&self) -> Vec<Value> {
        self.far.ran()
    }

    fn routine(&mut self) -> Routine {
        self.values.insert("unattended".into(), "true".into());
        let rule = Rule {
            time: Some("00:00".into()),
            ..Rule::daily("2020-01-01")
        };
        let now = "2019-12-31 00:00";
        self.s
            .create_routine(None, Some(&self.bot), "k3vn8rtc", Some(&rule), now)
            .unwrap()
    }

    fn open_routine(&self, made: &Routine) -> Value {
        opened(&self.s, &self.bot, None, None, Some(&made.id)).unwrap()
    }
}

fn id_of(chat: &Value) -> String {
    chat["id"].as_str().unwrap().to_owned()
}

fn decide(chat: &str, ask: u64, answer: &str) -> Value {
    linked(json!({"link": "decide", "chat": chat, "ask": ask, "answer": answer}))
}

fn rest(now: bool) {
    linked(json!({"link": "rest", "now": now}));
}

fn answers(chat: &str, answers: &[&str]) -> Vec<Value> {
    let mut asked = Vec::new();
    let mut after = 0;
    for answer in answers {
        loop {
            let seen = watch(chat, after);
            after = seen["revision"].as_u64().unwrap();
            if !seen["asks"].is_null() {
                asked.push(seen["asks"].clone());
                let done = decide(chat, seen["asks"]["id"].as_u64().unwrap(), answer);
                assert!(done.get("error").is_none(), "{done}");
                after += 1;
                break;
            }
        }
    }
    asked
}

fn delegate(tools: &[&str]) -> Value {
    json!({"tool": "delegate", "args": {"tools": tools}})
}

fn shell(command: &str) -> Value {
    json!({"tool": "run_shell", "args": {"command": command, "explain": "q7xk2mvp"}})
}

fn terminal(args: Value) -> Value {
    json!({"tool": "terminal", "args": args})
}

#[test]
fn a_bot_reads_slack_on_the_pc_without_being_asked_about() {
    let mut room = room();
    let url = "https://q7xk2mvp.slack.com/archives/C8K3VQ7XWD/p1738261904573826";
    let call = json!({"tool": "slack_fetch", "args": {"url": url}});
    let (chat, seen) = room.say(&[
        delegate(&["slack_fetch"]),
        call,
        json!("q7"),
        json!("書生という人間"),
    ]);
    assert_eq!(room.ran()[0]["name"], "slack_fetch");
    assert_eq!(room.ran()[0]["args"]["url"], url);
    let guide = seen[1][0].to_string();
    for told in ["p7a2b4", "run_shell", "slack_fetch"] {
        assert!(guide.contains(told), "{told}: {guide}");
    }
    assert!(seen[2].to_string().contains("薄暗いじめじめした所"));
    let row = &chat["history"][1];
    assert_eq!(row["t"], format!("Slack から取得: {url}"));
    assert_eq!(row["s"], "done");
}

#[test]
fn a_talk_of_an_ai_cli_stays_in_the_chat_and_opens_again_by_its_id() {
    let mut room = room();
    room.s.set_setting("ai.auto_run", Some("1")).unwrap();
    let read = terminal(json!({"action": "read", "id": 4, "session": "h4n8wz2k"}));
    let (chat, seen) = room.say(&[read.clone(), read, json!("書生という人間")]);
    let runs: Vec<&Value> = chat["history"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["k"] == "agent")
        .map(|row| &row["run"])
        .collect();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0]["id"], "h4n8wz2k");
    assert!(!seen[0].to_string().contains("h4n8wz2k"));
    let open = terminal(json!({"action": "open", "resume": "h4n8wz2k"}));
    let next = conversation(&room.s, &room.bot, Some(&id_of(&chat))).unwrap();
    let (next, seen) = room.say_in(next, &[open, json!("ニャーニャー")]);
    let asked = seen[0].as_array().unwrap().last().unwrap()["content"].clone();
    assert!(asked
        .as_str()
        .unwrap()
        .contains("codex の h4n8wz2k（/q7xk2m）"));
    assert_eq!(room.ran()[2]["runs"], json!([runs[0]]));
    let rows = next["history"].as_array().unwrap();
    assert!(rows
        .iter()
        .any(|row| row["t"] == "ターミナルを開く: h4n8wz2k"));
}

#[test]
fn a_bot_runs_commands_on_the_pc_one_after_another_once_they_are_allowed() {
    let mut room = room();
    let original = room.open();
    assert_eq!(original["values"]["pc"], room.far.id.as_str());
    let id = id_of(&original);
    let user = std::thread::spawn({
        let id = id.clone();
        move || answers(&id, &["allow", "always", "deny"])
    });
    let (chat, seen) = room.say_in(
        original,
        &[
            shell("git status"),
            json!(["薄暗いじめじめ", shell("gh pr list")]),
            json!(["ニャーニャー", shell("git log")]),
            terminal(json!({"action": "open", "command": "claude", "explain": "q7xk2mvp"})),
            terminal(json!({"action": "list"})),
            json!("書生という人間"),
        ],
    );
    let asked = user.join().unwrap();
    let text = asked[0]["text"].as_str().unwrap();
    assert!(
        text.starts_with("q7xk2mvp") && text.ends_with("git status"),
        "{text}"
    );
    assert_eq!(asked[0]["pc"], "p7a2b4");
    let text = asked[1]["text"].as_str().unwrap();
    assert!(
        text.starts_with("q7xk2mvp") && text.ends_with("gh pr list"),
        "{text}"
    );
    let text = asked[2]["text"].as_str().unwrap();
    assert!(
        text.starts_with("q7xk2mvp") && text.ends_with("ターミナルを開く: claude"),
        "{text}"
    );
    let ran: Vec<Value> = room.ran().iter().map(|ask| ask["args"].clone()).collect();
    assert_eq!(
        ran,
        [
            json!({"command": "git status", "explain": "q7xk2mvp"}),
            json!({"command": "gh pr list", "explain": "q7xk2mvp"}),
            json!({"command": "git log", "explain": "q7xk2mvp"}),
            json!({"action": "list"}),
        ]
    );
    assert_eq!(room.ran()[0]["bot"]["id"], room.bot.as_str());
    let result = seen[1].as_array().unwrap().last().unwrap()["content"].clone();
    assert!(result.as_str().unwrap().contains("名前はまだ無い。"));
    let result = seen[4].as_array().unwrap().last().unwrap()["content"].clone();
    assert!(result.as_str().unwrap().contains("拒否"));
    let rows: Vec<(&str, &str)> = chat["history"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| (row["k"].as_str().unwrap(), row["t"].as_str().unwrap()))
        .collect();
    assert_eq!(
        rows,
        [
            ("user", "吾輩は猫である。"),
            ("tool", "コマンドを実行: git status"),
            ("assistant", "薄暗いじめじめ"),
            ("tool", "コマンドを実行: gh pr list"),
            ("assistant", "ニャーニャー"),
            ("tool", "コマンドを実行: git log"),
            ("tool", "ターミナルを開く: claude"),
            ("tool", "ターミナルの一覧を取得"),
            ("assistant", "書生という人間"),
        ]
    );
    assert_eq!(chat["history"][6]["s"], "denied");
    assert_eq!(watch(&id, 0)["running"], false);
    let next = conversation(&room.s, &room.bot, Some(&id)).unwrap();
    let (_, seen) = room.say_in(next, &[json!("ok")]);
    assert_eq!(seen[0].as_array().unwrap().len(), 4);
}

#[test]
fn scheduled_runs_use_commands_without_asking() {
    let mut room = room();
    for (key, value) in [("unattended", "true"), ("jobPlace", "q7xk2m")] {
        room.values.insert(key.into(), value.into());
    }
    let (chat, _) = room.say(&[shell("git status"), json!("ok")]);
    assert_eq!(chat["history"][1]["s"], "done");
    assert_eq!(room.ran().len(), 1);
}

#[test]
fn stopping_while_a_command_waits_for_an_answer_keeps_what_was_done() {
    let mut room = room();
    let original = room.open();
    let (path, id) = (room.path(), id_of(&original));
    let user = std::thread::spawn(move || {
        until("確認が出る", || !watch(&id, 0)["asks"].is_null());
        stop(&path, &id);
    });
    let (chat, _) = room.say_in(original, &[shell("git status")]);
    user.join().unwrap();
    assert!(room.ran().is_empty());
    assert_eq!(chat["history"][2]["t"], CUT);
}

#[test]
fn a_new_message_ends_the_reply_before_it() {
    let mut room = saved_room();
    let made = room.routine();
    let original = room.open_routine(&made);
    let next_values = room.values_for(&original);
    let replies = room.replies.clone();
    replies.lock().unwrap().push_back(json!("名前はまだ無い。"));
    let (path, chat) = (room.path(), original.clone());
    let (tell, told) = mpsc::channel();
    let endpoint = serve({
        let values = next_values.clone();
        move |_| {
            stop(&path, &id_of(&chat));
            let mut again = Store::open(&path).unwrap();
            let next = ask(&mut again, chat.clone(), values.clone(), &web());
            tell.send(next.unwrap()).unwrap();
            shell("git status")
        }
    });
    let mut values = next_values;
    values.insert("endpoint".into(), endpoint);
    let ended = ask(&mut room.s, original, values, &web());
    let next = told.recv().unwrap();
    assert_eq!(
        ended.unwrap_err().to_string(),
        malakt_words::tell(malakt_mobile::pc::STOPPED)
    );
    assert!(room.ran().is_empty());
    assert_eq!(next["history"][1]["t"], "名前はまだ無い。");
}

#[test]
fn an_answer_is_taken_only_by_the_question_it_was_given_to() {
    let mut room = room();
    let original = room.open();
    let id = id_of(&original);
    let user = std::thread::spawn(move || {
        let first = answers(&id, &["deny"])[0]["id"].as_u64().unwrap();
        until("次の確認", || !watch(&id, 0)["asks"].is_null());
        assert!(decide(&id, first, "allow")["error"].is_string());
        answers(&id, &["allow"]);
    });
    let replies = [shell("git status"), shell("git log"), json!("ok")];
    room.say_in(original, &replies);
    user.join().unwrap();
    let ran = room.ran();
    assert_eq!(ran.len(), 1);
    assert_eq!(ran[0]["args"]["command"], "git log");
}

#[test]
fn a_command_always_allowed_on_one_pc_is_asked_on_another() {
    let mut room = room();
    let other = Far::start("n5c8vr");
    let id = id_of(&room.open());
    for far in [&room.far, &other].map(|far| far.row()) {
        let only = json!([far]).to_string();
        room.s.set_setting("mobile.pcs", Some(&only)).unwrap();
        let original = conversation(&room.s, &room.bot, Some(&id)).unwrap();
        assert_eq!(original["values"]["pc"], far["id"]);
        let user = std::thread::spawn({
            let id = id.clone();
            move || answers(&id, &["always"])
        });
        let replies = [shell("git status"), shell("git log"), json!("ok")];
        room.say_in(original, &replies);
        let asked = user.join().unwrap();
        let text = asked[0]["text"].as_str().unwrap();
        assert!(text.starts_with("q7xk2mvp") && text.ends_with("git status"));
    }
    assert_eq!((room.ran().len(), other.ran().len()), (2, 2));
}

fn stopped_on_the_pc(away: bool) {
    let mut room = room();
    room.s.set_setting("ai.auto_run", Some("1")).unwrap();
    room.far.front.hold.store(true, Ordering::SeqCst);
    let front = room.far.front.clone();
    rest(false);
    let original = room.open();
    let (path, id) = (room.path(), id_of(&original));
    let mut far = std::mem::replace(&mut room.far, Far::start("n5c8vr"));
    let user = std::thread::spawn(move || {
        until("コマンドが届く", || !far.ran().is_empty());
        if away {
            far.closes();
        }
        stop(&path, &id);
        if away {
            std::thread::sleep(Duration::from_millis(300));
            far.opens();
        }
        far
    });
    let (chat, _) = room.say_in(original, &[shell("git status")]);
    let _far = user.join().unwrap();
    assert_eq!(chat["history"][1]["d"], "中止しました");
    assert_eq!(chat["history"][2]["t"], CUT);
    let ran = front.ran.lock().unwrap().clone();
    assert_eq!(ran.len(), 1);
    assert_eq!(front.stops.lock().unwrap()[0], ran[0]["call"]);
}

#[test]
fn a_stop_reaches_the_pc() {
    stopped_on_the_pc(false);
}

#[test]
fn a_stop_reaches_the_pc_even_if_it_was_away() {
    stopped_on_the_pc(true);
}

fn asked_again_after(cut: impl Fn(&Far) + Send + 'static) {
    let mut room = room();
    room.s.set_setting("ai.auto_run", Some("1")).unwrap();
    room.far.front.hold.store(true, Ordering::SeqCst);
    let far = std::mem::replace(&mut room.far, Far::start("n5c8vr"));
    let user = std::thread::spawn(move || {
        until("コマンドが届く", || !far.ran().is_empty());
        far.front.hold.store(false, Ordering::SeqCst);
        cut(&far);
        far
    });
    let (chat, _) = room.say(&[shell("git status"), json!("ok")]);
    let ran = user.join().unwrap().ran();
    assert_eq!(chat["history"][1]["s"], "done");
    assert_eq!(ran.len(), 2);
    assert_eq!(ran[0]["again"], Value::Null);
    assert_eq!(ran[1]["again"], true);
    assert_eq!(ran[0]["call"], ran[1]["call"]);
}

#[test]
fn a_command_cut_off_by_the_pc_is_asked_for_again_and_not_as_a_new_one() {
    asked_again_after(Far::cuts);
}

#[test]
fn a_command_cut_off_by_a_resting_phone_is_asked_for_again_and_not_as_a_new_one() {
    asked_again_after(|_| rest(true));
}

#[test]
fn a_pc_removed_on_the_phone_runs_nothing_more_for_a_reply_in_progress() {
    let mut room = saved_room();
    let made = room.routine();
    let original = room.open_routine(&made);
    room.far.front.hold.store(true, Ordering::SeqCst);
    let front = room.far.front.clone();
    let (path, id) = (room.path(), room.far.id.clone());
    let user = std::thread::spawn(move || {
        until("コマンドが届く", || {
            !front.ran.lock().unwrap().is_empty()
        });
        front.hold.store(false, Ordering::SeqCst);
        native(
            &path,
            json!({"action": "pc", "command": "forget", "id": id}),
        );
    });
    let replies = [shell("git status"), shell("git log"), json!("ok")];
    let (chat, _) = room.say_in(original, &replies);
    user.join().unwrap();
    let removed = malakt_words::tell(malakt_mobile::pc::UNLINKED);
    assert_eq!(chat["history"][1]["d"], removed);
    assert_eq!(chat["history"][2]["d"], removed);
    let ran = room.ran();
    assert_eq!(ran.len(), 1);
    assert_eq!(room.far.front.stops.lock().unwrap()[0], ran[0]["call"]);
    let left = linked(json!({"link": "wait", "id": room.far.id}));
    assert_eq!(
        left["error"],
        malakt_words::tell(malakt_mobile::pc::OFFLINE)
    );
}

#[test]
fn a_routine_started_twice_runs_its_commands_once() {
    let mut room = saved_room();
    let made = room.routine();
    let [first, second] = [(); 2].map(|()| room.open_routine(&made));
    let values = room.values_for(&second);
    room.say_in(first, &[shell("git status"), json!("ok")]);
    let replies = [shell("git status"), json!("ok")];
    room.replies.lock().unwrap().extend(replies);
    let mut again = Store::open(room.path()).unwrap();
    let late = ask(&mut again, second, values, &web());
    assert_eq!(
        late.unwrap_err().to_string(),
        malakt_words::tell(malakt_mobile::pc::DONE_ALREADY)
    );
    assert_eq!(room.ran().len(), 1);
}

#[test]
fn a_routine_is_counted_as_done_from_its_first_command_on_the_pc() {
    let mut room = saved_room();
    let made = room.routine();
    let (path, id) = (room.path(), made.id.clone());
    let next = move || {
        let all = Store::open(&path).unwrap().all_routines().unwrap();
        all.into_iter().find(|r| r.id == id).unwrap().next_at
    };
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let started = AtomicBool::new(false);
    let endpoint = serve({
        let (seen, next) = (seen.clone(), next.clone());
        move |_| {
            seen.lock().unwrap().push(next());
            match started.swap(true, Ordering::SeqCst) {
                false => shell("git status"),
                true => json!("ok"),
            }
        }
    });
    room.values.insert("endpoint".into(), endpoint);
    let original = room.open_routine(&made);
    room.say_in(original, &[]);
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen[0], made.next_at);
    assert!(seen[1] > made.next_at);
    assert_eq!(next(), seen[1]);
}

#[test]
fn a_bot_uses_the_pc_that_is_reached_and_else_the_one_added_last() {
    let mut room = saved_room();
    let pc = |room: &Room| room.open()["values"]["pc"].clone();
    assert_eq!(pc(&room), room.far.id.as_str());
    let mut other = room.far.row();
    other["id"] = json!("n5c8vr");
    other["added"] = json!(2);
    let both = json!([other, room.far.row()]).to_string();
    room.s.set_setting("mobile.pcs", Some(&both)).unwrap();
    assert_eq!(pc(&room), "n5c8vr");
    let secret = &room.values["pcSecret"];
    let open = json!({"action": "pc", "command": "open", "id": room.far.id, "secret": secret, "lock": true});
    native(&room.path(), open);
    until("PC につながる", || pc(&room) == room.far.id.as_str());
    room.s
        .set_setting("mobile.pcs", Some(&json!([other]).to_string()))
        .unwrap();
    assert_eq!(pc(&room), "n5c8vr");
}

#[test]
fn a_task_with_a_slack_link_is_arranged_with_what_the_pc_reads_there() {
    let mut room = saved_room();
    let mut draft = malakt_core::TaskDraft::titled("w4n9zt");
    draft.description = "https://q7xk2mvp.slack.com/archives/C8K3VQ7XWD/p1738261904573826".into();
    let task = room.s.create_task(None, &draft).unwrap().id;
    room.values.insert("token".into(), String::new());
    room.s.set_setting("ai.arrange", Some("1")).unwrap();
    room.replies.lock().unwrap().push_back(json!("ok"));
    let arrange = json!({"action": "arrange", "id": task, "values": room.values});
    native(&room.path(), arrange);
    let seen = room.seen.lock().unwrap().clone();
    assert!(
        seen[0].to_string().contains("薄暗いじめじめした所"),
        "{seen:?}"
    );
}
