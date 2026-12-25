use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hasher};
use std::path::Path;
use std::time::Duration;

use rusqlite::config::DbConfig;
use rusqlite::{params_from_iter, Connection, TransactionBehavior};
use serde_json::Value;

use crate::handover::sound_keys;
use crate::held::own;
use crate::settings::{PRESETS, SCENE};
use crate::snapshot::{
    cell, columns, listed, pack, quoted, take_part, unpack, Held, Part, Rows, Snapshot,
};
use crate::{Error, Result, Store};

const LEFT_OUT: [&str; 7] = [
    "access_keys",
    "client_certs",
    "import_keys",
    "outbox",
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

pub(crate) fn only_there(key: &str, value: &str) -> bool {
    ([SCENE, PRESETS].contains(&key) && value.contains("file:"))
        || sound_keys().any(|sound| sound == key)
}

fn part(conn: &Connection, table: &str, before: &Rows) -> Result<(Part, Rows)> {
    let shape = shape(conn, table)?;
    let settings = table == "settings";
    let mut now = Rows::new();
    let mut rows = Vec::new();
    each(conn, table, &shape, |id, hash, cells| {
        if settings {
            let [key, value] = [0, 1].map(|n| cells[n].as_str().unwrap_or_default());
            if own(key) {
                return Ok(());
            }
            if only_there(key, value) {
                if let Some(kept) = before.get(&id) {
                    now.insert(id, *kept);
                }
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
    gone.retain(|id| !settings || !own(&setting_of(id)));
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
            part.gone.retain(|id| !own(&setting_of(id)));
        }
        if let Some(waiting) = waiting.get(&part.name) {
            leave(part, waiting)?;
        }
        take_part(&tx, part)?;
    }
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

    #[test]
    fn a_background_photo_of_the_phone_keeps_the_one_on_the_pc() {
        let mut two = two();
        let mut pc = Store::open(&two.pc).unwrap();
        pc.set_setting(SCENE, Some("file:/m5zx82/b3xv7t.jpg"))
            .unwrap();
        two.phone
            .set_setting(SCENE, Some("file:scenes/h3nd8w/b3xv7t.jpg"))
            .unwrap();
        two.sync();
        let scene = pc.setting(SCENE).unwrap();
        assert_eq!(scene.as_deref(), Some("file:/m5zx82/b3xv7t.jpg"));
    }
}
