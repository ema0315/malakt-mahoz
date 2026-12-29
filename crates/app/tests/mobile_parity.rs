use std::collections::BTreeSet;
use std::path::Path;

const PHONES_JOINED_TO_THE_DESKTOP: &[&str] = &[
    "add_phone",
    "phone_used",
    "phones",
    "remove_phone",
    "set_phone_can_edit",
];

const PROFILES_HELD_BY_A_PHONE_ON_THE_DESKTOP: &[&str] =
    &["follow_holder", "holder", "lent", "unsent"];

const CHANGES_FROM_OTHER_WINDOWS: &[&str] = &[
    "kept_filters",
    "task_changes",
    "tasks_version",
    "total_changes",
];

const BROWSER_EXTENSIONS: &[&str] = &["change_setting"];

const SETTINGS_OF_OLD_DESKTOP_VERSIONS: &[&str] = &["setting_keys"];

const NOT_SHOWN_ON_THE_DESKTOP: &[&str] = &["listed_open_counts", "usage"];

const TUTORIAL_NOT_YET_ON_THE_PHONE: &[&str] = &["save_tutorial", "tutorial", "tutorial_counts"];

const DONE_ON_THE_PHONE_BY: &[(&str, &str)] = &[
    ("ai_skill", "ai_skills"),
    ("all_routines", "next_routine"),
    ("catch_rule", "catch_rules"),
    ("claim_routine_unless", "finish_due_routine"),
    ("comments_changed_since", "add_comment"),
    ("comments_imported", "add_comment"),
    ("comments_written_since", "add_comment"),
    ("expire_notices", "beat"),
    ("latest_comment_time", "add_comment"),
    ("latest_comment_written", "add_comment"),
    ("put_fault_notice", "add_fault_notice"),
    ("reminder_links", "sync_agenda"),
    ("reminder_snapshot", "sync_agenda"),
    ("reminders_enabled", "agenda_places"),
    ("replace_reminder_links", "sync_agenda"),
    ("routine_due", "next_routine"),
    ("run_routine_now", "take_asked_routine"),
    ("set_actor", "acting"),
    ("set_reminders_enabled", "sync_agenda"),
    ("sweep_repeats", "make_due_tasks"),
    ("take_check_in", "begin_check_in"),
    ("take_reminder_turns", "sync_agenda"),
];

const DONE_IN_SHARED_CODE: &[(&str, &str, &[&str])] = &[
    (
        "../ai/src/runs.rs",
        "runs::repeat(",
        &["fail_repeat_ai", "finish_repeat_ai", "take_repeat_ai"],
    ),
    ("../core/src/catch/missed.rs", "missed(", &["file_path"]),
    (
        "../core/src/put.rs",
        "put::drop(",
        &[
            "delete_ai_skill",
            "delete_catch_rule",
            "delete_routine",
            "delete_schedule",
        ],
    ),
];

fn sources(dir: &Path, out: &mut String) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|kind| kind == "rs") {
            out.push_str(&without_tests(&path));
        }
    }
}

fn without_tests(file: &Path) -> String {
    let text = std::fs::read_to_string(file).unwrap().replace("\r\n", "\n");
    let code = text.split("#[cfg(test)]\nmod ").next();
    code.unwrap_or_default().to_owned()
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

fn calls(code: &str) -> BTreeSet<&str> {
    code.match_indices('(')
        .filter_map(|(at, _)| {
            let head = &code[..at];
            let before = head.trim_end_matches(|c: char| c.is_ascii_alphanumeric() || c == '_');
            (before.ends_with('.') || before.ends_with("Store::")).then(|| &head[before.len()..])
        })
        .collect()
}

#[test]
fn what_the_desktop_does_with_the_data_is_done_on_the_phone() {
    let (core, desktop) = (read("../core/src"), read("src"));
    let phone = read("../screens/src") + &read("../mobile/src");
    let desktop = desktop.replace("this.", "").replace("self.", "");
    let (on_desktop, on_phone) = (calls(&desktop), calls(&phone));
    let missing: BTreeSet<&str> = operations(&core)
        .into_iter()
        .filter(|name| on_desktop.contains(name) && !on_phone.contains(name))
        .collect();
    let known: BTreeSet<&str> = [
        PHONES_JOINED_TO_THE_DESKTOP,
        PROFILES_HELD_BY_A_PHONE_ON_THE_DESKTOP,
        CHANGES_FROM_OTHER_WINDOWS,
        BROWSER_EXTENSIONS,
        SETTINGS_OF_OLD_DESKTOP_VERSIONS,
        NOT_SHOWN_ON_THE_DESKTOP,
        TUTORIAL_NOT_YET_ON_THE_PHONE,
    ]
    .concat()
    .into_iter()
    .chain(DONE_ON_THE_PHONE_BY.iter().map(|(name, _)| *name))
    .chain(
        DONE_IN_SHARED_CODE
            .iter()
            .flat_map(|(_, _, names)| names.iter().copied()),
    )
    .collect();
    let new: Vec<_> = missing.difference(&known).collect();
    assert!(new.is_empty(), "スマホ版にない操作: {new:?}");
    let old: Vec<_> = known.difference(&missing).collect();
    assert!(old.is_empty(), "一覧から外す操作: {old:?}");
    for (name, by) in DONE_ON_THE_PHONE_BY {
        assert!(
            on_phone.contains(by),
            "スマホ版で {name} の代わりの {by} がない"
        );
    }
    for (file, call, names) in DONE_IN_SHARED_CODE {
        assert!(phone.contains(call), "スマホ版が {call} を呼んでいない");
        let shared = without_tests(&Path::new(env!("CARGO_MANIFEST_DIR")).join(file));
        let in_shared = calls(&shared);
        for name in *names {
            assert!(in_shared.contains(name), "{file} に {name} がない");
        }
    }
}
