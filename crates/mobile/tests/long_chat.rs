use malakt_ai::wire::{ToolCall, Turn};
use malakt_ai::{compact, fresh, tools};
use malakt_core::artifact::Patch;
use malakt_core::Store;
use serde_json::{json, Value};

fn long_talk() -> Vec<Turn> {
    let mut turns = Vec::new();
    for n in 0..60 {
        turns.push(Turn::User(format!("q7xk2m{n}")));
        turns.push(Turn::Assistant {
            text: "吾輩は猫である。".repeat(200),
            calls: Vec::new(),
            raw: None,
        });
    }
    turns.push(Turn::User("y9fz3wqd".into()));
    turns
}

#[test]
fn a_long_chat_on_the_phone_is_shortened_and_keeps_the_newest_message() {
    let turns = long_talk();
    let room = compact::turns_tokens(&turns) / 3;
    let sent = compact::fit(&turns, room).unwrap();
    assert!(compact::turns_tokens(&sent) <= room);
    assert_eq!(sent.last(), turns.last());
    let old = compact::read_pool(&turns, "", &json!({"query": "q7xk2m0"})).unwrap();
    assert!(old.contains("q7xk2m0"));
}

#[test]
fn a_chat_that_overflowed_on_the_phone_learns_the_window() {
    let error = "prompt is too long: 215000 tokens > 200000 maximum";
    assert!(compact::is_overflow(error));
    compact::learn("w2hd5qpe", error, 200_000);
    assert_eq!(compact::learned_window("w2hd5qpe"), Some(200_000));
}

#[test]
fn the_bot_on_the_phone_is_told_about_an_artifact_the_user_rewrote() {
    let mut store = Store::open_in_memory().unwrap();
    let args = json!({"title": "k3vn8rtc", "kind": "markdown", "content": "吾輩は猫である。"});
    let output = tools::execute(&mut store, None, "create_artifact", &args).unwrap();
    let made: Value = serde_json::from_str(&output).unwrap();
    let turns = [
        Turn::User("q7xk2mvp".into()),
        Turn::Assistant {
            text: String::new(),
            calls: vec![ToolCall {
                id: "c1".into(),
                name: "create_artifact".into(),
                args,
            }],
            raw: None,
        },
        Turn::Tool {
            id: "c1".into(),
            name: "create_artifact".into(),
            output,
            is_error: false,
        },
    ];
    assert_eq!(fresh::note(&store, &turns), None);
    let patch = Patch {
        body: Some("名前はまだ無い。".into()),
        ..Default::default()
    };
    store
        .update_artifact(made["id"].as_str().unwrap(), &patch)
        .unwrap();
    let told = fresh::note(&store, &turns).unwrap();
    assert!(told.starts_with(fresh::HEAD));
    assert!(told.contains("名前はまだ無い。"));
}
