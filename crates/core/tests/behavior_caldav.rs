use malakt_caldav::http::Found;
use malakt_caldav::memory::Memory;
use malakt_core::caldav::Account;
use malakt_core::{Status, Store, Task, TaskDraft, Workspace};

const CAL: &str = "/q7xk/cal/";
const ME: &str = "https://r4tn.example/u/h2mv";

fn setup() -> (Store, Account, Workspace) {
    let mut s = Store::open_in_memory().unwrap();
    s.ensure_self().unwrap();
    let account = s
        .add_caldav_account(
            "https://z3pk.example/dav/",
            "b8wd",
            "",
            &[ME.to_owned()],
            &[Found {
                href: CAL.into(),
                name: "y6qe".into(),
                read_only: false,
            }],
        )
        .unwrap();
    let cal = s.caldav_calendars(&account.id).unwrap().remove(0);
    let w = s.create_workspace(None, "n5ra").unwrap();
    s.link_caldav_calendar(&cal.id, Some(&w.id)).unwrap();
    (s, account, w)
}

fn sync(s: &mut Store, account: &Account, server: &mut Memory) {
    let input = s.caldav_input(&account.id).unwrap();
    let out = malakt_caldav::sync(server, &input);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    let applied = s.apply_caldav(&account.id, &out).unwrap();
    assert!(applied.errors.is_empty(), "{:?}", applied.errors);
}

fn find(s: &Store, w: &Workspace, title: &str) -> Task {
    s.tasks(w.id.as_str(), &Default::default())
        .unwrap()
        .into_iter()
        .find(|t| t.title == title)
        .unwrap_or_else(|| panic!("{title}"))
}

fn vtodo(lines: &str) -> String {
    format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//k9sv//EN\r\nBEGIN:VTODO\r\n{lines}END:VTODO\r\nEND:VCALENDAR\r\n"
    )
}

#[test]
fn an_account_without_a_name_is_labelled_by_its_user_and_host() {
    let (s, account, _) = setup();
    assert_eq!(account.label(), "b8wd@z3pk.example");
    let mut named = s.caldav_account(&account.id).unwrap();
    named.name = "m3lc".into();
    assert_eq!(named.label(), "m3lc");
}

#[test]
fn a_service_account_without_a_name_is_labelled_by_the_service_and_user() {
    let account = Account {
        id: "a1".into(),
        url: malakt_caldav::notion::BASE.into(),
        username: "p7oy".into(),
        addresses: Vec::new(),
        created_at: 0,
        name: String::new(),
    };
    assert_eq!(
        account.label(),
        format!("{}（p7oy）", account.kind().name())
    );
}

#[test]
fn remote_tasks_come_in_with_their_status_start_labels_and_parent() {
    let (mut s, account, w) = setup();
    let mut server = Memory::new();
    server.edit(
        &format!("{CAL}p1.ics"),
        &vtodo(
            "UID:p1\r\nSUMMARY:c6ni\r\nSTATUS:IN-PROCESS\r\nDTSTART;VALUE=DATE:20261201\r\nDUE;VALUE=DATE:20261210\r\nCATEGORIES:x5gt,e5tq,x5gt\r\n",
        ),
    );
    server.edit(
        &format!("{CAL}c1.ics"),
        &vtodo("UID:c1\r\nSUMMARY:j4we\r\nSTATUS:CANCELLED\r\nRELATED-TO:p1\r\n"),
    );
    sync(&mut s, &account, &mut server);

    let parent = find(&s, &w, "c6ni");
    assert_eq!(parent.status, Status::InProcess);
    assert_eq!(parent.start.as_deref(), Some("2026-12-01"));
    assert_eq!(parent.due.as_deref(), Some("2026-12-10"));
    assert_eq!(parent.categories, ["e5tq", "x5gt"]);
    let child = find(&s, &w, "j4we");
    assert_eq!(child.status, Status::Cancelled);
    assert_eq!(child.parent_id.as_deref(), Some(parent.id.as_str()));
}

#[test]
fn local_statuses_and_estimates_go_out() {
    let (mut s, account, w) = setup();
    let doing = s
        .create_task(
            Some(&w.id),
            &TaskDraft {
                title: "g7hu".into(),
                estimate: malakt_core::estimate::parse("3時間"),
                ..Default::default()
            },
        )
        .unwrap();
    s.set_task_status(&doing.id, Status::InProcess).unwrap();
    let dropped = s
        .create_task(Some(&w.id), &TaskDraft::titled("f5km"))
        .unwrap();
    s.set_task_status(&dropped.id, Status::Cancelled).unwrap();
    let mut server = Memory::new();
    sync(&mut s, &account, &mut server);

    let ics: Vec<&String> = server.objects.values().map(|(_, ics)| ics).collect();
    let doing_ics = ics.iter().find(|i| i.contains("SUMMARY:g7hu")).unwrap();
    assert!(doing_ics.contains("STATUS:IN-PROCESS"), "{doing_ics}");
    assert!(doing_ics.contains("ESTIMATED-DURATION:PT3H"), "{doing_ics}");
    let dropped_ics = ics.iter().find(|i| i.contains("SUMMARY:f5km")).unwrap();
    assert!(dropped_ics.contains("STATUS:CANCELLED"), "{dropped_ics}");

    sync(&mut s, &account, &mut server);
    let again = find(&s, &w, "g7hu");
    assert_eq!(again.estimate, malakt_core::estimate::parse("3時間"));
    assert_eq!(again.status, Status::InProcess);
}

#[test]
fn a_mail_attendee_named_after_the_mailbox_becomes_an_assignee() {
    let (mut s, account, w) = setup();
    let mut server = Memory::new();
    server.edit(
        &format!("{CAL}a1.ics"),
        &vtodo(
            "UID:a1\r\nSUMMARY:d9qr\r\nATTENDEE;CN=s8vc;ROLE=REQ-PARTICIPANT:mailto:s8vc@w3np.example\r\n",
        ),
    );
    sync(&mut s, &account, &mut server);
    let task = find(&s, &w, "d9qr");
    assert_eq!(task.assignee_ids.len(), 1);
    let person = s
        .people()
        .unwrap()
        .into_iter()
        .find(|p| p.id == task.assignee_ids[0])
        .unwrap();
    assert_eq!(person.name, "s8vc");
}

#[test]
fn a_person_named_after_the_mailbox_goes_out_without_a_name() {
    let (mut s, account, w) = setup();
    let mut server = Memory::new();
    server.edit(
        &format!("{CAL}a1.ics"),
        &vtodo(
            "UID:a1\r\nSUMMARY:d9qr\r\nATTENDEE;CN=s8vc;ROLE=REQ-PARTICIPANT:mailto:s8vc@w3np.example\r\n",
        ),
    );
    sync(&mut s, &account, &mut server);
    let person = find(&s, &w, "d9qr").assignee_ids[0].clone();
    s.create_task(
        Some(&w.id),
        &TaskDraft {
            title: "u2fj".into(),
            assignee_ids: vec![person],
            ..Default::default()
        },
    )
    .unwrap();
    sync(&mut s, &account, &mut server);
    let ics = server
        .objects
        .values()
        .map(|(_, ics)| ics)
        .find(|ics| ics.contains("SUMMARY:u2fj"))
        .unwrap();
    let attendee = ics.lines().find(|l| l.starts_with("ATTENDEE")).unwrap();
    assert!(attendee.ends_with(":mailto:s8vc@w3np.example"), "{ics}");
    assert!(!attendee.contains("CN="), "{ics}");
}

#[test]
fn a_remote_edit_keeps_the_local_parent_and_estimate() {
    let (mut s, account, w) = setup();
    let parent = s
        .create_task(Some(&w.id), &TaskDraft::titled("t1gh"))
        .unwrap();
    s.create_task(
        Some(&w.id),
        &TaskDraft {
            title: "v4bx".into(),
            parent_id: Some(parent.id.clone()),
            estimate: malakt_core::estimate::parse("1日"),
            ..Default::default()
        },
    )
    .unwrap();
    let mut server = Memory::new();
    sync(&mut s, &account, &mut server);
    let (href, ics) = server
        .objects
        .iter()
        .find(|(_, (_, ics))| ics.contains("SUMMARY:v4bx"))
        .map(|(href, (_, ics))| (href.clone(), ics.clone()))
        .unwrap();
    server.edit(&href, &ics.replace("SUMMARY:v4bx", "SUMMARY:a8ke"));
    sync(&mut s, &account, &mut server);
    let child = find(&s, &w, "a8ke");
    assert_eq!(child.parent_id.as_deref(), Some(parent.id.as_str()));
    assert_eq!(child.estimate, malakt_core::estimate::parse("1日"));
}

#[test]
fn a_task_finished_and_given_a_subtask_here_while_the_server_renames_it_keeps_both_sides() {
    let (mut s, account, w) = setup();
    let t = s
        .create_task(Some(&w.id), &TaskDraft::titled("t1gh"))
        .unwrap();
    let mut server = Memory::new();
    sync(&mut s, &account, &mut server);

    let mut draft = malakt_core::TaskDraft::from(&s.task(&t.id).unwrap());
    draft.status = Status::Completed;
    draft.due = Some("2026-12-22".into());
    s.update_task(&t.id, &draft).unwrap();
    let child = s
        .create_task(
            Some(&w.id),
            &TaskDraft {
                title: "v4bx".into(),
                parent_id: Some(t.id.clone()),
                ..Default::default()
            },
        )
        .unwrap();

    let (href, ics) = server
        .objects
        .iter()
        .find(|(_, (_, ics))| ics.contains("SUMMARY:t1gh"))
        .map(|(href, (_, ics))| (href.clone(), ics.clone()))
        .unwrap();
    server.edit(&href, &ics.replace("SUMMARY:t1gh", "SUMMARY:a8ke"));
    sync(&mut s, &account, &mut server);

    let parent = find(&s, &w, "a8ke");
    assert_eq!(parent.id, t.id);
    assert_eq!(parent.status, Status::Completed);
    assert_eq!(parent.due.as_deref(), Some("2026-12-22"));
    let kept = find(&s, &w, "v4bx");
    assert_eq!(kept.id, child.id);
    assert_eq!(kept.parent_id.as_deref(), Some(t.id.as_str()));
    assert!(server.objects[&href].1.contains("STATUS:COMPLETED"));
    assert!(server.objects[&href].1.contains("SUMMARY:a8ke"));
    assert!(server.objects[&href].1.contains("DUE;VALUE=DATE:20261222"));
}

#[test]
fn a_task_repeated_and_completed_here_then_renamed_on_the_server_keeps_its_repeat_and_next_round() {
    let (mut s, account, w) = setup();
    let mut first = TaskDraft::titled("t1gh");
    first.due = Some("2026-12-20".into());
    let t = s.create_task(Some(&w.id), &first).unwrap();
    let mut server = Memory::new();
    sync(&mut s, &account, &mut server);
    let href = server
        .objects
        .iter()
        .find(|(_, (_, ics))| ics.contains("SUMMARY:t1gh"))
        .map(|(href, _)| href.clone())
        .unwrap();

    let weekly = malakt_core::repeat::Rule::weekly("2026-12-20");
    s.set_repeat(&t.id, Some(&weekly), "2026-11-27 12:00")
        .unwrap();
    s.set_task_status(&t.id, Status::Completed).unwrap();
    sync(&mut s, &account, &mut server);
    assert!(server.objects[&href].1.contains("STATUS:COMPLETED"));

    let made = s.sweep_repeats("2026-12-27 00:00").unwrap();
    assert_eq!(made.len(), 1);
    sync(&mut s, &account, &mut server);
    assert_eq!(server.objects.len(), 2);

    let ics = server.objects[&href]
        .1
        .replace("SUMMARY:t1gh", "SUMMARY:a8ke");
    server.edit(&href, &ics);
    sync(&mut s, &account, &mut server);

    let renamed = s.task(&t.id).unwrap();
    assert_eq!(renamed.title, "a8ke");
    assert_eq!(renamed.status, Status::Completed);
    assert!(s.repeat(&t.id).unwrap().is_none());
    assert!(s.repeat(&made[0]).unwrap().is_some());
    let next = s.task(&made[0]).unwrap();
    assert_eq!(next.title, "t1gh");
    assert_eq!(next.due.as_deref(), Some("2026-12-27"));
    assert_eq!(server.objects.len(), 2);
    assert!(server.objects[&href].1.contains("SUMMARY:a8ke"));
}

#[test]
fn a_title_renamed_here_and_a_due_date_moved_on_the_server_both_survive_a_sync() {
    let (mut s, account, w) = setup();
    let mut draft = TaskDraft::titled("t1gh");
    draft.due = Some("2026-12-22".into());
    let t = s.create_task(Some(&w.id), &draft).unwrap();
    let mut server = Memory::new();
    sync(&mut s, &account, &mut server);

    let mut local = TaskDraft::from(&s.task(&t.id).unwrap());
    local.title = "k5wd".into();
    s.update_task(&t.id, &local).unwrap();

    let (href, ics) = server
        .objects
        .iter()
        .find(|(_, (_, ics))| ics.contains("SUMMARY:t1gh"))
        .map(|(href, (_, ics))| (href.clone(), ics.clone()))
        .unwrap();
    server.edit(
        &href,
        &ics.replace("DUE;VALUE=DATE:20261222", "DUE;VALUE=DATE:20261224"),
    );
    sync(&mut s, &account, &mut server);

    let merged = find(&s, &w, "k5wd");
    assert_eq!(merged.id, t.id);
    assert_eq!(merged.due.as_deref(), Some("2026-12-24"));
    assert!(server.objects[&href].1.contains("SUMMARY:k5wd"));
    assert!(server.objects[&href].1.contains("DUE;VALUE=DATE:20261224"));
}

#[test]
fn a_task_deleted_here_is_not_brought_back_when_the_server_changes_it() {
    let (mut s, account, w) = setup();
    let t = s
        .create_task(Some(&w.id), &TaskDraft::titled("m2vb"))
        .unwrap();
    let mut server = Memory::new();
    sync(&mut s, &account, &mut server);

    s.delete_task(&t.id).unwrap();
    let (href, ics) = server
        .objects
        .iter()
        .find(|(_, (_, ics))| ics.contains("SUMMARY:m2vb"))
        .map(|(href, (_, ics))| (href.clone(), ics.clone()))
        .unwrap();
    server.edit(&href, &ics.replace("SUMMARY:m2vb", "SUMMARY:x7pn"));
    sync(&mut s, &account, &mut server);

    let left = s.tasks(w.id.as_str(), &Default::default()).unwrap();
    assert!(left.is_empty());
    assert!(server.objects[&href].1.contains("SUMMARY:x7pn"));
}

#[test]
fn a_title_changed_here_then_undone_goes_back_to_the_server_on_the_next_sync() {
    let (mut s, account, w) = setup();
    let t = s
        .create_task(Some(&w.id), &TaskDraft::titled("h5wq"))
        .unwrap();
    let mut server = Memory::new();
    sync(&mut s, &account, &mut server);

    s.update_task(&t.id, &TaskDraft::titled("r8zn")).unwrap();
    sync(&mut s, &account, &mut server);
    assert!(server
        .objects
        .values()
        .any(|(_, ics)| ics.contains("SUMMARY:r8zn")));

    assert!(s.undo().unwrap());
    sync(&mut s, &account, &mut server);

    assert_eq!(find(&s, &w, "h5wq").id, t.id);
    assert!(server
        .objects
        .values()
        .any(|(_, ics)| ics.contains("SUMMARY:h5wq")));
    assert!(!server
        .objects
        .values()
        .any(|(_, ics)| ics.contains("SUMMARY:r8zn")));
    assert_eq!(server.objects.len(), 1);
}

#[test]
fn a_task_deleted_here_then_undone_comes_back_once_on_the_server() {
    let (mut s, account, w) = setup();
    let t = s
        .create_task(Some(&w.id), &TaskDraft::titled("k3jv"))
        .unwrap();
    let mut server = Memory::new();
    sync(&mut s, &account, &mut server);

    s.delete_task(&t.id).unwrap();
    sync(&mut s, &account, &mut server);
    assert_eq!(server.objects.len(), 1);

    assert!(s.undo().unwrap());
    sync(&mut s, &account, &mut server);
    sync(&mut s, &account, &mut server);

    let left = s.tasks(w.id.as_str(), &Default::default()).unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].id, t.id);
    assert_eq!(server.objects.len(), 1);
    assert!(server
        .objects
        .values()
        .any(|(_, ics)| ics.contains("SUMMARY:k3jv")));
}

#[test]
fn a_task_also_shown_in_another_workspace_keeps_its_server_copy_when_unlinked_and_then_deleted() {
    let (mut s, account, w) = setup();
    let other = s.create_workspace(None, "v8fk").unwrap();
    let t = s
        .create_task(Some(&w.id), &TaskDraft::titled("b2nc"))
        .unwrap();
    s.link_task(&t.id, &other.id).unwrap();
    let mut server = Memory::new();
    sync(&mut s, &account, &mut server);
    assert_eq!(server.objects.len(), 1);
    assert!(server
        .objects
        .values()
        .any(|(_, ics)| ics.contains("SUMMARY:b2nc")));

    s.unlink_task(&t.id, &other.id).unwrap();
    sync(&mut s, &account, &mut server);
    assert_eq!(server.objects.len(), 1);
    assert_eq!(find(&s, &w, "b2nc").id, t.id);

    s.delete_task(&t.id).unwrap();
    sync(&mut s, &account, &mut server);
    sync(&mut s, &account, &mut server);

    assert!(s
        .tasks(w.id.as_str(), &Default::default())
        .unwrap()
        .is_empty());
    assert!(s
        .tasks(other.id.as_str(), &Default::default())
        .unwrap()
        .is_empty());
    assert_eq!(server.objects.len(), 1);
}

#[test]
fn a_task_completed_on_the_server_then_reopened_here_reaches_a_second_store_as_open() {
    let (mut s, account, w) = setup();
    let t = s
        .create_task(Some(&w.id), &TaskDraft::titled("k4vt"))
        .unwrap();
    let mut server = Memory::new();
    sync(&mut s, &account, &mut server);
    let href = server.objects.keys().next().unwrap().clone();

    let done = server.objects[&href]
        .1
        .replace("STATUS:NEEDS-ACTION", "STATUS:COMPLETED");
    server.edit(&href, &done);
    sync(&mut s, &account, &mut server);
    assert_eq!(find(&s, &w, "k4vt").status, Status::Completed);

    s.set_task_status(&t.id, Status::NeedsAction).unwrap();
    sync(&mut s, &account, &mut server);
    assert!(server.objects[&href].1.contains("STATUS:NEEDS-ACTION"));
    assert_eq!(server.objects.len(), 1);

    let (mut other, other_account, other_w) = setup();
    sync(&mut other, &other_account, &mut server);
    assert_eq!(find(&other, &other_w, "k4vt").status, Status::NeedsAction);
    assert_eq!(
        other
            .tasks(other_w.id.as_str(), &Default::default())
            .unwrap()
            .len(),
        1
    );
}
