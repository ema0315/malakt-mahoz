use malakt_words::{mark, say, tell};
use std::collections::HashSet;
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use base64::prelude::{Engine, BASE64_STANDARD};
use gpui_kit::*;
use malakt_ai::artifact::net::{password_name, PASSWORD_WHAT};
use malakt_ai::keys::{KeyStore, KeychainOf};
use malakt_ai::moved::{gather, settle, Login};
use malakt_core::handover::{self, Packed, Place, Slip};
use malakt_core::held::{away_to, Holder};
use malakt_core::home::{database_in, dir_in, key_service_of, valid_id};
use malakt_core::phones::Phone;
use malakt_core::{lock, Store};
use malakt_link::host::{free_port, port_for, Line};
use malakt_link::{key_text, Keys};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use super::{held, pc_name, shown_profile, Remote, OUTSIDE, PORT, SECRET_WHAT, SLOT};
use crate::caldav::{CalDav, Secrets};
use crate::db;
use crate::profiles;

const FOLDER: &str = "receiving";
const BUNDLE: &str = "bundle";
const SLIP: &str = "slip.json";
const MADE: &str = "made.json";
const PC_LOCKED: &str = mark!("PC のアプリのロックを解除してください");
const NOT_ASKED: &str = mark!("移譲を始め直してください");
const REFUSED: &str = mark!("PC で「いいえ」が選ばれました");
const BUSY: &str = mark!("PC はほかのプロファイルを受け取っています");
const DECLINED: &str = mark!("スマホで「いいえ」が選ばれました");
const PIECE: usize = 1024 * 1024;
const PASSED: &str = mark!("このプロファイルはもう移譲されています");

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Handing {
    pub phone: String,
    pub profile: String,
    pub asked: u64,
    pub got: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Giving {
    pub phone: String,
    pub profile: String,
    pub got: Option<u8>,
}

pub type Ring = Arc<dyn Fn(&str) -> Arc<dyn KeyStore> + Send + Sync>;

pub struct Rings(pub Ring);

impl Global for Rings {}

#[derive(Default)]
pub(super) struct Hand {
    waiting: Option<(Line, Value, Slip)>,
    allowed: HashSet<(String, String)>,
    device: Option<(String, u64)>,
    turn: u64,
    offer: Option<Offer>,
    packed: Arc<Mutex<Option<Packed>>>,
    takes: HashSet<u64>,
}

struct Offer {
    device: String,
    turn: u64,
    line: Option<u64>,
}

struct Vault {
    keys: Arc<dyn KeyStore>,
    secrets: Option<Arc<dyn Secrets>>,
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
    ring: Ring,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Keyring {
    logins: Vec<Login>,
    entries: Vec<(String, String)>,
}

fn fault(what: &str) -> impl Fn(std::io::Error) -> String + '_ {
    move |e| format!("{what}: {e}")
}

fn read<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

fn write(path: &Path, value: &impl Serialize) -> Result<(), String> {
    let next = path.with_extension("new");
    let text = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    fs::write(&next, text)
        .and_then(|()| fs::rename(&next, path))
        .map_err(fault(say!("受け取りの状態を保存できませんでした")))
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
    let keep = fault(say!("受け取るデータの置き場所を作れませんでした"));
    fs::create_dir_all(folder).map_err(&keep)?;
    fs::write(&bundle, []).map_err(&keep)?;
    write(&folder.join(SLIP), slip)?;
    Ok(0)
}

fn piece(folder: &Path, at: u64, data: &str) -> Result<u64, String> {
    let data = BASE64_STANDARD.decode(data).map_err(|e| e.to_string())?;
    let keep = fault(say!("受け取ったデータを保存できませんでした"));
    let mut bundle = fs::OpenOptions::new()
        .write(true)
        .open(folder.join(BUNDLE))
        .map_err(&keep)?;
    let have = bundle.metadata().map_err(&keep)?.len();
    if at > have {
        return Err(tell(NOT_ASKED).into());
    }
    bundle.set_len(at).map_err(&keep)?;
    bundle.seek(SeekFrom::Start(at)).map_err(&keep)?;
    bundle.write_all(&data).map_err(&keep)?;
    Ok(at + data.len() as u64)
}

fn make(folder: &Path, desk: &Desk, keys: Keyring) -> Result<Value, String> {
    let slip: Slip = read(&folder.join(SLIP)).ok_or(tell(NOT_ASKED))?;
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
        fs::write(&bundle, []).map_err(fault(say!("受け取ったデータを消せませんでした")))?;
        return Err(tell(handover::BROKEN).into());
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
        .map_err(fault(say!("プロファイルを作れませんでした")))?;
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
        ring.write(&name, say!("移譲したプロファイルの鍵"), &value)?;
    }
    let slot = malakt_core::new_id();
    let link = Keys::generate().map_err(|e| e.to_string())?;
    ring.write(
        &format!("phone-link-{slot}"),
        tell(SECRET_WHAT),
        &link.text(),
    )?;
    let port = free_port(port_for(&slot), || desk.addresses.clone())
        .ok_or(say!("スマホの接続に使えるポートがありません"))?;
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

fn piece_of(out: &Path, at: u64) -> Result<Value, String> {
    let keep = fault(say!("プロファイルのデータを読めませんでした"));
    let mut from = fs::File::open(out).map_err(&keep)?;
    from.seek(SeekFrom::Start(at)).map_err(&keep)?;
    let mut piece = Vec::with_capacity(PIECE);
    from.take(PIECE as u64)
        .read_to_end(&mut piece)
        .map_err(&keep)?;
    Ok(json!({"data": BASE64_STANDARD.encode(&piece)}))
}

impl Vault {
    fn open(&self, store: &Store) -> Result<Value, String> {
        let said = |e: malakt_core::Error| e.to_string();
        let mut caldav = Map::new();
        if let Some(secrets) = &self.secrets {
            for account in store.caldav_accounts().map_err(said)? {
                if let Some(password) = secrets.get(&account.id)? {
                    caldav.insert(account.id, json!(password));
                }
            }
        }
        let mut certs = Map::new();
        for cert in store.client_certs().map_err(said)? {
            if let Some(password) = self
                .keys
                .read(&password_name(&cert.id), malakt_words::tell(PASSWORD_WHAT))?
            {
                certs.insert(cert.id, json!(password));
            }
        }
        let plan = self
            .keys
            .read("chatgpt-account", say!("ChatGPT のサインイン"))?;
        Ok(json!({
            "logins": gather(store, &*self.keys)?, "plan": plan.unwrap_or_default(),
            "caldav": caldav, "certs": certs,
        }))
    }
}

fn seal(
    path: &Path,
    packed: Option<Packed>,
    hash: &Value,
    phone: &Phone,
    vault: &Vault,
) -> Result<Value, String> {
    let said = |e: malakt_core::Error| e.to_string();
    let store = Store::open(path).map_err(said)?;
    if let Some(away) = handover::away(&store).map_err(said)? {
        let same = away["phone"]["key"] == phone.public_key && away["hash"] == *hash;
        return match same {
            true => Ok(json!({"keys": vault.open(&store)?})),
            false => Err(tell(PASSED).into()),
        };
    }
    let Some(packed) = packed.filter(|one| *hash == one.slip.hash) else {
        return Ok(json!({"again": true}));
    };
    let keys = vault.open(&store)?;
    let mut to = away_to(&Holder {
        key: phone.public_key.clone(),
        name: phone.name.clone(),
    });
    to["hash"] = json!(packed.slip.hash);
    to["profile"] = json!(packed.slip.id);
    Ok(match packed.seal(&to).map_err(said)? {
        true => json!({"keys": keys}),
        false => json!({"again": true}),
    })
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
    pub(super) fn hand_met(&mut self, line: &Line, ask: &Value) {
        if ask["hand"] == true {
            self.hand.takes.insert(line.id);
        }
    }

    pub(super) fn offer_for(&self, device: &str) -> Value {
        match (&self.hand.offer, &self.door.giving) {
            (Some(offer), Some(giving)) if offer.device == device => {
                json!({"turn": offer.turn, "name": giving.profile})
            }
            _ => Value::Null,
        }
    }

    fn tell_offer(&self, device: &str) {
        let event = json!({"event": "offer", "offer": self.offer_for(device)});
        for line in self.lines.values() {
            if line.device == device && self.met.contains(&line.id) {
                line.say(&event);
            }
        }
    }

    pub fn give_profile(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.asks_owner(cx, || super::Cmd::Give { id: id.to_owned() }) || db::locked(cx) {
            return;
        }
        if self.door.handing.is_some() || self.door.giving.is_some() {
            return;
        }
        let phone = held(&self.known).iter().find(|one| one.id == id).cloned();
        let Some(phone) = phone.filter(|phone| phone.can_edit) else {
            return;
        };
        match handover::away(&self.db.read(cx).store) {
            Ok(None) => {}
            Ok(Some(_)) => return self.fail(tell(PASSED).into(), cx),
            Err(e) => return self.fail(e.to_string(), cx),
        }
        let old = |line: &&Line| line.device == id && self.met.contains(&line.id);
        let lines: Vec<u64> = self
            .lines
            .values()
            .filter(old)
            .map(|line| line.id)
            .collect();
        if !lines.is_empty() && !lines.iter().any(|line| self.hand.takes.contains(line)) {
            return self.fail(tell(handover::OLDER).into(), cx);
        }
        self.hand.turn += 1;
        self.hand.offer = Some(Offer {
            device: id.to_owned(),
            turn: self.hand.turn,
            line: None,
        });
        let name = shown_profile(cx)["name"].as_str().map(str::to_owned);
        self.door.error = None;
        self.door.giving = Some(Giving {
            phone: phone.name,
            profile: name.unwrap_or_else(pc_name),
            got: None,
        });
        self.tell_offer(id);
        cx.notify();
    }

    pub fn stop_giving(&mut self, cx: &mut Context<Self>) {
        if self.asks_owner(cx, || super::Cmd::StopGiving) {
            return;
        }
        self.end_giving();
        cx.notify();
    }

    pub(super) fn end_giving(&mut self) {
        held(&self.hand.packed).take();
        self.door.giving = None;
        if let Some(offer) = self.hand.offer.take() {
            self.tell_offer(&offer.device);
        }
    }

    pub(super) fn drop_offer(&mut self) {
        if self
            .door
            .giving
            .as_ref()
            .is_some_and(|one| one.got.is_none())
        {
            self.end_giving();
        }
    }

    fn pause_giving(&mut self) {
        if let Some(giving) = &mut self.door.giving {
            giving.got = None;
        }
    }

    fn give_step(
        &mut self,
        line: &Line,
        ask: &Value,
        phone: Phone,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let path = self
            .db
            .read(cx)
            .store
            .path()
            .ok_or(tell(NOT_ASKED))?
            .to_owned();
        let out = malakt_screens::reach::beside(&path, ".hand");
        let step = ask["step"].as_str().unwrap_or_default();
        let offered = self.hand.offer.as_ref();
        let turn = offered.filter(|one| one.device == line.device);
        let turn = turn.map(|one| one.turn);
        let (line, ask) = (line.clone(), ask.clone());
        if step == "seal" {
            let packed = turn.and_then(|_| held(&self.hand.packed).take());
            let ai = crate::ai::shared(cx).read(cx);
            let vault = Vault {
                keys: ai.key_store(),
                secrets: cx.try_global::<CalDav>().map(|one| one.secrets.clone()),
            };
            let work = cx.background_executor().spawn(async move {
                let said = seal(&path, packed, &ask["hash"], &phone, &vault);
                (said, ask, out)
            });
            cx.spawn(async move |this, cx| {
                let (said, ask, out) = work.await;
                let given = said.as_ref().is_ok_and(|said| said["keys"].is_object());
                line.answer(&ask, said);
                let _ = this.update(cx, |this, cx| {
                    if given {
                        let _ = fs::remove_file(out);
                        this.end_giving();
                        this.db.update(cx, |db, cx| {
                            if db.changed_outside() {
                                cx.notify();
                            }
                        });
                    }
                    cx.notify();
                });
            })
            .detach();
            return Ok(());
        }
        let turn = turn.ok_or(tell(NOT_ASKED))?;
        match step {
            "refuse" => {
                self.end_giving();
                line.answer(&ask, Ok(json!({})));
                self.fail(tell(DECLINED).into(), cx);
            }
            "pause" => {
                self.pause_giving();
                line.answer(&ask, Ok(json!({})));
                cx.notify();
            }
            "take" => {
                if ask["turn"] != turn {
                    return Err(tell(NOT_ASKED).into());
                }
                let giving = self.door.giving.as_mut().ok_or(tell(NOT_ASKED))?;
                giving.got = Some(0);
                let name = giving.profile.clone();
                if let Some(offer) = &mut self.hand.offer {
                    offer.line = Some(line.id);
                }
                let settings = malakt_plugins::shelf::read_settings(&self.db.read(cx).store)?;
                let roots = malakt_plugins::shelf::roots(&settings);
                let roots: Vec<PathBuf> = roots.into_iter().map(|one| one.path).collect();
                let kept = self.hand.packed.clone();
                cx.background_executor()
                    .spawn(async move {
                        let made = handover::pack(&path, &out, &name, &roots);
                        let said = made.map_err(|e| e.to_string()).map(|packed| {
                            let slip = json!({"slip": packed.slip});
                            *held(&kept) = Some(packed);
                            slip
                        });
                        line.answer(&ask, said);
                    })
                    .detach();
                cx.notify();
            }
            _ => {
                let at = ask["at"].as_u64().ok_or(tell(NOT_ASKED))?;
                let size = fs::metadata(&out).map_or(1, |now| now.len().max(1));
                if let Some(giving) = &mut self.door.giving {
                    giving.got = Some((at.min(size) * 100 / size) as u8);
                    cx.notify();
                }
                std::thread::spawn(move || line.answer(&ask, piece_of(&out, at)));
            }
        }
        Ok(())
    }

    fn receiving(&self, id: &str, cx: &App) -> Result<PathBuf, String> {
        if !valid_id(id) {
            return Err(tell(NOT_ASKED).into());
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
        let phone = self.phone(line).ok_or(tell(NOT_ASKED))?;
        if ask["step"] == "begin" {
            let slip: Slip =
                serde_json::from_value(ask["slip"].clone()).map_err(|_| tell(handover::OLDER))?;
            return self.hand_begin(line, ask, slip, phone, cx);
        }
        if ask["step"] == "stop" {
            self.hand_left(line.id);
            line.answer(ask, Ok(json!({})));
            cx.notify();
            return Ok(());
        }
        if matches!(
            ask["step"].as_str(),
            Some("take" | "give" | "seal" | "refuse" | "pause")
        ) {
            return self.give_step(line, ask, phone, cx);
        }
        let id = ask["profile"].as_str().ok_or(tell(NOT_ASKED))?.to_owned();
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
            return Err(tell(NOT_ASKED).into());
        }
        let (line, ask) = (line.clone(), ask.clone());
        match ask["step"].as_str() {
            Some("piece") => {
                let at = ask["at"].as_u64().ok_or(tell(NOT_ASKED))?;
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
            _ => return Err(tell(NOT_ASKED).into()),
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
            return Err(tell(handover::OLDER).into());
        }
        let folder = self.receiving(&slip.id, cx)?;
        let made: Option<Made> = read(&folder.join(MADE));
        if made.is_some_and(|made| made.done && made.term >= slip.term) {
            return Err(tell(PASSED).into());
        }
        let key = (line.device.clone(), slip.id.clone());
        if self.hand.allowed.contains(&key) {
            let have = begin(&folder, &slip)?;
            self.show_hand(line, &slip, phone.name, Some(0), cx);
            line.answer(ask, Ok(json!({"have": have})));
            return Ok(());
        }
        if db::locked(cx) {
            return Err(tell(PC_LOCKED).into());
        }
        if self.door.handing.is_some() {
            return Err(tell(BUSY).into());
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
            line.answer(&ask, Err(tell(REFUSED).into()));
            self.door.handing = None;
        }
    }

    pub(super) fn hand_left(&mut self, line: u64) {
        self.hand.takes.remove(&line);
        let offer = self.hand.offer.as_ref();
        if offer.is_some_and(|offer| offer.line == Some(line)) {
            self.pause_giving();
        }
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
        let mut made: Made = read(&at).ok_or(tell(NOT_ASKED))?;
        let pc: Value = made.pc["id"].clone();
        if ask["hash"] != made.hash || ask["pc"] != pc {
            return Err(tell(NOT_ASKED).into());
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
