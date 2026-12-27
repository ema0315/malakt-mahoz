use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::actor::Actor;
use crate::model::{Id, Status, CREATED_FIELD};
use crate::{Result, Store};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskEventKind {
    Added,
    Completed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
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

impl Store {
    pub fn task_events(
        &self,
        kind: TaskEventKind,
        workspace: Option<&str>,
        after: i64,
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
             WHERE c.created_at > ?1 AND c.field = ?2 AND (?3 IS NULL OR c.new_value = ?3) \
             AND (?4 IS NULL OR t.workspace_id IN (SELECT id FROM inside)) \
             ORDER BY c.created_at, t.position, t.id",
        )?;
        let mut rows = stmt.query(params![after, field, value, workspace])?;
        let mut events: Vec<TaskEvent> = Vec::new();
        while let Some(row) = rows.next()? {
            let actor: Actor = row.get(3)?;
            let task_id: Id = row.get(0)?;
            if !starts_bots(&actor) || events.iter().any(|e| e.task_id == task_id) {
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
}

#[cfg(test)]
mod tests {
    use super::*;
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
}
