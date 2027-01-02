use std::collections::HashMap;

use chrono::Duration;
use malakt_words::{mark, say, tell};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use crate::model::*;
use crate::repeat::{date, Rule};
use crate::task_events::TaskEventKind;
use crate::text::{normalize, normalize_line};
use crate::{Error, Result, Store};

pub const NEW_NAME: &str = mark!("新規ルーティン");
pub const NEW_TIME: &str = "09:00";
pub const USUAL_BRANCH: &str = "main";
pub const BRANCH_CHECK_SECS: i64 = 300;

#[derive(Debug, Default)]
pub struct Looked(HashMap<Id, i64>);

impl Looked {
    pub fn due(&mut self, id: &str, now: i64) -> bool {
        let due = self
            .0
            .get(id)
            .is_none_or(|at| now - at >= BRANCH_CHECK_SECS);
        if due {
            self.0.insert(id.to_owned(), now);
        }
        due
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Routine {
    pub id: Id,
    pub workspace_id: Option<Id>,
    pub bot_id: Id,
    pub name: String,
    pub rule: Rule,
    #[serde(default)]
    pub prompt: String,
    #[serde(default)]
    pub repo: String,
    #[serde(default)]
    pub branch: String,
    #[serde(default)]
    pub hook: bool,
    #[serde(default)]
    pub watch: String,
    #[serde(default)]
    pub task: Option<TaskEventKind>,
    pub enabled: bool,
    pub next_at: String,
    pub position: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RoutinePatch {
    pub name: Option<String>,
    pub bot_id: Option<Id>,
    pub rule: Option<Rule>,
    pub prompt: Option<String>,
    pub repo: Option<String>,
    pub branch: Option<String>,
    pub hook: Option<bool>,
    pub watch: Option<String>,
    pub task: Option<Option<TaskEventKind>>,
    pub enabled: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Next {
    Asked(Routine),
    Due(Routine),
}

struct Round {
    at: String,
    last: Option<String>,
    skipped: Vec<String>,
    next: Option<String>,
    run: bool,
}

const COLUMNS: &str = "id, workspace_id, bot_id, name, rule, prompt, enabled, next_at, \
                       position, created_at, updated_at, repo, branch, hook, watch, on_task";

fn from_row(r: &Row) -> rusqlite::Result<Routine> {
    let rule: String = r.get(4)?;
    Ok(Routine {
        id: r.get(0)?,
        workspace_id: r.get(1)?,
        bot_id: r.get(2)?,
        name: r.get(3)?,
        rule: serde_json::from_str(&rule).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(4, rusqlite::types::Type::Text, Box::new(e))
        })?,
        prompt: r.get(5)?,
        enabled: r.get(6)?,
        next_at: r.get(7)?,
        position: r.get(8)?,
        created_at: r.get(9)?,
        updated_at: r.get(10)?,
        repo: r.get(11)?,
        branch: r.get(12)?,
        hook: r.get(13)?,
        watch: r.get(14)?,
        task: TaskEventKind::parse(r.get_ref(15)?.as_str()?),
    })
}

pub(crate) fn save(conn: &Connection, r: &Routine) -> Result<()> {
    conn.prepare_cached(&format!(
        "INSERT INTO bot_routines({COLUMNS}) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16) \
         ON CONFLICT(id) DO UPDATE SET workspace_id = excluded.workspace_id, \
         bot_id = excluded.bot_id, name = excluded.name, rule = excluded.rule, \
         prompt = excluded.prompt, enabled = excluded.enabled, next_at = excluded.next_at, \
         position = excluded.position, created_at = excluded.created_at, \
         updated_at = excluded.updated_at, repo = excluded.repo, branch = excluded.branch, \
         hook = excluded.hook, watch = excluded.watch, on_task = excluded.on_task"
    ))?
    .execute(params![
        r.id,
        r.workspace_id,
        r.bot_id,
        r.name,
        serde_json::to_string(&r.rule)?,
        r.prompt,
        r.enabled,
        r.next_at,
        r.position,
        r.created_at,
        r.updated_at,
        r.repo,
        r.branch,
        r.hook,
        r.watch,
        r.task.map_or("", TaskEventKind::as_str)
    ])?;
    Ok(())
}

fn clean_name(name: &str) -> Result<String> {
    let name = normalize_line(name);
    if name.is_empty() {
        return Err(Error::Invalid(say!("ルーティンの名前が空です").into()));
    }
    Ok(name)
}

fn clean_prompt(text: &str) -> String {
    normalize(text).trim().to_owned()
}

fn clean_repo(text: &str) -> Result<String> {
    let text = text.trim();
    let slug = text
        .strip_prefix("https://github.com/")
        .unwrap_or(text)
        .trim_end_matches('/')
        .trim_end_matches(".git");
    let part = |p: &str| {
        !p.is_empty()
            && p != ".."
            && p.chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    };
    let named = slug
        .split_once('/')
        .is_some_and(|(owner, name)| part(owner) && part(name));
    if !text.is_empty() && !named {
        return Err(Error::Invalid(say!(
            "リポジトリは owner/name か GitHub の URL で指定してください: {repo}",
            repo = text
        )));
    }
    Ok(slug.to_owned())
}

fn clean_branch(repo: &str, text: &str) -> Result<String> {
    let text = text.trim();
    if text.contains(|c: char| c.is_whitespace() || "?#%\\".contains(c)) || text.contains("..") {
        return Err(Error::Invalid(say!(
            "ブランチの名前が正しくありません: {branch}",
            branch = text
        )));
    }
    Ok(match text {
        "" if !repo.is_empty() => USUAL_BRANCH.to_owned(),
        _ => text.to_owned(),
    })
}

fn clean_watch(text: &str) -> Result<String> {
    let text = text.trim();
    let part = |p: &str| {
        !p.is_empty()
            && p.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    };
    let named = text
        .split_once('/')
        .is_some_and(|(plugin, watch)| part(plugin) && part(watch));
    if !text.is_empty() && !named {
        return Err(Error::Invalid(say!(
            "定期実行はプラグインの ID/定期実行の ID で指定してください: {watch}",
            watch = text
        )));
    }
    Ok(text.to_owned())
}

pub fn head_args(repo: &str, branch: &str) -> Vec<String> {
    vec!["api".into(), format!("repos/{repo}/git/ref/heads/{branch}")]
}

pub fn parse_head(output: &str) -> Result<String> {
    serde_json::from_str::<serde_json::Value>(output)
        .ok()
        .and_then(|told| told["object"]["sha"].as_str().map(str::to_owned))
        .ok_or_else(|| Error::Invalid(say!("最新のコミットを読み取れませんでした").into()))
}

impl Routine {
    pub fn look_key(&self) -> String {
        [&self.id, &self.repo, &self.branch, &self.watch]
            .map(String::as_str)
            .join("\n")
    }

    pub fn watches(&self) -> bool {
        !self.repo.is_empty() || !self.watch.is_empty()
    }

    pub fn timed(&self) -> bool {
        !self.hook && !self.watches() && self.task.is_none()
    }

    pub fn trigger_label(&self) -> String {
        if let Some(kind) = self.task {
            kind.label()
        } else if self.hook {
            "Webhook".to_owned()
        } else if !self.watch.is_empty() {
            say!("{watch} の変化", watch = self.watch)
        } else if self.watches() {
            say!(
                "{repo} の {branch} の更新",
                repo = self.repo,
                branch = self.branch
            )
        } else {
            self.rule.label()
        }
    }

    fn watched(&self) -> String {
        match self.watch.is_empty() {
            true => format!("{} {}", self.repo, self.branch),
            false => format!("plugin {}", self.watch),
        }
    }
}

pub fn clean(r: &Routine) -> Result<Routine> {
    if r.id.is_empty() || r.bot_id.is_empty() || !is_valid_when(&r.next_at) {
        return Err(Error::Invalid(say!(
            "ルーティン「{name}」が正しくありません",
            name = r.name
        )));
    }
    Ok(Routine {
        name: clean_name(&r.name)?,
        rule: r.rule.clean()?,
        prompt: clean_prompt(&r.prompt),
        repo: clean_repo(&r.repo)?,
        branch: clean_branch(&r.repo, &r.branch)?,
        watch: clean_watch(&r.watch)?,
        ..r.clone()
    })
}

fn next_at(rule: &Rule, now: &str) -> Result<String> {
    let today = date(date_of(now))
        .ok_or_else(|| Error::Invalid(say!("日時が正しくありません: {now}", now)))?;
    let before = today - Duration::days(1);
    rule.upcoming(before, now)
        .map(|d| rule.when(d))
        .ok_or_else(|| Error::Invalid(say!("次の回が見つかりません").into()))
}

impl Store {
    pub fn routines(&self, workspace: Option<&str>) -> Result<Vec<Routine>> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {COLUMNS} FROM bot_routines WHERE workspace_id IS ?1 ORDER BY position, id"
        ))?;
        let rows = stmt.query_map(params![workspace], from_row)?;
        let listed: Vec<_> = rows.collect::<rusqlite::Result<_>>()?;
        self.know(listed.iter().map(|one| (&one.id, &one.name)));
        Ok(listed)
    }

    pub fn all_routines(&self) -> Result<Vec<Routine>> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {COLUMNS} FROM bot_routines ORDER BY position, id"
        ))?;
        let rows = stmt.query_map([], from_row)?;
        let listed: Vec<_> = rows.collect::<rusqlite::Result<_>>()?;
        self.know(listed.iter().map(|one| (&one.id, &one.name)));
        Ok(listed)
    }

    pub fn routine(&self, id: &str) -> Result<Routine> {
        self.conn
            .prepare_cached(&format!("SELECT {COLUMNS} FROM bot_routines WHERE id = ?1"))?
            .query_row(params![id], from_row)
            .optional()?
            .ok_or_else(|| self.missing(id, say!("ルーティン"; "in")))
    }

    pub fn create_routine(
        &mut self,
        workspace: Option<&str>,
        bot: Option<&str>,
        name: &str,
        rule: Option<&Rule>,
        now: &str,
    ) -> Result<Routine> {
        if let Some(id) = workspace {
            self.workspace(id)?;
        }
        let bot_id = self.ai_bot_or_main(bot)?.id;
        if bot.is_some_and(|id| id != bot_id) {
            return Err(self.missing(bot.unwrap_or_default(), "bot"));
        }
        let name = if name.trim().is_empty() {
            tell(NEW_NAME).to_owned()
        } else {
            clean_name(name)?
        };
        let rule = match rule {
            Some(rule) => rule.clean()?,
            None => Rule {
                time: Some(NEW_TIME.into()),
                ..Rule::weekly(date_of(now))
            }
            .clean()?,
        };
        let next_at = next_at(&rule, now)?;
        let last: Option<i64> = self.conn.query_row(
            "SELECT MAX(position) FROM bot_routines WHERE workspace_id IS ?1",
            params![workspace],
            |r| r.get(0),
        )?;
        let now_ms = now_ms();
        let routine = Routine {
            id: new_id(),
            workspace_id: workspace.map(str::to_owned),
            bot_id,
            name,
            rule,
            prompt: String::new(),
            repo: String::new(),
            branch: String::new(),
            hook: false,
            watch: String::new(),
            task: None,
            enabled: true,
            next_at,
            position: last.map_or(0, |p| p + 1),
            created_at: now_ms,
            updated_at: now_ms,
        };
        save(&self.conn, &routine)?;
        Ok(routine)
    }

    pub fn update_routine(&mut self, id: &str, patch: &RoutinePatch, now: &str) -> Result<Routine> {
        let mut r = self.routine(id)?;
        let before = r.clone();
        if let Some(name) = &patch.name {
            r.name = clean_name(name)?;
        }
        if let Some(bot) = &patch.bot_id {
            r.bot_id = self.ai_bot(bot)?.id;
        }
        if let Some(rule) = &patch.rule {
            r.rule = rule.clean()?;
        }
        if let Some(prompt) = &patch.prompt {
            r.prompt = clean_prompt(prompt);
        }
        if let Some(enabled) = patch.enabled {
            r.enabled = enabled;
        }
        if let Some(hook) = patch.hook {
            r.hook = hook;
            if hook {
                r.task = None;
            }
        }
        if let Some(task) = patch.task {
            r.task = task;
            if task.is_some() {
                r.hook = false;
                r.watch.clear();
            }
        }
        if let Some(repo) = &patch.repo {
            r.repo = clean_repo(repo)?;
            if !r.repo.is_empty() {
                r.task = None;
            }
        }
        if patch.task.flatten().is_some() {
            r.repo.clear();
        }
        if patch.repo.is_some() || patch.branch.is_some() || patch.task.is_some() {
            let branch = patch.branch.as_deref().unwrap_or(&r.branch);
            r.branch = clean_branch(&r.repo, branch)?;
        }
        if let Some(watch) = &patch.watch {
            r.watch = clean_watch(watch)?;
        }
        if patch.watch.is_some() && !r.watch.is_empty() {
            r.task = None;
            r.hook = false;
            r.repo.clear();
            r.branch.clear();
        } else if patch.repo.is_some() && !r.repo.is_empty() {
            r.watch.clear();
        }
        if patch.hook == Some(true) {
            r.watch.clear();
        }
        let moved = r.watched() != before.watched();
        let resumed = r.enabled && !before.enabled;
        let switched = r.task != before.task;
        let back = before.hook && !r.hook;
        if r.rule != before.rule || resumed || ((back || moved || switched) && r.timed()) {
            r.next_at = next_at(&r.rule, now)?;
        }
        if r == before {
            return Ok(r);
        }
        r.updated_at = now_ms();
        save(&self.conn, &r)?;
        if moved || resumed {
            self.conn.execute(
                "DELETE FROM routine_head WHERE routine_id = ?1",
                params![id],
            )?;
        }
        if switched || resumed {
            self.forget_task_events(id)?;
        }
        Ok(r)
    }

    pub fn watched_routines(&self) -> Result<Vec<Routine>> {
        let listed: Vec<Routine> = self
            .conn
            .prepare_cached(&format!(
                "SELECT {COLUMNS} FROM bot_routines \
                 WHERE enabled = 1 AND hook = 0 AND (repo != '' OR watch != '') AND prompt != '' \
                 ORDER BY position, id"
            ))?
            .query_map([], from_row)?
            .collect::<rusqlite::Result<_>>()?;
        Ok(listed)
    }

    pub fn see_head(&mut self, read: &Routine, head: &str) -> Result<bool> {
        let now = self.routine(&read.id)?;
        if !now.enabled || now.watched() != read.watched() {
            return Ok(false);
        }
        let seen: Option<String> = self
            .conn
            .prepare_cached("SELECT head FROM routine_head WHERE routine_id = ?1 AND watched = ?2")?
            .query_row(params![now.id, now.watched()], |row| row.get(0))
            .optional()?;
        if seen.as_deref() == Some(head) {
            return Ok(false);
        }
        self.conn.execute(
            "INSERT INTO routine_head(routine_id, watched, head, before) VALUES (?1, ?2, ?3, ?4) \
             ON CONFLICT(routine_id) DO UPDATE SET watched = excluded.watched, \
             head = excluded.head, before = excluded.before",
            params![
                now.id,
                now.watched(),
                head,
                seen.as_deref().unwrap_or_default()
            ],
        )?;
        if seen.is_none() {
            return Ok(false);
        }
        self.run_routine_now(&now.id)?;
        Ok(true)
    }

    pub(crate) fn routine_heads(&self, r: &Routine) -> Result<Option<(String, String)>> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT before, head FROM routine_head WHERE routine_id = ?1 AND watched = ?2",
            )?
            .query_row(params![r.id, r.watched()], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .optional()?)
    }

    pub(crate) fn task_routines(&self) -> Result<Vec<Routine>> {
        let listed: Vec<Routine> = self
            .conn
            .prepare_cached(&format!(
                "SELECT {COLUMNS} FROM bot_routines \
                 WHERE enabled = 1 AND on_task != '' ORDER BY position, id"
            ))?
            .query_map([], from_row)?
            .collect::<rusqlite::Result<_>>()?;
        Ok(listed)
    }

    pub fn delete_routine(&mut self, id: &str) -> Result<()> {
        let n = self
            .conn
            .execute("DELETE FROM bot_routines WHERE id = ?1", params![id])?;
        if n == 0 {
            return Err(self.missing(id, say!("ルーティン"; "in")));
        }
        Ok(())
    }

    pub fn run_routine_now(&mut self, id: &str) -> Result<Routine> {
        let r = self.routine(id)?;
        if r.prompt.is_empty() {
            return Err(Error::Invalid(say!(
                "ルーティン「{name}」は指示が空なので実行できません",
                name = r.name
            )));
        }
        self.conn.execute(
            "UPDATE routine_task SET found = '' WHERE routine_id = ?1 \
             AND NOT EXISTS(SELECT 1 FROM routine_now WHERE routine_id = ?1)",
            params![id],
        )?;
        self.forget_taken_hook(id)?;
        self.queue_routine(id)?;
        Ok(r)
    }

    fn queue_routine(&mut self, id: &str) -> Result<()> {
        self.undo_mark()?;
        let queued = self.conn.execute(
            "INSERT OR REPLACE INTO routine_now(routine_id, created_at) VALUES (?1, ?2)",
            params![id, now_ms()],
        );
        self.undo_skip()?;
        queued?;
        Ok(())
    }

    fn forget_taken_hook(&mut self, id: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM routine_hook WHERE routine_id = ?1 \
             AND routine_id NOT IN (SELECT routine_id FROM routine_now)",
            params![id],
        )?;
        Ok(())
    }

    pub fn receive_hook(&mut self, id: &str, body: &str) -> Result<bool> {
        let r = self.routine(id)?;
        if !r.hook || !r.enabled || r.prompt.is_empty() {
            return Ok(false);
        }
        self.forget_taken_hook(id)?;
        self.conn.execute(
            "INSERT INTO routine_hook(routine_id, body) VALUES (?1, ?2) \
             ON CONFLICT(routine_id) DO UPDATE SET body = body || char(10) || excluded.body",
            params![id, body],
        )?;
        self.queue_routine(id)?;
        Ok(true)
    }

    pub(crate) fn hooked_body(&self, r: &Routine) -> Result<Option<String>> {
        Ok(self
            .conn
            .prepare_cached("SELECT body FROM routine_hook WHERE routine_id = ?1")?
            .query_row(params![r.id], |row| row.get(0))
            .optional()?)
    }

    pub fn routine_due(&self, now: &str) -> Result<bool> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM bot_routines WHERE enabled = 1 AND repo = '' \
                 AND hook = 0 AND watch = '' AND on_task = '' AND next_at <= ?1) \
                 OR EXISTS(SELECT 1 FROM routine_now) \
                 OR EXISTS(SELECT 1 FROM bot_routines r \
                 LEFT JOIN routine_task s ON s.routine_id = r.id \
                 WHERE r.enabled = 1 AND r.on_task != '' AND (s.seen IS NULL \
                 OR EXISTS(SELECT 1 FROM task_feed WHERE seq > s.seen)))",
            )?
            .query_row(params![now], |r| r.get(0))?)
    }

    pub fn next_routine(&mut self, now: &str) -> Result<Option<Next>> {
        self.next_routine_of(now, |_, _| true)
    }

    pub(crate) fn next_routine_of(
        &mut self,
        now: &str,
        runs: impl Fn(&Store, &Routine) -> bool,
    ) -> Result<Option<Next>> {
        self.see_task_events()?;
        let asked: Vec<Id> = self
            .conn
            .prepare_cached("SELECT routine_id FROM routine_now ORDER BY created_at")?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        for id in asked {
            let routine = self.routine(&id)?;
            if runs(self, &routine) {
                return Ok(Some(Next::Asked(routine)));
            }
        }
        let due: Vec<Routine> = self
            .conn
            .prepare_cached(&format!(
                "SELECT {COLUMNS} FROM bot_routines WHERE enabled = 1 AND repo = '' AND hook = 0 AND watch = '' \
                 AND on_task = '' AND next_at <= ?1 \
                 ORDER BY next_at, id"
            ))?
            .query_map(params![now], from_row)?
            .collect::<rusqlite::Result<_>>()?;
        for routine in due {
            if !runs(self, &routine) {
                continue;
            }
            if self.round(&routine, now)?.run {
                return Ok(Some(Next::Due(routine)));
            }
            self.advance_unmarked(routine, now)?;
        }
        Ok(None)
    }

    pub fn take_asked_routine(&mut self, id: &str) -> Result<bool> {
        self.undo_mark()?;
        let taken = self
            .conn
            .execute("DELETE FROM routine_now WHERE routine_id = ?1", params![id]);
        self.undo_skip()?;
        Ok(taken? > 0)
    }

    pub fn webhook_run(&self, r: &Routine) -> Result<bool> {
        Ok(r.hook && self.hooked_body(r)?.is_some())
    }

    pub fn claim_routine(&mut self, now: &str) -> Result<Option<Routine>> {
        self.claim_routine_unless(now, |_, _| false)
    }

    pub fn claim_routine_unless(
        &mut self,
        now: &str,
        held: impl Fn(&Store, &Routine) -> bool,
    ) -> Result<Option<Routine>> {
        loop {
            match self.next_routine_of(now, |s, r| !held(s, r))? {
                None => return Ok(None),
                Some(Next::Asked(routine)) => {
                    self.take_asked_routine(&routine.id)?;
                    return Ok(Some(routine));
                }
                Some(Next::Due(routine)) => {
                    if let Some(routine) = self.advance_unmarked(routine, now)? {
                        return Ok(Some(routine));
                    }
                }
            }
        }
    }

    pub(crate) fn advance_unmarked(
        &mut self,
        routine: Routine,
        now: &str,
    ) -> Result<Option<Routine>> {
        self.undo_mark()?;
        let claimed = self.advance_routine(routine, now);
        self.undo_skip()?;
        claimed
    }

    pub fn finish_due_routine(&mut self, id: &str, shown_at: &str, now: &str) -> Result<bool> {
        let current = self.all_routines()?.into_iter().find(|r| r.id == id);
        let due = current.filter(|r| r.enabled && r.next_at == shown_at && shown_at <= now);
        let Some(r) = due else {
            return Ok(false);
        };
        self.advance_routine(r, now)?;
        Ok(true)
    }

    fn round(&self, r: &Routine, now: &str) -> Result<Round> {
        let rule = &r.rule;
        let Some(mut day) = date(date_of(&r.next_at)) else {
            return Err(Error::Invalid(say!(
                "ルーティン「{name}」の次の時刻が正しくありません: {at}",
                name = r.name,
                at = r.next_at
            )));
        };
        let mut skipped = Vec::new();
        while let Some(next) = rule
            .next_after(day)
            .filter(|d| rule.when(*d).as_str() <= now)
        {
            skipped.push(rule.when(day));
            day = next;
        }
        let at = rule.when(day);
        let last: Option<String> = self
            .conn
            .prepare_cached("SELECT at FROM routine_last WHERE routine_id = ?1")?
            .query_row(params![r.id], |row| row.get(0))
            .optional()?;
        let started_already = last.as_deref().is_some_and(|last| last >= at.as_str());
        let run = !started_already && !r.prompt.is_empty();
        let next = rule.next_after(day).map(|day| rule.when(day));
        Ok(Round {
            at,
            last,
            skipped,
            next,
            run,
        })
    }

    fn advance_routine(&mut self, mut r: Routine, now: &str) -> Result<Option<Routine>> {
        let Round {
            at,
            last,
            mut skipped,
            next,
            run,
        } = self.round(&r, now)?;
        let tx = crate::store::writing(&mut self.conn)?;
        if run {
            tx.execute(
                "INSERT INTO routine_last(routine_id, at) VALUES (?1, ?2) \
                 ON CONFLICT(routine_id) DO UPDATE SET at = excluded.at",
                params![r.id, at],
            )?;
            skipped.retain(|at| last.as_deref().is_none_or(|last| last < at.as_str()));
            crate::missed::note(
                &tx,
                &crate::missed::Late {
                    what: say!("ルーティン"),
                    id: &r.id,
                    name: &r.name,
                    at: &at,
                    skipped: &skipped,
                    now,
                    done: say!("始めました"; "late"),
                    left: say!("実行していない回"),
                    task_id: None,
                },
            )?;
        }
        match next {
            Some(next) => r.next_at = next,
            None => r.enabled = false,
        }
        r.updated_at = now_ms();
        save(&tx, &r)?;
        tx.commit()?;
        Ok(run.then_some(r))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (Store, Id) {
        let mut s = Store::open_in_memory().unwrap();
        let ws = s.create_workspace(None, "仕事").unwrap();
        (s, ws.id)
    }

    #[test]
    fn a_routine_exported_without_triggers_reads_with_none() {
        let old = serde_json::json!({
            "id": "q7xk2mvp", "workspace_id": null, "bot_id": "w4n9zt",
            "name": "k3vn8rtc", "rule": Rule::weekly("2026-03-02"), "enabled": true,
            "next_at": "2026-03-02", "position": 0, "created_at": 0, "updated_at": 0,
        });
        let routine: Routine = serde_json::from_value(old).unwrap();
        assert_eq!(
            (
                routine.repo,
                routine.branch,
                routine.hook,
                routine.watch,
                routine.task
            ),
            (String::new(), String::new(), false, String::new(), None)
        );
    }

    fn weekly_at(from: &str, time: &str) -> Rule {
        Rule {
            time: Some(time.into()),
            ..Rule::weekly(from)
        }
    }

    fn prompt(text: &str) -> RoutinePatch {
        RoutinePatch {
            prompt: Some(text.into()),
            ..RoutinePatch::default()
        }
    }

    #[test]
    fn the_next_routine_waits_until_it_is_taken_and_one_asked_for_comes_first() {
        let (mut s, ws) = store();
        let now = "2026-11-30 08:00";
        let mut made = |name: &str, text: &str| {
            let rule = weekly_at("2026-11-30", "09:00");
            let r = s
                .create_routine(Some(&ws), None, name, Some(&rule), now)
                .unwrap();
            s.update_routine(&r.id, &prompt(text), now).unwrap()
        };
        let empty = made("k3vn8rtc", "");
        let due = made("h3nd8wzr", "名前はまだ無い。");
        assert_eq!(s.next_routine(now).unwrap(), None);
        let later = "2026-11-30 09:00";
        for _ in 0..2 {
            assert_eq!(s.next_routine(later).unwrap(), Some(Next::Due(due.clone())));
        }
        assert!(s.routine(&empty.id).unwrap().next_at.as_str() > later);
        s.run_routine_now(&due.id).unwrap();
        assert_eq!(
            s.next_routine(later).unwrap(),
            Some(Next::Asked(due.clone()))
        );
        assert!(s.take_asked_routine(&due.id).unwrap());
        assert!(!s.take_asked_routine(&due.id).unwrap());
        assert!(s.finish_due_routine(&due.id, &due.next_at, later).unwrap());
        assert_eq!(s.next_routine(later).unwrap(), None);
    }

    #[test]
    fn a_branch_routine_runs_only_when_the_head_moves() {
        let (mut s, ws) = store();
        let now = "2026-11-30 08:00";
        let r = s
            .create_routine(Some(&ws), None, "h3nd8wzr", None, now)
            .unwrap();
        let patch = RoutinePatch {
            repo: Some("https://github.com/q7xk2m/t4hz9w.git".into()),
            ..prompt("吾輩は猫である。")
        };
        let r = s.update_routine(&r.id, &patch, now).unwrap();
        assert_eq!(
            (r.repo.as_str(), r.branch.as_str()),
            ("q7xk2m/t4hz9w", "main")
        );
        let later = "2026-12-30 09:00";
        assert!(!s.routine_due(later).unwrap());
        assert_eq!(s.watched_routines().unwrap(), [r.clone()]);
        assert!(!s.see_head(&r, "w4n9zt").unwrap());
        assert!(!s.see_head(&r, "w4n9zt").unwrap());
        assert_eq!(s.next_routine(later).unwrap(), None);
        assert!(s.see_head(&r, "h8mk45").unwrap());
        let place = r.place(&s).unwrap();
        assert!(place.contains("w4n9zt") && place.contains("h8mk45"));
        assert_eq!(s.claim_routine(later).unwrap(), Some(r.clone()));
        assert_eq!(s.claim_routine(later).unwrap(), None);
        let other = RoutinePatch {
            branch: Some("k3vn8rtc".into()),
            ..RoutinePatch::default()
        };
        let moved = s.update_routine(&r.id, &other, now).unwrap();
        assert!(!s.see_head(&r, "m2kx9pqa").unwrap());
        assert!(!s.see_head(&moved, "m2kx9pqa").unwrap());
        let off = RoutinePatch {
            enabled: Some(false),
            ..RoutinePatch::default()
        };
        s.update_routine(&r.id, &off, now).unwrap();
        assert!(!s.see_head(&moved, "t4hz9w").unwrap());
        assert!(s.watched_routines().unwrap().is_empty());
    }

    #[test]
    fn a_plugin_routine_runs_only_when_the_state_changes() {
        let (mut s, ws) = store();
        let now = "2026-11-30 08:00";
        let r = s
            .create_routine(Some(&ws), None, "h3nd8wzr", None, now)
            .unwrap();
        let on_branch = RoutinePatch {
            repo: Some("q7xk2m/t4hz9w".into()),
            ..prompt("吾輩は猫である。")
        };
        s.update_routine(&r.id, &on_branch, now).unwrap();
        let on_plugin = RoutinePatch {
            watch: Some("q7xk2mvp/k3vn8rtc".into()),
            ..RoutinePatch::default()
        };
        let r = s.update_routine(&r.id, &on_plugin, now).unwrap();
        assert_eq!((r.repo.as_str(), r.branch.as_str()), ("", ""));
        let later = "2026-12-30 09:00";
        assert!(!s.routine_due(later).unwrap());
        assert_eq!(s.watched_routines().unwrap(), [r.clone()]);
        assert!(!s.see_head(&r, "w4n9zt").unwrap());
        assert!(!s.see_head(&r, "w4n9zt").unwrap());
        assert!(s.see_head(&r, "h8mk45").unwrap());
        let place = r.place(&s).unwrap();
        assert!(place.contains("w4n9zt") && place.contains("h8mk45"));
        let back = RoutinePatch {
            repo: Some("q7xk2m/t4hz9w".into()),
            ..RoutinePatch::default()
        };
        let moved = s.update_routine(&r.id, &back, now).unwrap();
        assert_eq!(moved.watch, "");
        assert!(!s.see_head(&r, "m2kx9pqa").unwrap());
        assert!(clean_watch("q7xk2mvp").is_err());
    }

    #[test]
    fn a_held_webhook_stays_queued_and_keeps_every_body_apart_from_its_instruction() {
        let (mut s, ws) = store();
        let now = "2026-11-30 08:00";
        let r = s
            .create_routine(Some(&ws), None, "h3nd8wzr", None, now)
            .unwrap();
        let patch = RoutinePatch {
            hook: Some(true),
            ..prompt("吾輩は猫である。")
        };
        let r = s.update_routine(&r.id, &patch, now).unwrap();
        assert!(!s.webhook_run(&r).unwrap());
        s.receive_hook(&r.id, "w4n9zt").unwrap();
        assert_eq!(s.claim_routine_unless(now, |_, _| true).unwrap(), None);
        s.receive_hook(&r.id, "h8mk45").unwrap();
        assert_eq!(s.claim_routine(now).unwrap(), Some(r.clone()));
        assert!(s.webhook_run(&r).unwrap());
        let message = r.hooked_message(&s).unwrap();
        assert!(message.contains("吾輩は猫である。"));
        assert!(message.ends_with("w4n9zt\nh8mk45"));
        assert!(!r.hooked_place(&s).unwrap().contains("w4n9zt"));
        s.run_routine_now(&r.id).unwrap();
        assert!(!s.webhook_run(&r).unwrap());
    }

    #[test]
    fn a_webhook_routine_runs_when_something_arrives() {
        let (mut s, ws) = store();
        let now = "2026-11-30 08:00";
        let r = s
            .create_routine(Some(&ws), None, "h3nd8wzr", None, now)
            .unwrap();
        assert!(!s.receive_hook(&r.id, "w4n9zt").unwrap());
        let patch = RoutinePatch {
            hook: Some(true),
            ..prompt("吾輩は猫である。")
        };
        let r = s.update_routine(&r.id, &patch, now).unwrap();
        let later = "2026-12-30 09:00";
        assert!(!s.routine_due(later).unwrap());
        assert!(s.receive_hook(&r.id, "w4n9zt").unwrap());
        assert!(s.receive_hook(&r.id, "h8mk45").unwrap());
        assert_eq!(s.claim_routine(later).unwrap(), Some(r.clone()));
        assert!(r.place(&s).unwrap().contains("w4n9zt\nh8mk45"));
        assert!(s.receive_hook(&r.id, "m2kx9pqa").unwrap());
        assert!(!r.place(&s).unwrap().contains("h8mk45"));
        s.claim_routine(later).unwrap();
        s.run_routine_now(&r.id).unwrap();
        assert!(!r.place(&s).unwrap().contains("m2kx9pqa"));
    }

    #[test]
    fn a_repository_that_is_not_a_slug_is_refused() {
        for bad in ["q7xk2m", "q7xk2m/t4hz9w/pull", "q7xk2m/..", "q7 xk/t4"] {
            assert!(clean_repo(bad).is_err(), "{bad}");
        }
        assert_eq!(
            clean_repo(" q7xk2m/t4.hz_9-w/ ").unwrap(),
            "q7xk2m/t4.hz_9-w"
        );
        assert!(clean_branch("q7xk2m/t4hz9w", "a?b").is_err());
        assert_eq!(clean_branch("", "").unwrap(), "");
    }

    #[test]
    fn a_routine_whose_watched_target_changed_is_looked_at_right_away() {
        let mut s = Store::open_in_memory().unwrap();
        let bot = s.create_ai_bot("q7xk2mvp", "").unwrap();
        let routine = s
            .create_routine(None, Some(&bot.id), "h3nd8wzr", None, "2024-01-01 09:00")
            .unwrap();
        let mut looked = Looked::default();
        assert!(looked.due(&routine.look_key(), 1000));
        let changed = s
            .update_routine(
                &routine.id,
                &RoutinePatch {
                    repo: Some("h3nd8wzr/m2kx9pqa".into()),
                    ..Default::default()
                },
                "2024-01-01 09:00",
            )
            .unwrap();
        assert!(looked.due(&changed.look_key(), 1001));
    }

    #[test]
    fn a_branch_is_looked_at_again_after_five_minutes() {
        let mut looked = Looked::default();
        assert!(looked.due("q7xk2m", 1000));
        assert!(!looked.due("q7xk2m", 1299));
        assert!(looked.due("q7xk2m", 1300));
    }

    #[test]
    fn the_head_is_read_from_the_ref() {
        assert_eq!(
            head_args("q7xk2m/t4hz9w", "main")[1],
            "repos/q7xk2m/t4hz9w/git/ref/heads/main"
        );
        assert_eq!(
            parse_head(r#"{"object":{"sha":"w4n9zt"}}"#).unwrap(),
            "w4n9zt"
        );
        assert!(parse_head(r#"[{"ref":"x"}]"#).is_err());
    }

    #[test]
    fn first_round_is_today_when_the_time_has_not_passed() {
        let (mut s, ws) = store();
        let rule = weekly_at("2026-11-30", "15:00");
        let r = s
            .create_routine(
                Some(&ws),
                None,
                "週次まとめ",
                Some(&rule),
                "2026-11-30 12:50",
            )
            .unwrap();
        assert_eq!(r.next_at, "2026-11-30 15:00");
        assert_eq!(r.bot_id, s.ai_bots().unwrap()[0].id);
        let late = s
            .create_routine(Some(&ws), None, "は何", Some(&rule), "2026-11-30 15:00")
            .unwrap();
        assert_eq!(late.next_at, "2026-12-07 15:00");
        let plain = s
            .create_routine(None, None, "", None, "2026-11-30 08:00")
            .unwrap();
        assert_eq!(plain.name, NEW_NAME);
        assert_eq!(plain.rule.label(), "毎週 月 9:00");
        assert_eq!(plain.next_at, "2026-11-30 09:00");
        assert_eq!(s.routines(Some(&ws)).unwrap().len(), 2);
        assert_eq!(s.routines(None).unwrap().len(), 1);
    }

    #[test]
    fn a_due_routine_is_claimed_once_and_moves_to_the_next_round() {
        let (mut s, ws) = store();
        let rule = weekly_at("2026-11-30", "15:00");
        let r = s
            .create_routine(
                Some(&ws),
                None,
                "週次まとめ",
                Some(&rule),
                "2026-11-30 12:50",
            )
            .unwrap();
        s.update_routine(&r.id, &prompt("まとめを書く"), "2026-11-30 12:51")
            .unwrap();
        assert!(!s.routine_due("2026-11-30 14:59").unwrap());
        assert_eq!(s.claim_routine("2026-11-30 14:59").unwrap(), None);
        assert!(s.routine_due("2026-11-30 15:00").unwrap());
        let claimed = s.claim_routine("2026-11-30 15:00").unwrap().unwrap();
        assert_eq!(claimed.id, r.id);
        assert_eq!(claimed.prompt, "まとめを書く");
        assert_eq!(claimed.next_at, "2026-12-07 15:00");
        assert_eq!(s.claim_routine("2026-11-30 15:01").unwrap(), None);
        let again = s.claim_routine("2026-12-21 16:00").unwrap().unwrap();
        assert_eq!(again.next_at, "2026-12-28 15:00");
        assert_eq!(s.claim_routine("2026-12-21 16:00").unwrap(), None);
    }

    #[test]
    fn run_now_is_claimed_once_and_keeps_the_next_round() {
        let (mut s, ws) = store();
        let rule = weekly_at("2026-11-30", "15:00");
        let r = s
            .create_routine(
                Some(&ws),
                None,
                "名前はまだ無い",
                Some(&rule),
                "2026-11-30 12:00",
            )
            .unwrap();
        assert!(s.run_routine_now(&r.id).is_err());
        assert!(!s.routine_due("2026-11-30 13:00").unwrap());
        s.update_routine(&r.id, &prompt("吾輩は猫である"), "2026-11-30 12:00")
            .unwrap();
        s.run_routine_now(&r.id).unwrap();
        s.run_routine_now(&r.id).unwrap();
        assert!(s.routine_due("2026-11-30 13:00").unwrap());
        let now = s.claim_routine("2026-11-30 13:00").unwrap().unwrap();
        assert_eq!(now.next_at, "2026-11-30 15:00");
        assert_eq!(s.claim_routine("2026-11-30 13:00").unwrap(), None);
        let round = s.claim_routine("2026-11-30 15:00").unwrap().unwrap();
        assert_eq!(round.next_at, "2026-12-07 15:00");
        let off = RoutinePatch {
            enabled: Some(false),
            ..RoutinePatch::default()
        };
        s.update_routine(&r.id, &off, "2026-11-30 15:01").unwrap();
        s.run_routine_now(&r.id).unwrap();
        assert!(s.claim_routine("2026-11-30 15:02").unwrap().is_some());
    }

    #[test]
    fn stopped_and_empty_routines_are_not_claimed() {
        let (mut s, ws) = store();
        let rule = weekly_at("2026-11-30", "15:00");
        let empty = s
            .create_routine(Some(&ws), None, "ら", Some(&rule), "2026-11-30 12:00")
            .unwrap();
        assert_eq!(s.claim_routine("2026-11-30 15:00").unwrap(), None);
        assert_eq!(s.routine(&empty.id).unwrap().next_at, "2026-12-07 15:00");
        s.update_routine(&empty.id, &prompt("吾輩は猫である"), "2026-11-30 15:01")
            .unwrap();
        let off = RoutinePatch {
            enabled: Some(false),
            ..RoutinePatch::default()
        };
        s.update_routine(&empty.id, &off, "2026-11-30 15:02")
            .unwrap();
        assert_eq!(s.claim_routine("2026-12-07 15:00").unwrap(), None);
        let on = RoutinePatch {
            enabled: Some(true),
            ..RoutinePatch::default()
        };
        let back = s
            .update_routine(&empty.id, &on, "2026-12-09 10:00")
            .unwrap();
        assert_eq!(back.next_at, "2026-12-14 15:00");
    }

    #[test]
    fn undo_does_not_run_the_same_round_again() {
        let (mut s, ws) = store();
        let rule = weekly_at("2026-11-30", "15:00");
        s.undo_mark().unwrap();
        let r = s
            .create_routine(
                Some(&ws),
                None,
                "名前はまだ無い",
                Some(&rule),
                "2026-11-30 12:00",
            )
            .unwrap();
        s.update_routine(&r.id, &prompt("吾輩は猫である"), "2026-11-30 12:00")
            .unwrap();
        s.undo_mark().unwrap();
        assert!(s.claim_routine("2026-11-30 15:00").unwrap().is_some());
        let rename = RoutinePatch {
            name: Some("別段".into()),
            ..RoutinePatch::default()
        };
        s.update_routine(&r.id, &rename, "2026-11-30 15:01")
            .unwrap();
        s.undo_mark().unwrap();
        s.conn
            .execute(
                "UPDATE bot_routines SET next_at = '2026-11-30 15:00' WHERE id = ?1",
                params![r.id],
            )
            .unwrap();
        assert_eq!(s.claim_routine("2026-11-30 15:02").unwrap(), None);
        assert_eq!(s.routine(&r.id).unwrap().next_at, "2026-12-07 15:00");
    }

    #[test]
    fn a_long_name_and_prompt_are_kept_whole() {
        let (mut s, ws) = store();
        let now = "2026-11-30 12:00";
        let (name, text) = ("猫".repeat(500), "吾輩は猫である".repeat(3000));
        let r = s.create_routine(Some(&ws), None, &name, None, now).unwrap();
        s.update_routine(&r.id, &prompt(&text), now).unwrap();
        let kept = s.routine(&r.id).unwrap();
        assert_eq!((kept.name, kept.prompt), (name, text));
    }

    #[test]
    fn bad_values_are_refused_and_nothing_changes() {
        let (mut s, ws) = store();
        let now = "2026-11-30 12:00";
        assert!(s
            .create_routine(Some("に載"), None, "x", None, now)
            .is_err());
        assert!(s
            .create_routine(Some(&ws), Some("に載"), "x", None, now)
            .is_err());
        assert!(s.all_routines().unwrap().is_empty());
        let r = s.create_routine(Some(&ws), None, "x", None, now).unwrap();
        let bad = [
            RoutinePatch {
                bot_id: Some("に載".into()),
                ..RoutinePatch::default()
            },
            RoutinePatch {
                name: Some(" ".into()),
                ..RoutinePatch::default()
            },
        ];
        for patch in bad {
            assert!(s.update_routine(&r.id, &patch, now).is_err());
            assert_eq!(s.routine(&r.id).unwrap(), r);
        }
        s.delete_routine(&r.id).unwrap();
        assert!(s.delete_routine(&r.id).is_err());
    }

    #[test]
    fn routines_go_with_their_bot_and_workspace() {
        let (mut s, ws) = store();
        let now = "2026-11-30 12:00";
        let bot = s.create_ai_bot("たば", "").unwrap();
        s.create_routine(Some(&ws), Some(&bot.id), "a", None, now)
            .unwrap();
        s.create_routine(None, None, "b", None, now).unwrap();
        s.delete_ai_bot(&bot.id).unwrap();
        assert_eq!(s.all_routines().unwrap().len(), 1);
        s.create_routine(Some(&ws), None, "c", None, now).unwrap();
        s.delete_workspace(&ws).unwrap();
        let left = s.all_routines().unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].name, "b");
    }

    #[test]
    fn finishing_a_due_routine_that_was_shown_moves_it_to_the_next_round() {
        let (mut s, ws) = store();
        let rule = weekly_at("2026-11-30", "15:00");
        let r = s
            .create_routine(
                Some(&ws),
                None,
                "名前はまだ無い",
                Some(&rule),
                "2026-11-30 12:00",
            )
            .unwrap();
        s.update_routine(&r.id, &prompt("吾輩は猫である"), "2026-11-30 12:00")
            .unwrap();
        let finish = |s: &mut Store| {
            s.finish_due_routine(&r.id, "2026-11-30 15:00", "2026-11-30 15:01")
                .unwrap()
        };
        assert!(finish(&mut s));
        assert!(!finish(&mut s));
        assert_eq!(s.routine(&r.id).unwrap().next_at, "2026-12-07 15:00");
    }

    #[test]
    fn a_plugin_watch_whose_ids_have_hyphens_is_kept() {
        let (mut s, ws) = store();
        let now = "2026-11-30 08:00";
        let r = s
            .create_routine(Some(&ws), None, "h3nd8wzr", None, now)
            .unwrap();
        let on_plugin = RoutinePatch {
            watch: Some("q7x-k2mv/k3v-n8rtc".into()),
            ..RoutinePatch::default()
        };
        s.update_routine(&r.id, &on_plugin, now).unwrap();
        assert_eq!(s.routine(&r.id).unwrap().watch, "q7x-k2mv/k3v-n8rtc");
    }
}
