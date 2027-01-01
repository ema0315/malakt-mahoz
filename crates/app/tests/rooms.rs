use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use gpui_kit::{App, Entity, TestAppContext};
use malakt_ai::files::Shelf;
use malakt_ai::keys::{KeyStore, MemoryKeys};
use malakt_ai::route::PROMPT as ROUTE_PROMPT;
use malakt_ai::talk::{
    Ask, Halt, Host, Message, Rooms, Setup, Start, Step, Stopped, Talk, WaitingAct,
};
use malakt_ai::tools;
use malakt_ai::wire::Turn;
use malakt_ai::Provider;
use malakt_core::{chats, Store};
use malakt_mahoz::ai::follow::Talks;
use malakt_mahoz::ai::wired::{Bridge, Desk};
use malakt_mahoz::ai::{Decision, Item, Parallel, Session, ToolState, Waiting};
use malakt_mahoz::{ai, db, AiConfig};
use serde_json::{json, Value};

const TITLE: &str = "吾輩は猫である。";
const REPLY: &str = "名前はまだ無い。";
const ANSWER: &str = "とんと見当がつかぬ。";
const WRITING: &str = "m9z4q";

type Bodies = Arc<Mutex<Vec<Value>>>;

fn desk(cx: &mut TestAppContext, answers: Vec<Value>) -> (Desk, String, Bodies) {
    cx.executor().allow_parking();
    let keys = MemoryKeys::default();
    keys.set(Provider::Claude, "k3v8q7xk").unwrap();
    let bodies = Bodies::default();
    let (sent, answers) = (bodies.clone(), Mutex::new(VecDeque::from(answers)));
    let config = AiConfig {
        keys: Arc::new(keys),
        env: Arc::new(|_| None),
        post: Arc::new(move |_, _, body, on_text| {
            sent.lock().unwrap().push(body.clone());
            let answer = answers.lock().unwrap().pop_front().unwrap();
            on_text(answer["content"][0]["text"].as_str().unwrap_or_default());
            Ok(answer)
        }),
        get: Arc::new(|_, _| Err("m9z4q".into())),
        agents: Arc::new(|_| Some(Vec::new())),
        whoami: Arc::new(|_| Vec::new()),
        ..AiConfig::default()
    };
    cx.update(|cx| {
        malakt_mahoz::init_with(Store::open_in_memory().unwrap(), config, cx);
        let session = ai::shared(cx);
        let chat = session.read(cx).chat_id().to_owned();
        let bridge = Bridge::open(cx);
        (Desk::new(bridge, &session, cx), chat, bodies)
    })
}

fn beside<T: Send + 'static>(
    cx: &mut TestAppContext,
    work: impl FnOnce() -> T + Send + 'static,
) -> T {
    let thread = std::thread::spawn(work);
    for _ in 0..1400 {
        cx.run_until_parked();
        if thread.is_finished() {
            return thread.join().unwrap();
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("m9z4q");
}

fn begin(desk: &Desk, chat: &str, turns: &[Turn]) -> Setup {
    let start = Start {
        chat,
        bot: "",
        message: &Message::default(),
        turns,
        origin: None,
        stop: Stopped::default(),
        context: None,
    };
    desk.begin(&start).unwrap()
}

#[gpui_kit::test]
fn a_shared_talk_sends_and_uses_the_tools_of_the_app(cx: &mut TestAppContext) {
    let call = json!({"type": "tool_use", "id": "c1", "name": "create_task",
        "input": {"title": TITLE}});
    let (desk, chat, bodies) = desk(
        cx,
        vec![
            json!({"stop_reason": "tool_use", "content": [call]}),
            json!({"stop_reason": "end_turn", "content": [{"type": "text", "text": REPLY}]}),
        ],
    );
    let (done, written) = beside(cx, move || {
        let turns = vec![Turn::User("k3".into())];
        let setup = begin(&desk, &chat, &turns);
        let ask = Ask {
            model: &setup.model,
            effort: setup.effort,
            system: &setup.system,
            tools: &setup.tools,
            plugins: &setup.plugins,
            window: setup.window,
            media: setup.media,
            chat_stream: setup.chat_stream,
            show_writing: setup.show_writing,
        };
        let written = RefCell::new(String::new());
        let done = Talk::new(turns).answer(&ask, &*setup.line, &*setup.uses, &|step| {
            if let Step::Writing(text) = step {
                written.borrow_mut().push_str(&text);
            }
        });
        (done, written.into_inner())
    });
    assert_eq!(done, Ok::<(), Halt>(()));
    assert_eq!(written, REPLY);
    assert_eq!(bodies.lock().unwrap().len(), 2);
    let titles = cx.update(|cx| {
        let store = &db::shared(cx).read(cx).store;
        let all = store.tasks(malakt_core::Scope::All, &malakt_core::TaskFilter::default());
        let all = all.unwrap().into_iter();
        all.map(|task| task.title.clone()).collect::<Vec<_>>()
    });
    assert_eq!(titles, [TITLE]);
}

#[gpui_kit::test]
fn a_shared_room_answers_with_the_carried_task_and_shows_the_step(cx: &mut TestAppContext) {
    let call = json!({"type": "tool_use", "id": "c1", "name": "create_task",
        "input": {"title": TITLE}});
    let (desk, chat, bodies) = desk(
        cx,
        vec![
            json!({"stop_reason": "tool_use", "content": [call]}),
            json!({"stop_reason": "end_turn", "content": [{"type": "text", "text": REPLY}]}),
        ],
    );
    let (task, bot) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let draft = malakt_core::TaskDraft::titled("k3vd9wqa");
            let task = db.store.create_task(None, &draft).unwrap();
            (task.id, db.store.ai_bot_or_main(None).unwrap().id)
        })
    });
    let store = Arc::new(Mutex::new(Store::open_in_memory().unwrap()));
    let changes = desk.changes();
    let shelf = Shelf::new(std::env::temp_dir().join("q7xk2mvp"));
    let rooms = Rooms::new(store, shelf, Arc::new(desk.clone()));
    desk.serve(&rooms);
    let items = beside(cx, move || {
        let message = Message {
            text: "k3".into(),
            refs: vec![json!({"kind": "task", "id": task, "name": "k3vd9wqa"})],
            ..Message::default()
        };
        rooms.say(&chat, &bot, message, None).unwrap();
        while !rooms.running().is_empty() {
            std::thread::sleep(Duration::from_millis(2));
        }
        rooms.items(&chat).unwrap()
    });
    let kinds: Vec<_> = items
        .iter()
        .map(|item| item["k"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["refs", "user", "tool", "assistant"]);
    let step = tools::summary("create_task", &json!({"title": TITLE}));
    assert_eq!(
        (&items[2]["t"], &items[2]["s"]),
        (&json!(step), &json!("done"))
    );
    assert_eq!(items[3]["t"], REPLY);
    let first = bodies.lock().unwrap()[0].to_string();
    assert!(first.contains("添えたタスク「k3vd9wqa」"));
    assert!(changes.try_recv().is_ok());
}

#[gpui_kit::test]
fn a_reopened_parallel_chat_answers_and_tells_the_chat_it_was_opened_from(cx: &mut TestAppContext) {
    let answer = |text: &str| json!({"stop_reason": "end_turn", "content": [{"type": "text", "text": text}]});
    let (_, first, _) = desk(cx, vec![answer("q7xk2mvp"), answer(REPLY)]);
    let session = cx.update(|cx| ai::shared(cx));
    let settled = |cx: &mut TestAppContext, done: &dyn Fn(&ai::Session) -> bool| {
        for _ in 0..1000 {
            cx.run_until_parked();
            if cx.update(|cx| done(session.read(cx))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        panic!("m9z4q");
    };
    assert!(session.update(cx, |s, cx| s.send(TITLE, String::new(), cx)));
    settled(cx, &|s| !s.busy && s.items.len() == 2);
    let worker = session.update(cx, |s, cx| {
        s.clear(cx);
        s.thread_session(&first, cx).unwrap()
    });
    assert!(worker.update(cx, |w, cx| w.send("どこで生れたか", String::new(), cx)));
    settled(cx, &|s| s.items.len() == 1);
    cx.update(|cx| {
        let s = session.read(cx);
        let Some(ai::Item::Thread(result)) = s.items.last() else {
            panic!("{:?}", s.items);
        };
        assert_eq!((&*result.chat, &*result.reply), (&*first, REPLY));
        assert!(s.parallel[0].done && s.parallel[0].delivered);
        assert_eq!(worker.read(cx).items.len(), 4);
    });
}

type Answers = Arc<(Mutex<[VecDeque<Value>; 2]>, Condvar)>;

struct Screen {
    rooms: Rooms,
    root: Entity<Session>,
    chat: String,
    bot: String,
    answers: Answers,
}

fn said(text: &str) -> Value {
    json!({"stop_reason": "end_turn", "content": [{"type": "text", "text": text}]})
}

fn used(tool: &str, input: Value) -> Value {
    let call = json!({"type": "tool_use", "id": "c1", "name": tool, "input": input});
    json!({"stop_reason": "tool_use", "content": [call]})
}

fn message(text: &str) -> Message {
    Message {
        text: text.into(),
        ..Message::default()
    }
}

impl Screen {
    fn open(cx: &mut TestAppContext) -> Self {
        cx.executor().allow_parking();
        let keys = MemoryKeys::default();
        keys.set(Provider::Claude, "k3v8q7xk").unwrap();
        let answers = Answers::default();
        let given = answers.clone();
        let config = AiConfig {
            keys: Arc::new(keys),
            env: Arc::new(|_| None),
            post: Arc::new(move |_, _, body, on_text| {
                let prompt = json!(ROUTE_PROMPT).to_string();
                let routes = body.to_string().contains(prompt.trim_matches('"'));
                let own = usize::from(routes);
                on_text(WRITING);
                let waiting = given.0.lock().unwrap();
                let mut ready = given.1.wait_while(waiting, |a| a[own].is_empty()).unwrap();
                Ok(ready[own].pop_front().unwrap())
            }),
            get: Arc::new(|_, _| Err("m9z4q".into())),
            agents: Arc::new(|_| Some(Vec::new())),
            whoami: Arc::new(|_| Vec::new()),
            ..AiConfig::default()
        };
        cx.update(|cx| {
            malakt_mahoz::init_with(Store::open_in_memory().unwrap(), config, cx);
            db::shared(cx).update(cx, |db, _| {
                let rule = r#"{"tools":{"delete_task":"ask"}}"#;
                db.store.set_setting("ai.autonomy", Some(rule)).unwrap();
            });
            let root = ai::shared(cx);
            let chat = root.read(cx).chat_id().to_owned();
            let talks = cx.global::<Talks>().clone();
            let rooms = talks.rooms.clone();
            let bot = db::shared(cx).update(cx, |db, _| {
                talks.store.read(&mut db.store, &[&chat]).unwrap();
                db.store.ai_bot_or_main(None).unwrap().id
            });
            Self {
                rooms,
                root,
                chat,
                bot,
                answers,
            }
        })
    }

    fn say(&self, text: &str) -> u64 {
        let sent = self.rooms.say(&self.chat, &self.bot, message(text), None);
        sent.unwrap().id.unwrap()
    }

    fn answer(&self, answer: Value) {
        self.answers.0.lock().unwrap()[0].push_back(answer);
        self.answers.1.notify_all();
    }

    fn route(&self, answer: &str) {
        self.answers.0.lock().unwrap()[1].push_back(said(answer));
        self.answers.1.notify_all();
    }

    fn until(&self, cx: &mut TestAppContext, seen: impl Fn(&Session, &App) -> bool) {
        for _ in 0..1000 {
            cx.run_until_parked();
            if cx.update(|cx| seen(self.root.read(cx), cx)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        cx.update(|cx| {
            let s = self.root.read(cx);
            panic!("{:?} {} {:?}", s.items, s.busy, s.streaming)
        });
    }
}

#[gpui_kit::test]
fn an_answer_in_the_room_is_written_on_the_screen_and_listed_when_it_ends(cx: &mut TestAppContext) {
    let room = Screen::open(cx);
    room.say(TITLE);
    room.until(cx, |s, _| s.streaming.as_deref() == Some(WRITING));
    cx.update(|cx| {
        let s = room.root.read(cx);
        assert_eq!(s.items, [Item::User(TITLE.into())]);
        assert!(s.busy && s.busy_since.is_some());
    });
    room.answer(said(ANSWER));
    room.until(cx, |s, _| !s.busy && s.items.len() == 2);
    cx.update(|cx| {
        let s = room.root.read(cx);
        assert_eq!(s.items[1], Item::Assistant(ANSWER.into()));
        assert_eq!(s.streaming, None);
        assert!(room.rooms.running().is_empty());
        assert_eq!((s.chats.len(), &s.chats[0].id), (1, &room.chat));
        assert_eq!(s.chats[0].title, TITLE);
        let store = &db::shared(cx).read(cx).store;
        let saved = chats::load(store, &room.chat).unwrap().unwrap();
        assert_eq!(saved["items"][1]["t"], ANSWER);
        assert_eq!(saved["ai"], s.own_choice().unwrap().json());
    });
}

#[gpui_kit::test]
fn a_chat_left_with_only_a_message_to_sort_lights_no_bot(cx: &mut TestAppContext) {
    let room = Screen::open(cx);
    room.say(TITLE);
    room.until(cx, |s, _| s.streaming.is_some());
    room.say(REPLY);
    room.until(cx, |s, cx| s.waiting_at(1, cx) == Some(Waiting::Routing));
    room.answer(said(ANSWER));
    room.until(cx, |s, _| {
        !s.busy && s.items.contains(&Item::Assistant(ANSWER.into()))
    });
    assert!(cx.update(|cx| room.root.read(cx).working_bots(cx).is_empty()));
    room.root.update(cx, |s, cx| s.clear(cx));
    cx.run_until_parked();
    cx.update(|cx| {
        let s = room.root.read(cx);
        assert!(s.chat_running(&room.chat) && !s.chat_working(&room.chat));
        assert!(s.working_bots(cx).is_empty());
    });
    room.route("CONTINUE");
    room.until(cx, |s, _| s.chat_working(&room.chat));
    room.answer(said(ANSWER));
    room.until(cx, |s, cx| {
        !s.chat_running(&room.chat) && s.working_bots(cx).is_empty()
    });
}

#[gpui_kit::test]
fn a_waiting_message_moves_between_the_queue_and_a_parallel_chat(cx: &mut TestAppContext) {
    let room = Screen::open(cx);
    room.say(TITLE);
    room.until(cx, |s, _| s.streaming.is_some());
    let id = room.say(REPLY);
    room.until(cx, |s, cx| s.waiting_at(1, cx) == Some(Waiting::Routing));
    room.route("CONTINUE");
    room.until(cx, |s, cx| s.waiting_at(1, cx) == Some(Waiting::Queued(0)));
    room.rooms
        .waiting(&room.chat, id, WaitingAct::Parallel)
        .unwrap();
    room.until(cx, |s, cx| {
        let written = |p: &Parallel| p.session.read(cx).streaming.is_some();
        s.queued.is_empty() && s.parallel.first().is_some_and(written)
    });
    cx.update(|cx| {
        let s = room.root.read(cx);
        let waits = s.waiting_at(1, cx);
        assert!(matches!(
            waits,
            Some(Waiting::Parallel {
                movable: true,
                done: false,
                ..
            })
        ));
        assert_eq!(s.parallel[0].title, REPLY);
        let items = &s.parallel[0].session.read(cx).items;
        assert_eq!(items[..], [Item::User(REPLY.into())]);
    });
    room.rooms
        .waiting(&room.chat, id, WaitingAct::Back)
        .unwrap();
    room.until(cx, |s, cx| {
        s.parallel.is_empty() && s.waiting_at(1, cx) == Some(Waiting::Queued(0))
    });
    room.rooms.stop(&room.chat);
}

#[gpui_kit::test]
fn an_answer_to_the_confirmation_on_the_screen_reaches_the_room(cx: &mut TestAppContext) {
    let room = Screen::open(cx);
    let task = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let draft = malakt_core::TaskDraft::titled("k3vd9wqa");
            db.store.create_task(None, &draft).unwrap().id
        })
    });
    room.say(TITLE);
    room.answer(used("delete_task", json!({"id": task})));
    room.until(cx, |s, _| s.pending.is_some());
    cx.update(|cx| {
        room.root.update(cx, |s, cx| {
            let pending = s.pending.as_ref().unwrap();
            assert_eq!(pending.tool, "delete_task");
            assert!(pending.waited() && !pending.from_parallel);
            s.answer(Decision::Deny, cx);
        });
    });
    room.answer(said(ANSWER));
    room.until(cx, |s, _| !s.busy && s.items.len() == 3);
    cx.update(|cx| {
        let s = room.root.read(cx);
        let state = ToolState::Denied;
        assert!(matches!(&s.items[1], Item::Tool { state: own, .. } if *own == state));
        assert!(s.pending.is_none());
        assert!(db::shared(cx).read(cx).store.task(&task).is_ok());
    });
}

#[gpui_kit::test]
fn a_message_sent_on_the_screen_runs_in_the_room_and_stops_there(cx: &mut TestAppContext) {
    let room = Screen::open(cx);
    cx.update(|cx| {
        room.root.update(cx, |s, cx| {
            assert!(s.send(TITLE, String::new(), cx));
            assert!(s.busy);
            assert_eq!(s.items, [Item::User(TITLE.into())]);
        })
    });
    room.until(cx, |s, _| s.streaming.is_some());
    assert_eq!(room.rooms.running(), std::slice::from_ref(&room.chat));
    cx.update(|cx| room.root.update(cx, |s, cx| s.stop(cx)));
    room.until(cx, |s, _| {
        let stopped = |text: &str| text.starts_with("中止しました");
        !s.busy && matches!(s.items.last(), Some(Item::Notice(text)) if stopped(text))
    });
}

#[gpui_kit::test]
fn a_bot_asked_by_a_bot_answers_in_its_own_room_and_confirms_on_the_asking_chat(
    cx: &mut TestAppContext,
) {
    let room = Screen::open(cx);
    let (task, helper) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let draft = malakt_core::TaskDraft::titled("k3vd9wqa");
            let task = db.store.create_task(None, &draft).unwrap().id;
            (task, db.store.create_ai_bot("t7xq3hvk", "").unwrap().id)
        })
    });
    room.say(TITLE);
    room.answer(used("ask_bot", json!({"bot_id": helper, "message": REPLY})));
    room.until(cx, |s, cx| {
        let writes = |p: &Parallel| p.session.read(cx).streaming.is_some();
        s.parallel.first().is_some_and(writes)
    });
    cx.update(|cx| {
        let s = room.root.read(cx);
        let worker = s.parallel[0].session.read(cx);
        assert!(worker.asked.contains_key(&0));
        assert_eq!(worker.items, [Item::User(REPLY.into())]);
    });
    room.answer(used("delete_task", json!({"id": task})));
    room.until(cx, |s, _| s.pending.is_some());
    room.root.update(cx, |s, cx| s.answer(Decision::Deny, cx));
    room.answer(said(ANSWER));
    room.answer(said(TITLE));
    room.until(cx, |s, _| !s.busy && s.items.len() == 4);
    cx.update(|cx| {
        let s = room.root.read(cx);
        assert!(matches!(&s.items[2], Item::Thread(result) if result.reply == ANSWER));
        assert!(s.parallel[0].done && s.parallel[0].delivered);
        let theirs = s.parallel[0].session.read(cx).chat_id();
        assert!(s.chats.iter().any(|chat| chat.id == theirs));
        assert!(db::shared(cx).read(cx).store.task(&task).is_ok());
    });
}

type Lines = Arc<(Mutex<Vec<(&'static str, Value)>>, Condvar)>;

const ASK_B: &str = "どこで生れたか";
const ASK_B_AGAIN: &str = "ニャーニャー泣いていた";

fn two_chats(cx: &mut TestAppContext) -> (Entity<Session>, Rooms, Lines, Bodies) {
    cx.executor().allow_parking();
    let keys = MemoryKeys::default();
    keys.set(Provider::Claude, "k3v8q7xk").unwrap();
    let lines = Lines::default();
    let bodies = Bodies::default();
    let (given, sent) = (lines.clone(), bodies.clone());
    let config = AiConfig {
        keys: Arc::new(keys),
        env: Arc::new(|_| None),
        post: Arc::new(move |_, _, body, on_text| {
            let text = body.to_string();
            sent.lock().unwrap().push(body.clone());
            on_text(WRITING);
            let (queue, ready) = &*given;
            let mut queue = queue.lock().unwrap();
            loop {
                if let Some(at) = queue.iter().position(|(who, _)| text.contains(who)) {
                    return Ok(queue.remove(at).1);
                }
                queue = ready.wait(queue).unwrap();
            }
        }),
        get: Arc::new(|_, _| Err("m9z4q".into())),
        agents: Arc::new(|_| Some(Vec::new())),
        whoami: Arc::new(|_| Vec::new()),
        ..AiConfig::default()
    };
    cx.update(|cx| {
        malakt_mahoz::init_with(Store::open_in_memory().unwrap(), config, cx);
        let root = ai::shared(cx);
        let talks = cx.global::<Talks>().clone();
        let chat = root.read(cx).chat_id().to_owned();
        db::shared(cx).update(cx, |db, _| {
            talks.store.read(&mut db.store, &[&chat]).unwrap();
        });
        (root, talks.rooms.clone(), lines, bodies)
    })
}

fn reply(lines: &Lines, who: &'static str, answer: Value) {
    lines.0.lock().unwrap().push((who, answer));
    lines.1.notify_all();
}

fn settle(cx: &mut TestAppContext, root: &Entity<Session>, seen: impl Fn(&Session) -> bool) {
    for _ in 0..1000 {
        cx.run_until_parked();
        if cx.update(|cx| seen(root.read(cx))) {
            return;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    cx.update(|cx| {
        let s = root.read(cx);
        panic!("{:?} {} {:?}", s.items, s.busy, s.streaming)
    });
}

fn asked_by_the_user(rooms: &Rooms, chat: &str) -> Vec<String> {
    let items = rooms.items(chat).unwrap();
    items
        .iter()
        .filter(|item| item["k"].as_str() == Some("user"))
        .map(|item| item["t"].as_str().unwrap().to_owned())
        .collect()
}

#[gpui_kit::test]
fn a_reply_in_one_room_arrives_while_the_other_room_is_asked_and_stopped(cx: &mut TestAppContext) {
    let (root, rooms, lines, bodies) = two_chats(cx);
    let first = cx.update(|cx| root.read(cx).chat_id().to_owned());
    assert!(root.update(cx, |s, cx| s.send(TITLE, String::new(), cx)));
    settle(cx, &root, |s| s.streaming.is_some());
    root.update(cx, |s, cx| s.clear(cx));
    let second = cx.update(|cx| root.read(cx).chat_id().to_owned());
    assert_ne!(first, second);
    assert!(root.update(cx, |s, cx| s.send(ASK_B, String::new(), cx)));
    settle(cx, &root, |s| s.streaming.is_some());
    reply(&lines, ASK_B, said(REPLY));
    settle(cx, &root, |s| !s.busy && s.items.len() == 2);
    cx.update(|cx| {
        let s = root.read(cx);
        assert_eq!(
            s.items,
            [Item::User(ASK_B.into()), Item::Assistant(REPLY.into())]
        );
    });
    assert_eq!(rooms.running(), std::slice::from_ref(&first));
    assert_eq!(asked_by_the_user(&rooms, &first), [TITLE]);
    assert!(rooms
        .items(&first)
        .unwrap()
        .iter()
        .all(|item| item["k"].as_str() != Some("assistant")));
    assert!(root.update(cx, |s, cx| s.send(ASK_B_AGAIN, String::new(), cx)));
    settle(cx, &root, |s| s.streaming.is_some());
    rooms.stop(&first);
    reply(&lines, ASK_B, said(ANSWER));
    settle(cx, &root, |s| !s.busy && s.items.len() == 4);
    cx.update(|cx| {
        let s = root.read(cx);
        assert_eq!(
            s.items,
            [
                Item::User(ASK_B.into()),
                Item::Assistant(REPLY.into()),
                Item::User(ASK_B_AGAIN.into()),
                Item::Assistant(ANSWER.into()),
            ]
        );
    });
    settle(cx, &root, |_| rooms.running().is_empty());
    assert_eq!(asked_by_the_user(&rooms, &first), [TITLE]);
    reply(&lines, TITLE, said(REPLY));
    for body in bodies.lock().unwrap().iter() {
        let text = body.to_string();
        assert!(!text.contains(TITLE) || !text.contains(ASK_B));
    }
}

#[gpui_kit::test]
fn a_deleted_room_stays_out_of_the_list_while_the_other_room_finishes(cx: &mut TestAppContext) {
    let (root, rooms, lines, _) = two_chats(cx);
    let first = cx.update(|cx| root.read(cx).chat_id().to_owned());
    assert!(root.update(cx, |s, cx| s.send(TITLE, String::new(), cx)));
    settle(cx, &root, |s| s.streaming.is_some());
    root.update(cx, |s, cx| s.clear(cx));
    assert!(root.update(cx, |s, cx| s.send(ASK_B, String::new(), cx)));
    settle(cx, &root, |s| s.streaming.is_some());
    reply(&lines, ASK_B, said(REPLY));
    settle(cx, &root, |s| !s.busy && s.items.len() == 2);
    assert_eq!(rooms.running(), std::slice::from_ref(&first));
    root.update(cx, |s, cx| s.delete_chat(&first, cx));
    cx.update(|cx| {
        let s = root.read(cx);
        assert!(s.chats.iter().all(|chat| chat.id != first));
    });
    assert!(rooms.running().is_empty());
    assert!(root.update(cx, |s, cx| s.send(ASK_B_AGAIN, String::new(), cx)));
    settle(cx, &root, |s| s.streaming.is_some());
    reply(&lines, ASK_B_AGAIN, said(ANSWER));
    settle(cx, &root, |s| !s.busy && s.items.len() == 4);
    reply(&lines, TITLE, said(REPLY));
    for _ in 0..20 {
        cx.run_until_parked();
    }
    cx.update(|cx| {
        let s = root.read(cx);
        assert!(s.chats.iter().all(|chat| chat.id != first));
        assert_eq!(
            s.items,
            [
                Item::User(ASK_B.into()),
                Item::Assistant(REPLY.into()),
                Item::User(ASK_B_AGAIN.into()),
                Item::Assistant(ANSWER.into()),
            ]
        );
    });
    assert!(rooms.running().is_empty());
}

#[gpui_kit::test]
fn deleting_the_open_chat_clears_the_reply_being_written(cx: &mut TestAppContext) {
    let room = Screen::open(cx);
    assert!(room
        .root
        .update(cx, |s, cx| s.send(TITLE, String::new(), cx)));
    room.until(cx, |s, _| s.streaming.is_some());
    room.root.update(cx, |s, cx| s.delete_chat(&room.chat, cx));
    assert_empty_chat(&room, cx);
}

#[gpui_kit::test]
fn deleting_the_open_chat_clears_the_confirmation(cx: &mut TestAppContext) {
    let room = Screen::open(cx);
    let task = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let draft = malakt_core::TaskDraft::titled("k3vd9wqa");
            db.store.create_task(None, &draft).unwrap().id
        })
    });
    assert!(room
        .root
        .update(cx, |s, cx| s.send(TITLE, String::new(), cx)));
    room.answer(used("delete_task", json!({"id": task})));
    room.until(cx, |s, _| s.pending.is_some());
    room.root.update(cx, |s, cx| s.delete_chat(&room.chat, cx));
    assert_empty_chat(&room, cx);
    cx.update(|cx| assert!(db::shared(cx).read(cx).store.task(&task).is_ok()));
}

fn assert_empty_chat(room: &Screen, cx: &mut TestAppContext) {
    cx.run_until_parked();
    assert!(room.rooms.running().is_empty());
    cx.update(|cx| {
        let s = room.root.read(cx);
        assert_ne!(s.chat_id(), room.chat);
        assert!(!s.busy);
        assert!(s.items.is_empty());
        assert_eq!(s.streaming, None);
        assert!(s.pending.is_none());
        assert!(s.chats.iter().all(|chat| chat.id != room.chat));
    });
}

#[gpui_kit::test]
fn a_chat_about_a_task_is_told_the_title_the_task_has_when_sent(cx: &mut TestAppContext) {
    let (root, _, lines, bodies) = two_chats(cx);
    let old = "q7xk2mvp";
    let new = "w8cz3kfe";
    let task = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let draft = malakt_core::TaskDraft::titled(old);
            db.store.create_task(None, &draft).unwrap().id
        })
    });
    root.update(cx, |s, cx| s.chat_about_task(&task, old.into(), cx));
    assert!(root.update(cx, |s, cx| s.send(TITLE, String::new(), cx)));
    reply(&lines, TITLE, said(REPLY));
    settle(cx, &root, |s| !s.busy && s.items.len() == 3);
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let draft = malakt_core::TaskDraft::titled(new);
            db.store.update_task(&task, &draft).unwrap();
        })
    });
    assert!(root.update(cx, |s, cx| s.send(ASK_B, String::new(), cx)));
    reply(&lines, ASK_B, said(ANSWER));
    settle(cx, &root, |s| !s.busy && s.items.len() == 5);
    let sent = bodies.lock().unwrap();
    assert!(!sent[0].to_string().contains(new));
    assert!(sent.last().unwrap().to_string().contains(new));
}

#[gpui_kit::test]
fn a_task_a_chat_is_about_deleted_while_its_reply_is_written_keeps_the_reply_and_the_chat(
    cx: &mut TestAppContext,
) {
    let (root, rooms, lines, bodies) = two_chats(cx);
    let old = "q7xk2mvp";
    let task = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let draft = malakt_core::TaskDraft::titled(old);
            db.store.create_task(None, &draft).unwrap().id
        })
    });
    root.update(cx, |s, cx| s.chat_about_task(&task, old.into(), cx));
    let chat = cx.update(|cx| root.read(cx).chat_id().to_owned());
    assert!(root.update(cx, |s, cx| s.send(TITLE, String::new(), cx)));
    settle(cx, &root, |s| s.streaming.is_some());
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| db.store.delete_task(&task).unwrap());
    });
    reply(&lines, TITLE, said(REPLY));
    settle(cx, &root, |s| !s.busy && s.items.len() == 3);
    cx.update(|cx| {
        let s = root.read(cx);
        assert_eq!(
            s.items[1..],
            [Item::User(TITLE.into()), Item::Assistant(REPLY.into())]
        );
        assert!(s.chats.iter().any(|c| c.id == chat));
    });
    assert!(rooms.running().is_empty());
    assert_eq!(asked_by_the_user(&rooms, &chat), [TITLE]);
    assert!(root.update(cx, |s, cx| s.send(ASK_B, String::new(), cx)));
    settle(cx, &root, |s| s.streaming.is_some());
    reply(&lines, ASK_B, said(ANSWER));
    settle(cx, &root, |s| !s.busy && s.items.len() == 5);
    cx.update(|cx| {
        let s = root.read(cx);
        assert_eq!(s.items[4], Item::Assistant(ANSWER.into()));
        assert_eq!(s.chat_id(), chat);
    });
    let sent = bodies.lock().unwrap();
    assert!(sent.last().unwrap().to_string().contains(ASK_B));
}
