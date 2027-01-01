mod common;

use common::far::until;
use common::service::{kinds, shown, stop, talking, watch, web, Talking};
use malakt_ai::route;
use malakt_core::Store;
use malakt_mobile::{ask, conversation};
use malakt_screens::native::{conversation as opened, talk};
use malakt_screens::own;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

const SOON: Duration = Duration::from_secs(20);

fn last_said(body: &Value) -> &str {
    let all = body["messages"].as_array().unwrap();
    all.last().unwrap()["content"].as_str().unwrap_or_default()
}

fn gate() -> Arc<AtomicBool> {
    Arc::new(AtomicBool::new(false))
}

fn passes(gate: &AtomicBool) {
    while !gate.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn ended(run: JoinHandle<Value>) -> Value {
    until("会話が終わる", || run.is_finished());
    run.join().unwrap()
}

fn by_routine(talk: &mut Talking) -> Value {
    let rule = malakt_core::repeat::Rule::daily("2020-01-01");
    let now = "2019-12-31 00:00";
    let made = talk
        .s
        .create_routine(None, Some(&talk.bot), "k3vn8rtc", Some(&rule), now)
        .unwrap();
    opened(&talk.s, &talk.bot, None, None, Some(&made.id)).unwrap()
}

#[test]
fn a_message_sent_while_the_bot_answers_goes_on_or_gets_its_own_thread() {
    let open = gate();
    let shut = open.clone();
    let talk = talking(move |body| {
        let last = last_said(body);
        if body["messages"][0]["content"] == route::PROMPT {
            let new = last.ends_with("名前はまだ無い。");
            return json!(if new { "NEW" } else { "CONTINUE" });
        }
        if last.contains("どこで生れたか") {
            return json!("とんと見当がつかぬ");
        }
        passes(&shut);
        json!("ニャーニャー泣いていた")
    });
    let id = &talk.id;
    let run = talk.sent();
    shown(id, |news| news["running"] == true);
    assert_eq!(talk.steer("m9z4q", "名前はまだ無い。")["taken"], true);
    let news = shown(id, |news| news["apart"] == json!([1]));
    assert_eq!(news["rows"][0]["wait"]["thread"], 1);
    assert_eq!(talk.steer("t8k3v", "どこで生れたか")["taken"], true);
    shown(id, |news| news["rows"][1]["wait"]["text"] == "送信待ち");
    let items = talk::items_now(&talk.s, id, &talk.bot).unwrap();
    assert_eq!(items[1]["t"], "名前はまだ無い。");
    assert!(own::branch(id, 1).is_some());
    open.store(true, Ordering::SeqCst);
    let done = run.join().unwrap();
    let mine = kinds(&done).into_iter().filter(|(kind, _)| kind == "user");
    let mine: Vec<String> = mine.map(|(_, text)| text).collect();
    assert_eq!(
        mine,
        ["吾輩は猫である。", "名前はまだ無い。", "どこで生れたか"]
    );
    assert!(done["failed"].is_null());
}

#[test]
fn a_dialog_the_bot_opens_is_told_while_the_bot_still_answers_and_counts_once() {
    let open = gate();
    let shut = open.clone();
    let talk = talking(move |body| {
        let last = body["messages"].as_array().unwrap().last().unwrap();
        if last["role"] != "tool" {
            return json!({"tool": "open_dialog", "args": {"name": "notices"}});
        }
        passes(&shut);
        json!("名前はまだ無い。")
    });
    let run = talk.sent();
    let news = shown(&talk.id, |news| news["goes"][0]["go"] == "dialog");
    assert_eq!(news["running"], true);
    open.store(true, Ordering::SeqCst);
    let done = run.join().unwrap();
    assert_eq!(done["goes"], news["goes"]);
    assert_eq!(done["goes"].as_array().unwrap().len(), 1);
}

#[test]
fn a_message_that_waits_is_taken_back_and_a_stopped_answer_leaves_its_mark() {
    let open = gate();
    let shut = open.clone();
    let talk = talking(move |body| {
        if body["messages"][0]["content"] == route::PROMPT {
            return json!("CONTINUE");
        }
        passes(&shut);
        json!("ニャーニャー泣いていた")
    });
    let id = &talk.id;
    let run = talk.sent();
    shown(id, |news| news["running"] == true);
    talk.steer("m9z4q", "名前はまだ無い。");
    shown(id, |news| news["rows"][0]["wait"]["text"] == "送信待ち");
    talk.waiting("m9z4q", "cancel");
    assert_eq!(watch(id, 0)["rows"], json!([]));
    stop(&talk.dir.path().join("h2m9xw"), id);
    let done = run.join().unwrap();
    open.store(true, Ordering::SeqCst);
    let (_, last) = kinds(&done).pop().unwrap();
    assert!(last.starts_with("中止しました"), "{last}");
    assert!(own::items(id).is_none());
}

#[test]
fn a_message_in_its_own_thread_keeps_the_workspace_and_the_service() {
    let gates = [gate(), gate()];
    let shut = gates.clone();
    let mut talk = talking(move |body| {
        let system = body["messages"][0]["content"].as_str().unwrap();
        if system == route::PROMPT {
            return json!("NEW");
        }
        assert!(system.contains("j8kx5h"), "{system}");
        let own = last_said(body).contains("名前はまだ無い。");
        passes(&shut[usize::from(own)]);
        json!(["書生という人間", "とんと見当がつかぬ"][usize::from(own)])
    });
    let space = talk.s.create_workspace(None, "t4hz9w").unwrap().id;
    talk.s
        .create_ai_skill(Some(&space), "j8kx5h", "m5zg7q")
        .unwrap();
    talk.chat["workspace"] = json!(space);
    talk.values.insert("policy".into(), "true".into());
    let id = &talk.id;
    let run = talk.sent();
    shown(id, |news| news["running"] == true);
    talk.steer("m9z4q", "名前はまだ無い。");
    shown(id, |news| news["apart"] == json!([1]));
    gates[0].store(true, Ordering::SeqCst);
    assert!(run.join().unwrap()["failed"].is_null());
    let own = own::branch(id, 1).unwrap();
    gates[1].store(true, Ordering::SeqCst);
    shown(&own, |news| news["running"] == false);
    let thread = conversation(&talk.s, &talk.bot, Some(&own)).unwrap();
    assert_eq!(kinds(&thread).last().unwrap().1, "とんと見当がつかぬ");
}

#[test]
fn a_thread_saved_without_the_talk_before_it_is_told_it_when_it_goes_on() {
    let told = |message: &str| {
        message.contains(&format!(
            "{}\n{}名前はまだ無い。",
            malakt_ai::tools::THREAD_ROOT_HEAD,
            malakt_ai::tools::SAID_BY_YOU
        ))
    };
    let (tell, asked) = mpsc::channel();
    let mut talk = talking(move |body| {
        let last = last_said(body);
        if last.contains("薄暗い") {
            let system = body["messages"][0]["content"].as_str().unwrap();
            tell.send(system.to_owned()).unwrap();
            return json!("書生という人間");
        }
        json!(match last.contains("どこで生れたか") {
            true => "とんと見当がつかぬ",
            false => "名前はまだ無い。",
        })
    });
    let chat = ask(&mut talk.s, talk.chat.clone(), talk.values.clone(), &web()).unwrap();
    let mut thread = by_routine(&mut talk);
    thread["thread"] = json!({"chat": chat["id"], "at": 1});
    talk.values
        .insert("message".into(), "どこで生れたか".into());
    talk.chat = ask(&mut talk.s, thread, talk.values.clone(), &web()).unwrap();
    talk.values.insert("message".into(), "薄暗い".into());
    let done = talk.sent().join().unwrap();
    assert_eq!(kinds(&done).last().unwrap().1, "書生という人間");
    let system = asked.recv().unwrap();
    assert!(told(&system), "{system}");
}

#[test]
fn a_thread_of_a_deleted_bot_goes_on_with_the_bot_chosen_for_its_chat() {
    let mut talk = talking(|_| json!("名前はまだ無い。"));
    let chat = ask(&mut talk.s, talk.chat.clone(), talk.values.clone(), &web()).unwrap();
    let mut thread = conversation(&talk.s, &talk.bot, None).unwrap();
    thread["thread"] = json!({"chat": chat["id"], "at": 1});
    let thread = ask(&mut talk.s, thread, talk.values.clone(), &web()).unwrap();
    let id = thread["id"].as_str().unwrap();
    let next = talk.s.create_ai_bot("w5t2n6", "").unwrap().id;
    talk.s.delete_ai_bot(&talk.bot).unwrap();
    talk::choose_bot(&mut talk.s, chat["id"].as_str().unwrap(), &next).unwrap();

    let mut opened = conversation(&talk.s, &next, Some(id)).unwrap();
    opened["thread"] = thread["thread"].clone();
    let done = ask(&mut talk.s, opened, talk.values.clone(), &web()).unwrap();
    assert!(done["failed"].is_null(), "{done}");
    assert_eq!(kinds(&done).len(), 4);
    assert_eq!(talk::saved_chat(&talk.s, id).unwrap()["bot"], json!(next));
}

#[test]
fn a_message_in_its_own_thread_comes_back_to_the_chat() {
    let open = gate();
    let shut = open.clone();
    let reached = Arc::new(AtomicUsize::new(0));
    let reaching = reached.clone();
    let (asked, later) = mpsc::channel();
    let talk = talking(move |body| {
        if body["messages"][0]["content"] == route::PROMPT {
            return json!("NEW");
        }
        reaching.fetch_add(1, Ordering::SeqCst);
        if shut.load(Ordering::SeqCst) {
            asked.send(body["messages"].to_string()).unwrap();
        }
        passes(&shut);
        json!("書生という人間")
    });
    let id = &talk.id;
    let run = talk.sent();
    shown(id, |news| news["running"] == true);
    talk.steer("m9z4q", "名前はまだ無い。");
    shown(id, |news| {
        news["apart"] == json!([1]) && reached.load(Ordering::SeqCst) == 2
    });
    talk.waiting("m9z4q", "back");
    let news = shown(id, |news| news["apart"] == json!([]));
    assert_eq!(news["rows"][0]["wait"]["text"], "送信待ち");
    open.store(true, Ordering::SeqCst);
    let done = run.join().unwrap();
    let told = kinds(&done);
    let of = |kind: &str| {
        let own = told.iter().filter(|(k, _)| k == kind);
        own.map(|(_, text)| text.as_str()).collect::<Vec<_>>()
    };
    assert_eq!(of("user"), ["吾輩は猫である。", "名前はまだ無い。"]);
    assert_eq!(of("assistant"), ["書生という人間"; 2]);
    let asked: Vec<String> = later.try_iter().collect();
    assert_eq!(asked.len(), 1);
    assert!(asked[0].contains("吾輩は猫である。") && asked[0].contains("名前はまだ無い。"));
    assert!(talk::threads(&talk.s).unwrap().is_empty());
}

fn asks(bot: &str, message: &str, chat: &str) -> Value {
    json!({"tool": "ask_bot", "args": {"bot_id": bot, "message": message, "chat_id": chat}})
}

fn stopped_row(chat: &Value, title: &str) -> bool {
    let mut rows = chat["history"].as_array().unwrap().iter();
    rows.any(|row| row["k"] == "thread" && row["t"] == title && row["e"] == "止めました")
}

#[test]
fn stopping_the_talk_stops_the_bots_it_asked() {
    let open = gate();
    let shut = open.clone();
    let other = Arc::new(Mutex::new(String::new()));
    let asked = other.clone();
    let (tell, reached) = mpsc::channel();
    let mut talk = talking(move |body| {
        if last_said(body).contains("薄暗い") {
            tell.send(()).unwrap();
            passes(&shut);
            return json!("ニャーニャー");
        }
        asks(&asked.lock().unwrap(), "薄暗い", "")
    });
    *other.lock().unwrap() = talk.s.create_ai_bot("t6wy8k", "").unwrap().id;
    talk.chat = by_routine(&mut talk);
    let run = talk.sent();
    reached.recv().unwrap();
    let id = talk.chat["id"].as_str().unwrap();
    stop(&talk.dir.path().join("h2m9xw"), id);
    let done = run.join().unwrap();
    open.store(true, Ordering::SeqCst);
    assert!(stopped_row(&done, "t6wy8k: 薄暗い"), "{done}");
}

#[test]
fn stopping_the_talk_leaves_the_talks_it_only_waits_for_or_has_finished() {
    let open = gate();
    let shut = open.clone();
    let calls = Arc::new(Mutex::new(Value::Null));
    let given = calls.clone();
    let (tell, reached) = mpsc::channel();
    let mut talk = talking(move |body| {
        let last = last_said(body);
        let waits = ["薄暗い", "どこで生れたか", "獰悪な種族"];
        if let Some(text) = waits.into_iter().find(|text| last.contains(text)) {
            tell.send(text).unwrap();
            passes(&shut);
            return json!("書生という人間");
        }
        if last.contains("じめじめ") || last.contains("名前はまだ無い。") {
            return json!("ニャーニャー");
        }
        given.lock().unwrap().clone()
    });
    let path = talk.dir.path().join("h2m9xw");
    let other = talk.s.create_ai_bot("t6wy8k", "").unwrap().id;
    let values = talk.values.clone();
    let says = |id: Option<&str>, message: &str| {
        let mut s = Store::open(&path).unwrap();
        let chat = conversation(&s, &other, id).unwrap();
        let mut values = values.clone();
        values.insert("message".into(), message.into());
        std::thread::spawn(move || ask(&mut s, chat, values, &web()).unwrap())
    };
    let [busy, over] = [(); 2].map(|()| {
        let chat = ended(says(None, "名前はまだ無い。"));
        chat["id"].as_str().unwrap().to_owned()
    });
    *calls.lock().unwrap() = json!([
        asks(&other, "煮て食う", &busy),
        asks(&other, "じめじめ", &over),
        asks(&other, "薄暗い", ""),
    ]);
    let working = says(Some(&busy), "どこで生れたか");
    assert_eq!(reached.recv_timeout(SOON), Ok("どこで生れたか"));
    talk.chat = by_routine(&mut talk);
    let run = talk.sent();
    assert_eq!(reached.recv_timeout(SOON), Ok("薄暗い"));
    until("先の会話が終わる", || {
        let chat = conversation(&talk.s, &other, Some(&over)).unwrap();
        kinds(&chat).len() == 4 && watch(&over, 0)["running"] == false
    });
    let next = says(Some(&over), "獰悪な種族");
    assert_eq!(reached.recv_timeout(SOON), Ok("獰悪な種族"));
    stop(&path, talk.chat["id"].as_str().unwrap());
    let done = ended(run);
    assert!(stopped_row(&done, "t6wy8k: 薄暗い"), "{done}");
    open.store(true, Ordering::SeqCst);
    for kept in [working, next] {
        let chat = ended(kept);
        assert!(chat["failed"].is_null());
        assert_eq!(kinds(&chat).last().unwrap().1, "書生という人間");
    }
}

#[test]
fn a_bot_renamed_and_reinstructed_on_the_pc_while_its_reply_is_out_reaches_the_next_message_and_keeps_the_reply(
) {
    let open = gate();
    let shut = open.clone();
    let (heard, asked) = mpsc::channel();
    let seen: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let mut talk = talking(move |body| {
        let mut bodies = log.lock().unwrap();
        bodies.push(body.clone());
        if bodies.len() == 1 {
            heard.send(()).unwrap();
            drop(bodies);
            passes(&shut);
        }
        json!("ニャーニャー泣いていた")
    });
    let id = talk.id.clone();
    let run = talk.sent();
    asked.recv_timeout(SOON).unwrap();
    let patch = malakt_core::bots::BotPatch {
        name: Some("p8ncm2hd".into()),
        instructions: Some("r4sw9bfz".into()),
        ..Default::default()
    };
    talk.s.update_ai_bot(&talk.bot, &patch).unwrap();
    open.store(true, Ordering::SeqCst);
    let done = run.join().unwrap();
    assert!(done["failed"].is_null(), "{done}");
    assert_eq!(kinds(&done).len(), 2, "{done}");

    let next = conversation(&talk.s, &talk.bot, Some(id.as_str())).unwrap();
    let mut values = talk.values.clone();
    values.insert("message".into(), "名前はまだ無い。".into());
    values.insert("include".into(), "true".into());
    let again = ask(&mut talk.s, next, values, &web()).unwrap();
    assert!(again["failed"].is_null(), "{again}");
    let said = kinds(&again);
    assert_eq!(said.len(), 4, "{again}");
    assert_eq!(said[1].1, "ニャーニャー泣いていた");

    let bodies = seen.lock().unwrap();
    let system = bodies.last().unwrap()["messages"][0]["content"]
        .as_str()
        .unwrap();
    assert!(system.contains("p8ncm2hd"), "{system}");
    assert!(system.contains("r4sw9bfz"), "{system}");
}

#[test]
fn a_long_reply_of_over_a_megabyte_is_kept_whole() {
    let said = "名前はまだ無い。".repeat(50_000);
    let reply = said.clone();
    let talk = talking(move |_| json!(reply));
    let chat = talk.sent().join().unwrap();
    assert_eq!(chat["history"][1]["t"].as_str().unwrap().len(), said.len());
}

#[test]
fn a_daily_check_in_is_answered_by_the_service_of_the_bot() {
    let mut talk = talking(|_| json!("名前はまだ無い。"));
    let patch = malakt_core::bots::BotPatch {
        check_in: Some(Some("00:00".into())),
        ..Default::default()
    };
    talk.s.update_ai_bot(&talk.bot, &patch).unwrap();
    let last = format!("ai.bot.check_in.{}", talk.bot);
    talk.s.set_setting(&last, Some("2000-01-01")).unwrap();
    let mut values = talk.values.clone();
    values.insert("token".into(), String::new());
    let done = talk.native(json!({"action": "job", "command": "daily", "values": values}));
    assert_eq!(done["changed"], true, "{done}");
}
