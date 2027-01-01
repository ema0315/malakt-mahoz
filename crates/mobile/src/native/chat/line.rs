use super::{
    agent, attached, hands, services, usage, Turn as Going, Values, LOOK, NO_TEXT, STOPPED,
};
use anyhow::{bail, ensure, Context, Result};
use malakt_ai::provider::{Effort, Endpoint, Provider, Wire};
use malakt_ai::reply;
use malakt_ai::talk::{asked_to_see, Ask, ChatStream, Halt, Line, Step, Talk};
use malakt_ai::usage::{asks_usage, Tokens};
use malakt_ai::wire::{Media, Turn};
use malakt_words::say;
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
            say!("返事が時間内に届きませんでした。もう一度送ってください。").to_owned()
        }
        ureq::Error::RedirectFailed | ureq::Error::TooManyRedirects => {
            say!("サーバーの URL を確認してください。").to_owned()
        }
        error => malakt_ai::reach::Cause::of(&error).told_by_phone(),
    }
}

fn wait_for(body: &Value) -> Duration {
    match body["stream"] == true {
        _ if malakt_ai::speed::outlasts(body) => malakt_ai::speed::PERSISTENT_WAIT,
        true => STREAMED,
        false => WHOLE,
    }
}

struct Heard<R> {
    body: R,
    turn: Option<Going>,
}

impl<R: std::io::Read> std::io::Read for Heard<R> {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        if self.turn.as_ref().is_some_and(|turn| !turn.going()) {
            return Err(std::io::Error::other(malakt_words::tell(STOPPED)));
        }
        self.body.read(into)
    }
}

struct Post {
    agent: ureq::Agent,
    endpoint: Endpoint,
    body: Value,
    open: bool,
    key: String,
    turn: Option<Going>,
}

impl Post {
    fn checked(&self) -> Result<()> {
        let uri = self
            .endpoint
            .url
            .parse::<ureq::http::Uri>()
            .context(say!("サーバーの URL を確認してください"))?;
        let scheme = uri.scheme_str();
        ensure!(
            (scheme == Some("https") || self.open && scheme == Some("http"))
                && uri.authority().is_some_and(|a| !a.as_str().contains('@'))
                && uri.query().is_none(),
            say!("サーバーの URL を確認してください")
        );
        Ok(())
    }

    fn sent(self, says: &dyn Fn(&str)) -> Result<Value, String> {
        self.checked().map_err(|why| why.to_string())?;
        let plan = self.endpoint.plan;
        let mut request = self
            .agent
            .post(&self.endpoint.url)
            .config()
            .https_only(!self.open)
            .http_status_as_error(false)
            .max_redirects(0)
            .timeout_connect(Some(CONNECT))
            .timeout_global(Some(wait_for(&self.body)))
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

pub(super) struct Web<'a> {
    pub place: Option<agent::Place>,
    pub agent: &'a ureq::Agent,
}

fn sent(
    place: Option<&agent::Place>,
    agent: &ureq::Agent,
    letter: &hands::Letter,
    on_text: &dyn Fn(&str),
) -> Result<Value, String> {
    if letter.endpoint.wire == Wire::Cursor {
        let asked = agent::Asked {
            prompt: letter.body.as_str().unwrap_or_default(),
            model: letter.model,
            effort: letter.effort,
            turns: letter.turns,
        };
        let shown = Cell::new(0);
        let says = |text: &str| {
            if letter.turn.is_some_and(Going::is_in_room) {
                let more = text.get(shown.replace(text.len())..);
                if let Some(more) = more {
                    on_text(more);
                }
            }
        };
        let said = agent::reply(place, letter.values, &asked, letter.turn, &says);
        return said
            .map(|text| json!({ "result": text }))
            .map_err(|why| why.to_string());
    }
    let values = letter.values;
    let post = Post {
        agent: agent.clone(),
        endpoint: letter.endpoint.clone(),
        body: letter.body.clone(),
        open: values.get("provider").is_some_and(|id| services::plain(id)),
        key: values["token"].trim().to_owned(),
        turn: letter.turn.cloned(),
    };
    let (tell, told) = mpsc::channel();
    std::thread::spawn(move || {
        let says = |text: &str| {
            let _ = tell.send(News::Text(text.to_owned()));
        };
        let end = post.sent(&says);
        let _ = tell.send(News::End(end));
    });
    loop {
        match told.recv_timeout(LOOK) {
            Ok(News::Text(text)) => on_text(&text),
            Ok(News::End(end)) => return end,
            Err(mpsc::RecvTimeoutError::Timeout)
                if letter.turn.is_some_and(|turn| !turn.going()) =>
            {
                return Err(malakt_words::tell(STOPPED).to_owned())
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(say!("返事を受け取れませんでした").to_owned())
            }
        }
    }
}

#[cfg(any(test, feature = "stage"))]
pub(super) fn practice() -> Endpoint {
    Endpoint {
        wire: Wire::Chat,
        url: "https://q7xk2mvp.example".into(),
        headers: Vec::new(),
        fallbacks: false,
        prefix_ttl: None,
        plan: false,
        speed: Default::default(),
    }
}

#[cfg(any(test, feature = "stage"))]
pub(super) fn scripted(text: &str) -> Value {
    let calls = |text: &str| -> Option<Vec<Value>> {
        let text = text.trim().trim_start_matches("```json");
        let read: Value = serde_json::from_str(text.trim_end_matches("```").trim()).ok()?;
        match read["changes"].as_array() {
            Some(all) => Some(all.clone()),
            None => read["tool"].is_string().then(|| vec![read]),
        }
    };
    let split = text.find("```json").or_else(|| text.rfind("\n{"));
    let (words, calls) = match (calls(text), split) {
        (Some(calls), _) => ("", calls),
        (None, Some(at)) => match calls(&text[at..]) {
            Some(calls) => (text[..at].trim_end(), calls),
            None => (text, Vec::new()),
        },
        (None, None) => (text, Vec::new()),
    };
    let calls: Vec<Value> = calls
        .iter()
        .flat_map(|call| {
            let args = match &call["args"] {
                Value::Array(all) => all.clone(),
                one => vec![one.clone()],
            };
            args.into_iter().map(|args| {
                json!({"id": malakt_core::new_id(), "type": "function", "function": {
                    "name": call["tool"], "arguments": args.to_string(),
                }})
            })
        })
        .collect();
    let mut message = json!({"role": "assistant", "content": words});
    if !calls.is_empty() {
        message["tool_calls"] = json!(calls);
    }
    json!({"choices": [{"finish_reason": "stop", "message": message}]})
}

#[cfg(test)]
pub(super) struct Played<F>(RefCell<F>);

#[cfg(test)]
pub(super) fn played<F>(send: F) -> Played<F>
where
    F: FnMut(&Values, &Value) -> Result<String>,
{
    Played(RefCell::new(send))
}

#[cfg(test)]
impl<F> hands::Reach for Played<F>
where
    F: FnMut(&Values, &Value) -> Result<String>,
{
    fn endpoint(&self, _: &Values, _: &str, _: Effort) -> Result<Endpoint> {
        Ok(practice())
    }

    fn send(&self, letter: &hands::Letter, _: &dyn Fn(&str)) -> Result<Value, String> {
        let said = (self.0.borrow_mut())(letter.values, letter.body);
        said.map(|text| scripted(&text))
            .map_err(|why| why.to_string())
    }
}

impl hands::Reach for Web<'_> {
    #[cfg(feature = "stage")]
    fn endpoint(&self, v: &Values, model: &str, effort: Effort) -> Result<Endpoint> {
        match crate::stage::plays(v) {
            true => Ok(practice()),
            false => services::destination(v, model, effort),
        }
    }

    fn send(&self, letter: &hands::Letter, says: &dyn Fn(&str)) -> Result<Value, String> {
        #[cfg(feature = "stage")]
        if let Some(reply) = crate::stage::reply(letter.values, letter.body, says) {
            return reply
                .map(|text| scripted(&text))
                .map_err(|why| why.to_string());
        }
        sent(self.place.as_ref(), self.agent, letter, says)
    }

    fn spent(&self, v: &Values, model: &str, tokens: Option<Tokens>) {
        usage::spent(self.place.as_ref(), v, model, tokens);
    }
}

struct Wired<'a> {
    place: Option<&'a agent::Place>,
    agent: &'a ureq::Agent,
    values: &'a Values,
    model: &'a str,
    effort: Effort,
    turns: &'a [Turn],
}

impl Line for Wired<'_> {
    fn service(&self) -> String {
        service(self.values)
    }

    fn seer(&self) -> Option<String> {
        seer(self.values, self.model)
    }

    fn see(&self, seer: &str, asked: &[Turn]) -> Result<(Wire, Value), String> {
        let endpoint = services::destination(self.values, seer, Effort::Default)
            .map_err(|why| why.to_string())?;
        let body = asked_to_see(seer, &endpoint, asked);
        let letter = hands::Letter {
            values: self.values,
            endpoint: &endpoint,
            body: &body,
            model: seer,
            effort: Effort::Default,
            turns: self.turns,
            turn: None,
        };
        let said = sent(self.place, self.agent, &letter, &|_| {})?;
        let tokens = malakt_ai::usage::tokens(endpoint.wire, &said);
        usage::spent(self.place, self.values, seer, tokens);
        Ok((endpoint.wire, said))
    }

    fn endpoint(&self) -> Result<Endpoint, String> {
        services::destination(self.values, self.model, self.effort).map_err(|why| why.to_string())
    }

    fn send(
        &self,
        endpoint: &Endpoint,
        body: &Value,
        on_text: &dyn Fn(&str),
    ) -> Result<Value, String> {
        let letter = hands::Letter {
            values: self.values,
            endpoint,
            body,
            model: self.model,
            effort: self.effort,
            turns: self.turns,
            turn: None,
        };
        sent(self.place, self.agent, &letter, on_text)
    }

    fn fresh_artifacts(&self, _: &[Turn]) -> Option<String> {
        None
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
            .context(say!("会話を読めませんでした。会話を開き直してください"))?;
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

pub(super) type Seers = fn(Provider, &str) -> Option<String>;

pub(super) fn seer(v: &Values, model: &str) -> Option<String> {
    seer_among(v, model, malakt_ai::inputs::seer)
}

pub(super) fn seer_among(v: &Values, model: &str, seers: Seers) -> Option<String> {
    let provider = v.get("provider").and_then(|id| Provider::parse(id))?;
    seers(provider, model)
}

pub(super) fn service(v: &Values) -> String {
    let provider = v.get("provider").and_then(|id| Provider::parse(id));
    provider.map_or_else(String::new, |p| p.label().to_owned())
}

pub(super) fn media(v: &Values, model: &str) -> Media {
    let provider = v.get("provider").and_then(|id| Provider::parse(id));
    provider.map_or(Media::All, |p| Media::for_model(p, model))
}

pub(super) fn stream(v: &Values) -> ChatStream {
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
) -> Result<String> {
    #[cfg(feature = "stage")]
    if let Some(reply) = crate::stage::reply(v, payload, &|_| {}) {
        return reply;
    }
    let script = Script::of(payload)?;
    let line = Wired {
        place,
        agent,
        values: v,
        model: payload["model"]
            .as_str()
            .context(say!("モデルを選択してください"))?,
        effort: effort(payload),
        turns: &script.turns,
    };
    let model = line.model;
    heard(&line, &script, v, payload, &|tokens| {
        usage::spent(place, v, model, tokens)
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
    spent: &dyn Fn(Option<Tokens>),
) -> Result<String> {
    let model = payload["model"].as_str().unwrap_or_default();
    let ask = Ask {
        model,
        effort: effort(payload),
        system: &script.system,
        tools: &[],
        plugins: &[],
        window: usage::seen_window(v, model),
        media: media(v, model),
        chat_stream: stream(v),
        show_writing: true,
    };
    let said = RefCell::new(String::new());
    let paid = Cell::new(None);
    let tell = |step: Step| match step {
        Step::Said { text, .. } => said.borrow_mut().push_str(&text),
        Step::Notice(why) => {
            let before = said.take();
            said.replace(format!("{before}\n{why}").trim().to_owned());
        }
        Step::Used(tokens) => paid.set(Some(tokens)),
        Step::Context { .. } => spent(paid.take()),
        Step::Sending
        | Step::Writing(_)
        | Step::Failed(_)
        | Step::Tool { .. }
        | Step::Choices(_)
        | Step::Title(_) => {}
    };
    match Talk::new(script.turns.clone()).round(&ask, line, &tell) {
        Ok(_) => {}
        Err(Halt::Stopped) => bail!(malakt_words::tell(STOPPED)),
        Err(Halt::Failed(why)) => bail!(malakt_ai::brief(&why).to_owned()),
    }
    let text = said.take();
    ensure!(!text.trim().is_empty(), malakt_words::tell(NO_TEXT));
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    const TEXT: &str = "吾輩は猫である。";

    #[test]
    fn a_persistent_request_is_waited_for_longer_than_a_streamed_one() {
        assert_eq!(wait_for(&json!({})), WHOLE);
        assert_eq!(wait_for(&json!({"stream": true})), STREAMED);
        let mut body = json!({"stream": true});
        malakt_ai::speed::Speed {
            fast: false,
            persistent: true,
        }
        .put(&mut body);
        assert_eq!(wait_for(&body), malakt_ai::speed::PERSISTENT_WAIT);
    }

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

    fn told(mock: &Mock) -> String {
        let payload = asked();
        let script = Script::of(&payload).unwrap();
        heard(mock, &script, &Values::new(), &payload, &|_| {}).unwrap()
    }

    #[test]
    fn a_long_answer_goes_on_where_it_was_cut_and_stays_one_message() {
        for streams in [true, false] {
            let mock = Mock {
                streams,
                answers: RefCell::new(
                    [part("名前は", "max_tokens"), part("まだ無い。", "end_turn")].into(),
                ),
                bodies: RefCell::default(),
            };
            assert_eq!(told(&mock), "名前はまだ無い。");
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
        assert_eq!(told(&mock), TEXT);
        let bodies = mock.bodies.borrow();
        assert_eq!(bodies[0]["output_config"]["effort"], "high");
        assert!(bodies[1].get("output_config").is_none());
    }
}
