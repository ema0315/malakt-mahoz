use crate::{
    alert::{TaskAlerts, MAX_MINUTES},
    model::{date_of, time_of},
    text::normalize_line,
    view, Result, Scope, Status, Store, Task, TaskDraft, TaskFilter,
};
use malakt_words::say;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

pub const UNFILED: &str = "unfiled";
pub const ALL: &str = "all";
const UNTITLED: &str = "無題";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Event,
    Reminder,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    pub title: String,
    pub description: String,
    pub start: String,
    pub due: String,
    pub done: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Item {
    pub id: String,
    #[serde(flatten)]
    pub entry: Entry,
    #[serde(default)]
    pub alarms: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Outside {
    pub kind: Kind,
    pub workspaces: Vec<String>,
    pub into: String,
    #[serde(default)]
    pub others: Vec<Vec<String>>,
    pub writable: bool,
    pub items: Vec<Item>,
    #[serde(default)]
    pub links: BTreeMap<String, String>,
    #[serde(default)]
    pub elsewhere: Vec<String>,
    #[serde(default)]
    pub gone: Vec<String>,
    #[serde(default)]
    pub fresh: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Write {
    pub id: String,
    pub entry: Entry,
    pub link: String,
    pub alarms: Vec<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Synced {
    pub links: BTreeMap<String, String>,
    pub writes: Vec<Write>,
    pub removes: Vec<String>,
    pub dropped: Vec<String>,
    pub added: usize,
    pub updated: usize,
    pub removed: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Link {
    task: String,
    base: Option<Entry>,
    #[serde(default)]
    cut: bool,
}

impl Link {
    fn read(raw: &str) -> Self {
        serde_json::from_str(raw).unwrap_or_else(|_| Self {
            task: raw.to_owned(),
            base: None,
            cut: false,
        })
    }

    fn told(task: &str, base: &Entry) -> Result<String> {
        Ok(serde_json::to_string(&Self {
            task: task.to_owned(),
            base: Some(base.clone()),
            cut: false,
        })?)
    }

    fn severed(&self) -> Result<String> {
        Ok(serde_json::to_string(&Self {
            cut: true,
            ..self.clone()
        })?)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Turn {
    Stay,
    Take,
    Push,
}

fn turn<T: PartialEq>(base: Option<&T>, outside: &T, ours: &T, blank: bool) -> Turn {
    match base {
        _ if outside == ours => Turn::Stay,
        None if blank => Turn::Push,
        Some(base) if base == outside => Turn::Push,
        _ => Turn::Take,
    }
}

const MOMENT: &str = "%Y-%m-%d %H:%M";

fn moment(text: &str) -> Option<chrono::NaiveDateTime> {
    chrono::NaiveDateTime::parse_from_str(text, MOMENT).ok()
}

fn hour_later(start: &str) -> String {
    match moment(start) {
        Some(at) => (at + chrono::Duration::hours(1)).format(MOMENT).to_string(),
        None => start.to_owned(),
    }
}

fn lasts(entry: &Entry) -> Option<u32> {
    let due = moment(&entry.due)?;
    let start = moment(&entry.start).unwrap_or(due);
    u32::try_from((due - start).num_minutes()).ok()
}

fn span(start: &str, due: &str) -> (String, String) {
    let end = if time_of(start).is_none() {
        date_of(due).max(start).to_owned()
    } else if time_of(due).is_some() && due > start {
        due.to_owned()
    } else if time_of(due).is_none() && due > date_of(start) {
        format!("{due} 23:59")
    } else {
        hour_later(start)
    };
    (start.to_owned(), end)
}

fn plain(text: &str) -> String {
    text.replace("\r\n", "\n").trim().to_owned()
}

fn seen(kind: Kind, entry: &Entry) -> Entry {
    let title = normalize_line(&entry.title);
    let (start, due) = match kind {
        Kind::Event => span(&entry.start, &entry.due),
        Kind::Reminder => (String::new(), entry.due.clone()),
    };
    Entry {
        title: if title.is_empty() {
            UNTITLED.into()
        } else {
            title
        },
        description: plain(&entry.description),
        start,
        due,
        done: kind == Kind::Reminder && entry.done,
    }
}

fn face(kind: Kind, task: &Task) -> Entry {
    let start = task.start.clone().unwrap_or_default();
    let due = task.due.clone().unwrap_or_default();
    let (start, due) = match kind {
        Kind::Event if start.is_empty() => Default::default(),
        Kind::Event => span(&start, &due),
        Kind::Reminder => (String::new(), due),
    };
    Entry {
        title: normalize_line(&task.title),
        description: plain(&task.description),
        start,
        due,
        done: kind == Kind::Reminder && task.status == Status::Completed,
    }
}

struct Merge {
    draft: Option<TaskDraft>,
    kept: Option<Entry>,
    push: Option<Entry>,
}

fn merge(kind: Kind, task: &Task, outside: &Entry, base: Option<&Entry>) -> Merge {
    let ours = face(kind, task);
    let mut draft = TaskDraft::from(task);
    let mut push = outside.clone();
    let mut kept = outside.clone();
    let mut turns = Vec::new();

    let title = turn(base.map(|b| &b.title), &outside.title, &ours.title, false);
    match title {
        Turn::Take => draft.title = outside.title.clone(),
        Turn::Push => {
            push.title = ours.title.clone();
            kept.title = base.map(|b| b.title.clone()).unwrap_or_default();
        }
        Turn::Stay => {}
    }
    turns.push(title);

    let description = turn(
        base.map(|b| &b.description),
        &outside.description,
        &ours.description,
        outside.description.is_empty(),
    );
    match description {
        Turn::Take => draft.description = outside.description.clone(),
        Turn::Push => {
            push.description = ours.description.clone();
            kept.description = base.map(|b| b.description.clone()).unwrap_or_default();
        }
        Turn::Stay => {}
    }
    turns.push(description);

    let when = |entry: &Entry| (entry.start.clone(), entry.due.clone());
    let mut time = turn(
        base.map(when).as_ref(),
        &when(outside),
        &when(&ours),
        kind == Kind::Reminder && outside.due.is_empty(),
    );
    if kind == Kind::Event && ours.start.is_empty() {
        let due = task.due.as_deref().unwrap_or_default();
        let known = base.is_none() && due == outside.start;
        if time == Turn::Push || known {
            time = Turn::Stay;
        }
    }
    match time {
        Turn::Take if kind == Kind::Event => {
            let usual = task.start.is_some()
                && task.due.is_none()
                && span(&outside.start, "").1 == outside.due;
            draft.start = Some(outside.start.clone());
            draft.due = (!usual).then(|| outside.due.clone());
        }
        Turn::Take => draft.due = (!outside.due.is_empty()).then(|| outside.due.clone()),
        Turn::Push => {
            (push.start, push.due) = when(&ours);
            (kept.start, kept.due) = base.map(when).unwrap_or_default();
        }
        Turn::Stay => {}
    }
    turns.push(time);

    let done = turn(
        base.map(|b| &b.done),
        &outside.done,
        &ours.done,
        !outside.done,
    );
    match done {
        Turn::Take => {
            draft.status = if outside.done {
                Status::Completed
            } else {
                Status::NeedsAction
            }
        }
        Turn::Push => {
            push.done = ours.done;
            kept.done = base.is_some_and(|b| b.done);
        }
        Turn::Stay => {}
    }
    turns.push(done);

    let pushes = turns.contains(&Turn::Push);
    Merge {
        draft: turns.contains(&Turn::Take).then_some(draft),
        kept: (!pushes || base.is_some()).then_some(kept),
        push: pushes.then_some(push),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Place {
    pub id: String,
    pub name: String,
    pub within: Vec<String>,
}

fn line<'a>(id: &'a str, parents: &HashMap<&'a str, Option<&'a str>>) -> Vec<&'a str> {
    std::iter::successors(Some(id), |at| parents.get(at).copied().flatten()).collect()
}

fn reach(
    chosen: &[String],
    place: Option<&str>,
    parents: &HashMap<&str, Option<&str>>,
) -> Option<usize> {
    let is_chosen = |id: &str| chosen.iter().any(|one| one == id);
    let exact = match place {
        None => is_chosen(UNFILED).then_some(1),
        Some(id) => {
            let line = line(id, parents);
            line.iter()
                .position(|at| is_chosen(at))
                .map(|at| line.len() - at)
        }
    };
    exact.or_else(|| is_chosen(ALL).then_some(0))
}

fn once<'a>(links: &'a BTreeMap<&str, Link>, item: &str) -> Option<&'a Link> {
    let (_, series) = item.strip_prefix("occurrence.")?.split_once('.')?;
    let link = links.get(series)?;
    let tied = links.values().filter(|l| l.task == link.task).count();
    (tied == 1).then_some(link)
}

impl Store {
    fn take_alarms(&mut self, task: &str, item: &Item, entry: &Entry) -> Result<()> {
        let Some(long) = lasts(entry).filter(|_| !item.alarms.is_empty()) else {
            return Ok(());
        };
        let timed = item.alarms.iter().map(|before| before.saturating_add(long));
        self.set_task_alerts(&TaskAlerts {
            task_id: task.to_owned(),
            timed: Some(timed.filter(|m| *m <= MAX_MINUTES).collect()),
            date: None,
        })
    }

    fn alarms_of(&self, task: &str, entry: &Entry) -> Result<Vec<u32>> {
        let Some(long) = lasts(entry) else {
            return Ok(vec![]);
        };
        Ok(match self.task_alerts(task)?.timed {
            Some(own) => own.iter().filter_map(|m| m.checked_sub(long)).collect(),
            None => self.due_alert_standard()?.timed,
        })
    }

    pub fn sync_agenda(&mut self, outside: &Outside) -> Result<Synced> {
        let kind = outside.kind;
        let workspaces = self.workspaces()?;
        let parents: HashMap<&str, Option<&str>> = workspaces
            .iter()
            .map(|one| (one.id.as_str(), one.parent_id.as_deref()))
            .collect();
        let home = Some(outside.into.as_str()).filter(|id| parents.contains_key(id));
        let every: Vec<Task> = self.tasks(Scope::All, &TaskFilter::default())?;
        let rank = |task: &Task| reach(&outside.workspaces, task.workspace_id.as_deref(), &parents);
        let by_id: HashMap<&str, &Task> = every
            .iter()
            .filter(|task| rank(task).is_some() || task.workspace_id.as_deref() == home)
            .map(|t| (t.id.as_str(), t))
            .collect();
        let tasks: Vec<&Task> = every.iter().filter(|task| rank(task).is_some()).collect();
        let mut links: BTreeMap<&str, Link> = outside
            .links
            .iter()
            .map(|(key, raw)| (key.as_str(), Link::read(raw)))
            .collect();
        let mut here: HashSet<String> = links.values().map(|link| link.task.clone()).collect();
        let away: HashSet<String> = outside
            .elsewhere
            .iter()
            .map(|raw| Link::read(raw).task)
            .collect();
        let mut made = Synced::default();
        let exists: HashMap<&str, &Task> =
            every.iter().map(|task| (task.id.as_str(), task)).collect();
        let present: HashSet<&str> = outside.items.iter().map(|item| item.id.as_str()).collect();
        let gone: Vec<&str> = outside
            .gone
            .iter()
            .map(String::as_str)
            .filter(|key| links.contains_key(key) && !present.contains(key))
            .collect();
        for &old in &gone {
            let Some(task) = links.get(old).and_then(|l| by_id.get(l.task.as_str())) else {
                continue;
            };
            let ours = face(kind, task);
            let moved = outside.items.iter().find(|item| {
                !links.contains_key(item.id.as_str()) && seen(kind, &item.entry) == ours
            });
            if let Some((item, link)) = moved.and_then(|item| Some((item, links.remove(old)?))) {
                links.insert(item.id.as_str(), link);
                made.dropped.push(old.to_owned());
            }
        }
        let lost = links
            .values()
            .filter(|link| !exists.contains_key(link.task.as_str()))
            .count();
        let emptied = every.is_empty() && lost > 1;
        let mut ids = HashSet::new();
        for item in &outside.items {
            if item.id.is_empty() || !ids.insert(item.id.as_str()) {
                continue;
            }
            let entry = seen(kind, &item.entry);
            let link = links
                .get(item.id.as_str())
                .or_else(|| once(&links, &item.id));
            let task = match link {
                Some(link) => match by_id.get(link.task.as_str()) {
                    Some(task) => *task,
                    None => {
                        let own = links.contains_key(item.id.as_str());
                        if own && !link.cut && !exists.contains_key(link.task.as_str()) {
                            if outside.fresh {
                                made.links.insert(item.id.clone(), link.severed()?);
                            } else if outside.writable && !emptied {
                                made.removes.push(item.id.clone());
                                made.removed += 1;
                            }
                        }
                        continue;
                    }
                },
                None if entry.done => continue,
                None => {
                    let same = tasks.iter().copied().find(|task| {
                        let ours = face(kind, task);
                        !here.contains(&task.id)
                            && (kind == Kind::Event
                                || task.start.is_none() && task.status.is_open())
                            && (&ours.title, &ours.start, &ours.due)
                                == (&entry.title, &entry.start, &entry.due)
                    });
                    match same {
                        Some(task) => task,
                        None if kind == Kind::Reminder => continue,
                        None => {
                            let mut draft = self.quick_draft(home)?;
                            draft.title = entry.title.clone();
                            draft.description = entry.description.clone();
                            draft.start = (!entry.start.is_empty()).then(|| entry.start.clone());
                            draft.due = (!entry.due.is_empty()).then(|| entry.due.clone());
                            let task = self.create_task_shown(home, &draft)?;
                            self.take_alarms(&task.id, item, &entry)?;
                            made.links
                                .insert(item.id.clone(), Link::told(&task.id, &entry)?);
                            made.added += 1;
                            continue;
                        }
                    }
                }
            };
            here.insert(task.id.clone());
            let merged = merge(kind, task, &entry, link.and_then(|l| l.base.as_ref()));
            if let Some(draft) = &merged.draft {
                self.update_task(&task.id, draft)?;
            }
            let push = merged.push.filter(|_| outside.writable);
            if merged.draft.is_some() || push.is_some() {
                made.updated += 1;
            }
            if let Some(kept) = merged.kept {
                made.links
                    .insert(item.id.clone(), Link::told(&task.id, &kept)?);
            }
            if let Some(push) = push {
                made.writes.push(Write {
                    id: item.id.clone(),
                    link: Link::told(&task.id, &push)?,
                    entry: push,
                    alarms: vec![],
                });
            }
        }
        let today = view::today();
        let unread = outside.items.is_empty() && gone.len() > 1;
        let mut deleted = HashSet::new();
        for &key in &gone {
            let Some(link) = links.get(key).filter(|link| !link.cut) else {
                continue;
            };
            if outside.fresh {
                made.links.insert(key.to_owned(), link.severed()?);
                continue;
            }
            let Some(task) = exists
                .get(link.task.as_str())
                .filter(|task| !deleted.contains(&task.id))
            else {
                made.dropped.push(key.to_owned());
                continue;
            };
            if unread || !outside.writable {
                continue;
            }
            let tied = away.contains(&task.id)
                || links.iter().any(|(other, l)| {
                    l.task == link.task
                        && (present.contains(other) || !gone.contains(other))
                        && *other != key
                });
            let past = kind == Kind::Event
                && task
                    .due
                    .as_deref()
                    .or(task.start.as_deref())
                    .is_none_or(|day| date_of(day) < &*today);
            if tied {
                made.dropped.push(key.to_owned());
            } else if !past && by_id.contains_key(task.id.as_str()) {
                self.delete_task(&task.id)?;
                deleted.insert(task.id.clone());
                made.dropped.push(key.to_owned());
                made.removed += 1;
            } else {
                made.links.insert(key.to_owned(), link.severed()?);
            }
        }
        if !outside.writable {
            return Ok(made);
        }
        for task in &tasks {
            let fits = match kind {
                Kind::Event => task.start.is_some() && date_of(&face(kind, task).due) >= &*today,
                Kind::Reminder => task.start.is_none(),
            };
            let claimed = outside
                .others
                .iter()
                .any(|chosen| reach(chosen, task.workspace_id.as_deref(), &parents) > rank(task));
            if !fits
                || claimed
                || !task.status.is_open()
                || here.contains(&task.id)
                || away.contains(&task.id)
            {
                continue;
            }
            let entry = face(kind, task);
            made.writes.push(Write {
                id: String::new(),
                link: Link::told(&task.id, &entry)?,
                alarms: self.alarms_of(&task.id, &entry)?,
                entry,
            });
            made.added += 1;
        }
        Ok(made)
    }

    pub fn agenda_moves(
        &self,
        links: &BTreeMap<String, String>,
        made: &BTreeMap<String, i64>,
    ) -> Result<Vec<String>> {
        let born: HashMap<String, i64> = self
            .tasks(Scope::All, &TaskFilter::default())?
            .into_iter()
            .map(|task| (task.id, task.created_at / 1000))
            .collect();
        Ok(links
            .iter()
            .filter(|(key, raw)| {
                made.get(*key)
                    .zip(born.get(&Link::read(raw).task))
                    .is_some_and(|(item, task)| item > task)
            })
            .map(|(key, _)| key.clone())
            .collect())
    }

    pub fn agenda_places(&self) -> Result<Vec<Place>> {
        let workspaces = self.workspaces()?;
        let parents: HashMap<&str, Option<&str>> = workspaces
            .iter()
            .map(|one| (one.id.as_str(), one.parent_id.as_deref()))
            .collect();
        let mut places: Vec<_> = view::workspace_paths(&workspaces)
            .into_iter()
            .map(|(id, name)| Place {
                within: line(id, &parents)
                    .into_iter()
                    .skip(1)
                    .map(str::to_owned)
                    .collect(),
                id: id.to_owned(),
                name,
            })
            .collect();
        places.sort_by(|a, b| a.name.cmp(&b.name));
        places.push(Place {
            id: UNFILED.into(),
            name: say!("未分類").into(),
            within: vec![],
        });
        Ok(places)
    }

    pub fn agenda_toggle(&self, chosen: &[String], place: &str) -> Result<Vec<String>> {
        let places = self.agenda_places()?;
        let checked = |one: &Place| {
            chosen
                .iter()
                .any(|id| id == ALL || *id == one.id || one.within.contains(id))
        };
        if place == ALL {
            let every = chosen.iter().any(|id| id == ALL);
            return Ok(if every { vec![] } else { vec![ALL.into()] });
        }
        let Some(picked) = places.iter().find(|one| one.id == place) else {
            return Ok(chosen.to_vec());
        };
        if !checked(picked) {
            let mut next = chosen.to_vec();
            next.push(picked.id.clone());
            return Ok(next);
        }
        Ok(places
            .iter()
            .filter(|one| {
                checked(one)
                    && one.id != picked.id
                    && !one.within.contains(&picked.id)
                    && !picked.within.contains(&one.id)
            })
            .map(|one| one.id.clone())
            .collect())
    }
}
