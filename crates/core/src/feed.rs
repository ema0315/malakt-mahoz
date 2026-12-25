use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hasher};
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::config::DbConfig;
use rusqlite::types::ValueRef;
use rusqlite::{params_from_iter, Connection, OptionalExtension, TransactionBehavior};
use serde_json::Value;

use crate::chats::INDEX;
use crate::handover::{
    file_keys, name_of, place_of, setting, sound_keys, source_of, with_files, FILES,
};
use crate::held::own;
use crate::snapshot::{
    bytes, cell, columns, listed, pack, quoted, take_part, unpack, Held, Part, Rows, Snapshot,
};
use crate::talks::{chat_of, is_talk, with_current, without_current};
use crate::{roots, Error, Result, Store};

const LEFT_OUT: [&str; 8] = [
    "access_keys",
    "client_certs",
    "import_keys",
    "outbox",
    "outbox_packed",
    "phones",
    "task_log",
    "tickets",
];
const HEAVY: [&str; 2] = ["blobs", "artifact_objects"];
pub(crate) const DATA: &str = "data";
const BATCH: usize = 8 * 1024 * 1024;

pub type Have = HashMap<String, Rows>;

pub struct Fed {
    pub packed: Vec<u8>,
    pub more: bool,
}

pub(crate) struct Shape {
    pub all: Vec<String>,
    light: Vec<String>,
    pub key: Vec<String>,
}

pub(crate) fn private(table: &str) -> bool {
    LEFT_OUT.contains(&table)
}

fn tables(conn: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut names = conn
        .prepare("SELECT name FROM main.sqlite_master WHERE type = 'table' ORDER BY name")?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    names.retain(|name| !name.starts_with("sqlite_") && !private(name));
    Ok(names)
}

pub(crate) fn shape(conn: &Connection, table: &str) -> rusqlite::Result<Shape> {
    let (all, key) = columns(conn, table)?;
    let heavy = HEAVY.contains(&table);
    let mut light = all.clone();
    light.retain(|name| !heavy || name != DATA);
    let key = match key.len() == all.len() && heavy {
        true => light.clone(),
        false => key,
    };
    Ok(Shape { all, light, key })
}

fn each(
    conn: &Connection,
    table: &str,
    shape: &Shape,
    mut row: impl FnMut(String, u64, Vec<Value>) -> Result<()>,
) -> Result<()> {
    let at: Vec<usize> = shape
        .key
        .iter()
        .filter_map(|name| shape.light.iter().position(|column| column == name))
        .collect();
    let mut found = conn.prepare(&format!(
        "SELECT {} FROM main.{}",
        listed(&shape.light),
        quoted(table)
    ))?;
    let mut rows = found.query([])?;
    while let Some(next) = rows.next()? {
        let mut cells = Vec::with_capacity(shape.light.len());
        for n in 0..shape.light.len() {
            cells.push(cell(next.get_ref(n)?));
        }
        if table == "settings" {
            if let [Value::String(key), Value::String(value)] = cells.as_mut_slice() {
                *value = with_files(key, value, &mut name_of)?;
                if key == INDEX {
                    *value = without_current(value)?;
                }
            }
        }
        let mut hasher = DefaultHasher::new();
        hasher.write(&serde_json::to_vec(&cells)?);
        let id: Vec<&Value> = at.iter().map(|n| &cells[*n]).collect();
        row(serde_json::to_string(&id)?, hasher.finish(), cells)?;
    }
    Ok(())
}

fn setting_of(id: &str) -> String {
    let id: Vec<String> = serde_json::from_str(id).unwrap_or_default();
    id.into_iter().next().unwrap_or_default()
}

fn stays(key: &str) -> bool {
    own(key) || sound_keys().any(|sound| sound == key)
}

fn here(path: &Path, key: &str, before: Option<&str>) -> Result<HashMap<String, String>> {
    let mut all = HashMap::new();
    if let Some(before) = before {
        with_files(key, before, &mut |kind, file| {
            if source_of(path, kind, file).is_file() {
                all.extend(name_of(kind, file).map(|name| (name, file.to_owned())));
            }
            None
        })?;
    }
    Ok(all)
}

fn files(conn: &Connection, path: &Path) -> Result<Vec<(String, PathBuf)>> {
    let mut found = Vec::new();
    for key in file_keys() {
        if let Some(value) = setting(conn, &key)? {
            with_files(&key, &value, &mut |kind, file| {
                let from = source_of(path, kind, file);
                if from.is_file() {
                    found.extend(name_of(kind, file).map(|name| (name, from)));
                }
                None
            })?;
        }
    }
    found.sort();
    found.dedup();
    Ok(found)
}

fn new_files(conn: &Connection, path: &Path, had: &mut Rows, room: &mut usize) -> Result<Part> {
    let mut rows = Vec::new();
    for (name, from) in files(conn, path)? {
        if *room == 0 {
            break;
        }
        if had.contains_key(&name) {
            continue;
        }
        let data = std::fs::read(from)?;
        *room = room.saturating_sub(data.len().max(1));
        rows.push(vec![name.clone().into(), cell(ValueRef::Blob(&data))]);
        had.insert(name, 0);
    }
    Ok(Part {
        name: FILES.to_owned(),
        columns: ["name", DATA].map(str::to_owned).to_vec(),
        key: vec!["name".to_owned()],
        gone: Vec::new(),
        rows,
    })
}

pub(crate) fn keep_files(path: &Path, rows: &[Vec<Value>]) -> Result<()> {
    for row in rows {
        let [name, data] = row.as_slice() else {
            continue;
        };
        let Some(at) = name.as_str().and_then(|name| place_of(path, name)) else {
            continue;
        };
        if let Some(folder) = at.parent() {
            std::fs::create_dir_all(folder)?;
        }
        std::fs::write(at, bytes(data)?)?;
    }
    Ok(())
}

fn keep_read(conn: &Connection, part: &mut Part) -> Result<()> {
    let at = |name: &str| part.columns.iter().position(|column| column == name);
    let (Some(id), Some(read)) = (at("id"), at("read_at")) else {
        return Ok(());
    };
    let mut kept = conn.prepare("SELECT read_at FROM main.notices WHERE id = ?1")?;
    for row in part.rows.iter_mut().filter(|row| row[read].is_null()) {
        let before = kept.query_row([Held(&row[id])], |row| row.get::<_, Option<i64>>(0));
        row[read] = before.optional()?.flatten().into();
    }
    Ok(())
}

fn part(conn: &Connection, table: &str, before: &Rows) -> Result<(Part, Rows)> {
    let shape = shape(conn, table)?;
    let settings = table == "settings";
    let mut now = Rows::new();
    let mut rows = Vec::new();
    each(conn, table, &shape, |id, hash, cells| {
        if settings {
            if own(cells[0].as_str().unwrap_or_default()) {
                return Ok(());
            }
        }
        if before.get(&id) != Some(&hash) {
            rows.push(cells);
        }
        now.insert(id, hash);
        Ok(())
    })?;
    let mut gone: Vec<String> = before
        .keys()
        .filter(|id| !now.contains_key(*id))
        .cloned()
        .collect();
    gone.retain(|id| !settings || !stays(&setting_of(id)));
    let part = Part {
        name: table.to_owned(),
        columns: shape.light,
        key: shape.key,
        gone,
        rows,
    };
    Ok((part, now))
}

fn heavy(conn: &Connection, table: &str, had: &mut Rows, room: &mut usize) -> Result<Part> {
    let shape = shape(conn, table)?;
    let mut missing = Vec::new();
    each(conn, table, &shape, |id, hash, _| {
        if had.get(&id) != Some(&hash) {
            missing.push((id, hash));
        }
        Ok(())
    })?;
    let matched: Vec<String> = shape
        .key
        .iter()
        .map(|name| format!("{} IS ?", quoted(name)))
        .collect();
    let mut read = conn.prepare(&format!(
        "SELECT {}, length({DATA}) FROM main.{} WHERE {}",
        listed(&shape.all),
        quoted(table),
        matched.join(" AND ")
    ))?;
    let mut rows = Vec::new();
    for (id, hash) in missing {
        if *room == 0 {
            break;
        }
        let key: Vec<Value> = serde_json::from_str(&id)?;
        let (cells, size) = read.query_row(params_from_iter(key.iter().map(Held)), |row| {
            let cells = (0..shape.all.len())
                .map(|n| Ok(cell(row.get_ref(n)?)))
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok((cells, row.get::<_, i64>(shape.all.len())? as usize))
        })?;
        *room = room.saturating_sub(size.max(1));
        rows.push(cells);
        had.insert(id, hash);
    }
    Ok(Part {
        name: table.to_owned(),
        columns: shape.all,
        key: shape.key,
        gone: Vec::new(),
        rows,
    })
}

pub fn have(path: &Path) -> Result<Have> {
    let conn = Connection::open(path)?;
    conn.busy_timeout(Duration::from_secs(5))?;
    let read = conn.unchecked_transaction()?;
    let mut all = Have::new();
    for table in tables(&read)? {
        let mut rows = Rows::new();
        each(&read, &table, &shape(&read, &table)?, |id, hash, _| {
            rows.insert(id, hash);
            Ok(())
        })?;
        all.insert(table, rows);
    }
    let files = files(&read, path)?.into_iter().map(|(name, _)| (name, 0));
    all.insert(FILES.to_owned(), files.collect());
    Ok(all)
}

fn leave(part: &mut Part, waiting: &HashSet<String>) -> Result<()> {
    part.gone.retain(|id| !waiting.contains(id));
    let at: Vec<usize> = part
        .key
        .iter()
        .filter_map(|name| part.columns.iter().position(|column| column == name))
        .collect();
    let mut rows = Vec::with_capacity(part.rows.len());
    for row in part.rows.drain(..) {
        let id: Vec<&Value> = at.iter().map(|n| &row[*n]).collect();
        if !waiting.contains(&serde_json::to_string(&id)?) {
            rows.push(row);
        }
    }
    part.rows = rows;
    Ok(())
}

pub fn take(path: &Path, packed: &[u8]) -> Result<()> {
    let mut snapshot: Snapshot = unpack(packed)?;
    for part in snapshot.tables.iter().filter(|part| part.name == FILES) {
        keep_files(path, &part.rows)?;
    }
    let mut conn = Connection::open(path)?;
    conn.busy_timeout(Duration::from_secs(5))?;
    conn.pragma_update(None, "foreign_keys", "OFF")?;
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER, false)?;
    crate::cache::log_changes(&conn)?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let known = tables(&tx)?;
    let waiting = crate::edits::waiting(&tx)?;
    for part in &mut snapshot.tables {
        if !known.contains(&part.name) {
            continue;
        }
        if part.name == "settings" {
            let at = part.columns.iter().position(|name| name == "key");
            let at = at.ok_or_else(|| Error::Invalid("設定の形が違います".into()))?;
            part.rows
                .retain(|row| row[at].as_str().is_some_and(|key| !own(key)));
            part.gone.retain(|id| !stays(&setting_of(id)));
            for row in &mut part.rows {
                if let [Value::String(key), Value::String(value)] = row.as_mut_slice() {
                    let here = here(path, key, setting(&tx, key)?.as_deref())?;
                    *value = with_files(key, value, &mut |_, name| {
                        if let Some(file) = here.get(name) {
                            return Some(file.clone());
                        }
                        Some(place_of(path, name)?.to_string_lossy().into_owned())
                    })?;
                    if key == INDEX {
                        *value = with_current(value, setting(&tx, INDEX)?.as_deref())?;
                    }
                }
            }
        }
        if part.name == "notices" {
            keep_read(&tx, part)?;
        }
        if let Some(waiting) = waiting.get(&part.name) {
            leave(part, waiting)?;
        }
        if part.name != "settings" {
            take_part(&tx, part)?;
            continue;
        }
        let at = part.columns.iter().position(|name| name == "key");
        let keys = part.rows.iter().filter_map(|row| row[at?].as_str());
        let talks: Vec<String> = keys.filter(|key| is_talk(key)).map(str::to_owned).collect();
        let touched = talks.iter().filter_map(|key| chat_of(key));
        let touched: HashSet<String> = touched.map(str::to_owned).collect();
        let threads = roots::mark(&tx, &touched)?;
        take_part(&tx, part)?;
        if !talks.is_empty() {
            roots::seat(&tx, &touched, threads.as_deref())?;
        }
    }
    crate::edits::untangle_waiting(&tx)?;
    tx.commit()?;
    Ok(())
}

impl Store {
    pub fn feed(&self, had: &mut Have) -> Result<Option<Fed>> {
        self.feed_by(had, BATCH)
    }

    fn feed_by(&self, had: &mut Have, mut room: usize) -> Result<Option<Fed>> {
        let read = self.conn.unchecked_transaction()?;
        let mut sent = Snapshot::default();
        for table in HEAVY {
            let had = had.entry(table.to_owned()).or_default();
            let part = heavy(&read, table, had, &mut room)?;
            if !part.rows.is_empty() {
                sent.tables.push(part);
            }
        }
        if let Some(path) = self.path() {
            let had = had.entry(FILES.to_owned()).or_default();
            let part = new_files(&read, path, had, &mut room)?;
            if !part.rows.is_empty() {
                sent.tables.push(part);
            }
        }
        if !sent.tables.is_empty() {
            return Ok(Some(Fed {
                packed: pack(&sent)?,
                more: true,
            }));
        }
        let none = Rows::new();
        for table in tables(&read)? {
            let (part, now) = part(&read, &table, had.get(&table).unwrap_or(&none))?;
            if !part.rows.is_empty() || !part.gone.is_empty() {
                sent.tables.push(part);
            }
            had.insert(table, now);
        }
        if sent.tables.is_empty() {
            return Ok(None);
        }
        Ok(Some(Fed {
            packed: pack(&sent)?,
            more: false,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{PRESETS, SCENE};
    use crate::{Scope, TaskDraft, TaskFilter};
    use std::path::PathBuf;

    struct Two {
        _dir: tempfile::TempDir,
        phone: Store,
        pc: PathBuf,
    }

    fn two() -> Two {
        let dir = tempfile::tempdir().unwrap();
        let phone = Store::open(dir.path().join("t8mz4q.sqlite3")).unwrap();
        let pc = dir.path().join("k92cvb.sqlite3");
        drop(Store::open(&pc).unwrap());
        Two {
            _dir: dir,
            phone,
            pc,
        }
    }

    impl Two {
        fn send(&self, had: &mut Have, room: usize) -> Vec<bool> {
            let mut sent = Vec::new();
            while let Some(fed) = self.phone.feed_by(had, room).unwrap() {
                take(&self.pc, &fed.packed).unwrap();
                sent.push(fed.more);
            }
            sent
        }

        fn sync(&self) {
            self.send(&mut have(&self.pc).unwrap(), BATCH);
        }

        fn titles(&self) -> Vec<String> {
            let s = Store::open(&self.pc).unwrap();
            let tasks = s.tasks(Scope::All, &TaskFilter::default()).unwrap();
            let mut titles: Vec<String> = tasks.into_iter().map(|task| task.title).collect();
            titles.sort();
            titles
        }
    }

    #[test]
    fn the_pc_follows_added_changed_and_removed_tasks() {
        let mut two = two();
        let first = two
            .phone
            .create_task(None, &TaskDraft::titled("w5hk8d"))
            .unwrap();
        let second = two
            .phone
            .create_task(None, &TaskDraft::titled("m5zx82"))
            .unwrap();
        two.sync();
        assert_eq!(two.titles(), ["m5zx82", "w5hk8d"]);
        two.phone.delete_task(&second.id).unwrap();
        two.phone
            .update_task(&first.id, &TaskDraft::titled("n4rj9w"))
            .unwrap();
        two.sync();
        assert_eq!(two.titles(), ["n4rj9w"]);
    }

    #[test]
    fn nothing_is_sent_when_the_pc_has_it_all() {
        let mut two = two();
        two.phone
            .create_task(None, &TaskDraft::titled("w5hk8d"))
            .unwrap();
        let mut had = have(&two.pc).unwrap();
        assert!(!two.send(&mut had, BATCH).is_empty());
        assert!(two.send(&mut had, BATCH).is_empty());
        assert!(two.send(&mut have(&two.pc).unwrap(), BATCH).is_empty());
    }

    #[test]
    fn an_open_window_of_the_pc_sees_the_tasks_that_arrive() {
        let mut two = two();
        let open = Store::open(&two.pc).unwrap();
        assert!(open.all_tasks().unwrap().is_empty());
        two.phone
            .create_task(None, &TaskDraft::titled("w5hk8d"))
            .unwrap();
        two.sync();
        assert_eq!(open.all_tasks().unwrap()[0].title, "w5hk8d");
    }

    #[test]
    fn files_arrive_a_few_at_a_time_and_before_their_tasks() {
        let mut two = two();
        let task = two
            .phone
            .create_task(None, &TaskDraft::titled("w5hk8d"))
            .unwrap();
        for (name, data) in [("b3xv7t.txt", "q7xk2mvp"), ("z6qp3n.txt", "j2k4ng9d")] {
            two.phone
                .add_attachment(&task.id, None, name, data.as_bytes())
                .unwrap();
        }
        let mut had = have(&two.pc).unwrap();
        assert_eq!(two.send(&mut had, 1), [true, true, false]);
        let pc = Store::open(&two.pc).unwrap();
        let files = pc.attachments(&task.id).unwrap();
        assert_eq!(files.len(), 2);
        for file in files {
            let data = pc.attachment_data(&file.id).unwrap();
            let there = two.phone.attachment_data(&file.id).unwrap();
            assert_eq!(data, there);
        }
    }

    #[test]
    fn a_profile_the_pc_only_reads_still_takes_what_the_phone_sends() {
        let mut two = two();
        let holder = crate::held::Holder {
            key: "h3nd8w".into(),
            name: "b3xv7t".into(),
        };
        let mut pc = Store::open(&two.pc).unwrap();
        let away = crate::held::away_to(&holder).to_string();
        pc.set_setting(crate::handover::AWAY, Some(&away)).unwrap();
        pc.set_setting("session.windows", Some("[]")).unwrap();
        crate::lock::enable(&mut pc).unwrap();
        two.phone.set_setting("theme", Some("dark")).unwrap();
        two.phone
            .set_setting("session.windows", Some("[1]"))
            .unwrap();
        two.phone.set_setting("mobile.pcs", Some("[]")).unwrap();
        two.sync();
        let pc = Store::open(&two.pc).unwrap();
        assert_eq!(pc.setting("theme").unwrap().as_deref(), Some("dark"));
        assert_eq!(
            pc.setting("session.windows").unwrap().as_deref(),
            Some("[]")
        );
        assert_eq!(pc.setting("mobile.pcs").unwrap(), None);
        assert!(crate::lock::is_enabled(&pc).unwrap());
        assert_eq!(pc.holder().unwrap(), Some(holder));
    }

    fn put(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn background_photos_and_sounds_of_the_phone_arrive_once() {
        let mut two = two();
        let sound = &format!("{}.sound.path", crate::face::Owner::Timer.key());
        let phone = two.phone.path().unwrap().to_owned();
        put(
            &phone.with_file_name("scenes/h3nd8w/b3xv7t.jpg"),
            "q7xk2mvp",
        );
        put(
            &phone.with_file_name("scenes/m5zx82/n4rj9w.jpg"),
            "r5vbn8qk",
        );
        put(
            &phone.with_extension("sounds").join("k92cvb/z6qp3n.wav"),
            "j2k4ng",
        );
        let presets = r#"[{"name":"c5drx9","scene":"file:scenes/m5zx82/n4rj9w.jpg"}]"#;
        for (key, value) in [
            (SCENE, "file:scenes/h3nd8w/b3xv7t.jpg"),
            (PRESETS, presets),
            (sound.as_str(), "k92cvb/z6qp3n.wav"),
        ] {
            two.phone.set_setting(key, Some(value)).unwrap();
        }
        let pc_folder = two._dir.path().join("p5kw78");
        std::fs::create_dir(&pc_folder).unwrap();
        two.pc = pc_folder.join("k92cvb.sqlite3");
        let pc = Store::open(&two.pc).unwrap();
        let mut had = have(&two.pc).unwrap();
        assert_eq!(two.send(&mut had, BATCH), [true, false]);

        let read = |file: &str| {
            assert!(Path::new(file).starts_with(&pc_folder));
            std::fs::read_to_string(file).unwrap()
        };
        let scene = pc.setting(SCENE).unwrap().unwrap();
        assert_eq!(read(scene.strip_prefix("file:").unwrap()), "q7xk2mvp");
        let presets: Value = serde_json::from_str(&pc.setting(PRESETS).unwrap().unwrap()).unwrap();
        let scene = presets[0]["scene"].as_str().unwrap();
        assert_eq!(read(scene.strip_prefix("file:").unwrap()), "r5vbn8qk");
        assert_eq!(read(&pc.setting(sound).unwrap().unwrap()), "j2k4ng");
        assert!(two.send(&mut have(&two.pc).unwrap(), BATCH).is_empty());
    }

    #[test]
    fn a_sound_of_the_pc_stays_when_the_phone_has_none() {
        let two = two();
        let mut pc = Store::open(&two.pc).unwrap();
        let sound = &format!("{}.sound.path", crate::face::Owner::Timer.key());
        pc.set_setting(sound, Some("/m5zx82/b3xv7t.wav")).unwrap();
        pc.set_setting("theme", Some("dark")).unwrap();
        two.sync();
        let kept = pc.setting(sound).unwrap();
        assert_eq!(kept.as_deref(), Some("/m5zx82/b3xv7t.wav"));
        assert_eq!(pc.setting("theme").unwrap(), None);
    }

    #[test]
    fn a_notice_read_on_the_pc_stays_read() {
        let mut two = two();
        two.phone
            .add_bot_check_in_notice("q7xk2mvp", "吾輩は猫である", "h3nd8w", "b3xv7t")
            .unwrap();
        two.sync();
        let mut pc = Store::open(&two.pc).unwrap();
        assert_eq!(pc.unread_notice_count().unwrap(), 1);
        pc.mark_all_notices_read().unwrap();
        two.sync();
        assert_eq!(pc.unread_notice_count().unwrap(), 0);
    }
}
