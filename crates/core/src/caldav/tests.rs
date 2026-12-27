use malakt_caldav::memory::Memory;
use malakt_words::{within, Lang};

use super::*;

const CAL: &str = "/dav/cal/";
const ME: &str = "https://id.ij8nrifm.example/users/me";

fn setup() -> (Store, Account, Calendar, Workspace) {
    let mut s = Store::open_in_memory().unwrap();
    s.ensure_self().unwrap();
    let account = s
        .add_caldav_account(
            "https://dav.ij8nrifm.example/dav/",
            "me",
            "",
            &[ME.to_owned()],
            &[Found {
                href: CAL.into(),
                name: "れは".into(),
                read_only: false,
            }],
        )
        .unwrap();
    let cal = s.caldav_calendars(&account.id).unwrap().remove(0);
    let w = s.create_workspace(None, "れは").unwrap();
    s.link_caldav_calendar(&cal.id, Some(&w.id)).unwrap();
    s.undo_mark().unwrap();
    (s, account, cal, w)
}

fn sync(s: &mut Store, account: &Account, server: &mut Memory) -> (Outcome, Applied) {
    let input = s.caldav_input(&account.id).unwrap();
    let out = malakt_caldav::sync(server, &input);
    let applied = s.apply_caldav(&account.id, &out).unwrap();
    (out, applied)
}

fn draft(title: &str) -> TaskDraft {
    TaskDraft::titled(title)
}

fn find(s: &Store, w: &Workspace, title: &str) -> Task {
    s.tasks(w.id.as_str(), &Default::default())
        .unwrap()
        .into_iter()
        .find(|t| t.title == title)
        .unwrap_or_else(|| panic!("{title} がない"))
}

const REMOTE: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Other//EN\r\nBEGIN:VTODO\r\nUID:r1\r\nSUMMARY:である吾輩は猫\r\nDESCRIPTION:載せられてぷ\\n\\nhttps://tasks.ij8nrifm.example/t/r1\r\nURL:https://blog.ij8nrifm.example/p/1\r\nSTATUS:NEEDS-ACTION\r\nDUE;VALUE=DATE:20261205\r\nATTENDEE;CN=自分;ROLE=REQ-PARTICIPANT:https://id.ij8nrifm.example/users/me\r\nATTENDEE;CN=ytpzfk9s;ROLE=CHAIR:https://id.ij8nrifm.example/users/epjomkef\r\nEND:VTODO\r\nEND:VCALENDAR\r\n";

#[test]
fn tasks_go_out_and_come_in() {
    let (mut s, account, _, w) = setup();
    s.create_task(Some(&w.id), &draft("て煮て食うとい"))
        .unwrap();
    let mut server = Memory::new();
    server.edit(&format!("{CAL}r1.ics"), REMOTE);
    let (out, applied) = sync(&mut s, &account, &mut server);
    assert!(
        out.errors.is_empty() && applied.errors.is_empty(),
        "{out:?} {applied:?}"
    );

    assert_eq!(server.objects.len(), 2);
    assert!(server
        .objects
        .values()
        .any(|(_, ics)| ics.contains("SUMMARY:て煮て食うとい")));

    let t = find(&s, &w, "である吾輩は猫");
    assert_eq!(t.description, "載せられてぷ");
    assert_eq!(
        t.urls,
        vec![
            "https://blog.ij8nrifm.example/p/1".to_owned(),
            "https://tasks.ij8nrifm.example/t/r1".to_owned()
        ]
    );
    assert_eq!(t.due.as_deref(), Some("2026-12-05"));
    assert!(matches!(t.created_by, Actor::Sync(ref h) if h == "dav.ij8nrifm.example"));
    let people = s.people().unwrap();
    let me = people.iter().find(|p| p.is_self).unwrap();
    let epjomkef = people.iter().find(|p| p.name == "ytpzfk9s").unwrap();
    assert!(t.assignee_ids.contains(&me.id));
    assert!(t.assignee_ids.contains(&epjomkef.id));
    assert_eq!(epjomkef.workspace_ids, vec![w.id.clone()]);
    assert_eq!(t.roles_of(&epjomkef.id), Some(Roles::of(&[Role::A])));

    server.calls.clear();
    let (out, _) = sync(&mut s, &account, &mut server);
    assert!(
        server.calls.iter().all(|c| !c.starts_with("put")),
        "{:?}",
        server.calls
    );
    assert!(out.updates.is_empty());

    assert!(s.undo().unwrap());
    find(&s, &w, "である吾輩は猫");
    let titles: Vec<String> = s
        .tasks(w.id.as_str(), &Default::default())
        .unwrap()
        .into_iter()
        .map(|t| t.title)
        .collect();
    assert_eq!(titles, vec!["である吾輩は猫".to_owned()]);
}

#[test]
fn editing_the_description_keeps_the_server_link() {
    let (mut s, account, _, w) = setup();
    let mut server = Memory::new();
    server.edit(&format!("{CAL}r1.ics"), REMOTE);
    sync(&mut s, &account, &mut server);
    let t = find(&s, &w, "である吾輩は猫");
    let mut d = TaskDraft::from(&t);
    d.description = "吾輩は猫であ".into();
    d.urls.push("https://ij8nrifm.example/mine".into());
    s.update_task(&t.id, &d).unwrap();
    let (out, applied) = sync(&mut s, &account, &mut server);
    assert!(out.errors.is_empty() && applied.errors.is_empty());
    let ics = server.ics(&format!("{CAL}r1.ics")).unwrap();
    assert!(
        ics.contains("DESCRIPTION:吾輩は猫であ\\n\\nhttps://tasks.ij8nrifm.example/t/r1"),
        "{ics}"
    );
    assert!(ics.contains("URL:https://blog.ij8nrifm.example/p/1"));
    let t = s.task(&t.id).unwrap();
    assert_eq!(t.urls.len(), 3);
    assert!(t.urls.contains(&"https://ij8nrifm.example/mine".to_owned()));
}

#[test]
fn server_changes_and_deletes_come_in() {
    let (mut s, account, _, w) = setup();
    let mut server = Memory::new();
    server.edit(&format!("{CAL}r1.ics"), REMOTE);
    sync(&mut s, &account, &mut server);
    let t = find(&s, &w, "である吾輩は猫");
    let ics = REMOTE
        .replace("STATUS:NEEDS-ACTION", "STATUS:COMPLETED")
        .replace("SUMMARY:である吾輩は猫", "SUMMARY:である吾輩は猫（済）");
    server.edit(&format!("{CAL}r1.ics"), &ics);
    let (_, applied) = sync(&mut s, &account, &mut server);
    assert!(applied.changed);
    let t = s.task(&t.id).unwrap();
    assert_eq!(t.title, "である吾輩は猫（済）");
    assert_eq!(t.status, Status::Completed);
    server.calls.clear();
    sync(&mut s, &account, &mut server);
    assert!(
        server.calls.iter().all(|c| !c.starts_with("put")),
        "{:?}",
        server.calls
    );

    server.remove(&format!("{CAL}r1.ics"));
    sync(&mut s, &account, &mut server);
    assert!(s.task(&t.id).is_err());
}

#[test]
fn deleting_the_workspace_leaves_the_server_alone() {
    let (mut s, account, cal, w) = setup();
    s.create_task(Some(&w.id), &draft("A")).unwrap();
    let mut server = Memory::new();
    sync(&mut s, &account, &mut server);
    assert_eq!(server.objects.len(), 1);
    s.delete_workspace(&w.id).unwrap();
    server.calls.clear();
    sync(&mut s, &account, &mut server);
    assert_eq!(server.objects.len(), 1);
    assert!(server.calls.is_empty(), "{:?}", server.calls);
    let cal = s
        .caldav_calendars(&account.id)
        .unwrap()
        .into_iter()
        .find(|c| c.id == cal.id)
        .unwrap();
    assert_eq!(cal.workspace_id, None);
}

#[test]
fn deleting_a_task_leaves_the_server_alone_and_it_does_not_come_back() {
    let (mut s, account, cal, w) = setup();
    let mine = s
        .create_task(Some(&w.id), &draft("て煮て食うとい"))
        .unwrap();
    let mut server = Memory::new();
    server.edit(&format!("{CAL}r1.ics"), REMOTE);
    sync(&mut s, &account, &mut server);
    assert_eq!(server.objects.len(), 2);
    let theirs = find(&s, &w, "である吾輩は猫");
    s.undo_mark().unwrap();
    s.delete_task(&mine.id).unwrap();
    s.delete_task(&theirs.id).unwrap();
    s.undo_mark().unwrap();

    server.calls.clear();
    let (out, applied) = sync(&mut s, &account, &mut server);
    assert!(
        out.errors.is_empty() && applied.errors.is_empty(),
        "{out:?} {applied:?}"
    );
    assert_eq!(server.objects.len(), 2);
    assert!(
        server
            .calls
            .iter()
            .all(|c| !c.starts_with("delete") && !c.starts_with("put")),
        "{:?}",
        server.calls
    );
    server.edit(
        &format!("{CAL}r1.ics"),
        &REMOTE.replace("SUMMARY:である吾輩は猫", "SUMMARY:である吾輩は猫（沢）"),
    );
    sync(&mut s, &account, &mut server);
    server.expired = true;
    sync(&mut s, &account, &mut server);
    server.expired = false;
    s.link_caldav_calendar(&cal.id, None).unwrap();
    s.link_caldav_calendar(&cal.id, Some(&w.id)).unwrap();
    sync(&mut s, &account, &mut server);
    assert!(s
        .tasks(w.id.as_str(), &Default::default())
        .unwrap()
        .is_empty());
    assert_eq!(server.objects.len(), 2);

    assert!(s.undo().unwrap());
    let (out, applied) = sync(&mut s, &account, &mut server);
    assert!(
        out.errors.is_empty() && applied.errors.is_empty(),
        "{out:?} {applied:?}"
    );
    assert_eq!(server.objects.len(), 2);
    s.task(&mine.id).unwrap();
    let mut d = TaskDraft::from(&s.task(&theirs.id).unwrap());
    d.priority = 2;
    s.update_task(&theirs.id, &d).unwrap();
    sync(&mut s, &account, &mut server);
    let t = s.task(&theirs.id).unwrap();
    assert_eq!((t.title.as_str(), t.priority), ("である吾輩は猫（沢）", 2));
    let ics = server.ics(&format!("{CAL}r1.ics")).unwrap();
    assert!(
        ics.contains("SUMMARY:である吾輩は猫（沢）") && ics.contains("PRIORITY:2"),
        "{ics}"
    );
}

#[test]
fn deleting_a_parent_keeps_the_child_under_it_on_the_server() {
    let (mut s, account, _, w) = setup();
    let parent = s.create_task(Some(&w.id), &draft("た所")).unwrap();
    let mut d = draft("マイク");
    d.parent_id = Some(parent.id.clone());
    let child = s.create_task(Some(&w.id), &d).unwrap();
    let mut server = Memory::new();
    sync(&mut s, &account, &mut server);
    sync(&mut s, &account, &mut server);
    let child_ics = |server: &Memory| {
        server
            .objects
            .values()
            .find(|(_, ics)| ics.contains("SUMMARY:マイク"))
            .map(|(_, ics)| ics.clone())
            .unwrap()
    };
    assert!(child_ics(&server).contains("RELATED-TO"));
    s.delete_task(&parent.id).unwrap();
    server.calls.clear();
    let (out, applied) = sync(&mut s, &account, &mut server);
    assert!(
        out.errors.is_empty() && applied.errors.is_empty(),
        "{out:?} {applied:?}"
    );
    assert!(
        server.calls.iter().all(|c| !c.starts_with("put")),
        "{:?}",
        server.calls
    );
    assert_eq!(server.objects.len(), 2);
    assert!(child_ics(&server).contains("RELATED-TO"));
    assert_eq!(s.task(&child.id).unwrap().parent_id, None);
}

#[test]
fn moving_a_task_out_of_the_workspace_removes_it_from_the_server() {
    let (mut s, account, _, w) = setup();
    let t = s.create_task(Some(&w.id), &draft("A")).unwrap();
    let mut server = Memory::new();
    sync(&mut s, &account, &mut server);
    assert_eq!(server.objects.len(), 1);
    let w2 = s.create_workspace(None, "ほか").unwrap();
    s.move_task(&t.id, Some(&w2.id)).unwrap();
    sync(&mut s, &account, &mut server);
    assert!(server.objects.is_empty());
    assert!(s.task(&t.id).is_ok());
}

#[test]
fn edits_made_during_a_sync_are_not_overwritten() {
    let (mut s, account, _, w) = setup();
    let mut server = Memory::new();
    server.edit(&format!("{CAL}r1.ics"), REMOTE);
    sync(&mut s, &account, &mut server);
    let t = find(&s, &w, "である吾輩は猫");
    server.edit(
        &format!("{CAL}r1.ics"),
        &REMOTE.replace("SUMMARY:である吾輩は猫", "SUMMARY:サーバー"),
    );
    let input = s.caldav_input(&account.id).unwrap();
    let out = malakt_caldav::sync(&mut server, &input);
    let mut d = TaskDraft::from(&s.task(&t.id).unwrap());
    d.priority = 2;
    s.update_task(&t.id, &d).unwrap();
    s.apply_caldav(&account.id, &out).unwrap();
    assert_eq!(s.task(&t.id).unwrap().title, "である吾輩は猫");
    sync(&mut s, &account, &mut server);
    let t = s.task(&t.id).unwrap();
    assert_eq!((t.title.as_str(), t.priority), ("サーバー", 2));
    assert!(server
        .ics(&format!("{CAL}r1.ics"))
        .unwrap()
        .contains("PRIORITY:2"));
}

#[test]
fn one_workspace_per_calendar() {
    let (mut s, account, _, w) = setup();
    let mut found = vec![Found {
        href: CAL.into(),
        name: "れは".into(),
        read_only: false,
    }];
    found.push(Found {
        href: "/dav/other/".into(),
        name: "ほか".into(),
        read_only: true,
    });
    s.refresh_caldav_calendars(&account.id, &[ME.to_owned()], &found)
        .unwrap();
    let cals = s.caldav_calendars(&account.id).unwrap();
    assert_eq!(cals.len(), 2);
    let other = cals.iter().find(|c| c.name == "ほか").unwrap();
    assert!(other.read_only);
    assert!(s.link_caldav_calendar(&other.id, Some(&w.id)).is_err());
    s.remove_caldav_account(&account.id).unwrap();
    assert!(s.caldav_accounts().unwrap().is_empty());
    assert!(s.caldav_calendar_of(&w.id).unwrap().is_none());
}

#[test]
fn local_people_get_stable_uris() {
    let id = new_id();
    let uuid = uuid_of(&id).unwrap();
    assert_eq!(uuid.len(), 36);
    assert_eq!(id_of_uuid(&uuid).as_deref(), Some(id.as_str()));
    assert_eq!(
        name_from_uri("mailto:hiuc3lgt@ij8nrifm.example"),
        "hiuc3lgt"
    );
    assert_eq!(
        name_from_uri("https://id.ij8nrifm.example/users/42"),
        "名前のない担当者"
    );
}

#[test]
fn unlinked_calendars_keep_their_links() {
    let (mut s, account, _, _) = setup();
    let other = Found {
        href: "/dav/other/".into(),
        name: "ほか".into(),
        read_only: false,
    };
    let found = [
        Found {
            href: CAL.into(),
            name: "れは".into(),
            read_only: false,
        },
        other.clone(),
    ];
    s.refresh_caldav_calendars(&account.id, &[ME.to_owned()], &found)
        .unwrap();
    let cal2 = s
        .caldav_calendars(&account.id)
        .unwrap()
        .into_iter()
        .find(|c| c.href == other.href)
        .unwrap();
    let w2 = s.create_workspace(None, "ほか").unwrap();
    s.link_caldav_calendar(&cal2.id, Some(&w2.id)).unwrap();
    let mut server = Memory::new();
    server.edit("/dav/other/r1.ics", REMOTE);
    sync(&mut s, &account, &mut server);
    let t = find(&s, &w2, "である吾輩は猫");
    assert!(!s.caldav_links(&t.id).unwrap().is_empty());

    s.link_caldav_calendar(&cal2.id, None).unwrap();
    sync(&mut s, &account, &mut server);
    assert!(!s.caldav_links(&t.id).unwrap().is_empty());
}

#[test]
fn tasks_moved_away_during_a_sync_are_not_deleted() {
    let (mut s, account, _, w) = setup();
    let mut server = Memory::new();
    server.edit(&format!("{CAL}r1.ics"), REMOTE);
    sync(&mut s, &account, &mut server);
    let t = find(&s, &w, "である吾輩は猫");
    server.remove(&format!("{CAL}r1.ics"));
    let input = s.caldav_input(&account.id).unwrap();
    let out = malakt_caldav::sync(&mut server, &input);
    assert_eq!(out.deletes.len(), 1);
    let w2 = s.create_workspace(None, "ほか").unwrap();
    s.move_task(&t.id, Some(&w2.id)).unwrap();
    s.apply_caldav(&account.id, &out).unwrap();
    assert_eq!(
        s.task(&t.id).unwrap().workspace_id.as_deref(),
        Some(w2.id.as_str())
    );
}

#[test]
fn account_shows_its_name_or_user_and_host() {
    let mut s = Store::open_in_memory().unwrap();
    let plain = s
        .add_caldav_account("https://dav.ij8nrifm.example/dav/", "me", " ", &[], &[])
        .unwrap();
    assert_eq!(plain.label(), "me@dav.ij8nrifm.example");
    let named = s
        .add_caldav_account(
            "https://dav.ij8nrifm.example/dav/",
            "you",
            " 仕事\n確 ",
            &[],
            &[],
        )
        .unwrap();
    assert_eq!(named.label(), "仕事 確");
    let read: Vec<String> = s
        .caldav_accounts()
        .unwrap()
        .iter()
        .map(|a| a.label())
        .collect();
    assert!(read.contains(&"me@dav.ij8nrifm.example".to_owned()));
    assert!(read.contains(&"仕事 確".to_owned()));
}

#[test]
fn assignees_changed_here_survive_other_changes_on_the_server() {
    let (mut s, account, _, w) = setup();
    let mut server = Memory::new();
    let href = format!("{CAL}r2.ics");
    let ics = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Other//EN\r\nBEGIN:VTODO\r\nUID:r2\r\nSUMMARY:会場\r\nSTATUS:NEEDS-ACTION\r\nATTENDEE;ROLE=REQ-PARTICIPANT:https://id.ij8nrifm.example/users/me\r\nATTENDEE;ROLE=REQ-PARTICIPANT:https://id.ij8nrifm.example/users/epjomkef\r\nEND:VTODO\r\nEND:VCALENDAR\r\n";
    server.edit(&href, ics);
    sync(&mut s, &account, &mut server);
    let t = find(&s, &w, "会場");
    let me = s.people().unwrap().into_iter().find(|p| p.is_self).unwrap();
    let epjomkef = t
        .assignee_ids
        .iter()
        .find(|p| **p != me.id)
        .unwrap()
        .clone();

    let hey = s.create_person("うと", false).unwrap();
    let mut d = TaskDraft::from(&t);
    d.assignee_ids = vec![epjomkef.clone(), hey.id.clone()];
    s.update_task(&t.id, &d).unwrap();
    server.edit(
        &href,
        &ics.replace(
            "ATTENDEE;ROLE=REQ-PARTICIPANT:https://id.ij8nrifm.example/users/me",
            "ATTENDEE;CN=Qm9z4S7s;ROLE=REQ-PARTICIPANT:https://id.ij8nrifm.example/users/me",
        )
        .replace(
            "REQ-PARTICIPANT:https://id.ij8nrifm.example/users/epjomkef",
            "REQ-PARTICIPANT;CN=Epjomkef;PARTSTAT=COMPLETED:https://id.ij8nrifm.example/users/epjomkef",
        ),
    );
    let (out, _) = sync(&mut s, &account, &mut server);
    assert!(out.notices.is_empty(), "{:?}", out.notices);
    let t = s.task(&t.id).unwrap();
    assert_eq!(t.assignee_ids.len(), 2, "{:?}", t.assignee_ids);
    assert!(t.assignee_ids.contains(&epjomkef) && t.assignee_ids.contains(&hey.id));
    let i = t.assignee_ids.iter().position(|p| *p == epjomkef).unwrap();
    assert!(
        t.assignee_done[i].is_some(),
        "サーバーで完了にしたytpzfk9sの分"
    );
    let sent = server.ics(&href).unwrap().replace("\r\n ", "");
    assert!(!sent.contains("users/me"), "{sent}");
    assert!(sent.contains("CN=Epjomkef;"), "{sent}");
    assert!(sent.contains("CN=うと"), "{sent}");
    assert!(
        sent.contains(&format!("urn:uuid:{}", uuid_of(&hey.id).unwrap())),
        "{sent}"
    );

    server.calls.clear();
    sync(&mut s, &account, &mut server);
    assert!(
        server.calls.iter().all(|c| !c.starts_with("put")),
        "{:?}",
        server.calls
    );

    let now = server.ics(&href).unwrap().replace("\r\n ", "");
    let without_other: String = now
        .split("\r\n")
        .filter(|l| !l.contains("users/epjomkef"))
        .collect::<Vec<_>>()
        .join("\r\n");
    server.edit(&href, &without_other);
    sync(&mut s, &account, &mut server);
    assert_eq!(s.task(&t.id).unwrap().assignee_ids, vec![hey.id.clone()]);
}

#[test]
fn people_without_names_get_their_server_names() {
    let (mut s, account, _, w) = setup();
    let mut server = Memory::new();
    let href = format!("{CAL}r3.ics");
    let ics = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Other//EN\r\nBEGIN:VTODO\r\nUID:r3\r\nSUMMARY:こで\r\nSTATUS:NEEDS-ACTION\r\nATTENDEE;ROLE=REQ-PARTICIPANT:https://id.ij8nrifm.example/users/QMRTe48ZPLA\r\nATTENDEE;ROLE=REQ-PARTICIPANT:https://id.ij8nrifm.example/users/WorBefkxtz\r\nATTENDEE;ROLE=REQ-PARTICIPANT:https://id.ij8nrifm.example/users/jKSyGNap5n\r\nEND:VTODO\r\nEND:VCALENDAR\r\n";
    server.edit(&href, ics);
    sync(&mut s, &account, &mut server);
    let t = find(&s, &w, "こで");
    let names = |s: &Store, t: &Task| -> Vec<String> {
        let people = s.people().unwrap();
        let mut v: Vec<String> = t
            .assignee_ids
            .iter()
            .map(|id| people.iter().find(|p| p.id == *id).unwrap().name.clone())
            .collect();
        v.sort();
        v
    };
    assert_eq!(names(&s, &t), vec!["名前のない担当者"; 3]);
    server.calls.clear();
    sync(&mut s, &account, &mut server);
    assert!(
        server.calls.iter().all(|c| !c.starts_with("put")),
        "{:?}",
        server.calls
    );

    s.fix_caldav_names(true).unwrap();
    let (etag, token): (String, Option<String>) = s
        .conn
        .query_row(
            "SELECT i.etag, c.token FROM caldav_items i JOIN caldav_calendars c ON c.id = i.calendar_id",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((etag.as_str(), token), ("", None));
    sync(&mut s, &account, &mut server);
    let etag: String = s
        .conn
        .query_row("SELECT etag FROM caldav_items", [], |r| r.get(0))
        .unwrap();
    assert!(!etag.is_empty());

    let people = s.people().unwrap();
    let id_of = |tail: &str| -> String {
        s.conn
            .query_row(
                "SELECT person_id FROM caldav_people WHERE account_id = ?1 AND uri = ?2",
                params![
                    account.id,
                    format!("https://id.ij8nrifm.example/users/{tail}")
                ],
                |r| r.get(0),
            )
            .unwrap()
    };
    let (qmr, wor, jks) = (
        id_of("QMRTe48ZPLA"),
        id_of("WorBefkxtz"),
        id_of("jKSyGNap5n"),
    );
    assert!(people.iter().any(|p| p.id == qmr));
    s.update_person(&qmr, "QMRTe48ZPLA", "").unwrap();
    s.update_person(&wor, "WorBefkxtz", "").unwrap();
    s.update_person(&jks, "人間とい", "").unwrap();
    s.fix_caldav_people_names().unwrap();
    let t = s.task(&t.id).unwrap();
    assert_eq!(
        names(&s, &t),
        vec!["人間とい", "名前のない担当者", "名前のない担当者"]
    );

    server.edit(
        &href,
        &ics.replace(
            "ATTENDEE;ROLE=REQ-PARTICIPANT:https://id.ij8nrifm.example/users/QMRTe48ZPLA",
            "ATTENDEE;CN=q6d1zz3r;ROLE=REQ-PARTICIPANT:https://id.ij8nrifm.example/users/QMRTe48ZPLA",
        )
        .replace(
            "ATTENDEE;ROLE=REQ-PARTICIPANT:https://id.ij8nrifm.example/users/jKSyGNap5n",
            "ATTENDEE;CN=ed5iulxl;ROLE=REQ-PARTICIPANT:https://id.ij8nrifm.example/users/jKSyGNap5n",
        ),
    );
    sync(&mut s, &account, &mut server);
    let t = s.task(&t.id).unwrap();
    assert_eq!(
        names(&s, &t),
        vec!["q6d1zz3r", "人間とい", "名前のない担当者"]
    );
    assert!(!server.ics(&href).unwrap().contains("人間とい"));
}

#[test]
fn synced_workspaces_and_tasks_show_where_they_sync() {
    let (mut s, account, _, w) = setup();
    let other = s.create_workspace(None, "家").unwrap();
    let mut server = Memory::new();
    server.edit(&format!("{CAL}r1.ics"), REMOTE);
    sync(&mut s, &account, &mut server);
    let label = "CalDAV（me@dav.ij8nrifm.example）「れは」";
    assert_eq!(
        s.sync_label_of_workspace(&w.id).unwrap().as_deref(),
        Some(label)
    );
    assert_eq!(s.sync_label_of_workspace(&other.id).unwrap(), None);
    let labels = s.sync_labels_of_workspaces().unwrap();
    assert_eq!(labels.len(), 1);
    assert_eq!(labels[&w.id], label);
    let task = find(&s, &w, "である吾輩は猫");
    assert_eq!(
        s.sync_label_of_task(&task.id).unwrap().as_deref(),
        Some(label)
    );
    let local = s.create_task(Some(&other.id), &draft("買い物")).unwrap();
    assert_eq!(s.sync_label_of_task(&local.id).unwrap(), None);

    assert!(s.synced_with(&task).unwrap().is_some());
    let fresh = s.create_task(Some(&w.id), &draft("こで")).unwrap();
    assert!(s.synced_with(&fresh).unwrap().as_deref() == Some(label));
    assert!(s.synced_with(&local).unwrap().is_none());
    let inbox = s.create_task(None, &draft("メモ")).unwrap();
    assert!(s.synced_with(&inbox).unwrap().is_none());
}

#[test]
fn tasks_of_read_only_calendars_are_read_only() {
    let (mut s, account, _, w) = setup();
    let found = [
        Found {
            href: CAL.into(),
            name: "れは".into(),
            read_only: false,
        },
        Found {
            href: "/dav/k3vq8wzn/".into(),
            name: "猫で".into(),
            read_only: true,
        },
    ];
    s.refresh_caldav_calendars(&account.id, &[ME.to_owned()], &found)
        .unwrap();
    let locked = s
        .caldav_calendars(&account.id)
        .unwrap()
        .into_iter()
        .find(|c| c.read_only)
        .unwrap();
    let shut = s.create_workspace(None, "猫で").unwrap();
    s.link_caldav_calendar(&locked.id, Some(&shut.id)).unwrap();
    let mut server = Memory::new();
    server.edit("/dav/k3vq8wzn/r1.ics", REMOTE);
    sync(&mut s, &account, &mut server);

    let came = find(&s, &shut, "である吾輩は猫");
    let fresh = s.create_task(Some(&shut.id), &draft("名前は")).unwrap();
    let open = s.create_task(Some(&w.id), &draft("まだ無い")).unwrap();
    let inbox = s.create_task(None, &draft("吾輩は")).unwrap();
    let ids = s.read_only_task_ids().unwrap();
    assert!(ids.contains(&came.id));
    assert!(ids.contains(&fresh.id));
    assert!(!ids.contains(&open.id));
    assert!(!ids.contains(&inbox.id));
    assert_eq!(ids.len(), 2);
}

#[test]
fn chosen_calendars_get_workspaces_under_one_named_after_the_account() {
    let mut s = Store::open_in_memory().unwrap();
    let found = ["w6hq2n", "m9sk4c"].map(|name| Found {
        href: format!("/{name}/"),
        name: name.into(),
        read_only: false,
    });
    let url = "https://dav.ij8nrifm.example/dav/";
    let account = s
        .add_caldav_account(url, "me", "b3xv7t", &[], &found)
        .unwrap();
    let hrefs = vec![found[1].href.clone()];
    assert_eq!(s.place_caldav_calendars(&account, &hrefs).unwrap(), 1);
    let names = |s: &Store| {
        let workspaces = s.workspaces().unwrap();
        let mut paths: Vec<String> = crate::view::workspace_paths(&workspaces)
            .into_values()
            .collect();
        paths.sort();
        paths
    };
    assert_eq!(names(&s), ["b3xv7t", "b3xv7t / m9sk4c"]);

    let calendars = s.caldav_calendars(&account.id).unwrap();
    let place = |s: &Store, name: &str| {
        let calendars = s.caldav_calendars(&account.id).unwrap();
        calendars
            .into_iter()
            .find(|c| c.name == name)
            .unwrap()
            .workspace_id
    };
    let own = |name: &str| calendars.iter().find(|c| c.name == name).unwrap();
    s.link_caldav_to_own(&account, own("w6hq2n"), false)
        .unwrap();
    assert_eq!(names(&s), ["b3xv7t", "b3xv7t / m9sk4c", "b3xv7t / w6hq2n"]);

    let before = place(&s, "m9sk4c");
    s.link_caldav_calendar(&own("m9sk4c").id, None).unwrap();
    s.link_caldav_to_own(&account, own("m9sk4c"), true).unwrap();
    assert_eq!(place(&s, "m9sk4c"), before);
    s.link_caldav_to_own(&account, own("m9sk4c"), false)
        .unwrap();
    assert_ne!(place(&s, "m9sk4c"), before);
    assert_eq!(names(&s).len(), 4);
}

#[test]
fn a_nameless_person_is_known_in_both_languages() {
    let uri = "urn:uuid:q7xk2mvp";
    for lang in [Lang::Ja, Lang::En] {
        let name = within(lang, || name_from_uri(uri));
        assert!(is_name_from_uri(&name, uri));
    }
    assert!(!is_name_from_uri("吾輩は猫", uri));
}
