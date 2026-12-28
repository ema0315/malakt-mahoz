#![cfg(unix)]

use std::path::Path;
use std::process::Command;

use malakt_core::{Actor, Store};

const AGENT_DB: &str = "MALAKT_MAHOZ_TEST_AGENT_DB";

fn store_with_bot() -> (tempfile::TempDir, std::path::PathBuf, String) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    let bot = Store::open(&path)
        .unwrap()
        .create_ai_bot("f3ug6wma", "")
        .unwrap();
    (dir, path, bot.id)
}

fn assert_made_by_the_bot(mut command: Command, path: &Path, bot: &str) {
    let out = command
        .env("MALAKT_MAHOZ_DB", path)
        .env_remove("MALAKT_MAHOZ_KEY")
        .output()
        .unwrap();
    let made: serde_json::Value = serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&out.stderr)));
    let made = Store::open(path)
        .unwrap()
        .task(made["id"].as_str().unwrap())
        .unwrap();
    assert_eq!(made.created_by, Actor::Command.by_bot(bot, "f3ug6wma"));
}

#[test]
fn a_command_run_below_an_agent_that_dropped_the_variable_is_by_the_bot() {
    if let Some(path) = std::env::var_os(AGENT_DB) {
        let mut command = Command::new(env!("CARGO_BIN_EXE_malakt-mahoz"));
        command
            .args(["call", "create_task", r#"{"title":"k8dp4rve"}"#])
            .env_remove("MALAKT_MAHOZ_BOT");
        let bot = std::env::var("MALAKT_MAHOZ_BOT").unwrap();
        assert_made_by_the_bot(command, Path::new(&path), &bot);
        return;
    }
    let (_dir, path, bot) = store_with_bot();
    let out = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "a_command_run_below_an_agent_that_dropped_the_variable_is_by_the_bot",
        ])
        .env(AGENT_DB, &path)
        .env("MALAKT_MAHOZ_BOT", &bot)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success() && said.contains("1 passed"), "{said}");
}

#[cfg(target_os = "linux")]
#[test]
fn a_command_run_below_a_bot_shell_that_dropped_the_variable_is_by_the_bot() {
    let (_dir, path, bot) = store_with_bot();
    let mut command = Command::new("sh");
    command
        .args([
            "-c",
            r#"env -u MALAKT_MAHOZ_BOT "$0" call create_task '{"title":"k8dp4rve"}'; true"#,
            env!("CARGO_BIN_EXE_malakt-mahoz"),
        ])
        .env("MALAKT_MAHOZ_BOT", &bot);
    assert_made_by_the_bot(command, &path, &bot);
}
