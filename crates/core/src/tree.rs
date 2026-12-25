use std::collections::HashSet;

use rusqlite::{Connection, OptionalExtension};

use crate::snapshot::quoted;
use crate::Result;

pub(crate) const TREES: [&str; 2] = ["workspaces", "tasks"];

pub(crate) struct Move {
    pub id: String,
    pub was: Option<String>,
}

pub(crate) fn parent(conn: &Connection, table: &str, id: &str) -> Result<Option<Option<String>>> {
    Ok(conn
        .prepare_cached(&format!(
            "SELECT parent_id FROM main.{} WHERE id = ?1",
            quoted(table)
        ))?
        .query_row([id], |row| row.get(0))
        .optional()?)
}

fn upward(conn: &Connection, table: &str, from: Option<String>) -> Result<Vec<String>> {
    let mut line = Vec::new();
    let mut next = from;
    while let Some(id) = next.take().filter(|id| !line.contains(id)) {
        let Some(above) = parent(conn, table, &id)? else {
            break;
        };
        line.push(id);
        next = above;
    }
    Ok(line)
}

fn circles(conn: &Connection, table: &str, id: &str) -> Result<bool> {
    let above = parent(conn, table, id)?.flatten();
    Ok(upward(conn, table, above)?.iter().any(|one| one == id))
}

pub(crate) fn untangle(
    conn: &Connection,
    table: &str,
    moves: Vec<Move>,
    gone: &HashSet<String>,
) -> Result<()> {
    let mut left = moves;
    loop {
        let mut found = None;
        for (n, one) in left.iter().enumerate() {
            if circles(conn, table, &one.id)? {
                found = Some(n);
                break;
            }
        }
        let Some(n) = found else {
            return Ok(());
        };
        let Move { id, was } = left.remove(n);
        let line = upward(conn, table, was.clone())?;
        let stays = !line.is_empty() && !line.iter().any(|one| gone.contains(one));
        conn.execute(
            &format!(
                "UPDATE main.{} SET parent_id = ?2 WHERE id = ?1",
                quoted(table)
            ),
            (&id, was.filter(|_| stays)),
        )?;
    }
}
