#![cfg(feature = "desktop")]

use malakt_ai::agent::{spec, Cli, Run};
use malakt_ai::shell::Shell;
#[cfg(unix)]
use malakt_ai::shell::Spec;

fn run(cli: Cli, resume: bool) -> Run {
    Run {
        cli,
        program: cli.program().into(),
        session: (resume || cli.names_session()).then(|| "q7xk2mvp".to_owned()),
        resume,
        prompt: "PR #12 を「レビュー」して".into(),
        options: " --model sonnet ".into(),
        inner_dir: None,
        reads: Vec::new(),
    }
}

#[cfg(unix)]
fn spec_of(shell: &Shell, run: &Run) -> Spec {
    spec(
        shell,
        run,
        &std::env::temp_dir().join("malakt-mahoz-agent-test"),
    )
    .unwrap()
    .0
}

#[cfg(unix)]
fn bash() -> Shell {
    Shell::Unix {
        program: "bash".into(),
    }
}

#[cfg(unix)]
#[test]
fn a_long_prompt_reaches_every_cli_through_stdin() {
    let prompt = "k3vn8rtc吾輩は猫である。".repeat(20_000);
    for cli in Cli::ALL {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join(cli.program());
        std::fs::write(&program, "#!/bin/sh\nwc -c\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut long = run(cli, true);
        long.program = program.display().to_string();
        long.prompt = prompt.clone();
        let spec = spec_of(&bash(), &long);
        let expected = spec.stdin.as_ref().unwrap().len();
        assert!(expected >= prompt.len());
        let (tx, rx) = std::sync::mpsc::channel();
        malakt_ai::shell::spawn(&spec, move |event| {
            let _ = tx.send(event);
        })
        .unwrap();
        let mut out = Vec::new();
        loop {
            match rx.recv_timeout(std::time::Duration::from_secs(30)).unwrap() {
                malakt_ai::shell::Event::Exit(code) => {
                    assert_eq!(code, Some(0), "{cli:?} {out:?}");
                    break;
                }
                malakt_ai::shell::Event::Stdout(line) => out.push(line),
                malakt_ai::shell::Event::Stderr(_) => {}
            }
        }
        assert_eq!(
            out.last().map(|l| l.trim()),
            Some(expected.to_string().as_str()),
            "{cli:?}"
        );
    }
}

#[cfg(windows)]
fn a_long_prompt_reaches(cli: Cli, shell: &Shell) {
    let prompt = "q7xk2mvp".repeat(20_000);
    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("k3vn8rtc.cmd");
    let received = dir.path().join("w5t2n6");
    let url = received.display().to_string().replace('\\', "/");
    std::fs::write(
        &program,
        format!("@echo off\r\ncurl.exe -sS -T - \"file:///{url}\"\r\n"),
    )
    .unwrap();
    let mut long = run(cli, true);
    long.program = program.display().to_string();
    long.prompt = prompt.clone();
    let (spec, _file) = spec(shell, &long, dir.path()).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    malakt_ai::shell::spawn(&spec, move |event| {
        let _ = tx.send(event);
    })
    .unwrap();
    let mut out = Vec::new();
    loop {
        match rx.recv_timeout(std::time::Duration::from_secs(60)).unwrap() {
            malakt_ai::shell::Event::Exit(code) => {
                assert_eq!(code, Some(0), "{cli:?} {shell:?} {out:?}");
                break;
            }
            malakt_ai::shell::Event::Stdout(line) => out.push(line),
            malakt_ai::shell::Event::Stderr(line) => out.push(line),
        }
    }
    let received = std::fs::read(received).unwrap();
    let received = String::from_utf8_lossy(&received);
    assert!(
        received.contains(&prompt),
        "{cli:?} {shell:?} {} {out:?}",
        received.len()
    );
}

#[cfg(windows)]
fn powershell() -> Shell {
    Shell::PowerShell {
        program: "powershell.exe".into(),
        legacy: true,
    }
}

#[cfg(windows)]
#[test]
fn a_long_prompt_reaches_cursor_from_powershell() {
    a_long_prompt_reaches(Cli::Cursor, &powershell());
}

#[cfg(windows)]
#[test]
fn a_long_prompt_reaches_cursor_from_cmd() {
    a_long_prompt_reaches(Cli::Cursor, &Shell::Cmd);
}

#[cfg(windows)]
#[test]
fn a_long_prompt_reaches_agy_from_powershell() {
    a_long_prompt_reaches(Cli::Agy, &powershell());
}

#[cfg(windows)]
#[test]
fn a_long_prompt_reaches_agy_from_cmd() {
    a_long_prompt_reaches(Cli::Agy, &Shell::Cmd);
}
