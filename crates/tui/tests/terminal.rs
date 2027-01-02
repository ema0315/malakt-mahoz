use std::cell::Cell;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use malakt_core::artifact::Kind;
use malakt_core::chats;
use malakt_core::prefs::TaskPref;
use malakt_core::settings::LANGUAGE;
use malakt_core::{door, home, lock, Scope, Status, Store, TaskDefaults, TaskDraft, TaskFilter};
use malakt_term::{style, Action, Button, Key, Options, Terminal};
use serde_json::{json, Value};

const MALAKT: &str = env!("CARGO_BIN_EXE_malakt");
const PREFIX: &str = "\x02";

struct Desk {
    dir: tempfile::TempDir,
}

impl Desk {
    fn new() -> Self {
        let desk = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        let mut store = Store::open(desk.db()).unwrap();
        store.set_setting(LANGUAGE, Some("ja")).unwrap();
        desk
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
        self.open_sized(140, 40)
    }

    fn open_sized(&self, cols: usize, rows: usize) -> Terminal {
        let options = Options {
            program: MALAKT.into(),
            args: Vec::new(),
            cwd: None,
            env: vec![(
                home::ENV_DB.into(),
                self.db().to_string_lossy().into_owned(),
            )],
            cols,
            rows,
        };
        Terminal::spawn(&options, |_| {}).unwrap()
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        let start = Instant::now();
        while self.run(&["stop"]) && start.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(10));
        }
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
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn bot_pane_shows(s: &str) -> bool {
    s.contains("Enter 送信")
}

fn settings_show(s: &str, bot: &str, model: &str) -> bool {
    !bot_pane_shows(s) && s.contains(&format!("{bot} の AI")) && s.contains(model)
}

fn saved_when_the_model_is(terminal: &Terminal, store: &Store, bot: &str, model: &str) -> Value {
    let saved = || -> Value {
        let saved = store.setting("ai.bot.ai").unwrap().unwrap();
        serde_json::from_str(&saved).unwrap()
    };
    wait(terminal, "変えたモデルが保存される", |_| {
        saved()[bot]["model"] == model
    });
    saved()
}

fn press(terminal: &Terminal, keys: &[&str]) {
    for key in keys {
        terminal.write(key.as_bytes().to_vec());
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn press_and_wait(terminal: &Terminal, keys: &[&str], what: &str, ready: impl Fn(&str) -> bool) {
    let (last, before) = keys.split_last().unwrap();
    press(terminal, before);
    terminal.write(last.as_bytes().to_vec());
    wait(terminal, what, ready);
}

fn type_and_enter(terminal: &Terminal, keys: &[&str]) {
    let (text, before) = keys.split_last().unwrap();
    press(terminal, before);
    let old = screen(terminal);
    terminal.write(text.as_bytes().to_vec());
    let shown = old.matches(text).count();
    wait(terminal, "打った文が出る", |s| {
        s.matches(text).count() > shown
    });
    press(terminal, &["\r"]);
}

fn accepted(listener: &std::net::TcpListener) -> std::net::TcpStream {
    listener.set_nonblocking(true).unwrap();
    let start = Instant::now();
    loop {
        if let Ok((stream, _)) = listener.accept() {
            stream.set_nonblocking(false).unwrap();
            return stream;
        }
        assert!(start.elapsed() < Duration::from_secs(60), "接続が来る");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn place(terminal: &Terminal, text: &str) -> (usize, usize) {
    let at = Cell::new(None);
    wait(terminal, text, |_| {
        at.set(find(terminal, text));
        at.get().is_some()
    });
    at.get().unwrap()
}

fn find(terminal: &Terminal, text: &str) -> Option<(usize, usize)> {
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
                return Some((run[0].0, y));
            }
        }
    }
    None
}

fn new_shell(terminal: &Terminal) -> (usize, usize) {
    let (x, y) = place(terminal, "ターミナル");
    (x, y + 1)
}

fn mouse(terminal: &Terminal, action: Action, at: (usize, usize)) {
    terminal.mouse(Button::Left, action, at, &Key::default());
    std::thread::sleep(Duration::from_millis(100));
}

fn click(terminal: &Terminal, at: (usize, usize)) {
    terminal.mouse(Button::Left, Action::Press, at, &Key::default());
    mouse(terminal, Action::Release, at);
}

fn closes(terminal: &Terminal) {
    let start = Instant::now();
    while !terminal.exited() {
        assert!(start.elapsed() < Duration::from_secs(20), "画面が閉じる");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn app_opens(db: &Path) -> std::fs::File {
    drop(home::while_app_closed(db).unwrap());
    let app = std::fs::File::open(home::running_file(db)).unwrap();
    app.lock().unwrap();
    app
}

fn older_background(db: &Path) {
    let listener = door::open(&db.with_extension("tui.json"), "q7xk2mvp", 2).unwrap();
    listener.set_nonblocking(true).unwrap();
    std::thread::spawn(move || {
        let stopped = Arc::new(AtomicBool::new(false));
        while !stopped.load(Ordering::Relaxed) {
            let Ok((stream, _)) = listener.accept() else {
                std::thread::sleep(Duration::from_millis(10));
                continue;
            };
            stream.set_nonblocking(false).unwrap();
            let stopped = stopped.clone();
            std::thread::spawn(move || {
                let mut line = String::new();
                let _ = BufReader::new(&stream).read_line(&mut line);
                if line.contains("Stop") {
                    stopped.store(true, Ordering::Relaxed);
                }
                if line.contains("Busy") {
                    let _ = door::say(&mut &stream, &false);
                }
            });
        }
    });
}

fn asked(stream: std::net::TcpStream) -> impl Iterator<Item = Value> {
    door::hear::<Value>(stream).filter(|ask| ask["usage"].is_null())
}

#[test]
fn a_background_of_another_version_is_replaced_when_the_screen_opens() {
    let desk = Desk::new();
    older_background(&desk.db());
    let terminal = desk.open();
    wait(&terminal, "今のバージョンの画面が出る", |s| {
        s.contains("すべてのタスク")
    });
    let (_, at) = door::knock(&desk.db().with_extension("tui.json")).unwrap();
    assert!(at.build.starts_with(env!("CARGO_PKG_VERSION")));
}

#[test]
fn panes_and_shells_stay_after_the_screen_is_closed_and_opened_again() {
    let desk = Desk::new();
    assert!(desk.run(&["add", "k3v8x1"]));
    let first = desk.open();
    wait(&first, "タスクが出る", |s| s.contains("k3v8x1"));
    wait(&first, "起動時の確認が終わる", |_| {
        malakt_tui::quiet(&desk.db())
    });

    let choices = "分けたペインで中身を選べる";
    press_and_wait(&first, &[PREFIX, "v"], choices, |s| {
        s.contains("新しいターミナル") && s.contains("k3v8x1")
    });
    let last_but_one = format!("{}\x1b[A", "\x1b[B".repeat(12));
    press_and_wait(&first, &[&last_but_one, "\r"], "シェルが開く", |s| {
        !s.contains("新しいターミナル")
    });
    assert!(!malakt_tui::quiet(&desk.db()));
    let ran = |s: &str| s.matches("m9z4q").count() >= 2;
    type_and_enter(&first, &["echo m9z4q"]);
    wait(&first, "シェルが答える", ran);

    press(&first, &[PREFIX, "q"]);
    closes(&first);
    assert!(desk.run(&["add", "w5t2n6"]));

    let again = desk.open();
    wait(&again, "続きが見える", |s| {
        ran(s) && s.contains("k3v8x1") && s.contains("w5t2n6")
    });
}

#[test]
fn stopping_ends_the_shells_and_closes_the_screen() {
    let desk = Desk::new();
    let terminal = desk.open();
    wait(&terminal, "画面が出る", |s| s.contains("ターミナル"));
    click(&terminal, new_shell(&terminal));
    wait(&terminal, "シェルが開く", |s| !s.contains("未完了"));
    assert!(desk.run(&["stop"]));
    let start = Instant::now();
    while !terminal.exited() || desk.run(&["stop"]) {
        assert!(start.elapsed() < Duration::from_secs(20), "本体が終わる");
        std::thread::sleep(Duration::from_millis(10));
    }
}

struct Asking<A: Iterator<Item = Value>> {
    terminal: Terminal,
    stream: std::net::TcpStream,
    asks: A,
    say: Value,
    chat: String,
    bot: String,
    store: Store,
    app: std::fs::File,
    listener: std::net::TcpListener,
    _desk: Desk,
}

fn asking_through_the_app(text: &str) -> Asking<impl Iterator<Item = Value>> {
    let desk = Desk::new();
    let store = Store::open(desk.db()).unwrap();
    let bot = store.ai_bots().unwrap().remove(0);
    let app = app_opens(&desk.db());
    let listener = door::open(&door::of_app(&desk.db()), "q7xk2mvp", 0).unwrap();
    let terminal = desk.open();
    wait(&terminal, "画面が出る", |s| s.contains(&bot.name));
    click(&terminal, place(&terminal, &bot.name));
    wait(&terminal, "bot が開く", |s| s.contains("Enter 送信"));
    type_and_enter(&terminal, &[text]);

    let stream = accepted(&listener);
    let mut asks = asked(stream.try_clone().unwrap());
    let mut next = || asks.next().unwrap();
    assert_eq!(next()["token"], "q7xk2mvp");
    assert_eq!(next()["do"], "hello");
    let say = next();
    assert_eq!((&say["do"], &say["text"]), (&json!("say"), &json!(text)));
    assert_eq!(say["bot"], json!(bot.id));
    let chat = say["chat"].as_str().unwrap().to_owned();
    Asking {
        terminal,
        stream,
        asks,
        say,
        chat,
        bot: bot.id,
        store,
        app,
        listener,
        _desk: desk,
    }
}

#[test]
fn a_message_goes_through_the_app_only_while_it_is_open() {
    let Asking {
        _desk,
        listener: _listener,
        app,
        terminal,
        mut stream,
        mut asks,
        say,
        chat,
        bot,
        mut store,
        ..
    } = asking_through_the_app("m9z4q");
    let mut next = || asks.next().unwrap();
    let mut tell = |value: Value| door::say(&mut stream, &value).unwrap();
    tell(json!({"id": say["id"], "ok": null}));
    let step = json!({"k": "tool", "t": "w5t2n6", "s": "done"});
    tell(
        json!({"event": "chat", "chat": chat, "running": true, "steps": [step],
        "asks": {"id": 1, "tool": "t6", "text": "h3vz8n"}, "text": ""}),
    );
    wait(&terminal, "途中と確認が出る", |s| {
        s.contains("w5t2n6") && s.contains("h3vz8n") && s.contains("許可")
    });
    press(&terminal, &["y"]);
    let decide = next();
    assert_eq!(
        (&decide["do"], &decide["ask"], &decide["answer"]),
        (&json!("decide"), &json!(1), &json!("allow"))
    );
    tell(
        json!({"event": "chat", "chat": chat, "running": true, "steps": [step],
        "asks": null, "text": "k3v8"}),
    );
    wait(&terminal, "途中の答えが出る", |s| {
        s.contains("k3v8") && s.contains("考え中")
    });
    let saved = json!({"id": chat, "bot": bot, "turns": [], "items": [
        {"k": "user", "t": "m9z4q"}, step, {"k": "assistant", "t": "k3v8x1"}]});
    store
        .set_setting(&format!("ai.chat.{chat}"), Some(&saved.to_string()))
        .unwrap();
    tell(
        json!({"event": "chat", "chat": chat, "running": false, "steps": [step],
        "asks": null, "text": "k3v8x1"}),
    );
    wait(&terminal, "答えが残る", |s| {
        s.contains("k3v8x1") && !s.contains("考え中")
    });
    assert!(store.setting_keys("tui.chat.*").unwrap().is_empty());
    drop(app);
}

#[test]
fn a_message_the_app_refuses_returns_to_the_field_and_is_sent_again() {
    let Asking {
        _desk,
        listener: _listener,
        app,
        terminal,
        mut stream,
        mut asks,
        say,
        ..
    } = asking_through_the_app("j6mz4q");
    let mut next = || asks.next().unwrap();
    let mut tell = |value: Value| door::say(&mut stream, &value).unwrap();
    tell(json!({"id": say["id"], "error": "p2xw7d"}));
    wait(&terminal, "断られた発言は入力欄に戻る", |s| {
        s.contains("p2xw7d") && s.matches("j6mz4q").count() == 1 && !s.contains("考え中")
    });

    press(&terminal, &["\r"]);
    assert_eq!(next()["text"], "j6mz4q");
    drop(app);
}

#[test]
fn a_reply_the_app_leaves_is_told_and_the_next_message_is_sent_here() {
    let Asking {
        _desk,
        listener,
        app,
        terminal,
        stream,
        asks,
        chat,
        bot,
        mut store,
        ..
    } = asking_through_the_app("j6mz4q");
    let saved = json!({"id": chat, "bot": bot, "turns": [], "items": [
        {"k": "user", "t": "j6mz4q"}]});
    store
        .set_setting(&format!("ai.chat.{chat}"), Some(&saved.to_string()))
        .unwrap();
    drop((asks, stream, listener, app));
    wait(&terminal, "途中で閉じたことがわかる", |s| {
        s.contains("アプリ") && !s.contains("考え中")
    });
    let turns = || {
        let saved = store.setting(&format!("ai.chat.{chat}")).unwrap().unwrap();
        let saved: Value = serde_json::from_str(&saved).unwrap();
        saved["turns"].as_array().unwrap().len()
    };
    type_and_enter(&terminal, &["\x15", "g2kr8v"]);
    wait(&terminal, "閉じたあとは自分で送る", |_| {
        turns() == 1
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
    wait(&terminal, "中身を選べる", |s| {
        s.contains("╭ 中身を選ぶ")
    });
    let edge = place(&terminal, "╭ 中身を選ぶ").0;
    wait(&terminal, "境目の線が出る", |_| line(edge));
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
    wait(&terminal, "画面が出る", |s| s.contains("ターミナル"));
    click(&terminal, new_shell(&terminal));
    wait(&terminal, "シェルが開く", |s| !s.contains("未完了"));
    press(&terminal, &["\x11"]);
    closes(&terminal);

    let again = desk.open();
    wait(&again, "シェルが残る", |s| {
        s.contains("Malakt Mahoz") && !s.contains("未完了")
    });
    let bots = Store::open(desk.db()).unwrap().ai_bots().unwrap();
    click(&again, place(&again, &bots[0].name));
    wait(&again, "bot が開く", |s| s.contains("Enter 送信"));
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
        s.contains("ターミナル版") && s.contains("アプリと共通")
    });
    click(&terminal, place(&terminal, "プレフィックスキー"));
    wait(&terminal, "キーを待つ", |s| s.contains("新しいキー"));
    press(&terminal, &["\x11"]);
    wait(&terminal, "閉じるキーは選べない", |s| {
        s.contains("別の操作に使われています")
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
    wait(&terminal, "bot が開く", |s| s.contains("Enter 送信"));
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

fn chat_kept(store: &mut Store, bot: &str, items: Value) {
    let chat = json!({"id": "c4", "bot": bot, "turns": [], "items": items});
    let index = json!({"current": "c4", "chats": [{"id": "c4", "bot": bot}]});
    for (key, value) in [("ai.chat.c4", chat), ("ai.chats", index)] {
        store.set_setting(key, Some(&value.to_string())).unwrap();
    }
}

fn opened_within(dir: &Path, limit: Duration) -> Vec<String> {
    let start = Instant::now();
    loop {
        let opened = home::take_opens(dir);
        if !opened.is_empty() || start.elapsed() >= limit {
            return opened;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn how_far_the_click_got(
    terminal: &Terminal,
    dir: &Path,
    at: (usize, usize),
    sent: bool,
) -> String {
    let before = screen(terminal);
    let now = find(terminal, "k3v8x1");
    click(terminal, at);
    let again = opened_within(dir, Duration::from_secs(5));
    press(terminal, &["\t", "\r"]);
    let keys = opened_within(dir, Duration::from_secs(5));
    format!(
        "マウスの報告を送った: {sent}\nクリックした位置: {at:?}、失敗したときの位置: {now:?}\n同じ位置のもう一度のクリックで開いた: {again:?}\nTab と Enter で開いた: {keys:?}\n{before}"
    )
}

#[test]
fn links_in_an_answer_ask_the_app_to_open_them() {
    let desk = Desk::new();
    let mut store = Store::open(desk.db()).unwrap();
    let bot = store.ai_bots().unwrap().remove(0);
    let said = "[k3v8x1](malakt-mahoz://task/w4n8) と [m9z4q](malakt-mahoz://artifact/z3)";
    chat_kept(&mut store, &bot.id, json!([{"k": "assistant", "t": said}]));
    let _app = app_opens(&desk.db());
    let terminal = desk.open();
    wait(&terminal, "画面が出る", |s| s.contains(&bot.name));
    click(&terminal, place(&terminal, &bot.name));
    wait(&terminal, "名前だけが出る", |s| {
        bot_pane_shows(s) && s.contains("k3v8x1 と m9z4q") && !s.contains("malakt-mahoz://")
    });
    let dir = desk.dir.path();
    let asked = |what: &str| {
        let opened = opened_within(dir, Duration::from_secs(60));
        assert!(!opened.is_empty(), "{what}\n{}", screen(&terminal));
        opened
    };
    let at = place(&terminal, "k3v8x1");
    let sent = terminal.mouse(Button::Left, Action::Press, at, &Key::default());
    mouse(&terminal, Action::Release, at);
    let opened = opened_within(dir, Duration::from_secs(60));
    assert!(
        !opened.is_empty(),
        "クリックで開く\n{}",
        how_far_the_click_got(&terminal, dir, at, sent)
    );
    assert_eq!(opened, ["malakt-mahoz://task/w4n8"]);
    press_and_wait(&terminal, &["\t"], "リンクのキーが出る", |s| {
        s.contains("リンクを開く")
    });
    press(&terminal, &["\r"]);
    assert_eq!(asked("Tab で選んで開く"), ["malakt-mahoz://artifact/z3"]);
    press(&terminal, &["\t", "\r"]);
    assert_eq!(asked("前のリンク"), ["malakt-mahoz://task/w4n8"]);
}

struct LockedDesk {
    desk: Desk,
    store: Store,
    gate: lock::Gate,
    _app: std::fs::File,
}

fn seconds() -> i64 {
    malakt_core::now_ms() / 1000
}

fn task_shown(s: &str) -> bool {
    s.contains("k3v8x1")
}

fn locked_desk_with_the_app_open() -> LockedDesk {
    let desk = Desk::new();
    assert!(desk.run(&["add", "k3v8x1"]));
    let mut store = Store::open(desk.db()).unwrap();
    lock::enable(&mut store).unwrap();
    let gate = lock::Gate::from_now(&store).unwrap();
    let _app = app_opens(&desk.db());
    LockedDesk {
        desk,
        store,
        gate,
        _app,
    }
}

#[test]
fn the_screen_opens_with_the_app() {
    let mut on = locked_desk_with_the_app_open();
    let terminal = on.desk.open();
    wait(&terminal, "ロック中で開く", |s| {
        s.contains("おかえりなさい！") && s.contains("Ctrl+C か Ctrl+Q で閉じる")
    });
    on.gate.keep_open(&mut on.store, seconds()).unwrap();
    wait(&terminal, "アプリの解除で開く", task_shown);
}

#[test]
fn ctrl_c_closes_the_lock_screen() {
    let on = locked_desk_with_the_app_open();
    let terminal = on.desk.open();
    wait(&terminal, "ロック中で開く", |s| {
        s.contains("おかえりなさい！")
    });
    press(&terminal, &["\x03"]);
    closes(&terminal);
}

#[test]
fn the_screen_locks_the_app_and_opens_with_it_again() {
    let mut on = locked_desk_with_the_app_open();
    on.gate.keep_open(&mut on.store, seconds()).unwrap();
    let terminal = on.desk.open();
    wait(&terminal, "解除中のアプリがあればすぐ開く", task_shown);
    press(&terminal, &[PREFIX, "\x0c"]);
    wait(&terminal, "ロックできる", |s| {
        s.contains("おかえりなさい！")
    });
    let turned = on.gate.turned(&on.store, true, seconds()).unwrap();
    assert_eq!(turned, Some(false));

    on.gate.keep_open(&mut on.store, seconds()).unwrap();
    wait(&terminal, "もう一度開く", task_shown);
    press(&terminal, &["\x11"]);
    closes(&terminal);
}

#[test]
fn a_screen_opened_while_the_app_is_unlocked_locks_with_the_app() {
    let mut on = locked_desk_with_the_app_open();
    on.gate.keep_open(&mut on.store, seconds()).unwrap();
    let first = on.desk.open();
    wait(&first, "解除中のアプリがあればすぐ開く", task_shown);
    press(&first, &["\x11"]);
    closes(&first);
    let again = on.desk.open();
    wait(&again, "閉じたあともすぐ開く", task_shown);
    on.gate.lock(&mut on.store).unwrap();
    wait(&again, "アプリのロックで閉じる", |s| {
        s.contains("おかえりなさい！") && !task_shown(s)
    });
    press(&again, &["\x11"]);
    closes(&again);
}

#[test]
fn the_ai_settings_are_those_of_the_bot_talked_to_last() {
    let desk = Desk::new();
    let mut store = Store::open(desk.db()).unwrap();
    let bot = store.ai_bots().unwrap().remove(0);
    let own = json!({
        &bot.id: {"provider": "claude", "model": "k3v8x1", "effort": "high"},
        "b5": {"provider": "openai", "model": "w5t2n6", "effort": "low"},
    });
    store
        .set_setting("ai.bot.ai", Some(&own.to_string()))
        .unwrap();
    let terminal = desk.open();
    wait(&terminal, "画面が出る", |s| s.contains(&bot.name));
    click(&terminal, place(&terminal, &bot.name));
    wait(&terminal, "bot が開く", |s| s.contains("Enter 送信"));
    click(&terminal, place(&terminal, "設定"));
    let heading = format!("{} の AI", bot.name);
    wait(&terminal, "bot のモデルが出る", |s| {
        settings_show(s, &bot.name, "k3v8x1")
    });
    click(&terminal, place(&terminal, "k3v8x1"));
    let erase = "\x7f".repeat(6);
    type_and_enter(&terminal, &[&erase, "m9z4q"]);
    wait(&terminal, "変えたモデルが出る", |s| {
        s.contains("m9z4q") && s.contains(&heading)
    });
    let saved = saved_when_the_model_is(&terminal, &store, &bot.id, "m9z4q");
    assert_eq!(saved["b5"], own["b5"]);
}

#[test]
fn a_task_added_here_takes_the_workspace_defaults_and_shows_in_its_tab() {
    let desk = Desk::new();
    let mut store = Store::open(desk.db()).unwrap();
    let space = store.create_workspace(None, "w5r8k").unwrap();
    let who = store.create_person("n2f7d", false).unwrap();
    store
        .set_task_defaults(&TaskDefaults {
            workspace_id: space.id.clone(),
            assignee_ids: vec![who.id.clone()],
            priority: Some(1),
            ..TaskDefaults::default()
        })
        .unwrap();
    store
        .set_task_pref(&TaskPref::Workspace(Some(space.id.clone())))
        .unwrap();
    assert!(desk.run(&["add", "g6p1s"]));
    let terminal = desk.open();
    wait(&terminal, "一覧が出る", |s| s.contains("担当外"));
    type_and_enter(&terminal, &["a", "z4m9c"]);
    wait(&terminal, "担当外のタブに出る", |s| {
        s.contains("z4m9c") && s.contains("g6p1s")
    });
    let tasks = store.tasks(&*space.id, &TaskFilter::default()).unwrap();
    assert_eq!(tasks.len(), 2);
    for task in &tasks {
        assert_eq!(task.assignee_ids, std::slice::from_ref(&who.id));
        assert_eq!(task.priority, 1);
    }
    store.add_comment(&tasks[0].id, None, "y7b3t").unwrap();
    press(&terminal, &["/", "y7b3t"]);
    let (hit, other) = (tasks[0].title.clone(), tasks[1].title.clone());
    wait(&terminal, "コメントの言葉で絞る", |s| {
        s.contains(&hit) && !s.contains(&other)
    });
    press(&terminal, &["\x1b", "\t"]);
    wait(&terminal, "未完了のタブに戻る", |s| {
        !s.contains(&hit)
    });
}

#[test]
fn a_model_being_typed_goes_to_the_bot_it_was_opened_for() {
    let desk = Desk::new();
    let mut store = Store::open(desk.db()).unwrap();
    let first = store.ai_bots().unwrap().remove(0);
    let second = store.create_ai_bot("w5t2n6", "").unwrap();
    let own = json!({
        &first.id: {"provider": "claude", "model": "k3v8x1", "effort": "default"},
        &second.id: {"provider": "claude", "model": "h3vz8n", "effort": "default"},
    });
    store
        .set_setting("ai.bot.ai", Some(&own.to_string()))
        .unwrap();
    let terminal = desk.open();
    wait(&terminal, "画面が出る", |s| s.contains("w5t2n6"));
    click(&terminal, place(&terminal, &first.name));
    wait(&terminal, "bot が開く", |s| s.contains("Enter 送信"));
    click(&terminal, place(&terminal, "設定"));
    wait(&terminal, "設定が出る", |s| {
        settings_show(s, &first.name, "k3v8x1")
    });
    click(&terminal, place(&terminal, "k3v8x1"));
    press(&terminal, &["m9z4q", PREFIX, "v"]);
    click(&terminal, place(&terminal, "w5t2n6"));
    wait(&terminal, "別の bot が開く", |s| {
        s.contains("Enter 送信")
    });
    click(&terminal, place(&terminal, "ターミナル版"));
    let last = "閉じると最後の bot に替わる";
    press_and_wait(&terminal, &["\r"], last, |s| {
        s.contains("h3vz8n") && s.contains("w5t2n6 の AI")
    });
    let saved = saved_when_the_model_is(&terminal, &store, &first.id, "k3v8x1m9z4q");
    assert_eq!(saved[&second.id], own[&second.id]);
}

#[test]
fn an_arrow_in_resize_mode_moves_the_border_until_enter() {
    let desk = Desk::new();
    let terminal = desk.open();
    wait(&terminal, "画面が出る", |s| s.contains("新規"));
    press_and_wait(&terminal, &[PREFIX, "v"], "中身を選べる", |s| {
        s.contains("╭ 中身を選ぶ")
    });
    let edge = place(&terminal, "╭ 中身を選ぶ");
    press_and_wait(
        &terminal,
        &[PREFIX, "r"],
        "リサイズのキーが出る",
        |s| s.contains("Enter 終了"),
    );
    press_and_wait(&terminal, &["\x1b[D"], "境目が動く", |_| {
        find(&terminal, "╭ 中身を選ぶ").is_some_and(|at| at != edge)
    });
    assert!(screen(&terminal).contains("リサイズ"));
    press_and_wait(&terminal, &["\r"], "リサイズが終わる", |s| {
        !s.contains("Enter 終了")
    });
}

#[test]
fn down_goes_one_task_at_a_time_and_space_completes_it() {
    let desk = Desk::new();
    let mut titles = ["k3v8x1", "w5t2n6", "g6p1s4"];
    for title in titles {
        assert!(desk.run(&["add", title]));
    }
    let terminal = desk.open();
    wait(&terminal, "タスクが出る", |s| {
        titles.iter().all(|title| s.contains(title))
    });
    titles.sort_by_key(|title| place(&terminal, title).1);
    press(&terminal, &["\x1b[B", "\x1b[B", " "]);
    let store = Store::open(desk.db()).unwrap();
    let completed = || {
        let filter = TaskFilter::default();
        let mut tasks = store.tasks(Scope::All, &filter).unwrap();
        tasks.retain(|task| task.status == Status::Completed);
        tasks.into_iter().map(|t| t.title).collect::<Vec<_>>()
    };
    wait(&terminal, "完了になる", |_| !completed().is_empty());
    assert_eq!(completed(), [titles[2]]);
}

#[test]
fn a_kept_chat_starts_below_the_face_and_a_plain_n_is_typed_into_it() {
    let desk = Desk::new();
    let mut store = Store::open(desk.db()).unwrap();
    let bot = store.ai_bots().unwrap().remove(0);
    chat_kept(&mut store, &bot.id, json!([{"k": "user", "t": "k3v8x1"}]));
    let terminal = desk.open();
    wait(&terminal, "画面が出る", |s| s.contains(&bot.name));
    click(&terminal, place(&terminal, &bot.name));
    wait(&terminal, "bot が開く", |s| {
        bot_pane_shows(s) && s.contains("k3v8x1")
    });
    assert_eq!(place(&terminal, "k3v8x1").1, 5);
    press_and_wait(&terminal, &["n9zt4q"], "入力欄に入る", |s| {
        s.contains("n9zt4q")
    });
    assert!(screen(&terminal).contains("k3v8x1"));
}

#[test]
fn the_face_of_an_empty_chat_is_drawn_one_row_down() {
    let desk = Desk::new();
    let bot = Store::open(desk.db()).unwrap().ai_bots().unwrap().remove(0);
    let terminal = desk.open();
    wait(&terminal, "画面が出る", |s| s.contains(&bot.name));
    click(&terminal, place(&terminal, &bot.name));
    let drawn = |y: usize| {
        let shot = terminal.snapshot();
        let row = &shot.cells[y * shot.cols..][78..90];
        row.iter().any(|cell| cell.c != ' ' || cell.bg != 0x1b1a1d)
    };
    wait(&terminal, "顔が出る", |s| {
        s.contains("Enter 送信") && (2..8).any(drawn) && !drawn(1) && !drawn(8)
    });
}

#[test]
fn enter_changes_the_dots_and_a_paste_goes_into_a_text_setting() {
    let desk = Desk::new();
    let store = Store::open(desk.db()).unwrap();
    let terminal = desk.open();
    wait(&terminal, "画面が出る", |s| s.contains("設定"));
    click(&terminal, place(&terminal, "設定"));
    wait(&terminal, "設定が開く", |s| s.contains("ドット絵"));
    let saved = |key: &str| store.setting(key).unwrap();
    press_and_wait(&terminal, &["\r"], "ドット絵が変わる", |_| {
        saved("tui.dots").as_deref() == Some("2x2")
    });
    press_and_wait(
        &terminal,
        &[&"\x1b[B".repeat(17), "\r"],
        "文の欄が開く",
        |s| s.contains("Enter 保存"),
    );
    terminal.paste("m8x2");
    wait(&terminal, "貼った文が入る", |s| s.contains("m8x2"));
    let (x, y) = place(&terminal, "m8x2");
    wait(&terminal, "カーソルが文の後ろに出る", |_| {
        let cursor = terminal.snapshot().cursor;
        cursor.is_some_and(|(at_x, at_y, _)| (at_x, at_y) == (x + 4, y))
    });
    press_and_wait(&terminal, &["\r"], "文の設定に残る", |_| {
        saved("ai.local.url").as_deref() == Some("m8x2")
    });
}

#[test]
fn long_names_are_cut_inside_the_menu() {
    let desk = Desk::new();
    let mut store = Store::open(desk.db()).unwrap();
    let top = store.create_workspace(None, "k7").unwrap().id;
    store.create_workspace(Some(&top), &"a".repeat(30)).unwrap();
    store.create_ai_bot(&"v".repeat(40), "").unwrap();
    let terminal = desk.open();
    let (space, bot) = (
        format!("{}…", "a".repeat(15)),
        format!("{}…", "v".repeat(16)),
    );
    wait(&terminal, "名前が出る", |s| {
        s.contains(&space) && s.contains(&bot)
    });
    assert!(!screen(&terminal).contains(&"a".repeat(16)));
    assert!(!screen(&terminal).contains(&"v".repeat(17)));
    let (x, y) = place(&terminal, &bot);
    assert_eq!(x, 9);
    wait(&terminal, "メニューの右の線が出る", |_| {
        let shot = terminal.snapshot();
        shot.cells[y * shot.cols + 27].c == '│'
    });
}

#[test]
fn the_shown_tab_of_a_pane_without_focus_is_written_in_ink() {
    let desk = Desk::new();
    let terminal = desk.open();
    wait(&terminal, "画面が出る", |s| s.contains("新規"));
    press(&terminal, &[PREFIX, "v"]);
    wait(&terminal, "前のペインの題の色が変わる", |s| {
        let Some((x, 0)) = find(&terminal, "すべてのタスク") else {
            return false;
        };
        s.contains("中身を選ぶ") && terminal.snapshot().cells[x].fg == 0xf2eff5
    });
}

#[test]
fn a_short_choice_list_scrolls_to_the_chosen_one() {
    let desk = Desk::new();
    let terminal = desk.open_sized(60, 10);
    wait(&terminal, "画面が出る", |s| {
        s.contains("すべてのタスク")
    });
    press_and_wait(&terminal, &[PREFIX, " "], "上から出る", |s| {
        s.contains("ホーム") && !s.contains("新しいターミナル")
    });
    let down = "\x1b[B".repeat(11);
    press_and_wait(&terminal, &[&down], "最後の 4 つが出る", |s| {
        [
            "ワークスペースを追加",
            "bot を追加",
            "新しいターミナル",
            "設定",
        ]
        .iter()
        .all(|name| s.contains(name))
            && !s.contains("ホーム")
    });
}

#[test]
fn only_the_prefix_label_of_the_foot_is_clickable() {
    let desk = Desk::new();
    let terminal = desk.open();
    wait(&terminal, "画面が出る", |s| s.contains("Ctrl+B"));
    let (x, y) = place(&terminal, "Ctrl+B");
    click(&terminal, (x + 7, y));
    click(&terminal, (x + 6, y));
    wait(&terminal, "プレフィックスのキーが出る", |s| {
        s.contains("右に分割")
    });
}

fn completed_titles(db: &Path) -> Vec<String> {
    let store = Store::open(db).unwrap();
    let tasks = store.tasks(Scope::All, &TaskFilter::default()).unwrap();
    tasks
        .into_iter()
        .filter(|task| task.status == Status::Completed)
        .map(|task| task.title)
        .collect()
}

#[test]
fn tasks_completed_and_added_here_read_back_the_same_after_the_screen_is_opened_again() {
    let desk = Desk::new();
    assert!(desk.run(&["add", "k3v8x1"]));
    assert!(desk.run(&["add", "w5t2n6"]));
    let terminal = desk.open();
    wait(&terminal, "二つのタスクが出る", |s| {
        s.contains("k3v8x1") && s.contains("w5t2n6")
    });
    let mut titles = ["k3v8x1", "w5t2n6"];
    titles.sort_by_key(|title| place(&terminal, title).1);
    press(&terminal, &["\x1b[B", " "]);
    wait(&terminal, "二つ目が完了になる", |_| {
        completed_titles(&desk.db()) == [titles[1]]
    });
    type_and_enter(&terminal, &["a", "g6p1s4"]);
    wait(&terminal, "追加したタスクが出る", |s| {
        s.contains("g6p1s4")
    });
    assert_eq!(completed_titles(&desk.db()), [titles[1]]);
    press(&terminal, &["\x11"]);
    closes(&terminal);

    let again = desk.open();
    wait(&again, "閉じたあとも三つ出る", |s| {
        s.contains(titles[0]) && s.contains("g6p1s4")
    });
    assert_eq!(
        Store::open(desk.db())
            .unwrap()
            .tasks(Scope::All, &TaskFilter::default())
            .unwrap()
            .len(),
        3
    );
    press(&again, &["\x11"]);
    closes(&again);
}

#[test]
fn a_title_changed_in_the_store_while_the_screen_is_open_shows_and_a_new_task_is_read_back() {
    let desk = Desk::new();
    assert!(desk.run(&["add", "k3v8x1"]));
    let mut store = Store::open(desk.db()).unwrap();
    let terminal = desk.open();
    wait(&terminal, "タスクが出る", |s| s.contains("k3v8x1"));
    let id = store.tasks(Scope::All, &TaskFilter::default()).unwrap()[0]
        .id
        .clone();
    store
        .update_task(&id, &TaskDraft::titled("n9zt4q"))
        .unwrap();
    wait(&terminal, "書き換えた題が出る", |s| {
        s.contains("n9zt4q") && !s.contains("k3v8x1")
    });
    type_and_enter(&terminal, &["a", "m8x2c1"]);
    let titles = |store: &Store| -> Vec<String> {
        store
            .tasks(Scope::All, &TaskFilter::default())
            .unwrap()
            .into_iter()
            .map(|task| task.title)
            .collect()
    };
    wait(&terminal, "新しいタスクが出る", |s| {
        s.contains("m8x2c1")
    });
    wait(&terminal, "新しいタスクが保存される", |_| {
        titles(&store).contains(&"m8x2c1".to_owned())
    });
    let saved = titles(&store);
    assert!(saved.contains(&"n9zt4q".to_owned()));
    assert_eq!(saved.len(), 2);
}

#[test]
fn each_bot_keeps_its_own_chat_when_switching_back_and_forth() {
    let desk = Desk::new();
    let mut store = Store::open(desk.db()).unwrap();
    let first = store.ai_bots().unwrap().remove(0);
    let second = store.create_ai_bot("w5t2n6", "").unwrap();
    chat_kept(&mut store, &first.id, json!([{"k": "user", "t": "k3v8x1"}]));
    let terminal = desk.open();
    wait(&terminal, "画面が出る", |s| s.contains(&second.name));
    click(&terminal, place(&terminal, &first.name));
    wait(&terminal, "最初の会話が出る", |s| {
        bot_pane_shows(s) && s.contains("k3v8x1")
    });
    click(&terminal, place(&terminal, &second.name));
    wait(&terminal, "別の bot が開く", |s| {
        s.contains("Enter 送信") && !s.contains("k3v8x1")
    });
    click(&terminal, place(&terminal, &first.name));
    wait(&terminal, "最初の会話が戻る", |s| {
        bot_pane_shows(s) && s.contains("k3v8x1")
    });
    click(&terminal, place(&terminal, &second.name));
    wait(&terminal, "二つ目の会話が戻る", |s| {
        s.contains("Enter 送信") && !s.contains("k3v8x1")
    });
}

#[test]
fn a_comment_typed_in_the_detail_is_kept_by_its_task_and_esc_only_drops_the_typing() {
    let desk = Desk::new();
    for title in ["k3v8x1", "w5t2n6"] {
        assert!(desk.run(&["add", title]));
    }
    let terminal = desk.open();
    wait(&terminal, "二つのタスクが出る", |s| {
        s.contains("k3v8x1") && s.contains("w5t2n6")
    });
    let mut titles = ["k3v8x1", "w5t2n6"];
    titles.sort_by_key(|title| place(&terminal, title).1);
    let [top, other] = titles;
    press_and_wait(&terminal, &["\r"], "詳細が開く", |s| {
        s.contains("未着手")
    });
    press_and_wait(&terminal, &["c"], "コメントを書ける", |s| {
        s.contains("Esc キャンセル")
    });
    press(&terminal, &["y7b3t"]);
    press_and_wait(&terminal, &["\x1b"], "書きかけが消える", |s| {
        !s.contains("Esc キャンセル") && !s.contains("y7b3t") && s.contains("未着手")
    });
    let store = Store::open(desk.db()).unwrap();
    let task = |title: &str| {
        store
            .tasks(Scope::All, &TaskFilter::default())
            .unwrap()
            .into_iter()
            .find(|task| task.title == title)
            .unwrap()
    };
    assert!(store.comments(&task(top).id).unwrap().is_empty());

    type_and_enter(&terminal, &["c", "h3vz8n"]);
    wait(&terminal, "コメントが詳細に出る", |s| {
        s.contains("h3vz8n") && !s.contains("Esc キャンセル")
    });
    let me = store
        .people()
        .unwrap()
        .into_iter()
        .find(|p| p.is_self)
        .unwrap();
    let comments = store.comments(&task(top).id).unwrap();
    assert_eq!(comments.len(), 1);
    assert_eq!(comments[0].body, "h3vz8n");
    assert_eq!(comments[0].author_id.as_deref(), Some(me.id.as_str()));

    press_and_wait(&terminal, &["\x1b"], "詳細が閉じる", |s| {
        s.contains("Enter 詳細")
    });
    press_and_wait(
        &terminal,
        &["\x1b[B", "\r"],
        "別のタスクが開く",
        |s| s.contains("未着手") && s.contains(other) && !s.contains("h3vz8n"),
    );
    press_and_wait(&terminal, &["\x1b"], "詳細が閉じる", |s| {
        s.contains("Enter 詳細")
    });
    press_and_wait(
        &terminal,
        &["\x1b[A", "\r"],
        "また開くと書いたコメントが出る",
        |s| s.contains("h3vz8n") && s.contains("未着手"),
    );
    assert_eq!(store.comments(&task(other).id).unwrap().len(), 0);
}

#[test]
fn a_searched_task_completed_in_the_search_moves_to_the_completed_tab_and_back() {
    let desk = Desk::new();
    let titles = ["k3v8x1", "w5t2n6", "g6p1s4"];
    for title in titles {
        assert!(desk.run(&["add", title]));
    }
    let terminal = desk.open();
    wait(&terminal, "三つのタスクが出る", |s| {
        titles.iter().all(|title| s.contains(title))
    });
    type_and_enter(&terminal, &["/", "w5t2"]);
    wait(&terminal, "検索で一つに絞られる", |s| {
        s.contains("検索: w5t2")
            && s.contains("w5t2n6")
            && !s.contains("k3v8x1")
            && !s.contains("g6p1s4")
    });
    press_and_wait(
        &terminal,
        &[" "],
        "絞った行が完了の行になる",
        |s| s.contains("条件に合うタスクはありません。"),
    );
    let store = Store::open(desk.db()).unwrap();
    assert_eq!(completed_titles(&desk.db()), ["w5t2n6"]);

    press_and_wait(
        &terminal,
        &["/", "\x1b"],
        "検索が消えて未完了の二つが出る",
        |s| {
            !s.contains("検索:")
                && s.contains("k3v8x1")
                && s.contains("g6p1s4")
                && !s.contains("w5t2n6")
        },
    );
    press_and_wait(
        &terminal,
        &["\t"],
        "完了のタブに一つだけ出る",
        |s| s.contains("w5t2n6") && !s.contains("k3v8x1") && !s.contains("g6p1s4"),
    );
    press_and_wait(
        &terminal,
        &[" "],
        "完了を戻すと完了のタブから消える",
        |s| s.contains("完了したタスクはありません。"),
    );
    assert!(completed_titles(&desk.db()).is_empty());
    press_and_wait(
        &terminal,
        &["\t", "\t"],
        "未完了のタブに三つ戻る",
        |s| titles.iter().all(|title| s.contains(title)),
    );
    let open = store
        .tasks(Scope::All, &TaskFilter::default())
        .unwrap()
        .into_iter()
        .filter(|task| task.status.is_open())
        .count();
    assert_eq!(open, 3);
}

fn sidebar_row(terminal: &Terminal, name: &str) -> (usize, usize) {
    let at = Cell::new(None);
    wait(terminal, name, |_| {
        at.set(find_in_sidebar(terminal, name));
        at.get().is_some()
    });
    at.get().unwrap()
}

fn find_in_sidebar(terminal: &Terminal, name: &str) -> Option<(usize, usize)> {
    let shot = terminal.snapshot();
    for y in 1..shot.cells.len() / shot.cols {
        let cells: Vec<(usize, char)> = (0..26)
            .filter(|&x| shot.cells[y * shot.cols + x].style & style::SPACER == 0)
            .map(|x| (x, shot.cells[y * shot.cols + x].c))
            .collect();
        let row: String = cells.iter().map(|(_, c)| c).collect();
        if let Some(at) = row.find(name) {
            return Some((cells[row[..at].chars().count()].0, y));
        }
    }
    None
}

fn sidebar_text(terminal: &Terminal, at: (usize, usize)) -> String {
    let shot = terminal.snapshot();
    (0..26)
        .map(|x| shot.cells[at.1 * shot.cols + x].c)
        .collect()
}

#[test]
fn tasks_added_in_each_workspace_and_unfiled_land_there_and_the_command_agrees() {
    let desk = Desk::new();
    let mut store = Store::open(desk.db()).unwrap();
    let parent = store.create_workspace(None, "k7n3p").unwrap();
    let child = store.create_workspace(Some(&parent.id), "w5r8k").unwrap();
    let terminal = desk.open();
    wait(&terminal, "ワークスペースが出る", |s| {
        s.contains("k7n3p") && s.contains("w5r8k")
    });

    click(&terminal, sidebar_row(&terminal, "k7n3p"));
    type_and_enter(&terminal, &["a", "g6p1s4"]);
    wait(&terminal, "親に追加したタスクが出る", |s| {
        s.contains("g6p1s4") && !s.contains("Enter 追加")
    });
    click(&terminal, sidebar_row(&terminal, "w5r8k"));
    type_and_enter(&terminal, &["a", "z4m9c"]);
    wait(&terminal, "子に追加したタスクが出る", |s| {
        s.contains("z4m9c") && !s.contains("Enter 追加")
    });
    click(&terminal, sidebar_row(&terminal, "未所属"));
    type_and_enter(&terminal, &["a", "y7b3t"]);
    wait(
        &terminal,
        "未所属に追加したタスクが出る",
        |s| s.contains("y7b3t") && !s.contains("z4m9c") && !s.contains("Enter 追加"),
    );
    let tasks = store.tasks(Scope::All, &TaskFilter::default()).unwrap();
    let scope_of = |title: &str| {
        tasks
            .iter()
            .find(|task| task.title == title)
            .unwrap()
            .workspace_id
            .clone()
    };
    assert_eq!(scope_of("g6p1s4"), Some(parent.id.clone()));
    assert_eq!(scope_of("z4m9c"), Some(child.id.clone()));
    assert_eq!(scope_of("y7b3t"), None);

    assert!(desk.run(&["add", "m2v9x", "--workspace", "w5r8k"]));
    assert!(desk.run(&["add", "q8w3e"]));
    click(&terminal, sidebar_row(&terminal, "w5r8k"));
    wait(
        &terminal,
        "コマンドで足した子のタスクが出る",
        |s| s.contains("m2v9x") && s.contains("z4m9c") && !s.contains("y7b3t"),
    );
    wait(&terminal, "子の件数が出る", |_| {
        sidebar_text(&terminal, sidebar_row(&terminal, "w5r8k")).contains('2')
    });
    click(&terminal, sidebar_row(&terminal, "すべてのタスク"));
    wait(&terminal, "すべてに出る", |s| {
        s.contains("q8w3e") && s.contains("y7b3t") && s.contains("m2v9x")
    });
}

#[test]
fn a_bot_answer_then_a_tasks_pane_beside_it_completes_and_the_panes_swap_and_close() {
    let desk = Desk::new();
    assert!(desk.run(&["add", "k3v8x1"]));
    let mut store = Store::open(desk.db()).unwrap();
    let bot = store.ai_bots().unwrap().remove(0);
    let _app = app_opens(&desk.db());
    let listener = door::open(&door::of_app(&desk.db()), "q7xk2mvp", 0).unwrap();
    let terminal = desk.open();
    wait(&terminal, "タスクが出る", task_shown);

    click(&terminal, place(&terminal, &bot.name));
    wait(&terminal, "bot が開く", |s| s.contains("Enter 送信"));
    type_and_enter(&terminal, &["m9z4q"]);
    let mut stream = accepted(&listener);
    let mut asks = asked(stream.try_clone().unwrap());
    let mut next = || asks.next().unwrap();
    assert_eq!(next()["token"], "q7xk2mvp");
    assert_eq!(next()["do"], "hello");
    let say = next();
    assert_eq!(say["text"], "m9z4q");
    let chat = say["chat"].as_str().unwrap().to_owned();
    let saved = json!({"id": chat, "bot": bot.id, "turns": [], "items": [
        {"k": "user", "t": "m9z4q"}, {"k": "assistant", "t": "w5t2n6"}]});
    store
        .set_setting(&format!("ai.chat.{chat}"), Some(&saved.to_string()))
        .unwrap();
    let mut tell = |value: Value| door::say(&mut stream, &value).unwrap();
    tell(json!({"id": say["id"], "ok": null}));
    tell(
        json!({"event": "chat", "chat": chat, "running": false, "steps": [],
        "asks": null, "text": "w5t2n6"}),
    );
    wait(&terminal, "答えが出る", |s| s.contains("w5t2n6"));

    press_and_wait(&terminal, &[PREFIX, "v"], "中身を選べる", |s| {
        s.contains("未所属") && s.contains("新しいターミナル")
    });
    press_and_wait(&terminal, &["\r"], "右にタスクが出る", |s| {
        s.contains("Space 完了") && task_shown(s) && s.contains("w5t2n6")
    });
    press_and_wait(&terminal, &[" "], "タスクが完了になる", |s| {
        !task_shown(s)
    });
    assert_eq!(completed_titles(&desk.db()), ["k3v8x1"]);

    press_and_wait(&terminal, &[PREFIX, "h"], "左の bot にいる", |s| {
        s.contains("Enter 送信")
    });
    press_and_wait(
        &terminal,
        &[PREFIX, "L"],
        "ペインが入れ替わる",
        |s| {
            let (tasks, _) = place(&terminal, "すべてのタスク");
            let (bot_x, bot_y) = place(&terminal, &bot.name);
            bot_y == 0 && bot_x > tasks && s.contains("w5t2n6")
        },
    );
    press_and_wait(
        &terminal,
        &[PREFIX, "x"],
        "閉じた会話が右下に移る",
        |s| s.contains("a 追加") && place(&terminal, "w5t2n6").1 > 20,
    );

    press(&terminal, &["\x11"]);
    closes(&terminal);
    let again = desk.open();
    wait(&again, "残ったタスクのペインが開く", |s| {
        s.contains("すべてのタスク") && !task_shown(s)
    });
    press(&again, &["\x11"]);
    closes(&again);
}

#[test]
fn a_new_chat_starts_empty_and_the_model_changed_in_the_settings_shows_for_the_bot() {
    let desk = Desk::new();
    let mut store = Store::open(desk.db()).unwrap();
    let bot = store.ai_bots().unwrap().remove(0);
    let own = json!({&bot.id: {"provider": "claude", "model": "k3v8x1", "effort": "default"}});
    store
        .set_setting("ai.bot.ai", Some(&own.to_string()))
        .unwrap();
    chat_kept(&mut store, &bot.id, json!([{"k": "user", "t": "w5t2n6"}]));
    let terminal = desk.open();
    wait(&terminal, "画面が出る", |s| s.contains(&bot.name));
    click(&terminal, place(&terminal, &bot.name));
    wait(&terminal, "前の会話が出る", |s| {
        s.contains("w5t2n6") && s.contains("Enter 送信")
    });

    press_and_wait(
        &terminal,
        &["\x0e"],
        "新しいチャットが始まる",
        |s| !s.contains("w5t2n6") && s.contains("Enter 送信"),
    );
    click(&terminal, place(&terminal, "設定"));
    let heading = format!("{} の AI", bot.name);
    wait(&terminal, "設定が出る", |s| {
        settings_show(s, &bot.name, "k3v8x1")
    });
    click(&terminal, place(&terminal, "k3v8x1"));
    let erase = "\x7f".repeat(6);
    type_and_enter(&terminal, &[&erase, "m9z4q"]);
    wait(&terminal, "変えたモデルが出る", |s| {
        s.contains("m9z4q") && s.contains(&heading)
    });
    saved_when_the_model_is(&terminal, &store, &bot.id, "m9z4q");
    click(&terminal, sidebar_row(&terminal, &bot.name));
    wait(
        &terminal,
        "前の会話に戻り、新しいモデルが出る",
        |s| s.contains("Enter 送信") && s.contains("m9z4q") && s.contains("w5t2n6"),
    );
}

#[test]
fn a_title_being_typed_is_hidden_when_the_app_locks() {
    let mut on = locked_desk_with_the_app_open();
    on.gate.keep_open(&mut on.store, seconds()).unwrap();
    let terminal = on.desk.open();
    wait(&terminal, "一覧が出る", task_shown);
    press_and_wait(&terminal, &["a", "w5t2n6"], "入力が始まる", |s| {
        s.contains("Enter 追加") && s.contains("w5t2n6")
    });
    on.gate.lock(&mut on.store).unwrap();
    wait(&terminal, "ロックで閉じる", |s| {
        s.contains("おかえりなさい！") && !task_shown(s) && !s.contains("w5t2n6")
    });
}

#[test]
fn a_title_typed_before_a_lock_is_still_there_after_the_unlock_and_is_added_with_enter() {
    let mut on = locked_desk_with_the_app_open();
    on.gate.keep_open(&mut on.store, seconds()).unwrap();
    let terminal = on.desk.open();
    wait(&terminal, "一覧が出る", task_shown);
    press_and_wait(&terminal, &["a", "w5t2n6"], "入力が始まる", |s| {
        s.contains("Enter 追加") && s.contains("w5t2n6")
    });
    press_and_wait(&terminal, &[PREFIX, "\x0c"], "ロックで閉じる", |s| {
        s.contains("おかえりなさい！") && !task_shown(s) && !s.contains("w5t2n6")
    });
    let turned = on.gate.turned(&on.store, true, seconds()).unwrap();
    assert_eq!(turned, Some(false));
    on.gate.keep_open(&mut on.store, seconds()).unwrap();
    wait(&terminal, "解除で入力の途中が戻る", |s| {
        task_shown(s) && s.contains("w5t2n6") && s.contains("Enter 追加")
    });
    press_and_wait(&terminal, &["\r"], "追加したタスクが出る", |s| {
        s.contains("w5t2n6") && !s.contains("Enter 追加")
    });
    let titles = |on: &LockedDesk| -> Vec<String> {
        Store::open(on.desk.db())
            .unwrap()
            .tasks(Scope::All, &TaskFilter::default())
            .unwrap()
            .into_iter()
            .map(|task| task.title)
            .collect()
    };
    let saved = titles(&on);
    assert_eq!(saved.len(), 2);
    assert!(saved.contains(&"k3v8x1".to_owned()));
    assert!(saved.contains(&"w5t2n6".to_owned()));
}

#[test]
fn a_task_added_from_the_shell_pane_shows_in_the_list_and_the_shell_output_stays_when_switching() {
    let desk = Desk::new();
    assert!(desk.run(&["add", "k3v8x1"]));
    let terminal = desk.open();
    wait(&terminal, "タスクが出る", task_shown);
    press_and_wait(&terminal, &[PREFIX, "v"], "中身を選べる", |s| {
        s.contains("新しいターミナル")
    });
    click(&terminal, place(&terminal, "新しいターミナル"));
    wait(&terminal, "シェルが開く", |s| {
        !s.contains("新しいターミナル")
    });
    let store = Store::open(desk.db()).unwrap();
    let titles = || -> Vec<String> {
        store
            .tasks(Scope::All, &TaskFilter::default())
            .unwrap()
            .into_iter()
            .map(|task| task.title)
            .collect()
    };
    let typed = format!("{MALAKT} add q1w2e3");
    press_and_wait(&terminal, &[&typed], "打った文が出る", |s| {
        s.contains("q1w2e3")
    });
    press_and_wait(
        &terminal,
        &["\r"],
        "シェルの追加が一覧に出る",
        |s| {
            titles().contains(&"q1w2e3".to_owned())
                && s.matches("q1w2e3").count() >= 2
                && s.contains("k3v8x1")
        },
    );
    assert_eq!(titles().len(), 2);

    press_and_wait(
        &terminal,
        &[PREFIX, "h"],
        "タスクのペインにいる",
        |s| s.contains("Space 完了"),
    );
    assert!(screen(&terminal).matches("q1w2e3").count() >= 2);
    press_and_wait(&terminal, &[PREFIX, "l"], "シェルに戻る", |s| {
        !s.contains("Space 完了")
    });
    assert!(screen(&terminal).matches("q1w2e3").count() >= 2);
    press(&terminal, &["\x11"]);
    closes(&terminal);
}

fn shell_beside_the_tasks(desk: &Desk) -> Terminal {
    assert!(desk.run(&["add", "k3v8x1"]));
    let terminal = desk.open();
    wait(&terminal, "タスクが出る", task_shown);
    press_and_wait(&terminal, &[PREFIX, "v"], "中身を選べる", |s| {
        s.contains("新しいターミナル")
    });
    click(&terminal, place(&terminal, "新しいターミナル"));
    wait(&terminal, "シェルが開く", |s| {
        !s.contains("新しいターミナル")
    });
    terminal
}

#[test]
fn the_cursor_of_a_shell_is_shown_after_what_is_typed_in_it() {
    let desk = Desk::new();
    let terminal = shell_beside_the_tasks(&desk);
    press(&terminal, &["q7xk2mvp"]);
    wait(
        &terminal,
        "打った字の後ろにカーソルが出る",
        |_| {
            let shot = terminal.snapshot();
            shot.cursor.is_some_and(|(x, y, _)| {
                let end = y * shot.cols + x;
                let before = shot.cells[..end].iter().rev().take(8);
                before.map(|cell| cell.c).eq("q7xk2mvp".chars().rev())
            })
        },
    );
    press(&terminal, &["\x11"]);
    closes(&terminal);
}

#[cfg(unix)]
#[test]
fn a_click_in_a_shell_reaches_the_program_that_reads_the_mouse() {
    let desk = Desk::new();
    let terminal = shell_beside_the_tasks(&desk);
    let typed = r"printf '\033[?1000h\033[?1006h'; echo q7x'k2m'vp; cat -v";
    press_and_wait(
        &terminal,
        &[typed, "\r"],
        "マウスを読み始める",
        |s| s.contains("q7xk2mvp"),
    );
    click(&terminal, place(&terminal, "q7xk2mvp"));
    wait(&terminal, "クリックが届く", |s| s.contains("^[[<0;"));
    press(&terminal, &["\x11"]);
    closes(&terminal);
}

#[test]
fn a_filter_and_a_commented_row_stay_when_another_pane_opens_beside_them() {
    let desk = Desk::new();
    let mut store = Store::open(desk.db()).unwrap();
    store.create_workspace(None, "k7n3p").unwrap();
    drop(store);
    for title in ["k3v8x1", "w5x2n6", "g6p1s4"] {
        assert!(desk.run(&["add", title, "--workspace", "k7n3p"]));
    }
    assert!(desk.run(&["add", "h3vz8n"]));
    let terminal = desk.open();
    wait(&terminal, "未所属のタスクが出る", |s| {
        s.contains("h3vz8n")
    });
    click(&terminal, sidebar_row(&terminal, "k7n3p"));
    wait(
        &terminal,
        "ワークスペースのタスクが出る",
        |s| s.contains("g6p1s4") && !s.contains("h3vz8n"),
    );
    press_and_wait(&terminal, &["/"], "検索の欄が出る", |s| {
        s.contains("Enter 検索")
    });
    type_and_enter(&terminal, &["x"]);
    wait(&terminal, "検索で二つに絞られる", |s| {
        s.contains("検索: x")
            && s.contains("k3v8x1")
            && s.contains("w5x2n6")
            && !s.contains("g6p1s4")
    });
    let mut titles = ["k3v8x1", "w5x2n6"];
    titles.sort_by_key(|title| place(&terminal, title).1);
    let lower = titles[1];
    press_and_wait(&terminal, &["\x1b[B"], "二つ目の行を選ぶ", |s| {
        s.contains("検索: x")
    });
    press_and_wait(&terminal, &["\r"], "詳細が開く", |s| {
        s.contains("未着手")
    });
    press_and_wait(&terminal, &["c"], "コメントを書ける", |s| {
        s.contains("Esc キャンセル")
    });
    type_and_enter(&terminal, &["m4x7v2"]);
    wait(&terminal, "コメントが詳細に出る", |s| {
        s.contains("m4x7v2") && !s.contains("Esc キャンセル")
    });
    press_and_wait(&terminal, &["\x1b"], "詳細が閉じる", |s| {
        s.contains("Enter 詳細")
    });
    press_and_wait(&terminal, &[PREFIX, "v"], "中身を選べる", |s| {
        s.contains("新しいターミナル")
    });
    press_and_wait(&terminal, &["\r"], "右にタスクが出る", |s| {
        task_shown(s)
    });
    press_and_wait(&terminal, &[PREFIX, "h"], "左に戻る", |s| {
        s.contains("検索: x") && s.contains("k3v8x1") && s.contains("w5x2n6")
    });
    press_and_wait(&terminal, &["\r"], "選んだ行の詳細が開く", |s| {
        s.contains("未着手") && s.contains("m4x7v2") && s.contains(lower)
    });
    let store = Store::open(desk.db()).unwrap();
    let task = store
        .tasks(Scope::All, &TaskFilter::default())
        .unwrap()
        .into_iter()
        .find(|task| task.title == lower)
        .unwrap();
    let comments = store.comments(&task.id).unwrap();
    assert_eq!(comments.len(), 1);
    assert_eq!(comments[0].body, "m4x7v2");
}

#[test]
fn a_task_added_in_a_workspace_inside_a_workspace_counts_in_the_parent_and_completes_from_the_search(
) {
    let desk = Desk::new();
    let mut store = Store::open(desk.db()).unwrap();
    let parent = store.create_workspace(None, "k7n3p").unwrap();
    store.create_workspace(Some(&parent.id), "w5r8k").unwrap();
    let terminal = desk.open();
    wait(&terminal, "ワークスペースが出る", |s| {
        s.contains("k7n3p") && s.contains("w5r8k")
    });

    click(&terminal, sidebar_row(&terminal, "k7n3p"));
    type_and_enter(&terminal, &["a", "g6p1s4"]);
    wait(&terminal, "親に追加したタスクが出る", |s| {
        s.contains("g6p1s4") && !s.contains("Enter 追加")
    });
    assert!(!screen(&terminal).contains("w5r8k  1"));
    click(&terminal, sidebar_row(&terminal, "w5r8k"));
    type_and_enter(&terminal, &["a", "z4m9c"]);
    wait(&terminal, "子に追加したタスクが出る", |s| {
        s.contains("z4m9c") && !s.contains("Enter 追加")
    });
    click(&terminal, sidebar_row(&terminal, "k7n3p"));
    wait(&terminal, "親の一覧に子の数が出る", |s| {
        s.contains("g6p1s4") && s.contains("w5r8k  1") && !s.contains("z4m9c")
    });

    click(&terminal, sidebar_row(&terminal, "w5r8k"));
    press_and_wait(&terminal, &["/", "z4m9"], "検索の入力が出る", |s| {
        s.contains("検索: z4m9")
    });
    press_and_wait(&terminal, &["\r"], "検索で一つに絞られる", |s| {
        s.contains("検索: z4m9")
            && s.contains("z4m9c")
            && !s.contains("g6p1s4")
            && !s.contains("Enter 検索")
    });
    press_and_wait(
        &terminal,
        &[" "],
        "絞った行が完了の行になる",
        |s| s.contains("条件に合うタスクはありません。"),
    );
    assert_eq!(completed_titles(&desk.db()), ["z4m9c"]);
}

#[test]
fn a_comment_draft_in_the_detail_stays_on_its_task_when_the_list_changes_outside() {
    let desk = Desk::new();
    let titles = ["k3v8x1", "w5t2n6"];
    let mut store = Store::open(desk.db()).unwrap();
    for title in titles {
        store.create_task(None, &TaskDraft::titled(title)).unwrap();
    }
    let terminal = desk.open();
    wait(&terminal, "二つのタスクが出る", |s| {
        titles.iter().all(|title| s.contains(title))
    });
    let mut sorted = titles;
    sorted.sort_by_key(|title| place(&terminal, title).1);
    let [top, lower] = sorted;
    press_and_wait(&terminal, &["\x1b[B"], "二つ目の行を選ぶ", |s| {
        s.contains(lower)
    });
    press_and_wait(&terminal, &["\r"], "詳細が開く", |s| {
        s.contains("未着手")
    });
    press_and_wait(&terminal, &["c"], "コメントを書ける", |s| {
        s.contains("Esc キャンセル")
    });
    press(&terminal, &["g6p1s4"]);
    wait(&terminal, "打った文が出る", |s| s.contains("g6p1s4"));

    store
        .create_task(None, &TaskDraft::titled("h3vz8n"))
        .unwrap();
    let id = store
        .tasks(Scope::All, &TaskFilter::default())
        .unwrap()
        .into_iter()
        .find(|task| task.title == top)
        .unwrap()
        .id;
    store
        .update_task(&id, &TaskDraft::titled("n9zt4q"))
        .unwrap();
    wait(
        &terminal,
        "外から足したタスクと書き換えた題が出る",
        |s| s.contains("h3vz8n") && s.contains("n9zt4q"),
    );

    let shown = screen(&terminal);
    assert!(shown.contains("Esc キャンセル"));
    assert!(shown.contains("g6p1s4"));
    assert!(shown.contains(lower) && shown.contains("未着手"));

    press_and_wait(&terminal, &["\r"], "コメントが詳細に出る", |s| {
        s.contains("g6p1s4") && !s.contains("Esc キャンセル")
    });
    let lower_id = store
        .tasks(Scope::All, &TaskFilter::default())
        .unwrap()
        .into_iter()
        .find(|task| task.title == lower)
        .unwrap()
        .id;
    let comments: Vec<String> = store
        .comments(&lower_id)
        .unwrap()
        .into_iter()
        .map(|comment| comment.body)
        .collect();
    assert_eq!(comments, ["g6p1s4"]);
    assert!(store.comments(&id).unwrap().is_empty());
}

#[test]
fn a_model_chosen_in_a_chat_is_kept_by_that_chat_and_by_new_chats() {
    let desk = Desk::new();
    let mut store = Store::open(desk.db()).unwrap();
    let bot = store.ai_bots().unwrap().remove(0);
    let own = json!({&bot.id: {"provider": "claude", "model": "k3v8x1", "effort": "high"}});
    store
        .set_setting("ai.bot.ai", Some(&own.to_string()))
        .unwrap();
    chat_kept(&mut store, &bot.id, json!([{"k": "user", "t": "w5t2n6"}]));
    let terminal = desk.open();
    wait(&terminal, "画面が出る", |s| s.contains(&bot.name));
    click(&terminal, place(&terminal, &bot.name));
    wait(&terminal, "モデルが出る", |s| {
        s.contains("Claude　k3v8x1 (high)")
    });
    press_and_wait(&terminal, &["/"], "コマンドが出る", |s| {
        s.contains("/model  モデルを変更")
    });
    type_and_enter(&terminal, &["model gpt-6.2-sol"]);
    wait(&terminal, "モデルが見つかる", |s| {
        s.contains("ChatGPT　API")
    });
    press_and_wait(&terminal, &["\r"], "深さを選べる", |s| {
        s.contains("考える深さ")
    });
    let shown = "変えたモデルが出る";
    type_and_enter(&terminal, &["low"]);
    wait(&terminal, shown, |s| {
        s.contains("gpt-6.2-sol (low)") && s.contains("Enter 送信")
    });
    let read = |key: &str| -> Value {
        serde_json::from_str(&store.setting(key).unwrap().unwrap()).unwrap()
    };
    let chosen = &read("ai.bot.ai")[&bot.id];
    assert_eq!(
        (&chosen["model"], &chosen["effort"]),
        (&json!("gpt-6.2-sol"), &json!("low"))
    );
    let index = read("ai.chats");
    let chat = index["chats"][0]["id"].as_str().unwrap();
    let chat = read(&format!("ai.chat.{chat}"));
    assert_eq!(&chat["ai"], chosen);
    assert_eq!(chat["items"].as_array().unwrap().len(), 1);
}

#[test]
fn a_model_chosen_while_the_app_is_open_is_asked_of_the_app() {
    let desk = Desk::new();
    let store = Store::open(desk.db()).unwrap();
    let bot = store.ai_bots().unwrap().remove(0);
    let app = app_opens(&desk.db());
    let listener = door::open(&door::of_app(&desk.db()), "q7xk2mvp", 0).unwrap();
    let terminal = desk.open();
    wait(&terminal, "画面が出る", |s| s.contains(&bot.name));
    click(&terminal, place(&terminal, &bot.name));
    wait(&terminal, "bot が開く", |s| s.contains("Enter 送信"));
    type_and_enter(&terminal, &["/model gpt-6.2-sol"]);
    wait(&terminal, "モデルが見つかる", |s| {
        s.contains("ChatGPT")
    });
    press_and_wait(&terminal, &["\r"], "深さを選べる", |s| {
        s.contains("考える深さ")
    });
    type_and_enter(&terminal, &["high"]);
    let mut stream = accepted(&listener);
    let mut asks = asked(stream.try_clone().unwrap());
    let ask = asks.find(|ask| ask["do"] == "mind").unwrap();
    assert_eq!(ask["bot"], json!(bot.id));
    assert_eq!(
        (&ask["service"], &ask["model"], &ask["effort"]),
        (&json!("chatgpt"), &json!("gpt-6.2-sol"), &json!("high"))
    );
    assert!(store.setting("ai.bot.ai").unwrap().is_none());
    door::say(&mut stream, &json!({"id": ask["id"], "error": "p2xw7d"})).unwrap();
    wait(&terminal, "断られた理由が出る", |s| {
        s.contains("p2xw7d")
    });
    drop(app);
}

#[test]
fn a_model_chosen_while_a_chat_answers_here_is_also_asked_of_the_app_for_the_bot() {
    let desk = Desk::new();
    let mut store = Store::open(desk.db()).unwrap();
    let bot = store.ai_bots().unwrap().remove(0);
    let service = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", service.local_addr().unwrap());
    let custom = json!([{"n": 3, "name": "w5t2", "url": url, "api": "openai"}]);
    let own = json!({&bot.id: {"provider": "custom-3", "model": "k3v8x1", "effort": "default"}});
    for (key, value) in [("ai.custom", custom), ("ai.bot.ai", own)] {
        store.set_setting(key, Some(&value.to_string())).unwrap();
    }
    let terminal = desk.open();
    wait(&terminal, "画面が出る", |s| s.contains(&bot.name));
    click(&terminal, place(&terminal, &bot.name));
    wait(&terminal, "bot が開く", |s| s.contains("Enter 送信"));
    type_and_enter(&terminal, &["m9z4q"]);
    let _answering = accepted(&service);
    let app = app_opens(&desk.db());
    let listener = door::open(&door::of_app(&desk.db()), "q7xk2mvp", 0).unwrap();
    type_and_enter(&terminal, &["/model gpt-6.2-sol"]);
    wait(&terminal, "モデルが見つかる", |s| {
        s.contains("ChatGPT")
    });
    press_and_wait(&terminal, &["\r"], "深さを選べる", |s| {
        s.contains("考える深さ")
    });
    type_and_enter(&terminal, &["high"]);
    let stream = accepted(&listener);
    let mut asks = asked(stream);
    let ask = asks.find(|ask| ask["do"] == "mind").unwrap();
    assert_eq!(
        (&ask["chat"], &ask["bot"], &ask["model"], &ask["effort"]),
        (
            &json!(""),
            &json!(bot.id),
            &json!("gpt-6.2-sol"),
            &json!("high")
        )
    );
    wait(&terminal, "会話のモデルも変わる", |s| {
        s.contains("gpt-6.2-sol (high)")
    });
    drop(app);
}

#[test]
fn the_task_list_reaches_the_bottom_of_its_pane_while_nothing_is_typed() {
    let desk = Desk::new();
    let mut store = Store::open(desk.db()).unwrap();
    for n in 10..40 {
        let title = format!("q7xk{n}");
        store.create_task(None, &TaskDraft::titled(&title)).unwrap();
    }
    let terminal = desk.open_sized(140, 20);
    wait(&terminal, "一覧が下の枠まで並ぶ", |s| {
        let lines: Vec<&str> = s.lines().collect();
        let last = lines.iter().rposition(|line| line.contains("q7xk"));
        last.and_then(|y| lines.get(y + 1))
            .is_some_and(|line| line.contains('╯'))
    });
}

#[test]
fn an_empty_description_field_left_for_another_pane_shows_its_name() {
    let desk = Desk::new();
    assert!(desk.run(&["add", "k3v8x1"]));
    let terminal = desk.open();
    wait(&terminal, "一覧が出る", |s| s.contains("k3v8x1"));
    press(&terminal, &["n"]);
    wait(&terminal, "説明を書ける", |_| {
        terminal.snapshot().cursor.is_some()
    });
    press(&terminal, &[PREFIX, "v"]);
    wait(&terminal, "欄の名前が出る", |s| {
        s.contains("中身を選ぶ") && s.contains("│ 説明 ")
    });
}

#[test]
fn the_wheel_and_the_arrows_choose_a_notice_and_stop_at_the_last_one() {
    let desk = Desk::new();
    let mut store = Store::open(desk.db()).unwrap();
    for text in ["q7xk2mvp。c4wn8rtd", "h3vz8n。m9z4q"] {
        store.add_fault_notice(text).unwrap();
    }
    let terminal = desk.open();
    wait(&terminal, "画面が出る", |s| s.contains("通知"));
    wait(&terminal, "マウスを受け取る", |_| {
        terminal.mouse_mode()
    });
    click(&terminal, place(&terminal, "通知"));
    let mut rows = ["q7xk2mvp", "h3vz8n"].map(|title| place(&terminal, title));
    rows.sort_by_key(|at| at.1);
    let [top, lower] = rows;
    let chosen = |(x, y): (usize, usize)| {
        let shot = terminal.snapshot();
        shot.cells[y * shot.cols + x].bg == 0x3b3121
    };
    wait(&terminal, "上の通知を選んでいる", |_| chosen(top));
    terminal.wheel(-1, top, &Key::default());
    wait(&terminal, "ホイールで下を選ぶ", |_| chosen(lower));
    press(&terminal, &["\x1b[B", "\x1b[A"]);
    wait(&terminal, "上に戻る", |_| chosen(top));
}

#[test]
fn a_long_name_column_of_a_managed_page_takes_three_fifths_of_a_narrow_pane() {
    let desk = Desk::new();
    let terminal = desk.open_sized(30, 300);
    wait(&terminal, "画面が出る", |s| s.contains("すべて"));
    press_and_wait(&terminal, &[PREFIX, " "], "中身を選べる", |s| {
        s.contains("設定")
    });
    click(&terminal, place(&terminal, "設定"));
    click(&terminal, place(&terminal, "HTTP 接続"));
    let (host, value) = (place(&terminal, "ホスト"), place(&terminal, "localh"));
    assert_eq!(value.1, host.1);
    assert_eq!(value.0 - host.0, 14);
}

#[test]
fn the_thinking_mark_keeps_turning_while_the_answer_is_awaited() {
    let desk = Desk::new();
    let mut store = Store::open(desk.db()).unwrap();
    let bot = store.ai_bots().unwrap().remove(0);
    let service = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", service.local_addr().unwrap());
    let custom = json!([{"n": 3, "name": "w5t2", "url": url, "api": "openai"}]);
    let own = json!({&bot.id: {"provider": "custom-3", "model": "k3v8x1", "effort": "default"}});
    for (key, value) in [("ai.custom", custom), ("ai.bot.ai", own)] {
        store.set_setting(key, Some(&value.to_string())).unwrap();
    }
    let terminal = desk.open();
    wait(&terminal, "画面が出る", |s| s.contains(&bot.name));
    click(&terminal, place(&terminal, &bot.name));
    wait(&terminal, "bot が開く", |s| s.contains("Enter 送信"));
    type_and_enter(&terminal, &["m9z4q"]);
    let _answering = accepted(&service);
    let seen = std::cell::RefCell::new(std::collections::HashSet::new());
    wait(&terminal, "印が回り続ける", |s| {
        let marks = s.chars().filter(|c| "⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏".contains(*c));
        seen.borrow_mut().extend(marks);
        seen.borrow().len() >= 4
    });
}

#[test]
fn down_stops_at_the_last_setting() {
    let desk = Desk::new();
    let terminal = desk.open();
    wait(&terminal, "画面が出る", |s| s.contains("設定"));
    click(&terminal, place(&terminal, "設定"));
    wait(&terminal, "設定が開く", |s| s.contains("ドット絵"));
    for _ in 0..80 {
        terminal.write(b"\x1b[B".to_vec());
    }
    press_and_wait(
        &terminal,
        &["\r"],
        "最後の行のプラグインが開く",
        |s| s.contains("プラグインを追加"),
    );
}

#[test]
fn down_stops_at_the_last_filter() {
    let desk = Desk::new();
    assert!(desk.run(&["add", "k3v8x1"]));
    let terminal = desk.open();
    wait(&terminal, "一覧が出る", |s| s.contains("k3v8x1"));
    press_and_wait(&terminal, &["f"], "絞り込みが開く", |s| {
        s.contains("絞り込みを解除")
    });
    press(&terminal, &["\x1b[B"; 9]);
    press_and_wait(
        &terminal,
        &["\x1b[A", "\r"],
        "最後の一つ上が変わる",
        |s| s.contains("絞り込み 1"),
    );
}

#[test]
fn the_field_of_a_task_being_changed_is_named() {
    let desk = Desk::new();
    assert!(desk.run(&["add", "k3v8x1"]));
    let terminal = desk.open();
    wait(&terminal, "一覧が出る", |s| s.contains("k3v8x1"));
    let chat = place(&terminal, "メッセージ");
    press_and_wait(&terminal, &["g"], "進捗を選べる", |s| {
        s.contains("75%")
    });
    click(&terminal, chat);
    wait(&terminal, "進捗の欄の名前", |s| {
        s.contains("進捗") && !s.contains("タスクを削除")
    });
    click(&terminal, place(&terminal, "未完了"));
    press(&terminal, &["\x1b", "e"]);
    press(&terminal, &["\x7f"; 6]);
    click(&terminal, chat);
    wait(&terminal, "タイトルの欄の名前", |s| {
        s.contains("タイトル") && !s.contains("タスクを追加")
    });
}

#[test]
fn the_date_of_a_workspace_is_written_at_the_right_of_the_home_screen() {
    let desk = Desk::new();
    let mut store = Store::open(desk.db()).unwrap();
    let space = store.create_workspace(None, "w5r8k").unwrap();
    store
        .set_workspace_date(&space.id, Some("2001-02-03"))
        .unwrap();
    let terminal = desk.open();
    wait(&terminal, "画面が出る", |s| s.contains("ホーム"));
    click(&terminal, place(&terminal, "ホーム"));
    wait(&terminal, "ホームが開く", |s| {
        s.contains("期限が近いタスク") && s.contains("2001")
    });
    let date = place(&terminal, "2001");
    let shot = terminal.snapshot();
    let row: String = shot.cells[date.1 * shot.cols..(date.1 + 1) * shot.cols]
        .iter()
        .map(|cell| cell.c)
        .collect();
    let name = row.rfind("w5r8k").unwrap();
    assert!(row[name..].contains("2001"), "{row}");
    assert!(date.0 > row[..name].chars().count() + 20, "{row}");
}

#[test]
fn the_heading_of_the_tasks_names_the_chosen_order() {
    let desk = Desk::new();
    let mut store = Store::open(desk.db()).unwrap();
    store.set_setting("tui.tasks.sort", Some("Title")).unwrap();
    let terminal = desk.open();
    wait(&terminal, "並び順が出る", |s| {
        s.contains("タイトル順")
    });
}

#[test]
fn a_long_home_scrolls_to_the_chosen_row() {
    let desk = Desk::new();
    let mut store = Store::open(desk.db()).unwrap();
    let names: Vec<String> = (10..20).map(|n| format!("q7xk{n}")).collect();
    for name in &names {
        store.create_workspace(None, name).unwrap();
    }
    let last = store.workspaces().unwrap().pop().unwrap().name;
    let terminal = desk.open_sized(140, 12);
    wait(&terminal, "マウスを受け取る", |_| {
        terminal.mouse_mode()
    });
    click(&terminal, place(&terminal, "ホーム"));
    wait(&terminal, "ホームが開く", |s| s.contains("╭ ホーム"));
    press(&terminal, &[PREFIX, "s"]);
    wait(&terminal, "一覧だけになる", |s| {
        !s.contains("Malakt Mahoz")
    });
    terminal.write("\x1b[B".repeat(12).into_bytes());
    wait(&terminal, "選んだ行が出る", |s| s.contains(&last));
}

#[test]
fn the_title_of_an_artifact_is_not_covered_by_its_time() {
    let desk = Desk::new();
    let mut store = Store::open(desk.db()).unwrap();
    let title = "k3v8x1w5t2n6";
    store
        .create_artifact(None, title, Kind::Markdown, "吾輩は猫である。")
        .unwrap();
    let terminal = desk.open();
    wait(&terminal, "マウスを受け取る", |_| {
        terminal.mouse_mode()
    });
    click(&terminal, place(&terminal, "アーティファクト"));
    wait(&terminal, "一覧が開く", |s| {
        s.contains("╭ アーティファクト")
    });
    wait(&terminal, "題が全部出る", |s| s.contains(title));
}

#[test]
fn the_notices_pane_is_duplicated_beside_itself() {
    let desk = Desk::new();
    let terminal = desk.open();
    wait(&terminal, "マウスを受け取る", |_| {
        terminal.mouse_mode()
    });
    click(&terminal, place(&terminal, "通知"));
    wait(&terminal, "通知が開く", |s| s.contains("╭ 通知"));
    press(&terminal, &[PREFIX, "d"]);
    wait(&terminal, "通知が2つになる", |s| {
        s.matches("╭ 通知").count() == 2
    });
}

fn comment_bodies(db: &Path, task: &str) -> Vec<String> {
    let store = Store::open(db).unwrap();
    store
        .comments(task)
        .unwrap()
        .into_iter()
        .map(|comment| comment.body)
        .collect()
}

#[test]
fn a_comment_added_edited_and_deleted_here_reads_the_same_from_another_store_each_time() {
    let desk = Desk::new();
    assert!(desk.run(&["add", "k3v8x1"]));
    let task = Store::open(desk.db())
        .unwrap()
        .tasks(Scope::All, &TaskFilter::default())
        .unwrap()[0]
        .id
        .clone();
    let terminal = desk.open();
    wait(&terminal, "タスクが出る", |s| s.contains("k3v8x1"));
    press_and_wait(&terminal, &["\r"], "詳細が開く", |s| {
        s.contains("未着手")
    });
    type_and_enter(&terminal, &["c", "h3vz8n"]);
    wait(&terminal, "コメントが詳細に出る", |s| {
        s.contains("h3vz8n") && !s.contains("Esc キャンセル")
    });
    assert_eq!(comment_bodies(&desk.db(), &task), ["h3vz8n"]);

    press(&terminal, &["J"]);
    press_and_wait(&terminal, &["E"], "コメントの編集が出る", |s| {
        s.contains("h3vz8n") && s.contains("未着手")
    });
    let erase = "\x7f".repeat(6);
    type_and_enter(&terminal, &[&erase, "q7xk2m"]);
    wait(&terminal, "編集したコメントが出る", |s| {
        s.contains("q7xk2m") && !s.contains("h3vz8n")
    });
    wait(
        &terminal,
        "編集したコメントが保存される",
        |_| comment_bodies(&desk.db(), &task) == ["q7xk2m"],
    );

    press_and_wait(&terminal, &["\x7f"], "コメントが消える", |s| {
        !s.contains("q7xk2m") && s.contains("未着手")
    });
    assert!(comment_bodies(&desk.db(), &task).is_empty());

    press_and_wait(&terminal, &["\x1b"], "詳細が閉じる", |s| {
        s.contains("Enter 詳細")
    });
    press_and_wait(&terminal, &["\r"], "もう一度開く", |s| {
        s.contains("未着手") && !s.contains("q7xk2m")
    });
    assert!(comment_bodies(&desk.db(), &task).is_empty());
}

#[test]
fn a_searched_task_deleted_and_undone_keeps_the_search_rows_right_and_clearing_the_search_shows_all(
) {
    let desk = Desk::new();
    let titles = ["k3v8x1", "w5t2n6", "g6p1s4"];
    for title in titles {
        assert!(desk.run(&["add", title]));
    }
    let terminal = desk.open();
    wait(&terminal, "三つのタスクが出る", |s| {
        titles.iter().all(|title| s.contains(title))
    });
    type_and_enter(&terminal, &["/", "w5t2"]);
    wait(&terminal, "検索で一つに絞られる", |s| {
        s.contains("検索: w5t2") && s.contains("w5t2n6") && !s.contains("k3v8x1")
    });
    press_and_wait(&terminal, &["\x7f"], "削除の選択が出る", |s| {
        s.contains("削除する")
    });
    press_and_wait(
        &terminal,
        &["\x1b[B", "\r"],
        "検索の結果が空になる",
        |s| s.contains("条件に合うタスクはありません。") && !s.contains("w5t2n6"),
    );
    let titles_saved = |db: &Path| -> Vec<String> {
        Store::open(db)
            .unwrap()
            .tasks(Scope::All, &TaskFilter::default())
            .unwrap()
            .into_iter()
            .map(|task| task.title)
            .collect()
    };
    assert_eq!(titles_saved(&desk.db()).len(), 2);
    assert!(!titles_saved(&desk.db()).contains(&"w5t2n6".to_owned()));

    press_and_wait(
        &terminal,
        &["u"],
        "取り消すと検索の中に戻る",
        |s| s.contains("検索: w5t2") && s.contains("w5t2n6") && !s.contains("k3v8x1"),
    );
    assert_eq!(titles_saved(&desk.db()).len(), 3);

    press_and_wait(
        &terminal,
        &["/", "\x1b"],
        "検索を解くと三つ出る",
        |s| !s.contains("検索:") && titles.iter().all(|title| s.contains(title)),
    );
    let open = Store::open(desk.db())
        .unwrap()
        .tasks(Scope::All, &TaskFilter::default())
        .unwrap()
        .into_iter()
        .filter(|task| task.status.is_open())
        .count();
    assert_eq!(open, 3);
}

#[test]
fn a_due_and_priority_changed_in_the_detail_show_in_the_list_and_undo_takes_each_back() {
    let desk = Desk::new();
    assert!(desk.run(&["add", "k3v8x1"]));
    let who = Store::open(desk.db())
        .unwrap()
        .create_person("n2f7d", false)
        .unwrap();
    let task = |db: &Path| -> malakt_core::Task {
        Store::open(db)
            .unwrap()
            .tasks(Scope::All, &TaskFilter::default())
            .unwrap()
            .remove(0)
    };
    let terminal = desk.open();
    wait(&terminal, "タスクが出る", |s| s.contains("k3v8x1"));
    press_and_wait(&terminal, &["\r"], "詳細が開く", |s| {
        s.contains("未着手")
    });
    press_and_wait(&terminal, &["p"], "優先度が高になる", |s| {
        s.contains("高")
    });
    wait(&terminal, "優先度が保存される", |_| {
        task(&desk.db()).priority == 1
    });
    type_and_enter(&terminal, &["d", "2099-12-01"]);
    wait(&terminal, "期限が詳細に出る", |s| {
        s.contains("2099/12/1")
    });
    wait(&terminal, "期限が保存される", |_| {
        task(&desk.db()).due.as_deref() == Some("2099-12-01")
    });
    press_and_wait(
        &terminal,
        &["\x1b"],
        "詳細が閉じて一覧に期限が出る",
        |s| s.contains("Enter 詳細") && s.contains("2099/12/1"),
    );

    press_and_wait(
        &terminal,
        &["u"],
        "期限を取り消すと一覧から消える",
        |s| !s.contains("2099/12/1") && s.contains("k3v8x1"),
    );
    let after_first = task(&desk.db());
    assert_eq!(after_first.due, None);
    assert_eq!(after_first.priority, 1);

    press_and_wait(
        &terminal,
        &["u"],
        "優先度を取り消すと戻る",
        |s| s.contains("k3v8x1") && !s.contains("高"),
    );
    assert_eq!(task(&desk.db()).priority, 0);

    let before = task(&desk.db()).assignee_ids;
    press_and_wait(&terminal, &["w"], "担当の候補が出る", |s| {
        s.contains("n2f7d")
    });
    type_and_enter(&terminal, &["n2f7d"]);
    wait(&terminal, "担当が一覧に出る", |s| {
        s.contains("n2f7d") && s.contains("k3v8x1")
    });
    wait(&terminal, "担当が保存される", |_| {
        task(&desk.db()).assignee_ids.contains(&who.id)
    });
    press(&terminal, &["\x1b"]);
    press_and_wait(
        &terminal,
        &["u"],
        "担当を取り消すと外れる",
        |s| !s.contains("n2f7d"),
    );
    assert_eq!(task(&desk.db()).assignee_ids, before);
}

#[test]
fn a_task_detail_and_a_bot_chat_open_before_a_lock_are_there_after_the_unlock_and_the_chat_can_be_typed_in(
) {
    let mut on = locked_desk_with_the_app_open();
    let bot = on.store.ai_bots().unwrap().remove(0);
    chat_kept(
        &mut on.store,
        &bot.id,
        json!([{"k": "user", "t": "w5t2n6"}, {"k": "assistant", "t": "m9z4q"}]),
    );
    on.gate.keep_open(&mut on.store, seconds()).unwrap();
    let terminal = on.desk.open();
    wait(&terminal, "一覧が出る", task_shown);
    click(&terminal, place(&terminal, &bot.name));
    wait(&terminal, "bot の会話が出る", |s| {
        s.contains("Enter 送信") && s.contains("m9z4q")
    });
    press_and_wait(&terminal, &[PREFIX, "v"], "中身を選べる", |s| {
        s.contains("未所属") && s.contains("新しいターミナル")
    });
    press_and_wait(&terminal, &["\r"], "右にタスクが出る", |s| {
        task_shown(s) && s.contains("Space 完了")
    });
    press_and_wait(&terminal, &["\r"], "詳細が開く", |s| {
        s.contains("未着手")
    });

    press_and_wait(&terminal, &[PREFIX, "\x0c"], "ロックで閉じる", |s| {
        s.contains("おかえりなさい！") && !task_shown(s) && !s.contains("m9z4q")
    });
    let turned = on.gate.turned(&on.store, true, seconds()).unwrap();
    assert_eq!(turned, Some(false));
    on.gate.keep_open(&mut on.store, seconds()).unwrap();
    wait(
        &terminal,
        "解除で詳細と bot の会話が戻る",
        |s| {
            s.contains("未着手") && task_shown(s) && s.contains("m9z4q") && s.contains("メッセージ")
        },
    );
    press_and_wait(&terminal, &[PREFIX, "h"], "左の bot にいる", |s| {
        s.contains("メッセージ") && s.contains("m9z4q")
    });
    press_and_wait(&terminal, &["b8wd4k"], "入力の途中が出る", |s| {
        s.contains("b8wd4k")
    });
    press(&terminal, &["\x11"]);
    closes(&terminal);
}

fn chosen(terminal: &Terminal, text: &str) -> bool {
    find(terminal, text).is_some_and(|(x, y)| {
        let shot = terminal.snapshot();
        shot.cells[y * shot.cols + x].bg == 0x3b3121
    })
}

fn bot_on_service(store: &mut Store, url: &str) -> String {
    let bot = store.ai_bots().unwrap().remove(0);
    let custom = json!([{"n": 3, "name": "w5t2", "url": url, "api": "openai"}]);
    let own = json!({&bot.id: {"provider": "custom-3", "model": "k3v8x1", "effort": "default"}});
    for (key, value) in [("ai.custom", custom), ("ai.bot.ai", own)] {
        store.set_setting(key, Some(&value.to_string())).unwrap();
    }
    bot.name
}

fn refuse(stream: std::net::TcpStream) {
    let mut reader = BufReader::new(&stream);
    let mut length = 0;
    let mut line = String::new();
    while reader.read_line(&mut line).is_ok_and(|read| read > 2) {
        if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = value.trim().parse().unwrap_or(0);
        }
        line.clear();
    }
    let mut body = vec![0; length];
    let _ = reader.read_exact(&mut body);
    let answer = b"HTTP/1.1 400 Bad Request\r\ncontent-length: 0\r\nconnection: close\r\n\r\n";
    let _ = (&stream).write_all(answer);
}

#[test]
fn the_history_shows_every_title_and_marks_only_the_chosen_chat() {
    let desk = Desk::new();
    let mut store = Store::open(desk.db()).unwrap();
    let first = store.ai_bots().unwrap().remove(0);
    let long = store.create_ai_bot(&"v".repeat(200), "").unwrap();
    let titles = ["k3v8x1", "w5t2n6", "g6p1s4"];
    for (at, title) in titles.iter().enumerate() {
        let id = format!("c{at}");
        let chat = json!({"id": id, "bot": long.id, "items": [{"k": "user", "t": "m9z4q"}]});
        chats::save(&mut store, &id, &chat).unwrap();
        let row = chats::Row {
            id,
            title: (*title).into(),
            bot: Some(long.id.clone()),
            ..Default::default()
        };
        chats::touch(&mut store, row).unwrap();
    }
    let terminal = desk.open();
    wait(&terminal, "画面が出る", |s| s.contains(&first.name));
    click(&terminal, place(&terminal, &first.name));
    wait(&terminal, "bot が開く", bot_pane_shows);
    press_and_wait(&terminal, &["\x0f"], "題名が並ぶ", |s| {
        titles.iter().all(|title| s.contains(title))
    });
    wait(&terminal, "選んだ会話だけに色が付く", |_| {
        titles.iter().filter(|t| chosen(&terminal, t)).count() == 1
    });
}

#[test]
fn only_the_chosen_task_is_marked_in_the_list() {
    let desk = Desk::new();
    let titles = ["k3v8x1", "w5t2n6", "g6p1s4"];
    for title in titles {
        assert!(desk.run(&["add", title]));
    }
    let terminal = desk.open();
    wait(&terminal, "タスクが出る", |s| {
        titles.iter().all(|title| s.contains(title))
    });
    press(&terminal, &["\x1b[B"]);
    wait(&terminal, "選んだタスクだけに色が付く", |_| {
        titles.iter().filter(|t| chosen(&terminal, t)).count() == 1
    });
}

#[test]
fn the_command_that_enter_would_take_is_marked_after_a_slash() {
    let desk = Desk::new();
    let bot = Store::open(desk.db()).unwrap().ai_bots().unwrap().remove(0);
    let terminal = desk.open();
    wait(&terminal, "画面が出る", |s| s.contains(&bot.name));
    click(&terminal, place(&terminal, &bot.name));
    wait(&terminal, "bot が開く", bot_pane_shows);
    press(&terminal, &["/"]);
    wait(&terminal, "最初の候補に色が付く", |_| {
        chosen(&terminal, "/model")
    });
}

#[test]
fn a_waiting_message_is_cancelled_by_clicking_its_button() {
    let desk = Desk::new();
    let mut store = Store::open(desk.db()).unwrap();
    let service = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", service.local_addr().unwrap());
    let bot = bot_on_service(&mut store, &url);
    let terminal = desk.open();
    wait(&terminal, "画面が出る", |s| s.contains(&bot));
    click(&terminal, place(&terminal, &bot));
    wait(&terminal, "bot が開く", bot_pane_shows);
    type_and_enter(&terminal, &["m9z4q"]);
    let _answering = accepted(&service);
    type_and_enter(&terminal, &["h3vz8n"]);
    wait(&terminal, "送信待ちになる", |s| {
        s.contains("送信待ち")
    });
    click(&terminal, place(&terminal, "キャンセル"));
    wait(&terminal, "送信待ちが消える", |s| {
        !s.contains("送信待ち")
    });
}

#[test]
fn a_bot_whose_answer_failed_is_told_so_in_the_side_menu() {
    let desk = Desk::new();
    let mut store = Store::open(desk.db()).unwrap();
    let service = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", service.local_addr().unwrap());
    let bot = bot_on_service(&mut store, &url);
    std::thread::spawn(move || service.incoming().flatten().for_each(refuse));
    let terminal = desk.open();
    wait(&terminal, "画面が出る", |s| s.contains(&bot));
    click(&terminal, place(&terminal, &bot));
    wait(&terminal, "bot が開く", bot_pane_shows);
    type_and_enter(&terminal, &["m9z4q"]);
    wait(&terminal, "失敗が出る", |_| {
        find_in_sidebar(&terminal, "失敗").is_some()
    });
}

#[test]
fn an_opened_notice_does_not_repeat_its_title() {
    let desk = Desk::new();
    let mut store = Store::open(desk.db()).unwrap();
    let body = "名前はまだ無い。".repeat(20);
    store
        .add_fault_notice(&format!("吾輩は猫である。{body}"))
        .unwrap();
    let terminal = desk.open();
    wait(&terminal, "マウスを受け取る", |_| {
        terminal.mouse_mode()
    });
    click(&terminal, place(&terminal, "通知"));
    wait(&terminal, "通知が出る", |s| {
        s.contains("吾輩は猫である")
    });
    press_and_wait(&terminal, &["\r"], "本文が全部出る", |s| {
        s.matches("名前はまだ無い").count() >= 15
    });
    assert_eq!(screen(&terminal).matches("吾輩は猫である").count(), 1);
}

#[test]
fn the_automatic_update_is_turned_off_and_on_again_from_the_settings() {
    let desk = Desk::new();
    let store = Store::open(desk.db()).unwrap();
    let terminal = desk.open_sized(140, 200);
    wait(&terminal, "画面が出る", |s| s.contains("設定"));
    click(&terminal, place(&terminal, "設定"));
    click(&terminal, place(&terminal, "自動アップデート"));
    let saved = || store.setting("update.auto").unwrap();
    wait(&terminal, "オフになる", |_| {
        saved().as_deref() == Some("off")
    });
    press_and_wait(&terminal, &["\r"], "オンに戻る", |_| saved().is_none());
}

#[test]
fn removing_an_added_service_asks_once_more_before_it_is_pressed_again() {
    let desk = Desk::new();
    let mut store = Store::open(desk.db()).unwrap();
    bot_on_service(&mut store, "http://127.0.0.1:9/v1");
    let terminal = desk.open_sized(140, 200);
    wait(&terminal, "画面が出る", |s| s.contains("設定"));
    click(&terminal, place(&terminal, "設定"));
    let remove = place(&terminal, "サービスを削除");
    assert!(!screen(&terminal).contains("もう一度押すと削除"));
    click(&terminal, remove);
    wait(&terminal, "確認が出る", |s| {
        s.contains("もう一度押すと削除")
    });
}
