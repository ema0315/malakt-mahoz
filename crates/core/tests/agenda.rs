use malakt_core::{
    agenda::{Entry, Item, Kind, Outside, Synced, ALL, UNFILED},
    alert::TaskAlerts,
    view::{add_days, today},
    Scope, Status, Store, Task, TaskDraft, TaskFilter,
};
use std::collections::BTreeMap;

const CAT: &str = "吾輩は猫である。";
const NAMELESS: &str = "名前はまだ無い。";

struct Phone {
    s: Store,
    kind: Kind,
    workspace: String,
    also: Vec<String>,
    into: Option<String>,
    others: Vec<Vec<String>>,
    writable: bool,
    items: Vec<Item>,
    links: BTreeMap<String, String>,
    elsewhere: Vec<String>,
    gone: Vec<String>,
    fresh: bool,
    made: usize,
}

impl Phone {
    fn new(kind: Kind) -> Self {
        let mut s = Store::open_in_memory().unwrap();
        let workspace = s.create_workspace(None, "m5zx82").unwrap().id;
        Self {
            s,
            kind,
            workspace,
            also: vec![],
            into: None,
            others: vec![],
            writable: true,
            items: vec![],
            links: BTreeMap::new(),
            elsewhere: vec![],
            gone: vec![],
            fresh: false,
            made: 0,
        }
    }

    fn put(&mut self, title: &str, start: &str, due: &str) -> String {
        self.made += 1;
        let id = format!("k{}", self.made);
        let entry = Entry {
            title: title.into(),
            start: start.into(),
            due: due.into(),
            ..Entry::default()
        };
        self.items.push(Item {
            id: id.clone(),
            entry,
            alarms: vec![],
        });
        id
    }

    fn linked(&mut self, title: &str, start: &str, due: &str) -> String {
        if self.kind == Kind::Event {
            return self.put(title, start, due);
        }
        self.write(title, None, Some(due).filter(|due| !due.is_empty()));
        self.sync();
        self.items.last().unwrap().id.clone()
    }

    fn plan(&mut self) -> Synced {
        self.s
            .sync_agenda(&Outside {
                kind: self.kind,
                workspaces: std::iter::once(self.workspace.clone())
                    .chain(self.also.clone())
                    .collect(),
                into: self.into.clone().unwrap_or_else(|| self.workspace.clone()),
                others: self.others.clone(),
                writable: self.writable,
                items: self.items.clone(),
                links: self.links.clone(),
                elsewhere: self.elsewhere.clone(),
                gone: self.gone.clone(),
                fresh: self.fresh,
            })
            .unwrap()
    }

    fn sync(&mut self) -> (usize, usize) {
        let made = self.plan();
        for id in &made.removes {
            self.items.retain(|item| item.id != *id);
        }
        for id in made.removes.iter().chain(&made.dropped) {
            self.links.remove(id);
            self.gone.retain(|gone| gone != id);
        }
        self.links.extend(made.links);
        for write in made.writes {
            let id = if write.id.is_empty() {
                self.put("", "", "")
            } else {
                write.id
            };
            self.item(&id).entry = write.entry;
            self.item(&id).alarms.extend(write.alarms);
            self.links.insert(id, write.link);
        }
        (made.added, made.updated)
    }

    fn delete_item(&mut self, id: &str) {
        self.items.retain(|item| item.id != id);
        self.gone.push(id.to_owned());
    }

    fn item(&mut self, id: &str) -> &mut Item {
        self.items.iter_mut().find(|item| item.id == id).unwrap()
    }

    fn tasks(&self) -> Vec<Task> {
        self.s.tasks(Scope::All, &TaskFilter::default()).unwrap()
    }

    fn task(&self, title: &str) -> Task {
        let mut found = self.tasks().into_iter().filter(|t| t.title == title);
        let task = found.next().unwrap();
        assert!(found.next().is_none(), "{title}");
        task
    }

    fn write(&mut self, title: &str, start: Option<&str>, due: Option<&str>) -> Task {
        let draft = TaskDraft {
            title: title.into(),
            start: start.map(Into::into),
            due: due.map(Into::into),
            ..TaskDraft::default()
        };
        let home = self.workspace.clone();
        self.s.create_task_shown(Some(&home), &draft).unwrap()
    }

    fn change(&mut self, task: &Task, edit: impl FnOnce(&mut TaskDraft)) {
        let mut draft = TaskDraft::from(&self.s.task(&task.id).unwrap());
        edit(&mut draft);
        self.s.update_task(&task.id, &draft).unwrap();
    }
}

fn at(days: i64, time: &str) -> String {
    format!("{} {time}", add_days(&today(), days))
}

#[test]
fn an_event_becomes_a_task_with_its_start_and_end_in_the_chosen_workspace() {
    let mut p = Phone::new(Kind::Event);
    p.put(CAT, &at(2, "14:00"), &at(2, "15:30"));
    assert_eq!(p.sync(), (1, 0));
    let task = p.task(CAT);
    assert_eq!(task.workspace_id.as_ref(), Some(&p.workspace));
    assert_eq!(task.start, Some(at(2, "14:00")));
    assert_eq!(task.due, Some(at(2, "15:30")));
    assert_eq!(p.sync(), (0, 0));
    assert_eq!((p.tasks().len(), p.items.len()), (1, 1));
}

#[test]
fn what_is_added_to_the_reminders_stays_only_there() {
    let mut p = Phone::new(Kind::Reminder);
    p.put(CAT, "", &at(2, "18:00"));
    assert_eq!(p.sync(), (0, 0));
    p.put(NAMELESS, "", "");
    let items = p.items.clone();
    assert_eq!(p.sync(), (0, 0));
    assert!(p.tasks().is_empty());
    assert!(p.links.is_empty());
    assert_eq!(p.items, items);
}

#[test]
fn a_reminder_of_a_task_follows_its_changes_both_ways() {
    let mut p = Phone::new(Kind::Reminder);
    let id = p.linked(CAT, "", &at(1, "18:00"));
    let task = p.task(CAT);
    p.change(&task, |d| d.title = "q7xk2mvp".into());
    assert_eq!(p.sync(), (0, 1));
    assert_eq!(p.item(&id).entry.title, "q7xk2mvp");
    p.item(&id).entry.due = at(3, "18:00");
    assert_eq!(p.sync(), (0, 1));
    assert_eq!(p.task("q7xk2mvp").due, Some(at(3, "18:00")));
    assert_eq!((p.tasks().len(), p.items.len()), (1, 1));
}

#[test]
fn tasks_with_a_start_go_to_the_calendar_and_the_others_to_the_reminders() {
    for (kind, titles) in [
        (Kind::Event, vec!["q7xk2mvp", "w3n8c5rd"]),
        (Kind::Reminder, vec!["h3nd8wzr", "t8mz4q"]),
    ] {
        let mut p = Phone::new(kind);
        p.write("q7xk2mvp", Some(&at(1, "14:00")), Some(&at(1, "16:00")));
        p.write("w3n8c5rd", Some(&at(1, "09:00")), None);
        p.write("h3nd8wzr", None, Some(&at(1, "18:00")));
        p.write("t8mz4q", None, None);
        assert_eq!(p.sync(), (2, 0));
        let mut shown: Vec<_> = p.items.iter().map(|i| i.entry.title.as_str()).collect();
        shown.sort_unstable();
        assert_eq!(shown, {
            let mut titles = titles;
            titles.sort_unstable();
            titles
        });
        assert_eq!(p.sync(), (0, 0));
        assert_eq!((p.tasks().len(), p.items.len()), (4, 2));
    }
}

#[test]
fn a_task_shows_on_the_calendar_from_its_start_to_its_due() {
    let day = |days| add_days(&today(), days);
    for (start, due, end) in [
        (at(1, "14:00"), Some(at(1, "16:00")), at(1, "16:00")),
        (at(1, "14:00"), None, at(1, "15:00")),
        (at(1, "23:30"), None, at(2, "00:30")),
        (at(1, "14:00"), Some(day(1)), at(1, "15:00")),
        (at(1, "14:00"), Some(day(3)), at(3, "23:59")),
        (day(1), None, day(1)),
        (day(1), Some(at(3, "10:00")), day(3)),
    ] {
        let mut p = Phone::new(Kind::Event);
        let task = p.write(CAT, Some(&start), due.as_deref());
        p.sync();
        assert_eq!(p.items[0].entry.start, start);
        assert_eq!(p.items[0].entry.due, end);
        assert_eq!(p.sync(), (0, 0));
        assert_eq!(p.s.task(&task.id).unwrap().due, due);
    }
}

#[test]
fn changes_on_either_side_reach_the_other() {
    let mut p = Phone::new(Kind::Event);
    let id = p.put(CAT, &at(2, "14:00"), &at(2, "15:00"));
    p.sync();
    p.item(&id).entry.start = at(2, "16:00");
    p.item(&id).entry.due = at(2, "17:00");
    let task = p.task(CAT);
    p.change(&task, |d| d.description = NAMELESS.into());
    assert_eq!(p.sync(), (0, 1));
    let task = p.task(CAT);
    assert_eq!(task.start, Some(at(2, "16:00")));
    assert_eq!(task.due, Some(at(2, "17:00")));
    assert_eq!(p.item(&id).entry.description, NAMELESS);
    p.change(&task, |d| {
        d.title = "q7xk2mvp".into();
        d.due = Some(at(2, "18:00"));
    });
    assert_eq!(p.sync(), (0, 1));
    assert_eq!(p.item(&id).entry.title, "q7xk2mvp");
    assert_eq!(p.item(&id).entry.due, at(2, "18:00"));
    assert_eq!(p.sync(), (0, 0));
}

#[test]
fn a_moved_event_leaves_a_task_without_a_due_without_one() {
    let mut p = Phone::new(Kind::Event);
    let task = p.write(CAT, Some(&at(1, "14:00")), None);
    p.sync();
    p.items[0].entry.start = at(1, "16:00");
    p.items[0].entry.due = at(1, "17:00");
    assert_eq!(p.sync(), (0, 1));
    let task = p.s.task(&task.id).unwrap();
    assert_eq!((task.start, task.due), (Some(at(1, "16:00")), None));
    assert_eq!(p.sync(), (0, 0));
}

#[test]
fn finishing_goes_both_ways_between_reminders_and_tasks() {
    let mut p = Phone::new(Kind::Reminder);
    let one = p.linked(CAT, "", "");
    let two = p.linked(NAMELESS, "", "");
    p.item(&one).entry.done = true;
    let task = p.task(NAMELESS);
    p.change(&task, |d| d.status = Status::Completed);
    assert_eq!(p.sync(), (0, 2));
    assert_eq!(p.task(CAT).status, Status::Completed);
    assert!(p.item(&two).entry.done);
    assert_eq!(p.sync(), (0, 0));
    p.item(&one).entry.done = false;
    p.sync();
    assert_eq!(p.task(CAT).status, Status::NeedsAction);
}

#[test]
fn what_is_deleted_on_one_side_is_deleted_on_the_other() {
    for (kind, start, due) in [
        (Kind::Reminder, String::new(), String::new()),
        (Kind::Event, at(1, "14:00"), at(1, "15:00")),
    ] {
        let mut p = Phone::new(kind);
        let first = p.linked(CAT, &start, &due);
        p.linked(NAMELESS, &start, &due);
        p.sync();
        p.delete_item(&first);
        let task = p.task(NAMELESS);
        p.s.delete_task(&task.id).unwrap();
        p.sync();
        assert!(p.tasks().is_empty());
        assert!(p.items.is_empty());
        assert!(p.links.is_empty());
        assert_eq!(p.sync(), (0, 0));
    }
}

#[test]
fn deleting_the_only_task_takes_its_event_off_the_calendar() {
    let mut p = Phone::new(Kind::Event);
    p.put(CAT, &at(1, "14:00"), &at(1, "15:00"));
    p.sync();
    let task = p.task(CAT);
    p.s.delete_task(&task.id).unwrap();
    p.sync();
    assert!(p.items.is_empty());
    assert!(p.tasks().is_empty());
}

#[test]
fn what_is_missing_without_being_deleted_is_kept() {
    let mut p = Phone::new(Kind::Reminder);
    let first = p.linked(CAT, "", "");
    let second = p.linked(NAMELESS, "", "");
    p.delete_item(&first);
    p.delete_item(&second);
    p.sync();
    assert_eq!(p.tasks().len(), 2);

    let mut p = Phone::new(Kind::Reminder);
    let first = p.linked(CAT, "", "");
    p.linked(NAMELESS, "", "");
    p.items.retain(|item| item.id != first);
    p.sync();
    assert_eq!(p.tasks().len(), 2);
    let home = std::mem::replace(&mut p.workspace, UNFILED.into());
    p.delete_item(&first);
    p.sync();
    p.workspace = home;
    p.sync();
    assert_eq!(p.tasks().len(), 2);
    assert_eq!(p.items.len(), 1);
}

#[test]
fn what_was_deleted_before_the_calendar_was_linked_again_stays_on_the_other_side() {
    let mut p = Phone::new(Kind::Reminder);
    let first = p.linked(CAT, "", "");
    p.linked(NAMELESS, "", "");
    p.delete_item(&first);
    let task = p.task(NAMELESS);
    p.s.delete_task(&task.id).unwrap();
    p.fresh = true;
    p.sync();
    p.fresh = false;
    p.sync();
    assert_eq!(p.tasks().len(), 1);
    assert_eq!(p.task(CAT).status, Status::NeedsAction);
    assert_eq!(p.items.len(), 1);
}

#[test]
fn an_item_that_got_a_new_id_keeps_its_task() {
    let mut p = Phone::new(Kind::Reminder);
    let first = p.linked(CAT, "", "");
    let task = p.task(CAT).id;
    p.delete_item(&first);
    p.put(CAT, "", "");
    assert_eq!(p.sync(), (0, 0));
    assert_eq!(p.task(CAT).id, task);
    assert_eq!(p.items.len(), 1);
}

#[test]
fn the_same_thing_on_both_sides_is_tied_instead_of_doubled() {
    for (kind, start) in [
        (Kind::Event, at(1, "14:00")),
        (Kind::Reminder, String::new()),
    ] {
        let mut p = Phone::new(kind);
        let started = (!start.is_empty()).then_some(start.as_str());
        p.write(CAT, started, Some(&at(1, "15:00")));
        p.put(CAT, &start, &at(1, "15:00"));
        assert_eq!(p.sync(), (0, 0));
        assert_eq!((p.tasks().len(), p.items.len()), (1, 1));
        p.links.clear();
        assert_eq!(p.sync(), (0, 0));
        assert_eq!((p.tasks().len(), p.items.len()), (1, 1));
    }
}

#[test]
fn finished_and_past_things_are_not_copied_the_first_time() {
    let mut p = Phone::new(Kind::Reminder);
    let id = p.put(CAT, "", "");
    p.item(&id).entry.done = true;
    let done = p.write(NAMELESS, None, None);
    p.change(&done, |d| d.status = Status::Completed);
    assert_eq!(p.sync(), (0, 0));
    let mut p = Phone::new(Kind::Event);
    p.write(CAT, Some(&at(-3, "14:00")), Some(&at(-3, "15:00")));
    assert_eq!(p.sync(), (0, 0));
}

#[test]
fn only_the_chosen_workspace_and_what_is_inside_it_is_synced() {
    let mut p = Phone::new(Kind::Reminder);
    let home = p.workspace.clone();
    let inner = p.s.create_workspace(Some(&home), "c7ge82").unwrap().id;
    let other = p.s.create_workspace(None, "k3vw9r").unwrap().id;
    for (place, title) in [
        (Some(&*inner), CAT),
        (Some(&*other), NAMELESS),
        (None, "q7xk2mvp"),
    ] {
        p.s.add_task_in(place, title).unwrap();
    }
    p.sync();
    assert_eq!(p.items.len(), 1);
    assert_eq!(p.items[0].entry.title, CAT);
    p.workspace = UNFILED.into();
    p.put("h3nd8wzr", "", "");
    assert_eq!(p.sync(), (1, 0));
    assert!(p.tasks().iter().all(|t| t.title != "h3nd8wzr"));
    assert_eq!(p.items.len(), 3);
}

#[test]
fn a_task_tied_to_another_calendar_is_not_written_again() {
    let mut p = Phone::new(Kind::Reminder);
    p.write(CAT, None, None);
    p.sync();
    p.elsewhere = std::mem::take(&mut p.links).into_values().collect();
    p.items.clear();
    assert_eq!(p.sync(), (0, 0));
    p.elsewhere.clear();
    assert_eq!(p.sync(), (1, 0));
}

#[test]
fn a_calendar_that_cannot_be_changed_is_only_read() {
    let mut p = Phone::new(Kind::Event);
    p.writable = false;
    p.write(NAMELESS, Some(&at(1, "09:00")), None);
    let id = p.put(CAT, &at(2, "14:00"), &at(2, "15:00"));
    assert_eq!(p.sync(), (1, 0));
    let task = p.task(CAT);
    p.change(&task, |d| d.title = "q7xk2mvp".into());
    p.item(&id).entry.description = NAMELESS.into();
    assert_eq!(p.sync(), (0, 1));
    assert_eq!(p.sync(), (0, 0));
    let task = p.task("q7xk2mvp");
    assert_eq!(task.description, NAMELESS);
    assert_eq!(p.items.len(), 1);
}

#[test]
fn a_change_that_did_not_reach_the_calendar_is_sent_the_next_time() {
    let mut p = Phone::new(Kind::Event);
    let id = p.put(CAT, &at(2, "14:00"), &at(2, "15:00"));
    p.sync();
    let task = p.task(CAT);
    p.change(&task, |d| d.title = "q7xk2mvp".into());
    p.item(&id).entry.description = NAMELESS.into();
    let lost = p.plan();
    p.links.extend(lost.links);
    assert_eq!(p.sync(), (0, 1));
    assert_eq!(p.item(&id).entry.title, "q7xk2mvp");
    assert_eq!(p.task("q7xk2mvp").description, NAMELESS);
}

#[test]
fn the_alarm_of_an_event_is_kept_on_its_task() {
    let mut p = Phone::new(Kind::Event);
    let id = p.put(CAT, &at(2, "14:00"), &at(2, "15:00"));
    p.item(&id).alarms = vec![10];
    p.put(NAMELESS, &at(2, "14:00"), &at(2, "15:00"));
    p.sync();
    let (rung, usual) = (p.task(CAT).id, p.task(NAMELESS).id);
    assert_eq!(p.s.task_alerts(&rung).unwrap().timed, Some(vec![70]));
    assert!(p.s.task_alerts(&usual).unwrap().is_standard());
}

#[test]
fn a_task_written_to_the_phone_has_the_alarms_of_the_task() {
    for (kind, start, own, rings) in [
        (Kind::Event, Some(at(1, "14:00")), None, vec![5]),
        (
            Kind::Event,
            Some(at(1, "14:00")),
            Some(vec![0, 70]),
            vec![10],
        ),
        (Kind::Event, Some(at(1, "14:00")), Some(vec![]), vec![]),
        (Kind::Event, Some(add_days(&today(), 1)), None, vec![]),
        (Kind::Reminder, None, Some(vec![15]), vec![15]),
    ] {
        let mut p = Phone::new(kind);
        p.s.set_due_alert_timed(&[5]).unwrap();
        let task = p.write(CAT, start.as_deref(), Some(&at(1, "15:00")));
        p.s.set_task_alerts(&TaskAlerts {
            task_id: task.id,
            timed: own,
            date: None,
        })
        .unwrap();
        p.sync();
        assert_eq!(p.items[0].alarms, rings);
        p.sync();
        assert_eq!(p.items[0].alarms, rings);
    }
}

#[test]
fn each_round_of_a_repeating_event_becomes_its_own_task() {
    let mut p = Phone::new(Kind::Event);
    let first = p.put(CAT, &at(0, "09:00"), &at(0, "09:15"));
    p.sync();
    p.put(CAT, &at(7, "09:00"), &at(7, "09:15"));
    assert_eq!(p.sync(), (1, 0));
    let first = p.item(&first).clone();
    let mut starts: Vec<_> = p.tasks().into_iter().filter_map(|t| t.start).collect();
    starts.sort_unstable();
    assert_eq!(starts, [first.entry.start, at(7, "09:00")]);
    assert_eq!(p.sync(), (0, 0));
}

#[test]
fn an_event_that_starts_to_repeat_keeps_its_task_for_that_round() {
    let mut p = Phone::new(Kind::Event);
    let id = p.put(CAT, &at(0, "09:00"), &at(0, "09:15"));
    p.sync();
    let task = p.task(CAT).id;
    let round = format!("occurrence.1.{id}");
    p.item(&id).id = round.clone();
    p.item(&round).entry.title = NAMELESS.into();
    assert_eq!(p.sync(), (0, 1));
    assert_eq!(p.task(NAMELESS).id, task);
    p.item(&round).id = format!("occurrence.2.{id}");
    p.item(&format!("occurrence.2.{id}")).entry.start = at(7, "09:00");
    p.item(&format!("occurrence.2.{id}")).entry.due = at(7, "09:15");
    assert_eq!(p.sync(), (1, 0));
    assert_eq!(p.tasks().len(), 2);
}

#[test]
fn a_repeating_reminder_that_moves_on_moves_its_task() {
    let mut p = Phone::new(Kind::Reminder);
    let id = p.linked(CAT, "", &at(1, "18:00"));
    let task = p.task(CAT);
    p.change(&task, |d| d.status = Status::Completed);
    p.sync();
    p.item(&id).entry.done = false;
    p.item(&id).entry.due = at(8, "18:00");
    assert_eq!(p.sync(), (0, 1));
    let task = p.task(CAT);
    assert_eq!(task.due, Some(at(8, "18:00")));
    assert_eq!(task.status, Status::NeedsAction);
}

#[test]
fn ties_kept_as_a_bare_task_id_still_work() {
    let mut p = Phone::new(Kind::Event);
    let old = p.write(CAT, None, Some(&at(2, "14:00")));
    let id = p.put(CAT, &at(2, "14:00"), &at(2, "15:00"));
    p.links.insert(id.clone(), old.id.clone());
    let far = p.write(NAMELESS, Some(&at(3, "14:00")), None);
    p.links.insert("occurrence.1.x74ph2".into(), far.id);
    assert_eq!(p.sync(), (0, 0));
    assert_eq!((p.tasks().len(), p.items.len()), (2, 1));
    assert_eq!(p.s.task(&old.id).unwrap().due, Some(at(2, "14:00")));
    p.item(&id).entry.start = at(4, "10:00");
    p.item(&id).entry.due = at(4, "11:00");
    assert_eq!(p.sync(), (0, 1));
    assert_eq!(p.s.task(&old.id).unwrap().start, Some(at(4, "10:00")));
}

#[test]
fn all_the_workspaces_go_into_one_calendar_and_what_it_brings_goes_to_the_place_to_add_to() {
    let mut p = Phone::new(Kind::Event);
    let home = p.workspace.clone();
    let other = p.s.create_workspace(None, "k3vw9r").unwrap().id;
    for (place, title) in [
        (Some(home), "h3nd8wzr"),
        (Some(other.clone()), "q7xk2mvp"),
        (None, "t5hv1c"),
    ] {
        let mut draft = p.s.quick_draft(place.as_deref()).unwrap();
        draft.title = title.into();
        draft.start = Some(at(1, "09:00"));
        draft.due = Some(at(1, "10:00"));
        p.s.create_task_shown(place.as_deref(), &draft).unwrap();
    }
    p.workspace = ALL.into();
    p.into = Some(other.clone());
    p.put("w3nq8r", &at(2, "14:00"), &at(2, "15:00"));

    assert_eq!(p.sync(), (4, 0));
    assert_eq!(p.task("w3nq8r").workspace_id, Some(other));
}

#[test]
fn a_calendar_chosen_for_a_workspace_takes_it_from_the_calendar_of_all() {
    let mut p = Phone::new(Kind::Reminder);
    let home = p.workspace.clone();
    let inner = p.s.create_workspace(Some(&home), "c7ge82").unwrap().id;
    for (place, title) in [(Some(inner), "h3nd8wzr"), (None, "q7xk2mvp")] {
        let mut draft = p.s.quick_draft(place.as_deref()).unwrap();
        draft.title = title.into();
        p.s.create_task_shown(place.as_deref(), &draft).unwrap();
    }
    p.workspace = ALL.into();
    p.into = Some(UNFILED.into());
    p.others = vec![vec![home.clone()]];

    assert_eq!(p.sync(), (1, 0));
    assert_eq!(p.items[0].entry.title, "q7xk2mvp");

    p.workspace = home;
    p.others = vec![vec![ALL.into()]];
    p.items.clear();
    p.links.clear();

    assert_eq!(p.sync(), (1, 0));
    assert_eq!(p.items[0].entry.title, "h3nd8wzr");
}

#[test]
fn every_chosen_workspace_is_synced_into_the_same_calendar() {
    let mut p = Phone::new(Kind::Reminder);
    let other = p.s.create_workspace(None, "k3vw9r").unwrap().id;
    let mut draft = p.s.quick_draft(Some(&other)).unwrap();
    draft.title = "h3nd8wzr".into();
    p.s.create_task_shown(Some(&other), &draft).unwrap();
    p.also = vec![other];

    assert_eq!(p.sync(), (1, 0));
}

#[test]
fn the_places_to_choose_are_the_workspaces_and_the_unfiled() {
    let mut s = Store::open_in_memory().unwrap();
    let id = s.create_workspace(None, "m5zx82").unwrap().id;
    s.create_workspace(Some(&id), "c7ge82").unwrap();
    let names: Vec<_> = s
        .agenda_places()
        .unwrap()
        .into_iter()
        .map(|p| p.name)
        .collect();
    assert_eq!(names, ["m5zx82", "m5zx82 / c7ge82", "未分類"]);
}

#[test]
fn choosing_a_workspace_off_the_calendar_of_all_leaves_the_others_chosen() {
    let mut s = Store::open_in_memory().unwrap();
    let first = s.create_workspace(None, "m5zx82").unwrap().id;
    let inner = s.create_workspace(Some(&first), "c7ge82").unwrap().id;
    let second = s.create_workspace(None, "k3vw9r").unwrap().id;
    let all = vec![ALL.to_owned()];

    assert!(s.agenda_toggle(&all, ALL).unwrap().is_empty());
    assert_eq!(s.agenda_toggle(&[], ALL).unwrap(), all);
    assert_eq!(
        s.agenda_toggle(&all, &first).unwrap(),
        vec![second.clone(), UNFILED.to_owned()]
    );
    assert_eq!(
        s.agenda_toggle(std::slice::from_ref(&first), &inner)
            .unwrap(),
        Vec::<String>::new()
    );
    assert_eq!(
        s.agenda_toggle(std::slice::from_ref(&first), &second)
            .unwrap(),
        vec![first, second]
    );
}

#[test]
fn widening_a_calendar_of_one_workspace_to_all_adds_only_what_is_new() {
    let mut p = Phone::new(Kind::Reminder);
    let other = p.s.create_workspace(None, "k3vw9r").unwrap().id;
    p.write(CAT, None, None);
    assert_eq!(p.sync(), (1, 0));
    p.s.add_task_in(Some(&*other), NAMELESS).unwrap();
    p.workspace = ALL.into();

    assert_eq!(p.sync(), (1, 0));
    assert_eq!(p.sync(), (0, 0));
    assert_eq!(p.items.len(), 2);
    assert_eq!(p.tasks().len(), 2);
}

#[test]
fn a_task_already_in_the_calendar_of_all_stays_there_when_its_workspace_gets_a_calendar() {
    let mut p = Phone::new(Kind::Reminder);
    let home = p.workspace.clone();
    p.write(CAT, None, None);
    p.workspace = ALL.into();
    assert_eq!(p.sync(), (1, 0));
    let links = std::mem::take(&mut p.links);
    let items = std::mem::take(&mut p.items);

    p.workspace = home.clone();
    p.elsewhere = links.values().cloned().collect();
    p.others = vec![vec![ALL.into()]];
    assert_eq!(p.sync(), (0, 0));

    p.workspace = ALL.into();
    p.links = links;
    p.items = items;
    p.elsewhere.clear();
    p.others = vec![vec![home]];
    assert_eq!(p.sync(), (0, 0));
    assert_eq!(p.items.len(), 1);
}

#[test]
fn leaving_a_workspace_out_of_a_calendar_keeps_the_reminder_and_the_task() {
    let mut p = Phone::new(Kind::Reminder);
    let other = p.s.create_workspace(None, "k3vw9r").unwrap().id;
    p.write(CAT, None, None);
    assert_eq!(p.sync(), (1, 0));
    let home = std::mem::replace(&mut p.workspace, other);

    assert_eq!(p.sync(), (0, 0));
    p.workspace = home;
    assert_eq!(p.sync(), (0, 0));
    assert_eq!(p.items.len(), 1);
    assert_eq!(p.tasks().len(), 1);
}

#[test]
fn a_task_moved_to_another_workspace_is_not_written_into_a_second_calendar() {
    let mut p = Phone::new(Kind::Reminder);
    let other = p.s.create_workspace(None, "k3vw9r").unwrap().id;
    let task = p.write(CAT, None, None);
    p.others = vec![vec![ALL.into()]];
    assert_eq!(p.sync(), (1, 0));
    p.s.move_task(&task.id, Some(&other)).unwrap();
    assert_eq!(p.sync(), (0, 0));
    assert_eq!(p.items.len(), 1);

    let home = std::mem::replace(&mut p.workspace, ALL.into());
    p.elsewhere = std::mem::take(&mut p.links).into_values().collect();
    p.items.clear();
    p.others = vec![vec![home]];
    assert_eq!(p.sync(), (0, 0));
}

#[test]
fn only_what_was_made_after_its_task_is_moved_to_the_calendar_of_the_app() {
    let mut p = Phone::new(Kind::Reminder);
    let task = p.write(CAT, None, None);
    let born = task.created_at / 1000;
    let links: BTreeMap<String, String> = ["k1", "k2", "k3", "k4"]
        .map(|key| (key.to_owned(), task.id.clone()))
        .into_iter()
        .chain([("k5".to_owned(), "x74ph2".to_owned())])
        .collect();
    let made = BTreeMap::from([
        ("k1".to_owned(), born + 1),
        ("k2".to_owned(), born),
        ("k3".to_owned(), born - 1),
        ("k5".to_owned(), born + 1),
        ("k6".to_owned(), born + 1),
    ]);
    assert_eq!(p.s.agenda_moves(&links, &made).unwrap(), ["k1"]);
}

#[test]
fn a_reminder_deleted_outside_takes_its_task_and_is_told_as_removed() {
    let mut phone = Phone::new(Kind::Reminder);
    let id = phone.linked(CAT, "", "2031-04-05");
    phone.delete_item(&id);
    let made = phone.plan();
    assert_eq!((made.added, made.updated, made.removed), (0, 0, 1));
    assert!(phone.tasks().is_empty());
}
