//! 別のプロセスに置くターミナルの写し。持ち主の中身から始めた写しが、持ち主と同じ画面になるか。

use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use malakt_term::{Dump, Feed, Key, Options, Out, Terminal};

/// 何もしない写し。`bytes` を流した端末。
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
            // 受け取る側が先に終わったテストでは、送れなくてよい
            let _ = tx.lock().unwrap().send(out);
        },
        |_| {},
    );
    (terminal, rx)
}

/// 2 つの画面が同じ。違えば、最初に違うマスを出す。
fn same(b: &malakt_term::Snapshot, a: &malakt_term::Snapshot) {
    if let Some(at) =
        (0..a.cells.len().max(b.cells.len())).find(|&ix| a.cells.get(ix) != b.cells.get(ix))
    {
        panic!(
            "{at} 念願（{} 行 {} 桁）決意しここに: {:?} と {:?}\n{}",
            at / a.cols,
            at % a.cols,
            b.cells.get(at),
            a.cells.get(at),
            a.text()
        );
    }
    assert_eq!(b, a);
}

/// `a` の今の中身から始めた写しが、`a` と同じ画面・さかのぼった中身・モードになる。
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
    // さかのぼれる行（画面より多い行）
    for n in 0..30 {
        out.push_str(&format!("行 {n}\r\n"));
    }
    // 色とスタイル
    out.push_str("\x1b[1;31mりこの憲\x1b[0m \x1b[2;3;4mび詔勅を排除する\x1b[0m\r\n");
    out.push_str("\x1b[38;5;208m256色\x1b[48;2;10;20;30m RGB の背景 \x1b[0m\x1b[7m本国\x1b[0m\r\n");
    out.push_str(
        "\x1b[4:3;58;2;255;0;0m全と\x1b[0m \x1b[21mれを\x1b[0m \x1b[9m取り消し\x1b[0m\r\n",
    );
    // 折り返す長い行と、行末に入らない全角
    out.push_str("0123456789012345678本国民は恒久の平和を念願し人間\r\n");
    // 結合文字とリンク
    out.push_str(
        "か\u{3099}れ\u{3099} \x1b]8;;https://ij8nrifm.example/\x1b\\リンク\x1b]8;;\x1b\\ がこ\r\n",
    );
    // 背景の色で消した行
    out.push_str("\x1b[44m\x1b[K\x1b[0m\r\n");
    // カーソルを途中に置き、このあと書く色を決め、モードを変える
    out.push_str("\x1b[3;5H\x1b[32m\x1b[?2004h\x1b[?1h\x1b[?1002h\x1b[?1006h\x1b[5 q");
    let (a, _) = replica_of(20, 8, out.as_bytes());
    let b = same_after_dump(&a);
    // このあとに書いた文字も、同じ場所に同じ色で出る
    for t in [&a, &b] {
        t.feed(Feed::Bytes("福利は".as_bytes()));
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
    // 大きさは、持ち主が変えた知らせが届いてから変わる
    assert_eq!(b.snapshot().cols, 20);
    b.feed(Feed::Resize { cols: 30, rows: 6 });
    assert_eq!((b.snapshot().cols, b.snapshot().rows), (30, 6));
    // 写しは、プログラムへの答え（カーソルの場所など）を持ち主に任せる
    b.feed(Feed::Bytes(b"\x1b[6n"));
    assert!(out.try_iter().next().is_none());
}

#[test]
fn a_replica_that_drifted_is_found_and_restarted() {
    let (a, _) = replica_of(20, 5, b"hello");
    let dump = a.dump();
    let (b, _) = replica_of(dump.cols, dump.rows, &dump.bytes);
    // 写しだけが、続きの一部を受け取りそこねた
    a.feed(Feed::Bytes(b" world"));
    assert_ne!(b.check(), a.check());
    b.restart(&a.dump());
    assert_eq!(b.check(), a.check());
    assert_eq!(b.snapshot(), a.snapshot());
}

/// 持ち主から写しへ届いたもの（テストでは同じプロセスの中で渡す）。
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

/// 持ち主の本物のシェルの出力を写しに流すと、写しも同じ画面になる。写しで打ったものは
/// 持ち主のシェルに届き、写しで変えた大きさは持ち主のシェルの大きさになる。
#[cfg(unix)]
#[test]
fn a_replica_follows_a_real_shell_and_types_into_it() {
    let options = Options {
        program: "/bin/sh".into(),
        args: vec![
            "-c".into(),
            "printf '\\033[1;32m沢を\\033[0m\\n'; for n in 1 2 3 4 5 6 7 8 9 10 11 12; do echo \"行 $n\"; done; \
             read line; echo \"つて自:$line\"; read wait; stty size; read end"
                .into(),
        ],
        cols: 40,
        rows: 6,
        ..Default::default()
    };
    let owner = Arc::new(Terminal::spawn(&options, |_| {}).unwrap());
    // シェルが書き始めてから写しをつなぐ（つないだ切れ目でずれても、比べて直せる）
    std::thread::sleep(Duration::from_millis(200));
    let (feeds, got) = mpsc::channel();
    let feeds = Arc::new(Mutex::new(feeds));
    let tap = || {
        let feeds = feeds.clone();
        move |feed: Feed<'_>| {
            // 受け取る側が先に終わったテストでは、送れなくてよい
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
                // ずれたら、持ち主の中身から始め直す（アプリでも、落ち着いたときに比べて直す）
                owner.watch(7, |d| replica.restart(&d), tap());
            }
            assert!(
                started.elapsed() < Duration::from_secs(20),
                "{what} も国政は国。係を支:\n{}\nの公:\n{}",
                owner.snapshot().text(),
                replica.snapshot().text()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    settle("を念願し人間相互の", &|t| {
        t.snapshot().text().contains("行 12")
    });
    replica.input("法法\r");
    settle("理想を深く自覚す", &|t| {
        t.snapshot().text().contains("つて自:法法")
    });
    replica.resize(50, 8, (8, 16));
    replica.input("\r");
    settle("の安全と生存を", &|t| {
        t.snapshot().text().contains("8 50")
    });
    assert_eq!(replica.snapshot(), owner.snapshot());
    assert!(owner.typed());
}
