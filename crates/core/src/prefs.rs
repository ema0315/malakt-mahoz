use malakt_words::say;
use serde::Serialize;

use crate::model::*;
use crate::timing::{Period, WeekStart};
use crate::view::{add_days, Priority};
use crate::{Error, Result, Store};

const STATUS: &str = "task.new.status";
const PRIORITY: &str = "task.new.priority";
const ASSIGNEE: &str = "task.new.assignee";
const DUE: &str = "task.new.due";
const WORKSPACE: &str = "task.new.workspace";
const REMEMBER: &str = "task.quick.remember";
const ALL_DONE: &str = "task.all_done";
const WS_FIRST: &str = "workspace.new.first";
const WS_AI_ICON: &str = "workspace.ai_icon";
const STATS_PERIOD: &str = "stats.period";
const STATS_WEEK: &str = "stats.week";

pub const ARRANGE_SETTING: &str = "settings.arrange";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Arrange {
    #[default]
    Columns,
    Stacked,
    Fold,
    Rows,
}

impl Arrange {
    pub const ALL: [Arrange; 4] = [
        Arrange::Columns,
        Arrange::Stacked,
        Arrange::Fold,
        Arrange::Rows,
    ];

    pub fn code(self) -> &'static str {
        match self {
            Arrange::Columns => "columns",
            Arrange::Stacked => "stacked",
            Arrange::Fold => "fold",
            Arrange::Rows => "rows",
        }
    }

    pub fn from_code(code: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|a| a.code() == code)
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NewAssignee {
    #[default]
    Me,
    Nobody,
}

impl NewAssignee {
    pub const ALL: [NewAssignee; 2] = [NewAssignee::Me, NewAssignee::Nobody];

    pub fn key(self) -> &'static str {
        match self {
            NewAssignee::Me => "me",
            NewAssignee::Nobody => "none",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.key() == s)
    }

    pub fn label(self) -> &'static str {
        match self {
            NewAssignee::Me => say!("自分"),
            NewAssignee::Nobody => say!("なし"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NewDue {
    #[default]
    None,
    Today,
    Tomorrow,
    Week,
}

impl NewDue {
    pub const ALL: [NewDue; 4] = [NewDue::None, NewDue::Today, NewDue::Tomorrow, NewDue::Week];

    pub fn key(self) -> &'static str {
        match self {
            NewDue::None => "none",
            NewDue::Today => "today",
            NewDue::Tomorrow => "tomorrow",
            NewDue::Week => "week",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.key() == s)
    }

    pub fn label(self) -> &'static str {
        match self {
            NewDue::None => say!("なし"),
            NewDue::Today => say!("今日"),
            NewDue::Tomorrow => say!("明日"),
            NewDue::Week => say!("1 週間後"),
        }
    }

    pub fn date(self, today: &str) -> Option<String> {
        let days = match self {
            NewDue::None => return None,
            NewDue::Today => 0,
            NewDue::Tomorrow => 1,
            NewDue::Week => 7,
        };
        Some(add_days(today, days))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TaskPrefs {
    pub status: Status,
    pub priority: u8,
    pub assignee: NewAssignee,
    pub due: NewDue,
    pub workspace_id: Option<Id>,
    pub remember_quick: bool,
    pub all_done_completes: bool,
}

impl Default for TaskPrefs {
    fn default() -> Self {
        TaskPrefs {
            status: Status::NeedsAction,
            priority: 0,
            assignee: NewAssignee::Me,
            due: NewDue::None,
            workspace_id: None,
            remember_quick: true,
            all_done_completes: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskPref {
    Status(Status),
    Priority(u8),
    Assignee(NewAssignee),
    Due(NewDue),
    Workspace(Option<Id>),
    RememberQuick(bool),
    AllDoneCompletes(bool),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WorkspacePrefs {
    pub new_first: bool,
    pub ai_icon: bool,
}

impl Default for WorkspacePrefs {
    fn default() -> Self {
        WorkspacePrefs {
            new_first: false,
            ai_icon: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspacePref {
    NewFirst(bool),
    AiIcon(bool),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StatsPrefs {
    pub period: Period,
    pub week: WeekStart,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatsPref {
    Period(Period),
    Week(WeekStart),
}

pub const NEW_STATUSES: [Status; 2] = [Status::NeedsAction, Status::InProcess];

pub const WATCH_INSTRUCTION: &str = "issue とプルリクエストの進展を、関連するタスクにコメントで要約してください。\
誰が何をしたか（自分のレビューやコメントと、ほかの人の返信・レビュー・コミット）、決まったこと、次にすることを短く書いてください。\
未完了のタスクで、issue がクローズされていたりプルリクエストがマージされていたりしたら、タスクを完了にしてください。";

pub const WATCH_MINUTES: [u32; 5] = [60, 180, 360, 720, 1440];

pub fn watch_label(minutes: u32) -> String {
    match minutes {
        0..60 => say!("{n} 分", n = minutes),
        _ => say!("{n} 時間", n = minutes / 60),
    }
}

fn flag(value: Option<String>, standard: bool) -> bool {
    match value.as_deref() {
        Some("1") => true,
        Some("0") => false,
        _ => standard,
    }
}

fn flag_value(on: bool, standard: bool) -> Option<&'static str> {
    (on != standard).then_some(if on { "1" } else { "0" })
}

impl Store {
    pub fn task_prefs(&self) -> Result<TaskPrefs> {
        let standard = TaskPrefs::default();
        let status = self
            .setting(STATUS)?
            .and_then(|s| Status::parse(&s))
            .filter(|s| NEW_STATUSES.contains(s))
            .unwrap_or(standard.status);
        let priority = self
            .setting(PRIORITY)?
            .and_then(|s| s.parse::<u8>().ok())
            .map(|p| Priority::of(p).value())
            .unwrap_or(standard.priority);
        let assignee = self
            .setting(ASSIGNEE)?
            .and_then(|s| NewAssignee::parse(&s))
            .unwrap_or(standard.assignee);
        let due = self
            .setting(DUE)?
            .and_then(|s| NewDue::parse(&s))
            .unwrap_or(standard.due);
        let workspace_id = match self.setting(WORKSPACE)? {
            Some(id) if self.workspace(&id).is_ok() => Some(id),
            _ => None,
        };
        Ok(TaskPrefs {
            status,
            priority,
            assignee,
            due,
            workspace_id,
            remember_quick: flag(self.setting(REMEMBER)?, standard.remember_quick),
            all_done_completes: flag(self.setting(ALL_DONE)?, standard.all_done_completes),
        })
    }

    pub fn set_task_pref(&mut self, pref: &TaskPref) -> Result<TaskPrefs> {
        let standard = TaskPrefs::default();
        match pref {
            TaskPref::Status(status) => {
                if !NEW_STATUSES.contains(status) {
                    return Err(Error::Invalid(
                        say!("新しいタスクの状態は未着手か進行中です").into(),
                    ));
                }
                let value = (*status != standard.status).then(|| status.as_str());
                self.set_setting(STATUS, value)?;
            }
            TaskPref::Priority(priority) => {
                if *priority > 9 {
                    return Err(Error::Invalid(say!("優先度は 0 から 9 です").into()));
                }
                let value = Priority::of(*priority).value();
                let text = value.to_string();
                self.set_setting(PRIORITY, (value != standard.priority).then_some(&*text))?;
            }
            TaskPref::Assignee(a) => {
                self.set_setting(ASSIGNEE, (*a != standard.assignee).then(|| a.key()))?;
            }
            TaskPref::Due(due) => {
                self.set_setting(DUE, (*due != standard.due).then(|| due.key()))?;
            }
            TaskPref::Workspace(id) => {
                if let Some(id) = id {
                    self.workspace(id)?;
                }
                self.set_setting(WORKSPACE, id.as_deref())?;
            }
            TaskPref::RememberQuick(on) => {
                self.set_setting(REMEMBER, flag_value(*on, standard.remember_quick))?;
            }
            TaskPref::AllDoneCompletes(on) => {
                self.set_setting(ALL_DONE, flag_value(*on, standard.all_done_completes))?;
            }
        }
        self.task_prefs()
    }

    pub fn workspace_prefs(&self) -> Result<WorkspacePrefs> {
        let standard = WorkspacePrefs::default();
        Ok(WorkspacePrefs {
            new_first: flag(self.setting(WS_FIRST)?, standard.new_first),
            ai_icon: flag(self.setting(WS_AI_ICON)?, standard.ai_icon),
        })
    }

    pub fn set_workspace_pref(&mut self, pref: WorkspacePref) -> Result<WorkspacePrefs> {
        let standard = WorkspacePrefs::default();
        match pref {
            WorkspacePref::NewFirst(on) => {
                self.set_setting(WS_FIRST, flag_value(on, standard.new_first))?
            }
            WorkspacePref::AiIcon(on) => {
                self.set_setting(WS_AI_ICON, flag_value(on, standard.ai_icon))?
            }
        }
        self.workspace_prefs()
    }

    pub fn stats_prefs(&self) -> Result<StatsPrefs> {
        let standard = StatsPrefs::default();
        Ok(StatsPrefs {
            period: self
                .setting(STATS_PERIOD)?
                .and_then(|s| Period::parse(&s))
                .unwrap_or(standard.period),
            week: self
                .setting(STATS_WEEK)?
                .and_then(|s| WeekStart::parse(&s))
                .unwrap_or(standard.week),
        })
    }

    pub fn set_stats_pref(&mut self, pref: StatsPref) -> Result<StatsPrefs> {
        let standard = StatsPrefs::default();
        match pref {
            StatsPref::Period(p) => {
                self.set_setting(STATS_PERIOD, (p != standard.period).then(|| p.key()))?
            }
            StatsPref::Week(w) => {
                self.set_setting(STATS_WEEK, (w != standard.week).then(|| w.key()))?
            }
        }
        self.stats_prefs()
    }

    pub fn new_task_draft(
        &self,
        workspace_id: Option<&str>,
        title: &str,
        today: &str,
    ) -> Result<TaskDraft> {
        let prefs = self.task_prefs()?;
        let mut draft = self.draft_for(workspace_id, title)?;
        let own = match workspace_id {
            Some(id) => self.task_defaults(id)?,
            None => TaskDefaults::default(),
        };
        draft.status = prefs.status;
        if own.priority.is_none() {
            draft.priority = prefs.priority;
        }
        if own.due == DueRule::None {
            draft.due = prefs.due.date(today);
        }
        if own.assignee_ids.is_empty() && prefs.assignee == NewAssignee::Me {
            if let Some(me) = self.people()?.into_iter().find(|p| p.is_self) {
                draft.assignee_ids = vec![me.id];
            }
        }
        Ok(draft)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (Store, Workspace) {
        let mut s = Store::open_in_memory().unwrap();
        s.ensure_self().unwrap();
        let ws = s.create_workspace(None, "族であったそ").unwrap();
        (s, ws)
    }

    fn me(s: &Store) -> Id {
        s.people()
            .unwrap()
            .into_iter()
            .find(|p| p.is_self)
            .unwrap()
            .id
    }

    #[test]
    fn standard_is_the_old_behavior_and_stores_nothing() {
        let (s, ws) = setup();
        assert_eq!(s.task_prefs().unwrap(), TaskPrefs::default());
        assert_eq!(s.workspace_prefs().unwrap(), WorkspacePrefs::default());
        let draft = s
            .new_task_draft(Some(&ws.id), "会場", "2026-12-01")
            .unwrap();
        assert_eq!(draft.status, Status::NeedsAction);
        assert_eq!(draft.priority, 0);
        assert_eq!(draft.due, None);
        assert_eq!(draft.assignee_ids, vec![me(&s)]);
    }

    #[test]
    fn each_value_round_trips_and_standard_clears_the_key() {
        let (mut s, ws) = setup();
        let changes = [
            TaskPref::Status(Status::InProcess),
            TaskPref::Priority(1),
            TaskPref::Assignee(NewAssignee::Nobody),
            TaskPref::Due(NewDue::Week),
            TaskPref::Workspace(Some(ws.id.clone())),
            TaskPref::RememberQuick(false),
            TaskPref::AllDoneCompletes(false),
        ];
        for change in &changes {
            s.set_task_pref(change).unwrap();
        }
        let saved = s.task_prefs().unwrap();
        assert_eq!(
            saved,
            TaskPrefs {
                status: Status::InProcess,
                priority: 1,
                assignee: NewAssignee::Nobody,
                due: NewDue::Week,
                workspace_id: Some(ws.id.clone()),
                remember_quick: false,
                all_done_completes: false,
            }
        );
        s.set_task_pref(&TaskPref::Priority(9)).unwrap();
        let after = s.task_prefs().unwrap();
        assert_eq!(after.priority, 9);
        assert_eq!(
            TaskPrefs {
                priority: 1,
                ..after
            },
            saved
        );
        let standard = TaskPrefs::default();
        for change in [
            TaskPref::Status(standard.status),
            TaskPref::Priority(standard.priority),
            TaskPref::Assignee(standard.assignee),
            TaskPref::Due(standard.due),
            TaskPref::Workspace(None),
            TaskPref::RememberQuick(true),
            TaskPref::AllDoneCompletes(true),
        ] {
            s.set_task_pref(&change).unwrap();
        }
        assert_eq!(s.task_prefs().unwrap(), standard);
        for key in [
            STATUS, PRIORITY, ASSIGNEE, DUE, WORKSPACE, REMEMBER, ALL_DONE,
        ] {
            assert_eq!(s.setting(key).unwrap(), None, "{key}");
        }

        s.set_workspace_pref(WorkspacePref::NewFirst(true)).unwrap();
        s.set_workspace_pref(WorkspacePref::AiIcon(false)).unwrap();
        assert_eq!(
            s.workspace_prefs().unwrap(),
            WorkspacePrefs {
                new_first: true,
                ai_icon: false
            }
        );
        s.set_workspace_pref(WorkspacePref::NewFirst(false))
            .unwrap();
        s.set_workspace_pref(WorkspacePref::AiIcon(true)).unwrap();
        assert_eq!(s.setting(WS_FIRST).unwrap(), None);
        assert_eq!(s.setting(WS_AI_ICON).unwrap(), None);

        assert_eq!(s.stats_prefs().unwrap(), StatsPrefs::default());
        s.set_stats_pref(StatsPref::Period(Period::Quarter))
            .unwrap();
        s.set_stats_pref(StatsPref::Week(WeekStart::Monday))
            .unwrap();
        assert_eq!(
            s.stats_prefs().unwrap(),
            StatsPrefs {
                period: Period::Quarter,
                week: WeekStart::Monday
            }
        );
        s.set_stats_pref(StatsPref::Period(Period::Month)).unwrap();
        s.set_stats_pref(StatsPref::Week(WeekStart::Rolling))
            .unwrap();
        assert_eq!(s.setting(STATS_PERIOD).unwrap(), None);
        assert_eq!(s.setting(STATS_WEEK).unwrap(), None);
    }

    #[test]
    fn bad_values_are_refused_and_change_nothing() {
        let (mut s, _) = setup();
        assert!(s
            .set_task_pref(&TaskPref::Status(Status::Completed))
            .is_err());
        assert!(s.set_task_pref(&TaskPref::Priority(10)).is_err());
        assert!(s
            .set_task_pref(&TaskPref::Workspace(Some("nope".into())))
            .is_err());
        assert_eq!(s.task_prefs().unwrap(), TaskPrefs::default());
    }

    #[test]
    fn deleted_workspace_falls_back_to_unfiled() {
        let (mut s, ws) = setup();
        s.set_task_pref(&TaskPref::Workspace(Some(ws.id.clone())))
            .unwrap();
        s.delete_workspace(&ws.id).unwrap();
        assert_eq!(s.task_prefs().unwrap().workspace_id, None);
    }

    #[test]
    fn standard_fills_the_draft_and_workspace_defaults_win() {
        let (mut s, ws) = setup();
        let other = s.create_person("zcqb7stw", false).unwrap();
        s.set_task_pref(&TaskPref::Status(Status::InProcess))
            .unwrap();
        s.set_task_pref(&TaskPref::Priority(5)).unwrap();
        s.set_task_pref(&TaskPref::Due(NewDue::Tomorrow)).unwrap();
        let draft = s.new_task_draft(None, "メモ", "2026-12-31").unwrap();
        assert_eq!(draft.status, Status::InProcess);
        assert_eq!(draft.priority, 5);
        assert_eq!(draft.due.as_deref(), Some("2027-01-01"));
        assert_eq!(draft.assignee_ids, vec![me(&s)]);

        s.set_task_pref(&TaskPref::Assignee(NewAssignee::Nobody))
            .unwrap();
        assert!(s
            .new_task_draft(None, "メモ", "2026-12-31")
            .unwrap()
            .assignee_ids
            .is_empty());

        s.set_task_defaults(&TaskDefaults {
            workspace_id: ws.id.clone(),
            assignee_ids: vec![other.id.clone()],
            due: DueRule::Fixed {
                date: "2027-02-01".into(),
            },
            priority: Some(9),
            ..Default::default()
        })
        .unwrap();
        let draft = s
            .new_task_draft(Some(&ws.id), "会場", "2026-12-31")
            .unwrap();
        assert_eq!(draft.status, Status::InProcess);
        assert_eq!(draft.priority, 9);
        assert_eq!(draft.due.as_deref(), Some("2027-02-01"));
        assert_eq!(draft.assignee_ids, vec![other.id]);
    }

    #[test]
    fn remember_off_ignores_and_keeps_no_choice() {
        let (mut s, ws) = setup();
        let mut chosen = s.quick_draft(Some(&ws.id)).unwrap();
        chosen.priority = 1;
        s.remember_quick(Some(&ws.id), &chosen).unwrap();
        assert_eq!(s.quick_draft(Some(&ws.id)).unwrap().priority, 1);
        s.set_task_pref(&TaskPref::RememberQuick(false)).unwrap();
        assert_eq!(s.quick_draft(Some(&ws.id)).unwrap().priority, 0);
        chosen.priority = 9;
        s.remember_quick(None, &chosen).unwrap();
        assert_eq!(s.setting("quick_choice:").unwrap(), None);
        s.set_task_pref(&TaskPref::RememberQuick(true)).unwrap();
        assert_eq!(s.quick_draft(Some(&ws.id)).unwrap().priority, 1);
    }

    #[test]
    fn all_done_completes_only_when_on() {
        let (mut s, ws) = setup();
        let me = me(&s);
        let phj6yuzl = s.create_person("zcqb7stw", false).unwrap();
        let draft = TaskDraft {
            title: "会場".into(),
            assignee_ids: vec![me.clone(), phj6yuzl.id.clone()],
            ..Default::default()
        };
        let a = s.create_task(Some(&ws.id), &draft).unwrap();
        s.set_assignee_done(&a.id, &me, true).unwrap();
        let a = s.set_assignee_done(&a.id, &phj6yuzl.id, true).unwrap();
        assert_eq!(a.status, Status::Completed);

        s.set_task_pref(&TaskPref::AllDoneCompletes(false)).unwrap();
        let b = s.create_task(Some(&ws.id), &draft).unwrap();
        s.set_assignee_done(&b.id, &me, true).unwrap();
        let b = s.set_assignee_done(&b.id, &phj6yuzl.id, true).unwrap();
        assert!(b.status.is_open());
        assert_eq!(b.done_count(), (2, 2));
    }

    #[test]
    fn new_workspace_goes_first_only_when_chosen() {
        let (mut s, first) = setup();
        let last = s.create_workspace(None, "末尾").unwrap();
        s.set_workspace_pref(WorkspacePref::NewFirst(true)).unwrap();
        let top = s.create_workspace(None, "先頭").unwrap();
        let names: Vec<String> = s
            .workspaces()
            .unwrap()
            .into_iter()
            .filter(|w| w.parent_id.is_none())
            .map(|w| w.name)
            .collect();
        assert_eq!(names, vec![top.name, first.name.clone(), last.name]);
        let a = s.create_workspace(Some(&first.id), "a").unwrap();
        let b = s.create_workspace(Some(&first.id), "b").unwrap();
        let subs: Vec<Id> = s
            .workspaces()
            .unwrap()
            .into_iter()
            .filter(|w| w.parent_id.as_deref() == Some(&first.id))
            .map(|w| w.id)
            .collect();
        assert_eq!(subs, vec![b.id, a.id]);
    }

    #[test]
    fn due_choices_count_from_the_day_added() {
        assert_eq!(NewDue::None.date("2026-12-01"), None);
        assert_eq!(
            NewDue::Today.date("2026-12-01").as_deref(),
            Some("2026-12-01")
        );
        assert_eq!(
            NewDue::Tomorrow.date("2026-12-01").as_deref(),
            Some("2026-12-02")
        );
        assert_eq!(
            NewDue::Week.date("2026-12-28").as_deref(),
            Some("2027-01-04")
        );
    }

    #[test]
    fn new_task_choices_read_back_by_key_and_have_labels() {
        for v in NewAssignee::ALL {
            assert_eq!(NewAssignee::parse(v.key()), Some(v));
        }
        for v in NewDue::ALL {
            assert_eq!(NewDue::parse(v.key()), Some(v));
        }
        assert_eq!(NewAssignee::ALL.map(NewAssignee::label), ["自分", "なし"]);
        assert_eq!(
            NewDue::ALL.map(NewDue::label),
            ["なし", "今日", "明日", "1 週間後"]
        );
    }

    #[test]
    fn the_watch_interval_reads_as_hours() {
        assert_eq!(
            WATCH_MINUTES.map(watch_label),
            ["1 時間", "3 時間", "6 時間", "12 時間", "24 時間"]
        );
        assert_eq!(watch_label(30), "30 分");
    }

    #[test]
    fn every_arrangement_reads_back_from_its_code() {
        for arrange in Arrange::ALL {
            assert_eq!(Arrange::from_code(arrange.code()), arrange);
        }
    }
}
