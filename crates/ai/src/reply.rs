use malakt_words::{mark, say, tell};
use serde_json::{json, Value};

// https://developers.openai.com/siwc/ui-ux-guidelines
pub const USAGE_URL: &str = "https://chatgpt.com/settings/usage";

pub const SIGNED_OUT: &str =
    mark!("ChatGPT のサインインが切れました。設定の「ChatGPT アカウント」でもう一度サインインしてください。");

pub const TOO_LONG: &str = mark!("会話が長すぎて、モデルが一度に読める量を超えました。");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    TooLong,
    Balance,
    Overloaded,
    Key,
    NoModel,
    Limit,
    Server,
    TimedOut,
    Effort,
    Rejected,
    BrokeOff,
    BadToolCall,
    CutOff,
    PlanRejected,
    PlanSignIn,
    PlanRegion,
    PlanNoModel,
    PlanLimit,
    PlanServer,
    PlanNotEligible,
    Refusal,
    Truncated,
    BadBody,
    EmptyBody,
}

impl Trouble {
    pub fn headline(self) -> &'static str {
        match self {
            Self::TooLong => tell(TOO_LONG),
            Self::Balance => say!(
                "サービスの残高が足りません。サービスの支払いの画面で残高を確認してください。"
            ),
            Self::Overloaded => say!("サーバーが混み合っています。少し待ってから送り直してください。"),
            Self::Key => say!("API キーが通りませんでした。「設定」で API キーを確認してください。"),
            Self::NoModel => say!("モデルが見つかりませんでした。「設定」でモデルを確認してください。"),
            Self::Limit => say!("利用の上限に達しました。少し待ってから送り直してください。"),
            Self::Server => {
                say!("サーバーが応答できませんでした。少し待ってから送り直してください。")
            }
            Self::TimedOut => say!("返事が時間内に届きませんでした。もう一度送ってください。"),
            Self::Effort => say!("このモデルでは、選んだ考える深さを使えません。考える深さを「標準」にして送り直してください。"),
            Self::Rejected => say!(
                "モデルが、送った内容を受け付けませんでした。ほかのモデルを選んで送り直してください。"
            ),
            Self::BrokeOff => say!("返事が途中で止まりました。もう一度送ってください。"),
            Self::BadToolCall => {
                say!("AI の返事のツールの呼び出しを読めませんでした。もう一度送ってください。")
            }
            Self::CutOff => say!("返事が途中で切れました。もう一度送ってください。"),
            Self::PlanRejected => say!("ChatGPT が、送った内容を受け付けませんでした。モデルか考える深さを変えて送り直してください。"),
            Self::PlanSignIn => say!("ChatGPT のサインインが通りませんでした。もう一度送っても直らなければ、設定の「ChatGPT アカウント」でサインインし直してください。"),
            Self::PlanRegion => say!("この ChatGPT アカウントか地域では、ほかのアプリから ChatGPT を使えません。"),
            Self::PlanNoModel => say!("このモデルは ChatGPT のプランでは使えません。ほかのモデルを選んでください。"),
            Self::PlanLimit => say!("ChatGPT の利用の上限に達しました。少し待ってから送り直してください。"),
            Self::PlanServer => say!("ChatGPT が応答できませんでした。少し待ってから送り直してください。"),
            Self::PlanNotEligible => say!("この ChatGPT アカウントのプランでは、ほかのアプリから ChatGPT を使えません。"),
            Self::Refusal => say!("モデルがこの依頼への回答を断りました。"),
            Self::Truncated => say!("返事が長さの上限に達して、途中で終わりました。"),
            Self::BadBody => say!("サーバーの返事を読めませんでした。もう一度送ってください。"),
            Self::EmptyBody => say!("サーバーの返事が空でした。もう一度送ってください。"),
        }
    }

    pub fn shows(self, error: &str) -> bool {
        crate::brief(error).starts_with(self.headline())
    }
}

fn trouble(status: Option<u16>, raw: &str) -> Trouble {
    let raw = raw.to_lowercase();
    let says = |words: &[&str]| words.iter().any(|w| raw.contains(w));
    if says(&[
        "context window",
        "context_length",
        "context length",
        "context limit",
        "maximum context",
        "prompt is too long",
        "input is too long",
        "too many tokens",
    ]) {
        return Trouble::TooLong;
    }
    if status == Some(402)
        || says(&[
            "insufficient_quota",
            "insufficient balance",
            "insufficient credit",
            "credit balance",
            "billing",
        ])
    {
        return Trouble::Balance;
    }
    if says(&["overloaded"]) {
        return Trouble::Overloaded;
    }
    match status {
        Some(401 | 403) => Trouble::Key,
        Some(404) => Trouble::NoModel,
        Some(429) => Trouble::Limit,
        Some(500..=599) => Trouble::Server,
        _ if says(&["rate_limit", "rate limit", "quota"]) => Trouble::Limit,
        Some(408) => Trouble::TimedOut,
        Some(413) => Trouble::TooLong,
        Some(_) if refuses_effort(&raw) => Trouble::Effort,
        Some(_) => Trouble::Rejected,
        None => Trouble::BrokeOff,
    }
}

pub fn refuses_effort(error: &str) -> bool {
    let error = error.to_lowercase();
    [
        "effort",
        "thinking level",
        "thinking_level",
        "thinkinglevel",
        "thinking_config",
    ]
    .iter()
    .any(|word| error.contains(word))
}

pub fn describe(status: u16, body: &str) -> String {
    let value = serde_json::from_str::<Value>(body).ok();
    if let Some(text) = value.as_ref().and_then(plan_error) {
        return text;
    }
    let detail = value
        .as_ref()
        .and_then(|v| {
            error_message(v).or_else(|| v.get("detail").and_then(Value::as_str).map(str::to_owned))
        })
        .unwrap_or_else(|| body.chars().take(300).collect());
    crate::fault(
        trouble(Some(status), body).headline(),
        format!("{status} {detail}"),
    )
}

fn broke_off(event: &Value, detail: Option<String>) -> String {
    let raw = event.to_string();
    crate::fault(trouble(None, &raw).headline(), detail.unwrap_or(raw))
}

pub fn unreadable(e: impl std::fmt::Display) -> String {
    crate::fault(say!("返事を読めませんでした。もう一度送ってください。"), e)
}

fn plan_error(value: &Value) -> Option<String> {
    let error = value.get("error")?;
    plan_error_text(
        error.get("code").and_then(Value::as_str)?,
        error.get("param").and_then(Value::as_str),
    )
}

pub fn read_reply(text: &str) -> Result<Value, String> {
    if let Ok(value) = serde_json::from_str(text) {
        return Ok(value);
    }
    let events = text.lines().any(|line| line.starts_with("data:"));
    if events {
        return read_events(text.as_bytes(), &|_| {});
    }
    if text.trim().is_empty() {
        return Err(Trouble::EmptyBody.headline().into());
    }
    Err(Trouble::BadBody.headline().into())
}

#[derive(Default)]
struct Assembled {
    message: Value,
    inputs: std::collections::HashMap<u64, String>,
}

impl Assembled {
    fn block(&mut self, event: &Value) -> Option<(u64, &mut Value)> {
        let index = event.get("index")?.as_u64()?;
        let block = self
            .message
            .get_mut("content")?
            .get_mut(usize::try_from(index).ok()?)?;
        Some((index, block))
    }

    fn append(block: &mut Value, key: &str, more: Option<&Value>) {
        let Some(more) = more.and_then(Value::as_str) else {
            return;
        };
        let mut text = block
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        text.push_str(more);
        block[key] = text.into();
    }

    fn handle(
        &mut self,
        kind: &str,
        event: &Value,
        on_text: &dyn Fn(&str),
    ) -> Option<Result<Value, String>> {
        match kind {
            "message_start" => {
                on_text("");
                self.message = event.get("message").cloned().unwrap_or_else(|| json!({}));
                if !self.message["content"].is_array() {
                    self.message["content"] = json!([]);
                }
            }
            "content_block_start" => {
                let block = event.get("content_block").cloned().unwrap_or(Value::Null);
                if let Some(content) = self.message["content"].as_array_mut() {
                    content.push(block);
                }
            }
            "content_block_delta" => {
                let delta = event.get("delta").cloned().unwrap_or(Value::Null);
                let (index, block) = self.block(event)?;
                match delta.get("type").and_then(Value::as_str) {
                    Some("text_delta") => {
                        if let Some(text) = delta.get("text").and_then(Value::as_str) {
                            on_text(text);
                        }
                        Self::append(block, "text", delta.get("text"))
                    }
                    Some("thinking_delta") => {
                        Self::append(block, "thinking", delta.get("thinking"))
                    }
                    Some("signature_delta") => {
                        Self::append(block, "signature", delta.get("signature"))
                    }
                    Some("citations_delta") => {
                        if let Some(citation) = delta.get("citation") {
                            match block.get_mut("citations").and_then(Value::as_array_mut) {
                                Some(list) => list.push(citation.clone()),
                                None => block["citations"] = json!([citation]),
                            }
                        }
                    }
                    Some("input_json_delta") => {
                        if let Some(part) = delta.get("partial_json").and_then(Value::as_str) {
                            self.inputs.entry(index).or_default().push_str(part);
                        }
                    }
                    _ => {}
                }
            }
            "message_delta" => {
                if let Some(delta) = event.get("delta").and_then(Value::as_object) {
                    for (key, value) in delta {
                        self.message[key.as_str()] = value.clone();
                    }
                }
                if let Some(usage) = event.get("usage").and_then(Value::as_object) {
                    for (key, value) in usage {
                        self.message["usage"][key.as_str()] = value.clone();
                    }
                }
            }
            "message_stop" => return Some(self.finish()),
            _ => {}
        }
        None
    }

    fn finish(&mut self) -> Result<Value, String> {
        let cut = self.message["stop_reason"] == "max_tokens";
        for (index, text) in std::mem::take(&mut self.inputs) {
            let block = usize::try_from(index)
                .ok()
                .and_then(|i| self.message["content"].get_mut(i));
            let Some(block) = block else { continue };
            let name = block["name"].as_str().unwrap_or_default().to_owned();
            block["input"] = match serde_json::from_str(&text) {
                Ok(input) => input,
                Err(_) if cut || text.trim().is_empty() => json!({}),
                Err(e) => {
                    return Err(crate::fault(
                        Trouble::BadToolCall.headline(),
                        format!("{name}: {e}"),
                    ))
                }
            };
        }
        Ok(std::mem::take(&mut self.message))
    }
}

#[derive(Default)]
struct ChatAssembled {
    started: bool,
    content: String,
    refusal: String,
    calls: Vec<Value>,
    finish: Value,
    usage: Value,
}

impl ChatAssembled {
    fn chunk(&mut self, event: &Value, on_text: &dyn Fn(&str)) {
        if !self.started {
            self.started = true;
            on_text("");
        }
        if let Some(usage) = event.get("usage").filter(|u| u.is_object()) {
            self.usage = usage.clone();
        }
        let Some(choice) = event.get("choices").and_then(|c| c.get(0)) else {
            return;
        };
        if let Some(finish) = choice.get("finish_reason").filter(|f| !f.is_null()) {
            self.finish = finish.clone();
        }
        let delta = choice.get("delta").unwrap_or(&Value::Null);
        if let Some(text) = delta.get("content").and_then(Value::as_str) {
            if !text.is_empty() {
                on_text(text);
                self.content.push_str(text);
            }
        }
        if let Some(text) = delta.get("refusal").and_then(Value::as_str) {
            self.refusal.push_str(text);
        }
        for call in delta
            .get("tool_calls")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let index = call
                .get("index")
                .and_then(Value::as_u64)
                .and_then(|i| usize::try_from(i).ok())
                .unwrap_or(self.calls.len());
            while self.calls.len() <= index {
                self.calls
                    .push(json!({"type": "function", "function": {"name": "", "arguments": ""}}));
            }
            let slot = &mut self.calls[index];
            if let Some(id) = call.get("id").and_then(Value::as_str) {
                slot["id"] = id.into();
            }
            let function = call.get("function").unwrap_or(&Value::Null);
            for key in ["name", "arguments"] {
                Assembled::append(&mut slot["function"], key, function.get(key));
            }
        }
    }

    fn finish(&mut self) -> Value {
        let mut message =
            json!({"role": "assistant", "content": std::mem::take(&mut self.content)});
        if !self.refusal.is_empty() {
            message["refusal"] = std::mem::take(&mut self.refusal).into();
        }
        if !self.calls.is_empty() {
            message["tool_calls"] = Value::Array(std::mem::take(&mut self.calls));
        }
        let mut response =
            json!({"choices": [{"message": message, "finish_reason": self.finish.take()}]});
        if self.usage.is_object() {
            response["usage"] = self.usage.take();
        }
        response
    }
}

pub fn read_events(reader: impl std::io::BufRead, on_text: &dyn Fn(&str)) -> Result<Value, String> {
    let mut data = String::new();
    let mut assembled = Assembled::default();
    let mut chat = ChatAssembled::default();
    let mut items: Vec<Value> = Vec::new();
    let mut handle = |data: &str| -> Option<Result<Value, String>> {
        if data == "[DONE]" {
            return chat.started.then(|| Ok(chat.finish()));
        }
        let event: Value = match serde_json::from_str(data) {
            Ok(event) => event,
            Err(_) => return Some(Err(Trouble::BadBody.headline().into())),
        };
        let kind = event.get("type").and_then(Value::as_str);
        if kind.is_none() && event.get("choices").is_some() {
            chat.chunk(&event, on_text);
            return None;
        }
        if kind.is_none() && event.get("error").is_some() {
            return Some(Err(broke_off(&event, error_message(&event))));
        }
        if let Some(kind) =
            kind.filter(|k| k.starts_with("message_") || k.starts_with("content_block_"))
        {
            return assembled.handle(kind, &event, on_text);
        }
        match kind {
            Some("response.output_text.delta") => {
                if let Some(text) = event.get("delta").and_then(Value::as_str) {
                    on_text(text);
                }
                None
            }
            Some("response.output_item.done") => {
                if let Some(item) = event.get("item") {
                    items.push(item.clone());
                }
                None
            }
            Some("response.completed") | Some("response.incomplete") => {
                let mut response = event.get("response").cloned().unwrap_or(Value::Null);
                let empty = response
                    .get("output")
                    .and_then(Value::as_array)
                    .is_none_or(|o| o.is_empty());
                if empty && !items.is_empty() {
                    response["output"] = Value::Array(std::mem::take(&mut items));
                }
                Some(Ok(response))
            }
            Some("response.failed") => {
                let response = event.get("response").cloned().unwrap_or(Value::Null);
                Some(Err(plan_error(&response).unwrap_or_else(|| {
                    broke_off(&response, error_message(&response))
                })))
            }
            Some("error") => Some(Err(plan_error(&json!({"error": event.clone()}))
                .or_else(|| plan_error(&event))
                .unwrap_or_else(|| {
                    let detail = event
                        .get("message")
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                        .or_else(|| error_message(&event));
                    broke_off(&event, detail)
                }))),
            _ => None,
        }
    };
    for line in reader.lines() {
        let line = line.map_err(unreadable)?;
        if line.is_empty() {
            if !data.is_empty() {
                if let Some(done) = handle(&data) {
                    return done;
                }
            }
            data.clear();
        } else if let Some(rest) = line.strip_prefix("data:") {
            if !data.is_empty() {
                data.push('\n');
            }
            data.push_str(rest.strip_prefix(' ').unwrap_or(rest));
        }
    }
    if !data.is_empty() {
        if let Some(done) = handle(&data) {
            return done;
        }
    }
    if chat.started && !chat.finish.is_null() {
        return Ok(chat.finish());
    }
    Err(Trouble::CutOff.headline().into())
}

pub fn describe_plan(status: u16, body: &str) -> String {
    let value = serde_json::from_str::<Value>(body).ok();
    if let Some(text) = value.as_ref().and_then(plan_error) {
        return text;
    }
    let headline = match status {
        400 => Trouble::PlanRejected,
        401 => Trouble::PlanSignIn,
        403 => Trouble::PlanRegion,
        404 => Trouble::PlanNoModel,
        429 => Trouble::PlanLimit,
        500..=599 => Trouble::PlanServer,
        _ => return describe(status, body),
    }
    .headline();
    let detail = describe(status, body);
    if crate::brief(&detail) == tell(TOO_LONG) {
        return detail;
    }
    let raw = detail.split_once('\n').map_or("", |(_, raw)| raw);
    crate::fault(headline, raw)
}

pub fn plan_error_text(code: &str, param: Option<&str>) -> Option<String> {
    Some(match code {
        "subscription_sharing_usage_limit_exceeded" => {
            say!("ChatGPT のプランの利用上限に達しました。使用量は {url} で確認できます。", url = USAGE_URL)
        }
        "subscription_sharing_user_not_eligible" => {
            Trouble::PlanNotEligible.headline().into()
        }
        "subscription_sharing_usage_unavailable" | "subscription_sharing_user_unavailable" => {
            say!("ChatGPT のプランが一時的に使えません。少し待ってから送り直してください。").into()
        }
        "subscription_sharing_unsupported_capability" if param == Some("model") => {
            Trouble::PlanNoModel.headline().into()
        }
        "subscription_sharing_unsupported_capability" => crate::fault(
            say!("ChatGPT のプランでは使えない指定があります。「設定」のモデルと考える深さを確認してください。"),
            param.unwrap_or_default(),
        ),
        "subscription_sharing_invalid_user" => tell(SIGNED_OUT).into(),
        "subscription_sharing_route_not_supported"
        | "chatpass_v2_scope_not_authorized"
        | "chatpass_v2_invalid_authorization_context" => {
            crate::fault(say!("ChatGPT のプランでの呼び出しが受け付けられませんでした。"), code)
        }
        _ => return None,
    })
}

pub fn error_message(response: &Value) -> Option<String> {
    let error = response.get("error")?;
    error
        .get("message")
        .and_then(Value::as_str)
        .or_else(|| error.as_str())
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plan_refusal_names_the_plan_and_not_an_api_key() {
        for (status, body, kind) in [
            (
                400,
                json!({"error":{"message":"q7xk2mvp"}}),
                Trouble::PlanRejected,
            ),
            (401, json!({}), Trouble::PlanSignIn),
            (403, json!({}), Trouble::PlanRegion),
            (404, json!({}), Trouble::PlanNoModel),
            (429, json!({}), Trouble::PlanLimit),
            (503, json!({}), Trouble::PlanServer),
            (
                400,
                json!({"error":{"code":"subscription_sharing_unsupported_capability","param":"model"}}),
                Trouble::PlanNoModel,
            ),
        ] {
            let error = describe_plan(status, &body.to_string());
            assert!(kind.shows(&error), "{status} {error}");
            assert!(!Trouble::Key.shows(&error), "{status} {error}");
        }
        let used = json!({"error":{"code":"subscription_sharing_usage_limit_exceeded"}});
        let error = describe_plan(429, &used.to_string());
        assert!(crate::brief(&error).contains(USAGE_URL), "{error}");
        let long = json!({"error":{"code":"context_length_exceeded"}}).to_string();
        assert!(Trouble::TooLong.shows(&describe_plan(400, &long)));
    }
}
