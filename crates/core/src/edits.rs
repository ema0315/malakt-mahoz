use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::time::Duration;

use rusqlite::config::DbConfig;
use rusqlite::types::{ToSql, ValueRef};
use rusqlite::{params_from_iter, Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::chats::THREADS;
use crate::feed::{keep_files, private, shape, Have, Shape, DATA};
use crate::handover::{name_of, setting, source_of, with_files, FILES, SOUND_FILES};
use crate::held::{own, HEARD};
use crate::snapshot::{cell, listed, quoted, unzipped, zipped, Held};
use crate::talks::{chat_of, follow_rows, is_talk, merged, Moved};
use crate::tree::{parent, untangle, Move, TREES};
use crate::{botcall, new_id, roots, Actor, Id, Result, Store};

pub const FORM: u64 = 1;

const BLOBS: &str = "blobs";
const BLOB_USERS: [&str; 2] = ["attachments", "schedule_files"];
const BATCH: i64 = 8 * 1024 * 1024;

pub struct Batch {
    pub id: String,
    pub packed: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Called {
    pub task: Id,
    pub comment: Id,
    pub bot: Id,
}

#[derive(Serialize, Deserialize)]
struct Edit {
    table: String,
    key: Vec<String>,
    id: String,
    made: bool,
    set: Option<BTreeMap<String, Value>>,
    #[serde(default)]
    was: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
struct Sent {
    files: Vec<Vec<Value>>,
    edits: Vec<Edit>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Received {
    Edits(Vec<Edit>),
    Sent(Sent),
}

impl From<Received> for Sent {
    fn from(received: Received) -> Self {
        match received {
            Received::Edits(edits) => Self {
                edits,
                ..Self::default()
            },
            Received::Sent(sent) => sent,
        }
    }
}

type Skipped = HashSet<(String, String)>;

#[derive(PartialEq, Eq)]
enum Wrote {
    Now,
    Before,
    Not,
}

fn open(path: &Path) -> Result<Connection> {
    let conn = Connection::open(path)?;
    conn.busy_timeout(Duration::from_secs(5))?;
    Ok(conn)
}

fn same_row(id: &str) -> Result<(Vec<Value>, String)> {
    let key: Vec<Value> = serde_json::from_str(id)?;
    let id = serde_json::to_string(&key)?;
    Ok((key, id))
}

fn matched(key: &[String]) -> String {
    let matched: Vec<String> = key
        .iter()
        .map(|name| format!("{} IS ?", quoted(name)))
        .collect();
    matched.join(" AND ")
}

fn changed(shape: &Shape, was: Option<&str>, now: Vec<Value>) -> Result<BTreeMap<String, Value>> {
    let was: Vec<Value> = match was {
        Some(was) => serde_json::from_str(was)?,
        None => Vec::new(),
    };
    Ok(shape
        .all
        .iter()
        .cloned()
        .zip(now)
        .enumerate()
        .filter(|(n, (_, now))| was.get(*n) != Some(now))
        .map(|(_, change)| change)
        .collect())
}

fn talk_before(table: &str, key: &[Value], was: Option<&str>) -> Result<Option<String>> {
    let talk = table == "settings" && key[0].as_str().is_some_and(is_talk);
    let Some(was) = was.filter(|_| talk) else {
        return Ok(None);
    };
    let was: Vec<Value> = serde_json::from_str(was)?;
    Ok(was[1].as_str().map(str::to_owned))
}

fn named(
    path: &Path,
    key: &str,
    value: &str,
    was: Option<&str>,
    files: &mut BTreeMap<String, Value>,
) -> Result<Option<String>> {
    let mut sent = HashSet::new();
    let was: Vec<Value> = was
        .map(serde_json::from_str)
        .transpose()?
        .unwrap_or_default();
    if let Some(was) = was.get(1).and_then(Value::as_str) {
        with_files(key, was, &mut |_, file| {
            sent.insert(file.to_owned());
            None
        })?;
    }
    let mut lost = false;
    let mut failed = None;
    let named = with_files(key, value, &mut |kind, file| {
        let from = source_of(path, kind, file);
        let name = name_of(kind, file).filter(|_| from.is_file());
        let Some(name) = name else {
            lost |= !sent.contains(file);
            return None;
        };
        if !sent.contains(file) && !files.contains_key(&name) {
            match std::fs::read(&from) {
                Ok(data) => {
                    files.insert(name.clone(), cell(ValueRef::Blob(&data)));
                }
                Err(why) => failed = Some(why),
            }
        }
        Some(name)
    })?;
    if let Some(why) = failed {
        return Err(why.into());
    }
    Ok((!lost).then_some(named))
}

fn on_phone(key: &str, value: &str) -> Result<String> {
    with_files(key, value, &mut |kind, name| match kind {
        SOUND_FILES => name.strip_prefix("sounds/").map(str::to_owned),
        _ => Some(name.to_owned()),
    })
}

fn choose(conn: &Connection) -> Result<Option<String>> {
    let going = conn
        .query_row(
            "SELECT batch FROM outbox WHERE batch <> '' LIMIT 1",
            [],
            |row| row.get(0),
        )
        .optional()?;
    if going.is_some() {
        return Ok(going);
    }
    let id = new_id();
    let files = conn.execute(
        "UPDATE outbox SET batch = ?1 WHERE batch = '' AND name = ?2 AND id IN (
             SELECT id FROM (
                 SELECT outbox.id, SUM(length(blobs.data)) OVER (ORDER BY outbox.id) - length(blobs.data) AS ahead
                 FROM outbox JOIN blobs ON blobs.hash = json_extract(outbox.id, '$[0]')
                 WHERE outbox.name = ?2 AND outbox.batch = ''
             ) WHERE ahead < ?3
         )",
        (&id, BLOBS, BATCH),
    )?;
    if files > 0 {
        return Ok(Some(id));
    }
    let rows = conn.execute("UPDATE outbox SET batch = ?1 WHERE batch = ''", [&id])?;
    Ok((rows > 0).then_some(id))
}

pub fn next(path: &Path, heard: Option<&str>) -> Result<Option<Batch>> {
    let mut conn = open(path)?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if let Some(heard) = heard {
        tx.execute(
            "DELETE FROM outbox WHERE batch = ?1 AND batch <> ''",
            [heard],
        )?;
        tx.execute("DELETE FROM outbox_packed WHERE batch = ?1", [heard])?;
    }
    let Some(batch) = choose(&tx)? else {
        tx.commit()?;
        return Ok(None);
    };
    let packed = tx
        .query_row(
            "SELECT packed FROM outbox_packed WHERE batch = ?1",
            [&batch],
            |row| row.get(0),
        )
        .optional()?;
    let packed = match packed {
        Some(packed) => packed,
        None => {
            let packed = zipped(&gather(path, &tx, &batch)?)?;
            tx.execute(
                "INSERT INTO outbox_packed(batch, packed) VALUES (?1, ?2)",
                (&batch, &packed),
            )?;
            packed
        }
    };
    tx.commit()?;
    Ok(Some(Batch { id: batch, packed }))
}

fn gather(path: &Path, tx: &Connection, batch: &str) -> Result<Sent> {
    let touched = tx
        .prepare("SELECT name, id, was FROM outbox WHERE batch = ?1 ORDER BY name, id")?
        .query_map([batch], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<Vec<(String, String, Option<String>)>>>()?;
    let mut shapes = HashMap::new();
    let mut edits = Vec::new();
    let mut files = BTreeMap::new();
    for (table, id, was) in touched {
        if !shapes.contains_key(&table) {
            shapes.insert(table.clone(), shape(tx, &table)?);
        }
        let shape = &shapes[&table];
        let (key, id) = same_row(&id)?;
        let mut now = tx
            .prepare_cached(&format!(
                "SELECT {} FROM main.{} WHERE {}",
                listed(&shape.all),
                quoted(&table),
                matched(&shape.key)
            ))?
            .query_row(params_from_iter(key.iter().map(Held)), |row| {
                (0..shape.all.len())
                    .map(|n| Ok(cell(row.get_ref(n)?)))
                    .collect::<rusqlite::Result<Vec<_>>>()
            })
            .optional()?;
        if table == "settings" {
            let key = key[0].as_str().unwrap_or_default();
            if let Some(Value::String(value)) = now.as_mut().map(|row| &mut row[1]) {
                match named(path, key, value, was.as_deref(), &mut files)? {
                    Some(named) => *value = named,
                    None => continue,
                }
            }
        }
        edits.push(Edit {
            key: shape.key.clone(),
            made: was.is_none(),
            was: talk_before(&table, &key, was.as_deref())?,
            set: now
                .map(|now| changed(shape, was.as_deref(), now))
                .transpose()?,
            table,
            id,
        });
    }
    Ok(Sent {
        files: files
            .into_iter()
            .map(|(name, data)| vec![name.into(), data])
            .collect(),
        edits,
    })
}

fn talk_key(edit: &Edit) -> Result<Option<String>> {
    if edit.table != "settings" {
        return Ok(None);
    }
    let (key, _) = same_row(&edit.id)?;
    Ok(key[0]
        .as_str()
        .filter(|key| is_talk(key))
        .map(str::to_owned))
}

fn put_talk(conn: &Connection, key: &str, edit: &Edit, moved: &mut Moved) -> Result<()> {
    let now = setting(conn, key)?;
    let mut was = edit.was.clone();
    let mut mine = match &edit.set {
        Some(set) => match set.get("value").and_then(Value::as_str) {
            Some(mine) => Some(mine.to_owned()),
            None => return Ok(()),
        },
        None => None,
    };
    if key == THREADS {
        for threads in [&mut was, &mut mine].into_iter().flatten() {
            *threads = follow_rows(threads, moved)?;
        }
    }
    let all = merged(key, was.as_deref(), now.as_deref(), mine.as_deref());
    if let Some(chat) = chat_of(key) {
        moved.insert(chat.to_owned(), all.moved);
    }
    match all.text {
        Some(text) => conn.execute(
            "INSERT OR REPLACE INTO settings(key, value) VALUES (?1, ?2)",
            [key, &text],
        )?,
        None => conn.execute("DELETE FROM settings WHERE key = ?1", [key])?,
    };
    Ok(())
}

fn put(conn: &Connection, edit: &Edit) -> Result<()> {
    let Some(set) = &edit.set else {
        return Ok(());
    };
    let known = shape(conn, &edit.table)?.all;
    let set: Vec<(&String, &Value)> = set
        .iter()
        .filter(|(name, _)| known.contains(name))
        .collect();
    if set.is_empty() {
        return Ok(());
    }
    let table = quoted(&edit.table);
    let names: Vec<String> = set.iter().map(|(name, _)| (*name).clone()).collect();
    let holes: Vec<String> = names
        .iter()
        .map(|name| format!("{} = ?", quoted(name)))
        .collect();
    let values: Vec<Held> = set.iter().map(|(_, value)| Held(value)).collect();
    let (id, _) = same_row(&edit.id)?;
    let id: Vec<Held> = id.iter().map(Held).collect();
    let all: Vec<&dyn ToSql> = values
        .iter()
        .chain(&id)
        .map(|value| value as &dyn ToSql)
        .collect();
    let there = conn.execute(
        &format!(
            "UPDATE OR REPLACE main.{table} SET {} WHERE {}",
            holes.join(", "),
            matched(&edit.key)
        ),
        &all[..],
    )?;
    if there == 0 && edit.made {
        conn.execute(
            &format!(
                "INSERT OR REPLACE INTO main.{table}({}) VALUES ({})",
                listed(&names),
                vec!["?"; names.len()].join(", ")
            ),
            &all[..values.len()],
        )?;
    }
    Ok(())
}

fn remove(conn: &Connection, edit: &Edit) -> Result<()> {
    let unused = match edit.table.as_str() {
        BLOBS => BLOB_USERS
            .map(|user| {
                format!(" AND NOT EXISTS (SELECT 1 FROM main.{user} WHERE hash = blobs.hash)")
            })
            .concat(),
        _ => String::new(),
    };
    let (id, _) = same_row(&edit.id)?;
    conn.execute(
        &format!(
            "DELETE FROM main.{} WHERE {}{unused}",
            quoted(&edit.table),
            matched(&edit.key)
        ),
        params_from_iter(id.iter().map(Held)),
    )?;
    Ok(())
}

fn lacks_parent(conn: &Connection, edit: &Edit) -> Result<bool> {
    let Some(set) = &edit.set else {
        return Ok(false);
    };
    let parents = conn
        .prepare(
            "SELECT \"table\", \"from\", COALESCE(\"to\", 'id') FROM pragma_foreign_key_list(?1)",
        )?
        .query_map([&edit.table], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?
        .collect::<rusqlite::Result<Vec<(String, String, String)>>>()?;
    for (parent, from, to) in parents {
        let Some(value) = set.get(&from).filter(|value| !value.is_null()) else {
            continue;
        };
        let there = conn
            .prepare(&format!(
                "SELECT 1 FROM main.{} WHERE {} = ?1",
                quoted(&parent),
                quoted(&to)
            ))?
            .exists([Held(value)])?;
        if !there {
            return Ok(true);
        }
    }
    Ok(false)
}

fn moves(conn: &Connection, table: &str, edits: &[&Edit]) -> Result<Vec<Move>> {
    let mut all = Vec::new();
    for edit in edits.iter().filter(|edit| edit.table == table) {
        let moved = edit.set.as_ref().and_then(|set| set.get("parent_id"));
        if moved.is_none_or(Value::is_null) {
            continue;
        }
        let (key, _) = same_row(&edit.id)?;
        let id = key[0].as_str().unwrap_or_default();
        if let Some(was) = parent(conn, table, id)? {
            all.push(Move { id: id.into(), was });
        }
    }
    Ok(all)
}

fn gone(table: &str, edits: &[&Edit]) -> Result<HashSet<String>> {
    let mut all = HashSet::new();
    for edit in edits {
        if edit.table == table && edit.set.is_none() {
            let (key, _) = same_row(&edit.id)?;
            all.extend(key[0].as_str().map(str::to_owned));
        }
    }
    Ok(all)
}

fn write(
    conn: &mut Connection,
    batch: &str,
    edits: &[Edit],
    skipped: &mut Skipped,
) -> Result<Wrote> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let heard: Option<String> = tx
        .query_row(
            "SELECT value FROM settings WHERE key = ?1",
            [HEARD],
            |row| row.get(0),
        )
        .optional()?;
    if heard.as_deref() == Some(batch) {
        return Ok(Wrote::Before);
    }
    tx.pragma_update(None, "defer_foreign_keys", "ON")?;
    let name = |edit: &Edit| (edit.table.clone(), edit.id.clone());
    let kept: Vec<&Edit> = edits
        .iter()
        .filter(|edit| !skipped.contains(&name(edit)))
        .collect();
    let (mut rows, mut moved) = (Vec::new(), Moved::new());
    let mut talks = Vec::new();
    for edit in &kept {
        talks.extend(talk_key(edit)?);
    }
    let touched: HashSet<String> = talks
        .iter()
        .filter_map(|key| chat_of(key))
        .map(str::to_owned)
        .collect();
    let threads = roots::mark(&tx, &touched)?;
    for edit in kept {
        match talk_key(edit)? {
            Some(key) => put_talk(&tx, &key, edit, &mut moved)?,
            None => rows.push(edit),
        }
    }
    if !talks.is_empty() {
        roots::seat(&tx, &touched, threads.as_deref())?;
    }
    let kept = rows;
    let mut moved = Vec::new();
    for table in TREES {
        moved.push((table, moves(&tx, table, &kept)?));
    }
    for edit in &kept {
        put(&tx, edit)?;
    }
    for (table, moves) in moved {
        untangle(&tx, table, moves, &gone(table, &kept)?)?;
    }
    let mut lost = Vec::new();
    for edit in &kept {
        if lacks_parent(&tx, edit)? {
            lost.push(name(edit));
        }
    }
    if !lost.is_empty() {
        skipped.extend(lost);
        return Ok(Wrote::Not);
    }
    let gone = kept.iter().filter(|edit| edit.set.is_none());
    let (files, rest): (Vec<_>, Vec<_>) = gone.partition(|edit| edit.table == BLOBS);
    for edit in rest.into_iter().chain(files) {
        remove(&tx, edit)?;
    }
    tx.execute(
        "INSERT OR REPLACE INTO settings(key, value) VALUES (?1, ?2)",
        [HEARD, batch],
    )?;
    tx.commit()?;
    Ok(Wrote::Now)
}

fn called(path: &Path, comments: &[Id]) -> Result<Vec<Called>> {
    if comments.is_empty() {
        return Ok(Vec::new());
    }
    let store = Store::open(path)?;
    let (_, imported) = store.comments_imported(comments, &[])?;
    let mut all = Vec::new();
    for id in comments.iter().filter(|id| !imported.contains(id)) {
        let Ok(comment) = store.comment(id) else {
            continue;
        };
        if comment.actor != Actor::Me {
            continue;
        }
        for call in botcall::called_by(&store, &comment)? {
            all.push(Called {
                task: comment.task_id.clone(),
                comment: comment.id.clone(),
                bot: call.bot,
            });
        }
    }
    Ok(all)
}

pub fn apply(path: &Path, batch: &str, packed: &[u8], had: &mut Have) -> Result<Vec<Called>> {
    let Sent { files, mut edits } = unzipped::<Received>(packed)?.into();
    keep_files(path, &files)?;
    let names = files.iter().filter_map(|file| file[0].as_str());
    had.entry(FILES.to_owned())
        .or_default()
        .extend(names.map(|name| (name.to_owned(), 0)));
    edits.retain(|edit| {
        let setting = same_row(&edit.id)
            .ok()
            .filter(|_| edit.table == "settings")
            .is_some_and(|(key, _)| key[0].as_str().is_none_or(own));
        !private(&edit.table) && !setting
    });
    for edit in edits.iter_mut().filter(|edit| edit.table == "settings") {
        let (key, _) = same_row(&edit.id)?;
        let value = edit.set.as_mut().and_then(|set| set.get_mut("value"));
        if let (Some(key), Some(Value::String(value))) = (key[0].as_str(), value) {
            *value = on_phone(key, value)?;
        }
    }
    for edit in &edits {
        had.entry(edit.table.clone())
            .or_default()
            .insert(edit.id.clone(), 0);
    }
    let mut conn = open(path)?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER, false)?;
    crate::cache::log_changes(&conn)?;
    let mut skipped = Skipped::new();
    loop {
        match write(&mut conn, batch, &edits, &mut skipped)? {
            Wrote::Now => break,
            Wrote::Before => return Ok(Vec::new()),
            Wrote::Not => {}
        }
    }
    drop(conn);
    let comments: Vec<Id> = edits
        .iter()
        .filter(|edit| edit.table == "comments" && edit.made && edit.set.is_some())
        .filter_map(|edit| Some(same_row(&edit.id).ok()?.0[0].as_str()?.to_owned()))
        .collect();
    called(path, &comments)
}

pub(crate) fn waiting(conn: &Connection) -> Result<HashMap<String, HashSet<String>>> {
    let mut all: HashMap<String, HashSet<String>> = HashMap::new();
    let mut found = conn.prepare("SELECT DISTINCT name, id FROM main.outbox")?;
    let mut rows = found.query([])?;
    while let Some(row) = rows.next()? {
        let (_, id) = same_row(&row.get::<_, String>(1)?)?;
        all.entry(row.get(0)?).or_default().insert(id);
    }
    Ok(all)
}

pub(crate) fn untangle_waiting(conn: &Connection) -> Result<()> {
    for table in TREES {
        let shape = shape(conn, table)?;
        let at = shape.all.iter().position(|name| name == "parent_id");
        let rows = conn
            .prepare(
                "SELECT id, was FROM main.outbox WHERE name = ?1 AND was IS NOT NULL
                 ORDER BY batch = '', id",
            )?
            .query_map([table], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<Vec<(String, String)>>>()?;
        let mut moves = Vec::new();
        for (id, was) in rows {
            let (key, _) = same_row(&id)?;
            let was: Vec<Value> = serde_json::from_str(&was)?;
            let was = at.and_then(|at| was.get(at)).and_then(Value::as_str);
            moves.push(Move {
                id: key[0].as_str().unwrap_or_default().into(),
                was: was.map(str::to_owned),
            });
        }
        untangle(conn, table, moves, &HashSet::new())?;
    }
    Ok(())
}

pub(crate) fn recorded(table: &str, shape: &Shape, row: &str, was: bool) -> String {
    let id: Vec<String> = shape
        .key
        .iter()
        .map(|name| format!("{row}.{}", quoted(name)))
        .collect();
    let id = format!("json_array({})", id.join(", "));
    let was = match was {
        true => {
            let cells: Vec<String> = shape
                .all
                .iter()
                .map(|name| match name == DATA {
                    true => "NULL".to_owned(),
                    false => format!("{row}.{}", quoted(name)),
                })
                .collect();
            format!("json_array({})", cells.join(", "))
        }
        false => "NULL".to_owned(),
    };
    format!(
        "INSERT INTO outbox(name, id, was, batch) SELECT '{table}', {id}, {was}, '' WHERE NOT EXISTS (
             SELECT 1 FROM outbox WHERE name = '{table}' AND id = {id} AND batch = ''
         );"
    )
}

impl Store {
    pub fn unsent(&self) -> Result<bool> {
        Ok(self
            .conn
            .prepare_cached("SELECT 1 FROM outbox LIMIT 1")?
            .exists([])?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feed::{have, take};
    use crate::handover::AWAY;
    use crate::held::{away_to, Holder, LENT};
    use crate::settings::SCENE;
    use crate::{chats, TaskDraft, TaskFilter};
    use serde_json::json;
    use std::path::PathBuf;

    struct Two {
        _dir: tempfile::TempDir,
        phone: Store,
        there: PathBuf,
        pc: Store,
        here: PathBuf,
        had: Have,
    }

    fn two() -> Two {
        let dir = tempfile::tempdir().unwrap();
        let there = dir.path().join("t8mz4q.sqlite3");
        let here = dir.path().join("k92cvb.sqlite3");
        let phone = Store::open(&there).unwrap();
        let mut pc = Store::open(&here).unwrap();
        let holder = Holder {
            key: "h3nd8w".into(),
            name: "b3xv7t".into(),
        };
        pc.set_setting(AWAY, Some(&away_to(&holder).to_string()))
            .unwrap();
        pc.follow_holder().unwrap();
        pc.set_setting(LENT, Some("1")).unwrap();
        let had = have(&here).unwrap();
        let mut two = Two {
            _dir: dir,
            phone,
            there,
            pc,
            here,
            had,
        };
        two.feed();
        two
    }

    impl Two {
        fn feed(&mut self) {
            while let Some(fed) = self.phone.feed(&mut self.had).unwrap() {
                take(&self.here, &fed.packed).unwrap();
            }
        }

        fn send(&mut self) -> Vec<Called> {
            let mut heard = None;
            let mut called = Vec::new();
            while let Some(batch) = next(&self.here, heard.as_deref()).unwrap() {
                called.extend(apply(&self.there, &batch.id, &batch.packed, &mut self.had).unwrap());
                heard = Some(batch.id);
            }
            assert!(!self.pc.unsent().unwrap());
            called
        }

        fn sync(&mut self) -> Vec<Called> {
            let called = self.send();
            self.feed();
            called
        }
    }

    fn row(id: &str) -> chats::Row {
        chats::Row {
            id: id.into(),
            ..chats::Row::default()
        }
    }

    fn titles(s: &Store) -> Vec<String> {
        let tasks = s.tasks(crate::Scope::All, &TaskFilter::default()).unwrap();
        let mut titles: Vec<String> = tasks.into_iter().map(|task| task.title).collect();
        titles.sort();
        titles
    }

    fn retitle(s: &mut Store, id: &str, title: &str) {
        let mut draft = TaskDraft::from(&s.task(id).unwrap());
        draft.title = title.into();
        s.update_task(id, &draft).unwrap();
    }

    #[test]
    fn tasks_comments_and_workspaces_changed_on_the_pc_are_written_on_the_phone() {
        let mut two = two();
        let place = two.pc.create_workspace(None, "x9g4b2").unwrap().id;
        let task = two
            .pc
            .create_task(Some(&place), &TaskDraft::titled("w5hk8d"))
            .unwrap()
            .id;
        two.pc.add_comment(&task, None, "m5zx82").unwrap();
        two.pc
            .add_attachment(&task, None, "z6qp3n.txt", b"j2k4ng9d")
            .unwrap();
        two.sync();
        assert_eq!(two.phone.workspace(&place).unwrap().name, "x9g4b2");
        assert_eq!(two.phone.comments(&task).unwrap()[0].body, "m5zx82");
        let file = two.phone.attachments(&task).unwrap().remove(0).id;
        assert_eq!(two.phone.attachment_data(&file).unwrap(), b"j2k4ng9d");
        two.pc.delete_workspace(&place).unwrap();
        two.sync();
        assert!(two.phone.workspaces().unwrap().is_empty());
        assert_eq!(titles(&two.phone), titles(&two.pc));
    }

    #[test]
    fn changes_to_different_parts_of_a_task_are_both_kept() {
        let mut two = two();
        let id = two
            .phone
            .create_task(None, &TaskDraft::titled("w5hk8d"))
            .unwrap()
            .id;
        two.feed();
        retitle(&mut two.pc, &id, "n4rj9w");
        let mut draft = TaskDraft::from(&two.phone.task(&id).unwrap());
        draft.description = "m5zx82".into();
        two.phone.update_task(&id, &draft).unwrap();
        two.sync();
        for s in [&two.phone, &two.pc] {
            let task = s.task(&id).unwrap();
            assert_eq!(
                (task.title.as_str(), task.description.as_str()),
                ("n4rj9w", "m5zx82")
            );
        }
    }

    #[test]
    fn a_change_waiting_on_the_pc_is_not_overwritten_by_the_phone() {
        let mut two = two();
        let id = two
            .phone
            .create_task(None, &TaskDraft::titled("w5hk8d"))
            .unwrap()
            .id;
        two.feed();
        retitle(&mut two.pc, &id, "n4rj9w");
        retitle(&mut two.phone, &id, "b3xv7t");
        two.feed();
        assert_eq!(two.pc.task(&id).unwrap().title, "n4rj9w");
        two.sync();
        assert_eq!(two.phone.task(&id).unwrap().title, "n4rj9w");
    }

    #[test]
    fn a_batch_sent_again_after_the_answer_was_lost_is_written_once() {
        let mut two = two();
        let id = two
            .pc
            .create_task(None, &TaskDraft::titled("w5hk8d"))
            .unwrap()
            .id;
        let first = next(&two.here, None).unwrap().unwrap();
        apply(&two.there, &first.id, &first.packed, &mut two.had).unwrap();
        two.phone.delete_task(&id).unwrap();
        let again = next(&two.here, None).unwrap().unwrap();
        assert_eq!(again.id, first.id);
        two.sync();
        assert!(titles(&two.phone).is_empty());
        assert!(titles(&two.pc).is_empty());
    }

    #[test]
    fn a_task_moved_while_its_batch_waits_is_kept_on_both() {
        let mut two = two();
        let id = two
            .pc
            .create_task(None, &TaskDraft::titled("w5hk8d"))
            .unwrap()
            .id;
        let first = next(&two.here, None).unwrap().unwrap();
        let place = two.pc.create_workspace(None, "x9g4b2").unwrap().id;
        two.pc.move_task(&id, Some(&place)).unwrap();
        let again = next(&two.here, None).unwrap().unwrap();
        assert_eq!((again.id, again.packed), (first.id, first.packed));
        two.sync();
        for s in [&two.phone, &two.pc] {
            assert_eq!(s.task(&id).unwrap().workspace_id.as_ref(), Some(&place));
        }
    }

    fn places<const N: usize>(two: &mut Two, names: [&str; N]) -> [Id; N] {
        let ids = names.map(|name| two.phone.create_workspace(None, name).unwrap().id);
        two.feed();
        ids
    }

    fn above(s: &Store, id: &str) -> Option<Id> {
        s.workspace(id).unwrap().parent_id
    }

    #[test]
    fn workspaces_moved_under_each_other_stay_where_the_phone_put_them() {
        for fed_first in [false, true] {
            let mut two = two();
            let [a, b] = places(&mut two, ["x9g4b2", "p5kw78"]);
            two.pc.move_workspace(&a, Some(&b)).unwrap();
            two.phone.move_workspace(&b, Some(&a)).unwrap();
            if fed_first {
                two.feed();
                assert_eq!(above(&two.pc, &a), None);
            }
            two.sync();
            for s in [&two.phone, &two.pc] {
                assert_eq!(above(s, &a), None);
                assert_eq!(above(s, &b).as_ref(), Some(&a));
            }
        }
    }

    #[test]
    fn a_workspace_put_back_does_not_go_with_its_deleted_parent() {
        let mut two = two();
        let [a, b, old] = places(&mut two, ["x9g4b2", "p5kw78", "c6tn3y"]);
        two.phone.move_workspace(&a, Some(&old)).unwrap();
        two.feed();
        two.pc.move_workspace(&a, Some(&b)).unwrap();
        two.pc.delete_workspace(&old).unwrap();
        two.phone.move_workspace(&b, Some(&a)).unwrap();
        two.sync();
        for s in [&two.phone, &two.pc] {
            assert_eq!(s.workspaces().unwrap().len(), 2);
            assert_eq!(above(s, &a), None);
            assert_eq!(above(s, &b).as_ref(), Some(&a));
        }
    }

    #[test]
    fn a_batch_of_only_edits_is_read() {
        let mut two = two();
        two.pc
            .create_task(None, &TaskDraft::titled("w5hk8d"))
            .unwrap();
        let batch = next(&two.here, None).unwrap().unwrap();
        let sent: Sent = unzipped(&batch.packed).unwrap();
        let packed = zipped(&sent.edits).unwrap();
        apply(&two.there, &batch.id, &packed, &mut two.had).unwrap();
        assert_eq!(titles(&two.phone), ["w5hk8d"]);
    }

    #[test]
    fn a_comment_on_a_task_the_phone_deleted_goes_with_the_task() {
        let mut two = two();
        let id = two
            .phone
            .create_task(None, &TaskDraft::titled("w5hk8d"))
            .unwrap()
            .id;
        two.feed();
        two.pc.add_comment(&id, None, "m5zx82").unwrap();
        two.pc
            .create_task(None, &TaskDraft::titled("n4rj9w"))
            .unwrap();
        two.phone.delete_task(&id).unwrap();
        two.sync();
        assert_eq!(titles(&two.phone), ["n4rj9w"]);
        assert_eq!(titles(&two.pc), ["n4rj9w"]);
        assert!(two.pc.comments(&id).unwrap().is_empty());
    }

    #[test]
    fn a_comment_to_a_bot_is_told_to_the_phone_once() {
        let mut two = two();
        let bot = two.phone.ai_bots().unwrap().remove(0);
        let id = two
            .phone
            .create_task(None, &TaskDraft::titled("w5hk8d"))
            .unwrap()
            .id;
        two.feed();
        let body = format!("@{} m5zx82", crate::mention::handle(&bot.name));
        let comment = two.pc.add_comment(&id, None, &body).unwrap().id;
        let called = Called {
            task: id,
            comment,
            bot: bot.id,
        };
        assert_eq!(two.sync(), [called]);
        assert!(two.sync().is_empty());
    }

    #[test]
    fn settings_follow_the_change_and_those_of_the_pc_stay() {
        let mut two = two();
        two.pc.set_setting("theme", Some("dark")).unwrap();
        two.pc.set_setting("ai.chat", Some("k92cvb")).unwrap();
        two.sync();
        assert_eq!(two.phone.setting("theme").unwrap().as_deref(), Some("dark"));
        assert_eq!(two.phone.setting("ai.chat").unwrap(), None);
    }

    #[test]
    fn a_background_and_a_sound_chosen_on_the_pc_arrive_on_the_phone() {
        let mut two = two();
        let chosen = two._dir.path().join("p5kw78");
        std::fs::create_dir(&chosen).unwrap();
        let sound = &format!("{}.sound.path", crate::face::Owner::Timer.key());
        let picture = chosen.join("b3xv7t.jpg").to_string_lossy().into_owned();
        let tone = chosen.join("z6qp3n.wav").to_string_lossy().into_owned();
        std::fs::write(&picture, "q7xk2mvp").unwrap();
        std::fs::write(&tone, "j2k4ng").unwrap();
        let scene = format!("file:{picture}");
        two.pc.set_setting(SCENE, Some(&scene)).unwrap();
        two.pc.set_setting(sound, Some(&tone)).unwrap();
        two.sync();

        let there = two.phone.setting(SCENE).unwrap().unwrap();
        let there = there.strip_prefix("file:").unwrap();
        let read = |kind: &str, file: &str| {
            assert!(!Path::new(file).is_absolute());
            std::fs::read_to_string(source_of(&two.there, kind, file)).unwrap()
        };
        assert_eq!(read("scenes", there), "q7xk2mvp");
        let there = two.phone.setting(sound).unwrap().unwrap();
        assert_eq!(read(SOUND_FILES, &there), "j2k4ng");
        assert_eq!(two.pc.setting(SCENE).unwrap(), Some(scene));
        assert_eq!(two.pc.setting(sound).unwrap(), Some(tone));

        let gone = chosen.join("w4n9zt.wav").to_string_lossy().into_owned();
        two.pc.set_setting(sound, Some(&gone)).unwrap();
        two.sync();
        assert_eq!(two.phone.setting(sound).unwrap(), Some(there));

        two.pc.set_setting(sound, None).unwrap();
        two.sync();
        assert_eq!(two.phone.setting(sound).unwrap(), None);
    }

    #[test]
    fn chats_made_on_both_are_kept_on_both() {
        let mut two = two();
        for (s, id) in [(&mut two.phone, "h3nd8w"), (&mut two.pc, "b3xv7t")] {
            chats::save(s, id, &json!({"id": id, "items": []})).unwrap();
            chats::touch(s, row(id)).unwrap();
        }
        two.sync();
        for s in [&two.phone, &two.pc] {
            let mut ids: Vec<String> = chats::index(s)
                .unwrap()
                .chats
                .into_iter()
                .map(|row| row.id)
                .collect();
            ids.sort();
            assert_eq!(ids, ["b3xv7t", "h3nd8w"]);
            for id in ids {
                assert!(chats::load(s, &id).unwrap().is_some());
            }
        }
        let open = |s: &Store| chats::index(s).unwrap().current;
        assert_eq!(open(&two.phone).as_deref(), Some("h3nd8w"));
        assert_eq!(open(&two.pc).as_deref(), Some("b3xv7t"));
    }

    #[test]
    fn a_reply_that_ends_after_the_phone_left_is_sent_the_next_time() {
        let mut two = two();
        let said = |rows: &[&str]| {
            let rows: Vec<Value> = rows
                .iter()
                .map(|text| json!({"k": "assistant", "t": text}))
                .collect();
            json!({"id": "k92cvb", "items": rows, "turns": []})
        };
        chats::save(&mut two.phone, "k92cvb", &said(&["w5hk8d"])).unwrap();
        two.sync();
        two.pc.set_setting(LENT, None).unwrap();
        chats::save(&mut two.pc, "k92cvb", &said(&["w5hk8d", "n4rj9w"])).unwrap();
        chats::save(&mut two.phone, "k92cvb", &said(&["w5hk8d", "m5zx82"])).unwrap();
        two.sync();
        for s in [&two.phone, &two.pc] {
            let chat = chats::load(s, "k92cvb").unwrap().unwrap();
            assert_eq!(chat, said(&["w5hk8d", "m5zx82", "n4rj9w"]));
        }
    }

    fn asked(rows: &[(i64, &str)]) -> Value {
        let both = |(at, reply): &(i64, &str)| {
            [
                json!({"k": "user", "t": "吾輩は猫である。", "at": at}),
                json!({"k": "assistant", "t": reply}),
            ]
        };
        let rows: Vec<Value> = rows.iter().flat_map(both).collect();
        json!({"id": "k92cvb", "items": rows, "turns": []})
    }

    fn thread(id: &str, at: usize, chat: &Value) -> chats::ThreadInfo {
        let of = chats::ThreadOf::new("k92cvb", at);
        chats::ThreadInfo {
            id: id.into(),
            of: of.seated_in(chat["items"].as_array().unwrap()),
            bot: None,
            replies: 1,
            updated: 1,
            failed: false,
        }
    }

    fn thread_asks(s: &Store) -> Vec<(String, Value)> {
        let chat = chats::load(s, "k92cvb").unwrap().unwrap();
        let threads = chats::threads(s).unwrap().into_iter();
        let mut all: Vec<_> = threads
            .map(|one| (one.id, chat["items"][one.of.at]["at"].clone()))
            .collect();
        all.sort_by(|a, b| a.0.cmp(&b.0));
        all
    }

    #[test]
    fn a_thread_made_on_the_pc_after_its_chat_was_sent_stays_on_its_message() {
        let mut two = two();
        let first = asked(&[(1, "h3nd8w")]);
        chats::save(&mut two.phone, "k92cvb", &first).unwrap();
        two.sync();
        let on_phone = asked(&[(1, "h3nd8w"), (2, "m5zx82")]);
        let on_pc = asked(&[(1, "h3nd8w"), (3, "w5hk8d")]);
        chats::save(&mut two.phone, "k92cvb", &on_phone).unwrap();
        chats::save(&mut two.pc, "k92cvb", &on_pc).unwrap();
        two.send();
        chats::put_thread(&mut two.pc, thread("t8mz4q", 2, &on_pc)).unwrap();
        two.sync();
        two.sync();
        for s in [&two.phone, &two.pc] {
            assert_eq!(thread_asks(s), [("t8mz4q".to_owned(), json!(3))]);
        }
    }

    #[test]
    fn a_thread_of_the_phone_stays_on_its_message_when_a_late_reply_comes_before_it() {
        let mut two = two();
        let asks = asked(&[(1, "h3nd8w"), (2, "m5zx82")])["items"].clone();
        let said = |rows: &[usize]| {
            let rows: Vec<Value> = rows.iter().map(|n| asks[*n].clone()).collect();
            json!({"id": "k92cvb", "items": rows, "turns": []})
        };
        chats::save(&mut two.phone, "k92cvb", &said(&[0])).unwrap();
        two.sync();
        let on_phone = said(&[0, 2, 3]);
        chats::save(&mut two.phone, "k92cvb", &on_phone).unwrap();
        chats::put_thread(&mut two.phone, thread("t8mz4q", 2, &on_phone)).unwrap();
        chats::save(&mut two.pc, "k92cvb", &said(&[0, 1])).unwrap();
        two.sync();
        for s in [&two.phone, &two.pc] {
            let chat = chats::load(s, "k92cvb").unwrap().unwrap();
            let at = chats::threads(s).unwrap()[0].of.at;
            assert_eq!(chat["items"].as_array().unwrap().len(), 4);
            assert_eq!(chat["items"][at]["t"], "m5zx82");
        }
    }

    #[test]
    fn a_thread_waiting_to_be_sent_follows_a_chat_that_arrives() {
        let mut two = two();
        let on_pc = asked(&[(1, "h3nd8w"), (3, "w5hk8d")]);
        chats::save(&mut two.pc, "k92cvb", &on_pc).unwrap();
        two.sync();
        chats::put_thread(&mut two.pc, thread("t8mz4q", 2, &on_pc)).unwrap();
        let both = asked(&[(1, "h3nd8w"), (2, "m5zx82"), (3, "w5hk8d")]);
        chats::save(&mut two.phone, "k92cvb", &both).unwrap();
        two.feed();
        assert_eq!(thread_asks(&two.pc), [("t8mz4q".to_owned(), json!(3))]);
        two.sync();
        assert_eq!(thread_asks(&two.phone), [("t8mz4q".to_owned(), json!(3))]);
    }

    #[test]
    fn a_reply_kept_on_the_pc_after_a_message_arrived_moves_its_threads() {
        let mut two = two();
        let first = asked(&[(1, "h3nd8w")]);
        chats::save(&mut two.phone, "k92cvb", &first).unwrap();
        two.sync();
        let on_phone = asked(&[(1, "h3nd8w"), (2, "m5zx82")]);
        chats::save(&mut two.phone, "k92cvb", &on_phone).unwrap();
        two.sync();
        let on_pc = asked(&[(1, "h3nd8w"), (3, "w5hk8d")]);
        chats::put_thread(&mut two.pc, thread("t8mz4q", 2, &on_pc)).unwrap();
        let (was, mine) = (first.to_string(), on_pc.to_string());
        crate::talks::keep(&mut two.pc, &chats::key("k92cvb"), Some(&was), &mine).unwrap();
        let mut again = thread("t8mz4q", 2, &on_pc);
        again.replies = 2;
        chats::put_thread(&mut two.pc, again).unwrap();
        assert_eq!(thread_asks(&two.pc), [("t8mz4q".to_owned(), json!(3))]);
        two.sync();
        assert_eq!(thread_asks(&two.phone), [("t8mz4q".to_owned(), json!(3))]);
    }

    #[test]
    fn a_chat_deleted_on_the_pc_is_deleted_on_the_phone() {
        let mut two = two();
        let chat = json!({"id": "k92cvb", "items": []});
        chats::save(&mut two.phone, "k92cvb", &chat).unwrap();
        chats::touch(&mut two.phone, row("k92cvb")).unwrap();
        two.sync();
        chats::delete(&mut two.pc, "k92cvb").unwrap();
        two.sync();
        for s in [&two.phone, &two.pc] {
            assert!(chats::index(s).unwrap().chats.is_empty());
            assert!(chats::load(s, "k92cvb").unwrap().is_none());
        }
    }

    #[test]
    fn a_notice_removed_on_either_side_does_not_come_back() {
        let mut two = two();
        for key in ["h3nd8w", "b3xv7t"] {
            two.phone
                .add_bot_check_in_notice("q7xk2mvp", "吾輩は猫である", "m5zx82", key)
                .unwrap();
        }
        two.sync();
        let [first, second] = [0, 1].map(|at| two.phone.notices(10).unwrap()[at].id.clone());
        two.phone.remove_notice(&first).unwrap();
        two.sync();
        assert_eq!(two.pc.notices(10).unwrap().len(), 1);
        two.pc.remove_notice(&second).unwrap();
        two.sync();
        assert!(two.pc.notices(10).unwrap().is_empty());
        assert!(two.phone.notices(10).unwrap().is_empty());
    }

    #[test]
    fn the_pc_changes_nothing_after_the_phone_left() {
        let mut two = two();
        two.pc.set_setting(LENT, None).unwrap();
        assert!(two
            .pc
            .create_task(None, &TaskDraft::titled("w5hk8d"))
            .is_err());
        assert!(!two.pc.unsent().unwrap());
    }
}
