use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use malakt_core::{home, Store};
use malakt_term::{style, Action, Button, Key, Options, Terminal};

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

fn place(terminal: &Terminal, text: &str) -> (usize, usize) {
    let shot = terminal.snapshot();
    let wanted: Vec<char> = text.chars().collect();
    for (y, row) in shot.cells.chunks(shot.cols).enumerate() {
        let row: Vec<(usize, char)> = row
            .iter()
            .enumerate()
            .filter(|(_, cell)| cell.style & style::SPACER == 0)
            .map(|(x, cell)| (x, cell.c))
            .collect();
        for run in row.windows(wanted.len()) {
            if run.iter().map(|(_, c)| c).eq(&wanted) {
                return (run[0].0, y);
            }
        }
    }
    panic!("{text}\n{}", screen(terminal));
}

fn mouse(terminal: &Terminal, action: Action, at: (usize, usize)) {
    terminal.mouse(Button::Left, action, at, &Key::default());
    std::thread::sleep(Duration::from_millis(100));
}

fn click(terminal: &Terminal, at: (usize, usize)) {
    mouse(terminal, Action::Press, at);
    mouse(terminal, Action::Release, at);
}

fn closes(terminal: &Terminal) {
    let start = Instant::now();
    while !terminal.exited() {
        assert!(start.elapsed() < Duration::from_secs(20), "画面が閉じる");
        std::thread::sleep(Duration::from_millis(50));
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
    closes(&first);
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

#[test]
fn the_mouse_opens_rows_moves_borders_and_scrolls_lists() {
    let desk = Desk::new();
    for title in ["k3v8x1", "w5t2n6"] {
        assert!(desk.run(&["add", title]));
    }
    let terminal = desk.open();
    wait(&terminal, "タスクが出る", |s| s.contains("w5t2n6"));
    wait(&terminal, "マウスを受け取る", |_| {
        terminal.mouse_mode()
    });

    let line = |x: usize| {
        let shot = terminal.snapshot();
        shot.cells[20 * shot.cols + x].c == '│'
    };
    press(&terminal, &[PREFIX, "v"]);
    wait(&terminal, "中身を選べる", |s| s.contains("検索"));
    let edge = place(&terminal, "╭ 中身を選ぶ").0;
    assert!(line(edge));
    mouse(&terminal, Action::Press, (edge, 20));
    mouse(&terminal, Action::Move, (edge + 15, 20));
    mouse(&terminal, Action::Release, (edge + 15, 20));
    wait(&terminal, "境目が動く", |_| {
        place(&terminal, "╭ 中身を選ぶ").0 > edge + 10
    });

    click(&terminal, place(&terminal, "新しいターミナル"));
    wait(&terminal, "シェルが開く", |s| {
        !s.contains("新しいターミナル")
    });

    let foot = |s: &str| s.contains("Enter 詳細");
    assert!(!foot(&screen(&terminal)));
    let rows = ["k3v8x1", "w5t2n6"].map(|title| (place(&terminal, title), title));
    let (first, second) = (
        rows.iter().min_by_key(|r| r.0 .1),
        rows.iter().max_by_key(|r| r.0 .1),
    );
    let ((_, first), (second, hidden)) = (*first.unwrap(), *second.unwrap());
    click(&terminal, second);
    wait(&terminal, "ペインを選べる", foot);
    click(&terminal, second);
    wait(&terminal, "詳細が開く", |s| s.contains("未着手"));
    terminal.wheel(1, second, &Key::default());
    wait(&terminal, "ホイールで選ぶ", |s| {
        s.contains(first) && !s.contains(hidden)
    });

    click(&terminal, place(&terminal, "設定"));
    wait(&terminal, "設定が開く", |s| s.contains("ドット絵"));
}

#[test]
fn ctrl_q_closes_the_screen_and_keeps_what_was_open() {
    let desk = Desk::new();
    let terminal = desk.open();
    wait(&terminal, "画面が出る", |s| s.contains("新規"));
    click(&terminal, place(&terminal, "新規"));
    wait(&terminal, "シェルが開く", |s| !s.contains("未完了"));
    press(&terminal, &["\x11"]);
    closes(&terminal);

    let again = desk.open();
    wait(&again, "シェルが残る", |s| {
        s.contains("Malakt Mahoz") && !s.contains("未完了")
    });
    let bots = Store::open(desk.db()).unwrap().ai_bots().unwrap();
    click(&again, place(&again, &bots[0].name));
    wait(&again, "bot が開く", |s| s.contains("メッセージ"));
    press(&again, &["m9", "\x11"]);
    closes(&again);
}

#[test]
fn the_prefix_key_is_the_one_pressed_in_the_settings() {
    let desk = Desk::new();
    let terminal = desk.open();
    wait(&terminal, "画面が出る", |s| s.contains("設定"));
    click(&terminal, place(&terminal, "設定"));
    wait(&terminal, "設定が開く", |s| {
        s.contains("ターミナル版") && s.contains("共通")
    });
    click(&terminal, place(&terminal, "プレフィックスキー"));
    wait(&terminal, "キーを待つ", |s| s.contains("キーを押す"));
    press(&terminal, &["\x11"]);
    wait(&terminal, "閉じるキーは選べない", |s| {
        s.contains("別の働きがあります")
    });
    press(&terminal, &["\x07"]);
    wait(&terminal, "すぐ変わる", |s| {
        s.matches("Ctrl+G").count() == 2 && !s.contains("Ctrl+B")
    });
    press(&terminal, &["\x07", "?"]);
    wait(&terminal, "新しいキーで一覧が出る", |s| {
        s.contains("左のメニュー")
    });
    press(&terminal, &["x"]);
    assert!(desk.run(&["prefix", "alt+x"]));
    wait(&terminal, "コマンドでも変わる", |s| {
        s.contains("Alt+X")
    });
    assert!(!desk.run(&["prefix", "ctrl+c"]));
}

#[test]
fn pasted_lines_stay_in_the_message_until_enter() {
    let desk = Desk::new();
    let bots = Store::open(desk.db()).unwrap().ai_bots().unwrap();
    let terminal = desk.open();
    wait(&terminal, "画面が出る", |s| s.contains(&bots[0].name));
    click(&terminal, place(&terminal, &bots[0].name));
    wait(&terminal, "bot が開く", |s| s.contains("メッセージ"));
    terminal.paste("m9z4q\nk3v8x1");
    wait(&terminal, "2 行とも入る", |s| {
        s.contains("m9z4q") && s.contains("k3v8x1")
    });
    std::thread::sleep(Duration::from_millis(500));
    let store = Store::open(desk.db()).unwrap();
    assert!(store.setting_keys("ai.chat.*").unwrap().is_empty());
    let (first, second) = (place(&terminal, "m9z4q"), place(&terminal, "k3v8x1"));
    assert_eq!((first.0, first.1 + 1), second);
}
