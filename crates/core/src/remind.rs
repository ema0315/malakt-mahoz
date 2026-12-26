use std::collections::{HashMap, HashSet};

pub use malakt_reminders::{sync, Item, Kind, Link, List, Memory, Os, Outcome, Seen, Snapshot};
use rusqlite::params;

use crate::model::*;
use crate::{Result, Store};

pub const SETTING: &str = "reminders.enabled";

pub const UNFILED_LIST: &str = "Malakt Mahoz";

const NOTES_CHARS: usize = 2000;

impl Store {
    pub fn reminders_enabled(&self) -> Result<bool> {
        Ok(self.setting(SETTING)?.as_deref() == Some("1"))
    }

    pub fn set_reminders_enabled(&mut self, on: bool) -> Result<()> {
        self.set_setting(SETTING, on.then_some("1"))
    }

    pub fn reminder_snapshot(&self) -> Result<Snapshot> {
        let workspaces = self.workspaces()?;
        let paths = crate::view::workspace_paths(&workspaces);
        let mut stmt = self.conn.prepare_cached(
            "SELECT t.id, t.workspace_id, t.title, t.description, t.status, t.priority, t.due \
             FROM tasks t \
             WHERE t.status IN ('needs_action', 'in_process') \
                OR (t.status = 'completed' AND EXISTS (SELECT 1 FROM reminder_links l \
                    WHERE l.kind = 'item' AND l.key = t.id)) \
             ORDER BY t.id",
        )?;
        let standard = self.due_alert_standard()?;
        let overrides: HashMap<Id, crate::alert::TaskAlerts> = self
            .all_task_alerts()?
            .into_iter()
            .map(|a| (a.task_id.clone(), a))
            .collect();
        let mut snapshot = Snapshot::default();
        let mut seen = HashSet::new();
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let list: String = row.get::<_, Option<String>>(1)?.unwrap_or_default();
            let description: String = row.get(3)?;
            let status: String = row.get(4)?;
            let due: Option<String> = row.get(6)?;
            if seen.insert(list.clone()) {
                snapshot.lists.push(List {
                    name: if list.is_empty() {
                        UNFILED_LIST.to_owned()
                    } else {
                        paths.get(list.as_str()).cloned().unwrap_or_default()
                    },
                    key: list.clone(),
                });
            }
            let task_id: Id = row.get(0)?;
            let own = overrides.get(&task_id);
            let alarms = due.as_deref().map_or_else(Vec::new, |due| {
                crate::alert::fire_times(
                    due,
                    own.and_then(|a| a.timed.as_deref())
                        .unwrap_or(&standard.timed),
                    own.and_then(|a| a.date.as_deref())
                        .unwrap_or(&standard.date),
                    standard.hour,
                )
            });
            snapshot.items.push(Item {
                task_id,
                list,
                title: row.get(2)?,
                notes: description.chars().take(NOTES_CHARS).collect(),
                alarms,
                due,
                priority: row.get(5)?,
                done: status == "completed",
            });
        }
        snapshot.lists.sort_by(|a, b| a.key.cmp(&b.key));
        Ok(snapshot)
    }

    pub fn reminder_links(&self) -> Result<Vec<Link>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT kind, key, external, hash, done FROM reminder_links ORDER BY kind, key",
        )?;
        let links = stmt
            .query_map([], |r| {
                Ok(Link {
                    kind: if r.get::<_, String>(0)? == "list" {
                        Kind::List
                    } else {
                        Kind::Item
                    },
                    key: r.get(1)?,
                    external: r.get(2)?,
                    hash: r.get(3)?,
                    done: r.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(links)
    }

    pub fn take_reminder_turns(&mut self, outcome: &mut Outcome) -> (bool, Vec<String>) {
        let turns: Vec<(Id, bool)> = (outcome.completed.iter().map(|id| (id.clone(), true)))
            .chain(outcome.reopened.iter().map(|id| (id.clone(), false)))
            .collect();
        let mut changed = false;
        let mut errors = Vec::new();
        for (id, done) in turns {
            let status = if done {
                Status::Completed
            } else {
                Status::NeedsAction
            };
            match self.acting(crate::Actor::Reminders, |s| s.set_task_status(&id, status)) {
                Ok(_) => changed = true,
                Err(crate::Error::NotFound(_)) => {}
                Err(error) => {
                    errors.push(error.to_string());
                    for link in &mut outcome.links {
                        if link.kind == Kind::Item && link.key == id {
                            link.done = !done;
                        }
                    }
                }
            }
        }
        (changed, errors)
    }

    pub fn replace_reminder_links(&mut self, links: &[Link]) -> Result<()> {
        let tx = crate::store::writing(&mut self.conn)?;
        tx.execute("DELETE FROM reminder_links", [])?;
        {
            let mut insert = tx.prepare_cached(
                "INSERT INTO reminder_links(kind, key, external, hash, done) \
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            for link in links {
                insert.execute(params![
                    link.kind.as_str(),
                    link.key,
                    link.external,
                    link.hash,
                    link.done
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(title: &str, due: Option<&str>) -> TaskDraft {
        TaskDraft {
            title: title.into(),
            due: due.map(Into::into),
            ..Default::default()
        }
    }

    fn run(store: &mut Store, os: &mut Memory) -> Outcome {
        let (out, errors) = try_run(store, os);
        assert!(errors.is_empty());
        out
    }

    fn try_run(store: &mut Store, os: &mut Memory) -> (Outcome, Vec<String>) {
        let mut out = sync(
            os,
            &store.reminder_snapshot().unwrap(),
            &store.reminder_links().unwrap(),
        );
        let (_, errors) = store.take_reminder_turns(&mut out);
        store.replace_reminder_links(&out.links).unwrap();
        (out, errors)
    }

    #[test]
    fn a_turn_the_app_could_not_save_stays_in_reminders_and_is_taken_next_time() {
        let mut store = Store::open_in_memory().unwrap();
        let mut os = Memory::default();
        let task = store.create_task(None, &draft("q7xk2mvp", None)).unwrap();
        run(&mut store, &mut os);
        for (done, status) in [(true, Status::Completed), (false, Status::NeedsAction)] {
            let before = store.task(&task.id).unwrap().status;
            os.set_done("q7xk2mvp", done);
            store
                .conn
                .execute_batch(
                    "CREATE TEMP TRIGGER refuse_saves BEFORE UPDATE ON main.tasks \
                     BEGIN SELECT RAISE(ABORT, 'z3pk'); END;",
                )
                .unwrap();
            for _ in 0..2 {
                assert_eq!(try_run(&mut store, &mut os).1.len(), 1);
                assert_eq!(os.find("q7xk2mvp").unwrap().done, done);
                assert_eq!(store.task(&task.id).unwrap().status, before);
            }
            store
                .conn
                .execute_batch("DROP TRIGGER refuse_saves")
                .unwrap();
            run(&mut store, &mut os);
            assert_eq!(os.find("q7xk2mvp").unwrap().done, done);
            assert_eq!(store.task(&task.id).unwrap().status, status);
        }
    }

    #[test]
    fn tasks_become_reminders_in_a_list_per_workspace() {
        let mut store = Store::open_in_memory().unwrap();
        let mut os = Memory::default();
        let event = store.create_workspace(None, "族であったそ").unwrap();
        let venue = store.create_workspace(Some(&event.id), "会場").unwrap();
        let mut d = draft("いうものを", Some("2026-12-20 18:30"));
        d.priority = 1;
        d.description = "この書生という".into();
        store.create_task(Some(&venue.id), &d).unwrap();
        store
            .create_task(None, &draft("たそうだこ", Some("2026-12-01")))
            .unwrap();
        store.create_task(None, &draft("そうだこの", None)).unwrap();

        let out = run(&mut store, &mut os);
        assert!(out.errors.is_empty());
        assert_eq!(os.titles_in("族であったそ / 会場"), ["いうものを"]);
        assert_eq!(os.titles_in(UNFILED_LIST).len(), 2);
        assert_eq!(os.lists.len(), 2);

        let desk = os.find("いうものを").unwrap();
        assert_eq!(desk.due_parts(), Some((2026, 12, 20, Some((18, 30)))));
        assert_eq!((desk.priority, desk.notes.as_str()), (1, "この書生という"));
        let milk = os.find("たそうだこ").unwrap();
        assert_eq!(milk.due_parts(), Some((2026, 12, 1, None)));
        assert_eq!(
            milk.alarms[0] + 9 * 3600 + 30 * 60,
            os.find("いうものを").unwrap().alarms[0] - 19 * 86400
        );
        assert_eq!(milk.alarms.len(), 1);
        assert_eq!(os.find("そうだこの").unwrap().due_parts(), None);
    }

    #[test]
    fn alarms_follow_the_chosen_times() {
        let mut store = Store::open_in_memory().unwrap();
        let mut os = Memory::default();
        let task = store
            .create_task(None, &draft("感じ", Some("2026-12-24 18:00")))
            .unwrap();
        run(&mut store, &mut os);
        let at = os.find("感じ").unwrap().alarms[0];
        store.set_due_alert_timed(&[0, 15]).unwrap();
        let writes = os.writes;
        run(&mut store, &mut os);
        assert_eq!(os.writes, writes + 1);
        assert_eq!(os.find("感じ").unwrap().alarms, [at - 15 * 60, at]);
        store
            .set_task_alerts(&crate::alert::TaskAlerts {
                task_id: task.id.clone(),
                timed: Some(vec![]),
                date: None,
            })
            .unwrap();
        run(&mut store, &mut os);
        assert!(os.find("感じ").unwrap().alarms.is_empty());
    }

    #[test]
    fn nothing_is_rewritten_when_nothing_changed() {
        let mut store = Store::open_in_memory().unwrap();
        let mut os = Memory::default();
        store
            .create_task(None, &draft("たそうだこ", Some("2026-12-01")))
            .unwrap();
        run(&mut store, &mut os);
        let writes = os.writes;
        let before = store.reminder_links().unwrap();
        let out = run(&mut store, &mut os);
        assert_eq!(os.writes, writes);
        assert_eq!(out.links, before);
    }

    #[test]
    fn edits_moves_and_renames_follow() {
        let mut store = Store::open_in_memory().unwrap();
        let mut os = Memory::default();
        let a = store.create_workspace(None, "仕事").unwrap();
        let task = store
            .create_task(None, &draft("であった", Some("2026-12-01")))
            .unwrap();
        run(&mut store, &mut os);

        let mut d = draft("いとも思わなか", Some("2026-12-03 10:00"));
        d.status = task.status;
        store.update_task(&task.id, &d).unwrap();
        store.move_task(&task.id, Some(&a.id)).unwrap();
        run(&mut store, &mut os);
        assert_eq!(os.items.len(), 1);
        assert_eq!(os.titles_in("仕事"), ["いとも思わなか"]);
        assert_eq!(
            os.find("いとも思わなか").unwrap().due.as_deref(),
            Some("2026-12-03 10:00")
        );
        assert_eq!(os.lists.len(), 1);

        store.rename_workspace(&a.id, "しごと").unwrap();
        run(&mut store, &mut os);
        assert_eq!(os.titles_in("しごと"), ["いとも思わなか"]);
        assert_eq!(os.lists.len(), 1);
    }

    #[test]
    fn completion_goes_both_ways() {
        let mut store = Store::open_in_memory().unwrap();
        let mut os = Memory::default();
        let a = store.create_task(None, &draft("A", None)).unwrap();
        let b = store.create_task(None, &draft("B", None)).unwrap();
        run(&mut store, &mut os);

        store.set_task_status(&a.id, Status::Completed).unwrap();
        os.set_done("B", true);
        let out = run(&mut store, &mut os);
        assert_eq!(out.completed, [b.id.clone()]);
        assert!(os.find("A").unwrap().done);
        assert_eq!(store.task(&b.id).unwrap().status, Status::Completed);

        let writes = os.writes;
        let out = run(&mut store, &mut os);
        assert!(out.completed.is_empty() && out.reopened.is_empty());
        assert_eq!(os.writes, writes);

        store.set_task_status(&a.id, Status::NeedsAction).unwrap();
        os.set_done("B", false);
        let out = run(&mut store, &mut os);
        assert_eq!(out.reopened, [b.id.clone()]);
        assert!(!os.find("A").unwrap().done);
        assert_eq!(store.task(&b.id).unwrap().status, Status::NeedsAction);
    }

    #[test]
    fn cancelled_and_deleted_tasks_lose_their_reminders() {
        let mut store = Store::open_in_memory().unwrap();
        let mut os = Memory::default();
        let a = store.create_task(None, &draft("A", None)).unwrap();
        let b = store.create_task(None, &draft("B", None)).unwrap();
        store.create_task(None, &draft("C", None)).unwrap();
        run(&mut store, &mut os);
        store.set_task_status(&a.id, Status::Cancelled).unwrap();
        store.delete_task(&b.id).unwrap();
        run(&mut store, &mut os);
        assert_eq!(os.titles_in(UNFILED_LIST), ["C"]);
        assert_eq!(store.reminder_links().unwrap().len(), 2);
    }

    #[test]
    fn a_reminder_deleted_outside_comes_back_and_the_task_stays() {
        let mut store = Store::open_in_memory().unwrap();
        let mut os = Memory::default();
        let a = store.create_task(None, &draft("A", None)).unwrap();
        let b = store.create_task(None, &draft("B", None)).unwrap();
        run(&mut store, &mut os);
        store.set_task_status(&b.id, Status::Completed).unwrap();
        run(&mut store, &mut os);
        os.items.clear();
        run(&mut store, &mut os);
        assert_eq!(store.task(&a.id).unwrap().status, Status::NeedsAction);
        assert_eq!(os.titles_in(UNFILED_LIST), ["A"]);
    }

    #[test]
    fn a_list_with_other_reminders_is_kept() {
        let mut store = Store::open_in_memory().unwrap();
        let mut os = Memory::default();
        let a = store.create_task(None, &draft("A", None)).unwrap();
        run(&mut store, &mut os);
        let list = os.lists.keys().next().unwrap().clone();
        let mine = Item {
            task_id: String::new(),
            list: String::new(),
            title: "じめした所で".into(),
            notes: String::new(),
            due: None,
            alarms: Vec::new(),
            priority: 0,
            done: false,
        };
        os.items.insert("mine".into(), (list, mine));
        store.delete_task(&a.id).unwrap();
        run(&mut store, &mut os);
        assert_eq!(os.titles_in(UNFILED_LIST), ["じめした所で"]);
        assert!(store.reminder_links().unwrap().is_empty());
    }

    #[test]
    fn a_failure_names_the_task_and_is_retried() {
        let mut store = Store::open_in_memory().unwrap();
        let mut os = Memory::default();
        os.fail_title = Some("B".into());
        store.create_task(None, &draft("A", None)).unwrap();
        store.create_task(None, &draft("B", None)).unwrap();
        let out = run(&mut store, &mut os);
        assert_eq!(out.errors, ["「B」: 保存できませんでした"]);
        assert_eq!(os.titles_in(UNFILED_LIST), ["A"]);
        os.fail_title = None;
        let out = run(&mut store, &mut os);
        assert!(out.errors.is_empty());
        assert_eq!(os.items.len(), 2);
    }

    #[test]
    fn turning_it_off_removes_what_was_made() {
        let mut store = Store::open_in_memory().unwrap();
        let mut os = Memory::default();
        store.create_task(None, &draft("A", None)).unwrap();
        run(&mut store, &mut os);
        let out = sync(
            &mut os,
            &Snapshot::default(),
            &store.reminder_links().unwrap(),
        );
        assert!(out.links.is_empty() && os.items.is_empty() && os.lists.is_empty());
    }

    #[test]
    fn enabled_is_off_until_chosen() {
        let mut store = Store::open_in_memory().unwrap();
        assert!(!store.reminders_enabled().unwrap());
        store.set_reminders_enabled(true).unwrap();
        assert!(store.reminders_enabled().unwrap());
        store.set_reminders_enabled(false).unwrap();
        assert!(!store.reminders_enabled().unwrap());
    }
}
