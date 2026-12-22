use super::{Result, Store, Values};
use anyhow::{bail, ensure, Context};
use malakt_ai::acp_options::{current, legacy_models, values};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

mod transport;
mod usage;

const LIMIT: usize = 4 * 1024 * 1024;
pub(super) const LOCAL: &str = "acp://local/";

pub(super) fn local(s: &Store, v: &Values) -> Result<Option<PathBuf>> {
    if v.get("endpoint").is_some_and(|u| u.starts_with(LOCAL)) {
        return Ok(Some(crate::programs::directory(s)?));
    }
    Ok(None)
}

pub(in crate::native) fn check(s: &Store, v: &Values) -> Result<Value> {
    let local = local(s, v)?;
    let model = v.get("model").context("モデルを指定してください")?;
    let turn = run(local.as_deref(), v, model, None, None)?;
    let mut result = json!({"models":turn.models,"current":turn.current,"efforts":turn.efforts});
    if let Some(text) = turn.usage() {
        result["acpUsage"] = json!(text);
    }
    Ok(result)
}

pub(super) fn prompt(
    directory: Option<&Path>,
    v: &Values,
    payload: &Value,
    usage: &mut Option<String>,
) -> Result<String> {
    let messages = payload["messages"]
        .as_array()
        .context("会話を確認してください")?;
    let (last, history) = messages
        .split_last()
        .context("メッセージを入力してください")?;
    let mut blocks = Vec::new();
    if !history.is_empty() {
        blocks.push(json!({"type":"text","text":format!("指示とこれまでの会話（JSON）\n{}\n\n",serde_json::to_string(history)?)}));
    }
    blocks.push(json!({"type":"text","text":last["content"].as_str().context("テキストを入力してください")?}));
    let model = payload["model"]
        .as_str()
        .context("モデルを指定してください")?;
    let turn = run(
        directory,
        v,
        model,
        payload["reasoning_effort"].as_str(),
        Some(Value::Array(blocks)),
    )?;
    ensure!(
        !turn.answer.trim().is_empty(),
        "ACP からテキストの応答がありません"
    );
    *usage = turn.usage();
    Ok(turn.answer)
}

fn run(
    directory: Option<&Path>,
    v: &Values,
    model: &str,
    effort: Option<&str>,
    prompt: Option<Value>,
) -> Result<Turn> {
    let endpoint = v.get("endpoint").context("接続先を指定してください")?;
    let token = v.get("token").map(String::as_str).unwrap_or_default();
    let cwd = v
        .get("cwd")
        .map(String::as_str)
        .filter(|x| !x.is_empty())
        .unwrap_or("/");
    let mut turn = Turn::new(model.trim(), cwd, prompt)?;
    turn.effort = effort.map(str::to_string);
    if let Some(directory) = directory {
        ensure!(
            token.is_empty() && cwd == "/",
            "端末内の ACP にキーや作業パスは指定できません"
        );
        let (name, hash) = endpoint
            .strip_prefix(LOCAL)
            .and_then(|a| a.split_once('/'))
            .context("端末のエージェントを選んでください")?;
        let module = crate::programs::pinned(directory, name, hash)?;
        transport::stdio(&module, name, turn)
    } else {
        transport::connect(endpoint, token.trim(), turn)
    }
}

struct Turn {
    step: u8,
    model: String,
    cwd: String,
    session: String,
    models: Vec<String>,
    effort: Option<String>,
    efforts: Vec<String>,
    effort_id: Option<String>,
    current: String,
    prompt: Option<Value>,
    answer: String,
    quota: Option<String>,
    context: Option<String>,
    available: usize,
    frames: u32,
}

impl Turn {
    fn new(model: &str, cwd: &str, prompt: Option<Value>) -> Result<Self> {
        ensure!(
            cwd.starts_with('/') && !cwd.contains(char::is_control),
            "作業フォルダは / から始まるパスを指定してください"
        );
        ensure!(!model.is_empty(), "モデルを指定してください");
        ensure!(
            prompt
                .as_ref()
                .is_none_or(|v| v.to_string().len() <= 2_000_000),
            "ACP の入力は 2 MB までです"
        );
        Ok(Self {
            step: 1,
            model: model.into(),
            cwd: cwd.into(),
            session: String::new(),
            models: vec![],
            effort: None,
            efforts: vec![],
            effort_id: None,
            current: String::new(),
            prompt,
            answer: String::new(),
            quota: None,
            context: None,
            available: LIMIT,
            frames: 4096,
        })
    }

    fn usage(&self) -> Option<String> {
        let rows = [&self.quota, &self.context]
            .into_iter()
            .flatten()
            .filter(|s| !s.is_empty())
            .cloned()
            .collect::<Vec<_>>();
        (!rows.is_empty()).then(|| rows.join("\n"))
    }

    fn session_new(&mut self) -> Value {
        self.step = 2;
        json!({"jsonrpc":"2.0","id":2,"method":"session/new","params":{"cwd":self.cwd,"mcpServers":[]}})
    }

    fn start(&self) -> Value {
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":1,
            "clientCapabilities":{"fs":{"readTextFile":false,"writeTextFile":false},"terminal":false},
            "clientInfo":{"name":env!("CARGO_PKG_NAME"),"version":env!("CARGO_PKG_VERSION")}}})
    }

    fn receive(&mut self, bytes: &[u8]) -> Result<Option<Value>> {
        ensure!(
            self.frames > 0 && bytes.len() <= self.available,
            "ACP の応答が上限を超えました"
        );
        self.frames -= 1;
        self.available -= bytes.len();
        let msg: Value = serde_json::from_slice(bytes)
            .map_err(|_| anyhow::anyhow!("ACP の JSON を読み取れません"))?;
        ensure!(
            msg["jsonrpc"] == "2.0" && self.step != 0,
            "ACP の応答形式を確認してください"
        );
        if let Some(method) = msg["method"].as_str() {
            let params = &msg["params"];
            if let Some(id) = msg.get("id") {
                ensure!(
                    id.is_number() || id.is_string(),
                    "ACP の要求 ID を確認してください"
                );
                if method == "session/request_permission" {
                    return Ok(Some(
                        json!({"jsonrpc":"2.0","id":id,"result":{"outcome":{"outcome":"cancelled"}}}),
                    ));
                }
                return Ok(Some(
                    json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Method not found"}}),
                ));
            }
            if method == "quota/status_update" && self.quota.is_some() {
                self.quota = Some(usage::quota(params));
            }
            if method == "session/update" && self.step == 4 && params["sessionId"] == self.session {
                let update = &params["update"];
                if update["sessionUpdate"] == "usage_update" {
                    self.context = usage::context(update);
                }
                if update["sessionUpdate"] == "agent_message_chunk"
                    && update["content"]["type"] == "text"
                {
                    self.answer.push_str(
                        update["content"]["text"]
                            .as_str()
                            .context("ACP の回答を読み取れません")?,
                    );
                }
            }
            return Ok(None);
        }
        ensure!(msg["id"] == self.step, "ACP の応答 ID が一致しません");
        if self.step == 6 {
            if msg.get("error").is_none() {
                self.quota = Some(usage::quota(&msg["result"]));
            }
            return Ok(Some(self.session_new()));
        }
        if let Some(error) = msg.get("error") {
            if error["code"] == -32000 {
                bail!("ACP の認証が必要です。接続先の認証方法を確認してください")
            }
            bail!(
                "ACP の処理に失敗しました（段階 {}、コード {}）",
                self.step,
                error["code"].as_i64().unwrap_or_default()
            );
        }
        let result = &msg["result"];
        ensure!(result.is_object(), "ACP の応答を確認してください");
        match self.step {
            1 => {
                ensure!(
                    result["protocolVersion"] == 1,
                    "ACP v1 に対応したエージェントを選択してください"
                );
                if result["agentCapabilities"]["quota"].is_object() {
                    self.quota = Some(String::new());
                    self.step = 6;
                    return Ok(Some(
                        json!({"jsonrpc":"2.0","id":6,"method":"quota/status","params":{}}),
                    ));
                }
                Ok(Some(self.session_new()))
            }
            2 => {
                self.session = result["sessionId"]
                    .as_str()
                    .filter(|v| !v.is_empty())
                    .context("ACP のセッションを作れません")?
                    .into();
                self.read_efforts(result);
                let config = result["configOptions"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|c| c["category"] == "model" && c["type"] == "select");
                let (method, params) = if let Some(option) = config {
                    self.current = current(option);
                    self.models = values(option).into_iter().map(|(id, _)| id).collect();
                    (
                        "session/set_config_option",
                        json!({"sessionId":self.session,"configId":option["id"],"value":self.model}),
                    )
                } else {
                    self.current = result["models"]["currentModelId"]
                        .as_str()
                        .unwrap_or_default()
                        .into();
                    self.models = legacy_models(&result["models"])
                        .into_iter()
                        .map(|(id, _)| id)
                        .collect();
                    (
                        "session/set_model",
                        json!({"sessionId":self.session,"modelId":self.model}),
                    )
                };
                if self.model != "default" && self.model != self.current {
                    ensure!(self.models.contains(&self.model),"ACP で選べないモデルです。default または接続確認で取得したモデルを指定してください");
                    self.step = 3;
                    return Ok(Some(
                        json!({"jsonrpc":"2.0","id":3,"method":method,"params":params}),
                    ));
                }
                Ok(self.configure_effort())
            }
            3 => {
                self.current = self.model.clone();
                self.read_efforts(result);
                Ok(self.configure_effort())
            }
            5 => Ok(self.send_prompt()),
            4 => {
                match result["stopReason"].as_str() {
                    Some("end_turn") => self.step = 0,
                    Some("cancelled") => bail!("ACP の処理をキャンセルしました"),
                    Some("max_tokens" | "max_turn_requests") => {
                        bail!("ACP の回答が上限に達しました。入力を短くしてください")
                    }
                    _ => bail!("ACP の回答が完了しませんでした"),
                }
                Ok(None)
            }
            _ => unreachable!(),
        }
    }

    fn read_efforts(&mut self, result: &Value) {
        let Some(options) = result["configOptions"].as_array() else {
            return;
        };
        self.efforts.clear();
        self.effort_id = None;
        if let Some(option) = options
            .iter()
            .find(|c| c["category"] == "thought_level" && c["type"] == "select")
        {
            self.efforts = values(option)
                .into_iter()
                .map(|(id, _)| id)
                .filter(|id| id != "default")
                .collect();
            if self
                .effort
                .as_ref()
                .is_some_and(|v| v != &current(option) && self.efforts.contains(v))
            {
                self.effort_id = option["id"].as_str().map(str::to_string);
            }
        }
    }

    fn configure_effort(&mut self) -> Option<Value> {
        if let Some(id) = self.effort_id.take() {
            self.step = 5;
            return Some(
                json!({"jsonrpc":"2.0","id":5,"method":"session/set_config_option","params":{"sessionId":self.session,"configId":id,"value":self.effort}}),
            );
        }
        self.send_prompt()
    }

    fn send_prompt(&mut self) -> Option<Value> {
        let Some(blocks) = self.prompt.take() else {
            self.step = 0;
            return None;
        };
        self.step = 4;
        Some(
            json!({"jsonrpc":"2.0","id":4,"method":"session/prompt","params":{"sessionId":self.session,"prompt":blocks}}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_effort_is_changed_only_to_another_level_that_the_agent_offers() {
        let offered = |current: &str| {
            json!({"configOptions":[
                {"id":"q7xk2mvp","category":"model","type":"select","currentValue":"k3vn8rtc",
                 "options":[{"value":"k3vn8rtc","name":"k3vn8rtc"}]},
                {"id":"h3nd8wzr","category":"thought_level","type":"select","currentValue":current,
                 "options":[{"value":"default","name":"default"},{"value":"low","name":"low"},
                            {"value":"high","name":"high"}]}]})
        };
        let picked = |wanted: &str, current: &str| {
            let mut turn = Turn::new("default", "/", None).unwrap();
            turn.effort = Some(wanted.into());
            turn.read_efforts(&offered(current));
            assert_eq!(turn.efforts, ["low", "high"]);
            turn.effort_id
        };
        assert_eq!(picked("high", "low").as_deref(), Some("h3nd8wzr"));
        assert_eq!(picked("low", "low"), None);
        assert_eq!(picked("max", "low"), None);
    }

    #[test]
    fn a_reply_of_tens_of_kilobytes_is_read_whole() {
        let mut turn = Turn::new("default", "/", None).unwrap();
        turn.step = 4;
        let text = "吾輩は猫である。".repeat(1000);
        let line = json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"",
            "update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":text}}}});
        turn.receive(line.to_string().as_bytes()).unwrap();
        assert_eq!(turn.answer, text);
    }
}
