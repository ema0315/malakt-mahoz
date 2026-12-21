use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::provider::CatalogModel;
use crate::shell::{self, Event, Follow, Shell, Spec};

pub const PROTOCOL_VERSION: u64 = 1;
pub const MODELS_WAIT: Duration = Duration::from_secs(60);
const AUTH_REQUIRED: i64 = -32000;
const METHOD_NOT_FOUND: i64 = -32601;
const MODEL: &str = "model";
const THOUGHT_LEVEL: &str = "thought_level";

#[derive(Debug, Clone, PartialEq, Eq)]
enum Goal {
    Reply {
        prompt: String,
        model: String,
        effort: Option<String>,
    },
    Models,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Init,
    New,
    Set,
    Prompt,
    Done,
}

#[derive(Debug, Clone)]
pub struct Turn {
    name: String,
    cwd: String,
    goal: Goal,
    step: Step,
    waiting: u64,
    next_id: u64,
    session: String,
    options: Vec<Value>,
    legacy: Option<Value>,
    model_set: bool,
    effort_set: bool,
    text: String,
    calls: String,
    used_own_tools: bool,
    outcome: Option<Result<String, String>>,
    models: Vec<CatalogModel>,
    writes: Vec<String>,
}

impl Turn {
    pub fn reply(
        name: &str,
        cwd: &Path,
        prompt: String,
        model: &str,
        effort: Option<&str>,
    ) -> Self {
        Self::new(
            name,
            cwd,
            Goal::Reply {
                prompt,
                model: model.to_owned(),
                effort: effort.map(str::to_owned),
            },
        )
    }

    pub fn models(name: &str, cwd: &Path) -> Self {
        Self::new(name, cwd, Goal::Models)
    }

    fn new(name: &str, cwd: &Path, goal: Goal) -> Self {
        Self {
            name: name.to_owned(),
            cwd: cwd.display().to_string(),
            goal,
            step: Step::Init,
            waiting: 0,
            next_id: 1,
            session: String::new(),
            options: Vec::new(),
            legacy: None,
            model_set: false,
            effort_set: false,
            text: String::new(),
            calls: String::new(),
            used_own_tools: false,
            outcome: None,
            models: Vec::new(),
            writes: Vec::new(),
        }
    }

    pub fn opening(&self) -> String {
        json!({
            "jsonrpc": "2.0",
            "id": 0,
            "method": "initialize",
            "params": {
                "protocolVersion": PROTOCOL_VERSION,
                "clientCapabilities": {
                    "fs": {"readTextFile": false, "writeTextFile": false},
                    "terminal": false
                },
                "clientInfo": {
                    "name": "malakt-mahoz",
                    "title": "Malakt Mahoz",
                    "version": env!("CARGO_PKG_VERSION")
                }
            }
        })
        .to_string()
    }

    pub fn outcome(&self) -> Option<&Result<String, String>> {
        self.outcome.as_ref()
    }

    pub fn listed(&self) -> &[CatalogModel] {
        &self.models
    }

    fn ask(&mut self, method: &str, params: Value) {
        self.waiting = self.next_id;
        self.next_id += 1;
        self.writes.push(
            json!({"jsonrpc": "2.0", "id": self.waiting, "method": method, "params": params})
                .to_string(),
        );
    }

    fn answer(&mut self, id: &Value, result: Value) {
        self.writes
            .push(json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string());
    }

    fn refuse(&mut self, id: &Value, method: &str) {
        self.writes.push(
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": {"code": METHOD_NOT_FOUND, "message": format!("{method} is not supported")}
            })
            .to_string(),
        );
    }

    fn fail(&mut self, error: String) {
        self.step = Step::Done;
        self.outcome = Some(Err(error));
    }

    fn failed_call(&self, error: &Value, headline: &str) -> String {
        if error.get("code").and_then(Value::as_i64) == Some(AUTH_REQUIRED) {
            return format!(
                "{} にサインインしていません。ターミナルで {} を開いてサインインしてください",
                self.name, self.name
            );
        }
        let message = error
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let detail = error
            .get("data")
            .map(|data| match data {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            })
            .unwrap_or_default();
        crate::fault(headline, format!("{message} {detail}").trim())
    }

    fn option(&self, category: &str) -> Option<&Value> {
        self.options
            .iter()
            .find(|option| option.get("category").and_then(Value::as_str) == Some(category))
    }

    fn advance(&mut self) {
        let Goal::Reply {
            prompt,
            model,
            effort,
        } = self.goal.clone()
        else {
            return;
        };
        if !self.model_set {
            self.model_set = true;
            if !model.is_empty() {
                if let Some(option) = self.option(MODEL).cloned() {
                    if current(&option) != model {
                        if !values(&option).iter().any(|(value, _)| *value == model) {
                            return self.fail(format!(
                                "{} に {model} というモデルがありません。モデルを選び直してください",
                                self.name
                            ));
                        }
                        return self.set_option(&option, &model);
                    }
                } else if let Some(legacy) = self.legacy.clone() {
                    let listed = legacy_models(&legacy);
                    if legacy["currentModelId"].as_str() != Some(model.as_str()) {
                        if !listed.iter().any(|(id, _)| *id == model) {
                            return self.fail(format!(
                                "{} に {model} というモデルがありません。モデルを選び直してください",
                                self.name
                            ));
                        }
                        self.step = Step::Set;
                        let session = self.session.clone();
                        return self.ask(
                            "session/set_model",
                            json!({"sessionId": session, "modelId": model}),
                        );
                    }
                } else {
                    return self.fail(format!(
                        "{} はモデルを選べません。モデルを空にしてください",
                        self.name
                    ));
                }
            }
        }
        if !self.effort_set {
            self.effort_set = true;
            if let (Some(effort), Some(option)) = (effort, self.option(THOUGHT_LEVEL).cloned()) {
                if current(&option) != effort
                    && values(&option).iter().any(|(value, _)| *value == effort)
                {
                    return self.set_option(&option, &effort);
                }
            }
        }
        self.step = Step::Prompt;
        let session = self.session.clone();
        self.ask(
            "session/prompt",
            json!({"sessionId": session, "prompt": [{"type": "text", "text": prompt}]}),
        );
    }

    fn set_option(&mut self, option: &Value, value: &str) {
        self.step = Step::Set;
        let session = self.session.clone();
        self.ask(
            "session/set_config_option",
            json!({"sessionId": session, "configId": option["id"], "value": value}),
        );
    }

    fn reply_text(&self) -> String {
        if self.used_own_tools {
            format!("{}{}", self.calls, self.text)
        } else {
            self.text.clone()
        }
    }

    fn respond(&mut self, message: &Value) {
        let error = message.get("error");
        let result = message.get("result").cloned().unwrap_or(Value::Null);
        match self.step {
            Step::Init => {
                if let Some(error) = error {
                    let text =
                        self.failed_call(error, &format!("{} を始められませんでした。", self.name));
                    return self.fail(text);
                }
                let version = result["protocolVersion"].as_u64();
                if version != Some(PROTOCOL_VERSION) {
                    return self.fail(format!(
                        "{} の ACP の版 {} には対応していません",
                        self.name,
                        version.map_or_else(|| "不明".to_owned(), |v| v.to_string())
                    ));
                }
                self.step = Step::New;
                let cwd = self.cwd.clone();
                self.ask("session/new", json!({"cwd": cwd, "mcpServers": []}));
            }
            Step::New => {
                if let Some(error) = error {
                    let text = self.failed_call(
                        error,
                        &format!("{} の会話を始められませんでした。", self.name),
                    );
                    return self.fail(text);
                }
                let Some(session) = result["sessionId"].as_str() else {
                    return self.fail(format!("{} から会話の ID が届きませんでした", self.name));
                };
                self.session = session.to_owned();
                self.options = result["configOptions"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
                self.legacy = result.get("models").filter(|m| m.is_object()).cloned();
                if self.goal == Goal::Models {
                    self.models = self.catalog();
                    self.step = Step::Done;
                    self.outcome = Some(Ok(String::new()));
                    return;
                }
                self.advance();
            }
            Step::Set => {
                if let Some(error) = error {
                    let text = self.failed_call(
                        error,
                        &format!("{} の設定を変えられませんでした。", self.name),
                    );
                    return self.fail(text);
                }
                if let Some(options) = result["configOptions"].as_array() {
                    self.options = options.clone();
                }
                self.advance();
            }
            Step::Prompt => {
                if let Some(error) = error {
                    let text = self.failed_call(
                        error,
                        &format!("{} から返事を受け取れませんでした。", self.name),
                    );
                    return self.fail(text);
                }
                match result["stopReason"].as_str() {
                    Some("refusal") => self.fail(format!("{} が返事を断りました", self.name)),
                    Some("cancelled") => self.fail(format!("{} が返事を止めました", self.name)),
                    _ => {
                        self.step = Step::Done;
                        self.outcome = Some(Ok(self.reply_text()));
                    }
                }
            }
            Step::Done => {}
        }
    }

    fn update(&mut self, update: &Value) -> bool {
        match update["sessionUpdate"].as_str() {
            Some("agent_message_chunk") => {
                if let Some(text) = update["content"]["text"].as_str() {
                    self.text.push_str(text);
                }
                false
            }
            Some("agent_thought_chunk") => false,
            Some("tool_call") => {
                self.used_own_tools = true;
                self.calls
                    .push_str(&crate::cursor::fenced_calls(&self.text));
                self.text.clear();
                true
            }
            Some("config_option_update") => {
                if let Some(options) = update["configOptions"].as_array() {
                    self.options = options.clone();
                }
                true
            }
            _ => true,
        }
    }

    fn permission(&mut self, id: &Value, params: &Value) {
        let reading = params["toolCall"]["kind"].as_str() == Some("read");
        let kinds: &[&str] = if reading {
            &["allow_once", "allow_always"]
        } else {
            &["reject_once", "reject_always"]
        };
        let options = params["options"].as_array().cloned().unwrap_or_default();
        let picked = kinds.iter().find_map(|kind| {
            options
                .iter()
                .find(|option| option["kind"].as_str() == Some(kind))
                .and_then(|option| option["optionId"].as_str())
        });
        let outcome = match picked {
            Some(id) => json!({"outcome": "selected", "optionId": id}),
            None => json!({"outcome": "cancelled"}),
        };
        self.answer(id, json!({"outcome": outcome}));
    }

    fn catalog(&self) -> Vec<CatalogModel> {
        let efforts: Vec<String> = self
            .option(THOUGHT_LEVEL)
            .map(values)
            .unwrap_or_default()
            .into_iter()
            .map(|(value, _)| value)
            .filter(|value| value != "default")
            .collect();
        let listed = match self.option(MODEL) {
            Some(option) => values(option),
            None => self.legacy.as_ref().map(legacy_models).unwrap_or_default(),
        };
        listed
            .into_iter()
            .map(|(id, name)| CatalogModel {
                id,
                name: Some(name).filter(|n| !n.is_empty()),
                api: None,
                efforts: efforts.clone(),
                tools: None,
                vision: None,
                context: None,
                cursor: None,
            })
            .collect()
    }
}

impl Follow for Turn {
    fn line(&mut self, line: &str) -> bool {
        let line = line.trim().trim_start_matches('\u{feff}');
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            return true;
        };
        let id = message.get("id").cloned();
        match (message.get("method").and_then(Value::as_str), id) {
            (Some("session/update"), None) => self.update(&message["params"]["update"]),
            (Some("session/request_permission"), Some(id)) => {
                self.permission(&id, &message["params"]);
                true
            }
            (Some(method), Some(id)) => {
                self.refuse(&id, method);
                true
            }
            (Some(_), None) => true,
            (None, Some(id)) => {
                if id.as_u64() == Some(self.waiting) && self.step != Step::Done {
                    self.respond(&message);
                }
                true
            }
            (None, None) => true,
        }
    }

    fn shown(&self) -> &str {
        let text = match self.text.find(&format!("```{}", crate::wire::CURSOR_FENCE)) {
            Some(at) => &self.text[..at],
            None => &self.text,
        };
        text.trim()
    }

    fn done(&self) -> bool {
        self.outcome.is_some()
    }

    fn take_writes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.writes)
    }
}

fn current(option: &Value) -> String {
    match &option["currentValue"] {
        Value::String(value) => value.clone(),
        other => other.to_string(),
    }
}

fn values(option: &Value) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for entry in option["options"].as_array().into_iter().flatten() {
        let inner = entry["options"].as_array();
        for value in inner.map_or_else(|| vec![entry], |v| v.iter().collect()) {
            if let Some(id) = value["value"].as_str() {
                let name = value["name"].as_str().unwrap_or(id);
                out.push((id.to_owned(), name.to_owned()));
            }
        }
    }
    out
}

fn legacy_models(models: &Value) -> Vec<(String, String)> {
    models["availableModels"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|model| {
            let id = model["modelId"].as_str()?;
            let name = model["name"].as_str().unwrap_or(id);
            Some((id.to_owned(), name.to_owned()))
        })
        .collect()
}

pub fn command_words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut started = false;
    let mut quote: Option<char> = None;
    for c in line.trim().chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => word.push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                started = true;
            }
            None if c.is_whitespace() => {
                if started {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            None => {
                word.push(c);
                started = true;
            }
        }
    }
    if started {
        words.push(word);
    }
    words
}

#[derive(Debug, Clone)]
pub struct Launch {
    pub spec: Spec,
    pub dir: PathBuf,
}

pub fn launch(name: &str, command: &str, dir: &Path, shell: &Shell) -> Result<Launch, String> {
    let mut words = command_words(command).into_iter();
    let Some(program) = words.next() else {
        return Err(format!(
            "{name} のコマンドが入っていません。「設定」の「名前と接続先」に入れてください"
        ));
    };
    let (mut spec, agent_dir) = if shell.is_wsl() {
        let text = dir.display().to_string();
        (
            shell.program_spec(command.trim(), &[]),
            PathBuf::from(malakt_term::drop::wsl_path(&text)),
        )
    } else {
        (Spec::direct(&program, words.collect()), dir.to_path_buf())
    };
    spec.keep_stdin = true;
    spec.cwd = Some(dir.to_path_buf());
    Ok(Launch {
        spec,
        dir: agent_dir,
    })
}

pub fn start_failure(name: &str, program: &str, error: &std::io::Error) -> String {
    if error.kind() == std::io::ErrorKind::NotFound {
        return format!(
            "{name} のコマンド {program} が見つかりません。入れてから送り直してください"
        );
    }
    crate::fault(&format!("{name} を起動できませんでした。"), error)
}

pub fn ended_early(name: &str, output: &str) -> String {
    crate::fault(&format!("{name} が返事の途中で終わりました。"), output)
}

pub fn list_models(
    name: &str,
    launch: &Launch,
    wait: Duration,
) -> Result<Vec<CatalogModel>, String> {
    let mut turn = Turn::models(name, &launch.dir);
    let mut spec = launch.spec.clone();
    spec.stdin = Some(turn.opening());
    let (tx, rx) = std::sync::mpsc::channel::<Event>();
    let handle = shell::spawn(&spec, move |event| {
        let _ = tx.send(event);
    })
    .map_err(|e| start_failure(name, &spec.program, &e))?;
    let until = Instant::now() + wait;
    let mut said: Vec<String> = Vec::new();
    let ended = loop {
        let left = until.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(Event::Stdout(line)) => {
                turn.line(&line);
                let unsent = turn
                    .take_writes()
                    .iter()
                    .find_map(|write| handle.write_line(write).err());
                if let Some(e) = unsent {
                    break Some(start_failure(name, &spec.program, &e));
                }
                if turn.done() {
                    break None;
                }
            }
            Ok(Event::Stderr(line)) => said.push(line),
            Ok(Event::Exit(_)) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                break Some(ended_early(name, &crate::clip_tail(&said.join("\n"), 2000)));
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                break Some(format!(
                    "{name} がモデルの一覧を {} 秒以内に返しませんでした",
                    wait.as_secs()
                ));
            }
        }
    };
    if let Err(e) = handle.kill() {
        return Err(crate::fault(&format!("{name} を止められませんでした。"), e));
    }
    if let Some(error) = ended {
        return Err(error);
    }
    match turn.outcome() {
        Some(Err(error)) => Err(error.clone()),
        _ => Ok(turn.listed().to_vec()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cwd() -> std::path::PathBuf {
        std::path::PathBuf::from("/q7xk2mvp")
    }

    fn sent(turn: &mut Turn) -> Vec<Value> {
        turn.take_writes()
            .iter()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn reply(id: u64, result: Value) -> String {
        json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string()
    }

    fn update(update: Value) -> String {
        json!({"jsonrpc": "2.0", "method": "session/update",
               "params": {"sessionId": "h3nd8wzr", "update": update}})
        .to_string()
    }

    fn chunk(text: &str) -> String {
        update(
            json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}),
        )
    }

    fn options() -> Value {
        json!([
            {"id": "model", "name": "Model", "category": "model", "type": "select", "currentValue": "default",
             "options": [{"value": "default", "name": "Default"}, {"value": "y9fz3wqd", "name": "Y9fz"}]},
            {"id": "effort", "name": "Effort", "category": "thought_level", "type": "select", "currentValue": "default",
             "options": [{"value": "default", "name": "Default"}, {"value": "low", "name": "Low"}, {"value": "high", "name": "High"}]}
        ])
    }

    fn started(turn: &mut Turn) {
        let opening: Value = serde_json::from_str(&turn.opening()).unwrap();
        assert_eq!(opening["method"], "initialize");
        assert_eq!(opening["params"]["protocolVersion"], 1);
        assert_eq!(opening["params"]["clientCapabilities"]["terminal"], false);
        assert!(turn.line(&reply(
            0,
            json!({"protocolVersion": 1, "agentCapabilities": {}})
        )));
        let new = sent(turn);
        assert_eq!(new[0]["method"], "session/new");
        assert_eq!(new[0]["id"], 1);
        assert_eq!(
            new[0]["params"],
            json!({"cwd": "/q7xk2mvp", "mcpServers": []})
        );
        turn.line(&reply(
            1,
            json!({"sessionId": "h3nd8wzr", "configOptions": options()}),
        ));
    }

    #[test]
    fn a_reply_sets_the_model_and_effort_then_reads_the_streamed_text() {
        let mut turn = Turn::reply(
            "k3vn8rtc",
            &cwd(),
            "吾輩は猫である".into(),
            "y9fz3wqd",
            Some("high"),
        );
        started(&mut turn);
        let set = sent(&mut turn);
        assert_eq!(set[0]["method"], "session/set_config_option");
        assert_eq!(
            set[0]["params"],
            json!({"sessionId": "h3nd8wzr", "configId": "model", "value": "y9fz3wqd"})
        );
        turn.line(&reply(2, json!({"configOptions": options()})));
        let set = sent(&mut turn);
        assert_eq!(set[0]["params"]["configId"], "effort");
        assert_eq!(set[0]["params"]["value"], "high");
        turn.line(&reply(3, json!({"configOptions": options()})));
        let prompt = sent(&mut turn);
        assert_eq!(prompt[0]["method"], "session/prompt");
        assert_eq!(
            prompt[0]["params"]["prompt"],
            json!([{"type": "text", "text": "吾輩は猫である"}])
        );
        assert!(!turn.line(&chunk("名前は")));
        assert!(!turn.line(&chunk(
            "まだ無い。\n```malakt-tool\n{\"name\": \"list_tasks\"}"
        )));
        assert_eq!(turn.shown(), "名前はまだ無い。");
        assert!(!turn.done());
        turn.line(&chunk("\n```"));
        turn.line(&reply(4, json!({"stopReason": "end_turn"})));
        assert!(turn.done());
        let text = turn.outcome().unwrap().clone().unwrap();
        let parsed =
            crate::wire::parse(crate::wire::Wire::Cursor, &json!({"result": text})).unwrap();
        assert_eq!(parsed.text, "名前はまだ無い。");
        assert_eq!(parsed.calls[0].name, "list_tasks");
    }

    #[test]
    fn the_current_model_and_no_effort_go_straight_to_the_prompt() {
        let mut turn = Turn::reply("k3vn8rtc", &cwd(), "吾輩は".into(), "default", None);
        started(&mut turn);
        assert_eq!(sent(&mut turn)[0]["method"], "session/prompt");
        let mut plain = Turn::reply("k3vn8rtc", &cwd(), "吾輩は".into(), "", Some("max"));
        started(&mut plain);
        assert_eq!(sent(&mut plain)[0]["method"], "session/prompt");
    }

    #[test]
    fn models_come_from_the_model_option_with_its_efforts() {
        let mut turn = Turn::models("k3vn8rtc", &cwd());
        started(&mut turn);
        assert!(turn.done());
        assert!(sent(&mut turn).is_empty());
        let listed: Vec<(String, Option<String>, Vec<String>)> = turn
            .listed()
            .iter()
            .map(|m| (m.id.clone(), m.name.clone(), m.efforts.clone()))
            .collect();
        assert_eq!(
            listed,
            [
                (
                    "default".into(),
                    Some("Default".into()),
                    vec!["low".into(), "high".into()]
                ),
                (
                    "y9fz3wqd".into(),
                    Some("Y9fz".into()),
                    vec!["low".into(), "high".into()]
                ),
            ]
        );
    }

    #[test]
    fn the_older_model_list_is_read_and_set_with_set_model() {
        let mut turn = Turn::reply("k3vn8rtc", &cwd(), "吾輩は".into(), "p2wd7ksn", None);
        turn.line(&reply(0, json!({"protocolVersion": 1})));
        sent(&mut turn);
        turn.line(&reply(1, json!({"sessionId": "h3nd8wzr", "models": {
            "currentModelId": "y9fz3wqd",
            "availableModels": [{"modelId": "y9fz3wqd", "name": "Y9fz"}, {"modelId": "p2wd7ksn", "name": "P2wd"}]
        }})));
        let set = sent(&mut turn);
        assert_eq!(set[0]["method"], "session/set_model");
        assert_eq!(
            set[0]["params"],
            json!({"sessionId": "h3nd8wzr", "modelId": "p2wd7ksn"})
        );
    }

    #[test]
    fn permissions_allow_reading_and_refuse_the_rest() {
        let mut turn = Turn::reply("k3vn8rtc", &cwd(), "吾輩は".into(), "", None);
        started(&mut turn);
        sent(&mut turn);
        let ask = |id: u64, kind: &str| {
            json!({"jsonrpc": "2.0", "id": id, "method": "session/request_permission", "params": {
                "sessionId": "h3nd8wzr", "toolCall": {"toolCallId": "q7xk2mvp", "kind": kind},
                "options": [{"optionId": "a", "name": "Allow", "kind": "allow_once"},
                            {"optionId": "r", "name": "Reject", "kind": "reject_once"}]}})
            .to_string()
        };
        turn.line(&ask(7, "read"));
        turn.line(&ask(8, "execute"));
        turn.line(
            &json!({"jsonrpc": "2.0", "id": 9, "method": "fs/read_text_file", "params": {}})
                .to_string(),
        );
        let answers = sent(&mut turn);
        assert_eq!(
            answers[0],
            json!({"jsonrpc": "2.0", "id": 7, "result": {"outcome": {"outcome": "selected", "optionId": "a"}}})
        );
        assert_eq!(answers[1]["result"]["outcome"]["optionId"], "r");
        assert_eq!(answers[2]["id"], 9);
        assert_eq!(answers[2]["error"]["code"], METHOD_NOT_FOUND);
    }

    #[test]
    fn text_before_the_agents_own_tool_is_dropped() {
        let mut turn = Turn::reply("k3vn8rtc", &cwd(), "吾輩は".into(), "", None);
        started(&mut turn);
        sent(&mut turn);
        turn.line(&chunk("名前はまだ無い。"));
        turn.line(&update(json!({"sessionUpdate": "tool_call", "toolCallId": "q7xk2mvp", "title": "Read", "kind": "read"})));
        turn.line(&chunk("吾輩は猫である。"));
        turn.line(&reply(2, json!({"stopReason": "end_turn"})));
        assert_eq!(turn.outcome(), Some(&Ok("吾輩は猫である。".to_owned())));
    }

    #[test]
    fn failures_are_told_in_japanese() {
        let mut auth = Turn::reply("k3vn8rtc", &cwd(), "吾輩は".into(), "", None);
        started(&mut auth);
        sent(&mut auth);
        auth.line(&json!({"jsonrpc": "2.0", "id": 2, "error": {"code": -32000, "message": "Authentication required"}}).to_string());
        assert_eq!(
            auth.outcome(),
            Some(&Err("k3vn8rtc にサインインしていません。ターミナルで k3vn8rtc を開いてサインインしてください".to_owned()))
        );

        let mut missing = Turn::reply("k3vn8rtc", &cwd(), "吾輩は".into(), "p2wd7ksn", None);
        started(&mut missing);
        assert!(
            crate::brief(missing.outcome().unwrap().as_ref().unwrap_err())
                .contains("p2wd7ksn というモデルがありません")
        );

        let mut old = Turn::reply("k3vn8rtc", &cwd(), "吾輩は".into(), "", None);
        old.line(&reply(0, json!({"protocolVersion": 2})));
        assert_eq!(
            old.outcome(),
            Some(&Err(
                "k3vn8rtc の ACP の版 2 には対応していません".to_owned()
            ))
        );

        let mut refused = Turn::reply("k3vn8rtc", &cwd(), "吾輩は".into(), "", None);
        started(&mut refused);
        refused.line(&reply(2, json!({"stopReason": "refusal"})));
        assert_eq!(
            refused.outcome(),
            Some(&Err("k3vn8rtc が返事を断りました".to_owned()))
        );
    }

    #[test]
    fn commands_split_on_spaces_outside_quotes() {
        assert_eq!(
            command_words(r#"  npx -y "q7xk 2mvp" 'C:\h3nd 8wzr\a.cmd' acp "#),
            ["npx", "-y", "q7xk 2mvp", r"C:\h3nd 8wzr\a.cmd", "acp"]
        );
        assert_eq!(command_words(r#"a "" b"#), ["a", "", "b"]);
        let here = Shell::Unix {
            program: "bash".into(),
        };
        let launch = launch("k3vn8rtc", "y9fz3wqd --acp", &cwd(), &here).unwrap();
        assert_eq!(
            (launch.spec.program.as_str(), launch.spec.args.clone()),
            ("y9fz3wqd", vec!["--acp".to_owned()])
        );
        assert!(launch.spec.keep_stdin);
        assert_eq!(launch.spec.cwd, Some(cwd()));
        assert_eq!(launch.dir, cwd());
        assert!(super::launch("k3vn8rtc", "  ", &cwd(), &here).is_err());
    }

    #[test]
    fn an_agent_in_wsl_starts_through_the_distribution_in_the_same_folder() {
        let wsl = Shell::Wsl {
            distro: "q7xk2mvp".into(),
        };
        let dir = Path::new(r"C:\h3nd8wzr\malakt-mahoz-acp");
        let launch = launch("k3vn8rtc", " npx -y y9fz3wqd-acp ", dir, &wsl).unwrap();
        assert_eq!(launch.spec.program, "wsl.exe");
        assert_eq!(launch.spec.args[..2], ["-d", "q7xk2mvp"]);
        assert_eq!(
            launch.spec.env,
            [(
                "MALAKT_MAHOZ_COMMAND".to_owned(),
                "npx -y y9fz3wqd-acp".to_owned()
            )]
        );
        assert!(launch.spec.keep_stdin && launch.spec.tells_start);
        assert_eq!(launch.spec.cwd.as_deref(), Some(dir));
        assert_eq!(launch.dir, Path::new("/mnt/c/h3nd8wzr/malakt-mahoz-acp"));
        let mut turn = Turn::models("k3vn8rtc", &launch.dir);
        turn.opening();
        turn.line(&reply(0, json!({"protocolVersion": 1})).to_string());
        let asked: Value = serde_json::from_str(&turn.take_writes()[0]).unwrap();
        assert_eq!(asked["params"]["cwd"], "/mnt/c/h3nd8wzr/malakt-mahoz-acp");
    }

    #[cfg(unix)]
    #[test]
    fn models_are_listed_by_starting_the_agent() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("q7xk2mvp-acp");
        let init = reply(0, json!({"protocolVersion": 1}));
        let new = reply(
            1,
            json!({"sessionId": "h3nd8wzr", "configOptions": options()}),
        );
        std::fs::write(
            &program,
            format!("#!/bin/sh\nread a\necho '{init}'\nread b\necho '{new}'\nsleep 60\n"),
        )
        .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let here = Shell::Unix {
            program: "sh".into(),
        };
        let found = launch(
            "k3vn8rtc",
            &program.display().to_string(),
            dir.path(),
            &here,
        )
        .unwrap();
        let started = Instant::now();
        let listed = list_models("k3vn8rtc", &found, Duration::from_secs(20)).unwrap();
        assert!(started.elapsed() < Duration::from_secs(20));
        assert_eq!(
            listed.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
            ["default", "y9fz3wqd"]
        );
        let missing =
            super::launch("k3vn8rtc", "y9fz3wqd-p2wd7ksn-absent", dir.path(), &here).unwrap();
        assert_eq!(
            list_models("k3vn8rtc", &missing, Duration::from_secs(5)).unwrap_err(),
            "k3vn8rtc のコマンド y9fz3wqd-p2wd7ksn-absent が見つかりません。入れてから送り直してください"
        );
    }
}
