use malakt_words::{mark, say, tell};
use std::collections::HashSet;

use chrono::{Datelike, Duration, Months, NaiveDate};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::actor::Actor;
use crate::lock::write_together;
use crate::model::*;
use crate::store::{insert_change, insert_task, record_created, touch};
use crate::{Error, Result, Store};

pub const MAX_EVERY: u32 = 99;
pub const MAX_COPIED_SUBTASKS: usize = 10_000;
const SEARCH_DAYS: i64 = 366 * 100;

pub const FIELD: &str = "repeat";
pub const AI_FIELD: &str = "repeat_ai";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    Day,
    Week,
    Month,
    Year,
}

impl Unit {
    pub const ALL: [Unit; 4] = [Unit::Day, Unit::Week, Unit::Month, Unit::Year];

    pub fn as_str(self) -> &'static str {
        match self {
            Unit::Day => "day",
            Unit::Week => "week",
            Unit::Month => "month",
            Unit::Year => "year",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|u| u.as_str() == s)
    }

    pub fn label(self) -> &'static str {
        match self {
            Unit::Day => say!("日"; "every"),
            Unit::Week => say!("週間"; "every"),
            Unit::Month => say!("か月"; "every"),
            Unit::Year => say!("年"; "every"),
        }
    }

    pub fn choices(self) -> &'static [u32] {
        match self {
            Unit::Day => &[1, 2, 3, 4, 5, 6, 7, 10, 14],
            Unit::Week => &[1, 2, 3, 4],
            Unit::Month => &[1, 2, 3, 4, 6],
            Unit::Year => &[1, 2],
        }
    }
}

pub const WEEKDAYS: [&str; 7] = [
    mark!("月"),
    mark!("火"),
    mark!("水"),
    mark!("木"),
    mark!("金"),
    mark!("土"),
    mark!("日"),
];
pub const WORKDAYS: [u8; 5] = [0, 1, 2, 3, 4];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    pub unit: Unit,
    #[serde(default = "one")]
    pub every: u32,
    #[serde(default)]
    pub weekdays: Vec<u8>,
    pub from: String,
    #[serde(default)]
    pub time: Option<String>,
}

fn one() -> u32 {
    1
}

pub(crate) fn date(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()
}

pub(crate) fn ymd(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

fn weekday(d: NaiveDate) -> u8 {
    d.weekday().num_days_from_monday() as u8
}

fn time_label(time: &str) -> String {
    time.strip_prefix('0')
        .filter(|rest| rest.len() == 4)
        .unwrap_or(time)
        .to_owned()
}

pub const HOURS: [u32; 11] = [0, 6, 7, 8, 9, 10, 12, 13, 15, 17, 18];

pub fn every_label(unit: Unit, every: u32) -> String {
    match (unit, every) {
        (Unit::Day, 1) => say!("毎日").into(),
        (Unit::Week, 1) => say!("毎週").into(),
        (Unit::Month, 1) => say!("毎月").into(),
        (Unit::Year, 1) => say!("毎年").into(),
        (unit, n) => say!("{n} {unit}ごと", n, unit = unit.label()),
    }
}

impl Rule {
    pub fn daily(from: &str) -> Self {
        Self::of(Unit::Day, from)
    }

    pub fn workdays(from: &str) -> Self {
        Rule {
            weekdays: WORKDAYS.to_vec(),
            ..Self::of(Unit::Week, from)
        }
    }

    pub fn weekly(from: &str) -> Self {
        Self::of(Unit::Week, from)
    }

    pub fn monthly(from: &str) -> Self {
        Self::of(Unit::Month, from)
    }

    pub fn yearly(from: &str) -> Self {
        Self::of(Unit::Year, from)
    }

    pub fn of(unit: Unit, from: &str) -> Self {
        let weekdays = match (unit, date(from)) {
            (Unit::Week, Some(d)) => vec![weekday(d)],
            _ => Vec::new(),
        };
        Rule {
            unit,
            every: 1,
            weekdays,
            from: from.to_owned(),
            time: None,
        }
    }

    pub fn with_unit(&self, unit: Unit) -> Self {
        let mut rule = Rule {
            time: self.time.clone(),
            ..Self::of(unit, &self.from)
        };
        if unit == self.unit {
            rule.every = self.every;
            rule.weekdays = self.weekdays.clone();
        }
        rule
    }

    pub fn clean(&self) -> Result<Rule> {
        let from = date(&self.from).ok_or_else(|| {
            Error::Invalid(say!(
                "繰り返しの起点が正しくありません: {from}",
                from = self.from
            ))
        })?;
        if !(1..=MAX_EVERY).contains(&self.every) {
            return Err(Error::Invalid(say!(
                "繰り返しの間隔は 1 から {max} です",
                max = MAX_EVERY
            )));
        }
        let time = match self.time.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(t) if is_valid_time(t) => Some(t.to_owned()),
            Some(t) => {
                return Err(Error::Invalid(say!(
                    "繰り返しの時刻が正しくありません: {time}",
                    time = t
                )))
            }
        };
        let weekdays = if self.unit == Unit::Week {
            if let Some(bad) = self.weekdays.iter().find(|d| **d > 6) {
                return Err(Error::Invalid(say!("曜日が正しくありません: {bad}", bad)));
            }
            let mut days = self.weekdays.clone();
            days.sort_unstable();
            days.dedup();
            if days.is_empty() {
                days.push(weekday(from));
            }
            days
        } else {
            Vec::new()
        };
        Ok(Rule {
            unit: self.unit,
            every: self.every,
            weekdays,
            from: ymd(from),
            time,
        })
    }

    pub fn occurs(&self, d: NaiveDate) -> bool {
        let Some(from) = date(&self.from) else {
            return false;
        };
        if d < from {
            return false;
        }
        let every = i64::from(self.every.max(1));
        match self.unit {
            Unit::Day => (d - from).num_days() % every == 0,
            Unit::Week => {
                let monday = |x: NaiveDate| x - Duration::days(i64::from(weekday(x)));
                let weeks = (monday(d) - monday(from)).num_days() / 7;
                weeks % every == 0 && self.weekdays.contains(&weekday(d))
            }
            Unit::Month | Unit::Year => {
                let step = if self.unit == Unit::Year {
                    every * 12
                } else {
                    every
                };
                let months = i64::from(d.year() - from.year()) * 12 + i64::from(d.month())
                    - i64::from(from.month());
                if months % step != 0 {
                    return false;
                }
                from.checked_add_months(Months::new(months as u32)) == Some(d)
            }
        }
    }

    pub fn next_after(&self, d: NaiveDate) -> Option<NaiveDate> {
        let mut day = d;
        for _ in 0..SEARCH_DAYS {
            day = day.succ_opt()?;
            if self.occurs(day) {
                return Some(day);
            }
        }
        None
    }

    pub fn when(&self, d: NaiveDate) -> String {
        format!("{} {}", ymd(d), self.time.as_deref().unwrap_or("00:00"))
    }

    pub fn upcoming(&self, at: NaiveDate, now: &str) -> Option<NaiveDate> {
        let mut d = self.next_after(at)?;
        while self.when(d).as_str() <= now {
            d = self.next_after(d)?;
        }
        Some(d)
    }

    fn weekday_names(&self) -> String {
        self.weekdays
            .iter()
            .filter_map(|d| WEEKDAYS.get(*d as usize))
            .map(|name| tell(name))
            .collect::<Vec<_>>()
            .join(say!("・"; "weekdays"))
    }

    pub fn label(&self) -> String {
        let from = date(&self.from);
        let every = self.every;
        let mut text = match self.unit {
            Unit::Day if every == 1 => say!("毎日").to_owned(),
            Unit::Day => say!("{n} 日ごと", n = every),
            Unit::Week if every == 1 && self.weekdays == WORKDAYS => say!("平日").to_owned(),
            Unit::Week if every == 1 => say!("毎週 {days}", days = self.weekday_names()),
            Unit::Week => say!(
                "{n} 週間ごと {days}",
                n = every,
                days = self.weekday_names()
            ),
            Unit::Month => {
                let day = from.map_or(0, |d| d.day());
                if every == 1 {
                    say!("毎月 {day} 日", day)
                } else {
                    say!("{n} か月ごと {day} 日", n = every, day)
                }
            }
            Unit::Year => {
                let (m, d) = from.map_or((0, 0), |d| (d.month(), d.day()));
                if every == 1 {
                    say!("毎年 {m}/{d}", m, d)
                } else {
                    say!("{n} 年ごと {m}/{d}", n = every, m, d)
                }
            }
        };
        if let Some(time) = &self.time {
            text.push(' ');
            text.push_str(&time_label(time));
        }
        text
    }
}

pub fn next_label(next_at: &str) -> String {
    let Some(d) = date(date_of(next_at)) else {
        return next_at.to_owned();
    };
    let day = say!(
        "{m}/{d}（{weekday}）",
        m = d.month(),
        d = d.day(),
        weekday = tell(WEEKDAYS[weekday(d) as usize])
    );
    match time_of(next_at).filter(|t| *t != "00:00") {
        Some(time) => say!("{day}{time}", day, time = time_label(time)),
        None => day,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Repeat {
    pub id: Id,
    pub task_id: Id,
    pub rule: Rule,
    #[serde(default)]
    pub ai: String,
    pub at: String,
    pub next_at: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiJob {
    pub task_id: Id,
    pub title: String,
    pub prompt: String,
    pub failed: bool,
}

pub fn anchor(task: &Task, today: &str) -> String {
    task.start
        .as_deref()
        .or(task.due.as_deref())
        .map(date_of)
        .unwrap_or(date_of(today))
        .to_owned()
}

fn next_round(rule: &Rule, at: NaiveDate, now: &str, ai: bool) -> Option<NaiveDate> {
    if ai && rule.occurs(at) && rule.when(at).as_str() > now {
        return Some(at);
    }
    rule.upcoming(at, now)
}

fn shift(when: &str, days: i64) -> String {
    let Some(d) = date(date_of(when)) else {
        return when.to_owned();
    };
    let moved = ymd(d + Duration::days(days));
    match time_of(when) {
        Some(time) => format!("{moved} {time}"),
        None => moved,
    }
}

const COLUMNS: &str = "id, task_id, rule, ai, at, next_at, created_at, updated_at";

fn from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Repeat> {
    let rule: String = r.get(2)?;
    let rule = serde_json::from_str(&rule).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(2, rusqlite::types::Type::Text, Box::new(e))
    })?;
    Ok(Repeat {
        id: r.get(0)?,
        task_id: r.get(1)?,
        rule,
        ai: r.get(3)?,
        at: r.get(4)?,
        next_at: r.get(5)?,
        created_at: r.get(6)?,
        updated_at: r.get(7)?,
    })
}

pub(crate) fn save(conn: &Connection, r: &Repeat) -> rusqlite::Result<usize> {
    conn.prepare_cached(
        "INSERT INTO task_repeats(id, task_id, rule, ai, at, next_at, created_at, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) \
         ON CONFLICT(id) DO UPDATE SET task_id = excluded.task_id, rule = excluded.rule, \
         ai = excluded.ai, at = excluded.at, next_at = excluded.next_at, \
         updated_at = excluded.updated_at",
    )?
    .execute(params![
        r.id,
        r.task_id,
        serde_json::to_string(&r.rule).expect("文字列と数だけの構造体"),
        r.ai,
        r.at,
        r.next_at,
        r.created_at,
        r.updated_at
    ])
}

pub fn clean_repeat(r: &Repeat) -> Result<Repeat> {
    let bad = || {
        Error::Invalid(say!(
            "タスク {id} の繰り返しが正しくありません",
            id = r.task_id
        ))
    };
    if r.id.is_empty()
        || r.task_id.is_empty()
        || !is_valid_date(&r.at)
        || !is_valid_when(&r.next_at)
    {
        return Err(bad());
    }
    Ok(Repeat {
        rule: r.rule.clean()?,
        ai: clean_ai(&r.ai),
        ..r.clone()
    })
}

pub(crate) fn clean_ai(text: &str) -> String {
    crate::text::normalize(text).trim().to_owned()
}

impl Store {
    pub fn repeat(&self, task_id: &str) -> Result<Option<Repeat>> {
        Ok(self
            .conn
            .prepare_cached(&format!(
                "SELECT {COLUMNS} FROM task_repeats WHERE task_id = ?1"
            ))?
            .query_row(params![task_id], from_row)
            .optional()?)
    }

    pub fn repeating_task_ids(&self) -> Result<HashSet<Id>> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT task_id FROM task_repeats")?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub(crate) fn all_repeats(&self) -> Result<Vec<Repeat>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {COLUMNS} FROM task_repeats ORDER BY task_id"
        ))?;
        let rows = stmt.query_map([], from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn set_repeat(
        &mut self,
        task_id: &str,
        rule: Option<&Rule>,
        now: &str,
    ) -> Result<Option<Repeat>> {
        let task = self.task(task_id)?;
        let old = self.repeat(task_id)?;
        let at = old
            .as_ref()
            .map_or_else(|| anchor(&task, now), |r| r.at.clone());
        let new = match rule {
            None => None,
            Some(rule) => {
                let rule = rule.clean()?;
                let at_day = date(&at)
                    .ok_or_else(|| Error::Invalid(say!("日付が正しくありません: {at}", at)))?;
                let ai = old.as_ref().is_some_and(|r| !r.ai.is_empty());
                let next = next_round(&rule, at_day, now, ai)
                    .ok_or_else(|| Error::Invalid(say!("次の回が見つかりません").into()))?;
                Some((rule, next))
            }
        };
        if old.as_ref().map(|r| &r.rule) == new.as_ref().map(|(rule, _)| rule) {
            return Ok(old);
        }
        let now_ms = now_ms();
        let actor = self.actor.clone();
        let label = |r: Option<&Rule>| r.map(Rule::label).unwrap_or_default();
        let tx = crate::store::writing(&mut self.conn)?;
        let saved = match (&old, new) {
            (_, None) => {
                tx.execute(
                    "DELETE FROM task_repeats WHERE task_id = ?1",
                    params![task_id],
                )?;
                None
            }
            (old, Some((rule, next))) => {
                let repeat = Repeat {
                    id: old.as_ref().map_or_else(new_id, |r| r.id.clone()),
                    task_id: task_id.to_owned(),
                    ai: old.as_ref().map(|r| r.ai.clone()).unwrap_or_default(),
                    at: at.clone(),
                    next_at: rule.when(next),
                    created_at: old.as_ref().map_or(now_ms, |r| r.created_at),
                    updated_at: now_ms,
                    rule,
                };
                save(&tx, &repeat)?;
                Some(repeat)
            }
        };
        insert_change(
            &tx,
            task_id,
            FIELD,
            &label(old.as_ref().map(|r| &r.rule)),
            &label(saved.as_ref().map(|r| &r.rule)),
            now_ms,
            &actor,
        )?;
        touch(&tx, task_id, now_ms, &actor)?;
        tx.commit()?;
        Ok(saved)
    }

    pub fn set_repeat_ai(&mut self, task_id: &str, text: &str, now: &str) -> Result<Repeat> {
        let text = clean_ai(text);
        let mut repeat = self
            .repeat(task_id)?
            .ok_or_else(|| Error::Invalid(say!("繰り返しのないタスクです").into()))?;
        if repeat.ai == text {
            return Ok(repeat);
        }
        let old = std::mem::replace(&mut repeat.ai, text);
        if old.is_empty() != repeat.ai.is_empty() {
            if let Some(next) = date(&repeat.at)
                .and_then(|at| next_round(&repeat.rule, at, now, !repeat.ai.is_empty()))
            {
                repeat.next_at = repeat.rule.when(next);
            }
        }
        let now = now_ms();
        repeat.updated_at = now;
        let actor = self.actor.clone();
        let tx = crate::store::writing(&mut self.conn)?;
        save(&tx, &repeat)?;
        insert_change(&tx, task_id, AI_FIELD, &old, &repeat.ai, now, &actor)?;
        touch(&tx, task_id, now, &actor)?;
        tx.commit()?;
        Ok(repeat)
    }

    pub fn sweep_repeats(&mut self, now: &str) -> Result<Vec<Id>> {
        let due: Vec<Id> = self
            .conn
            .prepare_cached("SELECT id FROM task_repeats WHERE next_at <= ?1 ORDER BY next_at, id")?
            .query_map(params![now], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        if due.is_empty() {
            return Ok(Vec::new());
        }
        self.undo_mark()?;
        let mut made = Vec::new();
        for id in due {
            if let Some(id) = write_together(self, |s| s.make_next(&id, now))? {
                made.push(id);
            }
        }
        self.undo_skip()?;
        Ok(made)
    }

    fn make_next(&mut self, id: &str, now: &str) -> Result<Option<Id>> {
        let current = self
            .conn
            .prepare_cached(&format!(
                "SELECT {COLUMNS} FROM task_repeats WHERE id = ?1 AND next_at <= ?2"
            ))?
            .query_row(params![id, now], from_row)
            .optional()?;
        let Some(mut repeat) = current else {
            return Ok(None);
        };
        let rule = &repeat.rule;
        let Some(mut day) = date(date_of(&repeat.next_at)) else {
            return Err(Error::Invalid(say!(
                "繰り返しの次の時刻が正しくありません: {at}",
                at = repeat.next_at
            )));
        };
        while let Some(next) = rule
            .next_after(day)
            .filter(|d| rule.when(*d).as_str() <= now)
        {
            day = next;
        }
        let next = rule.next_after(day);
        let last: Option<String> = self
            .conn
            .prepare_cached("SELECT at FROM repeat_last WHERE repeat_id = ?1")?
            .query_row(params![repeat.id], |r| r.get(0))
            .optional()?;
        let made_already = last
            .as_deref()
            .is_some_and(|last| last >= ymd(day).as_str());
        let holder = self.task(&repeat.task_id)?;
        let own_round = ymd(day) == repeat.at;
        let subtasks = if made_already || own_round {
            Vec::new()
        } else {
            let mut subtasks = self.subtasks(&holder.id)?;
            subtasks.truncate(MAX_COPIED_SUBTASKS);
            subtasks
        };
        let days = date(&repeat.at).map_or(0, |at| (day - at).num_days());
        let now_ms = now_ms();
        let tx = crate::store::writing(&mut self.conn)?;
        let made = if made_already {
            None
        } else if own_round {
            tx.execute(
                "INSERT INTO repeat_last(repeat_id, at) VALUES (?1, ?2) \
                 ON CONFLICT(repeat_id) DO UPDATE SET at = excluded.at",
                params![repeat.id, ymd(day)],
            )?;
            if repeat.ai.is_empty() {
                None
            } else {
                tx.execute(
                    "INSERT OR REPLACE INTO repeat_ai(task_id, prompt, failed, created_at) \
                     VALUES (?1, ?2, 0, ?3)",
                    params![holder.id, repeat.ai, now_ms],
                )?;
                Some(holder.id.clone())
            }
        } else {
            let copy = copy_task(&tx, &holder, None, days, now_ms)?;
            for sub in &subtasks {
                copy_task(&tx, sub, Some(&copy), days, now_ms)?;
            }
            tx.execute(
                "INSERT INTO repeat_last(repeat_id, at) VALUES (?1, ?2) \
                 ON CONFLICT(repeat_id) DO UPDATE SET at = excluded.at",
                params![repeat.id, ymd(day)],
            )?;
            if !repeat.ai.is_empty() {
                tx.execute(
                    "INSERT OR REPLACE INTO repeat_ai(task_id, prompt, failed, created_at) \
                     VALUES (?1, ?2, 0, ?3)",
                    params![copy, repeat.ai, now_ms],
                )?;
            }
            repeat.task_id = copy.clone();
            repeat.at = ymd(day);
            Some(copy)
        };
        match next {
            Some(next) => {
                repeat.next_at = repeat.rule.when(next);
                repeat.updated_at = now_ms;
                save(&tx, &repeat)?;
            }
            None => {
                tx.execute("DELETE FROM task_repeats WHERE id = ?1", params![repeat.id])?;
            }
        }
        tx.commit()?;
        Ok(made)
    }

    pub fn repeat_ai_jobs(&self) -> Result<Vec<AiJob>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT q.task_id, t.title, q.prompt, q.failed FROM repeat_ai q \
             CROSS JOIN tasks t ON t.id = q.task_id ORDER BY q.created_at, q.task_id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(AiJob {
                task_id: r.get(0)?,
                title: r.get(1)?,
                prompt: r.get(2)?,
                failed: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn take_repeat_ai(&mut self) -> Result<Option<AiJob>> {
        let Some(job) = self.repeat_ai_jobs()?.into_iter().find(|j| !j.failed) else {
            return Ok(None);
        };
        self.conn.execute(
            "UPDATE repeat_ai SET failed = 1 WHERE task_id = ?1",
            params![job.task_id],
        )?;
        Ok(Some(job))
    }

    pub fn finish_repeat_ai(&mut self, task_id: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM repeat_ai WHERE task_id = ?1", params![task_id])?;
        Ok(())
    }

    pub fn fail_repeat_ai(&mut self, task_id: &str, prompt: &str) -> Result<()> {
        let exists: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM tasks WHERE id = ?1)",
            params![task_id],
            |r| r.get(0),
        )?;
        if exists {
            self.conn.execute(
                "INSERT OR REPLACE INTO repeat_ai(task_id, prompt, failed, created_at) \
                 VALUES (?1, ?2, 1, ?3)",
                params![task_id, prompt, now_ms()],
            )?;
        }
        Ok(())
    }

    pub fn retry_repeat_ai(&mut self, task_id: &str) -> Result<bool> {
        Ok(self.conn.execute(
            "UPDATE repeat_ai SET failed = 0 WHERE task_id = ?1",
            params![task_id],
        )? > 0)
    }
}

fn copy_task(
    conn: &Connection,
    from: &Task,
    parent: Option<&str>,
    days: i64,
    now: i64,
) -> Result<Id> {
    let position: i64 = conn.query_row(
        "SELECT COALESCE(MAX(position), -1) + 1 FROM tasks WHERE workspace_id IS ?1",
        params![from.workspace_id],
        |r| r.get(0),
    )?;
    let task = Task {
        id: new_id(),
        workspace_id: from.workspace_id.clone(),
        title: from.title.clone(),
        description: from.description.clone(),
        status: Status::NeedsAction,
        priority: from.priority,
        start: from.start.as_deref().map(|s| shift(s, days)),
        due: from.due.as_deref().map(|d| shift(d, days)),
        percent: 0,
        parent_id: parent.map(str::to_owned).or_else(|| from.parent_id.clone()),
        assignee_ids: from.assignee_ids.clone(),
        assignee_roles: from.assignee_roles.clone(),
        assignee_done: vec![None; from.assignee_ids.len()],
        categories: from.categories.clone(),
        urls: from.urls.clone(),
        linked_workspace_ids: from.linked_workspace_ids.clone(),
        position,
        created_at: now,
        updated_at: now,
        completed_at: None,
        created_by: Actor::Repeat,
        updated_by: Actor::Repeat,
        estimate: from.estimate,
        time_basis: from.time_basis,
        started_at: None,
        assigned_at: (!from.assignee_ids.is_empty()).then_some(now),
        pr: None,
        comments: Default::default(),
    };
    insert_task(conn, &task)?;
    record_created(conn, &task, &Actor::Repeat)?;
    conn.prepare_cached(
        "INSERT INTO task_alerts(task_id, timed, date) \
         SELECT ?1, timed, date FROM task_alerts WHERE task_id = ?2",
    )?
    .execute(params![task.id, from.id])?;
    Ok(task.id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TaskDraft;

    fn d(s: &str) -> NaiveDate {
        date(s).unwrap()
    }

    fn rule(unit: Unit, every: u32, weekdays: &[u8], from: &str) -> Rule {
        Rule {
            unit,
            every,
            weekdays: weekdays.to_vec(),
            from: from.into(),
            time: None,
        }
        .clean()
        .unwrap()
    }

    fn next(r: &Rule, from: &str, n: usize) -> Vec<String> {
        let mut out = Vec::new();
        let mut day = d(from);
        for _ in 0..n {
            day = r.next_after(day).unwrap();
            out.push(ymd(day));
        }
        out
    }

    #[test]
    fn days_and_weeks_follow_the_interval() {
        let r = rule(Unit::Day, 3, &[], "2026-11-27");
        assert_eq!(
            next(&r, "2026-11-27", 3),
            ["2026-11-30", "2026-12-03", "2026-12-06"]
        );
        assert_eq!(next(&r, "2026-11-01", 1), ["2026-11-27"]);

        let r = rule(Unit::Week, 2, &[3, 0], "2026-11-30");
        assert_eq!(r.weekdays, [0, 3]);
        assert_eq!(
            next(&r, "2026-11-29", 4),
            ["2026-11-30", "2026-12-03", "2026-12-14", "2026-12-17"]
        );
        let r = rule(Unit::Week, 1, &[], "2026-11-27");
        assert_eq!(r.weekdays, [4]);
        assert_eq!(next(&r, "2026-11-27", 2), ["2026-12-04", "2026-12-11"]);
    }

    #[test]
    fn months_keep_the_day_and_end_of_month() {
        let r = rule(Unit::Month, 1, &[], "2026-01-31");
        assert_eq!(
            next(&r, "2026-01-31", 4),
            ["2026-02-28", "2026-03-31", "2026-04-30", "2026-05-31"]
        );
        let r = rule(Unit::Month, 3, &[], "2026-11-20");
        assert_eq!(next(&r, "2026-11-20", 2), ["2027-02-20", "2027-05-20"]);
        let r = rule(Unit::Year, 1, &[], "2028-02-29");
        assert_eq!(next(&r, "2028-02-29", 2), ["2029-02-28", "2030-02-28"]);
        let r = rule(Unit::Year, 2, &[], "2026-11-27");
        assert_eq!(next(&r, "2026-11-27", 1), ["2028-11-27"]);
    }

    #[test]
    fn labels_read_naturally() {
        let from = "2026-11-30";
        assert_eq!(Rule::daily(from).label(), "毎日");
        assert_eq!(Rule::workdays(from).label(), "平日");
        assert_eq!(Rule::weekly(from).label(), "毎週 月");
        assert_eq!(Rule::monthly(from).label(), "毎月 30 日");
        assert_eq!(Rule::yearly(from).label(), "毎年 11/30");
        assert_eq!(rule(Unit::Day, 2, &[], from).label(), "2 日ごと");
        assert_eq!(
            rule(Unit::Week, 2, &[0, 3], from).label(),
            "2 週間ごと 月・木"
        );
        assert_eq!(rule(Unit::Month, 3, &[], from).label(), "3 か月ごと 30 日");
        let timed = Rule {
            time: Some("09:00".into()),
            ..Rule::weekly(from)
        };
        assert_eq!(timed.label(), "毎週 月 9:00");
        let late = Rule {
            time: Some("18:30".into()),
            ..Rule::daily(from)
        };
        assert_eq!(late.label(), "毎日 18:30");
        assert_eq!(next_label("2026-12-07 09:00"), "12/7（月）9:00");
        assert_eq!(next_label("2026-12-07 00:00"), "12/7（月）");
    }

    #[test]
    fn bad_rules_are_refused() {
        let bad = |r: Rule| r.clean().is_err();
        assert!(bad(Rule {
            every: 0,
            ..Rule::daily("2026-11-27")
        }));
        assert!(bad(Rule {
            every: MAX_EVERY + 1,
            ..Rule::daily("2026-11-27")
        }));
        assert!(bad(Rule::daily("2026-02-30")));
        assert!(bad(Rule {
            weekdays: vec![7],
            ..Rule::weekly("2026-11-27")
        }));
        assert!(bad(Rule {
            time: Some("25:00".into()),
            ..Rule::daily("2026-11-27")
        }));
        let r = Rule {
            weekdays: vec![1],
            ..Rule::daily("2026-11-27")
        };
        assert!(r.clean().unwrap().weekdays.is_empty());
    }

    #[test]
    fn changing_the_unit_keeps_what_still_fits() {
        let r = Rule {
            every: 2,
            weekdays: vec![0, 3],
            time: Some("09:00".into()),
            ..Rule::weekly("2026-11-30")
        };
        let monthly = r.with_unit(Unit::Month);
        assert_eq!((monthly.every, monthly.time.as_deref()), (1, Some("09:00")));
        assert!(monthly.weekdays.is_empty());
        assert_eq!(r.with_unit(Unit::Week), r);
    }

    fn store_with(draft: TaskDraft) -> (Store, Task) {
        let mut store = Store::open_in_memory().unwrap();
        let w = store.create_workspace(None, "に載").unwrap();
        let task = store.create_task(Some(&w.id), &draft).unwrap();
        (store, task)
    }

    fn weekly_report() -> (Store, Task) {
        store_with(TaskDraft {
            title: "いた事だけは記".into(),
            description: "たばかりで".into(),
            start: Some("2026-11-30 09:00".into()),
            due: Some("2026-11-30 10:00".into()),
            priority: 1,
            categories: vec!["に載".into()],
            urls: vec!["https://ij8nrifm.example/notes".into()],
            ..Default::default()
        })
    }

    #[test]
    fn setting_a_repeat_waits_for_the_next_time() {
        let (mut store, task) = weekly_report();
        let r = store
            .set_repeat(
                &task.id,
                Some(&Rule::weekly("2026-11-30")),
                "2026-11-27 12:00",
            )
            .unwrap()
            .unwrap();
        assert_eq!(
            (r.at.as_str(), r.next_at.as_str()),
            ("2026-11-30", "2026-12-07 00:00")
        );
        assert!(store.sweep_repeats("2026-12-06 23:59").unwrap().is_empty());
        let changes = store.changes(&task.id).unwrap();
        let last = changes.last().unwrap();
        assert_eq!(
            (
                last.field.as_str(),
                last.old_value.as_str(),
                last.new_value.as_str()
            ),
            (FIELD, "", "毎週 月")
        );
        assert!(store
            .set_repeat(&task.id, None, "2026-11-27 12:00")
            .unwrap()
            .is_none());
        assert!(store.repeat(&task.id).unwrap().is_none());
        assert_eq!(
            store.changes(&task.id).unwrap().last().unwrap().old_value,
            "毎週 月"
        );
    }

    #[test]
    fn an_old_task_does_not_make_a_copy_right_away() {
        let (mut store, task) = store_with(TaskDraft {
            title: "人間".into(),
            due: Some("2026-11-06".into()),
            ..Default::default()
        });
        let r = store
            .set_repeat(
                &task.id,
                Some(&Rule {
                    time: Some("18:00".into()),
                    ..Rule::daily("2026-11-06")
                }),
                "2026-11-27 12:00",
            )
            .unwrap()
            .unwrap();
        assert_eq!(r.next_at, "2026-11-27 18:00");
        let (mut store, task) = store_with(TaskDraft::titled("人間"));
        let r = store
            .set_repeat(
                &task.id,
                Some(&Rule {
                    time: Some("09:00".into()),
                    ..Rule::daily("2026-11-27")
                }),
                "2026-11-27 12:00",
            )
            .unwrap()
            .unwrap();
        assert_eq!(
            (r.at.as_str(), r.next_at.as_str()),
            ("2026-11-27", "2026-11-28 09:00")
        );
    }

    #[test]
    fn the_next_copy_moves_dates_and_takes_the_repeat() {
        let (mut store, task) = weekly_report();
        store.ensure_self().unwrap();
        let me = store.people().unwrap()[0].id.clone();
        let mut d = TaskDraft::from(&task);
        d.assignee_ids = vec![me.clone()];
        d.status = Status::Completed;
        store.update_task(&task.id, &d).unwrap();
        store.add_subtask_for_test(&task, "だ無いどこで");
        let rule = Rule {
            time: Some("08:00".into()),
            ..Rule::weekly("2026-11-30")
        };
        store
            .set_repeat(&task.id, Some(&rule), "2026-11-27 12:00")
            .unwrap();
        store
            .set_repeat_ai(
                &task.id,
                "ある吾輩は猫である名前はまだ無いどこ",
                "2026-11-27 12:00",
            )
            .unwrap();

        let made = store.sweep_repeats("2026-12-07 08:00").unwrap();
        assert_eq!(made.len(), 1);
        let copy = store.task(&made[0]).unwrap();
        assert_eq!(copy.title, "いた事だけは記");
        assert_eq!(copy.description, "たばかりで");
        assert_eq!(copy.status, Status::NeedsAction);
        assert_eq!(copy.percent, 0);
        assert_eq!(copy.start.as_deref(), Some("2026-12-07 09:00"));
        assert_eq!(copy.due.as_deref(), Some("2026-12-07 10:00"));
        assert_eq!(copy.priority, 1);
        assert_eq!(copy.categories, ["に載"]);
        assert_eq!(copy.urls, ["https://ij8nrifm.example/notes"]);
        assert_eq!(copy.workspace_id, task.workspace_id);
        assert_eq!(copy.assignee_ids, [me.clone()]);
        assert!(!copy.is_done_by(&me));
        assert_eq!(copy.created_by, Actor::Repeat);
        let subs = store.subtasks(&copy.id).unwrap();
        assert_eq!(subs.len(), 1);
        assert_eq!(subs[0].title, "だ無いどこで");
        assert!(store.repeat(&task.id).unwrap().is_none());
        let r = store.repeat(&copy.id).unwrap().unwrap();
        assert_eq!(
            (r.at.as_str(), r.next_at.as_str()),
            ("2026-12-07", "2026-12-14 08:00")
        );
        assert_eq!(r.ai, "ある吾輩は猫である名前はまだ無いどこ");
        let jobs = store.repeat_ai_jobs().unwrap();
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].task_id, copy.id);
        assert!(store.sweep_repeats("2026-12-07 08:01").unwrap().is_empty());
        assert_eq!(store.task(&task.id).unwrap().status, Status::Completed);
    }

    #[test]
    fn missed_times_make_only_the_latest_copy() {
        let (mut store, task) = weekly_report();
        store
            .set_repeat(
                &task.id,
                Some(&Rule::weekly("2026-11-30")),
                "2026-11-27 12:00",
            )
            .unwrap();
        let made = store.sweep_repeats("2026-12-23 10:00").unwrap();
        assert_eq!(made.len(), 1);
        let copy = store.task(&made[0]).unwrap();
        assert_eq!(copy.due.as_deref(), Some("2026-12-21 10:00"));
        let r = store.repeat(&copy.id).unwrap().unwrap();
        assert_eq!(r.next_at, "2026-12-28 00:00");
    }

    #[test]
    fn undo_does_not_make_the_same_copy_twice() {
        let (mut store, task) = weekly_report();
        store.undo_mark().unwrap();
        store
            .set_repeat(
                &task.id,
                Some(&Rule::weekly("2026-11-30")),
                "2026-11-27 12:00",
            )
            .unwrap();
        store.undo_mark().unwrap();
        store
            .set_repeat_ai(&task.id, "下書き", "2026-11-27 12:00")
            .unwrap();
        store.undo_mark().unwrap();
        let made = store.sweep_repeats("2026-12-07 00:00").unwrap();
        assert_eq!(made.len(), 1);
        assert!(store.undo().unwrap());
        assert!(store.task(&made[0]).is_ok());
        assert!(store.sweep_repeats("2026-12-07 00:01").unwrap().is_empty());
        let open = store
            .tasks(Scope::All, &TaskFilter::default())
            .unwrap()
            .len();
        assert_eq!(open, 2);
    }

    #[test]
    fn deleting_the_task_stops_the_repeat_and_ai_jobs() {
        let (mut store, task) = weekly_report();
        store
            .set_repeat(
                &task.id,
                Some(&Rule::weekly("2026-11-30")),
                "2026-11-27 12:00",
            )
            .unwrap();
        store
            .set_repeat_ai(&task.id, "下書き", "2026-11-27 12:00")
            .unwrap();
        let made = store.sweep_repeats("2026-12-07 00:00").unwrap();
        store.delete_task(&made[0]).unwrap();
        assert!(store.repeat_ai_jobs().unwrap().is_empty());
        assert!(store.repeating_task_ids().unwrap().is_empty());
        assert!(store.sweep_repeats("2026-12-14 00:00").unwrap().is_empty());
    }

    #[test]
    fn ai_jobs_can_fail_and_be_retried() {
        let (mut store, task) = weekly_report();
        store
            .set_repeat(
                &task.id,
                Some(&Rule::weekly("2026-11-30")),
                "2026-11-27 12:00",
            )
            .unwrap();
        store
            .set_repeat_ai(&task.id, "下書き", "2026-11-27 12:00")
            .unwrap();
        let made = store.sweep_repeats("2026-12-07 00:00").unwrap();
        let job = store.take_repeat_ai().unwrap().unwrap();
        assert_eq!(
            (job.task_id.as_str(), job.prompt.as_str()),
            (made[0].as_str(), "下書き")
        );
        assert!(store.take_repeat_ai().unwrap().is_none());
        assert!(store.repeat_ai_jobs().unwrap()[0].failed);
        assert!(store.retry_repeat_ai(&job.task_id).unwrap());
        let job = store.take_repeat_ai().unwrap().unwrap();
        store.fail_repeat_ai(&job.task_id, &job.prompt).unwrap();
        assert!(store.take_repeat_ai().unwrap().is_none());
        assert!(store.repeat_ai_jobs().unwrap()[0].failed);
        assert!(store.retry_repeat_ai(&job.task_id).unwrap());
        assert_eq!(
            store.take_repeat_ai().unwrap().unwrap().task_id,
            job.task_id
        );
        store.finish_repeat_ai(&job.task_id).unwrap();
        assert!(store.repeat_ai_jobs().unwrap().is_empty());
        assert!(!store.retry_repeat_ai(&job.task_id).unwrap());
        store.fail_repeat_ai(&job.task_id, &job.prompt).unwrap();
        store.delete_task(&job.task_id).unwrap();
        store.fail_repeat_ai(&job.task_id, "下書き").unwrap();
        assert!(store.repeat_ai_jobs().unwrap().is_empty());
    }

    #[test]
    fn the_ai_text_needs_a_repeat_and_is_kept_whole() {
        let (mut store, task) = weekly_report();
        assert!(store
            .set_repeat_ai(&task.id, "下書き", "2026-11-27 12:00")
            .is_err());
        store
            .set_repeat(
                &task.id,
                Some(&Rule::weekly("2026-11-30")),
                "2026-11-27 12:00",
            )
            .unwrap();
        let long = "吾輩は猫である".repeat(3000);
        let r = store
            .set_repeat_ai(&task.id, &long, "2026-11-27 12:00")
            .unwrap();
        assert_eq!(r.ai, long);
        let r = store
            .set_repeat_ai(&task.id, "  下書き  ", "2026-11-27 12:00")
            .unwrap();
        assert_eq!(r.ai, "下書き");
        let last = store.changes(&task.id).unwrap().pop().unwrap();
        assert_eq!(
            (last.field.as_str(), last.new_value.as_str()),
            (AI_FIELD, "下書き")
        );
    }

    #[test]
    fn shifting_keeps_the_time() {
        assert_eq!(shift("2026-11-30 09:00", 7), "2026-12-07 09:00");
        assert_eq!(shift("2026-12-28", 7), "2027-01-04");
        assert_eq!(shift("2026-12-28", -28), "2026-11-30");
    }

    impl Store {
        fn add_subtask_for_test(&mut self, parent: &Task, title: &str) {
            self.create_task(
                parent.workspace_id.as_deref(),
                &TaskDraft {
                    title: title.into(),
                    parent_id: Some(parent.id.clone()),
                    due: Some("2026-11-29".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        }
    }

    #[test]
    fn 単位の名前と選べる間隔() {
        for unit in Unit::ALL {
            assert_eq!(Unit::parse(unit.as_str()), Some(unit));
        }
        assert_eq!(Unit::parse("に載"), None);
        assert_eq!(Unit::parse(""), None);
        let names: Vec<(&str, &str)> = Unit::ALL.iter().map(|u| (u.as_str(), u.label())).collect();
        assert_eq!(
            names,
            [
                ("day", "日"),
                ("week", "週間"),
                ("month", "か月"),
                ("year", "年")
            ]
        );
        assert_eq!(Unit::Day.choices(), [1, 2, 3, 4, 5, 6, 7, 10, 14]);
        assert_eq!(Unit::Week.choices(), [1, 2, 3, 4]);
        assert_eq!(Unit::Month.choices(), [1, 2, 3, 4, 6]);
        assert_eq!(Unit::Year.choices(), [1, 2]);
    }

    #[test]
    fn 保存した規則に間隔がなければ1() {
        let rule: Rule = serde_json::from_str(r#"{"unit":"day","from":"2026-11-27"}"#).unwrap();
        assert_eq!(rule.every, 1);
        assert!(rule.weekdays.is_empty());
        assert_eq!(rule.time, None);
    }

    #[test]
    fn 二週間ごとは起点の週から数える() {
        let r = rule(Unit::Week, 2, &[0, 2], "2026-11-25");
        let on: Vec<&str> = [
            "2026-11-25",
            "2026-11-30",
            "2026-12-02",
            "2026-12-07",
            "2026-12-09",
            "2026-12-14",
            "2026-12-21",
        ]
        .into_iter()
        .filter(|day| r.occurs(d(day)))
        .collect();
        assert_eq!(on, ["2026-11-25", "2026-12-07", "2026-12-09", "2026-12-21"]);
    }

    #[test]
    fn 次の回は指定の日より後で時刻まで含めて決まる() {
        let mut r = rule(Unit::Day, 1, &[], "2026-11-25");
        r.time = Some("09:00".into());
        assert_eq!(r.next_after(d("2026-11-25")), Some(d("2026-11-26")));
        assert_eq!(r.when(d("2026-11-25")), "2026-11-25 09:00");
        r.time = None;
        assert_eq!(r.when(d("2026-11-25")), "2026-11-25 00:00");
        r.time = Some("09:00".into());
        assert_eq!(
            r.upcoming(d("2026-11-24"), "2026-11-25 09:00"),
            Some(d("2026-11-26"))
        );
        assert_eq!(
            r.upcoming(d("2026-11-24"), "2026-11-25 08:59"),
            Some(d("2026-11-25"))
        );
    }

    #[test]
    fn 取り込む繰り返しはどれかが正しくなければ断る() {
        let (mut store, task) = weekly_report();
        let made = store
            .set_repeat(
                &task.id,
                Some(&Rule::weekly("2026-11-30")),
                "2026-11-27 12:00",
            )
            .unwrap()
            .unwrap();
        let ok = clean_repeat(&made).unwrap();
        assert_eq!(ok, made);
        let with = |f: fn(&mut Repeat)| {
            let mut r = made.clone();
            f(&mut r);
            r
        };
        assert!(clean_repeat(&with(|r| r.id.clear())).is_err());
        assert!(clean_repeat(&with(|r| r.task_id.clear())).is_err());
        assert!(clean_repeat(&with(|r| r.at = "2026-13-01".into())).is_err());
        assert!(clean_repeat(&with(|r| r.next_at = "あした".into())).is_err());
        let dirty = with(|r| r.ai = "  下書き \n".into());
        let cleaned = clean_repeat(&dirty).unwrap();
        assert_eq!(cleaned.ai, "下書き");
        assert_eq!(cleaned.rule, dirty.rule.clean().unwrap());
        let bad_rule = with(|r| r.rule.every = 0);
        assert!(clean_repeat(&bad_rule).is_err());
    }

    #[test]
    fn 繰り返しが付いているタスクの一覧() {
        let (mut store, task) = weekly_report();
        assert!(store.repeating_task_ids().unwrap().is_empty());
        store
            .set_repeat(
                &task.id,
                Some(&Rule::weekly("2026-11-30")),
                "2026-11-27 12:00",
            )
            .unwrap();
        assert_eq!(
            store.repeating_task_ids().unwrap(),
            HashSet::from([task.id.clone()])
        );
    }

    #[test]
    fn 繰り返しは数で断らず付けたあとも変えられる() {
        let mut store = Store::open_in_memory().unwrap();
        let now = "2026-11-27 12:00";
        let mut ids = Vec::new();
        for n in 0..520 {
            let t = store
                .create_task(
                    None,
                    &TaskDraft {
                        title: format!("t{n}"),
                        ..Default::default()
                    },
                )
                .unwrap();
            store
                .set_repeat(&t.id, Some(&Rule::weekly("2026-11-30")), now)
                .unwrap();
            ids.push(t.id);
        }
        let extra = store
            .create_task(None, &TaskDraft::titled("かもあと"))
            .unwrap();
        assert!(store
            .set_repeat(&extra.id, Some(&Rule::weekly("2026-11-30")), now)
            .is_ok());
        assert!(store
            .set_repeat(&ids[0], Some(&Rule::daily("2026-11-30")), now)
            .is_ok());
        assert!(store.set_repeat(&ids[1], None, now).unwrap().is_none());
    }

    #[test]
    fn 失敗した指示は何件でも待ち行列に残る() {
        let mut store = Store::open_in_memory().unwrap();
        let mut ids = Vec::new();
        for n in 0..60 {
            let t = store
                .create_task(
                    None,
                    &TaskDraft {
                        title: format!("t{n}"),
                        ..Default::default()
                    },
                )
                .unwrap();
            store.fail_repeat_ai(&t.id, "ニャーニャ").unwrap();
            ids.push(t.id);
            let jobs = store.repeat_ai_jobs().unwrap();
            assert!(jobs.iter().all(|j| j.failed && j.prompt == "ニャーニャ"));
            assert_eq!(jobs.len(), n + 1);
        }
        let left: Vec<String> = store
            .repeat_ai_jobs()
            .unwrap()
            .into_iter()
            .map(|j| j.task_id)
            .collect();
        assert!(ids.iter().all(|id| left.contains(id)));
    }

    #[test]
    fn 七週間ごとは起点の週から七週あけて回になる() {
        let r = rule(Unit::Week, 7, &[0], "2026-11-23");
        assert!(r.occurs(d("2026-11-23")));
        assert!(!r.occurs(d("2026-11-30")));
        assert!(!r.occurs(d("2026-12-07")));
        assert!(r.occurs(d("2027-01-11")));
        assert!(!r.occurs(d("2027-01-18")));
    }
}

#[cfg(test)]
mod own_round_tests {
    use super::*;
    use crate::TaskDraft;

    fn monday_15() -> Rule {
        Rule {
            time: Some("15:00".into()),
            ..Rule::weekly("2026-11-30")
        }
    }

    fn task(store: &mut Store) -> Task {
        store
            .create_task(None, &TaskDraft::titled("週次のまとめ"))
            .unwrap()
    }

    #[test]
    fn ai_runs_on_the_current_task_when_todays_time_has_not_passed() {
        let mut store = Store::open_in_memory().unwrap();
        let t = task(&mut store);
        let now = "2026-11-30 12:50";
        let r = store.set_repeat(&t.id, Some(&monday_15()), now).unwrap();
        assert_eq!(r.unwrap().next_at, "2026-12-07 15:00");
        let r = store.set_repeat_ai(&t.id, "まとめを書く", now).unwrap();
        assert_eq!(r.next_at, "2026-11-30 15:00");
        assert!(store.sweep_repeats("2026-11-30 14:59").unwrap().is_empty());
        let made = store.sweep_repeats("2026-11-30 15:00").unwrap();
        assert_eq!(made, [t.id.clone()]);
        let jobs = store.repeat_ai_jobs().unwrap();
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].task_id, t.id);
        assert_eq!(jobs[0].prompt, "まとめを書く");
        let r = store.repeat(&t.id).unwrap().unwrap();
        assert_eq!(r.next_at, "2026-12-07 15:00");
        assert_eq!(
            store
                .tasks(Scope::All, &TaskFilter::default())
                .unwrap()
                .len(),
            1
        );
        assert!(store.sweep_repeats("2026-11-30 15:01").unwrap().is_empty());
        let made = store.sweep_repeats("2026-12-07 15:00").unwrap();
        assert_eq!(made.len(), 1);
        assert_ne!(made[0], t.id);
    }

    #[test]
    fn changing_the_rule_or_the_instruction_moves_the_next_round() {
        let mut store = Store::open_in_memory().unwrap();
        let t = task(&mut store);
        let now = "2026-11-30 12:50";
        store
            .set_repeat(&t.id, Some(&Rule::weekly("2026-11-30")), now)
            .unwrap();
        store.set_repeat_ai(&t.id, "まとめを書く", now).unwrap();
        assert_eq!(
            store.repeat(&t.id).unwrap().unwrap().next_at,
            "2026-12-07 00:00"
        );
        let r = store.set_repeat(&t.id, Some(&monday_15()), now).unwrap();
        assert_eq!(r.unwrap().next_at, "2026-11-30 15:00");
        let r = store.set_repeat_ai(&t.id, "", now).unwrap();
        assert_eq!(r.next_at, "2026-12-07 15:00");
        let r = store
            .set_repeat_ai(&t.id, "書く", "2026-11-30 15:00")
            .unwrap();
        assert_eq!(r.next_at, "2026-12-07 15:00");
    }

    #[test]
    fn a_round_made_by_the_sweep_is_not_run_twice() {
        let mut store = Store::open_in_memory().unwrap();
        let t = task(&mut store);
        let rule = Rule {
            time: Some("09:00".into()),
            ..Rule::weekly("2026-11-30")
        };
        store
            .set_repeat(&t.id, Some(&rule), "2026-11-27 12:00")
            .unwrap();
        store
            .set_repeat_ai(&t.id, "書く", "2026-11-27 12:00")
            .unwrap();
        let made = store.sweep_repeats("2026-11-30 09:00").unwrap();
        assert!(store.take_repeat_ai().unwrap().is_some());
        store.finish_repeat_ai(&made[0]).unwrap();
        let r = store
            .set_repeat(&made[0], Some(&monday_15()), "2026-11-30 10:00")
            .unwrap();
        assert_eq!(r.unwrap().next_at, "2026-11-30 15:00");
        assert!(store.sweep_repeats("2026-11-30 15:00").unwrap().is_empty());
        assert!(store.repeat_ai_jobs().unwrap().is_empty());
        assert_eq!(
            store.repeat(&made[0]).unwrap().unwrap().next_at,
            "2026-12-07 15:00"
        );
    }

    #[test]
    fn interval_labels() {
        assert_eq!(every_label(Unit::Week, 1), "毎週");
        assert_eq!(every_label(Unit::Week, 2), "2 週間ごと");
        assert_eq!(every_label(Unit::Month, 3), "3 か月ごと");
        assert_eq!(every_label(Unit::Day, 10), "10 日ごと");
    }

    #[test]
    fn 繰り返しは英語でも出る() {
        malakt_words::within(malakt_words::Lang::En, || {
            let rule = Rule {
                unit: Unit::Week,
                every: 2,
                weekdays: vec![0, 2],
                from: "2026-12-21".into(),
                time: Some("09:00".into()),
            };
            assert_eq!(rule.label(), "Every 2 weeks on Mon, Wed 9:00");
            assert_eq!(every_label(Unit::Month, 3), "Every 3 months");
            assert_eq!(next_label("2026-12-24 09:00"), "12/24 (Thu) 9:00");
            assert_eq!(next_label("2026-12-24 00:00"), "12/24 (Thu)");
        });
    }
}
