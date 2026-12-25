#![cfg(all(feature = "desktop", target_os = "linux"))]

use std::time::Duration;

use common::wsl::*;
use malakt_ai::shell::converse;

mod common;

#[test]
fn a_wsl_conversation_ends_what_it_started_once_it_has_its_answer() {
    let dir = tempfile::tempdir().unwrap();
    let words: Vec<&str> = LEAVE_BEHIND.split(' ').collect();
    let lines = converse(
        &fake_wsl(dir.path(), ubuntu().program_spec(words[0], &words[1..])),
        &[],
        |read| read.iter().any(|l| !l.trim().is_empty()),
        Duration::from_secs(30),
    )
    .unwrap();
    let pid = lines.iter().find(|l| !l.trim().is_empty()).unwrap().trim();
    assert!(ends(pid), "名前はまだ無い {pid}");
    assert_eq!(started(dir.path(), "end").len(), 1);
    nothing_is_left(dir.path());
}
