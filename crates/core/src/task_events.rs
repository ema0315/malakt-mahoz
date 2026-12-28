use malakt_words::say;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::actor::Actor;
use crate::model::{now_ms, Id, Status, CREATED_FIELD};
use crate::{Result, Store};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskEventKind {
    Added,
    Completed,
}

impl TaskEventKind {
    pub const ALL: [TaskEventKind; 2] = [TaskEventKind::Added, TaskEventKind::Completed];

    pub fn as_str(self) -> &'static str {
        match self {
            TaskEventKind::Added => "added",
            TaskEventKind::Completed => "completed",
        }
    }

    pub fn label(self) -> String {
        match self {
            TaskEventKind::Added => say!("タスクの追加").into(),
            TaskEventKind::Completed => say!("タスクの完了").into(),
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        TaskEventKind::ALL
            .into_iter()
            .find(|kind| kind.as_str() == text)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskEvent {
    pub task_id: Id,
    pub title: String,
    pub at: i64,
}

fn starts_bots(actor: &Actor) -> bool {
    !matches!(
        actor,
        Actor::Unknown | Actor::Sync(_) | Actor::Reminders | Actor::Ai { .. } | Actor::Bot { .. }
    )
}

fn starts_plugins(actor: &Actor) -> bool {
    starts_bots(actor) && !matches!(actor, Actor::Plugin(_))
}

impl Store {
    pub fn task_events(
        &self,
        kind: TaskEventKind,
        workspace: Option<&str>,
        after: i64,
    ) -> Result<Vec<TaskEvent>> {
        self.task_events_by(kind, workspace, after, i64::MAX, starts_bots)
    }

    fn task_events_by(
        &self,
        kind: TaskEventKind,
        workspace: Option<&str>,
        after: i64,
        upto: i64,
        counts: fn(&Actor) -> bool,
    ) -> Result<Vec<TaskEvent>> {
        let (field, value) = match kind {
            TaskEventKind::Added => (CREATED_FIELD, None),
            TaskEventKind::Completed => ("status", Some(Status::Completed.as_str())),
        };
        let mut stmt = self.conn.prepare_cached(
            "WITH RECURSIVE inside(id) AS ( \
                 SELECT id FROM workspaces WHERE id = ?4 \
                 UNION \
                 SELECT w.id FROM workspaces w JOIN inside ON w.parent_id = inside.id) \
             SELECT t.id, t.title, c.created_at, c.actor \
             FROM changes c JOIN tasks t ON t.id = c.task_id \
             WHERE c.created_at > ?1 AND c.created_at <= ?5 AND c.field = ?2 AND (?3 IS NULL OR c.new_value = ?3) \
             AND (?4 IS NULL OR t.workspace_id IN (SELECT id FROM inside)) \
             ORDER BY c.created_at, t.position, t.id",
        )?;
        let mut rows = stmt.query(params![after, field, value, workspace, upto])?;
        let mut events: Vec<TaskEvent> = Vec::new();
        while let Some(row) = rows.next()? {
            let actor: Actor = row.get(3)?;
            let task_id: Id = row.get(0)?;
            if !counts(&actor) || events.iter().any(|e| e.task_id == task_id) {
                continue;
            }
            events.push(TaskEvent {
                task_id,
                title: row.get(1)?,
                at: row.get(2)?,
            });
        }
        Ok(events)
    }

    pub fn start_plugin_events(&mut self, plugin: &str) -> Result<()> {
        for kind in TaskEventKind::ALL {
            self.plugin_events_seen(plugin, kind, now_ms() - 1)?;
        }
        Ok(())
    }

    pub fn forget_plugin_events(&mut self, plugin: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM plugin_task WHERE plugin = ?1", params![plugin])?;
        Ok(())
    }

    pub fn plugin_events_seen(
        &mut self,
        plugin: &str,
        kind: TaskEventKind,
        upto: i64,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO plugin_task(plugin, kind, seen) VALUES (?1, ?2, ?3) \
             ON CONFLICT(plugin, kind) DO UPDATE SET seen = excluded.seen",
            params![plugin, kind.as_str(), upto],
        )?;
        Ok(())
    }

    pub fn plugin_events(
        &mut self,
        plugin: &str,
        kind: TaskEventKind,
    ) -> Result<Option<(Vec<TaskEvent>, i64)>> {
        let latest: i64 = self.conn.query_row(
            "SELECT COALESCE(MAX(created_at), 0) FROM changes",
            [],
            |r| r.get(0),
        )?;
        let seen: Option<i64> = self
            .conn
            .prepare_cached("SELECT seen FROM plugin_task WHERE plugin = ?1 AND kind = ?2")?
            .query_row(params![plugin, kind.as_str()], |r| r.get(0))
            .optional()?;
        let Some(seen) = seen else {
            self.plugin_events_seen(plugin, kind, now_ms() - 1)?;
            return Ok(None);
        };
        if latest <= seen {
            return Ok(None);
        }
        let events = self.task_events_by(kind, None, seen, latest, starts_plugins)?;
        if events.is_empty() {
            self.plugin_events_seen(plugin, kind, latest)?;
            return Ok(None);
        }
        Ok(Some((events, latest)))
    }

    pub(crate) fn forget_task_events(&mut self, id: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM routine_task WHERE routine_id = ?1",
            params![id],
        )?;
        self.conn.execute(
            "INSERT INTO routine_task(routine_id, seen) \
             SELECT id, ?2 FROM bot_routines WHERE id = ?1 AND on_task != ''",
            params![id, now_ms() - 1],
        )?;
        Ok(())
    }

    pub(crate) fn see_task_events(&mut self) -> Result<()> {
        let watching = self.task_routines()?;
        if watching.is_empty() {
            return Ok(());
        }
        let latest: i64 = self.conn.query_row(
            "SELECT COALESCE(MAX(created_at), 0) FROM changes",
            [],
            |r| r.get(0),
        )?;
        for routine in watching {
            let Some(kind) = routine.task else {
                continue;
            };
            let seen: Option<i64> = self
                .conn
                .prepare_cached("SELECT seen FROM routine_task WHERE routine_id = ?1")?
                .query_row(params![routine.id], |r| r.get(0))
                .optional()?;
            let Some(seen) = seen else {
                self.forget_task_events(&routine.id)?;
                continue;
            };
            if latest <= seen {
                continue;
            }
            let mut events = self.task_events(kind, routine.workspace_id.as_deref(), seen)?;
            let found = !events.is_empty() && !routine.prompt.is_empty();
            if found {
                self.run_routine_now(&routine.id)?;
                let mut waiting = self.found_task_events(&routine.id)?;
                waiting.retain(|old| events.iter().all(|new| new.task_id != old.task_id));
                waiting.append(&mut events);
                self.conn.execute(
                    "UPDATE routine_task SET found = ?2 WHERE routine_id = ?1",
                    params![routine.id, serde_json::to_string(&waiting)?],
                )?;
            }
            self.conn.execute(
                "UPDATE routine_task SET seen = ?2 WHERE routine_id = ?1",
                params![routine.id, latest],
            )?;
        }
        Ok(())
    }

    pub(crate) fn found_task_events(&self, id: &str) -> Result<Vec<TaskEvent>> {
        let found: Option<String> = self
            .conn
            .prepare_cached("SELECT found FROM routine_task WHERE routine_id = ?1 AND found != ''")?
            .query_row(params![id], |r| r.get(0))
            .optional()?;
        Ok(match found {
            Some(found) => serde_json::from_str(&found)?,
            None => Vec::new(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::routine::RoutinePatch;
    use crate::TaskDraft;

    fn titles(s: &Store, kind: TaskEventKind, workspace: Option<&str>) -> Vec<String> {
        s.task_events(kind, workspace, 0)
            .unwrap()
            .into_iter()
            .map(|e| e.title)
            .collect()
    }

    #[test]
    fn tasks_added_and_completed_are_events_of_their_workspace_and_the_ones_inside() {
        let mut s = Store::open_in_memory().unwrap();
        let outer = s.create_workspace(None, "q7xk2mvp").unwrap();
        let inner = s.create_workspace(Some(&outer.id), "h3nd8wzr").unwrap();
        let other = s.create_workspace(None, "m2kx9pqa").unwrap();
        let deep = s
            .create_task(Some(&inner.id), &TaskDraft::titled("吾輩は猫である"))
            .unwrap();
        s.create_task(Some(&other.id), &TaskDraft::titled("名前はまだ無い"))
            .unwrap();
        s.set_task_status(&deep.id, Status::Completed).unwrap();
        for kind in [TaskEventKind::Added, TaskEventKind::Completed] {
            assert_eq!(titles(&s, kind, Some(&outer.id)), ["吾輩は猫である"]);
        }
        assert_eq!(titles(&s, TaskEventKind::Added, None).len(), 2);
        assert_eq!(titles(&s, TaskEventKind::Completed, None).len(), 1);
    }

    #[test]
    fn only_events_after_the_given_time_are_listed() {
        let mut s = Store::open_in_memory().unwrap();
        s.create_task(None, &TaskDraft::titled("吾輩は猫である"))
            .unwrap();
        let at = s.task_events(TaskEventKind::Added, None, 0).unwrap()[0].at;
        assert_eq!(
            s.task_events(TaskEventKind::Added, None, at - 1)
                .unwrap()
                .len(),
            1
        );
        assert!(s
            .task_events(TaskEventKind::Added, None, at)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn changes_by_bots_and_sync_are_not_events() {
        let mut s = Store::open_in_memory().unwrap();
        let left_out = [
            Actor::sync("q7xk2mvp.example"),
            Actor::Reminders,
            Actor::ai("h3nd8wzr", None),
            Actor::Me.by_bot("m2kx9pqa", "m2kx9pqa"),
        ];
        for actor in left_out {
            s.acting(actor, |s| {
                s.create_task(None, &TaskDraft::titled("名前はまだ無い"))
            })
            .unwrap();
        }
        for actor in [Actor::Me, Actor::Command, Actor::agent("k3vn8rtc")] {
            s.acting(actor, |s| {
                s.create_task(None, &TaskDraft::titled("吾輩は猫である"))
            })
            .unwrap();
        }
        assert_eq!(
            titles(&s, TaskEventKind::Added, None),
            ["吾輩は猫である"; 3]
        );
    }

    #[test]
    fn a_plugin_gets_each_change_once_and_not_the_ones_plugins_made() {
        let mut s = Store::open_in_memory().unwrap();
        let kind = TaskEventKind::Added;
        s.start_plugin_events("q7xk2mvp").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(2));
        s.acting(Actor::plugin("h3nd8wzr"), |s| {
            s.create_task(None, &TaskDraft::titled("名前はまだ無い"))
        })
        .unwrap();
        assert_eq!(s.plugin_events("q7xk2mvp", kind).unwrap(), None);
        std::thread::sleep(std::time::Duration::from_millis(2));
        s.create_task(None, &TaskDraft::titled("吾輩は猫である"))
            .unwrap();
        let (events, upto) = s.plugin_events("q7xk2mvp", kind).unwrap().unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].title, "吾輩は猫である");
        assert!(s.plugin_events("q7xk2mvp", kind).unwrap().is_some());
        s.plugin_events_seen("q7xk2mvp", kind, upto).unwrap();
        assert_eq!(s.plugin_events("q7xk2mvp", kind).unwrap(), None);
    }

    #[test]
    fn a_task_routine_starts_once_for_the_tasks_added_since_it_last_looked() {
        let mut s = Store::open_in_memory().unwrap();
        let now = "2026-11-30 08:00";
        let made = s.create_routine(None, None, "h3nd8wzr", None, now).unwrap();
        let patch = RoutinePatch {
            prompt: Some("吾輩は猫である。".into()),
            task: Some(Some(TaskEventKind::Added)),
            ..RoutinePatch::default()
        };
        let made = s.update_routine(&made.id, &patch, now).unwrap();
        let later = "2027-01-30 08:00";
        assert_eq!(s.claim_routine(later).unwrap(), None);
        for title in ["q7xk2mvp", "m2kx9pqa"] {
            s.create_task(None, &TaskDraft::titled(title)).unwrap();
        }
        assert!(s.routine_due(now).unwrap());
        assert_eq!(s.claim_routine(now).unwrap(), Some(made.clone()));
        let place = made.place(&s).unwrap();
        assert!(place.contains("q7xk2mvp") && place.contains("m2kx9pqa"));
        assert_eq!(s.claim_routine(now).unwrap(), None);
        std::thread::sleep(std::time::Duration::from_millis(2));
        s.acting(Actor::Me.by_bot(&made.bot_id, "k3vn8rtc"), |s| {
            s.create_task(None, &TaskDraft::titled("w4n9zt"))
        })
        .unwrap();
        assert_eq!(s.claim_routine(now).unwrap(), None);
        assert!(!s.routine_due(now).unwrap());
    }
}
