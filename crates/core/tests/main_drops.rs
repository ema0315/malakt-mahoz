//! push の前の確認（`.githooks/main-drops`）が、main に載せ直したときの衝突の解き方で
//! 先にマージされた行を消したブランチを止め、ふつうの変更は止めないことを確かめる。

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.githooks/main-drops")
}

/// テストのためのリポジトリ。コミットの時刻を決めて作る。
struct Repo {
    dir: tempfile::TempDir,
}

/// フックから走らせたときに git が渡す、今のリポジトリを指す環境変数。残すと、テストの git が
/// テストのリポジトリでなく、フックを走らせたリポジトリ（ワークツリーなら共有の設定まで）を書き換える。
const HOOK_GIT_ENV: [&str; 7] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_PREFIX",
];

/// フックの中の git の環境変数を外したコマンド。
fn clean(program: &str) -> Command {
    let mut command = Command::new(program);
    for key in HOOK_GIT_ENV {
        command.env_remove(key);
    }
    command
}

impl Repo {
    fn new() -> Self {
        let repo = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        repo.git(&["init", "-q", "-b", "main"], 0);
        repo
    }

    fn git(&self, args: &[&str], at: u64) -> Output {
        let date = format!("@{at} +0000");
        let out = clean("git")
            .current_dir(self.dir.path())
            .args(["-c", "user.name=t", "-c", "user.email=t@ij8nrifm.example"])
            .args([
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=/dev/null",
            ])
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

    /// 確かめる。止めたら、止めた文を返す。
    fn check(&self, envs: &[(&str, &str)]) -> Option<String> {
        let out = clean("sh")
            .arg(script())
            .current_dir(self.dir.path())
            .env("MALAKT_MAIN", "main")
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

/// main の最初のコミット（時刻 1000）から、ブランチを書き始める（時刻 2000）。
/// その間に、main に `ADDED` の行が入る（時刻 3000）。ブランチを main に載せ直した形を返す。
fn branch_after_main_moved() -> Repo {
    let repo = Repo::new();
    repo.write("a.rs", &["fn a() {", "    ", OLD, "}"]);
    repo.commit(1000);
    repo.write("a.rs", &["fn a() {", "    ", OLD, "    ", ADDED, "}"]);
    repo.commit(3000);
    repo.git(&["checkout", "-q", "-b", "work"], 3000);
    repo
}

#[test]
fn a_branch_that_drops_a_line_main_added_after_it_started_is_stopped() {
    let repo = branch_after_main_moved();
    // 衝突を解くときに、自分の古い形（ADDED のない形）で上書きした
    repo.write("a.rs", &["fn a() {", "    ", OLD, "}"]);
    repo.write("b.rs", &["fn b() {}"]);
    repo.commit(2000);
    let err = repo.check(&[]).expect("main とわが国全土にわたつて自由の");
    assert!(err.contains(ADDED), "{err}");
    assert!(err.contains("a.rs"), "{err}");
    assert!(!err.contains(OLD), "{err}");
    // わざと消したときは、印を付けて通せる
    assert_eq!(repo.check(&[("MALAKT_MAIN_DROPS", "ok")]), None);
}

#[test]
fn dropping_lines_main_had_before_the_branch_started_is_allowed() {
    let repo = branch_after_main_moved();
    // ブランチを書き始める前からあった行を消すのは、ふつうの変更
    repo.write("a.rs", &["fn a() {", "    ", ADDED, "}"]);
    repo.commit(2000);
    assert_eq!(repo.check(&[]), None);
}

#[test]
fn moving_a_line_main_added_is_allowed() {
    let repo = branch_after_main_moved();
    // 新しい行を、同じファイルのほかの場所へ動かした（字下げも変えた）
    repo.write("a.rs", &[ADDED, "fn a() {", "    ", OLD, "}"]);
    repo.commit(2000);
    assert_eq!(repo.check(&[]), None);
}

#[test]
fn changing_lines_added_by_main_after_the_branch_is_up_to_date_is_allowed() {
    let repo = branch_after_main_moved();
    // main に入ったあとで書き始めたブランチなら、その行を変えるのはふつうの変更
    repo.write("a.rs", &["fn a() {", "    ", OLD, "}"]);
    repo.commit(4000);
    assert_eq!(repo.check(&[]), None);
}

#[test]
fn a_branch_without_its_own_commits_passes() {
    let repo = branch_after_main_moved();
    assert_eq!(repo.check(&[]), None);
}
