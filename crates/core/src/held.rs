use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::handover::AWAY;
use crate::{Result, Store};

pub const REFUSED: &str = "このプロファイルの持ち主はスマホです。スマホで変更してください";
pub const FED: &str = "owner.fed";

const OWN: [&str; 42] = [
    "lock.*",
    "owner.*",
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
    "ai.usage_shell",
    "ai.runs*",
    "ai.promo.hidden",
    "ai.agent_models",
    "ai.listed",
    "ai.model_names",
    "plugins.dirs",
    "plugins.approved",
    "reminders.enabled",
    "catch.*",
    "app_look.changed",
    "theme.changed",
];
const OPEN: [&str; 3] = ["task_log", "phones", "settings"];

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

fn triggers(conn: &Connection) -> rusqlite::Result<Vec<(String, String)>> {
    let mut all = Vec::new();
    let tables = conn
        .prepare("SELECT name FROM main.sqlite_master WHERE type = 'table'")?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let stop = format!("BEGIN SELECT RAISE(ABORT, '{REFUSED}'); END");
    for table in tables {
        if table.starts_with("sqlite_") || OPEN.contains(&table.as_str()) {
            continue;
        }
        for event in ["INSERT", "UPDATE", "DELETE"] {
            if table == "notices" && event == "UPDATE" {
                continue;
            }
            all.push((
                format!("held_{table}_{event}"),
                format!("AFTER {event} ON main.\"{table}\" {stop}"),
            ));
        }
    }
    for (event, row) in [("INSERT", "new"), ("UPDATE", "new"), ("DELETE", "old")] {
        let own = OWN
            .map(|own| format!("{row}.key GLOB '{own}'"))
            .join(" OR ");
        all.push((
            format!("held_settings_{event}"),
            format!("AFTER {event} ON main.settings WHEN NOT ({own}) {stop}"),
        ));
    }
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
}
