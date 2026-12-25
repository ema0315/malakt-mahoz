use super::{
    agent, attached, services, usage, work, Turn as Going, Values, LOOK, NO_TEXT, STOPPED,
};
use anyhow::{bail, ensure, Context, Result};
use malakt_ai::provider::{Effort, Endpoint, Provider, Wire};
use malakt_ai::reply;
use malakt_ai::talk::{Ask, ChatStream, Halt, Line, Step, Talk};
use malakt_ai::usage::asks_usage;
use malakt_ai::wire::{Media, Turn};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::sync::mpsc;
use std::time::Duration;

const CONNECT: Duration = Duration::from_secs(30);
const WHOLE: Duration = Duration::from_secs(15 * 60);
const STREAMED: Duration = Duration::from_secs(60 * 60);
pub(super) const LIMIT: u64 = 16 * 1024 * 1024;

fn unsent(error: ureq::Error) -> String {
    match error {
        ureq::Error::Timeout(_) => {
            "返事が時間内に届きませんでした。もう一度送ってください。".to_owned()
        }
        ureq::Error::RedirectFailed | ureq::Error::TooManyRedirects => {
            "サーバーの URL を確かめてください。".to_owned()
        }
        error => format!(
            "スマホからサーバーに接続できませんでした。{}。",
            malakt_ai::reach::why(&error)
        ),
    }
}

struct Heard<R> {
    body: R,
    turn: Option<Going>,
}

impl<R: std::io::Read> std::io::Read for Heard<R> {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        if self.turn.as_ref().is_some_and(|turn| !turn.going()) {
            return Err(std::io::Error::other(STOPPED));
        }
        self.body.read(into)
    }
}

struct Letter {
    agent: ureq::Agent,
    endpoint: Endpoint,
    body: Value,
    open: bool,
    key: String,
    turn: Option<Going>,
}

impl Letter {
    fn checked(&self) -> Result<()> {
        let uri = self
            .endpoint
            .url
            .parse::<ureq::http::Uri>()
            .context("サーバーの URL を確かめてください")?;
        let scheme = uri.scheme_str();
        ensure!(
            (scheme == Some("https") || self.open && scheme == Some("http"))
                && uri.authority().is_some_and(|a| !a.as_str().contains('@'))
                && uri.query().is_none(),
            "サーバーの URL を確かめてください"
        );
        Ok(())
    }

    fn sent(self, says: &dyn Fn(&str)) -> Result<Value, String> {
        self.checked().map_err(|why| why.to_string())?;
        let plan = self.endpoint.plan;
        let limit = match self.body["stream"] == true {
            true => STREAMED,
            false => WHOLE,
        };
        let mut request = self
            .agent
            .post(&self.endpoint.url)
            .config()
            .https_only(!self.open)
            .http_status_as_error(false)
            .max_redirects(0)
            .timeout_connect(Some(CONNECT))
            .timeout_global(Some(limit))
            .build();
        for (name, value) in &self.endpoint.headers {
            request = request.header(*name, value.as_str());
        }
        let mut response = request.send_json(&self.body).map_err(unsent)?;
        let status = response.status().as_u16();
        if !response.status().is_success() {
            let body = response.body_mut().with_config().limit(LIMIT);
            let body = body.read_to_string().unwrap_or_default();
            if plan && status == 401 {
                crate::account::refused(&self.key);
            }
            return Err(match plan {
                true => reply::describe_plan(status, &body),
                false => reply::describe(status, &body),
            });
        }
        let kind = response.headers().get("content-type");
        let kind = kind.and_then(|kind| kind.to_str().ok());
        let events = kind.is_some_and(|kind| kind.starts_with("text/event-stream"));
        if plan || events {
            let body = Heard {
                body: response.body_mut().as_reader(),
                turn: self.turn,
            };
            return reply::read_events(std::io::BufReader::new(body), says);
        }
        let body = response.body_mut().with_config().limit(LIMIT).reader();
        serde_json::from_reader(body).map_err(reply::unreadable)
    }
}

enum News {
    Text(String),
    End(Result<Value, String>),
}

struct Wired<'a> {
    place: Option<&'a agent::Place>,
    agent: &'a ureq::Agent,
    values: &'a Values,
    model: &'a str,
    effort: Effort,
    turns: &'a [Turn],
    turn: Option<&'a Going>,
}

impl Line for Wired<'_> {
    fn endpoint(&self) -> Result<Endpoint, String> {
        services::destination(self.values, self.model, self.effort).map_err(|why| why.to_string())
    }

    fn send(
        &self,
        endpoint: &Endpoint,
        body: &Value,
        on_text: &dyn Fn(&str),
    ) -> Result<Value, String> {
        if endpoint.wire == Wire::Cursor {
            let asked = agent::Asked {
                prompt: body.as_str().unwrap_or_default(),
                model: self.model,
                effort: self.effort,
                turns: self.turns,
            };
            let said = agent::reply(self.place, self.values, &asked, self.turn);
            return said
                .map(|text| json!({ "result": text }))
                .map_err(|why| why.to_string());
        }
        let letter = Letter {
            agent: self.agent.clone(),
            endpoint: endpoint.clone(),
            body: body.clone(),
            open: self
                .values
                .get("provider")
                .is_some_and(|id| services::plain(id)),
            key: self.values["token"].trim().to_owned(),
            turn: self.turn.cloned(),
        };
        let (tell, told) = mpsc::channel();
        std::thread::spawn(move || {
            let says = |text: &str| {
                let _ = tell.send(News::Text(text.to_owned()));
            };
            let end = letter.sent(&says);
            let _ = tell.send(News::End(end));
        });
        loop {
            match told.recv_timeout(LOOK) {
                Ok(News::Text(text)) => on_text(&text),
                Ok(News::End(end)) => return end,
                Err(mpsc::RecvTimeoutError::Timeout) if self.stopped() => {
                    return Err(STOPPED.to_owned())
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err("返事を受け取れませんでした".to_owned())
                }
            }
        }
    }

    fn fresh_artifacts(&self, _: &[Turn]) -> Option<String> {
        None
    }

    fn stopped(&self) -> bool {
        self.turn.is_some_and(|turn| !turn.going())
    }
}

struct Script {
    system: String,
    turns: Vec<Turn>,
}

impl Script {
    fn of(payload: &Value) -> Result<Self> {
        let messages = payload["messages"]
            .as_array()
            .filter(|messages| !messages.is_empty())
            .context("会話を読めませんでした。会話を開き直してください")?;
        let mut system = Vec::new();
        let mut turns = Vec::new();
        for message in messages {
            let text = message["content"].as_str().unwrap_or_default().to_owned();
            match message["role"].as_str() {
                Some("system") => system.push(text),
                Some("assistant") => turns.push(Turn::Assistant {
                    text,
                    calls: Vec::new(),
                    raw: None,
                }),
                _ => {
                    let files = attached::parts(message);
                    if !files.is_empty() {
                        turns.push(Turn::Files(files));
                    }
                    turns.push(Turn::User(text));
                }
            }
        }
        Ok(Self {
            system: system.join("\n\n"),
            turns,
        })
    }
}

fn stream(v: &Values) -> ChatStream {
    let provider = v.get("provider").and_then(|id| Provider::parse(id));
    match provider.is_some_and(asks_usage) {
        true => ChatStream::TextAndUsage,
        false => ChatStream::Text,
    }
}

pub(super) fn complete(
    place: Option<&agent::Place>,
    agent: &ureq::Agent,
    v: &Values,
    payload: &Value,
    turn: Option<&Going>,
) -> Result<String> {
    #[cfg(feature = "stage")]
    if let Some(reply) = crate::stage::reply(v, payload, &|text| {
        if let Some(turn) = turn {
            work::write(turn, Some(text));
        }
    }) {
        return reply;
    }
    let script = Script::of(payload)?;
    let line = Wired {
        place,
        agent,
        values: v,
        model: payload["model"]
            .as_str()
            .context("モデルを選択してください")?,
        effort: effort(payload),
        turns: &script.turns,
        turn,
    };
    heard(&line, &script, v, payload, turn, &|tokens| {
        usage::spent(place, v, payload, tokens)
    })
}

fn effort(payload: &Value) -> Effort {
    let level = payload["reasoning_effort"].as_str();
    level.map_or(Effort::Default, Effort::read)
}

fn heard(
    line: &dyn Line,
    script: &Script,
    v: &Values,
    payload: &Value,
    turn: Option<&Going>,
    spent: &dyn Fn(Option<malakt_ai::usage::Tokens>),
) -> Result<String> {
    let model = payload["model"].as_str().unwrap_or_default();
    let ask = Ask {
        model,
        effort: effort(payload),
        system: &script.system,
        tools: &[],
        plugins: &[],
        window: usage::seen_window(v, model),
        media: Media::All,
        chat_stream: stream(v),
        show_writing: true,
    };
    let said = RefCell::new(None::<String>);
    let shown = Cell::new(agent::is_agent(v));
    let paid = Cell::new(None);
    let write = |text: Option<&str>| {
        if let Some(turn) = turn {
            work::write(turn, text);
        }
    };
    let tell = |step: Step| match step {
        Step::Sending => {
            shown.set(agent::is_agent(v));
            if said.borrow().is_none() {
                write(None);
            }
        }
        Step::Writing(text) => {
            shown.set(true);
            write(Some(&text));
        }
        Step::Said { text, joined } => {
            if !shown.get() {
                write(Some(&text));
            }
            let before = said.take().unwrap_or_default();
            said.replace(Some(match joined {
                true => work::joined(before, &text),
                false => text,
            }));
        }
        Step::Notice(why) => {
            let before = said.take().unwrap_or_default();
            said.replace(Some(format!("{before}\n{why}").trim().to_owned()));
        }
        Step::Used(tokens) => paid.set(Some(tokens)),
        Step::Context { .. } => spent(paid.take()),
        Step::Failed(_) | Step::Tool { .. } | Step::Choices(_) => {}
    };
    let ended = Talk::new(script.turns.clone()).round(&ask, line, &tell);
    match ended {
        Ok(_) => {}
        Err(Halt::Stopped) => bail!(STOPPED),
        Err(Halt::Failed(why)) => bail!(malakt_ai::brief(&why).to_owned()),
    }
    let text = said.take().unwrap_or_default();
    ensure!(!text.trim().is_empty(), NO_TEXT);
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    const TEXT: &str = "吾輩は猫である。";

    fn asked() -> Value {
        json!({"model":"rsv9ct","reasoning_effort":"high","messages":[
            {"role":"system","content":"kd87rm"},
            {"role":"system","content":"n3z6tb"},
            {"role":"user","content":TEXT}
        ]})
    }

    struct Mock {
        streams: bool,
        answers: RefCell<VecDeque<Result<Value, String>>>,
        bodies: RefCell<Vec<Value>>,
    }

    impl Line for Mock {
        fn endpoint(&self) -> Result<Endpoint, String> {
            Ok(Endpoint {
                wire: Wire::Messages,
                url: "https://q7xk2mvp.example".into(),
                headers: Vec::new(),
                fallbacks: false,
                prefix_ttl: None,
                plan: false,
            })
        }

        fn send(
            &self,
            _: &Endpoint,
            body: &Value,
            on_text: &dyn Fn(&str),
        ) -> Result<Value, String> {
            self.bodies.borrow_mut().push(body.clone());
            let answer = self.answers.borrow_mut().pop_front().unwrap()?;
            if self.streams {
                on_text(answer["content"][0]["text"].as_str().unwrap());
            }
            Ok(answer)
        }

        fn fresh_artifacts(&self, _: &[Turn]) -> Option<String> {
            None
        }
    }

    fn part(text: &str, stop: &str) -> Result<Value, String> {
        Ok(json!({"stop_reason":stop,"content":[{"type":"text","text":text}]}))
    }

    fn told(turn: &Going, mock: &Mock) -> String {
        let payload = asked();
        let script = Script::of(&payload).unwrap();
        heard(mock, &script, &Values::new(), &payload, Some(turn), &|_| {}).unwrap()
    }

    #[test]
    fn a_long_answer_goes_on_where_it_was_cut_and_stays_one_message() {
        for (chat, streams) in [("k3vn8rtc", true), ("w4n9zt", false)] {
            let mock = Mock {
                streams,
                answers: RefCell::new(
                    [part("名前は", "max_tokens"), part("まだ無い。", "end_turn")].into(),
                ),
                bodies: RefCell::default(),
            };
            let turn = Going::begin(chat);
            let _speaking = work::Speaking::begin(&turn);
            assert_eq!(told(&turn, &mock), "名前はまだ無い。");
            assert_eq!(work::written(&turn), "名前はまだ無い。");
            let bodies = mock.bodies.borrow();
            assert_eq!(bodies[0]["system"][0]["text"], "kd87rm\n\nn3z6tb");
            let messages = bodies[1]["messages"].as_array().unwrap();
            assert_eq!(messages.len(), 3);
            assert!(messages[1].to_string().contains("名前は"));
            assert!(messages[2].to_string().contains(malakt_ai::wire::CONTINUE));
        }
    }

    #[test]
    fn a_depth_the_service_refuses_is_left_out_and_asked_again() {
        let refused = "サーバーがエラーを返しました（400）。output_config.effort: not supported";
        let mock = Mock {
            streams: true,
            answers: RefCell::new([Err(refused.into()), part(TEXT, "end_turn")].into()),
            bodies: RefCell::default(),
        };
        let turn = Going::begin("m2c7yd");
        assert_eq!(told(&turn, &mock), TEXT);
        let bodies = mock.bodies.borrow();
        assert_eq!(bodies[0]["output_config"]["effort"], "high");
        assert!(bodies[1].get("output_config").is_none());
    }
}
