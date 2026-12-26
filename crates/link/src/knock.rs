use super::channel::{self, Kind, Shaken};
use super::guest::reach;
use super::{Code, Keys, APPROVAL};
use anyhow::{Context, Result};
use malakt_words::say;
use serde_json::{json, Value};
use std::io::ErrorKind;
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

pub const PORT: u16 = 47_809;
const REACH: Duration = Duration::from_secs(5);
const STEP: Duration = Duration::from_millis(100);
const HEAR: Duration = Duration::from_secs(20);
const LEFT: Duration = Duration::from_secs(30);

fn left(socket: &TcpStream) -> bool {
    match socket.peek(&mut [0]) {
        Ok(read) => read == 0,
        Err(e) => e.kind() != ErrorKind::WouldBlock,
    }
}

pub fn knock(addresses: &[IpAddr], code: &Code, gone: &AtomicBool) -> Result<Option<bool>> {
    let stream = reach(addresses, PORT, REACH)
        .recv()
        .ok()
        .context(say!("相手の端末で「デバイス間同期」を開いてください"))?;
    let mut shaken = channel::begin(stream, Kind::Knock, &Keys::generate()?, &[0; 32], None)?;
    let asked = json!({"code": code.text()});
    shaken.sender.send(asked.to_string().as_bytes())?;
    let socket = shaken.receiver.socket()?;
    let until = Instant::now() + APPROVAL;
    socket.set_nonblocking(true)?;
    while !left(&socket) && !gone.load(Ordering::SeqCst) && Instant::now() < until {
        if socket.peek(&mut [0]).is_ok_and(|read| read > 0) {
            socket.set_nonblocking(false)?;
            let said: Value = serde_json::from_slice(&shaken.receiver.receive_soon()?)?;
            return Ok(said["yes"].as_bool());
        }
        thread::sleep(STEP);
    }
    shaken.sender.close();
    Ok(None)
}

struct Knock {
    code: Code,
    shaken: Shaken,
    socket: TcpStream,
}

struct Heard {
    knock: Option<Knock>,
    polled: Instant,
}

struct Shared {
    heard: Mutex<Heard>,
    news: Condvar,
    stopped: AtomicBool,
}

pub struct Ear(Arc<Shared>);

fn held<T>(it: &Mutex<T>) -> MutexGuard<'_, T> {
    it.lock().unwrap_or_else(|e| e.into_inner())
}

fn hear(shared: &Shared, stream: TcpStream, keys: &Keys) -> Result<()> {
    let mut shaken = channel::accept_knock(stream, keys)?;
    let asked: Value = serde_json::from_slice(&shaken.receiver.receive_soon()?)?;
    let code = Code::parse(asked["code"].as_str().unwrap_or_default())?;
    anyhow::ensure!(code
        .addresses
        .iter()
        .all(|ip| super::tailnet(*ip) || ip.is_loopback()));
    let socket = shaken.receiver.socket()?;
    let mut heard = held(&shared.heard);
    if heard.knock.is_none() {
        socket.set_nonblocking(true)?;
        heard.knock = Some(Knock {
            code,
            shaken,
            socket,
        });
        shared.news.notify_all();
    }
    Ok(())
}

fn open(at: SocketAddr) -> Option<TcpListener> {
    (0..5).find_map(|_| match TcpListener::bind(at) {
        Ok(door) => Some(door),
        Err(_) => {
            thread::sleep(STEP);
            None
        }
    })
}

impl Ear {
    pub fn start(addresses: &[IpAddr]) -> Result<Self> {
        let keys = Keys::generate()?;
        let doors: Vec<TcpListener> = addresses
            .iter()
            .filter_map(|ip| {
                let door = open(SocketAddr::new(*ip, PORT))?;
                door.set_nonblocking(true).ok()?;
                Some(door)
            })
            .collect();
        let shared = Arc::new(Shared {
            heard: Mutex::new(Heard {
                knock: None,
                polled: Instant::now(),
            }),
            news: Condvar::new(),
            stopped: AtomicBool::new(doors.is_empty()),
        });
        let ear = Self(shared.clone());
        thread::spawn(move || {
            while !shared.stopped.load(Ordering::SeqCst) {
                for door in &doors {
                    if let Ok((stream, _)) = door.accept() {
                        let _ = hear(&shared, stream, &keys);
                    }
                }
                let mut heard = held(&shared.heard);
                if heard.knock.as_ref().is_some_and(|it| left(&it.socket)) {
                    heard.knock = None;
                    shared.news.notify_all();
                }
                if heard.polled.elapsed() > LEFT {
                    shared.stopped.store(true, Ordering::SeqCst);
                }
                drop(heard);
                thread::sleep(STEP);
            }
        });
        Ok(ear)
    }

    pub fn stop(&self) {
        self.0.stopped.store(true, Ordering::SeqCst);
        self.0.news.notify_all();
    }

    pub fn listens(&self) -> bool {
        !self.0.stopped.load(Ordering::SeqCst)
    }

    pub fn wait(&self, shown: &str) -> Option<Code> {
        let until = Instant::now() + HEAR;
        let mut heard = held(&self.0.heard);
        loop {
            heard.polled = Instant::now();
            let code = heard.knock.as_ref().map(|it| it.code.clone());
            let changed = code.as_ref().map(Code::text).unwrap_or_default() != shown;
            let left = until.saturating_duration_since(Instant::now());
            if changed || left.is_zero() || !self.listens() {
                return code;
            }
            heard = self
                .0
                .news
                .wait_timeout(heard, left.min(Duration::from_secs(1)))
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }

    pub fn answer(&self, yes: bool) -> Result<()> {
        let knock = held(&self.0.heard).knock.take();
        let mut knock = knock.context(say!("登録を中止しました"))?;
        knock.socket.set_nonblocking(false)?;
        let said = json!({"yes": yes}).to_string();
        knock.shaken.sender.send(said.as_bytes())?;
        thread::spawn(move || channel::drain(&knock.socket));
        Ok(())
    }
}

impl Drop for Ear {
    fn drop(&mut self) {
        self.stop();
    }
}
