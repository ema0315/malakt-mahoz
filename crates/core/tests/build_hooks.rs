#[path = "common/executable.rs"]
mod executable;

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
        .env("GIT_COMMITTER_EMAIL", "q7xk2mvp@zr8w3n.example")
        .env("GIT_CONFIG_COUNT", "2")
        .env("GIT_CONFIG_KEY_0", "core.autocrlf")
        .env("GIT_CONFIG_VALUE_0", "false")
        .env("GIT_CONFIG_KEY_1", "commit.gpgsign")
        .env("GIT_CONFIG_VALUE_1", "false");
    command
}

impl Repo {
    fn new() -> Self {
        let repo = Repo {
            dir: tempfile::tempdir().unwrap(),
        };
        let hooks = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.githooks");
        for name in ["pre-commit", "pre-push", "rules"] {
            let text = std::fs::read_to_string(hooks.join(name)).unwrap();
            repo.script(name, &text);
        }
        for name in ["main-drops", "one-line-commits"] {
            repo.script(name, "#!/bin/sh\n");
        }
        for name in ["format", "compile"] {
            repo.script(
                name,
                &format!("#!/bin/sh\necho {name} >>.git/ran\n[ ! -e .git/{name}-fails ]\n"),
            );
        }
        repo.write("crates/q7xk2mvp/src/lib.rs", "pub fn m3kq9zt() {}\n");
        repo.write("docs/q7xk2mvp.md", "m3kq9zt\n");
        repo.git(&["init", "-q", "-b", "main"]);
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
        let path = self.path(&format!(".githooks/{name}"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        executable::write(&path, text);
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
fn a_commit_checks_the_format_and_compiles_and_a_push_builds_nothing() {
    let repo = Repo::new();
    repo.write("crates/q7xk2mvp/src/lib.rs", "pub fn w5tn8xj() {}\n");
    repo.git(&["add", "-A"]);
    assert!(repo.hook("pre-commit", "").status.success());
    assert_eq!(repo.ran(), ["compile", "format"]);
    repo.commit();
    assert!(repo.push().status.success());
    assert!(repo.ran().is_empty());
}

#[test]
fn a_commit_that_only_changes_e2e_tests_is_not_compiled() {
    let repo = Repo::new();
    repo.write("crates/q7xk2mvp/tests/k3vd.rs", "fn w5tn8xj() {}\n");
    repo.git(&["add", "-A"]);
    assert!(repo.hook("pre-commit", "").status.success());
    assert_eq!(repo.ran(), ["format"]);
}

#[test]
fn a_commit_that_builds_the_same_code_as_main_is_not_checked() {
    let repo = Repo::new();
    repo.write("docs/q7xk2mvp.md", "w5tn8xj\n");
    repo.write(".github/workflows/q7xk2mvp.yml", "w5tn8xj\n");
    repo.git(&["add", "-A"]);
    assert!(repo.hook("pre-commit", "").status.success());
    assert!(repo.ran().is_empty());
}

#[test]
fn code_that_compiled_is_not_compiled_again_before_it_is_committed() {
    let repo = Repo::new();
    repo.write("crates/q7xk2mvp/src/lib.rs", "pub fn w5tn8xj() {}\n");
    repo.git(&["add", "-A"]);
    assert!(repo.hook("pre-commit", "").status.success());
    repo.ran();
    repo.write("docs/q7xk2mvp.md", "w5tn8xj\n");
    repo.git(&["add", "-A"]);
    assert!(repo.hook("pre-commit", "").status.success());
    assert_eq!(repo.ran(), ["format"]);
}

#[test]
fn a_commit_that_builds_the_same_code_as_the_stack_it_started_from_is_not_compiled() {
    let repo = Repo::new();
    repo.write("crates/q7xk2mvp/src/lib.rs", "pub fn w5tn8xj() {}\n");
    repo.commit();
    repo.write("docs/q7xk2mvp.md", "w5tn8xj\n");
    repo.git(&["add", "-A"]);
    assert!(repo.hook("pre-commit", "").status.success());
    assert!(repo.ran().is_empty());
}

#[test]
fn code_that_does_not_compile_stops_the_commit_until_it_does() {
    let repo = Repo::new();
    repo.write("crates/q7xk2mvp/src/lib.rs", "pub fn w5tn8xj() {}\n");
    repo.git(&["add", "-A"]);
    repo.write(".git/compile-fails", "");
    assert!(!repo.hook("pre-commit", "").status.success());
    std::fs::remove_file(repo.path(".git/compile-fails")).unwrap();
    repo.ran();
    assert!(repo.hook("pre-commit", "").status.success());
    assert_eq!(repo.ran(), ["compile", "format"]);
}

fn commit_is_stopped_with(file: &str, text: &str) -> bool {
    let repo = Repo::new();
    repo.write(file, text);
    repo.git(&["add", "-A"]);
    !repo.hook("pre-commit", "").status.success()
}

#[test]
fn a_shell_variable_right_before_japanese_text_stops_the_commit() {
    assert!(commit_is_stopped_with(
        "scripts/q7xk2mvp.sh",
        "echo $m3kq9zt吾輩は猫である\n"
    ));
}

#[test]
fn a_braced_shell_variable_before_japanese_text_does_not_stop_the_commit() {
    assert!(!commit_is_stopped_with(
        "scripts/q7xk2mvp.sh",
        "echo ${m3kq9zt}吾輩は猫である\n"
    ));
}

const CHANGES_THE_LANGUAGE: &str = "#[test]\nfn m3kq9zt() {\n    malakt_words::show(w5tn8xj);\n}\n";

#[test]
fn a_test_that_changes_the_language_alone_in_its_file_does_not_stop_the_commit() {
    assert!(!commit_is_stopped_with(
        "crates/q7xk2mvp/tests/k3vd.rs",
        CHANGES_THE_LANGUAGE
    ));
}

#[test]
fn a_test_that_changes_the_language_beside_other_tests_stops_the_commit() {
    assert!(commit_is_stopped_with(
        "crates/q7xk2mvp/tests/k3vd.rs",
        &format!("{CHANGES_THE_LANGUAGE}#[test]\nfn zr8w3n() {{}}\n")
    ));
}

#[test]
fn indented_tests_beside_a_test_that_changes_the_language_stop_the_commit() {
    let repo = Repo::new();
    repo.write(
        "crates/q7xk2mvp/tests/k3vd.rs",
        "mod w5tn8xj {\n    #[test]\n    fn m3kq9zt() {\n        malakt_words::show(w5tn8xj);\n    }\n    #[test]\n    fn zr8w3n() {}\n}\n",
    );
    repo.git(&["add", "-A"]);
    assert!(!repo.hook("pre-commit", "").status.success());
}

#[test]
fn functions_after_a_test_module_declaration_are_listed_for_a_three_dot_range() {
    let repo = Repo::new();
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/related-tests.mjs");
    repo.write(
        "scripts/related-tests.mjs",
        &std::fs::read_to_string(script).unwrap(),
    );
    repo.write(
        "crates/q7xk2mvp/tests/k3vd.rs",
        "#[test]\nfn zr8w3n() {\n    m3kq9zt();\n}\n",
    );
    repo.commit();
    repo.write(
        "crates/q7xk2mvp/src/lib.rs",
        "#[cfg(test)]\nmod check;\n\npub fn m3kq9zt() {\n    w5tn8xj();\n}\n",
    );
    repo.commit();
    let out = clean("node", repo.dir.path())
        .args(["scripts/related-tests.mjs", "HEAD~1...HEAD"])
        .output()
        .unwrap();
    let listed = String::from_utf8(out.stdout).unwrap();
    assert!(
        listed.contains("crates/q7xk2mvp/tests/k3vd.rs zr8w3n ← m3kq9zt"),
        "{listed}"
    );
}

#[test]
fn the_tests_that_use_a_changed_function_are_listed_for_the_index_and_for_a_commit() {
    let repo = Repo::new();
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/related-tests.mjs");
    repo.write(
        "scripts/related-tests.mjs",
        &std::fs::read_to_string(script).unwrap(),
    );
    repo.write(
        "crates/q7xk2mvp/tests/k3vd.rs",
        "#[test]\nfn zr8w3n() {\n    m3kq9zt();\n}\n",
    );
    repo.commit();
    repo.write(
        "crates/q7xk2mvp/src/lib.rs",
        "pub fn m3kq9zt() {\n    w5tn8xj();\n}\n",
    );
    repo.git(&["add", "-A"]);
    let listed = |range: &[&str]| {
        let out = clean("node", repo.dir.path())
            .arg("scripts/related-tests.mjs")
            .args(range)
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap()
    };
    let expected = "crates/q7xk2mvp/tests/k3vd.rs zr8w3n ← m3kq9zt";
    assert!(listed(&[]).contains(expected), "{}", listed(&[]));
    repo.commit();
    assert!(
        listed(&["HEAD"]).contains(expected),
        "{}",
        listed(&["HEAD"])
    );
}

#[test]
fn deleting_a_remote_branch_passes_the_push_hook() {
    let repo = Repo::new();
    let sha = repo.git(&["rev-parse", "HEAD"]);
    let none = "0".repeat(40);
    let out = repo.hook(
        "pre-push",
        &format!("(delete) {none} refs/heads/zr8w3n {sha}\n"),
    );
    assert!(out.status.success());
}
