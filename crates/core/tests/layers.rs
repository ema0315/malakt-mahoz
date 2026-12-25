use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

struct Rule {
    name: &'static str,
    places: &'static [&'static str],
    goes_to: &'static str,
    words: &'static [&'static str],
    allowed: &'static [(&'static str, usize)],
}

const SCREENS: [&str; 6] = [
    "crates/app/src",
    "crates/tui/src",
    "crates/mobile/src/screen.rs",
    "crates/mobile/src/screen",
    "crates/mobile/ios",
    "crates/mobile/android/src/main",
];

const TYPES_ONLY: [&str; 2] = ["wry::http::", "malakt_caldav::http::Discovery"];

const NETWORK: Rule = Rule {
    name: "通信",
    places: &SCREENS,
    goes_to: "crates/ai か crates/core",
    words: &[
        "ureq::",
        "reqwest::",
        "TcpStream::",
        "TcpListener::",
        "UdpSocket::",
        "http::",
        "wire::body(",
        "wire::parse(",
        "URLSession(",
        "URLSession.",
        "NWConnection(",
        "import Network",
        "HttpURLConnection",
        "openConnection(",
        "okhttp3.",
        "java.net.Socket",
    ],
    allowed: &[
        ("crates/app/src/ai.rs", 13),
        ("crates/app/src/artifact_net.rs", 1),
        ("crates/app/src/favicon.rs", 4),
        ("crates/app/src/ipc/host.rs", 2),
        (
            "crates/mobile/android/src/main/kotlin/app/malakt/mobile/Browser.kt",
            1,
        ),
        ("crates/mobile/ios/Browser.swift", 1),
        ("crates/tui/src/bot.rs", 4),
    ],
};

const CHATS: Rule = Rule {
    name: "会話の保存",
    places: &SCREENS,
    goes_to: "crates/core",
    words: &[
        "\"ai.chat\"",
        "\"ai.chat.",
        "\"ai.chats\"",
        "\"ai.threads\"",
        "CHAT_SETTING",
        "CHATS_SETTING",
        "THREADS_SETTING",
        "chat_key(",
    ],
    allowed: &[("crates/app/src/ai.rs", 18)],
};

const SAVES: Rule = Rule {
    name: "タスクとワークスペースの直接の保存",
    places: &[
        "crates/app/src",
        "crates/tui/src",
        "crates/mobile/src",
        "crates/mobile/ios",
        "crates/mobile/android/src/main",
    ],
    goes_to: "crates/core/src/act.rs の Act",
    words: &[
        ".add_comment(",
        ".add_comment_with(",
        ".add_task_in(",
        ".bulk_apply(",
        ".comment_with_status(",
        ".create_local_person(",
        ".create_person(",
        ".create_task(",
        ".create_task_shown(",
        ".create_workspace(",
        ".delete_comment(",
        ".delete_person(",
        ".delete_task(",
        ".delete_workspace(",
        ".import_batch(",
        ".link_task(",
        ".move_task(",
        ".move_workspace(",
        ".place_workspace(",
        ".remember_quick(",
        ".rename_workspace(",
        ".save_workspace_settings(",
        ".set_assignee_done(",
        ".set_assignee_roles(",
        ".set_comment_pinned(",
        ".set_comment_resolved(",
        ".set_person_workspaces(",
        ".set_primary_workspace(",
        ".set_repeat(",
        ".set_repeat_ai(",
        ".set_status_as(",
        ".set_task_alerts(",
        ".set_task_defaults(",
        ".set_task_order(",
        ".set_task_pr(",
        ".set_task_status(",
        ".set_workspace_date(",
        ".set_workspace_icon(",
        ".set_workspace_time_basis(",
        ".share_person(",
        ".unlink_task(",
        ".update_comment(",
        ".update_person(",
        ".update_task(",
    ],
    allowed: &[
        ("crates/app/src/ai.rs", 2),
        ("crates/app/src/ai_tools.rs", 1),
        ("crates/app/src/pr_times.rs", 1),
        ("crates/app/src/reminders.rs", 1),
        ("crates/mobile/src/native/chat.rs", 2),
        ("crates/mobile/src/native/chat/answer.rs", 1),
        ("crates/mobile/src/native/chat/app_tools.rs", 1),
        ("crates/mobile/src/native/chat/jobs.rs", 2),
        ("crates/mobile/src/native/earlier.rs", 1),
        ("crates/mobile/src/stage.rs", 2),
    ],
};

const PHONE: Rule = Rule {
    name: "スマホの crate の利用",
    places: &SCREENS,
    goes_to: "crates/core か crates/ai",
    words: &["malakt_mobile::"],
    allowed: &[
        ("crates/app/src/ai.rs", 1),
        ("crates/app/src/catch.rs", 1),
        ("crates/app/src/devices.rs", 1),
        ("crates/app/src/here.rs", 1),
        ("crates/app/src/lib.rs", 2),
        ("crates/app/src/remote.rs", 5),
        ("crates/app/src/remote/agent.rs", 1),
        ("crates/app/src/remote/live.rs", 1),
        ("crates/app/src/remote/mind.rs", 1),
        ("crates/app/src/remote/near.rs", 1),
        ("crates/app/src/remote/screen.rs", 1),
        ("crates/app/src/remote/shelf.rs", 1),
        ("crates/app/src/remote/switches.rs", 1),
        ("crates/app/src/remote/talk.rs", 2),
        ("crates/app/src/remote/ties.rs", 2),
        ("crates/app/src/remote/tool.rs", 1),
        ("crates/app/src/studio.rs", 1),
    ],
};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn count(text: &str, word: &str) -> usize {
    let joins = |c: char| c.is_alphanumeric() || c == '_';
    text.match_indices(word)
        .filter(|(at, _)| {
            !word.starts_with(joins) || !text[..*at].chars().next_back().is_some_and(joins)
        })
        .count()
}

fn of_the_store(text: &str) -> String {
    text.replace("this.", "").replace("self.", "")
}

fn without_tests(text: &str) -> String {
    let mut kept = String::new();
    let mut lines = text.lines().peekable();
    while let Some(line) = lines.next() {
        let opens_tests = line == "#[cfg(test)]"
            && lines
                .peek()
                .is_some_and(|next| next.starts_with("mod ") && next.ends_with('{'));
        if opens_tests {
            lines.by_ref().find(|line| *line == "}");
        } else {
            kept.push_str(line);
            kept.push('\n');
        }
    }
    kept
}

fn sources(at: &Path, found: &mut Vec<PathBuf>) {
    if at.is_dir() {
        for entry in std::fs::read_dir(at).unwrap() {
            sources(&entry.unwrap().path(), found);
        }
        return;
    }
    let source = at
        .extension()
        .is_some_and(|ext| ext == "rs" || ext == "swift" || ext == "kt");
    if source && !at.ends_with("tests.rs") {
        found.push(at.to_owned());
    }
}

fn uses(rule: &Rule) -> BTreeMap<String, usize> {
    let mut files = Vec::new();
    for screen in rule.places {
        let at = root().join(screen);
        assert!(at.exists(), "{screen} がありません");
        sources(&at, &mut files);
    }
    files
        .iter()
        .filter_map(|file| {
            let mut text = without_tests(&std::fs::read_to_string(file).unwrap());
            for types in TYPES_ONLY {
                text = text.replace(types, "");
            }
            text = of_the_store(&text);
            let n = rule.words.iter().map(|word| count(&text, word)).sum();
            let name = file.strip_prefix(root()).unwrap().to_string_lossy();
            (n > 0).then(|| (name.replace('\\', "/"), n))
        })
        .collect()
}

fn check(rule: &Rule) {
    let found = uses(rule);
    let allowed: BTreeMap<String, usize> = rule
        .allowed
        .iter()
        .map(|(file, n)| (file.to_string(), *n))
        .collect();
    let files: BTreeSet<&String> = found.keys().chain(allowed.keys()).collect();
    let wrong: Vec<String> = files
        .into_iter()
        .filter_map(|file| {
            let now = found.get(file).copied().unwrap_or_default();
            let max = allowed.get(file).copied().unwrap_or_default();
            match now.cmp(&max) {
                std::cmp::Ordering::Equal => None,
                std::cmp::Ordering::Greater => Some(format!(
                    "{file}: {max} から {now} に増えました。{} に移してください",
                    rule.goes_to
                )),
                std::cmp::Ordering::Less => Some(format!(
                    "{file}: {max} から {now} に減りました。表の数を {now} に下げてください（0 なら行を消す）"
                )),
            }
        })
        .collect();
    assert!(
        wrong.is_empty(),
        "画面の{}（crates/core/tests/layers.rs の表）\n{}",
        rule.name,
        wrong.join("\n")
    );
}

fn needed_by(package: &str) -> BTreeSet<String> {
    let lock = std::fs::read_to_string(root().join("Cargo.lock")).unwrap();
    let mut needs: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for entry in lock.replace('\r', "").split("[[package]]\n").skip(1) {
        let name = entry
            .lines()
            .find_map(|line| line.strip_prefix("name = \"")?.strip_suffix('"'))
            .unwrap();
        needs.entry(name.to_owned()).or_default().extend(
            entry
                .lines()
                .filter_map(|line| line.strip_prefix(" \"")?.strip_suffix("\","))
                .map(|need| need.split(' ').next().unwrap().to_owned()),
        );
    }
    let mut seen = BTreeSet::new();
    let mut left = vec![package.to_owned()];
    while let Some(next) = left.pop() {
        for need in &needs[&next] {
            if seen.insert(need.clone()) {
                left.push(need.clone());
            }
        }
    }
    seen
}

#[test]
fn screens_do_not_gain_network_code() {
    check(&NETWORK);
}

#[test]
fn screens_do_not_gain_chat_storage_code() {
    check(&CHATS);
}

#[test]
fn screens_do_not_gain_direct_saves_of_tasks_and_workspaces() {
    check(&SAVES);
}

#[test]
fn desktop_and_terminal_do_not_gain_uses_of_the_phone_crate() {
    check(&PHONE);
}

#[test]
fn the_phone_crate_is_a_dependency_only_while_it_is_used() {
    let used = uses(&PHONE);
    for (package, dir) in [
        ("malakt-mahoz", "crates/app/"),
        ("malakt-tui", "crates/tui/"),
    ] {
        assert_eq!(
            needed_by(package).contains("malakt-mobile"),
            used.keys().any(|file| file.starts_with(dir)),
            "{package}"
        );
    }
}

#[test]
fn shared_crates_do_not_depend_on_screens() {
    for package in ["malakt-core", "malakt-ai"] {
        let screens: Vec<String> = needed_by(package)
            .into_iter()
            .filter(|need| {
                need.starts_with("gpui")
                    || [
                        "malakt-mahoz",
                        "malakt-mobile",
                        "malakt-tui",
                        "ratatui",
                        "wry",
                    ]
                    .contains(&need.as_str())
            })
            .collect();
        assert!(screens.is_empty(), "{package}: {screens:?}");
    }
    assert!(needed_by("malakt-mahoz").contains("gpui-kit"));
}

#[test]
fn the_check_counts_words_outside_tests() {
    let code = "use malakt_ai::http::get;\nfn a() {\n    mcp_http::start();\n    http::get();\n}\n\n#[cfg(test)]\nmod tests {\n    fn b() {\n        http::get();\n    }\n}\n\nfn c() {\n    http::get();\n}\n";
    assert_eq!(count(&without_tests(code), "http::"), 3);
    let saves = "this.rename_workspace(id, cx);\nself.store.rename_workspace(id, name);\n";
    assert_eq!(count(&of_the_store(saves), ".rename_workspace("), 1);
    assert_eq!(count("format!(\"ai.chat.{id}\")", "\"ai.chat."), 1);
    assert_eq!(count("OLD_CHAT_SETTING, CHAT_SETTING", "CHAT_SETTING"), 1);
}
