use super::live::Live;
use super::{close, connect, held, Pc, LIVE};
use anyhow::{Context, Result};
use base64::prelude::{Engine, BASE64_STANDARD};
use malakt_core::feed::Have;
use malakt_core::handover::PC;
use malakt_core::Store;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const PIECE: usize = 1024 * 1024;
const LONG: Duration = Duration::from_secs(120);
const LOOK: Duration = Duration::from_secs(1);
const REST: Duration = Duration::from_secs(10);

#[derive(Debug, Deserialize)]
#[serde(tag = "feed", rename_all = "snake_case")]
pub(crate) enum Command {
    Open {
        secret: String,
        #[serde(default)]
        lock: bool,
    },
}

static FEEDING: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

fn pc_of(store: &Store) -> Result<Option<Pc>> {
    let pc = store.setting(PC)?;
    pc.map(|pc| serde_json::from_str(&pc).context("PC の情報を読めません"))
        .transpose()
}

impl Command {
    pub(crate) fn run(self, path: &Path) -> Result<Value> {
        let Self::Open { secret, lock } = self;
        let Some(pc) = pc_of(&Store::open(path)?)? else {
            return Ok(json!({}));
        };
        if !lock {
            close(&pc.id);
            return Ok(json!({}));
        }
        super::RESTING.store(false, std::sync::atomic::Ordering::SeqCst);
        connect(pc.clone(), &secret)?;
        if held(&FEEDING).insert(path.to_owned()) {
            let path = path.to_owned();
            std::thread::spawn(move || feed_while_wanted(&path, &pc.id));
        }
        Ok(json!({}))
    }
}

fn next_live(path: &Path, pc: &str) -> Option<Arc<Live>> {
    let mut feeding = held(&FEEDING);
    let live = held(&LIVE).get(pc).cloned();
    if live.is_none() {
        feeding.remove(path);
    }
    live
}

fn feed_while_wanted(path: &Path, pc: &str) {
    let mut had: Option<((u64, u64), Have)> = None;
    let mut seen = None;
    let mut store = None;
    while let Some(live) = next_live(path, pc) {
        let link = live.link();
        if !link.open() {
            (had, seen) = (None, None);
            live.news(link.revision, LOOK);
            continue;
        }
        let turn = (link.opened, link.asked);
        if had.as_ref().is_some_and(|(at, _)| *at != turn) {
            (had, seen) = (None, None);
        }
        let fed = feed(path, &live, turn, &mut store, &mut had, &mut seen);
        let wait = match fed {
            Ok(()) => LOOK,
            Err(e) => {
                eprintln!("PC に変更を送れませんでした: {e}");
                (had, seen) = (None, None);
                REST
            }
        };
        std::thread::sleep(wait);
    }
}

fn feed(
    path: &Path,
    live: &Live,
    turn: (u64, u64),
    store: &mut Option<Store>,
    had: &mut Option<((u64, u64), Have)>,
    seen: &mut Option<i64>,
) -> Result<()> {
    let store = match store {
        Some(store) => store,
        None => store.insert(Store::open(path)?),
    };
    let version = store.data_version()?;
    if *seen == Some(version) {
        return Ok(());
    }
    let have = match had {
        Some((_, have)) => have,
        None => {
            let mut said = live.long(step("begin"), LONG)?;
            let have = serde_json::from_value(said["have"].take())?;
            &mut had.insert((turn, have)).1
        }
    };
    while let Some(fed) = store.feed(have)? {
        send(live, &fed.packed)?;
        if !fed.more {
            break;
        }
    }
    live.long(step("done"), LONG)?;
    *seen = Some(version);
    Ok(())
}

fn step(step: &str) -> Value {
    json!({"do": "feed", "step": step})
}

fn send(live: &Live, packed: &[u8]) -> Result<()> {
    for (n, piece) in packed.chunks(PIECE).enumerate() {
        let mut ask = step("piece");
        ask["at"] = json!(n * PIECE);
        ask["data"] = json!(BASE64_STANDARD.encode(piece));
        live.long(ask, LONG)?;
    }
    live.long(step("take"), LONG)?;
    Ok(())
}
