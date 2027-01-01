use malakt_core::schedule::SchedulePatch;
use malakt_core::Status;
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

#[test]
fn a_repeat_round_made_by_one_writer_is_not_made_again_and_survives_undo_of_the_original() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("h9dw2ptc");
    let mut app = Store::open(&path).unwrap();
    let mut tool = Store::open(&path).unwrap();
    let ws = app.create_workspace(None, "u5ymqc0r").unwrap();
    let mut d = TaskDraft::titled("k3vb9xqm");
    d.due = Some("2026-12-20".into());
    let original = app.create_task(Some(&ws.id), &d).unwrap();
    let weekly = malakt_core::repeat::Rule::weekly("2026-12-20");
    app.set_repeat(&original.id, Some(&weekly), "2026-11-27 12:00")
        .unwrap();
    let made = tool.sweep_repeats("2026-12-27 00:00").unwrap();
    assert_eq!(made.len(), 1);
    assert!(app.sweep_repeats("2026-12-27 00:00").unwrap().is_empty());
    app.undo_mark().unwrap();
    app.set_task_status(&original.id, Status::Completed)
        .unwrap();
    app.undo().unwrap();
    let round = app.task(&made[0]).unwrap();
    assert_eq!(round.title, "k3vb9xqm");
    assert_eq!(round.due.as_deref(), Some("2026-12-27"));
    assert_eq!(app.task(&original.id).unwrap().status, Status::NeedsAction);
    assert!(tool.sweep_repeats("2026-12-27 00:00").unwrap().is_empty());
}

#[test]
fn a_child_added_to_a_task_deleted_elsewhere_is_refused_and_undo_brings_the_family_back() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("n6rg3wzu");
    let mut app = Store::open(&path).unwrap();
    let mut tool = Store::open(&path).unwrap();
    let parent = app
        .create_task(None, &TaskDraft::titled("b8jx5kte"))
        .unwrap();
    let mut child_draft = TaskDraft::titled("f2qm7hdv");
    child_draft.parent_id = Some(parent.id.clone());
    let child = app.create_task(None, &child_draft).unwrap();
    app.undo_mark().unwrap();
    app.delete_task(&parent.id).unwrap();
    let mut orphan = TaskDraft::titled("s4ld9ocn");
    orphan.parent_id = Some(parent.id.clone());
    let refused = tool.create_task(None, &orphan);
    assert!(refused.is_err());
    assert!(tool.comments(&child.id).unwrap().is_empty());
    app.undo().unwrap();
    assert_eq!(app.task(&parent.id).unwrap().title, "b8jx5kte");
    assert_eq!(
        app.task(&child.id).unwrap().parent_id.as_deref(),
        Some(parent.id.as_str())
    );
    tool.add_comment(&child.id, None, "p7wz0kbr").unwrap();
    assert_eq!(app.comments(&child.id).unwrap().len(), 1);
}

#[test]
fn a_schedule_moved_just_before_it_is_due_fires_once_at_the_new_time_from_either_writer() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("y4nj7sce");
    let mut app = Store::open(&path).unwrap();
    let mut tool = Store::open(&path).unwrap();
    let ws = app.create_workspace(None, "t6ro3gla").unwrap();
    let rule = malakt_core::repeat::Rule {
        time: Some("09:00".into()),
        ..malakt_core::repeat::Rule::daily("2026-12-25")
    };
    let schedule = app
        .create_schedule(Some(&ws.id), "p1xw8fbn", Some(&rule), "2026-12-25 08:00")
        .unwrap();
    assert_eq!(schedule.next_at, "2026-12-25 09:00");
    let moved = malakt_core::repeat::Rule {
        time: Some("10:00".into()),
        ..malakt_core::repeat::Rule::daily("2026-12-25")
    };
    app.update_schedule(
        &schedule.id,
        &SchedulePatch {
            rule: Some(moved),
            ..SchedulePatch::default()
        },
        "2026-12-25 08:59",
    )
    .unwrap();
    assert!(tool.sweep_schedules("2026-12-25 09:30").unwrap().is_empty());
    let made = tool.sweep_schedules("2026-12-25 10:30").unwrap();
    assert_eq!(made.len(), 1);
    assert!(app.sweep_schedules("2026-12-25 10:30").unwrap().is_empty());
    assert_eq!(app.task(&made[0]).unwrap().title, "p1xw8fbn");
}

#[test]
fn a_task_another_writer_adds_to_a_workspace_deleted_here_is_refused_and_undo_brings_its_tasks_back(
) {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("v3hn6qcd");
    let mut app = Store::open(&path).unwrap();
    let mut tool = Store::open(&path).unwrap();
    let ws = app.create_workspace(None, "c7ar0mxo").unwrap();
    let kept = app
        .create_task(Some(&ws.id), &TaskDraft::titled("j4lw8ybt"))
        .unwrap();
    app.undo_mark().unwrap();
    app.delete_workspace(&ws.id).unwrap();
    let refused = tool.create_task(Some(&ws.id), &TaskDraft::titled("t1fq5rgz"));
    assert!(refused.is_err());
    let titles = |s: &Store| -> Vec<String> {
        s.tasks(malakt_core::Scope::All, &Default::default())
            .unwrap()
            .into_iter()
            .map(|t| t.title)
            .collect()
    };
    let after_delete = titles(&app);
    assert!(after_delete.is_empty());
    app.undo().unwrap();
    assert_eq!(app.workspace(&ws.id).unwrap().name, "c7ar0mxo");
    assert_eq!(
        app.task(&kept.id).unwrap().workspace_id.as_deref(),
        Some(ws.id.as_str())
    );
    let later = tool
        .create_task(Some(&ws.id), &TaskDraft::titled("p8ue2dzk"))
        .unwrap();
    assert_eq!(
        app.task(&later.id).unwrap().workspace_id.as_deref(),
        Some(ws.id.as_str())
    );
    assert_eq!(titles(&tool).len(), 2);
}
