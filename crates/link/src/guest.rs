use super::channel::{self, Kind, Receiver, Sender, Shaken, UNKNOWN};
use super::{typed, Code, Key, Keys, APPROVAL, PING, SILENCE};
use anyhow::{bail, ensure, Context, Result};
use malakt_words::{mark, say, tell};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::net::{IpAddr, Shutdown, SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

const REACH: Duration = Duration::from_secs(6);
const UNREACHED: &str =
    mark!("PC に届きません。PC の電源とスリープ、PC とスマホのネットワークを確認してください");
const CUT: &str = mark!("PC との接続が切れました");

const GLANCE: Duration = Duration::from_millis(900);
const HEED: Duration = Duration::from_millis(50);
const AT_ONCE: usize = 64;

pub(super) fn reach(addresses: &[IpAddr], port: u16, wait: Duration) -> mpsc::Receiver<TcpStream> {
    let (tx, rx) = mpsc::channel();
    for address in addresses {
        let (tx, at) = (tx.clone(), SocketAddr::new(*address, port));
        thread::spawn(move || {
            if let Ok(stream) = TcpStream::connect_timeout(&at, wait) {
                let _ = tx.send(stream);
            }
        });
    }
    rx
}

fn open_one(streams: mpsc::Receiver<TcpStream>, keys: &Keys, host: &Key) -> Result<Shaken> {
    let mut last = anyhow::anyhow!(tell(UNREACHED));
    for stream in streams {
        match channel::begin(stream, Kind::Open, keys, host, None) {
            Ok(shaken) if shaken.remote == *host => return Ok(shaken),
            Ok(_) => {}
            Err(e) if e.to_string() == UNKNOWN => return Err(e),
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn look_around(
    near: &[IpAddr],
    port: u16,
    keys: &Keys,
    host: &Key,
    stopped: &AtomicBool,
) -> Result<Shaken> {
    for some in near.chunks(AT_ONCE) {
        if stopped.load(Ordering::SeqCst) {
            break;
        }
        match open_one(reach(some, port, GLANCE), keys, host) {
            Ok(shaken) => return Ok(shaken),
            Err(e) if e.to_string() == UNKNOWN => return Err(e),
            Err(_) => {}
        }
    }
    bail!(tell(UNREACHED))
}

fn look_around_until(
    near: &[IpAddr],
    port: u16,
    keys: &Keys,
    host: &Key,
    gives_up: impl Fn() -> bool,
) -> Result<Shaken> {
    let (tx, rx) = mpsc::channel();
    let (near, keys, host) = (near.to_vec(), keys.clone(), *host);
    let stopped = Arc::new(AtomicBool::new(false));
    let heeded = stopped.clone();
    thread::spawn(move || {
        let _ = tx.send(look_around(&near, port, &keys, &host, &heeded));
    });
    loop {
        match rx.recv_timeout(HEED) {
            Ok(found) => return found,
            Err(RecvTimeoutError::Timeout) if !gives_up() => {}
            Err(_) => {
                stopped.store(true, Ordering::SeqCst);
                bail!(tell(UNREACHED));
            }
        }
    }
}

const TYPED_TRIES: usize = 3;
const NOT_FOUND: &str = mark!(
    "このコードの PC が見つかりません。コードと、PC とスマホのネットワークを確認してください"
);

fn find_typed(
    near: &[IpAddr],
    port: u16,
    keys: &Keys,
    typed: &Key,
) -> Option<(Shaken, Vec<IpAddr>)> {
    near.chunks(AT_ONCE).find_map(|some| {
        reach(some, port, GLANCE).iter().find_map(|stream| {
            let at = stream.peer_addr().ok()?.ip();
            let shaken = channel::begin(stream, Kind::Typed, keys, &[0; 32], Some(typed));
            Some((shaken.ok()?, vec![at]))
        })
    })
}

pub fn join_typed(text: &str, near: &[IpAddr], keys: &Keys, name: &str) -> Result<Join> {
    let text = typed::read(text)?;
    let (port, once) = (typed::port(&text), typed::secret(&text));
    let found = (0..TYPED_TRIES).find_map(|_| find_typed(near, port, keys, &once));
    let (mut shaken, addresses) = found.context(tell(NOT_FOUND))?;
    let shown: Value = serde_json::from_slice(&shaken.receiver.receive_soon()?)?;
    let port = shown["port"]
        .as_u64()
        .and_then(|port| u16::try_from(port).ok());
    let code = Code {
        host: shaken.remote,
        once,
        port: port.context(say!(
            "PC と通信できませんでした。PC とスマホのアプリを更新してください"
        ))?,
        addresses,
        name: channel::named(&shown),
    };
    ask_in(code, shaken, name)
}

fn ask_in(code: Code, mut shaken: Shaken, name: &str) -> Result<Join> {
    shaken
        .sender
        .send(json!({"name": name, "lock": true}).to_string().as_bytes())?;
    Ok(Join {
        code,
        receiver: shaken.receiver,
        sender: shaken.sender,
    })
}

pub struct Join {
    pub code: Code,
    receiver: Receiver,
    sender: Sender,
}

pub struct Joined {
    pub device: String,
    pub name: String,
}

pub fn join(code: Code, keys: &Keys, name: &str) -> Result<Join> {
    let stream = reach(&code.addresses, code.port, REACH)
        .recv()
        .ok()
        .context(tell(UNREACHED))?;
    let shaken = channel::begin(stream, Kind::Join, keys, &code.host, Some(&code.once))?;
    ensure!(shaken.remote == code.host, say!("PC を確認できません"));
    ask_in(code, shaken, name)
}

impl Join {
    pub fn socket(&self) -> Result<TcpStream> {
        self.receiver.socket()
    }

    pub fn wait(mut self) -> Result<Joined> {
        self.receiver.patience(APPROVAL + REACH)?;
        let said = self.receiver.receive();
        self.sender.close();
        let said: Value = serde_json::from_slice(&said.context(say!("登録を中止しました"))?)?;
        let Some(device) = said["device"].as_str() else {
            let why = said["why"].as_str();
            bail!(tell(why.unwrap_or(mark!("PC で「いいえ」が選ばれました"))).to_owned())
        };
        Ok(Joined {
            device: device.to_owned(),
            name: channel::named(&said),
        })
    }
}

pub enum Said {
    Event(Value),
    Closed,
}

type Waits = Arc<Mutex<Option<HashMap<u64, mpsc::Sender<Result<Value, String>>>>>>;

pub struct Guest {
    out: mpsc::Sender<Vec<u8>>,
    waits: Waits,
    next: AtomicU64,
    socket: TcpStream,
}

fn locked<T>(it: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    it.lock().unwrap_or_else(|e| e.into_inner())
}

impl Guest {
    pub fn open(
        keys: &Keys,
        host: &Key,
        port: u16,
        addresses: &[IpAddr],
        near: &[IpAddr],
        gives_up: impl Fn() -> bool,
        heard: impl Fn(Said) + Send + 'static,
    ) -> Result<Self> {
        let shaken = match open_one(reach(addresses, port, REACH), keys, host) {
            Err(e) if e.to_string() != UNKNOWN && !near.is_empty() => {
                look_around_until(near, port, keys, host, gives_up)?
            }
            opened => opened?,
        };
        let (mut sender, mut receiver) = (shaken.sender, shaken.receiver);
        receiver.patience(SILENCE)?;
        let socket = receiver.socket()?;
        let (out, queued) = mpsc::channel::<Vec<u8>>();
        thread::spawn(move || {
            loop {
                let data = match queued.recv_timeout(PING) {
                    Ok(data) => data,
                    Err(RecvTimeoutError::Timeout) => b"{}".to_vec(),
                    Err(RecvTimeoutError::Disconnected) => break,
                };
                if sender.send(&data).is_err() {
                    break;
                }
            }
            sender.close();
        });
        let waits: Waits = Arc::new(Mutex::new(Some(HashMap::new())));
        let answers = waits.clone();
        thread::spawn(move || {
            while let Ok(data) = receiver.receive() {
                let Ok(mut said) = serde_json::from_slice::<Value>(&data) else {
                    break;
                };
                if let Some(id) = said["id"].as_u64() {
                    let wait = locked(&answers)
                        .as_mut()
                        .and_then(|waits| waits.remove(&id));
                    if let Some(wait) = wait {
                        let answer = match said["error"].as_str() {
                            Some(error) => Err(error.to_owned()),
                            None => Ok(said["ok"].take()),
                        };
                        let _ = wait.send(answer);
                    }
                } else if said["event"].is_string() {
                    heard(Said::Event(said));
                }
            }
            locked(&answers).take();
            if let Ok(socket) = receiver.socket() {
                let _ = socket.shutdown(Shutdown::Both);
            }
            heard(Said::Closed);
        });
        Ok(Self {
            out,
            waits,
            next: AtomicU64::new(1),
            socket,
        })
    }

    pub fn live(&self) -> bool {
        locked(&self.waits).is_some()
    }

    pub fn send(&self, mut ask: Value) -> Result<mpsc::Receiver<Result<Value, String>>> {
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        ask["id"] = json!(id);
        let (tx, rx) = mpsc::channel();
        locked(&self.waits)
            .as_mut()
            .context(tell(CUT))?
            .insert(id, tx);
        self.out.send(ask.to_string().into_bytes()).ok();
        Ok(rx)
    }

    pub fn ask(&self, ask: Value, wait: Duration) -> Result<Value> {
        match self.send(ask)?.recv_timeout(wait) {
            Ok(Ok(value)) => Ok(value),
            Ok(Err(error)) => bail!(error),
            Err(RecvTimeoutError::Timeout) => bail!(say!("PC の返事がありません")),
            Err(RecvTimeoutError::Disconnected) => bail!(tell(CUT)),
        }
    }

    pub fn close(&self) {
        let _ = self.socket.shutdown(Shutdown::Both);
    }
}

impl Drop for Guest {
    fn drop(&mut self) {
        self.close();
    }
}
