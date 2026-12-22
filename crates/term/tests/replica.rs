use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use malakt_term::{Dump, Feed, Key, Options, Out, Terminal};

fn replica_of(cols: usize, rows: usize, bytes: &[u8]) -> (Terminal, mpsc::Receiver<Out>) {
    let (tx, rx) = mpsc::channel();
    let tx = Mutex::new(tx);
    let dump = Dump {
        cols,
        rows,
        bytes: bytes.to_vec(),
    };
    let terminal = Terminal::replica(
        &dump,
        move |out| {
            let _ = tx.lock().unwrap().send(out);
        },
        |_| {},
    );
    (terminal, rx)
}

fn same(b: &malakt_term::Snapshot, a: &malakt_term::Snapshot) {
    if let Some(at) =
        (0..a.cells.len().max(b.cells.len())).find(|&ix| a.cells.get(ix) != b.cells.get(ix))
    {
        panic!(
            "{at} もの（{} 行 {} 桁）たから別段恐: {:?} と {:?}\n{}",
            at / a.cols,
            at % a.cols,
            b.cells.get(at),
            a.cells.get(at),
            a.text()
        );
    }
    assert_eq!(b, a);
}

fn same_after_dump(a: &Terminal) -> Terminal {
    let dump = a.dump();
    let (b, _) = replica_of(dump.cols, dump.rows, &dump.bytes);
    same(&b.snapshot(), &a.snapshot());
    assert_eq!(b.check(), a.check());
    assert_eq!(b.scroll_lines(), a.scroll_lines());
    assert_eq!(b.mouse_mode(), a.mouse_mode());
    assert_eq!(b.alt_screen(), a.alt_screen());
    let (_, history) = a.scroll_lines();
    for back in [1, history / 2, history] {
        a.scroll_to(back);
        b.scroll_to(back);
        same(&b.snapshot(), &a.snapshot());
    }
    a.scroll_to(0);
    b.scroll_to(0);
    b
}

#[test]
fn a_replica_started_from_a_dump_shows_the_same_screen() {
    let mut out = String::new();
    for n in 0..30 {
        out.push_str(&format!("行 {n}\r\n"));
    }
    out.push_str("\x1b[1;31m段恐ろし\x1b[0m \x1b[2;3;4mニャー泣いていた\x1b[0m\r\n");
    out.push_str("\x1b[38;5;208m256色\x1b[48;2;10;20;30m RGB の背景 \x1b[0m\x1b[7mそれ\x1b[0m\r\n");
    out.push_str(
        "\x1b[4:3;58;2;255;0;0mした\x1b[0m \x1b[21mめて\x1b[0m \x1b[9m取り消し\x1b[0m\r\n",
    );
    out.push_str("0123456789012345678それは書生という人間中で一番獰\r\n");
    out.push_str(
        "か\u{3099}れ\u{3099} \x1b]8;;https://ij8nrifm.example/\x1b\\リンク\x1b]8;;\x1b\\ るし\r\n",
    );
    out.push_str("\x1b[44m\x1b[K\x1b[0m\r\n");
    out.push_str("\x1b[3;5H\x1b[32m\x1b[?2004h\x1b[?1h\x1b[?1002h\x1b[?1006h\x1b[5 q");
    let (a, _) = replica_of(20, 8, out.as_bytes());
    let b = same_after_dump(&a);
    for t in [&a, &b] {
        t.feed(Feed::Bytes("いとも".as_bytes()));
    }
    assert_eq!(b.snapshot(), a.snapshot());
    assert_eq!(b.check(), a.check());
}

#[test]
fn a_replica_of_a_full_screen_program_shows_the_same_screen() {
    let (a, _) = replica_of(
        30,
        6,
        "前の出力\r\n\x1b[?1049h\x1b[2J\x1b[H\x1b[1;44m 全画面 \x1b[0m\r\n\x1b[4;10Hここ"
            .as_bytes(),
    );
    assert!(a.alt_screen());
    same_after_dump(&a);
}

#[test]
fn a_replica_sends_what_is_typed_and_its_size_to_the_owner() {
    let (b, out) = replica_of(20, 5, b"\x1b[?2004h");
    b.input("ls");
    b.paste("a\nb");
    assert!(b.key(&Key {
        name: "enter",
        ..Default::default()
    }));
    b.resize(30, 6, (8, 16));
    let sent: Vec<Out> = out.try_iter().collect();
    assert_eq!(
        sent,
        vec![
            Out::Write {
                bytes: b"ls".to_vec(),
                typed: true
            },
            Out::Write {
                bytes: b"\x1b[200~a\rb\x1b[201~".to_vec(),
                typed: true
            },
            Out::Write {
                bytes: b"\r".to_vec(),
                typed: true
            },
            Out::Resize {
                cols: 30,
                rows: 6,
                cell: (8, 16)
            },
        ]
    );
    assert_eq!(b.snapshot().cols, 20);
    b.feed(Feed::Resize { cols: 30, rows: 6 });
    assert_eq!((b.snapshot().cols, b.snapshot().rows), (30, 6));
    b.feed(Feed::Bytes(b"\x1b[6n"));
    assert!(out.try_iter().next().is_none());
}

#[test]
fn a_replica_that_drifted_is_found_and_restarted() {
    let (a, _) = replica_of(20, 5, b"hello");
    let dump = a.dump();
    let (b, _) = replica_of(dump.cols, dump.rows, &dump.bytes);
    a.feed(Feed::Bytes(b" world"));
    assert_ne!(b.check(), a.check());
    b.restart(&a.dump());
    assert_eq!(b.check(), a.check());
    assert_eq!(b.snapshot(), a.snapshot());
}

enum Got {
    Bytes(Vec<u8>),
    Resize(usize, usize),
}

fn owned(feed: Feed<'_>) -> Got {
    match feed {
        Feed::Bytes(bytes) => Got::Bytes(bytes.to_vec()),
        Feed::Resize { cols, rows } => Got::Resize(cols, rows),
    }
}

fn give(replica: &Terminal, got: Got) {
    match got {
        Got::Bytes(bytes) => replica.feed(Feed::Bytes(&bytes)),
        Got::Resize(cols, rows) => replica.feed(Feed::Resize { cols, rows }),
    }
}

#[cfg(unix)]
#[test]
fn a_replica_follows_a_real_shell_and_types_into_it() {
    let options = Options {
        program: "/bin/sh".into(),
        args: vec![
            "-c".into(),
            "printf '\\033[1;32m憶し\\033[0m\\n'; for n in 1 2 3 4 5 6 7 8 9 10 11 12; do echo \"行 $n\"; done; \
             read line; echo \"たかと:$line\"; read wait; stty size; read end"
                .into(),
        ],
        cols: 40,
        rows: 6,
        ..Default::default()
    };
    let owner = Arc::new(Terminal::spawn(&options, |_| {}).unwrap());
    std::thread::sleep(Duration::from_millis(200));
    let (feeds, got) = mpsc::channel();
    let feeds = Arc::new(Mutex::new(feeds));
    let tap = || {
        let feeds = feeds.clone();
        move |feed: Feed<'_>| {
            let _ = feeds.lock().unwrap().send(owned(feed));
        }
    };
    let mut dump = Dump::default();
    owner.watch(7, |d| dump = d, tap());
    let (to_owner, outs) = mpsc::channel();
    let to_owner = Mutex::new(to_owner);
    let replica = Terminal::replica(
        &dump,
        move |out| {
            let _ = to_owner.lock().unwrap().send(out);
        },
        |_| {},
    );
    let settle = |what: &str, ready: &dyn Fn(&Terminal) -> bool| {
        let started = Instant::now();
        loop {
            while let Ok(out) = outs.try_recv() {
                owner.take_out(out);
            }
            while let Ok(feed) = got.try_recv() {
                give(&replica, feed);
            }
            if ready(&owner) && replica.check() == owner.check() {
                return;
            }
            if started.elapsed() > Duration::from_secs(3) && replica.check() != owner.check() {
                owner.watch(7, |d| replica.restart(&d), tap());
            }
            assert!(
                started.elapsed() < Duration::from_secs(20),
                "{what} 捕えて煮て。した感:\n{}\nと浮:\n{}",
                owner.snapshot().text(),
                replica.snapshot().text()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    settle("所でニャーニャー泣", &|t| {
        t.snapshot().text().contains("行 12")
    });
    replica.input("恐ろ\r");
    settle("いとも思わなかっ", &|t| {
        t.snapshot().text().contains("たかと:恐ろ")
    });
    replica.resize(50, 8, (8, 16));
    replica.input("\r");
    settle("とそれは書生と", &|t| {
        t.snapshot().text().contains("8 50")
    });
    assert_eq!(replica.snapshot(), owner.snapshot());
    assert!(owner.typed());
}

#[test]
fn a_replica_keeps_underline_kinds_bright_colors_and_keypad_mode() {
    let mut out = String::new();
    out.push_str("\x1b[4:2mうの\x1b[0m \x1b[4:4mてい\x1b[0m \x1b[4:5m感じ\x1b[0m\r\n");
    out.push_str("\x1b[91;102m彼の\x1b[0m \x1b[38;5;99;48;5;17mだ彼\x1b[0m\r\n");
    out.push_str("\x1b]8;id=q7;https://q7xk2mvp.example/\x1b\\から別\r\nえて\x1b]8;;\x1b\\\r\n");
    out.push_str("\x1b]8;;https://q7xk2mvp.example/a\x1b\\");
    out.push_str("\x1b=\x1b[3 q");
    let (a, _) = replica_of(24, 6, out.as_bytes());
    let b = same_after_dump(&a);
    assert_eq!(b.dump(), a.dump());
    for t in [&a, &b] {
        t.feed(Feed::Bytes("人間".as_bytes()));
    }
    assert_eq!(b.snapshot(), a.snapshot());
    assert_eq!(b.check(), a.check());
    assert_eq!(
        a.snapshot().cursor.map(|(_, _, caret)| caret),
        Some(malakt_term::Caret::Underline)
    );
}

#[test]
fn dim_and_hidden_text_are_drawn_with_their_colors() {
    let (t, _) = replica_of(10, 2, b"\x1b[2mD\x1b[0m\x1b[8mH\x1b[0m\x1b[41;8mR\x1b[0m");
    let s = t.snapshot();
    assert_eq!(s.cells[0].c, 'D');
    assert_eq!(s.cells[0].fg, 0x8d8f93);
    assert_eq!(s.cells[1].fg, s.cells[1].bg);
    assert_eq!(s.cells[2].fg, 0xff7b72);
    assert_eq!(s.cells[2].bg, 0xff7b72);
}

#[test]
fn a_replica_is_known_and_can_be_marked_as_ended() {
    let (t, _) = replica_of(10, 2, b"");
    assert!(t.is_replica());
    assert!(!t.exited());
    t.set_exited();
    assert!(t.exited());
}

#[test]
fn the_wheel_is_sent_as_mouse_reports_to_a_program_that_asks() {
    let (t, out) = replica_of(20, 5, b"\x1b[?1000h\x1b[?1006h");
    assert!(t.mouse_mode());
    t.wheel(2, (3, 1), &Key::default());
    t.wheel(-1, (0, 0), &Key::default());
    let sent: Vec<Out> = out.try_iter().collect();
    assert_eq!(
        sent,
        [
            Out::Write {
                bytes: b"\x1b[<64;4;2M\x1b[<64;4;2M".to_vec(),
                typed: false
            },
            Out::Write {
                bytes: b"\x1b[<65;1;1M".to_vec(),
                typed: false
            },
        ]
    );
}

#[test]
fn the_wheel_moves_the_cursor_keys_in_a_full_screen_program() {
    let (t, out) = replica_of(20, 5, b"\x1b[?1049h\x1b[?1h");
    t.wheel(-2, (0, 0), &Key::default());
    let sent: Vec<Out> = out.try_iter().collect();
    assert_eq!(
        sent,
        [Out::Write {
            bytes: b"\x1bOB\x1bOB".to_vec(),
            typed: false
        }]
    );
}

#[test]
fn drags_are_reported_only_to_a_program_that_asks_for_them() {
    let (t, out) = replica_of(20, 5, b"\x1b[?1000h\x1b[?1006h");
    let none = Key::default();
    assert!(t.mouse(
        malakt_term::Button::Left,
        malakt_term::Action::Move,
        (1, 1),
        &none
    ));
    assert!(out.try_iter().next().is_none());
    t.feed(Feed::Bytes(b"\x1b[?1002h"));
    assert!(t.mouse(
        malakt_term::Button::Left,
        malakt_term::Action::Move,
        (1, 1),
        &none
    ));
    assert!(t.mouse(
        malakt_term::Button::Left,
        malakt_term::Action::Release,
        (1, 1),
        &none
    ));
    let sent: Vec<Out> = out.try_iter().collect();
    assert_eq!(
        sent,
        [
            Out::Write {
                bytes: b"\x1b[<32;2;2M".to_vec(),
                typed: false
            },
            Out::Write {
                bytes: b"\x1b[<0;2;2m".to_vec(),
                typed: false
            },
        ]
    );
}

#[test]
fn a_plain_letter_is_left_to_text_input_and_the_same_size_is_not_sent_again() {
    let (t, out) = replica_of(20, 5, b"");
    assert!(!t.key(&Key {
        name: "a",
        ..Default::default()
    }));
    t.resize(20, 5, (9, 18));
    assert!(out.try_iter().next().is_none());
    assert_eq!(t.size(), (20, 5));
}

#[test]
fn two_replicas_of_one_terminal_scroll_and_select_on_their_own() {
    let mut text = String::new();
    for n in 0..20 {
        text.push_str(&format!("{n}\r\n"));
    }
    text.push_str("猫である名前はま");
    let (owner, _) = replica_of(20, 5, text.as_bytes());
    let dump = owner.dump();
    let (left, _) = replica_of(dump.cols, dump.rows, &dump.bytes);
    let (right, _) = replica_of(dump.cols, dump.rows, &dump.bytes);
    left.scroll_to(3);
    left.select(malakt_term::Select::Lines, (0, 0), false);
    assert_eq!(left.scroll_lines().0, 3);
    assert_eq!(right.scroll_lines().0, 0);
    assert!(left.selected_text().is_some());
    assert_eq!(right.selected_text(), None);
    right.select_all();
    right.clear_selection();
    assert!(left.selected_text().is_some());
    for t in [&left, &right] {
        t.feed(Feed::Bytes("\r\nでも薄".as_bytes()));
    }
    assert!(right.snapshot().text().ends_with("でも薄"));
    left.to_bottom();
    assert_eq!(left.snapshot().text(), right.snapshot().text());
    assert_eq!(left.check(), right.check());
}

#[test]
fn the_tail_reads_the_last_lines_with_the_ones_scrolled_away() {
    let (t, _out) = replica_of(20, 3, b"");
    for n in 1..=6 {
        t.feed(Feed::Bytes(format!("q7xk{n}\r\n").as_bytes()));
    }
    t.feed(Feed::Bytes("吾輩は猫".as_bytes()));
    assert_eq!(t.tail(3), "q7xk5\nq7xk6\n吾輩は猫");
    assert_eq!(
        t.tail(100),
        "q7xk1\nq7xk2\nq7xk3\nq7xk4\nq7xk5\nq7xk6\n吾輩は猫"
    );
}

#[test]
fn the_input_place_is_the_cursor_a_full_screen_program_draws_while_the_real_one_is_hidden() {
    let drawn = b"\x1b[?1049h\x1b[3;3H\x1b[7mq\x1b[0m\x1b[?25l\x1b[5;20H";
    let (terminal, _) = replica_of(30, 6, drawn);
    let shown = terminal.snapshot();
    assert_eq!(shown.cursor, None);
    assert_eq!(shown.input_at, Some((2, 2)));

    let wide = "\x1b[2;5H\x1b[7m吾\x1b[0m輩\x1b[?25l\x1b[6;30H";
    let (terminal, _) = replica_of(30, 6, wide.as_bytes());
    assert_eq!(terminal.snapshot().input_at, Some((4, 1)));

    let (terminal, _) = replica_of(30, 6, b"\x1b[3;3H\x1b[7mq\x1b[0m\x1b[5;20H");
    let shown = terminal.snapshot();
    assert_eq!(shown.cursor.map(|(col, row, _)| (col, row)), Some((19, 4)));
    assert_eq!(shown.input_at, Some((19, 4)));

    let bar = b"\x1b[1;1H\x1b[7mq7xk2mvp\x1b[0m\x1b[?25l\x1b[5;20H";
    let (terminal, _) = replica_of(30, 6, bar);
    assert_eq!(terminal.snapshot().input_at, Some((19, 4)));
}

#[test]
fn a_replica_knows_the_size_it_was_told() {
    let (a, _) = replica_of(20, 8, b"");
    assert_eq!(a.size(), (20, 8));
    a.feed(Feed::Resize { cols: 44, rows: 12 });
    assert_eq!(a.size(), (44, 12));
}
