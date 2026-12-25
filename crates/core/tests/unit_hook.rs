#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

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
        std::fs::write(&program, text).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn passes(&self) -> bool {
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        Command::new("node")
            .arg(here.join("../../scripts/unit.mjs"))
            .arg("--run")
            .arg(self.path("marks"))
            .arg(self.path("q7xk2mvp"))
            .current_dir(here)
            .output()
            .unwrap()
            .status
            .success()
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
