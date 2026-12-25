#![allow(dead_code)]

use malakt_core::Store;
use malakt_mobile::{ask, conversation, request, Client};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

pub type Values = BTreeMap<String, String>;

fn completion(said: &Value) -> Value {
    let parts = match said {
        Value::Array(parts) => parts.clone(),
        one => vec![one.clone()],
    };
    let mut message = json!({"role": "assistant", "content": ""});
    let mut calls = Vec::new();
    for part in parts {
        if part.is_string() {
            message["content"] = part;
            continue;
        }
        let function = json!({"name": part["tool"], "arguments": part["args"].to_string()});
        calls.push(json!({"id": malakt_core::new_id(), "type": "function", "function": function}));
    }
    if !calls.is_empty() {
        message["tool_calls"] = json!(calls);
    }
    json!({"choices": [{"finish_reason": "stop", "message": message}]})
}

fn answer(stream: &TcpStream, reply: &dyn Fn(&Value) -> Value) {
    let mut lines = BufReader::new(stream);
    let mut size = 0;
    loop {
        let mut line = String::new();
        if lines.read_line(&mut line).unwrap_or_default() <= 2 {
            break;
        }
        if let Some(length) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            size = length.trim().parse().unwrap();
        }
    }
    let mut asked = vec![0; size];
    lines.read_exact(&mut asked).unwrap();
    let body = completion(&reply(&serde_json::from_slice(&asked).unwrap())).to_string();
    let size = body.len();
    let head = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close";
    let mut stream = stream;
    let _ = stream.write_all(format!("{head}\r\nContent-Length: {size}\r\n\r\n{body}").as_bytes());
}

pub fn serve(reply: impl Fn(&Value) -> Value + Send + Sync + 'static) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let place = format!("http://{}/v1", listener.local_addr().unwrap());
    let reply = Arc::new(reply);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let (stream, reply) = (stream.unwrap(), reply.clone());
            std::thread::spawn(move || answer(&stream, &*reply));
        }
    });
    place
}

pub fn web() -> ureq::Agent {
    let config = ureq::Agent::config_builder().proxy(None).build();
    config.into()
}

pub fn linked(ask: Value) -> Value {
    serde_json::from_str(&request("", &ask.to_string())).unwrap()
}

pub fn watch(chat: &str, after: u64) -> Value {
    linked(json!({"link": "watch", "chat": chat, "after": after}))
}

pub fn native(path: &Path, mut action: Value) -> Value {
    action["op"] = json!("native");
    let mut client = Client::open(path).unwrap();
    let done: Value = serde_json::from_str(&client.call(&action.to_string())).unwrap();
    assert!(done.get("error").is_none(), "{done}");
    done
}

pub fn stop(path: &Path, chat: &str) {
    native(path, json!({"action": "stop", "id": chat}));
}

pub fn kinds(chat: &Value) -> Vec<(String, String)> {
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let items = chat["history"].as_array().unwrap().iter();
    items
        .map(|item| (text(&item["k"]), text(&item["t"])))
        .collect()
}

pub struct Talking {
    pub dir: tempfile::TempDir,
    pub s: Store,
    pub bot: String,
    pub chat: Value,
    pub id: String,
    pub values: Values,
}

pub fn talking(reply: impl Fn(&Value) -> Value + Send + Sync + 'static) -> Talking {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Store::open(dir.path().join("h2m9xw")).unwrap();
    let bot = s.create_ai_bot("q7xk2m", "").unwrap().id;
    let chat = conversation(&s, &bot, None).unwrap();
    let mut values: Values = serde_json::from_value(chat["values"].clone()).unwrap();
    for (key, value) in [
        ("provider", "local"),
        ("endpoint", &serve(reply)),
        ("model", "y1u26x"),
        ("message", "吾輩は猫である。"),
    ] {
        values.insert(key.into(), value.into());
    }
    let id = chat["id"].as_str().unwrap().to_owned();
    Talking {
        dir,
        s,
        bot,
        chat,
        id,
        values,
    }
}

impl Talking {
    pub fn native(&self, action: Value) -> Value {
        native(&self.dir.path().join("h2m9xw"), action)
    }

    pub fn sent(&self) -> std::thread::JoinHandle<Value> {
        let mut s = Store::open(self.dir.path().join("h2m9xw")).unwrap();
        let (chat, values) = (self.chat.clone(), self.values.clone());
        std::thread::spawn(move || ask(&mut s, chat, values, &web()).unwrap())
    }

    pub fn steer(&self, mark: &str, text: &str) -> Value {
        self.native(json!({"action": "steer", "id": self.id, "mark": mark, "text": text}))
    }

    pub fn waiting(&self, mark: &str, act: &str) {
        self.native(json!({"action": "waiting", "id": self.id, "mark": mark, "act": act}));
    }
}

pub fn shown(chat: &str, is: impl Fn(&Value) -> bool) -> Value {
    for _ in 0..400 {
        let news = watch(chat, 0);
        if is(&news) {
            return news;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("{}", watch(chat, 0));
}
