use malakt_core::{view, Result, Store, Task};

pub fn add(store: &mut Store, place: Option<&str>, title: &str) -> Result<Task> {
    let now = view::now();
    let draft = store.new_task_draft(place, title, malakt_core::date_of(&now))?;
    store.create_task_shown(place, &draft)
}

pub fn write<T>(store: &mut Store, write: impl FnOnce(&mut Store) -> Result<T>) -> Result<T> {
    store.undo_mark()?;
    let done = malakt_core::lock::write_while_unlocked(store, write);
    let marked = store.undo_mark();
    done.and_then(|value| marked.map(|()| value))
}

#[cfg(test)]
mod tests {
    use malakt_core::prefs::{NewAssignee, TaskPref};
    use malakt_core::{lock, DueRule, TaskDefaults};

    use super::*;

    fn store() -> Store {
        let mut s = Store::open_in_memory().unwrap();
        s.ensure_self().unwrap();
        s
    }

    #[test]
    fn a_new_task_takes_the_defaults_and_links_of_its_workspace() {
        let mut s = store();
        let near = s.create_workspace(None, "v8k2m").unwrap();
        let far = s.create_workspace(None, "r4t9x").unwrap();
        let who = s.create_person("b7n3q", false).unwrap();
        s.set_task_defaults(&TaskDefaults {
            workspace_id: near.id.clone(),
            assignee_ids: vec![who.id.clone()],
            due: DueRule::Fixed {
                date: "2027-01-03".into(),
            },
            priority: Some(1),
            link_workspace_ids: vec![far.id.clone()],
            ..TaskDefaults::default()
        })
        .unwrap();
        let task = write(&mut s, |s| add(s, Some(&near.id), "h2w6z")).unwrap();
        assert_eq!(task.assignee_ids, [who.id]);
        assert_eq!(task.priority, 1);
        assert_eq!(task.due.as_deref(), Some("2027-01-03"));
        assert_eq!(task.linked_workspace_ids, [far.id]);
    }

    #[test]
    fn a_new_task_follows_the_standard_of_the_settings() {
        let mut s = store();
        let mine = add(&mut s, None, "j5c8p").unwrap();
        assert_eq!(mine.assignee_ids.len(), 1);
        s.set_task_pref(&TaskPref::Assignee(NewAssignee::Nobody))
            .unwrap();
        s.set_task_pref(&TaskPref::Priority(5)).unwrap();
        let task = add(&mut s, None, "m3d7f").unwrap();
        assert!(task.assignee_ids.is_empty());
        assert_eq!(task.priority, 5);
    }

    #[test]
    fn each_write_is_one_step_to_undo() {
        let mut s = store();
        let first = write(&mut s, |s| add(s, None, "x9g4b")).unwrap();
        let second = write(&mut s, |s| add(s, None, "t6y1k")).unwrap();
        assert!(s.undo().unwrap());
        assert!(s.task(&second.id).is_err());
        assert!(s.task(&first.id).is_ok());
    }

    #[test]
    fn nothing_is_written_while_locked() {
        let mut s = store();
        lock::enable(&mut s).unwrap();
        lock::mark_closed(&mut s).unwrap();
        assert!(write(&mut s, |s| add(s, None, "c8v2n")).is_err());
        lock::mark_open(&mut s, malakt_core::now_ms() / 1000).unwrap();
        assert!(write(&mut s, |s| add(s, None, "c8v2n")).is_ok());
    }
}
