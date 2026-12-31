#[cfg(test)]
#[path = "../tests/common/far.rs"]
pub(crate) mod desk;
pub mod far;
pub(crate) mod feed;
pub(crate) mod hand;
mod live;
pub(crate) mod take;
mod whose;

use crate::native::chat::work;
use anyhow::{bail, ensure, Context, Result};
use live::Live;
use malakt_core::{lock, now_ms, Store};
use malakt_link::knock::Ear;
use malakt_link::{self as link, join, key_of, key_text, Code, Join, Keys};
pub(crate) use malakt_screens::native::pcs::{saved, Agent, Pc, SAVED};
use malakt_words::{mark, say, tell};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Shutdown, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const OPENING: Duration = Duration::from_secs(12);
const STEP: Duration = Duration::from_millis(150);
const RETURN: Duration = Duration::from_secs(600);
pub const STOPPED: &str = mark!("止めました");
pub const OFFLINE: &str = mark!("PC につながっていません");
pub const UNLINKED: &str = mark!("この PC は登録されていません");
pub const DONE_ALREADY: &str = mark!("このルーティンは、すでに実行されています");
const UNSTOPPED: &str = mark!("PC につながらないので、次につながったときに止めます");
const ALLOWED: [&str; 12] = [
    "open", "view", "leave", "fit", "type", "paste", "press", "click", "scroll", "restart", "end",
    "strip",
];

#[derive(Debug, Deserialize)]
#[serde(tag = "command", rename_all = "snake_case")]
pub enum Command {
    List,
    Join {
        code: String,
        name: String,
        #[serde(default)]
        secret: String,
        #[serde(default)]
        lock: bool,
    },
    Joined,
    Typing {
        text: String,
    },
    Cancel,
    Open {
        id: String,
        secret: String,
        #[serde(default)]
        lock: bool,
    },
    Rename {
        id: String,
        name: String,
    },
    Forget {
        id: String,
    },
}

#[derive(Debug, Deserialize)]
#[serde(tag = "link", rename_all = "snake_case")]
pub(crate) enum Now {
    Wait {
        id: String,
        #[serde(default)]
        after: u64,
        terminal: Option<u64>,
        #[serde(default)]
        shown: u64,
    },
    Ask {
        id: String,
        ask: Value,
    },
    Watch {
        chat: String,
        #[serde(default)]
        after: u64,
    },
    Decide {
        chat: String,
        ask: u64,
        answer: work::Answer,
    },
    Rest {
        #[serde(default)]
        now: bool,
    },
    Nearby {
        #[serde(default)]
        shown: String,
    },
    Answer {
        yes: bool,
    },
    Deaf,
    #[cfg(feature = "stage")]
    Stage {
        #[serde(rename = "do")]
        what: String,
    },
}

struct Asked {
    join: Option<Join>,
    socket: TcpStream,
}

static LIVE: Mutex<BTreeMap<String, Arc<Live>>> = Mutex::new(BTreeMap::new());
static JOINING: Mutex<Option<Asked>> = Mutex::new(None);
static EAR: Mutex<Option<Arc<Ear>>> = Mutex::new(None);
static RESTING: AtomicBool = AtomicBool::new(false);
static TALKS: AtomicUsize = AtomicUsize::new(0);
static STOPS: Mutex<BTreeMap<String, BTreeSet<String>>> = Mutex::new(BTreeMap::new());

pub fn show_progress_faster(times: u32) {
    live::PACE.store(times.max(1), Ordering::Relaxed);
}

fn held<T>(it: &Mutex<T>) -> MutexGuard<'_, T> {
    it.lock().unwrap_or_else(|e| e.into_inner())
}

fn change<T>(s: &mut Store, change: impl FnOnce(&mut Vec<Pc>) -> Result<T>) -> Result<T> {
    let mut failed = None;
    let done = lock::write_while_unlocked(s, |s| {
        let changed = saved(s).and_then(|mut pcs| Ok((change(&mut pcs)?, pcs)));
        let written = changed.and_then(|(value, pcs)| {
            s.set_setting(SAVED, Some(&serde_json::to_string(&pcs)?))?;
            Ok(value)
        });
        written.map_err(|e| {
            let text = e.to_string();
            failed = Some(e);
            malakt_core::Error::Invalid(text)
        })
    });
    match failed {
        Some(e) => Err(e),
        None => Ok(done?),
    }
}

pub(crate) fn reached(id: &str) -> bool {
    held(&LIVE)
        .get(id)
        .is_some_and(|live| live.state() == "open")
}

fn live(id: &str) -> Result<Arc<Live>> {
    held(&LIVE).get(id).cloned().context(tell(OFFLINE))
}

fn joined() -> Result<Pc> {
    let asked = held(&JOINING)
        .as_mut()
        .and_then(|asked| asked.join.take())
        .context(say!("登録を中止しました"))?;
    let code = asked.code.clone();
    let joined = asked.wait();
    held(&JOINING).take();
    Ok(Pc {
        id: key_text(&code.host),
        name: joined?.name,
        port: code.port,
        addresses: code.addresses,
        added: now_ms(),
        agents: Vec::new(),
    })
}

fn cancel() {
    if let Some(asked) = held(&JOINING).take() {
        let _ = asked.socket.shutdown(Shutdown::Both);
    }
}

fn found<'a>(pcs: &'a mut [Pc], id: &str) -> Result<&'a mut Pc> {
    pcs.iter_mut()
        .find(|pc| pc.id == id)
        .context(tell(UNLINKED))
}

fn follow_moves(s: &mut Store) -> Result<()> {
    let moved = |pcs: &mut Vec<Pc>| {
        let live = held(&LIVE);
        let mut any = false;
        for pc in pcs {
            let Some(live) = live.get(&pc.id) else {
                continue;
            };
            if let Some((port, addresses)) = live.place() {
                any |= pc.port != port || pc.addresses != addresses;
                (pc.port, pc.addresses) = (port, addresses);
            }
            if let Some(agents) = live.agents() {
                any |= pc.agents != agents;
                pc.agents = agents;
            }
        }
        any
    };
    if moved(&mut saved(s)?) && lock::allows_outside(s, now_ms() / 1000)? {
        change(s, |pcs| {
            moved(pcs);
            Ok(())
        })?;
    }
    Ok(())
}

fn list(s: &Store) -> Result<Value> {
    let live = held(&LIVE);
    let rows: Vec<Value> = saved(s)?
        .iter()
        .map(|pc| {
            let state = live.get(&pc.id).map_or("closed", |live| live.state());
            json!({"id": pc.id, "name": pc.name, "state": state, "agents": pc.agents})
        })
        .collect();
    Ok(json!({ "pcs": rows }))
}

impl Command {
    pub fn run(self, s: &mut Store) -> Result<Value> {
        match self {
            Self::List => {
                follow_moves(s)?;
                list(s)
            }
            Self::Join {
                code,
                name,
                secret,
                lock,
            } => {
                cancel();
                ensure!(lock, link::NEEDS_LOCK);
                let keys = if secret.is_empty() {
                    Keys::generate()?
                } else {
                    Keys::parse(&secret)?
                };
                let asked = if code.trim().starts_with(link::HEAD) {
                    join(Code::parse(&code)?, &keys, &name)?
                } else {
                    let mut near = vec![IpAddr::from([127, 0, 0, 1])];
                    near.extend(link::neighbours());
                    link::join_typed(&code, &near, &keys, &name)?
                };
                let shown = json!({
                    "name": asked.code.name,
                    "profile": far::profile_of(&asked.code.host),
                    "secret": keys.text(),
                });
                *held(&JOINING) = Some(Asked {
                    socket: asked.socket()?,
                    join: Some(asked),
                });
                Ok(shown)
            }
            Self::Joined => {
                let pc = joined()?;
                let (id, shown) = (pc.id.clone(), json!(pc));
                change(s, |pcs| {
                    match pcs.iter_mut().find(|old| old.id == pc.id) {
                        Some(old) => *old = pc,
                        None => pcs.push(pc),
                    }
                    Ok(())
                })?;
                close(&id);
                Ok(json!({ "id": id, "pc": shown }))
            }
            Self::Typing { text } => {
                let shown = link::typed::spaced(&text);
                let done = link::typed::read(&shown).is_ok();
                Ok(json!({"text": shown, "done": done}))
            }
            Self::Cancel => {
                cancel();
                Ok(json!({}))
            }
            Self::Open { id, secret, lock } => {
                if !lock {
                    close(&id);
                    bail!(link::NEEDS_LOCK);
                }
                let mut pcs = saved(s)?;
                let pc = found(&mut pcs, &id)?.clone();
                RESTING.store(false, Ordering::SeqCst);
                connect(pc, &secret)?;
                Ok(json!({}))
            }
            Self::Rename { id, name } => {
                let name = name.trim().to_owned();
                ensure!(!name.is_empty(), say!("PC の名前を入力してください"));
                change(s, |pcs| {
                    found(pcs, &id)?.name = name;
                    Ok(())
                })?;
                list(s)
            }
            Self::Forget { id } => {
                change(s, |pcs| {
                    let before = pcs.len();
                    pcs.retain(|pc| pc.id != id);
                    ensure!(pcs.len() < before, tell(UNLINKED));
                    Ok(())
                })?;
                close(&id);
                list(s)
            }
        }
    }
}

pub(crate) fn connect(pc: Pc, secret: &str) -> Result<()> {
    crate::native::answer_as_a_phone();
    let keys = Keys::parse(secret)?;
    let mut all = held(&LIVE);
    match all.get(&pc.id).filter(|live| live.uses(&keys)) {
        Some(live) => live.hurry(),
        None => {
            if let Some(old) = all.insert(pc.id.clone(), Live::start(pc, keys)) {
                old.stop();
            }
        }
    }
    Ok(())
}

fn rest() {
    for live in std::mem::take(&mut *held(&LIVE)).into_values() {
        live.stop();
    }
}

pub(crate) fn settle(busy: bool) {
    if !busy && TALKS.load(Ordering::SeqCst) == 0 && RESTING.load(Ordering::SeqCst) {
        rest();
    }
}

struct Talking;

impl Talking {
    fn start() -> Self {
        TALKS.fetch_add(1, Ordering::SeqCst);
        Self
    }
}

impl Drop for Talking {
    fn drop(&mut self) {
        TALKS.fetch_sub(1, Ordering::SeqCst);
        settle(work::busy() || hand::busy());
    }
}

pub(crate) fn close(id: &str) {
    if let Some(live) = held(&LIVE).remove(id) {
        live.stop();
    }
}

fn own_addresses() -> Vec<IpAddr> {
    if cfg!(any(test, feature = "stage")) {
        return vec![IpAddr::from([127, 0, 0, 1])];
    }
    let mut all = link::addresses(true);
    all.retain(|ip| link::tailnet(*ip));
    all
}

fn nearby(shown: &str) -> Result<Value> {
    let ear = {
        let mut kept = held(&EAR);
        match kept.as_ref().filter(|ear| ear.listens()) {
            Some(ear) => ear.clone(),
            None => {
                let ear = Arc::new(Ear::start(&own_addresses())?);
                *kept = Some(ear.clone());
                ear
            }
        }
    };
    let code = ear.wait(shown);
    let listens = ear.listens();
    Ok(match code {
        Some(code) => json!({"listens": listens, "code": code.text(), "name": code.name}),
        None => json!({"listens": listens, "code": "", "name": ""}),
    })
}

impl Now {
    pub fn run(self) -> Result<Value> {
        match self {
            Self::Wait {
                id,
                after,
                terminal,
                shown,
            } => Ok(live(&id)?.wait(after, terminal, shown)),
            Self::Ask { id, ask } => {
                ensure!(
                    ask["do"]
                        .as_str()
                        .is_some_and(|what| ALLOWED.contains(&what)),
                    say!("この操作はできません")
                );
                let said = live(&id)?.ask(ask)?;
                Ok(if said.is_object() { said } else { json!({}) })
            }
            Self::Watch { chat, after } => Ok(work::watch(&chat, after)),
            Self::Decide { chat, ask, answer } => {
                work::decide(&chat, ask, answer)?;
                Ok(json!({}))
            }
            Self::Nearby { shown } => nearby(&shown),
            Self::Answer { yes } => {
                let ear = held(&EAR).clone().context(say!("登録を中止しました"))?;
                ear.answer(yes)?;
                Ok(json!({}))
            }
            Self::Deaf => {
                if let Some(ear) = held(&EAR).take() {
                    ear.stop();
                }
                Ok(json!({}))
            }
            #[cfg(feature = "stage")]
            Self::Stage { what } => crate::stage::run(&what),
            Self::Rest { now } => {
                RESTING.store(true, Ordering::SeqCst);
                match now {
                    true => rest(),
                    false => settle(work::busy() || hand::busy()),
                }
                Ok(json!({}))
            }
        }
    }
}

pub(crate) fn tools() -> Vec<Value> {
    let mut tools: Vec<Value> =
        serde_json::from_str(include_str!("pc/tools.json")).unwrap_or_default();
    let shared = malakt_ai::api::tools().iter();
    tools.extend(
        shared
            .filter(|t| t.name == malakt_ai::tools::SLACK_FETCH)
            .map(|t| json!({"name":t.name,"description":t.description,"input_schema":t.schema})),
    );
    tools
}

pub(crate) struct Caller<'a> {
    pub pc: &'a Pc,
    pub shell: &'a str,
    pub secret: &'a str,
    pub bot: &'a str,
    pub name: &'a str,
    pub runs: &'a [malakt_core::AgentRun],
}

fn ready(caller: &Caller, going: &dyn Fn() -> bool, until: Instant) -> Result<Arc<Live>> {
    loop {
        ensure!(going(), tell(STOPPED));
        let live = held(&LIVE).get(&caller.pc.id).cloned();
        match live {
            Some(live) => match live.state() {
                "open" => return Ok(live),
                "refused" => bail!(live.error()),
                _ => {}
            },
            None => connect(caller.pc.clone(), caller.secret)?,
        }
        ensure!(Instant::now() < until, tell(OFFLINE));
        std::thread::sleep(STEP);
    }
}

fn refused(pc: &str) -> bool {
    held(&LIVE)
        .get(pc)
        .is_some_and(|live| live.state() == "refused")
}

fn stops(pc: &str) -> Vec<String> {
    let all = held(&STOPS);
    all.get(pc).into_iter().flatten().cloned().collect()
}

fn call_off(caller: &Caller, call: &str) -> anyhow::Error {
    let pc = &caller.pc.id;
    held(&STOPS)
        .entry(pc.clone())
        .or_default()
        .insert(call.to_owned());
    let until = Instant::now() + OPENING;
    while let Ok(live) = ready(caller, &|| true, until) {
        live.tell_stops();
        if !stops(pc).iter().any(|left| left == call) {
            return anyhow::anyhow!(tell(STOPPED));
        }
        std::thread::sleep(STEP);
    }
    anyhow::anyhow!(tell(UNSTOPPED))
}

pub(crate) fn tool(
    caller: &Caller,
    name: &str,
    args: &Value,
    going: &dyn Fn() -> bool,
) -> Result<Value> {
    let ask = json!({
        "do": "tool",
        "name": name,
        "args": args,
        "shell": caller.shell,
        "bot": {"id": caller.bot, "name": caller.name},
        "runs": caller.runs,
    });
    done(caller, ask, going, &|_| {})
}

pub(crate) fn done(
    caller: &Caller,
    mut ask: Value,
    going: &dyn Fn() -> bool,
    says: &dyn Fn(&str),
) -> Result<Value> {
    let call = malakt_core::new_id();
    ask["call"] = json!(call);
    connect(caller.pc.clone(), caller.secret)?;
    let mut sent = false;
    loop {
        let wait = if sent { RETURN } else { OPENING };
        let live = match ready(caller, going, Instant::now() + wait) {
            Ok(live) => live,
            Err(_) if sent && !refused(&caller.pc.id) => return Err(call_off(caller, &call)),
            Err(why) => return Err(why),
        };
        live.listen(&call);
        let Ok(answer) = live.send(ask.clone()) else {
            std::thread::sleep(STEP);
            continue;
        };
        ask["again"] = json!(true);
        sent = true;
        loop {
            match answer.recv_timeout(STEP) {
                Ok(answer) => {
                    if let Some(text) = live.said(&call) {
                        says(&text);
                    }
                    live.heard(&call);
                    let _ = live.send(json!({"do": "took", "call": call}));
                    return answer.map_err(anyhow::Error::msg);
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            }
            if let Some(text) = live.said(&call) {
                says(&text);
            }
            if !going() {
                live.heard(&call);
                return Err(call_off(caller, &call));
            }
        }
    }
}

pub(crate) fn host_key(pc: &Pc) -> Result<link::Key> {
    key_of(&pc.id)
}
