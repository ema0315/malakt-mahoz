use malakt_mobile::{server_models, Client};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

fn asked(action: &str, values: Value) -> Value {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path().join("q7xk2mvp")).unwrap();
    let ask = json!({"op": "native", "action": action, "values": values});
    serde_json::from_str(&client.call(&ask.to_string())).unwrap()
}

fn local_server(pause: Duration) -> String {
    use std::io::{BufRead, BufReader, Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let place = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let stream = stream.unwrap();
            let mut lines = BufReader::new(&stream);
            let (mut first, mut line, mut size) = (String::new(), String::new(), 0);
            lines.read_line(&mut first).unwrap();
            while lines.read_line(&mut line).unwrap() > 2 {
                let head = line.to_ascii_lowercase();
                if let Some(length) = head.strip_prefix("content-length:") {
                    size = length.trim().parse().unwrap();
                }
                line.clear();
            }
            let mut asked = vec![0; size];
            lines.read_exact(&mut asked).unwrap();
            if first.contains("/api/show") {
                std::thread::sleep(pause);
            }
            let thinks = String::from_utf8(asked).unwrap().contains("q7xk2mvp");
            let body = match first.split(' ').nth(1).unwrap() {
                "/v1/models" => json!({"data": [{"id": "q7xk2mvp"}, {"id": "y9fz3wqd"}]}),
                "/api/version" => json!({"version": "0.13.0"}),
                "/api/tags" => json!({"models": [{"name": "q7xk2mvp"}, {"name": "y9fz3wqd"}]}),
                "/api/show" if thinks => json!({"capabilities": ["completion", "thinking"],
                    "thinking": {"values": ["low", "high"]}}),
                "/api/show" => json!({"capabilities": ["completion"]}),
                _ => json!({}),
            };
            let body = body.to_string();
            let size = body.len();
            write!(
                &stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n{body}"
            )
            .unwrap();
        }
    });
    place
}

#[test]
fn the_search_shows_the_server_of_the_address_that_was_typed() {
    let place = local_server(Duration::ZERO);
    let said = asked("local_servers", json!({"endpoint": format!("{place}/v1")}));
    assert_eq!(said["url"], place);
    assert_eq!(said["fault"], Value::Null);
    let rows = said["servers"].as_array().unwrap();
    let used = rows.iter().find(|row| row["on"] == true).unwrap();
    assert_eq!(
        (&used["id"], &used["name"]),
        (&json!(place), &json!("Ollama"))
    );
}

#[test]
fn slow_model_details_do_not_hold_back_the_list() {
    let place = local_server(Duration::from_secs(3));
    let start = Instant::now();
    server_models(&place, Duration::from_secs(2));
    assert!(start.elapsed() < Duration::from_secs(3));
}

#[test]
fn a_local_server_lists_its_models_and_depths_over_http_and_a_closed_one_says_why() {
    let place = local_server(Duration::ZERO);
    let ask = |place: &str| asked("models", json!({"provider": "local", "endpoint": place}));
    for place in [place.clone(), format!("{place}/v1")] {
        let said = ask(&place);
        let row = |id: &str| {
            let rows = said["models"].as_array().unwrap();
            rows.iter().find(|row| row["id"] == id).unwrap().clone()
        };
        assert_eq!(row("q7xk2mvp")["efforts"], json!(["low", "high"]));
        assert_eq!(row("y9fz3wqd")["efforts"], json!([]));
    }
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let place = format!("http://{}", closed.local_addr().unwrap());
    drop(closed);
    assert_eq!(
        ask(&place)["error"],
        "スマホからサーバーに接続できませんでした。送り先が接続を受け付けませんでした。"
    );
}
