use malakt_words::mark;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::face::Owner;
use crate::settings::{PRESETS, SCENE};
use crate::{new_id, schema, Result, Store};

pub const ID: &str = "owner.id";
pub const TERM: &str = "owner.term";
pub const AWAY: &str = "owner.away";
pub const PC: &str = "owner.pc";
pub const OLDER: &str =
    mark!("受け取る端末のアプリが古いので、移譲できません。アプリを更新してください");
pub const BROKEN: &str = mark!("届いたデータが元のデータと一致しません。もう一度移譲してください");

pub(crate) const FILES: &str = "handover_files";
const FILE: &str = "file:";
const SCENES: &str = "scenes";
pub(crate) const SOUND_FILES: &str = "sounds";
const PLUGIN: &str = "plugin.toml";
const SOUNDS: [&str; 2] = ["sound", "break_sound"];
const PRIVATE: [&str; 9] = [
    "lock.*",
    "phones.*",
    "mobile.pcs",
    "mobile.news.*",
    AWAY,
    PC,
    crate::held::FED,
    crate::held::LENT,
    crate::held::HEARD,
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Slip {
    pub id: String,
    pub term: i64,
    pub name: String,
    pub schema: usize,
    pub size: u64,
    pub hash: String,
    pub rows: BTreeMap<String, u64>,
}

pub struct Packed {
    pub slip: Slip,
    source: Connection,
    version: i64,
}

fn open(path: &Path) -> Result<Connection> {
    let conn = Connection::open(path)?;
    conn.busy_timeout(Duration::from_secs(15))?;
    Ok(conn)
}

fn unsynced(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch("PRAGMA journal_mode=MEMORY; PRAGMA synchronous=OFF")
}

fn version(conn: &Connection) -> rusqlite::Result<i64> {
    conn.query_row("PRAGMA data_version", [], |row| row.get(0))
}

pub(crate) fn setting(conn: &Connection, key: &str) -> rusqlite::Result<Option<String>> {
    conn.query_row("SELECT value FROM settings WHERE key = ?1", [key], |row| {
        row.get(0)
    })
    .optional()
}

pub(crate) fn set(conn: &Connection, key: &str, value: &str) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO settings(key, value) VALUES (?1, ?2)",
        [key, value],
    )?;
    Ok(())
}

fn rows(conn: &Connection) -> rusqlite::Result<BTreeMap<String, u64>> {
    let names = conn
        .prepare(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\'",
        )?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    names
        .into_iter()
        .map(|name| {
            let quoted = name.replace('"', "\"\"");
            let count = conn.query_row(&format!("SELECT count(*) FROM \"{quoted}\""), [], |r| {
                r.get::<_, i64>(0)
            })?;
            Ok((name, count as u64))
        })
        .collect()
}

fn hash(path: &Path) -> Result<(u64, String)> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut piece = vec![0; 1024 * 1024];
    let mut size = 0;
    loop {
        match file.read(&mut piece)? {
            0 => return Ok((size, format!("{:x}", hasher.finalize()))),
            n => {
                hasher.update(&piece[..n]);
                size += n as u64;
            }
        }
    }
}

fn file_name(path: &Path) -> String {
    let name = path.to_string_lossy();
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    name.to_owned()
}

pub(crate) fn sound_keys() -> impl Iterator<Item = String> {
    [Owner::Timer, Owner::Pomodoro]
        .into_iter()
        .flat_map(|owner| SOUNDS.map(|field| format!("{}.{field}.path", owner.key())))
}

fn scenes(value: &mut Value, change: &mut dyn FnMut(&str) -> Option<String>) {
    match value {
        Value::Array(all) => all.iter_mut().for_each(|one| scenes(one, change)),
        Value::Object(all) => {
            for (name, one) in all {
                let path = one.as_str().and_then(|text| text.strip_prefix(FILE));
                match path.filter(|_| name == "scene").and_then(&mut *change) {
                    Some(next) => *one = Value::String(format!("{FILE}{next}")),
                    None => scenes(one, change),
                }
            }
        }
        _ => {}
    }
}

pub(crate) fn with_files(
    key: &str,
    value: &str,
    change: &mut dyn FnMut(&str, &str) -> Option<String>,
) -> Result<String> {
    if key == PRESETS {
        let mut all: Value = serde_json::from_str(value)?;
        scenes(&mut all, &mut |scene| change(SCENES, scene));
        return Ok(all.to_string());
    }
    let next = if key == SCENE {
        let scene = value.strip_prefix(FILE);
        let next = scene.and_then(|scene| change(SCENES, scene));
        next.map(|next| format!("{FILE}{next}"))
    } else if sound_keys().any(|sound| sound == key) {
        change(SOUND_FILES, value)
    } else {
        None
    };
    Ok(next.unwrap_or_else(|| value.to_owned()))
}

pub(crate) fn file_keys() -> impl Iterator<Item = String> {
    [SCENE, PRESETS]
        .into_iter()
        .map(str::to_owned)
        .chain(sound_keys())
}

fn move_scenes(conn: &Connection, change: &mut dyn FnMut(&str) -> Option<String>) -> Result<()> {
    for key in [SCENE, PRESETS] {
        if let Some(value) = setting(conn, key)? {
            let next = with_files(key, &value, &mut |_, scene| change(scene))?;
            set(conn, key, &next)?;
        }
    }
    Ok(())
}

fn split(name: &str) -> Option<(&str, PathBuf)> {
    let parts: Vec<&str> = name.split('/').collect();
    let safe = |part: &&str| !matches!(*part, "" | "." | "..") && !part.contains(['\\', ':']);
    (parts.len() > 1 && parts.iter().all(safe)).then(|| (parts[0], parts[1..].iter().collect()))
}

fn root(path: &Path, kind: &str) -> Option<PathBuf> {
    match kind {
        SCENES | "certs" => Some(path.with_file_name(kind)),
        SOUND_FILES | "plugins" => Some(path.with_extension(kind)),
        _ => None,
    }
}

pub(crate) fn name_of(kind: &str, file: &str) -> Option<String> {
    let mut last: Vec<&str> = file.rsplit(['/', '\\']).take(2).collect();
    last.reverse();
    let name = format!("{kind}/{}", last.join("/"));
    split(&name).is_some().then_some(name)
}

pub(crate) fn place_of(path: &Path, name: &str) -> Option<PathBuf> {
    let (kind, inside) = split(name)?;
    Some(root(path, kind)?.join(inside))
}

pub(crate) fn source_of(path: &Path, kind: &str, file: &str) -> PathBuf {
    match kind {
        SOUND_FILES => path.with_extension(SOUND_FILES).join(file),
        _ => path.parent().unwrap_or(Path::new("")).join(file),
    }
}

fn certs(conn: &Connection) -> rusqlite::Result<Vec<(String, String)>> {
    conn.prepare("SELECT id, path FROM client_certs ORDER BY id")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect()
}

fn tree(root: &Path, under: &str, all: &mut Vec<(String, PathBuf)>) -> std::io::Result<()> {
    let entries = match std::fs::read_dir(root) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        entries => entries?,
    };
    for entry in entries {
        let entry = entry?;
        let name = format!("{under}/{}", entry.file_name().to_string_lossy());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            tree(&entry.path(), &name, all)?;
        } else if kind.is_file() {
            all.push((name, entry.path()));
        }
    }
    Ok(())
}

fn take_in(conn: &Connection, path: &Path, plugins: &[PathBuf]) -> Result<()> {
    let folder = path.parent().unwrap_or(Path::new(""));
    let mut files: Vec<(String, PathBuf)> = Vec::new();
    let mut found = 0;
    move_scenes(conn, &mut |scene| {
        let from = source_of(path, SCENES, scene);
        if !from.is_file() {
            return None;
        }
        found += 1;
        let name = format!("scenes/{found}/{}", file_name(&from));
        files.push((name.clone(), from));
        Some(name)
    })?;
    for key in sound_keys() {
        let Some(sound) = setting(conn, &key)? else {
            continue;
        };
        let from = source_of(path, SOUND_FILES, &sound);
        if from.is_file() {
            let name = format!("sounds/{key}/{}", file_name(&from));
            set(conn, &key, &name)?;
            files.push((name, from));
        }
    }
    for (id, cert) in certs(conn)? {
        let from = folder.join(cert);
        if from.is_file() {
            let name = format!("certs/{id}/{}", file_name(&from));
            conn.execute(
                "UPDATE client_certs SET path = ?2 WHERE id = ?1",
                [&id, &name],
            )?;
            files.push((name, from));
        }
    }
    let mut seen = BTreeSet::new();
    for root in plugins {
        let Ok(entries) = std::fs::read_dir(root) else {
            continue;
        };
        for entry in entries {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if entry.path().join(PLUGIN).is_file() && seen.insert(name.clone()) {
                tree(&entry.path(), &format!("plugins/{name}"), &mut files)?;
            }
        }
    }
    files.sort();
    conn.execute_batch(
        "CREATE TABLE handover_files (name TEXT PRIMARY KEY NOT NULL, data BLOB NOT NULL) STRICT",
    )?;
    let mut add = conn.prepare("INSERT INTO handover_files(name, data) VALUES (?1, ?2)")?;
    for (name, from) in files {
        add.execute(params![name, std::fs::read(from)?])?;
    }
    Ok(())
}

pub fn pack(path: &Path, out: &Path, name: &str, plugins: &[PathBuf]) -> Result<Packed> {
    let mut store = Store::open(path)?;
    let id = match store.setting(ID)? {
        Some(id) => id,
        None => {
            let id = new_id();
            store.set_setting(ID, Some(&id))?;
            id
        }
    };
    let term = term(&store)? + 1;
    drop(store);
    let source = open(path)?;
    let version = version(&source)?;
    if out.exists() {
        std::fs::remove_file(out)?;
    }
    source.execute_batch("PRAGMA synchronous=OFF")?;
    source.execute("VACUUM INTO ?1", [out.to_string_lossy()])?;
    source.execute_batch("PRAGMA synchronous=FULL")?;
    let conn = open(out)?;
    unsynced(&conn)?;
    conn.execute_batch("BEGIN")?;
    for private in PRIVATE {
        conn.execute("DELETE FROM settings WHERE key GLOB ?1", [private])?;
    }
    conn.execute("DELETE FROM phones", [])?;
    conn.execute("DELETE FROM outbox", [])?;
    conn.execute("DELETE FROM outbox_packed", [])?;
    set(&conn, TERM, &term.to_string())?;
    take_in(&conn, path, plugins)?;
    conn.execute_batch("COMMIT; VACUUM")?;
    let rows = rows(&conn)?;
    conn.close().map_err(|(_, e)| e)?;
    let (size, hash) = hash(out)?;
    Ok(Packed {
        slip: Slip {
            id,
            term,
            name: name.to_owned(),
            schema: schema::version(),
            size,
            hash,
            rows,
        },
        source,
        version,
    })
}

impl Packed {
    pub fn seal(&self, to: &Value) -> Result<bool> {
        self.source.execute_batch("BEGIN IMMEDIATE")?;
        let sealed = (|| {
            if version(&self.source)? != self.version {
                return Ok(false);
            }
            set(&self.source, AWAY, &to.to_string())?;
            self.source.execute_batch("COMMIT")?;
            Ok(true)
        })();
        if !self.source.is_autocommit() {
            self.source.execute_batch("ROLLBACK")?;
        }
        sealed
    }
}

pub fn term(store: &Store) -> Result<i64> {
    let term = store.setting(TERM)?;
    Ok(term.and_then(|term| term.parse().ok()).unwrap_or(0))
}

pub fn away(store: &Store) -> Result<Option<Value>> {
    let away = store.setting(AWAY)?;
    Ok(away.map(|away| serde_json::from_str(&away)).transpose()?)
}

pub fn opens(slip: &Slip) -> bool {
    slip.schema <= schema::version()
}

pub fn matches(path: &Path, slip: &Slip) -> Result<bool> {
    if hash(path)? != (slip.size, slip.hash.clone()) {
        return Ok(false);
    }
    let conn = open(path)?;
    let sound: String = conn.query_row("PRAGMA integrity_check(1)", [], |row| row.get(0))?;
    Ok(sound == "ok" && rows(&conn)? == slip.rows)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Pc,
    Phone,
}

pub fn unpack(path: &Path, place: Place) -> Result<()> {
    let folder = path.parent().unwrap_or(Path::new("")).to_owned();
    let conn = open(path)?;
    let shown = |root: &Path, at: PathBuf| match place {
        Place::Pc => at,
        Place::Phone => at.strip_prefix(root).map_or(at.clone(), Path::to_owned),
    };
    let text = |at: PathBuf| at.to_string_lossy().into_owned();
    unsynced(&conn)?;
    conn.execute_batch("BEGIN")?;
    let names = conn
        .prepare("SELECT name FROM handover_files ORDER BY name")?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut placed = BTreeMap::new();
    for name in names {
        let Some((kind, inside)) = split(&name) else {
            continue;
        };
        let Some(root) = root(path, kind) else {
            continue;
        };
        let at = match kind {
            SCENES | SOUND_FILES => root.join(new_id()).join(file_name(&inside)),
            _ => root.join(&inside),
        };
        let base = match kind {
            SOUND_FILES => &root,
            _ => &folder,
        };
        std::fs::create_dir_all(at.parent().unwrap_or(&folder))?;
        let data: Vec<u8> = conn.query_row(
            "SELECT data FROM handover_files WHERE name = ?1",
            [&name],
            |row| row.get(0),
        )?;
        std::fs::write(&at, data)?;
        placed.insert(name, text(shown(base, at)));
    }
    move_scenes(&conn, &mut |scene| placed.get(scene).cloned())?;
    for key in sound_keys() {
        if let Some(at) = setting(&conn, &key)?.and_then(|name| placed.get(&name)) {
            set(&conn, &key, at)?;
        }
    }
    for (id, name) in certs(&conn)? {
        if let Some(at) = placed.get(&name) {
            conn.execute("UPDATE client_certs SET path = ?2 WHERE id = ?1", [&id, at])?;
        }
    }
    conn.execute_batch("DROP TABLE handover_files; COMMIT; VACUUM")?;
    conn.close().map_err(|(_, e)| e)?;
    std::fs::OpenOptions::new()
        .write(true)
        .open(path)?
        .sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Scope, TaskDraft, TaskFilter};
    use serde_json::json;
    use std::sync::LazyLock;

    fn made(dir: &Path) -> PathBuf {
        static MADE: LazyLock<Vec<u8>> = LazyLock::new(|| {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("t8mz4q.sqlite3");
            let mut s = Store::open(&path).unwrap();
            s.create_task(None, &TaskDraft::titled("w5hk8d")).unwrap();
            drop(s);
            std::fs::read(path).unwrap()
        });
        let path = dir.join("t8mz4q.sqlite3");
        std::fs::write(&path, &*MADE).unwrap();
        path
    }

    fn put(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn titles(path: &Path) -> Vec<String> {
        let s = Store::open(path).unwrap();
        let tasks = s.tasks(Scope::All, &TaskFilter::default()).unwrap();
        tasks.into_iter().map(|task| task.title).collect()
    }

    #[test]
    fn a_packed_profile_opens_with_its_tasks_and_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = made(dir.path());
        let sound = format!("{}.sound.path", Owner::Timer.key());
        let mut s = Store::open(&path).unwrap();
        s.set_setting(SCENE, Some("file:scenes/h3nd8w/b3xv7t.jpg"))
            .unwrap();
        let presets = json!([{"name": "n4rj9w", "scene": "file:scenes/h3nd8w/b3xv7t.jpg"}]);
        s.set_setting(PRESETS, Some(&presets.to_string())).unwrap();
        s.set_setting(&sound, Some("k92cvb/z6qp3n.wav")).unwrap();
        s.add_client_cert(Some("m5zx82"), "p5kw78.p12", "certs/m5zx82/p5kw78.p12")
            .unwrap();
        drop(s);
        put(&dir.path().join("scenes/h3nd8w/b3xv7t.jpg"), "q7xk2mvp");
        put(
            &path.with_extension("sounds").join("k92cvb/z6qp3n.wav"),
            "j2k4ng",
        );
        put(&dir.path().join("certs/m5zx82/p5kw78.p12"), "9dfx2g");
        let plugins = path.with_extension("plugins");
        put(&plugins.join("hj8q4c/plugin.toml"), "r5vbn8qk");
        put(&plugins.join("x2m9tw/b8hs5k.txt"), "吾輩は猫である");

        let out = dir.path().join("out");
        let slip = pack(&path, &out, "c5drx9", &[plugins]).unwrap().slip;
        assert!(opens(&slip));
        assert!(matches(&out, &slip).unwrap());

        for place in [Place::Pc, Place::Phone] {
            let there = tempfile::tempdir().unwrap();
            let at = there.path().join("data.sqlite3");
            std::fs::copy(&out, &at).unwrap();
            unpack(&at, place).unwrap();
            assert_eq!(titles(&at), ["w5hk8d"]);
            let s = Store::open(&at).unwrap();
            let sounds = at.with_extension("sounds");
            let read = |root: &Path, path: &str| {
                assert_eq!(Path::new(path).is_absolute(), place == Place::Pc);
                std::fs::read_to_string(root.join(path)).unwrap()
            };
            let scene = s.setting(SCENE).unwrap().unwrap();
            let scene = scene.strip_prefix(FILE).unwrap();
            assert_eq!(read(there.path(), scene), "q7xk2mvp");
            let presets: Value =
                serde_json::from_str(&s.setting(PRESETS).unwrap().unwrap()).unwrap();
            let preset = presets[0]["scene"].as_str().unwrap();
            assert_eq!(
                read(there.path(), preset.strip_prefix(FILE).unwrap()),
                "q7xk2mvp"
            );
            assert_eq!(
                read(&sounds, &s.setting(&sound).unwrap().unwrap()),
                "j2k4ng"
            );
            let cert = s.client_cert("m5zx82").unwrap().path;
            assert_eq!(read(there.path(), &cert), "9dfx2g");
            let plugin = at.with_extension("plugins").join("hj8q4c/plugin.toml");
            assert_eq!(std::fs::read_to_string(plugin).unwrap(), "r5vbn8qk");
            assert!(!at.with_extension("plugins").join("x2m9tw").exists());
        }
    }

    #[test]
    fn packing_the_same_profile_again_gives_the_same_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let path = made(dir.path());
        let first = pack(&path, &dir.path().join("a"), "c5drx9", &[]).unwrap();
        let second = pack(&path, &dir.path().join("b"), "c5drx9", &[]).unwrap();
        assert_eq!(first.slip, second.slip);
    }

    #[test]
    fn a_part_of_the_data_does_not_match() {
        let dir = tempfile::tempdir().unwrap();
        let path = made(dir.path());
        let out = dir.path().join("out");
        let slip = pack(&path, &out, "c5drx9", &[]).unwrap().slip;
        let data = std::fs::read(&out).unwrap();
        std::fs::write(&out, &data[..data.len() - 1]).unwrap();
        assert!(!matches(&out, &slip).unwrap());
        std::fs::write(&out, &data).unwrap();
        assert!(matches(&out, &slip).unwrap());
    }

    #[test]
    fn only_an_app_as_new_as_the_data_opens_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = made(dir.path());
        let mut slip = pack(&path, &dir.path().join("out"), "c5drx9", &[])
            .unwrap()
            .slip;
        assert!(opens(&slip));
        slip.schema += 1;
        assert!(!opens(&slip));
    }

    #[test]
    fn the_lock_and_the_devices_stay_behind() {
        let dir = tempfile::tempdir().unwrap();
        let path = made(dir.path());
        let mut s = Store::open(&path).unwrap();
        crate::lock::enable(&mut s).unwrap();
        s.add_phone("q7xk2mvp", "key1", true).unwrap();
        s.set_setting("mobile.pcs", Some("[]")).unwrap();
        s.set_setting(PC, Some("{}")).unwrap();
        s.set_setting("theme", Some("dark")).unwrap();
        let out = dir.path().join("out");
        pack(&path, &out, "c5drx9", &[]).unwrap();
        let copy = Store::open(&out).unwrap();
        assert!(!crate::lock::is_enabled(&copy).unwrap());
        assert!(copy.phones().unwrap().is_empty());
        assert_eq!(copy.setting("mobile.pcs").unwrap(), None);
        assert_eq!(copy.setting(PC).unwrap(), None);
        assert_eq!(copy.setting("theme").unwrap().as_deref(), Some("dark"));
    }

    #[test]
    fn a_change_after_packing_keeps_the_owner() {
        let dir = tempfile::tempdir().unwrap();
        let path = made(dir.path());
        let out = dir.path().join("out");
        let old = pack(&path, &out, "c5drx9", &[]).unwrap();
        let mut s = Store::open(&path).unwrap();
        s.create_task(None, &TaskDraft::titled("m5zx82")).unwrap();
        assert!(!old.seal(&json!({"pc": "b3xv7t"})).unwrap());
        assert_eq!(away(&s).unwrap(), None);
        let new = pack(&path, &out, "c5drx9", &[]).unwrap();
        assert!(new.seal(&json!({"pc": "b3xv7t"})).unwrap());
        assert_eq!(away(&s).unwrap(), Some(json!({"pc": "b3xv7t"})));
    }

    #[test]
    fn the_term_grows_with_every_handover() {
        let dir = tempfile::tempdir().unwrap();
        let path = made(dir.path());
        let (one, two) = (dir.path().join("a"), dir.path().join("b"));
        let first = pack(&path, &one, "c5drx9", &[]).unwrap().slip;
        unpack(&one, Place::Pc).unwrap();
        let second = pack(&one, &two, "c5drx9", &[]).unwrap().slip;
        assert_eq!((first.term, second.term), (1, 2));
        assert_eq!(first.id, second.id);
    }
}
