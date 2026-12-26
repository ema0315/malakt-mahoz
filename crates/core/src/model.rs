use malakt_words::say;
use serde::{Deserialize, Serialize};

use crate::actor::Actor;
use crate::estimate::Estimate;
use crate::timing::Basis;

pub type Id = String;

pub fn new_id() -> Id {
    use std::sync::Mutex;
    static GENERATOR: Mutex<ulid::Generator> = Mutex::new(ulid::Generator::new());
    let mut generator = GENERATOR.lock().unwrap_or_else(|e| e.into_inner());
    generator
        .generate()
        .unwrap_or_else(|_| ulid::Ulid::new())
        .to_string()
        .to_lowercase()
}

pub fn now_ms() -> i64 {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    #[cfg(test)]
    let now = now + later::PASSED.get();
    now
}

#[cfg(test)]
pub(crate) mod later {
    thread_local! {
        pub(super) static PASSED: std::cell::Cell<i64> = const { std::cell::Cell::new(0) };
    }

    pub(crate) fn pass_ms(ms: i64) {
        PASSED.set(PASSED.get() + ms);
    }
}

pub const WORKSPACE_COLORS: [&str; 8] = [
    "red", "orange", "yellow", "green", "teal", "blue", "purple", "pink",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workspace {
    pub id: Id,
    pub parent_id: Option<Id>,
    pub name: String,
    #[serde(default)]
    pub date: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub time_basis: Option<Basis>,
    pub position: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DueRule {
    #[default]
    None,
    Relative {
        days: i32,
    },
    Fixed {
        date: String,
    },
}

pub const MAX_DUE_OFFSET_DAYS: i32 = 3650;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskDefaults {
    pub workspace_id: Id,
    #[serde(default)]
    pub assignee_ids: Vec<Id>,
    #[serde(default)]
    pub due: DueRule,
    #[serde(default)]
    pub due_time: String,
    #[serde(default)]
    pub priority: Option<u8>,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub link_workspace_ids: Vec<Id>,
}

impl TaskDefaults {
    pub fn has_any(&self) -> bool {
        !self.assignee_ids.is_empty()
            || self.due != DueRule::None
            || self.priority.is_some()
            || !self.categories.is_empty()
            || !self.description.is_empty()
            || !self.link_workspace_ids.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    pub id: Id,
    pub name: String,
    pub is_self: bool,
    pub note: String,
    pub created_at: i64,
    pub updated_at: i64,
    #[serde(default)]
    pub workspace_ids: Vec<Id>,
}

impl Person {
    pub fn is_global(&self) -> bool {
        self.workspace_ids.is_empty()
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    #[default]
    NeedsAction,
    InProcess,
    Completed,
    Cancelled,
}

impl Status {
    pub const ALL: [Status; 4] = [
        Status::NeedsAction,
        Status::InProcess,
        Status::Completed,
        Status::Cancelled,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Status::NeedsAction => "needs_action",
            Status::InProcess => "in_process",
            Status::Completed => "completed",
            Status::Cancelled => "cancelled",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.as_str() == s)
    }

    pub fn label(self) -> &'static str {
        match self {
            Status::NeedsAction => say!("未着手"),
            Status::InProcess => say!("進行中"),
            Status::Completed => say!("完了"),
            Status::Cancelled => say!("中止"),
        }
    }

    pub fn is_open(self) -> bool {
        matches!(self, Status::NeedsAction | Status::InProcess)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    R,
    A,
    C,
    I,
}

impl Role {
    pub const ALL: [Role; 4] = [Role::R, Role::A, Role::C, Role::I];

    pub fn code(self) -> &'static str {
        match self {
            Role::R => "R",
            Role::A => "A",
            Role::C => "C",
            Role::I => "I",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.code() == s)
    }

    pub fn label(self) -> &'static str {
        match self {
            Role::R => say!("実行責任者"),
            Role::A => say!("説明責任者"),
            Role::C => say!("相談先"),
            Role::I => say!("報告先"),
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Role::R => say!("実行責任者（Responsible）。作業をする人"),
            Role::A => {
                say!("説明責任者（Accountable）。結果に責任を持つ人。1 つのタスクにつき 1 人まで")
            }
            Role::C => say!("相談先（Consulted）。作業の前後に意見を聞く人"),
            Role::I => say!("報告先（Informed）。結果を知らせる人"),
        }
    }

    fn bit(self) -> u8 {
        1 << self as u8
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Roles(u8);

impl Default for Roles {
    fn default() -> Self {
        Roles::R
    }
}

impl Roles {
    pub const R: Roles = Roles(1);
    pub const NONE: Roles = Roles(0);

    pub fn of(roles: &[Role]) -> Self {
        Roles(roles.iter().fold(0, |bits, role| bits | role.bit()))
    }

    pub fn contains(self, role: Role) -> bool {
        self.0 & role.bit() != 0
    }

    pub fn with(self, role: Role) -> Self {
        Roles(self.0 | role.bit())
    }

    pub fn without(self, role: Role) -> Self {
        Roles(self.0 & !role.bit())
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn iter(self) -> impl Iterator<Item = Role> {
        Role::ALL.into_iter().filter(move |r| self.contains(*r))
    }

    pub fn parse(s: &str) -> Self {
        let roles = Roles(
            s.split(',')
                .filter_map(|code| Role::parse(code.trim()))
                .fold(0, |bits, role| bits | role.bit()),
        );
        if roles.is_empty() {
            Roles::R
        } else {
            roles
        }
    }

    pub fn labels(self) -> String {
        self.iter()
            .map(Role::label)
            .collect::<Vec<_>>()
            .join(say!("・"))
    }
}

impl std::fmt::Display for Roles {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (i, role) in self.iter().enumerate() {
            if i > 0 {
                f.write_str(",")?;
            }
            f.write_str(role.code())?;
        }
        Ok(())
    }
}

impl Serialize for Roles {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Roles {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        Ok(Roles::parse(&String::deserialize(d)?))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    pub id: Id,
    pub workspace_id: Option<Id>,
    pub title: String,
    pub description: String,
    pub status: Status,
    pub priority: u8,
    #[serde(default)]
    pub start: Option<String>,
    pub due: Option<String>,
    #[serde(default)]
    pub percent: u8,
    #[serde(default)]
    pub parent_id: Option<Id>,
    pub assignee_ids: Vec<Id>,
    #[serde(default)]
    pub assignee_roles: Vec<Roles>,
    #[serde(default)]
    pub assignee_done: Vec<Option<i64>>,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub urls: Vec<String>,
    #[serde(default)]
    pub linked_workspace_ids: Vec<Id>,
    pub position: i64,
    pub created_at: i64,
    pub updated_at: i64,
    pub completed_at: Option<i64>,
    #[serde(default = "crate::actor::unknown")]
    pub created_by: Actor,
    #[serde(default = "crate::actor::unknown")]
    pub updated_by: Actor,
    #[serde(default)]
    pub estimate: Option<Estimate>,
    #[serde(default)]
    pub time_basis: Option<Basis>,
    #[serde(default)]
    pub started_at: Option<i64>,
    #[serde(default)]
    pub assigned_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<crate::timing::PrTimes>,
    #[serde(skip)]
    pub comments: CommentSummary,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommentSummary {
    pub count: u32,
    pub last: Option<LastComment>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastComment {
    pub id: Id,
    pub author_id: Option<Id>,
    pub actor: crate::Actor,
    pub body: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Comment {
    pub id: Id,
    pub task_id: Id,
    pub author_id: Option<Id>,
    pub body: String,
    pub pinned: bool,
    pub created_at: i64,
    pub updated_at: i64,
    #[serde(default)]
    pub status: Option<Status>,
    #[serde(default)]
    pub review: bool,
    #[serde(default)]
    pub anchor: Option<Anchor>,
    #[serde(default)]
    pub reply_to: Option<Id>,
    #[serde(default)]
    pub resolved_at: Option<i64>,
    #[serde(default)]
    pub mentions: Vec<Id>,
    #[serde(default = "crate::actor::unknown")]
    pub actor: Actor,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_run: Option<AgentRun>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentRun {
    pub cli: String,
    pub id: String,
    pub shell: String,
    pub dir: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inner: Option<String>,
}

impl Comment {
    pub fn is_thread_root(&self) -> bool {
        self.review && self.reply_to.is_none()
    }

    pub fn is_edited(&self) -> bool {
        self.updated_at != self.created_at
    }

    pub fn is_completion_report(&self) -> bool {
        self.status == Some(Status::Completed)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Anchor {
    pub exact: String,
    #[serde(default)]
    pub prefix: String,
    #[serde(default)]
    pub suffix: String,
}

fn is_markup(c: char) -> bool {
    c.is_whitespace() || "*_`~[]()#>-+|\\!".contains(c)
}

fn drawn(source: &str) -> Vec<(usize, char)> {
    let mut out = Vec::new();
    let mut in_target = false;
    let mut before = ' ';
    for (at, c) in source.char_indices() {
        if in_target {
            in_target = c != ')';
        } else if c == '(' && before == ']' {
            in_target = true;
        } else if !is_markup(c) {
            out.push((at, c));
        }
        before = c;
    }
    out
}

impl Anchor {
    pub fn at(source: &str, range: std::ops::Range<usize>) -> Self {
        const CONTEXT: usize = 32;
        let before = &source[..range.start];
        let after = &source[range.end..];
        let prefix_start = before
            .char_indices()
            .rev()
            .nth(CONTEXT - 1)
            .map_or(0, |(i, _)| i);
        let suffix_end = after
            .char_indices()
            .nth(CONTEXT)
            .map_or(after.len(), |(i, _)| i);
        Self {
            exact: source[range].to_owned(),
            prefix: before[prefix_start..].to_owned(),
            suffix: after[..suffix_end].to_owned(),
        }
    }

    pub fn find(source: &str, quote: &str) -> Option<Self> {
        let quote = quote.trim();
        let words: Vec<char> = quote.chars().filter(|c| !is_markup(*c)).collect();
        let last = words.len().checked_sub(1)?;
        if let Some(start) = source.find(quote) {
            return Some(Self::at(source, start..start + quote.len()));
        }
        let drawn = drawn(source);
        let run = drawn
            .windows(words.len())
            .find(|run| run.iter().map(|(_, c)| c).eq(&words))?;
        let (end, c) = run[last];
        Some(Self::at(source, run[0].0..end + c.len_utf8()))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NewComment {
    pub body: String,
    pub status: Option<Status>,
    pub review: bool,
    pub anchor: Option<Anchor>,
    pub reply_to: Option<Id>,
    pub agent_run: Option<AgentRun>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    pub id: Id,
    pub task_id: Id,
    pub author_id: Option<Id>,
    pub name: String,
    pub size: u64,
    pub hash: String,
    pub created_at: i64,
}

impl Attachment {
    pub fn is_image(&self) -> bool {
        let lower = self.name.to_lowercase();
        ["png", "jpg", "jpeg", "gif", "webp", "bmp", "svg"]
            .iter()
            .any(|ext| lower.ends_with(&format!(".{ext}")))
    }
}

pub const MAX_ATTACHMENT_BYTES: u64 = 100 * 1024 * 1024;

pub const MAX_PINNED_COMMENTS: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub id: Id,
    pub task_id: Id,
    pub field: String,
    pub old_value: String,
    pub new_value: String,
    pub created_at: i64,
    #[serde(default = "crate::actor::unknown")]
    pub actor: Actor,
}

pub const CREATED_FIELD: &str = "created";

impl Task {
    pub fn places(&self) -> impl Iterator<Item = &Id> {
        self.workspace_id.iter().chain(&self.linked_workspace_ids)
    }

    pub fn is_in(&self, workspace_id: &str) -> bool {
        self.places().any(|id| id == workspace_id)
    }

    fn assignee_index(&self, person_id: &str) -> Option<usize> {
        self.assignee_ids.iter().position(|id| id == person_id)
    }

    pub fn roles_of(&self, person_id: &str) -> Option<Roles> {
        let i = self.assignee_index(person_id)?;
        Some(self.assignee_roles.get(i).copied().unwrap_or_default())
    }

    pub fn is_done_by(&self, person_id: &str) -> bool {
        self.assignee_index(person_id)
            .and_then(|i| self.assignee_done.get(i).copied().flatten())
            .is_some()
    }

    pub fn completes_share_of(&self, me: &str) -> bool {
        matches!(self.complete_note(Some(me)), Some(CompleteNote::Mine(_)))
    }

    pub fn complete_note(&self, me: Option<&str>) -> Option<CompleteNote> {
        let me = me?;
        if self.assignee_ids.is_empty() || self.status == Status::Completed {
            return None;
        }
        if self.roles_of(me).is_none() {
            return Some(CompleteNote::All);
        }
        let remaining: Vec<Id> = self
            .assignee_ids
            .iter()
            .filter(|p| *p != me && !self.is_done_by(p))
            .cloned()
            .collect();
        if remaining.is_empty() {
            None
        } else if self.is_done_by(me) {
            Some(CompleteNote::MineDone(remaining))
        } else {
            Some(CompleteNote::Mine(remaining))
        }
    }

    pub fn reopens_share_of(&self, me: &str) -> bool {
        self.status == Status::Completed
            && self.roles_of(me).is_some()
            && self.assignee_ids.len() >= 2
    }

    pub fn done_count(&self) -> (usize, usize) {
        let done = (0..self.assignee_ids.len())
            .filter(|&i| self.assignee_done.get(i).copied().flatten().is_some())
            .count();
        (done, self.assignee_ids.len())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompleteNote {
    All,
    Mine(Vec<Id>),
    MineDone(Vec<Id>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskDraft {
    pub title: String,
    pub description: String,
    pub status: Status,
    pub priority: u8,
    pub start: Option<String>,
    pub due: Option<String>,
    pub percent: u8,
    pub parent_id: Option<Id>,
    pub assignee_ids: Vec<Id>,
    pub categories: Vec<String>,
    pub urls: Vec<String>,
    pub estimate: Option<Estimate>,
    pub time_basis: Option<Basis>,
}

impl TaskDraft {
    pub fn titled(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            ..Self::default()
        }
    }
}

impl Default for TaskDraft {
    fn default() -> Self {
        Self {
            title: String::new(),
            description: String::new(),
            status: Status::NeedsAction,
            priority: 0,
            start: None,
            due: None,
            percent: 0,
            parent_id: None,
            assignee_ids: Vec::new(),
            categories: Vec::new(),
            urls: Vec::new(),
            estimate: None,
            time_basis: None,
        }
    }
}

impl From<&Task> for TaskDraft {
    fn from(t: &Task) -> Self {
        Self {
            title: t.title.clone(),
            description: t.description.clone(),
            status: t.status,
            priority: t.priority,
            start: t.start.clone(),
            due: t.due.clone(),
            percent: t.percent,
            parent_id: t.parent_id.clone(),
            assignee_ids: t.assignee_ids.clone(),
            categories: t.categories.clone(),
            urls: t.urls.clone(),
            estimate: t.estimate,
            time_basis: t.time_basis,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope<'a> {
    All,
    Unfiled,
    Workspace(&'a str),
}

impl<'a> From<&'a str> for Scope<'a> {
    fn from(id: &'a str) -> Self {
        Scope::Workspace(id)
    }
}

impl<'a> From<&'a String> for Scope<'a> {
    fn from(id: &'a String) -> Self {
        Scope::Workspace(id)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TaskFilter {
    pub include_descendants: bool,
    pub open_only: bool,
    pub assignee_id: Option<Id>,
    pub query: Option<String>,
}

pub fn is_valid_time(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 5
        && b[2] == b':'
        && [0, 1, 3, 4].iter().all(|&i| b[i].is_ascii_digit())
        && &s[0..2] <= "23"
        && &s[3..5] <= "59"
}

pub fn is_valid_when(s: &str) -> bool {
    match s.split_once(' ') {
        None => is_valid_date(s),
        Some((date, time)) => is_valid_date(date) && is_valid_time(time),
    }
}

pub fn date_of(when: &str) -> &str {
    when.split_once(' ').map_or(when, |(date, _)| date)
}

pub fn time_of(when: &str) -> Option<&str> {
    when.split_once(' ').map(|(_, time)| time)
}

pub fn is_valid_date(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return false;
    }
    let num = |r: std::ops::Range<usize>| s.get(r).and_then(|v| v.parse::<u32>().ok());
    let (Some(y), Some(m), Some(d)) = (num(0..4), num(5..7), num(8..10)) else {
        return false;
    };
    if !b
        .iter()
        .enumerate()
        .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
    {
        return false;
    }
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let max = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    (1..=max).contains(&d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_lowercase_and_unique() {
        let a = new_id();
        let b = new_id();
        assert_eq!(a.len(), 26);
        assert_eq!(a, a.to_lowercase());
        assert_ne!(a, b);
    }

    #[test]
    fn roles_parse_and_print_in_fixed_order() {
        let roles = Roles::parse("A, R");
        assert_eq!(roles.to_string(), "R,A");
        assert_eq!(roles.labels(), "実行責任者・説明責任者");
        assert!(roles.contains(Role::A) && !roles.contains(Role::C));
        assert_eq!(roles.without(Role::R).to_string(), "A");
        assert_eq!(Roles::NONE.with(Role::I), Roles::of(&[Role::I]));
        assert_eq!(Roles::parse(""), Roles::R);
        assert_eq!(Roles::parse("X"), Roles::default());
        assert_eq!(serde_json::to_string(&roles).unwrap(), "\"R,A\"");
        assert_eq!(
            serde_json::from_str::<Roles>("\"C,I\"")
                .unwrap()
                .to_string(),
            "C,I"
        );
    }

    #[test]
    fn ids_grow_in_creation_order() {
        let ids: Vec<Id> = (0..2000).map(|_| new_id()).collect();
        assert!(ids.windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn status_round_trips() {
        for s in Status::ALL {
            assert_eq!(Status::parse(s.as_str()), Some(s));
        }
        assert_eq!(Status::parse("done"), None);
        assert!(Status::NeedsAction.is_open());
        assert!(Status::InProcess.is_open());
        assert!(!Status::Completed.is_open());
        assert!(!Status::Cancelled.is_open());
    }

    #[test]
    fn dates_are_validated() {
        assert!(is_valid_when("2026-11-24"));
        assert!(is_valid_when("2026-11-24 09:30"));
        assert!(is_valid_when("2026-11-24 23:59"));
        assert!(!is_valid_when("2026-11-24 24:00"));
        assert!(!is_valid_when("2026-11-24 9:30"));
        assert!(!is_valid_when("2026-11-24 09:60"));
        assert!(!is_valid_when("2026-11-24T09:30"));
        assert!(!is_valid_when("2026-11-24 "));
        assert!(!is_valid_when("2026-02-30 09:30"));
        assert!(!is_valid_time("１２:００"));
        assert_eq!(date_of("2026-11-24 09:30"), "2026-11-24");
        assert_eq!(date_of("2026-11-24"), "2026-11-24");
        assert_eq!(time_of("2026-11-24 09:30"), Some("09:30"));
        assert_eq!(time_of("2026-11-24"), None);
        assert!(is_valid_date("2026-11-24"));
        assert!(is_valid_date("2024-02-29"));
        assert!(is_valid_date("2000-02-29"));
        assert!(!is_valid_date("2026-02-29"));
        assert!(!is_valid_date("1900-02-29"));
        assert!(!is_valid_date("2026-13-01"));
        assert!(!is_valid_date("2026-00-10"));
        assert!(!is_valid_date("2026-04-31"));
        assert!(!is_valid_date("2026-04-00"));
        assert!(!is_valid_date("2026/04/01"));
        assert!(!is_valid_date("2026-4-1"));
        assert!(!is_valid_date("+026-04-01"));
        assert!(!is_valid_date("2026-04-01 "));
    }

    #[test]
    fn 既定の設定はどれか一つでも入っていれば入れる設定になる() {
        let none = TaskDefaults::default();
        assert!(!none.has_any());
        let with = |f: fn(&mut TaskDefaults)| {
            let mut d = TaskDefaults::default();
            f(&mut d);
            d
        };
        assert!(with(|d| d.assignee_ids = vec!["a".into()]).has_any());
        assert!(with(|d| d.due = DueRule::Relative { days: 0 }).has_any());
        assert!(with(|d| d.priority = Some(0)).has_any());
        assert!(with(|d| d.categories = vec!["c".into()]).has_any());
        assert!(with(|d| d.description = "d".into()).has_any());
        assert!(with(|d| d.link_workspace_ids = vec!["w".into()]).has_any());
    }

    #[test]
    fn 役の補足は役ごとに違う文() {
        for role in Role::ALL {
            assert!(role.hint().contains('（'), "{role:?}");
        }
        assert!(Role::R.hint().starts_with("実行責任者"));
        assert!(Role::A.hint().starts_with("説明責任者"));
        assert!(Role::C.hint().starts_with("相談先"));
        assert!(Role::I.hint().starts_with("報告先"));
    }

    #[test]
    fn 同じ役を重ねても役は消えない() {
        assert!(Roles::of(&[Role::A, Role::A]).contains(Role::A));
        assert!(Roles::R.with(Role::R).contains(Role::R));
        assert_eq!(Roles::parse("A,A"), Roles::of(&[Role::A]));
    }

    #[test]
    fn 添付の大きさの上限は百メビバイト() {
        assert_eq!(MAX_ATTACHMENT_BYTES, 104_857_600);
    }

    #[test]
    fn 日付の書き方と月ごとの日数を確かめる() {
        assert!(is_valid_date("2026-11-27"));
        assert!(!is_valid_date("2026/11-27"));
        assert!(!is_valid_date("2026-11/27"));
        assert!(!is_valid_date("2026-11-2"));
        assert!(is_valid_date("2026-02-28"));
        assert!(!is_valid_date("2026-02-29"));
        assert!(is_valid_date("2024-02-29"));
        assert!(!is_valid_date("1900-02-29"));
        assert!(is_valid_date("2000-02-29"));
        assert!(is_valid_date("2026-04-30"));
        assert!(!is_valid_date("2026-04-31"));
        assert!(!is_valid_date("2026-13-01"));
    }

    #[test]
    fn drawn_text_leaves_out_markup_and_link_targets() {
        assert_eq!(drawn("[a](b) c"), [(1, 'a'), (7, 'c')]);
    }
}
