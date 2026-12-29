#[path = "common/executable.rs"]
mod executable;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn hook(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.githooks")
        .join(name)
}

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
}

fn result(out: Output) -> Option<String> {
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    match out.status.code() {
        Some(0) => None,
        Some(1) => Some(err),
        code => panic!("{code:?}: {err}"),
    }
}

fn commit_msg(message: &str) -> Option<String> {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("COMMIT_EDITMSG");
    std::fs::write(&file, message).unwrap();
    result(
        clean("sh")
            .arg(hook("commit-msg"))
            .arg(&file)
            .current_dir(dir.path())
            .output()
            .unwrap(),
    )
}

#[test]
fn a_one_line_message_is_committed() {
    assert_eq!(commit_msg("q7xk2mvp\n"), None);
    assert_eq!(
        commit_msg("たから別段、種族であったそうだこの書生というのは時々我々を捕\n"),
        None
    );
}

#[test]
fn a_message_with_a_body_is_stopped_and_the_extra_lines_are_shown() {
    let err = commit_msg("q7xk2mvp\n\nr4ny8zqa\nw2hd6tke\n").expect("q7xk2mvp");
    assert!(err.contains("1 行だけ"), "{err}");
    assert!(err.contains("  r4ny8zqa"), "{err}");
    assert!(err.contains("  w2hd6tke"), "{err}");
    assert!(!err.contains("  q7xk2mvp"), "{err}");
}

#[test]
fn an_attribution_trailer_counts_as_a_second_line() {
    let err = commit_msg("q7xk2mvp\n\nCo-Authored-By: r4ny8zqa <w2hd6tke@q7xk2mvp.example>\n")
        .expect("q7xk2mvp");
    assert!(err.contains("Co-Authored-By"), "{err}");
}

#[test]
fn a_message_split_by_bullets_is_stopped() {
    for message in [
        "- q7xk2mvp\n",
        "* q7xk2mvp\n",
        "・ q7xk2mvp\n",
        "1. q7xk2mvp\n",
        "q7xk2mvp - r4ny8zqa\n",
    ] {
        let err = commit_msg(message).expect(message);
        assert!(err.contains("箇条書き"), "{message}: {err}");
    }
}

#[test]
fn hyphens_inside_words_are_allowed() {
    assert_eq!(commit_msg("q7xk2mvp-r4ny8zqa を直す\n"), None);
}

#[test]
fn the_editor_comments_and_the_verbose_diff_are_not_part_of_the_message() {
    let message = "q7xk2mvp\n\n# r4ny8zqa\n# ------------------------ >8 ------------------------\ndiff --git a/w2hd6tke b/w2hd6tke\n";
    assert_eq!(commit_msg(message), None);
}

struct Repo {
    dir: tempfile::TempDir,
}

impl Repo {
    fn new() -> Self {
        let repo = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        std::fs::create_dir(repo.path("work")).unwrap();
        repo.git("", &["init", "-q", "--bare", "remote.git"]);
        repo.git("work", &["init", "-q", "-b", "main"]);
        repo.git("work", &["remote", "add", "origin", "../remote.git"]);
        repo
    }

    fn path(&self, sub: &str) -> PathBuf {
        self.dir.path().join(sub)
    }

    fn git(&self, at: &str, args: &[&str]) -> Output {
        let out = clean("git")
            .current_dir(self.path(at))
            .args(["-c", "user.name=t", "-c", "user.email=t@ij8nrifm.example"])
            .args([
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=/dev/null",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        out
    }

    fn commit(&self, message: &str) -> String {
        self.git(
            "work",
            &[
                "commit",
                "-q",
                "--allow-empty",
                "--cleanup=verbatim",
                "-m",
                message,
            ],
        );
        let out = self.git("work", &["rev-parse", "--short", "HEAD"]);
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    fn check(&self) -> Option<String> {
        std::fs::create_dir_all(self.path("work/.githooks")).unwrap();
        for name in ["one-line", "one-line-commits"] {
            executable::copy(hook(name), self.path("work/.githooks").join(name));
        }
        result(
            clean("sh")
                .arg(self.path("work/.githooks/one-line-commits"))
                .arg("HEAD")
                .current_dir(self.path("work"))
                .output()
                .unwrap(),
        )
    }
}

#[test]
fn a_coauthor_that_is_not_configured_is_stopped() {
    let repo = Repo::new();
    let first = repo.commit("q7xk2mvp\n\nCo-authored-by: r4ny8zqa <w2hd6tke@q7xk2mvp.example>");
    assert!(repo.check().unwrap().contains(&first));
}

#[test]
fn the_configured_coauthor_passes_after_the_subject() {
    let repo = Repo::new();
    let coauthor = "r4ny8zqa <w2hd6tke@q7xk2mvp.example>";
    repo.commit(&format!("q7xk2mvp\n\nCo-authored-by: {coauthor}"));
    repo.git("work", &["config", "--local", "malakt.coAuthor", coauthor]);
    assert_eq!(repo.check(), None);
}

#[test]
fn only_the_locally_configured_coauthor_is_allowed_after_the_subject() {
    let repo = Repo::new();
    let coauthor = "r4ny8zqa <w2hd6tke@q7xk2mvp.example>";
    let message = format!("q7xk2mvp\n\nCo-authored-by: {coauthor}");
    let first = repo.commit(&message);
    repo.git("work", &["config", "--local", "malakt.coAuthor", coauthor]);
    let other = repo.commit("w2hd6tke\n\nCo-authored-by: k9fp3sjc <rv6ek3tn@q7xk2mvp.example>");
    let body = repo.commit(&format!(
        "r4ny8zqa\n\nw2hd6tke\n\nCo-authored-by: {coauthor}"
    ));
    let err = repo.check().unwrap();
    assert!(!err.contains(&first), "{err}");
    assert!(err.contains(&other), "{err}");
    assert!(err.contains(&body), "{err}");
}

#[test]
fn a_push_of_one_line_commits_passes() {
    let repo = Repo::new();
    repo.commit("q7xk2mvp");
    repo.commit("r4ny8zqa");
    assert_eq!(repo.check(), None);
}

#[test]
fn a_push_stops_on_every_commit_with_more_than_one_line() {
    let repo = Repo::new();
    let first = repo.commit("q7xk2mvp\n\nr4ny8zqa");
    let second = repo.commit("w2hd6tke");
    let third = repo.commit("- k9fp3sjc");
    let err = repo.check().expect("q7xk2mvp");
    assert!(err.contains(&first), "{err}");
    assert!(!err.contains(&second), "{err}");
    assert!(err.contains(&third), "{err}");
    assert!(err.contains("書き直して"), "{err}");
}

#[test]
fn commits_already_on_the_remote_are_not_checked_again() {
    let repo = Repo::new();
    repo.commit("q7xk2mvp\n\nr4ny8zqa");
    repo.git("work", &["push", "-q", "origin", "main"]);
    repo.commit("w2hd6tke");
    assert_eq!(repo.check(), None);
}
