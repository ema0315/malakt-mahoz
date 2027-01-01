use malakt_words::{mark, say, tell};
use std::collections::HashMap;

use crate::model::{Id, Status, Task, Workspace};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StartBasis {
    Created,
    Assigned,
    InProcess,
    StartDate,
    PrOpened,
}

impl StartBasis {
    pub const ALL: [StartBasis; 5] = [
        StartBasis::Created,
        StartBasis::Assigned,
        StartBasis::InProcess,
        StartBasis::StartDate,
        StartBasis::PrOpened,
    ];

    pub fn code(self) -> &'static str {
        match self {
            StartBasis::Created => "created",
            StartBasis::Assigned => "assigned",
            StartBasis::InProcess => "in_process",
            StartBasis::StartDate => "start_date",
            StartBasis::PrOpened => "pr_opened",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|b| b.code() == s)
    }

    pub fn label(self) -> &'static str {
        match self {
            StartBasis::Created => say!("作った時"),
            StartBasis::Assigned => say!("担当が付いた時"),
            StartBasis::InProcess => say!("進行中にした時"),
            StartBasis::StartDate => say!("開始日"),
            StartBasis::PrOpened => say!("PR を作った時"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EndBasis {
    Completed,
    SelfDone,
    PrReviewed,
    PrMerged,
}

impl EndBasis {
    pub const ALL: [EndBasis; 4] = [
        EndBasis::Completed,
        EndBasis::SelfDone,
        EndBasis::PrReviewed,
        EndBasis::PrMerged,
    ];

    pub fn code(self) -> &'static str {
        match self {
            EndBasis::Completed => "completed",
            EndBasis::SelfDone => "self_done",
            EndBasis::PrReviewed => "pr_reviewed",
            EndBasis::PrMerged => "pr_merged",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|b| b.code() == s)
    }

    pub fn label(self) -> &'static str {
        match self {
            EndBasis::Completed => say!("完了にした時"),
            EndBasis::SelfDone => say!("自分の分を完了にした時"),
            EndBasis::PrReviewed => say!("PR の 1 回目のレビュー"),
            EndBasis::PrMerged => say!("PR をマージした時"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Basis {
    pub start: StartBasis,
    pub end: EndBasis,
}

impl Default for Basis {
    fn default() -> Self {
        Basis::STANDARD
    }
}

impl Basis {
    pub const STANDARD: Basis = Basis::new(StartBasis::Created, EndBasis::SelfDone);

    pub const fn new(start: StartBasis, end: EndBasis) -> Self {
        Basis { start, end }
    }

    pub fn code(&self) -> String {
        format!("{}>{}", self.start.code(), self.end.code())
    }

    pub fn parse(s: &str) -> Option<Self> {
        let (start, end) = s.trim().split_once('>')?;
        Some(Basis {
            start: StartBasis::parse(start.trim())?,
            end: EndBasis::parse(end.trim())?,
        })
    }

    pub fn label(&self) -> String {
        format!("{} → {}", self.start.label(), self.end.label())
    }

    pub fn uses_pr(&self) -> bool {
        self.start == StartBasis::PrOpened
            || matches!(self.end, EndBasis::PrReviewed | EndBasis::PrMerged)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct PrTimes {
    pub url: String,
    pub opened: i64,
    #[serde(default)]
    pub reviewed: Option<i64>,
    #[serde(default)]
    pub merged: Option<i64>,
    pub checked: i64,
}

impl PrTimes {
    pub fn settled(&self) -> bool {
        self.merged.is_some()
    }
}

impl serde::Serialize for Basis {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(&self.code())
    }
}

impl<'de> serde::Deserialize<'de> for Basis {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        Basis::parse(&text).ok_or_else(|| {
            serde::de::Error::custom(say!("所要時間の基準が読めません: {text}", text))
        })
    }
}

pub const BASIS_SETTING: &str = "timing.basis";

pub fn resolve(task: Option<Basis>, workspace: Option<Basis>, standard: Basis) -> Basis {
    task.or(workspace).unwrap_or(standard)
}

pub fn basis_of(task: &Task, workspaces: &[crate::model::Workspace], standard: Basis) -> Basis {
    let workspace = task
        .workspace_id
        .as_deref()
        .and_then(|id| workspace_basis(workspaces, id));
    resolve(task.time_basis, workspace, standard)
}

pub fn workspace_basis(workspaces: &[crate::model::Workspace], id: &str) -> Option<Basis> {
    let mut at = Some(id);
    for _ in 0..=workspaces.len() {
        let w = workspaces.iter().find(|w| Some(w.id.as_str()) == at)?;
        if w.time_basis.is_some() {
            return w.time_basis;
        }
        at = w.parent_id.as_deref();
    }
    None
}

pub const PR_REFRESH_MS: i64 = 60 * 60 * 1000;
pub const PR_AFTER_DONE_MS: i64 = 7 * 24 * 60 * 60 * 1000;
pub const PR_MAX_READS: usize = 30;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrJob {
    Read { id: Id, url: String },
    Clear { id: Id },
}

pub fn pr_url(task: &Task) -> Option<String> {
    task.urls
        .iter()
        .map(String::as_str)
        .chain([task.title.as_str(), task.description.as_str()])
        .find_map(find_pr)
}

fn find_pr(text: &str) -> Option<String> {
    const HOST: &str = "https://github.com/";
    let mut rest = text;
    while let Some(at) = rest.find(HOST) {
        let candidate = &rest[at..];
        let end = candidate
            .find(|c: char| !c.is_ascii_graphic() || "<>\"'()[]{}`".contains(c))
            .unwrap_or(candidate.len());
        let path = candidate[HOST.len()..end]
            .split(['?', '#'])
            .next()
            .unwrap_or("");
        let parts: Vec<&str> = path.split('/').collect();
        if let [owner, repo, "pull", number, ..] = parts.as_slice() {
            let name = |s: &str| {
                !s.is_empty()
                    && s.chars()
                        .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
            };
            if name(owner) && name(repo) && number.parse::<u64>().is_ok() {
                return Some(format!("{HOST}{owner}/{repo}/pull/{number}"));
            }
        }
        rest = &candidate[end.max(HOST.len())..];
    }
    None
}

impl crate::Store {
    pub fn pr_jobs(&self, now: i64, force: Option<&str>) -> crate::Result<Vec<PrJob>> {
        if !self.uses_pr_basis()? {
            return Ok(Vec::new());
        }
        Ok(pr_jobs(
            &self.all_tasks()?,
            &self.workspaces()?,
            self.time_basis_standard()?,
            now,
            force,
        ))
    }
}

pub fn pr_jobs<T: std::borrow::Borrow<Task>>(
    tasks: &[T],
    workspaces: &[crate::model::Workspace],
    standard: Basis,
    now: i64,
    force: Option<&str>,
) -> Vec<PrJob> {
    let mut clears = Vec::new();
    let mut reads: Vec<(u8, i64, Id, String)> = Vec::new();
    for task in tasks.iter().map(std::borrow::Borrow::borrow) {
        if task.status == Status::Cancelled || !basis_of(task, workspaces, standard).uses_pr() {
            continue;
        }
        let forced = force == Some(task.id.as_str());
        let Some(url) = pr_url(task) else {
            if task.pr.is_some() {
                clears.push(PrJob::Clear {
                    id: task.id.clone(),
                });
            }
            continue;
        };
        let rank = match &task.pr {
            _ if forced => 0,
            Some(pr) if pr.url == url => {
                let watching = task.status.is_open()
                    || task
                        .completed_at
                        .is_some_and(|done| pr.checked < done + PR_AFTER_DONE_MS);
                if pr.settled() || !watching || now - pr.checked < PR_REFRESH_MS {
                    continue;
                }
                2
            }
            _ => 1,
        };
        let checked = task.pr.as_ref().map_or(i64::MIN, |pr| pr.checked);
        reads.push((rank, checked, task.id.clone(), url));
    }
    reads.sort_by_key(|r| (r.0, r.1));
    clears
        .into_iter()
        .chain(
            reads
                .into_iter()
                .take(PR_MAX_READS)
                .map(|(_, _, id, url)| PrJob::Read { id, url }),
        )
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: i64,
    pub end: i64,
    pub running: bool,
    pub from: StartBasis,
    pub to: EndBasis,
}

impl Span {
    pub fn ms(&self) -> i64 {
        self.end - self.start
    }

    pub fn text(&self) -> String {
        if self.running {
            format!("{} →", short_time(self.start))
        } else {
            format!("{} → {}", short_time(self.start), short_time(self.end))
        }
    }

    pub fn tip(&self) -> String {
        format!(
            "{}\n{}",
            self.text(),
            Basis::new(self.from, self.to).label()
        )
    }
}

pub fn short_time(ms: i64) -> String {
    crate::view::format_datetime(ms)
        .get(5..)
        .unwrap_or_default()
        .to_owned()
}

pub fn pr_text(task: &Task, name: &dyn Fn(&str) -> String) -> String {
    let Some(url) = pr_url(task) else {
        return say!("PR のリンクなし").into();
    };
    let name = name(&url);
    let Some(pr) = task.pr.as_ref().filter(|pr| pr.url == url) else {
        return say!("{name}　読み込み中", name);
    };
    let at = |ms: Option<i64>| ms.map_or_else(|| "—".to_owned(), short_time);
    say!(
        "{name}　作成 {opened}・レビュー {reviewed}・マージ {merged}",
        name,
        opened = at(Some(pr.opened)),
        reviewed = at(pr.reviewed),
        merged = at(pr.merged)
    )
}

pub fn diff_text(task: &Task, span: &Span) -> Option<(String, bool)> {
    let diff = span.ms() - task.estimate?.total_ms();
    let over = diff > 0;
    let text = crate::estimate::elapsed_label(diff.abs());
    Some((format!("{}{text}", if over { "+" } else { "−" }), over))
}

fn start_date_ms(when: &str) -> Option<i64> {
    use chrono::TimeZone;
    let date = chrono::NaiveDate::parse_from_str(crate::date_of(when), "%Y-%m-%d").ok()?;
    let (h, m) = crate::time_of(when)
        .and_then(crate::when::parse_time)
        .unwrap_or((0, 0));
    let at = date.and_hms_opt(h, m, 0)?;
    chrono::Local
        .from_local_datetime(&at)
        .earliest()
        .map(|t| t.timestamp_millis())
}

pub fn pr_of(task: &Task) -> Option<&PrTimes> {
    let pr = task.pr.as_ref()?;
    (pr_url(task).as_deref() == Some(pr.url.as_str())).then_some(pr)
}

fn start_of(task: &Task, basis: StartBasis) -> Option<i64> {
    match basis {
        StartBasis::Created => Some(task.created_at),
        StartBasis::Assigned => task.assigned_at,
        StartBasis::InProcess => task.started_at,
        StartBasis::StartDate => task.start.as_deref().and_then(start_date_ms),
        StartBasis::PrOpened => pr_of(task).map(|pr| pr.opened),
    }
}

fn end_of(task: &Task, basis: EndBasis, self_id: Option<&str>) -> Option<(i64, EndBasis)> {
    let pr = match basis {
        EndBasis::PrReviewed => pr_of(task).and_then(|pr| pr.reviewed),
        EndBasis::PrMerged => pr_of(task).and_then(|pr| pr.merged),
        EndBasis::Completed | EndBasis::SelfDone => {
            return own_end_of(task, basis, self_id).map(|at| (at, basis))
        }
    };
    match pr {
        Some(at) => Some((at, basis)),
        None => own_end_of(task, EndBasis::Completed, self_id).map(|at| (at, EndBasis::Completed)),
    }
}

fn own_end_of(task: &Task, basis: EndBasis, self_id: Option<&str>) -> Option<i64> {
    let completed = (task.status == Status::Completed)
        .then_some(task.completed_at)
        .flatten();
    match basis {
        EndBasis::Completed => completed,
        EndBasis::SelfDone => match self_id.filter(|me| task.roles_of(me).is_some()) {
            Some(me) => {
                let i = task.assignee_ids.iter().position(|id| id == me)?;
                task.assignee_done.get(i).copied().flatten().or(completed)
            }
            None => completed,
        },
        EndBasis::PrReviewed | EndBasis::PrMerged => None,
    }
}

pub fn span(task: &Task, basis: Basis, self_id: Option<&str>, now: i64) -> Option<Span> {
    if task.status == Status::Cancelled {
        return None;
    }
    let chosen = start_of(task, basis.start);
    match end_of(task, basis.end, self_id) {
        Some((end, to)) => {
            let (from, start) = match chosen {
                Some(at) => (basis.start, at),
                None => [
                    StartBasis::InProcess,
                    StartBasis::Assigned,
                    StartBasis::Created,
                ]
                .into_iter()
                .find_map(|b| start_of(task, b).map(|at| (b, at)))?,
            };
            (start <= end).then_some(Span {
                start,
                end,
                running: false,
                from,
                to,
            })
        }
        None => {
            let start = chosen?;
            (task.status.is_open() && start <= now).then_some(Span {
                start,
                end: now,
                running: true,
                from: basis.start,
                to: basis.end,
            })
        }
    }
}

pub fn over_estimate(task: &Task, span: Option<Span>) -> bool {
    match (task.estimate, span) {
        (Some(est), Some(span)) => span.ms() > est.total_ms(),
        _ => false,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Stats {
    pub done: usize,
    pub total_ms: i64,
    pub mean_ms: Option<i64>,
    pub median_ms: Option<i64>,
    pub longest_ms: Option<i64>,
    pub estimated: usize,
    pub within: usize,
    pub estimated_ms: i64,
    pub estimated_actual_ms: i64,
    pub open: usize,
    pub open_estimated: usize,
    pub open_estimate_ms: i64,
    pub open_over: usize,
}

impl Stats {
    pub fn within_percent(&self) -> Option<u32> {
        (self.estimated > 0).then(|| (self.within * 100 / self.estimated) as u32)
    }

    pub fn actual_percent(&self) -> Option<u32> {
        (self.estimated_ms > 0)
            .then(|| (self.estimated_actual_ms as i128 * 100 / self.estimated_ms as i128) as u32)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Item<'a> {
    pub task: &'a Task,
    pub basis: Basis,
}

pub fn stats(items: &[Item<'_>], self_id: Option<&str>, now: i64, since: Option<i64>) -> Stats {
    let mut out = Stats::default();
    let mut spans: Vec<i64> = Vec::new();
    for item in items {
        let task = item.task;
        if task.status == Status::Cancelled {
            continue;
        }
        let span = span(task, item.basis, self_id, now);
        let ended = span.filter(|s| !s.running);
        match ended {
            Some(s) => {
                if since.is_some_and(|since| s.end < since) {
                    continue;
                }
                out.done += 1;
                spans.push(s.ms());
                if let Some(est) = task.estimate {
                    out.estimated += 1;
                    out.estimated_ms += est.total_ms();
                    out.estimated_actual_ms += s.ms();
                    if s.ms() <= est.total_ms() {
                        out.within += 1;
                    }
                }
            }
            None if task.status.is_open() => {
                out.open += 1;
                if let Some(est) = task.estimate {
                    out.open_estimated += 1;
                    out.open_estimate_ms += est.total_ms();
                }
                if over_estimate(task, span) {
                    out.open_over += 1;
                }
            }
            None => {}
        }
    }
    out.total_ms = spans.iter().sum();
    if !spans.is_empty() {
        spans.sort_unstable();
        out.mean_ms = Some(out.total_ms / spans.len() as i64);
        let mid = spans.len() / 2;
        out.median_ms = Some(if spans.len().is_multiple_of(2) {
            (spans[mid - 1] + spans[mid]) / 2
        } else {
            spans[mid]
        });
        out.longest_ms = spans.last().copied();
    }
    out
}

pub fn stats_by_person(
    items: &[Item<'_>],
    self_id: Option<&str>,
    now: i64,
    since: Option<i64>,
) -> Vec<(Option<Id>, Stats)> {
    let mut groups: HashMap<Option<&str>, Vec<Item<'_>>> = HashMap::new();
    for item in items {
        if item.task.assignee_ids.is_empty() {
            groups.entry(None).or_default().push(*item);
        }
        for id in &item.task.assignee_ids {
            groups.entry(Some(id.as_str())).or_default().push(*item);
        }
    }
    let mut out: Vec<(Option<Id>, Stats)> = groups
        .into_iter()
        .map(|(id, items)| (id.map(str::to_owned), stats(&items, self_id, now, since)))
        .filter(|(_, s)| s.done > 0 || s.open > 0)
        .collect();
    out.sort_by(|a, b| match (&a.0, &b.0) {
        (None, None) => std::cmp::Ordering::Equal,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (Some(_), None) => std::cmp::Ordering::Less,
        (Some(x), Some(y)) => x.cmp(y),
    });
    out
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Bar {
    pub label: String,
    pub within: usize,
    pub over: usize,
    pub unestimated: usize,
}

impl Bar {
    pub fn total(&self) -> usize {
        self.within + self.over + self.unestimated
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Charts {
    pub trend: Vec<Bar>,
    pub spread: Vec<Bar>,
    pub ratio: Vec<Bar>,
}

const SPREAD: [(i64, &str); 7] = [
    (HOUR, mark!("〜1時間")),
    (4 * HOUR, mark!("〜4時間")),
    (DAY, mark!("〜1日")),
    (3 * DAY, mark!("〜3日")),
    (7 * DAY, mark!("〜1週間")),
    (30 * DAY, mark!("〜1か月")),
    (i64::MAX, mark!("1か月〜")),
];

const RATIO: [(i64, &str); 7] = [
    (50, mark!("〜50%")),
    (80, mark!("〜80%")),
    (100, mark!("〜100%")),
    (125, mark!("〜125%")),
    (150, mark!("〜150%")),
    (200, mark!("〜200%")),
    (i64::MAX, mark!("200%〜")),
];

const HOUR: i64 = 60 * 60 * 1000;
const DAY: i64 = 24 * HOUR;

enum Step {
    Day(usize),
    Week(usize),
    Month(usize),
    Year(usize),
}

fn local_date(ms: i64) -> Option<chrono::NaiveDate> {
    use chrono::TimeZone;
    chrono::Local
        .timestamp_millis_opt(ms)
        .single()
        .map(|t| t.date_naive())
}

fn months_between(a: chrono::NaiveDate, b: chrono::NaiveDate) -> i64 {
    use chrono::Datelike;
    (b.year() as i64 - a.year() as i64) * 12 + b.month() as i64 - a.month() as i64
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WeekStart {
    #[default]
    Rolling,
    Monday,
    Sunday,
}

impl WeekStart {
    pub const ALL: [WeekStart; 3] = [WeekStart::Rolling, WeekStart::Monday, WeekStart::Sunday];

    pub fn key(self) -> &'static str {
        match self {
            WeekStart::Rolling => "rolling",
            WeekStart::Monday => "monday",
            WeekStart::Sunday => "sunday",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|w| w.key() == s)
    }

    pub fn label(self) -> &'static str {
        match self {
            WeekStart::Rolling => say!("直近 7 日"),
            WeekStart::Monday => say!("月曜"),
            WeekStart::Sunday => say!("日曜"),
        }
    }

    fn start_of(self, date: chrono::NaiveDate, today: chrono::NaiveDate) -> chrono::NaiveDate {
        use chrono::Datelike;
        match self {
            WeekStart::Rolling => {
                let weeks = (today - date).num_days().div_euclid(7);
                today - chrono::Duration::days(weeks * 7 + 6)
            }
            WeekStart::Monday => {
                date - chrono::Duration::days(i64::from(date.weekday().num_days_from_monday()))
            }
            WeekStart::Sunday => {
                date - chrono::Duration::days(i64::from(date.weekday().num_days_from_sunday()))
            }
        }
    }
}

pub fn charts(items: &[Item<'_>], self_id: Option<&str>, now: i64, period: Period) -> Charts {
    charts_with(items, self_id, now, period, WeekStart::Rolling)
}

pub fn charts_with(
    items: &[Item<'_>],
    self_id: Option<&str>,
    now: i64,
    period: Period,
    week: WeekStart,
) -> Charts {
    use chrono::Datelike;
    let since = period.since(now);
    let mut done: Vec<(&Task, Span)> = Vec::new();
    for item in items {
        if item.task.status == Status::Cancelled {
            continue;
        }
        if let Some(s) = span(item.task, item.basis, self_id, now).filter(|s| !s.running) {
            if since.is_none_or(|since| s.end >= since) {
                done.push((item.task, s));
            }
        }
    }
    let Some(today) = local_date(now) else {
        return Charts::default();
    };
    let fits = |task: &Task, s: &Span| task.estimate.map(|e| s.ms() <= e.total_ms());
    let add = |bar: &mut Bar, fit: Option<bool>| match fit {
        Some(true) => bar.within += 1,
        Some(false) => bar.over += 1,
        None => bar.unestimated += 1,
    };

    let first = done
        .iter()
        .filter_map(|(_, s)| local_date(s.end))
        .min()
        .unwrap_or(today);
    let step = match period {
        Period::Week => Step::Day(7),
        Period::Month => Step::Day(30),
        Period::Quarter => Step::Week(13),
        Period::Year => Step::Month(12),
        Period::All => {
            let months = months_between(first, today) + 1;
            if months > 24 {
                Step::Year((today.year() - first.year()) as usize + 1)
            } else {
                Step::Month(months.max(1) as usize)
            }
        }
    };
    let (count, label): (usize, Box<dyn Fn(usize) -> String>) = match step {
        Step::Day(n) => (
            n,
            Box::new(move |i| {
                let d = today - chrono::Days::new((n - 1 - i) as u64);
                format!("{}/{}", d.month(), d.day())
            }),
        ),
        Step::Week(n) => (
            n,
            Box::new(move |i| {
                let d = week.start_of(today, today) - chrono::Days::new(((n - 1 - i) * 7) as u64);
                say!("{m}/{d}〜", m = d.month(), d = d.day())
            }),
        ),
        Step::Month(n) => (
            n,
            Box::new(move |i| {
                let d = today
                    .with_day(1)
                    .and_then(|d| d.checked_sub_months(chrono::Months::new((n - 1 - i) as u32)))
                    .unwrap_or(today);
                if d.month() == 1 || i == 0 {
                    format!("{}/{}", d.year(), d.month())
                } else {
                    crate::calendar::month_name(d.month()).to_owned()
                }
            }),
        ),
        Step::Year(n) => (
            n,
            Box::new(move |i| format!("{}", today.year() - (n - 1 - i) as i32)),
        ),
    };
    let mut trend: Vec<Bar> = (0..count)
        .map(|i| Bar {
            label: label(i),
            ..Bar::default()
        })
        .collect();
    for (task, s) in &done {
        let Some(date) = local_date(s.end) else {
            continue;
        };
        let back = match step {
            Step::Day(_) => (today - date).num_days(),
            Step::Week(_) => {
                (week.start_of(today, today) - week.start_of(date, today)).num_days() / 7
            }
            Step::Month(_) => months_between(date, today),
            Step::Year(_) => (today.year() - date.year()) as i64,
        };
        if back < 0 || back as usize >= count {
            continue;
        }
        add(&mut trend[count - 1 - back as usize], fits(task, s));
    }

    let mut spread: Vec<Bar> = SPREAD
        .iter()
        .map(|(_, l)| Bar {
            label: tell(l).into(),
            ..Bar::default()
        })
        .collect();
    let mut ratio: Vec<Bar> = RATIO
        .iter()
        .map(|(_, l)| Bar {
            label: tell(l).into(),
            ..Bar::default()
        })
        .collect();
    for (task, s) in &done {
        let ix = SPREAD
            .iter()
            .position(|(max, _)| s.ms() < *max)
            .unwrap_or(0);
        add(&mut spread[ix], fits(task, s));
        if let Some(est) = task.estimate.filter(|e| e.total_ms() > 0) {
            let percent = (s.ms() as i128 * 100 / est.total_ms() as i128) as i64;
            let ix = RATIO
                .iter()
                .position(|(max, _)| percent <= *max)
                .unwrap_or(0);
            add(&mut ratio[ix], Some(percent <= 100));
        }
    }
    Charts {
        trend,
        spread,
        ratio,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Period {
    Week,
    #[default]
    Month,
    Quarter,
    Year,
    All,
}

impl Period {
    pub const ALL: [Period; 5] = [
        Period::Week,
        Period::Month,
        Period::Quarter,
        Period::Year,
        Period::All,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Period::Week => say!("7 日"),
            Period::Month => say!("30 日"),
            Period::Quarter => say!("90 日"),
            Period::Year => say!("1 年"),
            Period::All => say!("すべて"),
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Period::Week => "week",
            Period::Month => "month",
            Period::Quarter => "quarter",
            Period::Year => "year",
            Period::All => "all",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.key() == s)
    }

    pub fn since(self, now: i64) -> Option<i64> {
        const DAY: i64 = 24 * 60 * 60 * 1000;
        let days = match self {
            Period::Week => 7,
            Period::Month => 30,
            Period::Quarter => 90,
            Period::Year => 365,
            Period::All => return None,
        };
        Some(now - days * DAY)
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Report {
    pub total: Stats,
    pub people: Vec<(String, Stats)>,
    pub groups: Vec<(String, Stats)>,
    pub charts: Charts,
}

#[derive(Debug, Clone, Copy)]
pub struct Survey<'a> {
    pub scope: Option<&'a str>,
    pub workspaces: &'a [Workspace],
    pub standard: Basis,
    pub me: Option<&'a str>,
    pub now: i64,
    pub period: Period,
    pub week: WeekStart,
}

pub fn report<T: std::borrow::Borrow<Task>>(
    tasks: &[T],
    survey: &Survey<'_>,
    name: &dyn Fn(&str) -> String,
) -> Report {
    let Survey {
        scope,
        workspaces,
        me,
        now,
        ..
    } = *survey;
    let since = survey.period.since(now);
    let items: Vec<Item> = tasks
        .iter()
        .map(|task| Item {
            task: task.borrow(),
            basis: basis_of(task.borrow(), workspaces, survey.standard),
        })
        .collect();
    let people = stats_by_person(&items, me, now, since)
        .into_iter()
        .map(|(id, stats)| {
            (
                id.map_or_else(|| say!("担当なし").into(), |id| name(&id)),
                stats,
            )
        })
        .collect();
    let mut children: Vec<&Workspace> = workspaces
        .iter()
        .filter(|w| w.parent_id.as_deref() == scope)
        .collect();
    children.sort_by_key(|w| (w.position, w.id.clone()));
    let group_of = |task: &Task| -> Option<usize> {
        let mut at = task.workspace_id.as_deref();
        for _ in 0..=workspaces.len() {
            let w = workspaces.iter().find(|w| Some(w.id.as_str()) == at)?;
            if w.parent_id.as_deref() == scope {
                return children.iter().position(|c| c.id == w.id);
            }
            at = w.parent_id.as_deref();
        }
        None
    };
    let mut grouped: HashMap<Option<usize>, Vec<Item>> = HashMap::new();
    for item in &items {
        grouped.entry(group_of(item.task)).or_default().push(*item);
    }
    let mut groups: Vec<(String, Stats)> = Vec::new();
    for (i, w) in children.iter().enumerate() {
        if let Some(items) = grouped.get(&Some(i)) {
            groups.push((w.name.clone(), stats(items, me, now, since)));
        }
    }
    if !groups.is_empty() {
        if let Some(items) = grouped.get(&None) {
            let name = if scope.is_some() {
                say!("このワークスペース")
            } else {
                say!("未所属")
            };
            groups.push((name.to_owned(), stats(items, me, now, since)));
        }
    }
    groups.retain(|(_, s)| s.done > 0 || s.open > 0);
    Report {
        total: stats(&items, me, now, since),
        people,
        groups,
        charts: charts_with(&items, me, now, survey.period, survey.week),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::estimate::Estimate;
    use crate::model::Roles;

    const H: i64 = 60 * 60 * 1000;

    const IN_PROCESS: Basis = Basis::new(StartBasis::InProcess, EndBasis::Completed);

    fn task(status: Status) -> Task {
        Task {
            id: "t".into(),
            workspace_id: None,
            title: "t".into(),
            description: String::new(),
            status,
            priority: 0,
            start: None,
            due: None,
            percent: 0,
            parent_id: None,
            assignee_ids: Vec::new(),
            assignee_roles: Vec::new(),
            assignee_done: Vec::new(),
            categories: Vec::new(),
            urls: Vec::new(),
            linked_workspace_ids: Vec::new(),
            position: 0,
            created_at: 0,
            updated_at: 0,
            completed_at: None,
            created_by: crate::Actor::Me,
            updated_by: crate::Actor::Me,
            estimate: None,
            time_basis: None,
            started_at: None,
            assigned_at: None,
            pr: None,
            comments: Default::default(),
        }
    }

    fn done(start: Option<i64>, end: i64) -> Task {
        let mut t = task(Status::Completed);
        t.started_at = start;
        t.completed_at = Some(end);
        t
    }

    #[test]
    fn 基準は保存した形と往復する() {
        for start in StartBasis::ALL {
            for end in EndBasis::ALL {
                let b = Basis::new(start, end);
                assert_eq!(Basis::parse(&b.code()), Some(b));
            }
        }
        assert_eq!(IN_PROCESS.code(), "in_process>completed");
        assert_eq!(Basis::parse("x>completed"), None);
        assert_eq!(Basis::parse("created"), None);
        assert_eq!(IN_PROCESS.label(), "進行中にした時 → 完了にした時");
        assert_eq!(Basis::default(), Basis::STANDARD);
        assert_eq!(Basis::default().code(), "created>self_done");
        assert_eq!(
            Basis::default().label(),
            "作った時 → 自分の分を完了にした時"
        );
        let json =
            serde_json::to_string(&Basis::new(StartBasis::Created, EndBasis::SelfDone)).unwrap();
        assert_eq!(json, "\"created>self_done\"");
        assert!(serde_json::from_str::<Basis>("\"a>b\"").is_err());
    }

    #[test]
    fn タスク_ワークスペース_全体の順に決まる() {
        let a = Basis::new(StartBasis::Created, EndBasis::Completed);
        let b = Basis::new(StartBasis::Assigned, EndBasis::Completed);
        let c = IN_PROCESS;
        assert_eq!(resolve(Some(a), Some(b), c), a);
        assert_eq!(resolve(None, Some(b), c), b);
        assert_eq!(resolve(None, None, c), c);
    }

    #[test]
    fn 進行中から完了までを数える() {
        let t = done(Some(2 * H), 5 * H);
        let s = span(&t, IN_PROCESS, None, 100 * H).unwrap();
        assert_eq!(
            (s.ms(), s.running, s.from),
            (3 * H, false, StartBasis::InProcess)
        );
    }

    #[test]
    fn 進行中にしないで完了したら_担当が付いた時か作った時から() {
        let mut t = done(None, 5 * H);
        t.created_at = H;
        assert_eq!(
            span(&t, IN_PROCESS, None, 0).map(|s| (s.ms(), s.from)),
            Some((4 * H, StartBasis::Created))
        );
        t.assigned_at = Some(3 * H);
        assert_eq!(
            span(&t, IN_PROCESS, None, 0).map(|s| (s.ms(), s.from)),
            Some((2 * H, StartBasis::Assigned))
        );
    }

    #[test]
    fn 作った時や担当が付いた時を選べる() {
        let mut t = done(Some(4 * H), 6 * H);
        t.created_at = H;
        t.assigned_at = Some(2 * H);
        let of = |start| {
            span(&t, Basis::new(start, EndBasis::Completed), None, 0)
                .unwrap()
                .ms()
        };
        assert_eq!(of(StartBasis::Created), 5 * H);
        assert_eq!(of(StartBasis::Assigned), 4 * H);
        assert_eq!(of(StartBasis::InProcess), 2 * H);
    }

    #[test]
    fn 開始日から数える() {
        let mut t = task(Status::Completed);
        t.start = Some("2026-11-01 09:00".into());
        let start = start_date_ms("2026-11-01 09:00").unwrap();
        t.completed_at = Some(start + 3 * H);
        let b = Basis::new(StartBasis::StartDate, EndBasis::Completed);
        assert_eq!(span(&t, b, None, 0).unwrap().ms(), 3 * H);
        assert_eq!(
            start_date_ms("2026-11-01").unwrap() + 9 * H,
            start_date_ms("2026-11-01 09:00").unwrap()
        );
        t.start = Some("2026-12-01".into());
        assert_eq!(span(&t, b, None, 0), None);
    }

    #[test]
    fn 終わっていなければ今までの経過で_始まっていなければ出さない() {
        let mut t = task(Status::InProcess);
        t.started_at = Some(H);
        let s = span(&t, IN_PROCESS, None, 4 * H).unwrap();
        assert_eq!((s.ms(), s.running), (3 * H, true));
        let mut t = task(Status::NeedsAction);
        t.created_at = H;
        assert_eq!(span(&t, IN_PROCESS, None, 4 * H), None);
        let created = Basis::new(StartBasis::Created, EndBasis::Completed);
        assert_eq!(span(&t, created, None, 4 * H).unwrap().ms(), 3 * H);
        let mut t = done(Some(H), 2 * H);
        t.status = Status::Cancelled;
        assert_eq!(span(&t, IN_PROCESS, None, 4 * H), None);
    }

    #[test]
    fn prのリンクを探す() {
        let mut t = task(Status::InProcess);
        t.description = "レビュー待ち（https://github.com/o/r.js/pull/12/files?x=1）".into();
        assert_eq!(
            pr_url(&t).as_deref(),
            Some("https://github.com/o/r.js/pull/12")
        );
        t.urls = vec![
            "https://github.com/o/r/issues/3".into(),
            "https://github.com/a/b/pull/7".into(),
        ];
        assert_eq!(pr_url(&t).as_deref(), Some("https://github.com/a/b/pull/7"));
        t.urls.clear();
        t.description = "https://github.com/o/r/pull/x".into();
        assert_eq!(pr_url(&t), None);
    }

    #[test]
    fn prの時刻を読むタスクを選ぶ() {
        let pr_basis = Some(Basis::new(StartBasis::PrOpened, EndBasis::PrMerged));
        let url = "https://github.com/o/r/pull/1";
        let with = |id: &str, basis: Option<Basis>, pr: Option<PrTimes>| {
            let mut t = task(Status::InProcess);
            t.id = id.into();
            t.time_basis = basis;
            t.urls = vec![url.into()];
            t.pr = pr;
            t
        };
        let times = |checked: i64, merged: Option<i64>| PrTimes {
            url: url.into(),
            opened: 0,
            reviewed: None,
            merged,
            checked,
        };
        let now = 10 * PR_REFRESH_MS;
        let mut gone = with("gone", pr_basis, Some(times(now, None)));
        gone.urls.clear();
        let tasks = vec![
            with("plain", None, None),
            with("fresh", pr_basis, Some(times(now - 1, None))),
            with("stale", pr_basis, Some(times(now - PR_REFRESH_MS, None))),
            with("merged", pr_basis, Some(times(0, Some(1)))),
            with("new", pr_basis, None),
            gone,
        ];
        let read = |id: &str| PrJob::Read {
            id: id.into(),
            url: url.into(),
        };
        assert_eq!(
            pr_jobs(&tasks, &[], IN_PROCESS, now, None),
            vec![
                PrJob::Clear { id: "gone".into() },
                read("new"),
                read("stale")
            ]
        );
        assert_eq!(
            pr_jobs(&tasks, &[], IN_PROCESS, now, Some("merged"))[1],
            read("merged")
        );
        let all = pr_jobs(
            &tasks,
            &[],
            Basis::new(StartBasis::PrOpened, EndBasis::PrMerged),
            now,
            None,
        );
        assert!(all.contains(&read("plain")));
        let mut done = with("done", pr_basis, Some(times(now - PR_REFRESH_MS, None)));
        done.status = Status::Completed;
        done.completed_at = Some(now - PR_REFRESH_MS - PR_AFTER_DONE_MS - 1);
        assert!(pr_jobs(&[done.clone()], &[], IN_PROCESS, now, None).is_empty());
        done.completed_at = Some(now - PR_REFRESH_MS * 2);
        assert_eq!(
            pr_jobs(&[done], &[], IN_PROCESS, now, None),
            vec![read("done")]
        );
    }

    #[test]
    fn prの時刻から数える() {
        let mut t = task(Status::InProcess);
        t.created_at = 0;
        t.started_at = Some(H);
        let b = Basis::new(StartBasis::PrOpened, EndBasis::PrMerged);
        assert!(b.uses_pr());
        assert!(!IN_PROCESS.uses_pr());
        assert_eq!(span(&t, b, None, 10 * H), None);
        t.urls = vec!["https://github.com/o/r/pull/1".into()];
        t.pr = Some(PrTimes {
            url: "https://github.com/o/r/pull/1".into(),
            opened: 2 * H,
            reviewed: None,
            merged: None,
            checked: 3 * H,
        });
        let s = span(&t, b, None, 10 * H).unwrap();
        assert_eq!(
            (s.start, s.running, s.from, s.to),
            (2 * H, true, StartBasis::PrOpened, EndBasis::PrMerged)
        );
        t.pr.as_mut().unwrap().reviewed = Some(4 * H);
        t.pr.as_mut().unwrap().merged = Some(6 * H);
        let s = span(&t, b, None, 10 * H).unwrap();
        assert_eq!((s.ms(), s.running), (4 * H, false));
        let r = Basis::new(StartBasis::PrOpened, EndBasis::PrReviewed);
        assert_eq!(span(&t, r, None, 10 * H).unwrap().ms(), 2 * H);
        t.urls = vec!["https://github.com/o/r/pull/2".into()];
        assert_eq!(span(&t, b, None, 10 * H), None);
        t.urls = vec!["https://github.com/o/r/pull/1".into()];
        t.pr = None;
        t.status = Status::Completed;
        t.completed_at = Some(5 * H);
        let s = span(&t, b, None, 10 * H).unwrap();
        assert_eq!(
            (s.ms(), s.from, s.to),
            (4 * H, StartBasis::InProcess, EndBasis::Completed)
        );
        assert_eq!(b.code(), "pr_opened>pr_merged");
        assert_eq!(
            Basis::parse("created>pr_reviewed"),
            Some(Basis::new(StartBasis::Created, EndBasis::PrReviewed))
        );
    }

    #[test]
    fn 自分の分を完了にした時まで() {
        let mut t = task(Status::InProcess);
        t.started_at = Some(H);
        t.assignee_ids = vec!["me".into(), "you".into()];
        t.assignee_roles = vec![Roles::R; 2];
        t.assignee_done = vec![Some(3 * H), None];
        let b = Basis::new(StartBasis::InProcess, EndBasis::SelfDone);
        let s = span(&t, b, Some("me"), 10 * H).unwrap();
        assert_eq!((s.ms(), s.running), (2 * H, false));
        let s = span(&t, b, Some("other"), 10 * H).unwrap();
        assert!(s.running);
        t.status = Status::Completed;
        t.completed_at = Some(5 * H);
        assert_eq!(span(&t, b, Some("other"), 10 * H).unwrap().ms(), 4 * H);
    }

    #[test]
    fn 予想工数を超えたか() {
        let mut t = done(Some(0), 3 * H);
        let s = span(&t, IN_PROCESS, None, 0);
        assert!(!over_estimate(&t, s));
        t.estimate = Some(Estimate::new(0, 0, 2, 0));
        assert!(over_estimate(&t, s));
        t.estimate = Some(Estimate::new(0, 0, 3, 0));
        assert!(!over_estimate(&t, s));
    }

    #[test]
    fn 統計を出す() {
        let mut a = done(Some(0), 2 * H);
        a.estimate = Some(Estimate::new(0, 0, 3, 0));
        let mut b = done(Some(0), 4 * H);
        b.estimate = Some(Estimate::new(0, 0, 2, 0));
        let c = done(Some(0), 6 * H);
        let mut open = task(Status::InProcess);
        open.started_at = Some(0);
        open.estimate = Some(Estimate::new(0, 0, 1, 0));
        let mut waiting = task(Status::NeedsAction);
        waiting.estimate = Some(Estimate::new(0, 1, 0, 0));
        let mut cancelled = done(Some(0), H);
        cancelled.status = Status::Cancelled;
        let tasks = [a, b, c, open, waiting, cancelled];
        let items: Vec<Item> = tasks
            .iter()
            .map(|task| Item {
                task,
                basis: IN_PROCESS,
            })
            .collect();
        let s = stats(&items, None, 10 * H, None);
        assert_eq!(s.done, 3);
        assert_eq!(s.total_ms, 12 * H);
        assert_eq!(s.mean_ms, Some(4 * H));
        assert_eq!(s.median_ms, Some(4 * H));
        assert_eq!(s.longest_ms, Some(6 * H));
        assert_eq!((s.estimated, s.within), (2, 1));
        assert_eq!(s.within_percent(), Some(50));
        assert_eq!((s.estimated_ms, s.estimated_actual_ms), (5 * H, 6 * H));
        assert_eq!(s.actual_percent(), Some(120));
        assert_eq!((s.open, s.open_estimated), (2, 2));
        assert_eq!(s.open_estimate_ms, 25 * H);
        assert_eq!(s.open_over, 1);
        let s = stats(&items, None, 10 * H, Some(3 * H));
        assert_eq!(s.done, 2);
        assert_eq!(s.median_ms, Some(5 * H));
        let empty = stats(&[], None, 0, None);
        assert_eq!(
            (
                empty.mean_ms,
                empty.within_percent(),
                empty.actual_percent()
            ),
            (None, None, None)
        );
    }

    #[test]
    fn 担当者ごとの統計() {
        let mut a = done(Some(0), 2 * H);
        a.assignee_ids = vec!["p1".into(), "p2".into()];
        let mut b = done(Some(0), 4 * H);
        b.assignee_ids = vec!["p2".into()];
        let c = done(Some(0), H);
        let tasks = [a, b, c];
        let items: Vec<Item> = tasks
            .iter()
            .map(|task| Item {
                task,
                basis: IN_PROCESS,
            })
            .collect();
        let rows = stats_by_person(&items, None, 0, None);
        let summary: Vec<(Option<&str>, usize, i64)> = rows
            .iter()
            .map(|(id, s)| (id.as_deref(), s.done, s.total_ms))
            .collect();
        assert_eq!(
            summary,
            vec![(Some("p1"), 1, 2 * H), (Some("p2"), 2, 6 * H), (None, 1, H)]
        );
    }

    #[test]
    fn グラフ() {
        const D: i64 = 24 * H;
        let now = {
            use chrono::TimeZone;
            let noon = chrono::Local::now()
                .date_naive()
                .and_hms_opt(12, 0, 0)
                .unwrap();
            chrono::Local
                .from_local_datetime(&noon)
                .earliest()
                .unwrap()
                .timestamp_millis()
        };
        let mut a = done(Some(now - H), now - H / 2);
        a.estimate = Some(Estimate::new(0, 0, 1, 0));
        let mut b = done(Some(now - 5 * H), now);
        b.estimate = Some(Estimate::new(0, 0, 2, 0));
        let c = done(Some(now - 4 * D), now - 2 * D);
        let old = done(Some(now - 41 * D), now - 40 * D);
        let tasks = [a, b, c, old];
        let items: Vec<Item> = tasks
            .iter()
            .map(|task| Item {
                task,
                basis: IN_PROCESS,
            })
            .collect();
        let g = charts(&items, None, now, Period::Week);
        assert_eq!(g.trend.len(), 7);
        let last = g.trend.last().unwrap();
        assert_eq!((last.within, last.over, last.unestimated), (1, 1, 0));
        assert_eq!(g.trend[4].unestimated, 1);
        assert_eq!(g.trend.iter().map(Bar::total).sum::<usize>(), 3);
        let spread: Vec<usize> = g.spread.iter().map(Bar::total).collect();
        assert_eq!(spread, [1, 0, 1, 1, 0, 0, 0]);
        let ratio: Vec<(usize, usize)> = g.ratio.iter().map(|b| (b.within, b.over)).collect();
        assert_eq!(
            ratio,
            [(1, 0), (0, 0), (0, 0), (0, 0), (0, 0), (0, 0), (0, 1)]
        );
        let q = charts(&items, None, now, Period::Quarter);
        assert_eq!(q.trend.len(), 13);
        assert_eq!(q.trend.iter().map(Bar::total).sum::<usize>(), 4);
        assert_eq!(charts(&items, None, now, Period::Year).trend.len(), 12);
        let all = charts(&items, None, now, Period::All);
        assert!((2..=3).contains(&all.trend.len()));
        assert_eq!(all.trend.iter().map(Bar::total).sum::<usize>(), 4);
        assert!(charts(&[], None, now, Period::All).trend.len() == 1);
    }

    #[test]
    fn 週の区切り() {
        let d = |s: &str| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap();
        let today = d("2026-12-02");
        assert_eq!(WeekStart::Rolling.start_of(today, today), d("2026-11-26"));
        assert_eq!(
            WeekStart::Rolling.start_of(d("2026-11-26"), today),
            d("2026-11-26")
        );
        assert_eq!(
            WeekStart::Rolling.start_of(d("2026-11-25"), today),
            d("2026-11-19")
        );
        assert_eq!(WeekStart::Monday.start_of(today, today), d("2026-11-30"));
        assert_eq!(
            WeekStart::Monday.start_of(d("2026-11-29"), today),
            d("2026-11-23")
        );
        assert_eq!(WeekStart::Sunday.start_of(today, today), d("2026-11-29"));
        assert_eq!(
            WeekStart::Sunday.start_of(d("2026-11-28"), today),
            d("2026-11-22")
        );
        for w in WeekStart::ALL {
            assert_eq!(WeekStart::parse(w.key()), Some(w));
        }

        let now = {
            use chrono::TimeZone;
            let noon = chrono::Local::now()
                .date_naive()
                .and_hms_opt(12, 0, 0)
                .unwrap();
            chrono::Local
                .from_local_datetime(&noon)
                .earliest()
                .unwrap()
                .timestamp_millis()
        };
        let today = local_date(now).unwrap();
        let monday = WeekStart::Monday.start_of(today, today);
        const D: i64 = 24 * H;
        let back = (today - monday).num_days() + 1;
        let t = done(Some(now - back * D - H), now - back * D);
        let tasks = [t];
        let items: Vec<Item> = tasks
            .iter()
            .map(|task| Item {
                task,
                basis: IN_PROCESS,
            })
            .collect();
        let q = charts_with(&items, None, now, Period::Quarter, WeekStart::Monday);
        assert_eq!(q.trend.len(), 13);
        assert_eq!(q.trend[11].total(), 1);
        assert_eq!(q.trend[12].total(), 0);
        use chrono::Datelike;
        for (at, weeks) in [(0, 12), (11, 1)] {
            let day = monday - chrono::Days::new(7 * weeks);
            assert_eq!(
                q.trend[at].label,
                format!("{}/{}〜", day.month(), day.day())
            );
        }
        assert_eq!(
            q.trend[12].label,
            format!("{}/{}〜", monday.month(), monday.day())
        );
        let r = charts(&items, None, now, Period::Quarter);
        let start = today - chrono::Days::new(6);
        assert_eq!(
            r.trend[12].label,
            format!("{}/{}〜", start.month(), start.day())
        );
    }

    #[test]
    fn 期間() {
        assert_eq!(Period::All.since(100), None);
        assert_eq!(Period::Week.since(8 * 86_400_000), Some(86_400_000));
        for p in Period::ALL {
            assert_eq!(Period::parse(p.key()), Some(p));
        }
    }

    #[test]
    fn week_starts_and_periods_have_labels() {
        for w in WeekStart::ALL {
            assert_eq!(WeekStart::parse(w.key()), Some(w));
        }
        assert_eq!(
            WeekStart::ALL.map(WeekStart::label),
            ["直近 7 日", "月曜", "日曜"]
        );
        assert_eq!(
            Period::ALL.map(Period::label),
            ["7 日", "30 日", "90 日", "1 年", "すべて"]
        );
    }

    #[test]
    fn an_elapsed_time_reads_as_its_start_its_end_and_the_gap_to_the_estimate() {
        use chrono::TimeZone;
        let at = |h: u32| {
            chrono::Local
                .with_ymd_and_hms(2026, 11, 30, h, 0, 0)
                .unwrap()
                .timestamp_millis()
        };
        let mut t = done(Some(at(9)), at(11));
        t.estimate = Some(Estimate {
            hours: 1,
            ..Default::default()
        });
        let span = span(&t, IN_PROCESS, None, at(12)).unwrap();
        assert_eq!(span.text(), "11/30 09:00 → 11/30 11:00");
        assert_eq!(
            span.tip(),
            format!("11/30 09:00 → 11/30 11:00\n{}", IN_PROCESS.label())
        );
        assert_eq!(diff_text(&t, &span), Some(("+1時間".into(), true)));
        let running = Span {
            running: true,
            ..span
        };
        assert_eq!(running.text(), "11/30 09:00 →");
    }

    #[test]
    fn a_report_counts_the_people_and_the_workspaces_right_under_the_scope() {
        let mut store = crate::Store::open_in_memory().unwrap();
        let top = store.create_workspace(None, "k4vq").unwrap();
        let first = store.create_workspace(Some(&top.id), "h2vk").unwrap();
        let deep = store.create_workspace(Some(&first.id), "p7nw").unwrap();
        let person = store.create_person("m3xd", false).unwrap();
        for workspace in [&top.id, &deep.id] {
            let draft = crate::TaskDraft {
                assignee_ids: vec![person.id.clone()],
                ..crate::TaskDraft::titled("q8")
            };
            store.create_task(Some(workspace), &draft).unwrap();
        }
        let workspaces = store.workspaces().unwrap();
        let survey = Survey {
            scope: Some(&top.id),
            workspaces: &workspaces,
            standard: IN_PROCESS,
            me: None,
            now: crate::now_ms(),
            period: Period::Month,
            week: WeekStart::Rolling,
        };
        let tasks = store.listed_tasks(top.id.as_str()).unwrap();
        let report = report(&tasks, &survey, &|_| "m3xd".into());
        assert_eq!(report.total.open, 2);
        let names = |rows: &[(String, Stats)]| -> Vec<(String, usize)> {
            rows.iter().map(|(n, s)| (n.clone(), s.open)).collect()
        };
        assert_eq!(names(&report.people), [("m3xd".into(), 2)]);
        assert_eq!(
            names(&report.groups),
            [("h2vk".into(), 1), ("このワークスペース".into(), 1)]
        );
        assert_eq!(report.charts.trend.len(), 30);
    }

    #[test]
    fn the_pull_request_line_shows_when_each_step_happened() {
        let mut t = task(Status::InProcess);
        let text = |t: &Task| pr_text(t, &|_| "q7xk2m".into());
        assert_eq!(text(&t), "PR のリンクなし");
        t.urls = vec!["https://github.com/o/r/pull/1".into()];
        assert_eq!(text(&t), "q7xk2m　読み込み中");
        t.pr = Some(PrTimes {
            url: "https://github.com/o/r/pull/1".into(),
            opened: 2 * H,
            merged: Some(6 * H),
            ..Default::default()
        });
        let (opened, merged) = (short_time(2 * H), short_time(6 * H));
        assert_eq!(
            text(&t),
            format!("q7xk2m　作成 {opened}・レビュー —・マージ {merged}")
        );
    }
}
