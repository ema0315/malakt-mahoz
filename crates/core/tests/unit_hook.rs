#![cfg(unix)]

#[path = "common/executable.rs"]
mod executable;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Target {
    dir: tempfile::TempDir,
}

impl Target {
    fn new(body: &str) -> Self {
        let target = Target {
            dir: tempfile::tempdir().unwrap(),
        };
        target.becomes(body);
        target
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn becomes(&self, body: &str) {
        let program = self.path("q7xk2mvp");
        let ran = self.path("ran");
        let text = format!("#!/bin/sh\necho \"$*\" >>'{}'\n{body}\n", ran.display());
        executable::write(&program, text);
    }

    fn passes(&self) -> bool {
        self.passes_with(&[])
    }

    fn passes_with(&self, env: &[(&str, &str)]) -> bool {
        self.checked(&["--run".into(), self.path("marks")], env)
    }

    fn passes_among_all(&self) -> bool {
        self.checked(&["--run-always".into()], &[])
    }

    fn checked(&self, mode: &[PathBuf], env: &[(&str, &str)]) -> bool {
        self.output(mode, env).status.success()
    }

    fn output(&self, mode: &[PathBuf], env: &[(&str, &str)]) -> Output {
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        Command::new("node")
            .arg(here.join("../../scripts/unit.mjs"))
            .args(mode)
            .envs(env.iter().copied())
            .arg(self.path("q7xk2mvp"))
            .current_dir(here)
            .output()
            .unwrap()
    }

    fn runs(&self) -> usize {
        std::fs::read_to_string(self.path("ran"))
            .unwrap_or_default()
            .lines()
            .count()
    }
}

const SLOW: &str = "echo 'test zr8w3n ... FAILED (time limit exceeded) <3.000s>'; exit 101";

#[test]
fn unit_tests_that_passed_are_not_run_again_until_the_crate_changes() {
    let target = Target::new("exit 0");
    assert!(target.passes());
    assert!(target.passes());
    assert_eq!(target.runs(), 1);
    target.becomes("exit 0; :");
    assert!(target.passes());
    assert_eq!(target.runs(), 2);
}

#[test]
fn a_failed_unit_test_fails_every_time() {
    let target = Target::new("echo 'test zr8w3n ... FAILED <0.001s>'; exit 101");
    assert!(!target.passes());
    assert!(!target.passes());
    assert_eq!(target.runs(), 2);
}

#[test]
fn a_failed_test_is_named_in_an_annotation_on_github_actions() {
    let target = Target::new("echo 'test zr8w3n ... FAILED <0.001s>'; exit 101");
    let ran = target.output(&["--run-always".into()], &[("GITHUB_ACTIONS", "true")]);
    let said = String::from_utf8_lossy(&ran.stdout);
    assert!(said.contains("::error title=落ちたテスト::q7xk2mvp zr8w3n\n"));
}

#[test]
fn a_test_over_the_limit_fails_when_it_is_slow_alone_too() {
    let target = Target::new(SLOW);
    assert!(!target.passes());
    assert_eq!(target.runs(), 2);
}

#[test]
fn a_test_slowed_only_by_its_neighbours_passes() {
    let target = Target::new(&format!(
        "case \"$*\" in *'--exact zr8w3n'*) exit 0 ;; esac; {SLOW}"
    ));
    assert!(target.passes());
    assert_eq!(target.runs(), 2);
}

#[test]
fn a_test_slowed_only_by_its_neighbours_is_not_named_beside_a_broken_one() {
    let target = Target::new(&format!(
        "case \"$*\" in *'--exact zr8w3n'*) exit 0 ;; esac; echo 'test k4v9qx ... FAILED <0.001s>'; {SLOW}"
    ));
    let ran = target.output(&["--run-always".into()], &[("GITHUB_ACTIONS", "true")]);
    assert!(!ran.status.success());
    let said = String::from_utf8_lossy(&ran.stdout);
    assert!(said.contains("::error title=落ちたテスト::q7xk2mvp k4v9qx\n"));
    assert!(!said.contains("q7xk2mvp zr8w3n\n"));
}

#[test]
fn a_test_stuck_when_it_is_alone_is_stopped() {
    let target = Target::new(&format!(
        "case \"$*\" in *'--exact zr8w3n'*) exec sleep 60 ;; esac; {SLOW}"
    ));
    let start = std::time::Instant::now();
    assert!(!target.passes_with(&[("MALAKT_TEST_STUCK_MS", "200")]));
    assert!(start.elapsed() < std::time::Duration::from_secs(3));
    assert_eq!(target.runs(), 2);
}

#[test]
fn all_tests_run_every_time_and_fail_over_the_same_limit() {
    let limit = r#"[ "$RUST_TEST_TIME_UNIT $RUST_TEST_TIME_INTEGRATION" = "3000,3000 3000,3000" ]"#;
    let target = Target::new(&format!("{limit} || exit 1; exit 0"));
    assert!(target.passes_among_all());
    assert!(target.passes_among_all());
    assert_eq!(target.runs(), 2);
    let target = Target::new(SLOW);
    assert!(!target.passes_among_all());
    assert_eq!(target.runs(), 2);
}

fn ran_in_part(binary: &str, part: &str) -> usize {
    let target = Target::new("exit 0");
    let program = target.path(binary);
    std::fs::rename(target.path("q7xk2mvp"), &program).unwrap();
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let ran = Command::new("node")
        .arg(here.join("../../scripts/unit.mjs"))
        .arg("--run-always")
        .arg(program)
        .env("MALAKT_TEST_PART", part)
        .current_dir(here)
        .output()
        .unwrap();
    assert!(ran.status.success());
    target.runs()
}

#[test]
fn every_test_binary_runs_in_exactly_one_of_the_two_parts() {
    for (binary, first) in [
        ("ai-0a1b", 1),
        ("bot_state-0a1b.exe", 1),
        ("malakt_ai-0a1b", 0),
        ("q7xk2mvp-0a1b", 0),
    ] {
        let ran = (ran_in_part(binary, "1"), ran_in_part(binary, "2"));
        assert_eq!(ran, (first, 1 - first), "{binary}");
    }
}
