#![cfg(unix)]

mod common;
use common::*;

use std::net::IpAddr;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use gpui_kit::test::TestQueryExt;
use gpui_kit::{AnyWindowHandle, Entity, TestAppContext};
use malakt_ai::keys::{KeyStore, MemoryKeys};
use malakt_core::phones::Phone;
use malakt_core::Store;
use malakt_mahoz::ai::{self, ShellPlace};
use malakt_mahoz::remote::{self, Door, Reach, Remote};
use malakt_mahoz::state::CustomizeSection;
use malakt_mahoz::term::{self, Terms};
use malakt_mahoz::theme::{self, Choice};
use malakt_mahoz::{db, AiConfig, MainView};
use malakt_mobile::link::{join, key_of, Code, Guest, Keys, Said};
use serde_json::{json, Value};

const WAIT: Duration = Duration::from_secs(20);

fn alone() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

fn start(cx: &mut TestAppContext) -> Arc<MemoryKeys> {
    let keys = Arc::new(MemoryKeys::default());
    start_with(cx, Store::open_in_memory().unwrap(), keys.clone());
    keys
}

fn start_with(cx: &mut TestAppContext, store: Store, keys: Arc<dyn KeyStore>) {
    let reach = Reach(Arc::new(|| vec![IpAddr::from([127, 0, 0, 1])]));
    start_on(cx, store, keys, reach);
}

fn start_on(cx: &mut TestAppContext, store: Store, keys: Arc<dyn KeyStore>, reach: Reach) {
    cx.executor().allow_parking();
    std::env::set_var("PS1", "$ ");
    std::env::set_var("ENV", "");
    cx.update(|cx| {
        cx.set_global(reach);
        let config = AiConfig {
            keys,
            ..AiConfig::default()
        };
        malakt_mahoz::init_with(store, config, cx);
        term::shared(cx).update(cx, |terms, cx| {
            terms.set_profiles(vec![profile("sh", "/bin/sh"), profile("r8", "/bin/sh")], cx)
        });
    });
    cx.run_until_parked();
}

fn step(cx: &mut TestAppContext) {
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(20));
    std::thread::sleep(Duration::from_millis(4));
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
    with(cx, |remote, cx| remote.turn(true, cx));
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
                .native("join", json!({"code": code, "name": "h3n07f"}))
                .unwrap()
        });
        until(cx, "PC に確認が出る", |cx| door(cx).joining.is_some());
        let digits = shown["digits"].as_str().unwrap().to_owned();
        assert_eq!(digits.len(), 6);
        assert_eq!(
            door(cx).joining,
            Some(("h3n07f".to_owned(), digits.clone()))
        );
        assert_eq!(door(cx).code, None);
        with(cx, |remote, cx| remote.allow(&digits, cx));
        let joined = during(cx, || phone.native("joined", json!({})).unwrap());
        phone.secret = shown["secret"].as_str().unwrap().to_owned();
        phone.pc = joined["id"].as_str().unwrap().to_owned();
        phone
    }

    fn open(&self, cx: &mut TestAppContext) {
        self.native("open", json!({"id": self.pc, "secret": self.secret}))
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
fn a_phone_joins_after_the_digits_are_allowed_and_types_in_a_terminal(cx: &mut TestAppContext) {
    let _one = alone();
    start(cx);
    assert_eq!(door(cx), Door::default());
    turn_on(cx);
    let phone = Handset::joined(cx);
    assert_eq!(phones(cx)[0].name, "h3n07f");
    assert!(!phones(cx)[0].while_locked);
    let listed = phone.native("list", json!({})).unwrap();
    assert_eq!(listed["pcs"][0]["id"], phone.pc.as_str());
    assert_eq!(listed["pcs"][0]["state"], "closed");
    phone.open(cx);
    until(cx, "PC につながっている端末が出る", |cx| {
        door(cx).online == [phones(cx)[0].id.clone()]
    });
    let seen = phone.look(None);
    assert_eq!(seen["shells"].as_array().unwrap().len(), 2);
    assert_eq!(seen["locked"], false);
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
    let _one = alone();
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
        "見えている行のすぐ下の 2 行も届く",
        |_| {
            let seen = phone.look(Some(id));
            let lines: Vec<String> = shown(&seen).lines().map(str::to_owned).collect();
            seen["screen"]["more"] == 2
                && lines == (110..=117).map(|n| n.to_string()).collect::<Vec<_>>()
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
fn a_locked_pc_refuses_the_phone_until_it_is_allowed_while_locked(cx: &mut TestAppContext) {
    let _one = alone();
    start(cx);
    turn_on(cx);
    let phone = Handset::joined(cx);
    phone.open(cx);
    let made = phone.does(cx, json!({"do": "open"})).unwrap();
    let id = made["terminal"].as_u64().unwrap();
    phone
        .does(cx, json!({"do": "view", "terminal": id}))
        .unwrap();
    phone.shows(cx, id, "$");
    lock(cx);
    phone.wait(cx, "ロックがスマホに伝わる", |seen| {
        seen["locked"] == true
    });
    let refused = phone.does(cx, json!({"do": "open"}));
    assert_eq!(refused, Err("PC がロック中です".to_owned()));
    let device = phones(cx)[0].id.clone();
    with(cx, |remote, cx| remote.while_locked(&device, true, cx));
    phone.wait(cx, "許可すると使える", |seen| {
        seen["locked"] == false && seen["terminals"][0]["id"] == id
    });
    phone
        .does(
            cx,
            json!({"do": "type", "terminal": id, "text": "echo n6-$((3+4))\n"}),
        )
        .unwrap();
    phone.shows(cx, id, "n6-7");
    let made = phone.does(cx, json!({"do": "open"})).unwrap();
    assert!(made["terminal"].as_u64().unwrap() > id);
}

#[gpui_kit::test]
fn a_removed_phone_is_cut_and_cannot_come_back(cx: &mut TestAppContext) {
    let _one = alone();
    start(cx);
    turn_on(cx);
    let phone = Handset::joined(cx);
    phone.open(cx);
    let device = phones(cx)[0].id.clone();
    with(cx, |remote, cx| remote.rename(&device, "t84svl", cx));
    assert_eq!(phones(cx)[0].name, "t84svl");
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
    let _one = alone();
    start(cx);
    turn_on(cx);
    let phone = Handset::new();
    let code = code(cx);
    during(cx, || {
        phone
            .native("join", json!({"code": code, "name": "h3n07f"}))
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
fn only_the_phone_whose_digits_were_shown_is_allowed(cx: &mut TestAppContext) {
    let _one = alone();
    start(cx);
    turn_on(cx);
    let text = code(cx);
    let asked = asks_to_join(cx, &text, "h3n07f");
    let other = if asked.digits == "000000" {
        "000001"
    } else {
        "000000"
    };
    with(cx, |remote, cx| remote.allow(other, cx));
    assert!(phones(cx).is_empty());
    let shown = door(cx).joining.unwrap().1;
    assert_eq!(shown, asked.digits);
    with(cx, |remote, cx| remote.allow(&shown, cx));
    during(cx, || asked.wait().unwrap());
    assert_eq!(phones(cx).len(), 1);
}

#[gpui_kit::test]
fn a_terminal_closed_on_the_pc_leaves_the_list_of_a_phone_that_connected_again(
    cx: &mut TestAppContext,
) {
    let _one = alone();
    start(cx);
    turn_on(cx);
    let phone = Handset::joined(cx);
    let opens = |cx: &mut TestAppContext| {
        let made = cx.update(|cx| term::shared(cx).update(cx, |t, cx| t.open(None, None, cx)));
        made.unwrap();
        for _ in 0..40 {
            step(cx);
        }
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
fn a_terminal_restarted_from_the_phone_keeps_the_size_of_the_phone(cx: &mut TestAppContext) {
    let _one = alone();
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
    let _one = alone();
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
    let _one = alone();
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
    let (window, _) = settings(again);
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
    let _one = alone();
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
        assert_eq!(refused, Err("このターミナルは閉じられました".to_owned()));
    }
    assert_eq!(terms(again, |t| t.tabs.len()), 1);
    with(again, |remote, cx| remote.turn(false, cx));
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
        with(cx, |remote, cx| remote.allow(&asked.digits, cx));
        during(cx, || asked.wait().unwrap());
        assert_eq!(key_of(&phones(cx)[0].public_key).unwrap(), keys.public);
        let guest = Self::guest(cx, &keys, &code, "a1");
        Self { guest, keys, code }
    }

    fn guest(cx: &mut TestAppContext, keys: &Keys, code: &Code, app: &str) -> Guest {
        let open = || Guest::open(keys, &code.host, code.port, &code.addresses, |_: Said| {});
        during(cx, || {
            let guest = open().unwrap();
            guest.ask(json!({"do": "hello", "app": app}), WAIT).unwrap();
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

fn lock(cx: &mut TestAppContext) {
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            malakt_core::lock::enable(&mut db.store).unwrap()
        });
        db::lock_now(cx);
    });
}

fn tool(call: &str, name: &str, args: Value) -> Value {
    json!({"do": "tool", "call": call, "name": name, "args": args,
        "bot": {"id": "k5t8wq", "name": "m2c7yd"}})
}

#[gpui_kit::test]
fn a_bot_on_the_phone_runs_a_command_once_even_if_it_asks_twice(cx: &mut TestAppContext) {
    let _one = alone();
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

#[gpui_kit::test]
fn a_stopped_command_ends(cx: &mut TestAppContext) {
    let _one = alone();
    start(cx);
    turn_on(cx);
    let bot = Bot::joined(cx);
    let args = json!({"command": "echo g7; sleep 600"});
    let answer = bot.guest.send(tool("c2", "run_shell", args)).unwrap();
    for _ in 0..40 {
        step(cx);
    }
    assert!(answer.try_recv().is_err());
    let _ = bot.guest.send(json!({"do": "stop", "call": "c2"}));
    assert_ne!(said(cx, "止まる", &answer).unwrap()["code"], 0);
}

#[gpui_kit::test]
fn locking_the_pc_ends_the_command_a_phone_started(cx: &mut TestAppContext) {
    let _one = alone();
    start(cx);
    turn_on(cx);
    let bot = Bot::joined(cx);
    let (pid, answer) = bot.starts_a_long_command(cx, "c4");
    lock(cx);
    assert_eq!(
        said(cx, "断られる", &answer),
        Err("PC がロック中です".to_owned())
    );
    until(cx, "コマンドが終わる", |_| !runs(&pid));
    let stopped = json!({"do": "stop", "call": "c4"});
    assert!(during(cx, || bot.guest.ask(stopped, WAIT)).is_ok());
}

#[gpui_kit::test]
fn a_phone_allowed_while_locked_keeps_its_command_and_can_stop_it(cx: &mut TestAppContext) {
    let _one = alone();
    start(cx);
    turn_on(cx);
    let bot = Bot::joined(cx);
    let device = phones(cx)[0].id.clone();
    with(cx, |remote, cx| remote.while_locked(&device, true, cx));
    let (pid, answer) = bot.starts_a_long_command(cx, "c5");
    lock(cx);
    for _ in 0..40 {
        step(cx);
    }
    assert!(answer.try_recv().is_err());
    assert!(runs(&pid));
    let _ = bot.guest.send(json!({"do": "stop", "call": "c5"}));
    said(cx, "止まる", &answer).unwrap();
    assert!(!runs(&pid));
}

#[gpui_kit::test]
fn a_command_goes_on_when_the_phone_connects_again_and_ends_when_its_app_starts_again(
    cx: &mut TestAppContext,
) {
    let _one = alone();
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
    let _one = alone();
    start(cx);
    turn_on(cx);
    let mut bot = Bot::joined(cx);
    let (pid, _) = bot.starts_a_long_command(cx, "c7");
    with(cx, |remote, cx| remote.turn(false, cx));
    until(cx, "コマンドが終わる", |_| !runs(&pid));
    turn_on(cx);
    bot.connects_again(cx, "a1");
    let mut ask = tool("c7", "run_shell", json!({"command": "echo n8"}));
    ask["again"] = json!(true);
    let refused = during(cx, || bot.guest.ask(ask, WAIT));
    assert_eq!(
        refused.unwrap_err().to_string(),
        "PC との接続が切れて、結果を確認できません"
    );
}

#[gpui_kit::test]
fn a_stopped_terminal_command_is_not_entered(cx: &mut TestAppContext) {
    let _one = alone();
    start(cx);
    turn_on(cx);
    let bot = Bot::joined(cx);
    let made = bot.uses(cx, "terminal", json!({"action": "open", "name": "v8kq3m"}));
    let made: Value = serde_json::from_str(made.unwrap().as_str().unwrap()).unwrap();
    let args = json!({"action": "send", "id": made["id"], "text": "echo b-$((1+2))"});
    let answer = bot.guest.send(tool("c3", "terminal", args)).unwrap();
    let _ = bot.guest.send(json!({"do": "stop", "call": "c3"}));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(said(cx, "止まる", &answer), Err("止めました".to_owned()));
    let read = json!({"action": "read", "id": made["id"], "wait": 1});
    let read = bot.uses(cx, "terminal", read).unwrap();
    assert!(!read.as_str().unwrap().contains("b-3"));
    let args = json!({"action": "send", "id": made["id"], "text": "echo h-$((2+2))", "wait": 1});
    let sent = bot.uses(cx, "terminal", args).unwrap();
    let sent = sent.as_str().unwrap();
    assert!(sent.contains("h-4"), "{sent}");
    assert!(!sent.contains("b-3"), "{sent}");
}

#[gpui_kit::test]
fn a_command_that_ended_before_the_lock_is_told_to_a_phone_that_connects_again(
    cx: &mut TestAppContext,
) {
    let _one = alone();
    start(cx);
    turn_on(cx);
    let mut bot = Bot::joined(cx);
    let args = json!({"command": "echo n8; exit 3"});
    let done = bot.calls(cx, "c8", "run_shell", args.clone()).unwrap();
    lock(cx);
    bot.connects_again(cx, "a1");
    let mut ask = tool("c8", "run_shell", args.clone());
    ask["again"] = json!(true);
    let told = during(cx, || bot.guest.ask(ask, WAIT)).unwrap();
    assert_eq!(told, done);
    assert_eq!(told["output"], "n8\n");
    assert_eq!(
        bot.calls(cx, "c9", "run_shell", args),
        Err("PC がロック中です".to_owned())
    );
}

#[gpui_kit::test]
fn a_bot_on_the_phone_opens_its_own_terminal_but_not_the_users(cx: &mut TestAppContext) {
    let _one = alone();
    start(cx);
    turn_on(cx);
    let mine = cx.update(|cx| term::shared(cx).update(cx, |terms, cx| terms.open(None, None, cx)));
    let bot = Bot::joined(cx);
    let args = json!({"action": "open", "name": "v8kq3m", "command": "echo a-$((1+2))"});
    let made = bot.uses(cx, "terminal", args).unwrap();
    let made: Value = serde_json::from_str(made.as_str().unwrap()).unwrap();
    assert!(made["screen"].as_str().unwrap().contains("a-3"));
    assert_eq!(made["name"], "v8kq3m（m2c7yd）");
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
    assert!(refused.unwrap_err().contains("ユーザーが開いた"));
    for id in [mine.unwrap(), ids[1] ^ (1 << 40)] {
        let refused = bot.uses(cx, "terminal", json!({"action": "close", "id": id}));
        assert_eq!(refused, Err("このターミナルは閉じられました".to_owned()));
    }
    let closed = bot.uses(cx, "terminal", json!({"action": "close", "id": ids[1]}));
    let closed: Value = serde_json::from_str(closed.unwrap().as_str().unwrap()).unwrap();
    assert_eq!(closed, json!({"closed": ids[1]}));
    let refused = bot.uses(cx, "create_task", json!({"title": "w4"}));
    assert_eq!(refused, Err("このツールは PC にありません".to_owned()));
}

#[gpui_kit::test]
fn another_process_window_shows_and_works_the_same_door(
    cx: &mut TestAppContext,
    child: &mut TestAppContext,
) {
    let _one = alone();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("y49h72");
    let keys = Arc::new(MemoryKeys::default());
    start_with(cx, Store::open(&path).unwrap(), keys.clone());
    let ((to_child, parent_in), (to_parent, child_in)) = malakt_mahoz::ipc::wire::pair();
    let me = cx.update(|cx| malakt_mahoz::ipc::add_child(to_child, parent_in, cx));
    child.update(|cx| malakt_mahoz::ipc::attach_parent(to_parent, child_in, me, |_| {}, cx));
    start_with(child, Store::open(&path).unwrap(), keys);
    pump(cx, child);
    with(child, |remote, cx| remote.turn(true, cx));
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
    assert_eq!(
        door(child).joining,
        Some(("r1b3ze".to_owned(), asked.digits.clone()))
    );
    with(child, |remote, cx| remote.allow(&asked.digits, cx));
    pump(cx, child);
    during(cx, || asked.wait().unwrap());
    assert_eq!(phones(cx).len(), 1);
    with(child, |remote, cx| remote.turn(false, cx));
    pump(cx, child);
    assert_eq!(door(child), Door::default());
}

fn settings(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<MainView>) {
    let (window, view) = open(cx, wide());
    open_section(cx, window, &view, CustomizeSection::Remote);
    (window, view)
}

fn asks_to_join(cx: &mut TestAppContext, text: &str, name: &str) -> malakt_mobile::link::Join {
    let keys = Keys::generate().unwrap();
    let asked = during(cx, || {
        join(Code::parse(text).unwrap(), &keys, name).unwrap()
    });
    until(cx, "PC に確認が出る", |cx| door(cx).joining.is_some());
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
fn the_settings_add_name_and_remove_a_phone(cx: &mut TestAppContext) {
    let _one = alone();
    start(cx);
    let (window, _) = settings(cx);
    assert!(!found(cx, window, "phone-state"));
    assert!(!found(cx, window, "phone-add"));

    click(cx, window, "phone-access");
    until(cx, "待ち受けが始まる", |cx| {
        !door(cx).addresses.is_empty()
    });
    let port = door(cx).port.unwrap();
    assert!(says(cx, window, "受付中"));
    assert!(says(cx, window, &format!("127.0.0.1:{port}")));
    assert!(visible(cx, window, "phone-none"));

    click(cx, window, "phone-add");
    assert!(visible(cx, window, "phone-code"));
    assert!(!found(cx, window, "phone-add"));
    let text = door(cx).code.unwrap();
    click(cx, window, "phone-code-copy");
    let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(copied, Some(text));
    click(cx, window, "phone-code-stop");
    assert!(!found(cx, window, "phone-code"));
    assert_eq!(door(cx).code, None);

    click(cx, window, "phone-add");
    let text = door(cx).code.unwrap();
    let asked = asks_to_join(cx, &text, "h3n07f");
    assert!(!found(cx, window, "phone-code"));
    assert!(says(cx, window, "h3n07f"));
    let digits = format!("{} {}", &asked.digits[..3], &asked.digits[3..]);
    assert!(says(cx, window, &digits));
    click(cx, window, "phone-allow");
    during(cx, || asked.wait().unwrap());
    assert_eq!(phones(cx).len(), 1);
    assert!(!found(cx, window, "phone-digits"));

    click(cx, window, ("phone", 0usize));
    assert!(!found(cx, window, "phone-access"));
    click(cx, window, "phone-name");
    input_and_press(cx, window, "r1b3ze", "enter");
    assert_eq!(phones(cx)[0].name, "r1b3ze");
    click(cx, window, "phone-name");
    press(cx, window, "escape");
    assert!(found(cx, window, "phone-name"));
    press(cx, window, "escape");
    assert!(found(cx, window, "phone-access"));
    assert!(says(cx, window, "r1b3ze"));

    click(cx, window, ("phone", 0usize));
    click(cx, window, ("phone-locked", 0usize));
    assert!(phones(cx)[0].while_locked);
    click(cx, window, ("phone-locked", 1usize));
    assert!(!phones(cx)[0].while_locked);
    click(cx, window, "phone-remove");
    click(cx, window, "phone-remove-no");
    assert_eq!(phones(cx).len(), 1);
    click(cx, window, "phone-remove");
    click(cx, window, "phone-remove-yes");
    assert!(phones(cx).is_empty());
    assert!(visible(cx, window, "phone-none"));

    click(cx, window, "phone-access");
    assert_eq!(door(cx), Door::default());
    assert!(!found(cx, window, "phone-state"));
}

#[gpui_kit::test]
fn a_name_left_as_it_was_does_not_undo_a_change_made_elsewhere(cx: &mut TestAppContext) {
    let _one = alone();
    start(cx);
    turn_on(cx);
    let _phone = Handset::joined(cx);
    let device = phones(cx)[0].id.clone();
    let (window, _) = settings(cx);
    click(cx, window, ("phone", 0usize));
    click(cx, window, "phone-name");
    with(cx, |remote, cx| remote.rename(&device, "t84svl", cx));
    press(cx, window, "enter");
    assert_eq!(phones(cx)[0].name, "t84svl");
    click(cx, window, "phone-name");
    input_and_press(cx, window, "r1b3ze", "enter");
    assert_eq!(phones(cx)[0].name, "r1b3ze");
}

#[gpui_kit::test]
fn a_phone_denied_in_the_settings_is_not_listed(cx: &mut TestAppContext) {
    let _one = alone();
    start(cx);
    turn_on(cx);
    let (window, _) = settings(cx);
    click(cx, window, "phone-add");
    let text = door(cx).code.unwrap();
    let asked = asks_to_join(cx, &text, "h3n07f");
    click(cx, window, "phone-deny");
    assert!(during(cx, || asked.wait().is_err()));
    assert!(visible(cx, window, "phone-none"));
    assert!(visible(cx, window, "phone-add"));
}

#[gpui_kit::test]
fn the_settings_say_when_tailscale_is_not_there(cx: &mut TestAppContext) {
    let _one = alone();
    let here = Arc::new(Mutex::new(Vec::<IpAddr>::new()));
    let seen = here.clone();
    start_on(
        cx,
        Store::open_in_memory().unwrap(),
        Arc::new(MemoryKeys::default()),
        Reach(Arc::new(move || seen.lock().unwrap().clone())),
    );
    let (window, _) = settings(cx);
    click(cx, window, "phone-access");
    until(cx, "調べ終わる", |cx| {
        let door = door(cx);
        door.on && !door.busy
    });
    assert!(says(cx, window, "Tailscale 未接続"));
    assert!(!found(cx, window, "phone-add"));
    click(cx, window, "phone-tailscale");
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://tailscale.com/download")
    );
    *here.lock().unwrap() = vec![IpAddr::from([127, 0, 0, 1])];
    click(cx, window, "phone-look");
    until(cx, "つながる", |cx| !door(cx).addresses.is_empty());
    assert!(says(cx, window, "受付中"));
    assert!(visible(cx, window, "phone-add"));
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
fn the_settings_say_in_one_line_why_the_phone_cannot_connect(cx: &mut TestAppContext) {
    let _one = alone();
    let reach = Reach(Arc::new(|| vec![IpAddr::from([127, 0, 0, 1])]));
    start_on(
        cx,
        Store::open_in_memory().unwrap(),
        Arc::new(ClosedKeys),
        reach,
    );
    let (window, _) = settings(cx);
    click(cx, window, "phone-access");
    until(cx, "理由が出る", |cx| door(cx).error.is_some());
    assert!(says(cx, window, "名前はまだ無い。"));
    assert!(visible(cx, window, "phone-error"));
    assert!(!found(cx, window, "phone-none"));
    assert!(!found(cx, window, "phone-add"));
}

#[gpui_kit::test]
fn a_locked_pc_takes_back_the_code(cx: &mut TestAppContext) {
    let _one = alone();
    start(cx);
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            malakt_core::lock::enable(&mut db.store).unwrap();
            db.unlocked = true;
        })
    });
    turn_on(cx);
    code(cx);
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.unlocked = false;
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert_eq!(door(cx).code, None);
    assert_eq!(door(cx).until, None);
}

#[gpui_kit::test]
fn the_phone_settings_stay_inside_their_round_corners(cx: &mut TestAppContext) {
    let _one = alone();
    start(cx);
    turn_on(cx);
    let (window, _) = settings(cx);
    let look = |cx: &mut TestAppContext, at: &str| {
        for choice in [Choice::Light, Choice::Dark] {
            ui(cx, window, |window, cx| {
                theme::set(choice, window, cx).unwrap()
            });
            round_corners_show_what_is_around(cx, window, &format!("{at} {choice:?}"));
        }
    };
    click(cx, window, "phone-add");
    look(cx, "QR");
    let text = door(cx).code.unwrap();
    let asked = asks_to_join(cx, &text, "h3n07f");
    look(cx, "確認");
    click(cx, window, "phone-allow");
    during(cx, || asked.wait().unwrap());
    look(cx, "一覧");
    click(cx, window, ("phone", 0usize));
    look(cx, "詳細");
    click(cx, window, "phone-remove");
    look(cx, "取り消し");
}
