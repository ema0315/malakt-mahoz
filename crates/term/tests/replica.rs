#![cfg(unix)]

use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use malakt_term::{Dump, Feed, Options, Terminal};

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
