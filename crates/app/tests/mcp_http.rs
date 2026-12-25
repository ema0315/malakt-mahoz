use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::time::{Duration, Instant};

use malakt_core::{lock, Store};
use malakt_mahoz::mcp;
use malakt_mahoz::mcp_http::{Config, Http, OpenError, PortMode, Slot};
use serde_json::{json, Value};

fn send(port: u16, raw: &str) -> (u16, Vec<(String, String)>, String) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.write_all(raw.as_bytes()).unwrap();
    let mut reader = BufReader::new(stream);
    let mut status = String::new();
    reader.read_line(&mut status).unwrap();
    let code = status.split(' ').nth(1).unwrap().parse().unwrap();
    let mut headers = Vec::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        if line.trim().is_empty() {
            break;
        }
        let (name, value) = line.split_once(':').unwrap();
        headers.push((name.to_ascii_lowercase(), value.trim().to_owned()));
    }
    let length: usize = headers
        .iter()
        .find(|(n, _)| n == "content-length")
        .unwrap()
        .1
        .parse()
        .unwrap();
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    (code, headers, String::from_utf8(body).unwrap())
}

fn post(port: u16, extra: &str, body: &Value) -> (u16, Vec<(String, String)>, String) {
    let body = body.to_string();
    send(
        port,
        &format!(
            "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\n\
             Accept: application/json, text/event-stream\r\n{extra}Content-Length: {}\r\n\
             Connection: close\r\n\r\n{body}",
            body.len()
        ),
    )
}

fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, v)| v.as_str())
}

fn call(name: &str, args: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call",
           "params": {"name": name, "arguments": args}})
}

#[test]
fn answers_mcp_over_http_with_keys() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    let mut app = Store::open(&path).unwrap();
    let http = Http::start(path.clone(), 0).unwrap();
    let port = http.port();

    let (code, headers, body) = post(
        port,
        "",
        &json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": {"protocolVersion": "2025-06-18",
                           "clientInfo": {"name": "Claude Code", "version": "1"}}}),
    );
    assert_eq!(code, 200, "{body}");
    let session = header(&headers, "mcp-session-id").unwrap().to_owned();
    let reply: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(reply["result"]["serverInfo"]["name"], mcp::NAME);
    let (code, _, body) = post(
        port,
        &format!("Mcp-Session-Id: {session}\r\n"),
        &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
    );
    assert_eq!((code, body.as_str()), (202, ""));

    let with_session = format!("Mcp-Session-Id: {session}\r\n");
    let (code, _, body) = post(
        port,
        &with_session,
        &call("create_task", json!({"title": "HTTP から"})),
    );
    assert_eq!(code, 200);
    let reply: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(reply["result"]["isError"], false, "{body}");
    let titles: Vec<String> = app
        .tasks(malakt_core::Scope::All, &Default::default())
        .unwrap()
        .into_iter()
        .map(|t| t.title)
        .collect();
    assert_eq!(titles, vec!["HTTP から".to_owned()]);

    let rule = app.keyless_rules().unwrap().remove(0);
    app.remove_keyless_rule(&rule.id).unwrap();
    let (_, _, body) = post(port, &with_session, &call("list_tasks", json!({})));
    let reply: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(reply["result"]["isError"], true);
    assert_eq!(reply["result"]["content"][0]["text"], mcp::NEEDS_KEY);
    let issued = app.issue_access_key("HTTP", true, false).unwrap();
    let bearer = format!("{with_session}Authorization: Bearer {}\r\n", issued.secret);
    let (_, _, body) = post(port, &bearer, &call("list_tasks", json!({})));
    let reply: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(reply["result"]["isError"], false, "{body}");
    let (_, _, body) = post(port, &bearer, &call("create_task", json!({"title": "x"})));
    let reply: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(reply["result"]["isError"], true);
    lock::enable(&mut app).unwrap();
    let (_, _, body) = post(port, &bearer, &call("list_tasks", json!({})));
    let reply: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(reply["result"]["content"][0]["text"], mcp::LOCKED);

    let (code, _, body) = post(
        port,
        "",
        &json!([{"jsonrpc": "2.0", "id": 5, "method": "ping"},
                {"jsonrpc": "2.0", "method": "notifications/initialized"}]),
    );
    assert_eq!(code, 200);
    let reply: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(reply.as_array().unwrap().len(), 1);
    assert_eq!(reply[0]["id"], 5);

    let close = format!(
        "DELETE /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nMcp-Session-Id: {session}\r\n\
         Connection: close\r\n\r\n"
    );
    assert_eq!(send(port, &close).0, 200);
    assert_eq!(send(port, &close).0, 404);
    let (code, _, _) = post(port, &with_session, &call("list_tasks", json!({})));
    assert_eq!(code, 404);
    drop(http);
}

#[test]
fn refuses_other_sites_and_other_paths() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    Store::open(&path).unwrap();
    let http = Http::start(path, 0).unwrap();
    let port = http.port();
    let ping = json!({"jsonrpc": "2.0", "id": 1, "method": "ping"});
    let (code, _, _) = post(port, "Origin: https://ij8nrifm.example\r\n", &ping);
    assert_eq!(code, 403);
    let (code, _, _) = post(port, &format!("Origin: http://localhost:{port}\r\n"), &ping);
    assert_eq!(code, 200);
    let body = ping.to_string();
    let raw = format!(
        "POST /mcp HTTP/1.1\r\nHost: evil.example:{port}\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n{body}",
        body.len()
    );
    assert_eq!(send(port, &raw).0, 403);
    let get = |path: &str| {
        format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n")
    };
    assert_eq!(send(port, &get("/")).0, 404);
    let (code, headers, _) = send(port, &get("/mcp"));
    assert_eq!(code, 405);
    assert_eq!(header(&headers, "allow"), Some("POST, DELETE"));
    let raw = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: 2\r\n\
         Connection: close\r\n\r\n{{x"
    );
    let (code, _, body) = send(port, &raw);
    assert_eq!(code, 400);
    assert!(body.contains("-32700"), "{body}");
    let (code, _, _) = post(port, "Mcp-Session-Id: nope\r\n", &ping);
    assert_eq!(code, 404);
}

#[test]
fn keeps_the_connection_and_reads_chunks() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    Store::open(&path).unwrap();
    let http = Http::start(path, 0).unwrap();
    let port = http.port();
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let body = json!({"jsonrpc": "2.0", "id": 1, "method": "ping"}).to_string();
    let (a, b) = body.split_at(10);
    let raw = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: {}\r\n\r\n{body}\
         POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nTransfer-Encoding: chunked\r\n\
         Connection: close\r\n\r\n{:x}\r\n{a}\r\n{:x}\r\n{b}\r\n0\r\n\r\n",
        body.len(),
        a.len(),
        b.len()
    );
    stream.write_all(raw.as_bytes()).unwrap();
    let mut all = String::new();
    stream.read_to_string(&mut all).unwrap();
    assert_eq!(all.matches("HTTP/1.1 200 OK").count(), 2, "{all}");
    assert_eq!(all.matches(r#""id":1"#).count(), 2, "{all}");
}

fn open_once_free(slot: &Slot, path: &Path, config: &Config) -> u16 {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match slot.open(path, config) {
            Ok(port) => return port,
            Err(error) => assert!(Instant::now() < deadline, "{error}"),
        }
    }
}

fn wait_until_refused(port: u16) {
    let deadline = Instant::now() + Duration::from_secs(5);
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    while TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_ok() {
        assert!(
            Instant::now() < deadline,
            "ポート {port} ニャーニャー泣いていた"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn bind_outside_ephemeral_ports() -> TcpListener {
    (24000..32000)
        .find_map(|port| {
            let addr = SocketAddr::from(([127, 0, 0, 1], port));
            if TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_ok() {
                return None;
            }
            TcpListener::bind(addr).ok()
        })
        .expect("24000〜31999 に、は書生という人間中で一番獰悪な種族であった")
}

#[test]
fn a_fixed_port_that_is_taken_is_refused_and_opens_once_free() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    let _store = Store::open(&path).unwrap();
    let slot = Slot::default();
    let taken = bind_outside_ephemeral_ports();
    let busy = taken.local_addr().unwrap().port();

    let fixed = Config {
        autostart: false,
        mode: PortMode::Fixed,
        port: busy,
    };
    let error = slot.open(&path, &fixed).unwrap_err();
    assert_eq!(
        error,
        OpenError::Busy {
            port: busy,
            ours: false
        }
    );
    let text = error.to_string();
    assert!(
        text.contains(&format!("ポート {busy} はほかのアプリ")),
        "{text}"
    );
    assert!(!text.contains("os error"), "{text}");
    assert_eq!(slot.port(), None);

    drop(taken);
    assert_eq!(open_once_free(&slot, &path, &fixed), busy);
    assert_eq!(slot.port(), Some(busy));
    slot.close();
    assert_eq!(slot.port(), None);
    wait_until_refused(busy);
}

#[test]
fn an_automatic_port_avoids_a_taken_one_and_stays_when_a_fixed_one_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    let _store = Store::open(&path).unwrap();
    let slot = Slot::default();
    let taken = bind_outside_ephemeral_ports();
    let busy = taken.local_addr().unwrap().port();
    let auto = Config {
        autostart: false,
        mode: PortMode::Auto,
        port: busy,
    };
    let port = slot.open(&path, &auto).unwrap();
    assert_ne!(port, busy);
    assert_eq!(slot.port(), Some(port));
    let ping = json!({"jsonrpc": "2.0", "id": 1, "method": "ping"});
    assert_eq!(post(port, "", &ping).0, 200);
    assert_eq!(slot.open(&path, &auto).unwrap(), port);

    let fixed = Config {
        mode: PortMode::Fixed,
        ..auto
    };
    assert!(slot.open(&path, &fixed).is_err());
    assert_eq!(slot.port(), Some(port));
    assert_eq!(post(port, "", &ping).0, 200);
}

#[test]
fn a_port_taken_by_this_app_is_told_as_ours() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    let _store = Store::open(&path).unwrap();
    let slot = Slot::default();
    let other = Http::start(path.clone(), 0).unwrap();
    let theirs = Config {
        autostart: false,
        mode: PortMode::Fixed,
        port: other.port(),
    };
    assert_eq!(
        slot.open(&path, &theirs).unwrap_err(),
        OpenError::Busy {
            port: other.port(),
            ours: true
        }
    );
}

#[test]
fn a_taken_port_is_refused_soon_after_closing_another() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    let _store = Store::open(&path).unwrap();
    let slot = Slot::default();
    let taken = bind_outside_ephemeral_ports();
    let busy = taken.local_addr().unwrap().port();
    let auto = Config {
        autostart: false,
        mode: PortMode::Auto,
        port: busy,
    };
    slot.open(&path, &auto).unwrap();
    slot.close();
    let fixed = Config {
        mode: PortMode::Fixed,
        ..auto
    };
    let started = Instant::now();
    assert_eq!(
        slot.open(&path, &fixed).unwrap_err(),
        OpenError::Busy {
            port: busy,
            ours: false
        }
    );
    assert!(started.elapsed() < Duration::from_secs(3));
}
