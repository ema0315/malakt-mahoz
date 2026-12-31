use malakt_words::say;
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::Hasher;
use std::io::{Read, Write};
use std::path::Path;

use base64::Engine;
use rusqlite::types::{ToSql, ToSqlOutput, Value as Cell, ValueRef};
use rusqlite::{params_from_iter, Connection};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{Error, Result, Store};

const LEFT_OUT: [&str; 12] = [
    "access_keys",
    "artifact_files",
    "artifact_objects",
    "artifact_versions",
    "blobs",
    "client_certs",
    "import_keys",
    "outbox",
    "outbox_packed",
    "phones",
    "task_log",
    "tickets",
];
const PRIVATE: [&str; 5] = ["lock.", "owner.", "phones.", "mobile.pcs", "feel."];

pub(crate) type Rows = HashMap<String, u64>;

#[derive(Default)]
pub struct Sent {
    tables: HashMap<String, Rows>,
}

impl Sent {
    pub fn is_empty(&self) -> bool {
        self.tables.is_empty()
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct Part {
    pub name: String,
    pub columns: Vec<String>,
    pub key: Vec<String>,
    pub gone: Vec<String>,
    pub rows: Vec<Vec<Value>>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct Snapshot {
    pub whole: bool,
    pub tables: Vec<Part>,
}

pub(crate) struct Held<'a>(pub &'a Value);

impl ToSql for Held<'_> {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        let bad = || rusqlite::Error::ToSqlConversionFailure(say!("コピーの値を読めません").into());
        Ok(match self.0 {
            Value::Null => ToSqlOutput::Owned(Cell::Null),
            Value::Bool(on) => ToSqlOutput::Owned(Cell::Integer(i64::from(*on))),
            Value::Number(n) => ToSqlOutput::Owned(match n.as_i64() {
                Some(n) => Cell::Integer(n),
                None => Cell::Real(n.as_f64().ok_or_else(bad)?),
            }),
            Value::String(text) => ToSqlOutput::Borrowed(ValueRef::Text(text.as_bytes())),
            other => ToSqlOutput::Owned(Cell::Blob(bytes(other).map_err(|_| bad())?)),
        })
    }
}

pub(crate) fn cell(value: ValueRef<'_>) -> Value {
    match value {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(n) => json!(n),
        ValueRef::Real(n) => json!(n),
        ValueRef::Text(text) => json!(String::from_utf8_lossy(text)),
        ValueRef::Blob(data) => {
            json!({"b": base64::prelude::BASE64_STANDARD.encode(data)})
        }
    }
}

pub(crate) fn bytes(cell: &Value) -> Result<Vec<u8>> {
    let data = cell["b"].as_str().unwrap_or_default();
    base64::prelude::BASE64_STANDARD
        .decode(data)
        .map_err(|_| Error::Invalid(say!("届いたファイルを読めません").into()))
}

pub(crate) fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

pub(crate) fn listed(names: &[String]) -> String {
    let names: Vec<String> = names.iter().map(|name| quoted(name)).collect();
    names.join(", ")
}

fn tables(conn: &Connection) -> rusqlite::Result<Vec<String>> {
    conn.prepare("SELECT name FROM main.sqlite_master WHERE type = 'table' ORDER BY name")?
        .query_map([], |row| row.get::<_, String>(0))?
        .filter(|name| {
            name.as_ref().map_or(true, |name| {
                !name.starts_with("sqlite_") && !LEFT_OUT.contains(&name.as_str())
            })
        })
        .collect()
}

pub(crate) fn columns(
    conn: &Connection,
    table: &str,
) -> rusqlite::Result<(Vec<String>, Vec<String>)> {
    let mut all = Vec::new();
    let mut key = Vec::new();
    let mut stmt = conn.prepare(&format!("PRAGMA main.table_info({})", quoted(table)))?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let name: String = row.get(1)?;
        if row.get::<_, i64>(5)? > 0 {
            key.push(name.clone());
        }
        all.push(name);
    }
    if key.is_empty() {
        key.clone_from(&all);
    }
    Ok((all, key))
}

fn hidden(table: &str, row: &[Value]) -> bool {
    table == "settings"
        && row[0]
            .as_str()
            .is_some_and(|key| PRIVATE.iter().any(|private| key.starts_with(private)))
}

fn part(conn: &Connection, table: &str, before: &Rows) -> Result<(Part, Rows)> {
    let (columns, key) = columns(conn, table)?;
    let at: Vec<usize> = key
        .iter()
        .filter_map(|name| columns.iter().position(|column| column == name))
        .collect();
    let mut part = Part {
        name: table.to_owned(),
        ..Part::default()
    };
    let mut now = Rows::new();
    let mut stmt = conn.prepare(&format!(
        "SELECT {} FROM main.{}",
        listed(&columns),
        quoted(table)
    ))?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let mut cells = Vec::with_capacity(columns.len());
        for n in 0..columns.len() {
            cells.push(cell(row.get_ref(n)?));
        }
        if hidden(table, &cells) {
            continue;
        }
        let mut hasher = DefaultHasher::new();
        hasher.write(&serde_json::to_vec(&cells)?);
        let hash = hasher.finish();
        let id: Vec<&Value> = at.iter().map(|n| &cells[*n]).collect();
        let id = serde_json::to_string(&id)?;
        if before.get(&id) != Some(&hash) {
            part.rows.push(cells);
        }
        now.insert(id, hash);
    }
    part.gone = before
        .keys()
        .filter(|id| !now.contains_key(*id))
        .cloned()
        .collect();
    part.columns = columns;
    part.key = key;
    Ok((part, now))
}

pub(crate) fn take_part(conn: &Connection, part: &Part) -> Result<()> {
    let (own, _) = columns(conn, &part.name)?;
    let table = quoted(&part.name);
    let same: Vec<usize> = (0..part.columns.len())
        .filter(|n| own.contains(&part.columns[*n]))
        .collect();
    let matched: Vec<String> = part
        .key
        .iter()
        .map(|name| format!("{} IS ?", quoted(name)))
        .collect();
    let mut drop = conn.prepare(&format!(
        "DELETE FROM main.{table} WHERE {}",
        matched.join(" AND ")
    ))?;
    for id in &part.gone {
        let id: Vec<Value> = serde_json::from_str(id)?;
        drop.execute(params_from_iter(id.iter().map(Held)))?;
    }
    let names: Vec<String> = same.iter().map(|n| part.columns[*n].clone()).collect();
    let holes = vec!["?"; names.len()].join(", ");
    let mut add = conn.prepare(&format!(
        "INSERT OR REPLACE INTO main.{table}({}) VALUES ({holes})",
        listed(&names)
    ))?;
    for row in &part.rows {
        add.execute(params_from_iter(same.iter().map(|n| Held(&row[*n]))))?;
    }
    Ok(())
}

pub(crate) fn pack(snapshot: &Snapshot) -> Result<Vec<u8>> {
    zipped(snapshot)
}

pub(crate) fn zipped<T: Serialize>(sent: &T) -> Result<Vec<u8>> {
    let mut packed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    serde_json::to_vec(sent)
        .map_err(std::io::Error::from)
        .and_then(|text| packed.write_all(&text))
        .and_then(|()| packed.finish())
        .map_err(|e| Error::Invalid(say!("プロファイルのコピーを作れませんでした: {e}", e = e)))
}

pub(crate) fn unpack(packed: &[u8]) -> Result<Snapshot> {
    unzipped(packed)
}

pub(crate) fn unzipped<T: DeserializeOwned>(packed: &[u8]) -> Result<T> {
    let mut text = Vec::new();
    flate2::read::ZlibDecoder::new(packed)
        .read_to_end(&mut text)
        .map_err(|e| Error::Invalid(say!("プロファイルのコピーを読めませんでした: {e}", e = e)))?;
    Ok(serde_json::from_slice(&text)?)
}

pub fn take(path: &Path, packed: &[u8]) -> Result<()> {
    drop(Store::open(path)?);
    let snapshot = unpack(packed)?;
    let mut conn = Connection::open(path)?;
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    conn.pragma_update(None, "foreign_keys", "OFF")?;
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let own = tables(&tx)?;
    if snapshot.whole {
        for table in &own {
            tx.execute(&format!("DELETE FROM main.{}", quoted(table)), [])?;
        }
    }
    for part in snapshot.tables.iter().filter(|p| own.contains(&p.name)) {
        take_part(&tx, part)?;
    }
    tx.commit()?;
    Ok(())
}

impl Store {
    pub fn snapshot(&self, sent: &mut Sent) -> Result<Vec<u8>> {
        let whole = sent.is_empty();
        let mut snapshot = Snapshot {
            whole,
            ..Snapshot::default()
        };
        let none = Rows::new();
        let mut now = HashMap::new();
        let read = self.conn.unchecked_transaction()?;
        for table in tables(&read)? {
            let before = sent.tables.get(&table).unwrap_or(&none);
            let (part, rows) = part(&read, &table, before)?;
            if !part.rows.is_empty() || !part.gone.is_empty() {
                snapshot.tables.push(part);
            }
            now.insert(table, rows);
        }
        drop(read);
        let packed = pack(&snapshot)?;
        sent.tables = now;
        Ok(packed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Scope, TaskDraft, TaskFilter};

    fn draft(title: &str) -> TaskDraft {
        TaskDraft {
            title: title.into(),
            ..Default::default()
        }
    }

    fn titles(path: &Path) -> Vec<String> {
        let s = Store::open(path).unwrap();
        let mut titles: Vec<String> = s
            .tasks(Scope::All, &TaskFilter::default())
            .unwrap()
            .into_iter()
            .map(|task| task.title)
            .collect();
        titles.sort();
        titles
    }

    #[test]
    fn a_snapshot_follows_added_changed_and_removed_rows() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path().join("k92cvb.sqlite3");
        let mut s = Store::open(dir.path().join("t8mz4q.sqlite3")).unwrap();
        s.ensure_self().unwrap();
        let first = s.create_task(None, &draft("w5hk8d")).unwrap();
        let second = s.create_task(None, &draft("m5zx82")).unwrap();
        s.add_comment(&first.id, None, "吾輩は猫である。").unwrap();
        let mut sent = Sent::default();
        let whole = s.snapshot(&mut sent).unwrap();
        take(&at, &whole).unwrap();
        assert_eq!(titles(&at), ["m5zx82", "w5hk8d"]);
        let copy = Store::open(&at).unwrap();
        let comments = copy.comments(&first.id).unwrap();
        assert_eq!(comments[0].body, "吾輩は猫である。");
        assert_eq!(copy.people().unwrap(), s.people().unwrap());
        drop(copy);

        s.delete_task(&second.id).unwrap();
        s.update_task(&first.id, &draft("n4rj9w")).unwrap();
        s.create_task(None, &draft("z6qp3n")).unwrap();
        let next = s.snapshot(&mut sent).unwrap();
        assert!(next.len() < whole.len());
        take(&at, &next).unwrap();
        assert_eq!(titles(&at), ["n4rj9w", "z6qp3n"]);
    }

    #[test]
    fn a_copy_names_the_account_a_workspace_is_synced_with() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path().join("k92cvb.sqlite3");
        let mut s = Store::open(dir.path().join("t8mz4q.sqlite3")).unwrap();
        let found = [crate::caldav::Found {
            href: "/w6hq2n/".into(),
            name: "w6hq2n".into(),
            read_only: false,
        }];
        let account = s
            .add_caldav_account("https://n4rj9w.example/", "h3nd8w", "b3xv7t", &[], &found)
            .unwrap();
        s.place_caldav_calendars(&account, &["/w6hq2n/".into()])
            .unwrap();
        take(&at, &s.snapshot(&mut Sent::default()).unwrap()).unwrap();
        let copy = Store::open(&at).unwrap();
        let labels = copy.sync_labels_of_workspaces().unwrap();
        assert_eq!(labels, s.sync_labels_of_workspaces().unwrap());
        assert_eq!(labels.len(), 1);
        assert_eq!(copy.caldav_accounts().unwrap(), [account]);
    }

    #[test]
    fn a_copy_without_the_account_still_names_the_calendar() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path().join("k92cvb.sqlite3");
        let mut s = Store::open(&at).unwrap();
        let found = [crate::caldav::Found {
            href: "/w6hq2n/".into(),
            name: "w6hq2n".into(),
            read_only: false,
        }];
        let account = s
            .add_caldav_account("https://n4rj9w.example/", "h3nd8w", "b3xv7t", &[], &found)
            .unwrap();
        s.place_caldav_calendars(&account, &["/w6hq2n/".into()])
            .unwrap();
        let of = |s: &Store| {
            let all = s.caldav_accounts_of_workspaces().unwrap();
            all.into_values().collect::<Vec<_>>()
        };
        assert_eq!(of(&s), [(account.id.clone(), true)]);
        s.conn.pragma_update(None, "foreign_keys", "OFF").unwrap();
        s.conn.execute("DELETE FROM caldav_accounts", []).unwrap();
        assert_eq!(of(&s), [(account.id.clone(), false)]);
        let labels = s.sync_labels_of_workspaces().unwrap();
        assert_eq!(labels.into_values().collect::<Vec<_>>(), ["「w6hq2n」"]);
        assert!(matches!(
            s.caldav_account(&account.id),
            Err(crate::Error::NotFound(what))
                if what == malakt_words::tell(crate::caldav::NO_ACCOUNT)
        ));
    }

    #[test]
    fn keys_phones_and_the_lock_stay_on_the_pc() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path().join("k92cvb.sqlite3");
        let mut s = Store::open(dir.path().join("t8mz4q.sqlite3")).unwrap();
        crate::lock::enable(&mut s).unwrap();
        s.add_phone("q7xk2mvp", "key1", true).unwrap();
        s.set_setting("phones.port", Some("47811")).unwrap();
        s.set_setting("theme", Some("dark")).unwrap();
        take(&at, &s.snapshot(&mut Sent::default()).unwrap()).unwrap();
        let copy = Store::open(&at).unwrap();
        assert!(copy.phones().unwrap().is_empty());
        assert_eq!(copy.setting("phones.port").unwrap(), None);
        assert_eq!(copy.setting("theme").unwrap().as_deref(), Some("dark"));
        assert!(!crate::lock::is_enabled(&copy).unwrap());
    }

    #[test]
    fn nothing_counts_as_sent_until_the_first_snapshot() {
        let s = Store::open_in_memory().unwrap();
        let mut sent = Sent::default();
        assert!(sent.is_empty());
        s.snapshot(&mut sent).unwrap();
        assert!(!sent.is_empty());
    }
}
