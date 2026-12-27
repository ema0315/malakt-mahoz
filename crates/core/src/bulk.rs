use malakt_words::say;
use std::collections::HashSet;

use crate::model::*;
use crate::text::normalize_line;
use crate::{Result, Store};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ListMode {
    #[default]
    Add,
    Remove,
    Set,
}

impl ListMode {
    pub const ALL: [ListMode; 3] = [ListMode::Add, ListMode::Remove, ListMode::Set];

    pub fn label(self) -> &'static str {
        match self {
            ListMode::Add => say!("追加"),
            ListMode::Remove => say!("外す"),
            ListMode::Set => say!("置き換え"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BulkOp {
    Status(Status),
    Priority(u8),
    Due(Option<String>),
    Assignees { mode: ListMode, ids: Vec<Id> },
    Categories { add: bool, values: Vec<String> },
}

impl BulkOp {
    pub fn apply(&self, draft: &mut TaskDraft) {
        match self {
            BulkOp::Status(status) => draft.status = *status,
            BulkOp::Priority(priority) => draft.priority = *priority,
            BulkOp::Due(due) => draft.due = due.clone(),
            BulkOp::Assignees { mode, ids } => match mode {
                ListMode::Add => {
                    for id in ids {
                        if !draft.assignee_ids.contains(id) {
                            draft.assignee_ids.push(id.clone());
                        }
                    }
                }
                ListMode::Remove => draft.assignee_ids.retain(|id| !ids.contains(id)),
                ListMode::Set => draft.assignee_ids = ids.clone(),
            },
            BulkOp::Categories { add, values } => {
                let values: Vec<String> = values
                    .iter()
                    .map(|v| normalize_line(v))
                    .filter(|v| !v.is_empty())
                    .collect();
                if *add {
                    for value in values {
                        if !draft.categories.contains(&value) {
                            draft.categories.push(value);
                        }
                    }
                } else {
                    draft.categories.retain(|c| !values.contains(c));
                }
            }
        }
    }
}

impl Store {
    pub fn bulk_apply(&mut self, ids: &[Id], op: &BulkOp) -> Result<usize> {
        self.together(|s| {
            let mut changed = 0;
            for id in &s.tasks_left(ids)? {
                let before = s.task(id)?;
                let mut draft = TaskDraft::from(&before);
                op.apply(&mut draft);
                if s.update_task(id, &draft)? != before {
                    changed += 1;
                }
            }
            Ok(changed)
        })
    }

    pub(crate) fn together<T>(&mut self, write: impl FnOnce(&mut Store) -> Result<T>) -> Result<T> {
        if self.conn.is_autocommit() {
            crate::lock::write_together(self, write)
        } else {
            write(self)
        }
    }

    pub(crate) fn tasks_left(&self, ids: &[Id]) -> Result<Vec<Id>> {
        let mut left = Vec::with_capacity(ids.len());
        for id in ids {
            if self.task_exists(id)? {
                left.push(id.clone());
            }
        }
        match ids.first() {
            Some(gone) if left.is_empty() => Err(self.missing_task(gone)),
            _ => Ok(left),
        }
    }
}

pub fn toggle(selected: &mut HashSet<Id>, id: &str) {
    if !selected.remove(id) {
        selected.insert(id.to_owned());
    }
}

pub fn toggle_range(selected: &mut HashSet<Id>, visible: &[&Id], anchor: Option<&str>, id: &str) {
    let position = |target: &str| visible.iter().position(|v| v.as_str() == target);
    let (Some(from), Some(to)) = (anchor.and_then(position), position(id)) else {
        toggle(selected, id);
        return;
    };
    let select = !selected.contains(id);
    for target in &visible[from.min(to)..=from.max(to)] {
        if select {
            selected.insert((*target).clone());
        } else {
            selected.remove(target.as_str());
        }
    }
}

pub fn toggle_all(selected: &mut HashSet<Id>, visible: &[&Id]) {
    if !visible.is_empty() && visible.iter().all(|id| selected.contains(id.as_str())) {
        for id in visible {
            selected.remove(id.as_str());
        }
    } else {
        selected.extend(visible.iter().map(|id| (*id).clone()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(names: &[&str]) -> Vec<Id> {
        names.iter().map(|s| (*s).to_owned()).collect()
    }

    fn set(names: &[&str]) -> HashSet<Id> {
        ids(names).into_iter().collect()
    }

    #[test]
    fn operations_change_one_draft() {
        let mut d = TaskDraft {
            title: "t".into(),
            assignee_ids: ids(&["a", "b"]),
            categories: vec!["たし".into()],
            ..Default::default()
        };
        let assignees = |mode, names: &[&str]| BulkOp::Assignees {
            mode,
            ids: ids(names),
        };
        assignees(ListMode::Add, &["b", "c"]).apply(&mut d);
        assert_eq!(d.assignee_ids, ids(&["a", "b", "c"]));
        assignees(ListMode::Remove, &["a", "x"]).apply(&mut d);
        assert_eq!(d.assignee_ids, ids(&["b", "c"]));
        assignees(ListMode::Set, &["z"]).apply(&mut d);
        assert_eq!(d.assignee_ids, ids(&["z"]));
        assignees(ListMode::Set, &[]).apply(&mut d);
        assert!(d.assignee_ids.is_empty());

        let categories = |add, names: &[&str]| BulkOp::Categories {
            add,
            values: names.iter().map(|s| (*s).to_owned()).collect(),
        };
        categories(true, &[" 会場 ", "たし", ""]).apply(&mut d);
        assert_eq!(d.categories, ["たし", "会場"]);
        categories(false, &["たし", "に載"]).apply(&mut d);
        assert_eq!(d.categories, ["会場"]);

        BulkOp::Due(Some("2026-12-24 18:00".into())).apply(&mut d);
        assert_eq!(d.due.as_deref(), Some("2026-12-24 18:00"));
        BulkOp::Due(None).apply(&mut d);
        assert_eq!(d.due, None);
        BulkOp::Priority(1).apply(&mut d);
        BulkOp::Status(Status::InProcess).apply(&mut d);
        assert_eq!((d.priority, d.status), (1, Status::InProcess));
    }

    #[test]
    fn bulk_apply_counts_only_changed_tasks_and_keeps_history() {
        let mut s = Store::open_in_memory().unwrap();
        let phj6yuzl = s.create_person("zcqb7stw", false).unwrap();
        let mut made = Vec::new();
        for (title, due) in [("a", Some("2026-12-24")), ("b", None), ("c", None)] {
            let draft = TaskDraft {
                title: title.into(),
                due: due.map(str::to_owned),
                ..Default::default()
            };
            made.push(s.create_task(None, &draft).unwrap().id);
        }
        let op = BulkOp::Due(Some("2026-12-24".into()));
        assert_eq!(s.bulk_apply(&made, &op).unwrap(), 2);
        assert_eq!(s.bulk_apply(&made, &op).unwrap(), 0);
        assert_eq!(s.edits(&made[0]).unwrap().len(), 0);
        assert_eq!(s.edits(&made[1]).unwrap().len(), 1);
        let op = BulkOp::Assignees {
            mode: ListMode::Add,
            ids: vec![phj6yuzl.id.clone()],
        };
        assert_eq!(s.bulk_apply(&made[..2], &op).unwrap(), 2);
        assert_eq!(
            s.task(&made[1]).unwrap().assignee_ids,
            [phj6yuzl.id.clone()]
        );
        assert!(s.task(&made[2]).unwrap().assignee_ids.is_empty());
        let bad = BulkOp::Due(Some("来週".into()));
        assert!(s.bulk_apply(&made, &bad).is_err());
        assert_eq!(s.task(&made[2]).unwrap().due.as_deref(), Some("2026-12-24"));
    }

    #[test]
    fn writes_made_together_all_go_back_when_one_fails() {
        let mut s = Store::open_in_memory().unwrap();
        let made: Result<()> = s.together(|s| {
            s.create_task(None, &TaskDraft::titled("k3vn8rtc"))?;
            s.bulk_apply(&ids(&["w3nd8r"]), &BulkOp::Priority(1))?;
            Ok(())
        });
        assert!(made.is_err());
        assert!(s.all_tasks().unwrap().is_empty());
        assert!(!s.undo().unwrap());
    }

    #[test]
    fn selection() {
        let all = ids(&["a", "b", "c", "d", "e"]);
        let visible: Vec<&Id> = all.iter().collect();
        let mut sel = HashSet::new();
        toggle(&mut sel, "b");
        assert_eq!(sel, set(&["b"]));
        toggle_range(&mut sel, &visible, Some("b"), "d");
        assert_eq!(sel, set(&["b", "c", "d"]));
        toggle_range(&mut sel, &visible, Some("d"), "a");
        assert_eq!(sel, set(&["a", "b", "c", "d"]));
        toggle_range(&mut sel, &visible, Some("a"), "c");
        assert_eq!(sel, set(&["d"]));
        toggle_range(&mut sel, &visible, None, "a");
        toggle_range(&mut sel, &visible, Some("に載"), "e");
        assert_eq!(sel, set(&["a", "d", "e"]));

        toggle_all(&mut sel, &visible);
        assert_eq!(sel.len(), 5);
        toggle_all(&mut sel, &visible);
        assert!(sel.is_empty());
        toggle_all(&mut sel, &[]);
        assert!(sel.is_empty());

        let mut sel = set(&["a", "c", "x"]);
        toggle_all(&mut sel, &visible[..2]);
        assert_eq!(sel, set(&["a", "b", "c", "x"]));
        toggle_all(&mut sel, &visible[..2]);
        assert_eq!(sel, set(&["c", "x"]));
    }

    #[test]
    fn 一覧の変え方の名前() {
        let names: Vec<&str> = ListMode::ALL.iter().map(|m| m.label()).collect();
        assert_eq!(names, ["追加", "外す", "置き換え"]);
    }
}
