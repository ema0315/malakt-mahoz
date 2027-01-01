use std::collections::HashMap;

use malakt_words::say;
use rusqlite::{Connection, OptionalExtension};

use crate::{Result, Store};

pub const MAX_STEPS: usize = 100;
pub const MAX_BYTES: i64 = 32 * 1024 * 1024;

const TABLES: &[&str] = &[
    "workspaces",
    "people",
    "person_workspaces",
    "tasks",
    "task_categories",
    "task_urls",
    "task_assignees",
    "comments",
    "changes",
    "blobs",
    "attachments",
    "task_defaults",
    "task_alerts",
    "task_links",
    "tickets",
    "ai_skills",
    "ai_bots",
    "task_repeats",
    "schedules",
    "schedule_files",
    "bot_routines",
    "work_logs",
    "artifacts",
    "artifact_files",
    "catch_rules",
];

fn owner_of(table: &str) -> Option<(Kind, &'static str, Option<&'static str>)> {
    Some(match table {
        "workspaces" => (Kind::Workspace, "id", Some("name")),
        "tasks" => (Kind::Task, "id", Some("title")),
        "schedules" => (Kind::Schedule, "id", Some("title")),
        "artifacts" => (Kind::Artifact, "id", Some("title")),
        "ai_bots" => (Kind::Bot, "id", Some("name")),
        "bot_routines" => (Kind::Routine, "id", Some("name")),
        "ai_skills" => (Kind::Skill, "id", Some("name")),
        "catch_rules" => (Kind::Rule, "id", Some("name")),
        "people" => (Kind::Person, "id", Some("name")),
        "task_categories" | "task_urls" | "task_assignees" | "task_alerts" | "task_links"
        | "task_repeats" | "comments" | "changes" | "attachments" | "tickets" | "work_logs" => {
            (Kind::Task, "task_id", None)
        }
        "task_defaults" => (Kind::Workspace, "workspace_id", None),
        "person_workspaces" => (Kind::Person, "person_id", None),
        "schedule_files" => (Kind::Schedule, "schedule_id", None),
        "artifact_files" => (Kind::Artifact, "artifact_id", None),
        _ => return None,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    Workspace,
    Task,
    Schedule,
    Artifact,
    Bot,
    Routine,
    Skill,
    Rule,
    Person,
}

impl Kind {
    fn named(self) -> (&'static str, &'static str) {
        match self {
            Kind::Workspace => ("workspaces", "name"),
            Kind::Task => ("tasks", "title"),
            Kind::Schedule => ("schedules", "title"),
            Kind::Artifact => ("artifacts", "title"),
            Kind::Bot => ("ai_bots", "name"),
            Kind::Routine => ("bot_routines", "name"),
            Kind::Skill => ("ai_skills", "name"),
            Kind::Rule => ("catch_rules", "name"),
            Kind::Person => ("people", "name"),
        }
    }

    fn of(table: &str) -> Option<Kind> {
        owner_of(table).map(|(kind, _, _)| kind)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    pub question: String,
    pub step: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Change {
    Added,
    Removed,
    Edited,
}

const STAMPS: &[&str] = &["updated_at", "updated_by"];

const KEPT_TABLES: &[&str] = &["artifact_versions", "artifact_objects"];

#[derive(Debug, Clone, Copy)]
struct Step {
    first: i64,
    last: i64,
    bytes: i64,
}

#[derive(Debug, Default)]
pub(crate) struct History {
    undo: Vec<Step>,
    redo: Vec<Step>,
    marked: i64,
    limits: Option<(usize, i64)>,
}

pub(crate) fn install(conn: &Connection) -> Result<()> {
    conn.pragma_update(None, "temp_store", "MEMORY")?;
    conn.execute_batch(
        "CREATE TEMP TABLE undo_log(seq INTEGER PRIMARY KEY AUTOINCREMENT, sql TEXT NOT NULL,
             tbl TEXT NOT NULL, owner TEXT, name TEXT);",
    )?;
    for (table, kept) in TABLES
        .iter()
        .map(|t| (t, false))
        .chain(KEPT_TABLES.iter().map(|t| (t, true)))
    {
        let mut columns: Vec<(String, bool)> = Vec::new();
        {
            let mut stmt = conn.prepare(&format!("PRAGMA main.table_info({table})"))?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                columns.push((row.get(1)?, row.get::<_, i64>(5)? > 0));
            }
        }
        let name = |column: &str| format!("\"{column}\"");
        let key = |row: &str| {
            columns
                .iter()
                .filter(|(_, primary)| *primary)
                .map(|(c, _)| format!("'{}=' || quote({row}.{})", name(c), name(c)))
                .collect::<Vec<_>>()
                .join(" || ' AND ' || ")
        };
        let names = columns
            .iter()
            .map(|(c, _)| name(c))
            .collect::<Vec<_>>()
            .join(", ");
        let values = columns
            .iter()
            .map(|(c, _)| format!("quote(old.{})", name(c)))
            .collect::<Vec<_>>()
            .join(" || ', ' || ");
        let sets = columns
            .iter()
            .map(|(c, _)| {
                let c = name(c);
                let back = if STAMPS.contains(&c.trim_matches('"')) {
                    format!(
                        "', {c}=CASE WHEN {c} IS ' || quote(new.{c}) || ' THEN ' \
                         || quote(old.{c}) || ' ELSE {c} END'"
                    )
                } else {
                    format!("', {c}=' || quote(old.{c})")
                };
                format!("CASE WHEN old.{c} IS new.{c} THEN '' ELSE {back} END")
            })
            .collect::<Vec<_>>()
            .join(" || ");
        let differs = columns
            .iter()
            .map(|(c, _)| format!("old.{} IS NOT new.{}", name(c), name(c)))
            .collect::<Vec<_>>()
            .join(" OR ");
        let noted = |row: &str| match owner_of(table) {
            Some((_, owner, called)) => format!(
                "'{table}', {row}.{owner}, {}",
                called.map_or("NULL".into(), |c| format!("{row}.{c}"))
            ),
            None => format!("'{table}', NULL, NULL"),
        };
        let restore = format!(
            "CREATE TEMP TRIGGER undo_{table}_delete BEFORE DELETE ON main.{table} BEGIN
                 INSERT INTO undo_log(sql, tbl, owner, name)
                 VALUES ('INSERT INTO {table}({names}) VALUES (' || {values} || ')', {old});
             END;",
            old = noted("old"),
        );
        if kept {
            conn.execute_batch(&restore)?;
            continue;
        }
        conn.execute_batch(&format!(
            "CREATE TEMP TRIGGER undo_{table}_insert AFTER INSERT ON main.{table} BEGIN
                 INSERT INTO undo_log(sql, tbl, owner, name)
                 VALUES ('DELETE FROM {table} WHERE ' || {new_key}, {new});
             END;
             CREATE TEMP TRIGGER undo_{table}_update AFTER UPDATE ON main.{table}
             WHEN {differs} BEGIN
                 INSERT INTO undo_log(sql, tbl, owner, name)
                 VALUES ('UPDATE {table} SET ' || SUBSTR({sets}, 3) || ' WHERE ' || {new_key}, {new});
             END;
             {restore}",
            new_key = key("new"),
            new = noted("new"),
        ))?;
    }
    Ok(())
}

impl Store {
    pub fn undo_mark(&mut self) -> Result<()> {
        if let Some(step) = self.undo_tail()? {
            self.history.marked = step.last;
            self.history.undo.push(step);
            let dropped = std::mem::take(&mut self.history.redo);
            self.undo_forget(&dropped)?;
            self.undo_trim()?;
        }
        Ok(())
    }

    pub fn undo_skip(&mut self) -> Result<()> {
        if let Some(step) = self.undo_tail()? {
            self.undo_forget(&[step])?;
            self.history.marked = step.last;
        }
        Ok(())
    }

    pub fn can_undo(&self) -> bool {
        !self.history.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.history.redo.is_empty()
    }

    pub fn undo(&mut self) -> Result<bool> {
        self.undo_mark()?;
        let Some(step) = self.history.undo.pop() else {
            return Ok(false);
        };
        if let Some(back) = self.undo_run(step)? {
            self.history.redo.push(back);
        }
        Ok(true)
    }

    pub fn redo(&mut self) -> Result<bool> {
        self.undo_mark()?;
        let Some(step) = self.history.redo.pop() else {
            return Ok(false);
        };
        if let Some(back) = self.undo_run(step)? {
            self.history.undo.push(back);
            self.undo_trim()?;
        }
        Ok(true)
    }

    pub fn ask_undo(&mut self, redo: bool) -> Result<Option<Ask>> {
        self.undo_mark()?;
        let stack = if redo {
            &self.history.redo
        } else {
            &self.history.undo
        };
        let Some(step) = stack.last().copied() else {
            return Ok(None);
        };
        let subject = self.undo_subject(step, redo)?;
        let question = match subject {
            Some((subject, change)) => {
                let what = match change {
                    Change::Added => say!("追加"; "undo"),
                    Change::Removed => say!("削除"; "undo"),
                    Change::Edited => say!("変更"; "undo"),
                };
                if redo {
                    say!("{subject}の{what}をやり直しますか？", subject, what)
                } else {
                    say!("{subject}の{what}を元に戻しますか？", subject, what)
                }
            }
            None if redo => say!("直前に戻した操作をやり直しますか？").into(),
            None => say!("直前の操作を元に戻しますか？").into(),
        };
        Ok(Some(Ask {
            question,
            step: step.last,
        }))
    }

    fn undo_subject(&self, step: Step, redo: bool) -> Result<Option<(String, Change)>> {
        let mut stmt = self.conn.prepare(
            "SELECT tbl, owner, name, SUBSTR(sql, 1, 6) FROM undo_log
             WHERE seq BETWEEN ?1 AND ?2 AND owner IS NOT NULL ORDER BY seq",
        )?;
        let mut rows = stmt.query([step.first, step.last])?;
        let mut seen: Vec<(Kind, String)> = Vec::new();
        let mut found: HashMap<(Kind, String), (Change, Option<String>)> = HashMap::new();
        while let Some(row) = rows.next()? {
            let table: String = row.get(0)?;
            let Some(kind) = Kind::of(&table) else {
                continue;
            };
            let id: String = row.get(1)?;
            let name: Option<String> = row.get(2)?;
            let verb: String = row.get(3)?;
            let key = (kind, id);
            let entry = found.entry(key.clone()).or_insert_with(|| {
                seen.push(key);
                (Change::Edited, None)
            });
            if table != kind.named().0 {
                continue;
            }
            entry.1 = name.or(entry.1.take());
            entry.0 = match (verb.as_str(), redo) {
                ("INSERT", false) | ("DELETE", true) => Change::Removed,
                ("DELETE", false) | ("INSERT", true) => Change::Added,
                _ => entry.0,
            };
        }
        let rank = |key: &(Kind, String)| {
            let change = found[key].0;
            let order = match (change, key.0) {
                (Change::Edited, Kind::Task) => 0,
                (Change::Edited, kind) => 1 + kind as usize,
                (_, kind) => kind as usize,
            };
            (change == Change::Edited, order)
        };
        let Some(first) = seen.iter().min_by_key(|k| rank(k)) else {
            return Ok(None);
        };
        let change = found[first].0;
        let others = seen
            .iter()
            .filter(|k| k.0 == first.0 && found[*k].0 == change)
            .count()
            - 1;
        let (table, column) = first.0.named();
        let now: Option<String> = self
            .conn
            .query_row(
                &format!("SELECT {column} FROM {table} WHERE id = ?1"),
                [&first.1],
                |r| r.get(0),
            )
            .optional()?;
        let Some(name) = now.or_else(|| found[first].1.clone()) else {
            return Ok(None);
        };
        let subject = if others == 0 {
            say!("「{name}」", name)
        } else {
            say!("「{name}」ほか {n} 件", name, n = others)
        };
        Ok(Some((subject, change)))
    }

    pub(crate) fn forget_undo(&mut self) -> Result<()> {
        let last: Option<i64> = self
            .conn
            .query_row("SELECT MAX(seq) FROM undo_log", [], |r| r.get(0))?;
        self.conn.execute("DELETE FROM undo_log", [])?;
        self.history.undo = Vec::new();
        self.history.redo = Vec::new();
        self.history.marked = self.history.marked.max(last.unwrap_or(0));
        Ok(())
    }

    pub fn set_undo_limits(&mut self, steps: usize, bytes: i64) {
        self.history.limits = Some((steps, bytes));
    }

    pub fn undo_bytes(&self) -> Result<i64> {
        Ok(self.conn.query_row(
            "SELECT COALESCE(SUM(LENGTH(CAST(sql AS BLOB))), 0) FROM undo_log",
            [],
            |r| r.get(0),
        )?)
    }

    fn undo_tail(&self) -> Result<Option<Step>> {
        let (first, last, bytes): (Option<i64>, Option<i64>, i64) = self.conn.query_row(
            "SELECT MIN(seq), MAX(seq), COALESCE(SUM(LENGTH(CAST(sql AS BLOB))), 0)
             FROM undo_log WHERE seq > ?1",
            [self.history.marked],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        Ok(first
            .zip(last)
            .map(|(first, last)| Step { first, last, bytes }))
    }

    fn undo_run(&mut self, step: Step) -> Result<Option<Step>> {
        let actor = self.actor.clone();
        let run = |conn: &mut Connection| -> Result<()> {
            let tx = crate::store::writing(conn)?;
            tx.pragma_update(None, "defer_foreign_keys", "ON")?;
            let sql: Vec<String> = {
                let mut stmt = tx.prepare(
                    "SELECT sql FROM undo_log WHERE seq BETWEEN ?1 AND ?2 ORDER BY seq DESC",
                )?;
                let rows = stmt.query_map([step.first, step.last], |r| r.get(0))?;
                rows.collect::<rusqlite::Result<_>>()?
            };
            tx.execute(
                "DELETE FROM undo_log WHERE seq BETWEEN ?1 AND ?2",
                [step.first, step.last],
            )?;
            for sql in &sql {
                tx.execute_batch(sql)?;
            }
            crate::artifact::history::seal(&tx, &actor, None)?;
            tx.commit()?;
            Ok(())
        };
        if let Err(error) = run(&mut self.conn) {
            self.undo_forget(&[step])?;
            return Err(error);
        }
        let back = self.undo_tail()?;
        if let Some(back) = &back {
            self.history.marked = back.last;
        }
        Ok(back)
    }

    fn undo_forget(&self, steps: &[Step]) -> Result<()> {
        for step in steps {
            self.conn.execute(
                "DELETE FROM undo_log WHERE seq BETWEEN ?1 AND ?2",
                [step.first, step.last],
            )?;
        }
        Ok(())
    }

    fn undo_trim(&mut self) -> Result<()> {
        let (max_steps, max_bytes) = self.history.limits.unwrap_or((MAX_STEPS, MAX_BYTES));
        let total = |h: &History| h.undo.iter().chain(&h.redo).map(|s| s.bytes).sum::<i64>();
        while !self.history.undo.is_empty()
            && (self.history.undo.len() > max_steps || total(&self.history) > max_bytes)
        {
            let old = self.history.undo.remove(0);
            self.undo_forget(&[old])?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::{Scope, Store, TaskDraft, TaskFilter};

    fn draft(title: &str) -> TaskDraft {
        TaskDraft::titled(title)
    }

    fn titles(s: &Store) -> Vec<String> {
        let mut titles: Vec<String> = s
            .tasks(Scope::All, &TaskFilter::default())
            .unwrap()
            .into_iter()
            .map(|t| t.title)
            .collect();
        titles.sort();
        titles
    }

    #[test]
    fn the_question_names_what_comes_back() {
        let mut s = Store::open_in_memory().unwrap();
        let w = s.create_workspace(None, "q7xk2mvp").unwrap();
        s.undo_mark().unwrap();
        let question = |s: &mut Store, redo| s.ask_undo(redo).unwrap().map(|a| a.question);
        let task = s.create_task(Some(&w.id), &draft("k3vn8rtc")).unwrap();
        s.create_task(Some(&w.id), &draft("w4n9zt")).unwrap();
        s.undo_mark().unwrap();
        assert_eq!(
            question(&mut s, false).unwrap(),
            "「k3vn8rtc」ほか 1 件の追加を元に戻しますか？"
        );
        let mut d = TaskDraft::from(&task);
        d.categories = vec!["h3nd8wzr".into()];
        s.update_task(&task.id, &d).unwrap();
        assert_eq!(
            question(&mut s, false).unwrap(),
            "「k3vn8rtc」の変更を元に戻しますか？"
        );
        s.undo_mark().unwrap();
        s.delete_workspace(&w.id).unwrap();
        assert_eq!(
            question(&mut s, false).unwrap(),
            "「q7xk2mvp」の削除を元に戻しますか？"
        );
        assert_eq!(question(&mut s, true), None);
        assert!(s.undo().unwrap());
        assert_eq!(
            question(&mut s, true).unwrap(),
            "「q7xk2mvp」の削除をやり直しますか？"
        );
    }

    #[test]
    fn the_question_names_the_workspace_whose_defaults_changed() {
        let mut s = Store::open_in_memory().unwrap();
        let w = s.create_workspace(None, "q7xk2mvp").unwrap();
        s.undo_mark().unwrap();
        let mut defaults = s.task_defaults(&w.id).unwrap();
        defaults.due = crate::model::DueRule::Fixed {
            date: "2026-12-20".into(),
        };
        s.set_task_defaults(&defaults).unwrap();
        let question = s.ask_undo(false).unwrap().unwrap().question;
        assert!(question.contains("q7xk2mvp"), "{question}");
    }

    #[test]
    fn edits_are_undone_and_redone_step_by_step() {
        let mut s = Store::open_in_memory().unwrap();
        let w = s.create_workspace(None, "W").unwrap();
        s.undo_mark().unwrap();
        let a = s.create_task(Some(&w.id), &draft("a")).unwrap();
        s.undo_mark().unwrap();
        let mut d = TaskDraft::from(&a);
        d.title = "b".into();
        d.categories = vec!["x".into()];
        s.update_task(&a.id, &d).unwrap();
        s.undo_mark().unwrap();

        assert!(s.undo().unwrap());
        let back = s.task(&a.id).unwrap();
        assert_eq!(back.title, "a");
        assert!(back.categories.is_empty());
        assert!(s.edits(&a.id).unwrap().is_empty());
        assert!(s.undo().unwrap());
        assert!(titles(&s).is_empty());
        assert!(s.redo().unwrap());
        assert!(s.redo().unwrap());
        assert_eq!(s.task(&a.id).unwrap().title, "b");
        assert_eq!(s.task(&a.id).unwrap().categories, ["x"]);
        assert!(!s.redo().unwrap());

        assert!(s.undo().unwrap());
        s.create_task(Some(&w.id), &draft("c")).unwrap();
        assert!(!s.redo().unwrap());
        assert_eq!(titles(&s), ["a", "c"]);
    }

    #[test]
    fn undo_puts_back_only_what_this_store_changed() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("q7xk2mvp.db");
        let mut app = Store::open(&path).unwrap();
        let mut tool = Store::open(&path).unwrap();
        let task = app.create_task(None, &draft("k3vn8rtc")).unwrap();
        app.undo_mark().unwrap();
        let mut mine = TaskDraft::from(&task);
        mine.priority = 1;
        app.update_task(&task.id, &mine).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(2));
        let mut theirs = TaskDraft::from(&tool.task(&task.id).unwrap());
        theirs.title = "w4n9zt".into();
        theirs.due = Some("2026-12-27".into());
        let outside = tool.update_task(&task.id, &theirs).unwrap();

        assert!(app.undo().unwrap());
        let back = app.task(&task.id).unwrap();
        assert_eq!(back.priority, task.priority);
        assert_eq!(back.title, "w4n9zt");
        assert_eq!(back.due.as_deref(), Some("2026-12-27"));
        assert_eq!(back.updated_at, outside.updated_at);

        assert!(app.redo().unwrap());
        let again = app.task(&task.id).unwrap();
        assert_eq!((again.priority, again.title.as_str()), (1, "w4n9zt"));
    }

    #[test]
    fn deleting_a_workspace_comes_back_with_everything_in_it() {
        let mut s = Store::open_in_memory().unwrap();
        s.ensure_self().unwrap();
        let me = s.people().unwrap().remove(0);
        let w = s.create_workspace(None, "W").unwrap();
        let child = s.create_workspace(Some(&w.id), "子").unwrap();
        let mut d = draft("親");
        d.assignee_ids = vec![me.id.clone()];
        d.categories = vec!["x".into()];
        let parent = s.create_task(Some(&w.id), &d).unwrap();
        let mut d = draft("子");
        d.parent_id = Some(parent.id.clone());
        let sub = s.create_task(Some(&child.id), &d).unwrap();
        s.add_attachment(&parent.id, None, "a.txt", b"hello")
            .unwrap();
        s.undo_mark().unwrap();

        s.delete_workspace(&w.id).unwrap();
        assert!(titles(&s).is_empty());
        assert!(s.undo().unwrap());
        assert_eq!(s.workspaces().unwrap().len(), 2);
        let back = s.task(&parent.id).unwrap();
        assert_eq!(back.assignee_ids, [me.id.clone()]);
        assert_eq!(back.categories, ["x"]);
        assert_eq!(s.task(&sub.id).unwrap().parent_id, Some(parent.id.clone()));
        let files = s.attachments(&parent.id).unwrap();
        assert_eq!(s.attachment_data(&files[0].id).unwrap(), b"hello");

        assert!(s.redo().unwrap());
        assert!(s.workspaces().unwrap().is_empty());
        assert_eq!(s.usage().unwrap().attachment_bytes, 0);
    }

    #[test]
    fn history_is_capped_by_steps_and_bytes() {
        let mut s = Store::open_in_memory().unwrap();
        s.set_undo_limits(3, 1024 * 1024);
        for n in 0..10 {
            s.create_task(None, &draft(&format!("t{n}"))).unwrap();
            s.undo_mark().unwrap();
        }
        for _ in 0..3 {
            assert!(s.undo().unwrap());
        }
        assert!(!s.undo().unwrap());
        assert_eq!(titles(&s).len(), 7);

        let mut s = Store::open_in_memory().unwrap();
        s.set_undo_limits(100, 2000);
        let t = s.create_task(None, &draft("えて煮")).unwrap();
        s.undo_mark().unwrap();
        let mut d = TaskDraft::from(&t);
        d.description = "あ".repeat(2000);
        s.update_task(&t.id, &d).unwrap();
        s.undo_mark().unwrap();
        d.description = String::new();
        s.update_task(&t.id, &d).unwrap();
        s.undo_mark().unwrap();
        assert_eq!(s.undo_bytes().unwrap(), 0);
        assert!(!s.undo().unwrap());
    }

    #[test]
    fn 戻せる記録の上限() {
        assert_eq!(super::MAX_STEPS, 100);
        assert_eq!(super::MAX_BYTES, 33_554_432);
    }

    #[test]
    fn 戻せるかとやり直せるかは記録の有無で決まる() {
        let mut s = Store::open_in_memory().unwrap();
        assert!(!s.can_undo());
        assert!(!s.can_redo());
        assert_eq!(s.undo_bytes().unwrap(), 0);
        s.create_task(None, &draft("a")).unwrap();
        s.undo_mark().unwrap();
        assert!(s.can_undo());
        assert!(!s.can_redo());
        assert!(s.undo_bytes().unwrap() > 0);
        assert!(s.undo().unwrap());
        assert!(!s.can_undo());
        assert!(s.can_redo());
        assert!(s.redo().unwrap());
        assert!(s.can_undo());
        assert!(!s.can_redo());
    }

    #[test]
    fn 段数の上限ちょうどまでは残る() {
        let mut s = Store::open_in_memory().unwrap();
        s.set_undo_limits(2, i64::MAX);
        for title in ["a", "b", "c"] {
            s.create_task(None, &draft(title)).unwrap();
            s.undo_mark().unwrap();
        }
        assert!(s.undo().unwrap());
        assert!(s.undo().unwrap());
        assert!(!s.undo().unwrap());
        assert_eq!(titles(&s), ["a"]);
    }
}
