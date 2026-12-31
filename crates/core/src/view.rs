use malakt_words::{mark, say};
use std::borrow::{Borrow, Cow};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::model::*;
use crate::search::{self, Needle};

mod kept;
mod listing;
pub use kept::{KeptFilters, WINDOWS_SETTING};
pub use listing::{empty_text, person_name, Listing, Source};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Open,
    Closed,
    Others,
}

impl Tab {
    pub fn key(self) -> &'static str {
        match self {
            Tab::Open => "open",
            Tab::Closed => "closed",
            Tab::Others => "others",
        }
    }
}

pub fn is_others(task: &Task, self_id: Option<&str>) -> bool {
    task.status.is_open()
        && !task.assignee_ids.is_empty()
        && self_id
            .is_some_and(|me| !task.assignee_ids.iter().any(|a| a == me) || task.is_done_by(me))
}

pub fn tab_of(task: &Task, self_id: Option<&str>) -> Tab {
    if !task.status.is_open() {
        Tab::Closed
    } else if is_others(task, self_id) {
        Tab::Others
    } else {
        Tab::Open
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sort {
    #[default]
    Due,
    Priority,
    Updated,
    Created,
    Title,
    Status,
    Assignee,
    Estimate,
    Elapsed,
    Manual,
    Comments,
    LastComment,
}

impl Sort {
    pub const ALL: [Sort; 12] = [
        Sort::Due,
        Sort::Priority,
        Sort::Updated,
        Sort::Created,
        Sort::Title,
        Sort::Status,
        Sort::Assignee,
        Sort::Estimate,
        Sort::Elapsed,
        Sort::LastComment,
        Sort::Comments,
        Sort::Manual,
    ];

    pub fn starts_from_the_largest(self) -> bool {
        matches!(
            self,
            Sort::Updated | Sort::Created | Sort::LastComment | Sort::Comments
        )
    }

    pub fn label(self) -> &'static str {
        match self {
            Sort::Due => say!("期限が近い順"),
            Sort::Priority => say!("優先度が高い順"),
            Sort::Updated => say!("更新が新しい順"),
            Sort::Created => say!("作成が新しい順"),
            Sort::Title => say!("タイトル順"),
            Sort::Status => say!("状態順"),
            Sort::Assignee => say!("担当順"),
            Sort::Estimate => say!("予想工数が短い順"),
            Sort::Elapsed => say!("所要時間が短い順"),
            Sort::Manual => say!("手動の順"),
            Sort::Comments => say!("コメントが多い順"),
            Sort::LastComment => say!("コメントが新しい順"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Priority {
    None,
    High,
    Mid,
    Low,
}

impl Priority {
    pub const ALL: [Priority; 4] = [Priority::None, Priority::High, Priority::Mid, Priority::Low];

    pub fn of(value: u8) -> Self {
        match value {
            1..=4 => Priority::High,
            5 => Priority::Mid,
            6..=9 => Priority::Low,
            _ => Priority::None,
        }
    }

    pub fn value(self) -> u8 {
        match self {
            Priority::None => 0,
            Priority::High => 1,
            Priority::Mid => 5,
            Priority::Low => 9,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Priority::None => say!("なし"),
            Priority::High => say!("高"),
            Priority::Mid => say!("中"),
            Priority::Low => say!("低"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum AssigneeFilter {
    #[default]
    All,
    Me,
    Unassigned,
    Person(Id),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum WorkspaceFilter {
    #[default]
    All,
    Unfiled,
    Only(Id),
}

impl WorkspaceFilter {
    pub fn parse(text: &str) -> Self {
        match text {
            "" => Self::All,
            "none" => Self::Unfiled,
            id => Self::Only(id.to_owned()),
        }
    }

    pub fn as_str(&self) -> &str {
        match self {
            Self::All => "",
            Self::Unfiled => "none",
            Self::Only(id) => id,
        }
    }

    pub fn within(&self, workspaces: &[Workspace]) -> HashSet<Id> {
        let Self::Only(root) = self else {
            return HashSet::new();
        };
        let mut children: HashMap<&str, Vec<&Id>> = HashMap::new();
        for w in workspaces {
            if let Some(parent) = w.parent_id.as_deref() {
                children.entry(parent).or_default().push(&w.id);
            }
        }
        let mut found = HashSet::from([root.clone()]);
        let mut next = vec![root.as_str()];
        while let Some(id) = next.pop() {
            for &child in children.get(id).into_iter().flatten() {
                if found.insert(child.clone()) {
                    next.push(child);
                }
            }
        }
        found
    }
}

pub fn workspace_choices(workspaces: &[Workspace]) -> Vec<(WorkspaceFilter, String)> {
    let mut sorted: Vec<&Workspace> = workspaces.iter().collect();
    sorted.sort_by_key(|w| (w.position, w.id.as_str()));
    let listed = |id: &str| workspaces.iter().any(|w| w.id == id);
    let mut stack: Vec<&Workspace> = sorted
        .iter()
        .rev()
        .copied()
        .filter(|w| !w.parent_id.as_deref().is_some_and(listed))
        .collect();
    let paths = workspace_paths(workspaces);
    let mut out = vec![(WorkspaceFilter::Unfiled, say!("未所属").to_owned())];
    let mut seen = HashSet::new();
    while let Some(w) = stack.pop() {
        if !seen.insert(w.id.as_str()) {
            continue;
        }
        let path = paths.get(w.id.as_str()).cloned().unwrap_or_default();
        out.push((WorkspaceFilter::Only(w.id.clone()), path));
        let below = sorted.iter().rev().copied();
        stack.extend(below.filter(|c| c.parent_id.as_ref() == Some(&w.id)));
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TimeFilter {
    Estimated,
    NotEstimated,
    Over,
}

impl TimeFilter {
    pub const ALL: [TimeFilter; 3] = [
        TimeFilter::Estimated,
        TimeFilter::NotEstimated,
        TimeFilter::Over,
    ];

    pub fn label(self) -> &'static str {
        match self {
            TimeFilter::Estimated => say!("予想工数あり"),
            TimeFilter::NotEstimated => say!("予想工数なし"),
            TimeFilter::Over => say!("予想工数を超えた"),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Timing<'a> {
    pub workspaces: &'a [Workspace],
    pub standard: crate::timing::Basis,
    pub now: i64,
}

impl Timing<'_> {
    pub fn span(&self, task: &Task, self_id: Option<&str>) -> Option<crate::timing::Span> {
        let basis = crate::timing::basis_of(task, self.workspaces, self.standard);
        crate::timing::span(task, basis, self_id, self.now)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ListQuery {
    pub tab: Tab,
    pub q: String,
    pub status: Option<Status>,
    pub assignee: AssigneeFilter,
    pub my_role: Option<Role>,
    pub priority: Option<Priority>,
    pub category: Option<String>,
    pub time: Option<TimeFilter>,
    pub workspace: WorkspaceFilter,
    pub sort: Sort,
    pub descending: bool,
}

impl ListQuery {
    pub fn active_count(&self) -> usize {
        usize::from(!self.q.trim().is_empty())
            + usize::from(self.status.is_some())
            + usize::from(self.assignee != AssigneeFilter::All)
            + usize::from(self.my_role.is_some())
            + usize::from(self.priority.is_some())
            + usize::from(self.category.is_some())
            + usize::from(self.time.is_some())
            + usize::from(self.workspace != WorkspaceFilter::All)
    }

    pub fn in_place(&self, every_workspace: bool) -> Cow<'_, ListQuery> {
        if every_workspace || self.workspace == WorkspaceFilter::All {
            return Cow::Borrowed(self);
        }
        Cow::Owned(ListQuery {
            workspace: WorkspaceFilter::All,
            ..self.clone()
        })
    }

    pub fn forget_missing(&mut self, workspaces: &[Workspace]) {
        if let WorkspaceFilter::Only(id) = &self.workspace {
            if !workspaces.iter().any(|w| &w.id == id) {
                self.workspace = WorkspaceFilter::All;
            }
        }
    }

    pub fn clear_filters(&mut self) {
        *self = ListQuery {
            tab: self.tab,
            sort: self.sort,
            descending: self.descending,
            ..Default::default()
        };
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Counts {
    pub open: usize,
    pub closed: usize,
    pub others: usize,
}

impl Counts {
    pub fn of(self, tab: Tab) -> usize {
        match tab {
            Tab::Open => self.open,
            Tab::Closed => self.closed,
            Tab::Others => self.others,
        }
    }
}

pub fn counts<T: Borrow<Task>>(tasks: &[T], self_id: Option<&str>) -> Counts {
    let tasks: Vec<&Task> = tasks.iter().map(Borrow::borrow).collect();
    let mut out = Counts::default();
    for t in tasks {
        match tab_of(t, self_id) {
            Tab::Open => out.open += 1,
            Tab::Closed => out.closed += 1,
            Tab::Others => out.others += 1,
        }
    }
    out
}

pub fn apply<T: Borrow<Task>>(tasks: &[T], query: &ListQuery, self_id: Option<&str>) -> Vec<usize> {
    apply_named(tasks, query, self_id, &|id| id.to_owned())
}

pub fn apply_named<T: Borrow<Task>>(
    tasks: &[T],
    query: &ListQuery,
    self_id: Option<&str>,
    name: &dyn Fn(&str) -> String,
) -> Vec<usize> {
    let timing = Timing {
        workspaces: &[],
        standard: crate::timing::Basis::default(),
        now: crate::model::now_ms(),
    };
    apply_timed(tasks, query, self_id, name, &timing, None)
}

pub fn apply_timed<T: Borrow<Task>>(
    tasks: &[T],
    query: &ListQuery,
    self_id: Option<&str>,
    name: &dyn Fn(&str) -> String,
    timing: &Timing<'_>,
    texts: Option<&[Arc<str>]>,
) -> Vec<usize> {
    let mut sieve = Sieve::new(tasks, query, self_id, name, timing, texts);
    if sieve.needs_span() {
        sieve.spans = (0..sieve.tasks.len())
            .map(|i| (i, sieve.measure(i)))
            .collect();
    }
    let mut hits: Vec<usize> = (0..sieve.tasks.len())
        .filter(|&i| sieve.matches(i))
        .collect();
    if query.sort == Sort::Assignee {
        sieve.people = hits.iter().map(|&i| (i, sieve.read_names(i))).collect();
    }
    hits.sort_by(|&a, &b| sieve.order(a, b));
    hits
}

#[allow(clippy::too_many_arguments)]
pub fn patch_timed<T: Borrow<Task>>(
    tasks: &[T],
    query: &ListQuery,
    self_id: Option<&str>,
    name: &dyn Fn(&str) -> String,
    timing: &Timing<'_>,
    texts: Option<&[Arc<str>]>,
    hits: &mut Vec<usize>,
    changed: &[usize],
) -> bool {
    let sieve = Sieve::new(tasks, query, self_id, name, timing, texts);
    if sieve.needs_span() {
        return false;
    }
    hits.retain(|i| !changed.contains(i));
    for (n, &i) in changed.iter().enumerate() {
        if !changed[..n].contains(&i) && sieve.matches(i) {
            let at = hits.partition_point(|&h| sieve.order(h, i) == std::cmp::Ordering::Less);
            hits.insert(at, i);
        }
    }
    true
}

struct Sieve<'a> {
    tasks: Vec<&'a Task>,
    query: &'a ListQuery,
    self_id: Option<&'a str>,
    name: &'a dyn Fn(&str) -> String,
    timing: &'a Timing<'a>,
    needle: Needle,
    texts: Option<&'a [Arc<str>]>,
    spans: HashMap<usize, Option<i64>>,
    within: HashSet<Id>,
    people: HashMap<usize, Vec<String>>,
}

impl<'a> Sieve<'a> {
    fn new<T: Borrow<Task>>(
        tasks: &'a [T],
        query: &'a ListQuery,
        self_id: Option<&'a str>,
        name: &'a dyn Fn(&str) -> String,
        timing: &'a Timing<'a>,
        texts: Option<&'a [Arc<str>]>,
    ) -> Self {
        Sieve {
            tasks: tasks.iter().map(Borrow::borrow).collect(),
            query,
            self_id,
            name,
            timing,
            needle: Needle::new(&query.q),
            texts: texts.filter(|t| t.len() == tasks.len()),
            spans: HashMap::new(),
            within: query.workspace.within(timing.workspaces),
            people: HashMap::new(),
        }
    }

    fn needs_span(&self) -> bool {
        self.query.time == Some(TimeFilter::Over) || self.query.sort == Sort::Elapsed
    }

    fn measure(&self, i: usize) -> Option<i64> {
        self.timing
            .span(self.tasks[i], self.self_id)
            .map(|s| s.ms())
    }

    fn span(&self, i: usize) -> Option<i64> {
        match self.spans.get(&i) {
            Some(span) => *span,
            None => self.measure(i),
        }
    }

    fn read_names(&self, i: usize) -> Vec<String> {
        self.tasks[i]
            .assignee_ids
            .iter()
            .map(|id| (self.name)(id).to_lowercase())
            .collect()
    }

    fn names(&self, i: usize) -> std::borrow::Cow<'_, [String]> {
        match self.people.get(&i) {
            Some(names) => names.as_slice().into(),
            None => self.read_names(i).into(),
        }
    }

    fn matches(&self, i: usize) -> bool {
        let (t, query, self_id) = (self.tasks[i], self.query, self.self_id);
        let tab_ok = match query.status {
            Some(s) => t.status == s,
            None => tab_of(t, self_id) == query.tab,
        };
        tab_ok
            && match &query.assignee {
                AssigneeFilter::All => true,
                AssigneeFilter::Me => {
                    self_id.is_some_and(|me| t.assignee_ids.iter().any(|a| a == me))
                }
                AssigneeFilter::Unassigned => t.assignee_ids.is_empty(),
                AssigneeFilter::Person(id) => t.assignee_ids.contains(id),
            }
            && query.my_role.is_none_or(|role| {
                self_id
                    .and_then(|me| t.roles_of(me))
                    .is_some_and(|roles| roles.contains(role))
            })
            && query.priority.is_none_or(|p| Priority::of(t.priority) == p)
            && query
                .category
                .as_ref()
                .is_none_or(|c| t.categories.contains(c))
            && match &query.workspace {
                WorkspaceFilter::All => true,
                WorkspaceFilter::Unfiled => t.workspace_id.is_none(),
                WorkspaceFilter::Only(_) => t.places().any(|id| self.within.contains(id)),
            }
            && query.time.is_none_or(|f| match f {
                TimeFilter::Estimated => t.estimate.is_some(),
                TimeFilter::NotEstimated => t.estimate.is_none(),
                TimeFilter::Over => match (t.estimate, self.span(i)) {
                    (Some(est), Some(ms)) => ms > est.total_ms(),
                    _ => false,
                },
            })
            && (self.needle.is_empty()
                || match self.texts {
                    Some(texts) => self.needle.matches(&texts[i]),
                    None => self.needle.matches(&search::text(t, self.name, None)),
                })
    }

    fn order(&self, ia: usize, ib: usize) -> std::cmp::Ordering {
        let (a, b) = (self.tasks[ia], self.tasks[ib]);
        let prio = |t: &Task| if t.priority == 0 { u8::MAX } else { t.priority };
        fn due(t: &Task) -> (bool, Option<&str>) {
            let when = due_key(t);
            (when.is_none(), when)
        }
        let order = match self.query.sort {
            Sort::Due => due(a).cmp(&due(b)).then(prio(a).cmp(&prio(b))),
            Sort::Priority => prio(a).cmp(&prio(b)).then(due(a).cmp(&due(b))),
            Sort::Updated => b.updated_at.cmp(&a.updated_at),
            Sort::Created => b.created_at.cmp(&a.created_at),
            Sort::Title => a.title.to_lowercase().cmp(&b.title.to_lowercase()),
            Sort::Status => (a.status as u8).cmp(&(b.status as u8)),
            Sort::Assignee => {
                let (na, nb) = (self.names(ia), self.names(ib));
                (na.is_empty(), &na)
                    .cmp(&(nb.is_empty(), &nb))
                    .then(due(a).cmp(&due(b)))
            }
            Sort::Estimate => {
                let key = |t: &Task| {
                    let m = t.estimate.map(|e| e.total_minutes());
                    (m.is_none(), m)
                };
                key(a).cmp(&key(b)).then(due(a).cmp(&due(b)))
            }
            Sort::Elapsed => {
                let key = |i: usize| {
                    let ms = self.span(i);
                    (ms.is_none(), ms)
                };
                key(ia).cmp(&key(ib)).then(due(a).cmp(&due(b)))
            }
            Sort::Manual => a.position.cmp(&b.position),
            Sort::Comments => b
                .comments
                .count
                .cmp(&a.comments.count)
                .then(due(a).cmp(&due(b))),
            Sort::LastComment => {
                let key = |t: &Task| {
                    let at = t.comments.last.as_ref().map(|c| c.created_at);
                    (at.is_none() != self.query.descending, std::cmp::Reverse(at))
                };
                key(a).cmp(&key(b)).then(due(a).cmp(&due(b)))
            }
        };
        if self.query.descending {
            order.reverse()
        } else {
            order
        }
        .then_with(|| a.id.cmp(&b.id))
    }
}

pub fn due_key(task: &Task) -> Option<&str> {
    task.due.as_deref().or(task.start.as_deref())
}

pub fn workspace_path(workspaces: &[Workspace], id: &str) -> Vec<usize> {
    let mut path = Vec::new();
    let mut current = workspaces.iter().position(|w| w.id == id);
    while let Some(at) = current {
        if path.contains(&at) {
            break;
        }
        path.push(at);
        current = workspaces[at]
            .parent_id
            .as_deref()
            .and_then(|p| workspaces.iter().position(|w| w.id == p));
    }
    path.reverse();
    path
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Crumb {
    At(usize),
    More(Vec<usize>),
}

pub fn crumbs(len: usize, max: usize) -> Vec<Crumb> {
    let max = max.max(3);
    if len <= max {
        return (0..len).map(Crumb::At).collect();
    }
    let tail = max - 2;
    let mut out = vec![Crumb::At(0), Crumb::More((1..len - tail).collect())];
    out.extend((len - tail..len).map(Crumb::At));
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListRow {
    Task {
        index: usize,
        depth: usize,
    },
    Folder {
        workspace: usize,
        depth: usize,
        count: usize,
        open: bool,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outline {
    pub visible: Vec<usize>,
    pub homes: Vec<Option<usize>>,
    pub rows: Vec<ListRow>,
}

impl Outline {
    pub fn flat(hits: Vec<usize>) -> Self {
        Outline {
            rows: (0..hits.len())
                .map(|index| ListRow::Task { index, depth: 0 })
                .collect(),
            homes: vec![None; hits.len()],
            visible: hits,
        }
    }

    pub fn row_of(&self, index: usize) -> Option<usize> {
        self.rows
            .iter()
            .position(|row| matches!(row, ListRow::Task { index: i, .. } if *i == index))
    }
}

pub fn outline<T: Borrow<Task>>(
    tasks: &[T],
    hits: &[usize],
    workspaces: &[Workspace],
    root: &str,
    open: &HashSet<Id>,
    hide_empty: bool,
) -> Outline {
    let tasks: Vec<&Task> = tasks.iter().map(Borrow::borrow).collect();
    let Some(root) = workspaces.iter().position(|w| w.id == root) else {
        return Outline::flat(hits.to_vec());
    };
    let mut children: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, w) in workspaces.iter().enumerate() {
        if let Some(parent) = w.parent_id.as_deref() {
            children.entry(parent).or_default().push(i);
        }
    }
    for list in children.values_mut() {
        list.sort_by_key(|&i| (workspaces[i].position, workspaces[i].id.as_str()));
    }
    let kids = |i: usize| -> &[usize] {
        children
            .get(workspaces[i].id.as_str())
            .map_or(&[], Vec::as_slice)
    };
    let mut order: Vec<(usize, usize, usize)> = Vec::new();
    let mut rank: HashMap<&str, usize> = HashMap::new();
    let mut stack = vec![(root, 0, 0)];
    while let Some((i, depth, up)) = stack.pop() {
        if rank.contains_key(workspaces[i].id.as_str()) {
            continue;
        }
        let at = order.len();
        rank.insert(workspaces[i].id.as_str(), at);
        order.push((i, depth, up));
        stack.extend(kids(i).iter().rev().map(|&k| (k, depth + 1, at)));
    }
    let mut own: Vec<Vec<usize>> = vec![Vec::new(); order.len()];
    for &hit in hits {
        let at = tasks[hit]
            .places()
            .filter_map(|id| rank.get(id.as_str()).copied())
            .min()
            .unwrap_or(0);
        own[at].push(hit);
    }
    let mut total: Vec<usize> = own.iter().map(Vec::len).collect();
    let mut below: Vec<Vec<usize>> = vec![Vec::new(); order.len()];
    for at in (1..order.len()).rev() {
        let up = order[at].2;
        total[up] += total[at];
        below[up].push(at);
    }
    enum Step {
        Folder(usize),
        Tasks(usize),
    }
    let mut out = Outline::default();
    let mut steps = vec![Step::Tasks(0)];
    steps.extend(below[0].iter().map(|&at| Step::Folder(at)));
    while let Some(step) = steps.pop() {
        match step {
            Step::Folder(at) => {
                let (workspace, depth, _) = order[at];
                let count = total[at];
                if hide_empty && count == 0 {
                    continue;
                }
                let is_open = open.contains(&workspaces[workspace].id);
                out.rows.push(ListRow::Folder {
                    workspace,
                    depth: depth - 1,
                    count,
                    open: is_open,
                });
                if is_open {
                    steps.push(Step::Tasks(at));
                    steps.extend(below[at].iter().map(|&at| Step::Folder(at)));
                }
            }
            Step::Tasks(at) => {
                let (workspace, depth, _) = order[at];
                for &hit in &own[at] {
                    out.rows.push(ListRow::Task {
                        index: out.visible.len(),
                        depth,
                    });
                    out.visible.push(hit);
                    out.homes.push(Some(workspace));
                }
            }
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DueState {
    Overdue,
    Today,
    Soon,
    Later,
}

pub const DUE_SOON_DAYS: i64 = 3;
pub const HOME_DUE_DAYS: i64 = 30;

pub fn due_state(due: &str, now: &str) -> DueState {
    let (day, today) = (crate::date_of(due), crate::date_of(now));
    if day < today {
        DueState::Overdue
    } else if day == today {
        match (crate::time_of(due), crate::time_of(now)) {
            (Some(at), Some(clock)) if at < clock => DueState::Overdue,
            _ => DueState::Today,
        }
    } else if day <= add_days(today, DUE_SOON_DAYS).as_str() {
        DueState::Soon
    } else {
        DueState::Later
    }
}

pub fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

pub fn add_days(date: &str, days: i64) -> String {
    match chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d") {
        Ok(d) => (d + chrono::Duration::days(days))
            .format("%Y-%m-%d")
            .to_string(),
        Err(_) => date.to_owned(),
    }
}

pub fn with_time_of(date: &str, from: Option<&str>) -> String {
    match from.and_then(crate::time_of) {
        Some(time) => format!("{date} {time}"),
        None => date.to_owned(),
    }
}

pub fn now() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M").to_string()
}

pub fn now_for_ai() -> String {
    spoken_time(&chrono::Local::now().fixed_offset())
}

pub fn spoken_time(at: &chrono::DateTime<chrono::FixedOffset>) -> String {
    use chrono::Datelike;
    const WEEKDAYS: [&str; 7] = ["月", "火", "水", "木", "金", "土", "日"];
    let weekday = WEEKDAYS[at.weekday().num_days_from_monday() as usize];
    format!(
        "{} {weekday}曜日 {} UTC{}",
        at.format("%Y-%m-%d"),
        at.format("%H:%M"),
        at.format("%:z")
    )
}

pub fn format_date(when: &str, today: &str) -> String {
    let date = crate::date_of(when);
    let part = |r: std::ops::Range<usize>| date.get(r).and_then(|v| v.parse::<u32>().ok());
    let day = match (part(0..4), part(5..7), part(8..10)) {
        (Some(_), Some(m), Some(d)) if date.get(0..4) == today.get(0..4) => format!("{m}/{d}"),
        (Some(y), Some(m), Some(d)) => format!("{y}/{m}/{d}"),
        _ => return when.to_owned(),
    };
    match crate::time_of(when) {
        Some(time) => format!("{day} {time}"),
        None => day,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DueFormat {
    #[default]
    Date,
    Relative,
}

impl DueFormat {
    pub const ALL: [DueFormat; 2] = [DueFormat::Date, DueFormat::Relative];

    pub fn label(self) -> &'static str {
        match self {
            DueFormat::Date => say!("日付"),
            DueFormat::Relative => say!("相対"),
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            DueFormat::Date => "date",
            DueFormat::Relative => "relative",
        }
    }

    pub fn from_key(key: Option<&str>) -> DueFormat {
        match key {
            Some("relative") => DueFormat::Relative,
            _ => DueFormat::Date,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ChatTime {
    #[default]
    Relative,
    Absolute,
}

impl ChatTime {
    pub const ALL: [ChatTime; 2] = [ChatTime::Relative, ChatTime::Absolute];

    pub fn label(self) -> &'static str {
        match self {
            ChatTime::Relative => say!("相対"),
            ChatTime::Absolute => say!("絶対"),
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            ChatTime::Relative => "relative",
            ChatTime::Absolute => "absolute",
        }
    }

    pub fn from_key(key: Option<&str>) -> ChatTime {
        match key {
            Some("absolute") => ChatTime::Absolute,
            _ => ChatTime::Relative,
        }
    }

    pub fn show(self, at_ms: i64, now_ms: i64) -> String {
        match self {
            ChatTime::Relative => format_relative(at_ms, now_ms),
            ChatTime::Absolute => format_chat_time(at_ms, now_ms),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DueTone {
    Normal,
    Muted,
    Near,
    Late,
}

pub fn due_look(task: &Task, now: &str, format: DueFormat) -> (String, DueTone) {
    let today = crate::date_of(now);
    let Some(due) = &task.due else {
        return match &task.start {
            Some(start) => (
                format_start_only(start, today, format),
                if task.status.is_open() {
                    DueTone::Normal
                } else {
                    DueTone::Muted
                },
            ),
            None => ("—".into(), DueTone::Muted),
        };
    };
    let relative = format == DueFormat::Relative;
    let text = format_due(task.start.as_deref(), due, today, format);
    if !task.status.is_open() {
        return (text, DueTone::Muted);
    }
    match due_state(due, now) {
        DueState::Overdue if relative && crate::date_of(due) < today => (text, DueTone::Late),
        DueState::Overdue => (say!("{text}（期限切れ）", text), DueTone::Late),
        DueState::Today if relative => (text, DueTone::Near),
        DueState::Today => (say!("{text}（今日）", text), DueTone::Near),
        DueState::Soon => (text, DueTone::Near),
        DueState::Later => (text, DueTone::Normal),
    }
}

pub fn status_notice(before: &Task, after: &Task, status: Status, wrote: bool) -> Option<String> {
    if after.status != before.status && after.status == status {
        return Some(say!(
            "状態を「{status}」にしました。",
            status = status.label()
        ));
    }
    let (done, total) = after.done_count();
    if after.done_count().0 > before.done_count().0 {
        return Some(say!(
            "自分の分を完了にしました（{done}/{total} 人）。",
            done,
            total
        ));
    }
    if after.done_count().0 < before.done_count().0 {
        return Some(say!("自分の分を未完了に戻しました。").into());
    }
    if after.status != before.status {
        return Some(say!(
            "状態を「{status}」にしました。",
            status = after.status.label()
        ));
    }
    wrote.then(|| {
        if status == Status::Completed {
            say!("完了報告を投稿しました。").into()
        } else {
            say!("コメントしました。").into()
        }
    })
}

pub const REPORT_HINT: &str =
    mark!("成果物やエビデンス（スクショ・ファイル）を添えて書くと、タスクの上に固定されます");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Writing {
    Comment,
    Reply,
    Report,
}

pub fn comment_actions(
    task: &Task,
    me: Option<&str>,
    writing: Writing,
    empty: bool,
) -> Vec<(Status, &'static str)> {
    match writing {
        Writing::Report => return vec![(Status::Completed, say!("完了報告を投稿"))],
        Writing::Reply => return Vec::new(),
        Writing::Comment => {}
    }
    let pick = |with, without| if empty { without } else { with };
    if !task.status.is_open() {
        return vec![(
            Status::NeedsAction,
            pick(say!("再開してコメント"), say!("再開する")),
        )];
    }
    let complete = if me.is_some_and(|me| task.completes_share_of(me)) {
        pick(
            say!("コメントして自分の分を完了"),
            say!("自分の分を完了にする"),
        )
    } else {
        pick(say!("コメントして完了"), say!("完了にする"))
    };
    vec![
        (Status::Completed, complete),
        (
            Status::Cancelled,
            pick(say!("中止にしてコメント"), say!("中止にする")),
        ),
    ]
}

pub fn enabled_summary(all: usize, on: usize, verb: &str) -> String {
    match (all, on) {
        (0, _) => say!("なし").into(),
        (all, on) if all == on => say!("{all} 件", all),
        (all, on) => say!("{all} 件（{verb}のは {on} 件）", all, verb, on),
    }
}

pub fn complete_note_text(
    task: &Task,
    me: Option<&str>,
    name: &dyn Fn(&str) -> String,
) -> Option<String> {
    if !task.status.is_open() {
        return None;
    }
    let names = |ids: &[Id]| {
        ids.iter()
            .map(|id| say!("{name} さん", name = name(id)))
            .collect::<Vec<_>>()
            .join(say!("、"))
    };
    Some(match task.complete_note(me)? {
        CompleteNote::All => say!("担当者全員の分を完了にします").to_owned(),
        CompleteNote::Mine(rest) => {
            say!(
                "自分の分を完了にします（残り: {names}）",
                names = names(&rest)
            )
        }
        CompleteNote::MineDone(rest) => {
            say!(
                "自分の分はすでに完了しています（残り: {names}）",
                names = names(&rest)
            )
        }
    })
}

pub fn reopen_note_text(task: &Task, me: Option<&str>) -> Option<&'static str> {
    task.reopens_share_of(me?).then_some(say!(
        "自分の分だけを未完了に戻します（ほかの担当者の分は完了のままです）"
    ))
}

pub fn format_span(start: Option<&str>, due: &str, today: &str) -> String {
    let text = format_date(due, today);
    match span_of(start, due) {
        Span::Range(start) => say!("{from}～{to}", from = format_date(start, today), to = text),
        Span::Hours(from) => {
            let (day, to) = text.split_once(' ').unwrap_or((&text, ""));
            format!("{day} {from}–{to}")
        }
        Span::Due => text,
    }
}

pub fn format_due(start: Option<&str>, due: &str, today: &str, format: DueFormat) -> String {
    match format {
        DueFormat::Date => format_span(start, due, today),
        DueFormat::Relative => format_span_relative(start, due, today),
    }
}

pub fn format_start_only(start: &str, today: &str, format: DueFormat) -> String {
    let text = match format {
        DueFormat::Date => format_date(start, today),
        DueFormat::Relative => relative_day(start, today, false),
    };
    say!("{from}～", from = text)
}

pub fn format_span_relative(start: Option<&str>, due: &str, today: &str) -> String {
    match span_of(start, due) {
        Span::Range(start) => say!(
            "{from}～{to}",
            from = relative_day(start, today, false),
            to = relative_day(due, today, true)
        ),
        Span::Hours(from) => {
            let day = relative_day(crate::date_of(due), today, true);
            let to = crate::time_of(due).unwrap_or_default();
            format!("{day} {from}–{to}")
        }
        Span::Due => relative_day(due, today, true),
    }
}

enum Span<'a> {
    Range(&'a str),
    Hours(&'a str),
    Due,
}

fn span_of<'a>(start: Option<&'a str>, due: &str) -> Span<'a> {
    let Some(start) = start else {
        return Span::Due;
    };
    let (day, due_day) = (crate::date_of(start), crate::date_of(due));
    if day < due_day && crate::is_valid_date(day) {
        return Span::Range(day);
    }
    match crate::time_of(start) {
        Some(from) if day == due_day && crate::time_of(due).is_some_and(|to| from < to) => {
            Span::Hours(from)
        }
        _ => Span::Due,
    }
}

fn relative_day(when: &str, today: &str, due: bool) -> String {
    let parse = |d: &str| chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").ok();
    let (Some(day), Some(now)) = (parse(crate::date_of(when)), parse(crate::date_of(today))) else {
        return format_date(when, today);
    };
    let days = (day - now).num_days();
    let name = match days {
        0 => say!("今日").to_owned(),
        1 => say!("明日").to_owned(),
        -1 => say!("昨日").to_owned(),
        n if n < 0 => return say!("{n} 日前", n = -n),
        n if due => return say!("あと {n} 日", n),
        n => return say!("{n} 日後", n),
    };
    match crate::time_of(when) {
        Some(time) => format!("{name} {time}"),
        None => name,
    }
}

pub const COMMENT_FOLLOW_MS: i64 = 5 * 60 * 1000;

pub fn comment_follows(prev: &Comment, next: &Comment) -> bool {
    prev.author_id == next.author_id
        && prev.actor == next.actor
        && (0..COMMENT_FOLLOW_MS).contains(&(next.created_at - prev.created_at))
}

pub fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn format_relative(at_ms: i64, now_ms: i64) -> String {
    let secs = (now_ms - at_ms).max(0) / 1000;
    match secs {
        0..=59 => say!("たった今").to_owned(),
        60..=3599 => say!("{n} 分前", n = secs / 60),
        3600..=86_399 => say!("{n} 時間前", n = secs / 3600),
        86_400..=604_799 => say!("{n} 日前", n = secs / 86_400),
        _ => format_datetime(at_ms).chars().take(10).collect(),
    }
}

pub fn day_key(at_ms: i64) -> String {
    use chrono::TimeZone;
    match chrono::Local.timestamp_millis_opt(at_ms).single() {
        Some(t) => t.format("%Y-%m-%d").to_string(),
        None => String::new(),
    }
}

pub fn notice_clock(at_ms: i64) -> String {
    use chrono::TimeZone;
    match chrono::Local.timestamp_millis_opt(at_ms).single() {
        Some(t) => t.format("%-H:%M").to_string(),
        None => String::new(),
    }
}

pub fn notice_day(at_ms: i64, now_ms: i64) -> String {
    let day = day_key(at_ms);
    if day == day_key(now_ms) {
        say!("今日").to_owned()
    } else if Some(&day) == day_before(&chrono::Local, now_ms).as_ref() {
        say!("昨日").to_owned()
    } else {
        format_date(&day, &day_key(now_ms))
    }
}

fn day_before<Zone: chrono::TimeZone>(zone: &Zone, at_ms: i64) -> Option<String> {
    let at = zone.timestamp_millis_opt(at_ms).single()?;
    let day = at.date_naive().pred_opt()?;
    Some(day.format("%Y-%m-%d").to_string())
}

pub fn format_chat_time(at_ms: i64, now_ms: i64) -> String {
    chat_time_in(&chrono::Local, at_ms, now_ms)
}

fn chat_time_in<Zone: chrono::TimeZone>(zone: &Zone, at_ms: i64, now_ms: i64) -> String
where
    Zone::Offset: std::fmt::Display,
{
    use chrono::Datelike;
    let (Some(at), Some(now)) = (
        zone.timestamp_millis_opt(at_ms).single(),
        zone.timestamp_millis_opt(now_ms).single(),
    ) else {
        return String::new();
    };
    let time = at.format("%-H:%M");
    let days = (now.date_naive() - at.date_naive()).num_days();
    match days {
        0 => say!("今日 {time}", time),
        1 => say!("昨日 {time}", time),
        _ if at.year() == now.year() => format!("{}/{} {time}", at.month(), at.day()),
        _ => format!("{}/{}/{} {time}", at.year(), at.month(), at.day()),
    }
}

pub fn thread_replies_label(replies: usize) -> String {
    say!("{n} 件の返信", n = replies)
}

pub fn chat_time_break(prev_ms: Option<i64>, at_ms: i64) -> bool {
    use chrono::TimeZone;
    const GAP_MS: i64 = 30 * 60 * 1000;
    let day = |ms| {
        chrono::Local
            .timestamp_millis_opt(ms)
            .single()
            .map(|t| t.date_naive())
    };
    prev_ms.is_none_or(|prev| at_ms - prev >= GAP_MS || day(prev) != day(at_ms))
}

pub fn file_icon(name: &str) -> &'static str {
    let ext = name
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "zip" | "7z" | "rar" | "gz" | "tgz" | "xz" | "bz2" | "tar" | "dmg" | "msi" | "exe" => {
            "file-archive"
        }
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "heic" | "ico" => "file-image",
        "mp3" | "wav" | "flac" | "m4a" | "aac" | "ogg" => "file-music",
        "mp4" | "mov" | "mkv" | "webm" | "avi" => "file-video-camera",
        "csv" | "xlsx" | "xls" | "ods" => "file-spreadsheet",
        "pdf" | "txt" | "md" | "doc" | "docx" | "rtf" => "file-text",
        "json" | "js" | "ts" | "rs" | "py" | "html" | "css" | "xml" | "yaml" | "yml" | "toml" => {
            "file-code"
        }
        _ => "file",
    }
}

pub fn chat_elapsed_label(ms: i64) -> Option<String> {
    let seconds = ms / 1000;
    match (seconds / 3600, seconds / 60 % 60, seconds % 60) {
        _ if seconds < 1 => None,
        (0, 0, s) => Some(say!("{n}秒"; "short", n = s)),
        (0, m, s) => Some(say!("{m}分{s}秒"; "short", m, s)),
        (h, m, _) => Some(say!("{h}時間{m}分"; "short", h, m)),
    }
}

pub fn workspace_paths(workspaces: &[Workspace]) -> HashMap<&str, String> {
    let by_id: HashMap<&str, &Workspace> = workspaces.iter().map(|w| (w.id.as_str(), w)).collect();
    let path = |w: &Workspace| {
        let up = |w: &&Workspace| w.parent_id.as_deref().and_then(|p| by_id.get(p).copied());
        let mut names: Vec<&str> = std::iter::successors(by_id.get(w.id.as_str()).copied(), up)
            .map(|w| w.name.as_str())
            .collect();
        names.reverse();
        names.join(" / ")
    };
    workspaces
        .iter()
        .map(|w| (w.id.as_str(), path(w)))
        .collect()
}

pub fn format_clock(at_ms: i64) -> String {
    use chrono::TimeZone;
    match chrono::Local.timestamp_millis_opt(at_ms).single() {
        Some(t) => t.format("%H:%M:%S").to_string(),
        None => String::new(),
    }
}

pub fn format_datetime(at_ms: i64) -> String {
    use chrono::TimeZone;
    match chrono::Local.timestamp_millis_opt(at_ms).single() {
        Some(t) => t.format("%Y/%m/%d %H:%M").to_string(),
        None => String::new(),
    }
}

pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_workspace_path_starts_at_the_top() {
        let mut s = crate::Store::open_in_memory().unwrap();
        let top = s.create_workspace(None, "q8nw3k").unwrap();
        let mid = s.create_workspace(Some(&top.id), "z5tx7m").unwrap();
        let low = s.create_workspace(Some(&mid.id), "f2hb9r").unwrap();
        let workspaces = s.workspaces().unwrap();
        let paths = workspace_paths(&workspaces);
        assert_eq!(paths[top.id.as_str()], "q8nw3k");
        assert_eq!(paths[low.id.as_str()], "q8nw3k / z5tx7m / f2hb9r");
    }

    #[test]
    fn chat_times_say_today_yesterday_or_the_date() {
        use chrono::TimeZone;
        let at = |y, mo, d, h, mi| {
            chrono::Local
                .with_ymd_and_hms(y, mo, d, h, mi, 0)
                .single()
                .unwrap()
                .timestamp_millis()
        };
        let now = at(2026, 11, 29, 6, 15);
        assert_eq!(format_chat_time(at(2026, 11, 29, 0, 5), now), "今日 0:05");
        assert_eq!(
            format_chat_time(at(2026, 11, 28, 23, 18), now),
            "昨日 23:18"
        );
        assert_eq!(format_chat_time(at(2026, 11, 2, 9, 0), now), "11/2 9:00");
        assert_eq!(
            format_chat_time(at(2025, 12, 31, 9, 0), now),
            "2025/12/31 9:00"
        );
    }

    #[test]
    fn chat_times_follow_the_time_zone_across_midnight() {
        let ms = |text: &str| {
            chrono::DateTime::parse_from_rfc3339(text)
                .unwrap()
                .timestamp_millis()
        };
        let utc = chrono::FixedOffset::east_opt(0).unwrap();
        let ahead = chrono::FixedOffset::east_opt(9 * 3600).unwrap();
        let now = ms("2026-11-29T16:00:00Z");
        let before = ms("2026-11-29T14:59:00Z");
        let after = ms("2026-11-29T15:00:00Z");
        assert_eq!(chat_time_in(&utc, before, now), "今日 14:59");
        assert_eq!(chat_time_in(&utc, after, now), "今日 15:00");
        assert_eq!(chat_time_in(&ahead, before, now), "昨日 23:59");
        assert_eq!(chat_time_in(&ahead, after, now), "今日 0:00");
    }

    #[test]
    fn thread_lines_say_the_reply_count() {
        assert_eq!(thread_replies_label(6), "6 件の返信");
        assert_eq!(thread_replies_label(1), "1 件の返信");
    }

    #[test]
    fn chat_time_breaks_come_first_and_after_half_an_hour() {
        let minute = 60 * 1000;
        assert!(chat_time_break(None, 0));
        assert!(!chat_time_break(Some(0), 29 * minute));
        assert!(chat_time_break(Some(0), 30 * minute));
    }

    #[test]
    fn chat_elapsed_counts_seconds_then_minutes_then_hours() {
        assert_eq!(chat_elapsed_label(0), None);
        assert_eq!(chat_elapsed_label(999), None);
        assert_eq!(chat_elapsed_label(1_000).as_deref(), Some("1秒"));
        assert_eq!(chat_elapsed_label(6_999).as_deref(), Some("6秒"));
        assert_eq!(chat_elapsed_label(66_000).as_deref(), Some("1分6秒"));
        assert_eq!(chat_elapsed_label(3_720_000).as_deref(), Some("1時間2分"));
    }

    #[test]
    fn chat_time_breaks_come_when_the_day_changes() {
        use chrono::TimeZone;
        let at = |d, h, mi| {
            chrono::Local
                .with_ymd_and_hms(2026, 11, d, h, mi, 0)
                .single()
                .unwrap()
                .timestamp_millis()
        };
        assert!(chat_time_break(Some(at(29, 23, 55)), at(30, 0, 5)));
        assert!(!chat_time_break(Some(at(30, 0, 5)), at(30, 0, 15)));
        assert!(!chat_time_break(Some(at(29, 23, 40)), at(29, 23, 55)));
    }

    #[test]
    fn patching_the_hits_gives_what_a_fresh_pass_gives() {
        let mut seed = 7u64;
        let mut next = |n: u64| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        let mut shuffle = |t: &mut Task| {
            t.status =
                [Status::NeedsAction, Status::InProcess, Status::Completed][next(3) as usize];
            t.priority = next(4) as u8;
            t.due = (next(3) > 0).then(|| format!("2026-12-{:02}", next(9) + 1));
            t.title = format!("Task {}", next(6));
            t.position = next(5) as i64;
            t.updated_at = next(50) as i64;
            t.assignee_ids = match next(3) {
                0 => vec![],
                1 => vec!["me".into()],
                _ => vec!["b".into(), "me".into()],
            };
        };
        let mut tasks: Vec<Task> = (0..60)
            .map(|i| task(&format!("t{i:02}"), Status::NeedsAction))
            .collect();
        tasks.iter_mut().for_each(&mut shuffle);
        let timing = Timing {
            workspaces: &[],
            standard: crate::timing::Basis::default(),
            now: 0,
        };
        let name = |id: &str| id.to_uppercase();
        let sorts = [
            Sort::Due,
            Sort::Priority,
            Sort::Updated,
            Sort::Created,
            Sort::Title,
            Sort::Status,
            Sort::Assignee,
            Sort::Estimate,
            Sort::Manual,
        ];
        for (n, sort) in sorts.into_iter().enumerate() {
            let query = ListQuery {
                sort,
                descending: n % 2 == 1,
                assignee: if n % 3 == 0 {
                    AssigneeFilter::Me
                } else {
                    AssigneeFilter::All
                },
                q: if n % 4 == 0 {
                    "task 3".into()
                } else {
                    String::new()
                },
                ..Default::default()
            };
            let mut hits = apply_timed(&tasks, &query, Some("me"), &name, &timing, None);
            for round in 0..40 {
                let changed: Vec<usize> =
                    (0..=round % 3).map(|k| (round * 7 + k * 11) % 60).collect();
                for &i in &changed {
                    shuffle(&mut tasks[i]);
                }
                assert!(patch_timed(
                    &tasks,
                    &query,
                    Some("me"),
                    &name,
                    &timing,
                    None,
                    &mut hits,
                    &changed
                ));
                assert_eq!(
                    hits,
                    apply_timed(&tasks, &query, Some("me"), &name, &timing, None),
                    "{sort:?} {round}"
                );
            }
        }
        let query = ListQuery {
            sort: Sort::Elapsed,
            ..Default::default()
        };
        let mut hits = apply_timed(&tasks, &query, Some("me"), &name, &timing, None);
        let before = hits.clone();
        assert!(!patch_timed(
            &tasks,
            &query,
            Some("me"),
            &name,
            &timing,
            None,
            &mut hits,
            &[0]
        ));
        assert_eq!(hits, before);
    }

    fn task(id: &str, status: Status) -> Task {
        Task {
            id: id.into(),
            workspace_id: Some("w".into()),
            title: format!("Task {id}"),
            description: String::new(),
            status,
            priority: 0,
            start: None,
            due: None,
            percent: 0,
            parent_id: None,
            assignee_ids: vec![],
            assignee_roles: vec![],
            assignee_done: vec![],
            categories: vec![],
            urls: vec![],
            position: 0,
            created_at: 0,
            updated_at: 0,
            linked_workspace_ids: Vec::new(),
            completed_at: None,
            created_by: crate::Actor::Unknown,
            updated_by: crate::Actor::Unknown,
            estimate: None,
            time_basis: None,
            started_at: None,
            assigned_at: None,
            pr: None,
            comments: Default::default(),
        }
    }

    fn ids(tasks: &[Task], q: &ListQuery, me: Option<&str>) -> Vec<String> {
        apply(tasks, q, me)
            .into_iter()
            .map(|i| tasks[i].id.clone())
            .collect()
    }

    fn space(id: &str, parent: Option<&str>, position: i64) -> Workspace {
        Workspace {
            id: id.into(),
            parent_id: parent.map(Into::into),
            name: id.to_uppercase(),
            date: None,
            icon: None,
            color: None,
            time_basis: None,
            position,
            created_at: 0,
            updated_at: 0,
        }
    }

    fn in_space(id: &str, workspace: &str) -> Task {
        Task {
            workspace_id: Some(workspace.into()),
            ..task(id, Status::NeedsAction)
        }
    }

    fn drawn(tasks: &[Task], spaces: &[Workspace], open: &[&str], hide_empty: bool) -> Vec<String> {
        let hits = apply(tasks, &ListQuery::default(), None);
        let open = open.iter().map(|id| id.to_string()).collect();
        let outline = outline(tasks, &hits, spaces, "w", &open, hide_empty);
        assert_eq!(outline.visible.len(), outline.homes.len());
        outline
            .rows
            .iter()
            .map(|row| match *row {
                ListRow::Task { index, depth } => {
                    let task = &tasks[outline.visible[index]];
                    let home = &spaces[outline.homes[index].unwrap()].id;
                    format!("{depth}:{}@{home}", task.id)
                }
                ListRow::Folder {
                    workspace,
                    depth,
                    count,
                    open,
                } => format!(
                    "{depth}:{}[{} {count}]",
                    if open { 'v' } else { '>' },
                    spaces[workspace].id
                ),
            })
            .collect()
    }

    fn nested() -> (Vec<Task>, Vec<Workspace>) {
        let spaces = vec![
            space("other", None, 0),
            space("w", None, 1),
            space("b", Some("w"), 1),
            space("a", Some("w"), 0),
            space("a1", Some("a"), 0),
            space("a1x", Some("a1"), 0),
        ];
        let tasks = vec![
            in_space("t1", "w"),
            in_space("t2", "a"),
            in_space("t3", "a1"),
            in_space("t4", "a1x"),
            in_space("t5", "b"),
        ];
        (tasks, spaces)
    }

    #[test]
    fn workspace_path_runs_from_the_top() {
        let all = vec![
            space("c", Some("b"), 0),
            space("a", None, 0),
            space("b", Some("a"), 0),
        ];
        assert_eq!(workspace_path(&all, "c"), vec![1, 2, 0]);
        assert_eq!(workspace_path(&all, "a"), vec![1]);
        assert!(workspace_path(&all, "nope").is_empty());
        let orphan = vec![space("x", Some("gone"), 0)];
        assert_eq!(workspace_path(&orphan, "x"), vec![0]);
        let ring = vec![space("p", Some("q"), 0), space("q", Some("p"), 0)];
        assert_eq!(workspace_path(&ring, "p"), vec![1, 0]);
    }

    #[test]
    fn crumbs_fold_the_middle() {
        use Crumb::*;
        assert_eq!(crumbs(0, 4), vec![]);
        assert_eq!(crumbs(2, 4), vec![At(0), At(1)]);
        assert_eq!(crumbs(4, 4), vec![At(0), At(1), At(2), At(3)]);
        assert_eq!(crumbs(5, 4), vec![At(0), More(vec![1, 2]), At(3), At(4)]);
        assert_eq!(
            crumbs(7, 4),
            vec![At(0), More(vec![1, 2, 3, 4]), At(5), At(6)]
        );
        assert_eq!(crumbs(4, 1), vec![At(0), More(vec![1, 2]), At(3)]);
    }

    #[test]
    fn outline_folds_sub_workspaces() {
        let (tasks, spaces) = nested();
        assert_eq!(
            drawn(&tasks, &spaces, &[], false),
            ["0:>[a 3]", "0:>[b 1]", "0:t1@w"]
        );
        assert_eq!(
            drawn(&tasks, &spaces, &["a"], false),
            ["0:v[a 3]", "1:>[a1 2]", "1:t2@a", "0:>[b 1]", "0:t1@w"]
        );
        assert_eq!(
            drawn(&tasks, &spaces, &["a", "a1", "a1x", "b"], false),
            [
                "0:v[a 3]",
                "1:v[a1 2]",
                "2:v[a1x 1]",
                "3:t4@a1x",
                "2:t3@a1",
                "1:t2@a",
                "0:v[b 1]",
                "1:t5@b",
                "0:t1@w"
            ]
        );
        assert_eq!(
            drawn(&tasks, &spaces, &["a1", "a1x"], false),
            ["0:>[a 3]", "0:>[b 1]", "0:t1@w"]
        );
    }

    #[test]
    fn outline_hides_empty_folders_only_when_asked() {
        let (mut tasks, spaces) = nested();
        tasks.retain(|t| t.id != "t5" && t.id != "t2" && t.id != "t3");
        assert_eq!(
            drawn(&tasks, &spaces, &["a"], false),
            ["0:v[a 1]", "1:>[a1 1]", "0:>[b 0]", "0:t1@w"]
        );
        assert_eq!(
            drawn(&tasks, &spaces, &["a", "b"], true),
            ["0:v[a 1]", "1:>[a1 1]", "0:t1@w"]
        );
    }

    #[test]
    fn outline_shows_a_task_once() {
        let (mut tasks, spaces) = nested();
        tasks[2].linked_workspace_ids = vec!["w".into()];
        tasks.push(Task {
            linked_workspace_ids: vec!["b".into()],
            ..in_space("t6", "other")
        });
        assert_eq!(
            drawn(&tasks, &spaces, &["a", "a1", "b"], false),
            [
                "0:v[a 2]",
                "1:v[a1 1]",
                "2:>[a1x 1]",
                "1:t2@a",
                "0:v[b 2]",
                "1:t5@b",
                "1:t6@b",
                "0:t1@w",
                "0:t3@w"
            ]
        );
    }

    #[test]
    fn outline_row_of_and_flat() {
        let (tasks, spaces) = nested();
        let hits = apply(&tasks, &ListQuery::default(), None);
        let open = ["a".to_string()].into_iter().collect();
        let nested = outline(&tasks, &hits, &spaces, "w", &open, false);
        assert_eq!(nested.row_of(0), Some(2));
        assert_eq!(nested.row_of(1), Some(4));
        assert_eq!(nested.row_of(2), None);
        let flat = outline(&tasks, &hits, &spaces, "gone", &open, false);
        assert_eq!(flat, Outline::flat(hits.clone()));
        assert_eq!(flat.visible, hits);
        assert_eq!(flat.row_of(4), Some(4));
    }

    #[test]
    fn outline_stops_on_a_parent_loop() {
        let mut spaces = vec![space("w", Some("a"), 0), space("a", Some("w"), 0)];
        spaces[0].parent_id = Some("a".into());
        let tasks = vec![in_space("t1", "w"), in_space("t2", "a")];
        assert_eq!(
            drawn(&tasks, &spaces, &["a", "w"], false),
            ["0:v[a 1]", "1:t2@a", "0:t1@w"]
        );
    }

    #[test]
    fn tasks_only_others_hold_go_to_the_others_tab() {
        let mut mine = task("mine", Status::NeedsAction);
        mine.assignee_ids = vec!["me".into(), "hiuc3lgt".into()];
        let mut theirs = task("theirs", Status::InProcess);
        theirs.assignee_ids = vec!["hiuc3lgt".into()];
        let nobody = task("nobody", Status::NeedsAction);
        let mut done = task("done", Status::Completed);
        done.assignee_ids = vec!["hiuc3lgt".into()];
        let tasks = [mine, theirs, nobody, done];
        let me = Some("me");
        assert_eq!(
            counts(&tasks, me),
            Counts {
                open: 2,
                closed: 1,
                others: 1
            }
        );
        let mut q = ListQuery::default();
        assert_eq!(ids(&tasks, &q, me), ["mine", "nobody"]);
        q.tab = Tab::Others;
        assert_eq!(ids(&tasks, &q, me), ["theirs"]);
        q.assignee = AssigneeFilter::Person("hiuc3lgt".into());
        assert_eq!(ids(&tasks, &q, me), ["theirs"]);
        q.tab = Tab::Open;
        assert_eq!(ids(&tasks, &q, me), ["mine"]);
        assert_eq!(counts(&tasks, None).others, 0);
        assert_eq!(tab_of(&tasks[1], None), Tab::Open);
        assert_eq!(tab_of(&tasks[3], me), Tab::Closed);
    }

    #[test]
    fn tasks_whose_share_i_finished_go_to_the_others_tab() {
        let mut shared = task("shared", Status::InProcess);
        shared.assignee_ids = vec!["me".into(), "hiuc3lgt".into()];
        shared.assignee_roles = vec![Roles::of(&[Role::R]), Roles::of(&[Role::A])];
        shared.assignee_done = vec![Some(1), None];
        let mut waiting = task("waiting", Status::InProcess);
        waiting.assignee_ids = vec!["me".into(), "hiuc3lgt".into()];
        waiting.assignee_done = vec![None, Some(1)];
        let mut alone = task("alone", Status::NeedsAction);
        alone.assignee_ids = vec!["me".into()];
        alone.assignee_done = vec![Some(1)];
        let mut done = task("done", Status::Completed);
        done.assignee_ids = vec!["me".into(), "hiuc3lgt".into()];
        done.assignee_done = vec![Some(1), Some(2)];
        let tasks = [shared, waiting, alone, done];
        let me = Some("me");
        assert_eq!(
            tasks.each_ref().map(|t| tab_of(t, me)),
            [Tab::Others, Tab::Open, Tab::Others, Tab::Closed]
        );
        assert_eq!(
            counts(&tasks, me),
            Counts {
                open: 1,
                closed: 1,
                others: 2
            }
        );
        assert_eq!(tab_of(&tasks[0], Some("hiuc3lgt")), Tab::Open);
        assert_eq!(tab_of(&tasks[1], Some("hiuc3lgt")), Tab::Others);
        assert_eq!(tab_of(&tasks[2], Some("hiuc3lgt")), Tab::Others);
        for roles in [Role::R, Role::A, Role::C, Role::I] {
            let mut t = tasks[0].clone();
            t.assignee_roles[0] = Roles::of(&[roles]);
            assert_eq!(tab_of(&t, me), Tab::Others, "{roles:?}");
            let q = ListQuery {
                tab: Tab::Others,
                my_role: Some(roles),
                ..Default::default()
            };
            assert_eq!(ids(&[t.clone()], &q, me), ["shared"]);
            let q = ListQuery {
                my_role: Some(roles),
                ..Default::default()
            };
            assert!(ids(&[t], &q, me).is_empty());
        }
        let mut q = ListQuery {
            assignee: AssigneeFilter::Me,
            ..Default::default()
        };
        assert_eq!(ids(&tasks, &q, me), ["waiting"]);
        q.tab = Tab::Others;
        assert_eq!(ids(&tasks, &q, me), ["alone", "shared"]);
        assert_eq!(tab_of(&tasks[0], None), Tab::Open);
    }

    #[test]
    fn priority_buckets() {
        let expect = [
            (0, Priority::None),
            (1, Priority::High),
            (4, Priority::High),
            (5, Priority::Mid),
            (6, Priority::Low),
            (9, Priority::Low),
            (10, Priority::None),
        ];
        for (v, p) in expect {
            assert_eq!(Priority::of(v), p, "{v}");
        }
        for p in Priority::ALL {
            assert_eq!(Priority::of(p.value()), p);
        }
        assert_eq!(
            Priority::ALL.map(Priority::label),
            ["なし", "高", "中", "低"]
        );
    }

    #[test]
    fn tabs_and_counts() {
        let tasks = [
            task("a", Status::NeedsAction),
            task("b", Status::InProcess),
            task("c", Status::Completed),
            task("d", Status::Cancelled),
        ];
        let c = |open, closed, others| Counts {
            open,
            closed,
            others,
        };
        assert_eq!(counts(&tasks, None), c(2, 2, 0));
        assert_eq!(counts::<Task>(&[], None), c(0, 0, 0));
        let mut q = ListQuery::default();
        assert_eq!(ids(&tasks, &q, None), ["a", "b"]);
        q.tab = Tab::Closed;
        assert_eq!(ids(&tasks, &q, None), ["c", "d"]);
        q.status = Some(Status::InProcess);
        assert_eq!(ids(&tasks, &q, None), ["b"]);
    }

    #[test]
    fn filters() {
        let mut a = task("a", Status::NeedsAction);
        a.assignee_ids = vec!["me".into()];
        a.priority = 2;
        a.categories = vec!["けは".into()];
        a.description = "Bring CABLES".into();
        let mut b = task("b", Status::NeedsAction);
        b.assignee_ids = vec!["other".into()];
        b.priority = 5;
        let c = task("c", Status::NeedsAction);
        let tasks = [a, b, c];

        let with = |f: &dyn Fn(&mut ListQuery)| {
            let mut q = ListQuery::default();
            f(&mut q);
            q
        };
        assert_eq!(
            ids(
                &tasks,
                &with(&|q| q.assignee = AssigneeFilter::Me),
                Some("me")
            ),
            ["a"]
        );
        assert!(ids(&tasks, &with(&|q| q.assignee = AssigneeFilter::Me), None).is_empty());
        assert_eq!(
            ids(
                &tasks,
                &with(&|q| q.assignee = AssigneeFilter::Unassigned),
                None
            ),
            ["c"]
        );
        assert_eq!(
            ids(
                &tasks,
                &with(&|q| q.assignee = AssigneeFilter::Person("other".into())),
                None
            ),
            ["b"]
        );
        assert_eq!(
            ids(&tasks, &with(&|q| q.priority = Some(Priority::High)), None),
            ["a"]
        );
        assert_eq!(
            ids(&tasks, &with(&|q| q.priority = Some(Priority::None)), None),
            ["c"]
        );
        assert_eq!(
            ids(&tasks, &with(&|q| q.category = Some("けは".into())), None),
            ["a"]
        );
        assert!(ids(&tasks, &with(&|q| q.category = Some("かも".into())), None).is_empty());
        assert_eq!(
            ids(&tasks, &with(&|q| q.q = " cables ".into()), None),
            ["a"]
        );
        assert_eq!(
            ids(&tasks, &with(&|q| q.q = "task B".into()), None),
            ["a", "b"]
        );
        assert_eq!(
            ids(&tasks, &with(&|q| q.q = "task cables".into()), None),
            ["a"]
        );
        assert_eq!(ids(&tasks, &with(&|q| q.q = "けは".into()), None), ["a"]);
        assert!(ids(&tasks, &with(&|q| q.q = "けは zzz".into()), None).is_empty());
        assert_eq!(ids(&tasks, &with(&|q| q.q = "  ".into()), None).len(), 3);

        let mut q = with(&|q| {
            q.q = "x".into();
            q.status = Some(Status::Completed);
            q.assignee = AssigneeFilter::Me;
            q.priority = Some(Priority::Low);
            q.category = Some("c".into());
            q.tab = Tab::Closed;
            q.sort = Sort::Created;
        });
        assert_eq!(q.active_count(), 5);
        q.clear_filters();
        assert_eq!(q.active_count(), 0);
        assert_eq!((q.tab, q.sort), (Tab::Closed, Sort::Created));
        assert_eq!(with(&|q| q.q = " ".into()).active_count(), 0);
        assert_eq!(
            with(&|q| q.status = Some(Status::Completed)).active_count(),
            1
        );
    }

    #[test]
    fn sorting() {
        let mk = |id: &str, due: Option<&str>, prio: u8, updated: i64, created: i64| {
            let mut t = task(id, Status::NeedsAction);
            t.due = due.map(str::to_owned);
            t.priority = prio;
            t.updated_at = updated;
            t.created_at = created;
            t
        };
        let tasks = [
            mk("a", None, 1, 10, 4),
            mk("b", Some("2026-12-02"), 0, 40, 3),
            mk("c", Some("2026-12-01"), 9, 30, 2),
            mk("d", Some("2026-12-01"), 5, 20, 1),
            mk("e", None, 0, 20, 1),
        ];
        let sorted = |sort| {
            ids(
                &tasks,
                &ListQuery {
                    sort,
                    ..Default::default()
                },
                None,
            )
        };
        assert_eq!(sorted(Sort::Due), ["d", "c", "b", "a", "e"]);
        assert_eq!(sorted(Sort::Priority), ["a", "d", "c", "b", "e"]);
        assert_eq!(sorted(Sort::Updated), ["b", "c", "d", "e", "a"]);
        assert_eq!(sorted(Sort::Created), ["a", "b", "c", "d", "e"]);
        assert_eq!(sorted(Sort::Title), ["a", "b", "c", "d", "e"]);
        let reversed = ListQuery {
            descending: true,
            ..Default::default()
        };
        assert_eq!(ids(&tasks, &reversed, None), ["e", "a", "b", "c", "d"]);
        assert_eq!(Sort::ALL.map(Sort::label).len(), 12);
        assert_eq!(Sort::Due.label(), "期限が近い順");
    }

    #[test]
    fn コメントの数といちばん新しいコメントで並べ替える() {
        use crate::{Actor, CommentSummary, LastComment};
        let mk = |id: &str, count: u32, at: Option<i64>| {
            let mut t = task(id, Status::NeedsAction);
            t.comments = CommentSummary {
                count,
                last: at.map(|created_at| LastComment {
                    id: id.into(),
                    author_id: None,
                    actor: Actor::default(),
                    body: id.into(),
                    created_at,
                }),
            };
            t
        };
        let tasks = vec![
            mk("a", 1, Some(300)),
            mk("b", 3, Some(100)),
            mk("c", 0, None),
            mk("d", 2, Some(200)),
        ];
        let run = |sort, descending| -> Vec<String> {
            let query = ListQuery {
                sort,
                descending,
                ..Default::default()
            };
            apply(&tasks, &query, None)
                .into_iter()
                .map(|i| tasks[i].id.clone())
                .collect()
        };
        assert_eq!(run(Sort::Comments, false), ["b", "d", "a", "c"]);
        assert_eq!(run(Sort::Comments, true), ["c", "a", "d", "b"]);
        assert_eq!(run(Sort::LastComment, false), ["a", "d", "b", "c"]);
        assert_eq!(run(Sort::LastComment, true), ["b", "d", "a", "c"]);
        assert_eq!(Sort::Comments.label(), "コメントが多い順");
        assert_eq!(Sort::LastComment.label(), "コメントが新しい順");
    }

    #[test]
    fn 予想工数と所要時間で並べ替えて絞り込む() {
        use crate::estimate::Estimate;
        const H: i64 = 60 * 60 * 1000;
        let mk = |id: &str, est: Option<Estimate>, took: Option<i64>| {
            let mut t = task(id, Status::Completed);
            t.estimate = est;
            if let Some(took) = took {
                t.started_at = Some(0);
                t.completed_at = Some(took);
            } else {
                t.status = Status::NeedsAction;
            }
            t
        };
        let tasks = vec![
            mk("a", Some(Estimate::new(0, 1, 0, 0)), Some(2 * H)),
            mk("b", Some(Estimate::new(0, 0, 1, 0)), Some(3 * H)),
            mk("c", None, Some(H)),
            mk("d", Some(Estimate::new(0, 0, 0, 30)), None),
        ];
        let timing = Timing {
            workspaces: &[],
            standard: crate::timing::Basis::default(),
            now: 10 * H,
        };
        let run = |query: ListQuery| -> Vec<String> {
            apply_timed(&tasks, &query, None, &|id| id.to_owned(), &timing, None)
                .into_iter()
                .map(|i| tasks[i].id.clone())
                .collect()
        };
        let all = |sort, time| ListQuery {
            sort,
            time,
            status: None,
            tab: Tab::Closed,
            ..Default::default()
        };
        assert_eq!(run(all(Sort::Estimate, None)), ["b", "a", "c"]);
        assert_eq!(run(all(Sort::Elapsed, None)), ["c", "a", "b"]);
        assert_eq!(run(all(Sort::Title, Some(TimeFilter::Over))), ["b"]);
        assert_eq!(run(all(Sort::Title, Some(TimeFilter::NotEstimated))), ["c"]);
        assert_eq!(
            run(all(Sort::Title, Some(TimeFilter::Estimated))),
            ["a", "b"]
        );
        let open = ListQuery {
            sort: Sort::Estimate,
            ..Default::default()
        };
        assert_eq!(run(open), ["d"]);
        let mut q = ListQuery {
            time: Some(TimeFilter::Over),
            ..Default::default()
        };
        assert_eq!(q.active_count(), 1);
        q.clear_filters();
        assert_eq!(q.time, None);
        assert_eq!(TimeFilter::Over.label(), "予想工数を超えた");
    }

    #[test]
    fn due_sort_uses_start_when_there_is_no_due() {
        let mk = |id: &str, start: Option<&str>, due: Option<&str>, prio: u8| {
            let mut t = task(id, Status::NeedsAction);
            t.start = start.map(str::to_owned);
            t.due = due.map(str::to_owned);
            t.priority = prio;
            t
        };
        let tasks = [
            mk("none", None, None, 1),
            mk("due-3", Some("2026-11-20"), Some("2026-12-03"), 0),
            mk("start-2", Some("2026-12-02"), None, 0),
            mk("due-1", None, Some("2026-12-01T10:00"), 0),
            mk("start-1", Some("2026-12-01"), None, 0),
            mk("start-1-high", Some("2026-12-01"), None, 1),
            mk("start-4", Some("2026-12-04T09:00"), None, 0),
        ];
        let query = |sort, descending| ListQuery {
            sort,
            descending,
            ..Default::default()
        };
        assert_eq!(
            ids(&tasks, &query(Sort::Due, false), None),
            [
                "start-1-high",
                "start-1",
                "due-1",
                "start-2",
                "due-3",
                "start-4",
                "none"
            ]
        );
        assert_eq!(
            ids(&tasks, &query(Sort::Due, true), None),
            [
                "none",
                "start-4",
                "due-3",
                "start-2",
                "due-1",
                "start-1",
                "start-1-high"
            ]
        );
        assert_eq!(
            ids(&tasks, &query(Sort::Priority, false), None),
            [
                "start-1-high",
                "none",
                "start-1",
                "due-1",
                "start-2",
                "due-3",
                "start-4"
            ]
        );
        assert_eq!(due_key(&tasks[1]), Some("2026-12-03"));
        assert_eq!(due_key(&tasks[2]), Some("2026-12-02"));
        assert_eq!(due_key(&tasks[0]), None);
    }

    #[test]
    fn sorting_by_assignee_uses_names_and_puts_unassigned_last() {
        let mk = |id: &str, people: &[&str], due: Option<&str>| {
            let mut t = task(id, Status::NeedsAction);
            t.assignee_ids = people.iter().map(|p| (*p).to_owned()).collect();
            t.due = due.map(str::to_owned);
            t
        };
        let tasks = [
            mk("a", &[], None),
            mk("b", &["p2"], None),
            mk("c", &["p1", "p2"], None),
            mk("d", &["p1"], Some("2026-12-02")),
            mk("e", &["p1"], Some("2026-12-01")),
        ];
        let name = |id: &str| match id {
            "p1" => "zcqb7stw".to_owned(),
            _ => "K4h2pq72".to_owned(),
        };
        let sorted = |descending| {
            let query = ListQuery {
                sort: Sort::Assignee,
                descending,
                ..Default::default()
            };
            apply_named(&tasks, &query, None, &name)
                .into_iter()
                .map(|i| tasks[i].id.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(sorted(false), ["b", "e", "d", "c", "a"]);
        assert_eq!(sorted(true), ["a", "c", "d", "e", "b"]);
    }

    #[test]
    fn same_day_start_and_due_show_as_a_span() {
        let today = "2026-11-25";
        let span = |start: Option<&str>, due: &str| format_span(start, due, today);
        assert_eq!(
            span(Some("2026-12-02 17:00"), "2026-12-02 18:00"),
            "12/2 17:00–18:00"
        );
        assert_eq!(
            span(Some("2027-01-05 09:00"), "2027-01-05 10:30"),
            "2027/1/5 09:00–10:30"
        );
        assert_eq!(
            span(Some("2026-12-01 17:00"), "2026-12-02 18:00"),
            "12/1～12/2 18:00"
        );
        assert_eq!(span(Some("2026-11-24"), "2026-11-27"), "11/24～11/27");
        assert_eq!(span(Some("2026-12-28"), "2027-01-03"), "12/28～2027/1/3");
        assert_eq!(span(Some("2026-12-05"), "2026-12-02"), "12/2");
        assert_eq!(span(Some("2026-12-02"), "2026-12-02 18:00"), "12/2 18:00");
        assert_eq!(span(Some("2026-12-02 17:00"), "2026-12-02"), "12/2");
        assert_eq!(
            span(Some("2026-12-02 19:00"), "2026-12-02 18:00"),
            "12/2 18:00"
        );
        assert_eq!(span(None, "2026-12-02 18:00"), "12/2 18:00");
    }

    #[test]
    fn due_shown_relative_to_today() {
        let today = "2026-11-25";
        let rel =
            |start: Option<&str>, due: &str| format_due(start, due, today, DueFormat::Relative);
        assert_eq!(rel(None, "2026-11-25"), "今日");
        assert_eq!(rel(None, "2026-11-26"), "明日");
        assert_eq!(rel(None, "2026-11-24"), "昨日");
        assert_eq!(rel(None, "2026-11-28"), "あと 3 日");
        assert_eq!(rel(None, "2026-11-23"), "2 日前");
        assert_eq!(rel(None, "2027-01-04"), "あと 40 日");
        assert_eq!(rel(None, "2026-11-26 18:00"), "明日 18:00");
        assert_eq!(rel(None, "2026-11-30 18:00"), "あと 5 日");
        assert_eq!(rel(Some("2026-11-23"), "2026-11-28"), "2 日前～あと 3 日");
        assert_eq!(rel(Some("2026-11-26"), "2026-11-30"), "明日～あと 5 日");
        assert_eq!(rel(Some("2026-11-27"), "2026-11-30"), "2 日後～あと 5 日");
        assert_eq!(
            rel(Some("2026-11-25 17:00"), "2026-11-25 18:00"),
            "今日 17:00–18:00"
        );
        assert_eq!(rel(Some("2026-11-29"), "2026-11-28"), "あと 3 日");
        let start_only = |start: &str, format| format_start_only(start, today, format);
        assert_eq!(start_only("2026-11-24", DueFormat::Date), "11/24～");
        assert_eq!(
            start_only("2026-11-24 10:00", DueFormat::Date),
            "11/24 10:00～"
        );
        assert_eq!(start_only("2027-01-04", DueFormat::Date), "2027/1/4～");
        assert_eq!(start_only("2026-11-23", DueFormat::Relative), "2 日前～");
        assert_eq!(start_only("2026-11-25", DueFormat::Relative), "今日～");
        assert_eq!(
            start_only("2026-11-26 10:00", DueFormat::Relative),
            "明日 10:00～"
        );
        assert_eq!(start_only("2026-11-28", DueFormat::Relative), "3 日後～");
        assert_eq!(rel(None, "bad"), "bad");
        assert_eq!(
            format_due(Some("2026-11-24"), "2026-11-27", today, DueFormat::Date),
            "11/24～11/27"
        );
        for format in DueFormat::ALL {
            assert_eq!(DueFormat::from_key(Some(format.key())), format);
        }
        assert_eq!(DueFormat::from_key(None), DueFormat::Date);
        assert_eq!(DueFormat::from_key(Some("x")), DueFormat::Date);
    }

    #[test]
    fn due_states_and_dates() {
        let today = "2026-12-30";
        assert_eq!(due_state("2026-12-29", today), DueState::Overdue);
        assert_eq!(due_state("2026-12-29 23:00", today), DueState::Overdue);
        assert_eq!(due_state("2026-12-30 09:00", today), DueState::Today);
        assert_eq!(
            due_state("2026-12-30 09:00", "2026-12-30 08:59"),
            DueState::Today
        );
        assert_eq!(
            due_state("2026-12-30 09:00", "2026-12-30 09:00"),
            DueState::Today
        );
        assert_eq!(
            due_state("2026-12-30 09:00", "2026-12-30 09:01"),
            DueState::Overdue
        );
        assert_eq!(due_state("2026-12-30", "2026-12-30 23:59"), DueState::Today);
        assert_eq!(
            due_state("2026-12-31 00:00", "2026-12-30 23:59"),
            DueState::Soon
        );
        assert_eq!(super::format_date("2026-12-30 09:00", today), "12/30 09:00");
        assert_eq!(
            super::format_date("2027-01-03 18:30", today),
            "2027/1/3 18:30"
        );
        assert_eq!(due_state("2026-12-30", today), DueState::Today);
        assert_eq!(due_state("2026-12-31", today), DueState::Soon);
        assert_eq!(due_state("2027-01-02", today), DueState::Soon);
        assert_eq!(due_state("2027-01-03", today), DueState::Later);
        assert_eq!(add_days("2026-12-30", 3), "2027-01-02");
        assert_eq!(add_days("2024-03-01", -1), "2024-02-29");
        assert_eq!(add_days("bad", 3), "bad");
        assert_eq!(format_date("2026-12-04", today), "12/4");
        assert_eq!(format_date("2027-01-03", today), "2027/1/3");
        assert_eq!(format_date("bad", today), "bad");
        assert!(crate::is_valid_date(&super::today()));
    }

    #[test]
    fn the_time_for_ai_has_the_weekday_and_the_time_zone() {
        let tokyo = chrono::FixedOffset::east_opt(9 * 3600).unwrap();
        let at = chrono::TimeZone::with_ymd_and_hms(&tokyo, 2026, 12, 9, 23, 5, 0).unwrap();
        assert_eq!(spoken_time(&at), "2026-12-09 水曜日 23:05 UTC+09:00");
        let west = chrono::FixedOffset::west_opt(5 * 3600).unwrap();
        let at = chrono::TimeZone::with_ymd_and_hms(&west, 2027, 1, 3, 0, 0, 0).unwrap();
        assert_eq!(spoken_time(&at), "2027-01-03 日曜日 00:00 UTC-05:00");
        let now = now_for_ai();
        assert!(crate::is_valid_date(&now[..10]));
        assert!(now.contains("曜日 ") && now.contains(" UTC"), "{now}");
    }

    #[test]
    fn the_time_of_a_message_reads_as_the_chosen_kind() {
        let now = 1_700_000_000_000;
        let at = now - 120_000;
        assert_eq!(ChatTime::default().show(at, now), "2 分前");
        assert_eq!(ChatTime::Absolute.show(at, now), format_chat_time(at, now));
        for kind in ChatTime::ALL {
            assert_eq!(ChatTime::from_key(Some(kind.key())), kind);
        }
        assert_eq!(ChatTime::from_key(None), ChatTime::Relative);
        assert_eq!(ChatTime::ALL.map(ChatTime::label), ["相対", "絶対"]);
    }

    #[test]
    fn relative_times() {
        let now = 1_800_000_000_000;
        let ago = |secs: i64| format_relative(now - secs * 1000, now);
        assert_eq!(ago(0), "たった今");
        assert_eq!(ago(59), "たった今");
        assert_eq!(ago(60), "1 分前");
        assert_eq!(ago(3599), "59 分前");
        assert_eq!(ago(3600), "1 時間前");
        assert_eq!(ago(86_399), "23 時間前");
        assert_eq!(ago(86_400), "1 日前");
        assert_eq!(ago(604_799), "6 日前");
        assert_eq!(ago(604_800).len(), 10);
        assert_eq!(ago(-100), "たった今");
        assert_eq!(format_datetime(now).len(), 16);
    }

    #[test]
    fn filters_by_my_role() {
        let mut a = task("a", Status::NeedsAction);
        a.assignee_ids = vec!["me".into(), "you".into()];
        a.assignee_roles = vec![Roles::of(&[Role::R, Role::A]), Roles::of(&[Role::C])];
        let mut b = task("b", Status::NeedsAction);
        b.assignee_ids = vec!["me".into()];
        let mut c = task("c", Status::NeedsAction);
        c.assignee_ids = vec!["you".into()];
        c.assignee_roles = vec![Roles::of(&[Role::A])];
        let tasks = [a, b, c];
        let pick = |role, me| {
            let query = ListQuery {
                my_role: Some(role),
                ..Default::default()
            };
            assert_eq!(query.active_count(), 1);
            apply(&tasks, &query, me)
                .into_iter()
                .map(|i| tasks[i].id.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(pick(Role::R, Some("me")), ["a", "b"]);
        assert_eq!(pick(Role::A, Some("me")), ["a"]);
        assert!(pick(Role::C, Some("me")).is_empty());
        assert_eq!(pick(Role::C, Some("you")), ["a"]);
        assert!(pick(Role::R, None).is_empty());
    }

    #[test]
    fn bytes_are_readable() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(1023), "1023 B");
        assert_eq!(format_bytes(1024), "1.0 KB");
        assert_eq!(format_bytes(1_572_864), "1.5 MB");
        assert_eq!(format_bytes(3 * 1024 * 1024 * 1024), "3.0 GB");
        assert_eq!(format_bytes(u64::MAX), "16777216.0 TB");
    }

    #[test]
    fn 絞り込みを外しても並び順の向きは残る() {
        let mut q = ListQuery {
            q: "てい".into(),
            status: Some(Status::Completed),
            descending: true,
            sort: Sort::Priority,
            ..Default::default()
        };
        q.clear_filters();
        assert!(q.descending);
        assert_eq!(q.sort, Sort::Priority);
        assert_eq!(q.active_count(), 0);
    }

    #[test]
    fn パンくずは最上位と今いる所に近い段を残す() {
        assert_eq!(
            crumbs(6, 4),
            vec![
                Crumb::At(0),
                Crumb::More(vec![1, 2, 3]),
                Crumb::At(4),
                Crumb::At(5)
            ]
        );
        assert_eq!(
            crumbs(5, 3),
            vec![Crumb::At(0), Crumb::More(vec![1, 2, 3]), Crumb::At(4)]
        );
        assert_eq!(crumbs(3, 3), vec![Crumb::At(0), Crumb::At(1), Crumb::At(2)]);
    }

    #[test]
    fn 日付を変えても時刻は残す() {
        assert_eq!(
            with_time_of("2026-12-01", Some("2026-11-01 10:30")),
            "2026-12-01 10:30"
        );
        assert_eq!(with_time_of("2026-12-01", Some("2026-11-01")), "2026-12-01");
        assert_eq!(with_time_of("2026-12-01", None), "2026-12-01");
    }

    #[test]
    fn いまの日時は分までの形() {
        let text = now();
        let parsed = chrono::NaiveDateTime::parse_from_str(&text, "%Y-%m-%d %H:%M").unwrap();
        let diff = (chrono::Local::now().naive_local() - parsed)
            .num_seconds()
            .abs();
        assert!(diff < 120, "{text}");
    }

    #[test]
    fn 期限の見せ方の名前() {
        let names: Vec<&str> = DueFormat::ALL.iter().map(|f| f.label()).collect();
        assert_eq!(names, ["日付", "相対"]);
    }

    #[test]
    fn 開始が期限と同じ日で時刻がなければ期限だけ() {
        assert!(matches!(
            span_of(Some("2026-11-27"), "2026-11-27"),
            Span::Due
        ));
        assert!(matches!(
            span_of(Some("2026-11-24"), "2026-11-27"),
            Span::Range("2026-11-24")
        ));
        assert!(matches!(
            span_of(Some("2026-11-27 09:00"), "2026-11-27 18:00"),
            Span::Hours("09:00")
        ));
    }

    #[test]
    fn counts_give_the_number_of_each_tab() {
        let counts = Counts {
            open: 3,
            closed: 2,
            others: 1,
        };
        assert_eq!(
            [Tab::Open, Tab::Closed, Tab::Others].map(|t| counts.of(t)),
            [3, 2, 1]
        );
    }

    #[test]
    fn a_due_date_says_how_near_it_is() {
        let mut store = crate::Store::open_in_memory().unwrap();
        let mut task = store.create_task(None, &TaskDraft::titled("q8")).unwrap();
        let look = |task: &Task, format| due_look(task, "2026-11-27 10:00", format);
        assert_eq!(look(&task, DueFormat::Date), ("—".into(), DueTone::Muted));
        for (due, text, tone) in [
            ("2026-11-26", "11/26（期限切れ）", DueTone::Late),
            ("2026-11-27", "11/27（今日）", DueTone::Near),
            ("2026-11-29", "11/29", DueTone::Near),
            ("2026-12-20", "12/20", DueTone::Normal),
        ] {
            task.due = Some(due.into());
            assert_eq!(look(&task, DueFormat::Date), (text.into(), tone), "{due}");
        }
        task.due = Some("2026-11-27".into());
        assert_eq!(
            look(&task, DueFormat::Relative),
            ("今日".into(), DueTone::Near)
        );
        task.status = Status::Completed;
        assert_eq!(
            look(&task, DueFormat::Date),
            ("11/27".into(), DueTone::Muted)
        );
    }

    #[test]
    fn a_status_change_is_told_in_words() {
        let mut store = crate::Store::open_in_memory().unwrap();
        let me = store.create_person("h2", true).unwrap().id;
        let other = store.create_person("m3", false).unwrap().id;
        let draft = TaskDraft {
            assignee_ids: vec![me.clone(), other],
            ..TaskDraft::titled("q8")
        };
        let before = store.create_task(None, &draft).unwrap();
        let mine = store
            .set_status_as(&before.id, Status::Completed, Some(&me))
            .unwrap();
        assert_eq!(
            status_notice(&before, &mine, Status::Completed, false).unwrap(),
            "自分の分を完了にしました（1/2 人）。"
        );
        assert_eq!(
            status_notice(&mine, &before, Status::NeedsAction, false).unwrap(),
            "自分の分を未完了に戻しました。"
        );
        let started = store
            .set_task_status(&before.id, Status::InProcess)
            .unwrap();
        assert_eq!(
            status_notice(&before, &started, Status::InProcess, false).unwrap(),
            "状態を「進行中」にしました。"
        );
        assert_eq!(
            status_notice(&before, &before, Status::NeedsAction, true).unwrap(),
            "コメントしました。"
        );
        assert_eq!(
            status_notice(&before, &before, Status::NeedsAction, false),
            None
        );
    }

    #[test]
    fn the_buttons_under_a_comment_follow_who_is_left() {
        let mut store = crate::Store::open_in_memory().unwrap();
        let me = store.create_person("h2", true).unwrap().id;
        let other = store.create_person("m3", false).unwrap().id;
        let draft = TaskDraft {
            assignee_ids: vec![me.clone(), other],
            ..TaskDraft::titled("q8")
        };
        let task = store.create_task(None, &draft).unwrap();
        let labels = |task: &Task, writing, empty| -> Vec<&'static str> {
            comment_actions(task, Some(&me), writing, empty)
                .into_iter()
                .map(|(_, label)| label)
                .collect()
        };
        assert_eq!(
            labels(&task, Writing::Comment, true),
            ["自分の分を完了にする", "中止にする"]
        );
        assert_eq!(
            labels(&task, Writing::Comment, false),
            ["コメントして自分の分を完了", "中止にしてコメント"]
        );
        assert_eq!(labels(&task, Writing::Report, false), ["完了報告を投稿"]);
        assert!(labels(&task, Writing::Reply, false).is_empty());
        let note = |task: &Task| complete_note_text(task, Some(&me), &|_| "m3".into());
        assert_eq!(
            note(&task).unwrap(),
            "自分の分を完了にします（残り: m3 さん）"
        );
        let mine = store
            .set_status_as(&task.id, Status::Completed, Some(&me))
            .unwrap();
        assert_eq!(
            note(&mine).unwrap(),
            "自分の分はすでに完了しています（残り: m3 さん）"
        );
        let done = store.set_task_status(&task.id, Status::Completed).unwrap();
        assert_eq!(labels(&done, Writing::Comment, true), ["再開する"]);
        assert_eq!(note(&done), None);
        assert_eq!(
            reopen_note_text(&done, Some(&me)).unwrap(),
            "自分の分だけを未完了に戻します（ほかの担当者の分は完了のままです）"
        );
    }

    #[test]
    fn a_count_names_how_many_are_on_only_when_some_are_off() {
        assert_eq!(enabled_summary(0, 0, "使う"), "なし");
        assert_eq!(enabled_summary(3, 3, "使う"), "3 件");
        assert_eq!(enabled_summary(3, 1, "使う"), "3 件（使うのは 1 件）");
    }

    #[test]
    fn one_line_joins_words_with_single_spaces() {
        assert_eq!(one_line("  q7 \n\t k9 "), "q7 k9");
    }

    #[test]
    fn a_relative_due_date_says_expired_only_on_the_day_itself() {
        let mut store = crate::Store::open_in_memory().unwrap();
        let mut task = store.create_task(None, &TaskDraft::titled("q8")).unwrap();
        for (due, ending) in [("2026-11-26", ""), ("2026-11-27 09:00", "（期限切れ）")] {
            task.due = Some(due.into());
            let text = format_due(None, due, "2026-11-27", DueFormat::Relative);
            assert_eq!(
                due_look(&task, "2026-11-27 10:00", DueFormat::Relative),
                (format!("{text}{ending}"), DueTone::Late),
                "{due}"
            );
        }
    }

    #[test]
    fn a_file_takes_the_icon_of_its_extension() {
        for (name, icon) in [
            ("q7xk2mvp.PNG", "file-image"),
            ("q7xk2mvp.jpg", "file-image"),
            ("q7xk2mvp.zip", "file-archive"),
            ("q7xk2mvp", "file"),
        ] {
            assert_eq!(file_icon(name), icon, "{name}");
        }
    }
}
