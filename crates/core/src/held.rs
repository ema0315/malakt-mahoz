use malakt_words::mark;
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::chats::{INDEX, THREADS};
use crate::edits::recorded;
use crate::feed::{private, shape};
use crate::handover::AWAY;
use crate::snapshot::quoted;
use crate::{Result, Store};

pub const REFUSED: &str = mark!("持ち主のスマホでアプリを開いている間だけ変更できます");
pub const FED: &str = "owner.fed";
pub const LENT: &str = "owner.lent";
pub const HEARD: &str = "owner.heard";

const OWN: [&str; 46] = [
    "lock.*",
    "owner.*",
    "feel.*",
    "phones.*",
    "mobile.*",
    "session.*",
    "window.*",
    "panel.width",
    "sidebar.width",
    "main.*",
    "browser.tabs",
    "browser.tab_*",
    "browser.task_side*",
    "browser.downloads",
    "browser.download_rules",
    "browser.extensions",
    "browser.print",
    "pomodoro.window",
    "pomodoro.open",
    "timer.window",
    "timer.open",
    "term.profile",
    "update.*",
    "mcp.http*",
    "ai.chat",
    "ai.bot",
    "ai.ui",
    "ai.show_shell_pane",
    "ai.reveal_shell",
    "ai.shell",
    "ai.acp_shell",
    "ai.start_shells",
    "ai.usage_shell",
    "ai.runs*",
    "ai.paid.*",
    "ai.promo.hidden",
    "ai.agent_models",
    "ai.listed",
    "ai.model_names",
    "plugins.dirs",
    "plugins.approved",
    "plugins.files.*",
    "reminders.enabled",
    "catch.*",
    "app_look.changed",
    "theme.changed",
];
const TALKS: [&str; 3] = [INDEX, "ai.chat.*", THREADS];
const OPEN: [&str; 5] = ["outbox", "outbox_packed", "phones", "settings", "task_log"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Holder {
    pub key: String,
    #[serde(default)]
    pub name: String,
}

pub fn own(key: &str) -> bool {
    OWN.iter().any(|own| match own.strip_suffix('*') {
        Some(start) => key.starts_with(start),
        None => key == *own,
    })
}

pub fn away_to(holder: &Holder) -> Value {
    json!({ "phone": holder })
}

fn installed(conn: &Connection) -> rusqlite::Result<bool> {
    let mut found = conn.prepare("SELECT 1 FROM temp.sqlite_master WHERE name GLOB 'held_*'")?;
    found.exists([])
}

fn any_key(keys: &[&str], row: &str) -> String {
    let keys: Vec<String> = keys
        .iter()
        .map(|key| format!("{row}.key GLOB '{key}'"))
        .collect();
    keys.join(" OR ")
}

fn own_keys(row: &str) -> String {
    any_key(&OWN, row)
}

fn records(conn: &Connection, table: &str, own: &str) -> rusqlite::Result<[(String, String); 3]> {
    let shape = shape(conn, table)?;
    let key = |row: &str| {
        let key: Vec<String> = shape
            .key
            .iter()
            .map(|name| format!("{row}.{}", quoted(name)))
            .collect();
        format!("json_array({})", key.join(", "))
    };
    let when = |row: &str| match own {
        "" => String::new(),
        own => format!("WHEN NOT ({})", own.replace("new.", &format!("{row}."))),
    };
    let (made, was) = (
        recorded(table, &shape, "new", false),
        recorded(table, &shape, "old", true),
    );
    let moved = made.replace(
        "WHERE NOT EXISTS",
        &format!("WHERE {} <> {} AND NOT EXISTS", key("new"), key("old")),
    );
    let on = |event: &str, row: &str, body: &str| {
        (
            format!("held_{table}_{event}_kept"),
            format!(
                "AFTER {event} ON main.{} {} BEGIN {body} END",
                quoted(table),
                when(row)
            ),
        )
    };
    Ok([
        on("INSERT", "new", &made),
        on("UPDATE", "new", &format!("{was} {moved}")),
        on("DELETE", "old", &was),
    ])
}

fn parentless(conn: &Connection, table: &str, rows: &[&str]) -> rusqlite::Result<String> {
    let parents = conn
        .prepare(
            "SELECT \"table\", \"from\", COALESCE(\"to\", 'id') FROM pragma_foreign_key_list(?1)",
        )?
        .query_map([table], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<Vec<(String, String, String)>>>()?;
    let mut gone = vec!["0".to_owned()];
    for (parent, from, to) in &parents {
        let (parent, from, to) = (quoted(parent), quoted(from), quoted(to));
        gone.extend(rows.iter().map(|row| {
            format!(
                "({row}.{from} IS NOT NULL AND NOT EXISTS (SELECT 1 FROM {parent} WHERE {parent}.{to} = {row}.{from}))"
            )
        }));
    }
    Ok(gone.join(" OR "))
}

fn triggers(conn: &Connection) -> rusqlite::Result<Vec<(String, String)>> {
    let mut all = Vec::new();
    let tables = conn
        .prepare("SELECT name FROM main.sqlite_master WHERE type = 'table'")?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let stop = format!("BEGIN SELECT RAISE(ABORT, '{REFUSED}'); END");
    let lent = format!("EXISTS (SELECT 1 FROM settings WHERE key = '{LENT}')");
    for table in tables {
        if table.starts_with("sqlite_") || OPEN.contains(&table.as_str()) {
            continue;
        }
        let closed = private(&table);
        if !closed {
            all.extend(records(conn, &table, "")?);
        }
        for (event, rows) in [
            ("INSERT", &["new"][..]),
            ("UPDATE", &["old", "new"]),
            ("DELETE", &["old"]),
        ] {
            if table == "notices" && event == "UPDATE" {
                continue;
            }
            let open = match closed {
                true => format!("{lent} AND ({})", parentless(conn, &table, rows)?),
                false => lent.clone(),
            };
            all.push((
                format!("held_{table}_{event}"),
                format!("AFTER {event} ON main.\"{table}\" WHEN NOT ({open}) {stop}"),
            ));
        }
    }
    for (event, row) in [("INSERT", "new"), ("UPDATE", "new"), ("DELETE", "old")] {
        let own = own_keys(row);
        let talks = any_key(&TALKS, row);
        all.push((
            format!("held_settings_{event}"),
            format!("AFTER {event} ON main.settings WHEN NOT ({own} OR {talks} OR {lent}) {stop}"),
        ));
    }
    all.extend(records(conn, "settings", &own_keys("new"))?);
    Ok(all)
}

impl Store {
    pub fn holder(&self) -> Result<Option<Holder>> {
        let away = self
            .conn
            .prepare_cached("SELECT value FROM settings WHERE key = ?1")?
            .query_row([AWAY], |row| row.get::<_, String>(0))
            .optional()?;
        let Some(away) = away else {
            return Ok(None);
        };
        let away: Value = serde_json::from_str(&away)?;
        Ok(away
            .get("phone")
            .map(|phone| serde_json::from_value(phone.clone()))
            .transpose()?)
    }

    pub fn lent(&self) -> Result<bool> {
        Ok(self.setting(LENT)?.is_some())
    }

    pub fn follow_holder(&mut self) -> Result<bool> {
        let held = self.holder()?.is_some();
        if held != installed(&self.conn)? {
            let change: String = triggers(&self.conn)?
                .into_iter()
                .map(|(name, body)| match held {
                    true => format!("CREATE TEMP TRIGGER \"{name}\" {body};"),
                    false => format!("DROP TRIGGER IF EXISTS temp.\"{name}\";"),
                })
                .collect();
            self.conn.execute_batch(&change)?;
        }
        Ok(held)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{TaskDraft, TaskFilter};

    fn held() -> Store {
        let mut s = Store::open_in_memory().unwrap();
        s.create_task(None, &TaskDraft::titled("w5hk8d")).unwrap();
        let holder = Holder {
            key: "h3nd8w".into(),
            name: "b3xv7t".into(),
        };
        s.set_setting(AWAY, Some(&away_to(&holder).to_string()))
            .unwrap();
        assert_eq!(s.holder().unwrap(), Some(holder));
        assert!(s.follow_holder().unwrap());
        s
    }

    #[test]
    fn a_profile_held_by_a_phone_is_read_and_not_changed() {
        let mut s = held();
        let refused = s
            .create_task(None, &TaskDraft::titled("m5zx82"))
            .unwrap_err();
        assert_eq!(refused.to_string(), REFUSED);
        let tasks = s.tasks(crate::Scope::All, &TaskFilter::default()).unwrap();
        assert_eq!(tasks.len(), 1);
        assert!(s.delete_task(&tasks[0].id).is_err());
        assert!(s.set_setting("theme", Some("dark")).is_err());
    }

    #[test]
    fn a_task_with_records_of_the_pc_is_deleted_and_comes_back_while_the_phone_is_connected() {
        let mut s = Store::open_in_memory().unwrap();
        let place = s.create_workspace(None, "x9g4b2").unwrap().id;
        let task = s
            .create_task(Some(&place), &TaskDraft::titled("w5hk8d"))
            .unwrap()
            .id;
        let comment = s.add_comment(&task, None, "m5zx82").unwrap().id;
        let ticket = s.issue_ticket(&task, None).unwrap().id;
        s.conn
            .execute(
                "UPDATE tickets SET comment_id = ?1 WHERE id = ?2",
                [&comment, &ticket],
            )
            .unwrap();
        let import = |s: &Store| {
            s.conn.execute(
                "INSERT INTO import_keys(source, key, task_id) VALUES ('z6qp3n', 'j2k4ng', ?1)",
                [&task],
            )
        };
        import(&s).unwrap();
        s.undo_mark().unwrap();
        let away = away_to(&Holder {
            key: "h3nd8w".into(),
            name: "b3xv7t".into(),
        });
        s.set_setting(AWAY, Some(&away.to_string())).unwrap();
        s.follow_holder().unwrap();
        s.undo_mark().unwrap();
        assert!(s.delete_task(&task).is_err());

        s.set_setting(LENT, Some("1")).unwrap();
        let count = |s: &Store, table: &str| -> i64 {
            let count = format!("SELECT COUNT(*) FROM {table}");
            s.conn.query_row(&count, [], |row| row.get(0)).unwrap()
        };
        assert!(s.issue_ticket(&task, None).is_err());
        assert!(s.conn.execute("DELETE FROM tickets", []).is_err());
        assert!(s.conn.execute("DELETE FROM import_keys", []).is_err());
        s.undo_mark().unwrap();

        s.delete_task(&task).unwrap();
        assert_eq!((count(&s, "tickets"), count(&s, "import_keys")), (0, 0));
        assert!(s.undo().unwrap());
        assert_eq!(s.comments(&task).unwrap()[0].id, comment);
        assert_eq!(count(&s, "tickets"), 1);

        s.delete_comment(&comment).unwrap();
        assert_eq!(count(&s, "tickets WHERE comment_id IS NULL"), 1);
        s.delete_workspace(&place).unwrap();
        assert_eq!((count(&s, "tasks"), count(&s, "tickets")), (0, 0));
    }

    #[test]
    fn windows_and_the_lock_of_the_pc_are_still_kept() {
        let mut s = held();
        s.set_setting("session.windows", Some("[]")).unwrap();
        s.set_setting("ai.chat", Some("k92cvb")).unwrap();
        crate::lock::enable(&mut s).unwrap();
        s.add_phone("q7xk2mvp", "h3nd8w", true).unwrap();
    }

    #[test]
    fn a_profile_that_came_back_is_changed_again() {
        let mut s = held();
        s.set_setting(AWAY, None).unwrap();
        assert!(!s.follow_holder().unwrap());
        s.create_task(None, &TaskDraft::titled("m5zx82")).unwrap();
        s.set_setting("theme", Some("dark")).unwrap();
    }

    #[test]
    fn a_profile_handed_to_a_pc_is_not_held_by_a_phone() {
        let mut s = Store::open_in_memory().unwrap();
        s.set_setting(AWAY, Some(r#"{"pc":"b3xv7t"}"#)).unwrap();
        assert!(!s.follow_holder().unwrap());
        s.create_task(None, &TaskDraft::titled("w5hk8d")).unwrap();
    }

    #[test]
    fn only_the_settings_of_the_device_are_its_own() {
        assert!(own("browser.tab_icons"));
        assert!(own("ai.chat"));
        assert!(!own("ai.chat.k92cvb"));
        assert!(!own("ai.chats"));
        assert!(!own("theme"));
    }

    #[test]
    fn a_task_held_by_a_phone_is_not_rewritten() {
        let s = held();
        assert!(s
            .conn
            .execute("UPDATE tasks SET title = 'm5zx82'", [])
            .is_err());
    }
}
