#[path = "../../core/tests/common/executable.rs"]
mod executable;

use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use malakt_core::{door, home, Store};
use serde_json::{json, Value};

fn malakt(db: &Path, args: &[&str], input: &str) -> String {
    let mut child = Command::new(env!("CARGO_BIN_EXE_malakt"))
        .args(args)
        .env("MALAKT_MAHOZ_DB", db)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(input.as_bytes()).unwrap();
    drop(stdin);
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{args:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn print_sends_the_words_and_the_pipe_and_prints_the_reply() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("q7.sqlite3");
    let door = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", door.local_addr().unwrap());
    let served = std::thread::spawn(move || {
        let (stream, _) = door.accept().unwrap();
        let mut reader = BufReader::new(stream);
        let mut size = 0;
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let line = line.trim().to_lowercase();
            if let Some(length) = line.strip_prefix("content-length:") {
                size = length.trim().parse().unwrap();
            }
            if line.is_empty() {
                break;
            }
        }
        let mut body = vec![0; size];
        reader.read_exact(&mut body).unwrap();
        let text = json!({"choices": [{"message": {"content": "w4n9zt"}}]}).to_string();
        let head = format!(
            "HTTP/1.1 200 q7\r\ncontent-type: application/json\r\n\
             content-length: {}\r\nconnection: close\r\n\r\n",
            text.len()
        );
        let mut stream = reader.into_inner();
        stream.write_all((head + &text).as_bytes()).unwrap();
        String::from_utf8(body).unwrap()
    });
    {
        let mut store = Store::open(&db).unwrap();
        let bot = store.ai_bots().unwrap().remove(0);
        let custom = json!([{"n": 3, "name": "w5t2", "url": url, "api": "openai"}]);
        let own = json!({&bot.id: {"provider": "custom-3", "model": "k3v8", "effort": "high"}});
        for (key, value) in [("ai.custom", custom), ("ai.bot.ai", own)] {
            store.set_setting(key, Some(&value.to_string())).unwrap();
        }
    }
    assert_eq!(malakt(&db, &["-p", "x6r82k"], "m9z4q\n"), "w4n9zt\n");
    let asked: Value = serde_json::from_str(&served.join().unwrap()).unwrap();
    assert!(asked.to_string().contains("x6r82k\\n\\nm9z4q"));
    let store = Store::open(&db).unwrap();
    assert!(store
        .setting("ai.chats")
        .unwrap()
        .unwrap()
        .contains("x6r82k"));
}

fn asked_through_the_app(last: Value) -> (std::process::Output, Value) {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("q7.sqlite3");
    Store::open(&db).unwrap();
    drop(home::while_app_closed(&db).unwrap());
    let app = std::fs::File::open(home::running_file(&db)).unwrap();
    app.lock().unwrap();
    let listener = door::open(&door::of_app(&db), "w5t2", 0).unwrap();
    let served = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut asks = door::hear::<Value>(stream.try_clone().unwrap());
        let mut next = |what: &str| asks.find(|ask| ask["do"] == what).unwrap();
        let chat = next("say")["chat"].clone();
        let asking = json!({"event": "chat", "chat": chat, "running": true,
            "text": "", "asks": {"id": 3, "text": "k3v8"}});
        door::say(&mut stream, &asking).unwrap();
        let decided = next("decide");
        let mut told = last;
        told["event"] = json!("chat");
        told["chat"] = chat;
        told["running"] = json!(false);
        door::say(&mut stream, &told).unwrap();
        (decided, stream)
    });
    let out = Command::new(env!("CARGO_BIN_EXE_malakt"))
        .args(["-p", "x6r82k"])
        .env("MALAKT_MAHOZ_DB", &db)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let (decided, _stream) = served.join().unwrap();
    (out, decided)
}

#[test]
fn print_through_the_running_app_denies_what_needs_permission() {
    let (out, decided) = asked_through_the_app(json!({"text": "w4n9zt"}));
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout), "w4n9zt\n");
    assert!(String::from_utf8_lossy(&out.stderr).contains("k3v8"));
    assert_eq!(decided["ask"], 3);
    assert_eq!(decided["answer"], "deny");
}

#[test]
fn print_through_the_running_app_fails_when_the_reply_ended_in_an_error() {
    let last = json!({"text": "w4n9zt", "failed": "m9z4q"});
    let (out, _) = asked_through_the_app(last);
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    assert!(String::from_utf8_lossy(&out.stderr).contains("m9z4q"));
}

#[test]
fn an_app_command_typed_here_is_handed_to_the_app_beside_it() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("q7xk2mvp");
    std::fs::create_dir(&bin).unwrap();
    let terminal = bin.join(format!("malakt{}", std::env::consts::EXE_SUFFIX));
    executable::copy(env!("CARGO_BIN_EXE_malakt"), &terminal);
    let out = Command::new(&terminal)
        .arg("tasks")
        .env("MALAKT_MAHOZ_DB", dir.path().join("q7.sqlite3"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("malakt-mahoz"));
}

#[test]
fn the_version_is_one_line_however_it_is_asked() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("q7.sqlite3");
    let wanted = format!("malakt {}\n", env!("CARGO_PKG_VERSION"));
    for args in ["version", "--version", "-V"] {
        assert_eq!(malakt(&db, &[args], ""), wanted);
    }
}

#[cfg(unix)]
#[test]
fn the_app_is_opened_on_the_database_of_the_terminal() {
    let dir = tempfile::tempdir().unwrap();
    let malakt = dir.path().join(home::TERMINAL_BINARY);
    executable::copy(env!("CARGO_BIN_EXE_malakt"), &malakt);
    let told = dir.path().join("told");
    let part = dir.path().join("part");
    let script = format!(
        "#!/bin/sh\nprintf %s \"${}\" > '{}'\nmv '{}' '{}'\n",
        home::ENV_DB,
        part.display(),
        part.display(),
        told.display()
    );
    executable::write(&dir.path().join(home::APP_BINARY), &script);
    let db = dir.path().join("q7.sqlite3");
    let opened = Command::new(&malakt)
        .arg(home::OPEN_APP)
        .env(home::ENV_DB, &db)
        .status()
        .unwrap();
    assert!(opened.success());
    let start = std::time::Instant::now();
    while !told.exists() {
        assert!(
            start.elapsed() < std::time::Duration::from_secs(20),
            "アプリが起動する"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(
        std::fs::read_to_string(&told).unwrap(),
        db.to_string_lossy()
    );
}
