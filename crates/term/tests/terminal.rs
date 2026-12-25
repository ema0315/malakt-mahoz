use std::sync::mpsc;
use std::time::{Duration, Instant};

use malakt_term::{Event, Options, Terminal};

fn shell(script: &str) -> Options {
    let (program, flag) = if cfg!(windows) {
        ("cmd.exe", "/C")
    } else {
        ("/bin/sh", "-c")
    };
    Options {
        program: program.into(),
        args: vec![flag.into(), script.into()],
        cols: 40,
        rows: 10,
        ..Default::default()
    }
}

fn start(options: &Options) -> (Terminal, mpsc::Receiver<Event>) {
    let (tx, rx) = mpsc::channel();
    let tx = std::sync::Mutex::new(tx);
    let terminal = Terminal::spawn(options, move |event| {
        let _ = tx.lock().unwrap().send(event);
    })
    .unwrap();
    (terminal, rx)
}

fn wait(terminal: &Terminal, what: &str, ready: impl Fn(&malakt_term::Snapshot) -> bool) {
    let started = Instant::now();
    loop {
        let snapshot = terminal.snapshot();
        if ready(&snapshot) {
            return;
        }
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "{what} 捕えて煮て。画面:\n{}",
            snapshot.text()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn wait_exit(rx: &mpsc::Receiver<Event>) -> Option<i32> {
    loop {
        match rx
            .recv_timeout(Duration::from_secs(20))
            .expect("ったばかり")
        {
            Event::Exit(code) => return code,
            _ => continue,
        }
    }
}

#[test]
fn output_and_exit_code_arrive() {
    let script = if cfg!(windows) {
        "echo hello& exit /b 3"
    } else {
        "echo hello; exit 3"
    };
    let (terminal, rx) = start(&shell(script));
    assert_eq!(wait_exit(&rx), Some(3));
    wait(&terminal, "hello", |s| s.text().contains("hello"));
    assert!(terminal.exited());
    terminal.input("x");
}

#[test]
fn a_missing_program_fails_to_start() {
    let options = Options {
        program: "malakt-mahoz-no-such-shell".into(),
        cols: 80,
        rows: 24,
        ..Default::default()
    };
    match Terminal::spawn(&options, |_| {}) {
        Err(_) => {}
        Ok(terminal) => {
            let started = Instant::now();
            while !terminal.exited() {
                assert!(started.elapsed() < Duration::from_secs(20));
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }
}

#[cfg(unix)]
mod unix {
    use super::*;
    use malakt_term::{Action, Button, Key};

    #[test]
    fn typed_keys_reach_the_program() {
        let (terminal, rx) = start(&shell("read line; echo \"got:$line\"; exit 0"));
        terminal.input("泣いていた");
        assert!(terminal.key(&Key {
            name: "enter",
            ..Default::default()
        }));
        assert_eq!(wait_exit(&rx), Some(0));
        wait(&terminal, "got", |s| s.text().contains("got:泣いていた"));
    }

    #[test]
    fn input_still_arrives_after_an_empty_one() {
        let (terminal, _rx) = start(&shell("read a; echo got-$a; read b; echo again-$b"));
        terminal.input("");
        terminal.write(Vec::new());
        terminal.paste("");
        terminal.input("one\r");
        wait(&terminal, "1 あっ", |s| s.text().contains("got-one"));
        terminal.input("");
        terminal.input("two\r");
        wait(&terminal, "2 あっ", |s| s.text().contains("again-two"));
    }

    #[test]
    fn the_input_place_is_known_while_the_cursor_is_hidden() {
        let (terminal, _rx) = start(&shell(
            "printf 'ab\\033[?25l'; read a; printf '\\033[?25hshown'; read b",
        ));
        wait(&terminal, "いた事だけは記", |s| {
            s.line(0) == "ab" && s.cursor.is_none()
        });
        assert_eq!(terminal.snapshot().input_at, Some((2, 0)));
        terminal.input("\r");
        wait(&terminal, "なかったただ", |s| {
            s.text().contains("shown") && s.cursor.is_some()
        });
        let shown = terminal.snapshot();
        assert_eq!(shown.cursor.map(|(col, row, _)| (col, row)), shown.input_at);
    }

    #[test]
    fn ctrl_c_interrupts_the_program() {
        let (terminal, rx) = start(&shell("echo ready; sleep 60"));
        wait(&terminal, "ready", |s| s.text().contains("ready"));
        let started = Instant::now();
        assert!(terminal.key(&Key {
            name: "c",
            ctrl: true,
            ..Default::default()
        }));
        assert_ne!(wait_exit(&rx), Some(0));
        assert!(started.elapsed() < Duration::from_secs(20));
    }

    #[test]
    fn the_program_sees_the_size_and_a_resize() {
        let (terminal, _rx) = start(&shell(
            "stty size; trap 'stty size' WINCH; while :; do sleep 0.05; done",
        ));
        wait(&terminal, "10 40", |s| s.line(0) == "10 40");
        terminal.resize(60, 20, (8, 16));
        assert_eq!(terminal.size(), (60, 20));
        wait(&terminal, "20 60", |s| s.text().contains("20 60"));
        assert_eq!(terminal.snapshot().cols, 60);
        assert_eq!(terminal.snapshot().rows, 20);
    }

    #[test]
    fn the_alternate_screen_comes_and_goes() {
        let (terminal, _rx) = start(&shell(
            r"echo main; printf '\033[?1049h\033[2J\033[HTUI'; read x; printf '\033[?1049l'; echo back; sleep 5",
        ));
        wait(&terminal, "TUI", |s| s.line(0) == "TUI");
        assert!(terminal.alt_screen());
        assert!(!terminal.snapshot().text().contains("main"));
        terminal.wheel(1, (0, 0), &Key::default());
        terminal.input("\r");
        wait(&terminal, "back", |s| s.text().contains("back"));
        assert!(!terminal.alt_screen());
        assert!(terminal.snapshot().text().contains("main"));
    }

    #[test]
    fn the_mouse_is_reported_to_a_program_that_asks() {
        let (terminal, _rx) = start(&shell(
            r"printf '\033[?1000h\033[?1006h'; stty raw -echo; dd bs=1 count=9 2>/dev/null | od -An -c; stty sane; sleep 5",
        ));
        let none = Key::default();
        assert!(!terminal.mouse(Button::Left, Action::Press, (2, 3), &none));
        wait(&terminal, "話であるしかしその当", |_| {
            terminal.mouse_mode()
        });
        assert!(terminal.mouse(Button::Left, Action::Press, (2, 3), &none));
        wait(&terminal, "報告", |s| {
            s.text()
                .split_whitespace()
                .collect::<String>()
                .contains("[<0;3;4M")
        });
        assert!(terminal.mouse(Button::None, Action::Move, (5, 5), &none));
    }

    #[test]
    fn a_paste_is_bracketed_when_the_program_asks() {
        let (terminal, _rx) = start(&shell(
            r"printf '\033[?2004h'; stty raw -echo; dd bs=1 count=15 2>/dev/null | od -An -c; stty sane; sleep 5",
        ));
        std::thread::sleep(Duration::from_millis(300));
        terminal.paste("a\nb");
        wait(&terminal, "貼り付け", |s| {
            let text: String = s.text().split_whitespace().collect();
            text.contains("[200~a\\rb033[201~")
        });
    }

    #[test]
    fn env_and_cwd_are_passed_and_the_title_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let mut options = shell(
            r"echo $MALAKT_TASK_TITLE $TERM $COLORTERM; pwd; printf '\033]0;my title\007'; sleep 5",
        );
        options.cols = 120;
        options
            .env
            .push(("MALAKT_TASK_TITLE".into(), "とい".into()));
        options.cwd = Some(dir.path().to_owned());
        let (terminal, rx) = start(&options);
        let name = dir
            .path()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_string();
        wait(&terminal, "pwd", |s| s.text().contains(&name));
        assert_eq!(terminal.snapshot().line(0), "とい xterm-256color truecolor");
        let started = Instant::now();
        loop {
            match rx.recv_timeout(Duration::from_secs(20)).unwrap() {
                Event::Title(Some(title)) => {
                    assert_eq!(title, "my title");
                    break;
                }
                _ => assert!(started.elapsed() < Duration::from_secs(20)),
            }
        }
    }

    #[test]
    fn dropping_the_terminal_ends_the_shell() {
        let dir = tempfile::tempdir().unwrap();
        let mark = dir.path().join("alive");
        let script = format!(
            "trap 'rm -f {0}; exit' HUP; touch {0}; echo ready; while :; do sleep 0.05; done",
            mark.display()
        );
        let (terminal, _rx) = start(&shell(&script));
        wait(&terminal, "ready", |s| s.text().contains("ready"));
        assert!(mark.exists());
        drop(terminal);
        let started = Instant::now();
        while mark.exists() {
            assert!(
                started.elapsed() < Duration::from_secs(20),
                "かりは何だかフワフ"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

#[cfg(unix)]
mod events {
    use super::*;
    use malakt_term::{Dump, Feed};
    use std::sync::{Arc, Mutex};

    fn next(rx: &mpsc::Receiver<Event>, wanted: impl Fn(&Event) -> bool) -> Event {
        let started = Instant::now();
        loop {
            let event = rx.recv_timeout(Duration::from_secs(20)).expect("間という");
            if wanted(&event) {
                return event;
            }
            assert!(started.elapsed() < Duration::from_secs(20));
        }
    }

    #[test]
    fn a_bell_a_copy_and_a_restored_title_reach_the_app() {
        let (_terminal, rx) = start(&shell(
            r"sleep 0.2; printf '\007'; printf '\033]52;c;44Gm44GE\007'; printf '\033[22;0t\033]0;q7\007\033[23;0t'; sleep 5",
        ));
        assert_eq!(next(&rx, |e| *e == Event::Bell), Event::Bell);
        assert_eq!(
            next(&rx, |e| matches!(e, Event::Copy(_))),
            Event::Copy("てい".into())
        );
        assert_eq!(
            next(&rx, |e| matches!(e, Event::Title(None))),
            Event::Title(None)
        );
    }

    #[test]
    fn color_and_size_queries_are_answered_to_the_program() {
        let mut options = shell(
            r"stty raw -echo; printf '\033]11;?\007\033[14t'; dd bs=1 count=36 2>/dev/null | od -An -c; stty sane; sleep 5",
        );
        options.cols = 120;
        let (terminal, _rx) = start(&options);
        wait(&terminal, "たし", |s| {
            let text: String = s.text().split_whitespace().collect();
            text.contains("]11;rgb:0f0f/1111/1515") && text.contains("[4;160;960t")
        });
    }

    #[test]
    fn a_watcher_gets_resizes_until_it_stops_watching() {
        let (terminal, _rx) = start(&shell("sleep 5"));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        let mut first = Dump::default();
        terminal.watch(
            3,
            |d| first = d,
            move |feed| {
                if let Feed::Resize { cols, rows } = feed {
                    log.lock().unwrap().push((cols, rows));
                }
            },
        );
        assert_eq!((first.cols, first.rows), (40, 10));
        terminal.resize(50, 12, (8, 16));
        terminal.unwatch(3);
        terminal.resize(60, 14, (8, 16));
        assert_eq!(*seen.lock().unwrap(), [(50, 12)]);
        assert!(!terminal.is_replica());
    }
}

#[cfg(unix)]
fn wait_dir(terminal: &Terminal, what: &str, ready: impl Fn(&str) -> bool) {
    let started = Instant::now();
    loop {
        let dir = terminal.reported_dir().unwrap_or_default();
        if ready(&dir) {
            return;
        }
        assert!(
            started.elapsed() < Duration::from_secs(40),
            "{what} 捕えて煮て。フォルダー: {dir}。画面:\n{}",
            terminal.snapshot().text()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(unix)]
#[test]
fn the_folder_a_program_reports_is_kept() {
    let options = shell(r"printf '\033]9;9;/q7xk2mvp/h3nd8wzr\033\\'; sleep 5");
    let (terminal, _rx) = start(&options);
    wait_dir(&terminal, "フォルダー", |dir| {
        dir == "/q7xk2mvp/h3nd8wzr"
    });
}

#[cfg(windows)]
fn the_folder_moved_to_is_read(id: &str) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("q7xk2mvp")).unwrap();
    let profiles =
        malakt_term::profile::windows_profiles(&[], |program| program == "powershell.exe");
    assert_eq!(profiles.len(), 2);
    let profile = profiles.iter().find(|profile| profile.id == id).unwrap();
    let options = Options::of(profile, Some(dir.path().to_owned()));
    let (terminal, _rx) = start(&options);
    let wait = |what: &str, ready: &dyn Fn(&str) -> bool| {
        let started = Instant::now();
        loop {
            let here = terminal
                .own_dir()
                .map(|dir| dir.to_string_lossy().into_owned())
                .unwrap_or_default();
            if ready(&here) {
                return;
            }
            assert!(
                started.elapsed() < Duration::from_secs(40),
                "{id} {what} 捕えて煮て。フォルダー: {here}。知らせ: {:?}。画面:\n{}",
                terminal.reported_dir(),
                terminal.snapshot().text()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    wait("起動", &|dir| {
        !dir.is_empty() && !dir.ends_with("q7xk2mvp")
    });
    wait("入力待ち", &|_| {
        terminal.snapshot().text().trim_end().ends_with('>')
    });
    terminal.input("cd q7xk2mvp\r");
    wait("移動", &|dir| dir.ends_with("q7xk2mvp"));
}

#[cfg(windows)]
#[test]
fn the_folder_cmd_moved_to_is_read() {
    the_folder_moved_to_is_read("cmd");
}

#[cfg(windows)]
#[test]
fn the_folder_powershell_moved_to_is_read() {
    the_folder_moved_to_is_read("powershell");
}
