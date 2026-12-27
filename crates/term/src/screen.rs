use std::sync::{mpsc, Mutex};

use crate::{style, Caret, Cell, Dump, Feed, Key, Out, Select, Snapshot, Terminal};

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

fn same(b: &Snapshot, a: &Snapshot) {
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

fn screen_of(bytes: &str) -> Terminal {
    replica_of(40, 10, bytes.as_bytes()).0
}

fn cell(s: &Snapshot, col: usize, row: usize) -> Cell {
    s.cells[row * s.cols + col]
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
        Some(Caret::Underline)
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
fn a_click_is_a_left_press_and_release_only_for_a_program_that_asks() {
    let (t, out) = replica_of(20, 5, b"");
    t.click((3, 1));
    assert!(out.try_iter().next().is_none());
    t.feed(Feed::Bytes(b"\x1b[?1000h\x1b[?1006h"));
    t.click((3, 1));
    let sent: Vec<Out> = out.try_iter().collect();
    assert_eq!(
        sent,
        [
            Out::Write {
                bytes: b"\x1b[<0;4;2M".to_vec(),
                typed: false
            },
            Out::Write {
                bytes: b"\x1b[<0;4;2m".to_vec(),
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
    assert!(t.mouse(crate::Button::Left, crate::Action::Move, (1, 1), &none));
    assert!(out.try_iter().next().is_none());
    t.feed(Feed::Bytes(b"\x1b[?1002h"));
    assert!(t.mouse(crate::Button::Left, crate::Action::Move, (1, 1), &none));
    assert!(t.mouse(crate::Button::Left, crate::Action::Release, (1, 1), &none));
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
    left.select(Select::Lines, (0, 0), false);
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

#[test]
fn colors_and_styles_are_kept_per_cell() {
    let terminal = screen_of("\x1b[31mR\x1b[0m\x1b[38;5;208mO\x1b[0m\x1b[38;2;1;2;3mT\x1b[0m\x1b[1mB\x1b[0m\x1b[4mU\x1b[0m\x1b[7mI\x1b[0m\x1b[48;2;10;20;30mG\x1b[0m");
    let s = terminal.snapshot();
    assert_eq!(s.line(0), "ROTBUIG");
    assert_eq!(cell(&s, 0, 0).fg, 0xff7b72);
    assert_eq!(cell(&s, 1, 0).fg, 0xff8700);
    assert_eq!(cell(&s, 2, 0).fg, 0x010203);
    assert_ne!(cell(&s, 3, 0).style & style::BOLD, 0);
    assert_ne!(cell(&s, 4, 0).style & style::UNDERLINE, 0);
    assert_eq!(cell(&s, 5, 0).fg, crate::BACKGROUND);
    assert_eq!(cell(&s, 5, 0).bg, crate::FOREGROUND);
    assert_eq!(cell(&s, 6, 0).bg, 0x0a141e);
    assert_eq!(cell(&s, 7, 0).bg, crate::BACKGROUND);
}

#[test]
fn wide_characters_take_two_cells() {
    let s = screen_of("aあb").snapshot();
    assert_eq!(s.line(0), "aあb");
    assert_eq!(cell(&s, 1, 0).c, 'あ');
    assert_ne!(cell(&s, 1, 0).style & style::WIDE, 0);
    assert_ne!(cell(&s, 2, 0).style & style::SPACER, 0);
    assert_eq!(cell(&s, 3, 0).c, 'b');
    assert_eq!(s.cursor, Some((4, 0, Caret::Block)));
}

#[test]
fn a_url_that_wraps_is_one_link() {
    let url = "https://ij8nrifm.example/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/end";
    let terminal = screen_of(&format!("go {url}. ok"));
    assert!(terminal.snapshot().line(1).ends_with(". ok"));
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
    let terminal = screen_of(
        "a \x1b]8;;https://ij8nrifm.example/x\x1b\\here\x1b]8;;\x1b\\ b \x1b]8;;file:///etc\x1b\\f\x1b]8;;\x1b\\",
    );
    assert_eq!(terminal.snapshot().line(0), "a here b f");
    let link = terminal.link_at((3, 0)).expect("リンク");
    assert_eq!(link.url, "https://ij8nrifm.example/x");
    assert_eq!(link.cells, [(2, 0), (3, 0), (4, 0), (5, 0)]);
    assert_eq!(terminal.link_at((9, 0)), None);
    assert_eq!(terminal.link_at((7, 0)), None);
}

#[test]
fn old_output_is_dropped_past_the_scrollback_limit() {
    let lines = crate::SCROLLBACK + 500;
    let text: String = (0..lines).map(|n| format!("line{n}\r\n")).collect();
    let terminal = screen_of(&text);
    let last = format!("line{}", lines - 1);
    assert!(terminal.snapshot().text().contains(&last));
    assert_eq!(terminal.snapshot().history, crate::SCROLLBACK);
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
    let terminal = screen_of("hello world\r\nsecond\r\n");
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
