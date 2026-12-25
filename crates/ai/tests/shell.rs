#![cfg(feature = "desktop")]

use std::sync::mpsc;
use std::time::{Duration, Instant};

use malakt_ai::shell::*;

#[cfg(unix)]
#[test]
fn paced_output_waits_for_the_receiver() {
    let (tx, rx) = std::sync::mpsc::sync_channel::<(Instant, Vec<Event>)>(0);
    let handle = spawn_paced(&Spec::shell("yes q7xk2mvp"), move |batch| {
        tx.send((Instant::now(), batch)).is_ok()
    })
    .unwrap();
    let mut got = Vec::new();
    for _ in 0..8 {
        got.push(rx.recv_timeout(Duration::from_secs(10)).unwrap());
        std::thread::sleep(Duration::from_millis(40));
    }
    assert!(!handle.is_done());
    for (_, batch) in &got {
        assert!(
            !batch.is_empty() && batch.len() <= PACED_MAX,
            "{}",
            batch.len()
        );
        assert!(batch.iter().all(|e| *e == Event::Stdout("q7xk2mvp".into())));
    }
    for pair in got.windows(2) {
        assert!(
            pair[1].0 - pair[0].0 >= PACED_EVERY,
            "{:?}",
            pair[1].0 - pair[0].0
        );
    }
    handle.kill().unwrap();
    let exited = std::iter::from_fn(|| rx.recv_timeout(Duration::from_secs(10)).ok())
        .take(1000)
        .any(|(_, batch)| batch.iter().any(|e| matches!(e, Event::Exit(_))));
    assert!(exited);
    assert!(handle.is_done());
}

#[cfg(target_os = "linux")]
#[test]
fn background_commands_run_at_a_lower_priority() {
    let check =
        "nice; sh -c nice; cut -d' ' -f19 /proc/self/stat; ionice -p $$ 2>/dev/null || true";
    let lower = Shell::Unix {
        program: "sh".into(),
    }
    .background_spec(check);
    assert!(lower.background);
    let (code, out, all) = run(&lower).unwrap();
    assert_eq!(code, Some(0), "{all}");
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(&lines[..3], ["10", "10", "10"], "{out}");
    if let Some(io) = lines.get(3) {
        assert_eq!(*io, "best-effort: prio 7", "{out}");
    }
    let normal = Shell::Unix {
        program: "sh".into(),
    }
    .spec("nice");
    assert!(!normal.background);
    assert_eq!(run(&normal).unwrap().1.trim(), "0");
}

#[test]
fn an_installed_program_is_found_on_the_path() {
    let probe = if cfg!(windows) { "cmd" } else { "sh" };
    assert!(installed(probe));
    assert!(!installed("q7xk2mvp-y9fz3wqd"));
}

fn collect(spec: &Spec) -> (Handle, mpsc::Receiver<Event>) {
    let (tx, rx) = mpsc::channel();
    let tx = std::sync::Mutex::new(tx);
    let handle = spawn(spec, move |event| {
        let _ = tx.lock().unwrap().send(event);
    })
    .unwrap();
    (handle, rx)
}

fn wait_exit(rx: &mpsc::Receiver<Event>) -> (Vec<Event>, Option<i32>) {
    let mut events = Vec::new();
    loop {
        match rx
            .recv_timeout(Duration::from_secs(120))
            .expect("ったばかり")
        {
            Event::Exit(code) => return (events, code),
            other => events.push(other),
        }
    }
}

#[test]
fn output_and_exit_code_are_delivered() {
    let command = if cfg!(windows) {
        "echo out; [Console]::Error.WriteLine('err'); exit 3"
    } else {
        "echo out; echo err >&2; exit 3"
    };
    let (_, rx) = collect(&Spec::shell(command));
    let (events, code) = wait_exit(&rx);
    assert_eq!(code, Some(3));
    assert!(events.contains(&Event::Stdout("out".into())));
    assert!(events
        .iter()
        .any(|e| matches!(e, Event::Stderr(s) if s.trim() == "err")));
}

#[test]
fn a_running_command_can_be_killed_with_its_children() {
    let command = if cfg!(windows) {
        "ping -n 60 127.0.0.1"
    } else {
        "sleep 60 & sleep 60"
    };
    let started = Instant::now();
    let (handle, rx) = collect(&Spec::shell(command));
    std::thread::sleep(Duration::from_millis(300));
    handle.kill().unwrap();
    let (_, code) = wait_exit(&rx);
    assert!(started.elapsed() < Duration::from_secs(20));
    assert_ne!(code, Some(0));
    handle.kill().unwrap();
}

#[test]
fn a_stop_ends_what_a_finished_command_left_running() {
    let spec = if cfg!(windows) {
        Shell::Cmd.spec("start /b ping -n 60 127.0.0.1")
    } else {
        Spec::shell("echo q7xk2mvp; sleep 60 &")
    };
    let (handle, rx) = collect(&spec);
    let first = rx.recv_timeout(Duration::from_secs(120)).unwrap();
    assert!(matches!(first, Event::Stdout(_)), "{first:?}");
    std::thread::sleep(Duration::from_millis(300));
    assert!(!handle.is_done());
    let stopped = Instant::now();
    handle.kill().unwrap();
    wait_exit(&rx);
    assert!(stopped.elapsed() < Duration::from_secs(20));
    assert!(handle.is_done());
}

#[cfg(windows)]
#[test]
fn a_stop_leaves_an_app_that_the_command_opened_and_let_go() {
    let open = "powershell -NoProfile -Command \"(Start-Process charmap -WindowStyle Hidden -PassThru).Id\"";
    let (handle, rx) = collect(&Shell::Cmd.spec(&format!("{open} & ping -n 60 127.0.0.1")));
    let mut lines = std::iter::from_fn(|| rx.recv_timeout(Duration::from_secs(120)).ok());
    let app: u32 = lines
        .find_map(|event| match event {
            Event::Stdout(line) => line.trim().parse().ok(),
            _ => None,
        })
        .unwrap();
    assert!(lines.any(|event| matches!(event, Event::Stdout(line) if line.contains("127.0.0.1"))));
    let stopped = Instant::now();
    handle.kill().unwrap();
    let (_, code) = wait_exit(&rx);
    assert!(stopped.elapsed() < Duration::from_secs(20));
    assert_ne!(code, Some(0));
    let list = std::process::Command::new("tasklist")
        .args(["/NH", "/FI", &format!("PID eq {app}")])
        .output()
        .unwrap();
    let list = String::from_utf8_lossy(&list.stdout).into_owned();
    assert!(list.contains("charmap.exe"), "{list}");
    let ended = std::process::Command::new("taskkill")
        .args(["/PID", &app.to_string(), "/T", "/F"])
        .status()
        .unwrap();
    assert!(ended.success());
}

#[test]
fn a_program_left_open_by_a_command_keeps_running_after_the_command_ends() {
    let dir = tempfile::tempdir().unwrap();
    let note = dir.path().join("q7xk2mvp");
    let command = if cfg!(windows) {
        format!(
            "Start-Process -WindowStyle Hidden cmd '/c ping -n 3 127.0.0.1 >NUL & echo q7xk2mvp>\"{}\"'",
            note.display()
        )
    } else {
        format!(
            "(sleep 2; echo q7xk2mvp > '{}') >/dev/null 2>&1 &",
            note.display()
        )
    };
    let (handle, rx) = collect(&Spec::shell(&command));
    let (events, code) = wait_exit(&rx);
    assert_eq!(code, Some(0), "{events:?}");
    handle.kill().unwrap();
    let until = Instant::now() + Duration::from_secs(120);
    while !std::fs::read_to_string(&note).is_ok_and(|text| text.trim() == "q7xk2mvp") {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(target_os = "linux")]
mod wsl_job {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    const LEAVE_BEHIND: &str = "setsid sleep 600 </dev/null >/dev/null 2>&1 & echo $!; wait";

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
while [ "$1" != -- ]; do shift; done
shift
exec "$@"
"#;

    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn one() -> std::sync::MutexGuard<'static, ()> {
        ONE.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn ubuntu() -> Shell {
        Shell::Wsl {
            distro: "q7xk2mvp".into(),
        }
    }

    fn fake_wsl(dir: &std::path::Path, mut spec: Spec) -> Spec {
        let program = dir.join("wsl.exe");
        if !program.exists() {
            std::fs::write(&program, FAKE_WSL).unwrap();
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        spec.program = program.display().to_string();
        spec
    }

    fn refuses(dir: &std::path::Path, times: usize) {
        std::fs::write(dir.join("wsl.exe.refuse"), times.to_string()).unwrap();
    }

    fn started(dir: &std::path::Path, kind: &str) -> Vec<String> {
        std::fs::read_to_string(dir.join("wsl.exe.log"))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| line.strip_prefix(kind)?.strip_prefix(' '))
            .map(str::to_owned)
            .collect()
    }

    fn alive(pid: &str) -> bool {
        std::path::Path::new(&format!("/proc/{pid}")).exists()
            && !std::fs::read_to_string(format!("/proc/{pid}/stat"))
                .unwrap_or_default()
                .contains(") Z ")
    }

    fn ends(pid: &str) -> bool {
        let until = Instant::now() + Duration::from_secs(15);
        while alive(pid) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(50));
        }
        !alive(pid)
    }

    fn nothing_is_left(dir: &std::path::Path) {
        assert!(wait_for_wsl_ends(Duration::from_secs(30)));
        for pid in started(dir, "run").iter().chain(&started(dir, "end")) {
            assert!(ends(pid), "吾輩は猫である {pid}");
        }
        assert_eq!(wsl_load().live, 0);
    }

    fn collect_soon(spec: &Spec, waits: &[Duration]) -> (Handle, mpsc::Receiver<Event>) {
        let (tx, rx) = mpsc::channel();
        let tx = std::sync::Mutex::new(tx);
        let handle = spawn_retrying(
            spec,
            move |event| {
                let _ = tx.lock().map(|tx| tx.send(event));
            },
            waits,
        )
        .unwrap();
        (handle, rx)
    }

    fn said(events: &[Event], text: &str) -> bool {
        events.iter().any(|event| match event {
            Event::Stdout(line) | Event::Stderr(line) => line.contains(text),
            Event::Exit(_) => false,
        })
    }

    const SOON: Duration = Duration::from_millis(10);

    #[test]
    fn stopping_a_wsl_run_ends_what_it_started_in_another_session() {
        let _one = one();
        let dir = tempfile::tempdir().unwrap();
        let (handle, rx) = collect(&fake_wsl(dir.path(), ubuntu().spec(LEAVE_BEHIND)));
        let pid = loop {
            match rx.recv_timeout(Duration::from_secs(30)).unwrap() {
                Event::Stdout(line) if !line.trim().is_empty() => break line.trim().to_owned(),
                _ => {}
            }
        };
        assert!(alive(&pid));
        assert_eq!(wsl_load().live, 1);
        let wsl_pid: u32 = started(dir.path(), "run")[0].parse().unwrap();
        assert!(handle.is_running(wsl_pid));
        handle.kill().unwrap();
        assert!(wait_for_wsl_ends(Duration::from_secs(30)));
        assert!(!alive(&pid), "猫である {pid}");
        let (events, _) = wait_exit(&rx);
        assert!(!said(&events, WSL_STARTED));
        assert!(handle.is_done());
        assert!(!handle.is_running(wsl_pid));
        assert_eq!(started(dir.path(), "run").len(), 1);
        assert_eq!(started(dir.path(), "end").len(), 1);
        nothing_is_left(dir.path());
    }

    #[test]
    fn a_wsl_conversation_ends_what_it_started_once_it_has_its_answer() {
        let _one = one();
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

    #[test]
    fn a_wsl_conversation_that_ends_when_its_input_closes_starts_one_session() {
        let _one = one();
        let dir = tempfile::tempdir().unwrap();
        let spec = fake_wsl(
            dir.path(),
            ubuntu().program_spec("sh", &["-c", "'read a; echo \"w8dz $a\"; cat >/dev/null'"]),
        );
        for round in 1..=3 {
            let lines = converse(
                &spec,
                &["y9fz3wqd".to_owned()],
                |read| !read.is_empty(),
                Duration::from_secs(30),
            )
            .unwrap();
            assert_eq!(lines, ["w8dz y9fz3wqd"]);
            assert_eq!(started(dir.path(), "run").len(), round);
            assert_eq!(started(dir.path(), "end").len(), 0);
            nothing_is_left(dir.path());
        }
    }

    #[test]
    fn a_wsl_conversation_tells_a_missing_program_from_one_that_ended_and_keeps_what_it_said() {
        let _one = one();
        let dir = tempfile::tempdir().unwrap();
        let talk = |program: &str, args: &[&str]| {
            converse(
                &fake_wsl(dir.path(), ubuntu().program_spec(program, args)),
                &["y9fz3wqd".to_owned()],
                |_| false,
                Duration::from_secs(30),
            )
            .unwrap_err()
        };
        let missing = talk("malakt-mahoz-q7xk2mvp", &[]);
        assert_eq!(missing.kind(), std::io::ErrorKind::NotFound);
        assert!(
            missing.to_string().contains("malakt-mahoz-q7xk2mvp"),
            "{missing}"
        );
        let ended = talk("sh", &["-c", "'read a; echo \"w8dz $a\" >&2; exit 3'"]);
        assert_eq!(ended.kind(), std::io::ErrorKind::UnexpectedEof);
        assert!(ended.to_string().contains("w8dz y9fz3wqd"), "{ended}");
        assert!(!ended.to_string().contains(WSL_STARTED), "{ended}");
        assert_eq!(started(dir.path(), "run").len(), 2);
        nothing_is_left(dir.path());
    }

    #[test]
    fn a_refused_wsl_run_is_started_again_and_only_the_run_is_told() {
        let _one = one();
        let dir = tempfile::tempdir().unwrap();
        refuses(dir.path(), 2);
        let spec = fake_wsl(dir.path(), ubuntu().spec("echo w8dz"));
        let (handle, rx) = collect_soon(&spec, &[SOON; 4]);
        let (events, code) = wait_exit(&rx);
        assert_eq!(code, Some(0));
        assert!(events.contains(&Event::Stdout("w8dz".into())));
        assert!(!said(&events, "Wsl/Service"));
        assert!(!said(&events, "猫である"));
        assert!(handle.is_done());
        assert_eq!(started(dir.path(), "run").len(), 3);
        nothing_is_left(dir.path());
    }

    #[test]
    fn a_wsl_that_keeps_refusing_tells_what_it_said_and_how_many_runs_there_are() {
        let _one = one();
        let dir = tempfile::tempdir().unwrap();
        refuses(dir.path(), 9);
        let spec = fake_wsl(dir.path(), ubuntu().spec("echo w8dz"));
        let (handle, rx) = collect_soon(&spec, &[SOON; 2]);
        let (events, code) = wait_exit(&rx);
        assert_eq!(code, Some(255));
        assert!(events.contains(&Event::Stdout("Error code: Wsl/Service/q7xk2mvp".into())));
        assert!(!events.contains(&Event::Stdout("w8dz".into())));
        let note = wsl_refusal_note(3, WslLoad { live: 0, recent: 0 }, None);
        let head = note.split('。').next().unwrap();
        assert!(said(&events, head), "{events:?}");
        assert!(said(&events, "3 回試しました"), "{events:?}");
        assert!(said(&events, "WSL の実行は 0 個"), "{events:?}");
        assert!(handle.is_done());
        assert_eq!(started(dir.path(), "run").len(), 3);
        nothing_is_left(dir.path());
    }

    #[test]
    fn a_wsl_run_that_started_is_not_started_again() {
        let _one = one();
        let dir = tempfile::tempdir().unwrap();
        let spec = fake_wsl(
            dir.path(),
            ubuntu().spec("echo Wsl/Service/q7xk2mvp; exit 3"),
        );
        let (_, rx) = collect_soon(&spec, &[SOON; 4]);
        let (events, code) = wait_exit(&rx);
        assert_eq!(code, Some(3));
        assert!(events.contains(&Event::Stdout("Wsl/Service/q7xk2mvp".into())));
        assert!(!said(&events, "回試しました"));
        assert_eq!(started(dir.path(), "run").len(), 1);
        nothing_is_left(dir.path());
    }

    #[test]
    fn stopping_while_a_refused_wsl_run_waits_ends_it_without_another_start() {
        let _one = one();
        let dir = tempfile::tempdir().unwrap();
        refuses(dir.path(), 9);
        let spec = fake_wsl(dir.path(), ubuntu().spec("echo w8dz"));
        let (handle, rx) = collect_soon(&spec, &[Duration::from_secs(600)]);
        let run = loop {
            match started(dir.path(), "run").first() {
                Some(pid) => break pid.clone(),
                None => std::thread::sleep(Duration::from_millis(20)),
            }
        };
        assert!(ends(&run));
        std::thread::sleep(Duration::from_millis(300));
        assert!(!handle.is_done());
        handle.kill().unwrap();
        let (_, code) = wait_exit(&rx);
        assert_eq!(code, None);
        assert!(handle.is_done());
        assert_eq!(started(dir.path(), "run").len(), 1);
        nothing_is_left(dir.path());
    }

    #[test]
    fn a_refused_wsl_conversation_is_started_again() {
        let _one = one();
        let dir = tempfile::tempdir().unwrap();
        let spec = fake_wsl(
            dir.path(),
            ubuntu().program_spec("sh", &["-c", "'read a; echo \"w8dz $a\"; cat >/dev/null'"]),
        );
        let talk = |waits: &[Duration]| {
            converse_retrying(
                &spec,
                &["y9fz3wqd".to_owned()],
                |read| !read.is_empty(),
                Duration::from_secs(30),
                waits,
            )
        };
        refuses(dir.path(), 1);
        assert_eq!(talk(&[SOON; 4]).unwrap(), ["w8dz y9fz3wqd"]);
        assert_eq!(started(dir.path(), "run").len(), 2);
        refuses(dir.path(), 9);
        let refused = talk(&[SOON]).unwrap_err();
        assert_eq!(refused.kind(), std::io::ErrorKind::ConnectionRefused);
        assert!(
            refused.to_string().contains("Wsl/Service/q7xk2mvp"),
            "{refused}"
        );
        assert!(refused.to_string().contains("2 回試しました"), "{refused}");
        assert_eq!(started(dir.path(), "run").len(), 4);
        nothing_is_left(dir.path());
    }

    #[test]
    fn wsl_runs_that_end_by_themselves_leave_no_session() {
        let _one = one();
        let dir = tempfile::tempdir().unwrap();
        let before = wsl_load().recent;
        for _ in 0..5 {
            let (code, out, _) = run(&fake_wsl(dir.path(), ubuntu().spec("echo w8dz"))).unwrap();
            assert_eq!((code, out.trim()), (Some(0), "w8dz"));
        }
        assert_eq!(started(dir.path(), "run").len(), 5);
        assert_eq!(started(dir.path(), "end").len(), 0);
        assert!(wsl_load().recent >= before.min(1) + 4);
        nothing_is_left(dir.path());
    }
}

#[test]
fn a_missing_program_fails_to_start() {
    let spec = Spec::direct("malakt-mahoz-no-such-program", vec!["a".into()]);
    assert_eq!(spec.display, "malakt-mahoz-no-such-program a");
    let error = spawn(&spec, |_| {}).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
}

#[test]
fn text_is_fed_to_standard_input() {
    let mut spec = if cfg!(windows) {
        Spec::direct("findstr", vec!["a".into()])
    } else {
        Spec::direct("sh", Vec::new())
    };
    spec.stdin = Some(if cfg!(windows) {
        "abc\r\n".into()
    } else {
        "echo \"$MALAKT_TEST\" abc\n".into()
    });
    spec.env.push(("MALAKT_TEST".into(), "x y".into()));
    let (_, rx) = collect(&spec);
    let (events, code) = wait_exit(&rx);
    assert_eq!(code, Some(0));
    let line = if cfg!(windows) { "abc" } else { "x y abc" };
    assert!(events.contains(&Event::Stdout(line.into())), "{events:?}");
}

#[test]
fn env_and_cwd_are_passed() {
    let dir = tempfile::tempdir().unwrap();
    let mut spec = Spec::shell(if cfg!(windows) {
        "echo $env:MALAKT_TEST; (Get-Location).Path"
    } else {
        "echo $MALAKT_TEST; pwd"
    });
    let value = "泣いていた";
    spec.env.push(("MALAKT_TEST".into(), value.into()));
    spec.cwd = Some(dir.path().to_owned());
    let (_, rx) = collect(&spec);
    let (events, code) = wait_exit(&rx);
    assert_eq!(code, Some(0));
    assert_eq!(events[0], Event::Stdout(value.into()));
    let name = dir
        .path()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .to_string();
    assert!(matches!(&events[1], Event::Stdout(s) if s.contains(&name)));
}

#[test]
fn a_conversation_reads_answers_until_the_last_one_and_stops_the_program() {
    let command = if cfg!(windows) {
        "$a = [Console]::In.ReadLine(); $b = [Console]::In.ReadLine(); echo \"r4 $a\"; echo \"k8 $b\"; Start-Sleep 60"
    } else {
        "read a; read b; echo \"r4 $a\"; echo \"k8 $b\"; sleep 60"
    };
    let started = Instant::now();
    let lines = ["q7".to_owned(), "w2".to_owned()];
    let read = converse(
        &Spec::shell(command),
        &lines,
        |read| read.last().is_some_and(|line| line.starts_with("k8")),
        Duration::from_secs(30),
    )
    .unwrap();
    assert_eq!(read, ["r4 q7", "k8 w2"]);
    assert!(started.elapsed() < Duration::from_secs(25));
}

#[test]
fn a_conversation_without_an_answer_times_out() {
    let quiet = converse(
        &Spec::shell(if cfg!(windows) {
            "Start-Sleep 60"
        } else {
            "sleep 60"
        }),
        &[],
        |_| true,
        Duration::from_millis(500),
    )
    .unwrap_err();
    assert_eq!(quiet.kind(), std::io::ErrorKind::TimedOut);
}

#[test]
fn running_collects_standard_output_apart_from_everything() {
    let command = if cfg!(windows) {
        "echo h3; [Console]::Error.WriteLine('q9')"
    } else {
        "echo h3; echo q9 >&2"
    };
    let (code, stdout, all) = run(&Spec::shell(command)).unwrap();
    assert_eq!(code, Some(0));
    assert_eq!(stdout, "h3\n");
    assert!(all.contains("h3\n") && all.contains("q9"), "{all}");
}
