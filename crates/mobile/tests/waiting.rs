mod common;

use common::service::{kinds, shown, stop, talking, watch, web};
use malakt_ai::route;
use malakt_mobile::{ask, conversation};
use malakt_screens::native::{conversation as opened, talk};
use malakt_screens::own;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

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
    let root = talk::thread_root(&talk.s, id, &talk.bot, 1).unwrap();
    assert_eq!(root, "名前はまだ無い。");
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
    use malakt_core::repeat::Rule;
    let told = |message: &str| message.contains("スレッドの元の発言:\nあなた: 名前はまだ無い。");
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
    let rule = Rule::daily("2020-01-01");
    let now = "2019-12-31 00:00";
    let routine = talk
        .s
        .create_routine(None, Some(&talk.bot), "k3vn8rtc", Some(&rule), now)
        .unwrap();
    let mut thread = opened(&talk.s, &talk.bot, None, None, Some(&routine.id)).unwrap();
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
