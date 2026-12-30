use std::collections::HashSet;

use gpui_kit::{App, AppContext, Context, Entity, TestAppContext};
use malakt_mahoz::ipc::{self, Shared};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Default)]
struct Counter {
    count: u32,
    name: String,
    tail: String,
    items: Vec<String>,
    items_sent: Option<Value>,
    taken: u32,
}

#[derive(Serialize, Deserialize)]
enum CounterCmd {
    Add(u32),
    Rename(String),
}

impl Shared for Counter {
    type Cmd = CounterCmd;

    fn shown(&self, only: Option<&HashSet<String>>, _: &App) -> Map<String, Value> {
        let mut map = Map::new();
        let wanted = |name: &str| only.is_none_or(|only| only.contains(name));
        if wanted("count") {
            map.insert("count".into(), self.count.into());
        }
        if wanted("name") {
            map.insert("name".into(), self.name.clone().into());
        }
        map
    }

    fn take(&mut self, mut fields: Map<String, Value>, cx: &mut Context<Self>) {
        self.taken += 1;
        if let Some(count) = ipc::field(&fields, "count") {
            self.count = count;
        }
        if let Some(name) = ipc::field(&fields, "name") {
            self.name = name;
        }
        if let Some(items) = fields.remove("items") {
            self.items_sent = Some(items.clone());
            let part = items.is_object();
            if !ipc::take_list(&mut self.items, items) && part {
                ipc::ask_again("counter", cx);
            }
        }
        cx.notify();
    }

    fn lists(&self, only: Option<&HashSet<String>>, send: &mut ipc::Lists<'_>) {
        if only.is_none_or(|only| only.contains("items")) {
            send.put("items", &self.items);
        }
    }

    fn run(&mut self, cmd: CounterCmd, cx: &mut Context<Self>) {
        match cmd {
            CounterCmd::Add(n) => self.count += n,
            CounterCmd::Rename(name) => self.name = name,
        }
        cx.notify();
    }

    fn take_event(&mut self, event: Value, _: &mut Context<Self>) {
        if let Some(more) = event.as_str() {
            self.tail.push_str(more);
        }
    }
}

fn connect(a: &mut TestAppContext, b: &mut TestAppContext) -> (Entity<Counter>, Entity<Counter>) {
    let owner = a.update(|cx| {
        let owner = cx.new(|_| Counter {
            count: 1,
            name: "どこで".into(),
            ..Default::default()
        });
        ipc::share("counter", &owner, cx);
        owner
    });
    let ((to_child, parent_in), (to_parent, child_in)) = ipc::wire::pair();
    let me = a.update(|cx| ipc::add_child(to_child, parent_in, cx));
    let copy = b.update(|cx| {
        let copy = cx.new(|_| Counter::default());
        ipc::mirror("counter", &copy, cx);
        ipc::attach_parent(to_parent, child_in, me, |_| {}, cx);
        copy
    });
    a.run_until_parked();
    b.run_until_parked();
    (owner, copy)
}

#[gpui_kit::test]
fn a_mirror_gets_the_owner_state_and_its_changes(a: &mut TestAppContext, b: &mut TestAppContext) {
    let (owner, copy) = connect(a, b);
    assert_eq!(b.read(|cx| copy.read(cx).count), 1);
    assert_eq!(b.read(|cx| copy.read(cx).name.clone()), "どこで");
    a.update(|cx| {
        owner.update(cx, |c, cx| {
            c.count = 5;
            cx.notify();
        })
    });
    a.run_until_parked();
    b.run_until_parked();
    assert_eq!(b.read(|cx| copy.read(cx).count), 5);
    assert_eq!(b.read(|cx| copy.read(cx).name.clone()), "どこで");
}

#[gpui_kit::test]
fn the_same_state_is_not_sent_again(a: &mut TestAppContext, b: &mut TestAppContext) {
    let (owner, copy) = connect(a, b);
    let before = b.read(|cx| copy.read(cx).taken);
    a.update(|cx| owner.update(cx, |_, cx| cx.notify()));
    a.update(|cx| {
        owner.update(cx, |c, cx| {
            c.count += 1;
            cx.notify();
            c.count += 1;
            cx.notify();
        })
    });
    a.run_until_parked();
    b.run_until_parked();
    assert_eq!(b.read(|cx| copy.read(cx).taken), before + 1);
    assert_eq!(b.read(|cx| copy.read(cx).count), 3);
}

#[gpui_kit::test]
fn a_list_sends_only_what_changed_from_its_head(a: &mut TestAppContext, b: &mut TestAppContext) {
    let (owner, copy) = connect(a, b);
    let push = |a: &mut TestAppContext, f: fn(&mut Vec<String>)| {
        a.update(|cx| {
            owner.update(cx, |c, cx| {
                f(&mut c.items);
                cx.notify();
            })
        });
    };
    push(a, |items| items.extend(["一".into(), "二".into()]));
    a.run_until_parked();
    b.run_until_parked();
    push(a, |items| items.push("三".into()));
    a.run_until_parked();
    b.run_until_parked();
    assert_eq!(
        b.read(|cx| copy.read(cx).items_sent.clone()),
        Some(serde_json::json!({ "was": 2, "at": 2, "tail": ["三"] }))
    );
    assert_eq!(b.read(|cx| copy.read(cx).items.clone()), ["一", "二", "三"]);
    push(a, |items| {
        items[1] = "に".into();
        items.pop();
    });
    a.run_until_parked();
    b.run_until_parked();
    assert_eq!(b.read(|cx| copy.read(cx).items.clone()), ["一", "に"]);
    assert_eq!(
        b.read(|cx| copy.read(cx).items_sent.clone()),
        Some(serde_json::json!({ "was": 3, "at": 1, "tail": ["に"] }))
    );
}

#[gpui_kit::test]
fn a_list_that_does_not_fit_the_mirror_is_sent_whole_again(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    let (owner, copy) = connect(a, b);
    let push = |a: &mut TestAppContext, item: &'static str| {
        a.update(|cx| {
            owner.update(cx, |c, cx| {
                c.items.push(item.into());
                cx.notify();
            })
        });
        a.run_until_parked();
    };
    push(a, "一");
    b.run_until_parked();
    b.update(|cx| copy.update(cx, |c, _| c.items.clear()));
    push(a, "二");
    b.run_until_parked();
    a.run_until_parked();
    b.run_until_parked();
    assert_eq!(b.read(|cx| copy.read(cx).items.clone()), ["一", "二"]);
}

#[gpui_kit::test]
fn changes_made_while_the_child_reads_nothing_wait_as_one(cx: &mut TestAppContext) {
    let ((parent, from_child), (_child, from_parent)) = ipc::wire::pair();
    let owner = cx.update(|cx| {
        let owner = cx.new(|_| Counter::default());
        ipc::share("counter", &owner, cx);
        ipc::add_child(parent, from_child, cx);
        owner
    });
    cx.run_until_parked();
    for _ in 0..200 {
        cx.update(|cx| {
            owner.update(cx, |c, cx| {
                c.items.push("q7xk".into());
                cx.notify();
            })
        });
        cx.run_until_parked();
    }
    let states: Vec<_> = std::iter::from_fn(|| from_parent.0.try_recv().ok())
        .filter_map(|msg| match msg {
            ipc::Msg::State { fields, .. } => Some(fields),
            _ => None,
        })
        .collect();
    assert_eq!(states.len(), 2);
    assert_eq!(
        states[1]
            .get("items")
            .and_then(|v| v["tail"].as_array())
            .map(Vec::len),
        Some(200)
    );
}

#[gpui_kit::test]
fn marked_fields_are_sent_without_the_rest(a: &mut TestAppContext, b: &mut TestAppContext) {
    let (owner, copy) = connect(a, b);
    a.update(|cx| {
        owner.update(cx, |c, _| {
            c.name = "た時ばか".into();
            c.count = 99;
        });
        ipc::mark_fields("counter", &["name"], cx);
    });
    a.run_until_parked();
    b.run_until_parked();
    assert_eq!(b.read(|cx| copy.read(cx).name.clone()), "た時ばか");
    assert_eq!(
        b.read(|cx| copy.read(cx).count),
        1,
        "かしその当時は何という考もな"
    );
    a.update(|cx| owner.update(cx, |_, cx| cx.notify()));
    a.run_until_parked();
    b.run_until_parked();
    assert_eq!(b.read(|cx| copy.read(cx).count), 99);
}

#[gpui_kit::test]
fn a_mirror_operation_runs_on_the_owner(a: &mut TestAppContext, b: &mut TestAppContext) {
    let (owner, copy) = connect(a, b);
    b.update(|cx| {
        assert!(ipc::call("counter", &CounterCmd::Add(10), cx));
        assert!(ipc::call("counter", &CounterCmd::Rename("あと".into()), cx));
    });
    b.run_until_parked();
    a.run_until_parked();
    b.run_until_parked();
    assert_eq!(a.read(|cx| owner.read(cx).count), 11);
    assert_eq!(b.read(|cx| copy.read(cx).count), 11);
    assert_eq!(b.read(|cx| copy.read(cx).name.clone()), "あと");
}

#[gpui_kit::test]
fn events_arrive_after_the_state_they_follow(a: &mut TestAppContext, b: &mut TestAppContext) {
    let (owner, copy) = connect(a, b);
    a.update(|cx| {
        owner.update(cx, |c, cx| {
            c.count = 2;
            cx.notify();
        });
        ipc::send_event("counter", "に載".into(), cx);
        ipc::send_event("counter", "感じ".into(), cx);
    });
    a.run_until_parked();
    b.run_until_parked();
    assert_eq!(b.read(|cx| copy.read(cx).tail.clone()), "に載感じ");
    assert_eq!(b.read(|cx| copy.read(cx).count), 2);
}

#[gpui_kit::test]
fn a_mirror_made_later_gets_what_already_arrived(a: &mut TestAppContext, b: &mut TestAppContext) {
    a.update(|cx| {
        let owner = cx.new(|_| Counter {
            count: 7,
            ..Default::default()
        });
        ipc::share("thread:abc", &owner, cx);
        std::mem::forget(owner);
    });
    let ((to_child, parent_in), (to_parent, child_in)) = ipc::wire::pair();
    let me = a.update(|cx| ipc::add_child(to_child, parent_in, cx));
    let made: std::rc::Rc<std::cell::RefCell<Vec<Entity<Counter>>>> = Default::default();
    b.update(|cx| {
        ipc::make_mirrors(
            "thread:",
            {
                let made = made.clone();
                move |key, cx| {
                    let copy = cx.new(|_| Counter::default());
                    ipc::mirror(key, &copy, cx);
                    made.borrow_mut().push(copy);
                    true
                }
            },
            cx,
        );
        ipc::attach_parent(to_parent, child_in, me, |_| {}, cx);
    });
    b.run_until_parked();
    let made = made.borrow();
    assert_eq!(made.len(), 1);
    assert_eq!(b.read(|cx| made[0].read(cx).count), 7);
}

#[gpui_kit::test]
fn the_child_hears_when_the_parent_is_gone(a: &mut TestAppContext, b: &mut TestAppContext) {
    let gone = std::rc::Rc::new(std::cell::Cell::new(false));
    let ((to_child, parent_in), (to_parent, child_in)) = ipc::wire::pair();
    b.update(|cx| {
        let gone = gone.clone();
        ipc::attach_parent(to_parent, child_in, 1, move |_| gone.set(true), cx);
    });
    let ready = std::rc::Rc::new(std::cell::Cell::new(false));
    b.update(|cx| {
        let ready = ready.clone();
        ipc::when_ready(move |_| ready.set(true), cx);
    });
    a.update(|cx| ipc::add_child(to_child, parent_in, cx));
    b.run_until_parked();
    assert!(
        ready.get(),
        "は書生という人間中で一、人間中で一番獰悪な種族"
    );
    assert!(!gone.get());
    a.update(ipc::close);
    a.run_until_parked();
    b.run_until_parked();
    assert!(gone.get(), "がつかぬ何でも薄暗、た感じがあ");
}

struct Blank;

impl gpui_kit::Render for Blank {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        gpui_kit::div()
    }
}

fn blank_window(cx: &mut TestAppContext) -> gpui_kit::AnyWindowHandle {
    cx.add_window(|_, _| Blank).into()
}

fn link(a: &mut TestAppContext, b: &mut TestAppContext) -> u64 {
    let ((to_child, parent_in), (to_parent, child_in)) = ipc::wire::pair();
    let id = a.update(|cx| ipc::add_child(to_child, parent_in, cx));
    b.update(|cx| ipc::attach_parent(to_parent, child_in, id, |_| {}, cx));
    a.run_until_parked();
    b.run_until_parked();
    id
}

#[gpui_kit::test]
fn a_window_here_is_brought_forward_and_closed_by_its_ref(cx: &mut TestAppContext) {
    let first = blank_window(cx);
    let second = blank_window(cx);
    let r = cx.update(|cx| ipc::win_ref(first, cx));
    assert_eq!(r.proc, 0);
    cx.update(|cx| assert_eq!(ipc::local_window(r, cx), Some(first)));
    assert!(cx.update(|cx| ipc::window_op(r, ipc::WinOp::Activate, cx)));
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.active_window()), Some(first));
    assert!(cx.update(|cx| ipc::window_op(r, ipc::WinOp::Close, cx)));
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows()), [second]);
    assert!(!cx.update(|cx| ipc::window_op(r, ipc::WinOp::Activate, cx)));
}

#[gpui_kit::test]
fn the_parent_closes_a_window_the_child_opened(a: &mut TestAppContext, b: &mut TestAppContext) {
    let id = link(a, b);
    let window = blank_window(b);
    let r = b.update(|cx| ipc::win_ref(window, cx));
    assert_eq!(r.proc, id);
    b.update(|cx| ipc::window_opened(window, cx));
    b.run_until_parked();
    a.run_until_parked();
    b.run_until_parked();
    assert_eq!(a.update(|cx| ipc::remote_windows(cx)), [r]);
    let parent_windows = b.update(|cx| ipc::remote_windows(cx));
    assert!(parent_windows.iter().all(|w| w.proc != id));

    assert!(a.update(|cx| ipc::window_op(r, ipc::WinOp::Close, cx)));
    a.run_until_parked();
    b.run_until_parked();
    assert!(b.update(|cx| cx.windows()).is_empty());
}

#[gpui_kit::test]
fn the_child_closes_a_window_of_the_parent(a: &mut TestAppContext, b: &mut TestAppContext) {
    let main = blank_window(a);
    link(a, b);
    let child_window = blank_window(b);
    b.update(|cx| ipc::window_opened(child_window, cx));
    b.run_until_parked();
    a.run_until_parked();
    b.run_until_parked();
    let theirs = a.update(|cx| ipc::win_ref(main, cx));
    assert_eq!(b.update(|cx| ipc::remote_windows(cx)), [theirs]);
    assert!(b.update(|cx| ipc::window_op(theirs, ipc::WinOp::Close, cx)));
    b.run_until_parked();
    a.run_until_parked();
    assert!(a.update(|cx| cx.windows()).is_empty());
}

#[gpui_kit::test]
fn a_closed_window_and_a_gone_child_leave_the_list(a: &mut TestAppContext, b: &mut TestAppContext) {
    link(a, b);
    b.update(ipc::watch_windows);
    let first = blank_window(b);
    let second = blank_window(b);
    let (r1, r2) = b.update(|cx| (ipc::win_ref(first, cx), ipc::win_ref(second, cx)));
    b.update(|cx| {
        ipc::window_opened(first, cx);
        ipc::window_opened(second, cx);
    });
    b.run_until_parked();
    a.run_until_parked();
    let mut both = a.update(|cx| ipc::remote_windows(cx));
    both.sort_by_key(|w| w.window);
    assert_eq!(both, [r1, r2]);
    b.update(|cx| first.update(cx, |_, window, _| window.remove_window()))
        .unwrap();
    b.run_until_parked();
    a.run_until_parked();
    assert_eq!(a.update(|cx| ipc::remote_windows(cx)), [r2]);
    b.update(ipc::close);
    b.run_until_parked();
    a.run_until_parked();
    assert!(a.update(|cx| ipc::remote_windows(cx)).is_empty());
    assert_eq!(a.update(|cx| ipc::child_count(cx)), 0);
}

#[gpui_kit::test]
fn a_window_the_parent_opens_and_closes_reaches_the_child(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    link(a, b);
    a.update(ipc::watch_windows);
    let window = blank_window(a);
    let r = a.update(|cx| ipc::win_ref(window, cx));
    a.update(|cx| ipc::window_opened(window, cx));
    a.run_until_parked();
    b.run_until_parked();
    assert_eq!(b.update(|cx| ipc::remote_windows(cx)), [r]);
    a.update(|cx| window.update(cx, |_, window, _| window.remove_window()))
        .unwrap();
    a.run_until_parked();
    b.run_until_parked();
    assert!(b.update(|cx| ipc::remote_windows(cx)).is_empty());
}

#[gpui_kit::test]
fn the_parent_asks_one_child(a: &mut TestAppContext, b: &mut TestAppContext) {
    let id = link(a, b);
    let heard = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    b.update(|cx| {
        let heard = heard.clone();
        ipc::on_ask(move |ask, from, _| heard.borrow_mut().push((ask, from)), cx);
    });
    assert!(a.update(|cx| ipc::ask_child(id, serde_json::json!({ "focus": "h3nz8wqe" }), cx)));
    assert!(!a.update(|cx| ipc::ask_child(id + 1, serde_json::json!({}), cx)));
    a.run_until_parked();
    b.run_until_parked();
    assert_eq!(
        *heard.borrow(),
        [(serde_json::json!({ "focus": "h3nz8wqe" }), None)]
    );
}

#[derive(Default)]
struct Plain {
    count: u32,
}

impl Shared for Plain {
    type Cmd = u32;

    fn shown(&self, _: Option<&HashSet<String>>, _: &App) -> Map<String, Value> {
        let mut map = Map::new();
        map.insert("count".into(), self.count.into());
        map
    }

    fn take(&mut self, fields: Map<String, Value>, _: &mut Context<Self>) {
        if let Some(count) = ipc::field(&fields, "count") {
            self.count = count;
        }
    }

    fn run(&mut self, cmd: u32, cx: &mut Context<Self>) {
        self.count = cmd;
        cx.notify();
    }
}

#[gpui_kit::test]
fn a_mirror_without_events_keeps_its_state_when_one_arrives(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    let owner = a.update(|cx| {
        let owner = cx.new(|_| Plain { count: 4 });
        ipc::share("plain", &owner, cx);
        owner
    });
    let copy = b.update(|cx| {
        let copy = cx.new(|_| Plain::default());
        ipc::mirror("plain", &copy, cx);
        copy
    });
    link(a, b);
    assert_eq!(b.read(|cx| copy.read(cx).count), 4);
    a.update(|cx| ipc::send_event("plain", serde_json::json!("y8vt2kfm"), cx));
    a.run_until_parked();
    b.run_until_parked();
    assert_eq!(b.read(|cx| copy.read(cx).count), 4);
    a.update(|cx| owner.update(cx, |p, cx| p.run(9, cx)));
    a.run_until_parked();
    b.run_until_parked();
    assert_eq!(b.read(|cx| copy.read(cx).count), 9);
}

#[test]
fn the_running_mark_is_held_until_quitting_and_taken_again_on_resume() {
    use malakt_mahoz::mcp;
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("data.sqlite3");
    assert!(!mcp::app_running(&db));
    mcp::hold_running(&db).unwrap();
    assert!(mcp::app_running(&db));
    assert!(mcp::quitting());
    assert!(!mcp::app_running(&db));
    assert!(!mcp::quitting());
    mcp::resume().unwrap();
    assert!(mcp::app_running(&db));
    assert!(mcp::release_for_install());
    assert!(!mcp::app_running(&db));
}

#[test]
fn the_mcp_server_writes_its_process_number_and_clears_it() {
    use malakt_mahoz::mcp;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("mcp.pid");
    std::env::set_var(mcp::ENV_PID_FILE, &file);
    mcp::note_pid();
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        std::process::id().to_string()
    );
    mcp::forget_pid();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "");
}

#[gpui_kit::test]
fn fields_marked_twice_are_sent_together(a: &mut TestAppContext, b: &mut TestAppContext) {
    let (owner, copy) = connect(a, b);
    a.update(|cx| {
        owner.update(cx, |c, _| {
            c.name = "k2wd7qhs".into();
            c.count = 5;
            c.items = vec!["m4zr8ytc".into()];
        });
        ipc::mark_fields("counter", &["name"], cx);
        ipc::mark_fields("counter", &["count"], cx);
    });
    a.run_until_parked();
    b.run_until_parked();
    b.read(|cx| {
        let copy = copy.read(cx);
        assert_eq!(copy.name, "k2wd7qhs");
        assert_eq!(copy.count, 5);
        assert!(copy.items.is_empty());
    });
}

#[gpui_kit::test]
fn a_mirror_made_after_events_gets_them_after_the_state(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    let owner = a.update(|cx| {
        let owner = cx.new(|_| Counter {
            count: 3,
            ..Default::default()
        });
        ipc::share("counter", &owner, cx);
        owner
    });
    let ((to_child, parent_in), (to_parent, child_in)) = ipc::wire::pair();
    let me = a.update(|cx| ipc::add_child(to_child, parent_in, cx));
    b.update(|cx| ipc::attach_parent(to_parent, child_in, me, |_| {}, cx));
    a.run_until_parked();
    b.run_until_parked();
    a.update(|cx| {
        owner.update(cx, |c, cx| {
            c.count = 4;
            cx.notify();
        });
        ipc::send_event("counter", "p6jn3bxw".into(), cx);
    });
    a.run_until_parked();
    b.run_until_parked();
    let copy = b.update(|cx| {
        let copy = cx.new(|_| Counter::default());
        ipc::mirror("counter", &copy, cx);
        copy
    });
    b.run_until_parked();
    b.read(|cx| {
        let copy = copy.read(cx);
        assert_eq!(copy.count, 4);
        assert_eq!(copy.tail, "p6jn3bxw");
    });
}

#[gpui_kit::test]
fn settings_changed_by_another_process_reach_the_running_app(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    cx.update(|cx| malakt_mahoz::init(malakt_core::Store::open(&path).unwrap(), cx));
    cx.update(malakt_mahoz::db::watch);
    cx.run_until_parked();
    let mut outside = malakt_core::Store::open(&path).unwrap();
    outside
        .set_setting("browser.tab_beside", Some("1"))
        .unwrap();
    outside
        .set_setting("browser.download_rules", Some(r#"{"ask":true}"#))
        .unwrap();
    malakt_core::settings::ARRANGE
        .write(&mut outside, !malakt_core::settings::ARRANGE.standard)
        .unwrap();
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    cx.run_until_parked();
    cx.update(|cx| {
        assert!(malakt_mahoz::term::shared(cx).read(cx).tabs_beside);
        assert!(malakt_mahoz::downloads::shared(cx).read(cx).rules.ask);
        assert_eq!(
            malakt_mahoz::ai::shared(cx).read(cx).arrange,
            !malakt_core::settings::ARRANGE.standard
        );
    });
}
