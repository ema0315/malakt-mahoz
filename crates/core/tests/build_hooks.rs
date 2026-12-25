use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const HOOK_GIT_ENV: [&str; 7] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_PREFIX",
];

struct Repo {
    dir: tempfile::TempDir,
}

fn clean(program: &str, dir: &Path) -> Command {
    let mut command = Command::new(program);
    for key in HOOK_GIT_ENV {
        command.env_remove(key);
    }
    command
        .current_dir(dir)
        .env("MALAKT_MAIN", "main")
        .env("GIT_AUTHOR_NAME", "q7xk2mvp")
        .env("GIT_AUTHOR_EMAIL", "q7xk2mvp@zr8w3n.example")
        .env("GIT_COMMITTER_NAME", "q7xk2mvp")
        .env("GIT_COMMITTER_EMAIL", "q7xk2mvp@zr8w3n.example");
    command
}

impl Repo {
    fn new() -> Self {
        let repo = Repo {
            dir: tempfile::tempdir().unwrap(),
        };
        let hooks = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.githooks");
        for name in ["build-inputs", "checked", "pre-commit", "pre-push"] {
            let text = std::fs::read_to_string(hooks.join(name)).unwrap();
            repo.script(name, &text);
        }
        for name in ["main-drops", "features", "main-ci", "one-line-commits"] {
            repo.script(name, "#!/bin/sh\n");
        }
        for name in ["verify", "windows-check"] {
            repo.script(
                name,
                &format!("#!/bin/sh\necho {name} >>.git/ran\n[ ! -e .git/{name}-fails ]\n"),
            );
        }
        repo.write("crates/q7xk2mvp/src/lib.rs", "pub fn m3kq9zt() {}\n");
        repo.write("docs/q7xk2mvp.md", "m3kq9zt\n");
        repo.git(&["init", "-q", "-b", "main"]);
        repo.git(&["config", "core.autocrlf", "false"]);
        repo.git(&["config", "commit.gpgsign", "false"]);
        repo.commit();
        repo.git(&["checkout", "-q", "-b", "zr8w3n"]);
        repo
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.path(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn script(&self, name: &str, text: &str) {
        self.write(&format!(".githooks/{name}"), text);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let path = self.path(&format!(".githooks/{name}"));
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    fn git(&self, args: &[&str]) -> String {
        let out = clean("git", self.dir.path()).args(args).output().unwrap();
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    }

    fn commit(&self) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "--allow-empty", "-m", "q7xk2mvp"]);
    }

    fn hook(&self, name: &str, stdin: &str) -> Output {
        self.write(".git/stdin", stdin);
        clean("sh", self.dir.path())
            .arg(format!(".githooks/{name}"))
            .stdin(std::fs::File::open(self.path(".git/stdin")).unwrap())
            .output()
            .unwrap()
    }

    fn push(&self) -> Output {
        let sha = self.git(&["rev-parse", "HEAD"]);
        let none = "0".repeat(40);
        self.hook(
            "pre-push",
            &format!("refs/heads/zr8w3n {sha} refs/heads/zr8w3n {none}\n"),
        )
    }

    fn ran(&self) -> Vec<String> {
        let text = std::fs::read_to_string(self.path(".git/ran")).unwrap_or_default();
        let _ = std::fs::remove_file(self.path(".git/ran"));
        let mut ran: Vec<String> = text.lines().map(str::to_string).collect();
        ran.sort();
        ran
    }
}

#[test]
fn a_push_that_changes_code_is_built_for_this_os_and_for_windows() {
    let repo = Repo::new();
    repo.write("crates/q7xk2mvp/src/lib.rs", "pub fn w5tn8xj() {}\n");
    repo.commit();
    assert!(repo.push().status.success());
    assert_eq!(repo.ran(), ["verify", "windows-check"]);
}

#[test]
fn the_same_code_is_not_built_again_on_the_next_push() {
    let repo = Repo::new();
    repo.write("crates/q7xk2mvp/src/lib.rs", "pub fn w5tn8xj() {}\n");
    repo.commit();
    assert!(repo.push().status.success());
    repo.ran();
    repo.write("docs/q7xk2mvp.md", "w5tn8xj\n");
    repo.commit();
    assert!(repo.push().status.success());
    assert!(repo.ran().is_empty());
    repo.write("crates/q7xk2mvp/src/lib.rs", "pub fn h2vd6rc() {}\n");
    repo.commit();
    assert!(repo.push().status.success());
    assert_eq!(repo.ran(), ["verify", "windows-check"]);
}

#[test]
fn a_branch_that_builds_the_same_code_as_main_is_not_built() {
    let repo = Repo::new();
    repo.write("docs/q7xk2mvp.md", "w5tn8xj\n");
    repo.write(".github/workflows/q7xk2mvp.yml", "w5tn8xj\n");
    repo.git(&["add", "-A"]);
    assert!(repo.hook("pre-commit", "").status.success());
    repo.commit();
    assert!(repo.push().status.success());
    assert!(repo.ran().is_empty());
}

#[test]
fn code_checked_by_the_commit_is_only_built_for_windows_on_push() {
    let repo = Repo::new();
    repo.write("crates/q7xk2mvp/src/lib.rs", "pub fn w5tn8xj() {}\n");
    repo.git(&["add", "-A"]);
    assert!(repo.hook("pre-commit", "").status.success());
    assert_eq!(repo.ran(), ["verify"]);
    repo.commit();
    assert!(repo.push().status.success());
    assert_eq!(repo.ran(), ["windows-check"]);
}

fn a_failed_check_stops_the_push_until_it_passes(name: &str) {
    let repo = Repo::new();
    repo.write("crates/q7xk2mvp/src/lib.rs", "pub fn w5tn8xj() {}\n");
    repo.commit();
    let fails = format!(".git/{name}-fails");
    repo.write(&fails, "");
    assert!(!repo.push().status.success());
    assert_eq!(repo.ran(), ["verify", "windows-check"]);
    assert!(!repo.push().status.success());
    assert_eq!(repo.ran(), [name]);
    std::fs::remove_file(repo.path(&fails)).unwrap();
    assert!(repo.push().status.success());
    assert_eq!(repo.ran(), [name]);
}

#[test]
fn a_failed_build_for_this_os_stops_the_push_until_it_passes() {
    a_failed_check_stops_the_push_until_it_passes("verify");
}

#[test]
fn a_failed_build_for_windows_stops_the_push_until_it_passes() {
    a_failed_check_stops_the_push_until_it_passes("windows-check");
}

#[test]
fn deleting_a_remote_branch_builds_nothing() {
    let repo = Repo::new();
    repo.write("crates/q7xk2mvp/src/lib.rs", "pub fn w5tn8xj() {}\n");
    repo.commit();
    let sha = repo.git(&["rev-parse", "HEAD"]);
    let none = "0".repeat(40);
    let out = repo.hook(
        "pre-push",
        &format!("(delete) {none} refs/heads/zr8w3n {sha}\n"),
    );
    assert!(out.status.success());
    assert!(repo.ran().is_empty());
}
