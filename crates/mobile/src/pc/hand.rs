use super::{connect, far, held, live, rest, saved, Live, Pc, OPENING, RESTING, STEP, STOPPED};
use crate::native::chat::work;
use anyhow::{bail, ensure, Context, Result};
use base64::prelude::{Engine, BASE64_STANDARD};
use malakt_ai::artifact::net::password_name;
use malakt_ai::moved::Login;
use malakt_core::handover::{self, Packed, AWAY, OLDER};
use malakt_core::{lock, now_ms, Store};
use malakt_link::{key_of, NEEDS_LOCK};
use malakt_screens::native::services;
use malakt_screens::reach::{beside, is_far, kind, Kind};
use malakt_words::{mark, say, tell};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const PIECE: usize = 1024 * 1024;
const ANSWERED: Duration = Duration::from_secs(180);
pub(super) const SENT: Duration = Duration::from_secs(60);
pub(super) const CHECKED: Duration = Duration::from_secs(600);
pub(super) const TRIES: usize = 5;
const PASSED: &str = mark!("このプロファイルの持ち主は PC です");
const TALKING: &str = mark!("bot の返事が終わってから移譲してください");
const RUNNING: &str = mark!("移譲しています");
pub(super) const CHANGING: &str =
    mark!("移譲している間に変更が続きました。もう一度移譲してください");
const UNFINISHED: &str = mark!("PC につながると移譲が完了します");

#[derive(Debug, Deserialize)]
#[serde(tag = "hand", rename_all = "snake_case")]
pub(crate) enum Command {
    Pcs,
    Start {
        to: String,
        name: String,
        secret: String,
        #[serde(default)]
        lock: bool,
        #[serde(default)]
        keys: Keys,
    },
    Finish {
        secret: String,
    },
    Look,
    Stop,
    State,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Keys {
    pub(super) logins: Vec<Login>,
    pub(super) plan: String,
    pub(super) caldav: BTreeMap<String, String>,
    pub(super) certs: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Away {
    via: Pc,
    pc: Pc,
    name: String,
    profile: String,
    hash: String,
    #[serde(default)]
    done: bool,
}

#[derive(Default)]
pub(super) struct Progress {
    running: bool,
    asking: bool,
    pub(super) got: u64,
    pub(super) size: u64,
}

pub(super) static NOW: Mutex<Progress> = Mutex::new(Progress {
    running: false,
    asking: false,
    got: 0,
    size: 0,
});
pub(super) static STOPS: AtomicBool = AtomicBool::new(false);

pub(super) struct Running;

impl Running {
    pub(super) fn start() -> Result<Self> {
        let mut now = held(&NOW);
        ensure!(!now.running, tell(RUNNING));
        *now = Progress {
            running: true,
            ..Progress::default()
        };
        STOPS.store(false, Ordering::SeqCst);
        Ok(Self)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        *held(&NOW) = Progress::default();
        if RESTING.load(Ordering::SeqCst) && !work::busy() {
            rest();
        }
    }
}

pub(crate) fn busy() -> bool {
    held(&NOW).running
}

pub(super) fn look() -> Value {
    let now = held(&NOW);
    json!({
        "asking": now.asking,
        "got": (now.size > 0).then(|| now.got * 100 / now.size),
    })
}

pub(super) fn stop() {
    STOPS.store(true, Ordering::SeqCst);
}

pub(crate) fn passed(s: &Store, input: &str) -> Result<()> {
    if s.setting(AWAY)?.is_none() {
        return Ok(());
    }
    let ask: Value = serde_json::from_str(input).unwrap_or_default();
    ensure!(kind(&ask) == Some(Kind::Read), tell(PASSED));
    Ok(())
}

impl Keys {
    fn packed(self) -> Value {
        let catalog = services::catalog(&[]);
        let known = |url: &str| {
            let mut rows = catalog.as_array().into_iter().flatten();
            let row = rows.find(|row| !url.is_empty() && row["url"] == url);
            row.and_then(|row| row["id"].as_str()).unwrap_or("custom")
        };
        let mut logins = self.logins;
        for login in &mut logins {
            if login.service.is_empty() {
                login.service = known(&login.url).to_owned();
            }
        }
        let mut entries = Vec::new();
        if !self.plan.is_empty() {
            entries.push(("chatgpt-account".to_owned(), self.plan));
        }
        for (id, password) in self.caldav {
            entries.push((format!("caldav-{id}"), password));
        }
        for (id, password) in self.certs {
            entries.push((password_name(&id), password));
        }
        json!({"logins": logins, "entries": entries})
    }
}

pub(super) fn going() -> Result<()> {
    ensure!(!STOPS.load(Ordering::SeqCst), tell(STOPPED));
    Ok(())
}

pub(super) fn reach(pc: &Pc, secret: &str) -> Result<Arc<Live>> {
    RESTING.store(false, Ordering::SeqCst);
    connect(pc.clone(), secret)?;
    let until = Instant::now() + OPENING;
    loop {
        going()?;
        let live = live(&pc.id)?;
        match live.state() {
            "open" => return Ok(live),
            "refused" => bail!(live.error()),
            _ => {}
        }
        ensure!(Instant::now() < until, say!("PC につながっていません"));
        std::thread::sleep(STEP);
    }
}

pub(super) fn ask(live: &Live, step: &str, mut ask: Value, wait: Duration) -> Result<Value> {
    ask["do"] = json!("hand");
    ask["step"] = json!(step);
    let answer = live.send(ask)?;
    let until = Instant::now() + wait;
    loop {
        match answer.recv_timeout(STEP) {
            Ok(said) => return said.map_err(anyhow::Error::msg),
            Err(RecvTimeoutError::Disconnected) => bail!(say!("PC との接続が切れました")),
            Err(RecvTimeoutError::Timeout) => {
                going()?;
                ensure!(
                    Instant::now() < until,
                    say!("PC から返事がありませんでした")
                );
            }
        }
    }
}

fn choices(path: &Path) -> Result<Vec<Pc>> {
    let folder = path.parent().unwrap_or(Path::new(""));
    let mut all = far::kept(folder);
    for pc in saved(&Store::open(path)?)? {
        if !all.iter().any(|one| one.id == pc.id) && !left(folder, &pc)? {
            all.push(pc);
        }
    }
    Ok(all)
}

fn left(folder: &Path, pc: &Pc) -> Result<bool> {
    let mirror = far::profile_of(&key_of(&pc.id)?);
    Ok(is_far(&folder.join(format!("{mirror}.sqlite3"))))
}

fn send(live: &Live, out: &Path, packed: &Packed, keys: &Value) -> Result<Pc> {
    let slip = &packed.slip;
    held(&NOW).asking = true;
    let said = ask(live, "begin", json!({"slip": slip}), ANSWERED)?;
    let mut at = said["have"].as_u64().unwrap_or_default();
    {
        let mut now = held(&NOW);
        (now.asking, now.got, now.size) = (false, at, slip.size);
    }
    let mut from = fs::File::open(out)?;
    from.seek(SeekFrom::Start(at))?;
    let mut piece = vec![0; PIECE];
    while at < slip.size {
        let filled = from.read(&mut piece)?;
        ensure!(filled > 0, say!("プロファイルのデータを読めませんでした"));
        let data = BASE64_STANDARD.encode(&piece[..filled]);
        let said = ask(
            live,
            "piece",
            json!({"profile": slip.id, "at": at, "size": slip.size, "data": data}),
            SENT,
        )?;
        at += filled as u64;
        ensure!(said["have"] == at, handover::BROKEN);
        held(&NOW).got = at;
    }
    let said = ask(
        live,
        "ready",
        json!({"profile": slip.id, "keys": keys}),
        CHECKED,
    )?;
    let mut pc = said["pc"].clone();
    pc["added"] = json!(now_ms());
    serde_json::from_value(pc).context(say!("PC の返事を読めません"))
}

fn hand(path: &Path, to: Pc, name: String, secret: &str, keys: &Value) -> Result<Away> {
    let live = reach(&to, secret)?;
    ensure!(live.takes_profiles(), OLDER);
    let out = beside(path, ".hand");
    let plugins = [path.with_extension("plugins")];
    let sent = (|| {
        for _ in 0..TRIES {
            going()?;
            ensure!(!work::busy(), tell(TALKING));
            let packed = handover::pack(path, &out, &name, &plugins)?;
            let pc = send(&live, &out, &packed, keys)?;
            let away = Away {
                via: to.clone(),
                pc,
                name: name.clone(),
                profile: packed.slip.id.clone(),
                hash: packed.slip.hash.clone(),
                done: false,
            };
            going()?;
            if packed.seal(&json!(away))? {
                return Ok(away);
            }
        }
        bail!(tell(CHANGING))
    })();
    if out.exists() {
        fs::remove_file(&out)?;
    }
    if sent.is_err() && live.state() == "open" {
        let _ = live.send(json!({"do": "hand", "step": "stop"}));
    }
    sent
}

fn finish(path: &Path, mut away: Away, secret: &str) -> Result<Value> {
    let folder = path.parent().unwrap_or(Path::new(""));
    let profile = far::profile_of(&key_of(&away.pc.id)?);
    if !away.done {
        STOPS.store(false, Ordering::SeqCst);
        let commit = json!({"profile": away.profile, "hash": away.hash, "pc": away.pc.id});
        reach(&away.via, secret)
            .and_then(|live| ask(&live, "commit", commit, SENT))
            .with_context(|| tell(UNFINISHED).to_owned())?;
        let mut store = Store::open(path)?;
        let mirror = folder.join(format!("{profile}.sqlite3"));
        far::adopt(&mirror, away.pc.clone(), &away.name, &store)?;
        away.done = true;
        store.set_setting(AWAY, Some(&json!(away).to_string()))?;
    }
    Ok(json!({"profile": profile, "name": away.name}))
}

fn away(path: &Path) -> Result<Option<Away>> {
    let away = handover::away(&Store::open(path)?)?;
    Ok(away.map(serde_json::from_value).transpose()?)
}

impl Command {
    pub(crate) fn run(self, path: &Path) -> Result<Value> {
        match self {
            Self::Pcs => {
                let rows = choices(path)?;
                let rows = rows.iter().map(|pc| json!({"id": pc.id, "name": pc.name}));
                Ok(json!({"pcs": rows.collect::<Vec<_>>()}))
            }
            Self::Start {
                to,
                name,
                secret,
                lock,
                keys,
            } => {
                ensure!(lock, NEEDS_LOCK);
                let store = Store::open(path)?;
                ensure!(
                    lock::allows_outside(&store, now_ms() / 1000)?,
                    say!("ロック中です")
                );
                drop(store);
                let _running = Running::start()?;
                if let Some(away) = away(path)? {
                    return finish(path, away, &secret);
                }
                let mut all = choices(path)?.into_iter();
                let to = all.find(|pc| pc.id == to);
                let to = to.context(say!("この PC は登録されていません"))?;
                let away = hand(path, to, name, &secret, &keys.packed())?;
                finish(path, away, &secret)
            }
            Self::Finish { secret } => {
                let _running = Running::start()?;
                let away = away(path)?.context(say!("移譲を始め直してください"))?;
                finish(path, away, &secret)
            }
            Self::Look => Ok(look()),
            Self::Stop => {
                stop();
                Ok(json!({}))
            }
            Self::State => Ok(json!({"away": away(path)?.is_some()})),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sign_in_is_handed_over_under_the_service_of_its_address() {
        let catalog = services::catalog(&[]);
        let rows = catalog.as_array().unwrap();
        let row = rows
            .iter()
            .find(|row| row["url"].as_str().is_some_and(|url| !url.is_empty()))
            .unwrap();
        let login = |url: &Value| {
            json!({"service": "", "url": url, "model": "", "name": "", "key": "q7xk2mvp",
                "chosen": false})
        };
        let other = json!("https://q7xk2mvp.example/v1");
        let keys: Keys =
            serde_json::from_value(json!({"logins": [login(&row["url"]), login(&other)]})).unwrap();
        let logins = keys.packed()["logins"].clone();
        assert_eq!(logins[0]["service"], row["id"]);
        assert_eq!(logins[1]["service"], "custom");
    }
}
