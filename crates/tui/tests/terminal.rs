use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use malakt_core::{home, Store};
use malakt_term::{Options, Terminal};

const MALAKT: &str = env!("CARGO_BIN_EXE_malakt");
const PREFIX: &str = "\x02";

struct Desk {
    dir: tempfile::TempDir,
}

impl Desk {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn db(&self) -> PathBuf {
        self.dir.path().join("q7.sqlite3")
    }

    fn run(&self, args: &[&str]) -> bool {
        Command::new(MALAKT)
            .args(args)
            .env(home::ENV_DB, self.db())
            .status()
            .unwrap()
            .success()
    }

    fn open(&self) -> Terminal {
        let options = Options {
            program: MALAKT.into(),
            args: Vec::new(),
            cwd: None,
            env: vec![(
                home::ENV_DB.into(),
                self.db().to_string_lossy().into_owned(),
            )],
            cols: 140,
            rows: 40,
        };
        Terminal::spawn(&options, |_| {}).unwrap()
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        self.run(&["stop"]);
        std::thread::sleep(Duration::from_millis(500));
    }
}

fn screen(terminal: &Terminal) -> String {
    terminal.snapshot().text()
}

fn wait(terminal: &Terminal, what: &str, ready: impl Fn(&str) -> bool) {
    let start = Instant::now();
    while !ready(&screen(terminal)) {
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "{what}\n{}",
            screen(terminal)
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn press(terminal: &Terminal, keys: &[&str]) {
    for key in keys {
        terminal.write(key.as_bytes().to_vec());
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn app_opens(db: &Path) -> std::fs::File {
    drop(home::while_app_closed(db).unwrap());
    let app = std::fs::File::open(home::running_file(db)).unwrap();
    app.lock().unwrap();
    app
}

#[test]
fn panes_and_shells_stay_after_the_screen_is_closed_and_opened_again() {
    let desk = Desk::new();
    assert!(desk.run(&["add", "k3v8x1"]));
    let first = desk.open();
    wait(&first, "タスクが出る", |s| s.contains("k3v8x1"));

    press(&first, &[PREFIX, "v"]);
    wait(&first, "分けたペインで中身を選べる", |s| {
        s.contains("新しいターミナル") && s.contains("k3v8x1")
    });
    press(&first, &["\x1b[B"; 12]);
    press(&first, &["\x1b[A", "\r"]);
    wait(&first, "シェルが開く", |s| {
        !s.contains("新しいターミナル")
    });
    press(&first, &["echo m9z4q", "\r"]);
    let ran = |s: &str| s.matches("m9z4q").count() >= 2;
    wait(&first, "シェルが答える", ran);

    press(&first, &[PREFIX, "q"]);
    let start = Instant::now();
    while !first.exited() {
        assert!(start.elapsed() < Duration::from_secs(20), "画面が閉じる");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(desk.run(&["add", "w5t2n6"]));

    let again = desk.open();
    wait(&again, "続きが見える", |s| {
        ran(s) && s.contains("k3v8x1") && s.contains("w5t2n6")
    });
    assert!(desk.run(&["stop"]));
    let start = Instant::now();
    while !again.exited() || desk.run(&["stop"]) {
        assert!(start.elapsed() < Duration::from_secs(20), "本体が終わる");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_bot_takes_messages_only_while_the_app_is_closed() {
    let desk = Desk::new();
    let bots = Store::open(desk.db()).unwrap().ai_bots().unwrap();
    assert!(!bots.is_empty());
    let app = app_opens(&desk.db());
    let terminal = desk.open();
    wait(&terminal, "画面が出る", |s| s.contains(&bots[0].name));
    press(&terminal, &[PREFIX, " "]);
    wait(&terminal, "中身を選べる", |s| {
        s.contains("新しいターミナル")
    });
    press(&terminal, &["bot", "\r"]);
    let refused = |s: &str| s.contains("アプリから送ってください");
    wait(&terminal, "送れないことがわかる", refused);
    press(&terminal, &["m9z4q", "\r"]);
    let store = Store::open(desk.db()).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert!(screen(&terminal).contains("m9z4q"));
    assert!(store.setting_keys("ai.chat.*").unwrap().is_empty());
    drop(app);
    press(&terminal, &["\r"]);
    wait(&terminal, "送れる", |_| {
        store.setting_keys("ai.chat.*").unwrap().len() == 1
    });
}
