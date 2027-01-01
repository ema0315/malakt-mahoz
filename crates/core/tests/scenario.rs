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
    let me = a.create_person("n5rc8wqd", true).unwrap();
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
    let me_a = a.create_person("m4kz7xpt", true).unwrap();
    let task = a.create_task(Some(&ws.id), &draft("最初の名前")).unwrap();

    let mut first = Cursor::new(Vec::new());
    archive::export(&a, &mut first).unwrap();

    let mut b = Store::open_in_memory().unwrap();
    let me_b = b.create_person("d9vh3rqs", true).unwrap();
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
    let me = a.create_person("n5rc8wqd", true).unwrap();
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
    let me = s.create_person("q7xk2mvp", true).unwrap();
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
    let me = s.create_person("q7xk2mvp", true).unwrap();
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

#[test]
fn a_ticket_finishes_each_round_and_every_next_round_starts_with_its_subtasks_open() {
    let mut s = Store::open_in_memory().unwrap();
    let ws = s.create_workspace(None, "吾輩は猫である").unwrap();
    let me = s.create_person("q7xk2mvp", true).unwrap();
    let mut first = draft("煮て食うという話");
    first.assignee_ids = vec![me.id.clone()];
    first.due = Some("2026-12-20".into());
    let round = s.create_task(Some(&ws.id), &first).unwrap();
    let mut finished_sub = draft("薄暗いじめじめした所");
    finished_sub.parent_id = Some(round.id.clone());
    let finished_sub = s.create_task(Some(&ws.id), &finished_sub).unwrap();
    s.set_task_status(&finished_sub.id, Status::Completed)
        .unwrap();
    let mut open_sub = draft("ニャーニャー泣いていた");
    open_sub.parent_id = Some(round.id.clone());
    let open_sub = s.create_task(Some(&ws.id), &open_sub).unwrap();
    let weekly = malakt_core::repeat::Rule::weekly("2026-12-20");
    s.set_repeat(&round.id, Some(&weekly), "2026-11-27 12:00")
        .unwrap();

    let ticket = s.issue_ticket(&round.id, Some(&me.id)).unwrap();
    let report = s
        .redeem_ticket(&ticket.secret, "吾輩はここで始めて人間というものを見た")
        .unwrap();
    assert!(report.is_completion_report());
    assert_eq!(report.author_id.as_deref(), Some(me.id.as_str()));
    assert_eq!(s.task(&round.id).unwrap().status, Status::Completed);
    assert_eq!(s.comments(&round.id).unwrap(), vec![report.clone()]);
    assert_eq!(s.task(&finished_sub.id).unwrap().status, Status::Completed);
    assert_eq!(s.task(&open_sub.id).unwrap().status, Status::NeedsAction);
    assert_eq!(
        s.changes(&round.id).unwrap().last().unwrap().actor,
        malakt_core::actor::Actor::Ticket(Some(me.id.clone()))
    );
    assert_eq!(s.unread_notice_count().unwrap(), 0);
    assert_eq!(
        s.redeem_ticket(&ticket.secret, "ニャーニャー泣いていた事")
            .unwrap(),
        report
    );

    let made = s.sweep_repeats("2026-12-27 00:00").unwrap();
    assert_eq!(made.len(), 1);
    let next = s.task(&made[0]).unwrap();
    assert_eq!(next.due.as_deref(), Some("2026-12-27"));
    assert_eq!(next.status, Status::NeedsAction);
    assert_eq!(next.assignee_ids, [me.id.clone()]);
    assert!(s.comments(&next.id).unwrap().is_empty());
    let next_subs = s.subtasks(&next.id).unwrap();
    assert_eq!(next_subs.len(), 2);
    assert!(next_subs.iter().all(|t| t.status == Status::NeedsAction));
    assert_eq!(s.comments(&round.id).unwrap().len(), 1);

    let second = s.issue_ticket(&next.id, Some(&me.id)).unwrap();
    s.redeem_ticket(&second.secret, "薄暗いじめじめした所で")
        .unwrap();
    assert_eq!(s.task(&next.id).unwrap().status, Status::Completed);
    assert_eq!(s.comments(&next.id).unwrap().len(), 1);
    let later = s.sweep_repeats("2027-01-03 00:00").unwrap();
    assert_eq!(later.len(), 1);
    let third = s.task(&later[0]).unwrap();
    assert_eq!(third.due.as_deref(), Some("2027-01-03"));
    assert_eq!(third.status, Status::NeedsAction);
    assert!(s.comments(&third.id).unwrap().is_empty());
    assert_eq!(s.comments(&next.id).unwrap().len(), 1);
}

#[test]
fn two_assignees_in_different_roles_finish_separately_then_the_task_is_reopened_and_one_leaves() {
    let mut s = Store::open_in_memory().unwrap();
    let ws = s.create_workspace(None, "吾輩は猫である").unwrap();
    let me = s.create_person("q7xk2mvp", true).unwrap();
    let guest = s.create_person("q7xk2mvp", false).unwrap();
    let mut d = draft("名前はまだ無い");
    d.assignee_ids = vec![me.id.clone(), guest.id.clone()];
    let task = s.create_task(Some(&ws.id), &d).unwrap();
    s.set_assignee_roles(
        &task.id,
        &me.id,
        malakt_core::model::Roles::of(&[malakt_core::model::Role::R, malakt_core::model::Role::A]),
    )
    .unwrap();
    let task = s
        .set_assignee_roles(
            &task.id,
            &guest.id,
            malakt_core::model::Roles::of(&[
                malakt_core::model::Role::R,
                malakt_core::model::Role::C,
            ]),
        )
        .unwrap();
    assert_eq!(
        task.roles_of(&me.id),
        Some(malakt_core::model::Roles::of(&[
            malakt_core::model::Role::R,
            malakt_core::model::Role::A,
        ]))
    );
    assert_eq!(task.done_count(), (0, 2));
    s.set_task_status(&task.id, Status::InProcess).unwrap();

    let after_me = s.set_assignee_done(&task.id, &me.id, true).unwrap();
    assert_eq!(after_me.done_count(), (1, 2));
    assert_eq!(after_me.status, Status::InProcess);
    assert!(after_me.is_done_by(&me.id));
    assert!(!after_me.is_done_by(&guest.id));

    let finished = s.set_assignee_done(&task.id, &guest.id, true).unwrap();
    assert_eq!(finished.done_count(), (2, 2));
    assert_eq!(finished.status, Status::Completed);

    let reopened = s.set_task_status(&task.id, Status::InProcess).unwrap();
    assert_eq!(reopened.status, Status::InProcess);
    assert_eq!(reopened.done_count(), (0, 2));

    let mut shrunk = TaskDraft::from(&reopened);
    shrunk.assignee_ids = vec![me.id.clone()];
    let left = s.update_task(&task.id, &shrunk).unwrap();
    assert_eq!(left.assignee_ids, [me.id.clone()]);
    assert_eq!(left.roles_of(&guest.id), None);
    assert_eq!(left.done_count(), (0, 1));
    assert_eq!(left.status, Status::InProcess);

    let fields: Vec<String> = s
        .changes(&task.id)
        .unwrap()
        .iter()
        .map(|c| c.field.clone())
        .collect();
    assert_eq!(fields.iter().filter(|f| *f == "assignee_roles").count(), 2);
    assert!(fields.iter().any(|f| f == "assignee_done"));
    assert!(fields.iter().any(|f| f == "status"));
}

#[test]
fn a_daily_schedule_takes_the_workspace_defaults_and_a_bulk_change_undone_leaves_the_next_day_on_them(
) {
    use malakt_core::bulk::BulkOp;
    use malakt_core::defaults::WorkspaceSettings;
    use malakt_core::repeat::Rule;
    use malakt_core::{DueRule, TaskDefaults};

    let mut s = Store::open_in_memory().unwrap();
    let ws = s.create_workspace(None, "吾輩は猫である").unwrap();
    let guest = s.create_person("q7xk2mvp", false).unwrap();
    let opened = s.workspace_settings(&ws.id).unwrap();
    let input = WorkspaceSettings {
        date: Some("2026-12-20".into()),
        defaults: TaskDefaults {
            workspace_id: ws.id.clone(),
            assignee_ids: vec![guest.id.clone()],
            due: DueRule::Relative { days: -1 },
            priority: Some(2),
            categories: vec!["吾輩".into()],
            ..TaskDefaults::default()
        },
    };
    s.save_workspace_settings(&opened, &input).unwrap();
    assert_eq!(
        s.workspace_settings(&ws.id).unwrap().defaults.priority,
        Some(2)
    );

    let rule = Rule::daily("2026-11-27");
    s.create_schedule(
        Some(&ws.id),
        "ニャーニャー泣いていた",
        Some(&rule),
        "2026-11-27 12:00",
    )
    .unwrap();
    let day_one = s.sweep_schedules("2026-11-28 00:00").unwrap();
    assert_eq!(day_one.len(), 1);
    let first = s.task(&day_one[0]).unwrap();
    assert_eq!(first.priority, 2);
    assert_eq!(first.assignee_ids, [guest.id.clone()]);
    assert_eq!(first.categories, ["吾輩"]);
    assert_eq!(first.due.as_deref(), Some("2026-12-19"));

    let day_two = s.sweep_schedules("2026-11-29 00:00").unwrap();
    assert_eq!(day_two.len(), 1);
    let both = [day_one[0].clone(), day_two[0].clone()];
    assert_eq!(s.tasks(&ws.id, &TaskFilter::default()).unwrap().len(), 2);

    s.undo_mark().unwrap();
    let changed = s
        .bulk_apply(&both, &BulkOp::Due(Some("2026-12-25".into())))
        .unwrap();
    assert_eq!(changed, 2);
    s.undo_mark().unwrap();
    let changed = s.bulk_apply(&both, &BulkOp::Priority(4)).unwrap();
    assert_eq!(changed, 2);
    for id in &both {
        let t = s.task(id).unwrap();
        assert_eq!(t.due.as_deref(), Some("2026-12-25"));
        assert_eq!(t.priority, 4);
    }

    assert!(s.undo().unwrap());
    for id in &both {
        let t = s.task(id).unwrap();
        assert_eq!(t.due.as_deref(), Some("2026-12-25"));
        assert_eq!(t.priority, 2);
    }
    assert!(s.undo().unwrap());
    for id in &both {
        let t = s.task(id).unwrap();
        assert_eq!(t.due.as_deref(), Some("2026-12-19"));
        assert_eq!(t.priority, 2);
        assert_eq!(t.assignee_ids, [guest.id.clone()]);
    }

    let day_three = s.sweep_schedules("2026-11-30 00:00").unwrap();
    assert_eq!(day_three.len(), 1);
    let third = s.task(&day_three[0]).unwrap();
    assert_eq!(third.priority, 2);
    assert_eq!(third.due.as_deref(), Some("2026-12-19"));
    assert_eq!(third.assignee_ids, [guest.id.clone()]);
    assert_eq!(third.categories, ["吾輩"]);
    assert_eq!(s.tasks(&ws.id, &TaskFilter::default()).unwrap().len(), 3);
}

#[test]
fn two_stores_on_one_file_each_undo_only_its_own_changes_and_see_each_others_lists() {
    use malakt_core::Changes;

    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("q7xk2mvp.db");
    let mut app = Store::open(&path).unwrap();
    let ws = app.create_workspace(None, "吾輩は猫である").unwrap();
    let me = app.create_person("q7xk2mvp", true).unwrap();
    let guest = app.create_person("q7xk2mvp", false).unwrap();
    let mut first_draft = draft("名前はまだ無い");
    first_draft.assignee_ids = vec![me.id.clone(), guest.id.clone()];
    let first = app.create_task(Some(&ws.id), &first_draft).unwrap();

    let mut term = Store::open(&path).unwrap();
    term.undo_mark().unwrap();
    assert_eq!(term.all_tasks().unwrap().len(), 1);
    app.all_tasks().unwrap();
    let seen = app.tasks_version();

    app.undo_mark().unwrap();
    let added = app
        .create_task(Some(&ws.id), &draft("どこで生れたかとんと見当がつかぬ"))
        .unwrap();
    let ticket = app.issue_ticket(&first.id, Some(&guest.id)).unwrap();
    term.undo_mark().unwrap();
    let report = term
        .redeem_ticket(&ticket.secret, "ニャーニャー泣いていた")
        .unwrap();
    assert_eq!(report.body, "ニャーニャー泣いていた");
    assert_eq!(term.task(&first.id).unwrap().done_count(), (1, 2));

    let (_, changes) = app.task_changes(seen).unwrap();
    match changes {
        Changes::Tasks(ids) => assert!(ids.contains(&added.id) && ids.contains(&first.id)),
        Changes::All => {}
    }
    assert_eq!(app.all_tasks().unwrap().len(), 2);
    assert!(app
        .all_tasks()
        .unwrap()
        .iter()
        .any(|t| t.id == first.id && t.done_count() == (1, 2)));

    let unread = term.unread_notice_count().unwrap();
    assert_eq!(app.unread_notice_count().unwrap(), unread);
    assert!(unread >= 1);
    let notice = term.notices(10).unwrap()[0].id.clone();
    term.mark_notice_read(&notice).unwrap();
    assert_eq!(app.unread_notice_count().unwrap(), unread - 1);

    assert!(app.undo().unwrap());
    assert!(app.task(&added.id).is_err());
    assert_eq!(app.task(&first.id).unwrap().done_count(), (1, 2));
    assert_eq!(term.all_tasks().unwrap().len(), 1);

    assert!(term.undo().unwrap());
    assert_eq!(term.task(&first.id).unwrap().done_count(), (0, 2));
    assert!(term.comments(&first.id).unwrap().is_empty());
    assert_eq!(app.task(&first.id).unwrap().done_count(), (0, 2));
    assert_eq!(app.all_tasks().unwrap().len(), 1);
}

#[test]
fn a_routine_that_was_missed_while_the_app_was_closed_runs_once_then_follows_its_times_and_run_now_and_disable(
) {
    let mut s = Store::open_in_memory().unwrap();
    let ws = s.create_workspace(None, "吾輩は猫である").unwrap();
    let daily = malakt_core::repeat::Rule {
        time: Some("09:00".into()),
        ..malakt_core::repeat::Rule::daily("2026-11-27")
    };
    let routine = s
        .create_routine(
            Some(&ws.id),
            None,
            "ニャーニャー泣いていた",
            Some(&daily),
            "2026-11-27 08:00",
        )
        .unwrap();
    assert_eq!(routine.next_at, "2026-11-27 09:00");
    assert!(s.claim_routine("2026-11-27 08:30").unwrap().is_none());
    s.update_routine(
        &routine.id,
        &malakt_core::routine::RoutinePatch {
            prompt: Some("薄暗いじめじめした所".into()),
            ..Default::default()
        },
        "2026-11-27 08:30",
    )
    .unwrap();

    let claimed = s.claim_routine("2026-11-29 10:00").unwrap().unwrap();
    assert_eq!(claimed.id, routine.id);
    assert_eq!(claimed.prompt, "薄暗いじめじめした所");
    let after_missed = s.routine(&routine.id).unwrap();
    assert_eq!(after_missed.next_at, "2026-11-30 09:00");
    assert!(s.claim_routine("2026-11-29 10:00").unwrap().is_none());

    let now_run = s.run_routine_now(&routine.id).unwrap();
    assert_eq!(now_run.next_at, "2026-11-30 09:00");
    let asked = s.claim_routine("2026-11-29 10:05").unwrap().unwrap();
    assert_eq!(asked.id, routine.id);
    assert!(s.claim_routine("2026-11-29 10:05").unwrap().is_none());

    assert!(!s
        .finish_due_routine(&routine.id, "2026-11-29 09:00", "2026-11-30 09:00")
        .unwrap());
    assert!(s
        .finish_due_routine(&routine.id, "2026-11-30 09:00", "2026-11-30 09:00")
        .unwrap());
    assert_eq!(s.routine(&routine.id).unwrap().next_at, "2026-12-01 09:00");

    s.update_routine(
        &routine.id,
        &malakt_core::routine::RoutinePatch {
            enabled: Some(false),
            ..Default::default()
        },
        "2026-11-30 10:00",
    )
    .unwrap();
    assert!(s.claim_routine("2026-12-05 10:00").unwrap().is_none());
    assert!(!s.routine(&routine.id).unwrap().enabled);

    let resumed = s
        .update_routine(
            &routine.id,
            &malakt_core::routine::RoutinePatch {
                enabled: Some(true),
                ..Default::default()
            },
            "2026-12-05 10:00",
        )
        .unwrap();
    assert!(resumed.enabled);
    assert_eq!(resumed.next_at, "2026-12-06 09:00");
    assert!(s.claim_routine("2026-12-06 09:00").unwrap().is_some());
}

#[test]
fn caught_notices_go_to_their_rule_and_a_fixed_rule_takes_the_next_notice_while_a_retried_job_comes_back(
) {
    use malakt_core::catch::{CatchPatch, Caught, Hearing, Source};

    let mut s = Store::open_in_memory().unwrap();
    let first = s.create_catch_rule("吾輩は猫である").unwrap();
    s.update_catch_rule(
        &first.id,
        &CatchPatch {
            app: Some("q7xk2mvp".into()),
            text: Some("煮て食う".into()),
            prompt: Some("た感じがあったばかり".into()),
            ..CatchPatch::default()
        },
    )
    .unwrap();
    let second = s.create_catch_rule("書生").unwrap();
    s.update_catch_rule(
        &second.id,
        &CatchPatch {
            text: Some("書生".into()),
            ..CatchPatch::default()
        },
    )
    .unwrap();

    let notice = |app: &str, title: &str, body: &str| Caught {
        source: Source::Os,
        app: app.into(),
        title: title.into(),
        body: body.into(),
    };
    let hit = s
        .hear_catch(&notice(
            "q7xk2mvp",
            "吾輩は猫である",
            "煮て食うという話である",
        ))
        .unwrap();
    assert!(matches!(hit, Hearing::Fits(ref r) if r.id == first.id));
    let hit = s
        .hear_catch(&notice("", "書生", "時々我々を捕えて"))
        .unwrap();
    assert!(matches!(hit, Hearing::Fits(ref r) if r.id == second.id));
    let miss = s
        .hear_catch(&notice("q7xk2mvp", "名前", "まだ無い"))
        .unwrap();
    assert!(matches!(miss, Hearing::Missed(_)));
    let jobs = s.catch_jobs().unwrap();
    assert_eq!(jobs.len(), 2);
    assert_eq!(jobs[0].rule, "吾輩は猫である");
    assert_eq!(jobs[0].prompt, "た感じがあったばかり");
    assert_eq!(jobs[1].rule, "書生");

    let taken = s.take_catch().unwrap().unwrap();
    assert_eq!(taken.caught.title, "吾輩は猫である");
    s.finish_catch(&taken.id).unwrap();
    assert_eq!(s.catch_jobs().unwrap().len(), 1);

    let stuck = s.take_catch().unwrap().unwrap();
    assert_eq!(stuck.rule, "書生");
    assert!(s.take_catch().unwrap().is_none());
    assert!(s.catch_jobs().unwrap()[0].failed);
    assert_eq!(s.retry_catches().unwrap(), 1);
    let again = s.take_catch().unwrap().unwrap();
    assert_eq!(again.id, stuck.id);
    assert_eq!(s.catch_jobs().unwrap().len(), 1);

    s.update_catch_rule(
        &first.id,
        &CatchPatch {
            text: Some("書生という人間".into()),
            ..CatchPatch::default()
        },
    )
    .unwrap();
    let before = s.catch_jobs().unwrap().len();
    let old_text = s
        .hear_catch(&notice(
            "q7xk2mvp",
            "吾輩は猫である",
            "煮て食うという話である",
        ))
        .unwrap();
    assert!(matches!(old_text, Hearing::Missed(_)));
    assert_eq!(s.catch_jobs().unwrap().len(), before);
    let new_text = s
        .hear_catch(&notice("q7xk2mvp", "吾輩は猫である", "書生という人間"))
        .unwrap();
    assert!(matches!(new_text, Hearing::Fits(ref r) if r.id == first.id));
    let jobs = s.catch_jobs().unwrap();
    assert_eq!(jobs.len(), before + 1);
    assert_eq!(jobs.last().unwrap().caught.body, "書生という人間");
}

#[test]
fn an_attachment_follows_a_linked_task_through_a_workspace_delete_undo_and_an_archive_round_trip() {
    let mut s = Store::open_in_memory().unwrap();
    let home = s.create_workspace(None, "吾輩は猫である").unwrap();
    let other = s.create_workspace(None, "名前はまだ無い").unwrap();
    let me = s.create_person("q7xk2mvp", true).unwrap();
    let task = s
        .create_task(Some(&home.id), &draft("どこで生れたかとんと見当がつかぬ"))
        .unwrap();
    s.undo_mark().unwrap();
    let first = s
        .add_attachment(
            &task.id,
            Some(&me.id),
            "a8f3k1zq.txt",
            "薄暗いじめじめした所".as_bytes(),
        )
        .unwrap();
    let second = s
        .add_attachment(
            &task.id,
            Some(&me.id),
            "m2v9ld4r.txt",
            "ニャーニャー泣いていた".as_bytes(),
        )
        .unwrap();
    let linked = s.link_task(&task.id, &other.id).unwrap();
    assert_eq!(linked.linked_workspace_ids, [other.id.clone()]);
    assert_eq!(s.tasks(&other.id, &TaskFilter::default()).unwrap().len(), 1);
    assert_eq!(s.attachments(&task.id).unwrap().len(), 2);

    s.undo_mark().unwrap();
    s.delete_workspace(&other.id).unwrap();
    assert!(s.workspace(&other.id).is_err());
    assert_eq!(
        s.task(&task.id).unwrap().linked_workspace_ids,
        Vec::<String>::new()
    );
    assert_eq!(s.attachments(&task.id).unwrap().len(), 2);

    assert!(s.undo().unwrap());
    assert_eq!(s.workspace(&other.id).unwrap().name, "名前はまだ無い");
    assert_eq!(
        s.task(&task.id).unwrap().linked_workspace_ids,
        [other.id.clone()]
    );
    assert_eq!(s.tasks(&other.id, &TaskFilter::default()).unwrap().len(), 1);
    assert_eq!(
        s.attachment_data(&second.id).unwrap(),
        "ニャーニャー泣いていた".as_bytes()
    );

    let mut zip = Cursor::new(Vec::new());
    let manifest = archive::export(&s, &mut zip).unwrap();
    assert_eq!(manifest.counts.tasks, 1);
    let mut moved = Store::open_in_memory().unwrap();
    zip.set_position(0);
    archive::import(&mut moved, &mut zip).unwrap();
    assert_eq!(
        moved.attachments(&task.id).unwrap(),
        s.attachments(&task.id).unwrap()
    );
    assert_eq!(
        moved.attachment_data(&first.id).unwrap(),
        "薄暗いじめじめした所".as_bytes()
    );
    assert_eq!(
        moved.attachment_data(&second.id).unwrap(),
        "ニャーニャー泣いていた".as_bytes()
    );
    assert_eq!(
        moved.task(&task.id).unwrap().linked_workspace_ids,
        [other.id.clone()]
    );
    assert_eq!(
        moved
            .tasks(&other.id, &TaskFilter::default())
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn a_review_thread_is_answered_resolved_edited_and_a_status_comment_reopens_the_task() {
    let mut s = Store::open_in_memory().unwrap();
    let event = s.create_workspace(None, "k3vw9d1r").unwrap();
    let me = s.create_person("n8qe2tj6", true).unwrap();
    let reviewer = s.create_person("c5xr7bm0", false).unwrap();
    let task = s
        .create_task(Some(&event.id), &draft("吾輩は猫である"))
        .unwrap();
    s.set_task_status(&task.id, Status::InProcess).unwrap();

    let root = s
        .add_comment_with(
            &task.id,
            Some(&reviewer.id),
            &malakt_core::NewComment {
                body: "名前はまだ無い".into(),
                review: true,
                anchor: Some(malakt_core::Anchor {
                    exact: "どこで生れた".into(),
                    prefix: String::new(),
                    suffix: String::new(),
                }),
                ..Default::default()
            },
        )
        .unwrap();
    let reply = s
        .add_comment_with(
            &task.id,
            Some(&me.id),
            &malakt_core::NewComment {
                body: "どこで生れたかとんと見当がつかぬ".into(),
                reply_to: Some(root.id.clone()),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(root.is_thread_root());
    assert!(!reply.is_thread_root());
    assert_eq!(s.comments(&task.id).unwrap().len(), 2);

    let resolved = s.set_comment_resolved(&root.id, true).unwrap();
    assert!(resolved.resolved_at.is_some());
    s.set_comment_pinned(&root.id, true).unwrap();
    let listed = s.comments(&task.id).unwrap();
    assert_eq!(listed[0].id, root.id);
    assert!(listed[0].pinned && listed[0].resolved_at.is_some());

    let edited = s
        .update_comment(&reply.id, "薄暗いじめじめした所でニャーニャー泣いていた")
        .unwrap();
    assert_eq!(edited.body, "薄暗いじめじめした所でニャーニャー泣いていた");
    assert_eq!(s.latest_comment_time().unwrap(), edited.updated_at);

    let done = s
        .comment_with_status(
            &task.id,
            Some(&me.id),
            "ニャーニャー泣いていた事だけは記憶している",
            Status::Completed,
        )
        .unwrap();
    assert_eq!(done.status, Status::Completed);
    assert_eq!(s.open_task_counts().unwrap().get(&event.id), None);
    let report = s
        .comments(&task.id)
        .unwrap()
        .into_iter()
        .find(|c| c.is_completion_report())
        .unwrap();
    assert_eq!(report.body, "ニャーニャー泣いていた事だけは記憶している");
    assert_eq!(s.comments(&task.id).unwrap().len(), 3);

    let reopened = s
        .comment_with_status(&task.id, Some(&reviewer.id), "", Status::NeedsAction)
        .unwrap();
    assert_eq!(reopened.status, Status::NeedsAction);
    assert_eq!(s.comments(&task.id).unwrap().len(), 3);
    assert_eq!(s.open_task_counts().unwrap().get(&event.id), Some(&1));

    s.undo_mark().unwrap();
    s.delete_comment(&reply.id).unwrap();
    assert_eq!(s.comments(&task.id).unwrap().len(), 2);
    assert!(s.undo().unwrap());
    assert_eq!(s.comment(&reply.id).unwrap().body, edited.body);
    assert_eq!(s.comments(&task.id).unwrap().len(), 3);
    assert_eq!(s.task(&task.id).unwrap().status, Status::NeedsAction);
    assert_eq!(s.open_task_counts().unwrap().get(&event.id), Some(&1));
}

#[test]
fn a_local_person_shared_to_a_second_workspace_is_mentioned_renamed_and_deleted_then_undo_brings_back_the_assignments(
) {
    let mut s = Store::open_in_memory().unwrap();
    let venue = s.create_workspace(None, "t2rb8ulk").unwrap();
    let print = s.create_workspace(None, "h7jm4xcw").unwrap();
    let me = s.create_person("s1qz9wno", true).unwrap();
    let helper = s.create_local_person("g4ve8kpy", &venue.id).unwrap();
    s.share_person(&helper.id, &print.id).unwrap();

    let at_venue = s
        .create_task(
            Some(&venue.id),
            &TaskDraft {
                title: "どこで生れたか".into(),
                assignee_ids: vec![me.id.clone(), helper.id.clone()],
                ..Default::default()
            },
        )
        .unwrap();
    let at_print = s
        .create_task(
            Some(&print.id),
            &TaskDraft {
                title: "名前はまだ無い".into(),
                assignee_ids: vec![helper.id.clone()],
                ..Default::default()
            },
        )
        .unwrap();
    let mention = s
        .add_comment(&at_print.id, Some(&me.id), "@g4ve8kpy 薄暗いじめじめした所")
        .unwrap();
    assert_eq!(mention.mentions, [helper.id.clone()]);

    let by_helper = TaskFilter {
        assignee_id: Some(helper.id.clone()),
        ..Default::default()
    };
    let helper_tasks = |s: &Store| {
        let mut ids: Vec<String> = [&venue.id, &print.id]
            .into_iter()
            .flat_map(|w| s.tasks(w, &by_helper).unwrap())
            .map(|t| t.id)
            .collect();
        ids.sort();
        ids
    };
    let mut both = vec![at_venue.id.clone(), at_print.id.clone()];
    both.sort();
    assert_eq!(helper_tasks(&s), both);
    assert_eq!(s.people().unwrap().len(), 2);

    s.update_person(&helper.id, "b5nx3hqa", "").unwrap();
    let renamed = s
        .people()
        .unwrap()
        .into_iter()
        .find(|p| p.id == helper.id)
        .unwrap();
    assert_eq!(renamed.name, "b5nx3hqa");
    assert_eq!(renamed.workspace_ids.len(), 2);
    let after_rename = s
        .add_comment(
            &at_venue.id,
            Some(&me.id),
            "@b5nx3hqa 何でも薄暗いじめじめした所",
        )
        .unwrap();
    assert_eq!(after_rename.mentions, [helper.id.clone()]);
    assert_eq!(
        s.comments(&at_print.id).unwrap()[0].mentions,
        [helper.id.clone()]
    );

    s.undo_mark().unwrap();
    s.delete_person(&helper.id).unwrap();
    assert_eq!(s.people().unwrap().len(), 1);
    assert!(helper_tasks(&s).is_empty());
    assert_eq!(s.task(&at_venue.id).unwrap().assignee_ids, [me.id.clone()]);

    assert!(s.undo().unwrap());
    assert_eq!(s.people().unwrap().len(), 2);
    assert_eq!(s.task(&at_venue.id).unwrap().assignee_ids.len(), 2);
    assert_eq!(helper_tasks(&s), both);
    assert_eq!(
        s.comments(&at_print.id).unwrap()[0].mentions,
        [helper.id.clone()]
    );
}

#[test]
fn a_search_and_its_counts_follow_edits_completion_and_a_move_then_undo_brings_the_task_back() {
    use malakt_core::view::{apply, counts, ListQuery, Tab};

    let mut s = Store::open_in_memory().unwrap();
    let work = s.create_workspace(None, "q2zk7wrm").unwrap();
    let other = s.create_workspace(None, "x8lp0dse").unwrap();
    let me = s.create_person("m9vt3fah", true).unwrap();
    let t1 = s
        .create_task(
            Some(&work.id),
            &TaskDraft {
                title: "吾輩は猫である".into(),
                assignee_ids: vec![me.id.clone()],
                categories: vec!["p4cx1ld8".into()],
                due: Some("2026-12-24".into()),
                priority: 1,
                ..Default::default()
            },
        )
        .unwrap();
    let t2 = s
        .create_task(
            Some(&work.id),
            &TaskDraft {
                title: "名前はまだ無い".into(),
                categories: vec!["p4cx1ld8".into()],
                due: Some("2026-12-30".into()),
                ..Default::default()
            },
        )
        .unwrap();
    let t3 = s
        .create_task(Some(&work.id), &draft("どこで生れたか"))
        .unwrap();

    let me_id = Some(me.id.as_str());
    let run = |s: &Store, query: &ListQuery| {
        let tasks = s.listed_tasks(&work.id).unwrap();
        let hits: Vec<String> = apply(&tasks[..], query, me_id)
            .into_iter()
            .map(|i| tasks[i].title.clone())
            .collect();
        (hits, counts(&tasks[..], me_id))
    };
    let by_category = ListQuery {
        category: Some("p4cx1ld8".into()),
        ..Default::default()
    };
    let neko = ListQuery {
        q: "猫".into(),
        ..Default::default()
    };
    let closed_neko = ListQuery {
        tab: Tab::Closed,
        q: "猫".into(),
        ..Default::default()
    };

    let (hits, open) = run(&s, &by_category);
    assert_eq!(hits, ["吾輩は猫である", "名前はまだ無い"]);
    assert_eq!((open.open, open.closed), (3, 0));
    assert_eq!(run(&s, &neko).0, ["吾輩は猫である"]);

    s.set_task_status(&t1.id, Status::Completed).unwrap();
    assert!(run(&s, &neko).0.is_empty());
    assert_eq!(run(&s, &closed_neko).0, ["吾輩は猫である"]);
    let (_, open) = run(&s, &by_category);
    assert_eq!((open.open, open.closed), (2, 1));
    assert_eq!(s.listed_open_counts().unwrap().get(&work.id), Some(&2));

    s.update_task(
        &t3.id,
        &TaskDraft {
            title: "ニャーニャー泣いていた".into(),
            ..TaskDraft::from(&s.task(&t3.id).unwrap())
        },
    )
    .unwrap();
    let (hits, _) = run(
        &s,
        &ListQuery {
            q: "ニャー".into(),
            ..Default::default()
        },
    );
    assert_eq!(hits, ["ニャーニャー泣いていた"]);

    s.undo_mark().unwrap();
    s.move_task(&t2.id, Some(&other.id)).unwrap();
    let (hits, open) = run(&s, &by_category);
    assert!(hits.is_empty());
    assert_eq!((open.open, open.closed), (1, 1));
    assert_eq!(s.listed_open_counts().unwrap().get(&other.id), Some(&1));
    assert_eq!(s.listed_open_counts().unwrap().get(&work.id), Some(&1));

    assert!(s.undo().unwrap());
    let (hits, open) = run(&s, &by_category);
    assert_eq!(hits, ["名前はまだ無い"]);
    assert_eq!((open.open, open.closed), (2, 1));
    assert_eq!(
        s.task(&t2.id).unwrap().workspace_id.as_deref(),
        Some(work.id.as_str())
    );
    assert!(s.listed_tasks(&other.id).unwrap().is_empty());
}

#[test]
fn a_replaced_schedule_file_reaches_only_the_rounds_after_the_change_and_survives_an_archive() {
    use malakt_core::repeat::Rule;

    let mut s = Store::open_in_memory().unwrap();
    let ws = s.create_workspace(None, "b4tn0vhe").unwrap();
    let rule = Rule::daily("2026-11-27");
    let daily = s
        .create_schedule(
            Some(&ws.id),
            "ニャーニャー泣いていた",
            Some(&rule),
            "2026-11-27 12:00",
        )
        .unwrap();
    let first_file = s
        .add_schedule_file(&daily.id, "q7xk2mvp.txt", b"abc")
        .unwrap();

    let round_one = s.sweep_schedules("2026-11-28 00:00").unwrap();
    assert_eq!(round_one.len(), 1);
    let first_attached = s.attachments(&round_one[0]).unwrap();
    assert_eq!(first_attached.len(), 1);
    assert_eq!(first_attached[0].name, "q7xk2mvp.txt");
    assert_eq!(s.attachment_data(&first_attached[0].id).unwrap(), b"abc");

    s.undo_mark().unwrap();
    s.delete_schedule_file(&first_file.id).unwrap();
    let second_file = s
        .add_schedule_file(&daily.id, "w3rc9yfa.txt", b"defg")
        .unwrap();
    assert_eq!(
        s.schedule_files(&daily.id).unwrap(),
        vec![second_file.clone()]
    );

    let round_two = s.sweep_schedules("2026-11-29 00:00").unwrap();
    assert_eq!(round_two.len(), 1);
    let second_attached = s.attachments(&round_two[0]).unwrap();
    assert_eq!(second_attached.len(), 1);
    assert_eq!(second_attached[0].name, "w3rc9yfa.txt");
    assert_eq!(s.attachment_data(&second_attached[0].id).unwrap(), b"defg");
    assert_eq!(s.attachments(&round_one[0]).unwrap(), first_attached);

    let mut zip = Cursor::new(Vec::new());
    archive::export(&s, &mut zip).unwrap();
    let mut moved = Store::open_in_memory().unwrap();
    zip.set_position(0);
    archive::import(&mut moved, &mut zip).unwrap();
    assert_eq!(
        moved.schedule_files(&daily.id).unwrap(),
        vec![second_file.clone()]
    );
    assert_eq!(moved.attachments(&round_two[0]).unwrap(), second_attached);
    assert_eq!(moved.attachments(&round_one[0]).unwrap(), first_attached);
}

#[test]
fn workspace_skills_follow_disabling_a_move_and_an_archive_round_trip() {
    let mut s = Store::open_in_memory().unwrap();
    let event = s.create_workspace(None, "e5hs1gqd").unwrap();
    let venue = s.create_workspace(Some(&event.id), "o2ka8wzt").unwrap();
    let other = s.create_workspace(None, "u6yd3rbm").unwrap();
    let outer = s
        .create_ai_skill(Some(&event.id), "k3fj9xts", "吾輩は猫である")
        .unwrap();
    let inner = s
        .create_ai_skill(Some(&venue.id), "l8bq2nme", "名前はまだ無い")
        .unwrap();

    let names = |s: &Store| -> Vec<(String, String)> {
        s.ai_skills_in(&venue.id)
            .unwrap()
            .into_iter()
            .map(|(place, skill)| (place, skill.name))
            .collect()
    };
    assert_eq!(
        names(&s),
        [
            ("e5hs1gqd".to_owned(), "k3fj9xts".to_owned()),
            ("o2ka8wzt".to_owned(), "l8bq2nme".to_owned())
        ]
    );

    s.update_ai_skill(
        &outer.id,
        &malakt_core::skills::SkillPatch {
            enabled: Some(false),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(names(&s), [("o2ka8wzt".to_owned(), "l8bq2nme".to_owned())]);

    s.undo_mark().unwrap();
    s.move_workspace(&venue.id, Some(&other.id)).unwrap();
    assert_eq!(names(&s), [("o2ka8wzt".to_owned(), "l8bq2nme".to_owned())]);
    assert_eq!(s.ai_skills_in(&venue.id).unwrap()[0].0, "o2ka8wzt");
    assert!(s
        .workspace_path(&venue.id)
        .unwrap()
        .iter()
        .all(|w| w.id != event.id));

    let mut zip = Cursor::new(Vec::new());
    archive::export(&s, &mut zip).unwrap();
    let mut moved = Store::open_in_memory().unwrap();
    zip.set_position(0);
    archive::import(&mut moved, &mut zip).unwrap();
    assert_eq!(
        moved.ai_skills_in(&venue.id).unwrap(),
        s.ai_skills_in(&venue.id).unwrap()
    );
    assert_eq!(
        moved.ai_skills(Some(&event.id)).unwrap(),
        s.ai_skills(Some(&event.id)).unwrap()
    );
    assert!(!moved.ai_skills(Some(&event.id)).unwrap()[0].enabled);

    s.undo_mark().unwrap();
    s.delete_ai_skill(&inner.id).unwrap();
    assert!(names(&s).is_empty());
    assert!(s.undo().unwrap());
    assert_eq!(names(&s), [("o2ka8wzt".to_owned(), "l8bq2nme".to_owned())]);
}

#[test]
fn a_repeating_task_with_its_own_alerts_fires_its_next_round_a_week_later_and_the_moved_round_keeps_them(
) {
    use malakt_core::alert::TaskAlerts;
    use malakt_core::repeat::Rule;

    let mut s = Store::open_in_memory().unwrap();
    let ws = s.create_workspace(None, "c9ls4xoa").unwrap();
    let other = s.create_workspace(None, "j1tw6rmz").unwrap();
    let mut d = draft("薄暗いじめじめした所");
    d.due = Some("2026-12-24 18:00".into());
    let round = s.create_task(Some(&ws.id), &d).unwrap();
    s.set_task_alerts(&TaskAlerts {
        task_id: round.id.clone(),
        timed: Some(vec![0, 60]),
        date: None,
    })
    .unwrap();
    let first_fires = s.task_fire_times(&round.id, round.due.as_deref()).unwrap();
    assert_eq!(first_fires.len(), 2);
    assert_eq!(first_fires[1] - first_fires[0], 3600);

    s.set_repeat(
        &round.id,
        Some(&Rule::weekly("2026-12-24")),
        "2026-12-20 12:00",
    )
    .unwrap();
    let made = s.sweep_repeats("2026-12-31 00:00").unwrap();
    assert_eq!(made.len(), 1);
    let next = s.task(&made[0]).unwrap();
    let next_fires = s.task_fire_times(&next.id, next.due.as_deref()).unwrap();
    assert_eq!(next_fires.len(), 2);
    assert_eq!(
        next_fires.iter().map(|t| t - 7 * 86400).collect::<Vec<_>>(),
        first_fires
    );

    s.undo_mark().unwrap();
    s.move_task(&next.id, Some(&other.id)).unwrap();
    assert_eq!(
        s.task_fire_times(&next.id, next.due.as_deref()).unwrap(),
        next_fires
    );

    let at_first = s.sweep_due_alerts(first_fires[0]).unwrap();
    assert_eq!(at_first.made, 1);
    assert_eq!(at_first.next, Some(first_fires[1]));
    let at_second = s.sweep_due_alerts(first_fires[1]).unwrap();
    assert_eq!(at_second.made, 1);
    let moved_first = s.sweep_due_alerts(next_fires[0]).unwrap();
    assert_eq!(moved_first.made, 1);
    assert_eq!(moved_first.next, Some(next_fires[1]));
    let moved_second = s.sweep_due_alerts(next_fires[1]).unwrap();
    assert_eq!(moved_second.made, 1);
    assert_eq!(moved_second.next, None);
}

#[test]
fn estimate_totals_follow_a_completion_a_move_and_a_task_becoming_a_subtask_then_undo() {
    use malakt_core::timing::{stats, Basis, Item, Stats};

    const HOUR_MS: i64 = 3_600_000;
    let mut s = Store::open_in_memory().unwrap();
    let event = s.create_workspace(None, "t8wq5ja0").unwrap();
    let venue = s.create_workspace(Some(&event.id), "m3rv7fdx").unwrap();
    let print = s.create_workspace(None, "h6xn2sek").unwrap();
    let long = s
        .create_task(
            Some(&venue.id),
            &TaskDraft {
                title: "吾輩は猫である".into(),
                estimate: malakt_core::estimate::parse("27:00"),
                ..Default::default()
            },
        )
        .unwrap();
    let short = s
        .create_task(
            Some(&event.id),
            &TaskDraft {
                title: "名前はまだ無い".into(),
                estimate: malakt_core::estimate::parse("1:30"),
                ..Default::default()
            },
        )
        .unwrap();
    let plain = s
        .create_task(Some(&event.id), &draft("どこで生れたか"))
        .unwrap();

    let summary = |s: &Store| -> (Stats, usize) {
        let filter = TaskFilter {
            include_descendants: true,
            ..Default::default()
        };
        let tasks: Vec<_> = [&event.id, &print.id]
            .into_iter()
            .flat_map(|w| s.tasks(w, &filter).unwrap())
            .collect();
        let items: Vec<Item> = tasks
            .iter()
            .map(|task| Item {
                task,
                basis: Basis::STANDARD,
            })
            .collect();
        (
            stats(&items, None, malakt_core::model::now_ms(), None),
            tasks.len(),
        )
    };

    assert_eq!(long.estimate.map(|e| e.total_ms()), Some(27 * HOUR_MS));
    let (before, count) = summary(&s);
    assert_eq!(count, 3);
    assert_eq!((before.done, before.estimated), (0, 0));
    assert_eq!((before.open, before.open_estimated), (3, 2));
    assert_eq!(before.open_estimate_ms, 27 * HOUR_MS + 5_400_000);

    s.set_task_status(&short.id, Status::Completed).unwrap();
    let (done, _) = summary(&s);
    assert_eq!((done.done, done.estimated), (1, 1));
    assert_eq!(done.estimated_ms, 5_400_000);
    assert_eq!((done.open, done.open_estimated), (2, 1));
    assert_eq!(done.open_estimate_ms, 27 * HOUR_MS);

    s.undo_mark().unwrap();
    s.move_task(&long.id, Some(&print.id)).unwrap();
    let (moved, count) = summary(&s);
    assert_eq!(count, 3);
    assert_eq!((moved.done, moved.estimated), (1, 1));
    assert_eq!(moved.estimated_ms, 5_400_000);
    assert_eq!((moved.open, moved.open_estimated), (2, 1));
    assert_eq!(moved.open_estimate_ms, 27 * HOUR_MS);

    s.undo_mark().unwrap();
    let mut nested_draft = TaskDraft::from(&s.task(&plain.id).unwrap());
    nested_draft.parent_id = Some(short.id.clone());
    nested_draft.estimate = malakt_core::estimate::parse("336:00");
    s.update_task(&plain.id, &nested_draft).unwrap();
    let (nested, count) = summary(&s);
    assert_eq!(count, 3);
    assert_eq!((nested.done, nested.estimated), (1, 1));
    assert_eq!(nested.estimated_ms, 5_400_000);
    assert_eq!((nested.open, nested.open_estimated), (2, 2));
    assert_eq!(nested.open_estimate_ms, 27 * HOUR_MS + 336 * HOUR_MS);

    assert!(s.undo().unwrap());
    let (restored, _) = summary(&s);
    assert_eq!((restored.done, restored.estimated), (1, 1));
    assert_eq!((restored.open, restored.open_estimated), (2, 1));
    assert_eq!(s.task(&plain.id).unwrap().parent_id, None);
}

#[test]
fn a_task_over_its_estimate_counts_until_the_estimate_grows_and_a_finished_one_keeps_its_real_time()
{
    use malakt_core::timing::{over_estimate, span, stats, Basis, EndBasis, Item, StartBasis};
    let basis = Basis::new(StartBasis::InProcess, EndBasis::Completed);

    const HOUR_MS: i64 = 3_600_000;
    let mut s = Store::open_in_memory().unwrap();
    let w = s.create_workspace(None, "q7xk2mvp").unwrap();
    let created = s
        .create_task(
            Some(&w.id),
            &TaskDraft {
                title: "吾輩は猫である".into(),
                estimate: malakt_core::estimate::parse("2:00"),
                ..Default::default()
            },
        )
        .unwrap();
    let task = s.set_task_status(&created.id, Status::InProcess).unwrap();
    let started = task.started_at.unwrap();

    let over_at = |s: &Store, now: i64| -> (usize, bool) {
        let t = s.task(&created.id).unwrap();
        let sp = span(&t, basis, None, now);
        let items = [Item { task: &t, basis }];
        (
            stats(&items, None, now, None).open_over,
            over_estimate(&t, sp),
        )
    };

    assert_eq!(over_at(&s, started + HOUR_MS), (0, false));
    assert_eq!(over_at(&s, started + 3 * HOUR_MS), (1, true));

    let mut draft = TaskDraft::from(&s.task(&created.id).unwrap());
    draft.estimate = malakt_core::estimate::parse("4:00");
    s.update_task(&created.id, &draft).unwrap();
    assert_eq!(over_at(&s, started + 3 * HOUR_MS), (0, false));
    assert_eq!(over_at(&s, started + 5 * HOUR_MS), (1, true));

    let done = s.set_task_status(&created.id, Status::Completed).unwrap();
    let real = done.completed_at.unwrap() - started;
    let items = [Item { task: &done, basis }];
    let totals = stats(&items, None, done.completed_at.unwrap(), None);
    assert_eq!((totals.done, totals.total_ms), (1, real));
    assert_eq!((totals.estimated, totals.within), (1, 1));
    assert_eq!(totals.estimated_ms, 4 * HOUR_MS);
    assert_eq!(totals.estimated_actual_ms, real);
    assert_eq!((totals.open, totals.open_over), (0, 0));
}

#[test]
fn manual_order_survives_a_due_sort_and_a_new_task_goes_last_until_undo() {
    use malakt_core::view::{apply, ListQuery, Sort};

    let mut s = Store::open_in_memory().unwrap();
    let w = s.create_workspace(None, "h6xn2sek").unwrap();
    let a = add_due(&mut s, &w.id, "吾輩は猫である", "2099-03-10");
    let b = add_due(&mut s, &w.id, "名前はまだ無い", "2099-01-05");
    let c = add_due(&mut s, &w.id, "どこで生れたか", "2099-02-01");
    let d = add_due(&mut s, &w.id, "とんと見当がつかぬ", "2099-01-20");

    let titles = |s: &Store, sort: Sort| -> Vec<String> {
        let tasks = s.tasks(&w.id, &TaskFilter::default()).unwrap();
        let query = ListQuery {
            sort,
            ..Default::default()
        };
        apply(&tasks, &query, None)
            .into_iter()
            .map(|i| tasks[i].title.clone())
            .collect()
    };

    assert_eq!(
        titles(&s, Sort::Manual),
        [
            "吾輩は猫である",
            "名前はまだ無い",
            "どこで生れたか",
            "とんと見当がつかぬ"
        ]
    );

    s.set_task_order(&[a.id.clone(), c.id.clone(), b.id.clone(), d.id.clone()])
        .unwrap();
    assert_eq!(
        titles(&s, Sort::Manual),
        [
            "吾輩は猫である",
            "どこで生れたか",
            "名前はまだ無い",
            "とんと見当がつかぬ"
        ]
    );

    s.set_task_order(&[b.id.clone(), d.id.clone(), a.id.clone(), c.id.clone()])
        .unwrap();
    let manual = titles(&s, Sort::Manual);
    assert_eq!(
        manual,
        [
            "名前はまだ無い",
            "とんと見当がつかぬ",
            "吾輩は猫である",
            "どこで生れたか"
        ]
    );
    assert_eq!(
        titles(&s, Sort::Due),
        [
            "名前はまだ無い",
            "とんと見当がつかぬ",
            "どこで生れたか",
            "吾輩は猫である"
        ]
    );
    assert_eq!(titles(&s, Sort::Manual), manual);

    s.undo_mark().unwrap();
    let e = add_due(&mut s, &w.id, "薄暗いじめじめした所", "2099-01-10");
    let mut expected = manual.clone();
    expected.push(e.title.clone());
    assert_eq!(titles(&s, Sort::Manual), expected);

    assert!(s.undo().unwrap());
    assert_eq!(titles(&s, Sort::Manual), manual);
}

fn add_due(s: &mut Store, workspace_id: &str, title: &str, due: &str) -> malakt_core::Task {
    s.create_task(
        Some(workspace_id),
        &TaskDraft {
            title: title.into(),
            due: Some(due.into()),
            ..Default::default()
        },
    )
    .unwrap()
}

#[test]
fn two_urls_and_three_description_edits_keep_who_changed_what_and_undo_redo_walk_back_and_forth() {
    use malakt_core::Actor;

    let mut s = Store::open_in_memory().unwrap();
    let w = s.create_workspace(None, "k7n3p2vx").unwrap();
    let task = s
        .create_task(Some(&w.id), &draft("吾輩は猫である"))
        .unwrap();
    let first_url = "https://q7xk2mvp.example/a";
    let second_url = "https://h3vz8n4c.example/b";

    s.undo_mark().unwrap();
    let mut d = TaskDraft::from(&task);
    d.urls = vec![first_url.into()];
    d.description = "どこで生れたか".into();
    s.update_task(&task.id, &d).unwrap();

    s.set_actor(Actor::Agent("m4x7v2qc".into()));
    s.undo_mark().unwrap();
    let mut d = TaskDraft::from(&s.task(&task.id).unwrap());
    d.urls.push(second_url.into());
    d.description = "とんと見当がつかぬ".into();
    s.update_task(&task.id, &d).unwrap();

    s.set_actor(Actor::Me);
    s.undo_mark().unwrap();
    let mut d = TaskDraft::from(&s.task(&task.id).unwrap());
    d.description = "薄暗いじめじめした所".into();
    s.update_task(&task.id, &d).unwrap();

    let now = s.task(&task.id).unwrap();
    assert_eq!(now.urls, [first_url, second_url]);
    assert_eq!(now.description, "薄暗いじめじめした所");
    let log: Vec<(String, String)> = s
        .changes(&task.id)
        .unwrap()
        .into_iter()
        .map(|c| (c.field, c.actor.as_string()))
        .collect();
    assert_eq!(
        log,
        [
            ("created".to_string(), Actor::Me.as_string()),
            ("description".to_string(), Actor::Me.as_string()),
            ("urls".to_string(), Actor::Me.as_string()),
            (
                "description".to_string(),
                Actor::Agent("m4x7v2qc".into()).as_string()
            ),
            (
                "urls".to_string(),
                Actor::Agent("m4x7v2qc".into()).as_string()
            ),
            ("description".to_string(), Actor::Me.as_string()),
        ]
    );

    assert!(s.undo().unwrap());
    let back = s.task(&task.id).unwrap();
    assert_eq!(back.description, "とんと見当がつかぬ");
    assert_eq!(back.urls, [first_url, second_url]);

    assert!(s.undo().unwrap());
    let back = s.task(&task.id).unwrap();
    assert_eq!(back.description, "どこで生れたか");
    assert_eq!(back.urls, [first_url]);

    assert!(s.redo().unwrap());
    let again = s.task(&task.id).unwrap();
    assert_eq!(again.urls, [first_url, second_url]);
    assert_eq!(again.description, "とんと見当がつかぬ");

    assert!(s.redo().unwrap());
    assert_eq!(s.task(&task.id).unwrap(), now);
    assert!(!s.redo().unwrap());
}

#[test]
fn a_label_swapped_on_two_tasks_then_removed_from_all_comes_back_only_where_it_was() {
    use malakt_core::bulk::BulkOp;

    let mut s = Store::open_in_memory().unwrap();
    let ws = s.create_workspace(None, "猫である").unwrap();
    let mut first = draft("どこで生れたか");
    first.categories = vec!["b3lw9ztd".into(), "q7xk2mvp".into()];
    let first = s.create_task(Some(&ws.id), &first).unwrap();
    let mut second = draft("とんと見当がつかぬ");
    second.categories = vec!["b3lw9ztd".into(), "r5nc8hay".into()];
    let second = s.create_task(Some(&ws.id), &second).unwrap();
    let mut third = draft("薄暗いじめじめした所");
    third.categories = vec!["r5nc8hay".into()];
    let third = s.create_task(Some(&ws.id), &third).unwrap();
    let plain = s
        .create_task(Some(&ws.id), &draft("名前はまだ無い"))
        .unwrap();
    let plain_before = s.task(&plain.id).unwrap();

    assert_eq!(
        s.categories(&ws.id).unwrap(),
        ["b3lw9ztd", "q7xk2mvp", "r5nc8hay"]
    );
    let labelled = |s: &Store, label: &str| -> Vec<String> {
        let mut ids: Vec<String> = s
            .tasks(
                &ws.id,
                &TaskFilter {
                    query: Some(label.into()),
                    ..Default::default()
                },
            )
            .unwrap()
            .into_iter()
            .map(|t| t.id)
            .collect();
        ids.sort();
        ids
    };
    let mut both = vec![first.id.clone(), second.id.clone()];
    both.sort();
    assert_eq!(labelled(&s, "b3lw9ztd"), both);
    assert_eq!(labelled(&s, "r5nc8hay"), {
        let mut v = vec![second.id.clone(), third.id.clone()];
        v.sort();
        v
    });

    s.undo_mark().unwrap();
    let on_old = [first.id.clone(), second.id.clone()];
    assert_eq!(
        s.bulk_apply(
            &on_old,
            &BulkOp::Categories {
                add: true,
                values: vec!["m8fd2kqo".into()],
            },
        )
        .unwrap(),
        2
    );
    assert_eq!(
        s.bulk_apply(
            &on_old,
            &BulkOp::Categories {
                add: false,
                values: vec!["b3lw9ztd".into()],
            },
        )
        .unwrap(),
        2
    );
    s.undo_mark().unwrap();
    assert_eq!(
        s.categories(&ws.id).unwrap(),
        ["m8fd2kqo", "q7xk2mvp", "r5nc8hay"]
    );
    assert_eq!(labelled(&s, "m8fd2kqo"), both);
    assert!(labelled(&s, "b3lw9ztd").is_empty());
    assert_eq!(
        s.task(&first.id).unwrap().categories,
        ["m8fd2kqo", "q7xk2mvp"]
    );

    let all: Vec<String> = s
        .tasks(&ws.id, &TaskFilter::default())
        .unwrap()
        .into_iter()
        .map(|t| t.id)
        .collect();
    s.undo_mark().unwrap();
    assert_eq!(
        s.bulk_apply(
            &all,
            &BulkOp::Categories {
                add: false,
                values: vec!["r5nc8hay".into()],
            },
        )
        .unwrap(),
        2
    );
    s.undo_mark().unwrap();
    assert_eq!(s.categories(&ws.id).unwrap(), ["m8fd2kqo", "q7xk2mvp"]);
    assert!(labelled(&s, "r5nc8hay").is_empty());
    assert_eq!(s.task(&third.id).unwrap().categories, Vec::<String>::new());
    assert_eq!(s.task(&plain.id).unwrap(), plain_before);

    assert!(s.undo().unwrap());
    assert_eq!(
        s.categories(&ws.id).unwrap(),
        ["m8fd2kqo", "q7xk2mvp", "r5nc8hay"]
    );
    assert_eq!(labelled(&s, "r5nc8hay"), {
        let mut v = vec![second.id.clone(), third.id.clone()];
        v.sort();
        v
    });
    assert_eq!(s.task(&third.id).unwrap().categories, ["r5nc8hay"]);
    assert_eq!(s.task(&plain.id).unwrap(), plain_before);
    assert_eq!(labelled(&s, "m8fd2kqo"), both);
}

#[test]
fn a_composed_page_follows_its_part_and_frame_edits_and_a_part_restore_and_undo_of_a_task_delete() {
    use malakt_core::artifact::{Kind, Patch};

    let mut s = Store::open_in_memory().unwrap();
    let ws = s.create_workspace(None, "猫である").unwrap();
    let task = s
        .create_task(Some(&ws.id), &draft("どこで生れたか"))
        .unwrap();
    let frame = s
        .create_artifact(
            None,
            "q7xk2mvp",
            Kind::Html,
            "<!doctype html><html><head><title>q7xk2mvp</title></head><body>\
             <header>b3lw9ztd</header><article><malakt-slot></malakt-slot></article></body></html>",
        )
        .unwrap();
    let part = s
        .create_artifact(
            Some(&task.id),
            "m8fd2kqo",
            Kind::Markdown,
            "吾輩は猫である。\n",
        )
        .unwrap();
    let body = serde_json::json!({
        "frame": frame.id,
        "parts": [{ "slot": "main", "id": part.id }],
    })
    .to_string();
    let composed = s
        .create_artifact(Some(&task.id), "k4xw7vzt", Kind::Composed, &body)
        .unwrap();

    let first_page = s.artifact_page(&composed.id).unwrap();
    assert!(first_page.contains("<header>b3lw9ztd</header>"));
    assert!(first_page.contains("吾輩は猫である。"));
    assert_eq!(s.artifact_parts(&composed.id).unwrap().len(), 1);
    assert_eq!(s.task_artifacts(&task.id).unwrap().len(), 2);

    s.update_artifact(
        &part.id,
        &Patch {
            body: Some("名前はまだ無い。\n".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let edited = s.artifact_page(&composed.id).unwrap();
    assert!(edited.contains("名前はまだ無い。"));
    assert!(!edited.contains("吾輩は猫である。"));
    assert_eq!(s.artifact(&composed.id).unwrap().body, composed.body);

    s.update_artifact(
        &frame.id,
        &Patch {
            body: Some(
                "<!doctype html><html><head><title>q7xk2mvp</title></head><body>\
                 <header>r5nc8hay</header><article><malakt-slot></malakt-slot></article></body></html>"
                    .into(),
            ),
            ..Default::default()
        },
    )
    .unwrap();
    let reframed = s.artifact_page(&composed.id).unwrap();
    assert!(reframed.contains("<header>r5nc8hay</header>"));
    assert!(reframed.contains("名前はまだ無い。"));

    let restored = s.restore_artifact(&part.id, 1).unwrap();
    assert_eq!(restored.body, "吾輩は猫である。\n");
    let back = s.artifact_page(&composed.id).unwrap();
    assert!(back.contains("吾輩は猫である。"));
    assert!(!back.contains("名前はまだ無い。"));
    assert!(back.contains("<header>r5nc8hay</header>"));
    assert_eq!(
        s.artifact_parts(&composed.id)
            .unwrap()
            .iter()
            .map(|(slot, p)| (slot.clone(), p.body.clone()))
            .collect::<Vec<_>>(),
        [("main".to_owned(), "吾輩は猫である。\n".to_owned())]
    );

    s.undo_mark().unwrap();
    s.delete_task(&task.id).unwrap();
    assert!(s.artifact(&part.id).is_err());
    assert!(s.artifact(&composed.id).is_err());
    assert_eq!(
        s.artifacts()
            .unwrap()
            .iter()
            .map(|i| i.id.clone())
            .collect::<Vec<_>>(),
        [frame.id.clone()]
    );
    assert!(s.artifact_page(&frame.id).unwrap().contains("r5nc8hay"));

    assert!(s.undo().unwrap());
    assert_eq!(s.artifact_page(&composed.id).unwrap(), back);
    assert_eq!(s.task_artifacts(&task.id).unwrap().len(), 2);
    assert_eq!(s.artifact(&part.id).unwrap().body, "吾輩は猫である。\n");
}

#[test]
fn a_task_under_a_deleted_subtask_stays_without_a_parent_until_undo_restores_the_chain() {
    let mut s = Store::open_in_memory().unwrap();
    let ws = s.create_workspace(None, "猫である").unwrap();
    let parent = s
        .create_task(Some(&ws.id), &draft("どこで生れたか"))
        .unwrap();
    let mut child_draft = draft("とんと見当がつかぬ");
    child_draft.parent_id = Some(parent.id.clone());
    let child = s.create_task(Some(&ws.id), &child_draft).unwrap();
    let mut grand_draft = draft("薄暗いじめじめした所");
    grand_draft.parent_id = Some(child.id.clone());
    let grand = s.create_task(Some(&ws.id), &grand_draft).unwrap();

    let open = |s: &Store| -> Vec<String> {
        let mut ids: Vec<String> = s
            .tasks(
                &ws.id,
                &TaskFilter {
                    include_descendants: true,
                    open_only: true,
                    ..Default::default()
                },
            )
            .unwrap()
            .into_iter()
            .map(|t| t.title)
            .collect();
        ids.sort();
        ids
    };
    assert_eq!(
        s.subtasks(&parent.id).unwrap(),
        [s.task(&child.id).unwrap()]
    );
    assert_eq!(s.subtasks(&child.id).unwrap(), [s.task(&grand.id).unwrap()]);
    assert_eq!(open(&s).len(), 3);

    s.set_task_status(&parent.id, Status::Completed).unwrap();
    assert_eq!(s.task(&parent.id).unwrap().status, Status::Completed);
    assert_eq!(s.task(&child.id).unwrap().status, Status::NeedsAction);
    assert_eq!(open(&s).len(), 2);

    s.set_task_status(&child.id, Status::Completed).unwrap();
    s.set_task_status(&grand.id, Status::Completed).unwrap();
    assert_eq!(s.task(&parent.id).unwrap().status, Status::Completed);
    assert!(open(&s).is_empty());

    s.undo_mark().unwrap();
    s.delete_task(&child.id).unwrap();
    s.undo_mark().unwrap();
    assert!(s.subtasks(&parent.id).unwrap().is_empty());
    assert_eq!(s.task(&grand.id).unwrap().parent_id, None);
    assert_eq!(s.task(&grand.id).unwrap().title, "薄暗いじめじめした所");

    assert!(s.undo().unwrap());
    assert_eq!(
        s.subtasks(&parent.id).unwrap(),
        [s.task(&child.id).unwrap()]
    );
    assert_eq!(s.subtasks(&child.id).unwrap(), [s.task(&grand.id).unwrap()]);
    assert_eq!(s.task(&child.id).unwrap().status, Status::Completed);
    assert_eq!(s.task(&grand.id).unwrap().status, Status::Completed);
    assert!(open(&s).is_empty());
    assert_eq!(s.task(&parent.id).unwrap().status, Status::Completed);
}

#[test]
fn a_title_changed_on_both_devices_asks_and_keeps_the_chosen_side() {
    use malakt_core::peer::Selection;
    let mut pc = Store::open_in_memory().unwrap();
    let mut phone = Store::open_in_memory().unwrap();
    let ws = pc.create_workspace(None, "x2ho5rsa").unwrap();
    let t = pc.create_task(Some(&ws.id), &draft("m7bq1wzd")).unwrap();
    phone
        .peer_packet(Selection::Tasks)
        .unwrap()
        .review(pc.peer_packet(Selection::Tasks).unwrap())
        .unwrap()
        .apply(&mut phone, &[])
        .unwrap();
    pc.update_task(&t.id, &draft("c4lr9gux")).unwrap();
    phone.update_task(&t.id, &draft("k8vn3ap2")).unwrap();
    let unanswered = pc
        .peer_packet(Selection::Tasks)
        .unwrap()
        .review(phone.peer_packet(Selection::Tasks).unwrap())
        .unwrap();
    assert!(unanswered.apply(&mut pc, &[]).is_err());
    assert_eq!(pc.task(&t.id).unwrap().title, "c4lr9gux");
    let review = pc
        .peer_packet(Selection::Tasks)
        .unwrap()
        .review(phone.peer_packet(Selection::Tasks).unwrap())
        .unwrap();
    review.apply(&mut pc, &[false]).unwrap();
    assert_eq!(pc.task(&t.id).unwrap().title, "c4lr9gux");
}

#[test]
fn a_deleted_assignee_comes_back_with_its_role_and_done_mark_on_undo_and_leaves_again_on_redo() {
    let mut s = Store::open_in_memory().unwrap();
    let ws = s.create_workspace(None, "u4dr").unwrap();
    let me = s.create_person("m2ct", true).unwrap();
    let guest = s.create_person("v9lg", false).unwrap();
    let mut d = draft("c6hb");
    d.assignee_ids = vec![me.id.clone(), guest.id.clone()];
    let task = s.create_task(Some(&ws.id), &d).unwrap();
    s.set_assignee_roles(
        &task.id,
        &me.id,
        malakt_core::model::Roles::of(&[malakt_core::model::Role::R, malakt_core::model::Role::A]),
    )
    .unwrap();
    let guest_roles =
        malakt_core::model::Roles::of(&[malakt_core::model::Role::R, malakt_core::model::Role::C]);
    s.set_assignee_roles(&task.id, &guest.id, guest_roles)
        .unwrap();
    s.set_assignee_done(&task.id, &guest.id, true).unwrap();
    s.set_task_status(&task.id, Status::InProcess).unwrap();
    s.undo_mark().unwrap();

    s.delete_person(&guest.id).unwrap();
    let left = s.task(&task.id).unwrap();
    assert_eq!(left.assignee_ids, [me.id.clone()]);
    assert_eq!(left.done_count(), (0, 1));

    assert!(s.undo().unwrap());
    let back = s.task(&task.id).unwrap();
    assert_eq!(back.assignee_ids.len(), 2);
    assert_eq!(back.roles_of(&guest.id), Some(guest_roles));
    assert!(back.is_done_by(&guest.id));
    assert!(!back.is_done_by(&me.id));
    assert_eq!(back.done_count(), (1, 2));
    assert_eq!(
        back.roles_of(&me.id),
        Some(malakt_core::model::Roles::of(&[
            malakt_core::model::Role::R,
            malakt_core::model::Role::A,
        ]))
    );

    assert!(s.redo().unwrap());
    let again = s.task(&task.id).unwrap();
    assert_eq!(again.assignee_ids, [me.id.clone()]);
    assert_eq!(again.done_count(), (0, 1));

    assert!(s.undo().unwrap());
    let restored = s.task(&task.id).unwrap();
    assert_eq!(restored.roles_of(&guest.id), Some(guest_roles));
    assert!(restored.is_done_by(&guest.id));
    assert_eq!(restored.done_count(), (1, 2));
    assert_eq!(restored.status, Status::InProcess);
}

#[test]
fn a_rename_after_a_manual_reorder_is_undone_alone_and_the_order_stays() {
    use malakt_core::view::{apply, ListQuery, Sort};

    let mut s = Store::open_in_memory().unwrap();
    let w = s.create_workspace(None, "p3yb").unwrap();
    let a = add_due(&mut s, &w.id, "吾輩は猫である", "2099-03-10");
    let b = add_due(&mut s, &w.id, "名前はまだ無い", "2099-01-05");
    let c = add_due(&mut s, &w.id, "どこで生れたか", "2099-02-01");
    s.undo_mark().unwrap();

    let manual = |s: &Store| -> Vec<String> {
        let tasks = s.tasks(&w.id, &TaskFilter::default()).unwrap();
        let query = ListQuery {
            sort: Sort::Manual,
            ..Default::default()
        };
        apply(&tasks, &query, None)
            .into_iter()
            .map(|i| tasks[i].title.clone())
            .collect()
    };
    assert_eq!(
        manual(&s),
        ["吾輩は猫である", "名前はまだ無い", "どこで生れたか"]
    );

    s.set_task_order(&[c.id.clone(), a.id.clone(), b.id.clone()])
        .unwrap();
    assert_eq!(
        manual(&s),
        ["どこで生れたか", "吾輩は猫である", "名前はまだ無い"]
    );
    s.undo_mark().unwrap();

    let mut renamed = TaskDraft::from(&s.task(&a.id).unwrap());
    renamed.title = "煮て食うという話である".into();
    s.update_task(&a.id, &renamed).unwrap();
    assert_eq!(
        manual(&s),
        ["どこで生れたか", "煮て食うという話である", "名前はまだ無い"]
    );

    assert!(s.undo().unwrap());
    assert_eq!(s.task(&a.id).unwrap().title, "吾輩は猫である");
    assert_eq!(
        manual(&s),
        ["どこで生れたか", "吾輩は猫である", "名前はまだ無い"]
    );

    assert!(s.undo().unwrap());
    assert_eq!(
        manual(&s),
        ["吾輩は猫である", "名前はまだ無い", "どこで生れたか"]
    );
}

#[test]
fn attachments_of_a_deleted_task_read_back_from_another_store_after_undo_and_the_usage_returns() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("d7wr4kqs.db");
    let mut app = Store::open(&path).unwrap();
    let ws = app.create_workspace(None, "吾輩は猫である").unwrap();
    let task = app
        .create_task(Some(&ws.id), &draft("どこで生れたかとんと見当がつかぬ"))
        .unwrap();
    app.add_attachment(
        &task.id,
        None,
        "t5lb8ncx.txt",
        "薄暗いじめじめした所".as_bytes(),
    )
    .unwrap();
    app.add_attachment(
        &task.id,
        None,
        "j2pz6vsa.txt",
        "ニャーニャー泣いていた".as_bytes(),
    )
    .unwrap();
    app.undo_mark().unwrap();
    let before = app.usage().unwrap().attachment_bytes;
    assert!(before > 0);
    let ids: Vec<String> = app
        .attachments(&task.id)
        .unwrap()
        .into_iter()
        .map(|a| a.id)
        .collect();

    app.delete_task(&task.id).unwrap();
    let other = Store::open(&path).unwrap();
    assert!(other.all_tasks().unwrap().is_empty());
    assert_eq!(other.usage().unwrap().attachment_bytes, 0);

    assert!(app.undo().unwrap());
    assert_eq!(other.all_tasks().unwrap().len(), 1);
    let back = other.attachments(&task.id).unwrap();
    assert_eq!(back.len(), 2);
    assert_eq!(
        other.attachment_data(&ids[0]).unwrap(),
        "薄暗いじめじめした所".as_bytes()
    );
    assert_eq!(
        other.attachment_data(&ids[1]).unwrap(),
        "ニャーニャー泣いていた".as_bytes()
    );
    assert_eq!(other.usage().unwrap().attachment_bytes, before);
    assert_eq!(app.usage().unwrap().attachment_bytes, before);
}

#[test]
fn a_version_another_store_writes_survives_an_undo_of_this_store_and_the_numbers_go_on() {
    use malakt_core::artifact::{Kind, Patch};

    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("y4hc1brn.db");
    let mut app = Store::open(&path).unwrap();
    let ws = app.create_workspace(None, "吾輩は猫である").unwrap();
    let task = app
        .create_task(Some(&ws.id), &draft("名前はまだ無い"))
        .unwrap();
    let made = app
        .create_artifact(Some(&task.id), "どこで生れたか", Kind::Markdown, "a\n")
        .unwrap();
    for body in ["a\nb\n", "a\nb\nc\n"] {
        app.update_artifact(
            &made.id,
            &Patch {
                body: Some(body.into()),
                ..Default::default()
            },
        )
        .unwrap();
    }
    app.undo_mark().unwrap();
    assert_eq!(app.artifact_versions(&made.id).unwrap().len(), 3);

    let mut other = Store::open(&path).unwrap();
    other
        .update_artifact(
            &made.id,
            &Patch {
                body: Some("a\nb\nc\nd\n".into()),
                ..Default::default()
            },
        )
        .unwrap();
    let fourth = other.artifact_versions(&made.id).unwrap();
    assert_eq!(fourth.len(), 4);

    app.update_artifact(
        &made.id,
        &Patch {
            title: Some("煮て食うという話".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(app.undo().unwrap());

    let after = app.artifact_versions(&made.id).unwrap();
    assert_eq!(
        after.iter().map(|v| v.n).collect::<Vec<_>>(),
        [6, 5, 4, 3, 2, 1]
    );
    let (fourth_again, _) = app.artifact_version(&made.id, 4).unwrap();
    assert_eq!(fourth_again.body, "a\nb\nc\nd\n");
    assert_eq!(after[1].title, "煮て食うという話");
    assert_eq!(after[0].title, "どこで生れたか");
    assert_eq!(app.artifact(&made.id).unwrap().title, "どこで生れたか");
    assert_eq!(other.artifact_versions(&made.id).unwrap(), after);
}

#[test]
fn an_import_undone_here_keeps_tasks_another_store_added_while_it_ran() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("n8fg3ztw.db");
    let mut source = Store::open_in_memory().unwrap();
    let src_ws = source.create_workspace(None, "名前はまだ無い").unwrap();
    source
        .create_task(Some(&src_ws.id), &draft("何でも薄暗い"))
        .unwrap();
    source
        .create_task(Some(&src_ws.id), &draft("じめじめした所"))
        .unwrap();
    let mut file = Cursor::new(Vec::new());
    archive::export(&source, &mut file).unwrap();

    let mut app = Store::open(&path).unwrap();
    let ws = app.create_workspace(None, "吾輩は猫である").unwrap();
    app.create_task(Some(&ws.id), &draft("ニャーニャー泣いていた"))
        .unwrap();
    app.undo_mark().unwrap();

    let mut other = Store::open(&path).unwrap();
    other
        .create_task(Some(&ws.id), &draft("書生という人間"))
        .unwrap();

    file.set_position(0);
    archive::import(&mut app, &mut file).unwrap();
    assert_eq!(app.all_tasks().unwrap().len(), 4);

    other
        .create_task(Some(&ws.id), &draft("一番獰悪な種族"))
        .unwrap();

    assert!(app.undo().unwrap());
    let all = other.all_tasks().unwrap();
    let mut titles: Vec<String> = all.iter().map(|t| t.title.clone()).collect();
    titles.sort();
    assert_eq!(
        titles,
        ["ニャーニャー泣いていた", "一番獰悪な種族", "書生という人間",]
    );
    assert_eq!(app.all_tasks().unwrap().len(), 3);
}

#[test]
fn a_due_notice_read_then_postponed_and_undone_keeps_its_read_state_and_alerts_once_on_the_restored_day(
) {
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
    let me = s.create_person("m7kx", true).unwrap();
    let mut d = draft("名前はまだ無い");
    d.due = Some("2026-12-24".into());
    d.assignee_ids = vec![me.id.clone()];
    let task = s.create_task(None, &d).unwrap();
    s.undo_mark().unwrap();

    assert_eq!(s.sweep_due_alerts(at("2026-12-24 09:00")).unwrap().made, 1);
    assert_eq!(s.unread_notice_count().unwrap(), 1);
    assert_eq!(s.mark_task_notices_read(&task.id).unwrap(), 1);
    assert_eq!(s.unread_notice_count().unwrap(), 0);

    s.bulk_apply(
        std::slice::from_ref(&task.id),
        &BulkOp::Due(Some("2026-12-25".into())),
    )
    .unwrap();
    assert_eq!(s.sweep_due_alerts(at("2026-12-24 18:00")).unwrap().made, 0);
    assert_eq!(s.unread_notice_count().unwrap(), 0);

    assert!(s.undo().unwrap());
    assert_eq!(s.task(&task.id).unwrap().due.as_deref(), Some("2026-12-24"));
    assert_eq!(s.sweep_due_alerts(at("2026-12-24 18:00")).unwrap().made, 0);
    assert_eq!(s.unread_notice_count().unwrap(), 0);
    let due_notices = s
        .notices(20)
        .unwrap()
        .into_iter()
        .filter(|n| n.kind == NoticeKind::Due && n.task_id.as_deref() == Some(task.id.as_str()))
        .count();
    assert_eq!(due_notices, 1);
}

#[test]
fn a_changed_schedule_template_reaches_only_the_next_round_and_a_turned_off_one_makes_none() {
    use malakt_core::repeat::Rule;
    use malakt_core::schedule::{SchedulePatch, Template};

    let mut s = Store::open_in_memory().unwrap();
    let ws = s.create_workspace(None, "f8rm3k").unwrap();
    let now = "2099-11-27 12:00";
    let rule = Rule::daily("2099-11-27");
    let daily = s
        .create_schedule(Some(&ws.id), "j2vx7c", Some(&rule), now)
        .unwrap();
    let with = |priority: u8, subtasks: &[&str]| SchedulePatch {
        task: Some(Template {
            priority: Some(priority),
            subtasks: subtasks.iter().map(|t| (*t).to_owned()).collect(),
            ..Default::default()
        }),
        ..Default::default()
    };
    let round = |s: &Store, id: &str| {
        let subtasks: Vec<String> = s
            .subtasks(id)
            .unwrap()
            .into_iter()
            .map(|t| t.title)
            .collect();
        (s.task(id).unwrap().priority, subtasks)
    };

    s.update_schedule(&daily.id, &with(1, &["n5tq9w", "y3hb6d"]), now)
        .unwrap();
    let first = s.sweep_schedules("2099-11-28 00:00").unwrap().remove(0);
    let first_round = (1, vec!["n5tq9w".to_owned(), "y3hb6d".to_owned()]);
    assert_eq!(round(&s, &first), first_round);

    s.update_schedule(&daily.id, &with(9, &["y3hb6d"]), "2099-11-28 09:00")
        .unwrap();
    assert_eq!(round(&s, &first), first_round);
    let second = s.sweep_schedules("2099-11-29 00:00").unwrap().remove(0);
    assert_eq!(round(&s, &second), (9, vec!["y3hb6d".to_owned()]));
    assert_eq!(round(&s, &first), first_round);

    let switch = |enabled: bool| SchedulePatch {
        enabled: Some(enabled),
        ..Default::default()
    };
    s.update_schedule(&daily.id, &switch(false), "2099-11-29 09:00")
        .unwrap();
    assert!(s.sweep_schedules("2099-11-30 00:00").unwrap().is_empty());
    s.update_schedule(&daily.id, &switch(true), "2099-11-30 09:00")
        .unwrap();
    let third = s.sweep_schedules("2099-12-01 00:00").unwrap();
    assert_eq!(third.len(), 1);
    assert_eq!(round(&s, &third[0]), (9, vec!["y3hb6d".to_owned()]));
}

#[test]
fn a_notice_expires_after_its_kept_days_while_the_completed_task_and_its_history_stay() {
    let mut s = Store::open_in_memory().unwrap();
    let ws = s.create_workspace(None, "k4vn8rtc").unwrap();
    let task = s
        .create_task(Some(&ws.id), &draft("名前はまだ無い"))
        .unwrap();
    s.add_comment(&task.id, None, "どこで生れたかとんと見当がつかぬ")
        .unwrap();
    s.set_task_status(&task.id, Status::Completed).unwrap();
    let history = s.changes(&task.id).unwrap().len();
    assert!(history > 0);

    s.set_notice_keep(malakt_core::notice::NoticeKeep::Day)
        .unwrap();
    assert!(s
        .add_fault_notice("ニャーニャー泣いていた事だけは記憶している")
        .unwrap());
    let made = s.notices(10).unwrap()[0].created_at / 1000;

    let early = s.expire_notices(made + 12 * 3600).unwrap();
    assert_eq!(early.deleted, 0);
    assert_eq!(s.notices(10).unwrap().len(), 1);

    let late = s.expire_notices(made + 2 * 86_400).unwrap();
    assert_eq!(late.deleted, 1);
    assert!(s.notices(10).unwrap().is_empty());
    assert_eq!(late.next, made + 2 * 86_400 + 86_400);

    let kept = s.task(&task.id).unwrap();
    assert_eq!(kept.status, Status::Completed);
    assert_eq!(s.comments(&task.id).unwrap().len(), 1);
    assert_eq!(s.changes(&task.id).unwrap().len(), history);
}

#[test]
fn a_server_event_is_not_taken_in_as_a_task_while_a_local_task_goes_out_once_and_the_event_stays() {
    use malakt_caldav::http::Found;
    use malakt_caldav::memory::Memory;

    const CAL: &str = "/q7xk/cal/";
    const ME: &str = "https://r4tn.example/u/h2mv";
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
    let ws = s.create_workspace(None, "n5ra").unwrap();
    s.link_caldav_calendar(&cal.id, Some(&ws.id)).unwrap();

    let mut server = Memory::new();
    let event = format!("{CAL}e1.ics");
    server.edit(
        &event,
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//k9sv//EN\r\nBEGIN:VEVENT\r\nUID:e1\r\nSUMMARY:x8kd\r\nDTSTART;VALUE=DATE:20261201\r\nDTEND;VALUE=DATE:20261202\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
    );
    let sync = |s: &mut Store, server: &mut Memory| {
        let input = s.caldav_input(&account.id).unwrap();
        let out = malakt_caldav::sync(server, &input);
        assert!(out.errors.is_empty(), "{:?}", out.errors);
        let applied = s.apply_caldav(&account.id, &out).unwrap();
        assert!(applied.errors.is_empty(), "{:?}", applied.errors);
    };
    let titles = |s: &Store| {
        let mut titles: Vec<String> = s
            .tasks(ws.id.as_str(), &Default::default())
            .unwrap()
            .into_iter()
            .map(|t| t.title)
            .collect();
        titles.sort();
        titles
    };

    sync(&mut s, &mut server);
    assert!(titles(&s).is_empty());

    s.create_task(Some(&ws.id), &TaskDraft::titled("m2vb"))
        .unwrap();
    sync(&mut s, &mut server);
    assert_eq!(titles(&s), ["m2vb"]);
    let sent: Vec<_> = server
        .objects
        .values()
        .filter(|(_, ics)| ics.contains("SUMMARY:m2vb"))
        .collect();
    assert_eq!(sent.len(), 1);
    assert!(server.objects[&event].1.contains("BEGIN:VEVENT"));
    assert!(!server.objects[&event].1.contains("VTODO"));

    sync(&mut s, &mut server);
    assert_eq!(titles(&s), ["m2vb"]);
    assert_eq!(
        server
            .objects
            .values()
            .filter(|(_, ics)| ics.contains("SUMMARY:m2vb"))
            .count(),
        1
    );
    assert!(!server
        .objects
        .values()
        .any(|(_, ics)| ics.contains("SUMMARY:x8kd") && ics.contains("VTODO")));
}
