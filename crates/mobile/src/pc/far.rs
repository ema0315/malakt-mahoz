use super::live::{Link, Live, Move};
use super::whose::{self, Whose};
use super::{connect, held, Pc, LIVE};
use crate::native::{self, as_desktop, chat::work::Answer, console};
use crate::screen::look::{home, CHECK, OWN_SCENE, SETTLE};
use crate::screen::pick::for_home;
use crate::{gh, Client};
use anyhow::{bail, ensure, Context, Result};
use base64::prelude::{Engine, BASE64_STANDARD};
use malakt_core::notice::HIDDEN_NOTICE;
use malakt_core::{new_id, now_ms, snapshot, Store};
use malakt_link::cookies::{merge, places, Base, Cookie};
use malakt_link::{Key, NEEDS_LOCK, PC_NEEDS_LOCK};
use malakt_screens::reach::{beside, carry, kind, Carry, Kind};
use malakt_words::{mark, say};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_secs(25);
const STEP: Duration = Duration::from_millis(200);
const COPY_EVERY: Duration = Duration::from_secs(10);
const AGAIN: Duration = Duration::from_secs(10);
const COPIES: usize = 3;
const LONG: Duration = Duration::from_secs(120);
const PIECE: usize = 4 * 1024 * 1024;
const UNREACHED: &str = mark!("PC につながっていないので、送れません");
const NOT_COPIED: &str = mark!("PC につながると開けます");
const VIEW_ONLY: &str = mark!("このプロファイルは閲覧のみです");
const SCENES: &str = ".scenes";
const HOME: &str = "data.sqlite3";
const NOT_HERE: &str = mark!("PC のプロファイルでは使えません");

#[derive(Debug, Clone, Copy)]
pub(crate) struct Away;

impl std::fmt::Display for Away {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(say!("PC につながっていないので、変更できません"))
    }
}

impl std::error::Error for Away {}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Shown {
    name: String,
    icon: Option<String>,
    tint: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Far {
    pc: Pc,
    #[serde(default)]
    shown: Shown,
    #[serde(default)]
    own: String,
    #[serde(default = "yes")]
    sync: bool,
    #[serde(default = "yes")]
    edit: bool,
    #[serde(default)]
    lock: bool,
    #[serde(default)]
    bare: bool,
    #[serde(default)]
    at: i64,
    #[serde(default)]
    token: String,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Deserialize)]
#[serde(tag = "far", rename_all = "snake_case")]
enum Command {
    Joined {
        pc: Pc,
    },
    Open {
        secret: String,
        #[serde(default)]
        lock: bool,
    },
    Info,
    Wait {
        #[serde(default)]
        after: u64,
    },
    Sync {
        secret: String,
    },
    Name {
        own: String,
        sync: bool,
    },
    Forget,
    CookiePlaces,
    Cookies {
        cookies: Vec<Cookie>,
        run: u64,
    },
    CookiesKept {
        base: Base,
        #[serde(default)]
        applied: Vec<Cookie>,
    },
}

const COOKIES: &str = ".cookies";
static WRITING: Mutex<()> = Mutex::new(());
static FILE: Mutex<()> = Mutex::new(());
static TAKING: Mutex<()> = Mutex::new(());
const LET_GO: Duration = Duration::from_secs(1);
static COPYING: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

pub fn profile_of(host: &Key) -> String {
    let id: String = host[..16]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("pc-{id}")
}

pub(crate) fn settings_of(path: &Path) -> PathBuf {
    match malakt_screens::reach::is_far(path) {
        true => path.with_file_name(HOME),
        false => path.to_owned(),
    }
}

fn saved(path: &Path) -> Result<Option<Far>> {
    let read = {
        let _one = held(&FILE);
        fs::read(beside(path, ".pc"))
    };
    match read {
        Ok(text) => Ok(Some(
            serde_json::from_slice(&text).context(say!("PC のプロファイルの情報を読めません"))?,
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).context(say!("PC のプロファイルの情報を読めません")),
    }
}

fn save(path: &Path, far: &Far) -> Result<()> {
    let at = beside(path, ".pc");
    let next = beside(path, ".pc.new");
    let text = serde_json::to_vec(far)?;
    let _one = held(&FILE);
    once_let_go(|| {
        fs::write(&next, &text)?;
        fs::rename(&next, &at)
    })?;
    Ok(())
}

fn once_let_go(mut write: impl FnMut() -> std::io::Result<()>) -> std::io::Result<()> {
    const HELD_BY_ANOTHER: [i32; 2] = [5, 32];
    let began = Instant::now();
    loop {
        match write() {
            Err(e)
                if e.raw_os_error()
                    .is_some_and(|code| HELD_BY_ANOTHER.contains(&code))
                    && began.elapsed() < LET_GO =>
            {
                std::thread::sleep(Duration::from_millis(10));
            }
            done => return done,
        }
    }
}

pub(super) fn kept(folder: &Path) -> Vec<Pc> {
    let all = fs::read_dir(folder).into_iter().flatten().flatten();
    let all = all.filter_map(|entry| {
        let name = entry.file_name().into_string().ok()?;
        let far = saved(&folder.join(name.strip_suffix(".pc")?)).ok()??;
        far.edit.then_some(far.pc)
    });
    let mut all: Vec<Pc> = all.collect();
    all.sort_by(|a, b| (&a.name, a.added).cmp(&(&b.name, b.added)));
    all
}

pub(super) fn pc_of(path: &Path) -> Result<Pc> {
    let far = saved(path)?.context(say!("PC のプロファイルがありません"))?;
    Ok(follow(path, far)?.pc)
}

pub(super) fn adopt(path: &Path, pc: Pc, name: &str, from: &Store) -> Result<()> {
    Command::Joined { pc }.run(path)?;
    snapshot::take(path, &from.snapshot(&mut snapshot::Sent::default())?)?;
    change(path, |far| {
        far.shown.name = name.to_owned();
        far.at = now_ms();
    })?;
    Ok(())
}

fn change(path: &Path, change: impl FnOnce(&mut Far)) -> Result<Far> {
    let _one = held(&WRITING);
    let mut far = saved(path)?.context(say!("PC のプロファイルがありません"))?;
    let before = far.clone();
    change(&mut far);
    if far != before {
        save(path, &far)?;
    }
    Ok(far)
}

fn live(far: &Far) -> Option<Arc<Live>> {
    held(&LIVE).get(&far.pc.id).cloned()
}

fn follow(path: &Path, far: Far) -> Result<Far> {
    let Some(live) = live(&far) else {
        return Ok(far);
    };
    let mut next = far.clone();
    if !take_link(&mut next, &live) || next == far {
        return Ok(far);
    }
    change(path, |far| {
        take_link(far, &live);
    })
}

fn take_link(far: &mut Far, live: &Live) -> bool {
    let link = live.link();
    if link.state != "open" {
        far.bare |= link.bare;
        return link.bare;
    }
    far.bare = false;
    far.edit = link.edit;
    if let Some((port, addresses)) = live.place() {
        (far.pc.port, far.pc.addresses) = (port, addresses);
    }
    if let Ok(shown) = serde_json::from_value::<Shown>(link.profile) {
        far.shown = shown;
    }
    true
}

fn signal(link: Option<&Link>) -> &'static str {
    match link {
        Some(link) if link.updating => "updating",
        Some(link) if link.open() && link.done => "synced",
        Some(link) if link.open() => "online",
        _ => "offline",
    }
}

fn told(signal: &str, state: &str, when: Option<&str>, edit: bool) -> String {
    let name = match signal {
        "updating" => say!("更新中"),
        "synced" => say!("同期完了"),
        "online" => say!("オンライン"),
        _ if state == "refused" => say!("PC で登録が取り消されました"),
        _ => say!("オフライン"),
    };
    let mut parts = vec![name.to_owned()];
    parts.extend(when.map(|when| say!("最終同期 {when}", when)));
    parts.extend((!edit).then(|| say!("閲覧のみ").to_owned()));
    parts.join("　")
}

fn info(path: &Path, far: Far) -> Result<Value> {
    let far = follow(path, far)?;
    let link = live(&far).map(|live| live.link());
    let open = link.as_ref().is_some_and(Link::open);
    let state = link.as_ref().map_or("closed", |link| link.state);
    let when = (far.at > 0).then(|| malakt_core::view::format_chat_time(far.at, now_ms()));
    let signal = signal(link.as_ref());
    Ok(json!({
        "revision": link.as_ref().map_or(0, |link| link.revision),
        "changes": link.as_ref().map_or(0, |link| link.changes),
        "state": state,
        "signal": signal,
        "told": told(signal, state, when.as_deref(), far.edit),
        "why": link.as_ref().map_or("", |link| &link.why),
        "open": open,
        "opened": link.as_ref().map_or(0, |link| link.opened),
        "edit": far.edit,
        "can": open && far.edit,
        "ties": link.as_ref().map_or(&Value::Null, |link| &link.ties),
        "autos": link.as_ref().map_or(&Value::Null, |link| &link.autos),
        "offer": link.as_ref().filter(|link| link.open()).map_or(&Value::Null, |link| &link.offer),
        "taking": super::take::waits(path),
        "pc": far.pc.name,
        "id": far.pc.id,
        "name": if far.sync || far.own.is_empty() { &far.shown.name } else { &far.own },
        "theirs": far.shown.name,
        "own": far.own,
        "sync": far.sync,
        "lock": far.lock,
        "bare": far.bare,
        "icon": far.shown.icon,
        "tint": far.shown.tint,
        "at": far.at,
        "when": when,
    }))
}

impl Command {
    fn run(self, path: &Path) -> Result<Value> {
        if let Self::Joined { pc } = self {
            let _one = held(&WRITING);
            let before = saved(path)?;
            let far = match before {
                Some(before) => Far { pc, ..before },
                None => Far {
                    shown: Shown {
                        name: pc.name.clone(),
                        ..Shown::default()
                    },
                    pc,
                    own: String::new(),
                    sync: true,
                    edit: true,
                    lock: true,
                    bare: false,
                    at: 0,
                    token: String::new(),
                },
            };
            save(path, &far)?;
            drop(_one);
            super::close(&far.pc.id);
            return info(path, far);
        }
        let far = saved(path)?.context(say!("PC のプロファイルがありません"))?;
        match self {
            Self::Joined { .. } | Self::Info => info(path, far),
            Self::Open { secret, lock } => {
                let far = change(path, |far| far.lock = lock)?;
                if !lock {
                    super::close(&far.pc.id);
                    return info(path, far);
                }
                super::RESTING.store(false, Ordering::SeqCst);
                connect(far.pc.clone(), &secret)?;
                keep_copying(path, &far);
                info(path, far)
            }
            Self::Wait { after } => {
                match live(&far) {
                    Some(live) => drop(live.news(after, POLL)),
                    None => std::thread::sleep(STEP),
                }
                info(path, far)
            }
            Self::Sync { secret } => {
                if far.lock {
                    sync(path, &far, &secret)?;
                }
                info(path, far)
            }
            Self::Name { own, sync } => {
                let own = own.trim().to_owned();
                ensure!(
                    sync || !own.is_empty(),
                    say!("プロファイルの名前を入力してください")
                );
                info(path, change(path, |far| (far.own, far.sync) = (own, sync))?)
            }
            Self::CookiePlaces => {
                let pc = pc_cookies(path, far)?;
                Ok(json!({"places": places(&pc.base, &pc.cookies)}))
            }
            Self::Cookies { cookies, run } => swap(path, far, &cookies, run),
            Self::CookiesKept { mut base, applied } => {
                base.keep_phone(&applied);
                keep_synced(path, &base)?;
                Ok(json!({}))
            }
            Self::Forget => {
                super::close(&far.pc.id);
                let _taking = held(&TAKING);
                let _one = held(&WRITING);
                for end in [".pc", COOKIES, "", "-wal", "-shm"] {
                    match fs::remove_file(beside(path, end)) {
                        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                        _ => {}
                    }
                }
                match fs::remove_dir_all(beside(path, SCENES)) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
                    _ => Ok(json!({})),
                }
            }
        }
    }
}

fn synced(path: &Path) -> Result<Base> {
    match fs::read(beside(path, COOKIES)) {
        Ok(text) => Ok(serde_json::from_slice(&text)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Base::default()),
        Err(e) => Err(e.into()),
    }
}

fn keep_synced(path: &Path, base: &Base) -> Result<()> {
    let next = beside(path, ".cookies.new");
    let text = serde_json::to_vec(base)?;
    once_let_go(|| {
        fs::write(&next, &text)?;
        fs::rename(&next, beside(path, COOKIES))
    })?;
    Ok(())
}

struct PcCookies {
    live: Arc<Live>,
    base: Base,
    cookies: Vec<Cookie>,
    run: u64,
}

fn pc_cookies(path: &Path, far: Far) -> Result<PcCookies> {
    ensure!(far.lock, NEEDS_LOCK);
    let far = follow(path, far)?;
    ensure!(far.edit, malakt_words::tell(VIEW_ONLY));
    let live = live(&far).context(Away)?;
    ensure!(live.link().open(), Away);
    let base = synced(path)?;
    let said = live.long(json!({"do": "cookies"}), LONG)?;
    let cookies = serde_json::from_value(said["cookies"].clone())?;
    let run = said["run"].as_u64().unwrap_or_default();
    Ok(PcCookies {
        live,
        base,
        cookies,
        run,
    })
}

fn swap(path: &Path, far: Far, cookies: &[Cookie], run: u64) -> Result<Value> {
    let pc = pc_cookies(path, far)?;
    let mut plan = merge(
        &pc.base,
        (cookies, run),
        (&pc.cookies, pc.run),
        now_ms() / 1000,
    );
    if !plan.pc.is_empty() {
        let said = pc.live.long(
            json!({"do": "cookies", "set": plan.pc.set, "delete": plan.pc.delete}),
            LONG,
        )?;
        let held: Vec<Cookie> = match said.get("cookies") {
            Some(cookies) => serde_json::from_value(cookies.clone())?,
            None => Vec::new(),
        };
        plan.base.keep_pc(&plan.pc.set, &held);
    }
    Ok(json!({"set": plan.phone.set, "delete": plan.phone.delete, "base": plan.base}))
}

fn sync(path: &Path, far: &Far, secret: &str) -> Result<()> {
    let tried = live(far).map_or(0, |live| live.link().tries);
    let refused = live(far).is_some_and(|live| live.link().state == "refused");
    if refused {
        super::close(&far.pc.id);
    }
    if live(far).is_none_or(|live| !live.link().open()) {
        super::RESTING.store(false, Ordering::SeqCst);
        connect(far.pc.clone(), secret)?;
        keep_copying(path, far);
    }
    let Some(live) = live(far) else {
        return Ok(());
    };
    let _moving = live.moves(Move::Press);
    let tried = if refused { 0 } else { tried };
    let until = Instant::now() + AGAIN;
    loop {
        let link = live.link();
        if link.open() {
            break;
        }
        let left = until.saturating_duration_since(Instant::now());
        if link.tries > tried || left.is_zero() || !live.news(link.revision, left) {
            return Ok(());
        }
    }
    for _ in 0..COPIES {
        match copy(path, &live) {
            Err(e) if live.link().open() => return Err(e),
            Err(_) => return Ok(()),
            Ok(()) if live.link().owed == live.link().copied => return Ok(()),
            Ok(()) => {}
        }
    }
    Ok(())
}

fn keep_copying(path: &Path, far: &Far) {
    let Some(live) = live(far) else {
        return;
    };
    if !held(&COPYING).insert(path.to_owned()) {
        return;
    }
    let path = path.to_owned();
    std::thread::spawn(move || copy_while_wanted(&path, live));
}

fn next_live(path: &Path) -> Option<Arc<Live>> {
    let mut copying = held(&COPYING);
    let next = saved(path).ok().flatten().and_then(|far| live(&far));
    if next.is_none() {
        copying.remove(path);
    }
    next
}

fn copy_while_wanted(path: &Path, mut live: Arc<Live>) {
    let mut was_open = false;
    let mut failed: Option<(u64, Instant)> = None;
    loop {
        let link = live.link();
        if link.open() || link.bare {
            let _ = change(path, |far| {
                take_link(far, &live);
            });
        }
        let rests = failed.is_some_and(|(at, when)| at == link.owed && when.elapsed() < POLL);
        if link.open() && link.owed > link.copied && !rests {
            match copy(path, &live) {
                Ok(()) => failed = None,
                Err(e) => {
                    eprintln!("PC のデータのコピーを取れませんでした: {e}");
                    failed = Some((link.owed, Instant::now()));
                }
            }
            was_open = true;
            std::thread::sleep(COPY_EVERY.min(Duration::from_millis(link.changes * 500)));
        } else if was_open && !link.open() {
            was_open = false;
            if link.owed == link.copied {
                let _ = change(path, |far| far.at = now_ms());
            }
        }
        if !live.news(link.revision, POLL) {
            match next_live(path) {
                Some(next) => (live, failed) = (next, None),
                None => return,
            }
        }
    }
}

fn fetch(live: &Live, file: &str, size: usize) -> Result<Vec<u8>> {
    let mut data = Vec::with_capacity(size);
    while data.len() < size {
        let said = live.ask(json!({"do": "get", "file": file, "at": data.len()}))?;
        let piece = said["data"].as_str().unwrap_or_default();
        let piece = BASE64_STANDARD.decode(piece)?;
        ensure!(!piece.is_empty(), say!("PC のファイルを読めませんでした"));
        data.extend(piece);
    }
    live.ask(json!({"do": "drop", "file": file}))?;
    Ok(data)
}

fn copy(path: &Path, live: &Arc<Live>) -> Result<()> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = held(&ONE);
    let _moving = live.moves(Move::Copy);
    let owed = live.link().owed;
    let have = saved(path)?.map(|far| far.token).unwrap_or_default();
    let said = live.long(json!({"do": "copy", "have": have}), LONG)?;
    let size = said["size"].as_u64().unwrap_or_default() as usize;
    let file = said["file"]
        .as_str()
        .context(say!("PC のデータのコピーを読めません"))?;
    let packed = fetch(live, file, size)?;
    let _taking = held(&TAKING);
    if saved(path)?.is_none() {
        return Ok(());
    }
    change(path, |far| far.token.clear())?;
    snapshot::take(path, &packed)?;
    let token = said["token"].as_str().unwrap_or_default().to_owned();
    change(path, |far| (far.token, far.at) = (token, now_ms()))?;
    live.copied(owed);
    Ok(())
}

fn put(live: &Live, path: &str) -> Result<Value> {
    let name = Path::new(path)
        .file_name()
        .context(say!("ファイルを開けません"))?;
    let file = new_id();
    let mut from = fs::File::open(path)?;
    let mut piece = vec![0; PIECE];
    loop {
        let mut filled = 0;
        while filled < PIECE {
            match from.read(&mut piece[filled..])? {
                0 => break,
                n => filled += n,
            }
        }
        live.ask(json!({
            "do": "put", "file": file, "data": BASE64_STANDARD.encode(&piece[..filled]),
        }))?;
        if filled < PIECE {
            return Ok(json!({"id": file, "name": name.to_string_lossy()}));
        }
    }
}

fn reads_notices(ask: &Value) -> bool {
    matches!(
        ask["act"].as_str(),
        Some("read_reports" | "read_notices" | "read_task" | "read_chat")
    )
}

fn ours(ask: &Value) -> bool {
    let is = |key: &str| ask[key].as_str().unwrap_or_default();
    match is("op") {
        "" => ask["tui"].is_string(),
        "screen" => is("view") == "reactions",
        "act" => {
            is("act") == "put" && ask["kind"] == "settings" && whose::key(is("key")) == Whose::Phone
        }
        _ => match is("action") {
            "models" | "local_servers" | "acp" | "agents_here" | "model_param" | "account"
            | "gh" | "shell" | "tui" | "page_menu" => true,
            "job" => matches!(is("command"), "release" | "release_auto" | "github"),
            _ => false,
        },
    }
}

fn at_home(path: &Path, input: &str) -> Result<Value> {
    let home = path.with_file_name(HOME);
    let said = serde_json::from_str::<Value>(&crate::answer(&home.to_string_lossy(), input, true))?;
    match said.get("error").and_then(Value::as_str) {
        Some(error) => bail!(error.to_owned()),
        None => Ok(said),
    }
}

fn look(path: &Path, far: Far, ask: Value, input: &str) -> Result<Value> {
    let copied = far.at > 0;
    let from = live(&far).filter(|live| live.link().open());
    let said = match pass(path, far, ask, input) {
        Ok(said) if said.get("error").is_none() => said,
        _ if copied => serde_json::from_str(&Client::open(path)?.call(input))?,
        _ => return at_home(path, input),
    };
    let mut said = for_this_home(with_scene(path, from.as_deref(), said));
    said["cards"] = at_home(path, input)?["cards"].clone();
    said["settle"] = json!(SETTLE);
    said["check"] = json!(CHECK);
    Ok(said)
}

fn for_this_home(mut look: Value) -> Value {
    let home = look["appIcon"]
        .as_str()
        .and_then(|icon| home(icon, look["appTint"].as_str()));
    look["homeIcon"] = json!(home);
    look
}

fn sorted_for_this_home(mut glyphs: Value) -> Value {
    let names = glyphs["icons"].as_array().into_iter().flatten();
    let home = for_home(&names.filter_map(Value::as_str).collect::<Vec<_>>());
    let home = json!(home);
    glyphs["home"] = home;
    glyphs
}

fn with_scene(path: &Path, live: Option<&Live>, mut look: Value) -> Value {
    let stamp = look["sceneAt"].take();
    let Some(scene) = look["scene"].as_str().map(str::to_owned) else {
        return look;
    };
    let Some(file) = scene.strip_prefix(OWN_SCENE) else {
        return look;
    };
    let folder = beside(path, SCENES);
    let name = file.rsplit(['/', '\\']).next().unwrap_or("scene");
    let start = format!("{:x}-", Sha256::digest(&scene));
    let kept = match stamp.as_str() {
        Some(stamp) => Some(folder.join(format!("{start}{stamp}"))),
        None => scenes_in(&folder)
            .filter(|kept| {
                kept.file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with(&start))
            })
            .max_by_key(|kept| kept.metadata().and_then(|now| now.modified()).ok()),
    };
    look["scene"] = Value::Null;
    if let Some(kept) = kept {
        let photo = kept.join(name);
        if !photo.exists() {
            if let Some(live) = live.filter(|_| stamp.is_string()) {
                if let Err(e) = keep_scene(live, &folder, &kept, name) {
                    eprintln!("PC の背景の画像を取れませんでした: {e}");
                }
            }
        }
        if photo.exists() {
            look["scene"] = json!(format!("{OWN_SCENE}{}", photo.display()));
        }
    }
    look
}

fn scenes_in(folder: &Path) -> impl Iterator<Item = PathBuf> {
    let all = fs::read_dir(folder).into_iter().flatten().flatten();
    all.map(|entry| entry.path())
}

fn keep_scene(live: &Live, folder: &Path, kept: &Path, name: &str) -> Result<()> {
    let said = live.long(json!({"do": "scene"}), LONG)?;
    let size = said["size"].as_u64().unwrap_or_default() as usize;
    let data = fetch(live, said["file"].as_str().unwrap_or_default(), size)?;
    let next = folder.join(new_id());
    fs::create_dir_all(&next)?;
    fs::write(next.join(name), data)?;
    match kept.exists() {
        true => fs::remove_dir_all(&next)?,
        false => fs::rename(&next, kept)?,
    }
    Ok(())
}

fn on_phone(path: &Path, mut base: Value) -> Result<Value> {
    let store = Store::open(path.with_file_name(HOME))?;
    let own = native::base(&store)?;
    base["autoLock"] = json!(malakt_core::lock::phone_auto_after(&store)?);
    let theirs = std::mem::replace(&mut base["jobs"], own["jobs"].clone());
    for name in ["auto", "watch", "due"] {
        base["jobs"][name] = theirs[name].clone();
    }
    for name in ["icon", "os", "browser", "links", "slack"] {
        base["jobs"][name] = json!(false);
    }
    base["arrange"] = json!(false);
    base["track"] = json!(false);
    Ok(base)
}

fn told_here(path: &Path, mut said: Value) -> Result<Value> {
    let store = Store::open(path.with_file_name(HOME))?;
    if native::hides_titles(&store)? {
        for alert in said["alerts"].as_array_mut().into_iter().flatten() {
            if alert["id"]
                .as_str()
                .is_some_and(|id| id.starts_with("clock-"))
            {
                continue;
            }
            alert["title"] = json!(malakt_words::tell(native::HIDDEN_ALERT));
        }
        for told in said["news"].as_array_mut().into_iter().flatten() {
            told["title"] = json!(malakt_words::tell(HIDDEN_NOTICE));
            told["body"] = json!("");
        }
    }
    Ok(said)
}

fn told_until(kept: Option<&str>) -> Result<(Value, Value)> {
    Ok(match kept.map(serde_json::from_str).transpose()? {
        Some(Value::Object(mut kept)) => (kept["at"].take(), kept["ids"].take()),
        at => (at.unwrap_or_default(), Value::Null),
    })
}

fn news(path: &Path, far: Far, mut ask: Value) -> Result<Value> {
    let mut home = Store::open(path.with_file_name(HOME))?;
    let key = format!("mobile.news.{}", far.pc.id);
    let before = home.setting(&key)?;
    (ask["after"], ask["told"]) = told_until(before.as_deref())?;
    let input = ask.to_string();
    let Ok(said) = pass(path, far, ask, &input) else {
        return Ok(json!({"news": []}));
    };
    let last = json!({"at": said["last"], "ids": said["told"]}).to_string();
    if before.as_ref() != Some(&last) {
        home.set_setting(&key, Some(&last))?;
    }
    told_here(path, said)
}

fn draw(path: &Path, far: Far, ask: Value, input: &str) -> Result<Value> {
    let mut own = at_home(path, input)?;
    let Ok(Value::Object(theirs)) = pass(path, far, ask, input) else {
        return Ok(own);
    };
    for (name, drawing) in theirs {
        own[&name] = drawing;
    }
    Ok(own)
}

fn typed(path: &Path, far: Far, ask: Value, input: &str) -> Result<Value> {
    let line = ask["line"].as_str().unwrap_or_default();
    let Some((first, rest)) = console::split(line) else {
        return pass(path, far, ask, input);
    };
    let mut here = ask.clone();
    here["line"] = json!(rest);
    here["values"][gh::PINNED] = json!(serde_json::to_string(&far.pc)?);
    if !first.is_empty() {
        ensure!(
            console::reaches(&first) == Some(false),
            say!("変更するコマンドは単独で実行してください")
        );
        let mut there = ask;
        there["line"] = json!(first);
        let input = there.to_string();
        here["input"] = pass(path, far, there, &input)?["output"].take();
        here["line"] = json!(format!("stdin | {rest}"));
    }
    at_home(path, &here.to_string())
}

fn asks_to_send(ask: &Value) -> bool {
    let asks = ask["action"] == "page_net" && ask["command"] == "ask";
    asks || native::page_net::sends(ask)
}

fn from_copy(path: &Path, far: &Far, input: &str) -> Result<Value> {
    let ask: Value = serde_json::from_str(input)?;
    ensure!(!asks_to_send(&ask), malakt_words::tell(UNREACHED));
    ensure!(!far.bare, PC_NEEDS_LOCK);
    ensure!(far.at > 0, malakt_words::tell(NOT_COPIED));
    let said: Value =
        as_desktop(|| anyhow::Ok(serde_json::from_str(&Client::open(path)?.call(input))?))?;
    match said.get("error").and_then(Value::as_str) {
        Some(error) => bail!(error.to_owned()),
        None => Ok(said),
    }
}

fn call(path: &Path, far: Far, ask: Value, input: &str) -> Result<Value> {
    if ours(&ask) {
        if ask["action"] == "shell" {
            let mut ask = ask;
            ask["task"] = Value::Null;
            return at_home(path, &ask.to_string());
        }
        return at_home(path, input);
    }
    let is = |key: &str| ask[key].as_str().unwrap_or_default().to_owned();
    match (is("op") + ":" + &is("view") + &is("act") + &is("action")).as_str() {
        "screen:settings" => {
            let own = at_home(path, input)?;
            if !far.edit {
                return Ok(whose::merged(&own, &Value::Null, &Value::Null));
            }
            std::thread::scope(|both| {
                let live = both.spawn(|| tell(&far, in_my_language(json!({"do": "live"}))));
                let theirs = pass(path, far.clone(), ask, input)?;
                let live = live.join().ok().and_then(Result::ok).unwrap_or_default();
                Ok(whose::merged(&own, &theirs, &live))
            })
        }
        "screen:look" => look(path, far, ask, input),
        "screen:glyphs" => Ok(sorted_for_this_home(pass(path, far, ask, input)?)),
        "screen:draw" => draw(path, far, ask, input),
        "screen:talk" => {
            let mut ask = ask;
            if let Some(until) = running_until(&far, &ask) {
                ask["until"] = until;
            }
            pass(path, far, ask, input)
        }
        "screen:base" => on_phone(path, pass(path, far, ask, input)?),
        "native:alerts" => told_here(path, pass(path, far, ask, input)?),
        "native:news" => news(path, far, ask),
        "native:console" => typed(path, far, ask, input),
        "native:usage" => {
            let look = json!({"bot": ask["bot"], "chat": ask["chat"], "usage": ask["how"]});
            Ok(json!({"usage": mind(path, far, look)?["usage"]}))
        }
        "native:continue_run" => {
            let mut said = tell(&far, json!({"do": "resume", "run": ask["run"]}))?;
            said["pc"] = json!(far.pc.id);
            Ok(said)
        }
        "native:sign_in" => {
            let mut said = tell(
                &far,
                json!({"do": "sign_in", "service": ask["service"], "bot": ask["bot"], "chat": ask["chat"]}),
            )?;
            said["pc"] = json!(far.pc.id);
            Ok(said)
        }
        "native:mcp" => tell(&far, http(ask)),
        "native:page_open" | "native:page_body" => {
            pass(path, far.clone(), ask, input).or_else(|_| from_copy(path, &far, input))
        }
        "native:page_net" if asks_to_send(&ask) => {
            let text = is("text");
            Ok(pass(path, far, ask, input)
                .unwrap_or_else(|e| native::page_net::failed(&text, format!("{e:#}"))))
        }
        "native:caldav" => caldav(path, far, ask, input),
        "native:job" if ask["command"] == "watch" => tell(&far, json!({"do": "check"})),
        "native:job" if ask["command"] == "pr" => {
            tell(&far, json!({"do": "read_pr", "task": ask["values"]["id"]}))
        }
        _ => pass(path, far, ask, input),
    }
}

fn http(mut ask: Value) -> Value {
    ask["do"] = json!("mcp");
    ask
}

fn caldav(path: &Path, far: Far, ask: Value, input: &str) -> Result<Value> {
    let state = match ask["command"].as_str() {
        Some("sync") => json!({"do": "ties", "sync": ask["values"]["id"]}),
        Some("list") => json!({"do": "ties"}),
        _ => return pass(path, far, ask, input),
    };
    let ties = tell(&far, state).ok();
    let mut list = ask;
    list["command"] = json!("list");
    let input = list.to_string();
    let mut said = pass(path, far, list, &input)?;
    let Some(ties) = ties else {
        return Ok(said);
    };
    said["fault"] = json!(ties["fault"].as_str().unwrap_or_default());
    for account in said["accounts"].as_array_mut().into_iter().flatten() {
        let id = account["id"].as_str().unwrap_or_default().to_owned();
        account["state"] = ties["states"][id].clone();
    }
    Ok(said)
}

struct Packed(PathBuf);

impl Drop for Packed {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn pass(path: &Path, far: Far, mut ask: Value, input: &str) -> Result<Value> {
    if ask["op"] == "act" && ask["act"] == "sweep" {
        return Ok(json!({}));
    }
    let action = ask["action"].as_str().unwrap_or_default().to_owned();
    match action.as_str() {
        "earlier" => return Ok(json!({"drafts": []})),
        "pc" => {
            return match ask["command"].as_str() {
                Some("join" | "joined" | "typing" | "cancel") => at_home(path, input),
                _ => command(far, &ask),
            };
        }
        "plugin" if ask["command"] == "module_path" => return at_home(path, input),
        "ask" => return say(path, far, &ask),
        "mind" => return mind(path, far, ask),
        "stop" => return tell(&far, json!({"do": "stop_chat", "chat": ask["id"]})),
        "steer" => {
            let say = json!({
                "do": "say", "steer": true, "chat": ask["id"], "bot": ask["bot"],
                "text": ask["text"], "mark": ask["mark"], "files": ask["files"],
            });
            return tell(&far, say);
        }
        "waiting" => {
            let act = json!({
                "do": "waiting", "chat": ask["id"], "at": ask["at"], "text": ask["text"],
                "act": ask["act"], "said": ask["said"],
            });
            return tell(&far, act);
        }
        _ => {}
    }
    let kind = kind(&ask).context(malakt_words::tell(NOT_HERE))?;
    let mut packed = None;
    if ask["action"] == "caldav" || ask["command"] == "install" {
        ask["path"] = ask["values"]["path"].take();
        if let Some(values) = ask["values"].as_object_mut() {
            values.remove("path");
        }
    }
    if ask["action"] == "plugin" {
        let root = ask["path"].as_str().map(Path::new).filter(|p| p.is_dir());
        if let Some(root) = root {
            let zip = Packed(beside(path, &format!(".{}.zip", malakt_core::new_id())));
            fs::write(&zip.0, crate::plugins::from_folder(root)?)?;
            ask["path"] = json!(zip.0);
            packed = Some(zip);
        }
    }
    let carried = carry(&ask);
    let far = follow(path, far)?;
    let live = live(&far).filter(|live| live.link().open());
    if reads_notices(&ask) && (live.is_none() || !far.edit) {
        return Ok(json!({}));
    }
    let Some(live) = live else {
        ensure!(kind == Kind::Read, Away);
        ensure!(carried.is_none(), malakt_words::tell(NOT_COPIED));
        return from_copy(path, &far, input);
    };
    ensure!(
        kind == Kind::Read || far.edit,
        malakt_words::tell(VIEW_ONLY)
    );
    let _moving = match kind {
        Kind::Write => Some(live.moves(Move::Write)),
        Kind::Read => carried.map(|_| live.moves(Move::Copy)),
    };
    let own = ask["path"].take();
    if let (Some(Carry::In), Some(own)) = (carried, own.as_str()) {
        ask["file"] = put(&live, own)?;
    }
    drop(packed);
    if ask["act"] == "put" && ask["key"] == "Scene" {
        let photo = ask["value"]
            .as_str()
            .and_then(|scene| scene.strip_prefix(OWN_SCENE));
        if let Some(photo) = photo.filter(|photo| Path::new(photo).is_file()) {
            ask["file"] = put(&live, photo)?;
        }
    }
    let answer = live.send(json!({
        "do": "call", "ask": ask, "lang": malakt_words::shown().code(),
    }));
    let answer = answer.and_then(|answer| Ok(answer.recv_timeout(LONG)?));
    let mut said = match answer {
        Ok(said) => said.map_err(anyhow::Error::msg)?,
        Err(_) if kind == Kind::Read && own.is_null() => return from_copy(path, &far, input),
        Err(_) => bail!(say!("PC との接続が切れて、結果を確認できません")),
    };
    if let Some(own) = own.as_str().filter(|_| said["file"].is_string()) {
        let size = said["size"].as_u64().unwrap_or_default() as usize;
        let data = fetch(&live, said["file"].as_str().unwrap_or_default(), size)?;
        fs::File::create_new(own)?.write_all(&data)?;
        return Ok(said["said"].take());
    }
    if let Some(calls) = said.get_mut("calls") {
        *calls = json!([]);
    }
    Ok(said)
}

fn command(far: Far, ask: &Value) -> Result<Value> {
    let state = live(&far).map_or("closed", |live| live.state());
    match ask["command"].as_str() {
        Some("list") if far.edit => {
            Ok(json!({"pcs": [{"id": far.pc.id, "name": far.pc.name, "state": state}]}))
        }
        Some("list") => Ok(json!({"pcs": []})),
        Some("open") => {
            connect(far.pc, ask["secret"].as_str().unwrap_or_default())?;
            Ok(json!({}))
        }
        _ => bail!(malakt_words::tell(NOT_HERE)),
    }
}

fn in_my_language(mut ask: Value) -> Value {
    ask["lang"] = json!(malakt_words::shown().code());
    ask
}

fn mind(path: &Path, far: Far, mut ask: Value) -> Result<Value> {
    let far = follow(path, far)?;
    let live = live(&far).context(Away)?;
    ensure!(live.link().open(), Away);
    let chooses = ["service", "model", "effort"]
        .iter()
        .any(|key| ask[*key].is_string())
        || ask["param"].is_object();
    ensure!(!chooses || far.edit, malakt_words::tell(VIEW_ONLY));
    let _moving = chooses.then(|| live.moves(Move::Write));
    let part = |key: &str| ask[key].as_str().unwrap_or_default();
    let place = format!("{}/{}", part("bot"), part("chat"));
    ask["do"] = json!("mind");
    let mut said = live.long(in_my_language(ask), LONG)?;
    if let Some(why) = said["fault"].as_str().filter(|why| !why.is_empty()) {
        said["fault"] = json!(say!("PC「{name}」: {why}", name = far.pc.name, why));
    }
    if said["rows"].is_object() {
        said["rows"] = whose::seated(&said["rows"], &place);
    }
    Ok(said)
}

fn tell(far: &Far, ask: Value) -> Result<Value> {
    asked(far, ask, far.edit)
}

fn read(far: &Far, ask: Value) -> Result<Value> {
    asked(far, ask, true)
}

fn asked(far: &Far, ask: Value, allowed: bool) -> Result<Value> {
    let live = live(far).context(Away)?;
    ensure!(live.link().open(), Away);
    ensure!(allowed, malakt_words::tell(VIEW_ONLY));
    let said = live.ask(ask)?;
    Ok(if said.is_object() { said } else { json!({}) })
}

fn running_until(far: &Far, ask: &Value) -> Option<Value> {
    let chat = ask["id"].as_str().filter(|_| ask["thread"].is_null())?;
    let said = read(far, json!({"do": "follow", "chat": chat, "peek": true})).ok()?;
    (said["running"] == true).then(|| said["until"].clone())
}

fn say(path: &Path, far: Far, ask: &Value) -> Result<Value> {
    let far = follow(path, far)?;
    let original = &ask["original"];
    let id = original["id"].as_str().context(say!("会話を開けません"))?;
    let live = live(&far).context(Away)?;
    let _talking = super::Talking::start();
    live.begin(id);
    let mut on = live.link().opened;
    let moving = live.moves(Move::Write);
    let edit = &original["edit"];
    let text = edit["text"].as_str().or(ask["values"]["message"].as_str());
    let said = match original["follow"] == true {
        true => read(&far, json!({"do": "follow", "chat": id})),
        false => tell(
            &far,
            json!({
                "do": "say", "again": original["again"], "edit": edit["at"], "seat": edit["seat"], "thread": original["thread"], "chat": id, "bot": original["bot"], "routine": original["routine"],
                "workspace": original["workspace"], "text": text, "files": original["files"],
            }),
        ),
    };
    drop(moving);
    if said.as_ref().is_ok_and(|said| said["running"] != false) {
        let until = said
            .as_ref()
            .map(|said| said["until"].clone())
            .unwrap_or_default();
        let mut checked = Instant::now();
        loop {
            let (revision, shown) = live.chat(id);
            if shown["running"] != true {
                break;
            }
            let link = live.link();
            ensure!(link.state != "refused", Away);
            let every = POLL / super::live::PACE.load(Ordering::Relaxed);
            let reopened = link.opened != on;
            if link.open() && (reopened || checked.elapsed() >= every) {
                checked = Instant::now();
                if let Ok(followed) = read(&far, json!({"do": "follow", "chat": id})) {
                    on = link.opened;
                    let moved = reopened
                        && original["thread"].is_null()
                        && !until.is_null()
                        && !followed["until"].is_null()
                        && followed["until"] != until;
                    if followed["running"] == false || moved {
                        break;
                    }
                }
            }
            if !live.news(revision.max(link.revision), every) {
                break;
            }
        }
    }
    live.end(id);
    said
}

pub fn request(path: &Path, input: &str) -> Option<Result<Value>> {
    if let Ok(command) = serde_json::from_str::<Command>(input) {
        return Some(command.run(path));
    }
    let far = match saved(path) {
        Ok(None) => return None,
        Ok(Some(far)) => far,
        Err(e) => return Some(Err(e)),
    };
    let ask: Value = match serde_json::from_str(input) {
        Ok(ask) => ask,
        Err(e) => return Some(Err(e.into())),
    };
    match ask["link"].as_str() {
        Some("rest" | "deaf") => None,
        _ if !far.lock && ask["op"] == "screen" && ask["view"] == "draw" => {
            Some(at_home(path, input))
        }
        _ if !far.lock => Some(Err(anyhow::anyhow!(NEEDS_LOCK))),
        Some("watch") => Some(Ok(watch(&far, &ask))),
        Some("decide") => Some(decide(&far, &ask)),
        Some(_) => None,
        None => Some(call(path, far, ask, input)),
    }
}

fn watch(far: &Far, ask: &Value) -> Value {
    let chat = ask["chat"].as_str().unwrap_or_default();
    let after = ask["after"].as_u64().unwrap_or_default();
    let until = Instant::now() + POLL;
    loop {
        let Some(live) = live(far) else {
            std::thread::sleep(STEP);
            return json!({"revision": 0, "running": false, "steps": [], "asks": null, "text": ""});
        };
        let link = live.link();
        let (revision, mut shown) = live.chat(chat);
        if revision > after || Instant::now() >= until {
            shown["revision"] = json!(revision);
            return shown;
        }
        live.news(link.revision, until - Instant::now());
    }
}

fn decide(far: &Far, ask: &Value) -> Result<Value> {
    serde_json::from_value::<Answer>(ask["answer"].clone())?;
    tell(
        far,
        json!({"do": "decide", "chat": ask["chat"], "ask": ask["ask"], "answer": ask["answer"]}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn a_file_held_by_another_program_is_written_once_it_is_let_go() {
        let mut tries = 0;
        once_let_go(|| {
            tries += 1;
            match tries {
                1 => Err(std::io::Error::from_raw_os_error(32)),
                2 => Err(std::io::Error::from_raw_os_error(5)),
                _ => Ok(()),
            }
        })
        .unwrap();
        assert_eq!(tries, 3);
        let mut tries = 0;
        let gone = once_let_go(|| {
            tries += 1;
            Err(std::io::ErrorKind::NotFound.into())
        });
        assert_eq!(gone.unwrap_err().kind(), std::io::ErrorKind::NotFound);
        assert_eq!(tries, 1);
    }

    fn asked_by_the_screens() -> BTreeSet<String> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let folders = ["android/src/main/kotlin/app/malakt/mobile", "ios"];
        let mut found = BTreeSet::new();
        for folder in folders {
            for file in fs::read_dir(root.join(folder)).unwrap() {
                let Ok(text) = fs::read_to_string(file.unwrap().path()) else {
                    continue;
                };
                for part in text.split("native(\"").skip(1) {
                    found.insert(part.split('"').next().unwrap().to_owned());
                }
            }
        }
        found
    }

    #[test]
    fn every_operation_of_the_screens_works_on_a_profile_of_the_pc() {
        let answered_apart = [
            "ask",
            "continue_run",
            "earlier",
            "mcp",
            "mind",
            "pc",
            "sign_in",
            "steer",
            "stop",
            "usage",
            "waiting",
        ];
        let done_by_the_pc_itself = ["answer", "arrange", "run_failed"];
        let on_another_profile = ["import"];
        let only_for_a_profile_of_the_phone = ["seat"];
        let drafts_of_an_old_version = ["resume"];
        let asked = asked_by_the_screens();
        assert!(asked.len() > 30, "{asked:?}");
        for action in asked {
            let ask = json!({"op": "native", "action": action, "command": "github", "line": "ls"});
            let known = kind(&ask).is_some()
                || ours(&ask)
                || answered_apart.contains(&action.as_str())
                || done_by_the_pc_itself.contains(&action.as_str())
                || on_another_profile.contains(&action.as_str())
                || only_for_a_profile_of_the_phone.contains(&action.as_str())
                || drafts_of_an_old_version.contains(&action.as_str());
            assert!(known, "{action}");
        }
    }

    #[test]
    fn a_phone_without_a_lock_draws_icons_and_reads_nothing_of_the_pc() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pc-q7xk2mvp.sqlite3");
        let kept = json!({
            "pc": {"id": "q7xk2mvp", "name": "t4hz9wqm", "port": 1, "addresses": [], "added": 1},
            "lock": false,
        });
        fs::write(beside(&path, ".pc"), kept.to_string()).unwrap();
        let ask = |ask: Value| request(&path, &ask.to_string()).unwrap();
        let names = ["lock", "fingerprint-pattern", "user"];
        let drawn = ask(json!({"op": "screen", "view": "draw", "names": names})).unwrap();
        for name in names {
            assert!(!drawn[name]["outlines"].as_array().unwrap().is_empty());
        }
        let refused = ask(json!({"op": "screen", "view": "list", "scope": "all"})).unwrap_err();
        assert_eq!(refused.to_string(), NEEDS_LOCK);
    }

    #[test]
    fn the_synced_state_of_cookies_is_read_back_as_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pc-q7xk2mvp.sqlite3");
        assert_eq!(synced(&path).unwrap(), Base::default());
        assert!(!beside(&path, COOKIES).exists());
        let cookie = Cookie {
            name: "q7xk".into(),
            value: "k3f9".into(),
            domain: "q7xk2mvp.example".into(),
            path: "/".into(),
            ..Cookie::default()
        };
        let base = merge(&Base::default(), (&[cookie], 1), (&[], 2), 0).base;
        keep_synced(&path, &base).unwrap();
        let written = fs::read(beside(&path, COOKIES)).unwrap();
        assert_eq!(synced(&path).unwrap(), base);
        assert_eq!(fs::read(beside(&path, COOKIES)).unwrap(), written);
    }

    #[test]
    fn a_kept_time_of_the_news_is_read_in_the_earlier_form_too() {
        let read = |kept: Option<&str>| told_until(kept).unwrap();
        assert_eq!(read(None), (Value::Null, Value::Null));
        assert_eq!(
            read(Some("1738261904573")),
            (json!(1738261904573_i64), Value::Null)
        );
        assert_eq!(
            read(Some(r#"{"at":1738261904573,"ids":["q7xk2mvp"]}"#)),
            (json!(1738261904573_i64), json!(["q7xk2mvp"]))
        );
    }

    #[test]
    fn the_news_reach_a_phone_that_only_knows_the_time() {
        let mut s = Store::open_in_memory().unwrap();
        for text in ["m2vx8rjd", "h5pk7qse"] {
            s.add_bot_check_in_notice(text, "", "q7xk2mvp", text)
                .unwrap();
        }
        let taken = s.take_notices().unwrap();
        let (first, last) = (taken[0].created_at, taken[1].created_at);
        let mut ask = |after: Value, told: Value| {
            let ask = json!({"action": "news", "after": after, "told": told});
            let action: native::Action = serde_json::from_value(ask).unwrap();
            as_desktop(|| action.run(&mut s)).unwrap()
        };
        let all = ask(json!(first - 1), Value::Null);
        assert_eq!(all["news"].as_array().unwrap().len(), 2);
        assert_eq!(all["last"], last);
        let none = ask(json!(last), Value::Null);
        assert_eq!(
            (&none["news"], &none["last"], &none["told"]),
            (&json!([]), &json!(last), &Value::Null)
        );
        assert_eq!(ask(json!(last), all["told"].clone())["news"], json!([]));
        assert_eq!(
            ask(json!(last), json!([taken[0].id]))["news"][0]["title"],
            "h5pk7qse"
        );
    }

    #[test]
    fn an_older_pc_still_changes_the_icon_on_the_home_screen_of_the_phone() {
        let teal = malakt_core::palette::tint("teal");
        let look = for_this_home(json!({"appIcon": "star", "appTint": teal}));
        assert_eq!(look["homeIcon"], "home_star_teal");
        let look = for_this_home(json!({"appIcon": "star", "appTint": null}));
        assert_eq!(look["homeIcon"], "home_star_standard");
        let look = for_this_home(json!({"appIcon": null, "appTint": null}));
        assert_eq!(look["homeIcon"], Value::Null);
        let glyphs = sorted_for_this_home(json!({"icons": ["star", "cat", "flag"]}));
        assert_eq!(glyphs["home"], json!(["star", "flag"]));
    }

    fn copied_profile(dir: &Path) -> (PathBuf, Far) {
        let path = dir.join("pc-q7xk2mvp.sqlite3");
        let kept = json!({
            "pc": {"id": "q7xk2mvp", "name": "t4hz9wqm", "port": 1, "addresses": [], "added": 1},
            "lock": true, "at": 1,
        });
        fs::write(beside(&path, ".pc"), kept.to_string()).unwrap();
        let mut s = Store::open(&path).unwrap();
        s.add_task_in(None, "吾輩は猫である。").unwrap();
        let far = saved(&path).unwrap().unwrap();
        (path, far)
    }

    #[test]
    fn the_phone_answers_by_itself_only_what_belongs_to_it() {
        let put = |kind: &str, key: &str, act: &str| json!({"op": "act", "act": act, "kind": kind, "key": key});
        let phone = native::settings_key("AutoLock");
        for ask in [
            json!({"tui": "k3vn8rtc"}),
            json!({"op": "screen", "view": "reactions"}),
            put("settings", phone, "put"),
            json!({"op": "native", "action": "models"}),
            json!({"op": "native", "action": "job", "command": "github"}),
        ] {
            assert!(ours(&ask), "{ask}");
        }
        for ask in [
            json!({"op": "screen", "view": "list"}),
            put("settings", phone, "delete"),
            put("task", phone, "put"),
            put("settings", "density", "put"),
            json!({"op": "native", "action": "job", "command": "watch"}),
        ] {
            assert!(!ours(&ask), "{ask}");
        }
    }

    #[test]
    fn without_the_pc_the_copy_is_read_and_reading_news_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (path, far) = copied_profile(dir.path());
        let list = json!({"op": "screen", "view": "list", "scope": "all"});
        let said = from_copy(&path, &far, &list.to_string()).unwrap();
        assert!(said.to_string().contains("吾輩は猫である。"), "{said}");
        let read = json!({"op": "act", "act": "read_task", "id": "w4n9zt"});
        let said = pass(&path, far, read.clone(), &read.to_string()).unwrap();
        assert_eq!(said, json!({}));
    }

    #[test]
    fn a_page_asks_to_send_by_asking_leave_or_by_fetching() {
        for command in ["ask", "fetch"] {
            let ask = json!({"action": "page_net", "command": command});
            assert!(asks_to_send(&ask), "{ask}");
        }
        assert!(!asks_to_send(
            &json!({"action": "page_net", "command": "look"})
        ));
    }
}
