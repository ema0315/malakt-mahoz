use std::io::{Read, Write};
use std::net::TcpListener;

use malakt_ai::brief;
use malakt_ai::http::{get_text, post_form, post_json, post_json_with, probe};
use serde_json::{json, Value};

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

#[test]
fn json_is_posted_with_headers_and_the_reply_is_parsed() {
    let (url, server) = serve("200 OK", r#"{"ok":true}"#);
    let reply = post_json(
        &url,
        &[("x-api-key", "secret".into())],
        &json!({"model": "m", "text": "泣いていた"}),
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
fn text_is_fetched_and_broken_json_is_reported() {
    let (url, server) = serve("200 OK", "plain");
    assert_eq!(
        get_text(&url, &[("accept", "text/plain".into())]).unwrap(),
        "plain"
    );
    assert!(server.join().unwrap().starts_with("GET "));
    let (url, server) = serve("200 OK", "plain");
    let error = post_json(&url, &[], &json!({})).unwrap_err();
    server.join().unwrap();
    assert!(error.contains("返事を読めませんでした"));
    assert!(!error.contains("expected"));
    let (url, server) = serve("200 OK", "");
    let error = post_json(&url, &[], &json!({})).unwrap_err();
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
    let reply = post_json(&url, &[], &json!({"stream": true})).unwrap();
    server.join().unwrap();
    assert_eq!(reply["output"][0]["type"], "message");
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
        brief(&error),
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
fn an_error_status_is_told_with_its_detail() {
    let (url, server) = serve(
        "401 Unauthorized",
        r#"{"type":"error","error":{"message":"q7xk2mvp"}}"#,
    );
    let error = post_json(&url, &[], &json!({})).unwrap_err();
    server.join().unwrap();
    assert_eq!(
        brief(&error),
        "API キーが通りませんでした。「設定」で API キーを確かめてください。"
    );
    assert!(error.ends_with("401 q7xk2mvp"));

    let (url, server) = serve("404 Not Found", "y9fz3wqd");
    let error = get_text(&url, &[]).unwrap_err();
    server.join().unwrap();
    assert_eq!(
        brief(&error),
        "モデルが見つかりませんでした。「設定」でモデルを確かめてください。"
    );
    assert!(error.ends_with("404 y9fz3wqd"));
}
