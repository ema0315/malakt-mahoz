#![cfg(unix)]

use std::process::Command;

use malakt_core::{Actor, Store};

#[test]
fn a_command_run_below_a_bot_shell_that_dropped_the_variable_is_by_the_bot() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    let bot = Store::open(&path)
        .unwrap()
        .create_ai_bot("f3ug6wma", "")
        .unwrap();
    let out = Command::new("sh")
        .args([
            "-c",
            r#"env -u MALAKT_MAHOZ_BOT "$0" call create_task '{"title":"k8dp4rve"}'; true"#,
            env!("CARGO_BIN_EXE_malakt-mahoz"),
        ])
        .env("MALAKT_MAHOZ_BOT", &bot.id)
        .env("MALAKT_MAHOZ_DB", &path)
        .env_remove("MALAKT_MAHOZ_KEY")
        .output()
        .unwrap();
    let made: serde_json::Value = serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&out.stderr)));
    let made = Store::open(&path)
        .unwrap()
        .task(&made["id"].as_str().unwrap().to_owned())
        .unwrap();
    assert_eq!(made.created_by, Actor::Command.by_bot(&bot.id, "f3ug6wma"));
}
