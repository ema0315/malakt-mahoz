use malakt_words::say;
use std::collections::HashMap;

use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use super::{
    found, page, read_file, read_only, same_id, tree, Artifact, Composition, Files, Kind, Patch,
    Shelf,
};
use crate::actor::Actor;
use crate::attachment::{hash_of, pack, unpack};
use crate::model::{now_ms, Id};
use crate::{Error, Result, Store};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Version {
    pub artifact_id: Id,
    pub n: i64,
    pub title: String,
    pub kind: Kind,
    pub body: String,
    pub files: Vec<(String, String)>,
    pub by: String,
    pub restored: Option<i64>,
    pub added: i64,
    pub removed: i64,
    pub at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Object {
    pub artifact_id: Id,
    pub hash: String,
    #[serde(skip)]
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub artifact_id: Id,
    pub n: i64,
    pub title: String,
    pub own: bool,
    pub by: Actor,
    pub restored: Option<i64>,
    pub added: i64,
    pub removed: i64,
    pub at: i64,
    pub latest: bool,
}

pub fn by_name(by: &Actor) -> Option<String> {
    match by {
        Actor::Me => Some(say!("自分").into()),
        other => other.machine_name(),
    }
}

const COLUMNS: &str = "artifact_id, n, title, kind, body, files, by, restored, added, removed, at";

fn from_row(r: &Row) -> rusqlite::Result<Version> {
    let kind: String = r.get(3)?;
    let files: String = r.get(5)?;
    Ok(Version {
        artifact_id: r.get(0)?,
        n: r.get(1)?,
        title: r.get(2)?,
        kind: Kind::parse(&kind).unwrap_or_default(),
        body: r.get(4)?,
        files: serde_json::from_str(&files).unwrap_or_default(),
        by: r.get(6)?,
        restored: r.get(7)?,
        added: r.get(8)?,
        removed: r.get(9)?,
        at: r.get(10)?,
    })
}

pub(crate) fn install(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TEMP TABLE artifact_touched(id TEXT PRIMARY KEY NOT NULL);
         CREATE TEMP TRIGGER artifact_touched_insert AFTER INSERT ON main.artifacts BEGIN
             INSERT INTO artifact_touched(id) SELECT NEW.id
             WHERE NOT EXISTS (SELECT 1 FROM artifact_touched WHERE id = NEW.id);
         END;
         CREATE TEMP TRIGGER artifact_touched_update AFTER UPDATE OF title, kind, body
         ON main.artifacts BEGIN
             INSERT INTO artifact_touched(id) SELECT NEW.id
             WHERE NOT EXISTS (SELECT 1 FROM artifact_touched WHERE id = NEW.id);
         END;
         CREATE TEMP TRIGGER artifact_touched_file_insert AFTER INSERT ON main.artifact_files BEGIN
             INSERT INTO artifact_touched(id) SELECT NEW.artifact_id
             WHERE NOT EXISTS (SELECT 1 FROM artifact_touched WHERE id = NEW.artifact_id);
         END;
         CREATE TEMP TRIGGER artifact_touched_file_update AFTER UPDATE ON main.artifact_files BEGIN
             INSERT INTO artifact_touched(id) SELECT NEW.artifact_id
             WHERE NOT EXISTS (SELECT 1 FROM artifact_touched WHERE id = NEW.artifact_id);
         END;
         CREATE TEMP TRIGGER artifact_touched_file_delete AFTER DELETE ON main.artifact_files BEGIN
             INSERT INTO artifact_touched(id) SELECT OLD.artifact_id
             WHERE NOT EXISTS (SELECT 1 FROM artifact_touched WHERE id = OLD.artifact_id);
         END;",
    )?;
    Ok(())
}

pub(crate) fn seal(conn: &Connection, by: &Actor, restored: Option<(&str, i64)>) -> Result<()> {
    let mut touched: Vec<Id> = {
        let mut stmt = conn.prepare_cached("SELECT id FROM temp.artifact_touched ORDER BY id")?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    if let Some((id, _)) = restored {
        if !touched.iter().any(|known| same_id(known, id)) {
            touched.push(id.to_owned());
        }
    }
    if touched.is_empty() {
        return Ok(());
    }
    conn.execute("DELETE FROM temp.artifact_touched", [])?;
    let by = by.as_string();
    let at = now_ms();
    for id in touched {
        let from = restored.filter(|(of, _)| same_id(of, &id)).map(|(_, n)| n);
        record(conn, &id, &by, from, Some(at))?;
    }
    Ok(())
}

pub(crate) fn backfill(conn: &mut Connection) -> Result<()> {
    let missing: Vec<Id> = {
        let mut stmt = conn.prepare_cached(
            "SELECT id FROM artifacts a WHERE NOT EXISTS \
             (SELECT 1 FROM artifact_versions v WHERE v.artifact_id = a.id) ORDER BY id",
        )?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    if missing.is_empty() {
        return Ok(());
    }
    let tx = conn.transaction()?;
    for id in &missing {
        record(&tx, id, "", None, None)?;
    }
    tx.commit()?;
    Ok(())
}

fn own_files(conn: &Connection, id: &str) -> Result<Files> {
    let mut stmt = conn.prepare_cached(
        "SELECT path, data FROM artifact_files WHERE artifact_id = ?1 ORDER BY path",
    )?;
    let rows = stmt.query_map(params![id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn latest(conn: &Connection, id: &str) -> Result<Option<Version>> {
    Ok(conn
        .prepare_cached(&format!(
            "SELECT {COLUMNS} FROM artifact_versions WHERE artifact_id = ?1 ORDER BY n DESC LIMIT 1"
        ))?
        .query_row(params![id], from_row)
        .optional()?)
}

fn put_object(conn: &Connection, id: &str, hash: &str, bytes: &[u8]) -> Result<()> {
    let known: bool = conn
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM artifact_objects WHERE artifact_id = ?1 AND hash = ?2)",
        )?
        .query_row(params![id, hash], |r| r.get(0))?;
    if known {
        return Ok(());
    }
    let packed = pack(bytes)?;
    let (compressed, data) = match &packed {
        Some(packed) => (true, packed.as_slice()),
        None => (false, bytes),
    };
    conn.prepare_cached(
        "INSERT INTO artifact_objects(artifact_id, hash, size, compressed, data) \
         VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT(artifact_id, hash) DO NOTHING",
    )?
    .execute(params![id, hash, bytes.len() as i64, compressed, data])?;
    Ok(())
}

fn object(conn: &Connection, id: &str, hash: &str) -> Result<Vec<u8>> {
    let (size, compressed, data): (i64, bool, Vec<u8>) = conn
        .prepare_cached(
            "SELECT size, compressed, data FROM artifact_objects \
             WHERE artifact_id = ?1 COLLATE NOCASE AND hash = ?2",
        )?
        .query_row(params![id, hash], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()?
        .ok_or_else(|| {
            Error::NotFound(say!(
                "アーティファクト {id} のバージョンの中身 {hash}",
                id,
                hash
            ))
        })?;
    unpack(size, compressed, data)
        .filter(|bytes| hash_of(bytes) == hash)
        .ok_or_else(|| {
            Error::Invalid(say!(
                "アーティファクト {id} のバージョンの中身が壊れています",
                id
            ))
        })
}

pub fn line_change(before: &str, after: &str) -> (i64, i64) {
    let mut left: HashMap<&str, i64> = HashMap::new();
    for line in before.lines() {
        *left.entry(line).or_default() += 1;
    }
    let mut added = 0;
    for line in after.lines() {
        match left.get_mut(line) {
            Some(count) if *count > 0 => *count -= 1,
            _ => added += 1,
        }
    }
    (added, left.values().sum())
}

fn record(
    conn: &Connection,
    id: &str,
    by: &str,
    restored: Option<i64>,
    at: Option<i64>,
) -> Result<()> {
    let Some(artifact) = found(conn, id)? else {
        return Ok(());
    };
    let files = own_files(conn, &artifact.id)?;
    let body = hash_of(artifact.body.as_bytes());
    let tree: Vec<(String, String)> = files
        .iter()
        .map(|(path, data)| (path.clone(), hash_of(data)))
        .collect();
    let last = latest(conn, &artifact.id)?;
    if let Some(last) = last.as_ref().filter(|_| restored.is_none()) {
        if last.title == artifact.title
            && last.kind == artifact.kind
            && last.body == body
            && last.files == tree
        {
            return Ok(());
        }
    }
    put_object(conn, &artifact.id, &body, artifact.body.as_bytes())?;
    for ((_, data), (_, hash)) in files.iter().zip(&tree) {
        put_object(conn, &artifact.id, hash, data)?;
    }
    let (added, removed) = match &last {
        Some(last) if last.body == body => (0, 0),
        Some(last) => {
            let before = object(conn, &artifact.id, &last.body)?;
            line_change(&String::from_utf8_lossy(&before), &artifact.body)
        }
        None => line_change("", &artifact.body),
    };
    conn.prepare_cached(&format!(
        "INSERT INTO artifact_versions({COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)"
    ))?
    .execute(params![
        artifact.id,
        last.map_or(1, |last| last.n + 1),
        artifact.title,
        artifact.kind.as_str(),
        body,
        serde_json::to_string(&tree)?,
        by,
        restored,
        added,
        removed,
        at.unwrap_or(artifact.updated_at),
    ])?;
    Ok(())
}

fn versions_in(conn: &Connection, id: &str) -> Result<Vec<Version>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM artifact_versions WHERE artifact_id = ?1 COLLATE NOCASE ORDER BY n DESC"
    ))?;
    let rows = stmt.query_map(params![id], from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn version_in(conn: &Connection, id: &str, n: i64) -> Result<(Artifact, Files)> {
    let now =
        found(conn, id)?.ok_or_else(|| Error::NotFound(say!("アーティファクト"; "in").into()))?;
    let version = conn
        .prepare_cached(&format!(
            "SELECT {COLUMNS} FROM artifact_versions WHERE artifact_id = ?1 AND n = ?2"
        ))?
        .query_row(params![now.id, n], from_row)
        .optional()?
        .ok_or_else(|| {
            Error::NotFound(say!(
                "アーティファクト「{title}」のバージョン {n}",
                title = now.title,
                n
            ))
        })?;
    let body = String::from_utf8(object(conn, &now.id, &version.body)?).map_err(|_| {
        Error::Invalid(say!(
            "アーティファクト「{title}」のバージョン {n} の中身が文字ではありません",
            title = now.title,
            n
        ))
    })?;
    let mut files = Vec::with_capacity(version.files.len());
    for (path, hash) in &version.files {
        files.push((path.clone(), object(conn, &now.id, hash)?));
    }
    Ok((
        Artifact {
            title: version.title,
            kind: version.kind,
            body,
            updated_at: version.at,
            ..now
        },
        files,
    ))
}

fn holders(conn: &Connection, page: &str) -> Result<Vec<Id>> {
    let Some(own) = found(conn, page)? else {
        return Err(Error::NotFound(say!("アーティファクト"; "in").into()));
    };
    let mut ids = vec![own.id];
    ids.extend(
        tree(conn, page)?
            .into_iter()
            .filter(|(_, at)| at.is_some())
            .map(|(id, _)| id),
    );
    Ok(ids)
}

fn shown_in(conn: &Connection, page: &str, id: &str) -> Result<Id> {
    holders(conn, page)?
        .into_iter()
        .find(|held| same_id(held, id))
        .ok_or_else(|| Error::NotFound(say!("アーティファクト {page} の中の {id}", page, id)))
}

fn inside(shelf: Shelf, root: &str) -> Result<Vec<Id>> {
    let mut found = Vec::new();
    walk(shelf, root, root, &mut found)?;
    Ok(found)
}

fn walk(shelf: Shelf, root: &str, at: &str, found: &mut Vec<Id>) -> Result<()> {
    let Some(made) = shelf(at)?.filter(|a| a.kind == Kind::Composed) else {
        return Ok(());
    };
    let Ok(made) = Composition::parse(&made.body) else {
        return Ok(());
    };
    for id in made.ids() {
        if same_id(id, root) || found.iter().any(|known| same_id(known, id)) {
            continue;
        }
        if let Some(held) = shelf(id)? {
            found.push(held.id.clone());
            walk(shelf, root, &held.id, found)?;
        }
    }
    Ok(())
}

struct Then {
    old: Artifact,
    files: Files,
}

impl Then {
    fn of(conn: &Connection, page: &str, id: &str, n: i64) -> Result<Then> {
        let id = shown_in(conn, page, id)?;
        let (old, files) = version_in(conn, &id, n)?;
        Ok(Then { old, files })
    }

    fn shelf<'a>(&'a self, conn: &'a Connection) -> impl Fn(&str) -> Result<Option<Artifact>> + 'a {
        move |x: &str| {
            if same_id(x, &self.old.id) {
                Ok(Some(self.old.clone()))
            } else {
                found(conn, x)
            }
        }
    }

    fn shown(&self, conn: &Connection, page: &str, part: Option<&str>) -> Result<Artifact> {
        let shelf = self.shelf(conn);
        let missing = || Error::NotFound(say!("アーティファクト"; "in").into());
        let page = shelf(page)?.ok_or_else(missing)?;
        let Some(part) = part else {
            return Ok(page);
        };
        let held = inside(&shelf, &page.id)?
            .into_iter()
            .find(|held| same_id(held, part))
            .ok_or_else(|| {
                Error::NotFound(say!(
                    "アーティファクト {id} の部品 {part}",
                    id = page.id,
                    part
                ))
            })?;
        shelf(&held)?.ok_or_else(missing)
    }
}

fn version_page_in(
    conn: &Connection,
    page_id: &str,
    id: &str,
    n: i64,
    part: Option<&str>,
) -> Result<String> {
    let then = Then::of(conn, page_id, id, n)?;
    let shown = then.shown(conn, page_id, part)?;
    let shelf = then.shelf(conn);
    page(&shelf, &shown)
}

fn version_file_in(
    conn: &Connection,
    page_id: &str,
    id: &str,
    n: i64,
    part: Option<&str>,
    file: &str,
) -> Result<Option<Vec<u8>>> {
    let then = Then::of(conn, page_id, id, n)?;
    let shown = then.shown(conn, page_id, part)?;
    let mut holders = vec![shown.id.clone()];
    holders.extend(inside(&then.shelf(conn), &shown.id)?);
    for holder in holders {
        let held = if same_id(&holder, &then.old.id) {
            then.files
                .iter()
                .find(|(path, _)| path == file)
                .map(|(_, data)| data.clone())
        } else {
            read_file(conn, &holder, file)?
        };
        if held.is_some() {
            return Ok(held);
        }
    }
    Ok(None)
}

pub fn version_page_from(
    path: &std::path::Path,
    page: &str,
    id: &str,
    n: i64,
    part: Option<&str>,
) -> Result<String> {
    version_page_in(&read_only(path)?, page, id, n, part)
}

pub fn version_file_from(
    path: &std::path::Path,
    page: &str,
    id: &str,
    n: i64,
    part: Option<&str>,
    file: &str,
) -> Result<Option<Vec<u8>>> {
    version_file_in(&read_only(path)?, page, id, n, part, file)
}
impl Store {
    pub fn artifact_versions(&self, id: &str) -> Result<Vec<Version>> {
        let now = self.artifact(id)?;
        versions_in(&self.conn, &now.id)
    }

    pub fn artifact_history(&self, page: &str) -> Result<Vec<Entry>> {
        let ids = holders(&self.conn, page)?;
        let mut entries = Vec::new();
        for id in &ids {
            let versions = versions_in(&self.conn, id)?;
            let top = versions.first().map(|v| v.n);
            entries.extend(versions.into_iter().map(|v| Entry {
                own: same_id(&v.artifact_id, &ids[0]),
                latest: Some(v.n) == top,
                by: Actor::parse(&v.by),
                artifact_id: v.artifact_id,
                n: v.n,
                title: v.title,
                restored: v.restored,
                added: v.added,
                removed: v.removed,
                at: v.at,
            }));
        }
        entries.sort_by(|a, b| b.at.cmp(&a.at).then(b.n.cmp(&a.n)));
        Ok(entries)
    }

    pub fn artifact_version(&self, id: &str, n: i64) -> Result<(Artifact, Files)> {
        version_in(&self.conn, id, n)
    }

    pub fn artifact_version_page(
        &self,
        page: &str,
        id: &str,
        n: i64,
        part: Option<&str>,
    ) -> Result<String> {
        version_page_in(&self.conn, page, id, n, part)
    }

    pub fn artifact_version_file(
        &self,
        page: &str,
        id: &str,
        n: i64,
        part: Option<&str>,
        file: &str,
    ) -> Result<Option<Vec<u8>>> {
        version_file_in(&self.conn, page, id, n, part, file)
    }

    pub fn restore_artifact(&mut self, id: &str, n: i64) -> Result<Artifact> {
        let (old, files) = self.artifact_version(id, n)?;
        let patch = Patch {
            title: Some(old.title),
            kind: Some(old.kind),
            body: Some(old.body),
            replace_files: true,
            files,
            ..Default::default()
        };
        let mut all = self.write_artifacts(&[(old.id.as_str(), &patch)], Some((&old.id, n)))?;
        Ok(all.remove(0))
    }

    pub(crate) fn all_artifact_versions(&self) -> Result<Vec<Version>> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {COLUMNS} FROM artifact_versions ORDER BY artifact_id, n"
        ))?;
        let rows = stmt.query_map([], from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub(crate) fn all_artifact_objects(&self) -> Result<Vec<Object>> {
        let keys: Vec<(Id, String)> = {
            let mut stmt = self.conn.prepare_cached(
                "SELECT artifact_id, hash FROM artifact_objects ORDER BY artifact_id, hash",
            )?;
            let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        keys.into_iter()
            .map(|(artifact_id, hash)| {
                let data = object(&self.conn, &artifact_id, &hash)?;
                Ok(Object {
                    artifact_id,
                    hash,
                    data,
                })
            })
            .collect()
    }
}

pub(crate) fn restore(
    conn: &Connection,
    versions: &[Version],
    objects: &[Object],
    fresh: &dyn Fn(&str) -> bool,
) -> Result<()> {
    for object in objects.iter().filter(|o| fresh(&o.artifact_id)) {
        put_object(conn, &object.artifact_id, &object.hash, &object.data)?;
    }
    for v in versions.iter().filter(|v| fresh(&v.artifact_id)) {
        conn.prepare_cached(&format!(
            "INSERT INTO artifact_versions({COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)"
        ))?
        .execute(params![
            v.artifact_id,
            v.n,
            v.title,
            v.kind.as_str(),
            v.body,
            serde_json::to_string(&v.files)?,
            v.by,
            v.restored,
            v.added,
            v.removed,
            v.at,
        ])?;
    }
    Ok(())
}

pub(crate) fn has_versions(conn: &Connection, id: &str) -> Result<bool> {
    Ok(conn
        .prepare_cached("SELECT EXISTS(SELECT 1 FROM artifact_versions WHERE artifact_id = ?1)")?
        .query_row(params![id], |r| r.get(0))?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::artifact::{Composition, DirectEdit, Part, Wrote, MAIN_SLOT};

    fn body(text: &str) -> Patch {
        Patch {
            body: Some(text.into()),
            ..Default::default()
        }
    }

    fn numbers(store: &Store, id: &str) -> Vec<i64> {
        store
            .artifact_versions(id)
            .unwrap()
            .iter()
            .map(|v| v.n)
            .collect()
    }

    #[test]
    fn every_save_of_an_artifact_is_kept_as_a_new_version() {
        let mut store = Store::open_in_memory().unwrap();
        let made = store
            .create_artifact(None, "q7xk2mvp", Kind::Markdown, "吾輩は猫である。\n")
            .unwrap();
        store
            .update_artifact(&made.id, &body("吾輩は猫である。\n名前はまだ無い。\n"))
            .unwrap();
        store
            .update_artifact(
                &made.id,
                &Patch {
                    files: vec![("w8dz.txt".into(), b"r4ty".to_vec())],
                    ..Default::default()
                },
            )
            .unwrap();
        store
            .acting(Actor::ai("h2kd", None), |store| {
                store.update_artifact(&made.id, &body("名前はまだ無い。\n"))
            })
            .unwrap();
        let now = store.artifact(&made.id).unwrap();
        store
            .save_direct(
                &made.id,
                &[DirectEdit {
                    id: made.id.clone(),
                    at: now.updated_at,
                    wrote: Wrote::Blocks(vec![crate::direct::Piece::Html(
                        "<p>吾輩は猫である。</p>".into(),
                    )]),
                }],
            )
            .unwrap();
        store.update_artifact(&made.id, &Patch::default()).unwrap();

        let versions = store.artifact_versions(&made.id).unwrap();
        assert_eq!(
            versions.iter().map(|v| v.n).collect::<Vec<_>>(),
            [5, 4, 3, 2, 1]
        );
        assert_eq!(versions[1].by, "ai:h2kd");
        assert_eq!(versions[4].by, "me");
        assert_eq!((versions[3].added, versions[3].removed), (1, 0));
        assert_eq!((versions[2].added, versions[2].removed), (0, 0));
        assert_eq!((versions[1].added, versions[1].removed), (0, 1));
        let (first, files) = store.artifact_version(&made.id, 1).unwrap();
        assert_eq!(first.body, "吾輩は猫である。\n");
        assert!(files.is_empty());
        let (third, files) = store.artifact_version(&made.id, 3).unwrap();
        assert_eq!(third.body, "吾輩は猫である。\n名前はまだ無い。\n");
        assert_eq!(files, [("w8dz.txt".to_owned(), b"r4ty".to_vec())]);
        let (last, _) = store.artifact_version(&made.id, 5).unwrap();
        assert_eq!(last.body, store.artifact(&made.id).unwrap().body);
    }

    #[test]
    fn restoring_an_old_version_puts_it_on_top_and_keeps_every_version() {
        let mut store = Store::open_in_memory().unwrap();
        let made = store
            .create_artifact(None, "q7xk2mvp", Kind::Html, "<p>w3nq</p>")
            .unwrap();
        store
            .update_artifact(
                &made.id,
                &Patch {
                    title: Some("r4ty".into()),
                    body: Some("<p>h2kd</p>".into()),
                    files: vec![("app.js".into(), b"let a = 1;".to_vec())],
                    ..Default::default()
                },
            )
            .unwrap();
        let before = store.artifact_versions(&made.id).unwrap();

        let back = store.restore_artifact(&made.id, 1).unwrap();
        assert_eq!(back.title, "q7xk2mvp");
        assert_eq!(back.body, "<p>w3nq</p>");
        assert!(store.artifact_files(&made.id).unwrap().is_empty());
        let after = store.artifact_versions(&made.id).unwrap();
        assert_eq!(after.len(), 3);
        assert_eq!(after[0].restored, Some(1));
        assert_eq!(after[0].body, after[2].body);
        assert_eq!(after[1..], before[..]);

        store.restore_artifact(&made.id, 2).unwrap();
        assert_eq!(
            store.artifact_file(&made.id, "app.js").unwrap(),
            b"let a = 1;"
        );
        assert_eq!(numbers(&store, &made.id), [4, 3, 2, 1]);
    }

    #[test]
    fn restoring_a_version_with_the_content_on_top_still_adds_a_version() {
        let mut store = Store::open_in_memory().unwrap();
        let made = store
            .create_artifact(None, "q7xk2mvp", Kind::Markdown, "w3nq")
            .unwrap();
        store.update_artifact(&made.id, &body("h2kd")).unwrap();
        store.update_artifact(&made.id, &body("w3nq")).unwrap();
        assert_eq!(numbers(&store, &made.id), [3, 2, 1]);

        store.restore_artifact(&made.id, 1).unwrap();
        let after = store.artifact_versions(&made.id).unwrap();
        assert_eq!(numbers(&store, &made.id), [4, 3, 2, 1]);
        assert_eq!(after[0].restored, Some(1));
        assert_eq!(after[0].body, after[1].body);
    }

    #[test]
    fn undo_and_redo_put_new_versions_on_top() {
        let mut store = Store::open_in_memory().unwrap();
        let made = store
            .create_artifact(None, "q7xk2mvp", Kind::Markdown, "w3nq")
            .unwrap();
        store.undo_mark().unwrap();
        store.update_artifact(&made.id, &body("h2kd")).unwrap();
        store.undo_mark().unwrap();

        assert!(store.undo().unwrap());
        assert_eq!(store.artifact(&made.id).unwrap().body, "w3nq");
        assert_eq!(numbers(&store, &made.id), [3, 2, 1]);
        assert_eq!(store.artifact_version(&made.id, 3).unwrap().0.body, "w3nq");
        assert!(store.redo().unwrap());
        assert_eq!(store.artifact(&made.id).unwrap().body, "h2kd");
        assert_eq!(numbers(&store, &made.id), [4, 3, 2, 1]);
    }

    #[test]
    fn deleting_an_artifact_takes_its_history_and_undo_brings_it_back() {
        let mut store = Store::open_in_memory().unwrap();
        let made = store
            .create_artifact(None, "q7xk2mvp", Kind::Markdown, "w3nq")
            .unwrap();
        store.update_artifact(&made.id, &body("h2kd")).unwrap();
        store.undo_mark().unwrap();
        let kept = store.artifact_versions(&made.id).unwrap();

        store.delete_artifact(&made.id).unwrap();
        store.undo_mark().unwrap();
        assert!(store.all_artifact_versions().unwrap().is_empty());
        assert!(store.all_artifact_objects().unwrap().is_empty());

        assert!(store.undo().unwrap());
        assert_eq!(store.artifact_versions(&made.id).unwrap(), kept);
        assert_eq!(store.artifact_version(&made.id, 1).unwrap().0.body, "w3nq");
    }

    #[test]
    fn versions_stay_as_they_were_saved_while_the_artifact_is_there() {
        let mut store = Store::open_in_memory().unwrap();
        let made = store
            .create_artifact(None, "q7xk2mvp", Kind::Markdown, "w3nq")
            .unwrap();
        for sql in [
            "UPDATE artifact_versions SET title = 'r4ty'",
            "DELETE FROM artifact_versions",
            "UPDATE artifact_objects SET data = x'00'",
            "DELETE FROM artifact_objects",
        ] {
            assert!(store.conn.execute(sql, []).is_err(), "{sql}");
        }
        assert_eq!(numbers(&store, &made.id), [1]);
        assert_eq!(store.artifact_version(&made.id, 1).unwrap().0.body, "w3nq");
    }

    #[test]
    fn a_composed_page_lists_the_versions_of_its_parts_and_shows_an_old_part() {
        let mut store = Store::open_in_memory().unwrap();
        let part = store
            .create_artifact(None, "h2kd", Kind::Markdown, "吾輩は猫である。")
            .unwrap();
        let made = Composition {
            frame: None,
            parts: vec![Part {
                slot: MAIN_SLOT.into(),
                id: part.id.clone(),
            }],
        };
        let page = store
            .create_artifact(None, "q7xk2mvp", Kind::Composed, &made.body())
            .unwrap();
        store
            .acting(Actor::ai("r4ty", None), |store| {
                store.update_artifact(&part.id, &body("名前はまだ無い。"))
            })
            .unwrap();

        let history = store.artifact_history(&page.id).unwrap();
        let shown: Vec<(&str, i64, bool, bool)> = history
            .iter()
            .map(|e| (e.title.as_str(), e.n, e.own, e.latest))
            .collect();
        assert_eq!(
            shown,
            [
                ("h2kd", 2, false, true),
                ("q7xk2mvp", 1, true, true),
                ("h2kd", 1, false, false)
            ]
        );
        assert_eq!(history[0].by, Actor::ai("r4ty", None));
        assert!(store
            .artifact_page(&page.id)
            .unwrap()
            .contains("名前はまだ無い。"));
        let old = store
            .artifact_version_page(&page.id, &part.id, 1, None)
            .unwrap();
        assert!(old.contains("吾輩は猫である。"));
        assert!(!old.contains("名前はまだ無い。"));
    }

    #[test]
    fn an_old_composed_page_shows_the_parts_and_files_it_had() {
        let mut store = Store::open_in_memory().unwrap();
        let frame = store
            .create_artifact(
                None,
                "z3r8",
                Kind::Html,
                "<main><malakt-slot name=\"main\" as=\"page\"></malakt-slot></main>",
            )
            .unwrap();
        let mut part = |title: &str, text: &str, js: &[u8]| {
            store
                .create_artifact_with_files(
                    None,
                    title,
                    Kind::Html,
                    &format!("<p>{text}</p><script src=\"app.js\"></script>"),
                    &[("app.js".into(), js.to_vec())],
                )
                .unwrap()
        };
        let first = part("w3nq", "吾輩は猫である。", b"let a = 1;");
        let second = part("h2kd", "名前はまだ無い。", b"let a = 2;");
        let with = |part: &Artifact| Composition {
            frame: Some(frame.id.clone()),
            parts: vec![Part {
                slot: MAIN_SLOT.into(),
                id: part.id.clone(),
            }],
        };
        let page = store
            .create_artifact(None, "q7xk2mvp", Kind::Composed, &with(&first).body())
            .unwrap();
        store
            .update_artifact(&page.id, &body(&with(&second).body()))
            .unwrap();

        let old = store
            .artifact_version_page(&page.id, &page.id, 1, None)
            .unwrap();
        assert!(old.contains(&crate::artifact::part_path(&first.id)));
        assert!(!old.contains(&crate::artifact::part_path(&second.id)));
        let inner = store
            .artifact_version_page(&page.id, &page.id, 1, Some(&first.id))
            .unwrap();
        assert!(inner.contains("吾輩は猫である。"));
        for part in [None, Some(first.id.as_str())] {
            assert_eq!(
                store
                    .artifact_version_file(&page.id, &page.id, 1, part, "app.js")
                    .unwrap()
                    .unwrap(),
                b"let a = 1;"
            );
        }
        assert_eq!(
            store
                .artifact_version_file(&page.id, &page.id, 2, None, "app.js")
                .unwrap()
                .unwrap(),
            b"let a = 2;"
        );
    }

    #[test]
    fn an_old_version_serves_the_files_it_had() {
        let mut store = Store::open_in_memory().unwrap();
        let made = store
            .create_artifact_with_files(
                None,
                "q7xk2mvp",
                Kind::Html,
                "<script src=\"app.js\"></script>",
                &[("app.js".into(), b"let a = 1;".to_vec())],
            )
            .unwrap();
        store
            .update_artifact(
                &made.id,
                &Patch {
                    files: vec![("app.js".into(), b"let a = 2;".to_vec())],
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(
            store
                .artifact_version_file(&made.id, &made.id, 1, None, "app.js")
                .unwrap()
                .unwrap(),
            b"let a = 1;"
        );
        assert_eq!(
            store
                .artifact_version_file(&made.id, &made.id, 2, None, "app.js")
                .unwrap()
                .unwrap(),
            b"let a = 2;"
        );
    }

    #[test]
    fn history_goes_out_with_the_export_and_comes_back() {
        let mut store = Store::open_in_memory().unwrap();
        let made = store
            .create_artifact_with_files(
                None,
                "q7xk2mvp",
                Kind::Markdown,
                "w3nq",
                &[("a.txt".into(), b"h2kd".to_vec())],
            )
            .unwrap();
        store.update_artifact(&made.id, &body("r4ty")).unwrap();
        store.restore_artifact(&made.id, 1).unwrap();
        let mut bytes = std::io::Cursor::new(Vec::new());
        crate::archive::export(&store, &mut bytes).unwrap();

        let mut copy = Store::open_in_memory().unwrap();
        bytes.set_position(0);
        crate::archive::import(&mut copy, bytes.clone()).unwrap();
        assert_eq!(
            copy.artifact_versions(&made.id).unwrap(),
            store.artifact_versions(&made.id).unwrap()
        );
        assert_eq!(copy.artifact_version(&made.id, 2).unwrap().0.body, "r4ty");

        copy.update_artifact(&made.id, &body("w8dz")).unwrap();
        bytes.set_position(0);
        crate::archive::import(&mut copy, bytes).unwrap();
        assert_eq!(numbers(&copy, &made.id), [5, 4, 3, 2, 1]);
        assert_eq!(copy.artifact(&made.id).unwrap().body, "w3nq");
    }

    #[test]
    fn artifacts_saved_before_the_history_start_with_their_content_as_the_first_version() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("q7xk2mvp.sqlite3");
        let id = {
            let mut store = Store::open(&path).unwrap();
            store
                .create_artifact(None, "q7xk2mvp", Kind::Markdown, "w3nq")
                .unwrap()
                .id
        };
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(
                "DROP TRIGGER artifact_versions_kept; DROP TRIGGER artifact_objects_kept;
                 DELETE FROM artifact_versions; DELETE FROM artifact_objects;",
            )
            .unwrap();
        }
        let store = Store::open(&path).unwrap();
        let versions = store.artifact_versions(&id).unwrap();
        assert_eq!(versions.len(), 1);
        assert_eq!(versions[0].by, "");
        assert_eq!(versions[0].at, store.artifact(&id).unwrap().updated_at);
        assert_eq!(store.artifact_version(&id, 1).unwrap().0.body, "w3nq");
    }

    #[test]
    fn line_changes_count_added_and_removed_lines() {
        assert_eq!(line_change("a\nb\nc", "a\nc\nd\ne"), (2, 1));
        assert_eq!(line_change("", "a\nb"), (2, 0));
    }

    #[test]
    fn an_old_file_is_read_from_the_database_on_disk_and_says_who_saved_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("k3vn8rtc.db");
        let mut store = Store::open(&path).unwrap();
        let made = store
            .create_artifact_with_files(
                None,
                "q7xk2mvp",
                Kind::Html,
                "<p>吾輩は猫である</p>",
                &[("app.js".into(), b"let a = 1;".to_vec())],
            )
            .unwrap();
        assert_eq!(
            version_file_from(&path, &made.id, &made.id, 1, None, "app.js")
                .unwrap()
                .unwrap(),
            b"let a = 1;"
        );
        assert_eq!(by_name(&Actor::Me).as_deref(), Some("自分"));
        assert_eq!(by_name(&Actor::Command).as_deref(), Some("コマンド"));
    }
}
