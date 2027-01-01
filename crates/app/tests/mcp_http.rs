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
fn open_to_other_machines_still_refuses_other_sites() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    Store::open(&path).unwrap();
    let http = Http::start_at(path, "0.0.0.0", 0).unwrap();
    let port = http.port();
    let body = json!({"jsonrpc": "2.0", "id": 1, "method": "ping"}).to_string();
    let ask_at = |host: &str, origin: &str| {
        let raw = format!(
            "POST /mcp HTTP/1.1\r\nHost: {host}:{port}\r\n{origin}Content-Length: {}\r\n\
             Connection: close\r\n\r\n{body}",
            body.len()
        );
        send(port, &raw).0
    };
    let ask = |origin: &str| ask_at("192.0.2.7", origin);
    assert_eq!(ask("Origin: http://q7xk2mvp.example\r\n"), 403);
    assert_eq!(ask(""), 401);
    assert_eq!(ask(&format!("Origin: http://192.0.2.7:{port}\r\n")), 401);
    let named = format!("Origin: http://q7xk2mvp.example:{port}\r\n");
    assert_eq!(ask_at("q7xk2mvp.example", &named), 401);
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
        ..Config::default()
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
        ..Config::default()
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
        ..Config::default()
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
        ..Config::default()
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

#[test]
fn a_key_renamed_limited_or_revoked_takes_effect_on_the_next_call_of_the_same_connection() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    let mut app = Store::open(&path).unwrap();
    let http = Http::start(path.clone(), 0).unwrap();
    let port = http.port();
    let (_, headers, _) = post(
        port,
        "",
        &json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": {"protocolVersion": "2025-06-18",
                           "clientInfo": {"name": "q7xk2mvp", "version": "1"}}}),
    );
    let session = format!(
        "Mcp-Session-Id: {}\r\n",
        header(&headers, "mcp-session-id").unwrap()
    );
    let rule = app.keyless_rules().unwrap().remove(0);
    app.remove_keyless_rule(&rule.id).unwrap();
    let reader = app.issue_access_key("q7xk2mvp", true, false).unwrap();
    let writer = app.issue_access_key("r3ntb9zs", false, false).unwrap();
    let as_key = |secret: &str| format!("{session}Authorization: Bearer {secret}\r\n");
    let reader_auth = as_key(&reader.secret);
    let writer_auth = as_key(&writer.secret);
    let text_of = |body: &str| -> (bool, String) {
        let reply: Value = serde_json::from_str(body).unwrap();
        (
            reply["result"]["isError"].as_bool().unwrap(),
            reply["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .to_owned(),
        )
    };

    let (code, _, body) = post(
        port,
        &reader_auth,
        &call("create_task", json!({"title": "x"})),
    );
    let (is_error, text) = text_of(&body);
    assert_eq!(code, 200);
    assert!(is_error);
    assert!(
        text.contains("q7xk2mvp") && text.contains("読み取りのみ"),
        "{text}"
    );
    let (_, _, body) = post(port, &reader_auth, &call("list_tasks", json!({})));
    assert!(!text_of(&body).0, "{body}");

    let (_, _, body) = post(
        port,
        &writer_auth,
        &call("create_task", json!({"title": "x"})),
    );
    assert!(!text_of(&body).0, "{body}");
    assert_eq!(
        app.tasks(malakt_core::Scope::All, &Default::default())
            .unwrap()
            .len(),
        1
    );

    let patch = malakt_core::access::KeyPatch {
        name: Some("a9kd2wq5".to_owned()),
        read_only: Some(true),
        ..Default::default()
    };
    app.update_access_key(&writer.key.id, &patch).unwrap();
    let (_, _, body) = post(
        port,
        &writer_auth,
        &call("create_task", json!({"title": "y"})),
    );
    let (is_error, text) = text_of(&body);
    assert!(is_error);
    assert!(
        text.contains("a9kd2wq5") && text.contains("読み取りのみ"),
        "{text}"
    );
    assert_eq!(
        app.tasks(malakt_core::Scope::All, &Default::default())
            .unwrap()
            .len(),
        1
    );

    app.revoke_access_key(&writer.key.id).unwrap();
    let (code, _, body) = post(port, &writer_auth, &call("list_tasks", json!({})));
    assert_eq!(code, 200);
    assert_eq!(
        text_of(&body),
        (true, malakt_mahoz::mcp::BAD_KEY.to_owned())
    );
    let (_, _, body) = post(
        port,
        &reader_auth,
        &call("list_tasks", json!({"include_done": true})),
    );
    assert!(!text_of(&body).0, "{body}");
    drop(http);
}

#[test]
fn an_agent_writes_a_task_and_artifact_and_the_app_edits_them_too() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    let mut app = Store::open(&path).unwrap();
    app.ensure_self().unwrap();
    let mine = app.create_workspace(None, "q7xk2mvp").unwrap();
    let other = app.create_workspace(None, "r3ntb9zs").unwrap();
    let elsewhere = app
        .create_task(Some(&other.id), &malakt_core::TaskDraft::titled("a9kd2wq5"))
        .unwrap();
    let rule = app.keyless_rules().unwrap().remove(0);
    app.remove_keyless_rule(&rule.id).unwrap();
    let issued = app.issue_access_key("e5hz1ufn", false, false).unwrap();
    let http = Http::start(path.clone(), 0).unwrap();
    let port = http.port();
    let (_, headers, _) = post(
        port,
        "",
        &json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": {"protocolVersion": "2025-06-18",
                           "clientInfo": {"name": "e5hz1ufn", "version": "1"}}}),
    );
    let auth = format!(
        "Mcp-Session-Id: {}\r\nAuthorization: Bearer {}\r\n",
        header(&headers, "mcp-session-id").unwrap(),
        issued.secret
    );
    let result = |body: &str| -> Value {
        let reply: Value = serde_json::from_str(body).unwrap();
        assert_eq!(reply["result"]["isError"], false, "{body}");
        serde_json::from_str(reply["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
    };

    let (_, _, body) = post(
        port,
        &auth,
        &call(
            "create_task",
            json!({"title": "y7ms2cpk", "workspace_id": mine.id, "status": "in_process"}),
        ),
    );
    let task = result(&body)["id"].as_str().unwrap().to_owned();
    post(
        port,
        &auth,
        &call(
            "add_comment",
            json!({"task_id": task, "body": "吾輩は猫である"}),
        ),
    );
    let (_, _, body) = post(
        port,
        &auth,
        &call("list_tasks", json!({"workspace_id": other.id})),
    );
    let listed = result(&body);
    assert_eq!(listed["total"], 1, "{listed}");
    assert_eq!(listed["tasks"][0]["id"], elsewhere.id.as_str());
    let (_, _, body) = post(
        port,
        &auth,
        &call("update_task", json!({"id": task, "status": "completed"})),
    );
    assert_eq!(result(&body)["status"], "completed");

    let (_, _, body) = post(
        port,
        &auth,
        &call(
            "create_artifact",
            json!({"title": "b4qw8rtz", "kind": "markdown", "content": "# 名前はまだ無い", "task_id": task}),
        ),
    );
    let page = result(&body)["id"].as_str().unwrap().to_owned();
    app.update_artifact(
        &page,
        &malakt_core::artifact::Patch {
            body: Some("# 書生という人間".to_owned()),
            ..Default::default()
        },
    )
    .unwrap();
    let (_, _, body) = post(
        port,
        &auth,
        &call(
            "update_artifact",
            json!({"id": page, "content": "# 煮て食うという話"}),
        ),
    );
    assert_eq!(result(&body)["id"], page.as_str());
    let (_, _, body) = post(port, &auth, &call("get_artifact", json!({"id": page})));
    assert_eq!(result(&body)["content"], "# 煮て食うという話");
    let (_, _, body) = post(
        port,
        &auth,
        &call("list_artifact_versions", json!({"id": page})),
    );
    let versions = result(&body);
    assert_eq!(versions.as_array().unwrap().len(), 3, "{versions}");
    assert_eq!(versions[0]["n"], 3);
    assert_eq!(versions[0]["latest"], true);
    assert_eq!(versions[0]["by"], "e5hz1ufn");
    assert_eq!(
        app.artifact(&page).unwrap().task_id.as_deref(),
        Some(task.as_str())
    );
    assert_eq!(
        app.comments(&task).unwrap()[0].actor,
        malakt_core::Actor::agent("e5hz1ufn")
    );
    drop(http);
}

#[test]
fn undo_in_the_app_takes_back_only_the_apps_own_changes_after_an_agent_wrote() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    let mut app = Store::open(&path).unwrap();
    app.ensure_self().unwrap();
    let rule = app.keyless_rules().unwrap().remove(0);
    app.remove_keyless_rule(&rule.id).unwrap();
    let issued = app.issue_access_key("n6zjh3kc", false, false).unwrap();
    app.create_task(None, &malakt_core::TaskDraft::titled("吾輩は猫である"))
        .unwrap();
    app.undo_mark().unwrap();
    let http = Http::start(path.clone(), 0).unwrap();
    let port = http.port();
    let (_, headers, _) = post(
        port,
        "",
        &json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": {"protocolVersion": "2025-06-18",
                           "clientInfo": {"name": "n6zjh3kc", "version": "1"}}}),
    );
    let auth = format!(
        "Mcp-Session-Id: {}\r\nAuthorization: Bearer {}\r\n",
        header(&headers, "mcp-session-id").unwrap(),
        issued.secret
    );
    let (_, _, body) = post(
        port,
        &auth,
        &call("create_task", json!({"title": "名前はまだ無い"})),
    );
    let reply: Value = serde_json::from_str(&body).unwrap();
    let agent_task =
        serde_json::from_str::<Value>(reply["result"]["content"][0]["text"].as_str().unwrap())
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
    post(
        port,
        &auth,
        &call(
            "add_comment",
            json!({"task_id": agent_task, "body": "書生という人間"}),
        ),
    );
    app.create_task(None, &malakt_core::TaskDraft::titled("煮て食うという話"))
        .unwrap();
    app.undo_mark().unwrap();

    let titles = |app: &Store| -> Vec<String> {
        let mut titles: Vec<String> = app
            .tasks(malakt_core::Scope::All, &Default::default())
            .unwrap()
            .into_iter()
            .map(|t| t.title)
            .collect();
        titles.sort();
        titles
    };
    assert_eq!(
        titles(&app),
        vec!["名前はまだ無い", "吾輩は猫である", "煮て食うという話"]
    );
    assert!(app.undo().unwrap());
    assert_eq!(titles(&app), vec!["名前はまだ無い", "吾輩は猫である"]);
    assert_eq!(app.comments(&agent_task).unwrap()[0].body, "書生という人間");
    assert!(app.undo().unwrap());
    assert_eq!(titles(&app), vec!["名前はまだ無い"]);
    assert_eq!(app.comments(&agent_task).unwrap()[0].body, "書生という人間");
    drop(http);
}

#[test]
fn an_agent_adds_a_subtask_and_the_saved_view_follows_its_completion() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    let mut app = Store::open(&path).unwrap();
    app.ensure_self().unwrap();
    let rule = app.keyless_rules().unwrap().remove(0);
    app.remove_keyless_rule(&rule.id).unwrap();
    let issued = app.issue_access_key("j5rq8tgc", false, false).unwrap();
    let http = Http::start(path.clone(), 0).unwrap();
    let port = http.port();
    let (_, headers, _) = post(
        port,
        "",
        &json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": {"protocolVersion": "2025-06-18",
                           "clientInfo": {"name": "j5rq8tgc", "version": "1"}}}),
    );
    let auth = format!(
        "Mcp-Session-Id: {}\r\nAuthorization: Bearer {}\r\n",
        header(&headers, "mcp-session-id").unwrap(),
        issued.secret
    );
    let result = |body: &str| -> Value {
        let reply: Value = serde_json::from_str(body).unwrap();
        assert_eq!(reply["result"]["isError"], false, "{body}");
        serde_json::from_str(reply["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
    };

    let (_, _, body) = post(
        port,
        &auth,
        &call("create_workspace", json!({"name": "m2jx5ws8"})),
    );
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap()["result"]["isError"],
        false
    );
    let ws = app
        .workspaces()
        .unwrap()
        .into_iter()
        .find(|w| w.name == "m2jx5ws8")
        .unwrap()
        .id;

    let add = |title: &str, status: &str, parent: Option<&str>| -> String {
        let mut args = json!({"title": title, "workspace_id": ws, "status": status});
        if let Some(parent) = parent {
            args["parent_id"] = json!(parent);
        }
        let (_, _, body) = post(port, &auth, &call("create_task", args));
        result(&body)["id"].as_str().unwrap().to_owned()
    };
    let first = add("f6ng1ls5", "needs_action", None);
    add("d3wm6yx8", "in_process", None);
    let third = add("c9rt4hz1", "needs_action", None);
    let sub = add("h8sv2ub0", "needs_action", Some(&first));

    let everything = malakt_core::TaskFilter {
        include_descendants: true,
        ..Default::default()
    };
    let shown = |app: &Store, query: &malakt_core::view::ListQuery| -> Vec<String> {
        let tasks = app
            .tasks(malakt_core::Scope::Workspace(&ws), &everything)
            .unwrap();
        malakt_core::view::apply(&tasks, query, None)
            .into_iter()
            .map(|i| tasks[i].title.clone())
            .collect()
    };
    let saved = malakt_core::view::ListQuery {
        sort: malakt_core::view::Sort::Title,
        status: Some(malakt_core::Status::NeedsAction),
        ..Default::default()
    };
    assert_eq!(shown(&app, &saved), ["c9rt4hz1", "f6ng1ls5", "h8sv2ub0"]);
    let sub_of = app
        .tasks(malakt_core::Scope::Workspace(&ws), &everything)
        .unwrap()
        .into_iter()
        .find(|t| t.id == sub)
        .unwrap();
    assert_eq!(sub_of.parent_id.as_deref(), Some(first.as_str()));

    let (_, _, body) = post(
        port,
        &auth,
        &call("update_task", json!({"id": third, "status": "completed"})),
    );
    assert_eq!(result(&body)["status"], "completed");

    assert_eq!(shown(&app, &saved), ["f6ng1ls5", "h8sv2ub0"]);
    let closed = malakt_core::view::ListQuery {
        tab: malakt_core::view::Tab::Closed,
        ..Default::default()
    };
    assert_eq!(shown(&app, &closed), ["c9rt4hz1"]);
    drop(http);
}

#[test]
fn a_key_past_its_period_is_refused_until_the_period_is_extended_on_the_same_connection() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    let mut app = Store::open(&path).unwrap();
    app.ensure_self().unwrap();
    let rule = app.keyless_rules().unwrap().remove(0);
    app.remove_keyless_rule(&rule.id).unwrap();
    let issued = app.issue_access_key("t3dq6ncw", false, false).unwrap();
    let period = |expires: &str| malakt_core::access::KeyPatch {
        expires: Some(Some(expires.to_owned())),
        ..Default::default()
    };
    app.update_access_key(&issued.key.id, &period("2000-01-01"))
        .unwrap();
    let http = Http::start(path.clone(), 0).unwrap();
    let port = http.port();
    let (_, headers, _) = post(
        port,
        "",
        &json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": {"protocolVersion": "2025-06-18",
                           "clientInfo": {"name": "t3dq6ncw", "version": "1"}}}),
    );
    let auth = format!(
        "Mcp-Session-Id: {}\r\nAuthorization: Bearer {}\r\n",
        header(&headers, "mcp-session-id").unwrap(),
        issued.secret
    );
    let reply = |body: &str| -> Value { serde_json::from_str(body).unwrap() };

    let (_, _, body) = post(port, &auth, &call("list_tasks", json!({})));
    let refused = reply(&body);
    assert_eq!(refused["result"]["isError"], true, "{body}");
    assert!(
        refused["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("t3dq6ncw"),
        "{body}"
    );

    app.update_access_key(&issued.key.id, &period("2099-12-31"))
        .unwrap();
    let (_, _, body) = post(
        port,
        &auth,
        &call("create_task", json!({"title": "w9hb4kzr"})),
    );
    assert_eq!(reply(&body)["result"]["isError"], false, "{body}");
    let titles: Vec<String> = app
        .tasks(malakt_core::Scope::All, &Default::default())
        .unwrap()
        .into_iter()
        .map(|t| t.title)
        .collect();
    assert_eq!(titles, vec!["w9hb4kzr".to_owned()]);
    drop(http);
}

#[test]
fn a_webhook_queues_its_routine_only_with_a_key_that_may_write() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    let mut app = Store::open(&path).unwrap();
    let now = "2099-01-05 08:00";
    let made = app
        .create_routine(None, None, "h3nd8wzr", None, now)
        .unwrap();
    let patch = malakt_core::routine::RoutinePatch {
        hook: Some(true),
        prompt: Some("吾輩は猫である。".into()),
        ..Default::default()
    };
    app.update_routine(&made.id, &patch, now).unwrap();
    let key = app.issue_access_key("q7xk2m", false, true).unwrap().secret;
    let reader = app.issue_access_key("t4hz9w", true, true).unwrap().secret;
    let http = Http::start(path.clone(), 0).unwrap();
    let id = &made.id;
    let hook = |query: &str| {
        send(
            http.port(),
            &format!(
                "POST /webhook/{id}{query} HTTP/1.1\r\nHost: q7xk2mvp.example\r\n\
                 Content-Length: 6\r\nConnection: close\r\n\r\nw4n9zt"
            ),
        )
        .0
    };
    assert_eq!(hook(""), 401);
    assert_eq!(hook(&format!("?key={reader}")), 403);
    assert_eq!(app.claim_routine(now).unwrap(), None);
    assert_eq!(hook(&format!("?key={key}")), 202);
    assert_eq!(app.claim_routine(now).unwrap().unwrap().id, made.id);
}

#[test]
fn a_task_an_agent_adds_with_a_due_reaches_the_notices_and_the_agents_undo_takes_back_its_rename() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    let mut app = Store::open(&path).unwrap();
    app.ensure_self().unwrap();
    app.set_due_alert_hour(0).unwrap();
    let rule = app.keyless_rules().unwrap().remove(0);
    app.remove_keyless_rule(&rule.id).unwrap();
    let issued = app.issue_access_key("k5vw3tqn", false, false).unwrap();
    let http = Http::start(path.clone(), 0).unwrap();
    let port = http.port();
    let (_, headers, _) = post(
        port,
        "",
        &json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": {"protocolVersion": "2025-06-18",
                           "clientInfo": {"name": "k5vw3tqn", "version": "1"}}}),
    );
    let auth = format!(
        "Mcp-Session-Id: {}\r\nAuthorization: Bearer {}\r\n",
        header(&headers, "mcp-session-id").unwrap(),
        issued.secret
    );
    let result = |body: &str| -> Value {
        let reply: Value = serde_json::from_str(body).unwrap();
        assert_eq!(reply["result"]["isError"], false, "{body}");
        serde_json::from_str(reply["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
    };

    let (_, _, body) = post(
        port,
        &auth,
        &call(
            "create_task",
            json!({"title": "m7ae2rxs", "due": "2099-03-14"}),
        ),
    );
    let id = result(&body)["id"].as_str().unwrap().to_owned();
    let fires = app.task_fire_times(&id, Some("2099-03-14")).unwrap();
    assert!(!fires.is_empty());
    app.sweep_due_alerts(fires[0]).unwrap();
    let noticed = app
        .notices(20)
        .unwrap()
        .iter()
        .any(|n| n.task_id.as_deref() == Some(id.as_str()) && n.task_title == "m7ae2rxs");
    assert!(noticed);

    let (_, _, body) = post(
        port,
        &auth,
        &call("update_task", json!({"id": id, "title": "h2sn9wcq"})),
    );
    assert_eq!(result(&body)["title"], "h2sn9wcq");
    assert_eq!(app.task(&id).unwrap().title, "h2sn9wcq");

    let (_, _, body) = post(port, &auth, &call("undo", json!({})));
    result(&body);
    assert_eq!(app.task(&id).unwrap().title, "m7ae2rxs");
    drop(http);
}
