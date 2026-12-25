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
fn halting_a_chat_ends_only_what_that_chat_waits_for(cx: &mut TestAppContext) {
    let bridge = cx.update(Bridge::open);
    cx.executor().allow_parking();
    let (hold, held) = async_channel::unbounded::<()>();
    let (start, started) = mpsc::channel();
    let waits = |chat: &'static str| {
        let (bridge, held, start) = (bridge.clone(), held.clone(), start.clone());
        std::thread::spawn(move || {
            bridge.ask(chat, async move |_| {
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
            bridge.halt("c4");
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
