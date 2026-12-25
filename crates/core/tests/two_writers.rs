use malakt_core::{Store, TaskDraft};

#[test]
fn a_new_task_waits_for_another_writer() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("v5ft4z");
    let mut editor = Store::open(&path).unwrap();
    let other = rusqlite::Connection::open(&path).unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    let writing = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(300));
        other.execute_batch("COMMIT").unwrap();
    });
    let made = editor.create_task(None, &TaskDraft::titled("n4c7wd"));
    writing.join().unwrap();
    assert_eq!(made.unwrap().title, "n4c7wd");
}
