use std::time::{Duration, Instant};

use malakt_plugins::run::call_wasm;
use malakt_plugins::{field_markdown, CallTool, EXPORT, EXPORT_FIELD};
use serde_json::json;

#[test]
fn a_plugin_that_never_returns_is_stopped() {
    let wat = r#"(module (func (export "command") (result i32) (loop $l (br $l)) (i32.const 0)))"#;
    let call: CallTool = Box::new(|_, _| Err("フワした".into()));
    let started = Instant::now();
    let error = call_wasm(
        wat.as_bytes().to_vec(),
        EXPORT,
        &json!({}),
        call,
        Duration::from_millis(300),
    )
    .unwrap_err();
    assert_eq!(error, "timeout");
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "{:?}",
        started.elapsed()
    );
}

#[test]
fn a_plugin_that_traps_tells_so_without_the_words_of_the_runtime() {
    let wat = r#"(module (func (export "command") (result i32) unreachable))"#;
    let call: CallTool = Box::new(|_, _| Err("名前はまだ無い。".into()));
    let error = call_wasm(
        wat.as_bytes().to_vec(),
        EXPORT,
        &json!({}),
        call,
        Duration::from_secs(1),
    )
    .unwrap_err();
    assert_eq!(error, "プラグインの実行中にエラーが起きました");
}

#[test]
fn waiting_for_the_app_is_not_counted() {
    let example = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/plugins/task-markdown/plugin.wasm"
    );
    let wasm = std::fs::read(example).unwrap();
    let slow: CallTool = Box::new(|name, args| {
        assert_eq!(name, "get_task");
        assert_eq!(args["id"], "t1");
        std::thread::sleep(Duration::from_millis(600));
        Ok(json!({
            "title": "ここで始め",
            "status": "in_process",
            "subtasks": [
                {"title": "いと", "status": "completed"},
                {"title": "画像", "status": "not_started"},
            ],
        })
        .to_string())
    });
    let text = call_wasm(
        wasm,
        EXPORT_FIELD,
        &json!({"field": "progress", "task_id": "t1", "settings": {}}),
        slow,
        Duration::from_millis(300),
    )
    .unwrap();
    assert_eq!(
        field_markdown(&text).unwrap().as_deref(),
        Some("■■■■■□□□□□ **1 / 2** 件が完了")
    );
}
