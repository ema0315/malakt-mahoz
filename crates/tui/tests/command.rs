use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use malakt_core::Store;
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

#[test]
fn an_app_command_typed_here_is_handed_to_the_app_beside_it() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("q7xk2mvp");
    std::fs::create_dir(&bin).unwrap();
    let terminal = bin.join(format!("malakt{}", std::env::consts::EXE_SUFFIX));
    std::fs::copy(env!("CARGO_BIN_EXE_malakt"), &terminal).unwrap();
    let out = Command::new(&terminal)
        .arg("tasks")
        .env("MALAKT_MAHOZ_DB", dir.path().join("q7.sqlite3"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("malakt-mahoz"));
}
