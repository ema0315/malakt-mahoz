use rusqlite::{params, Connection, OptionalExtension};

use crate::model::*;
use crate::store::required_line;
use crate::text::{normalize, normalize_line};
use crate::view::add_days;
use crate::{Error, Result, Store};

#[derive(serde::Serialize, serde::Deserialize)]
struct QuickChoice {
    status: Status,
    priority: u8,
    assignee_ids: Vec<Id>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WorkspaceSettings {
    pub date: Option<String>,
    pub defaults: TaskDefaults,
}

impl WorkspaceSettings {
    fn rebased(&self, opened: &Self, now: &Self) -> Self {
        let (new, old, cur) = (&self.defaults, &opened.defaults, &now.defaults);
        let time = |d: &TaskDefaults| (d.due != DueRule::None).then(|| d.due_time.clone());
        let due = if cur.due == DueRule::None && time(new) != time(old) {
            new.due.clone()
        } else {
            chosen(&new.due, &old.due, &cur.due)
        };
        Self {
            date: chosen(&self.date, &opened.date, &now.date),
            defaults: TaskDefaults {
                workspace_id: new.workspace_id.clone(),
                assignee_ids: chosen_items(&new.assignee_ids, &old.assignee_ids, &cur.assignee_ids),
                due,
                due_time: chosen(&time(new), &time(old), &time(cur))
                    .or(time(new))
                    .unwrap_or_default(),
                priority: chosen(&new.priority, &old.priority, &cur.priority),
                categories: if cur.categories == old.categories {
                    new.categories.clone()
                } else {
                    chosen_items(&new.categories, &old.categories, &cur.categories)
                },
                description: chosen(&new.description, &old.description, &cur.description),
                link_workspace_ids: chosen_items(
                    &new.link_workspace_ids,
                    &old.link_workspace_ids,
                    &cur.link_workspace_ids,
                ),
            },
        }
    }
}

fn chosen<T: Clone + PartialEq>(new: &T, opened: &T, now: &T) -> T {
    if new == opened { now } else { new }.clone()
}

pub fn chosen_items(new: &[String], opened: &[String], now: &[String]) -> Vec<String> {
    let kept = now
        .iter()
        .filter(|item| new.contains(item) || !opened.contains(item));
    let added = new
        .iter()
        .filter(|item| !opened.contains(item) && !now.contains(item));
    kept.chain(added).cloned().collect()
}

pub fn with_item<T: Clone + PartialEq>(list: &[T], item: &T, add: bool) -> Vec<T> {
    let mut list = list.to_vec();
    if !add {
        list.retain(|x| x != item);
    } else if !list.contains(item) {
        list.push(item.clone());
    }
    list
}

fn quick_key(workspace_id: Option<&str>) -> String {
    format!("quick_choice:{}", workspace_id.unwrap_or(""))
}

pub fn days(text: &str) -> Result<i32> {
    let ascii: String = text
        .trim()
        .chars()
        .map(|c| match c {
            '０'..='９' => char::from(b'0' + (c as u32 - '０' as u32) as u8),
            '－' | 'ー' | '−' => '-',
            '＋' => '+',
            c => c,
        })
        .collect();
    if ascii.is_empty() {
        return Ok(0);
    }
    ascii.parse().map_err(|_| {
        Error::Invalid("基準日からの日数は、-7 のような整数で入力してください。".into())
    })
}

pub fn clean(input: &TaskDefaults) -> Result<TaskDefaults> {
    let unique = |ids: &[Id]| {
        let mut out: Vec<Id> = Vec::new();
        for id in ids {
            if !id.is_empty() && !out.contains(id) {
                out.push(id.clone());
            }
        }
        out
    };
    let due = match &input.due {
        DueRule::None => DueRule::None,
        DueRule::Relative { days } => {
            if days.abs() > MAX_DUE_OFFSET_DAYS {
                return Err(Error::Invalid(format!(
                    "基準日からの日数は {MAX_DUE_OFFSET_DAYS} 日以内にしてください"
                )));
            }
            DueRule::Relative { days: *days }
        }
        DueRule::Fixed { date } => {
            let date = date.trim();
            if !is_valid_date(date) {
                return Err(Error::Invalid(
                    "期限の日付を YYYY-MM-DD で入れてください".into(),
                ));
            }
            DueRule::Fixed {
                date: date.to_owned(),
            }
        }
    };
    let due_time = input.due_time.trim();
    let due_time = if due == DueRule::None {
        String::new()
    } else if due_time.is_empty() || is_valid_time(due_time) {
        due_time.to_owned()
    } else {
        return Err(Error::Invalid("期限の時刻を HH:MM で入れてください".into()));
    };
    if input.priority.is_some_and(|p| p > 9) {
        return Err(Error::Invalid("優先度は 0 から 9 です".into()));
    }
    let link_workspace_ids: Vec<Id> = unique(&input.link_workspace_ids)
        .into_iter()
        .filter(|id| *id != input.workspace_id)
        .collect();
    if link_workspace_ids.len() > MAX_DEFAULT_LINKS {
        return Err(Error::Invalid(format!(
            "一緒に表示するワークスペースは {MAX_DEFAULT_LINKS} 件までです"
        )));
    }
    let mut categories: Vec<String> = Vec::new();
    for c in &input.categories {
        let c = normalize_line(c);
        if !c.is_empty() && !categories.contains(&c) {
            categories.push(c);
        }
    }
    Ok(TaskDefaults {
        workspace_id: required_line(&input.workspace_id, "ワークスペース")?,
        assignee_ids: unique(&input.assignee_ids),
        due,
        due_time,
        priority: input.priority,
        categories,
        description: normalize(&input.description).trim().to_owned(),
        link_workspace_ids,
    })
}

pub(crate) fn save(conn: &Connection, d: &TaskDefaults) -> Result<()> {
    if d.has_any() {
        conn.prepare_cached(
            "INSERT INTO task_defaults(workspace_id, data) VALUES (?1, ?2) \
             ON CONFLICT(workspace_id) DO UPDATE SET data = excluded.data",
        )?
        .execute(params![d.workspace_id, serde_json::to_string(d)?])?;
    } else {
        conn.execute(
            "DELETE FROM task_defaults WHERE workspace_id = ?1",
            params![d.workspace_id],
        )?;
    }
    Ok(())
}

impl Store {
    pub fn set_workspace_time_basis(
        &mut self,
        id: &str,
        basis: Option<crate::timing::Basis>,
    ) -> Result<Workspace> {
        let n = self.conn.execute(
            "UPDATE workspaces SET time_basis = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, basis.map(|b| b.code()), now_ms()],
        )?;
        if n == 0 {
            return Err(Error::NotFound(format!("ワークスペース {id}")));
        }
        self.workspace(id)
    }

    pub fn time_basis_standard(&self) -> Result<crate::timing::Basis> {
        Ok(self
            .setting(crate::timing::BASIS_SETTING)?
            .as_deref()
            .and_then(crate::timing::Basis::parse)
            .unwrap_or_default())
    }

    pub fn uses_pr_basis(&self) -> Result<bool> {
        if self.time_basis_standard()?.uses_pr() {
            return Ok(true);
        }
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM tasks WHERE instr(time_basis, 'pr_') > 0) \
             OR EXISTS(SELECT 1 FROM workspaces WHERE instr(time_basis, 'pr_') > 0)",
            [],
            |r| r.get(0),
        )?)
    }

    pub fn set_time_basis_standard(&mut self, basis: crate::timing::Basis) -> Result<()> {
        let code = basis.code();
        self.set_setting(crate::timing::BASIS_SETTING, Some(&code))
    }

    pub fn set_workspace_date(&mut self, id: &str, date: Option<&str>) -> Result<Workspace> {
        let date = match date.map(str::trim) {
            None | Some("") => None,
            Some(d) if is_valid_date(d) => Some(d),
            Some(d) => {
                return Err(Error::Invalid(format!(
                    "基準日の日付が正しくありません: {d}"
                )))
            }
        };
        let n = self.conn.execute(
            "UPDATE workspaces SET date = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, date, now_ms()],
        )?;
        if n == 0 {
            return Err(Error::NotFound(format!("ワークスペース {id}")));
        }
        self.workspace(id)
    }

    pub fn workspace_date(&self, id: &str) -> Result<Option<String>> {
        Ok(self
            .workspace_path(id)?
            .into_iter()
            .rev()
            .find_map(|w| w.date))
    }

    pub fn task_defaults(&self, workspace_id: &str) -> Result<TaskDefaults> {
        self.workspace(workspace_id)?;
        let data: Option<String> = self
            .conn
            .prepare_cached("SELECT data FROM task_defaults WHERE workspace_id = ?1")?
            .query_row(params![workspace_id], |r| r.get(0))
            .optional()?;
        let mut defaults: TaskDefaults = match data {
            Some(data) => serde_json::from_str(&data)?,
            None => TaskDefaults::default(),
        };
        defaults.workspace_id = workspace_id.to_owned();
        let people = self.people()?;
        defaults
            .assignee_ids
            .retain(|id| people.iter().any(|p| p.id == *id));
        let workspaces = self.workspaces()?;
        defaults
            .link_workspace_ids
            .retain(|id| id != workspace_id && workspaces.iter().any(|w| w.id == *id));
        Ok(defaults)
    }

    pub fn set_task_defaults(&mut self, defaults: &TaskDefaults) -> Result<TaskDefaults> {
        let cleaned = clean(defaults)?;
        self.workspace(&cleaned.workspace_id)?;
        let people = self.people()?;
        if let Some(id) = cleaned
            .assignee_ids
            .iter()
            .find(|id| !people.iter().any(|p| p.id == **id))
        {
            return Err(Error::NotFound(format!("担当者 {id}")));
        }
        for id in &cleaned.link_workspace_ids {
            self.workspace(id)?;
        }
        save(&self.conn, &cleaned)?;
        self.set_setting(&quick_key(Some(&cleaned.workspace_id)), None)?;
        self.task_defaults(&cleaned.workspace_id)
    }

    pub fn workspace_settings(&self, id: &str) -> Result<WorkspaceSettings> {
        Ok(WorkspaceSettings {
            date: self.workspace(id)?.date,
            defaults: self.task_defaults(id)?,
        })
    }

    pub fn save_workspace_settings(
        &mut self,
        opened: &WorkspaceSettings,
        input: &WorkspaceSettings,
    ) -> Result<()> {
        let input = WorkspaceSettings {
            date: input.date.clone(),
            defaults: clean(&input.defaults)?,
        };
        let id = &input.defaults.workspace_id;
        let now = self.workspace_settings(id)?;
        let next = input.rebased(opened, &now);
        let defaults = clean(&next.defaults)?;
        if next.date != now.date {
            self.set_workspace_date(id, next.date.as_deref())?;
        }
        if defaults != now.defaults {
            self.set_task_defaults(&defaults)?;
        }
        Ok(())
    }

    pub fn draft_for(&self, workspace_id: Option<&str>, title: &str) -> Result<TaskDraft> {
        let mut draft = TaskDraft {
            title: title.to_owned(),
            ..Default::default()
        };
        let Some(workspace_id) = workspace_id else {
            return Ok(draft);
        };
        let defaults = self.task_defaults(workspace_id)?;
        let date = match &defaults.due {
            DueRule::None => None,
            DueRule::Fixed { date } => Some(date.clone()),
            DueRule::Relative { days } => self
                .workspace_date(workspace_id)?
                .map(|base| add_days(&base, i64::from(*days))),
        };
        draft.due = date.map(|date| {
            if defaults.due_time.is_empty() {
                date
            } else {
                format!("{date} {}", defaults.due_time)
            }
        });
        draft.assignee_ids = defaults.assignee_ids;
        draft.priority = defaults.priority.unwrap_or(draft.priority);
        draft.categories = defaults.categories;
        draft.description = defaults.description;
        Ok(draft)
    }

    pub fn quick_draft(&self, workspace_id: Option<&str>) -> Result<TaskDraft> {
        let mut draft = self.new_task_draft(workspace_id, "", &crate::view::today())?;
        if !self.task_prefs()?.remember_quick {
            return Ok(draft);
        }
        let people = self.people()?;
        let remembered = self
            .setting(&quick_key(workspace_id))?
            .and_then(|json| serde_json::from_str::<QuickChoice>(&json).ok());
        if let Some(choice) = remembered {
            draft.status = choice.status;
            draft.priority = choice.priority;
            draft.assignee_ids = choice
                .assignee_ids
                .into_iter()
                .filter(|id| people.iter().any(|p| &p.id == id))
                .collect();
        }
        Ok(draft)
    }

    pub fn remember_quick(&mut self, workspace_id: Option<&str>, draft: &TaskDraft) -> Result<()> {
        if !self.task_prefs()?.remember_quick {
            return Ok(());
        }
        let choice = QuickChoice {
            status: draft.status,
            priority: draft.priority,
            assignee_ids: draft.assignee_ids.clone(),
        };
        let json = serde_json::to_string(&choice)?;
        self.set_setting(&quick_key(workspace_id), Some(&json))
    }

    pub(crate) fn all_task_defaults(&self) -> Result<Vec<TaskDefaults>> {
        let mut stmt = self
            .conn
            .prepare("SELECT workspace_id, data FROM task_defaults ORDER BY workspace_id")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut out = Vec::new();
        for row in rows {
            let (workspace_id, data) = row?;
            let mut d: TaskDefaults = serde_json::from_str(&data)?;
            d.workspace_id = workspace_id;
            out.push(d);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::WorkspaceSettings;
    use crate::model::*;
    use crate::{Error, Store};

    fn setup() -> (Store, Workspace) {
        let mut s = Store::open_in_memory().unwrap();
        let ws = s.create_workspace(None, "族であったそ").unwrap();
        (s, ws)
    }

    #[test]
    fn empty_by_default_and_nothing_is_filled() {
        let (s, ws) = setup();
        let d = s.task_defaults(&ws.id).unwrap();
        assert!(!d.has_any());
        assert_eq!(d.workspace_id, ws.id);
        let draft = s.draft_for(Some(&ws.id), "たしかもあ").unwrap();
        assert_eq!(draft, TaskDraft::titled("たしかもあ"));
        assert_eq!(s.draft_for(None, "メモ").unwrap().title, "メモ");
        assert!(matches!(s.task_defaults("に載"), Err(Error::NotFound(_))));
    }

    #[test]
    fn defaults_fill_a_new_task() {
        let (mut s, ws) = setup();
        let phj6yuzl = s.create_person("zcqb7stw", false).unwrap();
        let saved = s
            .set_task_defaults(&TaskDefaults {
                workspace_id: ws.id.clone(),
                assignee_ids: vec![phj6yuzl.id.clone(), phj6yuzl.id.clone()],
                due: DueRule::Fixed {
                    date: " 2026-12-20 ".into(),
                },
                due_time: "18:00".into(),
                priority: Some(1),
                categories: vec![" たし ".into(), "たし".into(), "".into()],
                description: "\r\n## ニャ\r\n\r\n## いた\r\n".into(),
                link_workspace_ids: vec![ws.id.clone()],
            })
            .unwrap();
        assert_eq!(saved.assignee_ids, [phj6yuzl.id.clone()]);
        assert_eq!(saved.categories, ["たし"]);
        assert_eq!(saved.description, "## ニャ\n\n## いた");
        assert!(saved.link_workspace_ids.is_empty());
        let draft = s.draft_for(Some(&ws.id), "たしかもあ").unwrap();
        assert_eq!(draft.due.as_deref(), Some("2026-12-20 18:00"));
        assert_eq!(draft.priority, 1);
        let task = s.create_task(Some(&ws.id), &draft).unwrap();
        assert_eq!(task.assignee_ids, [phj6yuzl.id.clone()]);
        assert_eq!(task.categories, ["たし"]);
        assert_eq!(task.description, "## ニャ\n\n## いた");
        assert_eq!(task.status, Status::NeedsAction);
        s.set_task_defaults(&TaskDefaults {
            workspace_id: ws.id.clone(),
            ..Default::default()
        })
        .unwrap();
        assert!(!s.task_defaults(&ws.id).unwrap().has_any());
        assert_eq!(s.task(&task.id).unwrap().priority, 1);
    }

    #[test]
    fn relative_due_follows_the_base_date_of_the_nearest_workspace() {
        let (mut s, ws) = setup();
        let child = s.create_workspace(Some(&ws.id), "会場").unwrap();
        s.set_task_defaults(&TaskDefaults {
            workspace_id: child.id.clone(),
            due: DueRule::Relative { days: -7 },
            ..Default::default()
        })
        .unwrap();
        assert_eq!(s.draft_for(Some(&child.id), "えて").unwrap().due, None);
        s.set_workspace_date(&ws.id, Some("2027-01-03")).unwrap();
        assert_eq!(
            s.draft_for(Some(&child.id), "えて").unwrap().due.as_deref(),
            Some("2026-12-27")
        );
        s.set_workspace_date(&child.id, Some("2026-03-01")).unwrap();
        assert_eq!(
            s.draft_for(Some(&child.id), "えて").unwrap().due.as_deref(),
            Some("2026-02-22")
        );
        s.set_workspace_date(&child.id, None).unwrap();
        assert_eq!(s.workspace(&child.id).unwrap().date, None);
        assert!(matches!(
            s.set_workspace_date(&ws.id, Some("2026-02-30")),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            s.set_workspace_date("に載", None),
            Err(Error::NotFound(_))
        ));
    }

    #[test]
    fn invalid_settings_are_rejected() {
        let (mut s, ws) = setup();
        let with = |f: &dyn Fn(&mut TaskDefaults)| {
            let mut d = TaskDefaults {
                workspace_id: ws.id.clone(),
                ..Default::default()
            };
            f(&mut d);
            d
        };
        let bad = [
            with(&|d| d.due = DueRule::Relative { days: 3651 }),
            with(&|d| d.due = DueRule::Relative { days: -3651 }),
            with(&|d| {
                d.due = DueRule::Fixed {
                    date: "来週".into(),
                }
            }),
            with(&|d| {
                d.due = DueRule::Relative { days: 0 };
                d.due_time = "25:00".into();
            }),
            with(&|d| d.priority = Some(10)),
            with(&|d| d.link_workspace_ids = (0..21).map(|i| format!("w{i}")).collect()),
        ];
        for d in &bad {
            assert!(
                matches!(s.set_task_defaults(d), Err(Error::Invalid(_))),
                "{d:?}"
            );
        }
        assert!(matches!(
            s.set_task_defaults(&with(&|d| d.assignee_ids = vec!["に載".into()])),
            Err(Error::NotFound(_))
        ));
        let ok = s
            .set_task_defaults(&with(&|d| {
                d.due = DueRule::Relative { days: -3650 };
            }))
            .unwrap();
        assert_eq!(ok.due, DueRule::Relative { days: -3650 });
        let none = super::clean(&with(&|d| d.due_time = "09:00".into())).unwrap();
        assert_eq!(none.due_time, "");
    }

    #[test]
    fn removed_people_and_workspaces_drop_out() {
        let (mut s, ws) = setup();
        let other = s.create_workspace(None, "かも").unwrap();
        let phj6yuzl = s.create_person("zcqb7stw", false).unwrap();
        s.set_task_defaults(&TaskDefaults {
            workspace_id: ws.id.clone(),
            assignee_ids: vec![phj6yuzl.id.clone()],
            link_workspace_ids: vec![other.id.clone()],
            priority: Some(5),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(
            s.task_defaults(&ws.id).unwrap().link_workspace_ids,
            [other.id.clone()]
        );
        s.delete_person(&phj6yuzl.id).unwrap();
        s.delete_workspace(&other.id).unwrap();
        let d = s.task_defaults(&ws.id).unwrap();
        assert!(d.assignee_ids.is_empty() && d.link_workspace_ids.is_empty());
        assert_eq!(d.priority, Some(5));
        s.delete_workspace(&ws.id).unwrap();
        assert!(s.all_task_defaults().unwrap().is_empty());
    }

    fn filled(ws: &Workspace, people: &[Id], links: &[Id]) -> WorkspaceSettings {
        WorkspaceSettings {
            date: Some("2027-01-03".into()),
            defaults: TaskDefaults {
                workspace_id: ws.id.clone(),
                assignee_ids: people.to_vec(),
                due: DueRule::Relative { days: -7 },
                due_time: "18:00".into(),
                priority: Some(5),
                categories: vec!["書生".into()],
                description: "吾輩は猫である。".into(),
                link_workspace_ids: links.to_vec(),
            },
        }
    }

    type Touch = fn(&mut WorkspaceSettings);

    #[test]
    fn only_the_touched_settings_replace_newer_ones() {
        let touches: [(&str, Touch); 8] = [
            ("date", |s| s.date = Some("2026-12-20".into())),
            ("assignees", |s| s.defaults.assignee_ids.clear()),
            ("due", |s| {
                s.defaults.due = DueRule::Fixed {
                    date: "2026-12-20".into(),
                }
            }),
            ("time", |s| s.defaults.due_time = "09:30".into()),
            ("priority", |s| s.defaults.priority = None),
            ("labels", |s| s.defaults.categories = vec!["人間".into()]),
            ("description", |s| {
                s.defaults.description = "名前はまだ無い。".into()
            }),
            ("links", |s| s.defaults.link_workspace_ids.clear()),
        ];
        for (mine, touch) in &touches {
            for (theirs, change) in touches.iter().filter(|(name, _)| name != mine) {
                let (mut s, ws) = setup();
                let person = s.create_person("zcqb7stw", false).unwrap().id;
                let link = s.create_workspace(None, "q7xk2mvp").unwrap().id;
                let opened = filled(&ws, &[person], &[link]);
                s.save_workspace_settings(&s.workspace_settings(&ws.id).unwrap(), &opened)
                    .unwrap();
                assert_eq!(s.workspace_settings(&ws.id).unwrap(), opened);

                let mut expected = opened.clone();
                change(&mut expected);
                s.save_workspace_settings(&opened, &expected).unwrap();
                let mut input = opened.clone();
                touch(&mut input);
                s.save_workspace_settings(&opened, &input).unwrap();
                touch(&mut expected);
                assert_eq!(
                    s.workspace_settings(&ws.id).unwrap(),
                    expected,
                    "{mine} の保存で {theirs} が戻る"
                );
            }
        }
    }

    #[test]
    fn people_labels_and_links_added_in_two_places_are_all_kept() {
        let (mut s, ws) = setup();
        let people: Vec<Id> = ["zcqb7stw", "n3vypxli", "h5rd8wkq"]
            .iter()
            .map(|name| s.create_person(name, false).unwrap().id)
            .collect();
        let links: Vec<Id> = ["q7xk2mvp", "b8kt5rwm", "g4xp9nzc"]
            .iter()
            .map(|name| s.create_workspace(None, name).unwrap().id)
            .collect();
        let empty = s.workspace_settings(&ws.id).unwrap();
        let with = |at: &[usize]| {
            let labels = ["書生", "人間", "種族"];
            let mut settings = empty.clone();
            settings.defaults.assignee_ids = at.iter().map(|&ix| people[ix].clone()).collect();
            settings.defaults.link_workspace_ids = at.iter().map(|&ix| links[ix].clone()).collect();
            settings.defaults.categories = at.iter().map(|&ix| labels[ix].to_owned()).collect();
            settings
        };
        let (opened, theirs, mine) = (with(&[0]), with(&[0, 1]), with(&[2]));
        s.save_workspace_settings(&empty, &opened).unwrap();
        s.save_workspace_settings(&opened, &theirs).unwrap();
        s.save_workspace_settings(&opened, &mine).unwrap();
        assert_eq!(s.workspace_settings(&ws.id).unwrap(), with(&[1, 2]));
    }

    #[test]
    fn a_due_or_time_chosen_here_is_kept_when_the_due_was_cleared_elsewhere() {
        let (mut s, ws) = setup();
        let opened = filled(&ws, &[], &[]);
        let mut cleared = opened.clone();
        cleared.defaults.due = DueRule::None;
        let (mut days, mut time) = (opened.clone(), opened.clone());
        days.defaults.due = DueRule::Relative { days: -3 };
        time.defaults.due_time = "09:30".into();
        for mine in [days, time] {
            let now = s.workspace_settings(&ws.id).unwrap();
            s.save_workspace_settings(&now, &opened).unwrap();
            s.save_workspace_settings(&opened, &cleared).unwrap();
            s.save_workspace_settings(&opened, &mine).unwrap();
            assert_eq!(s.workspace_settings(&ws.id).unwrap(), mine);
        }
    }

    #[test]
    fn saving_untouched_settings_writes_nothing() {
        let (mut s, ws) = setup();
        let person = s.create_person("zcqb7stw", false).unwrap().id;
        let empty = s.workspace_settings(&ws.id).unwrap();
        let opened = filled(&ws, &[person], &[]);
        s.save_workspace_settings(&empty, &opened).unwrap();
        let before = s.workspace(&ws.id).unwrap();
        let mut choice = s.quick_draft(Some(&ws.id)).unwrap();
        choice.priority = 9;
        s.remember_quick(Some(&ws.id), &choice).unwrap();
        s.save_workspace_settings(&opened, &opened).unwrap();
        assert_eq!(s.workspace(&ws.id).unwrap(), before);
        assert_eq!(s.workspace_settings(&ws.id).unwrap(), opened);
        assert_eq!(s.quick_draft(Some(&ws.id)).unwrap().priority, 9);
    }

    #[test]
    fn export_and_import_keep_dates_and_defaults() {
        let (mut s, ws) = setup();
        s.set_workspace_date(&ws.id, Some("2027-01-03")).unwrap();
        s.set_task_defaults(&TaskDefaults {
            workspace_id: ws.id.clone(),
            due: DueRule::Relative { days: -3 },
            due_time: "12:00".into(),
            ..Default::default()
        })
        .unwrap();
        let mut zip = std::io::Cursor::new(Vec::new());
        crate::archive::export(&s, &mut zip).unwrap();
        let mut other = Store::open_in_memory().unwrap();
        zip.set_position(0);
        crate::archive::import(&mut other, zip).unwrap();
        assert_eq!(
            other.workspace(&ws.id).unwrap().date.as_deref(),
            Some("2027-01-03")
        );
        assert_eq!(
            other.task_defaults(&ws.id).unwrap(),
            s.task_defaults(&ws.id).unwrap()
        );
        assert_eq!(
            other.draft_for(Some(&ws.id), "x").unwrap().due.as_deref(),
            Some("2026-12-31 12:00")
        );
    }

    #[test]
    fn quick_draft_starts_with_me_and_remembers_the_choice() {
        let mut store = Store::open_in_memory().unwrap();
        store.ensure_self().unwrap();
        let me = store.people().unwrap().remove(0);
        let phj6yuzl = store.create_person("zcqb7stw", false).unwrap();
        let ws = store.create_workspace(None, "仕事").unwrap();

        let draft = store.quick_draft(Some(&ws.id)).unwrap();
        assert_eq!(draft.assignee_ids, vec![me.id.clone()]);
        assert_eq!(
            store.quick_draft(None).unwrap().assignee_ids,
            vec![me.id.clone()]
        );

        let mut chosen = draft.clone();
        chosen.status = Status::InProcess;
        chosen.priority = 1;
        chosen.assignee_ids = vec![phj6yuzl.id.clone()];
        store.remember_quick(Some(&ws.id), &chosen).unwrap();
        let draft = store.quick_draft(Some(&ws.id)).unwrap();
        assert_eq!(draft.status, Status::InProcess);
        assert_eq!(draft.priority, 1);
        assert_eq!(draft.assignee_ids, vec![phj6yuzl.id.clone()]);
        assert_eq!(
            store.quick_draft(None).unwrap().assignee_ids,
            vec![me.id.clone()]
        );
        chosen.assignee_ids.clear();
        store.remember_quick(None, &chosen).unwrap();
        assert!(store.quick_draft(None).unwrap().assignee_ids.is_empty());

        store.delete_person(&phj6yuzl.id).unwrap();
        assert!(store
            .quick_draft(Some(&ws.id))
            .unwrap()
            .assignee_ids
            .is_empty());

        store
            .set_task_defaults(&TaskDefaults {
                workspace_id: ws.id.clone(),
                assignee_ids: vec![me.id.clone()],
                priority: Some(5),
                ..Default::default()
            })
            .unwrap();
        let draft = store.quick_draft(Some(&ws.id)).unwrap();
        assert_eq!(draft.assignee_ids, vec![me.id.clone()]);
        assert_eq!(draft.priority, 5);
        assert_eq!(draft.status, Status::NeedsAction);

        store.remember_quick(Some(&ws.id), &chosen).unwrap();
        store.delete_workspace(&ws.id).unwrap();
        assert_eq!(
            store.setting(&super::quick_key(Some(&ws.id))).unwrap(),
            None
        );
    }

    #[test]
    fn 優先度は9まで入れられる() {
        use super::clean;
        let base = TaskDefaults {
            workspace_id: "w".into(),
            ..Default::default()
        };
        let ok = clean(&TaskDefaults {
            priority: Some(9),
            ..base.clone()
        })
        .unwrap();
        assert_eq!(ok.priority, Some(9));
        assert!(clean(&TaskDefaults {
            priority: Some(10),
            ..base
        })
        .is_err());
    }

    #[test]
    fn 一緒に表示するワークスペースは上限ちょうどまで選べる() {
        use super::clean;
        let links = |n: usize| TaskDefaults {
            workspace_id: "w".into(),
            link_workspace_ids: (0..n).map(|i| format!("l{i}")).collect(),
            ..Default::default()
        };
        assert_eq!(
            clean(&links(MAX_DEFAULT_LINKS))
                .unwrap()
                .link_workspace_ids
                .len(),
            MAX_DEFAULT_LINKS
        );
        assert!(clean(&links(MAX_DEFAULT_LINKS + 1)).is_err());
    }

    #[test]
    fn days_from_the_base_date_are_read_in_half_and_full_width() {
        assert_eq!(super::days("").unwrap(), 0);
        assert_eq!(super::days(" -7 ").unwrap(), -7);
        assert_eq!(super::days("－１４").unwrap(), -14);
        assert_eq!(super::days("＋３").unwrap(), 3);
    }
}
