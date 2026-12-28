use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::path::Path;
use std::time::Duration;

use malakt_ai::acp::Turn;
use malakt_ai::acp_tools::{ENV_PORT, ENV_TOKEN, SERVER};
use malakt_ai::shell::{Event, Follow, Shell, Voice};
use serde_json::{json, Value};

const PROMPT_END: &str = "## アシスタント\n";

fn reply(id: u64, result: Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string()
}

fn sent(turn: &mut Turn) -> Vec<Value> {
    turn.take_writes()
        .iter()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn prompt() -> String {
    let tools = [malakt_ai::wire::ToolDef {
        name: "list_tasks".into(),
        description: "q7xk2mvp".into(),
        schema: json!({"type": "object"}),
    }];
    let turns = [malakt_ai::wire::Turn::User("吾輩は猫である".into())];
    let request = malakt_ai::wire::Request {
        model: "",
        effort: malakt_ai::Effort::Default,
        system: "",
        turns: &turns,
        tools: &tools,
        fallbacks: false,
        prefix_ttl: None,
        media: malakt_ai::wire::Media::None,
        plan: false,
    };
    let body = malakt_ai::wire::body(malakt_ai::wire::Wire::Cursor, &request);
    body.as_str().unwrap().to_owned()
}

fn heard(turn: &mut Turn, lines: &std::sync::mpsc::Receiver<Event>) {
    let Ok(Event::Stdout(line)) = lines.recv_timeout(Duration::from_secs(2)) else {
        panic!("nothing was heard")
    };
    turn.line(&line);
}

fn said(to: &mut TcpStream, message: Value) {
    to.write_all(format!("{message}\n").as_bytes()).unwrap();
}

fn told(from: &mut BufReader<TcpStream>) -> Value {
    let mut line = String::new();
    from.read_line(&mut line).unwrap();
    serde_json::from_str(&line).unwrap()
}

#[test]
fn a_call_over_mcp_ends_the_reply_and_the_next_message_answers_it() {
    let prompt = prompt();
    let mut turn = Turn::reply(
        "k3vn8rtc",
        Path::new("/q7xk2mvp"),
        prompt.clone(),
        "",
        None,
        Vec::new(),
    );
    let (voice, lines) = Voice::channel();
    let here = Shell::Unix {
        program: "sh".into(),
    };
    turn.hears("acp-claude", &here, voice);
    turn.line(&reply(
        0,
        json!({"protocolVersion": 1, "agentCapabilities": {"mcpCapabilities": {}}}),
    ));
    let server = sent(&mut turn)[0]["params"]["mcpServers"][0].clone();
    assert_eq!(server["name"], SERVER);
    let env = |name: &str| {
        let all = server["env"].as_array().unwrap();
        let found = all.iter().find(|one| one["name"] == name).unwrap();
        found["value"].as_str().unwrap().to_owned()
    };
    let mut to = TcpStream::connect(format!("127.0.0.1:{}", env(ENV_PORT))).unwrap();
    to.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let mut from = BufReader::new(to.try_clone().unwrap());
    to.write_all(format!("{}\n", env(ENV_TOKEN)).as_bytes())
        .unwrap();
    said(
        &mut to,
        json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}),
    );
    assert_eq!(told(&mut from)["result"]["tools"][0]["name"], "list_tasks");
    heard(&mut turn, &lines);
    turn.line(&reply(1, json!({"sessionId": "h3nd8wzr"})));
    let asked = sent(&mut turn)[0]["params"]["prompt"][0]["text"].clone();
    assert!(!asked.as_str().unwrap().contains("malakt-tool"));
    said(
        &mut to,
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "list_tasks"}}),
    );
    heard(&mut turn, &lines);
    let text = turn.outcome().unwrap().clone().unwrap();
    assert!(malakt_ai::wire::calls_tools(&text));
    turn.again(&format!(
        "## ツール list_tasks の結果\nh3nd8wzr\n\n{PROMPT_END}"
    ));
    assert!(sent(&mut turn).is_empty());
    assert_eq!(
        told(&mut from)["result"]["content"][0]["text"],
        "## ツール list_tasks の結果\nh3nd8wzr"
    );
    turn.line(&reply(2, json!({"stopReason": "end_turn"})));
    assert!(turn.done());
}
