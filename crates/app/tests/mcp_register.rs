#![cfg(unix)]

use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

use malakt_mahoz::mcp::ENV_BIN;
use malakt_mahoz::mcp_register::*;
use malakt_term::profile::Kind;
use malakt_term::Profile;
use serde_json::{json, Value};

fn wsl() -> Profile {
    Profile {
        id: "wsl:Ubuntu".into(),
        name: "Ubuntu".into(),
        kind: Kind::Wsl,
        program: "wsl.exe".into(),
        args: vec!["-d".into(), "Ubuntu".into()],
    }
}

fn shell(program: &str) -> Profile {
    Profile {
        id: program.into(),
        name: program.into(),
        kind: Kind::Shell,
        program: program.into(),
        args: Vec::new(),
    }
}

fn fake_claude(dir: &Path) {
    let script = r#"#!/bin/sh
state="$FAKE_STATE"
case "$2" in
  get) [ -f "$state" ] && cat "$state" || { echo "No MCP server named \"$3\"."; exit 1; } ;;
  remove) echo remove >> "$state.log"; rm -f "$state" ;;
  add) [ -n "$FAKE_FAIL" ] && { echo "う人間中で一番獰" >&2; exit 1; }
       echo add >> "$state.log"; echo "Command: $7" > "$state" ;;
esac
"#;
    let path = dir.join("claude");
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn env(dir: &Path, exe: &str) -> Vec<(String, String)> {
    let path = std::env::var("PATH").unwrap_or_default();
    vec![
        ("PATH".into(), format!("{}:{path}", dir.display())),
        ("HOME".into(), dir.display().to_string()),
        ("ENV".into(), String::new()),
        ("FAKE_STATE".into(), dir.join("state").display().to_string()),
        (ENV_BIN.into(), exe.into()),
    ]
}

fn fake_codex(dir: &Path) {
    let script = r#"#!/bin/sh
state="$FAKE_STATE"
case "$2" in
  get) if [ "$4" = --json ]; then cat "$state.json" 2>/dev/null || exit 1
       else [ -f "$state" ] && cat "$state" || { echo "No MCP server named '$3' found." >&2; exit 1; }; fi ;;
  remove) echo remove >> "$state.log"; rm -f "$state" "$state.json" ;;
  add) echo add >> "$state.log"; shift 3; envs=
       while [ "$1" != -- ]; do envs="$envs[$2]"; shift 2; done; shift
       printf 'malakt-mahoz\n  transport: stdio\n  command: %s\n  args: %s\n  env: %s\n' "$1" "$2" "$envs" > "$state" ;;
esac
"#;
    let path = dir.join("codex");
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn by_hand(dir: &Path, enabled: bool) {
    by_hand_with(dir, enabled, Value::Null);
}

fn by_hand_with(dir: &Path, enabled: bool, disabled_tools: Value) {
    let state = dir.join("state");
    std::fs::write(
        &state,
        "malakt-mahoz\n  transport: stdio\n  command: /mnt/c/q7xk2mvp/malakt-mahoz.exe\n  args: mcp\n",
    )
    .unwrap();
    let json = json!({
        "name": "malakt-mahoz",
        "enabled": enabled,
        "disabled_reason": null,
        "transport": {
            "type": "stdio",
            "command": "/mnt/c/q7xk2mvp/malakt-mahoz.exe",
            "args": ["mcp"],
            "env": {"MALAKT_MAHOZ_KEY": "mmak_q7xk2mvp", "MALAKT_MAHOZ_DATA": "/q7 x'k2"},
            "env_vars": [],
            "cwd": null
        },
        "enabled_tools": null,
        "disabled_tools": disabled_tools,
        "startup_timeout_sec": null,
        "tool_timeout_sec": null
    });
    std::fs::write(
        dir.join("state.json"),
        format!("no job control\n{json:#}\n"),
    )
    .unwrap();
}

#[test]
fn codex_registered_by_hand_is_moved_to_the_app_with_its_settings() {
    let dir = tempfile::tempdir().unwrap();
    fake_codex(dir.path());
    by_hand(dir.path(), true);
    let state = dir.path().join("state");
    let steps = steps_with(Agent::Codex, &shell("sh"), "", false, "-c");
    let env = env(dir.path(), "/apps/one/malakt-mahoz");
    assert_eq!(register(&steps, &env), Ok(true));
    assert_eq!(
        std::fs::read_to_string(&state).unwrap(),
        "malakt-mahoz\n  transport: stdio\n  command: /apps/one/malakt-mahoz\n  args: mcp\n  env: [MALAKT_MAHOZ_KEY=mmak_q7xk2mvp][MALAKT_MAHOZ_DATA=/q7 x'k2]\n"
    );
    assert_eq!(register(&steps, &env), Ok(false));
    assert_eq!(
        std::fs::read_to_string(dir.path().join("state.log")).unwrap(),
        "remove\nadd\n"
    );
}

#[test]
fn a_codex_server_with_settings_the_app_cannot_carry_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    fake_codex(dir.path());
    let steps = steps_with(Agent::Codex, &shell("sh"), "", false, "-c");
    let env = env(dir.path(), "/apps/one/malakt-mahoz");
    by_hand_with(dir.path(), true, json!(["q7xk2mvp"]));
    let before = std::fs::read_to_string(dir.path().join("state")).unwrap();
    assert_eq!(register(&steps, &env), Ok(false));
    assert_eq!(
        std::fs::read_to_string(dir.path().join("state")).unwrap(),
        before
    );
    assert!(!dir.path().join("state.log").exists());
}

#[test]
fn a_disabled_codex_server_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    fake_codex(dir.path());
    let steps = steps_with(Agent::Codex, &shell("sh"), "", false, "-c");
    let env = env(dir.path(), "/apps/one/malakt-mahoz");
    by_hand(dir.path(), false);
    let before = std::fs::read_to_string(dir.path().join("state")).unwrap();
    assert_eq!(register(&steps, &env), Ok(false));
    assert_eq!(
        std::fs::read_to_string(dir.path().join("state")).unwrap(),
        before
    );
    std::fs::write(dir.path().join("state"), "malakt-mahoz (disabled)\n").unwrap();
    assert_eq!(register(&steps, &env), Ok(false));
    assert!(!dir.path().join("state.log").exists());
}

#[test]
fn claude_is_registered_once_and_again_when_the_app_moves() {
    let dir = tempfile::tempdir().unwrap();
    fake_claude(dir.path());
    let steps = steps_with(Agent::Claude, &shell("sh"), "", false, "-c");
    let log = dir.path().join("state.log");

    let first = env(dir.path(), "/apps/one/malakt-mahoz");
    assert_eq!(register(&steps, &first), Ok(true));
    assert_eq!(
        std::fs::read_to_string(dir.path().join("state")).unwrap(),
        "Command: /apps/one/malakt-mahoz\n"
    );
    assert_eq!(register(&steps, &first), Ok(false));
    assert_eq!(std::fs::read_to_string(&log).unwrap(), "remove\nadd\n");

    let moved = env(dir.path(), "/apps/two/malakt-mahoz");
    assert_eq!(register(&steps, &moved), Ok(true));
    assert_eq!(
        std::fs::read_to_string(dir.path().join("state")).unwrap(),
        "Command: /apps/two/malakt-mahoz\n"
    );
}

fn local(line: Line) -> Line {
    Line {
        program: "sh".into(),
        args: Vec::new(),
        ..line
    }
}

#[test]
fn the_login_shell_gets_the_command_through_the_environment() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    let command = format!(
        "printf '%s|' \"it's\" \"$MALAKT_MAHOZ_BIN\" > '{}'",
        out.display()
    );
    let line = local(wsl_login(&wsl(), command));
    let env = vec![
        ("SHELL".to_owned(), "sh".to_owned()),
        ("ENV".to_owned(), String::new()),
        (ENV_BIN.to_owned(), "/mnt/c/My Apps/mm.exe".to_owned()),
    ];
    assert!(run(&line, &env).unwrap().ok);
    assert_eq!(
        std::fs::read_to_string(out).unwrap(),
        "it's|/mnt/c/My Apps/mm.exe|"
    );
}

fn install(home: &Path, exe: &str) -> bool {
    let line = local(wsl_sh(&wsl(), command_script(), Vec::new()));
    let env = vec![
        ("HOME".to_owned(), home.display().to_string()),
        (ENV_BIN.to_owned(), exe.to_owned()),
    ];
    run(&line, &env).unwrap().ok
}

fn executable(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn the_command_is_placed_and_follows_the_app() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let ours = home.join(".malakt-mahoz/bin/malakt-mahoz");
    let file = home.join(".local/bin/malakt-mahoz");
    assert!(install(home, "/mnt/c/Apps/mm.exe"));
    assert!(ours.exists());
    assert!(!home.join(".local").exists());

    std::fs::create_dir_all(home.join(".local/bin")).unwrap();
    let exe = home.join("my app's.sh");
    executable(&exe, "#!/bin/sh\necho \"called:$1:$2\"\n");
    assert!(install(home, &exe.display().to_string()));
    for command in [&ours, &file] {
        let out = std::process::Command::new(command)
            .args(["mcp", "a b"])
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout), "called:mcp:a b\n");
    }

    assert!(install(home, "/mnt/d/New/mm.exe"));
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(
        text.starts_with("#!/bin/sh\n# malakt-mahoz\nexe='/mnt/d/New/mm.exe'\n"),
        "{text}"
    );
    assert_eq!(text, std::fs::read_to_string(&ours).unwrap());
    assert!(!home.join(".local/bin/malakt-mahoz.new").exists());
    assert!(!home.join(".malakt-mahoz/bin/malakt-mahoz.new").exists());

    std::fs::write(&file, "#!/bin/sh\necho mine\n").unwrap();
    assert!(install(home, "/mnt/c/Apps/mm.exe"));
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "#!/bin/sh\necho mine\n"
    );
}

#[test]
fn the_server_is_stopped_when_its_input_closes() {
    use std::io::{BufRead, BufReader};
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let exe = home.join("stuck.sh");
    executable(
        &exe,
        "#!/bin/sh\nprintf '%s' $$ > \"$MALAKT_MAHOZ_PID_FILE\"\necho ready\nexec sleep 600 </dev/null\n",
    );
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let killed = home.join("killed");
    executable(
        &bin.join("taskkill.exe"),
        &format!(
            "#!/bin/sh\nfor a; do case \"$a\" in 'PID eq '*) p=${{a#PID eq }}; echo \"$p\" >> '{}'; kill \"$p\";; esac; done\n",
            killed.display()
        ),
    );
    assert!(install(home, &exe.display().to_string()));
    let command = home.join(".malakt-mahoz/bin/malakt-mahoz");
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    let alive = |pid: &str| {
        std::process::Command::new("kill")
            .args(["-0", pid])
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success()
    };

    for close in [true, false] {
        let mut child = std::process::Command::new(&command)
            .arg("mcp")
            .env("PATH", &path)
            .env("TMPDIR", home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut out = BufReader::new(child.stdout.take().unwrap());
        let mut ready = String::new();
        out.read_line(&mut ready).unwrap();
        assert_eq!(ready, "ready\n");
        let mut input = child.stdin.take().unwrap();
        input.write_all(b"{}\n").unwrap();
        let pid = std::fs::read_dir(home)
            .unwrap()
            .filter_map(|e| e.ok())
            .find(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("malakt-mahoz-mcp.")
            })
            .map(|e| std::fs::read_to_string(e.path()).unwrap())
            .expect("煮て食うという話であ");
        assert!(alive(&pid));
        if close {
            drop(input);
        } else {
            let sent = std::process::Command::new("kill")
                .args(["-TERM", &child.id().to_string()])
                .status()
                .unwrap();
            assert!(sent.success());
        }
        let until = Instant::now() + Duration::from_secs(10);
        while alive(&pid) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!alive(&pid), "ニャー泣いていた事だ（close={close}）");
        child.wait().unwrap();
        let names: Vec<String> = std::fs::read_dir(home)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with("malakt-mahoz-mcp."))
            .collect();
        assert!(names.is_empty(), "恐ろしいとも思わなかったた: {names:?}");
    }
    assert_eq!(std::fs::read_to_string(&killed).unwrap().lines().count(), 2);
}

#[test]
fn a_server_that_ended_by_itself_is_not_stopped_again() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let exe = home.join("polite.sh");
    executable(
        &exe,
        "#!/bin/sh\nprintf '%s' $$ > \"$MALAKT_MAHOZ_PID_FILE\"\ncat >/dev/null\n: > \"$MALAKT_MAHOZ_PID_FILE\"\n",
    );
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let called = home.join("called");
    executable(
        &bin.join("taskkill.exe"),
        &format!("#!/bin/sh\necho \"$@\" >> '{}'\n", called.display()),
    );
    assert!(install(home, &exe.display().to_string()));
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    let mut child = std::process::Command::new(home.join(".malakt-mahoz/bin/malakt-mahoz"))
        .arg("mcp")
        .env("PATH", &path)
        .env("TMPDIR", home)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_millis(200));
    drop(child.stdin.take());
    assert!(child.wait().unwrap().success());
    assert!(!called.exists(), "taskkill 間という");
}

#[test]
fn nothing_happens_without_claude() {
    let dir = tempfile::tempdir().unwrap();
    let steps = steps_with(Agent::Claude, &shell("sh"), "", false, "-c");
    let mut env = env(dir.path(), "/apps/malakt-mahoz");
    env[0].1 = "/usr/bin:/bin".into();
    if std::path::Path::new("/usr/bin/claude").exists() {
        return;
    }
    assert_eq!(register(&steps, &env), Ok(false));
}

#[test]
fn a_failed_registration_carries_the_reason() {
    let dir = tempfile::tempdir().unwrap();
    fake_claude(dir.path());
    let steps = steps_with(Agent::Claude, &shell("sh"), "", false, "-c");
    let mut env = env(dir.path(), "/apps/malakt-mahoz");
    env.push(("FAKE_FAIL".into(), "1".into()));
    assert_eq!(register(&steps, &env), Err("う人間中で一番獰".to_owned()));
}
