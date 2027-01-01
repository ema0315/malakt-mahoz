use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use malakt_plugins::run::call_wasm_with;
use malakt_plugins::web::Web;
use malakt_plugins::{
    column_values, discover, field_markdown, folders, run_command, run_export, split_tool_name,
    tool_name, CallTool, Folder, Found, Manifest, Permission, Request, SettingKind, Source,
    EXPORT_COLUMN, EXPORT_FIELD, EXPORT_TOOL,
};
use serde_json::{json, Value};

const MANIFEST: &str = r#"
id = "q7xk2mvp"
name = "r4tn8wqz"
version = "1.0.0"
api = 1
description = "h2mv9cxe"
permissions = ["write", "read", "read"]

[[commands]]
id = "z3pk"
title = "b8wd"
on = "task"

[[commands]]
id = "y6qe"
title = "n5ra"
on = "workspace"

[[settings]]
id = "t1gh"
title = "k9sv"
type = "text"

[[settings]]
id = "u2fj"
title = "m3lc"
type = "toggle"

[[settings]]
id = "v4bx"
title = "p7oy"
type = "select"
options = ["a1", "b2"]

[[settings]]
id = "w8dz"
title = "c6ni"
type = "toggle"
default = true

[[fields]]
id = "f5km"
title = "g7hu"

[[columns]]
id = "c2pa"
title = "d9qr"

[[tools]]
name = "x_tool"
description = "j4we"
"#;

fn example_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugins")
}

fn example() -> Found {
    let found = discover(&[Folder {
        path: example_dir(),
        from: Source::Setting,
    }]);
    found
        .plugins
        .into_iter()
        .find(|p| p.manifest.id == "task-markdown")
        .unwrap()
}

fn task(title: &str, status: &str, due: Option<&str>, subtasks: Value) -> String {
    let mut task = json!({"title": title, "status": status, "subtasks": subtasks});
    if let Some(due) = due {
        task["due"] = json!(due);
    }
    task.to_string()
}

#[test]
fn permissions_have_a_code_a_label_and_read_back_from_the_code() {
    for permission in [Permission::Read, Permission::Write] {
        assert_eq!(Permission::parse(permission.code()), Some(permission));
        assert!(!permission.label().is_empty());
    }
    assert_eq!(Permission::Read.code(), "read");
    assert_eq!(Permission::Write.code(), "write");
    assert_eq!(
        Permission::Read.label(),
        "タスク・ワークスペース・担当者・コメントを読む"
    );
    assert_eq!(
        Permission::Write.label(),
        "タスク・ワークスペース・担当者・コメントを作る・書き換える・削除する"
    );
}

#[test]
fn a_manifest_reads_every_part_and_sorts_its_permissions() {
    let manifest = Manifest::parse(MANIFEST).unwrap();
    assert_eq!(manifest.id, "q7xk2mvp");
    assert_eq!(manifest.name, "r4tn8wqz");
    assert_eq!(manifest.description, "h2mv9cxe");
    assert_eq!(manifest.wasm, "plugin.wasm");
    assert_eq!(manifest.permissions, [Permission::Read, Permission::Write]);
    assert!(manifest.allows(Permission::Read));
    assert!(manifest.allows(Permission::Write));
    let commands: Vec<_> = manifest.commands.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(commands, ["z3pk", "y6qe"]);
    let kinds: Vec<_> = manifest.settings.iter().map(|s| s.kind).collect();
    assert_eq!(
        kinds,
        [
            SettingKind::Text,
            SettingKind::Toggle,
            SettingKind::Select,
            SettingKind::Toggle
        ]
    );
    assert_eq!(manifest.fields[0].id, "f5km");
    assert_eq!(manifest.columns[0].id, "c2pa");
    assert_eq!(manifest.tools[0].name, "x_tool");
    assert_eq!(
        manifest.tools[0].input,
        json!({"type": "object", "properties": {}})
    );
}

#[test]
fn a_read_only_manifest_does_not_allow_writing() {
    let manifest = Manifest::parse(
        "id = \"a1\"\nname = \"b2\"\nversion = \"1\"\napi = 1\npermissions = [\"read\"]\n",
    )
    .unwrap();
    assert!(manifest.allows(Permission::Read));
    assert!(!manifest.allows(Permission::Write));
}

#[test]
fn settings_start_from_their_default_or_the_first_value_of_their_kind() {
    let manifest = Manifest::parse(MANIFEST).unwrap();
    let initial: Vec<Value> = manifest.settings.iter().map(|s| s.initial()).collect();
    assert_eq!(initial, [json!(""), json!(false), json!("a1"), json!(true)]);
    assert_eq!(
        manifest.values(&json!({})),
        json!({"t1gh": "", "u2fj": false, "v4bx": "a1", "w8dz": true})
    );
}

#[test]
fn saved_settings_are_used_when_they_fit_the_setting() {
    let manifest = Manifest::parse(MANIFEST).unwrap();
    for (setting, value) in
        manifest
            .settings
            .iter()
            .zip([json!("e5tq"), json!(true), json!("b2"), json!(false)])
    {
        assert_eq!(setting.check(&value), Ok(()));
    }
    assert_eq!(
        manifest.values(&json!({"t1gh": "e5tq", "u2fj": true, "v4bx": "b2", "w8dz": false})),
        json!({"t1gh": "e5tq", "u2fj": true, "v4bx": "b2", "w8dz": false})
    );
}

#[test]
fn tool_names_join_the_plugin_and_the_tool_and_split_back() {
    let name = tool_name("q7xk2mvp", "x_tool");
    assert_eq!(name, "q7xk2mvp__x_tool");
    assert_eq!(split_tool_name(&name), Some(("q7xk2mvp", "x_tool")));
}

#[test]
fn folders_come_from_the_default_the_settings_and_the_environment() {
    let env = std::env::join_paths([PathBuf::from("/e1")]).unwrap();
    let list = folders(true, &[PathBuf::from("/s1")], Some(&env));
    let from: Vec<Source> = list.iter().map(|f| f.from).collect();
    assert_eq!(from, [Source::Default, Source::Setting, Source::Env]);
    assert_eq!(list[0].path, malakt_plugins::default_dir().unwrap());
    assert_eq!(list[1].path, PathBuf::from("/s1"));
    assert_eq!(list[2].path, PathBuf::from("/e1"));
    let only_settings = folders(false, &[PathBuf::from("/s1")], None);
    assert_eq!(
        only_settings,
        [Folder {
            path: PathBuf::from("/s1"),
            from: Source::Setting
        }]
    );
}

#[test]
fn the_default_folder_is_in_the_home_folder() {
    let dir = malakt_plugins::default_dir().unwrap();
    assert!(dir.ends_with(".malakt-mahoz/plugins"));
}

#[test]
fn a_found_plugin_points_at_its_wasm_beside_the_manifest() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("k3vn");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("plugin.toml"),
        "id = \"k3vn\"\nname = \"k3vn\"\nversion = \"1\"\napi = 1\nwasm = \"m8rt.wasm\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("m8rt.wasm"), b"\0asm").unwrap();
    let found = discover(&[Folder {
        path: root.path().to_owned(),
        from: Source::Setting,
    }]);
    assert!(found.problems.is_empty(), "{:?}", found.problems);
    let plugin = &found.plugins[0];
    assert_eq!(plugin.dir, dir);
    assert_eq!(plugin.wasm_path(), dir.join("m8rt.wasm"));
    assert_eq!(plugin.hash.len(), 64);
    assert!(plugin.shadowed.is_empty());
}

#[test]
fn the_example_manifest_reads_as_shipped() {
    let found = example();
    let manifest = &found.manifest;
    assert_eq!(manifest.name, "Markdown でコピー");
    assert_eq!(manifest.version, "1.0.0");
    assert_eq!(manifest.permissions, [Permission::Read]);
    let commands: Vec<_> = manifest
        .commands
        .iter()
        .map(|c| (c.id.as_str(), c.on))
        .collect();
    assert_eq!(
        commands,
        [
            ("copy", malakt_plugins::Place::Task),
            ("copy-workspace", malakt_plugins::Place::Workspace)
        ]
    );
    assert_eq!(
        manifest.values(&json!({})),
        json!({"due": true, "heading": "", "bar": "■□"})
    );
    assert_eq!(manifest.fields[0].id, "progress");
    assert_eq!(manifest.columns[0].id, "subtasks");
    assert_eq!(manifest.tools[0].name, "checklist");
    assert_eq!(manifest.tools[0].input["required"], json!(["task_id"]));
}

fn copy(settings: Value, reply: String) -> malakt_plugins::Outcome {
    let found = example();
    let call: CallTool = Box::new(move |_, _| Ok(reply.clone()));
    run_command(
        &found,
        &found.hash,
        &Request {
            command: "copy".into(),
            task_id: Some("a7kq".into()),
            workspace_id: None,
            settings,
        },
        call,
    )
    .unwrap()
}

#[test]
fn the_example_copies_a_task_without_subtasks_as_one_line() {
    let got = copy(json!({}), task("h3zr", "not_started", None, json!([])));
    assert_eq!(got.copy.as_deref(), Some("- [ ] h3zr"));
    assert_eq!(got.notice.as_deref(), Some("1 行をコピーしました"));
}

#[test]
fn the_example_checks_completed_and_cancelled_tasks() {
    let got = copy(
        json!({}),
        task(
            "h3zr",
            "cancelled",
            None,
            json!([
                {"title": "p2wx", "status": "completed"},
                {"title": "q4yn", "status": "cancelled"},
                {"title": "r6bm", "status": "in_process"},
            ]),
        ),
    );
    assert_eq!(
        got.copy.as_deref(),
        Some("- [x] h3zr\n  - [x] p2wx\n  - [x] q4yn\n  - [ ] r6bm")
    );
    assert_eq!(got.notice.as_deref(), Some("4 行をコピーしました"));
}

#[test]
fn the_example_leaves_out_the_due_date_when_the_setting_is_off() {
    let reply = task(
        "h3zr",
        "not_started",
        Some("2026-12-01"),
        json!([{"title": "p2wx", "status": "not_started", "due": "2026-12-02"}]),
    );
    let with_due = copy(json!({"due": true}), reply.clone());
    assert_eq!(
        with_due.copy.as_deref(),
        Some("- [ ] h3zr（期限 2026-12-01）\n  - [ ] p2wx（期限 2026-12-02）")
    );
    let without = copy(json!({"due": false}), reply);
    assert_eq!(without.copy.as_deref(), Some("- [ ] h3zr\n  - [ ] p2wx"));
}

#[test]
fn the_example_puts_the_heading_above_the_task() {
    let got = copy(
        json!({"heading": "というのは時々我々を捕えて煮"}),
        task("h3zr", "not_started", None, json!([])),
    );
    assert_eq!(
        got.copy.as_deref(),
        Some("## というのは時々我々を捕えて煮\n- [ ] h3zr")
    );
    assert_eq!(got.notice.as_deref(), Some("2 行をコピーしました"));
}

#[test]
fn the_example_puts_the_heading_above_a_workspace_list() {
    let found = example();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let calls = seen.clone();
    let call: CallTool = Box::new(move |name, args| {
        calls.lock().unwrap().push((name.to_owned(), args.clone()));
        Ok(json!({"tasks": [{"title": "s8vc", "status": "not_started"}]}).to_string())
    });
    let got = run_command(
        &found,
        &found.hash,
        &Request {
            command: "copy-workspace".into(),
            task_id: None,
            workspace_id: Some("w3np".into()),
            settings: json!({"heading": "x5gt"}),
        },
        call,
    )
    .unwrap();
    assert_eq!(got.copy.as_deref(), Some("## x5gt\n- [ ] s8vc"));
    assert_eq!(
        *seen.lock().unwrap(),
        [("list_tasks".to_owned(), json!({"workspace_id": "w3np"}))]
    );
}

fn subtasks(done: usize, open: usize) -> String {
    let list: Vec<Value> = (0..done)
        .map(|_| json!({"title": "d1", "status": "completed"}))
        .chain((0..open).map(|_| json!({"title": "o1", "status": "not_started"})))
        .collect();
    task("h3zr", "not_started", None, json!(list))
}

fn progress(done: usize, open: usize) -> Option<String> {
    let found = example();
    let reply = subtasks(done, open);
    let call: CallTool = Box::new(move |_, _| Ok(reply.clone()));
    let text = run_export(
        &found,
        &found.hash,
        EXPORT_FIELD,
        &json!({"field": "progress", "task_id": "a7kq", "settings": {}}),
        call,
    )
    .unwrap();
    field_markdown(&text).unwrap()
}

#[test]
fn the_example_progress_bar_fills_by_tenths() {
    assert_eq!(
        progress(0, 3).as_deref(),
        Some("□□□□□□□□□□ **0 / 3** 件が完了")
    );
    assert_eq!(
        progress(1, 3).as_deref(),
        Some("■■□□□□□□□□ **1 / 4** 件が完了")
    );
    assert_eq!(
        progress(4, 0).as_deref(),
        Some("■■■■■■■■■■ **4 / 4** 件が完了")
    );
}

#[test]
fn the_example_column_counts_finished_subtasks_of_each_task() {
    let found = example();
    let call: CallTool = Box::new(|_, args| {
        Ok(match args["id"].as_str() {
            Some("e1") => subtasks(2, 1),
            Some("e2") => subtasks(0, 2),
            _ => subtasks(0, 0),
        })
    });
    let text = run_export(
        &found,
        &found.hash,
        EXPORT_COLUMN,
        &json!({"column": "subtasks", "task_ids": ["e1", "e2", "e3"]}),
        call,
    )
    .unwrap();
    assert_eq!(
        column_values(&text).unwrap(),
        [
            ("e1".to_owned(), "2/3".to_owned()),
            ("e2".to_owned(), "0/2".to_owned())
        ]
        .into()
    );
}

const SHELF_PLUGIN_TOML: &str = r#"
id = "q7xk2mvp"
name = "t4hz9w"
version = "1"
api = 1
permissions = ["read"]

[[commands]]
id = "k3vn8rtc"
title = "h3nd8wzr"
on = "task"

[[tools]]
name = "n4rj9w"
description = "w2hd5qpe"
"#;

#[test]
fn a_plugin_enabled_disabled_and_enabled_again_reads_back_after_each_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = malakt_core::Store::open_in_memory().unwrap();
    let open = |store: &malakt_core::Store| {
        malakt_plugins::shelf::load_own(store, Some(dir.path().join("plugins")), Vec::new())
    };
    let id = "q7xk2mvp";
    let files = vec![
        (
            malakt_plugins::manifest::FILE.to_owned(),
            SHELF_PLUGIN_TOML.as_bytes().to_vec(),
        ),
        (
            malakt_plugins::manifest::DEFAULT_WASM.to_owned(),
            b"\0asm".to_vec(),
        ),
    ];
    let plugins = open(&store);
    malakt_plugins::shelf::change(
        &mut store,
        &plugins,
        malakt_plugins::ShelfChange::Add {
            id: id.to_owned(),
            files,
        },
    )
    .unwrap();

    let plugins = open(&store);
    let found = plugins.plugin(id).unwrap();
    let hash = found.hash.clone();
    assert_eq!(plugins.state(found), malakt_plugins::State::Off);
    assert!(plugins.approved_hash(found).is_err());
    assert!(plugins
        .commands(malakt_plugins::manifest::Place::Task)
        .is_empty());

    malakt_plugins::shelf::change(
        &mut store,
        &plugins,
        malakt_plugins::ShelfChange::Enable { hash: hash.clone() },
    )
    .unwrap();
    let plugins = open(&store);
    let found = plugins.plugin(id).unwrap();
    assert_eq!(plugins.state(found), malakt_plugins::State::On);
    assert_eq!(plugins.approved_hash(found).unwrap(), hash);
    assert_eq!(
        plugins
            .commands(malakt_plugins::manifest::Place::Task)
            .len(),
        1
    );
    assert_eq!(plugins.tools().len(), 1);

    malakt_plugins::shelf::change(
        &mut store,
        &plugins,
        malakt_plugins::ShelfChange::Disable { hash: hash.clone() },
    )
    .unwrap();
    let plugins = open(&store);
    let found = plugins.plugin(id).unwrap();
    assert_eq!(plugins.state(found), malakt_plugins::State::Off);
    assert!(plugins.approved_hash(found).is_err());
    assert!(plugins
        .commands(malakt_plugins::manifest::Place::Task)
        .is_empty());
    assert!(plugins.tools().is_empty());

    malakt_plugins::shelf::change(
        &mut store,
        &plugins,
        malakt_plugins::ShelfChange::Enable { hash: hash.clone() },
    )
    .unwrap();
    let plugins = open(&store);
    let found = plugins.plugin(id).unwrap();
    assert_eq!(plugins.state(found), malakt_plugins::State::On);
    assert_eq!(plugins.approved_hash(found).unwrap(), hash);
    assert_eq!(
        plugins
            .commands(malakt_plugins::manifest::Place::Task)
            .len(),
        1
    );
    assert_eq!(plugins.tools().len(), 1);
}

#[test]
fn two_plugins_offering_the_same_tool_name_list_both_and_keep_the_other_when_one_is_disabled() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = malakt_core::Store::open_in_memory().unwrap();
    let open = |store: &malakt_core::Store| {
        malakt_plugins::shelf::load_own(store, Some(dir.path().join("plugins")), Vec::new())
    };
    let files = |id: &str| {
        vec![
            (
                malakt_plugins::manifest::FILE.to_owned(),
                SHELF_PLUGIN_TOML.replace("q7xk2mvp", id).into_bytes(),
            ),
            (
                malakt_plugins::manifest::DEFAULT_WASM.to_owned(),
                b"\0asm".to_vec(),
            ),
        ]
    };
    for id in ["q7xk2mvp", "c6wj3n"] {
        let plugins = open(&store);
        malakt_plugins::shelf::change(
            &mut store,
            &plugins,
            malakt_plugins::ShelfChange::Add {
                id: id.to_owned(),
                files: files(id),
            },
        )
        .unwrap();
    }

    let plugins = open(&store);
    let hash_a = plugins.plugin("q7xk2mvp").unwrap().hash.clone();
    let hash_b = plugins.plugin("c6wj3n").unwrap().hash.clone();
    for hash in [hash_a.clone(), hash_b.clone()] {
        let plugins = open(&store);
        malakt_plugins::shelf::change(
            &mut store,
            &plugins,
            malakt_plugins::ShelfChange::Enable { hash },
        )
        .unwrap();
    }
    let plugins = open(&store);
    let names: Vec<_> = plugins.tools().into_iter().map(|t| t.name).collect();
    assert_eq!(names, ["c6wj3n__n4rj9w", "q7xk2mvp__n4rj9w"]);
    assert_eq!(
        plugins
            .commands(malakt_plugins::manifest::Place::Task)
            .len(),
        2
    );

    malakt_plugins::shelf::change(
        &mut store,
        &plugins,
        malakt_plugins::ShelfChange::Disable {
            hash: hash_a.clone(),
        },
    )
    .unwrap();
    let plugins = open(&store);
    let names: Vec<_> = plugins.tools().into_iter().map(|t| t.name).collect();
    assert_eq!(names, ["c6wj3n__n4rj9w"]);
    assert_eq!(
        plugins
            .commands(malakt_plugins::manifest::Place::Task)
            .len(),
        1
    );
    assert_eq!(
        plugins.state(plugins.plugin("q7xk2mvp").unwrap()),
        malakt_plugins::State::Off
    );

    malakt_plugins::shelf::change(
        &mut store,
        &plugins,
        malakt_plugins::ShelfChange::Enable { hash: hash_a },
    )
    .unwrap();
    let plugins = open(&store);
    let names: Vec<_> = plugins.tools().into_iter().map(|t| t.name).collect();
    assert_eq!(names, ["c6wj3n__n4rj9w", "q7xk2mvp__n4rj9w"]);
    assert_eq!(
        plugins
            .commands(malakt_plugins::manifest::Place::Task)
            .len(),
        2
    );
}

#[test]
fn a_plugin_is_handed_the_answer_to_its_request() {
    let wat = r#"(module
        (import "extism:host/env" "input_length" (func $given (result i64)))
        (import "extism:host/env" "input_load_u8" (func $read (param i64) (result i32)))
        (import "extism:host/env" "alloc" (func $alloc (param i64) (result i64)))
        (import "extism:host/env" "store_u8" (func $store (param i64 i32)))
        (import "extism:host/env" "length" (func $length (param i64) (result i64)))
        (import "extism:host/env" "output_set" (func $output (param i64 i64)))
        (import "extism:host/user" "request" (func $request (param i64) (result i64)))
        (func (export "tool") (result i32) (local $p i64) (local $n i64) (local $a i64)
            (local.set $p (call $alloc (call $given)))
            (loop $next
                (call $store (i64.add (local.get $p) (local.get $n))
                    (call $read (local.get $n)))
                (local.set $n (i64.add (local.get $n) (i64.const 1)))
                (br_if $next (i64.lt_u (local.get $n) (call $given))))
            (local.set $a (call $request (local.get $p)))
            (call $output (local.get $a) (call $length (local.get $a)))
            (i32.const 0)))"#;
    let web: Web = Box::new(|input| format!("t4hz9w {input}"));
    let call: CallTool = Box::new(|_, _| Err("けは記憶し".into()));
    let got = call_wasm_with(
        wat.as_bytes().to_vec(),
        "tool",
        &json!({"url": "https://q7xk2mvp.example/"}),
        call,
        web,
        malakt_plugins::files::to(Vec::new()),
        Duration::from_secs(2),
    );
    assert_eq!(
        got.unwrap(),
        r#"t4hz9w {"url":"https://q7xk2mvp.example/"}"#
    );
}

#[test]
fn a_plugin_reads_an_allowed_file_through_the_host() {
    let wat = r#"(module
        (import "extism:host/env" "input_length" (func $given (result i64)))
        (import "extism:host/env" "input_load_u8" (func $read (param i64) (result i32)))
        (import "extism:host/env" "alloc" (func $alloc (param i64) (result i64)))
        (import "extism:host/env" "store_u8" (func $store (param i64 i32)))
        (import "extism:host/env" "length" (func $length (param i64) (result i64)))
        (import "extism:host/env" "output_set" (func $output (param i64 i64)))
        (import "extism:host/user" "read_file" (func $request (param i64) (result i64)))
        (func (export "tool") (result i32) (local $p i64) (local $n i64) (local $a i64)
            (local.set $p (call $alloc (call $given)))
            (loop $next
                (call $store (i64.add (local.get $p) (local.get $n))
                    (call $read (local.get $n)))
                (local.set $n (i64.add (local.get $n) (i64.const 1)))
                (br_if $next (i64.lt_u (local.get $n) (call $given))))
            (local.set $a (call $request (local.get $p)))
            (call $output (local.get $a) (call $length (local.get $a)))
            (i32.const 0)))"#;
    let dir = tempfile::tempdir().unwrap();
    let file = malakt_plugins::files::canonical(dir.path())
        .unwrap()
        .join("q7xk2mvp");
    std::fs::write(&file, "吾輩は猫である").unwrap();
    let call: CallTool = Box::new(|_, _| Err("けは記憶し".into()));
    let got = call_wasm_with(
        wat.as_bytes().to_vec(),
        "tool",
        &json!({ "path": file }),
        call,
        Box::new(|_| "けは記憶し".into()),
        malakt_plugins::files::to(vec![file.clone()]),
        Duration::from_secs(2),
    );
    let got: serde_json::Value = serde_json::from_str(&got.unwrap()).unwrap();
    assert_eq!(got["ok"]["text"], "吾輩は猫である");
}

#[test]
fn the_file_example_gives_the_text_of_an_allowed_file_to_its_tool() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugins");
    let mut found = discover(&[Folder {
        path: dir,
        from: Source::Setting,
    }])
    .plugins
    .into_iter()
    .find(|p| p.manifest.id == "file-text")
    .unwrap();
    let root = tempfile::tempdir().unwrap();
    let file = malakt_plugins::files::canonical(root.path())
        .unwrap()
        .join("q7xk2mvp");
    std::fs::write(&file, "吾輩は猫である").unwrap();
    let input = json!({"tool": "text", "args": {"path": file}, "settings": {}});
    let run = |found: &Found| {
        let call: CallTool = Box::new(|_, _| Err("けは記憶し".into()));
        run_export(found, &found.hash, EXPORT_TOOL, &input, call)
    };
    assert!(run(&found).unwrap_err().contains("許可"));
    found.granted = vec![file.clone()];
    assert_eq!(run(&found).unwrap(), "\"吾輩は猫である\"");
}

#[test]
fn a_saved_value_stays_through_an_update_and_a_disable_and_enable_after_each_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = malakt_core::Store::open_in_memory().unwrap();
    let open = |store: &malakt_core::Store| {
        malakt_plugins::shelf::load_own(store, Some(dir.path().join("plugins")), Vec::new())
    };
    let url = "https://q7xk2mvp.example/w5c8hz.toml";
    let fetch_version = |version: &str| {
        let body = format!(
            "wasm_base64 = \"AGFzbQ==\"\n{}",
            VALUE_PLUGIN_TOML.replace("version = \"1\"", &format!("version = \"{version}\""))
        );
        malakt_plugins::fetch(
            &|_, _, _| {
                Ok(malakt_plugins::Reply {
                    status: 200,
                    body: body.clone().into_bytes(),
                    ..Default::default()
                })
            },
            url,
            "",
        )
        .unwrap()
    };
    let keep = |store: &mut malakt_core::Store, version: &str| {
        let plugins = open(store);
        let over = plugins.plugin("q7xk2mvp").map(|found| found.hash.clone());
        malakt_plugins::shelf::change(
            store,
            &plugins,
            malakt_plugins::ShelfChange::Keep {
                fetched: Box::new(fetch_version(version)),
                over,
            },
        )
        .unwrap();
    };
    let apply = |store: &mut malakt_core::Store, change: malakt_plugins::ShelfChange| {
        let plugins = open(store);
        malakt_plugins::shelf::change(store, &plugins, change).unwrap();
    };
    let state_of = |store: &malakt_core::Store| {
        let plugins = open(store);
        let found = plugins.plugin("q7xk2mvp").unwrap();
        (
            plugins.state(found),
            found.manifest.version.clone(),
            found.hash.clone(),
            malakt_plugins::shelf::values(store, found).unwrap(),
        )
    };

    keep(&mut store, "1");
    let (state, _, hash, _) = state_of(&store);
    assert_eq!(state, malakt_plugins::State::Off);
    apply(
        &mut store,
        malakt_plugins::ShelfChange::Enable { hash: hash.clone() },
    );
    let (_, _, hash, values) = state_of(&store);
    assert_eq!(values, json!({"t1gh": "", "u2fj": false}));

    apply(
        &mut store,
        malakt_plugins::ShelfChange::Save {
            hash: hash.clone(),
            settings: json!({"t1gh": "e5tq", "u2fj": true}),
        },
    );
    let (_, _, hash, values) = state_of(&store);
    assert_eq!(values, json!({"t1gh": "e5tq", "u2fj": true}));

    keep(&mut store, "2");
    let (state, version, hash2, values) = state_of(&store);
    assert_eq!(version, "2");
    assert_ne!(hash2, hash);
    assert_eq!(state, malakt_plugins::State::On);
    assert_eq!(values, json!({"t1gh": "e5tq", "u2fj": true}));

    apply(
        &mut store,
        malakt_plugins::ShelfChange::Disable {
            hash: hash2.clone(),
        },
    );
    let (state, _, _, values) = state_of(&store);
    assert_eq!(state, malakt_plugins::State::Off);
    assert_eq!(values, json!({"t1gh": "e5tq", "u2fj": true}));

    apply(
        &mut store,
        malakt_plugins::ShelfChange::Enable { hash: hash2 },
    );
    let (state, version, _, values) = state_of(&store);
    assert_eq!(state, malakt_plugins::State::On);
    assert_eq!(version, "2");
    assert_eq!(values, json!({"t1gh": "e5tq", "u2fj": true}));
}

const VALUE_PLUGIN_TOML: &str = r#"id = "q7xk2mvp"
name = "t4hz9w"
version = "1"
api = 1
permissions = ["read"]

[[settings]]
id = "t1gh"
title = "k9sv"
type = "text"

[[settings]]
id = "u2fj"
title = "m3lc"
type = "toggle"
"#;
