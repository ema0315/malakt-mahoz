#![cfg(unix)]

use malakt_core::Store;
use malakt_mobile::shell::run;

#[test]
fn system_commands_pipe_files_under_the_open_profile() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("h2mc47.sqlite3")).unwrap();
    let run = |store: &Store, line: &str| run(store, line, None);
    run(&store, "printf 'v9hyr2' > k94wzx").unwrap();
    assert_eq!(
        run(&store, "cat k94wzx | tr a-z A-Z").unwrap()["output"],
        "V9HYR2"
    );
    assert_eq!(
        run(&store, "printf btp5an | tr a-z A-Z").unwrap()["output"],
        "BTP5AN"
    );
    assert!(dir.path().join("h2mc47.shell/k94wzx").exists());
    let large = "f8jm2y".repeat(100_000);
    std::fs::write(dir.path().join("h2mc47.shell/q7xk2m"), &large).unwrap();
    assert_eq!(run(&store, "cat q7xk2m").unwrap()["output"], large);
}

#[test]
fn a_command_opened_from_a_task_knows_the_task() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("q7xk2m.sqlite3")).unwrap();
    let space = store.create_workspace(None, "t4hz9w").unwrap();
    let draft = malakt_core::TaskDraft::titled("吾輩は猫である。");
    let task = store.create_task(Some(&space.id), &draft).unwrap();
    let line = r#"printf "$MALAKT_TASK_ID|$MALAKT_TASK_TITLE|$MALAKT_WORKSPACE""#;
    assert_eq!(
        run(&store, line, Some(&task.id)).unwrap()["output"],
        format!("{}|吾輩は猫である。|t4hz9w", task.id)
    );
    assert_eq!(run(&store, line, None).unwrap()["output"], "||");
}
