use std::time::Duration;

use serde_json::{json, Value};

use crate::reach::unreached;
pub use crate::reply::TOO_LONG;
use crate::reply::{describe, describe_plan, read_events, read_reply, unreadable};

const TIMEOUT: Duration = Duration::from_secs(15 * 60);

const STREAM_TIMEOUT: Duration = Duration::from_secs(60 * 60);

const PROBE_HERE: Duration = Duration::from_secs(3);

const PROBE_AWAY: Duration = Duration::from_secs(8);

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
    let mut response = request.send_json(body).map_err(|e| unreached(url, &e))?;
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
        let plan = streamed && url == crate::chatgpt::RESPONSES_URL;
        return Err(if plan {
            describe_plan(status, &text)
        } else {
            describe(status, &text)
        });
    }
    read_reply(&text)
}

pub fn post_form(url: &str, pairs: &[(&str, String)]) -> Result<(u16, Value), String> {
    let mut response = agent()
        .post(url)
        .header("content-type", "application/x-www-form-urlencoded")
        .send(crate::chatgpt::form_encode(pairs))
        .map_err(|e| unreached(url, &e))?;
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
    let mut response = request.call().map_err(|e| unreached(url, &e))?;
    let status = response.status().as_u16();
    let text = response.body_mut().read_to_string().map_err(unreadable)?;
    if !(200..300).contains(&status) {
        return Err(describe(status, &text));
    }
    Ok(text)
}

pub fn probe(url: &str, headers: &[(&str, String)]) -> Result<(u16, String), String> {
    let here = url.starts_with("http://127.0.0.1:");
    let timeout = if here { PROBE_HERE } else { PROBE_AWAY };
    let mut request = agent_with(timeout).get(url);
    for (name, value) in headers {
        request = request.header(*name, value);
    }
    let mut response = request.call().map_err(|e| unreached(url, &e))?;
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
            "返事が途中で止まりました。もう一度送ってください。"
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
            (
                400,
                "k3vn8rtc",
                "モデルが、送った内容を受け付けませんでした。ほかのモデルを選んで送り直してください。",
            ),
            (
                400,
                "Unsupported value: 'reasoning_effort' does not support k3vn8rtc",
                "このモデルでは、選んだ考える深さを使えません。考える深さを「標準」にして送り直してください。",
            ),
            (
                402,
                "k3vn8rtc",
                "サービスの残高が足りません。サービスの支払いの画面で残高を確かめてください。",
            ),
            (408, "k3vn8rtc", "返事が時間内に届きませんでした。もう一度送ってください。"),
            (413, "k3vn8rtc", TOO_LONG),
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
            "サーバーに接続できませんでした。送り先が接続を受け付けませんでした。"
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
