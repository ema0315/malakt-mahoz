use super::hand::{
    ask, busy, going, look, reach, stop, Keys, Running, CHANGING, CHECKED, NOW, SENT, TRIES,
};
use super::live::Live;
use super::{far, held, live, Pc, SAVED};
use crate::native::{services, Judge};
use crate::Client;
use anyhow::{ensure, Context, Result};
use base64::prelude::{Engine, BASE64_STANDARD};
use malakt_ai::moved::{settle_on_phone, Login};
use malakt_ai::provider::RESPONSES_URL;
use malakt_core::handover::{self, Place, Slip, BROKEN, OLDER, PC};
use malakt_core::{new_id, Store};
use malakt_link::NEEDS_LOCK;
use malakt_screens::reach::beside;
use malakt_words::say;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;

const BUNDLE: &str = ".taking";
const SLIP: &str = ".taking.json";
const TOOK: &str = ".took";
const PLUGIN_DIRS: &str = "plugins.dirs";

#[derive(Debug, Deserialize)]
#[serde(tag = "take", rename_all = "snake_case")]
pub(crate) enum Command {
    Start {
        turn: u64,
        secret: String,
        #[serde(default)]
        lock: bool,
    },
    Finish {
        secret: String,
    },
    Refuse,
    Look,
    Stop,
    Done,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Took {
    profile: String,
    name: String,
    hash: String,
    services: BTreeMap<String, String>,
}

fn read<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    match fs::read(path) {
        Ok(text) => Ok(serde_json::from_slice(&text).ok()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn write(path: &Path, value: &impl Serialize) -> Result<()> {
    let next = beside(path, ".new");
    fs::write(&next, serde_json::to_vec(value)?)?;
    fs::rename(next, path)?;
    Ok(())
}

fn remove(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

pub(super) fn waits(path: &Path) -> bool {
    !busy() && beside(path, TOOK).exists()
}

fn database(path: &Path, profile: &str) -> PathBuf {
    path.with_file_name(format!("{profile}.sqlite3"))
}

fn start(path: &Path, slip: &Slip) -> Result<u64> {
    let bundle = beside(path, BUNDLE);
    let kept: Option<Slip> = read(&beside(path, SLIP))?;
    if kept.as_ref() == Some(slip) {
        let have = fs::metadata(&bundle).map(|now| now.len()).ok();
        if let Some(have) = have.filter(|have| *have <= slip.size) {
            return Ok(have);
        }
    }
    fs::write(&bundle, [])?;
    write(&beside(path, SLIP), slip)?;
    Ok(0)
}

fn fetch(path: &Path, slip: &Slip, mut give: impl FnMut(u64) -> Result<Value>) -> Result<()> {
    let mut at = start(path, slip)?;
    let mut bundle = fs::OpenOptions::new()
        .append(true)
        .open(beside(path, BUNDLE))?;
    while at < slip.size {
        let said = give(at)?;
        let piece = BASE64_STANDARD.decode(said["data"].as_str().unwrap_or_default())?;
        ensure!(!piece.is_empty(), BROKEN);
        bundle.write_all(&piece)?;
        at += piece.len() as u64;
        let mut now = held(&NOW);
        (now.got, now.size) = (at, slip.size);
    }
    Ok(())
}

fn drop_made(at: &Path) -> Result<()> {
    for end in ["", "-wal", "-shm"] {
        remove(&beside(at, end))?;
    }
    for end in ["sounds", "plugins"] {
        match fs::remove_dir_all(at.with_extension(end)) {
            Err(e) if e.kind() != ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
    }
    Ok(())
}

fn make(path: &Path, slip: &Slip, pc: &Pc) -> Result<Took> {
    let bundle = beside(path, BUNDLE);
    if !handover::matches(&bundle, slip)? {
        remove(&bundle)?;
        anyhow::bail!(BROKEN);
    }
    let profile = new_id();
    let at = database(path, &profile);
    let made = (|| {
        fs::rename(&bundle, &at)?;
        handover::unpack(&at, Place::Phone)?;
        let mut store = Store::open(&at)?;
        store.set_setting(PLUGIN_DIRS, None)?;
        store.set_setting(PC, Some(&json!(pc).to_string()))?;
        store.set_setting(SAVED, Some(&json!([pc]).to_string()))?;
        let services = settle_on_phone(&mut store).map_err(anyhow::Error::msg)?;
        let took = Took {
            profile,
            name: slip.name.clone(),
            hash: slip.hash.clone(),
            services,
        };
        write(&beside(path, TOOK), &took)?;
        Ok(took)
    })();
    if made.is_err() {
        drop_made(&at)?;
    }
    made
}

fn connection(login: &Login, took: &Took, catalog: &Value) -> Value {
    let service = took.services.get(&login.service).unwrap_or(&login.service);
    let mut rows = catalog.as_array().into_iter().flatten();
    let row = rows.find(|row| row["id"] == **service);
    let known = |key: &str| row.and_then(|row| row[key].as_str()).unwrap_or_default();
    let or = |own: &str, other: &str| if own.is_empty() { other } else { own }.to_owned();
    let url = or(&login.url, known("url"));
    let name = match login.chosen {
        true => took.profile.clone(),
        false => format!("option.{service}.{}", took.profile),
    };
    json!({
        "name": name, "endpoint": or(&url, services::PC), "provider": service,
        "model": or(&login.model, &or(known("model"), "default")),
        "token": login.key, "nickname": login.name,
    })
}

fn fits(row: &Value) -> bool {
    let mut link = row.clone();
    link["key"] = json!(row["token"].as_str().is_some_and(|key| !key.is_empty()));
    link["kind"] = json!("");
    let judge = serde_json::from_value::<Judge>(json!({"judge": "link", "link": link}));
    judge.is_ok_and(|judge| judge.run()["fault"] == "")
}

fn kept(path: &Path, took: &Took, keys: Keys) -> Result<Value> {
    let at = database(path, &took.profile);
    let catalog = services::listed(&Store::open(&at)?)?;
    let mut rows: Vec<Value> = keys
        .logins
        .iter()
        .map(|login| connection(login, took, &catalog))
        .collect();
    if !keys.plan.is_empty() {
        rows.push(json!({
            "name": format!("plan.{}", took.profile), "endpoint": RESPONSES_URL,
            "model": "ChatGPT", "token": keys.plan, "provider": "session",
        }));
    }
    if !keys.caldav.is_empty() {
        let list = json!({"op": "native", "action": "caldav", "command": "list"});
        let said: Value = serde_json::from_str(&Client::open(&at)?.call(&list.to_string()))?;
        for account in said["accounts"].as_array().into_iter().flatten() {
            let id = account["id"].as_str().unwrap_or_default();
            if let Some(password) = keys.caldav.get(id) {
                rows.push(json!({
                    "name": format!("caldav.{}.{id}", took.profile),
                    "endpoint": account["server"], "model": account["binding"], "token": password,
                }));
            }
        }
    }
    rows.retain(fits);
    let certs = keys.certs.into_iter().map(|(id, text)| {
        let name = format!("cert.{}.{id}", took.profile);
        json!({"name": name, "text": text})
    });
    Ok(json!({
        "profile": took.profile, "name": took.name, "connections": rows,
        "secrets": certs.collect::<Vec<_>>(),
    }))
}

fn seal(path: &Path, live: &Live, took: &Took) -> Result<Option<Value>> {
    let said = ask(live, "seal", json!({"hash": took.hash}), CHECKED)?;
    if said["again"] == true {
        drop_made(&database(path, &took.profile))?;
        remove(&beside(path, TOOK))?;
        return Ok(None);
    }
    let keys =
        serde_json::from_value(said["keys"].clone()).context(say!("PC の返事を読めません"))?;
    kept(path, took, keys).map(Some)
}

fn finish(path: &Path, live: &Live) -> Result<Option<Value>> {
    match read::<Took>(&beside(path, TOOK))? {
        Some(took) => seal(path, live, &took),
        None => Ok(None),
    }
}

fn take(path: &Path, live: &Live, pc: &Pc, turn: u64) -> Result<Value> {
    if let Some(done) = finish(path, live)? {
        return Ok(done);
    }
    for _ in 0..TRIES {
        going()?;
        let said = ask(live, "take", json!({"turn": turn}), CHECKED)?;
        let slip: Slip = serde_json::from_value(said["slip"].clone()).context(OLDER)?;
        ensure!(handover::opens(&slip), OLDER);
        fetch(path, &slip, |at| {
            going()?;
            ask(live, "give", json!({"at": at}), SENT)
        })?;
        let took = make(path, &slip, pc)?;
        if let Some(done) = seal(path, live, &took)? {
            return Ok(done);
        }
    }
    anyhow::bail!(malakt_words::tell(CHANGING))
}

fn tell(pc: &Pc, step: &str) {
    if let Ok(live) = live(&pc.id) {
        let _ = live.send(json!({"do": "hand", "step": step}));
    }
}

fn opened(path: &Path, secret: &str) -> Result<(Arc<Live>, Pc)> {
    let live = reach(&far::pc_of(path)?, secret)?;
    let mut pc = far::pc_of(path)?;
    pc.agents = live.agents().unwrap_or_default();
    Ok((live, pc))
}

impl Command {
    pub(crate) fn run(self, path: &Path) -> Result<Value> {
        match self {
            Self::Start { turn, secret, lock } => {
                ensure!(lock, NEEDS_LOCK);
                let _running = Running::start()?;
                let (live, pc) = opened(path, &secret)?;
                let done = take(path, &live, &pc, turn);
                if done.is_err() {
                    let stopped = super::hand::STOPS.load(Ordering::SeqCst);
                    tell(&pc, if stopped { "refuse" } else { "pause" });
                }
                done
            }
            Self::Finish { secret } => {
                let _running = Running::start()?;
                let (live, _) = opened(path, &secret)?;
                Ok(finish(path, &live)?.unwrap_or_else(|| json!({})))
            }
            Self::Refuse => {
                tell(&far::pc_of(path)?, "refuse");
                Ok(json!({}))
            }
            Self::Look => Ok(look()),
            Self::Stop => {
                stop();
                Ok(json!({}))
            }
            Self::Done => {
                for end in [TOOK, SLIP, BUNDLE] {
                    remove(&beside(path, end))?;
                }
                Ok(json!({}))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use malakt_core::TaskDraft;

    fn packed(folder: &Path) -> (Vec<u8>, Slip) {
        let from = folder.join("h3nd8w.sqlite3");
        let mut s = Store::open(&from).unwrap();
        s.create_task(None, &TaskDraft::titled("t8mz4q")).unwrap();
        drop(s);
        let out = folder.join("out");
        let slip = handover::pack(&from, &out, "k92cvb", &[]).unwrap().slip;
        (fs::read(out).unwrap(), slip)
    }

    #[test]
    fn a_cut_fetch_goes_on_from_where_it_stopped() {
        let dir = tempfile::tempdir().unwrap();
        let (data, slip) = packed(dir.path());
        let path = dir.path().join("pc-w5hk8d.sqlite3");
        let half = data.len() / 2;
        let cut = fetch(&path, &slip, |at| match at {
            0 => Ok(json!({"data": BASE64_STANDARD.encode(&data[..half])})),
            _ => anyhow::bail!("m5zx82"),
        });
        assert!(cut.is_err());
        let mut asked = Vec::new();
        fetch(&path, &slip, |at| {
            asked.push(at);
            Ok(json!({"data": BASE64_STANDARD.encode(&data[at as usize..])}))
        })
        .unwrap();
        assert_eq!(asked, [half as u64]);
        assert_eq!(fs::read(beside(&path, BUNDLE)).unwrap(), data);
    }

    #[test]
    fn a_profile_already_made_from_the_same_slip_is_received_again_from_the_start() {
        let dir = tempfile::tempdir().unwrap();
        let (data, slip) = packed(dir.path());
        let path = dir.path().join("pc-w5hk8d.sqlite3");
        let pc = json!({"id": "m5zx82", "name": "t4hz9w", "port": 1, "addresses": [], "added": 0});
        let pc: Pc = serde_json::from_value(pc).unwrap();
        let mut asked = Vec::new();
        for _ in 0..2 {
            fetch(&path, &slip, |at| {
                asked.push(at);
                Ok(json!({"data": BASE64_STANDARD.encode(&data[at as usize..])}))
            })
            .unwrap();
            assert_eq!(make(&path, &slip, &pc).unwrap().name, "k92cvb");
            assert!(!beside(&path, BUNDLE).exists());
        }
        assert_eq!(asked, [0, 0]);
    }

    #[test]
    fn keys_from_the_pc_are_named_for_the_new_profile() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pc-w5hk8d.sqlite3");
        let took = Took {
            profile: "z6qp3n".into(),
            name: "k92cvb".into(),
            hash: String::new(),
            services: [("custom-2".to_owned(), "custom".to_owned())].into(),
        };
        let login = |service: &str, url: &str, key: &str, chosen| Login {
            service: service.into(),
            url: url.into(),
            key: key.into(),
            chosen,
            ..Login::default()
        };
        let keys = Keys {
            logins: vec![
                login("claude", "", "r5vbn8qk", false),
                login("custom-2", "https://n4rj9w.example/v1", "h3nd8w", true),
            ],
            plan: "j2k4ng".into(),
            certs: [("m5zx82".to_owned(), "p5kw78".to_owned())].into(),
            ..Keys::default()
        };
        let said = kept(&path, &took, keys).unwrap();
        let row = |name: &str| {
            let rows = said["connections"].as_array().unwrap();
            rows.iter().find(|row| row["name"] == name).unwrap().clone()
        };
        let claude = row("option.claude.z6qp3n");
        assert_eq!(claude["endpoint"], services::CLAUDE);
        assert_eq!(claude["token"], "r5vbn8qk");
        let own = row("z6qp3n");
        assert_eq!(own["provider"], "custom");
        assert_eq!(own["endpoint"], "https://n4rj9w.example/v1");
        assert_eq!(row("plan.z6qp3n")["token"], "j2k4ng");
        assert_eq!(
            said["secrets"],
            json!([{"name": "cert.z6qp3n.m5zx82", "text": "p5kw78"}])
        );
    }

    #[test]
    fn a_profile_that_was_received_waits_to_be_finished() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pc-w5hk8d.sqlite3");
        assert!(!waits(&path));
        fs::write(beside(&path, TOOK), "{}").unwrap();
        assert!(waits(&path));
    }

    #[test]
    fn a_connection_with_an_address_that_cannot_be_used_is_left_on_the_pc() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pc-w5hk8d.sqlite3");
        let took = Took {
            profile: "z6qp3n".into(),
            name: "k92cvb".into(),
            hash: String::new(),
            services: [("custom-2".to_owned(), "custom".to_owned())].into(),
        };
        let keys = Keys {
            logins: vec![Login {
                service: "custom-2".into(),
                url: "ftp://n4rj9w.example/v1".into(),
                key: "h3nd8w".into(),
                chosen: true,
                ..Login::default()
            }],
            ..Keys::default()
        };
        let said = kept(&path, &took, keys).unwrap();
        assert_eq!(said["connections"], json!([]));
    }

    #[test]
    fn the_password_of_a_calendar_account_goes_with_the_new_profile() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pc-w5hk8d.sqlite3");
        let mut s = Store::open(database(&path, "z6qp3n")).unwrap();
        let url = "https://n4rj9w.example/dav/";
        let account = s.add_caldav_account(url, "h4n8wq", "", &[], &[]).unwrap();
        drop(s);
        let took = Took {
            profile: "z6qp3n".into(),
            name: "k92cvb".into(),
            hash: String::new(),
            services: Default::default(),
        };
        let keys = Keys {
            caldav: [(account.id.clone(), "p5kw78".to_owned())].into(),
            ..Keys::default()
        };
        let said = kept(&path, &took, keys).unwrap();
        assert_eq!(
            said["connections"],
            json!([{
                "name": format!("caldav.z6qp3n.{}", account.id),
                "endpoint": url, "model": "h4n8wq", "token": "p5kw78",
            }])
        );
    }
}
