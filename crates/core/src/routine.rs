use chrono::Duration;
use malakt_words::{mark, say, tell};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use crate::model::*;
use crate::repeat::{date, Rule};
use crate::text::{normalize, normalize_line};
use crate::{Error, Result, Store};

pub const NEW_NAME: &str = mark!("新規ルーティン");
pub const NEW_TIME: &str = "09:00";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Routine {
    pub id: Id,
    pub workspace_id: Option<Id>,
    pub bot_id: Id,
    pub name: String,
    pub rule: Rule,
    #[serde(default)]
    pub prompt: String,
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
                       position, created_at, updated_at";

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
    })
}

pub(crate) fn save(conn: &Connection, r: &Routine) -> Result<()> {
    conn.prepare_cached(&format!(
        "INSERT INTO bot_routines({COLUMNS}) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11) \
         ON CONFLICT(id) DO UPDATE SET workspace_id = excluded.workspace_id, \
         bot_id = excluded.bot_id, name = excluded.name, rule = excluded.rule, \
         prompt = excluded.prompt, enabled = excluded.enabled, next_at = excluded.next_at, \
         position = excluded.position, created_at = excluded.created_at, \
         updated_at = excluded.updated_at"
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
        r.updated_at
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
        if r.rule != before.rule || (r.enabled && !before.enabled) {
            r.next_at = next_at(&r.rule, now)?;
        }
        if r == before {
            return Ok(r);
        }
        r.updated_at = now_ms();
        save(&self.conn, &r)?;
        Ok(r)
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
        self.undo_mark()?;
        let queued = self.conn.execute(
            "INSERT OR REPLACE INTO routine_now(routine_id, created_at) VALUES (?1, ?2)",
            params![id, now_ms()],
        );
        self.undo_skip()?;
        queued?;
        Ok(r)
    }

    pub fn routine_due(&self, now: &str) -> Result<bool> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM bot_routines WHERE enabled = 1 AND next_at <= ?1) \
                 OR EXISTS(SELECT 1 FROM routine_now)",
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
                "SELECT {COLUMNS} FROM bot_routines WHERE enabled = 1 AND next_at <= ?1 \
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

    pub fn claim_routine(&mut self, now: &str) -> Result<Option<Routine>> {
        loop {
            match self.next_routine(now)? {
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
            .create_routine(Some(&ws), None, "週次", Some(&rule), "2026-11-30 12:00")
            .unwrap();
        assert!(s.run_routine_now(&r.id).is_err());
        assert!(!s.routine_due("2026-11-30 13:00").unwrap());
        s.update_routine(&r.id, &prompt("書く"), "2026-11-30 12:00")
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
        s.update_routine(&empty.id, &prompt("書く"), "2026-11-30 15:01")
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
            .create_routine(Some(&ws), None, "週次", Some(&rule), "2026-11-30 12:00")
            .unwrap();
        s.update_routine(&r.id, &prompt("書く"), "2026-11-30 12:00")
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
            .create_routine(Some(&ws), None, "週次", Some(&rule), "2026-11-30 12:00")
            .unwrap();
        s.update_routine(&r.id, &prompt("書く"), "2026-11-30 12:00")
            .unwrap();
        let finish = |s: &mut Store| {
            s.finish_due_routine(&r.id, "2026-11-30 15:00", "2026-11-30 15:01")
                .unwrap()
        };
        assert!(finish(&mut s));
        assert!(!finish(&mut s));
        assert_eq!(s.routine(&r.id).unwrap().next_at, "2026-12-07 15:00");
    }
}
