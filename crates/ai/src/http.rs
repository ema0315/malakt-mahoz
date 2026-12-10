use std::time::Duration;

use serde_json::{json, Value};

use crate::wire::error_message;

const TIMEOUT: Duration = Duration::from_secs(15 * 60);

const STREAM_TIMEOUT: Duration = Duration::from_secs(60 * 60);

const PROBE_TIMEOUT: Duration = Duration::from_secs(3);

fn agent() -> ureq::Agent {
    agent_with(TIMEOUT)
}

fn agent_with(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(timeout))
        .user_agent(concat!("malakt-mahoz/", env!("CARGO_PKG_VERSION")))
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                .build(),
        )
        .build()
        .into()
}

pub const TOO_LONG: &str = "会話が長すぎて、モデルが一度に読める量を超えました。";

fn headline(status: Option<u16>, raw: &str) -> &'static str {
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
        return TOO_LONG;
    }
    if says(&["overloaded"]) {
        return "サーバーが混み合っています。少し待ってから送り直してください。";
    }
    match status {
        Some(401 | 403) => "API キーが通りませんでした。「設定」で API キーを確かめてください。",
        Some(404) => "モデルが見つかりませんでした。「設定」でモデルを確かめてください。",
        Some(429) => "利用の上限に達しました。少し待ってから送り直してください。",
        Some(500..=599) => "サーバーが応答できませんでした。少し待ってから送り直してください。",
        _ if says(&["rate_limit", "rate limit", "quota"]) => {
            "利用の上限に達しました。少し待ってから送り直してください。"
        }
        Some(_) => "サーバーがエラーを返しました。",
        None => "サーバーが返事の途中でエラーを返しました。",
    }
}

fn describe(status: u16, body: &str) -> String {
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
    crate::fault(headline(Some(status), body), format!("{status} {detail}"))
}

fn broke_off(event: &Value, detail: Option<String>) -> String {
    let raw = event.to_string();
    crate::fault(headline(None, &raw), detail.unwrap_or(raw))
}

fn no_connection(url: &str, e: impl std::fmt::Display) -> String {
    crate::fault(
        "サーバーに接続できませんでした。ネットワークとサーバーの URL を確かめてください。",
        format!("{url}: {e}"),
    )
}

fn unreadable(e: impl std::fmt::Display) -> String {
    crate::fault("返事を読めませんでした。もう一度送ってください。", e)
}

fn plan_error(value: &Value) -> Option<String> {
    let error = value.get("error")?;
    crate::chatgpt::error_text(
        error.get("code").and_then(Value::as_str)?,
        error.get("param").and_then(Value::as_str),
    )
}

pub fn post_json(url: &str, headers: &[(&str, String)], body: &Value) -> Result<Value, String> {
    post_json_with(url, headers, body, &|_| {})
}

pub fn post_json_with(
    url: &str,
    headers: &[(&str, String)],
    body: &Value,
    on_text: &dyn Fn(&str),
) -> Result<Value, String> {
    let streamed = body.get("stream").and_then(Value::as_bool) == Some(true);
    let timeout = if streamed { STREAM_TIMEOUT } else { TIMEOUT };
    let mut request = agent_with(timeout).post(url);
    for (name, value) in headers {
        request = request.header(*name, value);
    }
    let mut response = request.send_json(body).map_err(|e| no_connection(url, e))?;
    let status = response.status().as_u16();
    let stream = response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("text/event-stream"));
    if stream && (200..300).contains(&status) {
        let reader = std::io::BufReader::new(response.body_mut().as_reader());
        return read_events(reader, on_text);
    }
    let text = response.body_mut().read_to_string().map_err(unreadable)?;
    if !(200..300).contains(&status) {
        return Err(describe(status, &text));
    }
    read_reply(&text)
}

fn read_reply(text: &str) -> Result<Value, String> {
    if let Ok(value) = serde_json::from_str(text) {
        return Ok(value);
    }
    let events = text.lines().any(|line| line.starts_with("data:"));
    if events {
        return read_events(text.as_bytes(), &|_| {});
    }
    if text.trim().is_empty() {
        return Err("サーバーの返事が空でした。もう一度送ってください。".into());
    }
    Err("サーバーの返事を読めませんでした。もう一度送ってください。".into())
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
            block["input"] =
                match serde_json::from_str(&text) {
                    Ok(input) => input,
                    Err(_) if cut || text.trim().is_empty() => json!({}),
                    Err(e) => return Err(crate::fault(
                        "AI の返事のツールの呼び出しを読めませんでした。もう一度送ってください。",
                        format!("{name}: {e}"),
                    )),
                };
        }
        Ok(std::mem::take(&mut self.message))
    }
}

#[derive(Default)]
struct ChatAssembled {
    started: bool,
    content: String,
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

fn read_events(reader: impl std::io::BufRead, on_text: &dyn Fn(&str)) -> Result<Value, String> {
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
            Err(_) => {
                return Some(Err(
                    "サーバーの返事を読めませんでした。もう一度送ってください。".into(),
                ))
            }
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
    Err("返事が途中で切れました。もう一度送ってください。".into())
}

pub fn post_form(url: &str, pairs: &[(&str, String)]) -> Result<(u16, Value), String> {
    let mut response = agent()
        .post(url)
        .header("content-type", "application/x-www-form-urlencoded")
        .send(crate::chatgpt::form_encode(pairs))
        .map_err(|e| no_connection(url, e))?;
    let status = response.status().as_u16();
    let text = response.body_mut().read_to_string().map_err(unreadable)?;
    if text.trim().is_empty() {
        return Ok((status, Value::Null));
    }
    match serde_json::from_str(&text) {
        Ok(value) => Ok((status, value)),
        Err(_) if !(200..300).contains(&status) => Ok((
            status,
            json!({"detail": text.chars().take(300).collect::<String>()}),
        )),
        Err(_) => Err("サーバーの返事を読めませんでした。もう一度試してください。".into()),
    }
}

pub fn get_text(url: &str, headers: &[(&str, String)]) -> Result<String, String> {
    let mut request = agent().get(url);
    for (name, value) in headers {
        request = request.header(*name, value);
    }
    let mut response = request.call().map_err(|e| no_connection(url, e))?;
    let status = response.status().as_u16();
    let text = response.body_mut().read_to_string().map_err(unreadable)?;
    if !(200..300).contains(&status) {
        return Err(describe(status, &text));
    }
    Ok(text)
}

pub fn probe(url: &str, headers: &[(&str, String)]) -> Result<(u16, String), String> {
    let mut request = agent_with(PROBE_TIMEOUT).get(url);
    for (name, value) in headers {
        request = request.header(*name, value);
    }
    let mut response = request.call().map_err(|e| no_connection(url, e))?;
    let status = response.status().as_u16();
    let text = response.body_mut().read_to_string().map_err(unreadable)?;
    Ok((status, text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn serve(status: &str, body: &'static str) -> (String, std::thread::JoinHandle<String>) {
        serve_as(status, "application/json", body)
    }

    fn serve_as(
        status: &str,
        content_type: &'static str,
        body: &'static str,
    ) -> (String, std::thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1/test", listener.local_addr().unwrap());
        let status = status.to_owned();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut buffer = [0u8; 4096];
            loop {
                let n = stream.read(&mut buffer).unwrap();
                request.extend_from_slice(&buffer[..n]);
                let text = String::from_utf8_lossy(&request);
                let Some(head_end) = text.find("\r\n\r\n") else {
                    continue;
                };
                let length = text
                    .lines()
                    .find_map(|l| {
                        l.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .map(|v| v.trim().parse::<usize>().unwrap())
                    })
                    .unwrap_or(0);
                if request.len() >= head_end + 4 + length {
                    break;
                }
            }
            write!(
                stream,
                "HTTP/1.1 {status}\r\ncontent-type: {content_type}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
            String::from_utf8(request).unwrap()
        });
        (url, handle)
    }

    fn events(list: &[Value]) -> String {
        list.iter()
            .map(|e| format!("event: {}\ndata: {e}\n\n", e["type"].as_str().unwrap()))
            .collect()
    }

    #[test]
    fn message_streams_are_put_together_as_one_message() {
        let stream = events(&[
            json!({"type": "message_start", "message": {"id": "m", "role": "assistant", "content": [], "stop_reason": null, "usage": {"input_tokens": 3}}}),
            json!({"type": "content_block_start", "index": 0, "content_block": {"type": "thinking", "thinking": "", "signature": ""}}),
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "thinking_delta", "thinking": "も薄"}}),
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "signature_delta", "signature": "sig"}}),
            json!({"type": "content_block_stop", "index": 0}),
            json!({"type": "ping"}),
            json!({"type": "content_block_start", "index": 1, "content_block": {"type": "text", "text": ""}}),
            json!({"type": "content_block_delta", "index": 1, "delta": {"type": "text_delta", "text": "何と"}}),
            json!({"type": "content_block_delta", "index": 1, "delta": {"type": "text_delta", "text": "だけ"}}),
            json!({"type": "content_block_stop", "index": 1}),
            json!({"type": "content_block_start", "index": 2, "content_block": {"type": "tool_use", "id": "t", "name": "list_tasks", "input": {}}}),
            json!({"type": "content_block_delta", "index": 2, "delta": {"type": "input_json_delta", "partial_json": "{\"query\": "}}),
            json!({"type": "content_block_delta", "index": 2, "delta": {"type": "input_json_delta", "partial_json": "\"だ彼\"}"}}),
            json!({"type": "content_block_stop", "index": 2}),
            json!({"type": "content_block_start", "index": 3, "content_block": {"type": "tool_use", "id": "u", "name": "now", "input": {}}}),
            json!({"type": "content_block_stop", "index": 3}),
            json!({"type": "message_delta", "delta": {"stop_reason": "tool_use"}, "usage": {"output_tokens": 9}}),
            json!({"type": "message_stop"}),
        ]);
        let parts = std::sync::Mutex::new(Vec::new());
        let message = read_events(stream.as_bytes(), &|text| {
            parts.lock().unwrap().push(text.to_owned())
        })
        .unwrap();
        assert_eq!(*parts.lock().unwrap(), ["", "何と", "だけ"]);
        assert_eq!(
            message["content"],
            json!([
                {"type": "thinking", "thinking": "も薄", "signature": "sig"},
                {"type": "text", "text": "何とだけ"},
                {"type": "tool_use", "id": "t", "name": "list_tasks", "input": {"query": "だ彼"}},
                {"type": "tool_use", "id": "u", "name": "now", "input": {}},
            ])
        );
        assert_eq!(message["stop_reason"], "tool_use");
        assert_eq!(
            message["usage"],
            json!({"input_tokens": 3, "output_tokens": 9})
        );
        let reply = crate::wire::parse(crate::wire::Wire::Messages, &message).unwrap();
        assert_eq!(reply.calls.len(), 2);
        assert!(!reply.cut);
    }

    #[test]
    fn message_streams_cut_at_the_limit_keep_the_text_and_drop_the_half_call() {
        let stream = events(&[
            json!({"type": "message_start", "message": {"content": []}}),
            json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}),
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "ったそう"}}),
            json!({"type": "content_block_start", "index": 1, "content_block": {"type": "tool_use", "id": "t", "name": "add_task", "input": {}}}),
            json!({"type": "content_block_delta", "index": 1, "delta": {"type": "input_json_delta", "partial_json": "{\"title\": \"があ"}}),
            json!({"type": "message_delta", "delta": {"stop_reason": "max_tokens"}}),
            json!({"type": "message_stop"}),
        ]);
        let message = read_events(stream.as_bytes(), &|_| {}).unwrap();
        let reply = crate::wire::parse(crate::wire::Wire::Messages, &message).unwrap();
        assert!(reply.cut);
        assert_eq!(reply.text, "ったそう");
        assert!(reply.calls.is_empty());
    }

    #[test]
    fn message_streams_report_errors_broken_arguments_and_early_ends() {
        let failed = events(&[
            json!({"type": "message_start", "message": {"content": []}}),
            json!({"type": "error", "error": {"type": "overloaded_error", "message": "Overloaded"}}),
        ]);
        let error = read_events(failed.as_bytes(), &|_| {}).unwrap_err();
        assert_eq!(
            crate::brief(&error),
            "サーバーが混み合っています。少し待ってから送り直してください。"
        );
        assert!(error.contains("Overloaded"));
        let too_long = events(&[
            json!({"type": "error", "error": {"code": "context_length_exceeded", "message": "q7xk2mvp"}}),
        ]);
        let error = read_events(too_long.as_bytes(), &|_| {}).unwrap_err();
        assert_eq!(crate::brief(&error), TOO_LONG);
        assert!(error.ends_with("q7xk2mvp"));
        let other = format!("data: {}\n\n", json!({"error": {"message": "y9fz3wqd"}}));
        let error = read_events(other.as_bytes(), &|_| {}).unwrap_err();
        assert_eq!(
            crate::brief(&error),
            "サーバーが返事の途中でエラーを返しました。"
        );
        let broken = events(&[
            json!({"type": "message_start", "message": {"content": []}}),
            json!({"type": "content_block_start", "index": 0, "content_block": {"type": "tool_use", "id": "t", "name": "add_task", "input": {}}}),
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "input_json_delta", "partial_json": "{\"title\""}}),
            json!({"type": "message_delta", "delta": {"stop_reason": "tool_use"}}),
            json!({"type": "message_stop"}),
        ]);
        let error = read_events(broken.as_bytes(), &|_| {}).unwrap_err();
        assert_eq!(
            crate::brief(&error),
            "AI の返事のツールの呼び出しを読めませんでした。もう一度送ってください。"
        );
        assert!(error.contains("add_task"));
        let early = events(&[json!({"type": "message_start", "message": {"content": []}})]);
        assert!(read_events(early.as_bytes(), &|_| {})
            .unwrap_err()
            .contains("途中で切れました"));
    }

    #[test]
    fn json_is_posted_with_headers_and_the_reply_is_parsed() {
        let (url, server) = serve("200 OK", r#"{"ok":true}"#);
        let reply = post_json(
            &url,
            &[("x-api-key", "secret".into())],
            &serde_json::json!({"model": "m", "text": "泣いていた"}),
        )
        .unwrap();
        assert_eq!(reply["ok"], true);
        let request = server.join().unwrap();
        assert!(request.starts_with("POST /v1/test HTTP/1.1"));
        assert!(request.to_ascii_lowercase().contains("x-api-key: secret"));
        assert!(request.contains("泣いていた"));
        assert!(request
            .to_ascii_lowercase()
            .contains("user-agent: malakt-mahoz/"));
    }

    #[test]
    fn error_statuses_show_a_short_reason_and_keep_the_detail_below() {
        let (url, server) = serve(
            "401 Unauthorized",
            r#"{"type":"error","error":{"message":"q7xk2mvp"}}"#,
        );
        let error = post_json(&url, &[], &serde_json::json!({})).unwrap_err();
        server.join().unwrap();
        assert_eq!(
            crate::brief(&error),
            "API キーが通りませんでした。「設定」で API キーを確かめてください。"
        );
        assert!(error.ends_with("401 q7xk2mvp"));

        let (url, server) = serve("404 Not Found", "y9fz3wqd");
        let error = get_text(&url, &[]).unwrap_err();
        server.join().unwrap();
        assert_eq!(
            crate::brief(&error),
            "モデルが見つかりませんでした。「設定」でモデルを確かめてください。"
        );
        assert!(error.ends_with("404 y9fz3wqd"));

        for (status, body, headline) in [
            (
                429,
                "k3vn8rtc",
                "利用の上限に達しました。少し待ってから送り直してください。",
            ),
            (
                503,
                "k3vn8rtc",
                "サーバーが応答できませんでした。少し待ってから送り直してください。",
            ),
            (
                400,
                r#"{"error":{"code":"context_length_exceeded","message":"k3vn8rtc"}}"#,
                TOO_LONG,
            ),
            (400, "k3vn8rtc", "サーバーがエラーを返しました。"),
        ] {
            assert_eq!(
                crate::brief(&describe(status, body)),
                headline,
                "{status} {body}"
            );
        }
    }

    #[test]
    fn text_is_fetched_and_broken_json_is_reported() {
        let (url, server) = serve("200 OK", "plain");
        assert_eq!(
            get_text(&url, &[("accept", "text/plain".into())]).unwrap(),
            "plain"
        );
        assert!(server.join().unwrap().starts_with("GET "));
        let (url, server) = serve("200 OK", "plain");
        let error = post_json(&url, &[], &serde_json::json!({})).unwrap_err();
        server.join().unwrap();
        assert!(error.contains("返事を読めませんでした"));
        assert!(!error.contains("expected"));
        let (url, server) = serve("200 OK", "");
        let error = post_json(&url, &[], &serde_json::json!({})).unwrap_err();
        server.join().unwrap();
        assert!(error.contains("空でした"));
    }

    #[test]
    fn streams_without_the_stream_content_type_are_still_read() {
        let (url, server) = serve(
            "200 OK",
            "event: response.created\ndata: {\"type\":\"response.created\"}\n\n\
             event: response.completed\ndata: {\"type\":\"response.completed\",\"response\":{\"status\":\"completed\",\"output\":[{\"type\":\"message\"}]}}\n\n",
        );
        let reply = post_json(&url, &[], &serde_json::json!({"stream": true})).unwrap();
        server.join().unwrap();
        assert_eq!(reply["output"][0]["type"], "message");
    }

    #[test]
    fn streams_are_read_to_the_completed_response() {
        let stream = "event: response.created\ndata: {\"type\":\"response.created\"}\n\n\
            data: {\"type\":\"response.output_text.delta\",\"delta\":\"は\"}\n\n\
            data: {\"type\":\"response.completed\",\"response\":{\"status\":\"completed\",\"output\":[{\"type\":\"message\"}]}}\n\n";
        let parts = std::sync::Mutex::new(Vec::new());
        let response = read_events(stream.as_bytes(), &|text| {
            parts.lock().unwrap().push(text.to_owned())
        })
        .unwrap();
        assert_eq!(response["output"][0]["type"], "message");
        assert_eq!(*parts.lock().unwrap(), ["は"]);

        let stream = "data: {\"type\":\"response.output_item.done\",\"item\":{\"type\":\"function_call\"}}\n\n\
            data: {\"type\":\"response.completed\",\"response\":{\"status\":\"completed\"}}\n";
        let response = read_events(stream.as_bytes(), &|_| {}).unwrap();
        assert_eq!(response["output"][0]["type"], "function_call");

        let failed = "data: {\"type\":\"response.failed\",\"response\":{\"error\":{\"code\":\"subscription_sharing_usage_limit_exceeded\",\"message\":\"limit\"}}}\n\n";
        assert!(read_events(failed.as_bytes(), &|_| {})
            .unwrap_err()
            .contains("利用上限"));
        assert!(read_events(
            "data: {\"type\":\"response.created\"}\n\n".as_bytes(),
            &|_| {}
        )
        .unwrap_err()
        .contains("途中で切れました"));
    }

    #[test]
    fn plan_errors_before_the_stream_are_readable() {
        let error = describe(
            403,
            r#"{"error":{"code":"subscription_sharing_user_not_eligible","message":"no"}}"#,
        );
        assert!(error.contains("ChatGPT アカウントのプラン"));
        assert!(describe(503, r#"{"detail":"unavailable"}"#).contains("unavailable"));
    }

    #[test]
    fn forms_are_posted_and_empty_replies_read_as_null() {
        let (url, server) = serve("200 OK", "");
        let (status, body) = post_form(&url, &[("token", "a b".into())]).unwrap();
        assert_eq!((status, body), (200, Value::Null));
        let request = server.join().unwrap();
        assert!(request.ends_with("token=a%20b"));
        assert!(request
            .to_ascii_lowercase()
            .contains("content-type: application/x-www-form-urlencoded"));
        let (url, server) = serve("400 Bad Request", r#"{"error":"invalid_grant"}"#);
        let (status, body) = post_form(&url, &[]).unwrap();
        server.join().unwrap();
        assert_eq!(status, 400);
        assert_eq!(body["error"], "invalid_grant");
    }

    #[test]
    fn connection_failures_name_the_url() {
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let url = format!("http://127.0.0.1:{port}/");
        let error = get_text(&url, &[]).unwrap_err();
        assert_eq!(
            crate::brief(&error),
            "サーバーに接続できませんでした。ネットワークとサーバーの URL を確かめてください。"
        );
        assert!(error.contains(&url));
    }

    #[test]
    fn an_event_stream_is_read_as_it_arrives() {
        let (url, server) = serve_as(
            "200 OK",
            "text/event-stream",
            "data: {\"type\":\"response.output_text.delta\",\"delta\":\"うの\"}\n\n\
             data: {\"type\":\"response.output_text.delta\",\"delta\":\"てい\"}\n\n\
             data: {\"type\":\"response.completed\",\"response\":{\"status\":\"completed\",\"output\":[{\"type\":\"message\"}]}}\n\n",
        );
        let parts = std::sync::Mutex::new(Vec::new());
        let reply = post_json_with(&url, &[], &json!({"stream": true}), &|text| {
            parts.lock().unwrap().push(text.to_owned())
        })
        .unwrap();
        server.join().unwrap();
        assert_eq!(*parts.lock().unwrap(), ["うの", "てい"]);
        assert_eq!(reply["output"][0]["type"], "message");
    }

    #[test]
    fn a_chat_completions_stream_shows_text_and_assembles_tool_calls() {
        let chunk = |delta: Value, finish: Value| {
            json!({"id": "q7xk2mvp", "object": "chat.completion.chunk",
                   "choices": [{"index": 0, "delta": delta, "finish_reason": finish}]})
        };
        let stream = format!(
            "{}data: [DONE]\n\n",
            [
                chunk(json!({"role": "assistant", "content": ""}), Value::Null),
                chunk(json!({"content": "吾輩は"}), Value::Null),
                chunk(json!({"content": "猫である。"}), Value::Null),
                chunk(
                    json!({"tool_calls": [{"index": 0, "id": "y9fz3wqd", "type": "function",
                                           "function": {"name": "get_task", "arguments": "{\"id\":"}}]}),
                    Value::Null
                ),
                chunk(
                    json!({"tool_calls": [{"index": 0, "function": {"arguments": "\"1\"}"}}]}),
                    Value::Null
                ),
                chunk(json!({}), json!("tool_calls")),
            ]
            .iter()
            .map(|e| format!("data: {e}\n\n"))
            .collect::<String>()
        );
        let parts = std::sync::Mutex::new(Vec::new());
        let response = read_events(stream.as_bytes(), &|text| {
            parts.lock().unwrap().push(text.to_owned())
        })
        .unwrap();
        assert_eq!(*parts.lock().unwrap(), ["", "吾輩は", "猫である。"]);
        assert_eq!(
            response,
            json!({"choices": [{"finish_reason": "tool_calls", "message": {
                "role": "assistant",
                "content": "吾輩は猫である。",
                "tool_calls": [{"id": "y9fz3wqd", "type": "function",
                                "function": {"name": "get_task", "arguments": "{\"id\":\"1\"}"}}],
            }}]})
        );
        let reply = crate::wire::parse(crate::wire::Wire::Chat, &response).unwrap();
        assert_eq!(reply.text, "吾輩は猫である。");
        assert_eq!(reply.calls[0].args, json!({"id": "1"}));
    }

    #[test]
    fn a_probe_returns_the_status_and_text_as_they_are() {
        let (url, server) = serve("200 OK", "w7cz");
        assert_eq!(
            probe(&url, &[("authorization", "Bearer k3".into())]).unwrap(),
            (200, "w7cz".to_owned())
        );
        let request = server.join().unwrap();
        assert!(request.starts_with("GET /v1/test HTTP/1.1"));
        assert!(request
            .to_ascii_lowercase()
            .contains("authorization: bearer k3"));
    }

    #[test]
    fn citations_in_a_message_stream_are_kept_on_their_block() {
        let stream = events(&[
            json!({"type": "message_start", "message": {}}),
            json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}),
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "t"}}),
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "citations_delta", "citation": {"url": "https://q7xk2mvp.example/a"}}}),
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "citations_delta", "citation": {"url": "https://q7xk2mvp.example/b"}}}),
            json!({"type": "message_stop"}),
        ]);
        let message = read_events(stream.as_bytes(), &|_| {}).unwrap();
        assert_eq!(
            message["content"][0]["citations"],
            json!([
                {"url": "https://q7xk2mvp.example/a"},
                {"url": "https://q7xk2mvp.example/b"},
            ])
        );
    }

    #[test]
    fn data_split_over_lines_is_joined() {
        let stream = "data: {\"type\":\"response.completed\",\ndata: \"response\":{\"status\":\"completed\",\"output\":[{\"type\":\"message\"}]}}\n\n";
        let response = read_events(stream.as_bytes(), &|_| {}).unwrap();
        assert_eq!(response["status"], "completed");
    }
}
