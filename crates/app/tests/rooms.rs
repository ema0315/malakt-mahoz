use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui_kit::TestAppContext;
use malakt_ai::files::Shelf;
use malakt_ai::keys::{KeyStore, MemoryKeys};
use malakt_ai::talk::{Ask, Halt, Host, Message, Rooms, Setup, Start, Step, Stopped, Talk};
use malakt_ai::tools;
use malakt_ai::wire::Turn;
use malakt_ai::Provider;
use malakt_core::Store;
use malakt_mahoz::ai::wired::{Bridge, Desk};
use malakt_mahoz::{ai, db, AiConfig};
use serde_json::{json, Value};

const TITLE: &str = "吾輩は猫である。";
const REPLY: &str = "名前はまだ無い。";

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
