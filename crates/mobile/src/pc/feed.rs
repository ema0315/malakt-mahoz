use super::live::{Link, Live};
use super::{close, connect, held, Pc, LIVE};
use anyhow::{ensure, Context, Result};
use base64::prelude::{Engine, BASE64_STANDARD};
use malakt_core::edits::{self, Called};
use malakt_core::feed::Have;
use malakt_core::handover::PC;
use malakt_core::Store;
use malakt_words::say;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const PIECE: usize = 1024 * 1024;
const LONG: Duration = Duration::from_secs(120);
const LOOK: Duration = Duration::from_secs(1);
const POLL: Duration = Duration::from_secs(25);
const REST: Duration = Duration::from_secs(10);

#[derive(Debug, Deserialize)]
#[serde(tag = "feed", rename_all = "snake_case")]
pub(crate) enum Command {
    Open {
        secret: String,
        #[serde(default)]
        lock: bool,
    },
    Wait {
        #[serde(default)]
        after: u64,
        #[serde(default)]
        took: u64,
    },
}

static FEEDING: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

fn pc_of(store: &Store) -> Result<Option<Pc>> {
    let pc = store.setting(PC)?;
    pc.map(|pc| serde_json::from_str(&pc).context(say!("PC の情報を読めません")))
        .transpose()
}

impl Command {
    pub(crate) fn run(self, path: &Path) -> Result<Value> {
        let (secret, lock) = match self {
            Self::Wait { after, took } => return Ok(WROTE.wait(path, after, took, POLL)),
            Self::Open { secret, lock } => (secret, lock),
        };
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

#[derive(Default)]
struct Fed {
    had: Option<((u64, u64), Have)>,
    edits: bool,
    edited: u64,
    seen: Option<i64>,
}

impl Fed {
    fn forget(&mut self) {
        *self = Self::default();
    }
}

fn feed_while_wanted(path: &Path, pc: &str) {
    let mut fed = Fed::default();
    let mut store = None;
    while let Some(live) = next_live(path, pc) {
        let link = live.link();
        if !link.open() {
            fed.forget();
            live.news(link.revision, LOOK);
            continue;
        }
        let turn = (link.opened, link.asked);
        if fed.had.as_ref().is_some_and(|(at, _)| *at != turn) {
            fed.forget();
        }
        match feed(path, &live, &link, &mut store, &mut fed) {
            Ok(()) => rest_until_asked(&live, &link),
            Err(e) => {
                eprintln!("PC と同期できませんでした: {e}");
                fed.forget();
                std::thread::sleep(REST);
            }
        }
    }
}

fn rest_until_asked(live: &Live, before: &Link) {
    let until = Instant::now() + LOOK;
    let mut link = live.link();
    while (link.opened, link.asked, link.edited) == (before.opened, before.asked, before.edited) {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() || !live.news(link.revision, left) {
            break;
        }
        link = live.link();
    }
}

fn feed(
    path: &Path,
    live: &Live,
    link: &Link,
    store: &mut Option<Store>,
    fed: &mut Fed,
) -> Result<()> {
    let store = match store {
        Some(store) => store,
        None => store.insert(Store::open(path)?),
    };
    let known = fed.had.is_some();
    let edited = fed.edits && fed.edited != link.edited;
    if known && !edited && fed.seen == Some(store.data_version()?) {
        return Ok(());
    }
    if !known {
        let mut ask = step("begin");
        ask["edits"] = json!(true);
        ask["form"] = json!(edits::FORM);
        let mut said = live.long(ask, LONG)?;
        let have = serde_json::from_value(said["have"].take())?;
        fed.edits = said["edits"] == true;
        fed.had = Some(((link.opened, link.asked), have));
    }
    let (_, have) = fed
        .had
        .as_mut()
        .context(say!("PC の同期の状態がありません"))?;
    if fed.edits && (!known || edited) {
        take_edits(path, live, have)?;
        fed.edited = link.edited;
    }
    let version = store.data_version()?;
    while let Some(sent) = store.feed(have)? {
        send(live, &sent.packed)?;
        if !sent.more {
            break;
        }
    }
    live.long(step("done"), LONG)?;
    fed.seen = Some(version);
    Ok(())
}

fn take_edits(path: &Path, live: &Live, have: &mut Have) -> Result<()> {
    let mut ask = step("edits");
    loop {
        let said = live.long(ask, LONG)?;
        let Some(batch) = said["batch"].as_str() else {
            return Ok(());
        };
        let size = said["size"].as_u64().unwrap_or_default() as usize;
        let mut packed = Vec::with_capacity(size);
        while packed.len() < size {
            let mut ask = step("edit");
            ask["at"] = json!(packed.len());
            let said = live.long(ask, LONG)?;
            let piece = BASE64_STANDARD.decode(said["data"].as_str().unwrap_or_default())?;
            ensure!(!piece.is_empty(), say!("PC の変更を受け取れません"));
            packed.extend(piece);
        }
        ask = step("edits");
        ask["heard"] = json!(batch);
        match edits::apply(path, batch, &packed, have) {
            Ok(called) => WROTE.told(path, called),
            Err(e) if e.busy() => return Err(e.into()),
            Err(e) => {
                let mut ask = step("edits");
                ask["refused"] = json!(e.to_string());
                live.long(ask, LONG)?;
                return Ok(());
            }
        }
    }
}

#[derive(Default)]
struct News {
    at: u64,
    called: Vec<Call>,
}

#[derive(Clone, Serialize)]
struct Call {
    at: u64,
    #[serde(flatten)]
    called: Called,
}

struct Wrote {
    news: Mutex<BTreeMap<PathBuf, News>>,
    more: Condvar,
}

static WROTE: Wrote = Wrote {
    news: Mutex::new(BTreeMap::new()),
    more: Condvar::new(),
};

impl Wrote {
    fn told(&self, path: &Path, called: Vec<Called>) {
        let mut news = held(&self.news);
        let one = news.entry(path.to_owned()).or_default();
        one.at += 1;
        let at = one.at;
        one.called
            .extend(called.into_iter().map(|called| Call { at, called }));
        self.more.notify_all();
    }

    fn wait(&self, path: &Path, after: u64, took: u64, most: Duration) -> Value {
        let mut news = held(&self.news);
        if let Some(one) = news.get_mut(path) {
            one.called.retain(|call| call.at > took);
        }
        let quiet = |news: &mut BTreeMap<PathBuf, News>| {
            news.get(path)
                .is_none_or(|one| one.at <= after && one.called.is_empty())
        };
        let waited = self.more.wait_timeout_while(news, most, quiet);
        let mut news = waited.unwrap_or_else(|e| e.into_inner()).0;
        let one = news.entry(path.to_owned()).or_default();
        json!({"at": one.at, "called": one.called})
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_screen_hears_of_the_changes_of_the_pc_and_of_each_call_until_it_took_it() {
        let path = Path::new("t8mz4q.sqlite3");
        let call = |comment: &str| Called {
            task: "w5hk8d".into(),
            comment: comment.into(),
            bot: "h3nd8w".into(),
        };
        let told = |at: u64, comment: &str| json!({"at": at, "task": "w5hk8d", "comment": comment, "bot": "h3nd8w"});
        let wait = |after, took| WROTE.wait(path, after, took, Duration::ZERO);
        WROTE.told(path, vec![call("m5zx82")]);
        let first = json!({"at": 1, "called": [told(1, "m5zx82")]});
        assert_eq!(wait(0, 0), first);
        assert_eq!(wait(0, 0), first);
        WROTE.told(path, vec![call("n4rj9w")]);
        assert_eq!(wait(1, 1), json!({"at": 2, "called": [told(2, "n4rj9w")]}));
        assert_eq!(wait(2, 2), json!({"at": 2, "called": []}));
        let most = Duration::from_millis(200);
        let began = Instant::now();
        WROTE.wait(path, 2, 2, most);
        assert!(began.elapsed() >= most);
    }
}
