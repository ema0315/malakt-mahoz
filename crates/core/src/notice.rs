use malakt_caldav::Trouble;
use malakt_words::{mark, say};
use rusqlite::{params, Connection, OptionalExtension, Row};
use std::collections::HashSet;

use crate::model::*;
use crate::{Result, Store};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeKind {
    Assigned,
    Commented,
    StatusChanged,
    DueToday,
    Due,
    Mentioned,
    Timer,
    Pomodoro,
    BotCheckIn,
    Missed,
    Fault,
}

impl NoticeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            NoticeKind::Assigned => "assigned",
            NoticeKind::Commented => "commented",
            NoticeKind::StatusChanged => "status_changed",
            NoticeKind::DueToday => "due_today",
            NoticeKind::Due => "due",
            NoticeKind::Mentioned => "mentioned",
            NoticeKind::Timer => "timer",
            NoticeKind::Pomodoro => "pomodoro",
            NoticeKind::BotCheckIn => "bot_check_in",
            NoticeKind::Missed => "missed",
            NoticeKind::Fault => "fault",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "assigned" => NoticeKind::Assigned,
            "commented" => NoticeKind::Commented,
            "status_changed" => NoticeKind::StatusChanged,
            "due_today" => NoticeKind::DueToday,
            "due" => NoticeKind::Due,
            "mentioned" => NoticeKind::Mentioned,
            "timer" => NoticeKind::Timer,
            "pomodoro" => NoticeKind::Pomodoro,
            "bot_check_in" => NoticeKind::BotCheckIn,
            "missed" => NoticeKind::Missed,
            "fault" => NoticeKind::Fault,
            _ => return None,
        })
    }

    pub fn rings_by_itself(self) -> bool {
        matches!(
            self,
            NoticeKind::DueToday | NoticeKind::Due | NoticeKind::Timer | NoticeKind::Pomodoro
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Place {
    Sync,
    Notices,
    Update,
}

impl Place {
    pub const ALL: [Place; 3] = [Place::Sync, Place::Notices, Place::Update];

    pub fn label(self) -> String {
        match self {
            Place::Sync => say!("連携と同期").to_owned(),
            Place::Notices => say!("通知").to_owned(),
            Place::Update => say!("アップデート").to_owned(),
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Place::Sync => "Sync",
            Place::Notices => "Notices",
            Place::Update => "Update",
        }
    }

    pub fn parse(code: &str) -> Option<Self> {
        Place::ALL.into_iter().find(|p| p.code() == code)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Failure {
    pub what: String,
    pub target: String,
    pub reason: String,
    pub count: u32,
    pub detail: String,
    pub place: Option<Place>,
}

impl Failure {
    pub fn grouped(what: &str, place: Place, troubles: &[Trouble]) -> Vec<Failure> {
        let mut found: Vec<Failure> = Vec::new();
        for trouble in troubles {
            let reason = trouble.reason.label();
            let same = found
                .iter_mut()
                .find(|f| f.target == trouble.target && f.reason == reason);
            match same {
                Some(failure) => {
                    failure.count += 1;
                    failure.detail.push('\n');
                    failure.detail.push_str(&trouble.text);
                }
                None => found.push(Failure {
                    what: what.to_owned(),
                    target: trouble.target.clone(),
                    reason,
                    count: 1,
                    detail: trouble.text.clone(),
                    place: Some(place),
                }),
            }
        }
        found
    }

    pub fn line(&self) -> String {
        match self.target.is_empty() {
            true => self.reason.clone(),
            false => format!("{} · {}", self.target, self.reason),
        }
    }
}

pub const HIDDEN_NOTICE: &str = mark!("新しい通知があります");

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub id: Id,
    pub kind: NoticeKind,
    pub task_id: Option<Id>,
    pub task_title: String,
    pub actor: String,
    pub comment_id: Option<Id>,
    pub excerpt: String,
    pub status: Option<Status>,
    pub done_count: u32,
    pub total_count: u32,
    pub created_at: i64,
    pub read_at: Option<i64>,
    pub due: Option<String>,
    pub text: String,
    pub chat_id: Option<String>,
}

impl Notice {
    pub fn is_unread(&self) -> bool {
        self.read_at.is_none()
    }

    pub fn is_new(&self, fresh: &HashSet<Id>) -> bool {
        self.is_unread() || fresh.contains(&self.id)
    }

    pub fn section(&self, fresh: &HashSet<Id>, now_ms: i64) -> String {
        if self.is_new(fresh) {
            say!("新着").to_owned()
        } else {
            crate::view::notice_day(self.created_at, now_ms)
        }
    }

    pub fn stamp(&self, now_ms: i64) -> String {
        let clock = crate::view::notice_clock(self.created_at);
        if crate::view::day_key(self.created_at) == crate::view::day_key(now_ms) {
            clock
        } else {
            let day = crate::view::notice_day(self.created_at, now_ms);
            format!("{day} {clock}")
        }
    }

    pub fn when(&self, fresh: &HashSet<Id>, now_ms: i64) -> String {
        if self.is_new(fresh) {
            self.stamp(now_ms)
        } else {
            crate::view::notice_clock(self.created_at)
        }
    }

    pub fn body(&self) -> &str {
        match self.kind {
            NoticeKind::Fault if self.failure().is_none() => sentences(&self.text).1,
            _ => &self.text,
        }
    }

    pub fn icon(&self) -> &'static str {
        match self.kind {
            NoticeKind::DueToday | NoticeKind::Due => "calendar-days",
            NoticeKind::Assigned => "user",
            NoticeKind::Commented | NoticeKind::Mentioned => "message-square",
            NoticeKind::StatusChanged => "circle-check",
            NoticeKind::Timer | NoticeKind::Pomodoro => "timer",
            NoticeKind::BotCheckIn => "sparkles",
            NoticeKind::Missed => "history",
            NoticeKind::Fault if self.due.as_deref() == Some(Place::Sync.code()) => "cloud-alert",
            NoticeKind::Fault => "circle-alert",
        }
    }

    pub fn failure(&self) -> Option<Failure> {
        (self.kind == NoticeKind::Fault && !self.task_title.is_empty()).then(|| Failure {
            what: self.task_title.clone(),
            target: self.actor.clone(),
            reason: self.excerpt.clone(),
            count: self.total_count,
            detail: self.text.clone(),
            place: self.due.as_deref().and_then(Place::parse),
        })
    }

    pub fn many(&self) -> Option<u32> {
        self.failure().map(|f| f.count).filter(|count| *count > 1)
    }

    pub fn title(&self) -> String {
        if let Some(failure) = self.failure() {
            return failure.what;
        }
        match self.kind {
            NoticeKind::Timer
            | NoticeKind::Pomodoro
            | NoticeKind::BotCheckIn
            | NoticeKind::Missed => self.text.clone(),
            NoticeKind::Fault => sentences(&self.text).0.to_owned(),
            _ => self.task_title.clone(),
        }
    }

    pub fn summary(&self) -> String {
        if let Some(failure) = self.failure() {
            return failure.line();
        }
        let who = if self.actor.is_empty() {
            say!("だれか").to_owned()
        } else {
            say!("{name} さん", name = self.actor)
        };
        match self.kind {
            NoticeKind::Timer
            | NoticeKind::Pomodoro
            | NoticeKind::BotCheckIn
            | NoticeKind::Missed => self.excerpt.clone(),
            NoticeKind::Fault => sentences(&self.text).1.to_owned(),
            NoticeKind::DueToday => say!("期限は今日").to_owned(),
            NoticeKind::Due => match self.due.as_deref() {
                Some(due) => due_summary(due, self.created_at),
                None => say!("期限"; "notice").to_owned(),
            },
            NoticeKind::Assigned if self.actor.is_empty() => say!("担当になりました").to_owned(),
            NoticeKind::Assigned => say!("{who}があなたを担当に追加", who),
            NoticeKind::Commented => say!("{who}のコメント", who),
            NoticeKind::Mentioned => say!("{who}のメンション", who),
            NoticeKind::StatusChanged => match self.status {
                Some(status) => say!("{who}が「{status}」に変更", who, status = status.label()),
                None => say!(
                    "{who}が自分の分を完了（{done}/{total} 人）",
                    who,
                    done = self.done_count,
                    total = self.total_count
                ),
            },
        }
    }

    pub fn is_read_in(&self, open: &[Id]) -> bool {
        self.kind == NoticeKind::BotCheckIn
            && [&self.task_id, &self.chat_id]
                .into_iter()
                .flatten()
                .any(|id| open.contains(id))
    }

    pub fn headline(&self) -> String {
        let title = &self.task_title;
        let who = if self.actor.is_empty() {
            say!("だれか").to_owned()
        } else {
            say!("{name} さん", name = self.actor)
        };
        match self.kind {
            NoticeKind::Timer
            | NoticeKind::Pomodoro
            | NoticeKind::BotCheckIn
            | NoticeKind::Missed
            | NoticeKind::Fault => self.text.clone(),
            NoticeKind::DueToday => say!("「{title}」の期限は今日です", title),
            NoticeKind::Due => match self.due.as_deref() {
                Some(due) => crate::alert::headline(title, due, self.created_at),
                None => say!("「{title}」の期限です", title),
            },
            NoticeKind::Assigned if self.actor.is_empty() => {
                say!("「{title}」の担当になりました", title)
            }
            NoticeKind::Assigned => {
                say!("{who}が「{title}」の担当にあなたを入れました", who, title)
            }
            NoticeKind::Commented => say!("{who}が「{title}」にコメントしました", who, title),
            NoticeKind::Mentioned => {
                say!("{who}が「{title}」であなたにメンションしました", who, title)
            }
            NoticeKind::StatusChanged => match self.status {
                Some(status) => {
                    say!(
                        "{who}が「{title}」を「{status}」にしました",
                        who,
                        title,
                        status = status.label()
                    )
                }
                None => say!(
                    "{who}が「{title}」の自分の分を完了にしました（{done}/{total} 人）",
                    who,
                    title,
                    done = self.done_count,
                    total = self.total_count
                ),
            },
        }
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct NewNotice<'a> {
    pub task_id: &'a str,
    pub actor: &'a str,
    pub comment_id: Option<&'a str>,
    pub excerpt: &'a str,
    pub status: Option<Status>,
    pub done_count: u32,
    pub total_count: u32,
    pub dedupe: Option<String>,
    pub due: Option<&'a str>,
    pub at: Option<i64>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Sweep {
    pub made: usize,
    pub next: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlertBasis {
    pub standard: crate::alert::Standard,
    pub me: Vec<Id>,
}

pub const EXCERPT_CHARS: usize = 200;

pub fn unread_ids(notices: &[Notice]) -> HashSet<Id> {
    notices
        .iter()
        .filter(|n| n.is_unread())
        .map(|n| n.id.clone())
        .collect()
}

const DAY_SECS: i64 = 24 * 60 * 60;

pub const NOTICE_KEEP: &str = "notice.keep";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NoticeKeep {
    Day,
    ThreeDays,
    #[default]
    Week,
    Month,
    Quarter,
}

impl NoticeKeep {
    pub const ALL: [NoticeKeep; 5] = [
        NoticeKeep::Day,
        NoticeKeep::ThreeDays,
        NoticeKeep::Week,
        NoticeKeep::Month,
        NoticeKeep::Quarter,
    ];

    pub fn code(self) -> &'static str {
        match self {
            NoticeKeep::Day => "1d",
            NoticeKeep::ThreeDays => "3d",
            NoticeKeep::Week => "1w",
            NoticeKeep::Month => "1m",
            NoticeKeep::Quarter => "3m",
        }
    }

    pub fn parse(code: &str) -> Option<Self> {
        NoticeKeep::ALL.into_iter().find(|k| k.code() == code)
    }

    pub fn secs(self) -> i64 {
        DAY_SECS
            * match self {
                NoticeKeep::Day => 1,
                NoticeKeep::ThreeDays => 3,
                NoticeKeep::Week => 7,
                NoticeKeep::Month => 30,
                NoticeKeep::Quarter => 90,
            }
    }

    pub fn label(self) -> String {
        match self {
            NoticeKeep::Day => say!("1 日"; "keep").to_owned(),
            NoticeKeep::ThreeDays => say!("3 日"; "keep").to_owned(),
            NoticeKeep::Week => say!("1 週間"; "keep").to_owned(),
            NoticeKeep::Month => say!("1 か月"; "keep").to_owned(),
            NoticeKeep::Quarter => say!("3 か月"; "keep").to_owned(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Expiry {
    pub deleted: usize,
    pub next: i64,
}

const COLUMNS: &str = "id, kind, task_id, task_title, actor, comment_id, excerpt, status, \
                       done_count, total_count, created_at, read_at, due, text, chat_id";

fn from_row(r: &Row<'_>) -> rusqlite::Result<Notice> {
    let kind: String = r.get(1)?;
    let status: Option<String> = r.get(7)?;
    Ok(Notice {
        id: r.get(0)?,
        kind: NoticeKind::parse(&kind).unwrap_or(NoticeKind::Commented),
        task_id: r.get(2)?,
        task_title: r.get(3)?,
        actor: r.get(4)?,
        comment_id: r.get(5)?,
        excerpt: r.get(6)?,
        status: status.as_deref().and_then(Status::parse),
        done_count: r.get(8)?,
        total_count: r.get(9)?,
        created_at: r.get(10)?,
        read_at: r.get(11)?,
        due: r.get(12)?,
        text: r.get(13)?,
        chat_id: r.get(14)?,
    })
}

pub(crate) fn insert(conn: &Connection, kind: NoticeKind, new: &NewNotice<'_>) -> Result<bool> {
    let title: String = conn
        .prepare_cached("SELECT title FROM tasks WHERE id = ?1")?
        .query_row(params![new.task_id], |r| r.get(0))?;
    let excerpt: String = new.excerpt.chars().take(EXCERPT_CHARS).collect();
    let n = conn
        .prepare_cached(
            "INSERT OR IGNORE INTO notices(id, kind, task_id, task_title, actor, comment_id, \
             excerpt, status, done_count, total_count, created_at, dedupe, due) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        )?
        .execute(params![
            new_id(),
            kind.as_str(),
            new.task_id,
            title,
            new.actor,
            new.comment_id,
            excerpt,
            new.status.map(Status::as_str),
            new.done_count,
            new.total_count,
            new.at.unwrap_or_else(now_ms),
            new.dedupe,
            new.due
        ])?;
    Ok(n > 0)
}

pub(crate) fn insert_plain(
    conn: &Connection,
    kind: NoticeKind,
    text: &str,
    excerpt: &str,
    dedupe: &str,
    at: i64,
) -> Result<bool> {
    let excerpt: String = excerpt.chars().take(EXCERPT_CHARS).collect();
    let n = conn
        .prepare_cached(
            "INSERT OR IGNORE INTO notices(id, kind, task_id, task_title, excerpt, created_at, \
             dedupe, text) VALUES (?1, ?2, NULL, '', ?3, ?4, ?5, ?6)",
        )?
        .execute(params![new_id(), kind.as_str(), excerpt, at, dedupe, text])?;
    Ok(n > 0)
}

fn sentences(text: &str) -> (&str, &str) {
    ["。", ". "]
        .iter()
        .filter_map(|end| text.split_once(end))
        .max_by_key(|(_, rest)| rest.len())
        .unwrap_or((text, ""))
}

fn due_summary(due: &str, created_at: i64) -> String {
    let day = crate::view::day_key(created_at);
    if crate::date_of(due) != day {
        return say!("期限 {when}", when = crate::view::format_date(due, &day));
    }
    match crate::time_of(due) {
        Some(time) => say!("期限は今日の {time}", time),
        None => say!("期限は今日").to_owned(),
    }
}

fn bring_back(conn: &Connection, id: &str, text: &str) -> Result<()> {
    conn.execute(
        "UPDATE notices SET text = ?2, created_at = ?3, delivered_at = ?3, read_at = NULL, \
         removed_at = NULL WHERE id = ?1",
        params![id, text, now_ms()],
    )?;
    Ok(())
}

impl Store {
    pub fn add_bot_check_in_notice(
        &mut self,
        text: &str,
        excerpt: &str,
        chat_id: &str,
        dedupe: &str,
    ) -> Result<bool> {
        let tx = crate::store::writing(&mut self.conn)?;
        let made = insert_plain(&tx, NoticeKind::BotCheckIn, text, excerpt, dedupe, now_ms())?;
        if made {
            tx.execute(
                "UPDATE notices SET chat_id = ?2 WHERE dedupe = ?1",
                params![dedupe, chat_id],
            )?;
        }
        tx.commit()?;
        Ok(made)
    }

    pub fn add_bot_comment_notice(
        &mut self,
        text: &str,
        excerpt: &str,
        chat_id: &str,
        dedupe: &str,
        task_id: &str,
    ) -> Result<bool> {
        let tx = crate::store::writing(&mut self.conn)?;
        let made = insert_plain(&tx, NoticeKind::BotCheckIn, text, excerpt, dedupe, now_ms())?;
        if made {
            tx.execute(
                "UPDATE notices SET chat_id = ?2, \
                 task_id = (SELECT id FROM tasks WHERE id = ?3), \
                 task_title = coalesce((SELECT title FROM tasks WHERE id = ?3), '') \
                 WHERE dedupe = ?1",
                params![dedupe, chat_id, task_id],
            )?;
        }
        tx.commit()?;
        Ok(made)
    }

    pub fn add_fault_notice(&mut self, text: &str) -> Result<bool> {
        let tx = crate::store::writing(&mut self.conn)?;
        let shown: Option<(String, Option<i64>)> = tx
            .query_row(
                "SELECT id, read_at FROM notices WHERE kind = ?1 AND text = ?2 \
                 ORDER BY created_at DESC LIMIT 1",
                params![NoticeKind::Fault.as_str(), text],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        match shown {
            Some((_, None)) => return Ok(false),
            Some((id, Some(_))) => bring_back(&tx, &id, text)?,
            None => {
                let dedupe = new_id();
                insert_plain(&tx, NoticeKind::Fault, text, "", &dedupe, now_ms())?;
                tx.execute(
                    "UPDATE notices SET delivered_at = created_at WHERE dedupe = ?1",
                    params![dedupe],
                )?;
            }
        }
        tx.commit()?;
        Ok(true)
    }

    pub fn put_fault_notice(&mut self, key: &str, text: &str) -> Result<bool> {
        let tx = crate::store::writing(&mut self.conn)?;
        let prefix = format!("fault:{key}:");
        let shown: Option<(String, String, bool)> = tx
            .query_row(
                "SELECT id, text, read_at IS NULL OR removed_at IS NOT NULL \
                 FROM notices WHERE kind = ?1 \
                 AND substr(dedupe, 1, length(?2)) = ?2 ORDER BY created_at DESC LIMIT 1",
                params![NoticeKind::Fault.as_str(), prefix],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        match shown {
            Some((_, shown, true)) if shown == text => return Ok(false),
            Some((id, _, _)) => bring_back(&tx, &id, text)?,
            None => {
                let dedupe = format!("{prefix}{}", new_id());
                insert_plain(&tx, NoticeKind::Fault, text, "", &dedupe, now_ms())?;
                tx.execute(
                    "UPDATE notices SET delivered_at = created_at WHERE dedupe = ?1",
                    params![dedupe],
                )?;
            }
        }
        tx.commit()?;
        Ok(true)
    }

    pub fn put_failure_notice(&mut self, key: &str, failure: &Failure) -> Result<bool> {
        let tx = crate::store::writing(&mut self.conn)?;
        let prefix = format!(
            "fault:{key}:{}\u{1f}{}\u{1f}",
            failure.target, failure.reason
        );
        let shown: Option<(String, String, u32, bool)> = tx
            .query_row(
                "SELECT id, text, total_count, read_at IS NULL OR removed_at IS NOT NULL \
                 FROM notices WHERE kind = ?1 \
                 AND substr(dedupe, 1, length(?2)) = ?2 ORDER BY created_at DESC LIMIT 1",
                params![NoticeKind::Fault.as_str(), prefix],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        let id = match shown {
            Some((_, text, count, true)) if text == failure.detail && count == failure.count => {
                return Ok(false)
            }
            Some((id, ..)) => {
                bring_back(&tx, &id, &failure.detail)?;
                id
            }
            None => {
                let dedupe = format!("{prefix}{}", new_id());
                let kind = NoticeKind::Fault;
                insert_plain(&tx, kind, &failure.detail, "", &dedupe, now_ms())?;
                tx.query_row(
                    "UPDATE notices SET delivered_at = created_at WHERE dedupe = ?1 RETURNING id",
                    params![dedupe],
                    |r| r.get(0),
                )?
            }
        };
        tx.execute(
            "UPDATE notices SET task_title = ?2, actor = ?3, excerpt = ?4, total_count = ?5, \
             due = ?6 WHERE id = ?1",
            params![
                id,
                failure.what,
                failure.target,
                failure.reason,
                failure.count,
                failure.place.map(Place::code)
            ],
        )?;
        tx.commit()?;
        Ok(true)
    }

    pub fn notices(&self, limit: usize) -> Result<Vec<Notice>> {
        let sql = format!(
            "SELECT {COLUMNS} FROM notices WHERE removed_at IS NULL \
             ORDER BY created_at DESC, id DESC LIMIT ?1"
        );
        let mut stmt = self.conn.prepare_cached(&sql)?;
        let rows = stmt.query_map(params![limit as i64], from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn unread_notice_count(&self) -> Result<u32> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM notices WHERE read_at IS NULL",
            [],
            |r| r.get(0),
        )?)
    }

    pub fn unread_bot_reports(&self) -> Result<bool> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT 1 FROM notices WHERE kind = 'bot_check_in' AND read_at IS NULL",
            )?
            .exists([])?)
    }

    pub fn mark_notice_read(&mut self, id: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE notices SET read_at = ?2 WHERE id = ?1 AND read_at IS NULL",
            params![id, now_ms()],
        )?;
        Ok(())
    }

    pub fn remove_notice(&mut self, id: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE notices SET removed_at = ?2, read_at = coalesce(read_at, ?2) \
             WHERE id = ?1 AND removed_at IS NULL",
            params![id, now_ms()],
        )?;
        Ok(())
    }

    pub fn mark_task_notices_read(&mut self, task_id: &str) -> Result<usize> {
        Ok(self.conn.execute(
            "UPDATE notices SET read_at = ?2 WHERE task_id = ?1 AND read_at IS NULL",
            params![task_id, now_ms()],
        )?)
    }

    pub fn unread_task_notices(&self, task_id: &str) -> Result<Vec<NoticeKind>> {
        let sql = format!("SELECT {COLUMNS} FROM notices WHERE task_id = ?1 AND read_at IS NULL");
        let mut stmt = self.conn.prepare_cached(&sql)?;
        let rows = stmt.query_map([task_id], |r| Ok(from_row(r)?.kind))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn unread_chat_notices(&self, chat_id: &str) -> Result<bool> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT 1 FROM notices WHERE chat_id = ?1 AND chat_id <> '' AND read_at IS NULL",
            )?
            .exists([chat_id])?)
    }

    pub fn mark_task_bot_notices_read(&mut self, task_id: &str) -> Result<usize> {
        Ok(self.conn.execute(
            "UPDATE notices SET read_at = ?2 WHERE task_id = ?1 AND kind = 'bot_check_in' \
             AND read_at IS NULL",
            params![task_id, now_ms()],
        )?)
    }

    pub fn mark_chat_notices_read(&mut self, chat_id: &str) -> Result<usize> {
        Ok(self.conn.execute(
            "UPDATE notices SET read_at = ?2 WHERE chat_id = ?1 AND chat_id <> '' \
             AND read_at IS NULL",
            params![chat_id, now_ms()],
        )?)
    }

    pub fn mark_bot_notices_read(&mut self) -> Result<usize> {
        Ok(self.conn.execute(
            "UPDATE notices SET read_at = ?1 WHERE kind = 'bot_check_in' AND read_at IS NULL",
            params![now_ms()],
        )?)
    }

    pub fn mark_all_notices_read(&mut self) -> Result<usize> {
        Ok(self.conn.execute(
            "UPDATE notices SET read_at = ?1 WHERE read_at IS NULL",
            params![now_ms()],
        )?)
    }

    pub fn notice_keep(&self) -> Result<NoticeKeep> {
        Ok(self
            .setting(NOTICE_KEEP)?
            .as_deref()
            .and_then(NoticeKeep::parse)
            .unwrap_or_default())
    }

    pub fn set_notice_keep(&mut self, keep: NoticeKeep) -> Result<()> {
        let saved = (keep != NoticeKeep::default()).then(|| keep.code());
        self.set_setting(NOTICE_KEEP, saved)
    }

    pub fn expire_notices(&mut self, now: i64) -> Result<Expiry> {
        let life = self.notice_keep()?.secs();
        let oldest = |conn: &Connection| -> Result<Option<i64>> {
            Ok(conn
                .prepare_cached("SELECT MIN(created_at) FROM notices")?
                .query_row([], |r| r.get(0))?)
        };
        let cutoff = (now - life) * 1000;
        let mut deleted = 0;
        if oldest(&self.conn)?.is_some_and(|at| at <= cutoff) {
            deleted = self
                .conn
                .prepare_cached("DELETE FROM notices WHERE created_at <= ?1")?
                .execute(params![cutoff])?;
        }
        let next = match oldest(&self.conn)? {
            Some(at) => (at + 999).div_euclid(1000) + life,
            None => now + life,
        };
        Ok(Expiry { deleted, next })
    }

    pub fn sweep_due_alerts(&mut self, now: i64) -> Result<Sweep> {
        self.sweep_alerts(now, None)
    }

    pub fn sweep_due_alerts_of(&mut self, now: i64, tasks: &[Id]) -> Result<Sweep> {
        self.sweep_alerts(now, Some(tasks))
    }

    pub fn due_alert_basis(&self) -> Result<AlertBasis> {
        let me = self
            .conn
            .prepare_cached("SELECT id FROM people WHERE is_self = 1 ORDER BY id")?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(AlertBasis {
            standard: self.due_alert_standard()?,
            me,
        })
    }

    fn sweep_alerts(&mut self, now: i64, only: Option<&[Id]>) -> Result<Sweep> {
        let life = self.notice_keep()?.secs();
        use chrono::TimeZone;
        let standard = self.due_alert_standard()?;
        let day = |secs: i64| {
            chrono::Local
                .timestamp_opt(secs, 0)
                .single()
                .map(|t| t.format("%Y-%m-%d").to_string())
                .unwrap_or_default()
        };
        let from = day(now - 86_400);
        let until = day(now + i64::from(crate::alert::MAX_DAYS + 1) * 86_400);
        let tx = crate::store::writing(&mut self.conn)?;
        let (among, only) = match only {
            Some(tasks) => (
                "AND t.id IN (SELECT value FROM json_each(?3))",
                serde_json::to_string(tasks)?,
            ),
            None => ("AND ?3 = ''", String::new()),
        };
        let rows: Vec<(Id, String, Option<String>, Option<String>)> = tx
            .prepare_cached(&format!(
                "SELECT t.id, t.due, al.timed, al.date FROM tasks t \
                 LEFT JOIN task_alerts al ON al.task_id = t.id \
                 WHERE t.due IS NOT NULL AND substr(t.due, 1, 10) BETWEEN ?1 AND ?2 \
                   AND t.status IN ('needs_action', 'in_process') {among} \
                   AND (NOT EXISTS (SELECT 1 FROM task_assignees a WHERE a.task_id = t.id) \
                        OR EXISTS (SELECT 1 FROM task_assignees a JOIN people p \
                                   ON p.id = a.person_id \
                                   WHERE a.task_id = t.id AND p.is_self = 1)) \
                 ORDER BY t.due, t.id"
            ))?
            .query_map(params![from, until, only], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let mut sweep = Sweep::default();
        for (id, due, timed, date) in &rows {
            let list = |text: &Option<String>, standard: &[u32]| -> Vec<u32> {
                match text {
                    Some(text) => crate::alert::decode(text),
                    None => standard.to_vec(),
                }
            };
            let fires = crate::alert::fire_times(
                due,
                &list(timed, &standard.timed),
                &list(date, &standard.date),
                standard.hour,
            );
            let Some(end) = crate::alert::day_end(due) else {
                continue;
            };
            if now >= end {
                continue;
            }
            if let Some(next) = fires.iter().copied().find(|at| *at > now) {
                sweep.next = Some(sweep.next.map_or(next, |n| n.min(next)));
            }
            let Some(latest) = fires
                .iter()
                .copied()
                .filter(|at| *at <= now && *at > now - life)
                .max()
            else {
                continue;
            };
            let prefix = format!("due:{id}:{due}:");
            let told: Option<i64> = tx
                .prepare_cached(
                    "SELECT dedupe FROM notices WHERE task_id = ?1 AND kind = 'due' \
                     AND substr(dedupe, 1, length(?2)) = ?2",
                )?
                .query_map(params![id, prefix], |r| r.get::<_, String>(0))?
                .filter_map(|key| key.ok()?.strip_prefix(&prefix)?.parse::<i64>().ok())
                .max();
            if told.is_some_and(|t| t >= latest) {
                continue;
            }
            let new = NewNotice {
                task_id: id,
                dedupe: Some(format!("{prefix}{latest}")),
                due: Some(due),
                at: Some(now * 1000),
                ..Default::default()
            };
            sweep.made += usize::from(insert(&tx, NoticeKind::Due, &new)?);
        }
        tx.commit()?;
        Ok(sweep)
    }

    pub fn undelivered_notices(&self) -> Result<Vec<Notice>> {
        let sql = format!(
            "SELECT {COLUMNS} FROM notices WHERE delivered_at IS NULL AND read_at IS NULL \
             ORDER BY created_at, id"
        );
        let mut stmt = self.conn.prepare_cached(&sql)?;
        let rows = stmt.query_map([], from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn take_notices(&mut self) -> Result<Vec<Notice>> {
        let pending = self.undelivered_notices()?;
        let ids: Vec<Id> = pending.iter().map(|n| n.id.clone()).collect();
        self.mark_notices_delivered(&ids)?;
        Ok(pending)
    }

    pub fn notice(&self, id: &str) -> Result<Option<Notice>> {
        let sql = format!("SELECT {COLUMNS} FROM notices WHERE id = ?1 AND removed_at IS NULL");
        let mut stmt = self.conn.prepare_cached(&sql)?;
        Ok(stmt.query_row([id], from_row).optional()?)
    }

    pub fn unread_notices_since(&self, at: i64, told: &[Id]) -> Result<Vec<Notice>> {
        let sql = format!(
            "SELECT {COLUMNS} FROM notices WHERE read_at IS NULL AND created_at >= ?1 \
             ORDER BY created_at, id"
        );
        let mut stmt = self.conn.prepare_cached(&sql)?;
        let mut found = stmt
            .query_map([at], from_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        found.retain(|n| !told.contains(&n.id));
        Ok(found)
    }

    pub fn mark_notices_delivered(&mut self, ids: &[Id]) -> Result<()> {
        let now = now_ms();
        let mut stmt = self
            .conn
            .prepare_cached("UPDATE notices SET delivered_at = ?2 WHERE id = ?1")?;
        for id in ids {
            stmt.execute(params![id, now])?;
        }
        Ok(())
    }

    pub(crate) fn open_tasks_of_self(&self) -> Result<Vec<Id>> {
        let mut stmt = self.conn.prepare(
            "SELECT a.task_id FROM task_assignees a \
             JOIN people p ON p.id = a.person_id AND p.is_self = 1 \
             JOIN tasks t ON t.id = a.task_id \
             WHERE t.status IN ('needs_action', 'in_process') ORDER BY a.task_id",
        )?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub(crate) fn notify_newly_assigned(&mut self, before: &[Id]) -> Result<usize> {
        let after = self.open_tasks_of_self()?;
        let mut made = 0;
        for id in after.iter().filter(|id| !before.contains(id)) {
            let new = NewNotice {
                task_id: id,
                dedupe: Some(format!("assigned:{id}")),
                ..Default::default()
            };
            made += usize::from(insert(&self.conn, NoticeKind::Assigned, &new)?);
        }
        Ok(made)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (Store, Person, Person) {
        let mut s = Store::open_in_memory().unwrap();
        let me = s.create_person("自分", true).unwrap();
        let phj6yuzl = s.create_person("zcqb7stw", false).unwrap();
        (s, me, phj6yuzl)
    }

    fn task(s: &mut Store, title: &str, due: Option<&str>, assignees: &[&Person]) -> Task {
        let draft = TaskDraft {
            title: title.into(),
            due: due.map(str::to_owned),
            assignee_ids: assignees.iter().map(|p| p.id.clone()).collect(),
            ..Default::default()
        };
        s.create_task(None, &draft).unwrap()
    }

    fn at(text: &str) -> i64 {
        use chrono::TimeZone;
        let t = chrono::NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M").unwrap();
        chrono::Local
            .from_local_datetime(&t)
            .earliest()
            .unwrap()
            .timestamp()
    }

    #[test]
    fn the_time_notices_are_kept_stays_after_the_store_is_opened_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("q7xk2mvp.db");
        Store::open(&path)
            .unwrap()
            .set_notice_keep(NoticeKeep::Month)
            .unwrap();
        assert_eq!(
            Store::open(&path).unwrap().notice_keep().unwrap(),
            NoticeKeep::Month
        );
    }

    #[test]
    fn due_alerts_come_at_the_chosen_times_once() {
        let (mut s, me, phj6yuzl) = setup();
        let mine = task(&mut s, "自分の", Some("2026-12-24"), &[&me, &phj6yuzl]);
        let timed = task(&mut s, "りと浮い", Some("2026-12-24 18:00"), &[]);
        task(&mut s, "ほかの人の", Some("2026-12-24"), &[&phj6yuzl]);
        task(&mut s, "明日", Some("2026-12-25"), &[&me]);
        let done = task(&mut s, "済み", Some("2026-12-24"), &[&me]);
        s.set_task_status(&done.id, Status::Completed).unwrap();

        let sweep = s.sweep_due_alerts(at("2026-12-24 08:59")).unwrap();
        assert_eq!(sweep.made, 0);
        assert_eq!(sweep.next, Some(at("2026-12-24 09:00")));
        let sweep = s.sweep_due_alerts(at("2026-12-24 09:00")).unwrap();
        assert_eq!(sweep.made, 1);
        assert_eq!(sweep.next, Some(at("2026-12-24 18:00")));
        assert_eq!(s.sweep_due_alerts(at("2026-12-24 12:00")).unwrap().made, 0);
        assert_eq!(s.sweep_due_alerts(at("2026-12-24 18:00")).unwrap().made, 1);
        let notices = s.notices(10).unwrap();
        let ids: Vec<&str> = notices
            .iter()
            .filter_map(|n| n.task_id.as_deref())
            .collect();
        assert_eq!(ids, [timed.id.as_str(), mine.id.as_str()]);
        assert!(notices
            .iter()
            .all(|n| n.kind == NoticeKind::Due && n.is_unread()));
        assert_eq!(notices[1].headline(), "「自分の」の期限は今日です");
        let mut draft = TaskDraft::from(&s.task(&mine.id).unwrap());
        draft.due = Some("2026-12-25".into());
        s.update_task(&mine.id, &draft).unwrap();
        assert_eq!(s.sweep_due_alerts(at("2026-12-25 09:30")).unwrap().made, 2);
    }

    #[test]
    fn a_sweep_of_chosen_tasks_alerts_only_those_tasks() {
        let (mut s, me, _) = setup();
        s.set_due_alert_timed(&[0, 60]).unwrap();
        let first = task(&mut s, "吾輩は猫", Some("2026-12-24 18:00"), &[&me]);
        let second = task(&mut s, "名前はまだ", Some("2026-12-24 19:00"), &[&me]);
        let now = at("2026-12-24 18:30");
        let sweep = s.sweep_due_alerts_of(now, &[first.id.clone()]).unwrap();
        assert_eq!((sweep.made, sweep.next), (1, None));
        let told = |s: &Store| -> Vec<Id> {
            s.notices(10)
                .unwrap()
                .into_iter()
                .filter_map(|n| n.task_id)
                .collect()
        };
        assert_eq!(told(&s), [first.id.clone()]);
        let sweep = s.sweep_due_alerts_of(now, &[second.id.clone()]).unwrap();
        assert_eq!((sweep.made, sweep.next), (1, Some(at("2026-12-24 19:00"))));
        assert_eq!(told(&s).len(), 2);
        assert_eq!(s.sweep_due_alerts(now).unwrap().made, 0);
        let basis = s.due_alert_basis().unwrap();
        assert_eq!(basis.me, [me.id]);
        assert_eq!(basis.standard.timed, [0, 60]);
    }

    #[test]
    fn several_alerts_and_overrides() {
        let (mut s, me, _) = setup();
        let meeting = task(&mut s, "感じ", Some("2026-12-24 18:00"), &[&me]);
        s.set_due_alert_timed(&[0, 5, 1440]).unwrap();
        assert_eq!(s.sweep_due_alerts(at("2026-12-23 18:00")).unwrap().made, 1);
        let sweep = s.sweep_due_alerts(at("2026-12-24 17:55")).unwrap();
        assert_eq!(sweep.made, 1);
        assert_eq!(sweep.next, Some(at("2026-12-24 18:00")));
        assert_eq!(
            s.notices(1).unwrap()[0].headline(),
            "「感じ」の期限まであと 5 分です"
        );
        s.set_task_alerts(&crate::alert::TaskAlerts {
            task_id: meeting.id.clone(),
            timed: Some(vec![]),
            date: None,
        })
        .unwrap();
        let sweep = s.sweep_due_alerts(at("2026-12-24 18:00")).unwrap();
        assert_eq!((sweep.made, sweep.next), (0, None));
    }

    #[test]
    fn opening_late_tells_only_the_latest_alert() {
        let (mut s, me, _) = setup();
        task(&mut s, "感じ", Some("2026-12-24 18:00"), &[&me]);
        s.set_due_alert_timed(&[0, 60, 1440]).unwrap();
        assert_eq!(s.sweep_due_alerts(at("2026-12-24 17:10")).unwrap().made, 1);
        assert_eq!(s.sweep_due_alerts(at("2026-12-24 17:20")).unwrap().made, 0);
        assert_eq!(
            s.notices(1).unwrap()[0].headline(),
            "「感じ」の期限まであと 50 分です"
        );
        assert_eq!(s.sweep_due_alerts(at("2026-12-25 00:00")).unwrap().made, 0);
    }

    #[test]
    fn new_notices_are_taken_once_and_found_after_a_time() {
        let (mut s, me, _) = setup();
        let id = task(&mut s, "a", None, &[&me]).id;
        s.add_bot_comment_notice("w9d2", "f4tm8y", "c7hx", "k3vp", &id)
            .unwrap();
        let taken = s.take_notices().unwrap();
        let told: Vec<_> = taken.iter().map(|n| n.text.as_str()).collect();
        assert_eq!(told, ["w9d2"]);
        assert!(s.take_notices().unwrap().is_empty());
        let at = taken[0].created_at;
        let first = [taken[0].id.clone()];
        assert_eq!(s.unread_notices_since(at, &[]).unwrap(), taken);
        assert!(s.unread_notices_since(at, &first).unwrap().is_empty());
        assert!(s.unread_notices_since(at + 1, &[]).unwrap().is_empty());
        assert_eq!(s.notice(&first[0]).unwrap().as_ref(), taken.first());
        s.add_bot_comment_notice("t4hz9w", "f4tm8y", "c7hx", "p6wn", &id)
            .unwrap();
        s.conn
            .execute("UPDATE notices SET created_at = ?1", [at])
            .unwrap();
        let second = s.unread_notices_since(at, &first).unwrap();
        assert_eq!(second.len(), 1);
        assert_eq!(second[0].text, "t4hz9w");
        assert!(taken[0].is_read_in(&[id]) && taken[0].is_read_in(&["c7hx".into()]));
        assert!(!taken[0].is_read_in(&["q5zn".into()]));
        assert!(!taken[0].kind.rings_by_itself() && NoticeKind::Due.rings_by_itself());
    }

    #[test]
    fn read_and_delivery_state() {
        let (mut s, me, _) = setup();
        let a = task(&mut s, "a", Some("2026-12-24"), &[&me]);
        task(&mut s, "b", Some("2026-12-24"), &[&me]);
        s.sweep_due_alerts(at("2026-12-24 10:00")).unwrap();
        let pending = s.undelivered_notices().unwrap();
        assert_eq!(pending.len(), 2);
        assert_eq!(pending[0].headline(), "「a」の期限は今日です");
        let ids: Vec<Id> = pending.iter().map(|n| n.id.clone()).collect();
        s.mark_notices_delivered(&ids[..1]).unwrap();
        assert_eq!(s.undelivered_notices().unwrap().len(), 1);
        s.mark_notice_read(&ids[1]).unwrap();
        assert!(s.undelivered_notices().unwrap().is_empty());
        assert_eq!(s.unread_notice_count().unwrap(), 1);
        assert_eq!(s.mark_all_notices_read().unwrap(), 1);
        assert_eq!(s.mark_all_notices_read().unwrap(), 0);
        assert_eq!(s.unread_notice_count().unwrap(), 0);
        s.delete_task(&a.id).unwrap();
        assert_eq!(s.notices(10).unwrap().len(), 1);
    }

    #[test]
    fn the_sweep_keeps_every_notice_old_or_read() {
        let (mut s, me, _) = setup();
        let t = task(&mut s, "a", None, &[&me]);
        for i in 0..520 {
            let new = NewNotice {
                task_id: &t.id,
                excerpt: &"あ".repeat(300),
                dedupe: Some(format!("k{i}")),
                ..Default::default()
            };
            assert!(insert(&s.conn, NoticeKind::Commented, &new).unwrap());
        }
        assert_eq!(
            s.notices(1).unwrap()[0].excerpt.chars().count(),
            EXCERPT_CHARS
        );
        s.sweep_due_alerts(at("2026-12-24 10:00")).unwrap();
        assert_eq!(s.notices(10_000).unwrap().len(), 520);
        let old = now_ms() - 3650 * 24 * 60 * 60 * 1000;
        s.conn
            .execute(
                "UPDATE notices SET read_at = ?1 WHERE rowid % 2 = 0",
                params![old],
            )
            .unwrap();
        s.sweep_due_alerts(at("2026-12-24 10:00")).unwrap();
        let left = s.notices(10_000).unwrap();
        assert_eq!(left.len(), 520);
        assert_eq!(left.iter().filter(|n| !n.is_unread()).count(), 260);
    }

    #[test]
    fn a_fault_of_one_key_keeps_one_row_and_comes_back_unread() {
        let (mut s, _, _) = setup();
        assert!(s.put_fault_notice("k3vq9m2x", "p7wd1nzs 2").unwrap());
        assert!(!s.put_fault_notice("k3vq9m2x", "p7wd1nzs 2").unwrap());
        assert!(s.put_fault_notice("k3vq9m2x", "p7wd1nzs 1").unwrap());
        let listed = s.notices(10).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].text, "p7wd1nzs 1");
        s.mark_all_notices_read().unwrap();
        assert!(s.put_fault_notice("k3vq9m2x", "p7wd1nzs 3").unwrap());
        let listed = s.notices(10).unwrap();
        assert_eq!(listed.len(), 1);
        assert!(listed[0].is_unread());
    }

    #[test]
    fn failures_of_one_target_and_reason_share_a_row_that_counts_them() {
        use malakt_caldav::Reason;
        let mut s = Store::open_in_memory().unwrap();
        let troubles = |n: usize| -> Vec<Trouble> {
            (0..n)
                .map(|i| Trouble::new("k3vq9m2x", Reason::ReadOnly, format!("p7wd{i}")))
                .chain([Trouble::new("k3vq9m2x", Reason::Auth, "c4wn8rtd")])
                .collect()
        };
        let put = |s: &mut Store, n: usize| -> Vec<bool> {
            Failure::grouped("q7xk2mvp", Place::Sync, &troubles(n))
                .iter()
                .map(|f| s.put_failure_notice("m2cv7dkx", f).unwrap())
                .collect()
        };
        assert_eq!(put(&mut s, 32), [true, true]);
        assert_eq!(put(&mut s, 32), [false, false]);
        s.mark_all_notices_read().unwrap();
        assert_eq!(put(&mut s, 11), [true, true]);
        let listed = s.notices(9).unwrap();
        assert_eq!(listed.len(), 2);
        let row = listed.iter().find(|n| n.many().is_some()).unwrap();
        assert!(row.is_unread());
        assert_eq!(row.title(), "q7xk2mvp");
        assert_eq!(row.summary(), "k3vq9m2x · 書き込み不可");
        assert_eq!(row.many(), Some(11));
        assert_eq!(row.text.lines().count(), 11);
        assert_eq!(row.failure().unwrap().place, Some(Place::Sync));
        assert_eq!(row.icon(), "cloud-alert");
    }

    #[test]
    fn notices_go_away_a_week_after_they_came() {
        let (mut s, me, _) = setup();
        let t = task(&mut s, "a", None, &[&me]);
        let now = at("2026-12-24 10:00");
        let day = 24 * 60 * 60;
        for (key, ago) in [("k8", 8 * day), ("k7", 7 * day), ("k6", 6 * day), ("k0", 0)] {
            let new = NewNotice {
                task_id: &t.id,
                dedupe: Some(key.into()),
                at: Some((now - ago) * 1000),
                ..Default::default()
            };
            assert!(insert(&s.conn, NoticeKind::Commented, &new).unwrap());
        }
        let expiry = s.expire_notices(now).unwrap();
        assert_eq!(expiry.deleted, 2);
        assert_eq!(expiry.next, now + day);
        let left: Vec<i64> = s
            .notices(10)
            .unwrap()
            .iter()
            .map(|n| n.created_at)
            .collect();
        assert_eq!(left, [now * 1000, (now - 6 * day) * 1000]);
        assert_eq!(s.expire_notices(now + day - 1).unwrap().deleted, 0);
        let expiry = s.expire_notices(now + day).unwrap();
        assert_eq!(expiry.deleted, 1);
        assert_eq!(expiry.next, now + 7 * day);
        let expiry = s.expire_notices(now + 7 * day).unwrap();
        assert_eq!(expiry.deleted, 1);
        assert!(s.notices(10).unwrap().is_empty());
        assert_eq!(expiry.next, now + 14 * day);
    }

    #[test]
    fn a_due_alert_is_not_told_again_after_its_notice_went_away() {
        let (mut s, me, _) = setup();
        s.set_due_alert_date(&[28]).unwrap();
        task(&mut s, "吾輩は", Some("2026-12-24"), &[&me]);
        assert_eq!(s.sweep_due_alerts(at("2026-11-26 09:00")).unwrap().made, 1);
        let later = at("2026-12-04 09:00");
        assert_eq!(s.expire_notices(later).unwrap().deleted, 1);
        assert_eq!(s.sweep_due_alerts(later).unwrap().made, 0);
        assert!(s.notices(10).unwrap().is_empty());
    }

    #[test]
    fn a_removed_notice_is_not_listed_or_made_again_and_ages_out_with_the_rest() {
        let (mut s, me, _) = setup();
        s.set_due_alert_date(&[28]).unwrap();
        task(&mut s, "吾輩は", Some("2026-12-24"), &[&me]);
        let made = at("2026-11-26 09:00");
        assert_eq!(s.sweep_due_alerts(made).unwrap().made, 1);
        let id = s.notices(10).unwrap()[0].id.clone();
        s.remove_notice(&id).unwrap();
        assert!(s.notices(10).unwrap().is_empty());
        assert!(s.notice(&id).unwrap().is_none());
        assert_eq!(s.unread_notice_count().unwrap(), 0);
        assert!(s.undelivered_notices().unwrap().is_empty());
        assert_eq!(s.sweep_due_alerts(made).unwrap().made, 0);
        let later = at("2026-12-04 09:00");
        assert_eq!(s.expire_notices(later).unwrap().deleted, 1);
    }

    #[test]
    fn removing_one_notice_keeps_its_task_and_other_notices() {
        let (mut s, me, _) = setup();
        let linked = task(&mut s, "吾輩は", None, &[&me]);
        let add = |s: &mut Store| {
            s.add_bot_comment_notice("名前は", "", "w9tz4bnc", "h5pk7qse", &linked.id)
                .unwrap()
        };
        assert!(add(&mut s));
        let id = s.notices(1).unwrap()[0].id.clone();
        s.put_fault_notice("q7xk2mvp", "m2vx8rjd").unwrap();
        s.remove_notice(&id).unwrap();
        assert!(!add(&mut s));
        let left = s.notices(10).unwrap();
        assert_eq!(left.len(), 1);
        assert_ne!(left[0].id, id);
        assert_eq!(s.task(&linked.id).unwrap().title, linked.title);
    }

    #[test]
    fn a_removed_failure_stays_away_until_it_changes() {
        let mut s = Store::open_in_memory().unwrap();
        let failure = |count| Failure {
            what: "q7xk2mvp".into(),
            target: "m2vx8rjd".into(),
            reason: "w9tz4bnc".into(),
            count,
            detail: "h5pk7qse".into(),
            place: None,
        };
        let remove = |s: &mut Store| {
            let id = s.notices(1).unwrap()[0].id.clone();
            s.remove_notice(&id).unwrap();
        };
        assert!(s.put_failure_notice("c4wn8rtd", &failure(3)).unwrap());
        remove(&mut s);
        assert!(!s.put_failure_notice("c4wn8rtd", &failure(3)).unwrap());
        assert!(s.notices(10).unwrap().is_empty());
        assert!(s.put_failure_notice("c4wn8rtd", &failure(4)).unwrap());
        assert_eq!(s.notices(10).unwrap().len(), 1);
        assert!(s.put_fault_notice("t6rc1vbn", "b8nq3v").unwrap());
        remove(&mut s);
        assert!(!s.put_fault_notice("t6rc1vbn", "b8nq3v").unwrap());
        assert!(s.put_fault_notice("t6rc1vbn", "z6qp3n").unwrap());
    }

    #[test]
    fn unread_and_undelivered_notices_are_found_through_their_own_indexes() {
        let (s, _, _) = setup();
        let plan = |sql: &str| -> String {
            s.conn
                .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
                .unwrap()
                .query_map([], |r| r.get::<_, String>(3))
                .unwrap()
                .collect::<rusqlite::Result<Vec<_>>>()
                .unwrap()
                .join("\n")
        };
        assert!(
            plan("SELECT COUNT(*) FROM notices WHERE read_at IS NULL").contains("notices_unread")
        );
        assert!(plan(
            "UPDATE notices SET read_at = 1 WHERE chat_id = 'c' AND chat_id <> '' \
             AND read_at IS NULL"
        )
        .contains("notices_unread"));
        assert!(plan(&format!(
            "SELECT {COLUMNS} FROM notices WHERE delivered_at IS NULL AND read_at IS NULL \
             ORDER BY created_at, id"
        ))
        .contains("notices_undelivered"));
        assert!(plan("SELECT MIN(created_at) FROM notices").contains("notices_created"));
    }

    #[test]
    fn headlines() {
        let base = Notice {
            id: "n".into(),
            kind: NoticeKind::Commented,
            task_id: Some("t".into()),
            task_title: "じが".into(),
            actor: "zcqb7stw".into(),
            comment_id: None,
            excerpt: String::new(),
            status: None,
            done_count: 0,
            total_count: 0,
            created_at: 0,
            read_at: None,
            due: None,
            text: String::new(),
            chat_id: None,
        };
        let with = |f: &dyn Fn(&mut Notice)| {
            let mut n = base.clone();
            f(&mut n);
            n.headline()
        };
        assert_eq!(base.headline(), "zcqb7stw さんが「じが」にコメントしました");
        assert_eq!(
            with(&|n| n.kind = NoticeKind::Mentioned),
            "zcqb7stw さんが「じが」であなたにメンションしました"
        );
        assert_eq!(
            with(&|n| {
                n.kind = NoticeKind::StatusChanged;
                n.status = Some(Status::Completed);
            }),
            "zcqb7stw さんが「じが」を「完了」にしました"
        );
        assert_eq!(
            with(&|n| {
                n.kind = NoticeKind::StatusChanged;
                n.done_count = 1;
                n.total_count = 3;
            }),
            "zcqb7stw さんが「じが」の自分の分を完了にしました（1/3 人）"
        );
        assert_eq!(
            with(&|n| {
                n.kind = NoticeKind::Assigned;
                n.actor.clear();
            }),
            "「じが」の担当になりました"
        );
        assert_eq!(
            with(&|n| {
                n.kind = NoticeKind::Commented;
                n.actor.clear();
            }),
            "だれかが「じが」にコメントしました"
        );
    }

    #[test]
    fn importing_tasks_assigned_to_me_notifies_once() {
        let (mut theirs, me, _) = setup();
        let mut mine = Store::open_in_memory().unwrap();
        let mut zip = std::io::Cursor::new(Vec::new());
        crate::archive::export(&theirs, &mut zip).unwrap();
        zip.set_position(0);
        crate::archive::import(&mut mine, &mut zip).unwrap();
        assert_eq!(mine.unread_notice_count().unwrap(), 0);

        let t = task(&mut theirs, "かりである吾輩", None, &[&me]);
        task(&mut theirs, "だけは記", None, &[]);
        for _ in 0..2 {
            let mut zip = std::io::Cursor::new(Vec::new());
            crate::archive::export(&theirs, &mut zip).unwrap();
            zip.set_position(0);
            crate::archive::import(&mut mine, &mut zip).unwrap();
        }
        let notices = mine.notices(10).unwrap();
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].kind, NoticeKind::Assigned);
        assert_eq!(notices[0].task_id.as_ref(), Some(&t.id));
        assert_eq!(
            notices[0].headline(),
            "「かりである吾輩」の担当になりました"
        );
    }

    #[test]
    fn 通知の種類は保存した名前から元に戻る() {
        for kind in [
            NoticeKind::Assigned,
            NoticeKind::Commented,
            NoticeKind::StatusChanged,
            NoticeKind::DueToday,
            NoticeKind::Due,
            NoticeKind::Mentioned,
        ] {
            assert_eq!(NoticeKind::parse(kind.as_str()), Some(kind));
        }
        assert_eq!(NoticeKind::parse("commented"), Some(NoticeKind::Commented));
        assert_eq!(NoticeKind::parse("due_today"), Some(NoticeKind::DueToday));
        assert_eq!(NoticeKind::parse("いう人間"), None);
    }

    #[test]
    fn 既読にした通知は未読に数えない() {
        let (mut s, me, _) = setup();
        let t = task(&mut s, "タスク", None, &[&me]);
        s.notify_newly_assigned(&[]).unwrap();
        let n = s.notices(10).unwrap().remove(0);
        assert!(n.is_unread());
        s.mark_notice_read(&n.id).unwrap();
        let n = s.notices(10).unwrap().remove(0);
        assert_eq!(n.task_id.as_ref(), Some(&t.id));
        assert!(!n.is_unread());
    }

    #[test]
    fn opening_a_task_or_a_chat_reads_only_its_own_notices() {
        let (mut s, me, _) = setup();
        let a = task(&mut s, "吾輩は", Some("2026-12-24"), &[&me]);
        let b = task(&mut s, "猫である", Some("2026-12-24"), &[&me]);
        s.sweep_due_alerts(at("2026-12-24 10:00")).unwrap();
        s.add_bot_check_in_notice("名前は", "まだ", "q7xk2mvp", "m2vx8rjd")
            .unwrap();
        s.add_bot_check_in_notice("無い", "", "w9tz4bnc", "h5pk7qse")
            .unwrap();
        s.add_bot_check_in_notice("どこで", "", "", "r3nd8fyq")
            .unwrap();
        assert_eq!(s.unread_notice_count().unwrap(), 5);

        assert_eq!(s.mark_task_notices_read(&a.id).unwrap(), 1);
        assert_eq!(s.mark_task_notices_read(&a.id).unwrap(), 0);
        assert_eq!(s.mark_chat_notices_read("q7xk2mvp").unwrap(), 1);
        assert_eq!(s.mark_chat_notices_read("q7xk2mvp").unwrap(), 0);
        assert_eq!(s.mark_chat_notices_read("").unwrap(), 0);
        let unread: Vec<(Option<Id>, Option<String>)> = s
            .notices(10)
            .unwrap()
            .into_iter()
            .filter(Notice::is_unread)
            .map(|n| (n.task_id, n.chat_id))
            .collect();
        assert_eq!(unread.len(), 3);
        assert!(unread.contains(&(Some(b.id.clone()), None)));
        assert!(unread.contains(&(None, Some("w9tz4bnc".into()))));
        assert!(unread.contains(&(None, Some(String::new()))));
    }

    #[test]
    fn reading_the_bot_notices_leaves_the_other_kinds_unread() {
        let (mut s, me, _) = setup();
        let a = task(&mut s, "吾輩は", Some("2026-12-24"), &[&me]);
        s.sweep_due_alerts(at("2026-12-24 10:00")).unwrap();
        s.add_bot_check_in_notice("名前は", "まだ", "q7xk2mvp", "m2vx8rjd")
            .unwrap();
        s.add_bot_comment_notice("無い", "", "w9tz4bnc", "h5pk7qse", &a.id)
            .unwrap();
        assert_eq!(s.unread_notice_count().unwrap(), 3);
        assert_eq!(s.mark_bot_notices_read().unwrap(), 2);
        assert_eq!(s.mark_bot_notices_read().unwrap(), 0);
        let unread: Vec<NoticeKind> = s
            .notices(10)
            .unwrap()
            .into_iter()
            .filter(Notice::is_unread)
            .map(|n| n.kind)
            .collect();
        assert_eq!(unread, [NoticeKind::Due]);
    }

    #[test]
    fn a_bot_comment_notice_belongs_to_its_task() {
        let (mut s, me, _) = setup();
        let a = task(&mut s, "吾輩は", None, &[&me]);
        let b = task(&mut s, "猫である", Some("2026-12-24"), &[&me]);
        s.sweep_due_alerts(at("2026-12-24 10:00")).unwrap();
        assert!(s
            .add_bot_comment_notice("名前は", "まだ", "q7xk2mvp", "m2vx8rjd", &a.id)
            .unwrap());
        assert!(!s
            .add_bot_comment_notice("名前は", "まだ", "q7xk2mvp", "m2vx8rjd", &a.id)
            .unwrap());
        assert!(s
            .add_bot_comment_notice("無い", "", "w9tz4bnc", "h5pk7qse", &b.id)
            .unwrap());
        let made = s.notices(10).unwrap();
        let on_a = made
            .iter()
            .find(|n| n.chat_id.as_deref() == Some("q7xk2mvp"))
            .unwrap();
        assert_eq!(on_a.kind, NoticeKind::BotCheckIn);
        assert_eq!(on_a.task_id.as_ref(), Some(&a.id));
        assert_eq!(on_a.task_title, "吾輩は");
        assert_eq!(on_a.headline(), "名前は");
        assert_eq!(s.unread_notice_count().unwrap(), 3);

        assert_eq!(s.mark_task_bot_notices_read(&b.id).unwrap(), 1);
        assert_eq!(s.mark_task_bot_notices_read(&b.id).unwrap(), 0);
        assert_eq!(s.unread_notice_count().unwrap(), 2);
        assert_eq!(s.mark_task_notices_read(&a.id).unwrap(), 1);
        assert_eq!(s.mark_task_notices_read(&b.id).unwrap(), 1);
        assert_eq!(s.unread_notice_count().unwrap(), 0);
    }

    #[test]
    fn 担当になった通知は操作した人がいれば名前を出す() {
        let (mut s, me, _) = setup();
        task(&mut s, "タスク", None, &[&me]);
        s.notify_newly_assigned(&[]).unwrap();
        let mut n = s.notices(10).unwrap().remove(0);
        assert_eq!(n.headline(), "「タスク」の担当になりました");
        n.actor = "zcqb7stw".into();
        assert_eq!(
            n.headline(),
            "zcqb7stw さんが「タスク」の担当にあなたを入れました"
        );
    }

    #[test]
    fn 同じ印の通知は二度作らない() {
        let (mut s, me, _) = setup();
        let t = task(&mut s, "タスク", None, &[&me]);
        let new = NewNotice {
            task_id: &t.id,
            dedupe: Some("same".into()),
            ..Default::default()
        };
        assert!(insert(&s.conn, NoticeKind::Commented, &new).unwrap());
        assert!(!insert(&s.conn, NoticeKind::Commented, &new).unwrap());
        assert_eq!(s.notices(10).unwrap().len(), 1);
    }

    #[test]
    fn 取り込みで新しく担当になったタスクだけ一度知らせる() {
        let (mut s, me, _) = setup();
        let t = task(&mut s, "タスク", None, &[&me]);
        assert_eq!(s.notify_newly_assigned(&[t.id.clone()]).unwrap(), 0);
        assert!(s.notices(10).unwrap().is_empty());
        assert_eq!(s.notify_newly_assigned(&[]).unwrap(), 1);
        assert_eq!(s.notify_newly_assigned(&[]).unwrap(), 0);
        assert_eq!(s.notices(10).unwrap().len(), 1);
        let other = task(&mut s, "もう一つ", None, &[&me]);
        assert_eq!(s.notify_newly_assigned(&[t.id.clone()]).unwrap(), 1);
        assert_eq!(s.notices(10).unwrap().len(), 2);
        assert_eq!(s.notices(10).unwrap()[0].task_id.as_ref(), Some(&other.id));
    }

    #[test]
    fn 期限の4週間前の通知は先の期限でも次の時刻に入る() {
        use chrono::Days;
        let (mut s, me, _) = setup();
        let now = at("2026-12-01 12:00");
        let day = |n: u64| {
            chrono::NaiveDate::from_ymd_opt(2026, 12, 1)
                .unwrap()
                .checked_add_days(Days::new(n))
                .unwrap()
                .format("%Y-%m-%d")
                .to_string()
        };
        s.set_due_alert_date(&[28]).unwrap();
        task(&mut s, "29 日後", Some(&day(29)), &[&me]);
        let sweep = s.sweep_due_alerts(now).unwrap();
        assert_eq!(sweep.made, 0);
        assert_eq!(sweep.next, Some(at("2026-12-02 09:00")));
        task(&mut s, "28 日後", Some(&day(28)), &[&me]);
        let sweep = s.sweep_due_alerts(now).unwrap();
        assert_eq!(sweep.made, 1);
    }

    #[test]
    fn a_new_notice_of_another_day_shows_the_day_with_its_time() {
        let mut s = Store::open_in_memory().unwrap();
        s.add_fault_notice("q7xk2mvp。c4wn8rtd").unwrap();
        let mut notice = s.notices(1).unwrap().remove(0);
        notice.created_at = at("2026-12-23 23:59") * 1000;
        let fresh = HashSet::new();
        let today = at("2026-12-23 23:59") * 1000;
        let next = at("2026-12-24 00:00") * 1000;
        assert_eq!(notice.when(&fresh, today), "23:59");
        assert_eq!(notice.when(&fresh, next), "昨日 23:59");
        notice.read_at = Some(next);
        assert_eq!(notice.when(&fresh, next), "23:59");
        assert_eq!(notice.body(), "c4wn8rtd");
    }

    #[test]
    fn a_failure_is_listed_once_until_read_and_never_rings() {
        let mut s = Store::open_in_memory().unwrap();
        assert!(s.add_fault_notice("q7xk2mvp").unwrap());
        assert!(!s.add_fault_notice("q7xk2mvp").unwrap());
        assert_eq!(s.notices(9).unwrap()[0].headline(), "q7xk2mvp");
        assert!(s.undelivered_notices().unwrap().is_empty());
        s.mark_all_notices_read().unwrap();
        assert!(s.add_fault_notice("q7xk2mvp").unwrap());
    }

    #[test]
    fn a_chosen_keep_decides_when_notices_go() {
        let mut s = Store::open_in_memory().unwrap();
        assert_eq!(s.notice_keep().unwrap(), NoticeKeep::Week);
        for keep in NoticeKeep::ALL {
            s.set_notice_keep(keep).unwrap();
            assert_eq!(s.notice_keep().unwrap(), keep);
        }
        s.set_notice_keep(NoticeKeep::Day).unwrap();
        s.add_fault_notice("q7xk2mvp").unwrap();
        let came = s.notices(9).unwrap()[0].created_at / 1000;
        let day = NoticeKeep::Day.secs();
        assert_eq!(s.expire_notices(came + day - 1).unwrap().deleted, 0);
        assert_eq!(s.expire_notices(came + day + 1).unwrap().deleted, 1);
    }

    #[test]
    fn a_failure_row_splits_its_first_sentence_from_the_rest() {
        let mut s = Store::open_in_memory().unwrap();
        s.add_fault_notice("q7xk2mvp。c4wn8rtd").unwrap();
        let notice = &s.notices(9).unwrap()[0];
        assert_eq!(
            (notice.title().as_str(), notice.summary().as_str()),
            ("q7xk2mvp", "c4wn8rtd")
        );
    }

    #[test]
    fn a_row_stays_under_new_while_the_list_it_opened_is_shown() {
        let mut s = Store::open_in_memory().unwrap();
        s.add_fault_notice("q7xk2mvp").unwrap();
        let fresh = unread_ids(&s.notices(9).unwrap());
        s.mark_all_notices_read().unwrap();
        let read = s.notices(9).unwrap().remove(0);
        let now = read.created_at;
        assert_eq!(read.section(&fresh, now), "新着");
        assert_eq!(read.section(&HashSet::new(), now), "今日");
    }

    #[test]
    fn a_row_says_when_it_came_and_what_happened_to_its_task() {
        let now = at("2026-12-24 10:00") * 1000;
        let day = 24 * 60 * 60 * 1000;
        assert_eq!(crate::view::notice_clock(now), "10:00");
        assert_eq!(crate::view::notice_day(now, now), "今日");
        assert_eq!(crate::view::notice_day(now - day, now), "昨日");
        assert_eq!(crate::view::notice_day(now - 2 * day, now), "12/22");
        assert_eq!(due_summary("2026-12-24", now), "期限は今日");
        assert_eq!(due_summary("2026-12-24 18:00", now), "期限は今日の 18:00");
        assert_eq!(due_summary("2026-12-25", now), "期限 12/25");
    }
}
