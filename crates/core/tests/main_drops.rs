use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.githooks/main-drops")
}

struct Repo {
    dir: tempfile::TempDir,
}

const SETTINGS: [(&str, &str); 6] = [
    ("user.name", "t"),
    ("user.email", "t@ij8nrifm.example"),
    ("maintenance.auto", "false"),
    ("gc.auto", "0"),
    ("core.fsync", "none"),
    ("core.hooksPath", "/dev/null"),
];

const HOOK_GIT_ENV: [&str; 7] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_PREFIX",
];

fn clean(program: &str) -> Command {
    let mut command = Command::new(program);
    for key in HOOK_GIT_ENV {
        command.env_remove(key);
    }
    command
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_COUNT", SETTINGS.len().to_string());
    for (at, (key, value)) in SETTINGS.iter().enumerate() {
        command
            .env(format!("GIT_CONFIG_KEY_{at}"), key)
            .env(format!("GIT_CONFIG_VALUE_{at}"), value);
    }
    command
}

impl Repo {
    fn new() -> Self {
        let repo = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        repo.git(&["init", "-q", "--template=", "-b", "main"], 0);
        repo
    }

    fn git(&self, args: &[&str], at: u64) -> Output {
        let date = format!("@{at} +0000");
        let out = clean("git")
            .current_dir(self.dir.path())
            .args(args)
            .env("GIT_AUTHOR_DATE", &date)
            .env("GIT_COMMITTER_DATE", &date)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        out
    }

    fn write(&self, file: &str, lines: &[&str]) {
        let mut text = lines.join("\n");
        text.push('\n');
        std::fs::write(self.dir.path().join(file), text).unwrap();
    }

    fn commit(&self, at: u64) {
        self.git(&["add", "-A"], at);
        self.git(&["commit", "-q", "-m", "c"], at);
    }

    fn branch(&self, name: &str) {
        let git = self.dir.path().join(".git");
        let head = std::fs::read_to_string(git.join("HEAD")).unwrap();
        let from = head.trim().strip_prefix("ref: ").unwrap();
        std::fs::copy(git.join(from), git.join("refs/heads").join(name)).unwrap();
        std::fs::write(git.join("HEAD"), format!("ref: refs/heads/{name}\n")).unwrap();
    }

    fn check(&self, envs: &[(&str, &str)]) -> Option<String> {
        let out = clean("sh")
            .arg(script())
            .current_dir(self.dir.path())
            .env("MALAKT_MAIN", "main")
            .env("MALAKT_STACK", "")
            .env_remove("MALAKT_MAIN_DROPS")
            .envs(envs.iter().copied())
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        match out.status.code() {
            Some(0) => None,
            Some(1) => Some(err),
            code => panic!("{code:?}: {err}"),
        }
    }
}

const OLD: &str = "let old_line = from_the_start();";
const ADDED: &str = "let added_on_main = important_feature();";

fn branch_after_main_moved() -> Repo {
    let repo = Repo::new();
    repo.write("a.rs", &["fn a() {", "    ", OLD, "}"]);
    repo.commit(1000);
    repo.write("a.rs", &["fn a() {", "    ", OLD, "    ", ADDED, "}"]);
    repo.commit(3000);
    repo.branch("work");
    repo
}

#[test]
fn a_branch_that_drops_a_line_main_added_after_it_started_is_stopped() {
    let repo = branch_after_main_moved();
    repo.write("a.rs", &["fn a() {", "    ", OLD, "}"]);
    repo.write("b.rs", &["fn b() {}"]);
    repo.commit(2000);
    let err = repo.check(&[]).expect("main 中で一番獰悪な種族であったそ");
    assert!(err.contains(ADDED), "{err}");
    assert!(err.contains("a.rs"), "{err}");
    assert!(!err.contains(OLD), "{err}");
    assert_eq!(repo.check(&[("MALAKT_MAIN_DROPS", "ok")]), None);
}

#[test]
fn dropping_lines_main_had_before_the_branch_started_is_allowed() {
    let repo = branch_after_main_moved();
    repo.write("a.rs", &["fn a() {", "    ", ADDED, "}"]);
    repo.commit(2000);
    assert_eq!(repo.check(&[]), None);
}

#[test]
fn moving_a_line_main_added_is_allowed() {
    let repo = branch_after_main_moved();
    repo.write("a.rs", &[ADDED, "fn a() {", "    ", OLD, "}"]);
    repo.commit(2000);
    assert_eq!(repo.check(&[]), None);
}

#[test]
fn changing_lines_added_by_main_after_the_branch_is_up_to_date_is_allowed() {
    let repo = branch_after_main_moved();
    repo.write("a.rs", &["fn a() {", "    ", OLD, "}"]);
    repo.commit(4000);
    assert_eq!(repo.check(&[]), None);
}

#[test]
fn a_branch_without_its_own_commits_passes() {
    let repo = branch_after_main_moved();
    assert_eq!(repo.check(&[]), None);
}

#[test]
fn a_branch_that_drops_a_line_the_stack_added_after_it_started_is_stopped() {
    let repo = branch_after_main_moved();
    let stacked = "let added_on_the_stack = other_feature();";
    repo.branch("stack-0a1b2c3d");
    repo.write("c.rs", &["fn c() {", stacked, "}"]);
    repo.commit(5000);
    repo.branch("later");
    repo.write("c.rs", &["fn c() {", "}"]);
    repo.commit(4000);
    assert_eq!(repo.check(&[]), None);
    let err = repo
        .check(&[("MALAKT_STACK", "stack-0a1b2c3d")])
        .expect("吾輩は猫である");
    assert!(err.contains(stacked), "{err}");
}
