use malakt_reminders::{
    digest, sync, toast_alarm_id, toast_id, Item, Kind, List, Memory, Outcome, Snapshot, Target,
    MAX_TOASTS, TOAST_ID_CHARS,
};

fn list(key: &str, name: &str) -> List {
    List {
        key: key.into(),
        name: name.into(),
    }
}

fn item(task_id: &str, list: &str, title: &str) -> Item {
    Item {
        task_id: task_id.into(),
        list: list.into(),
        title: title.into(),
        notes: String::new(),
        due: None,
        alarms: Vec::new(),
        priority: 0,
        done: false,
    }
}

fn snapshot(lists: Vec<List>, items: Vec<Item>) -> Snapshot {
    Snapshot { lists, items }
}

fn first(os: &mut Memory, snap: &Snapshot) -> Outcome {
    let out = sync(os, snap, &[]);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    out
}

#[test]
fn the_target_follows_the_os() {
    let expected = if cfg!(target_os = "macos") {
        Some(Target::Reminders)
    } else if cfg!(windows) {
        Some(Target::Toasts)
    } else {
        None
    };
    assert_eq!(malakt_reminders::target(), expected);
}

#[cfg(target_os = "linux")]
#[test]
fn linux_has_no_reminders_to_write_to() {
    assert_eq!(
        malakt_reminders::run("a1", "b2", &Snapshot::default(), &[]),
        Err("この OS にはリマインダーがありません".to_owned())
    );
}

#[test]
fn kinds_are_named_for_the_saved_links() {
    assert_eq!(Kind::List.as_str(), "list");
    assert_eq!(Kind::Item.as_str(), "item");
}

#[test]
fn due_dates_split_into_parts_with_or_without_a_time() {
    let mut due = item("t1", "l1", "q7xk");
    assert_eq!(due.due_parts(), None);
    due.due = Some("2026-12-02".into());
    assert_eq!(due.due_parts(), Some((2026, 12, 2, None)));
    due.due = Some("2026-12-02 09:30".into());
    assert_eq!(due.due_parts(), Some((2026, 12, 2, Some((9, 30)))));
}

#[test]
fn the_first_sync_writes_every_list_and_item_and_links_them() {
    let mut os = Memory::default();
    let snap = snapshot(
        vec![list("l1", "r4tn"), list("l2", "h2mv")],
        vec![item("t1", "l1", "q7xk"), item("t2", "l2", "z3pk")],
    );
    let out = first(&mut os, &snap);
    assert_eq!(os.titles_in("r4tn"), ["q7xk"]);
    assert_eq!(os.titles_in("h2mv"), ["z3pk"]);
    let keys: Vec<(Kind, &str)> = out.links.iter().map(|l| (l.kind, l.key.as_str())).collect();
    assert_eq!(
        keys,
        [
            (Kind::Item, "t1"),
            (Kind::Item, "t2"),
            (Kind::List, "l1"),
            (Kind::List, "l2")
        ]
    );
    assert!(out.completed.is_empty());
    assert!(out.reopened.is_empty());
    assert_eq!(os.writes, 4);
}

#[test]
fn syncing_again_without_changes_writes_nothing() {
    let mut os = Memory::default();
    let snap = snapshot(vec![list("l1", "r4tn")], vec![item("t1", "l1", "q7xk")]);
    let out = first(&mut os, &snap);
    let writes = os.writes;
    let again = sync(&mut os, &snap, &out.links);
    assert_eq!(os.writes, writes);
    assert_eq!(again.links, out.links);
}

#[test]
fn a_changed_task_is_written_over_its_reminder() {
    let mut os = Memory::default();
    let snap = snapshot(vec![list("l1", "r4tn")], vec![item("t1", "l1", "q7xk")]);
    let out = first(&mut os, &snap);
    let mut changed = item("t1", "l1", "b8wd");
    changed.notes = "n5ra".into();
    changed.due = Some("2026-12-03 10:00".into());
    changed.alarms = vec![15];
    changed.priority = 1;
    let again = sync(
        &mut os,
        &snapshot(vec![list("l1", "r4tn")], vec![changed.clone()]),
        &out.links,
    );
    assert!(again.errors.is_empty());
    assert_eq!(os.items.len(), 1);
    assert_eq!(os.find("b8wd"), Some(&changed));
    assert_eq!(os.find("q7xk"), None);
    let old = out.links.iter().find(|l| l.kind == Kind::Item).unwrap();
    let new = again.links.iter().find(|l| l.kind == Kind::Item).unwrap();
    assert_eq!(new.external, old.external);
    assert_ne!(new.hash, old.hash);
}

#[test]
fn a_renamed_list_keeps_its_reminders_list() {
    let mut os = Memory::default();
    let snap = snapshot(vec![list("l1", "r4tn")], vec![item("t1", "l1", "q7xk")]);
    let out = first(&mut os, &snap);
    let again = sync(
        &mut os,
        &snapshot(vec![list("l1", "k9sv")], vec![item("t1", "l1", "q7xk")]),
        &out.links,
    );
    assert_eq!(os.lists.len(), 1);
    assert_eq!(os.titles_in("k9sv"), ["q7xk"]);
    assert_eq!(again.links, out.links);
}

#[test]
fn completing_a_reminder_completes_the_task() {
    let mut os = Memory::default();
    let snap = snapshot(vec![list("l1", "r4tn")], vec![item("t1", "l1", "q7xk")]);
    let out = first(&mut os, &snap);
    os.set_done("q7xk", true);
    let again = sync(&mut os, &snap, &out.links);
    assert_eq!(again.completed, ["t1"]);
    assert!(again.reopened.is_empty());
    let link = again.links.iter().find(|l| l.kind == Kind::Item).unwrap();
    assert!(link.done);
    assert!(os.find("q7xk").unwrap().done);
}

#[test]
fn reopening_a_reminder_reopens_the_task() {
    let mut os = Memory::default();
    let mut done = item("t1", "l1", "q7xk");
    done.done = true;
    let open = snapshot(vec![list("l1", "r4tn")], vec![item("t1", "l1", "q7xk")]);
    let out = first(&mut os, &open);
    let closed = snapshot(vec![list("l1", "r4tn")], vec![done]);
    let out = sync(&mut os, &closed, &out.links);
    assert!(os.find("q7xk").unwrap().done);
    os.set_done("q7xk", false);
    let again = sync(&mut os, &closed, &out.links);
    assert_eq!(again.reopened, ["t1"]);
    assert!(again.completed.is_empty());
    assert!(!os.find("q7xk").unwrap().done);
}

#[test]
fn completing_the_task_completes_its_reminder() {
    let mut os = Memory::default();
    let snap = snapshot(vec![list("l1", "r4tn")], vec![item("t1", "l1", "q7xk")]);
    let out = first(&mut os, &snap);
    let mut done = item("t1", "l1", "q7xk");
    done.done = true;
    let again = sync(
        &mut os,
        &snapshot(vec![list("l1", "r4tn")], vec![done]),
        &out.links,
    );
    assert!(again.completed.is_empty());
    assert!(os.find("q7xk").unwrap().done);
}

#[test]
fn a_task_that_is_already_done_is_not_added() {
    let mut os = Memory::default();
    let mut done = item("t1", "l1", "q7xk");
    done.done = true;
    let out = first(&mut os, &snapshot(vec![list("l1", "r4tn")], vec![done]));
    assert_eq!(os.find("q7xk"), None);
    assert!(out.links.iter().all(|l| l.kind == Kind::List));
}

#[test]
fn removed_tasks_and_lists_are_taken_out_of_reminders() {
    let mut os = Memory::default();
    let snap = snapshot(
        vec![list("l1", "r4tn"), list("l2", "h2mv")],
        vec![item("t1", "l1", "q7xk"), item("t2", "l2", "z3pk")],
    );
    let out = first(&mut os, &snap);
    let again = sync(
        &mut os,
        &snapshot(vec![list("l1", "r4tn")], vec![item("t1", "l1", "q7xk")]),
        &out.links,
    );
    assert!(again.errors.is_empty());
    assert_eq!(os.find("z3pk"), None);
    assert_eq!(os.lists.values().collect::<Vec<_>>(), ["r4tn"]);
    let keys: Vec<&str> = again.links.iter().map(|l| l.key.as_str()).collect();
    assert_eq!(keys, ["t1", "l1"]);
}

#[test]
fn a_reminder_deleted_in_reminders_is_written_again() {
    let mut os = Memory::default();
    let snap = snapshot(vec![list("l1", "r4tn")], vec![item("t1", "l1", "q7xk")]);
    let out = first(&mut os, &snap);
    os.items.clear();
    let again = sync(&mut os, &snap, &out.links);
    assert!(again.errors.is_empty());
    assert_eq!(os.titles_in("r4tn"), ["q7xk"]);
}

#[test]
fn memory_lists_titles_by_list_name() {
    let mut os = Memory::default();
    first(
        &mut os,
        &snapshot(
            vec![list("l1", "r4tn")],
            vec![item("t1", "l1", "q7xk"), item("t2", "l1", "z3pk")],
        ),
    );
    assert_eq!(os.titles_in("r4tn"), ["q7xk", "z3pk"]);
    assert!(os.titles_in("m3lc").is_empty());
}

#[test]
fn toast_ids_are_short_hex_digests_of_the_task() {
    let id = toast_id("q7xk2mvp");
    assert_eq!(id.len(), TOAST_ID_CHARS);
    assert_eq!(id, digest(&["q7xk2mvp"])[..TOAST_ID_CHARS]);
    assert_eq!(toast_alarm_id(&id, 0), format!("{id}0"));
    assert_eq!(toast_alarm_id(&id, 10), format!("{id}a"));
    assert_eq!(toast_alarm_id(&id, MAX_TOASTS + 1), format!("{id}1"));
}

#[test]
fn digests_follow_every_part_and_where_it_splits() {
    let one = digest(&["ab", "c"]);
    assert_eq!(one.len(), 16);
    assert_eq!(one, digest(&["ab", "c"]));
    assert_ne!(one, digest(&["a", "bc"]));
    assert_ne!(one, digest(&["ab", "d"]));
}

#[test]
fn two_workspaces_on_two_lists_complete_on_the_device_then_one_leaves_only_its_reminders() {
    let mut os = Memory::default();
    let both = snapshot(
        vec![list("l1", "r4tn"), list("l2", "h2mv")],
        vec![
            item("t1", "l1", "q7xk"),
            item("t2", "l1", "b8wd"),
            item("t3", "l2", "z3pk"),
        ],
    );
    let out = first(&mut os, &both);
    let mut first_list = os.titles_in("r4tn");
    first_list.sort();
    assert_eq!(first_list, ["b8wd", "q7xk"]);
    assert_eq!(os.titles_in("h2mv"), ["z3pk"]);

    os.set_done("q7xk", true);
    let back = sync(&mut os, &both, &out.links);
    assert!(back.errors.is_empty(), "{:?}", back.errors);
    assert_eq!(back.completed, ["t1"]);
    assert!(back.reopened.is_empty());
    assert!(os.find("q7xk").unwrap().done);
    assert!(!os.find("b8wd").unwrap().done);

    let mut applied = snapshot(
        vec![list("l1", "r4tn"), list("l2", "h2mv")],
        vec![
            item("t1", "l1", "q7xk"),
            item("t2", "l1", "b8wd"),
            item("t3", "l2", "z3pk"),
        ],
    );
    applied.items[0].done = true;
    let quiet = sync(&mut os, &applied, &back.links);
    assert!(quiet.errors.is_empty(), "{:?}", quiet.errors);
    assert!(quiet.completed.is_empty());
    assert!(quiet.reopened.is_empty());
    assert!(os.find("q7xk").unwrap().done);

    let only_first = snapshot(
        vec![list("l1", "r4tn")],
        vec![applied.items[0].clone(), applied.items[1].clone()],
    );
    let out = sync(&mut os, &only_first, &quiet.links);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert_eq!(os.lists.values().collect::<Vec<_>>(), ["r4tn"]);
    assert_eq!(os.find("z3pk"), None);
    assert_eq!(os.items.len(), 2);
    let mut left = os.titles_in("r4tn");
    left.sort();
    assert_eq!(left, ["b8wd", "q7xk"]);
    assert!(os.find("q7xk").unwrap().done);
    assert!(!os.find("b8wd").unwrap().done);
    let keys: Vec<&str> = out.links.iter().map(|l| l.key.as_str()).collect();
    assert_eq!(keys, ["t1", "t2", "l1"]);
}
