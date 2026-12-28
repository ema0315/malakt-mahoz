use std::cell::Cell;
use std::collections::VecDeque;

use malakt_core::artifact::{Kind, Patch};
use malakt_core::Store;
use serde_json::json;

use super::*;
use crate::compact::{turns_tokens, TOO_LONG};
use crate::provider::{Effort, Endpoint};
use crate::talk::{ChatStream, Halt};
use crate::wire::{Media, ToolCall};

const TEXT: &str = "吾輩は猫である。";
const OVERFLOW: &str = "maximum context length exceeded";
const INDEXED: &str = "話題ごとの見出しと番号だけにしました";

#[derive(Default)]
struct Mock {
    answers: RefCell<VecDeque<Result<Value, String>>>,
    bodies: RefCell<Vec<String>>,
    store: Option<Store>,
    plan: bool,
    stops: Cell<bool>,
    agent: bool,
}

impl Mock {
    fn new(answers: Vec<Result<Value, String>>) -> Self {
        Self {
            answers: RefCell::new(answers.into()),
            ..Self::default()
        }
    }
}

impl Line for Mock {
    fn endpoint(&self) -> Result<Endpoint, String> {
        Ok(Endpoint {
            wire: match self.agent {
                true => Wire::Cursor,
                false => Wire::Chat,
            },
            url: "https://q7xk2mvp.example".into(),
            headers: Vec::new(),
            fallbacks: false,
            prefix_ttl: None,
            plan: self.plan,
            speed: Default::default(),
        })
    }

    fn send(&self, _: &Endpoint, body: &Value, _: &dyn Fn(&str)) -> Result<Value, String> {
        self.bodies.borrow_mut().push(body.to_string());
        self.answers.borrow_mut().pop_front().unwrap()
    }

    fn fresh_artifacts(&self, turns: &[Turn]) -> Option<String> {
        crate::fresh::note(self.store.as_ref()?, turns)
    }

    fn stopped(&self) -> bool {
        self.stops.get() && !self.bodies.borrow().is_empty()
    }
}

fn ask(model: &str, window: Option<u64>) -> Ask<'_> {
    Ask {
        model,
        effort: Effort::Default,
        system: "",
        tools: &[],
        plugins: &[],
        window,
        media: Media::None,
        chat_stream: ChatStream::Off,
        show_writing: false,
    }
}

fn said() -> Result<Value, String> {
    Ok(json!({"choices": [{"finish_reason": "stop", "message": {"content": TEXT}}]}))
}

fn overflow() -> Result<Value, String> {
    Err(OVERFLOW.into())
}

fn assistant(text: String) -> Turn {
    Turn::Assistant {
        text,
        calls: Vec::new(),
        raw: None,
    }
}

fn long_chat() -> Vec<Turn> {
    let mut turns = Vec::new();
    for _ in 0..20 {
        turns.push(Turn::User("猫".repeat(96)));
        turns.push(assistant("猫".repeat(96)));
    }
    turns.push(Turn::User("k3vn8rtc".into()));
    turns
}

#[test]
fn a_chat_is_sent_whole_until_it_passes_the_room() {
    let turns = long_chat();
    let size = turns_tokens(&turns);
    let window = (size * 100).div_ceil(80);
    assert_eq!(compact::room(window, 0), size);
    for (window, indexed) in [(window, false), (window - 2, true)] {
        let mock = Mock::new(vec![said()]);
        let mut talk = Talk::new(turns.clone());
        let ask = ask("h4s9wz1c", Some(window));
        talk.round(&ask, &mock, &|_| {}).unwrap();
        let body = &mock.bodies.borrow()[0];
        assert_eq!(body.contains(INDEXED), indexed);
        assert!(body.contains("k3vn8rtc"));
        assert_eq!(talk.turns[..turns.len()], turns);
    }
}

#[test]
fn the_window_of_a_known_model_depends_on_the_plan() {
    let turns = vec![
        Turn::User("k3vn8rtc".into()),
        assistant("猫".repeat(250_000)),
        assistant(TEXT.into()),
    ];
    for (plan, cut) in [(false, false), (true, true)] {
        let mock = Mock {
            plan,
            ..Mock::new(vec![said()])
        };
        let mut talk = Talk::new(turns.clone());
        talk.round(&ask("gpt-5.5", None), &mock, &|_| {}).unwrap();
        assert_eq!(mock.bodies.borrow()[0].contains(INDEXED), cut);
    }
}

#[test]
fn a_chat_the_model_refuses_is_shortened_four_times_and_then_given_up() {
    for (model, refusals, done) in [
        ("n6d2yk8f", 4, None),
        ("t1r7bq5j", 5, Some(Halt::Failed(TOO_LONG.into()))),
    ] {
        let mut answers = vec![overflow(); refusals];
        if done.is_none() {
            answers.push(said());
        }
        let mock = Mock::new(answers);
        let mut talk = Talk::new(long_chat());
        let ask = ask(model, Some(5_100));
        assert_eq!(talk.round(&ask, &mock, &|_| {}).err(), done);
        let bodies = mock.bodies.borrow();
        assert_eq!(bodies.len(), 5);
        assert!(!bodies[0].contains(INDEXED));
        assert!(bodies[4].contains(INDEXED) && bodies[4].len() < bodies[0].len());
    }
}

#[test]
fn a_stopped_chat_is_not_shortened_and_sent_again() {
    let mock = Mock::new(vec![overflow()]);
    mock.stops.set(true);
    let mut talk = Talk::new(long_chat());
    let done = talk.round(&ask("c8m3xv0g", None), &mock, &|_| {});
    assert_eq!(done, Err(Halt::Stopped));
    assert_eq!(compact::learned_budget("c8m3xv0g"), None);
}

#[test]
fn a_squeezed_chat_sends_only_the_index_of_what_came_before() {
    let mut turns = long_chat();
    turns[1] = assistant("w5t2hx8b".into());
    let mock = Mock::new(vec![said()]);
    let mut talk = Talk::new(turns);
    let done = talk.use_pool(COMPACT, &json!({})).unwrap();
    assert!(done.contains("40 件"));
    talk.round(&ask("j2f6pn9s", None), &mock, &|_| {}).unwrap();
    let body = &mock.bodies.borrow()[0];
    assert!(body.contains(INDEXED) && body.contains("k3vn8rtc"));
    assert!(!body.contains("w5t2hx8b"));
}

#[test]
fn the_size_of_what_was_sent_is_told_when_the_service_does_not_say() {
    let mock = Mock::new(vec![said()]);
    let mut talk = Talk::new(long_chat());
    let size = turns_tokens(&talk.turns);
    let told = RefCell::new(None);
    talk.round(&ask("e5z8ga4t", None), &mock, &|step| {
        if let Step::Context { used, parts } = step {
            *told.borrow_mut() = Some((used, parts.iter().sum::<u64>()));
        }
    })
    .unwrap();
    assert_eq!(told.into_inner(), Some((size, size)));
}

#[test]
fn an_artifact_the_user_rewrote_is_told_before_sending() {
    let mut store = Store::open_in_memory().unwrap();
    let page = store
        .create_artifact(None, "q7xk2mvp", Kind::Markdown, TEXT)
        .unwrap();
    let args = json!({"id": page.id});
    let output = crate::tools::execute(&mut store, None, "get_artifact", &args).unwrap();
    let patch = Patch {
        body: Some("名前はまだ無い。".into()),
        ..Default::default()
    };
    store.update_artifact(&page.id, &patch).unwrap();
    let mut mock = Mock::new(vec![said(), said()]);
    mock.store = Some(store);
    let mut talk = Talk::new(vec![
        Turn::User("m9z4q".into()),
        Turn::Assistant {
            text: String::new(),
            calls: vec![ToolCall {
                id: "c1".into(),
                name: "get_artifact".into(),
                args,
            }],
            raw: None,
        },
        Turn::Tool {
            id: "c1".into(),
            name: "get_artifact".into(),
            output,
            is_error: false,
        },
    ]);
    let ask = ask("u3k7dc2w", None);
    talk.round(&ask, &mock, &|_| {}).unwrap();
    assert!(mock.bodies.borrow()[0].contains("名前はまだ無い。"));
    assert!(matches!(&talk.turns[3], Turn::User(note) if note.starts_with(crate::fresh::HEAD)));
    talk.turns.push(Turn::User("k3vn8rtc".into()));
    talk.round(&ask, &mock, &|_| {}).unwrap();
    assert_eq!(talk.turns[5], Turn::User("k3vn8rtc".into()));
}

#[test]
fn an_agent_is_sent_the_tools_of_done_requests_again() {
    let call = ToolCall {
        id: "c1".into(),
        name: "list_tasks".into(),
        args: json!({}),
    };
    let worker = crate::toolbox::offered(crate::tools::definitions());
    let talker = crate::toolbox::talking(&worker, crate::tools::definitions()).unwrap();
    let asked = |turns: &[Turn], wire: Wire, tools: &[crate::wire::ToolDef]| {
        let line = Mock {
            agent: wire == Wire::Cursor,
            ..Mock::new(vec![match wire {
                Wire::Cursor => Ok(json!({ "result": TEXT })),
                _ => said(),
            }])
        };
        let ask = Ask {
            tools,
            ..ask("q7xk2mvp", None)
        };
        Talk::new(turns.to_vec())
            .round(&ask, &line, &|_| {})
            .unwrap();
        line.bodies.take().remove(0)
    };
    let turns = [
        Turn::User("吾輩は猫である".into()),
        Turn::Assistant {
            text: String::new(),
            calls: vec![call],
            raw: None,
        },
        Turn::Tool {
            id: "c1".into(),
            name: "list_tasks".into(),
            output: "zr4n8wdc".into(),
            is_error: false,
        },
        Turn::Assistant {
            text: TEXT.into(),
            calls: Vec::new(),
            raw: None,
        },
        Turn::User("名前はまだ無い".into()),
    ];
    assert!(asked(&turns, Wire::Cursor, &worker).contains("zr4n8wdc"));
    assert!(!asked(&turns, Wire::Chat, &talker).contains("zr4n8wdc"));
}
