use std::collections::HashSet;
use std::fs;
use std::io::{Seek, SeekFrom, Write};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::prelude::{Engine, BASE64_STANDARD};
use gpui_kit::*;
use malakt_ai::keys::{KeyStore, KeychainOf};
use malakt_ai::moved::{settle, Login};
use malakt_core::handover::{self, Place, Slip};
use malakt_core::home::{database_in, dir_in, key_service_of, valid_id};
use malakt_core::phones::Phone;
use malakt_core::{lock, Store};
use malakt_link::host::{free_port, port_for, Line};
use malakt_link::{key_text, Keys};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::{held, pc_name, Remote, OUTSIDE, PORT, SECRET_WHAT, SLOT};
use crate::db;
use crate::profiles;

const FOLDER: &str = "receiving";
const BUNDLE: &str = "bundle";
const SLIP: &str = "slip.json";
const MADE: &str = "made.json";
const PC_LOCKED: &str = "PC のアプリのロックを解除してください";
const NOT_ASKED: &str = "移譲を始め直してください";
const REFUSED: &str = "PC で「いいえ」が選ばれました";
const BUSY: &str = "PC はほかのプロファイルを受け取っています";
const PASSED: &str = "このプロファイルはもう移譲されています";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Handing {
    pub phone: String,
    pub profile: String,
    pub asked: u64,
    pub got: Option<u8>,
}

pub struct Rings(pub Arc<dyn Fn(&str) -> Arc<dyn KeyStore> + Send + Sync>);

impl Global for Rings {}

#[derive(Default)]
pub(super) struct Hand {
    waiting: Option<(Line, Value, Slip)>,
    allowed: HashSet<(String, String)>,
    device: Option<(String, u64)>,
    turn: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Made {
    hash: String,
    term: i64,
    name: String,
    profile: String,
    pc: Value,
    #[serde(default)]
    done: bool,
}

struct Desk {
    base: PathBuf,
    phone: Phone,
    outside: bool,
    addresses: Vec<IpAddr>,
    ring: Arc<dyn Fn(&str) -> Arc<dyn KeyStore> + Send + Sync>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Keyring {
    logins: Vec<Login>,
    entries: Vec<(String, String)>,
}

fn fault(what: &str) -> impl Fn(std::io::Error) -> String + '_ {
    move |e| format!("{what}ませんでした: {e}")
}

fn read<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

fn write(path: &Path, value: &impl Serialize) -> Result<(), String> {
    let next = path.with_extension("new");
    let text = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    fs::write(&next, text)
        .and_then(|()| fs::rename(&next, path))
        .map_err(fault("受け取りの状態を保存でき"))
}

fn begin(folder: &Path, slip: &Slip) -> Result<u64, String> {
    let bundle = folder.join(BUNDLE);
    let kept: Option<Slip> = read(&folder.join(SLIP));
    if kept.as_ref() == Some(slip) {
        let have = fs::metadata(&bundle).map_or(0, |now| now.len());
        if have <= slip.size {
            return Ok(have);
        }
    }
    let keep = fault("受け取るデータの置き場所を作れ");
    fs::create_dir_all(folder).map_err(&keep)?;
    fs::write(&bundle, []).map_err(&keep)?;
    write(&folder.join(SLIP), slip)?;
    Ok(0)
}

fn piece(folder: &Path, at: u64, data: &str) -> Result<u64, String> {
    let data = BASE64_STANDARD.decode(data).map_err(|e| e.to_string())?;
    let keep = fault("受け取ったデータを保存でき");
    let mut bundle = fs::OpenOptions::new()
        .write(true)
        .open(folder.join(BUNDLE))
        .map_err(&keep)?;
    let have = bundle.metadata().map_err(&keep)?.len();
    if at > have {
        return Err(NOT_ASKED.into());
    }
    bundle.set_len(at).map_err(&keep)?;
    bundle.seek(SeekFrom::Start(at)).map_err(&keep)?;
    bundle.write_all(&data).map_err(&keep)?;
    Ok(at + data.len() as u64)
}

fn make(folder: &Path, desk: &Desk, keys: Keyring) -> Result<Value, String> {
    let slip: Slip = read(&folder.join(SLIP)).ok_or(NOT_ASKED)?;
    let before: Option<Made> = read(&folder.join(MADE));
    if let Some(before) = before {
        if before.hash == slip.hash && dir_in(&desk.base, &before.profile).exists() {
            return Ok(before.pc);
        }
        let listed = profiles::read(&desk.base)?;
        if valid_id(&before.profile) && !listed.iter().any(|one| one.id == before.profile) {
            let _ = fs::remove_dir_all(dir_in(&desk.base, &before.profile));
        }
    }
    let bundle = folder.join(BUNDLE);
    let same = handover::matches(&bundle, &slip).map_err(|e| e.to_string())?;
    if !same {
        fs::write(&bundle, []).map_err(fault("受け取ったデータを消せ"))?;
        return Err(handover::BROKEN.into());
    }
    let profile = malakt_core::new_id();
    let dir = dir_in(&desk.base, &profile);
    let made = fill(&dir, &bundle, &slip, desk, keys, &profile).and_then(|pc| {
        let made = Made {
            hash: slip.hash.clone(),
            term: slip.term,
            name: slip.name.clone(),
            profile: profile.clone(),
            pc: pc.clone(),
            done: false,
        };
        write(&folder.join(MADE), &made)?;
        Ok(pc)
    });
    if made.is_err() {
        let _ = fs::remove_dir_all(&dir);
    }
    made
}

fn fill(
    dir: &Path,
    bundle: &Path,
    slip: &Slip,
    desk: &Desk,
    keys: Keyring,
    profile: &str,
) -> Result<Value, String> {
    let at = database_in(&desk.base, profile);
    fs::create_dir_all(dir)
        .and_then(|()| fs::copy(bundle, &at))
        .map_err(fault("プロファイルを作れ"))?;
    let said = |e: malakt_core::Error| e.to_string();
    handover::unpack(&at, Place::Pc).map_err(said)?;
    let mut store = Store::open(&at).map_err(said)?;
    let plugins = at.with_extension("plugins");
    if plugins.is_dir() {
        let dirs = json!([plugins.to_string_lossy()]).to_string();
        store
            .set_setting(malakt_plugins::SETTING_DIRS, Some(&dirs))
            .map_err(said)?;
    }
    let ring = (desk.ring)(&key_service_of(profile));
    for (name, value) in settle(&mut store, &keys.logins)?
        .into_iter()
        .chain(keys.entries)
    {
        ring.write(&name, "移譲したプロファイルの鍵", &value)?;
    }
    let slot = malakt_core::new_id();
    let link = Keys::generate().map_err(|e| e.to_string())?;
    ring.write(&format!("phone-link-{slot}"), SECRET_WHAT, &link.text())?;
    let port = free_port(port_for(&slot), || desk.addresses.clone())
        .ok_or("スマホの接続に使えるポートがありません")?;
    lock::enable(&mut store).map_err(said)?;
    store.set_setting(SLOT, Some(&slot)).map_err(said)?;
    let port_text = port.to_string();
    store.set_setting(PORT, Some(&port_text)).map_err(said)?;
    let outside = desk.outside.then_some("1");
    store.set_setting(OUTSIDE, outside).map_err(said)?;
    store
        .add_phone(&desk.phone.name, &desk.phone.public_key, true)
        .map_err(said)?;
    debug_assert_eq!(handover::term(&store).ok(), Some(slip.term));
    Ok(json!({
        "id": key_text(&link.public), "port": port, "addresses": desk.addresses, "name": pc_name(),
    }))
}

fn adopt(base: &Path, made: &Made, phone: &str) -> Result<(), String> {
    let listed = profiles::read(base)?;
    let taken = listed.iter().any(|one| one.label() == made.name);
    let name = match taken {
        true => format!("{} ({phone})", made.name),
        false => made.name.clone(),
    };
    profiles::take_in(base, &made.profile, &name)
}

impl Remote {
    fn receiving(&self, id: &str, cx: &App) -> Result<PathBuf, String> {
        if !valid_id(id) {
            return Err(NOT_ASKED.into());
        }
        Ok(profiles::global(cx).base.join(FOLDER).join(id))
    }

    pub(super) fn phone(&self, line: &Line) -> Option<Phone> {
        let known = held(&self.known);
        known.iter().find(|phone| phone.id == line.device).cloned()
    }

    pub(super) fn hand(&mut self, line: Line, ask: Value, cx: &mut Context<Self>) {
        if let Err(why) = self.hand_step(&line, &ask, cx) {
            line.answer(&ask, Err(why));
        }
    }

    fn hand_step(
        &mut self,
        line: &Line,
        ask: &Value,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let phone = self.phone(line).ok_or(NOT_ASKED)?;
        if ask["step"] == "begin" {
            let slip: Slip =
                serde_json::from_value(ask["slip"].clone()).map_err(|_| handover::OLDER)?;
            return self.hand_begin(line, ask, slip, phone, cx);
        }
        if ask["step"] == "stop" {
            self.hand_left(line.id);
            line.answer(ask, Ok(json!({})));
            cx.notify();
            return Ok(());
        }
        let id = ask["profile"].as_str().ok_or(NOT_ASKED)?.to_owned();
        let folder = self.receiving(&id, cx)?;
        if ask["step"] == "commit" {
            let answer = self.hand_commit(&folder, &phone, ask, cx);
            line.answer(ask, answer);
            return Ok(());
        }
        if !self
            .hand
            .allowed
            .contains(&(line.device.clone(), id.clone()))
        {
            return Err(NOT_ASKED.into());
        }
        let (line, ask) = (line.clone(), ask.clone());
        match ask["step"].as_str() {
            Some("piece") => {
                let at = ask["at"].as_u64().ok_or(NOT_ASKED)?;
                if let Some(handing) = &mut self.door.handing {
                    let size = ask["size"].as_u64().unwrap_or(0).max(1);
                    handing.got = Some((at.min(size) * 100 / size) as u8);
                    cx.notify();
                }
                std::thread::spawn(move || {
                    let have = piece(&folder, at, ask["data"].as_str().unwrap_or_default());
                    line.answer(&ask, have.map(|have| json!({"have": have})));
                });
            }
            Some("ready") => {
                let ring = cx.try_global::<Rings>().map(|rings| rings.0.clone());
                let desk = Desk {
                    base: profiles::global(cx).base.clone(),
                    phone,
                    outside: self.door.outside,
                    addresses: (self.find)(self.door.outside),
                    ring: ring.unwrap_or_else(|| {
                        Arc::new(|service| Arc::new(KeychainOf(service.to_owned())))
                    }),
                };
                let keys = serde_json::from_value(ask["keys"].clone()).unwrap_or_default();
                std::thread::spawn(move || {
                    let made = make(&folder, &desk, keys);
                    line.answer(&ask, made.map(|pc| json!({ "pc": pc })));
                });
            }
            _ => return Err(NOT_ASKED.into()),
        }
        Ok(())
    }

    fn hand_begin(
        &mut self,
        line: &Line,
        ask: &Value,
        slip: Slip,
        phone: Phone,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if !handover::opens(&slip) {
            return Err(handover::OLDER.into());
        }
        let folder = self.receiving(&slip.id, cx)?;
        let made: Option<Made> = read(&folder.join(MADE));
        if made.is_some_and(|made| made.done && made.term >= slip.term) {
            return Err(PASSED.into());
        }
        let key = (line.device.clone(), slip.id.clone());
        if self.hand.allowed.contains(&key) {
            let have = begin(&folder, &slip)?;
            self.show_hand(line, &slip, phone.name, Some(0), cx);
            line.answer(ask, Ok(json!({"have": have})));
            return Ok(());
        }
        if db::locked(cx) {
            return Err(PC_LOCKED.into());
        }
        if self.door.handing.is_some() {
            return Err(BUSY.into());
        }
        self.show_hand(line, &slip, phone.name, None, cx);
        self.hand.waiting = Some((line.clone(), ask.clone(), slip));
        cx.defer(crate::sync_window::open_anywhere);
        Ok(())
    }

    fn show_hand(
        &mut self,
        line: &Line,
        slip: &Slip,
        phone: String,
        got: Option<u8>,
        cx: &mut Context<Self>,
    ) {
        self.hand.turn += 1;
        self.hand.device = Some((line.device.clone(), line.id));
        self.door.handing = Some(Handing {
            phone,
            profile: slip.name.clone(),
            asked: self.hand.turn,
            got,
        });
        cx.notify();
    }

    pub fn take_profile(&mut self, asked: u64, cx: &mut Context<Self>) {
        if self.asks_owner(cx, || super::Cmd::Take { asked }) || db::locked(cx) {
            return;
        }
        if self.door.handing.as_ref().map(|one| one.asked) != Some(asked) {
            return;
        }
        let Some((line, ask, slip)) = self.hand.waiting.take() else {
            return;
        };
        let folder = self.receiving(&slip.id, cx);
        match folder.and_then(|folder| begin(&folder, &slip)) {
            Ok(have) => {
                self.hand.allowed.insert((line.device.clone(), slip.id));
                if let Some(handing) = &mut self.door.handing {
                    handing.got = Some(0);
                }
                line.answer(&ask, Ok(json!({"have": have})));
            }
            Err(why) => {
                self.door.handing = None;
                line.answer(&ask, Err(why.clone()));
                self.fail(why, cx);
            }
        }
        cx.notify();
    }

    pub fn refuse_profile(&mut self, cx: &mut Context<Self>) {
        if self.asks_owner(cx, || super::Cmd::Refuse) {
            return;
        }
        self.refuse_hand();
        cx.notify();
    }

    pub(super) fn refuse_hand(&mut self) {
        if let Some((line, ask, _)) = self.hand.waiting.take() {
            line.answer(&ask, Err(REFUSED.into()));
            self.door.handing = None;
        }
    }

    pub(super) fn hand_left(&mut self, line: u64) {
        if self.hand.device.as_ref().is_some_and(|(_, at)| *at == line) {
            self.hand.waiting = None;
            self.hand.device = None;
            self.door.handing = None;
        }
    }

    fn hand_commit(
        &mut self,
        folder: &Path,
        phone: &Phone,
        ask: &Value,
        cx: &mut Context<Self>,
    ) -> Result<Value, String> {
        let at = folder.join(MADE);
        let mut made: Made = read(&at).ok_or(NOT_ASKED)?;
        let pc: Value = made.pc["id"].clone();
        if ask["hash"] != made.hash || ask["pc"] != pc {
            return Err(NOT_ASKED.into());
        }
        if made.done {
            return Ok(json!({}));
        }
        let shared = profiles::global(cx).clone();
        adopt(&shared.base, &made, &phone.name)?;
        made.done = true;
        write(&at, &made)?;
        for left in [BUNDLE, SLIP] {
            let _ = fs::remove_file(folder.join(left));
        }
        self.hand.allowed.retain(|(_, id)| !folder.ends_with(id));
        self.hand.device = None;
        self.door.handing = None;
        let opened = match db::locked(cx) {
            true => Ok(()),
            false => profiles::hand_unlock(&shared.base, &made.profile),
        };
        if let Err(why) = opened.and_then(|()| (shared.launch)(&shared.base, &made.profile)) {
            self.fail(why, cx);
        }
        cx.notify();
        Ok(json!({}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use malakt_ai::keys::MemoryKeys;
    use malakt_core::{Scope, TaskDraft, TaskFilter};

    fn phone(dir: &Path) -> Phone {
        let mut s = Store::open(dir.join("desk.sqlite3")).unwrap();
        s.add_phone("w5hk8d", "h3nd8w", true).unwrap()
    }

    fn desk(base: &Path, ring: Arc<MemoryKeys>) -> Desk {
        Desk {
            base: base.to_owned(),
            phone: phone(base),
            outside: false,
            addresses: vec![IpAddr::from([127, 0, 0, 1])],
            ring: Arc::new(move |_| ring.clone()),
        }
    }

    fn packed(dir: &Path) -> (Vec<u8>, Slip) {
        let from = dir.join("data.sqlite3");
        let mut s = Store::open(&from).unwrap();
        s.create_task(None, &TaskDraft::titled("t8mz4q")).unwrap();
        drop(s);
        let out = dir.join("out");
        let packed = handover::pack(&from, &out, "k92cvb", &[]).unwrap();
        (fs::read(out).unwrap(), packed.slip)
    }

    #[::core::prelude::v1::test]
    fn a_cut_transfer_goes_on_from_where_it_stopped() {
        let (phone, pc) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (data, slip) = packed(phone.path());
        let folder = pc.path().join(&slip.id);
        let half = data.len() / 2;
        assert_eq!(begin(&folder, &slip).unwrap(), 0);
        let first = piece(&folder, 0, &BASE64_STANDARD.encode(&data[..half]));
        assert_eq!(first.unwrap(), half as u64);
        assert_eq!(begin(&folder, &slip).unwrap(), half as u64);
        let rest = BASE64_STANDARD.encode(&data[half..]);
        assert_eq!(piece(&folder, half as u64, &rest).unwrap(), slip.size);
        assert_eq!(piece(&folder, half as u64, &rest).unwrap(), slip.size);
        assert_eq!(fs::read(folder.join(BUNDLE)).unwrap(), data);
    }

    #[::core::prelude::v1::test]
    fn a_profile_that_arrived_whole_is_made_apart_and_joins_the_list_once() {
        let (from, pc) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (data, slip) = packed(from.path());
        let base = pc.path();
        let folder = base.join(FOLDER).join(&slip.id);
        let ring = Arc::new(MemoryKeys::default());
        let desk = desk(base, ring.clone());
        begin(&folder, &slip).unwrap();
        piece(&folder, 0, &BASE64_STANDARD.encode(&data[..9])).unwrap();
        assert_eq!(
            make(&folder, &desk, Keyring::default()).unwrap_err(),
            handover::BROKEN
        );
        piece(&folder, 0, &BASE64_STANDARD.encode(&data)).unwrap();
        let keys = || Keyring {
            logins: Vec::new(),
            entries: vec![("caldav-m5zx82".into(), "r5vbn8qk".into())],
        };
        let pc = make(&folder, &desk, keys()).unwrap();
        assert_eq!(make(&folder, &desk, keys()).unwrap(), pc);
        assert_eq!(profiles::read(base).unwrap().len(), 1);
        let made: Made = read(&folder.join(MADE)).unwrap();
        adopt(base, &made, "w5hk8d").unwrap();
        adopt(base, &made, "w5hk8d").unwrap();
        let listed = profiles::read(base).unwrap();
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[1].name, "k92cvb");
        let s = Store::open(database_in(base, &listed[1].id)).unwrap();
        let tasks = s.tasks(Scope::All, &TaskFilter::default()).unwrap();
        assert_eq!(tasks[0].title, "t8mz4q");
        assert!(lock::is_enabled(&s).unwrap());
        assert_eq!(s.phones().unwrap()[0].public_key, "h3nd8w");
        assert_eq!(handover::term(&s).unwrap(), 1);
        assert_eq!(
            ring.read("caldav-m5zx82", "").unwrap().as_deref(),
            Some("r5vbn8qk")
        );
    }

    #[::core::prelude::v1::test]
    fn a_name_already_on_the_pc_gets_the_name_of_the_phone() {
        let pc = tempfile::tempdir().unwrap();
        profiles::add(pc.path(), "k92cvb").unwrap();
        let made = Made {
            hash: String::new(),
            term: 1,
            name: "k92cvb".into(),
            profile: "z6qp3n".into(),
            pc: Value::Null,
            done: false,
        };
        adopt(pc.path(), &made, "w5hk8d").unwrap();
        assert_eq!(
            profiles::read(pc.path()).unwrap()[2].name,
            "k92cvb (w5hk8d)"
        );
    }
}
