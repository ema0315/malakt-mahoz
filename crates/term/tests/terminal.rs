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
    use malakt_term::{style, Action, Button, Caret, Key, Select};

    fn cell(s: &malakt_term::Snapshot, col: usize, row: usize) -> malakt_term::Cell {
        s.cells[row * s.cols + col]
    }

    #[test]
    fn colors_and_styles_are_kept_per_cell() {
        let script = r"printf '\033[31mR\033[0m\033[38;5;208mO\033[0m\033[38;2;1;2;3mT\033[0m\033[1mB\033[0m\033[4mU\033[0m\033[7mI\033[0m\033[48;2;10;20;30mG\033[0m'; sleep 5";
        let (terminal, _rx) = start(&shell(script));
        wait(&terminal, "ROTBUIG", |s| s.line(0) == "ROTBUIG");
        let s = terminal.snapshot();
        assert_eq!(cell(&s, 0, 0).fg, 0xff7b72);
        assert_eq!(cell(&s, 1, 0).fg, 0xff8700);
        assert_eq!(cell(&s, 2, 0).fg, 0x010203);
        assert_ne!(cell(&s, 3, 0).style & style::BOLD, 0);
        assert_ne!(cell(&s, 4, 0).style & style::UNDERLINE, 0);
        assert_eq!(cell(&s, 5, 0).fg, malakt_term::BACKGROUND);
        assert_eq!(cell(&s, 5, 0).bg, malakt_term::FOREGROUND);
        assert_eq!(cell(&s, 6, 0).bg, 0x0a141e);
        assert_eq!(cell(&s, 7, 0).bg, malakt_term::BACKGROUND);
    }

    #[test]
    fn wide_characters_take_two_cells() {
        let (terminal, _rx) = start(&shell("printf 'aあb'; sleep 5"));
        wait(&terminal, "aあb", |s| s.line(0) == "aあb");
        let s = terminal.snapshot();
        assert_eq!(cell(&s, 1, 0).c, 'あ');
        assert_ne!(cell(&s, 1, 0).style & style::WIDE, 0);
        assert_ne!(cell(&s, 2, 0).style & style::SPACER, 0);
        assert_eq!(cell(&s, 3, 0).c, 'b');
        assert_eq!(s.cursor, Some((4, 0, Caret::Block)));
    }

    #[test]
    fn a_url_that_wraps_is_one_link() {
        let url = "https://ij8nrifm.example/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/end";
        let (terminal, _rx) = start(&shell(&format!("printf 'go {url}. ok'; sleep 5")));
        wait(&terminal, "url", |s| s.line(1).ends_with(". ok"));
        let link = terminal.link_at((2, 1)).expect("リンク");
        assert_eq!(link.url, url);
        assert_eq!(link.cells.first(), Some(&(3, 0)));
        assert_eq!(link.cells.len(), url.len());
        assert_eq!(terminal.link_at((0, 0)), None);
        let dot = url.len() + 3 - 40;
        assert_eq!(terminal.link_at((dot, 1)), None);
    }

    #[test]
    fn a_hyperlink_opens_its_own_url() {
        let script = r"printf 'a \033]8;;https://ij8nrifm.example/x\033\\here\033]8;;\033\\ b \033]8;;file:///etc\033\\f\033]8;;\033\\'; sleep 5";
        let (terminal, _rx) = start(&shell(script));
        wait(&terminal, "here", |s| s.line(0) == "a here b f");
        let link = terminal.link_at((3, 0)).expect("リンク");
        assert_eq!(link.url, "https://ij8nrifm.example/x");
        assert_eq!(link.cells, [(2, 0), (3, 0), (4, 0), (5, 0)]);
        assert_eq!(terminal.link_at((9, 0)), None);
        assert_eq!(terminal.link_at((7, 0)), None);
    }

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
    fn old_output_is_dropped_past_the_scrollback_limit() {
        let lines = malakt_term::SCROLLBACK + 500;
        let (terminal, rx) = start(&shell(&format!(
            "i=0; while [ $i -lt {lines} ]; do echo line$i; i=$((i+1)); done"
        )));
        assert_eq!(wait_exit(&rx), Some(0));
        let last = format!("line{}", lines - 1);
        wait(&terminal, "最後の行", |s| s.text().contains(&last));
        assert_eq!(terminal.snapshot().history, malakt_term::SCROLLBACK);
        terminal.wheel(3, (0, 0), &Key::default());
        let s = terminal.snapshot();
        assert_eq!(s.offset, 3);
        assert_eq!(s.cursor, None);
        terminal.input("x");
        assert_eq!(terminal.snapshot().offset, 0);
        terminal.page(true);
        assert_eq!(terminal.snapshot().offset, 10);
        terminal.to_bottom();
        assert_eq!(terminal.snapshot().offset, 0);
    }

    #[test]
    fn text_can_be_selected_and_read() {
        let (terminal, _rx) = start(&shell("echo 'hello world'; echo second; sleep 5"));
        wait(&terminal, "second", |s| s.text().contains("second"));
        assert_eq!(terminal.selected_text(), None);
        terminal.select(Select::Chars, (0, 0), false);
        terminal.select_to((4, 0), true);
        assert_eq!(terminal.selected_text().as_deref(), Some("hello"));
        let s = terminal.snapshot();
        assert_ne!(s.cells[0].style & style::SELECTED, 0);
        assert_eq!(s.cells[5].style & style::SELECTED, 0);
        terminal.select(Select::Words, (7, 0), false);
        assert_eq!(terminal.selected_text().as_deref(), Some("world"));
        terminal.select(Select::Lines, (2, 1), false);
        assert_eq!(terminal.selected_text().as_deref(), Some("second\n"));
        terminal.select_all();
        assert!(terminal
            .selected_text()
            .unwrap()
            .starts_with("hello world\nsecond"));
        terminal.clear_selection();
        assert_eq!(terminal.selected_text(), None);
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
#[test]
fn the_folder_cmd_and_powershell_moved_to_is_read() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("q7xk2mvp")).unwrap();
    let profiles =
        malakt_term::profile::windows_profiles(&[], |program| program == "powershell.exe");
    assert_eq!(profiles.len(), 2);
    for profile in profiles {
        let options = Options::of(&profile, Some(dir.path().to_owned()));
        let (terminal, _rx) = start(&options);
        let here = |terminal: &Terminal| {
            terminal
                .own_dir()
                .map(|dir| dir.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        let wait = |what: &str, ready: &dyn Fn(&str) -> bool| {
            let started = Instant::now();
            while !ready(&here(&terminal)) {
                assert!(
                    started.elapsed() < Duration::from_secs(40),
                    "{} {what} 捕えて煮て。フォルダー: {}。知らせ: {:?}。画面:\n{}",
                    profile.id,
                    here(&terminal),
                    terminal.reported_dir(),
                    terminal.snapshot().text()
                );
                std::thread::sleep(Duration::from_millis(50));
            }
        };
        wait("起動", &|dir| {
            !dir.is_empty() && !dir.ends_with("q7xk2mvp")
        });
        std::thread::sleep(Duration::from_secs(3));
        terminal.input("cd q7xk2mvp\r");
        wait("移動", &|dir| dir.ends_with("q7xk2mvp"));
    }
}
