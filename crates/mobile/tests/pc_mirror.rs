mod common;

use common::far::{alone, ran_in_its_own_process, until, Far};
use malakt_core::{snapshot, Store};
use malakt_link::Keys;
use malakt_mobile::request;
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

struct Mirror {
    path: String,
    _dir: tempfile::TempDir,
}

impl Mirror {
    fn of(far: &Far) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pc-q7xk2mvp.sqlite3");
        let mirror = Self {
            path: path.to_str().unwrap().to_owned(),
            _dir: dir,
        };
        mirror.ask(json!({"far": "joined", "pc": far.row()}));
        mirror
    }

    fn ask(&self, ask: Value) -> Value {
        let said: Value = serde_json::from_str(&request(&self.path, &ask.to_string())).unwrap();
        assert!(said.get("error").is_none(), "{said}");
        said
    }
}

#[test]
fn a_synced_profile_of_a_pc_is_copied_once_over_one_link() {
    let _one = alone();
    let far = Far::start("p7a2b4");
    let mut s = Store::open_in_memory().unwrap();
    s.add_task_in(None, "吾輩は猫である。").unwrap();
    *far.front.copy.lock().unwrap() = s.snapshot(&mut snapshot::Sent::default()).unwrap();
    let mirror = Mirror::of(&far);
    let sync = json!({"far": "sync", "secret": Keys::generate().unwrap().text()});
    let told = mirror.ask(sync.clone());
    assert_eq!(told["open"], true);
    assert!(told["at"].as_i64().unwrap() > 0);
    assert_eq!(told["theirs"], "n4rj9w");
    let knocks = far.front.knocks.load(Ordering::SeqCst);
    mirror.ask(sync);
    assert_eq!(far.front.knocks.load(Ordering::SeqCst), knocks);
    let started = mirror.ask(json!({"op": "native", "action": "mcp", "command": "start"}));
    assert_eq!(started["url"], "http://127.0.0.1:47811/mcp");
    assert_eq!(mirror.ask(json!({"far": "forget"})), json!({}));
}

#[test]
fn a_sync_with_a_pc_that_is_off_ends_after_one_try_and_copies_nothing() {
    let _one = alone();
    let mut far = Far::start("n5c8vr");
    let mirror = Mirror::of(&far);
    far.turns_away();
    let began = Instant::now();
    let sync = json!({"far": "sync", "secret": Keys::generate().unwrap().text()});
    mirror.ask(sync);
    assert!(began.elapsed() < Duration::from_secs(3));
    std::thread::sleep(Duration::from_millis(300));
    let told = mirror.ask(json!({"far": "info"}));
    assert_eq!((&told["open"], &told["at"]), (&json!(false), &json!(0)));
    mirror.ask(json!({"far": "forget"}));
}

#[test]
fn a_profile_handed_to_a_pc_sends_all_of_its_data() {
    let _one = alone();
    let far = Far::start("t4hz9w");
    *far.front.adopts.lock().unwrap() = far.row();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    let mut s = Store::open(&path).unwrap();
    s.add_task_in(None, "吾輩は猫である。").unwrap();
    s.set_setting("mobile.pcs", Some(&json!([far.row()]).to_string()))
        .unwrap();
    drop(s);
    let start = json!({"hand": "start", "to": far.id, "name": "q7xk2mvp",
        "secret": Keys::generate().unwrap().text(), "lock": true});
    let path = path.to_str().unwrap();
    let told: Value = serde_json::from_str(&request(path, &start.to_string())).unwrap();
    assert_eq!(told["name"], "q7xk2mvp", "{told}");
    let ran = far.ran();
    let size = ran.iter().find(|ask| ask["step"] == "begin").unwrap()["slip"]["size"].clone();
    let last = ran.iter().rfind(|ask| ask["step"] == "piece").unwrap();
    assert_eq!(last["size"], size);
    assert!(last["at"].as_u64() < size.as_u64());
}

#[test]
fn a_sync_after_the_pc_returns_reaches_it_without_waiting_for_the_next_try() {
    let _one = alone();
    let mut far = Far::start("h3nd8w");
    let mut s = Store::open_in_memory().unwrap();
    s.add_task_in(None, "吾輩は猫である。").unwrap();
    *far.front.copy.lock().unwrap() = s.snapshot(&mut snapshot::Sent::default()).unwrap();
    let mirror = Mirror::of(&far);
    far.turns_away();
    let sync = json!({"far": "sync", "secret": Keys::generate().unwrap().text()});
    mirror.ask(sync.clone());
    std::thread::sleep(Duration::from_millis(1700));
    far.opens();
    let began = Instant::now();
    let told = mirror.ask(sync);
    assert!(began.elapsed() < Duration::from_secs(1));
    assert_eq!(told["open"], true);
    assert!(told["at"].as_i64().unwrap() > 0);
    mirror.ask(json!({"far": "forget"}));
}

#[test]
fn a_talk_on_the_pc_goes_on_over_a_resting_phone_and_a_lost_link_until_the_pc_ends_it() {
    let _one = alone();
    let far = Far::start("w5tn8xj");
    let s = Store::open_in_memory().unwrap();
    *far.front.copy.lock().unwrap() = s.snapshot(&mut snapshot::Sent::default()).unwrap();
    let mirror = Mirror::of(&far);
    let secret = Keys::generate().unwrap().text();
    mirror.ask(json!({"far": "sync", "secret": secret}));
    far.front.talking.store(true, Ordering::SeqCst);
    let path = mirror.path.clone();
    let talk = std::thread::spawn(move || {
        let ask = json!({"op": "native", "action": "ask", "original": {"id": "h2vd6rc"},
            "values": {"message": "吾輩は猫である。"}});
        let said: Value = serde_json::from_str(&request(&path, &ask.to_string())).unwrap();
        assert!(said.get("error").is_none(), "{said}");
    });
    let asked = |what: &str| far.ran().iter().any(|ask| ask["do"] == what);
    until("発言が届く", || asked("say"));
    mirror.ask(json!({"link": "rest", "now": false}));
    assert_eq!(mirror.ask(json!({"far": "info"}))["open"], true);
    far.cuts();
    until("つなぎ直して会話を追う", || asked("follow"));
    assert!(!talk.is_finished());
    far.front.talking.store(false, Ordering::SeqCst);
    far.cuts();
    talk.join().unwrap();
    until("会話が終わるとリンクを休める", || {
        mirror.ask(json!({"far": "info"}))["open"] == false
    });
    mirror.ask(json!({"far": "forget"}));
}

#[test]
fn a_talk_ends_when_the_pc_moved_on_or_its_end_was_never_told() {
    if ran_in_its_own_process() {
        return;
    }
    malakt_mobile::pc::show_progress_faster(100);
    let far = Far::start("r3kv9q");
    let s = Store::open_in_memory().unwrap();
    *far.front.copy.lock().unwrap() = s.snapshot(&mut snapshot::Sent::default()).unwrap();
    let mirror = Mirror::of(&far);
    mirror.ask(json!({"far": "sync", "secret": Keys::generate().unwrap().text()}));
    far.front.talking.store(true, Ordering::SeqCst);
    let asks = |what: &str| far.ran().iter().filter(|ask| ask["do"] == what).count();
    let talk = || {
        let path = mirror.path.clone();
        std::thread::spawn(move || {
            let ask = json!({"op": "native", "action": "ask", "original": {"id": "h2vd6rc"},
                "values": {"message": "吾輩は猫である。"}});
            let said: Value = serde_json::from_str(&request(&path, &ask.to_string())).unwrap();
            assert!(said.get("error").is_none(), "{said}");
        })
    };
    far.front.until.store(2, Ordering::SeqCst);
    let moved = talk();
    until("発言が届く", || asks("say") == 1);
    until("返事の途中を確かめる", || asks("follow") > 0);
    assert!(!moved.is_finished());
    far.front.until.store(3, Ordering::SeqCst);
    let checked = asks("follow");
    until("同じ接続で続きを確かめる", || {
        asks("follow") > checked + 1
    });
    assert!(!moved.is_finished());
    far.front.until.store(5, Ordering::SeqCst);
    far.cuts();
    moved.join().unwrap();
    let unheard = talk();
    until("次の発言が届く", || asks("say") == 2);
    far.front.talking.store(false, Ordering::SeqCst);
    until("知らせがなくても終わりを確かめる", || {
        unheard.is_finished()
    });
    unheard.join().unwrap();
    mirror.ask(json!({"far": "forget"}));
}
