#![cfg(all(unix, feature = "desktop"))]

use std::time::{Duration, Instant};

use malakt_ai::acp::{launch, list_models};
use malakt_ai::shell::Shell;
use serde_json::{json, Value};

fn reply(id: u64, result: Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string()
}

fn options() -> Value {
    json!([
        {"id": "model", "name": "Model", "category": "model", "type": "select", "currentValue": "default",
         "options": [{"value": "default", "name": "Default"}, {"value": "y9fz3wqd", "name": "Y9fz"}]},
        {"id": "effort", "name": "Effort", "category": "thought_level", "type": "select", "currentValue": "default",
         "options": [{"value": "default", "name": "Default"}, {"value": "low", "name": "Low"}, {"value": "high", "name": "High"}]}
    ])
}

#[test]
fn models_are_listed_by_starting_the_agent() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("q7xk2mvp-acp");
    let init = reply(0, json!({"protocolVersion": 1}));
    let new = reply(
        1,
        json!({"sessionId": "h3nd8wzr", "configOptions": options()}),
    );
    std::fs::write(
        &program,
        format!("#!/bin/sh\nread a\necho '{init}'\nread b\necho '{new}'\nsleep 60\n"),
    )
    .unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let here = Shell::Unix {
        program: "sh".into(),
    };
    let found = launch(
        "k3vn8rtc",
        &program.display().to_string(),
        dir.path(),
        &here,
    )
    .unwrap();
    let started = Instant::now();
    let listed = list_models("k3vn8rtc", &found, "", Duration::from_secs(20)).unwrap();
    assert!(started.elapsed() < Duration::from_secs(20));
    assert_eq!(
        listed.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
        ["default", "y9fz3wqd"]
    );
    let missing = launch("k3vn8rtc", "y9fz3wqd-p2wd7ksn-absent", dir.path(), &here).unwrap();
    assert_eq!(
        list_models("k3vn8rtc", &missing, "", Duration::from_secs(5)).unwrap_err(),
        "k3vn8rtc のコマンド y9fz3wqd-p2wd7ksn-absent が sh に見つかりません。入れるか、シェルを変えてください"
    );
    let inside = dir.path().join("w8dz-acp");
    std::fs::write(&inside, "#!/bin/sh\nread a\nexit 127\n").unwrap();
    std::fs::set_permissions(&inside, std::fs::Permissions::from_mode(0o755)).unwrap();
    let inside = inside.display().to_string();
    let ended = launch("k3vn8rtc", &inside, dir.path(), &here).unwrap();
    assert_eq!(
        list_models("k3vn8rtc", &ended, "", Duration::from_secs(5)).unwrap_err(),
        format!(
            "k3vn8rtc のコマンド {inside} が sh に見つかりません。入れるか、シェルを変えてください"
        )
    );
}
