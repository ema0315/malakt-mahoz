use malakt_words::say;
use std::hash::{BuildHasher, Hasher};
use std::io::{BufRead, BufReader, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::{own as is_own, Failure, Heard, Listener, Sink};

pub const ARG: &str = "--catch";
pub const WAIT: Duration = Duration::from_secs(30);
const STEP: Duration = Duration::from_millis(50);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Listen,
    Access,
}

impl Mode {
    pub fn word(self) -> &'static str {
        match self {
            Mode::Listen => "listen",
            Mode::Access => "access",
        }
    }

    pub fn parse(word: &str) -> Option<Mode> {
        [Mode::Listen, Mode::Access]
            .into_iter()
            .find(|mode| mode.word() == word)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Line {
    Hello { token: String },
    Done { result: Result<(), Failure> },
    Heard { heard: Heard },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    pub port: u16,
    pub token: String,
    pub mode: Mode,
}

impl Call {
    pub fn args(&self) -> Vec<String> {
        vec![
            ARG.to_owned(),
            self.port.to_string(),
            self.token.clone(),
            self.mode.word().to_owned(),
        ]
    }

    pub fn parse(args: &[String]) -> Option<Call> {
        match args {
            [arg, port, token, mode] if arg == ARG => Some(Call {
                port: port.parse().ok()?,
                token: token.clone(),
                mode: Mode::parse(mode)?,
            }),
            _ => None,
        }
    }
}

pub fn token() -> String {
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u32(std::process::id());
    hasher.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default(),
    );
    let first = hasher.finish();
    hasher.write_u64(first);
    format!("{first:016x}{:016x}", hasher.finish())
}

fn lost(error: impl std::fmt::Display) -> Failure {
    Failure::Os(say!("通知を読むプロセスとつながりません: {error}", error))
}

fn send(stream: &Mutex<TcpStream>, line: &Line) -> std::io::Result<()> {
    let mut text = serde_json::to_string(line)?;
    text.push('\n');
    let mut stream = stream.lock().unwrap_or_else(|e| e.into_inner());
    stream.write_all(text.as_bytes())?;
    stream.flush()
}

fn read(reader: &mut BufReader<TcpStream>) -> Result<Option<Line>, Failure> {
    let mut text = String::new();
    if reader.read_line(&mut text).map_err(lost)? == 0 {
        return Ok(None);
    }
    serde_json::from_str(&text).map(Some).map_err(lost)
}

fn accept(
    listener: &TcpListener,
    token: &str,
    deadline: Instant,
) -> Result<BufReader<TcpStream>, Failure> {
    loop {
        match listener.accept() {
            Ok((stream, _)) => {
                stream.set_nonblocking(false).map_err(lost)?;
                let left = deadline.saturating_duration_since(Instant::now()).max(STEP);
                stream.set_read_timeout(Some(left)).map_err(lost)?;
                let mut reader = BufReader::new(stream);
                if let Ok(Some(Line::Hello { token: given })) = read(&mut reader) {
                    if given == token {
                        return Ok(reader);
                    }
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(error) => return Err(lost(error)),
        }
        if Instant::now() >= deadline {
            return Err(Failure::Os(
                say!("通知を読むプロセスが起動しませんでした").to_owned(),
            ));
        }
        std::thread::sleep(STEP);
    }
}

fn open(
    mode: Mode,
    launch: impl FnOnce(&[String]) -> Result<(), Failure>,
    wait: Duration,
) -> Result<(BufReader<TcpStream>, Vec<Heard>), Failure> {
    let deadline = Instant::now() + wait;
    let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(lost)?;
    listener.set_nonblocking(true).map_err(lost)?;
    let call = Call {
        port: listener.local_addr().map_err(lost)?.port(),
        token: token(),
        mode,
    };
    launch(&call.args())?;
    let mut reader = accept(&listener, &call.token, deadline)?;
    if mode == Mode::Access {
        reader.get_ref().set_read_timeout(None).map_err(lost)?;
    }
    let mut early = Vec::new();
    loop {
        match read(&mut reader)? {
            Some(Line::Done { result }) => {
                result?;
                break;
            }
            Some(Line::Heard { heard }) => early.push(heard),
            Some(Line::Hello { .. }) => {}
            None => {
                return Err(Failure::Os(
                    say!("通知を読むプロセスが途中で終わりました").to_owned(),
                ))
            }
        }
    }
    reader.get_ref().set_read_timeout(None).map_err(lost)?;
    Ok((reader, early))
}

pub fn listen_through(
    launch: impl FnOnce(&[String]) -> Result<(), Failure>,
    own: Vec<String>,
    sink: Sink,
    wait: Duration,
) -> Result<Listener, Failure> {
    let (mut reader, early) = open(Mode::Listen, launch, wait)?;
    let stream = reader.get_ref().try_clone().map_err(lost)?;
    let stopped = Arc::new(AtomicBool::new(false));
    let seen = stopped.clone();
    std::thread::Builder::new()
        .name("malakt-catch".into())
        .spawn(move || {
            for heard in early {
                if !is_own(&heard.app, &own) {
                    sink(Ok(heard));
                }
            }
            let ended = loop {
                match read(&mut reader) {
                    Ok(Some(Line::Heard { heard })) => {
                        if !is_own(&heard.app, &own) && !seen.load(Ordering::Acquire) {
                            sink(Ok(heard));
                        }
                    }
                    Ok(Some(_)) => {}
                    Ok(None) => {
                        break Failure::Os(say!("通知を読むプロセスが終わりました").to_owned())
                    }
                    Err(failure) => break failure,
                }
            };
            if !seen.load(Ordering::Acquire) {
                sink(Err(ended));
            }
        })
        .map_err(lost)?;
    Ok(Listener::new(move || {
        stopped.store(true, Ordering::Release);
        if let Err(error) = stream.shutdown(Shutdown::Both) {
            eprintln!("通知を読むプロセスを止められませんでした: {error}");
        }
    }))
}

pub fn access_through(
    launch: impl FnOnce(&[String]) -> Result<(), Failure>,
    wait: Duration,
) -> Result<(), Failure> {
    open(Mode::Access, launch, wait).map(drop)
}

pub fn serve(
    call: &Call,
    listen: impl FnOnce(Sink) -> Result<Listener, Failure>,
    access: impl FnOnce() -> Result<(), Failure>,
) -> std::io::Result<()> {
    let stream = TcpStream::connect(("127.0.0.1", call.port))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let stream = Arc::new(Mutex::new(stream));
    send(
        &stream,
        &Line::Hello {
            token: call.token.clone(),
        },
    )?;
    match call.mode {
        Mode::Access => send(&stream, &Line::Done { result: access() }),
        Mode::Listen => {
            let out = stream.clone();
            let sink: Sink = Box::new(move |heard| {
                if let Ok(heard) = heard {
                    if let Err(error) = send(&out, &Line::Heard { heard }) {
                        eprintln!("受け取った通知をアプリに渡せませんでした: {error}");
                    }
                }
            });
            let started = listen(sink);
            let result = started.as_ref().map(drop).map_err(Clone::clone);
            send(&stream, &Line::Done { result })?;
            if let Ok(_listener) = started {
                let mut rest = String::new();
                while reader.read_line(&mut rest)? > 0 {
                    rest.clear();
                }
            }
            Ok(())
        }
    }
}
