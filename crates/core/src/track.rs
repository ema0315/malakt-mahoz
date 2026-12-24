use crate::view::Priority;
use crate::{Task, TaskDraft};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Tracked {
    pub before: Task,
    pub after: Task,
}

impl Tracked {
    pub fn label(&self, now: &Task) -> Option<String> {
        let (before, after) = (&self.before, &self.after);
        let mut parts = Vec::new();
        if before.percent != after.percent && now.percent == after.percent {
            parts.push(format!("{}% → {}%", before.percent, after.percent));
        }
        if before.status != after.status && now.status == after.status {
            parts.push(after.status.label().to_owned());
        }
        if before.due != after.due && now.due == after.due {
            parts.push(match &after.due {
                Some(due) => format!("期限 {due}"),
                None => "期限なし".to_owned(),
            });
        }
        if before.start != after.start && now.start == after.start {
            parts.push(match &after.start {
                Some(start) => format!("開始 {start}"),
                None => "開始日なし".to_owned(),
            });
        }
        if before.priority != after.priority && now.priority == after.priority {
            parts.push(format!("優先度 {}", Priority::of(after.priority).label()));
        }
        (!parts.is_empty()).then(|| parts.join("・"))
    }

    pub fn undone(&self, now: &Task) -> TaskDraft {
        let (before, after) = (&self.before, &self.after);
        let mut draft = TaskDraft::from(now);
        if now.status == after.status {
            draft.status = before.status;
        }
        if now.percent == after.percent {
            draft.percent = before.percent;
        }
        if now.due == after.due {
            draft.due = before.due.clone();
        }
        if now.start == after.start {
            draft.start = before.start.clone();
        }
        if now.priority == after.priority {
            draft.priority = before.priority;
        }
        draft
    }
}
