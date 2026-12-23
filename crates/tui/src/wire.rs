use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::{cursor, event, execute, style, terminal};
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
    Input(event::Event),
}

#[derive(Serialize, Deserialize)]
struct Door {
    port: u16,
    token: String,
}

fn door_path(db: &Path) -> PathBuf {
    db.with_extension("tui.json")
}

pub fn listen(db: &Path) -> Result<(TcpListener, String), String> {
    let text = |e: std::io::Error| e.to_string();
    let listener = TcpListener::bind("127.0.0.1:0").map_err(text)?;
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
    let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let door = Door {
        port: listener.local_addr().map_err(text)?.port(),
        token: token.clone(),
    };
    let path = door_path(db);
    let _ = std::fs::remove_file(&path);
    let mut open = std::fs::OpenOptions::new();
    open.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
    let mut file = open.open(&path).map_err(text)?;
    serde_json::to_writer(&mut file, &door).map_err(|e| e.to_string())?;
    Ok((listener, token))
}

pub fn send(stream: &mut impl Write, sent: &Sent) -> std::io::Result<()> {
    let mut line = serde_json::to_vec(sent)?;
    line.push(b'\n');
    stream.write_all(&line)
}

pub fn read(stream: TcpStream) -> impl Iterator<Item = Sent> {
    BufReader::new(stream)
        .lines()
        .map_while(Result::ok)
        .map_while(|line| serde_json::from_str(&line).ok())
}

fn connect(db: &Path) -> Option<(TcpStream, String)> {
    let door: Door = serde_json::from_slice(&std::fs::read(door_path(db)).ok()?).ok()?;
    let stream = TcpStream::connect(("127.0.0.1", door.port)).ok()?;
    stream.set_nodelay(true).ok()?;
    Some((stream, door.token))
}

fn serving_exe() -> std::io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    if !cfg!(windows) || !exe.components().any(|c| c.as_os_str() == "target") {
        return Ok(exe);
    }
    let copy = exe.with_file_name("malakt-serve.exe");
    match std::fs::copy(&exe, &copy) {
        Err(error) if !copy.exists() => Err(error),
        _ => Ok(copy),
    }
}

fn start(db: &Path) -> Result<(TcpStream, String), String> {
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
    Err(format!("本体を起動できませんでした。{}", log.trim()))
}

pub fn stop(db: &Path) -> Result<(), String> {
    let (mut stream, token) = connect(db).ok_or("本体は動いていません")?;
    send(&mut stream, &Sent::Stop { token }).map_err(|e| e.to_string())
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
    let (mut stream, token) = match connect(db) {
        Some(found) => found,
        None => start(db)?,
    };
    let (cols, rows) = terminal::size().map_err(text)?;
    let screen = Screen::enter().map_err(text)?;
    send(
        &mut stream,
        &Sent::Hello {
            token,
            cols,
            rows,
            tall: cell_tall(),
        },
    )
    .map_err(text)?;
    let mut shown = stream.try_clone().map_err(text)?;
    let ended = std::thread::spawn(move || {
        let mut out = std::io::stdout();
        let mut bytes = [0u8; 65536];
        while let Ok(n @ 1..) = shown.read(&mut bytes) {
            if out
                .write_all(&bytes[..n])
                .and_then(|()| out.flush())
                .is_err()
            {
                break;
            }
        }
    });
    while !ended.is_finished() {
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
                .try_for_each(|input| send(&mut stream, &Sent::Input(input)));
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
    fn lines_that_arrive_at_once_as_keys_are_one_paste() {
        assert_eq!(
            pasted(keys("吾輩は\n猫である")),
            [Event::Paste("吾輩は\n猫である".into())]
        );
        let typed: Vec<Event> = keys("猫").into_iter().take(1).collect();
        assert_eq!(pasted(keys("猫")), typed);
    }
}
