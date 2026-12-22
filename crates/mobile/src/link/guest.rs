use super::channel::{self, Kind, Receiver, Sender};
use super::{Code, Key, Keys, APPROVAL, PING, SILENCE};
use anyhow::{bail, ensure, Context, Result};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::net::{IpAddr, Shutdown, SocketAddr, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

const REACH: Duration = Duration::from_secs(6);
const UNREACHED: &str =
    "PC に届きません。PC の電源とスリープ、PC とスマホの Tailscale を確認してください";
const CUT: &str = "PC との接続が切れました";

fn reach(addresses: &[IpAddr], port: u16) -> Result<TcpStream> {
    let (tx, rx) = mpsc::channel();
    for address in addresses {
        let (tx, at) = (tx.clone(), SocketAddr::new(*address, port));
        thread::spawn(move || {
            let _ = tx.send(TcpStream::connect_timeout(&at, REACH).ok());
        });
    }
    drop(tx);
    rx.iter().flatten().next().context(UNREACHED)
}

pub struct Join {
    pub digits: String,
    pub code: Code,
    receiver: Receiver,
    sender: Sender,
}

pub struct Joined {
    pub device: String,
    pub name: String,
}

pub fn join(code: Code, keys: &Keys, name: &str) -> Result<Join> {
    let stream = reach(&code.addresses, code.port)?;
    let mut shaken = channel::begin(stream, Kind::Join, keys, &code.host, Some(&code.once))?;
    ensure!(shaken.remote == code.host, "PC を確認できません");
    shaken
        .sender
        .send(json!({"name": name}).to_string().as_bytes())?;
    Ok(Join {
        digits: shaken.digits,
        code,
        receiver: shaken.receiver,
        sender: shaken.sender,
    })
}

impl Join {
    pub fn socket(&self) -> Result<TcpStream> {
        self.receiver.socket()
    }

    pub fn wait(mut self) -> Result<Joined> {
        self.receiver.patience(APPROVAL + REACH)?;
        let said = self.receiver.receive();
        self.sender.close();
        let said: Value = serde_json::from_slice(&said.context("登録を中止しました")?)?;
        let Some(device) = said["device"].as_str() else {
            bail!("PC で許可されませんでした")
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
        heard: impl Fn(Said) + Send + 'static,
    ) -> Result<Self> {
        let stream = reach(addresses, port)?;
        let shaken = channel::begin(stream, Kind::Open, keys, host, None)?;
        ensure!(shaken.remote == *host, "PC を確認できません");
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
        locked(&self.waits).as_mut().context(CUT)?.insert(id, tx);
        self.out.send(ask.to_string().into_bytes()).ok();
        Ok(rx)
    }

    pub fn ask(&self, ask: Value, wait: Duration) -> Result<Value> {
        match self.send(ask)?.recv_timeout(wait) {
            Ok(Ok(value)) => Ok(value),
            Ok(Err(error)) => bail!(error),
            Err(RecvTimeoutError::Timeout) => bail!("PC の返事がありません"),
            Err(RecvTimeoutError::Disconnected) => bail!(CUT),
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
