#![allow(clippy::cloned_ref_to_slice_refs)]

use std::io::{Cursor, Write};

use malakt_core::archive::{self, FORMAT, FORMAT_VERSION};
use malakt_core::schedule::SchedulePatch;
use malakt_core::skills::SkillPatch;
use malakt_core::{lock, Error, Status, Store, TaskDraft, TaskFilter};

fn draft(title: &str) -> TaskDraft {
    TaskDraft::titled(title)
}

#[test]
fn plan_work_and_move_to_another_device() {
    let mut a = Store::open_in_memory().unwrap();
    let event = a.create_workspace(None, "族であったそ").unwrap();
    let venue = a.create_workspace(Some(&event.id), "会場").unwrap();
    let print = a.create_workspace(Some(&event.id), "と見当").unwrap();
    let me = a.create_person("自分", true).unwrap();
    let guest = a.create_person("ニャーニzcqb7stwさん", false).unwrap();

    let mut d = draft("んと見当がつかぬ");
    d.assignee_ids = vec![me.id.clone(), guest.id.clone()];
    d.due = Some("2026-12-20".into());
    d.priority = 1;
    d.urls = vec![
        "https://ij8nrifm.example/rental?id=1,2".into(),
        "github.com/v45vilpg/event/issues/3".into(),
    ];
    d.estimate = malakt_core::estimate::parse("1日3時間");
    let desk = a.create_task(Some(&venue.id), &d).unwrap();
    let created_first = malakt_core::timing::Basis::new(
        malakt_core::timing::StartBasis::Created,
        malakt_core::timing::EndBasis::Completed,
    );
    a.set_workspace_time_basis(&venue.id, Some(created_first))
        .unwrap();
    let flyer = a
        .create_task(Some(&print.id), &draft("煮て食うとい"))
        .unwrap();
    a.set_task_status(&desk.id, Status::InProcess).unwrap();
    a.add_comment(&desk.id, Some(&me.id), "た感じがあったばか")
        .unwrap();
    let pin = a
        .add_comment(&desk.id, Some(&guest.id), "載せら: フワした")
        .unwrap();
    a.set_comment_pinned(&pin.id, true).unwrap();
    a.set_task_status(&flyer.id, Status::Completed).unwrap();
    let weekly = malakt_core::repeat::Rule::weekly("2026-12-20");
    a.set_repeat(&desk.id, Some(&weekly), "2026-11-27 12:00")
        .unwrap();
    a.set_repeat_ai(&desk.id, "である名前はまだ無いど", "2026-11-27 12:00")
        .unwrap();
    let report_rule = malakt_core::repeat::Rule {
        time: Some("09:00".into()),
        ..malakt_core::repeat::Rule::weekly("2026-11-30")
    };
    let report = a
        .create_schedule(
            Some(&venue.id),
            "いた事だけは記",
            Some(&report_rule),
            "2026-11-27 12:00",
        )
        .unwrap();
    let report = a
        .update_schedule(
            &report.id,
            &SchedulePatch {
                ai: Some("のを見たしかもあとで聞く".into()),
                assignee_ids: Some(vec![guest.id.clone()]),
                due_days: Some(Some(1)),
                due_time: Some(Some("17:00".into())),
                ..SchedulePatch::default()
            },
            "2026-11-27 12:00",
        )
        .unwrap();
    let global = a
        .create_ai_skill(None, "もあとで聞", "た時ばかりは")
        .unwrap();
    let local = a
        .create_ai_skill(Some(&venue.id), "", "な種族であった")
        .unwrap();
    a.update_ai_skill(
        &local.id,
        &SkillPatch {
            enabled: Some(false),
            ..SkillPatch::default()
        },
    )
    .unwrap();

    let open = a
        .tasks(
            &event.id,
            &TaskFilter {
                include_descendants: true,
                open_only: true,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].id, desk.id);

    let mut zip = Cursor::new(Vec::new());
    let manifest = archive::export(&a, &mut zip).unwrap();
    assert_eq!(manifest.format, FORMAT);
    assert_eq!(manifest.counts.workspaces, 3);
    assert_eq!(manifest.counts.tasks, 2);
    assert_eq!(manifest.counts.people, 2);
    assert_eq!(manifest.counts.comments, 2);

    let mut b = Store::open_in_memory().unwrap();
    zip.set_position(0);
    let imported = archive::import(&mut b, &mut zip).unwrap();
    assert_eq!(imported, manifest);

    assert_eq!(b.workspaces().unwrap(), a.workspaces().unwrap());
    assert_eq!(b.people().unwrap(), a.people().unwrap());
    assert_eq!(b.task(&desk.id).unwrap(), a.task(&desk.id).unwrap());
    assert_eq!(
        b.task(&desk.id).unwrap().urls,
        [
            "https://ij8nrifm.example/rental?id=1,2",
            "https://github.com/v45vilpg/event/issues/3"
        ]
    );
    assert_eq!(b.task(&flyer.id).unwrap(), a.task(&flyer.id).unwrap());
    let moved = b.task(&desk.id).unwrap();
    assert_eq!(
        moved.estimate.map(|e| e.label()).as_deref(),
        Some("1日3時間")
    );
    assert!(moved.started_at.is_some() && moved.assigned_at.is_some());
    assert_eq!(
        b.workspace(&venue.id).unwrap().time_basis,
        Some(created_first)
    );
    assert_eq!(b.comments(&desk.id).unwrap(), a.comments(&desk.id).unwrap());
    assert_eq!(b.changes(&desk.id).unwrap(), a.changes(&desk.id).unwrap());
    assert_eq!(b.workspace_path(&venue.id).unwrap().len(), 2);
    assert_eq!(b.ai_skills(None).unwrap(), a.ai_skills(None).unwrap());
    assert_eq!(b.ai_skills(None).unwrap().last(), Some(&global));
    assert_eq!(
        b.ai_skills(Some(&venue.id)).unwrap(),
        a.ai_skills(Some(&venue.id)).unwrap()
    );
    assert!(!b.ai_skill(&local.id).unwrap().enabled);
    let repeat = b.repeat(&desk.id).unwrap().unwrap();
    assert_eq!(Some(repeat.clone()), a.repeat(&desk.id).unwrap());
    assert_eq!(repeat.rule.label(), "毎週 日");
    assert_eq!(repeat.ai, "である名前はまだ無いど");
    assert_eq!(repeat.next_at, "2026-12-20 00:00");
    assert_eq!(b.sweep_repeats(&repeat.next_at).unwrap(), [desk.id.clone()]);
    let made = b.sweep_repeats("2026-12-27 00:00").unwrap();
    assert_eq!(made.len(), 1);
    assert_eq!(b.task(&made[0]).unwrap().due.as_deref(), Some("2026-12-27"));
    assert_eq!(b.schedules(Some(&venue.id)).unwrap(), vec![report.clone()]);
    let made = b.sweep_schedules(&report.next_at).unwrap();
    assert_eq!(made.len(), 1);
    let task = b.task(&made[0]).unwrap();
    assert_eq!(task.title, "いた事だけは記");
    assert_eq!(task.assignee_ids, vec![guest.id.clone()]);
    assert_eq!(task.due.as_deref(), Some("2026-12-01 17:00"));
}

#[test]
fn import_merges_by_id() {
    let mut a = Store::open_in_memory().unwrap();
    let ws = a.create_workspace(None, "れは").unwrap();
    let me_a = a.create_person("A の自分", true).unwrap();
    let task = a.create_task(Some(&ws.id), &draft("最初の名前")).unwrap();

    let mut first = Cursor::new(Vec::new());
    archive::export(&a, &mut first).unwrap();

    let mut b = Store::open_in_memory().unwrap();
    let me_b = b.create_person("B の自分", true).unwrap();
    let own_ws = b.create_workspace(None, "B だけ").unwrap();
    let own_task = b
        .create_task(Some(&own_ws.id), &draft("B のタスク"))
        .unwrap();
    first.set_position(0);
    archive::import(&mut b, &mut first).unwrap();

    let people = b.people().unwrap();
    assert_eq!(people.iter().filter(|p| p.is_self).count(), 1);
    assert!(people.iter().any(|p| p.id == me_b.id && p.is_self));
    assert!(people.iter().any(|p| p.id == me_a.id && !p.is_self));

    let mut d = TaskDraft::from(&task);
    d.title = "前はまだ無".into();
    d.assignee_ids = vec![me_a.id.clone()];
    a.update_task(&task.id, &d).unwrap();
    let extra = a.create_task(Some(&ws.id), &draft("追加")).unwrap();
    let mut second = Cursor::new(Vec::new());
    archive::export(&a, &mut second).unwrap();
    second.set_position(0);
    archive::import(&mut b, &mut second).unwrap();

    assert_eq!(b.task(&task.id).unwrap().title, "前はまだ無");
    assert_eq!(b.task(&task.id).unwrap().assignee_ids, [me_a.id.clone()]);
    assert!(b.task(&extra.id).is_ok());
    assert_eq!(b.task(&own_task.id).unwrap().title, "B のタスク");
    assert_eq!(b.tasks(&ws.id, &TaskFilter::default()).unwrap().len(), 2);
    assert_eq!(b.people().unwrap().iter().filter(|p| p.is_self).count(), 1);

    second.set_position(0);
    archive::import(&mut b, &mut second).unwrap();
    assert_eq!(b.tasks(&ws.id, &TaskFilter::default()).unwrap().len(), 2);
    assert_eq!(
        b.changes(&task.id).unwrap().len(),
        a.changes(&task.id).unwrap().len()
    );
}

fn zip_with(files: &[(&str, &[u8])]) -> Cursor<Vec<u8>> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    for (name, bytes) in files {
        zip.start_file(*name, options).unwrap();
        zip.write_all(bytes).unwrap();
    }
    let mut out = zip.finish().unwrap();
    out.set_position(0);
    out
}

fn manifest_json(format: &str, version: u32) -> Vec<u8> {
    format!(
        r#"{{"format":"{format}","format_version":{version},"app_version":"0.0.0","exported_at":0,
            "counts":{{"workspaces":0,"people":0,"tasks":0,"comments":0,"changes":0}}}}"#
    )
    .into_bytes()
}

const WS: &str = "01aaaaaaaaaaaaaaaaaaaaaaaa";

#[test]
fn import_accepts_other_os_text() {
    let mut manifest = vec![0xEF, 0xBB, 0xBF];
    manifest.extend(manifest_json(FORMAT, FORMAT_VERSION));
    let workspaces = format!(
        "\u{feff}[{{\"id\":\"{WS}\",\"parent_id\":null,\"name\":\" か\u{3099}る吾輩 \",\"position\":0,\"created_at\":1,\"updated_at\":1}}]"
    );
    let tasks = format!(
        r#"[{{"id":"01bbbbbbbbbbbbbbbbbbbbbbbb","workspace_id":"{WS}","title":"か{}という","description":"1\r\n2\r3",
            "status":"in_process","priority":2,"due":"2026-12-31","assignee_ids":[],"position":0,
            "created_at":1,"updated_at":1,"completed_at":null}}]"#,
        '\u{3099}'
    );
    let mut zip = zip_with(&[
        ("manifest.json", &manifest),
        ("data/workspaces.json", workspaces.as_bytes()),
        ("data/people.json", b"[]"),
        ("data/tasks.json", tasks.as_bytes()),
        ("data/comments.json", b"[]"),
        ("data/changes.json", b"[]"),
    ]);
    let mut s = Store::open_in_memory().unwrap();
    archive::import(&mut s, &mut zip).unwrap();
    assert_eq!(s.workspace(WS).unwrap().name, "がる吾輩");
    let t = s.task("01bbbbbbbbbbbbbbbbbbbbbbbb").unwrap();
    assert_eq!(t.title, "がという");
    assert_eq!(t.description, "1\n2\n3");
    assert_eq!(t.status, Status::InProcess);
}

#[test]
fn bad_archives_are_rejected_without_changes() {
    let mut s = Store::open_in_memory().unwrap();
    let keep = s.create_workspace(None, "というも").unwrap();
    let ok_manifest = manifest_json(FORMAT, FORMAT_VERSION);
    let ws = |parent: &str, id: &str| {
        format!(
            r#"{{"id":"{id}","parent_id":{parent},"name":"x","position":0,"created_at":1,"updated_at":1}}"#
        )
    };
    let task = |extra: &str| {
        format!(
            r#"[{{"id":"01cccccccccccccccccccccccc","workspace_id":"{WS}","title":"t","description":"",
                "status":"needs_action","priority":0,"due":null,"assignee_ids":[],"position":0,
                "created_at":1,"updated_at":1,"completed_at":null{extra}}}]"#
        )
    };
    let full = |manifest: &[u8], workspaces: &str, tasks: &str| {
        zip_with(&[
            ("manifest.json", manifest),
            ("data/workspaces.json", workspaces.as_bytes()),
            ("data/people.json", b"[]"),
            ("data/tasks.json", tasks.as_bytes()),
            ("data/comments.json", b"[]"),
            ("data/changes.json", b"[]"),
        ])
    };
    let one_ws = format!("[{}]", ws("null", WS));

    assert!(matches!(
        archive::import(&mut s, Cursor::new(b"not a zip".to_vec())),
        Err(Error::Zip(_))
    ));
    assert!(matches!(
        archive::import(&mut s, full(&manifest_json("other", 1), &one_ws, "[]")),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        archive::import(&mut s, full(&manifest_json(FORMAT, FORMAT_VERSION + 1), &one_ws, "[]")),
        Err(Error::UnsupportedFormat(v)) if v == FORMAT_VERSION + 1
    ));
    assert!(matches!(
        archive::import(&mut s, zip_with(&[("manifest.json", &ok_manifest)])),
        Err(Error::Invalid(_))
    ));
    let sjis = zip_with(&[
        ("manifest.json", &ok_manifest),
        (
            "data/workspaces.json",
            &[b'[', b'"', 0x82, 0xA0, b'"', b']'],
        ),
    ]);
    assert!(matches!(
        archive::import(&mut s, sjis),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        archive::import(
            &mut s,
            full(
                &ok_manifest,
                &one_ws,
                &task("").replace("needs_action", "done")
            )
        ),
        Err(Error::Json(_))
    ));
    for bad in [
        task("").replace("\"due\":null", "\"due\":\"2026-02-30\""),
        task("").replace("\"priority\":0", "\"priority\":10"),
        task("").replace("\"title\":\"t\"", "\"title\":\" \""),
    ] {
        assert!(matches!(
            archive::import(&mut s, full(&ok_manifest, &one_ws, &bad)),
            Err(Error::Invalid(_))
        ));
    }
    assert!(matches!(
        archive::import(
            &mut s,
            full(&ok_manifest, &one_ws.replace("\"x\"", "\"\""), "[]")
        ),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        archive::import(&mut s, full(&ok_manifest, "[]", &task(""))),
        Err(Error::Invalid(_))
    ));
    let a = "01dddddddddddddddddddddddd";
    let b = "01eeeeeeeeeeeeeeeeeeeeeeee";
    let cycle = format!(
        "[{},{}]",
        ws(&format!("\"{b}\""), a),
        ws(&format!("\"{a}\""), b)
    );
    assert!(matches!(
        archive::import(&mut s, full(&ok_manifest, &cycle, "[]")),
        Err(Error::Cycle)
    ));

    let all = s.workspaces().unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0], keep);

    let child_first = format!("[{},{}]", ws(&format!("\"{b}\""), a), ws("null", b));
    archive::import(&mut s, full(&ok_manifest, &child_first, "[]")).unwrap();
    assert_eq!(s.workspace(a).unwrap().parent_id.as_deref(), Some(b));
}

#[test]
fn archive_layout_is_portable() {
    let mut s = Store::open_in_memory().unwrap();
    let w = s.create_workspace(None, "憶して/の\\名前:CON").unwrap();
    s.create_task(Some(&w.id), &draft("改行\r\nャー")).unwrap();
    let mut buf = Cursor::new(Vec::new());
    archive::export(&s, &mut buf).unwrap();
    buf.set_position(0);
    let mut zip = zip::ZipArchive::new(buf).unwrap();
    let mut names: Vec<String> = zip.file_names().map(str::to_owned).collect();
    names.sort();
    assert_eq!(
        names,
        [
            "data/ai_bots.json",
            "data/ai_rules.json",
            "data/ai_skills.json",
            "data/artifact_files.json",
            "data/artifact_objects.json",
            "data/artifact_versions.json",
            "data/artifacts.json",
            "data/attachments.json",
            "data/catch_rules.json",
            "data/changes.json",
            "data/comments.json",
            "data/import_origins.json",
            "data/people.json",
            "data/repeats.json",
            "data/routines.json",
            "data/schedule_files.json",
            "data/schedules.json",
            "data/task_alerts.json",
            "data/task_defaults.json",
            "data/tasks.json",
            "data/work_logs.json",
            "data/workspaces.json",
            "manifest.json"
        ]
    );
    for name in names {
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut zip.by_name(&name).unwrap(), &mut bytes).unwrap();
        let text = String::from_utf8(bytes).unwrap();
        assert!(!text.starts_with('\u{feff}'), "{name} に BOM がある");
        assert!(!text.contains('\r'), "{name} に CR がある");
        assert!(!text.contains("\\r"), "{name} に CR がある");
    }
}

#[test]
fn export_and_import_through_files() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("書き出し 2026.zip");
    let mut a = Store::open_in_memory().unwrap();
    let w = a.create_workspace(None, "W").unwrap();
    archive::export_to_path(&a, &out).unwrap();
    assert!(out.exists());
    assert_eq!(
        std::fs::read_dir(dir.path())
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .ends_with(".part")
            })
            .count(),
        0
    );

    let mut b = Store::open_in_memory().unwrap();
    archive::import_from_path(&mut b, &out).unwrap();
    assert_eq!(b.workspace(&w.id).unwrap().name, "W");

    let missing = dir.path().join("no-such-dir").join("x.zip");
    assert!(matches!(
        archive::export_to_path(&a, &missing),
        Err(Error::Io(_))
    ));
    assert!(matches!(
        archive::import_from_path(&mut b, &missing),
        Err(Error::Io(_))
    ));
}

#[test]
fn lock_survives_restart() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("locked.sqlite3");
    {
        let mut s = Store::open(&db).unwrap();
        lock::enable(&mut s).unwrap();
    }
    {
        let mut s = Store::open(&db).unwrap();
        assert!(lock::is_enabled(&s).unwrap());
        lock::disable(&mut s).unwrap();
    }
    let s = Store::open(&db).unwrap();
    assert!(!lock::is_enabled(&s).unwrap());
}

#[test]
fn delete_nested_workspace_keeps_shared_task_and_undo_restores() {
    let mut s = Store::open_in_memory().unwrap();
    let top = s.create_workspace(None, "くと").unwrap();
    let mid = s.create_workspace(Some(&top.id), "掌に").unwrap();
    let leaf = s.create_workspace(Some(&mid.id), "4月").unwrap();
    let other = s.create_workspace(Some(&top.id), "の書").unwrap();
    let shared = s.create_task(Some(&leaf.id), &draft("れたかとん")).unwrap();
    let only_leaf = s.create_task(Some(&leaf.id), &draft("した感じが")).unwrap();
    s.link_task(&shared.id, &other.id).unwrap();
    let shared_before = s.task(&shared.id).unwrap();
    let workspaces_before = s.workspaces().unwrap();

    s.undo_mark().unwrap();
    s.delete_workspace(&mid.id).unwrap();
    s.undo_mark().unwrap();

    assert!(s.workspace(&mid.id).is_err());
    assert!(s.workspace(&leaf.id).is_err());
    assert!(s.task(&only_leaf.id).is_err());
    let shared_after = s.task(&shared.id).unwrap();
    assert_eq!(
        shared_after.workspace_id.as_deref(),
        Some(other.id.as_str())
    );
    assert!(shared_after.linked_workspace_ids.is_empty());
    let with_children = TaskFilter {
        include_descendants: true,
        ..Default::default()
    };
    assert_eq!(s.tasks(&top.id, &with_children).unwrap().len(), 1);

    assert!(s.undo().unwrap());
    assert_eq!(s.workspaces().unwrap(), workspaces_before);
    assert_eq!(s.task(&shared.id).unwrap(), shared_before);
    assert!(s.task(&only_leaf.id).is_ok());
    assert_eq!(s.tasks(&leaf.id, &TaskFilter::default()).unwrap().len(), 2);
}

#[test]
fn moving_workspace_into_its_own_subtree_is_refused_without_change() {
    let mut s = Store::open_in_memory().unwrap();
    let a = s.create_workspace(None, "A").unwrap();
    let b = s.create_workspace(Some(&a.id), "B").unwrap();
    let c = s.create_workspace(Some(&b.id), "C").unwrap();
    let d = s.create_workspace(Some(&c.id), "D").unwrap();
    let side = s.create_workspace(None, "横").unwrap();
    let before = s.workspaces().unwrap();

    assert!(matches!(
        s.move_workspace(&a.id, Some(&d.id)),
        Err(Error::Cycle)
    ));
    assert!(matches!(
        s.move_workspace(&a.id, Some(&a.id)),
        Err(Error::Cycle)
    ));
    assert!(matches!(
        s.place_workspace(&b.id, Some(&d.id), 0),
        Err(Error::Cycle)
    ));
    assert!(matches!(
        s.place_workspace(&a.id, Some(&c.id), 0),
        Err(Error::Cycle)
    ));
    assert_eq!(s.workspaces().unwrap(), before);

    s.move_workspace(&c.id, Some(&side.id)).unwrap();
    let path: Vec<String> = s
        .workspace_path(&d.id)
        .unwrap()
        .into_iter()
        .map(|w| w.name)
        .collect();
    assert_eq!(path, ["横", "C", "D"]);
    s.move_workspace(&c.id, None).unwrap();
    assert_eq!(s.workspace(&c.id).unwrap().parent_id, None);
    assert_eq!(
        s.workspace(&d.id).unwrap().parent_id.as_deref(),
        Some(c.id.as_str())
    );
}

#[test]
fn bulk_change_on_filtered_list_touches_only_shown_tasks_and_undoes_once() {
    let mut s = Store::open_in_memory().unwrap();
    let ws = s.create_workspace(None, "当日").unwrap();
    let guest = s.create_person("zcqb7stw", false).unwrap();
    let mut assigned = draft("当がつかぬ A");
    assigned.assignee_ids = vec![guest.id.clone()];
    let a1 = s.create_task(Some(&ws.id), &assigned).unwrap();
    let a2 = s.create_task(Some(&ws.id), &draft("当がつかぬ B")).unwrap();
    let other = s.create_task(Some(&ws.id), &draft("会場の掃除")).unwrap();
    let finished = s.create_task(Some(&ws.id), &draft("かったただ")).unwrap();
    s.set_task_status(&finished.id, Status::Completed).unwrap();
    let before: Vec<_> = [&a1, &a2, &other, &finished]
        .iter()
        .map(|t| s.task(&t.id).unwrap())
        .collect();

    let filter = TaskFilter {
        query: Some("当が".into()),
        open_only: true,
        ..Default::default()
    };
    let shown: Vec<String> = s
        .tasks(&ws.id, &filter)
        .unwrap()
        .into_iter()
        .map(|t| t.id)
        .collect();
    assert_eq!(shown.len(), 2);

    s.undo_mark().unwrap();
    let changed = malakt_core::bulk::BulkOp::Priority(3);
    assert_eq!(s.bulk_apply(&shown, &changed).unwrap(), 2);
    s.undo_mark().unwrap();

    assert_eq!(s.task(&a1.id).unwrap().priority, 3);
    assert_eq!(s.task(&a2.id).unwrap().priority, 3);
    assert_eq!(s.task(&other.id).unwrap(), before[2]);
    assert_eq!(s.task(&finished.id).unwrap(), before[3]);

    assert!(s.undo().unwrap());
    assert_eq!(s.task(&a1.id).unwrap(), before[0]);
    assert_eq!(s.task(&a2.id).unwrap(), before[1]);
    assert_eq!(s.task(&other.id).unwrap(), before[2]);
}

#[test]
fn subtasks_keep_their_order_after_an_archive_round_trip() {
    let mut a = Store::open_in_memory().unwrap();
    let ws = a.create_workspace(None, "吾輩は猫").unwrap();
    let parent = a
        .create_task(Some(&ws.id), &draft("名前はまだ無い"))
        .unwrap();
    let mut first_draft = draft("q7xk2mvp");
    first_draft.parent_id = Some(parent.id.clone());
    let first = a.create_task(Some(&ws.id), &first_draft).unwrap();
    let mut second_draft = draft("である");
    second_draft.parent_id = Some(parent.id.clone());
    let second = a.create_task(Some(&ws.id), &second_draft).unwrap();
    a.set_task_order(&[second.id.clone(), first.id.clone()])
        .unwrap();
    let order_before: Vec<String> = a
        .subtasks(&parent.id)
        .unwrap()
        .into_iter()
        .map(|t| t.id)
        .collect();
    assert_eq!(order_before, [second.id.clone(), first.id.clone()]);

    let mut zip = Cursor::new(Vec::new());
    archive::export(&a, &mut zip).unwrap();
    let mut b = Store::open_in_memory().unwrap();
    zip.set_position(0);
    archive::import(&mut b, &mut zip).unwrap();

    let order_after: Vec<String> = b
        .subtasks(&parent.id)
        .unwrap()
        .into_iter()
        .map(|t| t.id)
        .collect();
    assert_eq!(order_after, order_before);
    assert_eq!(b.task(&parent.id).unwrap(), a.task(&parent.id).unwrap());
    assert_eq!(b.task(&first.id).unwrap(), a.task(&first.id).unwrap());
    assert_eq!(b.task(&second.id).unwrap(), a.task(&second.id).unwrap());
}

#[test]
fn labels_stay_in_their_workspace_and_come_back_from_an_archive() {
    let mut a = Store::open_in_memory().unwrap();
    let home = a.create_workspace(None, "猫である").unwrap();
    let away = a.create_workspace(None, "名前はまだ無い").unwrap();
    let mut here = draft("wz5r8kte");
    here.categories = vec!["b7kq2zt".into(), "a3nw9ph".into()];
    let here = a.create_task(Some(&home.id), &here).unwrap();
    let mut elsewhere = draft("どこで生れたか");
    elsewhere.categories = vec!["zq4lw8rd".into()];
    a.create_task(Some(&away.id), &elsewhere).unwrap();

    assert_eq!(a.categories(&home.id).unwrap(), ["a3nw9ph", "b7kq2zt"]);
    assert_eq!(a.categories(&away.id).unwrap(), ["zq4lw8rd"]);
    let found: Vec<String> = a
        .tasks(
            &home.id,
            &TaskFilter {
                query: Some("b7kq2zt".into()),
                ..Default::default()
            },
        )
        .unwrap()
        .into_iter()
        .map(|t| t.id)
        .collect();
    assert_eq!(found, [here.id.clone()]);

    let mut zip = Cursor::new(Vec::new());
    archive::export(&a, &mut zip).unwrap();
    let mut b = Store::open_in_memory().unwrap();
    zip.set_position(0);
    archive::import(&mut b, &mut zip).unwrap();

    assert_eq!(
        b.categories(&home.id).unwrap(),
        a.categories(&home.id).unwrap()
    );
    assert_eq!(b.categories(&away.id).unwrap(), ["zq4lw8rd"]);
    assert_eq!(b.task(&here.id).unwrap().categories, ["a3nw9ph", "b7kq2zt"]);
}

#[test]
fn a_task_moved_to_another_workspace_goes_last_and_undo_brings_it_back() {
    let mut s = Store::open_in_memory().unwrap();
    let from = s.create_workspace(None, "吾輩は猫である").unwrap();
    let to = s.create_workspace(None, "名前はまだ無い").unwrap();
    let mover = s
        .create_task(Some(&from.id), &draft("とんと見当がつかぬ"))
        .unwrap();
    let stay = s
        .create_task(Some(&from.id), &draft("薄暗いじめじめした所"))
        .unwrap();
    s.create_task(Some(&to.id), &draft("ニャーニャー泣いていた"))
        .unwrap();
    let before = s.task(&mover.id).unwrap();

    s.undo_mark().unwrap();
    s.move_task(&mover.id, Some(&to.id)).unwrap();
    assert_eq!(
        s.task(&mover.id).unwrap().workspace_id.as_deref(),
        Some(to.id.as_str())
    );
    let titles: Vec<String> = s
        .tasks(&to.id, &TaskFilter::default())
        .unwrap()
        .into_iter()
        .map(|t| t.title)
        .collect();
    assert_eq!(titles, ["ニャーニャー泣いていた", "とんと見当がつかぬ"]);
    let left: Vec<String> = s
        .tasks(&from.id, &TaskFilter::default())
        .unwrap()
        .into_iter()
        .map(|t| t.id)
        .collect();
    assert_eq!(left, [stay.id.clone()]);

    assert!(s.undo().unwrap());
    assert_eq!(s.task(&mover.id).unwrap(), before);
    assert_eq!(s.tasks(&from.id, &TaskFilter::default()).unwrap().len(), 2);
    assert_eq!(s.tasks(&to.id, &TaskFilter::default()).unwrap().len(), 1);
}

#[test]
fn a_pr_link_in_the_url_field_times_the_task_from_opened_to_merged_and_survives_a_round_trip() {
    use malakt_core::timing::{span, Basis, EndBasis, PrTimes, StartBasis};

    let pr_url = "https://github.com/k3wd9xqa/q7xk2mvp/pull/42";
    let hour: i64 = 3_600_000;
    let opened: i64 = 1_800_000_000_000;
    let mut a = Store::open_in_memory().unwrap();
    let event = a.create_workspace(None, "族であったそ").unwrap();
    let me = a.create_person("自分", true).unwrap();
    let mut d = draft("んと見当がつかぬ");
    d.assignee_ids = vec![me.id.clone()];
    d.urls = vec![pr_url.into()];
    d.time_basis = Some(Basis::new(StartBasis::PrOpened, EndBasis::PrMerged));
    let task = a.create_task(Some(&event.id), &d).unwrap();
    let pr = PrTimes {
        url: pr_url.into(),
        opened,
        reviewed: Some(opened + hour),
        merged: Some(opened + 2 * hour),
        checked: opened + 2 * hour,
    };
    a.set_task_pr(&task.id, Some(&pr)).unwrap();
    a.set_task_status(&task.id, Status::Completed).unwrap();

    let now = opened + 3 * hour;
    let basis_in = |s: &Store, t: &malakt_core::Task| {
        malakt_core::timing::basis_of(t, &s.workspaces().unwrap(), Basis::STANDARD)
    };
    let mine = a.task(&task.id).unwrap();
    let before = span(&mine, basis_in(&a, &mine), Some(&me.id), now).unwrap();
    assert_eq!(before.start, opened);
    assert_eq!(before.end, opened + 2 * hour);
    assert!(!before.running);
    assert_eq!(before.from, StartBasis::PrOpened);
    assert_eq!(before.to, EndBasis::PrMerged);

    let mut zip = Cursor::new(Vec::new());
    archive::export(&a, &mut zip).unwrap();
    let mut b = Store::open_in_memory().unwrap();
    zip.set_position(0);
    archive::import(&mut b, &mut zip).unwrap();
    let moved = b.task(&task.id).unwrap();
    assert_eq!(moved.pr, Some(pr.clone()));
    assert_eq!(moved.urls, [pr_url]);
    assert_eq!(
        span(&moved, basis_in(&b, &moved), Some(&me.id), now),
        Some(before)
    );

    let mut edited = draft("んと見当がつかぬ");
    edited.assignee_ids = vec![me.id.clone()];
    edited.status = Status::Completed;
    edited.time_basis = moved.time_basis;
    b.update_task(&task.id, &edited).unwrap();
    let unlinked = b.task(&task.id).unwrap();
    assert!(unlinked.urls.is_empty());
    let fallback = span(&unlinked, basis_in(&b, &unlinked), Some(&me.id), now).unwrap();
    assert_eq!(fallback.start, unlinked.assigned_at.unwrap());
    assert_eq!(fallback.end, unlinked.completed_at.unwrap());
    assert_eq!(fallback.from, StartBasis::Assigned);
    assert_eq!(fallback.to, EndBasis::Completed);
}

#[test]
fn an_artifact_keeps_its_versions_through_a_restore_and_a_round_trip() {
    use malakt_core::artifact::{Kind, Patch};

    let mut a = Store::open_in_memory().unwrap();
    let event = a.create_workspace(None, "族であったそ").unwrap();
    let task = a
        .create_task(Some(&event.id), &draft("んと見当がつかぬ"))
        .unwrap();
    let made = a
        .create_artifact(
            Some(&task.id),
            "煮て食うとい",
            Kind::Markdown,
            "吾輩は猫である。\n",
        )
        .unwrap();
    a.update_artifact(
        &made.id,
        &Patch {
            body: Some("吾輩は猫である。\n名前はまだ無い。\n".into()),
            ..Default::default()
        },
    )
    .unwrap();
    a.update_artifact(
        &made.id,
        &Patch {
            title: Some("どこで生れたか".into()),
            files: vec![("data.txt".into(), b"zcqb7stw".to_vec())],
            ..Default::default()
        },
    )
    .unwrap();

    let restored = a.restore_artifact(&made.id, 2).unwrap();
    assert_eq!(restored.title, "煮て食うとい");
    assert_eq!(restored.body, "吾輩は猫である。\n名前はまだ無い。\n");
    assert!(a.artifact_files(&made.id).unwrap().is_empty());

    let versions = a.artifact_versions(&made.id).unwrap();
    assert_eq!(
        versions.iter().map(|v| v.n).collect::<Vec<_>>(),
        [4, 3, 2, 1]
    );
    assert_eq!(versions[0].restored, Some(2));
    let history = a.artifact_history(&made.id).unwrap();
    assert_eq!(history.len(), 4);
    assert!(history[0].latest);
    assert_eq!(history[0].restored, Some(2));
    assert_eq!(
        a.artifact_version(&made.id, 1).unwrap().0.body,
        "吾輩は猫である。\n"
    );
    let (third, files) = a.artifact_version(&made.id, 3).unwrap();
    assert_eq!(third.title, "どこで生れたか");
    assert_eq!(files, [("data.txt".to_owned(), b"zcqb7stw".to_vec())]);

    let mut zip = Cursor::new(Vec::new());
    archive::export(&a, &mut zip).unwrap();
    let mut b = Store::open_in_memory().unwrap();
    zip.set_position(0);
    archive::import(&mut b, &mut zip).unwrap();
    assert_eq!(b.artifact(&made.id).unwrap(), a.artifact(&made.id).unwrap());
    assert_eq!(b.artifact_versions(&made.id).unwrap(), versions);
    assert_eq!(b.artifact_history(&made.id).unwrap(), history);
    assert_eq!(b.artifact_version(&made.id, 3).unwrap(), (third, files));
    assert_eq!(b.task_artifacts(&task.id).unwrap().len(), 1);

    b.update_artifact(
        &made.id,
        &Patch {
            body: Some("名前はまだ無い。\n".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        b.artifact_versions(&made.id)
            .unwrap()
            .iter()
            .map(|v| v.n)
            .collect::<Vec<_>>(),
        [5, 4, 3, 2, 1]
    );
}

#[test]
fn a_person_in_two_workspaces_keeps_both_after_a_round_trip_and_leaving_one_keeps_the_other() {
    let mut a = Store::open_in_memory().unwrap();
    let venue = a.create_workspace(None, "と見当").unwrap();
    let print = a.create_workspace(None, "煮て食うとい").unwrap();
    let guest = a.create_local_person("q4vn8zlr", &venue.id).unwrap();
    a.share_person(&guest.id, &print.id).unwrap();
    let mut d = draft("んと見当がつかぬ");
    d.assignee_ids = vec![guest.id.clone()];
    let at_venue = a.create_task(Some(&venue.id), &d).unwrap();
    let at_print = a.create_task(Some(&print.id), &d).unwrap();

    let both = [venue.id.clone(), print.id.clone()];
    let found = |s: &Store| {
        s.people()
            .unwrap()
            .into_iter()
            .find(|p| p.id == guest.id)
            .unwrap()
    };
    assert_eq!(found(&a).workspace_ids, both);

    let mut zip = Cursor::new(Vec::new());
    archive::export(&a, &mut zip).unwrap();
    let mut b = Store::open_in_memory().unwrap();
    zip.set_position(0);
    archive::import(&mut b, &mut zip).unwrap();
    assert_eq!(b.people().unwrap(), a.people().unwrap());
    assert_eq!(found(&b).workspace_ids, both);
    assert_eq!(
        b.task(&at_venue.id).unwrap().assignee_ids,
        [guest.id.clone()]
    );
    assert_eq!(
        b.task(&at_print.id).unwrap().assignee_ids,
        [guest.id.clone()]
    );

    b.set_person_workspaces(&guest.id, std::slice::from_ref(&venue.id))
        .unwrap();
    assert_eq!(found(&b).workspace_ids, [venue.id.clone()]);
    assert_eq!(
        b.task(&at_venue.id).unwrap().assignee_ids,
        [guest.id.clone()]
    );
}

#[test]
fn a_repeating_task_keeps_the_comments_of_its_round_and_the_next_round_starts_without_them() {
    let mut s = Store::open_in_memory().unwrap();
    let ws = s.create_workspace(None, "名前はまだ無い").unwrap();
    let me = s.create_person("自分", true).unwrap();
    let mut first = draft("とんと見当がつかぬ");
    first.due = Some("2026-12-20".into());
    let round = s.create_task(Some(&ws.id), &first).unwrap();
    s.add_comment(&round.id, Some(&me.id), "薄暗いじめじめした所")
        .unwrap();
    let weekly = malakt_core::repeat::Rule::weekly("2026-12-20");
    s.set_repeat(&round.id, Some(&weekly), "2026-11-27 12:00")
        .unwrap();

    let made = s.sweep_repeats("2026-12-27 00:00").unwrap();
    assert_eq!(made.len(), 1);
    assert_eq!(s.task(&made[0]).unwrap().due.as_deref(), Some("2026-12-27"));
    assert_eq!(s.comments(&round.id).unwrap().len(), 1);
    assert!(s.comments(&made[0]).unwrap().is_empty());
}

#[test]
fn work_time_stays_with_its_task_through_a_move_a_delete_undo_and_an_archive() {
    use malakt_core::pomodoro::Op;
    let mut s = Store::open_in_memory().unwrap();
    let home = s.create_workspace(None, "吾輩は猫である").unwrap();
    let away = s.create_workspace(None, "名前はまだ無い").unwrap();
    let first = s
        .create_task(Some(&home.id), &draft("どこで生れたか"))
        .unwrap();
    let second = s
        .create_task(Some(&home.id), &draft("とんと見当がつかぬ"))
        .unwrap();
    let minute: i64 = 60_000;

    s.pomodoro(
        Op::Start {
            task: Some(Some(first.id.clone())),
        },
        0,
    )
    .unwrap();
    s.pomodoro_now(25 * minute).unwrap();
    s.pomodoro(Op::Skip, 30 * minute).unwrap();
    s.pomodoro(
        Op::Start {
            task: Some(Some(second.id.clone())),
        },
        30 * minute,
    )
    .unwrap();
    s.pomodoro(Op::Stop, 33 * minute).unwrap();

    assert_eq!(s.work_total(&first.id).unwrap(), (1, 25 * 60));
    assert_eq!(s.work_total(&second.id).unwrap(), (1, 3 * 60));

    s.move_task(&first.id, Some(&away.id)).unwrap();
    assert_eq!(s.work_total(&first.id).unwrap(), (1, 25 * 60));

    s.undo_mark().unwrap();
    s.delete_task(&first.id).unwrap();
    s.undo_mark().unwrap();
    assert_eq!(s.work_total(&first.id).unwrap(), (0, 0));
    assert!(s.undo().unwrap());
    assert_eq!(s.work_total(&first.id).unwrap(), (1, 25 * 60));

    let mut zip = Cursor::new(Vec::new());
    archive::export(&s, &mut zip).unwrap();
    let mut b = Store::open_in_memory().unwrap();
    zip.set_position(0);
    archive::import(&mut b, &mut zip).unwrap();
    assert_eq!(b.work_total(&first.id).unwrap(), (1, 25 * 60));
    assert_eq!(b.work_total(&second.id).unwrap(), (1, 3 * 60));
}

#[test]
fn due_alerts_are_read_per_task_and_postponed_tasks_alert_again_only_once_moved() {
    use chrono::TimeZone;
    use malakt_core::bulk::BulkOp;
    use malakt_core::notice::NoticeKind;
    let at = |text: &str| -> i64 {
        let t = chrono::NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M").unwrap();
        chrono::Local
            .from_local_datetime(&t)
            .earliest()
            .unwrap()
            .timestamp()
    };
    let mut s = Store::open_in_memory().unwrap();
    let me = s.create_person("自分", true).unwrap();
    let due_today = |s: &mut Store, title: &str| {
        let mut d = draft(title);
        d.due = Some("2026-12-24".into());
        d.assignee_ids = vec![me.id.clone()];
        s.create_task(None, &d).unwrap()
    };
    let done = due_today(&mut s, "どこで生れたか");
    let first = due_today(&mut s, "とんと見当がつかぬ");
    let second = due_today(&mut s, "薄暗いじめじめした所");

    assert_eq!(s.sweep_due_alerts(at("2026-12-24 09:00")).unwrap().made, 3);
    assert_eq!(s.unread_notice_count().unwrap(), 3);

    assert_eq!(s.mark_task_notices_read(&first.id).unwrap(), 1);
    assert_eq!(s.unread_notice_count().unwrap(), 2);
    assert_eq!(s.mark_task_notices_read(&done.id).unwrap(), 1);
    assert_eq!(s.mark_task_notices_read(&second.id).unwrap(), 1);
    assert_eq!(s.unread_notice_count().unwrap(), 0);

    s.set_task_status(&done.id, Status::Completed).unwrap();
    s.bulk_apply(
        &[first.id.clone(), second.id.clone()],
        &BulkOp::Due(Some("2026-12-25".into())),
    )
    .unwrap();

    assert_eq!(s.sweep_due_alerts(at("2026-12-24 18:00")).unwrap().made, 0);
    assert_eq!(s.unread_notice_count().unwrap(), 0);

    assert_eq!(s.sweep_due_alerts(at("2026-12-25 09:00")).unwrap().made, 2);
    assert_eq!(s.unread_notice_count().unwrap(), 2);
    let mut unread: Vec<String> = s
        .notices(20)
        .unwrap()
        .into_iter()
        .filter(|n| n.is_unread() && n.kind == NoticeKind::Due)
        .filter_map(|n| n.task_id)
        .collect();
    unread.sort();
    let mut expected = vec![first.id.clone(), second.id.clone()];
    expected.sort();
    assert_eq!(unread, expected);
}
