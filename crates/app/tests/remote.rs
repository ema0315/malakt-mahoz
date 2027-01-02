#![cfg(unix)]

mod common;

use common::executable;
use common::*;

use std::net::IpAddr;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui_kit::test::{TestQueryExt, TestWindowExt};
use gpui_kit::{AnyWindowHandle, Modifiers, MouseButton, TestAppContext, VisualTestContext};
use malakt_ai::keys::{KeyStore, MemoryKeys};
use malakt_caldav::http::{Discovery, Found};
use malakt_caldav::service;
use malakt_core::phones::Phone;
use malakt_core::Store;
use malakt_link::host::Line;
use malakt_link::knock::Ear;
use malakt_link::{join, key_of, Code, Guest, Keys, Said};
use malakt_mahoz::ai::{self, ShellPlace};
use malakt_mahoz::caldav::{CalDav, MemorySecrets, Secrets};
use malakt_mahoz::passkey::Passkey;
use malakt_mahoz::profiles::{self, Profiles};
use malakt_mahoz::remote::feed::Signal;
use malakt_mahoz::remote::{self, Door, Inbox, Peers, Reach, Refusal, Remote, Rings};
use malakt_mahoz::state::CustomizeSection;
use malakt_mahoz::sync_window;
use malakt_mahoz::term::{self, Terms};
use malakt_mahoz::theme::{self, Choice};
use malakt_mahoz::{db, AiConfig};
use serde_json::{json, Value};

const WAIT: Duration = Duration::from_secs(20);

fn start(cx: &mut TestAppContext) -> Arc<MemoryKeys> {
    let keys = Arc::new(MemoryKeys::default());
    start_with(cx, Store::open_in_memory().unwrap(), keys.clone());
    keys
}

fn start_with(cx: &mut TestAppContext, store: Store, keys: Arc<dyn KeyStore>) {
    let reach = Reach(Arc::new(|_| vec![IpAddr::from([127, 0, 0, 1])]));
    start_on(cx, store, keys, reach);
}

fn start_on(cx: &mut TestAppContext, mut store: Store, keys: Arc<dyn KeyStore>, reach: Reach) {
    malakt_core::lock::enable(&mut store).unwrap();
    start_unlocked(cx, store, keys, reach);
    cx.update(db::unlock);
    cx.run_until_parked();
}

fn start_unlocked(cx: &mut TestAppContext, store: Store, keys: Arc<dyn KeyStore>, reach: Reach) {
    cx.executor().allow_parking();
    std::env::set_var("PS1", "$ ");
    std::env::set_var("ENV", "");
    cx.update(|cx| {
        cx.set_global(reach);
        let config = AiConfig {
            keys,
            probe: Arc::new(|_, _| Err("w8r3kd".into())),
            ..AiConfig::default()
        };
        malakt_mahoz::init_with(store, config, cx);
        wait_for_rooms(cx);
        term::shared(cx).update(cx, |terms, cx| {
            terms.set_profiles(vec![profile("sh", "/bin/sh"), profile("r8", "/bin/sh")], cx)
        });
    });
    cx.run_until_parked();
}

fn step(cx: &mut TestAppContext) -> Duration {
    cx.run_until_parked();
    let slept = sleep_and_measure(Duration::from_millis(4));
    let passed = (slept * 5).clamp(Duration::from_millis(20), Duration::from_millis(100));
    cx.executor().advance_clock(passed);
    passed
}

fn let_pass(cx: &mut TestAppContext, time: Duration) {
    let mut passed = Duration::ZERO;
    while passed < time {
        passed += step(cx);
    }
}

fn until(cx: &mut TestAppContext, what: &str, mut f: impl FnMut(&mut TestAppContext) -> bool) {
    for _ in 0..4000 {
        step(cx);
        if f(cx) {
            return;
        }
    }
    panic!("{what}");
}

fn during<T: Send>(cx: &mut TestAppContext, work: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|scope| {
        let done = scope.spawn(work);
        while !done.is_finished() {
            step(cx);
        }
        done.join().unwrap()
    })
}

fn with<R>(
    cx: &mut TestAppContext,
    f: impl FnOnce(&mut Remote, &mut gpui_kit::Context<Remote>) -> R,
) -> R {
    cx.update(|cx| remote::shared(cx).update(cx, f))
}

fn door(cx: &mut TestAppContext) -> Door {
    with(cx, |remote, _| remote.door.clone())
}

fn phones(cx: &mut TestAppContext) -> Vec<Phone> {
    with(cx, |remote, cx| remote.phones(cx))
}

fn terms<R>(cx: &mut TestAppContext, f: impl FnOnce(&Terms) -> R) -> R {
    cx.update(|cx| f(term::shared(cx).read(cx)))
}

fn turn_on(cx: &mut TestAppContext) {
    with(cx, |remote, cx| remote.watch(true, cx));
    until(cx, "待ち受けが始まる", |cx| {
        !door(cx).addresses.is_empty()
    });
}

fn code(cx: &mut TestAppContext) -> String {
    with(cx, |remote, cx| remote.offer(cx));
    door(cx).code.unwrap()
}

struct Handset {
    path: String,
    secret: String,
    pc: String,
    _dir: tempfile::TempDir,
}

impl Handset {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("q7xk2mvp.sqlite3");
        Self {
            path: path.to_string_lossy().into_owned(),
            secret: String::new(),
            pc: String::new(),
            _dir: dir,
        }
    }

    fn ask(&self, input: Value) -> Result<Value, String> {
        let said = malakt_mobile::request(&self.path, &input.to_string());
        let said: Value = serde_json::from_str(&said).unwrap();
        assert!(said.is_object(), "{said}");
        match said.get("error") {
            Some(error) => Err(error.as_str().unwrap().to_owned()),
            None => Ok(said),
        }
    }

    fn native(&self, command: &str, mut input: Value) -> Result<Value, String> {
        input["op"] = json!("native");
        input["action"] = json!("pc");
        input["command"] = json!(command);
        self.ask(input)
    }

    fn joined(cx: &mut TestAppContext) -> Self {
        let mut phone = Self::new();
        let code = code(cx);
        let shown = during(cx, || {
            phone
                .native(
                    "join",
                    json!({"code": code, "name": "h3n07f", "lock": true}),
                )
                .unwrap()
        });
        until(cx, "PC に確認が出る", |cx| door(cx).joining.is_some());
        let (name, asked) = door(cx).joining.unwrap();
        assert_eq!(name, "h3n07f");
        assert_eq!(door(cx).code, None);
        with(cx, |remote, cx| remote.allow(asked, cx));
        let joined = during(cx, || phone.native("joined", json!({})).unwrap());
        phone.secret = shown["secret"].as_str().unwrap().to_owned();
        phone.pc = joined["id"].as_str().unwrap().to_owned();
        phone
    }

    fn open(&self, cx: &mut TestAppContext) {
        self.native(
            "open",
            json!({"id": self.pc, "secret": self.secret, "lock": true}),
        )
        .unwrap();
        self.wait(cx, "つながる", |seen| seen["state"] == "open");
    }

    fn look(&self, terminal: Option<u64>) -> Value {
        self.ask(json!({"link": "wait", "id": self.pc, "terminal": terminal}))
            .unwrap()
    }

    fn wait(&self, cx: &mut TestAppContext, what: &str, f: impl Fn(&Value) -> bool) -> Value {
        let mut seen = Value::Null;
        until(cx, what, |_| {
            seen = self.look(None);
            f(&seen)
        });
        seen
    }

    fn does(&self, cx: &mut TestAppContext, ask: Value) -> Result<Value, String> {
        during(cx, || {
            self.ask(json!({"link": "ask", "id": self.pc, "ask": ask}))
        })
    }

    fn shows(&self, cx: &mut TestAppContext, terminal: u64, text: &str) {
        until(cx, text, |_| {
            shown(&self.look(Some(terminal))).contains(text)
        });
    }
}

impl Drop for Handset {
    fn drop(&mut self) {
        let _ = self.ask(json!({"link": "rest", "now": true}));
    }
}

fn shown(seen: &Value) -> String {
    let lines = seen["screen"]["lines"].as_array().into_iter().flatten();
    lines
        .map(|line| {
            let runs = line[1].as_array().into_iter().flatten();
            let text: String = runs.filter_map(|run| run[2].as_str()).collect();
            text + "\n"
        })
        .collect()
}

#[gpui_kit::test]
fn a_phone_joins_after_yes_on_the_pc_and_types_in_a_terminal(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    start(cx);
    assert_eq!(door(cx), Door::default());
    turn_on(cx);
    let phone = Handset::joined(cx);
    assert_eq!(phones(cx)[0].name, "h3n07f");
    let listed = phone.native("list", json!({})).unwrap();
    assert_eq!(listed["pcs"][0]["id"], phone.pc.as_str());
    assert_eq!(listed["pcs"][0]["state"], "closed");
    phone.open(cx);
    until(cx, "PC につながっている端末が出る", |cx| {
        door(cx).online == [phones(cx)[0].id.clone()]
    });
    let seen = phone.look(None);
    assert_eq!(seen["shells"].as_array().unwrap().len(), 2);
    let made = phone
        .does(cx, json!({"do": "open", "cols": 42, "rows": 9}))
        .unwrap();
    let id = made["terminal"].as_u64().unwrap();
    assert_eq!(terms(cx, |t| t.active_tab().map(|tab| tab.id)), None);
    phone
        .does(
            cx,
            json!({"do": "view", "terminal": id, "cols": 42, "rows": 9}),
        )
        .unwrap();
    phone.shows(cx, id, "$");
    phone
        .does(
            cx,
            json!({"do": "type", "terminal": id, "text": "echo sum-$((40+2))\n"}),
        )
        .unwrap();
    phone.shows(cx, id, "sum-42");
    let seen = phone.look(Some(id));
    assert_eq!(seen["screen"]["cols"], 42);
    assert_eq!(seen["screen"]["rows"], 9);
    let named = |seen: &Value| seen["terminals"][0]["id"] == id;
    phone.wait(cx, "ターミナルの一覧に出る", named);
    phone
        .does(cx, json!({"do": "end", "terminal": id}))
        .unwrap();
    phone.wait(cx, "閉じると一覧から消える", |seen| {
        seen["terminals"].as_array().unwrap().is_empty()
    });
    assert_eq!(terms(cx, |t| t.tabs.len()), 0);
}

#[gpui_kit::test]
fn only_what_changed_is_read_again_and_the_history_scrolls(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    start(cx);
    turn_on(cx);
    let phone = Handset::joined(cx);
    phone.open(cx);
    let made = phone
        .does(cx, json!({"do": "open", "cols": 30, "rows": 6}))
        .unwrap();
    let id = made["terminal"].as_u64().unwrap();
    phone
        .does(cx, json!({"do": "view", "terminal": id}))
        .unwrap();
    phone.shows(cx, id, "$");
    phone
        .does(
            cx,
            json!({"do": "type", "terminal": id, "text": "seq 100 140\n"}),
        )
        .unwrap();
    phone.shows(cx, id, "\n140\n$");
    let seen = phone.look(Some(id));
    let after = seen["revision"].as_u64().unwrap();
    assert!(seen["screen"]["history"].as_u64().unwrap() > 30);
    phone
        .does(cx, json!({"do": "press", "terminal": id, "keys": ["x"]}))
        .unwrap();
    let mut lines = Vec::new();
    until(cx, "打った行だけが届く", |_| {
        let next = phone
            .ask(
                json!({"link": "wait", "id": phone.pc, "after": 0, "terminal": id, "shown": after}),
            )
            .unwrap();
        lines = next["screen"]["lines"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        !lines.is_empty()
    });
    assert_eq!(lines.len(), 1);
    phone
        .does(cx, json!({"do": "scroll", "terminal": id, "line": 11}))
        .unwrap();
    until(
        cx,
        "見えている行のすぐ下の 1 画面分も届く",
        |_| {
            let seen = phone.look(Some(id));
            let lines: Vec<String> = shown(&seen).lines().map(str::to_owned).collect();
            seen["screen"]["more"] == 6
                && lines == (110..=121).map(|n| n.to_string()).collect::<Vec<_>>()
        },
    );
    phone
        .does(
            cx,
            json!({"do": "press", "terminal": id, "keys": ["ctrl+c"]}),
        )
        .unwrap();
    phone.shows(cx, id, "140");
}

#[gpui_kit::test]
fn a_removed_phone_is_cut_and_cannot_come_back(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    start(cx);
    turn_on(cx);
    let phone = Handset::joined(cx);
    phone.open(cx);
    let device = phones(cx)[0].id.clone();
    with(cx, |remote, cx| remote.remove(&device, cx));
    assert!(phones(cx).is_empty());
    let seen = phone.wait(cx, "登録がないと断られる", |seen| {
        seen["state"] == "refused"
    });
    assert_eq!(
        seen["why"],
        "この PC に登録されていません。登録し直してください"
    );
    phone.native("forget", json!({"id": phone.pc})).unwrap();
    let listed = phone.native("list", json!({})).unwrap();
    assert_eq!(listed["pcs"], json!([]));
}

#[gpui_kit::test]
fn a_denied_phone_is_not_saved(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    start(cx);
    turn_on(cx);
    let phone = Handset::new();
    let code = code(cx);
    during(cx, || {
        phone
            .native(
                "join",
                json!({"code": code, "name": "h3n07f", "lock": true}),
            )
            .unwrap()
    });
    until(cx, "PC に確認が出る", |cx| door(cx).joining.is_some());
    with(cx, |remote, cx| remote.deny(cx));
    let refused = during(cx, || phone.native("joined", json!({})));
    assert!(refused.is_err());
    assert_eq!(door(cx).joining, None);
    assert!(phones(cx).is_empty());
    assert_eq!(phone.native("list", json!({})).unwrap()["pcs"], json!([]));
}

#[gpui_kit::test]
fn yes_lets_in_only_the_phone_whose_name_was_shown(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    start(cx);
    turn_on(cx);
    let text = code(cx);
    let asked = asks_to_join(cx, &text, "h3n07f");
    let shown = door(cx).joining.unwrap().1;
    with(cx, |remote, cx| remote.allow(shown + 1, cx));
    assert!(phones(cx).is_empty());
    with(cx, |remote, cx| remote.allow(shown, cx));
    during(cx, || asked.wait().unwrap());
    assert_eq!(phones(cx).len(), 1);
}

#[gpui_kit::test]
fn a_terminal_closed_on_the_pc_leaves_the_list_of_a_phone_that_connected_again(
    cx: &mut TestAppContext,
) {
    if ran_in_its_own_process() {
        return;
    }
    start(cx);
    turn_on(cx);
    let phone = Handset::joined(cx);
    let opens = |cx: &mut TestAppContext| {
        let made = cx.update(|cx| term::shared(cx).update(cx, |t, cx| t.open(None, None, cx)));
        made.unwrap();
        let_pass(cx, Duration::from_millis(800));
    };
    let closes = |cx: &mut TestAppContext| {
        cx.update(|cx| term::shared(cx).update(cx, |terms, cx| terms.close_all(cx)));
        phone.wait(cx, "閉じると一覧から消える", |seen| {
            seen["terminals"] == json!([])
        });
    };
    phone.open(cx);
    opens(cx);
    phone.wait(cx, "一覧に出る", |seen| {
        seen["terminals"].as_array().unwrap().len() == 1
    });
    closes(cx);
    phone.ask(json!({"link": "rest", "now": true})).unwrap();
    until(cx, "切れる", |cx| door(cx).online.is_empty());
    opens(cx);
    phone.open(cx);
    assert_eq!(phone.look(None)["terminals"].as_array().unwrap().len(), 1);
    closes(cx);
}

#[gpui_kit::test]
fn the_terminals_and_pages_of_the_pc_are_one_strip_on_the_phone(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    start(cx);
    turn_on(cx);
    let terms = cx.update(|cx| term::shared(cx));
    terms.update(cx, |terms, cx| {
        terms.open(None, None, cx).unwrap();
        terms.open_page("https://q7xk2mvp.example/w3", cx).unwrap();
        terms.focus_wanted = false;
        terms.focus_page = None;
    });
    let phone = Handset::joined(cx);
    phone.open(cx);
    let seen = phone.look(None);
    let tabs = seen["strip"]["tabs"].as_array().unwrap().clone();
    assert_eq!(
        tabs.iter().map(|tab| &tab["kind"]).collect::<Vec<_>>(),
        ["terminal", "browser"]
    );
    assert_eq!(tabs[1]["url"], "https://q7xk2mvp.example/w3");
    assert_eq!(seen["strip"]["active"], tabs[1]["tab"]);

    let strip = |cx: &mut TestAppContext, what: &str, more: Value| {
        let mut ask = more;
        ask["do"] = json!("strip");
        ask["strip"] = json!(what);
        phone.does(cx, ask)
    };
    strip(cx, "show", json!({"tab": tabs[0]["tab"]})).unwrap();
    terms.update(cx, |terms, _| {
        assert_eq!(terms.active, Some(terms.tabs[0].id));
        assert!(!terms.focus_wanted);
    });
    strip(
        cx,
        "page",
        json!({"tab": tabs[1]["tab"], "url": "https://k9wqtz.example/"}),
    )
    .unwrap();
    phone.wait(cx, "吾輩は猫である", |seen| {
        seen["strip"]["tabs"][1]["url"] == "https://k9wqtz.example/"
    });
    let refused = strip(
        cx,
        "page",
        json!({"tab": tabs[1]["tab"], "url": "file:///q7xk2mvp"}),
    );
    assert!(Refusal::NotAPage.shows(&refused.unwrap_err()));
    let made = strip(cx, "page", json!({"url": ""})).unwrap();
    phone.wait(cx, "名前はまだ無い", |seen| {
        seen["strip"]["tabs"][2]["tab"] == made["tab"] && seen["strip"]["active"] == made["tab"]
    });
    strip(cx, "new", json!({"tab": tabs[0]["tab"]})).unwrap();
    phone.wait(cx, "どこで生れたか", |seen| {
        seen["strip"]["groups"][0]["tabs"] == json!([tabs[0]["tab"]])
    });
    strip(cx, "shut", json!({"tab": made["tab"]})).unwrap();
    strip(cx, "shut", json!({"tab": tabs[0]["tab"]})).unwrap();
    phone.wait(cx, "見当がつかぬ", |seen| {
        seen["strip"]["tabs"].as_array().unwrap().len() == 1
            && seen["strip"]["behind"][0]["tab"] == tabs[0]["tab"]
    });
}

#[gpui_kit::test]
fn a_terminal_restarted_from_the_phone_keeps_the_size_of_the_phone(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    start(cx);
    turn_on(cx);
    cx.update(|cx| term::shared(cx).update(cx, |terms, cx| terms.set_place((90, 30), cx)));
    let phone = Handset::joined(cx);
    phone.open(cx);
    let made = phone
        .does(cx, json!({"do": "open", "cols": 42, "rows": 9}))
        .unwrap();
    let id = made["terminal"].as_u64().unwrap();
    phone
        .does(cx, json!({"do": "view", "terminal": id}))
        .unwrap();
    phone
        .does(
            cx,
            json!({"do": "fit", "terminal": id, "cols": 40, "rows": 8}),
        )
        .unwrap();
    phone.shows(cx, id, "$");
    phone
        .does(
            cx,
            json!({"do": "type", "terminal": id, "text": "exit 3\n"}),
        )
        .unwrap();
    phone.wait(cx, "終わったと分かる", |seen| {
        seen["terminals"][0]["exited"] == true
    });
    phone
        .does(cx, json!({"do": "restart", "terminal": id}))
        .unwrap();
    let mut size = Value::Null;
    until(cx, "スマホの大きさで起動し直す", |_| {
        let seen = phone.look(Some(id));
        size = json!([seen["screen"]["cols"], seen["screen"]["rows"]]);
        seen["terminals"][0]["exited"] == false && shown(&seen).contains('$')
    });
    assert_eq!(size, json!([40, 8]));
}

#[gpui_kit::test]
fn a_terminal_shown_beside_a_bot_on_the_pc_keeps_its_size(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    start(cx);
    turn_on(cx);
    cx.update(|cx| {
        term::shared(cx).update(cx, |terms, cx| {
            terms.set_place((90, 30), cx);
            terms.open(None, None, cx).unwrap()
        })
    });
    let bot = cx.update(|cx| {
        let made = db::shared(cx).update(cx, |db, _| db.store.create_ai_bot("m2c7yd", ""));
        made.unwrap().id
    });
    cx.update(|cx| {
        ai::shared(cx).update(cx, |s, cx| {
            let beside = s.new_guest(&bot, cx);
            let key = beside.read(cx).shell_key();
            s.put_shell(ShellPlace::Docked, key, cx);
            assert_eq!(s.shell_place, ShellPlace::Closed);
            assert_eq!(beside.read(cx).shell_place, ShellPlace::Docked);
        });
    });
    let phone = Handset::joined(cx);
    phone.open(cx);
    let id = phone.look(None)["terminals"][0]["id"].as_u64().unwrap();
    phone
        .does(
            cx,
            json!({"do": "view", "terminal": id, "cols": 42, "rows": 9}),
        )
        .unwrap();
    phone.shows(cx, id, "$");
    assert_eq!(phone.look(Some(id))["screen"]["cols"], 90);
    cx.update(|cx| {
        ai::shared(cx).update(cx, |s, cx| s.put_shell(ShellPlace::Closed, None, cx));
    });
    phone
        .does(
            cx,
            json!({"do": "fit", "terminal": id, "cols": 42, "rows": 9}),
        )
        .unwrap();
    until(cx, "閉じるとスマホの大きさになる", |_| {
        phone.look(Some(id))["screen"]["cols"] == 42
    });
}

#[gpui_kit::test]
fn a_port_used_by_something_else_is_shown_and_tried_again(
    cx: &mut TestAppContext,
    again: &mut TestAppContext,
) {
    if ran_in_its_own_process() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("e6r9tb");
    let keys = Arc::new(MemoryKeys::default());
    start_with(cx, Store::open(&path).unwrap(), keys.clone());
    turn_on(cx);
    let phone = Handset::joined(cx);
    let port = door(cx).port.unwrap();
    cx.update(remote::stop);
    let taken = std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
    start_with(again, Store::open(&path).unwrap(), keys);
    again.update(remote::start_at_launch);
    let window = sync(again);
    until(again, "理由が出る", |cx| door(cx).blocked.is_some());
    assert!(says(
        again,
        window,
        &format!("ポート {port} を開けませんでした")
    ));
    drop(taken);
    with(again, |remote, cx| remote.look(cx));
    until(again, "空くと待ち受ける", |cx| {
        !door(cx).addresses.is_empty()
    });
    assert_eq!(door(again).blocked, None);
    assert_eq!(door(again).port, Some(port));
    phone.open(again);
}

#[gpui_kit::test]
fn the_door_opens_again_with_the_same_key_and_port_after_a_restart(
    cx: &mut TestAppContext,
    again: &mut TestAppContext,
) {
    if ran_in_its_own_process() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("b93ap4");
    let keys = Arc::new(MemoryKeys::default());
    start_with(cx, Store::open(&path).unwrap(), keys.clone());
    turn_on(cx);
    let phone = Handset::joined(cx);
    phone.open(cx);
    let made = phone.does(cx, json!({"do": "open"})).unwrap();
    let port = door(cx).port;
    cx.update(remote::stop);
    phone.wait(cx, "PC のアプリを閉じると切れる", |seen| {
        seen["state"] == "opening"
    });
    start_with(again, Store::open(&path).unwrap(), keys);
    again.update(remote::start_at_launch);
    until(again, "開き直すと、また待ち受ける", |cx| {
        !door(cx).addresses.is_empty()
    });
    assert_eq!(door(again).port, port);
    phone.wait(again, "スマホは自分でつなぎ直す", |seen| {
        seen["state"] == "open"
    });
    let next = phone.does(again, json!({"do": "open"})).unwrap();
    assert_ne!(next["terminal"], made["terminal"]);
    for what in ["view", "type", "end"] {
        let ask = json!({"do": what, "terminal": made["terminal"], "text": "x"});
        let refused = phone.does(again, ask);
        assert!(
            refused.as_ref().is_err_and(|e| Refusal::Closed.shows(e)),
            "{refused:?}"
        );
    }
    assert_eq!(terms(again, |t| t.tabs.len()), 1);
    let id = phones(again)[0].id.clone();
    with(again, |remote, cx| remote.remove(&id, cx));
    assert_eq!(door(again), Door::default());
}

struct Bot {
    guest: Guest,
    keys: Keys,
    code: Code,
}

impl Bot {
    fn joined(cx: &mut TestAppContext) -> Self {
        let keys = Keys::generate().unwrap();
        let text = code(cx);
        let code = Code::parse(&text).unwrap();
        let asked = during(cx, || join(code.clone(), &keys, "r1b3ze").unwrap());
        until(cx, "PC に確認が出る", |cx| door(cx).joining.is_some());
        let shown = door(cx).joining.unwrap().1;
        with(cx, |remote, cx| remote.allow(shown, cx));
        during(cx, || asked.wait().unwrap());
        assert_eq!(key_of(&phones(cx)[0].public_key).unwrap(), keys.public);
        let guest = Self::guest(cx, &keys, &code, "a1");
        Self { guest, keys, code }
    }

    fn guest(cx: &mut TestAppContext, keys: &Keys, code: &Code, app: &str) -> Guest {
        Self::hearing(cx, keys, code, app, |_| {})
    }

    fn hearing(
        cx: &mut TestAppContext,
        keys: &Keys,
        code: &Code,
        app: &str,
        hear: impl Fn(Said) + Send + Sync + 'static,
    ) -> Guest {
        let open = move || {
            Guest::open(
                keys,
                &code.host,
                code.port,
                &code.addresses,
                &[],
                || false,
                hear,
            )
        };
        during(cx, || {
            let guest = open().unwrap();
            guest
                .ask(json!({"do": "hello", "app": app, "lock": true}), WAIT)
                .unwrap();
            guest
        })
    }

    fn connects_again(&mut self, cx: &mut TestAppContext, app: &str) {
        self.guest = Self::guest(cx, &self.keys, &self.code, app);
    }

    fn starts_a_long_command(
        &self,
        cx: &mut TestAppContext,
        call: &str,
    ) -> (String, Receiver<Result<Value, String>>) {
        let dir = tempfile::tempdir().unwrap();
        let args = json!({"command": "echo $$ > k2d7xw; exec sleep 600", "dir": dir.path()});
        let answer = self.guest.send(tool(call, "run_shell", args)).unwrap();
        let mut pid = String::new();
        until(cx, "コマンドが始まる", |_| {
            let read = std::fs::read_to_string(dir.path().join("k2d7xw"));
            pid = read.unwrap_or_default().trim().to_owned();
            !pid.is_empty()
        });
        (pid, answer)
    }

    fn uses(&self, cx: &mut TestAppContext, name: &str, args: Value) -> Result<Value, String> {
        self.calls(cx, &malakt_core::new_id(), name, args)
    }

    fn calls(
        &self,
        cx: &mut TestAppContext,
        call: &str,
        name: &str,
        args: Value,
    ) -> Result<Value, String> {
        let ask = tool(call, name, args);
        during(cx, || self.guest.ask(ask, WAIT)).map_err(|e| e.to_string())
    }
}

fn runs(pid: &str) -> bool {
    let asked = std::process::Command::new("kill")
        .args(["-0", pid])
        .stderr(std::process::Stdio::null())
        .status();
    asked.unwrap().success()
}

fn said<T>(cx: &mut TestAppContext, what: &str, answer: &Receiver<T>) -> T {
    let mut done = None;
    until(cx, what, |_| {
        done = answer.try_recv().ok();
        done.is_some()
    });
    done.unwrap()
}

fn set_lock(cx: &mut TestAppContext, on: bool) {
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            match on {
                true => malakt_core::lock::enable(&mut db.store).unwrap(),
                false => malakt_core::lock::disable(&mut db.store).unwrap(),
            }
            cx.notify();
        })
    });
    cx.run_until_parked();
}

fn lock(cx: &mut TestAppContext) {
    cx.update(db::lock_now);
    cx.run_until_parked();
}

fn tool(call: &str, name: &str, args: Value) -> Value {
    json!({"do": "tool", "call": call, "name": name, "args": args,
        "bot": {"id": "k5t8wq", "name": "m2c7yd"}})
}

#[gpui_kit::test]
fn a_bot_on_the_phone_runs_a_command_once_even_if_it_asks_twice(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    start(cx);
    turn_on(cx);
    let bot = Bot::joined(cx);
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path().to_string_lossy().into_owned();
    let command = json!({"command": "echo x >> w4n9zt; cat w4n9zt; exit 3", "dir": at});
    let first = bot.calls(cx, "c1", "run_shell", command.clone()).unwrap();
    assert_eq!(first["code"], 3);
    assert_eq!(first["output"], "x\n");
    let again = bot.calls(cx, "c1", "run_shell", command.clone()).unwrap();
    assert_eq!(again, first);
    during(cx, || {
        bot.guest
            .ask(json!({"do": "took", "call": "c1"}), WAIT)
            .unwrap()
    });
    let next = bot.calls(cx, "c1", "run_shell", command).unwrap();
    assert_eq!(next["output"], "x\nx\n");
}

#[cfg(unix)]
struct Paths(Option<std::ffi::OsString>);

#[cfg(unix)]
impl Drop for Paths {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            std::env::set_var("PATH", path);
        }
    }
}

#[cfg(unix)]
fn acts_as_gh(dir: &std::path::Path, script: &str) -> Paths {
    let file = dir.join("gh");
    executable::write(&file, format!("#!/bin/sh\n{script}\n"));
    let before = std::env::var_os("PATH");
    let mut all = vec![dir.to_path_buf()];
    all.extend(std::env::split_paths(before.as_ref().unwrap()));
    std::env::set_var("PATH", std::env::join_paths(all).unwrap());
    Paths(before)
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_bot_on_the_phone_reads_a_slack_link_with_the_cli_of_the_pc(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    cx.executor().allow_parking();
    let said = json!({"ok": true, "messages": [
        {"user": "U7K2X", "ts": "1738261904.573826", "text": "吾輩は猫である"}]});
    cx.update(|cx| {
        cx.set_global(Reach(Arc::new(|_| vec![IpAddr::from([127, 0, 0, 1])])));
        let config = AiConfig {
            keys: Arc::new(MemoryKeys::default()),
            slack: Arc::new(move |_| {
                let args = vec!["-c".to_owned(), format!("echo '{said}'")];
                vec![malakt_ai::shell::Spec::direct("sh", args)]
            }),
            ..AiConfig::default()
        };
        let mut store = Store::open_in_memory().unwrap();
        malakt_core::lock::enable(&mut store).unwrap();
        malakt_mahoz::init_with(store, config, cx);
        wait_for_rooms(cx);
        db::unlock(cx);
    });
    cx.run_until_parked();
    turn_on(cx);
    let bot = Bot::joined(cx);
    let url = "https://q7xk2mvp.slack.com/archives/C8K3VQ7XWD/p1738261904573826";
    let read = bot.calls(cx, "c1", "slack_fetch", json!({ "url": url }));
    let read = read.unwrap().as_str().unwrap().to_owned();
    assert!(read.starts_with("U7K2X ") && read.ends_with("吾輩は猫である"));
}

#[cfg(target_os = "linux")]
#[gpui_kit::test]
fn a_stopped_slack_read_ends_the_cli(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let pid = dir.path().join("k7vh9p");
    let script = format!("echo $$ > '{}'; exec sleep 600", pid.display());
    cx.update(|cx| {
        cx.set_global(Reach(Arc::new(|_| vec![IpAddr::from([127, 0, 0, 1])])));
        let config = AiConfig {
            keys: Arc::new(MemoryKeys::default()),
            slack: Arc::new(move |_| {
                let args = vec!["-c".to_owned(), script.clone()];
                vec![malakt_ai::shell::Spec::direct("sh", args)]
            }),
            ..AiConfig::default()
        };
        let mut store = Store::open_in_memory().unwrap();
        malakt_core::lock::enable(&mut store).unwrap();
        malakt_mahoz::init_with(store, config, cx);
        wait_for_rooms(cx);
        db::unlock(cx);
    });
    cx.run_until_parked();
    turn_on(cx);
    let bot = Bot::joined(cx);
    let url = "https://q7xk2mvp.slack.com/archives/C8K3VQ7XWD/p1738261904573826";
    let _answer = bot
        .guest
        .send(tool("c1", "slack_fetch", json!({ "url": url })))
        .unwrap();
    let started = || {
        let pid = std::fs::read_to_string(&pid).unwrap_or_default();
        pid.trim().parse::<u32>().ok()
    };
    until(cx, "the cli to start", |_| started().is_some());
    let pid = started().unwrap();
    let _ = bot.guest.send(json!({"do": "stop", "call": "c1"}));
    until(cx, "the cli to end", |_| {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat"));
        stat.map_or(true, |stat| stat.contains(") Z "))
    });
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_bot_on_the_phone_opens_a_closed_talk_of_an_ai_cli_again(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    start(cx);
    turn_on(cx);
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("k7vh9p"), "echo \"m5zx82 $*\"\n").unwrap();
    cx.update(|cx| ai::shared(cx).update(cx, |s, _| s.agent_program = Some("sh ./k7vh9p".into())));
    let bot = Bot::joined(cx);
    let run = json!({"cli": "claude", "id": "q7xk2mvp", "shell": "sh", "dir": dir.path()});
    let mut ask = tool(
        "c1",
        "terminal",
        json!({"action": "open", "resume": "q7xk2mvp"}),
    );
    ask["runs"] = json!([run]);
    let opened = during(cx, || bot.guest.ask(ask, WAIT)).unwrap();
    let opened: Value = serde_json::from_str(opened.as_str().unwrap()).unwrap();
    assert_eq!(opened["agent_run"]["id"], "q7xk2mvp");
    let shown = opened["screen"].as_str().unwrap();
    assert!(shown.contains("m5zx82 --resume q7xk2mvp"), "{shown}");
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_phone_uses_the_gh_of_the_pc(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    start(cx);
    turn_on(cx);
    let bot = Bot::joined(cx);
    let dir = tempfile::tempdir().unwrap();
    let script = "printf '%s|' \"$@\" \"$GH_FORCE_TTY\"; cat; echo; $GH_BROWSER https://q7xk2mvp.example/7; exit 4";
    let _paths = acts_as_gh(dir.path(), script);
    let args =
        json!({"args": ["issue", "list", "h3 'n\"d"], "input": "吾輩は猫である。", "columns": 44});
    let said = bot.uses(cx, "gh", args).unwrap();
    assert_eq!(
        said,
        json!({"code": 4, "output": "issue|list|h3 'n\"d|44|吾輩は猫である。\n", "links": ["https://q7xk2mvp.example/7"]})
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_terminal_of_a_synced_profile_uses_the_gh_of_its_pc(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let _dir = start_on_disk(cx);
    turn_on(cx);
    let phone = Synced::joined(cx);
    let dir = tempfile::tempdir().unwrap();
    let _paths = acts_as_gh(dir.path(), "echo \"$@\"");
    let ask = json!({"op": "native", "action": "console", "line": "gh issue list | head 1",
        "values": {"id": "w8dk3r", "pcSecret": phone.secret}});
    assert_eq!(phone.ask(cx, ask).unwrap()["output"], "issue list");
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_phone_reads_what_gh_says_before_it_ends_and_stops_it(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    start(cx);
    turn_on(cx);
    let mut bot = Bot::joined(cx);
    let heard = Arc::new(Mutex::new(Vec::new()));
    let kept = heard.clone();
    bot.guest = Bot::hearing(cx, &bot.keys, &bot.code, "a1", move |said| {
        if let Said::Event(said) = said {
            kept.lock().unwrap().push(said);
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let _paths = acts_as_gh(dir.path(), "echo k3vn8rtc; exec sleep 600");
    let ask = tool("c9", "gh", json!({"args": ["run", "watch"]}));
    let answer = bot.guest.send(ask).unwrap();
    until(cx, "途中の出力が届く", |_| {
        let heard = heard.lock().unwrap();
        heard
            .iter()
            .any(|said| said["call"] == "c9" && said["text"] == "k3vn8rtc\n")
    });
    let _ = bot.guest.send(json!({"do": "stop", "call": "c9"}));
    assert_ne!(said(cx, "止まる", &answer).unwrap()["code"], 0);
}

#[gpui_kit::test]
fn a_stopped_command_ends(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    start(cx);
    turn_on(cx);
    let bot = Bot::joined(cx);
    let args = json!({"command": "echo g7; sleep 600"});
    let answer = bot.guest.send(tool("c2", "run_shell", args)).unwrap();
    let_pass(cx, Duration::from_millis(800));
    assert!(answer.try_recv().is_err());
    let _ = bot.guest.send(json!({"do": "stop", "call": "c2"}));
    assert_ne!(said(cx, "止まる", &answer).unwrap()["code"], 0);
}

#[gpui_kit::test]
fn a_command_goes_on_when_the_phone_connects_again_and_ends_when_its_app_starts_again(
    cx: &mut TestAppContext,
) {
    if ran_in_its_own_process() {
        return;
    }
    start(cx);
    turn_on(cx);
    let mut bot = Bot::joined(cx);
    let (pid, _) = bot.starts_a_long_command(cx, "c6");
    bot.connects_again(cx, "a1");
    assert!(runs(&pid));
    bot.connects_again(cx, "a2");
    until(cx, "コマンドが終わる", |_| !runs(&pid));
}

#[gpui_kit::test]
fn a_command_asked_again_is_not_started_by_a_pc_that_does_not_know_it(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    start(cx);
    turn_on(cx);
    let mut bot = Bot::joined(cx);
    let (pid, _) = bot.starts_a_long_command(cx, "c7");
    set_lock(cx, false);
    until(cx, "コマンドが終わる", |_| !runs(&pid));
    set_lock(cx, true);
    until(cx, "また待ち受ける", |cx| {
        !door(cx).addresses.is_empty()
    });
    bot.connects_again(cx, "a1");
    let mut ask = tool("c7", "run_shell", json!({"command": "echo n8"}));
    ask["again"] = json!(true);
    let refused = during(cx, || bot.guest.ask(ask, WAIT));
    assert!(Refusal::Lost.shows(&refused.unwrap_err().to_string()));
}

#[gpui_kit::test]
fn a_stopped_terminal_command_is_not_entered(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    start(cx);
    turn_on(cx);
    let bot = Bot::joined(cx);
    let made = bot.uses(cx, "terminal", json!({"action": "open", "name": "v8kq3m"}));
    let made: Value = serde_json::from_str(made.unwrap().as_str().unwrap()).unwrap();
    let args = json!({"action": "send", "id": made["id"], "text": "echo b-$((1+2))"});
    let answer = bot.guest.send(tool("c3", "terminal", args)).unwrap();
    let _ = bot.guest.send(json!({"do": "stop", "call": "c3"}));
    std::thread::sleep(Duration::from_millis(300));
    let stopped = said(cx, "止まる", &answer);
    assert!(
        stopped.as_ref().is_err_and(|e| Refusal::Stopped.shows(e)),
        "{stopped:?}"
    );
    let read = json!({"action": "read", "id": made["id"], "wait": 1});
    let read = bot.uses(cx, "terminal", read).unwrap();
    assert!(!read.as_str().unwrap().contains("b-3"));
    let args = json!({"action": "send", "id": made["id"], "text": "echo h-$((2+2))", "wait": 1});
    let sent = bot.uses(cx, "terminal", args).unwrap();
    let sent = sent.as_str().unwrap();
    assert!(sent.contains("h-4"), "{sent}");
    assert!(!sent.contains("b-3"), "{sent}");
}

fn agent(call: &str, provider: malakt_ai::Provider, more: Value) -> Value {
    let mut ask = json!({"do": "agent", "call": call, "agent": provider.as_str()});
    let more = more.as_object().unwrap().clone();
    ask.as_object_mut().unwrap().extend(more);
    ask
}

#[gpui_kit::test]
fn a_phone_uses_the_acp_agents_of_the_pc(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    start(cx);
    turn_on(cx);
    let dir = tempfile::tempdir().unwrap();
    let provider = add_acp_agent(cx, dir.path());
    let mut bot = Bot::joined(cx);
    let heard = Arc::new(Mutex::new(Vec::new()));
    let told = heard.clone();
    bot.guest = Bot::hearing(cx, &bot.keys, &bot.code, "a1", move |said| {
        if let Said::Event(event) = said {
            if event["event"] == "agent" {
                told.lock().unwrap().push(event);
            }
        }
    });
    let hello = json!({"do": "hello", "app": "a1", "lock": true});
    let hello = during(cx, || bot.guest.ask(hello, WAIT).unwrap());
    assert_eq!(
        hello["agents"],
        json!([{"id": provider.as_str(), "name": "k3vn8rtc"}])
    );
    let listed = agent("c1", provider, json!({"model": "y9fz3wqd"}));
    let listed = during(cx, || bot.guest.ask(listed, WAIT).unwrap());
    assert_eq!(listed["current"], "default");
    assert_eq!(listed["models"][0]["id"], "default");
    let mut kept = Value::Null;
    for (call, at, data, last, held) in [
        ("f1", 8, "44Gv54yr", true, json!(0)),
        ("f2", 0, "5ZC+6Lyp", false, json!(8)),
        ("f3", 8, "44Gv54yr", true, Value::Null),
    ] {
        let piece = json!({"do": "agent_file", "call": call, "file": "m9z4q",
            "name": "w8dk3r.txt", "at": at, "data": data, "last": last});
        kept = during(cx, || bot.guest.ask(piece, WAIT).unwrap());
        assert_eq!(kept["held"], held);
    }
    let kept = kept["path"].as_str().unwrap().to_owned();
    assert_eq!(std::fs::read_to_string(&kept).unwrap(), "吾輩は猫");
    std::fs::remove_file(kept).unwrap();
    let chosen = json!({"id": "y9fz3wqd", "name": "Y9fz", "efforts": ["high", "ultra"],
        "controls": [{"id": "fast", "name": "Fast", "switch": true, "value": "off", "usual": "off",
            "choices": [{"id": "off", "name": "Standard", "on": false}, {"id": "on", "name": "Fast", "on": true}]}]});
    assert_eq!(listed["models"][1], chosen);
    let asked = || {
        let said = std::fs::read_to_string(dir.path().join("said.jsonl")).unwrap();
        said.matches("session/new").count()
    };
    let first = asked();
    for (call, fresh, starts) in [("c4", false, 0), ("c5", true, 1)] {
        let ask = json!({"model": "y9fz3wqd", "fresh": fresh});
        let again = agent(call, provider, ask);
        assert_eq!(during(cx, || bot.guest.ask(again, WAIT).unwrap()), listed);
        assert_eq!(asked(), first + starts);
    }
    let ask = json!({"model": "y9fz3wqd", "effort": "ultra", "settings": {"fast": "on"},
        "prompt": "吾輩は猫である"});
    let ask = agent("c2", provider, ask);
    let answer = during(cx, || bot.guest.ask(ask, WAIT).unwrap());
    assert_eq!(answer, json!({"text": "名前はまだ無い。"}));
    let first = json!({"event": "agent", "call": "c2", "text": "名前は"});
    assert_eq!(heard.lock().unwrap()[0], first);
    let set = [("model", "y9fz3wqd"), ("effort", "ultra"), ("fast", "on")];
    let set = set.map(|(id, value)| (id.to_owned(), value.to_owned()));
    assert_eq!(set_in_the_last_acp_session(dir.path()), set);
    let id = phones(cx)[0].id.clone();
    with(cx, |remote, cx| remote.can_edit(&id, false, cx));
    let ask = agent("c3", provider, json!({"prompt": "吾輩は猫である"}));
    let refused = during(cx, || bot.guest.ask(ask, WAIT));
    assert!(Refusal::ViewOnly.shows(&refused.unwrap_err().to_string()));
}

#[gpui_kit::test]
fn a_phone_finds_the_agents_in_use_on_the_pc_in_the_same_order(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let config = AiConfig {
        keys: Arc::new(MemoryKeys::default()),
        agents: Arc::new(|_| Some(vec!["acp-codex".into(), "acp-claude".into()])),
        ..AiConfig::default()
    };
    start(cx);
    cx.update(|cx| malakt_mahoz::ai::init(config, cx));
    turn_on(cx);
    let bot = Bot::joined(cx);
    let ask = json!({"do": "agent", "call": "c1", "agent": "", "shell": "r8", "here": true});
    let found = during(cx, || bot.guest.ask(ask, WAIT).unwrap());
    assert_eq!(found, json!({"agents": ["acp-codex", "acp-claude"]}));
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_phone_is_answered_by_an_agent_that_looks_things_up(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    start(cx);
    turn_on(cx);
    let dir = tempfile::tempdir().unwrap();
    let command = common::acp_agent_that_looks_things_up(dir.path());
    let provider = common::add_agent_command(cx, &command);
    let bot = Bot::joined(cx);
    let ask = agent("c1", provider, json!({"prompt": "吾輩は猫である"}));
    let answer = during(cx, || bot.guest.ask(ask, WAIT).unwrap());
    assert_eq!(answer, json!({"text": "名前は\n\nまだ無い。"}));
}

#[gpui_kit::test]
fn a_phone_that_chose_cursor_is_answered_by_the_cursor_of_the_pc(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    start(cx);
    turn_on(cx);
    let dir = tempfile::tempdir().unwrap();
    let program = fake_acp_agent(dir.path());
    std::os::unix::fs::symlink(program, dir.path().join("cursor-agent")).unwrap();
    let path = std::env::var("PATH").unwrap();
    std::env::set_var("PATH", format!("{}:{path}", dir.path().display()));
    let bot = Bot::joined(cx);
    let cursor = malakt_ai::Provider::Cursor;
    let ask = agent("c1", cursor, json!({}));
    let listed = during(cx, || bot.guest.ask(ask, WAIT).unwrap());
    assert_eq!(listed["models"][1]["id"], "y9fz3wqd");
    let ask = agent("c2", cursor, json!({"prompt": "吾輩は猫である"}));
    let answer = during(cx, || bot.guest.ask(ask, WAIT).unwrap());
    assert_eq!(answer, json!({"text": "名前はまだ無い。"}));
    std::env::set_var("PATH", path);
}

#[cfg(unix)]
fn acp_agent_that_waits_for_a_tool(dir: &std::path::Path) -> String {
    let said = |result: Value| json!({"jsonrpc": "2.0", "id": "ID", "result": result}).to_string();
    let call = "```malakt-tool\n{\"name\":\"q7xk2mvp\",\"arguments\":{}}\n```";
    let chunk = json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "h3nd8wzr",
        "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": call}}}});
    let tell = |result: Value| {
        let line = said(result).replace("\"ID\"", "'\"$id\"'");
        format!("printf '%s\\n' '{line}'")
    };
    let script = format!(
        "#!/bin/sh\n\
         echo $$ >> \"$(dirname \"$0\")/pids\"\n\
         while IFS= read -r line; do\n\
           head=${{line%%'\"params\"'*}}\n\
           id=$(printf '%s' \"$head\" | sed -n 's/.*\"id\":\\([0-9]*\\).*/\\1/p')\n\
           case \"$head\" in\n\
             *'\"initialize\"'*) {hello} ;;\n\
             *'\"session/new\"'*) {opened} ;;\n\
             *'\"session/prompt\"'*) printf '%s\\n' '{chunk}'; {ended} ;;\n\
           esac\n\
         done\n",
        hello = tell(json!({"protocolVersion": 1})),
        opened = tell(json!({"sessionId": "h3nd8wzr"})),
        ended = tell(json!({"stopReason": "end_turn"})),
    );
    let program = dir.join("z4nq8w-acp");
    executable::write(&program, script);
    program.display().to_string()
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_agents_waiting_for_the_phone_are_as_many_as_on_the_pc(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    start(cx);
    turn_on(cx);
    let dir = tempfile::tempdir().unwrap();
    let command = acp_agent_that_waits_for_a_tool(dir.path());
    let provider = common::add_agent_command(cx, &command);
    let bot = Bot::joined(cx);
    for at in 0..=malakt_ai::kept::MOST {
        let more = json!({"prompt": "吾輩は猫である", "chat": format!("q7xk2mvp{at}")});
        let ask = agent(&format!("c{at}"), provider, more);
        during(cx, || bot.guest.ask(ask, WAIT).unwrap());
    }
    let pids = std::fs::read_to_string(dir.path().join("pids")).unwrap();
    let running = || -> Vec<bool> {
        let alive = |pid: &str| {
            let asked = std::process::Command::new("kill")
                .args(["-0", pid])
                .stderr(std::process::Stdio::null())
                .status();
            asked.unwrap().success()
        };
        let asked = pids.lines().count() - (malakt_ai::kept::MOST + 1);
        pids.lines().skip(asked).map(alive).collect()
    };
    let mut kept = vec![true; malakt_ai::kept::MOST + 1];
    kept[0] = false;
    for _ in 0..100 {
        if running() == kept {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(running(), kept);
}

#[gpui_kit::test]
fn an_agent_stopped_from_the_phone_ends_on_the_pc(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    start(cx);
    turn_on(cx);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("w8dk3r");
    let ready = dir.path().join("n4rj9w");
    let command = format!(
        "sh -c 'test -e {} || exit 1; echo $$ > {}; exec sleep 600'",
        ready.display(),
        path.display()
    );
    let provider = add_agent_command(cx, &command);
    std::fs::write(&ready, "").unwrap();
    let bot = Bot::joined(cx);
    let ask = agent("c1", provider, json!({"prompt": "吾輩は猫である"}));
    let answer = bot.guest.send(ask).unwrap();
    let mut pid = String::new();
    until(cx, "エージェントが始まる", |_| {
        let read = std::fs::read_to_string(&path).unwrap_or_default();
        pid = read.trim().to_owned();
        !pid.is_empty()
    });
    during(cx, || {
        bot.guest
            .ask(json!({"do": "stop", "call": "c1"}), WAIT)
            .unwrap()
    });
    until(cx, "エージェントが終わる", |_| !runs(&pid));
    assert!(said(cx, "返事が来る", &answer).is_err());
}

#[gpui_kit::test]
fn a_bot_on_the_phone_opens_its_own_terminal_but_not_the_users(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    start(cx);
    turn_on(cx);
    let mine = cx.update(|cx| term::shared(cx).update(cx, |terms, cx| terms.open(None, None, cx)));
    let bot = Bot::joined(cx);
    let args = json!({"action": "open", "name": "v8kq3m", "command": "echo a-$((1+2))"});
    let made = bot.uses(cx, "terminal", args).unwrap();
    let made: Value = serde_json::from_str(made.as_str().unwrap()).unwrap();
    assert!(made["screen"].as_str().unwrap().contains("a-3"));
    assert_eq!(made["name"], "v8kq3m（m2c7yd#1）");
    assert_eq!(terms(cx, |t| t.active_tab().map(|tab| tab.id)), mine);
    let list = bot.uses(cx, "terminal", json!({"action": "list"})).unwrap();
    let list: Value = serde_json::from_str(list.as_str().unwrap()).unwrap();
    let ids: Vec<u64> = list["terminals"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_u64().unwrap())
        .collect();
    assert_eq!(ids[0] & 0xffff_ffff, mine.unwrap());
    assert_eq!(made["id"], ids[1]);
    let refused = bot.uses(cx, "terminal", json!({"action": "read", "id": ids[0]}));
    assert!(Refusal::UsersTerminal.shows(&refused.unwrap_err()));
    for id in [mine.unwrap(), ids[1] ^ (1 << 40)] {
        let refused = bot.uses(cx, "terminal", json!({"action": "close", "id": id}));
        assert!(
            refused.as_ref().is_err_and(|e| Refusal::Closed.shows(e)),
            "{refused:?}"
        );
    }
    let closed = bot.uses(cx, "terminal", json!({"action": "close", "id": ids[1]}));
    let closed: Value = serde_json::from_str(closed.unwrap().as_str().unwrap()).unwrap();
    assert_eq!(
        closed,
        json!({"closed": ids[1], "name": "v8kq3m（m2c7yd#1）"})
    );
    let refused = bot.uses(cx, "create_task", json!({"title": "w4"}));
    assert!(
        refused
            .as_ref()
            .is_err_and(|e| Refusal::NoSuchTool.shows(e)),
        "{refused:?}"
    );
}

#[gpui_kit::test]
fn another_process_window_shows_and_works_the_same_door(
    cx: &mut TestAppContext,
    child: &mut TestAppContext,
) {
    if ran_in_its_own_process() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("y49h72");
    let keys = Arc::new(MemoryKeys::default());
    start_with(cx, Store::open(&path).unwrap(), keys.clone());
    let ((to_child, parent_in), (to_parent, child_in)) = malakt_mahoz::ipc::wire::pair();
    let me = cx.update(|cx| malakt_mahoz::ipc::add_child(to_child, parent_in, cx));
    child.update(|cx| malakt_mahoz::ipc::attach_parent(to_parent, child_in, me, |_| {}, cx));
    start_with(child, Store::open(&path).unwrap(), keys);
    pump(cx, child);
    with(child, |remote, cx| remote.watch(true, cx));
    until(cx, "別のウィンドウから入れられる", |cx| {
        !door(cx).addresses.is_empty()
    });
    pump(cx, child);
    assert_eq!(door(child), door(cx));
    with(child, |remote, cx| remote.offer(cx));
    pump(cx, child);
    let text = door(child).code.unwrap();
    assert_eq!(door(cx).code.as_ref(), Some(&text));
    let keys = Keys::generate().unwrap();
    let asked = during(cx, || {
        join(Code::parse(&text).unwrap(), &keys, "r1b3ze").unwrap()
    });
    until(cx, "PC に確認が出る", |cx| door(cx).joining.is_some());
    pump(cx, child);
    let (name, shown) = door(child).joining.unwrap();
    assert_eq!(name, "r1b3ze");
    with(child, |remote, cx| remote.allow(shown, cx));
    pump(cx, child);
    during(cx, || asked.wait().unwrap());
    assert_eq!(phones(cx).len(), 1);
    with(child, |remote, cx| remote.watch(false, cx));
    pump(cx, child);
    assert!(door(child).on);
    let id = phones(cx)[0].id.clone();
    with(child, |remote, cx| remote.remove(&id, cx));
    pump(cx, child);
    assert_eq!(door(child), Door::default());
}

fn sync(cx: &mut TestAppContext) -> AnyWindowHandle {
    let opened = cx.update(sync_window::open).unwrap().unwrap();
    cx.run_until_parked();
    opened
}

fn asks_to_join(cx: &mut TestAppContext, text: &str, name: &str) -> malakt_link::Join {
    let keys = Keys::generate().unwrap();
    let asked = during(cx, || {
        join(Code::parse(text).unwrap(), &keys, name).unwrap()
    });
    until(cx, "PC に確認が出る", |cx| door(cx).joining.is_some());
    asked
}

struct Synced {
    phone: Handset,
    path: String,
    secret: String,
}

impl Synced {
    fn joined(cx: &mut TestAppContext) -> Self {
        let phone = Handset::joined(cx);
        let listed = std::path::Path::new(&phone.path);
        let path = listed.with_file_name("pc-m2c7yd.sqlite3");
        let store = Store::open(listed).unwrap();
        let pcs: Value =
            serde_json::from_str(&store.setting("mobile.pcs").unwrap().unwrap()).unwrap();
        let this = Self {
            path: path.to_string_lossy().into_owned(),
            secret: phone.secret.clone(),
            phone,
        };
        this.ask(cx, json!({"far": "joined", "pc": pcs[0]}))
            .unwrap();
        this.open(cx, true);
        this
    }

    fn now(&self, input: Value) -> Result<Value, String> {
        let said = malakt_mobile::request(&self.path, &input.to_string());
        let said: Value = serde_json::from_str(&said).unwrap();
        match said.get("error") {
            Some(error) => Err(error.as_str().unwrap().to_owned()),
            None => Ok(said),
        }
    }

    fn ask(&self, cx: &mut TestAppContext, input: Value) -> Result<Value, String> {
        during(cx, || self.now(input))
    }

    fn open(&self, cx: &mut TestAppContext, lock: bool) {
        let ask = json!({"far": "open", "secret": self.secret, "lock": lock});
        self.ask(cx, ask).unwrap();
        if lock {
            self.wait(cx, "つながる", |info| info["open"] == true);
        }
    }

    fn info(&self) -> Value {
        self.now(json!({"far": "info"})).unwrap()
    }

    fn wait(&self, cx: &mut TestAppContext, what: &str, f: impl Fn(&Value) -> bool) {
        until(cx, what, |_| f(&self.info()));
    }

    fn copied(&self, cx: &mut TestAppContext) {
        let before = self.info()["at"].as_i64().unwrap();
        self.wait(cx, "写しが届く", |info| {
            info["at"].as_i64().unwrap() > before
        });
    }

    fn copies(&self, cx: &mut TestAppContext, key: &str, value: &str) {
        until(cx, "設定の写しが届く", |_| {
            let copy = Store::open(&self.path).unwrap();
            copy.setting(key).unwrap().as_deref() == Some(value)
        });
    }

    fn sees(&self, cx: &mut TestAppContext, text: &str) -> bool {
        self.ask(cx, list())
            .is_ok_and(|said| said.to_string().contains(text))
    }

    fn cut(&self, cx: &mut TestAppContext) {
        self.phone
            .ask(json!({"link": "rest", "now": true}))
            .unwrap();
        self.wait(cx, "切れる", |info| info["open"] == false);
    }
}

fn list() -> Value {
    json!({"op": "screen", "view": "list", "scope": "all"})
}

fn add(title: &str) -> Value {
    json!({"op": "act", "act": "add_task", "scope": "all", "title": title})
}

fn titles(cx: &mut TestAppContext) -> Vec<String> {
    cx.update(|cx| {
        let filter = malakt_core::TaskFilter::default();
        let store = &db::shared(cx).read(cx).store;
        let tasks = store.tasks(malakt_core::Scope::All, &filter).unwrap();
        tasks.into_iter().map(|task| task.title).collect()
    })
}

fn start_on_disk(cx: &mut TestAppContext) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("e6r9tb")).unwrap();
    start_with(cx, store, Arc::new(MemoryKeys::default()));
    turn_on(cx);
    dir
}

fn make_task(cx: &mut TestAppContext, title: &str) {
    let draft = malakt_core::TaskDraft {
        title: title.into(),
        ..Default::default()
    };
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store.create_task(None, &draft).unwrap();
            cx.notify();
        })
    });
}

#[gpui_kit::test]
fn the_phone_works_on_the_profile_of_the_pc_and_reads_the_copy_while_it_is_cut(
    cx: &mut TestAppContext,
) {
    if ran_in_its_own_process() {
        return;
    }
    let _dir = start_on_disk(cx);
    make_task(cx, "吾輩は猫である");
    let phone = Synced::joined(cx);
    assert!(phone.sees(cx, "吾輩は猫である"));
    phone.ask(cx, add("名前はまだ無い")).unwrap();
    assert!(titles(cx).contains(&"名前はまだ無い".to_owned()));
    phone.wait(cx, "写しが届く", |info| {
        info["at"].as_i64().unwrap() > 0
    });
    phone.copied(cx);
    make_task(cx, "どこで生れた");
    until(cx, "PC で足したものが出る", |cx| {
        phone.sees(cx, "どこで生れた")
    });
    phone.copied(cx);
    phone.cut(cx);
    let info = phone.info();
    assert_eq!(info["can"], false);
    assert_eq!(info["signal"], "offline");
    let when = info["when"].as_str().unwrap();
    assert_eq!(info["told"], format!("オフライン　最終同期 {when}"));
    for title in ["吾輩は猫である", "名前はまだ無い", "どこで生れた"] {
        assert!(phone.sees(cx, title), "{title}");
    }
    assert!(phone.ask(cx, add("薄暗い")).is_err());
    phone.open(cx, true);
    phone.ask(cx, add("薄暗い")).unwrap();
    assert!(titles(cx).contains(&"薄暗い".to_owned()));
}

#[gpui_kit::test]
fn pressing_the_sync_of_the_phone_copies_at_once_and_connects_again(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let _dir = start_on_disk(cx);
    let phone = Synced::joined(cx);
    malakt_mobile::pc::show_progress_faster(4);
    let press = json!({"far": "sync", "secret": phone.secret});
    let name = |info: &Value| {
        let told = info["told"].as_str().unwrap().to_owned();
        told.split("　").next().unwrap().to_owned()
    };
    phone.wait(cx, "オンライン", |info| info["signal"] == "online");
    assert_eq!(name(&phone.info()), "オンライン");
    make_task(cx, "吾輩は猫である");
    let info = phone.ask(cx, press.clone()).unwrap();
    assert_eq!(
        (&info["signal"], name(&info)),
        (&json!("updating"), "更新中".into())
    );
    let copy = Store::open(&phone.path).unwrap();
    let all = malakt_core::TaskFilter::default();
    let kept = copy.tasks(malakt_core::Scope::All, &all).unwrap();
    assert!(kept.iter().any(|task| task.title == "吾輩は猫である"));
    phone.wait(cx, "同期完了", |info| info["signal"] == "synced");
    phone.wait(cx, "online", |info| info["signal"] == "online");
    phone.cut(cx);
    assert_eq!(phone.info()["signal"], "offline");
    phone.ask(cx, press).unwrap();
    assert_eq!(phone.info()["open"], true);
}

#[gpui_kit::test]
fn a_change_while_the_phone_is_cut_says_so_apart_from_other_errors(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let _dir = start_on_disk(cx);
    let phone = Synced::joined(cx);
    phone.cut(cx);
    let said = |ask: Value| -> Value {
        serde_json::from_str(&malakt_mobile::request(&phone.path, &ask.to_string())).unwrap()
    };
    assert_eq!(said(add("吾輩は猫である"))["away"], true);
    assert!(said(json!({"op": "native", "action": "k92cvb"}))["away"].is_null());
}

#[gpui_kit::test]
fn every_screen_opens_from_the_copy_while_a_synced_workspace_is_cut(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let _dir = start_on_disk(cx);
    let bot = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let found = [malakt_core::caldav::Found {
                href: "/w6hq2n/".into(),
                name: "w6hq2n".into(),
                read_only: false,
            }];
            let s = &mut db.store;
            let account = s
                .add_caldav_account("https://n4rj9w.example/", "h3nd8w", "b3xv7t", &[], &found)
                .unwrap();
            s.place_caldav_calendars(&account, &["/w6hq2n/".into()])
                .unwrap();
            cx.notify();
            s.main_ai_bot().unwrap().id
        })
    });
    make_task(cx, "吾輩は猫である");
    let phone = Synced::joined(cx);
    assert!(phone.sees(cx, "吾輩は猫である"));
    phone.wait(cx, "写しが届く", |info| {
        info["at"].as_i64().unwrap() > 0
    });
    phone.cut(cx);
    for ask in [
        look(),
        json!({"op": "screen", "view": "shell"}),
        json!({"op": "screen", "view": "base"}),
        json!({"op": "screen", "view": "list", "scope": "all"}),
        json!({"op": "screen", "view": "chats", "q": ""}),
        json!({"op": "screen", "view": "talk", "bot": bot}),
    ] {
        let said = phone.ask(cx, ask.clone());
        assert!(said.is_ok(), "{ask}: {said:?}");
    }
    assert!(phone.sees(cx, "吾輩は猫である"));
}

fn look() -> Value {
    json!({"op": "screen", "view": "look"})
}

fn set(key: &str, value: &str) -> Value {
    json!({"op": "act", "act": "put", "kind": "settings", "id": "", "key": key, "value": value})
}

fn save_on_pc(cx: &mut TestAppContext, key: &str, value: Option<&str>) {
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store.set_setting(key, value).unwrap();
            cx.notify();
        })
    });
    cx.run_until_parked();
}

fn picture(path: &std::path::Path, color: [u8; 3]) {
    image::RgbImage::from_pixel(64, 48, image::Rgb(color))
        .save(path)
        .unwrap();
}

fn color_in(look: &Value) -> [u8; 3] {
    let path = look["scene"].as_str().unwrap().strip_prefix("file:");
    let shown = std::fs::read(path.unwrap()).unwrap();
    let shown = image::load_from_memory(&shown).unwrap().into_rgb8();
    shown.get_pixel(20, 20).0
}

fn near(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) < 8)
}

#[gpui_kit::test]
fn each_profile_on_the_phone_has_its_own_look_and_a_synced_one_has_the_look_of_the_pc(
    cx: &mut TestAppContext,
) {
    if ran_in_its_own_process() {
        return;
    }
    let _dir = start_on_disk(cx);
    save_on_pc(cx, "theme", Some("dark"));
    save_on_pc(cx, "color.accent", Some("#123456"));
    let phone = Synced::joined(cx);
    let own = std::path::Path::new(&phone.path).with_file_name("data.sqlite3");
    let own_look = |ask: Value| {
        let said = malakt_mobile::request(own.to_str().unwrap(), &ask.to_string());
        serde_json::from_str::<Value>(&said).unwrap()
    };
    own_look(set("theme", "light"));
    let shown = phone.ask(cx, look()).unwrap();
    assert_eq!(shown["theme"], "dark");
    assert_eq!(own_look(look())["theme"], "light");
    assert_ne!(shown["light"], own_look(look())["light"]);

    phone.ask(cx, set("theme", "light")).unwrap();
    phone.ask(cx, set("Accent", "#654321")).unwrap();
    phone.ask(cx, set("AppName", "q7xk2mvp")).unwrap();
    until(
        cx,
        "PC の画面がスマホで選んだ見た目になる",
        |cx| {
            cx.update(|cx| {
                theme::choice(cx) == Choice::Light
                    && !gpui_kit::component::Theme::global(cx).mode.is_dark()
                    && malakt_mahoz::app_look::current(cx).name() == "q7xk2mvp"
            })
        },
    );
    assert!(own_look(look())["appName"] != "q7xk2mvp");

    phone.copies(cx, "app.name", "q7xk2mvp");
    phone.cut(cx);
    let cut = phone.ask(cx, look()).unwrap();
    assert_eq!(cut["theme"], "light");
    assert_eq!(cut["appName"], "q7xk2mvp");
    assert!(phone.ask(cx, set("theme", "dark")).is_err());
}

#[gpui_kit::test]
fn the_backdrop_picture_goes_both_ways_and_stays_while_the_phone_is_cut(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let dir = start_on_disk(cx);
    let on_pc = dir.path().join("k92cvb.png");
    picture(&on_pc, [200, 40, 40]);
    save_on_pc(cx, "scene", Some(&format!("file:{}", on_pc.display())));
    let phone = Synced::joined(cx);
    let shown = phone.ask(cx, look()).unwrap();
    assert!(near(color_in(&shown), [200, 40, 40]));
    assert!(shown["scene"].as_str().unwrap().ends_with("k92cvb.png"));
    let first = shown;

    let taken = dir.path().join("t8mz4q.jpg");
    picture(&taken, [40, 40, 200]);
    let chosen = format!("file:{}", taken.display());
    phone.ask(cx, set("Scene", &chosen)).unwrap();
    std::fs::remove_file(&taken).unwrap();
    let saved = cx.update(|cx| db::shared(cx).read(cx).store.setting("scene").unwrap());
    let saved = saved.unwrap();
    assert_ne!(saved, chosen);
    assert!(std::path::Path::new(saved.strip_prefix("file:").unwrap()).is_file());
    until(cx, "PC の背景が変わる", |cx| {
        cx.update(|cx| theme::scene(cx).label() == "t8mz4q.jpg")
    });
    let shown = phone.ask(cx, look()).unwrap();
    assert!(near(color_in(&shown), [40, 40, 200]));

    phone.copies(cx, "scene", &saved);
    phone.cut(cx);
    let cut = phone.ask(cx, look()).unwrap();
    assert_eq!(cut["scene"], shown["scene"]);
    assert!(near(color_in(&first), [200, 40, 40]));
}

#[gpui_kit::test]
fn the_settings_of_a_synced_profile_show_the_look_of_the_pc_and_the_lock_of_the_phone(
    cx: &mut TestAppContext,
) {
    if ran_in_its_own_process() {
        return;
    }
    let _dir = start_on_disk(cx);
    save_on_pc(cx, "text.zoom", Some("125"));
    let phone = Synced::joined(cx);
    let ask = json!({"op": "screen", "view": "settings", "q": ""});
    let said = phone.ask(cx, ask).unwrap();
    let row = |id: &str| {
        let pages = said["pages"].as_array().unwrap().iter();
        pages
            .flat_map(|page| page["sections"].as_array().unwrap())
            .flat_map(|section| section["rows"].as_array().unwrap())
            .find(|row| row["id"] == id)
            .cloned()
    };
    assert_eq!(row("TextZoom").unwrap()["value"], "125");
    assert!(row("LockOn").is_some());
    let lock = row("AutoLock").unwrap()["field"].clone();
    let before = cx.update(|cx| db::shared(cx).read(cx).store.total_changes());
    let ask = set(lock.as_str().unwrap(), "60");
    phone.ask(cx, ask).unwrap();
    let after = cx.update(|cx| db::shared(cx).read(cx).store.total_changes());
    assert_eq!(before, after);
}

#[gpui_kit::test]
fn an_icon_chosen_on_a_synced_profile_is_the_one_for_the_home_screen_of_the_phone(
    cx: &mut TestAppContext,
) {
    if ran_in_its_own_process() {
        return;
    }
    let _dir = start_on_disk(cx);
    let phone = Synced::joined(cx);
    for (icon, color, home) in [
        ("star", json!("teal"), json!("home_star_teal")),
        ("star", Value::Null, json!("home_star_standard")),
        ("cat", Value::Null, Value::Null),
    ] {
        let chosen = json!({"op": "act", "act": "app_icon", "icon": icon, "color": color});
        phone.ask(cx, chosen).unwrap();
        assert_eq!(phone.ask(cx, look()).unwrap()["homeIcon"], home);
    }
    let ask = json!({"op": "screen", "view": "glyphs", "q": "", "limit": 320});
    let glyphs = phone.ask(cx, ask).unwrap();
    assert_eq!(glyphs["home"].as_array().unwrap().len(), 48);
}

#[gpui_kit::test]
fn a_view_only_phone_reads_but_the_pc_refuses_its_changes(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let _dir = start_on_disk(cx);
    make_task(cx, "吾輩は猫である");
    with(cx, |remote, cx| remote.set_edit(false, cx));
    let phone = Synced::joined(cx);
    let id = phones(cx)[0].id.clone();
    assert!(!phones(cx)[0].can_edit);
    assert_eq!(phone.info()["can"], false);
    assert!(phone.sees(cx, "吾輩は猫である"));
    assert!(phone.ask(cx, add("名前はまだ無い")).is_err());
    let call = json!({"do": "call", "ask": add("名前はまだ無い")});
    let refused = phone.phone.does(cx, json!({"do": "open"}));
    assert!(
        refused.as_ref().is_err_and(|e| Refusal::ViewOnly.shows(e)),
        "{refused:?}"
    );
    let at = Code {
        host: key_of(&phone.phone.pc).unwrap(),
        once: [0; 32],
        port: door(cx).port.unwrap(),
        addresses: vec![IpAddr::from([127, 0, 0, 1])],
        name: String::new(),
    };
    let guest = Bot::guest(cx, &Keys::parse(&phone.secret).unwrap(), &at, "a1");
    let refused = during(cx, || guest.ask(call, WAIT));
    assert_eq!(
        refused.unwrap_err().to_string(),
        malakt_screens::serve::VIEW_ONLY
    );
    assert_eq!(titles(cx), ["吾輩は猫である"]);
    with(cx, |remote, cx| remote.can_edit(&id, true, cx));
    phone.wait(cx, "編集に変わる", |info| info["can"] == true);
    phone.ask(cx, add("名前はまだ無い")).unwrap();
    assert_eq!(titles(cx).len(), 2);
}

#[gpui_kit::test]
fn a_new_notice_on_the_pc_is_told_once_on_a_synced_phone(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let _dir = start_on_disk(cx);
    let phone = Synced::joined(cx);
    let report = |cx: &mut TestAppContext, text: &str| {
        cx.update(|cx| {
            db::shared(cx).update(cx, |db, _| {
                db.store
                    .add_bot_check_in_notice(text, "", "q7xk2mvp", text)
                    .unwrap();
                db.store.take_notices().unwrap();
            })
        });
    };
    let news = |cx: &mut TestAppContext, open: &str| {
        let ask = json!({"op": "native", "action": "news", "open": [open]});
        phone.ask(cx, ask).unwrap()["news"].clone()
    };
    report(cx, "m2vx8rjd");
    assert_eq!(news(cx, ""), json!([]));
    std::thread::sleep(std::time::Duration::from_millis(2));
    report(cx, "h5pk7qse");
    let told = news(cx, "");
    assert_eq!(told.as_array().unwrap().len(), 1);
    assert_eq!(told[0]["title"], "h5pk7qse");
    assert_eq!(news(cx, ""), json!([]));
    std::thread::sleep(std::time::Duration::from_millis(2));
    report(cx, "t4hz9w");
    assert_eq!(news(cx, "q7xk2mvp"), json!([]));
    phone.cut(cx);
    assert_eq!(news(cx, ""), json!([]));
}

#[gpui_kit::test]
fn reports_read_on_a_synced_phone_are_read_on_the_pc_unless_it_only_views(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let _dir = start_on_disk(cx);
    with(cx, |remote, cx| remote.set_edit(false, cx));
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store
                .add_bot_check_in_notice("吾輩は", "", "q7xk2mvp", "m2vx8rjd")
                .unwrap();
            cx.notify();
        })
    });
    let phone = Synced::joined(cx);
    let id = phones(cx)[0].id.clone();
    let unread = |cx: &mut TestAppContext| {
        cx.update(|cx| db::shared(cx).read(cx).store.unread_notice_count().unwrap())
    };
    let read = json!({"op": "act", "act": "read_reports"});
    let notices = json!({"op": "screen", "view": "notices"});
    assert_eq!(phone.ask(cx, notices.clone()).unwrap()["reports"], true);
    assert_eq!(phone.ask(cx, read.clone()), Ok(json!({})));
    assert_eq!(unread(cx), 1);

    with(cx, |remote, cx| remote.can_edit(&id, true, cx));
    phone.wait(cx, "編集に変わる", |info| info["can"] == true);
    phone.ask(cx, read.clone()).unwrap();
    assert_eq!(unread(cx), 0);
    assert_eq!(phone.ask(cx, notices).unwrap()["reports"], false);
    phone.cut(cx);
    assert_eq!(phone.ask(cx, read), Ok(json!({})));
}

#[gpui_kit::test]
fn a_phone_without_its_lock_sees_neither_the_pc_nor_the_copy(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let _dir = start_on_disk(cx);
    make_task(cx, "吾輩は猫である");
    let unlocked = Handset::new();
    let text = code(cx);
    let refused = unlocked.native("join", json!({"code": text, "name": "h3n07f"}));
    assert_eq!(refused, Err(malakt_link::NEEDS_LOCK.to_owned()));
    let phone = Synced::joined(cx);
    phone.wait(cx, "写しが届く", |info| {
        info["at"].as_i64().unwrap() > 0
    });
    phone.open(cx, false);
    assert_eq!(phone.info()["open"], false);
    let refused = phone.ask(cx, list());
    assert_eq!(refused, Err(malakt_link::NEEDS_LOCK.to_owned()));
    for ask in [
        json!({"link": "rest", "now": false}),
        json!({"link": "deaf"}),
    ] {
        assert_eq!(phone.ask(cx, ask), Ok(json!({})));
    }
    phone.open(cx, true);
    assert!(phone.sees(cx, "吾輩は猫である"));
}

#[gpui_kit::test]
fn turning_the_lock_of_the_pc_off_stops_the_sync_and_on_starts_it_again(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let _dir = start_on_disk(cx);
    make_task(cx, "吾輩は猫である");
    let phone = Synced::joined(cx);
    phone.wait(cx, "写しが届く", |info| {
        info["at"].as_i64().unwrap() > 0
    });
    let port = door(cx).port;
    set_lock(cx, false);
    assert!(door(cx).on && door(cx).needs_lock);
    phone.wait(cx, "PC のロックがオフだと分かる", |info| {
        info["open"] == false && info["bare"] == true
    });
    let refused = phone.ask(cx, list());
    assert_eq!(refused, Err(malakt_link::PC_NEEDS_LOCK.to_owned()));
    with(cx, |remote, cx| remote.offer(cx));
    assert_eq!(door(cx).code, None);
    phone.cut(cx);
    assert!(!phone.sees(cx, "吾輩は猫である"));
    assert_eq!(phones(cx).len(), 1);
    set_lock(cx, true);
    until(cx, "また待ち受ける", |cx| {
        !door(cx).addresses.is_empty()
    });
    assert_eq!(door(cx).port, port);
    phone.open(cx, true);
    assert_eq!(phone.info()["bare"], false);
    assert!(phone.sees(cx, "吾輩は猫である"));
}

#[gpui_kit::test]
fn a_profile_has_a_name_on_the_phone_that_can_follow_the_pc(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let _dir = start_on_disk(cx);
    let base = tempfile::tempdir().unwrap();
    let rename = |cx: &mut TestAppContext, name: &str| {
        profiles::rename(base.path(), "", name).unwrap();
        cx.update(|cx| {
            let launch: profiles::Launch = Arc::new(|_, _| Ok(()));
            let shown = Profiles::at(base.path().to_owned(), String::new(), launch);
            cx.set_global(shown);
        });
        with(cx, |_, cx| cx.notify());
        cx.update(|cx| db::shared(cx).update(cx, |_, cx| cx.notify()));
        cx.run_until_parked();
    };
    rename(cx, "w5hk8d");
    let phone = Synced::joined(cx);
    phone.wait(cx, "PC の名前になる", |info| info["name"] == "w5hk8d");
    phone
        .ask(cx, json!({"far": "name", "own": "n4rj9w", "sync": false}))
        .unwrap();
    rename(cx, "k92cvb");
    phone.wait(cx, "PC の名前も届く", |info| {
        info["theirs"] == "k92cvb"
    });
    assert_eq!(phone.info()["name"], "n4rj9w");
    phone
        .ask(cx, json!({"far": "name", "own": "n4rj9w", "sync": true}))
        .unwrap();
    assert_eq!(phone.info()["name"], "k92cvb");
}

type Answers = dyn Fn(&Value, &dyn Fn(&str)) -> Value + Send + Sync;

fn start_answering(cx: &mut TestAppContext, answers: Arc<Answers>) -> (tempfile::TempDir, String) {
    start_after(cx, answers, |_| {})
}

fn start_after(
    cx: &mut TestAppContext,
    answers: Arc<Answers>,
    before: impl FnOnce(&mut Store),
) -> (tempfile::TempDir, String) {
    let dir = tempfile::tempdir().unwrap();
    let keys = Arc::new(MemoryKeys::default());
    keys.set(malakt_ai::Provider::Claude, "q7xk2mvp").unwrap();
    let mut store = Store::open(dir.path().join("e6r9tb")).unwrap();
    malakt_core::lock::enable(&mut store).unwrap();
    let bot = store.create_ai_bot("m2c7yd", "").unwrap().id;
    before(&mut store);
    let files = dir.path().join("ai-files");
    cx.executor().allow_parking();
    cx.update(|cx| {
        cx.set_global(Reach(Arc::new(|_| vec![IpAddr::from([127, 0, 0, 1])])));
        let config = AiConfig {
            keys,
            env: Arc::new(|_| None),
            post: Arc::new(move |_, _, body, on_text| Ok(answers(body, on_text))),
            files,
            ..AiConfig::default()
        };
        malakt_mahoz::init_with(store, config, cx);
        wait_for_rooms(cx);
        db::unlock(cx);
    });
    (dir, bot)
}

fn start_with_bot(cx: &mut TestAppContext) -> (tempfile::TempDir, String, Arc<Mutex<Vec<String>>>) {
    let said = Arc::new(Mutex::new(Vec::new()));
    let heard = said.clone();
    let answers = move |body: &Value, on_text: &dyn Fn(&str)| {
        let asked = format!("{}{}", body["messages"], body["system"]);
        heard.lock().unwrap().push(asked);
        on_text("名前はまだ無い");
        ended("名前はまだ無い")
    };
    let (dir, bot) = start_answering(cx, Arc::new(answers));
    (dir, bot, said)
}

fn ended(text: &str) -> Value {
    json!({"stop_reason": "end_turn", "content": [{"type": "text", "text": text}]})
}

#[gpui_kit::test]
fn a_message_from_the_phone_is_answered_by_the_acp_agent_of_the_pc(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let (_dir, bot, said) = start_with_bot(cx);
    turn_on(cx);
    let dir = tempfile::tempdir().unwrap();
    let provider = add_acp_agent(cx, dir.path());
    let phone = Synced::joined(cx);
    let chat = malakt_core::new_id();
    let service = mind(&bot, "", json!({"service": provider.as_str()}));
    let shown = phone.ask(cx, service).unwrap();
    assert_eq!(shown["service"]["name"], "k3vn8rtc");
    let model = mind(&bot, "", json!({"model": "y9fz3wqd"}));
    phone.ask(cx, model).unwrap();
    let ask = json!({"op": "native", "action": "ask",
        "original": {"id": chat, "bot": bot}, "values": {"message": "吾輩は猫である"}});
    phone.ask(cx, ask).unwrap();
    let talk = json!({"op": "screen", "view": "talk", "bot": bot, "id": chat});
    let shown = phone.ask(cx, talk).unwrap();
    assert!(shown.to_string().contains("名前はまだ無い。"));
    let set = set_in_the_last_acp_session(dir.path());
    assert!(set.contains(&("model".into(), "y9fz3wqd".into())));
    assert!(said.lock().unwrap().is_empty());
}

#[gpui_kit::test]
fn the_runs_of_the_pc_are_listed_and_put_away_from_the_phone(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let run = |id: &str, error: Value| {
        json!({"id": id, "kind": "track", "tasks": [{"id": "h2m9xw", "title": "w4n9zt"}], "at": 1,
            "error": error, "detail": "", "seen": error.is_null(),
            "items": [{"k": "assistant", "t": "吾輩は猫である。"}]})
    };
    let runs = json!([run("b2m6tc", Value::Null), run("c5drx9", json!("y9fz3w"))]);
    let answers = |_: &Value, _: &dyn Fn(&str)| ended("名前はまだ無い");
    let (_dir, _) = start_after(cx, Arc::new(answers), |store| {
        store
            .set_setting("ai.runs", Some(&runs.to_string()))
            .unwrap();
    });
    turn_on(cx);
    let phone = Synced::joined(cx);
    assert_eq!(
        phone.info()["autos"],
        json!({"autos": [], "apart": [], "tasks": {}, "answering": []})
    );
    let list = json!({"op": "screen", "view": "runs"});
    let rows = phone.ask(cx, list.clone()).unwrap()["rows"].take();
    assert_eq!(rows[0]["title"], "コメントからの更新: w4n9zt");
    assert_eq!(
        (&rows[0]["reason"], &rows[0]["seen"]),
        (&json!("y9fz3w"), &json!(false))
    );
    assert_eq!(rows[1]["lines"][0]["text"], "吾輩は猫である。");
    let away = json!({"op": "native", "action": "run_seen", "id": "c5drx9"});
    phone.ask(cx, away).unwrap();
    cx.update(|cx| {
        let session = malakt_mahoz::ai::shared(cx).read(cx);
        assert!(session.runs.iter().all(|run| run.seen));
    });
    let shown = phone.ask(cx, list).unwrap();
    assert_eq!(shown["rows"][0]["seen"], true);
}

#[gpui_kit::test]
fn what_the_ai_did_to_a_task_is_shown_and_undone_from_the_phone(cx: &mut TestAppContext) {
    use malakt_core::{track, TaskDraft};
    if ran_in_its_own_process() {
        return;
    }
    let (_dir, _, _) = start_with_bot(cx);
    turn_on(cx);
    let phone = Synced::joined(cx);
    let (left, moved) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let mut make = |title: &str| {
                db.store
                    .create_task(None, &TaskDraft::titled(title))
                    .unwrap()
            };
            let (left, before) = (make("w4n9zt"), make("h2m9xw"));
            let mut draft = TaskDraft::from(&before);
            draft.percent = 60;
            let after = db.store.update_task(&before.id, &draft).unwrap();
            cx.notify();
            (left, track::Tracked { before, after })
        })
    });
    let id = moved.after.id.clone();
    let shared = cx.update(|cx| ai::shared(cx));
    shared.update(cx, |session, cx| {
        let why = "API キーがありません".into();
        session.track_notes.insert(left.id.clone(), why);
        let label = moved.label(&moved.after).unwrap().into();
        let tracked = ai::Tracked { made: moved, label };
        session.tracked.insert(id.clone(), tracked);
        cx.notify();
    });
    phone
        .ask(cx, json!({"op": "screen", "view": "base"}))
        .unwrap();
    let tasks = phone.info()["autos"]["tasks"].clone();
    assert_eq!(
        tasks[&left.id],
        json!({"kind": "track", "why": "API キーがありません"})
    );
    assert_eq!(tasks[&id]["tracked"], "0% → 60%");
    for (percent, told) in [(80, Value::Null), (60, json!("0% → 60%"))] {
        let set = json!({"op": "act", "act": "percent", "id": id, "value": percent});
        phone.ask(cx, set).unwrap();
        phone
            .ask(cx, json!({"op": "screen", "view": "base"}))
            .unwrap();
        assert_eq!(phone.info()["autos"]["tasks"][&id]["tracked"], told);
    }
    let undo = json!({"op": "native", "action": "handed", "command": "undo", "id": id});
    phone.ask(cx, undo).unwrap();
    let sheet = json!({"op": "screen", "view": "task", "id": id});
    let shown = phone.ask(cx, sheet).unwrap();
    let props = shown["props"].as_array().unwrap();
    let percent = props.iter().find(|prop| prop["kind"] == "percent").unwrap();
    assert_eq!(percent["value"], 0);
}

#[gpui_kit::test]
fn the_phone_asks_the_pc_to_read_the_times_of_a_pull_request_again(cx: &mut TestAppContext) {
    use malakt_core::{timing, TaskDraft};
    if ran_in_its_own_process() {
        return;
    }
    let (_dir, _, _) = start_with_bot(cx);
    turn_on(cx);
    let phone = Synced::joined(cx);
    let id = cx.update(|cx| {
        malakt_mahoz::pr_times::set_reader(
            Arc::new(|_: &str| {
                Ok(malakt_ai::github::PrTimes {
                    opened: 1_000,
                    reviewed: None,
                    merged: Some(5_000),
                })
            }),
            cx,
        );
        db::shared(cx).update(cx, |db, _| {
            let mut draft = TaskDraft::titled("k7m2xq");
            draft.urls = vec!["https://github.com/q7xk2m/t4hz9w/pull/7".into()];
            draft.time_basis = Some(timing::Basis::new(
                timing::StartBasis::PrOpened,
                timing::EndBasis::PrMerged,
            ));
            db.store.create_task(None, &draft).unwrap().id
        })
    });
    let ask = json!({"op": "native", "action": "job", "command": "pr", "values": {"id": id}});
    assert_eq!(phone.ask(cx, ask).unwrap()["changed"], true);
    let times = cx.update(|cx| db::shared(cx).read(cx).store.task(&id).unwrap().pr);
    assert_eq!(times.unwrap().merged, Some(5_000));
}

#[gpui_kit::test]
fn files_sent_from_the_phone_reach_the_bot_of_the_pc_and_stay_in_the_chat(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let (_dir, bot, said) = start_with_bot(cx);
    turn_on(cx);
    let phone = Synced::joined(cx);
    let chat = malakt_core::new_id();
    let own = tempfile::tempdir().unwrap();
    let path = own.path().join("w8dk3r.txt");
    std::fs::write(&path, "とんと見当がつかぬ").unwrap();
    let put = json!({"op": "native", "action": "chat_attach", "path": path});
    let part = phone.ask(cx, put).unwrap();
    assert_eq!(part["name"], "w8dk3r.txt");
    let ask = json!({"op": "native", "action": "ask",
        "original": {"id": chat, "bot": bot, "files": [part]},
        "values": {"message": "吾輩は猫である"}});
    phone.ask(cx, ask).unwrap();
    assert!(said.lock().unwrap()[0].contains("とんと見当がつかぬ"));
    let talk = json!({"op": "screen", "view": "talk", "bot": bot, "id": chat});
    let shown = phone.ask(cx, talk).unwrap();
    let rows = shown["rows"].as_array().unwrap();
    let files = rows.iter().find(|row| row["kind"] == "files").unwrap();
    assert_eq!(files["rows"][0]["name"], "w8dk3r.txt");
    let kept = own.path().join("m5hq2z.txt");
    let copy = json!({"op": "native", "action": "chat_file", "id": chat, "bot": bot,
        "at": files["at"], "n": 0, "path": kept});
    phone.ask(cx, copy).unwrap();
    assert_eq!(std::fs::read_to_string(kept).unwrap(), "とんと見当がつかぬ");
}

#[gpui_kit::test]
fn a_message_from_the_phone_is_answered_by_the_bot_of_the_pc(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let (_dir, bot, said) = start_with_bot(cx);
    turn_on(cx);
    let phone = Synced::joined(cx);
    let chat = malakt_core::new_id();
    let ask = json!({"op": "native", "action": "ask",
        "original": {"id": chat, "bot": bot}, "values": {"message": "吾輩は猫である"}});
    phone.ask(cx, ask.clone()).unwrap();
    assert!(said.lock().unwrap()[0].contains("吾輩は猫である"));
    lock(cx);
    phone.ask(cx, ask).unwrap();
    assert!(said.lock().unwrap()[1].contains("名前はまだ無い"));
    assert!(cx.update(|cx| db::locked(cx)));
    let shown = phone
        .ask(
            cx,
            json!({"op": "screen", "view": "talk", "bot": bot, "id": chat}),
        )
        .unwrap();
    assert!(shown.to_string().contains("名前はまだ無い"));
}

#[gpui_kit::test]
fn a_comment_from_the_phone_is_answered_by_the_bot_of_the_pc_even_while_the_pc_is_locked(
    cx: &mut TestAppContext,
) {
    if ran_in_its_own_process() {
        return;
    }
    let id = Arc::new(Mutex::new(String::new()));
    let task = id.clone();
    let answers = move |body: &Value, _: &dyn Fn(&str)| {
        let last = body["messages"].as_array().unwrap().last().unwrap();
        if last.to_string().contains("tool_result") {
            return ended("ニャーニャー");
        }
        let input = json!({"task_id": *task.lock().unwrap(), "body": "名前はまだ無い"});
        json!({"stop_reason": "tool_use", "content": [
            {"type": "tool_use", "id": "t1", "name": "add_comment", "input": input}]})
    };
    let (_dir, bot) = start_answering(cx, Arc::new(answers));
    turn_on(cx);
    make_task(cx, "吾輩は猫である");
    *id.lock().unwrap() = cx.update(|cx| {
        let store = &db::shared(cx).read(cx).store;
        let filter = malakt_core::TaskFilter::default();
        store.tasks(malakt_core::Scope::All, &filter).unwrap()[0]
            .id
            .clone()
    });
    let task = id.lock().unwrap().clone();
    let phone = Synced::joined(cx);
    let answered = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let store = &db::shared(cx).read(cx).store;
            let comments = store.comments(&task).unwrap();
            let by_bot = |c: &&malakt_core::Comment| c.actor.bot_id() == Some(bot.as_str());
            comments.iter().filter(by_bot).count()
        })
    };
    let say = json!({"op": "act", "act": "comment", "id": task, "body": "@m2c7yd 吾輩は猫である"});
    phone.ask(cx, say.clone()).unwrap();
    until(cx, "a reply", |cx| answered(cx) == 1);
    lock(cx);
    phone.ask(cx, say).unwrap();
    until(cx, "a reply while locked", |cx| answered(cx) == 2);
    assert!(cx.update(|cx| db::locked(cx)));
    phone.wait(cx, "the end of the reply", |info| {
        info["autos"]["answering"] == json!([])
    });
    let sheet = json!({"op": "screen", "view": "task", "id": task});
    let shown = phone.ask(cx, sheet).unwrap();
    let rows = shown["timeline"].as_array().unwrap().iter();
    let bodies = rows.filter(|row| row["who"]["id"] == bot.as_str());
    let bodies: Vec<_> = bodies.map(|row| &row["body"]).collect();
    assert_eq!(bodies, ["名前はまだ無い"; 2]);
}

fn mind(bot: &str, chat: &str, more: Value) -> Value {
    let mut ask = json!({"op": "native", "action": "mind", "bot": bot, "chat": chat});
    for (key, value) in more.as_object().unwrap() {
        ask[key] = value.clone();
    }
    ask
}

#[gpui_kit::test]
fn the_phone_shows_and_chooses_the_model_of_a_bot_of_the_pc(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let used = Arc::new(Mutex::new(Vec::new()));
    let log = used.clone();
    let answers = move |body: &Value, on_text: &dyn Fn(&str)| {
        log.lock().unwrap().push(body["model"].clone());
        on_text("名前はまだ無い");
        ended("名前はまだ無い")
    };
    let (_dir, bot) = start_answering(cx, Arc::new(answers));
    turn_on(cx);
    let phone = Synced::joined(cx);
    let shown = phone.ask(cx, mind(&bot, "", json!({}))).unwrap();
    assert_eq!(shown["service"]["id"], "claude");
    assert_eq!(shown["service"]["kind"], "pc");
    assert_ne!(shown["modelName"], "");
    let services = shown["services"].as_array().unwrap();
    assert!(services.iter().any(|row| row["id"] == "claude"));
    let fitted = phone.ask(cx, mind("", "fit:openai", json!({}))).unwrap();
    assert_eq!(fitted["service"]["id"], "openai");
    let kept = phone.ask(cx, mind("", "", json!({}))).unwrap();
    assert_eq!(kept["service"]["id"], "claude");
    let models = shown["models"].as_array().unwrap();
    let other = models.iter().find(|row| row["id"] != shown["model"]);
    let other = other.unwrap()["id"].clone();
    let said = phone
        .ask(cx, mind(&bot, "", json!({"model": other})))
        .unwrap();
    assert_eq!(said["model"], other);
    let shown = phone.ask(cx, mind(&bot, "", json!({}))).unwrap();
    assert_eq!(shown["model"], other);
    let chat = malakt_core::new_id();
    let ask = json!({"op": "native", "action": "ask",
        "original": {"id": chat, "bot": bot}, "values": {"message": "吾輩は猫である"}});
    phone.ask(cx, ask).unwrap();
    assert_eq!(used.lock().unwrap().last(), Some(&other));
    let shown = phone.ask(cx, mind(&bot, &chat, json!({}))).unwrap();
    assert_eq!(shown["model"], other);
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_phone_turns_a_setting_of_the_model_of_the_pc_on(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let (_store, bot, _) = start_with_bot(cx);
    let dir = tempfile::tempdir().unwrap();
    let agent = add_acp_agent(cx, dir.path());
    turn_on(cx);
    let phone = Synced::joined(cx);
    let choose = json!({"service": agent.as_str()});
    phone.ask(cx, mind(&bot, "", choose)).unwrap();
    let choose = json!({"model": "y9fz3wqd"});
    phone.ask(cx, mind(&bot, "", choose)).unwrap();
    let list = json!({"models": true, "again": true});
    let told = phone.ask(cx, mind(&bot, "", list)).unwrap();
    let fast = &told["controls"][0];
    assert_eq!(
        [&fast["id"], &fast["name"], &fast["value"], &fast["usual"]],
        ["fast", "Fast", "off", "off"],
        "{told}"
    );
    let turn = json!({"param": {"id": "fast", "value": "on"}});
    let told = phone.ask(cx, mind(&bot, "", turn)).unwrap();
    assert_eq!(told["controls"][0]["value"], "on");
    let told = phone.ask(cx, mind(&bot, "", json!({}))).unwrap();
    assert_eq!(told["controls"][0]["value"], "on");
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_models_of_an_agent_are_read_in_the_shell_that_was_asked_for(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let _kept = start_with_bot(cx);
    let dir = tempfile::tempdir().unwrap();
    let agent = add_acp_agent(cx, dir.path());
    let mut here = Here::opened(cx);
    let of = format!("fit:{}", agent.as_str());
    let told = here.ask(
        cx,
        json!({"do": "mind", "chat": of, "models": true, "shell": "w5t2"}),
    );
    assert_eq!(told.get("error"), None, "{told}");
    let key = malakt_ai::acp_options::models_key(agent, Some("w5t2"));
    let saved = cx.update(|cx| {
        let db = db::shared(cx).read(cx);
        db.store.setting("ai.agent_models").unwrap()
    });
    let saved: Value = serde_json::from_str(&saved.unwrap()).unwrap();
    assert!(saved[&key].is_array(), "{saved}");
}

fn usage(bot: &str, chat: &str, how: &str) -> Value {
    json!({"op": "native", "action": "usage", "bot": bot, "chat": chat, "how": how, "values": {}})
}

#[gpui_kit::test]
fn the_phone_shows_the_context_and_the_bill_of_a_chat_of_the_pc(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let answers = |_: &Value, _: &dyn Fn(&str)| {
        let mut said = ended("名前はまだ無い");
        said["usage"] = json!({"input_tokens": 30_000, "output_tokens": 10_000});
        said
    };
    let (dir, bot) = start_answering(cx, Arc::new(answers));
    turn_on(cx);
    let phone = Synced::joined(cx);
    let told = phone.ask(cx, usage(&bot, "", "see")).unwrap();
    assert_eq!(told["usage"]["head"]["sub"], "API 料金", "{told}");
    assert_eq!(told["usage"]["face"]["text"], "$0.00");
    assert_eq!(told["usage"]["context"], Value::Null);
    let chat = malakt_core::new_id();
    let ask = json!({"op": "native", "action": "ask",
        "original": {"id": chat, "bot": bot}, "values": {"message": "吾輩は猫である"}});
    phone.ask(cx, ask).unwrap();
    let told = phone.ask(cx, usage(&bot, &chat, "now")).unwrap();
    let context = &told["usage"]["context"];
    assert!(
        context["text"].as_str().unwrap().starts_with("40K / "),
        "{told}"
    );
    let parts = context["parts"].as_array().unwrap();
    assert!(parts.iter().any(|part| part["label"] == "ツール定義"));
    drop(dir);
}

fn talked(cx: &mut TestAppContext, bot: &str, items: Value) -> String {
    let chat = malakt_core::new_id();
    let saved = json!({"id": chat, "bot": bot, "turns": [], "items": items}).to_string();
    let key = format!("ai.chat.{chat}");
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store.set_setting(&key, Some(&saved)).unwrap();
            cx.notify();
        })
    });
    cx.run_until_parked();
    chat
}

#[gpui_kit::test]
fn the_phone_opens_a_file_of_a_chat_that_is_on_the_pc(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let (dir, bot, _) = start_with_bot(cx);
    turn_on(cx);
    let (kept, out) = (dir.path().join("q7xk2mvp"), dir.path().join("w4n9zt"));
    std::fs::write(&kept, "吾輩は猫である。").unwrap();
    let files = json!([{"name": "h3nd8w.png", "path": kept, "image": true}, {"name": "y9fz3w.txt", "path": "", "image": false}]);
    let chat = talked(cx, &bot, json!([{"k": "files", "f": files}]));
    let phone = Synced::joined(cx);
    let file = |n: usize| json!({"op": "native", "action": "chat_file", "id": chat, "bot": bot, "at": 0, "n": n, "path": out});
    phone.ask(cx, file(0)).unwrap();
    assert_eq!(std::fs::read_to_string(&out).unwrap(), "吾輩は猫である。");
    let gone = phone.ask(cx, file(1)).unwrap_err().to_string();
    assert!(gone.contains(&ai::file_missing("y9fz3w.txt")), "{gone}");
}

#[gpui_kit::test]
fn the_phone_copies_the_resume_command_that_the_pc_runs(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let (_dir, bot, _) = start_with_bot(cx);
    turn_on(cx);
    let run = json!({"cli": "claude", "id": "q7xk2mvp", "shell": "/bin/sh", "dir": ""});
    let chat = talked(cx, &bot, json!([{"k": "agent", "run": run}]));
    let phone = Synced::joined(cx);
    let ask = json!({"op": "screen", "view": "talk", "bot": bot, "id": chat});
    for (program, line) in [
        (None, "claude --resume q7xk2mvp"),
        (Some("k7vh9p"), "k7vh9p --resume q7xk2mvp"),
    ] {
        cx.update(|cx| {
            ai::shared(cx).update(cx, |s, _| s.agent_program = program.map(str::to_owned))
        });
        let shown = phone.ask(cx, ask.clone()).unwrap().to_string();
        assert!(
            shown.contains(&format!("\"command\":\"{line}\"")),
            "{shown}"
        );
    }
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_phone_continues_an_agent_in_a_terminal_of_the_pc(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let (dir, _, _) = start_with_bot(cx);
    turn_on(cx);
    std::fs::write(dir.path().join("k7vh9p"), "echo \"m5zx82 $*\"\n").unwrap();
    cx.update(|cx| ai::shared(cx).update(cx, |s, _| s.agent_program = Some("sh ./k7vh9p".into())));
    let phone = Synced::joined(cx);
    let run = json!({"cli": "claude", "id": "q7xk2mvp", "shell": "/bin/sh", "dir": dir.path()});
    let ask = json!({"op": "native", "action": "continue_run", "run": run});
    let made = phone.ask(cx, ask).unwrap();
    assert!(made["terminal"].is_u64());
    assert!(made["pc"].is_string());
    let shows = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let terms = malakt_mahoz::term::shared(cx);
            let tabs = &terms.read(cx).tabs;
            tabs.iter()
                .any(|tab| tab.terminal.tail(50).contains("m5zx82 --resume q7xk2mvp"))
        })
    };
    for _ in 0..1500 {
        cx.run_until_parked();
        if shows(cx) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("続きがターミナルに出ない");
}

#[gpui_kit::test]
fn the_phone_shows_what_is_left_of_the_plan_of_an_agent_of_the_pc(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let (_dir, bot, _) = start_with_bot(cx);
    turn_on(cx);
    let left = Arc::new(Mutex::new(0.6));
    let shown = left.clone();
    cx.update(|cx| {
        let run = move |command: &str, _: &malakt_ai::shell::Shell| {
            assert_eq!(command, malakt_ai::usage::AGY_USAGE);
            let bucket = json!({"window": "weekly", "remaining_fraction": *shown.lock().unwrap()});
            let group = json!({"name": "q7xk2mvp", "buckets": [bucket]});
            Ok(json!({ "groups": [group] }).to_string())
        };
        malakt_mahoz::usage::set_shell_run(Arc::new(run), cx);
    });
    let phone = Synced::joined(cx);
    phone
        .ask(cx, mind(&bot, "", json!({"service": "acp-agy"})))
        .unwrap();
    let see = |cx: &mut TestAppContext, how: &str| {
        phone.ask(cx, usage(&bot, "", how)).unwrap()["usage"].take()
    };
    let told = see(cx, "see");
    assert_eq!(told["face"]["text"], "残り 60%");
    assert_eq!(told["rows"][0]["text"], "残り 60%");
    assert_ne!(told["shell"], Value::Null);
    *left.lock().unwrap() = 0.25;
    assert_eq!(see(cx, "open")["face"]["text"], "残り 60%");
    assert_eq!(see(cx, "retry")["face"]["text"], "残り 25%");
}

#[gpui_kit::test]
fn a_phone_on_its_own_reads_the_plan_of_an_agent_from_the_pc(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    start(cx);
    turn_on(cx);
    cx.update(|cx| {
        let run = |_: &str, _: &malakt_ai::shell::Shell| {
            let bucket = json!({"window": "weekly", "remaining_fraction": 0.6});
            let group = json!({"name": "q7xk2mvp", "buckets": [bucket]});
            Ok(json!({ "groups": [group] }).to_string())
        };
        malakt_mahoz::usage::set_shell_run(Arc::new(run), cx);
    });
    let bot = Bot::joined(cx);
    let ask = json!({"do": "agent", "call": "c1", "agent": "acp-agy", "usage": "antigravity"});
    let told = during(cx, || bot.guest.ask(ask, WAIT).unwrap());
    assert_eq!(told["meter"]["windows"][0]["percent"], 40.);
    let ask = json!({"do": "agent", "call": "t5ck83", "agent": "", "officialUsage": "cursor"});
    let told = during(cx, || bot.guest.ask(ask, WAIT).unwrap());
    assert_eq!(told["error"], "未取得");
    assert!(told["meter"].is_null());
    let ask = json!({"do": "agent", "call": "h4wq8n", "agent": "", "officialUsage": "claude-code"});
    let told = during(cx, || bot.guest.ask(ask, WAIT).unwrap());
    assert_eq!(told["error"], "未設定");
    let prompt = told["help"]["prompt"].as_str().unwrap();
    assert!(prompt.contains("claude-statusline.json"), "{prompt}");
}

#[gpui_kit::test]
fn the_phone_shows_why_the_pc_cannot_reach_a_local_server(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("e6r9tb")).unwrap();
    malakt_core::lock::enable(&mut store).unwrap();
    let bot = store.create_ai_bot("m2c7yd", "").unwrap().id;
    store
        .set_setting("ai.local.url", Some("https://h4wq8n1z.example:18443"))
        .unwrap();
    let trusted = Arc::new(Mutex::new(false));
    let known = trusted.clone();
    let asked = Arc::new(Mutex::new(0));
    let count = asked.clone();
    cx.executor().allow_parking();
    cx.update(|cx| {
        cx.set_global(Reach(Arc::new(|_| vec![IpAddr::from([127, 0, 0, 1])])));
        let config = AiConfig {
            keys: Arc::new(MemoryKeys::default()),
            env: Arc::new(|_| None),
            probe: Arc::new(move |url, _| {
                *count.lock().unwrap() += 1;
                let open = url == "https://h4wq8n1z.example:18443/v1/models";
                match open && *known.lock().unwrap() {
                    true => Ok((200, json!({"data": [{"id": "q7xk2mvp"}, {"id": "h4wq8n1z"}, {"id": "y9fz3wqd"}]}).to_string())),
                    false => Err("名前はまだ無い。\ny9fz3wqd".into()),
                }
            }),
            ..AiConfig::default()
        };
        malakt_mahoz::init_with(store, config, cx);
        wait_for_rooms(cx);
        db::unlock(cx);
    });
    turn_on(cx);
    let phone = Synced::joined(cx);
    phone
        .ask(cx, mind(&bot, "", json!({"service": "local"})))
        .unwrap();
    let list = mind(&bot, "", json!({"models": true, "again": true}));
    let said = phone.ask(cx, list.clone()).unwrap();
    let why = said["fault"].as_str().unwrap();
    assert!(why.starts_with("PC「"), "{why}");
    assert!(why.ends_with("」: 名前はまだ無い。"), "{why}");
    *trusted.lock().unwrap() = true;
    let ids = |said: &Value| -> Vec<Value> {
        let rows = said["models"].as_array().unwrap();
        rows.iter().map(|row| row["id"].clone()).collect()
    };
    let said = phone.ask(cx, list.clone()).unwrap();
    assert_eq!(said["fault"], Value::Null);
    let all = ids(&said);
    assert_eq!(all, ["h4wq8n1z", "q7xk2mvp", "y9fz3wqd"]);
    for _ in 0..3 {
        let said = phone.ask(cx, mind(&bot, "", json!({}))).unwrap();
        assert_eq!(ids(&said), all);
        let said = phone.ask(cx, list.clone()).unwrap();
        assert_eq!(ids(&said), all);
    }
    let_pass(cx, Duration::from_millis(1000));
    let before = *asked.lock().unwrap();
    let_pass(cx, Duration::from_millis(1000));
    assert_eq!(*asked.lock().unwrap(), before);
    *trusted.lock().unwrap() = false;
    let said = phone.ask(cx, list).unwrap();
    assert!(said["fault"].is_string());
    assert_eq!(ids(&said), all);
}

#[gpui_kit::test]
fn a_phone_that_only_looks_sees_the_model_and_leaves_it(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let (_dir, bot, _) = start_with_bot(cx);
    turn_on(cx);
    let phone = Synced::joined(cx);
    let id = phones(cx)[0].id.clone();
    with(cx, |remote, cx| remote.can_edit(&id, false, cx));
    phone.wait(cx, "閲覧のみになる", |info| info["can"] == false);
    let before = phone.ask(cx, mind(&bot, "", json!({}))).unwrap();
    let models = before["models"].as_array().unwrap();
    let other = models.iter().find(|row| row["id"] != before["model"]);
    let other = other.unwrap()["id"].clone();
    assert!(phone
        .ask(cx, mind(&bot, "", json!({"model": other})))
        .is_err());
    let after = phone.ask(cx, mind(&bot, "", json!({}))).unwrap();
    assert_eq!(after["model"], before["model"]);
}

#[gpui_kit::test]
fn reading_the_model_does_not_tell_the_phone_to_read_again(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let (_dir, bot, _) = start_with_bot(cx);
    turn_on(cx);
    let phone = Synced::joined(cx);
    phone.ask(cx, mind(&bot, "", json!({}))).unwrap();
    phone.copied(cx);
    let before = phone.info()["changes"].clone();
    for _ in 0..3 {
        phone.ask(cx, mind(&bot, "", json!({}))).unwrap();
        cx.run_until_parked();
    }
    assert_eq!(phone.info()["changes"], before);
}

fn tailscale() -> IpAddr {
    IpAddr::from([100, 101, 7, 4])
}

fn with_tailscale(cx: &mut TestAppContext) {
    let here = IpAddr::from([127, 0, 0, 1]);
    let reach = Reach(Arc::new(move |outside| match outside {
        true => vec![here, tailscale()],
        false => vec![here],
    }));
    let store = Store::open_in_memory().unwrap();
    start_on(cx, store, Arc::new(MemoryKeys::default()), reach);
}

fn passkey(cx: &mut TestAppContext) -> Arc<Mutex<Vec<String>>> {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let log = asked.clone();
    cx.update(|cx| {
        cx.set_global(Passkey(Arc::new(move |request| {
            log.lock().unwrap().push(request.action);
            Ok(())
        })))
    });
    asked
}

fn says(cx: &mut TestAppContext, window: AnyWindowHandle, text: &str) -> bool {
    let mut found = false;
    ui(cx, window, |window, _| {
        found = window
            .try_find_by_label(text)
            .is_some_and(|label| label.visible());
    });
    found
}

#[gpui_kit::test]
fn the_window_adds_names_and_removes_a_phone(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    start(cx);
    passkey(cx);
    let window = sync(cx);
    until(cx, "QR が出る", |cx| door(cx).code.is_some());
    assert!(visible(cx, window, "sync-code"));
    let text = door(cx).code.unwrap();
    click(cx, window, "sync-code-turn");
    assert!(!found(cx, window, "sync-code"));
    click(cx, window, "sync-typed");
    let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(copied, door(cx).typed);
    click(cx, window, "sync-code-turn");
    assert!(visible(cx, window, "sync-code"));
    click(cx, window, ("sync-new-access", 1usize));

    let asked = asks_to_join(cx, &text, "h3n07f");
    assert!(!found(cx, window, "sync-code"));
    assert!(says(cx, window, "h3n07f"));
    click(cx, window, "sync-yes");
    during(cx, || asked.wait().unwrap());
    assert!(!phones(cx)[0].can_edit);
    assert!(visible(cx, window, ("sync-device", 0usize)));
    click(cx, window, ("sync-access", 0usize));
    ui(cx, window, |window, cx| click_menu_item(window, "編集", cx));
    assert!(phones(cx)[0].can_edit);

    click(cx, window, ("sync-remove", 0usize));
    click(cx, window, "sync-remove-no");
    assert_eq!(phones(cx).len(), 1);
    click(cx, window, ("sync-remove", 0usize));
    click(cx, window, "sync-remove-yes");
    assert!(phones(cx).is_empty());

    assert!(visible(cx, window, "sync-add"));
    window
        .update(cx, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    assert_eq!(door(cx), Door::default());
}

#[gpui_kit::test]
fn the_door_stays_open_without_the_window_while_a_phone_is_registered(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    start(cx);
    passkey(cx);
    assert!(!door(cx).on);
    let window = sync(cx);
    until(cx, "QR が出る", |cx| door(cx).code.is_some());
    let phone = Handset::joined(cx);
    window
        .update(cx, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    assert!(door(cx).on);
    phone.open(cx);

    let window = sync(cx);
    assert!(visible(cx, window, ("sync-device", 0usize)));
    assert!(!found(cx, window, "sync-code"));
    click(cx, window, "sync-add");
    assert!(visible(cx, window, "sync-code"));
    click(cx, window, "sync-code-stop");
    assert!(!found(cx, window, "sync-code"));
    assert_eq!(door(cx).code, None);
    window
        .update(cx, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    let id = phones(cx)[0].id.clone();
    with(cx, |remote, cx| remote.remove(&id, cx));
    assert_eq!(door(cx), Door::default());
}

#[gpui_kit::test]
fn no_keeps_the_phone_out_and_closing_the_window_takes_back_the_code(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    start(cx);
    turn_on(cx);
    let window = sync(cx);
    let text = door(cx).code.unwrap();
    let asked = asks_to_join(cx, &text, "h3n07f");
    click(cx, window, "sync-no");
    assert!(during(cx, || asked.wait().is_err()));
    assert!(phones(cx).is_empty());
    click(cx, window, "sync-add");
    let text = door(cx).code.unwrap();
    let asked = asks_to_join(cx, &text, "h3n07f");
    window
        .update(cx, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    assert!(during(cx, || asked.wait().is_err()));
    assert_eq!(door(cx).code, None);
    assert!(phones(cx).is_empty());
}

#[gpui_kit::test]
fn a_pc_without_the_lock_turns_it_on_first_and_goes_on_to_the_code(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let reach = Reach(Arc::new(|_| vec![IpAddr::from([127, 0, 0, 1])]));
    start_unlocked(
        cx,
        Store::open_in_memory().unwrap(),
        Arc::new(MemoryKeys::default()),
        reach,
    );
    let asked = passkey(cx);
    let window = sync(cx);
    assert!(!found(cx, window, "sync-outside"));
    click(cx, window, "sync-lock");
    until(cx, "QR が出る", |cx| door(cx).code.is_some());
    assert!(cx.update(|cx| db::lock_enabled(cx)));
    assert!(visible(cx, window, "sync-code"));
    assert_eq!(asked.lock().unwrap().len(), 1);
}

#[gpui_kit::test]
fn a_locked_pc_neither_opens_the_window_nor_says_yes(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    start(cx);
    passkey(cx);
    turn_on(cx);
    let window = sync(cx);
    let text = door(cx).code.unwrap();
    let asked = asks_to_join(cx, &text, "h3n07f");
    let shown = door(cx).joining.unwrap().1;
    lock(cx);
    assert_eq!(door(cx).joining, None);
    with(cx, |remote, cx| remote.allow(shown, cx));
    assert!(during(cx, || asked.wait().is_err()));
    assert!(phones(cx).is_empty());
    for id in ["sync-yes", "sync-code", "sync-add"] {
        assert!(!found(cx, window, id), "{id}");
    }
    assert!(visible(cx, window, "sync-unlock"));
    window
        .update(cx, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    assert!(cx.update(sync_window::open).unwrap().is_none());
    assert!(cx.update(|cx| sync_window::window(cx)).is_none());
    cx.update(db::unlock);
    let window = sync(cx);
    assert!(visible(cx, window, "sync-code"));
}

#[gpui_kit::test]
fn the_window_says_when_there_is_no_network_and_looks_again(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let here = Arc::new(Mutex::new(Vec::<IpAddr>::new()));
    let seen = here.clone();
    start_on(
        cx,
        Store::open_in_memory().unwrap(),
        Arc::new(MemoryKeys::default()),
        Reach(Arc::new(move |_| seen.lock().unwrap().clone())),
    );
    let window = sync(cx);
    until(cx, "調べ終わる", |cx| {
        let door = door(cx);
        door.on && !door.busy
    });
    assert!(!found(cx, window, "sync-code"));
    *here.lock().unwrap() = vec![IpAddr::from([127, 0, 0, 1])];
    click(cx, window, "sync-look");
    until(cx, "QR が出る", |cx| door(cx).code.is_some());
    assert!(visible(cx, window, "sync-code"));
}

struct ClosedKeys;

impl KeyStore for ClosedKeys {
    fn read(&self, _: &str, _: &str) -> Result<Option<String>, String> {
        Err(malakt_ai::fault("名前はまだ無い。", "q7xk2mvp"))
    }

    fn write(&self, _: &str, _: &str, _: &str) -> Result<(), String> {
        Err(malakt_ai::fault("名前はまだ無い。", "q7xk2mvp"))
    }

    fn remove(&self, _: &str, _: &str) -> Result<(), String> {
        Err(malakt_ai::fault("名前はまだ無い。", "q7xk2mvp"))
    }
}

#[gpui_kit::test]
fn the_window_says_in_one_line_why_the_phone_cannot_connect(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let reach = Reach(Arc::new(|_| vec![IpAddr::from([127, 0, 0, 1])]));
    let store = Store::open_in_memory().unwrap();
    start_on(cx, store, Arc::new(ClosedKeys), reach);
    let window = sync(cx);
    until(cx, "理由が出る", |cx| door(cx).error.is_some());
    assert!(says(cx, window, "名前はまだ無い。"));
    assert!(visible(cx, window, "sync-problem"));
    assert!(!found(cx, window, "sync-add"));
}

#[gpui_kit::test]
fn tailscale_is_not_shown_where_it_is_not_there(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    start(cx);
    turn_on(cx);
    let window = sync(cx);
    assert!(!found(cx, window, "sync-outside"));
}

#[gpui_kit::test]
fn tailscale_starts_off_and_one_switch_tells_its_address_to_every_phone(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    with_tailscale(cx);
    turn_on(cx);
    let window = sync(cx);
    let bot = Bot::joined(cx);
    let here = IpAddr::from([127, 0, 0, 1]);
    let told = |cx: &mut TestAppContext| {
        let hello = json!({"do": "hello", "app": "a1", "lock": true});
        during(cx, || bot.guest.ask(hello, WAIT)).unwrap()["addresses"].clone()
    };
    assert!(!door(cx).outside);
    assert_eq!(told(cx), json!([here]));
    lock(cx);
    with(cx, |remote, cx| remote.set_outside(true, cx));
    assert!(!door(cx).outside);
    cx.update(db::unlock);
    cx.run_until_parked();
    click(cx, window, "sync-outside");
    assert!(door(cx).outside);
    click(cx, window, "sync-outside");
    assert!(!door(cx).outside);
}

#[gpui_kit::test]
fn turning_tailscale_off_hangs_up_only_the_lines_that_came_over_it(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    with_tailscale(cx);
    own_phone(cx);
    turn_on(cx);
    with(cx, |remote, cx| remote.set_outside(true, cx));
    cx.run_until_parked();
    let inbox = with(cx, |remote, _| remote.inbox());
    let open = |from: IpAddr| {
        let hung = Arc::new(Mutex::new(false));
        let heard = hung.clone();
        let mut line = Line::here("q7xk2mvp", |_| true, move || *heard.lock().unwrap() = true);
        line.from = Some(from);
        inbox.opened(&line);
        hung
    };
    let near = open(IpAddr::from([127, 0, 0, 1]));
    let far = open(tailscale());
    cx.run_until_parked();
    with(cx, |remote, cx| remote.set_outside(false, cx));
    until(cx, "吾輩は猫である", |_| *far.lock().unwrap());
    assert!(!*near.lock().unwrap());
}

#[gpui_kit::test]
fn a_locked_pc_goes_on_working_for_the_phones_and_stays_locked(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let _dir = start_on_disk(cx);
    make_task(cx, "吾輩は猫である");
    let phone = Synced::joined(cx);
    let id = phones(cx)[0].id.clone();
    lock(cx);
    assert!(phone.sees(cx, "吾輩は猫である"));
    phone.ask(cx, add("名前はまだ無い")).unwrap();
    assert_eq!(titles(cx).len(), 2);
    let made = phone.phone.does(cx, json!({"do": "open"})).unwrap();
    assert!(made["terminal"].is_u64());
    phone
        .phone
        .ask(json!({"link": "rest", "now": true}))
        .unwrap();
    phone.open(cx, true);
    assert_eq!(phone.info()["can"], true);
    assert!(cx.update(|cx| db::locked(cx)));
    with(cx, |remote, cx| {
        remote.can_edit(&id, false, cx);
        remote.remove(&id, cx);
        remote.offer(cx);
    });
    assert!(phones(cx)[0].can_edit);
    assert_eq!(door(cx).code, None);
}

#[gpui_kit::test]
fn a_command_of_the_phone_goes_on_while_the_pc_is_locked(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    start(cx);
    turn_on(cx);
    let bot = Bot::joined(cx);
    let (pid, answer) = bot.starts_a_long_command(cx, "c5");
    lock(cx);
    let_pass(cx, Duration::from_millis(800));
    assert!(answer.try_recv().is_err());
    assert!(runs(&pid));
    let _ = bot.guest.send(json!({"do": "stop", "call": "c5"}));
    said(cx, "止まる", &answer).unwrap();
    assert!(!runs(&pid));
}

#[gpui_kit::test]
fn a_phone_joins_with_the_sixteen_letters_typed_in(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    start(cx);
    turn_on(cx);
    code(cx);
    let typed = door(cx).typed.unwrap();
    let phone = Handset::new();
    let shown = phone
        .native(
            "typing",
            json!({"text": typed.to_lowercase().replace(' ', "")}),
        )
        .unwrap();
    assert_eq!(shown, json!({"text": typed, "done": true}));
    let ask = json!({"code": typed.to_lowercase(), "name": "h3n07f", "lock": true});
    during(cx, || phone.native("join", ask).unwrap());
    until(cx, "PC に確認が出る", |cx| door(cx).joining.is_some());
    assert_eq!(door(cx).typed, None);
    let asked = door(cx).joining.unwrap().1;
    with(cx, |remote, cx| remote.allow(asked, cx));
    let joined = during(cx, || phone.native("joined", json!({})).unwrap());
    assert_eq!(joined["pc"]["port"], door(cx).port.unwrap());
    assert_eq!(phones(cx).len(), 1);
}

#[gpui_kit::test]
fn wrong_letters_typed_again_and_again_make_a_new_code(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    start(cx);
    turn_on(cx);
    code(cx);
    let before = door(cx).typed.unwrap();
    let port = malakt_link::typed::port(&before);
    let guesses = || {
        for _ in 0..5 {
            use std::io::{Read, Write};
            let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            stream.write_all(&[3, 0, 48]).unwrap();
            stream.write_all(&[7; 48]).unwrap();
            let _ = stream.read(&mut [0; 8]);
        }
    };
    during(cx, guesses);
    until(cx, "コードが変わる", |cx| {
        door(cx).typed.is_some_and(|typed| typed != before)
    });
}

#[gpui_kit::test]
fn the_window_opens_from_the_settings_and_from_a_profile(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    start(cx);
    let base = tempfile::tempdir().unwrap();
    let work = profiles::add(base.path(), "w5hk8d").unwrap();
    let opened = Arc::new(Mutex::new(Vec::new()));
    let log = opened.clone();
    let launch: profiles::Launch = Arc::new(move |_, id| {
        log.lock().unwrap().push(id.to_owned());
        Ok(())
    });
    cx.update(|cx| cx.set_global(Profiles::at(base.path().to_owned(), String::new(), launch)));
    let (window, view) = open(cx, wide());
    let closes = |cx: &mut TestAppContext| {
        let shown = cx.update(|cx| sync_window::window(cx)).expect("開く");
        shown
            .update(cx, |_, window, _| window.remove_window())
            .unwrap();
        cx.run_until_parked();
    };
    open_section(cx, window, &view, CustomizeSection::Remote);
    click(cx, window, "open-sync");
    closes(cx);
    press(cx, window, "escape");
    click(cx, window, "profile-menu");
    click(cx, window, "profile-sync");
    closes(cx);

    click(cx, window, "profile-menu");
    let mut at = None;
    ui(cx, window, |window, _| {
        at = Some(window.find(("profile-row", 1usize)).bounds().center())
    });
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_down(at.unwrap(), MouseButton::Right, Modifiers::default());
    v.simulate_mouse_up(at.unwrap(), MouseButton::Right, Modifiers::default());
    v.run_until_parked();
    ui(cx, window, |window, cx| {
        click_menu_item(window, sync_window::TITLE, cx)
    });
    assert!(cx.update(|cx| sync_window::window(cx)).is_none());
    assert_eq!(*opened.lock().unwrap(), std::slice::from_ref(&work.id));
    assert!(profiles::take_sync(base.path(), &work.id));
    assert!(!profiles::take_sync(base.path(), &work.id));
}

#[gpui_kit::test]
fn the_sync_window_stays_inside_its_round_corners(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    start(cx);
    turn_on(cx);
    let window = sync(cx);
    let look = |cx: &mut TestAppContext, at: &str| {
        for choice in [Choice::Light, Choice::Dark] {
            ui(cx, window, |window, cx| {
                theme::set(choice, window, cx).unwrap()
            });
            round_corners_show_what_is_around(cx, window, &format!("{at} {choice:?}"));
        }
    };
    look(cx, "QR");
    let text = door(cx).code.unwrap();
    let asked = asks_to_join(cx, &text, "h3n07f");
    look(cx, "確認");
    click(cx, window, "sync-yes");
    during(cx, || asked.wait().unwrap());
    look(cx, "一覧");
    click(cx, window, ("sync-remove", 0usize));
    look(cx, "取り消し");
}

fn own_phone(cx: &mut TestAppContext) {
    let peer = |name: &str, user: u64, os: &str, online: bool| {
        json!({"DNSName": format!("{name}.q7xk2mvp.example."), "UserID": user, "OS": os,
            "Online": online, "TailscaleIPs": ["127.0.0.1"]})
    };
    let status = json!({"Self": {"UserID": 7}, "Peer": {
        "a": peer("r8vd2k", 7, "iOS", false),
        "b": peer("k3zt9w", 7, "android", true),
        "c": peer("w5hq1n", 8, "iOS", true),
        "d": peer("n2jf6x", 7, "linux", true),
    }});
    cx.update(|cx| cx.set_global(Peers(Arc::new(move || Ok(status.clone())))));
}

fn asked_on_the_phone(cx: &mut TestAppContext, ear: &Ear) -> Code {
    let mut heard = None;
    until(cx, "スマホに確認が出る", |_| {
        heard = ear.wait("q7xk2mvp");
        heard.is_some()
    });
    heard.unwrap()
}

#[gpui_kit::test]
fn a_phone_chosen_from_the_list_of_tailscale_joins_after_yes_on_the_phone(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    with_tailscale(cx);
    own_phone(cx);
    turn_on(cx);
    let window = sync(cx);
    assert!(!found(cx, window, ("sync-near", 0usize)));
    click(cx, window, "sync-outside");
    until(cx, "端末の一覧が出る", |cx| {
        !door(cx).near.is_empty()
    });
    let names: Vec<String> = door(cx).near.into_iter().map(|near| near.name).collect();
    assert_eq!(names, ["k3zt9w", "r8vd2k"]);
    assert!(found(cx, window, ("sync-ask", 0usize)));
    assert!(!found(cx, window, ("sync-ask", 1usize)));

    click(cx, window, ("sync-ask", 0usize));
    until(cx, "開いていない", |cx| door(cx).error.is_some());
    assert!(visible(cx, window, "sync-problem"));
    assert!(visible(cx, window, "sync-add"));
    assert_eq!(door(cx).asking, None);

    let ear = Ear::start(&[IpAddr::from([127, 0, 0, 1])]).unwrap();
    click(cx, window, ("sync-ask", 0usize));
    assert!(found(cx, window, "sync-asking"));
    asked_on_the_phone(cx, &ear);
    ear.answer(false).unwrap();
    until(cx, "いいえが届く", |cx| door(cx).asking.is_none());
    assert!(phones(cx).is_empty());

    click(cx, window, ("sync-ask", 0usize));
    asked_on_the_phone(cx, &ear);
    lock(cx);
    until(cx, "ロックでやめる", |cx| door(cx).asking.is_none());
    until(cx, "スマホの確認も消える", |_| {
        ear.wait("q7xk2mvp").is_none()
    });
    cx.update(db::unlock);
    cx.run_until_parked();

    click(cx, window, ("sync-ask", 0usize));
    let code = asked_on_the_phone(cx, &ear);
    ear.answer(true).unwrap();
    let keys = Keys::generate().unwrap();
    during(cx, || {
        join(code, &keys, "h3n07f").unwrap().wait().unwrap();
    });
    assert_eq!(phones(cx)[0].name, "h3n07f");
    assert_eq!(door(cx).asking, None);
}

struct Here {
    inbox: Inbox,
    line: Line,
    said: Receiver<Value>,
    next: u64,
}

impl Here {
    fn opened(cx: &mut TestAppContext) -> Self {
        let inbox = with(cx, |remote, _| remote.inbox());
        let (tx, said) = std::sync::mpsc::channel::<Value>();
        let send = move |data: &[u8]| tx.send(serde_json::from_slice(data).unwrap()).is_ok();
        let line = Line::here("q7xk2mvp", send, || {});
        inbox.opened(&line);
        let mut here = Self {
            inbox,
            line,
            said,
            next: 0,
        };
        assert_eq!(here.ask(cx, json!({"do": "hello"}))["ok"]["edit"], true);
        here
    }

    fn hears(&self, cx: &mut TestAppContext, what: &str, f: impl Fn(&Value) -> bool) -> Value {
        let mut heard = None;
        until(cx, what, |_| {
            heard = self.said.try_iter().find(&f);
            heard.is_some()
        });
        heard.unwrap()
    }

    fn ask(&mut self, cx: &mut TestAppContext, mut ask: Value) -> Value {
        self.next += 1;
        let id = self.next;
        ask["id"] = json!(id);
        self.inbox.asked(&self.line, ask);
        self.hears(cx, "返事が届く", |said| said["id"] == id)
    }

    fn lists(&mut self, cx: &mut TestAppContext) -> Value {
        self.ask(cx, json!({"do": "call", "ask": list()}))
    }
}

#[gpui_kit::test]
fn a_terminal_on_the_same_pc_works_without_the_door_and_follows_the_lock(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let _dir = start_on_disk(cx);
    make_task(cx, "吾輩は猫である。");
    let mut here = Here::opened(cx);
    with(cx, |remote, cx| remote.watch(false, cx));
    assert_eq!(door(cx), Door::default());
    assert!(here.lists(cx).to_string().contains("吾輩は猫である。"));
    let added = here.ask(cx, json!({"do": "call", "ask": add("名前はまだ無い。")}));
    assert!(added["ok"].is_object(), "{added}");
    here.hears(cx, "変化の知らせ", |said| said["event"] == "changed");
    assert!(titles(cx).contains(&"名前はまだ無い。".to_owned()));

    lock(cx);
    here.hears(cx, "ロックの知らせ", |said| {
        said["event"] == "locked"
    });
    assert!(Refusal::Locked.shows(here.lists(cx)["error"].as_str().unwrap()));
    cx.update(db::unlock);
    here.hears(cx, "解除の知らせ", |said| said["event"] == "unlocked");
    assert!(here.ask(cx, json!({"do": "hello"}))["ok"].is_object());
    assert!(here.lists(cx)["ok"].is_object());
    here.inbox.closed(&here.line);
}

#[gpui_kit::test]
fn a_connected_phone_is_shown_the_skills_in_the_folders_of_the_pc(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let _dir = start_on_disk(cx);
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join(".claude/skills/q7xk2m");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("SKILL.md"), "吾輩は猫である。").unwrap();
    let at = malakt_core::folders::Home::at(home.path());
    cx.update(|cx| malakt_mahoz::skill_folders::connect(Some(at), cx));
    let mut here = Here::opened(cx);
    let view = json!({"op": "screen", "view": "auto", "kind": "rule", "workspace": null});
    let shown = here.ask(cx, json!({"do": "call", "ask": view}));
    let rows = shown["ok"]["rows"].as_array().unwrap();
    assert!(
        rows.iter().any(|row| row["id"] == "folder:q7xk2m"),
        "{shown}"
    );
    here.inbox.closed(&here.line);
}

#[gpui_kit::test]
fn a_message_from_a_terminal_on_the_same_pc_is_answered_by_the_bot(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let (_dir, bot, said) = start_with_bot(cx);
    let mut here = Here::opened(cx);
    let chat = malakt_core::new_id();
    let say = json!({"do": "say", "bot": bot, "chat": chat, "text": "吾輩は猫である"});
    assert_eq!(here.ask(cx, say).get("error"), None);
    let done = here.hears(cx, "返答が終わる", |said| {
        said["event"] == "chat" && said["running"] == false
    });
    assert_eq!(
        (&done["chat"], &done["text"]),
        (&json!(chat), &json!("名前はまだ無い"))
    );
    assert!(said.lock().unwrap()[0].contains("吾輩は猫である"));
}

#[gpui_kit::test]
fn a_phone_in_english_reads_the_settings_of_the_pc_in_english(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let _kept = start_with_bot(cx);
    let mut here = Here::opened(cx);
    let said = here
        .ask(cx, json!({"do": "live", "lang": "en"}))
        .to_string();
    assert!(said.contains("Default ("), "{said}");
    assert!(!said.contains("標準（"), "{said}");
}

fn start_waiting(cx: &mut TestAppContext) -> (tempfile::TempDir, tempfile::TempDir, String, Here) {
    let (store, bot, _) = start_with_bot(cx);
    let dir = tempfile::tempdir().unwrap();
    let agent = add_agent_command(cx, &common::acp_agent_that_waits(dir.path()));
    let mut here = Here::opened(cx);
    let choose = json!({"do": "mind", "bot": bot, "chat": "", "service": agent.as_str()});
    assert_eq!(here.ask(cx, choose).get("error"), None);
    (store, dir, bot, here)
}

fn waits(said: &Value, mark: &str) -> bool {
    let rows = said["rows"].as_array().into_iter().flatten();
    let mut own = rows.filter(|row| row["mark"] == mark);
    own.any(|row| row["wait"]["text"] == "送信待ち")
}

fn said_in(cx: &mut TestAppContext, chat: &str) -> Vec<(String, String)> {
    let saved = cx.update(|cx| {
        let db = db::shared(cx).read(cx);
        db.store.setting(&format!("ai.chat.{chat}")).unwrap()
    });
    let saved: Value = serde_json::from_str(&saved.unwrap()).unwrap();
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let items = saved["items"].as_array().unwrap().iter();
    items
        .map(|item| (text(&item["k"]), text(&item["t"])))
        .collect()
}

#[gpui_kit::test]
fn a_message_sent_from_the_phone_while_the_bot_thinks_joins_the_running_answer(
    cx: &mut TestAppContext,
) {
    if ran_in_its_own_process() {
        return;
    }
    let (_store, dir, bot, mut here) = start_waiting(cx);
    let (asked, gate) = (dir.path().join("asked"), dir.path().join("gate"));
    let front = cx.update(|cx| ai::shared(cx).read(cx).chat_id().to_owned());
    for (round, chat) in [front, malakt_core::new_id()].into_iter().enumerate() {
        let say = json!({"do": "say", "bot": bot, "chat": chat, "text": "吾輩は猫である"});
        assert_eq!(here.ask(cx, say.clone()).get("error"), None);
        here.hears(cx, "書きはじめる", |said| {
            said["running"] == true && said["text"] == "書生という"
        });
        let mut more = say.clone();
        more["text"] = json!("どこで生れたか");
        more["steer"] = json!(true);
        more["mark"] = json!("m9z4q");
        let taken = here.ask(cx, more.clone());
        assert_eq!(taken["ok"], json!({"taken": true, "shown": true}));
        here.hears(cx, "送信待ちが出る", |said| waits(said, "m9z4q"));
        if round == 0 {
            cx.update(|cx| ai::shared(cx).update(cx, |s, cx| s.clear(cx)));
            more["text"] = json!("見当がつかぬ");
            more["mark"] = json!("t8k3v");
            let taken = here.ask(cx, more.clone());
            assert_eq!(taken["ok"]["taken"], true, "{taken}");
            here.hears(cx, "裏でも送信待ちが出る", |said| {
                waits(said, "m9z4q") && waits(said, "t8k3v")
            });
        }
        std::fs::write(&gate, "").unwrap();
        here.hears(cx, "返答が終わる", |said| {
            said["event"] == "chat" && said["running"] == false
        });
        let prompts = std::fs::read_to_string(&asked).unwrap();
        let mut later = prompts.lines().skip(1);
        assert!(
            later.any(|line| line.contains("どこで生れたか")),
            "{prompts}"
        );
        std::fs::remove_file(&asked).unwrap();
        std::fs::remove_file(&gate).unwrap();
        let said = said_in(cx, &chat);
        let spoken = |kind: &str| said.iter().filter(|(k, _)| k == kind).count();
        assert_eq!(spoken("user"), 3 - round, "{said:?}");
        assert_eq!(said.last().unwrap().1, "名前はまだ無い");
        assert_eq!(here.ask(cx, more)["ok"], json!({"taken": false}));
    }
}

#[gpui_kit::test]
fn a_file_sent_alone_while_the_bot_thinks_waits_in_a_row_of_its_own(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let (_store, _dir, bot, mut here) = start_waiting(cx);
    let chat = malakt_core::new_id();
    let mut say = json!({"do": "say", "bot": bot, "chat": chat, "text": "吾輩は猫である"});
    here.ask(cx, say.clone());
    here.hears(cx, "書きはじめる", |said| {
        said["text"] == "書生という"
    });
    let own = tempfile::tempdir().unwrap();
    let path = own.path().join("w8dk3r.txt");
    std::fs::write(&path, "とんと見当がつかぬ").unwrap();
    turn_on(cx);
    let phone = Synced::joined(cx);
    let put = json!({"op": "native", "action": "chat_attach", "path": path});
    let part = phone.ask(cx, put).unwrap();
    say["steer"] = json!(true);
    for (mark, text, files) in [
        ("m9z4q", "", json!([part])),
        ("t8k3v", "どこで生れたか", json!([])),
    ] {
        say["mark"] = json!(mark);
        say["text"] = json!(text);
        say["files"] = files;
        assert_eq!(here.ask(cx, say.clone())["ok"]["shown"], true);
    }
    let said = here.hears(cx, "どちらも待つ", |said| {
        waits(said, "m9z4q") && waits(said, "t8k3v")
    });
    let rows = said["rows"].as_array().unwrap();
    let of = |mark: &str| rows.iter().find(|row| row["mark"] == mark).unwrap();
    assert_eq!(of("m9z4q")["files"][0]["name"], "w8dk3r.txt");
    assert!(of("t8k3v")["files"].is_null());
    let act = json!({"do": "waiting", "chat": chat, "at": of("m9z4q")["at"], "text": "", "act": "cancel"});
    assert_eq!(here.ask(cx, act).get("error"), None);
    here.hears(cx, "ファイルだけ取り消される", |said| {
        !waits(said, "m9z4q") && waits(said, "t8k3v")
    });
}

#[gpui_kit::test]
fn a_phone_follows_an_answer_it_did_not_ask_for(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let (_store, _dir, bot, mut here) = start_waiting(cx);
    let mut other = Here::opened(cx);
    let chat = malakt_core::new_id();
    let say = json!({"do": "say", "bot": bot, "chat": chat, "text": "吾輩は猫である"});
    here.ask(cx, say);
    other.hears(cx, "始まった知らせ", |said| {
        said["event"] == "changed"
    });
    here.hears(cx, "書きはじめる", |said| {
        said["text"] == "書生という"
    });
    let follow = json!({"do": "follow", "chat": chat});
    assert_eq!(other.ask(cx, follow)["ok"]["running"], true);
    other.hears(cx, "途中の返事が届く", |said| {
        said["text"] == "書生という"
            && said["running"] == true
            && said["now"].as_i64() >= said["since"].as_i64()
            && said["since"].is_i64()
    });
}

#[gpui_kit::test]
fn a_phone_cut_off_while_the_pc_answers_shows_what_the_pc_has_once_back(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let (_store, dir, bot, mut here) = start_waiting(cx);
    turn_on(cx);
    let phone = Synced::joined(cx);
    let chat = malakt_core::new_id();
    let ask = json!({"op": "native", "action": "ask",
        "original": {"id": chat, "bot": bot}, "values": {"message": "吾輩は猫である"}});
    let watch = json!({"link": "watch", "chat": chat, "after": 0});
    let cut = json!({"link": "rest", "now": true});
    during(cx, || {
        std::thread::scope(|scope| {
            let asking = scope.spawn(|| phone.now(ask));
            let start = std::time::Instant::now();
            while start.elapsed() < Duration::from_secs(2)
                && phone.now(watch.clone()).unwrap()["text"] != "書生という"
            {
                std::thread::sleep(Duration::from_millis(20));
            }
            phone.phone.ask(cut).unwrap();
            let _ = asking.join().unwrap();
        })
    });
    std::fs::write(dir.path().join("gate"), "").unwrap();
    let key = format!("ai.chat.{chat}");
    until(cx, "PC の返事が保存される", |cx| {
        let saved = cx.update(|cx| db::shared(cx).read(cx).store.setting(&key).unwrap());
        saved.is_some_and(|saved| saved.contains("人間"))
    });
    let next = json!({"do": "say", "bot": bot, "chat": chat, "text": "どこで生れたか"});
    assert_eq!(here.ask(cx, next).get("error"), None);
    here.hears(cx, "次の返事が終わる", |said| {
        said["chat"] == chat.as_str()
            && said["running"] == false
            && said["text"] == "名前はまだ無い"
    });
    phone.open(cx, true);
    let talk = json!({"op": "screen", "view": "talk", "bot": bot, "id": chat});
    let shown = phone.ask(cx, talk).unwrap();
    for text in ["書生という", "どこで生れたか", "名前はまだ無い"] {
        assert!(shown.to_string().contains(text), "{text}: {shown}");
    }
    assert_ne!(shown["live"], true, "{shown}");
    let mind = json!({"op": "native", "action": "mind", "bot": bot, "chat": chat});
    let mind = phone.ask(cx, mind).unwrap();
    assert!(mind["service"]["id"].is_string(), "{mind}");
}

#[gpui_kit::test]
fn a_view_only_phone_follows_an_answer_to_a_file_sent_alone(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let (_store, dir, bot, mut here) = start_waiting(cx);
    turn_on(cx);
    let phone = Synced::joined(cx);
    let own = tempfile::tempdir().unwrap();
    let path = own.path().join("w8dk3r.txt");
    std::fs::write(&path, "とんと見当がつかぬ").unwrap();
    let put = json!({"op": "native", "action": "chat_attach", "path": path});
    let part = phone.ask(cx, put).unwrap();
    let id = phones(cx)[0].id.clone();
    with(cx, |remote, cx| remote.can_edit(&id, false, cx));
    phone.wait(cx, "閲覧のみに変わる", |info| info["can"] == false);
    let chat = malakt_core::new_id();
    let say = json!({"do": "say", "bot": bot, "chat": chat, "text": "", "files": [part]});
    assert_eq!(here.ask(cx, say).get("error"), None);
    here.hears(cx, "書きはじめる", |said| {
        said["text"] == "書生という"
    });
    let follow = json!({"op": "native", "action": "ask",
        "original": {"id": chat, "bot": bot, "follow": true}, "values": {}});
    let gate = dir.path().join("gate");
    let followed = during(cx, || {
        std::thread::scope(|scope| {
            let following = scope.spawn(|| phone.now(follow));
            let start = std::time::Instant::now();
            let mut after = 0;
            while !following.is_finished() && start.elapsed() < Duration::from_secs(2) {
                let watch = json!({"link": "watch", "chat": chat, "after": after});
                let shown = phone.now(watch).unwrap();
                if shown["running"] == true && shown["text"] == "書生という" {
                    break;
                }
                after = shown["revision"].as_u64().unwrap_or_default();
            }
            let attached = !following.is_finished() && start.elapsed() < Duration::from_secs(2);
            std::fs::write(&gate, "").unwrap();
            following.join().unwrap().map(|said| (attached, said))
        })
    });
    let (attached, _) = followed.unwrap();
    assert!(attached, "途中の返事がスマホに届かない");
    let talk = json!({"op": "screen", "view": "talk", "bot": bot, "id": chat});
    let shown = phone.ask(cx, talk).unwrap();
    assert!(shown.to_string().contains("書生という人間"), "{shown}");
}

#[gpui_kit::test]
fn a_waiting_message_is_sent_now_or_taken_back_from_the_phone(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let (_store, _dir, bot, mut here) = start_waiting(cx);
    let chat = malakt_core::new_id();
    let say = json!({"do": "say", "bot": bot, "chat": chat, "text": "吾輩は猫である"});
    here.ask(cx, say.clone());
    here.hears(cx, "書きはじめる", |said| {
        said["text"] == "書生という"
    });
    let mut rows = Vec::new();
    for (mark, text) in [("m9z4q", "どこで生れたか"), ("t8k3v", "見当がつかぬ")] {
        let mut more = say.clone();
        more["steer"] = json!(true);
        more["text"] = json!(text);
        more["mark"] = json!(mark);
        here.ask(cx, more);
        let said = here.hears(cx, "送信待ちが出る", |said| waits(said, mark));
        let found = said["rows"].as_array().unwrap().iter();
        rows.push(
            found
                .clone()
                .find(|row| row["mark"] == mark)
                .unwrap()
                .clone(),
        );
    }
    let act = |row: &Value, act: &str| json!({"do": "waiting", "chat": chat, "at": row["at"], "text": row["text"], "act": act});
    let mut shifted = act(&rows[0], "cancel");
    shifted["said"] = rows[0]["wait"]["said"].clone();
    shifted["at"] = rows[1]["at"].clone();
    assert!(shifted["said"].is_u64(), "{rows:?}");
    assert_eq!(here.ask(cx, shifted).get("error"), None);
    assert!(here.ask(cx, act(&rows[0], "now"))["error"].is_string());
    assert_eq!(here.ask(cx, act(&rows[1], "now")).get("error"), None);
    here.hears(cx, "返答が終わる", |said| {
        said["event"] == "chat" && said["running"] == false
    });
    let said = said_in(cx, &chat);
    let texts: Vec<&str> = said.iter().map(|(_, text)| text.as_str()).collect();
    assert!(!texts.contains(&"どこで生れたか"), "{texts:?}");
    let at = |text: &str| texts.iter().position(|own| own.starts_with(text)).unwrap();
    assert!(
        !texts.iter().any(|own| own.starts_with("中止しました")),
        "{texts:?}"
    );
    assert!(at("書生という") < at("名前はまだ無い"), "{texts:?}");
    assert!(at("見当がつかぬ") < at("名前はまだ無い"), "{texts:?}");
}

#[gpui_kit::test]
fn a_bot_that_only_reacts_is_seen_on_the_phone_at_once(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let answers = |_: &Value, _: &dyn Fn(&str)| {
        json!({"stop_reason": "tool_use", "content": [{"type": "tool_use", "id": "r1",
            "name": "react_to_message", "input": {"emoji": "👍"}}]})
    };
    let (_dir, bot) = start_answering(cx, Arc::new(answers));
    turn_on(cx);
    let phone = Synced::joined(cx);
    let mut here = Here::opened(cx);
    let chat = malakt_core::new_id();
    let say = json!({"do": "say", "bot": bot, "chat": chat, "text": "吾輩は猫である"});
    assert_eq!(here.ask(cx, say).get("error"), None);
    let done = here.hears(cx, "返答が終わる", |said| {
        said["event"] == "chat" && said["running"] == false
    });
    assert_eq!(
        (&done["reacted"], &done["text"]),
        (&json!(["👍"]), &json!(""))
    );
    let talk = json!({"op": "screen", "view": "talk", "bot": bot, "id": chat});
    let rows = phone.ask(cx, talk).unwrap()["rows"].clone();
    let said: Vec<&Value> = rows.as_array().unwrap().iter().skip(1).collect();
    assert_eq!(said.len(), 1, "{rows}");
    assert_eq!(said[0]["reactions"][0]["emoji"], "👍");
}

#[gpui_kit::test]
fn a_reaction_from_the_phone_is_kept_by_the_pc_and_heard_by_the_bot(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let (_dir, bot, said) = start_with_bot(cx);
    turn_on(cx);
    let phone = Synced::joined(cx);
    let chat = malakt_core::new_id();
    let ask = json!({"op": "native", "action": "ask",
        "original": {"id": chat, "bot": bot}, "values": {"message": "吾輩は猫である"}});
    phone.ask(cx, ask).unwrap();
    let front = malakt_core::new_id();
    let ask = json!({"op": "native", "action": "ask",
        "original": {"id": front, "bot": bot}, "values": {"message": "吾輩は猫である"}});
    phone.ask(cx, ask).unwrap();
    let react = |at: usize, emoji: &str| {
        json!({"op": "native", "action": "react", "id": chat, "bot": bot, "at": at,
            "emoji": emoji})
    };
    let marks = |cx: &mut TestAppContext| {
        let talk = json!({"op": "screen", "view": "talk", "bot": bot, "id": chat});
        let shown = phone.ask(cx, talk).unwrap();
        shown["history"][1]["r"].clone()
    };
    assert!(phone.ask(cx, react(9, "👎")).is_err());
    phone.ask(cx, react(1, "👎")).unwrap();
    until(cx, "PC に残る", |cx| {
        marks(cx) == json!([{"e": "👎", "bot": false}])
    });
    let before = said.lock().unwrap().len();
    cx.executor().advance_clock(Duration::from_secs(3));
    until(cx, "bot に届く", |_| said.lock().unwrap().len() > before);
    let heard = said.lock().unwrap().last().unwrap().clone();
    assert!(heard.contains("👎 のリアクションを付けました"), "{heard}");
    phone.ask(cx, react(1, "👎")).unwrap();
    until(cx, "PC から外れる", |cx| marks(cx).is_null());
}

#[gpui_kit::test]
fn a_message_rewritten_on_the_phone_is_answered_again_by_the_bot_of_the_pc(
    cx: &mut TestAppContext,
) {
    if ran_in_its_own_process() {
        return;
    }
    let (_dir, bot, said) = start_with_bot(cx);
    turn_on(cx);
    let phone = Synced::joined(cx);
    let chat = malakt_core::new_id();
    let ask = |edit: Value| {
        json!({"op": "native", "action": "ask",
            "original": {"id": chat, "bot": bot, "edit": edit},
            "values": {"message": "吾輩は猫である"}})
    };
    phone.ask(cx, ask(Value::Null)).unwrap();
    let talk = json!({"op": "screen", "view": "talk", "bot": bot, "id": chat});
    let rows = phone.ask(cx, talk).unwrap()["rows"].clone();
    let rows = rows.as_array().unwrap();
    let seat = rows.iter().find(|row| row["kind"] == "me").unwrap()["seat"].clone();
    assert!(seat.is_string(), "{rows:?}");
    let edit = json!({"at": 1, "seat": seat, "text": "どこで生れたか"});
    lock(cx);
    phone.ask(cx, ask(edit)).unwrap();
    assert!(cx.update(|cx| db::locked(cx)));
    let heard = said.lock().unwrap().last().unwrap().clone();
    assert!(heard.contains("どこで生れたか"), "{heard}");
    assert!(
        heard.contains(&malakt_ai::tools::previous_message("吾輩は猫である")),
        "{heard}"
    );
    let talk = json!({"op": "screen", "view": "talk", "bot": bot, "id": chat});
    let rows = phone.ask(cx, talk).unwrap()["rows"].clone();
    let rows = rows.as_array().unwrap();
    let mine: Vec<&Value> = rows.iter().filter(|row| row["kind"] == "me").collect();
    assert_eq!(mine.len(), 1);
    assert_eq!(mine[0]["text"], "どこで生れたか");
    assert_eq!(mine[0]["edited"], true);
    assert_eq!(rows.iter().filter(|row| row["kind"] == "bot").count(), 2);
    assert!(phone
        .ask(cx, ask(json!({"at": 1, "text": "q7xk2m"})))
        .is_err());
}

#[gpui_kit::test]
fn a_thread_started_on_the_phone_is_kept_and_continued_by_the_pc(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let (_dir, bot, said) = start_with_bot(cx);
    turn_on(cx);
    let phone = Synced::joined(cx);
    let chat = malakt_core::new_id();
    let ask = |chat: &str, thread: Value, text: &str| {
        json!({"op": "native", "action": "ask",
            "original": {"id": chat, "bot": bot, "thread": thread}, "values": {"message": text}})
    };
    phone
        .ask(cx, ask(&chat, Value::Null, "吾輩は猫である"))
        .unwrap();
    let of = json!({"chat": chat, "at": 0});
    let open = json!({"op": "screen", "view": "talk", "bot": bot, "thread": of});
    let fresh = phone.ask(cx, open.clone()).unwrap();
    assert_eq!(fresh["root"], "吾輩は猫である");
    assert_eq!(fresh["history"], json!([]));
    let id = fresh["id"].as_str().unwrap().to_owned();
    phone
        .ask(cx, ask(&id, of.clone(), "どこで生れたか"))
        .unwrap();
    let heard = said.lock().unwrap().last().unwrap().clone();
    assert!(
        heard.contains(malakt_ai::tools::THREAD_ROOT_HEAD),
        "{heard}"
    );
    assert!(
        heard.contains(&format!("{}吾輩は猫である", malakt_ai::tools::SAID_BY_USER)),
        "{heard}"
    );
    phone.ask(cx, ask(&id, of, "名前はまだ無い")).unwrap();
    let kept = phone.ask(cx, open).unwrap();
    assert_eq!(kept["id"], id);
    assert_eq!(kept["history"].as_array().unwrap().len(), 4);
    let talk = json!({"op": "screen", "view": "talk", "bot": bot, "id": chat});
    let rows = phone.ask(cx, talk).unwrap()["rows"].clone();
    let mine = rows
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["kind"] == "me");
    assert_eq!(mine.unwrap()["thread"]["text"], "4 件の返信");
    let chats = phone
        .ask(cx, json!({"op": "screen", "view": "chats", "q": ""}))
        .unwrap();
    assert_eq!(chats["rows"].as_array().unwrap().len(), 1);
}

#[gpui_kit::test]
fn a_message_from_the_phone_follows_the_rules_of_its_workspace(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let (_dir, bot, said) = start_with_bot(cx);
    let space = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let space = db.store.create_workspace(None, "k92cvb").unwrap().id;
            db.store
                .create_ai_skill(Some(&space), "w5hk8d", "名前はまだ無い")
                .unwrap();
            space
        })
    });
    let mut here = Here::opened(cx);
    for (workspace, follows) in [(space.as_str(), true), ("unfiled", false)] {
        let chat = malakt_core::new_id();
        let say = json!({"do": "say", "bot": bot, "chat": chat, "text": "吾輩は猫である",
            "workspace": workspace});
        assert_eq!(here.ask(cx, say).get("error"), None);
        here.hears(cx, "返答が終わる", |said| {
            said["event"] == "chat" && said["running"] == false
        });
        let body = said.lock().unwrap().last().unwrap().clone();
        assert_eq!(body.contains("w5hk8d"), follows, "{body}");
    }
    let front = cx.update(|cx| {
        malakt_mahoz::ai::shared(cx).update(cx, |session, _| {
            session.workspace = Some(space.clone());
            session.chat_id().to_owned()
        })
    });
    let say = json!({"do": "say", "bot": bot, "chat": front, "text": "吾輩は猫である",
        "workspace": "unfiled"});
    assert_eq!(here.ask(cx, say).get("error"), None);
    here.hears(cx, "返答が終わる", |said| {
        said["event"] == "chat" && said["running"] == false
    });
    let body = said.lock().unwrap().last().unwrap().clone();
    assert!(!body.contains("w5hk8d"), "{body}");
    let kept = cx.update(|cx| malakt_mahoz::ai::shared(cx).read(cx).workspace.clone());
    assert_eq!(kept, Some(space));
}

#[gpui_kit::test]
fn a_message_from_the_phone_reaches_the_bot_with_the_same_words_as_one_from_the_pc(
    cx: &mut TestAppContext,
) {
    if ran_in_its_own_process() {
        return;
    }
    let (_dir, _, said) = start_with_bot(cx);
    let bot = cx.update(|cx| db::shared(cx).read(cx).store.main_ai_bot().unwrap().id);
    let mut here = Here::opened(cx);
    let chat = malakt_core::new_id();
    let say = json!({"do": "say", "bot": bot, "chat": chat, "text": "吾輩は猫である"});
    assert_eq!(here.ask(cx, say).get("error"), None);
    here.hears(cx, "返答が終わる", |said| {
        said["event"] == "chat" && said["running"] == false
    });
    let shared = cx.update(|cx| malakt_mahoz::ai::shared(cx));
    let sent = cx.update(|cx| {
        shared.update(cx, |session, cx| {
            session.send("吾輩は猫である", "ターミナル".into(), cx)
        })
    });
    assert!(sent);
    for _ in 0..500 {
        cx.run_until_parked();
        if !cx.update(|cx| shared.read(cx).busy) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let timeless = |body: &String| {
        let (before, rest) = body.split_once("今は 20").unwrap();
        format!("{before}{}", rest.split_once("です。").unwrap().1)
    };
    let bodies: Vec<String> = said.lock().unwrap().iter().map(timeless).collect();
    assert_eq!(bodies.len(), 2);
    assert_eq!(bodies[0], bodies[1]);
}

#[gpui_kit::test]
fn a_chat_deleted_on_the_phone_does_not_come_back_on_the_pc(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let (_dir, bot, _said) = start_with_bot(cx);
    turn_on(cx);
    let phone = Synced::joined(cx);
    let chats = [malakt_core::new_id(), malakt_core::new_id()];
    let ask = |chat: &str| {
        json!({"op": "native", "action": "ask",
            "original": {"id": chat, "bot": bot}, "values": {"message": "吾輩は猫である"}})
    };
    let known = |cx: &mut TestAppContext| -> Vec<(String, i64)> {
        cx.update(|cx| {
            let session = malakt_mahoz::ai::shared(cx).read(cx);
            let chats = session.chats.iter();
            chats.map(|chat| (chat.id.clone(), chat.updated)).collect()
        })
    };
    for chat in &chats {
        phone.ask(cx, ask(chat)).unwrap();
    }
    let updated = known(cx)
        .into_iter()
        .find(|(id, _)| *id == chats[0])
        .unwrap()
        .1;
    let delete = |updated: i64| {
        json!({"op": "native", "action": "delete_chat", "id": chats[0], "bot": bot,
            "updated": updated})
    };
    assert!(phone.ask(cx, delete(updated - 1)).is_err());
    let mut here = Here::opened(cx);
    here.lists(cx);
    phone.ask(cx, delete(updated)).unwrap();
    here.hears(cx, "変化の知らせ", |said| said["event"] == "changed");
    phone.ask(cx, ask(&chats[1])).unwrap();
    assert!(known(cx).iter().all(|(id, _)| *id != chats[0]));
    let saved = cx.update(|cx| db::shared(cx).read(cx).store.setting("ai.chats").unwrap());
    let saved = saved.unwrap();
    assert!(!saved.contains(&chats[0]) && saved.contains(&chats[1]));
}

#[gpui_kit::test]
fn a_chat_of_a_deleted_bot_goes_on_with_the_bot_chosen_on_the_phone(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let (_dir, bot, said) = start_with_bot(cx);
    turn_on(cx);
    let phone = Synced::joined(cx);
    let chat = malakt_core::new_id();
    let ask = |bot: &str| {
        json!({"op": "native", "action": "ask",
            "original": {"id": chat, "bot": bot}, "values": {"message": "吾輩は猫である"}})
    };
    phone.ask(cx, ask(&bot)).unwrap();
    let count = said.lock().unwrap().len();
    let (main, next) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let next = db.store.create_ai_bot("t4hz9w", "").unwrap().id;
            db.store.delete_ai_bot(&bot).unwrap();
            cx.notify();
            (db.store.main_ai_bot().unwrap().id, next)
        })
    });
    cx.run_until_parked();
    let mut branch = ask(&main);
    branch["original"] = json!({"id": malakt_core::new_id(), "bot": main,
        "thread": {"chat": chat, "at": 0}});
    for refused in [ask(&main), branch] {
        assert!(phone
            .ask(cx, refused)
            .unwrap_err()
            .to_string()
            .contains("bot が削除されました"));
    }
    assert_eq!(said.lock().unwrap().len(), count);

    let choose = json!({"op": "native", "action": "choose_bot", "id": chat, "bot": next});
    phone.ask(cx, choose).unwrap();
    phone.ask(cx, ask(&next)).unwrap();
    assert!(said.lock().unwrap().len() > count);
    let saved = cx.update(|cx| {
        let store = &db::shared(cx).read(cx).store;
        malakt_core::chats::load(store, &chat).unwrap().unwrap()
    });
    assert_eq!(saved["bot"], next);
}

#[gpui_kit::test]
fn a_locked_pc_keeps_the_result_of_a_command_from_a_terminal_until_it_is_unlocked(
    cx: &mut TestAppContext,
) {
    if ran_in_its_own_process() {
        return;
    }
    let dir = start_on_disk(cx);
    let go = dir.path().join("n4rj9w");
    let mut here = Here::opened(cx);
    let command = format!(
        "{}; echo t8mz4q",
        until_made(&format!("'{}'", go.display()), dir.path())
    );
    let mut run = tool("c5", "run_shell", json!({"command": command}));
    run["id"] = json!(100);
    here.inbox.asked(&here.line, run.clone());
    cx.run_until_parked();
    lock(cx);
    let told = here.hears(cx, "断られる", |said| said["id"] == 100);
    assert!(Refusal::Locked.shows(told["error"].as_str().unwrap()));
    std::fs::write(&go, "").unwrap();
    let_pass(cx, Duration::from_millis(800));
    assert!(here
        .said
        .try_iter()
        .all(|said| !said.to_string().contains("t8mz4q")));
    cx.update(db::unlock);
    here.ask(cx, json!({"do": "hello"}));
    run["again"] = json!(true);
    let done = here.ask(cx, run);
    assert!(
        done["ok"]["output"].to_string().contains("t8mz4q"),
        "{done}"
    );
}

#[gpui_kit::test]
fn closing_the_app_ends_the_commands_of_a_terminal(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let _dir = start_on_disk(cx);
    let here = Here::opened(cx);
    let mut run = tool("c5", "run_shell", json!({"command": "sleep 60"}));
    run["id"] = json!(100);
    here.inbox.asked(&here.line, run);
    cx.run_until_parked();
    cx.update(malakt_mahoz::remote::stop);
    let told = here.hears(cx, "止まる", |said| said["id"] == 100);
    assert!(Refusal::Ended.shows(told["error"].as_str().unwrap()));
}

#[gpui_kit::test]
fn a_terminal_reaches_the_app_through_the_door_with_its_token(cx: &mut TestAppContext) {
    use malakt_core::door;
    if ran_in_its_own_process() {
        return;
    }
    let dir = start_on_disk(cx);
    make_task(cx, "吾輩は猫である。");
    let db = dir.path().join("q7xk2mvp");
    cx.update(|cx| malakt_mahoz::here::start(&db, cx)).unwrap();
    let knock = |token: Option<&str>| {
        let (mut stream, held) = door::knock(&door::of_app(&db)).unwrap();
        let token = token.unwrap_or(&held.token);
        door::say(&mut stream, &json!({"token": token})).unwrap();
        let (tx, said) = std::sync::mpsc::channel::<Value>();
        let reader = stream.try_clone().unwrap();
        std::thread::spawn(move || {
            for value in door::hear(reader) {
                let _ = tx.send(value);
            }
        });
        (stream, said)
    };
    let (mut stream, said) = knock(None);
    door::say(&mut stream, &json!({"id": 1, "do": "hello"})).unwrap();
    door::say(&mut stream, &json!({"id": 2, "do": "call", "ask": list()})).unwrap();
    let mut heard = Vec::new();
    until(cx, "一覧が届く", |_| {
        heard.extend(said.try_iter());
        heard.iter().any(|v| v["id"] == 2)
    });
    assert!(heard
        .iter()
        .any(|v| v.to_string().contains("吾輩は猫である。")));

    let (_stream, said) = knock(Some("m9z4q"));
    until(cx, "違うトークンは切られる", |_| {
        said.try_recv() == Err(std::sync::mpsc::TryRecvError::Disconnected)
    });
}

#[gpui_kit::test]
fn a_terminal_hears_the_confirmation_and_the_text_while_the_bot_answers(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let task = Arc::new(Mutex::new(String::new()));
    let doomed = task.clone();
    let answers = move |_: &Value, _: &dyn Fn(&str)| {
        let id = std::mem::take(&mut *doomed.lock().unwrap());
        if id.is_empty() {
            return ended("名前はまだ無い");
        }
        json!({"stop_reason": "tool_use", "content": [
            {"type": "tool_use", "id": "t1", "name": "delete_task", "input": {"id": id}}]})
    };
    let (_dir, bot) = start_answering(cx, Arc::new(answers));
    *task.lock().unwrap() = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let draft = malakt_core::TaskDraft::titled("吾輩は猫である");
            ask_before_deleting(&mut db.store);
            db.store.create_task(None, &draft).unwrap().id
        })
    });
    let mut here = Here::opened(cx);
    let chat = cx.update(|cx| ai::shared(cx).read(cx).chat_id().to_owned());
    let say = json!({"do": "say", "bot": bot, "chat": chat, "text": "吾輩は猫である"});
    assert_eq!(here.ask(cx, say).get("error"), None);
    let asking = here.hears(cx, "確認が届く", |said| said["asks"].is_object());
    cx.update(|cx| {
        ai::shared(cx).update(cx, |s, cx| {
            s.streaming = Some("どこで生れたか".into());
            cx.emit(ai::TextChanged);
        })
    });
    here.hears(cx, "途中の文が届く", |said| {
        said["running"] == true && said["text"] == "どこで生れたか"
    });
    let ask = asking["asks"]["id"].clone();
    let deny = json!({"do": "decide", "chat": chat, "ask": ask, "answer": "deny"});
    assert_eq!(here.ask(cx, deny).get("error"), None);
    let done = here.hears(cx, "返答が終わる", |said| said["running"] == false);
    assert_eq!(done["text"], "名前はまだ無い");
}

#[gpui_kit::test]
fn a_terminal_hears_that_the_reply_failed_after_the_text_of_an_earlier_round(
    cx: &mut TestAppContext,
) {
    if ran_in_its_own_process() {
        return;
    }
    let rounds = Arc::new(Mutex::new(0));
    let answers = move |_: &Value, _: &dyn Fn(&str)| {
        let mut round = rounds.lock().unwrap();
        *round += 1;
        if *round > 1 {
            return json!({});
        }
        json!({"stop_reason": "tool_use", "content": [
            {"type": "text", "text": "どこで生れたか"},
            {"type": "tool_use", "id": "t1", "name": "list_tasks", "input": {}}]})
    };
    let (_dir, bot) = start_answering(cx, Arc::new(answers));
    let mut here = Here::opened(cx);
    let chat = cx.update(|cx| ai::shared(cx).read(cx).chat_id().to_owned());
    let say = json!({"do": "say", "bot": bot, "chat": chat, "text": "吾輩は猫である"});
    assert_eq!(here.ask(cx, say).get("error"), None);
    let done = here.hears(cx, "返答が終わる", |said| said["running"] == false);
    assert_eq!(done["text"], "どこで生れたか");
    assert!(done["failed"].is_string(), "{done}");
}

fn settings(phone: &Synced, cx: &mut TestAppContext) -> Vec<Value> {
    let shown = phone
        .ask(cx, json!({"op": "screen", "view": "settings", "q": ""}))
        .unwrap();
    let mut rows = Vec::new();
    for page in shown["pages"].as_array().unwrap() {
        for section in page["sections"].as_array().unwrap() {
            rows.extend(section["rows"].as_array().unwrap().iter().cloned());
        }
    }
    rows.retain(|row| row["away"] != true);
    rows
}

fn setting(phone: &Synced, cx: &mut TestAppContext, id: &str) -> Value {
    let rows = settings(phone, cx);
    rows.into_iter()
        .find(|row| row["id"] == id)
        .unwrap_or_else(|| panic!("{id} が出ていません"))
}

fn put(phone: &Synced, cx: &mut TestAppContext, row: &Value, value: &str) -> Result<Value, String> {
    let ask = json!({"op": "act", "act": "put", "kind": "settings", "id": "",
        "key": row["field"], "value": value});
    phone.ask(cx, ask)
}

fn another(row: &Value) -> Option<String> {
    let now = row["value"].as_str()?;
    if ["switch", "watch"].contains(&row["look"].as_str()?) {
        return Some((now != "true").to_string());
    }
    if row["look"] == "area" {
        return Some("吾輩は猫である".into());
    }
    if row["multi"] == true || row["look"] != "chips" {
        return None;
    }
    let ids = row["choices"].as_array()?.iter();
    ids.filter_map(|choice| choice["id"].as_str())
        .find(|id| *id != now)
        .map(str::to_owned)
}

#[gpui_kit::test]
fn every_odd_setting_shown_on_the_phone_for_the_pc_changes_and_stays_changed(
    cx: &mut TestAppContext,
) {
    if ran_in_its_own_process() {
        return;
    }
    settings_shown_on_the_phone_change_and_stay_changed(cx, 0);
}

#[gpui_kit::test]
fn every_even_setting_shown_on_the_phone_for_the_pc_changes_and_stays_changed(
    cx: &mut TestAppContext,
) {
    if ran_in_its_own_process() {
        return;
    }
    settings_shown_on_the_phone_change_and_stay_changed(cx, 1);
}

fn settings_shown_on_the_phone_change_and_stay_changed(cx: &mut TestAppContext, from: usize) {
    let _dir = start_on_disk(cx);
    let phone = Synced::joined(cx);
    let home = std::path::Path::new(&phone.path).with_file_name("data.sqlite3");
    let own = Store::open(&home).unwrap();
    let locks_after = malakt_core::lock::phone_auto_after(&own).unwrap();
    drop(own);
    let named = |rows: &[Value], id: &str| rows.iter().find(|row| row["id"] == id).cloned();
    let before = settings(&phone, cx);
    let mut now = before.clone();
    let mut tried = Vec::new();
    let here: Vec<&str> = before
        .iter()
        .skip(from)
        .step_by(2)
        .map(|row| row["id"].as_str().unwrap())
        .collect();
    for &id in &here {
        let shown = named(&now, id).unwrap_or_else(|| panic!("{id} が出ていません"));
        let Some(next) = another(&shown).filter(|_| id != "AiCatchOs" && id != "DoneOn") else {
            continue;
        };
        put(&phone, cx, &shown, &next).unwrap_or_else(|e| panic!("{id}: {e}"));
        now = settings(&phone, cx);
        if let Some(after) = named(&now, id) {
            assert_eq!(after["value"], json!(next), "{id}");
        }
        if ["AppNameShown", "AiWatch"].contains(&id) {
            put(&phone, cx, &shown, shown["value"].as_str().unwrap()).unwrap();
            now = settings(&phone, cx);
        }
        tried.push(id.to_owned());
    }
    for id in [
        "TaskStatus",
        "TaskDue",
        "DueFormat",
        "WorkspaceFirst",
        "WorkspaceAiIcon",
        "AiAutoRun",
        "AiArrange",
        "AiTrack",
        "AiBrowserLinks",
        "AiWatch",
        "AiWatchMinutes",
        "AiWatchInstruction",
        "Density",
        "AutoLock",
    ] {
        assert!(before.iter().any(|row| row["id"] == id), "{id}");
        assert_eq!(tried.contains(&id.to_owned()), here.contains(&id), "{id}");
    }
    cx.update(|cx| {
        let shared = ai::shared(cx);
        let ai = shared.read(cx);
        let store = &db::shared(cx).read(cx).store;
        for (id, now) in [
            ("AiAutoRun", ai.auto_run),
            ("AiBrowserLinks", ai.browser_links),
            ("AiArrange", !ai.arrange),
            ("AiTrack", !ai.track),
            (
                "AiWatchInstruction",
                ai.watch.instruction == "吾輩は猫である",
            ),
            ("Density", store.setting("density").unwrap().is_some()),
            ("WorkspaceFirst", store.workspace_prefs().unwrap().new_first),
        ] {
            assert_eq!(now, here.contains(&id), "{id}");
        }
    });
    let own = Store::open(&home).unwrap();
    assert_eq!(own.setting("density").unwrap(), None);
    let after = malakt_core::lock::phone_auto_after(&own).unwrap();
    assert_eq!(after != locks_after, here.contains(&"AutoLock"));
    assert_eq!(own.setting("ai.auto_run").unwrap(), None);
}

#[gpui_kit::test]
fn the_phone_shows_the_settings_of_the_pc_with_the_defaults_of_the_pc(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let _dir = start_on_disk(cx);
    let phone = Synced::joined(cx);
    let (on, words) = cx.update(|cx| {
        let shared = ai::shared(cx);
        let ai = shared.read(cx);
        (
            [ai.arrange, ai.track, ai.watch.enabled, ai.auto_run],
            ai.watch.instruction.clone(),
        )
    });
    for (id, on) in ["AiArrange", "AiTrack", "AiWatch", "AiAutoRun"]
        .iter()
        .zip(on)
    {
        assert_eq!(setting(&phone, cx, id)["value"], on.to_string(), "{id}");
    }
    let shown = setting(&phone, cx, "AiWatchInstruction");
    assert_eq!(shown["value"], json!(words));
    let row = setting(&phone, cx, "AiAutoRun");
    phone.wait(cx, "写しが届く", |info| {
        info["at"].as_i64().unwrap() > 0
    });
    phone.cut(cx);
    assert_eq!(setting(&phone, cx, "AiArrange")["value"], "true");
    assert!(put(&phone, cx, &row, "true").is_err());
    let density = setting(&phone, cx, "Density");
    assert!(put(&phone, cx, &density, "compact").is_err());
    let own = setting(&phone, cx, "AutoLock");
    put(&phone, cx, &own, "60").unwrap();
    assert_eq!(setting(&phone, cx, "AutoLock")["value"], "60");
}

#[gpui_kit::test]
fn files_go_between_the_phone_and_the_pc_in_both_directions(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let _dir = start_on_disk(cx);
    make_task(cx, "吾輩は猫である");
    let phone = Synced::joined(cx);
    let files = tempfile::tempdir().unwrap();
    let at = |name: &str| files.path().join(name).to_string_lossy().into_owned();
    let act =
        |act: &str, path: &str| json!({"op": "act", "act": act, "scope": "all", "path": path});
    let whole = json!({"op": "native", "action": "export", "path": at("w5hk8d.zip")});
    phone.ask(cx, whole).unwrap();
    assert!(std::fs::metadata(at("w5hk8d.zip")).unwrap().len() > 0);
    let told = phone.ask(cx, act("export", &at("n4rj9w.zip"))).unwrap();
    assert_eq!(told["notice"], "1 件のタスクを書き出しました。");
    std::fs::write(at("k92cvb.csv"), "title\n名前はまだ無い\n").unwrap();
    phone.ask(cx, act("import", &at("k92cvb.csv"))).unwrap();
    assert!(titles(cx).contains(&"名前はまだ無い".to_owned()));
    let drawn = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 2 2"><path d="M0 0h2v2H0z"/></svg>"#;
    std::fs::write(at("t8mz4q.svg"), drawn).unwrap();
    let made = phone.ask(cx, act("add_icon", &at("t8mz4q.svg"))).unwrap();
    let name = made["name"].as_str().unwrap();
    let on_pc = |cx: &mut TestAppContext| {
        cx.update(|cx| db::shared(cx).read(cx).store.custom_icons().unwrap())
    };
    assert_eq!(on_pc(cx), [name]);
    let ask = json!({"op": "act", "act": "app_icon", "icon": name, "color": null});
    phone.ask(cx, ask).unwrap();
    let icon = cx.update(|cx| {
        let store = &db::shared(cx).read(cx).store;
        let icon = store.setting("app.icon").unwrap().unwrap();
        assert!(store.custom_icon(&icon).unwrap().is_some());
        icon
    });
    assert_eq!(phone.ask(cx, look()).unwrap()["appIcon"], json!(icon));
}

#[gpui_kit::test]
fn an_icon_added_on_the_pc_becomes_the_icon_of_the_app_on_the_phone(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let _dir = start_on_disk(cx);
    let phone = Synced::joined(cx);
    let drawn = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 2 2"><path d="M0 0h2v2H0z"/></svg>"#;
    let name =
        cx.update(|cx| db::shared(cx).update(cx, |db, _| db.store.add_custom_icon(drawn).unwrap()));
    let ask = json!({"op": "act", "act": "app_icon", "icon": name, "color": null});
    phone.ask(cx, ask).unwrap();
    let icon = cx.update(|cx| {
        let store = &db::shared(cx).read(cx).store;
        let icon = store.setting("app.icon").unwrap().unwrap();
        assert!(store.custom_icon(&icon).unwrap().is_some());
        icon
    });
    assert_eq!(phone.ask(cx, look()).unwrap()["appIcon"], json!(icon));
}

#[gpui_kit::test]
fn the_terminal_the_tickets_and_the_notices_of_the_phone_reach_the_pc(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let _dir = start_on_disk(cx);
    make_task(cx, "吾輩は猫である");
    let phone = Synced::joined(cx);
    let native = |action: &str, mut more: Value| {
        more["op"] = json!("native");
        more["action"] = json!(action);
        more
    };
    let line = |line: &str| native("console", json!({"line": line, "input": ""}));
    let tasks = phone.ask(cx, line("tasks")).unwrap();
    assert!(tasks["output"].as_str().unwrap().contains("吾輩は猫である"));
    let made = phone.ask(cx, line("add 名前はまだ無い")).unwrap();
    assert_eq!(made["changed"], true);
    assert!(titles(cx).contains(&"名前はまだ無い".to_owned()));
    let home = phone.ask(cx, native("home", json!({}))).unwrap();
    assert_eq!(home["tasks"].as_array().unwrap().len(), 2);
    let id = made["created"].as_str().unwrap();
    let issue = json!({"op": "act", "act": "issue_ticket", "id": id, "person": null});
    let secret = phone.ask(cx, issue).unwrap()["secret"].clone();
    let secret = secret.as_str().unwrap();
    let seen = phone.ask(cx, line(&format!("ticket {secret}"))).unwrap();
    assert!(seen["output"].as_str().unwrap().contains("名前はまだ無い"));
    let redeem = format!("redeem {secret} --message どこで生れた");
    phone.ask(cx, line(&redeem)).unwrap();
    let done = cx.update(|cx| db::shared(cx).read(cx).store.task(id).unwrap().status);
    assert_eq!(done, malakt_core::Status::Completed);
    let due = json!({"op": "act", "act": "date", "id": home["tasks"][0]["id"], "field": "due",
        "value": "2099-04-02 09:30"});
    phone.ask(cx, due).unwrap();
    let alerts = phone.ask(cx, native("alerts", json!({}))).unwrap();
    assert!(alerts["alerts"][0]["title"].is_string());
    let base = phone
        .ask(cx, json!({"op": "screen", "view": "base"}))
        .unwrap();
    assert_eq!(base["jobs"]["auto"], false);
    let update = native(
        "job",
        json!({"command": "release_auto", "values": {"enabled": "true"}}),
    );
    phone.ask(cx, update).unwrap();
    let base = phone
        .ask(cx, json!({"op": "screen", "view": "base"}))
        .unwrap();
    assert_eq!(base["jobs"]["refresh"], true);
}

#[gpui_kit::test]
fn the_check_of_github_asked_on_the_phone_runs_on_the_pc(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let _dir = start_on_disk(cx);
    let phone = Synced::joined(cx);
    let read = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let store = &db::shared(cx).read(cx).store;
            store.setting("ai.watch.last").unwrap()
        })
    };
    let before = read(cx);
    let ask = json!({"op": "native", "action": "job", "command": "watch", "values": {}});
    phone.ask(cx, ask).unwrap();
    until(cx, "PC が確認する", |cx| read(cx) != before);
}

#[gpui_kit::test]
fn a_phone_that_may_edit_reaches_every_setting_and_one_that_may_only_look_does_not(
    cx: &mut TestAppContext,
) {
    if ran_in_its_own_process() {
        return;
    }
    let _dir = start_on_disk(cx);
    let phone = Synced::joined(cx);
    let ids = |rows: Vec<Value>| -> Vec<String> {
        rows.iter()
            .map(|row| row["id"].as_str().unwrap().to_owned())
            .collect()
    };
    let shown = ids(settings(&phone, cx));
    for id in ["AiBots", "AiRoutines", "People", "WorkspaceSettings"] {
        assert!(shown.contains(&id.to_owned()), "{id}");
    }
    let access = |command: &str, id: &str, value: &str| {
        json!({"op": "native", "action": "access", "command": command, "id": id,
            "values": {"value": value}})
    };
    let made = phone.ask(cx, access("issue", "", "")).unwrap();
    let key = made["made"].as_str().unwrap();
    phone.ask(cx, access("name", key, "t8mz4q")).unwrap();
    let on_pc = |cx: &mut TestAppContext| {
        cx.update(|cx| db::shared(cx).read(cx).store.access_keys().unwrap())
    };
    assert_eq!(on_pc(cx)[0].name, "t8mz4q");
    phone.ask(cx, access("revoke", key, "")).unwrap();
    assert!(on_pc(cx).is_empty());

    let id = phones(cx)[0].id.clone();
    with(cx, |remote, cx| remote.can_edit(&id, false, cx));
    phone.wait(cx, "閲覧のみになる", |info| info["can"] == false);
    assert!(!ids(settings(&phone, cx)).contains(&"AiBots".to_owned()));
    assert!(phone.ask(cx, access("issue", "", "")).is_err());
}

fn change(phone: &Synced, cx: &mut TestAppContext, id: &str, value: &str) -> Result<Value, String> {
    let row = setting(phone, cx, id);
    assert_eq!(row["id"], id);
    put(phone, cx, &row, value)
}

fn turn(phone: &Synced, cx: &mut TestAppContext, id: &str, on: bool) {
    let row = setting(phone, cx, id);
    let put = json!({
        "op": "act", "act": "put", "kind": row["put"]["kind"], "id": row["put"]["id"],
        "key": row["field"], "value": on,
    });
    phone.ask(cx, put).unwrap();
}

fn choose_service(phone: &Synced, cx: &mut TestAppContext, id: &str) {
    phone.ask(cx, mind("", "", json!({"service": id}))).unwrap();
}

fn signed_in() -> Arc<MemoryKeys> {
    let keys = Arc::new(MemoryKeys::default());
    keys.set(malakt_ai::Provider::Claude, "h3nd8wzrq7xk")
        .unwrap();
    keys
}

fn serving(cx: &mut TestAppContext) -> (tempfile::TempDir, Arc<MemoryKeys>, Synced) {
    let dir = tempfile::tempdir().unwrap();
    let keys = signed_in();
    let store = Store::open(dir.path().join("e6r9tb")).unwrap();
    start_with(cx, store, keys.clone());
    turn_on(cx);
    let phone = Synced::joined(cx);
    (dir, keys, phone)
}

#[gpui_kit::test]
fn a_key_is_shown_changed_and_deleted_from_the_phone(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let (_dir, keys, phone) = serving(cx);
    let claude = malakt_ai::Provider::Claude;
    choose_service(&phone, cx, "claude");
    assert_eq!(setting(&phone, cx, "AiKey")["text"], "••••q7xk");
    change(&phone, cx, "AiKey", "k92cvbt8mz4q").unwrap();
    assert_eq!(keys.get(claude).unwrap().as_deref(), Some("k92cvbt8mz4q"));
    assert_eq!(setting(&phone, cx, "AiKey")["text"], "••••mz4q");
    change(&phone, cx, "AiKey", "").unwrap();
    assert_eq!(keys.get(claude).unwrap(), None);
    assert_eq!(setting(&phone, cx, "AiKey")["text"], "");
}

#[gpui_kit::test]
fn a_sign_in_made_on_the_phone_is_used_by_the_pc(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let (_dir, keys, phone) = serving(cx);
    choose_service(&phone, cx, "chatgpt");
    assert!(!settings(&phone, cx).iter().any(|row| row["id"] == "AiKey"));
    assert_eq!(setting(&phone, cx, "AiChatGpt")["text"], "");
    assert!(change(&phone, cx, "AiChatGpt", "h3nd8wzr").is_err());
    let account = malakt_ai::chatgpt::Account {
        host_id: "n4rj9w".into(),
        client_id: Some("w5hk8d".into()),
        email: Some("q7xk2mvp@t8mz4q.example".into()),
        refresh_token: Some("k92cvb".into()),
    };
    let made = MemoryKeys::default();
    account.save(&made).unwrap();
    let text = made.read("chatgpt-account", "").unwrap().unwrap();
    change(&phone, cx, "AiChatGpt", &text).unwrap();
    let kept = malakt_ai::chatgpt::Account::load(&*keys).unwrap();
    assert_eq!(kept, Some(account));
    let shown = setting(&phone, cx, "AiChatGpt");
    assert_eq!(shown["text"], "q7xk2mvp@t8mz4q.example");
    assert!(!shown.to_string().contains("k92cvb"));
}

#[gpui_kit::test]
fn a_service_is_added_named_and_deleted_from_the_phone(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let (_dir, _keys, phone) = serving(cx);
    choose_service(&phone, cx, "add");
    let row = setting(&phone, cx, "AiCustom");
    assert_eq!(row["shape"], "openai");
    let next = json!({"name": "n5c8vr", "url": "https://n5c8vr.example/v1", "shape": "claude"});
    change(&phone, cx, "AiCustom", &next.to_string()).unwrap();
    let row = setting(&phone, cx, "AiCustom");
    assert_eq!(row["name"], "n5c8vr");
    assert_eq!(row["url"], "https://n5c8vr.example/v1");
    assert_eq!(row["shape"], "claude");
    let said = phone.ask(cx, mind("", "", json!({}))).unwrap();
    assert_eq!(said["service"]["name"], "n5c8vr");
    change(&phone, cx, "AiCustom", "").unwrap();
    assert!(!settings(&phone, cx)
        .iter()
        .any(|row| row["id"] == "AiCustom"));
}

#[gpui_kit::test]
fn the_servers_of_the_pc_are_searched_again_and_chosen_from_the_phone(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("e6r9tb")).unwrap();
    malakt_core::lock::enable(&mut store).unwrap();
    let started = Arc::new(Mutex::new(false));
    let running = started.clone();
    cx.executor().allow_parking();
    cx.update(|cx| {
        cx.set_global(Reach(Arc::new(|_| vec![IpAddr::from([127, 0, 0, 1])])));
        let config = AiConfig {
            keys: Arc::new(MemoryKeys::default()),
            env: Arc::new(|_| None),
            probe: Arc::new(move |url, _| {
                let id = match url {
                    "http://127.0.0.1:1337/v1/models" => "q7xk2mvp",
                    "http://127.0.0.1:5001/v1/models" => "h4wq8n1z",
                    _ => return Err("y9fz3wqd".into()),
                };
                match *running.lock().unwrap() {
                    true => Ok((200, json!({"data": [{"id": id}]}).to_string())),
                    false => Err("y9fz3wqd".into()),
                }
            }),
            ..AiConfig::default()
        };
        malakt_mahoz::init_with(store, config, cx);
        wait_for_rooms(cx);
        db::unlock(cx);
    });
    turn_on(cx);
    let phone = Synced::joined(cx);
    choose_service(&phone, cx, "local");
    let searched = |cx: &mut TestAppContext| {
        change(&phone, cx, "AiServer", "").unwrap();
        for _ in 0..500 {
            let row = setting(&phone, cx, "AiServer");
            if row["busy"] == false {
                return row;
            }
            step(cx);
        }
        panic!("探し終わりません");
    };
    let row = searched(cx);
    assert_eq!(
        (&row["look"], &row["servers"]),
        (&json!("server"), &json!([]))
    );
    assert!(row["fault"].as_str().unwrap().starts_with("手元に AI の"));
    *started.lock().unwrap() = true;
    let row = searched(cx);
    let jan = json!({"id": "http://127.0.0.1:1337", "name": "Jan", "on": true});
    let kobold = json!({"id": "http://127.0.0.1:5001", "name": "KoboldCpp", "on": false});
    assert_eq!(row["servers"], json!([jan, kobold]));
    assert_eq!((&row["fault"], &row["value"]), (&Value::Null, &json!("")));
    change(&phone, cx, "AiServer", "http://127.0.0.1:5001").unwrap();
    let row = setting(&phone, cx, "AiServer");
    assert_eq!(row["value"], "http://127.0.0.1:5001");
}

#[gpui_kit::test]
fn choosing_a_service_tells_its_settings_in_the_same_answer(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let (_dir, keys, phone) = serving(cx);
    keys.set(malakt_ai::Provider::Local, "t4hz9wqm").unwrap();
    choose_service(&phone, cx, "local");
    change(&phone, cx, "AiServer", "http://w8r3kd.example:1234").unwrap();
    let said = phone
        .ask(cx, mind("", "", json!({"service": "claude"})))
        .unwrap();
    let rows = &said["rows"];
    assert!(rows["AiServer"].is_null(), "{rows}");
    assert!(rows["AiKey"]["text"].as_str().unwrap().contains("••••"));
    let said = phone
        .ask(cx, mind("", "", json!({"service": "local"})))
        .unwrap();
    let rows = &said["rows"];
    assert_eq!(rows["AiServer"]["value"], "http://w8r3kd.example:1234");
    assert_eq!(rows["AiServer"]["name"], "サーバー");
    assert_eq!(rows["AiKey"]["text"], "••••");
    assert_eq!(rows["AiKey"]["own"], true);
    assert_eq!(said["efforts"], json!([]));
}

#[gpui_kit::test]
fn a_key_is_kept_for_the_service_of_the_chat_that_shows_it(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let (_dir, keys, phone) = serving(cx);
    let bot = cx.update(|cx| {
        let main = ai::shared(cx).update(cx, |s, cx| s.main_bot(cx).unwrap());
        main.id
    });
    let said = phone.ask(cx, mind(&bot, "", json!({}))).unwrap();
    let row = &said["rows"]["AiKey"];
    assert_eq!(row["put"]["id"], format!("{bot}/"));
    let put = json!({"op": "act", "act": "put", "kind": "settings", "id": row["put"]["id"],
        "key": row["field"], "value": "k92cvbt4hz9w"});
    phone.ask(cx, put).unwrap();
    let kept = keys.get(malakt_ai::Provider::Claude).unwrap();
    assert_eq!(kept.as_deref(), Some("k92cvbt4hz9w"));
}

#[gpui_kit::test]
fn the_shells_and_the_server_of_the_pc_are_chosen_from_the_phone(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let (_dir, _keys, phone) = serving(cx);
    let row = setting(&phone, cx, "AiShell");
    assert_eq!(row["value"], "");
    assert_eq!(row["choices"].as_array().unwrap().len(), 3);
    change(&phone, cx, "AiShell", "r8").unwrap();
    assert_eq!(terms(cx, |t| t.ai_profile.clone()).as_deref(), Some("r8"));
    assert_eq!(setting(&phone, cx, "AiShell")["value"], "r8");
    change(&phone, cx, "AiShell", "").unwrap();
    assert_eq!(terms(cx, |t| t.ai_profile.clone()), None);
    change(&phone, cx, "AiAcpShell", "r8").unwrap();
    assert_eq!(terms(cx, |t| t.acp_profile.clone()).as_deref(), Some("r8"));
    assert_eq!(setting(&phone, cx, "AiAcpShell")["value"], "r8");
    let dir = tempfile::tempdir().unwrap();
    let agent = add_acp_agent(cx, dir.path());
    choose_service(&phone, cx, agent.as_str());
    assert_eq!(setting(&phone, cx, "AiAgentShell")["value"], "");
    change(&phone, cx, "AiAgentShell", "r8").unwrap();
    assert_eq!(setting(&phone, cx, "AiAgentShell")["value"], "r8");
    choose_service(&phone, cx, "local");
    change(&phone, cx, "AiServer", "http://w8r3kd.example:1234").unwrap();
    let url = cx.update(|cx| malakt_mahoz::ai::shared(cx).read(cx).local_url.clone());
    assert_eq!(url, "http://w8r3kd.example:1234");
    assert_eq!(setting(&phone, cx, "AiServer")["value"], url);
}

#[gpui_kit::test]
fn the_github_account_of_the_pc_is_read_from_the_phone(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("e6r9tb")).unwrap();
    malakt_core::lock::enable(&mut store).unwrap();
    cx.executor().allow_parking();
    cx.update(|cx| {
        cx.set_global(Reach(Arc::new(|_| vec![IpAddr::from([127, 0, 0, 1])])));
        let config = AiConfig {
            keys: signed_in(),
            probe: Arc::new(|_, _| Err("w8r3kd".into())),
            whoami: Arc::new(|_| Vec::new()),
            ..AiConfig::default()
        };
        malakt_mahoz::init_with(store, config, cx);
        wait_for_rooms(cx);
    });
    cx.run_until_parked();
    cx.update(db::unlock);
    cx.run_until_parked();
    turn_on(cx);
    let phone = Synced::joined(cx);
    let row = setting(&phone, cx, "AiAccount");
    assert_eq!(row["look"], "account");
    assert_eq!(row["text"], "");
    change(&phone, cx, "AiAccount", "").unwrap();
    until(cx, "gh のアカウントが読まれる", |cx| {
        setting(&phone, cx, "AiAccount")["text"] == "gh にログインしていません"
    });
}

#[gpui_kit::test]
fn the_settings_of_the_app_on_the_pc_are_changed_from_the_phone(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let (dir, _keys, phone) = serving(cx);
    let rules = |cx: &mut TestAppContext| {
        cx.update(|cx| malakt_mahoz::downloads::shared(cx).read(cx).rules.clone())
    };
    let folder = dir.path().join("w8r3kd");
    std::fs::create_dir(&folder).unwrap();
    let folder = folder.to_string_lossy().into_owned();
    change(&phone, cx, "PcDownload0", &folder).unwrap();
    turn(&phone, cx, "PcDownload1", true);
    change(&phone, cx, "PcDownload2", "yyyy/mm").unwrap();
    let now = rules(cx);
    assert_eq!(now.folder.as_deref(), Some(std::path::Path::new(&folder)));
    assert!(now.ask);
    assert_eq!(now.subfolder.as_deref(), Some("yyyy/mm"));
    assert_eq!(setting(&phone, cx, "PcDownload0")["value"], folder);
    assert_eq!(setting(&phone, cx, "PcDownload1")["value"], "true");
    assert!(change(&phone, cx, "PcDownload2", "../k92cvb").is_err());
    change(&phone, cx, "PcDownload0", "").unwrap();
    change(&phone, cx, "PcDownload2", "").unwrap();
    assert_eq!((rules(cx).folder, rules(cx).subfolder), (None, None));

    change(&phone, cx, "PaneKeys", "tmux").unwrap();
    assert_eq!(setting(&phone, cx, "PaneKeys")["value"], "tmux");
    turn(&phone, cx, "PcReminders", true);
    assert_eq!(setting(&phone, cx, "PcReminders")["value"], "true");
    turn(&phone, cx, "PcAutoUpdate", false);
    assert_eq!(setting(&phone, cx, "PcAutoUpdate")["value"], "false");
    turn(&phone, cx, "PcEarlyUpdate", true);
    assert_eq!(setting(&phone, cx, "PcEarlyUpdate")["value"], "true");
    assert!(cx.update(|cx| !malakt_mahoz::update::enabled(cx)));
    assert_eq!(setting(&phone, cx, "PcBrowserData")["look"], "wipe");
}

#[gpui_kit::test]
fn a_synced_profile_shows_every_setting_a_profile_of_the_phone_shows(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let (_dir, _keys, phone) = serving(cx);
    let ids = |rows: Vec<Value>| {
        let ids = rows.iter().filter_map(|row| row["id"].as_str());
        ids.map(str::to_owned).collect::<Vec<_>>()
    };
    let own = Handset::new();
    let shown = own
        .ask(json!({"op": "screen", "view": "settings", "q": ""}))
        .unwrap();
    let pages = shown["pages"].as_array().unwrap().iter();
    let sections = pages.flat_map(|page| page["sections"].as_array().unwrap());
    let own = ids(sections
        .flat_map(|section| section["rows"].as_array().unwrap().clone())
        .collect());
    let by_service = [
        "AiCustom",
        "AiServer",
        "AiChatGpt",
        "AiKey",
        "AiAgentShell",
        "AiCoordinator",
    ];
    let synced = ids(settings(&phone, cx));
    for id in own {
        let known = synced.contains(&id) || by_service.contains(&id.as_str());
        assert!(known, "{id} {synced:?}");
    }
}

fn plugin(command: &str, values: Value) -> Value {
    json!({"op": "native", "action": "plugin", "command": command, "values": values})
}

#[gpui_kit::test]
fn the_plugins_of_the_pc_are_used_and_managed_from_the_phone(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let shelf = dir.path().join("w8r3kd");
    let other = dir.path().join("k92cvb");
    for folder in [&shelf, &other] {
        std::fs::create_dir(folder).unwrap();
    }
    let mut store = Store::open(dir.path().join("e6r9tb")).unwrap();
    store.set_setting("plugins.default", Some("off")).unwrap();
    let task = store.add_task_in(None, "吾輩は猫である").unwrap();
    let draft = malakt_core::TaskDraft {
        parent_id: Some(task.id.clone()),
        ..malakt_core::TaskDraft::titled("名前はまだ無い")
    };
    store.create_task(None, &draft).unwrap();
    start_with(cx, store, signed_in());
    turn_on(cx);
    let phone = Synced::joined(cx);
    let on = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        cx.update(|cx| {
            let place = malakt_plugins::Place::Task;
            malakt_mahoz::plugins::get(cx).commands(place).len()
        })
    };
    let example = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/plugins/task-markdown"
    );
    let add = plugin("install", json!({"path": example}));
    assert_eq!(
        phone.ask(cx, plugin("list", json!({}))).unwrap()["packages"],
        json!([])
    );
    assert!(phone.ask(cx, add.clone()).is_err());
    let missing = json!({"path": dir.path().join("t8mz4q")});
    assert!(phone.ask(cx, plugin("add_folder", missing)).is_err());
    for folder in [&shelf, &other] {
        let said = phone
            .ask(cx, plugin("add_folder", json!({"path": folder})))
            .unwrap();
        let folders = said["folders"].as_array().unwrap();
        assert!(folders
            .iter()
            .any(|f| f["path"] == json!(folder) && f["from"] == "setting"));
    }
    let said = phone
        .ask(cx, plugin("remove_folder", json!({"path": other})))
        .unwrap();
    assert!(!said["folders"].to_string().contains("k92cvb"));
    let said = phone.ask(cx, add.clone()).unwrap();
    assert!(phone.ask(cx, add).is_err());
    let row = said["packages"][0].clone();
    assert_eq!(row["enabled"], false);
    assert!(shelf.join("task-markdown/plugin.toml").is_file());
    assert!(shelf.join("task-markdown/plugin.wasm").is_file());
    assert_eq!(on(cx), 0);

    let id = json!({"id": row["id"]});
    let said = phone.ask(cx, plugin("enable", id.clone())).unwrap();
    assert_eq!(said["packages"][0]["enabled"], true);
    assert!(on(cx) > 0);
    let sheet = json!({"op": "screen", "view": "task", "id": task.id});
    let shown = phone.ask(cx, sheet.clone()).unwrap();
    let shown = shown["plugins"][0].clone();
    assert!(
        shown["fields"][0]["markdown"]
            .as_str()
            .unwrap()
            .contains("0 / 1"),
        "{shown}"
    );
    let command = &shown["actions"][0]["id"];
    let run = json!({"id": row["id"], "command": command, "export": "command", "target": task.id});
    let said = phone.ask(cx, plugin("run", run)).unwrap();
    assert!(said["copy"].as_str().unwrap().contains("吾輩は猫である"));
    let list = json!({"op": "screen", "view": "list", "scope": "all"});
    let listed = phone.ask(cx, list).unwrap();
    assert!(listed.to_string().contains("サブタスク"), "{listed}");

    let toggle = row["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["toggle"] == true)
        .unwrap();
    let mut next = row["settings"].clone();
    let key = toggle["id"].as_str().unwrap();
    next[key] = json!(toggle["value"] != true);
    let save = json!({
        "id": row["id"], "settings": next.to_string(), "original": row["settings"].to_string(),
    });
    let said = phone.ask(cx, plugin("save", save.clone())).unwrap();
    assert_eq!(said["packages"][0]["settings"], next);
    assert!(phone.ask(cx, plugin("save", save)).is_err());

    let said = phone.ask(cx, plugin("disable", id.clone())).unwrap();
    assert_eq!(said["packages"][0]["enabled"], false);
    assert_eq!(on(cx), 0);
    let shown = phone.ask(cx, sheet).unwrap();
    assert_eq!(shown["plugins"], json!([]));
    std::fs::write(shelf.join("task-markdown/c6wj3n"), "k92cvb").unwrap();
    let said = phone.ask(cx, plugin("remove", id)).unwrap();
    assert_eq!(said["packages"], json!([]));
    assert!(!shelf.join("task-markdown/plugin.toml").exists());
    assert!(shelf.join("task-markdown/c6wj3n").is_file());
}

fn caldav(command: &str, values: Value) -> Value {
    json!({"op": "native", "action": "caldav", "command": command, "values": values})
}

fn with_calendars(cx: &mut TestAppContext) -> Arc<MemorySecrets> {
    let secrets = Arc::new(MemorySecrets::default());
    let kept = secrets.clone();
    let found = |url: &str, user: &str, password: &str| {
        if password != "t8mz4q" && password != "c6wj3n" {
            return Err("認証できません".to_owned());
        }
        Ok(Discovery {
            base: url.into(),
            addresses: Vec::new(),
            calendars: vec![Found {
                href: "/k92cvb/".into(),
                name: "k92cvb".into(),
                read_only: false,
            }],
            user: Some(user.into()),
        })
    };
    cx.update(|cx| {
        let caldav = CalDav {
            secrets: kept,
            discover: Arc::new(found),
            connect: Arc::new(|url, user, password| service::connect(url, user, password)),
        };
        malakt_mahoz::caldav::connect(caldav, cx);
    });
    secrets
}

#[gpui_kit::test]
fn the_phone_hears_when_an_account_of_a_workspace_cannot_sync(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let (_dir, _bot, _) = start_with_bot(cx);
    with_calendars(cx);
    turn_on(cx);
    let phone = Synced::joined(cx);
    assert_eq!(phone.info()["ties"], json!({}));
    let login = json!({"provider": "caldav", "endpoint": "https://n4rj9w.example/dav/",
        "model": "w5hk8d", "token": "t8mz4q"});
    let said = phone.ask(cx, caldav("discover", login)).unwrap();
    let values = json!({"found": said["found"].to_string(), "chosen": "[\"/k92cvb/\"]",
        "name": "m2c7yd", "token": "t8mz4q"});
    let said = phone.ask(cx, caldav("add", values)).unwrap();
    let id = said["added"].as_str().unwrap().to_owned();
    let shell = json!({"op": "screen", "view": "shell"});
    let shell = phone.ask(cx, shell).unwrap();
    let rows = shell["workspaces"].as_array().unwrap();
    let tied: Vec<_> = rows.iter().filter(|row| row["account"] == *id).collect();
    assert_eq!(tied.len(), 1);
    assert_eq!(tied[0]["orphan"], false);
    phone.wait(cx, "fault", |info| {
        info["ties"][&id]["error"].is_string() && info["ties"][&id]["syncing"] == false
    });
}

#[gpui_kit::test]
fn an_account_of_a_calendar_is_added_changed_and_removed_from_the_phone(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let (_dir, _bot, _) = start_with_bot(cx);
    let secrets = with_calendars(cx);
    turn_on(cx);
    let phone = Synced::joined(cx);
    let login = |token: &str| {
        json!({"provider": "caldav", "endpoint": "https://n4rj9w.example/dav/",
            "model": "w5hk8d", "token": token})
    };
    assert!(phone.ask(cx, caldav("discover", login("h3nd8w"))).is_err());
    let said = phone.ask(cx, caldav("discover", login("t8mz4q"))).unwrap();
    let values = json!({"found": said["found"].to_string(), "chosen": "[]", "name": "m2c7yd",
        "token": "t8mz4q"});
    let said = phone.ask(cx, caldav("add", values)).unwrap();
    let id = said["added"].as_str().unwrap().to_owned();
    assert_eq!(secrets.get(&id).unwrap().as_deref(), Some("t8mz4q"));
    let list = phone.ask(cx, caldav("list", json!({}))).unwrap();
    assert_eq!(list["accounts"][0]["id"], id.as_str());
    assert!(!list.to_string().contains("t8mz4q"));
    let account = |token: &str| {
        json!({"id": id, "endpoint": "https://n4rj9w.example/dav/", "model": "w5hk8d",
            "token": token})
    };
    phone.ask(cx, caldav("refresh", account(""))).unwrap();
    phone.ask(cx, caldav("refresh", account("c6wj3n"))).unwrap();
    assert_eq!(secrets.get(&id).unwrap().as_deref(), Some("c6wj3n"));
    let said = phone.ask(cx, caldav("sync", account(""))).unwrap();
    assert_eq!(said["fault"], "");
    phone.ask(cx, caldav("remove", json!({"id": id}))).unwrap();
    assert_eq!(secrets.get(&id).unwrap(), None);
    let list = phone.ask(cx, caldav("list", json!({}))).unwrap();
    assert_eq!(list["accounts"], json!([]));
}

#[gpui_kit::test]
fn the_phone_starts_and_stops_the_http_door_of_the_pc(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let (_dir, _bot, _) = start_with_bot(cx);
    turn_on(cx);
    let phone = Synced::joined(cx);
    let mcp = |command: &str, port: u16| {
        json!({"op": "native", "action": "mcp", "command": command, "port": port,
            "fixed": false, "epoch": 0})
    };
    let shown = phone.ask(cx, mcp("status", 0)).unwrap();
    assert_eq!(shown["url"], Value::Null);
    let port = shown["port"].as_u64().unwrap() as u16;
    let shown = phone.ask(cx, mcp("start", port)).unwrap();
    let open = cx.update(|cx| malakt_mahoz::mcp_http::port(cx)).unwrap();
    assert_eq!(shown["port"], open);
    assert!(shown["url"].as_str().unwrap().contains(&open.to_string()));
    let shown = phone.ask(cx, mcp("stop", 0)).unwrap();
    assert_eq!(shown["url"], Value::Null);
    assert_eq!(cx.update(|cx| malakt_mahoz::mcp_http::port(cx)), None);
}

#[gpui_kit::test]
fn a_page_of_a_synced_profile_sends_from_the_pc_with_the_certificates_there(
    cx: &mut TestAppContext,
) {
    if ran_in_its_own_process() {
        return;
    }
    let _dir = start_on_disk(cx);
    let phone = Synced::joined(cx);
    let made = json!({"op": "act", "act": "new_artifact", "task": null, "kind": "markdown",
        "body": "吾輩は猫である"});
    let page = phone.ask(cx, made).unwrap()["id"].clone();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut lines = std::io::BufReader::new(&stream);
        let mut asked = String::new();
        while !asked.ends_with("\r\n\r\n") {
            std::io::BufRead::read_line(&mut lines, &mut asked).unwrap();
        }
        let answer = "HTTP/1.1 200 OK\r\ncontent-length: 6\r\nconnection: close\r\n\r\nt8mz4q";
        std::io::Write::write_all(&mut &stream, answer.as_bytes()).unwrap();
    });
    let text = json!({"id": 7, "name": "fetch", "args": {"url": format!("{origin}/n4rj9w")}});
    let net = |command: &str, more: Value| {
        let mut ask = json!({"op": "native", "action": "page_net", "command": command,
            "artifact": page});
        let ask_map = ask.as_object_mut().unwrap();
        ask_map.extend(more.as_object().unwrap().clone());
        ask
    };
    let send = net("fetch", json!({"text": text.to_string()}));
    let asked = phone
        .ask(cx, net("ask", json!({"text": text.to_string()})))
        .unwrap();
    assert_eq!(asked["origin"], json!(origin));
    let chosen = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/legacy.p12");
    let cert = json!({"path": chosen, "password": "w8dz3nq7"});
    let cert = phone.ask(cx, net("add_cert", cert)).unwrap()["id"].clone();
    let choice = json!({"origin": origin, "allowed": true, "cert": cert});
    let told = phone.ask(cx, net("decide", choice)).unwrap();
    assert_eq!(told["hosts"][0]["cert"], cert);
    let kept = cx.update(|cx| {
        let store = &db::shared(cx).read(cx).store;
        store.client_certs().unwrap()
    });
    assert_eq!(kept[0].name, "legacy.p12");
    assert!(std::path::Path::new(&kept[0].path).is_absolute());
    let got = phone.ask(cx, send.clone()).unwrap();
    assert_eq!(got["row"]["state"], "200　6 B", "{got}");
    assert_eq!(got["row"]["cert"], "legacy.p12");
    phone.cut(cx);
    let early = net("ask", json!({"text": text.to_string()}));
    let early = phone.ask(cx, early).unwrap();
    assert!(early["script"]
        .as_str()
        .unwrap()
        .starts_with("window.__malaktData(7, {\"error\""));
    let failed = phone.ask(cx, send).unwrap();
    assert_eq!(failed["row"]["state"], "失敗");
    assert!(failed["script"]
        .as_str()
        .unwrap()
        .contains("つながっていない"));
}

struct Moving {
    phone: Handset,
    pc: tempfile::TempDir,
    rings: Arc<MemoryKeys>,
    launched: Arc<Mutex<Vec<String>>>,
}

impl Moving {
    fn new(cx: &mut TestAppContext) -> Self {
        start(cx);
        let pc = tempfile::tempdir().unwrap();
        let launched = Arc::new(Mutex::new(Vec::new()));
        let rings = Arc::new(MemoryKeys::default());
        let (log, ring) = (launched.clone(), rings.clone());
        let launch: profiles::Launch = Arc::new(move |_, id| {
            log.lock().unwrap().push(id.to_owned());
            Ok(())
        });
        cx.update(|cx| {
            cx.set_global(Profiles::at(pc.path().to_owned(), String::new(), launch));
            cx.set_global(Rings(Arc::new(move |_| ring.clone())));
        });
        turn_on(cx);
        let phone = Handset::joined(cx);
        let mut s = Store::open(&phone.path).unwrap();
        s.create_task(None, &malakt_core::TaskDraft::titled("吾輩は猫である"))
            .unwrap();
        s.create_ai_bot("m5zx82", "").unwrap();
        Self {
            phone,
            pc,
            rings,
            launched,
        }
    }

    fn start(&self) -> Result<Value, String> {
        self.phone.ask(json!({
            "hand": "start", "to": self.phone.pc, "name": "k92cvb", "secret": self.phone.secret,
            "lock": true, "keys": {"caldav": {"r7dp4x": "h2vn9c"}},
        }))
    }

    fn started(&self, cx: &mut TestAppContext, answer: &'static str) -> Result<Value, String> {
        std::thread::scope(|scope| {
            let sent = scope.spawn(|| self.start());
            until(cx, "PC に確認が出る", |cx| door(cx).handing.is_some());
            assert_eq!(self.listed(), 1);
            let window = cx.update(|cx| sync_window::window(cx)).expect("開く");
            assert!(visible(cx, window, "hand-profile"));
            click(cx, window, answer);
            while !sent.is_finished() {
                step(cx);
            }
            sent.join().unwrap()
        })
    }

    fn listed(&self) -> usize {
        profiles::read(self.pc.path()).unwrap().len()
    }

    fn adds_a_task(&self) -> bool {
        self.phone
            .ask(json!({"op": "act", "act": "add_task", "scope": "all", "title": "名前はまだ無い"}))
            .is_ok()
    }
}

#[gpui_kit::test]
fn a_profile_of_the_phone_moves_to_the_pc_and_stays_open_on_the_phone(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let moving = Moving::new(cx);
    let said = moving.started(cx, "hand-yes").unwrap();
    let mirror = said["profile"].as_str().unwrap().to_owned();
    assert!(mirror.starts_with("pc-"));
    assert_eq!(said["name"], "k92cvb");
    let listed = profiles::read(moving.pc.path()).unwrap();
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[1].name, "k92cvb");
    assert_eq!(*moving.launched.lock().unwrap(), [listed[1].id.clone()]);
    let own = Store::open(profiles::database_in(moving.pc.path(), &listed[1].id)).unwrap();
    let every = own
        .tasks(malakt_core::Scope::All, &malakt_core::TaskFilter::default())
        .unwrap();
    assert!(every.iter().any(|task| task.title == "吾輩は猫である"));
    assert!(own
        .ai_bots()
        .unwrap()
        .iter()
        .any(|bot| bot.name == "m5zx82"));
    let password = moving.rings.read("caldav-r7dp4x", "").unwrap();
    assert_eq!(password.as_deref(), Some("h2vn9c"));
    let path = std::path::Path::new(&moving.phone.path);
    let copy = Store::open(path.with_file_name(format!("{mirror}.sqlite3"))).unwrap();
    let copied = copy
        .tasks(malakt_core::Scope::All, &malakt_core::TaskFilter::default())
        .unwrap();
    assert!(copied.iter().any(|task| task.title == "吾輩は猫である"));
    assert!(!moving.adds_a_task());
    assert_eq!(door(cx).handing, None);
    let again = during(cx, || moving.start()).unwrap();
    assert_eq!(again["profile"], mirror);
    assert_eq!(moving.listed(), 2);
}

#[gpui_kit::test]
fn a_profile_stays_on_the_phone_until_the_pc_says_yes(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let moving = Moving::new(cx);
    assert!(moving.started(cx, "hand-no").is_err());
    assert_eq!(moving.listed(), 1);
    assert_eq!(
        moving.phone.ask(json!({"hand": "state"})).unwrap()["away"],
        false
    );
    assert!(moving.adds_a_task());
    moving.started(cx, "hand-yes").unwrap();
    assert_eq!(moving.listed(), 2);
}

struct Leaving {
    phone: Synced,
    pc: std::path::PathBuf,
    _dir: tempfile::TempDir,
}

impl Leaving {
    fn new(cx: &mut TestAppContext) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let pc = dir.path().join("t8mz4q.sqlite3");
        let mut s = Store::open(&pc).unwrap();
        s.create_task(None, &malakt_core::TaskDraft::titled("吾輩は猫である"))
            .unwrap();
        let keys = Arc::new(MemoryKeys::default());
        keys.write("api-key-claude", "", "r5vbn8qk").unwrap();
        start_with(cx, s, keys);
        turn_on(cx);
        Self {
            phone: Synced::joined(cx),
            pc,
            _dir: dir,
        }
    }

    fn offered(&self, cx: &mut TestAppContext) -> u64 {
        with(cx, |remote, cx| {
            let id = remote.phones(cx)[0].id.clone();
            remote.give_profile(&id, cx);
        });
        self.phone.wait(cx, "スマホに確認が出る", |info| {
            info["offer"]["turn"].is_u64()
        });
        let info = self.phone.now(json!({"far": "info"})).unwrap();
        info["offer"]["turn"].as_u64().unwrap()
    }

    fn take(&self, cx: &mut TestAppContext, turn: u64) -> Result<Value, String> {
        let start = json!({
            "take": "start", "turn": turn, "secret": self.phone.secret, "lock": true,
        });
        self.phone.ask(cx, start)
    }

    fn taken(&self, said: &Value) -> String {
        let profile = said["profile"].as_str().unwrap();
        let at = std::path::Path::new(&self.phone.path);
        let own = at.with_file_name(format!("{profile}.sqlite3"));
        own.to_string_lossy().into_owned()
    }

    fn away(&self) -> Option<Value> {
        malakt_core::handover::away(&Store::open(&self.pc).unwrap()).unwrap()
    }
}

#[gpui_kit::test]
fn a_profile_of_the_pc_moves_to_the_phone_and_the_pc_keeps_its_data(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let leaving = Leaving::new(cx);
    let plugins = tempfile::tempdir().unwrap();
    std::fs::create_dir(plugins.path().join("w5hk8d")).unwrap();
    std::fs::write(plugins.path().join("w5hk8d/plugin.toml"), "k92cvb").unwrap();
    std::env::set_var(malakt_plugins::ENV_DIRS, plugins.path());
    let turn = leaving.offered(cx);
    assert_eq!(leaving.away(), None);
    let said = leaving.take(cx, turn).unwrap();
    let taken = leaving.taken(&said);
    let plugin = std::path::Path::new(&taken)
        .with_extension("plugins")
        .join("w5hk8d/plugin.toml");
    assert_eq!(std::fs::read_to_string(plugin).unwrap(), "k92cvb");
    let own = Store::open(taken).unwrap();
    let titles = |s: &Store| {
        let all = s
            .tasks(malakt_core::Scope::All, &malakt_core::TaskFilter::default())
            .unwrap();
        all.into_iter().map(|task| task.title).collect::<Vec<_>>()
    };
    assert_eq!(titles(&own), ["吾輩は猫である"]);
    assert_eq!(titles(&Store::open(&leaving.pc).unwrap()), titles(&own));
    assert_eq!(malakt_core::handover::term(&own).unwrap(), 1);
    assert_eq!(malakt_core::handover::away(&own).unwrap(), None);
    let pc = own.setting(malakt_core::handover::PC).unwrap().unwrap();
    let pc: Value = serde_json::from_str(&pc).unwrap();
    assert_eq!(pc["id"], leaving.phone.phone.pc);
    let away = leaving.away().unwrap();
    assert_eq!(away["phone"]["name"], "h3n07f");
    let claude = said["connections"].as_array().unwrap().iter();
    let claude: Vec<_> = claude.filter(|row| row["token"] == "r5vbn8qk").collect();
    assert_eq!(claude.len(), 1);
    assert_eq!(claude[0]["provider"], "claude");
    until(cx, "PC の表示が終わる", |cx| {
        door(cx).giving.is_none()
    });
    let finish = json!({"take": "finish", "secret": leaving.phone.secret});
    let again = leaving.phone.ask(cx, finish).unwrap();
    assert_eq!(again, said);
    leaving.phone.ask(cx, json!({"take": "done"})).unwrap();
    let info = leaving.phone.now(json!({"far": "info"})).unwrap();
    assert_eq!(info["taking"], false);
}

#[gpui_kit::test]
fn a_profile_stays_on_the_pc_until_the_phone_says_yes(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let leaving = Leaving::new(cx);
    leaving.offered(cx);
    leaving.phone.ask(cx, json!({"take": "refuse"})).unwrap();
    until(cx, "PC に返事が届く", |cx| door(cx).giving.is_none());
    assert_eq!(
        door(cx).error.as_deref(),
        Some("スマホで「いいえ」が選ばれました")
    );
    let turn = leaving.offered(cx);
    cx.update(sync_window::open_anywhere);
    cx.run_until_parked();
    let window = cx.update(|cx| sync_window::window(cx)).expect("開く");
    assert!(visible(cx, window, "give-profile"));
    click(cx, window, "give-stop");
    leaving
        .phone
        .wait(cx, "確認が消える", |info| info["offer"].is_null());
    assert!(leaving.take(cx, turn).is_err());
    assert_eq!(leaving.away(), None);
}

struct Lending {
    leaving: Leaving,
    own: String,
    held: Store,
}

impl Lending {
    fn new(cx: &mut TestAppContext) -> Self {
        let leaving = Leaving::new(cx);
        assert_eq!(door(cx).feed, None);
        let turn = leaving.offered(cx);
        let said = leaving.take(cx, turn).unwrap();
        until(cx, "PC が閲覧のみになる", |cx| {
            door(cx)
                .feed
                .is_some_and(|feed| feed.signal == Signal::Offline)
        });
        let own = leaving.taken(&said);
        let held = Store::open(&own).unwrap();
        Self { leaving, own, held }
    }

    fn ask(&self, input: Value) -> Value {
        let told = malakt_mobile::request(&self.own, &input.to_string());
        let told: Value = serde_json::from_str(&told).unwrap();
        assert!(told.get("error").is_none(), "{told}");
        told
    }

    fn connect(&self, cx: &mut TestAppContext) {
        let secret = &self.leaving.phone.secret;
        self.ask(json!({"feed": "open", "secret": secret, "lock": true}));
        until(cx, "PC で編集できる", |cx| {
            door(cx).feed.unwrap().edits
        });
    }
}

fn titled(cx: &mut TestAppContext, title: &str) -> bool {
    cx.update(|cx| {
        let tasks = db::shared(cx).read(cx).store.all_tasks().unwrap();
        tasks.iter().any(|task| task.title == title)
    })
}

fn add_on_the_pc(cx: &mut TestAppContext, title: &str) -> Result<String, String> {
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let draft = malakt_core::TaskDraft::titled(title);
            let made = db.store.create_task(None, &draft);
            cx.notify();
            made.map(|task| task.id).map_err(|e| e.to_string())
        })
    })
}

fn blocked_on_the_pc(cx: &mut TestAppContext) -> Option<&'static str> {
    let session = cx.update(|cx| malakt_mahoz::ai::shared(cx));
    session.read_with(cx, |s, cx| s.send_blocked("m5zx82", cx))
}

#[gpui_kit::test]
fn a_profile_held_by_the_phone_is_edited_on_the_pc_only_while_connected(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let lending = Lending::new(cx);
    lending.connect(cx);
    let made = add_on_the_pc(cx, "k92cvb").unwrap();
    until(cx, "PC のタスクがスマホに届く", |_| {
        let task = lending.held.task(&made);
        task.is_ok_and(|task| task.title == "k92cvb")
    });
    let news = lending.ask(json!({"feed": "wait"}));
    assert!(news["at"].as_u64().unwrap() > 0);
    assert_ne!(
        blocked_on_the_pc(cx),
        Some(malakt_mahoz::ai::UNSENT_AT_PHONE)
    );

    lending.ask(json!({"link": "rest", "now": true}));
    until(cx, "切れるとオフラインになる", |cx| {
        door(cx).feed.unwrap().signal == Signal::Offline
    });
    assert!(titled(cx, "k92cvb"));
    assert!(!door(cx).feed.unwrap().edits);
    assert_eq!(
        blocked_on_the_pc(cx),
        Some(malakt_mahoz::ai::UNSENT_AT_PHONE)
    );
    assert_eq!(
        add_on_the_pc(cx, "m5zx82").unwrap_err(),
        malakt_core::held::REFUSED
    );
}

#[gpui_kit::test]
fn tasks_added_on_the_phone_that_holds_the_profile_reach_the_pc(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    let mut lending = Lending::new(cx);
    let task = malakt_core::TaskDraft::titled;
    lending.held.create_task(None, &task("q7xk2mvp")).unwrap();
    let base = lending.ask(json!({"op": "screen", "view": "base"}));
    assert_eq!(base["feeds"], true);
    lending.connect(cx);
    until(cx, "PC にタスクが届く", |cx| titled(cx, "q7xk2mvp"));
    lending
        .held
        .create_task(None, &task("名前はまだ無い"))
        .unwrap();
    until(cx, "あとの変更も届く", |cx| {
        titled(cx, "名前はまだ無い")
    });
    until(cx, "同期した時刻が残る", |cx| {
        let feed = door(cx).feed.unwrap();
        feed.at.is_some() && feed.signal != Signal::Offline
    });
}

#[gpui_kit::test]
fn a_chat_of_the_phone_that_holds_the_profile_goes_on_on_the_pc(cx: &mut TestAppContext) {
    if ran_in_its_own_process() {
        return;
    }
    use malakt_core::chats;
    let mut lending = Lending::new(cx);
    let talk = |rows: &[&str]| {
        let rows: Vec<Value> = rows
            .iter()
            .map(|text| json!({"k": "assistant", "t": text}))
            .collect();
        json!({"id": "c5drx9", "items": rows, "turns": []})
    };
    let row = |id: &str, updated: i64| chats::Row {
        id: id.into(),
        updated,
        ..Default::default()
    };
    let session = cx.update(|cx| malakt_mahoz::ai::shared(cx));
    let shown = |cx: &mut TestAppContext| session.read_with(cx, |s, _| s.items.len());
    chats::save(&mut lending.held, "c5drx9", &talk(&["w5hk8d"])).unwrap();
    chats::touch(&mut lending.held, row("c5drx9", 1)).unwrap();
    lending.connect(cx);
    until(cx, "スマホの会話が PC の一覧に出る", |cx| {
        session.read_with(cx, |s, _| s.chats.iter().any(|chat| chat.id == "c5drx9"))
    });
    session.update(cx, |s, cx| s.open_chat("c5drx9", cx));
    assert_eq!(shown(cx), 1);
    chats::save(&mut lending.held, "c5drx9", &talk(&["w5hk8d", "n4rj9w"])).unwrap();
    until(cx, "開いている会話に続きが出る", |cx| {
        shown(cx) == 2
    });
    chats::save(&mut lending.held, "z6qp3n", &talk(&["b3xv7t"])).unwrap();
    chats::touch(&mut lending.held, row("z6qp3n", 2)).unwrap();
    session.update(cx, |s, cx| s.toggle_reaction(0, "👍", cx));
    until(cx, "PC の変更がスマホに届く", |_| {
        let chat = chats::load(&lending.held, "c5drx9").unwrap().unwrap();
        chat["items"][0]["r"][0]["e"] == "👍" && chat["items"][1]["t"] == "n4rj9w"
    });
    let listed = chats::index(&lending.held).unwrap().chats;
    assert!(listed.iter().any(|chat| chat.id == "z6qp3n"));
}

fn pc_task(cx: &mut TestAppContext, id: &str) -> malakt_core::Task {
    cx.update(|cx| db::shared(cx).read(cx).store.task(id).unwrap())
}

fn completed_shows(cx: &mut TestAppContext, phone: &Synced, text: &str) -> String {
    let closed = json!({"op":"screen","view":"list","scope":"all","tab":"closed"});
    phone
        .ask(cx, closed)
        .map(|said| said.to_string())
        .unwrap_or_default()
        .replace(text, &format!("[{text}]"))
}

#[gpui_kit::test]
fn a_phone_comments_and_completes_then_the_pc_edits_the_title_and_undo_comes_back_to_the_phone(
    cx: &mut TestAppContext,
) {
    if ran_in_its_own_process() {
        return;
    }
    let _dir = start_on_disk(cx);
    make_task(cx, "吾輩は猫である");
    let phone = Synced::joined(cx);
    assert!(phone.sees(cx, "吾輩は猫である"));
    let id = phone.ask(cx, list()).unwrap()["rows"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    phone
        .ask(
            cx,
            json!({"op":"act","act":"comment","id":id,"body":"名前はまだ無い。"}),
        )
        .unwrap();
    phone
        .ask(
            cx,
            json!({"op":"act","act":"status","id":id,"status":"completed"}),
        )
        .unwrap();
    until(cx, "PC に完了が届く", |cx| {
        pc_task(cx, &id).status == malakt_core::Status::Completed
    });
    let said = cx.update(|cx| db::shared(cx).read(cx).store.comments(&id).unwrap());
    assert!(said
        .iter()
        .any(|comment| comment.body == "名前はまだ無い。"));

    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store.undo_mark().unwrap();
            let task = db.store.task(&id).unwrap();
            let draft = malakt_core::TaskDraft {
                title: "どこで生れた".into(),
                ..malakt_core::TaskDraft::from(&task)
            };
            db.store.update_task(&id, &draft).unwrap();
            cx.notify();
        })
    });
    phone.copied(cx);
    until(cx, "PC で直した題名が出る", |cx| {
        completed_shows(cx, &phone, "どこで生れた").contains("[どこで生れた]")
    });
    let read = completed_shows(cx, &phone, "どこで生れた");
    assert!(!read.contains("吾輩は猫である"), "{read}");

    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            assert!(db.store.undo().unwrap());
            cx.notify();
        })
    });
    assert_eq!(pc_task(cx, &id).title, "吾輩は猫である");
    phone.copied(cx);
    until(cx, "Ctrl+Z の題名が出る", |cx| {
        completed_shows(cx, &phone, "吾輩は猫である").contains("[吾輩は猫である]")
    });
    assert_eq!(pc_task(cx, &id).status, malakt_core::Status::Completed);
}

#[gpui_kit::test]
fn a_pc_change_made_while_the_phone_is_cut_arrives_on_connecting_and_the_phone_comment_goes_back(
    cx: &mut TestAppContext,
) {
    if ran_in_its_own_process() {
        return;
    }
    let _dir = start_on_disk(cx);
    make_task(cx, "吾輩は猫である");
    let phone = Synced::joined(cx);
    assert!(phone.sees(cx, "吾輩は猫である"));
    phone.copied(cx);
    phone.cut(cx);
    assert_eq!(phone.info()["can"], false);
    assert!(phone.sees(cx, "吾輩は猫である"));
    assert!(phone.ask(cx, add("薄暗い")).is_err());

    make_task(cx, "名前はまだ無い");
    assert!(titles(cx).contains(&"名前はまだ無い".to_owned()));
    phone.open(cx, true);
    until(cx, "つながったあとに PC の追加が出る", |cx| {
        phone.sees(cx, "名前はまだ無い")
    });
    let id = phone.ask(cx, list()).unwrap()["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["title"] == "名前はまだ無い")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    phone
        .ask(
            cx,
            json!({"op":"act","act":"comment","id":id,"body":"どこで生れたか"}),
        )
        .unwrap();
    until(cx, "PC にスマホのコメントが届く", |cx| {
        let said = cx.update(|cx| db::shared(cx).read(cx).store.comments(&id).unwrap());
        said.iter().any(|comment| comment.body == "どこで生れたか")
    });
    assert_eq!(pc_task(cx, &id).title, "名前はまだ無い");
}

#[gpui_kit::test]
fn a_phone_adds_to_a_workspace_and_the_pc_renames_it_and_moves_one_task_away(
    cx: &mut TestAppContext,
) {
    if ran_in_its_own_process() {
        return;
    }
    let _dir = start_on_disk(cx);
    let (home, away) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let home = db.store.create_workspace(None, "k92cvb").unwrap().id;
            let away = db.store.create_workspace(None, "r4t9x").unwrap().id;
            (home, away)
        })
    });
    let phone = Synced::joined(cx);
    let names = |said: &Value| -> Vec<String> {
        said["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["title"].as_str().unwrap().to_owned())
            .collect()
    };
    let in_home = |cx: &mut TestAppContext| -> Vec<String> {
        cx.update(|cx| {
            let store = &db::shared(cx).read(cx).store;
            let filter = malakt_core::TaskFilter::default();
            let scope = malakt_core::Scope::Workspace(&home);
            let tasks = store.tasks(scope, &filter).unwrap();
            tasks.into_iter().map(|task| task.title).collect()
        })
    };
    for title in ["吾輩は猫である", "名前はまだ無い"] {
        phone
            .ask(
                cx,
                json!({"op": "act", "act": "add_task", "scope": home, "title": title}),
            )
            .unwrap();
    }
    let listed = phone
        .ask(cx, json!({"op": "screen", "view": "list", "scope": home}))
        .unwrap();
    assert_eq!(names(&listed), ["吾輩は猫である", "名前はまだ無い"]);
    until(cx, "PC のワークスペースに 2 件出る", |cx| {
        in_home(cx).len() == 2
    });
    assert_eq!(in_home(cx), ["吾輩は猫である", "名前はまだ無い"]);

    let moved = cx.update(|cx| {
        db::shared(cx)
            .read(cx)
            .store
            .tasks(malakt_core::Scope::All, &malakt_core::TaskFilter::default())
            .unwrap()
    });
    let moved = moved
        .into_iter()
        .find(|task| task.title == "名前はまだ無い")
        .unwrap()
        .id;
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store.rename_workspace(&home, "m2c7yd").unwrap();
            db.store.move_task(&moved, Some(&away)).unwrap();
            cx.notify();
        })
    });
    phone.copied(cx);
    let shell = phone
        .ask(cx, json!({"op": "screen", "view": "shell"}))
        .unwrap();
    let row = shell["workspaces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == home.as_str())
        .unwrap();
    assert_eq!(row["name"], "m2c7yd");

    phone.cut(cx);
    phone.open(cx, true);
    let reopened = phone
        .ask(cx, json!({"op": "screen", "view": "list", "scope": home}))
        .unwrap();
    assert_eq!(names(&reopened), ["吾輩は猫である"]);
    let shell = phone
        .ask(cx, json!({"op": "screen", "view": "shell"}))
        .unwrap();
    let row = shell["workspaces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == home.as_str())
        .unwrap();
    assert_eq!(row["name"], "m2c7yd");
    assert_eq!(in_home(cx), ["吾輩は猫である"]);
}

#[gpui_kit::test]
fn a_talk_begun_on_the_phone_is_continued_on_the_pc_and_the_phone_reads_both_sides(
    cx: &mut TestAppContext,
) {
    if ran_in_its_own_process() {
        return;
    }
    let (_dir, bot, said) = start_with_bot(cx);
    turn_on(cx);
    let phone = Synced::joined(cx);
    let chat = malakt_core::new_id();
    let ask = |text: &str| {
        json!({"op": "native", "action": "ask",
            "original": {"id": chat, "bot": bot}, "values": {"message": text}})
    };
    let talk = json!({"op": "screen", "view": "talk", "bot": bot, "id": chat});
    phone.ask(cx, ask("吾輩は猫である")).unwrap();
    let session = cx.update(|cx| malakt_mahoz::ai::shared(cx));
    until(cx, "PC の会話の一覧に出る", |cx| {
        session.read_with(cx, |s, _| s.chats.iter().any(|c| c.id == chat))
    });
    session.update(cx, |s, cx| s.open_chat(&chat, cx));
    until(cx, "PC に最初のやりとりが出る", |cx| {
        session.read_with(cx, |s, _| s.items.len() == 2)
    });
    session.update(cx, |s, cx| {
        assert!(s.send("どこで生れたか", String::new(), cx));
    });
    until(cx, "PC の続きの返答が届く", |cx| {
        session.read_with(cx, |s, _| s.items.len() == 4)
    });
    assert_eq!(said.lock().unwrap().len(), 2);

    phone.cut(cx);
    phone.open(cx, true);
    until(cx, "スマホに 2 人分の発言が出る", |cx| {
        phone
            .ask(cx, talk.clone())
            .is_ok_and(|shown| shown.to_string().contains("どこで生れたか"))
    });
    let shown = phone.ask(cx, talk.clone()).unwrap().to_string();
    let first = shown.find("吾輩は猫である").expect(&shown);
    let second = shown.find("どこで生れたか").expect(&shown);
    assert!(first < second, "{shown}");
}
