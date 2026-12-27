use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::Arc;

use malakt_words::say;
use rusqlite::Connection;

use crate::{Error, Id, Result, Scope, Store, Task, TaskFilter};

const TABLES: &[(&str, &str)] = &[
    ("tasks", "id"),
    ("task_assignees", "task_id"),
    ("task_categories", "task_id"),
    ("task_urls", "task_id"),
    ("task_links", "task_id"),
    ("comments", "task_id"),
    ("task_alerts", "task_id"),
];

const MAX_PATCH: usize = 200;

const LOG_SLOTS: i64 = 64;

pub(crate) fn log_changes(conn: &Connection) -> Result<i64> {
    let who: i64 = conn.query_row("SELECT random()", [], |r| r.get(0))?;
    let log = |id: &str, when: &str| {
        format!(
            "UPDATE task_log SET n = n + 1 WHERE slot = -1{when};
             UPDATE task_log SET n = (SELECT n FROM task_log WHERE slot = -1), id = {id}, who = {who}
                 WHERE slot = (SELECT n % {LOG_SLOTS} FROM task_log WHERE slot = -1){when};"
        )
    };
    for (table, column) in TABLES {
        let new = log(&format!("new.{column}"), "");
        let old = log(&format!("old.{column}"), "");
        let moved = log(
            &format!("new.{column}"),
            &format!(" AND new.{column} <> old.{column}"),
        );
        conn.execute_batch(&format!(
            "CREATE TEMP TRIGGER logged_{table}_insert AFTER INSERT ON main.{table} BEGIN {new} END;
             CREATE TEMP TRIGGER logged_{table}_update AFTER UPDATE ON main.{table} BEGIN {old} {moved} END;
             CREATE TEMP TRIGGER logged_{table}_delete AFTER DELETE ON main.{table} BEGIN {old} END;"
        ))?;
    }
    Ok(who)
}

fn install(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TEMP TABLE task_touched(seq INTEGER PRIMARY KEY AUTOINCREMENT, id TEXT NOT NULL);",
    )?;
    for (table, column) in TABLES {
        conn.execute_batch(&format!(
            "CREATE TEMP TRIGGER touched_{table}_insert AFTER INSERT ON main.{table} BEGIN
                 INSERT INTO task_touched(id) VALUES (new.{column});
             END;
             CREATE TEMP TRIGGER touched_{table}_update AFTER UPDATE ON main.{table} BEGIN
                 INSERT INTO task_touched(id) VALUES (old.{column});
                 INSERT INTO task_touched(id) SELECT new.{column} WHERE new.{column} <> old.{column};
             END;
             CREATE TEMP TRIGGER touched_{table}_delete AFTER DELETE ON main.{table} BEGIN
                 INSERT INTO task_touched(id) VALUES (old.{column});
             END;"
        ))?;
    }
    Ok(())
}

#[derive(Default)]
pub(crate) struct Cache {
    installed: bool,
    seen: Option<Seen>,
    tasks: Tasks,
    version: u64,
    log: VecDeque<(u64, Option<Vec<Id>>)>,
    by_id: HashMap<Id, Arc<Task>>,
    gone: HashMap<Id, String>,
    names: HashMap<Id, String>,
    derived: Option<Derived>,
    log_seen: Option<i64>,
    pub(crate) inner: crate::search::InnerCache,
}

#[derive(Default)]
struct Derived {
    open: HashMap<Id, u32>,
    categories: HashMap<Option<Id>, BTreeMap<String, u32>>,
    due: Option<Due>,
}

struct Due {
    until: String,
    assignee: Option<Id>,
    tasks: Vec<Arc<Task>>,
}

fn is_due(task: &Task, until: &str, assignee: Option<&str>) -> bool {
    task.status.is_open()
        && task
            .due
            .as_deref()
            .is_some_and(|due| due.get(..10).unwrap_or(due) <= until)
        && assignee.is_none_or(|id| task.assignee_ids.iter().any(|a| a == id))
}

fn due_order(task: &Task) -> (Option<&str>, bool, u8, &str) {
    (
        task.due.as_deref(),
        task.priority == 0,
        task.priority,
        task.id.as_str(),
    )
}

impl Due {
    fn of(tasks: &[Arc<Task>], until: &str, assignee: Option<&str>) -> Self {
        let mut due: Vec<Arc<Task>> = tasks
            .iter()
            .filter(|task| is_due(task, until, assignee))
            .cloned()
            .collect();
        due.sort_by(|a, b| due_order(a).cmp(&due_order(b)));
        Due {
            until: until.to_owned(),
            assignee: assignee.map(str::to_owned),
            tasks: due,
        }
    }
}

impl Derived {
    fn of(tasks: &[Arc<Task>]) -> Self {
        let mut derived = Derived::default();
        for task in tasks {
            derived.count(task, true);
        }
        derived
    }

    fn count(&mut self, task: &Task, add: bool) {
        fn step(n: Option<&mut u32>, add: bool) -> bool {
            match n {
                Some(n) if add => *n += 1,
                Some(n) if *n > 1 => *n -= 1,
                Some(_) => return true,
                None => return add,
            }
            false
        }
        if task.status.is_open() {
            for place in task.workspace_id.iter().chain(&task.linked_workspace_ids) {
                if step(self.open.get_mut(place), add) {
                    if add {
                        self.open.insert(place.clone(), 1);
                    } else {
                        self.open.remove(place);
                    }
                }
            }
        }
        if !task.categories.is_empty() {
            let mut places: Vec<Option<&Id>> = vec![task.workspace_id.as_ref()];
            for linked in &task.linked_workspace_ids {
                if !places.contains(&Some(linked)) {
                    places.push(Some(linked));
                }
            }
            for place in places {
                let counts = self.categories.entry(place.cloned()).or_default();
                for category in &task.categories {
                    if step(counts.get_mut(category), add) {
                        if add {
                            counts.insert(category.clone(), 1);
                        } else {
                            counts.remove(category);
                        }
                    }
                }
                if counts.is_empty() {
                    self.categories.remove(&place.cloned());
                }
            }
        }
    }

    fn remove(&mut self, task: &Task) {
        self.count(task, false);
        if let Some(due) = &mut self.due {
            if is_due(task, &due.until, due.assignee.as_deref()) {
                let at = due
                    .tasks
                    .partition_point(|t| due_order(t) < due_order(task));
                if due.tasks.get(at).is_some_and(|t| t.id == task.id) {
                    due.tasks.remove(at);
                }
            }
        }
    }

    fn add(&mut self, task: &Arc<Task>) {
        self.count(task, true);
        if let Some(due) = &mut self.due {
            if is_due(task, &due.until, due.assignee.as_deref()) {
                let at = due
                    .tasks
                    .partition_point(|t| due_order(t) < due_order(task));
                due.tasks.insert(at, task.clone());
            }
        }
    }
}

const LOG: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Changes {
    All,
    Tasks(Vec<Id>),
}

impl Cache {
    fn note(&mut self, changed: Option<Vec<Id>>) {
        self.version += 1;
        self.log.push_back((self.version, changed));
        if self.log.len() > LOG {
            self.log.pop_front();
        }
    }
}

#[derive(Clone, Copy)]
struct Seen {
    seq: i64,
}

pub type Tasks = Arc<Vec<Arc<Task>>>;

enum Touched {
    All,
    Tasks(Vec<Id>),
}

fn order(task: &Task) -> (Option<&str>, i64, &str) {
    (
        task.workspace_id.as_deref(),
        task.position,
        task.id.as_str(),
    )
}

impl Store {
    fn log_head(&self) -> Result<i64> {
        Ok(self
            .conn
            .prepare_cached("SELECT COALESCE(MAX(n), -1) FROM task_log WHERE slot = -1")?
            .query_row([], |r| r.get(0))?)
    }

    fn logged_elsewhere(&self, before: i64, head: i64, own: i64) -> Result<Touched> {
        if head - before == own {
            return Ok(Touched::Tasks(Vec::new()));
        }
        if head < before || head - before > LOG_SLOTS {
            return Ok(Touched::All);
        }
        let ids: Vec<Id> = self
            .conn
            .prepare_cached(
                "SELECT DISTINCT id FROM task_log
                 WHERE slot >= 0 AND n > ?1 AND who IS NOT ?2 AND id IS NOT NULL",
            )?
            .query_map(rusqlite::params![before, self.who], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        if self.log_head()? != head {
            return Ok(Touched::All);
        }
        Ok(Touched::Tasks(ids))
    }

    fn own_touched(&self, before: Seen) -> Result<Touched> {
        let (first, last): (Option<i64>, Option<i64>) =
            self.conn
                .query_row("SELECT MIN(seq), MAX(seq) FROM task_touched", [], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })?;
        let Some((first, last)) = first.zip(last) else {
            return Ok(Touched::Tasks(Vec::new()));
        };
        if last <= before.seq {
            return Ok(Touched::Tasks(Vec::new()));
        }
        if first > before.seq + 1 {
            return Ok(Touched::All);
        }
        let ids: Vec<Id> = self
            .conn
            .prepare_cached("SELECT DISTINCT id FROM task_touched WHERE seq > ?1 LIMIT ?2")?
            .query_map(rusqlite::params![before.seq, MAX_PATCH as i64 + 1], |r| {
                r.get(0)
            })?
            .collect::<rusqlite::Result<_>>()?;
        self.conn
            .execute("DELETE FROM task_touched WHERE seq <= ?1", [last])?;
        if ids.len() > MAX_PATCH {
            return Ok(Touched::All);
        }
        Ok(Touched::Tasks(ids))
    }

    fn touched(&self, cache: &mut Cache, seen: &mut Option<Seen>) -> Result<Touched> {
        let last: Option<i64> =
            self.conn
                .query_row("SELECT MAX(seq) FROM task_touched", [], |r| r.get(0))?;
        let before = seen.replace(Seen {
            seq: last.unwrap_or(seen.map_or(0, |s| s.seq)),
        });
        let head = self.log_head()?;
        let logged = cache.log_seen.replace(head);
        let Some((before, logged)) = before.zip(logged) else {
            return Ok(Touched::All);
        };
        let own = self.own_touched(before)?;
        let wrote = last.map_or(0, |last| last - before.seq);
        let Touched::Tasks(mut ids) = self.logged_elsewhere(logged, head, wrote)? else {
            return Ok(Touched::All);
        };
        let Touched::Tasks(own) = own else {
            return Ok(Touched::All);
        };
        for id in own {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        if ids.len() > MAX_PATCH {
            return Ok(Touched::All);
        }
        Ok(Touched::Tasks(ids))
    }

    pub fn all_tasks(&self) -> Result<Tasks> {
        let mut cache = self.cache.borrow_mut();
        if !cache.installed {
            install(&self.conn)?;
            cache.installed = true;
        }
        let mut seen = cache.seen;
        let touched = match self.touched(&mut cache, &mut seen) {
            Ok(touched) => touched,
            Err(error) => {
                cache.seen = None;
                return Err(error);
            }
        };
        match touched {
            Touched::All => {
                cache.seen = None;
                cache.derived = None;
                cache.note(None);
                let fresh = self.tasks(Scope::All, &TaskFilter::default())?;
                let tasks = fresh
                    .into_iter()
                    .map(|task| match cache.by_id.get(&task.id) {
                        Some(same) if **same == task => Arc::clone(same),
                        _ => Arc::new(task),
                    })
                    .collect();
                cache.tasks = Arc::new(tasks);
                let by_id = cache
                    .tasks
                    .iter()
                    .map(|task| (task.id.clone(), task.clone()))
                    .collect();
                let before = std::mem::replace(&mut cache.by_id, by_id);
                for (id, task) in before {
                    if !cache.by_id.contains_key(&id) {
                        cache.gone.insert(id, task.title.clone());
                    }
                }
            }
            Touched::Tasks(ids) if ids.is_empty() => {}
            Touched::Tasks(ids) => {
                let mut fresh = Vec::with_capacity(ids.len());
                for id in &ids {
                    match self.task(id) {
                        Ok(task) => fresh.push(task),
                        Err(Error::NotFound(_)) => {}
                        Err(error) => {
                            cache.seen = None;
                            return Err(error);
                        }
                    }
                }
                let cache = &mut *cache;
                let tasks = Arc::make_mut(&mut cache.tasks);
                for id in &ids {
                    let Some(old) = cache.by_id.remove(id) else {
                        continue;
                    };
                    if !fresh.iter().any(|task| task.id == *id) {
                        cache.gone.insert(id.clone(), old.title.clone());
                    }
                    let at = tasks.partition_point(|t| order(t) < order(&old));
                    match tasks.get(at) {
                        Some(found) if found.id == *id => {
                            tasks.remove(at);
                        }
                        _ => tasks.retain(|task| task.id != *id),
                    }
                    if let Some(derived) = &mut cache.derived {
                        derived.remove(&old);
                    }
                }
                for task in fresh {
                    let task = Arc::new(task);
                    if let Some(derived) = &mut cache.derived {
                        derived.add(&task);
                    }
                    cache.by_id.insert(task.id.clone(), task.clone());
                    let at = tasks.partition_point(|t| order(t) < order(&task));
                    tasks.insert(at, task);
                }
                cache.note(Some(ids));
            }
        }
        cache.seen = seen;
        Ok(cache.tasks.clone())
    }

    pub(crate) fn missing_task(&self, id: &str) -> Error {
        let title = self.cache.try_borrow().ok().and_then(|cache| {
            let listed = cache.by_id.get(id).map(|task| task.title.clone());
            listed.or_else(|| cache.gone.get(id).cloned())
        });
        Error::NotFound(match title {
            Some(title) => say!("タスク「{title}」", title),
            None => say!("タスク"; "in").into(),
        })
    }

    pub(crate) fn know<'a>(&self, listed: impl Iterator<Item = (&'a Id, &'a String)>) {
        if let Ok(mut cache) = self.cache.try_borrow_mut() {
            for (id, name) in listed {
                if cache.names.get(id) != Some(name) {
                    cache.names.insert(id.clone(), name.clone());
                }
            }
        }
    }

    pub(crate) fn missing(&self, id: &str, what: &str) -> Error {
        let cache = self.cache.try_borrow().ok();
        let name = cache.and_then(|cache| cache.names.get(id).cloned());
        Error::NotFound(match name {
            Some(name) => say!("{what}「{name}」", what, name),
            None => what.into(),
        })
    }

    pub fn forget_in_memory(&mut self) -> Result<()> {
        {
            let mut cache = self.cache.borrow_mut();
            cache.seen = None;
            cache.log_seen = None;
            cache.tasks = Tasks::default();
            cache.by_id = HashMap::new();
            cache.gone = HashMap::new();
            cache.names = HashMap::new();
            cache.derived = None;
            cache.inner.forget();
            cache.note(None);
        }
        self.forget_undo()?;
        self.conn.execute_batch("PRAGMA shrink_memory")?;
        Ok(())
    }

    pub fn tasks_version(&self) -> u64 {
        self.cache.borrow().version
    }

    pub fn task_changes(&self, since: u64) -> Result<(u64, Changes)> {
        self.all_tasks()?;
        let cache = self.cache.borrow();
        let version = cache.version;
        let oldest = cache.log.front().map_or(version + 1, |(v, _)| *v);
        if since == 0 || since > version || since + 1 < oldest {
            return Ok((version, Changes::All));
        }
        let mut ids: Vec<Id> = Vec::new();
        for (_, changed) in cache.log.iter().filter(|(v, _)| *v > since) {
            match changed {
                None => return Ok((version, Changes::All)),
                Some(changed) => {
                    for id in changed {
                        if !ids.contains(id) {
                            ids.push(id.clone());
                        }
                    }
                }
            }
        }
        Ok((version, Changes::Tasks(ids)))
    }

    pub fn listed_tasks<'a>(&self, scope: impl Into<Scope<'a>>) -> Result<Tasks> {
        let all = self.all_tasks()?;
        let root = match scope.into() {
            Scope::All => return Ok(all),
            Scope::Unfiled => {
                return Ok(Arc::new(
                    all.iter()
                        .filter(|task| task.workspace_id.is_none())
                        .cloned()
                        .collect(),
                ))
            }
            Scope::Workspace(id) => id,
        };
        let mut inside: HashSet<Id> = HashSet::from([root.to_owned()]);
        let mut parents: Vec<(Id, Option<Id>)> = self
            .conn
            .prepare_cached("SELECT id, parent_id FROM workspaces")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        loop {
            let before = parents.len();
            parents.retain(|(id, parent)| {
                let child = parent.as_ref().is_some_and(|p| inside.contains(p));
                if child {
                    inside.insert(id.clone());
                }
                !child
            });
            if parents.len() == before {
                break;
            }
        }
        Ok(Arc::new(
            all.iter()
                .filter(|task| {
                    task.workspace_id
                        .as_ref()
                        .is_some_and(|id| inside.contains(id))
                        || task
                            .linked_workspace_ids
                            .iter()
                            .any(|id| inside.contains(id))
                })
                .cloned()
                .collect(),
        ))
    }

    fn derived<R>(&self, f: impl FnOnce(&mut Derived, &[Arc<Task>]) -> R) -> Result<R> {
        let tasks = self.all_tasks()?;
        let mut cache = self.cache.borrow_mut();
        let derived = cache.derived.get_or_insert_with(|| Derived::of(&tasks));
        Ok(f(derived, &tasks))
    }

    pub fn listed_open_counts(&self) -> Result<HashMap<Id, u32>> {
        self.derived(|derived, _| derived.open.clone())
    }

    pub fn listed_categories<'a>(&self, scope: impl Into<Scope<'a>>) -> Result<Vec<String>> {
        let places: Option<Vec<Option<Id>>> = match scope.into() {
            Scope::All => None,
            Scope::Unfiled => Some(vec![None]),
            Scope::Workspace(id) => Some(
                self.workspace_subtree_ids(&self.workspace_root(id)?)?
                    .into_iter()
                    .map(Some)
                    .collect(),
            ),
        };
        self.derived(|derived, _| {
            let mut names: BTreeSet<&String> = BTreeSet::new();
            match &places {
                None => {
                    for counts in derived.categories.values() {
                        names.extend(counts.keys());
                    }
                }
                Some(places) => {
                    for place in places {
                        if let Some(counts) = derived.categories.get(place) {
                            names.extend(counts.keys());
                        }
                    }
                }
            }
            names.into_iter().cloned().collect()
        })
    }

    pub fn listed_due(&self, until: &str, assignee_id: Option<&str>) -> Result<Vec<Arc<Task>>> {
        self.derived(|derived, tasks| {
            let same = derived
                .due
                .as_ref()
                .is_some_and(|due| due.until == until && due.assignee.as_deref() == assignee_id);
            if !same {
                derived.due = Some(Due::of(tasks, until, assignee_id));
            }
            derived
                .due
                .as_ref()
                .map_or_else(Vec::new, |due| due.tasks.clone())
        })
    }
}

pub(crate) type Shared = RefCell<Cache>;

#[cfg(test)]
mod tests {
    use crate::{Roles, Scope, Status, Store, TaskDraft, TaskFilter};

    fn draft(title: &str) -> TaskDraft {
        TaskDraft::titled(title)
    }

    fn plain(tasks: &[std::sync::Arc<crate::Task>]) -> Vec<crate::Task> {
        tasks.iter().map(|t| (**t).clone()).collect()
    }

    fn same(store: &Store) {
        let all = store.tasks(Scope::All, &TaskFilter::default()).unwrap();
        assert_eq!(plain(&store.all_tasks().unwrap()), all);
        let nested = TaskFilter {
            include_descendants: true,
            ..Default::default()
        };
        assert_eq!(
            plain(&store.listed_tasks(Scope::Unfiled).unwrap()),
            store.tasks(Scope::Unfiled, &nested).unwrap()
        );
        assert_eq!(
            store.listed_open_counts().unwrap(),
            store.open_task_counts().unwrap()
        );
        assert_eq!(
            store.listed_categories(Scope::All).unwrap(),
            store.categories(Scope::All).unwrap()
        );
        assert_eq!(
            store.listed_categories(Scope::Unfiled).unwrap(),
            store.categories(Scope::Unfiled).unwrap()
        );
        for ws in store.workspaces().unwrap() {
            assert_eq!(
                store.listed_categories(ws.id.as_str()).unwrap(),
                store.categories(ws.id.as_str()).unwrap(),
                "{}",
                ws.name
            );
        }
        let people = store.people().unwrap();
        let last = people
            .last()
            .map_or(Some("nobody"), |p| Some(p.id.as_str()));
        assert_eq!(
            plain(&store.listed_due("2099-12-31", last).unwrap()),
            store.due_tasks("2099-12-31", last).unwrap(),
            "時は何とい"
        );
        for who in [None, Some("nobody")]
            .into_iter()
            .chain(people.iter().map(|p| Some(p.id.as_str())))
        {
            for until in ["2026-01-01", "2026-06-15", "2099-12-31"] {
                assert_eq!(
                    plain(&store.listed_due(until, who).unwrap()),
                    store.due_tasks(until, who).unwrap(),
                    "{until} {who:?}"
                );
            }
        }
        for ws in store.workspaces().unwrap() {
            assert_eq!(
                plain(&store.listed_tasks(ws.id.as_str()).unwrap()),
                store.tasks(ws.id.as_str(), &nested).unwrap(),
                "{}",
                ws.name
            );
        }
    }

    #[test]
    fn the_copy_follows_every_kind_of_change() {
        let mut s = Store::open_in_memory().unwrap();
        same(&s);
        let a = s.create_workspace(None, "a").unwrap();
        let b = s.create_workspace(Some(&a.id), "b").unwrap();
        let c = s.create_workspace(None, "c").unwrap();
        let me = s.create_person("me", true).unwrap();
        let you = s.create_person("you", false).unwrap();
        let t1 = s.create_task(Some(&a.id), &draft("1")).unwrap();
        same(&s);
        let t2 = s.create_task(Some(&b.id), &draft("2")).unwrap();
        let t3 = s.create_task(None, &draft("3")).unwrap();
        let t4 = s.create_task(Some(&c.id), &draft("4")).unwrap();
        same(&s);
        for (i, due) in ["2026-06-15", "2026-06-15 09:30", "2026-01-01", "2027-01-01"]
            .into_iter()
            .enumerate()
        {
            let dated = TaskDraft {
                due: Some(due.into()),
                priority: (i % 3) as u8,
                assignee_ids: if i % 2 == 0 {
                    vec![me.id.clone()]
                } else {
                    vec![]
                },
                ..draft(due)
            };
            s.create_task(Some(&c.id), &dated).unwrap();
        }
        same(&s);
        let mut order: Vec<String> = s
            .tasks(c.id.as_str(), &TaskFilter::default())
            .unwrap()
            .into_iter()
            .map(|t| t.id)
            .collect();
        order.reverse();
        s.set_task_order(&order).unwrap();
        same(&s);

        s.set_task_status(&t1.id, Status::InProcess).unwrap();
        same(&s);
        let mut d = TaskDraft::from(&s.task(&t2.id).unwrap());
        d.title = "二".into();
        d.assignee_ids = vec![me.id.clone(), you.id.clone()];
        d.categories = vec!["x".into(), "y".into()];
        d.urls = vec!["https://ij8nrifm.example/1".into()];
        s.update_task(&t2.id, &d).unwrap();
        same(&s);
        s.set_assignee_roles(&t2.id, &you.id, Roles::parse("A"))
            .unwrap();
        same(&s);
        d.categories = vec!["y".into()];
        d.urls.clear();
        d.assignee_ids = vec![you.id.clone()];
        s.update_task(&t2.id, &d).unwrap();
        same(&s);

        s.move_task(&t3.id, Some(&a.id)).unwrap();
        same(&s);
        s.link_task(&t4.id, &b.id).unwrap();
        same(&s);
        s.unlink_task(&t4.id, &b.id).unwrap();
        same(&s);

        s.undo_mark().unwrap();
        s.delete_task(&t1.id).unwrap();
        same(&s);
        s.undo().unwrap();
        same(&s);
        s.redo().unwrap();
        same(&s);

        s.delete_person(&you.id).unwrap();
        same(&s);
        s.delete_workspace(&a.id).unwrap();
        same(&s);
    }

    #[test]
    fn the_copy_follows_comments() {
        let mut s = Store::open_in_memory().unwrap();
        let me = s.create_person("me", true).unwrap();
        let t1 = s.create_task(None, &draft("1")).unwrap();
        let t2 = s.create_task(None, &draft("2")).unwrap();
        same(&s);
        let summary = |s: &Store, id: &str| {
            let all = s.all_tasks().unwrap();
            let task = all.iter().find(|t| t.id == id).unwrap();
            assert_eq!(task.comments, s.task(id).unwrap().comments);
            (
                task.comments.count,
                task.comments.last.as_ref().map(|c| c.body.clone()),
            )
        };
        assert_eq!(summary(&s, &t1.id), (0, None));

        let first = s.add_comment(&t1.id, Some(&me.id), "どこで").unwrap();
        same(&s);
        assert_eq!(summary(&s, &t1.id), (1, Some("どこで".into())));
        let last = s
            .all_tasks()
            .unwrap()
            .iter()
            .find(|t| t.id == t1.id)
            .unwrap()
            .comments
            .last
            .clone()
            .unwrap();
        assert_eq!(last.author_id.as_deref(), Some(me.id.as_str()));
        assert_eq!(last.created_at, first.created_at);
        assert_eq!(last.id, first.id);
        let second = s.add_comment(&t1.id, None, "のは\n2 行目").unwrap();
        same(&s);
        let newest = if second.created_at == first.created_at && second.id < first.id {
            "どこで"
        } else {
            "のは\n2 行目"
        };
        assert_eq!(summary(&s, &t1.id), (2, Some(newest.into())));
        assert_eq!(summary(&s, &t2.id), (0, None));

        s.update_comment(&second.id, "時は何").unwrap();
        same(&s);
        s.set_comment_pinned(&first.id, true).unwrap();
        same(&s);
        s.delete_comment(&second.id).unwrap();
        same(&s);
        assert_eq!(summary(&s, &t1.id), (1, Some("どこで".into())));
        s.delete_comment(&first.id).unwrap();
        same(&s);
        assert_eq!(summary(&s, &t1.id), (0, None));

        s.add_comment(&t2.id, None, "のを見").unwrap();
        same(&s);
        s.delete_task(&t2.id).unwrap();
        same(&s);
    }

    #[test]
    fn forgetting_what_is_held_in_memory_keeps_the_data_and_reads_it_again() {
        let mut s = Store::open_in_memory().unwrap();
        let t1 = s.create_task(None, &draft("q7xk2mvp")).unwrap();
        s.add_comment(&t1.id, None, "吾輩は猫である").unwrap();
        s.undo_mark().unwrap();
        let tasks = plain(&s.all_tasks().unwrap());
        let texts = s.inner_texts().unwrap();
        let version = s.tasks_version();
        assert!(s.can_undo());

        s.forget_in_memory().unwrap();
        assert!(s.cache.borrow().tasks.is_empty());
        assert!(s.cache.borrow().by_id.is_empty());
        assert!(!s.can_undo());
        assert_eq!(s.undo_bytes().unwrap(), 0);
        assert!(s.tasks_version() > version);

        assert_eq!(plain(&s.all_tasks().unwrap()), tasks);
        assert_eq!(s.inner_texts().unwrap(), texts);
        same(&s);
        s.create_task(None, &draft("w3n8bq")).unwrap();
        s.undo_mark().unwrap();
        assert!(s.undo().unwrap());
        assert_eq!(plain(&s.all_tasks().unwrap()), tasks);
    }

    #[test]
    fn changes_are_told_to_each_reader_from_where_it_left_off() {
        use super::Changes;
        let mut s = Store::open_in_memory().unwrap();
        let (a0, first) = s.task_changes(0).unwrap();
        assert_eq!(first, Changes::All);
        assert_eq!(s.task_changes(a0).unwrap(), (a0, Changes::Tasks(vec![])));
        let t1 = s.create_task(None, &draft("1")).unwrap();
        let (a1, changed) = s.task_changes(a0).unwrap();
        assert_eq!(changed, Changes::Tasks(vec![t1.id.clone()]));
        let t2 = s.create_task(None, &draft("2")).unwrap();
        s.all_tasks().unwrap();
        s.delete_task(&t1.id).unwrap();
        let (a2, changed) = s.task_changes(a1).unwrap();
        assert_eq!(changed, Changes::Tasks(vec![t2.id.clone(), t1.id.clone()]));
        let (_, late) = s.task_changes(a0).unwrap();
        assert_eq!(late, Changes::Tasks(vec![t1.id.clone(), t2.id.clone()]));
        for i in 0..super::LOG + 1 {
            s.set_task_status(
                &t2.id,
                if i % 2 == 0 {
                    Status::Completed
                } else {
                    Status::NeedsAction
                },
            )
            .unwrap();
            s.all_tasks().unwrap();
        }
        assert_eq!(s.task_changes(a2).unwrap().1, Changes::All);
        let (now, _) = s.task_changes(0).unwrap();
        for i in 0..super::MAX_PATCH + 1 {
            s.create_task(None, &draft(&i.to_string())).unwrap();
        }
        assert_eq!(s.task_changes(now).unwrap().1, Changes::All);
    }

    #[test]
    fn many_changes_at_once_are_read_again_as_a_whole() {
        let mut s = Store::open_in_memory().unwrap();
        same(&s);
        for i in 0..super::MAX_PATCH * 2 {
            s.create_task(None, &draft(&i.to_string())).unwrap();
        }
        same(&s);
        for _ in 0..3 {
            for task in s.all_tasks().unwrap().iter().take(super::MAX_PATCH) {
                s.set_task_status(&task.id, Status::Completed).unwrap();
            }
            same(&s);
        }
        let rows: i64 = s
            .conn
            .query_row("SELECT COUNT(*) FROM task_touched", [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, 0);
    }

    #[test]
    fn changes_from_another_connection_are_seen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        let s = Store::open(&path).unwrap();
        same(&s);
        let mut other = Store::open(&path).unwrap();
        let task = other.create_task(None, &draft("浮いた")).unwrap();
        same(&s);
        other.set_task_status(&task.id, Status::Completed).unwrap();
        same(&s);
        other.delete_task(&task.id).unwrap();
        same(&s);
        assert!(s.all_tasks().unwrap().is_empty());
    }

    #[test]
    fn a_change_from_another_connection_patches_only_that_task() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        let mut writer = Store::open(&path).unwrap();
        let kept = writer.create_task(None, &draft("吾輩は猫である")).unwrap();
        let moved = writer.create_task(None, &draft("名前はまだ無い")).unwrap();
        let mut reader = Store::open(&path).unwrap();
        let before = reader.all_tasks().unwrap();
        writer.set_setting("q7xk2mvp", Some("z4nw8rtc")).unwrap();
        reader.set_task_status(&kept.id, Status::InProcess).unwrap();
        writer
            .set_task_status(&moved.id, Status::Completed)
            .unwrap();
        same(&reader);
        same(&writer);
        let after = reader.all_tasks().unwrap();
        let find = |tasks: &crate::Tasks, id: &str| {
            tasks.iter().find(|task| task.id == id).cloned().unwrap()
        };
        assert_eq!(find(&after, &moved.id).status, Status::Completed);
        assert_eq!(find(&after, &kept.id).status, Status::InProcess);
        assert_eq!(find(&before, &kept.id).status, Status::NeedsAction);
        let (_, changes) = reader.task_changes(1).unwrap();
        let super::Changes::Tasks(mut ids) = changes else {
            panic!("{changes:?}");
        };
        ids.sort();
        let mut both = vec![kept.id, moved.id];
        both.sort();
        assert_eq!(ids, both);
    }

    #[test]
    fn a_setting_changed_by_another_connection_keeps_the_tasks_as_they_are() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        let mut writer = Store::open(&path).unwrap();
        writer.create_task(None, &draft("吾輩は猫である")).unwrap();
        let reader = Store::open(&path).unwrap();
        let before = reader.all_tasks().unwrap();
        let version = reader.tasks_version();
        writer.set_setting("q7xk2mvp", Some("z4nw8rtc")).unwrap();
        let after = reader.all_tasks().unwrap();
        assert!(std::sync::Arc::ptr_eq(&before, &after));
        assert_eq!(reader.tasks_version(), version);
    }

    #[test]
    fn more_changes_from_another_connection_than_the_log_holds_are_read_again_as_a_whole() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        let mut writer = Store::open(&path).unwrap();
        let reader = Store::open(&path).unwrap();
        same(&reader);
        for round in 0..3 {
            for i in 0..super::LOG_SLOTS * 2 {
                writer
                    .create_task(None, &draft(&format!("{round} {i}")))
                    .unwrap();
            }
            same(&reader);
        }
        let task = writer.all_tasks().unwrap()[0].id.clone();
        writer.set_task_status(&task, Status::Completed).unwrap();
        same(&reader);
        same(&writer);
    }
}
