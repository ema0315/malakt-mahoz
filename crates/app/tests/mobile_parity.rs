use std::collections::BTreeSet;
use std::path::Path;

const PHONES_JOINED_TO_THE_DESKTOP: &[&str] = &[
    "add_phone",
    "phone_used",
    "phones",
    "remove_phone",
    "set_phone_can_edit",
];

const CHANGES_FROM_OTHER_WINDOWS: &[&str] = &[
    "data_version",
    "task_changes",
    "tasks_version",
    "total_changes",
];

const BROWSER_EXTENSIONS: &[&str] = &["change_setting"];

const SETTINGS_OF_OLD_DESKTOP_VERSIONS: &[&str] = &["setting_keys"];

const NOT_SHOWN_ON_THE_DESKTOP: &[&str] = &["listed_open_counts", "usage"];

const DONE_ON_THE_PHONE_BY: &[(&str, &str)] = &[
    ("claim_routine", "finish_due_routine"),
    ("comments_changed_since", "add_comment"),
    ("comments_imported", "add_comment"),
    ("comments_written_since", "add_comment"),
    ("due_alert_basis", "sweep_due_alerts"),
    ("latest_comment_time", "add_comment"),
    ("latest_comment_written", "add_comment"),
    ("reminder_links", "sync_agenda"),
    ("reminder_snapshot", "sync_agenda"),
    ("reminders_enabled", "agenda_places"),
    ("replace_reminder_links", "sync_agenda"),
    ("routine_due", "all_routines"),
    ("run_routine_now", "finish_due_routine"),
    ("set_actor", "acting"),
    ("set_reminders_enabled", "sync_agenda"),
    ("set_task_status", "update_task"),
    ("sweep_due_alerts_of", "sweep_due_alerts"),
    ("workspace_settings", "task_defaults"),
];

const NOT_ON_THE_PHONE_YET: &[&str] = &[
    "forget_in_memory",
    "mark_notices_delivered",
    "undelivered_notices",
];

fn sources(dir: &Path, out: &mut String) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|kind| kind == "rs") {
            let text = std::fs::read_to_string(&path).unwrap();
            let code = text.split("#[cfg(test)]\nmod ").next().unwrap_or_default();
            out.push_str(code);
        }
    }
}

fn read(dir: &str) -> String {
    let mut out = String::new();
    sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join(dir), &mut out);
    out
}

fn operations(core: &str) -> BTreeSet<&str> {
    let mut found = BTreeSet::new();
    let mut store = false;
    for line in core.lines() {
        if line.starts_with("impl") {
            store = line == "impl Store {";
        }
        let Some(rest) = line.strip_prefix("    pub fn ").filter(|_| store) else {
            continue;
        };
        found.extend(rest.split(['(', '<']).next());
    }
    found
}

fn uses(code: &str, name: &str) -> bool {
    [".", "Store::"]
        .iter()
        .any(|before| code.contains(&format!("{before}{name}(")))
}

#[test]
fn what_the_desktop_does_with_the_data_is_done_on_the_phone() {
    let (core, desktop, phone) = (read("../core/src"), read("src"), read("../mobile/src"));
    let missing: BTreeSet<&str> = operations(&core)
        .into_iter()
        .filter(|name| uses(&desktop, name) && !uses(&phone, name))
        .collect();
    let known: BTreeSet<&str> = [
        PHONES_JOINED_TO_THE_DESKTOP,
        CHANGES_FROM_OTHER_WINDOWS,
        BROWSER_EXTENSIONS,
        SETTINGS_OF_OLD_DESKTOP_VERSIONS,
        NOT_SHOWN_ON_THE_DESKTOP,
        NOT_ON_THE_PHONE_YET,
    ]
    .concat()
    .into_iter()
    .chain(DONE_ON_THE_PHONE_BY.iter().map(|(name, _)| *name))
    .collect();
    let new: Vec<_> = missing.difference(&known).collect();
    assert!(new.is_empty(), "スマホ版にない操作: {new:?}");
    let old: Vec<_> = known.difference(&missing).collect();
    assert!(old.is_empty(), "一覧から外す操作: {old:?}");
    for (name, by) in DONE_ON_THE_PHONE_BY {
        assert!(uses(&phone, by), "スマホ版で {name} の代わりの {by} がない");
    }
}
