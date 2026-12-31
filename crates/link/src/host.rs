use super::channel::{self, Kind, Sender, Shaken};
use super::tailnet;
use super::{typed, Code, Key, Keys, APPROVAL, NEEDS_LOCK, PING, SILENCE};
use anyhow::{ensure, Context, Result};
use malakt_words::say;
use polling::{Event, Events, Poller};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

pub const OFFER: Duration = Duration::from_secs(300);
pub const PORTS: std::ops::RangeInclusive<u16> = 47_810..=47_909;
const SCAN: Duration = Duration::from_secs(10);
const WRONG: usize = 5;
const TYPED: usize = usize::MAX / 2;
const SHAKING: usize = 16;
const SHAKING_EACH: usize = 4;

pub struct Joining {
    pub once: Key,
    pub key: Key,
    pub name: String,
    pub answer: SyncSender<Option<String>>,
    pub gone: Arc<AtomicBool>,
}

pub trait Desk: Send + Sync + 'static {
    fn device(&self, key: &Key) -> Option<String>;
    fn joining(&self, joining: Joining);
    fn opened(&self, line: &Line);
    fn asked(&self, line: &Line, ask: Value);
    fn closed(&self, line: &Line);
    fn changed(&self);
}

enum Out {
    Say(Vec<u8>),
    Push(Vec<u8>, SyncSender<()>),
}

#[derive(Clone)]
pub struct Line {
    pub id: u64,
    pub device: String,
    pub from: Option<IpAddr>,
    out: mpsc::Sender<Out>,
    hang_up: Arc<dyn Fn() + Send + Sync>,
}

impl Line {
    pub fn here(
        name: &str,
        mut send: impl FnMut(&[u8]) -> bool + Send + 'static,
        hang_up: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1 << 48);
        let (out, queued) = mpsc::channel();
        thread::spawn(move || {
            for out in queued {
                let (data, sent) = match out {
                    Out::Say(data) => (data, None),
                    Out::Push(data, sent) => (data, Some(sent)),
                };
                if !send(&data) {
                    break;
                }
                if let Some(sent) = sent {
                    let _ = sent.send(());
                }
            }
        });
        Self {
            id: NEXT.fetch_add(1, Ordering::SeqCst),
            device: format!("here:{name}"),
            from: None,
            out,
            hang_up: Arc::new(hang_up),
        }
    }

    pub fn say(&self, value: &Value) {
        let _ = self.out.send(Out::Say(value.to_string().into_bytes()));
    }

    pub fn push(&self, value: &Value) -> bool {
        let (sent, wait) = mpsc::sync_channel(1);
        self.out
            .send(Out::Push(value.to_string().into_bytes(), sent))
            .is_ok()
            && wait.recv().is_ok()
    }

    pub fn answer(&self, ask: &Value, answer: Result<Value, String>) {
        let id = &ask["id"];
        self.say(&match answer {
            Ok(value) => json!({"id": id, "ok": value}),
            Err(error) => json!({"id": id, "error": error}),
        });
    }

    pub fn close(&self) {
        (self.hang_up)();
    }
}

struct Offer {
    once: Key,
    typed: Key,
    wrong: usize,
    until: Instant,
}

struct Shared {
    keys: Keys,
    name: String,
    port: u16,
    find: Box<dyn Fn() -> Vec<IpAddr> + Send + Sync>,
    desk: Arc<dyn Desk>,
    offer: Mutex<Option<Offer>>,
    lines: Mutex<HashMap<u64, Line>>,
    bound: Mutex<Vec<IpAddr>>,
    trouble: Mutex<Option<String>>,
    next: AtomicU64,
    shaking: Mutex<HashMap<IpAddr, usize>>,
    typed: Mutex<Vec<(usize, TcpListener)>>,
    look: AtomicBool,
    stopped: AtomicBool,
}

pub struct Host {
    shared: Arc<Shared>,
    poller: Arc<Poller>,
    running: Option<thread::JoinHandle<()>>,
}

pub struct Config {
    pub keys: Keys,
    pub name: String,
    pub port: u16,
}

fn locked<T>(it: &Mutex<T>) -> MutexGuard<'_, T> {
    it.lock().unwrap_or_else(|e| e.into_inner())
}

fn put<T: PartialEq>(at: &Mutex<T>, value: T) -> bool {
    let mut at = locked(at);
    let changed = *at != value;
    *at = value;
    changed
}

pub fn port_for(slot: &str) -> u16 {
    let sum = slot
        .bytes()
        .fold(0u32, |sum, byte| sum.wrapping_mul(31) + u32::from(byte));
    PORTS.start() + (sum % PORTS.len() as u32) as u16
}

pub fn free_port(first: u16, find: impl Fn() -> Vec<IpAddr>) -> Option<u16> {
    let mut at = find();
    if at.is_empty() {
        at.push(IpAddr::from([127, 0, 0, 1]));
    }
    std::iter::once(first).chain(PORTS).find(|port| {
        at.iter()
            .all(|ip| TcpListener::bind(SocketAddr::new(*ip, *port)).is_ok())
    })
}

#[derive(Default)]
struct Doors {
    open: Vec<(usize, IpAddr, TcpListener)>,
    next: usize,
}

impl Doors {
    fn settle(&mut self, shared: &Shared, poller: &Poller) {
        let wanted = (shared.find)();
        self.open.retain(|(_, ip, listener)| {
            let kept = wanted.contains(ip);
            if !kept {
                let _ = poller.delete(listener);
            }
            kept
        });
        let mut trouble = None;
        for ip in wanted {
            if self.open.iter().any(|(_, open, _)| *open == ip) {
                continue;
            }
            if let Err(e) = self.add(ip, shared.port, poller) {
                trouble = Some(e.to_string());
            }
        }
        let trouble = trouble.filter(|_| self.open.is_empty());
        let bound = self.open.iter().map(|(_, ip, _)| *ip).collect();
        let moved = put(&shared.bound, bound);
        if put(&shared.trouble, trouble) || moved {
            shared.desk.changed();
        }
    }

    fn add(&mut self, ip: IpAddr, port: u16, poller: &Poller) -> Result<()> {
        let listener = TcpListener::bind(SocketAddr::new(ip, port))
            .with_context(|| say!("ポート {port} を開けませんでした", port))?;
        listener.set_nonblocking(true)?;
        self.next += 1;
        unsafe { poller.add(&listener, Event::readable(self.next))? };
        self.open.push((self.next, ip, listener));
        Ok(())
    }
}

impl Host {
    pub fn start(
        config: Config,
        find: impl Fn() -> Vec<IpAddr> + Send + Sync + 'static,
        desk: Arc<dyn Desk>,
    ) -> Result<Self> {
        let shared = Arc::new(Shared {
            keys: config.keys,
            name: config.name,
            port: config.port,
            find: Box::new(find),
            desk,
            offer: Mutex::default(),
            lines: Mutex::default(),
            bound: Mutex::default(),
            trouble: Mutex::default(),
            next: AtomicU64::new(1),
            shaking: Mutex::default(),
            typed: Mutex::default(),
            look: AtomicBool::new(false),
            stopped: AtomicBool::new(false),
        });
        let poller = Arc::new(Poller::new()?);
        let mut doors = Doors::default();
        doors.settle(&shared, &poller);
        let running = {
            let (shared, poller) = (shared.clone(), poller.clone());
            thread::spawn(move || listen(&shared, &poller, doors))
        };
        Ok(Self {
            shared,
            poller,
            running: Some(running),
        })
    }

    pub fn addresses(&self) -> Vec<IpAddr> {
        locked(&self.shared.bound).clone()
    }

    pub fn trouble(&self) -> Option<String> {
        locked(&self.shared.trouble).clone()
    }

    pub fn look(&self) {
        self.shared.look.store(true, Ordering::SeqCst);
        let _ = self.poller.notify();
    }

    pub fn port(&self) -> u16 {
        self.shared.port
    }

    pub fn offer(&self) -> Result<(Code, String)> {
        self.withdraw();
        let mut addresses = self.addresses();
        addresses.retain(|ip| !tailnet(*ip));
        ensure!(
            !addresses.is_empty(),
            say!("Wi-Fi か有線のネットワークに接続していません")
        );
        let mut once = [0; 32];
        getrandom::fill(&mut once)
            .map_err(|_| anyhow::anyhow!(say!("登録のコードを作れませんでした")))?;
        let text = self.type_in(&addresses)?;
        *locked(&self.shared.offer) = Some(Offer {
            once,
            typed: typed::secret(&text),
            wrong: 0,
            until: Instant::now() + OFFER,
        });
        let code = Code {
            host: self.shared.keys.public,
            once,
            port: self.shared.port,
            addresses,
            name: self.shared.name.clone(),
        };
        Ok((code, text))
    }

    pub fn invite(&self) -> Result<Code> {
        self.withdraw();
        let mut addresses = self.addresses();
        addresses.retain(|ip| tailnet(*ip) || ip.is_loopback());
        ensure!(!addresses.is_empty(), say!("Tailscale に接続していません"));
        let (mut once, mut typed) = ([0; 32], [0; 32]);
        getrandom::fill(&mut once)
            .and_then(|()| getrandom::fill(&mut typed))
            .map_err(|_| anyhow::anyhow!(say!("登録のコードを作れませんでした")))?;
        *locked(&self.shared.offer) = Some(Offer {
            once,
            typed,
            wrong: 0,
            until: Instant::now() + OFFER,
        });
        Ok(Code {
            host: self.shared.keys.public,
            once,
            port: self.shared.port,
            addresses,
            name: self.shared.name.clone(),
        })
    }

    fn type_in(&self, addresses: &[IpAddr]) -> Result<String> {
        for _ in 0..20 {
            let text = typed::fresh()?;
            let port = typed::port(&text);
            let open: std::io::Result<Vec<TcpListener>> = addresses
                .iter()
                .map(|ip| {
                    let listener = TcpListener::bind(SocketAddr::new(*ip, port))?;
                    listener.set_nonblocking(true)?;
                    Ok(listener)
                })
                .collect();
            let Ok(open) = open else {
                continue;
            };
            let mut at = locked(&self.shared.typed);
            for listener in open {
                let key = TYPED + self.shared.next.fetch_add(1, Ordering::SeqCst) as usize;
                unsafe { self.poller.add(&listener, Event::readable(key))? };
                at.push((key, listener));
            }
            return Ok(text);
        }
        anyhow::bail!(say!("登録のコードを作れませんでした"))
    }

    pub fn worn(&self) -> bool {
        locked(&self.shared.offer)
            .as_ref()
            .is_some_and(|offer| offer.wrong >= WRONG)
    }

    pub fn withdraw(&self) {
        locked(&self.shared.offer).take();
        for (_, listener) in locked(&self.shared.typed).drain(..) {
            let _ = self.poller.delete(&listener);
        }
    }

    pub fn online(&self) -> Vec<String> {
        locked(&self.shared.lines)
            .values()
            .map(|line| line.device.clone())
            .collect()
    }

    pub fn cut(&self, device: &str) {
        for line in locked(&self.shared.lines).values() {
            if line.device == device {
                line.close();
            }
        }
    }

    pub fn tell(&self, value: &Value) {
        for line in locked(&self.shared.lines).values() {
            line.say(value);
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.shared.stopped.store(true, Ordering::SeqCst);
        self.withdraw();
        for line in locked(&self.shared.lines).values() {
            line.close();
        }
        let woken = self.poller.notify().is_ok();
        if let Some(running) = self.running.take().filter(|_| woken) {
            let _ = running.join();
        }
    }
}

fn listen(shared: &Arc<Shared>, poller: &Arc<Poller>, mut doors: Doors) {
    let mut events = Events::new();
    let mut scanned = Instant::now();
    while !shared.stopped.load(Ordering::SeqCst) {
        events.clear();
        let wait = SCAN.saturating_sub(scanned.elapsed());
        if poller.wait(&mut events, Some(wait)).is_err() {
            thread::sleep(Duration::from_secs(1));
        }
        for event in events.iter() {
            if let Some((key, listener)) = locked(&shared.typed)
                .iter()
                .find(|(key, _)| *key == event.key)
            {
                while let Ok((stream, from)) = listener.accept() {
                    welcome(shared, stream, from.ip());
                }
                let _ = poller.modify(listener, Event::readable(*key));
                continue;
            }
            let Some((key, _, listener)) = doors.open.iter().find(|(key, ..)| *key == event.key)
            else {
                continue;
            };
            while let Ok((stream, from)) = listener.accept() {
                welcome(shared, stream, from.ip());
            }
            let _ = poller.modify(listener, Event::readable(*key));
        }
        if shared.look.swap(false, Ordering::SeqCst) || scanned.elapsed() >= SCAN {
            doors.settle(shared, poller);
            scanned = Instant::now();
        }
    }
    for (_, _, listener) in &doors.open {
        let _ = poller.delete(listener);
        let _ = socket2::SockRef::from(listener).shutdown(Shutdown::Both);
    }
}

struct Shaking {
    shared: Arc<Shared>,
    from: IpAddr,
}

impl Shaking {
    fn begin(shared: &Arc<Shared>, from: IpAddr) -> Option<Self> {
        let mut all = locked(&shared.shaking);
        let full = all.values().sum::<usize>() >= SHAKING;
        let mine = all.get(&from).copied().unwrap_or_default();
        if full || mine >= SHAKING_EACH {
            return None;
        }
        all.insert(from, mine + 1);
        let shared = shared.clone();
        Some(Self { shared, from })
    }
}

impl Drop for Shaking {
    fn drop(&mut self) {
        let mut all = locked(&self.shared.shaking);
        if let Some(mine) = all.get_mut(&self.from) {
            *mine -= 1;
        }
        all.retain(|_, mine| *mine > 0);
    }
}

fn welcome(shared: &Arc<Shared>, stream: TcpStream, from: IpAddr) {
    if shared.stopped.load(Ordering::SeqCst) {
        return;
    }
    let Some(shaking) = Shaking::begin(shared, from) else {
        return;
    };
    let nth = shared.next.fetch_add(1, Ordering::SeqCst);
    let shared = shared.clone();
    thread::spawn(move || {
        let shaken = channel::ready(&stream).and_then(|()| channel::kind(&stream));
        let shaken = shaken.and_then(|kind| match kind {
            Kind::Join => shake_join(&shared, stream).map(|(once, shaken)| (Some(once), shaken)),
            Kind::Typed => shake_typed(&shared, stream).map(|(once, shaken)| (Some(once), shaken)),
            Kind::Open => channel::accept_open(stream, &shared.keys, |key| {
                shared.desk.device(key).is_some()
            })
            .map(|shaken| (None, shaken)),
            Kind::Knock => Err(anyhow::anyhow!(say!(
                "PC と通信できませんでした。PC とスマホのアプリを更新してください"
            ))),
        });
        drop(shaking);
        let _ = match shaken {
            Ok((Some(once), shaken)) => take_in(&shared, once, shaken),
            Ok((None, shaken)) => serve(&shared, shaken, nth),
            Err(e) => Err(e),
        };
    });
}

fn shake_join(shared: &Shared, mut stream: TcpStream) -> Result<(Key, Shaken)> {
    let once = locked(&shared.offer)
        .as_ref()
        .filter(|offer| Instant::now() < offer.until)
        .map(|offer| offer.once);
    let Some(once) = once else {
        channel::refuse(&mut stream);
        anyhow::bail!(say!("登録を受け付けていません"));
    };
    let shaken = channel::accept_join(stream, &shared.keys, &once)?;
    let mut offer = locked(&shared.offer);
    ensure!(
        offer.as_ref().is_some_and(|offer| offer.once == once),
        say!("このコードは使い終わっています")
    );
    offer.take();
    Ok((once, shaken))
}

fn shake_typed(shared: &Shared, stream: TcpStream) -> Result<(Key, Shaken)> {
    let open = locked(&shared.offer)
        .as_ref()
        .filter(|offer| Instant::now() < offer.until && offer.wrong < WRONG)
        .map(|offer| (offer.once, offer.typed));
    let (once, typed) = open.context(say!("登録を受け付けていません"))?;
    let shaken = channel::accept_typed(stream, &shared.keys, &typed);
    let mut offer = locked(&shared.offer);
    let mine = offer.as_mut().filter(|offer| offer.once == once);
    let mine = mine.context(say!("このコードは使い終わっています"))?;
    match shaken {
        Ok(mut shaken) => {
            offer.take();
            drop(offer);
            let shown = json!({"name": shared.name, "port": shared.port});
            shaken.sender.send(shown.to_string().as_bytes())?;
            Ok((once, shaken))
        }
        Err(e) => {
            mine.wrong += 1;
            let worn = mine.wrong >= WRONG;
            drop(offer);
            if worn {
                shared.desk.changed();
            }
            Err(e)
        }
    }
}

fn take_in(shared: &Shared, once: Key, mut shaken: Shaken) -> Result<()> {
    let hello: Value = serde_json::from_slice(&shaken.receiver.receive_soon()?)?;
    let socket = shaken.receiver.socket()?;
    if hello["lock"] != true {
        shaken
            .sender
            .send(json!({"why": NEEDS_LOCK}).to_string().as_bytes())?;
        channel::drain(&socket);
        return Ok(());
    }
    let (answer, answered) = mpsc::sync_channel(1);
    let gone = Arc::new(AtomicBool::new(false));
    shared.desk.joining(Joining {
        once,
        key: shaken.remote,
        name: channel::named(&hello),
        answer,
        gone: gone.clone(),
    });
    let until = Instant::now() + APPROVAL;
    socket.set_nonblocking(true)?;
    let device = loop {
        match answered.recv_timeout(Duration::from_millis(200)) {
            Ok(device) => break device,
            Err(RecvTimeoutError::Disconnected) => break None,
            Err(RecvTimeoutError::Timeout) => {}
        }
        let left = matches!(socket.peek(&mut [0]), Ok(0))
            || socket
                .peek(&mut [0])
                .is_err_and(|e| e.kind() != std::io::ErrorKind::WouldBlock);
        if left || Instant::now() >= until || shared.stopped.load(Ordering::SeqCst) {
            break None;
        }
    };
    gone.store(true, Ordering::SeqCst);
    socket.set_nonblocking(false)?;
    shared.desk.changed();
    let said = match device {
        Some(device) => json!({"device": device, "name": shared.name}),
        None => json!({}),
    };
    shaken.sender.send(said.to_string().as_bytes())?;
    channel::drain(&socket);
    Ok(())
}

fn write(mut sender: Sender, queued: mpsc::Receiver<Out>) {
    loop {
        let (data, sent) = match queued.recv_timeout(PING) {
            Ok(Out::Say(data)) => (data, None),
            Ok(Out::Push(data, sent)) => (data, Some(sent)),
            Err(RecvTimeoutError::Timeout) => (b"{}".to_vec(), None),
            Err(RecvTimeoutError::Disconnected) => break,
        };
        if sender.send(&data).is_err() {
            break;
        }
        if let Some(sent) = sent {
            let _ = sent.send(());
        }
    }
    sender.close();
}

fn serve(shared: &Shared, shaken: Shaken, nth: u64) -> Result<()> {
    let mut receiver = shaken.receiver;
    let first: Value = serde_json::from_slice(&receiver.receive_soon()?)?;
    receiver.patience(SILENCE)?;
    let device = shared
        .desk
        .device(&shaken.remote)
        .context(say!("登録していないスマホです"))?;
    let (out, queued) = mpsc::channel();
    let socket = receiver.socket()?;
    let line = Line {
        id: nth,
        device: device.clone(),
        from: Some(socket.peer_addr()?.ip()),
        out,
        hang_up: Arc::new(move || {
            let _ = socket.shutdown(Shutdown::Both);
        }),
    };
    {
        let mut lines = locked(&shared.lines);
        let mine = |other: &&Line| other.device == device;
        if lines.values().filter(mine).any(|other| other.id > nth) {
            line.close();
            return Ok(());
        }
        lines.values().filter(mine).for_each(Line::close);
        lines.insert(line.id, line.clone());
    }
    let sender = shaken.sender;
    thread::spawn(move || write(sender, queued));
    let allowed = !shared.stopped.load(Ordering::SeqCst)
        && shared.desk.device(&shaken.remote).as_deref() == Some(device.as_str());
    if allowed {
        shared.desk.opened(&line);
        let mut ask = Ok(first);
        while let Ok(value) = ask {
            if value["do"].is_string() {
                shared.desk.asked(&line, value);
            }
            ask = receiver
                .receive()
                .and_then(|data| Ok(serde_json::from_slice(&data)?));
        }
    }
    line.close();
    locked(&shared.lines).remove(&line.id);
    if allowed {
        shared.desk.closed(&line);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_port_of_a_slot_is_one_of_the_ports_of_the_app() {
        assert_eq!(port_for("a"), 47_907);
    }
}
