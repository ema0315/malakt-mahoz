use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

use malakt_ai::shell::*;

pub const LEAVE_BEHIND: &str = "setsid sleep 600 </dev/null >/dev/null 2>&1 & echo $!; wait";

const FAKE_WSL: &str = r#"#!/bin/sh
if [ -n "$MALAKT_MAHOZ_END_JOB" ]; then
  echo "end $$" >> "$0.log"
else
  echo "run $$" >> "$0.log"
  left=$(cat "$0.refuse" 2>/dev/null || echo 0)
  if [ "$left" -gt 0 ]; then
    echo $((left - 1)) > "$0.refuse"
    echo "猫である"
    echo "Error code: Wsl/Service/q7xk2mvp"
    exit 255
  fi
fi
while [ "$1" != -- ] && [ "$1" != --exec ]; do shift; done
shift
exec "$@"
"#;

pub fn ubuntu() -> Shell {
    Shell::Wsl {
        distro: "q7xk2mvp".into(),
    }
}

pub fn fake_wsl(dir: &std::path::Path, mut spec: Spec) -> Spec {
    let program = dir.join("wsl.exe");
    if !program.exists() {
        std::fs::write(&program, FAKE_WSL).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    spec.program = program.display().to_string();
    spec
}

pub fn started(dir: &std::path::Path, kind: &str) -> Vec<String> {
    std::fs::read_to_string(dir.join("wsl.exe.log"))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| line.strip_prefix(kind)?.strip_prefix(' '))
        .map(str::to_owned)
        .collect()
}

pub fn alive(pid: &str) -> bool {
    std::path::Path::new(&format!("/proc/{pid}")).exists()
        && !std::fs::read_to_string(format!("/proc/{pid}/stat"))
            .unwrap_or_default()
            .contains(") Z ")
}

pub fn ends(pid: &str) -> bool {
    let until = Instant::now() + Duration::from_secs(15);
    while alive(pid) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(50));
    }
    !alive(pid)
}

pub fn nothing_is_left(dir: &std::path::Path) {
    assert!(wait_for_wsl_ends(Duration::from_secs(30)));
    for pid in started(dir, "run").iter().chain(&started(dir, "end")) {
        assert!(ends(pid), "吾輩は猫である {pid}");
    }
    assert_eq!(wsl_load().live, 0);
}
