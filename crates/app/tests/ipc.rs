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
        if wanted("items") {
            map.insert("items".into(), self.items.clone().into());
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
            ipc::take_list(&mut self.items, items);
        }
        cx.notify();
    }

    fn lists() -> &'static [&'static str] {
        &["items"]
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
            name: "て平和".into(),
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
    assert_eq!(b.read(|cx| copy.read(cx).name.clone()), "て平和");
    a.update(|cx| {
        owner.update(cx, |c, cx| {
            c.count = 5;
            cx.notify();
        })
    });
    a.run_until_parked();
    b.run_until_parked();
    assert_eq!(b.read(|cx| copy.read(cx).count), 5);
    assert_eq!(b.read(|cx| copy.read(cx).name.clone()), "て平和");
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
        Some(serde_json::json!({ "at": 2, "tail": ["三"] }))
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
        Some(serde_json::json!({ "at": 1, "tail": ["に"] }))
    );
}

#[gpui_kit::test]
fn marked_fields_are_sent_without_the_rest(a: &mut TestAppContext, b: &mut TestAppContext) {
    let (owner, copy) = connect(a, b);
    a.update(|cx| {
        owner.update(cx, |c, _| {
            c.name = "によるも".into();
            c.count = 99;
        });
        ipc::mark_fields("counter", &["name"], cx);
    });
    a.run_until_parked();
    b.run_until_parked();
    assert_eq!(b.read(|cx| copy.read(cx).name.clone()), "によるも");
    assert_eq!(
        b.read(|cx| copy.read(cx).count),
        1,
        "反する一切の憲法法令及び詔勅"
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
        ipc::send_event("counter", "を通".into(), cx);
        ipc::send_event("counter", "るも".into(), cx);
    });
    a.run_until_parked();
    b.run_until_parked();
    assert_eq!(b.read(|cx| copy.read(cx).tail.clone()), "を通るも");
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
        "であつてその権威は国民、の子孫のために諸国民と"
    );
    assert!(!gone.get());
    a.update(ipc::close);
    a.run_until_parked();
    b.run_until_parked();
    assert!(gone.get(), "ものであつてその権、全土にわた");
}
