mod common;

use common::far::{alone, ran_in_its_own_process, until, Far};
use malakt_core::Store;
use malakt_link::Keys;
use malakt_mobile::{ask, busy, conversation, request, Client};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::MutexGuard;

type Values = BTreeMap<String, String>;

struct Room {
    s: Store,
    bot: String,
    v: Values,
    far: Far,
    dir: tempfile::TempDir,
    _one: MutexGuard<'static, ()>,
}

fn room() -> Room {
    let one = alone();
    let far = Far::start("p7a2b4");
    let dir = tempfile::tempdir().unwrap();
    let mut s = Store::open(dir.path().join("x6r82k")).unwrap();
    let bot = s.create_ai_bot("t6wy8k", "").unwrap().id;
    s.set_setting("mobile.pcs", Some(&json!([far.row()]).to_string()))
        .unwrap();
    let secret = Keys::generate().unwrap().text();
    let v = [
        ("pcSecret", secret.as_str()),
        ("endpoint", "acp://pc"),
        ("provider", "claude-code"),
        ("token", ""),
        ("model", "default"),
        ("message", "吾輩は猫である。"),
        ("include", "false"),
    ];
    Room {
        s,
        bot,
        v: Values::from(v.map(|(key, value)| (key.to_owned(), value.to_owned()))),
        far,
        dir,
        _one: one,
    }
}

impl Room {
    fn path(&self) -> PathBuf {
        self.dir.path().join("x6r82k")
    }

    fn call(&self, mut action: Value) -> Value {
        action["op"] = json!("native");
        let mut client = Client::open(self.path()).unwrap();
        serde_json::from_str(&client.call(&action.to_string())).unwrap()
    }

    fn native(&self, action: Value) -> Value {
        let done = self.call(action);
        assert!(done.get("error").is_none(), "{done}");
        done
    }

    fn models(&self) -> Value {
        self.native(json!({"action": "acp", "values": self.v}))
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        self.call(json!({"action": "pc", "command": "forget", "id": self.far.id}));
    }
}

fn linked(ask: Value) -> Value {
    serde_json::from_str(&request("", &ask.to_string())).unwrap()
}

fn watch(chat: &str, after: u64) -> Value {
    linked(json!({"link": "watch", "chat": chat, "after": after}))
}

#[test]
fn the_models_and_the_answer_come_from_the_agent_of_the_chosen_pc() {
    if ran_in_its_own_process() {
        return;
    }
    let mut room = room();
    let chosen = json!({"pc": room.far.id, "shell": "w8dk3r", "name": "n4rj9w"});
    room.s
        .set_setting("mobile.pc.shell", Some(&chosen.to_string()))
        .unwrap();
    let listed = room.models();
    assert_eq!(listed["models"][0]["id"], "y9fz3wqd");
    assert_eq!(room.far.ran()[0]["model"], "");
    assert_eq!(room.far.ran()[0]["fresh"], false);
    room.v.insert("model".into(), "y9fz3wqd".into());
    room.v.insert("effort".into(), "ultra".into());
    let chat = conversation(&room.s, &room.bot, None).unwrap();
    let web = ureq::Agent::new_with_defaults();
    let chat = ask(&mut room.s, chat, room.v.clone(), &web).unwrap();
    assert_eq!(chat["history"][1]["t"], "名前はまだ無い。");
    let sent = &room.far.ran()[1];
    assert_eq!(
        [
            &sent["agent"],
            &sent["shell"],
            &sent["model"],
            &sent["effort"]
        ],
        ["claude-code", "w8dk3r", "y9fz3wqd", "ultra"]
    );
    let asked = sent["prompt"].as_str().unwrap();
    assert!(asked.contains("# これまでの会話\n## ユーザー\n吾輩は猫である。"));
    assert!(asked.ends_with("\n\n## アシスタント\n"));
    ask(&mut room.s, chat, room.v.clone(), &web).unwrap();
    let prompt = room.far.ran()[2]["prompt"].clone();
    assert!(prompt
        .as_str()
        .unwrap()
        .contains("## アシスタント\n名前はまだ無い。\n\n## ユーザー\n吾輩は猫である。"));
}

#[test]
fn a_pc_stays_linked_after_a_reply_and_its_agents_are_listed() {
    if ran_in_its_own_process() {
        return;
    }
    let mut room = room();
    let chat = conversation(&room.s, &room.bot, None).unwrap();
    let web = ureq::Agent::new_with_defaults();
    ask(&mut room.s, chat, room.v.clone(), &web).unwrap();
    assert!(!busy());
    let listed = room.native(json!({"action": "pc", "command": "list"}));
    assert_eq!(listed["pcs"][0]["state"], "open");
    assert_eq!(listed["pcs"][0]["agents"][0]["name"], "k3vn8rtc");
}

#[test]
fn a_setting_of_a_model_is_kept_and_told_to_the_agent_with_the_message() {
    if ran_in_its_own_process() {
        return;
    }
    let mut room = room();
    room.v.insert("model".into(), "y9fz3wqd".into());
    room.native(json!({"action": "model_param", "provider": "claude-code",
        "model": "y9fz3wqd", "id": "fast", "value": "on"}));
    let listed = room.models();
    assert_eq!(listed["models"][0]["controls"][0]["value"], "on");
    assert_eq!(listed["models"][0]["controls"][0]["usual"], "off");
    let chat = conversation(&room.s, &room.bot, None).unwrap();
    let web = ureq::Agent::new_with_defaults();
    ask(&mut room.s, chat, room.v.clone(), &web).unwrap();
    assert_eq!(room.far.ran()[1]["settings"], json!({"fast": "on"}));
}

#[test]
fn the_text_is_shown_while_the_agent_answers_and_stopping_ends_it() {
    if ran_in_its_own_process() {
        return;
    }
    let room = room();
    room.far.front.hold.store(true, Ordering::SeqCst);
    let chat = conversation(&room.s, &room.bot, None).unwrap();
    let id = chat["id"].as_str().unwrap().to_owned();
    let path = room.dir.path().join("x6r82k");
    let v = room.v.clone();
    let saying = std::thread::spawn(move || {
        let mut s = Store::open(path).unwrap();
        let web = ureq::Agent::new_with_defaults();
        ask(&mut s, chat, v, &web).unwrap()
    });
    until("途中の文が出る", || {
        watch(&id, 0)["text"] == "吾輩は"
    });
    assert!(busy());
    room.native(json!({"action": "stop", "id": id}));
    let chat = saying.join().unwrap();
    assert!(told(&chat).last().unwrap().starts_with("中止しました"));
    until("エージェントが止まる", || {
        room.far.front.stops.lock().unwrap().len() == 1
    });
    let after = watch(&id, 0);
    assert_eq!(
        [&after["running"], &after["text"]],
        [&json!(false), &json!("")]
    );
    room.far.front.hold.store(false, Ordering::SeqCst);
}

#[test]
fn an_agent_that_ends_midway_leaves_the_message_its_text_and_the_reason_in_the_chat() {
    if ran_in_its_own_process() {
        return;
    }
    let mut room = room();
    *room.far.front.fails.lock().unwrap() = Some("b4hq9n\nk7vd2x".into());
    let chat = conversation(&room.s, &room.bot, None).unwrap();
    let id = chat["id"].as_str().unwrap().to_owned();
    let web = ureq::Agent::new_with_defaults();
    ask(&mut room.s, chat, room.v.clone(), &web).unwrap();
    let chat = conversation(&room.s, &room.bot, Some(&id)).unwrap();
    assert_eq!(told(&chat), ["吾輩は猫である。", "吾輩は", "b4hq9n"]);
    assert_eq!(chat["history"][2]["k"], "error");
    *room.far.front.fails.lock().unwrap() = None;
    let chat = ask(&mut room.s, chat, room.v.clone(), &web).unwrap();
    assert_eq!(chat["history"][4]["t"], "名前はまだ無い。");
    let prompt = room.far.ran()[1]["prompt"].clone();
    let prompt = prompt.as_str().unwrap();
    assert!(prompt.contains("吾輩は") && !prompt.contains("b4hq9n"));
}

#[test]
fn asking_for_the_models_again_reads_them_anew_on_the_pc() {
    if ran_in_its_own_process() {
        return;
    }
    let mut room = room();
    room.v.insert("fresh".into(), "true".into());
    room.models();
    assert_eq!(room.far.ran()[0]["fresh"], true);
}

#[test]
fn a_pc_removed_while_its_agent_answers_stops_the_agent_and_is_left() {
    if ran_in_its_own_process() {
        return;
    }
    let room = room();
    room.far.front.hold.store(true, Ordering::SeqCst);
    let chat = conversation(&room.s, &room.bot, None).unwrap();
    let id = chat["id"].as_str().unwrap().to_owned();
    let path = room.dir.path().join("x6r82k");
    let v = room.v.clone();
    let saying = std::thread::spawn(move || {
        let mut s = Store::open(path).unwrap();
        let web = ureq::Agent::new_with_defaults();
        ask(&mut s, chat, v, &web).unwrap()
    });
    until("途中の文が出る", || {
        watch(&id, 0)["text"] == "吾輩は"
    });
    room.native(json!({"action": "pc", "command": "forget", "id": room.far.id}));
    let chat = saying.join().unwrap();
    assert_eq!(
        told(&chat),
        [
            "吾輩は猫である。",
            "吾輩は",
            malakt_words::tell(malakt_mobile::pc::UNLINKED)
        ]
    );
    assert_eq!(room.far.front.stops.lock().unwrap().len(), 1);
    let left = linked(json!({"link": "wait", "id": room.far.id}));
    assert_eq!(
        left["error"],
        malakt_words::tell(malakt_mobile::pc::OFFLINE)
    );
    room.far.front.hold.store(false, Ordering::SeqCst);
}

#[test]
fn a_new_task_is_arranged_by_the_agent_of_the_pc() {
    if ran_in_its_own_process() {
        return;
    }
    let mut room = room();
    room.s.set_setting("ai.arrange", Some("1")).unwrap();
    let task = room.s.add_task_in(None, "吾輩は猫である。").unwrap().id;
    let done = room.native(json!({"action": "arrange", "id": task, "values": room.v}));
    assert_eq!(done["changed"], false);
    let prompt = room.far.ran()[0]["prompt"].clone();
    assert!(prompt.as_str().unwrap().contains("吾輩は猫である。"));
}

#[test]
fn a_workspace_icon_is_chosen_by_the_agent_of_the_pc_with_the_coordinator_model() {
    if ran_in_its_own_process() {
        return;
    }
    let mut room = room();
    *room.far.front.says.lock().unwrap() = Some("book".into());
    for (key, value) in [
        ("mobile.icon.enabled", "1"),
        ("mobile.ai.coordinator", "xn3v7k"),
    ] {
        room.s.set_setting(key, Some(value)).unwrap();
    }
    let id = room.s.create_workspace(None, "h3nd8wzr").unwrap().id;
    room.v.insert("id".into(), id.clone());
    room.native(json!({"action": "job", "command": "icon", "values": room.v}));
    let icon = room.s.workspace(&id).unwrap().icon;
    assert_eq!(icon.as_deref(), Some("book"));
    assert_eq!(room.far.ran()[0]["model"], "xn3v7k");
}

#[test]
fn a_job_of_the_main_bot_uses_the_connection_of_that_bot() {
    if ran_in_its_own_process() {
        return;
    }
    use malakt_core::{repeat::Rule, TaskDraft};
    let mut room = room();
    let start = "2026-11-27 12:00";
    let task = room.s.create_task(None, &TaskDraft::titled("w4n9zt"));
    let task = task.unwrap().id;
    let rule = Rule::weekly("2026-11-30");
    room.s.set_repeat(&task, Some(&rule), start).unwrap();
    room.s
        .set_repeat_ai(&task, "吾輩は猫である。", start)
        .unwrap();
    room.s.sweep_repeats("2026-12-07 08:00").unwrap();
    let main = room.s.main_ai_bot().unwrap().id;
    let own = json!({"endpoint": "acp://pc", "provider": "claude-code", "token": "", "model": "y9fz3wqd"});
    let v = Values::from([
        ("bots".to_owned(), json!({main: own}).to_string()),
        ("pcSecret".to_owned(), room.v["pcSecret"].clone()),
    ]);
    room.native(json!({"action": "job", "command": "repeat", "values": v}));
    assert_eq!(room.far.ran()[0]["model"], "y9fz3wqd");
    assert!(room.s.repeat_ai_jobs().unwrap().is_empty());
}

#[test]
fn large_files_reach_a_pc_that_does_not_tell_what_it_holds() {
    if ran_in_its_own_process() {
        return;
    }
    let mut room = room();
    let chat = with_two_files_too_large_together(&room);
    room.far.front.silent.store(true, Ordering::SeqCst);
    let web = ureq::Agent::new_with_defaults();
    ask(&mut room.s, chat, room.v.clone(), &web).unwrap();
    let ran = room.far.ran();
    let (asked, pieces) = ran.split_last().unwrap();
    assert!(pieces.len() > 1);
    assert_eq!(pieces.last().unwrap()["last"], true);
    assert!(asked["prompt"]
        .as_str()
        .unwrap()
        .contains("q7xk2m/w8dk3r.pdf"));
}

#[test]
fn large_files_go_to_the_pc_in_pieces_before_the_message() {
    if ran_in_its_own_process() {
        return;
    }
    let mut room = room();
    let chat = with_two_files_too_large_together(&room);
    room.far.front.forgets.store(true, Ordering::SeqCst);
    let web = ureq::Agent::new_with_defaults();
    ask(&mut room.s, chat, room.v.clone(), &web).unwrap();
    let mut ran = room.far.ran();
    let asked = ran.pop().unwrap();
    let starts = ran.iter().filter(|one| one["at"] == 0).count();
    assert_eq!(starts, 2);
    assert_eq!(asked["files"].as_array().unwrap().len(), 1);
    assert_eq!(asked["files"][0]["name"], "m5hq2z.txt");
    assert!(asked["prompt"]
        .as_str()
        .unwrap()
        .contains("q7xk2m/w8dk3r.pdf"));
    assert!(ran.len() > 1);
    assert_eq!(ran[0]["data"].as_str().unwrap().len(), 4 * 1024 * 1024);
    assert!(ran.iter().all(|one| one["name"] == "w8dk3r.txt"));
    assert_eq!(ran.last().unwrap()["last"], true);
}

fn with_two_files_too_large_together(room: &Room) -> Value {
    let mut files = Vec::new();
    for (name, lines) in [("m5hq2z.txt", 620_000), ("w8dk3r.txt", 620_000)] {
        let path = room.dir.path().join(name);
        let line = format!("{name}\n");
        std::fs::write(&path, line.repeat(lines)).unwrap();
        files.push(room.native(json!({"action": "chat_attach", "path": path})));
    }
    let mut chat = conversation(&room.s, &room.bot, None).unwrap();
    chat["files"] = json!(files);
    chat
}

fn told(chat: &Value) -> Vec<&str> {
    let rows = chat["history"].as_array().unwrap().iter();
    rows.map(|row| row["t"].as_str().unwrap()).collect()
}

#[test]
fn a_phone_does_not_request_legacy_sign_in_usage_from_a_pc() {
    if ran_in_its_own_process() {
        return;
    }
    let mut room = room();
    room.v.insert("provider".into(), "acp-claude".into());
    *room.far.front.fails.lock().unwrap() = Some("q7xk2mvp".into());
    let ask = json!({"action": "usage", "chat": "", "how": "see", "values": room.v});
    let told = room.native(ask)["usage"].clone();
    assert_eq!(told["fault"], "未取得");
    assert_eq!(told["head"]["page"], malakt_ai::usage::CLAUDE_PAGE);
    let sent = &room.far.ran()[0];
    assert_eq!(sent["officialUsage"], "claude-code");
    assert_eq!(sent["agent"], "");
    assert!(sent["usage"].is_null());
}

#[test]
fn a_plan_run_on_the_pc_shows_the_same_meter_as_the_pc() {
    if ran_in_its_own_process() {
        return;
    }
    let mut room = room();
    room.v.insert("provider".into(), "acp-agy".into());
    let usage = |room: &Room, how: &str| {
        let ask = json!({"action": "usage", "chat": "", "how": how, "values": room.v});
        room.native(ask)["usage"].clone()
    };
    let first = usage(&room, "now");
    assert_eq!(first["loading"], true);
    assert_eq!(first["label"], "使用量");
    assert!(room.far.ran().is_empty());
    let told = usage(&room, "see");
    assert_eq!(told["face"]["text"], "残り 60%");
    assert_eq!(told["head"]["name"], "q7xk2mvp");
    assert_eq!(told["shell"], room.far.row()["name"]);
    assert_eq!(room.far.ran()[0]["usage"], "antigravity");
    usage(&room, "open");
    assert_eq!(room.far.ran().len(), 1);
    assert_eq!(usage(&room, "now")["again"], Value::Null);
    let chat = conversation(&room.s, &room.bot, None).unwrap();
    let web = ureq::Agent::new_with_defaults();
    ask(&mut room.s, chat, room.v.clone(), &web).unwrap();
    assert_eq!(room.far.ran().len(), 2);
    assert!(usage(&room, "now")["again"].as_u64().unwrap() > 50);
    usage(&room, "retry");
    assert_eq!(room.far.ran().len(), 3);
    *room.far.front.fails.lock().unwrap() = Some("名前はまだ無い。".into());
    let told = usage(&room, "retry");
    assert_eq!(told["fault"], "名前はまだ無い。");
    assert_eq!(told["face"]["text"], "残り 60%");
}

fn opens(room: &Room, secret: &str) {
    let open = json!({"action": "pc", "command": "open", "id": room.far.id,
        "secret": secret, "lock": true});
    room.native(open);
}

fn state(room: &Room) -> Value {
    linked(json!({"link": "wait", "id": room.far.id}))["state"].clone()
}

#[test]
fn a_terminal_that_could_not_be_ended_is_shown_again_after_the_pc_returns() {
    if ran_in_its_own_process() {
        return;
    }
    let mut room = room();
    opens(&room, &room.v["pcSecret"]);
    until("つながる", || state(&room) == "open");
    let asks = |room: &Room, what: &str| {
        let ask = json!({"do": what, "terminal": 7});
        linked(json!({"link": "ask", "id": room.far.id, "ask": ask}))
    };
    assert!(asks(&room, "view").get("error").is_none());
    let views = room.far.front.views.clone();
    assert_eq!(views.lock().unwrap().len(), 1);
    room.far.closes();
    until("切れる", || state(&room) != "open");
    assert!(asks(&room, "end")["error"].is_string());
    room.far.opens();
    until("もう一度見る", || views.lock().unwrap().len() == 2);
    assert_eq!(views.lock().unwrap()[1]["terminal"], 7);
}

#[test]
fn a_pc_that_refused_is_not_asked_again_at_once() {
    if ran_in_its_own_process() {
        return;
    }
    let room = room();
    room.far.front.removed.store(true, Ordering::SeqCst);
    let knocks = || room.far.front.knocks.load(Ordering::SeqCst);
    opens(&room, &room.v["pcSecret"]);
    until("断られる", || state(&room) == "refused");
    let once = knocks();
    opens(&room, &room.v["pcSecret"]);
    assert_eq!(state(&room), "refused");
    opens(&room, &Keys::generate().unwrap().text());
    until("もう一度断られる", || {
        knocks() > once && state(&room) == "refused"
    });
    assert_eq!(knocks(), once * 2);
}

fn gh_values(room: &Room) -> Value {
    json!({"id": "w8dk3r", "pcSecret": room.v["pcSecret"], "columns": "44"})
}

#[test]
fn a_gh_command_runs_on_the_pc_without_the_sign_in_of_the_phone() {
    if ran_in_its_own_process() {
        return;
    }
    let mut room = room();
    let id = room.far.id.clone();
    room.s.set_setting("mobile.gh", Some(&id)).unwrap();
    let mut values = gh_values(&room);
    values["account"] = json!("q7xk2mvp");
    values["github"] = json!("z4w9tn6c");
    let run =
        |line: &str| room.native(json!({"action": "console", "line": line, "values": values}));
    let told = run("echo 猫 | gh issue list -R h3nd8wzr/y9fz3wqd");
    assert_eq!(told["output"], "名前はまだ無い。\n");
    assert_eq!(told["links"], json!(["https://github.com/h3nd8wzr"]));
    assert_eq!(told["github"], Value::Null);
    run("gh auth login");
    let ran = room.far.ran();
    assert_eq!(ran[0]["name"], "gh");
    assert_eq!(
        ran[0]["args"],
        json!({"args": ["issue", "list", "-R", "h3nd8wzr/y9fz3wqd"], "input": "猫", "columns": 44})
    );
    assert_eq!(ran[1]["args"]["args"], json!(["auth", "login", "--web"]));
    assert!(!json!(ran).to_string().contains("z4w9tn6c"));
}

#[test]
fn the_settings_read_the_gh_account_of_the_pc() {
    if ran_in_its_own_process() {
        return;
    }
    let room = room();
    let told =
        room.native(json!({"action": "gh", "command": "account", "values": gh_values(&room)}));
    assert_eq!(told, json!({"text": "@q7xk2mvp"}));
}

#[test]
fn a_gh_command_on_the_pc_is_stopped_from_the_phone() {
    if ran_in_its_own_process() {
        return;
    }
    let room = room();
    room.far.front.hold.store(true, Ordering::SeqCst);
    let values = gh_values(&room);
    let failed = std::thread::scope(|scope| {
        let run = json!({"action": "console", "line": "gh run watch 7", "values": values});
        let path = room.path();
        let running = scope.spawn(move || {
            let mut run = run;
            run["op"] = json!("native");
            let mut client = Client::open(path).unwrap();
            serde_json::from_str::<Value>(&client.call(&run.to_string())).unwrap()
        });
        until("PC に届く", || !room.far.ran().is_empty());
        room.native(json!({"action": "gh", "command": "stop", "values": values}));
        running.join().unwrap()
    });
    assert_eq!(
        failed["error"],
        malakt_words::tell(malakt_mobile::pc::STOPPED)
    );
    assert_eq!(room.far.front.stops.lock().unwrap().len(), 1);
}
