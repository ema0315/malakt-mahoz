use malakt_words::say;
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashSet;

use serde_json::{json, Value};

use crate::api::ToolDef;
use crate::files::FilePart;
use crate::local::{lacking, Lack};
use crate::provider::{Effort, Endpoint, Wire};
use crate::usage::{self, Tokens};
use crate::wire::{self, Media, Reply, Request, ToolCall, Turn};
use crate::{compact, reply, toolbox};

mod behind;
mod fitting;
mod rooms;
mod seeing;
#[cfg(feature = "desktop")]
mod service;
mod using;
mod work;

pub use behind::{ended_report, HEARD_GRACE, STILL_RUNNING};
pub use fitting::COMPACT;
pub use rooms::{
    AskedBy, Asks, Branch, ChatState, Coordinator, Decision, Errand, Host, Keep, Look, Message,
    Pending, Read, Rooms, Row, RowStep, RowWait, Scene, ScreenStore, Sent, SentAs, Setup, Start,
    StepState, Stopped, WaitState, WaitingAct, Waits, WeakRooms,
};
#[cfg(feature = "desktop")]
pub use service::Service;
pub use using::{
    interrupted, options, ToolState, Tools, CHOICE, CHOICES_LATER, CHOICES_NEED_REPLY, REACT,
};
pub use work::{is_worker_prompt, put_note};

pub use seeing::asked_to_see;

pub const NO_TOOLS_NOTE: &str = "\n\nThis model cannot use tools. When asked to operate the app, briefly tell the user the steps to do it on screen.";

pub trait Line {
    fn endpoint(&self) -> Result<Endpoint, String>;

    fn send(
        &self,
        endpoint: &Endpoint,
        body: &Value,
        on_text: &dyn Fn(&str),
    ) -> Result<Value, String>;

    fn fresh_artifacts(&self, turns: &[Turn]) -> Option<String>;

    fn lacks(&self) -> Vec<Lack> {
        Vec::new()
    }

    fn seer(&self) -> Option<String> {
        None
    }

    fn see(&self, _seer: &str, _asked: &[Turn]) -> Result<(Wire, Value), String> {
        Err(String::new())
    }

    fn service(&self) -> String {
        String::new()
    }

    fn named(&self, model: &str) -> String {
        crate::provider::display_name(model)
    }

    fn learn(&self, _lack: Lack) -> bool {
        false
    }

    fn lack_notice(&self, _lack: Lack) -> Option<String> {
        None
    }

    fn stopped(&self) -> bool {
        false
    }

    fn steered(&self) -> Vec<Turn> {
        Vec::new()
    }

    fn checkpoint(&self, _turns: &[Turn], _squeezed: usize) {}

    fn awaits(&self) -> bool {
        false
    }

    fn awaited(&self) -> Vec<Turn> {
        Vec::new()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatStream {
    Off,
    Text,
    TextAndUsage,
}

pub struct Ask<'a> {
    pub model: &'a str,
    pub effort: Effort,
    pub system: &'a str,
    pub tools: &'a [ToolDef],
    pub plugins: &'a [String],
    pub window: Option<u64>,
    pub media: Media,
    pub chat_stream: ChatStream,
    pub show_writing: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Sending,
    Writing(String),
    Said {
        text: String,
        joined: bool,
    },
    Notice(String),
    Failed(String),
    Used(Tokens),
    Context {
        used: u64,
        parts: Vec<u64>,
    },
    Tool {
        at: usize,
        call: ToolCall,
        state: ToolState,
    },
    Choices(Vec<String>),
    Title(Option<String>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub calls: Vec<ToolCall>,
    pub used: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Halt {
    Stopped,
    Failed(String),
}

pub struct Talk {
    pub turns: Vec<Turn>,
    pub squeezed: usize,
    system: String,
    skills_held: Vec<compact::HeldSkill>,
    thinking_stripped: bool,
    works: usize,
    lean: bool,
    pub alone: bool,
    shared: bool,
    sent: Vec<Turn>,
    fork: Option<Fork>,
    unseen: HashSet<String>,
}

struct Fork {
    head: Vec<Turn>,
    from: usize,
}

impl Talk {
    pub fn new(turns: Vec<Turn>) -> Self {
        Self {
            turns,
            squeezed: 0,
            system: String::new(),
            skills_held: Vec::new(),
            thinking_stripped: false,
            works: 0,
            lean: false,
            alone: false,
            shared: false,
            sent: Vec::new(),
            fork: None,
            unseen: HashSet::new(),
        }
    }

    pub fn round(
        &mut self,
        ask: &Ask,
        line: &dyn Line,
        tell: &dyn Fn(Step),
    ) -> Result<Answer, Halt> {
        let mut joining = false;
        loop {
            let written = RefCell::new(String::new());
            let sent = if line.stopped() {
                Err(Halt::Stopped)
            } else {
                self.tell_fresh_artifacts(line);
                let sent = self.send_fitted(ask, line, tell, &written);
                if line.stopped() {
                    Err(Halt::Stopped)
                } else {
                    sent.map_err(Halt::Failed)
                }
            };
            let (wire, reply) = match sent {
                Ok(sent) => sent,
                Err(Halt::Failed(error)) if self.sends_without_thinking(&error) => continue,
                Err(halt) => {
                    self.keep_written(&written.into_inner(), tell);
                    return Err(halt);
                }
            };
            let text = unmarked(said(&reply, joining));
            if !text.trim().is_empty() {
                tell(Step::Said {
                    text: text.into_owned(),
                    joined: joining,
                });
            }
            if let Some(notice) = reply.notice.as_ref().filter(|_| !reply.cut) {
                tell(Step::Notice(notice.clone()));
            }
            joining = reply.cut_in_text && !reply.text.trim().is_empty();
            let cut = reply.cut;
            let answer = Answer {
                calls: reply.calls.iter().map(toolbox::unwrap).collect(),
                used: reply.used,
            };
            self.turns.push(reply.into_turn(wire));
            if !cut {
                return Ok(answer);
            }
            self.turns.push(Turn::User(wire::CONTINUE.into()));
        }
    }

    fn sends_without_thinking(&mut self, error: &str) -> bool {
        !self.thinking_stripped && wire::is_thinking_mismatch(error) && {
            self.thinking_stripped = true;
            wire::strip_thinking(&mut self.turns)
        }
    }

    fn keep_written(&mut self, written: &str, tell: &dyn Fn(Step)) {
        let text = written.trim();
        if text.is_empty() {
            return;
        }
        tell(Step::Said {
            text: text.to_owned(),
            joined: false,
        });
        self.turns.push(Turn::Assistant {
            text: text.to_owned(),
            calls: Vec::new(),
            raw: None,
        });
    }
}

const HIDDEN: [&str; 2] = [compact::TOPIC_MARK, compact::MEMO_OPEN];

fn unmarked(text: &str) -> Cow<'_, str> {
    if !HIDDEN.iter().any(|mark| text.contains(mark)) {
        return Cow::Borrowed(text);
    }
    let text = text.replace(compact::TOPIC_MARK, "");
    Cow::Owned(compact::without_memo(&text).trim().to_owned())
}

fn shown_now(held: &mut String, text: &str) -> String {
    held.push_str(text);
    *held = held.replace(compact::TOPIC_MARK, "");
    while let Some(at) = held.find(compact::MEMO_OPEN) {
        let Some(end) = held[at..].find(compact::MEMO_CLOSE) else {
            break;
        };
        held.replace_range(at..at + end + compact::MEMO_CLOSE.len(), "");
    }
    let keep = match held.find(compact::MEMO_OPEN) {
        Some(at) => held.len() - at,
        None => HIDDEN
            .iter()
            .flat_map(|mark| mark.char_indices().skip(1).map(|(end, _)| &mark[..end]))
            .filter(|start| held.ends_with(start))
            .map(str::len)
            .max()
            .unwrap_or(0),
    };
    let rest = held.split_off(held.len() - keep);
    std::mem::replace(held, rest)
}

fn said(reply: &Reply, joining: bool) -> &str {
    match (joining, reply.cut_in_text) {
        (false, false) => reply.text.trim(),
        (false, true) => reply.text.trim_start(),
        (true, false) => reply.text.trim_end(),
        (true, true) => &reply.text,
    }
}

fn request(
    ask: &Ask,
    turns: &[Turn],
    endpoint: &Endpoint,
    line: &dyn Line,
    tell: &dyn Fn(Step),
    written: &RefCell<String>,
) -> Result<(Wire, Reply), String> {
    loop {
        let lacks = line.lacks();
        let no_tools = lacks.contains(&Lack::Tools) && !ask.tools.is_empty();
        let no_images = lacks.contains(&Lack::Images);
        let system = no_tools.then(|| format!("{}{NO_TOOLS_NOTE}", ask.system));
        let fitting = Ask {
            system: system.as_deref().unwrap_or(ask.system),
            tools: if no_tools { &[] } else { ask.tools },
            media: if no_images { Media::None } else { ask.media },
            ..*ask
        };
        let unread = no_images && turns.iter().any(has_image);
        let missed = [(no_tools, Lack::Tools), (unread, Lack::Images)];
        for (_, lack) in missed.into_iter().filter(|(missed, _)| *missed) {
            if let Some(notice) = line.lack_notice(lack) {
                tell(Step::Notice(notice));
            }
        }
        let to = || crate::wire::recipient(&line.service(), &line.named(fitting.model));
        for notice in crate::wire::unread_files(turns, fitting.media, endpoint.wire, &to) {
            tell(Step::Notice(notice));
        }
        match send(&fitting, turns, endpoint, line, tell, written) {
            Err(error) if !line.stopped() => match lacking(&error) {
                Some(lack) if !lacks.contains(&lack) && line.learn(lack) => {}
                _ => return Err(error),
            },
            sent => return sent,
        }
    }
}

fn has_image(turn: &Turn) -> bool {
    let image = |part: &FilePart| part.is_image() && part.data.is_some();
    matches!(turn, Turn::Files(parts) if parts.iter().any(image))
}

fn send(
    ask: &Ask,
    turns: &[Turn],
    endpoint: &Endpoint,
    line: &dyn Line,
    tell: &dyn Fn(Step),
    written: &RefCell<String>,
) -> Result<(Wire, Reply), String> {
    let wire = endpoint.wire;
    let held = RefCell::new(String::new());
    let send = |effort, endpoint: &Endpoint| {
        written.borrow_mut().clear();
        held.borrow_mut().clear();
        tell(Step::Sending);
        let mut body = body(ask, effort, turns, endpoint);
        endpoint.speed.put(&mut body);
        line.send(endpoint, &body, &|text| {
            if ask.show_writing && !text.is_empty() {
                let mut shown = shown_now(&mut held.borrow_mut(), text);
                if written.borrow().is_empty() {
                    shown = shown.trim_start().to_owned();
                }
                if !shown.is_empty() {
                    written.borrow_mut().push_str(&shown);
                    tell(Step::Writing(shown));
                }
            }
        })
    };
    let response = match send(ask.effort, endpoint) {
        Err(_) if line.stopped() => return Err(String::new()),
        Err(error) if wire == Wire::Messages && wire::learn_output_cap(ask.model, &error) => {
            send(ask.effort, endpoint)?
        }
        Err(error) if endpoint.speed.without_refused(&error).is_some() => {
            let mut slower = endpoint.clone();
            let mut error = error;
            loop {
                if let Some((speed, name)) = slower.speed.without_refused(&error) {
                    tell(Step::Notice(say!(
                        "ChatGPT が {name} を受け付けなかったので、指定を外して送りました。",
                        name
                    )));
                    slower.speed = speed;
                    match send(ask.effort, &slower) {
                        Err(_) if line.stopped() => return Err(String::new()),
                        Err(again) => error = again,
                        Ok(sent) => break sent,
                    }
                } else if wire != Wire::Cursor
                    && ask.effort != Effort::Default
                    && reply::refuses_effort(&error)
                {
                    break send(Effort::Default, &slower)?;
                } else {
                    return Err(error);
                }
            }
        }
        Err(error)
            if wire != Wire::Cursor
                && ask.effort != Effort::Default
                && reply::refuses_effort(&error) =>
        {
            send(Effort::Default, endpoint)?
        }
        sent => sent?,
    };
    let mut reply = wire::parse(wire, &response)?;
    let tokens = usage::tokens(wire, &response);
    reply.used = tokens.map(|t| t.input + t.output + t.cache_read + t.cache_write);
    if let Some(tokens) = tokens {
        tell(Step::Used(tokens));
    }
    Ok((wire, reply))
}

fn body(ask: &Ask, effort: Effort, turns: &[Turn], endpoint: &Endpoint) -> Value {
    let mut body = wire::body(
        endpoint.wire,
        &Request {
            model: ask.model,
            effort,
            system: ask.system,
            turns,
            tools: ask.tools,
            fallbacks: endpoint.fallbacks,
            prefix_ttl: endpoint.prefix_ttl,
            media: ask.media,
            plan: endpoint.plan,
        },
    );
    if endpoint.wire == Wire::Chat && ask.chat_stream != ChatStream::Off {
        body["stream"] = true.into();
        if ask.chat_stream == ChatStream::TextAndUsage {
            body["stream_options"] = json!({"include_usage": true});
        }
    }
    body
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::collections::VecDeque;

    const TEXT: &str = "吾輩は猫である。";
    const MORE: &str = "名前はまだ無い。";

    struct Mock {
        wire: Wire,
        answers: RefCell<VecDeque<(&'static str, Result<Value, String>)>>,
        bodies: RefCell<Vec<Value>>,
        stop_after: Cell<usize>,
    }

    impl Mock {
        fn new(wire: Wire, answers: Vec<Result<Value, String>>) -> Self {
            Self::writing(wire, answers.into_iter().map(|a| ("", a)).collect())
        }

        fn writing(wire: Wire, answers: Vec<(&'static str, Result<Value, String>)>) -> Self {
            Self {
                wire,
                answers: RefCell::new(answers.into()),
                bodies: RefCell::default(),
                stop_after: Cell::new(usize::MAX),
            }
        }
    }

    impl Line for Mock {
        fn endpoint(&self) -> Result<Endpoint, String> {
            Ok(Endpoint {
                wire: self.wire,
                url: "https://q7xk2mvp.example".into(),
                headers: Vec::new(),
                fallbacks: false,
                prefix_ttl: None,
                plan: false,
                speed: Default::default(),
            })
        }

        fn send(
            &self,
            _: &Endpoint,
            body: &Value,
            on_text: &dyn Fn(&str),
        ) -> Result<Value, String> {
            self.bodies.borrow_mut().push(body.clone());
            let (text, answer) = self.answers.borrow_mut().pop_front().unwrap();
            on_text(text);
            answer
        }

        fn fresh_artifacts(&self, _: &[Turn]) -> Option<String> {
            None
        }

        fn stopped(&self) -> bool {
            self.bodies.borrow().len() >= self.stop_after.get()
        }
    }

    struct Plain {
        mock: Mock,
        lacks: RefCell<Vec<Lack>>,
    }

    impl Line for Plain {
        fn endpoint(&self) -> Result<Endpoint, String> {
            self.mock.endpoint()
        }

        fn send(
            &self,
            endpoint: &Endpoint,
            body: &Value,
            on_text: &dyn Fn(&str),
        ) -> Result<Value, String> {
            self.mock.send(endpoint, body, on_text)
        }

        fn fresh_artifacts(&self, _: &[Turn]) -> Option<String> {
            None
        }

        fn lacks(&self) -> Vec<Lack> {
            self.lacks.borrow().clone()
        }

        fn learn(&self, lack: Lack) -> bool {
            self.lacks.borrow_mut().push(lack);
            true
        }

        fn lack_notice(&self, _: Lack) -> Option<String> {
            Some(MORE.into())
        }
    }

    #[test]
    fn a_model_without_tools_is_asked_again_without_them() {
        let refused = Err("k3v8 does not support tools".into());
        let line = Plain {
            mock: Mock::new(Wire::Chat, vec![refused, chat(TEXT, "stop")]),
            lacks: RefCell::default(),
        };
        let tools = crate::tools::definitions();
        let ask = Ask {
            tools: &tools,
            ..ask("k3v8")
        };
        let steps = RefCell::new(Vec::new());
        let done = talk().round(&ask, &line, &|step| steps.borrow_mut().push(step));
        assert!(done.is_ok());
        assert_eq!(
            shown(steps.into_inner()),
            [Step::Notice(MORE.into()), said_step(TEXT, false)]
        );
        let bodies = line.mock.bodies.borrow();
        assert!(bodies[0]["tools"].is_array());
        assert!(bodies[1]["tools"].is_null());
        assert!(bodies[1]["messages"][0]
            .to_string()
            .contains(NO_TOOLS_NOTE.trim()));
    }

    struct Hurried(Mock);

    impl Line for Hurried {
        fn endpoint(&self) -> Result<Endpoint, String> {
            let speed = crate::speed::Speed {
                fast: true,
                persistent: true,
            };
            Ok(Endpoint {
                speed,
                ..self.0.endpoint()?
            })
        }

        fn send(
            &self,
            endpoint: &Endpoint,
            body: &Value,
            on_text: &dyn Fn(&str),
        ) -> Result<Value, String> {
            self.0.send(endpoint, body, on_text)
        }

        fn fresh_artifacts(&self, _: &[Turn]) -> Option<String> {
            None
        }
    }

    #[test]
    fn speed_switches_refused_one_after_another_are_both_taken_off() {
        let answers = vec![
            Err("400 service_tier".to_owned()),
            Err("400 persistent".to_owned()),
            chat(TEXT, "stop"),
        ];
        let line = Hurried(Mock::new(Wire::Chat, answers));
        let done = talk().round(&ask("q7xk2mvp"), &line, &|_| {});
        assert!(done.is_ok());
        let bodies = line.0.bodies.borrow();
        assert_eq!(bodies[1].get("service_tier"), None);
        assert!(bodies[1]["include"].is_array());
        assert_eq!(bodies[2].get("include"), None);
    }

    fn ask(model: &str) -> Ask<'_> {
        Ask {
            model,
            effort: Effort::High,
            system: "y9fz3wqd",
            tools: &[],
            plugins: &[],
            window: None,
            media: Media::None,
            chat_stream: ChatStream::Off,
            show_writing: true,
        }
    }

    fn talk() -> Talk {
        Talk::new(vec![Turn::User("k3vn8rtc".into())])
    }

    fn chat(text: &str, finish: &str) -> Result<Value, String> {
        Ok(json!({"choices": [{"finish_reason": finish, "message": {"content": text}}]}))
    }

    fn claude(text: &str) -> Result<Value, String> {
        Ok(json!({"stop_reason": "end_turn", "content": [{"type": "text", "text": text}]}))
    }

    fn run(talk: &mut Talk, ask: &Ask, mock: &Mock) -> (Result<Answer, Halt>, Vec<Step>) {
        let steps = RefCell::default();
        let done = talk.round(ask, mock, &|step| {
            RefCell::<Vec<Step>>::borrow_mut(&steps).push(step)
        });
        assert!(mock.answers.borrow().is_empty() || done == Err(Halt::Stopped));
        (done, steps.into_inner())
    }

    fn shown(steps: Vec<Step>) -> Vec<Step> {
        let own = |s: &Step| !matches!(s, Step::Sending | Step::Writing(_) | Step::Context { .. });
        steps.into_iter().filter(own).collect()
    }

    fn said_step(text: &str, joined: bool) -> Step {
        Step::Said {
            text: text.into(),
            joined,
        }
    }

    fn assistant(text: &str) -> Turn {
        Turn::Assistant {
            text: text.into(),
            calls: Vec::new(),
            raw: None,
        }
    }

    #[test]
    fn the_topic_mark_is_kept_for_the_next_send_and_never_shown() {
        let marked = "⟦別の話⟧\n吾輩は猫である。";
        let mock = Mock::writing(Wire::Chat, vec![("⟦別の話⟧\n", chat(marked, "stop"))]);
        let mut talk = talk();
        let (done, steps) = run(&mut talk, &ask("k3v8"), &mock);
        assert!(done.is_ok());
        assert!(
            !format!("{steps:?}").contains(compact::TOPIC_MARK),
            "{steps:?}"
        );
        assert!(steps.contains(&said_step(TEXT, false)), "{steps:?}");
        assert!(matches!(talk.turns.last(), Some(Turn::Assistant { text, .. }) if text == marked));
    }

    #[test]
    fn a_topic_mark_split_while_written_never_shows() {
        let mut held = String::new();
        let shown: Vec<String> = ["⟦別", "の話", "⟧q7x", "k⟦", "2m⟧"]
            .iter()
            .map(|chunk| shown_now(&mut held, chunk))
            .collect();
        assert_eq!(shown, ["", "", "q7x", "k", "⟦2m⟧"]);
    }

    #[test]
    fn a_memo_is_kept_for_the_next_send_and_never_shown() {
        let memoed = "吾輩は猫である。\n⟦メモ⟧q7xk2mvp⟦/メモ⟧";
        let mock = Mock::writing(Wire::Chat, vec![(memoed, chat(memoed, "stop"))]);
        let mut talk = talk();
        let (done, steps) = run(&mut talk, &ask("k3v8"), &mock);
        assert!(done.is_ok());
        assert!(!format!("{steps:?}").contains("q7xk2mvp"), "{steps:?}");
        assert!(steps.contains(&said_step(TEXT, false)), "{steps:?}");
        assert!(matches!(talk.turns.last(), Some(Turn::Assistant { text, .. }) if text == memoed));
    }

    #[test]
    fn a_memo_split_while_written_never_shows() {
        let mut held = String::new();
        let shown: Vec<String> = ["q7x⟦メ", "モ⟧h5tq", "⟦/メモ", "⟧k3v"]
            .iter()
            .map(|chunk| shown_now(&mut held, chunk))
            .collect();
        assert_eq!(shown, ["q7x", "", "", "k3v"]);
    }

    #[test]
    fn an_answer_is_shown_while_written_and_kept_in_the_chat() {
        let mut answer = chat(TEXT, "stop").unwrap();
        answer["usage"] = json!({"prompt_tokens": 7, "completion_tokens": 3});
        let mock = Mock::writing(Wire::Chat, vec![(TEXT, Ok(answer))]);
        let mut talk = talk();
        let (done, steps) = run(&mut talk, &ask("q7xk2mvp"), &mock);
        assert_eq!(done.unwrap().used, Some(10));
        assert_eq!(steps[..2], [Step::Sending, Step::Writing(TEXT.into())]);
        assert!(matches!(steps[2], Step::Used(t) if (t.input, t.output) == (7, 3)));
        assert!(matches!(steps[3], Step::Context { used: 10, .. }));
        assert_eq!(steps[4..], [said_step(TEXT, false)]);
        assert_eq!(talk.turns[1..], [assistant(TEXT)]);
        assert_eq!(mock.bodies.borrow()[0]["reasoning_effort"], "high");
    }

    #[test]
    fn writing_is_not_shown_when_the_run_is_not_watched() {
        let answers = vec![(TEXT, Err("m9z4q".to_owned()))];
        let mock = Mock::writing(Wire::Chat, answers);
        let mut talk = talk();
        let quiet = Ask {
            show_writing: false,
            ..ask("q7xk2mvp")
        };
        let (done, steps) = run(&mut talk, &quiet, &mock);
        assert_eq!(done, Err(Halt::Failed("m9z4q".into())));
        assert_eq!(steps, [Step::Sending]);
        assert_eq!(talk.turns.len(), 1);
    }

    #[test]
    fn chat_streaming_is_asked_as_chosen() {
        for (stream, streams, usage) in [
            (ChatStream::Off, Value::Null, Value::Null),
            (ChatStream::Text, json!(true), Value::Null),
            (ChatStream::TextAndUsage, json!(true), json!(true)),
        ] {
            let mock = Mock::new(Wire::Chat, vec![chat(TEXT, "stop")]);
            let ask = Ask {
                chat_stream: stream,
                ..ask("q7xk2mvp")
            };
            run(&mut talk(), &ask, &mock).0.unwrap();
            let body = &mock.bodies.borrow()[0];
            assert_eq!(body["stream"], streams, "{stream:?}");
            assert_eq!(body["stream_options"]["include_usage"], usage, "{stream:?}");
        }
    }

    #[test]
    fn a_cut_answer_goes_on_until_it_ends_and_reads_as_one() {
        let answers = vec![
            chat(" 吾輩は ", "length"),
            chat(" 猫で", "length"),
            chat("ある。 ", "stop"),
        ];
        let mock = Mock::new(Wire::Chat, answers);
        let mut talk = talk();
        let (done, steps) = run(&mut talk, &ask("q7xk2mvp"), &mock);
        assert!(done.unwrap().calls.is_empty());
        let pieces = [("吾輩は ", false), (" 猫で", true), ("ある。", true)];
        assert_eq!(shown(steps), pieces.map(|(text, on)| said_step(text, on)));
        let more = || Turn::User(wire::CONTINUE.into());
        assert_eq!(talk.turns.len(), 6);
        assert_eq!((&talk.turns[2], &talk.turns[4]), (&more(), &more()));
        let asked = mock.bodies.borrow();
        let last = asked[2]["messages"].as_array().unwrap().last().unwrap();
        assert!(last.to_string().contains("長さの上限で途中で切れました"));
    }

    #[test]
    fn an_answer_cut_inside_a_tool_call_starts_a_new_message() {
        let call = json!({"id": "c1", "function": {"name": "list_tasks", "arguments": "{}"}});
        let cut = json!({"choices": [{"finish_reason": "length",
            "message": {"content": TEXT, "tool_calls": [call]}}]});
        let whole = json!({"choices": [{"finish_reason": "tool_calls",
            "message": {"content": MORE, "tool_calls": [call]}}]});
        let mock = Mock::new(Wire::Chat, vec![Ok(cut), Ok(whole)]);
        let (done, steps) = run(&mut talk(), &ask("q7xk2mvp"), &mock);
        assert_eq!(done.unwrap().calls[0].name, "list_tasks");
        assert_eq!(
            shown(steps),
            [said_step(TEXT, false), said_step(MORE, false)]
        );
    }

    #[test]
    fn a_tool_called_through_the_toolbox_comes_out_as_itself() {
        let args = json!({"name": "list_tasks", "args": {"limit": 1}});
        let call =
            json!({"type": "tool_use", "id": "c1", "name": toolbox::USE_TOOL, "input": args});
        let mock = Mock::new(
            Wire::Messages,
            vec![Ok(json!({"stop_reason": "tool_use", "content": [call]}))],
        );
        let mut talk = talk();
        let (done, _) = run(&mut talk, &ask("q7xk2mvp"), &mock);
        let calls = done.unwrap().calls;
        assert_eq!(
            (calls[0].name.as_str(), &calls[0].args),
            ("list_tasks", &json!({"limit": 1}))
        );
        assert!(
            matches!(&talk.turns[1], Turn::Assistant { calls, .. } if calls[0].name == toolbox::USE_TOOL)
        );
    }

    #[test]
    fn a_refused_depth_is_sent_again_with_the_default_one() {
        let refused = || Err("400 reasoning_effort is not supported".to_owned());
        let mock = Mock::new(Wire::Chat, vec![refused(), chat(TEXT, "stop")]);
        run(&mut talk(), &ask("q7xk2mvp"), &mock).0.unwrap();
        let bodies = mock.bodies.borrow();
        assert_eq!(bodies[0]["reasoning_effort"], "high");
        assert!(bodies[1].get("reasoning_effort").is_none());

        let plain = Ask {
            effort: Effort::Default,
            ..ask("q7xk2mvp")
        };
        let mock = Mock::new(Wire::Chat, vec![refused()]);
        let (done, _) = run(&mut talk(), &plain, &mock);
        assert!(matches!(done, Err(Halt::Failed(_))));
    }

    #[test]
    fn a_refused_length_is_sent_again_with_the_length_the_model_takes() {
        let refused = Err("max_tokens: 128000 > 32000".to_owned());
        let mock = Mock::new(Wire::Messages, vec![refused, claude(TEXT)]);
        run(&mut talk(), &ask("w5t2hx8b"), &mock).0.unwrap();
        let bodies = mock.bodies.borrow();
        assert_eq!(bodies[0]["max_tokens"], 128_000);
        assert_eq!(bodies[1]["max_tokens"], 32_000);
    }

    #[test]
    fn thinking_the_service_does_not_know_is_dropped_once() {
        let mismatch = || Err("Invalid `signature` in `thinking` block".to_owned());
        let thought = || Turn::Assistant {
            text: TEXT.into(),
            calls: Vec::new(),
            raw: Some((
                Wire::Messages,
                json!([{"type": "thinking", "thinking": "m9z4q"}, {"type": "text", "text": TEXT}]),
            )),
        };
        let mock = Mock::new(Wire::Messages, vec![mismatch(), claude(MORE), mismatch()]);
        let mut talk = Talk::new(vec![thought(), Turn::User("k3vn8rtc".into())]);
        let ask = ask("q7xk2mvp");
        assert!(talk.round(&ask, &mock, &|_| {}).is_ok());
        assert!(mock.bodies.borrow()[0].to_string().contains("m9z4q"));
        assert!(!mock.bodies.borrow()[1].to_string().contains("m9z4q"));
        talk.turns.push(thought());
        let (done, _) = run(&mut talk, &ask, &mock);
        assert!(matches!(done, Err(Halt::Failed(_))));
    }

    #[test]
    fn a_failed_answer_keeps_what_was_written() {
        let mock = Mock::writing(Wire::Chat, vec![(TEXT, Err("m9z4q".into()))]);
        let mut talk = talk();
        let (done, steps) = run(&mut talk, &ask("q7xk2mvp"), &mock);
        assert_eq!(done, Err(Halt::Failed("m9z4q".into())));
        assert_eq!(shown(steps), [said_step(TEXT, false)]);
        assert_eq!(talk.turns[1..], [assistant(TEXT)]);
    }

    #[test]
    fn stopping_keeps_what_was_written_and_sends_nothing_more() {
        let refused = Err("reasoning_effort".to_owned());
        for answer in [chat(TEXT, "length"), refused] {
            let mock = Mock::writing(Wire::Chat, vec![(TEXT, answer), ("", chat(MORE, "stop"))]);
            mock.stop_after.set(1);
            let mut talk = talk();
            let (done, _) = run(&mut talk, &ask("q7xk2mvp"), &mock);
            assert_eq!(done, Err(Halt::Stopped));
            assert_eq!(mock.bodies.borrow().len(), 1);
            assert_eq!(talk.turns[1..], [assistant(TEXT)]);
        }
    }

    #[test]
    fn a_notice_is_told_after_the_words() {
        let refusal =
            json!({"stop_reason": "refusal", "content": [{"type": "text", "text": TEXT}]});
        let mock = Mock::new(Wire::Messages, vec![Ok(refusal)]);
        let (_, steps) = run(&mut talk(), &ask("q7xk2mvp"), &mock);
        let told = shown(steps);
        assert_eq!(told[0], said_step(TEXT, false));
        assert!(
            matches!(&told[1], Step::Notice(text) if crate::reply::Trouble::Refusal.shows(text))
        );
    }

    #[test]
    fn an_agent_is_given_the_chat_as_one_text() {
        let mock = Mock::new(Wire::Cursor, vec![Ok(json!({"result": TEXT}))]);
        let mut talk = talk();
        run(&mut talk, &ask("q7xk2mvp"), &mock).0.unwrap();
        assert!(mock.bodies.borrow()[0]
            .as_str()
            .unwrap()
            .contains("k3vn8rtc"));
        assert!(matches!(&talk.turns[1], Turn::Assistant { text, .. } if text == TEXT));
    }
}
