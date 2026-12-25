use core::prelude::v1::test;
use std::sync::{Condvar, Mutex};
use std::time::Duration;

use gpui_kit::TestAppContext;
use malakt_ai::keys::MemoryKeys;
use malakt_ai::route::PROMPT as ROUTE_PROMPT;
use malakt_ai::talk::WaitingAct;
use malakt_core::Store;
use serde_json::json;

use super::*;

const FIRST: &str = "吾輩は猫である。";
const SECOND: &str = "名前はまだ無い。";
const REPLY: &str = "とんと見当がつかぬ。";
const WRITING: &str = "m9z4q";

type Answers = Arc<(Mutex<[VecDeque<Value>; 2]>, Condvar)>;

struct Room {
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

impl Room {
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
            whoami: Arc::new(|_| Vec::new()),
            ..AiConfig::default()
        };
        cx.update(|cx| {
            crate::init_with(Store::open_in_memory().unwrap(), config, cx);
            let root = shared(cx);
            let chat = root.read(cx).conversation.clone();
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
    let room = Room::open(cx);
    room.say(FIRST);
    room.until(cx, |s, _| s.streaming.as_deref() == Some(WRITING));
    cx.update(|cx| {
        let s = room.root.read(cx);
        assert_eq!(s.items, [Item::User(FIRST.into())]);
        assert!(s.busy && s.busy_since.is_some());
    });
    room.answer(said(REPLY));
    room.until(cx, |s, _| !s.busy && s.items.len() == 2);
    cx.update(|cx| {
        let s = room.root.read(cx);
        assert_eq!(s.items[1], Item::Assistant(REPLY.into()));
        assert_eq!((&s.streaming, s.room), (&None, None));
        assert_eq!((s.chats.len(), &s.chats[0].id), (1, &room.chat));
        assert_eq!(s.chats[0].title, FIRST);
        let store = &s.db.read(cx).store;
        let saved = chats::load(store, &room.chat).unwrap().unwrap();
        assert_eq!(saved["items"][1]["t"], REPLY);
        assert_eq!(saved["ai"], s.own_choice().unwrap().json());
    });
}

#[gpui_kit::test]
fn a_waiting_message_moves_between_the_queue_and_a_parallel_chat(cx: &mut TestAppContext) {
    let room = Room::open(cx);
    room.say(FIRST);
    room.until(cx, |s, _| s.streaming.is_some());
    let id = room.say(SECOND);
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
        assert_eq!(s.parallel[0].title, SECOND);
        let items = &s.parallel[0].session.read(cx).items;
        assert_eq!(items[..], [Item::User(SECOND.into())]);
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
    let room = Room::open(cx);
    let task = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let draft = malakt_core::TaskDraft::titled("k3vd9wqa");
            db.store.create_task(None, &draft).unwrap().id
        })
    });
    room.say(FIRST);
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
    room.answer(said(REPLY));
    room.until(cx, |s, _| !s.busy && s.items.len() == 3);
    cx.update(|cx| {
        let s = room.root.read(cx);
        let state = ToolState::Denied;
        assert!(matches!(&s.items[1], Item::Tool { state: own, .. } if *own == state));
        assert!(s.pending.is_none());
        assert!(s.db.read(cx).store.task(&task).is_ok());
    });
}

#[gpui_kit::test]
fn a_message_sent_on_the_screen_runs_in_the_room_and_stops_there(cx: &mut TestAppContext) {
    let room = Room::open(cx);
    cx.update(|cx| {
        room.root.update(cx, |s, cx| {
            assert!(s.send(FIRST, String::new(), cx));
            assert!(s.busy && s.room.is_some());
            assert_eq!(s.items, [Item::User(FIRST.into())]);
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
fn a_message_that_waited_for_a_command_is_sent_once_to_the_room(cx: &mut TestAppContext) {
    let room = Room::open(cx);
    cx.update(|cx| {
        room.root.update(cx, |s, cx| {
            (s.busy, s.own_command) = (true, true);
            assert!(s.send(FIRST, String::new(), cx));
            assert_eq!((s.queued.len(), s.room), (1, None));
            assert_eq!(s.items, [Item::User(FIRST.into())]);
            s.finish();
            cx.notify();
        })
    });
    room.until(cx, |s, _| s.streaming.is_some());
    cx.update(|cx| {
        let s = room.root.read(cx);
        assert_eq!(s.items, [Item::User(FIRST.into())]);
        assert!(s.queued.is_empty());
    });
    room.answer(said(REPLY));
    room.until(cx, |s, _| !s.busy && s.items.len() == 2);
}

#[gpui_kit::test]
fn a_message_rewritten_during_an_automatic_run_is_answered_in_the_room(cx: &mut TestAppContext) {
    let room = Room::open(cx);
    room.say(FIRST);
    room.answer(said(REPLY));
    room.until(cx, |s, _| !s.busy && s.items.len() == 2);
    cx.update(|cx| {
        room.root.update(cx, |s, cx| {
            (s.busy, s.auto) = (true, true);
            assert!(s.edit_message(0, SECOND, cx));
            assert_eq!((s.edits.len(), s.room), (1, None));
            s.finish();
            cx.notify();
        })
    });
    room.answer(said(FIRST));
    room.until(cx, |s, _| !s.busy && s.items.len() == 3);
    cx.update(|cx| {
        let s = room.root.read(cx);
        assert_eq!(s.items[0], Item::User(SECOND.into()));
        assert_eq!(s.items[2], Item::Assistant(FIRST.into()));
    });
}

fn comment_errand(room: &Room, named: bool, cx: &mut TestAppContext) {
    let queued = Queued {
        seq: 0,
        text: FIRST.into(),
        place: String::new(),
        attached: Vec::new(),
        attached_workspaces: Vec::new(),
        attached_comments: Vec::new(),
        files: Vec::new(),
        shown: None,
        phone: false,
    };
    let after = After::Comment(CommentCall {
        bot: "b7m2q".into(),
        bot_id: room.bot.clone(),
        task: "t4hz9w".into(),
        title: "k3vd9wqa".into(),
        comment: "w5t2hx8b".into(),
        named,
        workspace: None,
    });
    let bot = (room.bot.as_str(), "b7m2q");
    let root = &room.root;
    let started = root.update(cx, |s, cx| s.start_errand(&queued, bot, after, None, cx));
    assert!(started);
    room.until(cx, |s, cx| {
        s.parallel[0].session.read(cx).streaming.is_some()
    });
}

#[gpui_kit::test]
fn a_comment_is_answered_in_a_room_of_its_own_and_listed_when_it_ends(cx: &mut TestAppContext) {
    let room = Room::open(cx);
    comment_errand(&room, true, cx);
    cx.update(|cx| {
        let s = room.root.read(cx);
        let worker = s.parallel[0].session.read(cx);
        assert!(worker.room.is_some());
        assert_eq!(
            worker.items,
            [Item::Notice("「k3vd9wqa」のコメント".into())]
        );
        assert_eq!(s.answering("t4hz9w"), [(room.bot.as_str(), "b7m2q")]);
        assert!(s.chats.is_empty() && s.items.is_empty());
    });
    room.answer(said(REPLY));
    room.until(cx, |s, _| s.parallel[0].done);
    cx.update(|cx| {
        let s = room.root.read(cx);
        assert!(s.parallel[0].delivered && s.items.is_empty());
        assert_eq!(s.chats[0].title, "b7m2q: 「k3vd9wqa」のコメント");
        assert_eq!(s.chats[0].comment.as_deref(), Some("t4hz9w"));
        assert_eq!(s.chats[0].preview, REPLY);
    });
}

#[gpui_kit::test]
fn a_comment_that_was_not_for_the_bot_leaves_no_chat(cx: &mut TestAppContext) {
    let room = Room::open(cx);
    comment_errand(&room, false, cx);
    room.answer(said("NONE"));
    room.until(cx, |s, _| s.parallel.is_empty());
    cx.update(|cx| assert!(room.root.read(cx).chats.is_empty()));
}

#[gpui_kit::test]
fn an_errand_closed_while_it_runs_ends_without_a_chat(cx: &mut TestAppContext) {
    let room = Room::open(cx);
    comment_errand(&room, true, cx);
    room.root.update(cx, |s, cx| s.dismiss_parallel(0, cx));
    assert!(room.rooms.running().is_empty());
    cx.run_until_parked();
    cx.update(|cx| {
        let s = room.root.read(cx);
        assert!(s.parallel.is_empty() && s.chats.is_empty());
    });
}

#[gpui_kit::test]
fn a_bot_asked_by_a_bot_answers_in_its_own_room_and_confirms_on_the_asking_chat(
    cx: &mut TestAppContext,
) {
    let room = Room::open(cx);
    let task = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let draft = malakt_core::TaskDraft::titled("k3vd9wqa");
            db.store.create_task(None, &draft).unwrap().id
        })
    });
    room.say(FIRST);
    room.answer(used(
        "ask_bot",
        json!({"bot_id": room.bot, "message": SECOND}),
    ));
    room.until(cx, |s, cx| {
        let writes = |p: &Parallel| p.session.read(cx).streaming.is_some();
        s.parallel.first().is_some_and(writes)
    });
    cx.update(|cx| {
        let s = room.root.read(cx);
        let worker = s.parallel[0].session.read(cx);
        assert!(worker.room.is_some() && worker.asked.contains_key(&0));
        assert_eq!(worker.items, [Item::User(SECOND.into())]);
    });
    room.answer(used("delete_task", json!({"id": task})));
    room.until(cx, |s, _| s.pending.is_some());
    room.root.update(cx, |s, cx| s.answer(Decision::Deny, cx));
    room.answer(said(REPLY));
    room.answer(said(FIRST));
    room.until(cx, |s, _| !s.busy && s.items.len() == 4);
    cx.update(|cx| {
        let s = room.root.read(cx);
        assert!(matches!(&s.items[2], Item::Thread(result) if result.reply == REPLY));
        assert!(s.parallel[0].done && s.parallel[0].delivered);
        let theirs = s.parallel[0].session.read(cx).chat_id();
        assert!(s.chats.iter().any(|chat| chat.id == theirs));
        assert!(s.db.read(cx).store.task(&task).is_ok());
    });
}
