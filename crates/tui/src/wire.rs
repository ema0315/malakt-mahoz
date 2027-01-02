use base64::{engine::general_purpose::STANDARD, Engine};
use malakt_words::say;
use std::fs::{File, TryLockError};
use std::io::{IsTerminal, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::{cursor, event, execute, style, terminal};
use malakt_core::door::{self, Door};
use malakt_core::home;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
pub enum Sent {
    Hello {
        token: String,
        cols: u16,
        rows: u16,
        tall: f32,
    },
    Stop {
        token: String,
    },
    Busy {
        token: String,
    },
    Input(event::Event),
    Unlocked,
    Refused(Refusal),
}

#[derive(Serialize, Deserialize, Clone, PartialEq)]
pub enum Refusal {
    NoPasskey,
    Other(String),
}

const PROTOCOL: u32 = 2;
const ANSWER_WAIT: Duration = Duration::from_secs(3);
const DRAW: u8 = 0;
const VERIFY: u8 = 1;

pub enum Shown {
    Draw(Vec<u8>),
    Verify(String),
}

pub struct Frames(pub TcpStream);

impl Write for Frames {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        frame(&mut self.0, DRAW, bytes)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

fn frame(stream: &mut TcpStream, kind: u8, bytes: &[u8]) -> std::io::Result<()> {
    let mut out = vec![kind];
    out.extend((bytes.len() as u32).to_le_bytes());
    out.extend(bytes);
    stream.write_all(&out)
}

pub fn ask_verify(stream: &mut TcpStream, action: &str) -> std::io::Result<()> {
    frame(stream, VERIFY, action.as_bytes())
}

pub fn copy(stream: &mut TcpStream, text: &str) -> std::io::Result<()> {
    frame(stream, DRAW, clipboard(text).as_bytes())
}

fn clipboard(text: &str) -> String {
    format!("\x1b]52;c;{}\x07", STANDARD.encode(text))
}

pub fn next_shown(stream: &mut impl Read) -> std::io::Result<Shown> {
    let mut head = [0u8; 5];
    stream.read_exact(&mut head)?;
    let mut bytes = vec![0; u32::from_le_bytes([head[1], head[2], head[3], head[4]]) as usize];
    stream.read_exact(&mut bytes)?;
    Ok(match head[0] {
        VERIFY => Shown::Verify(String::from_utf8_lossy(&bytes).into_owned()),
        _ => Shown::Draw(bytes),
    })
}

fn verify(action: String) -> Sent {
    let request = malakt_passkey::Request {
        app: "Malakt Mahoz".into(),
        action,
        window: malakt_passkey::front_window(),
    };
    match malakt_passkey::verify(&request) {
        Ok(()) => Sent::Unlocked,
        Err(malakt_passkey::Failure::Unavailable) => Sent::Refused(Refusal::NoPasskey),
        Err(error) => Sent::Refused(Refusal::Other(error.to_string())),
    }
}

fn door_path(db: &Path) -> PathBuf {
    db.with_extension("tui.json")
}

pub fn sole(db: &Path) -> Result<Option<File>, String> {
    let text = |e: std::io::Error| e.to_string();
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(db.with_extension("tui.lock"))
        .map_err(text)?;
    for _ in 0..100 {
        match file.try_lock() {
            Ok(()) => return Ok(Some(file)),
            Err(TryLockError::WouldBlock) if connect(db).is_none() => {}
            Err(TryLockError::WouldBlock) => break,
            Err(TryLockError::Error(error)) => return Err(text(error)),
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(None)
}

pub fn listen(db: &Path) -> Result<(TcpListener, String), String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
    let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let listener = door::open_built(&door_path(db), &token, PROTOCOL, &this_build())
        .map_err(|e| e.to_string())?;
    Ok((listener, token))
}

fn told_version(here: &str, behind: Option<&str>) -> String {
    match behind.map(|build| build.split('+').next().unwrap_or_default()) {
        Some("") => say!("malakt {here}、バックグラウンドは古いバージョン", here),
        Some(there) if there != here => {
            say!("malakt {here}、バックグラウンドは {there}", here, there)
        }
        _ => format!("malakt {here}"),
    }
}

pub fn version(db: &Path) -> String {
    let behind = connect(db).map(|(_, door)| door.build);
    told_version(env!("CARGO_PKG_VERSION"), behind.as_deref())
}

fn connect(db: &Path) -> Option<(TcpStream, Door)> {
    door::knock(&door_path(db))
}

fn serving_exe() -> std::io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    if !cfg!(windows) || !built_here(&exe) {
        return Ok(exe);
    }
    replaced_whole(&exe, exe.with_file_name("malakt-serve.exe"))
}

fn built_here(exe: &Path) -> bool {
    exe.components().any(|c| c.as_os_str() == "target")
}

fn build(path: &Path) -> std::io::Result<(u64, SystemTime)> {
    let file = std::fs::metadata(path)?;
    Ok((file.len(), file.modified()?))
}

fn build_of(exe: &Path) -> String {
    let version = env!("CARGO_PKG_VERSION");
    match built_here(exe).then(|| build(exe)) {
        Some(Ok((len, at))) => {
            let at = at.duration_since(UNIX_EPOCH).unwrap_or_default();
            format!("{version}+{len}.{}", at.as_nanos())
        }
        _ => version.into(),
    }
}

fn this_build() -> String {
    build_of(&std::env::current_exe().unwrap_or_default())
}

fn same_as_this(door: &Door) -> bool {
    door.protocol == PROTOCOL && door.build == this_build()
}

fn same_build(exe: &Path, copy: &Path) -> bool {
    matches!((build(exe), build(copy)), (Ok(exe), Ok(copy)) if exe == copy)
}

fn copied(exe: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::copy(exe, to)?;
    let built = std::fs::metadata(exe)?.modified()?;
    File::options().write(true).open(to)?.set_modified(built)
}

pub fn replaced_whole(exe: &Path, copy: PathBuf) -> std::io::Result<PathBuf> {
    if same_build(exe, &copy) {
        return Ok(copy);
    }
    let fresh = copy.with_extension(format!("{}.exe", std::process::id()));
    let placed = copied(exe, &fresh).and_then(|()| std::fs::rename(&fresh, &copy));
    if let Err(error) = placed {
        let _ = std::fs::remove_file(&fresh);
        if !copy.exists() {
            return Err(error);
        }
    }
    Ok(copy)
}

fn start(db: &Path) -> Result<(TcpStream, Door), String> {
    let db = &std::path::absolute(db).map_err(|e| e.to_string())?;
    let mut command = Command::new(serving_exe().map_err(|e| e.to_string())?);
    if let Some(dir) = db.parent() {
        command.current_dir(dir);
    }
    let log = std::fs::File::create(db.with_extension("tui.log")).map_err(|e| e.to_string())?;
    command
        .arg("serve")
        .env(home::ENV_DB, db)
        .env("TERM", "xterm-256color")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(log);
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0200);
    command.spawn().map_err(|e| e.to_string())?;
    for _ in 0..100 {
        std::thread::sleep(Duration::from_millis(50));
        if let Some(found) = connect(db) {
            return Ok(found);
        }
    }
    let log = std::fs::read_to_string(db.with_extension("tui.log")).unwrap_or_default();
    Err(say!(
        "ターミナル版を起動できませんでした。{log}",
        log = log.trim()
    ))
}

pub fn stop(db: &Path) -> Result<(), String> {
    let (mut stream, Door { token, .. }) =
        connect(db).ok_or(say!("ターミナル版は起動していません"))?;
    door::say(&mut stream, &Sent::Stop { token }).map_err(|e| e.to_string())
}

pub fn quiet(db: &Path) -> bool {
    let Some((mut stream, Door { token, .. })) = connect(db) else {
        return true;
    };
    let asked = stream
        .set_read_timeout(Some(ANSWER_WAIT))
        .and_then(|()| door::say(&mut stream, &Sent::Busy { token }));
    asked.is_ok() && door::hear::<bool>(stream).next() == Some(false)
}

pub fn end(db: &Path) -> Result<(), String> {
    if connect(db).is_none() {
        return Ok(());
    }
    stop(db)?;
    for _ in 0..100 {
        if connect(db).is_none() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err(say!("バックグラウンドのプロセスを終了できませんでした").into())
}

pub fn agreed(question: &str) -> Result<bool, String> {
    if !std::io::stdin().is_terminal() {
        return Err(say!("バックグラウンドでシェルか bot が動いています。malakt stop で終了してから、もう一度実行してください").into());
    }
    let text = |e: std::io::Error| e.to_string();
    print!("{question} [y/N] ");
    std::io::stdout().flush().map_err(text)?;
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer).map_err(text)?;
    Ok(matches!(
        answer.trim().to_ascii_lowercase().as_str(),
        "y" | "yes"
    ))
}

fn cell_tall() -> f32 {
    match terminal::window_size() {
        Ok(size) if size.width > 0 && size.height > 0 && size.columns > 0 && size.rows > 0 => {
            (f32::from(size.height) / f32::from(size.rows))
                / (f32::from(size.width) / f32::from(size.columns))
        }
        _ => 2.,
    }
}

const MOUSE_ON: &str = "\x1b[?1003l\x1b[?1015l\x1b[?1000h\x1b[?1002h\x1b[?1006h";
const MOUSE_OFF: &str = "\x1b[?1006l\x1b[?1002l\x1b[?1000l";

struct Screen;

impl Screen {
    fn enter() -> std::io::Result<Self> {
        terminal::enable_raw_mode()?;
        execute!(
            std::io::stdout(),
            terminal::EnterAlternateScreen,
            event::EnableMouseCapture,
            event::EnableBracketedPaste,
            style::Print(MOUSE_ON)
        )?;
        Ok(Self)
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        let _ = execute!(
            std::io::stdout(),
            style::Print(MOUSE_OFF),
            event::DisableBracketedPaste,
            event::DisableMouseCapture,
            terminal::LeaveAlternateScreen,
            cursor::Show
        );
        let _ = terminal::disable_raw_mode();
    }
}

fn typed(event: &Event) -> Option<char> {
    let Event::Key(key) = event else {
        return None;
    };
    let plain = !key
        .modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
    match key.code {
        KeyCode::Char(c) if plain => Some(c),
        KeyCode::Enter if plain => Some('\n'),
        KeyCode::Char('j') if key.modifiers == KeyModifiers::CONTROL => Some('\n'),
        KeyCode::Tab => Some('\t'),
        _ => None,
    }
}

fn pasted(inputs: Vec<Event>) -> Vec<Event> {
    let inputs: Vec<Event> = inputs
        .into_iter()
        .filter(|i| !matches!(i, Event::Key(key) if key.kind == KeyEventKind::Release))
        .collect();
    let mut out = Vec::new();
    for run in inputs.chunk_by(|a, b| typed(a).is_some() && typed(b).is_some()) {
        let text: String = run.iter().filter_map(typed).collect();
        if text.chars().count() > 2 && text.contains('\n') {
            out.push(Event::Paste(text));
        } else {
            out.extend(run.iter().cloned());
        }
    }
    out
}

pub fn attach(db: &Path) -> Result<(), String> {
    let text = |e: std::io::Error| e.to_string();
    let found = connect(db);
    let (mut stream, door) = match found {
        Some(found) if same_as_this(&found.1) => found,
        Some(old) => {
            drop(old);
            if !quiet(db) && !agreed(say!("前のバージョンのシェルと bot がバックグラウンドで動いています。終了して新しいバージョンを開きますか？"))? {
                return Ok(());
            }
            end(db)?;
            start(db)?
        }
        None => start(db)?,
    };
    let (cols, rows) = terminal::size().map_err(text)?;
    let screen = Screen::enter().map_err(text)?;
    door::say(
        &mut stream,
        &Sent::Hello {
            token: door.token,
            cols,
            rows,
            tall: cell_tall(),
        },
    )
    .map_err(text)?;
    let mut shown = stream.try_clone().map_err(text)?;
    let (verified, answers) = std::sync::mpsc::channel();
    let ended = std::thread::spawn(move || {
        let mut out = std::io::stdout();
        while let Ok(shown) = next_shown(&mut shown) {
            match shown {
                Shown::Verify(action) => {
                    let verified = verified.clone();
                    std::thread::spawn(move || verified.send(verify(action)));
                }
                Shown::Draw(bytes) => {
                    if out.write_all(&bytes).and_then(|()| out.flush()).is_err() {
                        break;
                    }
                }
            }
        }
    });
    while !ended.is_finished() {
        if let Ok(answer) = answers.try_recv() {
            if door::say(&mut stream, &answer).is_err() {
                break;
            }
        }
        if event::poll(Duration::from_millis(100)).map_err(text)? {
            let mut inputs = vec![event::read().map_err(text)?];
            while cfg!(windows) && event::poll(Duration::from_millis(2)).map_err(text)? {
                inputs.push(event::read().map_err(text)?);
            }
            let inputs = if cfg!(windows) {
                pasted(inputs)
            } else {
                inputs
            };
            let sent = inputs
                .into_iter()
                .try_for_each(|input| door::say(&mut stream, &Sent::Input(input)));
            if sent.is_err() {
                break;
            }
        }
    }
    drop(screen);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyEvent;

    #[test]
    fn a_copied_text_is_handed_to_the_terminal_as_osc_52() {
        assert_eq!(clipboard("q7xk2mvp"), "\x1b]52;c;cTd4azJtdnA=\x07");
    }

    fn keys(text: &str) -> Vec<Event> {
        let key = |c, kind| {
            let code = match c {
                '\n' => KeyCode::Enter,
                c => KeyCode::Char(c),
            };
            Event::Key(KeyEvent::new_with_kind(code, KeyModifiers::NONE, kind))
        };
        text.chars()
            .flat_map(|c| [key(c, KeyEventKind::Press), key(c, KeyEventKind::Release)])
            .collect()
    }

    #[test]
    fn one_background_serves_a_database() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("q7xk2mvp.db");
        let first = sole(&db).unwrap();
        assert!(first.is_some());
        let _door = listen(&db).unwrap();
        assert!(sole(&db).unwrap().is_none());
        drop(first);
        assert!(sole(&db).unwrap().is_some());
    }

    #[test]
    fn what_ends_a_background_is_said_the_same_way_by_every_version() {
        let token = || "q7xk2mvp".to_owned();
        assert_eq!(
            serde_json::to_string(&Sent::Stop { token: token() }).unwrap(),
            r#"{"Stop":{"token":"q7xk2mvp"}}"#
        );
        assert_eq!(
            serde_json::to_string(&Sent::Busy { token: token() }).unwrap(),
            r#"{"Busy":{"token":"q7xk2mvp"}}"#
        );
    }

    #[test]
    fn only_a_background_of_this_build_is_joined() {
        let door = |protocol, build: &str| Door {
            port: 1,
            token: "q7xk2mvp".into(),
            protocol,
            build: build.into(),
        };
        assert!(same_as_this(&door(PROTOCOL, &this_build())));
        assert!(!same_as_this(&door(PROTOCOL + 1, &this_build())));
        assert!(!same_as_this(&door(PROTOCOL, "")));
        assert!(!same_as_this(&door(PROTOCOL, "q7xk2mvp")));
    }

    #[test]
    fn a_background_is_named_only_when_its_version_differs() {
        for behind in [None, Some("1.0.q7"), Some("1.0.q7+8.9")] {
            assert_eq!(told_version("1.0.q7", behind), "malakt 1.0.q7");
        }
        assert_eq!(
            told_version("1.0.q7", Some("1.0.k3")),
            "malakt 1.0.q7、バックグラウンドは 1.0.k3"
        );
        assert_eq!(
            told_version("1.0.q7", Some("")),
            "malakt 1.0.q7、バックグラウンドは古いバージョン"
        );
    }

    #[test]
    fn a_build_from_source_is_told_apart_by_its_file() {
        let dir = tempfile::tempdir().unwrap();
        let version = env!("CARGO_PKG_VERSION");
        for (folder, same) in [("k3vd", true), ("target", false)] {
            let exe = dir.path().join(folder).join("w8pz");
            std::fs::create_dir(exe.parent().unwrap()).unwrap();
            std::fs::write(&exe, "q7xk2mvp").unwrap();
            let first = build_of(&exe);
            std::fs::write(&exe, "zr8w3n").unwrap();
            assert_eq!(build_of(&exe) == first, same);
            assert_eq!(first == version, same);
        }
    }

    #[test]
    fn lines_that_arrive_at_once_as_keys_are_one_paste() {
        assert_eq!(
            pasted(keys("吾輩は\n猫である")),
            [Event::Paste("吾輩は\n猫である".into())]
        );
        let typed: Vec<Event> = keys("猫").into_iter().take(1).collect();
        assert_eq!(pasted(keys("猫")), typed);
    }

    #[test]
    fn a_letter_and_enter_that_arrive_at_once_stay_keys() {
        let presses: Vec<Event> = keys("猫\n").into_iter().step_by(2).collect();
        assert_eq!(pasted(keys("猫\n")), presses);
    }

    #[test]
    fn the_background_runs_a_file_of_the_same_kind_as_the_screen() {
        let here = std::env::current_exe().unwrap();
        assert_eq!(serving_exe().unwrap().extension(), here.extension());
    }

    #[test]
    fn the_copy_made_before_is_used_while_it_cannot_be_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let copy = dir.path().join("q7xk2mvp");
        std::fs::write(&copy, "k3vn8rtc").unwrap();
        let exe = dir.path().join("t4hz9w");
        assert_eq!(replaced_whole(&exe, copy.clone()).unwrap(), copy);
    }
}
