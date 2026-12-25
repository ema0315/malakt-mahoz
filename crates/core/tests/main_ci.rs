use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.githooks/main-ci")
}

const FAKE_GH: &str = r#"#!/bin/sh
case "$2" in
  repos/q7xk2mvp/zr8w3n/actions/workflows/ci.yml/runs\?branch=main*) printf '%s\n' "$FAKE_RUNS" ;;
  repos/q7xk2mvp/zr8w3n/actions/runs/91/jobs*) printf '%s\n' "$FAKE_JOBS" ;;
  repos/q7xk2mvp/zr8w3n/pulls\?state=open\&head=q7xk2mvp:k3vd) printf '%s\n' "$FAKE_BASES" ;;
  *) exit 1 ;;
esac
"#;

fn check(runs: &str, envs: &[(&str, &str)]) -> Output {
    check_with_jobs(runs, "  テスト（m3kq9zt）", envs)
}

fn check_with_jobs(runs: &str, jobs: &str, envs: &[(&str, &str)]) -> Output {
    let dir = tempfile::tempdir().unwrap();
    let fake = dir.path().join("gh");
    std::fs::write(&fake, FAKE_GH).unwrap();
    let fake = fake.to_string_lossy().replace('\\', "/");
    let made = Command::new("git")
        .args(["init", "-q", "-b", "k3vd"])
        .current_dir(dir.path())
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .status()
        .unwrap();
    assert!(made.success());
    Command::new("sh")
        .arg(script())
        .current_dir(dir.path())
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env("FAKE_BASES", "main")
        .env("MALAKT_GH", format!("sh {fake}"))
        .env("MALAKT_REPO", "q7xk2mvp/zr8w3n")
        .env("FAKE_RUNS", runs)
        .env("FAKE_JOBS", jobs)
        .env_remove("MALAKT_MAIN_CI")
        .envs(envs.iter().copied())
        .output()
        .unwrap()
}

const FAILED: &str = "91 completed failure https://q7xk2mvp.example/runs/91";

#[test]
fn a_failed_main_ci_stops_the_push_of_a_pull_request_into_main_and_names_the_failed_jobs() {
    let out = check(FAILED, &[]);
    assert!(!out.status.success());
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(said.contains("main の CI が落ちています"), "{said}");
    assert!(said.contains("テスト（m3kq9zt）"), "{said}");
    assert!(said.contains("https://q7xk2mvp.example/runs/91"), "{said}");
}

#[test]
fn a_passing_main_ci_lets_the_push_through() {
    let out = check("91 completed success https://q7xk2mvp.example/runs/91", &[]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn a_running_main_ci_lets_the_push_through() {
    let out = check("91 in_progress null https://q7xk2mvp.example/runs/91", &[]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn the_branch_that_fixes_main_pushes_with_main_ci_ok() {
    let out = check(FAILED, &[("MALAKT_MAIN_CI", "ok")]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn a_main_ci_whose_only_unfinished_job_got_no_runner_lets_the_push_through() {
    let out = check_with_jobs(FAILED, "", &[]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn a_failed_main_ci_lets_the_push_of_a_pull_request_into_the_stack_through() {
    let out = check(FAILED, &[("FAKE_BASES", "stack-0a1b2c3d")]);
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{said}");
    assert!(said.is_empty(), "{said}");
}

#[test]
fn a_failed_main_ci_is_only_shown_when_the_branch_has_no_pull_request() {
    let out = check(FAILED, &[("FAKE_BASES", "")]);
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{said}");
    assert!(said.contains("main の CI が落ちています"), "{said}");
    assert!(said.contains("テスト（m3kq9zt）"), "{said}");
    assert!(said.contains("https://q7xk2mvp.example/runs/91"), "{said}");
}
