use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use malakt_words::say;
use serde_json::{json, Value};

use crate::cursor::{fenced_calls, writing, Selection};
use crate::files::{self, SentImage};
use crate::wire::{Wire, IMAGES_UNSEEN};

// https://docs.grok.com/build/agents-window/cloud-agent/api/endpoints
pub const AGENTS_URL: &str = "https://api.cursor.com/v1/agents";

const CLOUD_NOTE: &str = "You are running in a remote cloud VM that cannot see or change the user's computer. File paths in this conversation are on the user's computer, not in your VM. Never use your own shell, file or other VM tools for the user's request, and never report work done in your VM as done. Only the app tools described below act on the user's computer; if they cannot do the request, say so. This overrides anything below about your own tools or working folder.\n\n";

const MORE_IMAGES: &str = "More images for the same message follow. Reply only with OK and wait.";
const MOST_IMAGES: usize = 5;
const IMAGE_BYTES: usize = 15 * 1024 * 1024;
const IMAGE_TYPES: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];
const TRIES: u32 = 3;
const LONGEST_WAIT: u64 = 60;
const BUSY_WAIT: u64 = 2;
const STEP: Duration = Duration::from_millis(200);
const POLL: Duration = Duration::from_secs(2);

pub struct Answered {
    pub status: u16,
    pub retry_after: Option<u64>,
    pub body: String,
}

pub trait Web: Send + Sync {
    fn call(
        &self,
        url: &str,
        headers: &[(&str, String)],
        body: Option<&Value>,
    ) -> Result<Answered, String>;

    fn listen(
        &self,
        url: &str,
        headers: &[(&str, String)],
        line: &mut dyn FnMut(&str) -> bool,
    ) -> Result<u16, String>;

    fn wait(&self, time: Duration) {
        std::thread::sleep(time);
    }
}

pub fn over_http() -> Arc<dyn Web> {
    Arc::new(crate::http::CursorWeb)
}

pub fn response(done: &Done) -> Result<Value, String> {
    let value = json!({"result": done.result, "session_id": done.agent});
    crate::wire::parse(Wire::Cursor, &value)?;
    Ok(value)
}

pub struct Ask<'a> {
    pub key: &'a str,
    pub model: Option<&'a Selection>,
    pub prompt: &'a str,
    pub agent: Option<&'a str>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Done {
    pub result: String,
    pub agent: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Failed {
    Refused(String),
    Broke(String),
    Stopped,
}

impl Failed {
    pub fn why(self) -> String {
        match self {
            Self::Refused(why) | Self::Broke(why) => why,
            Self::Stopped => say!("中止しました").into(),
        }
    }
}

struct Sending<'a> {
    agent: Option<&'a str>,
    last: bool,
    images: Vec<SentImage>,
}

struct Started {
    agent: String,
    run: String,
    last: bool,
    unseen: bool,
}

#[derive(Default)]
struct Heard {
    before: String,
    segment: String,
    shown: String,
    used_own_tools: bool,
    ended: Option<(String, Option<String>)>,
}

impl Heard {
    fn event(&mut self, name: &str, data: &Value) {
        let text = |key: &str| data.get(key).and_then(Value::as_str);
        match name {
            "assistant" => {
                let more = text("text").unwrap_or_default();
                self.segment.push_str(more);
                self.shown.push_str(more);
            }
            "tool_call" if text("status") == Some("running") => {
                self.used_own_tools = true;
                self.before.push_str(&self.segment);
                self.segment.clear();
            }
            "result" => {
                let status = text("status").unwrap_or_default().to_owned();
                self.ended = Some((status, text("text").map(str::to_owned)));
            }
            _ => {}
        }
    }

    fn reply(&self, result: Option<&str>) -> String {
        let last = result
            .filter(|text| !text.is_empty())
            .unwrap_or(&self.segment);
        match self.used_own_tools {
            true => format!("{}{last}", fenced_calls(&self.before)),
            false => last.to_owned(),
        }
    }
}

pub fn answer(
    web: &dyn Web,
    ask: &Ask<'_>,
    cancelled: &AtomicBool,
    on_text: &dyn Fn(&str),
) -> Result<Done, Failed> {
    let headers = [
        (
            "authorization",
            format!("Basic {}", STANDARD.encode(format!("{}:", ask.key))),
        ),
        ("accept", "application/json".to_owned()),
    ];
    let mut agent = ask.agent.map(str::to_owned);
    if let Some(agent) = &agent {
        shelve(web, &headers, agent, "unarchive");
    }
    let done = turns(web, &headers, ask, &mut agent, cancelled, on_text);
    if let Some(agent) = &agent {
        shelve(web, &headers, agent, "archive");
    }
    done
}

fn shelve(web: &dyn Web, headers: &[(&str, String)], agent: &str, how: &str) {
    let url = format!("{AGENTS_URL}/{agent}/{how}");
    let _kept_slot_frees_itself = web.call(&url, headers, Some(&json!({})));
}

fn turns(
    web: &dyn Web,
    headers: &[(&str, String)],
    ask: &Ask<'_>,
    agent: &mut Option<String>,
    cancelled: &AtomicBool,
    on_text: &dyn Fn(&str),
) -> Result<Done, Failed> {
    let mut images = images_of(ask.prompt);
    let mut unseen = false;
    loop {
        let last = images.len() <= MOST_IMAGES;
        let now: Vec<SentImage> = images.drain(..images.len().min(MOST_IMAGES)).collect();
        let turn = Sending {
            agent: agent.as_deref(),
            last,
            images: now,
        };
        let started = start(web, headers, ask, turn, cancelled)?;
        *agent = Some(started.agent.clone());
        if started.unseen {
            unseen = true;
            images.clear();
        }
        let run = format!("{AGENTS_URL}/{}/runs/{}", started.agent, started.run);
        let silent = |_: &str| {};
        let tell: &dyn Fn(&str) = if started.last { on_text } else { &silent };
        let heard = follow(web, headers, &run, cancelled, tell)?;
        let (status, result) = heard
            .ended
            .clone()
            .ok_or_else(|| Failed::Broke(cut_off()))?;
        if status != "FINISHED" {
            return Err(Failed::Broke(crate::fault(&cut_off(), status)));
        }
        if !started.last {
            continue;
        }
        let mut reply = heard.reply(result.as_deref());
        if unseen {
            reply.insert_str(0, IMAGES_UNSEEN);
        }
        return Ok(Done {
            result: reply,
            agent: started.agent,
        });
    }
}

fn cut_off() -> String {
    say!("Grok Build の返事が途中で終わりました。もう一度送ってください。").into()
}

pub(crate) fn images_of(prompt: &str) -> Vec<SentImage> {
    let mut images = files::sent_images(prompt);
    images.retain(|image| IMAGE_TYPES.contains(&image.mime) && image.bytes.len() <= IMAGE_BYTES);
    images
}

fn body_of(ask: &Ask<'_>, turn: &Sending<'_>) -> Value {
    let note = if turn.agent.is_none() { CLOUD_NOTE } else { "" };
    let text = match (turn.last, turn.images.is_empty()) {
        (false, _) => MORE_IMAGES.to_owned(),
        (true, true) => files::without_sent_images(ask.prompt),
        (true, false) => ask.prompt.to_owned(),
    };
    let mut prompt = json!({"text": format!("{note}{text}")});
    if !turn.images.is_empty() {
        let images: Vec<Value> = turn
            .images
            .iter()
            .map(|image| json!({"data": STANDARD.encode(&image.bytes), "mimeType": image.mime}))
            .collect();
        prompt["images"] = Value::Array(images);
    }
    let mut body = json!({ "prompt": prompt });
    if turn.agent.is_none() {
        body["name"] = json!("Malakt Mahoz");
        if let Some(model) = ask.model.filter(|model| !model.id.is_empty()) {
            body["model"] = json!({"id": model.id});
            if !model.params.is_empty() {
                body["model"]["params"] = json!(model.params);
            }
        }
    }
    body
}

fn pause(web: &dyn Web, time: Duration, cancelled: &AtomicBool) -> Result<(), Failed> {
    let mut left = time;
    while !left.is_zero() {
        if cancelled.load(Ordering::Relaxed) {
            return Err(Failed::Stopped);
        }
        let step = left.min(STEP);
        web.wait(step);
        left -= step;
    }
    Ok(())
}

fn start(
    web: &dyn Web,
    headers: &[(&str, String)],
    ask: &Ask<'_>,
    mut turn: Sending<'_>,
    cancelled: &AtomicBool,
) -> Result<Started, Failed> {
    let url = match turn.agent {
        Some(agent) => format!("{AGENTS_URL}/{agent}/runs"),
        None => AGENTS_URL.to_owned(),
    };
    let mut unseen = false;
    let mut tries = 0;
    let mut plain = false;
    loop {
        if cancelled.load(Ordering::Relaxed) {
            return Err(Failed::Stopped);
        }
        let mut body = body_of(ask, &turn);
        let model = body.get_mut("model").and_then(Value::as_object_mut);
        if let Some(model) = model.filter(|_| plain) {
            model.remove("params");
        }
        let answered = web
            .call(&url, headers, Some(&body))
            .map_err(Failed::Refused)?;
        tries += 1;
        let status = answered.status;
        if (200..300).contains(&status) {
            let value: Value = serde_json::from_str(&answered.body)
                .map_err(|e| Failed::Broke(crate::reply::unreadable(e)))?;
            let run = value["run"]["id"].as_str();
            let agent = turn.agent.or_else(|| value["agent"]["id"].as_str());
            let (Some(run), Some(agent)) = (run, agent) else {
                return Err(Failed::Broke(crate::reply::unreadable(&answered.body)));
            };
            return Ok(Started {
                agent: agent.to_owned(),
                run: run.to_owned(),
                last: turn.last,
                unseen,
            });
        }
        if status == 429 && tries < TRIES {
            let wait = answered.retry_after.unwrap_or(LONGEST_WAIT);
            pause(web, Duration::from_secs(wait.min(LONGEST_WAIT)), cancelled)?;
            continue;
        }
        if status == 409 && code_of(&answered.body) == "agent_busy" && tries < TRIES {
            pause(web, Duration::from_secs(BUSY_WAIT), cancelled)?;
            continue;
        }
        if status >= 500 && tries < TRIES {
            pause(web, Duration::from_secs(BUSY_WAIT), cancelled)?;
            continue;
        }
        let params = body["model"]["params"].is_array();
        if status == 400 && params && refuses_model(&answered.body) {
            plain = true;
            continue;
        }
        if !turn.images.is_empty() && files::refuses_images(&answered.body) {
            turn.images.clear();
            turn.last = true;
            unseen = true;
            continue;
        }
        return Err(Failed::Refused(refusal(status, &answered.body)));
    }
}

fn code_of(body: &str) -> String {
    let value: Value = serde_json::from_str(body).unwrap_or_default();
    value["error"]["code"]
        .as_str()
        .or_else(|| value["code"].as_str())
        .unwrap_or_default()
        .to_owned()
}

fn refuses_model(body: &str) -> bool {
    matches!(code_of(body).as_str(), "invalid_model" | "validation_error")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Denial {
    Key,
    PlanRequired,
    Disabled,
    UsageLimit,
    Busy,
    Model,
    RateLimit,
    TooLong,
    RepoLess,
    Rejected,
    Server,
    Other(u16),
}

impl Denial {
    fn of(status: u16, body: &str) -> Self {
        match code_of(body).as_str() {
            _ if status == 401 => Self::Key,
            "plan_required" => Self::PlanRequired,
            "feature_unavailable" => Self::Disabled,
            "usage_limit_exceeded" => Self::UsageLimit,
            "agent_busy" => Self::Busy,
            "invalid_model" => Self::Model,
            _ if status == 429 => Self::RateLimit,
            _ if status == 413 => Self::TooLong,
            _ if status == 400 && body.to_ascii_lowercase().contains("repo") => Self::RepoLess,
            _ if status == 400 => Self::Rejected,
            _ if status >= 500 => Self::Server,
            _ => Self::Other(status),
        }
    }

    pub fn headline(self) -> std::borrow::Cow<'static, str> {
        match self {
            Self::Key => say!("Grok Build の API キーが正しくありません。cursor.com/dashboard で作り直して「設定」に入れてください。").into(),
            Self::PlanRequired => say!("Grok Build の無料プランではクラウドエージェントを使えません。cursor.com/dashboard で有料プランにしてください。").into(),
            Self::Disabled => {
                say!("Grok Build のクラウドエージェントが無効です。cursor.com/dashboard で有効にするか、チームの管理者に依頼してください。").into()
            }
            Self::UsageLimit => say!("Grok Build の利用の上限に達しました。cursor.com/dashboard で上限を確認してください。").into(),
            Self::Busy => say!("Grok Build で前の返事がまだ中止されていません。少し待ってから送ってください。").into(),
            Self::Model => say!("Grok Build でこのモデルを使えません。別のモデルを選んでください。").into(),
            Self::RateLimit => say!("Grok Build の利用の上限に達しました。時間をおいて送ってください。").into(),
            Self::TooLong => malakt_words::tell(crate::compact::TOO_LONG).into(),
            Self::RepoLess => {
                say!("リポジトリなしのクラウドエージェントが無効です。cursor.com/dashboard で有効にするか管理者に依頼し、リポジトリ限定でない API キーを使ってください。").into()
            }
            Self::Rejected => say!("Grok Build が送信を受け付けませんでした。クラウドエージェントの同時実行の上限なら、約 10 分で空きます。").into(),
            Self::Server => say!("Grok Build のサーバーが応答できませんでした。少し待ってから送ってください。").into(),
            Self::Other(status) => say!("Grok Build が送信を受け付けませんでした。エラー番号は {status} です。別のモデルかサービスで送ってください。", status = status).into(),
        }
    }

    pub fn shows(self, error: &str) -> bool {
        crate::brief(error).starts_with(&*self.headline())
    }
}

pub fn refusal(status: u16, body: &str) -> String {
    let value: Value = serde_json::from_str(body).unwrap_or_default();
    let detail = value["error"]["message"]
        .as_str()
        .or_else(|| value["message"].as_str())
        .map(str::to_owned)
        .unwrap_or_else(|| body.chars().take(300).collect());
    let large = if status == 413 {
        " request_too_large"
    } else {
        ""
    };
    crate::fault(
        &Denial::of(status, body).headline(),
        format!("{status} {detail}{large}"),
    )
}

fn follow(
    web: &dyn Web,
    headers: &[(&str, String)],
    run: &str,
    cancelled: &AtomicBool,
    on_text: &dyn Fn(&str),
) -> Result<Heard, Failed> {
    let mut heard = Heard::default();
    let mut name = String::new();
    let mut shown = String::new();
    let streamed = [
        headers[0].clone(),
        ("accept", "text/event-stream".to_owned()),
    ];
    let (listened, stopped) = stopping(web, headers, run, cancelled, || {
        web.listen(&format!("{run}/stream"), &streamed, &mut |line| {
            if let Some(event) = line.strip_prefix("event:") {
                name = event.trim().to_owned();
            } else if let Some(data) = line.strip_prefix("data:") {
                let data: Value = serde_json::from_str(data.trim()).unwrap_or_default();
                heard.event(&name, &data);
                let now = writing(&heard.shown);
                if now != shown {
                    on_text(&now);
                    shown = now;
                }
            }
            heard.ended.is_none() && !cancelled.load(Ordering::Relaxed)
        })
    });
    let finished = matches!(&heard.ended, Some((status, _)) if status == "FINISHED");
    if stopped && !finished {
        return Err(Failed::Stopped);
    }
    if heard.ended.is_none() {
        poll(web, headers, run, cancelled, &mut heard, listened.err())?;
    }
    Ok(heard)
}

fn stopping<T>(
    web: &dyn Web,
    headers: &[(&str, String)],
    run: &str,
    cancelled: &AtomicBool,
    listen: impl FnOnce() -> T,
) -> (T, bool) {
    let over = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let watching = scope.spawn(|| {
            while !over.load(Ordering::Acquire) {
                if cancelled.load(Ordering::Relaxed) {
                    let _stopping = web.call(&format!("{run}/cancel"), headers, Some(&json!({})));
                    return true;
                }
                std::thread::park_timeout(STEP);
            }
            false
        });
        let heard = listen();
        over.store(true, Ordering::Release);
        watching.thread().unpark();
        (heard, watching.join().unwrap_or(false))
    })
}

fn poll(
    web: &dyn Web,
    headers: &[(&str, String)],
    run: &str,
    cancelled: &AtomicBool,
    heard: &mut Heard,
    lost: Option<String>,
) -> Result<(), Failed> {
    let mut failed = 0;
    loop {
        if cancelled.load(Ordering::Relaxed) {
            let _stopping = web.call(&format!("{run}/cancel"), headers, Some(&json!({})));
            return Err(Failed::Stopped);
        }
        let answered = web.call(run, headers, None);
        let value = answered.ok().and_then(|answered| {
            (200..300)
                .contains(&answered.status)
                .then(|| serde_json::from_str::<Value>(&answered.body).ok())
                .flatten()
        });
        match value {
            Some(value) => {
                failed = 0;
                let status = value["status"].as_str().unwrap_or_default();
                if ["FINISHED", "ERROR", "CANCELLED", "EXPIRED"].contains(&status) {
                    let result = value["result"].as_str().map(str::to_owned);
                    heard.ended = Some((status.to_owned(), result));
                    return Ok(());
                }
            }
            None => {
                failed += 1;
                if failed >= TRIES {
                    return Err(Failed::Broke(lost.unwrap_or_else(cut_off)));
                }
            }
        }
        match pause(web, POLL, cancelled) {
            Ok(()) | Err(Failed::Stopped) => {}
            Err(other) => return Err(other),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::Mutex;

    type Called = (String, Option<Value>);

    #[derive(Default)]
    struct Fake {
        answers: Mutex<VecDeque<(u16, String)>>,
        stream: Vec<String>,
        called: Mutex<Vec<Called>>,
    }

    impl Fake {
        fn new(answers: &[(u16, Value)], stream: &[(&str, Value)]) -> Self {
            Self {
                answers: Mutex::new(
                    answers
                        .iter()
                        .map(|(status, body)| (*status, body.to_string()))
                        .collect(),
                ),
                stream: stream
                    .iter()
                    .flat_map(|(name, data)| [format!("event: {name}"), format!("data: {data}")])
                    .collect(),
                called: Mutex::default(),
            }
        }

        fn called(&self) -> Vec<Called> {
            self.called.lock().unwrap().clone()
        }
    }

    impl Web for Fake {
        fn call(
            &self,
            url: &str,
            _: &[(&str, String)],
            body: Option<&Value>,
        ) -> Result<Answered, String> {
            let call = (url.to_owned(), body.cloned());
            self.called.lock().unwrap().push(call);
            let (status, body) = self.answers.lock().unwrap().pop_front().ok_or("k3v8q7xk")?;
            Ok(Answered {
                status,
                retry_after: Some(1),
                body,
            })
        }

        fn listen(
            &self,
            _: &str,
            _: &[(&str, String)],
            line: &mut dyn FnMut(&str) -> bool,
        ) -> Result<u16, String> {
            for text in &self.stream {
                if !line(text) {
                    break;
                }
            }
            Ok(200)
        }

        fn wait(&self, _: Duration) {}
    }

    fn created() -> (u16, Value) {
        (
            200,
            json!({"agent": {"id": "bc-q7"}, "run": {"id": "run-k3"}}),
        )
    }

    fn finished(text: &str) -> (&'static str, Value) {
        ("result", json!({"status": "FINISHED", "text": text}))
    }

    fn send(web: &Fake, agent: Option<&str>) -> (Result<Done, Failed>, Vec<String>) {
        let model = Selection {
            id: "q7xk2mvp".into(),
            params: vec![crate::control::Param::new("effort", "high")],
        };
        let ask = Ask {
            key: "k3v8q7xk",
            model: Some(&model),
            prompt: "吾輩は猫である。",
            agent,
        };
        let shown = Mutex::new(Vec::new());
        let done = answer(web, &ask, &AtomicBool::new(false), &|text| {
            shown.lock().unwrap().push(text.to_owned());
        });
        (done, shown.into_inner().unwrap())
    }

    #[test]
    fn a_new_chat_creates_an_agent_and_shows_the_reply_as_it_arrives() {
        let web = Fake::new(
            &[created()],
            &[
                ("assistant", json!({"text": "名前は"})),
                ("assistant", json!({"text": "まだ無い。"})),
                finished("名前はまだ無い。"),
            ],
        );
        let (done, shown) = send(&web, None);
        assert_eq!(
            done,
            Ok(Done {
                result: "名前はまだ無い。".into(),
                agent: "bc-q7".into()
            })
        );
        assert_eq!(shown, ["名前は", "名前はまだ無い。"]);
        let (url, body) = web.called().remove(0);
        let body = body.unwrap();
        assert_eq!(url, AGENTS_URL);
        assert_eq!(
            body["model"],
            json!({"id": "q7xk2mvp", "params": [{"id": "effort", "value": "high"}]})
        );
        let text = body["prompt"]["text"].as_str().unwrap();
        assert!(text.starts_with(CLOUD_NOTE) && text.ends_with("吾輩は猫である。"));
        assert!(body.get("repos").is_none());
    }

    #[test]
    fn a_follow_up_goes_to_the_same_agent_without_the_note() {
        let unarchived = (200, json!({"id": "bc-q7"}));
        let run = (200, json!({"run": {"id": "run-k3"}}));
        let web = Fake::new(&[unarchived, run], &[finished("x")]);
        let (done, _) = send(&web, Some("bc-q7"));
        assert_eq!(done.unwrap().agent, "bc-q7");
        let called = web.called();
        assert_eq!(called[0].0, format!("{AGENTS_URL}/bc-q7/unarchive"));
        assert_eq!(called[2].0, format!("{AGENTS_URL}/bc-q7/archive"));
        let (url, body) = called[1].clone();
        assert_eq!(url, format!("{AGENTS_URL}/bc-q7/runs"));
        assert_eq!(
            body.unwrap(),
            json!({"prompt": {"text": "吾輩は猫である。"}})
        );
    }

    #[test]
    fn app_tool_calls_written_before_cursors_own_tools_are_kept() {
        let call = "```malakt-tool\n{\"name\": \"list_tasks\"}\n```";
        let web = Fake::new(
            &[created()],
            &[
                ("assistant", json!({"text": format!("a\n{call}")})),
                ("tool_call", json!({"status": "running"})),
                ("assistant", json!({"text": "b"})),
                finished("b"),
            ],
        );
        let (done, _) = send(&web, None);
        assert_eq!(done.unwrap().result, format!("{call}\nb"));
    }

    #[test]
    fn a_stream_that_ends_early_is_read_from_the_run() {
        let running = (200, json!({"status": "RUNNING"}));
        let ended = (200, json!({"status": "FINISHED", "result": "x"}));
        let web = Fake::new(&[created(), running, ended], &[]);
        let (done, _) = send(&web, None);
        assert_eq!(done.unwrap().result, "x");
        assert_eq!(web.called()[2].0, format!("{AGENTS_URL}/bc-q7/runs/run-k3"));
    }

    #[test]
    fn stopping_cancels_the_run() {
        let web = Fake::new(&[created()], &[("assistant", json!({"text": "a"}))]);
        let ask = Ask {
            key: "k3v8q7xk",
            model: None,
            prompt: "吾輩は猫である。",
            agent: None,
        };
        let stop = AtomicBool::new(false);
        let done = answer(&web, &ask, &stop, &|_| stop.store(true, Ordering::Relaxed));
        assert_eq!(done, Err(Failed::Stopped));
        let urls: Vec<String> = web.called().into_iter().map(|(url, _)| url).collect();
        assert_eq!(
            urls[1..],
            [
                format!("{AGENTS_URL}/bc-q7/runs/run-k3/cancel"),
                format!("{AGENTS_URL}/bc-q7/archive"),
            ]
        );
    }

    #[test]
    fn the_message_after_a_stopped_reply_is_answered() {
        let stopped = Fake::new(&[created()], &[("assistant", json!({"text": "a"}))]);
        let ask = Ask {
            key: "k3v8q7xk",
            model: None,
            prompt: "吾輩は猫である。",
            agent: None,
        };
        let stop = AtomicBool::new(false);
        let done = answer(&stopped, &ask, &stop, &|_| {
            stop.store(true, Ordering::Relaxed)
        });
        assert_eq!(done, Err(Failed::Stopped));
        let web = Fake::new(&[created()], &[finished("x")]);
        assert_eq!(send(&web, None).0.unwrap().result, "x");
    }

    struct Idle {
        fake: Fake,
        stop: AtomicBool,
        ended: (Mutex<bool>, std::sync::Condvar),
    }

    impl Web for Idle {
        fn call(
            &self,
            url: &str,
            headers: &[(&str, String)],
            body: Option<&Value>,
        ) -> Result<Answered, String> {
            if url.ends_with("/cancel") {
                *self.ended.0.lock().unwrap() = true;
                self.ended.1.notify_all();
            }
            self.fake.call(url, headers, body)
        }

        fn listen(
            &self,
            _: &str,
            _: &[(&str, String)],
            _: &mut dyn FnMut(&str) -> bool,
        ) -> Result<u16, String> {
            self.stop.store(true, Ordering::Relaxed);
            let ended = self.ended.0.lock().unwrap();
            let limit = Duration::from_secs(2);
            let (ended, _) = self
                .ended
                .1
                .wait_timeout_while(ended, limit, |ended| !*ended)
                .unwrap();
            assert!(*ended);
            Ok(200)
        }
    }

    #[test]
    fn stopping_cancels_a_run_whose_stream_says_nothing() {
        let web = Idle {
            fake: Fake::new(&[created()], &[]),
            stop: AtomicBool::new(false),
            ended: Default::default(),
        };
        let ask = Ask {
            key: "k3v8q7xk",
            model: None,
            prompt: "吾輩は猫である。",
            agent: None,
        };
        let done = answer(&web, &ask, &web.stop, &|_| {});
        assert_eq!(done, Err(Failed::Stopped));
    }

    #[test]
    fn a_refusal_says_why_in_a_short_line() {
        let body = json!({"error": {"code": "plan_required", "message": "q7xk2mvp"}});
        let web = Fake::new(&[(403, body)], &[]);
        let (done, _) = send(&web, None);
        let why = match done {
            Err(Failed::Refused(why)) => why,
            other => panic!("{other:?}"),
        };
        assert!(Denial::PlanRequired.shows(&why), "{why}");
        assert!(why.ends_with("403 q7xk2mvp"), "{why}");
    }

    #[test]
    fn more_images_than_one_run_takes_are_sent_in_turn() {
        let dir = tempfile::tempdir().unwrap();
        let shelf = crate::files::Shelf::new(dir.path().to_owned());
        let parts: Vec<_> = (1..=6)
            .map(|n| {
                let mut bytes = std::io::Cursor::new(Vec::new());
                image::RgbImage::new(n, n)
                    .write_to(&mut bytes, image::ImageFormat::Png)
                    .unwrap();
                shelf.put("q7xk2mvp.png", bytes.into_inner()).unwrap()
            })
            .collect();
        let prompt = files::describe(&parts, &[true; 6], true);
        let again = (200, json!({"run": {"id": "run-k3"}}));
        let web = Fake::new(&[created(), again], &[finished("x")]);
        let ask = Ask {
            key: "k3v8q7xk",
            model: None,
            prompt: &prompt,
            agent: None,
        };
        answer(&web, &ask, &AtomicBool::new(false), &|_| {}).unwrap();
        let sent: Vec<usize> = web
            .called()
            .iter()
            .take(2)
            .map(|(_, body)| body.as_ref().unwrap()["prompt"]["images"].as_array())
            .map(|images| images.map_or(0, Vec::len))
            .collect();
        assert_eq!(sent, [5, 1]);
    }

    #[test]
    fn a_server_error_is_sent_again() {
        let web = Fake::new(&[(503, json!({})), created()], &[finished("x")]);
        let (done, _) = send(&web, None);
        assert_eq!(done.unwrap().result, "x");
    }

    #[test]
    fn a_new_agent_refusing_the_model_settings_is_asked_without_them() {
        let refused = json!({"error": {"code": "invalid_model"}});
        let web = Fake::new(&[(400, refused), created()], &[finished("x")]);
        let (done, _) = send(&web, None);
        assert_eq!(done.unwrap().result, "x");
        let model = web.called().remove(1).1.unwrap()["model"].clone();
        assert_eq!(model, json!({"id": "q7xk2mvp"}));
    }

    #[test]
    fn a_rate_limit_is_waited_out() {
        let web = Fake::new(&[(429, json!({})), created()], &[finished("x")]);
        let (done, _) = send(&web, None);
        assert_eq!(done.unwrap().result, "x");
        assert_eq!(web.called().len(), 3);
    }
}
