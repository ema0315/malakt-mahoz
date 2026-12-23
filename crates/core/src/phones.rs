use crate::{new_id, now_ms, Error, Result, Store};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension, Row};

const COLUMNS: &str = "id, name, public_key, created_at, used_at, can_edit";

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Phone {
    pub id: String,
    pub name: String,
    pub public_key: String,
    pub created_at: i64,
    pub used_at: Option<i64>,
    pub can_edit: bool,
}

fn phone(row: &Row) -> rusqlite::Result<Phone> {
    Ok(Phone {
        id: row.get(0)?,
        name: row.get(1)?,
        public_key: row.get(2)?,
        created_at: row.get(3)?,
        used_at: row.get(4)?,
        can_edit: row.get(5)?,
    })
}

impl Store {
    pub fn phones(&self) -> Result<Vec<Phone>> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {COLUMNS} FROM phones ORDER BY created_at, id"
        ))?;
        let phones = stmt
            .query_map([], phone)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(phones)
    }

    pub fn phone_of_key(&self, public_key: &str) -> Result<Option<Phone>> {
        Ok(self
            .conn
            .prepare_cached(&format!(
                "SELECT {COLUMNS} FROM phones WHERE public_key = ?1"
            ))?
            .query_row(params![public_key], phone)
            .optional()?)
    }

    pub fn add_phone(&mut self, name: &str, public_key: &str, can_edit: bool) -> Result<Phone> {
        self.conn.execute(
            "INSERT INTO phones(id, name, public_key, created_at, can_edit) \
             VALUES (?1, ?2, ?3, ?4, ?5) \
             ON CONFLICT(public_key) DO UPDATE \
             SET name = excluded.name, can_edit = excluded.can_edit",
            params![new_id(), phone_name(name)?, public_key, now_ms(), can_edit],
        )?;
        self.phone_of_key(public_key)?
            .ok_or_else(|| Error::NotFound(format!("スマホ {name}")))
    }

    pub fn set_phone_can_edit(&mut self, id: &str, can_edit: bool) -> Result<()> {
        self.change_phone(
            id,
            "UPDATE phones SET can_edit = ?2 WHERE id = ?1",
            &can_edit,
        )
    }

    pub fn phone_used(&mut self, id: &str, at: i64) -> Result<()> {
        self.change_phone(id, "UPDATE phones SET used_at = ?2 WHERE id = ?1", &at)
    }

    pub fn remove_phone(&mut self, id: &str) -> Result<()> {
        let removed = self
            .conn
            .execute("DELETE FROM phones WHERE id = ?1", params![id])?;
        found(id, removed)
    }

    fn change_phone(&mut self, id: &str, sql: &str, value: &dyn rusqlite::ToSql) -> Result<()> {
        let changed = self.conn.execute(sql, params![id, value])?;
        found(id, changed)
    }
}

pub fn count_in(database: &std::path::Path) -> Option<usize> {
    let conn = Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
    conn.query_row("SELECT COUNT(*) FROM phones", [], |row| row.get(0))
        .ok()
}

fn found(id: &str, rows: usize) -> Result<()> {
    if rows == 0 {
        return Err(Error::NotFound(format!("スマホ {id}")));
    }
    Ok(())
}

fn phone_name(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(Error::Invalid("スマホの名前を入力してください".into()));
    }
    Ok(name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phones_are_kept_until_they_are_removed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("q7xk2mvp.sqlite3");
        let mut s = Store::open(&path).unwrap();
        let first = s.add_phone(" w3hn9tzc ", "key1", true).unwrap();
        let second = s.add_phone("h4v8qz", "key2", true).unwrap();
        assert_eq!(first.name, "w3hn9tzc");
        s.set_phone_can_edit(&first.id, false).unwrap();
        s.phone_used(&first.id, 700).unwrap();
        drop(s);

        let mut s = Store::open(&path).unwrap();
        let kept = s.phone_of_key("key1").unwrap().unwrap();
        assert_eq!(kept.name, "w3hn9tzc");
        assert!(!kept.can_edit);
        assert_eq!(count_in(&path), Some(2));
        assert!(second.can_edit);
        assert_eq!(kept.used_at, Some(700));
        assert_eq!(s.phones().unwrap(), [kept, second.clone()]);
        s.remove_phone(&first.id).unwrap();
        assert_eq!(s.phones().unwrap(), [second]);
        assert_eq!(s.phone_of_key("key1").unwrap(), None);
    }

    #[test]
    fn registering_the_same_phone_again_keeps_one_row() {
        let mut s = Store::open_in_memory().unwrap();
        let first = s.add_phone("w3hn9tzc", "key1", true).unwrap();
        let again = s.add_phone("h4v8qz", "key1", false).unwrap();
        assert_eq!(again.id, first.id);
        assert_eq!(again.name, "h4v8qz");
        assert!(!again.can_edit);
        assert_eq!(s.phones().unwrap().len(), 1);
    }

    #[test]
    fn undo_does_not_bring_a_removed_phone_back() {
        let mut s = Store::open_in_memory().unwrap();
        let phone = s.add_phone("w3hn9tzc", "key1", true).unwrap();
        s.remove_phone(&phone.id).unwrap();
        s.undo().unwrap();
        assert!(s.phones().unwrap().is_empty());
    }
}
