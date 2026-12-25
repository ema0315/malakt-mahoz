use core::prelude::v1::test;
use std::sync::Mutex;
use std::time::Duration;

use gpui_kit::TestAppContext;
use malakt_ai::keys::MemoryKeys;
use malakt_ai::talk::{Ask, Halt, Message, Step, Stopped, Talk};
use malakt_core::Store;
use serde_json::json;

use super::*;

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
        crate::init_with(Store::open_in_memory().unwrap(), config, cx);
        let session = shared(cx);
        let chat = session.read(cx).conversation.clone();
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
fn a_read_only_conversation_cannot_change_tasks(cx: &mut TestAppContext) {
    let (desk, chat, _) = desk(cx, Vec::new());
    for read_only in [false, true] {
        cx.update(|cx| shared(cx).update(cx, |s, _| s.read_only = read_only));
        let (desk, chat) = (desk.clone(), chat.clone());
        let runs = beside(cx, move || {
            let setup = begin(&desk, &chat, &[Turn::User("k3".into())]);
            ["create_task", "list_tasks"].map(|name| {
                let call = ToolCall {
                    id: "c1".into(),
                    name: name.into(),
                    args: json!({"title": TITLE}),
                };
                let (run, asked) = talk::Tools::permit(&*setup.uses, &call);
                matches!(permit::judge(run, asked), permit::Verdict::Run)
            })
        });
        assert_eq!(runs, [!read_only, true]);
    }
}

#[gpui_kit::test]
fn halting_a_chat_ends_only_what_that_chat_waits_for(cx: &mut TestAppContext) {
    let bridge = cx.update(Bridge::open);
    cx.executor().allow_parking();
    let (hold, held) = async_channel::unbounded::<()>();
    let (start, started) = mpsc::channel();
    let waits = |chat: &'static str| {
        let (bridge, held, start) = (bridge.clone(), held.clone(), start.clone());
        std::thread::spawn(move || {
            bridge.ask(&bridge.ticket(chat), async move |_| {
                start.send(()).map_err(|e| e.to_string())?;
                held.recv().await.map_err(|e| e.to_string())
            })
        })
    };
    let (halted, other) = (waits("c4"), waits("c5"));
    let done = beside(cx, {
        let bridge = bridge.clone();
        move || {
            started.recv().unwrap();
            started.recv().unwrap();
            bridge.halt("c4", |_| {});
            halted.join().unwrap()
        }
    });
    assert_eq!(done, Err(CLOSED.to_owned()));
    let done = beside(cx, move || {
        hold.send_blocking(()).unwrap();
        other.join().unwrap()
    });
    assert_eq!(done, Ok(()));
}

#[gpui_kit::test]
fn a_halted_answer_cannot_ask_again_but_the_next_one_can(cx: &mut TestAppContext) {
    let bridge = cx.update(Bridge::open);
    cx.executor().allow_parking();
    let done = beside(cx, move || {
        let old = bridge.ticket("c4");
        bridge.halt("c4", |_| {});
        let new = bridge.ticket("c4");
        [old, new].map(|ticket| bridge.ask(&ticket, async |_| Ok(())))
    });
    assert_eq!(done, [Err(CLOSED.to_owned()), Ok(())]);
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

#[test]
fn a_cli_tells_only_the_text_added_since_the_last_line() {
    let heard = Rc::new(RefCell::new(Vec::new()));
    let tells = heard.clone();
    let mut told = String::new();
    let tell: Box<dyn Fn(&str)> = Box::new(move |text| tells.borrow_mut().push(text.to_owned()));
    for text in ["吾輩は", TITLE, REPLY] {
        tell_added(&mut told, &tell, text);
    }
    assert_eq!(*heard.borrow(), ["吾輩は", "猫である。"]);
}

#[test]
fn a_running_job_keeps_its_state_on_the_way_to_the_shared_room() {
    for state in [JobState::Waiting, JobState::Running, JobState::Done] {
        let batch = Item::Agents(AgentBatch {
            id: "w5t2hx8b".into(),
            jobs: vec![AgentJob {
                title: TITLE.into(),
                cli: "codex".into(),
                task: "k3vd9wqa".into(),
                state,
                started: Some(1),
                ended: None,
                run: None,
            }],
        });
        assert_eq!(item_from(&live_json(&batch)), batch);
    }
}

#[test]
fn an_answer_of_an_agent_goes_to_the_row_that_asked_for_it() {
    let run = AgentRun {
        cli: "codex".into(),
        id: "w5t2hx8b".into(),
        shell: String::new(),
        dir: String::new(),
        inner: None,
    };
    let talk = |asked: &str, reply: &str| Item::AgentTalk {
        run: run.clone(),
        prompt: asked.to_owned().into(),
        reply: reply.to_owned().into(),
    };
    let mut items = [talk(TITLE, ""), talk(REPLY, "")];
    let told = answer_talk(&mut items, &run, TITLE, "m9z4q").unwrap();
    assert_eq!(item_from(&told), talk(TITLE, "m9z4q"));
    assert_eq!(items, [talk(TITLE, "m9z4q"), talk(REPLY, "")]);
}
