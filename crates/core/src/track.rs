use crate::view::Priority;
use crate::{Task, TaskDraft};
use malakt_words::say;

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
                Some(due) => say!("期限 {due}", due),
                None => say!("期限なし").to_owned(),
            });
        }
        if before.start != after.start && now.start == after.start {
            parts.push(match &after.start {
                Some(start) => say!("開始 {start}", start),
                None => say!("開始日なし").to_owned(),
            });
        }
        if before.priority != after.priority && now.priority == after.priority {
            parts.push(say!(
                "優先度 {level}",
                level = Priority::of(after.priority).label()
            ));
        }
        (!parts.is_empty()).then(|| parts.join(say!("・"; "changes")))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Store;

    #[test]
    fn a_label_names_only_what_was_changed() {
        let mut s = Store::open_in_memory().unwrap();
        let before = s.create_task(None, &TaskDraft::titled("w4n9zt")).unwrap();
        let mut after = before.clone();
        after.percent = 50;
        let tracked = Tracked {
            before,
            after: after.clone(),
        };
        assert_eq!(tracked.label(&after).as_deref(), Some("0% → 50%"));
    }
}
